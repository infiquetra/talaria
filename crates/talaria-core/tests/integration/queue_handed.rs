//! Hermes takes a steer as long as a turn runs. The agent gets it with the result of a tool, or in
//! a request that Hermes adds behind the last answer. Words that no request carried come back,
//! once, and Talaria never sends them by itself.

use crate::events;
use crate::snapshot_json;

use events::{EPOCH, SESSION, ev, session_event};
use hermes_contract::schemas::CanonicalCorrectionResult;
use serde_json::{Value, json};
use talaria_core::session::{Cell, Event, SessionId, SessionState, update};
use talaria_core::side::carry_over;

const WORDS: &str = "use the other branch";

fn running() -> SessionState {
    let mut state = SessionState::empty(SessionId::new(SESSION));
    feed(&mut state, 1, "message.start", json!({}));
    state
}

fn feed(state: &mut SessionState, seq: u64, name: &str, payload: Value) {
    let effects = update(state, ev(seq, name, payload));
    assert!(effects.is_empty(), "nothing is sent by itself: {effects:?}");
}

fn hand_over(state: &mut SessionState, text: &str) {
    let ack = json!({
        "status": "queued", "text": text, "execution_generation": 1, "authority_epoch": 1,
        "submission_id": format!("id of {text}"),
    });
    let ack: CanonicalCorrectionResult = CanonicalCorrectionResult::CorrectionAck(
        serde_json::from_value(ack).expect("an answer to a steer"),
    );
    assert!(update(state, Event::SteerResult(ack)).is_empty());
}

fn tool(state: &mut SessionState, seq: u64, name: &str) {
    feed(
        state,
        seq,
        name,
        json!({"tool_id": "t1", "name": "terminal", "context": "make"}),
    );
}

fn says(state: &SessionState, part: &str) -> usize {
    let says = |cell: &&Cell| matches!(cell, Cell::Notice(notice) if notice.text.contains(part));
    state.cells().iter().filter(says).count()
}

#[test]
fn words_for_the_last_answer_come_back_once() {
    let mut state = running();
    feed(
        &mut state,
        2,
        "message.delta",
        json!({"text": "The answer"}),
    );
    hand_over(&mut state, WORDS);
    assert!(state.queue.handed.is_waiting());
    feed(&mut state, 3, "message.delta", json!({"text": " is 42."}));
    assert!(state.queue.handed.is_waiting(), "the same answer goes on");
    assert!(state.queue.take_returned().is_empty());
    feed(
        &mut state,
        4,
        "message.complete",
        json!({"text": "The answer is 42.", "status": "complete"}),
    );
    assert_eq!(state.queue.take_returned(), [WORDS]);
    assert!(state.queue.take_returned().is_empty(), "only once");
    assert_eq!(says(&state, "did not read your steer"), 1);
    let last = state
        .cells()
        .iter()
        .rposition(|cell| matches!(cell, Cell::Assistant(_)));
    let notice = state.cells().iter().position(
        |cell| matches!(cell, Cell::Notice(notice) if notice.text.contains("did not read")),
    );
    assert!(notice > last, "the sentence stands below the answer");
}

