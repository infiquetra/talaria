//! The gateway's queue, as this session sees it.
//!
//! Prompts that wait, words for a turn that runs, and the keys and notices for both. Nothing here
//! talks to the gateway: calls leave as effects and their results come back as events.

pub(crate) mod flow;
pub(crate) mod handed;
mod intents;
pub mod notices;
pub mod reorder;
mod skills;
pub mod taken;
pub mod waiting;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use hermes_contract::canonical_events::SessionInfoFrame;
use hermes_contract::schemas::{
    CanonicalPendingAdmission, CanonicalPendingAdmissionControlsItem, Status,
};
use hermes_contract::word::Word;

use crate::session::{Effect, SessionState};

pub use flow::{SteerDisposition, steer_disposition};
pub use handed::{HandedOver, carry as carry_handed_over, hand_over, handed_over};

/// One admission id from the gateway.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct AdmissionId(pub String);

/// One client-chosen submission id.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct SubmissionId(pub String);

/// Status of one pending row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RowStatus {
    /// Waiting to run.
    Queued,
    /// Claimed by a turn.
    Started,
    /// Lost across a gateway restart.
    Unknown,
    /// Over. It is no longer in the queue.
    Terminal,
    /// A word this client does not know. The row stays in sight with the word.
    Other(Word),
}

impl RowStatus {
    /// Whether the row waits, as far as this client can tell. A word it does not know says nothing
    /// about an end, so such a row counts until Hermes takes it from the list.
    fn waits(&self) -> bool {
        match self {
            Self::Queued | Self::Unknown | Self::Other(_) => true,
            Self::Started | Self::Terminal => false,
        }
    }
}

/// Which actions the gateway offers for a row. Absent, null, or empty means neither.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Controls {
    /// The row can be steered.
    pub steer: bool,
    /// The row can be replaced.
    pub replace: bool,
}

/// One row from a snapshot or a queue fanout.
#[derive(Clone, Debug, PartialEq)]
pub struct QueuedRow {
    /// Gateway admission id.
    pub admission_id: AdmissionId,
    /// Submitter's submission id.
    pub input_id: SubmissionId,
    /// Prompt text.
    pub text: String,
    /// Row status.
    pub status: RowStatus,
    /// Outcome word, when the row has one.
    pub outcome: Option<String>,
    /// Offered actions.
    pub controls: Controls,
    /// True when this row is a steer into the running turn.
    pub steering: bool,
    /// Sort key. Lower comes first.
    pub sequence: i64,
    /// Generation stored on the row. Null when the gateway sent null.
    pub execution_generation: Option<i64>,
    /// The display kind of a row nobody typed: a result Hermes queued for the agent, or a prompt
    /// its sender keeps out of the conversation. `None` for a typed prompt.
    pub display_kind: Option<&'static str>,
}

/// A row as the screen shows it: a routed prompt shows what the person typed.
fn shown_row(row: &QueuedRow) -> QueuedRow {
    QueuedRow {
        text: crate::hivecode::shown_text(&row.text).to_owned(),
        ..row.clone()
    }
}

/// Who sent each row, as the program named itself. A row of an automation has its own mark.
fn senders(pending: &[CanonicalPendingAdmission]) -> BTreeMap<AdmissionId, String> {
    pending
        .iter()
        .filter(|row| row.automation != Some(true) && row.display_kind.is_none())
        .filter_map(|row| {
            let name = row.client.as_ref()?.name.trim();
            (!name.is_empty()).then(|| (AdmissionId(row.admission_id.clone()), name.to_owned()))
        })
        .collect()
}

/// How long to wait for a fanout after a lost queue reply.
pub const RECONCILE_WAIT: Duration = Duration::from_secs(5);

const MINUTE_MS: u64 = 60_000;

/// Whole minutes this Talaria process has observed a row waiting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WaitingAge {
    /// Elapsed whole minutes.
    pub minutes: u64,
    /// The row was already waiting in its first snapshot.
    pub minimum: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct WaitingSince {
    // A snapshot is decoded before the application supplies its observation time.
    first_seen_ms: Option<u64>,
    minimum: bool,
}

