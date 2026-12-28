//! How long Talaria holds what the advisor models said: for as long as it shows the session.
//! Hermes does not store it, so a session read again from Hermes comes back without it.

use crate::mock_gateway::recorded_resume_snapshot;

use hermes_client::liveness::LinkEvent;
use hermes_contract::events::EventFrame;
use serde_json::{Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, update};
use talaria_app::sessions::OpenedSession;
use talaria_core::session::Cell;

const FIRST: &str = "local-first";
const SECOND: &str = "local-second";

fn snapshot(id: &str, sequence: u64, running: bool, more: Vec<Value>) -> Value {
    let mut snapshot = recorded_resume_snapshot();
    snapshot["session_id"] = json!(id);
    snapshot["stored_session_id"] = json!(id);
    snapshot["prompts"] = json!([]);
    snapshot["running"] = json!(running);
    snapshot["last_sequence"] = json!(sequence);
    snapshot["execution_generation"] = json!(3);
    if let Some(rows) = snapshot["display_messages"].as_array_mut() {
        rows.extend(more);
    }
    snapshot
}

fn opened(snapshot: &Value) -> OpenedSession {
    OpenedSession::from_snapshot(serde_json::from_value(snapshot.clone()).expect("a snapshot"))
}

fn open(state: &mut AppState, snapshot: &Value) -> Vec<AppEffect> {
    update(
        state,
        AppMessage::Opened {
            opened: opened(snapshot),
            notice: None,
        },
    )
}

fn play(state: &mut AppState, first: u64, frames: Vec<(&str, Value)>) -> Vec<AppEffect> {
    let epoch = recorded_resume_snapshot()["replay_epoch"].clone();
    let mut effects = Vec::new();
    for (seq, (kind, payload)) in (first..).zip(frames) {
        let raw = json!({
            "type": kind, "session_id": FIRST, "seq": seq, "replay_epoch": epoch,
            "authority_epoch": 1, "execution_generation": 3, "admission_id": "adm-live",
            "payload": payload,
        });
        effects.extend(update(
            state,
            AppMessage::Link(LinkEvent::Inbound {
                item: hermes_client::Inbound::Event(hermes_client::InboundEvent {
                    generation: hermes_client::Generation(1),
                    frame: EventFrame::from_params(&raw).expect("a frame Hermes sends"),
                    raw,
                }),
                replayed: false,
            }),
        ));
    }
    effects
}

fn advice() -> Vec<(&'static str, Value)> {
    vec![
        ("message.start", json!({})),
        (
            "moa.progress",
            json!({"label": "custom:alpha", "refs_done": 1, "refs_total": 2}),
        ),
        (
            "moa.progress",
            json!({"label": "custom:slow", "refs_done": 2, "refs_total": 2}),
        ),
        (
            "moa.reference",
            json!({"count": 2, "index": 1, "label": "custom:alpha", "text": "Use a queue."}),
        ),
        (
            "moa.reference",
            json!({"count": 2, "index": 2, "label": "custom:slow", "text": "Use a lock."}),
        ),
        ("moa.aggregating", json!({"aggregator": "custom:agg"})),
    ]
}

fn answer() -> Vec<(&'static str, Value)> {
    vec![
        ("message.delta", json!({"text": "A queue it is."})),
        (
            "message.complete",
            json!({"status": "complete", "text": "A queue it is."}),
        ),
    ]
}

fn receipts(state: &AppState) -> Vec<String> {
    state.opened.as_ref().map_or_else(Vec::new, |opened| {
        opened
            .state
            .cells()
            .iter()
            .filter_map(|cell| match cell {
                Cell::Council(council) => Some(council.receipt()),
                _ => None,
            })
            .collect()
    })
}

fn says(effects: &[AppEffect], text: &str) -> bool {
    effects.iter().any(|effect| {
        matches!(effect, AppEffect::CommitLines(lines) if lines.iter().any(|line| line.contains(text)))
    })
}

const RECEIPT: &str = "council: 2 of 2 answered, written by custom:agg";

