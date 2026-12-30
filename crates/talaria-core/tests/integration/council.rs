//! The advisor models of a Mixture of Agents turn: the count while they work, and the receipt.
//!
//! The payloads have the shape of frames recorded from stock Hermes 1.1.1.

use crate::events::{EPOCH, SESSION, ev, ev_gen};

use hermes_contract::schemas::CanonicalSnapshot;
use serde_json::{Value, json};
use talaria_core::session::reducer::update_live;
use talaria_core::session::state::TurnStep;
use talaria_core::session::{
    Cell, CouncilCell, Event, NoticeKind, SessionId, SessionState, TurnState, Verdict, update,
};

const REFUSED: &str = "[failed: Error code: 400 - {'error': {'message': 'refuse says no'}}]";

/// Feeds frames with rising sequence numbers.
struct Turn {
    state: SessionState,
    seq: u64,
}

impl Turn {
    fn new() -> Self {
        let mut turn = Self {
            state: SessionState::empty(SessionId::new(SESSION)),
            seq: 0,
        };
        turn.send("message.start", json!({}));
        turn
    }

    fn send(&mut self, name: &str, payload: Value) -> &mut Self {
        self.seq += 1;
        update_live(
            &mut self.state,
            ev(self.seq, name, payload),
            self.seq * 1_000,
        );
        self
    }

    fn progress(&mut self, label: &str, done: i64, total: i64) -> &mut Self {
        self.send("moa.progress", progress(label, done, total))
    }

    fn reference(&mut self, index: i64, count: i64, label: &str, text: &str) -> &mut Self {
        self.send("moa.reference", reference(index, count, label, text))
    }

    /// Two advisors answer and one is refused, in the order Hermes sends it.
    fn round(&mut self, aggregator: &str) -> &mut Self {
        for (name, payload) in round(aggregator) {
            self.send(name, payload);
        }
        self
    }

    fn tool(&mut self, id: &str) -> &mut Self {
        self.send(
            "tool.start",
            json!({"tool_id": id, "name": "read_file", "args": {"path": "README.md"}}),
        )
        .send(
            "tool.complete",
            json!({"tool_id": id, "name": "read_file", "result": "hello", "is_error": false}),
        )
    }

    fn done(&mut self, text: &str) -> &mut Self {
        self.send(
            "message.complete",
            json!({"text": text, "status": "complete", "outcome": "completed"}),
        )
    }

    fn receipts(&self) -> Vec<String> {
        councils(&self.state)
            .into_iter()
            .map(CouncilCell::receipt)
            .collect()
    }

    fn step(&self) -> Option<(u64, u64, Option<String>)> {
        match self.state.step() {
            Some(TurnStep::Advisors(progress)) => {
                Some((progress.done, progress.total, progress.last))
            }
            _ => None,
        }
    }
}

fn progress(label: &str, done: i64, total: i64) -> Value {
    json!({"label": label, "refs_done": done, "refs_total": total})
}

fn reference(index: i64, count: i64, label: &str, text: &str) -> Value {
    json!({"count": count, "index": index, "label": label, "text": text})
}

fn phase(aggregator: &str, total: i64) -> Value {
    json!({"aggregator": aggregator, "phase": "aggregator", "refs_done": total, "refs_total": total})
}

fn round(aggregator: &str) -> Vec<(&'static str, Value)> {
    vec![
        ("moa.progress", progress("custom:refuse", 1, 3)),
        ("moa.progress", progress("custom:alpha", 2, 3)),
        ("moa.progress", progress("custom:slow", 3, 3)),
        (
            "moa.reference",
            reference(1, 3, "custom:alpha", "Use a queue."),
        ),
        (
            "moa.reference",
            reference(2, 3, "custom:slow", "Use a lock."),
        ),
        ("moa.reference", reference(3, 3, "custom:refuse", REFUSED)),
        ("moa.phase", phase(aggregator, 3)),
        ("moa.aggregating", json!({"aggregator": aggregator})),
    ]
}

fn councils(state: &SessionState) -> Vec<&CouncilCell> {
    state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::Council(council) => Some(&**council),
            _ => None,
        })
        .collect()
}