/// One of this client's submits whose user cell is not drawn yet.
#[derive(Clone, Debug, PartialEq)]
pub struct LedgerEntry {
    /// Submitted text.
    pub text: String,
    /// Admission id from the receipt, once it arrives.
    pub admission_id: Option<AdmissionId>,
    /// Attachment objects to resend with an identical retry. Empty until submits carry them.
    pub attachments: Vec<serde_json::Value>,
    /// True when the idle rule already drew the cell at submit time.
    pub cell_drawn: bool,
    /// True while a lost submit is waiting for a fanout or the reconcile deadline.
    pub awaiting_reconcile: bool,
    /// True after the one allowed retry.
    pub retried: bool,
}

/// The one outstanding row call of a session. A submit is not stored here.
#[derive(Clone, Debug, PartialEq)]
pub struct InFlight {
    /// The call that is waiting.
    pub action: QueueAction,
    /// Row the call named. None for typed steer.
    pub admission_id: Option<AdmissionId>,
    /// Id sent with a replace.
    pub submission_id: Option<SubmissionId>,
    /// Text sent, so a retry can repeat it.
    pub params_text: Option<String>,
    /// True after the one allowed retry.
    pub retried: bool,
    /// True after a lost reply, until a fanout or the deadline.
    pub awaiting_reconcile: bool,
}

/// What the session knows about the gateway queue.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QueueState {
    /// Rows, sorted by sequence once a frame has been applied.
    pub rows: Vec<QueuedRow>,
    /// Highest authority epoch and, within it, the highest execution generation.
    pub generation_fence: Option<(i64, i64)>,
    /// Replay epoch and the last applied sequence of a queue frame.
    pub seq_fence: Option<(String, u64)>,
    /// Selected admission, when selection mode is open.
    pub selection: Option<AdmissionId>,
    /// Open edit, when one is open.
    pub edit: Option<EditState>,
    /// Move or send-now plan in progress.
    pub plan: Option<MovePlan>,
    /// The one outstanding row call.
    pub in_flight: Option<InFlight>,
    /// This client's submits whose cells are not drawn yet.
    pub ledger: BTreeMap<SubmissionId, LedgerEntry>,
    /// Old admission id to the id that replaced it.
    pub id_map: BTreeMap<AdmissionId, AdmissionId>,
    /// Admissions seen queued, or returned by a receipt.
    pub known: BTreeSet<AdmissionId>,
    /// Admissions whose user cell already exists.
    pub drawn: BTreeSet<AdmissionId>,
    /// Rows already reported as started, so a repeat is not reported again.
    pub(crate) started_seen: BTreeSet<AdmissionId>,
    /// Admission to the id of the session's own waiting submit it belongs to.
    pub(crate) fifo_of: BTreeMap<AdmissionId, String>,
    /// The running turn's typed start while no row or receipt has named its admission, and the
    /// unnamed waiting submit that start was given to, if any. Its started row settles it.
    pub(crate) unmatched_start: Option<(AdmissionId, Option<SubmissionId>)>,
    /// Draft submits with the generation and authority epoch they intended to interrupt.
    pub(crate) send_now_drafts: BTreeMap<SubmissionId, (i64, Option<i64>)>,
    /// Target of a finished plan whose final order still has to be checked.
    pub(crate) verify: Option<Vec<AdmissionId>>,
    /// Text the person should get back, oldest first, until taken.
    pub(crate) returned: Vec<String>,
    /// True when a prompt that carried the whole workflow skill left without starting, until
    /// taken.
    pub(crate) skill_dropped: bool,
    /// True when a routed prompt that named the session model left without starting, until
    /// taken.
    pub(crate) model_dropped: bool,
    /// True once an unreadable queue frame has been noted for this session.
    pub(crate) decode_noted: bool,
    /// Counter for submission ids minted without an [`IdSource`].
    pub(crate) minted: u64,
    /// Steering rows whose steer the transcript already shows.
    pub(crate) steer_noted: BTreeSet<AdmissionId>,
    /// True when the gateway has held queued admissions until `prompt.resume_queue`.
    pub(crate) held: bool,
    /// Words handed over to the running turn, until the agent has read them.
    pub handed: Box<HandedOver>,
    /// Prompts that load a skill, until the transcript has said so.
    pub(crate) skills: Box<skills::SkillPrompts>,
    /// Prompts that wait for the text of their skills before they are sent.
    preparing: usize,
    waiting_since: BTreeMap<AdmissionId, WaitingSince>,
    /// The program that sent a row, by the name it gave itself.
    sent_by: BTreeMap<AdmissionId, String>,
    now_ms: u64,
}

