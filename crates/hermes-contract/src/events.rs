//! Decode wire envelopes while keeping unknown event and request payloads intact.

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::{error::Error, fmt};

pub use crate::generated::{events::Notification, server_requests::ServerRequest};

/// The event Hermes sends at each step of an agent's turn, with `payload.iteration`.
pub const AGENT_STEP: &str = "agent.step";

/// Event types Hermes sends that Talaria knows about and draws nowhere, so they are neither a
/// surprise nor worth a diagnostic. Every screen that ignores unknown events by name reads this
/// one list, so they cannot disagree about what is expected. Events whose type starts with
/// [`SUBAGENT_EVENT_PREFIX`] are also known; see [`is_known_undrawn`].
pub const KNOWN_UNDRAWN_EVENTS: &[&str] = &[
    AGENT_STEP,
    "session.updated",
    "session.tools_changed",
    "request.cancel",
];

/// The prefix of every subagent event, which other code draws.
pub const SUBAGENT_EVENT_PREFIX: &str = "subagent.";

/// Whether an event type is one Talaria knows and does not draw.
pub fn is_known_undrawn(event_type: &str) -> bool {
    KNOWN_UNDRAWN_EVENTS.contains(&event_type) || event_type.starts_with(SUBAGENT_EVENT_PREFIX)
}

/// A known payload or its envelope failed validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeError {
    /// The event's wire type, or the server request's method; empty if unavailable.
    pub event_type: String,
    pub reason: String,
    pub missing_fields: Vec<String>,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.event_type, self.reason)
    }
}

impl Error for DecodeError {}

#[derive(Clone, Debug, PartialEq)]
pub struct EventFrame {
    pub session_id: Option<String>,
    pub seq: Option<u64>,
    pub replay_epoch: Option<String>,
    pub authority_epoch: Option<i64>,
    pub execution_generation: Option<i64>,
    pub admission_id: Option<String>,
    pub notification: Notification,
}

