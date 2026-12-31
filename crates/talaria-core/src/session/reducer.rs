//! The pure transition.

use super::safety_log::{ApprovalsOffSource, format_wire_provenance};
use super::text::{
    remove_whitespace, strip_terminal_escapes, text_after_non_whitespace, trim_leading_breaks,
};
use super::{
    AssistantCell, Cell, CellId, Effect, ErrorKind, Event, FailedTurn, NoticeKind, NoticeRow,
    PromptCell, PromptKey, PromptKind, PromptState, ReasoningCell, SessionState, Settlement,
    StatusNote, TodoState, ToolApprovalOrigin, ToolCell, ToolProgress, ToolStatus, TurnOutcome,
    TurnState,
};
use hermes_contract::events::Notification;
use hermes_contract::word::Word;
use serde_json::Value;

/// Apply a live event with the elapsed milliseconds from the application clock.
pub fn update_live(state: &mut SessionState, event: Event, now_ms: u64) -> Vec<Effect> {
    let effects = apply(state, &event, Some(now_ms));
    state.times.over();
    effects
}

/// Apply one event. Total: it does not panic on a well-typed [`Event`], and it reads no clock.
pub fn update(state: &mut SessionState, event: Event) -> Vec<Effect> {
    let effects = apply(state, &event, None);
    state.times.over();
    effects
}

fn apply(state: &mut SessionState, event: &Event, live_ms: Option<u64>) -> Vec<Effect> {
    let effects = match event {
        Event::Session {
            session_id,
            frame,
            raw,
        } => {
            if session_id.as_str().is_empty() || session_id != &state.session_id {
                return Vec::new();
            }
            let name = frame.type_name().unwrap_or("");
            if name == "session.replay_gap" {
                // What finished before the gap reaches scrollback before the snapshot replaces it.
                state.needs_resume = true;
                state.seal_read_run();
                state.advance_prefix();
                return Vec::new();
            }
            if let (Some(incoming), Some(current)) =
                (&frame.replay_epoch, &state.cursor.replay_epoch)
                && incoming != current
            {
                state.needs_resume = true;
                state.seal_read_run();
                state.advance_prefix();
                return Vec::new();
            }
            if state.cursor.replay_epoch.is_none() {
                state.cursor.replay_epoch.clone_from(&frame.replay_epoch);
            }
            if let Some(seq) = frame.seq {
                if seq <= state.cursor.last_seq {
                    return Vec::new();
                }
                state.cursor.last_seq = seq;
            }
            state.events_applied = state.events_applied.wrapping_add(1);
            match &frame.notification {
                Notification::ConnectionRequest(payload) => {
                    connection_card(state, payload.clone().into(), false);
                    return Vec::new();
                }
                Notification::ConnectionUpdate(payload) => {
                    connection_card(
                        state,
                        super::ConnectionCard {
                            op_id: payload.op_id.clone(),
                            seq: payload.seq,
                            deadline_at: payload.deadline_at,
                            targets: payload.targets.clone(),
                        },
                        payload.settled,
                    );
                    return Vec::new();
                }
                _ => {}
            }
            // A running turn can precede its queue fanout; remember a new authority so
            // send-now remains bound to its original turn while that fanout is in flight.
            if name == "message.start"
                && let (Some(epoch), Some(generation)) =
                    (frame.authority_epoch, frame.execution_generation)
                && state
                    .queue
                    .generation_fence
                    .is_none_or(|(current, _)| epoch > current)
            {
                state.queue.generation_fence = Some((epoch, generation));
            }
            // A settlement of a queued row has no turn generation. It never ends the turn.
            if name == "message.complete"
                && frame.execution_generation.is_none()
                && frame.admission_id.is_some()
            {
                return Vec::new();
            }
            if name == "session.info" {
                if let Notification::SessionInfo(info) = &frame.notification
                    && info.running
                    && state.turn == TurnState::Running
                    && frame
                        .execution_generation
                        .is_none_or(|generation| state.execution_generation == Some(generation))
                    && state.turn_clock.started_at.is_none()
                    && let Some(start) = info.turn_started_at
                {
                    state.turn_clock.started_at = Some(start);
                    if let (Some(now), Some(wall)) = (live_ms, state.times.live_ms()) {
                        state.anchor_turn(now, wall as f64 / 1_000.0);
                    }
                }
                if let Some(cwd) = raw["payload"]["cwd"].as_str() {
                    state.tool_folder = Some(cwd.to_owned());
                }
                if let Some(source) = raw["payload"]["source"].as_str() {
                    state.source = Some(source.to_owned());
                }
                state
                    .usage_owner
                    .session_info(&mut state.usage, &raw["payload"]);
                let effects = crate::queue::flow::session_info(
                    state,
                    &raw["payload"],
                    frame.replay_epoch.as_deref(),
                    frame.seq,
                );
                state.advance_prefix();
                return effects;
            }
            if matches!(
                name,
                "agent.terminal.output" | "terminal.close" | "background.complete"
            ) {
                return background_frame(state, name, &raw["payload"]);
            }
            let unread = crate::queue::handed::observe(
                state,
                name,
                &raw["payload"],
                frame.execution_generation,
            );
            session(
                state,
                name,
                &raw["payload"],
                frame.execution_generation,
                frame.admission_id.as_deref(),
                matches!(frame.notification, Notification::Unknown(_)),
                live_ms,
            );
            crate::queue::handed::bring_back(state, unread);
            if name == "tool.complete" {
                background_frame(state, name, &raw["payload"])
            } else {
                Vec::new()
            }
        }
        Event::ConnectionOpened { .. } => {
            state.unknown.clear();
            // A reconnect ends an open read-only run, so no finished call waits on the new link.
            state.seal_read_run();
            Vec::new()
        }
        Event::Submit {
            text,
            display,
            submission_id,
            attachments,
        } => {
            state.suggestion = None;
            submit(state, text, display, submission_id, attachments)
        }
        Event::SubmitFailed {
            submission_id,
            reason,
        } => {
            if let Some(index) = state
                .submissions
                .iter()
                .position(|entry| &entry.id == submission_id)
            {
                state.submissions.remove(index);
                state.notice(NoticeKind::Error, reason.clone(), None);
            }
            crate::queue::flow::submit_failed(state, submission_id);
            Vec::new()
        }
        Event::SubmitDropped { submission_id } => {
            state.submissions.retain(|entry| &entry.id != submission_id);
            crate::queue::flow::submit_failed(state, submission_id);
            Vec::new()
        }
        Event::Stop => {
            state.seal_read_run();
            interrupt(state, true)
        }
        Event::Interrupt => {
            state.seal_read_run();
            interrupt(state, false)
        }
        Event::InterruptFailed => {
            state.interrupted = false;
            Vec::new()
        }
        Event::SubmitCommand {
            text,
            display,
            submission_id,
        } => {
            if text.trim().is_empty() {
                return Vec::new();
            }
            let placed = state.turn != TurnState::Running && state.submissions.is_empty();
            let expanded_paste = crate::hivecode::typed_text(text)
                .and_then(|request| expanded_paste(display, request));
            if placed {
                state.user_with_paste(display.clone(), expanded_paste.clone());
            }
            crate::queue::flow::note_submit(state, text, submission_id, placed);
            // A waiting submit draws its cell later from this text: what the person typed.
            state.submissions.push_back(super::state::Submission {
                id: submission_id.clone(),
                text: display.clone(),
                expanded_paste,
                attachments: Vec::new(),
                placed,
            });
            vec![Effect::SendPrompt {
                session_id: state.session_id.clone(),
                text: text.clone(),
                submission_id: submission_id.clone(),
                attachments: Vec::new(),
            }]
        }
        Event::Notice { kind, text } => {
            state.notice(*kind, text.clone(), None);
            Vec::new()
        }
        Event::ShellRequested { .. }
        | Event::ShellEmpty
        | Event::ShellFinished { .. }
        | Event::SideAsked { .. }
        | Event::SideUsage
        | Event::SideAccepted { .. }
        | Event::SideRefused { .. }
        | Event::SideNotSent { .. }
        | Event::SideUnknown { .. }
        | Event::SideClock { .. } => crate::side::reduce::apply(state, event),
        Event::QueueCallResult { .. }
        | Event::QueueCallRefused { .. }
        | Event::QueueCallUnknown { .. }
        | Event::SteerResult(_)
        | Event::QueueResumed { .. }
        | Event::QueueReconcileDue { .. } => crate::queue::flow::on_event(state, event),
        Event::HermesCommand { cell } => {
            state.hermes_command(cell.clone());
            Vec::new()
        }
        Event::Background(event) => {
            let produced = crate::background::update(state.background_mut(), event.clone());
            fold_background(state, produced)
        }
        _ => {
            let before = approval_apply_snapshot(state, event);
            let effects = super::prompts::apply(state, event);
            record_approval_apply(state, event, before);
            effects
        }
    };
    state.advance_prefix();
    effects
}

