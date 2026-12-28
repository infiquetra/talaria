//! Projection of scheduled jobs into the terminal buffer.

use crate::chrome;
use crate::theme::surfaces::{ViewStyles, tokens as t};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    text::Line,
    widgets::{Paragraph, Widget, Wrap},
};
pub use talaria_core::cron::CronAction;
use talaria_core::cron::{CronBody, CronView};

/// Whether the pointer is over the New shortcut on the row the renderer draws.
pub fn new_action_hit(view: &CronView, area: Rect, x: u16, y: u16) -> bool {
    if area.width < 60
        || area.height < 12
        || y != area.bottom() - 1
        || x < area.x
        || view.question.is_some()
    {
        return false;
    }
    let hints = footer_hints(view, area.width);
    let mut start = 0;
    for hint in hints.split(" · ") {
        let width = Line::raw(hint).width();
        if hint.ends_with(" new")
            && usize::from(x - area.x) >= start
            && usize::from(x - area.x) < start + width
        {
            return true;
        }
        start += width + Line::raw(" · ").width();
    }
    false
}

mod detail;
mod first_reply;
mod form;
mod inbox;
mod list;

pub use first_reply::FirstReplySection;

#[derive(Default)]
pub struct CronFrameGate {
    last: Option<CronView>,
}
impl CronFrameGate {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
    pub fn needs_draw(&mut self, view: &CronView) -> bool {
        if self.last.as_ref() == Some(view) {
            false
        } else {
            self.last = Some(view.clone());
            true
        }
    }
}

/// Draw the overlay without changing domain state.
pub fn draw_cron(view: &CronView, area: Rect, buf: &mut Buffer) {
    draw_cron_with_theme(view, area, buf, &ViewStyles::default());
}

/// Draw the scheduled-job overlay with resolved view styles.
pub fn draw_cron_with_theme(view: &CronView, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    ratatui::widgets::Clear.render(area, buf);
    if area.width < 60 || area.height < 12 {
        Paragraph::new("Make the terminal at least 60 by 12 to manage scheduled jobs.")
            .style(views.style(t::LIST_EMPTY, Style::default()))
            .wrap(Wrap { trim: true })
            .render(
                Rect {
                    height: area.height - 1,
                    ..area
                },
                buf,
            );
        draw_hints("Esc closes scheduled jobs", area, buf, views);
        views.finish(area, buf, t::LIST_BACKGROUND, true);
        return;
    }
    chrome::header(
        views,
        &clipped(&view.title, usize::from(area.width)),
        t::CRON_HEADING,
        crate::theme::legacy::cron_accent(),
    )
    .render(Rect { height: 1, ..area }, buf);
    let warning = views.style(t::CRON_WARNING, crate::theme::legacy::cron_warning());
    let mut top = 1;
    if let Some(banner) = &view.banner {
        put(buf, area, top, banner, warning);
        top += 1;
    }
    let question_height = view.question.as_ref().map_or(0, |text| {
        wrapped_height(text, area.width).min(area.height.saturating_sub(top + 2))
    });
    let notice_height = view.notice.as_ref().map_or(1, |text| {
        wrapped_height(text, area.width).clamp(1, NOTICE_ROWS)
    });
    let bottom = area
        .height
        .saturating_sub(1 + notice_height + question_height);
    let body = Rect::new(area.x, area.y + top, area.width, bottom.saturating_sub(top));
    match &view.body {
        CronBody::Message(text) => put(
            buf,
            body,
            0,
            text,
            views.style(t::LIST_EMPTY, Style::default()),
        ),
        CronBody::List(view) => list::draw(view, body, buf, views),
        CronBody::Inbox(view) => inbox::draw(view, body, buf, views),
        CronBody::Detail(view) => detail::draw(view, body, buf, views),
        CronBody::Form(view) => form::draw(view, body, buf, views),
    }
    if let Some(notice) = &view.notice {
        let clean = crate::history::sanitize(notice);
        Paragraph::new(clean.as_ref())
            .wrap(Wrap { trim: true })
            .style(warning)
            .render(
                Rect::new(area.x, area.y + bottom, area.width, notice_height),
                buf,
            );
    }
    if let Some(question) = &view.question {
        let clean = crate::history::sanitize(question);
        Paragraph::new(clean.as_ref())
            .wrap(Wrap { trim: true })
            .style(warning)
            .render(
                Rect::new(
                    area.x,
                    area.y + bottom + notice_height,
                    area.width,
                    question_height,
                ),
                buf,
            );
    }
    draw_hints(&footer_hints(view, area.width), area, buf, views);
    views.finish(area, buf, t::LIST_BACKGROUND, true);
}

/// A notice longer than this is cut, so that the job stays in sight.
const NOTICE_ROWS: u16 = 3;

fn wrapped_height(text: &str, width: u16) -> u16 {
    let width = usize::from(width);
    let words = crate::history::sanitize(text);
    let mut lines = 1usize;
    let mut used = 0usize;
    for word in words.split_whitespace() {
        let size = Line::raw(word).width();
        if used > 0 && used + 1 + size > width {
            lines += 1;
            used = 0;
        }
        used += usize::from(used > 0) + size;
    }
    u16::try_from(lines).unwrap_or(u16::MAX)
}

fn draw_hints(text: &str, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
    let text = clipped(text, usize::from(area.width));
    chrome::hints(views, &text, t::CRON_HINT, Style::default())
        .render(Rect::new(area.x, area.bottom() - 1, area.width, 1), buf);
}

fn footer_hints(view: &CronView, width: u16) -> String {
    crate::footer::with_recovery(&view.hints, width)
}

fn clipped(text: &str, width: usize) -> String {
    let clean = crate::history::sanitize(text.replace('\n', " ").as_str()).into_owned();
    if Line::raw(clean.as_str()).width() <= width {
        return clean;
    }
    if width == 0 {
        return String::new();
    }
    let mut result = String::new();
    for ch in clean.chars() {
        let mut candidate = result.clone();
        candidate.push(ch);
        if Line::raw(candidate.as_str()).width() > width - 1 {
            break;
        }
        result.push(ch);
    }
    result.push('…');
    result
}

fn put(buf: &mut Buffer, area: Rect, row: u16, text: &str, style: Style) {
    if row >= area.height {
        return;
    }
    let line = clipped(text, usize::from(area.width));
    Paragraph::new(line)
        .style(style)
        .render(Rect::new(area.x, area.y + row, area.width, 1), buf);
}

fn columns(values: &[(&str, usize)]) -> String {
    values
        .iter()
        .map(|(value, width)| {
            let text = clipped(value, *width);
            let pad = width.saturating_sub(Line::raw(text.as_str()).width());
            format!("{text}{}", " ".repeat(pad))
        })
        .collect::<Vec<_>>()
        .join(" ")
}
