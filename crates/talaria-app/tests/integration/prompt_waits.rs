//! What a person types while Hermes restarts waits, and is sent once when Hermes is back.
//!
//! The pure `update` function is fed what the connection says. The words of the refusals and the
//! order of the messages are those of Hermes v1.1.1: the sockets close first, `not_connected` is
//! the answer of the connection, and `runtime_draining` comes only in the last moments before.

use crate::mock_gateway;

use std::collections::BTreeSet;
use std::time::Duration;

use hermes_client::liveness::{LinkEvent, LinkState};
use hermes_contract::schemas::CanonicalSnapshot;
use serde_json::{Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
use talaria_app::sessions::{ExecuteOutcome, OpenError, OpenedSession};
use talaria_core::commands::{
    CatalogResult, CommandCatalog, ErrorView, describe_error, parse_slash_line,
};
use talaria_core::queue::QueueIntent;
use talaria_core::queue::waiting::WaitsFor;
use talaria_core::session::{Cell, Effect};

const FIRST: &str = "session-one";
const SECOND: &str = "session-two";
const BACK: &str = "Hermes did not come back within two minutes";

fn snapshot(id: &str, pending: Vec<Value>) -> CanonicalSnapshot {
    let mut value = mock_gateway::recorded_resume_snapshot();
    value["session_id"] = json!(id);
    value["stored_session_id"] = json!(id);
    value["prompts"] = json!([]);
    value["running"] = json!(false);
    value["pending"] = json!(pending);
    serde_json::from_value(value).expect("the snapshot decodes")
}

fn open(state: &mut AppState, id: &str) -> Vec<AppEffect> {
    let opened = OpenedSession::from_snapshot(snapshot(id, Vec::new()));
    update(
        state,
        AppMessage::Opened {
            opened,
            notice: None,
        },
    )
}

/// A window with one open session and a connection.
fn window() -> AppState {
    let mut state = AppState::new("0123456789abcdef");
    connected(&mut state, 1);
    open(&mut state, FIRST);
    state
}

fn link(state: &mut AppState, event: LinkState) -> Vec<AppEffect> {
    update(state, AppMessage::Link(LinkEvent::State(event)))
}

fn connected(state: &mut AppState, generation: u64) -> Vec<AppEffect> {
    link(state, LinkState::Connected { generation })
}

fn away(state: &mut AppState) -> Vec<AppEffect> {
    link(
        state,
        LinkState::Reconnecting {
            attempt: 1,
            retry_in: Duration::from_millis(500),
            reason: "the connection closed".to_owned(),
        },
    )
}

/// Hermes is back, and this session is attached again.
fn attached(state: &mut AppState, id: &str) -> Vec<AppEffect> {
    let mut effects = connected(state, 2);
    effects.extend(update(
        state,
        AppMessage::Link(LinkEvent::Reattached {
            session_id: id.to_owned(),
            subscription_id: "sub-2".to_owned(),
        }),
    ));
    effects
}

fn typed(state: &mut AppState, text: &str) -> Vec<AppEffect> {
    update(state, AppMessage::User(UserAction::Submit(text.to_owned())))
}

fn answer(state: &mut AppState, id: &str, outcome: ExecuteOutcome) -> Vec<AppEffect> {
    update(
        state,
        AppMessage::SubmitDone {
            submission_id: id.to_owned(),
            outcome,
        },
    )
}

fn refused(reason: &str) -> ExecuteOutcome {
    ExecuteOutcome::Refused {
        reason: reason.to_owned(),
    }
}

fn esc(state: &mut AppState) -> Vec<AppEffect> {
    update(
        state,
        AppMessage::User(UserAction::Escape { eligible: true }),
    )
}

fn at(state: &mut AppState, now_ms: u64) -> Vec<AppEffect> {
    state.now_ms = now_ms;
    update(state, AppMessage::Tick { now_ms })
}

/// `(session, text, submission id)` of every prompt that leaves.
fn sent(effects: &[AppEffect]) -> Vec<(String, String, String)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::Send(Effect::SendPrompt {
                session_id,
                text,
                submission_id,
                ..
            }) => Some((
                session_id.as_str().to_owned(),
                text.clone(),
                submission_id.clone(),
            )),
            _ => None,
        })
        .collect()
}

