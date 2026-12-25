//! Running shell commands and side questions against the gateway.
//!
//! Neither call is queued behind a turn or retried. The two mappings from a call result are pure,
//! so every `CallError` can be checked without a server.

use hermes_client::Client;
use hermes_client::liveness::ReclaimFence;
use hermes_client::rpc::{CallError, RpcError};
use hermes_contract::methods::{canonical, legacy};
use hermes_contract::schemas::{
    CanonicalShellExecParams, ShellExecResult, SideAgentParams, TaskIdResult,
};
use talaria_core::session::{Effect, Event};
use talaria_core::side::{RequestId, ShellOutcome};

use crate::child_flight::{Stream, record_streams};

/// Runs the two side effects through the link's one client.
pub struct SideService {
    client: Client,
    reclaim_fence: ReclaimFence,
}

impl SideService {
    /// Hold the client the service calls through.
    ///
    /// Why this constructor exists instead of building the client inside:
    /// tests must hand the service a client attached to the mock gateway.
    pub fn new(client: Client) -> Self {
        Self {
            client,
            reclaim_fence: ReclaimFence::default(),
        }
    }

    pub(crate) fn with_reclaim_fence(mut self, fence: ReclaimFence) -> Self {
        self.reclaim_fence = fence;
        self
    }

    /// Run one side effect and return the events to feed back. Other effects return nothing.
    ///
    /// `now_ms` is the app clock: read before and after a shell call for its duration, and when
    /// a side question is accepted.
    pub async fn execute(&self, effect: Effect, now_ms: impl Fn() -> u64) -> Vec<Event> {
        match effect {
            Effect::RunShell {
                session_id,
                request_id,
                command,
            } => {
                let started = now_ms();
                let params = CanonicalShellExecParams {
                    session_id: session_id.as_str().to_string(),
                    command,
                    profile: None,
                };
                if self.reclaim_fence.is_fenced(session_id.as_str()) {
                    return vec![shell_not_sent(request_id)];
                }
                let result = self
                    .client
                    .call::<canonical::shell_exec::Marker>(params)
                    .await;
                let duration_ms = now_ms().saturating_sub(started);
                record_shell_response(request_id, &result, duration_ms);
                vec![Event::ShellFinished {
                    request_id,
                    outcome: shell_outcome(result),
                    duration_ms,
                }]
            }
            Effect::AskSide {
                session_id,
                request_id,
                question,
            } => {
                let params = SideAgentParams {
                    attachments: None,
                    session_id: session_id.as_str().to_string(),
                    text: question,
                    profile: None,
                };
                if self.reclaim_fence.is_fenced(session_id.as_str()) {
                    return vec![question_not_sent(request_id)];
                }
                let result = self.client.call::<legacy::prompt_btw::Marker>(params).await;
                vec![side_reply_event(request_id, result, now_ms())]
            }
            Effect::SendPrompt { .. }
            | Effect::CancelQueued { .. }
            | Effect::ReplaceQueued { .. }
            | Effect::SteerQueued { .. }
            | Effect::Steer { .. }
            | Effect::ResolveUnknown { .. }
            | Effect::ResumeQueue { .. }
            | Effect::Interrupt { .. }
            | Effect::RespondApproval { .. }
            | Effect::RespondConnection { .. }
            | Effect::RespondClarify { .. }
            | Effect::RefuseAnswer { .. }
            | Effect::Background(_) => Vec::new(),
        }
    }
}

fn record_shell_response(
    id: RequestId,
    result: &Result<ShellExecResult, CallError>,
    duration_ms: u64,
) {
    let Some(writer) = hermes_client::record::flight() else {
        return;
    };
    let mut event = flight_recorder::Event::new("wire.shell.response");
    event.request_id = Some(id.0.to_string());
    event.attrs = serde_json::json!({
        "role": "shell",
        "method": canonical::shell_exec::NAME,
        "duration_ms": duration_ms,
        "outcome": match result {
            Ok(_) => "exited",
            Err(CallError::Rpc(_)) => "refused",
            Err(CallError::TimedOut { .. } | CallError::Unknown { .. }) => "unknown",
            Err(CallError::BadResult { .. }) => "unreadable",
            Err(_) => "not_sent",
        },
    });
    let (stdout, stderr) = match result {
        Ok(result) => {
            event.attrs["exit_code"] = result.code.into();
            (
                Stream::counted(result.stdout.len()),
                Stream::counted(result.stderr.len()),
            )
        }
        Err(_) => (Stream::default(), Stream::default()),
    };
    record_streams(&writer, event, stdout, stderr);
}

