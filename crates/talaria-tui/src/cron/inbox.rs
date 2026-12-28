use super::{columns, put};
use crate::chrome;
use crate::theme::surfaces::{ViewStyles, tokens as t};
use ratatui::{buffer::Buffer, layout::Rect, style::Style};
use talaria_core::cron::InboxView;

const UNREAD: &str = "●";

pub(super) fn draw(view: &InboxView, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
    let muted = views.style(t::LIST_MUTED, Style::default());
    let accent = views.style(t::CRON_ACCENT, crate::theme::legacy::cron_accent());
    let mut row = 0;
    if let Some(status) = &view.status {
        put(buf, area, row, status, muted);
        row += 1;
    }
    let width = usize::from(area.width);
    let name = if width >= 100 { 28 } else { 18 };
    // The mark, "365d 23h ago" and three gaps take what the name and the preview do not.
    let widths = [1, name, 12, width.saturating_sub(name + 16)];
    let line = |values: [&str; 4]| {
        let values: Vec<_> = values.into_iter().zip(widths).collect();
        columns(&values)
    };
    put(
        buf,
        area,
        row,
        &line(["", "Job", "When", "Preview"]),
        accent,
    );
    row += 1;
    let capacity = usize::from(area.height.saturating_sub(row));
    let start = view
        .selected
        .unwrap_or(0)
        .saturating_sub(capacity.saturating_sub(1));
    for (index, run) in view.rows.iter().enumerate().skip(start).take(capacity) {
        let mark = if run.unread { UNREAD } else { "" };
        let selected = view.selected == Some(index);
        let style = if selected {
            views.style(t::CRON_SELECTED, crate::theme::legacy::cron_selected())
        } else {
            views.style(t::LIST_ROW, Style::default())
        };
        let text = line([mark, &run.name, &run.when, &run.preview]);
        put(buf, area, row, &text, style);
        let place = Rect::new(area.x, area.y + row, area.width, 1);
        if selected {
            chrome::selected_row(buf, place, views, t::CRON_SELECTED);
        } else if run.unread {
            buf.set_style(Rect { width: 1, ..place }, accent);
        }
        row += 1;
    }
}