fn connection_card(state: &mut SessionState, incoming: super::ConnectionCard, settled: bool) {
    match &state.connection_card {
        Some(current) if current.op_id != incoming.op_id => {}
        Some(_) if settled => state.connection_card = None,
        Some(current) if incoming.seq <= current.seq => {}
        None if settled => {}
        _ => state.connection_card = Some(incoming),
    }
}

fn background_frame(state: &mut SessionState, name: &str, payload: &Value) -> Vec<Effect> {
    use crate::background::BackgroundEvent;
    let now_ms = state.background().now_ms();
    let event = match name {
        "agent.terminal.output" => payload["process_id"]
            .as_str()
            .zip(payload["chunk"].as_str())
            .map(|(process_id, chunk)| BackgroundEvent::TerminalOutput {
                process_id: process_id.to_owned(),
                chunk: chunk.to_owned(),
                now_ms,
            }),
        "terminal.close" => {
            payload["process_id"]
                .as_str()
                .map(|process_id| BackgroundEvent::TerminalClosed {
                    process_id: process_id.to_owned(),
                })
        }
        "background.complete" => payload["task_id"]
            .as_str()
            .zip(payload["text"].as_str())
            .map(|(task_id, text)| BackgroundEvent::BgCompleted {
                task_id: task_id.to_owned(),
                text: text.to_owned(),
                now_ms,
            }),
        "tool.complete" => payload["name"]
            .as_str()
            .map(|name| BackgroundEvent::ToolCompleted {
                name: name.to_owned(),
                now_ms,
            }),
        _ => None,
    };
    let Some(event) = event else {
        return Vec::new();
    };
    let produced = crate::background::update(state.background_mut(), event);
    let effects = fold_background(state, produced);
    state.advance_prefix();
    effects
}

/// Queue a prompt of this client and ask for it to be sent.
///
/// An idle session draws the user cell at once. A busy one draws it when the prompt starts.
pub(crate) fn submit(
    state: &mut SessionState,
    text: &str,
    display: &str,
    submission_id: &str,
    attachments: &[crate::attachments::Attachment],
) -> Vec<Effect> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let placed = state.turn != TurnState::Running && state.submissions.is_empty();
    note_submission(state, text, display, submission_id, attachments, placed);
    vec![Effect::SendPrompt {
        session_id: state.session_id.clone(),
        text: text.to_owned(),
        submission_id: submission_id.to_owned(),
        attachments: attachments.to_vec(),
    }]
}

/// Take over a submit whose user cell is on the screen already, after the session was read again
/// from Hermes. The cell is added once more to this state only, and nothing is sent.
pub fn restore_submit(
    state: &mut SessionState,
    text: &str,
    display: &str,
    submission_id: &str,
    attachments: &[crate::attachments::Attachment],
) {
    note_submission(state, text, display, submission_id, attachments, true);
    state.advance_prefix();
}

fn note_submission(
    state: &mut SessionState,
    text: &str,
    display: &str,
    submission_id: &str,
    attachments: &[crate::attachments::Attachment],
    placed: bool,
) {
    let expanded_paste = expanded_paste(display, crate::hivecode::shown_text(text));
    if placed {
        state.user_with_paste(display.to_owned(), expanded_paste.clone());
    }
    crate::queue::flow::note_submit(state, text, submission_id, placed);
    if let Some(entry) = state
        .queue
        .ledger
        .get_mut(&crate::queue::SubmissionId(submission_id.to_owned()))
    {
        entry.attachments = attachments
            .iter()
            .map(|attachment| {
                serde_json::json!({
                    "path": attachment.path, "mime": attachment.mime,
                })
            })
            .collect();
    }
    state.submissions.push_back(super::state::Submission {
        id: submission_id.to_owned(),
        text: display.to_owned(),
        expanded_paste,
        attachments: attachments.to_vec(),
        placed,
    });
}

fn expanded_paste(display: &str, user_text: &str) -> Option<std::sync::Arc<str>> {
    (display.contains("[Pasted text #") && display != user_text).then(|| user_text.into())
}

/// Apply background follow-ups. Notices and result cells stay in the session. An interrupt uses
/// the turn path. Everything else is handed to the application.
fn fold_background(
    state: &mut SessionState,
    produced: Vec<crate::background::BackgroundEffect>,
) -> Vec<Effect> {
    use crate::background::{BackgroundEffect, NoticeLevel, StopOrigin};
    let mut out = Vec::new();
    for effect in produced {
        match effect {
            BackgroundEffect::InsertNotice { level, text } => {
                let kind = match level {
                    NoticeLevel::Info => NoticeKind::System,
                    NoticeLevel::Warning => NoticeKind::Warning,
                    NoticeLevel::Error => NoticeKind::Error,
                };
                state.notice(kind, text, None);
            }
            BackgroundEffect::InsertResult { cell } => {
                state.insert_final(Cell::Background(cell));
            }
            BackgroundEffect::Interrupt { origin } => {
                out.extend(interrupt(state, origin == StopOrigin::Command));
            }
            other => out.push(Effect::Background(other)),
        }
    }
    out
}

/// Ask Hermes to stop the running turn. Nothing happens unless a turn runs with a known
/// generation.
pub(crate) fn interrupt(state: &mut SessionState, hold_queue: bool) -> Vec<Effect> {
    state.drafting = None;
    if let (TurnState::Running, Some(execution_generation)) =
        (&state.turn, state.execution_generation)
    {
        state.interrupted = true;
        vec![Effect::Interrupt {
            session_id: state.session_id.clone(),
            execution_generation,
            hold_queue,
        }]
    } else {
        Vec::new()
    }
}

