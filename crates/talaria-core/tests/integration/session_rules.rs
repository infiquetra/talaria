//! Hand-built events for one rule each. Payload fields stay on `raw`.
//!
//! Extra checks from specification section 12.11 live inside the named test. They are not
//! extra tests.

use crate::drive;
use crate::events;
use crate::frames;

use std::ops::Range;
use std::path::PathBuf;

use hermes_contract::events::{EventFrame, Notification};
use serde_json::{Value, json};
use talaria_core::session::reducer::update_live;
use talaria_core::session::state::TurnStep;
use talaria_core::session::{
    AnswerRefusal, ApprovalContext, Cell, Effect, Event, NoticeKind, PromptKind, PromptState,
    SessionState, Settlement, ToolStatus, TurnOutcome, TurnState, update, usage_limit_card,
};

use events::{SESSION, approval_request, clarify_request, ev, ev_gen, ev_session, key, submit};

const INTERRUPTED: &str = "Interrupted";
const CANNOT_ANSWER: &str = "Hermes asked a question this client cannot answer.";

fn run(batch: Vec<Event>) -> (SessionState, Vec<Effect>) {
    drive::reduce(SESSION, batch)
}

fn assistants(state: &SessionState) -> Vec<&talaria_core::session::AssistantCell> {
    state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::Assistant(cell) => Some(cell),
            _ => None,
        })
        .collect()
}

fn assistant_text(state: &SessionState) -> Vec<String> {
    assistants(state)
        .into_iter()
        .map(|cell| cell.text.clone())
        .collect()
}

fn reasoning(state: &SessionState) -> Vec<&talaria_core::session::ReasoningCell> {
    state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::Reasoning(cell) => Some(cell),
            _ => None,
        })
        .collect()
}

fn tools(state: &SessionState) -> Vec<&talaria_core::session::ToolCell> {
    state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::Tool(cell) => Some(cell),
            _ => None,
        })
        .collect()
}

fn prompts(state: &SessionState) -> Vec<&talaria_core::session::PromptCell> {
    state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::Prompt(cell) => Some(cell),
            _ => None,
        })
        .collect()
}

fn notices(state: &SessionState) -> Vec<&talaria_core::session::NoticeCell> {
    state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::Notice(cell) => Some(cell),
            _ => None,
        })
        .collect()
}

fn users(state: &SessionState) -> Vec<String> {
    state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::User(cell) => Some(cell.text.clone()),
            _ => None,
        })
        .collect()
}

fn start() -> Event {
    ev(1, "message.start", json!({}))
}

fn turn_receipts(state: &SessionState) -> Vec<&str> {
    notices(state)
        .into_iter()
        .filter(|note| note.kind == NoticeKind::TurnReceipt)
        .map(|note| {
            assert!(note.body.is_none() && note.detail.is_none() && !note.refusal);
            note.text.as_str()
        })
        .collect()
}

#[test]
fn turn_receipt_follows_the_reply_and_counts_finished_calls_and_distinct_edits_once() {
    let (mut state, _) = run(Vec::new());
    update_live(&mut state, start(), 1_000);
    for (seq, id, diff) in [
        (
            2,
            "one",
            "--- a/main.rs\n+++ b/main.rs\n@@ -1 +1,2 @@\n-old\n+one\n+two",
        ),
        (3, "two", "@@ -1 +1 @@\n-one\n+three"),
    ] {
        update(
            &mut state,
            ev(
                seq,
                "tool.complete",
                json!({
                    "tool_id":id, "name":"patch", "args":{"path":"main.rs"}, "inline_diff":diff
                }),
            ),
        );
    }
    update(&mut state, tool_done(4, "two", "patch"));
    update(&mut state, tool_start(5, "unfinished", "read_file"));
    update(
        &mut state,
        ev(6, "session.usage", json!({"last_turn_tokens":321})),
    );
    let complete = ev(
        7,
        "message.complete",
        json!({
            "text":"Done", "usage":{"total":11000,"output":5000,"cost_usd":1.25}
        }),
    );
    update_live(&mut state, complete.clone(), 66_000);
    update_live(&mut state, complete, 67_000);
    update_live(&mut state, ev(8, "message.complete", json!({})), 68_000);
    assert_eq!(
        turn_receipts(&state),
        ["✓ 1m 05s · 2 tools · 1 file edited +3 -2 · 321 tok"]
    );
    assert!(
        matches!(state.cells(), [.., Cell::Assistant(reply), Cell::Notice(receipt)]
        if reply.text == "Done" && receipt.kind == NoticeKind::TurnReceipt)
    );
    assert_eq!(state.final_prefix_len(), state.cells().len());
}

#[test]
fn turn_receipt_counts_foldable_and_failed_calls_and_all_paths_in_a_patch() {
    let (mut state, _) = run(Vec::new());
    update_live(&mut state, start(), 200);
    update(&mut state, tool_done(2, "a", "read_file"));
    update(&mut state, tool_done(3, "b", "read_file"));
    update(
        &mut state,
        ev(
            4,
            "tool.complete",
            json!({
                "tool_id":"c", "name":"patch", "inline_diff":
                "--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-a\n+b\n--- /dev/null\n+++ b/b.rs\n@@ -0,0 +1 @@\n+c"
            }),
        ),
    );
    update(
        &mut state,
        ev(
            5,
            "tool.complete",
            json!({
                "tool_id":"d", "name":"write_file", "is_error":true,
                "inline_diff":"--- /dev/null\n+++ b/failed\n@@ -0,0 +1 @@\n+no"
            }),
        ),
    );
    update_live(&mut state, ev(6, "message.complete", json!({})), 1_400);
    assert_eq!(
        turn_receipts(&state),
        ["✓ 1s · 4 tools · 2 files edited +2 -1"]
    );
}

#[test]
fn turn_receipt_omits_missing_readings_and_never_carries_totals_across_turns() {
    let (mut state, _) = run(Vec::new());
    update_live(&mut state, start(), 0);
    update(
        &mut state,
        ev(2, "session.usage", json!({"last_turn_tokens":1})),
    );
    update_live(&mut state, ev(3, "message.complete", json!({})), 1_000);
    update_live(&mut state, ev_gen(4, 2, "message.start", json!({})), 5_000);
    update(&mut state, tool_done(5, "a", "write_file"));
    update_live(
        &mut state,
        ev_gen(
            6,
            2,
            "message.complete",
            json!({
                "usage":{"output":3500, "total":4000, "last_turn_tokens":340}
            }),
        ),
        5_000,
    );
    update_live(&mut state, ev_gen(7, 3, "message.start", json!({})), 8_000);
    update(
        &mut state,
        ev(8, "session.usage", json!({"last_turn_tokens":0})),
    );
    update_live(
        &mut state,
        ev_gen(9, 3, "message.complete", json!({})),
        20_000,
    );
    assert_eq!(
        turn_receipts(&state),
        ["✓ 1s · 1 tok", "✓ <1s · 1 tool", "✓ 12s"]
    );
}

#[test]
fn turn_receipt_handles_local_and_remote_interrupts_without_a_reply_or_duplicate_notice() {
    for local in [true, false] {
        let (mut state, _) = run(Vec::new());
        update_live(&mut state, start(), 700);
        if local {
            update(&mut state, Event::Interrupt);
        }
        let status = if local { "complete" } else { "interrupted" };
        update_live(
            &mut state,
            ev(2, "message.complete", json!({"status":status})),
            1_000,
        );
        assert_eq!(turn_receipts(&state), ["interrupted · <1s"]);
        assert_eq!(notices(&state).len(), 1);
        assert_eq!(state.final_prefix_len(), state.cells().len());
    }
}

#[test]
fn a_running_turn_uses_the_snapshot_clock_in_the_fleet_view() {
    use talaria_core::fleet::{SubscribedTurn, SubscribedView};

    for (outer, info, expected) in [
        (json!(42.5), json!(40.0), Some(42.5)),
        (Value::Null, json!(40.0), Some(40.0)),
        (Value::Null, Value::Null, None),
    ] {
        let mut snapshot = crate::snapshot_json::base(SESSION);
        snapshot["running"] = json!(true);
        snapshot["turn_started_at"] = outer;
        snapshot["info"]["turn_started_at"] = info;
        let state = SessionState::from_snapshot(crate::snapshot_json::snapshot(snapshot));
        assert_eq!(
            SubscribedView::from_state(&state, &[]).turn,
            SubscribedTurn::Running {
                started_at: expected
            }
        );
    }
}

#[test]
fn turn_receipt_reports_only_observed_changes_after_attaching_mid_turn() {
    let mut snapshot = crate::snapshot_json::base(SESSION);
    snapshot["running"] = json!(true);
    snapshot["messages"] = json!([
        {"role":"tool", "name":"read_file", "tool_call_id":"old", "content":"stored"}
    ]);
    snapshot["message_count"] = json!(1);
    let mut state = SessionState::from_snapshot(crate::snapshot_json::snapshot(snapshot));
    update_live(
        &mut state,
        ev(
            1,
            "tool.complete",
            json!({
                "tool_id":"live", "name":"write_file",
                "inline_diff":"  ┊ review diff\na/lib.rs → b/lib.rs\n@@ -1 +1 @@\n-old\n+new\n… more lines"
            }),
        ),
        10_000,
    );
    update_live(&mut state, ev(2, "message.complete", json!({})), 11_000);
    assert_eq!(
        turn_receipts(&state),
        ["✓ 1 tool · 1 file edited +1 -1 partial"]
    );
}

#[test]
fn turn_receipt_skips_failed_turns_and_historical_snapshots() {
    let mut snapshot = crate::snapshot_json::base(SESSION);
    snapshot["messages"] = json!([
        {"role":"user", "content":"question"}, {"role":"assistant", "content":"answer"}
    ]);
    snapshot["message_count"] = json!(2);
    let mut state = SessionState::from_snapshot(crate::snapshot_json::snapshot(snapshot));
    assert_eq!(assistant_text(&state), ["answer"]);
    assert!(turn_receipts(&state).is_empty());
    update_live(&mut state, start(), 500);
    update_live(
        &mut state,
        ev(
            2,
            "message.complete",
            json!({"status":"error", "error":"failed"}),
        ),
        2_000,
    );
    assert!(state.failed_turn().is_some());
    assert!(turn_receipts(&state).is_empty());
    update_live(&mut state, ev_gen(3, 2, "message.start", json!({})), 2_100);
    update_live(
        &mut state,
        ev_gen(4, 2, "message.complete", json!({"text":"OK"})),
        4_100,
    );
    assert_eq!(turn_receipts(&state), ["✓ 2s"]);
}

#[test]
fn delta_null_seals_the_open_segment_without_a_cell() {
    let (state, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Hello"})),
        ev(3, "message.delta", json!({"text": null})),
    ]);
    let cells = assistants(&state);
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].text, "Hello");
    assert!(cells[0].sealed);

    let (state, _) = run(vec![
        start(),
        ev(2, "reasoning.delta", json!({"text": "think"})),
        ev(3, "message.delta", json!({"text": "\n"})),
    ]);
    let thought = reasoning(&state);
    assert_eq!(thought.len(), 1);
    assert!(thought[0].sealed);
    assert!(assistants(&state).is_empty());

    let (state, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Hi"})),
        ev(
            3,
            "tool.start",
            json!({"tool_id": "call-1", "name": "terminal"}),
        ),
    ]);
    assert!(assistants(&state)[0].sealed);
    assert_eq!(tools(&state).len(), 1);

    let (state, _) = run(vec![
        start(),
        ev(2, "reasoning.delta", json!({"text": "think"})),
        ev(3, "message.delta", json!({"text": "Hi"})),
        ev(
            4,
            "tool.complete",
            json!({"tool_id": "call-missing", "name": "terminal"}),
        ),
    ]);
    assert!(reasoning(&state).iter().all(|cell| cell.sealed));
    assert!(assistants(&state).iter().all(|cell| cell.sealed));
    assert_eq!(tools(&state).len(), 1);
}

#[test]
fn leading_blank_lines_of_a_segment_are_dropped() {
    let (broken, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "\n"})),
        ev(3, "message.delta", json!({"text": "\n"})),
        ev(4, "message.delta", json!({"text": "Hi"})),
    ]);
    assert_eq!(assistant_text(&broken), vec!["Hi".to_string()]);

    let (spaces, _) = run(vec![start(), ev(2, "message.delta", json!({"text": "  "}))]);
    assert_eq!(assistant_text(&spaces), vec!["  ".to_string()]);

    let (chunks, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "  "})),
        ev(3, "message.delta", json!({"text": "x"})),
    ]);
    let (whole, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "  x"})),
    ]);
    assert_eq!(chunks.cells(), whole.cells());
}

#[test]
fn rendered_text_is_never_used() {
    let (state, _) = run(vec![
        start(),
        ev(
            2,
            "message.delta",
            json!({"text": "Hello", "rendered": "\u{1b}[31mHello"}),
        ),
    ]);
    assert_eq!(assistant_text(&state), vec!["Hello".to_string()]);
    assert!(state.cells().iter().all(|cell| match cell {
        Cell::Assistant(cell) => !cell.text.contains("[31m"),
        _ => true,
    }));
}

#[test]
fn complete_text_is_not_appended_after_streaming() {
    let (same, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Hello world"})),
        ev(
            3,
            "message.complete",
            json!({"status": "complete", "text": "Hello world"}),
        ),
    ]);
    assert_eq!(assistant_text(&same), vec!["Hello world".to_string()]);

    let (spaced, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Hello world"})),
        ev(
            3,
            "message.complete",
            json!({"status": "complete", "text": "Hello  world\n"}),
        ),
    ]);
    assert_eq!(assistant_text(&spaced), vec!["Hello world".to_string()]);

    let (prefix, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Checking."})),
        ev(
            3,
            "message.complete",
            json!({"status": "complete", "text": "Checking. Done."}),
        ),
    ]);
    assert_eq!(
        assistant_text(&prefix),
        vec!["Checking.".to_string(), "Done.".to_string()]
    );
    assert!(assistants(&prefix).iter().all(|cell| cell.sealed));

    let (broken, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Checking."})),
        ev(
            3,
            "message.complete",
            json!({"status": "complete", "text": "Checking.\n\nDone."}),
        ),
    ]);
    assert_eq!(
        assistant_text(&broken),
        vec!["Checking.".to_string(), "Done.".to_string()]
    );
}

#[test]
fn complete_text_makes_the_reply_when_nothing_streamed() {
    let (alone, _) = run(vec![
        start(),
        ev(
            2,
            "message.complete",
            json!({"status": "complete", "text": "Hello world"}),
        ),
    ]);
    assert_eq!(assistant_text(&alone), vec!["Hello world".to_string()]);

    let (mismatch, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "abc"})),
        ev(
            3,
            "message.complete",
            json!({"status": "complete", "text": "xyz"}),
        ),
    ]);
    assert_eq!(
        assistant_text(&mismatch),
        vec!["abc".to_string(), "xyz".to_string()]
    );

    let (blank, _) = run(vec![
        start(),
        ev(
            2,
            "message.complete",
            json!({"status": "complete", "text": " \n\t"}),
        ),
    ]);
    assert!(assistant_text(&blank).is_empty());
    assert_eq!(blank.turn(), &TurnState::Finished(TurnOutcome::Completed));
}

#[test]
fn interim_text_is_authoritative_and_seals_the_segment() {
    let (replaced, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "draft"})),
        ev(
            3,
            "message.interim",
            json!({"text": "shown", "already_streamed": true}),
        ),
    ]);
    let cells = assistants(&replaced);
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].text, "shown");
    assert!(cells[0].sealed);
    assert!(cells[0].interim);

    // An empty text only ends the answer that was streamed.
    let (ended, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "draft"})),
        ev(
            3,
            "message.interim",
            json!({"text": "", "already_streamed": true}),
        ),
    ]);
    let cells = assistants(&ended);
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].text, "draft");
    assert!(cells[0].sealed);

    let (added, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "draft"})),
        ev(
            3,
            "message.interim",
            json!({"text": "note", "already_streamed": false}),
        ),
    ]);
    let cells = assistants(&added);
    assert_eq!(cells.len(), 2);
    assert_eq!(cells[0].text, "draft");
    assert!(cells[0].sealed);
    assert!(!cells[0].interim);
    assert_eq!(cells[1].text, "note");
    assert!(cells[1].interim);
    assert!(cells[1].sealed);
}

#[test]
fn sealed_interim_repeat_is_kept_unless_response_previewed() {
    let (again, _) = run(vec![
        start(),
        ev(
            2,
            "message.interim",
            json!({"text": "Done.", "already_streamed": false}),
        ),
        ev(
            3,
            "message.complete",
            json!({
                "status": "complete",
                "text": "Done.",
                "response_previewed": false
            }),
        ),
    ]);
    assert_eq!(
        assistant_text(&again),
        vec!["Done.".to_string(), "Done.".to_string()]
    );

    let (kept, _) = run(vec![
        start(),
        ev(
            2,
            "message.interim",
            json!({"text": "Done.", "already_streamed": false}),
        ),
        ev(
            3,
            "message.complete",
            json!({
                "status": "complete",
                "text": "Done.",
                "response_previewed": true
            }),
        ),
    ]);
    assert_eq!(assistant_text(&kept), vec!["Done.".to_string()]);
}

#[test]
fn error_status_makes_a_notice_and_never_assistant_text() {
    let (state, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "partial"})),
        ev(
            3,
            "message.complete",
            json!({
                "status": "error",
                "error": "gateway down",
                "text": "model said",
                "failure_reason": "reason",
                "warning": "heads up",
                "error_surface": {"layer": "gateway", "code": "refused", "retryable": false}
            }),
        ),
    ]);
    assert!(
        assistant_text(&state)
            .iter()
            .all(|text| text != "model said")
    );
    let notes = notices(&state);
    assert!(
        notes
            .iter()
            .any(|note| note.kind == NoticeKind::Error && note.text == "gateway down")
    );
    assert!(notes.iter().any(|note| {
        note.kind == NoticeKind::Error
            && note
                .detail
                .as_ref()
                .is_some_and(|detail| detail["code"] == "refused")
    }));
    assert!(
        notes
            .iter()
            .any(|note| note.kind == NoticeKind::Warning && note.text == "heads up")
    );
    assert_eq!(state.turn(), &TurnState::Finished(TurnOutcome::Failed));
}

