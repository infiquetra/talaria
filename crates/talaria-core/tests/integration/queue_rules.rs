//! What a person can rely on when prompts wait: none is lost, none runs twice, and nothing is
//! said to have happened that Hermes has not confirmed.

use crate::events;

use events::{EPOCH, SESSION, ev, session_event};
use hermes_contract::schemas::{AdmissionStatus, Status};
use serde_json::{Value, json};
use talaria_core::queue::notices::{preview, refusal_notice};
use talaria_core::queue::{
    AdmissionId, Direction, IdSource, QueueAction, QueueIntent, SubmissionId, update_queue,
};
use talaria_core::session::{Cell, Effect, Event, SessionId, SessionState, update};

struct Ids(u32);

impl IdSource for Ids {
    fn submission_id(&mut self) -> SubmissionId {
        self.0 += 1;
        SubmissionId(format!("sub-{}", self.0))
    }
}

fn aid(name: &str) -> Option<AdmissionId> {
    Some(AdmissionId(name.into()))
}

fn sub(name: &str) -> Option<SubmissionId> {
    Some(SubmissionId(name.into()))
}

/// A session with a running turn, fed with what Hermes sends.
struct Desk {
    state: SessionState,
    seq: u64,
    ids: Ids,
}

/// One row of the queue: its admission, the submission it came from, its text and its status.
/// The status `steering` is a started row on its way into the running turn.
type Row<'a> = (&'a str, &'a str, &'a str, &'a str);

fn wire(at: usize, (admission, input, text, status): &Row<'_>) -> Value {
    let steering = *status == "steering";
    json!({
        "admission_id": admission,
        "authority_epoch": 1,
        "execution_generation": 1,
        "input_id": input,
        "outcome": null,
        "ref": {"profile_id": "fixture", "session_id": SESSION},
        "sequence": at + 1,
        "status": if steering { "started" } else { status },
        "text": text,
        "controls": ["steer", "replace"],
        "steering": steering,
    })
}

impl Desk {
    fn new() -> Desk {
        let mut state = SessionState::empty(SessionId::new(SESSION));
        update(&mut state, ev(1, "message.start", json!({})));
        Desk {
            state,
            seq: 1,
            ids: Ids(0),
        }
    }

