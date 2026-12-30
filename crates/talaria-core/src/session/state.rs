//! [`SessionState`] and the values its accessors return.

use hermes_contract::schemas::{
    CanonicalSnapshot, ConnectionOperationTarget, ConnectionRequestPayload, PlanGauge,
    StoredTranscriptResult, StoredTranscriptRow,
};
use std::collections::{HashMap, VecDeque};

use super::tool_runs::{self, Folding, RunKind};
use super::{
    Cell, CellId, ErrorKind, FailedTurn, NoticeCell, NoticeKind, NoticeStore, PromptCell,
    PromptKey, PromptState, SessionId, Settlement, ToolCell, ToolStatus, UserCell,
};
use crate::automation::HermesCommandCell;
use crate::background::BackgroundWork;
use crate::side::SideTasks;
use crate::subagents::transcript::Transcript;

/// An answer offered for a connection operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionChoice {
    Approve,
    Skip,
    Continue,
}

/// An outstanding connection operation from the gateway.
#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionCard {
    pub op_id: String,
    pub seq: i64,
    pub deadline_at: f64,
    pub targets: Vec<ConnectionOperationTarget>,
}

impl From<ConnectionRequestPayload> for ConnectionCard {
    fn from(value: ConnectionRequestPayload) -> Self {
        Self {
            op_id: value.op_id,
            seq: value.seq,
            deadline_at: value.deadline_at,
            targets: value.targets,
        }
    }
}

/// Whether a turn is idle, running, or finished.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TurnState {
    /// No turn is open.
    Idle,
    /// A turn is open. Late writes still apply unless the interrupt latch is set.
    Running,
    /// `message.complete` has ended the turn.
    Finished(TurnOutcome),
}

/// How a finished turn ended. Taken from `message.complete.status`, or forced by the latch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TurnOutcome {
    /// `complete`, or a missing or null status.
    Completed,
    /// `error`.
    Failed,
    /// Hermes said how it ended in a word this client does not know: neither done nor failed.
    Unknown,
    /// `interrupted`, or a completion while the interrupt latch is set.
    Interrupted,
}

/// Replay position. A cursor with no epoch adopts the next event's epoch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReplayCursor {
    /// `replay_epoch`, once one has been seen or restored.
    pub replay_epoch: Option<String>,
    /// Highest applied `seq`. Events at or below this, in the same epoch, are repeats.
    pub last_seq: u64,
}

/// One status note. The latest is also `SessionState::status`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StatusNote {
    /// `status.update` kind.
    pub kind: String,
    /// `status.update` text.
    pub text: String,
}

/// Checklist stored as raw JSON. The highest revision wins; an equal revision replaces.
#[derive(Clone, Debug, PartialEq)]
pub struct TodoState {
    /// Hermes revision.
    pub revision: i64,
    /// Raw todo items.
    pub todos: Vec<serde_json::Value>,
}

/// Usage figures. Every field stays `None` until a frame sets it. Zero is a reading.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    /// Model name. An empty string is treated as absent.
    pub model: Option<String>,
    /// Nested `input`.
    pub input: Option<i64>,
    /// Nested `output`.
    pub output: Option<i64>,
    /// Nested `reasoning`.
    pub reasoning: Option<i64>,
    /// Nested `prompt`.
    pub prompt: Option<i64>,
    /// Nested `completion`.
    pub completion: Option<i64>,
    /// Nested `total`.
    pub total: Option<i64>,
    /// Nested `calls`.
    pub calls: Option<i64>,
    /// Nested `context_used`.
    pub context_used: Option<i64>,
    /// Nested `context_max`, or top-level `context_length` while this is empty.
    pub context_max: Option<i64>,
    /// Nested `context_percent`.
    pub context_percent: Option<f64>,
    /// Nested `cache_hit_pct`. A whole `session.usage` reading without one clears it.
    pub cache_hit_pct: Option<f64>,
    /// Nested `cache_read`, or top-level `cache_read_tokens` of a whole `session.usage` reading,
    /// which replaces this each time and clears it when absent.
    pub cache_read: Option<i64>,
    /// Nested `cache_write`, or top-level `cache_write_tokens` by the same rule.
    pub cache_write: Option<i64>,
    /// Nested `compressions`, or top-level `compression_count` while this is empty.
    pub compressions: Option<i64>,
    /// Nested `cost_usd`.
    pub cost_usd: Option<f64>,
    /// Nested `cost_status`.
    pub cost_status: Option<String>,
    /// Top-level `last_turn_tokens` of `session.usage`: the output tokens of the current turn.
    /// Each frame that carries it replaces it, and `message.start` clears it. Hermes also sends
    /// zero when it has no start-of-turn baseline.
    pub last_turn_tokens: Option<i64>,
    /// Nested `context_estimated`: Hermes counted the context figure itself because the provider
    /// reported none.
    pub context_estimated: Option<bool>,
    /// Top-level `fallback_model` of `session.usage`: the model answering in place of the
    /// configured one. A frame whose value is `null` clears it; a frame without the key keeps it.
    pub fallback_model: Option<String>,
    /// The window plan's allowance, from nested or top-level `plan_gauge`. A whole
    /// `session.usage` reading without one clears it; a partial frame keeps it.
    pub plan_gauge: Option<PlanGauge>,
    /// When the prompt cache goes cold, in seconds since 1970: nested `cache_warm_until` or
    /// top-level `prompt_cache_warm_until`. Zero says the cache is cold now.
    pub cache_warm_until: Option<f64>,
    /// The average length of the session's latest model calls, in seconds: top-level
    /// `avg_latency_s`, or the nested one, which Hermes rounds more. A whole `session.usage`
    /// reading without one clears it.
    pub avg_latency_s: Option<f64>,
}

