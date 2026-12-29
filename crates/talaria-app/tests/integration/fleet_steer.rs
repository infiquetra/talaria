//! Words from the fleet view for a running turn, against a gateway: what is sent, what the turn
//! does with it, and what the view hears.

use crate::fake_fleet::FakeFleetSink;
use crate::mock_gateway::{StandaloneGateway, data_snapshot};

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use talaria_app::fleet_actions::{PeekReport, PeekSetup, PeekWorker};
use talaria_app::launch::{Launch, StartMode};
use talaria_app::peek::PeekTimeouts;
use talaria_core::directory::rows::RowKey;
use talaria_core::fleet_view::{FleetViewEffect, FleetViewInput, SteerInput, SteerOutcome};
use tokio::sync::mpsc;

const SESSION: &str = "local-3f2a";
const WORDS: &str = "use the other branch";
const LONG: Duration = Duration::from_secs(20);

fn row() -> RowKey {
    RowKey {
        profile: "fixture".to_owned(),
        session_id: SESSION.to_owned(),
    }
}

struct Desk {
    _home: tempfile::TempDir,
    gateway: StandaloneGateway,
    worker: PeekWorker,
    reports: mpsc::UnboundedReceiver<PeekReport>,
    generation: i64,
    seq: u64,
    epoch: Value,
}

fn worker(home: &Path, reports: mpsc::UnboundedSender<PeekReport>) -> PeekWorker {
    PeekWorker::start(PeekSetup {
        launch: Launch {
            mode: StartMode::New,
            model: None,
            provider: None,
            effort: None,
            profile: "fixture".to_owned(),
            folder: PathBuf::from("."),
            record: None,
            bench_replay: None,
            no_ensure: true,
        },
        home: home.to_path_buf(),
        fleet: Arc::new(FakeFleetSink::new()),
        next_submission_id: Box::new(|| "talaria-0123456789abcdef-7".to_owned()),
        timeouts: PeekTimeouts::scaled_for_tests(),
        reports: Some(reports),
    })
}

fn ack(status: &str, generation: i64) -> Value {
    json!({
        "status": status, "text": WORDS, "execution_generation": generation,
        "authority_epoch": 1, "submission_id": "steer-1",
    })
}

impl Desk {
    /// A peek of a session whose turn runs, or whose turn is over.
    async fn open(running: bool) -> Desk {
        let home = tempfile::tempdir().expect("home");
        let gateway = StandaloneGateway::start(home.path());
        let mut snapshot = data_snapshot("running_turn.json");
        snapshot["session_id"] = json!(SESSION);
        snapshot["stored_session_id"] = json!(SESSION);
        snapshot["running"] = json!(running);
        let generation = snapshot["execution_generation"]
            .as_i64()
            .expect("generation");
        let seq = snapshot["last_sequence"].as_u64().expect("sequence");
        let epoch = snapshot["replay_epoch"].clone();
        gateway.add_session_snapshot(snapshot);
        let (sender, reports) = mpsc::unbounded_channel();
        let worker = worker(home.path(), sender);
        worker
            .run(FleetViewEffect::OpenPeek(row()))
            .await
            .expect("the peek opens");
        Desk {
            _home: home,
            gateway,
            worker,
            reports,
            generation,
            seq,
            epoch,
        }
    }

    async fn event(&mut self, name: &str, payload: Value) {
        self.seq += 1;
        let params = json!({
            "type": name, "session_id": SESSION, "seq": self.seq, "replay_epoch": self.epoch,
            "authority_epoch": 1, "execution_generation": self.generation, "payload": payload,
        });
        self.gateway.send_event_params(params).await;
    }

    async fn steer(&self) {
        let inputs = self.worker.run(FleetViewEffect::SendSteer {
            key: row(),
            text: WORDS.to_owned(),
        });
        assert!(inputs.await.expect("the worker runs").is_empty());
    }

