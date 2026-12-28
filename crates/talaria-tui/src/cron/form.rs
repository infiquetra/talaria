use super::put;
use crate::chrome;
use crate::composer::wrap::{display_width, wrap};
use crate::theme::surfaces::{ViewStyles, tokens as t};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};
use talaria_core::cron::{FormField, FormView};

/// The rows of the form, wrapped to the width of the screen so that nothing is cut.
struct Rows {
    width: usize,
    rows: Vec<(String, Style)>,
}

impl Rows {
    fn add(&mut self, text: &str, style: Style) {
        let clean = crate::history::sanitize(text);
        for row in wrap(&clean, self.width) {
            self.rows
                .push((clean[row.start..row.end].to_owned(), style));
        }
    }

    /// One line of a value. With a cursor it answers where that is on the screen, for which one
    /// cell stays free at the end of each row.
    fn value(
        &mut self,
        prefix: &str,
        value: &str,
        style: Style,
        cursor: Option<usize>,
    ) -> Option<(usize, usize)> {
        let before: String = value.chars().take(cursor.unwrap_or(0)).collect();
        let at = prefix.len() + crate::history::sanitize(&before).len();
        let text = format!("{prefix}{}", crate::history::sanitize(value));
        let first = self.rows.len();
        let mut found = None;
        for (index, row) in wrap(&text, self.width.saturating_sub(1)).iter().enumerate() {
            if cursor.is_some()
                && row.start <= at
                && let Some(before) = text.get(row.start..at)
            {
                found = Some((first + index, display_width(before)));
            }
            self.rows.push((text[row.start..row.end].to_owned(), style));
        }
        found
    }
}

pub(super) fn draw(view: &FormView, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
    let height = usize::from(area.height);
    let mut lines = Rows {
        width: usize::from(area.width),
        rows: Vec::new(),
    };
    let mut cursor = None;
    let mut target_rows = 0..0;
    let mut focused = 0..0;
    let accent = views.style(
        t::CRON_ACCENT,
        crate::theme::legacy::cron_accent().add_modifier(Modifier::BOLD),
    );
    let input = views.style(t::CRON_INPUT, Style::default());
    let hint_style = views.style(t::CRON_HINT, crate::theme::legacy::cron_hint());
    for line in &view.head {
        lines.add(line, hint_style);
    }
    for field in &view.fields {
        let has_focus = field.field == view.focus;
        let style = if has_focus { accent } else { input };
        let first = lines.rows.len();
        for (index, value) in field.value.split('\n').enumerate() {
            let prefix = if index == 0 {
                format!("{}: ", field.label)
            } else {
                "  ".to_owned()
            };
            let column = view
                .cursor
                .filter(|(line, _)| has_focus && *line == index)
                .map(|(_, column)| column);
            let found = lines.value(&prefix, value, style, column);
            cursor = cursor.or(found);
        }
        if field.field == FormField::Deliver {
            for (index, (target, selectable)) in view.targets.iter().enumerate() {
                let start = lines.rows.len();
                let chosen = index == view.deliver_index;
                lines.add(
                    &format!(
                        "{} {}{}",
                        if chosen { ">" } else { " " },
                        target,
                        if *selectable { "" } else { " (unavailable)" }
                    ),
                    if *selectable {
                        style
                    } else {
                        views.style(t::LIST_DISABLED, style)
                    },
                );
                if has_focus && chosen {
                    target_rows = start..lines.rows.len();
                }
            }
        }
        if let Some(hint) = &field.hint {
            lines.add(hint, hint_style);
        }
        if let Some(error) = &field.error {
            lines.add(
                error,
                views.style(t::CRON_ERROR, crate::theme::legacy::cron_error()),
            );
        }
        if has_focus {
            focused = first..lines.rows.len();
        }
    }
    let mut status = Rows {
        width: lines.width,
        rows: Vec::new(),
    };
    for line in &view.status {
        status.add(
            line,
            views.style(t::CRON_WARNING, crate::theme::legacy::cron_warning()),
        );
    }
    // What Hermes answered stays on the screen, also under a prompt that is longer than it.
    let status_height = if lines.rows.len() + status.rows.len() <= height {
        status.rows.len()
    } else {
        status
            .rows
            .len()
            .min(height.saturating_sub(4).max(height / 2))
    };
    let room = height - status_height;
    let row_in_focus = if target_rows.is_empty() {
        cursor.map_or(focused.start, |(row, _)| row)
    } else {
        target_rows.end - 1
    };
    let mut start = row_in_focus.saturating_sub(room.saturating_sub(2));
    if focused.len() <= room {
        start = start
            .max(focused.end.saturating_sub(room))
            .min(focused.start);
    }
    for (row, (line, style)) in lines.rows.iter().enumerate().skip(start).take(room) {
        let y = (row - start) as u16;
        put(buf, area, y, line, *style);
        if let Some((_, x)) = cursor.filter(|(at, x)| *at == row && *x < usize::from(area.width)) {
            buf[(area.x + x as u16, area.y + y)].set_style(views.style(
                t::CRON_SELECTED,
                style.patch(crate::theme::legacy::cron_selected()),
            ));
        }
        if target_rows.contains(&row) {
            chrome::selected_row(
                buf,
                Rect::new(area.x, area.y + y, area.width, 1),
                views,
                t::CRON_SELECTED,
            );
        }
    }
    let below = lines.rows.len().saturating_sub(start).min(room);
    for (row, (line, style)) in status.rows.iter().take(status_height).enumerate() {
        put(buf, area, (below + row) as u16, line, *style);
    }
}
