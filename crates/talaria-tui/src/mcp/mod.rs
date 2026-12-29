use crate::chrome;
use crate::theme::surfaces::{ViewStyles, tokens as t};
use ratatui::{
    buffer::Buffer,
    layout::{Alignment, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph, Widget},
};
use talaria_core::mcp::{CardView, KeyLabels, McpTab, McpView, PageView, SecretSlot, ToolMark};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::history::sanitize;
use crate::keys::{Action, KeyChord, KeyMap};
use crate::status::{StatusPalette, Tone};

/// The labels of the keys bound to the actions that the texts of `/mcp` name. A plain letter reads
/// as it is typed.
#[must_use]
pub fn key_labels(map: &KeyMap) -> KeyLabels {
    let label = |action| map.chords(action).first().map(KeyChord::short_label);
    KeyLabels {
        next_tab: label(Action::McpNextTab),
        reload: label(Action::McpReload),
        add: label(Action::McpAdd),
        test: label(Action::McpTest),
        toggle: label(Action::McpToggle),
        tools_all: label(Action::McpToolsAll),
        set_key: label(Action::McpSetKey),
        sign_in: label(Action::McpSignIn),
        remove: label(Action::McpRemove),
        apply: label(Action::McpApply),
        save: label(Action::McpSave),
        open_link: label(Action::McpOpenLink),
        copy: label(Action::McpCopy),
        paste_redirect: label(Action::McpPasteRedirect),
    }
}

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
    draw_header(view, area, buf, views);
    if area.height > 1 {
        chrome::divider(views, area.width, t::LIST_DIVIDER, Style::default())
            .render(Rect::new(area.x, area.y + 1, area.width, 1), buf);
    }
    // Before a test there is nothing on a server's page to filter.
    let nothing = view
        .page
        .as_ref()
        .is_some_and(|page| page.counts.is_empty());
    let filter = if nothing {
        "Keyboard only".to_owned()
    } else if view.filter.is_empty() {
        "Keyboard only · type to filter".to_owned()
    } else {
        format!("Keyboard only · filter: {}", view.filter)
    };
    line(
        buf,
        area,
        2,
        &filter,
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
    let notice = notice_rows(view.notice.as_deref(), area);
    let end = area.height.saturating_sub(3 + notice.len().max(1) as u16);
    if let Some(page) = &view.page {
        let body = Rect {
            y: area.y + start.min(end),
            height: end.saturating_sub(start),
            ..area
        };
        draw_page(page, body, buf, views);
    } else if let Some(placeholder) = &view.placeholder {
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
            let style = views.style(t::LIST_ROW, Style::default());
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
    let bottom = [
        (view.status_line.as_deref(), t::LIST_MUTED),
        (view.pending_line.as_deref(), t::DIALOG_WARNING),
    ]
    .into_iter()
    .chain(
        notice
            .iter()
            .map(|text| (Some(text.as_str()), t::DIALOG_TEXT)),
    );
    for (y, (text, token)) in (end..).zip(bottom) {
        if let Some(text) = text {
            line(buf, area, y, text, views.style(token, Style::default()));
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

fn draw_header(view: &McpView, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
    let width = usize::from(area.width);
    let title = |text: &str| chrome::header(views, text, t::DIALOG_TITLE, Style::default());
    let top = Rect { height: 1, ..area };
    if let Some(page) = &view.page {
        let counts = clipped(&page.counts, width);
        let left = width.saturating_sub(UnicodeWidthStr::width(counts.as_str()) + 2);
        let name = column(&view.title, left);
        title(&format!("{name}  {counts}")).render(top, buf);
        return;
    }
    if !view.catalogue {
        title(&clipped(&view.title, width)).render(top, buf);
        return;
    }
    let servers = view.tab == McpTab::Servers;
    let (server_tab, catalogue_tab) = if servers {
        ("[Servers]", "Catalogue")
    } else {
        ("Servers", "[Catalogue]")
    };
    let tabs_width = UnicodeWidthStr::width(server_tab) + 2 + UnicodeWidthStr::width(catalogue_tab);
    if width < tabs_width {
        title(&clipped(&format!("{server_tab}  {catalogue_tab}"), width)).render(top, buf);
        return;
    }
    let mut header = title(&column(&view.title, width - tabs_width));
    header.spans.extend([
        chrome::tab(views, server_tab, servers, Style::default()),
        Span::raw("  "),
        chrome::tab(views, catalogue_tab, !servers, Style::default()),
    ]);
    header.render(top, buf);
}

/// What Hermes said can take several lines. It gets at most a third of the screen.
fn notice_rows(notice: Option<&str>, area: Rect) -> Vec<String> {
    let Some(notice) = notice else {
        return vec![];
    };
    let text = notice.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut rows = crate::history::word_wrapped(&text, area.width);
    let most = usize::from(area.height / 3).clamp(1, 8);
    if rows.len() > most {
        rows.truncate(most);
        if let Some(last) = rows.last_mut() {
            *last = clipped(&format!("{last}…"), usize::from(area.width));
        }
    }
    rows
}

/// The facts of a server and below them its tools, in one list that follows the cursor.
fn draw_page(page: &PageView, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
    if area.is_empty() {
        return;
    }
    let facts: Vec<_> = page
        .facts
        .iter()
        .flat_map(|fact| {
            if fact.is_empty() {
                vec![String::new()]
            } else {
                crate::history::word_wrapped(fact, area.width)
            }
        })
        .collect();
    let capacity = usize::from(area.height);
    let offset = page
        .selected
        .map_or(0, |at| (facts.len() + at + 1).saturating_sub(capacity));
    let shown = area.y..area.bottom();
    let muted = views.style(t::LIST_MUTED, Style::default());
    for (y, fact) in shown.clone().zip(facts.iter().skip(offset)) {
        line(buf, area, y - area.y, fact, muted);
    }
    let above = facts.len().saturating_sub(offset);
    let first = offset.saturating_sub(facts.len());
    let width = usize::from(area.width);
    let name_width = if width >= 100 { 32 } else { 24 };
    let rows = page.rows.iter().enumerate().skip(first);
    for (y, (at, row)) in shown.skip(above).zip(rows) {
        let selected = page.selected == Some(at);
        let marker = if selected { "› " } else { "  " };
        let place = Rect::new(area.x, y, area.width, 1);
        let text = format!(
            "{marker}{} {} {}",
            column(row.mark.text(), MARK_WIDTH),
            column(&row.name, name_width),
            row.note
        );
        line(
            buf,
            area,
            y - area.y,
            &text,
            views.style(t::LIST_ROW, Style::default()),
        );
        if selected && views.active() {
            // The ink of a mark is made for the page, not for this fill. The words say the same.
            chrome::selected_row(buf, place, views, t::LIST_SELECTED);
            continue;
        }
        let mark = Rect {
            x: area.x.saturating_add(2),
            width: MARK_WIDTH as u16,
            ..place
        };
        let style = mark_style(row.mark, views);
        buf.set_style(mark.intersection(place), Style { bg: None, ..style });
    }
}

const MARK_WIDTH: usize = 10;

fn mark_style(mark: ToolMark, views: &ViewStyles) -> Style {
    let (token, tone) = match mark {
        ToolMark::On => (t::BADGE_SUCCESS, Tone::Success),
        ToolMark::Off | ToolMark::Unused => (t::BADGE_DISABLED, Tone::Muted),
        ToolMark::TurnsOff | ToolMark::TurnsOn => (t::BADGE_WARNING, Tone::Warning),
        ToolMark::Kept => (t::LIST_MUTED, Tone::Text),
    };
    views.style(token, StatusPalette::default().style(tone))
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
    // The card is narrower than the page. What would be left of the rows beside it goes too.
    let band = Rect {
        x: area.x,
        width: area.width,
        ..rect
    };
    Clear.render(band, buf);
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
