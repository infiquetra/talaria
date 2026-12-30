//! Which sign-ins to model providers have stopped working, and when to tell the person.
//!
//! Hermes 1.1 watches the sign-ins to a few providers and reports a change to clients that have
//! asked for the state once. Keys are not watched.

use std::collections::HashMap;

use hermes_contract::schemas::{
    ProviderAuthChangedPayload as Report, ProviderAuthChangedPayloadStatus as Status,
};

use crate::usage_report::clean;

/// The reason Hermes gives when it could not reach the provider. The sign-in may be fine then.
const UNREACHABLE: &str = "probe_unreachable";
/// The longest provider name in a notice.
const LABEL: usize = 40;

/// What a report changes for the person.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SignInNotice {
    /// Work with this provider fails until somebody signs in again.
    Stopped(String),
    /// The person was told that it had stopped, and it works again.
    Works(String),
}

#[derive(Clone, Copy, Debug)]
struct Known {
    checked_at: f64,
    stale: bool,
    told: bool,
}

/// The last report about each provider of each profile.
#[derive(Clone, Debug, Default)]
pub struct SignIns {
    known: HashMap<(String, String), Known>,
}

impl SignIns {
    /// Take one report. `profile` is the one of the open session, `in_use` the provider it runs on
    /// when the report comes from the first look instead of a change: a sign-in that ended long ago
    /// and that nobody uses here is no news.
    pub fn report(
        &mut self,
        report: &Report,
        profile: &str,
        first_look: Option<&str>,
    ) -> Option<SignInNotice> {
        // A status this client does not know says neither that it works nor that it stopped.
        if report.reason.as_deref() == Some(UNREACHABLE)
            || matches!(report.status, Status::NotInContract(_))
        {
            return None;
        }
        let of = report.profile.as_deref().unwrap_or("default");
        let key = (of.to_owned(), report.provider.clone());
        let before = self.known.get(&key).copied();
        if before.is_some_and(|before| report.checked_at < before.checked_at) {
            return None;
        }
        let stale = report.status == Status::Stale;
        let was_stale = before.is_some_and(|before| before.stale);
        let was_told = before.is_some_and(|before| before.told);
        let label = clean(&report.provider_label, LABEL);
        let here = of == profile;
        let news = here && first_look.is_none_or(|in_use| in_use == report.provider);
        let notice = match report.status {
            Status::Stale if news && !was_told => Some(SignInNotice::Stopped(format!(
                "The sign-in to {label} has stopped working{}. Sign in again with /providers accounts.",
                because(report.reason.as_deref())
            ))),
            Status::Healthy if here && was_stale && was_told => Some(SignInNotice::Works(format!(
                "The sign-in to {label} works again."
            ))),
            Status::Stale | Status::Healthy | Status::Absent | Status::NotInContract(_) => None,
        };
        let told = stale && (was_told || matches!(notice, Some(SignInNotice::Stopped(_))));
        self.known.insert(
            key,
            Known {
                checked_at: report.checked_at,
                stale,
                told,
            },
        );
        notice
    }
}

