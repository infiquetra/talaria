//! The provider and the keys of one toolset.

use super::{CONNECTION_LIMIT, CONNECTION_PAUSE, CapabilitiesService, api};
use std::sync::Arc;
use talaria_core::capabilities::*;
use zeroize::Zeroizing;

const HIDDEN: &str = "<redacted>";
/// So many characters in a row are enough to recognise a part of a key.
const PART: usize = 6;

/// Carry out `CapEffect::ReadSetup`, the look after a change, once the gateway is there. When it
/// started again meanwhile, it can have another address, so `connect` looks for it anew. The
/// service comes back that answered.
pub async fn read_setup_when_back<F>(
    mut service: Option<Arc<CapabilitiesService>>,
    connect: impl Fn() -> F,
    effect: CapEffect,
) -> (Option<Arc<CapabilitiesService>>, Vec<CapInput>)
where
    F: Future<Output = Option<Arc<CapabilitiesService>>>,
{
    let end = tokio::time::Instant::now() + CONNECTION_LIMIT;
    loop {
        if service.is_none() {
            service = connect().await;
        }
        let inputs = match &service {
            Some(service) => service.execute(effect.clone()).await,
            None => nobody_answered(&effect),
        };
        let gone = matches!(
            inputs.as_slice(),
            [CapInput::SetupReadBack {
                result: Err(CapError::NotConnected
                    | CapError::Unknown
                    | CapError::Connect
                    | CapError::Ticket
                    | CapError::Dropped { .. }),
                ..
            }]
        );
        if !gone || tokio::time::Instant::now() >= end {
            return (service, inputs);
        }
        service = None;
        tokio::time::sleep(CONNECTION_PAUSE).await;
    }
}
fn nobody_answered(effect: &CapEffect) -> Vec<CapInput> {
    let CapEffect::ReadSetup { op_id, .. } = effect else {
        return Vec::new();
    };
    vec![CapInput::SetupReadBack {
        op_id: *op_id,
        result: Err(CapError::Connect),
        rows: None,
    }]
}

impl CapabilitiesService {
    pub(super) async fn setup(
        &self,
        profile: &str,
        toolset: &str,
    ) -> Result<ToolsetSetup, CapError> {
        let reply = api::toolset_config(&self.rest(profile)?, profile, toolset)
            .await
            .map_err(|e| self.rest_error(e))?;
        let mut value = serde_json::to_value(reply).map_err(|_| CapError::BadBody)?;
        value["name"] = toolset.into();
        ToolsetSetup::from_json(&value)
    }
    /// What Hermes holds after a change, and the list, whose rows can say something else now.
    pub(super) async fn setup_after(
        &self,
        profile: &str,
        toolset: &str,
    ) -> (Result<ToolsetSetup, CapError>, Option<CapData>) {
        let setup = self.setup(profile, toolset).await;
        let rows = match &setup {
            Ok(_) => self.load(profile, CapTab::Toolsets).await.ok(),
            Err(_) => None,
        };
        (setup, rows)
    }
    pub(super) async fn choose_provider(
        &self,
        profile: &str,
        toolset: &str,
        provider: &str,
        only: Option<WebUse>,
    ) -> Result<WriteReceipt, CapError> {
        let rest = self.rest(profile)?;
        let choose = |only: Option<WebUse>| {
            api::toolset_provider(&rest, profile, toolset, provider, only.map(WebUse::wire))
        };
        let reply = choose(only).await.map_err(|e| self.rest_error(e))?;
        let mut receipt = WriteReceipt {
            needs_account: reply.needs_nous_auth.unwrap_or(false),
            ..WriteReceipt::default()
        };
        // Hermes keeps an earlier choice for one use when a provider is chosen for all of them.
        // The person chose it for all of them, so each such use gets the choice as well.
        if only.is_none()
            && let Ok(setup) = self.setup(profile, toolset).await
        {
            for what in setup.held_by_others(provider) {
                match choose(Some(what)).await {
                    Ok(reply) => {
                        receipt.needs_account |= reply.needs_nous_auth.unwrap_or(false);
                    }
                    Err(error) => receipt.own_choice = Some((what, self.rest_error(error))),
                }
            }
        }
        Ok(receipt)
    }
    pub(super) async fn save_key(
        &self,
        profile: &str,
        toolset: &str,
        key: &str,
        value: Option<Zeroizing<String>>,
    ) -> Result<WriteReceipt, CapError> {
        let not_taken = WriteReceipt {
            not_taken: true,
            ..WriteReceipt::default()
        };
        // Hermes leaves a key as it is when nothing is sent for it.
        let Some(value) = value.filter(|value| !value.trim().is_empty()) else {
            return Ok(not_taken);
        };
        let reply = api::toolset_key(&self.rest(profile)?, profile, toolset, key, &value)
            .await
            .map_err(|e| without_key(self.rest_error(e), &value))?;
        Ok(if reply.saved.iter().any(|saved| saved == key) {
            WriteReceipt::default()
        } else {
            not_taken
        })
    }
}