/// The `error_surface` of a refused turn: the sample usage limit is a message, a small model
/// with no provider, a medium model on `ollama-cloud`, and the `add_credits` action.
fn usage_limit_surface() -> Value {
    json!({
        "code": "usage_limit",
        "layer": "provider",
        "retryable": false,
        "usage_limit": {
            "credits": {"action": "add_credits"},
            "current_model": "big-1",
            "gauge_id": "daily",
            "limit_name": "Daily",
            "message": "Daily limit reached",
            "scope": "account",
            "suggestions": [
                {"label": "Small", "note": "included", "model": "small-1"},
                {"label": "Medium", "note": "slower", "model": "med-1", "provider": "ollama-cloud"}
            ]
        }
    })
}

#[test]
fn usage_limit_on_a_failed_turn_builds_a_card() {
    let (state, _) = run(vec![
        start(),
        ev(
            2,
            "message.complete",
            json!({
                "status": "error",
                "error": "limit",
                "error_surface": usage_limit_surface()
            }),
        ),
    ]);
    let notes = notices(&state);
    let failed = notes
        .iter()
        .find(|note| note.kind == NoticeKind::Error)
        .expect("the failed turn makes an error notice");
    assert_eq!(failed.text, "limit");
    let detail = failed
        .detail
        .as_ref()
        .expect("the error notice keeps the error surface");
    let card = usage_limit_card(detail).expect("the stored detail makes a card");
    assert!(card.lines.contains(&"Small (included)".to_owned()));
    assert!(card.lines.contains(&"Medium (slower)".to_owned()));
    assert_eq!(state.turn(), &TurnState::Finished(TurnOutcome::Failed));
}

#[test]
fn failed_turn_without_usage_limit_has_no_card() {
    let surface = json!({"layer": "gateway", "code": "refused", "retryable": false});
    let (state, _) = run(vec![
        start(),
        ev(
            2,
            "message.complete",
            json!({
                "status": "error",
                "error": "gateway down",
                "error_surface": surface.clone()
            }),
        ),
    ]);
    let notes = notices(&state);
    let detail = notes
        .iter()
        .find(|note| note.kind == NoticeKind::Error)
        .and_then(|note| note.detail.as_ref())
        .expect("the error notice keeps the error surface");
    assert_eq!(detail, &surface);
    assert_eq!(usage_limit_card(detail), None);
    assert_eq!(usage_limit_card(&surface), None);
}

#[test]
fn complete_status_does_not_keep_a_usage_limit_detail() {
    let (state, _) = run(vec![
        start(),
        ev(
            2,
            "message.complete",
            json!({
                "status": "complete",
                "text": "Done.",
                "error_surface": usage_limit_surface()
            }),
        ),
    ]);
    assert_eq!(state.turn(), &TurnState::Finished(TurnOutcome::Completed));
    assert!(
        notices(&state).iter().all(|note| {
            note.detail
                .as_ref()
                .is_none_or(|detail| !detail.to_string().contains("usage_limit"))
        }),
        "a completed turn keeps no usage limit on any notice"
    );
}

#[test]
fn outcome_comes_from_status_not_from_an_error_event() {
    let (mid, _) = run(vec![start(), ev(2, "error", json!({"message": "nope"}))]);
    assert_eq!(mid.turn(), &TurnState::Running);
    assert!(
        notices(&mid)
            .iter()
            .any(|note| note.kind == NoticeKind::Error && note.text == "nope")
    );

    let (done, _) = run(vec![
        start(),
        ev(2, "error", json!({"message": "nope"})),
        ev(
            3,
            "message.complete",
            json!({"status": "complete", "text": "Hello"}),
        ),
    ]);
    assert_eq!(done.turn(), &TurnState::Finished(TurnOutcome::Completed));
    assert_eq!(assistant_text(&done), vec!["Hello".to_string()]);
}

#[test]
fn duplicate_message_complete_is_ignored() {
    let (state, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Hello"})),
        ev(
            3,
            "message.complete",
            json!({
                "status": "complete",
                "text": "Hello",
                "usage": {"input": 1, "output": 1}
            }),
        ),
        ev(
            4,
            "message.complete",
            json!({
                "status": "error",
                "text": "second",
                "usage": {"input": 9, "output": 1}
            }),
        ),
    ]);
    assert_eq!(assistant_text(&state), vec!["Hello".to_string()]);
    assert_eq!(state.turn(), &TurnState::Finished(TurnOutcome::Completed));
    assert_eq!(state.usage().input, Some(9));
    assert_eq!(state.usage().output, Some(1));
}

#[test]
fn error_with_partial_keeps_the_answer_text() {
    // The first partial-error completion shared by runs 1 to 3.
    let partial_error_complete = |seq: u64| {
        ev(
            seq,
            "message.complete",
            json!({
                "status": "error",
                "partial": true,
                "text": "kept answer",
                "error": "provider refused",
                "warning": "watch the limit"
            }),
        )
    };

    // Run 1: no cell yet. The partial text becomes the reply; a later complete is ignored.
    let (state, _) = run(vec![
        start(),
        partial_error_complete(2),
        ev(
            3,
            "message.complete",
            json!({"status": "error", "partial": true, "text": "other", "error": "later"}),
        ),
    ]);
    let replies = assistants(&state);
    assert_eq!(replies.len(), 1, "run 1 (no cell yet): one assistant cell");
    assert_eq!(replies[0].text, "kept answer", "run 1: reply text");
    assert!(replies[0].sealed, "run 1: reply is sealed");
    assert!(!replies[0].interim, "run 1: reply is not interim");
    assert!(!replies[0].transformed, "run 1: reply is not transformed");
    assert_eq!(
        state.turn(),
        &TurnState::Finished(TurnOutcome::Failed),
        "run 1: turn outcome"
    );
    let notes = notices(&state);
    assert!(
        notes
            .iter()
            .any(|note| note.kind == NoticeKind::Error && note.text == "provider refused"),
        "run 1: error notice"
    );
    assert!(
        notes
            .iter()
            .any(|note| note.kind == NoticeKind::Warning && note.text == "watch the limit"),
        "run 1: warning notice"
    );
    assert!(
        notes.iter().all(|note| note.text != "later"),
        "run 1: the later complete leaves no notice"
    );
    assert_eq!(
        order(&state),
        vec![
            "reply kept answer".to_string(),
            "notice provider refused".to_string(),
            "notice watch the limit".to_string(),
        ],
        "run 1: cell order is reply, error notice, warning notice"
    );

    // Run 2: an open cell already holds the same text; the text is not appended again.
    let (open, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "kept answer"})),
        partial_error_complete(3),
    ]);
    assert_eq!(
        assistant_text(&open),
        vec!["kept answer".to_string()],
        "run 2 (open cell, same text): one assistant cell"
    );

    // Run 3: a sealed cell already holds the text; no second cell is added.
    let (sealed, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "kept answer"})),
        ev(3, "message.delta", json!({"text": null})),
        partial_error_complete(4),
    ]);
    assert_eq!(
        assistant_text(&sealed),
        vec!["kept answer".to_string()],
        "run 3 (sealed cell): one assistant cell"
    );

    // Run 4: an earlier turn already has a reply; the failed turn adds its own.
    let (earlier, _) = run(vec![
        start(),
        ev(
            2,
            "message.complete",
            json!({"status": "complete", "text": "old"}),
        ),
        ev(3, "message.start", json!({})),
        ev(
            4,
            "message.complete",
            json!({
                "status": "error",
                "partial": true,
                "text": "kept answer",
                "error": "provider refused"
            }),
        ),
    ]);
    assert_eq!(
        assistant_text(&earlier),
        vec!["old".to_string(), "kept answer".to_string()],
        "run 4 (earlier turn): both replies in order"
    );

    // Run 5: an error that is not marked partial never becomes the reply.
    let (plain, _) = run(vec![
        start(),
        ev(
            2,
            "message.complete",
            json!({"status": "error", "text": "model said", "error": "provider refused"}),
        ),
    ]);
    assert!(
        assistants(&plain).is_empty(),
        "run 5 (not partial, no cell): no assistant cell"
    );
    assert!(
        notices(&plain)
            .iter()
            .any(|note| note.kind == NoticeKind::Error && note.text == "provider refused"),
        "run 5: error notice"
    );
}

#[test]
fn interrupt_latch_suppresses_late_writes_until_next_start() {
    let events = vec![
        start(),
        ev(2, "message.delta", json!({"text": "Hi"})),
        ev(
            3,
            "tool.start",
            json!({"tool_id": "call-1", "name": "terminal"}),
        ),
        Event::Interrupt,
        ev(4, "message.delta", json!({"text": "NO"})),
        ev(
            5,
            "todo.updated",
            json!({"revision": 4, "todos": [{"text": "keep"}]}),
        ),
        Event::Interrupt,
    ];
    let (state, effects) = run(events);
    assert_eq!(
        effects
            .iter()
            .filter(|effect| matches!(effect, Effect::Interrupt { .. }))
            .count(),
        2
    );
    match &effects[0] {
        Effect::Interrupt {
            session_id,
            execution_generation,
            hold_queue: false,
        } => {
            assert_eq!(session_id.as_str(), SESSION);
            assert_eq!(*execution_generation, 1);
        }
        other => panic!("first effect was {other:?}"),
    }
    assert_eq!(assistant_text(&state), vec!["Hi".to_string()]);
    assert!(assistants(&state)[0].sealed);
    assert_eq!(tools(&state)[0].status, ToolStatus::Running);
    assert!(
        notices(&state)
            .iter()
            .all(|note| note.kind != NoticeKind::Interrupted)
    );
    assert_eq!(state.todo().unwrap().revision, 4);
    assert_eq!(state.turn(), &TurnState::Running);
}

#[test]
fn late_complete_after_interrupt_stays_interrupted() {
    let (state, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Hi"})),
        ev(
            3,
            "tool.start",
            json!({"tool_id": "call-1", "name": "terminal"}),
        ),
        Event::Interrupt,
        ev(
            4,
            "message.complete",
            json!({
                "status": "complete",
                "text": "secret",
                "usage": {"input": 5, "output": 1}
            }),
        ),
    ]);
    assert_eq!(state.turn(), &TurnState::Finished(TurnOutcome::Interrupted));
    assert_eq!(assistant_text(&state), vec!["Hi".to_string()]);
    assert!(assistants(&state)[0].sealed);
    assert_eq!(tools(&state)[0].status, ToolStatus::Unfinished);
    let interrupted: Vec<_> = notices(&state)
        .into_iter()
        .filter(|note| note.kind == NoticeKind::Interrupted)
        .collect();
    assert_eq!(interrupted.len(), 1);
    assert_eq!(interrupted[0].text, INTERRUPTED);
    assert_eq!(state.usage().input, Some(5));
}

#[test]
fn interrupt_needs_running_turn_and_failure_clears_latch() {
    let (idle, effects) = run(vec![Event::Interrupt]);
    assert!(effects.is_empty());
    assert_eq!(idle.turn(), &TurnState::Idle);

    let (early, effects) = run(vec![
        ev(1, "message.delta", json!({"text": "x"})),
        Event::Interrupt,
        ev(2, "message.delta", json!({"text": "Y"})),
    ]);
    assert!(effects.is_empty());
    assert_eq!(assistant_text(&early), vec!["xY".to_string()]);

    let (cleared, effects) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Hi"})),
        Event::Interrupt,
        ev(3, "message.delta", json!({"text": "NO"})),
        Event::InterruptFailed,
        ev(4, "message.delta", json!({"text": " there"})),
    ]);
    assert_eq!(effects.len(), 1);
    assert_eq!(assistant_text(&cleared), vec!["Hi there".to_string()]);
    assert_eq!(cleared.turn(), &TurnState::Running);
}

#[test]
fn interrupt_leaves_open_prompts_open() {
    let (state, _) = run(vec![
        start(),
        ev(
            2,
            "approval.request",
            approval_request("p1", 1, &["once", "deny"]),
        ),
        Event::Interrupt,
        ev(3, "message.complete", json!({"status": "interrupted"})),
    ]);
    assert_eq!(state.turn(), &TurnState::Finished(TurnOutcome::Interrupted));
    assert_eq!(state.open_prompts().count(), 1);
    let prompt = &prompts(&state)[0];
    assert!(matches!(prompt.state, PromptState::Open));
    assert!(!prompt.sealed);
}

#[test]
fn thinking_delta_is_activity_not_reasoning() {
    let (state, _) = run(vec![
        start(),
        ev(2, "thinking.delta", json!({"text": "spin"})),
    ]);
    assert_eq!(state.activity(), Some("spin"));
    assert!(reasoning(&state).is_empty());
    let (cleared, _) = run(vec![
        start(),
        ev(2, "thinking.delta", json!({"text": "spin"})),
        ev(3, "thinking.delta", json!({"text": ""})),
    ]);
    assert_eq!(cleared.activity(), None);
}

#[test]
fn reasoning_runs_are_separate_cells_complete_reasoning_once() {
    let (one, _) = run(vec![
        start(),
        ev(2, "reasoning.delta", json!({"text": "ab"})),
        ev(3, "reasoning.delta", json!({"text": "c"})),
    ]);
    assert_eq!(reasoning(&one).len(), 1);
    assert_eq!(reasoning(&one)[0].text, "abc");

    let (two, _) = run(vec![
        start(),
        ev(2, "reasoning.delta", json!({"text": "first"})),
        ev(3, "message.delta", json!({"text": "Hi"})),
        ev(4, "reasoning.delta", json!({"text": "second"})),
    ]);
    assert!(assistants(&two)[0].sealed);
    assert_eq!(reasoning(&two).len(), 2);
    assert!(reasoning(&two)[0].sealed);
    assert_eq!(reasoning(&two)[1].text, "second");

    let (from_complete, _) = run(vec![
        start(),
        ev(
            2,
            "message.complete",
            json!({"status": "complete", "text": "Hi", "reasoning": "because"}),
        ),
        ev(
            3,
            "message.complete",
            json!({"status": "complete", "text": "Hi", "reasoning": "again"}),
        ),
    ]);
    assert_eq!(reasoning(&from_complete).len(), 1);
    assert_eq!(reasoning(&from_complete)[0].text, "because");
    assert!(reasoning(&from_complete)[0].sealed);

    let (empty, _) = run(vec![start(), ev(2, "reasoning.delta", json!({"text": ""}))]);
    assert!(reasoning(&empty).is_empty());
}

/// The transcript order as one short line per cell, as a reader would scan it.
fn order(state: &SessionState) -> Vec<String> {
    state
        .cells()
        .iter()
        .map(|cell| match cell {
            Cell::Assistant(cell) => format!("reply {}", cell.text),
            Cell::Reasoning(cell) if cell.latest_step => {
                format!("thinking (latest step) {}", cell.text)
            }
            Cell::Reasoning(cell) => format!("thinking {}", cell.text),
            Cell::Tool(cell) => format!("tool {}", cell.tool_id),
            Cell::Prompt(cell) => format!("prompt {}", cell.key.prompt_id),
            Cell::Notice(cell) => format!("notice {}", cell.text),
            _ => "other".to_string(),
        })
        .collect()
}

#[test]
fn completion_reasoning_goes_before_the_streamed_reply() {
    let (state, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Hi"})),
        ev(
            3,
            "message.complete",
            json!({"status": "complete", "text": "Hi", "reasoning": "because"}),
        ),
    ]);
    assert_eq!(order(&state), vec!["thinking because", "reply Hi"]);
    assert!(reasoning(&state)[0].sealed);
    assert!(assistants(&state)[0].sealed);
}

#[test]
fn completion_reasoning_in_a_tool_turn_is_the_latest_step() {
    let (state, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Plan"})),
        ev(
            3,
            "tool.start",
            json!({"tool_id": "call-1", "name": "terminal"}),
        ),
        ev(
            4,
            "tool.complete",
            json!({"tool_id": "call-1", "name": "terminal", "result": "ok"}),
        ),
        ev(5, "message.delta", json!({"text": "Done"})),
        ev(
            6,
            "message.complete",
            json!({"status": "complete", "text": "Done", "reasoning": "why"}),
        ),
    ]);
    assert_eq!(
        order(&state),
        vec![
            "reply Plan",
            "tool call-1",
            "thinking (latest step) why",
            "reply Done"
        ]
    );
    assert_eq!(tools(&state)[0].status, ToolStatus::Succeeded);
}

/// Whether each reasoning cell is marked as the turn's only output, in order.
fn unanswered(state: &SessionState) -> Vec<bool> {
    reasoning(state).iter().map(|cell| cell.no_reply).collect()
}

fn tool_events(seq: u64) -> Vec<Event> {
    vec![
        ev(
            seq,
            "tool.start",
            json!({"tool_id": "call-1", "name": "terminal"}),
        ),
        ev(
            seq + 1,
            "tool.complete",
            json!({"tool_id": "call-1", "name": "terminal", "result": "ok"}),
        ),
    ]
}

#[test]
fn a_turn_that_ends_in_reasoning_marks_it_unanswered() {
    let (state, _) = run(vec![
        start(),
        ev(2, "reasoning.delta", json!({"text": "weighing it"})),
        ev(
            3,
            "message.complete",
            json!({"status": "complete", "text": ""}),
        ),
    ]);
    assert_eq!(unanswered(&state), vec![true]);
    assert!(reasoning(&state)[0].sealed);
}

#[test]
fn reasoning_followed_by_a_reply_is_answered() {
    let (state, _) = run(vec![
        start(),
        ev(2, "reasoning.delta", json!({"text": "weighing it"})),
        ev(3, "message.delta", json!({"text": "done"})),
        ev(
            4,
            "message.complete",
            json!({"status": "complete", "text": "done"}),
        ),
    ]);
    assert_eq!(unanswered(&state), vec![false]);
}

