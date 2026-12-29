//! Snapshot rebuilds for foreground and retained sessions.

use serde_json::Value;
use talaria_core::automation::AutomationEvent;
use talaria_core::background::BackgroundEvent;
use talaria_core::directory::rows::RowKey;
use talaria_core::models::ModelsInput;
use talaria_core::permissions::PermissionsInput;
use talaria_core::rewind::text as rewind_text;
use talaria_core::session::tool_runs::server_tool;
use talaria_core::session::{Cell, ErrorKind, NoticeKind, PromptKind, ToolCell, tool_view};
use talaria_core::side::carry_over;
use talaria_core::workspace::SessionFolder;

use crate::app::{
    AppEffect, AppState, REFRESH_FAILED_NOTICE, REFRESHED_NOTICE, SESSION_GONE_NOTICE,
    TranscriptAction, automation_event, background_event, close_processes, models_input,
    notice_lines, permissions, retained_key, session_owner_row, waiting,
};
use crate::launch::RESUME_HISTORY_CELLS;
use crate::sessions::{OpenError, OpenedSession};

/// How a foreground rebuild was caused.
pub enum RebuildMode {
    /// Gap recovery, unchanged.
    AfterGap,
    /// A rewind or a restore finished. `notice` is committed and nothing above it is reprinted.
    AfterRewind { notice: Vec<String> },
}

/// Replace the foreground session from a fresh snapshot.
///
/// `AfterGap` calls the existing gap recovery. `AfterRewind` is issue 233.
pub fn rebuild_foreground(
    state: &mut AppState,
    snapshot: Value,
    mode: RebuildMode,
) -> Vec<AppEffect> {
    match mode {
        RebuildMode::AfterGap => rebuild_after_gap(state, snapshot),
        RebuildMode::AfterRewind { notice } => rebuild_after_rewind(state, snapshot, notice),
    }
}

pub(crate) fn rebuild_after_gap(state: &mut AppState, snapshot: Value) -> Vec<AppEffect> {
    let result =
        match serde_json::from_value::<hermes_contract::schemas::CanonicalSnapshot>(snapshot) {
            Ok(decoded) => Ok(crate::sessions::OpenedSession::from_snapshot(decoded)),
            Err(_) => Err(crate::sessions::OpenError::Link(
                "the session reply did not decode".to_string(),
            )),
        };
    recovered(state, result)
}

/// Replace the foreground state after a rewind or a restore without printing anything again.
///
/// Cells already in scrollback are matched in order and skipped; the notice is committed, then
/// any final cell this pane never showed (another window's new turn), once.
pub(crate) fn rebuild_after_rewind(
    state: &mut AppState,
    snapshot: Value,
    notice: Vec<String>,
) -> Vec<AppEffect> {
    let now_ms = state.now_ms;
    let mut fresh =
        match serde_json::from_value::<hermes_contract::schemas::CanonicalSnapshot>(snapshot) {
            Ok(decoded) => crate::sessions::OpenedSession::from_snapshot(decoded),
            Err(_) => {
                return vec![notice_lines(&rewind_text::reload_failed(
                    "the session reply did not decode",
                ))];
            }
        };
    // Hermes rewinds in place, keeping the stored id and the compaction count, so nothing else
    // tells that the prompt that carried the whole workflow skill may be gone.
    state.hivecode.rearm(&talaria_core::session::SessionId::new(
        fresh.session_id.clone(),
    ));
    let mut old = state.opened.take();
    if let Some(old) = &mut old {
        carry_over(&mut old.state, &mut fresh.state);
        fresh.state.carry_safety_log_from(&old.state);
        fresh.state.carry_ticks_from(&old.state);
        fresh.state.queue.carry_waiting_from(&old.state.queue);
        fresh.carry_background_from(old);
        fresh.state.carry_times_from(&old.state);
    }
    let shown: &[Cell] = old.as_ref().map_or(&[], |old| {
        &old.state.cells()[..state.committed_cells.min(old.state.cells().len())]
    });
    let cells = fresh.state.cells();
    let total = final_prefix(cells);
    let unseen = unseen_after_rewind(shown, &cells[..total]);
    let mut effects = Vec::new();
    if !notice.is_empty() {
        effects.push(AppEffect::CommitLines(notice));
    }
    let mut start = 0;
    while start < unseen.len() {
        let mut end = start + 1;
        while end < unseen.len() && unseen[end] == unseen[end - 1] + 1 {
            end += 1;
        }
        effects.push(AppEffect::CommitCells(unseen[start]..unseen[end - 1] + 1));
        start = end;
    }
    state.committed_cells = total;
    effects.push(AppEffect::Resync {
        session_id: fresh.session_id.clone(),
        cursor: fresh.cursor.clone(),
    });
    effects.extend(models_input(
        state,
        ModelsInput::SessionOpened {
            session_id: fresh.session_id.clone(),
            revision: Some(fresh.revision),
            execution_generation: Some(fresh.execution_generation),
        },
    ));
    if fresh.title.is_none() {
        fresh.title = old.and_then(|old| old.title);
    }
    state.folder =
        SessionFolder::from_snapshot(fresh.info.cwd.as_deref(), fresh.info.branch.as_deref());
    state
        .cd_ledger
        .fences_mut(&fresh.session_id)
        .adopt(Some(fresh.revision), Some(fresh.execution_generation));
    state
        .ledger
        .fences_mut(&fresh.session_id)
        .adopt(Some(fresh.revision), Some(fresh.execution_generation));
    fresh.state.publish_commit_cursor(state.committed_cells);
    state.opened = Some(fresh);
    if let Some(session_id) = state
        .opened
        .as_ref()
        .map(|opened| opened.session_id.clone())
    {
        effects.extend(background_event(
            state,
            &session_id,
            BackgroundEvent::Attached { now_ms },
        ));
    }
    state.source_epoch = state.source_epoch.wrapping_add(1);
    if state.pager_open {
        effects.push(AppEffect::Transcript(TranscriptAction::Changed));
    }
    effects
}

