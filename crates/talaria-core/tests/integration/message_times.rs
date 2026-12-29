//! When each prompt and each reply was said: live, after the session was read again, and after
//! a new opening.

use crate::events::{SESSION, ev, ev_gen};
use crate::snapshot_json;

use serde_json::{Value, json};
use talaria_core::session::reducer::restore_submit;
use talaria_core::session::{Cell, Event, SessionId, SessionState, update};

/// 2026-12-29 12:00:00 UTC, in seconds.
const NOON: i64 = 1_798_545_600;

fn ms(seconds: i64) -> i64 {
    seconds * 1000
}

/// Every prompt and reply with its time.
fn said(state: &SessionState) -> Vec<(String, Option<i64>)> {
    state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::User(cell) => Some((cell.text.clone(), state.times().at(cell.id))),
            Cell::Assistant(cell) => Some((cell.text.clone(), state.times().at(cell.id))),
            _ => None,
        })
        .collect()
}

fn one(text: &str, at: Option<i64>) -> (String, Option<i64>) {
    (text.to_owned(), at)
}

/// A live event that arrives at `at` seconds.
fn live(state: &mut SessionState, at: i64, event: Event) {
    state.observe_wall(Some(ms(at)));
    let _ = update(state, event);
}

fn submit(text: &str) -> Event {
    Event::Submit {
        text: text.to_owned(),
        display: text.to_owned(),
        submission_id: format!("submit-{text}"),
        attachments: Vec::new(),
    }
}

fn opened(rows: Value, running: bool) -> SessionState {
    let mut value = snapshot_json::base(SESSION);
    value["display_messages"] = rows;
    value["running"] = json!(running);
    SessionState::from_snapshot(snapshot_json::snapshot(value))
}

fn row(role: &str, text: &str, at: impl Into<Value>) -> Value {
    json!({"role": role, "text": text, "timestamp": at.into()})
}

/// A turn from `at`: the prompt, the reply 2 seconds later, its end 90 seconds after that.
fn turn(state: &mut SessionState, seq: &mut u64, at: i64, prompt: &str, reply: &str) {
    let mut next = |name: &str, payload: Value| {
        *seq += 1;
        ev(*seq, name, payload)
    };
    live(state, at, submit(prompt));
    live(state, at + 1, next("message.start", json!({})));
    let (first, rest) = reply.split_at(1);
    live(state, at + 2, next("message.delta", json!({"text": first})));
    live(state, at + 60, next("message.delta", json!({"text": rest})));
    live(
        state,
        at + 92,
        next(
            "message.complete",
            json!({"text": reply, "status": "complete"}),
        ),
    );
}

#[test]
fn a_live_prompt_and_a_live_reply_keep_the_time_they_began() {
    let mut state = SessionState::empty(SessionId::new(SESSION));
    turn(&mut state, &mut 0, NOON, "first", "answer");
    assert_eq!(
        said(&state),
        [
            one("first", Some(ms(NOON))),
            one("answer", Some(ms(NOON + 2)))
        ]
    );
}

#[test]
fn an_event_without_a_wall_clock_gives_no_time_and_never_uses_an_earlier_one() {
    let mut state = SessionState::empty(SessionId::new(SESSION));
    live(&mut state, NOON, ev(1, "message.start", json!({})));
    let _ = update(
        &mut state,
        ev(2, "message.delta", json!({"text": "replayed"})),
    );
    live(
        &mut state,
        NOON + 9,
        ev(3, "message.delta", json!({"text": " and live"})),
    );
    assert_eq!(said(&state), [one("replayed and live", None)]);
}

#[test]
fn a_prompt_that_waits_behind_a_turn_shows_when_its_own_turn_starts() {
    let mut state = SessionState::empty(SessionId::new(SESSION));
    live(&mut state, NOON, submit("first"));
    live(&mut state, NOON, ev(1, "message.start", json!({})));
    live(&mut state, NOON + 5, submit("second"));
    live(
        &mut state,
        NOON + 60,
        ev(
            2,
            "message.complete",
            json!({"text": "one", "status": "complete"}),
        ),
    );
    live(
        &mut state,
        NOON + 61,
        ev_gen(3, 2, "message.start", json!({})),
    );
    assert_eq!(
        said(&state),
        [
            one("first", Some(ms(NOON))),
            one("one", Some(ms(NOON + 60))),
            one("second", Some(ms(NOON + 61)))
        ]
    );
}

