//! Turns Hermes writes for the agent, such as returned subagent results, a goal continuation or
//! the tool-call limit nudge. They draw as one notice, never as a prompt the person typed, and
//! look the same live and after a resume.

use crate::events;

use events::{EPOCH, SESSION, ev, session_event, submit};
use hermes_contract::schemas::CanonicalSnapshot;
use serde_json::{Value, json};
use talaria_core::session::{Cell, NoticeKind, SessionId, SessionState, update};

const DELEGATION_BODY: &str = "[ASYNC DELEGATION BATCH COMPLETE — deleg_0001]\nTask 1: write the parser\nResult: {\"status\": \"ok\"}\nTask 2: write the tests\nResult: {\"status\": \"ok\"}";
const DELEGATION_LABEL: &str =
    "Subagent Tasks Completed: write the parser, write the tests (2 tasks)";
const GOAL: &str = "[Continuing toward your standing goal]\nGoal: ship it\n\nKeep going.";
const TOOL_LIMIT: &str = "You've reached the maximum number of tool-calling iterations allowed. Please provide a final response summarizing what you've found and accomplished so far, without calling any more tools.";

/// What one cell shows: `> text` for a prompt, `· text` for a notice, `= text` for a reply.
fn shown(state: &SessionState) -> Vec<String> {
    state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::User(user) => Some(format!("> {}", user.text)),
            Cell::Notice(notice) => Some(format!("· {}", notice.text)),
            Cell::Assistant(reply) => Some(format!("= {}", reply.text)),
            _ => None,
        })
        .collect()
}

/// The kind and body of every notice.
fn notice_bodies(state: &SessionState) -> Vec<(NoticeKind, Option<String>)> {
    state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::Notice(notice) => Some((notice.kind, notice.body.clone())),
            _ => None,
        })
        .collect()
}

fn resumed(messages: Value) -> SessionState {
    let snapshot: CanonicalSnapshot = serde_json::from_value(json!({
        "authority_epoch": 1,
        "execution_generation": 1,
        "info": {"desktop_protocol": "hermes-gateway-v1"},
        "last_sequence": 0,
        "message_count": 1,
        "messages": [],
        "display_messages": messages,
        "pending": [],
        "prompts": [],
        "replay_epoch": EPOCH,
        "revision": 1,
        "running": false,
        "session_id": SESSION,
        "stored_session_id": "stored",
        "subscription_id": "sub"
    }))
    .expect("contract schema CanonicalSnapshot");
    SessionState::from_snapshot(snapshot)
}

fn pending_row(id: &str, text: &str, status: &str) -> Value {
    json!({
        "admission_id": id,
        "authority_epoch": 1,
        "execution_generation": null,
        "input_id": format!("in-{id}"),
        "outcome": null,
        "ref": {"profile_id": "fixture", "session_id": SESSION},
        "sequence": 2,
        "status": status,
        "text": text,
        "controls": ["steer", "replace"],
        "steering": false
    })
}

fn fanout(seq: u64, rows: Vec<Value>) -> talaria_core::session::Event {
    session_event(
        SESSION,
        json!({
            "type": "session.info",
            "session_id": SESSION,
            "replay_epoch": EPOCH,
            "seq": seq,
            "execution_generation": 1,
            "authority_epoch": 1,
            "payload": {
                "pending": rows,
                "running": true,
                "execution_generation": 1,
                "authority_epoch": 1,
                "desktop_protocol": "hermes-gateway-v1",
                "stored_session_id": "stored",
                "revision": 1
            }
        }),
    )
}

fn start_with(seq: u64, admission: &str, payload: Value) -> talaria_core::session::Event {
    session_event(
        SESSION,
        json!({
            "type": "message.start",
            "session_id": SESSION,
            "replay_epoch": EPOCH,
            "seq": seq,
            "execution_generation": seq,
            "authority_epoch": 1,
            "admission_id": admission,
            "payload": payload
        }),
    )
}

fn idle() -> SessionState {
    SessionState::empty(SessionId::new(SESSION))
}

