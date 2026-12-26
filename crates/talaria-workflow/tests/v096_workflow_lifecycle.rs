use futures::future::BoxFuture;
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use talaria_workflow::{
    hermes::{PortConfig, Wire, WireError, WireEvent, WireFactory, wire::Cursor},
    journal::{OnUnknown, RunDir, StopSource},
    runner::{RunExit, RunRequest, RunnerEvent, RunnerServices, StopExit, request_stop},
    staffing::{FixtureRosterSource, SystemClock},
};

#[cfg(unix)]
#[test]
fn list_and_find_discover_a_folder_with_only_the_start_lock() {
    use talaria_workflow::runner::{discover_runs, find_run, runs::runner_alive};

    let runs = tempfile::tempdir().unwrap();
    let id = "00000000000000000000000001";
    let folder = runs.path().join(id);
    fs::create_dir(&folder).unwrap();
    let lock = fs::File::create(folder.join("start.lock")).unwrap();
    lock.try_lock().unwrap();

    let rows = discover_runs(runs.path());
    let found = find_run(runs.path(), id);
    assert_eq!(
        rows.len(),
        1,
        "list omitted the folder with a held start lock, find returned {found:?}"
    );
    let row = &rows[0];
    assert_eq!(row.run_id, id);
    assert_eq!(row.status.label(), "starting");
    assert_eq!(serde_json::to_value(row).unwrap()["status"], "starting");
    assert!(!row.status.is_finished());
    assert_eq!(found.unwrap(), folder.canonicalize().unwrap());
    assert!(runner_alive(&folder).unwrap());
}

#[cfg(unix)]
#[test]
fn a_dead_starting_child_leaves_an_interrupted_run_while_its_parent_lives() {
    use std::process::{Command, Stdio};
    use talaria_workflow::{journal::NewManifest, runner::discover_runs};

    let runs = tempfile::tempdir().unwrap();
    let run = RunDir::create(
        runs.path(),
        NewManifest {
            workflow_name: "fixture".into(),
            args: None,
            started_at_ms: 1,
            seed: 0,
            profile: "fixture".into(),
            on_unknown: OnUnknown::Wait,
            talaria_version: "test".into(),
            build: Default::default(),
            hermes: Value::Null,
            roster: Value::Null,
            approval_policy: Value::Null,
        },
        "return null;",
    )
    .unwrap();
    let lock = fs::File::create(run.path().join("start.lock")).unwrap();
    lock.try_lock().unwrap();
    let mut child = Command::new("sleep")
        .arg("60")
        .stdin(Stdio::from(lock))
        .spawn()
        .unwrap();

    // Capture the live classification before killing and reaping the child, even on red.
    let alive = discover_runs(runs.path());
    child.kill().unwrap();
    child.wait().unwrap();
    let dead = discover_runs(runs.path());
    assert_eq!(alive.len(), 1);
    assert_eq!(alive[0].status.as_str(), "starting");
    assert_eq!(dead.len(), 1);
    assert_eq!(dead[0].status.as_str(), "interrupted");
}

const SETTLE_BOUND: Duration = Duration::from_secs(1);

fn test_wait() -> Duration {
    if std::env::var_os("LLVM_PROFILE_FILE").is_some() {
        Duration::from_secs(40)
    } else {
        Duration::from_secs(10)
    }
}

#[derive(Clone, Copy)]
enum DetachReply {
    Accepted,
    Refused,
    Stalled,
}

struct Session {
    label: String,
    interrupted: bool,
}

#[derive(Debug)]
struct Detach {
    params: Map<String, Value>,
    journal_at_send: Vec<Value>,
}

#[derive(Default)]
struct GatewayState {
    folder: Option<PathBuf>,
    sessions: BTreeMap<String, Session>,
    interrupts: BTreeMap<String, Instant>,
    terminal_receipts: Vec<String>,
    detaches: Vec<Detach>,
}

#[derive(Clone)]
struct StopGateway {
    state: Arc<Mutex<GatewayState>>,
    detach_reply: DetachReply,
    large_result: bool,
}

impl WireFactory for StopGateway {
    fn open(&self, _profile: &str) -> BoxFuture<'static, Result<Arc<dyn Wire>, WireError>> {
        let this = Arc::new(self.clone());
        Box::pin(async move { Ok(this as Arc<dyn Wire>) })
    }
}

impl Wire for StopGateway {
    fn call(
        &self,
        method: &'static str,
        params: Map<String, Value>,
        _timeout: Duration,
    ) -> BoxFuture<'static, Result<Value, WireError>> {
        let this = self.clone();
        Box::pin(async move {
            let reply = this.reply(method, params);
            if method == "session.detach" && matches!(this.detach_reply, DetachReply::Stalled) {
                return std::future::pending().await;
            }
            reply
        })
    }

    fn generation(&self) -> u64 {
        1
    }

    fn track(&self, _session_id: &str, _cursor: Cursor) {}
    fn untrack(&self, _session_id: &str) {}
    fn resync(&self, _session_id: &str, _cursor: Cursor) {}
    fn take_events(&self) -> Option<tokio::sync::mpsc::Receiver<WireEvent>> {
        None
    }
}

