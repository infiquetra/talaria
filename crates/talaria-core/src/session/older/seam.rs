//! Where the pages of a stored transcript meet the rows that a session was opened with.
//!
//! Hermes gives no name that both replies share: a live row gets a new id with each compaction,
//! and a tool row has none. So a row is known by its role, its stored time and its tool call.
//! Rows are only compared, never guessed at: when both sides have something between the same two
//! common rows, nothing says which comes first, and the caller lets its part go.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;

use hermes_contract::schemas::RowKind;

use super::super::CellId;
use super::super::snapshot::Row;
use super::MOST_RUNS;

/// What names one stored row in every reply.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RowKey {
    role: Role,
    /// The bits of the stored time.
    at: Option<u64>,
    /// The tool call, or for a row with neither a time nor a call its words.
    call: Option<Box<str>>,
    words: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Role {
    User,
    Assistant,
    Tool,
    Other,
}

impl RowKey {
    pub(super) fn of(row: &Row) -> Self {
        let role = match row.role.as_str() {
            "user" => Role::User,
            "assistant" => Role::Assistant,
            "tool" => Role::Tool,
            _ => Role::Other,
        };
        let at = row
            .timestamp
            .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
            .map(f64::to_bits);
        let call = row
            .tool_call_id
            .as_deref()
            .filter(|_| role == Role::Tool)
            .filter(|call| !call.is_empty())
            .map(Into::into);
        let words = (at.is_none() && call.is_none()).then(|| {
            let mut hasher = DefaultHasher::new();
            row.text.hash(&mut hasher);
            row.content
                .as_ref()
                .and_then(serde_json::Value::as_str)
                .hash(&mut hasher);
            hasher.finish()
        });
        Self {
            role,
            at,
            call,
            words,
        }
    }

    pub(super) fn seconds(&self) -> Option<f64> {
        self.at.map(f64::from_bits)
    }
}

/// The rows a session was opened with, and the first cell of each.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct StoredRows {
    rows: Vec<(RowKey, CellId)>,
    /// The id after the last cell of the rows.
    end: Option<CellId>,
    /// The rows that are stored for good. Those of a running turn may be stored once more.
    settled: usize,
    /// The row that Hermes left older history out before.
    left_out: usize,
}

impl StoredRows {
    pub(in crate::session) fn with_room(rows: usize) -> Self {
        Self {
            rows: Vec::with_capacity(rows),
            ..Self::default()
        }
    }

    pub(in crate::session) fn note(&mut self, row: &Row, first: CellId) {
        self.rows.push((RowKey::of(row), first));
    }

    pub(in crate::session) fn finish(&mut self, end: CellId, left_out: usize, is_running: bool) {
        self.end = Some(end);
        self.left_out = left_out.min(self.rows.len());
        self.settled = if is_running {
            let begins = |(key, _): &(RowKey, CellId)| key.role == Role::User;
            self.rows.iter().rposition(begins).unwrap_or(0)
        } else {
            self.rows.len()
        };
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The ids of the cells of row `at`.
    pub(super) fn cells(&self, at: usize) -> Range<u64> {
        let first = self.rows[at].1.get();
        let next = self.rows.get(at + 1).map(|(_, id)| *id).or(self.end);
        first..next.map_or(first, CellId::get)
    }

    /// The first cell behind the place where Hermes left history out.
    pub(super) fn hole(&self) -> Option<CellId> {
        self.rows.get(self.left_out).map(|(_, first)| *first)
    }
}

/// One row of the loaded pages.
#[derive(Clone, Debug)]
pub(super) struct Held {
    pub(super) key: RowKey,
    pub(super) kind: RowKind,
    /// How many cells it became.
    pub(super) cells: usize,
    pub(super) bytes: usize,
}

impl Held {
    /// The summary of a compaction is only in the stored transcript. No opened session has it.
    fn is_compaction(&self) -> bool {
        self.kind == RowKind::Compaction
    }

