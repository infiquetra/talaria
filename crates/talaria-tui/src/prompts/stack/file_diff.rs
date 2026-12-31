//! A read-only view of the change that belongs to one approval.

use super::{Card, Content, PromptStack, approval_command_row, bounded_source};
use crate::history::wrap_lines;
use crate::keys::{Key, KeyCode, KeyKind};
use crate::theme::surfaces::{ViewStyles, tokens as t};
use crate::tool_cell::ToolTheme;
use ratatui::{buffer::Buffer, layout::Rect, style::Style, text::Line};
use talaria_core::session::{PromptCell, PromptKind};

#[derive(Default)]
pub(super) struct Reader {
    scroll: usize,
    page: usize,
}

impl Reader {
    /// Nothing typed while reading can select an answer. Only a fresh Escape closes the reader.
    pub(super) fn handle_key(&mut self, key: Key) -> bool {
        if key.kind == KeyKind::Release || key.mods != Default::default() {
            return false;
        }
        self.scroll = match key.code {
            KeyCode::Esc => return key.kind == KeyKind::Press,
            KeyCode::Up => self.scroll.saturating_sub(1),
            KeyCode::Down => self.scroll.saturating_add(1),
            KeyCode::PageUp => self.scroll.saturating_sub(self.page),
            KeyCode::PageDown => self.scroll.saturating_add(self.page),
            KeyCode::Home => 0,
            KeyCode::End => usize::MAX,
            _ => return false,
        };
        false
    }
}

impl PromptStack {
    pub fn shows_file_diff(&self) -> bool {
        matches!(self.cards.first().map(|c| &c.content), Some(Content::Prompt(cell))
            if cell.kind == PromptKind::Approval && cell.context.file_diff.is_some())
    }

    pub fn reading_file_diff(&self) -> bool {
        self.cards.first().is_some_and(|card| card.reader.is_some())
    }

    pub fn draw_file_diff(&mut self, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
        let Some(Card {
            content: Content::Prompt(cell),
            reader: Some(reader),
            ..
        }) = self.cards.first_mut()
        else {
            return;
        };
        let Some(change) = &cell.context.file_diff else {
            return;
        };
        if area.is_empty() {
            return;
        }
        let (title, token) = if change.partial {
            ("Partial diff · middle omitted by Hermes", t::DIALOG_WARNING)
        } else {
            ("Proposed file change", t::DIALOG_TITLE)
        };
        buf.set_stringn(
            area.x,
            area.y,
            title,
            area.width.into(),
            views.style(token, Style::default()).bold(),
        );
        reader.page = usize::from(area.height.saturating_sub(2));
        let lines = lines(cell, views, area.width, false);
        reader.scroll = reader.scroll.min(lines.len().saturating_sub(reader.page));
        for (index, line) in lines
            .iter()
            .skip(reader.scroll)
            .take(reader.page)
            .enumerate()
        {
            buf.set_line(area.x, area.y + 1 + index as u16, line, area.width);
        }
        if area.height > 1 {
            let hint = format!(
                "Esc back · ↑↓ scroll · PgUp/PgDn · Home/End · {}/{}",
                (reader.scroll + reader.page).min(lines.len()),
                lines.len()
            );
            buf.set_stringn(
                area.x,
                area.bottom() - 1,
                hint,
                area.width.into(),
                views.style(t::DIALOG_MUTED, Style::default()),
            );
        }
        views.finish(area, buf, t::DIALOG_BACKGROUND, true);
    }
}

/// Hermes can cut the middle of a hunk, so the header counts may no longer describe the rows.
/// Keep every supplied marker and line in order, including the tail after the cut.
pub(super) fn lines(
    cell: &PromptCell,
    views: &ViewStyles,
    width: u16,
    preview: bool,
) -> Vec<Line<'static>> {
    let Some(change) = &cell.context.file_diff else {
        return Vec::new();
    };
    let palette = views.diff_theme(ToolTheme::default());
    let source = |text| {
        if preview {
            bounded_source(text, width).0
        } else {
            text
        }
    };
    let command = cell.command.as_deref().unwrap_or_default();
    let (first, excerpt) = command.split_once('\n').unwrap_or((command, ""));
    let hash = excerpt
        .split('\n')
        .next()
        .filter(|line| line.contains(" bytes, sha256 "));
    let mut rows = Vec::new();
    // Stock Hermes sends "operation path", possibly a size and hash, then a shorter copy
    // of the change in the command. Keep the operation and hash, and show the diff once.
    if (first.starts_with("write_file ") || first.starts_with("patch "))
        && first.ends_with(&change.path)
        && (hash.is_some()
            || excerpt.starts_with("@@")
            || excerpt.starts_with("*** Begin Patch")
            || excerpt.is_empty())
    {
        rows.push(Line::styled(
            approval_command_row(source(first)),
            palette.diff_file,
        ));
        if let Some(hash) = hash {
            rows.push(Line::styled(
                approval_command_row(source(hash)),
                palette.diff_note,
            ));
        }
    } else {
        rows.push(Line::styled(
            approval_command_row(source(&change.path)),
            palette.diff_file,
        ));
        for line in source(command).split('\n').filter(|line| !line.is_empty()) {
            rows.push(Line::styled(approval_command_row(line), palette.diff_note));
        }
    }
    let mut rows = wrap_lines(rows, width);
    for line in source(&change.diff).split('\n') {
        let (marker, style) = match line.as_bytes().first() {
            Some(b'+') => ("+", palette.diff_added),
            Some(b'-') => ("-", palette.diff_removed),
            Some(b'@') => ("", palette.diff_hunk),
            _ => ("", palette.diff_context),
        };
        // Keep the sign on a wrapped continuation, even without colour.
        let text = approval_command_row(&line[marker.len()..]);
        for mut row in wrap_lines(
            vec![Line::styled(text, style)],
            width.saturating_sub(marker.len() as u16),
        ) {
            if !marker.is_empty() {
                row.spans.insert(0, marker.into());
            }
            rows.push(row);
        }
        if preview && rows.len() > super::DRAWN_LINE_CAP {
            rows.truncate(super::DRAWN_LINE_CAP);
            rows.push(Line::styled("… more lines", palette.diff_note));
            break;
        }
    }
    rows
}