fn session(
    state: &mut SessionState,
    name: &str,
    payload: &Value,
    generation: Option<i64>,
    admission: Option<&str>,
    unknown: bool,
    live_ms: Option<u64>,
) {
    // The drafted tool name ends when the call starts (even while latched, so a stale name
    // never shows) or the turn ends. It is set only while no interrupt is latched.
    if matches!(
        name,
        "tool.start" | "message.start" | "message.complete" | "error"
    ) {
        state.drafting = None;
    }
    note_council(state, name, payload);
    // Count even progress, an unmatched completion and events that make no transcript cell.
    if name.starts_with("tool.") || name == "subagent.tool" {
        state.tool_events = state.tool_events.saturating_add(1);
        if let Some((_, failed)) = &mut state.failed_turn {
            failed.tool_events = state.tool_events;
        }
    }
    if name == "tool.generating" {
        if !state.interrupted {
            state.drafting = payload
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned);
        }
        return;
    }
    if state.interrupted
        && matches!(
            name,
            "message.delta"
                | "message.interim"
                | "reasoning.delta"
                | "reasoning.available"
                | "thinking.delta"
                | "tool.start"
                | "tool.progress"
                | "tool.complete"
        )
        && !(name == "tool.complete" && completes_server_tool(state, payload))
    {
        return;
    }
    match name {
        "btw.complete" => crate::side::reduce::btw_complete(state, payload),
        "message.start" => {
            // A replayed start for an already open turn cannot erase earlier tool evidence.
            let observed = state.turn != TurnState::Running
                || generation
                    .zip(state.execution_generation)
                    .is_some_and(|(new, old)| new > old);
            let clock = if observed {
                super::times::TurnClock::live(live_ms)
            } else {
                state.turn_clock
            };
            if observed {
                // A turn whose end was never seen leaves what its advisors said.
                state.fold_council(None);
            }
            state.begin_turn();
            state.turn_id = nonblank(payload, "turn_id").map(str::to_owned);
            state.author_started(payload);
            state.turn_clock = clock;
            state.observed_from_start = observed;
            state.execution_generation = generation;
            state.interrupted = false;
            state.activity = None;
            // Hermes marks a turn it started itself with a display kind and text. That turn draws
            // one notice that keeps what Hermes handed the agent, and never a prompt cell.
            let injected = match crate::session::injected::classify_user_row(
                nonblank(payload, "display_kind"),
                nonblank(payload, "display_text"),
                payload["text"].as_str().unwrap_or_default(),
            ) {
                crate::session::injected::UserRow::Injected { label, body } => {
                    crate::session::injected::push_injected(
                        state,
                        nonblank(payload, "display_kind"),
                        payload["notification_category"].as_str(),
                        label,
                        body,
                    );
                    true
                }
                crate::session::injected::UserRow::Skip => true,
                crate::session::injected::UserRow::Typed(_) => false,
            };
            crate::queue::flow::start_cell(state, admission, injected);
        }
        "message.delta" => match payload.get("text") {
            Some(Value::Null) => {
                state.seal_assistant();
                state.times.reply_over();
            }
            Some(Value::String(text)) if !text.is_empty() => {
                match state.turn {
                    TurnState::Idle => state.turn = TurnState::Running,
                    TurnState::Finished(_) => state.begin_turn(),
                    TurnState::Running => {}
                }
                state.seal_reasoning();
                state.streamed();
                let text = if state.assistant.is_none() {
                    trim_leading_breaks(text)
                } else {
                    text
                };
                if !text.is_empty() {
                    if let Some(index) = state.assistant {
                        if let Cell::Assistant(cell) = &mut state.cells[index] {
                            cell.text.push_str(text);
                        }
                    } else {
                        add_assistant(state, text.to_owned(), false, false, false);
                    }
                }
            }
            _ => {}
        },
        "message.interim" => {
            if let Some(text) = payload["text"].as_str() {
                state.streamed();
                if payload["already_streamed"].as_bool() == Some(true) {
                    if let Some(index) = state.assistant.take() {
                        if let Cell::Assistant(cell) = &mut state.cells[index] {
                            // An empty text ends the answer that was streamed.
                            if !text.trim().is_empty() && cell.text.trim() != text.trim() {
                                cell.text = text.to_owned();
                            }
                            cell.sealed = true;
                            cell.interim = true;
                        }
                    } else if !text.trim().is_empty() {
                        add_assistant(state, text.to_owned(), true, true, false);
                    }
                } else {
                    state.seal_assistant();
                    add_assistant(state, text.to_owned(), true, true, false);
                }
                state.times.reply_over();
            }
        }
        "reasoning.delta" | "reasoning.available" => {
            if name == "reasoning.available"
                && (state.had_reasoning
                    || payload["text"]
                        .as_str()
                        .map(str::trim)
                        .filter(|t| !t.is_empty())
                        .and_then(|text| {
                            state.assistant.and_then(|idx| match &state.cells[idx] {
                                Cell::Assistant(cell) => Some(cell.text.trim().starts_with(text)),
                                _ => None,
                            })
                        })
                        .unwrap_or(false))
            {
                return;
            }
            state.seal_assistant();
            state.times.reply_over();
            if let Some(text) = payload["text"].as_str().filter(|text| !text.is_empty()) {
                state.streamed();
                state.had_reasoning = true;
                if let Some(index) = state.reasoning {
                    if let Cell::Reasoning(cell) = &mut state.cells[index] {
                        cell.text.push_str(text);
                    }
                } else {
                    state.reasoning = Some(state.cells.len());
                    state.cells.push(Cell::Reasoning(ReasoningCell {
                        id: state.next_id(),
                        text: text.to_owned(),
                        sealed: false,
                        latest_step: false,
                        no_reply: false,
                    }));
                }
            }
        }
        "thinking.delta" => {
            if let Some(text) = payload["text"].as_str() {
                state.activity = (!text.is_empty()).then(|| text.to_owned());
                if state.activity.is_some() {
                    // The newest word from Hermes names the step.
                    state.status_step = None;
                }
            }
        }
        "message.complete" => {
            let is_open = !matches!(state.turn, TurnState::Finished(_));
            complete(state, payload, live_ms);
            if is_open {
                state
                    .turn_costs
                    .turn_ended(admission.filter(|_| generation.is_some()));
                state.author_finished(payload);
            }
        }
        "tool.start" | "tool.complete" => {
            state.times.reply_over();
            tool(state, name, payload);
        }
        "tool.progress" => {
            if let Some(index) = payload["tool_id"]
                .as_str()
                .and_then(|id| state.tools.get(id))
                .copied()
                && let Cell::Tool(cell) = &mut state.cells[index]
                && cell.status == ToolStatus::Running
                && let Some(progress) = payload["progress"].as_f64()
            {
                cell.progress = Some(ToolProgress {
                    progress,
                    total: payload["total"].as_f64(),
                    percent: payload["percent"].as_i64(),
                    message: string(payload, "message"),
                });
            }
        }
        "todo.updated" => {
            if let (Some(revision), Some(todos)) =
                (payload["revision"].as_i64(), payload["todos"].as_array())
                && state
                    .todo
                    .as_ref()
                    .is_none_or(|todo| revision >= todo.revision)
            {
                state.todo = Some(TodoState {
                    revision,
                    todos: todos.clone(),
                });
            }
        }
        "status.update" => {
            if let Some(text) = payload["text"].as_str() {
                if text.is_empty() {
                    state.status = None;
                    state.status_step = None;
                } else {
                    let note = StatusNote {
                        kind: payload["kind"].as_str().unwrap_or("").to_owned(),
                        text: text.to_owned(),
                    };
                    status_line(state, &note);
                    if state.status.as_ref() != Some(&note) {
                        state.status = Some(note.clone());
                        state.status_log.push(note);
                        if state.status_log.len() > 50 {
                            state.status_log.remove(0);
                        }
                    }
                }
            }
        }
        "notification.show" => {
            if let Some(text) = payload["text"].as_str().filter(|text| !text.is_empty()) {
                let row = NoticeRow {
                    text: text.to_owned(),
                    level: payload["level"].as_str().unwrap_or("").to_owned(),
                    kind: payload["kind"].as_str().unwrap_or("").to_owned(),
                    key: payload["key"].as_str().map(str::to_owned),
                    id: payload["id"].as_str().map(str::to_owned),
                    detail: payload["detail"].as_str().map(str::to_owned),
                    ttl_ms: payload["ttl_ms"].as_i64(),
                };
                let previous = match row.key.as_deref() {
                    Some(key) => state.notices.by_key(key),
                    None => state.notices.keyless(),
                }
                .cloned();
                let sign_in = row
                    .key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("login:"));
                let text_changed = previous.as_ref().is_none_or(|old| old.text != row.text);
                if text_changed || !sign_in {
                    state.notices.apply_show(row.clone());
                }
                if text_changed {
                    let kind = match row.level.as_str() {
                        "error" => NoticeKind::Error,
                        "warn" => NoticeKind::Warning,
                        _ => NoticeKind::System,
                    };
                    if matches!(row.level.as_str(), "warn" | "error") || sign_in {
                        let text = if sign_in {
                            format!("{}\nType /copy link to copy it.", row.text)
                        } else {
                            row.text
                        };
                        state.notice(kind, text, None);
                    }
                    if let Some(detail) = row.detail.filter(|detail| !detail.is_empty()) {
                        state.notice(kind, detail, None);
                    }
                }
            }
        }
        "notification.clear" => {
            if let Some(key) = payload["key"].as_str() {
                state.notices.apply_clear(key);
            }
        }
        "session.usage" => {
            super::usage::merge_usage(&mut state.usage, payload, true);
            state.usage_owner.reading(&mut state.usage, payload);
        }
        "approval.request" | "clarify.request" | "approval.settled" | "clarify.settled" => {
            if name.ends_with(".request") {
                // The turn stops to ask. What it wrote so far is final, so it reaches scrollback
                // and can be read while the card waits; text after the answer starts a new cell.
                state.seal_assistant();
                state.seal_reasoning();
                state.seal_read_run();
            }
            let settled_before = if name == "approval.settled" {
                approval_settled_snapshot(state, payload)
            } else {
                None
            };
            super::prompts::session(state, name, payload);
            if let Some(before) = settled_before {
                record_approval_settled(state, before);
            }
            if name.ends_with(".request") {
                note_prompt_tool(state, payload);
            }
        }
        "approval.cancelled" => {
            let open_before = open_approval_snapshots(state);
            super::prompts::cancel_approvals(state, payload);
            record_approvals_cancelled(state, open_before, payload["reason"].as_str());
        }
        "error" => {
            if let Some(text) = payload["message"].as_str() {
                state.notice(NoticeKind::Error, text.to_owned(), None);
            }
        }
        "agent.print" => {
            if let Some(text) = payload["text"]
                .as_str()
                .map(str::trim)
                .filter(|text| !text.is_empty() && !is_routing_line(text))
            {
                state.notice(NoticeKind::System, text.to_owned(), None);
                if is_interrupt_line(text) {
                    // The gateway already said where the turn stopped; the generic line would
                    // repeat it.
                    state.interrupt_notice = true;
                }
            }
        }
        "review.summary" => {
            if let Some(text) = payload["text"]
                .as_str()
                .map(str::trim)
                .filter(|text| !text.is_empty())
            {
                state.notice(NoticeKind::System, text.to_owned(), None);
            }
        }
        "prompt.suggestion" => {
            // The turn has no name here when it began before the session was opened.
            let last_turn = state
                .turn_id
                .as_deref()
                .is_none_or(|last| nonblank(payload, "turn_id") == Some(last));
            let current = last_turn && state.turn != TurnState::Running;
            if current {
                state.suggestion = nonblank(payload, "text")
                    .map(str::trim)
                    .filter(|text| is_plain_prompt(text))
                    .map(str::to_owned);
            }
        }
        "plugin.card" => {
            crate::session::injected::draw_plugin_card(state, payload["text"].as_str());
        }
        "session.reclaimed" => {
            let target = nonblank(payload, "session_id");
            if target.is_none_or(|id| id == state.session_id.as_str()) {
                state.reclaim(nonblank(payload, "stored_session_id"));
            }
        }
        _ if super::prompts::settles(state, name, payload) => {
            super::prompts::session(state, name, payload);
        }
        _ if !unknown || hermes_contract::events::is_known_undrawn(name) => {}
        _ => {
            let safe = if !name.is_empty()
                && name.len() <= 64
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            {
                name
            } else {
                "an unnamed type"
            };
            if state.unknown.len() < 8 && !state.unknown.iter().any(|seen| seen == safe) {
                // A newer Hermes has more events, and a person can do nothing about it, so nothing is
                // said. A recording has them.
                state.unknown.push(safe.to_owned());
            }
        }
    }
}