/// Indexes of the fresh cells that the shown cells do not already hold, matched in order. A
/// stored refusal pairs with a shown refusal of the same turn, whatever the wording of either.
fn unseen_after_rewind(shown: &[Cell], fresh: &[Cell]) -> Vec<usize> {
    let mut position = 0;
    let mut unseen: Vec<usize> = Vec::new();
    for (index, cell) in fresh.iter().enumerate() {
        let found = if is_refusal(cell) {
            shown[position..]
                .iter()
                .take_while(|seen| !seen.starts_turn())
                .position(is_refusal)
        } else {
            shown[position..].iter().position(|seen| {
                seen == cell
                    || matches!((seen, cell), (Cell::User(a), Cell::User(b))
                        if a.expanded_paste.is_some() || b.expanded_paste.is_some())
                        && same_cell_content(seen, cell)
            })
        };
        match found {
            Some(offset) => position += offset + 1,
            None => unseen.push(index),
        }
    }
    unseen
}

/// A live tool cell and its stored row are the same call when the tool, what it acted on and
/// its result agree. A stored row has no outcome, duration or summary, and the pinned gateway
/// leaves most results out, so a result only disagrees when both sides hold one.
fn same_tool_call(live: &ToolCell, stored: &ToolCell) -> bool {
    // A stored call keeps the name of the bridge (`tool_call`) that the model used, while the live
    // one has the name of the tool. The label names the tool of a server in both.
    let is_same_tool = live.name == stored.name
        || (server_tool(live).is_some() && server_tool(live) == server_tool(stored));
    live.tool_id == stored.tool_id
        && is_same_tool
        && tool_view(live).subject == tool_view(stored).subject
        && match (&live.result, &stored.result) {
            (Some(live), Some(stored)) => live == stored,
            _ => true,
        }
}

fn same_cell_content(left: &Cell, right: &Cell) -> bool {
    let mut normalized = left.clone();
    match (&mut normalized, right) {
        // A routed Hivecode prompt shows as typed, while Hermes stores its request with every
        // run of whitespace folded to one space, so only the words count.
        (Cell::User(a), Cell::User(b)) => {
            return a
                .transcript_text()
                .split_whitespace()
                .eq(b.transcript_text().split_whitespace());
        }
        // A stored row never says it was `message.interim` commentary, so that flag is not a
        // difference.
        (Cell::Assistant(a), Cell::Assistant(b)) => {
            a.id = b.id;
            a.interim = b.interim;
        }
        // A stored block never says it was the end-of-turn recap, and whether a block stands
        // alone is a way of drawing it: only the text counts.
        (Cell::Reasoning(a), Cell::Reasoning(b)) => {
            a.id = b.id;
            a.latest_step = b.latest_step;
            a.no_reply = b.no_reply;
        }
        (Cell::Tool(a), Cell::Tool(b)) => return same_tool_call(a, b),
        // A live refusal shows the completion's text and its error descriptor; the stored row
        // keeps Hermes's own notice and no descriptor. Both stand for the same refused prompt.
        (Cell::Notice(a), Cell::Notice(b)) if a.refusal || b.refusal => {
            return a.refusal && b.refusal;
        }
        (Cell::Notice(a), Cell::Notice(b)) => a.id = b.id,
        (Cell::Prompt(a), Cell::Prompt(b)) => a.id = b.id,
        _ => {}
    }
    normalized == *right
}