/// What the running turn is doing now, for the working row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TurnStep {
    /// Advisor models work before the answer is written.
    Advisors(super::Progress),
    /// A `lifecycle` or `fallback` status line, cut to its first line.
    Status(String),
    /// Hermes's activity text from `thinking.delta`.
    Activity(String),
    /// A tool runs; its display title.
    RunningTool(String),
    /// A tool finished and nothing has streamed since.
    WaitingForModel,
    /// Reply text is streaming.
    WritingReply,
}

/// The whole transcript model for one session.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionState {
    pub(super) startup_health: Option<Box<super::health::SessionHealth>>,
    pub(crate) connection_card: Option<ConnectionCard>,
    pub(crate) session_id: SessionId,
    pub(crate) cells: Vec<Cell>,
    /// Cells pruned from the transcript. Their ids stay allocated.
    pub(crate) removed_cells: u64,
    /// When each prompt and each reply was said. In a box, like `side`.
    pub(super) times: Box<super::MessageTimes>,
    pub(crate) final_prefix: usize,
    pub(crate) turn: TurnState,
    pub(crate) turn_start: usize,
    /// Elapsed milliseconds on the app clock at the live start of this turn.
    pub(crate) turn_started_ms: Option<u64>,
    /// The snapshot this state came from showed a turn already running, so that turn's earlier
    /// cells sit before `turn_start` and its tools are not in `tools`. A new turn clears it.
    pub(crate) resumed_running: bool,
    pub(crate) observed_from_start: bool,
    pub(crate) tool_events: u32,
    pub(crate) failed_turn: Option<(CellId, FailedTurn)>,
    /// The stable notice id survives cell insertions, prompt pruning and card dismissal.
    notice_errors: HashMap<CellId, ErrorKind>,
    /// The delegation each returned-results notice names, by the notice's stable id.
    returned_delegations: HashMap<CellId, String>,
    pub(crate) assistant: Option<usize>,
    pub(crate) reasoning: Option<usize>,
    pub(crate) had_reasoning: bool,
    /// Folder reported by the snapshot or session.info for subsequent tool starts.
    pub(crate) tool_folder: Option<String>,
    /// Where Hermes runs the commands of the session, as the snapshot named it.
    pub(crate) terminal_backend: Option<String>,
    pub(crate) tools: HashMap<String, usize>,
    pub(crate) prompts: HashMap<PromptKey, usize>,
    /// Hermes's name for the latest turn, when it was seen to start.
    pub(crate) turn_id: Option<String>,
    /// Whose prompts the latest turns answered, oldest first.
    pub(super) authors: super::author::Authors,
    /// What Hermes suggests to ask next. It belongs to the turn that has just ended.
    pub(crate) suggestion: Option<String>,
    /// Prompts currently `Open` or `Answering`. Admission stops at 64.
    pub(crate) open_prompt_count: usize,
    /// Settled prompt keys, oldest first. Length is the settled count.
    pub(crate) settled_order: VecDeque<PromptKey>,
    /// Native-scrollback cells already handed to the terminal, in current cell order.
    pub(crate) commit_cursor: usize,
    pub(crate) submissions: VecDeque<Submission>,
    pub(crate) interrupted: bool,
    pub(crate) interrupt_notice: bool,
    pub(crate) activity: Option<String>,
    /// The latest `lifecycle` or `fallback` status line of the running turn, until a later step
    /// or the turn's end replaces it.
    pub(crate) status_step: Option<String>,
    /// A tool finished and nothing has streamed since.
    pub(crate) after_tool: bool,
    /// The tool an open approval names, by prompt. An approval carries no tool call id.
    pub(crate) prompt_tools: HashMap<PromptKey, String>,
    pub(crate) status: Option<StatusNote>,
    pub(crate) status_log: Vec<StatusNote>,
    pub(crate) notices: NoticeStore,
    pub(crate) usage: Usage,
    /// Whose provider the usage figures belong to.
    pub(super) usage_owner: super::usage_owner::UsageOwner,
    /// What the last turn cost. In a box, like `side`.
    pub(super) turn_costs: Box<super::TurnCosts>,
    pub(crate) todo: Option<TodoState>,
    pub(crate) cursor: ReplayCursor,
    /// Session events applied, with or without a `seq`. Wraps rather than overflows.
    pub(crate) events_applied: u64,
    pub(crate) execution_generation: Option<i64>,
    pub(crate) subscription_id: Option<String>,
    pub(crate) stored_session_id: Option<String>,
    /// The kind of session as Hermes runs it now, for example `cron`.
    pub(crate) source: Option<String>,
    pub(crate) reclaimed: bool,
    pub(crate) needs_resume: bool,
    pub(crate) unknown: Vec<String>,
    pub(crate) queued_admissions_ignored: usize,
    /// The tool name `tool.generating` reported, until the call starts or the turn ends.
    pub(crate) drafting: Option<String>,
    /// The advisor models of the running turn, once Hermes reported one.
    pub(super) council: Option<Box<super::Council>>,
    /// In a box, because a debug build has many copies of this state on one stack.
    pub(crate) side: Box<SideTasks>,
    pub(crate) history_truncated: bool,
    /// The rows the session was opened with. In a box, like `side`.
    pub(crate) stored_rows: Box<super::older::StoredRows>,
    /// Admissions this session is showing or waiting to draw.
    ///
    /// Issue 232. Queue and steer. Empty until a snapshot or fanout is applied.
    pub queue: crate::queue::QueueState,
    pub(crate) background: BackgroundWork,
    pub(crate) safety_log: super::safety_log::SafetyLog,
    /// Calls with a lower cell id never wait in an open run: a seal moved this past
    /// them. Ids only grow, so insertions and pruning leave it right.
    pub(crate) read_run_floor: u64,
    /// Whether calls of one tool of a tool server wait for each other, to draw as one receipt.
    hold_repeated: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Submission {
    pub(crate) id: String,
    pub(crate) text: String,
    pub(crate) expanded_paste: Option<std::sync::Arc<str>>,
    pub(crate) attachments: Vec<crate::attachments::Attachment>,
    pub(crate) placed: bool,
}

