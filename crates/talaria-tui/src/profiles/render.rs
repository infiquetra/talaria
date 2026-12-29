use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    text::{Line, Span},
};
use talaria_core::profiles::{DetailView, Panel, ProfilesView, RowTone};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::form;
use crate::history::sanitize;
use crate::markdown::{MarkdownOptions, render_markdown_with_theme, sanitize_untrusted};
use crate::theme::surfaces::{ViewStyles, tokens as t};

pub(super) fn cut(text: &str, width: usize) -> String {
    let clean: String = sanitize(text).chars().take(300).collect();
    if UnicodeWidthStr::width(clean.as_str()) <= width {
        return clean;
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for g in clean.graphemes(true) {
        let w = UnicodeWidthStr::width(g);
        if used + w > width - 1 {
            break;
        }
        out.push_str(g);
        used += w;
    }
    out.push('…');
    out
}

fn padded(text: &str, width: usize) -> String {
    let text = cut(text, width);
    let spaces = width.saturating_sub(UnicodeWidthStr::width(text.as_str()));
    format!("{text}{}", " ".repeat(spaces))
}

fn profile_cell(text: &str, width: usize) -> String {
    // A long label can hide the canonical name operators need for --profile.
    if let Some((label, slug)) = text.rsplit_once(" (")
        && slug.ends_with(')')
        && sanitize(text).width() > width
        && let Some(space) = width.checked_sub(sanitize(slug).width() + 2)
    {
        return format!("{} ({}", padded(label, space), sanitize(slug));
    }
    padded(text, width)
}

fn put(buffer: &mut Buffer, area: Rect, row: usize, text: &str, style: Style) {
    if row >= usize::from(area.height) {
        return;
    }
    let y = area
        .y
        .saturating_add(u16::try_from(row).unwrap_or(u16::MAX));
    buffer.set_stringn(
        area.x,
        y,
        cut(text, usize::from(area.width)),
        usize::from(area.width),
        style,
    );
}

pub(super) fn wrapped(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let clean: String = sanitize(text).chars().take(300).collect();
    let mut line = String::new();
    for word in clean.split_whitespace() {
        let word_width = UnicodeWidthStr::width(word);
        if !line.is_empty() && UnicodeWidthStr::width(line.as_str()) + 1 + word_width > width {
            lines.push(std::mem::take(&mut line));
        }
        if word_width <= width {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        } else {
            for g in word.graphemes(true) {
                if UnicodeWidthStr::width(line.as_str()) + UnicodeWidthStr::width(g) > width {
                    lines.push(std::mem::take(&mut line));
                }
                line.push_str(g);
            }
        }
    }
    lines.push(line);
    lines
}

fn list_height(view: &ProfilesView, area: Rect) -> usize {
    if area.width >= 100 {
        view.rows
            .len()
            .min(usize::from(area.height.saturating_sub(2) / 2))
            .max(1)
            .min(usize::from(area.height.saturating_sub(1)))
    } else {
        usize::from(area.height.saturating_sub(1))
    }
}

/// The row the narrow layout keeps under the list for a progress line.
fn progress_height(view: &ProfilesView, area: Rect) -> usize {
    usize::from(area.width < 100 && matches!(view.panel, Panel::Progress(_)))
}

pub(super) fn notice_height(view: &ProfilesView, area: Rect) -> usize {
    view.confirm
        .as_ref()
        .or(view.notice.as_ref())
        .map_or(0, |text| wrapped(text, usize::from(area.width)).len())
        .min(usize::from(area.height.saturating_sub(2)))
}

/// Number of list rows visible above the bottom notice or confirmation.
#[must_use]
pub fn list_page_size(view: &ProfilesView, area: Rect) -> usize {
    if area.width == 0 || area.height == 0 {
        return 0;
    }
    let height = list_height(view, area);
    let below_list = usize::from(area.height).saturating_sub(1 + height);
    height.saturating_sub(
        notice_height(view, area).saturating_sub(below_list) + progress_height(view, area),
    )
}

fn detail(detail: &DetailView, area: Rect, buffer: &mut Buffer, views: &ViewStyles) {
    let style = |token| views.style(token, Style::new());
    put(buffer, area, 0, &detail.title, style(t::PICKER_TITLE));
    let mut y = 1;
    let width = usize::from(area.width);
    for line in wrapped(&detail.state_text, width) {
        put(buffer, area, y, &line, style(t::PICKER_DETAIL_HELP));
        y += 1;
    }
    let mut lines = detail.lines.iter();
    for text in lines.by_ref() {
        if y >= usize::from(area.height) {
            return;
        }
        let line = cut(text, width);
        let row = if line.starts_with("Keys: ") {
            Line::styled(line, style(t::DIALOG_KEY))
        } else if let Some((label, value)) = line.split_once(':') {
            Line::from(vec![
                Span::styled(format!("{label}:"), style(t::PICKER_DETAIL_LABEL)),
                Span::styled(value, style(t::PICKER_DETAIL_VALUE)),
            ])
        } else {
            Line::styled(line, style(t::PICKER_DETAIL_VALUE))
        };
        buffer.set_line(area.x, area.y + y as u16, &row, area.width);
        y += 1;
        if text == "Soul:" {
            break;
        }
    }
    if y < usize::from(area.height) && !lines.as_slice().is_empty() {
        let source = lines.as_slice().join("\n");
        let options = MarkdownOptions {
            width: area.width,
            theme: views.markdown_theme(),
            color: views.color(),
            base_style: style(t::PICKER_DETAIL_VALUE),
        };
        for (row, line) in (area.y + y as u16..area.bottom()).zip(render_markdown_with_theme(
            &sanitize_untrusted(&source),
            &options,
            views,
        )) {
            buffer.set_line(area.x, row, &line, area.width);
        }
    }
}

fn list(
    view: &ProfilesView,
    area: Rect,
    buffer: &mut Buffer,
    reserved: usize,
    top: &mut usize,
    views: &ViewStyles,
) {
    let style = |token| views.style(token, Style::new());
    if view.rows.is_empty() {
        if let Some(filter) = &view.filter {
            put(
                buffer,
                area,
                0,
                &format!("No profile matches \"{filter}\"."),
                style(t::LIST_EMPTY),
            );
        } else if let Some(empty) = &view.empty {
            put(buffer, area, 0, empty, style(t::LIST_EMPTY));
        }
        return;
    }
    let width = usize::from(area.width);
    let name_width = view
        .rows
        .iter()
        .map(|r| UnicodeWidthStr::width(sanitize(&r.name_cell).as_ref()))
        .max()
        .unwrap_or(0)
        .min((width / 2).clamp(24, 36));
    let model_width = view
        .rows
        .iter()
        .map(|r| UnicodeWidthStr::width(sanitize(&r.model_cell).as_ref()))
        .max()
        .unwrap_or(0)
        .min(34);
    let height = usize::from(area.height).saturating_sub(reserved);
    *top = (*top).min(view.rows.len().saturating_sub(height));
    if let Some(selected) = view.selected {
        if selected < *top {
            *top = selected;
        }
        if height > 0 && selected >= top.saturating_add(height) {
            *top = selected + 1 - height;
        }
    }
    let start = *top;
    for (i, row) in view.rows.iter().enumerate().skip(start).take(height) {
        let selected = view.selected == Some(i);
        let base = style(if selected {
            t::LIST_SELECTED
        } else {
            t::LIST_ROW
        });
        let status = if selected {
            base
        } else if row.tone == RowTone::Warning {
            views.style(
                t::PROFILES_WARNING,
                crate::theme::legacy::profiles_warning(),
            )
        } else if row.label.split_whitespace().next() == Some("served") {
            style(t::BADGE_SUCCESS)
        } else {
            style(t::PROFILES_ATTENTION)
        };
        let marker = if selected { "▸ " } else { "  " };
        let mut line = Line::styled(
            format!("{marker}{}  ", profile_cell(&row.name_cell, name_width)),
            base,
        );
        let label = cut(&row.label, 14);
        let padding = 14usize.saturating_sub(label.width());
        line.push_span(Span::styled(label, status));
        line.push_span(" ".repeat(padding));
        if width >= 80 {
            line.push_span("  ");
            line.push_span(Span::styled(
                padded(&row.model_cell, model_width),
                if selected {
                    base
                } else {
                    style(t::PICKER_ROW_DESCRIPTION)
                },
            ));
        }
        if width >= 40 {
            line.push_span("  ");
            line.push_span(Span::styled(
                cut(&row.next_step, width.saturating_sub(line.width())),
                if selected { base } else { style(t::DIALOG_KEY) },
            ));
        }
        let y = area.y + (i - start) as u16;
        if selected {
            buffer.set_style(Rect::new(area.x, y, area.width, 1), base);
        }
        buffer.set_line(area.x, y, &line, area.width);
    }
}

/// Draw the profiles overlay into the supplied area.
pub fn draw(view: &ProfilesView, area: Rect, buffer: &mut Buffer) -> Option<(u16, u16)> {
    ProfilesRenderer::default().draw(view, area, buffer);
    super::cursor_position(view, area)
}

/// Draw profiles with resolved view styles.
pub fn draw_with_theme(
    view: &ProfilesView,
    area: Rect,
    buffer: &mut Buffer,
    views: &ViewStyles,
) -> Option<(u16, u16)> {
    ProfilesRenderer::default().draw_with_theme(view, area, buffer, views);
    super::cursor_position(view, area)
}

/// Holds the list viewport between frames.
#[derive(Debug, Default)]
pub struct ProfilesRenderer {
    top: usize,
}

impl ProfilesRenderer {
    /// Draw while preserving the least list scroll needed to show the selection.
    pub fn draw(&mut self, view: &ProfilesView, area: Rect, buffer: &mut Buffer) {
        self.draw_with_theme(view, area, buffer, &ViewStyles::default());
    }

    /// Draw while preserving the viewport and using resolved styles.
    pub fn draw_with_theme(
        &mut self,
        view: &ProfilesView,
        area: Rect,
        buffer: &mut Buffer,
        views: &ViewStyles,
    ) {
        let style = |token| views.style(token, Style::new());
        if area.width == 0 || area.height == 0 {
            return;
        }
        let width = usize::from(area.width);
        let narrow_detail = area.width < 100 && matches!(view.panel, Panel::NarrowDetail(_));
        let notice = view.confirm.as_ref().or(view.notice.as_ref());
        let mut notice_lines = notice.map(|n| wrapped(n, width)).unwrap_or_default();
        let max_notice = usize::from(area.height.saturating_sub(2));
        if notice_lines.len() > max_notice {
            notice_lines.truncate(max_notice);
            if let Some(last) = notice_lines.last_mut() {
                *last = cut(&format!("{last}…"), width);
            }
        }
        if !narrow_detail {
            let header = cut(&view.header, width);
            let hints = &view.hints;
            let right = if let Some(filter) = &view.filter {
                format!("/{}", sanitize(filter))
            } else if width >= 40 {
                let mut n = hints.len();
                while n > 0
                    && UnicodeWidthStr::width(header.as_str())
                        + 2
                        + UnicodeWidthStr::width(hints[..n].join(" · ").as_str())
                        > width
                {
                    n -= 1;
                }
                hints[..n].join(" · ")
            } else {
                String::new()
            };
            let available = width.saturating_sub(UnicodeWidthStr::width(header.as_str()) + 2);
            let right = if UnicodeWidthStr::width(right.as_str()) > available {
                let mut tail = String::new();
                for g in right.graphemes(true).rev() {
                    if UnicodeWidthStr::width(tail.as_str()) + UnicodeWidthStr::width(g)
                        >= available
                    {
                        break;
                    }
                    tail.insert_str(0, g);
                }
                if available > 0 {
                    format!("…{tail}")
                } else {
                    String::new()
                }
            } else {
                right
            };
            put(buffer, area, 0, &header, style(t::LIST_HEADER));
            if !right.is_empty() {
                let token = if view.filter.is_some() {
                    t::PICKER_FILTER_TEXT
                } else {
                    t::DIALOG_KEY
                };
                let right = cut(&right, available);
                buffer.set_string(
                    area.right() - right.width() as u16,
                    area.y,
                    right,
                    style(token),
                );
            }
        }
        if view.loading {
            put(buffer, area, 1, "Loading profiles...", style(t::LIST_EMPTY));
        } else if narrow_detail {
            if let Panel::NarrowDetail(d) = &view.panel {
                detail(d, area, buffer, views);
            }
        } else if (view.filter.is_some() || view.empty.is_some())
            && view.rows.is_empty()
            && matches!(view.panel, Panel::None)
        {
            list(
                view,
                Rect::new(
                    area.x,
                    area.y.saturating_add(1),
                    area.width,
                    area.height.saturating_sub(1),
                ),
                buffer,
                0,
                &mut self.top,
                views,
            );
        } else {
            let list_height = list_height(view, area);
            let list_area = Rect::new(
                area.x,
                area.y.saturating_add(1),
                area.width,
                u16::try_from(list_height)
                    .unwrap_or(u16::MAX)
                    .min(area.height.saturating_sub(1)),
            );
            let panel_open = matches!(
                view.panel,
                Panel::Form(_)
                    | Panel::Review(_)
                    | Panel::DescriptionInput { .. }
                    | Panel::Delete(_)
                    | Panel::Rename(_)
            );
            if area.width >= 100 || !panel_open {
                list(
                    view,
                    list_area,
                    buffer,
                    list_height.saturating_sub(list_page_size(view, area)),
                    &mut self.top,
                    views,
                );
            }
            let panel_area = if area.width >= 100 {
                let separator = 1 + list_height;
                put(
                    buffer,
                    area,
                    separator,
                    &views.divider_text(&"─".repeat(width)),
                    style(t::LIST_DIVIDER),
                );
                let top = u16::try_from(separator + 1)
                    .unwrap_or(u16::MAX)
                    .min(area.height);
                Rect::new(
                    area.x,
                    area.y.saturating_add(top),
                    area.width,
                    area.height.saturating_sub(top),
                )
            } else {
                list_area
            };
            match &view.panel {
                Panel::Detail(d) if area.width >= 100 => detail(d, panel_area, buffer, views),
                Panel::Progress(line) if area.width >= 100 => {
                    put(buffer, panel_area, 0, line, style(t::LIST_RUNNING));
                }
                // Narrow: the line sits under the rows the list keeps free for it.
                Panel::Progress(line) => {
                    put(
                        buffer,
                        area,
                        1 + list_page_size(view, area),
                        line,
                        style(t::LIST_RUNNING),
                    );
                }
                Panel::Form(_)
                | Panel::Review(_)
                | Panel::DescriptionInput { .. }
                | Panel::Delete(_)
                | Panel::Rename(_) => {
                    let lines = form::lines(&view.panel, width, views);
                    for (y, line) in (panel_area.y..panel_area.bottom()).zip(lines) {
                        buffer.set_line(area.x, y, &line, area.width);
                    }
                }
                _ => {}
            }
        }
        let top = usize::from(area.height).saturating_sub(notice_lines.len());
        for (i, line) in notice_lines.iter().enumerate() {
            let y = area
                .y
                .saturating_add(u16::try_from(top + i).unwrap_or(u16::MAX));
            let style = style(if view.confirm.is_some() {
                t::DIALOG_WARNING
            } else {
                t::LIST_ATTENTION
            });
            buffer.set_stringn(area.x, y, " ".repeat(width), width, style);
            put(buffer, area, top + i, line, style);
        }
        views.finish(area, buffer, t::LIST_BACKGROUND, true);
    }
}