/// The most characters of a suggested prompt. Hermes keeps to 120.
const SUGGESTION_CHARS: usize = 200;

/// Whether a suggestion is one line that this client would send as it stands. A slash or an
/// exclamation mark at its start would make it a command here.
fn is_plain_prompt(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with(['/', '!'])
        && crate::providers::text::clean(text)
        && text.chars().count() <= SUGGESTION_CHARS
}

/// The most characters a status line keeps as the step. The row cuts it to its width.
const STEP_MAX_CHARS: usize = 200;

/// Record what the advisor models of the running turn did.
///
/// After a stop Hermes still sends their texts and the aggregator's name, so this runs before a
/// stopped turn's own events are dropped.
fn note_council(state: &mut SessionState, name: &str, payload: &Value) {
    if let "moa.progress" | "moa.reference" | "moa.phase" | "moa.aggregating" = name {
        if state.reclaimed || matches!(state.turn, TurnState::Finished(_)) {
            return;
        }
        state.turn = TurnState::Running;
        if state.council.is_none() {
            let mut council = super::Council::new();
            if state.resumed_running {
                // The first round comes before the first tool.
                council.missed(!state.tools.is_empty() || resumed_turn_ran_tools(state));
            }
            state.council = Some(Box::new(council));
        }
    }
    let Some(council) = &mut state.council else {
        return;
    };
    match name {
        "moa.progress" => council.progress(payload),
        "moa.reference" => council.reference(payload),
        "moa.phase" => council.phase(payload),
        "moa.aggregating" => council.aggregating(payload),
        "tool.start" | "tool.complete" => council.tool_ran(),
        "message.delta" | "message.interim" if nonblank(payload, "text").is_some() => {
            council.reply_streamed();
        }
        "status.update" if payload["kind"] == "fallback" => council.model_changed(),
        _ => {}
    }
}