/// How many fresh cells the first `count` cells of `shown` stand for, matched in order, or
/// `None` when they differ. Hermes sends a turn's reasoning with `message.complete` for its
/// last step only, so a turn that showed that recap never drew the reasoning stored for its
/// earlier, tool-calling steps: those stored blocks are passed over. A shown refusal that the
/// snapshot does not store at that place is already on screen and is passed over; a stored
/// refusal is never passed over, so one the screen lacks breaks the match and is drawn.
fn shown_prefix(shown: &[&Cell], count: usize, fresh: &[Cell]) -> Option<usize> {
    let mut at = 0;
    for (index, cell) in shown.iter().enumerate().take(count) {
        if is_refusal(cell) && !fresh.get(at).is_some_and(is_refusal) {
            continue;
        }
        loop {
            if same_cell_content(cell, fresh.get(at)?) {
                at += 1;
                break;
            }
            if earlier_step_reasoning(&fresh[at..]) && recap_follows(&shown[index..]) {
                at += 1;
                continue;
            }
            return None;
        }
    }
    Some(at)
}

fn is_refusal(cell: &Cell) -> bool {
    matches!(cell, Cell::Notice(notice) if notice.refusal)
}

/// The first cell is a reasoning block that a tool row follows within its turn.
fn earlier_step_reasoning(cells: &[Cell]) -> bool {
    matches!(cells.first(), Some(Cell::Reasoning(_)))
        && cells[1..]
            .iter()
            .take_while(|cell| !cell.starts_turn())
            .any(|cell| matches!(cell, Cell::Tool(_)))
}

/// The turn these shown cells belong to drew Hermes's end-of-turn recap at or after the first.
fn recap_follows(cells: &[&Cell]) -> bool {
    cells
        .iter()
        .take_while(|cell| !cell.starts_turn())
        .any(|cell| matches!(cell, Cell::Reasoning(block) if block.latest_step))
}