#[test]
fn reasoning_answered_only_by_the_completion_text_is_answered() {
    let (state, _) = run(vec![
        start(),
        ev(2, "reasoning.delta", json!({"text": "weighing it"})),
        ev(
            3,
            "message.complete",
            json!({"status": "complete", "text": "done"}),
        ),
    ]);
    assert_eq!(unanswered(&state), vec![false]);
}

#[test]
fn reasoning_before_a_tool_is_answered() {
    let mut events = vec![start(), ev(2, "reasoning.delta", json!({"text": "run it"}))];
    events.extend(tool_events(3));
    events.push(ev(
        5,
        "message.complete",
        json!({"status": "complete", "text": ""}),
    ));
    let (state, _) = run(events);
    assert_eq!(unanswered(&state), vec![false]);
}

#[test]
fn end_of_turn_reasoning_with_blank_text_is_unanswered() {
    let mut events = vec![start()];
    events.extend(tool_events(2));
    events.push(ev(
        4,
        "message.complete",
        json!({"status": "complete", "text": "", "reasoning": "last step"}),
    ));
    let (state, _) = run(events);
    assert!(reasoning(&state)[0].latest_step);
    assert_eq!(unanswered(&state), vec![true]);
}

#[test]
fn reasoning_in_a_turn_that_already_replied_is_answered() {
    let mut events = vec![start(), ev(2, "message.delta", json!({"text": "Plan"}))];
    events.extend(tool_events(3));
    events.push(ev(
        5,
        "message.complete",
        json!({"status": "complete", "text": "", "reasoning": "last step"}),
    ));
    let (state, _) = run(events);
    assert_eq!(unanswered(&state), vec![false]);
}

#[test]
fn an_interrupted_or_failed_turn_keeps_reasoning_collapsible() {
    let (interrupted, _) = run(vec![
        start(),
        ev(2, "reasoning.delta", json!({"text": "weighing it"})),
        Event::Interrupt,
        ev(
            3,
            "message.complete",
            json!({"status": "interrupted", "text": ""}),
        ),
    ]);
    assert_eq!(unanswered(&interrupted), vec![false]);
    let (failed, _) = run(vec![
        start(),
        ev(2, "reasoning.delta", json!({"text": "weighing it"})),
        ev(
            3,
            "message.complete",
            json!({"status": "error", "error": "boom"}),
        ),
    ]);
    assert_eq!(unanswered(&failed), vec![false]);
}

#[test]
fn completion_reasoning_that_repeats_this_turns_commentary_is_not_drawn_again() {
    let events = |reasoning: &str| {
        vec![
            start(),
            ev(2, "message.delta", json!({"text": "Found the file."})),
            ev(
                3,
                "tool.start",
                json!({"tool_id": "call-1", "name": "terminal"}),
            ),
            ev(
                4,
                "tool.complete",
                json!({"tool_id": "call-1", "name": "terminal", "result": "ok"}),
            ),
            ev(5, "message.delta", json!({"text": "Done"})),
            ev(
                6,
                "message.complete",
                json!({"status": "complete", "text": "Done", "reasoning": reasoning}),
            ),
        ]
    };
    let (repeated, _) = run(events(" Found the file.\n"));
    assert_eq!(
        order(&repeated),
        vec!["reply Found the file.", "tool call-1", "reply Done"]
    );
    // Reasoning the reader has not seen is still drawn.
    let (fresh, _) = run(events("Found the file, now reading it."));
    assert_eq!(
        order(&fresh),
        vec![
            "reply Found the file.",
            "tool call-1",
            "thinking (latest step) Found the file, now reading it.",
            "reply Done"
        ]
    );
    // Only the paragraph already shown is left out.
    let (partly, _) = run(events("Checking the folder first.\n\nFound the file."));
    assert_eq!(
        order(&partly),
        vec![
            "reply Found the file.",
            "tool call-1",
            "thinking (latest step) Checking the folder first.",
            "reply Done"
        ]
    );
}

#[test]
fn completion_reasoning_after_a_sealed_reply_appends() {
    let (state, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Hi"})),
        ev(3, "message.delta", json!({"text": null})),
        ev(
            4,
            "message.complete",
            json!({"status": "complete", "text": "Hi", "reasoning": "because"}),
        ),
    ]);
    assert_eq!(order(&state), vec!["reply Hi", "thinking because"]);
}

#[test]
fn completion_reasoning_insert_keeps_prompt_positions() {
    let (state, effects) = run(vec![
        start(),
        ev(
            2,
            "tool.start",
            json!({"tool_id": "call-1", "name": "terminal"}),
        ),
        ev(3, "message.delta", json!({"text": "Asking"})),
        ev(
            4,
            "approval.request",
            approval_request("p1", 1, &["once", "deny"]),
        ),
        ev(5, "message.delta", json!({"text": " first"})),
        ev(
            6,
            "message.complete",
            json!({"status": "complete", "text": "Asking first", "reasoning": "careful"}),
        ),
        Event::AnswerApproval {
            key: key("p1", 1),
            choice: "once".to_string(),
        },
    ]);
    // The approval sealed "Asking", so the text after it is a reply of its own and the
    // end-of-turn reasoning goes in front of that one.
    assert_eq!(
        order(&state),
        vec![
            "tool call-1",
            "reply Asking",
            "prompt p1",
            "thinking (latest step) careful",
            "reply  first",
        ]
    );
    assert!(effects.iter().any(
        |effect| matches!(effect, Effect::RespondApproval { choice, .. } if choice == "once")
    ));
    assert!(
        matches!(prompts(&state)[0].state, PromptState::Answering(ref value) if value == "once")
    );
    assert_eq!(state.open_prompts().count(), 1);
}

/// The index of the first cell whose short line is `wanted`.
fn position(state: &SessionState, wanted: &str) -> usize {
    order(state)
        .iter()
        .position(|line| line == wanted)
        .unwrap_or_else(|| panic!("no {wanted:?} in {:?}", order(state)))
}

#[test]
fn a_question_seals_the_open_reply_so_it_commits_while_the_card_waits() {
    let reply = "| step | what |\n|---|---|\n| 1 | plan |\n\nWhich one?";
    let (asked, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": reply})),
        ev(
            3,
            "clarify.request",
            clarify_request("c1", 1, "Which path?"),
        ),
    ]);
    assert_eq!(
        order(&asked),
        vec![format!("reply {reply}"), "prompt c1".to_string()]
    );
    assert!(
        assistants(&asked)[0].sealed,
        "the reply stays open behind the question card"
    );
    assert!(
        asked.final_prefix_len() > position(&asked, &format!("reply {reply}")),
        "the reply is not final, so it never reaches scrollback while the card waits"
    );

    // Text after the answer starts a new reply, and the final text is not drawn a third time.
    let (answered, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": reply})),
        ev(
            3,
            "clarify.request",
            clarify_request("c1", 1, "Which path?"),
        ),
        ev(
            4,
            "clarify.settled",
            clarify_request("c1", 1, "Which path?"),
        ),
        ev(
            5,
            "message.delta",
            json!({"text": "\n\nGoing with plan 1."}),
        ),
        ev(
            6,
            "message.complete",
            json!({
                "status": "complete",
                "text": format!("{reply}\n\nGoing with plan 1."),
            }),
        ),
    ]);
    assert_eq!(
        assistant_text(&answered),
        vec![reply.to_string(), "Going with plan 1.".to_string()]
    );
    assert!(position(&answered, "prompt c1") < position(&answered, "reply Going with plan 1."));
}

#[test]
fn an_approval_seals_the_open_reasoning_block() {
    let (state, _) = run(vec![
        start(),
        ev(2, "reasoning.delta", json!({"text": "Checking the folder"})),
        ev(
            3,
            "approval.request",
            approval_request("p1", 1, &["once", "deny"]),
        ),
        ev(4, "reasoning.delta", json!({"text": "Now deleting"})),
    ]);
    assert_eq!(
        order(&state),
        vec![
            "thinking Checking the folder",
            "prompt p1",
            "thinking Now deleting"
        ]
    );
    assert!(reasoning(&state)[0].sealed);
    assert!(state.final_prefix_len() >= 1);
}

#[test]
fn a_question_after_the_clarify_tool_started_keeps_one_reply() {
    // The recorded order: the clarify tool's start seals the reply before the request comes.
    let (state, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Plan first."})),
        ev(3, "tool.generating", json!({"name": "clarify"})),
        ev(4, "message.delta", json!({"text": " Then ask."})),
        ev(
            5,
            "tool.start",
            json!({"tool_id": "call-1", "name": "clarify"}),
        ),
        ev(
            6,
            "clarify.request",
            clarify_request("c1", 1, "Which path?"),
        ),
        ev(
            7,
            "message.complete",
            json!({"status": "complete", "text": "Plan first. Then ask."}),
        ),
    ]);
    assert_eq!(
        order(&state),
        vec!["reply Plan first. Then ask.", "tool call-1", "prompt c1"]
    );
}

#[test]
fn tool_complete_without_start_still_makes_a_cell() {
    let (state, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Hi"})),
        ev(3, "reasoning.delta", json!({"text": "think"})),
        ev(
            4,
            "tool.complete",
            json!({"tool_id": "call-9", "name": "terminal", "result": "ok"}),
        ),
    ]);
    assert!(assistants(&state)[0].sealed);
    assert!(reasoning(&state)[0].sealed);
    assert_eq!(tools(&state).len(), 1);
    assert_eq!(tools(&state)[0].tool_id, "call-9");
    assert_eq!(tools(&state)[0].status, ToolStatus::Succeeded);
    assert_eq!(tools(&state)[0].result.as_deref(), Some("ok"));
}

#[test]
fn tool_complete_keeps_start_context_and_marks_errors() {
    let (failed, _) = run(vec![
        start(),
        ev(
            2,
            "tool.start",
            json!({
                "tool_id": "call-2",
                "name": "terminal",
                "context": "ls -la"
            }),
        ),
        ev(
            3,
            "tool.complete",
            json!({
                "tool_id": "call-2",
                "name": "terminal",
                "context": "rm -rf .pytest_cache + 1 command",
                "is_error": true
            }),
        ),
    ]);
    assert_eq!(tools(&failed)[0].context.as_deref(), Some("ls -la"));
    assert_eq!(tools(&failed)[0].status, ToolStatus::Failed);

    let (filled, _) = run(vec![
        start(),
        ev(
            2,
            "tool.start",
            json!({"tool_id": "call-3", "name": "terminal"}),
        ),
        ev(
            3,
            "tool.complete",
            json!({
                "tool_id": "call-3",
                "name": "terminal",
                "context": "ls",
                "is_error": false
            }),
        ),
    ]);
    assert_eq!(tools(&filled)[0].context.as_deref(), Some("ls"));
    assert_eq!(tools(&filled)[0].status, ToolStatus::Succeeded);
}

#[test]
fn running_tools_become_unfinished_and_repeats_change_nothing() {
    let (done, _) = run(vec![
        start(),
        ev(
            2,
            "tool.start",
            json!({"tool_id": "call-1", "name": "terminal"}),
        ),
        ev(
            3,
            "tool.complete",
            json!({"tool_id": "call-1", "name": "terminal", "result": "first"}),
        ),
        ev(
            4,
            "tool.complete",
            json!({"tool_id": "call-1", "name": "terminal", "result": "second"}),
        ),
    ]);
    assert_eq!(tools(&done)[0].status, ToolStatus::Succeeded);
    assert_eq!(tools(&done)[0].result.as_deref(), Some("first"));

    let (open, _) = run(vec![
        start(),
        ev(
            2,
            "tool.start",
            json!({"tool_id": "call-1", "name": "terminal"}),
        ),
        ev(
            3,
            "message.complete",
            json!({"status": "complete", "text": "Hi"}),
        ),
        ev(
            4,
            "tool.complete",
            json!({"tool_id": "call-1", "name": "terminal", "result": "late"}),
        ),
    ]);
    assert_eq!(tools(&open)[0].status, ToolStatus::Unfinished);
    assert!(tools(&open)[0].result.is_none());
}

#[test]
fn an_abandoned_turn_ends_and_seals_what_streamed() {
    let (mut state, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Hal"})),
        ev(
            3,
            "tool.start",
            json!({"tool_id": "call-1", "name": "terminal"}),
        ),
    ]);
    assert_eq!(state.turn(), &TurnState::Running);
    state.abandon_turn();
    assert_eq!(state.turn(), &TurnState::Idle);
    assert!(state.activity().is_none());
    assert!(assistants(&state)[0].sealed);
    assert_eq!(tools(&state)[0].status, ToolStatus::Unfinished);
    assert!(state.live_tail().is_empty(), "{:?}", state.live_tail());

    // An idle session is left as it is.
    let before = state.clone();
    state.abandon_turn();
    assert_eq!(state.cells(), before.cells());
}

#[test]
fn inline_diff_is_stripped_of_escape_sequences() {
    let (coloured, _) = run(vec![
        start(),
        ev(
            2,
            "tool.complete",
            json!({
                "tool_id": "call-1",
                "name": "terminal",
                "inline_diff": "\u{1b}[31mred\u{1b}[0m"
            }),
        ),
    ]);
    assert_eq!(tools(&coloured)[0].diff.as_deref(), Some("red"));

    let (blank, _) = run(vec![
        start(),
        ev(
            2,
            "tool.complete",
            json!({
                "tool_id": "call-2",
                "name": "terminal",
                "inline_diff": "\u{1b}[31m\u{1b}[0m"
            }),
        ),
    ]);
    assert!(tools(&blank)[0].diff.is_none());

    let (kept, _) = run(vec![
        start(),
        ev(
            2,
            "tool.complete",
            json!({
                "tool_id": "call-3",
                "name": "terminal",
                "inline_diff": "review diff\na/old -> b/new"
            }),
        ),
    ]);
    let diff = tools(&kept)[0].diff.as_deref().unwrap();
    assert!(diff.contains("review diff"));
    assert!(diff.contains("a/old -> b/new"));
}

#[test]
fn todo_update_with_an_older_revision_is_ignored() {
    let (state, _) = run(vec![
        ev(1, "todo.updated", json!({"revision": 2, "todos": ["a"]})),
        ev(2, "todo.updated", json!({"revision": 1, "todos": ["b"]})),
        ev(3, "todo.updated", json!({"revision": 2, "todos": ["c"]})),
    ]);
    assert_eq!(state.todo().unwrap().revision, 2);
    assert_eq!(state.todo().unwrap().todos, vec![json!("c")]);
}

#[test]
fn repeated_status_update_is_recorded_once() {
    let (state, _) = run(vec![
        ev(
            1,
            "status.update",
            json!({"kind": "goal", "text": "working"}),
        ),
        ev(
            2,
            "status.update",
            json!({"kind": "goal", "text": "working"}),
        ),
        ev(3, "status.update", json!({"kind": "goal", "text": "done"})),
        ev(4, "status.update", json!({"kind": "goal", "text": ""})),
    ]);
    assert_eq!(state.status_log().len(), 2);
    assert_eq!(state.status_log()[0].text, "working");
    assert_eq!(state.status_log()[1].text, "done");
    assert!(state.status().is_none());
}

#[test]
fn usage_merges_field_by_field() {
    let (state, _) = run(vec![
        ev(
            1,
            "session.usage",
            json!({"usage": {"input": 1, "model": "m"}}),
        ),
        ev(2, "session.usage", json!({"usage": {"output": 4}})),
        ev(
            3,
            "session.usage",
            json!({"usage": {"input": null, "output": 5}}),
        ),
    ]);
    assert_eq!(state.usage().input, Some(1));
    assert_eq!(state.usage().output, Some(5));
    assert_eq!(state.usage().model.as_deref(), Some("m"));
}

#[test]
fn usage_missing_field_is_not_zero_and_nested_wins() {
    let (zero, _) = run(vec![ev(
        1,
        "session.usage",
        json!({"usage": {"input": 0, "output": null, "model": ""}}),
    )]);
    assert_eq!(zero.usage().input, Some(0));
    assert_eq!(zero.usage().output, None);
    assert_eq!(zero.usage().model, None);

    let (replaced, _) = run(vec![
        ev(1, "session.usage", json!({"usage": {"input": 5}})),
        ev(
            2,
            "session.usage",
            json!({"usage": {"input": 8}, "input_tokens": 1}),
        ),
        ev(3, "session.usage", json!({"usage": {"input": "no"}})),
    ]);
    assert_eq!(replaced.usage().input, Some(8));
}

#[test]
fn duplicate_approval_request_keeps_one_prompt() {
    let (state, _) = run(vec![
        ev(
            1,
            "approval.request",
            approval_request("p1", 1, &["once", "deny"]),
        ),
        ev(
            2,
            "approval.request",
            approval_request("p1", 1, &["once", "deny"]),
        ),
    ]);
    assert_eq!(prompts(&state).len(), 1);
    assert_eq!(state.open_prompts().count(), 1);

    let missing =
        json!({"kind": "approval", "command": "rm -rf .pytest_cache", "choices": ["once"]});
    let (state, _) = run(vec![ev(1, "approval.request", missing)]);
    assert!(prompts(&state).is_empty());
    assert_eq!(state.open_prompts().count(), 0);
    assert!(
        notices(&state)
            .iter()
            .any(|note| note.kind == NoticeKind::Diagnostic && note.text == CANNOT_ANSWER)
    );

    let bad_generation = json!({
        "kind": "approval",
        "prompt_id": "p1",
        "execution_generation": "nope",
        "choices": ["once"]
    });
    let (state, _) = run(vec![ev(1, "approval.request", bad_generation)]);
    assert!(prompts(&state).is_empty());
    assert_eq!(state.open_prompts().count(), 0);
    assert_eq!(
        notices(&state)
            .iter()
            .filter(|note| note.text == CANNOT_ANSWER)
            .count(),
        1
    );
}

