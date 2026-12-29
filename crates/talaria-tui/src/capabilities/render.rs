use crate::history::{sanitize, word_wrapped};
use crate::markdown::{MarkdownOptions, highlight, render_skill_preview};
use crate::theme::surfaces::{ViewStyles, tokens as t};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    text::{Line, Span},
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use talaria_core::capabilities::{CapListRow, CapTab, CapView, SkillMetadata};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub(super) fn cut(text: &str, width: usize) -> String {
    let text = sanitize(text);
    if text.width() <= width {
        return text.into_owned();
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for g in text.graphemes(true) {
        let w = g.width();
        if used + w > width - 1 {
            break;
        }
        out.push_str(g);
        used += w;
    }
    out.push('…');
    out
}
fn line(buf: &mut Buffer, area: Rect, y: u16, text: &str, style: Style) {
    if y < area.height {
        let width = usize::from(area.width);
        buf.set_stringn(area.x, area.y + y, cut(text, width), width, style);
    }
}

fn rule(buf: &mut Buffer, area: Rect, y: u16, views: &ViewStyles) {
    let rule = views.divider_text(&"─".repeat(usize::from(area.width.saturating_sub(1))));
    line(
        buf,
        area,
        y,
        &format!(" {rule}"),
        views.style(t::LIST_DIVIDER, Style::new()),
    );
}

pub(super) fn field(row: &mut Line<'static>, text: &str, width: usize, style: Style) {
    let text = cut(text, width.saturating_sub(2));
    let padding = width.saturating_sub(text.width());
    row.push_span(Span::styled(text, style));
    row.push_span(" ".repeat(padding));
}

fn row_line(
    row: &CapListRow,
    view: &CapView,
    selected: bool,
    width: usize,
    views: &ViewStyles,
) -> Line<'static> {
    let style = |token| views.style(token, Style::new());
    if row.is_header {
        let (text, token) = if row.name.is_empty() {
            (&row.label, t::LIST_EMPTY)
        } else {
            (&row.name, t::PICKER_GROUP_HEADER)
        };
        return Line::styled(
            format!(" {}", cut(text, width.saturating_sub(1))),
            style(token),
        );
    }
    let base = if selected {
        style(t::LIST_SELECTED)
    } else {
        style(t::LIST_ROW)
    };
    // Every other style has a background and an ink of its own, which would spoil a selected row.
    let style = |token| if selected { base } else { style(token) };
    let secondary = style(t::PICKER_ROW_DESCRIPTION);
    let mut line = Line::styled(if selected { " > " } else { "   " }, base);
    if !view.catalog && view.tab != CapTab::Hub {
        let token = match row.marker.as_str() {
            "[x]" => t::BADGE_SUCCESS,
            "[ ]" => t::BADGE_DISABLED,
            "[…]" => t::LIST_RUNNING,
            _ => t::BADGE_WARNING,
        };
        line.push_span(Span::styled(cut(&row.marker, width), style(token)));
        line.push_span(" ");
    }
    if width < 80 {
        line.push_span(cut(&row.name, width.saturating_sub(line.width())));
        for (text, token) in [
            (&row.note, t::PICKER_BADGE_PROVIDER),
            (&row.update, t::BADGE_ATTENTION),
        ] {
            if !text.is_empty() {
                let room = width.saturating_sub(line.width() + 3);
                if room > 3 {
                    line.push_span(Span::styled(" · ", secondary));
                    line.push_span(Span::styled(cut(text, room), style(token)));
                }
            }
        }
        return line;
    }
    let name_width = if width >= 100 { 30 } else { 24 };
    if view.catalog {
        field(&mut line, &row.name, name_width, base);
        field(&mut line, &row.label, 12, style(t::PICKER_BADGE));
        field(
            &mut line,
            if row.installed { "installed" } else { "" },
            11,
            style(t::BADGE_SUCCESS),
        );
    } else {
        match view.tab {
            CapTab::Skills => {
                field(&mut line, &row.name, name_width, base);
                field(&mut line, &row.label, 9, style(t::PICKER_BADGE_PROVIDER));
                if width >= 100 {
                    field(&mut line, &format!("used {}", row.usage), 10, secondary);
                }
                for (text, token) in [
                    (&row.note, t::PICKER_BADGE_PROVIDER),
                    (&row.update, t::BADGE_ATTENTION),
                ] {
                    if !text.is_empty() {
                        line.push_span(Span::styled(text.clone(), style(token)));
                        line.push_span("  ");
                    }
                }
            }
            CapTab::Hub => {
                field(&mut line, &row.name, name_width, base);
                field(
                    &mut line,
                    if row.trust.is_empty() {
                        "-"
                    } else {
                        &row.trust
                    },
                    11,
                    style(t::PICKER_BADGE),
                );
                field(&mut line, &row.source, 12, style(t::PICKER_BADGE_PROVIDER));
            }
            CapTab::Toolsets => {
                let label = if row.label == row.name {
                    row.label.clone()
                } else {
                    format!("{} ({})", row.label, row.name)
                };
                field(&mut line, &label, if width >= 100 { 34 } else { 24 }, base);
                field(
                    &mut line,
                    &format!("{} tools", row.tool_count),
                    11,
                    secondary,
                );
                field(
                    &mut line,
                    if row.configured { "" } else { "needs setup" },
                    13,
                    style(t::BADGE_WARNING),
                );
                if row.platform != "cli" && !row.platform_label.is_empty() {
                    let text = cut(
                        &format!("· {}", row.platform_label),
                        width.saturating_sub(line.width()),
                    );
                    line.push_span(Span::styled(text, style(t::PICKER_BADGE_PROVIDER)));
                }
                return line;
            }
            CapTab::Plugins => {
                field(&mut line, &row.name, name_width, base);
                field(
                    &mut line,
                    if row.version.is_empty() {
                        "-"
                    } else {
                        &row.version
                    },
                    10,
                    secondary,
                );
                field(&mut line, &row.source, 9, style(t::PICKER_BADGE_PROVIDER));
                let servers = if row.server_count == 0 {
                    String::new()
                } else {
                    format!("{} servers", row.server_count)
                };
                field(&mut line, &servers, 12, secondary);
                if !row.update.is_empty() {
                    let room = width.saturating_sub(line.width());
                    let token = if row.update_available {
                        t::BADGE_ATTENTION
                    } else {
                        t::PICKER_ROW_DESCRIPTION
                    };
                    line.push_span(Span::styled(cut(&row.update, room), style(token)));
                } else if row.update_available {
                    line.push_span(Span::styled("update available", style(t::BADGE_ATTENTION)));
                }
                return line;
            }
        }
    }
    let installed = !view.catalog && view.tab == CapTab::Hub && row.installed;
    let remaining = width.saturating_sub(line.width() + if installed { 11 } else { 0 });
    line.push_span(Span::styled(cut(&row.description, remaining), secondary));
    if installed {
        line.push_span("  ");
        line.push_span(Span::styled("installed", style(t::BADGE_SUCCESS)));
    }
    line
}