pub(crate) fn recovered(
    state: &mut AppState,
    result: Result<OpenedSession, OpenError>,
) -> Vec<AppEffect> {
    let now_ms = state.now_ms;
    let mut fresh = match result {
        Ok(fresh) => fresh,
        Err(OpenError::NotFound) => {
            let mut effects = close_processes(state);
            state.session_gone = true;
            if let Some(opened) = state.opened.as_mut() {
                opened.state.dismiss_failure();
            }
            effects.push(AppEffect::FailureNotice {
                kind: ErrorKind::SessionGone,
                text: SESSION_GONE_NOTICE.into(),
            });
            effects.extend(permissions(state, PermissionsInput::SessionClosed));
            effects.extend(automation_event(state, AutomationEvent::Detached));
            return effects;
        }
        Err(OpenError::MismatchedSession { .. }) => return vec![notice_lines(&mismatch_notice())],
        Err(_) => return vec![notice_lines(REFRESH_FAILED_NOTICE)],
    };
    let Some(mut old) = state.opened.take() else {
        return Vec::new();
    };
    carry_over(&mut old.state, &mut fresh.state);
    fresh.state.carry_safety_log_from(&old.state);
    fresh.state.carry_ticks_from(&old.state);
    fresh.state.queue.carry_waiting_from(&old.state.queue);
    fresh.carry_background_from(&old);
    let shown = state.committed_cells.min(old.state.cells().len());
    // A snapshot draws system rows, the notices of turns Hermes wrote (those carry a body) and
    // safety refusals; every other notice was this client's own and has no snapshot
    // counterpart. A settled question or approval has none either: the stored tool row of its
    // call stands for it. Hermes does not store what advisor models said.
    let canonical = |cell: &&Cell| {
        !matches!(cell, Cell::Notice(notice)
            if notice.kind != NoticeKind::System
                && notice.body.is_none()
                && !notice.refusal
                && notice.text != talaria_core::side::SIDE_UNKNOWN_NOTICE)
            && !matches!(cell, Cell::Prompt(_) | Cell::Council(_))
    };
    let count = old.state.cells()[..shown].iter().filter(canonical).count();
    let canonical_cells: Vec<_> = old.state.cells().iter().filter(canonical).collect();
    let owner = session_owner_row(state, &fresh.session_id);
    let mut effects = Vec::new();
    // Hermes does not know the prompts that wait for it, though the screen may show them.
    let waiting = waiting::shown_at_end(state, &owner, &old.state, &canonical_cells[..count]);
    let kept = shown_prefix(&canonical_cells, count, fresh.state.cells()).or_else(|| {
        (1..=waiting).find_map(|unsent| {
            let kept = shown_prefix(&canonical_cells, count - unsent, fresh.state.cells())?;
            if kept != fresh.state.cells().len() {
                return None;
            }
            waiting::carry_shown(state, &owner, &old.state, unsent, &mut fresh.state);
            Some(kept + unsent)
        })
    });
    fresh.state.carry_times_from(&old.state);
    if let Some(kept) = kept {
        state.committed_cells = kept;
    } else {
        let cells = fresh.state.cells();
        let total = final_prefix(cells);
        let start = total.saturating_sub(RESUME_HISTORY_CELLS);
        let mut lines = vec!["\u{2500}\u{2500} Transcript refreshed \u{2500}\u{2500}".to_string()];
        if start > 0 {
            lines.push(format!("({start} earlier messages not shown)"));
        }
        effects.push(AppEffect::CommitLines(lines));
        effects.push(AppEffect::CommitCells(start..total));
        state.committed_cells = total;
    }
    effects.push(AppEffect::Resync {
        session_id: fresh.session_id.clone(),
        cursor: fresh.cursor.clone(),
    });
    effects.extend(models_input(
        state,
        ModelsInput::SessionOpened {
            session_id: fresh.session_id.clone(),
            revision: Some(fresh.revision),
            execution_generation: Some(fresh.execution_generation),
        },
    ));
    state
        .cd_ledger
        .fences_mut(&fresh.session_id)
        .adopt(Some(fresh.revision), Some(fresh.execution_generation));
    state
        .ledger
        .fences_mut(&fresh.session_id)
        .adopt(Some(fresh.revision), Some(fresh.execution_generation));
    if fresh.title.is_none() {
        fresh.title = old.title;
    }
    let session_id = fresh.session_id.clone();
    let ids: Vec<String> = fresh
        .state
        .open_prompts()
        .filter(|prompt| prompt.kind == PromptKind::ServerRequest)
        .map(|prompt| prompt.key.prompt_id.clone())
        .collect();
    state.folder =
        SessionFolder::from_snapshot(fresh.info.cwd.as_deref(), fresh.info.branch.as_deref());
    state
        .cd_ledger
        .fences_mut(&fresh.session_id)
        .adopt(Some(fresh.revision), Some(fresh.execution_generation));
    fresh.state.publish_commit_cursor(state.committed_cells);
    state.opened = Some(fresh);
    if !ids.is_empty() {
        effects.push(AppEffect::InstallRecovered { ids });
    }
    if let (Some(hub), Some(key)) = (
        state.subagents.as_mut(),
        Some(RowKey {
            profile: state.profile.clone(),
            session_id: session_id.clone(),
        }),
    ) {
        hub.on_reconnected(&key);
    }
    effects.extend(background_event(
        state,
        &session_id,
        BackgroundEvent::Attached { now_ms },
    ));
    state.source_epoch = state.source_epoch.wrapping_add(1);
    if state.pager_open {
        effects.push(AppEffect::Transcript(TranscriptAction::Changed));
    }
    // A re-attached session reads the standing state again.
    effects.extend(automation_event(
        state,
        AutomationEvent::Attached {
            session_id: session_id.clone(),
        },
    ));
    effects.push(notice_lines(REFRESHED_NOTICE));
    waiting::attached(state, &session_id);
    effects
}

