//! A prompt that Hermes took in the moment of its stop and did not run comes back to the person.
//!
//! The pure `update` function is fed what the connection says. The receipts are those that Hermes
//! v1.1.1 gave after real stops. Hermes calls such a prompt completed, so only its receipt tells
//! it from one that ran, and nothing that ran may ever come back.

use crate::mock_gateway;

use std::collections::BTreeSet;
use std::time::Duration;

use hermes_client::liveness::{LinkEvent, LinkState};
use hermes_client::{Decoded, Generation, Inbound, decode_frame};
use hermes_contract::schemas::CanonicalSnapshot;
use serde_json::{Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, OpKind, OpTicket, UserAction, update};
use talaria_app::sessions::{ExecuteOutcome, OpenedSession};
use talaria_core::directory::rows::RowKey;
use talaria_core::queue::taken::{Verdict, verdict};
use talaria_core::queue::{AdmissionId, QueueAction, SubmissionId};
use talaria_core::session::{Effect, Event};

const FIRST: &str = "session-one";
const SECOND: &str = "session-two";
const NOTICE: &str = "⏳ Gateway is shutting down and is not accepting new work right now.";

fn opened(id: &str) -> OpenedSession {
    let mut value = mock_gateway::recorded_resume_snapshot();
    value["session_id"] = json!(id);
    value["stored_session_id"] = json!(id);
    value["prompts"] = json!([]);
    value["running"] = json!(false);
    value["pending"] = json!([]);
    let snapshot: CanonicalSnapshot = serde_json::from_value(value).expect("the snapshot decodes");
    OpenedSession::from_snapshot(snapshot)
}

fn receipt(session: &str, admission: &str, status: &str, outcome: Option<&str>) -> Value {
    json!({
        "admission_id": admission, "authority_epoch": 1, "execution_generation": 2,
        "outcome": outcome, "ref": {"profile_id": "fixture", "session_id": session},
        "sequence": 1, "status": status
    })
}

/// The receipt of a prompt that Hermes did not run.
fn lost(session: &str, admission: &str) -> Value {
    let mut receipt = receipt(session, admission, "terminal", Some("completed"));
    receipt["result"] = json!({
        "_messages_are_turn_suffix": true, "final_response": NOTICE, "messages": []
    });
    receipt["usage"] = json!({});
    receipt
}

/// What Hermes sends as the end of a prompt that it did not run, when it still can.
fn notice() -> Value {
    json!({"text": NOTICE, "content": NOTICE, "status": "complete", "outcome": "completed"})
}

fn ran(session: &str, admission: &str) -> Value {
    let mut receipt = lost(session, admission);
    receipt["result"]["persisted_turn"] = json!({"user_row_id": 7});
    receipt["result"]["api_calls"] = json!(1);
    receipt
}

/// A window with a connection, and what it asked for.
struct Window {
    state: AppState,
    connection: u64,
    admissions: usize,
}

impl Window {
    fn new() -> Self {
        let mut window = Self {
            state: AppState::new("0123456789abcdef"),
            connection: 0,
            admissions: 0,
        };
        window.connect();
        window.open(FIRST);
        window
    }

    fn open(&mut self, id: &str) -> Vec<AppEffect> {
        let opened = opened(id);
        let notice = None;
        update(&mut self.state, AppMessage::Opened { opened, notice })
    }

    fn link(&mut self, event: LinkState) -> Vec<AppEffect> {
        update(&mut self.state, AppMessage::Link(LinkEvent::State(event)))
    }

    fn connect(&mut self) -> Vec<AppEffect> {
        self.connection += 1;
        let generation = self.connection;
        self.link(LinkState::Connected { generation })
    }

    fn away(&mut self) {
        self.link(LinkState::Reconnecting {
            attempt: 1,
            retry_in: Duration::from_millis(500),
            reason: "the connection closed".to_owned(),
        });
    }

    fn reattach(&mut self, id: &str) -> Vec<AppEffect> {
        let event = LinkEvent::Reattached {
            session_id: id.to_owned(),
            subscription_id: "sub-2".to_owned(),
        };
        update(&mut self.state, AppMessage::Link(event))
    }

    /// The connection is lost, and Hermes is there again with this session.
    fn restart(&mut self, id: &str) -> Vec<AppEffect> {
        self.away();
        let mut effects = self.connect();
        effects.extend(self.reattach(id));
        effects
    }