impl QueueState {
    /// Retire pending submission retries, in-flight row operations, and local selection/edit
    /// state when Hermes reclaims this session's worker.
    pub(crate) fn on_reclaimed(&mut self) {
        self.selection = None;
        self.edit = None;
        self.plan = None;
        self.in_flight = None;
        for entry in self.ledger.values_mut() {
            entry.awaiting_reconcile = false;
            entry.retried = true;
        }
    }

    /// Supply elapsed application time. Returns true only when a displayed age changes.
    pub fn observe_time(&mut self, now_ms: u64) -> bool {
        let mut changed = false;
        for since in self.waiting_since.values_mut() {
            let first = *since.first_seen_ms.get_or_insert(now_ms);
            changed |= self.now_ms.saturating_sub(first) / MINUTE_MS
                != now_ms.saturating_sub(first) / MINUTE_MS;
        }
        self.now_ms = now_ms;
        changed
    }

    /// Keep observations for admissions still waiting in a rebuilt session snapshot.
    pub fn carry_waiting_from(&mut self, old: &Self) {
        for (id, since) in &mut self.waiting_since {
            if let Some(previous) = old.waiting_since.get(id) {
                *since = previous.clone();
            }
        }
        self.now_ms = old.now_ms;
    }

    /// Next elapsed application millisecond at which a waiting age changes.
    #[must_use]
    pub fn next_waiting_tick(&self, now_ms: u64) -> Option<u64> {
        self.waiting_since
            .values()
            .filter_map(|since| {
                let first = since.first_seen_ms?;
                let minutes = now_ms.saturating_sub(first) / MINUTE_MS;
                first.checked_add(minutes.checked_add(1)?.checked_mul(MINUTE_MS)?)
            })
            .min()
    }

    fn sync_waiting(&mut self, snapshot: bool) {
        self.waiting_since.retain(|id, _| {
            self.rows.iter().any(|row| {
                row.admission_id == *id && row.status == RowStatus::Queued && !row.steering
            })
        });
        for row in &self.rows {
            if row.status == RowStatus::Queued && !row.steering {
                self.waiting_since
                    .entry(row.admission_id.clone())
                    .or_insert(WaitingSince {
                        first_seen_ms: (!snapshot).then_some(self.now_ms),
                        minimum: snapshot,
                    });
            }
        }
    }

    fn waiting_ages(&self) -> BTreeMap<AdmissionId, WaitingAge> {
        self.waiting_since
            .iter()
            .filter_map(|(id, since)| {
                let minutes = self.now_ms.saturating_sub(since.first_seen_ms?) / MINUTE_MS;
                (minutes > 0).then_some((
                    id.clone(),
                    WaitingAge {
                        minutes,
                        minimum: since.minimum,
                    },
                ))
            })
            .collect()
    }

    /// Replace the rows from a snapshot and set both fences.
    ///
    /// Issue 232. Queue and steer.
    pub fn apply_snapshot(
        &mut self,
        pending: &[CanonicalPendingAdmission],
        authority_epoch: i64,
        execution_generation: i64,
        replay_epoch: &str,
        last_sequence: u64,
    ) {
        self.rows = sorted_rows(pending);
        self.sent_by = senders(pending);
        self.sync_waiting(true);
        self.generation_fence = Some((authority_epoch, execution_generation));
        self.seq_fence = Some((replay_epoch.to_string(), last_sequence));
        for row in &self.rows {
            if row.steering {
                // The resumed history already holds the steer.
                self.steer_noted.insert(row.admission_id.clone());
            }
            if row.status == RowStatus::Queued && !row.steering {
                self.known.insert(row.admission_id.clone());
            }
            if row.status == RowStatus::Started && !row.steering {
                // The history of a resumed session already holds this prompt.
                self.started_seen.insert(row.admission_id.clone());
                self.drawn.insert(row.admission_id.clone());
            }
        }
    }