/// Identify the submitted draft and whether the request failed before handoff.
pub(crate) fn completion(event: &Event) -> Option<(RequestId, bool)> {
    match event {
        Event::ShellFinished {
            request_id,
            outcome,
            ..
        } => Some((*request_id, matches!(outcome, ShellOutcome::NotSent { .. }))),
        Event::SideNotSent { request_id, .. } => Some((*request_id, true)),
        Event::SideAccepted { request_id, .. }
        | Event::SideRefused { request_id, .. }
        | Event::SideUnknown { request_id } => Some((*request_id, false)),
        _ => None,
    }
}

/// The events for a side effect without a connected session.
#[must_use]
pub fn not_sent(effect: &Effect) -> Vec<Event> {
    match effect {
        Effect::RunShell { request_id, .. } => vec![shell_not_sent(*request_id)],
        Effect::AskSide { request_id, .. } => vec![question_not_sent(*request_id)],
        _ => Vec::new(),
    }
}

fn shell_not_sent(request_id: RequestId) -> Event {
    Event::ShellFinished {
        request_id,
        outcome: ShellOutcome::NotSent {
            not_connected: true,
        },
        duration_ms: 0,
    }
}

fn question_not_sent(request_id: RequestId) -> Event {
    Event::SideNotSent {
        request_id,
        not_connected: true,
    }
}

/// The reason a refusal is shown with: `unknown_method` for a missing method, else `data.reason`,
/// else the message, else the code.
fn refusal_reason(error: &RpcError) -> String {
    if error.is_method_not_found() {
        return "unknown_method".to_string();
    }
    error
        .reason
        .clone()
        .filter(|reason| !reason.is_empty())
        .or_else(|| Some(error.message.clone()).filter(|message| !message.is_empty()))
        .unwrap_or_else(|| error.code.to_string())
}

/// `data.detail` when it is a string.
fn refusal_detail(error: &RpcError) -> Option<String> {
    error
        .data
        .as_ref()
        .and_then(|data| data.get("detail"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

/// Map a shell call result onto its outcome.
pub fn shell_outcome(result: Result<ShellExecResult, CallError>) -> ShellOutcome {
    match result {
        Ok(result) => ShellOutcome::Ok {
            stdout: result.stdout,
            stderr: result.stderr,
            code: result.code,
        },
        Err(CallError::Rpc(error)) => ShellOutcome::Refused {
            reason: refusal_reason(&error),
            detail: refusal_detail(&error),
            rpc_code: error.code,
        },
        Err(CallError::TimedOut { .. } | CallError::Unknown { .. }) => ShellOutcome::Unknown,
        Err(CallError::BadResult { .. }) => ShellOutcome::Unreadable,
        Err(CallError::NotConnected) => ShellOutcome::NotSent {
            not_connected: true,
        },
        Err(CallError::Encode | CallError::InvalidTimeout) => ShellOutcome::NotSent {
            not_connected: false,
        },
    }
}

/// Map a side call result onto the event to reduce.
///
/// A lost or unreadable reply is `SideUnknown`: Hermes may have accepted the question, so its
/// answer can still match by question, and it is never asked again.
pub fn side_reply_event(
    id: RequestId,
    result: Result<TaskIdResult, CallError>,
    now_ms: u64,
) -> Event {
    match result {
        Ok(result) => Event::SideAccepted {
            request_id: id,
            task_id: result.task_id,
            accepted_ms: now_ms,
        },
        Err(CallError::Rpc(error)) => Event::SideRefused {
            request_id: id,
            reason: refusal_reason(&error),
            detail: refusal_detail(&error),
        },
        Err(CallError::NotConnected) => Event::SideNotSent {
            request_id: id,
            not_connected: true,
        },
        Err(CallError::Encode | CallError::InvalidTimeout) => Event::SideNotSent {
            request_id: id,
            not_connected: false,
        },
        Err(
            CallError::TimedOut { .. } | CallError::Unknown { .. } | CallError::BadResult { .. },
        ) => Event::SideUnknown { request_id: id },
    }
}
