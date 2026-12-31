//! What a finished turn cost, asked of Hermes for the person's own status command.
//!
//! The receipts have the form Hermes 1.1.1 answers with. Its cost and its result tokens are
//! running totals of the session; `usage` beside the result counts the turn alone.

use crate::mock_gateway;

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use hermes_client::liveness::LinkEvent;
use hermes_client::{Decoded, Generation, Inbound, decode_frame};
use mock_gateway::{Behavior, StandaloneGateway};
use serde_json::{Value, json};
use talaria_app::app::{
    AppEffect, AppMessage, AppState, ComposerDeadline, Outcome, RunSetup, Screen, StatusHost,
    UserAction, View, run, update,
};
use talaria_app::launch::{Launch, StartMode};
use talaria_app::sessions::OpenedSession;
use talaria_core::session::{Cell, CostStatus, TurnCost, TurnReceipt, TurnState};
use tokio::sync::mpsc;

const SESSION: &str = "local-session-1";
const OTHER: &str = "local-session-2";

fn receipt(
    session: &str,
    admission: &str,
    totals: (u64, u64, f64),
    turn: (u64, u64),
    status: &str,
) -> Value {
    json!({
        "admission_id": admission, "authority_epoch": 1, "execution_generation": 3,
        "outcome": "completed", "ref": {"profile_id": "fixture", "session_id": session},
        "result": {
            "_messages_are_turn_suffix": true, "api_calls": 1, "auxiliary_usage": {},
            "cache_read_tokens": 0, "cache_write_tokens": 0, "completed": true,
            "cost_source": "provider_models_api", "cost_status": status, "error": null,
            "estimated_cost_usd": totals.2, "failed": false, "failure_reason": null,
            "final_response": "ok", "input_tokens": totals.0, "interrupted": false,
            "messages": [{"role": "assistant", "content": "ok"}], "model": "fake",
            "output_tokens": totals.1, "partial": false, "provider": "custom",
            "service_tier": null, "total_tokens": totals.0 + totals.1, "usage_limit": null
        },
        "sequence": 5, "status": "terminal",
        "usage": {
            "input_tokens": turn.0, "output_tokens": turn.1, "total_tokens": turn.0 + turn.1
        }
    })
}

fn estimated(usd: f64) -> Option<TurnCost> {
    Some(TurnCost {
        usd,
        status: CostStatus::Estimated,
    })
}

// ---------------------------------------------------------------------------------------------
// The state alone
// ---------------------------------------------------------------------------------------------

fn opened(session: &str) -> OpenedSession {
    let mut value: Value = serde_json::from_str(include_str!("../data/running_turn.json")).unwrap();
    value["session_id"] = json!(session);
    value["stored_session_id"] = json!(session);
    OpenedSession::from_snapshot(serde_json::from_value(value).unwrap())
}

fn open(state: &mut AppState, session: &str) {
    update(
        state,
        AppMessage::Opened {
            opened: opened(session),
            notice: None,
        },
    );
}

fn app(status_command: bool) -> AppState {
    let mut state = AppState::new("turn-receipts");
    state.status_command = status_command;
    open(&mut state, SESSION);
    state
}

/// Deliver one event of a session. The snapshot ends at sequence 6.
fn event(
    state: &mut AppState,
    session: &str,
    seq: u64,
    admission: Option<&str>,
    generation: Option<i64>,
    name: &str,
) -> Vec<(String, String)> {
    let mut params = json!({
        "type": name, "session_id": session, "seq": seq, "replay_epoch": "epoch-1",
        "authority_epoch": 1,
        "payload": {"text": "ok", "status": "complete", "usage": {}}
    });
    if let Some(admission) = admission {
        params["admission_id"] = json!(admission);
    }
    if let Some(generation) = generation {
        params["execution_generation"] = json!(generation);
    }
    let frame = json!({"jsonrpc": "2.0", "method": "event", "params": params});
    let Decoded::Inbound(item @ Inbound::Event(_)) =
        decode_frame(Generation(1), frame.to_string().as_bytes(), &mut |_| {
            panic!("no request was sent")
        })
    else {
        panic!("{name} does not decode")
    };
    asked(&update(
        state,
        AppMessage::Link(LinkEvent::Inbound {
            item,
            replayed: false,
        }),
    ))
}