#[test]
fn council_count_follows_the_last_progress_frame() {
    let mut turn = Turn::new();
    assert_eq!(turn.step(), None);
    turn.progress("custom:refuse", 1, 3);
    assert_eq!(turn.step(), Some((1, 3, Some("custom:refuse".into()))));
    turn.progress("custom:alpha", 2, 3);
    assert_eq!(turn.step(), Some((2, 3, Some("custom:alpha".into()))));
    // Hermes's other lines do not hide the count while the advisors work.
    turn.send("thinking.delta", json!({"text": "pondering..."}));
    turn.send(
        "status.update",
        json!({"kind": "lifecycle", "text": "Something else"}),
    );
    assert_eq!(turn.step(), Some((2, 3, Some("custom:alpha".into()))));
    turn.progress("custom:slow", 3, 3);
    assert_eq!(turn.step(), Some((3, 3, Some("custom:slow".into()))));
    turn.reference(1, 3, "custom:alpha", "Use a queue.");
    assert_eq!(turn.step(), None, "the texts are here");
    assert!(
        councils(&turn.state).is_empty(),
        "no receipt before the end"
    );
}

#[test]
fn council_leaves_one_receipt_between_the_reply_and_the_turn_receipt() {
    let mut turn = Turn::new();
    turn.round("custom:agg")
        .send("message.delta", json!({"text": "The final answer."}))
        .done("The final answer.");
    assert_eq!(
        turn.receipts(),
        ["council: 2 of 3 answered, written by custom:agg"]
    );
    assert!(
        matches!(turn.state.cells(), [Cell::Assistant(reply), Cell::Council(_), Cell::Notice(end)]
            if reply.text == "The final answer." && end.kind == NoticeKind::TurnReceipt),
        "{:?}",
        turn.state.cells()
    );
    assert_eq!(turn.state.final_prefix_len(), turn.state.cells().len());
    assert!(turn.state.council().is_none());

    // The next turn has no council and says nothing about one.
    turn.send("message.start", json!({})).done("Hello.");
    assert_eq!(turn.receipts().len(), 1);
}

#[test]
fn council_keeps_every_text_with_its_verdict() {
    let mut turn = Turn::new();
    let texts = [
        "Use a queue.\nThen test it.",
        REFUSED,
        "  \n[SKIPPED: interrupted by user]",
        "",
        " (empty response) ",
        "\u{1b}[31m\u{1b}[0m",
        "I failed: [failed: no] is not at the start.",
    ];
    for (index, text) in (1..).zip(texts) {
        turn.reference(index, 7, "custom:same", text);
    }
    turn.done("Done.");
    assert_eq!(turn.receipts(), ["council: 2 of 7 answered"]);
    let council = councils(&turn.state)[0];
    let verdicts: Vec<Verdict<'_>> = council.rounds[0]
        .answers()
        .map(|(_, advice)| advice.verdict())
        .collect();
    assert_eq!(
        verdicts,
        [
            Verdict::Answered("Use a queue.\nThen test it."),
            Verdict::Failed("Error code: 400 - {'error': {'message': 'refuse says no'}}"),
            Verdict::Skipped("interrupted by user"),
            Verdict::Empty,
            Verdict::Empty,
            Verdict::Empty,
            Verdict::Answered("I failed: [failed: no] is not at the start."),
        ]
    );
}

#[test]
fn council_counts_two_advisors_with_the_same_label_and_text_by_their_place() {
    let mut turn = Turn::new();
    turn.progress("custom:alpha", 1, 3)
        .progress("custom:alpha", 2, 3)
        .progress("custom:empty", 3, 3)
        .reference(1, 3, "custom:alpha", "Use a queue.")
        .reference(2, 3, "custom:alpha", "Use a queue.")
        .reference(3, 3, "custom:empty", "(empty response)")
        .send("moa.aggregating", json!({"aggregator": "custom:agg"}))
        .done("Done.");
    assert_eq!(
        turn.receipts(),
        ["council: 2 of 3 answered, written by custom:agg"]
    );
}

#[test]
fn council_sums_the_rounds_even_when_every_text_is_the_same_again() {
    let mut turn = Turn::new();
    turn.round("custom:agg")
        .send(
            "message.delta",
            json!({"text": "I look at the file first."}),
        )
        .tool("one")
        .progress("custom:refuse", 1, 3);
    assert_eq!(turn.step(), Some((1, 3, Some("custom:refuse".into()))));
    let shown = turn.state.council().and_then(|council| council.current());
    assert_eq!(
        shown.map(|round| round.answers().count()),
        Some(3),
        "the first round stays until the second has a text"
    );
    turn.round("custom:agg").done("The final answer.");
    assert_eq!(
        turn.receipts(),
        ["council: 2 rounds, 4 of 6 answered, written by custom:agg"]
    );
    assert_eq!(councils(&turn.state)[0].rounds.len(), 2);
}