impl SessionState {
    pub fn notice_error_kind(&self, id: CellId) -> Option<ErrorKind> {
        self.notice_errors.get(&id).copied()
    }

    pub(crate) fn classify_next_notice(&mut self, kind: ErrorKind) {
        self.notice_errors.insert(self.next_id(), kind);
    }

    /// The delegation a notice for returned subagent results names, when Hermes marked the
    /// notice's turn as one.
    #[must_use]
    pub fn returned_delegation(&self, id: CellId) -> Option<&str> {
        self.returned_delegations.get(&id).map(String::as_str)
    }

    pub(crate) fn note_next_returned_delegation(&mut self, delegation: String) {
        self.returned_delegations.insert(self.next_id(), delegation);
    }

    pub fn failed_turn(&self) -> Option<&FailedTurn> {
        self.failed_turn.as_ref().map(|(_, turn)| turn)
    }

    /// Where Hermes runs the commands of this session, such as `local` or `docker`. `None` from a
    /// gateway that does not say.
    pub fn terminal_backend(&self) -> Option<&str> {
        self.terminal_backend.as_deref()
    }

    pub fn failure_notice_id(&self) -> Option<CellId> {
        self.failed_turn.as_ref().map(|(id, _)| *id)
    }

    /// Attach the inclusive sequence bounds only to the card that produced this notice.
    pub fn record_failure_window(
        &mut self,
        notice: CellId,
        from_seq: Option<u64>,
        to_seq: Option<u64>,
    ) {
        if let Some((id, turn)) = &mut self.failed_turn
            && *id == notice
            && turn.recording.is_none()
        {
            turn.recording = Some(Box::new(super::failure_card::FailureRecording {
                from_seq,
                to_seq,
            }));
        }
    }

    pub fn dismiss_failure(&mut self) {
        self.failed_turn = None;
    }

    pub(crate) fn has_waiting_prompt(&self) -> bool {
        !self.submissions.is_empty()
            || self.queue.ledger.values().any(|entry| !entry.cell_drawn)
            || self.queue.queued_count() > 0
    }

    /// An empty session. No cells, idle turn, no cursor epoch.
    pub fn empty(session_id: SessionId) -> Self {
        Self {
            startup_health: None,
            connection_card: None,
            session_id,
            cells: Vec::new(),
            removed_cells: 0,
            times: Box::default(),
            final_prefix: 0,
            turn: TurnState::Idle,
            turn_start: 0,
            turn_started_ms: None,
            resumed_running: false,
            observed_from_start: false,
            tool_events: 0,
            failed_turn: None,
            notice_errors: HashMap::new(),
            returned_delegations: HashMap::new(),
            assistant: None,
            reasoning: None,
            had_reasoning: false,
            tool_folder: None,
            terminal_backend: None,
            tools: HashMap::new(),
            prompts: HashMap::new(),
            turn_id: None,
            authors: Default::default(),
            suggestion: None,
            open_prompt_count: 0,
            settled_order: VecDeque::new(),
            commit_cursor: 0,
            submissions: VecDeque::new(),
            interrupted: false,
            interrupt_notice: false,
            activity: None,
            status_step: None,
            after_tool: false,
            prompt_tools: HashMap::new(),
            status: None,
            status_log: Vec::new(),
            notices: NoticeStore::default(),
            usage: Usage::default(),
            usage_owner: Default::default(),
            turn_costs: Box::default(),
            todo: None,
            cursor: ReplayCursor {
                replay_epoch: None,
                last_seq: 0,
            },
            events_applied: 0,
            execution_generation: None,
            subscription_id: None,
            stored_session_id: None,
            source: None,
            reclaimed: false,
            needs_resume: false,
            unknown: Vec::new(),
            queued_admissions_ignored: 0,
            drafting: None,
            council: None,
            side: Box::default(),
            history_truncated: false,
            stored_rows: Box::default(),
            queue: crate::queue::QueueState::default(),
            background: BackgroundWork::default(),
            safety_log: super::safety_log::SafetyLog::default(),
            read_run_floor: 0,
            hold_repeated: true,
        }
    }