    /// Hermes answers a prompt with this status. The result is the prompt's id there.
    fn takes(&mut self, session: &str, submission: &str, status: &str) -> String {
        self.admissions += 1;
        let admission = format!("adm-{}", self.admissions);
        let outcome = (status == "terminal").then_some("completed");
        let answer = receipt(session, &admission, status, outcome);
        self.queue_answer(session, QueueAction::Submit, None, submission, answer);
        let done = AppMessage::SubmitDone {
            submission_id: submission.to_owned(),
            outcome: ExecuteOutcome::Sent,
        };
        update(&mut self.state, done);
        admission
    }

    fn queue_answer(
        &mut self,
        session: &str,
        action: QueueAction,
        old: Option<&str>,
        submission: &str,
        answer: Value,
    ) {
        let event = Event::QueueCallResult {
            action,
            admission_id: old.map(|id| AdmissionId(id.to_owned())),
            submission_id: Some(SubmissionId(submission.to_owned())),
            result: serde_json::from_value(answer).expect("an admission"),
        };
        let ticket = OpTicket {
            owner: RowKey {
                profile: self.state.profile.clone(),
                session_id: session.to_owned(),
            },
            reclaim_generation: 0,
            op: 0,
            kind: OpKind::Submit,
        };
        let events = vec![event];
        update(&mut self.state, AppMessage::QueueDone { ticket, events });
    }

    fn type_text(&mut self, text: &str) -> Vec<AppEffect> {
        let action = UserAction::Submit(text.to_owned());
        update(&mut self.state, AppMessage::User(action))
    }

    /// Send a prompt that Hermes puts into its queue.
    fn send(&mut self, text: &str) -> String {
        let effects = self.type_text(text);
        let submission = submission(&effects);
        self.takes(FIRST, &submission, "queued")
    }

    fn event(&mut self, admission: &str, name: &str, payload: Value) -> Vec<AppEffect> {
        let frame = json!({"jsonrpc": "2.0", "method": "event", "params": {
            "type": name, "session_id": FIRST, "admission_id": admission, "authority_epoch": 1,
            "execution_generation": 2, "payload": payload
        }});
        let decoded = decode_frame(Generation(1), frame.to_string().as_bytes(), &mut |_| {
            panic!("no request was sent")
        });
        let Decoded::Inbound(item @ Inbound::Event(_)) = decoded else {
            panic!("{name} does not decode")
        };
        let replayed = false;
        let event = LinkEvent::Inbound { item, replayed };
        update(&mut self.state, AppMessage::Link(event))
    }

    fn answer(&mut self, answers: Vec<(String, Verdict)>) -> Vec<AppEffect> {
        update(&mut self.state, AppMessage::PromptReceipts { answers })
    }

    /// Answer every request for a receipt in `effects`.
    fn receipts(
        &mut self,
        effects: &[AppEffect],
        give: impl Fn(&str, &str) -> Value,
    ) -> Vec<AppEffect> {
        let mut all = Vec::new();
        for (session, admissions) in asked(effects) {
            let read = |id: String| (verdict(&give(&session, &id), &session, &id), id);
            let answers = admissions.into_iter().map(read);
            all.extend(self.answer(answers.map(|(said, id)| (id, said)).collect()));
        }
        all
    }
}

fn submission(effects: &[AppEffect]) -> String {
    let id = effects.iter().find_map(|effect| match effect {
        AppEffect::Send(Effect::SendPrompt { submission_id, .. }) => Some(submission_id.clone()),
        _ => None,
    });
    id.expect("a prompt leaves")
}

/// The session and the prompts of every request for receipts.
fn asked(effects: &[AppEffect]) -> Vec<(String, Vec<String>)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::PromptReceipts {
                session_id,
                admission_ids,
            } => Some((session_id.clone(), admission_ids.clone())),
            _ => None,
        })
        .collect()
}

fn lines(effects: &[AppEffect]) -> String {
    let texts = effects.iter().filter_map(|effect| match effect {
        AppEffect::CommitLines(lines) => Some(lines.join("\n")),
        AppEffect::FailureNotice { text, .. } => Some(text.clone()),
        _ => None,
    });
    texts.collect::<Vec<_>>().join("\n")
}