/// The events of stock Hermes v1.1.1 for a steer during the last answer: it ends the answer, makes
/// one more request with the words, and only then ends the turn. Words that came back here would
/// be sent twice.
#[test]
fn a_request_that_hermes_adds_behind_the_answer_has_the_words() {
    let mut state = running();
    feed(&mut state, 2, "agent.step", json!({"iteration": 1}));
    feed(
        &mut state,
        3,
        "message.delta",
        json!({"text": "The answer"}),
    );
    hand_over(&mut state, WORDS);
    feed(&mut state, 4, "message.delta", json!({"text": " is 42."}));
    feed(
        &mut state,
        5,
        "message.interim",
        json!({"already_streamed": true, "segment": 0, "text": ""}),
    );
    assert!(state.queue.handed.is_waiting());
    feed(&mut state, 6, "agent.step", json!({"iteration": 1}));
    assert!(!state.queue.handed.is_waiting(), "another step");
    feed(
        &mut state,
        7,
        "message.delta",
        json!({"segment": 1, "text": "As you say."}),
    );
    assert!(!state.queue.handed.is_open(), "read");
    feed(
        &mut state,
        8,
        "message.complete",
        json!({"text": "As you say.", "status": "complete"}),
    );
    assert!(state.queue.take_returned().is_empty());
    assert_eq!(says(&state, "did not read"), 0);
    let answers: Vec<&str> = state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::Assistant(answer) => Some(answer.text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(answers, ["The answer", " is 42.", "As you say."]);
}

/// Hermes builds the agent for a while before a turn makes its first request. Words from that
/// time are not in it.
#[test]
fn the_first_request_of_a_turn_does_not_carry_earlier_words() {
    let mut state = running();
    hand_over(&mut state, WORDS);
    feed(&mut state, 2, "agent.step", json!({"iteration": 1}));
    assert!(state.queue.handed.is_waiting());
    feed(&mut state, 3, "message.delta", json!({"text": "Done."}));
    feed(
        &mut state,
        4,
        "message.complete",
        json!({"text": "Done.", "status": "interrupted"}),
    );
    assert_eq!(state.queue.take_returned(), [WORDS]);
}

/// The request was on its way before the words came. Its first text says nothing about them.
#[test]
fn the_first_text_of_a_request_on_its_way_is_no_step() {
    let mut state = running();
    hand_over(&mut state, WORDS);
    feed(
        &mut state,
        2,
        "reasoning.delta",
        json!({"text": "Thinking"}),
    );
    feed(&mut state, 3, "message.delta", json!({"text": "Done."}));
    feed(
        &mut state,
        4,
        "message.complete",
        json!({"text": "Done.", "status": "complete"}),
    );
    assert_eq!(state.queue.take_returned(), [WORDS]);
}

#[test]
fn a_tool_and_what_follows_it_take_the_words_along() {
    let mut state = running();
    hand_over(&mut state, WORDS);
    tool(&mut state, 2, "tool.start");
    assert!(!state.queue.handed.is_waiting(), "another step");
    assert!(state.queue.handed.is_open());
    tool(&mut state, 3, "tool.complete");
    feed(
        &mut state,
        4,
        "message.delta",
        json!({"text": "As you say."}),
    );
    assert!(!state.queue.handed.is_open());
    // What happens to the turn from here on no longer matters.
    feed(
        &mut state,
        5,
        "message.complete",
        json!({"text": "", "status": "error", "error": "x"}),
    );
    assert!(state.queue.take_returned().is_empty());
}

#[test]
fn words_during_a_tool_are_read_after_it() {
    let mut state = running();
    tool(&mut state, 2, "tool.start");
    hand_over(&mut state, WORDS);
    assert!(state.queue.handed.is_waiting());
    tool(&mut state, 3, "tool.complete");
    assert!(!state.queue.handed.is_waiting());
    feed(
        &mut state,
        4,
        "message.complete",
        json!({"text": "ok", "status": "complete"}),
    );
    assert!(state.queue.take_returned().is_empty());
}

#[test]
fn a_stop_or_a_failure_during_the_tool_gives_the_words_back() {
    for status in ["interrupted", "error"] {
        let mut state = running();
        hand_over(&mut state, WORDS);
        tool(&mut state, 2, "tool.start");
        tool(&mut state, 3, "tool.complete");
        feed(
            &mut state,
            4,
            "message.complete",
            json!({"text": "", "status": status}),
        );
        assert_eq!(state.queue.take_returned(), [WORDS], "{status}");
    }
    let mut state = running();
    hand_over(&mut state, WORDS);
    update(&mut state, Event::Interrupt);
    // Hermes answers a stop with an ordinary end when the last text was complete.
    feed(
        &mut state,
        2,
        "message.complete",
        json!({"text": "ok", "status": "complete"}),
    );
    assert_eq!(state.queue.take_returned(), [WORDS]);
}

#[test]
fn several_words_come_back_as_one_text_in_their_order() {
    let mut state = running();
    hand_over(&mut state, "first");
    hand_over(&mut state, "second\nline");
    feed(
        &mut state,
        2,
        "message.complete",
        json!({"text": "ok", "status": "complete"}),
    );
    assert_eq!(state.queue.take_returned(), ["first\nsecond\nline"]);
}

/// The answer of Hermes can come after the end of the turn it took the words for.
#[test]
fn an_answer_after_the_end_gives_the_words_back_at_once() {
    let mut state = running();
    feed(
        &mut state,
        2,
        "message.complete",
        json!({"text": "ok", "status": "complete"}),
    );
    hand_over(&mut state, WORDS);
    assert_eq!(state.queue.take_returned(), [WORDS]);
}

/// The end was never seen: the next turn started.
#[test]
fn a_later_turn_ends_the_wait() {
    let mut state = running();
    hand_over(&mut state, WORDS);
    let start = json!({
        "type": "message.start", "session_id": SESSION, "replay_epoch": EPOCH, "seq": 9,
        "execution_generation": 2, "authority_epoch": 1, "payload": {},
    });
    update(&mut state, session_event(SESSION, start));
    assert_eq!(state.queue.take_returned(), [WORDS]);
}

/// With a goal at work Hermes stops the request, pauses the goal and starts again with the words.
#[test]
fn a_goal_that_yields_takes_the_words_along() {
    let goal = |status: &str| json!({"control": {"goal": {"status": status}}});
    for (before, returned) in [("active", vec![]), ("paused", vec![WORDS.to_owned()])] {
        let mut state = running();
        feed(&mut state, 2, "session.control.update", goal(before));
        hand_over(&mut state, WORDS);
        feed(&mut state, 3, "session.control.update", goal("paused"));
        feed(
            &mut state,
            4,
            "message.delta",
            json!({"text": "As you say."}),
        );
        feed(
            &mut state,
            5,
            "message.complete",
            json!({"text": "As you say.", "status": "complete"}),
        );
        assert_eq!(state.queue.take_returned(), returned, "{before}");
    }
}

fn snapshot(running: bool, generation: i64, rows: Value) -> SessionState {
    let mut value = snapshot_json::base(SESSION);
    value["running"] = json!(running);
    value["execution_generation"] = json!(generation);
    value["messages"] = rows;
    value["display_messages"] = Value::Null;
    SessionState::from_snapshot(snapshot_json::snapshot(value))
}

/// A new view of the session tells by the stored row whether the words were read.
#[test]
fn a_new_view_settles_what_the_old_one_waited_for() {
    let row = |id: &str, text: &str| {
        json!([{
            "role": "user", "display_kind": "steer", "display_metadata": {"submission_id": id},
            "text": format!("[OUT-OF-BAND USER MESSAGE from the user]\n{text}\n[/OUT-OF-BAND USER MESSAGE]"),
        }])
    };
    let read = row(&format!("id of {WORDS}"), WORDS);
    let other = row("another id", WORDS);
    for (name, mut new, waits, returned) in [
        ("read", snapshot(true, 1, read.clone()), false, vec![]),
        ("read and over", snapshot(false, 1, read), false, vec![]),
        ("still running", snapshot(true, 1, json!([])), true, vec![]),
        ("over", snapshot(false, 1, json!([])), false, vec![WORDS]),
        (
            "the next turn",
            snapshot(true, 2, json!([])),
            false,
            vec![WORDS],
        ),
        (
            "the same words of another time",
            snapshot(false, 1, other),
            false,
            vec![WORDS],
        ),
    ] {
        let mut old = running();
        hand_over(&mut old, WORDS);
        carry_over(&mut old, &mut new);
        assert_eq!(new.queue.handed.is_waiting(), waits, "{name}");
        assert_eq!(new.queue.take_returned(), returned, "{name}");
    }
}
