//! The providers and keys of a toolset, and what a person can do with one of them.

use super::render::{cut, field};
use crate::history::{sanitize, word_wrapped};
use crate::theme::surfaces::{ViewStyles, tokens as t};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    text::{Line, Span},
};
use talaria_core::capabilities::{SetupRow, SetupTone, SetupView};
use unicode_width::UnicodeWidthStr;

const MORE: &str = "…";
const STATE: usize = 18;
const USES: usize = 20;
/// What a list keeps for the state, the uses, and the first words about the costs.
const BESIDE_NAMES: usize = STATE + USES + 16;

/// How wide the names of a list are: as wide as the longest, while the rest keeps its room. A
/// row whose name needs more takes it from its own gaps.
fn name_width(rows: &[SetupRow], width: usize) -> usize {
    let longest = rows.iter().map(|row| sanitize(&row.name).width()).max();
    let room = width.saturating_sub(BESIDE_NAMES + 3).max(20);
    (longest.unwrap_or(0) + 2).min(room)
}

fn tone(tone: SetupTone) -> crate::theme::surfaces::Token {
    match tone {
        SetupTone::Plain => t::PICKER_DETAIL_VALUE,
        SetupTone::Good => t::BADGE_SUCCESS,
        SetupTone::Attention => t::BADGE_WARNING,
    }
}

fn info_lines(setup: &SetupView, width: u16, views: &ViewStyles) -> Vec<Line<'static>> {
    let style = |token| views.style(token, Style::new());
    let mut lines = Vec::new();
    for info in &setup.info {
        let value = style(tone(info.tone));
        if info.label.is_empty() {
            lines.extend(
                word_wrapped(&sanitize(&info.value), width)
                    .into_iter()
                    .map(|part| Line::styled(part, value)),
            );
            continue;
        }
        let label = format!("{}: ", sanitize(&info.label));
        let text = format!("{label}{}", sanitize(&info.value));
        for (i, part) in word_wrapped(&text, width).into_iter().enumerate() {
            lines.push(match part.strip_prefix(&label) {
                Some(rest) if i == 0 => Line::from(vec![
                    Span::styled(label.clone(), style(t::PICKER_DETAIL_LABEL)),
                    Span::styled(rest.to_owned(), value),
                ]),
                _ => Line::styled(part, value),
            });
        }
    }
    lines
}

fn row_line(
    row: &SetupRow,
    names: Option<usize>,
    selected: bool,
    width: usize,
    views: &ViewStyles,
) -> Line<'static> {
    let style = |token| views.style(token, Style::new());
    let base = style(if selected {
        t::LIST_SELECTED
    } else {
        t::LIST_ROW
    });
    // Every other style has a background and an ink of its own, which would spoil a selected row.
    let style = |token| if selected { base } else { style(token) };
    let secondary = style(t::PICKER_ROW_DESCRIPTION);
    let mut line = Line::styled(if selected { " > " } else { "   " }, base);
    let room = |line: &Line<'_>| width.saturating_sub(line.width());
    let Some(names) = names else {
        let text = cut(&row.name, room(&line));
        line.push_span(text);
        return line;
    };
    if width < 80 {
        // A long name must not push out that it is in use.
        let kept = if row.mark.is_empty() {
            0
        } else {
            row.state.width() + row.mark.width() + 6
        };
        let name = cut(&row.name, room(&line).saturating_sub(kept).max(8));
        line.push_span(name);
        for (text, style) in [
            (&row.state, style(tone(row.tone))),
            (&row.mark, style(t::BADGE_ATTENTION)),
            (&row.uses, secondary),
            (&row.cost, secondary),
        ] {
            let left = room(&line).saturating_sub(3);
            if !text.is_empty() && left > 3 {
                line.push_span(Span::styled(" · ", secondary));
                line.push_span(Span::styled(cut(text, left), style));
            }
        }
        return line;
    }
    let needed = |text: &str| match sanitize(text).width() {
        0 => 0,
        width => width + 2,
    };
    let uses = if row.uses.is_empty() { 0 } else { USES };
    let in_columns = needed(&row.name) <= names
        && line.width() + names + STATE + uses + sanitize(&row.mark).width() <= width;
    let (names, state, uses) = if in_columns {
        (names, STATE, uses)
    } else {
        let (state, uses) = (needed(&row.state), needed(&row.uses));
        let rest = state + uses + needed(&row.mark);
        let name = needed(&row.name).min(room(&line).saturating_sub(rest).max(20));
        (name, state, uses)
    };
    field(&mut line, &row.name, names, base);
    field(&mut line, &row.state, state, style(tone(row.tone)));
    if uses > 0 {
        field(&mut line, &row.uses, uses, secondary);
    }
    if !row.mark.is_empty() {
        let mark = cut(&row.mark, room(&line));
        line.push_span(Span::styled(mark, style(t::BADGE_ATTENTION)));
        line.push_span("  ");
    }
    let cost = cut(&row.cost, room(&line));
    line.push_span(Span::styled(cost, secondary));
    line
}

/// Draw what is known above, and what can be chosen below. What is known gives way only so far
/// that a list keeps half of the room.
pub(super) fn draw(setup: &SetupView, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
    let height = usize::from(area.height);
    if height == 0 || area.width < 3 {
        return;
    }
    let mut info = info_lines(setup, area.width - 1, views);
    let gap = usize::from(!info.is_empty() && height > info.len() + setup.rows.len());
    let room = height
        .saturating_sub(setup.rows.len() + gap)
        .max(if setup.list { height / 2 } else { 1 });
    if info.len() > room {
        info.truncate(room.saturating_sub(1));
        info.push(Line::styled(
            MORE,
            views.style(t::PICKER_DETAIL_VALUE, Style::new()),
        ));
    }
    let top = (info.len() + gap).min(height);
    for (y, line) in info.iter().enumerate().take(height) {
        buf.set_line(area.x + 1, area.y + y as u16, line, area.width - 1);
    }
    let shown = height - top;
    let width = usize::from(area.width);
    let names = setup.list.then(|| name_width(&setup.rows, width));
    let start = setup.selected.saturating_add(1).saturating_sub(shown);
    for (i, row) in setup.rows.iter().enumerate().skip(start).take(shown) {
        let y = area.y + (top + i - start) as u16;
        let selected = i == setup.selected;
        let line = row_line(row, names, selected, width, views);
        if selected {
            buf.set_style(Rect::new(area.x, y, area.width, 1), line.style);
        }
        buf.set_line(area.x, y, &line, area.width);
    }
}

/// The end of what is typed, where the next character goes.
pub(super) fn tail(text: &str, width: usize) -> String {
    let text = sanitize(text);
    if text.width() <= width {
        return text.into_owned();
    }
    let mut kept = Vec::new();
    let mut used = 1;
    for c in text.chars().rev() {
        used += unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if used > width {
            break;
        }
        kept.push(c);
    }
    kept.push('…');
    kept.into_iter().rev().collect()
}