static SKILL_PREVIEW_RENDERS: AtomicUsize = AtomicUsize::new(0);

#[doc(hidden)]
pub fn skill_preview_render_count() -> usize {
    SKILL_PREVIEW_RENDERS.load(Ordering::Relaxed)
}

struct SkillPreview {
    profile: String,
    tab: CapTab,
    selected: usize,
    row: Option<CapListRow>,
    detail: Vec<String>,
    metadata: SkillMetadata,
    width: u16,
    views: ViewStyles,
    syntax_ready: bool,
    lines: Arc<[Line<'static>]>,
}

fn detail_lines(view: &CapView, width: u16, views: &ViewStyles) -> Arc<[Line<'static>]> {
    let style = |token| views.style(token, Style::new());
    let Some(metadata) = &view.skill_metadata else {
        let mut rows = Vec::new();
        for (i, text) in view.detail.iter().enumerate() {
            let summary = !view.detail_focus && matches!(view.tab, CapTab::Skills | CapTab::Hub);
            let token = if summary && i == 0 {
                t::PICKER_TITLE
            } else {
                t::PICKER_DETAIL_VALUE
            };
            for part in word_wrapped(&sanitize(text), width) {
                if matches!(view.tab, CapTab::Plugins | CapTab::Toolsets)
                    && let Some((key, value)) = part.split_once(": ")
                {
                    rows.push(Line::from(vec![
                        Span::styled(format!("{key}: "), style(t::PICKER_DETAIL_LABEL)),
                        Span::styled(value.to_owned(), style(token)),
                    ]));
                } else {
                    rows.push(Line::styled(part, style(token)));
                }
            }
        }
        return rows.into();
    };
    // Key routing and drawing receive separate snapshots. Keep just one
    // document and compare its actual inputs before joining or parsing it.
    static PREVIEW: Mutex<Option<SkillPreview>> = Mutex::new(None);
    let row = view.rows.get(view.selected);
    let syntax_ready = highlight::is_loaded();
    let mut cached = PREVIEW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(entry) = cached.as_ref()
        && entry.width == width
        && entry.tab == view.tab
        && entry.selected == view.selected
        && entry.profile == view.profile
        && entry.row.as_ref() == row
        && entry.syntax_ready == syntax_ready
        && &entry.views == views
        && &entry.metadata == metadata
        && entry.detail == view.detail
    {
        return Arc::clone(&entry.lines);
    }
    let lines = skill_lines(&view.detail, metadata, width, views);
    *cached = Some(SkillPreview {
        profile: view.profile.clone(),
        tab: view.tab,
        selected: view.selected,
        row: row.cloned(),
        detail: view.detail.clone(),
        metadata: metadata.clone(),
        width,
        views: views.clone(),
        syntax_ready,
        lines: Arc::clone(&lines),
    });
    lines
}

fn skill_lines(
    detail: &[String],
    metadata: &SkillMetadata,
    width: u16,
    views: &ViewStyles,
) -> Arc<[Line<'static>]> {
    let style = |token| views.style(token, Style::new());
    let mut rows = Vec::new();
    let mut row = Line::default();
    let platforms = metadata.platforms.join(", ");
    let tags = metadata.tags.join(", ");
    for (label, value) in [
        ("Version", metadata.version.as_deref()),
        ("Author", metadata.author.as_deref()),
        ("License", metadata.license.as_deref()),
        ("Platforms", Some(platforms.as_str())),
        ("Category", metadata.category.as_deref()),
        ("Tags", Some(tags.as_str())),
    ] {
        let Some(value) = value.filter(|v| !v.is_empty()) else {
            continue;
        };
        let label = format!("{label}: ");
        let value = cut(value, usize::from(width).saturating_sub(label.width()));
        if row.width() > 0 {
            if row.width() + 3 + label.width() + value.width() > usize::from(width) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.push_span(Span::styled(" · ", style(t::LIST_MUTED)));
            }
        }
        row.push_span(Span::styled(label, style(t::PICKER_DETAIL_LABEL)));
        row.push_span(Span::styled(value, style(t::PICKER_BADGE_PROVIDER)));
    }
    if !row.spans.is_empty() {
        rows.push(row);
    }
    // Markdown can consume frontmatter as formatting or link definitions.
    let (header, body) = detail.split_at(metadata.retained_frontmatter_lines.min(detail.len()));
    rows.extend(
        header
            .iter()
            .flat_map(|line| word_wrapped(line, width))
            .map(|line| Line::styled(line, style(t::PICKER_DETAIL_VALUE))),
    );
    SKILL_PREVIEW_RENDERS.fetch_add(1, Ordering::Relaxed);
    let source = body.join("\n");
    let options = MarkdownOptions {
        width,
        theme: views.markdown_theme(),
        color: views.color(),
        base_style: style(t::PICKER_DETAIL_VALUE),
    };
    rows.extend(render_skill_preview(&source, &options, views));
    rows.into()
}

