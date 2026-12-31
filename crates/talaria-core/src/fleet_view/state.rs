//! Overlay reducer: rows, cursor, filters, peek, reply, stop and answer focus. Pure; time arrives
//! in `Tick` inputs.

use std::collections::{HashMap, HashSet};

use super::detail::{last_active_age, quiet_mark, row_detail, title_or_untitled};
use crate::command_notice::CommandNotice;
use crate::directory::rows::{RowKey, format_age, next_age_change};
use crate::fleet::{
    FleetBackend, FleetRow, NeedId, NeedItem, NeedSlot, ParkedAnswer, ParkedCall, ProfileStatus,
    RowState, RunRow,
};
use crate::put_away::{self, Deed, Place, PutAway};
use crate::session::PromptKey;

/// The longest title a notice names before it is cut.
const TITLE_CHARS: usize = 40;

/// Where keys go while the overlay is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Focus {
    List,
    Filter,
    Reply,
    ConfirmStop,
    /// The question before a session is ended or archived.
    PutAway,
    Answer,
}

/// A key from the fleet key map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FleetAction {
    Up,
    Down,
    PageUp,
    PageDown,
    Top,
    Bottom,
    Open,
    OpenInPane,
    Peek,
    Reply,
    /// Hand the text of the reply line to the running turn.
    Steer,
    Stop,
    /// End the session: it leaves the fleet and stays in `/resume`.
    End,
    Archive,
    /// Take the conversation back that was archived last.
    Undo,
    Answer,
    Filter,
    ProfileNext,
    ProfilePrev,
    Close,
    /// Start a background session (the app opens the launch dialog).
    New,
    /// Start a background session in a new worktree.
    NewInWorktree,
    /// Review the row's session folder.
    Review,
}

/// How far a peek has got.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeekStatus {
    Opening,
    Open {
        has_open_prompt: bool,
        running: bool,
    },
    Failed {
        text: String,
    },
}

/// Which profile's rows are on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileFilter {
    All,
    One(String),
}

/// The result of one reply, fed back into the view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplyOutcome {
    /// Admission status `started`.
    Sent,
    /// Admission status `queued`.
    Queued,
    /// Admission status `terminal`.
    AlreadyRan,
    /// Admission status `unknown`.
    StateUnknown,
    /// The reply was taken as a voice stop.
    VoiceStopped,
    /// Hermes refused the call.
    Refused { reason: String },
    /// The attach failed, so nothing was sent.
    NotAttached { reason: String },
    /// The call may have been sent. `why` is `no reply` or `connection dropped`.
    Unknown { why: String },
}

/// The result of one stop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopOutcome {
    Stopping,
    NothingRunning,
    Refused { reason: String },
    NotAttached { reason: String },
    Unknown { why: String },
}

/// One input to [`update`].
#[derive(Clone, Debug, PartialEq)]
pub enum FleetViewInput {
    Snapshot {
        version: u64,
        rows: Vec<FleetRow>,
        queue: Vec<NeedItem>,
        profiles: Vec<(String, ProfileStatus)>,
        scope_note: Option<String>,
        link_note: Option<String>,
    },
    Action(FleetAction),
    Text(char),
    Paste(String),
    Backspace,
    Left,
    Right,
    Home,
    End,
    Enter,
    Escape,
    CtrlC,
    AnyOtherKey,
    Peek {
        key: RowKey,
        status: PeekStatus,
    },
    /// Sanitized terminal output supplied by an external owner.
    ExternalPeek {
        key: RowKey,
        text: String,
        has_open_prompt: bool,
        running: bool,
    },
    PeekClosed,
    ReplyDone {
        key: RowKey,
        outcome: ReplyOutcome,
    },
    StopDone {
        key: RowKey,
        outcome: StopOutcome,
    },
    /// What became of words for a running turn.
    Steer(Box<super::steer::SteerInput>),
    AnswerFocusEnded,
    /// A yes or a no, and what became of an end or an archive.
    PutAway(Box<put_away::Input>),
    Notice(String),
    /// A notice that is shown whole, however many rows it takes.
    Command(Box<CommandNotice>),
    Resize {
        cols: u16,
        rows: u16,
    },
    Tick {
        now: f64,
    },
}

/// What the application should do after an input. `Close` is last in its batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FleetViewEffect {
    OpenPeek(RowKey),
    ClosePeek,
    SendReply {
        key: RowKey,
        text: String,
    },
    ResendReply(RowKey),
    SendSteer {
        key: RowKey,
        text: String,
    },
    Stop(RowKey),
    Acknowledge(RowKey),
    Open(RowKey),
    OpenRun(String),
    AnswerParked(Box<ParkedCall>, ParkedAnswer),
    OpenInPane(RowKey),
    FocusAnswer,
    /// Open the review of this row's session folder.
    Review(RowKey),
    PutAway(Box<put_away::Order>),
    Close,
}

/// Read-only flags for one row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowFlags {
    pub reply_in_flight: bool,
    pub unconfirmed: bool,
    pub stop_in_flight: bool,
}

/// One visible group, in [`RowState`] order, with each row's detail text.
pub struct VisibleGroup<'a> {
    pub state: RowState,
    pub rows: Vec<(&'a FleetRow, String)>,
}

/// Progress through background requests, including the time the current one has waited.
pub struct TriageHeader<'a> {
    pub position: usize,
    pub total: usize,
    pub title: String,
    pub profile: &'a str,
    pub age: String,
}

#[derive(Clone, Debug)]
struct Request {
    id: NeedId,
    generation: Option<i64>,
    seq: u64,
}

impl Request {
    fn from_item(item: &NeedItem) -> Self {
        Self {
            id: item.id.clone(),
            generation: item.execution_generation,
            seq: item.seq,
        }
    }

    fn matches(&self, item: &NeedItem) -> bool {
        self.id == item.id && self.generation == item.execution_generation
    }

    // The registry preserves order when a placeholder gains a name or a detached
    // row loses its generation. Order can keep a skip, but can never authorize an answer.
    fn same_wait(&self, item: &NeedItem) -> bool {
        self.matches(item)
            || (self.id.key == item.id.key
                && self.seq == item.seq
                && (self.generation.is_none() || item.execution_generation.is_none())
                && (self.id.slot == item.id.slot
                    || self.id.slot == NeedSlot::Waiting
                    || item.id.slot == NeedSlot::Waiting))
    }
}

#[derive(Clone, Debug)]
struct TriagePass {
    current: Request,
    visited: Vec<Request>,
    sent: bool,
    // A new current request always gets a new pass, even on the same run.
    confirmation: Option<ParkedAnswer>,
}

#[derive(Clone, Debug, Default)]
struct Workflows {
    runs: Vec<RunRow>,
    next: Option<Vec<RunRow>>,
    // Keep publication in flight across skip, escape and restarting triage.
    sent: HashSet<ParkedCall>,
}