/// Whether a completed turn ended with an answer. Hermes completes some turns with a notice of
/// its own in place of one, and then gives a failure reason. A full disk is no such case: the
/// answer is there and only could not be stored.
fn ended_with_answer(state: &SessionState, payload: &Value) -> bool {
    if nonblank(payload, "failure_reason").is_some_and(|reason| reason != "disk_full") {
        return false;
    }
    let start = state.turn_start.min(state.cells.len());
    nonblank(payload, "text").is_some()
        || state.cells[start..]
            .iter()
            .any(|cell| matches!(cell, Cell::Assistant(reply) if !reply.interim && !reply.text.trim().is_empty()))
}

/// A `lifecycle` or `fallback` line names the running turn's step. A `warn` or `fallback` line is
/// also drawn in the conversation as one notice, unless the status notice just before it has the
/// same text: a warning and a fallback line saying the same thing read as one line.
fn status_line(state: &mut SessionState, note: &StatusNote) {
    if matches!(note.kind.as_str(), "lifecycle" | "fallback")
        && state.turn == TurnState::Running
        && let Some(line) = first_line(&note.text)
    {
        state.status_step = Some(line);
    }
    let kind = match note.kind.as_str() {
        "warn" => NoticeKind::Warning,
        "fallback" => NoticeKind::System,
        _ => return,
    };
    let text = note.text.trim();
    let repeat = matches!(state.cells.last(),
        Some(Cell::Notice(last))
            if matches!(last.kind, NoticeKind::Warning | NoticeKind::System) && last.text == text);
    if !text.is_empty() && !repeat {
        state.notice(kind, text.to_owned(), None);
    }
}

/// The first line with text, its runs of whitespace collapsed, cut to [`STEP_MAX_CHARS`].
fn first_line(text: &str) -> Option<String> {
    let line = text
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .find(|line| !line.is_empty())?;
    if line.chars().count() <= STEP_MAX_CHARS {
        return Some(line);
    }
    let mut cut: String = line.chars().take(STEP_MAX_CHARS - 1).collect();
    cut.push('\u{2026}');
    Some(cut)
}

/// Remember the tool an approval names, so only that tool's row waits for the answer.
fn note_prompt_tool(state: &mut SessionState, payload: &Value) {
    let (Some(prompt_id), Some(generation), Some(tool)) = (
        nonblank(payload, "prompt_id"),
        payload["execution_generation"].as_i64(),
        nonblank(payload, "tool_name").map(str::trim),
    ) else {
        return;
    };
    let key = PromptKey {
        session_id: state.session_id.clone(),
        prompt_id: prompt_id.to_owned(),
        execution_generation: generation,
    };
    if state.prompts.contains_key(&key) {
        state.note_prompt_tool(key, tool);
    }
}

fn add_assistant(
    state: &mut SessionState,
    text: String,
    sealed: bool,
    interim: bool,
    transformed: bool,
) {
    if !sealed {
        state.assistant = Some(state.cells.len());
    }
    let id = state.next_id();
    state.times.note_reply(id);
    state.cells.push(Cell::Assistant(AssistantCell {
        id,
        text,
        sealed,
        interim,
        transformed,
    }));
}

fn complete(state: &mut SessionState, payload: &Value, live_ms: Option<u64>) {
    super::usage::merge_usage(&mut state.usage, payload, false);
    state.usage_owner.turn_ended(&mut state.usage);
    if matches!(state.turn, TurnState::Finished(_)) {
        return;
    }
    // A reasoning block final before this event may already be in scrollback, or drawn and
    // cached, so it never changes again.
    let sealed: Vec<CellId> = state
        .cells
        .iter()
        .filter_map(|cell| match cell {
            Cell::Reasoning(block) if cell.is_final() => Some(block.id),
            _ => None,
        })
        .collect();
    if state.interrupted {
        finish_turn(state, TurnOutcome::Interrupted, live_ms);
        return;
    }
    let outcome = match payload.get("status").unwrap_or(&Value::Null) {
        Value::Null => TurnOutcome::Completed,
        status if status == "complete" => TurnOutcome::Completed,
        status if status == "interrupted" => TurnOutcome::Interrupted,
        status if status == "error" => TurnOutcome::Failed,
        _ => TurnOutcome::Unknown,
    };
    state.seal_reasoning();
    if !state.had_reasoning
        && let Some(text) = nonblank(payload, "reasoning")
            .map(|text| unseen_reasoning(state, text))
            .filter(|text| !text.is_empty())
    {
        // Reasoning comes before the reply it led to. A reply that streamed is still open
        // here, so the block goes in front of it; otherwise it goes last, before
        // `complete_text` adds the reply. Hermes sends only the latest step's reasoning, so in
        // a turn that ran tools the block is marked as that late recap.
        let at = state
            .assistant
            .filter(|index| *index >= state.final_prefix)
            .unwrap_or(state.cells.len());
        let cell = Cell::Reasoning(ReasoningCell {
            id: state.next_id(),
            text,
            sealed: true,
            latest_step: !state.tools.is_empty() || resumed_turn_ran_tools(state),
            no_reply: false,
        });
        state.insert_cell_at(at, cell);
        state.had_reasoning = true;
    }
    match outcome {
        TurnOutcome::Completed => {
            complete_text(state, payload);
            let answered = ended_with_answer(state, payload);
            if let Some(council) = &mut state.council {
                council.answered = answered;
            }
            let start = state.turn_start.min(state.cells.len());
            super::cell::mark_unanswered_reasoning_except(&mut state.cells[start..], &sealed);
        }
        TurnOutcome::Interrupted => {}
        TurnOutcome::Unknown => {
            complete_text(state, payload);
            let said = serde_json::from_value::<Word>(payload["status"].clone());
            let said = said.map_or_else(|_| String::new(), |word| format!(": {word}"));
            state.notice(
                NoticeKind::Diagnostic,
                format!("Hermes ended the turn{said}."),
                None,
            );
        }
        TurnOutcome::Failed => {
            // Hermes marks an error reply partial when its text is the answer produced before
            // the failure, not the error itself. Keep it ahead of the notice unless this turn
            // already shows a reply.
            if payload["partial"] == Value::Bool(true)
                && let Some(reply) = nonblank(payload, "text")
            {
                let start = state.turn_start.min(state.cells.len());
                let answered = state.cells[start..]
                    .iter()
                    .any(|cell| matches!(cell, Cell::Assistant(_)));
                if !answered {
                    add_assistant(state, reply.to_owned(), true, false, false);
                }
            }
            let detail = payload["error_surface"]
                .as_object()
                .map(|value| Value::Object(value.clone()));
            let kind = ErrorKind::for_layer(payload["error_surface"]["layer"].as_str());
            state.classify_next_notice(kind);
            if safety_refusal(payload) {
                // The readable text explains the refusal; `error` holds only the provider's code
                // and detail. A partial text is the answer, already drawn above.
                let text = nonblank(payload, "text")
                    .filter(|_| payload["partial"] != Value::Bool(true))
                    .unwrap_or(super::cell::SAFETY_REFUSAL_NOTICE);
                state.refusal_notice(text.to_owned(), detail);
            } else {
                state.failed_turn = Some((
                    state.next_id(),
                    FailedTurn {
                        recording: None,
                        kind,
                        surface: detail.clone(),
                        billing: payload
                            .get("billing")
                            .filter(|value| value.is_object())
                            .cloned(),
                        observed_from_start: state.observed_from_start && !state.resumed_running,
                        tool_events: state.tool_events,
                        queued_behind: state.has_waiting_prompt(),
                    },
                ));
                let text = nonblank(payload, "error")
                    .or_else(|| nonblank(payload, "text"))
                    .or_else(|| nonblank(payload, "failure_reason"))
                    .unwrap_or("Hermes could not finish the turn.");
                state.notice(NoticeKind::Error, text.to_owned(), detail);
            }
        }
    }
    if let Some(text) = nonblank(payload, "warning") {
        state.notice(NoticeKind::Warning, text.to_owned(), None);
    }
    finish_turn(state, outcome, live_ms);
}