#[test]
fn snapshot_delegation_row_is_one_notice_with_display_text_and_body() {
    let state = resumed(json!([
        {"role": "user", "text": "start the subagents"},
        {"role": "assistant", "text": "Started two subagents."},
        {
            "role": "user",
            "text": DELEGATION_BODY,
            "display_kind": "async_delegation_complete",
            "display_metadata": {"display_text": DELEGATION_LABEL}
        },
    ]));
    assert_eq!(
        shown(&state),
        [
            "> start the subagents".to_string(),
            "= Started two subagents.".to_string(),
            format!("· {DELEGATION_LABEL}"),
        ]
    );
    assert_eq!(
        notice_bodies(&state),
        [(NoticeKind::Automation, Some(DELEGATION_BODY.to_string()))]
    );
}

#[test]
fn snapshot_kind_without_display_text_uses_kind_label() {
    let state = resumed(json!([
        {"role": "user", "text": "[process finished]\nexit 0", "display_kind": "process_complete"},
        {"role": "user", "text": "[delegation]\n{}", "display_kind": "async_delegation_complete",
         "display_metadata": {"display_text": "   "}},
        {"role": "user", "text": "[note]\nkeep going", "display_kind": "internal_notification"},
        {"role": "user", "text": "switched", "display_kind": "model_switch"},
        {"role": "user", "text": "[System note: resumed]", "display_kind": "auto_continue"},
        {"role": "user", "text": "switched", "display_kind": "personality_switch"},
    ]));
    assert_eq!(
        shown(&state),
        [
            "· Background process finished",
            "· Subagent results returned to the agent",
            "· Hermes note to the agent",
            "· Model changed",
            "· Resumed interrupted turn",
            "· Personality changed",
        ]
    );
}

#[test]
fn snapshot_unknown_kind_degrades_to_first_line_notice() {
    let long = "x".repeat(120);
    let state = resumed(json!([
        {"role": "user", "text": "[A NEW KIND]\nsecond line", "display_kind": "brand_new_kind"},
        {"role": "user", "text": long, "display_kind": "another_new_kind"},
    ]));
    assert_eq!(
        shown(&state),
        [
            "· Hermes message to the agent: [A NEW KIND]".to_string(),
            format!("· Hermes message to the agent: {}…", "x".repeat(80)),
        ]
    );
    assert!(
        notice_bodies(&state)
            .iter()
            .all(|(kind, body)| *kind == NoticeKind::Automation && body.is_some())
    );
}

#[test]
fn snapshot_tool_limit_nudge_is_a_notice() {
    let state = resumed(json!([
        {"role": "user", "text": "fix the build"},
        {"role": "user", "text": TOOL_LIMIT},
        {"role": "assistant", "text": "Here is what I found."},
    ]));
    assert_eq!(
        shown(&state),
        [
            "> fix the build",
            "· Tool-call limit reached: Hermes asked the agent for a final summary",
            "= Here is what I found.",
        ]
    );
}

#[test]
fn snapshot_typed_kinds_stay_user_cells() {
    let state = resumed(json!([
        {"role": "user", "text": "/review the diff", "display_kind": "skill_invocation"},
        {"role": "user", "text": "a refused ask", "display_kind": "content_refused"},
        {"role": "user", "text": "plain words"},
    ]));
    // A refused ask stays a user cell; its explanation follows as a separate notice.
    assert_eq!(
        shown(&state),
        [
            "> /review the diff",
            "> a refused ask",
            "· This message was refused by the model's safety filter — try a different query.",
            "> plain words"
        ]
    );
}

#[test]
fn snapshot_hidden_row_draws_nothing() {
    let state = resumed(json!([
        {"role": "user", "text": "a wake, not a message", "display_kind": "hidden"},
        {"role": "user", "text": "hello"},
    ]));
    assert_eq!(shown(&state), ["> hello"]);
}

#[test]
fn snapshot_goal_continuation_without_kind_is_a_notice() {
    let state = resumed(json!([{"role": "user", "text": GOAL}]));
    assert_eq!(shown(&state), ["· ↻ goal continues: ship it"]);
}