/// The overlay. Fields stay private; tests use the methods below.
#[derive(Clone, Debug)]
pub struct FleetViewState {
    rows: Vec<FleetRow>,
    workflows: Box<Workflows>,
    queue: Vec<NeedItem>,
    profiles: Vec<(String, ProfileStatus)>,
    scope_note: Option<String>,
    link_note: Option<String>,
    warning_count: u32,
    version: u64,
    seen_snapshot: bool,
    foreground: Option<RowKey>,
    now: f64,
    size: Option<(u16, u16)>,
    pub(super) focus: Focus,
    triage: Option<TriagePass>,
    cursor: Option<RowKey>,
    filter: String,
    profile_filter: ProfileFilter,
    pub(super) peek: Option<(RowKey, PeekStatus)>,
    external_peek: Option<(RowKey, String)>,
    pub(super) notice: Option<String>,
    /// The last notice that is shown whole. It counts while `notice` still says it.
    command: Option<Box<CommandNotice>>,
    /// The row the reply editor or the stop confirmation is for.
    pub(super) target: Option<RowKey>,
    pub(super) drafts: HashMap<RowKey, String>,
    pub(super) caret: usize,
    last_sent: HashMap<RowKey, String>,
    in_flight: HashSet<RowKey>,
    pub(super) unconfirmed: HashMap<RowKey, String>,
    stopping: HashSet<RowKey>,
    pub(super) steering: Box<super::steer::Steering>,
    put_away: Box<PutAway>,
    held_open_at: Option<RowKey>,
    titles: HashMap<RowKey, String>,
    pub(super) dirty: bool,
    drawn_version: u64,
}

impl FleetViewState {
    /// An overlay that has not seen a snapshot yet.
    #[must_use]
    pub fn new(foreground: Option<RowKey>, now: f64) -> Self {
        Self {
            rows: Vec::new(),
            workflows: Box::default(),
            queue: Vec::new(),
            profiles: Vec::new(),
            scope_note: None,
            link_note: None,
            warning_count: 0,
            version: 0,
            seen_snapshot: false,
            foreground,
            now,
            size: None,
            focus: Focus::List,
            triage: None,
            cursor: None,
            filter: String::new(),
            profile_filter: ProfileFilter::All,
            peek: None,
            external_peek: None,
            notice: None,
            command: None,
            target: None,
            drafts: HashMap::new(),
            caret: 0,
            last_sent: HashMap::new(),
            in_flight: HashSet::new(),
            unconfirmed: HashMap::new(),
            stopping: HashSet::new(),
            steering: Box::default(),
            put_away: Box::new(PutAway::new(Place::Fleet)),
            held_open_at: None,
            titles: HashMap::new(),
            dirty: true,
            drawn_version: 0,
        }
    }

    #[must_use]
    pub fn focus(&self) -> &Focus {
        &self.focus
    }

    /// The end or the archive that a person started here.
    #[must_use]
    pub fn put_away(&self) -> &PutAway {
        &self.put_away
    }

    /// The question in front and its number: before a stop, an end or an archive.
    #[must_use]
    pub fn question(&self) -> Option<(u64, String)> {
        let text = match self.focus {
            Focus::ConfirmStop => self.notice.clone()?,
            Focus::PutAway => self.put_away.question()?,
            _ => return None,
        };
        Some((self.put_away.asked(), text))
    }

    /// Stage the run rows for the next snapshot, subject to its version check.
    pub fn set_runs(&mut self, runs: Vec<RunRow>) {
        self.workflows.next = Some(runs);
    }

    /// Workflow rows follow session groups in both drawing and cursor order.
    pub fn visible_runs(&self) -> impl Iterator<Item = &RunRow> {
        let query = self.filter.to_lowercase();
        self.workflows.runs.iter().filter(move |run| {
            self.shows_profile(&run.profile)
                && (query.is_empty()
                    || [&run.name, &run.run_id, &run.profile, &run.status]
                        .iter()
                        .any(|field| field.to_lowercase().contains(&query)))
        })
    }

    fn run(&self, key: &RowKey) -> Option<&RunRow> {
        self.workflows
            .runs
            .iter()
            .find(|run| run.run_id == key.session_id && run.key() == *key)
    }

    pub fn selected_run(&self) -> Option<&RunRow> {
        self.run(self.cursor()?)
    }

    pub fn parked_call(&self) -> Option<&ParkedCall> {
        self.triage_request()?.parked()
    }

    pub fn parked_confirmation(&self) -> Option<ParkedAnswer> {
        self.triage.as_ref()?.confirmation
    }

    pub fn parked_answer_sent(&self) -> bool {
        self.parked_call()
            .is_some_and(|call| self.workflows.sent.contains(call))
    }

    pub fn parked_answer_failed(&mut self, call: &ParkedCall) {
        if self.workflows.sent.remove(call) && self.parked_call() == Some(call) {
            self.dirty = true;
        }
    }

    /// The current queue entry, including its row, slot and execution generation.
    pub fn triage_request(&self) -> Option<&NeedItem> {
        let pass = self.triage.as_ref()?;
        self.queue.iter().find(|item| pass.current.matches(item))
    }