fn finish_turn(state: &mut SessionState, outcome: TurnOutcome, live_ms: Option<u64>) {
    state.seal_all();
    state.seal_read_run();
    state.fold_council(Some(outcome));
    if let Some(now) = live_ms
        && matches!(outcome, TurnOutcome::Completed | TurnOutcome::Interrupted)
    {
        let elapsed = state.turn_elapsed_ms(now);
        let text = super::cell::turn_receipt(
            &state.cells[state.turn_start..],
            outcome == TurnOutcome::Interrupted,
            elapsed,
            state.usage.last_turn_tokens,
        );
        state.notice(NoticeKind::TurnReceipt, text, None);
    } else if outcome == TurnOutcome::Interrupted {
        interrupted_notice(state);
    }
    state.turn = TurnState::Finished(outcome);
    state.end_step();
}

/// Whether a turn that a snapshot showed already running had run tools before the snapshot: a
/// tool cell after the cell that started the turn. The live tool map starts empty after a
/// snapshot, so it cannot say.
fn resumed_turn_ran_tools(state: &SessionState) -> bool {
    state.resumed_running && turn_ran_tools(&state.cells, state.turn_start)
}

/// Whether a tool ran in the turn that ends before `end`: a tool cell after the cell that
/// started the turn.
pub(super) fn turn_ran_tools(cells: &[Cell], end: usize) -> bool {
    cells[..end.min(cells.len())]
        .iter()
        .rev()
        .take_while(|cell| !cell.starts_turn())
        .any(|cell| matches!(cell, Cell::Tool(_)))
}