pub(crate) fn recover_retained(
    state: &mut AppState,
    session_id: &str,
    result: Result<OpenedSession, OpenError>,
) -> Vec<AppEffect> {
    let now_ms = state.now_ms;
    let Some(key) = retained_key(state, session_id) else {
        return Vec::new();
    };
    let mut fresh = match result {
        Ok(fresh) => fresh,
        Err(OpenError::NotFound) => {
            waiting::session_gone(state, &key);
            state.retained_sessions.remove(&key);
            return Vec::new();
        }
        Err(OpenError::MismatchedSession { .. }) => return vec![notice_lines(&mismatch_notice())],
        Err(_) => return Vec::new(),
    };
    let Some(mut old) = state.retained_sessions.remove(&key) else {
        return Vec::new();
    };
    carry_over(&mut old.state, &mut fresh.state);
    fresh.state.carry_safety_log_from(&old.state);
    fresh.state.carry_ticks_from(&old.state);
    fresh.state.queue.carry_waiting_from(&old.state.queue);
    fresh.carry_background_from(&old);
    fresh.state.carry_times_from(&old.state);
    fresh.state.queue.observe_time(now_ms);
    let mut effects = vec![AppEffect::Resync {
        session_id: fresh.session_id.clone(),
        cursor: fresh.cursor.clone(),
    }];
    let ids: Vec<String> = fresh
        .state
        .open_prompts()
        .filter(|prompt| prompt.kind == PromptKind::ServerRequest)
        .map(|prompt| prompt.key.prompt_id.clone())
        .collect();
    state.retained_sessions.insert(key, fresh);
    if !ids.is_empty() {
        effects.push(AppEffect::InstallRecovered { ids });
    }
    effects.extend(background_event(
        state,
        session_id,
        BackgroundEvent::Attached { now_ms },
    ));
    waiting::attached(state, session_id);
    effects
}

fn mismatch_notice() -> String {
    format!("{REFRESH_FAILED_NOTICE} The gateway returned a snapshot for a different session.")
}

pub(crate) fn final_prefix(cells: &[Cell]) -> usize {
    cells.iter().take_while(|cell| cell.is_final()).count()
}

#[cfg(test)]
mod refusal_matching_tests {
    use super::shown_prefix;
    use serde_json::json;
    use talaria_core::session::{Cell, CellId, NoticeCell, NoticeKind, UserCell};

    fn user(id: u64, text: &str) -> Cell {
        Cell::User(UserCell {
            id: CellId::new(id),
            text: text.to_owned(),
            expanded_paste: None,
        })
    }

    fn error(id: u64, text: &str, refusal: bool) -> Cell {
        Cell::Notice(NoticeCell {
            id: CellId::new(id),
            kind: NoticeKind::Error,
            text: text.to_owned(),
            detail: refusal.then(|| json!({"code": "content_policy_blocked"})),
            body: None,
            refusal,
        })
    }

    fn prefix(shown: &[Cell], fresh: &[Cell]) -> Option<usize> {
        let shown: Vec<&Cell> = shown.iter().collect();
        shown_prefix(&shown, shown.len(), fresh)
    }

    #[test]
    fn a_call_shown_under_its_own_name_is_the_one_stored_under_the_name_of_the_bridge() {
        use talaria_core::session::{ToolCell, ToolStatus};
        let call = |name: &str, action: &str, status: ToolStatus| {
            Cell::Tool(ToolCell {
                id: CellId::new(1),
                tool_id: "call-1".into(),
                name: name.into(),
                context: None,
                args: None,
                labels: vec![json!({
                    "kind": "mcp", "app": "Lab", "action": action, "name": "mcp__lab__echo",
                })],
                status,
                progress: None,
                summary: None,
                result: None,
                diff: None,
                duration_s: None,
                folder: None,
                approval_origin: None,
            })
        };
        let shown = [
            user(1, "q"),
            call("mcp__lab__echo", "echo", ToolStatus::Succeeded),
        ];
        let stored = |action| [user(7, "q"), call("tool_call", action, ToolStatus::Unknown)];
        assert_eq!(prefix(&shown, &stored("echo")), Some(2));
        assert_eq!(prefix(&shown, &stored("other")), None);
    }

    #[test]
    fn a_shown_refusal_pairs_with_the_stored_refusal_whatever_its_wording() {
        let shown = [
            user(1, "q"),
            error(2, "Provider declined the request.", true),
        ];
        let fresh = [
            user(7, "q"),
            error(8, "Refused by the safety filter.", false),
        ];
        assert_eq!(
            prefix(&shown, &fresh),
            Some(1),
            "an untagged error is not the refusal's pair, so it is left to be drawn"
        );
        let fresh = [
            user(7, "q"),
            error(8, "Refused by the safety filter.", true),
        ];
        assert_eq!(prefix(&shown, &fresh), Some(2));
    }

