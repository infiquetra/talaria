//! Journal-owned rows with optional, non-authoritative live enrichment.
pub mod agent_session;
pub mod blobs;
pub mod control;
pub mod live;
pub mod model_field;
mod nodes;
pub mod note_field;
pub mod notes;
pub mod raise_field;
pub mod step_field;
pub mod swarm;
pub mod swarm_view;
pub mod tail;
pub mod text;
pub use blobs::{BlobError, BlobRef, load_text};
pub use control::*;
pub use live::{
    Filter, ProgressEffect, ProgressInput, ProgressKey, ProgressState, SchedulerSnapshot,
    SchedulerWait, SchedulerWaitEvent, WaitView, update,
};
pub use nodes::*;
pub use tail::Tail;
pub mod journal_tree {
    pub use super::{
        AgentNode, AgentState, ChildNode, Counts, PhaseNode, RunNode, RunProgress, RunState, Tail,
    };
}

use crate::{
    hivecode_plan::{STARTS_FROM, dependencies},
    journal::{Manifest, OpenQuestion, RecordLine},
    swarm::added::Addition,
    tokens::Reading,
};
use serde_json::Value;
use std::collections::HashMap;

/// When the engine asked for an agent.
struct Start {
    order: u64,
    /// The latest time, after a resume.
    at_ms: i64,
    first_at_ms: i64,
}