fn texts(effects: &[AppEffect]) -> Vec<String> {
    sent(effects).into_iter().map(|(_, text, _)| text).collect()
}

fn lines(effects: &[AppEffect]) -> String {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::CommitLines(lines) => Some(lines.join("\n")),
            AppEffect::FailureNotice { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn recorded(effects: &[AppEffect]) -> Vec<&str> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::RecordSubmit(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn waiting(state: &AppState) -> Vec<String> {
    let view = state.view().waiting;
    view.rows.into_iter().map(|row| row.text).collect()
}

fn user_cells(state: &AppState, text: &str) -> usize {
    let opened = state.opened.as_ref().expect("open");
    let is_it = |cell: &&Cell| matches!(cell, Cell::User(user) if user.text == text);
    opened.state.cells().iter().filter(is_it).count()
}

/// None of the words of the connection reach the person.
fn assert_no_refusal(effects: &[AppEffect]) {
    let shown = lines(effects);
    for word in ["refused", "not_connected", "runtime_draining"] {
        assert!(!shown.contains(word), "{shown}");
    }
}

#[test]
fn a_prompt_typed_while_hermes_is_away_waits_and_leaves_once() {
    let mut state = window();
    away(&mut state);
    let mut effects = typed(&mut state, "first");
    effects.extend(typed(&mut state, "second"));
    assert!(sent(&effects).is_empty());
    assert_no_refusal(&effects);
    assert_eq!(waiting(&state), ["first", "second"]);
    let view = state.view().waiting;
    assert!(
        view.rows
            .iter()
            .all(|row| row.waits_for == WaitsFor::Hermes)
    );

    // Typed order, one after the other: the second leaves when Hermes has the first.
    let back = attached(&mut state, FIRST);
    assert_eq!(texts(&back), ["first"]);
    let first = sent(&back).remove(0).2;
    let next = answer(&mut state, &first, ExecuteOutcome::Sent);
    assert_eq!(texts(&next), ["second"]);
    let second = sent(&next).remove(0).2;
    assert_ne!(first, second);
    let last = answer(&mut state, &second, ExecuteOutcome::Sent);
    assert!(sent(&last).is_empty());
    assert!(waiting(&state).is_empty());
    assert_eq!(user_cells(&state, "first"), 1);

    // Nothing is left that a later attach could send again.
    away(&mut state);
    assert!(sent(&attached(&mut state, FIRST)).is_empty());
    assert!(sent(&at(&mut state, 500_000)).is_empty());
}

#[test]
fn a_prompt_the_connection_did_not_take_keeps_its_id_and_its_place() {
    for reason in ["not_connected", "runtime_draining"] {
        let mut state = window();
        let id = sent(&typed(&mut state, "hello")).remove(0).2;
        let effects = answer(&mut state, &id, refused(reason));
        assert_no_refusal(&effects);
        assert!(state.draft.is_empty(), "{reason}");
        assert_eq!(waiting(&state), ["hello"], "{reason}");
        away(&mut state);
        let back = attached(&mut state, FIRST);
        assert_eq!(
            sent(&back),
            [(FIRST.to_owned(), "hello".to_owned(), id.clone())]
        );
        answer(&mut state, &id, ExecuteOutcome::Sent);
        assert!(waiting(&state).is_empty());
        assert_eq!(user_cells(&state, "hello"), 1, "{reason}: drawn once");
    }
}

#[test]
fn a_prompt_without_a_receipt_waits_and_asks_with_its_own_id() {
    let mut state = window();
    let id = sent(&typed(&mut state, "hello")).remove(0).2;
    away(&mut state);
    let effects = answer(&mut state, &id, ExecuteOutcome::OutcomeUnknown);
    assert_no_refusal(&effects);
    assert!(state.draft.is_empty(), "it may have run");
    assert_eq!(waiting(&state), ["hello"]);

    // Esc cannot take back what may have run.
    assert!(!state.view().waiting.rows[0].can_go_back);
    let effects = esc(&mut state);
    assert!(state.draft.is_empty());
    assert!(lines(&effects).contains("cannot be taken back"));
    assert_eq!(waiting(&state), ["hello"]);

    let back = attached(&mut state, FIRST);
    assert_eq!(sent(&back)[0].2, id);
    answer(&mut state, &id, ExecuteOutcome::Sent);
    assert!(waiting(&state).is_empty());
}

#[test]
fn a_queue_row_with_its_id_settles_a_prompt_without_a_receipt() {
    let mut state = window();
    let id = sent(&typed(&mut state, "hello")).remove(0).2;
    away(&mut state);
    answer(&mut state, &id, ExecuteOutcome::OutcomeUnknown);
    connected(&mut state, 2);
    let row = json!({
        "admission_id": "adm-1", "input_id": id, "status": "queued", "text": "hello",
        "sequence": 1, "authority_epoch": 1, "execution_generation": 1, "outcome": null,
        "ref": {"profile_id": "fixture", "session_id": FIRST}, "controls": ["steer", "replace"],
    });
    let opened = OpenedSession::from_snapshot(snapshot(FIRST, vec![row]));
    let effects = update(&mut state, AppMessage::Recovered(Ok(opened)));
    assert!(sent(&effects).is_empty(), "Hermes has it: {effects:?}");
    assert!(waiting(&state).is_empty());
}

#[test]
fn a_session_read_again_after_a_restart_gets_its_prompt_and_draws_it_once() {
    let mut state = window();
    let id = sent(&typed(&mut state, "hello")).remove(0).2;
    away(&mut state);
    answer(&mut state, &id, refused("not_connected"));
    typed(&mut state, "and then");
    connected(&mut state, 2);
    let opened = OpenedSession::from_snapshot(snapshot(FIRST, Vec::new()));
    let effects = update(&mut state, AppMessage::Recovered(Ok(opened)));
    assert_eq!(
        sent(&effects),
        [(FIRST.to_owned(), "hello".to_owned(), id.clone())]
    );
    assert!(!lines(&effects).contains("Transcript refreshed"));
    let effects = answer(&mut state, &id, ExecuteOutcome::Sent);
    assert_eq!(texts(&effects), ["and then"]);
    assert_eq!(user_cells(&state, "hello"), 1);
}

/// Hermes refuses a prompt from a connection that is not attached to the session yet.
#[test]
fn a_prompt_typed_before_the_session_is_attached_again_waits_for_that() {
    let mut state = window();
    away(&mut state);
    connected(&mut state, 2);
    assert!(sent(&typed(&mut state, "too early")).is_empty());
    assert_eq!(waiting(&state), ["too early"]);
    let back = update(
        &mut state,
        AppMessage::Link(LinkEvent::Reattached {
            session_id: FIRST.to_owned(),
            subscription_id: "sub-2".to_owned(),
        }),
    );
    assert_eq!(texts(&back), ["too early"]);
    let id = sent(&back).remove(0).2;
    answer(&mut state, &id, ExecuteOutcome::Sent);
    // From now on a prompt leaves at once.
    assert_eq!(texts(&typed(&mut state, "and now")), ["and now"]);
}

#[test]
fn a_prompt_that_cannot_go_back_does_not_hide_the_queue() {
    let mut state = window();
    let row = json!({
        "admission_id": "adm-1", "input_id": "theirs-1", "status": "queued", "text": "theirs",
        "sequence": 1, "authority_epoch": 1, "execution_generation": 1, "outcome": null,
        "ref": {"profile_id": "fixture", "session_id": FIRST}, "controls": ["steer", "replace"],
    });
    let opened = OpenedSession::from_snapshot(snapshot(FIRST, vec![row]));
    update(
        &mut state,
        AppMessage::Opened {
            opened,
            notice: None,
        },
    );
    let id = sent(&typed(&mut state, "mine")).remove(0).2;
    answer(&mut state, &id, ExecuteOutcome::OutcomeUnknown);
    let select = UserAction::Queue(QueueIntent::EnterSelection);
    let effects = update(&mut state, AppMessage::User(select));
    assert!(!lines(&effects).contains("cannot be taken back"));
    let queue = state.opened.as_ref().expect("open").state.queue.view(false);
    assert!(queue.selected.is_some());
}

#[test]
fn ten_prompts_wait_and_the_next_one_stays_in_the_composer() {
    let mut state = window();
    away(&mut state);
    for number in 0..10 {
        typed(&mut state, &format!("prompt {number}"));
    }
    assert!(state.draft.is_empty());
    let effects = typed(&mut state, "one too many");
    assert_eq!(waiting(&state).len(), 10);
    assert_eq!(state.draft, "one too many");
    assert!(lines(&effects).contains("Ten prompts already wait"));
}

#[test]
fn a_prompt_goes_to_the_session_it_was_typed_for() {
    let mut state = window();
    away(&mut state);
    typed(&mut state, "for the first");
    open(&mut state, SECOND);
    assert!(waiting(&state).is_empty(), "it belongs to the other one");
    assert_eq!(state.view().waiting.elsewhere, 1);
    // An open session proves a connection. It breaks once more.
    away(&mut state);
    typed(&mut state, "for the second");

    let mut gone = attached(&mut state, SECOND);
    gone.extend(update(
        &mut state,
        AppMessage::Link(LinkEvent::Reattached {
            session_id: FIRST.to_owned(),
            subscription_id: "sub-3".to_owned(),
        }),
    ));
    let pairs: BTreeSet<(String, String)> = sent(&gone)
        .into_iter()
        .map(|(session, text, _)| (session, text))
        .collect();
    assert_eq!(
        pairs,
        BTreeSet::from([
            (FIRST.to_owned(), "for the first".to_owned()),
            (SECOND.to_owned(), "for the second".to_owned()),
        ])
    );
    assert_eq!(user_cells(&state, "for the first"), 0);
}

#[test]
fn a_prompt_whose_session_is_gone_comes_back_with_one_line() {
    let mut state = window();
    away(&mut state);
    typed(&mut state, "for the first");
    open(&mut state, SECOND);
    connected(&mut state, 2);
    let effects = update(
        &mut state,
        AppMessage::Link(LinkEvent::SessionGone {
            session_id: FIRST.to_owned(),
        }),
    );
    assert!(sent(&effects).is_empty());
    assert_eq!(state.draft, "for the first");
    let shown = lines(&effects);
    assert_eq!(
        shown.matches("cannot be opened any more").count(),
        1,
        "{shown}"
    );
    assert_eq!(state.view().waiting.elsewhere, 0);
}

#[test]
fn a_session_in_front_that_hermes_does_not_know_any_more_gives_its_prompt_back() {
    let mut state = window();
    away(&mut state);
    typed(&mut state, "hello");
    connected(&mut state, 2);
    let effects = update(&mut state, AppMessage::Recovered(Err(OpenError::NotFound)));
    assert!(sent(&effects).is_empty());
    assert_eq!(state.draft, "hello");
    assert!(waiting(&state).is_empty());
}

#[test]
fn esc_takes_back_the_newest_and_it_is_never_sent() {
    let mut state = window();
    away(&mut state);
    typed(&mut state, "older");
    typed(&mut state, "newer");
    esc(&mut state);
    assert_eq!(state.draft, "newer");
    assert_eq!(waiting(&state), ["older"]);

    // A draft is not overwritten.
    let effects = esc(&mut state);
    assert_eq!(state.draft, "newer");
    assert_eq!(waiting(&state), ["older"]);
    assert!(lines(&effects).contains("Your draft stays"));

    // The key of the queue takes the next one.
    state.draft.clear();
    let intent = UserAction::Queue(QueueIntent::EnterSelection);
    update(&mut state, AppMessage::User(intent));
    assert_eq!(state.draft, "older");
    assert!(waiting(&state).is_empty());
    let back = attached(&mut state, FIRST);
    assert!(sent(&back).is_empty(), "taken back is never sent");
}

#[test]
fn after_two_minutes_the_prompts_come_back_in_typed_order() {
    let mut state = window();
    away(&mut state);
    at(&mut state, 1_000);
    typed(&mut state, "first");
    typed(&mut state, "second");
    at(&mut state, 61_000);
    typed(&mut state, "third");
    assert!(sent(&at(&mut state, 120_999)).is_empty());
    assert_eq!(waiting(&state).len(), 3);
    let effects = at(&mut state, 121_000);
    assert_eq!(state.draft, "first\n\nsecond");
    assert_eq!(lines(&effects).matches(BACK).count(), 1);
    assert_eq!(waiting(&state), ["third"], "each has its own two minutes");

    // Nobody touched what came back, so the next one goes below it.
    let effects = at(&mut state, 181_000);
    assert_eq!(state.draft, "first\n\nsecond\n\nthird");
    assert!(recorded(&effects).is_empty());
    assert_eq!(lines(&effects).matches(BACK).count(), 1);
    assert!(sent(&attached(&mut state, FIRST)).is_empty());
}

#[test]
fn a_prompt_that_comes_back_does_not_touch_a_draft_that_the_person_changed() {
    let mut state = window();
    away(&mut state);
    at(&mut state, 1_000);
    typed(&mut state, "first");
    at(&mut state, 4_000);
    typed(&mut state, "second");
    at(&mut state, 121_000);
    assert_eq!(state.draft, "first");
    state.draft.push('!');
    let effects = at(&mut state, 124_000);
    assert_eq!(state.draft, "first!");
    assert_eq!(recorded(&effects), ["second"]);
    let shown = lines(&effects);
    assert!(
        shown.contains("Your draft stays") && shown.contains("Up"),
        "{shown}"
    );

    // One that Esc took back is the person's own draft too.
    let mut state = window();
    away(&mut state);
    at(&mut state, 1_000);
    typed(&mut state, "first");
    typed(&mut state, "second");
    esc(&mut state);
    let effects = at(&mut state, 121_000);
    assert_eq!(state.draft, "second");
    assert_eq!(recorded(&effects), ["first"]);
}

#[test]
fn a_prompt_that_may_have_run_goes_only_into_the_history() {
    let mut state = window();
    let id = sent(&typed(&mut state, "hello")).remove(0).2;
    away(&mut state);
    answer(&mut state, &id, ExecuteOutcome::OutcomeUnknown);
    let effects = at(&mut state, 130_000);
    assert!(state.draft.is_empty());
    assert_eq!(recorded(&effects), ["hello"]);
    assert!(lines(&effects).contains("may have run"));
    assert!(sent(&attached(&mut state, FIRST)).is_empty());
}

#[test]
fn a_draining_hermes_is_asked_every_ten_seconds() {
    let mut state = window();
    let id = sent(&typed(&mut state, "hello")).remove(0).2;
    at(&mut state, 1_000);
    answer(&mut state, &id, refused("runtime_draining"));
    assert!(sent(&at(&mut state, 10_900)).is_empty());
    let again = at(&mut state, 11_000);
    assert_eq!(sent(&again)[0].2, id);
    assert!(
        sent(&at(&mut state, 30_000)).is_empty(),
        "one call at a time"
    );
    answer(&mut state, &id, refused("runtime_draining"));
    assert_eq!(sent(&at(&mut state, 40_000))[0].2, id);
    answer(&mut state, &id, ExecuteOutcome::Sent);
    assert!(waiting(&state).is_empty());
}

#[test]
fn another_refusal_of_a_waiting_prompt_is_shown_as_today() {
    let mut state = window();
    away(&mut state);
    typed(&mut state, "hello");
    let id = sent(&attached(&mut state, FIRST)).remove(0).2;
    let effects = answer(&mut state, &id, refused("permission_denied"));
    assert!(lines(&effects).contains("Hermes refused the prompt (permission_denied)"));
    assert_eq!(state.draft, "hello");
    assert!(waiting(&state).is_empty());
}

#[test]
fn at_the_end_the_waiting_prompts_go_into_the_history() {
    let mut state = window();
    away(&mut state);
    typed(&mut state, "first");
    typed(&mut state, "second");
    let effects = update(&mut state, AppMessage::User(UserAction::Quit));
    assert_eq!(recorded(&effects), ["first", "second"]);
}

/// The words are those that `describe_error` makes of a call that found no connection, and of
/// the refusal of a gateway that is stopping.
#[test]
fn a_command_that_did_not_run_is_back_in_an_empty_composer_and_not_repeated() {
    let draining = ErrorView::Rpc {
        code: 4001,
        message: "runtime_draining".to_owned(),
        reason: Some("runtime_draining".to_owned()),
        field: None,
        detail: None,
    };
    let line = parse_slash_line("/title The harbor").expect("a command");
    for error in [ErrorView::NotConnected, draining] {
        let mut state = window();
        away(&mut state);
        let outcome = describe_error(&line, &error, None);
        let done = AppMessage::CommandDone {
            typed: "/title The harbor".to_owned(),
            outcome: outcome.clone(),
        };
        update(&mut state, done);
        let cells = format!("{:?}", state.opened.as_ref().expect("open").state.cells());
        assert!(cells.contains("did not run"), "{cells}");
        assert_eq!(state.draft, "/title The harbor");
        let is_command = |effect: &AppEffect| matches!(effect, AppEffect::RunCommand { .. });
        assert!(!attached(&mut state, FIRST).iter().any(is_command));

        // Something else that stands there stays.
        state.draft = "a new thought".to_owned();
        let done = AppMessage::CommandDone {
            typed: "/title The harbor".to_owned(),
            outcome,
        };
        update(&mut state, done);
        assert_eq!(state.draft, "a new thought");
    }
}

/// In the last moments before a stop Hermes can answer `queued` and later call a prompt
/// completed that is nowhere in the conversation. The same answer comes for one that ran and was
/// then undone, so this answer alone gives nothing back, and Talaria never sends such a prompt
/// again by itself. `prompt_lost.rs` has what its receipt adds.
#[test]
fn a_prompt_that_hermes_calls_completed_is_not_sent_a_third_time() {
    let mut state = window();
    let id = sent(&typed(&mut state, "hello")).remove(0).2;
    away(&mut state);
    answer(&mut state, &id, ExecuteOutcome::OutcomeUnknown);
    connected(&mut state, 2);
    let opened = OpenedSession::from_snapshot(snapshot(FIRST, Vec::new()));
    let asked = update(&mut state, AppMessage::Recovered(Ok(opened)));
    assert_eq!(sent(&asked)[0].2, id);
    // Any receipt is an answer, also `terminal` and `completed`.
    let effects = answer(&mut state, &id, ExecuteOutcome::Sent);
    assert!(sent(&effects).is_empty());
    assert!(waiting(&state).is_empty());
    assert!(state.draft.is_empty());
    away(&mut state);
    assert!(sent(&attached(&mut state, FIRST)).is_empty());
    assert!(sent(&at(&mut state, 300_000)).is_empty());
}

/// The names of Hermes for a new session, which Talaria carries out itself.
fn names_of_a_new_session() -> CommandCatalog {
    let result: CatalogResult = serde_json::from_value(json!({
        "pairs": [], "canon": {"/new": "/new", "/reset": "/new"},
        "categories": [{"name": "Session", "pairs": [["/new", "Start a new session"]]}],
        "commands": {
            "/new": {"argument_mode": "text", "desktop": null, "slash_exec": false},
            "/reset": {"argument_mode": "text", "desktop": null, "slash_exec": false},
        },
        "skills": {}
    }))
    .expect("the catalogue decodes");
    CommandCatalog::from_result(&result)
}

#[test]
fn during_a_turn_the_answer_names_the_command_that_was_typed() {
    for command in ["/new", "/reset", "/clear"] {
        let mut state = window();
        state.commands.catalog = Some(names_of_a_new_session());
        let mut running = snapshot(FIRST, Vec::new());
        running.running = true;
        let opened = OpenedSession::from_snapshot(running);
        let notice = None;
        update(&mut state, AppMessage::Opened { opened, notice });
        let effects = typed(&mut state, command);
        assert_eq!(
            lines(&effects).trim(),
            format!("Finish or interrupt the current turn before {command}.")
        );
    }
}

#[test]
fn a_new_session_starts_with_hermess_name_for_it_too() {
    let mut state = window();
    let result: CatalogResult = serde_json::from_value(json!({
        "pairs": [], "canon": {"/new": "/new"},
        "categories": [{"name": "Session", "pairs": [["/new", "Start a new session"]]}],
        "commands": {"/new": {"argument_mode": "text", "desktop": null, "slash_exec": false}},
        "skills": {}
    }))
    .expect("the catalogue decodes");
    let plain = typed(&mut state, "/clear");
    let mut state = window();
    state.commands.catalog = Some(CommandCatalog::from_result(&result));
    let hermes = typed(&mut state, "/new");
    assert_eq!(format!("{hermes:?}"), format!("{plain:?}"));
}

#[test]
fn an_alias_of_a_command_that_talaria_runs_is_that_command() {
    let result: CatalogResult = serde_json::from_value(json!({
        "pairs": [], "canon": {"/branch": "/branch", "/fork": "/branch"},
        "categories": [{"name": "Session", "pairs": [["/branch", "Branch the session"]]}],
        "commands": {"/branch": {"slash_exec": false}, "/fork": {"slash_exec": false}},
        "skills": {}
    }))
    .expect("the catalogue decodes");
    let mut state = window();
    let plain = typed(&mut state, "/branch The harbor");
    let mut state = window();
    state.commands.catalog = Some(CommandCatalog::from_result(&result));
    let alias = typed(&mut state, "/fork The harbor");
    assert_eq!(format!("{alias:?}"), format!("{plain:?}"));
}

#[test]
fn a_command_of_talaria_that_needs_hermes_does_not_start_while_hermes_is_away() {
    for command in [
        "/undo",
        "/undo 2",
        "/branch The harbor",
        "/bg look",
        "/effort high",
    ] {
        let mut state = window();
        away(&mut state);
        let effects = typed(&mut state, command);
        assert_eq!(state.draft, command);
        assert_eq!(
            lines(&effects).matches("did not run").count(),
            1,
            "{command}"
        );
        let only_words = |effect: &AppEffect| {
            matches!(
                effect,
                AppEffect::CommitLines(_) | AppEffect::LoadDraft(_) | AppEffect::Redraw
            )
        };
        assert!(effects.iter().all(only_words), "{command}: {effects:?}");
        // It is not sent by itself later.
        let back = attached(&mut state, FIRST);
        assert!(
            back.iter()
                .all(|effect| !matches!(effect, AppEffect::Rewind { .. }))
        );
        assert_eq!(state.draft, command);
    }
    // What needs no connection works.
    let mut state = window();
    away(&mut state);
    let effects = typed(&mut state, "/thinking full");
    assert!(!lines(&effects).contains("did not run"));
    assert!(state.draft.is_empty());
}

#[test]
fn a_command_that_works_without_this_connection_still_starts() {
    // A switch opens a connection of its own, so it can be the way out.
    let mut state = window();
    away(&mut state);
    let effects = typed(&mut state, "/resume another-session");
    assert!((effects.iter()).any(|effect| matches!(effect, AppEffect::Switch { .. })));
    // These show what this window knows, or their own page.
    for command in ["/permissions log", "/permissions rules", "/permissions"] {
        let mut state = window();
        away(&mut state);
        let effects = typed(&mut state, command);
        assert!(!lines(&effects).contains("did not run"), "{command}");
        assert!(state.draft.is_empty(), "{command}");
    }
    let mut state = window();
    away(&mut state);
    typed(&mut state, "/permissions smart");
    assert_eq!(state.draft, "/permissions smart");
}
