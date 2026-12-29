//! The part of a session list that is on the screen, and the line that says what is not.

use ratatui::layout::Rect;

use super::draw::columns;

/// Below this many lines the notice row says it, when nothing else stands there.
const MIN_LINES: usize = 3;

/// Which lines of a list are on the screen.
pub(super) struct Window {
    /// The first line on the screen.
    pub(super) offset: usize,
    /// How many lines the list gets.
    pub(super) height: usize,
    mark: Option<Mark>,
}

/// The sessions on the screen, counted without headings and other lines.
struct Mark {
    first: usize,
    last: usize,
    total: usize,
    /// Hermes has more of them than are loaded.
    has_more: bool,
    is_in_list: bool,
}

/// The lines of a list from the top down.
pub(super) struct Lines<'a> {
    /// Whether each line is a session that can be chosen.
    pub(super) are_sessions: &'a [bool],
    pub(super) cursor: Option<usize>,
    /// Whether the line below the cursor belongs to it, and is shown when there is room.
    pub(super) has_tail: bool,
    /// Whether Hermes has more sessions than these.
    pub(super) has_more: bool,
}

impl Lines<'_> {
    /// The smallest offset that keeps the selected line in view.
    fn offset(&self, height: usize) -> usize {
        self.cursor.map_or(0, |cursor| {
            (cursor + 1 + usize::from(self.has_tail))
                .saturating_sub(height)
                .min(cursor)
        })
    }

    fn sessions(&self, lines: std::ops::Range<usize>) -> usize {
        let end = lines.end.min(self.are_sessions.len());
        self.are_sessions[lines.start.min(end)..end]
            .iter()
            .filter(|is_session| **is_session)
            .count()
    }
}

impl Window {
    /// Lay the lines out in `height` rows. `has_spare` says that the notice row is free.
    pub(super) fn new(lines: &Lines<'_>, height: u16, has_spare: bool) -> Self {
        let height = usize::from(height);
        let total = lines.sessions(0..lines.are_sessions.len());
        let offset = lines.offset(height);
        let whole = Self {
            offset,
            height,
            mark: None,
        };
        let is_all_shown = lines.sessions(offset..offset + height) == total;
        if total == 0 || height == 0 || (is_all_shown && !lines.has_more) {
            return whole;
        }
        let is_in_list = height >= MIN_LINES || !has_spare;
        if is_in_list && height == 1 {
            // The one row is for the selected session.
            return whole;
        }
        let height = height - usize::from(is_in_list);
        let offset = lines.offset(height);
        let above = lines.sessions(0..offset);
        let shown = lines.sessions(offset..offset + height);
        Self {
            offset,
            height,
            mark: (shown > 0).then_some(Mark {
                first: above + 1,
                last: above + shown,
                total,
                has_more: lines.has_more,
                is_in_list,
            }),
        }
    }

    /// The text about the rows that are not on the screen, and its row. `spare` is the notice row.
    pub(super) fn mark(&self, rows: Rect, spare: u16) -> Option<(String, u16)> {
        let mark = self.mark.as_ref()?;
        let y = if mark.is_in_list {
            rows.y + self.height as u16
        } else {
            spare
        };
        Some((mark.text(usize::from(rows.width).saturating_sub(1)), y))
    }
}

impl Mark {
    fn text(&self, width: usize) -> String {
        let plus = if self.has_more { "+" } else { "" };
        let rows = format!("Rows {}–{} of {}{plus}", self.first, self.last, self.total);
        let (is_above, is_below) = (self.first > 1, self.last < self.total);
        let words = |above: &str, below: &str, between: &str| {
            let rest: Vec<&str> = [(is_above, above), (is_below, below)]
                .into_iter()
                .filter_map(|(is_hidden, text)| is_hidden.then_some(text))
                .collect();
            if rest.is_empty() {
                rows.clone()
            } else {
                format!("{rows} · {}", rest.join(between))
            }
        };
        let long = words("More above", "More below", " · ");
        if columns(&long) <= width {
            return long;
        }
        words("↑", "↓", "")
    }
}