pub struct RunProgress {
    pub run: RunNode,
    pub phases: Vec<PhaseNode>,
    pub children: Vec<ChildNode>,
    pub agents: Vec<AgentNode>,
    pub last_seq: u64,
    pub last_at_ms: Option<i64>,
    pub last_intent_ms: Option<i64>,
    indices: HashMap<String, usize>,
    sessions: HashMap<String, usize>,
    calls: HashMap<String, usize>,
    starts: HashMap<String, Start>,
    swarm_turns: HashMap<String, Box<crate::swarm::SwarmTurn>>,
    not_started: HashMap<String, String>,
    question: OpenQuestion,
    next_order: u64,
    phase_indices: HashMap<(Vec<String>, String), usize>,
    /// The tokens and dollars that the run may use, as far as its swarm was told.
    pub(crate) budget: (Option<u64>, Option<f64>),
    /// What the models cost when the run started.
    pub(crate) prices: crate::staffing::PriceBook,
}
impl RunProgress {
    pub fn blank(manifest: &Manifest) -> Self {
        Self::from_records(manifest, &[])
    }
    /// Key and episode of the question that a swarm waits on.
    pub fn question(&self) -> Option<(&str, u32)> {
        self.question.get()
    }
    pub fn agents(&self) -> &[AgentNode] {
        &self.agents
    }
    /// Why no agent got the latest turn of this piece of a swarm, or of its coordinator. The swarm
    /// has not heard of it, and a resume starts the turn again.
    pub fn not_started(&self, swarm: u32, piece: Option<&str>) -> Option<&str> {
        self.not_started.iter().find_map(|(call, reason)| {
            let turn = self.swarm_turns.get(call)?;
            let is_it = (turn.swarm, turn.piece.as_deref()) == (swarm, piece);
            is_it.then_some(reason.as_str())
        })
    }
    pub fn empty(name: String) -> Self {
        Self {
            run: RunNode {
                name,
                ..RunNode::default()
            },
            phases: vec![],
            children: vec![],
            agents: vec![],
            last_seq: 0,
            last_at_ms: None,
            last_intent_ms: None,
            indices: HashMap::new(),
            sessions: HashMap::new(),
            calls: HashMap::new(),
            starts: HashMap::new(),
            swarm_turns: HashMap::new(),
            not_started: HashMap::new(),
            question: OpenQuestion::default(),
            next_order: 0,
            phase_indices: HashMap::new(),
            budget: (None, None),
            prices: crate::staffing::PriceBook::from_snapshot(&Value::Null),
        }
    }
    pub fn from_records(manifest: &Manifest, lines: &[RecordLine]) -> Self {
        let mut result =
            Self::empty(crate::builtins::canonical_name(&manifest.workflow.name).to_owned());
        result.run.run_id = manifest.run_id.as_str().to_owned();
        let budget = &manifest.roster["budget"];
        result.run.token_budget = budget["tokens"].as_u64();
        result.run.money_budget = budget["money_usd"].as_f64();
        result.budget = (result.run.token_budget, result.run.money_budget);
        result.prices = crate::staffing::PriceBook::from_snapshot(&manifest.roster);
        let yes = &manifest.approval_policy[crate::runner::execute::SESSION_YES];
        result.run.is_under_session_yes = yes.is_object();
        if manifest.approval_policy["hivecode_plan"] == true
            && let Some(value) = manifest.args.as_ref().and_then(|a| a.get("hivecode_plan"))
            && let Ok(plan) =
                serde_json::from_value::<crate::hivecode_plan::HivecodePlan>(value.clone())
        {
            // A run that an older version started has no such starts.
            let starts = manifest.args.as_ref().map(|args| &args[STARTS_FROM]);
            let starts = starts.unwrap_or(&Value::Null);
            for node in plan.nodes {
                let i = result.phase(&[], &node.title);
                let from = strings(&starts[node.id.as_str()]);
                result.phases[i].dependencies = dependencies(&node, &from);
                result.phases[i].assignment = Some(node);
            }
        }
        for line in lines {
            result.apply_inner(line);
        }
        result.recount();
        result
    }
    pub fn run(&self) -> &RunNode {
        &self.run
    }
    pub fn agent(&self, key: &str) -> Option<&AgentNode> {
        self.indices.get(key).map(|i| &self.agents[*i])
    }
    pub fn agent_mut(&mut self, key: &str) -> Option<&mut AgentNode> {
        let i = *self.indices.get(key)?;
        self.agents.get_mut(i)
    }
    pub fn for_session_mut(&mut self, session: &str) -> Option<&mut AgentNode> {
        let i = *self.sessions.get(session)?;
        self.agents.get_mut(i)
    }
    /// The agent whose current attempt is bound to this session id, stored or runtime.
    pub fn for_session(&self, session: &str) -> Option<&AgentNode> {
        self.sessions.get(session).map(|i| &self.agents[*i])
    }
    /// The agent the journal recorded for a call: its digest and which repeat of it this is.
    pub fn for_call(&self, digest: &str, occurrence: u32) -> Option<&AgentNode> {
        self.calls
            .get(&format!("{digest}#{occurrence}"))
            .map(|i| &self.agents[*i])
    }
    pub fn bind_runtime(&mut self, stored: &str, runtime: &str) {
        if let Some(i) = self.sessions.get(stored).copied() {
            self.sessions.insert(runtime.into(), i);
            let a = &mut self.agents[i];
            if let Some(previous) = a.session_id.replace(runtime.into())
                && previous != runtime
            {
                if let Some(n) = a.settled_sessions.remove(&previous) {
                    let slot = a.settled_sessions.entry(runtime.into()).or_default();
                    *slot = slot.plus(n);
                }
                if let Some(n) = a.live_sessions.remove(&previous) {
                    let kept = Reading::latest(a.live_sessions.get(runtime).copied(), n);
                    a.live_sessions.insert(runtime.into(), kept);
                }
            }
        }
    }
    pub fn apply(&mut self, line: &RecordLine) {
        self.apply_inner(line);
        self.recount();
    }
    pub fn apply_all(&mut self, lines: &[RecordLine]) {
        for line in lines {
            self.apply_inner(line);
        }
        self.recount();
    }
    fn phase(&mut self, path: &[String], title: &str) -> usize {
        let id = (path.to_vec(), title.to_string());
        if let Some(i) = self.phase_indices.get(&id) {
            return *i;
        }
        let i = self.phases.len();
        self.phase_indices.insert(id, i);
        self.phases.push(PhaseNode {
            title: title.into(),
            assignment: None,
            dependencies: String::new(),
            workflow_path: path.to_vec(),
            agents: vec![],
            counts: Counts::default(),
        });
        i
    }
    fn apply_inner(&mut self, line: &RecordLine) {
        if line.seq <= self.last_seq {
            return;
        }
        self.last_seq = line.seq;
        self.last_at_ms = Some(line.at_ms);
        self.question.apply(&line.record);
        // The journal owns the versioned record encoding, including opaque receipt values.
        let Ok(record) = serde_json::to_value(&line.record) else {
            return;
        };
        let kind = string(&record, "t");
        match kind.as_str() {
            "run_started" | "run_resumed" => {
                if self.run.state != RunState::Running {
                    self.run.previous_execution = Some(self.run.state);
                }
                self.run.state = RunState::Running;
                self.run.work_join = None;
                self.run.script_status = None;
                self.run.finished_at_ms = None;
                self.run.refused = 0;
                self.run.budget_reason = None;
                if kind == "run_resumed" {
                    self.run.token_budget = None;
                    self.run.money_budget = None;
                }
                if self.run.started_at_ms.is_none() {
                    self.run.started_at_ms = Some(line.at_ms);
                }
                for a in &mut self.agents {
                    a.stopping = false;
                    a.controls_disabled = false;
                    a.derive();
                }
                return;
            }
            "run_finished" => {
                self.run.state = match string(&record, "outcome").as_str() {
                    "completed" => RunState::Completed,
                    "completed_with_failures" => RunState::CompletedWithFailures,
                    "budget_exhausted" => RunState::BudgetExhausted,
                    "aborted" => RunState::Aborted,
                    _ => RunState::Failed,
                };
                self.run.work_join = None;
                self.run.finished_at_ms = Some(line.at_ms);
                return;
            }
            "engine" => {
                self.engine(&record["event"], line.at_ms);
                return;
            }
            _ => {}
        }
        let Some(key) = record["key"].as_str() else {
            return;
        };
        let key = key.to_string();
        let i = if let Some(i) = self.indices.get(&key) {
            *i
        } else {
            if !matches!(kind.as_str(), "call_intent" | "call_finished") {
                return;
            }
            let i = self.agents.len();
            self.indices.insert(key.clone(), i);
            self.agents.push(AgentNode::new(key.clone(), line.at_ms));
            if kind == "call_finished" {
                let phase = self.phase(&[], "Agents");
                self.phases[phase].agents.push(key.clone());
            }
            i
        };
        if kind == "call_intent" {
            let phase = record["phase"].as_str().map(str::to_owned);
            let path = strings(&record["workflow_path"]);
            let old = &self.agents[i];
            let old_phase = (
                old.workflow_path.clone(),
                old.phase.clone().unwrap_or_else(|| "Agents".into()),
            );
            let new_phase = (
                path.clone(),
                phase.clone().unwrap_or_else(|| "Agents".into()),
            );
            if old_phase != new_phase
                && let Some(index) = self.phase_indices.get(&old_phase)
            {
                self.phases[*index]
                    .agents
                    .retain(|existing| existing != &key);
            }
            let p = self.phase(&path, phase.as_deref().unwrap_or("Agents"));
            if !self.phases[p].agents.contains(&key) {
                self.phases[p].agents.push(key.clone());
            }
            self.last_intent_ms = Some(line.at_ms);
        }
        let a = &mut self.agents[i];
        a.controls_disabled = false;
        let attempt = record["attempt"].as_u64().unwrap_or(0) as u32;
        if attempt < a.attempt {
            return;
        }
        if attempt > a.attempt {
            a.session_id = None;
            a.stored_session_id = None;
            self.sessions.retain(|_, index| *index != i);
            a.attempt = attempt;
            a.turn = 0;
            a.last_outcome = None;
            a.failure = None;
            a.cut_short = None;
            a.guardrail_halt = None;
            a.recovered_report = None;
            a.step = None;
            a.attention = None;
            a.ended = false;
            a.stopping = false;
            a.stopped = false;
            a.live_active = false;
            a.admission_status = None;
            a.admission_id = None;
            a.execution_generation = None;
            a.finished_at_ms = None;
            a.started_at_ms = line.at_ms;
            a.prompts.clear();
            a.tail.clear();
            a.prompt = None;
            a.prompt_ref = None;
            a.last_tool = None;
            a.subagents = talaria_core::subagents::SubagentTree::new();
            a.restart_requested = false;
            a.waits_after = a.failure_reason.take();
        }
        match kind.as_str() {
            "call_intent" => {
                a.label = string(&record, "label");
                a.phase = record["phase"].as_str().map(str::to_owned);
                a.workflow_path = strings(&record["workflow_path"]);
                a.call_id = serde_json::from_value(record["call_id"].clone()).ok();
                if let Some(call) = &a.call_id {
                    let id = format!("{}#{}", call.digest, call.occurrence);
                    if let Some(start) = self.starts.get(&id) {
                        a.order = start.order;
                        a.started_at_ms = start.at_ms;
                        a.first_started_at_ms = start.first_at_ms;
                    }
                    a.swarm = self.swarm_turns.get(&id).cloned();
                    self.calls.insert(id, i);
                }
                a.model = record["launch"]["model"].as_str().map(str::to_owned);
                a.provider = record["launch"]["provider"].as_str().map(str::to_owned);
                a.effort = record["launch"]["effort"].as_str().map(str::to_owned);
                a.start = record["launch"]["start"].as_str().map(str::to_owned);
            }
            "session_bound" => {
                a.session_id = record["session_id"].as_str().map(str::to_owned);
                a.stored_session_id = record["stored_session_id"].as_str().map(str::to_owned);
                for s in [&a.session_id, &a.stored_session_id].into_iter().flatten() {
                    self.sessions.insert(s.clone(), i);
                }
            }
            "turn_intent" => {
                a.turn = record["turn"].as_u64().unwrap_or(0) as u32;
                a.waits_after = None;
                a.prompt = record["text"].as_str().map(str::to_owned);
                a.prompt_ref = serde_json::from_value(record["text_ref"].clone()).ok();
                a.step = None;
                a.admission_status = None;
                a.admission_id = None;
                a.live_active = false;
            }
            "turn_admitted" => {
                a.admission_id = record["admission_id"].as_str().map(str::to_owned);
                a.admission_status = record["status"].as_str().map(str::to_owned);
                if a.admission_status.as_deref() == Some("started") {
                    // Queued calls already have an intent; admission is also proof of resume.
                    self.last_intent_ms = Some(line.at_ms);
                }
                hold_generation(a, record["execution_generation"].as_i64());
            }
            "turn_settled" => {
                if let Some(warning) =
                    guardrail_halt(&record["result_meta"], record["final_text"].as_str())
                {
                    a.guardrail_halt = Some(warning);
                }
                let admission = string(&record, "admission_id");
                if a.settlements.insert(admission) {
                    let attempt = record["attempt"].as_u64().unwrap_or_default();
                    if let Some(turn) = a.cache.settle(attempt, &record["usage"]) {
                        a.settled = a.settled.plus(turn.tokens);
                        if !turn.cache_known {
                            a.cache_unknown_turns = a.cache_unknown_turns.saturating_add(1);
                        }
                        if let Some(session) = &a.session_id {
                            let slot = a.settled_sessions.entry(session.clone()).or_default();
                            *slot = slot.plus(turn.tokens);
                        }
                    } else {
                        a.tokens_unknown = true;
                    }
                    a.money = settled_money(&record["usage"]);
                }
                a.failure_reason = record["result_meta"]["failure_reason"]
                    .as_str()
                    .map(str::to_owned);
                a.stopped = record["outcome"].as_str() == Some("interrupted");
                if a.stopped {
                    a.last_outcome = Some("failed".into());
                    a.finished_at_ms = Some(line.at_ms);
                    a.live_active = false;
                    a.prompts.clear();
                }
                a.stopping = false;
                if let Some(text) = record["final_text"].as_str() {
                    a.push_tail(text);
                }
            }
            "call_attention" => {
                a.attention = Some(string(&record, "cause"));
                // A parked call has not ended, even when its stopped turn read as failed.
                a.last_outcome = None;
                a.finished_at_ms = None;
                hold_generation(a, record["execution_generation"].as_i64());
            }
            "call_resolved" => {
                a.attention = None;
            }
            "call_report_restart_requested" => {
                a.restart_requested = true;
            }
            "call_finished" => {
                // Engine outcomes and durable outcomes both use a tagged kind.
                let outcome = record["outcome"]
                    .as_str()
                    .or_else(|| record["outcome"]["kind"].as_str())
                    .unwrap_or("failed");
                a.recovered_report = if outcome == "failed_with_report" {
                    record["outcome"]["path"].as_str().map(str::to_owned)
                } else {
                    None
                };
                let outcome = if outcome == "failed_with_report" {
                    "failed"
                } else {
                    outcome
                };
                a.last_outcome = Some(outcome.into());
                a.cut_short = record["outcome"]["cut_short"].is_object().then(|| {
                    crate::engine::CutShort {
                        steps: record["outcome"]["cut_short"]["steps"]
                            .as_u64()
                            .and_then(|n| u32::try_from(n).ok()),
                        limit: record["outcome"]["cut_short"]["limit"]
                            .as_u64()
                            .and_then(|n| u32::try_from(n).ok()),
                        saved_branch: None,
                    }
                    .describe()
                });
                a.failure = (outcome == "failed")
                    .then(|| record["outcome"]["reason"].as_str().map(str::to_owned))
                    .flatten();
                a.step = None;
                // A retry finish after a context overflow is Talaria starting the agent again.
                if record["retry"].as_bool() == Some(true)
                    && a.failure_reason.as_deref() == Some(crate::journal::CONTEXT_OVERFLOW)
                {
                    a.overflow_restarts = a.overflow_restarts.saturating_add(1);
                }
                a.finished_at_ms = Some(line.at_ms);
                a.stopping = false;
                a.stopped |= outcome == "stopped";
                if let Some(reason) = record["outcome"]["reason"].as_str() {
                    a.stopped |= matches!(reason, "interrupted" | "stopped" | "cancelled");
                    a.push_tail(reason);
                }
            }
            _ => {}
        }
        a.derive();
    }
    /// What a swarm was told of the budget of the run, which a resume can have changed.
    fn read_budget(&mut self, event: &Value) {
        let left = match string(event, "event").as_str() {
            "swarm_opened" | "swarm_budget" => &event["left"],
            "agent_finished" => &event["budget"],
            "swarm_raise" if event.get("is_refused").is_none() => {
                let (tokens, usd) = self.budget;
                let to = &event["to"];
                self.budget = (to["tokens"].as_u64().or(tokens), to["usd"].as_f64().or(usd));
                (self.run.token_budget, self.run.money_budget) = self.budget;
                return;
            }
            _ => return,
        };
        if left.is_object() {
            self.budget = (left["tokens_total"].as_u64(), left["money_total"].as_f64());
            (self.run.token_budget, self.run.money_budget) = self.budget;
        }
    }
    /// A model that the person added since the run started has a price of its own.
    fn read_price(&mut self, event: &Value) {
        let is_taken = event["event"] == "swarm_addition" && event.get("is_refused").is_none();
        if is_taken && let Some(added) = Addition::in_event(event) {
            self.prices = self.prices.with(&added);
        }
    }
    fn engine(&mut self, event: &Value, at_ms: i64) {
        self.read_budget(event);
        self.read_price(event);
        let path = strings(&event["workflow_path"]);
        match string(event, "event").as_str() {
            "started" | "child_started" => {
                if event["event"] == "child_started"
                    && !self.children.iter().any(|c| c.workflow_path == path)
                {
                    self.children.push(ChildNode {
                        workflow_path: path.clone(),
                        name: string(&event["meta"], "name"),
                    });
                }
                if let Some(phases) = event["meta"]["phases"].as_array() {
                    for phase in phases {
                        self.phase(&path, &string(phase, "title"));
                    }
                }
            }
            "phase" => {
                self.phase(&path, &string(event, "title"));
            }
            "work_join" => {
                self.run.work_join = serde_json::from_value(event["step"].clone()).ok();
            }
            "swarm_checking" => {
                let check = serde_json::from_value(event.clone()).ok();
                self.run.work_join =
                    check.map(|check| crate::engine::WorkJoin::of_swarm(check, at_ms));
            }
            ends if crate::engine::WorkJoin::ends_with(ends) => {
                self.run.work_join = None;
                if ends == "swarm_landed" && event.get("check").is_some() {
                    self.run.checked_at_ms = Some(at_ms);
                }
            }
            "log" => {
                self.run.logs.push_back(string(event, "message"));
                while self.run.logs.len() > 50 {
                    self.run.logs.pop_front();
                }
            }
            "agent_refused" => {
                self.run.refused += 1;
                self.run.budget_reason = Some(string(event, "reason"));
                self.run.logs.push_back(format!(
                    "agent {} refused: {}",
                    string(event, "label"),
                    string(event, "reason")
                ));
                while self.run.logs.len() > 50 {
                    self.run.logs.pop_front();
                }
            }
            "agent_started" => {
                let call = &event["request"]["call_id"];
                let id = format!(
                    "{}#{}",
                    string(call, "digest"),
                    call["occurrence"].as_u64().unwrap_or(0)
                );
                self.not_started.remove(&id);
                if let Ok(turn) = serde_json::from_value::<Box<crate::swarm::SwarmTurn>>(
                    event["request"]["swarm"].clone(),
                ) {
                    if let Some(i) = self.calls.get(&id) {
                        self.agents[*i].swarm = Some(turn.clone());
                    }
                    self.swarm_turns.insert(id.clone(), turn);
                }
                if let Some(i) = self.calls.get(&id) {
                    let a = &mut self.agents[*i];
                    // The engine follows it again after a resume, so it had not ended, unless
                    // its turn is known to be over.
                    if a.ended && a.last_outcome.is_none() {
                        a.ended = false;
                        a.finished_at_ms = None;
                        a.derive();
                    }
                }
                if let Some(start) = self.starts.get_mut(&id) {
                    start.at_ms = at_ms;
                } else {
                    let start = Start {
                        order: self.next_order,
                        at_ms,
                        first_at_ms: at_ms,
                    };
                    self.starts.insert(id, start);
                    self.next_order += 1;
                }
            }
            "agent_finished" => {
                let id = format!(
                    "{}#{}",
                    string(&event["call_id"], "digest"),
                    event["call_id"]["occurrence"].as_u64().unwrap_or(0)
                );
                let reason = || string(&event["outcome"], "reason");
                match event["outcome"]["kind"].as_str() {
                    Some("not_started") => {
                        self.not_started.insert(id.clone(), reason());
                    }
                    Some("stopped") => self.run.budget_reason = Some(reason()),
                    _ => {}
                }
                if let Some(i) = self.calls.get(&id) {
                    let a = &mut self.agents[*i];
                    a.unpaid = event["end"]["unpaid"] == true;
                    if matches!(
                        event["outcome"]["kind"].as_str(),
                        Some("aborted" | "abandoned")
                    ) && a.last_outcome.is_none()
                    {
                        a.ended = true;
                        a.finished_at_ms = Some(at_ms);
                        a.derive();
                    }
                }
            }
            _ => {}
        }
    }
    pub fn recount(&mut self) {
        self.run.counts = Counts::default();
        self.run.tokens = 0;
        self.run.cache_read = 0;
        self.run.cache_unknown_turns = 0;
        self.run.tokens_unknown = false;
        self.run.unpriced = 0;
        self.run.budget_stopped = 0;
        let mut money = 0.0;
        for a in &mut self.agents {
            a.derive();
            self.run.counts.add(a.state);
            if a.last_outcome.as_deref() == Some("stopped") {
                self.run.budget_stopped += 1;
            }
            // Settled plus live usage, as each agent row shows it.
            self.run.tokens = self.run.tokens.saturating_add(a.tokens);
            self.run.cache_read = self.run.cache_read.saturating_add(a.cache_read);
            self.run.cache_unknown_turns = self
                .run
                .cache_unknown_turns
                .saturating_add(a.cache_unknown_turns);
            self.run.tokens_unknown |= a.tokens_unknown;
            if let Some(n) = a.money {
                money += n;
            } else {
                self.run.unpriced += 1;
            }
        }
        self.run.money = (self.run.unpriced < self.agents.len()).then_some(money);
        for phase in &mut self.phases {
            phase.agents.sort_by_key(|key| {
                self.indices
                    .get(key)
                    .map(|i| self.agents[*i].order)
                    .unwrap_or(u64::MAX)
            });
            phase.counts = Counts::default();
            for key in &phase.agents {
                if let Some(i) = self.indices.get(key) {
                    phase.counts.add(self.agents[*i].state);
                }
            }
        }
    }
}

