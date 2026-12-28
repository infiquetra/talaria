use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::{
    journal::ResolutionSource,
    schedule::BudgetKind,
    swarm::{
        Asked, Decision, SwarmOutcome, SwarmTurn,
        added::Addition,
        charter::Charter,
        land::{Landed, Landing, Running},
        limits::Raise,
        notes::Note,
        route::TurnEnd,
        shift::Shift,
        wishes::{Stop, Wish},
    },
};

#[derive(Clone, Debug, PartialEq)]
pub struct ParsedScript {
    pub meta: WorkflowMeta,
    pub body: String,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkflowMeta {
    pub name: String,
    pub description: String,
    pub when_to_use: Option<String>,
    pub phases: Vec<PhaseMeta>,
    /// The command an approved Hyper plan runs on its joined work. No other script has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhaseMeta {
    pub title: String,
    pub detail: Option<String>,
    pub model: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ScriptError {
    #[error("meta header missing at line {line}")]
    MetaMissing { line: u32 },
    #[error("meta is not a literal: {found} at line {line}, column {column}")]
    MetaNotLiteral {
        line: u32,
        column: u32,
        found: String,
    },
    #[error("meta field {field}: {problem}")]
    MetaField { field: String, problem: String },
    #[error("import is not allowed at line {line}, column {column}")]
    ImportNotAllowed { line: u32, column: u32 },
}

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub run_id: String,
    pub args: Option<Value>,
    pub started_at_ms: i64,
    pub seed: u64,
    pub max_agents: u32,
    pub max_items_per_call: usize,
    pub memory_limit_bytes: usize,
    pub max_stack_bytes: usize,
    pub max_sync_slice: Duration,
    pub replay: Option<ReplayLog>,
    pub swarm_replay: SwarmReplay,
}

impl EngineConfig {
    pub fn new(run_id: impl Into<String>, started_at_ms: i64, seed: u64) -> Self {
        Self {
            run_id: run_id.into(),
            args: None,
            started_at_ms,
            seed,
            max_agents: 1000,
            max_items_per_call: 4096,
            memory_limit_bytes: 256 * 1024 * 1024,
            max_stack_bytes: 1024 * 1024,
            max_sync_slice: Duration::from_secs(5),
            replay: None,
            swarm_replay: SwarmReplay::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReplayLog {
    pub entries: Vec<ReplayEntry>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReplayEntry {
    pub call_id: CallId,
    pub outcome: AgentOutcome,
}

/// What earlier executions recorded of the run's swarms. It is kept apart from [`ReplayLog`]
/// because a swarm's turns replay in their order even after the rest of the script diverged.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SwarmReplay {
    /// Every swarm in the order it was opened.
    pub opened: Vec<RecordedSwarm>,
    /// Every turn that ended, in the order the swarms took them.
    pub delivered: Vec<ReplayEntry>,
    /// What the budget read at each of these ends.
    pub budgets: Vec<Option<BudgetSnapshot>>,
    /// What else was recorded with each of them.
    pub ends: Vec<Option<Box<TurnEnd>>>,
    /// What else the swarms were told, in order: which swarm, and how many turns had ended before.
    pub told: Vec<(u32, usize, Told)>,
    /// Every call that was started. Until all swarms are open again, a call that is not among them
    /// is an edit of what the last swarm was built on.
    pub known: HashSet<CallId>,
}
/// What a swarm is told that is no end of a turn.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    Budget(BudgetSnapshot),
    Answer(Decision, ResolutionSource),
    /// The run was resumed, so routes that only a person can open are tried again.
    Resumed,
    /// It is this time by now, and a route opened that work waits for.
    Time(i64),
    /// How a landing ended.
    Landed(Landed),
    /// The budget read this, so only the part for the final turn was left, and these turns had to
    /// end. They are numbered as in [`SwarmTurn::session`].
    Share(BudgetSnapshot, Vec<u32>),
    /// The final turn had not begun when the budget was raised, so nobody asks for it.
    LetGo,
    /// The person left a note, or stopped a piece.
    Wish(Wish),
}
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedSwarm {
    /// The workflow that opened it.
    pub workflow_path: Vec<String>,
    pub charter: Charter,
    pub budget: BudgetReadings,
    pub left: Option<BudgetSnapshot>,
    pub tip: Option<String>,
}

pub trait AgentBackend: Send + Sync + 'static {
    fn run_agent(&self, request: AgentRequest) -> BoxFuture<'static, AgentOutcome>;
    fn budget(&self) -> BudgetSnapshot;
    /// Whether a new swarm may open. `routes` has one call for each of its roles, to check and
    /// never to start; those of one role stand together. A recorded swarm is not asked for again.
    fn admit_swarm(&self, _routes: &[AgentRequest]) -> Result<(), String> {
        needs_budget(&self.budget())
    }
    /// What is known of a turn of a swarm that just ended, besides its outcome. `role` has a call
    /// for each route that its role lists.
    fn turn_end(&self, _turn: &AgentRequest, _role: &[AgentRequest]) -> Option<TurnEnd> {
        None
    }
    /// Ask the person what a swarm does now. `Err` says why the run ends instead. Where nobody can
    /// be asked, the swarm ends with what it has.
    fn ask(&self, _swarm: u32, _ask: Asked) -> BoxFuture<'static, Answered> {
        Box::pin(async { Ok((Decision::Fail, ResolutionSource::Policy)) })
    }
    /// Wait for what the person wants next of this swarm. A wish that was handed out stays with
    /// whoever keeps it until it is on record.
    fn wish(&self, _swarm: u32) -> BoxFuture<'static, Wish> {
        Box::pin(std::future::pending())
    }
    /// The next wish that this execution was made with: a raise of the limits, or one more model. It
    /// was left before that.
    fn waiting_wish(&self, _swarm: u32) -> Option<Wish> {
        None
    }
    /// Wait until the run has used so many tokens, and say what the budget reads then. A run that
    /// counts none never says so.
    fn spent(&self, _tokens: u64) -> BoxFuture<'static, BudgetSnapshot> {
        Box::pin(std::future::pending())
    }
    /// Whether this turn was ever sent to its agent, or may have been.
    fn was_asked(&self, _turn: &AgentRequest) -> bool {
        true
    }
    /// Whether an earlier execution left this call with a turn that Hermes may still work on, or
    /// that ended and was not read. It has to be looked after also when nothing new may start.
    fn is_under_way(&self, _call: &AgentRequest) -> bool {
        false
    }
    /// Whether this turn has its answer already, although nobody has heard of it yet.
    fn has_answer(&self, _turn: &AgentRequest) -> bool {
        false
    }
    /// The person gave the run more. Turns that start from now on may use it.
    fn raise_budget(&self, _tokens: Option<u64>, _usd: Option<f64>) {}
    /// A role of the open swarm may use this model from now on. A person said yes to it, and it was
    /// looked up then, so it can be used although this execution did not see it when it began.
    fn add_model(&self, _addition: &Addition) {}
    /// The commit that a swarm changes files from.
    fn swarm_start(&self) -> Result<String, String> {
        Err("this run cannot give an agent a folder of its own".into())
    }
    /// Join the work of pieces that are done. `Err` says why that could not even be tried. Then
    /// nothing has happened, and a resume tries it again.
    fn land(&self, _landing: Landing) -> BoxFuture<'static, Result<Landed, String>> {
        Box::pin(async { Err("this run cannot join work".into()) })
    }
    /// Wait until this time, in milliseconds since 1970, and say what time it is then.
    fn reach(&self, at_ms: i64) -> BoxFuture<'static, i64> {
        Box::pin(async move { at_ms })
    }
}
/// What the person decided, or why the run ends.
pub type Answered = Result<(Decision, ResolutionSource), String>;

