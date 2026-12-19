//! Recovery choices and the bounded causes shared with flight recordings.

use super::{Cell, SessionState};
use hermes_contract::schemas::ErrorSurface;
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    SubmitNotSent,
    SubmitOutcomeUnknown,
    ProviderUnavailable,
    SessionGone,
    Unknown,
}

/// Stable wire names in the order of [`ErrorKind::ALL`].
pub const ERROR_KINDS: [&str; 5] = [
    "submit_not_sent",
    "submit_outcome_unknown",
    "provider_unavailable",
    "session_gone",
    "unknown",
];

impl ErrorKind {
    pub const ALL: [Self; 5] = [
        Self::SubmitNotSent,
        Self::SubmitOutcomeUnknown,
        Self::ProviderUnavailable,
        Self::SessionGone,
        Self::Unknown,
    ];

    pub const fn as_str(self) -> &'static str {
        ERROR_KINDS[self as usize]
    }

    pub fn from_wire(text: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
            .unwrap_or(Self::Unknown)
    }

    pub(super) fn for_layer(layer: Option<&str>) -> Self {
        match layer {
            Some("provider" | "streaming" | "endpoint" | "auth" | "billing") => {
                Self::ProviderUnavailable
            }
            _ => Self::Unknown,
        }
    }
}

/// Evidence retained when a turn fails, independent of the visible transcript.
#[derive(Debug, Clone, PartialEq)]
pub struct FailedTurn {
    /// Present only when the application recorded this failure. Either enqueue can fail.
    pub recording: Option<Box<FailureRecording>>,
    pub kind: ErrorKind,
    pub surface: Option<Value>,
    pub billing: Option<Value>,
    pub observed_from_start: bool,
    pub tool_events: u32,
    pub queued_behind: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailureRecording {
    pub from_seq: Option<u64>,
    pub to_seq: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKey {
    Continue,
    Resend,
    SwitchModel,
    Compact,
    OpenProviders,
    RunDoctor,
    WhatHappened,
}

impl FailureKey {
    pub const fn command(self) -> Option<&'static str> {
        Some(match self {
            Self::Continue => "continue",
            Self::Resend => "/retry",
            Self::SwitchModel => "/model",
            Self::Compact => "/compact",
            Self::OpenProviders => "/providers",
            Self::RunDoctor => "/doctor",
            Self::WhatHappened => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailureCard {
    pub kind: ErrorKind,
    pub title: String,
    pub detail: String,
    pub billing_url: Option<String>,
    pub resets_at: Option<String>,
    pub keys: Vec<FailureKey>,
}

/// Build recovery choices only from a complete, recognized descriptor for this turn.
pub fn failure_card(state: &SessionState) -> Option<FailureCard> {
    use FailureKey::*;
    let failed = state.failed_turn()?;
    let raw = failed.surface.as_ref()?;
    if raw["usage_limit"].is_object() {
        return None;
    }
    let surface = ErrorSurface::deserialize(raw).ok()?;
    if surface.code.trim().is_empty() || surface.code == "usage_limit" {
        return None;
    }
    let id = state.failure_notice_id()?;
    let notice = state.cells().iter().rev().find_map(|cell| match cell {
        Cell::Notice(n) if n.id == id => Some(n),
        _ => None,
    })?;
    let (cause, mut keys) = match surface.layer.as_str() {
        "provider" | "streaming" => {
            let overflow = surface.layer == "provider" && surface.code == "context_overflow";
            let mut keys = Vec::new();
            if surface.retryable {
                keys.push(Continue);
                if failed.observed_from_start
                    && failed.tool_events == 0
                    && !failed.queued_behind
                    && !state.has_waiting_prompt()
                    && !state.needs_resume()
                {
                    keys.push(Resend);
                }
            }
            keys.push(SwitchModel);
            if overflow && !surface.retryable {
                keys.push(Compact);
            }
            let title = if overflow {
                "Context limit reached"
            } else if surface.layer == "streaming" {
                "Stream interrupted"
            } else {
                "Provider error"
            };
            (title, keys)
        }
        "auth" => ("Authentication failed", vec![OpenProviders]),
        "endpoint" => ("Endpoint unavailable", vec![OpenProviders]),
        "billing" => ("Billing error", vec![OpenProviders]),
        "gateway" => ("Gateway error", vec![RunDoctor]),
        "disk" => ("Disk error", vec![RunDoctor]),
        _ => return None,
    };
    if failed.recording.is_some() {
        keys.push(WhatHappened);
    }
    let billing = failed.billing.as_ref();
    let provider = present(raw.get("provider_label"))
        .or_else(|| present(raw.get("provider")))
        .or_else(|| present(billing?.get("provider_label")));
    let title = provider.map_or_else(|| cause.to_owned(), |name| format!("{cause} · {name}"));
    let billing_url = present(raw.get("billing_url"))
        .or_else(|| present(billing?.get("billing_url")))
        .map(str::to_owned);
    let resets_at = surface.resets_at.and_then(|seconds| {
        let reset = time::OffsetDateTime::from_unix_timestamp(seconds as i64).ok()?;
        Some(format!("{:02}:{:02} UTC", reset.hour(), reset.minute()))
    });
    Some(FailureCard {
        kind: failed.kind,
        title,
        detail: notice.text.clone(),
        billing_url,
        resets_at,
        keys,
    })
}

fn present(value: Option<&Value>) -> Option<&str> {
    value?.as_str().filter(|s| !s.trim().is_empty())
}
