//! The time beside a message, and the date where the day changes.
//!
//! Neither is part of a cell's lines: they are painted over them, so the search, its marks and
//! every copy see the same text as without times. A cell only leaves blank rows for the date.

use ratatui::style::Style;
use ratatui::text::Line;
use talaria_core::local_zone::{LocalZone, day_text};
use talaria_core::session::{Cell, Cells, MessageTimes};

/// The columns of a time.
const CLOCK: u16 = 5;

/// The columns that a time takes from the text of a wide screen.
const ROOM: u16 = CLOCK + 2;

/// When the messages were said, and the zone they are shown in.
#[derive(Clone, Copy, Debug)]
pub struct PagerTimes<'a> {
    /// The times of the session's messages.
    pub times: &'a MessageTimes,
    /// The zone of this computer.
    pub zone: &'a LocalZone,
}

/// The times of all cells of the view.
#[derive(Clone, Copy, Debug)]
pub(super) struct Said<'a> {
    pub(super) own: PagerTimes<'a>,
    /// Those of the older part. Its cells have ids of their own.
    pub(super) older: Option<&'a MessageTimes>,
}

impl Said<'_> {
    pub(super) fn at(&self, cell: &Cell) -> Option<i64> {
        let id = match cell {
            Cell::User(cell) => cell.id,
            Cell::Assistant(cell) => cell.id,
            _ => return None,
        };
        let own = self.own.times.at(id);
        own.or_else(|| self.older.and_then(|times| times.at(id)))
    }

    /// The day of the last message before `end` that has a time.
    pub(super) fn day_before(&self, cells: &Cells<'_>, end: usize) -> Option<i64> {
        if self.own.times.is_empty() && self.older.is_none_or(MessageTimes::is_empty) {
            return None;
        }
        let found = (0..end.min(cells.len()))
            .rev()
            .find_map(|index| self.at(cells.get(index)?))?;
        Some(self.own.zone.day(found))
    }
}

/// How the rows of one cell are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowLayout {
    /// The columns the cell is drawn in.
    pub(super) width: u16,
    /// Blank rows above the first row of text.
    pub(super) lead: usize,
    /// Those of them that are there without a date.
    usual_lead: usize,
    at_ms: Option<i64>,
    /// The day that begins with this message, and its row.
    date: Option<(i64, usize)>,
    /// The first row says what is missing above.
    has_hole: bool,
}

impl RowLayout {
    /// A cell without a time. A blank row sets a prompt apart from what is above it.
    pub(super) fn plain(cell: &Cell, index: usize, width: u16) -> Self {
        let lead = usize::from(index > 0 && matches!(cell, Cell::User(_)));
        Self {
            lead,
            usual_lead: lead,
            ..Self::lines(width)
        }
    }

    /// Lines that are no cell.
    pub(super) fn lines(width: u16) -> Self {
        Self {
            width,
            lead: 0,
            usual_lead: 0,
            at_ms: None,
            date: None,
            has_hole: false,
        }
    }

    /// A cell with its time, if it has one.
    pub(super) fn of(
        times: Option<Said<'_>>,
        cells: &Cells<'_>,
        index: usize,
        width: u16,
        is_named: bool,
    ) -> Self {
        let Some(cell) = cells.get(index) else {
            return Self::lines(width);
        };
        let mut layout = Self::plain(cell, index, width);
        let Some((times, at_ms)) = times.and_then(|times| Some((times, times.at(cell)?))) else {
            return layout;
        };
        layout.at_ms = Some(at_ms);
        // Below 68 columns the name has a row of its own, and the time goes there. A little
        // above that the message is laid out the same way, so that no text loses room.
        layout.width = match width {
            68..=74 if is_named => 67,
            68.. => width - ROOM,
            _ => width,
        };
        let day = times.own.zone.day(at_ms);
        if times.day_before(cells, index) != Some(day) {
            let row = usize::from(index > 0);
            layout.date = Some((day, row));
            layout.lead = row + 2;
        }
        layout
    }

    /// The same rows below one that says what is missing above.
    pub(super) fn below_hole(mut self) -> Self {
        self.has_hole = true;
        self.lead += 1;
        if let Some((_, row)) = &mut self.date {
            *row += 1;
        }
        self
    }

    /// Whether `line` says what is missing above.
    pub(super) fn is_hole(&self, line: usize) -> bool {
        self.has_hole && line == 0
    }

    /// Whether the date of this cell is at or below row `first`.
    pub(super) fn shows_date_from(&self, first: usize) -> bool {
        self.date.is_some_and(|(_, row)| first <= row)
    }

    /// The row that carries the mark of a hit without a place in the text.
    pub(super) fn mark_row(&self) -> usize {
        self.lead - self.usual_lead
    }

    /// The date, if `line` is its row.
    pub(super) fn date_line(&self, line: usize, width: u16, style: Style) -> Option<Line<'static>> {
        let (day, _) = self.date.filter(|(_, row)| *row == line)?;
        let date = day_text(day);
        let framed = format!("\u{2500}\u{2500} {date} \u{2500}\u{2500}");
        let is_wide = framed.chars().count() <= usize::from(width);
        Some(Line::styled(if is_wide { framed } else { date }, style))
    }

    /// The time, if `line` is the first row of the message.
    pub(super) fn clock(&self, line: usize, zone: &LocalZone) -> Option<String> {
        (line == self.lead)
            .then_some(self.at_ms)?
            .map(|at_ms| zone.clock(at_ms))
    }
}

/// The column of a time at the right edge, if `used` columns of text leave room for it. Text
/// always goes first.
pub(super) fn clock_column(used: usize, width: u16) -> Option<u16> {
    let column = width.checked_sub(CLOCK)?;
    (used < usize::from(column)).then_some(column)
}