#[test]
fn council_receipt_is_committed_once_and_goes_when_the_session_is_read_again() {
    let mut state = AppState::new("0123456789abcdef");
    open(&mut state, &snapshot(FIRST, 0, false, Vec::new()));
    let mut effects = play(&mut state, 20, advice());
    effects.extend(play(&mut state, 26, answer()));
    assert_eq!(receipts(&state), [RECEIPT]);
    let cells = state.opened.as_ref().expect("open").state.cells().to_vec();
    let committed = effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::CommitCells(range) => Some(range.clone()),
            _ => None,
        })
        .flatten()
        .filter(|at| matches!(cells.get(*at), Some(Cell::Council(_))))
        .count();
    assert_eq!(committed, 1, "the receipt reaches scrollback once");

    // Another session, and back: Talaria reads the first one from Hermes again.
    let reply = json!({"role": "assistant", "text": "A queue it is."});
    open(&mut state, &snapshot(SECOND, 0, false, Vec::new()));
    assert!(receipts(&state).is_empty());
    open(&mut state, &snapshot(FIRST, 27, false, vec![reply]));
    assert!(receipts(&state).is_empty(), "nothing is made up");
    assert!(
        state
            .opened
            .as_ref()
            .expect("open")
            .state
            .council()
            .is_none()
    );
}

#[test]
fn council_receipt_does_not_make_a_gap_print_the_conversation_again() {
    let mut state = AppState::new("0123456789abcdef");
    open(&mut state, &snapshot(FIRST, 0, false, Vec::new()));
    play(&mut state, 20, advice());
    play(&mut state, 26, answer());
    let effects = update(
        &mut state,
        AppMessage::Recovered(Ok(opened(&snapshot(
            FIRST,
            30,
            false,
            vec![
                json!({"role": "assistant", "text": "A queue it is."}),
                json!({"role": "user", "text": "And one more thing."}),
            ],
        )))),
    );
    assert!(!says(&effects, "Transcript refreshed"), "{effects:#?}");
    // The session was read again, so what the advisors said is gone from it. The row in the
    // scrollback stays.
    assert!(receipts(&state).is_empty());
}

#[test]
fn council_of_the_running_turn_survives_a_gap() {
    let mut state = AppState::new("0123456789abcdef");
    open(&mut state, &snapshot(FIRST, 0, false, Vec::new()));
    play(&mut state, 20, advice());
    let prompt = json!({"role": "user", "text": "Which way?"});
    let effects = update(
        &mut state,
        AppMessage::Recovered(Ok(opened(&snapshot(FIRST, 30, true, vec![prompt])))),
    );
    assert!(!says(&effects, "Transcript refreshed"), "{effects:#?}");
    assert!(receipts(&state).is_empty());
    play(&mut state, 31, answer());
    assert_eq!(receipts(&state), [RECEIPT]);
}

#[test]
fn council_that_ends_in_the_background_leaves_no_receipt() {
    let mut state = AppState::new("0123456789abcdef");
    open(&mut state, &snapshot(FIRST, 0, false, Vec::new()));
    play(&mut state, 20, advice()[..2].to_vec());
    open(&mut state, &snapshot(SECOND, 0, false, Vec::new()));
    // Hermes sends no council frame for a session that is not in front.
    let rows = vec![
        json!({"role": "user", "text": "Which way?"}),
        json!({"role": "assistant", "text": "A queue it is."}),
    ];
    open(&mut state, &snapshot(FIRST, 40, false, rows));
    assert!(receipts(&state).is_empty());

    // Back while the turn still runs: the old count is not shown as if it were the present one.
    let mut state = AppState::new("0123456789abcdef");
    open(&mut state, &snapshot(FIRST, 0, false, Vec::new()));
    play(&mut state, 20, advice()[..2].to_vec());
    open(&mut state, &snapshot(SECOND, 0, false, Vec::new()));
    let prompt = json!({"role": "user", "text": "Which way?"});
    open(&mut state, &snapshot(FIRST, 40, true, vec![prompt]));
    let session = &state.opened.as_ref().expect("open").state;
    assert!(
        session
            .council()
            .is_none_or(|council| council.waiting().is_none())
    );
    play(&mut state, 41, answer());
    assert!(receipts(&state).is_empty());
}