    /// The next thing the view hears about the words.
    async fn news(&mut self) -> SteerInput {
        let next = async {
            loop {
                match self.reports.recv().await.expect("the worker runs") {
                    PeekReport::Input(FleetViewInput::Steer(input)) => return *input,
                    _ => continue,
                }
            }
        };
        tokio::time::timeout(LONG, next)
            .await
            .expect("news of the words")
    }

    async fn outcome(&mut self) -> SteerOutcome {
        match self.news().await {
            SteerInput::Done { key, outcome } => {
                assert_eq!(key, row());
                outcome
            }
            other => panic!("{other:?}"),
        }
    }

    fn no_prompt(&self) {
        assert!(self.gateway.requests("prompt.submit").is_empty());
    }
}

#[tokio::test]
async fn the_words_go_to_the_running_turn_and_the_view_hears_when_it_goes_on() {
    let mut desk = Desk::open(true).await;
    let generation = desk.generation;
    desk.gateway
        .push_method_result("session.steer", ack("queued", generation));
    desk.steer().await;
    assert_eq!(desk.outcome().await, SteerOutcome::HandedOver);
    let calls = desk.gateway.requests("session.steer");
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].params,
        json!({"session_id": SESSION, "text": WORDS, "execution_generation": generation})
    );
    let tool = json!({"tool_id": "t1", "name": "terminal", "context": "make"});
    desk.event("tool.start", tool.clone()).await;
    assert_eq!(desk.news().await, SteerInput::Step(row()));
    desk.event("tool.complete", tool).await;
    desk.event("message.delta", json!({"text": "As you say."}))
        .await;
    assert_eq!(desk.news().await, SteerInput::Read(row()));
    // The peek shows it like a steer that was typed in the session.
    let frame = tokio::time::timeout(LONG, async {
        loop {
            if let Some(PeekReport::Frame(frame)) = desk.reports.recv().await
                && format!("{:?}", frame.state.cells()).contains("As you say.")
            {
                return frame;
            }
        }
    });
    let cells = format!("{:?}", frame.await.expect("a frame").state.cells());
    assert!(
        cells.contains("⤷ steer:") && cells.contains(WORDS),
        "{cells}"
    );
    desk.no_prompt();
}

#[tokio::test]
async fn words_for_a_last_answer_come_back_and_nothing_is_sent() {
    let mut desk = Desk::open(true).await;
    let generation = desk.generation;
    desk.gateway
        .push_method_result("session.steer", ack("queued", generation));
    desk.steer().await;
    assert_eq!(desk.outcome().await, SteerOutcome::HandedOver);
    desk.event("message.delta", json!({"text": "Done."})).await;
    desk.event(
        "message.complete",
        json!({"text": "Done.", "status": "complete"}),
    )
    .await;
    assert_eq!(
        desk.news().await,
        SteerInput::Returned {
            key: row(),
            text: WORDS.to_owned(),
            certain: true
        }
    );
    desk.no_prompt();
}

/// Hermes makes one more request with the words behind the answer, so they must not come back.
#[tokio::test]
async fn a_request_that_hermes_adds_has_the_words() {
    let mut desk = Desk::open(true).await;
    let generation = desk.generation;
    desk.gateway
        .push_method_result("session.steer", ack("queued", generation));
    desk.steer().await;
    assert_eq!(desk.outcome().await, SteerOutcome::HandedOver);
    desk.event("message.delta", json!({"text": "Done."})).await;
    let end = json!({"text": "", "already_streamed": true});
    desk.event("message.interim", end).await;
    desk.event("agent.step", json!({"iteration": 1})).await;
    assert_eq!(desk.news().await, SteerInput::Step(row()));
    desk.event("message.delta", json!({"text": "As you say."}))
        .await;
    assert_eq!(desk.news().await, SteerInput::Read(row()));
    desk.no_prompt();
}