#[test]
fn same_prompt_id_in_another_generation_is_another_prompt() {
    let (state, _) = run(vec![
        ev(1, "approval.request", approval_request("p1", 1, &["once"])),
        ev_gen(
            2,
            2,
            "approval.request",
            approval_request("p1", 2, &["once"]),
        ),
    ]);
    assert_eq!(prompts(&state).len(), 2);
    assert_eq!(state.open_prompts().count(), 2);
}

#[test]
fn answer_with_wrong_generation_or_unknown_prompt_is_refused() {
    let (state, effects) = run(vec![
        ev(
            1,
            "approval.request",
            approval_request("p1", 1, &["once", "deny"]),
        ),
        Event::AnswerApproval {
            key: key("p1", 9),
            choice: "once".to_string(),
        },
    ]);
    assert_eq!(
        effects,
        vec![Effect::RefuseAnswer {
            key: key("p1", 9),
            reason: AnswerRefusal::NoSuchPrompt
        }]
    );
    assert!(matches!(prompts(&state)[0].state, PromptState::Open));

    let (state, effects) = run(vec![
        ev(1, "approval.request", approval_request("p1", 1, &["once"])),
        Event::AnswerApproval {
            key: key("missing", 1),
            choice: "once".to_string(),
        },
    ]);
    assert!(matches!(
        effects[0],
        Effect::RefuseAnswer {
            reason: AnswerRefusal::NoSuchPrompt,
            ..
        }
    ));
    assert!(matches!(prompts(&state)[0].state, PromptState::Open));
}

#[test]
fn second_answer_is_refused_and_failure_reopens() {
    let (state, effects) = run(vec![
        ev(
            1,
            "approval.request",
            approval_request("p1", 1, &["once", "session", "deny"]),
        ),
        Event::AnswerApproval {
            key: key("p1", 1),
            choice: "once".to_string(),
        },
        Event::AnswerApproval {
            key: key("p1", 1),
            choice: "session".to_string(),
        },
        Event::AnswerFailed { key: key("p1", 1) },
        Event::AnswerApproval {
            key: key("p1", 1),
            choice: "session".to_string(),
        },
    ]);
    assert!(matches!(effects[0], Effect::RespondApproval { ref choice, .. } if choice == "once"));
    assert!(matches!(
        effects[1],
        Effect::RefuseAnswer {
            reason: AnswerRefusal::AlreadyAnswered,
            ..
        }
    ));
    assert!(
        matches!(effects[2], Effect::RespondApproval { ref choice, .. } if choice == "session")
    );
    assert!(
        matches!(prompts(&state)[0].state, PromptState::Answering(ref value) if value == "session")
    );
}

#[test]
fn withdrawn_approval_seals_on_settled_and_on_cancelled() {
    let (settled, effects) = run(vec![
        ev(1, "approval.request", approval_request("p1", 1, &["once"])),
        ev(
            2,
            "approval.settled",
            json!({"prompt_id": "p1", "execution_generation": 1}),
        ),
    ]);
    assert!(effects.is_empty());
    let cells = prompts(&settled);
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].key.prompt_id, "p1");
    assert_eq!(cells[0].kind, PromptKind::Approval);
    assert_eq!(cells[0].state, PromptState::Settled(Settlement::Elsewhere));
    assert!(cells[0].sealed);
    assert_eq!(settled.open_prompts().count(), 0);

    let (cancelled, effects) = run(vec![
        ev(1, "approval.request", approval_request("p1", 1, &["once"])),
        ev(
            2,
            "approval.cancelled",
            json!({
                "cancelled_count": 1,
                "reason": "superseded",
                "request_ids": ["p1"],
                "session_id": SESSION,
                "stored_session_id": "stored-1"
            }),
        ),
    ]);
    assert!(effects.is_empty());
    let cells = prompts(&cancelled);
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].key.prompt_id, "p1");
    assert_eq!(cells[0].kind, PromptKind::Approval);
    assert_eq!(cells[0].state, PromptState::Settled(Settlement::Elsewhere));
    assert!(cells[0].sealed);
    assert_eq!(cancelled.open_prompts().count(), 0);
}

#[test]
fn approval_cancelled_seals_named_cards_and_withdraws_the_unlisted_remainder() {
    let payload = |count: i64, ids: &[&str], session: &str| {
        json!({
            "cancelled_count": count,
            "reason": "interrupt",
            "request_ids": ids,
            "session_id": session,
            "stored_session_id": "stored-1",
        })
    };

    let (sealed, effects) = run(vec![
        ev(
            1,
            "approval.request",
            approval_request("p1", 1, &["once", "deny"]),
        ),
        ev(2, "approval.cancelled", payload(1, &["p1"], SESSION)),
        Event::AnswerApproval {
            key: key("p1", 1),
            choice: "once".to_string(),
        },
    ]);
    assert!(
        effects
            .iter()
            .all(|effect| !matches!(effect, Effect::RespondApproval { .. })),
        "a sealed approval must not emit approval.respond: {effects:?}"
    );
    assert!(matches!(
        effects.last(),
        Some(Effect::RefuseAnswer {
            reason: AnswerRefusal::AlreadyAnswered,
            ..
        })
    ));
    let cell = prompts(&sealed)
        .into_iter()
        .find(|prompt| prompt.key.prompt_id == "p1")
        .expect("named approval");
    assert_eq!(cell.state, PromptState::Settled(Settlement::Elsewhere));
    assert!(cell.sealed);
    assert_eq!(sealed.open_prompts().count(), 0);

    let (excess, effects) = run(vec![
        ev(1, "approval.request", approval_request("p1", 1, &["once"])),
        ev(2, "approval.request", approval_request("p2", 1, &["deny"])),
        ev(
            3,
            "clarify.request",
            clarify_request("c1", 1, "Which path?"),
        ),
        ev(4, "approval.cancelled", payload(2, &["p1"], SESSION)),
        Event::AnswerApproval {
            key: key("p2", 1),
            choice: "deny".to_string(),
        },
    ]);
    assert!(
        effects
            .iter()
            .all(|effect| !matches!(effect, Effect::RespondApproval { .. })),
        "an unlisted approval withdrawn by count must not be answerable: {effects:?}"
    );
    assert!(matches!(
        effects.last(),
        Some(Effect::RefuseAnswer {
            reason: AnswerRefusal::AlreadyAnswered,
            ..
        })
    ));
    for id in ["p1", "p2"] {
        let cell = prompts(&excess)
            .into_iter()
            .find(|prompt| prompt.key.prompt_id == id)
            .expect(id);
        assert_eq!(cell.state, PromptState::Settled(Settlement::Elsewhere));
        assert!(cell.sealed, "{id} stays answerable");
    }
    let clarify = prompts(&excess)
        .into_iter()
        .find(|prompt| prompt.key.prompt_id == "c1")
        .expect("clarify");
    assert_eq!(clarify.kind, PromptKind::Clarify);
    assert_eq!(clarify.state, PromptState::Open);
    assert!(!clarify.sealed);

    let (blank_ids, _) = run(vec![
        ev(1, "approval.request", approval_request("p9", 1, &["once"])),
        ev(2, "approval.cancelled", payload(1, &[], SESSION)),
    ]);
    assert_eq!(
        blank_ids.open_prompts().count(),
        0,
        "a count with no request ids must withdraw the session's open approvals"
    );

    let (exact, _) = run(vec![
        ev(1, "approval.request", approval_request("p1", 1, &["once"])),
        ev(2, "approval.request", approval_request("p2", 1, &["deny"])),
        ev(3, "approval.cancelled", payload(1, &["p1"], SESSION)),
    ]);
    assert!(
        prompts(&exact)
            .into_iter()
            .find(|prompt| prompt.key.prompt_id == "p1")
            .is_some_and(|prompt| prompt.sealed)
    );
    assert!(
        prompts(&exact)
            .into_iter()
            .find(|prompt| prompt.key.prompt_id == "p2")
            .is_some_and(|prompt| prompt.state == PromptState::Open && !prompt.sealed),
        "a fully listed cancellation must leave other approvals open"
    );

    let (mut other, _) = drive::reduce(
        "other-session",
        vec![ev_session(
            "other-session",
            1,
            "approval.request",
            approval_request("p-other", 1, &["once"]),
        )],
    );
    let _ = update(
        &mut other,
        ev_session(
            "other-session",
            2,
            "approval.cancelled",
            payload(3, &["p-other", "p1"], SESSION),
        ),
    );
    let _ = update(
        &mut other,
        ev_session(
            SESSION,
            3,
            "approval.cancelled",
            payload(3, &["p-other"], SESSION),
        ),
    );
    assert_eq!(other.open_prompts().count(), 1);
    assert_eq!(
        other
            .open_prompts()
            .next()
            .map(|prompt| prompt.key.prompt_id.as_str()),
        Some("p-other")
    );
    assert!(matches!(
        other.open_prompts().next().map(|prompt| &prompt.state),
        Some(PromptState::Open)
    ));
}

#[test]
fn settled_closes_only_matching_prompt_cancels_change_nothing() {
    let before = vec![
        ev(1, "approval.request", approval_request("p1", 1, &["once"])),
        ev(
            2,
            "clarify.request",
            clarify_request("p2", 1, "Which path?"),
        ),
    ];
    let (open, _) = run(before.clone());
    let mut events = before;
    events.push(ev(
        3,
        "approval.settled",
        json!({"prompt_id": "p1", "execution_generation": 1}),
    ));
    events.push(ev(
        4,
        "approval.cancelled",
        json!({
            "cancelled_count": 1,
            "reason": "superseded",
            "request_ids": ["p9"],
            "session_id": SESSION,
            "stored_session_id": "stored-1"
        }),
    ));
    events.push(ev(
        5,
        "request.cancel",
        json!({"id": "p2", "method": "clarify", "reason": "gone"}),
    ));
    let (state, _) = run(events);
    assert_eq!(prompts(&open).len(), prompts(&state).len());
    let cells = prompts(&state);
    let first = cells
        .iter()
        .find(|prompt| prompt.key.prompt_id == "p1")
        .unwrap();
    assert!(matches!(
        first.state,
        PromptState::Settled(Settlement::Elsewhere)
    ));
    assert!(first.sealed);
    let second = cells
        .iter()
        .find(|prompt| prompt.key.prompt_id == "p2")
        .unwrap();
    assert!(matches!(second.state, PromptState::Open));
    assert!(!second.sealed);
}

#[test]
fn approval_choice_must_be_one_offered() {
    let (refused, effects) = run(vec![
        ev(
            1,
            "approval.request",
            approval_request("p1", 1, &["once", "deny"]),
        ),
        Event::AnswerApproval {
            key: key("p1", 1),
            choice: "nope".to_string(),
        },
    ]);
    assert_eq!(
        effects,
        vec![Effect::RefuseAnswer {
            key: key("p1", 1),
            reason: AnswerRefusal::ChoiceNotOffered
        }]
    );
    assert!(matches!(prompts(&refused)[0].state, PromptState::Open));

    let (empty, effects) = run(vec![
        ev(1, "approval.request", approval_request("p-empty", 1, &[])),
        Event::AnswerApproval {
            key: key("p-empty", 1),
            choice: "once".to_string(),
        },
    ]);
    assert!(matches!(
        effects[0],
        Effect::RefuseAnswer {
            reason: AnswerRefusal::ChoiceNotOffered,
            ..
        }
    ));
    assert!(matches!(prompts(&empty)[0].state, PromptState::Open));

    let (accepted, effects) = run(vec![
        ev(
            1,
            "approval.request",
            approval_request("p1", 1, &["once", "deny"]),
        ),
        Event::AnswerApproval {
            key: key("p1", 1),
            choice: "once".to_string(),
        },
    ]);
    assert!(matches!(effects[0], Effect::RespondApproval { ref choice, .. } if choice == "once"));
    assert!(
        matches!(prompts(&accepted)[0].state, PromptState::Answering(ref value) if value == "once")
    );
}

#[test]
fn an_event_of_a_newer_hermes_is_kept_by_name_and_says_nothing() {
    let (state, effects) = run(vec![
        ev(1, "x.bogus", json!({})),
        ev(2, "x.bogus", json!({})),
    ]);
    assert_eq!(state.unknown_event_types(), &["x.bogus".to_string()]);
    assert!(state.cells().is_empty(), "{:?}", state.cells());
    assert!(effects.is_empty());

    let (cleared, _) = run(vec![
        ev(1, "x.bogus", json!({})),
        Event::ConnectionOpened { generation: 2 },
        ev(2, "x.other", json!({})),
    ]);
    assert_eq!(cleared.unknown_event_types(), &["x.other".to_string()]);

    for name in ["n".repeat(65), "has space".to_owned()] {
        let (state, _) = run(vec![ev(1, &name, json!({}))]);
        assert_eq!(state.unknown_event_types(), &["an unnamed type".to_owned()]);
        assert!(state.cells().is_empty());
    }

    let mut batch = Vec::new();
    for index in 1u64..=9 {
        batch.push(ev(index, &format!("x.{index}"), json!({})));
    }
    let (nine, _) = run(batch);
    assert_eq!(nine.unknown_event_types().len(), 8);
    assert!(!nine.unknown_event_types().iter().any(|name| name == "x.9"));
}

#[test]
fn known_but_unmodelled_events_are_silent() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../hermes-contract/vendor/gateway-contract.openrpc.json");
    let text = std::fs::read_to_string(&path).expect("vendored gateway contract");
    let document: Value = serde_json::from_str(&text).expect("vendored gateway contract is JSON");
    let names: Vec<String> = document["x-notifications"]
        .as_array()
        .expect("x-notifications")
        .iter()
        .filter_map(|item| item.get("name").and_then(Value::as_str).map(str::to_string))
        .collect();
    const EXTRAS: &[&str] = &["agent.step", "session.updated", "session.tools_changed"];
    for name in &names {
        let generated = generated_variant(name);
        let allowed = generated || EXTRAS.contains(&name.as_str()) || name.starts_with("subagent.");
        assert!(
            allowed,
            "{name} is neither a generated notification nor on the silent list"
        );
    }

    let (state, effects) = run(vec![
        ev(1, "agent.step", json!({})),
        ev(2, "session.updated", json!({})),
        ev(3, "session.tools_changed", json!({})),
        ev(4, "subagent.start", json!({})),
        ev(5, "notice", json!({"message": "disk"})),
        ev(
            6,
            "approval.cancelled",
            json!({
                "cancelled_count": 0,
                "reason": "none",
                "request_ids": [],
                "session_id": SESSION,
                "stored_session_id": "stored-1"
            }),
        ),
    ]);
    assert!(state.cells().is_empty());
    assert!(state.unknown_event_types().is_empty());
    assert!(effects.is_empty());
}

/// Hermes 1.1 sends these to every terminal client; before the contract named them, the first of
/// each kind drew a notice that Talaria does not recognise it.
#[test]
fn events_new_in_hermes_1_1_are_silent() {
    let (state, effects) = run(vec![
        ev(
            1,
            "prompt.suggestion",
            json!({"text": "now run the tests", "turn_id": "turn-1"}),
        ),
        ev(
            2,
            "provider.auth.changed",
            json!({
                "checked_at": 1.0,
                "cli_command": "hermes auth",
                "provider": "nous",
                "provider_label": "Nous",
                "status": "stale"
            }),
        ),
        ev(3, "model_catalog.changed", json!({})),
    ]);
    assert!(state.cells().is_empty(), "{:?}", state.cells());
    assert!(state.unknown_event_types().is_empty());
    assert!(effects.is_empty());
}

/// The list the workflow view also reads: every event on it is silent here, so the two cannot
/// disagree about what Hermes is expected to send.
#[test]
fn every_event_on_the_shared_known_list_is_silent() {
    let events: Vec<_> = hermes_contract::events::KNOWN_UNDRAWN_EVENTS
        .iter()
        .enumerate()
        .map(|(index, name)| ev(index as u64 + 1, name, json!({})))
        .collect();
    assert!(!events.is_empty());
    let (state, _) = run(events);
    assert!(state.cells().is_empty());
    assert!(state.unknown_event_types().is_empty());
}

fn generated_variant(name: &str) -> bool {
    let raw = json!({"type": name, "session_id": SESSION, "payload": {}});
    match EventFrame::from_params(&raw) {
        Ok(frame) => !matches!(frame.notification, Notification::Unknown(_)),
        Err(_) => true,
    }
}

#[test]
fn another_sessions_event_changes_nothing() {
    let base = vec![start(), ev(2, "message.delta", json!({"text": "Hi"}))];
    let (left, _) = run(base.clone());
    let mut with_other = base.clone();
    with_other.push(ev_session(
        "other-session",
        3,
        "message.delta",
        json!({"text": "NO"}),
    ));
    with_other.push(events::session_event(
        "",
        json!({
            "type": "message.delta",
            "session_id": SESSION,
            "replay_epoch": "epoch-1",
            "seq": 4,
            "execution_generation": 1,
            "payload": {"text": "NO"}
        }),
    ));
    let (right, _) = run(with_other);
    assert_eq!(left.cells(), right.cells());
    assert_eq!(left.cursor(), right.cursor());
}

#[test]
fn replay_gap_and_epoch_change_set_needs_resume_only() {
    let base = vec![start(), ev(2, "message.delta", json!({"text": "Hi"}))];
    let (before, _) = run(base.clone());
    let mut gapped = base.clone();
    gapped.push(events::ev_noseq(
        "session.replay_gap",
        json!({"latest_seq": 9, "replay_epoch": "epoch-1"}),
    ));
    let (after_gap, _) = run(gapped);
    assert!(after_gap.needs_resume());
    assert_eq!(before.cells(), after_gap.cells());
    assert_eq!(before.cursor(), after_gap.cursor());

    let mut shifted = base;
    shifted.push(events::session_event(
        SESSION,
        json!({
            "type": "message.delta",
            "session_id": SESSION,
            "replay_epoch": "epoch-2",
            "seq": 1,
            "execution_generation": 1,
            "payload": {"text": "NO"}
        }),
    ));
    let (after_epoch, _) = run(shifted);
    assert!(after_epoch.needs_resume());
    assert_eq!(assistant_text(&after_epoch), vec!["Hi".to_string()]);

    let (adopted, _) = run(vec![ev(3, "message.delta", json!({"text": "Hi"}))]);
    assert_eq!(adopted.cursor().replay_epoch.as_deref(), Some("epoch-1"));
    assert_eq!(adopted.cursor().last_seq, 3);
    assert!(!adopted.needs_resume());

    let (repeated, _) = run(vec![
        ev(1, "message.start", json!({})),
        ev(1, "message.delta", json!({"text": "NO"})),
        ev(2, "message.delta", json!({"text": "Yes"})),
    ]);
    assert_eq!(assistant_text(&repeated), vec!["Yes".to_string()]);
    assert_eq!(repeated.cursor().last_seq, 2);
}