    pub fn triage_header(&self) -> Option<TriageHeader<'_>> {
        let pass = self.triage.as_ref()?;
        let item = self.triage_request()?;
        let (title, profile, age) = if item.parked().is_some() {
            let run = self.run(&item.id.key)?;
            (run.name.clone(), run.profile.as_str(), "parked".into())
        } else {
            (
                self.title_of(&item.id.key),
                item.id.key.profile.as_str(),
                format_age(Some(item.since), self.now),
            )
        };
        Some(TriageHeader {
            position: pass.visited.len() + 1,
            total: pass.visited.len() + self.waiting(&pass.visited).count(),
            title,
            profile,
            age,
        })
    }

    pub fn triage_visited(&self, id: &NeedId) -> bool {
        self.triage.as_ref().is_some_and(|pass| {
            let item = self.queue.iter().find(|item| &item.id == id);
            pass.visited
                .iter()
                .any(|request| item.map_or(&request.id == id, |item| request.same_wait(item)))
        })
    }

    /// A status about some other prompt on the same row cannot identify this card.
    pub fn matches_triage_prompt(&self, key: &PromptKey) -> bool {
        self.triage_request().is_some_and(|item| {
            item.exact
                && item.id.key.session_id == key.session_id.as_str()
                && item.execution_generation == Some(key.execution_generation)
                && matches!(&item.id.slot, NeedSlot::Prompt(id) if id == &key.prompt_id)
        })
    }

    /// The card is usable only after the matching peek and until its first dispatch.
    pub fn triage_armed(&self) -> bool {
        self.triage.as_ref().is_some_and(|pass| !pass.sent)
            && self.triage_request().is_some_and(|item| {
                item.exact
                    && match &item.id.slot {
                        NeedSlot::Prompt(_) => item.execution_generation.is_some(),
                        // Live responders carry their own identities.
                        NeedSlot::Masked(_) | NeedSlot::External(_) => true,
                        NeedSlot::Waiting | NeedSlot::Connection(_) | NeedSlot::Parked(_) => false,
                    }
                    && self.peek().is_some_and(|(row, status)| {
                        row == &item.id.key
                            && matches!(
                                status,
                                PeekStatus::Open {
                                    has_open_prompt: true,
                                    ..
                                }
                            )
                    })
            })
    }

    pub fn mark_triage_answer_sent(&mut self) {
        if let Some(pass) = &mut self.triage {
            pass.sent = true;
        }
    }

    fn waiting<'a>(&'a self, visited: &'a [Request]) -> impl Iterator<Item = &'a NeedItem> {
        self.queue.iter().filter(|item| {
            !item.foreground
                && self.foreground.as_ref() != Some(&item.id.key)
                && match item.parked() {
                    Some(call) => {
                        item.exact
                            && self
                                .run(&item.id.key)
                                .is_some_and(|run| run.run_id == call.run_id)
                    }
                    None => self
                        .row(&item.id.key)
                        .is_some_and(|row| !row.foreground && !row.gone),
                }
                && !visited.iter().any(|old| old.same_wait(item))
        })
    }

    /// Begin with the oldest background request in the latest snapshot.
    pub fn start_triage(&mut self) -> Vec<FleetViewEffect> {
        self.take_triage();
        self.show_next(Vec::new(), None)
    }

    fn take_triage(&mut self) -> Option<TriagePass> {
        let pass = self.triage.take()?;
        // A parked card occupies the peek panel without attaching a session.
        if matches!(pass.current.id.slot, NeedSlot::Parked(_)) {
            self.peek = None;
        }
        Some(pass)
    }

    fn show_next(&mut self, visited: Vec<Request>, notice: Option<String>) -> Vec<FleetViewEffect> {
        let next = self
            .waiting(&visited)
            .min_by_key(|item| item.seq)
            .map(Request::from_item);
        self.focus = Focus::List;
        self.dirty = true;
        self.notice = notice;
        self.external_peek = None;
        let Some(current) = next else {
            self.notice = Some("Nothing in the background needs you.".into());
            return self.leave_triage();
        };
        let key = current.id.key.clone();
        self.triage = Some(TriagePass {
            current,
            visited,
            sent: false,
            confirmation: None,
        });
        // Do not reuse a status, even when two consecutive prompts share a row.
        let previous = self.peek.take();
        if self.parked_call().is_some() {
            self.select(key.clone());
            self.focus = Focus::Answer;
            self.peek = Some((
                key,
                PeekStatus::Open {
                    has_open_prompt: false,
                    running: false,
                },
            ));
            return previous
                .map(|_| FleetViewEffect::ClosePeek)
                .into_iter()
                .collect();
        }
        self.open_at(key)
    }

    fn advance_triage(&mut self, closed: bool) -> Vec<FleetViewEffect> {
        let Some(mut pass) = self.take_triage() else {
            return Vec::new();
        };
        let notice = (closed && !pass.sent)
            .then(|| "The previous request closed in the background.".to_owned());
        pass.visited.push(pass.current);
        self.show_next(pass.visited, notice)
    }

    fn leave_triage(&mut self) -> Vec<FleetViewEffect> {
        self.take_triage();
        self.focus = Focus::List;
        self.external_peek = None;
        self.dirty = true;
        self.peek
            .take()
            .map(|_| FleetViewEffect::ClosePeek)
            .into_iter()
            .collect()
    }

    /// Groups in [`RowState`] order with the filters applied; empty groups are omitted.
    #[must_use]
    pub fn visible(&self) -> Vec<VisibleGroup<'_>> {
        let mut groups: Vec<VisibleGroup<'_>> = Vec::new();
        for state in GROUP_ORDER {
            let rows: Vec<(&FleetRow, String)> = self
                .rows
                .iter()
                .filter(|row| row.state == state)
                .filter_map(|row| {
                    let detail = self.detail_of(row);
                    self.shows(row, &detail).then_some((row, detail))
                })
                .collect();
            if !rows.is_empty() {
                groups.push(VisibleGroup { state, rows });
            }
        }
        groups
    }

    #[must_use]
    pub fn cursor(&self) -> Option<&RowKey> {
        self.cursor.as_ref()
    }

    /// Whether this row still has an unsent draft.
    pub fn has_draft(&self, key: &RowKey) -> bool {
        self.drafts.get(key).is_some_and(|draft| !draft.is_empty())
    }

    /// Bind voice to the selected need or row at the start of capture.
    pub fn voice_target(&self) -> Option<crate::voice::target::RecordTarget> {
        let key = match self.focus {
            Focus::Answer => self.peek.as_ref().map(|(key, _)| key),
            Focus::Reply => self.target.as_ref(),
            _ => self.cursor.as_ref(),
        }?;
        let row = self.row(key)?;
        let need = if let Some(item) = self.triage_request() {
            if !self.triage_armed() || self.focus != Focus::Answer {
                return None;
            }
            Some(item.id.clone())
        } else if self.focus == Focus::Answer {
            let mut needs = self.queue.iter().filter(|item| item.id.key == *key);
            let first = needs.next().map(|item| item.id.clone());
            if row.backend() == FleetBackend::Hermes && needs.next().is_some() {
                return None;
            }
            first
        } else {
            None
        };
        Some(crate::voice::target::RecordTarget {
            key: key.clone(),
            backend: row.backend(),
            need,
        })
    }

    /// Save a voice transcript on its original row and open its editor if still selected.
    pub fn stage_voice(&mut self, key: &RowKey, text: &str) {
        let draft = self.drafts.entry(key.clone()).or_default();
        if !draft.is_empty() {
            draft.push(' ');
        }
        draft.push_str(text);
        if self.cursor.as_ref() == Some(key) && self.focus != Focus::PutAway {
            self.target = Some(key.clone());
            self.caret = draft.len();
            self.focus = Focus::Reply;
            self.refresh_reply_notice();
        } else {
            self.notice = Some("Voice transcript saved on its original row; not sent.".into());
        }
        self.dirty = true;
    }

    /// The text filter, as typed.
    #[must_use]
    pub fn filter_text(&self) -> &str {
        &self.filter
    }

    /// Which profile's rows are shown.
    #[must_use]
    pub fn profile_filter(&self) -> &ProfileFilter {
        &self.profile_filter
    }

    /// The note for a scope narrowed to one profile.
    #[must_use]
    pub fn scope_note(&self) -> Option<&str> {
        self.scope_note.as_deref()
    }

    /// Current warnings and errors in the foreground session.
    #[must_use]
    pub fn warning_count(&self) -> u32 {
        self.warning_count
    }

    /// Refresh the foreground session's warning count without replacing the snapshot.
    pub fn set_warning_count(&mut self, count: u32) {
        if self.warning_count != count {
            self.warning_count = count;
            self.dirty = true;
        }
    }

    /// The note about the fleet connection.
    #[must_use]
    pub fn link_note(&self) -> Option<&str> {
        self.link_note.as_deref()
    }

    /// Every profile with its listing status, in the order the snapshot gave.
    #[must_use]
    pub fn profiles(&self) -> &[(String, ProfileStatus)] {
        &self.profiles
    }

    /// How many rows the snapshot holds, before any filter.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// How many rows the snapshot holds in `state`, before any filter.
    #[must_use]
    pub fn state_count(&self, state: RowState) -> usize {
        self.rows.iter().filter(|row| row.state == state).count()
    }

    /// The time the last tick or snapshot carried, for ages.
    #[must_use]
    pub fn now(&self) -> f64 {
        self.now
    }

    /// When a visible working row's age will next change, even with no new gateway events.
    pub fn next_working_age(&self) -> Option<f64> {
        self.visible()
            .into_iter()
            .filter(|group| group.state == RowState::Working)
            .flat_map(|group| group.rows)
            .filter_map(|(row, _)| next_age_change(row.state_since, self.now))
            .min_by(f64::total_cmp)
    }

    /// Whether a snapshot has arrived yet.
    #[must_use]
    pub fn seen_snapshot(&self) -> bool {
        self.seen_snapshot
    }

    /// The row of the foreground session, when one is known.
    #[must_use]
    pub fn foreground(&self) -> Option<&RowKey> {
        self.foreground.as_ref()
    }

    /// The snapshot row for `key`, shown or filtered out.
    #[must_use]
    pub fn find_row(&self, key: &RowKey) -> Option<&FleetRow> {
        self.row(key)
    }

    #[must_use]
    pub fn peek(&self) -> Option<(&RowKey, &PeekStatus)> {
        self.peek.as_ref().map(|(key, status)| (key, status))
    }

    /// Visible output supplied by a terminal owner for the active peek.
    pub fn external_peek(&self) -> Option<&str> {
        let (key, text) = self.external_peek.as_ref()?;
        (self.peek.as_ref().is_some_and(|(active, _)| active == key)).then_some(text.as_str())
    }

    /// The notice line. In the reply editor without a newer notice it is the prompt line,
    /// `Reply to <title>: ` followed by the draft with line breaks drawn `↵`.
    #[must_use]
    pub fn notice(&self) -> Option<&str> {
        self.put_away
            .notice()
            .filter(|_| self.focus == Focus::List)
            .or(self.notice.as_deref())
    }

    /// The notice in front, when it is one that is shown whole.
    #[must_use]
    pub fn command_notice(&self) -> Option<&CommandNotice> {
        let command = self.command.as_deref()?;
        (self.notice()? == command.line()).then_some(command)
    }

    #[must_use]
    pub fn reply_line(&self) -> Option<(&RowKey, &str)> {
        let key = self.target.as_ref()?;
        if self.focus == Focus::Reply {
            return self
                .drafts
                .get(key)
                .map(|draft| (key, draft.as_str()))
                .or(Some((key, "")));
        }
        self.drafts.get(key).map(|draft| (key, draft.as_str()))
    }

    #[must_use]
    pub fn needs_redraw(&self) -> bool {
        self.dirty
    }

    pub fn take_frame(&mut self) {
        self.dirty = false;
        self.drawn_version = self.version;
    }

    #[must_use]
    pub fn row_flags(&self, key: &RowKey) -> RowFlags {
        RowFlags {
            reply_in_flight: self.in_flight.contains(key),
            unconfirmed: self.unconfirmed.contains_key(key),
            stop_in_flight: self.stopping.contains(key),
        }
    }

    /// Rows whose reply is in flight or unconfirmed: key, sanitized title, and `no reply` or
    /// `connection dropped`. A reply still in flight counts as `no reply`.
    #[must_use]
    pub fn unsettled_replies(&self) -> Vec<(RowKey, String, String)> {
        let mut keys: Vec<&RowKey> = self
            .in_flight
            .iter()
            .chain(self.unconfirmed.keys())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        keys.sort();
        keys.into_iter()
            .map(|key| {
                let why = if self.in_flight.contains(key) {
                    "no reply".to_owned()
                } else {
                    self.unconfirmed
                        .get(key)
                        .cloned()
                        .unwrap_or_else(|| "no reply".to_owned())
                };
                (key.clone(), self.title_of(key), why)
            })
            .collect()
    }

    /// Put the cursor on `key` and apply the same rules as Space.
    ///
    /// Before the first snapshot this holds the key and emits nothing. A key that is not in
    /// the snapshot sets the notice and emits nothing.
    pub fn open_at(&mut self, key: RowKey) -> Vec<FleetViewEffect> {
        if !self.seen_snapshot {
            self.held_open_at = Some(key);
            return Vec::new();
        }
        self.dirty = true;
        if !self.rows.iter().any(|row| row.key == key) {
            self.notice = Some(GONE_FROM_FLEET.to_owned());
            return Vec::new();
        }
        self.select(key.clone());
        if self.peek.as_ref().is_some_and(|(peeked, _)| *peeked == key) {
            return Vec::new();
        }
        self.open_peek(key)
    }

    fn select(&mut self, key: RowKey) {
        // Triage may select a row hidden by a filter.
        if !self.visible_keys().contains(&key) {
            self.filter.clear();
            self.profile_filter = ProfileFilter::All;
        }
        self.cursor = Some(key);
    }

    pub(super) fn row(&self, key: &RowKey) -> Option<&FleetRow> {
        self.rows.iter().find(|row| row.key == *key)
    }

    fn is_foreground(&self, key: &RowKey) -> bool {
        self.foreground.as_ref() == Some(key) || self.row(key).is_some_and(|row| row.foreground)
    }

    fn items_of(&self, key: &RowKey) -> Vec<&NeedItem> {
        let mut items: Vec<&NeedItem> = self
            .queue
            .iter()
            .filter(|item| item.id.key == *key)
            .collect();
        items.sort_by_key(|item| item.seq);
        items
    }

    fn detail_of(&self, row: &FleetRow) -> String {
        row_detail(row, &self.items_of(&row.key))
    }

    fn shows_profile(&self, name: &str) -> bool {
        match &self.profile_filter {
            ProfileFilter::All => true,
            ProfileFilter::One(profile) => name == profile,
        }
    }

    fn shows(&self, row: &FleetRow, detail: &str) -> bool {
        self.shows_profile(&row.key.profile) && super::detail::matches(row, detail, &self.filter)
    }

    fn visible_keys(&self) -> Vec<RowKey> {
        self.visible()
            .iter()
            .flat_map(|group| group.rows.iter().map(|(row, _)| row.key.clone()))
            .chain(self.visible_runs().map(RunRow::key))
            .collect()
    }

    /// The title a text names: `(untitled)` when empty, cut to 40 characters.
    pub(super) fn title_of(&self, key: &RowKey) -> String {
        let title = self
            .row(key)
            .map(title_or_untitled)
            .or_else(|| self.titles.get(key).cloned())
            .unwrap_or_else(|| "(untitled)".to_owned());
        cut(&title, TITLE_CHARS)
    }

    /// Every text of the visible rows that changes with the clock alone: a row's age, its quiet
    /// mark and the time since its last activity. A tick that changes one of them asks for a
    /// frame. The last of the three has a column only on a wide screen, and changes at most once
    /// a minute for a row.
    fn ages(&self, now: f64) -> Vec<(String, Option<String>, Option<String>)> {
        self.visible()
            .iter()
            .flat_map(|group| group.rows.iter())
            .map(|(row, _)| {
                (
                    format_age(Some(row.state_since), now),
                    quiet_mark(row, now),
                    last_active_age(row, now),
                )
            })
            .collect()
    }

    /// Keep the cursor on a visible row after the visible list changed.
    fn fix_cursor(&mut self, before: &[RowKey]) {
        let visible = self.visible_keys();
        if visible.is_empty() {
            self.cursor = None;
            return;
        }
        match &self.cursor {
            Some(cursor) if visible.contains(cursor) => {}
            Some(cursor) => {
                let index = before
                    .iter()
                    .position(|key| key == cursor)
                    .unwrap_or(usize::MAX)
                    .min(visible.len() - 1);
                self.cursor = Some(visible[index].clone());
            }
            None => self.cursor = Some(visible[0].clone()),
        }
    }

    fn open_peek(&mut self, key: RowKey) -> Vec<FleetViewEffect> {
        let finished = self
            .row(&key)
            .is_some_and(|row| matches!(row.state, RowState::Done | RowState::Failed));
        self.peek = Some((key.clone(), PeekStatus::Opening));
        let mut effects = vec![FleetViewEffect::OpenPeek(key.clone())];
        if finished {
            effects.push(FleetViewEffect::Acknowledge(key));
        }
        effects
    }

    /// `OpenPeek` for an action that needs the attachment, when the row is not peeked yet.
    fn ensure_peek(&mut self, key: &RowKey) -> Vec<FleetViewEffect> {
        if self.peek.as_ref().is_some_and(|(peeked, _)| peeked == key) {
            return Vec::new();
        }
        self.open_peek(key.clone())
    }

    pub(super) fn running(&self, key: &RowKey) -> bool {
        self.row(key)
            .is_some_and(|row| matches!(row.state, RowState::Working | RowState::NeedsYou))
    }

    fn reply_prompt(&self) -> Option<String> {
        let key = self.target.as_ref()?;
        let draft = self.drafts.get(key).map(String::as_str).unwrap_or_default();
        Some(format!(
            "Reply to {}: {}",
            self.title_of(key),
            draft.replace('\n', "\u{21b5}")
        ))
    }

    pub(super) fn refresh_reply_notice(&mut self) {
        self.notice = self.reply_prompt();
    }
}

