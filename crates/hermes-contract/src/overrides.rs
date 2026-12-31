//! Protocol rules enforced by Hermes but omitted from its published schema.

use crate::methods::canonical::prompt_submit::Params;
use std::{error::Error, fmt};

pub mod reload_mcp {
    pub const NAME: &str = "reload.mcp";

    #[derive(Debug, Clone, Default, serde::Serialize)]
    pub struct Params {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub session_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub confirm: Option<bool>,
    }

    pub struct Marker;
    impl crate::method::Method for Marker {
        const NAME: &'static str = NAME;
        type Params = Params;
        type Result = crate::schemas::ReloadMcpResult;
    }
    impl crate::native::NativeMethod for Marker {}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverrideError {
    pub reason: String,
}

impl fmt::Display for OverrideError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.reason)
    }
}

impl Error for OverrideError {}

/// Drop null colour entries before decoding a skin-bearing gateway payload.
pub fn skin_payload_lenient(value: &mut serde_json::Value) {
    let Some(skin) = value
        .get_mut("skin")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return;
    };
    for key in ["colors", "light_colors", "dark_colors"] {
        if let Some(colors) = skin.get_mut(key).and_then(serde_json::Value::as_object_mut) {
            colors.retain(|_, value| !value.is_null());
        }
    }
}

/// Omit `client.capabilities.device` when unset so gateways from the v0.23
/// compatibility floor (which reject unknown parameter keys) accept it.
pub fn is_device_null(device: &crate::schemas::Device) -> bool {
    matches!(device, crate::schemas::Device::Null)
}

/// Supply the submission identifier required by Hermes
/// `gateway/session_controls.py:751-758` at commit
/// `4d04303818b61bf3aa09278af48356315515965b`.
/// `unattended` stays false: `gateway/session_finite.py:42-52` at that revision
/// makes it an explicit opt-in to automatic command approval.
/// `hermes_launched` stays false and is omitted on the wire: in Hermes v1.0.0
/// `approval/context.py:253` it marks a Hermes-initiated turn and alters approval
/// evaluation, and older gateways reject unknown parameter keys.
/// `observe_computer` stays false and is omitted too: in Hermes v1.1.1
/// `gateway/session_cli_turn.py` it lets the turn start with a computer-use step.
pub fn prompt_submit_params(
    session_id: impl Into<String>,
    text: impl Into<String>,
    submission_id: impl Into<String>,
) -> Params {
    Params {
        profile: None,
        session_id: session_id.into(),
        text: text.into(),
        submission_id: Some(submission_id.into()),
        input_id: None,
        queued: false,
        attachments: None,
        finite: false,
        unattended: false,
        hermes_launched: false,
        hud_origin: false,
        surface: None,
        voice_context: None,
        interrupted: false,
        voice_turn: false,
        display_kind: None,
        title_preview: None,
        turn_author: None,
        api_text: None,
        model_override: None,
        clarify_batch: false,
        interrupt_admission_id: None,
        voice_aside: None,
        reply_to: None,
        goal_resume: None,
        observe_computer: false,
    }
}

/// Check the identifier rule in Hermes `gateway/session_controls.py:751-758`
/// and reject automatic command approval from `gateway/session_finite.py:42-52`,
/// both at commit `4d04303818b61bf3aa09278af48356315515965b`.
/// Also reject `hermes_launched` (`approval/context.py:253` at v1.0.0).
pub fn check_prompt_submit(params: &Params) -> Result<(), OverrideError> {
    if params.unattended {
        return Err(OverrideError {
            reason: "prompt.submit unattended must not be true".into(),
        });
    }
    if params.hermes_launched {
        return Err(OverrideError {
            reason: "prompt.submit hermes_launched must not be true".into(),
        });
    }
    if ![params.submission_id.as_deref(), params.input_id.as_deref()]
        .into_iter()
        .flatten()
        .any(|id| !id.is_empty())
    {
        return Err(OverrideError {
            reason: "prompt.submit requires a non-empty submission_id or input_id".into(),
        });
    }
    Ok(())
}

/// Transcript row fields that Hermes sends but leaves out of its published schema.
/// Hermes `gateway/session_local_recovery.py:313-314` at commit
/// `4d04303818b61bf3aa09278af48356315515965b` sets `archived_truncated: true` on
/// the first row when the byte budget left older archived history out.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct TranscriptMessageOverride {
    #[serde(
        default,
        deserialize_with = "deserialize_archived_truncated",
        skip_serializing_if = "Option::is_none"
    )]
    pub archived_truncated: Option<bool>,
}