#[test]
fn submit_orders_user_cells_and_failed_submit_is_dropped() {
    let (idle, effects) = run(vec![submit("now", "s-now"), submit("   ", "s-blank")]);
    assert_eq!(users(&idle), vec!["now".to_string()]);
    assert_eq!(effects.len(), 1);
    match &effects[0] {
        Effect::SendPrompt {
            session_id,
            text,
            submission_id,
            ..
        } => {
            assert_eq!(session_id.as_str(), SESSION);
            assert_eq!(text, "now");
            assert_eq!(submission_id, "s-now");
        }
        other => panic!("effect was {other:?}"),
    }
    assert_eq!(idle.turn(), &TurnState::Idle);

    let (queued, effects) = run(vec![
        start(),
        submit("one", "s1"),
        submit("two", "s2"),
        Event::SubmitFailed {
            submission_id: "s1".to_string(),
            reason: "refused".to_string(),
        },
        ev(2, "message.complete", json!({"status": "complete"})),
        ev(3, "message.start", json!({})),
    ]);
    assert_eq!(users(&queued), vec!["two".to_string()]);
    assert_eq!(
        effects
            .iter()
            .filter(|effect| matches!(effect, Effect::SendPrompt { .. }))
            .count(),
        2
    );
    assert!(
        notices(&queued)
            .iter()
            .any(|note| note.kind == NoticeKind::Error && note.text == "refused")
    );

    let (placed, _) = run(vec![
        submit("keep", "s-keep"),
        submit("drop", "s-drop"),
        Event::SubmitFailed {
            submission_id: "s-drop".to_string(),
            reason: "no turn".to_string(),
        },
        start(),
    ]);
    assert_eq!(users(&placed), vec!["keep".to_string()]);
}

#[test]
fn automation_message_start_adds_a_header_notice() {
    let (auto, _) = run(vec![ev(
        1,
        "message.start",
        json!({"display_text": "Ran the check"}),
    )]);
    assert!(
        notices(&auto)
            .iter()
            .any(|note| note.kind == NoticeKind::Automation && note.text == "Ran the check")
    );
    assert_eq!(auto.turn(), &TurnState::Running);

    let (diagnostic, _) = run(vec![ev(
        1,
        "message.start",
        json!({
            "display_text": "Ran the check",
            "notification_category": "diagnostic"
        }),
    )]);
    assert!(
        notices(&diagnostic)
            .iter()
            .any(|note| note.kind == NoticeKind::Diagnostic && note.text == "Ran the check")
    );

    let (blank, _) = run(vec![ev(1, "message.start", json!({"display_text": "  "}))]);
    assert!(notices(&blank).is_empty());
}

#[test]
fn transformed_complete_replaces_open_segment_or_adds_cell() {
    let (open, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "draft"})),
        ev(
            3,
            "message.complete",
            json!({
                "status": "complete",
                "text": "final",
                "response_transformed": true
            }),
        ),
    ]);
    let cells = assistants(&open);
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].text, "final");
    assert!(cells[0].sealed);
    assert!(cells[0].transformed);

    let (sealed, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "draft"})),
        ev(3, "message.delta", json!({"text": null})),
        ev(
            4,
            "message.complete",
            json!({
                "status": "complete",
                "text": "final",
                "response_transformed": true
            }),
        ),
    ]);
    let cells = assistants(&sealed);
    assert_eq!(cells.len(), 2);
    assert_eq!(cells[0].text, "draft");
    assert!(!cells[0].transformed);
    assert_eq!(cells[1].text, "final");
    assert!(cells[1].transformed);
    assert!(cells[1].sealed);
}

#[test]
fn unknown_status_string_ends_the_turn_in_the_word_of_hermes() {
    let unknown = json!({
        "type": "message.complete",
        "session_id": SESSION,
        "payload": {"status": "nope"}
    });
    assert!(EventFrame::from_params(&unknown).is_ok());
    let missing = json!({
        "type": "message.complete",
        "session_id": SESSION,
        "payload": {}
    });
    assert!(EventFrame::from_params(&missing).is_ok());
    let null_status = json!({
        "type": "message.complete",
        "session_id": SESSION,
        "payload": {"status": null, "text": null}
    });
    assert!(EventFrame::from_params(&null_status).is_ok());

    let string_text = json!({
        "type": "message.complete",
        "session_id": SESSION,
        "payload": {"status": "complete", "text": "Hello"}
    });
    assert!(
        EventFrame::from_params(&string_text).is_ok(),
        "a scalar string message.complete text decodes"
    );

    let (state, _) = run(vec![
        start(),
        ev(
            2,
            "message.complete",
            json!({"status": "nope", "text": "Halfway"}),
        ),
    ]);
    // Neither done nor failed is known, and what the agent wrote is kept.
    assert_eq!(state.turn(), &TurnState::Finished(TurnOutcome::Unknown));
    let notes = notices(&state);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].kind, NoticeKind::Diagnostic);
    assert_eq!(notes[0].text, "Hermes ended the turn: nope.");
    assert_eq!(assistant_text(&state), ["Halfway"]);

    let (no_status, _) = run(vec![
        start(),
        ev(2, "message.complete", json!({"text": "Hello"})),
    ]);
    assert_eq!(
        no_status.turn(),
        &TurnState::Finished(TurnOutcome::Completed)
    );
    assert_eq!(assistant_text(&no_status), vec!["Hello".to_string()]);

    let (null, _) = run(vec![
        start(),
        ev(
            2,
            "message.complete",
            json!({"status": null, "text": "Hello"}),
        ),
    ]);
    assert_eq!(null.turn(), &TurnState::Finished(TurnOutcome::Completed));
}

#[test]
fn tool_ids_are_looked_up_within_the_current_turn() {
    let (state, _) = run(vec![
        start(),
        ev(
            2,
            "tool.start",
            json!({"tool_id": "call-1", "name": "terminal"}),
        ),
        ev(
            3,
            "tool.complete",
            json!({"tool_id": "call-1", "name": "terminal"}),
        ),
        ev(
            4,
            "message.complete",
            json!({"status": "complete", "text": "done"}),
        ),
        ev(5, "message.start", json!({})),
        ev(
            6,
            "tool.start",
            json!({"tool_id": "call-1", "name": "terminal"}),
        ),
    ]);
    let found = tools(&state);
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|tool| tool.tool_id == "call-1"));
    assert_eq!(found[0].status, ToolStatus::Succeeded);
    assert_eq!(found[1].status, ToolStatus::Running);
}

#[test]
fn refusal_order_is_prompt_then_kind_then_state_then_choice() {
    let (missing, effects) = run(vec![Event::AnswerApproval {
        key: key("nope", 1),
        choice: "not-offered".to_string(),
    }]);
    assert!(missing.cells().is_empty());
    assert_eq!(
        effects,
        vec![Effect::RefuseAnswer {
            key: key("nope", 1),
            reason: AnswerRefusal::NoSuchPrompt
        }]
    );

    let (kind, effects) = run(vec![
        ev(1, "approval.request", approval_request("p1", 1, &["once"])),
        Event::AnswerClarify {
            key: key("p1", 1),
            answer: "text".to_string(),
        },
    ]);
    assert!(matches!(
        effects[0],
        Effect::RefuseAnswer {
            reason: AnswerRefusal::WrongKind,
            ..
        }
    ));
    assert!(matches!(prompts(&kind)[0].state, PromptState::Open));

    let (state, effects) = run(vec![
        ev(
            1,
            "approval.request",
            approval_request("p1", 1, &["once", "deny"]),
        ),
        Event::AnswerApproval {
            key: key("p1", 1),
            choice: "once".to_string(),
        },
        Event::AnswerApproval {
            key: key("p1", 1),
            choice: "not-offered".to_string(),
        },
    ]);
    assert!(matches!(
        effects[1],
        Effect::RefuseAnswer {
            reason: AnswerRefusal::AlreadyAnswered,
            ..
        }
    ));
    assert!(matches!(
        prompts(&state)[0].state,
        PromptState::Answering(_)
    ));

    let (_open, effects) = run(vec![
        ev(1, "approval.request", approval_request("p1", 1, &["once"])),
        Event::AnswerApproval {
            key: key("p1", 1),
            choice: "not-offered".to_string(),
        },
    ]);
    assert!(matches!(
        effects[0],
        Effect::RefuseAnswer {
            reason: AnswerRefusal::ChoiceNotOffered,
            ..
        }
    ));
}

#[test]
fn refused_interrupt_leaves_one_reply_cell() {
    let (state, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Hello"})),
        Event::Interrupt,
        Event::InterruptFailed,
        ev(3, "message.delta", json!({"text": " world"})),
        ev(
            4,
            "message.complete",
            json!({"status": "complete", "text": "Hello world"}),
        ),
    ]);
    assert_eq!(assistant_text(&state), vec!["Hello world".to_string()]);
    assert!(
        notices(&state)
            .iter()
            .all(|note| note.kind != NoticeKind::Interrupted)
    );
    assert_eq!(state.turn(), &TurnState::Finished(TurnOutcome::Completed));
}

#[test]
fn answer_already_resolved_settles_elsewhere() {
    let (resolved, _) = run(vec![
        start(),
        ev(2, "approval.request", approval_request("p1", 1, &["once"])),
        Event::AnswerApproval {
            key: key("p1", 1),
            choice: "once".to_string(),
        },
        ev(
            3,
            "approval.settled",
            json!({"prompt_id": "p1", "execution_generation": 1}),
        ),
        Event::AnswerAlreadyResolved { key: key("p1", 1) },
    ]);
    let prompt = prompts(&resolved)[0];
    assert!(matches!(
        prompt.state,
        PromptState::Settled(Settlement::Elsewhere)
    ));
    assert!(prompt.sealed);

    let (sealed, _) = run(vec![
        start(),
        ev(2, "approval.request", approval_request("p1", 1, &["once"])),
        Event::AnswerApproval {
            key: key("p1", 1),
            choice: "once".to_string(),
        },
        ev(
            3,
            "approval.settled",
            json!({"prompt_id": "p1", "execution_generation": 1}),
        ),
        ev(
            4,
            "message.complete",
            json!({"status": "complete", "text": "done"}),
        ),
        Event::AnswerAlreadyResolved { key: key("p1", 1) },
    ]);
    let prompt = prompts(&sealed)[0];
    assert!(
        matches!(prompt.state, PromptState::Settled(Settlement::Answered(ref value)) if value == "once")
    );
    assert!(prompt.sealed);

    let (again, _) = run(vec![
        start(),
        ev(2, "approval.request", approval_request("p1", 1, &["once"])),
        Event::AnswerApproval {
            key: key("p1", 1),
            choice: "once".to_string(),
        },
        ev(
            3,
            "approval.settled",
            json!({"prompt_id": "p1", "execution_generation": 1}),
        ),
        ev(
            4,
            "approval.settled",
            json!({"prompt_id": "p1", "execution_generation": 1}),
        ),
    ]);
    let prompt = prompts(&again)[0];
    assert!(
        matches!(prompt.state, PromptState::Settled(Settlement::Answered(ref value)) if value == "once")
    );
    assert!(!prompt.sealed);
}

/// A question answered and accepted while the turn runs, with `.settled` and the accepted
/// reply in the given order, then the reply that follows.
fn accepted_mid_turn(accepted_first: bool) -> SessionState {
    let settled = ev(
        5,
        "clarify.settled",
        json!({"prompt_id": "q1", "execution_generation": 1}),
    );
    let accepted = Event::AnswerAccepted { key: key("q1", 1) };
    let (first, second) = if accepted_first {
        (accepted, settled)
    } else {
        (settled, accepted)
    };
    let (state, _) = run(vec![
        start(),
        ev(2, "message.delta", json!({"text": "Here is the plan."})),
        ev(
            3,
            "tool.start",
            json!({"tool_id": "call-q1", "name": "clarify"}),
        ),
        ev(4, "clarify.request", clarify_request("q1", 1, "Start?")),
        Event::AnswerClarify {
            key: key("q1", 1),
            answer: "skip".to_string(),
        },
        first,
        second,
        ev(
            6,
            "tool.complete",
            json!({"tool_id": "call-q1", "name": "clarify"}),
        ),
        ev(7, "message.delta", json!({"text": "After the answer."})),
    ]);
    state
}

#[test]
fn an_accepted_answer_seals_the_prompt_while_the_turn_runs() {
    for accepted_first in [false, true] {
        let state = accepted_mid_turn(accepted_first);
        assert_eq!(state.turn(), &TurnState::Running);
        let prompt = prompts(&state)[0];
        assert!(
            matches!(prompt.state, PromptState::Settled(Settlement::Answered(ref value)) if value == "skip"),
            "accepted first: {accepted_first}: {:?}",
            prompt.state
        );
        assert!(prompt.sealed, "accepted first: {accepted_first}");
        // Everything before the reply that is still streaming is final, so it can reach
        // scrollback while the turn runs.
        let after = state
            .cells()
            .iter()
            .position(
                |cell| matches!(cell, Cell::Assistant(reply) if reply.text == "After the answer."),
            )
            .expect("the reply after the answer");
        assert_eq!(
            state.final_prefix_len(),
            after,
            "accepted first: {accepted_first}"
        );
        assert_eq!(state.open_prompts().count(), 0);
    }

    // Once accepted, a late `already_resolved` no longer rewrites the answer.
    let mut state = accepted_mid_turn(false);
    let _ = update(
        &mut state,
        Event::AnswerAlreadyResolved { key: key("q1", 1) },
    );
    assert!(matches!(
        prompts(&state)[0].state,
        PromptState::Settled(Settlement::Answered(_))
    ));
}

#[test]
fn an_answer_not_yet_accepted_can_still_be_corrected_late() {
    // `already_resolved` before `.settled`: settled elsewhere, and the late `.settled`
    // changes nothing.
    let (state, _) = run(vec![
        start(),
        ev(2, "clarify.request", clarify_request("q1", 1, "Start?")),
        Event::AnswerClarify {
            key: key("q1", 1),
            answer: "skip".to_string(),
        },
        Event::AnswerAlreadyResolved { key: key("q1", 1) },
        ev(
            3,
            "clarify.settled",
            json!({"prompt_id": "q1", "execution_generation": 1}),
        ),
    ]);
    let prompt = prompts(&state)[0];
    assert!(matches!(
        prompt.state,
        PromptState::Settled(Settlement::Elsewhere)
    ));
    assert!(prompt.sealed);
    assert_eq!(state.open_prompts().count(), 0);

    // `.settled` with no reply to the answer yet keeps the prompt open to a correction.
    let (mut state, _) = run(vec![
        start(),
        ev(2, "clarify.request", clarify_request("q1", 1, "Start?")),
        Event::AnswerClarify {
            key: key("q1", 1),
            answer: "skip".to_string(),
        },
        ev(
            3,
            "clarify.settled",
            json!({"prompt_id": "q1", "execution_generation": 1}),
        ),
    ]);
    assert!(!prompts(&state)[0].sealed);
    let _ = update(
        &mut state,
        Event::AnswerAlreadyResolved { key: key("q1", 1) },
    );
    let prompt = prompts(&state)[0];
    assert!(matches!(
        prompt.state,
        PromptState::Settled(Settlement::Elsewhere)
    ));
    assert!(prompt.sealed);

    // An accepted reply for a prompt never answered from here changes nothing.
    let (state, _) = run(vec![
        start(),
        ev(2, "clarify.request", clarify_request("q1", 1, "Start?")),
        Event::AnswerAccepted { key: key("q1", 1) },
    ]);
    let prompt = prompts(&state)[0];
    assert_eq!(prompt.state, PromptState::Open);
    assert!(!prompt.sealed);
}

#[test]
fn status_log_keeps_last_fifty_and_drops_latest_repeat() {
    let mut batch = Vec::new();
    for index in 0..51 {
        batch.push(ev(
            (index + 1) as u64,
            "status.update",
            json!({"kind": "goal", "text": format!("n{index}")}),
        ));
    }
    batch.push(ev(
        52,
        "status.update",
        json!({"kind": "goal", "text": "n50"}),
    ));
    let (state, _) = run(batch);
    assert_eq!(state.status_log().len(), 50);
    assert_eq!(state.status_log()[0].text, "n1");
    assert_eq!(state.status_log().last().unwrap().text, "n50");
    assert!(state.status_log().iter().all(|note| note.text != "n0"));
    assert_eq!(state.status().unwrap().text, "n50");
}

#[test]
fn usage_top_level_counter_fills_only_an_empty_field() {
    let (filled, _) = run(vec![ev(
        1,
        "session.usage",
        json!({
            "usage": {"model": "minimax-m3.1-flash", "input": 2},
            "cache_read_tokens": 7,
            "input_tokens": 99
        }),
    )]);
    assert_eq!(filled.usage().cache_read, Some(7));
    assert_eq!(filled.usage().input, Some(2));

    let (kept, _) = run(vec![
        ev(
            1,
            "session.usage",
            json!({
                "usage": {"model": "m"},
                "cache_read_tokens": 0
            }),
        ),
        ev(
            2,
            "session.usage",
            json!({
                "usage": {"input": 2},
                "cache_read_tokens": 1
            }),
        ),
        ev(3, "session.usage", json!({"usage": {"cache_read": 4}})),
    ]);
    assert_eq!(kept.usage().cache_read, Some(4));
}