/// Tools that ran while the call waited came before the words, and say nothing about them.
#[tokio::test]
async fn what_happened_before_the_answer_is_no_step_after_it() {
    let mut desk = Desk::open(true).await;
    let generation = desk.generation;
    desk.gateway.push_method_result_after(
        "session.steer",
        Duration::from_millis(700),
        ack("queued", generation),
    );
    let steer = desk.worker.run(FleetViewEffect::SendSteer {
        key: row(),
        text: WORDS.to_owned(),
    });
    desk.gateway.wait_for_request("session.steer", 0).await;
    let tool = json!({"tool_id": "t1", "name": "terminal", "context": "make"});
    desk.event("tool.start", tool.clone()).await;
    desk.event("tool.complete", tool).await;
    steer.await.expect("the worker runs");
    assert_eq!(desk.outcome().await, SteerOutcome::HandedOver);
    desk.event("message.delta", json!({"text": "Done."})).await;
    desk.event(
        "message.complete",
        json!({"text": "Done.", "status": "complete"}),
    )
    .await;
    assert!(matches!(
        desk.news().await,
        SteerInput::Returned { certain: true, .. }
    ));
}

#[tokio::test]
async fn without_a_turn_no_call_is_made() {
    let mut desk = Desk::open(false).await;
    desk.steer().await;
    assert_eq!(desk.outcome().await, SteerOutcome::NothingRuns);
    assert!(desk.gateway.requests("session.steer").is_empty());
    desk.no_prompt();
}

#[tokio::test]
async fn refusals_and_silence_are_told_apart() {
    let refused = |reason: &str| SteerOutcome::Refused {
        reason: reason.to_owned(),
    };
    enum Reply {
        Error(i64, &'static str),
        Silence,
    }
    for (reply, outcome) in [
        (
            Reply::Error(4090, "stale_generation"),
            refused("stale_generation"),
        ),
        (
            Reply::Error(-32601, "unknown_method"),
            SteerOutcome::Unsupported,
        ),
        (Reply::Silence, SteerOutcome::Unknown),
    ] {
        let mut desk = Desk::open(true).await;
        match reply {
            Reply::Error(code, reason) => {
                desk.gateway
                    .script_error("session.steer", None, code, reason);
            }
            Reply::Silence => desk.gateway.set_silent("session.steer", true),
        }
        desk.steer().await;
        assert_eq!(desk.outcome().await, outcome);
        assert_eq!(
            desk.gateway.requests("session.steer").len(),
            1,
            "one call only"
        );
        desk.no_prompt();
    }
}

/// The peek went elsewhere while the turn had the words. The stored row tells what became of them.
#[tokio::test]
async fn a_peek_that_comes_back_knows_whether_the_words_were_read() {
    for read in [true, false] {
        let mut desk = Desk::open(true).await;
        let generation = desk.generation;
        desk.gateway
            .push_method_result("session.steer", ack("queued", generation));
        desk.steer().await;
        assert_eq!(desk.outcome().await, SteerOutcome::HandedOver);
        desk.worker
            .run(FleetViewEffect::ClosePeek)
            .await
            .expect("closed");
        let mut snapshot = data_snapshot("running_turn.json");
        snapshot["session_id"] = json!(SESSION);
        snapshot["stored_session_id"] = json!(SESSION);
        snapshot["running"] = json!(false);
        if read {
            let stored = json!({
                "role": "user", "display_kind": "steer", "text": WORDS,
                "display_metadata": {"submission_id": "steer-1"},
            });
            for rows in ["messages", "display_messages"] {
                if let Some(rows) = snapshot[rows].as_array_mut() {
                    rows.push(stored.clone());
                }
            }
        }
        desk.gateway.add_session_snapshot(snapshot);
        desk.worker
            .run(FleetViewEffect::OpenPeek(row()))
            .await
            .expect("open again");
        let news = desk.news().await;
        if read {
            assert_eq!(news, SteerInput::Read(row()));
        } else {
            assert!(matches!(news, SteerInput::Returned { .. }), "{news:?}");
        }
    }
}