    /// Apply one queue fanout. A frame without `pending` changes nothing.
    ///
    /// Issue 232. Queue and steer. An empty `replay_epoch` skips the sequence check.
    pub fn apply_fanout(
        &mut self,
        info: &SessionInfoFrame,
        replay_epoch: &str,
        seq: u64,
    ) -> QueueDelta {
        let mut delta = QueueDelta {
            applied: false,
            started: Vec::new(),
            returned_from_steer: Vec::new(),
            removed: Vec::new(),
        };
        let Some(pending) = info.pending.as_deref() else {
            return delta;
        };
        if self.is_stale(info, replay_epoch, seq) {
            return delta;
        }
        self.advance_fences(info, replay_epoch, seq);
        delta.applied = true;

        let counted_before = self.counted_ids();
        let previous = std::mem::replace(&mut self.rows, sorted_rows(pending));
        self.sent_by = senders(pending);
        self.sync_waiting(false);
        for row in &self.rows {
            if row.status == RowStatus::Started && !row.steering {
                if self.started_seen.insert(row.admission_id.clone()) {
                    delta.started.push(row.clone());
                }
            } else if row.status == RowStatus::Queued && !row.steering {
                self.known.insert(row.admission_id.clone());
            }
            let was_steering = previous
                .iter()
                .any(|old| old.admission_id == row.admission_id && old.steering);
            if was_steering && !row.steering && row.status == RowStatus::Queued {
                delta.returned_from_steer.push(row.admission_id.clone());
            }
        }
        for old in &previous {
            let counted = !old.steering && old.status.waits();
            if (counted || old.steering)
                && !self
                    .rows
                    .iter()
                    .any(|row| row.admission_id == old.admission_id)
            {
                delta.removed.push(old.admission_id.clone());
            }
        }

        for (key, entry) in &mut self.ledger {
            if let Some(row) = self.rows.iter().find(|row| row.input_id == *key) {
                entry.admission_id.get_or_insert(row.admission_id.clone());
                self.known.insert(row.admission_id.clone());
            }
            entry.awaiting_reconcile = false;
        }
        self.end_edit_if_gone();
        self.fix_selection(&counted_before);
        delta
    }

    /// How many rows count toward the indicator.
    ///
    /// Issue 232. Queue and steer.
    #[must_use]
    pub fn queued_count(&self) -> usize {
        self.counted().count()
    }

    /// Record whether the gateway is holding queued admissions.
    pub fn set_held(&mut self, held: bool) {
        self.held = held;
    }

    /// True when the gateway is holding queued admissions until `prompt.resume_queue`.
    #[must_use]
    pub fn held(&self) -> bool {
        self.held
    }

    /// Update the held flag from a `session.info` frame without a `pending` list.
    pub(crate) fn apply_held_fanout(
        &mut self,
        info: &SessionInfoFrame,
        held: bool,
        replay_epoch: &str,
        seq: u64,
    ) -> bool {
        if self.is_stale(info, replay_epoch, seq) {
            return false;
        }
        self.advance_fences(info, replay_epoch, seq);
        self.held = held;
        true
    }

    /// True when the oldest counted row is lost across a gateway restart.
    #[must_use]
    pub(crate) fn unknown_head(&self) -> bool {
        self.counted()
            .next()
            .is_some_and(|row| row.status == RowStatus::Unknown)
    }

    /// True when the queue is paused behind a lost row or held by the gateway.
    ///
    /// Issue 232. Queue and steer.
    #[must_use]
    pub fn paused(&self) -> bool {
        self.held || self.unknown_head()
    }

    /// Rows the screen may show. `running` comes from the session turn.
    ///
    /// Issue 232. Queue and steer.
    #[must_use]
    pub fn view(&self, running: bool) -> QueueView {
        let rows: Vec<QueuedRow> = self.counted().map(shown_row).collect();
        let selected = self
            .selection
            .as_ref()
            .and_then(|id| rows.iter().position(|row| row.admission_id == *id));
        QueueView {
            waiting_ages: self.waiting_ages(),
            sent_by: self.sent_by.clone(),
            steering: self
                .rows
                .iter()
                .filter(|row| row.steering && row.status == RowStatus::Started)
                .map(shown_row)
                .collect(),
            selected,
            paused: self.paused(),
            running,
            editing: self.edit.as_ref().map(|edit| (edit.index, rows.len())),
            sending: self
                .ledger
                .values()
                .filter(|entry| entry.awaiting_reconcile)
                .count()
                + self.preparing,
            rows,
        }
    }

    /// The text that the row open for editing was sent with. It can hold the text of a skill,
    /// which the person does not see.
    #[must_use]
    pub fn edited_text(&self) -> Option<&str> {
        let edit = self.edit.as_ref()?;
        self.row(&edit.admission_id).map(|row| row.text.as_str())
    }