struct Layout {
    messages: Vec<String>,
    /// How far the message of a question scrolls.
    message_scroll_limit: usize,
    bottom_rule: usize,
    list_height: usize,
    detail_top: usize,
}

fn layout(view: &CapView, area: Rect) -> Layout {
    let width = usize::from(area.width.saturating_sub(1));
    let list_notice = view.rows.first().is_some_and(|row| {
        row.is_header && !row.label.is_empty() && row.label == view.message.join("\n")
    });
    let mut messages: Vec<_> = view
        .message
        .iter()
        .filter(|_| !list_notice)
        .flat_map(|s| word_wrapped(s, area.width.saturating_sub(1)))
        .collect();
    // A question gets all the room there is: a person answers it only after reading it.
    let room = usize::from(area.height).saturating_sub(
        5 + usize::from(!view.footer.is_empty())
            + usize::from(view.input.is_some() || view.secret.is_some()),
    );
    let message_limit = if view.dialog { room } else { 8.min(room) };
    let mut hidden = 0;
    if view.dialog && messages.len() > message_limit && message_limit > 1 {
        // The last row of the room says that there is more.
        hidden = messages.len() - (message_limit - 1);
        let from = view.message_scroll.min(hidden);
        messages.drain(..from);
        let below = messages.len().saturating_sub(message_limit - 1);
        messages.truncate(message_limit - 1);
        messages.push(match (from, below) {
            (0, below) => format!("Down shows {below} more lines"),
            (_, 0) => "Up shows the lines before".into(),
            (_, below) => format!("Up and Down scroll, {below} more lines"),
        });
    } else if messages.len() > message_limit {
        messages.truncate(message_limit);
        if message_limit > 0 {
            let last = messages.pop().unwrap_or_default();
            messages.push(format!("{}…", cut(&last, width.saturating_sub(1))));
        }
    }
    let bottom = 1
        + usize::from(!view.footer.is_empty())
        + usize::from(view.input.is_some() || view.secret.is_some())
        + messages.len();
    let bottom_start = usize::from(area.height).saturating_sub(bottom);
    let bottom_rule = bottom_start.saturating_sub(1);
    let wide = area.width >= 100;
    let list_height = if wide {
        bottom_rule.saturating_sub(3) * 60 / 100
    } else {
        bottom_rule.saturating_sub(3)
    };
    let detail_top = if wide { 3 + list_height + 1 } else { 3 };

    Layout {
        messages,
        message_scroll_limit: hidden,
        bottom_rule,
        list_height,
        detail_top,
    }
}