    /// Build state from a `session.create` or `session.resume` snapshot.
    ///
    /// Rows come from `display_messages` when that array is present, otherwise `messages`.
    /// Open prompts come from `prompts`. `pending` is not turned into cells.
    pub fn from_snapshot(snapshot: CanonicalSnapshot) -> Self {
        Self::with_page(snapshot, Vec::new())
    }

    /// Build state from a `session.resume` answer without history. The messages come from the
    /// newest page of the stored transcript, or `notice` says why there are none.
    pub fn without_history(
        snapshot: CanonicalSnapshot,
        page: Result<StoredTranscriptResult, String>,
    ) -> Self {
        match page {
            Ok(page) => {
                let mut transcript = Transcript::of_session(&snapshot.session_id);
                let _ = transcript.request(0);
                let _ = transcript.accept(0, page);
                Self::with_page(snapshot, transcript.take_rows())
            }
            Err(notice) => {
                let mut state = Self::with_page(snapshot, Vec::new());
                state.notice(NoticeKind::System, notice, None);
                state
            }
        }
    }

    fn with_page(snapshot: CanonicalSnapshot, page: Vec<StoredTranscriptRow>) -> Self {
        let held = snapshot.queue_held.unwrap_or(false);
        let startup_health = super::health::SessionHealth::from_info(&snapshot.info);
        let source = snapshot.info.source.clone();
        let mut state = super::snapshot::with_page(snapshot, page);
        state.startup_health = startup_health;
        state.source = source;
        state.queue.set_held(held);
        state
    }

    /// The session, as this connection names it.
    #[must_use]
    pub fn session_id(&self) -> &SessionId {
        &self.session_id
    }

    /// Every cell, oldest first.
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// A scheduled run that nobody continued as a chat. Hermes runs only the job in it.
    #[must_use]
    pub fn is_scheduled_run(&self) -> bool {
        self.source.as_deref() == Some("cron")
    }

    /// The program whose conversation this is, when Hermes imported it. It can only be read.
    #[must_use]
    pub fn imported_from(&self) -> Option<crate::directory::foreign::ForeignSource> {
        crate::directory::foreign::ForeignSource::of_import(self.source.as_deref()?)
    }

    /// The outstanding connection request, if any.
    pub fn connection_card(&self) -> Option<&ConnectionCard> {
        self.connection_card.as_ref()
    }

    /// The tool name still being written, if the gateway said one.
    ///
    /// Set by `tool.generating`, which carries no tool id, so it is a status and never a cell.
    /// Issue 221.
    #[must_use]
    pub fn drafting_tool(&self) -> Option<&str> {
        self.drafting.as_deref()
    }

    /// Whether the resume left older summarized history out.
    ///
    /// Hermes sets the flag on the first row of `messages` only, and only when the byte budget
    /// left older archived rows out. A display row never carries it.
    #[must_use]
    pub fn history_truncated(&self) -> bool {
        self.history_truncated
    }

    /// Pending shell and side work.
    pub fn side(&self) -> &SideTasks {
        &self.side
    }

    /// Pending shell and side work, to change.
    pub fn side_mut(&mut self) -> &mut SideTasks {
        &mut self.side
    }

    /// Background processes and detached tasks.
    #[must_use]
    pub fn background(&self) -> &BackgroundWork {
        &self.background
    }

    /// Background processes and detached tasks, to change.
    pub fn background_mut(&mut self) -> &mut BackgroundWork {
        &mut self.background
    }

    /// Update the client-tracked approval readings for this session and record confirmed
    /// mode transitions in the in-memory safety log.
    pub fn set_approval_mode(
        &mut self,
        profile: crate::permissions::Reading<crate::permissions::ApprovalMode>,
        session_off: crate::permissions::Reading<bool>,
    ) {
        self.safety_log.set_approval_mode(profile, session_off);
    }

    /// Update only the shared profile approval mode reading for this session, preserving its
    /// own session-bypass reading.
    pub fn set_profile_approval_mode(
        &mut self,
        profile: crate::permissions::Reading<crate::permissions::ApprovalMode>,
    ) {
        self.safety_log.set_profile_approval_mode(profile);
    }

    /// Record that the profile's approval mode was changed outside this window, if it is new here.
    pub fn note_mode_elsewhere(
        &mut self,
        profile: crate::permissions::Reading<crate::permissions::ApprovalMode>,
    ) {
        self.safety_log.note_mode_elsewhere(profile);
    }

    /// Update only this session's bypass reading, preserving its shared profile approval mode.
    pub fn set_session_approval_mode(&mut self, session_off: crate::permissions::Reading<bool>) {
        self.safety_log.set_session_approval_mode(session_off);
    }

