use super::{clipped, columns, put};
use crate::chrome;
use crate::history::sanitize;
use crate::theme::surfaces::{ViewStyles, tokens as t};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Paragraph, Widget, Wrap},
};
use talaria_core::cron::{CardFocus, DetailView, RunsView};

pub(super) fn draw(view: &DetailView, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
    let accent = views.style(t::CRON_ACCENT, crate::theme::legacy::cron_accent());
    let label_style = views.style(t::PICKER_DETAIL_LABEL, Style::default());
    let value_style = views.style(t::PICKER_DETAIL_VALUE, Style::default());
    if let Some(card) = &view.run_card {
        let mut lines = field_lines(card)
            .into_iter()
            .map(|(label, value)| {
                Line::from(vec![
                    Span::styled(sanitize(&label).into_owned(), label_style),
                    Span::styled(sanitize(&value).into_owned(), value_style),
                ])
            })
            .collect::<Vec<_>>();
        let selected = view.run_scroll.min(lines.len().saturating_sub(1));
        let Some(selected_line) = lines.get_mut(selected) else {
            return;
        };
        selected_line.style = views.style(t::CRON_SELECTED, crate::theme::legacy::cron_selected());
        let row_count = |line: &Line<'_>| {
            Paragraph::new(line.clone())
                .wrap(Wrap { trim: false })
                .line_count(area.width)
        };
        let selected_start: usize = lines[..selected].iter().map(row_count).sum();
        let rows_through_selection = selected_start + row_count(&lines[selected]);
        let scroll = rows_through_selection.saturating_sub(usize::from(area.height));
        let scroll = u16::try_from(scroll).unwrap_or(u16::MAX);
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0))
            .render(area, buf);
        let start = selected_start.saturating_sub(usize::from(scroll));
        let end = rows_through_selection
            .saturating_sub(usize::from(scroll))
            .min(usize::from(area.height));
        for row in start..end {
            chrome::selected_row(
                buf,
                Rect::new(area.x, area.y + row as u16, area.width, 1),
                views,
                t::CRON_SELECTED,
            );
        }
        return;
    }
    let lines = field_lines(&view.fields);
    let field_height = usize::from(area.height.saturating_sub(3)) / 2;
    put(
        buf,
        area,
        0,
        "Details",
        if view.focus == CardFocus::Fields {
            accent
        } else {
            views.style(t::LIST_HEADER, Style::default())
        },
    );
    for (row, (label, value)) in lines
        .iter()
        .skip(view.fields_scroll)
        .take(field_height)
        .enumerate()
    {
        let row = row as u16 + 1;
        put(buf, area, row, &format!("{label}{value}"), value_style);
        let label_width = Line::raw(clipped(label, usize::from(area.width))).width() as u16;
        buf.set_style(Rect::new(area.x, area.y + row, label_width, 1), label_style);
    }
    let mut row = field_height as u16 + 1;
    put(
        buf,
        area,
        row,
        "Recent runs",
        if view.focus == CardFocus::History {
            accent
        } else {
            views.style(t::LIST_HEADER, Style::default())
        },
    );
    row += 1;
    match &view.runs {
        RunsView::Loading => put(
            buf,
            area,
            row,
            "Loading runs…",
            views.style(t::LIST_EMPTY, Style::default()),
        ),
        RunsView::Empty => put(
            buf,
            area,
            row,
            "No runs yet.",
            views.style(t::LIST_EMPTY, Style::default()),
        ),
        RunsView::Unavailable(text) => {
            let below = Rect {
                y: area.y.saturating_add(row),
                height: area.height.saturating_sub(row),
                ..area
            };
            Paragraph::new(sanitize(text).into_owned())
                .style(views.style(t::CRON_WARNING, Style::default()))
                .wrap(Wrap { trim: false })
                .render(below, buf);
        }
        RunsView::Failed(text) => put(
            buf,
            area,
            row,
            text,
            views.style(t::CRON_ERROR, Style::default()),
        ),
        RunsView::Rows {
            pending,
            rows,
            selected,
        } => {
            if let Some(text) = pending {
                put(
                    buf,
                    area,
                    row,
                    text,
                    views.style(t::LIST_MUTED, Style::default()),
                );
                row += 1;
            }
            let capacity = usize::from(area.height.saturating_sub(row));
            let start = selected
                .unwrap_or(0)
                .saturating_sub(capacity.saturating_sub(1));
            for (index, run) in rows.iter().enumerate().skip(start).take(capacity) {
                let line = columns(&[
                    (&run.start, 12),
                    (&run.status, 24),
                    (&run.duration, 9),
                    (&run.tokens, 18),
                    (&run.title, usize::from(area.width).saturating_sub(67)),
                ]);
                let focused = *selected == Some(index) && view.focus == CardFocus::History;
                let style = if focused {
                    views.style(t::CRON_SELECTED, crate::theme::legacy::cron_selected())
                } else {
                    views.style(t::LIST_ROW, Style::default())
                };
                put(buf, area, row, &line, style);
                if focused {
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
    }
}
fn field_lines(fields: &[(String, Vec<String>)]) -> Vec<(String, String)> {
    let mut lines = Vec::new();
    for (label, values) in fields {
        let mut values = values.iter();
        let first = values
            .next()
            .map_or_else(String::new, |value| format!(" {value}"));
        lines.push((format!("{label}:"), first));
        lines.extend(values.map(|value| (String::new(), format!("  {value}"))));
    }
    lines
}