const GROUP_ORDER: [RowState; 5] = [
    RowState::NeedsYou,
    RowState::Working,
    RowState::Failed,
    RowState::Done,
    RowState::Idle,
];

const GONE_FROM_FLEET: &str = "That session is no longer in the fleet.";
const NOTHING_TO_ANSWER: &str = "Nothing to answer in this session.";
const STOP_CANCELLED: &str = "Stop cancelled.";
const SENDING: &str = "Sending the last reply\u{2026}";

/// Cut to `limit` characters with an ellipsis.
fn cut(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(limit.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}

fn reply_text(title: &str, outcome: &ReplyOutcome) -> String {
    match outcome {
        ReplyOutcome::Sent => format!("Sent to \"{title}\"."),
        ReplyOutcome::Queued => {
            format!("Queued for \"{title}\": it runs after the current turn.")
        }
        ReplyOutcome::AlreadyRan => format!("Hermes had already run this reply in \"{title}\"."),
        ReplyOutcome::StateUnknown => {
            format!("Hermes accepted the reply for \"{title}\" but reports its state as unknown.")
        }
        ReplyOutcome::VoiceStopped => {
            "Hermes took this as a voice stop phrase; nothing was queued.".to_owned()
        }
        ReplyOutcome::Refused { reason } if reason == "queue_full" => {
            format!("\"{title}\" already has 32 queued prompts. Wait for some to run.")
        }
        ReplyOutcome::Refused { reason } => format!("Hermes refused the reply ({reason})."),
        ReplyOutcome::NotAttached { reason } => {
            format!("Did not send the reply: could not open \"{title}\" ({reason}).")
        }
        ReplyOutcome::Unknown { why } => format!(
            "The reply may not have been sent ({why}). Press r, then enter, to send it again; Hermes will not queue it twice."
        ),
    }
}

fn stop_text(title: &str, outcome: &StopOutcome) -> String {
    match outcome {
        StopOutcome::Stopping => format!("Stopping \"{title}\"\u{2026}"),
        StopOutcome::NothingRunning => format!("Nothing is running in \"{title}\"."),
        StopOutcome::Refused { reason } if reason == "stale_generation" => {
            "Hermes did not stop the turn (stale_generation). If it is still running, press x, then x again.".to_owned()
        }
        StopOutcome::Refused { reason } => format!("Hermes did not stop the turn ({reason})."),
        StopOutcome::NotAttached { reason } => {
            format!("Did not stop \"{title}\": could not open the session ({reason}).")
        }
        StopOutcome::Unknown { why } => format!(
            "The stop may not have reached Hermes ({why}). If the turn is still running, press x again."
        ),
    }
}

fn confirm_text(title: &str) -> String {
    format!(
        "Stop \"{title}\"? Its running turn and background subagents stop and its open approvals are denied; queued prompts still run. Press x again to stop, any other key to keep it running."
    )
}

/// Inputs that are keys the operator pressed, as opposed to results and snapshots.
fn is_key(input: &FleetViewInput) -> bool {
    matches!(
        input,
        FleetViewInput::Action(_)
            | FleetViewInput::Text(_)
            | FleetViewInput::Paste(_)
            | FleetViewInput::Backspace
            | FleetViewInput::Left
            | FleetViewInput::Right
            | FleetViewInput::Home
            | FleetViewInput::End
            | FleetViewInput::Enter
            | FleetViewInput::Escape
            | FleetViewInput::CtrlC
            | FleetViewInput::AnyOtherKey
    )
}

/// Apply one input. `page` is how many rows PageUp and PageDown move.
pub fn update(
    state: &mut FleetViewState,
    input: FleetViewInput,
    page: usize,
) -> Vec<FleetViewEffect> {
    if let FleetViewInput::PutAway(input) = input {
        state.dirty = true;
        return put_away_input(state, *input);
    }
    if is_key(&input) {
        state.dirty = true;
        if state.triage.is_some() && matches!(state.focus, Focus::List | Focus::Answer) {
            if state.parked_confirmation().is_some() {
                return parked_key(state, input);
            }
            return match input {
                FleetViewInput::Action(FleetAction::PageDown) => state.advance_triage(false),
                FleetViewInput::Escape | FleetViewInput::CtrlC => {
                    state.notice = None;
                    state.leave_triage()
                }
                _ if state.parked_call().is_some() => parked_key(state, input),
                _ => Vec::new(),
            };
        }
        return match state.focus {
            Focus::List => list_key(state, input, page),
            Focus::Filter => filter_key(state, input),
            Focus::Reply => reply_key(state, input),
            Focus::ConfirmStop => confirm_key(state, input),
            // Only a yes and a no count here, and they come in as such.
            Focus::PutAway => Vec::new(),
            Focus::Answer => answer_key(state, input),
        };
    }
    match input {
        FleetViewInput::Snapshot {
            version,
            rows,
            queue,
            profiles,
            scope_note,
            link_note,
        } => snapshot(state, version, rows, queue, profiles, scope_note, link_note),
        FleetViewInput::Peek { .. }
        | FleetViewInput::ExternalPeek { .. }
        | FleetViewInput::AnswerFocusEnded
            if state.parked_call().is_some() =>
        {
            Vec::new()
        }
        FleetViewInput::Peek { key, status } => {
            match &state.peek {
                Some((peeked, held)) if *peeked == key => {
                    if *held != status {
                        state.peek = Some((key, status));
                        state.dirty = true;
                    }
                    if state.focus == Focus::List && state.triage_armed() {
                        state.focus = Focus::Answer;
                        state.dirty = true;
                        return vec![FleetViewEffect::FocusAnswer];
                    }
                    if state.triage.is_some()
                        && state.focus == Focus::Answer
                        && matches!(
                            state.peek(),
                            Some((
                                _,
                                PeekStatus::Failed { .. }
                                    | PeekStatus::Open {
                                        has_open_prompt: false,
                                        ..
                                    }
                            ))
                        )
                    {
                        state.focus = Focus::List;
                        state.dirty = true;
                    }
                }
                Some(_) => {}
                // A peek the app reports without a Space of its own: the foreground row's.
                None => {
                    state.peek = Some((key, status));
                    state.dirty = true;
                }
            }
            Vec::new()
        }
        FleetViewInput::ExternalPeek {
            key,
            text,
            has_open_prompt,
            running,
        } => {
            if state
                .peek
                .as_ref()
                .is_some_and(|(active, _)| *active == key)
            {
                state.external_peek =
                    Some((key.clone(), crate::fleet::herdr::sanitize_visible(&text)));
                state.peek = Some((
                    key,
                    PeekStatus::Open {
                        has_open_prompt,
                        running,
                    },
                ));
                state.dirty = true;
            }
            Vec::new()
        }
        FleetViewInput::PeekClosed => {
            if state.triage.is_some() {
                return Vec::new();
            }
            state.external_peek = None;
            if state.peek.take().is_some() {
                state.dirty = true;
            }
            if state.focus == Focus::Answer {
                state.focus = Focus::List;
            }
            Vec::new()
        }
        FleetViewInput::ReplyDone { key, outcome } => {
            state.dirty = true;
            state.in_flight.remove(&key);
            match &outcome {
                ReplyOutcome::Refused { .. } | ReplyOutcome::NotAttached { .. } => {
                    if let Some(text) = state.last_sent.get(&key).cloned() {
                        state.drafts.insert(key.clone(), text);
                    }
                    if matches!(outcome, ReplyOutcome::Refused { .. }) {
                        state.unconfirmed.remove(&key);
                    }
                }
                ReplyOutcome::Unknown { why } => {
                    state.unconfirmed.insert(key.clone(), why.clone());
                }
                _ => {
                    state.unconfirmed.remove(&key);
                }
            }
            state.notice = Some(reply_text(&state.title_of(&key), &outcome));
            Vec::new()
        }
        FleetViewInput::StopDone { key, outcome } => {
            state.dirty = true;
            state.stopping.remove(&key);
            state.notice = Some(stop_text(&state.title_of(&key), &outcome));
            Vec::new()
        }
        FleetViewInput::Steer(input) => {
            state.dirty = true;
            super::steer::settle(state, *input);
            Vec::new()
        }
        FleetViewInput::AnswerFocusEnded => {
            if state.triage.is_some() && state.focus == Focus::Answer {
                return state.advance_triage(true);
            }
            if state.focus == Focus::Answer {
                state.focus = Focus::List;
                state.dirty = true;
            }
            Vec::new()
        }
        FleetViewInput::Notice(text) => {
            state.notice = Some(text);
            state.dirty = true;
            Vec::new()
        }
        FleetViewInput::Command(notice) => {
            state.notice = Some(notice.line());
            state.command = Some(notice);
            state.dirty = true;
            Vec::new()
        }
        FleetViewInput::Resize { cols, rows } => {
            if state.size != Some((cols, rows)) {
                state.size = Some((cols, rows));
                state.dirty = true;
            }
            Vec::new()
        }
        FleetViewInput::Tick { now } => {
            if state.ages(state.now) != state.ages(now)
                || state.triage_request().is_some_and(|item| {
                    item.parked().is_none()
                        && format_age(Some(item.since), state.now)
                            != format_age(Some(item.since), now)
                })
            {
                state.dirty = true;
            }
            state.now = now;
            Vec::new()
        }
        // Keys were handled above.
        _ => Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn snapshot(
    state: &mut FleetViewState,
    version: u64,
    rows: Vec<FleetRow>,
    queue: Vec<NeedItem>,
    profiles: Vec<(String, ProfileStatus)>,
    scope_note: Option<String>,
    link_note: Option<String>,
) -> Vec<FleetViewEffect> {
    let first = !state.seen_snapshot;
    let runs = state.workflows.next.take();
    if !first && version < state.version {
        return Vec::new();
    }
    state.seen_snapshot = true;
    let changed = first
        || state.rows != rows
        || state.queue != queue
        || state.profiles != profiles
        || state.scope_note != scope_note
        || state.link_note != link_note;
    let before = state.visible_keys();
    let answered = state.parked_answer_sent();
    if let Some(runs) = runs {
        state.dirty |= state.workflows.runs != runs;
        state.workflows.runs = runs;
    }
    state
        .workflows
        .sent
        .retain(|call| queue.iter().any(|item| item.parked() == Some(call)));
    for row in &rows {
        state.titles.insert(row.key.clone(), title_or_untitled(row));
    }
    state.version = version;
    state.rows = rows;
    state.queue = queue;
    state.profiles = profiles;
    state.scope_note = scope_note;
    state.link_note = link_note;
    if let ProfileFilter::One(profile) = &state.profile_filter
        && !state.profiles.iter().any(|(name, _)| name == profile)
    {
        state.profile_filter = ProfileFilter::All;
    }
    if changed && version != state.drawn_version {
        state.dirty = true;
    }
    let mut effects = Vec::new();
    state.fix_cursor(&before);
    if first && let Some(key) = state.held_open_at.take() {
        effects = state.open_at(key);
    }
    if let Some(pass) = &state.triage {
        let current = state
            .waiting(&pass.visited)
            .find(|item| pass.current.same_wait(item));
        match current {
            None => return state.advance_triage(!answered),
            Some(item) if !pass.current.matches(item) => {
                return state.show_next(pass.visited.clone(), None);
            }
            Some(item) if !item.exact => state.focus = Focus::List,
            Some(_) => {}
        }
    }
    effects
}

fn list_key(
    state: &mut FleetViewState,
    input: FleetViewInput,
    page: usize,
) -> Vec<FleetViewEffect> {
    if state.put_away.looks()
        && matches!(
            input,
            FleetViewInput::Enter | FleetViewInput::Action(FleetAction::Open)
        )
    {
        return Vec::new();
    }
    state.notice = None;
    match input {
        FleetViewInput::Action(
            FleetAction::Up
            | FleetAction::Down
            | FleetAction::PageUp
            | FleetAction::PageDown
            | FleetAction::Top
            | FleetAction::Bottom,
        ) => state.put_away.cursor_moved(),
        FleetViewInput::Action(FleetAction::End | FleetAction::Archive | FleetAction::Undo) => {}
        _ => state.put_away.other_key(),
    }
    let action = match input {
        FleetViewInput::Action(action) => action,
        FleetViewInput::Enter => FleetAction::Open,
        FleetViewInput::Escape => return escape_list(state),
        FleetViewInput::CtrlC => return close_all(state),
        _ => return Vec::new(),
    };
    if let Some(run) = state.selected_run() {
        match action {
            FleetAction::Open => return vec![FleetViewEffect::OpenRun(run.run_id.clone())],
            FleetAction::OpenInPane
            | FleetAction::Peek
            | FleetAction::Reply
            | FleetAction::Stop
            | FleetAction::Review => return Vec::new(),
            _ => {}
        }
    }
    // It is on its way out, and the notice says so.
    if state.put_away.works_on().is_some()
        && state.put_away.works_on() == state.cursor.as_ref()
        && matches!(
            action,
            FleetAction::Open
                | FleetAction::OpenInPane
                | FleetAction::Peek
                | FleetAction::Reply
                | FleetAction::Stop
        )
    {
        return Vec::new();
    }
    let visible = state.visible_keys();
    let at = state
        .cursor
        .as_ref()
        .and_then(|cursor| visible.iter().position(|key| key == cursor));
    let mut move_to = |index: usize| {
        if let Some(key) = visible.get(index) {
            state.cursor = Some(key.clone());
        }
    };
    let last = visible.len().saturating_sub(1);
    match action {
        FleetAction::Up => move_to(at.map_or(0, |at| at.saturating_sub(1))),
        FleetAction::Down => move_to(at.map_or(0, |at| (at + 1).min(last))),
        FleetAction::PageUp => move_to(at.map_or(0, |at| at.saturating_sub(page.max(1)))),
        FleetAction::PageDown => move_to(at.map_or(0, |at| (at + page.max(1)).min(last))),
        FleetAction::Top => move_to(0),
        FleetAction::Bottom => move_to(last),
        FleetAction::Close => return close_all(state),
        FleetAction::Filter => {
            state.focus = Focus::Filter;
        }
        FleetAction::ProfileNext | FleetAction::ProfilePrev => {
            cycle_profile(state, action == FleetAction::ProfileNext, &visible);
        }
        FleetAction::Peek => return peek_key(state),
        FleetAction::Open => return open_key(state),
        FleetAction::OpenInPane => {
            if let Some(key) = state.cursor.clone() {
                if state.is_foreground(&key) {
                    state.notice = Some("This session is already open in this pane.".to_owned());
                } else {
                    return vec![FleetViewEffect::OpenInPane(key)];
                }
            }
        }
        FleetAction::Reply => return reply_start(state),
        FleetAction::Stop => return stop_start(state),
        FleetAction::End => return put_away_start(state, Deed::End),
        FleetAction::Archive => return put_away_start(state, Deed::Archive),
        FleetAction::Undo => {
            let step = state.put_away.undo();
            return put_away_effects(step);
        }
        FleetAction::Answer => return answer_start(state),
        // The app opens the launch dialog; the overlay itself does nothing.
        FleetAction::New | FleetAction::NewInWorktree => {}
        // It belongs to the reply line.
        FleetAction::Steer => {}
        // The app finds the row's folder and opens the review over the list.
        FleetAction::Review => {
            return state
                .cursor
                .clone()
                .map(FleetViewEffect::Review)
                .into_iter()
                .collect();
        }
    }
    Vec::new()
}

fn escape_list(state: &mut FleetViewState) -> Vec<FleetViewEffect> {
    if !state.filter.is_empty() {
        let before = state.visible_keys();
        state.filter.clear();
        state.fix_cursor(&before);
        return Vec::new();
    }
    if state.peek.take().is_some() {
        return vec![FleetViewEffect::ClosePeek];
    }
    vec![FleetViewEffect::Close]
}

fn close_all(state: &mut FleetViewState) -> Vec<FleetViewEffect> {
    let mut effects = Vec::new();
    if state.peek.take().is_some() {
        effects.push(FleetViewEffect::ClosePeek);
    }
    effects.push(FleetViewEffect::Close);
    effects
}

fn cycle_profile(state: &mut FleetViewState, forward: bool, before: &[RowKey]) {
    let names: Vec<String> = state
        .profiles
        .iter()
        .map(|(name, _)| name.clone())
        .collect();
    // All, then each profile, then All again.
    let position = match &state.profile_filter {
        ProfileFilter::All => 0,
        ProfileFilter::One(profile) => names
            .iter()
            .position(|name| name == profile)
            .map_or(0, |index| index + 1),
    };
    let count = names.len() + 1;
    let next = if forward {
        (position + 1) % count
    } else {
        (position + count - 1) % count
    };
    state.profile_filter = if next == 0 {
        ProfileFilter::All
    } else {
        ProfileFilter::One(names[next - 1].clone())
    };
    state.fix_cursor(before);
}

fn peek_key(state: &mut FleetViewState) -> Vec<FleetViewEffect> {
    let Some(key) = state.cursor.clone() else {
        return Vec::new();
    };
    if state
        .peek
        .as_ref()
        .is_some_and(|(peeked, _)| *peeked == key)
    {
        state.peek = None;
        return vec![FleetViewEffect::ClosePeek];
    }
    state.open_peek(key)
}

fn open_key(state: &mut FleetViewState) -> Vec<FleetViewEffect> {
    let Some(key) = state.cursor.clone() else {
        return Vec::new();
    };
    let finished = state
        .row(&key)
        .is_some_and(|row| matches!(row.state, RowState::Done | RowState::Failed));
    let mut effects = Vec::new();
    if finished {
        effects.push(FleetViewEffect::Acknowledge(key.clone()));
    }
    effects.push(FleetViewEffect::Open(key));
    effects
}

fn reply_start(state: &mut FleetViewState) -> Vec<FleetViewEffect> {
    let Some(key) = state.cursor.clone() else {
        return Vec::new();
    };
    if state.row(&key).is_some_and(|row| {
        row.backend() == FleetBackend::Acp
            && matches!(row.state, RowState::Working | RowState::NeedsYou)
    }) {
        state.notice = Some("The agent is already working.".into());
        return Vec::new();
    }
    if state.in_flight.contains(&key) {
        state.notice = Some(SENDING.to_owned());
        return Vec::new();
    }
    let effects = state.ensure_peek(&key);
    state.caret = state.drafts.get(&key).map_or(0, String::len);
    state.steering.opened(&key);
    state.target = Some(key);
    state.focus = Focus::Reply;
    state.refresh_reply_notice();
    effects
}

fn reply_key(state: &mut FleetViewState, input: FleetViewInput) -> Vec<FleetViewEffect> {
    let Some(key) = state.target.clone() else {
        state.focus = Focus::List;
        return Vec::new();
    };
    if input == FleetViewInput::Action(FleetAction::Steer) {
        return super::steer::press(state, key);
    }
    let mut draft = state.drafts.remove(&key).unwrap_or_default();
    let mut caret = state.caret.min(draft.len());
    let mut effects = Vec::new();
    let mut keep_editing = true;
    match input {
        FleetViewInput::Text(c) => {
            draft.insert(caret, c);
            caret += c.len_utf8();
        }
        FleetViewInput::Paste(text) => {
            draft.insert_str(caret, &text);
            caret += text.len();
        }
        FleetViewInput::Backspace => {
            if let Some((at, _)) = draft[..caret].char_indices().next_back() {
                draft.remove(at);
                caret = at;
            }
        }
        FleetViewInput::Left => {
            caret = draft[..caret]
                .char_indices()
                .next_back()
                .map_or(0, |(at, _)| at);
        }
        FleetViewInput::Right => {
            caret = draft[caret..]
                .chars()
                .next()
                .map_or(caret, |c| caret + c.len_utf8());
        }
        FleetViewInput::Home => caret = 0,
        FleetViewInput::End => caret = draft.len(),
        FleetViewInput::Escape | FleetViewInput::CtrlC => {
            keep_editing = false;
            state.notice = None;
        }
        FleetViewInput::Enter => {
            let blank = draft.trim().is_empty();
            match (blank, state.unconfirmed.contains_key(&key)) {
                (true, false) => {}
                (true, true) => {
                    state.in_flight.insert(key.clone());
                    effects.push(FleetViewEffect::ResendReply(key.clone()));
                    draft.clear();
                    keep_editing = false;
                    state.notice = None;
                }
                (false, true) => {
                    keep_editing = false;
                    state.notice = Some(format!(
                        "The last reply to \"{}\" may not have been sent. Clear this line and press enter to resend it.",
                        state.title_of(&key)
                    ));
                }
                (false, false) => {
                    state.in_flight.insert(key.clone());
                    state.last_sent.insert(key.clone(), draft.clone());
                    effects.push(FleetViewEffect::SendReply {
                        key: key.clone(),
                        text: std::mem::take(&mut draft),
                    });
                    keep_editing = false;
                    state.notice = None;
                }
            }
        }
        // Actions and other keys do nothing while the editor has the keys.
        _ => {}
    }
    state.steering.edited(&key, draft.is_empty());
    if !draft.is_empty() {
        state.drafts.insert(key.clone(), draft);
    }
    state.caret = caret;
    if keep_editing {
        state.refresh_reply_notice();
    } else {
        state.focus = Focus::List;
    }
    effects
}

fn filter_key(state: &mut FleetViewState, input: FleetViewInput) -> Vec<FleetViewEffect> {
    let before = state.visible_keys();
    match input {
        FleetViewInput::Text(c) if !c.is_control() => state.filter.push(c),
        FleetViewInput::Paste(text) => {
            state
                .filter
                .extend(text.chars().filter(|c| !c.is_control()));
        }
        FleetViewInput::Backspace => {
            state.filter.pop();
        }
        FleetViewInput::Enter => state.focus = Focus::List,
        FleetViewInput::Escape | FleetViewInput::CtrlC => {
            state.filter.clear();
            state.focus = Focus::List;
        }
        _ => {}
    }
    state.fix_cursor(&before);
    if state.visible_keys().is_empty() && !state.filter.is_empty() && !state.rows.is_empty() {
        state.notice = Some(format!("No sessions match \"{}\".", state.filter));
    } else if state.focus == Focus::Filter
        || state
            .notice
            .as_deref()
            .is_some_and(|text| text.starts_with("No sessions match"))
    {
        state.notice = None;
    }
    Vec::new()
}

fn stop_start(state: &mut FleetViewState) -> Vec<FleetViewEffect> {
    let Some(key) = state.cursor.clone() else {
        return Vec::new();
    };
    let title = state.title_of(&key);
    if state.stopping.contains(&key) {
        state.notice = Some(stop_text(&title, &StopOutcome::Stopping));
        return Vec::new();
    }
    if !state.running(&key) {
        state.notice = Some(stop_text(&title, &StopOutcome::NothingRunning));
        return Vec::new();
    }
    let external = state
        .row(&key)
        .is_some_and(|row| row.backend() == FleetBackend::Acp);
    state.target = Some(key);
    state.focus = Focus::ConfirmStop;
    state.put_away.count_question();
    state.notice = Some(if external {
        format!(
            "Stop \"{title}\"? Open permissions will be cancelled. Press x again to stop, any other key to keep it running."
        )
    } else {
        confirm_text(&title)
    });
    Vec::new()
}

fn put_away_start(state: &mut FleetViewState, deed: Deed) -> Vec<FleetViewEffect> {
    let Some(key) = state.cursor.clone() else {
        return Vec::new();
    };
    let done = if deed == Deed::End {
        "ended"
    } else {
        "archived"
    };
    if state.selected_run().is_some() {
        state.put_away.other_key();
        state.notice = Some(format!(
            "This is a workflow run and no session, so it cannot be {done} here."
        ));
        return Vec::new();
    }
    let Some(row) = state.row(&key) else {
        return Vec::new();
    };
    if row.backend() != FleetBackend::Hermes {
        let title = state.title_of(&key);
        state.put_away.other_key();
        state.notice = Some(format!(
            "Hermes does not run \"{title}\", so it cannot be {done} here. Stop works on it as before."
        ));
        return Vec::new();
    }
    let title = row.title.clone();
    let is_in_front = state.is_foreground(&key);
    let step = state.put_away.start(deed, key, &title, is_in_front);
    put_away_effects(step)
}

fn put_away_input(state: &mut FleetViewState, input: put_away::Input) -> Vec<FleetViewEffect> {
    let step = match input {
        put_away::Input::Yes => {
            let step = state.put_away.yes();
            // A peek holds the session open. The application closes it before it asks Hermes.
            if state.put_away.works_on().is_some()
                && state.put_away.works_on() == state.peek.as_ref().map(|(key, _)| key)
            {
                state.peek = None;
                state.external_peek = None;
            }
            step
        }
        put_away::Input::No => {
            state.put_away.no();
            put_away::Step::default()
        }
        put_away::Input::Sent(op) => {
            state.put_away.awaits(op);
            return Vec::new();
        }
        put_away::Input::Answered { op, outcome } => {
            let step = state.put_away.answer(op, outcome).unwrap_or_default();
            // The person went on to something else, so this is no moment for a question.
            if state.put_away.asks() && (state.focus != Focus::List || state.triage.is_some()) {
                state.put_away.no();
                state.put_away.other_key();
            }
            step
        }
    };
    if state.put_away.asks() {
        state.focus = Focus::PutAway;
    } else if state.focus == Focus::PutAway {
        state.focus = Focus::List;
    }
    put_away_effects(step)
}

fn put_away_effects(step: put_away::Step) -> Vec<FleetViewEffect> {
    step.order
        .map(|order| FleetViewEffect::PutAway(Box::new(order)))
        .into_iter()
        .collect()
}

fn confirm_key(state: &mut FleetViewState, input: FleetViewInput) -> Vec<FleetViewEffect> {
    state.focus = Focus::List;
    let Some(key) = state.target.clone() else {
        return Vec::new();
    };
    if input != FleetViewInput::Action(FleetAction::Stop) {
        state.notice = Some(STOP_CANCELLED.to_owned());
        return Vec::new();
    }
    let title = state.title_of(&key);
    // The turn may have ended between the two presses.
    if !state.running(&key) {
        state.notice = Some(stop_text(&title, &StopOutcome::NothingRunning));
        return Vec::new();
    }
    let mut effects = state.ensure_peek(&key);
    effects.push(FleetViewEffect::Stop(key.clone()));
    state.stopping.insert(key);
    state.notice = Some(stop_text(&title, &StopOutcome::Stopping));
    effects
}

fn answer_start(state: &mut FleetViewState) -> Vec<FleetViewEffect> {
    let card = match &state.peek {
        Some((
            key,
            PeekStatus::Open {
                has_open_prompt: true,
                ..
            },
        )) => Some(key.clone()),
        _ => None,
    };
    let Some(key) = card else {
        if state.waiting(&[]).next().is_some() {
            return state.start_triage();
        }
        state.notice = Some(NOTHING_TO_ANSWER.to_owned());
        return Vec::new();
    };
    if state.is_foreground(&key) {
        // The foreground card takes the keys once the overlay is gone.
        return vec![FleetViewEffect::Close];
    }
    state.focus = Focus::Answer;
    vec![FleetViewEffect::FocusAnswer]
}

fn parked_key(state: &mut FleetViewState, input: FleetViewInput) -> Vec<FleetViewEffect> {
    let Some(pass) = &mut state.triage else {
        return Vec::new();
    };
    let NeedSlot::Parked(call) = &pass.current.id.slot else {
        return Vec::new();
    };
    if state.workflows.sent.contains(call.as_ref()) {
        return Vec::new();
    }
    let answer = match (pass.confirmation.take(), input) {
        (Some(answer), FleetViewInput::Text('y')) => answer,
        // It ends the swarm for good, and not only one agent of it.
        (None, FleetViewInput::Text('f')) if call.swarm => {
            pass.confirmation = Some(ParkedAnswer::Fail);
            return Vec::new();
        }
        (None, FleetViewInput::Text('c')) if call.accept.is_some() => {
            pass.confirmation = Some(ParkedAnswer::Accept);
            return Vec::new();
        }
        (None, FleetViewInput::Text('f')) => ParkedAnswer::Fail,
        (None, FleetViewInput::Text('u')) if call.stopped => ParkedAnswer::UseReply,
        (None, FleetViewInput::Text('r')) => {
            pass.confirmation = Some(ParkedAnswer::Rerun);
            return Vec::new();
        }
        (None, FleetViewInput::Text('a')) => {
            pass.confirmation = Some(ParkedAnswer::Abort);
            return Vec::new();
        }
        _ => return Vec::new(),
    };
    state.workflows.sent.insert(call.as_ref().clone());
    vec![FleetViewEffect::AnswerParked(call.clone(), answer)]
}

fn answer_key(state: &mut FleetViewState, input: FleetViewInput) -> Vec<FleetViewEffect> {
    if matches!(input, FleetViewInput::Escape | FleetViewInput::CtrlC) {
        state.focus = Focus::List;
    }
    Vec::new()
}