    /// Keep the ticks of an open schedule card when the same session is read again.
    pub fn carry_ticks_from(&mut self, previous: &Self) {
        if self.session_id == previous.session_id {
            super::prompts::carry_ticks(previous, self);
        }
    }

    /// Preserve bounded client-observed approval provenance and mode history when rebuilding
    /// the same session from a snapshot (for example after a replay gap or rewind).
    pub fn carry_safety_log_from(&mut self, previous: &Self) {
        if self.session_id == previous.session_id {
            self.safety_log = previous.safety_log.clone();
        }
    }

    /// In-memory per-session approval provenance and mode log.
    #[must_use]
    pub fn safety_log(&self) -> &super::safety_log::SafetyLog {
        &self.safety_log
    }

    /// Rendered `/permissions log` text for this session, beginning with the disclosure header.
    #[must_use]
    pub fn permissions_log(&self) -> String {
        self.safety_log.render()
    }

    /// The advisor models of the running turn.
    #[must_use]
    pub fn council(&self) -> Option<&super::Council> {
        self.council.as_deref()
    }

    /// Keep what the advisors said when the same running turn is read again. Hermes does not
    /// store it, so a snapshot never brings it back.
    pub fn carry_council_from(&mut self, previous: &Self) {
        let same = self.session_id == previous.session_id
            && self.turn == TurnState::Running
            && previous.turn == TurnState::Running
            && self.execution_generation.is_some()
            && self.execution_generation == previous.execution_generation;
        if !same || self.council.is_some() {
            return;
        }
        self.council.clone_from(&previous.council);
        if self.cursor != previous.cursor {
            let rounds = super::reducer::turn_ran_tools(&self.cells, self.cells.len());
            if let Some(council) = &mut self.council {
                council.missed(rounds);
            }
        }
    }

    /// Turn the running turn's council into its receipt. `ended` is empty when nobody saw how
    /// the turn ended.
    pub(super) fn fold_council(&mut self, ended: Option<TurnOutcome>) {
        if let Some(cell) = self
            .council
            .take()
            .and_then(|council| council.fold(self.next_id(), ended))
        {
            self.cells.push(Cell::Council(Box::new(cell)));
        }
    }

    /// Insert one final cell at [`Self::final_prefix_len`], so it commits at once even while a
    /// reply streams after it. The stored positions of later cells move with them.
    pub fn insert_final(&mut self, cell: Cell) {
        let at = self.final_prefix.min(self.cells.len());
        self.insert_cell_at(at, cell);
    }

    /// Insert one cell at `at`, never inside the final prefix. The stored positions of later
    /// cells move with them.
    pub(crate) fn insert_cell_at(&mut self, at: usize, cell: Cell) {
        let at = at.clamp(self.final_prefix.min(self.cells.len()), self.cells.len());
        self.cells.insert(at, cell);
        let shift = |index: &mut usize| {
            if *index >= at {
                *index += 1;
            }
        };
        shift(&mut self.turn_start);
        self.assistant.iter_mut().for_each(shift);
        self.reasoning.iter_mut().for_each(shift);
        self.tools.values_mut().for_each(shift);
        self.prompts.values_mut().for_each(shift);
        self.advance_prefix();
    }

    /// How many leading cells are final. The count never shrinks.
    pub fn final_prefix_len(&self) -> usize {
        self.final_prefix
    }

    /// Record how many cells the terminal has already committed, before this update.
    pub fn publish_commit_cursor(&mut self, committed: usize) {
        self.commit_cursor = committed;
    }

    /// Cells already committed, after compaction in this update.
    pub fn commit_cursor(&self) -> usize {
        self.commit_cursor
    }

    /// Cells after [`Self::final_prefix_len`].
    pub fn live_tail(&self) -> &[Cell] {
        &self.cells[self.final_prefix..]
    }

    /// The open run of read-only calls that ends the transcript, as a range of [`Self::cells`]:
    /// the last of [`Self::waiting_read_runs`], when nothing follows it.
    #[must_use]
    pub fn open_read_run(&self) -> Option<std::ops::Range<usize>> {
        self.waiting_read_runs()
            .pop()
            .filter(|run| run.end == self.cells.len())
    }

    /// The runs of read-only calls among [`Self::waiting_runs`].
    #[must_use]
    pub fn waiting_read_runs(&self) -> Vec<std::ops::Range<usize>> {
        let mut runs = self.waiting_runs();
        runs.retain(|run| {
            matches!(&self.cells[run.start], Cell::Tool(tool)
                if tool_runs::run_kind(tool) == Some(RunKind::ReadOnly))
        });
        runs
    }

    /// Every run of calls that waits outside the final prefix, as ranges of [`Self::cells`] in
    /// order: read-only calls, or calls of one tool of a tool server (see [`tool_runs`]).
    ///
    /// While a turn runs, consecutive calls that may still draw as one receipt wait, so a run
    /// reaches scrollback at once. A run waits while it ends the transcript, since more calls may
    /// join it, and while two or more of its calls include one still running, as in a batch
    /// started together with other calls. A failed or stopped call, or one of another tool, splits
    /// a run. An approval or clarification, the end of the turn, an interrupt, a reconnect and a
    /// replay gap end every run.
    #[must_use]
    pub fn waiting_runs(&self) -> Vec<std::ops::Range<usize>> {
        let mut runs = Vec::new();
        if !self.runs_wait() {
            return runs;
        }
        let mut at = self.final_prefix;
        while at < self.cells.len() {
            let len = self.open_run_len(at);
            if self.run_waits(at, len) {
                runs.push(at..at + len);
            }
            at += len.max(1);
        }
        runs
    }

