//! What a person sees when a newer Hermes uses a word that the contract does not list. The word is
//! shown as it came, or nothing is said. It is never taken for a word that means something.

use crate::events::{SESSION, ev};
use crate::snapshot_json::{base, snapshot};

use hermes_contract::schemas::{AdmissionStatus, CanonicalCorrectionResult};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use talaria_core::queue::{
    AdmissionId, IdSource, QueueAction, QueueIntent, RowStatus, SubmissionId, update_queue,
};
use talaria_core::session::{
    AnswerRefusal, Cell, Effect, Event, PromptCell, PromptKind, PromptState, SessionState, update,
};

fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("an answer with a new word is read")
}

fn opened(pending: Value, prompts: Value) -> SessionState {
    let mut value = base(SESSION);
    value["running"] = json!(true);
    value["pending"] = pending;
    value["prompts"] = prompts;
    SessionState::from_snapshot(snapshot(value))
}

fn row(status: &str, controls: Value) -> Value {
    json!({
        "admission_id": "a", "authority_epoch": 1, "execution_generation": 1, "input_id": "in-a",
        "outcome": null, "ref": {"profile_id": "fixture", "session_id": SESSION}, "sequence": 1,
        "status": status, "text": "alpha", "controls": controls,
    })
}

fn receipt(status: &str) -> AdmissionStatus {
    read(json!({
        "admission_id": "a", "authority_epoch": 1, "execution_generation": null, "outcome": null,
        "ref": {"profile_id": "fixture", "session_id": SESSION}, "sequence": 1, "status": status,
    }))
}

fn said(state: &SessionState) -> Vec<String> {
    let text = |cell: &Cell| match cell {
        Cell::Notice(cell) => Some(cell.text.clone()),
        _ => None,
    };
    state.cells().iter().filter_map(text).collect()
}

fn question(state: &SessionState) -> &PromptCell {
    let mut open = state.open_prompts();
    let one = open.next().expect("the question is on the screen");
    assert!(open.next().is_none());
    one
}

struct Ids;

impl IdSource for Ids {
    fn submission_id(&mut self) -> SubmissionId {
        SubmissionId("sub-1".into())
    }
}

/// Hermes after 1.1.1 lists `send_next` for a waiting prompt. The session opened with an error.
#[test]
fn a_waiting_prompt_with_a_new_control_offers_the_known_ones_only() {
    for (controls, steer, replace) in [
        (json!(["steer", "replace", "send_next"]), true, true),
        (json!(["send_next", "replace"]), false, true),
        (json!(["send_next"]), false, false),
    ] {
        let state = opened(json!([row("queued", controls)]), json!([]));
        let view = state.queue.view(true);
        assert_eq!(view.rows.len(), 1);
        assert_eq!(view.rows[0].controls.steer, steer);
        assert_eq!(view.rows[0].controls.replace, replace);
        assert_eq!(said(&state), Vec::<String>::new());
    }
}

/// A row in an unknown state stays in sight with the word, and it is neither waiting nor over.
#[test]
fn a_waiting_prompt_in_a_new_state_stays_in_sight_with_the_word() {
    let mut state = opened(json!([row("on_hold", json!([]))]), json!([]));
    let held = |state: &SessionState| {
        let rows = state.queue.view(true).rows;
        rows.iter()
            .map(|row| row.status.clone())
            .collect::<Vec<_>>()
    };
    assert!(matches!(&held(&state)[..], [RowStatus::Other(word)] if word.as_str() == "on_hold"));
    assert!(state.queue.view(true).waiting_ages.is_empty());

    let pending = json!({"pending": [row("terminal", json!([]))], "running": true});
    update(&mut state, ev(1, "session.info", pending));
    assert_eq!(held(&state), []);
    assert_eq!(said(&state), Vec::<String>::new());
}

#[test]
fn an_answer_with_a_new_state_is_not_taken_for_a_removal() {
    let mut state = opened(json!([row("queued", json!([]))]), json!([]));
    state.queue.selection = Some(AdmissionId("a".into()));
    let effects = update_queue(&mut state, QueueIntent::Remove, &mut Ids);
    assert!(matches!(&effects[..], [Effect::CancelQueued { .. }]));
    update(
        &mut state,
        Event::QueueCallResult {
            action: QueueAction::Remove,
            admission_id: Some(AdmissionId("a".into())),
            submission_id: None,
            result: receipt("on_hold"),
        },
    );
    assert_eq!(state.queue.view(true).rows.len(), 1);
    assert_eq!(
        said(&state),
        ["Hermes did not confirm the change. Check the queue."]
    );
}