/// Keep a boolean `archived` and read any other value as absent.
///
/// Hermes `gateway/session_local_recovery.py` sets it on each row of `messages` that a compaction
/// took out of the model's context. The schema and the display rows don't have it.
pub fn deserialize_archived<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    deserialize_archived_truncated(deserializer)
}

/// Keep a boolean `archived_truncated` and read any other value as absent, so an
/// unexpected shape never fails the whole transcript row.
pub fn deserialize_archived_truncated<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = <Option<serde_json::Value> as serde::Deserialize>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::Bool(flag)) => Some(flag),
        _ => None,
    })
}

/// Keep a numeric row `timestamp` and read any other value as absent.
///
/// Hermes `tui_gateway/session_history.py:405-421` at v1.1.1 checks the time of a display row
/// but passes the stored time of every other row on as it is.
pub fn deserialize_timestamp<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = <Option<serde_json::Value> as serde::Deserialize>::deserialize(deserializer)?;
    Ok(value.as_ref().and_then(serde_json::Value::as_f64))
}

/// Whether Hermes left earlier archived history out before this row.
pub fn transcript_archived_truncated(message: &crate::schemas::TranscriptMessage) -> Option<bool> {
    message.archived_truncated
}

/// Hermes records fire failures as objects in `cron/jobs.py:2323-2330` and
/// `cron/scheduler_gateway_gate.py:48-59` at commit
/// `4d04303818b61bf3aa09278af48356315515965b`, although the schema says string.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct CronJobRow {
    pub job_id: String,
    #[serde(default, deserialize_with = "deserialize_last_fire_error")]
    pub last_fire_error: Option<FireError>,
    #[serde(flatten)]
    pub fields: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FireError {
    pub at: Option<String>,
    pub detail: String,
}

pub fn deserialize_last_fire_error<'de, D>(deserializer: D) -> Result<Option<FireError>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = <serde_json::Value as serde::Deserialize>::deserialize(deserializer)?;
    Ok(last_fire_error_parts(&value).map(|(at, detail)| FireError { at, detail }))
}

/// The typed result boundary for the legacy scheduled-job management method.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct CronManageResult {
    pub success: Option<bool>,
    pub jobs: Option<Vec<CronJobRow>>,
    pub job: Option<CronJobRow>,
    #[serde(flatten)]
    pub fields: serde_json::Map<String, serde_json::Value>,
}

pub fn last_fire_error_parts(value: &serde_json::Value) -> Option<(Option<String>, String)> {
    match value {
        serde_json::Value::String(detail) => Some((None, detail.clone())),
        serde_json::Value::Object(fields) => {
            let at = fields
                .get("at")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned);
            let detail = fields
                .get("detail")
                .and_then(serde_json::Value::as_str)
                .or_else(|| fields.get("message").and_then(serde_json::Value::as_str))?;
            Some((at, detail.to_owned()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{check_prompt_submit, prompt_submit_params};
    use crate::methods::legacy::{client_capabilities, mcp_servers_test};
    use crate::schemas::Device;
    use serde_json::json;

    #[test]
    fn prompt_submit_params_omits_hermes_launched_and_check_rejects_true() {
        let params = prompt_submit_params("session", "hello", "sub-1");
        assert!(!params.hermes_launched);
        assert!(check_prompt_submit(&params).is_ok());

        let wire = serde_json::to_value(&params).expect("prompt.submit params serialise");
        assert!(
            wire.get("hermes_launched").is_none(),
            "prompt_submit_params must omit hermes_launched on the wire: {wire}"
        );

        let mut launched = params;
        launched.hermes_launched = true;
        assert!(check_prompt_submit(&launched).is_err());
    }

    #[test]
    fn default_floor_wire_keys_are_omitted_when_unset() {
        let caps = client_capabilities::Params {
            client: None,
            desktop_local: false,
            device: Device::Null,
            server_requests: true,
        };
        let caps_wire = serde_json::to_value(&caps).expect("client.capabilities serialises");
        assert!(caps_wire.get("device").is_none(), "{caps_wire}");

        let test_mcp = mcp_servers_test::Params {
            name: "deepwiki".into(),
            profile: None,
            refresh: false,
        };
        let mcp_wire = serde_json::to_value(&test_mcp).expect("mcp.servers.test serialises");
        assert_eq!(mcp_wire, json!({"name": "deepwiki"}));

        let test_mcp_refresh = mcp_servers_test::Params {
            name: "deepwiki".into(),
            profile: None,
            refresh: true,
        };
        let mcp_refresh_wire =
            serde_json::to_value(&test_mcp_refresh).expect("mcp.servers.test serialises");
        assert_eq!(
            mcp_refresh_wire,
            json!({"name": "deepwiki", "refresh": true})
        );
    }
}
