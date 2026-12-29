//! The diff of a file whose hunks can be staged one by one: a line for each hunk that says on
//! which side it is, a bar beside the chosen one, and how far a key moves.
//!
//! The place of the screen is a row of the diff, not a line of the terminal: a header is one
//! row, and a long text is one row however often it wraps.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use talaria_core::review::{DiffContent, HunkSide, ReviewFocus, ReviewKey, ReviewView, SidedDiff};

use super::{MIN_HEIGHT, MIN_WIDTH, SPLIT_HEIGHT, notice_rows, put_line};
use crate::diff_view::{DiffRenderOptions, DiffTints, hunk_row, number_columns};
use crate::history::sanitize;
use crate::theme::surfaces::{ViewStyles, tokens as t};
use crate::tool_cell::{ToolTheme, cut_to};

/// The columns of the bar and the space beside it.
const GUTTER: u16 = 2;

/// Rows and their heights in one width.
struct Rows<'a> {
    diff: SidedDiff<'a>,
    width: u16,
    height: usize,
    numbers: usize,
    options: DiffRenderOptions,
}

impl<'a> Rows<'a> {
    fn new(diff: SidedDiff<'a>, area: Rect, theme: ToolTheme, color: bool) -> Self {
        Self {
            diff,
            width: area.width,
            height: usize::from(area.height),
            numbers: number_columns(&diff.hunks.shown),
            options: DiffRenderOptions {
                width: area.width,
                indent: GUTTER,
                max_rows: Some(usize::from(area.height)),
                theme,
                color,
            },
        }
    }

    fn total(&self) -> usize {
        self.diff.hunks.row_count()
    }

    /// The hunk of a row, and the row inside it, where 0 is the header.
    fn place(&self, row: usize) -> (usize, usize) {
        let mut left = row;
        for (at, hunk) in self.diff.hunks.shown.iter().enumerate() {
            if left <= hunk.rows.len() {
                return (at, left);
            }
            left -= hunk.rows.len() + 1;
        }
        (self.diff.hunks.shown.len().saturating_sub(1), 0)
    }

    fn row_height(&self, row: usize) -> usize {
        let (at, inside) = self.place(row);
        let hunk = self.diff.hunks.shown.get(at);
        let line = inside.checked_sub(1).zip(hunk);
        line.map_or(1, |(line, hunk)| {
            hunk_row(
                hunk,
                line,
                self.numbers,
                &self.options,
                DiffTints::default(),
                false,
            )
            .len()
        })
    }

    /// The first row that is not whole on a screen of `lines` lines that starts with `top`.
    fn end(&self, top: usize, lines: usize) -> usize {
        let (mut row, mut used) = (top, 0);
        while row < self.total() {
            used += self.row_height(row);
            if used > lines {
                break;
            }
            row += 1;
        }
        row
    }

    /// The first row of a screen of `lines` lines whose last row is the one before `end`.
    fn start(&self, end: usize, lines: usize) -> usize {
        let (mut row, mut used) = (end, 0);
        while row > 0 {
            used += self.row_height(row - 1);
            if used > lines {
                break;
            }
            row -= 1;
        }
        row
    }

    fn header(&self, at: usize) -> usize {
        self.diff.hunks.first_row(at)
    }

    /// The rows of a hunk, its header included.
    fn end_of(&self, at: usize) -> usize {
        self.header(at + 1)
    }

    /// The first row to draw. After a change of the window the chosen hunk is still there.
    fn top(&self, choosing: bool) -> usize {
        let top = self.diff.top.min(self.total().saturating_sub(1));
        let (header, end) = (self.header(self.diff.chosen), self.end_of(self.diff.chosen));
        if choosing && (top >= end || header >= self.end(top, self.height)) {
            header
        } else {
            top
        }
    }

    fn moved(&self, key: ReviewKey) -> Option<ReviewKey> {
        let last = self.diff.hunks.shown.len().checked_sub(1)?;
        let top = self.top(true);
        let chosen = self.diff.chosen.min(last);
        let end = self.end(top, self.height);
        let half = (self.height / 2).max(1);
        // The end of the diff stays at the bottom of the screen.
        let lowest = self.start(self.total(), self.height);
        let (index, top) = match key {
            ReviewKey::Down if self.header(chosen) > top && self.end_of(chosen) > end => {
                (chosen, self.header(chosen))
            }
            ReviewKey::Down if self.end_of(chosen) > end => {
                let next = self.end(top, half).max(top + 1);
                (
                    chosen,
                    next.min(self.start(self.end_of(chosen), self.height))
                        .max(top + 1),
                )
            }
            ReviewKey::Down if chosen == last => (chosen, top),
            ReviewKey::Down => {
                let next = chosen + 1;
                let whole = self.end_of(next) <= end;
                (next, if whole { top } else { self.header(next) })
            }
            ReviewKey::Up if self.header(chosen) < top => (
                chosen,
                self.start(top, half).min(top - 1).max(self.header(chosen)),
            ),
            ReviewKey::Up if chosen == 0 => (0, top),
            ReviewKey::Up => {
                let next = chosen - 1;
                if self.header(next) >= top {
                    (next, top)
                } else {
                    let from = self.start(self.end_of(next), self.height);
                    (next, from.max(self.header(next)))
                }
            }
            ReviewKey::PageDown => {
                let to = end.max(top + 1).min(lowest.max(top));
                (if to == top { last } else { self.place(to).0 }, to)
            }
            ReviewKey::PageUp => {
                let to = self.start(top, self.height).min(top.saturating_sub(1));
                (self.place(to).0, to)
            }
            ReviewKey::Top => (0, 0),
            ReviewKey::Bottom => {
                let whole = self.header(last) >= lowest;
                (
                    last,
                    if whole {
                        lowest
                    } else {
                        lowest.max(self.header(last))
                    },
                )
            }
            _ => return None,
        };
        Some(ReviewKey::Hunk { index, top })
    }
}

