//! Deterministic view state. Clocks, file observations and call results are inputs.
use super::{
    AgentState, ControlId, ControlOutcome, ControlRequest, PendingControls, RunProgress, RunState,
    hold_generation,
    note_field::TypeKey,
    swarm_view::{self, SwarmKey, SwarmView, Tab},
};
use crate::{journal::RecordLine, tokens::Reading};
use hermes_contract::events::Notification;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use talaria_core::subagents::{Clock, SubagentEvent};

pub struct SchedulerWait {
    pub key: String,
    pub reason: WaitView,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaitView {
    GlobalCap,
    ProviderCap,
    ProviderLimited { until: Option<String> },
    ModelLimited { until: Option<String> },
    ProviderPaused { until: Option<String> },
}
pub enum SchedulerWaitEvent {
    Queued(SchedulerWait),
    Admitted { key: String },
    Released { key: String },
    Skipped { key: String },
}
#[derive(Clone, Debug, PartialEq)]
pub struct SchedulerSnapshot {
    pub spend_tokens: u64,
    pub spend_money: Option<f64>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Working,
    NeedsYou,
    Failed,
}
impl Filter {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Working => "working",
            Self::NeedsYou => "needs you",
            Self::Failed => "failed",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NodeKey {
    Run,
    Child(Vec<String>),
    Phase { path: Vec<String>, title: String },
    Agent(String),
    Subagent { key: String, id: String },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisibleNode {
    pub key: NodeKey,
    pub depth: u16,
}
fn first_child<'a>(rows: &'a [VisibleNode], selection: &NodeKey) -> Option<&'a VisibleNode> {
    let index = rows.iter().position(|row| &row.key == selection)?;
    rows.get(index + 1)
        .filter(|next| next.depth > rows[index].depth)
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgressKey {
    Up,
    Down,
    Left,
    Right,
    SelectNode(NodeKey),
    NextAttention,
    Details,
    ViewResult,
    ViewReport(String),
    ScrollEvidence(usize),
    EvidencePageUp,
    EvidencePageDown,
    EvidenceHome,
    EvidenceEnd,
    ScrollDetails(usize),
    OpenAgent,
    Steer,
    StopAgent,
    RestartAgent,
    PauseRun,
    StopRun,
    CycleFilter,
    CloseView,
    Enter,
    Char(char),
    Backspace,
    Confirm,
    Swarm(SwarmKey),
    /// Write a note to the swarm.
    Note,
    /// Open the field for new limits.
    Raise,
    /// Open the field for another step of the selected piece.
    Step,
    /// Open the field for one more model of a role.
    Model,
    /// A key in the field of the note.
    Type(TypeKey),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GatewayAction {
    Steer,
    Interrupt,
    Cancel,
    SubSteer,
    SubInterrupt,
    Restart,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatewayFailure {
    pub reason: String,
    pub stale_generation: bool,
    pub disconnected: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingStage {
    Ready,
    /// Writing the note that tells the runner the view is about to stop the agent; the stop
    /// is sent once the note is written.
    Noting,
    Refreshing,
    Calling,
    Settling,
}
#[derive(Clone, Debug)]
struct PendingAgent {
    action: GatewayAction,
    text: Option<String>,
    subagent: Option<String>,
    at_ms: i64,
    refreshed: bool,
    stage: PendingStage,
    attempt: u32,
    receipt_at_ms: i64,
    receipt_in_flight: bool,
}
/// What the view says once an agent it stopped has ended its turn: the runner parks the call
/// until someone answers it.
pub const STOPPED_PARKED: &str = "stopped — the run waits for an answer: fail, rerun, abort or use-reply (talaria workflow resolve)";
#[derive(Clone, Debug, PartialEq, Eq)]
enum Confirmation {
    Restart(String),
    StopRun,
    /// Stop the agent with this key; the prompt names it.
    StopAgent {
        key: String,
        prompt: String,
    },
    /// Stop this piece of the swarm.
    StopPiece {
        piece: String,
        prompt: String,
    },
}

pub struct ProgressState {
    pub progress: RunProgress,
    pub selection: NodeKey,
    pub collapsed: HashSet<NodeKey>,
    pub filter: Filter,
    pub connected: bool,
    pub detail_offset: Option<usize>,
    pub evidence: Option<EvidenceView>,
    pub swarm: SwarmView,
    next_evidence: u64,
    pub now_ms: i64,
    pub opened_at_ms: i64,
    pub last_journal_seen_ms: i64,
    pub footer: Option<String>,
    footer_at_ms: i64,
    pub error: Option<String>,
    pub steer_input: Option<String>,
    pub(super) notes: super::note_field::Notes,
    pub(super) raises: super::raise_field::Raises,
    pub(super) shifts: super::step_field::Shifts,
    pub(super) additions: super::model_field::Additions,
    pub closed: bool,
    pub revision: u64,
    pub pending_controls: PendingControls,
    pub run_suffix: Option<String>,
    pub no_live_runner: bool,
    /// ` --runs-dir <path>` for a command, when the run is not in the usual folder.
    pub runs_flag: String,
    runner_alive: Option<bool>,
    pub scheduler: Option<SchedulerSnapshot>,
    pub waits: HashMap<String, WaitView>,
    pub opened_session: Option<String>,
    pub prompt_first_line: Option<String>,
    pub prompt_identity: Option<(String, u32, u32)>,
    next_control: u64,
    pending_files: HashMap<ControlId, (ControlRequest, i64)>,
    pending_agents: HashMap<String, PendingAgent>,
    confirmation: Option<(Confirmation, i64)>,
    unknown_events: HashSet<String>,
    diagnostics: Vec<String>,
    requested_attaches: HashSet<String>,
    attaching: HashSet<String>,
    warned_controls: HashSet<String>,
}
pub struct EvidenceView {
    pub id: u64,
    pub title: String,
    pub lines: Option<Vec<String>>,
    pub offset: usize,
    layout: std::sync::Mutex<Option<EvidenceLayout>>,
}
struct EvidenceLayout {
    width: u16,
    rows: std::sync::Arc<[String]>,
}
impl EvidenceView {
    /// Reuse the same wrapped document for painting and scrolling until the viewport changes.
    pub fn rows(
        &self,
        width: u16,
        wrap: impl FnOnce(&[String]) -> Vec<String>,
    ) -> std::sync::Arc<[String]> {
        let mut layout = self
            .layout
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(current) = layout.as_ref().filter(|cache| cache.width == width) {
            return current.rows.clone();
        }
        let rows = self
            .lines
            .as_ref()
            .map_or_else(|| vec!["Loading evidence…".into()], |lines| wrap(lines));
        let rows = std::sync::Arc::<[String]>::from(rows);
        *layout = Some(EvidenceLayout {
            width,
            rows: rows.clone(),
        });
        rows
    }
}
impl ProgressState {
    /// The command that lets the run go on.
    pub fn resume_command(&self) -> String {
        let id = &self.progress.run.run_id;
        format!("talaria workflow resume{} {id}", self.runs_flag)
    }
    /// The command that lets a swarm go on that asked the question `key`.
    pub fn resolve_command(&self, key: &str, episode: u32) -> String {
        let id = &self.progress.run.run_id;
        format!(
            "talaria workflow resolve{} {id} --key {key} --attempt 0 --episode {episode} --resolution rerun",
            self.runs_flag
        )
    }
    pub fn blank(manifest: &crate::journal::Manifest) -> Self {
        Self::new(RunProgress::from_records(manifest, &[]))
    }
    pub fn progress(&self) -> &RunProgress {
        &self.progress
    }
    pub fn progress_mut(&mut self) -> &mut RunProgress {
        &mut self.progress
    }
    pub fn subagent_stopping(&self, key: &str, id: &str) -> bool {
        self.pending_agents.get(key).is_some_and(|p| {
            p.action == GatewayAction::SubInterrupt && p.subagent.as_deref() == Some(id)
        })
    }
    pub fn new(progress: RunProgress) -> Self {
        Self {
            progress,
            selection: NodeKey::Run,
            collapsed: HashSet::new(),
            filter: Filter::All,
            connected: false,
            detail_offset: None,
            evidence: None,
            swarm: SwarmView::default(),
            next_evidence: 0,
            now_ms: 0,
            opened_at_ms: 0,
            last_journal_seen_ms: 0,
            footer: None,
            footer_at_ms: 0,
            error: None,
            steer_input: None,
            notes: super::note_field::Notes::default(),
            raises: super::raise_field::Raises::default(),
            shifts: super::step_field::Shifts::default(),
            additions: super::model_field::Additions::default(),
            closed: false,
            revision: 0,
            pending_controls: PendingControls::default(),
            run_suffix: None,
            no_live_runner: false,
            runs_flag: String::new(),
            runner_alive: None,
            scheduler: None,
            waits: HashMap::new(),
            opened_session: None,
            prompt_first_line: None,
            prompt_identity: None,
            next_control: 0,
            pending_files: HashMap::new(),
            pending_agents: HashMap::new(),
            confirmation: None,
            unknown_events: HashSet::new(),
            diagnostics: Vec::new(),
            requested_attaches: HashSet::new(),
            attaching: HashSet::new(),
            warned_controls: HashSet::new(),
        }
    }
    /// Lines for the client log, never the view: gateway event types this build cannot read.
    pub fn take_diagnostics(&mut self) -> Vec<String> {
        std::mem::take(&mut self.diagnostics)
    }
    pub fn select_agent(&mut self, key: &str) {
        self.selection = NodeKey::Agent(key.into());
    }
    pub fn selected_agent_key(&self) -> Option<&str> {
        match &self.selection {
            NodeKey::Agent(k) | NodeKey::Subagent { key: k, .. } => Some(k),
            _ => None,
        }
    }
    /// The assignment that is selected and has not started, and what it depends on.
    pub fn selected_assignment(&self) -> Option<(&crate::hivecode_plan::PlanNode, &str)> {
        let NodeKey::Phase { path, title } = &self.selection else {
            return None;
        };
        let mut phases = self.progress.phases.iter();
        let phase = phases.find(|p| &p.title == title && &p.workflow_path == path)?;
        Some((phase.assignment.as_ref()?, &phase.dependencies))
    }
    /// Agents that need an answer or ended with work that may require intervention.
    pub fn agent_needs_attention(agent: &super::AgentNode) -> bool {
        agent.state.needs_you()
            || agent.guardrail_halt.is_some()
            || matches!(agent.state, AgentState::Failed | AgentState::Ended)
    }
    /// The question is whether to stop the run.
    pub fn asks_to_stop_run(&self) -> bool {
        let question = self.confirmation.as_ref();
        question.is_some_and(|(question, _)| matches!(question, Confirmation::StopRun))
    }
    /// The piece that the person is asked about, if that is what is asked.
    pub fn asks_to_stop_piece(&self) -> Option<&str> {
        match self.confirmation.as_ref()? {
            (Confirmation::StopPiece { piece, .. }, _) => Some(piece),
            _ => None,
        }
    }
    pub fn confirmation_text(&self) -> Option<&str> {
        self.confirmation.as_ref().map(|(c, _)| match c {
            Confirmation::Restart(_) => "restart? r or y confirms · esc cancels",
            Confirmation::StopRun => "stop run? shift+x or y confirms · esc cancels",
            Confirmation::StopAgent { prompt, .. } | Confirmation::StopPiece { prompt, .. } => {
                prompt.as_str()
            }
        })
    }
    fn matches(&self, a: &super::AgentNode) -> bool {
        match self.filter {
            Filter::All => true,
            Filter::Working => matches!(
                a.state,
                AgentState::Queued
                    | AgentState::Running
                    | AgentState::Stopping
                    | AgentState::Waiting
            ),
            Filter::NeedsYou => a.state.needs_you(),
            Filter::Failed => matches!(
                a.state,
                AgentState::Failed | AgentState::Unknown | AgentState::Ended
            ),
        }
    }
    pub fn visible_nodes(&self) -> Vec<VisibleNode> {
        let mut out = vec![VisibleNode {
            key: NodeKey::Run,
            depth: 0,
        }];
        if self.collapsed.contains(&NodeKey::Run) {
            return out;
        }
        self.walk_path(&[], 0, &mut out);
        out
    }
    fn walk_path(&self, path: &[String], depth: u16, out: &mut Vec<VisibleNode>) {
        for p in self
            .progress
            .phases
            .iter()
            .filter(|p| p.workflow_path == path)
        {
            if self.filter != Filter::All
                && !p
                    .agents
                    .iter()
                    .filter_map(|k| self.progress.agent(k))
                    .any(|a| self.matches(a) || a.state.needs_you())
            {
                continue;
            }
            let pk = NodeKey::Phase {
                path: path.to_vec(),
                title: p.title.clone(),
            };
            out.push(VisibleNode {
                key: pk.clone(),
                depth: depth + 1,
            });
            if self.collapsed.contains(&pk) {
                continue;
            }
            for a in p
                .agents
                .iter()
                .filter_map(|k| self.progress.agent(k))
                .filter(|a| self.matches(a))
            {
                let ak = NodeKey::Agent(a.key.clone());
                out.push(VisibleNode {
                    key: ak.clone(),
                    depth: depth + 2,
                });
                if self.collapsed.contains(&ak) {
                    continue;
                }
                for row in a.subagents.rows_in_order() {
                    let sub = a.subagents.row(row.index);
                    let sk = NodeKey::Subagent {
                        key: a.key.clone(),
                        id: sub.id.clone(),
                    };
                    // A collapsed subagent hides its descendants using the existing parent ids.
                    let mut parent = sub.parent_id.as_deref();
                    let mut hidden = false;
                    let mut seen = HashSet::new();
                    while let Some(id) = parent {
                        if !seen.insert(id) {
                            break;
                        }
                        if self.collapsed.contains(&NodeKey::Subagent {
                            key: a.key.clone(),
                            id: id.into(),
                        }) {
                            hidden = true;
                            break;
                        }
                        parent = a.subagents.get(id).and_then(|p| p.parent_id.as_deref());
                    }
                    if !hidden {
                        out.push(VisibleNode {
                            key: sk,
                            depth: depth + 3 + u16::from(row.depth),
                        });
                    }
                }
            }
        }
        for c in self.progress.children.iter().filter(|c| {
            c.workflow_path.len() == path.len() + 1 && c.workflow_path.starts_with(path)
        }) {
            let ck = NodeKey::Child(c.workflow_path.clone());
            out.push(VisibleNode {
                key: ck.clone(),
                depth: depth + 1,
            });
            if !self.collapsed.contains(&ck) {
                self.walk_path(&c.workflow_path, depth + 1, out);
            }
        }
    }
    fn repair_selection(&mut self) {
        let visible = self.visible_nodes();
        let keys: HashSet<_> = visible.iter().map(|n| n.key.clone()).collect();
        let mut seen = HashSet::new();
        while !keys.contains(&self.selection) {
            self.selection = match &self.selection {
                // Subagents that name each other as parents never lead to their agent.
                NodeKey::Subagent { key, id } if !seen.insert(id.clone()) => {
                    NodeKey::Agent(key.clone())
                }
                selection => self.parent(selection),
            };
        }
        // The run row is drawn as the header, so it is never left selected while rows exist.
        if self.selection == NodeKey::Run
            && let Some(first) = visible
                .iter()
                .find(|n| matches!(n.key, NodeKey::Agent(_)))
                .or_else(|| visible.get(1))
        {
            self.selection = first.key.clone();
        }
    }
    fn parent(&self, key: &NodeKey) -> NodeKey {
        match key {
            NodeKey::Run => NodeKey::Run,
            NodeKey::Agent(k) => self
                .progress
                .agent(k)
                .map(|a| NodeKey::Phase {
                    path: a.workflow_path.clone(),
                    title: a.phase.clone().unwrap_or_else(|| "Agents".into()),
                })
                .unwrap_or(NodeKey::Run),
            NodeKey::Subagent { key, id } => self
                .progress
                .agent(key)
                .and_then(|a| a.subagents.get(id))
                .and_then(|a| a.parent_id.clone())
                .map_or_else(
                    || NodeKey::Agent(key.clone()),
                    |id| NodeKey::Subagent {
                        key: key.clone(),
                        id,
                    },
                ),
            NodeKey::Phase { path, .. } => {
                if path.is_empty() {
                    NodeKey::Run
                } else {
                    NodeKey::Child(path.clone())
                }
            }
            NodeKey::Child(path) => {
                if path.len() < 2 {
                    NodeKey::Run
                } else {
                    NodeKey::Child(path[..path.len() - 1].to_vec())
                }
            }
        }
    }
    /// Come back to `node` from the session it opened.
    pub fn restore_selection(&mut self, node: NodeKey) {
        self.selection = node;
        swarm_view::follow_selection(self);
    }
    pub(super) fn select_node(&mut self, node: NodeKey) {
        if self.selection != node {
            let previous = std::mem::replace(&mut self.selection, node);
            let previous_agent = match &previous {
                NodeKey::Agent(key) | NodeKey::Subagent { key, .. } => Some(key.as_str()),
                _ => None,
            };
            if self.selected_agent_key() != previous_agent {
                self.prompt_first_line = None;
            }
            self.revision += 1;
        }
    }

    /// Open the session of the selected agent.
    pub(super) fn open_selected(&mut self) -> Vec<ProgressEffect> {
        if !self.connected {
            self.refuse("gateway disconnected — showing the journal");
            return vec![];
        }
        if let Some(key) = self.selected_agent_key() {
            if let Some(a) = self.progress.agent(key) {
                let session = match &self.selection {
                    NodeKey::Subagent { id, .. } => {
                        a.subagents.get(id).and_then(|r| r.child_session_id.clone())
                    }
                    _ => a.stored_session_id.clone().or_else(|| a.session_id.clone()),
                };
                if let Some(session_id) = session {
                    return vec![ProgressEffect::OpenSession { session_id }];
                }
                if matches!(self.selection, NodeKey::Subagent { .. }) {
                    self.refuse("child session unavailable — showing its tail on the parent");
                } else {
                    self.refuse("no session bound yet");
                }
            }
        } else {
            self.refuse("select an agent first");
        }
        vec![]
    }

    fn next_attention(&mut self) {
        // Search the full structure in display order. A folded branch or active filter must
        // never keep an operator from reaching an agent that needs them.
        let collapsed = std::mem::take(&mut self.collapsed);
        let filter = std::mem::take(&mut self.filter);
        let rows = self.visible_nodes();
        self.collapsed = collapsed;
        self.filter = filter;
        let start = rows
            .iter()
            .position(|row| row.key == self.selection)
            .unwrap_or(0)
            + 1;
        let next = rows[start..].iter().chain(&rows[..start]).find_map(|row| {
            if let NodeKey::Agent(key) = &row.key
                && let Some(agent) = self
                    .progress
                    .agent(key)
                    .filter(|a| Self::agent_needs_attention(a))
            {
                Some((row.key.clone(), self.matches(agent)))
            } else {
                None
            }
        });
        let Some((node, matches_filter)) = next else {
            self.refuse("no agents need attention");
            return;
        };
        if !matches_filter {
            self.filter = Filter::All;
            self.revision += 1;
        }
        self.reveal(node);
    }

    /// Select `node`, with every branch open that it is in.
    fn reveal(&mut self, node: NodeKey) {
        let mut parent = self.parent(&node);
        loop {
            if self.collapsed.remove(&parent) {
                self.revision += 1;
            }
            if parent == NodeKey::Run {
                break;
            }
            parent = self.parent(&parent);
        }
        self.select_node(node);
    }

    /// Select an agent in the list, whatever is folded or filtered away there.
    pub(super) fn show_agent(&mut self, key: String) {
        let agent = self.progress.agent(&key);
        if !agent.is_some_and(|agent| self.matches(agent)) {
            self.filter = Filter::All;
        }
        self.reveal(NodeKey::Agent(key));
        self.revision += 1;
    }
    pub(super) fn write(&mut self, request: ControlRequest) -> ProgressEffect {
        self.next_control += 1;
        let id = ControlId(self.next_control);
        self.pending_files
            .insert(id, (request.clone(), self.now_ms));
        ProgressEffect::WriteControl(id, request)
    }
    pub(super) fn confirm_stop(&mut self, piece: String, prompt: String) {
        self.confirmation = Some((Confirmation::StopPiece { piece, prompt }, self.now_ms));
        self.revision += 1;
    }
    pub(super) fn refuse(&mut self, text: impl Into<String>) {
        self.footer = Some(text.into());
        self.footer_at_ms = self.now_ms;
        self.revision += 1;
    }
}
#[allow(clippy::large_enum_variant)]
pub enum ProgressInput {
    Verdict(crate::runner::evidence::Verdict),
    EvidenceLoaded {
        id: u64,
        result: Result<Vec<String>, String>,
    },
    Journal(Vec<RecordLine>),
    /// The board's next lines and where the ones after them begin, or why it cannot be read.
    Board(Result<(Vec<crate::swarm::board::Line>, u64), String>),
    Gateway {
        session_id: String,
        event: Notification,
    },
    Subagent {
        session_id: String,
        event: SubagentEvent,
    },
    ReplayGap {
        session_id: String,
    },
    SchedulerEvent(SchedulerWaitEvent),
    SchedulerStatus(Option<SchedulerSnapshot>),
    ControlDone(ControlId, ControlOutcome),
    Key(ProgressKey),
    Tick,
    Clock {
        now_ms: i64,
    },
    Connected(bool),
    Runner {
        alive: bool,
    },
    Reopen {
        connected: bool,
    },
    Generation {
        session_id: String,
        generation: i64,
    },
    Controls(PendingControls),
    Attached {
        session_id: String,
        runtime_id: String,
        generation: Option<i64>,
    },
    GatewayDone {
        key: String,
        result: Result<Value, GatewayFailure>,
    },
    GatewayResponse {
        key: String,
        session_id: String,
        result: Result<Value, GatewayFailure>,
    },
    StopReceipt {
        session_id: String,
        admission_id: String,
        attempt: u32,
        outcome: Option<String>,
    },
    Reconciled {
        session_id: String,
        list: hermes_contract::schemas::SubagentListResult,
    },
    Hydrated {
        session_id: String,
        snapshot: hermes_contract::schemas::CanonicalSnapshot,
    },
    Opened(String),
    Error(String),
    PromptLoaded(String),
    PromptLoadedFor {
        key: String,
        attempt: u32,
        turn: u32,
        text: String,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub enum ProgressEffect {
    LoadEvidence {
        id: u64,
        agent: Option<String>,
    },
    Attach {
        session_id: String,
    },
    AttachAndReconcile {
        session_id: String,
    },
    Steer {
        session_id: String,
        generation: i64,
        text: String,
    },
    Interrupt {
        session_id: String,
        generation: i64,
    },
    CancelQueued {
        session_id: String,
        admission_id: String,
    },
    CheckStopped {
        session_id: String,
        admission_id: String,
        attempt: u32,
    },
    SubSteer {
        session_id: String,
        subagent_id: String,
        text: String,
    },
    SubInterrupt {
        session_id: String,
        subagent_id: String,
    },
    OpenSession {
        session_id: String,
    },
    WriteControl(ControlId, ControlRequest),
}
pub fn update(state: &mut ProgressState, input: ProgressInput) -> Vec<ProgressEffect> {
    let mut effects = vec![];
    match input {
        ProgressInput::Verdict(verdict) => {
            if state.progress.run.state != RunState::Running {
                verdict.apply(&mut state.progress);
                state.revision += 1;
            }
        }
        ProgressInput::EvidenceLoaded { id, result } => {
            if let Some(view) = state.evidence.as_mut().filter(|view| view.id == id) {
                *view
                    .layout
                    .get_mut()
                    .unwrap_or_else(|error| error.into_inner()) = None;
                view.lines = Some(
                    result.unwrap_or_else(|error| vec![format!("Evidence unavailable: {error}")]),
                );
                state.revision += 1;
            }
        }
        ProgressInput::Journal(lines) => {
            if !lines.is_empty() {
                let before = state.progress.last_seq;
                let was_terminal = state.progress.run.state != RunState::Running;
                state.progress.apply_all(&lines);
                if state.progress.last_seq > before {
                    state.last_journal_seen_ms = state.now_ms;
                    state.no_live_runner = false;
                    for a in &mut state.progress.agents {
                        a.controls_disabled = false;
                        a.timeout_seq = None;
                    }
                    state.revision += 1;
                    if state.run_suffix.as_deref() == Some("resuming")
                        && lines.iter().any(|l| {
                            l.seq > before
                                && matches!(
                                    &l.record,
                                    crate::journal::Record::CallIntent { .. }
                                        | crate::journal::Record::TurnAdmitted {
                                            status: crate::journal::AdmissionState::Started,
                                            ..
                                        }
                                )
                        })
                    {
                        state.run_suffix = None;
                    }
                }
                // An execution boundary clears the old display even when it resumed a failed run.
                let boundary = state.progress.last_seq > before
                    && lines.iter().any(|l| {
                        serde_json::to_value(&l.record)
                            .ok()
                            .and_then(|v| {
                                v["t"]
                                    .as_str()
                                    .map(|s| s == "run_resumed" || s == "run_started")
                            })
                            .unwrap_or(false)
                    });
                if boundary || (was_terminal && state.progress.run.state == RunState::Running) {
                    state.run_suffix = None;
                    state.pending_files.clear();
                    state.pending_agents.clear();
                    state.warned_controls.clear();
                    state.requested_attaches.clear();
                    state.attaching.clear();
                }
                state.pending_agents.retain(|key, p| {
                    state
                        .progress
                        .agent(key)
                        .is_some_and(|a| a.attempt == p.attempt)
                });
                let settled: Vec<_> = state
                    .pending_agents
                    .keys()
                    .filter(|key| {
                        // A stopped agent's call parks for the operator: that settles a stop.
                        state
                            .progress
                            .agent(key)
                            .is_some_and(|a| a.state.terminal() || a.attention.is_some())
                    })
                    .cloned()
                    .collect();
                for key in settled {
                    if let Some(p) = state.pending_agents.remove(&key) {
                        if p.action == GatewayAction::Restart && p.stage != PendingStage::Settling {
                            effects.push(state.write(ControlRequest::Restart { key: key.clone() }));
                        } else if matches!(
                            p.action,
                            GatewayAction::Interrupt | GatewayAction::Cancel
                        ) {
                            let completed = state.progress.agent(&key).is_some_and(|a| {
                                a.state == AgentState::Done
                                    || a.last_outcome.as_deref() == Some("completed")
                            });
                            let parked = state
                                .progress
                                .agent(&key)
                                .is_some_and(|a| a.attention.is_some());
                            state.refuse(if completed {
                                "finished before stop"
                            } else if parked {
                                STOPPED_PARKED
                            } else {
                                "stopped — restart (r) runs it again"
                            });
                        }
                    }
                }
                if state.connected {
                    effects.extend(attach_new_sessions(state));
                }
            }
        }
        ProgressInput::Gateway { session_id, event } => {
            effects.extend(gateway(state, &session_id, event))
        }
        ProgressInput::Subagent { session_id, event } => {
            let now = clock(state);
            if let Some(a) = state.progress.for_session_mut(&session_id) {
                if !a.state.terminal() {
                    a.live_active = true;
                    if a.timeout_seq.is_none() {
                        a.controls_disabled = false;
                    }
                }
                let applied = a.subagents.apply(&event, now);
                if applied.changed {
                    state.revision += 1;
                }
                a.derive();
            }
        }
        ProgressInput::ReplayGap { session_id } => {
            if state.progress.for_session_mut(&session_id).is_some() && state.connected {
                effects.push(ProgressEffect::AttachAndReconcile { session_id });
            }
        }
        ProgressInput::SchedulerEvent(event) => {
            match event {
                SchedulerWaitEvent::Queued(wait) => {
                    state.waits.insert(wait.key, wait.reason);
                }
                SchedulerWaitEvent::Admitted { key }
                | SchedulerWaitEvent::Released { key }
                | SchedulerWaitEvent::Skipped { key } => {
                    state.waits.remove(&key);
                }
            }
            state.revision += 1;
        }
        ProgressInput::SchedulerStatus(status) => {
            if state.scheduler != status {
                state.scheduler = status;
                state.revision += 1;
            }
        }
        ProgressInput::Generation {
            session_id,
            generation,
        } => {
            if let Some(a) = state.progress.for_session_mut(&session_id) {
                hold_generation(a, Some(generation));
                if a.timeout_seq.is_none() {
                    a.controls_disabled = false;
                }
            }
        }
        ProgressInput::Attached {
            session_id,
            runtime_id,
            generation,
        } => {
            state.progress.bind_runtime(&session_id, &runtime_id);
            let key = state.progress.for_session_mut(&runtime_id).map(|a| {
                hold_generation(a, generation);
                a.key.clone()
            });
            if let Some(key) = key
                && state
                    .pending_agents
                    .get(&key)
                    .is_some_and(|p| p.stage == PendingStage::Refreshing)
            {
                effects.extend(send_pending(state, &key));
            }
        }
        ProgressInput::GatewayDone { key, result } => {
            effects.extend(gateway_done(state, &key, result))
        }
        ProgressInput::GatewayResponse {
            key,
            session_id,
            result,
        } => {
            if result.is_err() {
                state.attaching.remove(&session_id);
            }
            if state.progress.agent(&key).is_some_and(|a| {
                a.session_id.as_deref() == Some(&session_id)
                    || a.stored_session_id.as_deref() == Some(&session_id)
            }) {
                effects.extend(gateway_done(state, &key, result));
            }
        }
        ProgressInput::StopReceipt {
            session_id,
            admission_id,
            attempt,
            outcome,
        } => {
            let key = state
                .progress
                .for_session_mut(&session_id)
                .filter(|a| {
                    a.attempt == attempt && a.admission_id.as_deref() == Some(&admission_id)
                })
                .map(|a| a.key.clone());
            if let Some(key) = key
                && let Some(pending) = state.pending_agents.get_mut(&key)
                && pending.attempt == attempt
                && matches!(
                    pending.action,
                    GatewayAction::Interrupt | GatewayAction::Cancel
                )
            {
                pending.receipt_in_flight = false;
                if let Some(outcome) = outcome.filter(|o| {
                    matches!(
                        o.as_str(),
                        "interrupted" | "failed" | "cancelled" | "completed"
                    )
                }) {
                    state.pending_agents.remove(&key);
                    if let Some(a) = state.progress.agent_mut(&key)
                        && a.attention.is_none()
                    {
                        // Until the journal says more, the stopped turn shows as ended here;
                        // the runner parks the call and the journal then shows it as waiting.
                        a.stopped = outcome != "completed";
                        a.last_outcome =
                            Some(if a.stopped { "failed" } else { "completed" }.into());
                        a.finished_at_ms = Some(state.now_ms);
                        a.stopping = false;
                        a.live_active = false;
                        a.prompts.clear();
                        a.derive();
                    }
                    state.refuse(if outcome == "completed" {
                        "finished before stop"
                    } else {
                        STOPPED_PARKED
                    });
                }
            }
        }
        ProgressInput::Reconciled { session_id, list } => {
            let now = clock(state);
            if let Some(a) = state.progress.for_session_mut(&session_id)
                && a.subagents.reconcile(&list, now).changed
            {
                state.revision += 1;
            }
        }
        ProgressInput::Hydrated {
            session_id,
            snapshot,
        } => {
            state.attaching.remove(&session_id);
            if let Some(a) = state.progress.for_session_mut(&session_id)
                && !a.state.terminal()
            {
                if let Some(stored) = &a.stored_session_id {
                    state.attaching.remove(stored);
                }
                a.prompts.clear();
                for p in snapshot.prompts {
                    a.prompts
                        .insert((session_id.clone(), p.prompt_id, p.execution_generation));
                }
                a.live_active = snapshot.running;
                hold_generation(a, Some(snapshot.execution_generation));
                a.derive();
                state.revision += 1;
            }
        }
        ProgressInput::Board(Ok((lines, offset))) => {
            state.swarm.offset = offset;
            if !lines.is_empty() {
                let is_first = state.swarm.tab().is_none();
                state.swarm.add(lines, state.now_ms);
                // Someone who is typing or reading about an agent is not taken away from it.
                if is_first
                    && state.swarm.tab().is_some()
                    && (state.is_typing()
                        || state.confirmation.is_some()
                        || state.detail_offset.is_some())
                {
                    state.swarm.stay_with_the_agents();
                }
                state.look_for_note();
                state.look_for_raise();
                state.look_for_step();
                state.look_for_model();
                state.revision += 1;
            }
            if state.swarm.problem.take().is_some() {
                state.revision += 1;
            }
        }
        ProgressInput::Board(Err(problem)) => {
            if state.swarm.problem.as_ref() != Some(&problem) {
                state.swarm.problem = Some(problem);
                state.revision += 1;
            }
        }
        ProgressInput::Connected(connected) => {
            if state.connected != connected {
                state.connected = connected;
                state.unknown_events.clear();
                state.requested_attaches.clear();
                state.attaching.clear();
                state.revision += 1;
                if connected {
                    effects.extend(attach_new_sessions(state));
                }
            }
        }
        ProgressInput::Runner { alive } => {
            state.runner_alive = Some(alive);
            runner_check(state);
        }
        ProgressInput::Reopen { connected } => {
            if state.connected != connected {
                state.unknown_events.clear();
            }
            state.connected = connected;
            state.requested_attaches.clear();
            state.attaching.clear();
            state.closed = false;
            // A reopened view starts unfolded and quiet; only the selection is kept.
            state.collapsed.clear();
            state.swarm.reopen();
            state.detail_offset = None;
            state.footer = None;
            state.confirmation = None;
            state.revision += 1;
            if connected {
                effects.extend(attach_new_sessions(state));
            }
        }
        ProgressInput::Controls(controls) => {
            if state.pending_controls != controls {
                let removed = state
                    .pending_controls
                    .pause
                    .as_ref()
                    .filter(|_| controls.pause.is_none());
                let resumed_already = removed
                    .is_some_and(|p| state.progress.last_intent_ms.is_some_and(|at| at > p.at_ms));
                let removed = removed.is_some();
                state.pending_controls = controls;
                if removed {
                    state.run_suffix = if resumed_already {
                        None
                    } else {
                        Some("resuming".into())
                    };
                }
                for a in &mut state.progress.agents {
                    a.restart_requested |= state
                        .pending_controls
                        .restarts
                        .iter()
                        .any(|r| r.key.as_deref() == Some(&a.key));
                }
                state.revision += 1;
            }
        }
        ProgressInput::ControlDone(id, outcome) => {
            if let Some((request, at_ms)) = state.pending_files.remove(&id) {
                if let ControlRequest::StopPiece { piece } = &request {
                    state.refuse(match outcome {
                        ControlOutcome::Refused { reason } => reason,
                        _ if state.no_live_runner => format!(
                            "Nobody works on this run now. The piece {piece} is stopped when it goes on."
                        ),
                        _ => format!("The piece {piece} is being stopped. Its work is kept."),
                    });
                    return effects;
                }
                if let ControlRequest::OfferShift { .. } | ControlRequest::Shift { .. } = &request {
                    match outcome {
                        ControlOutcome::Offered(offer) => state.step_offered(*offer),
                        ControlOutcome::Left { id } => state.step_left(id),
                        ControlOutcome::Refused { reason } => state.step_refused(&reason),
                        _ => {}
                    }
                    return effects;
                }
                if let ControlRequest::ListModels
                | ControlRequest::OfferModel(_)
                | ControlRequest::AddModel { .. } = &request
                {
                    match outcome {
                        ControlOutcome::Models(known) => state.models_listed(known),
                        ControlOutcome::ModelOffered(offer) => state.model_offered(*offer),
                        ControlOutcome::Left { id } => state.model_left(id),
                        ControlOutcome::Refused { reason } => state.model_refused(&reason),
                        _ => {}
                    }
                    state.revision += 1;
                    return effects;
                }
                if let ControlRequest::Raise { .. } = &request {
                    match outcome {
                        ControlOutcome::Left { id } => state.raise_left(id),
                        ControlOutcome::Refused { reason } => state.raise_refused(&reason),
                        _ => {}
                    }
                    return effects;
                }
                if let ControlRequest::Note { .. } = &request {
                    match outcome {
                        ControlOutcome::Left { id } => state.note_left(id),
                        ControlOutcome::Refused { reason } => state.note_refused(&reason),
                        _ => {}
                    }
                    return effects;
                }
                match (&request, &outcome) {
                    // The agent would not run again, so its turn is not stopped for that.
                    (
                        ControlRequest::AgentStop { key, restart: true },
                        ControlOutcome::Kept { .. },
                    ) => {
                        state.pending_agents.remove(key);
                    }
                    // The note only names who stopped the agent: the stop goes out either way.
                    (ControlRequest::AgentStop { key, .. }, outcome)
                        if *outcome != ControlOutcome::Published =>
                    {
                        effects.extend(noted(state, key));
                    }
                    _ => {}
                }
                match outcome {
                    ControlOutcome::Published => {
                        state.refuse("requested");
                        match request {
                            ControlRequest::Pause => {
                                state.run_suffix = Some("pausing".into());
                                state.pending_controls.pause = Some(super::PendingRequest {
                                    v: 1,
                                    kind: "pause".into(),
                                    key: None,
                                    at_ms,
                                });
                            }
                            ControlRequest::Stop => {
                                state.run_suffix = Some("stopping".into());
                                state.pending_controls.stop = Some(super::PendingRequest {
                                    v: 1,
                                    kind: "stop".into(),
                                    key: None,
                                    at_ms,
                                });
                            }
                            ControlRequest::Restart { key } => {
                                if let Some(a) = state.progress.agent_mut(&key) {
                                    a.restart_requested = true;
                                    state.refuse("restart requested — runs again on resume");
                                }
                            }
                            ControlRequest::AgentStop { key, .. } => {
                                effects.extend(noted(state, &key));
                            }
                            ControlRequest::Resume
                            | ControlRequest::Note { .. }
                            | ControlRequest::Raise { .. }
                            | ControlRequest::OfferShift { .. }
                            | ControlRequest::Shift { .. }
                            | ControlRequest::ListModels
                            | ControlRequest::OfferModel(_)
                            | ControlRequest::AddModel { .. }
                            | ControlRequest::StopPiece { .. } => {}
                        }
                    }
                    ControlOutcome::AlreadyRequested => state.refuse("already requested"),
                    ControlOutcome::Left { .. }
                    | ControlOutcome::Offered(_)
                    | ControlOutcome::Models(_)
                    | ControlOutcome::ModelOffered(_) => {}
                    ControlOutcome::Removed => {
                        if let Some(pause) = state.pending_controls.pause.take() {
                            state.run_suffix = if state
                                .progress
                                .last_intent_ms
                                .is_some_and(|at| at > pause.at_ms)
                            {
                                None
                            } else {
                                Some("resuming".into())
                            };
                        }
                    }
                    ControlOutcome::Refused { reason } | ControlOutcome::Kept { reason } => {
                        state.refuse(reason);
                    }
                }
                state.revision += 1;
            }
        }
        ProgressInput::Key(key) => effects.extend(key_input(state, key)),
        ProgressInput::Clock { now_ms } => {
            // A check runs for minutes, often while no agent does.
            let run = &state.progress.run;
            let is_busy = run.counts.running > 0 || run.work_join.is_some();
            if state.now_ms / 1000 != now_ms / 1000 && is_busy {
                state.revision += 1;
            }
            state.now_ms = now_ms;
            if state.swarm.go_on(now_ms) {
                state.revision += 1;
            }
            effects.extend(tick(state));
        }
        ProgressInput::Tick => effects.extend(tick(state)),
        ProgressInput::Opened(session) => {
            state.opened_session = Some(session);
            state.closed = true;
            state.revision += 1;
        }
        ProgressInput::Error(reason) => {
            state.error = Some(reason);
            state.revision += 1;
        }
        ProgressInput::PromptLoaded(text) => {
            state.prompt_first_line = Some(text);
            state.revision += 1;
        }
        ProgressInput::PromptLoadedFor {
            key,
            attempt,
            turn,
            text,
        } => {
            if state.selected_agent_key() == Some(&key)
                && state
                    .progress
                    .agent(&key)
                    .is_some_and(|a| a.attempt == attempt && a.turn == turn)
            {
                if text == "(prompt unavailable — journal blob missing)" {
                    state.refuse(text.clone());
                }
                state.prompt_first_line = Some(text);
                state.revision += 1;
            }
        }
    }
    state.pending_agents.retain(|key, pending| {
        pending.action != GatewayAction::SubInterrupt
            || !pending.subagent.as_deref().is_some_and(|id| {
                state
                    .progress
                    .agent(key)
                    .and_then(|a| a.subagents.get(id))
                    .is_some_and(|row| row.state.is_terminal())
            })
    });
    state.progress.recount();
    state.repair_selection();
    effects
}
fn attach_new_sessions(state: &mut ProgressState) -> Vec<ProgressEffect> {
    attach_in_tree_order(state)
        .into_iter()
        .filter(|effect| {
            matches!(effect,
                ProgressEffect::Attach { session_id }
                    if state.requested_attaches.insert(session_id.clone())
                        && state.attaching.insert(session_id.clone())
            )
        })
        .collect()
}
fn attach_in_tree_order(state: &ProgressState) -> Vec<ProgressEffect> {
    fn walk(
        state: &ProgressState,
        path: &[String],
        seen: &mut HashSet<String>,
        out: &mut Vec<ProgressEffect>,
    ) {
        for phase in state
            .progress
            .phases
            .iter()
            .filter(|p| p.workflow_path == path)
        {
            for key in &phase.agents {
                if let Some(a) = state.progress.agent(key) {
                    push(a, seen, out);
                }
            }
        }
        for child in state.progress.children.iter().filter(|c| {
            c.workflow_path.len() == path.len() + 1 && c.workflow_path.starts_with(path)
        }) {
            walk(state, &child.workflow_path, seen, out);
        }
    }
    fn push(a: &super::AgentNode, seen: &mut HashSet<String>, out: &mut Vec<ProgressEffect>) {
        if seen.insert(a.key.clone())
            && matches!(
                a.state,
                AgentState::Queued
                    | AgentState::Running
                    | AgentState::Waiting
                    | AgentState::Stopping
            )
            && let Some(session_id) = a.stored_session_id.clone().or_else(|| a.session_id.clone())
        {
            out.push(ProgressEffect::Attach { session_id });
        }
    }
    let mut out = vec![];
    let mut seen = HashSet::new();
    walk(state, &[], &mut seen, &mut out);
    for agent in &state.progress.agents {
        push(agent, &mut seen, &mut out);
    }
    out
}
fn clock(s: &ProgressState) -> Clock {
    Clock {
        mono_ms: s.now_ms.max(0) as u64,
        wall_s: s.now_ms as f64 / 1000.0,
    }
}
fn tick(s: &mut ProgressState) -> Vec<ProgressEffect> {
    let mut effects = vec![];
    if s.footer.is_some() && s.now_ms - s.footer_at_ms >= 5000 {
        s.footer = None;
        s.revision += 1;
    }
    if s.connected {
        // A queued submit can resume before the gateway starts its turn. Retry once
        // the previous snapshot has returned, without piling up in-flight resumes.
        for effect in attach_in_tree_order(s) {
            if let ProgressEffect::Attach { session_id } = &effect
                && s.progress.agents.iter().any(|a| {
                    a.state == AgentState::Queued
                        && (a.session_id.as_ref() == Some(session_id)
                            || a.stored_session_id.as_ref() == Some(session_id))
                })
                && s.attaching.insert(session_id.clone())
            {
                effects.push(effect);
            }
        }
        for (key, p) in &mut s.pending_agents {
            if p.stage == PendingStage::Settling
                && matches!(p.action, GatewayAction::Interrupt | GatewayAction::Cancel)
                && !p.receipt_in_flight
                && s.now_ms - p.receipt_at_ms >= 1000
                && s.now_ms - p.at_ms < 10000
                && let Some(a) = s.progress.agent(key)
                && let (Some(session_id), Some(admission_id)) = (&a.session_id, &a.admission_id)
            {
                p.receipt_in_flight = true;
                p.receipt_at_ms = s.now_ms;
                effects.push(ProgressEffect::CheckStopped {
                    session_id: session_id.clone(),
                    admission_id: admission_id.clone(),
                    attempt: p.attempt,
                });
            }
        }
    }
    if s.confirmation
        .as_ref()
        .is_some_and(|(_, at)| s.now_ms - *at >= 3000)
    {
        s.confirmation = None;
        s.refuse("confirmation expired");
    }
    let timed: Vec<_> = s
        .pending_agents
        .iter()
        .filter(|(_, p)| s.now_ms - p.at_ms >= 10000)
        .map(|(k, _)| k.clone())
        .collect();
    for key in timed {
        s.pending_agents.remove(&key);
        let last_seq = s.progress.last_seq;
        if let Some(a) = s.progress.agent_mut(&key) {
            a.stopping = false;
            a.controls_disabled = true;
            a.timeout_seq = Some(last_seq);
            a.derive();
        }
        s.refuse("no answer — the journal has not moved");
    }
    runner_check(s);
    for (name, request) in [
        ("pause", s.pending_controls.pause.clone()),
        ("stop", s.pending_controls.stop.clone()),
    ] {
        if s.progress.run.state != RunState::Running {
            break;
        }
        if let Some(request) = request {
            let age = s.now_ms - request.at_ms;
            let journal_recent = s.last_journal_seen_ms > s.opened_at_ms
                && s.now_ms - s.last_journal_seen_ms < 10000;
            let runner_recent = s.runner_alive == Some(true) || journal_recent;
            // A runner journals its answer once and may then stay quiet, so without a
            // readable lock only a journal that has not moved since the request is unanswered.
            let unanswered = match s.runner_alive {
                Some(alive) => !alive && !journal_recent,
                None => s.last_journal_seen_ms < request.at_ms,
            };
            if age >= 10000
                && unanswered
                && s.warned_controls
                    .insert(format!("{name}:{}", request.at_ms))
            {
                s.refuse(
                    "no runner answered — it may be detached; talaria workflow stop still works",
                );
            }
            if name == "pause"
                && age >= 1000
                && runner_recent
                && s.progress
                    .last_intent_ms
                    .is_none_or(|at| at <= s.now_ms.saturating_sub(1000))
                && s.run_suffix.as_deref() != Some("paused")
            {
                s.run_suffix = Some("paused".into());
                s.revision += 1;
            }
        }
    }
    if s.progress.run.state != RunState::Running && s.run_suffix.take().is_some() {
        s.revision += 1;
    }
    effects
}
/// The run lock says whether a runner holds the run. A new or resuming runner takes the lock
/// only after it loads its profile, so a free lock counts once the journal has been quiet for
/// ten seconds, or for a minute before the first record. An unreadable lock proves nothing:
/// a healthy runner can write nothing for minutes.
fn runner_check(s: &mut ProgressState) {
    let grace_ms = if s.progress.last_seq == 0 {
        60000
    } else {
        10000
    };
    let missing = s.progress.run.state == RunState::Running
        && s.runner_alive == Some(false)
        && s.now_ms - s.last_journal_seen_ms >= grace_ms;
    if s.no_live_runner != missing {
        s.no_live_runner = missing;
        s.revision += 1;
    }
}
/// Show the step a running agent is on, from Hermes's `agent.step` event.
fn note_step(s: &mut ProgressState, session: &str, params: &Value) {
    let Some(step) = params["payload"]["iteration"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
    else {
        return;
    };
    if let Some(a) = s.progress.for_session_mut(session)
        && !a.state.terminal()
        && a.step != Some(step)
    {
        a.step = Some(step);
        s.revision += 1;
    }
}
fn gateway(s: &mut ProgressState, session: &str, event: Notification) -> Vec<ProgressEffect> {
    // Broadcasts carry an empty session id; they and other sessions' events are not this run's.
    if session.is_empty() || s.progress.for_session_mut(session).is_none() {
        return vec![];
    }
    if matches!(event, Notification::SessionReplayGap(_)) {
        return update(
            s,
            ProgressInput::ReplayGap {
                session_id: session.into(),
            },
        );
    }
    let supported = matches!(
        event,
        Notification::MessageStart(_)
            | Notification::MessageDelta(_)
            | Notification::MessageComplete(_)
            | Notification::ToolStart(_)
            | Notification::ToolComplete(_)
            | Notification::ToolProgress(_)
            | Notification::SessionUsage(_)
            | Notification::ApprovalRequest(_)
            | Notification::ApprovalSettled(_)
            | Notification::ClarifyRequest(_)
            | Notification::ClarifySettled(_)
    );
    if !supported {
        // Known types the view does not draw are ignored. A type this build cannot decode is
        // recorded for the client log once per connection, never shown in the view.
        if let Notification::Unknown(params) = &event {
            let name = params
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string();
            if name == hermes_contract::events::AGENT_STEP {
                note_step(s, session, params);
            } else if !hermes_contract::events::is_known_undrawn(&name)
                && s.unknown_events.insert(name.clone())
            {
                s.diagnostics.push(format!(
                    "workflow view: Hermes sent event type {name} that this Talaria does not read; ignored"
                ));
            }
        }
        return vec![];
    }
    let Some(a) = s.progress.for_session_mut(session) else {
        return vec![];
    };
    if a.state.terminal() {
        return vec![];
    }
    let before = (
        a.state,
        a.tokens,
        a.cache_read,
        a.last_tool.clone(),
        a.tail.clone(),
        a.prompts.clone(),
        a.controls_disabled,
    );
    a.live_active = true;
    if a.timeout_seq.is_none() {
        a.controls_disabled = false;
    }
    match event {
        Notification::MessageDelta(p) => {
            if let Some(text) = p.text
                && !text.is_empty()
            {
                a.push_tail(&text);
            }
        }
        Notification::MessageComplete(p) => {
            if let Some(text) = p.text.as_ref().and_then(Value::as_str) {
                a.push_tail(text);
            }
            if let Some(reading) = p
                .usage
                .and_then(|u| serde_json::to_value(u).ok())
                .and_then(|u| Reading::from_status_view(&u))
            {
                let id = a.session_id.clone().unwrap_or_else(|| session.into());
                let kept = Reading::latest(a.live_sessions.get(&id).copied(), reading);
                a.live_sessions.insert(id, kept);
            }
        }
        Notification::SessionUsage(p) => {
            if let Some(reading) = Reading::from_payload(&p) {
                let id = a.session_id.clone().unwrap_or_else(|| session.into());
                let kept = Reading::latest(a.live_sessions.get(&id).copied(), reading);
                a.live_sessions.insert(id, kept);
            }
        }
        Notification::ToolStart(p) => {
            a.last_tool = Some(format!("{} {}", p.name, p.preview.unwrap_or_default()));
        }
        Notification::ToolComplete(p) => {
            a.last_tool = Some(p.name);
            if let Some(text) = p.result_text {
                a.push_tail(&text);
            }
        }
        Notification::ToolProgress(p) => {
            if let Ok(v) = serde_json::to_value(p)
                && let Some(text) = v["text"].as_str().or_else(|| v["message"].as_str())
            {
                a.push_tail(text);
            }
        }
        Notification::ApprovalRequest(p) => {
            a.prompts.insert((
                session.to_string(),
                p.prompt_id,
                p.execution_generation.unwrap_or(-1),
            ));
        }
        Notification::ClarifyRequest(p) => {
            a.prompts.insert((
                session.to_string(),
                p.prompt_id,
                p.execution_generation.unwrap_or(-1),
            ));
        }
        Notification::ApprovalSettled(p) => {
            a.prompts.remove(&(
                session.to_string(),
                p.prompt_id,
                p.execution_generation.unwrap_or(-1),
            ));
        }
        Notification::ClarifySettled(p) => {
            a.prompts.remove(&(
                session.to_string(),
                p.prompt_id,
                p.execution_generation.unwrap_or(-1),
            ));
        }
        _ => {}
    }
    a.derive();
    if before
        != (
            a.state,
            a.tokens,
            a.cache_read,
            a.last_tool.clone(),
            a.tail.clone(),
            a.prompts.clone(),
            a.controls_disabled,
        )
    {
        s.revision += 1;
    }
    vec![]
}
fn key_input(s: &mut ProgressState, key: ProgressKey) -> Vec<ProgressEffect> {
    if s.error.is_some() {
        if key == ProgressKey::CloseView {
            s.closed = true;
            s.revision += 1;
        }
        return vec![];
    }
    if let Some(view) = &mut s.evidence {
        match key {
            ProgressKey::CloseView => {
                s.evidence = None;
                s.revision += 1;
            }
            ProgressKey::ScrollEvidence(offset) if view.offset != offset => {
                view.offset = offset;
                s.revision += 1;
            }
            _ => {}
        }
        return vec![];
    }
    if matches!(key, ProgressKey::SelectNode(_)) && (s.confirmation.is_some() || s.is_typing()) {
        return vec![];
    }
    if let Some((confirmation, _)) = s.confirmation.take() {
        let accepted = matches!(key, ProgressKey::Confirm | ProgressKey::Char('y'))
            || matches!(
                (&confirmation, &key),
                (Confirmation::Restart(_), ProgressKey::RestartAgent)
                    | (Confirmation::StopRun, ProgressKey::StopRun)
                    | (
                        Confirmation::StopAgent { .. } | Confirmation::StopPiece { .. },
                        ProgressKey::StopAgent
                    )
            );
        s.revision += 1;
        if accepted {
            return match confirmation {
                Confirmation::StopRun => vec![s.write(ControlRequest::Stop)],
                Confirmation::Restart(key) => restart(s, &key),
                Confirmation::StopPiece { piece, .. } => {
                    vec![s.write(ControlRequest::StopPiece { piece })]
                }
                Confirmation::StopAgent { key, .. } => {
                    start_agent(s, &key, GatewayAction::Interrupt, None)
                }
            };
        }
        return vec![];
    }
    if s.model_field().is_some() {
        return match key {
            ProgressKey::Type(key) => s.type_model(key),
            _ => vec![],
        };
    }
    if s.step_field().is_some() {
        return match key {
            ProgressKey::Type(key) => s.type_step(key),
            _ => vec![],
        };
    }
    if s.raise().is_some() {
        return match key {
            ProgressKey::Type(key) => s.type_raise(key),
            _ => vec![],
        };
    }
    if s.note().is_some() {
        return match key {
            ProgressKey::Type(key) => s.type_note(key),
            _ => vec![],
        };
    }
    if s.steer_input.is_some() {
        match key {
            ProgressKey::CloseView => s.steer_input = None,
            ProgressKey::Char(c) => {
                if !c.is_control()
                    && let Some(text) = &mut s.steer_input
                {
                    text.push(c);
                }
            }
            ProgressKey::Backspace => {
                if let Some(text) = &mut s.steer_input {
                    text.pop();
                }
            }
            ProgressKey::Enter | ProgressKey::OpenAgent => {
                let text = s.steer_input.take().unwrap_or_default();
                if text.trim().is_empty() {
                    s.steer_input = Some(text);
                    s.refuse("nothing to steer — type a message first");
                } else if let Some(key) = s.selected_agent_key().map(str::to_owned) {
                    return start_agent(s, &key, GatewayAction::Steer, Some(text));
                }
            }
            _ => {}
        }
        s.revision += 1;
        return vec![];
    }
    if matches!(
        key,
        ProgressKey::Note | ProgressKey::Raise | ProgressKey::Step | ProgressKey::Model
    ) {
        if s.swarm.tab().is_some() {
            s.swarm.stop_replay();
            match key {
                ProgressKey::Model => return s.open_models(),
                ProgressKey::Raise => s.open_raise(),
                ProgressKey::Step => s.open_steps(),
                _ => s.open_note(),
            }
        }
        return vec![];
    }
    if let Some(current) = s.detail_offset {
        match key {
            ProgressKey::Details | ProgressKey::CloseView => {
                s.detail_offset = None;
                s.revision += 1;
            }
            ProgressKey::ScrollDetails(offset) if current != offset => {
                s.detail_offset = Some(offset);
                s.revision += 1;
            }
            _ => {}
        }
        return vec![];
    }
    match s.swarm.tab() {
        Some(Tab::Agents) => {
            if let ProgressKey::Swarm(key @ (SwarmKey::Tab | SwarmKey::Show(_))) = &key {
                swarm_view::show_tab(s, key);
            }
        }
        Some(_) => {
            if let Some(effects) = swarm_view::key_input(s, &key) {
                return effects;
            }
        }
        None => {}
    }
    match key {
        ProgressKey::ViewResult | ProgressKey::ViewReport(_) => {
            let agent = match key {
                ProgressKey::ViewReport(agent) => Some(agent),
                _ => None,
            };
            s.next_evidence = s.next_evidence.wrapping_add(1);
            let id = s.next_evidence;
            let title = agent.as_ref().map_or_else(
                || "Run evidence".into(),
                |key| {
                    let name = s
                        .progress
                        .agent(key)
                        .map_or(key.as_str(), |agent| agent.label.as_str());
                    format!("Agent report: {name}")
                },
            );
            s.evidence = Some(EvidenceView {
                id,
                title,
                lines: None,
                offset: 0,
                layout: Default::default(),
            });
            s.revision += 1;
            return vec![ProgressEffect::LoadEvidence { id, agent }];
        }
        ProgressKey::Up | ProgressKey::Down => {
            let rows = s.visible_nodes();
            if let Some(i) = rows.iter().position(|n| n.key == s.selection) {
                // Row 0 is the run, drawn as the header; Up stops on the first drawn row.
                let next = if key == ProgressKey::Up {
                    i.saturating_sub(1).max(1).min(i)
                } else {
                    (i + 1).min(rows.len() - 1)
                };
                s.select_node(rows[next].key.clone());
            }
        }
        ProgressKey::SelectNode(node) => {
            if node != NodeKey::Run && s.visible_nodes().iter().any(|row| row.key == node) {
                s.select_node(node);
            }
        }
        ProgressKey::NextAttention => s.next_attention(),
        ProgressKey::Details
            if s.selected_agent_key().is_some() || s.selected_assignment().is_some() =>
        {
            s.detail_offset = Some(0);
            s.revision += 1;
        }
        ProgressKey::Left => {
            // The run row is never folded: folding it hid every row behind the header.
            if s.selection != NodeKey::Run {
                let rows = s.visible_nodes();
                if first_child(&rows, &s.selection).is_some() {
                    s.collapsed.insert(s.selection.clone());
                    s.revision += 1;
                } else {
                    let parent = s.parent(&s.selection);
                    if parent != NodeKey::Run {
                        s.select_node(parent);
                    }
                }
            }
        }
        ProgressKey::Right => {
            if s.collapsed.remove(&s.selection) {
                s.revision += 1;
            } else if let Some(child) = first_child(&s.visible_nodes(), &s.selection) {
                s.select_node(child.key.clone());
            }
        }
        ProgressKey::CycleFilter => {
            s.filter = match s.filter {
                Filter::All => Filter::Working,
                Filter::Working => Filter::NeedsYou,
                Filter::NeedsYou => Filter::Failed,
                Filter::Failed => Filter::All,
            };
            s.revision += 1;
        }
        ProgressKey::CloseView => {
            s.closed = true;
            s.revision += 1;
        }
        ProgressKey::PauseRun => {
            if s.progress.run.state != RunState::Running {
                s.refuse("run already finished");
            } else {
                return vec![s.write(if s.pending_controls.pause.is_some() {
                    ControlRequest::Resume
                } else {
                    ControlRequest::Pause
                })];
            }
        }
        ProgressKey::StopRun => {
            if s.progress.run.state != RunState::Running {
                s.refuse("run already finished");
            } else {
                s.confirmation = Some((Confirmation::StopRun, s.now_ms));
                s.revision += 1;
            }
        }
        ProgressKey::OpenAgent | ProgressKey::Enter => return s.open_selected(),
        ProgressKey::Steer | ProgressKey::StopAgent | ProgressKey::RestartAgent => {
            let Some(agent) = s.selected_agent_key().map(str::to_owned) else {
                s.refuse("select an agent first");
                return vec![];
            };
            if key == ProgressKey::RestartAgent {
                if matches!(s.selection, NodeKey::Subagent { .. }) {
                    s.refuse("restart is available for workflow agents");
                    return vec![];
                }
                let Some(a) = s.progress.agent(&agent) else {
                    return vec![];
                };
                if matches!(a.state, AgentState::Done | AgentState::Skipped) {
                    s.refuse("finished agents are kept — restart would pay for the work twice");
                } else if !matches!(
                    a.state,
                    AgentState::Running | AgentState::Failed | AgentState::Ended
                ) {
                    s.refuse("restart needs a settled or running agent");
                } else {
                    s.confirmation = Some((Confirmation::Restart(agent), s.now_ms));
                    s.revision += 1;
                }
                return vec![];
            }
            if key == ProgressKey::Steer {
                if can_agent(s, &agent, GatewayAction::Steer) {
                    s.steer_input = Some(String::new());
                    s.revision += 1;
                }
                return vec![];
            }
            // A stop ends the agent's turn and parks the call until someone answers it, so it
            // is confirmed first, like restart and stop-run. A subagent's stop is not.
            if matches!(s.selection, NodeKey::Subagent { .. }) {
                return start_agent(s, &agent, GatewayAction::Interrupt, None);
            }
            if can_agent(s, &agent, GatewayAction::Interrupt) {
                let label = s
                    .progress
                    .agent(&agent)
                    .map_or_else(|| agent.clone(), |a| a.label.clone());
                let prompt = format!(
                    "stop agent {}? x or y confirms · esc cancels",
                    talaria_core::text::sanitize_with_options(
                        &label,
                        talaria_core::text::SanitizeOptions::CLI,
                        talaria_core::text::Replacement::Char('?'),
                    )
                );
                s.confirmation = Some((Confirmation::StopAgent { key: agent, prompt }, s.now_ms));
                s.revision += 1;
            }
            return vec![];
        }
        _ => {}
    }
    vec![]
}
/// The note about a stop is written (or could not be): send the stop it announced.
fn noted(s: &mut ProgressState, key: &str) -> Vec<ProgressEffect> {
    match s.pending_agents.get_mut(key) {
        Some(p) if p.stage == PendingStage::Noting => {
            p.stage = PendingStage::Ready;
            send_pending(s, key)
        }
        _ => vec![],
    }
}
fn can_agent(s: &mut ProgressState, key: &str, action: GatewayAction) -> bool {
    if !s.connected {
        s.refuse("gateway disconnected — showing the journal");
        return false;
    }
    if s.pending_agents.contains_key(key) {
        s.refuse("still working on it");
        return false;
    }
    let Some(a) = s.progress.agent(key) else {
        return false;
    };
    if a.controls_disabled {
        s.refuse("generation unknown — controls unavailable until it next speaks");
        return false;
    }
    if let NodeKey::Subagent { id, .. } = &s.selection
        && let Some(row) = a.subagents.get(id)
    {
        if row.state.is_terminal() {
            s.refuse("already finished or not started");
            return false;
        }
        if row.state == talaria_core::subagents::RowState::Queued && action == GatewayAction::Steer
        {
            s.refuse("queued subagent — steer is unavailable until it starts");
            return false;
        }
        return true;
    }
    if a.state == AgentState::Running {
        return true;
    }
    if action == GatewayAction::Interrupt && a.state == AgentState::Queued {
        if a.admission_id.is_some() {
            return true;
        }
        s.refuse("nothing to cancel yet — the runner has not queued it");
        return false;
    }
    s.refuse(format!("{} agent — controls unavailable", a.state.as_str()));
    false
}
fn start_agent(
    s: &mut ProgressState,
    key: &str,
    action: GatewayAction,
    text: Option<String>,
) -> Vec<ProgressEffect> {
    if !can_agent(s, key, action) {
        return vec![];
    }
    let subagent = match &s.selection {
        NodeKey::Subagent { id, .. } => Some(id.clone()),
        _ => None,
    };
    let Some(a) = s.progress.agent(key) else {
        return vec![];
    };
    let action = if subagent.is_some() {
        if action == GatewayAction::Steer {
            GatewayAction::SubSteer
        } else {
            GatewayAction::SubInterrupt
        }
    } else if a.state == AgentState::Queued {
        GatewayAction::Cancel
    } else {
        action
    };
    // The runner can only say who stopped an agent if the view says so before the stop is
    // sent: the note is written first, and the stop goes out when it is done.
    let note = matches!(
        action,
        GatewayAction::Interrupt | GatewayAction::Cancel | GatewayAction::Restart
    );
    s.pending_agents.insert(
        key.into(),
        PendingAgent {
            action,
            text,
            subagent,
            at_ms: s.now_ms,
            refreshed: false,
            stage: if note {
                PendingStage::Noting
            } else {
                PendingStage::Ready
            },
            attempt: a.attempt,
            receipt_at_ms: s.now_ms,
            receipt_in_flight: false,
        },
    );
    if note {
        return vec![s.write(ControlRequest::AgentStop {
            key: key.into(),
            restart: action == GatewayAction::Restart,
        })];
    }
    send_pending(s, key)
}
fn send_pending(s: &mut ProgressState, key: &str) -> Vec<ProgressEffect> {
    let Some(p) = s.pending_agents.get_mut(key) else {
        return vec![];
    };
    let Some(a) = s.progress.agent_mut(key) else {
        return vec![];
    };
    let Some(session) = a.session_id.clone() else {
        s.pending_agents.remove(key);
        s.refuse("no session bound yet");
        return vec![];
    };
    if matches!(
        p.action,
        GatewayAction::Steer | GatewayAction::Interrupt | GatewayAction::Restart
    ) && a.execution_generation.is_none()
    {
        if p.refreshed {
            s.pending_agents.remove(key);
            a.controls_disabled = true;
            s.refuse("generation unknown — controls unavailable until it next speaks");
            return vec![];
        }
        p.refreshed = true;
        p.stage = PendingStage::Refreshing;
        return vec![ProgressEffect::Attach {
            session_id: a.stored_session_id.clone().unwrap_or(session),
        }];
    }
    p.stage = PendingStage::Calling;
    let generation = a.execution_generation.unwrap_or(0);
    let effect = match p.action {
        GatewayAction::Steer => ProgressEffect::Steer {
            session_id: session,
            generation,
            text: p.text.clone().unwrap_or_default(),
        },
        GatewayAction::Interrupt | GatewayAction::Restart => {
            a.stopping = true;
            a.derive();
            ProgressEffect::Interrupt {
                session_id: session,
                generation,
            }
        }
        GatewayAction::Cancel => {
            a.stopping = true;
            a.derive();
            ProgressEffect::CancelQueued {
                session_id: session,
                admission_id: a.admission_id.clone().unwrap_or_default(),
            }
        }
        GatewayAction::SubSteer => ProgressEffect::SubSteer {
            session_id: session,
            subagent_id: p.subagent.clone().unwrap_or_default(),
            text: p.text.clone().unwrap_or_default(),
        },
        GatewayAction::SubInterrupt => ProgressEffect::SubInterrupt {
            session_id: session,
            subagent_id: p.subagent.clone().unwrap_or_default(),
        },
    };
    s.refuse("sent");
    vec![effect]
}
fn gateway_done(
    s: &mut ProgressState,
    key: &str,
    result: Result<Value, GatewayFailure>,
) -> Vec<ProgressEffect> {
    let Some(p) = s.pending_agents.get(key).cloned() else {
        return vec![];
    };
    match result {
        Err(error) => {
            if error.stale_generation && !p.refreshed {
                if let Some(p) = s.pending_agents.get_mut(key) {
                    p.refreshed = true;
                    p.stage = PendingStage::Refreshing;
                }
                if let Some(a) = s.progress.agent(key)
                    && let Some(session_id) =
                        a.stored_session_id.clone().or_else(|| a.session_id.clone())
                {
                    return vec![ProgressEffect::Attach { session_id }];
                }
            }
            s.pending_agents.remove(key);
            if let Some(a) = s.progress.agent_mut(key) {
                a.stopping = false;
                if error.stale_generation {
                    a.controls_disabled = true;
                }
                a.derive();
            }
            if error.disconnected {
                s.connected = false;
                s.refuse("gateway disconnected — showing the journal");
            } else if error.stale_generation {
                s.refuse("generation unknown — controls unavailable until it next speaks");
            } else {
                s.refuse(error.reason);
            }
        }
        Ok(value) => {
            if let Some(a) = s.progress.agent_mut(key) {
                hold_generation(a, value["execution_generation"].as_i64());
            }
            match p.action {
                GatewayAction::Steer | GatewayAction::SubSteer => {
                    s.pending_agents.remove(key);
                    if value["voice_stopped"].as_bool() == Some(true) {
                        s.refuse("steer refused — Hermes treated it as a voice stop");
                    } else if matches!(value["status"].as_str(), Some("queued" | "redirected")) {
                        s.refuse(if p.action == GatewayAction::SubSteer {
                            "steer queued for its next tool result"
                        } else {
                            "steer queued for its next step"
                        });
                    } else {
                        s.refuse(value["text"].as_str().unwrap_or("steer refused"));
                    }
                }
                GatewayAction::Cancel if value["status"].as_str() == Some("started") => {
                    s.pending_agents.remove(key);
                    if let Some(a) = s.progress.agent_mut(key) {
                        a.stopping = false;
                        a.admission_status = Some("started".into());
                        a.derive();
                    }
                    s.refuse("already started — stop (x) interrupts it");
                }
                GatewayAction::Restart => {
                    if let Some(p) = s.pending_agents.get_mut(key) {
                        p.stage = PendingStage::Settling;
                    }
                    return vec![s.write(ControlRequest::Restart { key: key.into() })];
                }
                GatewayAction::SubInterrupt => {
                    if value["found"].as_bool() == Some(true) {
                        if let Some(p) = s.pending_agents.get_mut(key) {
                            p.stage = PendingStage::Settling;
                        }
                        s.refuse("stopping");
                    } else {
                        s.pending_agents.remove(key);
                        s.refuse("already finished or not started");
                    }
                }
                _ => {
                    if let Some(p) = s.pending_agents.get_mut(key) {
                        p.stage = PendingStage::Settling;
                    }
                    s.refuse("stopping");
                }
            }
        }
    }
    vec![]
}
fn restart(s: &mut ProgressState, key: &str) -> Vec<ProgressEffect> {
    let Some(a) = s.progress.agent(key) else {
        return vec![];
    };
    if matches!(a.state, AgentState::Done | AgentState::Skipped) {
        s.refuse("finished agents are kept — restart would pay for the work twice");
        return vec![];
    }
    if a.state == AgentState::Running {
        let effects = start_agent(s, key, GatewayAction::Restart, None);
        return effects;
    }
    if matches!(a.state, AgentState::Failed | AgentState::Ended) {
        return vec![s.write(ControlRequest::Restart { key: key.into() })];
    }
    s.refuse("restart needs a settled or running agent");
    vec![]
}

#[cfg(test)]
mod evidence_tests {
    use super::*;
    #[test]
    fn loads_on_demand_and_ignores_stale_responses_after_back() {
        let mut state = ProgressState::new(RunProgress::empty("test".into()));
        let selected = state.selection.clone();
        let effects = update(&mut state, ProgressInput::Key(ProgressKey::ViewResult));
        let [ProgressEffect::LoadEvidence { id, agent: None }] = effects.as_slice() else {
            panic!("expected one load")
        };
        let first = *id;
        update(&mut state, ProgressInput::Key(ProgressKey::CloseView));
        assert_eq!(state.selection, selected);
        let effects = update(
            &mut state,
            ProgressInput::Key(ProgressKey::ViewReport("agent".into())),
        );
        let [ProgressEffect::LoadEvidence { id, agent: Some(_) }] = effects.as_slice() else {
            panic!("expected report load")
        };
        let second = *id;
        update(
            &mut state,
            ProgressInput::EvidenceLoaded {
                id: first,
                result: Ok(vec!["stale".into()]),
            },
        );
        assert!(state.evidence.as_ref().unwrap().lines.is_none());
        update(
            &mut state,
            ProgressInput::EvidenceLoaded {
                id: second,
                result: Ok(vec!["report".into()]),
            },
        );
        assert_eq!(
            state.evidence.as_ref().unwrap().lines.as_ref().unwrap(),
            &["report"]
        );
    }
}