/// The session and the turn of every receipt that has to be asked for.
fn asked(effects: &[AppEffect]) -> Vec<(String, String)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::TurnReceipt {
                session_id,
                admission_id,
            } => Some((session_id.clone(), admission_id.clone())),
            _ => None,
        })
        .collect()
}

fn answer(state: &mut AppState, session: &str, admission: &str, receipt: &Value) {
    update(
        state,
        AppMessage::TurnReceipt {
            session_id: session.into(),
            admission_id: admission.into(),
            receipt: TurnReceipt::read(receipt, session, admission),
        },
    );
}

fn cost(state: &AppState) -> Option<TurnCost> {
    state.view().state.expect("a session").turn_costs().cost()
}

#[test]
fn the_end_of_a_turn_asks_once_and_only_for_a_status_command() {
    let mut state = app(true);
    let end = |state: &mut AppState, seq| {
        event(
            state,
            SESSION,
            seq,
            Some("adm-1"),
            Some(2),
            "message.complete",
        )
    };
    assert_eq!(end(&mut state, 7), [(SESSION.into(), "adm-1".into())]);
    assert_eq!(end(&mut state, 8), [], "the same end again");
    // The rows of prompts that never ran, and a turn that Hermes has no receipt for.
    assert_eq!(
        event(
            &mut state,
            SESSION,
            9,
            Some("adm-2"),
            None,
            "message.complete"
        ),
        []
    );
    event(&mut state, SESSION, 10, None, Some(3), "message.start");
    assert_eq!(
        event(&mut state, SESSION, 11, None, Some(3), "message.complete"),
        []
    );

    let mut state = app(false);
    assert_eq!(end(&mut state, 7), [], "nobody reads the cost");
}

#[test]
fn a_late_receipt_reaches_its_own_turn_or_nowhere() {
    let mut state = app(true);
    event(
        &mut state,
        SESSION,
        7,
        Some("a"),
        Some(2),
        "message.complete",
    );
    event(&mut state, SESSION, 8, Some("b"), Some(3), "message.start");
    let first = receipt(SESSION, "a", (100, 10, 0.2), (100, 10), "estimated");
    answer(&mut state, SESSION, "a", &first);
    assert_eq!(cost(&state), None, "the next turn runs");
    event(
        &mut state,
        SESSION,
        9,
        Some("b"),
        Some(3),
        "message.complete",
    );
    assert_eq!(cost(&state), None, "its own receipt is on its way");
    let second = receipt(SESSION, "b", (300, 30, 0.5), (200, 20), "estimated");
    answer(&mut state, SESSION, "b", &second);
    assert_eq!(cost(&state), estimated(0.3));
}

#[test]
fn a_session_in_the_background_keeps_its_cost_to_itself() {
    let mut state = app(true);
    open(&mut state, OTHER);
    // The turn of the session that is not in front ends.
    assert_eq!(
        event(
            &mut state,
            SESSION,
            7,
            Some("a"),
            Some(2),
            "message.complete"
        ),
        [(SESSION.into(), "a".into())]
    );
    let first = receipt(SESSION, "a", (100, 10, 0.2), (100, 10), "estimated");
    answer(&mut state, SESSION, "a", &first);
    assert_eq!(state.view().session_id, Some(OTHER));
    assert_eq!(cost(&state), None, "another session's cost");
    // Its receipt under the other session's name says nothing about it either.
    answer(&mut state, OTHER, "a", &first);
    assert_eq!(cost(&state), None);
    let key = talaria_core::directory::rows::RowKey {
        profile: state.profile.clone(),
        session_id: SESSION.into(),
    };
    let kept = &state.retained_session(&key).expect("kept open").state;
    assert_eq!(kept.turn_costs().cost(), estimated(0.2));
}