fn recorded(effects: &[AppEffect]) -> Vec<&str> {
    let texts = effects.iter().filter_map(|effect| match effect {
        AppEffect::RecordSubmit(text) => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

fn leaves(effects: &[AppEffect]) -> bool {
    let is_prompt =
        |effect: &AppEffect| matches!(effect, AppEffect::Send(Effect::SendPrompt { .. }));
    effects.iter().any(is_prompt)
}

#[test]
fn a_prompt_that_hermes_did_not_run_is_back_in_the_composer_with_the_reason() {
    let mut window = Window::new();
    let admission = window.send("say hello to the harbor");
    // Hermes says that it starts, and answers with its notice instead of running it.
    window.event(&admission, "message.start", json!({}));
    window.event(&admission, "message.complete", notice());
    let back = window.restart(FIRST);
    assert_eq!(asked(&back), [(FIRST.to_owned(), vec![admission])]);
    let effects = window.receipts(&back, lost);
    assert_eq!(window.state.draft, "say hello to the harbor");
    let line = format!("· Hermes did not run this prompt: {NOTICE} It is back in the composer.");
    assert_eq!(lines(&effects), line);
    assert!(!leaves(&effects), "nothing is sent by itself");
}

#[test]
fn a_notice_without_a_stop_does_not_bring_the_prompt_back_later() {
    let mut window = Window::new();
    let refused = window.send("say hello to the harbor");
    window.event(&refused, "message.complete", notice());
    let next = window.send("then something else");
    let end = json!({
        "text": "hello", "status": "complete", "outcome": "completed",
        "persisted_turn": {
            "row_ids": [7, 8], "complete": true, "user_row_id": 7, "user_row_ids": [7],
            "final_assistant_row_id": 8, "submission_id": "sub"
        }
    });
    window.event(&next, "message.complete", end);
    assert_eq!(asked(&window.restart(FIRST)), []);
}

#[test]
fn it_comes_back_once() {
    let mut window = Window::new();
    window.send("say hello to the harbor");
    let back = window.restart(FIRST);
    window.receipts(&back, lost);
    let answers = asked(&back)[0].1.clone();
    window.state.draft.clear();
    // The same answer again, a second reconnect, and the session opened again.
    let again = answers
        .into_iter()
        .map(|id| (id, Verdict::NotRun(String::new())));
    let mut effects = window.answer(again.collect());
    effects.extend(window.restart(FIRST));
    effects.extend(window.open(FIRST));
    assert_eq!(asked(&effects), []);
    assert!(!lines(&effects).contains("did not run"));
    assert_eq!(window.state.draft, "");
}

#[test]
fn a_draft_stays_and_the_prompt_goes_into_the_history() {
    let mut window = Window::new();
    window.send("say hello to the harbor");
    window.state.draft = "a new thought".to_owned();
    let back = window.restart(FIRST);
    let effects = window.receipts(&back, lost);
    assert_eq!(window.state.draft, "a new thought");
    assert_eq!(recorded(&effects), ["say hello to the harbor"]);
    let shown = lines(&effects);
    assert!(
        shown.contains("Your draft stays. Up in the empty composer"),
        "{shown}"
    );
}

#[test]
fn several_come_back_together_and_in_order() {
    let mut window = Window::new();
    for text in ["first", "second", "third"] {
        window.send(text);
    }
    let back = window.restart(FIRST);
    assert_eq!(asked(&back).len(), 1);
    let effects = window.receipts(&back, |session, id| {
        let receipt = if id == "adm-2" { ran } else { lost };
        receipt(session, id)
    });
    assert_eq!(window.state.draft, "first\n\nthird");
    let line = format!("Hermes did not run these 2 prompts: {NOTICE} They are back in the");
    assert!(lines(&effects).contains(&line), "{}", lines(&effects));
}

#[test]
fn what_ran_never_comes_back() {
    let with = |key: &str, value: Value| {
        let key = key.to_owned();
        move |session: &str, id: &str| {
            let mut receipt = lost(session, id);
            receipt["result"][&key] = value.clone();
            receipt
        }
    };
    let ended = |outcome: &str| {
        let outcome = outcome.to_owned();
        move |session: &str, id: &str| {
            let mut receipt = lost(session, id);
            receipt["outcome"] = json!(outcome);
            receipt
        }
    };
    type Give = Box<dyn Fn(&str, &str) -> Value>;
    let cases: Vec<(&str, Give)> = vec![
        ("plain", Box::new(ran)),
        ("stored another way", Box::new(with("api_calls", json!(1)))),
        (
            "an empty field",
            Box::new(with("persisted_turn", json!(null))),
        ),
        ("stopped", Box::new(ended("interrupted"))),
        ("failed", Box::new(ended("failed"))),
        ("taken back", Box::new(ended("cancelled"))),
        ("an unknown word", Box::new(ended("something new"))),
        ("no reason", Box::new(with("final_response", json!("")))),
        ("nothing", Box::new(|_: &str, _: &str| json!({}))),
        (
            "without a result",
            Box::new(|session: &str, id: &str| receipt(session, id, "terminal", Some("completed"))),
        ),
        (
            "not ended",
            Box::new(|session: &str, id: &str| receipt(session, id, "started", None)),
        ),
    ];
    for (name, give) in cases {
        let mut window = Window::new();
        window.send("say hello to the harbor");
        let back = window.restart(FIRST);
        assert_eq!(asked(&back).len(), 1, "{name}");
        let effects = window.receipts(&back, give);
        assert_eq!(window.state.draft, "", "{name}");
        assert_eq!(recorded(&effects), [""; 0], "{name}");
        assert!(!lines(&effects).contains("did not run"), "{name}");
    }
}

#[test]
fn a_receipt_is_asked_for_only_after_a_reconnect_and_only_for_an_open_end() {
    let mut window = Window::new();
    let admission = window.send("say hello to the harbor");
    let mut effects = window.event(&admission, "message.start", json!({}));
    effects.extend(window.open(SECOND));
    effects.extend(window.open(FIRST));
    // Its end came with what the turn used, so it ran.
    let end = json!({
        "text": "hello", "status": "complete", "outcome": "completed",
        "persisted_turn": {
            "row_ids": [7, 8], "complete": true, "user_row_id": 7, "user_row_ids": [7],
            "final_assistant_row_id": 8, "submission_id": "sub"
        }
    });
    effects.extend(window.event(&admission, "message.complete", end));
    effects.extend(window.restart(FIRST));
    assert_eq!(asked(&effects), []);

    // One that still runs is asked about once.
    let admission = window.send("and then");
    let back = window.restart(FIRST);
    assert_eq!(asked(&back).len(), 1);
    assert_eq!(asked(&window.reattach(FIRST)), []);
    window.receipts(&back, |session, id| receipt(session, id, "started", None));
    assert_eq!(asked(&window.restart(FIRST)), []);
    // Then its end came, and it was only the notice.
    window.event(&admission, "message.complete", notice());
    let back = window.restart(FIRST);
    assert_eq!(asked(&back), [(FIRST.to_owned(), vec![admission])]);
    // The connection was lost before an answer. The next one asks again.
    window.answer(Vec::new());
    let back = window.restart(FIRST);
    window.receipts(&back, lost);
    assert_eq!(window.state.draft, "and then");
}

#[test]
fn a_session_that_is_not_attached_again_is_not_asked_about() {
    let mut window = Window::new();
    window.send("say hello to the harbor");
    window.open(SECOND);
    let effects = window.restart(SECOND);
    assert_eq!(asked(&effects), []);
    let back = window.reattach(FIRST);
    assert_eq!(asked(&back).len(), 1);
    let effects = window.receipts(&back, lost);
    assert_eq!(window.state.draft, "say hello to the harbor");
    let shown = lines(&effects);
    assert!(
        shown.contains("did not run this prompt to the session \""),
        "{shown}"
    );
}

#[test]
fn a_command_of_hermes_is_never_asked_about() {
    let mut window = Window::new();
    let submission = submission(&window.type_text("say hello"));
    // The same receipt, for a text that Hermes reads as a command.
    let events = [("sub-command", "/title The harbor")];
    for (id, text) in events {
        let submit = Event::Submit {
            display: text.to_owned(),
            text: text.to_owned(),
            submission_id: id.to_owned(),
            attachments: Vec::new(),
        };
        let owner = RowKey {
            profile: window.state.profile.clone(),
            session_id: FIRST.to_owned(),
        };
        let ticket = OpTicket {
            owner,
            reclaim_generation: 0,
            op: 0,
            kind: OpKind::Submit,
        };
        let events = vec![submit];
        update(&mut window.state, AppMessage::QueueDone { ticket, events });
        window.takes(FIRST, id, "queued");
    }
    let prompt = window.takes(FIRST, &submission, "queued");
    let back = window.restart(FIRST);
    assert_eq!(asked(&back), [(FIRST.to_owned(), vec![prompt])]);
}

/// The answer to a prompt was lost with the connection, so it waits and is sent once more under
/// its own id. Hermes then says that it is over.
#[test]
fn a_prompt_that_waited_and_was_over_is_asked_about_at_once() {
    let mut window = Window::new();
    let first = submission(&window.type_text("say hello to the harbor"));
    window.away();
    let done = AppMessage::SubmitDone {
        submission_id: first.clone(),
        outcome: ExecuteOutcome::OutcomeUnknown,
    };
    update(&mut window.state, done);
    window.connect();
    let again = window.reattach(FIRST);
    assert_eq!(submission(&again), first);
    let answer = receipt(FIRST, "adm-1", "terminal", Some("completed"));
    let event = Event::QueueCallResult {
        action: QueueAction::Submit,
        admission_id: None,
        submission_id: Some(SubmissionId(first.clone())),
        result: serde_json::from_value(answer).expect("an admission"),
    };
    let ticket = OpTicket {
        owner: RowKey {
            profile: window.state.profile.clone(),
            session_id: FIRST.to_owned(),
        },
        reclaim_generation: 0,
        op: 0,
        kind: OpKind::Submit,
    };
    let events = vec![event];
    let back = update(&mut window.state, AppMessage::QueueDone { ticket, events });
    assert_eq!(asked(&back), [(FIRST.to_owned(), vec!["adm-1".to_owned()])]);
    let done = AppMessage::SubmitDone {
        submission_id: first,
        outcome: ExecuteOutcome::Sent,
    };
    update(&mut window.state, done);
    let effects = window.receipts(&back, lost);
    assert_eq!(window.state.draft, "say hello to the harbor");
    assert!(!lines(&effects).contains("may have run"));
}

/// Editing a prompt that waits in Hermes's queue replaces it there by another one.
#[test]
fn an_edited_prompt_comes_back_as_it_was_edited() {
    let mut window = Window::new();
    let old = window.send("say hello");
    let row = json!({
        "admission_id": old, "input_id": "mine", "status": "queued", "text": "say hello",
        "sequence": 1, "authority_epoch": 1, "execution_generation": 1, "outcome": null,
        "ref": {"profile_id": "fixture", "session_id": FIRST}, "controls": ["steer", "replace"],
    });
    window.event(
        &old,
        "session.info",
        json!({"pending": [row], "running": true}),
    );
    let act = |window: &mut Window, intent| {
        update(
            &mut window.state,
            AppMessage::User(UserAction::Queue(intent)),
        )
    };
    use talaria_core::queue::QueueIntent;
    act(&mut window, QueueIntent::EnterSelection);
    act(&mut window, QueueIntent::BeginEdit);
    let text = "say hello to the harbor".to_owned();
    let saved = act(&mut window, QueueIntent::SaveEdit(text));
    let id = saved.iter().find_map(|effect| match effect {
        AppEffect::Queue(Effect::ReplaceQueued { submission_id, .. }) => Some(&submission_id.0),
        _ => None,
    });
    let id = id
        .unwrap_or_else(|| panic!("no edit leaves: {saved:?}"))
        .clone();
    let answer = receipt(FIRST, "adm-edited", "queued", None);
    window.queue_answer(FIRST, QueueAction::Edit, Some(&old), &id, answer);
    window.state.draft.clear();
    let back = window.restart(FIRST);
    let edited = vec!["adm-edited".to_owned()];
    assert_eq!(asked(&back), [(FIRST.to_owned(), edited)]);
    window.receipts(&back, lost);
    assert_eq!(window.state.draft, "say hello to the harbor");
}

#[test]
fn a_window_keeps_a_limited_number_of_prompts() {
    let mut window = Window::new();
    let sent: Vec<String> = (0..40).map(|at| window.send(&format!("{at}"))).collect();
    let back = window.restart(FIRST);
    let asked: BTreeSet<String> = asked(&back).remove(0).1.into_iter().collect();
    assert_eq!(asked.len(), talaria_core::queue::taken::MAX_TAKEN);
    assert!(asked.contains(sent.last().expect("one")));
}