/// Keep what was typed out of the sentence with which Hermes refuses it.
fn without_key(error: CapError, key: &str) -> CapError {
    match error {
        CapError::Forbidden { detail } => CapError::Forbidden {
            detail: hide(&detail, key),
        },
        CapError::Refused { status, detail } => CapError::Refused {
            status,
            detail: detail.map(|detail| hide(&detail, key)),
        },
        error => error,
    }
}

/// Replace every part of the text that has a few characters of the key in a row. A sentence can
/// quote a key with other marks around its characters, or be cut in the middle of it.
fn hide(text: &str, key: &str) -> String {
    let text: Vec<char> = text.chars().collect();
    let key: Vec<char> = key.trim().chars().collect();
    let part = PART.min(key.len());
    if part == 0 {
        return text.into_iter().collect();
    }
    let mut covered = vec![false; text.len()];
    for (at, window) in text.windows(part).enumerate() {
        if key.windows(part).any(|of_key| of_key == window) {
            covered[at..at + part].fill(true);
        }
    }
    // The text can end with the first characters of the key.
    for length in (2..part).rev() {
        if text.ends_with(&key[..length]) {
            let end = text.len();
            covered[end - length..].fill(true);
            break;
        }
    }
    let mut out = String::new();
    for (at, c) in text.into_iter().enumerate() {
        if !covered[at] {
            out.push(c);
        } else if at == 0 || !covered[at - 1] {
            out.push_str(HIDDEN);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::hide;

    #[test]
    fn no_part_of_a_key_stays_in_a_sentence() {
        let key = "tvly-dev-0123456789abcdef";
        for (text, wanted) in [
            (
                format!("Cannot set it to {key}: it is managed."),
                "Cannot set it to <redacted>: it is managed.",
            ),
            (
                format!("Bad value '{key}' and {key}."),
                "Bad value '<redacted>' and <redacted>.",
            ),
            (format!("Bad value {}", &key[..12]), "Bad value <redacted>"),
            (format!("Bad value {}", &key[..4]), "Bad value <redacted>"),
            (
                "Cannot set TAVILY_API_KEY: it is managed.".to_owned(),
                "Cannot set TAVILY_API_KEY: it is managed.",
            ),
        ] {
            assert_eq!(hide(&text, key), wanted);
        }
        // A key with marks that a sentence writes in another way.
        let shown = hide(
            r#"Bad value 'abc\'defghijkl\\mnopqrst'"#,
            r"abc'defghijkl\mnopqrst",
        );
        for part in ["defghi", "jkl", "mnop"] {
            assert!(!shown.contains(part), "{shown}");
        }
        assert_eq!(hide("It is abc here", "abc"), "It is <redacted> here");
    }
}
