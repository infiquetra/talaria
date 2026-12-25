//! A list that is longer than its panel: which part of it is on the screen.
use ratatui::layout::Rect;
use std::ops::Range;
use unicode_width::UnicodeWidthStr;

/// The rows of the screen that a list has, of which `room` are shown.
pub(super) struct Window {
    first: usize,
    room: usize,
}

impl Window {
    /// The selected rows are in the middle, except at both ends of the list.
    pub(super) fn new(all: usize, chosen: &Range<usize>, room: usize) -> Self {
        let middle = (chosen.start + chosen.end) / 2;
        let last = all.saturating_sub(room);
        let first = middle.saturating_sub(room / 2).min(last);
        Self { first, room }
    }

    /// The rows of the list that are on the screen, of `all` there are.
    pub(super) fn shown(&self, all: usize) -> Range<usize> {
        self.first..all.min(self.first + self.room)
    }

    /// Where these rows of the list are drawn, or `None` when they are not all on the screen.
    pub(super) fn place(&self, rows: &Range<usize>, area: Rect) -> Option<Rect> {
        let is_shown = rows.start >= self.first && rows.end <= self.first + self.room;
        is_shown.then(|| Rect {
            y: area.y + (rows.start - self.first) as u16,
            height: rows.len() as u16,
            ..area
        })
    }
}

/// `text` in a column of `width` cells.
pub(super) fn pad(text: &str, width: usize) -> String {
    let text = super::clean(text, width as u16);
    let gap = width.saturating_sub(text.width());
    text + &" ".repeat(gap)
}

/// The same at the right end of the column.
pub(super) fn pad_left(text: &str, width: usize) -> String {
    let text = super::clean(text, width as u16);
    " ".repeat(width.saturating_sub(text.width())) + &text
}
