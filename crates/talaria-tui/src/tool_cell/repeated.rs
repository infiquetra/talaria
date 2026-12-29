//! The one receipt for several calls of one tool of a tool server.

use ratatui::text::{Line, Span};
use talaria_core::session::{ToolCell, tool_view};

use super::{EXPLORED_SEPARATOR, GLYPH, ToolCellLines, clean, cut_to, text_width};

impl ToolCellLines {
    /// The one receipt that stands for `calls`, such as `✓ Lab · echo · 12 calls`, or
    /// `… Lab · echo · 5 calls` while the run is `open`.
    ///
    /// It is always one row. The number comes last and is never cut: a name that is too long
    /// loses its end instead. The receipt names the tool and says nothing about what it did,
    /// because a tool of a server can change things outside.
    #[must_use]
    pub fn repeated_lines(
        &self,
        calls: &[&ToolCell],
        width: u16,
        open: bool,
    ) -> Vec<Line<'static>> {
        let Some(first) = calls.first() else {
            return Vec::new();
        };
        let theme = &self.options.theme;
        let (width, indent) = self.receipt_columns(width);
        let (mark, glyph) = if open {
            ("\u{2026}", theme.glyph_running)
        } else {
            ("\u{2713}", theme.glyph_ok)
        };
        let mark = if self.conversation { mark } else { GLYPH };
        let count = match calls.len() {
            1 => "1 call".to_owned(),
            calls => format!("{calls} calls"),
        };
        let mut row = vec![Span::styled(mark, glyph), Span::raw(" ")];
        let taken = text_width(mark) + 1 + text_width(EXPLORED_SEPARATOR) + text_width(&count);
        let room = width.saturating_sub(taken);
        // One column holds nothing of a name but the mark of the cut.
        if room >= 2 {
            row.push(Span::styled(
                cut_to(&clean(&tool_view(first).title), room),
                theme.title,
            ));
            row.push(Span::styled(EXPLORED_SEPARATOR, theme.meta));
        }
        row.push(Span::styled(count, theme.meta));
        self.finish_receipt(vec![Line::from(row)], width, indent)
    }
}