    /// How many prompts the application keeps back until it has the text of their skills. The
    /// composer shows them as being sent.
    pub fn set_preparing(&mut self, count: usize) {
        self.preparing = count;
    }

    /// Text the person should get back, oldest first. Emptied by the call.
    ///
    /// The reducer cannot see the composer. It records every prompt it hands back, and the
    /// application loads the first one into an empty composer.
    #[must_use]
    pub fn take_returned(&mut self) -> Vec<String> {
        let mut returned = std::mem::take(&mut self.returned);
        // Nobody typed the message about a run that Talaria started.
        returned.retain(|text| text != crate::hivecode::PLAN_STARTED);
        returned.extend(self.handed.take_unread());
        returned
    }

    /// True when a prompt that carried the whole workflow skill was removed, refused or never
    /// confirmed since the last call, so the conversation may not hold the skill. Clears it.
    #[must_use]
    pub fn take_skill_dropped(&mut self) -> bool {
        std::mem::take(&mut self.skill_dropped)
    }

    /// True when a routed prompt that named the session model was removed, refused or never
    /// confirmed since the last call, so the conversation may not hold that model line. Clears it.
    #[must_use]
    pub fn take_model_dropped(&mut self) -> bool {
        std::mem::take(&mut self.model_dropped)
    }

    /// True while a prompt that carried the whole workflow skill waits to start: it may still be
    /// removed, so the conversation does not hold the skill yet.
    #[must_use]
    pub fn skill_waiting(&self) -> bool {
        let carries = |text: &str| crate::hivecode::loads_skill(text);
        self.ledger
            .values()
            .any(|entry| !entry.cell_drawn && carries(&entry.text))
            || self
                .rows
                .iter()
                .any(|row| !row.steering && row.status.waits() && carries(&row.text))
    }

    /// True while a routed prompt that named the session model waits to start: it may still be
    /// removed, so the conversation does not hold that model line yet.
    #[must_use]
    pub fn model_waiting(&self) -> bool {
        let names = |text: &str| crate::hivecode::sent_session_model(text).is_some();
        self.ledger
            .values()
            .any(|entry| !entry.cell_drawn && names(&entry.text))
            || self
                .rows
                .iter()
                .any(|row| !row.steering && row.status.waits() && names(&row.text))
    }

    /// Rows that count toward the indicator, in sequence order.
    pub(crate) fn counted(&self) -> impl Iterator<Item = &QueuedRow> {
        self.rows
            .iter()
            .filter(|row| !row.steering && row.status.waits())
    }

    pub(crate) fn counted_ids(&self) -> Vec<AdmissionId> {
        self.counted().map(|row| row.admission_id.clone()).collect()
    }

    /// Ids of `queued` rows only. Plans never hold anything else.
    pub(crate) fn queued_ids(&self) -> Vec<AdmissionId> {
        self.counted()
            .filter(|row| row.status == RowStatus::Queued)
            .map(|row| row.admission_id.clone())
            .collect()
    }

    pub(crate) fn row(&self, id: &AdmissionId) -> Option<&QueuedRow> {
        self.rows.iter().find(|row| row.admission_id == *id)
    }

    /// True while a plan or a row call is outstanding.
    pub fn busy(&self) -> bool {
        self.plan.is_some() || self.in_flight.is_some()
    }

    fn is_stale(&self, info: &SessionInfoFrame, replay_epoch: &str, seq: u64) -> bool {
        if let (Some(incoming), Some((epoch, generation))) =
            (info.authority_epoch, self.generation_fence)
        {
            if incoming < epoch {
                return true;
            }
            if incoming == epoch && info.execution_generation.is_some_and(|g| g < generation) {
                return true;
            }
        }
        if !replay_epoch.is_empty()
            && let Some((epoch, last)) = &self.seq_fence
        {
            return epoch == replay_epoch && seq <= *last;
        }
        false
    }

    fn advance_fences(&mut self, info: &SessionInfoFrame, replay_epoch: &str, seq: u64) {
        if let Some(incoming) = info.authority_epoch {
            let highest = match self.generation_fence {
                Some((epoch, generation)) if epoch == incoming => {
                    generation.max(info.execution_generation.unwrap_or(generation))
                }
                _ => info.execution_generation.unwrap_or(0),
            };
            self.generation_fence = Some((incoming, highest));
        }
        if !replay_epoch.is_empty() {
            self.seq_fence = Some((replay_epoch.to_string(), seq));
        }
    }

