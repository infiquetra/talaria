use crate::chrome;
use crate::theme::surfaces::{ViewStyles, tokens as t};
use ratatui::{
    buffer::Buffer,
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph, Widget},
};
use talaria_core::mcp::{CardView, McpTab, McpView, SecretSlot};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::history::sanitize;

fn clipped(text: &str, width: usize) -> String {
    let text = sanitize(text);
    if UnicodeWidthStr::width(text.as_ref()) <= width {
        return text.into_owned();
    }
    if width == 0 {
        return String::new();
    }
    let mut result = String::new();
    let mut used = 0;
    for grapheme in text.graphemes(true) {
        let size = UnicodeWidthStr::width(grapheme);
        if used + size > width - 1 {
            break;
        }
        result.push_str(grapheme);
        used += size;
    }
    result.push('…');
    result
}

fn line(buf: &mut Buffer, area: Rect, y: u16, text: &str, style: Style) {
    if y < area.height && area.width > 0 {
        let rect = Rect::new(area.x, area.y + y, area.width, 1);
        Paragraph::new(clipped(text, usize::from(area.width)))
            .style(style)
            .render(rect, buf);
    }
}

fn column(text: &str, width: usize) -> String {
    let text = clipped(text, width);
    let padding = width.saturating_sub(UnicodeWidthStr::width(text.as_str()));
    format!("{text}{}", " ".repeat(padding))
}

pub fn draw_mcp(
    view: &McpView,
    secret_len: &dyn Fn(SecretSlot) -> usize,
    area: Rect,
    buf: &mut Buffer,
) {
    draw_mcp_with_theme(view, secret_len, area, buf, &ViewStyles::default());
}

/// Draw the MCP overlay with resolved view styles.
pub fn draw_mcp_with_theme(
    view: &McpView,
    secret_len: &dyn Fn(SecretSlot) -> usize,
    area: Rect,
    buf: &mut Buffer,
    views: &ViewStyles,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    Clear.render(area, buf);
    let servers = view.tab == McpTab::Servers;
    let (server_tab, catalogue_tab) = if servers {
        ("[Servers]", "Catalogue")
    } else {
        ("Servers", "[Catalogue]")
    };
    let tabs_width = UnicodeWidthStr::width(server_tab) + 2 + UnicodeWidthStr::width(catalogue_tab);
    if usize::from(area.width) >= tabs_width {
        let title = column(&view.title, usize::from(area.width) - tabs_width);
        let mut header = chrome::header(views, &title, t::DIALOG_TITLE, Style::default());
        header.spans.extend([
            chrome::tab(views, server_tab, servers, Style::default()),
            Span::raw("  "),
            chrome::tab(views, catalogue_tab, !servers, Style::default()),
        ]);
        header.render(Rect { height: 1, ..area }, buf);
    } else {
        line(
            buf,
            area,
            0,
            &format!("{server_tab}  {catalogue_tab}"),
            views.style(t::DIALOG_TITLE, Style::default()),
        );
    }
    if area.height > 1 {
        chrome::divider(views, area.width, t::LIST_DIVIDER, Style::default())
            .render(Rect::new(area.x, area.y + 1, area.width, 1), buf);
    }
    let filter = if view.filter.is_empty() {
        "type to filter".to_owned()
    } else {
        format!("filter: {}", view.filter)
    };
    line(
        buf,
        area,
        2,
        &format!("Keyboard only · {filter}"),
        views.style(t::PICKER_FILTER_TEXT, Style::default()),
    );
    let mut start = 3;
    if let Some(banner) = &view.banner {
        line(
            buf,
            area,
            start,
            banner,
            views.style(t::DIALOG_WARNING, Style::default()),
        );
        start += 1;
    }
    let end = area.height.saturating_sub(4);
    if let Some(placeholder) = &view.placeholder {
        if start < end {
            line(
                buf,
                area,
                start,
                placeholder,
                views.style(t::LIST_EMPTY, Style::default()),
            );
        }
    } else {
        let capacity = usize::from(end.saturating_sub(start));
        let offset = view
            .selected
            .unwrap_or(0)
            .saturating_add(1)
            .saturating_sub(capacity);
        for (index, row) in view.rows.iter().enumerate().skip(offset).take(capacity) {
            let selected = view.selected == Some(index);
            let marker = if selected { "› " } else { "  " };
            let name_width = if view.tab == McpTab::Servers { 28 } else { 24 };
            let (name, label) = if view.tab == McpTab::Servers {
                match row
                    .label
                    .strip_prefix("plugin ")
                    .and_then(|rest| rest.split_once(" · "))
                {
                    Some((plugin, label)) => (format!("plugin {plugin} · {}", row.name), label),
                    None => (row.name.clone(), row.label.as_str()),
                }
            } else {
                (row.name.clone(), row.label.as_str())
            };
            let name = column(&name, name_width);
            let kind = if area.width >= 100 {
                format!("{}  ", column(&row.kind, 6))
            } else {
                String::new()
            };
            let text = format!("{marker}{name} {kind}{label}");
            let style = if row.dim {
                views.style(
                    t::LIST_DISABLED,
                    Style::default().add_modifier(Modifier::DIM),
                )
            } else {
                views.style(t::LIST_ROW, Style::default())
            };
            let y = start + (index - offset) as u16;
            line(buf, area, y, &text, style);
            if selected {
                chrome::selected_row(
                    buf,
                    Rect::new(area.x, area.y + y, area.width, 1),
                    views,
                    t::LIST_SELECTED,
                );
            }
        }
    }
    for (position, (text, token)) in [
        (view.status_line.as_deref(), t::LIST_MUTED),
        (view.pending_line.as_deref(), t::DIALOG_WARNING),
        (view.notice.as_deref(), t::DIALOG_TEXT),
    ]
    .into_iter()
    .enumerate()
    {
        if let Some(text) = text {
            line(
                buf,
                area,
                area.height.saturating_sub(4) + position as u16,
                text,
                views.style(token, Style::default()),
            );
        }
    }
    let footer = crate::footer::with_recovery(&view.footer, area.width);
    chrome::hints(
        views,
        &clipped(&footer, usize::from(area.width)),
        t::DIALOG_MUTED,
        Style::default(),
    )
    .render(Rect::new(area.x, area.bottom() - 1, area.width, 1), buf);
    if let Some(card) = &view.card {
        draw_card(card, secret_len, area, buf, views);
    }
    views.finish(area, buf, t::DIALOG_BACKGROUND, true);
}