#[test]
fn agent_print_keeps_its_text() {
    let (state, effects) = run(vec![ev(1, "agent.print", json!({"text": "compacting"}))]);
    let n = notices(&state);
    assert_eq!(n.len(), 1);
    assert_eq!(n[0].kind, NoticeKind::System);
    assert_eq!(n[0].text, "compacting");
    assert_eq!(n[0].detail, None);
    assert_eq!(state.status(), None);
    assert!(state.status_log().is_empty());
    assert!(effects.is_empty());

    let (trimmed, _) = run(vec![ev(
        1,
        "agent.print",
        json!({"text": "  compacting  "}),
    )]);
    let n_trimmed = notices(&trimmed);
    assert_eq!(n_trimmed.len(), 1);
    assert_eq!(n_trimmed[0].kind, NoticeKind::System);
    assert_eq!(n_trimmed[0].text, "compacting");

    let (ordered, _) = run(vec![
        ev(1, "agent.print", json!({"text": "compacting"})),
        ev(2, "agent.print", json!({"text": "budget"})),
    ]);
    let ordered_texts: Vec<&str> = notices(&ordered).iter().map(|c| c.text.as_str()).collect();
    assert_eq!(ordered_texts, vec!["compacting", "budget"]);
    assert!(
        notices(&ordered)
            .iter()
            .all(|c| c.kind == NoticeKind::System)
    );

    let (repeated, _) = run(vec![
        ev(1, "agent.print", json!({"text": "compacting"})),
        ev(2, "agent.print", json!({"text": "compacting"})),
    ]);
    let repeated_texts: Vec<&str> = notices(&repeated).iter().map(|c| c.text.as_str()).collect();
    assert_eq!(repeated_texts, vec!["compacting", "compacting"]);
    assert!(
        notices(&repeated)
            .iter()
            .all(|c| c.kind == NoticeKind::System)
    );

    let (empty, _) = run(vec![
        ev(1, "agent.print", json!({"text": ""})),
        ev(2, "agent.print", json!({"text": "   "})),
        ev(3, "agent.print", json!({"text": null})),
        ev(4, "agent.print", json!({})),
    ]);
    assert!(empty.cells().is_empty());
    assert!(empty.unknown_event_types().is_empty());

    let (isolated, _) = run(vec![
        ev(1, "agent.print", json!({"text": "compacting"})),
        ev_session("other-session", 2, "agent.print", json!({"text": "other"})),
    ]);
    let isolated_texts: Vec<&str> = notices(&isolated).iter().map(|c| c.text.as_str()).collect();
    assert_eq!(isolated_texts, vec!["compacting"]);
    assert!(!isolated_texts.contains(&"other"));
}

#[test]
fn recorded_agent_print_is_visible() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/frames/queue-move-send-now.jsonl");
    let log = frames::read_path(&path).expect("queue-move-send-now fixture must parse");
    let session_id = log
        .events
        .iter()
        .find_map(|event| match event {
            Event::Session { session_id, .. } if !session_id.as_str().is_empty() => {
                Some(session_id.as_str().to_owned())
            }
            _ => None,
        })
        .expect("fixture must contain a non-empty Event::Session id");
    assert_ne!(session_id, SESSION);

    let (state, _) = drive::reduce(&session_id, log.events);
    let system_matches: Vec<_> = notices(&state)
        .into_iter()
        .filter(|cell| {
            cell.kind == NoticeKind::System && cell.text == "\u{26a1} Interrupted during API call."
        })
        .collect();
    assert_eq!(
        system_matches.len(),
        1,
        "expected one system notice for interrupted print, got {:?}",
        notices(&state)
            .iter()
            .map(|c| (&c.kind, &c.text))
            .collect::<Vec<_>>()
    );
    let interrupt_lines = notices(&state)
        .into_iter()
        .filter(|cell| cell.text.contains("Interrupted"))
        .count();
    assert_eq!(interrupt_lines, 1, "one interruption shows one notice");
}

#[test]
fn gateway_interrupt_line_replaces_the_generic_interrupted_notice() {
    let (state, _) = run(vec![
        start(),
        Event::Interrupt,
        ev(
            2,
            "agent.print",
            json!({"text": "\u{26a1} Interrupted during API call."}),
        ),
        ev(
            3,
            "message.complete",
            json!({"status": "interrupted", "text": ""}),
        ),
    ]);
    assert_eq!(state.turn(), &TurnState::Finished(TurnOutcome::Interrupted));
    let lines: Vec<_> = notices(&state)
        .into_iter()
        .filter(|cell| cell.text.contains("nterrupt"))
        .map(|cell| (cell.kind, cell.text.clone()))
        .collect();
    assert_eq!(
        lines,
        vec![(
            NoticeKind::System,
            "\u{26a1} Interrupted during API call.".to_owned()
        )]
    );
}

#[test]
fn gateway_interrupt_line_without_local_interrupt_also_counts() {
    let (state, _) = run(vec![
        start(),
        ev(
            2,
            "agent.print",
            json!({"text": "\u{26a1} Interrupt: cancelling 2 pending concurrent tool(s)"}),
        ),
        ev(3, "message.complete", json!({"status": "interrupted"})),
    ]);
    assert!(
        notices(&state)
            .iter()
            .all(|note| note.kind != NoticeKind::Interrupted)
    );
}

#[test]
fn unrelated_lightning_print_keeps_the_generic_notice() {
    let (state, _) = run(vec![
        start(),
        ev(
            2,
            "agent.print",
            json!({"text": "\u{26a1} Delegating 2 tasks"}),
        ),
        ev(3, "message.complete", json!({"status": "interrupted"})),
    ]);
    let interrupted: Vec<_> = notices(&state)
        .into_iter()
        .filter(|note| note.kind == NoticeKind::Interrupted)
        .collect();
    assert_eq!(interrupted.len(), 1);
    assert_eq!(interrupted[0].text, INTERRUPTED);
}

#[test]
fn interrupt_line_latch_resets_for_the_next_turn() {
    let (state, _) = run(vec![
        start(),
        ev(
            2,
            "agent.print",
            json!({"text": "\u{26a1} Interrupted during API call."}),
        ),
        ev(3, "message.complete", json!({"status": "interrupted"})),
        ev(4, "message.start", json!({})),
        ev(5, "message.complete", json!({"status": "interrupted"})),
    ]);
    let interrupted = notices(&state)
        .into_iter()
        .filter(|note| note.kind == NoticeKind::Interrupted && note.text == INTERRUPTED)
        .count();
    assert_eq!(interrupted, 1, "the second turn still says Interrupted");
}

#[test]
fn review_summary_is_a_system_line() {
    let (state, effects) = run(vec![ev(
        1,
        "review.summary",
        json!({"text": "saved one skill"}),
    )]);
    let list = notices(&state);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].kind, NoticeKind::System);
    assert_eq!(list[0].text, "saved one skill");
    assert_eq!(list[0].detail, None);
    assert_eq!(state.status(), None);
    assert!(state.status_log().is_empty());
    assert!(effects.is_empty());

    let (trimmed, _) = run(vec![ev(
        1,
        "review.summary",
        json!({"text": "  saved one skill  "}),
    )]);
    let list = notices(&trimmed);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].kind, NoticeKind::System);
    assert_eq!(list[0].text, "saved one skill");

    let (two, _) = run(vec![
        ev(1, "review.summary", json!({"text": "saved one skill"})),
        ev(2, "review.summary", json!({"text": "saved a second skill"})),
    ]);
    let list = notices(&two);
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].kind, NoticeKind::System);
    assert_eq!(list[0].text, "saved one skill");
    assert_eq!(list[1].kind, NoticeKind::System);
    assert_eq!(list[1].text, "saved a second skill");

    let (repeated, _) = run(vec![
        ev(1, "review.summary", json!({"text": "saved one skill"})),
        ev(2, "review.summary", json!({"text": "saved one skill"})),
    ]);
    let list = notices(&repeated);
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].kind, NoticeKind::System);
    assert_eq!(list[0].text, "saved one skill");
    assert_eq!(list[1].kind, NoticeKind::System);
    assert_eq!(list[1].text, "saved one skill");

    let (empty, _) = run(vec![
        ev(1, "review.summary", json!({"text": ""})),
        ev(2, "review.summary", json!({"text": "   "})),
        ev(3, "review.summary", json!({"text": null})),
        ev(4, "review.summary", json!({})),
    ]);
    assert!(empty.cells().is_empty());
    assert!(empty.unknown_event_types().is_empty());
}

#[test]
fn connection_request_opens_one_card_keyed_by_op_id() {
    let target = |name: &str| {
        json!({
            "action": "connect",
            "kind": "connector",
            "name": name,
            "state": "pending",
        })
    };
    let req = |op_id: &str, seq: i64, deadline_at: f64, name: &str| {
        json!({
            "op_id": op_id,
            "seq": seq,
            "deadline_at": deadline_at,
            "timeout_seconds": 600,
            "targets": [target(name)],
        })
    };
    let upd = |op_id: &str, seq: i64, deadline_at: f64, settled: bool, name: &str| {
        json!({
            "op_id": op_id,
            "seq": seq,
            "deadline_at": deadline_at,
            "settled": settled,
            "targets": [target(name)],
            "owner": {"type": "session", "session_id": SESSION},
        })
    };

    let (state, _) = run(vec![ev(
        1,
        "connection.request",
        req("op-1", 1, 1_700_000_090.0, "github"),
    )]);
    let card: &talaria_core::session::ConnectionCard = state
        .connection_card()
        .expect("connection.request opens one card");
    assert_eq!(card.op_id, "op-1");
    assert_eq!(card.seq, 1);
    assert_eq!(card.deadline_at, 1_700_000_090.0);

    let (state, _) = run(vec![
        ev(
            1,
            "connection.request",
            req("op-1", 1, 1_700_000_090.0, "github"),
        ),
        ev(
            2,
            "connection.request",
            req("op-1", 1, 1_700_000_120.0, "ignored-same-seq"),
        ),
        ev(
            3,
            "connection.request",
            req("op-1", 0, 1_700_000_130.0, "ignored-lower-seq"),
        ),
    ]);
    let card = state.connection_card().expect("card stays");
    assert_eq!(card.op_id, "op-1");
    assert_eq!(card.seq, 1);
    assert_eq!(card.deadline_at, 1_700_000_090.0);
    assert_eq!(card.targets[0].name, "github");

    let (state, _) = run(vec![
        ev(
            1,
            "connection.request",
            req("op-1", 1, 1_700_000_090.0, "github"),
        ),
        ev(
            2,
            "connection.request",
            req("op-1", 2, 1_700_000_100.0, "other"),
        ),
        ev(
            3,
            "connection.request",
            req("op-2", 1, 1_700_000_200.0, "second"),
        ),
        ev(
            4,
            "connection.update",
            upd("op-1", 2, 1_700_000_300.0, false, "ignored-same-seq"),
        ),
    ]);
    let card = state.connection_card().expect("card updated to seq 2");
    assert_eq!(card.op_id, "op-1");
    assert_eq!(card.seq, 2);
    assert_eq!(card.deadline_at, 1_700_000_100.0);
    assert_eq!(card.targets[0].name, "other");

    let (cleared, _) = run(vec![
        ev(
            1,
            "connection.request",
            req("op-1", 1, 1_700_000_090.0, "github"),
        ),
        ev(
            2,
            "connection.request",
            req("op-1", 2, 1_700_000_100.0, "other"),
        ),
        ev(
            3,
            "connection.update",
            upd("op-1", 1, 1_700_000_100.0, true, "other"),
        ),
    ]);
    assert!(cleared.connection_card().is_none());

    let (reopened, _) = run(vec![
        ev(
            1,
            "connection.request",
            req("op-1", 1, 1_700_000_090.0, "github"),
        ),
        ev(
            2,
            "connection.update",
            upd("op-1", 1, 1_700_000_090.0, true, "github"),
        ),
        ev(
            3,
            "connection.update",
            upd("op-3", 4, 1_700_000_400.0, false, "slack"),
        ),
    ]);
    let card = reopened
        .connection_card()
        .expect("unsettled update opens op-3");
    assert_eq!(card.op_id, "op-3");
    assert_eq!(card.seq, 4);
}

// The working row: what the running turn is doing, the turn's tokens, and the status lines
// Hermes sends while it retries or falls back.

fn tool_start(seq: u64, id: &str, name: &str) -> Event {
    ev(
        seq,
        "tool.start",
        json!({"tool_id": id, "name": name, "args": {"command": "cargo test"}}),
    )
}

fn tool_done(seq: u64, id: &str, name: &str) -> Event {
    ev(
        seq,
        "tool.complete",
        json!({"tool_id": id, "name": name, "result": "ok"}),
    )
}

fn status(seq: u64, kind: &str, text: &str) -> Event {
    ev(seq, "status.update", json!({"kind": kind, "text": text}))
}

#[test]
fn a_warn_status_line_becomes_one_muted_notice() {
    let (state, _) = run(vec![
        ev(1, "message.start", json!({})),
        status(2, "warn", "Provider rate limited the request; retrying."),
        status(
            3,
            "fallback",
            "Switched to the fallback model backup-model.",
        ),
        status(4, "lifecycle", "Retrying in 2s (attempt 1/3)"),
    ]);
    let committed: Vec<(NoticeKind, &str)> = notices(&state)
        .into_iter()
        .map(|notice| (notice.kind, notice.text.as_str()))
        .collect();
    assert_eq!(
        committed,
        [
            (
                NoticeKind::Warning,
                "Provider rate limited the request; retrying."
            ),
            (
                NoticeKind::System,
                "Switched to the fallback model backup-model."
            ),
        ],
        "a lifecycle line is never committed"
    );
}

#[test]
fn a_repeated_warn_line_is_committed_once() {
    let line = "Provider rate limited the request; retrying.";
    let (state, _) = run(vec![
        ev(1, "message.start", json!({})),
        status(2, "warn", line),
        status(3, "warn", line),
        // A lifecycle line is not drawn in the conversation, so the next warning still follows
        // the first one there.
        status(4, "lifecycle", "Retrying in 2s (attempt 1/3)"),
        status(5, "warn", line),
    ]);
    assert_eq!(notices(&state).len(), 1);

    // Once something else is drawn after it, the same line is news again.
    let (state, _) = run(vec![
        ev(1, "message.start", json!({})),
        status(2, "warn", line),
        tool_start(3, "t1", "terminal"),
        status(4, "warn", line),
    ]);
    assert_eq!(notices(&state).len(), 2);
}

#[test]
fn a_lifecycle_line_sets_the_step_and_clears_at_message_complete() {
    let (mut state, _) = run(vec![
        ev(1, "message.start", json!({})),
        status(
            2,
            "lifecycle",
            "\n  Retrying in 2s   (attempt 1/3)\nprovider said: overloaded",
        ),
    ]);
    assert_eq!(
        state.step(),
        Some(TurnStep::Status("Retrying in 2s (attempt 1/3)".to_owned())),
        "cut to its first line with the spaces collapsed"
    );
    update(&mut state, ev(3, "message.complete", json!({"text": ""})));
    assert_eq!(state.step(), None);

    // A fallback line names the step too, and an empty status line clears it.
    let (state, _) = run(vec![
        ev(1, "message.start", json!({})),
        status(
            2,
            "fallback",
            "Switched to the fallback model backup-model.",
        ),
    ]);
    assert_eq!(
        state.step(),
        Some(TurnStep::Status(
            "Switched to the fallback model backup-model.".to_owned()
        ))
    );
    let (state, _) = run(vec![
        ev(1, "message.start", json!({})),
        status(2, "lifecycle", "Compressing context"),
        status(3, "lifecycle", ""),
    ]);
    assert_eq!(state.step(), None);
}

#[test]
fn a_status_line_gives_way_to_the_next_step() {
    let (state, _) = run(vec![
        ev(1, "message.start", json!({})),
        status(2, "lifecycle", "Retrying in 2s (attempt 1/3)"),
        ev(3, "message.delta", json!({"text": "Here is"})),
    ]);
    assert_eq!(state.step(), Some(TurnStep::WritingReply));

    // Outside a turn a status line names no step.
    let (state, _) = run(vec![status(1, "lifecycle", "Retrying in 2s")]);
    assert_eq!(state.step(), None);
}

#[test]
fn a_completed_tool_followed_by_silence_waits_for_the_model() {
    let (mut state, _) = run(vec![
        ev(1, "message.start", json!({})),
        tool_start(2, "t1", "terminal"),
    ]);
    assert_eq!(
        state.step(),
        Some(TurnStep::RunningTool("Shell".to_owned()))
    );
    update(&mut state, tool_done(3, "t1", "terminal"));
    assert_eq!(state.step(), Some(TurnStep::WaitingForModel));
    update(
        &mut state,
        ev(4, "message.delta", json!({"text": "All tests pass."})),
    );
    assert_eq!(state.step(), Some(TurnStep::WritingReply));
    update(&mut state, ev(5, "message.delta", json!({"text": null})));
    assert_eq!(state.step(), None, "a sealed reply names no step");
}

#[test]
fn a_parallel_tool_still_running_names_the_step() {
    let (state, _) = run(vec![
        ev(1, "message.start", json!({})),
        tool_start(2, "t1", "terminal"),
        tool_start(3, "t2", "read_file"),
        tool_done(4, "t2", "read_file"),
    ]);
    assert_eq!(
        state.step(),
        Some(TurnStep::RunningTool("Shell".to_owned()))
    );
}

#[test]
fn hermes_activity_text_outranks_the_derived_step() {
    let (state, _) = run(vec![
        ev(1, "message.start", json!({})),
        tool_start(2, "t1", "terminal"),
        tool_done(3, "t1", "terminal"),
        ev(
            4,
            "thinking.delta",
            json!({"text": "waiting on the provider"}),
        ),
    ]);
    assert_eq!(
        state.step(),
        Some(TurnStep::Activity("waiting on the provider".to_owned()))
    );
    // A later status line replaces it: the newest word from Hermes wins.
    let (state, _) = run(vec![
        ev(1, "message.start", json!({})),
        ev(
            2,
            "thinking.delta",
            json!({"text": "waiting on the provider"}),
        ),
        status(3, "lifecycle", "Retrying in 2s"),
    ]);
    assert_eq!(
        state.step(),
        Some(TurnStep::Status("Retrying in 2s".to_owned()))
    );
}