    /// Whether finished calls of one tool of a tool server wait for the next one, to draw as one
    /// receipt. Where each call has a line of its own, or none, they have nothing to wait for.
    pub fn hold_repeated_calls(&mut self, hold: bool) {
        if std::mem::replace(&mut self.hold_repeated, hold) && !hold {
            self.advance_prefix();
        }
    }

    /// Whether calls may wait in runs: only while a turn runs on an unbroken stream.
    fn runs_wait(&self) -> bool {
        self.turn == TurnState::Running && !self.needs_resume
    }

    /// How many calls of a run that no seal has passed start at `at`.
    fn open_run_len(&self, at: usize) -> usize {
        let folding = Folding {
            read_only: true,
            repeated: self.hold_repeated,
        };
        tool_runs::open_len(
            self.cells.get(at..).unwrap_or_default(),
            folding,
            self.read_run_floor,
        )
    }

    /// Whether the run of `len` calls at `at` waits whole: it ends the transcript, or two or more
    /// of its calls include one still running.
    fn run_waits(&self, at: usize, len: usize) -> bool {
        len > 0
            && (at + len == self.cells.len()
                || (len >= 2
                    && self.cells[at..at + len].iter().any(
                        |cell| matches!(cell, Cell::Tool(tool) if tool.status == ToolStatus::Running),
                    )))
    }

    /// End the open run: its calls commit with the next update, and later calls
    /// start a new run.
    pub(crate) fn seal_read_run(&mut self) {
        self.read_run_floor = self.next_id().get();
    }

    /// The next prompt Hermes suggests after the turn that has just ended.
    #[must_use]
    pub fn suggested_prompt(&self) -> Option<&str> {
        self.suggestion.as_deref()
    }

    /// Idle, running, or finished.
    pub fn turn(&self) -> &TurnState {
        &self.turn
    }

    /// The gateway can no longer finish the open turn: it lost the session, or the link gave up.
    /// What streamed is sealed, running tools are marked unfinished, and no turn is left open,
    /// so nothing waits on a turn that will never end.
    pub fn abandon_turn(&mut self) {
        self.dismiss_failure();
        if self.turn != TurnState::Running {
            return;
        }
        self.seal_all();
        self.fold_council(None);
        self.advance_prefix();
        self.turn = TurnState::Idle;
        self.end_step();
    }

    /// Latest `thinking.delta` text. Empty text clears it.
    pub fn activity(&self) -> Option<&str> {
        self.activity.as_deref()
    }

    /// What the running turn is doing now, or nothing when no turn runs or no step is known.
    ///
    /// Advisors at work win: nothing else happens until they are done. Then the newest status
    /// line, then Hermes's activity text, then the latest running tool.
    /// After a tool completes the turn waits for the model until something streams; while a
    /// reply streams it is writing that reply.
    pub fn step(&self) -> Option<TurnStep> {
        if self.turn != TurnState::Running {
            return None;
        }
        if let Some(progress) = self.council().and_then(super::Council::waiting) {
            return Some(TurnStep::Advisors(progress.clone()));
        }
        if let Some(line) = &self.status_step {
            return Some(TurnStep::Status(line.clone()));
        }
        if let Some(text) = &self.activity {
            return Some(TurnStep::Activity(text.clone()));
        }
        if let Some(tool) = self.running_tools().last() {
            return Some(TurnStep::RunningTool(
                super::tool_view::tool_view(tool).title,
            ));
        }
        if self.after_tool {
            return Some(TurnStep::WaitingForModel);
        }
        self.assistant.is_some().then_some(TurnStep::WritingReply)
    }

    /// Running tool cells held by a question for the user, oldest first.
    ///
    /// A question is an open approval or clarify prompt of this session, or, when
    /// `masked_prompt_open`, a sudo, secret or vault prompt the application holds for it. Hermes
    /// names no tool call, so a clarify prompt, a masked prompt or an approval without a tool
    /// name holds every running tool. An approval that names a tool holds only running tools of
    /// that name, which may be none.
    pub fn tools_waiting_for_you(&self, masked_prompt_open: bool) -> Vec<CellId> {
        let mut every = masked_prompt_open;
        let mut named: Vec<&str> = Vec::new();
        for prompt in self
            .open_prompts()
            .filter(|prompt| prompt.state == PromptState::Open)
        {
            match self.prompt_tools.get(&prompt.key) {
                Some(name) => named.push(name),
                None => every = true,
            }
        }
        self.running_tools()
            .filter(|tool| every || named.contains(&tool.name.as_str()))
            .map(|tool| tool.id)
            .collect()
    }

    /// Running tool cells, oldest first. A running cell is never final.
    fn running_tools(&self) -> impl Iterator<Item = &ToolCell> {
        self.cells[self.final_prefix.min(self.cells.len())..]
            .iter()
            .filter_map(|cell| match cell {
                Cell::Tool(tool) if tool.status == ToolStatus::Running => Some(tool),
                _ => None,
            })
    }