#[test]
fn council_with_a_tool_but_no_second_round_stays_one_round() {
    let mut turn = Turn::new();
    turn.round("custom:agg")
        .tool("one")
        .tool("two")
        .done("The final answer.");
    assert_eq!(
        turn.receipts(),
        ["council: 2 of 3 answered, written by custom:agg"]
    );
}

#[test]
fn council_of_a_stopped_turn_names_no_writer_though_hermes_named_the_aggregator() {
    let mut turn = Turn::new();
    turn.progress("custom:refuse", 1, 3)
        .progress("custom:alpha", 2, 3);
    update(&mut turn.state, Event::Stop);
    turn.reference(1, 3, "custom:alpha", "Use a queue.")
        .reference(2, 3, "custom:slow", "[skipped: interrupted by user]")
        .reference(3, 3, "custom:refuse", REFUSED)
        .send("moa.phase", phase("custom:agg", 3))
        .send("moa.aggregating", json!({"aggregator": "custom:agg"}))
        .send(
            "message.complete",
            json!({"status": "interrupted", "text": "Operation interrupted: waiting."}),
        );
    assert_eq!(
        turn.receipts(),
        ["council: 1 of 3 answered, no final answer"]
    );
    assert_eq!(councils(&turn.state).len(), 1);
}

#[test]
fn council_of_a_turn_stopped_elsewhere_while_the_answer_streams_names_no_writer() {
    let mut turn = Turn::new();
    turn.round("custom:agg")
        .send("message.delta", json!({"text": "The final"}))
        .send(
            "message.complete",
            json!({"status": "interrupted", "text": "The final"}),
        );
    assert_eq!(
        turn.receipts(),
        ["council: 2 of 3 answered, no final answer"]
    );
}

/// The reply stands below, so "no final answer" would be a guess.
#[test]
fn council_of_a_turn_that_ended_in_a_new_way_says_nothing_about_its_answer() {
    let mut turn = Turn::new();
    turn.round("custom:agg").send(
        "message.complete",
        json!({"status": "something new", "text": "?"}),
    );
    assert_eq!(turn.receipts(), ["council: 2 of 3 answered"]);
}

#[test]
fn council_whose_aggregator_failed_says_no_final_answer() {
    for complete in [
        json!({"status": "error", "text": "The request was rejected.", "failure_reason": "format_error"}),
        // Hermes completes this turn, with a notice of its own as the text.
        json!({"status": "complete", "text": "No reply this time.", "failure_reason": "empty_response"}),
        json!({"status": "complete", "text": ""}),
    ] {
        let mut turn = Turn::new();
        turn.round("custom:agg").send("message.complete", complete);
        assert_eq!(
            turn.receipts(),
            ["council: 2 of 3 answered, no final answer"]
        );
    }
    // The answer is there, only the disk was full.
    let mut turn = Turn::new();
    turn.round("custom:agg").send(
        "message.complete",
        json!({"status": "complete", "text": "Done.", "failure_reason": "disk_full"}),
    );
    assert_eq!(
        turn.receipts(),
        ["council: 2 of 3 answered, written by custom:agg"]
    );
}

#[test]
fn council_answered_by_a_backup_model_does_not_name_the_aggregator() {
    let mut turn = Turn::new();
    turn.round("custom:agg")
        .send(
            "status.update",
            json!({"kind": "fallback", "text": "Model fallback: using backup via custom."}),
        )
        .send("message.delta", json!({"text": "The backup answers."}))
        .done("The backup answers.");
    assert_eq!(
        turn.receipts(),
        ["council: 2 of 3 answered, written by another model"]
    );

    // A preset that is itself the backup is asked after the change, so its aggregator writes.
    let mut turn = Turn::new();
    turn.send(
        "status.update",
        json!({"kind": "fallback", "text": "Model fallback: using council via moa."}),
    )
    .round("custom:agg")
    .done("Done.");
    assert_eq!(
        turn.receipts(),
        ["council: 2 of 3 answered, written by custom:agg"]
    );
}

#[test]
fn council_counts_nothing_twice_when_frames_arrive_twice() {
    // The same sequence numbers again, as after a reconnect.
    let mut turn = Turn::new();
    turn.round("custom:agg");
    for (seq, (name, payload)) in (2..).zip(round("custom:agg")) {
        update(&mut turn.state, ev(seq, name, payload));
    }
    // And with new ones, each at once and all together.
    for (name, payload) in round("custom:agg") {
        turn.send(name, payload.clone()).send(name, payload);
    }
    turn.round("custom:agg").done("Done.");
    assert_eq!(
        turn.receipts(),
        ["council: 2 of 3 answered, written by custom:agg"]
    );
}