/// What a key that moves means while the diff has the keys: which hunk it chooses and where the
/// screen goes. `None` for every other key and every other diff.
#[must_use]
pub fn review_hunk_step(
    view: &ReviewView<'_>,
    theme: &ToolTheme,
    area: Rect,
    key: ReviewKey,
) -> Option<ReviewKey> {
    let DiffContent::Hunks(diff) = &view.diff else {
        return None;
    };
    if *view.focus != ReviewFocus::DiffOnly || area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return None;
    }
    // Header, scope and footer, the notice, and the line with the name of the file.
    let mut height = area.height - 3 - notice_rows(view, area.width);
    if area.height >= SPLIT_HEIGHT {
        height -= height / 2;
    }
    let area = Rect::new(0, 0, area.width, height.saturating_sub(1));
    Rows::new(*diff, area, theme.clone(), false).moved(key)
}

/// What stands beside the name of the file.
pub(super) fn title(diff: &SidedDiff<'_>, choosing: bool) -> String {
    let all = diff.hunks.order.len();
    if choosing {
        return format!("hunk {} of {all}", diff.chosen + 1);
    }
    let staged = |(side, _): &&(HunkSide, usize)| *side == HunkSide::Staged;
    let staged = diff.hunks.order.iter().filter(staged).count();
    let hunks = if all == 1 { "hunk" } else { "hunks" };
    format!("{all} {hunks}, {staged} staged")
}

/// The colours of the hunks and of the lines in them.
pub(super) struct Look<'a> {
    pub theme: &'a ToolTheme,
    pub diff_theme: ToolTheme,
    pub tints: DiffTints,
    pub views: &'a ViewStyles,
}

pub(super) fn draw(
    diff: SidedDiff<'_>,
    choosing: bool,
    look: Look<'_>,
    area: Rect,
    buf: &mut Buffer,
) {
    let Look {
        theme,
        diff_theme,
        tints,
        views,
    } = look;
    let rows = Rows::new(diff, area, diff_theme, views.color());
    let strong = views.inline(t::REVIEW_HEADER, theme.title);
    let staged = views.inline(t::REVIEW_LABEL_SUCCESS, theme.glyph_ok);
    let quiet = views.inline(t::DIFF_HUNK, rows.options.theme.diff_hunk);
    let mut y = area.y;
    let mut row = rows.top(choosing);
    while y < area.bottom() && row < rows.total() {
        let (at, inside) = rows.place(row);
        let chosen = choosing && at == diff.chosen;
        let Some(hunk) = diff.hunks.shown.get(at) else {
            break;
        };
        if let Some(line) = inside.checked_sub(1) {
            let lines = hunk_row(hunk, line, rows.numbers, &rows.options, tints, true);
            for line in lines.iter().take(usize::from(area.bottom() - y)) {
                put_line(buf, area.x, y, line, area.width);
                if chosen {
                    let bar = Line::styled("\u{2503}", strong);
                    put_line(buf, area.x, y, &bar, 1);
                }
                y += 1;
            }
        } else {
            let is_staged =
                diff.hunks.order.get(at).map(|(side, _)| *side) == Some(HunkSide::Staged);
            let (mark, word) = if is_staged {
                ("\u{25cf} ", "staged")
            } else {
                ("\u{25cb} ", "not staged")
            };
            let word_style = if chosen {
                strong.add_modifier(Modifier::BOLD)
            } else {
                strong
            };
            let used = 6 + word.len();
            let room = usize::from(rows.width).saturating_sub(used);
            let line = Line::from(vec![
                Span::styled(if chosen { "\u{203a} " } else { "  " }, strong),
                Span::styled(mark, if is_staged { staged } else { quiet }),
                Span::styled(word, word_style),
                Span::raw("  "),
                Span::styled(cut_to(&sanitize(&hunk.header), room), quiet),
            ]);
            put_line(buf, area.x, y, &line, area.width);
            y += 1;
        }
        row += 1;
    }
}