    /// Edit mode ends when the row it edits started or left the queue.
    fn end_edit_if_gone(&mut self) {
        let still_queued = self.edit.as_ref().is_none_or(|edit| {
            self.rows.iter().any(|row| {
                row.admission_id == edit.admission_id
                    && row.status == RowStatus::Queued
                    && !row.steering
            })
        });
        if !still_queued {
            self.edit = None;
        }
    }

    /// Keep the selection on a row that is still counted.
    ///
    /// A selected row that was replaced follows the id map. One that left moves to the row
    /// now at the same place, or the last row, or ends the selection.
    pub(crate) fn fix_selection(&mut self, counted_before: &[AdmissionId]) {
        let Some(selected) = self.selection.clone() else {
            return;
        };
        let counted = self.counted_ids();
        if counted.contains(&selected) {
            return;
        }
        if let Some(next) = self.id_map.get(&selected)
            && counted.contains(next)
        {
            self.selection = Some(next.clone());
            return;
        }
        // The selected row is being replaced right now. Its receipt moves the selection.
        if self.in_flight.as_ref().is_some_and(|call| {
            call.admission_id.as_ref() == Some(&selected) && call.submission_id.is_some()
        }) {
            return;
        }
        let place = counted_before
            .iter()
            .position(|id| *id == selected)
            .unwrap_or(counted.len());
        self.selection = counted
            .get(place.min(counted.len().saturating_sub(1)))
            .cloned();
    }
}

fn sorted_rows(pending: &[CanonicalPendingAdmission]) -> Vec<QueuedRow> {
    let mut rows: Vec<QueuedRow> = pending.iter().map(QueuedRow::from_wire).collect();
    rows.sort_by_key(|row| row.sequence);
    rows
}

impl QueuedRow {
    fn from_wire(wire: &CanonicalPendingAdmission) -> Self {
        let offered = |item| {
            wire.controls
                .as_deref()
                .is_some_and(|controls| controls.contains(&item))
        };
        Self {
            admission_id: AdmissionId(wire.admission_id.clone()),
            input_id: SubmissionId(wire.input_id.clone()),
            text: wire.text.clone(),
            status: match wire.status {
                Status::Queued => RowStatus::Queued,
                Status::Started => RowStatus::Started,
                Status::Unknown => RowStatus::Unknown,
                Status::Terminal => RowStatus::Terminal,
                Status::NotInContract(word) => RowStatus::Other(word),
            },
            outcome: wire.outcome.clone(),
            controls: Controls {
                steer: offered(CanonicalPendingAdmissionControlsItem::Steer),
                replace: offered(CanonicalPendingAdmissionControlsItem::Replace),
            },
            steering: wire.steering.unwrap_or(false),
            sequence: wire.sequence,
            execution_generation: wire.execution_generation,
            display_kind: if wire.display_kind.is_some() {
                Some("hidden")
            } else if wire.automation == Some(true) {
                Some(automation_kind(&wire.text))
            } else {
                None
            },
        }
    }
}

/// The display kind Hermes would give a turn of its own that carries this text. A queue row only
/// says that Hermes wrote it, so the kind is read from the first line. The wording is in Hermes's
/// `gateway/run_notifications.py` and `agent/completion_notices/rendering.py`; other text gets the
/// general kind.
fn automation_kind(text: &str) -> &'static str {
    let first = text.trim_start().lines().next().unwrap_or_default();
    if first.starts_with("[ASYNC DELEGATION") {
        "async_delegation_complete"
    } else if first.starts_with("[IMPORTANT:") && first.contains("ackground process") {
        "process_complete"
    } else {
        "internal_notification"
    }
}

/// What one applied fanout changed.
#[derive(Clone, Debug, PartialEq)]
pub struct QueueDelta {
    /// False when the frame was dropped or carried no queue.
    pub applied: bool,
    /// Rows that became started, and had not been reported yet.
    pub started: Vec<QueuedRow>,
    /// Rows that came back from steering.
    pub returned_from_steer: Vec<AdmissionId>,
    /// Rows that left the queue.
    pub removed: Vec<AdmissionId>,
}