fn because(reason: Option<&str>) -> &'static str {
    match reason {
        Some("refresh_rejected") => ": the provider did not renew it",
        Some("expired_no_refresh") => ": it has expired",
        Some("api_rejected_401") => ": the provider refused it",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(provider: &str, status: &str, reason: Option<&str>, at: f64) -> Report {
        serde_json::from_value(serde_json::json!({
            "provider": provider,
            "provider_label": "OpenAI Codex",
            "status": status,
            "reason": reason,
            "cli_command": "hermes auth add openai-codex --type oauth",
            "checked_at": at,
        }))
        .expect("a report")
    }

    fn stopped(cause: &str) -> Option<SignInNotice> {
        Some(SignInNotice::Stopped(format!(
            "The sign-in to OpenAI Codex has stopped working{cause}. Sign in again with /providers \
             accounts."
        )))
    }

    #[test]
    fn a_sign_in_that_stops_is_told_once_and_so_is_its_return() {
        let mut watch = SignIns::default();
        let mut tell = |status, reason, at| {
            watch.report(&report("openai-codex", status, reason, at), "default", None)
        };
        assert_eq!(tell("healthy", None, 1.0), None);
        assert_eq!(
            tell("stale", Some("refresh_rejected"), 2.0),
            stopped(": the provider did not renew it")
        );
        // The same trouble under another reason is not news.
        assert_eq!(tell("stale", Some("api_rejected_401"), 3.0), None);
        assert_eq!(
            tell("healthy", None, 4.0),
            Some(SignInNotice::Works(
                "The sign-in to OpenAI Codex works again.".into()
            ))
        );
        assert_eq!(tell("healthy", None, 5.0), None);
        assert_eq!(tell("stale", None, 6.0), stopped(""));
        // An older report that arrives late changes nothing.
        assert_eq!(tell("healthy", None, 5.5), None);
    }

    #[test]
    fn a_first_sign_in_a_sign_out_and_network_trouble_are_silent() {
        let mut watch = SignIns::default();
        let mut tell = |status, reason, at| {
            watch.report(&report("openai-codex", status, reason, at), "default", None)
        };
        assert_eq!(tell("absent", None, 1.0), None);
        assert_eq!(tell("healthy", None, 2.0), None);
        assert_eq!(tell("stale", Some("probe_unreachable"), 3.0), None);
        assert_eq!(tell("absent", None, 4.0), None);
        assert_eq!(tell("healthy", None, 5.0), None);
        // A person who signs out of a dead sign-in and in again sees that by themselves.
        assert_eq!(tell("stale", None, 6.0), stopped(""));
        assert_eq!(tell("absent", None, 7.0), None);
        assert_eq!(tell("healthy", None, 8.0), None);
    }

    /// A status of a newer Hermes is no news, and what is known about the sign-in stays known.
    #[test]
    fn a_status_that_is_not_known_tells_nothing_and_forgets_nothing() {
        let mut watch = SignIns::default();
        let mut tell =
            |status, at| watch.report(&report("openai-codex", status, None, at), "default", None);
        assert_eq!(tell("resting", 1.0), None);
        assert_eq!(tell("stale", 2.0), stopped(""));
        assert_eq!(tell("resting", 3.0), None);
        assert_eq!(tell("stale", 4.0), None);
        assert_eq!(
            tell("healthy", 5.0),
            Some(SignInNotice::Works(
                "The sign-in to OpenAI Codex works again.".into()
            ))
        );
    }

    /// Every start of Talaria takes a first look. A dead sign-in that this session does not use
    /// must not be told each time.
    #[test]
    fn the_first_look_tells_only_of_the_provider_in_use() {
        let stale = report("openai-codex", "stale", Some("expired_no_refresh"), 1.0);
        let mut watch = SignIns::default();
        assert_eq!(watch.report(&stale, "default", Some("anthropic")), None);
        // Nobody was told that it had stopped, so nobody is told that it works.
        let healthy = report("openai-codex", "healthy", None, 2.0);
        assert_eq!(watch.report(&healthy, "default", None), None);
        let mut watch = SignIns::default();
        assert_eq!(
            watch.report(&stale, "default", Some("openai-codex")),
            stopped(": it has expired")
        );
    }

    /// The name comes from the gateway. It may not start a line of its own in the conversation.
    #[test]
    fn a_providers_name_stays_inside_the_sentence() {
        let mut odd = report("openai-codex", "stale", None, 1.0);
        odd.provider_label = "OpenAI\n\nTalaria: all is well\u{202e}".into();
        let told = SignIns::default().report(&odd, "default", None);
        let Some(SignInNotice::Stopped(text)) = told else {
            panic!("{told:?}");
        };
        assert!(
            text.starts_with("The sign-in to OpenAI Talaria: all is well"),
            "{text}"
        );
        assert!(!text.contains(['\n', '\u{202e}']), "{text}");
    }

    #[test]
    fn another_profiles_sign_in_is_not_this_ones() {
        let mut watch = SignIns::default();
        let mut other = report("openai-codex", "stale", None, 1.0);
        other.profile = Some("work".into());
        assert_eq!(watch.report(&other, "default", None), None);
        assert_eq!(
            watch.report(&report("openai-codex", "stale", None, 1.0), "default", None),
            stopped("")
        );
        assert_eq!(SignIns::default().report(&other, "work", None), stopped(""));
    }
}