#[test]
fn automation_message_start_keeps_body_and_draws_no_user_cell() {
    let mut state = idle();
    update(
        &mut state,
        fanout(1, vec![pending_row("adm-auto", DELEGATION_BODY, "queued")]),
    );
    update(
        &mut state,
        start_with(
            2,
            "adm-auto",
            json!({
                "display_kind": "async_delegation_complete",
                "display_text": DELEGATION_LABEL,
                "text": DELEGATION_BODY
            }),
        ),
    );
    update(
        &mut state,
        fanout(3, vec![pending_row("adm-auto", DELEGATION_BODY, "started")]),
    );
    update(
        &mut state,
        ev(
            4,
            "message.delta",
            json!({"text": "Both subagents finished."}),
        ),
    );
    assert_eq!(
        shown(&state),
        [
            format!("· {DELEGATION_LABEL}"),
            "= Both subagents finished.".to_string(),
        ]
    );
    assert_eq!(
        notice_bodies(&state),
        [(NoticeKind::Automation, Some(DELEGATION_BODY.to_string()))]
    );
}

#[test]
fn diagnostic_automation_start_keeps_its_kind() {
    let mut state = idle();
    update(
        &mut state,
        start_with(
            1,
            "adm-auto",
            json!({
                "display_kind": "process_complete",
                "display_text": "Ran the check",
                "text": "[process]\nexit 1",
                "notification_category": "diagnostic"
            }),
        ),
    );
    assert_eq!(shown(&state), ["· Ran the check"]);
    assert_eq!(
        notice_bodies(&state),
        [(
            NoticeKind::Diagnostic,
            Some("[process]\nexit 1".to_string())
        )]
    );
}

#[test]
fn live_and_resumed_diagnostic_look_the_same() {
    // Hermes stores the category in the row's display metadata, so a resumed diagnostic is not
    // drawn as an automation notice; a reconnect compares the two kinds.
    let mut live = idle();
    update(
        &mut live,
        start_with(
            1,
            "adm-auto",
            json!({
                "display_kind": "process_complete",
                "display_text": "Ran the check",
                "text": "[process]\nexit 1",
                "notification_category": "diagnostic"
            }),
        ),
    );
    let resumed = resumed(json!([{
        "role": "user",
        "text": "[process]\nexit 1",
        "display_kind": "process_complete",
        "display_metadata": {
            "display_text": "Ran the check",
            "notification_category": "diagnostic"
        }
    }]));
    assert_eq!(shown(&live), shown(&resumed));
    assert_eq!(notice_bodies(&live), notice_bodies(&resumed));
    assert_eq!(notice_bodies(&resumed)[0].0, NoticeKind::Diagnostic);
}

#[test]
fn a_body_that_repeats_the_label_is_kept() {
    // The body marks the notice as one a resumed snapshot draws again, even when it adds nothing.
    let state = resumed(json!([{
        "role": "user",
        "text": "Ran the check",
        "display_kind": "process_complete",
        "display_metadata": {"display_text": "Ran the check"}
    }]));
    assert_eq!(
        notice_bodies(&state),
        [(NoticeKind::Automation, Some("Ran the check".to_string()))]
    );
}

#[test]
fn automation_start_does_not_take_a_waiting_submit() {
    let mut state = idle();
    update(&mut state, ev(1, "message.start", json!({})));
    update(
        &mut state,
        ev(2, "message.delta", json!({"text": "working"})),
    );
    update(&mut state, submit("my next question", "sub-1"));
    update(
        &mut state,
        ev(3, "message.complete", json!({"status": "complete"})),
    );
    update(
        &mut state,
        start_with(
            4,
            "adm-auto",
            json!({
                "display_kind": "async_delegation_complete",
                "display_text": DELEGATION_LABEL,
                "text": DELEGATION_BODY
            }),
        ),
    );
    update(
        &mut state,
        ev(5, "message.delta", json!({"text": "Results are in."})),
    );
    update(
        &mut state,
        ev(6, "message.complete", json!({"status": "complete"})),
    );
    update(&mut state, start_with(7, "adm-mine", json!({})));
    assert_eq!(
        shown(&state),
        [
            "= working".to_string(),
            format!("· {DELEGATION_LABEL}"),
            "= Results are in.".to_string(),
            "> my next question".to_string(),
        ]
    );
}