/// The end-of-turn reasoning without the paragraphs this turn has already shown as reply text.
/// Some models report the commentary they wrote before their last tool call as part of the
/// turn's reasoning; drawing it again under a thinking heading would only repeat a line the
/// reader has just seen. Empty when nothing new is left.
fn unseen_reasoning(state: &SessionState, text: &str) -> String {
    let start = state.turn_start.min(state.cells.len());
    let shown: Vec<&str> = state.cells[start..]
        .iter()
        .filter_map(|cell| match cell {
            Cell::Assistant(reply) => Some(reply.text.trim()),
            _ => None,
        })
        .filter(|reply| !reply.is_empty())
        .collect();
    text.replace("\r\n", "\n")
        .split("\n\n")
        .map(str::trim)
        .filter(|paragraph| !paragraph.is_empty())
        .filter(|paragraph| !shown.iter().any(|reply| reply.contains(paragraph)))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Whether a gateway print announces an interruption. Hermes prints these lines from its agent
/// loop (`agent/turn_api_call.py`, `agent/tool_executor.py`), for example
/// "\u{26a1} Interrupted during API call.", with an optional log prefix in front.
fn is_interrupt_line(text: &str) -> bool {
    text.contains('\u{26a1}') && text.to_lowercase().contains("interrupt")
}

/// Whether a gateway print only says by which way a call goes. Hermes prints one before each call
/// of a tool that it loads on demand (`agent/turn_tool_validation.py`). The call itself follows
/// and names the tool, and a line between two calls would keep them from drawing as one.
fn is_routing_line(text: &str) -> bool {
    text.split_once("\u{1f527} Routed deferred tool '")
        .is_some_and(|(_, rest)| rest.ends_with("' through 'tool_call'") && !rest.contains('\n'))
}

fn interrupted_notice(state: &mut SessionState) {
    if !state.interrupt_notice {
        state.notice(NoticeKind::Interrupted, "Interrupted".to_owned(), None);
        state.interrupt_notice = true;
    }
}

fn complete_text(state: &mut SessionState, payload: &Value) {
    let text = payload["text"].as_str().unwrap_or("");
    if payload["response_transformed"].as_bool() == Some(true) && !text.trim().is_empty() {
        if let Some(index) = state.assistant.take() {
            if let Cell::Assistant(cell) = &mut state.cells[index] {
                cell.text = trim_leading_breaks(text).to_owned();
                cell.sealed = true;
                cell.transformed = true;
            }
        } else {
            add_assistant(
                state,
                trim_leading_breaks(text).to_owned(),
                true,
                false,
                true,
            );
        }
        return;
    }
    let final_text = remove_whitespace(text);
    if final_text.is_empty() {
        return;
    }
    let previewed = payload["response_previewed"].as_bool() == Some(true);
    let mut shown = String::new();
    for cell in &state.cells[state.turn_start..] {
        if let Cell::Assistant(cell) = cell
            && (!cell.interim || previewed)
        {
            shown.extend(cell.text.chars().filter(|ch| !ch.is_whitespace()));
        }
    }
    if !shown.is_empty() && shown.contains(&final_text) {
        return;
    }
    let addition = if !shown.is_empty() && final_text.starts_with(&shown) {
        text_after_non_whitespace(text, shown.chars().count())
    } else {
        trim_leading_breaks(text).to_owned()
    };
    state.seal_assistant();
    add_assistant(state, addition, true, false, false);
}

/// Whether a completion belongs to a call of a tool server that is still shown as running. Such a
/// call can have changed something outside, so its end is told after a stop too: it was stopped, it
/// failed, or it came through.
fn completes_server_tool(state: &SessionState, payload: &Value) -> bool {
    payload["tool_id"]
        .as_str()
        .and_then(|id| state.tools.get(id))
        .and_then(|index| state.cells.get(*index))
        .is_some_and(|cell| {
            matches!(cell, Cell::Tool(call)
                if call.status == ToolStatus::Running
                    && super::tool_runs::server_tool(call).is_some())
        })
}

fn tool(state: &mut SessionState, name: &str, payload: &Value) {
    state.seal_assistant();
    state.seal_reasoning();
    state.status_step = None;
    state.after_tool = name == "tool.complete";
    if name == "tool.start" {
        state.activity = None;
    }
    let Some(id) = payload["tool_id"].as_str() else {
        return;
    };
    let index = if name == "tool.start" {
        if let Some(existing) = state.tools.get(id).copied()
            && let Some(Cell::Tool(cell)) = state.cells.get_mut(existing)
            && cell.status == ToolStatus::Running
        {
            cell.status = ToolStatus::Unfinished;
        }
        let folder = state.tool_folder.clone();
        push_tool_cell(state, id, payload, folder)
    } else if let Some(index) = state.tools.get(id).copied() {
        index
    } else {
        push_tool_cell(state, id, payload, None)
    };
    if name != "tool.complete" {
        return;
    }
    let now_off = state.safety_log.confirmed_approvals_off();
    let mut completed_tool: Option<(String, Option<String>, Option<ApprovalsOffSource>)> = None;
    if let Cell::Tool(cell) = &mut state.cells[index] {
        if cell.status != ToolStatus::Running {
            return;
        }
        cell.status = if payload["is_error"].as_bool() == Some(true) {
            ToolStatus::Failed
        } else {
            ToolStatus::Succeeded
        };
        if cell.context.is_none() {
            cell.context = string(payload, "context").filter(|value| !value.is_empty());
        }
        if cell.args.is_none() {
            cell.args = payload["args"]
                .as_object()
                .map(|value| Value::Object(value.clone()));
        }
        if cell.labels.is_empty() {
            cell.labels = payload["labels"].as_array().cloned().unwrap_or_default();
        }
        cell.summary = string(payload, "summary");
        let is_terminal_producer = cell.name == "terminal"
            && payload["name"].as_str() == Some("terminal")
            && args_agree(&cell.args, &payload["args"]);
        let began_on = cell.approval_origin == Some(ToolApprovalOrigin::BeganWithApprovalsOn);
        let confirmed_off = now_off.filter(|_| !began_on);
        let parsed_result =
            process_tool_result(payload.get("result"), is_terminal_producer, confirmed_off);
        cell.result = parsed_result.result_text;
        cell.approval_origin = if !is_terminal_producer {
            Some(ToolApprovalOrigin::NonTerminalCompletion)
        } else {
            parsed_result
                .confirmed_off
                .map(ToolApprovalOrigin::ConfirmedApprovalsOff)
        };
        cell.duration_s = payload["duration_s"].as_f64();
        cell.diff = payload["inline_diff"]
            .as_str()
            .map(strip_terminal_escapes)
            .filter(|text| !text.trim().is_empty());
        if parsed_result.wire_provenance.is_some() || parsed_result.confirmed_off.is_some() {
            let subject = super::tool_view::tool_view(cell)
                .subject
                .unwrap_or_else(|| cell.tool_id.clone());
            completed_tool = Some((
                subject,
                parsed_result.wire_provenance,
                parsed_result.confirmed_off,
            ));
        }
    }
    if let Some((subject, wire_provenance, cell_confirmed_off)) = completed_tool {
        if let Some(provenance) = wire_provenance {
            state
                .safety_log
                .record_tool_provenance(&subject, &provenance);
        } else if let Some(source) = cell_confirmed_off {
            state.safety_log.record_tool_approvals_off(&subject, source);
        }
    }
}

fn push_tool_cell(
    state: &mut SessionState,
    id: &str,
    payload: &Value,
    folder: Option<String>,
) -> usize {
    let index = state.cells.len();
    state.tools.insert(id.to_owned(), index);
    let began_on = state.safety_log.are_approvals_on();
    state.cells.push(Cell::Tool(ToolCell {
        id: state.next_id(),
        tool_id: id.to_owned(),
        name: payload["name"].as_str().unwrap_or("").to_owned(),
        context: string(payload, "context").filter(|value| !value.is_empty()),
        args: payload["args"]
            .as_object()
            .filter(|value| !value.is_empty())
            .map(|value| Value::Object(value.clone())),
        labels: payload["labels"].as_array().cloned().unwrap_or_default(),
        status: ToolStatus::Running,
        progress: None,
        summary: None,
        result: None,
        diff: None,
        duration_s: None,
        folder,
        approval_origin: began_on.then_some(ToolApprovalOrigin::BeganWithApprovalsOn),
    }));
    index
}

fn args_agree(start_args: &Option<Value>, complete_args: &Value) -> bool {
    let Some(start) = start_args
        .as_ref()
        .and_then(Value::as_object)
        .filter(|value| !value.is_empty())
    else {
        return true;
    };
    let Some(complete) = complete_args.as_object().filter(|value| !value.is_empty()) else {
        return true;
    };
    start == complete
}

struct ProcessedToolResult {
    result_text: Option<String>,
    wire_provenance: Option<String>,
    confirmed_off: Option<ApprovalsOffSource>,
}

fn process_tool_result(
    raw_result: Option<&Value>,
    is_terminal: bool,
    confirmed_off: Option<ApprovalsOffSource>,
) -> ProcessedToolResult {
    let (result_text, approval_value) = match raw_result {
        None | Some(Value::Null) => (None, None),
        Some(Value::String(text)) => {
            let approval = is_terminal
                .then(|| serde_json::from_str::<Value>(text).ok())
                .flatten()
                .and_then(|value| match value {
                    Value::Object(mut map) => map.remove("approval"),
                    _ => None,
                });
            (Some(text.clone()), approval)
        }
        Some(Value::Object(map)) => {
            let approval = is_terminal.then(|| map.get("approval").cloned()).flatten();
            let text = serde_json::to_string(&Value::Object(map.clone())).ok();
            (text, approval)
        }
        Some(other) => (serde_json::to_string(other).ok(), None),
    };
    if let Some(raw_approval) = approval_value {
        // A present wire `approval` field (including explicit `null`, empty/control-only text,
        // or non-string values) always owns provenance; never fall back into absent-field
        // approvals-off mode.
        let wire_provenance = raw_approval.as_str().and_then(format_wire_provenance);
        return ProcessedToolResult {
            result_text,
            wire_provenance,
            confirmed_off: None,
        };
    }
    ProcessedToolResult {
        result_text,
        wire_provenance: None,
        confirmed_off: is_terminal.then_some(confirmed_off).flatten(),
    }
}

fn prompt_label(prompt: &PromptCell) -> String {
    prompt
        .command
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .or_else(|| {
            prompt
                .description
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
        })
        .unwrap_or(prompt.key.prompt_id.as_str())
        .to_owned()
}

fn prompt_ref<'a>(state: &'a SessionState, key: &PromptKey) -> Option<&'a PromptCell> {
    let index = *state.prompts.get(key)?;
    match state.cells.get(index)? {
        Cell::Prompt(prompt) => Some(prompt),
        _ => None,
    }
}

struct ApprovalBefore {
    key: PromptKey,
    command: String,
    state: PromptState,
}

fn approval_apply_snapshot(state: &SessionState, event: &Event) -> Option<ApprovalBefore> {
    let key = match event {
        Event::AnswerAccepted { key } | Event::AnswerAlreadyResolved { key } => key,
        _ => return None,
    };
    let prompt = prompt_ref(state, key)?;
    if prompt.kind != PromptKind::Approval {
        return None;
    }
    Some(ApprovalBefore {
        key: key.clone(),
        command: prompt_label(prompt),
        state: prompt.state.clone(),
    })
}

