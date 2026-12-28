//! A prompt that names a skill after its first word: the transcript shows what the person typed,
//! and says that the skill was loaded only once the turn that carries its text has started.

use crate::events;

use events::{EPOCH, SESSION, ev, session_event};
use hermes_contract::schemas::AdmissionStatus;
use serde_json::{Value, json};
use talaria_core::queue::{
    AdmissionId, IdSource, QueueAction, QueueIntent, SubmissionId, update_queue,
};
use talaria_core::session::{Cell, Effect, Event, SessionId, SessionState, update};

const TYPED: &str = "look — with /review";
const LOADED: &str = "Skill loaded: /review";

fn message() -> String {
    format!(
        "[IMPORTANT: The user has invoked the \"review\" skill, indicating they want you to follow its instructions. The full skill content is loaded below.]\n\n# Review\n\nThe user has provided the following instruction alongside the skill invocation: {TYPED}"
    )
}

struct Desk {
    state: SessionState,
    seq: u64,
}

struct Ids;

impl IdSource for Ids {
    fn submission_id(&mut self) -> SubmissionId {
        SubmissionId("again".into())
    }
}

impl Desk {
    fn new(running: bool) -> Self {
        let mut state = SessionState::empty(SessionId::new(SESSION));
        if running {
            update(&mut state, ev(1, "message.start", json!({})));
        }
        Self { state, seq: 1 }
    }

    fn submit(&mut self, id: &str) -> Vec<Effect> {
        update(
            &mut self.state,
            Event::SubmitCommand {
                text: message(),
                display: TYPED.into(),
                submission_id: id.into(),
            },
        )
    }

    fn receipt(&mut self, submission: &str, admission: &str) {
        update(
            &mut self.state,
            Event::QueueCallResult {
                action: QueueAction::Submit,
                admission_id: None,
                submission_id: Some(SubmissionId(submission.into())),
                result: status(admission),
            },
        );
    }

    fn start(&mut self, admission: Option<&str>) {
        self.seq += 1;
        update(
            &mut self.state,
            session_event(
                SESSION,
                json!({
                    "type": "message.start", "session_id": SESSION, "replay_epoch": EPOCH,
                    "seq": self.seq, "execution_generation": self.seq, "authority_epoch": 1,
                    "admission_id": admission, "payload": {},
                }),
            ),
        );
    }

    fn list(&mut self, rows: &[(&str, &str, &str)]) {
        self.seq += 1;
        let pending: Vec<Value> = rows
            .iter()
            .enumerate()
            .map(|(at, (admission, input, state))| {
                json!({
                    "admission_id": admission, "authority_epoch": 1, "execution_generation": 1,
                    "input_id": input, "outcome": null,
                    "ref": {"profile_id": "fixture", "session_id": SESSION},
                    "sequence": at + 1,
                    "status": if *state == "steering" { "started" } else { state },
                    "text": message(), "controls": ["steer", "replace"],
                    "steering": *state == "steering",
                })
            })
            .collect();
        let payload = json!({"pending": pending, "running": true});
        update(&mut self.state, ev(self.seq, "session.info", payload));
    }

    /// The prompts and the lines about loaded skills, in their order.
    fn drawn(&self) -> Vec<String> {
        self.state
            .cells()
            .iter()
            .filter_map(|cell| match cell {
                Cell::User(cell) => Some(cell.text.clone()),
                Cell::Notice(cell) if cell.text.contains("loaded") => Some(cell.text.clone()),
                _ => None,
            })
            .collect()
    }
}

fn status(admission: &str) -> AdmissionStatus {
    serde_json::from_value(json!({
        "admission_id": admission, "authority_epoch": 1, "execution_generation": null,
        "outcome": null, "ref": {"profile_id": "fixture", "session_id": SESSION},
        "sequence": 1, "status": "queued",
    }))
    .expect("an answer")
}