fn draw_card(
    card: &CardView,
    secret_len: &dyn Fn(SecretSlot) -> usize,
    area: Rect,
    buf: &mut Buffer,
    views: &ViewStyles,
) {
    let width = if area.width < 60 {
        area.width
    } else {
        area.width.saturating_sub(4).min(90)
    };
    if width < 2 || area.height < 2 {
        return;
    }
    let mut lines: Vec<Line<'static>> = card
        .lines
        .iter()
        .map(|text| {
            Line::styled(
                sanitize(text).into_owned(),
                views.style(t::DIALOG_TEXT, Style::default()),
            )
        })
        .collect();
    let mut selected = None;
    for field in &card.fields {
        let value = if let Some(slot) = field.secret {
            let len = secret_len(slot);
            format!(
                "{}{}",
                "•".repeat(len.min(40)),
                if len > 40 { "…" } else { "" }
            )
        } else {
            sanitize(&field.text).into_owned()
        };
        let label = format!(
            "{}{}: ",
            if field.focused { "› " } else { "  " },
            sanitize(&field.label)
        );
        let label_style = views.style(t::LIST_HEADER, Style::default());
        let value_style = views.style(
            if field.secret.is_some() {
                t::DIALOG_SECRET_MASK
            } else {
                t::DIALOG_INPUT
            },
            Style::default(),
        );
        if field.focused && views.active() {
            selected = Some(lines.len());
        }
        lines.push(Line::from(vec![
            Span::styled(label, label_style),
            Span::styled(value, value_style),
        ]));
        if let Some(error) = &field.error {
            lines.push(Line::styled(
                format!("! {}", sanitize(error)),
                views.style(t::DIALOG_ERROR, Style::default()),
            ));
        }
        if let Some(warning) = &field.warning {
            lines.push(Line::styled(
                format!("~ {}", sanitize(warning)),
                views.style(t::DIALOG_WARNING, Style::default()),
            ));
        }
    }
    let inner_width = width.saturating_sub(2).max(1);
    let legacy_height = (!views.active()).then(|| {
        lines
            .iter()
            .map(|line| line.width().max(1).div_ceil(usize::from(inner_width)))
            .sum()
    });
    let form = chrome::WrappedForm::new(lines, inner_width, selected);
    let height = legacy_height
        .unwrap_or(form.height)
        .saturating_add(2)
        .min(usize::from(area.height)) as u16;
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    Clear.render(rect, buf);
    let title = format!(" {} ", sanitize(&card.title));
    let footer = crate::footer::with_recovery(&sanitize(&card.footer), width.saturating_sub(4));
    let mut footer = chrome::hints(views, &footer, t::DIALOG_MUTED, Style::default());
    footer.spans.insert(0, Span::raw(" "));
    footer.spans.push(Span::raw(" "));
    let block = Block::bordered()
        .border_set(views.border_set())
        .border_style(views.style(t::DIALOG_BORDER, Style::default()))
        .title(chrome::header(
            views,
            &title,
            t::DIALOG_TITLE,
            Style::default(),
        ))
        .title_bottom(footer.alignment(Alignment::Left));
    let inner = block.inner(rect);
    block.render(rect, buf);
    form.render(inner, buf, views);
}