    /// Remember the tool an open approval names, and forget prompts that are no longer open.
    pub(crate) fn note_prompt_tool(&mut self, key: PromptKey, name: &str) {
        self.prompt_tools.insert(key, name.to_owned());
        self.forget_settled_prompt_tools();
    }

    fn forget_settled_prompt_tools(&mut self) {
        let open: Vec<PromptKey> = self
            .open_prompts()
            .map(|prompt| prompt.key.clone())
            .collect();
        self.prompt_tools.retain(|key, _| open.contains(key));
    }

    /// Something streamed from the model: the turn no longer waits for it, and a status line
    /// no longer describes it.
    pub(crate) fn streamed(&mut self) {
        self.after_tool = false;
        self.status_step = None;
    }

    /// The turn ended or was given up: nothing names its step any more.
    pub(crate) fn end_step(&mut self) {
        self.turn_started_ms = None;
        self.activity = None;
        self.status_step = None;
        self.after_tool = false;
    }

    /// Latest status note, if one is set.
    pub fn status(&self) -> Option<&StatusNote> {
        self.status.as_ref()
    }

    /// The last 50 status notes that were recorded. A repeat of the latest is not stored.
    pub fn status_log(&self) -> &[StatusNote] {
        &self.status_log
    }

    /// Session notices, independent of transcript cells and status notes.
    pub fn notices(&self) -> &NoticeStore {
        &self.notices
    }

    /// Advance notice lifetimes using milliseconds from the caller's fixed origin.
    pub fn expire_notices(&mut self, now_ms: u64) {
        self.notices.expire(now_ms);
    }

    /// Earliest notice deadline using the caller's fixed time origin.
    pub fn next_notice_deadline(&self) -> Option<u64> {
        self.notices.next_deadline()
    }

    /// Merged usage.
    pub fn usage(&self) -> &Usage {
        &self.usage
    }

    /// What the session's last turn cost, and the receipts it is read from.
    #[must_use]
    pub fn turn_costs(&self) -> &super::TurnCosts {
        &self.turn_costs
    }

    /// What the session's last turn cost, to ask for a receipt and to hand one over.
    pub fn turn_costs_mut(&mut self) -> &mut super::TurnCosts {
        &mut self.turn_costs
    }

    /// Checklist, if a `todo.updated` or a snapshot `todo_state` has been seen.
    pub fn todo(&self) -> Option<&TodoState> {
        self.todo.as_ref()
    }

    /// Prompt cells in `Open` or `Answering`. Settled prompts are omitted.
    pub fn open_prompts(&self) -> impl Iterator<Item = &PromptCell> {
        self.cells.iter().filter_map(|cell| match cell {
            Cell::Prompt(prompt)
                if matches!(prompt.state, PromptState::Open | PromptState::Answering(_)) =>
            {
                Some(prompt)
            }
            _ => None,
        })
    }

    /// Epoch and last applied seq.
    pub fn cursor(&self) -> ReplayCursor {
        self.cursor.clone()
    }

    /// How many session events this state has applied. It moves for every event the reducer
    /// takes, with or without a `seq`, and stays put for a repeat, a replay gap or another
    /// session's event. Only change is meaningful: the count wraps.
    pub fn events_applied(&self) -> u64 {
        self.events_applied
    }

    /// Generation of the current or latest turn, from `message.start` or the snapshot.
    pub fn execution_generation(&self) -> Option<i64> {
        self.execution_generation
    }

    /// Snapshot `subscription_id`, when this state came from a snapshot.
    pub fn subscription_id(&self) -> Option<&str> {
        self.subscription_id.as_deref()
    }

    /// Set on `session.replay_gap` or an epoch change. The reducer emits no resume effect.
    pub fn needs_resume(&self) -> bool {
        self.needs_resume
    }

    /// True after `session.reclaimed` unloaded this session's in-memory worker.
    #[must_use]
    pub fn reclaimed(&self) -> bool {
        self.reclaimed
    }

    /// Stored session id from the snapshot or a `session.reclaimed` frame.
    #[must_use]
    pub fn stored_session_id(&self) -> Option<&str> {
        self.stored_session_id.as_deref()
    }

    /// Settle the active turn and any open prompts when Hermes reclaims this session.
    pub(crate) fn reclaim(&mut self, stored_session_id: Option<&str>) {
        if let Some(stored) = stored_session_id.map(str::trim).filter(|id| !id.is_empty()) {
            self.stored_session_id = Some(stored.to_owned());
        }
        if self.reclaimed {
            return;
        }
        self.reclaimed = true;
        self.dismiss_failure();
        self.observed_from_start = false;
        self.seal_all();
        self.fold_council(None);
        if self.turn == TurnState::Running {
            self.turn = TurnState::Idle;
        }
        self.end_step();
        self.drafting = None;
        self.interrupted = false;
        self.connection_card = None;
        self.queue.on_reclaimed();
        crate::queue::handed::stopped(self);
        self.submissions.clear();
        for cell in &mut self.cells {
            if let Cell::Prompt(prompt) = cell
                && matches!(prompt.state, PromptState::Open | PromptState::Answering(_))
            {
                prompt.state = PromptState::Settled(Settlement::Elsewhere);
                prompt.sealed = true;
                self.settled_order.push_back(prompt.key.clone());
            }
        }
        self.open_prompt_count = 0;
        self.notice(
            NoticeKind::System,
            "Hermes unloaded this idle session. Your history and draft are kept; send a message to resume it."
                .to_owned(),
            None,
        );
        self.advance_prefix();
    }