#[test]
fn an_opened_session_shows_what_hermes_stored_and_nothing_impossible() {
    let state = opened(
        json!([
            row("user", "whole", NOON),
            row("assistant", "part", NOON as f64 + 0.25),
            {"role": "user", "text": "absent"},
            row("assistant", "null", Value::Null),
            row("user", "words", "2026-12-29T12:00:00Z"),
            row("assistant", "digits", "1798545600"),
            row("user", "flag", true),
            row("assistant", "list", json!([NOON])),
            row("user", "before", -5.5),
            row("assistant", "zero", 0),
            row("user", "milliseconds", ms(NOON)),
            row("assistant", "huge", 1e300),
            row("user", "last", NOON + 9),
        ]),
        false,
    );
    assert_eq!(
        said(&state),
        [
            one("whole", Some(ms(NOON))),
            one("part", Some(ms(NOON) + 250)),
            one("absent", None),
            one("null", None),
            one("words", None),
            one("digits", None),
            one("flag", None),
            one("list", None),
            one("before", None),
            one("zero", None),
            one("milliseconds", None),
            one("huge", None),
            one("last", Some(ms(NOON + 9))),
        ]
    );
}

#[test]
fn a_time_that_has_not_come_yet_is_forgotten() {
    let mut state = opened(
        json!([
            row("user", "now", NOON),
            row("assistant", "tomorrow", NOON + 86_400)
        ]),
        false,
    );
    state.forget_times_after(ms(NOON + 3600));
    assert_eq!(
        said(&state),
        [one("now", Some(ms(NOON))), one("tomorrow", None)]
    );
}

#[test]
fn live_times_stay_when_the_session_is_read_again() {
    let mut old = opened(
        json!([
            row("user", "yesterday", NOON - 86_400),
            row("assistant", "earlier", NOON - 86_390),
        ]),
        false,
    );
    let mut seq = 0;
    turn(&mut old, &mut seq, NOON, "yes", "first");
    turn(&mut old, &mut seq, NOON + 200, "yes", "second");
    let stored = json!([
        row("user", "yesterday", NOON - 86_400),
        row("assistant", "earlier", NOON - 86_390),
        row("user", "yes", NOON + 1),
        row("assistant", "first\n", NOON + 92),
        row("user", "yes", NOON + 201),
        row("assistant", "second", NOON + 292),
    ]);
    let expected = [
        one("yesterday", Some(ms(NOON - 86_400))),
        one("earlier", Some(ms(NOON - 86_390))),
        one("yes", Some(ms(NOON))),
        one("first\n", Some(ms(NOON + 2))),
        one("yes", Some(ms(NOON + 200))),
        one("second", Some(ms(NOON + 202))),
    ];
    let mut fresh = opened(stored.clone(), false);
    fresh.carry_times_from(&old);
    assert_eq!(said(&fresh), expected);
    // Once more: what was learned from Hermes now names each message.
    let mut again = opened(stored.clone(), false);
    again.carry_times_from(&fresh);
    assert_eq!(said(&again), expected);
    // A new opening knows nothing of it.
    assert_eq!(
        said(&opened(stored, false))[3],
        one("first\n", Some(ms(NOON + 92)))
    );
}

#[test]
fn a_rewound_message_never_gives_its_time_to_an_equal_one() {
    let mut old = SessionState::empty(SessionId::new(SESSION));
    let mut seq = 0;
    turn(&mut old, &mut seq, NOON, "yes", "done");
    turn(&mut old, &mut seq, NOON + 200, "yes", "done");
    let mut fresh = opened(
        json!([
            row("user", "yes", NOON + 1),
            row("assistant", "done", NOON + 92)
        ]),
        false,
    );
    fresh.carry_times_from(&old);
    assert_eq!(
        said(&fresh),
        [one("yes", Some(ms(NOON))), one("done", Some(ms(NOON + 2)))]
    );
}

#[test]
fn a_message_of_another_window_shows_what_hermes_stored() {
    let mut old = SessionState::empty(SessionId::new(SESSION));
    turn(&mut old, &mut 0, NOON, "mine", "answer");
    let mut fresh = opened(
        json!([
            row("user", "other", NOON + 300),
            row("assistant", "theirs", NOON + 310)
        ]),
        false,
    );
    fresh.carry_times_from(&old);
    assert_eq!(
        said(&fresh),
        [
            one("other", Some(ms(NOON + 300))),
            one("theirs", Some(ms(NOON + 310)))
        ]
    );
}

#[test]
fn a_reply_and_a_prompt_stored_in_other_words_keep_their_times() {
    let mut old = SessionState::empty(SessionId::new(SESSION));
    let mut seq = 0;
    turn(&mut old, &mut seq, NOON, "same prompt", "shown text");
    turn(&mut old, &mut seq, NOON + 200, "/skill", "same reply");
    let mut fresh = opened(
        json!([
            row("user", "same prompt", NOON + 1),
            row("assistant", "text before a hook changed it", NOON + 92),
            row("user", "the whole skill", NOON + 201),
            row("assistant", "same reply", NOON + 292),
        ]),
        false,
    );
    fresh.carry_times_from(&old);
    let times: Vec<_> = said(&fresh).into_iter().map(|(_, at)| at).collect();
    assert_eq!(
        times,
        [NOON, NOON + 2, NOON + 200, NOON + 202].map(|at| Some(ms(at)))
    );
}