#[test]
fn the_line_appears_when_the_turn_starts_in_whatever_order_hermes_says_so() {
    // The answer to the submit first, and then the start.
    let mut desk = Desk::new(false);
    let effects = desk.submit("one");
    assert!(
        matches!(&effects[..], [Effect::SendPrompt { text, .. }] if *text == message()),
        "the skill's text is what leaves: {effects:?}"
    );
    assert_eq!(desk.drawn(), [TYPED]);
    desk.receipt("one", "a");
    assert_eq!(desk.drawn(), [TYPED], "accepted is not started");
    desk.start(Some("a"));
    assert_eq!(desk.drawn(), [TYPED, LOADED]);
    desk.list(&[("a", "one", "started")]);
    assert_eq!(desk.drawn(), [TYPED, LOADED], "once");

    // The start first.
    let mut desk = Desk::new(false);
    desk.submit("one");
    desk.start(Some("a"));
    desk.receipt("one", "a");
    assert_eq!(desk.drawn(), [TYPED, LOADED]);

    // A gateway that names no admission.
    let mut desk = Desk::new(false);
    desk.submit("one");
    desk.start(None);
    assert_eq!(desk.drawn(), [TYPED, LOADED]);
}

#[test]
fn a_waiting_prompt_says_nothing_until_it_runs() {
    let mut desk = Desk::new(true);
    desk.submit("one");
    desk.receipt("one", "a");
    desk.list(&[("a", "one", "queued")]);
    assert!(desk.drawn().is_empty());
    let view = desk.state.queue.view(true);
    assert_eq!(view.rows[0].text, TYPED, "the row shows what was typed");
    desk.list(&[("a", "one", "started")]);
    assert_eq!(desk.drawn(), [TYPED, LOADED]);
    desk.start(Some("a"));
    assert_eq!(desk.drawn(), [TYPED, LOADED], "once");
}

#[test]
fn a_prompt_that_does_not_run_says_nothing() {
    // Removed from the queue: the typed words come back.
    let mut desk = Desk::new(true);
    desk.submit("one");
    desk.receipt("one", "a");
    desk.list(&[("a", "one", "queued")]);
    desk.state.queue.selection = Some(AdmissionId("a".into()));
    update_queue(&mut desk.state, QueueIntent::Remove, &mut Ids);
    update(
        &mut desk.state,
        Event::QueueCallResult {
            action: QueueAction::Remove,
            admission_id: Some(AdmissionId("a".into())),
            submission_id: None,
            result: status("a"),
        },
    );
    desk.start(Some("other"));
    assert!(desk.drawn().is_empty());

    // On its way into the running turn, which it does not start.
    let mut desk = Desk::new(true);
    desk.list(&[("a", "elsewhere", "queued")]);
    desk.list(&[("a", "elsewhere", "steering")]);
    assert!(desk.drawn().is_empty());
}

#[test]
fn another_prompts_start_is_not_taken_for_this_one() {
    let mut desk = Desk::new(true);
    desk.submit("one");
    // Another viewer's prompt starts before Hermes has named this one.
    desk.start(Some("other"));
    desk.receipt("one", "a");
    assert!(!desk.drawn().contains(&LOADED.to_owned()));
    desk.start(Some("a"));
    assert_eq!(desk.drawn().last().map(String::as_str), Some(LOADED));
}

#[test]
fn an_edited_row_is_unchanged_only_with_its_skill() {
    let edit = |text: String| {
        let mut desk = Desk::new(true);
        desk.list(&[("a", "one", "queued")]);
        desk.state.queue.selection = Some(AdmissionId("a".into()));
        update_queue(&mut desk.state, QueueIntent::BeginEdit, &mut Ids);
        assert_eq!(
            desk.state.queue.edit.as_ref().expect("open").original_text,
            TYPED
        );
        update_queue(&mut desk.state, QueueIntent::SaveEdit(text), &mut Ids)
    };
    assert_eq!(edit(message()), [], "nothing changed");
    let effects = edit(TYPED.into());
    assert!(
        matches!(&effects[..], [Effect::ReplaceQueued { text, .. }] if text == TYPED),
        "the name is plain text now: {effects:?}"
    );
}