#[test]
fn a_session_opened_again_takes_no_answer_from_before() {
    let mut state = app(true);
    event(
        &mut state,
        SESSION,
        7,
        Some("a"),
        Some(2),
        "message.complete",
    );
    // A new snapshot replaces the state, for example after a gap in the events.
    open(&mut state, SESSION);
    let first = receipt(SESSION, "a", (100, 10, 0.2), (100, 10), "estimated");
    answer(&mut state, SESSION, "a", &first);
    assert_eq!(cost(&state), None);
}

// ---------------------------------------------------------------------------------------------
// The whole loop
// ---------------------------------------------------------------------------------------------

/// What the last draw showed, and every cost any draw showed.
#[derive(Default)]
struct Seen {
    session: bool,
    running: bool,
    finished: usize,
    cost: Option<TurnCost>,
    costs: Vec<TurnCost>,
    written: Vec<String>,
}

type Shown = Arc<Mutex<Seen>>;

struct Recorder {
    shown: Shown,
    status_command: bool,
}

impl ComposerDeadline for Recorder {
    fn tick(&mut self, _now: Instant) {}

    fn next_tick(&self) -> Option<Instant> {
        None
    }
}

impl StatusHost for Recorder {
    fn on_tick(&mut self, _now: Instant) {}

    fn next_wake(&self, _now: Instant) -> Option<Instant> {
        None
    }

    fn shutdown(&mut self) -> impl Future<Output = ()> + Send {
        std::future::ready(())
    }
}

impl Screen for Recorder {
    type Input = UserAction;

    fn status_command(&self) -> bool {
        self.status_command
    }

    fn input(&mut self, input: UserAction, _view: &View<'_>, _now: Instant) -> Vec<UserAction> {
        vec![input]
    }

    fn draw(&mut self, view: &View<'_>) {
        let mut seen = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        seen.session = view.session_id.is_some();
        let Some(state) = view.state else { return };
        let running = state.turn() == &TurnState::Running;
        if seen.running && !running {
            seen.finished += 1;
        }
        seen.running = running;
        seen.cost = state.turn_costs().cost();
        if let Some(cost) = seen.cost
            && seen.costs.last() != Some(&cost)
        {
            seen.costs.push(cost);
        }
    }

    fn commit_lines(&mut self, lines: Vec<String>) {
        let mut seen = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        seen.written.extend(lines);
    }

    fn commit_context(&mut self, _block: &talaria_app::context::ContextBlock) {}

    fn commit_cells(&mut self, cells: &[Cell]) {
        let mut seen = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        seen.written
            .extend(cells.iter().filter_map(|cell| match cell {
                Cell::Notice(notice) => Some(notice.text.clone()),
                _ => None,
            }));
    }

    fn load_draft(&mut self, _text: &str) {}

    fn restore(&mut self) {}
}

struct Driver<'a> {
    gateway: &'a StandaloneGateway,
    inputs: mpsc::UnboundedSender<UserAction>,
    shown: Shown,
}

