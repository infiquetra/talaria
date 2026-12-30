//! Per-cell render cache for final transcript cells. Issue 222.
//!
//! A final cell never changes, so its rendered lines are kept by cell id, entry position,
//! layout and detail level.
//! A cell that is still live is drawn again every time, because it may still grow.
//!
//! Movement and drawing share the same rendered lines.

use std::{borrow::Cow, collections::HashMap};

use ratatui::style::Style;
use ratatui::text::Line;
use talaria_core::session::{Cell, CellId, Cells};

use super::render::Details;
use super::times::RowLayout;
use crate::history::{CellLines, sanitize_line};

/// The rendered lines of the cells of one session.
#[derive(Debug, Default)]
pub struct Document {
    drawn: HashMap<(CellId, usize, RowLayout, u8), Vec<Line<'static>>>,
}

impl Document {
    /// An empty document.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Forget every rendered cell.
    pub fn clear(&mut self) {
        self.drawn.clear();
    }

    /// The lines of one cell, with the blank lines that separate it from the one before.
    ///
    /// The blank lines belong to the cell, so a position inside a cell can point at them.
    pub fn cell_lines(
        &mut self,
        cell: &Cell,
        index: usize,
        layout: RowLayout,
        details: Details,
        tool: &dyn CellLines,
        own: &dyn CellLines,
    ) -> Cow<'_, [Line<'static>]> {
        // A tool cell is drawn by the renderer the application passes in, so the unit that owns
        // the tool form can take it over. Every other known cell is drawn by the pager.
        let render: &dyn CellLines = if matches!(cell, Cell::Tool(_)) {
            tool
        } else {
            own
        };
        let make = || Self::prepare(cell, layout, details, render);
        if cell.is_final()
            && let Some(id) = cell_id(cell)
        {
            // Workspace histories can reuse an id at another position.
            let key = (id, index, layout, detail_key(details));
            Cow::Borrowed(self.drawn.entry(key).or_insert_with(make))
        } else {
            Cow::Owned(make())
        }
    }

    /// Prepare display-safe lines once, including the cell's hanging space.
    fn prepare(
        cell: &Cell,
        layout: RowLayout,
        details: Details,
        render: &dyn CellLines,
    ) -> Vec<Line<'static>> {
        let mut lines = render.lines(cell, layout.width);
        // No raw escape byte from a cell may reach the terminal.
        for line in &mut lines {
            *line = sanitize_line(std::mem::take(line));
        }
        if details == Details::Compact
            && matches!(cell, Cell::Tool(_))
            && !has_compact_marker(&lines)
            && !counts_hidden_lines(&lines)
        {
            let body = lines.len().saturating_sub(1);
            let mut compact = vec![lines.first().cloned().unwrap_or_default()];
            let rest = match body {
                0 => render.left_out(cell, layout.width),
                body => Some(format!("+{body} lines")),
            };
            compact.extend(rest.map(|rest| Line::styled(format!(" ({rest})"), Style::default())));
            lines = compact;
        }
        lines.splice(0..0, std::iter::repeat_n(Line::default(), layout.lead));
        lines
    }

    /// The bottom position using the same renderers as the visible document.
    pub fn rendered_bottom_snap(
        &mut self,
        cells: Cells<'_>,
        height: u16,
        layout: impl Fn(usize) -> RowLayout,
        details: Details,
        tool: &dyn CellLines,
        own: &dyn CellLines,
    ) -> (usize, usize) {
        let mut remaining = usize::from(height).max(1);
        for index in (0..cells.len()).rev() {
            let Some(cell) = cells.get(index) else {
                continue;
            };
            let count = self
                .cell_lines(cell, index, layout(index), details, tool, own)
                .len();
            if count >= remaining {
                return (index, count - remaining);
            }
            remaining -= count;
        }
        (0, 0)
    }
}

/// The identity of a cell.
fn cell_id(cell: &Cell) -> Option<CellId> {
    match cell {
        Cell::User(inner) => Some(inner.id),
        Cell::Assistant(inner) => Some(inner.id),
        Cell::Reasoning(inner) => Some(inner.id),
        Cell::Tool(inner) => Some(inner.id),
        Cell::Notice(inner) => Some(inner.id),
        Cell::Prompt(inner) => Some(inner.id),
        // While the turn runs its id is only the next free one, and its texts still change.
        Cell::Council(inner) => (!inner.is_live()).then_some(inner.id),
        Cell::Shell(_) | Cell::Side(_) | Cell::HermesCommand(_) | Cell::Background(_) => None,
    }
}

/// The detail level as a key. The level has only two values.
fn detail_key(details: Details) -> u8 {
    match details {
        Details::Expanded => 0,
        Details::Compact => 1,
    }
}

/// Whether the lines already say how many lines the body hides.
fn counts_hidden_lines(lines: &[Line<'static>]) -> bool {
    lines.iter().any(|line| {
        let text: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        text.contains('+') && text.contains(" lines")
    })
}

/// Whether the lines already carry the compact marker of a hidden body.
fn has_compact_marker(lines: &[Line<'static>]) -> bool {
    let Some(last) = lines.last() else {
        return false;
    };
    let text: String = last
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    text.starts_with(" (+") && text.ends_with(" lines)")
}