#[test]
fn last_turn_tokens_is_stored_and_reset_at_message_start() {
    let (mut state, _) = run(vec![
        ev(1, "message.start", json!({})),
        ev(
            2,
            "session.usage",
            json!({"usage": {"model": "m", "output": 900}, "last_turn_tokens": 3_200}),
        ),
    ]);
    assert_eq!(state.usage().last_turn_tokens, Some(3_200));
    update(
        &mut state,
        ev(3, "session.usage", json!({"usage": {"output": 950}})),
    );
    assert_eq!(
        state.usage().last_turn_tokens,
        Some(3_200),
        "an absent figure keeps the last reading"
    );
    update(
        &mut state,
        ev(4, "session.usage", json!({"last_turn_tokens": 0})),
    );
    assert_eq!(
        state.usage().last_turn_tokens,
        Some(0),
        "zero is a reading; the row decides not to draw it"
    );
    update(&mut state, ev(5, "message.complete", json!({"text": ""})));
    update(&mut state, ev_gen(6, 2, "message.start", json!({})));
    assert_eq!(state.usage().last_turn_tokens, None);
}

#[test]
fn running_tools_wait_for_you_while_a_prompt_is_open() {
    let mut request = approval_request("p1", 1, &["once", "deny"]);
    request["tool_name"] = json!("terminal");
    let (state, _) = run(vec![
        ev(1, "message.start", json!({})),
        tool_start(2, "t1", "terminal"),
        tool_start(3, "t2", "read_file"),
        ev(4, "approval.request", request),
    ]);
    let ids: Vec<_> = tools(&state).iter().map(|tool| tool.id).collect();
    assert_eq!(
        state.tools_waiting_for_you(false),
        [ids[0]],
        "the named tool is the one waiting"
    );
    assert_eq!(
        state.tools_waiting_for_you(true),
        ids,
        "a sudo or secret prompt for the session holds every running tool"
    );

    // Without a tool name every running tool waits.
    let (mut state, _) = run(vec![
        ev(1, "message.start", json!({})),
        tool_start(2, "t1", "terminal"),
        tool_start(3, "t2", "read_file"),
        ev(
            4,
            "clarify.request",
            clarify_request("p2", 1, "Which branch?"),
        ),
    ]);
    let ids: Vec<_> = tools(&state).iter().map(|tool| tool.id).collect();
    assert_eq!(state.tools_waiting_for_you(false), ids);
    update(
        &mut state,
        ev(
            5,
            "clarify.settled",
            json!({"prompt_id": "p2", "execution_generation": 1}),
        ),
    );
    assert!(state.tools_waiting_for_you(false).is_empty());

    // With no prompt open nothing waits.
    let (state, _) = run(vec![
        ev(1, "message.start", json!({})),
        tool_start(2, "t1", "terminal"),
    ]);
    assert!(state.tools_waiting_for_you(false).is_empty());
}

#[test]
fn an_approval_naming_no_running_tool_holds_none_of_them() {
    let mut request = approval_request("p1", 1, &["once", "deny"]);
    request["tool_name"] = json!("write_file");
    let (state, _) = run(vec![
        ev(1, "message.start", json!({})),
        tool_start(2, "t1", "terminal"),
        tool_start(3, "t2", "read_file"),
        ev(4, "approval.request", request),
    ]);
    assert!(
        state.tools_waiting_for_you(false).is_empty(),
        "the approval is for a tool that is not running, so the running ones keep their timers"
    );
    let ids: Vec<_> = tools(&state).iter().map(|tool| tool.id).collect();
    assert_eq!(
        state.tools_waiting_for_you(true),
        ids,
        "a sudo or secret prompt for the session still holds every running tool"
    );

    // An approval that names no tool still holds every running tool.
    let (state, _) = run(vec![
        ev(1, "message.start", json!({})),
        tool_start(2, "t1", "terminal"),
        tool_start(3, "t2", "read_file"),
        ev(
            4,
            "approval.request",
            approval_request("p1", 1, &["once", "deny"]),
        ),
    ]);
    assert_eq!(state.tools_waiting_for_you(false), ids);
}

#[test]
fn every_applied_event_moves_the_event_count_and_a_dropped_one_does_not() {
    let (mut state, _) = run(vec![
        ev(1, "message.start", json!({})),
        ev(2, "message.delta", json!({"text": "Here"})),
    ]);
    let before = state.events_applied();
    update(
        &mut state,
        events::ev_noseq("message.delta", json!({"text": " is"})),
    );
    assert_eq!(assistant_text(&state), vec!["Here is".to_string()]);
    assert_eq!(state.cursor().last_seq, 2, "no seq leaves the cursor");
    assert_ne!(
        state.events_applied(),
        before,
        "an applied event without a seq still counts"
    );

    let after = state.events_applied();
    update(&mut state, ev(2, "message.delta", json!({"text": "NO"})));
    update(
        &mut state,
        ev_session("other-session", 3, "message.delta", json!({"text": "NO"})),
    );
    assert_eq!(
        state.events_applied(),
        after,
        "a repeat and another session's event are dropped and do not count"
    );
    update(&mut state, ev(3, "message.delta", json!({"text": "."})));
    assert_ne!(state.events_applied(), after);
}

#[test]
fn a_fallback_line_repeating_the_warning_before_it_is_committed_once() {
    let line = "Provider unavailable; switching to backup-model.";
    for (first, second) in [("warn", "fallback"), ("fallback", "warn")] {
        let (state, _) = run(vec![
            ev(1, "message.start", json!({})),
            status(2, first, line),
            status(3, second, line),
        ]);
        assert_eq!(
            notices(&state).len(),
            1,
            "{first} then {second} with the same text draws one line"
        );
        assert_eq!(
            state.step(),
            Some(TurnStep::Status(line.to_owned())),
            "the fallback line still names the step"
        );
    }
}

fn read_event(seq: u64, kind: &str, id: &str, path: &str) -> Event {
    ev(
        seq,
        kind,
        json!({"tool_id": id, "name": "read_file", "args": {"path": path},
            "result": "{\"content\": \"1|alpha\", \"total_lines\": 1}"}),
    )
}

/// A turn that read `a.rs` and `b.rs` and has not done anything else yet.
fn two_reads() -> SessionState {
    let (state, _) = run(vec![
        start(),
        read_event(2, "tool.start", "a", "a.rs"),
        read_event(3, "tool.complete", "a", "a.rs"),
        read_event(4, "tool.start", "b", "b.rs"),
        read_event(5, "tool.complete", "b", "b.rs"),
    ]);
    state
}

#[test]
fn consecutive_reads_wait_out_of_scrollback_and_commit_together_when_the_reply_starts() {
    use talaria_core::session::tool_view::read_runs;
    let mut state = two_reads();
    assert_eq!(state.final_prefix_len(), 0);
    assert_eq!(state.open_read_run(), Some(0..2));
    update(&mut state, ev(6, "message.delta", json!({"text": "done"})));
    assert_eq!(state.final_prefix_len(), 2);
    assert_eq!(state.open_read_run(), None);
    assert_eq!(
        read_runs(&state.cells()[..2]),
        vec![Range { start: 0, end: 2 }]
    );
}

#[test]
fn every_event_that_ends_a_read_only_run_commits_the_whole_run_at_once() {
    let sealers: Vec<(&str, Event)> = vec![
        (
            "a failed read",
            ev(
                6,
                "tool.complete",
                json!({"tool_id": "c", "name": "read_file", "is_error": true}),
            ),
        ),
        (
            "a labelled read",
            ev(
                6,
                "tool.complete",
                json!({"tool_id": "c", "name": "read_file", "labels": [drive_label()]}),
            ),
        ),
        (
            "a shell call",
            ev(6, "tool.start", json!({"tool_id": "c", "name": "terminal"})),
        ),
        (
            "an approval card",
            ev(6, "approval.request", approval_request("p1", 1, &["once"])),
        ),
        (
            "reply text",
            ev(6, "message.delta", json!({"text": "done"})),
        ),
        (
            "reasoning",
            ev(6, "reasoning.delta", json!({"text": "thinking"})),
        ),
        (
            "turn completion",
            ev(6, "message.complete", json!({"status": "complete"})),
        ),
        (
            "a replay gap",
            ev(6, "session.replay_gap", json!({"from_seq": 1})),
        ),
        ("a reconnect", Event::ConnectionOpened { generation: 2 }),
        ("an interrupt", Event::Interrupt),
    ];
    for (name, sealer) in sealers {
        let mut state = two_reads();
        update(&mut state, sealer);
        assert!(state.final_prefix_len() >= 2, "{name}");
        assert_eq!(state.open_read_run(), None, "{name}");
        // A sealed run never waits again.
        let _ = update(&mut state, read_event(20, "tool.start", "d", "d.rs"));
        let _ = update(&mut state, read_event(21, "tool.complete", "d", "d.rs"));
        assert!(state.final_prefix_len() >= 2, "{name}");
    }
}

#[test]
fn a_running_read_keeps_its_run_open_and_a_read_after_a_seal_starts_a_new_one() {
    let (mut state, _) = run(vec![
        start(),
        read_event(2, "tool.start", "a", "a.rs"),
        read_event(3, "tool.start", "b", "b.rs"),
        read_event(4, "tool.complete", "a", "a.rs"),
    ]);
    assert_eq!(state.final_prefix_len(), 0);
    assert_eq!(state.open_read_run(), Some(0..2));
    update(&mut state, read_event(5, "tool.complete", "b", "b.rs"));
    assert_eq!(state.open_read_run(), Some(0..2));
    update(&mut state, Event::ConnectionOpened { generation: 2 });
    assert_eq!(state.final_prefix_len(), 2);
    update(&mut state, read_event(6, "tool.start", "c", "c.rs"));
    update(&mut state, read_event(7, "tool.complete", "c", "c.rs"));
    assert_eq!(state.open_read_run(), Some(2..3));
    assert_eq!(state.final_prefix_len(), 2);
}

#[test]
fn fifty_reads_wait_as_one_open_run_and_keep_every_call() {
    let mut events = vec![start()];
    for n in 0..50u64 {
        let id = format!("r{n}");
        let path = format!("src/file_{n}.rs");
        events.push(read_event(2 + n * 2, "tool.start", &id, &path));
        events.push(read_event(3 + n * 2, "tool.complete", &id, &path));
    }
    let (mut state, _) = run(events);
    assert_eq!(state.open_read_run(), Some(0..50));
    assert_eq!(state.final_prefix_len(), 0);
    update(
        &mut state,
        ev(200, "message.delta", json!({"text": "done"})),
    );
    assert_eq!(state.final_prefix_len(), 50);
    assert_eq!(tools(&state).len(), 50);
}

#[test]
fn a_folded_run_keeps_each_call_whole_for_the_transcript() {
    let mut state = two_reads();
    update(&mut state, ev(6, "message.delta", json!({"text": "done"})));
    let calls = tools(&state);
    assert_eq!(calls.len(), 2);
    for (call, path) in calls.iter().zip(["a.rs", "b.rs"]) {
        assert_eq!(call.status, ToolStatus::Succeeded);
        assert_eq!(call.args.as_ref().unwrap()["path"], path);
        assert!(call.result.as_deref().unwrap().contains("alpha"));
    }
}

#[test]
fn a_resumed_session_keeps_one_cell_per_call_and_folds_none_without_an_outcome() {
    use talaria_core::session::tool_view::read_runs;
    let mut snapshot = crate::snapshot_json::base(SESSION);
    snapshot["messages"] = json!([
        {"role": "user", "content": "look around"},
        {"role": "tool", "tool_call_id": "a", "name": "read_file", "args": {"path": "a.rs"},
            "content": "{\"content\": \"1|alpha\"}"},
        {"role": "tool", "tool_call_id": "b", "name": "read_file", "args": {"path": "b.rs"},
            "content": "{\"error\": \"no such file\"}"},
        {"role": "assistant", "content": "done"}
    ]);
    snapshot["message_count"] = json!(4);
    let state = SessionState::from_snapshot(crate::snapshot_json::snapshot(snapshot));
    assert_eq!(tools(&state).len(), 2);
    assert!(
        tools(&state)
            .iter()
            .all(|call| call.status == ToolStatus::Unknown)
    );
    // The stored rows carry no outcome, so a failed read could hide inside a fold.
    assert!(read_runs(state.cells()).is_empty());
    assert_eq!(state.open_read_run(), None);
    assert_eq!(state.final_prefix_len(), state.cells().len());
}

#[test]
fn a_replayed_recording_folds_like_the_live_stream_and_commits_its_run_at_once() {
    use talaria_core::session::tool_view::read_runs;
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/frames/tool-diff.jsonl");
    let log = frames::read_path(&path).expect("tool-diff fixture must parse");
    let fresh = || match log.initial_snapshot.clone() {
        Some(snapshot) => SessionState::from_snapshot(snapshot),
        None => {
            let session = log
                .events
                .iter()
                .find_map(|event| match event {
                    Event::Session { session_id, .. } if !session_id.as_str().is_empty() => {
                        Some(session_id.clone())
                    }
                    _ => None,
                })
                .expect("the fixture names its session");
            SessionState::empty(session)
        }
    };
    let mut live = fresh();
    let mut entered = Vec::new();
    for event in log.events.clone() {
        let before = live.final_prefix_len();
        update(&mut live, event);
        entered.push(before..live.final_prefix_len());
    }
    let runs = read_runs(live.cells());
    assert_eq!(runs.len(), 1, "{:?}", live.cells());
    let run = runs[0].clone();
    let names: Vec<&str> = live.cells()[run.clone()]
        .iter()
        .map(|cell| match cell {
            Cell::Tool(tool) => tool.name.as_str(),
            _ => "",
        })
        .collect();
    assert_eq!(names, ["search_files", "read_file"]);
    // The run entered scrollback in one update, never split across two.
    assert!(
        entered
            .iter()
            .any(|range| range.start <= run.start && run.end <= range.end),
        "{entered:?}"
    );
    // Hermes replays events after a resync; a replayed copy of each sequenced event changes
    // nothing.
    let mut replayed = fresh();
    for event in log.events.clone() {
        let sequenced = matches!(&event, Event::Session { frame, .. } if frame.seq.is_some());
        update(&mut replayed, event.clone());
        if sequenced {
            update(&mut replayed, event);
        }
    }
    assert_eq!(replayed.cells(), live.cells());
    assert_eq!(read_runs(replayed.cells()), runs);
}

#[test]
fn reasoning_already_in_scrollback_keeps_its_form_when_the_turn_ends_without_a_reply() {
    // The approval seals the reasoning, so it is final and committed before the turn ends.
    let (mut state, _) = run(vec![
        start(),
        ev(2, "reasoning.delta", json!({"text": "hmm"})),
        ev(
            3,
            "approval.request",
            json!({"prompt_id": "p1", "execution_generation": 1, "choices": ["once"]}),
        ),
    ]);
    let committed = state.cells()[..state.final_prefix_len()].to_vec();
    assert!(matches!(committed.as_slice(), [Cell::Reasoning(_), ..]));
    update(
        &mut state,
        ev(4, "message.complete", json!({"status": "complete"})),
    );
    assert_eq!(&state.cells()[..committed.len()], committed.as_slice());
    assert_eq!(unanswered(&state), vec![false]);
}

/// A complete Hermes tool label, as a call bridged to a connector carries it.
fn drive_label() -> Value {
    json!({
        "action": "search",
        "app": "Drive",
        "emoji": "\u{1f4c1}",
        "kind": "connector",
        "name": "drive_search",
        "preview": "",
        "text": "Drive search",
    })
}

/// Each range of cells an update moved into the final prefix, in order: what the application
/// commits to scrollback, one range per update.
fn commit_ranges(events: Vec<Event>) -> (SessionState, Vec<Range<usize>>) {
    let mut state = SessionState::empty(talaria_core::session::SessionId::new(SESSION));
    let mut ranges = Vec::new();
    for event in events {
        let before = state.final_prefix_len();
        let _ = update(&mut state, event);
        let after = state.final_prefix_len();
        if after > before {
            ranges.push(before..after);
        }
    }
    (state, ranges)
}

/// A call's start or completion, with a file to read and a result for a completed read.
fn batch_call(seq: u64, kind: &str, id: &str, name: &str, extra: Value) -> Event {
    let mut payload = json!({"tool_id": id, "name": name, "args": {"path": format!("{id}.rs")}});
    if kind == "tool.complete" {
        payload["result"] = json!("{\"content\": \"1|alpha\", \"total_lines\": 1}");
    }
    if let (Some(payload), Value::Object(extra)) = (payload.as_object_mut(), extra) {
        payload.extend(extra);
    }
    ev(seq, kind, payload)
}

/// Two reads and an image call start together, then finish in `order`, each with `extra` on
/// its completion.
fn parallel_batch(order: [&str; 3], extra: impl Fn(&str) -> Value) -> Vec<Event> {
    let name = |id: &str| {
        if id == "v" {
            "vision_analyze"
        } else {
            "read_file"
        }
    };
    let mut events = vec![
        start(),
        batch_call(2, "tool.start", "a", "read_file", json!({})),
        batch_call(3, "tool.start", "b", "read_file", json!({})),
        batch_call(4, "tool.start", "v", "vision_analyze", json!({})),
    ];
    for (n, id) in order.iter().enumerate() {
        events.push(batch_call(
            5 + n as u64,
            "tool.complete",
            id,
            name(id),
            extra(id),
        ));
    }
    events.push(ev(8, "message.delta", json!({"text": "done"})));
    events.push(ev(9, "message.complete", json!({"status": "complete"})));
    events
}

