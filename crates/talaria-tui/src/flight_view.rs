//! Read-only view of a failed turn. The app owns the report and its lifetime.
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
    widgets::{Clear, Widget},
};

use crate::{
    chrome,
    history::word_wrapped,
    keys::{Key, KeyCode, KeyKind, Mods},
    theme::surfaces::{ViewStyles, tokens as t},
};

#[derive(Default)]
pub struct FlightView {
    offset: usize,
    page: usize,
}

impl FlightView {
    /// All input stays in the viewer. Only Escape requests a return to the failure card.
    pub fn handle(&mut self, key: Key) -> bool {
        if key.kind != KeyKind::Press || key.mods != Mods::default() {
            return false;
        }
        self.offset = match key.code {
            KeyCode::Esc => return true,
            KeyCode::Up => self.offset.saturating_sub(1),
            KeyCode::Down => self.offset.saturating_add(1),
            KeyCode::PageUp => self.offset.saturating_sub(self.page),
            KeyCode::PageDown => self.offset.saturating_add(self.page),
            KeyCode::Home => 0,
            KeyCode::End => usize::MAX,
            _ => self.offset,
        };
        false
    }

    pub fn draw(&mut self, report: &str, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
        if area.is_empty() {
            return;
        }
        Clear.render(area, buf);
        let row = |y| Rect::new(area.x, y, area.width, 1);
        chrome::header(
            views,
            "What happened? · Local flight recording",
            t::DIALOG_TITLE,
            Style::new().add_modifier(Modifier::BOLD),
        )
        .render(row(area.y), buf);
        self.page = usize::from(area.height.saturating_sub(2));
        // The report is bounded. Wrap sanitized text before measuring the scroll range so
        // wide glyphs and long wire frames remain reachable after a resize.
        let lines = word_wrapped(report, area.width);
        self.offset = self.offset.min(lines.len().saturating_sub(self.page));
        let style = views.style(t::DIALOG_TEXT, Style::new());
        for (i, line) in lines
            .into_iter()
            .skip(self.offset)
            .take(self.page)
            .enumerate()
        {
            Line::styled(line, style).render(row(area.y + 1 + i as u16), buf);
        }
        if area.height > 1 {
            chrome::hints(
                views,
                "Esc return · ↑ ↓ scroll · PgUp PgDn page · Home / End jump",
                t::DIALOG_MUTED,
                Style::new().add_modifier(Modifier::DIM),
            )
            .render(row(area.bottom() - 1), buf);
        }
        views.finish(area, buf, t::DIALOG_BACKGROUND, true);
    }
}
