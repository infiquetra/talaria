//! The older part of a long session, read page by page when a person goes up to it.
//!
//! Hermes leaves the oldest messages out of the reply that opens a long session. Its stored
//! transcript has all of them, newest first. The pages stay beside the cells of the session: they
//! are never part of the scrollback, of a copy by number, of an export or of a prompt.

mod seam;
mod view;

use std::ops::Range;

use hermes_contract::schemas::{RowKind, StoredTranscriptRow};
use hermes_contract::schemas::{StoredTranscriptParams, StoredTranscriptResult};

use super::snapshot::{Row, draw_row};
use super::{Cell, CellId, MessageTimes, NoticeKind, SessionId, SessionState};
use crate::subagents::transcript::Transcript;

pub(crate) use seam::StoredRows;
use seam::{Apart, Held, RowKey, Seam, compare};
pub use view::{CellIter, CellLayout, Cells, Spot};

/// The most older rows that are held.
pub const MOST_ROWS: usize = 20_000;
/// The most text of older rows that is held.
pub const MOST_BYTES: usize = 32 * 1024 * 1024;
/// The most rows of one page that Hermes gives.
const PAGE_ROWS: usize = 500;
/// The most places of one session where rows are missing.
const MOST_RUNS: usize = 4;
/// Where the ids of older cells begin. Cells of the session count from one.
const FIRST_ID: u64 = 1 << 62;

/// Why a page didn't come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OlderFailure {
    /// Hermes no longer knows the place where the last page ended.
    Moved,
    /// The connection broke.
    Lost,
    /// Hermes didn't answer in time.
    Late,
    /// Hermes refused, or sent something else.
    Refused,
}

/// What stands where older history is missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OlderBanner {
    /// It can be loaded.
    Offer,
    /// A page is on its way.
    Loading,
    /// The loaded part no longer met the session, so it was dropped.
    Changed,
    /// The last page didn't come.
    Failed(OlderFailure),
    /// As much as Talaria holds is loaded.
    Full,
}

/// What the last step ended with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Note {
    Changed,
    Failed(OlderFailure),
}

/// The older part of one session.
pub struct OlderHistory {
    source: Transcript,
    /// Every loaded row, oldest first, with those that the session shows too: another reading of
    /// the session may begin later.
    rows: Vec<Held>,
    cells: Vec<Cell>,
    times: MessageTimes,
    next_id: u64,
    seam: Seam,
    /// The cells of the missing rows, and the cell of the session they stand before.
    runs: Vec<(CellId, Range<usize>)>,
    /// How many rows are shown only from here, and their text.
    older: (usize, usize),
    /// The first cell behind what Hermes left out, before anything was loaded.
    left_out: Option<CellId>,
    is_truncated: bool,
    is_reread: bool,
    is_supported: Option<bool>,
    note: Option<Note>,
    /// Counts how often the loaded part was dropped.
    dropped: u64,
}

impl OlderHistory {
    /// The older part of a session that was opened with stored rows. A session that began here has
    /// none.
    #[must_use]
    pub fn new(session: &SessionState) -> Option<Self> {
        if session.stored_rows.is_empty() {
            return None;
        }
        Some(Self {
            source: Transcript::of_session(session.session_id.as_str()),
            rows: Vec::new(),
            cells: Vec::new(),
            times: MessageTimes::default(),
            next_id: FIRST_ID,
            seam: Seam::default(),
            runs: Vec::new(),
            older: (0, 0),
            left_out: session.stored_rows.hole(),
            is_truncated: session.history_truncated,
            is_reread: false,
            is_supported: None,
            note: None,
            dropped: 0,
        })
    }

    /// Whether this Hermes has the stored transcript of a session.
    pub fn set_supported(&mut self, is_supported: bool) {
        self.is_supported = Some(is_supported);
        if !is_supported {
            self.leave();
        }
    }

    #[must_use]
    pub fn is_supported(&self) -> Option<bool> {
        self.is_supported
    }

    /// Whether Hermes says that it left history out.
    #[must_use]
    pub fn is_truncated(&self) -> bool {
        self.is_truncated
    }

    /// Whether a step up can bring something.
    #[must_use]
    pub fn can_load(&self) -> bool {
        self.is_supported != Some(false) && !self.is_whole() && !self.is_full()
    }

    /// A person goes up where history is missing. `serial` names the request.
    pub fn step(&mut self, serial: u64) -> Option<StoredTranscriptParams> {
        if !self.can_load() || self.source.loading() {
            return None;
        }
        self.note = None;
        self.ask(serial)
    }

    fn ask(&mut self, serial: u64) -> Option<StoredTranscriptParams> {
        let room = MOST_ROWS.saturating_sub(self.held()).clamp(1, PAGE_ROWS);
        let mut params = self.source.request(serial)?;
        params.limit = i64::try_from(room).unwrap_or(1);
        Some(params)
    }

    /// The person left the view. A page that is on its way comes too late.
    pub fn leave(&mut self) {
        self.source.forget_request();
        self.note = None;
    }