#[test]
fn queued_goal_continuation_starts_as_a_notice() {
    let mut state = idle();
    update(
        &mut state,
        fanout(1, vec![pending_row("adm-goal", GOAL, "queued")]),
    );
    update(&mut state, start_with(2, "adm-goal", json!({})));
    update(
        &mut state,
        fanout(3, vec![pending_row("adm-goal", GOAL, "started")]),
    );
    assert_eq!(shown(&state), ["· ↻ goal continues: ship it"]);
    assert_eq!(
        notice_bodies(&state),
        [(NoticeKind::Automation, Some(GOAL.to_string()))]
    );
}

#[test]
fn live_and_resumed_delegation_look_the_same() {
    let mut live = idle();
    update(
        &mut live,
        fanout(1, vec![pending_row("adm-auto", DELEGATION_BODY, "queued")]),
    );
    update(
        &mut live,
        start_with(
            2,
            "adm-auto",
            json!({
                "display_kind": "async_delegation_complete",
                "display_text": DELEGATION_LABEL,
                "text": DELEGATION_BODY
            }),
        ),
    );
    let resumed = resumed(json!([{
        "role": "user",
        "text": DELEGATION_BODY,
        "display_kind": "async_delegation_complete",
        "display_metadata": {"display_text": DELEGATION_LABEL}
    }]));
    assert_eq!(shown(&live), shown(&resumed));
    assert_eq!(notice_bodies(&live), notice_bodies(&resumed));
}

/// The session and the one notice a live start Hermes marked with this display kind draws.
fn injected_notice(kind: &str, body: &str) -> (SessionState, talaria_core::session::NoticeCell) {
    let mut state = idle();
    update(
        &mut state,
        start_with(
            1,
            "adm-auto",
            json!({
                "display_kind": kind,
                "display_text": DELEGATION_LABEL,
                "text": body
            }),
        ),
    );
    let notice = match state.cells() {
        [Cell::Notice(notice)] => notice.clone(),
        other => panic!("expected one notice: {other:?}"),
    };
    (state, notice)
}

/// The session and the notice a live delegation start with this body draws.
fn delegation_notice(body: &str) -> (SessionState, talaria_core::session::NoticeCell) {
    injected_notice("async_delegation_complete", body)
}

#[test]
fn a_delegation_notice_whose_card_is_committed_becomes_one_line() {
    use talaria_core::session::{RESULTS_RETURNED, returned_results_notice};
    let (state, notice) = delegation_notice(DELEGATION_BODY);
    let short = returned_results_notice(&state, &notice, |id| id == "deleg_0001")
        .expect("the card for deleg_0001 is committed");
    assert_eq!(short.text, RESULTS_RETURNED);
    assert_eq!(RESULTS_RETURNED, "Results returned to the agent");
    assert_eq!(
        short.body.as_deref(),
        Some(DELEGATION_BODY),
        "the full text stays behind the transcript key"
    );
    assert_eq!((short.id, short.kind), (notice.id, notice.kind));
    assert_eq!(
        notice.text, DELEGATION_LABEL,
        "the session keeps today's notice, so a snapshot after a replay gap still pairs with it"
    );
}

