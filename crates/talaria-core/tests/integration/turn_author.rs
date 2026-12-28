//! Who asked for a turn: only what Hermes names counts, never the words of the prompt.

use crate::events;

use events::{ev, submit};
use serde_json::{Value, json};
use talaria_core::session::{SessionId, SessionState, TurnAuthor, update};

fn state() -> SessionState {
    SessionState::empty(SessionId::new(events::SESSION))
}

fn start(state: &mut SessionState, seq: u64, payload: Value) {
    update(state, ev(seq, "message.start", payload));
}

fn end(state: &mut SessionState, seq: u64, submission: &str, rows: Value) {
    let payload = json!({"text": "Done", "status": "complete", "persisted_turn": {
        "complete": true, "row_ids": [7, 8], "submission_id": submission, "user_row_ids": rows}});
    update(state, ev(seq, "message.complete", payload));
}

#[test]
fn a_turn_of_one_prompt_is_the_prompt_that_hermes_names() {
    let mut state = state();
    start(&mut state, 1, json!({"user_submission_id": "mine"}));
    assert_eq!(
        state.turn_author("mine"),
        TurnAuthor::Unseen,
        "it still runs"
    );
    end(&mut state, 2, "mine", json!([7]));
    assert_eq!(state.turn_author("mine"), TurnAuthor::OnePrompt);
    assert_eq!(state.turn_author("theirs"), TurnAuthor::Unseen);
}

#[test]
fn the_same_words_from_another_window_are_another_turn() {
    let mut state = state();
    update(&mut state, submit("Fix the parser", "mine"));
    start(
        &mut state,
        1,
        json!({"user_submission_id": "theirs", "user_text": "Fix the parser"}),
    );
    end(&mut state, 2, "theirs", json!([7]));
    assert_eq!(state.turn_author("mine"), TurnAuthor::Unseen);
}

#[test]
fn joined_prompts_steered_turns_and_missing_rows_are_told_apart() {
    for (name, payload, rows, author) in [
        (
            "batch",
            json!({"user_prompt_batch": true}),
            json!([7]),
            TurnAuthor::Joined,
        ),
        ("steer", json!({}), json!([7, 9]), TurnAuthor::Steered),
        ("no rows", json!({}), Value::Null, TurnAuthor::Unseen),
        ("empty rows", json!({}), json!([]), TurnAuthor::Unseen),
    ] {
        let mut state = state();
        let mut payload = payload;
        payload["user_submission_id"] = json!("mine");
        start(&mut state, 1, payload);
        end(&mut state, 2, "mine", rows);
        assert_eq!(state.turn_author("mine"), author, "{name}");
    }
}

#[test]
fn a_turn_that_names_nobody_or_ends_for_another_prompt_is_nobodys() {
    // A goal that goes on, a scheduled job, a returned result: Hermes names no prompt for them.
    let mut unnamed = state();
    start(&mut unnamed, 1, json!({}));
    end(&mut unnamed, 2, "mine", json!([7]));
    assert_eq!(unnamed.turn_author("mine"), TurnAuthor::Unseen);
    // The link was lost between this turn's start and the end of the next one.
    let mut crossed = state();
    start(&mut crossed, 1, json!({"user_submission_id": "mine"}));
    end(&mut crossed, 2, "theirs", json!([7]));
    assert_eq!(crossed.turn_author("mine"), TurnAuthor::Unseen);
    assert_eq!(crossed.turn_author("theirs"), TurnAuthor::Unseen);
}

#[test]
fn a_turn_that_was_stopped_or_failed_says_so() {
    for status in ["interrupted", "error", "a new word"] {
        let mut state = state();
        start(&mut state, 1, json!({"user_submission_id": "mine"}));
        let payload = json!({"text": "", "status": status, "persisted_turn": {
            "complete": true, "row_ids": [7], "submission_id": "mine", "user_row_ids": [7]}});
        update(&mut state, ev(2, "message.complete", payload));
        assert_eq!(state.turn_author("mine"), TurnAuthor::CutShort, "{status}");
    }
}

#[test]
fn authors_outlive_a_replaced_snapshot_and_only_the_latest_turns_are_kept() {
    let mut old = state();
    start(&mut old, 1, json!({"user_submission_id": "first"}));
    end(&mut old, 2, "first", json!([7]));
    start(&mut old, 3, json!({"user_submission_id": "running"}));
    let mut new = state();
    talaria_core::side::carry_over(&mut old, &mut new);
    assert_eq!(new.turn_author("first"), TurnAuthor::OnePrompt);
    end(&mut new, 4, "running", json!([9]));
    assert_eq!(new.turn_author("running"), TurnAuthor::OnePrompt);
    for turn in 0..20 {
        let id = format!("later-{turn}");
        start(&mut new, 10 + 2 * turn, json!({"user_submission_id": id}));
        end(&mut new, 11 + 2 * turn, &id, json!([20 + turn]));
    }
    assert_eq!(new.turn_author("first"), TurnAuthor::Unseen);
    assert_eq!(new.turn_author("later-19"), TurnAuthor::OnePrompt);
}

#[test]
fn only_the_latest_turn_still_speaks_for_what_it_wrote() {
    let own = || {
        let mut state = state();
        start(&mut state, 1, json!({"user_submission_id": "mine"}));
        end(&mut state, 2, "mine", json!([7]));
        assert_eq!(state.latest_turn_author("mine"), TurnAuthor::OnePrompt);
        state
    };
    for (name, later) in [
        ("nobody's", json!({})),
        ("another one's", json!({"user_submission_id": "theirs"})),
    ] {
        let mut state = own();
        start(&mut state, 3, later);
        assert_eq!(
            state.latest_turn_author("mine"),
            TurnAuthor::Followed,
            "{name}"
        );
        end(&mut state, 4, "theirs", json!([9]));
        assert_eq!(
            state.latest_turn_author("mine"),
            TurnAuthor::Followed,
            "{name}"
        );
        // Whose turn it was does not change by that.
        assert_eq!(state.turn_author("mine"), TurnAuthor::OnePrompt, "{name}");
    }
    let mut missed = own();
    missed.missed_events();
    assert_eq!(missed.latest_turn_author("mine"), TurnAuthor::Followed);
    // The end of a turn that runs names its prompt, whatever did not arrive before it.
    let mut running = state();
    start(&mut running, 1, json!({"user_submission_id": "mine"}));
    running.missed_events();
    end(&mut running, 9, "mine", json!([7]));
    assert_eq!(running.latest_turn_author("mine"), TurnAuthor::OnePrompt);
}