#[test]
fn council_is_the_same_in_every_order_of_its_frames() {
    let mut frames = round("custom:agg");
    frames.remove(0);
    let mut orders = Vec::new();
    permute(&mut (0..frames.len()).collect(), 0, &mut orders);
    assert_eq!(orders.len(), 5_040);
    for order in orders {
        let mut turn = Turn::new();
        for index in &order {
            let (name, payload) = &frames[*index];
            turn.send(name, payload.clone());
        }
        turn.done("Done.");
        assert_eq!(
            turn.receipts(),
            ["council: 2 of 3 answered, written by custom:agg"],
            "{order:?}"
        );
    }
}

fn permute(items: &mut Vec<usize>, at: usize, out: &mut Vec<Vec<usize>>) {
    if at == items.len() {
        out.push(items.clone());
        return;
    }
    for other in at..items.len() {
        items.swap(at, other);
        permute(items, at + 1, out);
        items.swap(at, other);
    }
}

#[test]
fn council_survives_missing_fields_and_absurd_numbers() {
    let mut turn = Turn::new();
    for name in [
        "moa.progress",
        "moa.reference",
        "moa.phase",
        "moa.aggregating",
    ] {
        turn.send(name, json!({})).send(name, json!(null));
    }
    turn.done("Done.");
    assert_eq!(
        turn.receipts(),
        ["council: 0 of 1 answered"],
        "one text, and it is empty"
    );

    let mut turn = Turn::new();
    turn.send("moa.progress", json!({"refs_done": 2, "label": "custom:a"}));
    assert_eq!(turn.step(), Some((2, 0, Some("custom:a".into()))));
    turn.send(
        "moa.reference",
        json!({"label": "custom:a", "text": "One."}),
    )
    .send(
        "moa.reference",
        json!({"label": "custom:b", "text": "Two."}),
    )
    .send(
        "moa.reference",
        json!({"label": "custom:b", "text": "Two."}),
    )
    .send("moa.aggregating", json!({}))
    .done("Done.");
    assert_eq!(turn.receipts(), ["council: 2 of 2 answered"]);

    let mut turn = Turn::new();
    turn.progress("a", i64::MAX, i64::MIN)
        .progress("a", -5, -7)
        .send(
            "moa.progress",
            json!({"refs_done": 1.5, "refs_total": "3", "label": 7}),
        )
        .reference(i64::MAX, i64::MAX, "a", "One.")
        .reference(i64::MIN, -1, "b", "Two.")
        .send("moa.reference", json!({"text": "Three."}))
        .tool("one")
        .reference(0, i64::MAX, "a", "Four.")
        .done("Done.");
    assert_eq!(turn.receipts().len(), 1);
}

#[test]
fn council_frames_outside_a_turn_change_nothing() {
    let mut turn = Turn::new();
    turn.done("Done.");
    let before = turn.state.cells().len();
    turn.round("custom:agg");
    assert_eq!(turn.state.cells().len(), before);
    assert!(turn.state.council().is_none());
    assert!(matches!(turn.state.turn(), TurnState::Finished(_)));
}

#[test]
fn council_of_a_turn_without_an_end_claims_no_writer() {
    let mut turn = Turn::new();
    turn.round("custom:agg");
    let mut lost = turn.state.clone();
    lost.abandon_turn();
    assert_eq!(
        councils(&lost)
            .into_iter()
            .map(CouncilCell::receipt)
            .collect::<Vec<_>>(),
        ["council: 2 of 3 answered"]
    );
    assert_eq!(lost.final_prefix_len(), lost.cells().len());

    // A repeated start of the open turn keeps the council; a new turn closes it.
    turn.send("message.start", json!({}));
    assert!(turn.receipts().is_empty() && turn.state.council().is_some());
    turn.seq += 1;
    update(
        &mut turn.state,
        ev_gen(turn.seq, 2, "message.start", json!({})),
    );
    assert_eq!(turn.receipts(), ["council: 2 of 3 answered"]);
    assert!(turn.state.council().is_none());
}