impl EventFrame {
    /// Decode the whole `params` object of an `event` notification.
    pub fn from_params(params: &Value) -> Result<Self, DecodeError> {
        let object = params
            .as_object()
            .ok_or_else(|| error("", "event params must be an object"))?;
        let name = object
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| error("", "event type must be a string"))?;
        let mut frame = Self {
            session_id: envelope_field(object, "session_id", name)?,
            seq: envelope_field(object, "seq", name)?,
            replay_epoch: envelope_field(object, "replay_epoch", name)?,
            authority_epoch: envelope_field(object, "authority_epoch", name)?,
            execution_generation: envelope_field(object, "execution_generation", name)?,
            admission_id: envelope_field(object, "admission_id", name)?,
            notification: Notification::Unknown(params.clone()),
        };
        if let Some(required) = required_fields(crate::generated::events::REQUIRED_FIELDS, name) {
            let payload = match object.get("payload") {
                None | Some(Value::Null) => Value::Object(Map::new()),
                Some(value) => value.clone(),
            };
            let payload = default_omitted_approval_ids(name, payload);
            let payload = object_payload(Some(&payload), name, required)?;
            frame.notification = decode_notification(name, &payload, params)
                .map_err(|failure| error(name, failure.to_string()))?;
        }
        Ok(frame)
    }

    /// The original wire name, including the name of an unknown notification.
    pub fn type_name(&self) -> Option<&str> {
        notification_type_name(&self.notification)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServerRequestFrame {
    pub id: Value,
    pub request: ServerRequest,
}

impl ServerRequestFrame {
    /// Decode a whole JSON-RPC server request, preserving its identifier as JSON.
    pub fn from_request(request: &Value) -> Result<Self, DecodeError> {
        let object = request
            .as_object()
            .ok_or_else(|| error("", "server request must be an object"))?;
        let name = object
            .get("method")
            .and_then(Value::as_str)
            .ok_or_else(|| error("", "server request method must be a string"))?;
        let params = object.get("params").unwrap_or(&Value::Null);
        let decoded = if let Some(required) =
            required_fields(crate::generated::server_requests::REQUIRED_FIELDS, name)
        {
            let payload = object_payload(Some(params), name, required)?;
            decode_server_request(name, &payload)
                .map_err(|failure| error(name, failure.to_string()))?
        } else {
            ServerRequest::Unknown(params.clone())
        };
        Ok(Self {
            id: object.get("id").cloned().unwrap_or(Value::Null),
            request: decoded,
        })
    }
}

fn error(name: &str, reason: impl Into<String>) -> DecodeError {
    DecodeError {
        event_type: name.into(),
        reason: reason.into(),
        missing_fields: Vec::new(),
    }
}

fn required_fields<'a>(table: &'a [(&str, &'a [&str])], name: &str) -> Option<&'a [&'a str]> {
    table
        .iter()
        .find_map(|(entry, fields)| (*entry == name).then_some(*fields))
}

fn envelope_field<T: DeserializeOwned>(
    object: &Map<String, Value>,
    key: &str,
    name: &str,
) -> Result<Option<T>, DecodeError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => serde_json::from_value(value.clone())
            .map(Some)
            .map_err(|failure| error(name, format!("invalid envelope field {key}: {failure}"))),
    }
}

/// Live `approval.cancelled` frames omit `request_ids` when every dropped entry
/// lacked an id. The generated contract lists the field as required, so an
/// omitted or null list becomes empty before that check.
fn default_omitted_approval_ids(name: &str, payload: Value) -> Value {
    if name != "approval.cancelled" {
        return payload;
    }
    let Value::Object(mut object) = payload else {
        return payload;
    };
    if matches!(object.get("request_ids"), None | Some(Value::Null)) {
        object.insert("request_ids".into(), Value::Array(Vec::new()));
    }
    Value::Object(object)
}

fn object_payload(
    payload: Option<&Value>,
    name: &str,
    required: &[&str],
) -> Result<Value, DecodeError> {
    let payload = match payload {
        None | Some(Value::Null) => Value::Object(Map::new()),
        Some(value) if value.is_object() => value.clone(),
        Some(_) => return Err(error(name, "payload must be an object")),
    };
    let mut missing_fields: Vec<String> = required
        .iter()
        .filter(|field| payload.get(**field).is_none())
        .map(|field| (*field).to_owned())
        .collect();
    missing_fields.sort_unstable();
    if !missing_fields.is_empty() {
        return Err(DecodeError {
            event_type: name.into(),
            reason: format!(
                "missing required payload fields: {}",
                missing_fields.join(", ")
            ),
            missing_fields,
        });
    }
    Ok(payload)
}

// The payload type is inferred from each generated enum variant's constructor.
macro_rules! notifications {
    ($($name:literal => $variant:ident),* $(,)?) => {
        fn decode_notification(name: &str, payload: &Value, params: &Value) -> serde_json::Result<Notification> {
            match name {
                $($name => serde_json::from_value(payload.clone()).map(Notification::$variant),)*
                "voice.interrupted" => Ok(Notification::VoiceInterrupted),
                _ => Ok(Notification::Unknown(params.clone())),
            }
        }

        fn notification_type_name(notification: &Notification) -> Option<&str> {
            match notification {
                $(Notification::$variant(_) => Some($name),)*
                Notification::VoiceInterrupted => Some("voice.interrupted"),
                Notification::Unknown(params) => params.get("type").and_then(Value::as_str),
            }
        }
    };
}

notifications! {
    "agent.print" => AgentPrint,
    "agent.terminal.output" => AgentTerminalOutput,
    "approval.cancelled" => ApprovalCancelled,
    "approval.request" => ApprovalRequest,
    "approval.settled" => ApprovalSettled,
    "background.complete" => BackgroundComplete,
    "billing.step_up.verification" => BillingStepUpVerification,
    "bot_relay.outbox.pending" => BotRelayOutboxPending,
    "browser.progress" => BrowserProgress,
    "btw.complete" => BtwComplete,
    "clarify.request" => ClarifyRequest,
    "clarify.settled" => ClarifySettled,
    "connection.request" => ConnectionRequest,
    "connection.update" => ConnectionUpdate,
    "cron.changed" => CronChanged,
    "display.install.done" => DisplayInstallDone,
    "display.install.log" => DisplayInstallLog,
    "display.lease" => DisplayLease,
    "display.status" => DisplayStatus,
    "error" => Error,
    "free_tier.challenge" => FreeTierChallenge,
    "gateway.ready" => GatewayReady,
    "groups.changed" => GroupsChanged,
    "message.complete" => MessageComplete,
    "message.delta" => MessageDelta,
    "message.interim" => MessageInterim,
    "message.reaction" => MessageReaction,
    "message.start" => MessageStart,
    "moa.aggregating" => MoaAggregating,
    "moa.phase" => MoaPhase,
    "moa.progress" => MoaProgress,
    "moa.reference" => MoaReference,
    "model_catalog.changed" => ModelCatalogChanged,
    "notice" => Notice,
    "notification.clear" => NotificationClear,
    "notification.show" => NotificationShow,
    "onboarding.ended" => OnboardingEnded,
    "pairing.changed" => PairingChanged,
    "pane.reveal" => PaneReveal,
    "pet.changed" => PetChanged,
    "pet.generate.progress" => PetGenerateProgress,
    "pet.hatch.progress" => PetHatchProgress,
    "platforms.changed" => PlatformsChanged,
    "plugin.card" => PluginCard,
    "preview.close" => PreviewClose,
    "preview.open" => PreviewOpen,
    "preview.restart.complete" => PreviewRestartComplete,
    "preview.restart.progress" => PreviewRestartProgress,
    "projects.changed" => ProjectsChanged,
    "prompt.suggestion" => PromptSuggestion,
    "provider.auth.changed" => ProviderAuthChanged,
    "reaction" => Reaction,
    "reasoning.available" => ReasoningAvailable,
    "reasoning.delta" => ReasoningDelta,
    "request.cancel" => RequestCancel,
    "review.summary" => ReviewSummary,
    "session.control.update" => SessionControlUpdate,
    "session.info" => SessionInfo,
    "session.reclaimed" => SessionReclaimed,
    "session.replay_gap" => SessionReplayGap,
    "session.resume_progress" => SessionResumeProgress,
    "session.title" => SessionTitle,
    "session.usage" => SessionUsage,
    "sessions.changed" => SessionsChanged,
    "setup.ready" => SetupReady,
    "skills.changed" => SkillsChanged,
    "skin.changed" => SkinChanged,
    "status.update" => StatusUpdate,
    "subagent.complete" => SubagentComplete,
    "subagent.progress" => SubagentProgress,
    "subagent.spawn_requested" => SubagentSpawnRequested,
    "subagent.start" => SubagentStart,
    "subagent.thinking" => SubagentThinking,
    "subagent.tool" => SubagentTool,
    "terminal.close" => TerminalClose,
    "thinking.delta" => ThinkingDelta,
    "tip.show" => TipShow,
    "todo.updated" => TodoUpdated,
    "tool.complete" => ToolComplete,
    "tool.generating" => ToolGenerating,
    "tool.output_risk" => ToolOutputRisk,
    "tool.progress" => ToolProgress,
    "tool.start" => ToolStart,
    "voice.partial" => VoicePartial,
    "voice.status" => VoiceStatus,
    "voice.transcript" => VoiceTranscript,
    "wake.detected" => WakeDetected,
}

macro_rules! server_requests {
    ($($name:literal => $variant:ident),* $(,)?) => {
        fn decode_server_request(name: &str, params: &Value) -> serde_json::Result<ServerRequest> {
            match name {
                $($name => serde_json::from_value(params.clone()).map(ServerRequest::$variant),)*
                _ => Ok(ServerRequest::Unknown(params.clone())),
            }
        }
    };
}

server_requests! {
    "approval" => Approval,
    "clarify" => Clarify,
    "device.authorize" => DeviceAuthorize,
    "device.cancel" => DeviceCancel,
    "device.exec" => DeviceExec,
    "device.release" => DeviceRelease,
    "display.install.sudo" => DisplayInstallSudo,
    "plugin.request" => PluginRequest,
    "preview.act" => PreviewAct,
    "preview.read" => PreviewRead,
    "secret" => Secret,
    "setup_beat" => SetupBeat,
    "sudo" => Sudo,
    "terminal.read" => TerminalRead,
    "theme.apply" => ThemeApply,
    "theme.pick" => ThemePick,
    "tour" => Tour,
    "vault.code" => VaultCode,
    "vault.save_login" => VaultSaveLogin,
    "vault.unlock_prompt" => VaultUnlockPrompt,
    "window.read" => WindowRead,
}

#[cfg(test)]
mod known_undrawn_tests {
    use super::*;

    #[test]
    fn listed_types_and_subagent_events_are_known_and_others_are_not() {
        for name in KNOWN_UNDRAWN_EVENTS {
            assert!(is_known_undrawn(name), "{name}");
        }
        assert!(is_known_undrawn("subagent.start"));
        assert!(!is_known_undrawn("groups.changed"));
        assert!(!is_known_undrawn("subagent"));
    }

    #[test]
    fn the_step_event_decodes_as_unknown_so_the_list_is_what_silences_it() {
        // If Hermes's contract grew a typed agent.step, the list entry would become dead.
        let params =
            serde_json::json!({"type": AGENT_STEP, "session_id": "s", "payload": {"iteration": 1}});
        let frame = EventFrame::from_params(&params).unwrap();
        assert!(matches!(frame.notification, Notification::Unknown(_)));
    }
}

/// Payloads shaped by the oldest supported Hermes and by the pinned one decode with the same
/// generated types. The older shapes carry only the fields the v0.23.0 contract declares; the
/// newer shapes follow the v0.23.5 producers named at each test.
#[cfg(test)]
mod supported_range_tests {
    use super::*;
    use crate::methods::{canonical, legacy};
    use serde_json::json;

    fn event(kind: &str, session: &str, payload: Value) -> EventFrame {
        let params = serde_json::json!({"type": kind, "session_id": session, "seq": 4,
            "replay_epoch": "epoch", "payload": payload});
        EventFrame::from_params(&params).unwrap()
    }

    #[test]
    fn oldest_supported_approval_shapes_decode_without_the_newer_card_fields() {
        // v0.23.0 has no kind, path, access, host, label or risk on the approval request.
        let request = ServerRequestFrame::from_request(&json!({
            "jsonrpc": "2.0", "id": 17, "method": "approval",
            "params": {"session_id": "s", "request_id": "approval-1", "command": "echo hello",
                "description": "Run a command", "choices": ["once", "session", "deny"],
                "allow_permanent": false, "allow_session": true}
        }))
        .unwrap();
        let ServerRequest::Approval(params) = request.request else {
            panic!("expected the approval server request")
        };
        assert_eq!(params.request_id, "approval-1");
        assert_eq!((params.kind, params.path, params.host), (None, None, None));
        let frame = event(
            "approval.request",
            "s",
            json!({"prompt_id": "approval-1", "command": "echo hello", "choices": ["once", "deny"]}),
        );
        let Notification::ApprovalRequest(prompt) = frame.notification else {
            panic!("approval.request must be typed")
        };
        assert_eq!(prompt.prompt_id, "approval-1");
    }

    #[test]
    fn oldest_supported_usage_and_breakdown_decode_without_the_newer_fields() {
        // v0.23.0 has no nous_route on session.usage and no prompt_cache on the breakdown.
        let usage: legacy::session_usage::Result = serde_json::from_value(
            json!({"model": "fixture", "input": 15, "output": 7, "total": 22, "calls": 1}),
        )
        .unwrap();
        assert_eq!((usage.input, usage.output, usage.nous_route), (15, 7, None));
        let frame = event("session.usage", "s", json!({"input_tokens": 15}));
        let Notification::SessionUsage(live) = frame.notification else {
            panic!("session.usage must be typed")
        };
        assert_eq!(live.input_tokens, Some(15));
        let breakdown: legacy::session_context_breakdown::Result = serde_json::from_value(json!({
            "categories": [], "context_max": 100, "context_percent": 25, "context_used": 25,
            "estimated_total": 25, "context_estimated": true, "context_source": "estimate",
            "model": "fixture", "context_files": []
        }))
        .unwrap();
        assert_eq!(breakdown.context_used, 25);
        assert!(breakdown.prompt_cache.is_none());
    }

    #[test]
    fn oldest_supported_profile_creation_decodes_without_the_receipt() {
        // v0.23.0 has no clone_config, report or sync_imports on the request, and returns no
        // receipt or warnings. A request without the newer fields still decodes; Talaria builds
        // its own request as plain JSON and never names them.
        let params: legacy::profiles_create::Params =
            serde_json::from_value(json!({"name": "sample"})).unwrap();
        assert_eq!(params.name, "sample");
        let created: legacy::profiles_create::Result = serde_json::from_value(json!({
            "ok": true, "name": "sample", "path": "/profiles/sample", "soul_written": false,
            "model_set": false, "mirrored": {}
        }))
        .unwrap();
        assert_eq!(created.name, "sample");
        assert!(created.receipt.is_none());
        assert!(created.warnings.is_empty());
    }

    #[test]
    fn the_capability_hello_sends_no_client_identity_field_when_unset() {
        // A v0.23.0 gateway does not declare `client` or `device` on client.capabilities.
        let params = legacy::client_capabilities::Params {
            client: None,
            desktop_local: false,
            device: crate::schemas::Device::Null,
            server_requests: true,
        };
        let sent = serde_json::to_value(&params).unwrap();
        assert!(sent.get("client").is_none(), "{sent}");
        assert!(sent.get("device").is_none(), "{sent}");
    }

    #[test]
    fn pinned_account_usage_decodes_both_dollar_bars() {
        // Hermes v0.23.5 `gateway/session_usage.py::account_usage`.
        let result: canonical::session_account_usage::Result = serde_json::from_value(json!({
            "lines": ["Plan limits"], "nous_lines": ["Nous balance"], "nous_route": true,
            "nous_usage": {"available": true, "status": "ok",
                "plan_bar": {"kind": "plan", "remaining_usd": 4.0, "total_usd": 10.0},
                "topup_bar": {"kind": "topup", "remaining_usd": 2.0, "total_usd": 3.0}}
        }))
        .unwrap();
        let usage = result.nous_usage.unwrap();
        assert_eq!(
            usage.plan_bar.map(|bar| bar.kind),
            Some(crate::schemas::NousUsageBarKind::Plan)
        );
        assert_eq!(
            usage.topup_bar.map(|bar| bar.kind),
            Some(crate::schemas::NousUsageBarKind::Topup)
        );
        // The usage bar's enum is new; the claim nudge keeps the name it had.
        let nudge: crate::schemas::Kind = serde_json::from_value(json!("trial")).unwrap();
        assert_eq!(nudge, crate::schemas::Kind::Trial);
    }

    #[test]
    fn pinned_groups_changed_is_typed_with_and_without_rooms() {
        // Hermes v0.23.5 `tui_gateway/change_watcher.py::_groups_changed_payload`: a broadcast
        // with no session; `room_ids` is absent when something process-wide moved.
        for payload in [
            json!({"room_ids": ["room-1"], "broadcast_id": "epoch:1"}),
            json!({"broadcast_id": "epoch:2"}),
            json!({}),
        ] {
            let frame = event("groups.changed", "", payload.clone());
            assert_eq!(frame.type_name(), Some("groups.changed"));
            let Notification::GroupsChanged(decoded) = frame.notification else {
                panic!("groups.changed must be typed: {payload}")
            };
            assert_eq!(serde_json::to_value(decoded).unwrap(), payload);
        }
        assert!(!is_known_undrawn("groups.changed"));
    }

    #[test]
    fn pinned_plugin_card_is_typed_with_and_without_a_directive() {
        // Hermes v0.23.5 `gateway/session_completion_notes.py`: the stored card descriptor plus
        // the card text.
        for payload in [
            json!({"plugin_id": "example-plugin", "card_id": "card-1", "text": "Build finished"}),
            json!({"plugin_id": "example-plugin", "card_id": "card-1", "text": "Build finished",
                "directive": {"name": "open", "attrs": {"url": "https://example.invalid/a"}}}),
        ] {
            let frame = event("plugin.card", "s", payload.clone());
            assert_eq!(frame.type_name(), Some("plugin.card"));
            let Notification::PluginCard(decoded) = frame.notification else {
                panic!("plugin.card must be typed: {payload}")
            };
            assert_eq!(serde_json::to_value(decoded).unwrap(), payload);
        }
        assert!(!is_known_undrawn("plugin.card"));
        // A card that lacks a required field is refused by name, not passed on as unknown.
        let params = json!({"type": "plugin.card", "session_id": "s", "payload": {"text": "x"}});
        let error = EventFrame::from_params(&params).unwrap_err();
        assert_eq!(error.event_type, "plugin.card");
        assert_eq!(error.missing_fields, ["card_id", "plugin_id"]);
    }

    #[test]
    fn pinned_relay_receipt_decodes_with_and_without_a_reply() {
        // Hermes v0.23.5 `tui_gateway/contracts/groups_bot_relay.py`: the receipt names its
        // delivery; `reply` is present only once the target answered.
        let queued = json!({"status": "queued", "delivery_id": "d1",
            "profile_home": "/profiles/sample", "session_id": "s", "admission_id": "admitted-1",
            "message": "queued"});
        let mut answered = queued.clone();
        answered["status"] = json!("completed");
        answered["reply"] = json!("done");
        answered["target_state"] = json!("idle");
        for receipt in [queued, answered] {
            let legacy: legacy::bot_relay_deliver::Result =
                serde_json::from_value(receipt.clone()).unwrap();
            let canonical: canonical::bot_relay_deliver::Result =
                serde_json::from_value(receipt.clone()).unwrap();
            assert_eq!(legacy, canonical);
            assert_eq!(serde_json::to_value(legacy).unwrap(), receipt);
        }
    }
}