    /// One page came. The returned request goes on with the same step: a page that holds only what
    /// is shown already brings nothing.
    ///
    /// Times after `latest_ms` can't be true.
    pub fn page(
        &mut self,
        serial: u64,
        page: StoredTranscriptResult,
        session: &SessionState,
        latest_ms: i64,
        next: u64,
    ) -> Option<StoredTranscriptParams> {
        if page.available == Some(false) {
            self.failed(serial, OlderFailure::Refused);
            return None;
        }
        let had = self.source.revision();
        if !self.source.accept(serial, page) {
            self.failed(serial, OlderFailure::Refused);
            return None;
        }
        if had.is_some() && self.source.revision() != had {
            self.drop_all();
            return None;
        }
        let rows = self.source.take_rows();
        if rows.is_empty() && self.source.has_older() {
            self.note = Some(Note::Failed(OlderFailure::Refused));
            return None;
        }
        let shown = self.older.0;
        if !self.add(rows, latest_ms) {
            self.drop_all();
            return None;
        }
        match self.join(session) {
            Err(Apart::Unsure) => {
                self.drop_all();
                None
            }
            Ok(()) if self.older.0 > shown => None,
            Ok(()) | Err(Apart::NotYet) => {
                if self.is_full() {
                    None
                } else {
                    self.ask(next)
                }
            }
        }
    }

    /// No page came. The step can be repeated.
    pub fn failed(&mut self, serial: u64, why: OlderFailure) {
        if !self.source.interrupted(serial) {
            return;
        }
        if why == OlderFailure::Moved && !self.rows.is_empty() {
            self.drop_all();
        } else {
            self.note = Some(Note::Failed(why));
        }
    }

    /// The same session was read again.
    pub fn reread(&mut self, session: &SessionState) {
        self.left_out = session.stored_rows.hole();
        self.is_truncated = session.history_truncated;
        self.source.forget_request();
        if self.rows.is_empty() {
            return;
        }
        self.is_reread = true;
        if session.stored_rows.is_empty() || self.join(session).is_err() {
            self.drop_all();
        }
    }

    /// Put one page above the loaded rows. False if it doesn't go on where they begin.
    #[inline(never)]
    fn add(&mut self, rows: Vec<StoredTranscriptRow>, latest_ms: i64) -> bool {
        let mut page = SessionState::empty(SessionId::new(String::new()));
        page.removed_cells = self.next_id;
        let mut held = Vec::with_capacity(rows.len());
        for row in rows {
            let first = page.cells.len();
            let kind = row.row_kind;
            let bytes = text_size(&row);
            let key = draw_stored_row(&mut page, row);
            held.push(Held {
                key,
                kind,
                cells: page.cells.len() - first,
                bytes,
            });
        }
        if !self.goes_on(&held) {
            return false;
        }
        page.forget_times_after(latest_ms);
        self.next_id = page.next_id().get();
        self.times.take_all(*std::mem::take(&mut page.times));

        // A turn may lie across two pages, so its end is looked at again.
        let turn = self.cells.iter().position(Cell::starts_turn);
        let fresh = page.cells.len() + turn.unwrap_or(self.cells.len());
        self.cells.splice(0..0, page.cells);
        self.rows.splice(0..0, held);
        for cell in &mut self.cells[..fresh] {
            if let Cell::Reasoning(cell) = cell {
                cell.no_reply = false;
            }
        }
        super::cell::mark_unanswered_reasoning(&mut self.cells[..fresh]);
        true
    }

    /// Whether a page holds none of the loaded rows and nothing newer than all of them.
    fn goes_on(&self, page: &[Held]) -> bool {
        let is_timed = |row: &&Held| row.kind != RowKind::Compaction && row.key.seconds().is_some();
        let known: std::collections::HashSet<&RowKey> = self
            .rows
            .iter()
            .filter(is_timed)
            .map(|row| &row.key)
            .collect();
        let last = |rows: &[Held]| {
            rows.iter()
                .rev()
                .find(is_timed)
                .and_then(|row| row.key.seconds())
        };
        let is_newer = match (last(page), last(&self.rows)) {
            (Some(page), Some(held)) => page > held,
            _ => false,
        };
        !is_newer
            && !page
                .iter()
                .filter(is_timed)
                .any(|row| known.contains(&row.key))
    }

    fn join(&mut self, session: &SessionState) -> Result<(), Apart> {
        let stored = &session.stored_rows;
        let mut seam = compare(stored, &self.rows, !self.source.has_older(), self.is_reread)?;
        let mut first = Vec::with_capacity(self.rows.len() + 1);
        let mut next = 0;
        for row in &self.rows {
            first.push(next);
            next += row.cells;
        }
        first.push(next);
        for (own, held) in &seam.pairs {
            let own = stored.cells(*own);
            let cells = &self.cells[first[*held]..first[*held + 1]];
            // A live reply keeps the time at which this client saw it begin.
            if own.end - own.start == cells.len() as u64 {
                for (id, cell) in own.zip(cells) {
                    if let Some(to) = cell.id() {
                        self.times.follow(&session.times, CellId::new(id), to);
                    }
                }
            }
        }
        if let Some(end) = seam.end.take() {
            self.rows.truncate(end);
            self.cells.truncate(first[end]);
        }
        self.runs = seam
            .missing
            .iter()
            .map(|missing| {
                let cells = first[missing.rows.start]..first[missing.rows.end];
                (missing.before, cells)
            })
            .collect();
        self.older = seam
            .missing
            .iter()
            .flat_map(|missing| &self.rows[missing.rows.clone()])
            .fold((0, 0), |(rows, bytes), row| (rows + 1, bytes + row.bytes));
        self.seam = seam;
        Ok(())
    }

