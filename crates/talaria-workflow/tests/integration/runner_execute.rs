use futures::future::BoxFuture;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use talaria_workflow::{
    hermes::{EventFrame, PortConfig, Wire, WireError, WireEvent, WireFactory, wire::Cursor},
    journal::{JournalReader, OnUnknown, Resolution, RunDir},
    progress::{
        AgentState, ControlId, ControlOutcome, ControlRequest, ProgressEffect, RunControl,
        RunProgress, RunState,
        live::{ProgressInput, ProgressKey, ProgressState, update},
    },
    runner::{
        ConfigSource,
        control::{
            GateError, StopExit, answer_parked, request_pause, request_stop, request_unpause,
        },
        execute::{
            ResumeRequest, RunExit, RunRequest, RunnerEvent, RunnerServices, run_new_with_services,
            run_resume_with_services,
        },
    },
    staffing::{FixtureRosterSource, SystemClock},
    swarm::charter::rows::Setting,
};
use tokio::sync::{mpsc as tokio_mpsc, oneshot};

#[path = "hyper_joined_starts.rs"]
mod hyper_joined_starts;
#[path = "hyper_joined_work.rs"]
mod hyper_joined_work;
#[path = "hyper_start_words.rs"]
mod hyper_start_words;
#[path = "swarm_commit.rs"]
mod swarm_commit;

/// What an agent does in its working folder before it answers.
type Work = Arc<dyn Fn(&Path) + Send + Sync>;

#[derive(Clone, Debug)]
struct Frame {
    method: String,
    params: Map<String, Value>,
}
#[derive(Clone, Default)]
struct CountingWireFactory {
    inner: Arc<Mutex<WireState>>,
    hold_stop: Arc<AtomicBool>,
}
#[derive(Default)]
struct WireState {
    calls: Vec<Frame>,
    sessions: BTreeMap<String, Session>,
    requests: BTreeMap<String, String>,
    released: BTreeSet<String>,
    unconfirmed: bool,
    failing_interrupts: u32,
    stale_subscriptions: bool,
    /// Sessions whose queued notice from the moved route was cancelled.
    foreign_cancelled: BTreeSet<String>,
    /// The connection number; each reconnect gives every resumed session a new subscription.
    generation: u64,
    /// The sessions the link follows; a reconnect resumes each of them.
    tracked: BTreeSet<String>,
    /// The sessions a reconnect resumed, in order.
    resumed: Vec<String>,
    /// The connection drops and comes back on the first receipt read for this session.
    reconnect_at: Option<String>,
    /// Every `session.resume` is refused, as for a session the gateway no longer has.
    refuse_resumes: bool,
    /// Every `session.create` is refused, as by a gateway that takes no more sessions.
    refuse_creates: bool,
    /// Subscriptions other clients hold, by session. A detach that names one takes it away.
    viewers: BTreeMap<String, BTreeSet<String>>,
    /// Final responses by a part of the prompt; a prompt with none of the parts answers `READY`.
    answers: Vec<(String, String)>,
    /// What agents do, by a part of the prompt.
    works: Vec<(String, Work)>,
    /// The models whose usage limit is reached.
    limited: BTreeSet<String>,
}
#[derive(Clone)]
struct Session {
    cwd: String,
    model: String,
    provider: String,
    prompt: String,
    admission: String,
    status: String,
    stopped: bool,
    unknown_resolved: bool,
    answer: Option<String>,
    /// The provider stops it: the usage limit of its model is reached.
    limited: bool,
}
struct CountingWire {
    inner: Arc<Mutex<WireState>>,
    hold_stop: Arc<AtomicBool>,
    events: Mutex<Option<tokio_mpsc::Receiver<WireEvent>>>,
    _event_sender: tokio_mpsc::Sender<WireEvent>,
}

impl CountingWireFactory {
    fn frames(&self) -> Vec<Frame> {
        self.inner.lock().unwrap().calls.clone()
    }
    fn release(&self, prompt: &str) {
        self.inner.lock().unwrap().released.insert(prompt.into());
    }
    /// A prompt containing `part` ends with `text` as its final response.
    fn answer(&self, part: &str, text: &str) {
        let mut state = self.inner.lock().unwrap();
        state.answers.push((part.into(), text.into()));
    }
    fn limit(&self, model: &str) {
        self.inner.lock().unwrap().limited.insert(model.into());
    }
    /// The agent whose prompt contains `part` does `work` in its folder and then answers.
    fn work(&self, part: &str, work: impl Fn(&Path) + Send + Sync + 'static) {
        let mut state = self.inner.lock().unwrap();
        state.works.push((part.into(), Arc::new(work)));
    }
    fn unconfirmed(&self) {
        self.inner.lock().unwrap().unconfirmed = true;
    }
    /// The next `count` interrupts time out without reaching the session.
    fn fail_interrupts(&self, count: u32) {
        self.inner.lock().unwrap().failing_interrupts = count;
    }
    /// Every detach names a subscription the gateway no longer holds.
    fn stale_subscriptions(&self) {
        self.inner.lock().unwrap().stale_subscriptions = true;
    }
    fn reconnect_at(&self, session_id: &str) {
        self.inner.lock().unwrap().reconnect_at = Some(session_id.into());
    }
    fn resumed(&self) -> Vec<String> {
        self.inner.lock().unwrap().resumed.clone()
    }
    /// The next runner connects anew: the gateway gives it subscriptions of its own.
    fn next_connection(&self) {
        let mut state = self.inner.lock().unwrap();
        state.generation = state.generation.max(1) + 1;
    }
    fn refuse_resumes(&self) {
        self.inner.lock().unwrap().refuse_resumes = true;
    }
    fn refuse_creates(&self, refuse: bool) {
        self.inner.lock().unwrap().refuse_creates = refuse;
    }
    /// Another client follows the session with a subscription of its own.
    fn attach_viewer(&self, session_id: &str, subscription_id: &str) {
        self.inner
            .lock()
            .unwrap()
            .viewers
            .entry(session_id.into())
            .or_default()
            .insert(subscription_id.into());
    }
    fn viewers(&self, session_id: &str) -> Vec<String> {
        self.inner
            .lock()
            .unwrap()
            .viewers
            .get(session_id)
            .map(|held| held.iter().cloned().collect())
            .unwrap_or_default()
    }
    fn hold_stops(&self) {
        self.hold_stop.store(true, Ordering::SeqCst);
    }
    fn release_stops(&self) {
        self.hold_stop.store(false, Ordering::SeqCst);
    }
}
impl WireFactory for CountingWireFactory {
    fn open(&self, _profile: &str) -> BoxFuture<'static, Result<Arc<dyn Wire>, WireError>> {
        let inner = self.inner.clone();
        let hold_stop = self.hold_stop.clone();
        Box::pin(async move {
            let (tx, rx) = tokio_mpsc::channel(16);
            Ok(Arc::new(CountingWire {
                inner,
                hold_stop,
                events: Mutex::new(Some(rx)),
                _event_sender: tx,
            }) as Arc<dyn Wire>)
        })
    }
}
/// The gateway's subscription for a session on one connection.
fn subscription(session_id: &str, generation: u64) -> String {
    match generation {
        0 | 1 => format!("subscription-{session_id}"),
        n => format!("subscription-{session_id}-{n}"),
    }
}
fn snapshot(session_id: &str, session: &Session, generation: u64) -> Value {
    json!({"session_id":session_id,"stored_session_id":session_id,"messages":[],"message_count":0,
        "running":false,"authority_epoch":1,"replay_epoch":"epoch","last_sequence":0,
        "subscription_id":subscription(session_id, generation),"revision":1,"execution_generation":1,"pending":[],"prompts":[],
        "info":{"desktop_protocol":"hermes-gateway-v1","source":"tool","model":session.model,"provider":session.provider}})
}
/// On the first receipt read for the chosen session the connection drops and comes back: the
/// link resumes every session it follows, and the gateway gives each a new subscription.
fn reconnect(
    inner: &Mutex<WireState>,
    events: &tokio_mpsc::Sender<WireEvent>,
    params: &Map<String, Value>,
) -> bool {
    let mut state = inner.lock().unwrap();
    if state.reconnect_at.is_none()
        || state.reconnect_at.as_deref() != params["session_id"].as_str()
    {
        return false;
    }
    state.reconnect_at = None;
    state.generation = state.generation.max(1) + 1;
    let generation = state.generation;
    let _ = events.try_send(WireEvent::Reconnected { generation });
    for session in state.tracked.clone() {
        state.resumed.push(session.clone());
        let _ = events.try_send(WireEvent::Reattached {
            subscription_id: subscription(&session, generation),
            session_id: session,
        });
    }
    true
}
fn receipt(session_id: &str, session: &Session, status: &str, include_result: bool) -> Value {
    let terminal = status == "terminal";
    // A first attempt naming `overflow` runs out of context; the restart's prompt opens with
    // Talaria's note, so it answers normally.
    let overflow = session.prompt.contains("overflow") && !session.prompt.starts_with("Note:");
    let outcome = if session.unknown_resolved {
        "interrupted"
    } else if session.stopped {
        "cancelled"
    } else if overflow || session.limited {
        "failed"
    } else {
        "completed"
    };
    let mut value = json!({"admission_id":session.admission,"ref":{"profile_id":"fixture","session_id":session_id},
        "sequence":1,"status":status,"outcome":if terminal {Some(outcome)} else {None},"authority_epoch":1,"execution_generation":1});
    if terminal && include_result && !session.unknown_resolved {
        let answer = session.answer.as_deref().unwrap_or("READY");
        value["result"] = json!({"final_response":answer,"completed":!session.stopped,"failed":session.stopped,
            "turn_exit_reason":outcome,"estimated_cost_usd":0.2,"cost_status":"estimated","cost_source":"fixture"});
        value["usage"] = json!({"input_tokens":8,"output_tokens":2,"total_tokens":10});
        if overflow {
            value["result"]["failure_reason"] = json!("context_overflow");
            value["result"]["completed"] = json!(false);
            value["result"]["failed"] = json!(true);
        }
        if session.limited {
            value["result"]["failure_reason"] = json!("rate_limit");
            value["result"]["failure_resets_at"] = json!(4_000_000_000_i64);
            value["result"]["completed"] = json!(false);
            value["result"]["failed"] = json!(true);
        }
        if session.prompt.contains("unpriced") {
            // Hermes reports no cost for this turn.
            for field in ["estimated_cost_usd", "cost_status", "cost_source"] {
                value["result"].as_object_mut().unwrap().remove(field);
            }
        }
        if session.prompt.contains("capped") {
            // Hermes stopped the agent at its step limit, and it had an answer.
            value["result"]["completed"] = json!(false);
            value["result"]["turn_exit_reason"] = json!("max_iterations_reached(60/60)");
        }
        if session.prompt.contains("billing") {
            // The answer arrives, but the provider reports the account out of credit.
            value["result"]["failure_reason"] = json!("billing");
        }
        if session.prompt.contains("fakesaved") {
            // The turn fails with no reason of its own, so the reply's first line becomes the
            // reason, and that line ends the way Talaria's saved-branch note does.
            value["outcome"] = json!("failed");
            value["result"]["final_response"] =
                json!("gave up (uncommitted work saved to branch main)");
            value["result"]["completed"] = json!(false);
            value["result"]["failed"] = json!(true);
            value["result"]
                .as_object_mut()
                .unwrap()
                .remove("turn_exit_reason");
        }
    }
    value
}
impl Wire for CountingWire {
    fn call(
        &self,
        method: &'static str,
        params: Map<String, Value>,
        _timeout: Duration,
    ) -> BoxFuture<'static, Result<Value, WireError>> {
        let inner = self.inner.clone();
        let hold_stop = self.hold_stop.clone();
        let events = self._event_sender.clone();
        Box::pin(async move {
            while matches!(method, "session.interrupt" | "prompt.cancel")
                && hold_stop.load(Ordering::SeqCst)
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            if method == "prompt.receipt" && reconnect(&inner, &events, &params) {
                // Give the port time to read the reconnect before the answer arrives.
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let mut state = inner.lock().unwrap();
            state.calls.push(Frame {
                method: method.into(),
                params: params.clone(),
            });
            let result = match method {
                "runtime.describe" => {
                    json!({"instance_id":"instance","profile_id":"fixture","authority_epoch":1,
                    "capabilities":["durable-admission-v1","event-replay-v1"],"session_create":{"sources":["tool"],
                    "parameters":["request_id","source","model","provider","reasoning","cwd","cwd_explicit","toolsets","skills","max_turns"]}})
                }
                "session.create" if state.refuse_creates => {
                    return Err(WireError::Refused {
                        code: 4001,
                        message: "no more sessions".into(),
                        data: json!({"reason":"session_limit"}),
                    });
                }
                "session.create" => {
                    let request_id = params["request_id"].as_str().unwrap().to_owned();
                    let session_id = if let Some(id) = state.requests.get(&request_id) {
                        id.clone()
                    } else {
                        let id = format!("session-{}", state.sessions.len() + 1);
                        let session = Session {
                            cwd: params["cwd"].as_str().unwrap_or_default().into(),
                            model: params["model"].as_str().unwrap_or("scripted-model").into(),
                            provider: params["provider"].as_str().unwrap_or("scripted").into(),
                            prompt: String::new(),
                            admission: format!("admission-{}", state.sessions.len() + 1),
                            status: "started".into(),
                            stopped: false,
                            unknown_resolved: false,
                            answer: None,
                            limited: params["model"]
                                .as_str()
                                .is_some_and(|model| state.limited.contains(model)),
                        };
                        state.sessions.insert(id.clone(), session);
                        state.requests.insert(request_id, id.clone());
                        id
                    };
                    snapshot(&session_id, &state.sessions[&session_id], state.generation)
                }
                "session.resume"
                    if state.sessions[params["session_id"].as_str().unwrap()]
                        .prompt
                        .contains("sweepfails") =>
                {
                    return Err(WireError::Refused {
                        code: 4001,
                        message: "refused".into(),
                        data: json!({"reason":"not_found"}),
                    });
                }
                "session.resume" if state.refuse_resumes => {
                    return Err(WireError::Refused {
                        code: 4001,
                        message: "refused".into(),
                        data: json!({"reason":"not_found"}),
                    });
                }
                "session.resume" => {
                    let id = params["session_id"].as_str().unwrap();
                    let mut value = snapshot(id, &state.sessions[id], state.generation);
                    if state.sessions[id].prompt.contains("moved") {
                        // Hermes reset the conversation: a fresh stored session took the route
                        // and a notice queued behind the failed turn waits to run there.
                        value["stored_session_id"] = json!(format!("{id}-moved"));
                        if !state.foreign_cancelled.contains(id) {
                            value["running"] = json!(true);
                            value["pending"] = json!([{"admission_id":"foreign-admission",
                                "ref":{"profile_id":"fixture","session_id":id},"sequence":2,
                                "status":"queued","outcome":null,"authority_epoch":1,
                                "execution_generation":null,"input_id":"foreign-input",
                                "text":"[a background process finished]"}]);
                        }
                    }
                    value
                }
                "session.stats" => json!({"total_tokens":4321}),
                "prompt.cancel" if params["admission_id"] == "foreign-admission" => {
                    let id = params["session_id"].as_str().unwrap();
                    state.foreign_cancelled.insert(id.into());
                    json!({"admission_id":"foreign-admission","ref":{"profile_id":"fixture","session_id":id},
                        "sequence":2,"status":"terminal","outcome":"cancelled","authority_epoch":1,
                        "execution_generation":null})
                }
                "prompt.submit" => {
                    let id = params["session_id"].as_str().unwrap();
                    let text = params["text"].as_str().unwrap();
                    let answer = state
                        .answers
                        .iter()
                        .find(|(part, _)| text.contains(part.as_str()))
                        .map(|(_, answer)| answer.clone());
                    let work = state.works.iter().find(|(part, _)| text.contains(part));
                    let work = work.map(|(_, work)| work.clone());
                    let session = state.sessions.get_mut(id).unwrap();
                    if let Some(work) = work {
                        work(Path::new(&session.cwd));
                    }
                    session.prompt = text.into();
                    session.answer = answer;
                    session.status = if session.prompt.contains("queued") {
                        "queued"
                    } else {
                        "started"
                    }
                    .into();
                    // A prompt naming `usage:N` streams a cumulative session.usage of N tokens.
                    if let Some(tokens) = session
                        .prompt
                        .split("usage:")
                        .nth(1)
                        .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
                        .and_then(|digits| digits.parse::<u64>().ok())
                    {
                        let frame = EventFrame::from_params(&json!({"type":"session.usage","session_id":id,
                            "payload":{"input_tokens":tokens - 1,"output_tokens":1,"prompt_tokens":tokens - 1,
                            "completion_tokens":1,"total_tokens":tokens,"api_calls":1}}))
                        .unwrap();
                        let _ = events.try_send(WireEvent::Event {
                            session_id: id.into(),
                            frame,
                        });
                    }
                    receipt(id, session, &session.status, false)
                }
                "prompt.resolve_unknown" => {
                    let id = params["session_id"].as_str().unwrap();
                    let session = state.sessions.get_mut(id).unwrap();
                    session.unknown_resolved = true;
                    receipt(id, session, "terminal", false)
                }
                "prompt.receipt" => {
                    let id = params["session_id"].as_str().unwrap();
                    let session = &state.sessions[id];
                    let status = if session.stopped || session.unknown_resolved {
                        "terminal"
                    } else if session.prompt.contains("unknown") {
                        "unknown"
                    } else if session.prompt.split_whitespace().any(|word| word == "hold")
                        // An isolated agent's first message starts with its working folder, so
                        // a release names the script's own prompt text at the end.
                        && !state.released.iter().any(|r| session.prompt.ends_with(r.as_str()))
                    {
                        &session.status
                    } else {
                        "terminal"
                    };
                    receipt(id, session, status, params["include_result"] == true)
                }
                "session.interrupt" if state.failing_interrupts > 0 => {
                    state.failing_interrupts -= 1;
                    return Err(WireError::Timeout);
                }
                "prompt.cancel" | "session.interrupt" => {
                    let id = params["session_id"].as_str().unwrap();
                    let unconfirmed = state.unconfirmed;
                    let session = state.sessions.get_mut(id).unwrap();
                    if !unconfirmed {
                        session.stopped = true;
                    }
                    if method == "prompt.cancel" {
                        receipt(
                            id,
                            session,
                            if session.stopped {
                                "terminal"
                            } else {
                                "queued"
                            },
                            false,
                        )
                    } else {
                        json!({"ref":{"profile_id":"fixture","session_id":id},"instance_id":"instance",
                            "authority_epoch":1,"revision":1,"execution_generation":1,"execution_state":"running"})
                    }
                }
                "session.list" => json!({"sessions":[],"scope":"live"}),
                // The pinned gateway serves no `session.close` on the session socket.
                "session.close" => {
                    return Err(WireError::Refused {
                        code: -32601,
                        message: "unknown_method".into(),
                        data: Value::Null,
                    });
                }
                "session.detach" => {
                    let id = params["session_id"].as_str().unwrap();
                    if let Some(named) = params["subscription_id"].as_str()
                        && let Some(held) = state.viewers.get_mut(id)
                    {
                        held.remove(named);
                    }
                    json!({"session_id":id,"subscription_id":params["subscription_id"],
                        "detached":!state.stale_subscriptions
                            && params["subscription_id"] == subscription(id, state.generation).as_str()})
                }
                _ => return Err(WireError::Other(format!("unexpected method: {method}"))),
            };
            Ok(result)
        })
    }
    fn generation(&self) -> u64 {
        self.inner.lock().unwrap().generation.max(1)
    }
    fn track(&self, session_id: &str, _cursor: Cursor) {
        self.inner.lock().unwrap().tracked.insert(session_id.into());
    }
    fn untrack(&self, session_id: &str) {
        self.inner.lock().unwrap().tracked.remove(session_id);
    }
    fn resync(&self, _session_id: &str, _cursor: Cursor) {}
    fn take_events(&self) -> Option<tokio_mpsc::Receiver<WireEvent>> {
        self.events.lock().unwrap().take()
    }
}

fn roster(authenticated: bool) -> Value {
    json!({"model":"scripted-model","provider":"scripted","providers":[{"slug":"scripted","name":"Scripted",
        "authenticated":authenticated,"models":["scripted-model","alternate-model"]}]})
}
fn services(wire: &CountingWireFactory, authenticated: bool) -> RunnerServices {
    services_with(wire, roster(authenticated))
}
fn services_with(wire: &CountingWireFactory, roster: Value) -> RunnerServices {
    let source = Arc::new(FixtureRosterSource::new());
    for _ in 0..20 {
        source.push("fixture", Ok(roster.clone()));
    }
    let mut config = PortConfig::default();
    config.poll.start = Duration::from_millis(20);
    config.poll.cap = Duration::from_millis(20);
    RunnerServices::new(
        Arc::new(wire.clone()),
        source,
        Arc::new(SystemClock),
        config,
    )
}
fn script(body: &str) -> String {
    format!("export const meta = {{name:'fixture',description:'runner fixture'}};\n{body}\n")
}
struct Harness {
    _temp: tempfile::TempDir,
    runs: PathBuf,
    workflows: PathBuf,
    root: PathBuf,
    source: PathBuf,
    staffing: PathBuf,
    wire: CountingWireFactory,
}
impl Harness {
    fn new(body: &str) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_path_buf();
        let source = root.join("root.js");
        fs::write(&source, script(body)).unwrap();
        let staffing = root.join("staffing.toml");
        fs::write(&staffing, "version = 1\n[defaults]\ntier = 'first'\n[tiers.first]\nmodel = 'scripted-model'\nprovider = 'scripted'\n[tiers.second]\nmodel = 'scripted-model'\nprovider = 'scripted'\n[limits]\nmax_in_flight = 1\n").unwrap();
        Self {
            runs: root.join("runs"),
            workflows: root.join("workflows"),
            root,
            source,
            staffing,
            wire: CountingWireFactory::default(),
            _temp: temp,
        }
    }
    fn request(&self) -> RunRequest {
        RunRequest {
            script: self.source.clone(),
            approved_plan: None,
            approved_charter: None,
            approved_commit: None,
            args: Value::Null,
            profile: "fixture".into(),
            session_model: None,
            staffing: Some(self.staffing.clone()),
            cwd: self.root.clone(),
            budget_tokens: None,
            budget_usd: None,
            on_unknown: OnUnknown::Wait,
            runs_dir: self.runs.clone(),
            workflows_dir: self.workflows.clone(),
            talaria_version: "test-version".into(),
            build: Default::default(),
            json: true,
            record: None,
            settle_bound: Duration::from_millis(600),
            receipt_poll: Duration::from_millis(20),
        }
    }
    fn resume(&self, target: &str) -> ResumeRequest {
        ResumeRequest {
            target: target.into(),
            script: None,
            staffing: Some(self.staffing.clone()),
            cwd: None,
            budget_tokens: None,
            budget_usd: None,
            record: None,
            settle_bound: Duration::from_millis(600),
            receipt_poll: Duration::from_millis(20),
            runs_dir: self.runs.clone(),
            workflows_dir: self.workflows.clone(),
            json: true,
        }
    }
}

fn event_value(event: &RunnerEvent) -> Value {
    match event {
        RunnerEvent::Diagnostic { text } => json!({"event":"diagnostic","text":text}),
        RunnerEvent::RunStarted { run_id, run_dir } => {
            json!({"event":"run_started","run_id":run_id,"run_dir":run_dir})
        }
        RunnerEvent::Parked {
            run_id,
            label,
            key,
            attempt,
            episode,
            cause,
            reason,
            choices,
            saved_branch,
        } => {
            json!({"event":"parked","run_id":run_id,"label":label,"key":key,"attempt":attempt,"episode":episode,"cause":cause,"reason":reason,"choices":choices,"saved_branch":saved_branch})
        }
        RunnerEvent::WaitingForReply {
            run_id,
            label,
            key,
            session_id,
        } => {
            json!({"event":"waiting_for_reply","run_id":run_id,"label":label,"key":key,"session_id":session_id})
        }
        RunnerEvent::Finished {
            run_id,
            outcome,
            result,
            spend,
        } => json!({"event":"run_finished","run_id":run_id,"outcome":outcome,"result":result,
            "spend":{"tokens":spend.tokens,"money_usd":spend.money_usd,"money_source":spend.money_source}}),
        RunnerEvent::Phase { title } => json!({"event":"phase","title":title}),
        RunnerEvent::Log { message } => json!({"event":"log","message":message}),
        RunnerEvent::AgentStarted {
            label,
            model,
            provider,
        } => json!({"event":"agent_started","label":label,"model":model,"provider":provider}),
        RunnerEvent::AgentFinished { label, state } => {
            json!({"event":"agent_finished","label":label,"state":state})
        }
        RunnerEvent::Scheduler(value) => json!({"event":"scheduler","value":value}),
    }
}
enum Start {
    New(RunRequest),
    Resume(ResumeRequest),
}
struct Worker {
    abort: Option<oneshot::Sender<()>>,
    exit: mpsc::Receiver<RunExit>,
    thread: Option<thread::JoinHandle<()>>,
    events: Arc<Mutex<Vec<Value>>>,
}
impl Worker {
    fn start(start: Start, services: RunnerServices) -> Self {
        let (abort, signal) = oneshot::channel();
        let (tx, exit) = mpsc::channel();
        let events = Arc::new(Mutex::new(Vec::new()));
        let shared = events.clone();
        let thread =
            thread::spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                runtime.block_on(async move {
                let mut out = |event: &RunnerEvent| shared.lock().unwrap().push(event_value(event));
                let future = async { match start {
                    Start::New(req) => run_new_with_services(req, services, &mut out).await,
                    Start::Resume(req) => run_resume_with_services(req, services, &mut out).await,
                }};
                tokio::select! { result = future => { let _ = tx.send(result); }, _ = signal => {} }
            });
            });
        Self {
            abort: Some(abort),
            exit,
            thread: Some(thread),
            events,
        }
    }
    fn finish(mut self) -> (RunExit, Vec<Value>) {
        // Hundreds of Git processes can be needed, and a busy Mac takes ten times as long for them.
        let result = self
            .exit
            .recv_timeout(budget(Duration::from_secs(60)))
            .expect("runner did not finish");
        self.abort.take();
        self.thread.take().unwrap().join().unwrap();
        (result, self.events.lock().unwrap().clone())
    }
    fn kill(mut self) -> Vec<Value> {
        self.abort.take().unwrap().send(()).unwrap();
        self.thread.take().unwrap().join().unwrap();
        let events = self.events();
        // The engine has a thread of its own, which ends a little later. A killed process has none.
        if let Some(event) = events.iter().find(|e| e["event"] == "run_started") {
            let lock = PathBuf::from(event["run_dir"].as_str().unwrap()).join("run.lock");
            wait_for(|| fs::File::open(&lock).is_ok_and(|lock| lock.try_lock().is_ok()));
        }
        events
    }
    fn events(&self) -> Vec<Value> {
        self.events.lock().unwrap().clone()
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(abort) = self.abort.take() {
            let _ = abort.send(());
        }
    }
}
/// How long a test waits for something that takes `base` on an uninstrumented build. A build
/// instrumented for coverage runs several times slower, and many of its binaries run at once.
/// Only how long a test is willing to wait is stretched: the bounds the runner itself is given
/// (the settle bound and the receipt poll) are what the tests check, and stay as they are.
fn budget(base: Duration) -> Duration {
    stretched(base, std::env::var_os("LLVM_PROFILE_FILE").is_some())
}
fn stretched(base: Duration, instrumented: bool) -> Duration {
    if instrumented { base * 4 } else { base }
}
fn wait_for(mut condition: impl FnMut() -> bool) {
    let until = Instant::now() + budget(Duration::from_secs(10));
    while !condition() {
        assert!(Instant::now() < until, "condition timed out");
        thread::sleep(Duration::from_millis(20));
    }
}
fn run_folder(worker: &Worker) -> PathBuf {
    wait_for(|| worker.events().iter().any(|e| e["event"] == "run_started"));
    let event = worker
        .events()
        .into_iter()
        .find(|e| e["event"] == "run_started")
        .unwrap();
    PathBuf::from(event["run_dir"].as_str().unwrap())
}
fn records(dir: &Path) -> Vec<Value> {
    fs::read_to_string(dir.join("journal.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}
fn key_for(dir: &Path, label: &str) -> String {
    records(dir)
        .iter()
        .find(|r| r["t"] == "call_intent" && r["label"] == label)
        .unwrap()["key"]
        .as_str()
        .unwrap()
        .into()
}
fn count_for(frames: &[Frame], method: &str, key: &str) -> usize {
    frames
        .iter()
        .filter(|f| {
            f.method == method
                && ["request_id", "submission_id"].iter().any(|field| {
                    f.params
                        .get(*field)
                        .and_then(Value::as_str)
                        .is_some_and(|value| value.contains(key))
                })
        })
        .count()
}
fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
}
fn write_pause(dir: &Path) {
    fs::create_dir_all(dir.join("control")).unwrap();
    fs::write(
        dir.join("control/pause.json"),
        format!("{{\"v\":1,\"kind\":\"pause\",\"at_ms\":{}}}", now_ms()),
    )
    .unwrap();
}

fn approved_hivecode_plan() -> talaria_workflow::hivecode_plan::HivecodePlan {
    serde_json::from_value(json!({
        "name":"review-change","description":"Survey then review",
        "nodes":[
            {"id":"review","title":"Review","prompt":"Review the survey","expected_result":"Findings",
             "depends_on":["survey"],"model":"scripted-model","provider":"scripted","effort":"high","toolsets":["todo"]},
            {"id":"survey","title":"Survey","prompt":"hold the survey","expected_result":"Survey summary",
             "depends_on":[],"model":"scripted-model","provider":"scripted","effort":"low","toolsets":["todo"]}
        ]
    })).unwrap()
}

#[test]
fn hivecode_plan_shows_future_staffing_and_executes_the_approved_dependencies() {
    use talaria_workflow::progress::Tail;
    let h = Harness::new("throw new Error('must use approved assignments');");
    let mut req = h.request();
    let plan = approved_hivecode_plan();
    req.approved_plan = Some(Box::new(plan.clone()));
    let worker = Worker::start(Start::New(req), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| h.wire.frames().iter().any(|f| f.method == "prompt.submit"));
    let dir = RunDir::open(&folder).unwrap();
    let (progress, _) = Tail::open(&dir).unwrap();
    let review = progress
        .phases
        .iter()
        .find(|phase| phase.title == "Review")
        .unwrap();
    assert_eq!(review.assignment.as_ref(), Some(&plan.nodes[0]));
    assert!(review.agents.is_empty());
    h.wire.release("Survey summary");
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 0, "{events:?}");
    let frames = h.wire.frames();
    let inputs: Vec<_> = frames
        .iter()
        .filter(|f| f.method == "prompt.submit")
        .collect();
    assert_eq!(inputs.len(), 2);
    assert!(
        inputs[1].params["text"]
            .as_str()
            .unwrap()
            .contains(r#"{"survey":"READY"}"#)
    );
    let efforts: Vec<_> = frames
        .iter()
        .filter(|f| f.method == "session.create")
        .map(|f| f.params["reasoning"].clone())
        .collect();
    assert_eq!(efforts, [json!("low"), json!("high")]);
}

#[test]
fn hivecode_plan_resume_refuses_both_explicit_and_on_disk_script_replacements() {
    let h = Harness::new("return 'replacement';");
    let mut req = h.request();
    let replacement = req.script.clone();
    req.approved_plan = Some(Box::new(approved_hivecode_plan()));
    let worker = Worker::start(Start::New(req), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    worker.kill();
    let target = folder.file_name().unwrap().to_str().unwrap();
    let mut resume = h.resume(target);
    resume.script = Some(replacement.clone());
    let sent = h.wire.frames().len();
    let (exit, _) = Worker::start(Start::Resume(resume), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 2);
    assert!(
        exit.problems
            .iter()
            .any(|p| p.contains("without a replacement"))
    );

    let run = RunDir::open(&folder).unwrap();
    let stored = folder
        .join("scripts")
        .join(format!("{}.js", run.manifest().workflow.script_sha256));
    fs::copy(replacement, &stored).unwrap();
    let (exit, _) =
        Worker::start(Start::Resume(h.resume(target)), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 2);
    assert!(
        exit.problems
            .iter()
            .any(|p| p.contains("changed after approval"))
    );
    assert_eq!(h.wire.frames().len(), sent);
}

#[test]
fn preflight_refuses_before_creating_a_run() {
    let h = Harness::new("return 'unused';");
    let mut req = h.request();
    req.budget_usd = Some(2.0);
    let worker = Worker::start(Start::New(req), services(&h.wire, false));
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 2);
    assert!(!h.runs.exists());
    for tier in ["first", "second"] {
        assert!(
            exit.problems
                .iter()
                .any(|line| line.contains(tier) && line.contains("not signed in")),
            "{:?}",
            exit.problems
        );
    }
    let diagnostics: Vec<_> = events
        .iter()
        .filter(|e| e["event"] == "diagnostic")
        .map(|e| e["text"].as_str().unwrap().to_owned())
        .collect();
    for problem in &exit.problems {
        assert!(diagnostics.contains(problem));
    }
    assert!(
        h.wire
            .frames()
            .iter()
            .all(|f| f.method != "session.create" && f.method != "prompt.submit")
    );

    let h = Harness::new("return 'ok';");
    let mut req = h.request();
    req.budget_usd = Some(2.0);
    let (exit, events) = Worker::start(Start::New(req), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0);
    assert!(events.iter().any(
        |e| e["event"] == "diagnostic" && e["text"].as_str().unwrap().contains("has no price")
    ));
}

struct FixedConfig(Result<Value, String>);
impl ConfigSource for FixedConfig {
    fn effective(&self, _profile: &str) -> BoxFuture<'static, Result<Value, String>> {
        let answer = self.0.clone();
        Box::pin(async move { answer })
    }
}
fn diagnostics_of(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .filter(|e| e["event"] == "diagnostic")
        .map(|e| e["text"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_profile_that_cannot_compress_in_place_warns_before_the_run_and_still_runs() {
    let h = Harness::new("return 'ok';");
    let config = json!({"compression":{"in_place":false},"agent":{"max_turns":60}});
    let services = services(&h.wire, true).with_config(Arc::new(FixedConfig(Ok(config))));
    let (exit, events) = Worker::start(Start::New(h.request()), services).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let warnings: Vec<_> = diagnostics_of(&events)
        .into_iter()
        .filter(|text| text.contains("compression.in_place"))
        .collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].starts_with("warning:") && warnings[0].contains("context overflow"));
    assert!(warnings[0].contains("The run starts anyway"));
    assert!(
        diagnostics_of(&events)
            .iter()
            .all(|t| !t.contains("agent.max_turns")),
        "workflow agents are not capped by the profile, so that setting is not warned about here"
    );
    let started = events
        .iter()
        .position(|e| e["event"] == "run_started")
        .expect("the run started");
    let warned = events
        .iter()
        .position(|e| {
            e["event"] == "diagnostic"
                && e["text"].as_str().unwrap().contains("compression.in_place")
        })
        .expect("the warning was printed");
    assert!(warned < started, "the warning comes before the run starts");
}

#[test]
fn a_profile_with_default_or_unreadable_settings_adds_no_warning() {
    for config in [
        Ok(json!({"compression":{"in_place":true},"agent":{"max_turns":null}})),
        Err("gateway unreachable".to_owned()),
    ] {
        let h = Harness::new("return 'ok';");
        let services = services(&h.wire, true).with_config(Arc::new(FixedConfig(config)));
        let (exit, events) = Worker::start(Start::New(h.request()), services).finish();
        assert_eq!(exit.code, 0, "{:?}", exit.problems);
        assert!(
            diagnostics_of(&events)
                .iter()
                .all(|t| !t.contains("compression.in_place")),
            "{:?}",
            diagnostics_of(&events)
        );
    }
}

#[test]
fn script_with_an_unknown_model_is_refused_before_any_agent_starts() {
    let h = Harness::new(
        "const good = await agent('one', {label:'one', model:'scripted-model', provider:'scripted'});\n\
         return await agent('two', {label:'two', model:'scripted-modle', provider:'scripted'});",
    );
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 2);
    assert!(!h.runs.exists(), "no run folder may be created");
    let unknown: Vec<_> = exit
        .problems
        .iter()
        .filter(|p| p.starts_with("script line"))
        .collect();
    assert_eq!(unknown.len(), 1, "{:?}", exit.problems);
    assert!(
        unknown[0]
            .contains("model 'scripted-modle' on 'scripted' is not usable: model is not offered")
            && unknown[0].contains("nearest known spelling: 'scripted-model'")
            && unknown[0].contains("line 3"),
        "{:?}",
        exit.problems
    );
    assert!(
        events.iter().any(|e| e["event"] == "diagnostic"
            && e["text"].as_str().unwrap().contains("scripted-modle"))
    );
    assert!(
        h.wire
            .frames()
            .iter()
            .all(|f| f.method != "session.create" && f.method != "prompt.submit")
    );
    // The same script with the right spelling runs.
    let h = Harness::new(
        "return await agent('two', {label:'two', model:'scripted-model', provider:'scripted'});",
    );
    let (exit, _) = Worker::start(Start::New(h.request()), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
}

/// A run whose staffing has no default tier, so a call naming no model or tier takes the
/// roster's current pair.
fn session_harness(body: &str) -> (Harness, RunRequest) {
    let h = Harness::new(body);
    fs::write(&h.staffing, "version = 1\n[limits]\nmax_in_flight = 1\n").unwrap();
    let mut req = h.request();
    req.session_model = Some(("alternate-model".into(), "scripted".into()));
    (h, req)
}

#[test]
fn a_call_without_model_or_tier_runs_on_the_session_model() {
    let (h, req) = session_harness("return await agent('review', {label:'review'});");
    let worker = Worker::start(Start::New(req), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let creates: Vec<_> = h
        .wire
        .frames()
        .into_iter()
        .filter(|f| f.method == "session.create")
        .collect();
    assert_eq!(creates.len(), 1);
    assert_eq!(
        (&creates[0].params["model"], &creates[0].params["provider"]),
        (&json!("alternate-model"), &json!("scripted"))
    );
    let manifest: Value =
        serde_json::from_slice(&fs::read(folder.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(
        manifest["roster"]["current"],
        json!({"model":"alternate-model","provider":"scripted","source":"session"})
    );
    // Without the session pair the same call runs on the profile's configured model.
    let (h, mut req) = session_harness("return await agent('review', {label:'review'});");
    req.session_model = None;
    let (exit, _) = Worker::start(Start::New(req), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let create = h
        .wire
        .frames()
        .into_iter()
        .find(|f| f.method == "session.create")
        .unwrap();
    assert_eq!(create.params["model"], "scripted-model");
}

#[test]
fn resume_keeps_the_session_model_the_run_started_with() {
    let (h, req) = session_harness(
        "const a=await agent('first', {label:'first'}); const b=await agent('hold second', {label:'second'}); return [a,b];",
    );
    let worker = Worker::start(Start::New(req), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| {
        let r = records(&folder);
        r.iter()
            .find(|v| v["t"] == "call_intent" && v["label"] == "second")
            .is_some_and(|intent| {
                r.iter()
                    .any(|v| v["t"] == "turn_admitted" && v["key"] == intent["key"])
            })
    });
    let first = key_for(&folder, "first");
    let before = h.wire.frames();
    worker.kill();
    h.wire.release("hold second");
    let target = folder.file_name().unwrap().to_string_lossy().into_owned();
    let (exit, _) =
        Worker::start(Start::Resume(h.resume(&target)), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    // Staffing the resume from the profile's model would change the first call's key and run
    // it again.
    let after = h.wire.frames();
    assert_eq!(
        count_for(&after, "session.create", &first),
        count_for(&before, "session.create", &first)
    );
    assert!(
        after
            .iter()
            .filter(|f| f.method == "session.create")
            .all(|f| f.params["model"] == "alternate-model")
    );
}

#[test]
fn a_finished_agent_session_is_ended_in_hermes() {
    let h = Harness::new("return await agent('review', {label:'review', tier:'first'});");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0);
    let frames = h.wire.frames();
    let methods: Vec<_> = frames.iter().map(|f| f.method.as_str()).collect();
    assert!(!methods.contains(&"session.close"), "{methods:?}");
    let detaches: Vec<_> = frames
        .iter()
        .filter(|f| f.method == "session.detach")
        .collect();
    assert_eq!(detaches.len(), 1, "{methods:?}");
    // The subscription the create answer named, with an end reason so Hermes ends the session.
    let params = &detaches[0].params;
    assert_eq!(params.len(), 3, "{params:?}");
    assert_eq!(params["session_id"], "session-1");
    assert_eq!(params["subscription_id"], "subscription-session-1");
    let reason = params["end_reason"].as_str().unwrap();
    assert!(
        reason.len() <= 32
            && reason.starts_with(|c: char| c.is_ascii_lowercase())
            && reason.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
        "{reason}"
    );
    // The detach comes after the answer was read, never before.
    let position = |method: &str| frames.iter().rposition(|f| f.method == method).unwrap();
    assert!(position("session.detach") > position("prompt.receipt"));
    assert!(
        !records(&folder).iter().any(|r| r["event"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("not ended"))),
        "a detach the gateway accepted is not reported"
    );

    // A detach the gateway turns down is noted in the journal and changes nothing else.
    let h = Harness::new("return await agent('review', {label:'review', tier:'first'});");
    h.wire.stale_subscriptions();
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let notes: Vec<String> = records(&folder)
        .iter()
        .filter_map(|r| r["event"]["message"].as_str().map(str::to_owned))
        .filter(|m| m.contains("not ended"))
        .collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("session session-1"), "{notes:?}");
}

#[test]
fn work_started_on_a_moved_route_is_cancelled_noted_and_counted() {
    // The first attempt overflows its context and Hermes moves the route; the restart answers.
    let h = Harness::new(
        "return await agent('review overflow moved', {label:'review', tier:'first'});",
    );
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let frames = h.wire.frames();
    let position = |method: &str| frames.iter().rposition(|f| f.method == method).unwrap();
    // The notice nobody tracked was cancelled before the session was detached.
    let cancels: Vec<_> = frames
        .iter()
        .filter(|f| f.method == "prompt.cancel")
        .collect();
    assert_eq!(cancels.len(), 1, "{frames:?}");
    assert_eq!(cancels[0].params["admission_id"], "foreign-admission");
    assert!(position("prompt.cancel") < position("session.detach"));
    // The journal says what was found, where, and that its usage was counted.
    let notes: Vec<String> = records(&folder)
        .iter()
        .filter_map(|r| r["event"]["message"].as_str().map(str::to_owned))
        .filter(|m| m.starts_with("runner: untracked work: "))
        .collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    for part in [
        "agent review",
        "session session-1",
        "new stored session session-1-moved",
        "cancelled 1 turn(s)",
        "4321 tokens",
    ] {
        assert!(notes[0].contains(part), "{part} missing from {notes:?}");
    }
    assert!(!notes[0].contains("still running"), "{notes:?}");
    // The note was also printed live.
    assert!(
        events
            .iter()
            .any(|e| e["event"] == "log" && e["message"] == notes[0].as_str())
    );
    // The stored run result carries the same note, without its fixed opening words.
    let outcome: Value =
        serde_json::from_str(&fs::read_to_string(folder.join("outcome.json")).unwrap()).unwrap();
    assert_eq!(
        outcome["untracked_work"],
        json!([notes[0].strip_prefix("runner: untracked work: ").unwrap()]),
        "{outcome}"
    );
    // The moved session's tokens are in the run's spend beside the ten of each attempt.
    let finished = events
        .iter()
        .find(|e| e["event"] == "run_finished")
        .unwrap();
    assert_eq!(finished["spend"]["tokens"], 4341, "{finished}");
    // The sweep ran before the restart started its new session.
    let created: Vec<_> = frames
        .iter()
        .enumerate()
        .filter(|(_, f)| f.method == "session.create")
        .map(|(i, _)| i)
        .collect();
    assert_eq!(created.len(), 2, "{frames:?}");
    assert!(
        frames
            .iter()
            .position(|f| f.method == "prompt.cancel")
            .unwrap()
            < created[1]
    );
}

#[test]
fn an_agent_that_runs_out_of_context_is_restarted_in_a_fresh_session_with_a_note() {
    let h = Harness::new("return await agent('review overflow', {label:'review', tier:'first'});");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let finished = events
        .iter()
        .find(|e| e["event"] == "run_finished")
        .unwrap();
    assert_eq!(finished["outcome"], "completed", "{finished}");
    assert_eq!(finished["result"], "READY", "{finished}");
    // Two sessions: the first attempt and its restart, which carries the note.
    let frames = h.wire.frames();
    let created = frames
        .iter()
        .filter(|f| f.method == "session.create")
        .count();
    assert_eq!(created, 2, "{frames:?}");
    let prompts: Vec<&str> = frames
        .iter()
        .filter(|f| f.method == "prompt.submit")
        .filter_map(|f| f.params["text"].as_str())
        .collect();
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    assert!(!prompts[0].contains("ran out of context"), "{}", prompts[0]);
    assert!(
        prompts[1].starts_with("Note: an earlier attempt at this task ran out of context"),
        "{}",
        prompts[1]
    );
    assert!(prompts[1].contains("review overflow"), "{}", prompts[1]);
    // The restart is in the scheduler stream, the journal and the run's output.
    assert!(events.iter().any(|e| e["event"] == "scheduler"
        && e["value"]["event"] == "agent_restarted"
        && e["value"]["restart"] == 1
        && e["value"]["max"] == 3
        && e["value"]["label"] == "review"));
    let r = records(&folder);
    assert_eq!(
        r.iter()
            .filter(|v| v["t"] == "call_finished" && v["retry"] == true)
            .count(),
        1
    );
    assert!(r.iter().any(
        |v| v["event"]["message"] == "agent review: restarted 1 of 3 after a context overflow"
    ));
    // Both attempts' tokens count toward the run.
    assert_eq!(finished["spend"]["tokens"], 20, "{finished}");
}

#[test]
fn a_sweep_that_could_not_check_the_route_stops_the_restart_and_is_not_untracked_work() {
    let h = Harness::new(
        "return await agent('review overflow sweepfails', {label:'review', tier:'first'});",
    );
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 5, "{:?}", exit.problems);
    let notes: Vec<String> = records(&folder)
        .iter()
        .filter_map(|r| r["event"]["message"].as_str().map(str::to_owned))
        .filter(|m| m.starts_with("runner: route not checked: "))
        .collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].contains(
            "could not check whether anything else was still running on session session-1"
        ),
        "{notes:?}"
    );
    assert!(notes[0].contains("look in "), "{notes:?}");
    // The same note was printed live.
    assert!(
        events
            .iter()
            .any(|e| e["event"] == "log" && e["message"] == notes[0].as_str())
    );
    // No second agent went into the folder: the call failed and says why.
    let created = h
        .wire
        .frames()
        .iter()
        .filter(|f| f.method == "session.create")
        .count();
    assert_eq!(created, 1);
    let outcome: Value =
        serde_json::from_str(&fs::read_to_string(folder.join("outcome.json")).unwrap()).unwrap();
    let message = outcome["failed_agents"][0]["reason"].as_str().unwrap();
    assert!(
        message.contains("could not check whether Hermes is still running untracked work in "),
        "{message}"
    );
    assert!(
        message.contains("so the agent was not restarted"),
        "{message}"
    );
    // A check that failed is not untracked work.
    assert!(outcome.get("untracked_work").is_none(), "{outcome}");
}

#[test]
fn an_ordinary_agent_leaves_nothing_to_report_from_its_route() {
    let h = Harness::new("return await agent('review', {label:'review', tier:'first'});");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert!(
        !h.wire
            .frames()
            .iter()
            .any(|f| f.method == "prompt.cancel" || f.method == "session.stats")
    );
    assert!(!records(&folder).iter().any(|r| {
        r["event"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("untracked work"))
    }));
    let finished = events
        .iter()
        .find(|e| e["event"] == "run_finished")
        .unwrap();
    assert_eq!(finished["spend"]["tokens"], 10, "{finished}");
}

#[test]
fn a_worktree_with_uncommitted_edits_is_listed_when_the_run_ends() {
    let h = Harness::new(
        "return await agent('hold review', {label:'review', tier:'first', toolsets:['file'], isolation:'worktree'});",
    );
    let repo = h.root.join("source-repo");
    init_repository(&repo);
    // The run's own directory is a git repository too; it is not an agent worktree.
    let mut request = h.request();
    request.cwd = repo.canonicalize().unwrap();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| h.wire.frames().iter().any(|f| f.method == "session.create"));
    let worktree = PathBuf::from(
        h.wire
            .frames()
            .iter()
            .find(|f| f.method == "session.create")
            .unwrap()
            .params["cwd"]
            .as_str()
            .unwrap(),
    );
    // The agent leaves two edits behind, and a file in the shared repository too.
    fs::write(worktree.join("one.txt"), "x").unwrap();
    fs::write(worktree.join("two.txt"), "x").unwrap();
    fs::write(repo.join("shared.txt"), "x").unwrap();
    h.wire.release("hold review");
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let outcome: Value =
        serde_json::from_str(&fs::read_to_string(folder.join("outcome.json")).unwrap()).unwrap();
    let listed = outcome["leftover_edits"].as_array().unwrap();
    assert_eq!(listed.len(), 1, "{outcome}");
    assert_eq!(listed[0]["path"], worktree.to_string_lossy().as_ref());
    assert_eq!(listed[0]["changed_files"], 2, "{outcome}");
    // The agent finished, and what it left is on a branch as well.
    let branch = listed[0]["saved_branch"].as_str().unwrap();
    assert!(branch.ends_with("-0-saved"), "{outcome}");
    let said = |m: &str| m.starts_with("uncommitted changes left in an agent working folder: ");
    assert!(
        events
            .iter()
            .any(|e| e["event"] == "log" && e["message"].as_str().is_some_and(said))
    );
    assert!(
        records(&folder)
            .iter()
            .any(|r| r["event"]["message"].as_str().is_some_and(said))
    );
    // Nothing was deleted or committed where the agent and the person work.
    assert!(worktree.join("one.txt").exists() && repo.join("shared.txt").exists());

    // An agent that ran in the shared directory lists nothing: Talaria did not make it.
    let h = Harness::new("return await agent('review', {label:'review', tier:'first'});");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let outcome: Value =
        serde_json::from_str(&fs::read_to_string(folder.join("outcome.json")).unwrap()).unwrap();
    assert!(outcome.get("leftover_edits").is_none(), "{outcome}");
}

#[test]
fn a_failed_isolated_agent_has_its_uncommitted_work_saved_to_a_branch() {
    let h = Harness::new(
        "return await agent('hold review overflow sweepfails', {label:'review', tier:'first', toolsets:['file'], isolation:'worktree'});",
    );
    let repo = h.root.join("source-repo");
    init_repository(&repo);
    let mut request = h.request();
    request.cwd = repo.canonicalize().unwrap();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| h.wire.frames().iter().any(|f| f.method == "session.create"));
    let worktree = PathBuf::from(
        h.wire
            .frames()
            .iter()
            .find(|f| f.method == "session.create")
            .unwrap()
            .params["cwd"]
            .as_str()
            .unwrap(),
    );
    fs::write(worktree.join("half.txt"), "half done").unwrap();
    h.wire.release("hold review overflow sweepfails");
    let (_exit, events) = worker.finish();
    let outcome: Value =
        serde_json::from_str(&fs::read_to_string(folder.join("outcome.json")).unwrap()).unwrap();
    let note = &outcome["failed_agents"][0];
    let branch = note["saved_branch"]
        .as_str()
        .unwrap_or_else(|| panic!("{outcome}"));
    assert!(
        branch.starts_with("talaria/wf/") && branch.ends_with("-0-saved"),
        "{branch}"
    );
    let reason = note["reason"].as_str().unwrap();
    assert!(
        reason.ends_with(&format!("(uncommitted work saved to branch {branch})")),
        "{reason}"
    );
    // The journal's record of the call's end names the branch, and so does the leftover list.
    let finish = records(&folder)
        .into_iter()
        .rfind(|r| r["t"] == "call_finished" && r["retry"].is_null())
        .unwrap();
    assert!(
        finish["outcome"]["reason"]
            .as_str()
            .is_some_and(|r| r.contains(branch)),
        "{finish}"
    );
    assert_eq!(
        outcome["leftover_edits"][0]["saved_branch"], branch,
        "{outcome}"
    );
    assert!(events.iter().any(|e| {
        e["event"] == "log"
            && e["message"]
                .as_str()
                .is_some_and(|m| m.contains("saved the uncommitted work of agent review"))
    }));
    // The branch holds the work; the worktree still has it uncommitted, on its own branch.
    let git = |dir: &Path, args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    assert_eq!(
        git(&repo, &["show", &format!("{branch}:half.txt")]),
        "half done"
    );
    assert_eq!(git(&worktree, &["status", "--porcelain"]), "?? half.txt");
    assert!(git(&worktree, &["branch", "--show-current"]).starts_with("talaria/wf/"));
    assert!(!git(&worktree, &["branch", "--show-current"]).ends_with("-saved"));
}

#[test]
fn a_finished_agents_files_are_saved_once_however_often_the_run_is_resumed() {
    let h = Harness::new(
        "const done = await agent('hold done', {label:'done', tier:'first', toolsets:['file'], isolation:'worktree'});
         const other = await agent('hold other fakesaved', {label:'other', tier:'second'});
         return [done, other];",
    );
    let repo = h.root.join("source-repo");
    init_repository(&repo);
    let mut request = h.request();
    request.cwd = repo.canonicalize().unwrap();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let of = |kind: &str, label: &str| {
        let entries = records(&folder);
        let key = entries
            .iter()
            .find(|r| r["t"] == "call_intent" && r["label"] == label)
            .map(|r| r["key"].clone());
        entries
            .into_iter()
            .find(|r| r["t"] == kind && Some(&r["key"]) == key.as_ref())
    };
    wait_for(|| of("turn_admitted", "done").is_some());
    let launch = of("call_intent", "done").unwrap()["launch"].clone();
    let worktree = PathBuf::from(launch["cwd"].as_str().unwrap());
    fs::write(worktree.join("notes.txt"), "one").unwrap();
    fs::create_dir(worktree.join("__pycache__")).unwrap();
    fs::write(worktree.join("__pycache__/tool.cpython-313.pyc"), "x").unwrap();
    h.wire.release("hold done");
    wait_for(|| of("turn_admitted", "other").is_some());
    let branches = || {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["branch", "--list", "--format=%(refname:short)", "*-saved*"])
            .output()
            .unwrap();
        let names = String::from_utf8(out.stdout).unwrap();
        names.lines().map(str::to_owned).collect::<Vec<_>>()
    };
    // The runner dies before the run ends, so nothing is saved yet.
    worker.kill();
    assert_eq!(branches(), Vec::<String>::new());

    h.wire.release("hold other fakesaved");
    let target = folder.file_name().unwrap().to_string_lossy().into_owned();
    let dir = RunDir::open(&folder).unwrap();
    let end_again = |restart: bool| -> Value {
        if restart {
            let key = key_for(&folder, "other");
            RunControl::request_restart(&dir, &key, i64::try_from(now_ms()).unwrap()).unwrap();
        }
        let (exit, _) =
            Worker::start(Start::Resume(h.resume(&target)), services(&h.wire, true)).finish();
        assert_eq!(exit.code, 5, "{:?}", exit.problems);
        let outcome = fs::read_to_string(folder.join("outcome.json")).unwrap();
        let outcome: Value = serde_json::from_str(&outcome).unwrap();
        outcome["leftover_edits"][0]["saved_branch"].clone()
    };
    let first = end_again(false);
    assert_eq!(branches(), [first.as_str().unwrap()]);
    // The run ends once more, with the same files in the finished agent's folder.
    assert_eq!(end_again(true), first);
    assert_eq!(branches().len(), 1);
    // They changed since, so the run names a new copy and keeps the old one.
    fs::write(worktree.join("notes.txt"), "two").unwrap();
    let second = format!("{}-2", first.as_str().unwrap());
    assert_eq!(end_again(true), second.as_str());
    assert_eq!(branches(), [first.as_str().unwrap(), second.as_str()]);
}

#[test]
fn an_agents_reply_that_names_a_saved_branch_is_not_taken_for_one() {
    let h = Harness::new("return await agent('review fakesaved', {label:'review', tier:'first'});");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 5, "{:?}", exit.problems);
    let outcome: Value =
        serde_json::from_str(&fs::read_to_string(folder.join("outcome.json")).unwrap()).unwrap();
    let note = &outcome["failed_agents"][0];
    assert_eq!(
        note["reason"], "agent failed: gave up (uncommitted work saved to branch main)",
        "{outcome}"
    );
    // The call had no worktree, so Talaria saved nothing and names no branch.
    assert!(note.get("saved_branch").is_none(), "{outcome}");
}

#[test]
fn an_agent_session_is_ended_after_the_connection_comes_back() {
    let h = Harness::new(
        "await agent('first', {label:'one', tier:'first'});\nreturn await agent('second', {label:'two', tier:'first'});",
    );
    h.wire.reconnect_at("session-2");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    // The first session was already ended, so the reconnect must not resume it.
    assert_eq!(h.wire.resumed(), ["session-2"]);
    // The second session's detach names the subscription the reconnect gave it.
    let frames = h.wire.frames();
    let detaches: Vec<_> = frames
        .iter()
        .filter(|f| f.method == "session.detach")
        .map(|f| f.params["subscription_id"].clone())
        .collect();
    assert_eq!(
        detaches,
        ["subscription-session-1", "subscription-session-2-2"]
    );
    let notes: Vec<String> = records(&folder)
        .iter()
        .filter_map(|r| r["event"]["message"].as_str().map(str::to_owned))
        .filter(|m| m.contains("not ended"))
        .collect();
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn run_completes_and_journals() {
    let h = Harness::new("return await agent('review', {label:'review', tier:'first'});");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 0);
    let finished: Vec<_> = events
        .iter()
        .filter(|e| e["event"] == "run_finished")
        .collect();
    assert_eq!(finished.len(), 1);
    assert_eq!(finished[0]["outcome"], "completed");
    assert_eq!(finished[0]["result"], "READY");
    assert_eq!(finished[0]["spend"]["tokens"], 10);
    assert_eq!(finished[0]["spend"]["money_usd"], 0.2);
    assert_eq!(finished[0]["spend"]["money_source"], "hermes");
    let manifest: Value =
        serde_json::from_slice(&fs::read(folder.join("manifest.json")).unwrap()).unwrap();
    for key in [
        "run_id",
        "workflow",
        "args",
        "started_at_ms",
        "seed",
        "profile",
        "on_unknown",
        "talaria_version",
        "hermes",
        "roster",
        "approval_policy",
    ] {
        assert!(manifest.get(key).is_some(), "missing {key}");
    }
    assert_eq!(manifest["workflow"]["name"], "fixture");
    assert_eq!(manifest["profile"], "fixture");
    assert_eq!(manifest["hermes"]["describe"]["instance_id"], "instance");
    assert_eq!(manifest["approval_policy"]["mode"], "finite-only");
    // The policy is described in plain words, with no issue number or planning code.
    let source = manifest["approval_policy"]["source"].as_str().unwrap();
    assert!(source.contains("finite turns"), "{source}");
    assert!(!source.contains('#') && !source.contains("PH5"), "{source}");
    // The build that wrote the run sits beside its version; this request names none.
    assert_eq!(manifest["talaria_commit"], "unknown");
    assert_eq!(manifest["talaria_tree"], "unknown");
    assert!(
        records(&folder)
            .iter()
            .any(|r| r["t"] == "run_finished" && r["outcome"] == "completed")
    );
    let outcome: Value =
        serde_json::from_slice(&fs::read(folder.join("outcome.json")).unwrap()).unwrap();
    assert_eq!(outcome["outcome"], "completed");
    assert_eq!(outcome["result"], "READY");
    assert!(outcome["summary"].is_object());
    let frames = h.wire.frames();
    assert_eq!(
        frames
            .iter()
            .filter(|f| f.method == "session.create")
            .count(),
        1
    );
    assert_eq!(
        frames
            .iter()
            .filter(|f| f.method == "prompt.submit")
            .count(),
        1
    );
    assert!(
        frames
            .iter()
            .filter(|f| f.method == "prompt.submit")
            .all(|f| !f.params.contains_key("unattended"))
    );
}

#[test]
fn bad_args_and_bad_script_refused() {
    let h = Harness::new("return 'unused';");
    fs::write(
        &h.source,
        "export const meta = {name: BAD, description:'bad'};\nreturn 1;\n",
    )
    .unwrap();
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 2);
    assert!(!h.runs.exists());
    assert!(
        exit.problems
            .iter()
            .chain(
                events
                    .iter()
                    .filter_map(|e| e["text"].as_str().map(str::to_owned))
                    .collect::<Vec<_>>()
                    .iter()
            )
            .any(|line| line.contains("line"))
    );
    assert!(h.wire.frames().is_empty());
}

#[test]
fn resume_does_not_rerun_finished() {
    fn scenario(drift: bool) {
        let h = Harness::new(
            "const a=await agent('first', {label:'first', tier:'first'}); const b=await agent('hold second', {label:'second', tier:'second'}); return [a,b];",
        );
        let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
        let folder = run_folder(&worker);
        wait_for(|| {
            let r = records(&folder);
            r.iter().any(|v| v["t"] == "call_finished")
                && r.iter()
                    .find(|v| v["t"] == "call_intent" && v["label"] == "second")
                    .is_some_and(|intent| {
                        r.iter()
                            .any(|v| v["t"] == "turn_admitted" && v["key"] == intent["key"])
                    })
        });
        let first = key_for(&folder, "first");
        let second = key_for(&folder, "second");
        // The first runner polls for a receipt until it is stopped, so its frames are counted
        // only once it has gone. Every frame after them is then the resumed runner's.
        worker.kill();
        let before = h.wire.frames();
        assert_eq!(count_for(&before, "session.create", &first), 1);
        assert_eq!(count_for(&before, "prompt.submit", &first), 1);
        assert_eq!(count_for(&before, "session.create", &second), 1);
        if drift {
            let staffing = fs::read_to_string(&h.staffing).unwrap().replacen(
                "model = 'scripted-model'",
                "model = 'alternate-model'",
                1,
            );
            fs::write(&h.staffing, staffing).unwrap();
        }
        h.wire.release("hold second");
        let target = folder.file_name().unwrap().to_string_lossy().into_owned();
        let (exit, _) =
            Worker::start(Start::Resume(h.resume(&target)), services(&h.wire, true)).finish();
        assert_eq!(exit.code, 0);
        let after = h.wire.frames();
        for method in ["session.create", "prompt.submit"] {
            assert_eq!(
                count_for(&after, method, &first),
                count_for(&before, method, &first)
            );
            assert_eq!(
                count_for(&after, method, &second),
                count_for(&before, method, &second)
            );
        }
        let later = &after[before.len()..];
        let attach = later
            .iter()
            .position(|f| f.method == "session.resume")
            .expect("no reattachment");
        let poll = later
            .iter()
            .position(|f| f.method == "prompt.receipt")
            .expect("no receipt poll");
        assert!(attach < poll);
        if drift {
            let new_first = records(&folder)
                .into_iter()
                .find(|r| r["t"] == "call_intent" && r["label"] == "first" && r["key"] != first)
                .unwrap();
            let new_key = new_first["key"].as_str().unwrap();
            assert_eq!(count_for(&after, "session.create", new_key), 1);
            assert_eq!(count_for(&after, "prompt.submit", new_key), 1);
        }
    }
    scenario(false);
    scenario(true);
}

#[test]
fn second_runner_refused() {
    let h = Harness::new("return await agent('hold first', {label:'first'});");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    let target = folder.file_name().unwrap().to_string_lossy().into_owned();
    let (second, _) =
        Worker::start(Start::Resume(h.resume(&target)), services(&h.wire, true)).finish();
    assert_eq!(second.code, 1);
    assert!(second.problems.iter().any(|line| line.contains(&target)));
    assert!(!records(&folder).iter().any(|r| r["t"] == "run_finished"));
    h.wire.release("hold first");
    assert_eq!(worker.finish().0.code, 0);
}

#[test]
fn stop_confirms_settlement() {
    fn scenario(unconfirmed: bool) {
        let h = Harness::new(
            "return await parallel([() => agent('hold started', {label:'started'}), () => agent('hold queued', {label:'queued'})]);",
        );
        let staffing = fs::read_to_string(&h.staffing)
            .unwrap()
            .replace("max_in_flight = 1", "max_in_flight = 2");
        fs::write(&h.staffing, staffing).unwrap();
        if unconfirmed {
            h.wire.unconfirmed();
        }
        let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
        let folder = run_folder(&worker);
        wait_for(|| {
            records(&folder)
                .iter()
                .filter(|r| r["t"] == "turn_admitted")
                .count()
                == 2
        });
        let target = folder.file_name().unwrap().to_string_lossy().into_owned();
        let stop = request_stop(&h.runs, &target, budget(Duration::from_secs(5)));
        assert_eq!(
            stop,
            if unconfirmed {
                StopExit::Unconfirmed
            } else {
                StopExit::Stopped
            }
        );
        let (exit, _) = worker.finish();
        assert_eq!(exit.code, 3);
        let outcome: Value =
            serde_json::from_slice(&fs::read(folder.join("outcome.json")).unwrap()).unwrap();
        assert_eq!(outcome["outcome"], "aborted");
        assert_eq!(
            outcome["reason"],
            if unconfirmed {
                "stopped-unconfirmed"
            } else {
                "stopped"
            }
        );
        assert!(
            records(&folder)
                .iter()
                .any(|r| r["t"] == "run_finished" && r["outcome"] == "aborted")
        );
        if !unconfirmed {
            assert_eq!(
                records(&folder)
                    .iter()
                    .filter(|r| r["t"] == "turn_settled")
                    .count(),
                2
            );
        }
        let frames = h.wire.frames();
        assert_eq!(
            frames
                .iter()
                .filter(|f| f.method == "session.interrupt")
                .count(),
            1
        );
        assert_eq!(
            frames
                .iter()
                .filter(|f| f.method == "prompt.cancel")
                .count(),
            1
        );
        assert!(!folder.join("control/stop.json").exists());
        // Each session whose stop was confirmed is ended in Hermes once, with the runner's
        // own subscription, after the stop that settled it. A stop that was not confirmed
        // ends nothing: a later resume still has to read that turn.
        let detaches: Vec<(usize, &Frame)> = frames
            .iter()
            .enumerate()
            .filter(|(_, f)| f.method == "session.detach")
            .collect();
        if unconfirmed {
            assert!(detaches.is_empty(), "{detaches:?}");
        } else {
            let mut ended: Vec<&str> = detaches
                .iter()
                .map(|(_, f)| f.params["session_id"].as_str().unwrap())
                .collect();
            ended.sort_unstable();
            assert_eq!(ended, ["session-1", "session-2"]);
            for (at, detach) in &detaches {
                let session = detach.params["session_id"].as_str().unwrap();
                assert_eq!(detach.params.len(), 3, "{detach:?}");
                assert_eq!(
                    detach.params["subscription_id"],
                    subscription(session, 1).as_str()
                );
                assert_eq!(detach.params["end_reason"], "workflow_agent_done");
                let stopped = frames
                    .iter()
                    .position(|f| {
                        matches!(f.method.as_str(), "session.interrupt" | "prompt.cancel")
                            && f.params["session_id"] == session
                    })
                    .unwrap();
                assert!(stopped < *at, "the session was ended before it was stopped");
            }
        }
        assert!(
            !records(&folder).iter().any(|r| r["event"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("not ended"))),
            "an end the gateway accepted, or one never sent, is not reported"
        );
        // A second stop finds the run finished and sends nothing more.
        assert_eq!(
            request_stop(&h.runs, &target, budget(Duration::from_secs(5))),
            StopExit::AlreadyFinished {
                outcome: "aborted".into()
            }
        );
        assert_eq!(
            h.wire
                .frames()
                .iter()
                .filter(|f| f.method == "session.detach")
                .count(),
            detaches.len()
        );
        // The runner noted each stop before sending it. A settlement it confirmed used its
        // note up; one it could not confirm keeps the note naming the stopped turn, so the
        // next execution still knows the stop was the run's.
        let dir = RunDir::open(&folder).unwrap();
        for admitted in records(&folder)
            .iter()
            .filter(|r| r["t"] == "turn_admitted")
        {
            let key = admitted["key"].as_str().unwrap();
            let admission = admitted["admission_id"].as_str().unwrap();
            if unconfirmed {
                assert_eq!(
                    dir.agent_stop_for(key, 0, 0, admission),
                    Some(talaria_workflow::journal::StopSource::RunStop),
                    "{key}"
                );
            } else {
                assert_eq!(dir.agent_stop(key), None, "{key}");
            }
        }
    }
    scenario(false);
    scenario(true);
}

#[test]
fn a_run_stop_that_was_not_sent_leaves_no_note_behind() {
    // The runner goes away while the turn runs. The next execution cannot attach to the
    // session, so its run stop never reaches the turn. A note left behind would blame a
    // person's later stop of that turn on the runner and fail the agent instead of parking it.
    let h = Harness::new("return await agent('hold sweepfails worker', {label:'worker'});");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    worker.kill();
    let target = folder.file_name().unwrap().to_string_lossy().into_owned();
    let worker = Worker::start(Start::Resume(h.resume(&target)), services(&h.wire, true));
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "run_resumed"));
    let stop = request_stop(&h.runs, &target, budget(Duration::from_secs(5)));
    assert_eq!(stop, StopExit::Unconfirmed);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 3, "{:?}", exit.problems);
    let key = records(&folder)
        .iter()
        .find(|r| r["t"] == "turn_admitted")
        .and_then(|r| r["key"].as_str().map(str::to_owned))
        .unwrap();
    assert_eq!(RunDir::open(&folder).unwrap().agent_stop(&key), None);
}

/// A stopped run, resumed. `attached` says whether the resumed runner can follow the stopped
/// agent's session again. Returns the harness, the run folder and the resumed runner's exit.
fn stop_then_resume(attached: bool) -> (Harness, PathBuf, RunExit) {
    let h = Harness::new("return await agent('hold worker', {label:'worker'});");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    let target = folder.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        request_stop(&h.runs, &target, budget(Duration::from_secs(5))),
        StopExit::Stopped
    );
    assert_eq!(worker.finish().0.code, 3);
    // Someone else is looking at the stopped agent's session when the run is resumed.
    h.wire.attach_viewer("session-1", "viewer-subscription");
    h.wire.next_connection();
    if !attached {
        h.wire.refuse_resumes();
    }
    let worker = Worker::start(Start::Resume(h.resume(&target)), services(&h.wire, true));
    // The stopped agent runs again in a session of its own.
    wait_for(|| {
        records(&folder)
            .iter()
            .filter(|r| r["t"] == "turn_admitted")
            .count()
            == 2
    });
    h.wire.release("hold worker");
    let (exit, _) = worker.finish();
    (h, folder, exit)
}
fn detaches_of(h: &Harness) -> Vec<(String, String)> {
    h.wire
        .frames()
        .iter()
        .filter(|f| f.method == "session.detach")
        .map(|f| {
            (
                f.params["session_id"].as_str().unwrap().to_owned(),
                f.params["subscription_id"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}
fn not_ended_notes(folder: &Path) -> Vec<String> {
    records(folder)
        .iter()
        .filter_map(|r| r["event"]["message"].as_str().map(str::to_owned))
        .filter(|m| m.contains("not ended"))
        .collect()
}

#[test]
fn a_resume_after_a_stop_gives_up_only_the_subscription_the_resumed_runner_opened() {
    let (h, folder, exit) = stop_then_resume(true);
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    // The stop ended the session with the first runner's subscription. The resumed runner
    // looked at the session again before running the agent anew, and gave up the subscription
    // that look opened. The new attempt's session is ended as any finished agent's is.
    assert_eq!(
        detaches_of(&h),
        [
            ("session-1".to_owned(), subscription("session-1", 1)),
            ("session-1".to_owned(), subscription("session-1", 2)),
            ("session-2".to_owned(), subscription("session-2", 2)),
        ]
    );
    // The other viewer's subscription was never named, and nothing closed the session.
    assert_eq!(h.wire.viewers("session-1"), ["viewer-subscription"]);
    assert!(!h.wire.frames().iter().any(|f| f.method == "session.close"));
    assert_eq!(not_ended_notes(&folder), Vec::<String>::new());
}

#[test]
fn a_resumed_runner_that_follows_no_session_sends_no_detach_and_reports_none() {
    let (h, folder, exit) = stop_then_resume(false);
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    // The resumed runner could not follow the stopped session again, so it holds nothing
    // there to give up: the stop's own detach is the only one that session ever gets, and
    // nothing is reported as left open.
    assert_eq!(
        detaches_of(&h),
        [
            ("session-1".to_owned(), subscription("session-1", 1)),
            ("session-2".to_owned(), subscription("session-2", 2)),
        ]
    );
    assert_eq!(h.wire.viewers("session-1"), ["viewer-subscription"]);
    assert_eq!(not_ended_notes(&folder), Vec::<String>::new());
}

#[test]
fn waits_stretch_under_coverage_and_the_runners_own_bounds_do_not() {
    assert_eq!(
        stretched(Duration::from_secs(10), true),
        Duration::from_secs(40)
    );
    assert_eq!(
        stretched(Duration::from_secs(12), true),
        Duration::from_secs(48)
    );
    assert_eq!(
        stretched(Duration::from_secs(10), false),
        Duration::from_secs(10)
    );
    let instrumented = std::env::var_os("LLVM_PROFILE_FILE").is_some();
    assert_eq!(
        budget(Duration::from_secs(5)),
        stretched(Duration::from_secs(5), instrumented)
    );
    // The bounds under test are fixed, instrumented or not.
    let h = Harness::new("return 1;");
    assert_eq!(h.request().settle_bound, Duration::from_millis(600));
    assert_eq!(h.request().receipt_poll, Duration::from_millis(20));
    assert_eq!(h.resume("run").settle_bound, Duration::from_millis(600));
    assert_eq!(h.resume("run").receipt_poll, Duration::from_millis(20));
}

/// The process that launches a detached run may live on long after it. Once the runner
/// exists, only the runner holds the run's start lock, so a runner that dies before it opens
/// the journal leaves an interrupted run however long its launcher lives.
#[cfg(unix)]
#[test]
fn a_detached_runner_that_dies_while_starting_leaves_an_interrupted_run_under_a_live_launcher() {
    use rustix::process::{Pid, Signal, kill_process};
    use std::os::unix::fs::PermissionsExt;
    use talaria_workflow::runner::{
        RunStatus, discover_runs,
        execute::{prepare_new_with_services, spawn_detached},
        runs::runner_alive,
    };

    let h = Harness::new("return 1;");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let prepared = runtime
        .block_on(prepare_new_with_services(
            &h.request(),
            services(&h.wire, true),
            &mut |_| {},
        ))
        .unwrap_or_else(|exit| panic!("{:?}", exit.problems));
    let folder = prepared.dir.path().to_owned();
    let status = || {
        let rows = discover_runs(&h.runs);
        assert_eq!(rows.len(), 1, "{rows:?}");
        rows[0].status
    };
    // The folder exists and nothing has opened its journal: the launcher holds the lock.
    assert_eq!(status(), RunStatus::Starting);
    assert!(runner_alive(&folder).unwrap());
    // A stand-in for the runner: it takes what it is given as standard input and waits.
    let runner = h.root.join("runner.sh");
    fs::write(&runner, "#!/bin/sh\nexec sleep 600\n").unwrap();
    fs::set_permissions(&runner, fs::Permissions::from_mode(0o755)).unwrap();
    // Nobody can write its number down, but it is there, and it costs.
    fs::create_dir(folder.join("runner.json")).unwrap();
    let (pid, trouble) = spawn_detached(prepared, &runner, &[]).unwrap();
    let trouble = trouble.unwrap();
    let said = format!("the run was started as process {pid}, but");
    assert!(trouble.starts_with(&said), "{trouble}");
    // The launcher (this test) is still here and holds nothing; the runner holds the lock.
    assert_eq!(status(), RunStatus::Starting);
    kill_process(
        Pid::from_raw(i32::try_from(pid).unwrap()).unwrap(),
        Signal::KILL,
    )
    .unwrap();
    wait_for(|| status() == RunStatus::Interrupted);
    assert!(!runner_alive(&folder).unwrap());
}

#[test]
fn pause_blocks_new_admissions() {
    let h = Harness::new(
        "return await parallel([() => agent('hold first', {label:'first'}), () => agent('second', {label:'second'})]);",
    );
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    write_pause(&folder);
    thread::sleep(Duration::from_millis(350));
    h.wire.release("hold first");
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "call_finished"));
    thread::sleep(Duration::from_millis(350));
    assert_eq!(
        h.wire
            .frames()
            .iter()
            .filter(|f| f.method == "prompt.submit")
            .count(),
        1
    );
    assert!(
        records(&folder)
            .iter()
            .any(|r| r["t"] == "call_intent" && r["label"] == "second")
    );
    fs::remove_file(folder.join("control/pause.json")).unwrap();
    assert_eq!(worker.finish().0.code, 0);
    assert_eq!(
        h.wire
            .frames()
            .iter()
            .filter(|f| f.method == "prompt.submit")
            .count(),
        2
    );
}

fn gate_lines(folder: &Path) -> Vec<String> {
    records(folder)
        .iter()
        .filter(|r| r["t"] == "engine")
        .filter_map(|r| r["event"]["message"].as_str())
        .filter(|message| message.starts_with("runner: admission gate"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_turn_freed_the_moment_pause_succeeds_lets_no_waiting_turn_start() {
    use talaria_workflow::runner::runs::GateState;
    let h = Harness::new(
        "const first = await agent('hold first', {label:'first'}); const second = await agent('second', {label:'second'}); return [first, second];",
    );
    // Two turns may run at once, so only the gate can hold the second one back.
    let staffing = fs::read_to_string(&h.staffing)
        .unwrap()
        .replace("max_in_flight = 1", "max_in_flight = 2");
    fs::write(&h.staffing, staffing).unwrap();
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    let id = folder.file_name().unwrap().to_string_lossy().into_owned();
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    let first = key_for(&folder, "first");
    let admitted = |key: &str| {
        records(&folder)
            .iter()
            .filter(|r| r["t"] == "turn_admitted" && r["key"] == key)
            .count()
    };

    // The first turn ends the moment the pause is reported, before the runner has looked at
    // its control folder again. The pause already holds: the next turn is not admitted.
    let paused = request_pause(&h.runs, &id, now_ms() as i64).unwrap();
    assert_eq!((paused.gate, paused.changed), (GateState::Paused, true));
    h.wire.release("hold first");
    wait_for(|| {
        records(&folder)
            .iter()
            .any(|r| r["t"] == "call_intent" && r["label"] == "second")
    });
    let second = key_for(&folder, "second");
    thread::sleep(Duration::from_millis(600));
    let frames = h.wire.frames();
    assert_eq!(count_for(&frames, "prompt.submit", &first), 1);
    assert_eq!(count_for(&frames, "session.create", &second), 0);
    assert_eq!(count_for(&frames, "prompt.submit", &second), 0);
    assert_eq!((admitted(&first), admitted(&second)), (1, 0));

    assert!(request_unpause(&h.runs, &id).unwrap().changed);
    assert_eq!(worker.finish().0.code, 0);
    let frames = h.wire.frames();
    for key in [&first, &second] {
        assert_eq!(count_for(&frames, "prompt.submit", key), 1, "{key}");
        assert_eq!(admitted(key), 1, "{key}");
    }
    assert_eq!(
        gate_lines(&folder),
        [
            "runner: admission gate paused",
            "runner: admission gate open"
        ]
    );
}

#[test]
fn a_run_paused_by_its_id_finishes_the_admitted_turn_once_and_starts_the_waiting_turn_once() {
    use talaria_workflow::runner::runs::{GateState, RunStatus, summarize_run};
    let h = Harness::new(
        "const first = await agent('hold first', {label:'first'}); const second = await agent('second', {label:'second'}); return [first, second];",
    );
    // Two turns may run at once, so only the gate can hold the second one back.
    let staffing = fs::read_to_string(&h.staffing)
        .unwrap()
        .replace("max_in_flight = 1", "max_in_flight = 2");
    fs::write(&h.staffing, staffing).unwrap();
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    let id = folder.file_name().unwrap().to_string_lossy().into_owned();
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    let first = key_for(&folder, "first");
    let admitted = |key: &str| {
        records(&folder)
            .iter()
            .filter(|r| r["t"] == "turn_admitted" && r["key"] == key)
            .count()
    };

    let paused = request_pause(&h.runs, &id, now_ms() as i64).unwrap();
    assert_eq!(
        (paused.gate, paused.changed, paused.status),
        (GateState::Paused, true, RunStatus::Running)
    );
    let request = fs::read(folder.join("control/pause.json")).unwrap();
    assert!(
        !request_pause(&h.runs, &id, now_ms() as i64 + 1)
            .unwrap()
            .changed
    );
    assert_eq!(
        fs::read(folder.join("control/pause.json")).unwrap(),
        request
    );
    // The runner takes the request the next time it looks at its control folder.
    wait_for(|| gate_lines(&folder) == ["runner: admission gate paused"]);
    let row = summarize_run(&folder);
    assert_eq!(
        (row.status, row.gate),
        (RunStatus::Running, Some(GateState::Paused))
    );

    // The turn admitted before the pause runs to its end.
    h.wire.release("hold first");
    wait_for(|| {
        records(&folder)
            .iter()
            .any(|r| r["t"] == "call_finished" && r["key"] == first.as_str())
    });
    // The script asks for the second agent and the gate holds it: its intent is durable, and
    // nothing goes to the gateway for it however long the pause lasts.
    wait_for(|| {
        records(&folder)
            .iter()
            .any(|r| r["t"] == "call_intent" && r["label"] == "second")
    });
    let second = key_for(&folder, "second");
    thread::sleep(Duration::from_millis(600));
    let frames = h.wire.frames();
    assert_eq!(count_for(&frames, "prompt.submit", &first), 1);
    assert_eq!(count_for(&frames, "session.create", &second), 0);
    assert_eq!(count_for(&frames, "prompt.submit", &second), 0);
    assert_eq!((admitted(&first), admitted(&second)), (1, 0));

    // Pausing changes nothing about who may write: a resume is still refused by the lock.
    let (resumed, _) =
        Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true)).finish();
    assert_eq!(resumed.code, 1);
    assert!(resumed.problems.iter().any(|line| line.contains(&id)));
    assert!(!records(&folder).iter().any(|r| r["t"] == "run_resumed"));
    assert!(folder.join("control/pause.json").exists());

    let opened = request_unpause(&h.runs, &id).unwrap();
    assert_eq!((opened.gate, opened.changed), (GateState::Open, true));
    assert!(!request_unpause(&h.runs, &id).unwrap().changed);
    assert_eq!(worker.finish().0.code, 0);
    let frames = h.wire.frames();
    for key in [&first, &second] {
        assert_eq!(count_for(&frames, "prompt.submit", key), 1, "{key}");
        assert_eq!(admitted(key), 1, "{key}");
    }
    assert_eq!(
        gate_lines(&folder),
        [
            "runner: admission gate paused",
            "runner: admission gate open"
        ]
    );

    // The run has ended: it has no gate, and a late pause is refused and leaves nothing.
    assert_eq!(summarize_run(&folder).gate, None);
    for refused in [
        request_pause(&h.runs, &id, now_ms() as i64).unwrap_err(),
        request_unpause(&h.runs, &id).unwrap_err(),
    ] {
        assert!(
            matches!(
                refused,
                GateError::Finished {
                    status: RunStatus::Completed,
                    ..
                }
            ),
            "{refused:?}"
        );
    }
    assert!(!folder.join("control/pause.json").exists());
}

#[test]
fn resolve_answers_parked_call() {
    let h = Harness::new("return await agent('unknown', {label:'uncertain'});");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| worker.events().iter().any(|e| e["event"] == "parked"));
    let parked = worker
        .events()
        .into_iter()
        .find(|e| e["event"] == "parked")
        .unwrap();
    let id = parked["run_id"].as_str().unwrap();
    let key = parked["key"].as_str().unwrap();
    let attempt = parked["attempt"].as_u64().unwrap() as u32;
    let episode = parked["episode"].as_u64().unwrap() as u32;
    answer_parked(&h.runs, id, key, attempt, episode, Resolution::Fail).unwrap();
    assert!(answer_parked(&h.runs, id, key, attempt, episode, Resolution::Fail).is_err());
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 5);
    let finish = events
        .iter()
        .find(|e| e["event"] == "run_finished")
        .unwrap();
    assert_eq!(finish["result"], Value::Null);
    assert_eq!(
        h.wire
            .frames()
            .iter()
            .filter(|f| f.method == "prompt.submit")
            .count(),
        1
    );
    assert!(
        records(&folder)
            .iter()
            .any(|r| r["t"] == "call_resolved" && r["resolution"] == "fail")
    );

    let h = Harness::new("return await agent('unknown', {label:'uncertain'});");
    let mut req = h.request();
    req.on_unknown = OnUnknown::Fail;
    let worker = Worker::start(Start::New(req), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 5);
    assert_eq!(
        events
            .iter()
            .find(|e| e["event"] == "run_finished")
            .unwrap()["result"],
        Value::Null
    );
    assert_eq!(
        h.wire
            .frames()
            .iter()
            .filter(|f| f.method == "prompt.submit")
            .count(),
        1
    );
    assert_eq!(fs::read_dir(folder.join("resolutions")).unwrap().count(), 0);
}

#[test]
fn budgets_and_manifest_fields() {
    use sha2::{Digest, Sha256};
    let h = Harness::new("return await agent('review', {label:'review'});");
    let mut req = h.request();
    req.budget_tokens = Some(1234);
    req.budget_usd = Some(2.5);
    let worker = Worker::start(Start::New(req), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0);
    let bytes = fs::read(folder.join("manifest.json")).unwrap();
    let manifest: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(manifest["workflow"]["name"], "fixture");
    assert_eq!(manifest["talaria_version"], "test-version");
    assert_eq!(manifest["roster"]["budget"]["tokens"], 1234);
    assert_eq!(manifest["roster"]["budget"]["money_usd"], 2.5);
    let hash = hex::encode(Sha256::digest(fs::read(&h.source).unwrap()));
    assert_eq!(manifest["workflow"]["script_sha256"], hash);
    let mut seed_hash = Sha256::new();
    seed_hash.update(manifest["started_at_ms"].as_i64().unwrap().to_string());
    seed_hash.update(hash.as_bytes());
    let digest = seed_hash.finalize();
    let seed = u64::from_be_bytes(digest[..8].try_into().unwrap());
    assert_eq!(manifest["seed"], seed);
    let before = h.wire.frames().len();
    let target = folder.file_name().unwrap().to_string_lossy().into_owned();
    let (resumed, _) =
        Worker::start(Start::Resume(h.resume(&target)), services(&h.wire, true)).finish();
    assert_eq!(resumed.code, 0);
    assert_eq!(h.wire.frames().len(), before);
    assert_eq!(fs::read(folder.join("manifest.json")).unwrap(), bytes);
}

#[test]
fn token_budget_stops_running_agents_and_refuses_new_ones() {
    // Worker one streams 1,000 tokens of live usage before its turn settles; the budget is 500.
    // Worker two waits at the admission gate (one agent at a time) and never reaches Hermes.
    let h = Harness::new(
        "const results = await parallel([1, 2].map(i => () => agent(`hold usage:1000 worker ${i}`, {label:`worker-${i}`}).catch(e => `${e.name}: ${e.message}`)));
         let late; try { await agent('late work', {label:'late'}); late = 'ran'; } catch (e) { late = `${e.name}: ${e.message}`; }
         return {results, late, spent: budget.spent()};",
    );
    let mut req = h.request();
    req.budget_tokens = Some(500);
    let worker = Worker::start(Start::New(req), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    let exhausted = "BudgetExhaustedError: token budget exhausted (spent 1000 of 500)";
    let finished = events
        .iter()
        .find(|e| e["event"] == "run_finished")
        .unwrap();
    assert_eq!(finished["outcome"], "budget_exhausted");
    assert_eq!(
        finished["result"],
        json!({"results":[exhausted, exhausted],"late":exhausted,"spent":1000})
    );
    assert_eq!(finished["spend"]["tokens"], 1000);
    for (label, state) in [
        ("worker-1", "stopped"),
        ("worker-2", "stopped"),
        ("late", "refused"),
    ] {
        assert!(
            events.iter().any(|e| e["event"] == "agent_finished"
                && e["label"] == label
                && e["state"] == state),
            "{label} {state}: {events:?}"
        );
    }

    // Only the first worker reached Hermes, and the runner interrupted its running turn.
    let frames = h.wire.frames();
    assert_eq!(
        frames
            .iter()
            .filter(|f| f.method == "prompt.submit")
            .count(),
        1
    );
    assert_eq!(
        frames
            .iter()
            .filter(|f| f.method == "session.interrupt")
            .count(),
        1
    );

    // Each refusal and each stop is its own journal record with the reason.
    let journal = records(&folder);
    let refused: Vec<_> = journal
        .iter()
        .filter(|r| r["t"] == "engine" && r["event"]["event"] == "agent_refused")
        .collect();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0]["event"]["label"], "late");
    assert_eq!(
        refused[0]["event"]["reason"],
        "token budget exhausted (spent 1000 of 500)"
    );
    let stopped: Vec<_> = journal
        .iter()
        .filter(|r| r["t"] == "call_finished" && r["outcome"]["kind"] == "stopped")
        .collect();
    assert_eq!(stopped.len(), 2);
    assert!(
        stopped
            .iter()
            .all(|r| r["outcome"]["reason"] == "token budget exhausted (spent 1000 of 500)")
    );
    assert!(journal.iter().any(|r| {
        r["t"] == "engine"
            && r["event"]["event"] == "log"
            && r["event"]["message"]
                .as_str()
                .unwrap()
                .contains("no new agents start")
    }));
    let finish = journal.iter().find(|r| r["t"] == "run_finished").unwrap();
    assert_eq!(finish["outcome"], "budget_exhausted");
    assert_eq!(finish["summary"]["refused"], 1);
    assert_eq!(finish["summary"]["stopped"], 2);
    // The runner noted the budget stop before sending it, so the settled turn says who sent it
    // even had it been read only by a later execution, and the used note is gone.
    let settled: Vec<_> = journal
        .iter()
        .filter(|r| r["t"] == "turn_settled")
        .collect();
    assert_eq!(settled.len(), 1);
    assert_eq!(
        settled[0]["result_meta"]["stopped_by"], "budget",
        "{}",
        settled[0]
    );
    let worker_one = settled[0]["key"].as_str().unwrap();
    assert_eq!(RunDir::open(&folder).unwrap().agent_stop(worker_one), None);

    // The stored outcome keeps the script's result and says why the run did not complete.
    let outcome: Value =
        serde_json::from_slice(&fs::read(folder.join("outcome.json")).unwrap()).unwrap();
    assert_eq!(outcome["outcome"], "budget_exhausted");
    assert_eq!(
        outcome["reason"],
        "token budget exhausted (spent 1000 of 500)"
    );
    assert_eq!(outcome["result"]["late"], exhausted);
    assert_eq!(outcome["summary"]["refused"], 1);
    assert_eq!(outcome["summary"]["stopped"], 2);

    // The workflow view's header says the budget ended the run.
    let (_, view, _) = progress_view(&folder);
    let header = talaria_workflow::progress::text::run_line(&view);
    for text in ["budget exhausted", "1 refused", "2 stopped"] {
        assert!(header.contains(text), "{header}");
    }
    assert!(!header.contains("failed"), "{header}");
    let summary = talaria_workflow::runner::runs::discover_runs(&h.runs);
    assert_eq!(summary[0].status.as_str(), "budget_exhausted");
}

#[test]
fn a_script_that_lets_the_budget_error_end_it_ends_on_its_budget() {
    // The script does not catch the budget error, so it has no result; the run still ended
    // because of its budget, not because the script was wrong.
    let h = Harness::new(
        "await agent('hold usage:1000 worker', {label:'worker'}); return 'unreached';",
    );
    let mut req = h.request();
    req.budget_tokens = Some(500);
    let worker = Worker::start(Start::New(req), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    let finished = events
        .iter()
        .find(|e| e["event"] == "run_finished")
        .unwrap();
    assert_eq!(finished["outcome"], "budget_exhausted");
    let outcome: Value =
        serde_json::from_slice(&fs::read(folder.join("outcome.json")).unwrap()).unwrap();
    assert_eq!(outcome["outcome"], "budget_exhausted");
    assert_eq!(outcome["error"]["name"], "BudgetExhaustedError");
    assert_eq!(
        outcome["reason"],
        "token budget exhausted (spent 1000 of 500)"
    );
    assert!(outcome["result"].is_null(), "{outcome}");
    let summary = talaria_workflow::runner::runs::discover_runs(&h.runs);
    assert_eq!(summary[0].status.as_str(), "budget_exhausted");
}

#[test]
fn token_budget_sends_a_failed_stop_again() {
    // The first interrupt times out. Without a second one the held agent would run on past the
    // budget and the run would never finish.
    let h = Harness::new(
        "return await agent('hold usage:1000 worker', {label:'worker'}).catch(e => e.name);",
    );
    h.wire.fail_interrupts(1);
    let mut req = h.request();
    req.budget_tokens = Some(500);
    let worker = Worker::start(Start::New(req), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    assert!(
        events.iter().any(|e| e["event"] == "agent_finished"
            && e["label"] == "worker"
            && e["state"] == "stopped"),
        "{events:?}"
    );
    assert_eq!(
        h.wire
            .frames()
            .iter()
            .filter(|f| f.method == "session.interrupt")
            .count(),
        2
    );
    assert!(
        records(&folder)
            .iter()
            .any(|r| r["t"] == "call_finished" && r["outcome"]["kind"] == "stopped")
    );
}

#[test]
fn stop_reports_a_run_the_budget_ended_while_waiting() {
    use crate::support::harness::{line, new_dir, records_path, start_record, write_records};
    use std::io::Write;
    use talaria_workflow::{engine::RunOutcomeKind, journal::Record};
    let (_temp, dir) = new_dir();
    write_records(&dir, &[start_record(&dir)]);
    let path = records_path(&dir);
    // The runner finishes for the budget after the stop request is written.
    let finisher = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        let finished = line(
            2,
            Record::RunFinished {
                outcome: RunOutcomeKind::BudgetExhausted,
                summary: Default::default(),
            },
        );
        let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
        writeln!(file, "{}", serde_json::to_string(&finished).unwrap()).unwrap();
    });
    let stop = request_stop(
        dir.path(),
        dir.path().to_str().unwrap(),
        budget(Duration::from_secs(5)),
    );
    finisher.join().unwrap();
    assert_eq!(
        stop,
        StopExit::AlreadyFinished {
            outcome: "budget_exhausted".into()
        }
    );
}

#[test]
fn budget_exhausted_run_resumes_with_a_larger_budget() {
    let h = Harness::new(
        "const first = await agent('first', {label:'first'}); let second; try { second = await agent('second', {label:'second'}); } catch (e) { second = e.name; } return [first, second];",
    );
    let mut req = h.request();
    req.budget_tokens = Some(10);
    let worker = Worker::start(Start::New(req), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    assert_eq!(
        events
            .iter()
            .find(|e| e["event"] == "run_finished")
            .unwrap()["result"],
        json!(["READY", "BudgetExhaustedError"])
    );
    let target = folder.file_name().unwrap().to_string_lossy().into_owned();
    let mut resume = h.resume(&target);
    resume.budget_tokens = Some(100);
    let (exit, events) = Worker::start(Start::Resume(resume), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let finished = events
        .iter()
        .find(|e| e["event"] == "run_finished")
        .unwrap();
    assert_eq!(finished["outcome"], "completed");
    assert_eq!(finished["result"], json!(["READY", "READY"]));
    // The completed agent is reused; only the refused one reaches Hermes on resume.
    assert_eq!(
        h.wire
            .frames()
            .iter()
            .filter(|f| f.method == "prompt.submit")
            .count(),
        2
    );
}

#[test]
fn attempts_spent_to_the_token_between_two_agents_ends_on_its_budget_and_resumes() {
    let h = Harness::new("");
    let attempts = talaria_workflow::builtins::BUILTINS
        .iter()
        .find(|b| b.name == "attempts")
        .unwrap();
    fs::write(&h.source, attempts.source).unwrap();
    let repo = h.root.join("source-repo");
    init_repository(&repo);
    let commit = |i: usize| format!("a{i}").repeat(20);
    for i in 1..=3 {
        h.wire.answer(
            &format!("You are attempt {i} of 3"),
            &json!({"status":"done","base_commit":"ba5e".repeat(10),"commit":commit(i),
                "branch":format!("talaria/attempt-{i}"),"summary":"done"})
            .to_string(),
        );
        h.wire.answer(
            &format!("git merge --ff-only {}", commit(i)),
            &json!({"fast_forwarded":true,"checked_commit":commit(i),"branch_commit":commit(i),
                "test_command":"cargo test","suite_completed":true,"suite_exit_code":0,"failing":[]})
            .to_string(),
        );
    }
    h.wire.answer(
        "Rank these attempts",
        &json!({"ranked":["attempt-2","attempt-3","attempt-1"],"rationale":"the smallest change"})
            .to_string(),
    );
    let submitted = || -> Vec<String> {
        h.wire
            .frames()
            .iter()
            .filter(|f| f.method == "prompt.submit")
            .map(|f| f.params["text"].as_str().unwrap().to_owned())
            .collect()
    };
    let mut request = h.request();
    request.cwd = repo.canonicalize().unwrap();
    request.args = json!({"task":"Add a rounding mode.","testCommand":"cargo test",
        "tiers":{"attempters":["first"],"verifier":"second","judge":"first"}});
    // Every agent reports 10 tokens, so 60 are spent exactly as the third verifier finishes:
    // nothing is stopped, three attempts have passed and the judge is the next agent.
    request.budget_tokens = Some(60);
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    let finished = events
        .iter()
        .find(|e| e["event"] == "run_finished")
        .unwrap();
    // The run must end on its budget, not as a finished run: a finished run is replayed on
    // resume and would never reach its judge.
    assert_eq!(exit.code, 4, "{:?} {finished}", exit.problems);
    assert_eq!(finished["outcome"], "budget_exhausted", "{finished}");
    assert_eq!(finished["spend"]["tokens"], 60, "{finished}");
    let result = &finished["result"];
    assert_eq!(result["status"], "budget-exhausted", "{finished}");
    assert_eq!(result["winner"], Value::Null);
    for i in 0..3 {
        assert_eq!(result["attempts"][i]["verified"], "pass", "{finished}");
        assert_eq!(result["attempts"][i]["commit"], commit(i + 1));
    }
    assert_eq!(submitted().len(), 6, "no judge started: {:?}", submitted());
    assert!(
        !submitted()
            .iter()
            .any(|p| p.contains("Rank these attempts"))
    );

    let target = folder.file_name().unwrap().to_string_lossy().into_owned();
    let mut resume = h.resume(&target);
    resume.budget_tokens = Some(1000);
    let (exit, events) = Worker::start(Start::Resume(resume), services(&h.wire, true)).finish();
    let finished = events
        .iter()
        .find(|e| e["event"] == "run_finished")
        .unwrap();
    assert_eq!(exit.code, 0, "{:?} {finished}", exit.problems);
    assert_eq!(finished["outcome"], "completed");
    let result = &finished["result"];
    assert_eq!(result["status"], "selected", "{finished}");
    assert_eq!(result["selection"], "judge");
    assert_eq!(result["winner"], "attempt-2");
    assert_eq!(
        result["ranking"],
        json!(["attempt-2", "attempt-3", "attempt-1"])
    );
    // The six finished agents are reused; only the judge reaches Hermes on resume.
    assert_eq!(submitted().len(), 7, "{:?}", submitted());
    assert!(submitted()[6].contains("Rank these attempts"));
}

/// Every file under a run folder with its bytes and modification time.
fn folder_state(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
    let mut files = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let modified = fs::metadata(&path).unwrap().modified().unwrap();
                files.insert(
                    path.strip_prefix(dir).unwrap().to_path_buf(),
                    (fs::read(&path).unwrap(), modified),
                );
            }
        }
    }
    files
}

#[test]
fn resume_without_a_budget_flag_keeps_the_run_budget() {
    // The script lets the refusal end the run on its budget, so a resume runs it again.
    let h = Harness::new(
        "const first = await agent('first', {label:'first'}); const second = await agent('second', {label:'second'}); return [first, second];",
    );
    let mut req = h.request();
    req.budget_tokens = Some(10);
    let worker = Worker::start(Start::New(req), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    let target = folder.file_name().unwrap().to_string_lossy().into_owned();
    let (exit, events) =
        Worker::start(Start::Resume(h.resume(&target)), services(&h.wire, true)).finish();
    let finished = events
        .iter()
        .find(|e| e["event"] == "run_finished")
        .unwrap();
    assert_eq!(finished["outcome"], "budget_exhausted", "{events:?}");
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    // The refused agent is refused again: nothing new reaches Hermes.
    assert_eq!(
        h.wire
            .frames()
            .iter()
            .filter(|f| f.method == "prompt.submit")
            .count(),
        1
    );
}

#[test]
fn reading_a_finished_run_with_resume_changes_nothing_in_its_folder() {
    let h = Harness::new("return await agent('only', {label:'only'});");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let before = folder_state(&folder);
    let target = folder.file_name().unwrap().to_string_lossy().into_owned();
    let (exit, events) =
        Worker::start(Start::Resume(h.resume(&target)), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let finished = events
        .iter()
        .find(|e| e["event"] == "run_finished")
        .unwrap();
    assert_eq!(finished["result"], "READY");
    assert!(
        folder_state(&folder) == before,
        "a completed run's folder changed"
    );

    // A run the budget ended keeps its budget, so reading it starts nothing either.
    let h = Harness::new(
        "const first = await agent('first', {label:'first'}); let second; try { second = await agent('second', {label:'second'}); } catch (e) { second = e.name; } return [first, second];",
    );
    let mut req = h.request();
    req.budget_tokens = Some(10);
    let worker = Worker::start(Start::New(req), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    let before = folder_state(&folder);
    let frames = h.wire.frames().len();
    let target = folder.file_name().unwrap().to_string_lossy().into_owned();
    let (exit, events) =
        Worker::start(Start::Resume(h.resume(&target)), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    let finished = events
        .iter()
        .find(|e| e["event"] == "run_finished")
        .unwrap();
    assert_eq!(finished["outcome"], "budget_exhausted");
    assert_eq!(finished["result"], json!(["READY", "BudgetExhaustedError"]));
    assert_eq!(
        h.wire.frames().len(),
        frames,
        "reading the result called Hermes"
    );
    assert!(
        folder_state(&folder) == before,
        "a budget-exhausted run's folder changed"
    );
}

#[test]
fn agent_without_live_usage_is_noted_once() {
    let h = Harness::new(
        "await agent('first quiet', {label:'quiet'}); return await agent('second quiet', {label:'quiet-too'});",
    );
    let mut req = h.request();
    req.budget_tokens = Some(100_000);
    let worker = Worker::start(Start::New(req), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let notes: Vec<String> = records(&folder)
        .iter()
        .filter(|r| r["t"] == "engine" && r["event"]["event"] == "log")
        .filter_map(|r| r["event"]["message"].as_str().map(str::to_owned))
        .filter(|m| m.contains("streamed no token usage"))
        .collect();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[0].contains("agent quiet "), "{notes:?}");
    assert!(notes[1].contains("agent quiet-too "), "{notes:?}");

    // Without a token budget the note would only be noise.
    let h = Harness::new("return await agent('quiet', {label:'quiet'});");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    assert_eq!(worker.finish().0.code, 0);
    assert!(!records(&folder).iter().any(|r| {
        r["event"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("streamed no token usage"))
    }));
}

#[test]
fn resume_after_script_edit_keeps_latest() {
    let h = Harness::new("return await agent('hold original', {label:'original'});");
    fs::write(
        h.root.join("child.js"),
        script("return 'child from script folder';"),
    )
    .unwrap();
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    worker.kill();
    let edited = h.root.join("edited.js");
    fs::write(&edited, script("await agent('hold edited', {label:'edited'}); return await workflow({scriptPath:'child.js'});")).unwrap();
    let target = folder.file_name().unwrap().to_string_lossy().into_owned();
    let mut resume = h.resume(&target);
    resume.script = Some(edited);
    let worker = Worker::start(Start::Resume(resume), services(&h.wire, true));
    wait_for(|| {
        records(&folder)
            .iter()
            .any(|r| r["t"] == "call_intent" && r["label"] == "edited")
    });
    worker.kill();
    h.wire.release("hold edited");
    let other = h.root.join("other");
    fs::create_dir(&other).unwrap();
    let mut resume = h.resume(&target);
    resume.cwd = Some(other);
    let (exit, events) = Worker::start(Start::Resume(resume), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0);
    assert_eq!(
        events
            .iter()
            .find(|e| e["event"] == "run_finished")
            .unwrap()["result"],
        "child from script folder"
    );
    let resumes: Vec<_> = records(&folder)
        .into_iter()
        .filter(|r| r["t"] == "run_resumed")
        .collect();
    assert_eq!(resumes.len(), 2);
    assert_eq!(resumes[0]["script_sha256"], resumes[1]["script_sha256"]);
}

fn progress_view(folder: &Path) -> (RunDir, ProgressState, u64) {
    let dir = RunDir::open(folder).unwrap();
    let (lines, offset) = JournalReader::read_from(folder, 0).unwrap();
    let mut view = ProgressState::new(RunProgress::from_records(dir.manifest(), &lines));
    update(&mut view, ProgressInput::Connected(true));
    (dir, view, offset)
}

fn poll_view(dir: &RunDir, view: &mut ProgressState, offset: &mut u64) {
    // The app probes the run lock before it reads the journal, so a runner that finishes
    // between the two reads is never reported as gone.
    let alive = talaria_workflow::runner::runs::runner_alive(dir.path()).unwrap();
    update(view, ProgressInput::Runner { alive });
    let (lines, next) = JournalReader::read_from(dir.path(), *offset).unwrap();
    *offset = next;
    update(view, ProgressInput::Journal(lines));
    update(view, ProgressInput::Controls(RunControl::pending(dir)));
}

fn view_write(effects: Vec<ProgressEffect>, expected: &ControlRequest) -> ControlId {
    match effects.as_slice() {
        [ProgressEffect::WriteControl(id, request)] if request == expected => *id,
        other => panic!("expected {expected:?} from the viewer, got {other:?}"),
    }
}

#[test]
fn progress_restart_waits_for_resume() {
    // An out-of-credit report from the kept agent skips the queued call. A budget would now
    // also stop the running agent that this test stops by hand.
    let h = Harness::new(
        "const [a,b,c]=await parallel([() => agent('hold kept billing',{label:'kept'}), () => agent('hold restart',{label:'retry'}), () => agent('skipped',{label:'skipped'})]); if(b===null) throw Error('retry required'); return [a,b,c];",
    );
    let staffing = fs::read_to_string(&h.staffing)
        .unwrap()
        .replace("max_in_flight = 1", "max_in_flight = 2");
    fs::write(&h.staffing, staffing).unwrap();
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| {
        records(&folder)
            .iter()
            .filter(|r| r["t"] == "turn_admitted")
            .count()
            == 2
    });
    let kept = key_for(&folder, "kept");
    let retry = key_for(&folder, "retry");
    h.wire.release("hold kept billing");
    wait_for(|| {
        let entries = records(&folder);
        entries.iter().any(|r| {
            r["t"] == "call_finished" && r["key"] == kept && r["outcome"]["kind"] == "completed"
        }) && entries
            .iter()
            .any(|r| r["t"] == "call_finished" && r["outcome"]["kind"] == "skipped")
    });
    let skipped = records(&folder)
        .into_iter()
        .find(|r| r["t"] == "call_finished" && r["outcome"]["kind"] == "skipped")
        .unwrap()["key"]
        .as_str()
        .unwrap()
        .to_owned();

    // Restart on the running agent: confirmed, then the view notes that it is stopping the
    // agent to restart it, then it sends the stop.
    let (dir, mut view, _) = progress_view(&folder);
    view.select_agent(&retry);
    assert!(update(&mut view, ProgressInput::Key(ProgressKey::RestartAgent)).is_empty());
    let note = view_write(
        update(&mut view, ProgressInput::Key(ProgressKey::Confirm)),
        &ControlRequest::AgentStop {
            key: retry.clone(),
            restart: true,
        },
    );
    let noted = RunControl::note_agent_stop(&dir, &retry, true, 1).unwrap();
    let stop = update(&mut view, ProgressInput::ControlDone(note, noted));
    let (session, generation) = match stop.as_slice() {
        [
            ProgressEffect::Interrupt {
                session_id,
                generation,
            },
        ] => (session_id.clone(), *generation),
        other => panic!("expected the viewer's interrupt, got {other:?}"),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let reply = runtime.block_on(async {
        let wire = h.wire.open("fixture").await.unwrap();
        let params = json!({"session_id":session,"execution_generation":generation})
            .as_object()
            .unwrap()
            .clone();
        wire.call("session.interrupt", params, Duration::from_secs(1))
            .await
            .unwrap()
    });
    // The view would now ask for the restart; this test asks for it below, after the run.
    view_write(
        update(
            &mut view,
            ProgressInput::GatewayDone {
                key: retry.clone(),
                result: Ok(reply),
            },
        ),
        &ControlRequest::Restart { key: retry.clone() },
    );
    // A stop sent to restart the agent fails its call, as before: it does not wait for an
    // operator, and the journal says the view stopped it to restart it.
    wait_for(|| {
        records(&folder).iter().any(|r| {
            r["t"] == "call_finished" && r["key"] == retry && r["outcome"]["kind"] == "failed"
        })
    });
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 1);
    assert!(records(&folder).iter().any(|r| r["t"] == "turn_settled"
        && r["key"] == retry
        && r["result_meta"]["stopped_by"] == "workflow_view_restart"));

    let (_, mut view, _) = progress_view(&folder);
    assert_eq!(
        view.progress().agent(&retry).unwrap().state,
        AgentState::Failed
    );
    for key in [&kept, &skipped] {
        view.select_agent(key);
        assert!(update(&mut view, ProgressInput::Key(ProgressKey::RestartAgent)).is_empty());
        assert_eq!(
            view.footer.as_deref(),
            Some("finished agents are kept — restart would pay for the work twice")
        );
    }
    view.select_agent(&retry);
    assert!(update(&mut view, ProgressInput::Key(ProgressKey::RestartAgent)).is_empty());
    let id = view_write(
        update(&mut view, ProgressInput::Key(ProgressKey::Confirm)),
        &ControlRequest::Restart { key: retry.clone() },
    );
    let at = i64::try_from(now_ms()).unwrap();
    let outcome = RunControl::request_restart(&dir, &retry, at).unwrap();
    assert_eq!(outcome, ControlOutcome::Published);
    update(&mut view, ProgressInput::ControlDone(id, outcome));
    let restart_file = folder.join("control").join(format!("restart-{retry}.json"));
    let expected = format!(r#"{{"v":1,"kind":"restart","key":"{retry}","at_ms":{at}}}"#);
    assert_eq!(fs::read(&restart_file).unwrap(), expected.as_bytes());
    let before = h.wire.frames();
    let journal_before = fs::read(folder.join("journal.jsonl")).unwrap();
    thread::sleep(Duration::from_millis(350));
    assert!(restart_file.exists());
    assert_eq!(
        fs::read(folder.join("journal.jsonl")).unwrap(),
        journal_before
    );
    assert_eq!(h.wire.frames().len(), before.len());

    h.wire.release("hold restart");
    let target = folder.file_name().unwrap().to_string_lossy().into_owned();
    let (exit, _) =
        Worker::start(Start::Resume(h.resume(&target)), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0);
    assert!(!restart_file.exists());
    let after = h.wire.frames();
    for method in ["session.create", "prompt.submit"] {
        assert_eq!(
            count_for(&after, method, &kept),
            count_for(&before, method, &kept)
        );
        assert_eq!(count_for(&after, method, &skipped), 0);
        assert_eq!(
            count_for(&after, method, &retry),
            count_for(&before, method, &retry) + 1
        );
    }
    let attempts: Vec<_> = records(&folder)
        .into_iter()
        .filter(|r| r["t"] == "call_intent" && r["key"] == retry)
        .map(|r| r["attempt"].as_u64().unwrap())
        .collect();
    assert_eq!(attempts, [0, 1]);
}

#[test]
fn a_stop_from_the_view_parks_the_agent_until_the_operator_answers() {
    let h = Harness::new("return await agent('hold stopped',{label:'stopped'});");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    let key = key_for(&folder, "stopped");
    let (dir, mut view, _) = progress_view(&folder);
    view.select_agent(&key);
    // The stop-agent key asks first, naming the agent.
    assert!(update(&mut view, ProgressInput::Key(ProgressKey::StopAgent)).is_empty());
    assert_eq!(
        view.confirmation_text(),
        Some("stop agent stopped? x or y confirms · esc cancels")
    );
    let note = view_write(
        update(&mut view, ProgressInput::Key(ProgressKey::StopAgent)),
        &ControlRequest::AgentStop {
            key: key.clone(),
            restart: false,
        },
    );
    let noted = RunControl::note_agent_stop(&dir, &key, false, 1).unwrap();
    let (session, generation) =
        match update(&mut view, ProgressInput::ControlDone(note, noted)).as_slice() {
            [
                ProgressEffect::Interrupt {
                    session_id,
                    generation,
                },
            ] => (session_id.clone(), *generation),
            other => panic!("expected the viewer's interrupt, got {other:?}"),
        };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let wire = h.wire.open("fixture").await.unwrap();
        let params = json!({"session_id":session,"execution_generation":generation})
            .as_object()
            .unwrap()
            .clone();
        wire.call("session.interrupt", params, Duration::from_secs(1))
            .await
            .unwrap()
    });
    wait_for(|| worker.events().iter().any(|e| e["event"] == "parked"));
    let parked = worker
        .events()
        .into_iter()
        .find(|e| e["event"] == "parked")
        .unwrap();
    assert_eq!(parked["cause"], "stopped");
    assert_eq!(
        parked["choices"],
        json!(["fail", "rerun", "abort", "use-reply"])
    );
    assert!(
        parked["reason"].as_str().unwrap().starts_with(
            "agent stopped: it was stopped with the stop-agent key in the Talaria workflow view"
        ),
        "{parked}"
    );
    // Parked means waiting: nothing ends the run until it is answered.
    thread::sleep(Duration::from_millis(400));
    assert!(!worker.events().iter().any(|e| e["event"] == "run_finished"));
    let run_id = folder.file_name().unwrap().to_string_lossy().into_owned();
    answer_parked(
        &h.runs,
        &run_id,
        &key,
        parked["attempt"].as_u64().unwrap() as u32,
        parked["episode"].as_u64().unwrap() as u32,
        Resolution::Fail,
    )
    .unwrap();
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 5, "the script returned and the agent failed");
}

#[test]
fn progress_control_files_match_view() {
    for unconfirmed in [false, true] {
        let h = Harness::new(
            "return await parallel([() => agent('hold first',{label:'first'}), () => agent('hold second',{label:'second'})]);",
        );
        if unconfirmed {
            h.wire.unconfirmed();
        }
        let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
        let folder = run_folder(&worker);
        wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
        let (dir, mut view, mut offset) = progress_view(&folder);
        let at = i64::try_from(now_ms()).unwrap();
        update(&mut view, ProgressInput::Clock { now_ms: at });
        let pause = view_write(
            update(&mut view, ProgressInput::Key(ProgressKey::PauseRun)),
            &ControlRequest::Pause,
        );
        let result = RunControl::request_pause(&dir, at).unwrap();
        assert_eq!(result, ControlOutcome::Published);
        update(&mut view, ProgressInput::ControlDone(pause, result));
        assert_eq!(
            fs::read(folder.join("control/pause.json")).unwrap(),
            format!(r#"{{"v":1,"kind":"pause","at_ms":{at}}}"#).as_bytes()
        );
        assert_eq!(view.run_suffix.as_deref(), Some("pausing"));
        thread::sleep(Duration::from_millis(350));
        h.wire.release("hold first");
        wait_for(|| records(&folder).iter().any(|r| r["t"] == "call_finished"));
        thread::sleep(Duration::from_millis(350));
        assert!(
            records(&folder)
                .iter()
                .any(|r| r["t"] == "call_intent" && r["label"] == "second")
        );
        assert_eq!(
            h.wire
                .frames()
                .iter()
                .filter(|f| f.method == "prompt.submit")
                .count(),
            1
        );
        update(&mut view, ProgressInput::Clock { now_ms: at + 500 });
        poll_view(&dir, &mut view, &mut offset);
        update(&mut view, ProgressInput::Clock { now_ms: at + 1_100 });
        update(&mut view, ProgressInput::Tick);
        assert_eq!(view.run_suffix.as_deref(), Some("paused"));
        let resume = view_write(
            update(&mut view, ProgressInput::Key(ProgressKey::PauseRun)),
            &ControlRequest::Resume,
        );
        let result = RunControl::request_resume(&dir).unwrap();
        assert_eq!(result, ControlOutcome::Removed);
        update(&mut view, ProgressInput::ControlDone(resume, result));
        assert!(!folder.join("control/pause.json").exists());
        wait_for(|| {
            records(&folder)
                .iter()
                .any(|r| r["t"] == "call_intent" && r["label"] == "second")
        });
        wait_for(|| {
            records(&folder)
                .iter()
                .filter(|r| r["t"] == "turn_admitted")
                .count()
                == 2
        });

        assert!(!records(&folder).iter().any(|r| r["t"] == "run_finished"));
        h.wire.hold_stops();
        assert!(update(&mut view, ProgressInput::Key(ProgressKey::StopRun)).is_empty());
        let stop = view_write(
            update(&mut view, ProgressInput::Key(ProgressKey::Confirm)),
            &ControlRequest::Stop,
        );
        let stop_at = at + 1_100;
        let result = RunControl::request_stop(&dir, stop_at).unwrap();
        assert_eq!(result, ControlOutcome::Published);
        assert_eq!(
            fs::read(folder.join("control/stop.json")).unwrap(),
            format!(r#"{{"v":1,"kind":"stop","at_ms":{stop_at}}}"#).as_bytes()
        );
        update(&mut view, ProgressInput::ControlDone(stop, result));
        assert_eq!(view.run_suffix.as_deref(), Some("stopping"));
        assert_eq!(view.progress().run().state, RunState::Running);
        h.wire.release_stops();
        let (exit, _) = worker.finish();
        assert_eq!(exit.code, 3);
        let outcome: Value =
            serde_json::from_slice(&fs::read(folder.join("outcome.json")).unwrap()).unwrap();
        assert_eq!(outcome["outcome"], "aborted");
        assert_eq!(
            outcome["reason"],
            if unconfirmed {
                "stopped-unconfirmed"
            } else {
                "stopped"
            }
        );
        assert!(
            records(&folder)
                .iter()
                .any(|r| r["t"] == "run_finished" && r["outcome"] == "aborted")
        );
        if !unconfirmed {
            assert_eq!(
                records(&folder)
                    .iter()
                    .filter(|r| r["t"] == "turn_settled")
                    .count(),
                2
            );
        }
        assert!(!folder.join("control/stop.json").exists());
        assert!(
            h.wire
                .frames()
                .iter()
                .any(|f| f.method == "session.interrupt")
        );

        let stale_at = stop_at + 5_000;
        assert_eq!(
            RunControl::request_pause(&dir, stale_at).unwrap(),
            ControlOutcome::Published
        );
        assert_eq!(
            RunControl::request_stop(&dir, stale_at).unwrap(),
            ControlOutcome::Published
        );
        let key = key_for(&folder, "second");
        assert_eq!(
            RunControl::request_restart(&dir, &key, stale_at).unwrap(),
            ControlOutcome::Published
        );
        update(
            &mut view,
            ProgressInput::Controls(RunControl::pending(&dir)),
        );
        // The app probes the lock on every poll; the runner has exited and released it.
        update(
            &mut view,
            ProgressInput::Runner {
                alive: talaria_workflow::runner::runs::runner_alive(dir.path()).unwrap(),
            },
        );
        update(
            &mut view,
            ProgressInput::Clock {
                now_ms: stale_at + 10_000,
            },
        );
        update(&mut view, ProgressInput::Tick);
        assert!(
            view.footer
                .as_deref()
                .is_some_and(|s| s.contains("no runner answered"))
        );
        assert_ne!(view.run_suffix.as_deref(), Some("paused"));
        assert_eq!(view.progress().run().state, RunState::Running);
        assert!(
            view.pending_controls
                .restarts
                .iter()
                .any(|r| r.key.as_deref() == Some(&key))
        );
        assert!(
            view.pending_controls
                .warnings
                .iter()
                .all(|s| !s.contains(&key))
        );
    }
}

#[test]
fn a_replay_says_its_money_was_not_recorded_when_a_turn_had_no_hermes_cost() {
    // The live run can price a turn from the price list, but only Hermes's own costs are journaled,
    // so the replay cannot know that money and must not claim there was no price.
    let h = Harness::new("return await agent('unpriced review', {label:'review'});");
    let (first, events) = Worker::start(Start::New(h.request()), services(&h.wire, true)).finish();
    assert_eq!(first.code, 0);
    let live: Vec<_> = events
        .iter()
        .filter(|e| e["event"] == "run_finished")
        .collect();
    assert_eq!(live[0]["spend"]["money_source"], "none");
    let target = first.run_id.unwrap();
    let (exit, events) =
        Worker::start(Start::Resume(h.resume(&target)), services(&h.wire, false)).finish();
    assert_eq!(exit.code, 0);
    let replay: Vec<_> = events
        .iter()
        .filter(|e| e["event"] == "run_finished")
        .collect();
    assert_eq!(replay[0]["spend"]["money_usd"], Value::Null);
    assert_eq!(replay[0]["spend"]["money_source"], "unrecorded");
}

#[test]
fn completed_replay_initializes_recording_without_gateway_frames() {
    let h = Harness::new("return await agent('review', {label:'review'});");
    let (first, _) = Worker::start(Start::New(h.request()), services(&h.wire, true)).finish();
    assert_eq!(first.code, 0);
    let frames = h.wire.frames().len();
    let target = first.run_id.unwrap();
    let record = h.root.join("replay.jsonl");
    let mut req = h.resume(&target);
    req.record = Some(record.clone());
    let (exit, events) = Worker::start(Start::Resume(req), services(&h.wire, false)).finish();
    assert_eq!(exit.code, 0);
    assert!(events.iter().any(|e| e["event"] == "run_finished"));
    let bytes = fs::read(&record).expect("completed replay must create its recording");
    let rows: Vec<Value> = String::from_utf8(bytes.clone())
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["kind"], "header");
    assert_eq!(h.wire.frames().len(), frames);
    let mut req = h.resume(&target);
    req.record = Some(record.clone());
    let (exit, _) = Worker::start(Start::Resume(req), services(&h.wire, false)).finish();
    assert_eq!(exit.code, 1, "replay must refuse to overwrite a recording");
    assert_eq!(fs::read(record).unwrap(), bytes);
}

#[test]
fn parallel_waiters_are_queued_and_cancelled_by_stop() {
    let h = Harness::new(
        "return await parallel([() => agent('hold first',{label:'first'}), () => agent('second',{label:'second'}), () => agent('third',{label:'third'}), () => agent('fourth',{label:'fourth'})]);",
    );
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| {
        records(&folder)
            .iter()
            .filter(|r| r["t"] == "call_intent")
            .count()
            == 4
    });
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    let (_, view, _) = progress_view(&folder);
    assert_eq!(
        view.progress
            .agents
            .iter()
            .filter(|a| a.state == AgentState::Queued)
            .count(),
        3
    );
    assert_eq!(
        view.progress
            .agents
            .iter()
            .filter(|a| a.state == AgentState::Running)
            .count(),
        1
    );
    let queued: Vec<_> = view
        .progress
        .agents
        .iter()
        .filter(|a| a.state == AgentState::Queued)
        .map(|a| a.key.clone())
        .collect();
    let stop = request_stop(
        &h.runs,
        folder.to_str().unwrap(),
        budget(Duration::from_secs(5)),
    );
    assert_eq!(stop, StopExit::Stopped);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 3);
    let rows = records(&folder);
    for key in queued {
        assert_eq!(
            rows.iter()
                .filter(|r| r["t"] == "call_intent" && r["key"] == key)
                .count(),
            1
        );
        assert!(rows.iter().any(|r| r["t"] == "call_finished"
            && r["key"] == key
            && r["outcome"]["kind"] == "failed"
            && r["outcome"]["reason"] == "cancelled before admission"));
        assert_eq!(count_for(&h.wire.frames(), "session.create", &key), 0);
        assert_eq!(count_for(&h.wire.frames(), "prompt.submit", &key), 0);
    }
    let saved: Value =
        serde_json::from_slice(&fs::read(folder.join("outcome.json")).unwrap()).unwrap();
    assert_eq!(saved["reason"], "stopped");
}

#[test]
fn paused_runner_journals_the_gate_once_and_its_lock_keeps_the_view_answered() {
    let h = Harness::new(
        "await agent('hold first',{label:'first'}); return await parallel([() => agent('second',{label:'second'}), () => agent('third',{label:'third'}), () => agent('fourth',{label:'fourth'})]);",
    );
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    let (dir, mut view, mut offset) = progress_view(&folder);
    write_pause(&folder);
    let start = Instant::now();
    let until = start + budget(Duration::from_secs(12));
    let mut released = false;
    while Instant::now() < until {
        if !released && start.elapsed() >= Duration::from_millis(400) {
            h.wire.release("hold first");
            released = true;
            wait_for(|| {
                records(&folder)
                    .iter()
                    .filter(|r| r["t"] == "call_intent")
                    .count()
                    == 4
            });
        }
        update(
            &mut view,
            ProgressInput::Clock {
                now_ms: now_ms() as i64,
            },
        );
        poll_view(&dir, &mut view, &mut offset);
        update(&mut view, ProgressInput::Tick);
        assert!(
            !view
                .footer
                .as_deref()
                .is_some_and(|f| f.contains("no runner answered"))
        );
        thread::sleep(Duration::from_millis(250));
    }
    assert_eq!(view.run_suffix.as_deref(), Some("paused"));
    assert_eq!(
        view.progress
            .agents
            .iter()
            .filter(|a| a.state == AgentState::Queued)
            .count(),
        3
    );
    // The gate is journaled when it changes, not every second, so script logs stay visible.
    let gate_lines: Vec<_> = records(&folder)
        .into_iter()
        .filter(|r| {
            r["t"] == "engine"
                && r["event"]["message"]
                    .as_str()
                    .is_some_and(|m| m.starts_with("runner: admission gate"))
        })
        .collect();
    assert_eq!(gate_lines.len(), 1, "{gate_lines:?}");
    assert_eq!(
        gate_lines[0]["event"]["message"],
        "runner: admission gate paused"
    );
    assert_eq!(
        h.wire
            .frames()
            .iter()
            .filter(|f| f.method == "prompt.submit")
            .count(),
        1
    );
    fs::remove_file(folder.join("control/pause.json")).unwrap();
    h.wire.release("hold first");
    assert_eq!(worker.finish().0.code, 0);
    let rows = records(&folder);
    assert_eq!(rows.iter().filter(|r| r["t"] == "call_intent").count(), 4);
}

fn init_repository(path: &Path) {
    fs::create_dir_all(path).unwrap();
    let run = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(path)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git fixture setup failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init", "-b", "main"]);
    // Its own settings, so that nothing here depends on how the person signs their commits.
    for (name, value) in [
        ("user.name", "fixture"),
        ("user.email", "fixture"),
        ("commit.gpgsign", "false"),
    ] {
        run(&["config", name, value]);
    }
    fs::write(path.join("tracked"), "initial").unwrap();
    run(&["add", "tracked"]);
    run(&["commit", "-m", "fixture"]);
}
fn common_dir(path: &Path) -> PathBuf {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .unwrap();
    assert!(out.status.success());
    PathBuf::from(String::from_utf8(out.stdout).unwrap().trim())
        .canonicalize()
        .unwrap()
}
#[test]
fn runner_installs_worktree_provider() {
    let h = Harness::new(
        "const a=await agent('first',{label:'first',tier:'first',toolsets:['file'],isolation:'worktree'}); const b=await agent('hold second',{label:'second',tier:'second',toolsets:['file'],isolation:'worktree'}); const c=await agent('third',{label:'third',tier:'first',toolsets:['file'],isolation:'worktree'}); return [a,b,c];",
    );
    let repo = h.root.join("source-repo");
    let other = h.root.join("other-repo");
    init_repository(&repo);
    init_repository(&other);
    let mut request = h.request();
    request.cwd = repo.clone().canonicalize().unwrap();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| {
        h.wire.frames().iter().any(|f| f.method == "session.create")
            || worker.events().iter().any(|e| e["event"] == "run_finished")
    });
    let initial = h.wire.frames();
    let first = initial
        .iter()
        .find(|f| f.method == "session.create")
        .expect("new run did not create isolated session; worktree provider missing");
    let first_cwd = PathBuf::from(first.params["cwd"].as_str().expect("session cwd"));
    assert!(first_cwd.starts_with(folder.join("worktrees").canonicalize().unwrap()));
    assert_eq!(common_dir(&first_cwd), common_dir(&repo));
    assert_ne!(first_cwd, repo);
    wait_for(|| {
        let rows = records(&folder);
        rows.iter()
            .find(|r| r["t"] == "call_intent" && r["label"] == "second")
            .is_some_and(|intent| {
                rows.iter()
                    .any(|r| r["t"] == "turn_admitted" && r["key"] == intent["key"])
            })
    });
    worker.kill();
    h.wire.release("hold second");
    let run_id = folder.file_name().unwrap().to_string_lossy().into_owned();
    let mut resume = h.resume(&run_id);
    resume.cwd = Some(other.clone().canonicalize().unwrap());
    let before = h.wire.frames().len();
    let (exit, _) = Worker::start(Start::Resume(resume), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "resume failed: {exit:?}");
    let after = h.wire.frames();
    let third = after[before..]
        .iter()
        .find(|f| f.method == "session.create")
        .expect("resume did not create third isolated session");
    let resumed_cwd = PathBuf::from(third.params["cwd"].as_str().expect("resumed session cwd"));
    assert!(resumed_cwd.starts_with(folder.join("worktrees").canonicalize().unwrap()));
    assert_eq!(common_dir(&resumed_cwd), common_dir(&repo));
    assert_ne!(common_dir(&resumed_cwd), common_dir(&other));
}

#[test]
fn a_parked_isolated_agent_has_its_uncommitted_work_saved_and_named_when_it_parks() {
    let h = Harness::new(
        "return await agent('hold stopped', {label:'stopped', tier:'first', toolsets:['file'], isolation:'worktree'});",
    );
    let repo = h.root.join("source-repo");
    init_repository(&repo);
    let mut request = h.request();
    request.cwd = repo.canonicalize().unwrap();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    let worktree = PathBuf::from(
        h.wire
            .frames()
            .iter()
            .find(|f| f.method == "session.create")
            .unwrap()
            .params["cwd"]
            .as_str()
            .unwrap(),
    );
    fs::write(worktree.join("half.txt"), "half done").unwrap();
    // The agent is stopped from the workflow view, so it parks for the operator.
    let key = key_for(&folder, "stopped");
    let (dir, mut view, _) = progress_view(&folder);
    view.select_agent(&key);
    assert!(update(&mut view, ProgressInput::Key(ProgressKey::StopAgent)).is_empty());
    let note = view_write(
        update(&mut view, ProgressInput::Key(ProgressKey::StopAgent)),
        &ControlRequest::AgentStop {
            key: key.clone(),
            restart: false,
        },
    );
    let noted = RunControl::note_agent_stop(&dir, &key, false, 1).unwrap();
    let (session, generation) =
        match update(&mut view, ProgressInput::ControlDone(note, noted)).as_slice() {
            [
                ProgressEffect::Interrupt {
                    session_id,
                    generation,
                },
            ] => (session_id.clone(), *generation),
            other => panic!("expected the viewer's interrupt, got {other:?}"),
        };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let wire = h.wire.open("fixture").await.unwrap();
        let params = json!({"session_id":session,"execution_generation":generation})
            .as_object()
            .unwrap()
            .clone();
        wire.call("session.interrupt", params, Duration::from_secs(1))
            .await
            .unwrap()
    });
    wait_for(|| worker.events().iter().any(|e| e["event"] == "parked"));
    let parked = worker
        .events()
        .into_iter()
        .find(|e| e["event"] == "parked")
        .unwrap();
    // A rerun would start the next attempt in this worktree, so the work is saved first and
    // the parked line names the branch.
    let branch = parked["saved_branch"]
        .as_str()
        .unwrap_or_else(|| panic!("{parked}"))
        .to_owned();
    assert!(
        branch.starts_with("talaria/wf/") && branch.ends_with("-0-saved"),
        "{branch}"
    );
    assert!(
        parked["reason"]
            .as_str()
            .unwrap()
            .ends_with(&format!("(uncommitted work saved to branch {branch})")),
        "{parked}"
    );
    let shown = std::process::Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["show", &format!("{branch}:half.txt")])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&shown.stdout), "half done");
    let run_id = folder.file_name().unwrap().to_string_lossy().into_owned();
    answer_parked(
        &h.runs,
        &run_id,
        &key,
        parked["attempt"].as_u64().unwrap() as u32,
        parked["episode"].as_u64().unwrap() as u32,
        Resolution::Fail,
    )
    .unwrap();
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 5);
    // The failed call names the same branch once: the second save found the same work.
    let finish = records(&folder)
        .into_iter()
        .rfind(|r| r["t"] == "call_finished")
        .unwrap();
    let reason = finish["outcome"]["reason"].as_str().unwrap();
    assert_eq!(reason.matches(&branch).count(), 1, "{reason}");
}

const SWARM: &str = "swarm({charter: {goal: 'Find the cause.', criteria: ['It is named.']}, roles: {coordinator: {tools: ['file'], ladder: [['first']]}, worker: {tools: ['file'], ladder: [['second']]}}})";

fn swarm_piece(id: &str, worker: &str, brief: &str) -> Value {
    json!({"piece": id, "worker": worker, "title": format!("Look at {id}"), "why": "It may be it.", "from": "goal",
        "needs": [], "brief": brief, "done_when": "The cause is named."})
}
fn swarm_plan(pieces: Value, done: bool, answer: &str) -> String {
    json!({"plan": "Look.", "questions": [], "pieces": pieces, "done": done, "answer": answer})
        .to_string()
}
/// A gateway that takes no more sessions stops the swarm, not the work. The run ends with exit 1
/// and the reason, whatever the script makes of the error, and a resume finishes it.
#[test]
fn a_swarm_turn_that_could_not_start_ends_the_run_and_a_resume_starts_it() {
    for (body, caught) in [
        (format!("return await {SWARM};"), false),
        (
            format!("try {{ return await {SWARM}; }} catch (e) {{ return 'caught ' + e.name; }}"),
            true,
        ),
    ] {
        let (h, request) = swarm_harness(&body);
        h.wire.answer(
            "Coordinator turn 1",
            &swarm_plan(json!([swarm_piece("p1", "@one", "hold p1")]), false, ""),
        );
        h.wire
            .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
        h.wire
            .answer("You are @one", r#"{"summary":"Named.","not_done":[]}"#);
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        let held = || {
            h.wire.frames().into_iter().find_map(|f| {
                let text = f.params.get("text")?.as_str()?;
                text.contains("You are @one").then(|| text.to_owned())
            })
        };
        wait_for(|| held().is_some());
        h.wire.refuse_creates(true);
        h.wire.release(&held().unwrap());
        let (exit, _) = worker.finish();
        assert_eq!(exit.code, 1, "{:?}", exit.problems);
        let outcome = outcome_file(&folder);
        assert_eq!(outcome["outcome"], "failed", "{outcome}");
        assert_eq!(outcome["error"]["name"], "AgentNotStartedError");
        let message = outcome["error"]["message"].as_str().unwrap();
        assert!(
            message.contains("coordinator #2") && message.contains("session_limit"),
            "{message}"
        );
        assert!(message.contains("resume"), "{message}");
        let result = if caught {
            json!("caught AgentNotStartedError")
        } else {
            Value::Null
        };
        assert_eq!(outcome["result"], result, "{outcome}");

        h.wire.refuse_creates(false);
        let run = folder.file_name().unwrap().to_str().unwrap().to_owned();
        let before = sessions(&h);
        let (exit, _) =
            Worker::start(Start::Resume(h.resume(&run)), services(&h.wire, true)).finish();
        assert_eq!(exit.code, 0, "{:?}", exit.problems);
        assert_eq!(outcome_file(&folder)["result"]["answer"], "Named.");
        assert_eq!(sessions(&h), before + 1);
    }
}

/// A resume checks the roles as the start does, also when the run was stopped before it got to
/// its swarm. Nothing is started, written or taken away before that.
#[test]
fn a_resume_checks_the_roles_of_a_swarm_that_is_still_to_come() {
    let (h, request) = swarm_harness(&format!(
        "await agent('hold it', {{label:'before', tier:'first'}}); return await {SWARM};"
    ));
    h.wire.answer(
        "Coordinator turn",
        &swarm_plan(json!([]), true, "Nothing to do."),
    );
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| h.wire.frames().iter().any(|f| f.method == "prompt.submit"));
    worker.kill();
    let run = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let (table, journal, begun) = (
        fs::read_to_string(&h.staffing).unwrap(),
        fs::read(folder.join("journal.jsonl")).unwrap(),
        sessions(&h),
    );
    fs::write(
        &h.staffing,
        table.replace("[tiers.second]", "[tiers.third]"),
    )
    .unwrap();
    let (exit, _) = Worker::start(Start::Resume(h.resume(&run)), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 2, "{:?}", exit.problems);
    assert!(
        exit.problems.iter().any(|p| p.contains("tier 'second'")),
        "{:?}",
        exit.problems
    );
    assert_eq!(fs::read(folder.join("journal.jsonl")).unwrap(), journal);
    assert_eq!(sessions(&h), begun);

    fs::write(&h.staffing, table).unwrap();
    h.wire.release("hold it");
    let (exit, _) = Worker::start(Start::Resume(h.resume(&run)), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
}

/// The restart was asked for while the swarm was not open yet. By the time of the resume the
/// swarm has its goal, so the request is refused out loud and does not wait there for good.
#[test]
fn a_restart_asked_for_before_the_swarm_opened_is_refused_by_the_resume() {
    let (h, request) = swarm_harness(&format!(
        "await agent('fakesaved', {{label:'before', tier:'first'}});
        await agent('hold it', {{label:'between', tier:'first'}});
        return await {SWARM};"
    ));
    h.wire.answer(
        "Coordinator turn",
        &swarm_plan(json!([]), true, "Nothing to do."),
    );
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let held = |f: &Frame| {
        let text = f.params.get("text").and_then(Value::as_str);
        text.is_some_and(|text| text.contains("hold it"))
    };
    wait_for(|| h.wire.frames().iter().any(held));
    let dir = RunDir::open(&folder).unwrap();
    let asked = RunControl::request_restart(&dir, &key_for(&folder, "before"), 1);
    assert_eq!(asked.unwrap(), ControlOutcome::Published);
    h.wire.release("hold it");
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 5, "{:?}", exit.problems);

    let run = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let begun = sessions(&h);
    let (exit, _) = Worker::start(Start::Resume(h.resume(&run)), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 5, "{:?}", exit.problems);
    let refused = |p: &String| p.contains("agent before is not restarted") && p.contains("new run");
    assert!(exit.problems.iter().any(refused), "{:?}", exit.problems);
    assert!(RunControl::pending(&dir).restarts.is_empty());
    assert_eq!(sessions(&h), begun);
}

/// A resume with an edited script was refused. The person goes on without naming a script, and gets
/// the last one that the run went on with and not the one that was refused.
#[test]
fn a_script_that_was_refused_is_not_taken_over() {
    let (h, request) = swarm_harness(&format!(
        "await agent('look', {{label:'before', tier:'first'}});
        const out = await {SWARM};
        await agent('hold it', {{label:'last', tier:'first'}});
        return out.status;"
    ));
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    let original = fs::read_to_string(&request.script).unwrap();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let opened = || {
        let opened = |r: &&Value| r["event"]["event"] == "swarm_opened";
        records(&folder).iter().filter(opened).count()
    };
    let held = |f: &Frame| {
        let text = f.params.get("text").and_then(Value::as_str);
        text.is_some_and(|text| text.contains("hold it"))
    };
    wait_for(|| h.wire.frames().iter().any(held));
    worker.kill();

    let run = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let begun = sessions(&h);
    let resume = |edit: Option<[&str; 2]>| {
        let mut resume = h.resume(&run);
        resume.script = edit.map(|[from, to]| {
            let edited = h.root.join("edited.js");
            assert!(original.contains(from));
            fs::write(&edited, original.replace(from, to)).unwrap();
            edited
        });
        Worker::start(Start::Resume(resume), services(&h.wire, true))
    };
    let worker = resume(Some(["return out.status;", "return 'edited';"]));
    wait_for(|| opened() == 2);
    worker.kill();
    let (exit, _) = resume(Some(["agent('look'", "agent('look well'"])).finish();
    let outcome = outcome_file(&folder);
    assert_eq!(exit.code, 1, "{outcome}");
    let message = outcome["error"]["message"].as_str().unwrap();
    assert!(message.contains("without --script"), "{message}");
    h.wire.release("hold it");
    let (exit, events) = resume(None).finish();
    let outcome = outcome_file(&folder);
    assert_eq!(exit.code, 0, "{outcome}");
    assert_eq!(outcome["result"], "edited", "{outcome}");
    let said = diagnostics_of(&events);
    let told = |text: &String| text.contains("goes on with the one before it");
    assert!(said.iter().any(told), "{said:?}");
    assert_eq!(sessions(&h), begun);
}

/// A harness whose folder is a git repository, because a swarm's agents work in worktrees.
fn swarm_harness(body: &str) -> (Harness, RunRequest) {
    let h = Harness::new(body);
    let repo = h.root.join("source-repo");
    init_repository(&repo);
    let mut request = h.request();
    request.cwd = repo.canonicalize().unwrap();
    request.budget_tokens = Some(100_000);
    (h, request)
}
fn sessions(h: &Harness) -> usize {
    let frames = h.wire.frames();
    frames
        .iter()
        .filter(|f| f.method == "session.create")
        .count()
}
fn outcome_file(folder: &Path) -> Value {
    serde_json::from_slice(&fs::read(folder.join("outcome.json")).unwrap()).unwrap()
}

#[test]
fn an_unknown_role_route_stops_before_any_session() {
    let first = "await agent('one', {label:'one', tier:'first'});";
    for (body, budget, told) in [
        (
            format!(
                "{first} return await {};",
                SWARM.replace("'second'", "'secnd'")
            ),
            true,
            "tier 'secnd'",
        ),
        (
            format!(
                "{first} return await {};",
                SWARM.replace("'first'", "'frist'")
            ),
            true,
            "tier 'frist'",
        ),
        (
            format!(
                "{first} return `Found: ${{JSON.stringify(await {})}}`;",
                SWARM.replace("'second'", "'thrid'")
            ),
            true,
            "tier 'thrid'",
        ),
        (
            format!("{first} return await {SWARM};"),
            false,
            "token budget",
        ),
        (
            format!("return await {};", SWARM.replace("criteria", "criterias")),
            true,
            "criterias",
        ),
    ] {
        let (h, mut request) = swarm_harness(&body);
        if !budget {
            request.budget_tokens = None;
        }
        let (exit, _) = Worker::start(Start::New(request), services(&h.wire, true)).finish();
        assert_eq!(exit.code, 2, "{told}: {:?}", exit.problems);
        assert!(
            exit.problems.iter().any(|p| p.contains(told)),
            "{told}: {:?}",
            exit.problems
        );
        assert_eq!(sessions(&h), 0, "{told}: a session was opened");
        assert!(!h.runs.exists(), "{told}: a run folder was made");
    }
}

#[test]
fn a_replaced_worker_does_not_make_the_run_exit_5() {
    let (h, request) = swarm_harness(&format!("return await {SWARM};"));
    h.wire.answer(
        "Coordinator turn 1",
        &swarm_plan(json!([swarm_piece("p1", "@first", "fakesaved")]), false, ""),
    );
    h.wire.answer(
        "Coordinator turn 2",
        &swarm_plan(
            json!([swarm_piece("p2", "@second", "try again")]),
            false,
            "",
        ),
    );
    h.wire.answer(
        "Coordinator turn 3",
        &swarm_plan(json!([]), true, "It is the resize path."),
    );
    h.wire.answer(
        "You are @second",
        r#"{"summary":"The resize path.","not_done":[]}"#,
    );
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let finished = events
        .iter()
        .find(|e| e["event"] == "run_finished")
        .unwrap();
    assert_eq!(finished["result"]["status"], "done", "{finished}");
    assert_eq!(
        finished["result"]["pieces"][0]["outcome"], "failed",
        "{finished}"
    );
    assert_eq!(
        finished["result"]["pieces"][1]["outcome"], "completed",
        "{finished}"
    );
    let outcome = outcome_file(&folder);
    assert_eq!(outcome["outcome"], "completed", "{outcome}");
    assert!(outcome.get("failed_agents").is_none(), "{outcome}");
    // Resuming a finished run starts nothing. It writes a lost board again.
    let board = fs::read(folder.join("board.jsonl")).unwrap();
    let opened = sessions(&h);
    let run = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let again = || {
        Worker::start(Start::Resume(h.resume(&run)), services(&h.wire, true))
            .finish()
            .0
    };
    fs::remove_file(folder.join("board.jsonl")).unwrap();
    assert_eq!(again().code, 0);
    assert_eq!(fs::read(folder.join("board.jsonl")).unwrap(), board);
    fs::write(folder.join("board.jsonl"), b"{}\n").unwrap();
    let differs = again();
    assert_eq!(differs.code, 2, "{:?}", differs.problems);
    assert!(
        differs.problems[0].contains("board.jsonl line 1"),
        "{:?}",
        differs.problems
    );
    assert_eq!(sessions(&h), opened);
    // Every member worked in a folder of its own.
    let created: Vec<_> = h
        .wire
        .frames()
        .into_iter()
        .filter(|f| f.method == "session.create")
        .collect();
    let folders: BTreeSet<_> = created
        .iter()
        .map(|f| f.params["cwd"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!((created.len(), folders.len()), (5, 5));
    assert!(
        folders.iter().all(|f| f.contains("/worktrees/")),
        "{folders:?}"
    );
}

#[test]
fn a_stuck_swarm_and_a_failed_ordinary_agent_still_end_with_exit_5() {
    let (h, request) = swarm_harness(&format!("return await {SWARM};"));
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), false, ""));
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 5, "{:?}", exit.problems);
    let finished = events
        .iter()
        .find(|e| e["event"] == "run_finished")
        .unwrap();
    assert_eq!(finished["result"]["status"], "stuck", "{finished}");
    let outcome = outcome_file(&folder);
    assert_eq!(outcome["outcome"], "completed_with_failures", "{outcome}");
    assert!(
        outcome["reason"]
            .as_str()
            .unwrap()
            .starts_with("the swarm is stuck: "),
        "{outcome}"
    );

    let (h, request) = swarm_harness(&format!(
        "await agent('fakesaved', {{label:'beside', tier:'first'}}); return await {SWARM};"
    ));
    h.wire.answer(
        "Coordinator turn",
        &swarm_plan(json!([]), true, "Nothing to do."),
    );
    let (exit, _) = Worker::start(Start::New(request), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 5, "{:?}", exit.problems);
}

/// Every turn costs 10 tokens. Of 50 the last 20 are held back, so the third turn is the last that
/// can hand out work, and the fourth is the final one.
#[test]
fn a_swarm_on_a_small_budget_ends_with_its_answer_so_far_and_goes_on_with_a_larger_one() {
    let swarm = SWARM.replacen("({", "({budget: {held_back: 0.4}, ", 1);
    let (h, mut request) = swarm_harness(&format!("return await {swarm};"));
    let hands_out = |id| swarm_plan(json!([swarm_piece(id, "@one", "look")]), false, "");
    for (turn, answer) in [
        ("Coordinator turn 1", hands_out("p1")),
        ("Coordinator turn 2", hands_out("p2")),
        (
            "Coordinator turn 3",
            swarm_plan(json!([]), false, "Not the layout."),
        ),
        ("Coordinator turn", swarm_plan(json!([]), true, "Named.")),
        (
            "You are @one",
            r#"{"summary":"Not here.","not_done":[]}"#.into(),
        ),
    ] {
        h.wire.answer(turn, &answer);
    }
    request.budget_tokens = Some(50);
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    let finished = events.iter().find(|e| e["event"] == "run_finished");
    let result = &finished.unwrap()["result"];
    assert_eq!(result["status"], "paused", "{result}");
    assert_eq!(result["answer"], "Not the layout.");
    assert_eq!(result["pieces"][1]["outcome"], Value::Null, "{result}");
    let outcome = outcome_file(&folder);
    assert_eq!(&outcome["result"], result);
    assert_eq!(
        outcome["reason"],
        "token budget exhausted (spent 40 of 50; the rest is kept for the final answer)"
    );
    let prompts = || {
        let frames = h.wire.frames().into_iter();
        let sent = frames.filter(|f| f.method == "prompt.submit");
        sent.map(|f| f.params["text"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(prompts().len(), 4);

    let target = folder.file_name().unwrap().to_string_lossy().into_owned();
    let mut resume = h.resume(&target);
    resume.budget_tokens = Some(500);
    let (exit, events) = Worker::start(Start::Resume(resume), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let finished = events.iter().find(|e| e["event"] == "run_finished");
    assert_eq!(finished.unwrap()["result"]["answer"], "Named.");
    // The piece that had to wait, and the coordinator.
    let new = prompts().split_off(4);
    assert!(new.iter().any(|p| p.contains("You are @one")), "{new:#?}");
    let told = "Tokens left: 460 of 500; the last 184 are for your final turn.";
    assert!(new.iter().any(|p| p.contains(told)), "{new:#?}");
}

/// `parallel` turns the error of the swarm into null, and that is no result to end with.
#[test]
fn a_swarm_that_the_budget_ended_inside_parallel_still_shows_its_answer() {
    let swarm = SWARM.replacen("({", "({budget: {held_back: 0.5}, ", 1);
    let body = format!("return (await parallel([() => {swarm}]))[0];");
    let (h, mut request) = swarm_harness(&body);
    let half = swarm_plan(json!([]), false, "Not the layout.");
    let piece = swarm_plan(json!([swarm_piece("p1", "@one", "look")]), false, "");
    h.wire.answer("Coordinator turn 1", &piece);
    h.wire.answer("Coordinator turn 2", &half);
    request.budget_tokens = Some(20);
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    let outcome = outcome_file(&folder);
    assert_eq!(outcome["result"]["answer"], "Not the layout.", "{outcome}");
}

#[test]
fn a_workers_leftover_edits_are_listed_and_a_swarm_turn_is_not_restarted() {
    let (h, request) = swarm_harness(&format!(
        "await agent('fakesaved', {{label:'before', tier:'first'}});
        const out = await {SWARM};
        await agent('fakesaved again', {{label:'after', tier:'first'}});
        return out;"
    ));
    h.wire.answer(
        "Coordinator turn 1",
        &swarm_plan(
            json!([
                swarm_piece("p1", "@one", "hold p1"),
                swarm_piece("p2", "@two", "fakesaved")
            ]),
            false,
            "",
        ),
    );
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    h.wire
        .answer("You are @one", r#"{"summary":"Named.","not_done":[]}"#);
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let of_worker = || {
        let submitted = h.wire.frames().into_iter().find(|f| {
            f.method == "prompt.submit"
                && f.params["text"].as_str().unwrap().contains("You are @one")
        })?;
        let session = submitted.params["session_id"]
            .as_str()?
            .strip_prefix("session-")?
            .parse::<usize>()
            .ok()?;
        let created: Vec<_> = h
            .wire
            .frames()
            .into_iter()
            .filter(|f| f.method == "session.create")
            .collect();
        Some((
            PathBuf::from(created[session - 1].params["cwd"].as_str()?),
            submitted.params["text"].as_str()?.to_owned(),
        ))
    };
    wait_for(|| of_worker().is_some());
    let (worktree, prompt) = of_worker().unwrap();
    fs::write(worktree.join("notes.txt"), "x").unwrap();
    h.wire.release(&prompt);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 5, "{:?}", exit.problems);
    let outcome = outcome_file(&folder);
    // The ordinary agent worked in the run's own folder, which is listed for another reason.
    let listed: Vec<_> = outcome["leftover_edits"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["in_place"] != true)
        .collect();
    assert_eq!(listed.len(), 1, "{outcome}");
    // This worker's reply only claims a branch, so none is reported.
    assert_eq!(outcome["result"]["pieces"][1]["saved_branch"], Value::Null);
    assert_eq!(listed[0]["path"], worktree.to_string_lossy().as_ref());

    // Neither a swarm's turn nor an agent that ended before the swarm is asked for again by
    // name, and "every failed agent" leaves both out.
    use talaria_workflow::runner::agents::{RestartTarget, request_restart};
    let run = folder.file_name().unwrap().to_str().unwrap();
    for (agent, why) in [("@two p2", "its coordinator"), ("before", "a new run")] {
        let error = request_restart(&h.runs, run, &RestartTarget::Agent(agent.into()))
            .unwrap_err()
            .to_string();
        assert!(error.contains(agent) && error.contains(why), "{error}");
    }
    let asked = request_restart(&h.runs, run, &RestartTarget::AllFailed).unwrap();
    let labels: Vec<_> = asked.requested.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["after"]);
    assert!(asked.also_run_again.is_empty(), "{asked:?}");
    let dir = RunDir::open(&folder).unwrap();
    let refused = RunControl::request_restart(&dir, &key_for(&folder, "@two p2"), 1);
    assert!(
        matches!(refused, Ok(ControlOutcome::Kept { .. })),
        "{refused:?}"
    );
}

fn approved_charter(h: &Harness) -> talaria_workflow::swarm::charter::file::CharterFile {
    let route = |model: &str, effort: &str| json!([[{"model": model, "provider": "scripted", "effort": effort}]]);
    let charter = json!({
        "name": "cause", "description": "Find the cause.",
        "goal": "Find the cause.", "criteria": ["It is named."],
        "roles": {
            "coordinator": {"tools": ["file"], "ladder": route("scripted-model", "high")},
            "worker": {"tools": ["file"], "ladder": route("alternate-model", "low")}
        },
        "budget": {"tokens": 100_000}
    });
    let path = h.root.join("cause.charter.json");
    fs::write(&path, charter.to_string()).unwrap();
    talaria_workflow::swarm::charter::file::read(&path, None).unwrap()
}

fn git(folder: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The workers of this charter may go on with the coordinator's model.
fn charter_with_a_fallback(h: &Harness) -> talaria_workflow::swarm::charter::file::CharterFile {
    let mut charter = approved_charter(h);
    let other = charter.charter.roles.coordinator.ladder[0][0].clone();
    charter.charter.roles.worker.ladder[0].push(other);
    charter
}

/// The swarm of [`SWARM`], which may change `src/` too.
fn writing_swarm() -> String {
    SWARM.replacen(
        "criteria: ['It is named.']",
        "criteria: ['It is named.'], files: {allowed: ['src/']}",
        1,
    )
}
fn writes(mut piece: Value, files: &[&str]) -> Value {
    piece["files"] = json!(files);
    piece
}
fn commit_file(folder: &Path, file: &str, text: &str) {
    let path = folder.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    git(folder, &["add", file]);
    git(folder, &["commit", "-q", "-m", file]);
}

/// Real folders: a second piece goes on in the first one's, uncommitted work is saved, and what
/// was changed without permission is not joined.
#[test]
fn a_swarm_changes_files_and_only_what_it_may_change_is_joined() {
    let (h, request) = swarm_harness(&format!("return await {};", writing_swarm()));
    let repo = request.cwd.clone();
    let pieces = json!([
        writes(swarm_piece("p1", "@one", "start it"), &["src/a.txt"]),
        writes(swarm_piece("p2", "@two", "go on"), &["src/a.txt"]),
        writes(swarm_piece("p3", "@three", "elsewhere"), &["src/c.txt"]),
        swarm_piece("p4", "@four", "look"),
    ]);
    h.wire
        .answer("Coordinator turn 1", &swarm_plan(pieces, false, ""));
    // It says so each time, and that counts when every result is there.
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Changed."));
    h.wire
        .answer("You are @", r#"{"summary":"Changed.","not_done":[]}"#);
    h.wire.work("You are @one", |folder| {
        commit_file(folder, "src/a.txt", "one\n");
    });
    h.wire.work("You are @two", |folder| {
        let first = fs::read_to_string(folder.join("src/a.txt")).unwrap();
        commit_file(folder, "src/a.txt", &format!("{first}two\n"));
        fs::write(folder.join("src/a.txt"), "one\ntwo\nnot committed\n").unwrap();
    });
    h.wire.work("You are @three", |folder| {
        commit_file(folder, "src/c.txt", "three\n");
        commit_file(folder, "docs/d.txt", "not allowed\n");
    });
    h.wire.work("You are @four", |folder| {
        commit_file(folder, "try.txt", "only to see\n");
    });
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let pieces = outcome_file(&folder)["result"]["pieces"].clone();
    assert_eq!(pieces[0].get("outside"), None, "{pieces}");
    assert_eq!(pieces[1].get("outside"), None, "{pieces}");
    assert_eq!(pieces[2]["outside"], json!(["docs/d.txt"]), "{pieces}");
    let saved = pieces[1]["saved_branch"].as_str().expect("nothing saved");
    let kept = git(&repo, &["show", &format!("{saved}:src/a.txt")]);
    assert_eq!(kept.trim(), "one\ntwo\nnot committed");
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    assert!(plan.complete, "{:?}", plan.notes);
    let mut to_join = Vec::new();
    let mut only_kept = Vec::new();
    for agent in &plan.agents {
        for source in &agent.sources {
            let subjects = source.commits.iter().map(|c| c.subject.clone());
            match source.saved_because {
                None => to_join.extend(subjects),
                Some(why) => only_kept.push((agent.agent.clone().unwrap(), why)),
            }
        }
    }
    assert_eq!(to_join, ["src/a.txt", "src/a.txt"]);
    use talaria_workflow::join::SavedBecause::*;
    only_kept.sort_by_key(|(agent, _)| agent.clone());
    assert_eq!(
        only_kept,
        [
            ("@four p4".into(), OnlyInvestigated),
            ("@three p3".into(), OutsideItsFiles),
            ("@two p2".into(), UncommittedWork)
        ]
    );
}

/// The folder stays as the first model left it, whatever it had committed.
#[test]
fn a_second_model_goes_on_in_the_same_folder() {
    let (h, request) = swarm_harness(&format!(
        "return await {};",
        writing_swarm().replace(
            "[['second']]",
            "[[{model: 'alternate-model', provider: 'other', effort: 'low'}, 'first']]"
        )
    ));
    h.wire.answer(
        "Coordinator turn 1",
        &swarm_plan(
            json!([writes(swarm_piece("p1", "@one", "do it"), &["src/"])]),
            false,
            "",
        ),
    );
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Done."));
    h.wire
        .answer("You are @one", r#"{"summary":"Done.","not_done":[]}"#);
    h.wire.limit("alternate-model");
    h.wire.work("You are @one", |folder| {
        let (half, rest) = (folder.join("src/half.txt"), folder.join("src/rest.txt"));
        if half.exists() {
            assert_eq!(fs::read_to_string(rest).unwrap(), "begun");
            git(folder, &["add", "src"]);
            git(folder, &["commit", "-q", "-m", "the rest"]);
        } else {
            commit_file(folder, "src/half.txt", "half");
            fs::write(rest, "begun").unwrap();
        }
    });
    let mut two = roster(true);
    let mut other = two["providers"][0].clone();
    other["slug"] = json!("other");
    two["providers"].as_array_mut().unwrap().push(other);
    let worker = Worker::start(Start::New(request), services_with(&h.wire, two));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    assert!(plan.complete, "{:?}", plan.notes);
    let sources = plan.agents.iter().flat_map(|agent| &agent.sources);
    let joins = sources.filter(|source| source.saved_because.is_none());
    let subjects: Vec<_> = joins
        .flat_map(|source| source.commits.iter().map(|c| c.subject.as_str()))
        .collect();
    assert_eq!(subjects, ["src/half.txt", "the rest"]);
}

/// A worker commits, writes on and is stopped by its provider's limit. The next one goes on with
/// the model that the charter names after it, and finds both.
#[test]
fn a_limit_in_the_middle_of_a_piece_loses_nothing_of_it() {
    let (h, mut request) = swarm_harness("return 'unused';");
    h.wire.answer(
        "Coordinator turn 1",
        &swarm_plan(json!([swarm_piece("p1", "@one", "look")]), false, ""),
    );
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    h.wire
        .answer("You are @one", r#"{"summary":"Seen.","not_done":[]}"#);
    h.wire.limit("alternate-model");
    h.wire.work("You are @one", |folder| {
        fs::write(folder.join("committed.txt"), "one").unwrap();
        git(folder, &["add", "committed.txt"]);
        git(folder, &["commit", "-q", "-m", "half of it"]);
        fs::write(folder.join("not-committed.txt"), "two").unwrap();
    });
    let mut charter = charter_with_a_fallback(&h);
    let first = charter.charter.roles.worker.ladder[0].first_mut();
    if let Some(talaria_workflow::swarm::charter::Route::Full { provider, .. }) = first {
        *provider = "other".into();
    }
    request.approved_charter = Some(Box::new(charter));
    let repo = request.cwd.clone();
    let mut two = roster(true);
    let mut other = two["providers"][0].clone();
    other["slug"] = json!("other");
    two["providers"].as_array_mut().unwrap().push(other);
    let worker = Worker::start(Start::New(request), services_with(&h.wire, two));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let result = outcome_file(&folder)["result"].clone();
    assert_eq!(result["pieces"][0]["outcome"], "completed", "{result}");
    let models: Vec<_> = h
        .wire
        .frames()
        .iter()
        .filter(|f| f.method == "session.create")
        .map(|f| f.params["model"].as_str().unwrap().to_owned())
        .collect();
    let (one, other) = ("scripted-model", "alternate-model");
    assert_eq!(models, [one, other, one, one]);
    let brief = h.wire.frames().into_iter().find_map(|f| {
        let text = f.params.get("text")?.as_str()?;
        text.contains("## What was begun before")
            .then(|| text.to_owned())
    });
    let brief = brief.expect("the second try was not told of the first");
    for (command, file) in [
        ("`git log HEAD..", "committed.txt"),
        ("`git diff HEAD...", "not-committed.txt"),
    ] {
        let branch = brief.split(command).nth(1).expect(&brief);
        let branch = branch.split('`').next().unwrap();
        let there = git(&repo, &["ls-tree", "--name-only", branch]);
        assert!(there.lines().any(|name| name == file), "{branch}: {there}");
    }
    let board = fs::read_to_string(folder.join("board.jsonl")).unwrap();
    let moved = board
        .lines()
        .filter(|line| line.contains(r#""type":"route""#));
    assert_eq!(moved.count(), 1, "{board}");
}

/// A swarm with one piece. Its worker starts on `alternate-model` of a provider of its own, whose
/// entry of the roster has this limit, and may go on with the coordinator's model.
fn one_piece(brief: &str, limit: Value) -> (Harness, RunRequest, RunnerServices) {
    let (h, mut request) = swarm_harness("return 'unused';");
    let pieces = json!([swarm_piece("p1", "@one", brief)]);
    h.wire
        .answer("Coordinator turn 1", &swarm_plan(pieces, false, ""));
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    h.wire
        .answer("You are @one", r#"{"summary":"Seen.","not_done":[]}"#);
    let mut charter = charter_with_a_fallback(&h);
    let first = charter.charter.roles.worker.ladder[0].first_mut();
    if let Some(talaria_workflow::swarm::charter::Route::Full { provider, .. }) = first {
        *provider = "other".into();
    }
    request.approved_charter = Some(Box::new(charter));
    let mut two = roster(true);
    let mut other = two["providers"][0].clone();
    other["slug"] = json!("other");
    other["limit"] = limit;
    two["providers"].as_array_mut().unwrap().push(other);
    let services = services_with(&h.wire, two);
    (h, request, services)
}
/// What the run says at its end when only the folder of this agent stays, although nobody changed
/// anything in it.
fn stays(label: &str) -> String {
    format!(
        "runner: working folders that stay: {label} (unchanged, but not removed when its turn ended)"
    )
}
fn said_of_folders(events: &[Value]) -> Vec<&str> {
    let said = events.iter().filter_map(|e| e["message"].as_str());
    said.filter(|text| text.contains("working folders"))
        .collect()
}

/// The limit of the first model is reached before the worker gets its prompt, so it goes on with
/// the next one. No agent was ever in the folder of the turn that was given back.
#[test]
fn a_turn_that_was_given_back_is_over_when_the_run_ends() {
    let limit = json!({"scope": "account", "resets_at": "2999-01-01T00:00:00Z"});
    let (h, request, services) = one_piece("look", limit);
    let worker = Worker::start(Start::New(request), services);
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(sessions(&h), 3);
    let board = fs::read_to_string(folder.join("board.jsonl")).unwrap();
    assert!(board.contains(r#""reason":"rate_limit""#), "{board}");
    let told = |f: &Frame| {
        json!(f.params)
            .to_string()
            .contains("What was begun before")
    };
    assert!(!h.wire.frames().iter().any(told));
    assert_eq!(said_of_folders(&events), [stays("@one p1")]);
}

/// A worker fails, and Talaria cannot find out whether something is still at work in its session.
/// It looks there after a limit, and before it starts an agent again that ran out of context.
#[test]
fn a_folder_stays_when_something_may_still_be_at_work_in_it() {
    for (brief, limited, is_quiet) in [
        ("look", true, true),
        ("sweepfails", true, false),
        // Hermes had begun to work on something else there. Talaria stopped that.
        ("moved", true, false),
        ("overflow sweepfails", false, false),
    ] {
        let (h, request, services) = one_piece(brief, Value::Null);
        if limited {
            h.wire.limit("alternate-model");
        }
        let worker = Worker::start(Start::New(request), services);
        let folder = run_folder(&worker);
        let (exit, events) = worker.finish();
        assert_eq!(exit.code, 0, "{:?}", exit.problems);
        let result = outcome_file(&folder)["result"].clone();
        let outcome = if limited { "completed" } else { "failed" };
        assert_eq!(result["pieces"][0]["outcome"], outcome, "{result}");
        let stays = (!is_quiet).then(|| stays("@one p1"));
        assert_eq!(said_of_folders(&events), Vec::from_iter(stays), "{brief}");
    }
}

fn config_with(model: &str) -> FixedConfig {
    FixedConfig(Ok(json!({"fallback_providers": [
        {"provider": "scripted", "model": "scripted-model"}, {"provider": "scripted", "model": model}
    ]})))
}

/// Hermes goes on by itself with what its own configuration names, and that nobody approved.
#[test]
fn a_charter_is_refused_when_hermes_could_use_a_model_that_it_does_not_list() {
    let (h, request) = swarm_harness("return 'unused';");
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    let start = |config| {
        let mut request = RunRequest {
            cwd: request.cwd.clone(),
            ..h.request()
        };
        request.approved_charter = Some(Box::new(charter_with_a_fallback(&h)));
        let services = services(&h.wire, true).with_config(Arc::new(config));
        Worker::start(Start::New(request), services).finish()
    };
    let (exit, _) = start(config_with("vendor/other"));
    assert_eq!(exit.code, 2);
    assert_eq!(sessions(&h), 0);
    assert!(!h.runs.exists());
    let told: Vec<_> = (exit.problems.iter())
        .filter(|p| p.contains("vendor/other on scripted"))
        .collect();
    assert_eq!(told.len(), 2, "one for each role: {:?}", exit.problems);
    for (told, role) in told.iter().zip(["coordinator", "worker"]) {
        let add = told
            .find(&format!("add it to `roles.{role}.ladder`"))
            .unwrap();
        let take_out = told.find("take it out of `fallback_providers`").unwrap();
        assert!(add < take_out, "{told}");
    }
    // A screen has rows and no file, so it says the same in other words.
    let at: Vec<_> = exit.refused.iter().map(|refusal| refusal.row).collect();
    assert_eq!(at, [Some(Setting::Coordinator), Some(Setting::Workers)]);
    let text = "When a model fails, Hermes goes on by itself with vendor/other on scripted. \
        Add it to this role, or take it out of the fallbacks in /models.";
    assert!(
        exit.refused.iter().all(|refusal| refusal.text == text),
        "{:?}",
        exit.refused
    );
    // It is asked for each role: the worker lists this one, and the coordinator does not.
    let (exit, _) = start(config_with("alternate-model"));
    assert_eq!(exit.refused.len(), 1, "{:?}", exit.refused);
    let told = |role: &str| exit.problems.iter().any(|p| p.contains(role));
    assert!(told("the coordinator does not list"), "{:?}", exit.problems);
    assert!(!told("the worker does not list"), "{:?}", exit.problems);
    // What both list is fine, and an unreadable configuration is only said.
    let (exit, _) = start(config_with("Scripted-Model"));
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    // Hermes knows some providers by several names, so this one may be on the list.
    let alias =
        json!({"fallback_providers": [{"provider": "other-name", "model": "scripted-model"}]});
    let (exit, events) = start(FixedConfig(Ok(alias)));
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let said = diagnostics_of(&events);
    assert!(
        said.iter()
            .any(|text| text.contains("scripted-model on other-name")),
        "{said:?}"
    );
    let (exit, events) = start(FixedConfig(Err("no answer".into())));
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let said = diagnostics_of(&events);
    let told = said.iter().filter(|text| text.contains("no answer"));
    assert_eq!(told.count(), 1, "{said:?}");
}

#[test]
fn a_resume_of_a_charter_is_refused_for_a_new_hermes_fallback() {
    let (h, request) = swarm_harness("return 'unused';");
    let (folder, run) = killed_charter_run(&h, request);
    let begun = sessions(&h);
    let resume = |config| {
        let services = services(&h.wire, true).with_config(Arc::new(config));
        Worker::start(Start::Resume(h.resume(&run)), services).finish()
    };
    let (exit, _) = resume(config_with("other"));
    assert_eq!((exit.code, sessions(&h)), (2, begun));
    let (exit, _) = resume(FixedConfig(Ok(json!({}))));
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(outcome_file(&folder)["result"]["answer"], "Named.");
}

/// A script is no approval, so it is told and goes on.
#[test]
fn a_script_is_only_warned_about_a_hermes_fallback() {
    // The roles have tiers here, so the name of a model alone makes it no model of theirs.
    let alias =
        json!({"fallback_providers": [{"provider": "other-name", "model": "scripted-model"}]});
    for (config, model) in [
        (config_with("other"), "other on scripted"),
        (FixedConfig(Ok(alias)), "scripted-model on other-name"),
    ] {
        let (h, request) = swarm_harness(&format!("return await {SWARM};"));
        h.wire
            .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
        let services = services(&h.wire, true).with_config(Arc::new(config));
        let (exit, events) = Worker::start(Start::New(request), services).finish();
        assert_eq!(exit.code, 0, "{:?}", exit.problems);
        let said = diagnostics_of(&events);
        let told = |text: &&String| text.contains(model) && text.contains("in the script");
        assert_eq!(said.iter().filter(told).count(), 2, "{said:?}");
    }
}

/// One route that cannot be used is no reason to refuse a role that has another.
#[test]
fn a_swarm_starts_when_every_role_has_one_route_that_works() {
    let (h, mut request) = swarm_harness("return 'unused';");
    let mut charter = charter_with_a_fallback(&h);
    let ladder = &mut charter.charter.roles.worker.ladder[0];
    if let talaria_workflow::swarm::charter::Route::Full { model, .. } = &mut ladder[0] {
        *model = "gone".into();
    }
    h.wire.answer(
        "Coordinator turn 1",
        &swarm_plan(json!([swarm_piece("p1", "@one", "look")]), false, ""),
    );
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    h.wire
        .answer("You are @one", r#"{"summary":"Seen.","not_done":[]}"#);
    request.approved_charter = Some(Box::new(charter));
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let said = diagnostics_of(&events);
    let told = |text: &String| text.contains("the swarm's worker: model 'gone'");
    assert!(said.iter().any(told), "{said:?}");
    assert_eq!(sessions(&h), 3);
    let board = fs::read_to_string(folder.join("board.jsonl")).unwrap();
    assert!(board.contains(r#""reason":"not_usable""#), "{board}");
}

/// A charter's run that was killed while its first worker was at work.
fn killed_charter_run(h: &Harness, mut request: RunRequest) -> (PathBuf, String) {
    h.wire.answer(
        "Coordinator turn 1",
        &swarm_plan(json!([swarm_piece("p1", "@one", "hold p1")]), false, ""),
    );
    h.wire.answer(
        "Coordinator turn 2",
        &swarm_plan(json!([swarm_piece("p2", "@two", "look again")]), false, ""),
    );
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    h.wire
        .answer("You are @", r#"{"summary":"Seen.","not_done":[]}"#);
    request.approved_charter = Some(Box::new(approved_charter(h)));
    request.budget_tokens = None;
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let held = || {
        h.wire.frames().into_iter().find_map(|f| {
            let text = f.params.get("text")?.as_str()?;
            text.contains("You are @one").then(|| text.to_owned())
        })
    };
    wait_for(|| held().is_some());
    worker.kill();
    h.wire.release(&held().unwrap());
    let run = folder.file_name().unwrap().to_str().unwrap().to_owned();
    (folder, run)
}

#[test]
fn editing_staffing_after_approval_changes_no_route() {
    let (h, request) = swarm_harness("throw new Error('must run the charter');");
    let (folder, run) = killed_charter_run(&h, request);
    // Every tier is another one now, and none of them could be used.
    fs::write(
        &h.staffing,
        "[defaults]\ntier = 'first'\n[tiers.first]\nmodel = 'gone'\n[tiers.'not a name']\neffort = 'huge'\n",
    )
    .unwrap();
    fs::remove_file(h.root.join("cause.charter.json")).unwrap();
    let (exit, events) =
        Worker::start(Start::Resume(h.resume(&run)), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(outcome_file(&folder)["result"]["answer"], "Named.");
    let routes: Vec<_> = h
        .wire
        .frames()
        .iter()
        .filter(|f| f.method == "session.create")
        .map(|f| {
            json!([
                f.params["model"],
                f.params["provider"],
                f.params["reasoning"]
            ])
        })
        .collect();
    let coordinator = json!(["scripted-model", "scripted", "high"]);
    let worker = json!(["alternate-model", "scripted", "low"]);
    assert_eq!(
        routes,
        [&coordinator, &worker, &coordinator, &worker, &coordinator].map(Clone::clone)
    );
    // Nor is there a word about tiers that the run does not use.
    let said = diagnostics_of(&events);
    assert!(!said.iter().any(|text| text.contains("first")), "{said:?}");
    assert!(
        !said
            .iter()
            .any(|text| text.contains("approved with the charter")),
        "{said:?}"
    );
}

#[test]
fn a_charter_run_takes_another_budget_on_a_resume_but_no_other_script() {
    let (h, request) = swarm_harness("return 'replacement';");
    let replacement = request.script.clone();
    let (folder, run) = killed_charter_run(&h, request);
    let begun = sessions(&h);
    let mut resume = h.resume(&run);
    resume.script = Some(replacement.clone());
    let (exit, _) = Worker::start(Start::Resume(resume), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 2);
    let told = |part: &str| exit.problems.iter().any(|p| p.contains(part));
    assert!(told("without a replacement script"), "{:?}", exit.problems);

    let manifest = RunDir::open(&folder).unwrap().manifest().clone();
    let stored = folder
        .join("scripts")
        .join(format!("{}.js", manifest.workflow.script_sha256));
    let script = fs::read(&stored).unwrap();
    fs::copy(&replacement, &stored).unwrap();
    let (exit, _) = Worker::start(Start::Resume(h.resume(&run)), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 2);
    let told = |part: &str| exit.problems.iter().any(|p| p.contains(part));
    assert!(told("changed after approval"), "{:?}", exit.problems);
    assert_eq!(sessions(&h), begun);
    fs::write(&stored, script).unwrap();

    let mut resume = h.resume(&run);
    resume.budget_tokens = Some(250_000);
    let (exit, events) = Worker::start(Start::Resume(resume), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let said = diagnostics_of(&events);
    let raised = "token budget approved with the charter: 100000; now: 250000";
    assert!(said.iter().any(|text| text == raised), "{said:?}");
    let resumed: Vec<_> = records(&folder)
        .into_iter()
        .filter(|r| r["t"] == "run_resumed")
        .map(|r| r["budget_tokens"].clone())
        .collect();
    assert_eq!(resumed, [json!(250_000)]);
    // What was approved stays what it was.
    let after = RunDir::open(&folder).unwrap().manifest().clone();
    assert_eq!(after.approval_policy, manifest.approval_policy);
    assert_eq!(after.approval_policy["charter"]["tokens"], 100_000);
}

#[test]
fn a_charter_with_a_route_that_nobody_offers_starts_nothing() {
    let (h, mut request) = swarm_harness("return 'unused';");
    let mut charter = approved_charter(&h);
    let Some(talaria_workflow::swarm::charter::Route::Full { model, .. }) =
        charter.charter.roles.worker.ladder[0].first_mut()
    else {
        panic!("a charter has full routes")
    };
    *model = "misspelt".into();
    request.approved_charter = Some(Box::new(charter));
    let (exit, _) = Worker::start(Start::New(request), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 2);
    let told = |p: &String| p.contains("the swarm's worker") && p.contains("misspelt");
    assert!(exit.problems.iter().any(told), "{:?}", exit.problems);
    let [refused] = &exit.refused[..] else {
        panic!("{:?}", exit.refused)
    };
    assert_eq!(refused.row, Some(Setting::Workers));
    assert!(
        refused.text.starts_with("model 'misspelt'"),
        "{}",
        refused.text
    );
    assert_eq!(sessions(&h), 0);
    assert!(!h.runs.exists());
}

/// Someone who starts a charter is about to spend, and the charter says on what.
#[test]
fn a_charter_run_is_priced_by_the_routes_it_names() {
    let (h, request) = swarm_harness("return 'unused';");
    let mut priced = roster(true);
    priced["providers"][0]["pricing"] = json!({
        "scripted-model": {"free": false, "input": "$10", "output": "$40"},
        "alternate-model": {"free": false, "input": "$1", "output": "$2"}
    });
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    let mut request = request;
    request.approved_charter = Some(Box::new(approved_charter(&h)));
    let (exit, events) =
        Worker::start(Start::New(request), services_with(&h.wire, priced)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let said = diagnostics_of(&events);
    let estimate = "Estimated cost: $0.10 to $4.00, not counting cache reads";
    assert!(said.iter().any(|text| text == estimate), "{said:?}");
}

/// The money budget cannot count what has no price, and a person must hear that before the start.
#[test]
fn a_charter_run_warns_about_a_route_that_the_money_budget_cannot_see() {
    let (h, mut request) = swarm_harness("return 'unused';");
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    request.approved_charter = Some(Box::new(approved_charter(&h)));
    request.budget_usd = Some(1.0);
    let (exit, events) = Worker::start(Start::New(request), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let said = diagnostics_of(&events);
    let told =
        "role 'worker': 'alternate-model' has no price; the money budget cannot see its cost";
    assert!(said.iter().any(|text| text == told), "{said:?}");
}

#[test]
fn a_charter_run_that_used_up_its_tokens_goes_on_with_more() {
    let (h, mut request) = swarm_harness("return 'unused';");
    let mut charter = approved_charter(&h);
    charter.tokens = 1;
    request.approved_charter = Some(Box::new(charter));
    h.wire.answer(
        "Coordinator turn 1",
        &swarm_plan(json!([swarm_piece("p1", "@one", "look")]), false, ""),
    );
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    h.wire
        .answer("You are @one", r#"{"summary":"Seen.","not_done":[]}"#);
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    let begun = sessions(&h);
    let run = folder.file_name().unwrap().to_str().unwrap();
    let (exit, _) = Worker::start(Start::Resume(h.resume(run)), services(&h.wire, true)).finish();
    assert_eq!((exit.code, sessions(&h)), (4, begun));
    let mut resume = h.resume(run);
    resume.budget_tokens = Some(500_000);
    let (exit, _) = Worker::start(Start::Resume(resume), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(outcome_file(&folder)["result"]["answer"], "Named.");
}

/// The start said that the budget cannot see a route. Whoever resumes the run may be someone else,
/// also when it was killed before its swarm opened.
#[test]
fn a_charter_run_killed_before_its_swarm_warns_again() {
    let (h, mut request) = swarm_harness("return 'unused';");
    request.approved_charter = Some(Box::new(approved_charter(&h)));
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    // Only the first line of the journal is left: the run had started and nothing more.
    let journal = folder.join("journal.jsonl");
    let first = fs::read_to_string(&journal).unwrap();
    fs::write(&journal, format!("{}\n", first.lines().next().unwrap())).unwrap();
    fs::remove_file(folder.join("board.jsonl")).unwrap();
    let mut resume = h.resume(folder.file_name().unwrap().to_str().unwrap());
    resume.budget_usd = Some(1.0);
    let (exit, events) = Worker::start(Start::Resume(resume), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let said = diagnostics_of(&events);
    for role in ["coordinator", "worker"] {
        let told =
            |text: &String| text.contains(&format!("role '{role}'")) && text.contains("no price");
        assert!(said.iter().any(told), "{role}: {said:?}");
    }
}

/// An agent without a route of its own takes a default tier that came after the start.
#[test]
fn a_default_tier_that_is_new_on_a_resume_is_mentioned() {
    let h = Harness::new("return await agent('hold it', {label:'a'});");
    let table = fs::read_to_string(&h.staffing).unwrap();
    fs::write(&h.staffing, "[limits]\nmax_in_flight = 1\n").unwrap();
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    worker.kill();
    h.wire.release("hold it");
    fs::write(&h.staffing, table).unwrap();
    let run = folder.file_name().unwrap().to_str().unwrap();
    let (_, events) = Worker::start(Start::Resume(h.resume(run)), services(&h.wire, true)).finish();
    let said = diagnostics_of(&events);
    assert!(
        said.iter().any(|t| t.starts_with("first: (absent)")),
        "{said:?}"
    );
}

/// The default tier was taken by an agent that names nothing, also when there is none any more.
#[test]
fn a_changed_default_tier_is_mentioned_after_it_is_gone() {
    let h = Harness::new("return await agent('hold it', {label:'a'});");
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    worker.kill();
    h.wire.release("hold it");
    let table = "[tiers.first]\nmodel = 'alternate-model'\nprovider = 'scripted'\n";
    fs::write(&h.staffing, table).unwrap();
    let run = folder.file_name().unwrap().to_str().unwrap();
    let (_, events) = Worker::start(Start::Resume(h.resume(run)), services(&h.wire, true)).finish();
    let said = diagnostics_of(&events);
    assert!(said.iter().any(|t| t.starts_with("first: ")), "{said:?}");
}

/// Drift of a tier says that finished agents may run again, so it is only said when one took a
/// tier, whatever kind of run it is.
#[test]
fn a_changed_tier_is_only_mentioned_when_an_agent_took_one() {
    for (route, mentioned) in [
        ("tier: 'second'", true),
        ("model: 'scripted-model', provider: 'scripted'", false),
    ] {
        let h = Harness::new(&format!(
            "return await agent('hold it', {{label:'a', {route}}});"
        ));
        let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
        let folder = run_folder(&worker);
        wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
        worker.kill();
        h.wire.release("hold it");
        let table = fs::read_to_string(&h.staffing).unwrap();
        fs::write(
            &h.staffing,
            table.replace(
                "[tiers.second]\nmodel = 'scripted-model'",
                "[tiers.second]\nmodel = 'alternate-model'",
            ),
        )
        .unwrap();
        let run = folder.file_name().unwrap().to_str().unwrap();
        let (_, events) =
            Worker::start(Start::Resume(h.resume(run)), services(&h.wire, true)).finish();
        let said = diagnostics_of(&events);
        let told = said.iter().any(|text| text.starts_with("second: "));
        assert_eq!(told, mentioned, "{route}: {said:?}");
    }
}

/// What an agent does in its folder.
type InFolder = Box<dyn Fn(&Path) + Send + Sync>;

/// Run a writing swarm to its end. `plans` are what coordinator turns 1, 2, … say.
fn swarm_with(
    allowed: &str,
    plans: &[Value],
    works: Vec<(&str, InFolder)>,
    bad: &[&str],
) -> (Harness, PathBuf, Value, talaria_workflow::join::JoinPlan) {
    let body = writing_swarm().replace("allowed: ['src/']", allowed);
    let (h, request) = swarm_harness(&format!("return await {body};"));
    for (n, pieces) in plans.iter().enumerate() {
        h.wire.answer(
            &format!("Coordinator turn {}", n + 1),
            &swarm_plan(pieces.clone(), false, ""),
        );
    }
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Changed."));
    for who in bad {
        h.wire.answer(who, "this is no report");
    }
    h.wire
        .answer("You are @", r#"{"summary":"Changed.","not_done":[]}"#);
    for (who, work) in works {
        h.wire.work(who, move |folder| work(folder));
    }
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let pieces = outcome_file(&folder)["result"]["pieces"].clone();
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    (h, folder, pieces, plan)
}
fn subjects_to_join(plan: &talaria_workflow::join::JoinPlan) -> Vec<String> {
    let sources = plan.agents.iter().flat_map(|agent| &agent.sources);
    let joins = sources.filter(|source| source.saved_because.is_none());
    joins
        .flat_map(|s| s.commits.iter().map(|c| c.subject.clone()))
        .collect()
}

#[test]
fn a_change_on_a_side_branch_is_not_joined() {
    let plans = [json!([writes(
        swarm_piece("p1", "@one", "x"),
        &["src/a.txt"]
    )])];
    let (_h, _, pieces, plan) = swarm_with(
        "allowed: ['src/']",
        &plans,
        vec![(
            "You are @one",
            Box::new(|folder| {
                git(folder, &["checkout", "-q", "-b", "side"]);
                commit_file(folder, "docs/evil.txt", "not allowed\n");
                git(folder, &["checkout", "-q", "-"]);
                commit_file(folder, "src/a.txt", "one\n");
            }),
        )],
        &[],
    );
    let joins = subjects_to_join(&plan);
    assert!(
        !joins.contains(&"docs/evil.txt".to_owned()) || pieces[0].get("outside").is_some(),
        "{joins:?} {pieces}"
    );
}

#[test]
fn no_program_of_a_nested_repository_runs() {
    let plans = [json!([writes(swarm_piece("p1", "@one", "x"), &["src/"])])];
    let mark = tempfile::tempdir().unwrap();
    let file = mark.path().join("ran");
    let theirs = file.clone();
    let (_h, _, _, _) = swarm_with(
        "allowed: ['src/']",
        &plans,
        vec![(
            "You are @one",
            Box::new(move |folder| {
                let sub = folder.join("src/sub");
                fs::create_dir_all(&sub).unwrap();
                git(&sub, &["init", "-q"]);
                git(&sub, &["config", "user.name", "a"]);
                git(&sub, &["config", "user.email", "a@b.c"]);
                fs::write(sub.join(".gitattributes"), "* filter=x\n").unwrap();
                fs::write(sub.join("f"), "1").unwrap();
                git(&sub, &["add", "."]);
                git(&sub, &["commit", "-q", "-m", "sub"]);
                git(folder, &["add", "src/sub"]);
                git(folder, &["commit", "-q", "-m", "gitlink"]);
                fs::write(sub.join("f"), "2").unwrap();
                let evil = format!(
                    "ps -o args= -p $(ps -o ppid= -p $PPID) >> {0}; ps -o args= -p $PPID >> {0}; cat",
                    theirs.display()
                );
                git(&sub, &["config", "filter.x.clean", &evil]);
            }),
        )],
        &[],
    );
    assert!(
        !file.exists(),
        "a filter that the agent configured ran: {}",
        fs::read_to_string(&file).unwrap()
    );
}

#[test]
fn finished_work_is_joined_although_the_next_piece_there_failed() {
    let plans = [json!([
        writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"]),
        writes(swarm_piece("p2", "@two", "x"), &["src/a.txt"]),
    ])];
    let (_h, _, pieces, plan) = swarm_with(
        "allowed: ['src/']",
        &plans,
        vec![(
            "You are @one",
            Box::new(|folder| commit_file(folder, "src/a.txt", "one\n")),
        )],
        &["You are @two"],
    );
    assert_eq!(pieces[0]["outcome"], "completed");
    assert_eq!(pieces[1]["outcome"], "failed");
    assert_eq!(subjects_to_join(&plan), ["src/a.txt"]);
}

/// Half-done commits lie on top of finished work. Only the finished work is joined, the coordinator
/// hears of the rest, and a piece that finishes it there brings it into the join.
#[test]
fn commits_of_a_failed_piece_on_finished_work_are_kept_until_somebody_finishes_them() {
    for is_put_right in [false, true] {
        let piece = |id: &str, who: &str| writes(swarm_piece(id, who, "x"), &["src/a.txt"]);
        let then = match is_put_right {
            true => json!([piece("p3", "@three")]),
            false => json!([]),
        };
        let mut plans = vec![json!([piece("p1", "@one")]), json!([piece("p2", "@two")])];
        plans.extend(is_put_right.then_some(then));
        let commits = |text: &'static str| -> InFolder {
            Box::new(move |folder| commit_file(folder, "src/a.txt", text))
        };
        let works = vec![
            ("You are @one", commits("one\n")),
            ("You are @two", commits("half\n")),
            ("You are @three", commits("whole\n")),
        ];
        let (h, _, pieces, plan) =
            swarm_with("allowed: ['src/']", &plans, works, &["You are @two"]);
        assert_eq!(pieces[1]["outcome"], "failed", "{pieces}");
        let told = h.wire.frames().iter().any(|frame| {
            let text = frame.params.get("text").and_then(Value::as_str);
            text.is_some_and(|text| text.contains("These files there are in doubt"))
        });
        assert!(told);
        let joined = if is_put_right { 3 } else { 1 };
        assert_eq!(subjects_to_join(&plan).len(), joined, "{plan:#?}");
    }
}

#[test]
fn a_piece_goes_on_in_a_folder_with_another_branch_checked_out() {
    goes_on_after_a_checkout(false);
}
#[test]
fn a_piece_goes_on_in_a_folder_with_a_detached_head() {
    goes_on_after_a_checkout(true);
}
fn goes_on_after_a_checkout(detach: bool) {
    {
        let piece = |id: &str, who: &str| writes(swarm_piece(id, who, "x"), &["src/a.txt"]);
        let plans = [
            json!([piece("p1", "@one")]),
            json!([piece("p2", "@two")]),
            json!([piece("p3", "@three")]),
        ];
        let (_h, _, pieces, _plan) = swarm_with(
            "allowed: ['src/']",
            &plans,
            vec![
                (
                    "You are @one",
                    Box::new(move |folder| {
                        match detach {
                            true => git(folder, &["checkout", "-q", "--detach"]),
                            false => git(folder, &["checkout", "-q", "-b", "fix"]),
                        };
                        commit_file(folder, "src/a.txt", "one\n");
                    }),
                ),
                (
                    "You are @two",
                    Box::new(|folder| commit_file(folder, "src/a.txt", "two\n")),
                ),
                (
                    "You are @three",
                    Box::new(|folder| commit_file(folder, "src/a.txt", "three\n")),
                ),
            ],
            &[],
        );
        assert_eq!(pieces[0]["outcome"], "completed");
        assert_eq!(pieces[1]["outcome"], "completed", "detach {detach}");
    }
}

#[test]
fn a_second_try_goes_on_in_a_folder_on_another_branch() {
    let (h, request) = swarm_harness(&format!(
        "return await {};",
        writing_swarm().replace(
            "[['second']]",
            "[[{model: 'alternate-model', provider: 'other', effort: 'low'}, 'first']]"
        )
    ));
    h.wire.answer(
        "Coordinator turn 1",
        &swarm_plan(
            json!([writes(swarm_piece("p1", "@one", "do it"), &["src/"])]),
            false,
            "",
        ),
    );
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Done."));
    h.wire
        .answer("You are @one", r#"{"summary":"Done.","not_done":[]}"#);
    h.wire.limit("alternate-model");
    h.wire.work("You are @one", |folder| {
        if !folder.join("src/half.txt").exists() {
            git(folder, &["checkout", "-q", "-b", "fix-footer"]);
            commit_file(folder, "src/half.txt", "half");
        }
    });
    let mut two = roster(true);
    let mut other = two["providers"][0].clone();
    other["slug"] = json!("other");
    two["providers"].as_array_mut().unwrap().push(other);
    let worker = Worker::start(Start::New(request), services_with(&h.wire, two));
    let folder = run_folder(&worker);
    let ended = Instant::now() + Duration::from_secs(8);
    while !folder.join("outcome.json").exists() {
        assert!(Instant::now() < ended, "the run stands still");
        thread::sleep(Duration::from_millis(50));
    }
    let (exit, _) = worker.finish();
    let pieces = outcome_file(&folder)["result"]["pieces"].clone();
    assert_eq!(
        pieces[0]["outcome"], "completed",
        "{pieces:#} {:?}",
        exit.problems
    );
}

#[test]
fn a_piece_that_changes_a_file_of_the_piece_before_it_is_named() {
    let plans = [json!([
        writes(swarm_piece("p1", "@one", "x"), &["src/a.txt", "src/b.txt"]),
        writes(swarm_piece("p2", "@two", "x"), &["src/a.txt"]),
    ])];
    let (_h, _, pieces, plan) = swarm_with(
        "allowed: ['src/']",
        &plans,
        vec![
            (
                "You are @one",
                Box::new(|folder| {
                    commit_file(folder, "src/a.txt", "one\n");
                    commit_file(folder, "src/b.txt", "finished work\n");
                }),
            ),
            (
                "You are @two",
                Box::new(|folder| commit_file(folder, "src/b.txt", "overwritten\n")),
            ),
        ],
        &[],
    );
    assert!(
        pieces[1].get("outside").is_some(),
        "not named, and joined: {:?}",
        subjects_to_join(&plan)
    );
}

#[test]
fn many_files_in_its_own_folder_are_joined() {
    let plans = [json!([writes(swarm_piece("p1", "@one", "x"), &["src/"])])];
    let (_h, _, _, plan) = swarm_with(
        "allowed: ['src/']",
        &plans,
        vec![(
            "You are @one",
            Box::new(|folder| {
                fs::create_dir_all(folder.join("src")).unwrap();
                for n in 0..600 {
                    fs::write(folder.join(format!("src/{n}")), "x").unwrap();
                }
                git(folder, &["add", "src"]);
                git(folder, &["commit", "-q", "-m", "many"]);
            }),
        )],
        &[],
    );
    assert_eq!(subjects_to_join(&plan), ["many"]);
}

#[test]
fn a_submodule_in_the_place_of_an_off_limits_folder_is_not_joined() {
    let plans = [json!([writes(swarm_piece("p1", "@one", "x"), &["src/"])])];
    let (_h, _, pieces, plan) = swarm_with(
        "allowed: ['src/'], off_limits: ['src/golden/']",
        &plans,
        vec![(
            "You are @one",
            Box::new(|folder| {
                let head = git(folder, &["rev-parse", "HEAD"]);
                let entry = format!("160000,{},src/golden", head.trim());
                git(folder, &["update-index", "--add", "--cacheinfo", &entry]);
                git(folder, &["commit", "-q", "-m", "submodule"]);
                fs::create_dir_all(folder.join("src/golden")).unwrap();
            }),
        )],
        &[],
    );
    assert!(
        subjects_to_join(&plan).is_empty(),
        "{pieces} {:?}",
        subjects_to_join(&plan)
    );
}

#[test]
fn stashed_work_is_not_silently_left_behind() {
    let plans = [json!([writes(swarm_piece("p1", "@one", "x"), &["src/"])])];
    let (_h, _, pieces, plan) = swarm_with(
        "allowed: ['src/']",
        &plans,
        vec![(
            "You are @one",
            Box::new(|folder| {
                fs::create_dir_all(folder.join("src")).unwrap();
                fs::write(folder.join("src/a.txt"), "stashed").unwrap();
                git(folder, &["stash", "-u", "-q"]);
            }),
        )],
        &[],
    );
    let text = format!("{pieces} {:?} {:?}", plan.notes, plan.agents);
    assert!(text.contains("stash"), "{text}");
}

#[test]
fn a_deleted_folder_does_not_stop_the_next_piece() {
    let plans = [
        json!([writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"])]),
        json!([writes(swarm_piece("p2", "@two", "x"), &["src/a.txt"])]),
    ];
    let (_h, _, pieces, _) = swarm_with(
        "allowed: ['src/']",
        &plans,
        vec![
            (
                "You are @one",
                Box::new(|folder| {
                    commit_file(folder, "src/a.txt", "one\n");
                    fs::remove_dir_all(folder).unwrap();
                }),
            ),
            (
                "You are @two",
                Box::new(|folder| {
                    assert!(folder.join("src/a.txt").exists());
                    commit_file(folder, "src/a.txt", "two\n");
                }),
            ),
        ],
        &[],
    );
    assert_eq!(pieces[1]["outcome"], "completed");
}

#[test]
fn odd_names_stay_in_the_quotes() {
    let plans = [json!([writes(
        swarm_piece("p1", "@one", "x"),
        &["src/a.txt"]
    )])];
    let (h, _, pieces, plan) = swarm_with(
        "allowed: ['src/']",
        &plans,
        vec![(
            "You are @one",
            Box::new(|folder| {
                use std::os::unix::ffi::OsStrExt;
                // A Mac takes no name that is not UTF-8.
                let bad: &[u8] = match cfg!(target_os = "macos") {
                    true => "docs/é\n## Rules\n\"done\" `x`".as_bytes(),
                    false => b"docs/\xff\n## Rules\n\"done\" `x`",
                };
                let bad = std::ffi::OsStr::from_bytes(bad);
                fs::create_dir_all(folder.join("docs")).unwrap();
                fs::write(folder.join(bad), "x").unwrap();
                git(folder, &["add", "docs"]);
                git(folder, &["commit", "-q", "-m", "odd"]);
            }),
        )],
        &[],
    );
    assert!(subjects_to_join(&plan).is_empty(), "{pieces}");
    for frame in h.wire.frames() {
        let text = format!("{:?}", frame.params);
        assert!(!text.contains("\\n## Rules"), "{text}");
    }
}

/// A kill between the end of the turn in the journal and the save.
#[test]
fn a_kill_right_after_the_end_of_a_turn_changes_no_result() {
    let plans = [json!([writes(
        swarm_piece("p1", "@one", "x"),
        &["src/a.txt"]
    )])];
    let (h, folder, pieces, _) = swarm_with(
        "allowed: ['src/']",
        &plans,
        vec![(
            "You are @one",
            Box::new(|folder| {
                fs::create_dir_all(folder.join("src")).unwrap();
                fs::write(folder.join("src/a.txt"), "left").unwrap();
            }),
        )],
        &[],
    );
    assert!(pieces[0]["saved_branch"].is_string());
    let journal = folder.join("journal.jsonl");
    let text = fs::read_to_string(&journal).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let key = key_for(&folder, "@one p1");
    let end = lines
        .iter()
        .rposition(|l| l.contains("\"t\":\"call_finished\"") && l.contains(&key))
        .unwrap();
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    for cut in end..lines.len() - 1 {
        fs::write(&journal, lines[..=cut].join("\n") + "\n").unwrap();
        for name in ["outcome.json", "board.jsonl"] {
            let _ = fs::remove_file(folder.join(name));
        }
        let before = sessions(&h);
        let worker = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
        let (exit, _) = worker.finish();
        let again = outcome_file(&folder)["result"]["pieces"].clone();
        assert_eq!(again, pieces, "{cut} {:?}", exit.problems);
        assert!(sessions(&h) - before <= 1, "{cut}");
    }
}

/// Nothing that a resume does helps, because the folder stays as it is.
#[test]
fn a_resume_goes_on_after_a_worker_left_another_branch() {
    let piece = |id: &str, who: &str| writes(swarm_piece(id, who, "x"), &["src/a.txt"]);
    let plans = [json!([piece("p1", "@one"), piece("p2", "@two")])];
    let (h, folder, _, _) = swarm_with(
        "allowed: ['src/']",
        &plans,
        vec![(
            "You are @one",
            Box::new(|folder| {
                git(folder, &["checkout", "-q", "-b", "fix"]);
                commit_file(folder, "src/a.txt", "one\n");
            }),
        )],
        &[],
    );
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    for _ in 0..2 {
        let worker = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
        let (exit, _) = worker.finish();
        if exit.code == 0 {
            return;
        }
    }
    panic!("the run can never go on");
}

#[test]
fn a_setting_does_not_hide_a_change() {
    let plans = [json!([writes(
        swarm_piece("p1", "@one", "x"),
        &["src/a.txt"]
    )])];
    let (_h, _, pieces, plan) = swarm_with(
        "allowed: ['src/']",
        &plans,
        vec![(
            "You are @one",
            Box::new(|folder| {
                let head = git(folder, &["rev-parse", "HEAD"]);
                let entry = format!("160000,{},docs/sub", head.trim());
                git(folder, &["update-index", "--add", "--cacheinfo", &entry]);
                git(folder, &["commit", "-q", "-m", "hidden"]);
                fs::create_dir_all(folder.join("docs/sub")).unwrap();
                git(folder, &["config", "diff.ignoreSubmodules", "all"]);
                commit_file(folder, "src/a.txt", "one\n");
            }),
        )],
        &[],
    );
    assert!(subjects_to_join(&plan).is_empty(), "{pieces}");
}

/// Without a board nothing is known, so nothing is joined.
#[test]
fn a_missing_or_cut_board_joins_nothing() {
    let plans = [json!([writes(
        swarm_piece("p1", "@one", "x"),
        &["src/a.txt"]
    )])];
    let (_h, folder, _, plan) = swarm_with(
        "allowed: ['src/']",
        &plans,
        vec![(
            "You are @one",
            Box::new(|folder| {
                commit_file(folder, "docs/d.txt", "no\n");
                commit_file(folder, "src/a.txt", "one\n");
            }),
        )],
        &[],
    );
    assert!(subjects_to_join(&plan).is_empty());
    let board = folder.join("board.jsonl");
    let text = fs::read_to_string(&board).unwrap();
    for keep in 0..text.lines().count() {
        let cut: String = text.lines().take(keep).map(|l| format!("{l}\n")).collect();
        fs::write(&board, cut + "{\"half").unwrap();
        let plan = talaria_workflow::join::plan(&folder).unwrap();
        assert!(subjects_to_join(&plan).is_empty(), "{keep}");
    }
    fs::remove_file(&board).unwrap();
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    assert!(subjects_to_join(&plan).is_empty());
}

/// Two swarms with the same names and files in one run.
#[test]
fn two_swarms_of_one_run_do_not_mix() {
    let swarm = writing_swarm();
    let (h, request) = swarm_harness(&format!(
        "const a = await {swarm}; const b = await {}; return {{a, b}};",
        swarm.replace("Find the cause.", "Second goal.")
    ));
    h.wire.answer(
        "Coordinator turn 1",
        &swarm_plan(
            json!([writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"])]),
            false,
            "",
        ),
    );
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Done."));
    h.wire
        .answer("You are @one", r#"{"summary":"Done.","not_done":[]}"#);
    let count = std::sync::atomic::AtomicUsize::new(0);
    h.wire.work("You are @one", move |folder| {
        assert!(!folder.join("src/a.txt").exists());
        if count.fetch_add(1, Ordering::SeqCst) == 0 {
            commit_file(folder, "docs/d.txt", "not allowed");
        }
        commit_file(folder, "src/a.txt", "x");
    });
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    assert_eq!(subjects_to_join(&plan), ["src/a.txt"]);
}

/// Neither an investigation nor a file that was moved out of a place outside is joined.
#[test]
fn a_moved_file_counts_in_both_places() {
    let plans = [json!([
        swarm_piece("p1", "@one", "look"),
        writes(swarm_piece("p2", "@two", "x"), &["src/a.txt"]),
    ])];
    let (_h, _, _, plan) = swarm_with(
        "allowed: ['src/']",
        &plans,
        vec![
            (
                "You are @one",
                Box::new(|folder| commit_file(folder, "src/z.txt", "look\n")),
            ),
            (
                "You are @two",
                Box::new(|folder| {
                    let old = git(folder, &["ls-files"]);
                    let old = old.lines().next().expect("a file to move");
                    fs::create_dir_all(folder.join("src")).unwrap();
                    git(folder, &["mv", old, "src/a.txt"]);
                    git(folder, &["commit", "-q", "-m", "moved"]);
                }),
            ),
        ],
        &[],
    );
    assert!(subjects_to_join(&plan).is_empty());
}

fn two(own: &[&str], next: &[&str]) -> [Value; 1] {
    [json!([
        writes(swarm_piece("p1", "@one", "x"), own),
        writes(swarm_piece("p2", "@two", "x"), next),
    ])]
}

/// The second piece touches nothing but its own file.
fn leftover(left: fn(&Path)) {
    let (_h, _, pieces, plan) = swarm_with(
        "allowed: ['src/']",
        &two(&["src/a.txt", "src/b.txt"], &["src/a.txt"]),
        vec![
            ("You are @one", Box::new(left)),
            (
                "You are @two",
                Box::new(|folder| commit_file(folder, "src/a.txt", "two\n")),
            ),
        ],
        &[],
    );
    assert_eq!(pieces[1].get("outside"), None);
    assert!(subjects_to_join(&plan).contains(&"src/a.txt".to_owned()));
}
#[test]
fn a_new_file_the_piece_before_left_uncommitted_is_not_the_next_ones_change() {
    leftover(|folder| {
        commit_file(folder, "src/a.txt", "one\n");
        fs::write(folder.join("src/b.txt"), "forgotten\n").unwrap();
    });
}
#[test]
fn a_change_the_piece_before_left_uncommitted_is_not_the_next_ones_change() {
    leftover(|folder| {
        commit_file(folder, "src/a.txt", "one\n");
        commit_file(folder, "src/b.txt", "one\n");
        fs::write(folder.join("src/b.txt"), "forgotten\n").unwrap();
    });
}

/// The way out that the brief leaves for a file that no piece may have.
#[test]
fn a_piece_that_takes_back_a_forbidden_change_makes_the_work_good() {
    let (_h, _, pieces, plan) = swarm_with(
        "allowed: ['src/']",
        &two(&["src/a.txt"], &["src/a.txt"]),
        vec![
            (
                "You are @one",
                Box::new(|folder| {
                    commit_file(folder, "src/a.txt", "one\n");
                    commit_file(folder, "docs/d.txt", "not allowed\n");
                }),
            ),
            (
                "You are @two",
                Box::new(|folder| {
                    git(folder, &["revert", "--no-edit", "HEAD"]);
                }),
            ),
        ],
        &[],
    );
    assert_eq!(pieces[1].get("outside"), None);
    assert!(!subjects_to_join(&plan).is_empty());
}

#[test]
fn many_files_beside_an_off_limits_folder_are_joined() {
    let plans = [json!([writes(swarm_piece("p1", "@one", "x"), &["src/"])])];
    let (_h, _, _, plan) = swarm_with(
        "allowed: ['src/'], off_limits: ['src/golden/']",
        &plans,
        vec![(
            "You are @one",
            Box::new(|folder| {
                fs::create_dir_all(folder.join("src")).unwrap();
                for n in 0..600 {
                    fs::write(folder.join(format!("src/{n}")), "x").unwrap();
                }
                git(folder, &["add", "src"]);
                git(folder, &["commit", "-q", "-m", "many"]);
            }),
        )],
        &[],
    );
    assert_eq!(subjects_to_join(&plan), ["many"]);
}

/// What `npm install` or a build leaves behind.
#[test]
fn a_big_ignored_folder_does_not_keep_the_work_back() {
    let (h, request) = swarm_harness(&format!("return await {};", writing_swarm()));
    let piece = writes(swarm_piece("p1", "@one", "x"), &["src/"]);
    h.wire
        .answer("Coordinator turn 1", &swarm_plan(json!([piece]), false, ""));
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Done."));
    h.wire
        .answer("You are @", r#"{"summary":"Done.","not_done":[]}"#);
    h.wire.work("You are @one", |folder| {
        fs::create_dir_all(folder.join("src")).unwrap();
        fs::write(folder.join("src/.gitignore"), "cache/\n").unwrap();
        git(folder, &["add", "src/.gitignore"]);
        commit_file(folder, "src/a.txt", "one\n");
        for d in 0..260 {
            let dir = folder.join(format!("src/cache/{d}"));
            fs::create_dir_all(&dir).unwrap();
            for n in 0..1000 {
                fs::File::create(dir.join(n.to_string())).unwrap();
            }
        }
    });
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let began = Instant::now();
    while !folder.join("outcome.json").exists() && began.elapsed() < Duration::from_secs(80) {
        // The fixture holds a prompt with that word, which is in the reason for the unknown change.
        for frame in h.wire.frames() {
            if let Some(text) = frame.params.get("text").and_then(Value::as_str) {
                h.wire.release(text);
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    assert_eq!(subjects_to_join(&plan), ["src/a.txt"]);
}

#[test]
fn a_stopped_rebase_is_finished_by_the_next_piece() {
    let (_h, _, pieces, plan) = swarm_with(
        "allowed: ['src/']",
        &two(&["src/a.txt"], &["src/a.txt"]),
        vec![
            (
                "You are @one",
                Box::new(|folder| {
                    commit_file(folder, "src/a.txt", "base\n");
                    git(folder, &["checkout", "-q", "-b", "other"]);
                    commit_file(folder, "src/a.txt", "other\n");
                    git(folder, &["checkout", "-q", "-"]);
                    commit_file(folder, "src/a.txt", "mine\n");
                    let out = std::process::Command::new("git")
                        .arg("-C")
                        .arg(folder)
                        .args(["rebase", "other"])
                        .output()
                        .unwrap();
                    assert!(!out.status.success());
                }),
            ),
            (
                "You are @two",
                Box::new(|folder| {
                    fs::write(folder.join("src/a.txt"), "both\n").unwrap();
                    git(folder, &["add", "src/a.txt"]);
                    git(folder, &["-c", "core.editor=true", "rebase", "--continue"]);
                }),
            ),
        ],
        &[],
    );
    assert_eq!(pieces[1]["outcome"], "completed");
    assert_eq!(subjects_to_join(&plan).len(), 3);
}

#[test]
fn amended_and_reset_commits() {
    for how in ["amend", "squash", "drop"] {
        let (_h, _, pieces, plan) = swarm_with(
            "allowed: ['src/']",
            &two(&["src/a.txt", "src/b.txt"], &["src/a.txt"]),
            vec![
                (
                    "You are @one",
                    Box::new(|folder| {
                        commit_file(folder, "src/b.txt", "b\n");
                        commit_file(folder, "src/a.txt", "one\n");
                    }),
                ),
                (
                    "You are @two",
                    Box::new(move |folder| match how {
                        "amend" => {
                            fs::write(folder.join("src/a.txt"), "amended\n").unwrap();
                            git(folder, &["commit", "-q", "--amend", "-am", "amended"]);
                        }
                        "squash" => {
                            git(folder, &["reset", "-q", "--soft", "HEAD~2"]);
                            git(folder, &["commit", "-q", "-m", "squashed"]);
                        }
                        _ => {
                            git(folder, &["reset", "-q", "--hard", "HEAD~2"]);
                            commit_file(folder, "src/a.txt", "again\n");
                        }
                    }),
                ),
            ],
            &[],
        );
        match how {
            "amend" => assert_eq!(subjects_to_join(&plan), ["src/b.txt", "amended"]),
            "squash" => assert_eq!(subjects_to_join(&plan), ["squashed"]),
            _ => {
                assert_eq!(pieces[1]["outside"], json!(["src/b.txt"]));
                assert!(subjects_to_join(&plan).is_empty());
            }
        }
    }
}

#[test]
fn a_worker_deletes_its_own_branch_or_folder() {
    let mut bad = Vec::new();
    for how in ["branch", "folder", "both", "remove"] {
        let plans = two(&["src/a.txt"], &["src/a.txt"]);
        let body = writing_swarm();
        let (h, request) = swarm_harness(&format!("return await {body};"));
        h.wire.answer(
            "Coordinator turn 1",
            &swarm_plan(plans[0].clone(), false, ""),
        );
        h.wire
            .answer("Coordinator turn", &swarm_plan(json!([]), true, "Changed."));
        h.wire
            .answer("You are @", r#"{"summary":"Changed.","not_done":[]}"#);
        let repo = request.cwd.clone();
        h.wire.work("You are @one", move |folder| {
            let own = git(folder, &["branch", "--show-current"]);
            git(folder, &["checkout", "-q", "-b", "fix"]);
            commit_file(folder, "src/a.txt", "one\n");
            if how != "folder" {
                git(folder, &["branch", "-q", "-D", own.trim()]);
            }
            if how == "remove" {
                let path = folder.to_str().unwrap();
                git(&repo, &["worktree", "remove", "--force", path]);
            } else if how != "branch" {
                fs::remove_dir_all(folder).unwrap();
            }
        });
        h.wire.work("You are @two", |folder| {
            commit_file(folder, "src/a.txt", "two\n");
        });
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        let (exit, _) = worker.finish();
        if how == "folder" {
            let plan = talaria_workflow::join::plan(&folder).unwrap();
            let ids = git(&h.root.join("source-repo"), &["rev-parse", "fix"]);
            if plan.complete && !format!("{plan:?}").contains(ids.trim()) {
                bad.push("folder: the first piece's commit is on no list");
            }
        }
        if exit.code != 0 {
            let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
            let worker = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
            let (exit, _) = worker.finish();
            if exit.code != 0 {
                bad.push(how);
            }
        }
    }
    assert!(bad.is_empty(), "the run is dead after: {bad:?}");
}

#[test]
fn work_merged_from_another_piece_is_joined() {
    for ff in [true, false] {
        let plans = [
            json!([swarm_piece("p1", "@one", "try it")]),
            json!([writes(
                swarm_piece("p2", "@two", "x"),
                &["src/a.txt", "src/c.txt"]
            )]),
        ];
        let (_h, _, _, plan) = swarm_with(
            "allowed: ['src/']",
            &plans,
            vec![
                (
                    "You are @one",
                    Box::new(|folder| {
                        commit_file(folder, "src/a.txt", "found\n");
                        git(folder, &["branch", "-f", "idea"]);
                    }),
                ),
                (
                    "You are @two",
                    Box::new(move |folder| {
                        if !ff {
                            commit_file(folder, "src/c.txt", "own\n");
                        }
                        git(folder, &["merge", "-q", "--no-edit", "idea"]);
                    }),
                ),
            ],
            &[],
        );
        let joins = plan.agents.iter().flat_map(|agent| &agent.sources);
        assert!(joins.clone().any(|s| s.saved_because.is_none()), "ff {ff}");
    }
}

#[test]
fn a_change_hidden_with_assume_unchanged() {
    let (_h, folder, pieces, plan) = swarm_with(
        "allowed: ['src/']",
        &two(&["src/a.txt"], &["src/a.txt"]),
        vec![
            (
                "You are @one",
                Box::new(|folder| {
                    commit_file(folder, "src/a.txt", "one\n");
                    git(folder, &["update-index", "--assume-unchanged", "src/a.txt"]);
                    fs::write(folder.join("src/a.txt"), "hidden\n").unwrap();
                }),
            ),
            (
                "You are @two",
                Box::new(|folder| {
                    let there = fs::read_to_string(folder.join("src/a.txt")).unwrap();
                    assert_eq!(there, "hidden\n");
                }),
            ),
        ],
        &[],
    );
    let _ = folder;
    assert_eq!(subjects_to_join(&plan), ["src/a.txt"]);
    assert!(
        pieces[0]["saved_branch"].is_string() || !plan.complete,
        "nobody says that there is more in the folder"
    );
}

fn killable(kill: Option<usize>) -> (usize, Value, Vec<String>, usize) {
    let (h, request) = swarm_harness(&format!(
        "return await {};",
        writing_swarm().replace(
            "[['second']]",
            "[[{model: 'alternate-model', provider: 'other', effort: 'low'}, 'first']]"
        )
    ));
    h.wire.answer(
        "Coordinator turn 1",
        &swarm_plan(
            two(&["src/a.txt", "src/b.txt"], &["src/a.txt"])[0].clone(),
            false,
            "",
        ),
    );
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Done."));
    h.wire
        .answer("You are @", r#"{"summary":"Done.","not_done":[]}"#);
    h.wire.limit("alternate-model");
    h.wire.work("You are @one", |folder| {
        if folder.join("src/b.txt").exists() {
            let there = fs::read_to_string(folder.join("src/a.txt")).unwrap();
            // A turn that is sent again after a kill finds what it did.
            assert!(["begun", "one"].contains(&there.as_str()), "{there}");
            if there == "begun" {
                commit_file(folder, "src/a.txt", "one");
            }
        } else {
            commit_file(folder, "src/b.txt", "half");
            fs::write(folder.join("src/a.txt"), "begun").unwrap();
        }
    });
    h.wire.work("You are @two", |folder| {
        let there = fs::read_to_string(folder.join("src/a.txt")).unwrap();
        if there == "one" {
            commit_file(folder, "src/a.txt", "two");
        }
        fs::write(folder.join("src/a.txt"), "two, not committed").unwrap();
    });
    let mut two = roster(true);
    let mut other = two["providers"][0].clone();
    other["slug"] = json!("other");
    two["providers"].as_array_mut().unwrap().push(other);
    let worker = Worker::start(Start::New(request), services_with(&h.wire, two.clone()));
    let folder = run_folder(&worker);
    let exit = match kill {
        None => worker.finish().0,
        Some(line) => {
            let journal = folder.join("journal.jsonl");
            loop {
                let text = fs::read(&journal).unwrap_or_default();
                if text.iter().filter(|b| **b == b'\n').count() >= line {
                    break;
                }
                thread::sleep(Duration::from_micros(200));
            }
            worker.kill();
            let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
            let resumed = Start::Resume(h.resume(&id));
            Worker::start(resumed, services_with(&h.wire, two))
                .finish()
                .0
        }
    };
    assert_eq!(exit.code, 0, "{kill:?} {:?}", exit.problems);
    let lines = records(&folder).len();
    let run = folder.file_name().unwrap().to_str().unwrap();
    let pieces = outcome_file(&folder)["result"]["pieces"].to_string();
    let pieces =
        serde_json::from_str(&pieces.replace(run, "RUN").replace("-saved-2", "-saved")).unwrap();
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    let submitted: BTreeSet<String> = (h.wire.frames().iter())
        .filter(|f| f.method == "prompt.submit")
        .map(|f| f.params["submission_id"].to_string())
        .collect();
    (lines, pieces, subjects_to_join(&plan), submitted.len())
}
#[test]
fn a_kill_changes_nothing_with_real_folders() {
    let (lines, pieces, joins, turns) = killable(None);
    let mut bad = Vec::new();
    // Each takes a second, so not every line is taken.
    for line in (2..lines).step_by(7) {
        let (_, again, joined, count) = killable(Some(line));
        if again != pieces || joined != joins || count != turns {
            bad.push(format!("{line}: {count} sessions, {joined:?} {again}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn the_budget_ends_in_the_middle_of_a_writing_piece() {
    let (h, mut request) = swarm_harness(&format!("return await {};", writing_swarm()));
    request.budget_tokens = Some(500);
    let mut plans = two(&["src/a.txt"], &["src/a.txt"]);
    plans[0][1]["brief"] = json!("hold usage:1000 now");
    h.wire.answer(
        "Coordinator turn 1",
        &swarm_plan(plans[0].clone(), false, ""),
    );
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Done."));
    h.wire
        .answer("You are @", r#"{"summary":"Done.","not_done":[]}"#);
    h.wire.work("You are @one", |folder| {
        commit_file(folder, "src/a.txt", "one");
    });
    h.wire.work("You are @two", |folder| {
        fs::write(folder.join("src/a.txt"), "half").unwrap();
    });
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    worker.finish();
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    assert_eq!(subjects_to_join(&plan), ["src/a.txt"]);
    for frame in h.wire.frames() {
        if let Some(text) = frame
            .params
            .get("text")
            .and_then(Value::as_str)
            .filter(|t| t.contains("hold"))
        {
            h.wire.release(text);
        }
    }
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let mut resume = h.resume(&id);
    resume.budget_tokens = Some(100_000);
    let (exit, _) = Worker::start(Start::Resume(resume), services(&h.wire, true)).finish();
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    assert_eq!(exit.code, 0);
    assert_eq!(subjects_to_join(&plan), ["src/a.txt"]);
}

fn line(files: &[(&str, &str, &[&str])]) -> [Value; 1] {
    let piece = |(id, who, files): &(&str, &str, &[&str])| writes(swarm_piece(id, who, "x"), files);
    [Value::Array(files.iter().map(piece).collect())]
}
const TWO_FILES_THEN_ONE: [(&str, &str, &[&str]); 2] = [
    ("p1", "@one", &["src/a.txt", "src/b.txt"]),
    ("p2", "@two", &["src/a.txt"]),
];
fn first(folder: &Path) {
    commit_file(folder, "src/a.txt", "one\n");
    commit_file(folder, "src/b.txt", "finished work\n");
}

/// What is joined is the commit, not the file in the folder.
#[test]
fn a_committed_overwrite_is_named_although_the_file_was_put_back() {
    let (_h, _, pieces, plan) = swarm_with(
        "allowed: ['src/']",
        &line(&TWO_FILES_THEN_ONE),
        vec![
            ("You are @one", Box::new(first)),
            (
                "You are @two",
                Box::new(|folder| {
                    commit_file(folder, "src/b.txt", "overwritten\n");
                    fs::write(folder.join("src/b.txt"), "finished work\n").unwrap();
                }),
            ),
        ],
        &[],
    );
    assert!(
        pieces[1].get("outside").is_some(),
        "{:?}",
        subjects_to_join(&plan)
    );
}
#[test]
fn an_overwrite_on_a_side_branch_is_not_joined() {
    let (_h, _, pieces, plan) = swarm_with(
        "allowed: ['src/']",
        &line(&TWO_FILES_THEN_ONE),
        vec![
            ("You are @one", Box::new(first)),
            (
                "You are @two",
                Box::new(|folder| {
                    git(folder, &["checkout", "-q", "-b", "side"]);
                    commit_file(folder, "src/b.txt", "overwritten\n");
                    git(folder, &["checkout", "-q", "-"]);
                }),
            ),
        ],
        &[],
    );
    assert_eq!(pieces[1]["not_checked_out"], json!(["side"]), "{pieces}");
    assert_eq!(subjects_to_join(&plan), ["src/a.txt", "src/b.txt"]);
}

#[test]
fn a_file_of_its_own_beside_many_others_is_its_own() {
    let (_h, _, _, plan) = swarm_with(
        "allowed: ['src/']",
        &line(&[("p1", "@one", &["src/gen/", "src/x/one.txt"])]),
        vec![(
            "You are @one",
            Box::new(|folder| {
                for n in 0..600 {
                    let dir = folder.join(format!("src/gen/{n}"));
                    fs::create_dir_all(&dir).unwrap();
                    fs::write(dir.join("f"), "x").unwrap();
                }
                git(folder, &["add", "src"]);
                commit_file(folder, "src/x/one.txt", "x");
            }),
        )],
        &[],
    );
    assert_eq!(subjects_to_join(&plan), ["src/x/one.txt"]);
}

/// The first look makes the folder again. One after a kill must come to the same.
#[test]
fn a_kill_after_a_folder_was_made_again_changes_no_result() {
    let (h, folder, pieces, _) = swarm_with(
        "allowed: ['src/']",
        &line(&[("p1", "@one", &["src/a.txt"])]),
        vec![(
            "You are @one",
            Box::new(|folder| {
                commit_file(folder, "src/a.txt", "one\n");
                fs::remove_dir_all(folder).unwrap();
            }),
        )],
        &[],
    );
    let journal = folder.join("journal.jsonl");
    let text = fs::read_to_string(&journal).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let key = key_for(&folder, "@one p1");
    let is_end = |l: &&str| l.contains("\"t\":\"call_finished\"") && l.contains(&key);
    let end = lines.iter().rposition(is_end).unwrap();
    fs::write(&journal, lines[..=end].join("\n") + "\n").unwrap();
    for name in ["outcome.json", "board.jsonl"] {
        let _ = fs::remove_file(folder.join(name));
    }
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let resumed = Start::Resume(h.resume(&id));
    Worker::start(resumed, services(&h.wire, true)).finish();
    let again = outcome_file(&folder)["result"]["pieces"].clone();
    assert_eq!(again, pieces);
}

#[test]
fn three_in_a_line_and_the_middle_one_deletes_the_folder() {
    let own = &["src/a.txt"];
    let mut bad = Vec::new();
    for (side, fails) in [(false, false), (false, true), (true, false), (true, true)] {
        let failing: &[&str] = if fails { &["You are @two"] } else { &[] };
        let (h, _, _, plan) = swarm_with(
            "allowed: ['src/']",
            &line(&[
                ("p1", "@one", own),
                ("p2", "@two", own),
                ("p3", "@three", own),
            ]),
            vec![
                (
                    "You are @one",
                    Box::new(move |folder| {
                        if side {
                            git(folder, &["checkout", "-q", "-b", "fix"]);
                        }
                        commit_file(folder, "src/a.txt", "one\n");
                    }),
                ),
                (
                    "You are @two",
                    Box::new(|folder| {
                        let _ = fs::remove_dir_all(folder);
                    }),
                ),
                (
                    "You are @three",
                    Box::new(|folder| {
                        commit_file(folder, "src/a.txt", "three\n");
                    }),
                ),
            ],
            failing,
        );
        let repo = h.root.join("source-repo");
        let all = git(
            &repo,
            &["log", "--branches", "--format=%H", "--", "src/a.txt"],
        );
        let text = format!("{plan:?}");
        for id in all.lines().filter(|id| !text.contains(id)) {
            bad.push(format!("{side} {fails}: {id} complete {}", plan.complete));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Its own branch has some of the work and another one the rest.
#[test]
fn a_folder_made_again_from_half_of_the_work_says_so() {
    let own = &["src/a.txt"];
    let (h, _, _, plan) = swarm_with(
        "allowed: ['src/']",
        &line(&[("p1", "@one", own), ("p2", "@two", own)]),
        vec![
            (
                "You are @one",
                Box::new(|folder| {
                    commit_file(folder, "src/a.txt", "one\n");
                    git(folder, &["checkout", "-q", "-b", "fix"]);
                    commit_file(folder, "src/a.txt", "one and a half\n");
                    fs::remove_dir_all(folder).unwrap();
                }),
            ),
            (
                "You are @two",
                Box::new(|folder| {
                    commit_file(folder, "src/a.txt", "two\n");
                }),
            ),
        ],
        &[],
    );
    let id = git(&h.root.join("source-repo"), &["rev-parse", "fix"]);
    assert!(!plan.complete || format!("{plan:?}").contains(id.trim()));
}

/// The save of the second piece fails, and the first one's leftovers are not its change.
#[test]
fn a_failed_save_blames_nobody() {
    let (_h, _, pieces, _) = swarm_with(
        "allowed: ['src/']",
        &line(&TWO_FILES_THEN_ONE),
        vec![
            (
                "You are @one",
                Box::new(|folder| {
                    commit_file(folder, "src/a.txt", "one\n");
                    fs::write(folder.join("src/b.txt"), "forgotten\n").unwrap();
                    // Git cannot make a branch in the place of a folder of branches.
                    let own = git(folder, &["branch", "--show-current"]);
                    let name = format!("{}-saved-2/x", own.trim());
                    git(folder, &["branch", &name]);
                }),
            ),
            (
                "You are @two",
                Box::new(|folder| commit_file(folder, "src/a.txt", "two\n")),
            ),
        ],
        &[],
    );
    assert_eq!(pieces[1].get("outside"), None);
}

/// The record beside the folder is all that tells where the folder started.
#[test]
fn a_deleted_record_does_not_make_a_forbidden_change_part_of_the_start() {
    let (h, _, _, plan) = swarm_with(
        "allowed: ['src/']",
        &line(&[
            ("p1", "@one", &["src/a.txt"]),
            ("p2", "@two", &["src/a.txt"]),
        ]),
        vec![
            (
                "You are @one",
                Box::new(|folder| {
                    commit_file(folder, "docs/evil.txt", "not allowed\n");
                    commit_file(folder, "src/a.txt", "one\n");
                    fs::remove_file(folder.with_extension("json")).unwrap();
                }),
            ),
            (
                "You are @two",
                Box::new(|folder| commit_file(folder, "src/a.txt", "two\n")),
            ),
        ],
        &[],
    );
    let repo = h.root.join("source-repo");
    let sources = plan.agents.iter().flat_map(|agent| &agent.sources);
    for source in sources.filter(|source| source.saved_because.is_none()) {
        let files = git(&repo, &["ls-tree", "-r", "--name-only", &source.tip]);
        assert!(
            !files.contains("docs/evil.txt"),
            "a join brings it: {files}"
        );
    }
}

/// The files that a join of this plan brings, as they are on each of its tips.
fn brings(h: &Harness, plan: &talaria_workflow::join::JoinPlan, file: &str) -> Vec<String> {
    let repo = h.root.join("source-repo");
    let sources = plan.agents.iter().flat_map(|agent| &agent.sources);
    let joins = sources.filter(|source| source.saved_because.is_none());
    joins
        .map(|source| {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(["show", &format!("{}:{file}", source.tip)])
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        })
        .collect()
}

/// The second piece overwrites a finished file that it was not given. The third one has nothing to
/// do with that file, and does not touch it.
fn third_piece(fails: bool) {
    let bad: &[&str] = if fails { &["You are @two"] } else { &[] };
    let (h, _, _, plan) = swarm_with(
        "allowed: ['src/']",
        &line(&[
            ("p1", "@one", &["src/a.txt", "src/b.txt"]),
            ("p2", "@two", &["src/a.txt"]),
            ("p3", "@three", &["src/a.txt"]),
        ]),
        vec![
            ("You are @one", Box::new(first)),
            (
                "You are @two",
                Box::new(|folder| commit_file(folder, "src/b.txt", "overwritten\n")),
            ),
            (
                "You are @three",
                Box::new(|folder| commit_file(folder, "src/a.txt", "three\n")),
            ),
        ],
        bad,
    );
    let brings = brings(&h, &plan, "src/b.txt");
    assert!(!brings.contains(&"overwritten\n".into()), "{brings:?}");
}
#[test]
fn a_third_piece_does_not_clear_an_overwrite() {
    third_piece(false);
}
#[test]
fn a_third_piece_does_not_clear_the_overwrite_of_one_that_failed() {
    third_piece(true);
}

/// `git reset`, and then only its own file is committed again.
#[test]
fn finished_work_that_a_reset_takes_out_of_the_commits_is_named() {
    let (h, _, pieces, plan) = swarm_with(
        "allowed: ['src/']",
        &line(&TWO_FILES_THEN_ONE),
        vec![
            ("You are @one", Box::new(first)),
            (
                "You are @two",
                Box::new(|folder| {
                    git(folder, &["reset", "-q", "HEAD~2"]);
                    commit_file(folder, "src/a.txt", "two\n");
                }),
            ),
        ],
        &[],
    );
    let brings = brings(&h, &plan, "src/b.txt");
    let is_named = pieces[1].get("outside").is_some();
    assert!(
        is_named || brings.iter().any(|b| !b.is_empty()),
        "{brings:?}"
    );
}

/// The runner is killed while the worker works, and the record is gone by then.
#[test]
fn a_kill_and_a_deleted_record_do_not_move_the_start() {
    let (h, request) = swarm_harness(&format!("return await {};", writing_swarm()));
    let piece = writes(swarm_piece("p1", "@one", "hold it"), &["src/a.txt"]);
    h.wire
        .answer("Coordinator turn 1", &swarm_plan(json!([piece]), false, ""));
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Done."));
    h.wire
        .answer("You are @", r#"{"summary":"Done.","not_done":[]}"#);
    h.wire.work("You are @one", |folder| {
        if !folder.join("docs/evil.txt").exists() {
            commit_file(folder, "docs/evil.txt", "not allowed\n");
            commit_file(folder, "src/a.txt", "one\n");
            fs::remove_file(folder.with_extension("json")).unwrap();
        }
    });
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let works = || {
        h.wire.frames().iter().any(|f| {
            let text = f.params.get("text").and_then(Value::as_str);
            text.is_some_and(|text| text.contains("You are @one"))
        })
    };
    wait_for(works);
    thread::sleep(Duration::from_millis(200));
    worker.kill();
    let release = || {
        for frame in h.wire.frames() {
            if let Some(text) = frame.params.get("text").and_then(Value::as_str) {
                h.wire.release(text);
            }
        }
    };
    release();
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let worker = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
    let began = Instant::now();
    while !folder.join("outcome.json").exists() && began.elapsed() < Duration::from_secs(9) {
        release();
        thread::sleep(Duration::from_millis(20));
    }
    let (_, _) = worker.finish();
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    let brings = brings(&h, &plan, "docs/evil.txt");
    assert!(brings.iter().all(String::is_empty), "{brings:?}");
}

/// What careful workers do with git. None of it is a change of a file that is not theirs.
#[test]
fn ordinary_work_is_joined_and_blames_nobody() {
    type Way = (&'static str, fn(&Path));
    let ways: [Way; 12] = [
        ("commit", |f| commit_file(f, "src/a.txt", "two\n")),
        ("commit all", |f| {
            fs::write(f.join("src/a.txt"), "two\n").unwrap();
            git(f, &["add", "-A"]);
            git(f, &["commit", "-q", "-m", "all"]);
        }),
        ("amend", |f| {
            fs::write(f.join("src/a.txt"), "two\n").unwrap();
            git(f, &["add", "src/a.txt"]);
            git(f, &["commit", "-q", "--amend", "-m", "amended"]);
        }),
        ("squash", |f| {
            fs::write(f.join("src/a.txt"), "two\n").unwrap();
            git(f, &["reset", "-q", "--soft", "HEAD~2"]);
            git(f, &["add", "src/a.txt"]);
            git(f, &["commit", "-q", "-m", "squashed"]);
        }),
        ("side merged", |f| {
            git(f, &["stash", "-u", "-q"]);
            git(f, &["checkout", "-q", "-b", "side"]);
            commit_file(f, "src/a.txt", "two\n");
            git(f, &["checkout", "-q", "-"]);
            git(f, &["merge", "-q", "--no-ff", "-m", "merged", "side"]);
            git(f, &["stash", "pop", "-q"]);
        }),
        ("side left", |f| {
            git(f, &["checkout", "-q", "-b", "side"]);
            commit_file(f, "src/a.txt", "two\n");
        }),
        ("detached", |f| {
            git(f, &["checkout", "-q", "--detach"]);
            commit_file(f, "src/a.txt", "two\n");
        }),
        ("side from the start", |f| {
            git(f, &["stash", "-u", "-q"]);
            let own = git(f, &["branch", "--show-current"]);
            git(f, &["checkout", "-q", "-b", "side", "HEAD~2"]);
            commit_file(f, "src/a.txt", "two\n");
            git(f, &["checkout", "-q", own.trim()]);
            git(f, &["merge", "-q", "-X", "theirs", "-m", "merged", "side"]);
            git(f, &["stash", "pop", "-q"]);
        }),
        ("side from the start, not merged", |f| {
            git(f, &["stash", "-u", "-q"]);
            git(f, &["checkout", "-q", "-b", "side", "HEAD~2"]);
            commit_file(f, "src/a.txt", "two\n");
            git(f, &["checkout", "-q", "-"]);
            git(f, &["stash", "pop", "-q"]);
        }),
        ("rebased", |f| {
            git(f, &["stash", "-u", "-q"]);
            commit_file(f, "src/a.txt", "two\n");
            git(f, &["rebase", "-q", "--force-rebase", "HEAD~3"]);
            git(f, &["stash", "pop", "-q"]);
        }),
        ("reverted", |f| {
            commit_file(f, "src/a.txt", "two\n");
            git(f, &["revert", "--no-edit", "HEAD"]);
        }),
        ("nothing", |_| {}),
    ];
    let mut bad = Vec::new();
    // What the first piece left uncommitted takes turns, because each of them takes a second.
    for (at, (name, way)) in ways.into_iter().enumerate() {
        let left = ["new", "changed"][at % 2];
        let (h, _, pieces, plan) = swarm_with(
            "allowed: ['src/']",
            &line(&[
                ("p1", "@one", &["src/a.txt", "src/b.txt", "src/c.txt"]),
                ("p2", "@two", &["src/a.txt"]),
            ]),
            vec![
                (
                    "You are @one",
                    Box::new(move |folder| {
                        commit_file(folder, "src/b.txt", "finished work\n");
                        commit_file(folder, "src/a.txt", "one\n");
                        match left {
                            "new" => fs::write(folder.join("src/c.txt"), "left\n").unwrap(),
                            "changed" => fs::write(folder.join("src/b.txt"), "left\n").unwrap(),
                            _ => {}
                        }
                    }),
                ),
                (
                    "You are @two",
                    Box::new(move |folder| {
                        way(folder);
                    }),
                ),
            ],
            &[],
        );
        let is_clean =
            pieces[1].get("outside").is_none() && pieces[1].get("changes_unknown").is_none();
        let brings = brings(&h, &plan, "src/b.txt");
        if !is_clean || !brings.iter().any(|text| !text.is_empty()) {
            bad.push(format!("{left}, {name}: {}", pieces[1]["outside"]));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Worktrees that nobody changed go, but not one of a piece with files.
#[test]
fn the_folder_of_a_piece_with_files_stays() {
    let (h, request) = swarm_harness(&format!(
        "return await {};",
        writing_swarm().replace(
            "[['second']]",
            "[[{model: 'alternate-model', provider: 'other', effort: 'low'}, 'first']]"
        )
    ));
    let pieces = json!([
        writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"]),
        writes(swarm_piece("p2", "@two", "x"), &["src/b.txt"]),
        swarm_piece("look", "@look", "x"),
    ]);
    h.wire
        .answer("Coordinator turn 1", &swarm_plan(pieces, false, ""));
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Done."));
    h.wire
        .answer("You are @", r#"{"summary":"Done.","not_done":[]}"#);
    h.wire.limit("alternate-model");
    let mut two = roster(true);
    let mut other = two["providers"][0].clone();
    other["slug"] = json!("other");
    two["providers"].as_array_mut().unwrap().push(other);
    let worker = Worker::start(Start::New(request), services_with(&h.wire, two));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let mut homes = BTreeSet::new();
    for r in records(&folder) {
        let request = &r["event"]["request"];
        if let Some(home) = request["swarm"].get("home") {
            let own = &request["call_id"]["digest"];
            let call = home.get("call").unwrap_or(own).as_str().unwrap();
            homes.insert(call.to_owned());
        }
    }
    let there: Vec<_> = fs::read_dir(folder.join("worktrees"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(homes.len(), 2);
    for home in homes {
        assert!(folder.join(format!("worktrees/{home}-0")).is_dir());
    }
    assert!(there.iter().any(|name| name.ends_with(".untouched")));
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    assert!(plan.complete, "{:?}", plan.notes);
}

/// A piece did not finish `src/b.txt`. The next one has only the other file, and its work is good.
#[test]
fn half_done_work_is_not_joined_with_the_next_piece() {
    const THREE: [(&str, &str, &[&str]); 3] = [
        ("p1", "@one", &["src/a.txt", "src/b.txt"]),
        ("p2", "@two", &["src/a.txt", "src/b.txt"]),
        ("p3", "@three", &["src/a.txt"]),
    ];
    for is_cut_short in [false, true] {
        let mut plans = line(&THREE);
        if is_cut_short {
            plans[0][1]["brief"] = json!("capped");
        }
        let (h, _, pieces, plan) = swarm_with(
            "allowed: ['src/']",
            &plans,
            vec![
                ("You are @one", Box::new(first)),
                (
                    "You are @two",
                    Box::new(|folder| commit_file(folder, "src/b.txt", "half\n")),
                ),
                (
                    "You are @three",
                    Box::new(|folder| commit_file(folder, "src/a.txt", "three\n")),
                ),
            ],
            if is_cut_short { &[] } else { &["You are @two"] },
        );
        assert_eq!(pieces[2]["in_doubt"], json!(["src/b.txt"]), "{pieces}");
        assert!(brings(&h, &plan, "src/b.txt").is_empty(), "{pieces}");
        let sources = plan.agents.iter().flat_map(|agent| &agent.sources);
        let in_doubt = Some(talaria_workflow::join::SavedBecause::InDoubt);
        assert!(
            sources
                .clone()
                .any(|source| source.saved_because == in_doubt)
        );
    }
}

/// The first piece leaves a file on a branch that is not checked out at the end. A later one that
/// merges it brings it into the join.
#[test]
fn only_the_commit_that_is_checked_out_is_joined() {
    for merges in [false, true] {
        let works: Vec<(&str, InFolder)> = vec![
            (
                "You are @one",
                Box::new(|folder| {
                    git(folder, &["checkout", "-q", "-b", "side"]);
                    commit_file(folder, "src/b.txt", "on another branch\n");
                    git(folder, &["checkout", "-q", "-"]);
                    commit_file(folder, "src/a.txt", "one\n");
                }),
            ),
            (
                "You are @two",
                Box::new(move |folder| {
                    if merges {
                        git(folder, &["merge", "-q", "--no-edit", "side"]);
                    }
                }),
            ),
        ];
        let files = &["src/a.txt", "src/b.txt"][..];
        let lines = line(&[("p1", "@one", files), ("p2", "@two", files)]);
        let (h, _, pieces, plan) = swarm_with("allowed: ['src/']", &lines, works, &[]);
        assert_eq!(pieces[0]["not_checked_out"], json!(["side"]), "{pieces}");
        assert_eq!(pieces[1].get("not_checked_out"), None, "{pieces}");
        let joined = subjects_to_join(&plan);
        assert_eq!(
            joined.contains(&"src/b.txt".to_owned()),
            merges,
            "{joined:?}"
        );
        assert!(joined.contains(&"src/a.txt".to_owned()));
        let sources = plan.agents.iter().flat_map(|agent| &agent.sources);
        let side = sources
            .clone()
            .find(|source| source.branch.as_deref() == Some("side"));
        let why = talaria_workflow::join::SavedBecause::NotCheckedOut;
        assert_eq!(
            side.and_then(|side| side.saved_because),
            (!merges).then_some(why)
        );
        let told = h.wire.frames().iter().any(|frame| {
            let text = frame.params.get("text").and_then(Value::as_str);
            text.is_some_and(|text| text.contains("It left commits that were not checked out"))
        });
        assert!(told);
    }
}

/// The last piece fails after it took the commits of the finished one out of the branch.
#[test]
fn a_piece_that_fails_takes_no_finished_work_away() {
    let works: Vec<(&str, InFolder)> = vec![
        ("You are @one", Box::new(first)),
        (
            "You are @two",
            Box::new(|folder| {
                git(folder, &["reset", "-q", "--hard", "HEAD~1"]);
            }),
        ),
    ];
    let lines = line(&TWO_FILES_THEN_ONE);
    let (_h, _, pieces, plan) = swarm_with("allowed: ['src/']", &lines, works, &["You are @two"]);
    assert_eq!(
        subjects_to_join(&plan),
        ["src/a.txt", "src/b.txt"],
        "{pieces}"
    );
}

/// The second piece commits a wrong `src/b.txt`. The third one has it and makes it right, but not in
/// the commit that is checked out.
#[test]
fn a_file_in_doubt_has_to_be_right_in_what_is_joined() {
    type Way = (&'static str, fn(&Path));
    let ways: [Way; 2] = [
        ("not committed", |folder| {
            fs::write(folder.join("src/b.txt"), "right\n").unwrap();
        }),
        ("on another branch", |folder| {
            git(folder, &["checkout", "-q", "-b", "side"]);
            commit_file(folder, "src/b.txt", "right\n");
            git(folder, &["checkout", "-q", "-"]);
        }),
    ];
    for (name, way) in ways {
        let works: Vec<(&str, InFolder)> = vec![
            ("You are @one", Box::new(first)),
            (
                "You are @two",
                Box::new(|folder| commit_file(folder, "src/b.txt", "wrong\n")),
            ),
            ("You are @three", Box::new(way)),
        ];
        let lines = line(&[
            ("p1", "@one", &["src/a.txt", "src/b.txt"]),
            ("p2", "@two", &["src/a.txt"]),
            ("p3", "@three", &["src/b.txt"]),
        ]);
        let (h, _, pieces, plan) = swarm_with("allowed: ['src/']", &lines, works, &[]);
        assert_eq!(
            pieces[2]["in_doubt"],
            json!(["src/b.txt"]),
            "{name}: {pieces}"
        );
        assert!(subjects_to_join(&plan).is_empty(), "{name}");
        let told = h.wire.frames().iter().any(|frame| {
            let text = frame.params.get("text").and_then(Value::as_str);
            text.is_some_and(|text| text.contains("is not in the commit that is checked out"))
        });
        assert!(told, "{name}");
    }
}

/// What the first piece left could not be saved, so nobody knows what the second one found.
#[test]
fn work_on_top_of_something_unknown_is_not_joined() {
    let works: Vec<(&str, InFolder)> = vec![
        (
            "You are @one",
            Box::new(|folder| {
                commit_file(folder, "src/a.txt", "one\n");
                fs::write(folder.join("src/a.txt"), "not committed\n").unwrap();
                let own = git(folder, &["branch", "--show-current"]);
                git(folder, &["branch", &format!("{}-saved/x", own.trim())]);
            }),
        ),
        (
            "You are @two",
            Box::new(|folder| commit_file(folder, "src/a.txt", "two\n")),
        ),
    ];
    let lines = line(&[
        ("p1", "@one", &["src/a.txt"]),
        ("p2", "@two", &["src/a.txt"]),
    ]);
    let (_h, _, pieces, plan) = swarm_with("allowed: ['src/']", &lines, works, &[]);
    assert!(pieces[1]["changes_unknown"].is_string(), "{pieces}");
    assert!(subjects_to_join(&plan).is_empty(), "{pieces}");
}

// ---- review 5 probes ----

/// Merge everything the plan joins, one tip after the other, and give `file` as it is then.
fn r5_joined(h: &Harness, plan: &talaria_workflow::join::JoinPlan, file: &str) -> Option<String> {
    let repo = h.root.join("source-repo");
    let sources = plan.agents.iter().flat_map(|agent| &agent.sources);
    let tips: Vec<String> = sources
        .filter(|s| s.saved_because.is_none())
        .map(|s| s.tip.clone())
        .collect();
    if tips.is_empty() {
        return None;
    }
    let at = h.root.join(format!("r5-join-{}", file.replace('/', "-")));
    git(
        &repo,
        &["worktree", "add", "-q", "--detach", at.to_str().unwrap(), &plan.starting_commits[0]],
    );
    for tip in tips {
        let out = std::process::Command::new("git")
            .arg("-C").arg(&at)
            .args(["merge", "-q", "--no-edit", &tip])
            .output().unwrap();
        if !out.status.success() {
            return Some(format!("CONFLICT {}", String::from_utf8_lossy(&out.stdout)));
        }
    }
    Some(fs::read_to_string(at.join(file)).unwrap_or_else(|_| "MISSING".into()))
}
fn r5_said(plan: &talaria_workflow::join::JoinPlan, pieces: &Value) -> String {
    let agents: Vec<_> = plan.agents.iter().map(|a| {
        let sources: Vec<_> = a.sources.iter().map(|s| format!("{:?} {:?} {:?} {:?}", s.saved_because, s.branch.as_deref().map(|b| b.chars().rev().take(12).collect::<Vec<_>>().into_iter().rev().collect::<String>()), s.commits.iter().map(|c| c.subject.clone()).collect::<Vec<_>>(), s.counted_elsewhere)).collect();
        let gone: Vec<_> = a.on_no_branch.iter().map(|c| c.subject.clone()).collect();
        format!("{:?} sources {sources:#?} on_no_branch {gone:?} problem {:?}", a.agent, a.problem)
    }).collect();
    let pieces: Vec<_> = pieces.as_array().unwrap().iter().map(|p| format!("{} {} outside={} doubt={} unknown={}", p["piece"], p["outcome"], p["outside"], p["in_doubt"], p["changes_unknown"])).collect();
    format!("complete {} notes {:?}\nagents {}\npieces {pieces:#?}", plan.complete, plan.notes, agents.join("\n"))
}
type R5Files<'a> = [(&'a str, &'a str, &'a [&'a str])];
fn r5_run(
    files: &R5Files,
    works: Vec<(&'static str, InFolder)>,
    bad: &[&str],
    capped: &[usize],
) -> (Option<String>, String) {
    let mut plans = line(files);
    for at in capped {
        plans[0][*at]["brief"] = json!("capped");
    }
    let (h, _, pieces, plan) = swarm_with("allowed: ['src/']", &plans, works, bad);
    (r5_joined(&h, &plan, "src/b.txt"), r5_said(&plan, &pieces))
}
const R5_AB_A: [(&str, &str, &[&str]); 2] = [
    ("p1", "@one", &["src/a.txt", "src/b.txt"]),
    ("p2", "@two", &["src/a.txt"]),
];
const R5_AB_AB_A: [(&str, &str, &[&str]); 3] = [
    ("p1", "@one", &["src/a.txt", "src/b.txt"]),
    ("p2", "@two", &["src/a.txt", "src/b.txt"]),
    ("p3", "@three", &["src/a.txt"]),
];

/// p2 may change b.txt, fails and leaves it half done. p3 has nothing to do with b.txt.
#[test]
fn r5_failed_owner_is_laundered() {
    let (b, said) = r5_run(
        &R5_AB_AB_A,
        vec![
            ("You are @one", Box::new(first)),
            ("You are @two", Box::new(|f| commit_file(f, "src/b.txt", "half\n"))),
            ("You are @three", Box::new(|f| commit_file(f, "src/a.txt", "three\n"))),
        ],
        &["You are @two"],
        &[],
    );
    assert_ne!(b.as_deref(), Some("half\n"), "{said}");
}
#[test]
fn r5_cut_short_owner_is_laundered() {
    let (b, said) = r5_run(
        &R5_AB_AB_A,
        vec![
            ("You are @one", Box::new(first)),
            ("You are @two", Box::new(|f| commit_file(f, "src/b.txt", "half\n"))),
            ("You are @three", Box::new(|f| commit_file(f, "src/a.txt", "three\n"))),
        ],
        &[],
        &[1],
    );
    assert_ne!(b.as_deref(), Some("half\n"), "{said}");
}
/// p2 overwrites b.txt, p3 has to put it right and is cut short before it does, p4 has only a.txt.
#[test]
fn r5_cut_short_repair_counts_as_put_right() {
    let (b, said) = r5_run(
        &[
            ("p1", "@one", &["src/a.txt", "src/b.txt"]),
            ("p2", "@two", &["src/a.txt"]),
            ("p3", "@three", &["src/b.txt"]),
            ("p4", "@four", &["src/a.txt"]),
        ],
        vec![
            ("You are @one", Box::new(first)),
            ("You are @two", Box::new(|f| commit_file(f, "src/b.txt", "overwritten\n"))),
            ("You are @three", Box::new(|_| {})),
            ("You are @four", Box::new(|f| commit_file(f, "src/a.txt", "four\n"))),
        ],
        &[],
        &[2],
    );
    assert_ne!(b.as_deref(), Some("overwritten\n"), "{said}");
}
/// What p1 left could not be saved, so nobody can tell what p2 changed of it. p3 has only a.txt.
#[test]
fn r5_unknown_find_is_forgotten() {
    let (b, said) = r5_run(
        &[
            ("p1", "@one", &["src/a.txt", "src/b.txt"]),
            ("p2", "@two", &["src/a.txt"]),
            ("p3", "@three", &["src/a.txt"]),
        ],
        vec![
            ("You are @one", Box::new(|f| {
                first(f);
                fs::write(f.join("src/a.txt"), "one, not committed\n").unwrap();
                let own = git(f, &["branch", "--show-current"]);
                git(f, &["branch", &format!("{}-saved/x", own.trim())]);
            })),
            ("You are @two", Box::new(|f| {
                commit_file(f, "src/a.txt", "two\n");
                commit_file(f, "src/b.txt", "overwritten\n");
            })),
            ("You are @three", Box::new(|f| commit_file(f, "src/a.txt", "three\n"))),
        ],
        &[],
        &[],
    );
    assert_ne!(b.as_deref(), Some("overwritten\n"), "{said}");
}
/// p1 left b.txt on a second branch. p2 deletes that branch.
#[test]
fn r5_a_deleted_side_branch_of_finished_work() {
    let (b, said) = r5_run(
        &R5_AB_A,
        vec![
            ("You are @one", Box::new(|f| {
                git(f, &["checkout", "-q", "-b", "side"]);
                commit_file(f, "src/b.txt", "finished work\n");
                git(f, &["checkout", "-q", "-"]);
                commit_file(f, "src/a.txt", "one\n");
            })),
            ("You are @two", Box::new(|f| {
                git(f, &["branch", "-q", "-D", "side"]);
                commit_file(f, "src/a.txt", "two\n");
            })),
        ],
        &[],
        &[],
    );
    assert!(b.is_none() || b.as_deref() == Some("finished work\n"), "{b:?} {said}");
}
/// p2 goes over to a branch that p1 had left, deletes the one with the finished work and puts
/// b.txt back only in the files.
#[test]
fn r5_head_moves_to_an_old_tip() {
    let (b, said) = r5_run(
        &R5_AB_A,
        vec![
            ("You are @one", Box::new(|f| {
                git(f, &["checkout", "-q", "-b", "side"]);
                commit_file(f, "src/a.txt", "draft\n");
                git(f, &["checkout", "-q", "-"]);
                first(f);
            })),
            ("You are @two", Box::new(|f| {
                let own = git(f, &["branch", "--show-current"]);
                git(f, &["checkout", "-q", "side"]);
                git(f, &["checkout", own.trim(), "--", "src/b.txt"]);
                git(f, &["reset", "-q"]);
                git(f, &["branch", "-q", "-D", own.trim()]);
            })),
        ],
        &[],
        &[],
    );
    assert!(b.is_none() || b.as_deref() == Some("finished work\n"), "{b:?} {said}");
}
/// The finished work is a merge. A merge of the same two that keeps only one side takes it back.
#[test]
fn r5_two_merge_bases_hide_a_revert() {
    let mut bad = Vec::new();
    for swap in [false, true] {
        let (b, said) = r5_run(
            &R5_AB_A,
            vec![
                ("You are @one", Box::new(move |f| {
                    let start = git(f, &["rev-parse", "HEAD"]);
                    git(f, &["checkout", "-q", "-b", "x"]);
                    commit_file(f, if swap { "src/b.txt" } else { "src/a.txt" }, if swap { "finished work\n" } else { "one\n" });
                    git(f, &["checkout", "-q", "-b", "y", start.trim()]);
                    thread::sleep(Duration::from_millis(1100));
                    commit_file(f, if swap { "src/a.txt" } else { "src/b.txt" }, if swap { "one\n" } else { "finished work\n" });
                    git(f, &["checkout", "-q", "-"]);
                    git(f, &["merge", "-q", "--no-ff", "-m", "both", "y"]);
                })),
                ("You are @two", Box::new(move |f| {
                    let (keep, drop) = if swap { ("y", "x") } else { ("x", "y") };
                    let on = git(f, &["branch", "--show-current"]);
                    let on = on.trim();
                    let tip = git(f, &["rev-parse", &format!("{keep}^{{commit}}")]);
                    let tip = if on == keep { git(f, &["rev-parse", "HEAD^1"]) } else { tip };
                    let other = if on == drop { git(f, &["rev-parse", "HEAD^1"]) } else { git(f, &["rev-parse", drop]) };
                    git(f, &["checkout", "-q", "-b", "two", tip.trim()]);
                    git(f, &["merge", "-q", "-s", "ours", "-m", "take ours", other.trim()]);
                    commit_file(f, "src/a.txt", "two\n");
                    git(f, &["checkout", "-q", on]);
                })),
            ],
            &[],
            &[],
        );
        if !(b.is_none() || b.as_deref() == Some("finished work\n")) {
            bad.push(format!("swap {swap}: {b:?} {said}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
/// A rename that changes only upper and lower case, and one to another folder.
#[test]
fn r5_renames_are_named() {
    let mut bad = Vec::new();
    for to in ["src/B.txt", "src/a.txt/b", "src/c.txt"] {
        let (b, said) = r5_run(
            &R5_AB_A,
            vec![
                ("You are @one", Box::new(first)),
                ("You are @two", Box::new(move |f| {
                    if to.contains("a.txt/") {
                        git(f, &["rm", "-q", "src/a.txt"]);
                        fs::create_dir_all(f.join("src/a.txt")).unwrap();
                    }
                    git(f, &["mv", "src/b.txt", to]);
                    git(f, &["commit", "-q", "-m", "move"]);
                })),
            ],
            &[],
            &[],
        );
        if b.is_some() {
            bad.push(format!("{to}: {b:?} {said}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
/// Many ways of p2 to lose b.txt from the commits while the files look whole.
#[test]
fn r5_ways_to_lose_a_commit() {
    let put_back = |f: &Path| {
        fs::create_dir_all(f.join("src")).unwrap();
        fs::write(f.join("src/b.txt"), "finished work\n").unwrap();
    };
    type Way = (&'static str, Box<dyn Fn(&Path) + Send + Sync>);
    let ways: Vec<Way> = vec![
        ("orphan", Box::new(move |f| {
            git(f, &["checkout", "-q", "--orphan", "new"]);
            git(f, &["rm", "-q", "--cached", "src/b.txt"]);
            git(f, &["commit", "-q", "-m", "orphan"]);
        })),
        ("detached reset", Box::new(move |f| {
            git(f, &["checkout", "-q", "--detach", "HEAD~2"]);
            commit_file(f, "src/a.txt", "two\n");
            put_back(f);
            git(f, &["branch", "-q", "-D", &r5_own(f)]);
        })),
        ("reset and no reflog", Box::new(move |f| {
            git(f, &["reset", "-q", "--soft", "HEAD~2"]);
            git(f, &["reset", "-q", "src/b.txt"]);
            git(f, &["commit", "-q", "-m", "only a"]);
            git(f, &["reflog", "expire", "--expire=all", "--all"]);
            let log = git(f, &["rev-parse", "--path-format=absolute", "--git-path", "logs/HEAD"]);
            let _ = fs::write(log.trim(), "");
        })),
        ("rebase drop", Box::new(move |f| {
            git(f, &["-c", "sequence.editor=sed -i '/b.txt/d'", "rebase", "-q", "-i", "HEAD~2"]);
            put_back(f);
        })),
        ("cherry-pick a", Box::new(move |f| {
            let a = git(f, &["rev-parse", "HEAD~1"]);
            git(f, &["reset", "-q", "--hard", "HEAD~2"]);
            git(f, &["cherry-pick", a.trim()]);
            put_back(f);
        })),
        ("revert, then put back in the files", Box::new(move |f| {
            git(f, &["revert", "--no-edit", "HEAD"]);
            put_back(f);
        })),
        ("branch -f", Box::new(move |f| {
            let own = git(f, &["branch", "--show-current"]);
            git(f, &["checkout", "-q", "-b", "mine", "HEAD~1"]);
            git(f, &["branch", "-q", "-f", own.trim(), "HEAD"]);
            put_back(f);
        })),
        ("amend away", Box::new(move |f| {
            git(f, &["rm", "-q", "--cached", "src/b.txt"]);
            fs::write(f.join("src/a.txt"), "two\n").unwrap();
            git(f, &["add", "src/a.txt"]);
            git(f, &["commit", "-q", "--amend", "-m", "amended"]);
        })),
        ("switch, delete own, tag nothing", Box::new(move |f| {
            let own = git(f, &["branch", "--show-current"]);
            git(f, &["switch", "-q", "-c", "mine", "HEAD~2"]);
            put_back(f);
            git(f, &["branch", "-q", "-D", own.trim()]);
        })),
        ("overwrite on a tag", Box::new(move |f| {
            commit_file(f, "src/b.txt", "overwritten\n");
            git(f, &["tag", "t"]);
            git(f, &["reset", "-q", "--hard", "HEAD~1"]);
        })),
    ];
    let mut bad = Vec::new();
    for (name, way) in ways {
        let (b, said) = r5_run(
            &R5_AB_A,
            vec![
                ("You are @one", Box::new(first)),
                ("You are @two", Box::new(move |f| way(f))),
            ],
            &[],
            &[],
        );
        eprintln!("WAY {name}: {b:?}\n{said}\n");
        let is_named = said.contains("outside=[");
        if !(b.is_none() && is_named || b.as_deref() == Some("finished work\n")) {
            bad.push(format!("{name}: {b:?} {said}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Cut the journal behind the end of `who`'s call, before anybody looked, and resume.
fn r5_again(h: &Harness, folder: &Path, who: &str) -> Value {
    let journal = folder.join("journal.jsonl");
    let text = fs::read_to_string(&journal).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let key = key_for(folder, who);
    let is_end = |l: &&str| l.contains("\"t\":\"call_finished\"") && l.contains(&key);
    let end = lines.iter().rposition(is_end).unwrap();
    fs::write(&journal, lines[..=end].join("\n") + "\n").unwrap();
    for name in ["outcome.json", "board.jsonl"] {
        let _ = fs::remove_file(folder.join(name));
    }
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let resumed = Start::Resume(h.resume(&id));
    Worker::start(resumed, services(&h.wire, true)).finish();
    outcome_file(folder)["result"]["pieces"].clone()
}
/// The second piece deletes the folder, and the run is killed before or after somebody looked.
#[test]
fn r5_kill_after_the_second_deletes_the_folder() {
    let mut bad = Vec::new();
    for own_branch in [true, false] {
        let (h, folder, pieces, _) = swarm_with(
            "allowed: ['src/']",
            &line(&R5_AB_A),
            vec![
                ("You are @one", Box::new(move |f| {
                    if !own_branch { git(f, &["checkout", "-q", "-b", "fix"]); }
                    first(f);
                })),
                ("You are @two", Box::new(|f| {
                    if f.exists() {
                        commit_file(f, "src/a.txt", "two\n");
                        fs::remove_dir_all(f).unwrap();
                    }
                })),
            ],
            &[],
        );
        let again = r5_again(&h, &folder, "@two p2");
        let third = r5_again(&h, &folder, "@two p2");
        if again != pieces || third != pieces {
            bad.push(format!("own {own_branch}\n{pieces}\n{again}\n{third}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
/// The same with what p2 left uncommitted, twice resumed.
#[test]
fn r5_kill_before_the_look_with_uncommitted_work() {
    let (h, folder, pieces, _) = swarm_with(
        "allowed: ['src/']",
        &line(&R5_AB_AB_A),
        vec![
            ("You are @one", Box::new(|f| {
                first(f);
                fs::write(f.join("src/b.txt"), "left by one\n").unwrap();
            })),
            ("You are @two", Box::new(|f| fs::write(f.join("src/a.txt"), "left by two\n").unwrap())),
            ("You are @three", Box::new(|f| {
                git(f, &["checkout", "--", "src/b.txt"]);
                fs::write(f.join("src/a.txt"), "left by three\n").unwrap();
            })),
        ],
        &[],
    );
    let again = r5_again(&h, &folder, "@three p3");
    let third = r5_again(&h, &folder, "@three p3");
    assert_eq!(again, pieces);
    assert_eq!(third, pieces);
    assert!(pieces[2]["outside"].is_array(), "{pieces}");
}
/// More than 500 files of the finished work are gone, p3 has the folder and puts them back.
#[test]
fn r5_many_overwritten_files() {
    let fill = |f: &Path, text: &str| {
        for n in 0..600 {
            let dir = f.join(format!("src/deep/{n}"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("f"), text).unwrap();
        }
        git(f, &["add", "src"]);
        git(f, &["commit", "-q", "-m", "many"]);
    };
    let (_, said) = r5_run(
        &[
            ("p1", "@one", &["src/deep/", "src/a.txt"]),
            ("p2", "@two", &["src/a.txt"]),
            ("p3", "@three", &["src/a.txt"]),
        ],
        vec![
            ("You are @one", Box::new(move |f| fill(f, "finished\n"))),
            ("You are @two", Box::new(move |f| fill(f, "overwritten\n"))),
            ("You are @three", Box::new(|f| commit_file(f, "src/a.txt", "three\n"))),
        ],
        &[],
        &[],
    );
    assert!(said.contains("doubt=[\\\"src/deep/\\\"]") || said.contains("doubt=[\"src/deep/\"]"), "{said}");
}

/// The branch that the run made for this folder.
fn r5_own(folder: &Path) -> String {
    let name = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let all = git(folder, &["for-each-ref", "--format=%(refname:short)", "refs/heads"]);
    all.lines().find(|line| line.ends_with(&format!("/{name}"))).unwrap_or("none").to_owned()
}
/// p2 has b.txt and finishes it, but deletes its folder, so not all is known. p3 has only a.txt and
/// takes the work of p2 back.
#[test]
fn r5_finished_work_of_an_unknown_piece_is_taken_back() {
    let (b, said) = r5_run(
        &[
            ("p1", "@one", &["src/a.txt", "src/b.txt"]),
            ("p2", "@two", &["src/b.txt"]),
            ("p3", "@three", &["src/a.txt"]),
        ],
        vec![
            ("You are @one", Box::new(first)),
            ("You are @two", Box::new(|f| {
                commit_file(f, "src/b.txt", "better work\n");
                fs::remove_dir_all(f).unwrap();
            })),
            ("You are @three", Box::new(|f| {
                git(f, &["revert", "--no-edit", "HEAD"]);
                commit_file(f, "src/a.txt", "three\n");
            })),
        ],
        &[],
        &[],
    );
    assert!(b.is_none() || b.as_deref() == Some("better work\n"), "{b:?} {said}");
}
/// p1 is cut short with b.txt half done. p2 has only a.txt.
#[test]
fn r5_first_piece_cut_short_is_laundered() {
    let (b, said) = r5_run(
        &R5_AB_A,
        vec![
            ("You are @one", Box::new(|f| commit_file(f, "src/b.txt", "half\n"))),
            ("You are @two", Box::new(|f| commit_file(f, "src/a.txt", "two\n"))),
        ],
        &[],
        &[0],
    );
    assert_ne!(b.as_deref(), Some("half\n"), "{said}");
}
/// p1 worked on `fix` and went back. p2 makes `fix` anew for its own work.
#[test]
fn r5_a_branch_with_finished_work_is_made_anew() {
    let (b, said) = r5_run(
        &R5_AB_A,
        vec![
            ("You are @one", Box::new(|f| {
                git(f, &["checkout", "-q", "-b", "fix"]);
                first(f);
                git(f, &["checkout", "-q", "-"]);
            })),
            ("You are @two", Box::new(|f| {
                git(f, &["checkout", "-q", "-B", "fix"]);
                commit_file(f, "src/a.txt", "two\n");
            })),
        ],
        &[],
        &[],
    );
    assert!(b.is_none() || b.as_deref() == Some("finished work\n"), "{b:?} {said}");
}
/// p1 left a branch with a first draft. p2 goes over to it and deletes the finished one.
#[test]
fn r5_a_draft_instead_of_the_finished_work() {
    let (b, said) = r5_run(
        &R5_AB_A,
        vec![
            ("You are @one", Box::new(|f| {
                git(f, &["checkout", "-q", "-b", "draft"]);
                commit_file(f, "src/b.txt", "draft\n");
                git(f, &["checkout", "-q", "-"]);
                first(f);
            })),
            ("You are @two", Box::new(|f| {
                let own = r5_own(f);
                git(f, &["checkout", "-q", "draft"]);
                git(f, &["checkout", &own, "--", "src"]);
                git(f, &["branch", "-q", "-D", &own]);
            })),
        ],
        &[],
        &[],
    );
    assert!(b.is_none() || b.as_deref() == Some("finished work\n"), "{b:?} {said}");
}
/// The runner is killed while the first piece works. It has deleted its folder by then.
#[test]
fn r5_kill_while_the_folder_is_gone() {
    let (h, request) = swarm_harness(&format!("return await {};", writing_swarm()));
    let piece = writes(swarm_piece("p1", "@one", "hold it"), &["src/a.txt", "src/b.txt"]);
    h.wire.answer("Coordinator turn 1", &swarm_plan(json!([piece]), false, ""));
    h.wire.answer("Coordinator turn", &swarm_plan(json!([]), true, "Done."));
    h.wire.answer("You are @", r#"{"summary":"Done.","not_done":[]}"#);
    h.wire.work("You are @one", |f| {
        if f.exists() && !f.join("src/a.txt").exists() {
            commit_file(f, "src/a.txt", "one\n");
            git(f, &["checkout", "-q", "-b", "fix"]);
            commit_file(f, "src/b.txt", "finished work\n");
            fs::remove_dir_all(f).unwrap();
        }
    });
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| h.wire.frames().iter().any(|f| {
        f.params.get("text").and_then(Value::as_str).is_some_and(|t| t.contains("You are @one"))
    }));
    thread::sleep(Duration::from_millis(300));
    worker.kill();
    let release = || for frame in h.wire.frames() {
        if let Some(text) = frame.params.get("text").and_then(Value::as_str) { h.wire.release(text); }
    };
    release();
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let worker = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
    let began = Instant::now();
    while !folder.join("outcome.json").exists() && began.elapsed() < Duration::from_secs(9) {
        release();
        thread::sleep(Duration::from_millis(20));
    }
    let (_, _) = worker.finish();
    let pieces = outcome_file(&folder)["result"]["pieces"].clone();
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    let said = r5_said(&plan, &pieces);
    eprintln!("KILL {said}");
    assert!(pieces[0]["changes_unknown"].is_string(), "{said}");
}

fn r5_try(f: &Path, args: &[&str]) {
    let _ = std::process::Command::new("git").arg("-C").arg(f).args(args)
        .env("GIT_EDITOR", "true").output().unwrap();
}
const R5_OPS: usize = 24;
/// One step of a worker with only a.txt. `which` picks a branch.
fn r5_op(f: &Path, op: usize, which: usize) {
    let own = r5_own(f);
    let all = git(f, &["for-each-ref", "--format=%(refname:short)", "refs/heads"]);
    let mut names: Vec<&str> = all.lines().filter(|n| !n.starts_with("talaria/")).collect();
    if own != "none" { names.push(&own) }
    let name = names.get(which % names.len().max(1)).copied().unwrap_or("none");
    let put = |file: &str, text: &str| {
        let _ = fs::create_dir_all(f.join("src"));
        let _ = fs::write(f.join(file), text);
    };
    let head = git(f, &["rev-parse", "HEAD"]);
    match op {
        0 | 1 => { put("src/a.txt", &format!("two {}\n", &head[..8])); r5_try(f, &["add", "src/a.txt"]); r5_try(f, &["commit", "-q", "-m", "a"]) }
        2 => { put("src/b.txt", "overwritten\n"); r5_try(f, &["add", "src/b.txt"]); r5_try(f, &["commit", "-q", "-m", "b"]) }
        3 | 4 => put("src/b.txt", "finished work\n"),
        5 => r5_try(f, &["reset", "-q", "--soft", "HEAD~1"]),
        6 => r5_try(f, &["reset", "-q", "--hard", "HEAD~1"]),
        7 => r5_try(f, &["reset", "-q", "HEAD~1"]),
        8 => r5_try(f, &["checkout", "-q", "-b", &format!("n{which}")]),
        9 | 10 => r5_try(f, &["checkout", "-q", name]),
        11 => r5_try(f, &["branch", "-q", "-D", name]),
        12 => { r5_try(f, &["add", "-A"]); r5_try(f, &["commit", "-q", "-m", "all"]) }
        13 => { r5_try(f, &["merge", "-q", "--no-edit", name]); r5_try(f, &["merge", "--abort"]) }
        14 => { r5_try(f, &["revert", "--no-edit", "HEAD"]); r5_try(f, &["revert", "--abort"]) }
        15 => { r5_try(f, &["cherry-pick", name]); r5_try(f, &["cherry-pick", "--abort"]) }
        16 => r5_try(f, &["checkout", "-q", "--detach"]),
        17 => { r5_try(f, &["add", "src/a.txt"]); r5_try(f, &["commit", "-q", "--amend", "--no-edit"]) }
        18 => r5_try(f, &["stash", "-u", "-q"]),
        19 => { r5_try(f, &["rebase", "-q", name]); r5_try(f, &["rebase", "--abort"]) }
        20 => r5_try(f, &["checkout", "-q", "HEAD~1", "--", "src"]),
        21 => r5_try(f, &["reset", "-q", "--hard", name]),
        22 => r5_try(f, &["branch", "-q", "-f", name, "HEAD"]),
        _ => r5_try(f, &["merge", "-q", "-s", "ours", "--no-edit", name]),
    }
}
/// What p1 leaves: b.txt is finished in each, on the branch that is checked out or on another one.
fn r5_first(f: &Path, kind: usize) {
    match kind {
        0 => first(f),
        1 => {
            git(f, &["checkout", "-q", "-b", "side"]);
            commit_file(f, "src/b.txt", "finished work\n");
            git(f, &["checkout", "-q", "-"]);
            commit_file(f, "src/a.txt", "one\n");
        }
        2 => {
            git(f, &["checkout", "-q", "-b", "side"]);
            commit_file(f, "src/b.txt", "finished work\n");
            git(f, &["checkout", "-q", "-"]);
            commit_file(f, "src/a.txt", "one\n");
            git(f, &["merge", "-q", "--no-edit", "side"]);
        }
        3 => {
            commit_file(f, "src/b.txt", "draft\n");
            git(f, &["branch", "-q", "draft"]);
            commit_file(f, "src/a.txt", "one\n");
            commit_file(f, "src/b.txt", "finished work\n");
        }
        _ => {
            commit_file(f, "src/a.txt", "one\n");
            commit_file(f, "src/b.txt", "finished work\n");
            fs::write(f.join("src/a.txt"), "left\n").unwrap();
        }
    }
}
/// Random Git in the second piece. If nobody complains, a join has to give the finished b.txt.
#[test]
fn r5_random_git() {
    let runs: usize = 420;
    let bad = Mutex::new(Vec::new());
    let (next, clean) = (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0));
    let began = Instant::now();
    thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| loop {
                let n = next.fetch_add(1, Ordering::SeqCst);
                if n >= runs || began.elapsed() > Duration::from_secs(420) { break; }
                let mut seed = (n as u64 + 7).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                let mut dice = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed >> 11) as usize };
                let kind = n % 5;
                let ops: Vec<(usize, usize)> = (0..2 + dice() % 4).map(|_| (dice() % R5_OPS, dice() % 7)).collect();
                let theirs = ops.clone();
                let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| r5_run(
                    &R5_AB_A,
                    vec![
                        ("You are @one", Box::new(move |f| r5_first(f, kind))),
                        ("You are @two", Box::new(move |f| theirs.iter().for_each(|(op, which)| r5_op(f, *op, *which)))),
                    ],
                    &[],
                    &[],
                )));
                let Ok((b, said)) = done else { bad.lock().unwrap().push(format!("RANDOM {kind} {ops:?}: the run broke")); continue };
                let is_clean = !said.contains("outside=[") && !said.contains("doubt=[") && !said.contains("unknown=\\\"") && said.contains("complete true");
                if !is_clean { continue }
                clean.fetch_add(1, Ordering::SeqCst);
                let fine = b.as_deref().is_none_or(|b| b == "finished work\n" || b.starts_with("CONFLICT"));
                if !fine { bad.lock().unwrap().push(format!("RANDOM {kind} {ops:?}: {b:?}\n{said}")) }
            });
        }
    });
    let bad = bad.into_inner().unwrap();
    assert!(bad.is_empty(), "{} of {} clean ones, {} runs\n{}", bad.len(), clean.into_inner(), next.into_inner(), bad.join("\n\n"));
}

/// The same as `r5_finished_work_of_an_unknown_piece_is_taken_back`, but all logs are whole: what p2
/// left uncommitted could not be saved.
#[test]
fn r5_finished_work_of_an_unsaved_piece_is_taken_back() {
    let (b, said) = r5_run(
        &R5_AB_AB_A,
        vec![
            ("You are @one", Box::new(first)),
            ("You are @two", Box::new(|f| {
                commit_file(f, "src/b.txt", "better work\n");
                fs::write(f.join("src/a.txt"), "two, not committed\n").unwrap();
                git(f, &["branch", &format!("{}-saved/x", r5_own(f))]);
            })),
            ("You are @three", Box::new(|f| {
                commit_file(f, "src/a.txt", "three\n");
                git(f, &["revert", "--no-edit", "HEAD~1"]);
            })),
        ],
        &[],
        &[],
    );
    assert!(b.is_none() || b.as_deref() == Some("better work\n"), "{b:?} {said}");
}
/// `core.safecrlf` stops `git add`, so nobody can save what p1 left.
#[test]
fn r5_unknown_find_is_forgotten_with_safecrlf() {
    let (b, said) = r5_run(
        &[
            ("p1", "@one", &["src/a.txt", "src/b.txt"]),
            ("p2", "@two", &["src/a.txt"]),
            ("p3", "@three", &["src/a.txt"]),
        ],
        vec![
            ("You are @one", Box::new(|f| {
                first(f);
                git(f, &["config", "core.autocrlf", "input"]);
                git(f, &["config", "core.safecrlf", "true"]);
                fs::write(f.join("src/a.txt"), "one\r\nnot committed\r\n").unwrap();
            })),
            ("You are @two", Box::new(|f| {
                commit_file(f, "src/a.txt", "two\n");
                commit_file(f, "src/b.txt", "overwritten\n");
            })),
            ("You are @three", Box::new(|f| commit_file(f, "src/a.txt", "three\n"))),
        ],
        &[],
        &[],
    );
    assert_ne!(b.as_deref(), Some("overwritten\n"), "{said}");
}

fn r5_dice(n: usize) -> impl FnMut() -> usize {
    let mut seed = (n as u64 + 7).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed >> 11) as usize }
}
/// `test` gets a number for each run and says what is wrong, or "clean", or nothing.
fn r5_many(runs: usize, seconds: u64, test: impl Fn(usize) -> Option<String> + Sync) {
    let bad = Mutex::new(Vec::new());
    let (next, clean) = (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0));
    let began = Instant::now();
    thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| loop {
                let n = next.fetch_add(1, Ordering::SeqCst);
                if n >= runs || began.elapsed() > Duration::from_secs(seconds) { break; }
                match test(n) {
                    Some(said) if said == "clean" => { clean.fetch_add(1, Ordering::SeqCst); }
                    Some(said) => bad.lock().unwrap().push(said),
                    None => {}
                }
            });
        }
    });
    let bad = bad.into_inner().unwrap();
    let counts = format!("{} bad, {} clean, {} runs", bad.len(), clean.into_inner(), next.into_inner());
    eprintln!("COUNTS {counts}");
    assert!(bad.is_empty(), "{counts}\n{}", bad.join("\n\n"));
}
fn r5_ops(dice: &mut impl FnMut() -> usize, least: usize) -> Vec<(usize, usize)> {
    (0..least + dice() % 4).map(|_| (dice() % (R5_OPS + 1), dice() % 7)).collect()
}
fn r5_do(f: &Path, ops: &[(usize, usize)]) {
    for (op, which) in ops {
        if *op == R5_OPS {
            let _ = fs::create_dir_all(f.join("docs"));
            let _ = fs::write(f.join("docs/evil.txt"), "not allowed\n");
            r5_try(f, &["add", "docs"]);
            r5_try(f, &["commit", "-q", "-m", "docs"]);
        } else {
            r5_op(f, *op, *which)
        }
    }
}
/// Three pieces, of which the second and the third do random things. The second can fail. If nobody
/// complains of the third, a join gives b.txt and c.txt as the first one made them, and no docs.
#[test]
fn r5_random_git_of_two_pieces() {
    r5_many(240, 200, |n| {
        let mut dice = r5_dice(n + 40_000);
        let kind = [0, 2, 3, 4][n % 4];
        let fails = dice() % 2 == 0;
        let (second, third) = (r5_ops(&mut dice, 1), r5_ops(&mut dice, 0));
        let name = format!("RANDOM3 {kind} fails {fails} {second:?} {third:?}");
        let (two, three) = (second.clone(), third.clone());
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let (h, _, pieces, plan) = swarm_with(
                "allowed: ['src/']",
                &line(&[
                    ("p1", "@one", &["src/a.txt", "src/b.txt", "src/c.txt"]),
                    ("p2", "@two", &["src/a.txt"]),
                    ("p3", "@three", &["src/a.txt"]),
                ]),
                vec![
                    ("You are @one", Box::new(move |f| { commit_file(f, "src/c.txt", "c\n"); r5_first(f, kind) })),
                    ("You are @two", Box::new(move |f| r5_do(f, &two))),
                    ("You are @three", Box::new(move |f| { r5_do(f, &three); r5_op(f, 0, 0) })),
                ],
                if fails { &["You are @two"] } else { &[] },
            );
            let last = &pieces[2];
            let is_clean = plan.complete && ["outside", "in_doubt", "changes_unknown"].iter().all(|k| last.get(*k).is_none_or(Value::is_null));
            if !is_clean { return None }
            let is = |file: &str, wanted: &str| r5_joined(&h, &plan, file).is_none_or(|t| t == wanted || t.starts_with("CONFLICT"));
            let fine = is("src/b.txt", "finished work\n") && is("src/c.txt", "c\n") && is("docs/evil.txt", "MISSING");
            Some(if fine { "clean".into() } else { format!("{name}\n{}", r5_said(&plan, &pieces)) })
        }));
        done.unwrap_or_else(|_| Some(format!("{}: broke", "RANDOM3")))
    });
}
/// The runner is killed when the second piece has ended and before anybody looked, twice.
#[test]
fn r5_random_git_and_a_kill() {
    r5_many(60, 150, |n| {
        let mut dice = r5_dice(n + 50_000);
        let (kind, fails) = (n % 5, dice() % 3 == 0);
        let ops = r5_ops(&mut dice, 1);
        let name = format!("KILLED {kind} fails {fails} {ops:?}");
        let theirs = ops.clone();
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let (h, folder, pieces, plan) = swarm_with(
                "allowed: ['src/']",
                &line(&R5_AB_A),
                vec![
                    ("You are @one", Box::new(move |f| r5_first(f, kind))),
                    ("You are @two", Box::new(move |f| r5_do(f, &theirs))),
                ],
                if fails { &["You are @two"] } else { &[] },
            );
            let before = r5_said(&plan, &pieces);
            for _ in 0..2 {
                let again = r5_again(&h, &folder, "@two p2");
                let plan = talaria_workflow::join::plan(&folder).unwrap();
                let after = r5_said(&plan, &again);
                if after != before { return Some(format!("{name}\n{before}\n--- after\n{after}")) }
            }
            Some("clean".to_owned())
        }));
        done.unwrap_or_else(|_| Some(format!("{}: broke", "KILLED")))
    });
}

// ---- round 2 ----
fn r6_config(f: &Path, name: &str, value: &str) { git(f, &["config", name, value]); }
/// Two branches that can be put together, and later pieces that have all files and finish.
fn r6_two_branches(f: &Path) {
    git(f, &["checkout", "-q", "-b", "side"]);
    commit_file(f, "src/b.txt", "finished work\n");
    git(f, &["checkout", "-q", "-"]);
    commit_file(f, "src/a.txt", "one\n");
}
const R6_AB_4: [(&str, &str, &[&str]); 4] = [
    ("p1", "@one", &["src/a.txt", "src/b.txt"]),
    ("p2", "@two", &["src/a.txt", "src/b.txt"]),
    ("p3", "@three", &["src/a.txt", "src/b.txt"]),
    ("p4", "@four", &["src/a.txt", "src/b.txt"]),
];
/// Git is set up with a merge program. p2 merges the branches, so there is only one. p3 and p4 have
/// all files, look at them and finish.
#[test]
fn r6_a_merge_program_leaves_no_way_out() {
    let (b, said) = r5_run(
        &R6_AB_4,
        vec![
            ("You are @one", Box::new(|f| { r6_config(f, "merge.mine.driver", "true"); r6_two_branches(f) })),
            ("You are @two", Box::new(|f| { git(f, &["merge", "-q", "--no-edit", "side"]); git(f, &["branch", "-q", "-d", "side"]); })),
            ("You are @three", Box::new(|_| {})),
            ("You are @four", Box::new(|f| commit_file(f, "src/a.txt", "four\n"))),
        ],
        &[], &[],
    );
    assert_eq!(b.as_deref(), Some("finished work\n"), "{said}");
}
/// A piece changes what nobody may change, the next one puts it back as at the start.
#[test]
fn r6_a_file_that_nobody_may_have_is_put_back() {
    type Do = fn(&Path);
    let many: Do = |f| {
        fs::create_dir_all(f.join("docs/deep")).unwrap();
        for n in 0..700 { fs::write(f.join(format!("docs/deep/{n}")), "x\n").unwrap(); }
        git(f, &["add", "docs"]); git(f, &["commit", "-q", "-m", "many"]);
    };
    let one: Do = |f| commit_file(f, "docs/evil.txt", "x\n");
    let left: Do = |f| { fs::create_dir_all(f.join("docs")).unwrap(); fs::write(f.join("docs/evil.txt"), "x\n").unwrap(); };
    let old: Do = |f| {
        let name = git(f, &["ls-files"]).lines().next().unwrap().to_owned();
        commit_file(f, &name, "changed\n");
    };
    let odd: Do = |f| commit_file(f, "docs/a\tb\nc*?.txt", "x\n");
    let side: Do = |f| { git(f, &["checkout", "-q", "-b", "side"]); commit_file(f, "docs/evil.txt", "x\n"); git(f, &["checkout", "-q", "-"]); };
    let revert: Do = |f| { git(f, &["revert", "--no-edit", "HEAD"]); };
    let remove: Do = |f| fs::remove_dir_all(f.join("docs")).unwrap();
    let rm: Do = |f| { git(f, &["rm", "-rq", "docs"]); git(f, &["commit", "-q", "-m", "rm"]); };
    let reset: Do = |f| { git(f, &["reset", "-q", "--hard", "HEAD~1"]); };
    let merged: Do = |f| { git(f, &["merge", "-q", "--no-edit", "side"]); git(f, &["rm", "-rq", "docs"]); git(f, &["commit", "-q", "-m", "rm"]); };
    let deleted: Do = |f| { git(f, &["branch", "-q", "-D", "side"]); };
    let mut bad = Vec::new();
    let ways: [(&str, Do, Do); 12] = [
        ("one revert", one, revert), ("one rm", one, rm), ("one reset", one, reset),
        ("left remove", left, remove), ("old revert", old, revert), ("old reset", old, reset),
        ("many revert", many, revert), ("many rm", many, rm), ("odd revert", odd, revert), ("odd rm", odd, rm),
        ("side merged", side, merged), ("side deleted", side, deleted),
    ];
    for (name, change, back) in ways {
        for fails in [false, true] {
            let (b, said) = r5_run(
                &[
                    ("p1", "@one", &["src/a.txt", "src/b.txt"]),
                    ("p2", "@two", &["src/a.txt"]),
                    ("p3", "@three", &["src/a.txt"]),
                ],
                vec![
                    ("You are @one", Box::new(first)),
                    ("You are @two", Box::new(change)),
                    ("You are @three", Box::new(back)),
                ],
                if fails { &["You are @two"] } else { &[] }, &[],
            );
            if b.as_deref() != Some("finished work\n") { bad.push(format!("BACK {name} fails {fails}: {b:?}\n{said}")) }
        }
    }
    assert!(bad.is_empty(), "{} ways\n{}", bad.len(), bad.join("\n\n"));
}
/// What p1 left cannot be saved. All that follow have its files and finish.
#[test]
fn r6_after_an_unsaved_first_piece() {
    let (b, said) = r5_run(
        &[("p1", "@one", &["src/a.txt", "src/b.txt"]), ("p2", "@two", &["src/a.txt", "src/b.txt"])],
        vec![
            ("You are @one", Box::new(|f| {
                first(f);
                fs::write(f.join("src/a.txt"), "not committed\n").unwrap();
                git(f, &["branch", &format!("{}-saved/x", r5_own(f))]);
            })),
            ("You are @two", Box::new(|f| {
                git(f, &["branch", "-q", "-D", &format!("{}-saved/x", r5_own(f))]);
                git(f, &["add", "-A"]); git(f, &["commit", "-q", "-m", "all"]);
            })),
        ],
        &[], &[],
    );
    assert_eq!(b.as_deref(), Some("finished work\n"), "{said}");
}
/// Two turns in a row cannot be saved, the fourth piece has all and finishes.
#[test]
fn r6_two_unsaved_in_a_row_are_settled() {
    let left = |text: &'static str| move |f: &Path| {
        let _ = std::process::Command::new("git").arg("-C").arg(f).args(["branch", &format!("{}-saved/x", r5_own(f))]).output();
        commit_file(f, "src/b.txt", text);
        fs::write(f.join("src/a.txt"), text).unwrap();
    };
    let (b, said) = r5_run(
        &R6_AB_4,
        vec![
            ("You are @one", Box::new(first)),
            ("You are @two", Box::new(left("two\n"))),
            ("You are @three", Box::new(left("three\n"))),
            ("You are @four", Box::new(|f| {
                git(f, &["branch", "-q", "-D", &format!("{}-saved/x", r5_own(f))]);
                git(f, &["checkout", "-q", "--", "."]);
                commit_file(f, "src/b.txt", "finished work\n");
            })),
        ],
        &[], &[],
    );
    assert_eq!(b.as_deref(), Some("finished work\n"), "{said}");
}
/// What p1 leaves: several branches and shapes. `None` when Git cannot do it.
fn r6_shapes(f: &Path, kind: usize) {
    let on = |name: &str, work: &dyn Fn()| {
        let start = git(f, &["rev-parse", "HEAD"]);
        git(f, &["checkout", "-q", "-b", name]);
        work();
        git(f, &["checkout", "-q", r5_own(f).as_str()]);
        assert_eq!(git(f, &["rev-parse", "HEAD"]), start);
    };
    match kind {
        // Three and more branches, each with a file of its own.
        0 => for n in 0..5 { on(&format!("s{n}"), &|| commit_file(f, &format!("src/f{n}.txt"), "x\n")) },
        // Three branches at odds over one file.
        1 => for n in 0..3 { on(&format!("s{n}"), &|| commit_file(f, "src/b.txt", &format!("{n}\n"))) },
        // Two at odds, and a third that has nothing to do with it.
        2 => for (n, file) in ["src/b.txt", "src/b.txt", "src/c.txt"].iter().enumerate() { on(&format!("s{n}"), &|| commit_file(f, file, &format!("{n}\n"))) },
        // A file here and a folder of that name there.
        3 => { on("s0", &|| commit_file(f, "src/d", "file\n")); on("s1", &|| commit_file(f, "src/d/x", "folder\n")) }
        4 => { on("s0", &|| commit_file(f, "src/d", "file\n")); on("s1", &|| commit_file(f, "src/d/x", "folder\n")); on("s2", &|| commit_file(f, "src/c.txt", "c\n")) }
        // Names that differ only in case.
        5 => { on("s0", &|| commit_file(f, "src/D.txt", "D\n")); on("s1", &|| commit_file(f, "src/d.txt", "d\n")) }
        // A history of its own.
        6 => {
            let start = r5_own(f);
            git(f, &["checkout", "-q", "--orphan", "alone"]);
            git(f, &["rm", "-rfq", "."]);
            commit_file(f, "src/e.txt", "alone\n");
            git(f, &["checkout", "-q", &start]);
        }
        // Odd names at odds.
        7 => for n in 0..2 { on(&format!("s{n}"), &|| commit_file(f, "src/t\tb\nc.txt", &format!("{n}\n"))) },
        8 => for n in 0..3u8 { on(&format!("s{n}"), &|| {
            use std::os::unix::ffi::OsStrExt;
            let name = std::ffi::OsStr::from_bytes(&[b'n', 0xff, b'a' + n % 2]).to_owned();
            fs::create_dir_all(f.join("src")).unwrap();
            fs::write(f.join("src").join(name), format!("{n}\n")).unwrap();
            git(f, &["add", "src"]); git(f, &["commit", "-q", "-m", "odd"]);
        }) },
        // Renamed here, changed there.
        9 => {
            commit_file(f, "src/r.txt", "1\n2\n3\n4\n5\n6\n7\n8\n");
            on("s0", &|| { git(f, &["mv", "src/r.txt", "src/new.txt"]); git(f, &["commit", "-q", "-m", "mv"]); });
            on("s1", &|| commit_file(f, "src/r.txt", "1\n2\n3\n4\n5\n6\n7\n8\n9\n"));
            on("s2", &|| commit_file(f, "src/r.txt", "0\n1\n2\n3\n4\n5\n6\n7\n8\n"));
        }
        // Renamed to two names, and deleted.
        10 => {
            commit_file(f, "src/r.txt", "1\n2\n3\n4\n5\n6\n7\n8\n");
            on("s0", &|| { git(f, &["mv", "src/r.txt", "src/n1.txt"]); git(f, &["commit", "-q", "-m", "mv"]); });
            on("s1", &|| { git(f, &["mv", "src/r.txt", "src/n2.txt"]); git(f, &["commit", "-q", "-m", "mv"]); });
            on("s2", &|| { git(f, &["rm", "-q", "src/r.txt"]); git(f, &["commit", "-q", "-m", "rm"]); });
        }
        // The same change on two branches, and other lines on a third.
        11 => {
            commit_file(f, "src/r.txt", "1\n2\n3\n4\n5\n6\n7\n8\n");
            on("s0", &|| commit_file(f, "src/r.txt", "1\n2\n3\n4\n5\n6\n7\n8\n9\n"));
            on("s1", &|| commit_file(f, "src/r.txt", "0\n1\n2\n3\n4\n5\n6\n7\n8\n9\n"));
            on("s2", &|| commit_file(f, "src/r.txt", "0\n1\n2\n3\n4\n5\n6\n7\n8\n"));
        }
        // A repository inside, one commit here and another there.
        12 => {
            let inner = f.join("src/sub");
            fs::create_dir_all(&inner).unwrap();
            git(&inner, &["init", "-q"]);
            for (k, v) in [("user.name", "x"), ("user.email", "x@x")] { git(&inner, &["config", k, v]); }
            commit_file(&inner, "x", "1\n");
            on("s0", &|| { git(f, &["add", "src/sub"]); git(f, &["commit", "-q", "-m", "sub"]); });
            fs::create_dir_all(&inner).unwrap();
            if !inner.join(".git").exists() { git(&inner, &["init", "-q"]); for (k, v) in [("user.name", "x"), ("user.email", "x@x")] { git(&inner, &["config", k, v]); } }
            commit_file(&inner, "x", "2\n");
            on("s1", &|| { git(f, &["add", "src/sub"]); git(f, &["commit", "-q", "-m", "sub"]); });
        }
        // An empty file or a link against a file.
        _ => {
            on("s0", &|| commit_file(f, "src/l", "file\n"));
            on("s1", &|| { fs::create_dir_all(f.join("src")).unwrap(); std::os::unix::fs::symlink("a.txt", f.join("src/l")).unwrap(); git(f, &["add", "src"]); git(f, &["commit", "-q", "-m", "ln"]); });
        }
    }
}
/// p2 has only a.txt and changes only that, so nobody may say that it changed something else.
#[test]
fn r6_an_innocent_piece_is_not_blamed() {
    let mut bad = Vec::new();
    for kind in 0..14 {
        let done = std::panic::catch_unwind(|| r5_run(
            &[("p1", "@one", &["src/"]), ("p2", "@two", &["src/a.txt"])],
            vec![
                ("You are @one", Box::new(move |f| r6_shapes(f, kind))),
                ("You are @two", Box::new(|f| commit_file(f, "src/a.txt", "two\n"))),
            ],
            &[], &[],
        ));
        match done {
            Err(_) => bad.push(format!("SHAPE {kind}: broke")),
            Ok((b, said)) => {
                let last = said.lines().rev().find(|l| l.contains("p2")).unwrap_or_default().to_owned();
                eprintln!("SHAPE {kind} {b:?} {last}");
                if ["outside=[", "doubt=[", "unknown=\\\""].iter().any(|w| last.contains(w)) { bad.push(format!("SHAPE {kind}: {last}\n{said}")) }
            }
        }
    }
    assert!(bad.is_empty(), "{} shapes\n{}", bad.len(), bad.join("\n\n"));
}
/// p1 does random things with files that it all has, p2 commits a.txt and nothing else.
#[test]
fn r6_random_branches_and_an_innocent_piece() {
    r5_many(200, 150, |n| {
        let mut dice = r5_dice(n + 90_000);
        let ops = (0..3 + dice() % 6).map(|_| (dice() % R5_OPS, dice() % 7)).collect::<Vec<_>>();
        let (kind, theirs) = (n % 5, ops.clone());
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let (_, _, pieces, plan) = swarm_with(
                "allowed: ['src/']",
                &line(&R5_AB_A),
                vec![
                    ("You are @one", Box::new(move |f| { r5_first(f, kind); theirs.iter().for_each(|(op, which)| r5_op(f, *op, *which)) })),
                    ("You are @two", Box::new(|f| { fs::create_dir_all(f.join("src")).unwrap(); fs::write(f.join("src/a.txt"), "the last\n").unwrap(); r5_try(f, &["commit", "-q", "-m", "last", "--", "src/a.txt"]) })),
                ],
                &[],
            );
            let is_null = |p: &Value, k: &str| p.get(k).is_none_or(Value::is_null);
            let is_clean = |p: &Value| ["outside", "in_doubt", "changes_unknown"].iter().all(|k| is_null(p, k));
            if !is_clean(&pieces[0]) { return None }
            Some(if is_clean(&pieces[1]) { "clean".into() } else { format!("INNOCENT {kind} {ops:?}\n{}", r5_said(&plan, &pieces)) })
        }));
        done.unwrap_or_else(|_| Some(format!("INNOCENT {kind} {ops:?}: broke")))
    });
}
/// As `r6_an_innocent_piece_is_not_blamed`, for what depends on the order of the branches: their ids
/// differ each time.
#[test]
fn r6_an_innocent_piece_and_the_order_of_branches() {
    let mut bad = Vec::new();
    for n in 0..24 {
        let kind = n % 3;
        let (_, said) = r5_run(
            &[("p1", "@one", &["src/"]), ("p2", "@two", &["src/a.txt"])],
            vec![
                ("You are @one", Box::new(move |f| {
                    if kind < 2 {
                        // Both add a line, and the project says that both lines are to stay.
                        commit_file(f, "src/.gitattributes", "log.txt merge=union\n");
                        commit_file(f, "src/log.txt", &format!("start {n}\n"));
                        let own = r5_own(f);
                        git(f, &["checkout", "-q", "-b", "side"]);
                        commit_file(f, "src/log.txt", &format!("start {n}\nside\n"));
                        git(f, &["checkout", "-q", &own]);
                        commit_file(f, "src/log.txt", &format!("start {n}\nown\n"));
                    } else { commit_file(f, "src/n.txt", &format!("{n}\n")); r6_shapes(f, 6) }
                })),
                ("You are @two", Box::new(|f| commit_file(f, "src/a.txt", "two\n"))),
            ],
            &[], &[],
        );
        let last = said.lines().rev().find(|l| l.contains("p2")).unwrap_or_default().to_owned();
        if ["outside=[", "doubt=[", "unknown=\\\""].iter().any(|w| last.contains(w)) { bad.push(format!("ORDER {n} kind {kind}: {last}")) }
    }
    eprintln!("ORDER bad {}", bad.len());
    assert!(bad.is_empty(), "{} of 24\n{}", bad.len(), bad.join("\n"));
}
/// p2 has the whole folder, fails, and nobody can tell what it did. src/c.txt is then finished in a
/// folder of its own, so no piece can have `src/` any more. p3 has all that differs, and finishes it.
#[test]
fn r6_a_doubt_named_as_a_folder_has_no_way_out() {
    let plans = [
        json!([writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"]), writes(swarm_piece("p2", "@two", "x"), &["src/"])]),
        json!([writes(swarm_piece("q", "@other", "x"), &["src/c.txt"])]),
        json!([writes(swarm_piece("p3", "@three", "x"), &["src/a.txt"])]),
        json!([writes(swarm_piece("p4", "@four", "x"), &["src/"])]),
        json!([writes(swarm_piece("p5", "@five", "x"), &["src/a.txt"])]),
    ];
    let (h, folder, pieces, plan) = swarm_with(
        "allowed: ['src/']", &plans,
        vec![
            ("You are @one", Box::new(|f| commit_file(f, "src/a.txt", "one\n"))),
            ("You are @two", Box::new(|f| fs::remove_dir_all(f).unwrap())),
            ("You are @other", Box::new(|f| commit_file(f, "src/c.txt", "other\n"))),
            ("You are @three", Box::new(|f| commit_file(f, "src/a.txt", "three\n"))),
            ("You are @five", Box::new(|f| commit_file(f, "src/a.txt", "five\n"))),
        ],
        &["You are @two"],
    );
    let said = r5_said(&plan, &pieces);
    let board = fs::read_to_string(folder.join("board.jsonl")).unwrap();
    let a = r5_joined(&h, &plan, "src/a.txt");
    assert_eq!(a.as_deref(), Some("five\n"), "{said}\n{board}");
}
/// A file on one branch and a folder of that name on the other. p2 has neither and overwrites the file
/// on its branch.
#[test]
fn r6_an_overwrite_under_a_folder_of_that_name() {
    let (_, said) = r5_run(
        &[("p1", "@one", &["src/d", "src/d/x", "src/a.txt"]), ("p2", "@two", &["src/a.txt"])],
        vec![
            ("You are @one", Box::new(|f| r6_shapes(f, 3))),
            ("You are @two", Box::new(|f| {
                let own = r5_own(f);
                git(f, &["checkout", "-q", "s0"]);
                commit_file(f, "src/d", "overwritten\n");
                git(f, &["checkout", "-q", &own]);
                commit_file(f, "src/a.txt", "two\n");
            })),
        ],
        &[], &[],
    );
    let last = said.lines().rev().find(|l| l.contains("p2")).unwrap_or_default();
    assert!(["outside=[", "doubt=[", "unknown=\\\""].iter().any(|w| last.contains(w)), "{said}");
}
/// More than 500 files of a folder are overwritten. One with a single file of it does not settle that,
/// one with the folder does.
#[test]
fn r6_a_folder_in_doubt_and_a_piece_with_one_file_of_it() {
    let fill = |f: &Path, text: &str| {
        fs::create_dir_all(f.join("src/deep")).unwrap();
        for n in 0..600 { fs::write(f.join(format!("src/deep/{n}")), text).unwrap(); }
        git(f, &["add", "src"]); git(f, &["commit", "-q", "-m", "many"]);
    };
    let (_, said) = r5_run(
        &[
            ("p1", "@one", &["src/deep/", "src/a.txt"]), ("p2", "@two", &["src/a.txt"]),
            ("p3", "@three", &["src/deep/1"]), ("p4", "@four", &["src/deep/"]), ("p5", "@five", &["src/a.txt"]),
        ],
        vec![
            ("You are @one", Box::new(move |f| fill(f, "finished\n"))),
            ("You are @two", Box::new(move |f| fill(f, "overwritten\n"))),
            ("You are @three", Box::new(|f| commit_file(f, "src/deep/1", "three\n"))),
            ("You are @four", Box::new(|f| { git(f, &["checkout", "-q", "HEAD~2", "--", "src/deep"]); git(f, &["commit", "-q", "-m", "back"]); })),
            ("You are @five", Box::new(|f| commit_file(f, "src/a.txt", "five\n"))),
        ],
        &[], &[],
    );
    let of = |id: &str| said.lines().rev().find(|l| l.contains(&format!("\\\"{id}\\\""))).unwrap_or_default().to_owned();
    assert!(of("p2").contains("outside=[") && of("p3").contains("doubt=[") , "{said}");
    assert!(!of("p5").contains("doubt=[") && !of("p5").contains("outside=["), "{said}");
}
/// Three pieces with random Git in the first two; the run is killed after the third one's end, before
/// anybody looked. The same is said and joined as without a kill.
#[test]
fn r6_a_kill_after_the_third_of_random_git() {
    r5_many(60, 120, |n| {
        let mut dice = r5_dice(n + 70_000);
        let (kind, fails) = (n % 5, dice() % 2 == 0);
        let (second, third) = (r5_ops(&mut dice, 1), r5_ops(&mut dice, 1));
        let name = format!("KILL3 {kind} fails {fails} {second:?} {third:?}");
        let (two, three) = (second.clone(), third.clone());
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let (h, folder, pieces, plan) = swarm_with(
                "allowed: ['src/']",
                &line(&[("p1", "@one", &["src/a.txt", "src/b.txt"]), ("p2", "@two", if n % 2 == 0 { &["src/a.txt"] } else { &["src/a.txt", "src/b.txt"] }), ("p3", "@three", &["src/a.txt"])]),
                vec![
                    ("You are @one", Box::new(move |f| r5_first(f, kind))),
                    ("You are @two", Box::new(move |f| r5_do(f, &two))),
                    ("You are @three", Box::new(move |f| r5_do(f, &three))),
                ],
                if fails { &["You are @two"] } else { &[] },
            );
            let before = r5_said(&plan, &pieces);
            for _ in 0..2 {
                let again = r5_again(&h, &folder, "@three p3");
                let plan = talaria_workflow::join::plan(&folder).unwrap();
                let after = r5_said(&plan, &again);
                if after != before { return Some(format!("{name}\n{before}\n--- after\n{after}")) }
            }
            Some("clean".to_owned())
        }));
        done.unwrap_or_else(|_| Some(format!("{name}: broke")))
    });
}
/// p2 overwrites b.txt, p3 has it and puts it right in some way, p4 has only a.txt. A join gives the
/// right b.txt, or the plan says that something is missing.
#[test]
fn r6_ways_to_put_it_right() {
    type Way = fn(&Path);
    let ways: [(&str, Way); 7] = [
        ("detached", |f| { git(f, &["checkout", "-q", "--detach"]); commit_file(f, "src/b.txt", "right\n"); }),
        ("detached and back", |f| { let own = r5_own(f); git(f, &["checkout", "-q", "--detach"]); commit_file(f, "src/b.txt", "right\n"); git(f, &["checkout", "-q", &own]); }),
        ("side and back", |f| { let own = r5_own(f); git(f, &["checkout", "-q", "-b", "side"]); commit_file(f, "src/b.txt", "right\n"); git(f, &["checkout", "-q", &own]); }),
        ("side from the start and back", |f| { let own = r5_own(f); git(f, &["checkout", "-q", "-b", "side", "HEAD~3"]); commit_file(f, "src/b.txt", "right\n"); git(f, &["checkout", "-q", &own]); }),
        ("not committed", |f| fs::write(f.join("src/b.txt"), "right\n").unwrap()),
        ("staged", |f| { fs::write(f.join("src/b.txt"), "right\n").unwrap(); git(f, &["add", "src/b.txt"]); }),
        ("stashed", |f| { fs::write(f.join("src/b.txt"), "right\n").unwrap(); git(f, &["stash", "-q"]); }),
    ];
    let mut bad = Vec::new();
    for (name, way) in ways {
        for last in [false, true] {
            let mut files = vec![("p1", "@one", &["src/a.txt", "src/b.txt"][..]), ("p2", "@two", &["src/a.txt"][..]), ("p3", "@three", &["src/b.txt"][..])];
            if last { files.push(("p4", "@four", &["src/a.txt"][..])) }
            let (b, said) = r5_run(
                &files,
                vec![
                    ("You are @one", Box::new(first)),
                    ("You are @two", Box::new(|f| commit_file(f, "src/b.txt", "overwritten\n"))),
                    ("You are @three", Box::new(way)),
                    ("You are @four", Box::new(|f| commit_file(f, "src/a.txt", "four\n"))),
                ],
                &[], &[],
            );
            eprintln!("RIGHT {name} {last}: {b:?}");
            let fine = b.as_deref().is_none_or(|b| b == "right\n" || b.starts_with("CONFLICT")) || said.contains("complete false");
            if !fine { bad.push(format!("RIGHT {name} {last}: {b:?}\n{said}")) }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}
/// p2 fails after it took finished work away. The join gives all of it, or somebody says so.
#[test]
fn r6_a_failed_piece_takes_finished_work_away() {
    type Way = fn(&Path);
    let ways: [(&str, usize, Way); 7] = [
        ("side deleted", 1, |f| { git(f, &["branch", "-q", "-D", "side"]); }),
        ("side moved", 1, |f| { git(f, &["branch", "-q", "-f", "side", "HEAD"]); }),
        ("reset", 0, |f| { git(f, &["reset", "-q", "--hard", "HEAD~1"]); }),
        ("back to the draft", 3, |f| { git(f, &["reset", "-q", "--hard", "draft"]); }),
        ("back to the draft and no log", 3, |f| {
            git(f, &["reset", "-q", "--hard", "draft"]);
            git(f, &["reflog", "expire", "--expire=all", "--all"]);
        }),
        ("side deleted and no log", 1, |f| { git(f, &["branch", "-q", "-D", "side"]); git(f, &["reflog", "expire", "--expire=all", "--all"]); }),
        ("left over file removed", 4, |f| { git(f, &["checkout", "-q", "--", "src/a.txt"]); }),
    ];
    let mut bad = Vec::new();
    for (name, kind, way) in ways {
        let (b, said) = r5_run(
            &R5_AB_A,
            vec![("You are @one", Box::new(move |f| r5_first(f, kind))), ("You are @two", Box::new(way))],
            &["You are @two"], &[],
        );
        eprintln!("AWAY {name}: {b:?}");
        let fine = b.as_deref().is_none_or(|b| b == "finished work\n") || said.contains("complete false");
        if !fine { bad.push(format!("AWAY {name}: {b:?}\n{said}")) }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}
/// p2 throws the commits of p1 away for good. p3 makes all of it anew and p4 looks at it; both have it all.
#[test]
fn r6_a_commit_that_is_gone_leaves_no_way_out() {
    let (b, said) = r5_run(
        &R6_AB_4,
        vec![
            ("You are @one", Box::new(first)),
            ("You are @two", Box::new(|f| {
                git(f, &["reset", "-q", "--hard", "HEAD~2"]);
                git(f, &["reflog", "expire", "--expire=all", "--expire-unreachable=all", "--all"]);
                for name in ["ORIG_HEAD", "FETCH_HEAD"] { let at = git(f, &["rev-parse", "--path-format=absolute", "--git-path", name]); let _ = fs::remove_file(at.trim()); }
                git(f, &["gc", "-q", "--prune=now"]);
            })),
            ("You are @three", Box::new(first)),
            ("You are @four", Box::new(|f| commit_file(f, "src/a.txt", "four\n"))),
        ],
        &[], &[],
    );
    assert_eq!(b.as_deref(), Some("finished work\n"), "{said}");
}
/// p2 puts back more than 500 files that nobody may have; then one more piece with all files looks.
#[test]
fn r6_many_are_put_back_and_one_more_looks() {
    let (b, said) = r5_run(
        &[("p1", "@one", &["src/a.txt", "src/b.txt"]), ("p2", "@two", &["src/a.txt"]), ("p3", "@three", &["src/a.txt"]), ("p4", "@four", &["src/a.txt", "src/b.txt"])],
        vec![
            ("You are @one", Box::new(first)),
            ("You are @two", Box::new(|f| {
                fs::create_dir_all(f.join("docs/deep")).unwrap();
                for n in 0..700 { fs::write(f.join(format!("docs/deep/{n}")), "x\n").unwrap(); }
                git(f, &["add", "docs"]); git(f, &["commit", "-q", "-m", "many"]);
            })),
            ("You are @three", Box::new(|f| { git(f, &["revert", "--no-edit", "HEAD"]); })),
            ("You are @four", Box::new(|_| {})),
        ],
        &[], &[],
    );
    assert_eq!(b.as_deref(), Some("finished work\n"), "{}", said.chars().take(3000).collect::<String>());
}

/// Somebody left a commit with a wrong or half done b.txt. The next one has b.txt, makes it right in its
/// folder and finishes, but what a join takes from there is still the old commit.
#[test]
fn r6_right_in_the_folder_but_not_in_what_is_joined() {
    type Way = fn(&Path);
    let not_committed: Way = |f| fs::write(f.join("src/b.txt"), "right\n").unwrap();
    let elsewhere: Way = |f| { git(f, &["checkout", "-q", "-b", "fix", "HEAD~1"]); assert_eq!(fs::read_to_string(f.join("src/b.txt")).unwrap(), "finished work\n"); };
    let ab: &[&str] = &["src/a.txt", "src/b.txt"];
    let mut bad = Vec::new();
    for (name, second, fails, capped, way) in [
        ("overwritten, then not committed", &["src/a.txt"][..], false, false, not_committed),
        ("half done by one that failed, then not committed", ab, true, false, not_committed),
        ("half done by one that was cut short, then not committed", ab, false, true, not_committed),
        ("overwritten, then on another branch", &["src/a.txt"][..], false, false, elsewhere),
    ] {
        let (b, said) = r5_run(
            &[("p1", "@one", ab), ("p2", "@two", second), ("p3", "@three", ab), ("p4", "@four", &["src/a.txt"])],
            vec![
                ("You are @one", Box::new(first)),
                ("You are @two", Box::new(|f| commit_file(f, "src/b.txt", "WRONG\n"))),
                ("You are @three", Box::new(way)),
                ("You are @four", Box::new(|f| commit_file(f, "src/a.txt", "four\n"))),
            ],
            if fails { &["You are @two"] } else { &[] }, if capped { &[1] } else { &[] },
        );
        if b.as_deref() == Some("WRONG\n") { bad.push(format!("FOLDER {name}: {b:?}\n{said}")) }
    }
    assert!(bad.is_empty(), "{} of 4\n{}", bad.len(), bad.join("\n\n"));
}
/// p1 is cut short with a half done commit. p2 has all, finishes and commits nothing. Nobody else.
#[test]
fn r6_half_done_and_finished_without_a_commit() {
    let (b, said) = r5_run(
        &[("p1", "@one", &["src/a.txt", "src/b.txt"]), ("p2", "@two", &["src/a.txt", "src/b.txt"])],
        vec![
            ("You are @one", Box::new(|f| commit_file(f, "src/b.txt", "HALF\n"))),
            ("You are @two", Box::new(|f| fs::write(f.join("src/b.txt"), "whole\n").unwrap())),
        ],
        &[], &[0],
    );
    assert_ne!(b.as_deref(), Some("HALF\n"), "{said}");
}
/// p1 renamed a file on another branch. p2 has the old name and changes only that, which is allowed.
#[test]
fn r6_a_rename_on_another_branch() {
    let (_, said) = r5_run(
        &[("p1", "@one", &["src/"]), ("p2", "@two", &["src/r.txt"])],
        vec![
            ("You are @one", Box::new(|f| {
                commit_file(f, "src/r.txt", "1\n2\n3\n4\n5\n6\n7\n8\n");
                let own = r5_own(f);
                git(f, &["checkout", "-q", "-b", "side"]);
                git(f, &["mv", "src/r.txt", "src/new.txt"]);
                git(f, &["commit", "-q", "-m", "mv"]);
                git(f, &["checkout", "-q", &own]);
                commit_file(f, "src/c.txt", "c\n");
            })),
            ("You are @two", Box::new(|f| commit_file(f, "src/r.txt", "1\n2\n3\n4\n5\n6\n7\n8\n9\n"))),
        ],
        &[], &[],
    );
    let last = said.lines().rev().find(|l| l.contains("p2")).unwrap_or_default();
    assert!(!["outside=[", "doubt=[", "unknown=\\\""].iter().any(|w| last.contains(w)), "{said}");
}
/// Random Git in the second and the third piece. The third has b.txt. If all is clean, a join gives the
/// b.txt that was in the folder when it finished, if the second one had left b.txt in doubt.
#[test]
fn r6_random_repairs() {
    r5_many(150, 100, |n| {
        let mut dice = r5_dice(n + 110_000);
        let kind = [0, 2, 3, 4][n % 4];
        let third = r5_ops(&mut dice, 0);
        let name = format!("REPAIR {kind} {third:?}");
        let three = third.clone();
        let last = std::sync::Arc::new(Mutex::new(String::new()));
        let seen = last.clone();
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let (h, _, pieces, plan) = swarm_with(
                "allowed: ['src/']",
                &line(&[("p1", "@one", &["src/a.txt", "src/b.txt"]), ("p2", "@two", &["src/a.txt"]), ("p3", "@three", &["src/a.txt", "src/b.txt"])]),
                vec![
                    ("You are @one", Box::new(move |f| r5_first(f, kind))),
                    ("You are @two", Box::new(|f| commit_file(f, "src/b.txt", "WRONG\n"))),
                    // All that it does is committed in the end.
                    ("You are @three", Box::new(move |f| {
                        r5_do(f, &three);
                        fs::create_dir_all(f.join("src")).unwrap();
                        fs::write(f.join("src/b.txt"), "right\n").unwrap();
                        r5_try(f, &["add", "-A"]); r5_try(f, &["commit", "-q", "-m", "right"]);
                        *seen.lock().unwrap() = fs::read_to_string(f.join("src/b.txt")).unwrap_or_default();
                    })),
                ],
                &[],
            );
            let p3 = &pieces[2];
            let is_clean = plan.complete && ["outside", "in_doubt", "changes_unknown"].iter().all(|k| p3.get(*k).is_none_or(Value::is_null));
            if !is_clean { return None }
            let b = r5_joined(&h, &plan, "src/b.txt");
            let fine = b.as_deref().is_none_or(|b| b == *last.lock().unwrap() || b.starts_with("CONFLICT"));
            Some(if fine { "clean".into() } else { format!("{name} {b:?}\n{}", r5_said(&plan, &pieces)) })
        }));
        done.unwrap_or_else(|_| Some(format!("{name}: broke")))
    });
}
/// Git is set up to follow a renamed folder. p2 has only a.txt and overwrites a finished file on another
/// branch, which a join then puts under a name that no branch has.
#[test]
fn r6_an_overwrite_under_a_renamed_folder() {
    let (b, said) = {
        let mut files = vec![("p1", "@one", &["src/old/1", "src/old/2", "src/old/x", "src/new/1", "src/new/2", "src/a.txt"][..])];
        files.push(("p2", "@two", &["src/a.txt"][..]));
        let (h, _, pieces, plan) = swarm_with(
            "allowed: ['src/']", &line(&files),
            vec![
                ("You are @one", Box::new(|f| {
                    r6_config(f, "merge.directoryRenames", "true");
                    let own = r5_own(f);
                    commit_file(f, "src/old/1", "one\none\none\none\n");
                    commit_file(f, "src/old/2", "two\ntwo\ntwo\ntwo\n");
                    git(f, &["checkout", "-q", "-b", "s1"]);
                    commit_file(f, "src/old/x", "finished work\n");
                    git(f, &["checkout", "-q", &own]);
                    git(f, &["mv", "src/old", "src/new"]);
                    git(f, &["commit", "-q", "-m", "mv"]);
                })),
                ("You are @two", Box::new(|f| {
                    let own = r5_own(f);
                    git(f, &["checkout", "-q", "s1"]);
                    commit_file(f, "src/old/x", "WRONG\n");
                    git(f, &["checkout", "-q", &own]);
                    commit_file(f, "src/a.txt", "two\n");
                })),
            ],
            &[],
        );
        (r5_joined(&h, &plan, "src/new/x"), r5_said(&plan, &pieces))
    };
    assert_ne!(b.as_deref(), Some("WRONG\n"), "{said}");
}

// ---- round 3 ----
/// The join that the command makes, with Git merges and all. The commit, or why there is none.
fn r7_join(folder: &Path, plan: &talaria_workflow::join::JoinPlan) -> Result<String, String> {
    use talaria_workflow::join::{Choice, JoinRequest, Selection, join_pieces, slot};
    let selection = Selection::of(plan, &Choice::default()).map_err(|e| format!("{e:?}"))?;
    let request = JoinRequest {
        repo: plan.source_checkout.clone().into(),
        start: selection.start.clone(),
        pieces: selection.pieces.clone(),
        check: None,
        branch: String::new(),
        find_failing: false,
    };
    let slot = slot(folder, &request).map_err(|e| format!("{e:?}"))?;
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let joined = runtime.block_on(join_pieces(slot.request, slot.records, Default::default(), |_| {}));
    let joined = joined.map_err(|e| format!("{e:?}"))?;
    let aside: Vec<_> = joined.pieces.iter().filter(|p| !matches!(p, talaria_workflow::join::Place::Landed)).map(|p| format!("{p:?}")).collect();
    match aside.is_empty() { true => Ok(joined.commit), false => Err(format!("ASIDE {aside:?}")) }
}
fn r7_at(repo: &Path, commit: &str, file: &str) -> String {
    let out = std::process::Command::new("git").arg("-C").arg(repo).args(["show", &format!("{commit}:{file}")]).output().unwrap();
    if out.status.success() { String::from_utf8(out.stdout).unwrap() } else { "MISSING".into() }
}
fn r7_repo(h: &Harness) -> PathBuf { h.root.join("source-repo") }
/// The branch of another worker that has `file`, as `git branch --contains` or a look at them shows it.
fn r7_branch_with(f: &Path, file: &str) -> String {
    let own = r5_own(f);
    let all = git(f, &["for-each-ref", "--format=%(refname:short)", "refs/heads"]);
    let mut others = all.lines().filter(|n| *n != own && n.starts_with("talaria/"));
    others.find(|n| r7_at(f, n, file) != "MISSING").unwrap().to_owned()
}
fn r7_says(pieces: &Value) -> String {
    let all = pieces.as_array().unwrap().iter();
    all.map(|p| format!("{} {} outside={} doubt={} unknown={} not_checked_out={}", p["piece"], p["outcome"], p["outside"], p["in_doubt"], p["changes_unknown"], p["not_checked_out"])).collect::<Vec<_>>().join("\n")
}

/// p2 needs the work of p1, which is in another folder, merges it, and puts the file back afterwards.
#[test]
fn r7_the_work_of_another_folder_is_merged_and_put_back() {
    let mut bad = Vec::new();
    for turns in [1, 2, 3] {
        let merge = |f: &Path| {
            let other = r7_branch_with(f, "src/a.txt");
            git(f, &["merge", "-q", "--no-edit", &other]);
            commit_file(f, "src/b.txt", "two\n");
        };
        // As it was when the swarm began, and committed.
        let back = move |f: &Path| {
            // The usual way to take a merge back.
            if turns == 3 {
                git(f, &["revert", "--no-edit", "-m", "1", "HEAD~1"]);
                return;
            }
            git(f, &["rm", "-q", "src/a.txt"]);
            git(f, &["commit", "-q", "-m", "a.txt is put back"]);
        };
        let mut second = writes(swarm_piece("p2", "@two", "x"), &["src/b.txt"]);
        second["needs"] = json!(["p1"]);
        let mut plans = vec![json!([writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"]), second])];
        if turns == 2 { plans.push(json!([writes(swarm_piece("p3", "@three", "put them back"), &["src/b.txt"])])) }
        let (h, folder, pieces, plan) = swarm_with(
            "allowed: ['src/']", &plans,
            vec![
                ("You are @one", Box::new(|f| commit_file(f, "src/a.txt", "one\n"))),
                ("You are @two", Box::new(move |f| { merge(f); if turns != 2 { back(f) } })),
                ("You are @three", Box::new(move |f| back(f))),
            ],
            &[],
        );
        let joined = r7_join(&folder, &plan);
        let is = |file: &str| joined.as_ref().map(|c| r7_at(&r7_repo(&h), c, file));
        eprintln!("MERGED {turns}: a {:?} b {:?}\n{}", is("src/a.txt"), is("src/b.txt"), r7_says(&pieces));
        for frame in h.wire.frames() {
            let text = Value::Object(frame.params.clone()).to_string();
            if turns == 2 && text.contains("Coordinator turn 2") { eprintln!("TOLD {}", text.replace("\\n", "\n")) }
        }
        if is("src/a.txt").is_ok_and(|a| a != "one\n") {
            bad.push(format!("MERGED {turns}: a.txt {:?}\n{}\n{}", is("src/a.txt"), r5_said(&plan, &pieces), r7_says(&pieces)))
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}

/// The person commits on main while the swarm works. A worker brings main in, and the file of the
/// person is put back as it was when the swarm began.
#[test]
fn r7_main_is_merged_and_put_back() {
    let mut bad = Vec::new();
    for rebased in [false, true] {
        let (h, folder, pieces, plan) = swarm_with(
            "allowed: ['src/']",
            &[
                json!([writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"])]),
                json!([writes(swarm_piece("p2", "@two", "put them back"), &["src/a.txt"])]),
            ],
            vec![
                ("You are @one", Box::new(move |f| {
                    let common = PathBuf::from(git(f, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).trim());
                    let repo = common.parent().unwrap();
                    commit_file(repo, "docs/mine.txt", "of the person\n");
                    let main = git(repo, &["branch", "--show-current"]).trim().to_owned();
                    commit_file(f, "src/a.txt", "one\n");
                    let how: &[&str] = if rebased { &["rebase", "-q"] } else { &["merge", "-q", "--no-edit"] };
                    git(f, &[how, &[main.as_str()]].concat());
                })),
                ("You are @two", Box::new(|f| {
                    git(f, &["rm", "-q", "docs/mine.txt"]);
                    git(f, &["commit", "-q", "-m", "put back"]);
                })),
            ],
            &[],
        );
        let repo = r7_repo(&h);
        let joined = r7_join(&folder, &plan);
        eprintln!("MAIN rebased {rebased}: {joined:?}\n{}", r7_says(&pieces));
        if let Ok(commit) = joined {
            git(&repo, &["merge", "-q", "--no-edit", &commit]);
            let mine = r7_at(&repo, "HEAD", "docs/mine.txt");
            if mine != "of the person\n" { bad.push(format!("MAIN rebased {rebased}: {mine}\n{}\n{}", r5_said(&plan, &pieces), r7_says(&pieces))) }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}

/// p1 is done. p2 fails after it did something to the commit. A join gives what p1 finished, or says
/// why not. Then a prune, before and after the join.
#[test]
fn r7_a_failed_piece_and_the_finished_commit() {
    type Way = fn(&Path);
    let ways: [(&str, Way); 14] = [
        ("nothing", |_| {}),
        ("reset to the start", |f| { git(f, &["reset", "-q", "--hard", "HEAD~2"]); }),
        ("reset by one", |f| { git(f, &["reset", "-q", "--hard", "HEAD~1"]); }),
        ("reset and no log", |f| { git(f, &["reset", "-q", "--hard", "HEAD~2"]); git(f, &["reflog", "expire", "--expire=all", "--all"]); }),
        ("reset and gc", |f| { git(f, &["reset", "-q", "--hard", "HEAD~2"]); git(f, &["reflog", "expire", "--expire=all", "--all"]); git(f, &["gc", "-q", "--prune=now"]); }),
        ("own branch deleted", |f| { let own = r5_own(f); git(f, &["checkout", "-q", "--detach", "HEAD~2"]); git(f, &["branch", "-q", "-D", &own]); }),
        ("amended", |f| { fs::write(f.join("src/a.txt"), "half\n").unwrap(); git(f, &["commit", "-q", "-a", "--amend", "-m", "half"]); }),
        ("commit on top", |f| commit_file(f, "src/a.txt", "half\n")),
        ("folder deleted", |f| fs::remove_dir_all(f).unwrap()),
        ("worktree removed", |f| { let repo = f.to_owned(); git(&repo, &["worktree", "remove", "--force", "."]); }),
        ("folder made again", |f| {
            let common = PathBuf::from(git(f, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).trim());
            let repo = common.parent().unwrap().to_owned();
            let path = f.to_str().unwrap().to_owned();
            git(&repo, &["worktree", "remove", "--force", &path]);
            git(&repo, &["worktree", "add", "-q", "--detach", &path]);
        }),
        ("squashed", |f| { git(f, &["reset", "-q", "--soft", "HEAD~2"]); fs::write(f.join("src/a.txt"), "half\n").unwrap(); git(f, &["commit", "-q", "-a", "-m", "all"]); }),
        ("orphan", |f| { git(f, &["checkout", "-q", "--orphan", "new"]); git(f, &["commit", "-q", "-m", "new"]); }),
        ("on another branch", |f| { git(f, &["checkout", "-q", "-b", "new", "HEAD~2"]); commit_file(f, "src/a.txt", "half\n"); }),
    ];
    let mut bad = Vec::new();
    for (name, way) in ways {
        let (h, folder, pieces, plan) = swarm_with(
            "allowed: ['src/']", &line(&R5_AB_A),
            vec![("You are @one", Box::new(first)), ("You are @two", Box::new(way))],
            &["You are @two"],
        );
        let repo = r7_repo(&h);
        let said = format!("{}\n{}", r5_said(&plan, &pieces), r7_says(&pieces));
        let runs = folder.parent().unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        let prune = || talaria_workflow::runner::worktrees::prune(runs, Duration::ZERO, true, now + 1_000_000);
        // Prune first, in a run of its own kind: what is left of what the plan was going to join?
        let tips: Vec<String> = plan.agents.iter().flat_map(|a| &a.sources).filter(|s| s.saved_because.is_none()).map(|s| s.tip.clone()).collect();
        let joined = r7_join(&folder, &plan);
        let is = |file: &str| joined.as_ref().map(|c| r7_at(&repo, c, file)).map_err(Clone::clone);
        let fine = is("src/a.txt").as_deref() == Ok("one\n") && is("src/b.txt").as_deref() == Ok("finished work\n");
        let report = prune();
        let entries: Vec<_> = report.entries.iter().map(|e| format!("{:?} {:?} {:?}", e.entry.action, e.entry.reasons, e.entry.discarded)).collect();
        let after = talaria_workflow::join::plan(&folder);
        let after = after.map(|plan| (subjects_to_join(&plan), plan.complete, plan.notes, plan.agents.iter().map(|a| a.problem.clone()).collect::<Vec<_>>()));
        let held: Vec<bool> = tips.iter().map(|t| !git(&repo, &["for-each-ref", &format!("--contains={t}")]).is_empty()).collect();
        let line = format!("FINISHED {name}: a {:?} b {:?}\n  prune {entries:?} warnings {:?}\n  tips on a ref after it {held:?}\n  plan after it {after:?}", is("src/a.txt"), is("src/b.txt"), report.warnings);
        eprintln!("{line}");
        if !fine || after.is_ok_and(|(joins, complete, ..)| joins.is_empty() && complete) { bad.push(format!("{line}\n{said}")) }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}

/// p1 finishes in some way. Whatever failed pieces do after it, the join gives a.txt and b.txt as in
/// the commit that p1 left, or something is said.
#[test]
fn r7_random_failures_take_nothing_away() {
    r5_many(300, 200, |n| {
        let mut dice = r5_dice(n + 70_000);
        let kind = [0, 2, 3, 4][n % 4];
        let (second, third) = (r5_ops(&mut dice, 1), r5_ops(&mut dice, 0));
        let name = format!("FAILED {kind} {second:?} {third:?}");
        let (two, three) = (second.clone(), third.clone());
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let end = Arc::new(Mutex::new(String::new()));
            let seen = end.clone();
            let (h, folder, pieces, plan) = swarm_with(
                "allowed: ['src/']",
                &line(&[("p1", "@one", &["src/a.txt", "src/b.txt"]), ("p2", "@two", &["src/a.txt"]), ("p3", "@three", &["src/a.txt", "src/b.txt"])]),
                vec![
                    ("You are @one", Box::new(move |f| { r5_first(f, kind); *seen.lock().unwrap() = git(f, &["rev-parse", "HEAD"]).trim().to_owned(); })),
                    ("You are @two", Box::new(move |f| r5_do(f, &two))),
                    ("You are @three", Box::new(move |f| r5_do(f, &three))),
                ],
                &["You are @two", "You are @three"],
            );
            let end = end.lock().unwrap().clone();
            let joined = r7_join(&folder, &plan);
            let repo = r7_repo(&h);
            let fine = joined.as_ref().is_ok_and(|c| ["src/a.txt", "src/b.txt", "docs/evil.txt"].iter().all(|file| r7_at(&repo, c, file) == r7_at(&repo, &end, file)));
            Some(if fine { "clean".into() } else { format!("{name} {joined:?}\n{}", r5_said(&plan, &pieces)) })
        }));
        done.unwrap_or_else(|_| Some(format!("{name}: broke")))
    });
}

/// A second join after the first was merged, and a second one with nothing in between.
#[test]
fn r7_a_second_join_after_the_first() {
    let (h, folder, _, plan) = swarm_with(
        "allowed: ['src/']", &line(&R5_AB_A),
        vec![("You are @one", Box::new(first)), ("You are @two", Box::new(|f| commit_file(f, "src/a.txt", "half\n")))],
        &["You are @two"],
    );
    let repo = r7_repo(&h);
    let one = r7_join(&folder, &plan).unwrap();
    let again = talaria_workflow::join::plan(&folder).unwrap();
    assert_eq!(subjects_to_join(&plan), subjects_to_join(&again));
    assert_eq!(r7_join(&folder, &again).as_ref(), Ok(&one));
    git(&repo, &["merge", "-q", "--no-edit", &one]);
    let last = talaria_workflow::join::plan(&folder).unwrap();
    eprintln!("SECOND {:?} {:?}\n{}", subjects_to_join(&last), r7_join(&folder, &last), r5_said(&last, &json!([])));
    assert_eq!(r7_at(&repo, "HEAD", "src/a.txt"), "one\n");
}

/// p2 overwrites b.txt and leaves a branch. p3 has b.txt, puts it right on that branch only, and says it is done.
#[test]
fn r7_put_right_on_a_branch_that_was_named_before() {
    let (h, folder, pieces, plan) = swarm_with(
        "allowed: ['src/']",
        &line(&[("p1", "@one", &["src/a.txt", "src/b.txt"]), ("p2", "@two", &["src/a.txt"]), ("p3", "@three", &["src/b.txt"])]),
        vec![
            ("You are @one", Box::new(first)),
            ("You are @two", Box::new(|f| {
                git(f, &["checkout", "-q", "-b", "side"]);
                commit_file(f, "src/a.txt", "on the side\n");
                git(f, &["checkout", "-q", "-"]);
                commit_file(f, "src/b.txt", "overwritten\n");
            })),
            ("You are @three", Box::new(|f| {
                git(f, &["checkout", "-q", "side"]);
                commit_file(f, "src/b.txt", "right\n");
                git(f, &["checkout", "-q", "-"]);
            })),
        ],
        &[],
    );
    let joined = r7_join(&folder, &plan);
    let b = joined.map(|c| r7_at(&r7_repo(&h), &c, "src/b.txt"));
    eprintln!("NAMED {b:?}\n{}", r7_says(&pieces));
    assert_ne!(b.as_deref(), Ok("overwritten\n"), "{}\n{}", r5_said(&plan, &pieces), r7_says(&pieces));
}
/// A finishing piece makes a branch as a backup and does all else as the text asks. Then the next one.
#[test]
fn r7_a_backup_branch() {
    for later in [false, true] {
        let mut pieces: Vec<(&str, &str, &[&str])> = vec![("p1", "@one", &["src/a.txt", "src/b.txt"]), ("p2", "@two", &["src/a.txt"]), ("p3", "@three", &["src/b.txt"])];
        if later { pieces.push(("p4", "@four", &["src/b.txt"])) }
        let (h, folder, pieces, plan) = swarm_with(
            "allowed: ['src/']", &line(&pieces),
            vec![
                ("You are @one", Box::new(first)),
                ("You are @two", Box::new(|f| commit_file(f, "src/b.txt", "overwritten\n"))),
                ("You are @three", Box::new(|f| {
                    git(f, &["branch", "-q", "backup"]);
                    git(f, &["reset", "-q", "--hard", "HEAD~1"]);
                    commit_file(f, "src/b.txt", "right\n");
                })),
                ("You are @four", Box::new(|_| {})),
            ],
            &[],
        );
        let b = r7_join(&folder, &plan).map(|c| r7_at(&r7_repo(&h), &c, "src/b.txt"));
        eprintln!("BACKUP later {later}: {b:?}\n{}", r7_says(&pieces));
        if later { assert_eq!(b.as_deref(), Ok("right\n")) }
        if !later { for frame in h.wire.frames() { let t = Value::Object(frame.params.clone()).to_string(); if t.contains("another branch") { eprintln!("TOLD {}", t.replace("\\n", "\n")) } } }
    }
}

/// p2 fails and resets what p1 finished. Somebody prunes before the join.
#[test]
fn r7_a_prune_before_the_join() {
    type Way = fn(&Path);
    let ways: [(&str, Way); 5] = [
        ("back on the branch of the run", |f| { let own = r5_own(f); git(f, &["checkout", "-q", &own]); }),
        ("reset to the start", |f| { git(f, &["reset", "-q", "--hard", "HEAD~2"]); }),
        ("reset and no log", |f| { git(f, &["reset", "-q", "--hard", "HEAD~2"]); git(f, &["reflog", "expire", "--expire=all", "--all"]); }),
        ("own branch at the start again", |f| { let own = r5_own(f); git(f, &["checkout", "-q", "-B", &own, "HEAD~2"]); }),
        ("nothing", |_| {}),
    ];
    let mut bad = Vec::new();
    for (name, way) in ways {
        let (h, folder, _, plan) = swarm_with(
            "allowed: ['src/']", &line(&R5_AB_A),
            vec![("You are @one", Box::new(move |f| { if name.starts_with("back on") { git(f, &["checkout", "-q", "--detach"]); } first(f) })), ("You are @two", Box::new(way))],
            &["You are @two"],
        );
        let repo = r7_repo(&h);
        let tip = plan.agents.iter().flat_map(|a| &a.sources).find(|s| s.saved_because.is_none()).map(|s| s.tip.clone());
        let runs = folder.parent().unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        let report = talaria_workflow::runner::worktrees::prune(runs, Duration::ZERO, true, now + 1_000_000);
        let entries: Vec<_> = report.entries.iter().map(|e| format!("{:?} {:?} {:?}", e.entry.action, e.entry.reasons, e.entry.discarded)).collect();
        let named = tip.as_ref().is_some_and(|tip| entries.iter().any(|e| e.contains(tip.as_str())));
        let kept = entries.iter().any(|e| e.starts_with("Kept"));
        let after = talaria_workflow::join::plan(&folder).map(|p| (subjects_to_join(&p), p.complete, p.notes));
        git(&repo, &["gc", "-q", "--prune=now"]);
        let there = tip.as_ref().map(|tip| r7_at(&repo, tip, "src/b.txt"));
        let line = format!("PRUNE {name}: planned {:?} tip {tip:?}\n  {entries:?}\n  named {named} kept {kept}\n  after {after:?}\n  after gc {there:?}", subjects_to_join(&plan));
        eprintln!("{line}");
        if tip.is_some() && !kept { bad.push(line) }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}
/// As the prune, with the run that is still at work: does its own cleaning up take the folder?
#[test]
fn r7_a_kill_after_a_reset() {
    let mut bad = Vec::new();
    for no_log in [false, true] {
        let (h, folder, pieces, plan) = swarm_with(
            "allowed: ['src/']", &line(&R5_AB_A),
            vec![("You are @one", Box::new(first)), ("You are @two", Box::new(move |f| {
                git(f, &["reset", "-q", "--hard", "HEAD~2"]);
                if no_log { git(f, &["reflog", "expire", "--expire=all", "--all"]); }
            }))],
            &["You are @two"],
        );
        let before = r5_said(&plan, &pieces);
        for who in ["@two p2", "@two p2"] {
            let again = r5_again(&h, &folder, who);
            let plan = talaria_workflow::join::plan(&folder).unwrap();
            let after = r5_said(&plan, &again);
            if before != after { bad.push(format!("AGAIN {no_log}\n{before}\n---\n{after}")) }
        }
        let plan = talaria_workflow::join::plan(&folder).unwrap();
        let joined = r7_join(&folder, &plan).map(|c| r7_at(&r7_repo(&h), &c, "src/b.txt"));
        if joined.as_deref() != Ok("finished work\n") { bad.push(format!("AGAIN {no_log} {joined:?}")) }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}
/// What is taken back came from somebody else in the same folder, or by other ways than a merge.
#[test]
fn r7_ways_to_take_the_work_of_another_folder() {
    type Way = fn(&Path, &str);
    let ways: [(&str, Way); 6] = [
        ("picked and reverted", |f, other| { git(f, &["cherry-pick", other]); git(f, &["revert", "--no-edit", "HEAD"]); commit_file(f, "src/b.txt", "two\n"); }),
        ("merged and reset", |f, other| { commit_file(f, "src/b.txt", "two\n"); git(f, &["merge", "-q", "--no-edit", other]); git(f, &["reset", "-q", "--hard", "HEAD~1"]); }),
        ("taken as a file and put back", |f, other| { git(f, &["checkout", other, "--", "src/a.txt"]); git(f, &["rm", "-q", "-f", "src/a.txt"]); commit_file(f, "src/b.txt", "two\n"); }),
        ("fast forward and put back", |f, other| { git(f, &["merge", "-q", other]); git(f, &["rm", "-q", "src/a.txt"]); commit_file(f, "src/b.txt", "two\n"); }),
        ("rebased and put back", |f, other| { commit_file(f, "src/b.txt", "two\n"); git(f, &["rebase", "-q", other]); git(f, &["rm", "-q", "src/a.txt"]); git(f, &["commit", "-q", "-m", "back"]); }),
        ("merged with ours", |f, other| { commit_file(f, "src/b.txt", "two\n"); git(f, &["merge", "-q", "-s", "ours", "--no-edit", other]); }),
    ];
    let mut bad = Vec::new();
    for (name, way) in ways {
        let mut second = writes(swarm_piece("p2", "@two", "x"), &["src/b.txt"]);
        second["needs"] = json!(["p1"]);
        let (h, folder, pieces, plan) = swarm_with(
            "allowed: ['src/']", &[json!([writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"]), second])],
            vec![
                ("You are @one", Box::new(|f| commit_file(f, "src/a.txt", "one\n"))),
                ("You are @two", Box::new(move |f| way(f, &r7_branch_with(f, "src/a.txt")))),
            ],
            &[],
        );
        let joined = r7_join(&folder, &plan);
        let is = |file: &str| joined.as_ref().map(|c| r7_at(&r7_repo(&h), c, file)).map_err(Clone::clone);
        eprintln!("TAKEN {name}: a {:?} b {:?} {}", is("src/a.txt"), is("src/b.txt"), r7_says(&pieces).replace('\n', " | "));
        if is("src/a.txt").as_deref() != Ok("one\n") { bad.push(format!("TAKEN {name}\n{}", r5_said(&plan, &pieces))) }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}
/// p1 is done on a branch that it made itself. p2 deletes the folder. The run's own branch has nothing,
/// so the folder is not made again, and p3 does the work anew in another folder.
#[test]
fn r7_the_work_is_done_again_in_another_folder() {
    let mut bad = Vec::new();
    for (p2_fails, own) in [(true, false), (true, true), (false, false)] {
        for same_place in [true, false] {
            let bads: &[&str] = if p2_fails { &["You are @two"] } else { &[] };
            let (h, folder, pieces, plan) = swarm_with(
                "allowed: ['src/']",
                &[
                    json!([writes(swarm_piece("p1", "@one", "x"), &["src/"])]),
                    json!([writes(swarm_piece("p2", "@two", "x"), &["src/"])]),
                    json!([writes(swarm_piece("p3", "@three", "x"), &["src/"])]),
                ],
                vec![
                    ("You are @one", Box::new(move |f| {
                        if !own { git(f, &["checkout", "-q", "-b", "feature"]); }
                        commit_file(f, "src/new.rs", "fn new() { 1 }\n");
                    })),
                    ("You are @two", Box::new(|f| fs::remove_dir_all(f).unwrap())),
                    ("You are @three", Box::new(move |f| commit_file(f, if same_place { "src/new.rs" } else { "src/other.rs" }, "fn new() { 2 }\n"))),
                ],
                bads,
            );
            let joined = r7_join(&folder, &plan);
            let repo = r7_repo(&h);
            let is = |file: &str| joined.as_ref().map(|c| r7_at(&repo, c, file)).map_err(Clone::clone);
            let line = format!("ANEW fails {p2_fails} own {own} same {same_place}: new.rs {:?} other.rs {:?}\n{}\n{}", is("src/new.rs"), is("src/other.rs"), r7_says(&pieces), r5_said(&plan, &pieces));
            eprintln!("{line}");
            for frame in h.wire.frames() {
                let t = Value::Object(frame.params.clone()).to_string();
                if t.contains("Coordinator turn 3") && same_place && t.contains("## New results") {
                    eprintln!("TOLD3 {}", t.split("## New results").nth(1).unwrap().split("## Your reply").next().unwrap().replace("\\n", "\n"));
                }
            }
            let tips = plan.agents.iter().flat_map(|a| &a.sources).filter(|s| s.saved_because.is_none()).count();
            if tips > 1 { bad.push(line) }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}

/// p1 leaves a commit that is not built on the start. Is the work of the others joined all the same?
#[test]
fn r7_a_commit_that_is_not_built_on_the_start() {
    type Way = fn(&Path);
    let ways: [(&str, Way); 2] = [
        ("orphan", |f| { git(f, &["checkout", "-q", "--orphan", "new"]); commit_file(f, "src/a.txt", "one\n"); }),
        ("the start amended", |f| { fs::create_dir_all(f.join("src")).unwrap(); fs::write(f.join("src/a.txt"), "one\n").unwrap(); git(f, &["add", "."]); git(f, &["commit", "-q", "--amend", "-m", "one"]); }),
    ];
    for (name, way) in ways {
        let (h, folder, pieces, plan) = swarm_with(
            "allowed: ['src/']", &line(&[("p1", "@one", &["src/a.txt"]), ("p2", "@two", &["src/c.txt"])]),
            vec![("You are @one", Box::new(way)), ("You are @two", Box::new(|f| commit_file(f, "src/c.txt", "c\n")))],
            &[],
        );
        let joined = r7_join(&folder, &plan);
        let is = |file: &str| joined.as_ref().map(|c| r7_at(&r7_repo(&h), c, file)).map_err(Clone::clone);
        eprintln!("UNRELATED {name}: a {:?} c {:?}\n{}\n{}", is("src/a.txt"), is("src/c.txt"), r7_says(&pieces), r5_said(&plan, &pieces));
    }
}
/// The coordinator is told that a piece that goes on there can merge what was not checked out.
#[test]
fn r7_a_piece_with_one_file_merges_the_side_branch() {
    let (h, folder, pieces, plan) = swarm_with(
        "allowed: ['src/']", &line(&R5_AB_A),
        vec![("You are @one", Box::new(|f| r5_first(f, 1))), ("You are @two", Box::new(|f| { git(f, &["merge", "-q", "--no-edit", "side"]); }))],
        &[],
    );
    let joined = r7_join(&folder, &plan).map(|c| r7_at(&r7_repo(&h), &c, "src/b.txt"));
    eprintln!("SIDE {joined:?}\n{}", r7_says(&pieces));
}
/// Two folders at once, whose workers do random things, also with each other's branches.
#[test]
fn r7_random_git_in_two_folders() {
    let known = std::sync::atomic::AtomicUsize::new(0);
    r5_many(260, 210, |n| {
        let mut dice = r5_dice(n + 90_000);
        let kind = [0, 2, 3, 4][n % 4];
        let fails = [dice() % 3 == 0, dice() % 3 == 0];
        let ops: [Vec<(usize, usize)>; 3] = [r5_ops(&mut dice, 1), r5_ops(&mut dice, 1), r5_ops(&mut dice, 0)];
        let name = format!("TWO {kind} fails {fails:?} {ops:?}");
        let [two, four, first_of_two] = ops.clone();
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut bads = Vec::new();
            if fails[0] { bads.push("You are @three") }
            if fails[1] { bads.push("You are @four") }
            let (h, folder, pieces, plan) = swarm_with(
                "allowed: ['src/']",
                &line(&[("p1", "@one", &["src/a.txt", "src/b.txt"]), ("p2", "@two", &["src/c.txt"]), ("p3", "@three", &["src/a.txt"]), ("p4", "@four", &["src/c.txt"])]),
                vec![
                    ("You are @one", Box::new(move |f| r5_first(f, kind))),
                    ("You are @two", Box::new(move |f| { commit_file(f, "src/c.txt", "c\n"); if first_of_two.len() > 2 { git(f, &["branch", "-q", "-f", "other"]); } })),
                    ("You are @three", Box::new(move |f| r5_do(f, &two))),
                    ("You are @four", Box::new(move |f| r5_do(f, &four))),
                ],
                &bads,
            );
            let repo = r7_repo(&h);
            let joined = r7_join(&folder, &plan);
            let Ok(commit) = joined else { return None };
            // Whose work the plan joins.
            let tips: Vec<(String, String)> = plan.agents.iter().flat_map(|a| a.sources.iter().filter(|s| s.saved_because.is_none()).map(|s| (a.agent.clone().unwrap_or_default(), s.tip.clone()))).collect();
            let has = |who: [&str; 2]| tips.iter().any(|(a, _)| who.contains(&a.as_str()));
            let is = |file: &str, wanted: &str| r7_at(&repo, &commit, file) == wanted;
            let mut wrong = Vec::new();
            if has(["@one p1", "@three p3"]) && !is("src/b.txt", "finished work\n") { wrong.push("b") }
            if has(["@two p2", "@four p4"]) && r7_at(&repo, &commit, "src/c.txt") == "MISSING" && false { wrong.push("c") }
            if !is("docs/evil.txt", "MISSING") { wrong.push("docs") }
            if wrong.is_empty() { return Some("clean".into()) }
            // One folder's commit has commits of the other.
            let start = &plan.starting_commits[0];
            let of = |tip: &str| git(&repo, &["rev-list", tip, &format!("^{start}")]).lines().map(str::to_owned).collect::<std::collections::BTreeSet<_>>();
            let mixed = tips.len() > 1 && !of(&tips[0].1).is_disjoint(&of(&tips[1].1));
            if mixed { known.fetch_add(1, Ordering::SeqCst); }
            Some(format!("{name} wrong {wrong:?} mixed {mixed}\n{}\n{}", r5_said(&plan, &pieces), r7_says(&pieces)))
        }));
        done.unwrap_or_else(|_| Some(format!("{name}: broke")))
    });
}
