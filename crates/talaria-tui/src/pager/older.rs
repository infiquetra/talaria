//! The older part of a long session in the transcript: what stands where it is missing, and how
//! the lines in view stay where they are when a page of it comes in.

use talaria_core::session::older::{CellLayout, MOST_ROWS};
use talaria_core::session::{Cell, Cells, MessageTimes, OlderBanner, OlderFailure, OlderHistory};

use super::times::Said;
use super::{Pager, PagerContext};
use crate::history::CellLines;

const OFFER: &str = "Older history: press PageUp to load it";
const LOADING: &str = "Older history: loading\u{2026}";
const CHANGED: &str = "Older history: the session changed. PageUp loads it anew";
const LOST: &str = "Older history: no connection to Hermes. PageUp tries again";
const LATE: &str = "Older history: no answer from Hermes. PageUp tries again";
const REFUSED: &str = "Older history: Hermes gave none. PageUp tries again";

/// The older part of the session, with what the view needs of it for one draw or one key.
#[derive(Clone, Copy, Debug)]
pub struct PagerOlder<'a> {
    cells: Cells<'a>,
    times: &'a MessageTimes,
    /// The first cell behind what is missing.
    hole: usize,
    banner: Option<OlderBanner>,
    is_supported: bool,
    can_load: bool,
    is_missing: bool,
}

impl<'a> PagerOlder<'a> {
    /// The older part beside the cells of its session.
    #[must_use]
    pub fn new(history: &'a OlderHistory, own: &'a [Cell]) -> Self {
        let cells = history.cells(own);
        Self {
            cells,
            times: history.times(),
            hole: cells.start_of(history.hole(own)),
            banner: history.banner(),
            is_supported: history.is_supported() == Some(true),
            can_load: history.can_load(),
            is_missing: history.is_missing(),
        }
    }

    pub(super) fn with_own<'b>(self, own: &'b [Cell]) -> PagerOlder<'b>
    where
        'a: 'b,
    {
        PagerOlder {
            cells: self.cells.with_own(own),
            ..self
        }
    }
}

fn text(banner: OlderBanner) -> String {
    match banner {
        OlderBanner::Offer => OFFER.to_owned(),
        OlderBanner::Loading => LOADING.to_owned(),
        OlderBanner::Changed | OlderBanner::Failed(OlderFailure::Moved) => CHANGED.to_owned(),
        OlderBanner::Failed(OlderFailure::Lost) => LOST.to_owned(),
        OlderBanner::Failed(OlderFailure::Late) => LATE.to_owned(),
        OlderBanner::Failed(OlderFailure::Refused) => REFUSED.to_owned(),
        OlderBanner::Full => {
            let (thousands, rest) = (MOST_ROWS / 1000, MOST_ROWS % 1000);
            format!(
                "Older history: the rest isn't loaded, {thousands},{rest:03} rows are the limit"
            )
        }
    }
}

impl<'a> PagerContext<'a> {
    /// The same facts with the older part of the session.
    #[must_use]
    pub fn with_older(self, older: Option<&'a OlderHistory>) -> Self {
        let older = older.map(|older| PagerOlder::new(older, self.cells));
        Self { older, ..self }
    }

    /// Every cell in order, the loaded older ones too.
    #[must_use]
    pub fn all(&self) -> Cells<'a> {
        self.older
            .map_or_else(|| Cells::from(self.cells), |older| older.cells)
    }

    pub(super) fn said(&self) -> Option<Said<'a>> {
        self.times.map(|own| Said {
            own,
            older: self.older.map(|older| older.times),
        })
    }

    /// What stands under the header, when what is missing comes before everything else.
    pub(super) fn older_banner(&self) -> Option<String> {
        let older = self.older.filter(|older| older.hole == 0)?;
        older.banner.map(text)
    }

    /// The cell that what is missing comes before, when there is something above it.
    pub(super) fn hole(&self) -> Option<usize> {
        let older = self.older?;
        (older.hole > 0 && older.banner.is_some()).then_some(older.hole)
    }

    /// What stands there, between the cells.
    pub(super) fn hole_text(&self) -> String {
        self.older
            .and_then(|older| older.banner)
            .map(text)
            .unwrap_or_default()
    }

    /// Whether a step up can load something.
    pub(super) fn can_load_older(&self) -> bool {
        self.older.is_some_and(|older| older.can_load)
    }

    pub(super) fn is_older_missing(&self) -> bool {
        self.older
            .is_some_and(|older| older.is_supported && older.is_missing)
    }

    /// Whether Hermes says that it left history out, and there is no way to get it.
    pub(super) fn is_cut_for_good(&self) -> bool {
        self.history_truncated && !self.older.is_some_and(|older| older.is_supported)
    }
}