fn record_approval_apply(state: &mut SessionState, event: &Event, before: Option<ApprovalBefore>) {
    let Some(before) = before else {
        return;
    };
    let Some(after) = prompt_ref(state, &before.key) else {
        return;
    };
    match event {
        Event::AnswerAccepted { .. }
            if after.sealed
                && matches!(after.state, PromptState::Settled(Settlement::Answered(_))) =>
        {
            let choice = match &before.state {
                PromptState::Answering(choice)
                | PromptState::Settled(Settlement::Answered(choice)) => choice.as_str(),
                _ => match &after.state {
                    PromptState::Settled(Settlement::Answered(choice)) => choice.as_str(),
                    _ => return,
                },
            };
            let choice = choice.to_owned();
            state
                .safety_log
                .record_card_local(&before.key, &before.command, &choice);
        }
        Event::AnswerAlreadyResolved { .. }
            if after.sealed
                && matches!(after.state, PromptState::Settled(Settlement::Elsewhere)) =>
        {
            state
                .safety_log
                .record_card_elsewhere(&before.key, &before.command);
        }
        _ => {}
    }
}

fn approval_settled_snapshot(state: &SessionState, payload: &Value) -> Option<ApprovalBefore> {
    let key = payload["prompt_id"]
        .as_str()
        .zip(payload["execution_generation"].as_i64())
        .map(|(id, generation)| PromptKey {
            session_id: state.session_id.clone(),
            prompt_id: id.to_owned(),
            execution_generation: generation,
        })?;
    let prompt = prompt_ref(state, &key)?;
    if prompt.kind != PromptKind::Approval {
        return None;
    }
    Some(ApprovalBefore {
        key,
        command: prompt_label(prompt),
        state: prompt.state.clone(),
    })
}

fn record_approval_settled(state: &mut SessionState, before: ApprovalBefore) {
    let Some(after) = prompt_ref(state, &before.key) else {
        return;
    };
    match (&before.state, &after.state) {
        (PromptState::Open, PromptState::Settled(Settlement::Elsewhere)) => {
            state
                .safety_log
                .record_card_elsewhere(&before.key, &before.command);
        }
        (PromptState::Answering(choice), PromptState::Settled(Settlement::Answered(_)))
            if after.sealed =>
        {
            let choice = choice.clone();
            state
                .safety_log
                .record_card_local(&before.key, &before.command, &choice);
        }
        _ => {}
    }
}

fn open_approval_snapshots(state: &SessionState) -> Vec<(PromptKey, String)> {
    state
        .cells
        .iter()
        .filter_map(|cell| match cell {
            Cell::Prompt(prompt)
                if prompt.kind == PromptKind::Approval
                    && matches!(prompt.state, PromptState::Open | PromptState::Answering(_)) =>
            {
                Some((prompt.key.clone(), prompt_label(prompt)))
            }
            _ => None,
        })
        .collect()
}

fn record_approvals_cancelled(
    state: &mut SessionState,
    open_before: Vec<(PromptKey, String)>,
    reason: Option<&str>,
) {
    for (key, command) in open_before {
        if prompt_ref(state, &key)
            .is_some_and(|prompt| matches!(prompt.state, PromptState::Settled(_)))
        {
            state
                .safety_log
                .record_card_withdrawn(&key, &command, reason);
        }
    }
}

fn string(payload: &Value, key: &str) -> Option<String> {
    payload[key].as_str().map(str::to_owned)
}
fn nonblank<'a>(payload: &'a Value, key: &str) -> Option<&'a str> {
    payload[key].as_str().filter(|text| !text.trim().is_empty())
}

/// A failed completion the model's safety filter refused. The session authority names it in
/// `failure_reason`; the standalone gateway only in the `error_surface` code.
fn safety_refusal(payload: &Value) -> bool {
    const REFUSED: &str = "content_policy_blocked";
    payload["failure_reason"].as_str() == Some(REFUSED)
        || payload["error_surface"]["code"].as_str() == Some(REFUSED)
}

#[cfg(test)]
mod safety_refusal_tests {
    use crate::session::{Cell, Effect, Event, NoticeCell, SessionId, SessionState, update};
    use hermes_contract::events::EventFrame;
    use serde_json::{Value, json};

    const SESSION: &str = "refusal-session";

    fn event(seq: u64, name: &str, payload: Value) -> Event {
        let raw = json!({"type": name, "session_id": SESSION, "seq": seq,
            "replay_epoch": "epoch", "execution_generation": 1, "payload": payload});
        let frame = EventFrame::from_params(&raw).expect("session envelope");
        Event::Session {
            session_id: SessionId::new(SESSION),
            frame,
            raw,
        }
    }

    /// The failure notices a turn ending with `payload` draws, and the effects of its completion.
    fn failed(payload: Value) -> (Vec<NoticeCell>, Vec<Effect>) {
        let mut state = SessionState::empty(SessionId::new(SESSION));
        update(&mut state, event(1, "message.start", json!({})));
        let effects = update(&mut state, event(2, "message.complete", payload));
        let notices = state
            .cells()
            .iter()
            .filter_map(|cell| match cell {
                Cell::Notice(notice) => Some(notice.clone()),
                _ => None,
            })
            .collect();
        (notices, effects)
    }

    #[test]
    fn a_descriptor_only_refusal_without_text_shows_the_stored_sentence() {
        let surface =
            json!({"layer": "provider", "code": "content_policy_blocked", "retryable": false});
        let (notices, effects) = failed(json!({"status": "error", "error_surface": surface}));
        let [notice] = notices.as_slice() else {
            panic!("expected one notice: {notices:?}")
        };
        assert!(notice.refusal);
        assert_eq!(notice.text, super::super::cell::SAFETY_REFUSAL_NOTICE);
        assert_eq!(
            notice.detail,
            Some(surface),
            "the descriptor stays with the notice"
        );
        assert!(effects.is_empty(), "a refusal is never retried");
    }

    #[test]
    fn a_refusal_named_only_by_its_failure_reason_keeps_its_readable_text() {
        let (notices, effects) = failed(json!({"status": "error",
            "text": "The provider declined this request.",
            "failure_reason": "content_policy_blocked"}));
        let [notice] = notices.as_slice() else {
            panic!("expected one notice: {notices:?}")
        };
        assert!(notice.refusal);
        assert_eq!(notice.text, "The provider declined this request.");
        assert_eq!(notice.detail, None);
        assert!(effects.is_empty());
    }

    #[test]
    fn other_failures_keep_their_own_order_and_are_never_tagged() {
        for (payload, text) in [
            (
                json!({"status": "error", "error": "rate limited", "text": "partial"}),
                "rate limited",
            ),
            (
                json!({"status": "error", "text": "legacy failure text"}),
                "legacy failure text",
            ),
            (
                json!({"status": "error", "failure_reason": "provider_unavailable",
                    "error_surface": {"layer": "provider", "code": "provider_unavailable",
                        "retryable": true}}),
                "provider_unavailable",
            ),
        ] {
            let (notices, _) = failed(payload);
            let [notice] = notices.as_slice() else {
                panic!("expected one notice: {notices:?}")
            };
            assert!(!notice.refusal, "{text}");
            assert_eq!(notice.text, text);
        }
    }
}