#[test]
fn two_reads_started_with_an_image_call_reach_scrollback_in_one_commit() {
    use talaria_core::session::tool_view::read_runs;
    for order in [
        ["a", "b", "v"],
        ["b", "a", "v"],
        ["v", "a", "b"],
        ["a", "v", "b"],
    ] {
        let (state, ranges) = commit_ranges(parallel_batch(order, |_| json!({})));
        let pair = ranges
            .iter()
            .find(|range| range.contains(&0))
            .unwrap_or_else(|| panic!("{order:?}: the first read never commits: {ranges:?}"));
        assert!(
            pair.contains(&1),
            "{order:?}: the reads commit apart: {ranges:?}"
        );
        assert_eq!(
            read_runs(&state.cells()[pair.clone()]),
            vec![Range { start: 0, end: 2 }],
            "{order:?}"
        );
        assert!(
            ranges.windows(2).all(|pair| pair[0].end == pair[1].start),
            "{order:?}: {ranges:?}"
        );
        assert_eq!(
            ranges.last().map(|range| range.end),
            Some(state.cells().len())
        );
    }
}

#[test]
fn a_failed_or_labelled_read_in_a_parallel_batch_keeps_its_own_receipt() {
    use talaria_core::session::tool_view::read_runs;
    let outcomes: [(&str, Value); 2] = [
        ("failed", json!({"is_error": true})),
        ("labelled", json!({"labels": [drive_label()]})),
    ];
    for (what, outcome) in outcomes {
        let (state, ranges) = commit_ranges(parallel_batch(["a", "b", "v"], |id| {
            if id == "b" {
                outcome.clone()
            } else {
                json!({})
            }
        }));
        assert_eq!(
            ranges.last().map(|range| range.end),
            Some(state.cells().len()),
            "{what}"
        );
        for range in &ranges {
            assert!(
                read_runs(&state.cells()[range.clone()]).is_empty(),
                "{what}: {ranges:?}"
            );
        }
    }
}

#[test]
fn reasoning_sealed_behind_an_unfinished_read_keeps_its_form_when_the_turn_ends() {
    // The approval seals the reasoning, so it is final, while the read still running keeps it
    // out of the final prefix.
    let (mut state, _) = run(vec![
        start(),
        read_event(2, "tool.start", "a", "a.rs"),
        ev(3, "reasoning.delta", json!({"text": "hmm"})),
        ev(
            4,
            "approval.request",
            json!({"prompt_id": "p1", "execution_generation": 1, "choices": ["once"]}),
        ),
    ]);
    let sealed: Vec<Cell> = state
        .cells()
        .iter()
        .filter(|cell| matches!(cell, Cell::Reasoning(_)))
        .cloned()
        .collect();
    assert_eq!(sealed.len(), 1);
    assert!(sealed.iter().all(Cell::is_final));
    assert_eq!(state.final_prefix_len(), 0);
    update(
        &mut state,
        ev(5, "message.complete", json!({"status": "complete"})),
    );
    let after: Vec<Cell> = state
        .cells()
        .iter()
        .filter(|cell| matches!(cell, Cell::Reasoning(_)))
        .cloned()
        .collect();
    assert_eq!(after, sealed);
}

fn schedule_card(jobs: Value, description: &str) -> Event {
    ev(
        1,
        "approval.request",
        json!({
            "prompt_id": "schedule-1",
            "execution_generation": 1,
            "command": "<cronjob_manage> (schedule \"one\")",
            "description": description,
            "choices": ["once", "deny"],
            "kind": "schedule",
            "jobs": jobs
        }),
    )
}

fn answer(state: &mut SessionState, value: &str) -> Vec<Effect> {
    let key = prompts(state)[0].key.clone();
    update(
        state,
        Event::AnswerApproval {
            key,
            choice: value.to_owned(),
        },
    )
}

fn keep(state: &mut SessionState, jobs: &[i64]) -> Vec<Effect> {
    let key = prompts(state)[0].key.clone();
    update(
        state,
        Event::KeepJobs {
            key,
            jobs: jobs.to_vec(),
        },
    )
}

fn three_jobs() -> Value {
    json!([
        {"index": 1, "name": "one", "summary": "\"one\" (0 9 * * *): Say hello."},
        {"index": 2, "name": "two", "summary": ""},
        {"index": 3, "name": "three"},
    ])
}

/// Hermes 1.1 asks about all jobs of a turn on one card and refuses an allow that names none.
#[test]
fn allowing_a_card_with_several_jobs_names_those_with_a_tick() {
    for (ticks, choice, include) in [
        (None, "once", Some(vec![1, 2, 3])),
        (Some(vec![1, 3]), "once", Some(vec![1, 3])),
        (Some(vec![1, 3]), "deny", None),
        (Some(vec![]), "deny", None),
    ] {
        let (mut state, _) = run(vec![schedule_card(three_jobs(), "Schedule these 3 jobs:")]);
        assert!(prompts(&state)[0].jobs.iter().all(|job| job.kept));
        if let Some(ticks) = &ticks {
            assert!(keep(&mut state, ticks).is_empty(), "a tick sends nothing");
        }
        let effects = answer(&mut state, choice);
        assert!(
            matches!(&effects[0], Effect::RespondApproval { include: got, .. } if *got == include),
            "{ticks:?}, {choice}: {effects:?}"
        );
    }
}

#[test]
fn an_allow_that_keeps_no_job_is_not_sent() {
    let (mut state, _) = run(vec![schedule_card(three_jobs(), "Schedule these 3 jobs:")]);
    keep(&mut state, &[]);
    let effects = answer(&mut state, "once");
    assert!(
        matches!(&effects[0], Effect::RefuseAnswer { reason, .. }
            if *reason == AnswerRefusal::ChoiceNotOffered),
        "{effects:?}"
    );
    assert_eq!(prompts(&state)[0].state, PromptState::Open);
}

/// After a lost connection the session is read again. A job that was taken out must stay out.
#[test]
fn the_ticks_of_an_open_card_outlive_a_lost_connection() {
    let card = json!({
        "kind": "approval", "prompt_id": "schedule-1", "execution_generation": 1,
        "command": "<cronjob_manage>", "description": "Schedule these 3 jobs:",
        "choices": ["once", "deny"], "approval_kind": "schedule", "jobs": three_jobs(),
    });
    let opened = |id: &str| {
        let mut snapshot = crate::snapshot_json::base(id);
        snapshot["running"] = json!(true);
        snapshot["prompts"] = json!([card]);
        SessionState::from_snapshot(crate::snapshot_json::snapshot(snapshot))
    };
    let mut before = opened(SESSION);
    keep(&mut before, &[2]);
    let kept = |state: &SessionState| -> Vec<bool> {
        prompts(state)[0].jobs.iter().map(|job| job.kept).collect()
    };
    let mut after = opened(SESSION);
    after.carry_ticks_from(&before);
    assert_eq!(kept(&after), [false, true, false]);
    let mut other = opened("another-session");
    other.carry_ticks_from(&before);
    assert_eq!(kept(&other), [true, true, true]);
}

/// Where jobs cannot be ticked, the text says first how many there are and names them, because a
/// text that is too long is cut at its end.
#[test]
fn a_card_without_ticks_says_that_it_is_all_or_none() {
    let jobs: Vec<Value> = (1..=8)
        .map(|index| json!({"index": index, "name": format!("job {index}\n{}", "x".repeat(40))}))
        .collect();
    let jobs = talaria_core::session::prompts::listed_jobs(&json!(jobs));
    let shown = talaria_core::session::prompts::all_or_none(Some("Schedule".into()), &jobs)
        .expect("a text");
    assert!(
        shown.starts_with("All 8 jobs or none: \"job 1 xxx"),
        "{shown}"
    );
    assert!(shown.contains("\"job 8 xxx"), "{shown}");
    assert!(shown.ends_with("which.\nSchedule"), "{shown}");
}

#[test]
fn a_single_job_card_names_no_job() {
    let (mut state, _) = run(vec![schedule_card(Value::Null, "Schedule one job")]);
    let effects = answer(&mut state, "once");
    assert!(matches!(
        &effects[0],
        Effect::RespondApproval { include: None, .. }
    ));
}

fn approval_with(extra: Value) -> Value {
    let mut payload = json!({
        "kind": "approval",
        "prompt_id": "approval-1",
        "execution_generation": 1,
        "command": "rm -rf build",
        "description": "recursive delete",
        "choices": ["once", "deny"],
        "timeout_s": 300,
    });
    for (name, value) in extra.as_object().expect("an object") {
        payload[name] = value.clone();
    }
    payload
}

fn boundary(host: &str, availability: &str, mounts: Value, network: &str) -> Value {
    json!({
        "host": host,
        "availability": availability,
        "mounts": mounts,
        "network": {"policy": network, "source": "configured"},
    })
}

/// The same approval is read alike whether it arrives or was waiting when the session was opened.
fn approval_both_ways(extra: Value) -> [ApprovalContext; 2] {
    let payload = approval_with(extra);
    let (live, _) = run(vec![ev(1, "approval.request", payload.clone())]);
    let mut snapshot = crate::snapshot_json::base(SESSION);
    snapshot["running"] = json!(true);
    snapshot["prompts"] = json!([payload]);
    let opened = SessionState::from_snapshot(crate::snapshot_json::snapshot(snapshot));
    [&live, &opened].map(|state| prompts(state)[0].context.clone())
}

#[test]
fn a_file_diff_survives_live_and_waiting_approvals() {
    let change = json!({
        "path": "/project/AGENTS.md",
        "diff": "@@ -1 +1 @@\n-before\n+after",
        "partial": true,
    });
    let [live, waiting] = approval_both_ways(json!({"file_diff": change}));
    assert_eq!(
        serde_json::to_value(live.file_diff.as_deref()).unwrap(),
        change
    );
    assert_eq!(live, waiting);
    for context in approval_both_ways(json!({})) {
        assert_eq!(context, ApprovalContext::default());
    }
}

#[test]
fn an_approval_keeps_why_hermes_asks_and_where_the_command_runs() {
    for context in approval_both_ways(json!({
        "why": "Asked because approvals are set to Manual.",
        "runs_on": "docker",
        "boundary": boundary("tool_host", "configured", json!({
            "scope": "listed", "source": "configured",
            "paths": ["/workspace", "/data (read-only)", "/root", "/skills (read-only)"],
        }), "off"),
    })) {
        assert_eq!(
            context.why.as_deref(),
            Some("Asked because approvals are set to Manual.")
        );
        let place = context
            .place(false)
            .expect("a container is not this computer");
        assert_eq!(
            place.text,
            "Runs in the agent's Docker container. Folders: /workspace, /data (read-only), /root and \
             1 more. No network."
        );
        assert!(!place.warning);
    }
}

/// The reason and the folders are text from outside. Each stays on one line, so that no part of it
/// stands alone like a sentence of this client, and what could hide or turn text is made visible.
#[test]
fn an_approvals_reason_and_folders_stay_on_one_line() {
    let context = ApprovalContext::read(
        None,
        Some(&json!(
            "All is well.\n\nRuns in a sandbox.\u{202e}\u{1b}[2J"
        )),
        Some(&json!("docker")),
        Some(&boundary(
            "tool_host",
            "configured",
            json!({"scope": "listed", "source": "configured", "paths": ["/a\nNo network."]}),
            "on",
        )),
    );
    assert_eq!(
        context.reason().as_deref(),
        Some("Hermes: All is well. Runs in a sandbox.‹U+202E›␛[2J")
    );
    assert_eq!(
        context.place(false).unwrap().text,
        "Runs in the agent's Docker container. Folders: /a No network.. Network is on."
    );
    let long = ApprovalContext::read(None, Some(&json!("x".repeat(5000))), None, None);
    assert_eq!(long.why.unwrap().chars().count(), 600);
    // Without a reason nothing is guessed.
    assert_eq!(ApprovalContext::default().reason(), None);
}

/// Every gateway before Hermes 1.1 sends none of it, and a newer one may send values this client
/// does not know. Neither may cost the card or the session.
#[test]
fn an_approval_without_or_with_unknown_facts_is_still_read() {
    for context in approval_both_ways(json!({})) {
        assert_eq!(context, ApprovalContext::default());
        assert_eq!(context.place(true), None);
    }
    for context in approval_both_ways(json!({
        "why": "", "runs_on": "podman", "boundary": boundary("moon", "maybe", json!({"scope": "x"}), "y"),
    })) {
        assert_eq!(context.why, None);
        assert_eq!(context.boundary, None);
        assert_eq!(
            context.place(false).expect("a place").text,
            "Runs in the agent's podman environment."
        );
    }
    // With every field there, new words are said as they came, and nothing is made of them.
    let mounts = json!({"scope": "snapshot", "source": "image"});
    for context in approval_both_ways(json!({
        "runs_on": "docker", "boundary": boundary("moon", "starting", mounts, "filtered"),
    })) {
        let place = context.place(false).expect("a place");
        assert!(!place.warning);
        assert_eq!(
            place.text,
            "Runs in the agent's Docker container. Availability: starting. Folder access: snapshot. \
             Network: filtered."
        );
    }
}

#[test]
fn a_place_says_what_a_person_has_to_know() {
    let host = json!({"scope": "host", "source": "configured"});
    let device = json!({"scope": "device", "source": "configured"});
    let empty =
        json!({"scope": "listed", "source": "configured", "paths": [], "host_access": true});
    let unknown = json!({"scope": "unknown", "source": "unknown"});
    for (runs_on, facts, remote, expected) in [
        (
            "local",
            boundary("tool_host", "verified", host.clone(), "unrestricted"),
            false,
            None,
        ),
        (
            "local",
            boundary("tool_host", "verified", host.clone(), "unrestricted"),
            true,
            Some((
                "Runs on the computer Hermes runs on, without a sandbox.",
                false,
            )),
        ),
        (
            "device",
            boundary("device", "verified", device.clone(), "unrestricted"),
            false,
            Some(("Runs on your own computer, not where the agent runs.", true)),
        ),
        (
            "device",
            boundary("device", "unavailable", device, "unrestricted"),
            false,
            Some((
                "Runs on your own computer, not where the agent runs. It cannot be reached now, so \
                 the command will not run.",
                true,
            )),
        ),
        (
            "ssh",
            boundary("tool_host", "configured", host, "unknown"),
            false,
            Some(("Runs on the agent's SSH host.", false)),
        ),
        (
            "docker",
            boundary("tool_host", "configured", empty, "unrestricted"),
            false,
            Some((
                "Runs in the agent's Docker container. It sees no folder from outside. Host access \
                 is on. Network has no limit.",
                false,
            )),
        ),
        (
            "modal",
            boundary("tool_host", "configured", unknown, "unknown"),
            false,
            Some(("Runs in the agent's cloud sandbox.", false)),
        ),
    ] {
        let context = ApprovalContext::read(None, None, Some(&json!(runs_on)), Some(&facts));
        let place = context.place(remote);
        assert_eq!(
            place
                .as_ref()
                .map(|place| (place.text.as_str(), place.warning)),
            expected,
            "{runs_on}, remote: {remote}"
        );
    }
}

fn finished_turn(turn_id: Option<&str>) -> Vec<Event> {
    let start = turn_id.map_or(json!({}), |id| json!({"turn_id": id}));
    vec![
        ev(1, "message.start", start),
        ev(2, "message.delta", json!({"text": "Done."})),
        ev(
            3,
            "message.complete",
            json!({"text": "Done.", "status": "complete"}),
        ),
    ]
}

fn suggest(seq: u64, turn_id: &str, text: &str) -> Event {
    ev(
        seq,
        "prompt.suggestion",
        json!({"text": text, "turn_id": turn_id}),
    )
}

/// Hermes 1.1 suggests a next prompt for the turn that has just ended. It is kept for the message
/// box, draws nothing in the conversation, and ends with the next turn.
#[test]
fn a_suggested_prompt_belongs_to_the_turn_that_has_just_ended() {
    let (mut state, _) = run(finished_turn(Some("turn-1")));
    let cells = state.cells().len();
    assert_eq!(state.suggested_prompt(), None);
    update(&mut state, suggest(4, "turn-1", " now run the tests "));
    assert_eq!(state.suggested_prompt(), Some("now run the tests"));
    assert_eq!(state.cells().len(), cells, "it is not part of the talk");
    update(
        &mut state,
        ev(5, "message.start", json!({"turn_id": "turn-2"})),
    );
    assert_eq!(state.suggested_prompt(), None);
    // One that was meant for the turn before arrives late.
    update(&mut state, suggest(6, "turn-1", "now run the tests"));
    // And one for the turn that is still running is not shown either.
    update(&mut state, suggest(7, "turn-2", "and commit"));
    assert_eq!(state.suggested_prompt(), None);
}

#[test]
fn sending_a_prompt_takes_the_suggestion_away_at_once() {
    let (mut state, _) = run(finished_turn(Some("turn-1")));
    update(&mut state, suggest(4, "turn-1", "now run the tests"));
    update(&mut state, submit("something else", "s-2"));
    assert_eq!(state.suggested_prompt(), None);
}

/// Only a plain prompt of one line is offered. A slash or an exclamation mark at the start would
/// make it a command of this client, which is not what Hermes suggests.
#[test]
fn a_suggestion_that_is_not_a_plain_prompt_is_dropped() {
    let long = "x".repeat(201);
    for text in [
        "",
        "  ",
        "/quit",
        "!rm -rf build",
        "one\ntwo",
        "turned \u{202e}round",
        long.as_str(),
    ] {
        let (mut state, _) = run(finished_turn(Some("turn-1")));
        update(&mut state, suggest(4, "turn-1", text));
        assert_eq!(state.suggested_prompt(), None, "{text:?}");
    }
}

/// A session that was opened while its turn ran never saw the start of the turn, so it does not
/// know the turn's name. No later turn has begun here either, so the suggestion is current.
#[test]
fn a_suggestion_is_kept_when_the_turn_began_before_the_session_was_opened() {
    let (mut state, _) = run(finished_turn(None));
    update(&mut state, suggest(4, "turn-1", "now run the tests"));
    assert_eq!(state.suggested_prompt(), Some("now run the tests"));
}