/// Describe a stopped turn using its journaled reply when available.
pub fn guardrail_halt(meta: &Value, final_text: Option<&str>) -> Option<String> {
    (meta["turn_exit_reason"].as_str() == Some("guardrail_halt")).then(|| {
        let detail = final_text.map(str::trim).filter(|text| !text.is_empty());
        let summary = if detail.is_some_and(|text| {
            text.contains("web_search") && text.contains("without making progress")
        }) {
            "Search stopped making progress"
        } else {
            "Worker stopped making progress"
        };
        detail.map_or_else(
            || summary.to_owned(),
            |text| format!("{summary}: {}", text.chars().take(400).collect::<String>()),
        )
    })
}
pub(crate) fn hold_generation(a: &mut AgentNode, generation: Option<i64>) {
    if let Some(g) = generation {
        a.execution_generation = Some(a.execution_generation.map_or(g, |old| old.max(g)));
    }
}
fn string(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().into()
}
fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|v| {
            v.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}
fn settled_money(v: &Value) -> Option<f64> {
    let c = &v["session_cost"];
    if !matches!(
        c["cost_status"].as_str(),
        Some("actual" | "estimated" | "included")
    ) {
        return None;
    }
    c["estimated_cost_usd"]
        .as_f64()
        .filter(|n| n.is_finite() && *n >= 0.0)
}