pub(super) fn message_scroll_limit(view: &CapView, area: Rect) -> usize {
    if area.width < 40 || area.height < 10 {
        return 0;
    }
    layout(view, area).message_scroll_limit
}

pub(super) fn detail_scroll_limit(view: &CapView, area: Rect, views: &ViewStyles) -> usize {
    if area.width < 40 || area.height < 10 {
        return 0;
    }
    let layout = layout(view, area);
    let height = layout.bottom_rule.saturating_sub(layout.detail_top);
    detail_lines(view, area.width - 1, views)
        .len()
        .saturating_sub(height)
}

/// Leave out whole keys that do not fit, the least important first. The last one always stays: it is
/// the way out.
fn fitting_hints(hints: &str, width: usize) -> String {
    let mut keys: Vec<_> = hints.split("  ").collect();
    while keys.len() > 2 && keys.join("  ").chars().count() > width {
        keys.remove(keys.len() - 2);
    }
    keys.join("  ")
}

/// Draw the overlay without writing terminal escape sequences.
pub fn draw_capabilities(view: &CapView, area: Rect, buf: &mut Buffer) {
    draw_capabilities_with_theme(view, area, buf, &ViewStyles::default());
}

/// Draw with resolved view styles.
pub fn draw_capabilities_with_theme(
    view: &CapView,
    area: Rect,
    buf: &mut Buffer,
    views: &ViewStyles,
) {
    draw_capabilities_with_secret(view, "", area, buf, views);
}