#[test]
fn another_session_gives_no_times() {
    let mut old = SessionState::empty(SessionId::new("local-session-2"));
    old.observe_wall(Some(ms(NOON)));
    let _ = update(&mut old, submit("hello"));
    let mut fresh = opened(json!([{"role": "user", "text": "hello"}]), false);
    fresh.carry_times_from(&old);
    assert_eq!(said(&fresh), [one("hello", None)]);
}

#[test]
fn a_reply_that_is_being_written_keeps_its_beginning_when_the_session_is_read_again() {
    let mut old = SessionState::empty(SessionId::new(SESSION));
    live(&mut old, NOON, submit("go"));
    live(&mut old, NOON + 1, ev(1, "message.start", json!({})));
    live(
        &mut old,
        NOON + 2,
        ev(2, "message.delta", json!({"text": "one "})),
    );

    // Hermes does not store what is still being written.
    let mut fresh = opened(json!([row("user", "go", NOON + 1)]), true);
    fresh.carry_times_from(&old);
    live(
        &mut fresh,
        NOON + 50,
        ev(3, "message.delta", json!({"text": "two"})),
    );
    assert_eq!(
        said(&fresh),
        [one("go", Some(ms(NOON))), one("two", Some(ms(NOON + 2)))]
    );
    // The whole text comes at the end; it began then as well.
    live(
        &mut fresh,
        NOON + 60,
        ev(
            4,
            "message.complete",
            json!({"text": "one two", "status": "complete"}),
        ),
    );
    assert!(
        said(&fresh)[1..]
            .iter()
            .all(|(_, at)| *at == Some(ms(NOON + 2)))
    );

    // It ended while the link was gone: the stored text begins with the shown one.
    let mut ended = opened(
        json!([
            row("user", "go", NOON + 1),
            row("assistant", "one two", NOON + 40)
        ]),
        false,
    );
    ended.carry_times_from(&old);
    assert_eq!(
        said(&ended),
        [
            one("go", Some(ms(NOON))),
            one("one two", Some(ms(NOON + 2)))
        ]
    );
}

#[test]
fn a_reply_under_way_at_the_opening_has_no_time_and_the_next_one_has() {
    let mut state = opened(json!([row("user", "go", NOON)]), true);
    live(
        &mut state,
        NOON + 30,
        ev(1, "message.delta", json!({"text": "tail"})),
    );
    live(
        &mut state,
        NOON + 40,
        ev(2, "tool.start", json!({"tool_id": "t", "name": "terminal"})),
    );
    live(
        &mut state,
        NOON + 50,
        ev(3, "message.delta", json!({"text": "next"})),
    );
    assert_eq!(
        said(&state),
        [
            one("go", Some(ms(NOON))),
            one("tail", None),
            one("next", Some(ms(NOON + 50)))
        ]
    );
}

#[test]
fn a_prompt_that_hermes_does_not_have_yet_keeps_its_time() {
    let mut old = SessionState::empty(SessionId::new(SESSION));
    turn(&mut old, &mut 0, NOON, "first", "answer");
    live(&mut old, NOON + 500, submit("waits"));
    let mut fresh = opened(
        json!([
            row("user", "first", NOON + 1),
            row("assistant", "answer", NOON + 92)
        ]),
        false,
    );
    restore_submit(&mut fresh, "waits", "waits", "submit-waits", &[]);
    fresh.carry_times_from(&old);
    assert_eq!(said(&fresh)[2], one("waits", Some(ms(NOON + 500))));
}

#[test]
fn a_long_session_is_compared_quickly() {
    let mut old = SessionState::empty(SessionId::new(SESSION));
    let mut rows = Vec::new();
    let mut seq = 0;
    for number in 0..1_500_i64 {
        let at = NOON + number * 100;
        turn(&mut old, &mut seq, at, "yes", "done");
        rows.push(row("user", "yes", at + 1));
        rows.push(row("assistant", "done", at + 92));
    }
    let mut fresh = opened(Value::Array(rows), false);
    let started = std::time::Instant::now();
    fresh.carry_times_from(&old);
    let taken = started.elapsed();
    assert!(taken < std::time::Duration::from_secs(10), "{taken:?}");
    let times: Vec<_> = said(&fresh).into_iter().map(|(_, at)| at).collect();
    let before: Vec<_> = said(&old).into_iter().map(|(_, at)| at).collect();
    assert_eq!(times, before);
}