fn subscription(session: &str) -> String {
    format!("runner-{session}")
}

fn admission(session: &str) -> String {
    format!("admission-{session}")
}

fn snapshot(session: &str) -> Value {
    json!({"session_id":session,"stored_session_id":session,"messages":[],"message_count":0,
        "running":false,"authority_epoch":1,"replay_epoch":"epoch","last_sequence":0,
        "subscription_id":subscription(session),"revision":1,"execution_generation":1,
        "pending":[],"prompts":[],"info":{"desktop_protocol":"hermes-gateway-v1",
        "source":"tool","model":"scripted-model","provider":"scripted"}})
}

fn receipt(session: &str, terminal: bool) -> Value {
    json!({"admission_id":admission(session),"ref":{"profile_id":"fixture","session_id":session},
        "sequence":if terminal {2} else {1},"status":if terminal {"terminal"} else {"started"},
        "outcome":if terminal {Some("cancelled")} else {None},"authority_epoch":1,
        "execution_generation":1})
}

impl StopGateway {
    fn reply(&self, method: &str, params: Map<String, Value>) -> Result<Value, WireError> {
        let mut state = self.state.lock().unwrap();
        let id = params
            .get("session_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        Ok(match method {
            "runtime.describe" => json!({"instance_id":"instance","profile_id":"fixture",
                "authority_epoch":1,"capabilities":["durable-admission-v1","event-replay-v1"],
                "session_create":{"sources":["tool"],"parameters":["request_id","source","model",
                "provider","reasoning","cwd","cwd_explicit","toolsets","skills","max_turns"]}}),
            "session.create" => {
                let id = format!("session-{}", state.sessions.len() + 1);
                state.sessions.insert(
                    id.clone(),
                    Session {
                        label: String::new(),
                        interrupted: false,
                    },
                );
                snapshot(&id)
            }
            "session.resume" => snapshot(id),
            "session.stats" => json!({"total_tokens":0}),
            "session.list" => json!({"sessions":[],"scope":"live"}),
            "prompt.submit" => {
                state.sessions.get_mut(id).unwrap().label = params["text"].as_str().unwrap().into();
                receipt(id, false)
            }
            "session.interrupt" => {
                state.sessions.get_mut(id).unwrap().interrupted = true;
                state.interrupts.insert(id.into(), Instant::now());
                json!({"ref":{"profile_id":"fixture","session_id":id},"instance_id":"instance",
                    "authority_epoch":1,"revision":1,"execution_generation":1,"execution_state":"running"})
            }
            "prompt.receipt" => {
                let session = &state.sessions[id];
                let terminal = session.interrupted && session.label == "confirmed";
                let mut value = receipt(id, terminal);
                if terminal {
                    state.terminal_receipts.push(id.into());
                    if params["include_result"] == true {
                        let text = if self.large_result {
                            "x".repeat(512 * 1024)
                        } else {
                            String::new()
                        };
                        value["result"] = json!({"final_response":text,"completed":false,"failed":true,
                            "turn_exit_reason":"cancelled"});
                    }
                }
                value
            }
            "session.detach" => {
                let journal_at_send = records(state.folder.as_ref().unwrap());
                let reply = json!({"session_id":id,"subscription_id":params["subscription_id"],
                    "detached":!matches!(self.detach_reply, DetachReply::Refused)});
                state.detaches.push(Detach {
                    params,
                    journal_at_send,
                });
                reply
            }
            _ => return Err(WireError::Other(format!("unexpected method: {method}"))),
        })
    }
}

