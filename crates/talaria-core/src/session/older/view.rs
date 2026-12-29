//! The cells of a session and the older ones between them, as one list.

use std::ops::Range;

use super::super::{Cell, CellId, CopyBelow, copy_below};
use super::MOST_RUNS;

/// Older cells at one place of the session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Run {
    /// The index of the first of them in the whole list.
    at: usize,
    /// The first of them among the older cells, and how many there are.
    from: usize,
    len: usize,
}

impl Run {
    fn has(&self, index: usize) -> bool {
        index >= self.at && index < self.at + self.len
    }
}

/// Which older cells stand where. As long as the session itself only grows, two equal layouts
/// have the same cells at the same indexes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellLayout {
    runs: [Run; MOST_RUNS],
    /// How many older cells there are.
    older: usize,
    dropped: u64,
}

/// One cell of the list, by a name that stays when older cells come in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// A cell of the session.
    Own(usize),
    /// An older cell, counted from the newest. Older pages come in at the other end.
    Older { from_end: usize, dropped: u64 },
}

impl CellLayout {
    /// Where the cell at `index` comes from: the session, or the older cells.
    fn source(&self, index: usize) -> Result<usize, usize> {
        let mut above = 0;
        for run in &self.runs {
            if index < run.at {
                break;
            }
            if run.has(index) {
                return Err(run.from + (index - run.at));
            }
            above += run.len;
        }
        Ok(index - above)
    }

    /// The name of the cell at `index`.
    #[must_use]
    pub fn spot(&self, index: usize) -> Spot {
        match self.source(index) {
            Ok(own) => Spot::Own(own),
            Err(older) => Spot::Older {
                from_end: self.older - older,
                dropped: self.dropped,
            },
        }
    }

    /// The first cell of the session at or below `index`.
    #[must_use]
    pub fn own_from(&self, index: usize) -> usize {
        let run = self.runs.iter().find(|run| run.has(index));
        let index = run.map_or(index, |run| run.at + run.len);
        self.source(index).unwrap_or(index)
    }
}

/// The cells of a session, oldest first, with the older ones that were loaded.
#[derive(Clone, Copy, Debug)]
pub struct Cells<'a> {
    own: &'a [Cell],
    older: &'a [Cell],
    layout: CellLayout,
    len: usize,
}

impl<'a> From<&'a [Cell]> for Cells<'a> {
    fn from(own: &'a [Cell]) -> Self {
        Self {
            own,
            older: &[],
            layout: CellLayout::default(),
            len: own.len(),
        }
    }
}

impl<'a> Cells<'a> {
    pub(super) fn joined(
        own: &'a [Cell],
        older: &'a [Cell],
        missing: &[(CellId, Range<usize>)],
        dropped: u64,
    ) -> Self {
        let mut runs = [Run::default(); MOST_RUNS];
        for (run, (before, range)) in runs.iter_mut().zip(missing) {
            *run = Run {
                at: place(own, *before),
                from: range.start,
                len: range.len(),
            };
        }
        runs.sort_by_key(|run| run.at);
        let mut added = 0;
        for run in &mut runs {
            run.at += added;
            added += run.len;
        }
        Self {
            own,
            older,
            layout: CellLayout {
                runs,
                older: older.len(),
                dropped,
            },
            len: own.len() + added,
        }
    }

    /// The same places with other cells of the session: more at its end.
    #[must_use]
    pub fn with_own<'b>(self, own: &'b [Cell]) -> Cells<'b>
    where
        'a: 'b,
    {
        let len = self.len - self.own.len() + own.len();
        Cells { own, len, ..self }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[must_use]
    pub fn layout(&self) -> CellLayout {
        self.layout
    }

    #[must_use]
    pub fn get(&self, index: usize) -> Option<&'a Cell> {
        match self.layout.source(index) {
            Ok(own) => self.own.get(own),
            Err(older) => self.older.get(older),
        }
    }

    #[must_use]
    pub fn last(&self) -> Option<&'a Cell> {
        self.len.checked_sub(1).and_then(|last| self.get(last))
    }

    /// Every cell in order.
    #[must_use]
    pub fn iter(&self) -> CellIter<'a> {
        self.iter_from(0)
    }

    /// Every cell from the one at `index` on.
    #[must_use]
    pub fn iter_from(&self, index: usize) -> CellIter<'a> {
        CellIter {
            cells: *self,
            range: index.min(self.len)..self.len,
        }
    }

    /// Where a cell is now. `None` if it was dropped, or if the session shows it itself.
    #[must_use]
    pub fn find(&self, spot: Spot) -> Option<usize> {
        match spot {
            Spot::Own(own) => (own < self.own.len()).then(|| self.of_own(own)),
            Spot::Older { from_end, dropped } => {
                let older = self.older.len().checked_sub(from_end)?;
                let run = self
                    .layout
                    .runs
                    .iter()
                    .find(|run| older >= run.from && older < run.from + run.len)?;
                (dropped == self.layout.dropped).then(|| run.at + older - run.from)
            }
        }
    }

    /// The index of a cell of the session.
    #[must_use]
    pub fn of_own(&self, own: usize) -> usize {
        let mut index = own;
        for run in self.layout.runs.iter().filter(|run| run.len > 0) {
            if index >= run.at {
                index += run.len;
            }
        }
        index
    }

    /// The first index of what stands before a cell of the session: older cells, or itself.
    #[must_use]
    pub fn start_of(&self, own: usize) -> usize {
        let index = self.of_own(own);
        self.layout
            .runs
            .iter()
            .find(|run| run.len > 0 && run.at + run.len == index)
            .map_or(index, |run| run.at)
    }

    /// The first finished reply at or below the cell at `index`. Older replies have no number.
    #[must_use]
    pub fn copy_below(&self, index: usize) -> CopyBelow {
        let run = self.layout.runs.iter().find(|run| run.has(index));
        let end = run.map_or(index, |run| run.at + run.len);
        for older in (index..end).filter_map(|index| self.get(index)) {
            if let Cell::Assistant(reply) = older {
                return CopyBelow::older(&reply.text);
            }
        }
        let own = self.layout.own_from(index);
        copy_below(self.own, own)
    }
}

/// Every cell of a list in order.
#[derive(Clone, Debug)]
pub struct CellIter<'a> {
    cells: Cells<'a>,
    range: Range<usize>,
}

impl<'a> Iterator for CellIter<'a> {
    type Item = &'a Cell;

    fn next(&mut self) -> Option<Self::Item> {
        self.range.next().and_then(|index| self.cells.get(index))
    }

    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.range.nth(n).and_then(|index| self.cells.get(index))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.range.size_hint()
    }
}

impl DoubleEndedIterator for CellIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.range
            .next_back()
            .and_then(|index| self.cells.get(index))
    }
}

impl ExactSizeIterator for CellIter<'_> {}

/// The index of the first cell of the session from `id` on. A cell can move, because local output
/// comes in before it, and a settled question can go.
pub(super) fn place(own: &[Cell], id: CellId) -> usize {
    let exact = own.iter().position(|cell| cell.id() == Some(id));
    exact
        .or_else(|| {
            own.iter()
                .position(|cell| cell.id().is_some_and(|at| at.get() > id.get()))
        })
        .unwrap_or(own.len())
}
