//! One foreground handoff. Every request, including each poll, returns through
//! the app channel. The gateway owns the work and decides when it has finished.

use std::sync::atomic::Ordering;
use std::time::Duration;

use hermes_client::{CallError, Client};
// The contract exposes these native session methods under their original module.
use hermes_contract::methods::legacy::{handoff_fail, handoff_request, handoff_state};
use talaria_core::connectors::{ConnectorsEffect, ConnectorsInput};
use talaria_core::handoff::{Handoff, HandoffEffect, StartError, eligible_platforms};
use talaria_core::text::sanitize;
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinHandle;

use crate::app::{AppEffect, AppMessage, AppState, LinkView, notice_lines};
use crate::local_hermes::LocalHermes;

const UNAVAILABLE: &str = "This Hermes gateway does not offer hand-off to a messaging platform (Hermes v0.23.2 or newer does).";
const NO_LIST: &str = "Could not list messaging platforms. Try /handoff <platform> directly.";
const STOPPED: &str =
    "Stopped watching. Hermes still owns the handoff on the destination platform.";

pub(crate) struct Watch {
    session: String,
    profile: String,
    epoch: u64,
    generation: u64,
    handoff: Option<Handoff>,
    ticket: u64,
    task: Option<JoinHandle<()>>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// The only local timer spaces state reads. There is no deadline for the handoff.
enum Call {
    List,
    Request(String),
    Poll,
    Cancel(&'static str),
}

pub struct Work {
    ticket: u64,
    call: Call,
}

enum Answer {
    Platforms(String),
    Requested(handoff_request::Result),
    Status(handoff_state::Result),
    Cancelled(handoff_fail::Result),
}

pub struct Reply {
    ticket: u64,
    result: Result<Answer, String>,
}

fn attached(state: &AppState) -> Option<&str> {
    state
        .opened
        .as_ref()
        .filter(|opened| !state.session_gone && !opened.state.reclaimed())
        .map(|opened| opened.session_id.as_str())
}

/// A gateway can reuse IDs on a new link, including the same profile and session.
pub(crate) fn clear_stale(state: &mut AppState, generation: u64) {
    if let Some(watch) = &state.handoff
        && (watch.epoch != state.link_epoch.load(Ordering::SeqCst)
            || watch.generation != generation
            || watch.profile != state.profile
            || attached(state) != Some(&watch.session)
            || state.link_state != LinkView::Connected
            || state.link_failed
            || state.quitting)
    {
        state.handoff = None;
    }
}

#[inline(never)]
pub(crate) fn start(
    state: &mut AppState,
    argument: &str,
    busy: bool,
    generation: u64,
) -> Vec<AppEffect> {
    let Some(session) = attached(state) else {
        return vec![notice_lines(&crate::commands::no_session_notice("handoff"))];
    };
    if state.link_state != LinkView::Connected || state.link_failed {
        return vec![notice_lines("Reconnect to Hermes before using /handoff.")];
    }
    if state
        .handoff
        .as_ref()
        .is_some_and(|watch| watch.handoff.is_some())
    {
        return vec![notice_lines(
            "A handoff is already in progress. Press Esc to cancel or stop watching.",
        )];
    }
    let mut effects = Vec::new();
    let (handoff, call) = if !busy && argument.is_empty() {
        (None, Call::List)
    } else {
        let handoff = match Handoff::start(argument, busy) {
            Ok(handoff) => handoff,
            Err(StartError::Busy) => {
                return vec![notice_lines("Finish the current turn before /handoff.")];
            }
            Err(StartError::InvalidPlatform) => {
                return vec![notice_lines("Use /handoff [platform].")];
            }
        };
        effects.push(notice_lines(
            "Hermes runs one summary turn on the destination platform. This uses tokens.",
        ));
        let call = Call::Request(handoff.platform().into());
        (Some(handoff), call)
    };
    state.handoff = Some(Box::new(Watch {
        session: session.into(),
        profile: state.profile.clone(),
        epoch: state.link_epoch.load(Ordering::SeqCst),
        generation,
        handoff,
        ticket: 0,
        task: None,
    }));
    effects.push(issue(state, call));
    effects
}

fn issue(state: &mut AppState, call: Call) -> AppEffect {
    let ticket = state.next_op();
    if let Some(watch) = &mut state.handoff {
        // A cancel can supersede a poll already in flight or waiting in the channel.
        if let Some(task) = watch.task.take() {
            task.abort();
        }
        watch.ticket = ticket;
    }
    AppEffect::Handoff(Work { ticket, call })
}

pub(crate) fn escape(state: &mut AppState) -> Vec<AppEffect> {
    let Some(handoff) = state
        .handoff
        .as_mut()
        .and_then(|watch| watch.handoff.as_mut())
    else {
        state.handoff = None;
        return Vec::new();
    };
    match handoff.escape() {
        Some(effect) => react(state, effect),
        None => Vec::new(),
    }
}

fn finish(state: &mut AppState, notice: &str) -> Vec<AppEffect> {
    state.handoff = None;
    vec![notice_lines(&sanitize(notice)), AppEffect::Redraw]
}

#[inline(never)]
fn react(state: &mut AppState, effect: HandoffEffect) -> Vec<AppEffect> {
    match effect {
        HandoffEffect::Cancel { reason } => vec![issue(state, Call::Cancel(reason))],
        HandoffEffect::Running => vec![
            notice_lines("Handoff running. Press Esc to stop watching while Hermes continues."),
            issue(state, Call::Poll),
        ],
        HandoffEffect::CheckState => vec![issue(state, Call::Poll)],
        HandoffEffect::Completed => {
            let (Some(watch), Some(opened)) = (&state.handoff, &state.opened) else {
                return Vec::new();
            };
            let Some(handoff) = &watch.handoff else {
                return Vec::new();
            };
            let platform = handoff.platform();
            let text = match crate::app::resume_target(state).command(&opened.stored_session_id) {
                Some(command) => format!("Continued on {platform}. Reopen here with {command}."),
                None => {
                    format!("Continued on {platform}. Reopen here from the talaria --resume list.")
                }
            };
            finish(state, &text)
        }
        HandoffEffect::Failed { reason } => finish(
            state,
            if reason.is_empty() {
                "Hermes could not complete the handoff."
            } else {
                &reason
            },
        ),
        HandoffEffect::Cancelled => finish(state, "Handoff cancelled."),
        HandoffEffect::StopWatching => finish(state, STOPPED),
    }
}

#[inline(never)]
pub(crate) fn reply(state: &mut AppState, reply: &Reply) -> Vec<AppEffect> {
    let Some(watch) = state
        .handoff
        .as_mut()
        .filter(|watch| watch.ticket == reply.ticket)
    else {
        return Vec::new();
    };
    let answer = match &reply.result {
        Err(error) => return finish(state, error),
        Ok(Answer::Platforms(text)) => return finish(state, text),
        Ok(answer) => answer,
    };
    let Some(handoff) = &mut watch.handoff else {
        return Vec::new();
    };
    let effect = match answer {
        Answer::Requested(request)
            if request.queued
                && request.session_key == watch.session
                && request.platform == handoff.platform() =>
        {
            let Some(effect) = handoff.queued() else {
                return vec![
                    notice_lines("Handoff pending. Press Esc to cancel."),
                    issue(state, Call::Poll),
                ];
            };
            effect
        }
        Answer::Status(status)
            if status.platform == handoff.platform()
                && matches!(
                    status.state.as_str(),
                    "pending" | "running" | "completed" | "failed"
                ) =>
        {
            handoff.update(status).unwrap_or(HandoffEffect::CheckState)
        }
        Answer::Cancelled(result) => handoff
            .cancelled(result)
            .unwrap_or(HandoffEffect::CheckState),
        _ => {
            return finish(
                state,
                "Hermes did not confirm this handoff. Check the destination before trying again.",
            );
        }
    };
    react(state, effect)
}

fn refusal(error: CallError) -> String {
    match error {
        CallError::Rpc(error)
            if error.code == -32601 || error.reason.as_deref() == Some("method_not_found") =>
        {
            UNAVAILABLE.into()
        }
        CallError::Rpc(error) => error.message,
        _ => {
            "Could not confirm the handoff with Hermes. Check the destination before trying again."
                .into()
        }
    }
}

async fn list_platforms(local: LocalHermes, profile: String, client: Client) -> String {
    let Some(service) =
        crate::connectors::discover_service(&local, &profile, client, Default::default()).await
    else {
        return NO_LIST.into();
    };
    let inputs = service.execute(ConnectorsEffect::LoadPlatforms, None).await;
    let [ConnectorsInput::PlatformsLoaded(Ok(reply))] = inputs.as_slice() else {
        return NO_LIST.into();
    };
    let choices = eligible_platforms(&reply.platforms);
    if choices.is_empty() {
        "No enabled messaging platform has a home channel. Use /sethome in the destination chat."
            .into()
    } else {
        format!(
            "Use /handoff <platform> with one of {}.",
            choices.join(", ")
        )
    }
}

#[inline(never)]
pub(crate) fn spawn(state: &mut AppState, work: Work, sender: UnboundedSender<AppMessage>) {
    let local = state.local_hermes();
    let Some(watch) = state
        .handoff
        .as_mut()
        .filter(|watch| watch.ticket == work.ticket)
    else {
        return;
    };
    let session_id = watch.session.clone();
    let profile = watch.profile.clone();
    let client = state
        .service
        .as_ref()
        .and_then(|service| service.client())
        .cloned();
    let generation = client.as_ref().map(Client::generation);
    watch.task = Some(tokio::spawn(async move {
        let result = if let Some(client) = client {
            if matches!(work.call, Call::Poll) {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            if Some(client.generation()) != generation {
                return;
            }
            match work.call {
                Call::List if !local.is_open() => Ok(Answer::Platforms(NO_LIST.into())),
                Call::List => Ok(Answer::Platforms(
                    list_platforms(local, profile, client).await,
                )),
                Call::Request(platform) => client
                    .call::<handoff_request::Marker>(handoff_request::Params {
                        session_id,
                        platform,
                        profile: None,
                    })
                    .await
                    .map(Answer::Requested)
                    .map_err(refusal),
                Call::Poll => client
                    .call::<handoff_state::Marker>(handoff_state::Params {
                        session_id,
                        profile: None,
                    })
                    .await
                    .map(Answer::Status)
                    .map_err(refusal),
                Call::Cancel(reason) => client
                    .call::<handoff_fail::Marker>(handoff_fail::Params {
                        session_id,
                        error: Some(reason.into()),
                        profile: None,
                    })
                    .await
                    .map(Answer::Cancelled)
                    .map_err(refusal),
            }
        } else {
            Err("Not connected to Hermes.".into())
        };
        let _ = sender.send(AppMessage::Handoff(Box::new(Reply {
            ticket: work.ticket,
            result,
        })));
    }));
}