/// The text of a steer whose answer cannot be judged comes back, and it is not sent again.
#[test]
fn a_steer_with_a_new_answer_is_neither_said_to_be_delivered_nor_sent_twice() {
    let mut state = opened(json!([]), json!([]));
    update(&mut state, ev(1, "message.start", json!({})));
    let answer: CanonicalCorrectionResult = read(json!({
        "status": "deferred", "execution_generation": 1, "text": "faster", "submission_id": "s",
        "authority_epoch": 1,
    }));
    let effects = update(&mut state, Event::SteerResult(answer));
    assert_eq!(effects, []);
    assert_eq!(
        said(&state),
        ["The running turn did not confirm the steer. Your text is back in the composer."]
    );
    assert_eq!(state.queue.take_returned(), ["faster"]);
}

fn spend(extra: Value) -> Value {
    let mut payload = json!({
        "kind": "approval", "approval_kind": "spend", "prompt_id": "p", "execution_generation": 1,
        "command": "<video_generate> (start a paid video)",
        "description": "$1.20 for 8 seconds of video. You have $4.10 left.",
        "choices": ["once", "deny"], "timeout_s": 300,
    });
    for (name, value) in extra.as_object().expect("an object") {
        payload[name] = value.clone();
    }
    payload
}

/// The question both ways: it arrives, or it was waiting when the session was opened.
fn asked(payload: &Value) -> [SessionState; 2] {
    let mut live = opened(json!([]), json!([]));
    update(&mut live, ev(1, "approval.request", payload.clone()));
    [live, opened(json!([]), json!([payload]))]
}

#[test]
fn an_approval_of_a_new_kind_has_its_word_and_all_that_hermes_says() {
    for state in asked(&spend(json!({"why": "Every paid video is asked about."}))) {
        let cell = question(&state);
        assert_eq!(cell.kind, PromptKind::Approval);
        assert_eq!(cell.context.kind.expect("the word").as_str(), "spend");
        assert_eq!(cell.choices, ["once", "deny"]);
        assert_eq!(
            cell.description.as_deref(),
            Some("$1.20 for 8 seconds of video. You have $4.10 left.")
        );
        assert_eq!(
            cell.context.reason().as_deref(),
            Some("Hermes: Every paid video is asked about.")
        );
        assert_eq!(said(&state), Vec::<String>::new());
    }
}

#[test]
fn an_approval_of_a_known_kind_reads_as_before() {
    for kind in [
        json!(null),
        json!("command"),
        json!("network"),
        json!("schedule"),
    ] {
        for state in asked(&spend(json!({"approval_kind": kind}))) {
            assert_eq!(question(&state).context.kind, None, "{kind}");
        }
    }
}

/// A question of a new kind gets no answer from anything that happens in the session. The only
/// thing that answers it is the choice of a person, and only one that Hermes offers.
#[test]
fn only_a_person_answers_an_approval_of_a_new_kind() {
    for mut state in asked(&spend(json!({}))) {
        let key = question(&state).key.clone();
        for (seq, name, payload) in [
            (2, "approval.request", spend(json!({}))),
            (3, "message.delta", json!({"text": "I wait."})),
            (4, "session.info", json!({"running": true, "yolo": true})),
            (
                5,
                "status.update",
                json!({"kind": "info", "text": "waiting"}),
            ),
        ] {
            assert_eq!(update(&mut state, ev(seq, name, payload)), [], "{name}");
            assert_eq!(question(&state).state, PromptState::Open, "{name}");
        }
        for never_offered in ["session", "always"] {
            let choice = never_offered.to_owned();
            let effects = update(
                &mut state,
                Event::AnswerApproval {
                    key: key.clone(),
                    choice,
                },
            );
            assert!(matches!(
                &effects[..],
                [Effect::RefuseAnswer {
                    reason: AnswerRefusal::ChoiceNotOffered,
                    ..
                }]
            ));
        }
        let choice = "once".to_owned();
        let effects = update(&mut state, Event::AnswerApproval { key, choice });
        assert!(matches!(
            &effects[..],
            [Effect::RespondApproval { choice, .. }] if choice == "once"
        ));
    }
}

/// Hermes takes an answer only through the call of the kind. There is none for a new kind of
/// question, so it is shown, and it goes when Hermes says that it is over.
#[test]
fn a_waiting_question_that_is_no_approval_is_shown_until_it_is_over() {
    let payload = json!({
        "kind": "ballot", "prompt_id": "p", "execution_generation": 1, "choices": ["red", "blue"],
        "question": "Which colour wins?", "description": "Everyone votes once.",
    });
    let mut state = opened(json!([]), json!([payload]));
    let cell = question(&state);
    assert_eq!(cell.kind, PromptKind::ServerRequest);
    assert_eq!(cell.command.as_deref(), Some("ballot.request"));
    assert_eq!(cell.question.as_deref(), Some("Which colour wins?"));
    assert_eq!(cell.description.as_deref(), Some("Everyone votes once."));
    assert_eq!(cell.choices, ["red", "blue"]);

    let over = json!({"prompt_id": "p", "execution_generation": 1});
    update(&mut state, ev(1, "ballot.settled", over));
    assert_eq!(state.open_prompts().count(), 0);
    assert_eq!(said(&state), Vec::<String>::new());
}