/// Which way a selected row moves.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    /// Toward the head.
    Up,
    /// Toward the tail.
    Down,
}

/// A queue call, including a plain submit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueueAction {
    /// `prompt.submit`.
    Submit,
    /// Save an edit.
    Edit,
    /// Cancel a queued row.
    Remove,
    /// Discard a lost row.
    Discard,
    /// Steer a queued row.
    Steer,
    /// Steer typed text.
    SteerText,
    /// Reorder.
    Move,
    /// Move to the head and interrupt.
    SendNow,
    /// Release a held queue via `prompt.resume_queue`.
    Resume,
}

/// An edit that has not been saved or cancelled.
#[derive(Clone, Debug, PartialEq)]
pub struct EditState {
    /// Row being edited.
    pub admission_id: AdmissionId,
    /// Text at the moment the edit opened.
    pub original_text: String,
    /// 1-based place among counted rows when the edit opened.
    pub index: usize,
}

/// One replace in a move plan.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveStep {
    /// Row to retire.
    pub admission_id: AdmissionId,
    /// Text to admit at the back.
    pub text: String,
    /// Fresh id for that admission.
    pub submission_id: SubmissionId,
}

/// A series of replaces that reaches a target order, then maybe an interrupt.
#[derive(Clone, Debug, PartialEq)]
pub struct MovePlan {
    /// Replaces still to send, in order.
    pub steps: Vec<MoveStep>,
    /// Index of the next step.
    pub next: usize,
    /// Wanted order of the queued rows.
    pub target: Vec<AdmissionId>,
    /// Generation to interrupt after the last step. None for a plain move.
    pub then_interrupt: Option<i64>,
}

/// What the queue section draws.
#[derive(Clone, Debug, PartialEq)]
pub struct QueueView {
    /// Observed waiting ages of at least one minute, keyed by admission id.
    pub waiting_ages: BTreeMap<AdmissionId, WaitingAge>,
    /// The program that sent a row, by the name it gave itself. No row of an automation.
    pub sent_by: BTreeMap<AdmissionId, String>,
    /// Counted rows, in sequence order.
    pub rows: Vec<QueuedRow>,
    /// Steering rows. The newest is last.
    pub steering: Vec<QueuedRow>,
    /// Index into `rows` of the selection, when selection is open.
    pub selected: Option<usize>,
    /// The oldest counted row is lost.
    pub paused: bool,
    /// A turn is running.
    pub running: bool,
    /// Edit title numbers `(i, n)` when an edit is open.
    pub editing: Option<(usize, usize)>,
    /// Own submits still waiting for a lost reply to be settled.
    pub sending: usize,
}

impl QueueView {
    /// Name no program at the rows of this window. Every Talaria gives itself the same name, so
    /// only the start of the submission id tells its rows from those of another window.
    pub fn leave_out_own(&mut self, id_start: &str) {
        for row in &self.rows {
            if row.input_id.0.starts_with(id_start) {
                self.sent_by.remove(&row.admission_id);
            }
        }
    }
}

/// A key or command aimed at the queue.
#[derive(Clone, Debug, PartialEq)]
pub enum QueueIntent {
    /// Move the selection.
    Select(Direction),
    /// Leave selection. Does not interrupt.
    Leave,
    /// Load the selected row into the composer.
    BeginEdit,
    /// Save the composer text over the open edit.
    SaveEdit(String),
    /// Close the edit and keep the original row.
    CancelEdit,
    /// Remove or discard the selected row.
    Remove,
    /// Steer the selected row.
    Steer,
    /// Send the selected row now.
    SendNow,
    /// Move the selected row.
    Move(Direction),
    /// Steer this typed text.
    SteerText(String),
    /// Send the draft now.
    SendDraftNow(String),
    /// Enter selection on the newest counted row.
    EnterSelection,
    /// Release a held queue without resubmitting any prompt.
    Resume,
}

/// Mints the submission ids a plan and a submit need.
pub trait IdSource {
    /// The next id. Tests use `sub-1`, `sub-2`, and so on.
    fn submission_id(&mut self) -> SubmissionId;
}

/// Apply one queue intent. Issue 232. Queue and steer.
pub fn update_queue(
    state: &mut SessionState,
    intent: QueueIntent,
    ids: &mut dyn IdSource,
) -> Vec<Effect> {
    intents::update_queue(state, intent, ids)
}
