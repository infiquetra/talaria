use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
    time::Instant,
};

use futures::future::{BoxFuture, poll_fn};
use rquickjs::{
    AsyncContext, AsyncRuntime, Ctx, Function, Object, Persistent, Promise, Value as JsValue,
    context::EvalOptions,
    loader::{BuiltinLoader, ImportAttributes, Resolver},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::{
    types::{Backend, failure},
    *,
};
use crate::journal::ResolutionSource;
use crate::swarm::{
    Decision, SwarmTurn,
    charter::{Charter, by_role},
    land::Landed,
    route::TurnEnd,
    state::{Action, Swarm},
    wishes::Wish,
};

pub(super) const ROOT_PREFIX: &str = "(async function () {\"use strict\";";
const CHILD_PREFIX: &str = "(swarm => async function (agent, parallel, pipeline, phase, log, args, budget, workflow, now, random, cutShort) {\"use strict\";";

struct NoModules(Arc<AtomicBool>);
impl Resolver for NoModules {
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        self.0.store(true, Ordering::Relaxed);
        Err(rquickjs::Error::new_resolving(base, name))
    }
}

fn compile<'js>(
    ctx: Ctx<'js>,
    body: String,
    filename: String,
    child: bool,
) -> rquickjs::Result<JsValue<'js>> {
    let source = if child {
        format!("{CHILD_PREFIX}{body}\n}})")
    } else {
        format!("{ROOT_PREFIX}{body}\n}})()")
    };
    let mut options = EvalOptions::default();
    options.filename = Some(filename);
    ctx.eval_with_options(source, options)
}

/// What the script reads of its budget.
#[derive(Default)]
struct Readings {
    /// Since the last swarm opened.
    made: BudgetReadings,
    /// The recorded swarm that has still to open again, and what was read before it. Until all are
    /// open the script is handed that, because what it asks for can depend on it.
    recorded: Option<(u32, BudgetReadings)>,
}
struct Bridge {
    messages: mpsc::UnboundedSender<Value>,
    backend: Backend,
    resolver: Arc<dyn WorkflowResolver>,
    seed: u64,
    readings: Arc<Mutex<Readings>>,
    /// Why the run ends at once, also in the middle of a script that never waits.
    stopped: Arc<OnceLock<RunOutcome>>,
    turn: Arc<Mutex<Instant>>,
}
impl Bridge {
    fn budget(&self) -> Result<BudgetSnapshot, RunOutcome> {
        let real = self.backend.budget();
        if !valid_budget(real) {
            return Err(failure("Error", "backend budget snapshot is invalid"));
        }
        let Ok(mut readings) = self.readings.lock() else {
            return Ok(real);
        };
        let read = match &readings.recorded {
            Some((swarm, before)) => before.at(readings.made.reads).ok_or_else(|| {
                let what = "the script reads the budget where the recorded run did not";
                edited(what, *swarm)
            })?,
            None => real,
        };
        readings.made.push(read);
        Ok(read)
    }
    fn call(&self, op: &str, text: &str) -> String {
        let value: Value = match serde_json::from_str(text) {
            Ok(value) => value,
            Err(_) => return "null".into(),
        };
        match op {
            "send" => {
                let _ = self.messages.send(value);
                "null".into()
            }
            "budget" => {
                let read = self.budget().unwrap_or_else(|outcome| {
                    let _ = self.stopped.set(outcome);
                    BudgetSnapshot::default()
                });
                json!(read).to_string()
            }
            "random" => {
                let path = strings(&value["path"]).join("/");
                let key = value["key"].as_str().unwrap_or_default();
                let mut hash = Sha256::new();
                hash.update(self.seed.to_be_bytes());
                hash.update(path.as_bytes());
                hash.update([0]);
                hash.update(key.as_bytes());
                let digest = hash.finalize();
                let mut bytes = [0_u8; 8];
                bytes.copy_from_slice(&digest[..8]);
                let bits = u64::from_be_bytes(bytes) >> 11;
                json!(bits as f64 / (1_u64 << 53) as f64).to_string()
            }
            "resolve" => {
                let started = Instant::now();
                let result = self.resolve(&value);
                if let Ok(mut turn) = self.turn.lock() {
                    *turn += started.elapsed();
                }
                result.to_string()
            }
            _ => "null".into(),
        }
    }
    fn resolve(&self, value: &Value) -> Value {
        let reference = &value["reference"];
        let (reference, prefix, display) = if let Some(name) = reference["name"].as_str() {
            (WorkflowRef::Name(name.into()), "name", name)
        } else {
            let path = reference["script_path"].as_str().unwrap_or_default();
            (WorkflowRef::ScriptPath(path.into()), "path", path)
        };
        let source = match self.resolver.resolve(&reference) {
            Ok(source) => source,
            Err(e) => {
                return json!({"error":{"name":"WorkflowNotFoundError","message":format!("workflow `{display}` not found: {e}")}});
            }
        };
        match parse_script(&source) {
            Err(e) => {
                json!({"error":{"name":"WorkflowScriptError","message":format!("workflow `{display}`: {e}")}})
            }
            Ok(parsed) => {
                let digest = hex::encode(Sha256::digest(canonical(&value["args"]).as_bytes()));
                json!({"body":parsed.body,"filename":format!("{}.js",parsed.meta.name),"meta":parsed.meta,"warnings":parsed.warnings,
                    "path":[format!("{prefix}:{display}@{}", &digest[..12])], "display":display})
            }
        }
    }
}

/// The script does something else than the recorded run before it has opened all its swarms. What
/// those were asked would no longer be what the journal has.
fn edited(what: &str, swarm: u32) -> RunOutcome {
    failure(
        "SwarmReplayError",
        format!(
            "{what}, and swarm {swarm} has still to open again. What a run did before its last swarm opened cannot be changed, so nothing was started or paid for: undo that change, or start a new run. A resume without --script goes on with the last script that was not refused"
        ),
    )
}