    #[test]
    fn a_shown_refusal_a_snapshot_does_not_store_is_passed_over() {
        let shown = [user(1, "q"), error(2, "refused", true), user(3, "next")];
        let fresh = [user(7, "q"), user(8, "next")];
        assert_eq!(prefix(&shown, &fresh), Some(2));
    }

    #[test]
    fn a_rewind_keeps_a_shown_refusal_and_draws_one_from_another_turn() {
        let shown = [
            user(1, "q"),
            error(2, "Provider declined the request.", true),
            error(3, "unrelated local error", false),
            user(4, "next"),
        ];
        // Outside refusals a rewind matches whole cells, ids included.
        let fresh = [
            user(1, "q"),
            error(8, "Refused by the safety filter.", true),
            user(4, "next"),
            error(10, "Refused by the safety filter.", true),
        ];
        assert_eq!(super::unseen_after_rewind(&shown, &fresh), [3]);
    }

    #[test]
    fn a_stored_refusal_the_screen_lacks_is_never_passed_over() {
        let shown = [user(1, "q"), user(3, "next")];
        let fresh = [user(7, "q"), error(8, "refused", true), user(9, "next")];
        assert_eq!(prefix(&shown, &fresh), None);
    }

    #[test]
    fn replay_gap_rebuild_preserves_bounded_safety_log_for_same_session() {
        use crate::app::AppState;
        use crate::sessions::{OpenedSession, SessionInfoSummary};
        use hermes_client::replay::Cursor;
        use talaria_core::permissions::{ApprovalMode, Reading};
        use talaria_core::session::{Event, PromptKey, SessionId, SessionState, update};

        let mut app = AppState::new("gap-safety-log");
        let mut initial = SessionState::empty(SessionId::new("sess-gap"));
        initial.set_approval_mode(Reading::Known(ApprovalMode::Manual), Reading::Known(false));
        let prompt_key = PromptKey {
            session_id: SessionId::new("sess-gap"),
            prompt_id: "req-gap-1".into(),
            execution_generation: 1,
        };
        let raw = json!({
            "session_id": "sess-gap",
            "replay_epoch": "epoch-1",
            "seq": 1,
            "type": "approval.request",
            "payload": {
                "prompt_id": "req-gap-1",
                "execution_generation": 1,
                "command": "rm -rf build-gap-marker",
                "choices": ["once"],
            },
        });
        update(
            &mut initial,
            Event::Session {
                session_id: SessionId::new("sess-gap"),
                frame: hermes_contract::events::EventFrame::from_params(&raw).expect("frame"),
                raw,
            },
        );
        update(
            &mut initial,
            Event::AnswerApproval {
                key: prompt_key.clone(),
                choice: "once".into(),
            },
        );
        update(&mut initial, Event::AnswerAccepted { key: prompt_key });
        assert!(
            initial
                .permissions_log()
                .contains("rm -rf build-gap-marker"),
            "{}",
            initial.permissions_log()
        );

        let opened = OpenedSession {
            state: initial,
            session_id: "sess-gap".into(),
            stored_session_id: "sess-gap".into(),
            subscription_id: "sub-1".into(),
            title: None,
            revision: 1,
            execution_generation: 1,
            launch_notices: Vec::new(),
            effort: None,
            info: SessionInfoSummary {
                model: None,
                provider: None,
                cwd: Some("/work/proj".into()),
                branch: None,
            },
            cursor: Cursor {
                replay_epoch: "epoch-1".into(),
                last_sequence: 1,
            },
        };
        app.opened = Some(opened);

        let snapshot = json!({
            "session_id": "sess-gap",
            "stored_session_id": "sess-gap",
            "subscription_id": "sub-2",
            "authority_epoch": 1,
            "execution_generation": 1,
            "replay_epoch": "epoch-2",
            "last_sequence": 5,
            "running": false,
            "messages": [],
            "prompts": [],
            "pending": [],
        });
        let _ = super::rebuild_foreground(&mut app, snapshot, super::RebuildMode::AfterGap);
        let after = app
            .opened
            .as_ref()
            .expect("session rebuilt")
            .state
            .permissions_log();
        assert!(
            after.contains("rm -rf build-gap-marker"),
            "safety log was erased by replay-gap rebuild: {after}"
        );
        assert!(
            after.contains("profile approvals manual"),
            "confirmed mode history was lost on rebuild: {after}"
        );
    }
}