#[test]
fn an_unmatched_or_unparsable_delegation_notice_keeps_todays_label() {
    use talaria_core::session::{returned_delegation_id, returned_results_notice};
    let (state, notice) = delegation_notice(DELEGATION_BODY);
    assert_eq!(
        returned_results_notice(&state, &notice, |id| id == "deleg_0002"),
        None,
        "no card for this delegation yet: the notice draws as it does today"
    );
    for body in [
        "Subagent results are below.\n[ASYNC DELEGATION COMPLETE — deleg_0001]",
        "[ASYNC DELEGATION COMPLETE deleg_0001]",
        "[ASYNC DELEGATION COMPLETE — ]",
        "[ASYNC DELEGATION COMPLETE — deleg 0001]",
        "[ASYNC DELEGATION COMPLETE — deleg_0001",
        "[IMPORTANT: Background process proc_1 finished — deleg_0001]",
        "",
    ] {
        assert_eq!(returned_delegation_id(body), None, "{body:?}");
        let (state, notice) = delegation_notice(body);
        assert_eq!(
            returned_results_notice(&state, &notice, |_| true),
            None,
            "an unreadable body keeps the label: {body:?}"
        );
        assert_eq!(notice.text, DELEGATION_LABEL);
    }
}

#[test]
fn a_returned_results_header_with_any_other_suffix_names_no_delegation() {
    use talaria_core::session::returned_delegation_id;
    // Only a task failure names its task after the id, and only as Hermes writes it.
    for body in [
        "[ASYNC DELEGATION BATCH COMPLETE — deleg_0001, unrelated]",
        "[ASYNC DELEGATION COMPLETE — deleg_0001, task 1/2]",
        "[ASYNC DELEGATION TASK FAILED — deleg_0001, unrelated]",
        "[ASYNC DELEGATION TASK FAILED — deleg_0001]",
        "[ASYNC DELEGATION TASK FAILED — deleg_0001, task 2/3, more]",
        "[ASYNC DELEGATION TASK FAILED — deleg_0001, task 0/3]",
        "[ASYNC DELEGATION TASK FAILED — deleg_0001, task 4/3]",
        "[ASYNC DELEGATION TASK FAILED — deleg_0001, task two/3]",
        "[ASYNC DELEGATION TASK FAILED — deleg_0001,task 2/3]",
    ] {
        assert_eq!(returned_delegation_id(body), None, "{body:?}");
    }
}

#[test]
fn a_notice_of_another_kind_that_quotes_a_delegation_header_keeps_its_label() {
    use talaria_core::session::returned_results_notice;
    for kind in ["process_complete", "internal_notification", "made_up_kind"] {
        let (state, notice) = injected_notice(kind, DELEGATION_BODY);
        assert_eq!(
            returned_results_notice(&state, &notice, |_| true),
            None,
            "only Hermes's returned-results turn is shortened, not a {kind} notice"
        );
    }
}

#[test]
fn a_resumed_delegation_notice_is_shortened_like_a_live_one() {
    use talaria_core::session::returned_results_notice;
    let state = resumed(json!([
        {"role": "user", "text": DELEGATION_BODY, "display_kind": "async_delegation_complete",
         "display_metadata": {"display_text": DELEGATION_LABEL}},
        {"role": "user", "text": DELEGATION_BODY, "display_kind": "process_complete"},
    ]));
    let notices: Vec<_> = state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::Notice(notice) => Some(notice),
            _ => None,
        })
        .collect();
    let [returned, process] = notices[..] else {
        panic!("expected two notices: {:?}", state.cells());
    };
    assert!(
        returned_results_notice(&state, returned, |id| id == "deleg_0001").is_some(),
        "a snapshot draws the same short form, so a rebuilt session agrees with the live one"
    );
    assert_eq!(returned_results_notice(&state, process, |_| true), None);
}

#[test]
fn every_returned_results_header_names_its_delegation() {
    use talaria_core::session::returned_delegation_id;
    for (body, id) in [
        (DELEGATION_BODY, "deleg_0001"),
        (
            "[ASYNC DELEGATION COMPLETE — deleg_0002]\nA background subagent you dispatched earlier has finished.",
            "deleg_0002",
        ),
        (
            "[ASYNC DELEGATION TASK FAILED — deleg_0003, task 2/3]\nOne subagent in a background fan-out failed.",
            "deleg_0003",
        ),
        (
            "\n  [ASYNC DELEGATION COMPLETE — deleg_0004]  \nRest",
            "deleg_0004",
        ),
    ] {
        assert_eq!(returned_delegation_id(body), Some(id), "{body:?}");
    }
}