/// A swarm decides for itself how many agents it starts, so it runs only under a token budget.
pub(crate) fn needs_budget(budget: &BudgetSnapshot) -> Result<(), String> {
    match budget.tokens_total {
        Some(_) => Ok(()),
        None => Err("a swarm needs a token budget: start the run with --budget-tokens".into()),
    }
}

/// How a run says that a swarm ended because finished work could not be joined.
pub(crate) const NOT_JOINED: &str = "WorkNotJoinedError";
/// How a run says that a swarm ended because one of its turns never got to an agent.
pub(crate) const NOT_STARTED: &str = "AgentNotStartedError";
pub(crate) fn not_started(label: &str, reason: &str) -> String {
    format!(
        "{label} could not be started: {reason}. Nothing that the swarm paid for is lost: put this right and resume the run, and it goes on with that turn"
    )
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentRequest {
    pub call_id: CallId,
    pub label: String,
    pub phase: Option<String>,
    pub prompt: String,
    pub schema: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_file: Option<Box<str>>,
    pub tier: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub effort: Option<Effort>,
    pub profile: Option<String>,
    pub toolsets: Option<Vec<String>>,
    pub skills: Option<Vec<String>>,
    pub isolation: Option<Isolation>,
    /// The agents whose committed work its worktree starts with, in the script's order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_from: Option<Box<[Before]>>,
    pub max_turns: Option<u32>,
    pub workflow_path: Vec<String>,
    /// Which turn of a swarm this is. Absent for an agent the script asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swarm: Option<Box<SwarmTurn>>,
}

/// An agent that had ended when the script started another one from its work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Before {
    pub label: String,
    pub call_id: CallId,
    /// How it did not complete. `None` when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incomplete: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    None,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
    Ultra,
}
impl Effort {
    /// From the weakest to the strongest.
    pub const ALL: [Self; 8] = [
        Self::None,
        Self::Minimal,
        Self::Low,
        Self::Medium,
        Self::High,
        Self::Xhigh,
        Self::Max,
        Self::Ultra,
    ];
    /// As Hermes and the files write it.
    pub fn word(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
            Self::Ultra => "ultra",
        }
    }
    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|effort| effort.word() == word)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Isolation {
    Worktree,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CallId {
    pub digest: String,
    pub occurrence: u32,
}

impl std::fmt::Display for CallId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}#{}",
            self.digest.chars().take(12).collect::<String>(),
            self.occurrence
        )
    }
}