    /// A row that is missing from the session if the session doesn't have it.
    fn counts(&self) -> bool {
        !self.is_compaction() && self.cells > 0
    }
}

/// Loaded rows that the session doesn't show, and the cell they stand before.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Missing {
    pub(super) before: CellId,
    pub(super) rows: Range<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Seam {
    pub(super) missing: Vec<Missing>,
    /// The common rows: in the session, and in the pages.
    pub(super) pairs: Vec<(usize, usize)>,
    /// The first cell behind what is still not loaded, once a page brought something older.
    pub(super) hole: Option<CellId>,
    /// The loaded rows from here on are no longer part of the session.
    pub(super) end: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Apart {
    /// The pages are still newer than all that the session was opened with.
    NotYet,
    /// Nothing says how the two parts lie to each other.
    Unsure,
}

/// Compare the rows of a session with the loaded ones, oldest first in both.
///
/// `is_whole`: the pages reach the beginning. `is_reread`: the session was opened again after the
/// first page was read, so its end is the newer one.
pub(super) fn compare(
    stored: &StoredRows,
    held: &[Held],
    is_whole: bool,
    is_reread: bool,
) -> Result<Seam, Apart> {
    let pairs = common(stored, held)?;
    let is_missing = |rows: Range<usize>| held[rows].iter().any(Held::counts);
    let (Some(&first), Some(&last)) = (pairs.first(), pairs.last()) else {
        return apart(stored, held, is_whole, is_reread);
    };
    let mut seam = Seam::default();

    if is_missing(last.1 + 1..held.len()) {
        let is_ahead = last.0 + 1 < stored.settled;
        if is_ahead {
            return Err(Apart::Unsure);
        }
        // Rows after the common ones are newer turns, or after another reading rewound ones.
        if is_reread {
            seam.end = Some(last.1 + 1);
        }
    }

    if is_missing(0..first.1) {
        if first.0 > 0 && !lies_before(&stored.rows[..first.0], &held[..first.1], is_whole) {
            return Err(Apart::Unsure);
        }
        let before = stored.rows[first.0].1;
        seam.missing.push(Missing {
            before,
            rows: 0..first.1,
        });
        seam.hole = (!is_whole).then_some(before);
    }
    for pair in pairs.windows(2) {
        let (above, below) = (pair[0], pair[1]);
        let rows = above.1 + 1..below.1;
        if !is_missing(rows.clone()) {
            continue;
        }
        if above.0 + 1 < below.0 {
            return Err(Apart::Unsure);
        }
        let before = stored.rows[below.0].1;
        seam.missing.push(Missing { before, rows });
    }
    if seam.missing.len() > MOST_RUNS {
        return Err(Apart::Unsure);
    }
    seam.pairs = pairs;
    Ok(seam)
}

/// The rows that both have, compared from the newest, because the pages reach back only so far.
fn common(stored: &StoredRows, held: &[Held]) -> Result<Vec<(usize, usize)>, Apart> {
    let mut places: HashMap<&RowKey, Vec<usize>> = HashMap::with_capacity(held.len());
    for (at, row) in held.iter().enumerate() {
        if !row.is_compaction() {
            places.entry(&row.key).or_default().push(at);
        }
    }
    let mut pairs = Vec::new();
    let mut limit = held.len();
    for (at, (key, _)) in stored.rows.iter().enumerate().rev() {
        let Some(places) = places.get_mut(key) else {
            continue;
        };
        let mut is_known = false;
        while let Some(place) = places.pop() {
            is_known = true;
            if place < limit {
                pairs.push((at, place));
                limit = place;
                is_known = false;
                break;
            }
        }
        if is_known {
            // Both have the row, but in another order.
            return Err(Apart::Unsure);
        }
    }
    pairs.reverse();
    Ok(pairs)
}

/// No common row: more pages may bring one, as long as these are newer than the whole session.
fn apart(
    stored: &StoredRows,
    held: &[Held],
    is_whole: bool,
    is_reread: bool,
) -> Result<Seam, Apart> {
    if !held.iter().any(Held::counts) {
        return if is_whole {
            Ok(Seam::default())
        } else {
            Err(Apart::NotYet)
        };
    }
    let newest = stored.rows.last().and_then(|(key, _)| key.seconds());
    let oldest = held.iter().find_map(|row| row.key.seconds());
    match (newest, oldest) {
        (Some(newest), Some(oldest)) if newest < oldest && !is_whole && !is_reread => {
            Err(Apart::NotYet)
        }
        _ => Err(Apart::Unsure),
    }
}

/// Whether rows that only the session has are older than the loaded ones: the first messages,
/// which Hermes keeps, and whose place the pages haven't reached yet.
fn lies_before(stored: &[(RowKey, CellId)], held: &[Held], is_whole: bool) -> bool {
    if is_whole {
        return false;
    }
    let first = held
        .iter()
        .filter(|row| !row.is_compaction())
        .find_map(|row| row.key.seconds());
    let Some(first) = first else {
        return false;
    };
    stored
        .iter()
        .all(|(key, _)| key.seconds().is_some_and(|at| at < first))
}