fn records(folder: &Path) -> Vec<Value> {
    fs::read_to_string(folder.join("journal.jsonl"))
        .unwrap()
        .split_inclusive('\n')
        .filter(|line| line.ends_with('\n'))
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

struct StoppedRun {
    _temp: tempfile::TempDir,
    runs: PathBuf,
    folder: PathBuf,
    state: Arc<Mutex<GatewayState>>,
    stop: StopExit,
    exit: RunExit,
    finished: Instant,
}

async fn stop_run(
    two_sessions: bool,
    detach_reply: DetachReply,
    block_settlement: bool,
) -> StoppedRun {
    use talaria_workflow::runner::run_new_with_services;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let source = root.join("stop.js");
    let script = if two_sessions {
        "return await parallel([() => agent('confirmed', {label:'confirmed'}), () => agent('uncertain', {label:'uncertain'})]);"
    } else {
        "return await agent('confirmed', {label:'confirmed'});"
    };
    fs::write(
        &source,
        format!(
            "export const meta = {{name:'stop',description:'workflow stop fixture'}};\n{script}\n"
        ),
    )
    .unwrap();
    let staffing = root.join("staffing.toml");
    fs::write(&staffing, "version = 1\n[defaults]\ntier = 'first'\n[tiers.first]\nmodel = 'scripted-model'\nprovider = 'scripted'\n[limits]\nmax_in_flight = 2\n").unwrap();
    let runs = root.join("runs");
    let request = RunRequest {
        script: source,
        approved_plan: None,
        approved_charter: None,
        approved_commit: None,
        args: Value::Null,
        profile: "fixture".into(),
        session_model: None,
        staffing: Some(staffing),
        cwd: root.to_owned(),
        budget_tokens: None,
        budget_usd: None,
        on_unknown: OnUnknown::Wait,
        runs_dir: runs.clone(),
        workflows_dir: root.join("workflows"),
        talaria_version: "test".into(),
        build: Default::default(),
        json: true,
        record: None,
        settle_bound: SETTLE_BOUND,
        receipt_poll: Duration::from_millis(100),
    };
    let state = Arc::new(Mutex::new(GatewayState::default()));
    let source = Arc::new(FixtureRosterSource::new());
    source.push(
        "fixture",
        Ok(json!({"model":"scripted-model","provider":"scripted",
        "providers":[{"slug":"scripted","name":"Scripted","authenticated":true,
        "models":["scripted-model"]}]})),
    );
    let mut config = PortConfig {
        home: root.join("hermes"),
        ..PortConfig::default()
    };
    config.poll.start = Duration::from_millis(20);
    config.poll.cap = config.poll.start;
    let services = RunnerServices::new(
        Arc::new(StopGateway {
            state: state.clone(),
            detach_reply,
            large_result: block_settlement,
        }),
        source,
        Arc::new(SystemClock),
        config,
    );
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let worker = tokio::task::spawn_local(async move {
        let mut started_tx = Some(started_tx);
        let mut output = |event: &RunnerEvent| {
            if let RunnerEvent::RunStarted { run_dir, .. } = event {
                started_tx
                    .take()
                    .unwrap()
                    .send(PathBuf::from(run_dir))
                    .unwrap();
            }
        };
        let exit = run_new_with_services(request, services, &mut output).await;
        (exit, Instant::now())
    });
    let folder = tokio::time::timeout(test_wait(), started_rx)
        .await
        .unwrap()
        .unwrap();
    state.lock().unwrap().folder = Some(folder.clone());
    tokio::time::timeout(test_wait(), async {
        let expected = if two_sessions { 2 } else { 1 };
        while records(&folder)
            .iter()
            .filter(|r| r["t"] == "turn_admitted")
            .count()
            != expected
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the runner never admitted its turns");
    if block_settlement {
        // The terminal result spills into blobs/. Obstruct only that append, leaving the
        // journal readable and allowing the runner to record the run's final outcome.
        fs::remove_dir(folder.join("blobs")).unwrap();
        fs::File::create(folder.join("blobs")).unwrap();
    }
    let stop_runs = runs.clone();
    let target = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let stop = tokio::task::spawn_blocking(move || request_stop(&stop_runs, &target, test_wait()));
    let (exit, finished) = tokio::time::timeout(test_wait(), worker)
        .await
        .expect("the runner did not finish")
        .unwrap();
    StoppedRun {
        _temp: temp,
        runs,
        folder,
        state,
        stop: stop.await.unwrap(),
        exit,
        finished,
    }
}

fn run_stop(two_sessions: bool, reply: DetachReply, block_settlement: bool) -> StoppedRun {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&runtime, stop_run(two_sessions, reply, block_settlement))
}

impl StoppedRun {
    fn assert_outcome(&self, reason: &str, stop: StopExit) {
        assert_eq!(self.stop, stop);
        assert_eq!(self.exit.code, 3, "{:?}", self.exit.problems);
        let outcome: Value =
            serde_json::from_slice(&fs::read(self.folder.join("outcome.json")).unwrap()).unwrap();
        assert_eq!(outcome["outcome"], "aborted");
        assert_eq!(outcome["reason"], reason);
    }

    fn with_gateway(&self, assertions: impl FnOnce(&GatewayState, &str)) {
        let state = self.state.lock().unwrap();
        let session = state
            .sessions
            .iter()
            .find(|(_, s)| s.label == "confirmed")
            .unwrap()
            .0;
        assert!(
            state.interrupts.contains_key(session),
            "the runner never sent an interrupt"
        );
        assert!(
            state.terminal_receipts.contains(session),
            "the gateway never returned a terminal receipt"
        );
        assertions(&state, session);
    }
}

fn assert_one_confirmed_detach(state: &GatewayState, session: &str) {
    assert_eq!(
        state.detaches.len(),
        1,
        "detach only the confirmed session: {:?}",
        state.detaches
    );
    let detach = &state.detaches[0];
    assert_eq!(
        Value::Object(detach.params.clone()),
        json!({"session_id":session,
        "subscription_id":subscription(session),"end_reason":"workflow_agent_done"})
    );
    assert!(
        detach
            .journal_at_send
            .iter()
            .any(|r| r["t"] == "turn_settled" && r["admission_id"] == admission(session)),
        "the confirmed settlement must already be readable when detach reaches Hermes"
    );
    assert!(
        !detach
            .journal_at_send
            .iter()
            .any(|r| r["t"] == "run_finished")
    );
}

#[test]
fn stop_journals_then_detaches_only_the_confirmed_session() {
    let run = run_stop(true, DetachReply::Accepted, false);
    run.assert_outcome("stopped-unconfirmed", StopExit::Unconfirmed);
    run.with_gateway(|state, confirmed| {
        let (uncertain, _) = state
            .sessions
            .iter()
            .find(|(_, s)| s.label == "uncertain")
            .unwrap();
        assert!(state.interrupts.contains_key(uncertain));
        assert!(!state.terminal_receipts.contains(uncertain));
        let admission_id = admission(uncertain);
        let records = records(&run.folder);
        let record = records
            .iter()
            .find(|r| r["t"] == "turn_admitted" && r["admission_id"] == admission_id)
            .unwrap();
        let key = record["key"].as_str().unwrap();
        assert!(
            !records
                .iter()
                .any(|r| r["t"] == "turn_settled" && r["admission_id"] == admission_id),
            "the unconfirmed turn is still recoverable"
        );
        assert_eq!(
            RunDir::open(&run.folder)
                .unwrap()
                .agent_stop_for(key, 0, 0, &admission_id),
            Some(StopSource::RunStop)
        );
        assert_one_confirmed_detach(state, confirmed);
    });
}

#[test]
fn a_settlement_that_cannot_be_appended_sends_no_detach() {
    let run = run_stop(false, DetachReply::Accepted, true);
    run.with_gateway(|state, session| {
        assert!(
            !records(&run.folder)
                .iter()
                .any(|r| r["t"] == "turn_settled" && r["admission_id"] == admission(session)),
            "the fixture did not make settlement persistence fail"
        );
        assert!(
            state.detaches.is_empty(),
            "a failed append must not send detach"
        );
    });
}

#[test]
fn stalled_detach_records_a_note_before_close_without_changing_the_stop_outcome() {
    assert_detach_failure(DetachReply::Stalled, None);
}

#[test]
fn refused_detach_records_a_note_before_close_without_changing_the_stop_outcome() {
    assert_detach_failure(
        DetachReply::Refused,
        Some("session.detach: the gateway holds another subscription"),
    );
}

fn assert_detach_failure(reply: DetachReply, detail: Option<&str>) {
    let run = run_stop(false, reply, false);
    run.assert_outcome("stopped", StopExit::Stopped);
    run.with_gateway(|state, session| {
        assert_one_confirmed_detach(state, session);
        let elapsed = run.finished.duration_since(state.interrupts[session]);
        assert!(
            elapsed < SETTLE_BOUND + Duration::from_secs(4),
            "stop ran past its own deadline: {elapsed:?}"
        );
        let records = records(&run.folder);
        let finished = records
            .iter()
            .position(|r| r["t"] == "run_finished")
            .unwrap();
        let prefix = format!("runner: agent session {session} was not ended in Hermes (");
        let suffix = "); Hermes ends it when the run's connection closes";
        let notes: Vec<_> = records
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let event = &row["event"];
                if event["event"] != "log" {
                    return None;
                }
                let message = event["message"].as_str()?;
                let failure = message.strip_prefix(&prefix)?.strip_suffix(suffix)?;
                Some((index, failure))
            })
            .collect();
        assert_eq!(
            notes.len(),
            1,
            "expected exactly one visible not-ended note"
        );
        assert!(
            notes[0].0 < finished,
            "the note must be persisted before journal close"
        );
        if let Some(detail) = detail {
            assert_eq!(notes[0].1, detail);
        } else {
            assert!(
                ["no answer", "timeout", "timed out", "deadline"]
                    .iter()
                    .any(|phrase| notes[0].1.contains(phrase)),
                "unexpected timeout note: {notes:?}"
            );
        }
    });
    let id = run.folder.file_name().unwrap().to_str().unwrap();
    assert_eq!(
        request_stop(&run.runs, id, test_wait()),
        StopExit::AlreadyFinished {
            outcome: "aborted".into()
        }
    );
    run.with_gateway(|state, _| assert_eq!(state.detaches.len(), 1));
}