/// A turn Hermes ended at its step cap: the work did not finish, but the agent left a reply.
///
/// The counts come from Hermes's exit reason, `max_iterations_reached(60/60)`; a reason that
/// does not carry them still marks the agent as cut short.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CutShort {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// The branch the agent's uncommitted worktree changes were saved to, when it ran with
    /// worktree isolation and left any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_branch: Option<String>,
}
impl CutShort {
    /// The mark for Hermes's `turn_exit_reason`, if it names the step cap.
    pub fn from_exit_reason(reason: &str) -> Option<Self> {
        let counts = reason.strip_prefix("max_iterations_reached(")?;
        let counts = counts.split_once(')').map_or(counts, |(inside, _)| inside);
        let (steps, limit) = counts.split_once('/').unzip();
        let number = |text: Option<&str>| text.and_then(|t| t.trim().parse().ok());
        Some(Self {
            steps: number(steps),
            limit: number(limit),
            saved_branch: None,
        })
    }
    /// The plain words every view uses, such as "cut short (60 of 60 steps)".
    pub fn describe(&self) -> String {
        match (self.steps, self.limit) {
            (Some(steps), Some(limit)) => format!("cut short ({steps} of {limit} steps)"),
            _ => "cut short at its step limit".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecoveredReport {
    /// The worktree-relative path the script declared.
    pub path: String,
    /// Content address of the original file in the run's blob store.
    pub sha256: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AgentOutcome {
    Completed(Value),
    /// The agent's reply, kept, from a turn Hermes stopped at its step cap. The script gets the
    /// value as it would for `Completed`, with the mark beside it.
    CutShort {
        value: Value,
        cut_short: CutShort,
    },
    Failed {
        reason: String,
    },
    /// A failed turn with a schema-validated report kept from its worktree.
    FailedWithReport {
        reason: String,
        value: Value,
        report: RecoveredReport,
    },
    Skipped,
    /// A turn of a swarm whose prompt the gateway never took. The swarm ends without it, and it
    /// runs on the next resume.
    NotStarted {
        reason: String,
    },
    /// Ended because the run's budget ran out; the call rejects with `BudgetExhaustedError`.
    Stopped {
        reason: String,
    },
    Abort {
        reason: String,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct BudgetSnapshot {
    pub tokens_total: Option<u64>,
    pub tokens_spent: u64,
    pub money_total: Option<f64>,
    pub money_spent: f64,
}
/// What a script read of its budget before a swarm opened, counted from the swarm before.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct BudgetReadings {
    pub reads: u64,
    /// The first reading, and each that differs from the one before it, with how many came before.
    /// So a script that reads in a loop takes no more room than one that reads once.
    pub changes: Vec<(u64, BudgetSnapshot)>,
}
impl BudgetReadings {
    pub fn is_empty(&self) -> bool {
        self.reads == 0
    }
    pub(crate) fn push(&mut self, read: BudgetSnapshot) {
        if self.changes.last().is_none_or(|(_, last)| *last != read) {
            self.changes.push((self.reads, read));
        }
        self.reads += 1;
    }
    /// The reading that so many others came before.
    pub(crate) fn at(&self, place: u64) -> Option<BudgetSnapshot> {
        let after = self.changes.partition_point(|(from, _)| *from <= place);
        let (_, read) = self.changes.get(after.checked_sub(1)?)?;
        (place < self.reads).then_some(*read)
    }
}
/// How the reasons of [`exhausted`] start.
pub(crate) const NO_TOKENS: &str = "token budget exhausted";
pub(crate) const NO_MONEY: &str = "money budget exhausted";

/// Why a budget refuses new work, naming what was spent; `None` while work may continue.
pub fn exhausted(b: &BudgetSnapshot) -> Option<String> {
    if let Some(total) = b.tokens_total.filter(|total| b.tokens_spent >= *total) {
        return Some(format!("{NO_TOKENS} (spent {} of {total})", b.tokens_spent));
    }
    b.money_total
        .filter(|total| b.money_spent >= *total)
        .map(|total| format!("{NO_MONEY} (spent {} of {total})", b.money_spent))
}
/// The budgets that may have to be larger for a run to go on that stopped for `reason`: the one
/// that a reason of [`exhausted`] names, and both when it names neither.
pub fn budgets_to_raise(reason: &str) -> &'static [BudgetKind] {
    if reason.starts_with(NO_TOKENS) {
        &[BudgetKind::Tokens]
    } else if reason.starts_with(NO_MONEY) {
        &[BudgetKind::Money]
    } else {
        &[BudgetKind::Tokens, BudgetKind::Money]
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WorkflowRef {
    Name(String),
    ScriptPath(String),
}
pub trait WorkflowResolver: Send + Sync + 'static {
    fn resolve(&self, reference: &WorkflowRef) -> Result<String, ResolveError>;
}
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    #[error("not found")]
    NotFound,
    #[error("unreadable: {0}")]
    Unreadable(String),
}
#[derive(Clone, Debug, Default)]
pub struct MapResolver {
    names: HashMap<String, String>,
    paths: HashMap<String, String>,
}
impl MapResolver {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with_name(mut self, name: &str, source: &str) -> Self {
        self.names.insert(name.into(), source.into());
        self
    }
    pub fn with_path(mut self, path: &str, source: &str) -> Self {
        self.paths.insert(path.into(), source.into());
        self
    }
}
impl WorkflowResolver for MapResolver {
    fn resolve(&self, reference: &WorkflowRef) -> Result<String, ResolveError> {
        match reference {
            WorkflowRef::Name(n) => self.names.get(n),
            WorkflowRef::ScriptPath(p) => self.paths.get(p),
        }
        .cloned()
        .ok_or(ResolveError::NotFound)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunOutcome {
    Completed { result: Value },
    Failed { error: ScriptFailure },
    Aborted { reason: String },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScriptFailure {
    pub name: String,
    pub message: String,
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub stack: Option<String>,
    pub workflow_path: Vec<String>,
}

pub struct RunHandle {
    pub events: mpsc::UnboundedReceiver<EngineEvent>,
    pub cancel: CancellationToken,
    pub outcome: oneshot::Receiver<RunOutcome>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum EngineEvent {
    Started {
        meta: WorkflowMeta,
        warnings: Vec<String>,
    },
    Phase {
        title: String,
        workflow_path: Vec<String>,
    },
    Log {
        message: String,
        workflow_path: Vec<String>,
    },
    AgentStarted {
        request: AgentRequest,
        replayed: bool,
    },
    AgentRefused {
        label: String,
        phase: Option<String>,
        workflow_path: Vec<String>,
        reason: String,
    },
    AgentFinished {
        call_id: CallId,
        completion_seq: Option<u64>,
        outcome: OutcomeKind,
        /// What the budget read when a turn of a swarm ended: the swarm goes on by it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        budget: Option<BudgetSnapshot>,
        /// What else the swarm went on by: when it was, and why the turn could not go on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<Box<TurnEnd>>,
    },
    ChildStarted {
        workflow_path: Vec<String>,
        meta: WorkflowMeta,
        warnings: Vec<String>,
    },
    ChildFinished {
        workflow_path: Vec<String>,
        ok: bool,
    },
    ReplayDiverged {
        at_seq: u64,
    },
    /// A swarm opened. Its turns are ordinary agents whose request names the swarm.
    SwarmOpened {
        /// The swarm's number in the run, from 1.
        swarm: u32,
        workflow_path: Vec<String>,
        charter: Charter,
        #[serde(default, skip_serializing_if = "BudgetReadings::is_empty")]
        budget: BudgetReadings,
        /// The journal lines of the answers that the script had by then. The journal fills this
        /// in, because an agent can have an answer on each route it was tried on.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        answers: Vec<u64>,
        /// What the swarm starts with.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        left: Option<BudgetSnapshot>,
        /// The commit that it changes files from.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tip: Option<String>,
    },
    /// The run has another budget than the open swarm last knew, because a resume was given one.
    SwarmBudget {
        swarm: u32,
        left: BudgetSnapshot,
    },
    /// Only the part of the budget that is kept for the final turn of the open swarm was left, so
    /// the turns that worked then had to end.
    SwarmShare {
        swarm: u32,
        left: BudgetSnapshot,
        /// Those turns, by their numbers in the swarm.
        turns: Vec<u32>,
        /// The calls that they are. They end without another try, now and on a resume.
        calls: Vec<CallId>,
    },
    /// The budget was raised before the final turn that it called for was sent, so that turn ends
    /// without having begun, and the work goes on.
    SwarmLetGo {
        swarm: u32,
        call: CallId,
    },
    /// The run was resumed while the open swarm had routes closed that only a person can open.
    SwarmResumed {
        swarm: u32,
    },
    /// It was this time, and a route of the open swarm opened that work waited for.
    SwarmTime {
        swarm: u32,
        at_ms: i64,
    },
    /// The work of pieces that were done was joined, or could not be.
    SwarmLanded {
        swarm: u32,
        #[serde(flatten)]
        landed: Landed,
    },
    /// A check of the joined work runs. The swarm does not go by this.
    SwarmChecking {
        swarm: u32,
        #[serde(flatten)]
        check: Running,
    },
    /// The open swarm was told what the person decided.
    SwarmAnswered {
        swarm: u32,
        answer: Decision,
        source: ResolutionSource,
    },
    /// The person left a note for the open swarm. The rules say who reads it, or why nobody can.
    SwarmNote {
        swarm: u32,
        #[serde(flatten)]
        note: Note,
    },
    /// The person stopped a piece of the open swarm.
    SwarmStop {
        swarm: u32,
        #[serde(flatten)]
        stop: Stop,
        /// The turn that has to end for it. It ends without another try, now and on a resume.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        call: Option<CallId>,
        /// The question that nobody has to answer any more because of it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        withdraws: Option<String>,
    },
    /// The person moved a piece of the open swarm to another step.
    SwarmShift {
        swarm: u32,
        #[serde(flatten)]
        shift: Shift,
        /// The question that nobody has to answer any more because of it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        withdraws: Option<String>,
    },
    /// The person let a role of the open swarm use one more model, or wanted to. The charter of
    /// [`EngineEvent::SwarmOpened`] stays as it was approved.
    SwarmAddition {
        swarm: u32,
        #[serde(flatten)]
        addition: Addition,
        /// The rules did not take it, so it counts nowhere.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        is_refused: bool,
        /// The question that nobody has to answer any more because of it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        withdraws: Option<String>,
    },
    /// The person raised the limits of the open swarm, or wanted to.
    SwarmRaise {
        swarm: u32,
        #[serde(flatten)]
        raise: Raise,
        /// The rules did not take it, so it counts nowhere.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        is_refused: bool,
    },
    /// The budget ended a swarm before it was done. A resume with a larger one goes on with it.
    SwarmPaused {
        swarm: u32,
        reason: String,
        /// Why the final answer is missing for which a part of the budget was kept. The reason
        /// ends with it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        no_answer: Option<String>,
        /// What it has so far, as [`EngineEvent::SwarmClosed`] would have given it to the script.
        result: Value,
    },
    /// Finished work could not be joined, so the swarm ended. A resume tries it again.
    SwarmNotJoined {
        swarm: u32,
        reason: String,
    },
    /// The swarm ended and the script got its result.
    SwarmClosed {
        swarm: u32,
        outcome: SwarmOutcome,
        reason: String,
    },
    /// The agents are done, and an approved Hyper run joins their work.
    WorkJoin {
        step: WorkJoin,
    },
    Finished {
        outcome: RunOutcomeKind,
    },
}
/// What a run does with the work of its agents after the last one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkJoin {
    Joining {
        assignments: usize,
    },
    Checking,
    /// A swarm checks its joined work. A view makes this out of the event of the swarm.
    SwarmCheck {
        command: String,
        since_ms: i64,
        usual_ms: Option<u64>,
    },
}
/// A check that takes this long, and ten times as long as the first one took, may hang.
const LONG_CHECK_MS: u64 = 600_000;
impl WorkJoin {
    /// The check of a swarm that began at this time.
    pub(crate) fn of_swarm(check: Running, since_ms: i64) -> Self {
        Self::SwarmCheck {
            command: check.command,
            since_ms,
            usual_ms: check.usual_ms,
        }
    }
    /// Whether this event of the engine says that no check of a swarm is at work any more.
    pub(crate) fn ends_with(event: &str) -> bool {
        matches!(
            event,
            "swarm_landed" | "swarm_not_joined" | "swarm_paused" | "swarm_closed"
        )
    }
    /// Whether a person should look at it. Nothing ends it by itself.
    pub fn may_hang(&self, now_ms: i64) -> bool {
        let Self::SwarmCheck {
            since_ms, usual_ms, ..
        } = self
        else {
            return false;
        };
        let took = u64::try_from(now_ms.saturating_sub(*since_ms)).unwrap_or(0);
        took > LONG_CHECK_MS && took > usual_ms.unwrap_or(0).saturating_mul(10)
    }
    /// What a view says in the place of "running".
    pub fn describe(&self) -> String {
        match self {
            Self::Joining { assignments: 1 } => "joining the work of 1 assignment".into(),
            Self::Joining { assignments } => {
                format!("joining the work of {assignments} assignments")
            }
            Self::Checking => "running the check".into(),
            Self::SwarmCheck {
                command, since_ms, ..
            } => {
                let now = crate::runner::files::now_ms();
                let took = u64::try_from(now.saturating_sub(*since_ms)).unwrap_or(0);
                let took = crate::join::about(std::time::Duration::from_millis(took));
                let command =
                    talaria_core::text::sanitize(command.lines().next().unwrap_or_default());
                match self.may_hang(now) {
                    true => format!(
                        "needs you: the check `{command}` has been running for {took} and may hang"
                    ),
                    false => format!("running the check `{command}`, for {took}"),
                }
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OutcomeKind {
    Completed,
    /// Completed with a kept reply, but Hermes stopped the agent at its step cap.
    CutShort {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        steps: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        saved_branch: Option<String>,
    },
    Failed {
        reason: String,
    },
    Skipped,
    /// A turn of a swarm that never got to an agent.
    NotStarted {
        reason: String,
    },
    Stopped {
        reason: String,
    },
    Aborted,
    Abandoned,
}
impl OutcomeKind {
    /// What to call an end without the whole work done. `None` for a completed agent.
    pub fn incomplete(&self) -> Option<&'static str> {
        Some(match self {
            Self::Completed => return None,
            Self::CutShort { .. } => "cut short",
            Self::Failed { .. } => "failed",
            Self::Skipped => "skipped",
            Self::NotStarted { .. } => "never started",
            Self::Stopped { .. } | Self::Aborted | Self::Abandoned => "stopped",
        })
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOutcomeKind {
    Completed,
    /// The script returned, but the budget refused or stopped at least one agent.
    BudgetExhausted,
    /// The script returned, but at least one agent failed.
    CompletedWithFailures,
    Failed,
    Aborted,
}

pub(crate) fn failure(name: &str, message: impl Into<String>) -> RunOutcome {
    RunOutcome::Failed {
        error: ScriptFailure {
            name: name.into(),
            message: message.into(),
            line: None,
            column: None,
            stack: None,
            workflow_path: Vec::new(),
        },
    }
}

// Trait objects stay owned by the runner; callers can share backend implementations.
pub(crate) type Backend = Arc<dyn AgentBackend>;

#[cfg(test)]
mod tests {
    use super::{BudgetKind, BudgetSnapshot, CutShort, budgets_to_raise, exhausted};

    #[test]
    fn a_reason_tells_which_budget_was_used_up() {
        let spent = BudgetSnapshot {
            tokens_total: Some(60),
            tokens_spent: 61,
            money_total: Some(0.4),
            money_spent: 0.5,
        };
        let tokens = exhausted(&spent).unwrap();
        assert_eq!(budgets_to_raise(&tokens), [BudgetKind::Tokens]);
        let money = exhausted(&BudgetSnapshot {
            tokens_total: None,
            ..spent
        });
        assert_eq!(budgets_to_raise(&money.unwrap()), [BudgetKind::Money]);
        for unknown in ["", "budget exhausted", "money"] {
            let both = [BudgetKind::Tokens, BudgetKind::Money];
            assert_eq!(budgets_to_raise(unknown), both, "{unknown}");
        }
    }

    #[test]
    fn the_step_cap_exit_reason_gives_the_counts() {
        let cut = CutShort::from_exit_reason("max_iterations_reached(12/60)").unwrap();
        assert_eq!((cut.steps, cut.limit), (Some(12), Some(60)));
        assert_eq!(cut.describe(), "cut short (12 of 60 steps)");
    }

    #[test]
    fn an_exit_reason_without_counts_is_still_cut_short() {
        for reason in [
            "max_iterations_reached(",
            "max_iterations_reached(x/y)",
            "max_iterations_reached(5)",
        ] {
            let cut = CutShort::from_exit_reason(reason).unwrap();
            assert_eq!(cut.describe(), "cut short at its step limit", "{reason}");
        }
    }

    #[test]
    fn other_exit_reasons_are_not_cut_short() {
        for reason in [
            "completed",
            "budget_exhausted",
            "max_iterations",
            "error_near_max_iterations(1/2)",
        ] {
            assert_eq!(CutShort::from_exit_reason(reason), None, "{reason}");
        }
    }
}