impl Driver<'_> {
    async fn until(&self, what: &str, check: impl Fn(&Seen) -> bool) {
        let limit = Instant::now() + Duration::from_secs(20);
        while !check(&self.shown.lock().unwrap_or_else(PoisonError::into_inner)) {
            assert!(Instant::now() < limit, "timed out waiting for {what}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    async fn start(&self, turn: i64) {
        let admission = format!("adm-{turn}");
        self.gateway
            .send_stream_event("message.start", &admission, turn + 1, json!({}))
            .await;
        self.until("the turn to run", |seen| seen.running).await;
    }

    async fn end(&self, turn: usize) {
        let admission = format!("adm-{turn}");
        let payload = json!({"text": "ok", "status": "complete", "usage": {}});
        self.gateway
            .send_stream_event("message.complete", &admission, turn as i64 + 1, payload)
            .await;
        self.until("the turn to end", |seen| seen.finished == turn)
            .await;
    }

    fn receipts(&self) -> Vec<Value> {
        self.gateway
            .requests("prompt.receipt")
            .into_iter()
            .map(|seen| seen.params)
            .collect()
    }
}

/// Run the loop on an idle session while the script drives it, then quit.
async fn drive<F>(
    status_command: bool,
    prepare: impl FnOnce(&StandaloneGateway),
    script: F,
) -> Shown
where
    F: AsyncFnOnce(&Driver<'_>),
{
    let home = tempfile::tempdir().expect("home");
    let folder = tempfile::tempdir().expect("folder");
    let gateway = StandaloneGateway::start(home.path());
    let mut snapshot = mock_gateway::data_snapshot("running_turn.json");
    let folder: PathBuf = std::fs::canonicalize(folder.path()).expect("folder");
    snapshot["running"] = json!(false);
    snapshot["execution_generation"] = json!(1);
    snapshot["info"]["cwd"] = json!(folder.display().to_string());
    gateway.set_resume_snapshot(snapshot);
    prepare(&gateway);
    let launch = Launch {
        mode: StartMode::Resume(Some(SESSION.into())),
        model: None,
        provider: None,
        effort: None,
        profile: "fixture".to_string(),
        folder,
        record: None,
        bench_replay: None,
        no_ensure: true,
    };
    let setup = RunSetup {
        remote_gateway: false,
        remote_host: None,
        herdr: None,
        user_home: Some(gateway.home().to_path_buf()),
        home: gateway.home().to_path_buf(),
        launch_id: "0123456789abcdef".to_string(),
        preopened: None,
        list_title: None,
        notices: Vec::new(),
        keys: BTreeMap::new(),
        fleet: None,
    };
    let shown = Shown::default();
    let mut screen = Recorder {
        shown: shown.clone(),
        status_command,
    };
    let (inputs, receiver) = mpsc::unbounded_channel();
    let driver = Driver {
        gateway: &gateway,
        inputs,
        shown: shown.clone(),
    };
    let quit = std::cell::Cell::new(None);
    let script = async {
        driver
            .until("the session to open", |seen| seen.session)
            .await;
        script(&driver).await;
        quit.set(Some(Instant::now()));
        driver.inputs.send(UserAction::Quit).expect("it runs");
    };
    let running = tokio::time::timeout(
        Duration::from_secs(60),
        run(launch, setup, &mut screen, receiver),
    );
    // The loop first: see the note in `session_flow`.
    let (outcome, ()) = tokio::join!(biased; running, script);
    let outcome: Outcome = outcome.expect("the loop ends");
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    let took = quit.get().expect("it was asked to quit").elapsed();
    assert!(took < Duration::from_secs(5), "quitting took {took:?}");
    shown
}

#[tokio::test(flavor = "multi_thread")]
async fn each_finished_turn_shows_its_own_cost() {
    let turns = [
        ("adm-1", (100_000, 600, 0.106), (100_000, 600), 0.106),
        ("adm-2", (400_000, 2_100, 0.421), (300_000, 1_500), 0.315),
        ("adm-3", (500_000, 2_600, 0.526), (100_000, 500), 0.105),
    ];
    let shown = drive(
        true,
        |gateway| {
            for (admission, totals, turn, _) in turns {
                gateway.push_method_result(
                    "prompt.receipt",
                    receipt(SESSION, admission, totals, turn, "estimated"),
                );
            }
        },
        async |driver| {
            for (number, (_, _, _, usd)) in turns.into_iter().enumerate() {
                driver.start(number as i64 + 1).await;
                driver
                    .until("no cost while it runs", |seen| seen.cost.is_none())
                    .await;
                driver.end(number + 1).await;
                driver
                    .until("the cost of the turn", |seen| seen.cost == estimated(usd))
                    .await;
            }
            let expected: Vec<Value> = turns
                .iter()
                .map(|(admission, ..)| {
                    json!({"session_id": SESSION, "admission_id": admission, "include_result": true})
                })
                .collect();
            assert_eq!(driver.receipts(), expected, "one request for each turn");
        },
    )
    .await;
    let seen = shown.lock().unwrap();
    let costs: Vec<f64> = seen.costs.iter().map(|cost| cost.usd).collect();
    assert_eq!(costs, [0.106, 0.315, 0.105], "and no other was ever drawn");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_status_command_no_receipt_is_asked_for() {
    drive(
        false,
        |_| {},
        async |driver| {
            for turn in 1..=2 {
                driver.start(turn).await;
                driver.end(turn as usize).await;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert_eq!(driver.receipts(), Vec::<Value>::new());
        },
    )
    .await;
}

/// `drive` also measures that quitting waits for no answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_hermes_that_never_answers_holds_up_no_turn_and_no_quit() {
    let shown = drive(
        true,
        |gateway| gateway.set_silent("prompt.receipt", true),
        async |driver| {
            for turn in 1..=3_i64 {
                let before = Instant::now();
                driver.start(turn).await;
                driver.end(turn as usize).await;
                let took = before.elapsed();
                assert!(took < Duration::from_secs(5), "turn {turn} took {took:?}");
            }
            driver
                .gateway
                .wait_request("prompt.receipt", 2, Duration::from_secs(10))
                .expect("the third turn is asked for as well");
            assert_eq!(driver.receipts().len(), 3);
        },
    )
    .await;
    assert_eq!(shown.lock().unwrap().costs, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_receipt_shows_no_cost_in_a_later_turn() {
    let late = Duration::from_millis(700);
    let shown = drive(
        true,
        |gateway| {
            gateway.push_method_result_after(
                "prompt.receipt",
                late,
                receipt(SESSION, "adm-1", (100, 10, 0.2), (100, 10), "estimated"),
            );
            gateway.push_method_result_after(
                "prompt.receipt",
                late,
                receipt(SESSION, "adm-2", (300, 30, 0.5), (200, 20), "estimated"),
            );
        },
        async |driver| {
            driver.start(1).await;
            driver.end(1).await;
            driver.start(2).await;
            tokio::time::sleep(late * 2).await;
            driver.end(2).await;
            driver
                .until("the second turn's cost", |seen| seen.cost == estimated(0.3))
                .await;
        },
    )
    .await;
    assert_eq!(shown.lock().unwrap().costs.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gateway_that_refuses_the_receipt_is_not_asked_again_and_says_nothing() {
    for behavior in [
        Behavior::FailCode {
            code: -32601,
            message: "unknown method: prompt.receipt".into(),
            reason: Some("unknown_method".into()),
        },
        Behavior::Refuse("not_found".into()),
    ] {
        let named = format!("{behavior:?}");
        let shown = drive(
            true,
            |gateway| gateway.set_behavior("prompt.receipt", behavior),
            async |driver| {
                driver.start(1).await;
                driver.end(1).await;
                driver
                    .gateway
                    .wait_request("prompt.receipt", 0, Duration::from_secs(10))
                    .expect("it was asked for");
                tokio::time::sleep(Duration::from_millis(500)).await;
                assert_eq!(driver.receipts().len(), 1, "{named}");
            },
        )
        .await;
        let seen = shown.lock().unwrap();
        assert_eq!(seen.costs, [], "{named}");
        for line in &seen.written {
            let line = line.to_lowercase();
            assert!(
                !line.contains("receipt") && !line.contains("cost"),
                "{named}: {line}"
            );
        }
    }
}