fn valid_budget(b: BudgetSnapshot) -> bool {
    b.money_spent.is_finite()
        && b.money_spent >= 0.0
        && b.money_total.is_none_or(|n| n.is_finite() && n >= 0.0)
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn canonical(value: &Value) -> String {
    // Build sorted maps explicitly: another workspace crate may enable preserve_order.
    match value {
        Value::Object(map) => {
            let sorted: std::collections::BTreeMap<_, _> = map.iter().collect();
            format!(
                "{{{}}}",
                sorted
                    .into_iter()
                    .map(|(k, v)| format!("{}:{}", json!(k), canonical(v)))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
        Value::Array(values) => format!(
            "[{}]",
            values.iter().map(canonical).collect::<Vec<_>>().join(",")
        ),
        _ => value.to_string(),
    }
}

fn identity(request: &AgentRequest) -> String {
    let mut value = json!({"v":1,"workflow_path":request.workflow_path,"prompt":request.prompt});
    let opts = json!({"schema":request.schema,"tier":request.tier,"model":request.model,"provider":request.provider,
    "effort":request.effort,"profile":request.profile,"toolsets":request.toolsets,"skills":request.skills,
    "isolation":request.isolation,"max_turns":request.max_turns,"report_file":request.report_file,
    // An agent that is run again after it failed may leave other work to start from.
    "start_from":request.start_from.as_ref().map(|all| {
        all.iter().map(|one| json!([one.call_id, one.incomplete])).collect::<Vec<_>>()
    })});
    if let (Some(dst), Some(src)) = (value.as_object_mut(), opts.as_object()) {
        for (key, value) in src {
            if !value.is_null() {
                dst.insert(key.clone(), value.clone());
            }
        }
    }
    hex::encode(Sha256::digest(canonical(&value).as_bytes()))
}

/// The identity of a swarm's turn: which turn it is, on which route, and how many of the swarm's
/// turns had ended when it started. The words of its brief are left out: a version of Talaria
/// that words briefs differently must still find every turn that an earlier one paid for.
pub(crate) fn turn_id(request: &AgentRequest, ended: u32) -> CallId {
    let mut turn = json!({"v":1,"workflow_path":request.workflow_path,"swarm":request.swarm,"ended":ended,
        "tier":request.tier,"toolsets":request.toolsets,"isolation":request.isolation});
    // Only a route that is written out adds to it, so a turn on a tier keeps its identity.
    if let Some(model) = &request.model {
        turn["route"] = json!([model, request.provider, request.effort]);
    }
    CallId {
        digest: hex::encode(Sha256::digest(canonical(&turn).as_bytes())),
        occurrence: 0,
    }
}

/// Names what swarm `number` of a workflow asks the person for the `nth` time.
pub(crate) fn ask_key(workflow_path: &[String], number: u32, nth: u32) -> String {
    let ask = json!({"v":1,"workflow_path":workflow_path,"swarm":number,"ask":nth});
    hex::encode(Sha256::digest(canonical(&ask).as_bytes()))[..32].to_owned()
}

/// Why something cannot start: the name and the message of the error the script gets.
type Refusal = (&'static str, String);

struct Pending {
    /// The promise that waits for this call. A swarm's turns have none: the swarm takes them.
    id: u64,
    request: AgentRequest,
    future: Option<BoxFuture<'static, AgentOutcome>>,
    ready: Option<AgentOutcome>,
}
/// The swarm that is open. The promise of its `swarm()` call is `id`.
struct OpenSwarm {
    id: u64,
    number: u32,
    phase: Option<String>,
    rules: Swarm,
    /// Why no more of its turns can start. What runs is still delivered, then the call rejects.
    broke: Option<Refusal>,
    /// Joining finished work failed in this execution, and is not tried again in it.
    cannot_land: bool,
}
/// The turn of a swarm with this number, if it starts now.
fn start_of(session: u32, actions: &[Action]) -> Option<&AgentRequest> {
    actions.iter().find_map(|action| match action {
        Action::Start(request) => {
            let turn = request.swarm.as_deref()?;
            (turn.session == session).then_some(&**request)
        }
        _ => None,
    })
}
/// Tokens to wait for, and how many agents had been started by then. One that started since may
/// have to end at the same tokens.
type Mark = (u64, u32);
/// The agents with worktrees whose answers the script has, by their workflow and label.
type Ended = HashMap<(Vec<String>, String), Vec<Before>>;

struct State<'a> {
    config: &'a EngineConfig,
    backend: Backend,
    events: &'a mpsc::UnboundedSender<EngineEvent>,
    pending: Vec<Option<Pending>>,
    arrivals: VecDeque<usize>,
    /// Answers for the script that belong to no agent call.
    replies: VecDeque<Value>,
    occurrences: HashMap<String, u32>,
    ended: Ended,
    replay: HashMap<CallId, AgentOutcome>,
    replay_index: usize,
    ordered_replay: bool,
    /// Where each kept answer stands in the replay log. Only a run that has opened a swarm has
    /// this, because the swarm's goal can hold answers in the order they came.
    recorded: HashMap<CallId, usize>,
    /// Agents that an earlier execution started and that have no kept answer. They start once every
    /// recorded swarm is open again, so an edited script is refused before anything is paid.
    later: Vec<(u64, AgentRequest)>,
    readings: Arc<Mutex<Readings>>,
    count: u32,
    completion_seq: u64,
    stall_warned: bool,
    children: Vec<(u64, Vec<String>)>,
    swarm: Option<OpenSwarm>,
    /// Swarms opened so far.
    swarms: u32,
    /// Recorded swarm deliveries handed out so far.
    swarm_index: usize,
    /// What else the swarms were told in the recorded run, handed out so far.
    told_index: usize,
    /// The routes that were closed when an earlier execution ended were looked at.
    resumed: bool,
    /// The person is asked what the open swarm does now, and what they decided.
    asking: Option<BoxFuture<'static, Answered>>,
    /// What the person wants next, and what came.
    wishing: Option<BoxFuture<'static, Wish>>,
    has_wish: Option<Wish>,
    /// Whether what the person had left before was looked for.
    has_looked: bool,
    answered: Option<Answered>,
    /// The key of the question that these two are about.
    asks: Option<String>,
    /// What the backend joins now, and how that ended.
    landing: Option<BoxFuture<'static, Result<Landed, String>>>,
    has_landed: Option<Result<Landed, String>>,
    /// The tokens at which turns of the open swarm have to end for its final one, and what the
    /// budget read when they were used.
    share: Option<(Mark, BoxFuture<'static, BudgetSnapshot>)>,
    has_share: Option<BudgetSnapshot>,
    /// The time that the open swarm waits for.
    clock: Option<(i64, BoxFuture<'static, i64>)>,
    /// It is this time by now.
    time: Option<i64>,
    /// Why the run opens no more swarms.
    no_swarms: Option<Refusal>,
    /// Why the budget kept an agent from work in this execution.
    over_budget: Option<String>,
    fatal: Option<RunOutcome>,
}
impl<'a> State<'a> {
    fn emit(&self, event: EngineEvent) {
        let _ = self.events.send(event);
    }
    fn reject(&mut self, id: u64, name: &str, message: String) {
        self.replies
            .push_back(json!({"id":id,"error":{"name":name,"message":message}}));
    }
    fn message(&mut self, value: Value, stopping: bool) {
        let stopping = stopping || self.fatal.is_some();
        let id = value["id"].as_u64().unwrap_or_default();
        let path = strings(&value["workflow_path"]);
        match value["kind"].as_str() {
            Some("agent") if !stopping => self.agent(id, value["request"].clone()),
            Some("swarm") if !stopping => {
                let phase = value["phase"].as_str().map(str::to_owned);
                if let Err((name, message)) = self.open_swarm(id, &value["options"], phase, path) {
                    self.reject(id, name, message);
                }
            }
            Some("phase") => self.emit(EngineEvent::Phase {
                title: value["title"].as_str().unwrap_or_default().into(),
                workflow_path: path,
            }),
            Some("log") => self.emit(EngineEvent::Log {
                message: value["message"].as_str().unwrap_or_default().into(),
                workflow_path: path,
            }),
            Some("child_started") if !stopping => {
                if let Ok(meta) = serde_json::from_value(value["meta"].clone()) {
                    self.children.push((id, path.clone()));
                    self.emit(EngineEvent::ChildStarted {
                        workflow_path: path,
                        meta,
                        warnings: strings(&value["warnings"]),
                    });
                }
            }
            Some("child_finished") => {
                if let Some(index) = self.children.iter().position(|(child, _)| *child == id) {
                    self.children.remove(index);
                    self.emit(EngineEvent::ChildFinished {
                        workflow_path: path,
                        ok: value["ok"].as_bool().unwrap_or(false),
                    });
                }
            }
            _ => {}
        }
    }
    fn agent(&mut self, id: u64, mut value: Value) {
        let stalled = value.get("stallMs").is_some();
        if let Some(object) = value.as_object_mut() {
            if let Some(labels) = object.remove("start_from") {
                let path = strings(&object["workflow_path"]);
                match self.before(&path, strings(&labels)) {
                    Ok(before) => object.insert("start_from".into(), json!(before)),
                    Err(why) => {
                        let why = format!("agent(): startFrom: {why}");
                        return self.reject(id, "WorkflowOptionError", why);
                    }
                };
            }
            object.remove("stallMs");
            object.insert("call_id".into(), json!({"digest":"","occurrence":0}));
        }
        let mut request: AgentRequest = match serde_json::from_value(value) {
            Ok(request) => request,
            Err(error) => {
                self.reject(id, "WorkflowOptionError", format!("agent(): {error}"));
                return;
            }
        };
        if let Err(error) = crate::worktree::validate_report_option(&request) {
            self.reject(id, "WorkflowOptionError", format!("agent(): {error}"));
            return;
        }
        if stalled && !self.stall_warned {
            self.stall_warned = true;
            self.emit(EngineEvent::Log {
                message: "stallMs is ignored: Talaria does not restart stalled agents".into(),
                workflow_path: request.workflow_path.clone(),
            });
        }
        let digest = identity(&request);
        let occurrence = self.occurrences.get(&digest).copied().unwrap_or_default();
        request.call_id = CallId {
            digest: digest.clone(),
            occurrence,
        };
        match self.start(id, request) {
            Ok(()) => {
                self.occurrences.insert(digest, occurrence + 1);
            }
            Err((name, message)) => self.reject(id, name, message),
        }
    }
    /// The agents a script means by `labels`.
    fn before(&self, path: &[String], labels: Vec<String>) -> Result<Vec<Before>, String> {
        let find = |label: String| {
            let found = self.ended.get(&(path.to_vec(), label.clone()));
            match found.map(Vec::as_slice).unwrap_or_default() {
                [one] => Ok(one.clone()),
                [] => Err(format!(
                    "no agent called '{label}' that has a worktree of its own has ended; await it first"
                )),
                many => Err(format!(
                    "{} agents that ended are called '{label}'; give each a label of its own",
                    many.len()
                )),
            }
        };
        labels.into_iter().map(find).collect()
    }
    /// Start a call, or hand out its recorded outcome, unless the run may start no more agents.
    fn start(&mut self, id: u64, request: AgentRequest) -> Result<(), Refusal> {
        let known = &self.config.swarm_replay.known;
        // A swarm goes on from how its recorded turns end, so agents that an edited script starts
        // beside it cannot use up their places.
        let has_place = request.swarm.is_some() && known.contains(&request.call_id);
        if self.count >= self.config.max_agents && !has_place {
            let limit = self.config.max_agents;
            return Err((
                "AgentLimitError",
                format!("the run has started {limit} agents, the limit"),
            ));
        }
        if !self.replay.contains_key(&request.call_id) && self.next_swarm().is_some() {
            if known.contains(&request.call_id) {
                self.count += 1;
                self.later.push((id, request));
            } else {
                self.edited(format!(
                    "agent '{}' is not in the recorded run",
                    request.label
                ));
            }
            return Ok(());
        }
        self.begin(id, request)?;
        self.count += 1;
        Ok(())
    }
    /// Start a call that has its place under the agent limit, or hand out its recorded outcome.
    fn begin(&mut self, id: u64, request: AgentRequest) -> Result<(), Refusal> {
        let replayed = self.replay.contains_key(&request.call_id);
        if !replayed {
            let budget = self.backend.budget();
            if !valid_budget(budget) {
                let message = "backend budget snapshot is invalid";
                self.fatal = Some(failure("Error", message));
                return Err(("Error", message.into()));
            }
            // Hermes would go on with one that is refused here. It is stopped like any other.
            if let Some(reason) = exhausted(&budget)
                && !self.backend.is_under_way(&request)
            {
                // A refused call never starts, so it is reported here or nowhere.
                self.emit(EngineEvent::AgentRefused {
                    label: request.label.clone(),
                    phase: request.phase.clone(),
                    workflow_path: request.workflow_path.clone(),
                    reason: reason.clone(),
                });
                self.over_budget.get_or_insert_with(|| reason.clone());
                return Err(("BudgetExhaustedError", reason));
            }
        }
        self.emit(EngineEvent::AgentStarted {
            request: request.clone(),
            replayed,
        });
        let ready = self.replay.remove(&request.call_id);
        let future = if replayed {
            None
        } else {
            Some(self.backend.run_agent(request.clone()))
        };
        let index = self.pending.len();
        // An outcome with a recorded place waits for its turn.
        let arrived =
            replayed && !self.ordered_replay && !self.recorded.contains_key(&request.call_id);
        self.pending.push(Some(Pending {
            id,
            request,
            future,
            ready,
        }));
        if arrived {
            self.arrivals.push_back(index);
        }
        Ok(())
    }
    fn open_swarm(
        &mut self,
        id: u64,
        options: &Value,
        phase: Option<String>,
        workflow_path: Vec<String>,
    ) -> Result<(), Refusal> {
        let mut charter = Charter::parse(options).map_err(|why| ("WorkflowOptionError", why))?;
        if self.swarm.is_some() {
            let why = "swarm(): a run works on one swarm at a time; await the first one before you start another";
            return Err(("WorkflowOptionError", why.into()));
        }
        if let Some(refusal) = &self.no_swarms {
            return Err(refusal.clone());
        }
        let number = self.swarms + 1;
        let known = self.config.swarm_replay.opened.get(self.swarms as usize);
        if let Some(known) = known {
            charter = charter.as_recorded(&known.charter);
        }
        let left = match known {
            Some(known) => known.left,
            None => self.budget_now(),
        };
        let mut tip = known.and_then(|known| known.tip.clone());
        match known {
            Some(known) if known.workflow_path == workflow_path && known.charter == charter => {}
            Some(_) => {
                self.edited(format!(
                    "the charter of swarm {number} no longer matches the recorded run"
                ));
                return Ok(());
            }
            None => {
                // An agent the budget refused or stopped runs on a resume with a larger budget,
                // so no swarm may open on what is known without its answer, also when the budget
                // was raised since.
                let kept_from_work = self.over_budget.clone();
                if let Some(reason) = kept_from_work.or_else(|| exhausted(&self.backend.budget())) {
                    self.emit(EngineEvent::AgentRefused {
                        label: "coordinator #1".into(),
                        phase,
                        workflow_path,
                        reason: reason.clone(),
                    });
                    return Err(("BudgetExhaustedError", reason));
                }
                if let Err(why) = self.backend.admit_swarm(&charter.routes()) {
                    // This swarm may open on a resume, and then another one cannot be in its place.
                    let later = format!(
                        "swarm(): an earlier swarm was refused ({why}), so no other swarm opens in this execution; put that right and resume the run"
                    );
                    self.no_swarms = Some(("WorkflowOptionError", later));
                    return Err(("WorkflowOptionError", format!("swarm(): {why}")));
                }
                if charter.files.is_some() {
                    let start = self.backend.swarm_start();
                    tip = Some(
                        start.map_err(|why| ("WorkflowOptionError", format!("swarm(): {why}")))?,
                    );
                }
            }
        }
        self.swarms = number;
        let recorded = (self.next_swarm()).map(|next| (number + 1, next.budget.clone()));
        let readings = self.readings.lock().map(|mut readings| {
            let made = Readings {
                recorded,
                ..Readings::default()
            };
            std::mem::replace(&mut *readings, made).made
        });
        self.emit(EngineEvent::SwarmOpened {
            swarm: number,
            workflow_path: workflow_path.clone(),
            charter: charter.clone(),
            budget: readings.unwrap_or_default(),
            answers: Vec::new(),
            left,
            tip: tip.clone(),
        });
        let (rules, mut actions) = Swarm::open_at(number, workflow_path, charter, left, tip);
        self.swarm = Some(OpenSwarm {
            id,
            number,
            phase,
            rules,
            broke: None,
            cannot_land: false,
        });
        if self.next_swarm().is_none() {
            for (id, request) in std::mem::take(&mut self.later) {
                if let Err((name, message)) = self.begin(id, request) {
                    self.count -= 1;
                    self.reject(id, name, message);
                }
            }
        }
        actions = self.told(actions);
        self.act(actions);
        Ok(())
    }
    /// What the budget reads now, for the record.
    fn budget_now(&self) -> Option<BudgetSnapshot> {
        Some(self.backend.budget()).filter(|budget| valid_budget(*budget))
    }
    /// Tell the open swarm what it was told at this place of the recorded run: another budget, or
    /// what the person decided. Past its end, this resume can have been given another budget.
    fn told(&mut self, mut actions: Vec<Action>) -> Vec<Action> {
        let replay = &self.config.swarm_replay;
        while let Some((swarm, place, told)) = replay.told.get(self.told_index)
            && (*swarm, *place) == (self.swarms, self.swarm_index)
        {
            self.told_index += 1;
            actions.extend(match told {
                Told::Budget(left) => self.change_budget(*left),
                Told::Answer(answer, source) => self.answer(*answer, *source),
                Told::Time(at_ms) => self.pass(*at_ms),
                Told::Resumed => self.resume_routes(),
                Told::Landed(landed) => self.landed(landed.clone()),
                Told::Share(left, turns) => self.make_room(*left, turns),
                Told::LetGo => {
                    self.let_go(&actions);
                    Vec::new()
                }
                Told::Wish(wish) => self.wished(wish.clone(), false),
            });
        }
        // This execution was made with what was raised and added while nobody worked on the run.
        while self.is_past_the_record()
            && !self.has_looked
            && let Some(swarm) = self.swarm.as_ref().map(|open| open.number)
        {
            match self.backend.waiting_wish(swarm) {
                Some(wish) => actions.extend(self.wished(wish, false)),
                None => self.has_looked = true,
            }
        }
        // Every recorded turn was handed out again, and what comes now is new. This is before the
        // budget, which can start work at once.
        if self.is_past_the_record() && !std::mem::replace(&mut self.resumed, true) {
            // A swarm that this execution opened knows of no route yet.
            let rules = self.swarm.as_ref().map(|open| &open.rules);
            if rules.is_some_and(Swarm::waits_for_a_person) {
                actions.extend(self.resume_routes());
            }
        }
        if self.is_past_the_record()
            && let Some(left) = self.budget_now()
            && let Some(open) = &self.swarm
            && open.rules.has_other_budget(&left)
        {
            actions.extend(self.change_budget(left));
        }
        // An execution that ended just before the final turn was sent leaves none to wait for.
        let needless = self
            .swarm
            .as_ref()
            .filter(|_| self.is_past_the_record())
            .and_then(|open| open.rules.needless_turn());
        let request = needless.and_then(|session| start_of(session, &actions));
        if request.is_some_and(|request| !self.backend.was_asked(request)) {
            self.let_go(&actions);
        }
        actions
    }
    /// The final turn has not begun and ends without an answer, because there is room for work. It
    /// is among what starts now.
    fn let_go(&mut self, actions: &[Action]) {
        let Some(open) = &mut self.swarm else { return };
        let session = open.rules.lets_go();
        let request = session.and_then(|session| start_of(session, actions));
        if let Some(call) = request.map(|request| request.call_id.clone()) {
            let swarm = open.number;
            self.emit(EngineEvent::SwarmLetGo { swarm, call });
        }
    }
    /// The routes of the open swarm that only a person can open are tried again.
    fn resume_routes(&mut self) -> Vec<Action> {
        let Some(open) = &mut self.swarm else {
            return Vec::new();
        };
        let swarm = open.number;
        let actions = open.rules.resumed();
        self.emit(EngineEvent::SwarmResumed { swarm });
        actions
    }
    /// Whether every recorded delivery was handed out again.
    fn is_past_the_record(&self) -> bool {
        let replay = &self.config.swarm_replay;
        self.told_index == replay.told.len()
            && self.swarm_index == replay.delivered.len()
            && self.next_swarm().is_none()
    }
    /// What else decides how the open swarm goes on, when there is something to decide or to tell.
    fn turn_end(&self, request: &AgentRequest) -> Option<Box<TurnEnd>> {
        let rules = &self.swarm.as_ref()?.rules;
        let turn = request.swarm.as_ref()?;
        let role = match &turn.piece {
            Some(_) => "worker",
            // The coordinator and the verifier have the name of their role.
            None => turn.member.as_str(),
        };
        let calls = rules.routes();
        let (_, calls) = by_role(&calls).find(|(name, _)| *name == role)?;
        let end = match rules.has_others(turn.session) && !turn.others {
            // It started before the person added a model to its role.
            true => {
                let mut request = request.clone();
                if let Some(turn) = &mut request.swarm {
                    turn.others = true;
                }
                self.backend.turn_end(&request, calls)?
            }
            false => self.backend.turn_end(request, calls)?,
        };
        let is_told = rules.has_fallbacks() || rules.is_cut_off(turn.session);
        (is_told || end.outside.is_some() || end.changed.is_some()).then(|| Box::new(end))
    }
    fn answer(&mut self, answer: Decision, source: ResolutionSource) -> Vec<Action> {
        let Some(open) = &mut self.swarm else {
            return Vec::new();
        };
        let swarm = open.number;
        let actions = open.rules.answered(answer, source);
        self.emit(EngineEvent::SwarmAnswered {
            swarm,
            answer,
            source,
        });
        actions
    }
    fn pass(&mut self, at_ms: i64) -> Vec<Action> {
        let Some(open) = &mut self.swarm else {
            return Vec::new();
        };
        let swarm = open.number;
        let actions = open.rules.passed(at_ms);
        self.emit(EngineEvent::SwarmTime { swarm, at_ms });
        actions
    }
    fn landed(&mut self, landed: Landed) -> Vec<Action> {
        let Some(open) = &mut self.swarm else {
            return Vec::new();
        };
        let swarm = open.number;
        match open.rules.landed(landed.clone()) {
            Ok(actions) => {
                self.emit(EngineEvent::SwarmLanded { swarm, landed });
                actions
            }
            Err(what) => {
                self.mismatch(what);
                Vec::new()
            }
        }
    }
    /// Join the work that is done, once the record says nothing more. It costs nothing, so a swarm
    /// that may start no turn any more does that all the same.
    fn land(&mut self) {
        if self.landing.is_none()
            && self.is_past_the_record()
            && let Some(open) = self.swarm.as_ref().filter(|open| !open.cannot_land)
            && let Some(landing) = open.rules.landing()
        {
            self.landing = Some(self.backend.land(landing.clone()));
        }
    }
    /// Wait for the time that the open swarm waits for, once the record says nothing more.
    fn watch(&mut self) {
        let open = self.swarm.as_ref().filter(|open| open.broke.is_none());
        let at = open.and_then(|open| open.rules.opens_at());
        let at = at.filter(|_| self.is_past_the_record());
        if self.clock.as_ref().map(|(at, _)| *at) != at {
            self.clock = at.map(|at| (at, self.backend.reach(at)));
            self.time = None;
        }
    }
    /// Wait until only the part of the budget for the final turn is left, once the record says
    /// nothing more.
    fn watch_the_share(&mut self) {
        let open = self.swarm.as_ref().filter(|open| open.broke.is_none());
        let at = open.and_then(|open| open.rules.stops_at());
        let at = at.filter(|_| self.is_past_the_record());
        let mark = at.map(|tokens| (tokens, self.count));
        if self.share.as_ref().map(|(mark, _)| *mark) != mark {
            self.share = mark.map(|mark| (mark, self.backend.spent(mark.0)));
            self.has_share = None;
        }
    }
    /// The budget reads this, and these turns end so that the final one has the rest.
    fn make_room(&mut self, left: BudgetSnapshot, turns: &[u32]) -> Vec<Action> {
        let Some(open) = &mut self.swarm else {
            return Vec::new();
        };
        let swarm = open.number;
        let actions = open.rules.only_the_share_is_left(left, turns);
        // Without this there is nobody to stop, or nothing is left for a final turn either.
        if !actions.is_empty() {
            let rules = &open.rules;
            let ends =
                |turn: &SwarmTurn| turns.contains(&turn.session) && rules.is_cut_off(turn.session);
            let calls = self
                .pending
                .iter()
                .flatten()
                .map(|pending| &pending.request);
            let calls = calls.filter(|request| request.swarm.as_deref().is_some_and(ends));
            let calls = calls.map(|request| request.call_id.clone()).collect();
            self.emit(EngineEvent::SwarmShare {
                swarm,
                left,
                turns: turns.to_vec(),
                calls,
            });
        }
        actions
    }
    /// The turns that still work. One that has its answer needs no more of the budget.
    fn at_work(&self) -> Vec<u32> {
        let requests = self.pending.iter().flatten().filter(|p| p.ready.is_none());
        let requests = requests.filter(|p| !self.backend.has_answer(&p.request));
        let turns = requests.filter_map(|p| p.request.swarm.as_ref());
        turns.map(|turn| turn.session).collect()
    }
    /// Ask the person, unless the record has the answer or they were asked already.
    fn ask(&mut self) {
        let key = self.swarm.as_ref().and_then(|open| open.rules.asking());
        if self.asks.as_ref() != key.map(|ask| &ask.key) {
            // Whatever comes for the question before says nothing about this one.
            (self.asking, self.answered) = (None, None);
            self.asks = key.map(|ask| ask.key.clone());
        }
        if self.asking.is_none()
            && self.is_past_the_record()
            && let Some(open) = &self.swarm
            && open.broke.is_none()
            && let Some(ask) = open.rules.asking()
        {
            self.asking = Some(self.backend.ask(open.number, ask.clone()));
        }
    }
    fn wished(&mut self, wish: Wish, is_live: bool) -> Vec<Action> {
        let Some(open) = &mut self.swarm else {
            return Vec::new();
        };
        let swarm = open.number;
        let key = |rules: &Swarm| rules.asking().map(|ask| ask.key.clone());
        let before = key(&open.rules);
        // The question that was open before the wish, if it is not any more.
        let withdrawn = |rules: &Swarm| before.clone().filter(|_| before != key(rules));
        let (actions, event) = match wish {
            Wish::Note(note) => {
                let actions = open.rules.noted(note.clone());
                (actions, EngineEvent::SwarmNote { swarm, note })
            }
            Wish::Stop(stop) => {
                let actions = open.rules.stopped(stop.clone());
                let event = EngineEvent::SwarmStop {
                    swarm,
                    call: open.rules.call_to_stop(&stop.piece).cloned(),
                    withdraws: withdrawn(&open.rules),
                    stop,
                };
                (actions, event)
            }
            Wish::Shift(shift) => {
                let actions = open.rules.shifted(shift.clone());
                let event = EngineEvent::SwarmShift {
                    swarm,
                    shift,
                    withdraws: withdrawn(&open.rules),
                };
                (actions, event)
            }
            Wish::Addition(addition) => {
                let is_refused = open.rules.why_no_addition(&addition).is_some();
                let actions = open.rules.added(addition.clone());
                if is_live && !is_refused && !actions.is_empty() {
                    self.backend.add_model(&addition);
                }
                let event = EngineEvent::SwarmAddition {
                    swarm,
                    addition,
                    is_refused,
                    withdraws: withdrawn(&open.rules),
                };
                (actions, event)
            }
            Wish::Raise(raise) => {
                let is_refused = open.rules.why_no_raise(&raise).is_some();
                let actions = open.rules.raised(raise.clone());
                if is_live && !is_refused && !actions.is_empty() {
                    self.backend.raise_budget(raise.to.tokens, raise.to.usd);
                }
                let event = EngineEvent::SwarmRaise {
                    swarm,
                    raise,
                    is_refused,
                };
                (actions, event)
            }
        };
        // The rules know it already when this is empty, and then it is on record.
        if !actions.is_empty() {
            self.emit(event);
        }
        actions
    }
    /// Listen for what the person says, once the record says nothing more.
    fn listen(&mut self) {
        let open = self.swarm.as_ref().filter(|open| open.broke.is_none());
        let number = open.map(|open| open.number);
        match number.filter(|_| self.is_past_the_record()) {
            None => self.wishing = None,
            Some(number) if self.wishing.is_none() => {
                self.wishing = Some(self.backend.wish(number));
            }
            Some(_) => {}
        }
    }
    fn change_budget(&mut self, left: BudgetSnapshot) -> Vec<Action> {
        let Some(open) = &mut self.swarm else {
            return Vec::new();
        };
        let swarm = open.number;
        let actions = open.rules.change_budget(left);
        self.emit(EngineEvent::SwarmBudget { swarm, left });
        actions
    }
    /// The recorded swarm that has still to open again.
    fn next_swarm(&self) -> Option<&'a RecordedSwarm> {
        self.config.swarm_replay.opened.get(self.swarms as usize)
    }
    fn edited(&mut self, what: String) {
        self.fatal = Some(edited(&what, self.swarms + 1));
    }
    /// This version of Talaria makes something else of a swarm than what was recorded, so its paid
    /// turns could not be found again. End the run.
    fn mismatch(&mut self, what: String) {
        self.fatal = Some(failure(
            "SwarmReplayError",
            format!(
                "{what} no longer matches the recorded run, so the swarm did not go on; resume with the script, the arguments and the Talaria version that started the run, or start a new run"
            ),
        ));
    }
    /// A turn of the open swarm ended: let the rules decide what happens next.
    fn swarm_turn_ended(
        &mut self,
        session: u32,
        label: &str,
        outcome: &AgentOutcome,
        left: Option<BudgetSnapshot>,
        end: Option<Box<TurnEnd>>,
    ) {
        let Some(open) = &mut self.swarm else { return };
        let refusal = match outcome {
            AgentOutcome::Stopped { reason } => ("BudgetExhaustedError", reason.clone()),
            AgentOutcome::NotStarted { reason } => (NOT_STARTED, not_started(label, reason)),
            _ => {
                open.rules.read_budget(left);
                // Whoever resumed the run may have put this right as well, before anybody told the
                // swarm.
                self.resumed &= end.as_ref().is_none_or(|end| !end.earlier);
                open.rules.read_end(end.map(|end| *end));
                let actions = open.rules.update(session, outcome);
                let actions = self.told(actions);
                return self.act(actions);
            }
        };
        open.broke.get_or_insert(refusal);
        self.act(Vec::new());
    }
    fn act(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                // The board is written from the journal, not from here.
                Action::Post { .. } => {}
                Action::Start(mut request) => {
                    let Some(open) = &self.swarm else { return };
                    // A recorded turn is paid for, so it is still handed out in its place.
                    if open.broke.is_some() && !self.replay.contains_key(&request.call_id) {
                        continue;
                    }
                    request.phase.clone_from(&open.phase);
                    if let Err(refusal) = self.start(open.id, *request)
                        && let Some(open) = &mut self.swarm
                    {
                        open.broke.get_or_insert(refusal);
                    }
                }
                Action::Close(closed) => {
                    let Some(open) = self.swarm.take() else {
                        return;
                    };
                    // What came too late stays where the person left it.
                    (self.wishing, self.has_wish) = (None, None);
                    (self.share, self.has_share) = (None, None);
                    self.emit(EngineEvent::SwarmClosed {
                        swarm: open.number,
                        outcome: closed.outcome,
                        reason: closed.reason,
                    });
                    self.replies
                        .push_back(json!({"id":open.id,"value":closed.result}));
                }
            }
        }
        self.ask();
        self.watch();
        self.watch_the_share();
        self.land();
        self.listen();
        // A swarm that may start nothing more rejects as soon as its running turns have ended.
        let drained = self.landing.is_none()
            && !self
                .pending
                .iter()
                .flatten()
                .any(|p| p.request.swarm.is_some());
        if drained
            && let Some(open) = &mut self.swarm
            && open.broke.is_none()
            && let Some(reason) = open.rules.paused()
        {
            open.broke = Some(("BudgetExhaustedError", reason.to_owned()));
        }
        if drained
            && let Some(open) = self.swarm.take_if(|open| open.broke.is_some())
            && let Some((name, message)) = open.broke
        {
            // A resume asks again.
            (self.asking, self.answered) = (None, None);
            (self.clock, self.time) = (None, None);
            (self.share, self.has_share) = (None, None);
            (self.wishing, self.has_wish) = (None, None);
            let is_paused = name == "BudgetExhaustedError";
            let is_used_up = is_paused && exhausted(&self.backend.budget()).is_some();
            let no_answer = is_used_up.then(|| open.rules.why_no_answer()).flatten();
            let message = match &no_answer {
                Some(why) => format!("{message}; {why}"),
                None => message,
            };
            if is_paused {
                self.emit(EngineEvent::SwarmPaused {
                    swarm: open.number,
                    reason: message.clone(),
                    no_answer,
                    result: open.rules.so_far(&message),
                });
            }
            if name == NOT_JOINED {
                self.emit(EngineEvent::SwarmNotJoined {
                    swarm: open.number,
                    reason: message.clone(),
                });
            }
            self.reject(open.id, name, message.clone());
            self.no_swarms = Some((name, message));
        }
    }
    /// The kept answer that was recorded first, among those the script has asked for.
    fn first_kept(&self) -> Option<usize> {
        let place = |(index, pending): (usize, &Option<Pending>)| {
            let call = &pending.as_ref()?.request.call_id;
            Some((*self.recorded.get(call)?, index))
        };
        let kept = self.pending.iter().enumerate().filter_map(place);
        kept.min().map(|(_, index)| index)
    }
    /// The end of the run, which no kept answer may hold up.
    fn aborted(&mut self) -> Option<usize> {
        if self.recorded.is_empty() {
            return None;
        }
        let aborts = |index: &usize| {
            let ready = self.pending[*index].as_ref().and_then(|p| p.ready.as_ref());
            matches!(ready, Some(AgentOutcome::Abort { .. }))
        };
        let at = self.arrivals.iter().position(aborts)?;
        self.arrivals.remove(at)
    }
    fn waiting(&self, call: &CallId) -> Option<usize> {
        self.pending
            .iter()
            .position(|p| p.as_ref().is_some_and(|p| p.request.call_id == *call))
    }
    fn poll_live(&mut self, cx: &mut Context<'_>) -> bool {
        let mut progress = false;
        for (index, pending) in self.pending.iter_mut().enumerate() {
            let Some(pending) = pending else { continue };
            if let Some(future) = pending.future.as_mut()
                && let Poll::Ready(outcome) = future.as_mut().poll(cx)
            {
                pending.future = None;
                pending.ready = Some(outcome);
                self.arrivals.push_back(index);
                progress = true;
            }
        }
        if let Some(asking) = &mut self.asking
            && let Poll::Ready(answered) = asking.as_mut().poll(cx)
        {
            (self.asking, self.answered) = (None, Some(answered));
            progress = true;
        }
        if let Some(wishing) = &mut self.wishing
            && let Poll::Ready(wish) = wishing.as_mut().poll(cx)
        {
            (self.wishing, self.has_wish) = (None, Some(wish));
            progress = true;
        }
        if let Some(landing) = &mut self.landing
            && let Poll::Ready(landed) = landing.as_mut().poll(cx)
        {
            // A landing that has ended is in its place until the swarm has heard of it.
            self.landing = Some(Box::pin(std::future::pending()));
            self.has_landed = Some(landed);
            progress = true;
        }
        if let Some((_, clock)) = &mut self.clock
            && let Poll::Ready(at_ms) = clock.as_mut().poll(cx)
        {
            (self.clock, self.time) = (None, Some(at_ms));
            progress = true;
        }
        if let Some((_, share)) = &mut self.share
            && let Poll::Ready(left) = share.as_mut().poll(cx)
        {
            // A mark is reached once.
            *share = Box::pin(std::future::pending());
            self.has_share = Some(left);
            progress = true;
        }
        progress
    }
    /// Hand out the next outcome: `Some(None)` when a swarm took it and the script gets nothing.
    fn next(&mut self) -> Option<Result<Option<Value>, RunOutcome>> {
        if let Some(value) = self.replies.pop_front() {
            return Some(Ok(Some(value)));
        }
        match self.answered.take() {
            None => {}
            Some(Err(reason)) => return Some(Err(RunOutcome::Aborted { reason })),
            Some(Ok((answer, source))) => {
                let actions = self.answer(answer, source);
                let actions = self.told(actions);
                self.act(actions);
                return Some(Ok(None));
            }
        }
        if let Some(wish) = self.has_wish.take() {
            let actions = self.wished(wish, true);
            let actions = self.told(actions);
            self.act(actions);
            return Some(Ok(None));
        }
        if let Some(landed) = self.has_landed.take() {
            self.landing = None;
            let actions = match landed {
                Ok(landed) => {
                    let mut actions = self.landed(landed);
                    actions = self.told(actions);
                    actions
                }
                Err(why) => {
                    if let Some(open) = &mut self.swarm {
                        open.cannot_land = true;
                        let why = format!(
                            "the finished work of the swarm could not be joined: {why}. Nothing is lost: put this right and resume the run, and it goes on with that"
                        );
                        open.broke.get_or_insert((NOT_JOINED, why));
                    }
                    Vec::new()
                }
            };
            self.act(actions);
            return Some(Ok(None));
        }
        if let Some(at_ms) = self.time.take() {
            let actions = self.pass(at_ms);
            let actions = self.told(actions);
            self.act(actions);
            return Some(Ok(None));
        }
        if let Some(left) = self.has_share.take() {
            let at_work = self.at_work();
            let actions = self.make_room(left, &at_work);
            let actions = self.told(actions);
            self.act(actions);
            return Some(Ok(None));
        }
        let mut index = self.aborted();
        if index.is_none() && self.ordered_replay {
            let entries = self
                .config
                .replay
                .as_ref()
                .map(|r| r.entries.as_slice())
                .unwrap_or_default();
            if let Some(entry) = entries.get(self.replay_index) {
                index = self.waiting(&entry.call_id);
                if index.is_some() {
                    self.replay_index += 1;
                } else {
                    self.emit(EngineEvent::ReplayDiverged {
                        at_seq: self.replay_index as u64,
                    });
                    self.ordered_replay = false;
                    for (i, p) in self.pending.iter().enumerate() {
                        if p.as_ref().is_some_and(|p| {
                            p.ready.is_some()
                                && p.future.is_none()
                                && !self.recorded.contains_key(&p.request.call_id)
                        }) && !self.arrivals.contains(&i)
                        {
                            self.arrivals.push_back(i);
                        }
                    }
                }
            } else {
                self.ordered_replay = false;
            }
        }
        if index.is_none() && !self.ordered_replay {
            index = self.first_kept().or_else(|| self.arrivals.pop_front());
        }
        if index.is_none()
            && let Some((_, request)) = self.later.first()
        {
            let label = &request.label;
            self.edited(format!(
                "the script waits for agent '{label}', which has no recorded answer"
            ));
            return Some(Ok(None));
        }
        let index = index?;
        let pending = self.pending.get_mut(index)?.take()?;
        let outcome = pending.ready?;
        if let AgentOutcome::Abort { reason } = outcome {
            // Keep this request pending so finalisation pairs its start with an aborted finish.
            self.pending[index] = Some(Pending {
                ready: None,
                ..pending
            });
            return Some(Err(RunOutcome::Aborted { reason }));
        }
        let mut left = None;
        if pending.request.swarm.is_some() {
            left = match self.config.swarm_replay.budgets.get(self.swarm_index) {
                Some(recorded) => *recorded,
                None => self.budget_now(),
            };
        }
        let mut end = None;
        // Asked before anything is written: a journal with another order could not be resumed.
        if pending.request.swarm.is_some()
            && !matches!(
                outcome,
                AgentOutcome::Stopped { .. } | AgentOutcome::NotStarted { .. }
            )
        {
            end = match self.config.swarm_replay.ends.get(self.swarm_index) {
                Some(recorded) => recorded.clone(),
                None => self.turn_end(&pending.request),
            };
            if let Some(recorded) = self.config.swarm_replay.delivered.get(self.swarm_index) {
                if recorded.call_id != pending.request.call_id {
                    self.pending[index] = Some(Pending {
                        ready: None,
                        ..pending
                    });
                    self.mismatch("the order of a swarm's turns".into());
                    return Some(Ok(None));
                }
                self.swarm_index += 1;
            }
        }
        let turn = pending.request.swarm.as_ref();
        let taken = turn.map(|turn| {
            let label = pending.request.label.clone();
            (turn.session, label, outcome.clone())
        });
        let original_reply = |value| {
            if pending.request.report_file.is_some() {
                json!({"value": value, "recoveredReport": null})
            } else {
                value
            }
        };
        let (kind, value) = match outcome {
            AgentOutcome::Completed(value) => (OutcomeKind::Completed, original_reply(value)),
            AgentOutcome::CutShort { value, cut_short } => (
                OutcomeKind::CutShort {
                    steps: cut_short.steps,
                    limit: cut_short.limit,
                    saved_branch: cut_short.saved_branch,
                },
                original_reply(value),
            ),
            AgentOutcome::Failed { reason } => (OutcomeKind::Failed { reason }, Value::Null),
            AgentOutcome::FailedWithReport {
                reason,
                value,
                report,
            } => (
                OutcomeKind::Failed {
                    reason: reason.clone(),
                },
                json!({"value": value, "recoveredReport": {"path": report.path, "reason": reason}}),
            ),
            AgentOutcome::Skipped => (OutcomeKind::Skipped, Value::Null),
            AgentOutcome::NotStarted { reason } => {
                (OutcomeKind::NotStarted { reason }, Value::Null)
            }
            AgentOutcome::Stopped { reason } => (OutcomeKind::Stopped { reason }, Value::Null),
            AgentOutcome::Abort { .. } => unreachable!(),
        };
        let delivery = match &kind {
            OutcomeKind::Stopped { reason } => {
                json!({"id":pending.id,"error":{"name":"BudgetExhaustedError","message":reason}})
            }
            OutcomeKind::CutShort {
                steps,
                limit,
                saved_branch,
            } => {
                json!({"id":pending.id,"value":value,"cut_short":{"steps":steps,"limit":limit,"saved_branch":saved_branch}})
            }
            _ => json!({"id":pending.id,"value":value}),
        };
        if let OutcomeKind::Stopped { reason } = &kind {
            self.over_budget.get_or_insert_with(|| reason.clone());
        }
        let AgentRequest {
            call_id,
            label,
            workflow_path,
            isolation,
            ..
        } = pending.request;
        if isolation.is_some() && taken.is_none() {
            let one = Before {
                label: label.clone(),
                call_id: call_id.clone(),
                incomplete: kind.incomplete().map(str::to_owned),
            };
            let same = self.ended.entry((workflow_path, label)).or_default();
            same.push(one);
        }
        self.emit(EngineEvent::AgentFinished {
            call_id: call_id.clone(),
            completion_seq: Some(self.completion_seq),
            outcome: kind,
            budget: left,
            end: end.clone(),
        });
        self.completion_seq += 1;
        let Some((session, label, outcome)) = taken else {
            return Some(Ok(Some(delivery)));
        };
        self.swarm_turn_ended(session, &label, &outcome, left, end);
        Some(Ok(None))
    }
    fn finish(&mut self, outcome: &RunOutcome, imported: bool) {
        let aborted = matches!(outcome, RunOutcome::Aborted { .. }) || imported;
        for pending in &mut self.pending {
            if let Some(pending) = pending.take() {
                let _ = self.events.send(EngineEvent::AgentFinished {
                    call_id: pending.request.call_id,
                    completion_seq: None,
                    outcome: if aborted {
                        OutcomeKind::Aborted
                    } else {
                        OutcomeKind::Abandoned
                    },
                    budget: None,
                    end: None,
                });
            }
        }
        for (_, path) in self.children.drain(..) {
            let _ = self.events.send(EngineEvent::ChildFinished {
                workflow_path: path,
                ok: false,
            });
        }
        self.emit(EngineEvent::Finished {
            outcome: match outcome {
                RunOutcome::Completed { .. } => RunOutcomeKind::Completed,
                RunOutcome::Failed { .. } => RunOutcomeKind::Failed,
                RunOutcome::Aborted { .. } => RunOutcomeKind::Aborted,
            },
        });
    }
}

fn locate(mut error: ScriptFailure, root: &ParsedScript) -> ScriptFailure {
    if error.message == "Maximum call stack size exceeded" {
        error.message = format!("stack overflow: {}", error.message);
    }
    if let Some(stack) = error.stack.as_deref() {
        // Prefer script frames to prelude and host frames.
        for frame in stack.lines() {
            let Some(js) = frame.rfind(".js:") else {
                continue;
            };
            let rest = &frame[js + 4..];
            let mut parts = rest
                .split(|c: char| !c.is_ascii_digit())
                .filter(|p| !p.is_empty());
            if let Some(line) = parts.next().and_then(|p| p.parse::<u32>().ok()) {
                error.line = Some(line);
                error.column = parts.next().and_then(|p| p.parse::<u32>().ok());
                if let Some(column) = error.column {
                    let prefix = if error.workflow_path.is_empty() {
                        ROOT_PREFIX.len()
                    } else {
                        CHILD_PREFIX.len()
                    };
                    let column = if line == 1 {
                        column.saturating_sub(prefix as u32).max(1)
                    } else {
                        column
                    };
                    error.column = if error.workflow_path.is_empty() {
                        root.body
                            .lines()
                            .nth(line.saturating_sub(1) as usize)
                            .map(|s| {
                                let offset = (column.saturating_sub(1) as usize).min(s.len());
                                let scalar_column =
                                    s.char_indices().take_while(|(i, _)| *i < offset).count()
                                        as u32
                                        + 1;
                                // QuickJS points at the constructor in `throw new Error(...)`.
                                // Anchor that direct throw to its statement in the original source.
                                let prefix: String = s
                                    .chars()
                                    .take(scalar_column.saturating_sub(1) as usize)
                                    .collect();
                                if let Some(at) = prefix.rfind("throw")
                                    && (at == 0
                                        || !prefix[..at].chars().next_back().is_some_and(|c| {
                                            c.is_alphanumeric() || c == '_' || c == '$'
                                        }))
                                    && prefix[at + 5..].trim() == "new"
                                {
                                    prefix[..at].chars().count() as u32 + 1
                                } else {
                                    scalar_column
                                }
                            })
                    } else {
                        Some(column)
                    };
                }
                break;
            }
        }
    }
    error
}

fn interruption(
    cancel: &CancellationToken,
    imported: &AtomicBool,
    expired: &AtomicBool,
    stopped: &OnceLock<RunOutcome>,
    slice: std::time::Duration,
) -> Option<RunOutcome> {
    if cancel.is_cancelled() {
        return Some(RunOutcome::Aborted {
            reason: "cancelled".into(),
        });
    }
    if imported.load(Ordering::Relaxed) {
        return Some(failure(
            "ImportNotAllowed",
            "modules are not available in workflow scripts",
        ));
    }
    if let Some(outcome) = stopped.get() {
        return Some(outcome.clone());
    }
    if expired.load(Ordering::Relaxed) {
        return Some(failure(
            "InternalError",
            format!(
                "the script ran JavaScript for more than {} s without waiting for an agent or a child workflow",
                slice.as_secs_f64()
            ),
        ));
    }
    None
}

fn js_error(ctx: &Ctx<'_>, error: rquickjs::Error) -> RunOutcome {
    if error.is_exception() {
        let caught = ctx.catch();
        if let Some(object) = caught.as_object() {
            return RunOutcome::Failed {
                error: ScriptFailure {
                    name: object.get("name").unwrap_or_else(|_| "Error".into()),
                    message: object
                        .get("message")
                        .unwrap_or_else(|_| "out of memory".into()),
                    line: None,
                    column: None,
                    stack: object.get("stack").ok(),
                    workflow_path: Vec::new(),
                },
            };
        }
    }
    failure(
        "Error",
        if matches!(error, rquickjs::Error::Allocation) {
            "out of memory".into()
        } else {
            error.to_string()
        },
    )
}

pub async fn run(
    parsed: ParsedScript,
    config: EngineConfig,
    backend: Backend,
    resolver: Arc<dyn WorkflowResolver>,
    events: mpsc::UnboundedSender<EngineEvent>,
    cancel: CancellationToken,
) -> RunOutcome {
    let _ = events.send(EngineEvent::Started {
        meta: parsed.meta.clone(),
        warnings: parsed.warnings.clone(),
    });
    let mut state = State {
        config: &config,
        backend: backend.clone(),
        events: &events,
        pending: Vec::new(),
        arrivals: VecDeque::new(),
        replies: VecDeque::new(),
        occurrences: HashMap::new(),
        ended: HashMap::new(),
        replay: config
            .replay
            .as_ref()
            .map(|r| r.entries.as_slice())
            .unwrap_or_default()
            .iter()
            .chain(&config.swarm_replay.delivered)
            .map(|e| (e.call_id.clone(), e.outcome.clone()))
            .collect(),
        replay_index: 0,
        recorded: config
            .replay
            .as_ref()
            .filter(|_| !config.swarm_replay.opened.is_empty())
            .map(|log| log.entries.iter().enumerate())
            .into_iter()
            .flatten()
            .map(|(place, entry)| (entry.call_id.clone(), place))
            .collect(),
        later: Vec::new(),
        readings: Arc::default(),
        ordered_replay: config
            .replay
            .as_ref()
            .is_some_and(|r| !r.entries.is_empty()),
        count: 0,
        completion_seq: 0,
        stall_warned: false,
        children: Vec::new(),
        swarm: None,
        swarms: 0,
        swarm_index: 0,
        told_index: 0,
        resumed: false,
        asking: None,
        wishing: None,
        has_wish: None,
        has_looked: false,
        answered: None,
        asks: None,
        landing: None,
        has_landed: None,
        share: None,
        has_share: None,
        clock: None,
        time: None,
        no_swarms: None,
        over_budget: None,
        fatal: None,
    };
    let outcome = execute(&parsed, &config, backend, resolver, &cancel, &mut state).await;
    let imported = matches!(&outcome,RunOutcome::Failed {error} if error.name=="ImportNotAllowed");
    state.finish(&outcome, imported);
    outcome
}

async fn execute(
    parsed: &ParsedScript,
    config: &EngineConfig,
    backend: Backend,
    resolver: Arc<dyn WorkflowResolver>,
    cancel: &CancellationToken,
    state: &mut State<'_>,
) -> RunOutcome {
    let runtime = match AsyncRuntime::new() {
        Ok(r) => r,
        Err(e) => return failure("Error", e.to_string()),
    };
    runtime.set_memory_limit(config.memory_limit_bytes).await;
    runtime.set_max_stack_size(config.max_stack_bytes).await;
    let imported = Arc::new(AtomicBool::new(false));
    let expired = Arc::new(AtomicBool::new(false));
    let stopped = Arc::new(OnceLock::new());
    let turn = Arc::new(Mutex::new(Instant::now()));
    let (interrupt_cancel, interrupt_import, interrupt_expired, interrupt_stop, interrupt_turn) = (
        cancel.clone(),
        imported.clone(),
        expired.clone(),
        stopped.clone(),
        turn.clone(),
    );
    let slice = config.max_sync_slice;
    runtime
        .set_interrupt_handler(Some(Box::new(move || {
            let timeout = interrupt_turn.lock().is_ok_and(|t| t.elapsed() > slice);
            if timeout {
                interrupt_expired.store(true, Ordering::Relaxed);
            }
            timeout
                || interrupt_cancel.is_cancelled()
                || interrupt_import.load(Ordering::Relaxed)
                || interrupt_stop.get().is_some()
        })))
        .await;
    runtime
        .set_loader(NoModules(imported.clone()), BuiltinLoader::default())
        .await;
    let context = match AsyncContext::full(&runtime).await {
        Ok(c) => c,
        Err(e) => return failure("Error", e.to_string()),
    };
    let (messages, mut receiver) = mpsc::unbounded_channel();
    if let (Some(first), Ok(mut readings)) = (state.next_swarm(), state.readings.lock()) {
        readings.recorded = Some((1, first.budget.clone()));
    }
    let bridge = Bridge {
        messages,
        backend,
        resolver,
        seed: config.seed,
        readings: state.readings.clone(),
        stopped: stopped.clone(),
        turn: turn.clone(),
    };
    let setup=context.with(|ctx| {
        let result=(|| {
            let factory:Function=ctx.eval(include_str!("prelude.js"))?;
            let host=Function::new(ctx.clone(),move |op:String,text:String|bridge.call(&op,&text))?;
            let compiler=Function::new(ctx.clone(),compile)?;
            let config_text=json!({"args":config.args,"has_args":config.args.is_some(),"started_at_ms":config.started_at_ms,"max_items":config.max_items_per_call}).to_string();
            let control:Object=factory.call((host,compiler,config_text))?;
            let start:Function=control.get("start")?;
            start.call::<_,()>((parsed.body.clone(),format!("{}.js",parsed.meta.name)))?;
            Ok(Persistent::save(&ctx,control))
        })();
        result.map_err(|e|js_error(&ctx,e))
    }).await;
    let control = match setup {
        Ok(c) => c,
        Err(e) => {
            // A synchronous body may interrupt before the controller has returned.
            while let Ok(message) = receiver.try_recv() {
                state.message(message, true);
            }
            return interruption(cancel, &imported, &expired, &stopped, slice).unwrap_or(e);
        }
    };
    loop {
        while let Ok(message) = receiver.try_recv() {
            state.message(
                message,
                cancel.is_cancelled()
                    || imported.load(Ordering::Relaxed)
                    || stopped.get().is_some(),
            );
        }
        if cancel.is_cancelled() {
            return RunOutcome::Aborted {
                reason: "cancelled".into(),
            };
        }
        if imported.load(Ordering::Relaxed) {
            return failure(
                "ImportNotAllowed",
                "modules are not available in workflow scripts",
            );
        }
        if let Some(fatal) = stopped.get().cloned().or_else(|| state.fatal.take()) {
            return fatal;
        }
        if expired.load(Ordering::Relaxed) || turn.lock().is_ok_and(|t| t.elapsed() > slice) {
            return failure(
                "InternalError",
                format!(
                    "the script ran JavaScript for more than {} s without waiting for an agent or a child workflow",
                    slice.as_secs_f64()
                ),
            );
        }
        let snapshot = context
            .with(|ctx| {
                let result = (|| {
                    let object = control.clone().restore(&ctx)?;
                    object.get::<_, Function>("state")?.call::<_, String>(())
                })();
                result.map_err(|e| js_error(&ctx, e))
            })
            .await;
        match snapshot {
            Ok(text) if text != "null" => {
                let value: Value = match serde_json::from_str(&text) {
                    Ok(v) => v,
                    Err(e) => return failure("Error", e.to_string()),
                };
                if let Some(error) = value.get("error") {
                    let error = ScriptFailure {
                        name: error["name"].as_str().unwrap_or("Error").into(),
                        message: error["message"].as_str().unwrap_or_default().into(),
                        line: None,
                        column: None,
                        stack: error["stack"].as_str().map(str::to_owned),
                        workflow_path: strings(&error["workflow_path"]),
                    };
                    return RunOutcome::Failed {
                        error: locate(error, parsed),
                    };
                }
                return RunOutcome::Completed {
                    result: value["result"].clone(),
                };
            }
            Err(e) => {
                return interruption(cancel, &imported, &expired, &stopped, slice).unwrap_or(e);
            }
            _ => {}
        }
        if runtime.is_job_pending().await {
            // Jobs run until the script asks the host for something, finishes, or has used up
            // the jobs queued so far, so the checks above come before anything else runs.
            let step = context
                .with(|ctx| {
                    let result = (|| {
                        let object = control.clone().restore(&ctx)?;
                        object
                            .get::<_, Function>("step")?
                            .call::<_, Promise>(())?
                            .finish::<()>()
                    })();
                    result.map_err(|e| js_error(&ctx, e))
                })
                .await;
            if let Err(e) = step {
                return interruption(cancel, &imported, &expired, &stopped, slice).unwrap_or(e);
            }
            continue;
        }
        // Poll every backend in invocation order. Each ready batch therefore has a stable tie order.
        poll_fn(|cx| {
            state.poll_live(cx);
            Poll::Ready(())
        })
        .await;
        if let Some(delivery) = state.next() {
            let delivery = match delivery {
                Ok(d) => d,
                Err(outcome) => return outcome,
            };
            if let Ok(mut start) = turn.lock() {
                *start = Instant::now();
            }
            let Some(delivery) = delivery else { continue };
            let result = context
                .with(|ctx| {
                    let result = (|| {
                        let object = control.clone().restore(&ctx)?;
                        object
                            .get::<_, Function>("deliver")?
                            .call::<_, ()>((delivery.to_string(),))
                    })();
                    result.map_err(|e| js_error(&ctx, e))
                })
                .await;
            if let Err(e) = result {
                return e;
            }
            continue;
        }
        let waits = state.asking.is_some() || state.clock.is_some() || state.landing.is_some();
        if !waits && !state.pending.iter().any(Option::is_some) {
            return failure(
                "Error",
                "workflow is waiting on a promise with no host work",
            );
        }
        tokio::select! {
            biased;
            _=cancel.cancelled()=>return RunOutcome::Aborted {reason:"cancelled".into()},
            _=poll_fn(|cx| if state.poll_live(cx) {Poll::Ready(())} else {Poll::Pending})=>{},
        }
        if let Ok(mut start) = turn.lock() {
            *start = Instant::now();
        }
    }
}

pub fn spawn(
    parsed: ParsedScript,
    config: EngineConfig,
    backend: Backend,
    resolver: Arc<dyn WorkflowResolver>,
) -> RunHandle {
    let (events_tx, events) = mpsc::unbounded_channel();
    let (outcome_tx, outcome) = oneshot::channel();
    let cancel = CancellationToken::new();
    let worker_cancel = cancel.clone();
    std::thread::spawn(move || {
        let result = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime.block_on(run(
                parsed,
                config,
                backend,
                resolver,
                events_tx,
                worker_cancel,
            )),
            Err(error) => failure("Error", error.to_string()),
        };
        let _ = outcome_tx.send(result);
    });
    RunHandle {
        events,
        cancel,
        outcome,
    }
}