    fn with(rows: &[Row<'_>]) -> Desk {
        let mut desk = Desk::new();
        desk.list(rows);
        desk
    }

    fn info(&mut self, payload: Value) -> Vec<Effect> {
        self.seq += 1;
        update(&mut self.state, ev(self.seq, "session.info", payload))
    }

    fn list(&mut self, rows: &[Row<'_>]) -> Vec<Effect> {
        let pending: Vec<Value> = rows
            .iter()
            .enumerate()
            .map(|(at, row)| wire(at, row))
            .collect();
        self.info(json!({"pending": pending, "running": true}))
    }

    fn select(&mut self, admission: &str) {
        self.state.queue.selection = aid(admission);
    }

    fn act(&mut self, intent: QueueIntent) -> Vec<Effect> {
        update_queue(&mut self.state, intent, &mut self.ids)
    }

    fn submit(&mut self, text: &str, id: &str) -> Vec<Effect> {
        update(
            &mut self.state,
            Event::SubmitCommand {
                text: format!("{text} in full"),
                display: text.into(),
                submission_id: id.into(),
            },
        )
    }

    /// The answer to a call was lost.
    fn lost(&mut self, action: QueueAction, admission: &str, submission: &str) {
        let effects = update(
            &mut self.state,
            Event::QueueCallUnknown {
                action,
                admission_id: aid(admission).filter(|id| !id.0.is_empty()),
                submission_id: sub(submission).filter(|id| !id.0.is_empty()),
            },
        );
        assert!(effects.is_empty(), "the queue is looked at first");
    }

    /// No list came in time.
    fn due(&mut self, action: QueueAction, submission: &str) -> Vec<Effect> {
        update(
            &mut self.state,
            Event::QueueReconcileDue {
                action,
                admission_id: None,
                submission_id: sub(submission).filter(|id| !id.0.is_empty()),
            },
        )
    }

    fn answer(
        &mut self,
        action: QueueAction,
        old: &str,
        submission: &str,
        new: &str,
        status: Status,
    ) -> Vec<Effect> {
        update(
            &mut self.state,
            Event::QueueCallResult {
                action,
                admission_id: aid(old).filter(|id| !id.0.is_empty()),
                submission_id: sub(submission).filter(|id| !id.0.is_empty()),
                result: receipt(new, status, None),
            },
        )
    }

    fn refuse(&mut self, action: QueueAction, admission: &str, reason: &str) -> Vec<Effect> {
        update(
            &mut self.state,
            Event::QueueCallRefused {
                action,
                admission_id: aid(admission).filter(|id| !id.0.is_empty()),
                reason: reason.into(),
                detail: None,
            },
        )
    }

    fn start(&mut self, admission: Option<&str>) {
        self.seq += 1;
        let generation = self.seq;
        update(
            &mut self.state,
            session_event(
                SESSION,
                json!({
                    "type": "message.start",
                    "session_id": SESSION,
                    "replay_epoch": EPOCH,
                    "seq": self.seq,
                    "execution_generation": generation,
                    "authority_epoch": 1,
                    "admission_id": admission,
                    "payload": {},
                }),
            ),
        );
    }

    /// The notices so far.
    fn said(&self) -> Vec<String> {
        self.texts(|cell| match cell {
            Cell::Notice(cell) => Some(cell.text.clone()),
            _ => None,
        })
    }

    fn prompts(&self) -> Vec<String> {
        self.texts(|cell| match cell {
            Cell::User(cell) => Some(cell.text.clone()),
            _ => None,
        })
    }

    fn texts(&self, pick: impl Fn(&Cell) -> Option<String>) -> Vec<String> {
        self.state.cells().iter().filter_map(pick).collect()
    }

    fn waiting(&self) -> Vec<String> {
        let view = self.state.queue.view(true);
        view.rows.into_iter().map(|row| row.text).collect()
    }
}

fn receipt(id: &str, status: Status, outcome: Option<&str>) -> AdmissionStatus {
    serde_json::from_value(json!({
        "admission_id": id,
        "authority_epoch": 1,
        "execution_generation": null,
        "outcome": outcome,
        "ref": {"profile_id": "fixture", "session_id": SESSION},
        "sequence": 1,
        "status": status,
    }))
    .expect("an answer")
}

const A: Row<'_> = ("a", "in-a", "alpha", "queued");
const B: Row<'_> = ("b", "in-b", "bravo", "queued");
const C: Row<'_> = ("c", "in-c", "charlie", "queued");

fn with_status<'a>(row: Row<'a>, status: &'a str) -> Row<'a> {
    (row.0, row.1, row.2, status)
}

fn replaces(effects: &[Effect]) -> Vec<(&str, &str, &str)> {
    effects
        .iter()
        .map(|effect| match effect {
            Effect::ReplaceQueued {
                admission_id,
                submission_id,
                text,
                ..
            } => (
                admission_id.0.as_str(),
                submission_id.0.as_str(),
                text.as_str(),
            ),
            other => panic!("not a change of a waiting prompt: {other:?}"),
        })
        .collect()
}

// --- a call whose answer was lost -----------------------------------------------------------

/// The person removed a prompt and the answer was lost. The queue shows what became of it.
#[test]
fn a_removal_without_an_answer_is_settled_by_the_queue() {
    for (rows, said, returned) in [
        (vec![B], "", vec!["alpha"]),
        (vec![A, B], "The prompt is still queued.", vec![]),
        (
            vec![with_status(A, "started"), B],
            "it was not removed",
            vec![],
        ),
        (
            vec![with_status(A, "steering"), B],
            "it was not removed",
            vec![],
        ),
    ] {
        let mut desk = Desk::with(&[A, B]);
        desk.select("a");
        assert_eq!(desk.act(QueueIntent::Remove).len(), 1);
        desk.lost(QueueAction::Remove, "a", "");
        assert!(desk.state.queue.busy(), "not settled yet");
        assert!(desk.list(&rows).is_empty(), "nothing is sent again");
        assert!(!desk.state.queue.busy());
        assert_eq!(desk.state.queue.take_returned(), returned, "{rows:?}");
        let notices = desk.said();
        assert!(
            notices.iter().any(|text| text.contains(said)),
            "{said}: {notices:?}"
        );
        assert_eq!(
            notices
                .iter()
                .filter(|text| text.contains("did not confirm"))
                .count(),
            usize::from(said.contains("still")),
        );
    }
    // No list came at all: the last known queue decides.
    let mut desk = Desk::with(&[A]);
    desk.select("a");
    desk.act(QueueIntent::Remove);
    desk.lost(QueueAction::Remove, "a", "");
    desk.due(QueueAction::Remove, "");
    assert!(desk.said()[0].contains("still queued"));
    assert!(!desk.state.queue.busy());
}

#[test]
fn a_discard_without_an_answer_is_settled_by_the_queue() {
    let lost = with_status(A, "unknown");
    for (rows, unconfirmed) in [(vec![B], false), (vec![lost, B], true)] {
        let mut desk = Desk::with(&[lost, B]);
        desk.select("a");
        assert!(matches!(
            desk.act(QueueIntent::Remove)[..],
            [Effect::ResolveUnknown { .. }]
        ));
        desk.lost(QueueAction::Discard, "a", "");
        desk.list(&rows);
        assert!(!desk.state.queue.busy());
        assert_eq!(!desk.said().is_empty(), unconfirmed, "{:?}", desk.said());
        assert!(desk.state.queue.take_returned().is_empty());
    }
}

#[test]
fn a_steer_without_an_answer_is_settled_by_the_queue() {
    for (row, back) in [(A, true), (with_status(A, "steering"), false)] {
        let mut desk = Desk::with(&[A]);
        desk.select("a");
        desk.act(QueueIntent::Steer);
        desk.lost(QueueAction::Steer, "a", "");
        desk.list(&[row]);
        assert!(!desk.state.queue.busy());
        let said = desk.said();
        let returned = said.iter().any(|text| text.contains("back in the queue"));
        assert_eq!(returned, back, "{said:?}");
    }
}

/// The queue is held. The answer to "go on" was lost.
#[test]
fn a_resume_without_an_answer_is_settled_by_the_hold() {
    for held in [true, false] {
        let mut desk = Desk::with(&[A]);
        assert!(desk.act(QueueIntent::Resume).is_empty(), "nothing is held");
        assert!(!desk.state.queue.busy());
        desk.info(json!({"queue_held": true}));
        assert!(matches!(
            desk.act(QueueIntent::Resume)[..],
            [Effect::ResumeQueue { .. }]
        ));
        desk.lost(QueueAction::Resume, "", "");
        desk.info(json!({"queue_held": held}));
        assert!(!desk.state.queue.busy());
        let said = desk.said();
        assert_eq!(said.len(), usize::from(held), "{said:?}");
        assert_eq!(desk.state.queue.held(), held);
    }
}

/// A change is a new prompt that takes the place of the old one. Sent twice under two names it
/// would run twice, so it is repeated once, under the same name, and never after it was listed.
#[test]
fn a_change_without_an_answer_is_repeated_once_under_the_same_name() {
    let edit = |desk: &mut Desk| {
        desk.select("b");
        desk.act(QueueIntent::BeginEdit);
        let sent = desk.act(QueueIntent::SaveEdit("bravo two".into()));
        assert_eq!(replaces(&sent), [("b", "sub-1", "bravo two")]);
        desk.lost(QueueAction::Edit, "b", "sub-1");
    };
    // It had arrived.
    let mut desk = Desk::with(&[A, B]);
    edit(&mut desk);
    let new = ("b2", "sub-1", "bravo two", "queued");
    assert!(desk.list(&[A, new]).is_empty());
    assert!(!desk.state.queue.busy());
    assert!(desk.said().is_empty());
    assert_eq!(desk.state.queue.selection, aid("b2"));

    // It had not.
    let mut desk = Desk::with(&[A, B]);
    edit(&mut desk);
    let again = desk.list(&[A, B]);
    assert_eq!(replaces(&again), [("b", "sub-1", "bravo two")]);
    assert!(
        desk.list(&[A, B]).is_empty(),
        "the second answer is awaited"
    );
    assert!(desk.said().is_empty());
    desk.lost(QueueAction::Edit, "b", "sub-1");
    assert!(desk.list(&[A, B]).is_empty(), "not a third time");
    assert_eq!(
        desk.said(),
        ["Hermes did not confirm the change. Check the queue."]
    );
    assert!(!desk.state.queue.busy());
}

/// A prompt that was sent and not acknowledged: once more under the same name, then back to the
/// person. It is never dropped, and never sent when the queue shows it.
#[test]
fn a_prompt_without_an_answer_is_never_lost_or_doubled() {
    let send = || {
        let mut desk = Desk::new();
        assert_eq!(desk.submit("alpha", "s").len(), 1);
        desk.lost(QueueAction::Submit, "", "s");
        assert_eq!(desk.state.queue.view(true).sending, 1);
        desk
    };
    let resent = |effects: &[Effect]| match effects {
        [
            Effect::SendPrompt {
                text,
                submission_id,
                ..
            },
        ] => {
            assert_eq!(
                (text.as_str(), submission_id.as_str()),
                ("alpha in full", "s")
            );
            true
        }
        [] => false,
        other => panic!("{other:?}"),
    };
    let mut desk = send();
    assert!(!resent(&desk.list(&[(
        "a",
        "s",
        "alpha in full",
        "queued"
    )])));
    assert!(!resent(&desk.due(QueueAction::Submit, "s")));
    desk.start(Some("a"));
    assert_eq!(desk.prompts(), ["alpha"]);

    let mut desk = send();
    assert!(resent(&desk.list(&[B])));
    assert!(
        !resent(&desk.due(QueueAction::Submit, "s")),
        "it is on its way"
    );
    desk.lost(QueueAction::Submit, "", "s");
    assert!(!resent(&desk.due(QueueAction::Submit, "s")));
    assert_eq!(
        desk.said(),
        ["Hermes did not confirm the prompt. It is back in the composer."]
    );
    assert_eq!(desk.state.queue.take_returned(), ["alpha in full"]);
    // It is forgotten here: a turn that starts now is not taken for it.
    desk.start(None);
    assert!(desk.prompts().is_empty());
}

/// Hermes has unloaded the session. Nothing may be sent into it, however late an answer is.
#[test]
fn nothing_is_sent_after_hermes_let_the_session_go() {
    let mut desk = Desk::with(&[A, B]);
    desk.submit("charlie", "s");
    desk.lost(QueueAction::Submit, "", "s");
    desk.select("b");
    desk.act(QueueIntent::BeginEdit);
    desk.act(QueueIntent::SaveEdit("bravo two".into()));
    desk.lost(QueueAction::Edit, "b", "sub-1");
    desk.seq += 1;
    let gone = ev(
        desk.seq,
        "session.reclaimed",
        json!({"stored_session_id": "stored", "reason": "idle"}),
    );
    update(&mut desk.state, gone);
    assert!(desk.state.reclaimed());
    // What was open or under way here ended with it.
    assert!(!desk.state.queue.busy());
    assert_eq!(desk.state.queue.selection, None);
    desk.lost(QueueAction::Edit, "b", "sub-1");
    for (action, id) in [(QueueAction::Edit, "sub-1"), (QueueAction::Submit, "s")] {
        assert!(desk.due(action, id).is_empty(), "{action:?}");
    }
}

// --- moving ---------------------------------------------------------------------------------

/// A move is several changes, one after the other. The order Hermes holds at the end is checked.
#[test]
fn a_move_is_checked_against_the_order_hermes_holds() {
    for (order, changed) in [(["b", "a2"], false), (["a2", "b"], true)] {
        let mut desk = Desk::with(&[A, B]);
        desk.select("b");
        let sent = desk.act(QueueIntent::Move(Direction::Up));
        assert_eq!(replaces(&sent), [("a", "sub-1", "alpha")]);
        assert!(
            desk.answer(QueueAction::Edit, "a", "sub-1", "a2", Status::Queued)
                .is_empty()
        );
        assert!(!desk.state.queue.busy());
        assert!(desk.said().is_empty(), "nothing is known yet");
        let new = ("a2", "sub-1", "alpha", "queued");
        // One of the two is not listed yet: too early to say.
        desk.list(&[B]);
        assert!(desk.said().is_empty());
        let rows = order.map(|id| if id == "b" { B } else { new });
        desk.list(&rows);
        let said = desk.said();
        assert_eq!(said.len(), usize::from(changed), "{said:?}");
        assert!(said.iter().all(|text| text.contains("order Hermes holds")));
        desk.list(&rows);
        assert_eq!(desk.said().len(), said.len(), "said once");
    }
}

#[test]
fn a_move_that_is_refused_half_way_stops_there() {
    // Up from the end: alpha and bravo are sent to the back, one after the other.
    let mut desk = Desk::with(&[A, B, C]);
    desk.select("c");
    let sent = desk.act(QueueIntent::SendNow);
    assert_eq!(replaces(&sent), [("a", "sub-1", "alpha")]);
    let sent = desk.answer(QueueAction::Edit, "a", "sub-1", "a2", Status::Queued);
    assert_eq!(replaces(&sent), [("b", "sub-2", "bravo")]);
    let a2 = ("a2", "sub-1", "alpha", "queued");
    desk.list(&[B, C, a2]);
    assert!(desk.refuse(QueueAction::Edit, "b", "queue_full").is_empty());
    assert!(!desk.state.queue.busy(), "the rest is not sent");
    let said = desk.said();
    // It was a move and not an edit, whatever the service calls it.
    assert!(said[0].contains("prompts cannot be moved now"), "{said:?}");
    assert!(said[1].contains("order Hermes holds"), "{said:?}");
    assert_eq!(desk.waiting(), ["bravo", "charlie", "alpha"]);
}

/// The answer to another change must not be taken for the one that is under way.
#[test]
fn an_answer_to_another_change_does_not_move_the_plan_on() {
    let mut desk = Desk::with(&[A, B, C]);
    desk.select("c");
    desk.act(QueueIntent::SendNow);
    assert!(
        desk.answer(QueueAction::Move, "c", "other", "c2", Status::Queued)
            .is_empty()
    );
    assert!(desk.state.queue.busy());
    let sent = desk.answer(QueueAction::Edit, "a", "sub-1", "a2", Status::Queued);
    assert_eq!(replaces(&sent), [("b", "sub-2", "bravo")]);
}

#[test]
fn sending_now_without_a_running_turn_says_that_it_is_next() {
    let mut desk = Desk::with(&[A, B]);
    desk.seq += 1;
    let end = ev(desk.seq, "message.complete", json!({"status": "complete"}));
    update(&mut desk.state, end);
    desk.select("a");
    assert!(desk.act(QueueIntent::SendNow).is_empty());
    assert_eq!(desk.said(), ["Hermes is about to start it."]);
}

// --- what is shown --------------------------------------------------------------------------

/// Each of the person's prompts appears once and as they typed it, whichever of its start and its
/// row comes first.
#[test]
fn every_own_prompt_is_shown_once_as_it_was_typed() {
    for row_first in [true, false] {
        for named in [true, false] {
            let mut desk = Desk::new();
            desk.submit("alpha", "s-a");
            desk.submit("bravo", "s-b");
            if named {
                desk.answer(QueueAction::Submit, "", "s-a", "a", Status::Queued);
                desk.answer(QueueAction::Submit, "", "s-b", "b", Status::Queued);
            } else {
                desk.list(&[
                    ("a", "s-a", "alpha in full", "queued"),
                    ("b", "s-b", "bravo in full", "queued"),
                ]);
            }
            assert!(desk.prompts().is_empty(), "they wait");
            // The second one runs first.
            let rows = [
                ("b", "s-b", "bravo in full", "started"),
                ("a", "s-a", "alpha in full", "queued"),
            ];
            if row_first {
                desk.list(&rows);
                desk.start(Some("b"));
            } else {
                desk.start(Some("b"));
                desk.list(&rows);
            }
            assert_eq!(desk.prompts(), ["bravo"], "{row_first} {named}");
            desk.start(Some("a"));
            desk.list(&[("a", "s-a", "alpha in full", "started")]);
            assert_eq!(desk.prompts(), ["bravo", "alpha"], "{row_first} {named}");
        }
    }
}

/// An edited prompt can start before any list names it.
#[test]
fn an_edited_prompt_that_starts_at_once_is_shown_as_edited() {
    let mut desk = Desk::new();
    desk.submit("alpha", "s");
    desk.list(&[("a", "s", "alpha in full", "queued")]);
    desk.select("a");
    desk.act(QueueIntent::BeginEdit);
    desk.act(QueueIntent::SaveEdit("alpha two".into()));
    desk.answer(QueueAction::Edit, "a", "sub-1", "a2", Status::Queued);
    assert_eq!(desk.state.queue.selection, aid("a2"), "still the same row");
    desk.start(Some("a2"));
    assert_eq!(desk.prompts(), ["alpha two"]);
    // The old text is gone for good.
    desk.start(None);
    assert_eq!(desk.prompts(), ["alpha two"]);
}

#[test]
fn a_steer_from_another_screen_is_shown_once() {
    let steering = with_status(A, "steering");
    let mut desk = Desk::with(&[A, B]);
    for _ in 0..2 {
        desk.list(&[steering, B]);
        assert_eq!(desk.said(), ["⤷ steer: \"alpha\""]);
    }
    let view = desk.state.queue.view(true);
    let texts = |rows: &[talaria_core::queue::QueuedRow]| -> Vec<String> {
        rows.iter().map(|row| row.text.clone()).collect()
    };
    assert_eq!(texts(&view.steering), ["alpha"]);
    assert_eq!(texts(&view.rows), ["bravo"], "it no longer waits");

    // One's own is shown when Hermes takes it, not when the list comes first.
    let mut desk = Desk::with(&[A, B]);
    desk.select("a");
    desk.act(QueueIntent::Steer);
    desk.list(&[steering, B]);
    assert!(desk.said().is_empty());
    desk.answer(QueueAction::Steer, "a", "", "a", Status::Started);
    let said = desk.said();
    assert_eq!(said.len(), 1);
    assert!(said[0].starts_with("⤷ steer: \"alpha\" · sent"), "{said:?}");
    assert_eq!(desk.state.queue.selection, aid("b"), "the next one");
}

#[test]
fn a_steer_that_did_not_get_through_is_back_in_its_place() {
    let mut desk = Desk::with(&[with_status(A, "steering"), B]);
    let before = desk.said().len();
    desk.list(&[A, B]);
    let said = desk.said();
    assert!(said[before].contains("back in the queue in its place"));
    assert_eq!(desk.waiting(), ["alpha", "bravo"]);
}

#[test]
fn a_removal_that_came_too_late_says_what_happened() {
    let mut desk = Desk::with(&[A]);
    desk.select("a");
    desk.act(QueueIntent::Remove);
    desk.answer(QueueAction::Remove, "a", "", "a", Status::Started);
    assert_eq!(
        desk.said(),
        ["That prompt had just started, so Hermes stopped it."]
    );
    assert!(!desk.state.queue.busy());
    assert!(desk.state.queue.take_returned().is_empty(), "it ran");
}

#[test]
fn the_edit_title_names_the_place_of_the_prompt() {
    let mut desk = Desk::with(&[A, B, C]);
    for (row, place) in [("a", 1), ("b", 2), ("c", 3)] {
        desk.select(row);
        desk.act(QueueIntent::BeginEdit);
        assert_eq!(desk.state.queue.view(true).editing, Some((place, 3)));
        desk.act(QueueIntent::CancelEdit);
        assert_eq!(desk.state.queue.view(true).editing, None);
    }
}

#[test]
fn the_selection_walks_the_waiting_prompts_and_stops_at_the_ends() {
    let mut desk = Desk::with(&[A, B, C]);
    let mut seen = Vec::new();
    for direction in [
        Direction::Up,
        Direction::Up,
        Direction::Up,
        Direction::Up,
        Direction::Down,
        Direction::Down,
        Direction::Down,
    ] {
        desk.act(QueueIntent::Select(direction));
        seen.push(desk.state.queue.view(true).selected.unwrap());
    }
    assert_eq!(seen, [2, 1, 0, 0, 1, 2, 2]);
    desk.act(QueueIntent::Leave);
    assert_eq!(desk.state.queue.view(true).selected, None);
}

#[test]
fn the_wait_is_shown_from_the_first_full_minute() {
    let mut desk = Desk::new();
    desk.state.queue.observe_time(1_000);
    desk.list(&[A, with_status(B, "steering"), with_status(C, "started")]);
    let minutes = |desk: &Desk| -> Vec<(String, u64)> {
        let ages = desk.state.queue.view(true).waiting_ages;
        ages.into_iter()
            .map(|(id, age)| (id.0, age.minutes))
            .collect()
    };
    assert!(!desk.state.queue.observe_time(60_999));
    assert!(minutes(&desk).is_empty());
    assert!(desk.state.queue.observe_time(61_000));
    assert_eq!(minutes(&desk), [("a".into(), 1)], "only what waits");
    assert!(!desk.state.queue.observe_time(120_000));
    assert!(desk.state.queue.observe_time(121_000));
    assert_eq!(minutes(&desk), [("a".into(), 2)]);
}

// --- lists that come late -------------------------------------------------------------------

/// A list that was overtaken must not bring a removed prompt back or hide a new one.
#[test]
fn an_older_list_does_not_replace_a_newer_one() {
    use hermes_contract::canonical_events::SessionInfoFrame;
    let frame = |rows: &[Row<'_>], epoch: i64, generation: Option<i64>| SessionInfoFrame {
        pending: Some(
            rows.iter()
                .enumerate()
                .map(|(at, row)| serde_json::from_value(wire(at, row)).expect("row"))
                .collect(),
        ),
        authority_epoch: Some(epoch),
        execution_generation: generation,
        ..SessionInfoFrame::default()
    };
    let mut queue = talaria_core::queue::QueueState::default();
    let mut applied = |epoch, generation, seq| {
        queue
            .apply_fanout(&frame(&[A], epoch, generation), EPOCH, seq)
            .applied
    };
    assert!(applied(2, Some(5), 10));
    assert!(!applied(2, Some(5), 10), "the same once more");
    assert!(!applied(2, Some(5), 9), "an older one");
    assert!(!applied(2, Some(4), 11), "from an older turn");
    assert!(!applied(1, Some(9), 11), "from an older gateway");
    // A list without a turn number does not lower what is known.
    assert!(applied(2, None, 11));
    assert!(!applied(2, Some(4), 12));
    assert!(applied(2, Some(5), 12));
    // A new gateway counts its turns anew.
    assert!(applied(3, Some(1), 13));
    assert!(!applied(2, Some(9), 14));

    let changes = queue.apply_fanout(&frame(&[], 3, Some(1)), EPOCH, 15);
    assert_eq!(changes.removed, [AdmissionId("a".into())]);
}

#[test]
fn what_left_the_queue_is_told_apart_from_what_runs() {
    use hermes_contract::canonical_events::SessionInfoFrame;
    let mut queue = talaria_core::queue::QueueState::default();
    let mut list = |rows: &[Row<'_>], seq| {
        let pending = rows
            .iter()
            .enumerate()
            .map(|(at, row)| serde_json::from_value(wire(at, row)).expect("row"))
            .collect();
        let frame = SessionInfoFrame {
            pending: Some(pending),
            ..SessionInfoFrame::default()
        };
        queue.apply_fanout(&frame, EPOCH, seq)
    };
    let last: Row<'_> = ("d", "in-d", "delta", "started");
    let first = list(
        &[
            A,
            with_status(B, "unknown"),
            with_status(C, "steering"),
            last,
        ],
        1,
    );
    let started: Vec<_> = first.started.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(started, ["delta"], "a steer is no turn of its own");
    let still = list(
        &[A, with_status(B, "unknown"), with_status(C, "steering")],
        2,
    );
    assert!(still.removed.is_empty(), "{:?}", still.removed);
    let one: Vec<_> = list(&[A, with_status(B, "unknown")], 3).removed;
    assert_eq!(one, [AdmissionId("c".into())]);
    list(
        &[
            A,
            with_status(B, "unknown"),
            with_status(C, "steering"),
            last,
        ],
        4,
    );
    let gone: Vec<_> = list(&[], 5).removed.into_iter().map(|id| id.0).collect();
    assert_eq!(gone, ["a", "b", "c"], "a turn that ran did not leave");
}

// --- words ----------------------------------------------------------------------------------

#[test]
fn every_refusal_of_a_waiting_prompt_is_explained() {
    use QueueAction::{Edit, Move, Remove, Resume, SendNow, Steer, SteerText, Submit};
    for (reason, actions, words) in [
        (
            "not_found",
            vec![Edit, Remove, Steer],
            "no longer in the queue",
        ),
        ("stale_generation", vec![Remove], "already started"),
        (
            "stale_generation",
            vec![SteerText],
            "queued as the next prompt",
        ),
        (
            "stale_generation",
            vec![Steer, Move],
            "turn has already ended",
        ),
        (
            "permission_denied",
            vec![Edit, Resume],
            "does not let this client",
        ),
        ("queue_full", vec![Move, SendNow], "cannot be moved now"),
        ("admission_started", vec![Edit], "press Enter to send it"),
        ("admission_started", vec![Move, Steer], "not changed"),
        ("admission_conflict", vec![Edit, Move], "Try again"),
        (
            "steer_unavailable",
            vec![Steer],
            "stays queued in its place",
        ),
        (
            "execution_not_ready",
            vec![SteerText],
            "cannot take a steer yet",
        ),
        (
            "unsupported_control",
            vec![SteerText],
            "does not accept steering",
        ),
        (
            "unsupported_control",
            vec![Move, Remove],
            "does not offer that",
        ),
        ("unsupported_control", vec![Resume], "Upgrade Hermes"),
        ("unknown_method", vec![Resume], "Upgrade Hermes"),
    ] {
        for action in actions {
            let text = refusal_notice(action, reason).unwrap_or_default();
            assert!(text.contains(words), "{reason} {action:?}: {text}");
            assert_eq!(refusal_notice(Submit, reason), None, "said elsewhere");
        }
    }
    // One that this Talaria does not know is shown as Hermes said it.
    for (detail, shown) in [
        (None, "Hermes refused: odd"),
        (Some(""), "Hermes refused: odd"),
        (Some("because"), "Hermes refused: odd because"),
    ] {
        let mut desk = Desk::with(&[A]);
        desk.select("a");
        desk.act(QueueIntent::Remove);
        update(
            &mut desk.state,
            Event::QueueCallRefused {
                action: Remove,
                admission_id: aid("a"),
                reason: "odd".into(),
                detail: detail.map(str::to_owned),
            },
        );
        assert_eq!(desk.said(), [shown]);
        assert!(!desk.state.queue.busy());
        assert_eq!(desk.waiting(), ["alpha"], "it still waits");
    }
}

#[test]
fn a_long_prompt_is_named_by_its_first_sixty_characters() {
    let exact = "é".repeat(60);
    assert_eq!(preview(&exact), exact);
    assert_eq!(preview(&"é".repeat(61)), format!("{}…", "é".repeat(59)));
    assert_eq!(preview("one\ntwo"), "one");
}

/// What Hermes queues for the agent itself is not shown as if the person had typed it.
#[test]
fn a_result_in_the_queue_is_told_from_a_prompt() {
    let kind = |text: &str, automation: bool, hidden: bool| {
        let mut row = wire(0, &("a", "in-a", text, "queued"));
        row["automation"] = json!(automation);
        if hidden {
            row["display_kind"] = json!("hidden");
        }
        let mut desk = Desk::new();
        desk.info(json!({"pending": [row], "running": true}));
        desk.state.queue.rows[0].display_kind
    };
    assert_eq!(kind("[IMPORTANT: hello", false, false), None);
    assert_eq!(kind("hello", false, true), Some("hidden"));
    for (text, expected) in [
        ("\n[ASYNC DELEGATION 1] done", "async_delegation_complete"),
        ("[IMPORTANT: Background process 7 ended", "process_complete"),
        ("[IMPORTANT: a background process ended", "process_complete"),
        ("[IMPORTANT: read this", "internal_notification"),
        ("A background process ended", "internal_notification"),
    ] {
        assert_eq!(kind(text, true, false), Some(expected), "{text}");
    }
}

/// While such a prompt can still be removed, the conversation does not hold what it carries.
#[test]
fn what_a_waiting_prompt_carries_counts_only_once_it_runs() {
    let skill = "[IMPORTANT: The user has invoked the \"talaria-workflows\" skill, indicating they want you to follow its instructions. The full skill content is loaded below.]\n\n# Guide\n\nThe user has provided the following instruction alongside the skill invocation: fix it";
    let model = format!(
        "{}\nSession model: model-b on provider-a",
        talaria_core::hivecode::follow_up_text("fix it")
    );
    for (status, waits) in [
        ("queued", true),
        ("unknown", true),
        ("started", false),
        ("steering", false),
    ] {
        let desk = Desk::with(&[B, ("a", "in-a", skill, status)]);
        assert_eq!(desk.state.queue.skill_waiting(), waits, "{status}");
        assert!(!desk.state.queue.model_waiting(), "it names no model");
        let desk = Desk::with(&[B, ("a", "in-a", &model, status)]);
        assert_eq!(desk.state.queue.model_waiting(), waits, "{status}");
        assert!(!desk.state.queue.skill_waiting(), "it carries no skill");
    }
    assert!(!Desk::with(&[A, B]).state.queue.skill_waiting());
    // Sent, and in no list yet.
    for text in [skill, &model] {
        let mut desk = Desk::new();
        let carried = |desk: &Desk| {
            let queue = &desk.state.queue;
            (queue.skill_waiting(), queue.model_waiting())
        };
        update(
            &mut desk.state,
            Event::SubmitCommand {
                text: text.into(),
                display: "fix it".into(),
                submission_id: "s".into(),
            },
        );
        assert_eq!(carried(&desk), (text == skill, text != skill));
        desk.start(None);
        assert_eq!(carried(&desk), (false, false));
    }
}

// --- answers that belong to something else --------------------------------------------------

fn not_delivered(text: &str) -> Event {
    let answer = json!({
        "authority_epoch": 1, "execution_generation": 1, "delivered": false,
        "status": "rejected", "text": text,
    });
    Event::SteerResult(
        hermes_contract::schemas::CanonicalCorrectionResult::CorrectionAck(
            serde_json::from_value(answer).expect("an answer to a steer"),
        ),
    )
}

/// The answer to a typed steer comes while a prompt is being removed. The one does not end the
/// other, and each text that has to be sent again gets a name of its own.
#[test]
fn the_answer_to_a_steer_leaves_another_call_alone() {
    let mut desk = Desk::with(&[A]);
    desk.select("a");
    desk.act(QueueIntent::Remove);
    let mut names = Vec::new();
    for text in ["one", "two"] {
        let effects = update(&mut desk.state, not_delivered(text));
        assert!(desk.state.queue.busy(), "the removal is still awaited");
        match &effects[..] {
            [
                Effect::SendPrompt {
                    text: sent,
                    submission_id,
                    ..
                },
            ] => {
                assert_eq!(sent, text);
                names.push(submission_id.clone());
            }
            other => panic!("{other:?}"),
        }
    }
    assert_ne!(names[0], names[1]);
}

/// The service reports every change as an edit. The words for a move are used only for the move
/// that is under way.
#[test]
fn a_refusal_is_worded_for_the_call_it_belongs_to() {
    let refused = |start: QueueIntent, admission: &str| {
        let mut desk = Desk::with(&[A, B]);
        desk.select("b");
        desk.act(start);
        desk.refuse(QueueAction::Edit, admission, "queue_full");
        desk.said().remove(0)
    };
    let moved = "prompts cannot be moved now";
    let edited = "the edit could not be saved";
    let up = QueueIntent::Move(Direction::Up);
    assert!(refused(up.clone(), "a").contains(moved));
    assert!(refused(up, "b").contains(edited));
    assert!(refused(QueueIntent::Remove, "b").contains(edited));
}

/// Hermes answers a prompt that this session does not remember. An empty prompt is not sent.
#[test]
fn an_unknown_prompt_without_an_answer_is_not_sent_as_an_empty_one() {
    let mut desk = Desk::new();
    desk.lost(QueueAction::Submit, "", "never");
    assert!(desk.due(QueueAction::Submit, "never").is_empty());
    assert_eq!(desk.said().len(), 1);
    assert!(desk.state.queue.take_returned().is_empty());
}

// --- more on what is shown ------------------------------------------------------------------

#[test]
fn a_prompt_that_was_shown_is_not_shown_again_by_a_later_turn() {
    for listed in [true, false] {
        let mut desk = Desk::new();
        desk.submit("alpha", "s-a");
        desk.answer(QueueAction::Submit, "", "s-a", "a", Status::Queued);
        if listed {
            desk.list(&[("a", "s-a", "alpha in full", "started")]);
        }
        desk.start(Some("a"));
        // A turn whose prompt Hermes does not name.
        desk.start(None);
        assert_eq!(desk.prompts(), ["alpha"], "{listed}");
    }
}

#[test]
fn a_prompt_that_already_ran_when_the_session_was_opened_is_not_shown_again() {
    let mut desk = Desk::new();
    let pending = |rows: &[Row<'_>]| -> Vec<_> {
        rows.iter()
            .enumerate()
            .map(|(at, row)| serde_json::from_value(wire(at, row)).expect("row"))
            .collect()
    };
    let rows = [with_status(A, "started"), with_status(B, "steering"), C];
    desk.state
        .queue
        .apply_snapshot(&pending(&rows), 1, 1, EPOCH, desk.seq);
    desk.list(&rows);
    desk.start(Some("a"));
    assert!(desk.prompts().is_empty(), "it is in the conversation");
    assert!(desk.said().is_empty(), "so is the steer");
    desk.start(Some("c"));
    assert_eq!(desk.prompts(), ["charlie"], "this one is new");
}

#[test]
fn a_list_that_cannot_be_read_is_reported_once_and_changes_nothing() {
    let mut desk = Desk::with(&[A]);
    for _ in 0..2 {
        desk.info(json!({"pending": [{"admission_id": 7}]}));
        assert_eq!(desk.said().len(), 1, "{:?}", desk.said());
        assert_eq!(desk.waiting(), ["alpha"]);
    }
}

#[test]
fn a_steer_from_elsewhere_is_shown_while_one_of_ones_own_is_on_its_way() {
    let mut desk = Desk::with(&[A, B]);
    desk.select("a");
    desk.act(QueueIntent::Steer);
    desk.list(&[A, with_status(B, "steering")]);
    assert_eq!(desk.said(), ["⤷ steer: \"bravo\""]);
}

/// The steer's answer was lost, and the prompt has run as a turn of its own since.
#[test]
fn a_prompt_that_ran_is_not_said_to_be_back_in_the_queue() {
    let mut desk = Desk::with(&[A]);
    desk.select("a");
    desk.act(QueueIntent::Steer);
    desk.lost(QueueAction::Steer, "a", "");
    desk.list(&[with_status(A, "started")]);
    assert!(desk.said().is_empty(), "{:?}", desk.said());
}

/// "Send now" needs the prompts in front to make room.
#[test]
fn a_draft_cannot_be_sent_now_past_a_prompt_that_cannot_move() {
    for movable in [true, false] {
        let mut desk = Desk::with(&[A]);
        desk.state.queue.rows[0].controls.replace = movable;
        assert_eq!(
            desk.act(QueueIntent::SendDraftNow("urgent".into())).len(),
            1
        );
        let sent = desk.answer(QueueAction::Submit, "", "sub-1", "u", Status::Queued);
        if movable {
            assert_eq!(replaces(&sent), [("a", "sub-1-1", "alpha")]);
        } else {
            assert!(sent.is_empty());
            assert_eq!(
                desk.said(),
                ["Hermes does not offer that action for this prompt. \"alpha\""]
            );
        }
    }
}

/// The removal of one's own prompt is confirmed before any list named it.
#[test]
fn a_removed_prompt_comes_back_even_if_no_list_named_it() {
    let mut desk = Desk::new();
    desk.submit("alpha", "s-a");
    desk.submit("bravo", "s-b");
    desk.answer(QueueAction::Submit, "", "s-a", "a", Status::Queued);
    desk.answer(QueueAction::Submit, "", "s-b", "b", Status::Queued);
    update(
        &mut desk.state,
        Event::QueueCallResult {
            action: QueueAction::Remove,
            admission_id: aid("b"),
            submission_id: None,
            result: receipt("b", Status::Terminal, Some("cancelled")),
        },
    );
    assert_eq!(desk.state.queue.take_returned(), ["bravo in full"]);
}

#[test]
fn an_edit_and_the_selection_follow_their_prompt() {
    let mut desk = Desk::with(&[A, B, C]);
    desk.select("b");
    desk.act(QueueIntent::BeginEdit);
    desk.list(&[B, C]);
    assert!(desk.state.queue.edit.is_some(), "another prompt left");
    desk.list(&[with_status(B, "steering"), C]);
    assert!(desk.state.queue.edit.is_none(), "it no longer waits");

    // The selected prompt goes, seen before the removal is answered: the next one is selected.
    let mut desk = Desk::with(&[A, B, C]);
    desk.select("b");
    desk.act(QueueIntent::Remove);
    desk.list(&[A, C]);
    assert_eq!(desk.state.queue.selection, aid("c"));
}

#[test]
fn a_wait_ends_with_the_turn_and_survives_a_reconnect() {
    let mut desk = Desk::new();
    desk.state.queue.observe_time(1_000);
    desk.list(&[A, B]);
    desk.state.queue.observe_time(121_000);
    desk.list(&[with_status(A, "started"), B]);
    let ages = |queue: &talaria_core::queue::QueueState| -> Vec<(String, u64)> {
        let ages = queue.view(true).waiting_ages;
        ages.into_iter()
            .map(|(id, age)| (id.0, age.minutes))
            .collect()
    };
    assert_eq!(ages(&desk.state.queue), [("b".into(), 2)]);

    // The session is opened anew, two minutes on.
    let mut again = Desk::new();
    again.state.queue.observe_time(121_000);
    again.list(&[B, C]);
    again
        .state
        .queue
        .carry_waiting_from(&desk.state.queue.clone());
    again.state.queue.observe_time(181_000);
    let kept = ages(&again.state.queue);
    assert!(kept.contains(&("b".into(), 3)), "{kept:?}");
}

/// A changed prompt is a new one in Hermes. Between the two the list can hold neither.
#[test]
fn the_selection_waits_for_the_changed_prompt() {
    let mut desk = Desk::with(&[A, B, C]);
    desk.select("b");
    desk.act(QueueIntent::BeginEdit);
    desk.act(QueueIntent::SaveEdit("bravo two".into()));
    desk.list(&[A, C]);
    assert_eq!(desk.state.queue.selection, aid("b"));
    desk.answer(QueueAction::Edit, "b", "sub-1", "b2", Status::Queued);
    desk.list(&[A, C, ("b2", "sub-1", "bravo two", "queued")]);
    assert_eq!(desk.state.queue.selection, aid("b2"));
}

/// A row names the program that sent it, and never this window.
#[test]
fn a_row_names_the_program_that_sent_it() {
    let row = |id: &str, input: &str, client: Value| {
        let mut row = wire(0, &(id, input, "hello", "queued"));
        row["client"] = client;
        row
    };
    let mut result = row("result", "in-4", json!({"name": "build-bot"}));
    result["automation"] = json!(true);
    let pending = [
        row(
            "bot",
            "in-1",
            json!({"name": "build-bot", "version": "1.0", "kind": "webapp"}),
        ),
        row(
            "own",
            "talaria-0123-7",
            json!({"name": "talaria", "kind": "tui"}),
        ),
        row(
            "window",
            "talaria-4567-1",
            json!({"name": "talaria", "kind": "tui"}),
        ),
        row("plain", "in-3", Value::Null),
        result,
    ];
    let mut desk = Desk::new();
    desk.info(json!({"pending": pending, "running": true}));
    let mut view = desk.state.queue.view(true);
    view.leave_out_own("talaria-0123-");
    let named: Vec<(&str, &str)> = view
        .sent_by
        .iter()
        .map(|(id, name)| (id.0.as_str(), name.as_str()))
        .collect();
    assert_eq!(named, [("bot", "build-bot"), ("window", "talaria")]);
    // A row that left takes its name along.
    desk.list(&[]);
    assert!(desk.state.queue.view(true).sent_by.is_empty());
}

fn typed_cells(state: &SessionState, text: &str) -> usize {
    let is_it = |cell: &&Cell| matches!(cell, Cell::User(user) if user.text == text);
    state.cells().iter().filter(is_it).count()
}

/// A prompt that the person took back is forgotten, and what stands on the screen stays there.
#[test]
fn a_prompt_that_was_taken_back_is_forgotten_without_a_word() {
    let mut state = SessionState::empty(SessionId::new(SESSION));
    let submit = |id: &str| Event::Submit {
        text: "hello".into(),
        display: "hello".into(),
        submission_id: id.into(),
        attachments: Vec::new(),
    };
    update(&mut state, submit("s1"));
    let cells = state.cells().len();
    let dropped = Event::SubmitDropped {
        submission_id: "s1".into(),
    };
    assert!(update(&mut state, dropped).is_empty());
    assert_eq!(state.cells().len(), cells);
    assert!(state.queue.ledger.is_empty());
    // A turn that starts now is not taken for that prompt.
    update(&mut state, ev(1, "message.start", json!({})));
    assert_eq!(typed_cells(&state, "hello"), 1);
}

/// A session read again from Hermes learns of a prompt whose cell the screen already shows.
#[test]
fn a_prompt_on_the_screen_is_carried_into_a_session_read_again() {
    let mut fresh = SessionState::empty(SessionId::new(SESSION));
    talaria_core::session::reducer::restore_submit(&mut fresh, "hello", "hello", "s1", &[]);
    assert_eq!(typed_cells(&fresh, "hello"), 1);
    assert!(fresh.queue.ledger.contains_key(&SubmissionId("s1".into())));
    let admitted = Event::SubmitDropped {
        submission_id: "s1".into(),
    };
    update(&mut fresh, admitted);
    assert_eq!(typed_cells(&fresh, "hello"), 1);
}