/// Draw with what stands in the field for a key: dots for a key, and an address as it is.
pub fn draw_capabilities_with_secret(
    view: &CapView,
    typed: &str,
    area: Rect,
    buf: &mut Buffer,
    views: &ViewStyles,
) {
    let style = |token| views.style(token, Style::new());
    if area.width < 40 || area.height < 10 {
        line(
            buf,
            area,
            0,
            "Capabilities needs at least 40 by 10.",
            style(t::LIST_WARNING),
        );
        line(
            buf,
            area,
            1,
            "Keyboard only · Esc closes",
            style(t::DIALOG_KEY),
        );
        views.finish(area, buf, t::LIST_BACKGROUND, true);
        return;
    }
    let whole = area;
    let header = style(t::LIST_HEADER);
    buf.set_style(Rect::new(area.x, area.y, area.width, 1), header);
    let mut title = format!("Keyboard only · {}", view.title);
    if title.width() > usize::from(area.width) {
        // The profile and the source of a search say more than this.
        title = view.title.clone();
    }
    line(buf, area, 0, &title, header);
    let active = match view.tab {
        CapTab::Skills => 0,
        CapTab::Hub => 1,
        CapTab::Toolsets => 2,
        CapTab::Plugins => 3,
    };
    let mut x = area.x + 1;
    for (i, text) in view.tabs.iter().enumerate() {
        if x >= area.right() {
            break;
        }
        let (tab, token) = if i == active {
            (format!("[{text}]"), t::PICKER_GROUP_TAB_SELECTED)
        } else {
            (text.clone(), t::PICKER_GROUP_TAB)
        };
        let tab = cut(&tab, usize::from(area.right() - x));
        x = buf
            .set_stringn(
                x,
                area.y + 1,
                tab,
                usize::from(area.right() - x),
                style(token),
            )
            .0
            .saturating_add(2);
    }
    rule(buf, area, 2, views);
    let Layout {
        messages,
        bottom_rule,
        list_height,
        detail_top,
        ..
    } = layout(view, area);
    rule(buf, area, bottom_rule as u16, views);
    let mut y = (bottom_rule + 1) as u16;
    for message in messages {
        line(
            buf,
            area,
            y,
            &format!(" {message}"),
            style(t::LIST_ATTENTION),
        );
        y += 1;
    }
    if let Some(secret) = &view.secret {
        let label = format!(" {}: ", cut(&secret.label, usize::from(area.width) / 2));
        let room = usize::from(area.width).saturating_sub(label.width() + 1);
        line(
            buf,
            area,
            y,
            &format!("{label}{}▏", super::setup::tail(typed, room)),
            style(t::DIALOG_INPUT),
        );
        y += 1;
    } else if let Some(input) = &view.input {
        line(buf, area, y, &format!(" {input}"), style(t::DIALOG_INPUT));
        y += 1;
    }
    if !view.footer.is_empty() {
        line(
            buf,
            area,
            y,
            &format!(" {}", view.footer),
            style(t::PICKER_FOOTER),
        );
        y += 1;
    }
    line(
        buf,
        area,
        y,
        &format!(
            " {}",
            fitting_hints(&view.hints, usize::from(area.width) - 1)
        ),
        style(t::DIALOG_KEY),
    );
    if let Some(setup) = &view.setup {
        // It needs the room of the list too, at every width.
        let height = (bottom_rule as u16).saturating_sub(3);
        let area = Rect::new(area.x, area.y + 3, area.width, height);
        super::setup::draw(setup, area, buf, views);
        views.finish(whole, buf, t::LIST_BACKGROUND, true);
        return;
    }
    let wide = area.width >= 100;
    if wide {
        rule(buf, area, (3 + list_height) as u16, views);
    }
    if wide || !view.detail_focus {
        let start = view.selected.saturating_add(1).saturating_sub(list_height);
        for (i, row) in view.rows.iter().enumerate().skip(start).take(list_height) {
            let y = area.y + (3 + i - start) as u16;
            let selected = i == view.selected && !row.is_header;
            let line = row_line(row, view, selected, usize::from(area.width), views);
            if selected {
                buf.set_style(Rect::new(area.x, y, area.width, 1), line.style);
            }
            buf.set_line(area.x, y, &line, area.width);
        }
    }
    if wide || view.detail_focus {
        let height = bottom_rule.saturating_sub(detail_top);
        let rows = detail_lines(view, area.width - 1, views);
        let last = rows.len().saturating_sub(height);
        let scroll = if !view.detail_focus {
            0
        } else if view.skill_metadata.is_some() {
            view.detail_scroll.min(last)
        } else {
            view.detail_scroll.min(rows.len().saturating_sub(1))
        };
        for (offset, row) in rows.iter().skip(scroll).take(height).enumerate() {
            buf.set_line(
                area.x + 1,
                area.y + (detail_top + offset) as u16,
                row,
                area.width - 1,
            );
        }
    }
    views.finish(area, buf, t::LIST_BACKGROUND, true);
}