    /// Unknown event types noted on this connection, in the order first seen. At most 8.
    pub fn unknown_event_types(&self) -> &[String] {
        &self.unknown
    }

    /// Queued admissions ignored while building from a snapshot. Zero for [`Self::empty`].
    pub fn queued_admissions_ignored(&self) -> usize {
        self.queued_admissions_ignored
    }

    pub(crate) fn next_id(&self) -> CellId {
        // A Vec cannot hold more than isize::MAX cells, so this conversion always fits.
        CellId::new(
            u64::try_from(self.cells.len())
                .unwrap_or(u64::MAX)
                .saturating_add(self.removed_cells)
                .saturating_add(1),
        )
    }

    pub(crate) fn user(&mut self, text: String) {
        self.user_with_paste(text, None);
    }

    pub(crate) fn user_with_paste(
        &mut self,
        text: String,
        expanded_paste: Option<std::sync::Arc<str>>,
    ) {
        let id = self.next_id();
        self.times.note_prompt(id);
        self.cells.push(Cell::User(UserCell {
            id,
            text,
            expanded_paste,
        }));
    }

    /// Append one of Hermes's own command replies. The cell is final when it exists.
    pub(crate) fn hermes_command(&mut self, cell: HermesCommandCell) {
        self.cells.push(Cell::HermesCommand(cell));
    }

    pub(crate) fn notice(
        &mut self,
        kind: NoticeKind,
        text: String,
        detail: Option<serde_json::Value>,
    ) {
        self.cells.push(Cell::Notice(NoticeCell {
            id: self.next_id(),
            kind,
            text,
            detail,
            body: None,
            refusal: false,
        }));
    }

    /// The error notice that explains a safety refusal, tagged so gap recovery can pair it.
    pub(crate) fn refusal_notice(&mut self, text: String, detail: Option<serde_json::Value>) {
        self.cells.push(Cell::Notice(NoticeCell {
            id: self.next_id(),
            kind: NoticeKind::Error,
            text,
            detail,
            body: None,
            refusal: true,
        }));
    }

    /// A notice that stands for a turn Hermes wrote, keeping what it handed the agent.
    pub(crate) fn notice_with_body(
        &mut self,
        kind: NoticeKind,
        text: String,
        body: Option<String>,
    ) {
        self.cells.push(Cell::Notice(NoticeCell {
            id: self.next_id(),
            kind,
            text,
            detail: None,
            body,
            refusal: false,
        }));
    }

    pub(crate) fn seal_assistant(&mut self) {
        if let Some(index) = self.assistant.take()
            && let Cell::Assistant(cell) = &mut self.cells[index]
        {
            cell.sealed = true;
        }
    }

    pub(crate) fn seal_reasoning(&mut self) {
        if let Some(index) = self.reasoning.take()
            && let Cell::Reasoning(cell) = &mut self.cells[index]
        {
            cell.sealed = true;
        }
    }

    pub(crate) fn seal_all(&mut self) {
        self.seal_assistant();
        self.seal_reasoning();
        for cell in &mut self.cells[self.final_prefix..] {
            match cell {
                Cell::Tool(tool) if tool.status == ToolStatus::Running => {
                    tool.status = ToolStatus::Unfinished
                }
                Cell::Prompt(prompt)
                    if matches!(prompt.state, PromptState::Settled(Settlement::Answered(_))) =>
                {
                    prompt.sealed = true
                }
                _ => {}
            }
        }
    }

    pub(crate) fn advance_prefix(&mut self) {
        loop {
            // A waiting run stays out whole, even where its calls are already final.
            let run = if self.runs_wait() {
                self.open_run_len(self.final_prefix)
            } else {
                0
            };
            if self.run_waits(self.final_prefix, run) {
                return;
            }
            for _ in 0..run.max(1) {
                if !self
                    .cells
                    .get(self.final_prefix)
                    .is_some_and(Cell::is_final)
                {
                    return;
                }
                self.final_prefix += 1;
            }
        }
    }

    pub(crate) fn begin_turn(&mut self) {
        self.seal_read_run();
        self.dismiss_failure();
        self.times.reply_over();
        self.turn_id = None;
        self.suggestion = None;
        self.turn_started_ms = None;
        self.usage.last_turn_tokens = None;
        self.turn_costs.turn_started();
        self.observed_from_start = false;
        self.tool_events = 0;
        self.seal_all();
        self.turn_start = self.cells.len();
        self.resumed_running = false;
        self.turn = TurnState::Running;
        self.tools.clear();
        self.had_reasoning = false;
        self.interrupt_notice = false;
        self.status_step = None;
        self.after_tool = false;
        self.forget_settled_prompt_tools();
    }
}