fn snapshot(last_sequence: u64, generation: i64, running: bool, rows: Value) -> SessionState {
    let snapshot: CanonicalSnapshot = serde_json::from_value(json!({
        "authority_epoch": 1, "execution_generation": generation,
        "info": {"desktop_protocol": "hermes-gateway-v1"},
        "last_sequence": last_sequence, "message_count": 1, "messages": [],
        "display_messages": rows, "pending": [], "prompts": [], "replay_epoch": EPOCH,
        "revision": 1, "running": running, "session_id": SESSION,
        "stored_session_id": "stored", "subscription_id": "sub"
    }))
    .expect("a snapshot");
    SessionState::from_snapshot(snapshot)
}

fn asked() -> Value {
    json!([{"role": "user", "text": "Which way?"}])
}

fn asked_and_ran_a_tool() -> Value {
    json!([
        {"role": "user", "text": "Which way?"},
        {"role": "tool", "name": "read_file", "text": "hello", "tool_call_id": "one"}
    ])
}

fn receipts_after(mut state: SessionState, frames: Vec<(&str, Value)>) -> Vec<String> {
    let first = state.cursor().last_seq + 1;
    for (seq, (name, payload)) in (first..).zip(frames) {
        update(&mut state, ev(seq, name, payload));
    }
    councils(&state)
        .into_iter()
        .map(CouncilCell::receipt)
        .collect()
}

#[test]
fn council_survives_reading_the_same_running_turn_again() {
    let done = (
        "message.complete",
        json!({"status": "complete", "text": "Done."}),
    );
    let mut turn = Turn::new();
    turn.round("custom:agg");
    let seen = turn.seq;

    // Nothing was missed.
    let mut fresh = snapshot(seen, 1, true, asked());
    fresh.carry_council_from(&turn.state);
    assert_eq!(
        receipts_after(fresh, vec![done.clone()]),
        ["council: 2 of 3 answered, written by custom:agg"]
    );

    // Frames were missed, but without a tool there was no second round.
    let mut fresh = snapshot(seen + 5, 1, true, asked());
    fresh.carry_council_from(&turn.state);
    assert_eq!(
        receipts_after(fresh, vec![done.clone()]),
        ["council: 2 of 3 answered, written by custom:agg"]
    );

    // A tool ran, so the advisors may have been asked again meanwhile.
    let mut fresh = snapshot(seen + 5, 1, true, asked_and_ran_a_tool());
    fresh.carry_council_from(&turn.state);
    assert_eq!(
        receipts_after(fresh, vec![done.clone()]),
        ["council (seen in part): 2 of 3 answered, written by custom:agg"]
    );

    // Another turn, a finished one or another session takes nothing over.
    for mut fresh in [
        snapshot(seen + 5, 2, true, asked()),
        snapshot(seen + 5, 1, false, asked()),
    ] {
        fresh.carry_council_from(&turn.state);
        assert!(fresh.council().is_none());
    }
    let mut other = SessionState::empty(SessionId::new("another"));
    other.carry_council_from(&turn.state);
    assert!(other.council().is_none());
}

#[test]
fn council_joined_in_the_middle_says_so_only_when_something_may_be_missing() {
    let whole: Vec<(&str, Value)> = round("custom:agg")
        .into_iter()
        .chain([(
            "message.complete",
            json!({"status": "complete", "text": "Done."}),
        )])
        .collect();
    assert_eq!(
        receipts_after(snapshot(3, 1, true, asked()), whole.clone()),
        ["council: 2 of 3 answered, written by custom:agg"]
    );
    assert_eq!(
        receipts_after(snapshot(3, 1, true, asked_and_ran_a_tool()), whole.clone()),
        ["council (seen in part): 2 of 3 answered, written by custom:agg"]
    );
    // The first text went by before this client joined.
    assert_eq!(
        receipts_after(snapshot(3, 1, true, asked()), whole[4..].to_vec()),
        ["council (seen in part): 1 of 3 answered, written by custom:agg"]
    );
}

#[test]
fn council_so_far_holds_the_texts_before_the_turn_ends() {
    let mut turn = Turn::new();
    turn.progress("custom:alpha", 1, 3);
    let id = |state: &SessionState| {
        talaria_core::session::CellId::new(u64::try_from(state.cells().len()).unwrap() + 1)
    };
    let so_far = |turn: &Turn| {
        turn.state
            .council()
            .and_then(|council| council.so_far(id(&turn.state)))
    };
    assert_eq!(so_far(&turn), None);
    turn.round("custom:agg");
    assert_eq!(
        so_far(&turn).map(|cell| cell.receipt()),
        Some("council: 2 of 3 answered".into()),
        "nobody has written an answer yet"
    );
}