    fn drop_all(&mut self) {
        self.source.start_over();
        self.rows = Vec::new();
        self.cells = Vec::new();
        self.times = MessageTimes::default();
        self.seam = Seam::default();
        self.runs = Vec::new();
        self.older = (0, 0);
        self.is_reread = false;
        self.dropped += 1;
        self.note = Some(Note::Changed);
    }

    fn is_whole(&self) -> bool {
        self.source.revision().is_some() && !self.source.has_older()
    }

    /// The rows that count against the limit. As long as no page met the session, all of them.
    fn held(&self) -> usize {
        if self.seam.pairs.is_empty() {
            self.rows.len()
        } else {
            self.older.0
        }
    }

    fn is_full(&self) -> bool {
        let bytes = if self.seam.pairs.is_empty() {
            self.rows.iter().map(|row| row.bytes).sum()
        } else {
            self.older.1
        };
        !self.is_whole() && (self.held() >= MOST_ROWS || bytes >= MOST_BYTES)
    }

    /// Whether older history is known to be missing from the view.
    #[must_use]
    pub fn is_missing(&self) -> bool {
        !self.is_whole() && (self.is_truncated || self.older.0 > 0)
    }

    /// What to say where older history is missing. Nothing on a Hermes without this read.
    #[must_use]
    pub fn banner(&self) -> Option<OlderBanner> {
        if self.is_supported != Some(true) {
            return None;
        }
        if self.source.loading() {
            // The first page of a short session ends it, and nothing was ever missing.
            let is_long = self.is_missing() || !self.rows.is_empty();
            return is_long.then_some(OlderBanner::Loading);
        }
        match self.note {
            Some(Note::Changed) => return Some(OlderBanner::Changed),
            Some(Note::Failed(why)) => return Some(OlderBanner::Failed(why)),
            None => {}
        }
        if self.is_full() {
            return Some(OlderBanner::Full);
        }
        self.is_missing().then_some(OlderBanner::Offer)
    }

    /// The cells of the session with the older ones at their places.
    #[must_use]
    pub fn cells<'a>(&'a self, own: &'a [Cell]) -> Cells<'a> {
        Cells::joined(own, &self.cells, &self.runs, self.dropped)
    }

    /// The cell of the session behind what is still missing.
    #[must_use]
    pub fn hole(&self, own: &[Cell]) -> usize {
        self.seam
            .hole
            .or(self.left_out)
            .map_or(0, |before| view::place(own, before))
    }

    /// When the older messages were said.
    #[must_use]
    pub fn times(&self) -> &MessageTimes {
        &self.times
    }
}

/// Add the cells of one row of a stored transcript, and name the row.
pub(super) fn draw_stored_row(state: &mut SessionState, row: StoredTranscriptRow) -> RowKey {
    let first = state.cells.len();
    let is_compaction = row.row_kind == RowKind::Compaction;
    let is_cut = row.truncated == Some(true);
    let compacted = row.compacted_messages;
    let row = Row::from(row);
    let key = RowKey::of(&row);
    if is_compaction {
        state.times.stored(None);
        state.notice_with_body(NoticeKind::System, compaction_label(compacted), row.text);
    } else {
        draw_row(state, row);
    }
    if is_cut && state.cells.len() > first {
        let text = "Hermes left out the rest of this message, because it is very long.";
        state.notice(NoticeKind::System, text.to_owned(), None);
    }
    key
}

fn compaction_label(messages: Option<i64>) -> String {
    match messages {
        Some(1) => "Hermes compacted 1 earlier message into this summary".to_owned(),
        Some(count) if count > 1 => {
            format!("Hermes compacted {count} earlier messages into this summary")
        }
        _ => "Hermes compacted the earlier messages into this summary".to_owned(),
    }
}

/// About how much memory the texts of a row take.
fn text_size(row: &StoredTranscriptRow) -> usize {
    let text = |text: &Option<String>| text.as_ref().map_or(0, String::len);
    let value = |value: &serde_json::Value| match value {
        serde_json::Value::String(text) => text.len(),
        other => other.to_string().len(),
    };
    let args = row.args.as_ref().map_or(0, |args| {
        args.iter().map(|(name, arg)| name.len() + value(arg)).sum()
    });
    text(&row.text)
        + text(&row.reasoning)
        + text(&row.context)
        + args
        + row.content.as_ref().map_or(0, value)
        + row.display_metadata.as_ref().map_or(0, value)
}
