use super::{columns, put};
use crate::chrome;
use crate::theme::surfaces::{ViewStyles, tokens as t};
use ratatui::{buffer::Buffer, layout::Rect, style::Style};
use talaria_core::cron::ListView;

pub(super) fn draw(view: &ListView, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
    let muted = views.style(t::LIST_MUTED, Style::default());
    let mut row = 0;
    if let Some(filter) = &view.filter {
        put(buf, area, row, &format!("Filter: {filter}"), muted);
        row += 1;
    }
    if let Some(status) = &view.status {
        put(buf, area, row, status, muted);
        row += 1;
    }
    let width = usize::from(area.width);
    let widths = if width >= 100 {
        vec![28, 22, 36, width - 89]
    } else {
        vec![width.saturating_sub(44), 18, 24]
    };
    let headers = ["Name", "Schedule", "State", "Last run"];
    put(
        buf,
        area,
        row,
        &columns(
            &headers
                .iter()
                .zip(&widths)
                .map(|(v, w)| (*v, *w))
                .collect::<Vec<_>>(),
        ),
        views.style(t::CRON_ACCENT, crate::theme::legacy::cron_accent()),
    );
    row += 1;
    let capacity = usize::from(area.height.saturating_sub(row));
    let start = view
        .selected
        .unwrap_or(0)
        .saturating_sub(capacity.saturating_sub(1));
    for (index, job) in view.rows.iter().enumerate().skip(start).take(capacity) {
        let values = [&job.name, &job.schedule, &job.state, &job.last_run];
        let line = columns(
            &values
                .iter()
                .zip(&widths)
                .map(|(v, w)| (v.as_str(), *w))
                .collect::<Vec<_>>(),
        );
        let selected = view.selected == Some(index);
        let style = if selected {
            views.style(t::CRON_SELECTED, crate::theme::legacy::cron_selected())
        } else {
            views.style(t::LIST_ROW, Style::default())
        };
        put(buf, area, row, &line, style);
        if selected {
            chrome::selected_row(
                buf,
                Rect::new(area.x, area.y + row, area.width, 1),
                views,
                t::CRON_SELECTED,
            );
        }
        row += 1;
    }
}
