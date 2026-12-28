use super::blobs::BlobRef;
use crate::tokens::{CacheTracker, Reading, Tokens};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use talaria_core::subagents::SubagentTree;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    #[default]
    Queued,
    Running,
    Waiting,
    Unknown,
    Ended,
    Stopping,
    Done,
    Failed,
    Skipped,
}
impl AgentState {
    pub fn terminal(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Skipped)
    }
    pub fn needs_you(self) -> bool {
        matches!(self, Self::Unknown | Self::Waiting)
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Unknown => "unknown",
            Self::Ended => "ended",
            Self::Stopping => "stopping",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }
    pub fn glyph(self) -> char {
        match self {
            Self::Done => '✓',
            Self::Failed => '✗',
            Self::Skipped => '—',
            Self::Running => '◐',
            Self::Unknown | Self::Waiting => '●',
            Self::Queued => '○',
            Self::Stopping => '◌',
            Self::Ended => '?',
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    #[default]
    Running,
    Completed,
    /// The script returned, but at least one agent failed.
    CompletedWithFailures,
    BudgetExhausted,
    Failed,
    Aborted,
}
impl RunState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::CompletedWithFailures => "completed with failures",
            Self::BudgetExhausted => "budget exhausted",
            Self::Failed => "failed",
            Self::Aborted => "aborted",
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub total: usize,
    pub done: usize,
    pub running: usize,
    pub needs_you: usize,
    pub failed: usize,
    pub queued: usize,
    pub skipped: usize,
    pub ended: usize,
}
impl Counts {
    pub fn add(&mut self, state: AgentState) {
        self.total += 1;
        match state {
            AgentState::Done => self.done += 1,
            AgentState::Running | AgentState::Stopping => self.running += 1,
            AgentState::Unknown | AgentState::Waiting => self.needs_you += 1,
            AgentState::Failed => self.failed += 1,
            AgentState::Queued => self.queued += 1,
            AgentState::Skipped => self.skipped += 1,
            AgentState::Ended => self.ended += 1,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RunNode {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script_status: Option<String>,
    pub run_id: String,
    pub state: RunState,
    /// What the run does with the work of its agents after the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work_join: Option<crate::engine::WorkJoin>,
    /// When the latest check of a swarm ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked_at_ms: Option<i64>,
    pub previous_execution: Option<RunState>,
    pub started_at_ms: Option<i64>,
    pub finished_at_ms: Option<i64>,
    pub counts: Counts,
    /// Tokens the budget counts: everything except cache reads.
    pub tokens: u64,
    /// Cache reads Hermes reported, kept apart from `tokens`.
    pub cache_read: u64,
    /// Settled turns whose cache reads were not reported; their tokens are all in `tokens`.
    pub cache_unknown_turns: u32,
    pub tokens_unknown: bool,
    pub money: Option<f64>,
    pub unpriced: usize,
    pub logs: VecDeque<String>,
    /// Calls the budget refused before they started, in this execution.
    pub refused: usize,
    /// Agents the budget ended after they started; their rows show as failed.
    pub budget_stopped: usize,
    /// Why the budget refused or stopped an agent last, in this execution.
    #[serde(skip)]
    pub budget_reason: Option<String>,
    /// The tokens and dollars the run may use. Unknown once it was resumed, because the journal
    /// does not say whether the resume was given others, until a swarm is told of them.
    #[serde(skip)]
    pub token_budget: Option<u64>,
    #[serde(skip)]
    pub money_budget: Option<f64>,
    /// The run started without a question, under a person's yes for the whole session.
    #[serde(skip)]
    pub is_under_session_yes: bool,
}
impl RunNode {
    /// What the run is at, in the words of a view.
    pub fn at(&self) -> String {
        match &self.work_join {
            Some(step) => step.describe(),
            None => self.state.as_str().into(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhaseNode {
    pub title: String,
    pub assignment: Option<crate::hivecode_plan::PlanNode>,
    /// What the assignment waits for, and whose work it starts from.
    pub dependencies: String,
    pub workflow_path: Vec<String>,
    pub agents: Vec<String>,
    pub counts: Counts,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildNode {
    pub workflow_path: Vec<String>,
    pub name: String,
}
pub struct AgentNode {
    pub key: String,
    pub(crate) order: u64,
    pub label: String,
    pub phase: Option<String>,
    pub workflow_path: Vec<String>,
    pub call_id: Option<crate::engine::CallId>,
    /// Which turn of a swarm this agent is.
    pub swarm: Option<Box<crate::swarm::SwarmTurn>>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub effort: Option<String>,
    /// What its folder started with of the work of others, and what is not in it.
    pub start: Option<String>,
    pub state: AgentState,
    pub attempt: u32,
    pub turn: u32,
    pub session_id: Option<String>,
    pub stored_session_id: Option<String>,
    pub admission_id: Option<String>,
    pub admission_status: Option<String>,
    pub execution_generation: Option<i64>,
    /// When the current attempt began.
    pub started_at_ms: i64,
    /// When the first attempt began, whatever ran again since.
    pub first_started_at_ms: i64,
    pub finished_at_ms: Option<i64>,
    /// What this agent's settled turns used.
    pub settled: Tokens,
    /// Tokens the budget counts, settled plus streamed so far: everything except cache reads.
    pub tokens: u64,
    /// Cache reads Hermes reported, settled plus streamed so far.
    pub cache_read: u64,
    /// Settled turns whose cache reads were not reported; their tokens are all in `tokens`.
    pub cache_unknown_turns: u32,
    pub tokens_unknown: bool,
    pub money: Option<f64>,
    pub last_outcome: Option<String>,
    /// No model worked on this turn of a swarm, so the swarm does not count it.
    pub unpaid: bool,
    /// Why the agent failed, from its journaled outcome.
    pub failure: Option<String>,
    /// Set when Hermes stopped the agent at its step cap and its reply was kept: "cut short
    /// (60 of 60 steps)".
    pub cut_short: Option<String>,
    /// A Hermes guardrail stopped a turn in the current attempt, even if a later turn succeeded.
    pub guardrail_halt: Option<String>,
    /// Relative path of the worker report Talaria retained alongside a failed outcome.
    pub recovered_report: Option<String>,
    /// The step Hermes last reported for the running agent.
    pub step: Option<u32>,
    pub attention: Option<String>,
    pub last_tool: Option<String>,
    pub prompt: Option<String>,
    pub prompt_ref: Option<BlobRef>,
    pub tail: VecDeque<String>,
    pub subagents: SubagentTree,
    pub restart_requested: bool,
    /// How many times Talaria started this agent again after it ran out of context. Kept
    /// across attempts, unlike the rest of an attempt's state.
    pub overflow_restarts: u32,
    pub stopped: bool,
    pub controls_disabled: bool,
    pub(crate) failure_reason: Option<String>,
    /// Why the try before this one failed, until this one gets its turn.
    pub(crate) waits_after: Option<String>,
    pub(crate) timeout_seq: Option<u64>,
    pub(crate) ended: bool,
    pub(crate) live_active: bool,
    pub(crate) stopping: bool,
    pub(crate) prompts: HashSet<(String, String, i64)>,
    pub(crate) settlements: HashSet<String>,
    pub(crate) settled_sessions: HashMap<String, Tokens>,
    pub(crate) live_sessions: HashMap<String, Reading>,
    pub(crate) cache: CacheTracker<u64>,
}
impl AgentNode {
    pub(crate) fn new(key: String, at_ms: i64) -> Self {
        Self {
            label: key.clone(),
            key,
            order: u64::MAX,
            phase: None,
            workflow_path: vec![],
            call_id: None,
            swarm: None,
            model: None,
            provider: None,
            effort: None,
            start: None,
            state: AgentState::Queued,
            attempt: 0,
            turn: 0,
            session_id: None,
            stored_session_id: None,
            admission_id: None,
            admission_status: None,
            execution_generation: None,
            started_at_ms: at_ms,
            first_started_at_ms: at_ms,
            finished_at_ms: None,
            settled: Tokens::default(),
            tokens: 0,
            cache_read: 0,
            cache_unknown_turns: 0,
            tokens_unknown: false,
            money: None,
            last_outcome: None,
            unpaid: false,
            failure: None,
            cut_short: None,
            guardrail_halt: None,
            recovered_report: None,
            step: None,
            attention: None,
            last_tool: None,
            prompt: None,
            prompt_ref: None,
            tail: VecDeque::new(),
            subagents: SubagentTree::new(),
            restart_requested: false,
            overflow_restarts: 0,
            stopped: false,
            controls_disabled: false,
            failure_reason: None,
            waits_after: None,
            timeout_seq: None,
            ended: false,
            live_active: false,
            stopping: false,
            prompts: HashSet::new(),
            settlements: HashSet::new(),
            settled_sessions: HashMap::new(),
            live_sessions: HashMap::new(),
            cache: CacheTracker::new(),
        }
    }
    pub fn duration_ms(&self, now_ms: i64) -> i64 {
        self.finished_at_ms
            .unwrap_or(now_ms)
            .saturating_sub(self.started_at_ms)
            .max(0)
    }
    pub(crate) fn derive(&mut self) {
        self.state = match self.last_outcome.as_deref() {
            Some("completed") => AgentState::Done,
            Some("failed" | "interrupted" | "stopped" | "cancelled") => AgentState::Failed,
            Some("skipped") => AgentState::Skipped,
            _ if self.attention.is_some() => AgentState::Unknown,
            _ if self.ended => AgentState::Ended,
            _ if !self.prompts.is_empty() => AgentState::Waiting,
            _ if self.stopping => AgentState::Stopping,
            _ if self.live_active || self.admission_status.as_deref() == Some("started") => {
                AgentState::Running
            }
            _ => AgentState::Queued,
        };
        let live = self
            .live_sessions
            .iter()
            .map(|(s, r)| {
                r.tokens()
                    .beyond(self.settled_sessions.get(s).copied().unwrap_or_default())
            })
            .fold(Tokens::default(), Tokens::plus);
        let shown = self.settled.plus(live);
        self.tokens = shown.counted;
        self.cache_read = shown.cache_read;
    }
    /// The gateway took the agent's turn. It answers `queued` for every turn, also for one it begins
    /// at once, and only a live connection tells more.
    pub fn is_admitted(&self) -> bool {
        self.admission_status.is_some()
    }
    /// What a row says about the agent beyond its state: the kept mark of a cut short agent, or
    /// the step a running agent is on.
    pub fn progress_note(&self) -> Option<String> {
        if let Some(cut_short) = &self.cut_short {
            return Some(cut_short.clone());
        }
        if self.state == AgentState::Running {
            return self.step.map(|step| format!("step {step}"));
        }
        None
    }
    pub(crate) fn push_tail(&mut self, text: &str) {
        for line in text.lines().filter(|s| !s.is_empty()) {
            self.tail.push_back(line.chars().take(200).collect());
            while self.tail.len() > 4 {
                self.tail.pop_front();
            }
        }
    }
}
/// A token count as people read it: whole below a thousand, then thousands and millions with
/// one decimal ("950", "412.3k", "5.8M"). Every screen that shows a count uses this.
pub fn format_tokens(n: u64) -> String {
    let n = u128::from(n);
    if n < 1000 {
        return n.to_string();
    }
    let thousands = (n * 10 + 500) / 1000;
    if thousands < 10_000 {
        return format!("{}.{}k", thousands / 10, thousands % 10);
    }
    let millions = (n * 10 + 500_000) / 1_000_000;
    format!("{}.{}M", millions / 10, millions % 10)
}
pub fn format_money(n: Option<f64>) -> String {
    n.map_or_else(|| "cost unknown".into(), |n| format!("${n:.2}"))
}