/// What the view last showed, to keep its lines in place.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Shown {
    cells: CellLayout,
    /// The rows above the text of the cell at the top.
    lead: usize,
    /// The rows that the banner under the header takes.
    banner: usize,
    /// The message at or above the top, and how many cells it is away. It is still the same one
    /// when the session was read again and begins somewhere else.
    message: Option<(bool, i64, usize)>,
    is_moved: bool,
}

impl Pager {
    /// Remember what is on the screen. The next change of the older part is measured from here.
    pub(super) fn remember(&mut self, ctx: &PagerContext<'_>) {
        let cells = ctx.all();
        let is_there = self.cell_index < cells.len();
        self.shown = Shown {
            cells: cells.layout(),
            lead: if is_there {
                ctx.layout(self.cell_index, self.cols, &self.views).lead
            } else {
                0
            },
            banner: usize::from(ctx.older_banner().is_some()),
            message: self.message_at_top(ctx),
            is_moved: false,
        };
    }

    fn message_at_top(&self, ctx: &PagerContext<'_>) -> Option<(bool, i64, usize)> {
        let said = ctx.said()?;
        let cells = ctx.all();
        // A turn with more steps than this between two messages is no reason to look further.
        (0..=self.cell_index.min(500)).find_map(|away| {
            let cell = cells.get(self.cell_index - away)?;
            Some((matches!(cell, Cell::User(_)), said.at(cell)?, away))
        })
    }

    /// The session was read again. Its cells are new, so the message at the top is found by its
    /// time.
    pub(super) fn find_message_again(&mut self, ctx: &PagerContext<'_>) {
        let cells = ctx.all();
        let found =
            self.shown
                .message
                .zip(ctx.said())
                .and_then(|((is_prompt, at_ms, away), said)| {
                    let is_it = |cell: &Cell| {
                        matches!(cell, Cell::User(_)) == is_prompt && said.at(cell) == Some(at_ms)
                    };
                    cells.iter().position(is_it).map(|at| at + away)
                });
        self.cell_index = found
            .unwrap_or(self.cell_index)
            .min(cells.len().saturating_sub(1));
        self.shown.cells = cells.layout();
        self.shown.is_moved = found.is_some();
    }

    /// Other older cells are there than before: every index moves with its cell.
    pub(super) fn follow_older(&mut self, ctx: &PagerContext<'_>) {
        let cells = ctx.all();
        let now = cells.layout();
        if now == self.shown.cells {
            return;
        }
        let before = std::mem::replace(&mut self.shown.cells, now);
        self.doc.clear();
        let find = |index: usize| cells.find(before.spot(index));
        // Where a dropped part was, the session goes on.
        let near = |index: usize| {
            let own = cells.of_own(before.own_from(index));
            own.min(cells.len().saturating_sub(1))
        };
        match find(self.cell_index) {
            Some(index) => {
                self.cell_index = index;
                self.shown.is_moved = true;
            }
            None => {
                self.cell_index = near(self.cell_index);
                self.line_in_cell = 0;
            }
        }
        let moved = |matches: &mut Vec<super::Match>, current: &mut Option<usize>| {
            let mut kept = None;
            let mut at = 0;
            let mut next = 0;
            matches.retain_mut(|found| {
                let is_current = *current == Some(at);
                at += 1;
                let Some(index) = find(found.cell_index) else {
                    return false;
                };
                found.cell_index = index;
                if is_current {
                    kept = Some(next);
                }
                next += 1;
                true
            });
            *current = kept.or((next > 0 && current.is_some()).then_some(0));
        };
        moved(&mut self.matches, &mut self.current);
        if let Some(typing) = &mut self.typing {
            typing.anchor.0 = find(typing.anchor.0).unwrap_or_else(|| near(typing.anchor.0));
            moved(&mut typing.matches, &mut typing.current);
        }
    }

    /// Put the lines that were in view back at their rows, when a page came in above them or the
    /// banner came or went.
    pub(super) fn settle(&mut self, ctx: &PagerContext<'_>, render: &dyn CellLines) {
        self.follow_older(ctx);
        let banner = usize::from(ctx.older_banner().is_some());
        if self.follow || (!self.shown.is_moved && banner == self.shown.banner) {
            return;
        }
        let was = self.shown;
        self.shown.is_moved = false;
        self.shown.banner = banner;
        if self.cell_index >= ctx.all().len() {
            return;
        }
        let lead = ctx.layout(self.cell_index, self.cols, &self.views).lead;
        self.shown.lead = lead;
        // The rows of this cell that are above the view, once its own rows above the text and the
        // banner changed.
        let wanted = self.line_in_cell + lead + banner;
        let taken = was.lead + was.banner;
        let (cell, line) = if wanted >= taken {
            self.line_in_cell = 0;
            self.anchor_down(ctx, wanted - taken, render)
        } else {
            self.line_in_cell = 0;
            self.anchor_up(ctx, taken - wanted, render)
        };
        self.cell_index = cell;
        self.line_in_cell = line;
    }
}
