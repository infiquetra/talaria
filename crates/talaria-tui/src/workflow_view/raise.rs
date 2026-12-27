//! The field for new limits of a swarm, and the question that comes before they count.
use super::{Keys, WorkflowTheme, workflow_block};
use crate::{
    history::{sanitize, word_wrapped},
    theme::surfaces::ViewStyles,
};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Modifier,
    text::{Line, Span},
    widgets::{Clear, Widget},
};
use talaria_workflow::progress::{
    format_tokens,
    raise_field::{Numbers, ROWS, RaiseField},
};
use unicode_width::UnicodeWidthStr;

/// The numbers of a row: what is used, and what is allowed now.
fn figures(numbers: &Numbers, at: usize) -> (String, String) {
    let Numbers { used, now } = numbers;
    let none = || "no limit".to_owned();
    match at {
        0 => (
            format_tokens(used[0] as u64),
            now.tokens.map_or_else(none, format_tokens),
        ),
        1 => (
            format!("${:.2}", used[1]),
            now.usd.map_or_else(none, |usd| format!("${usd:.2}")),
        ),
        _ => (
            format!("{:.0}", used[2]),
            now.turns.map_or_else(none, |turns| turns.to_string()),
        ),
    }
}

/// The rows with the numbers. The one that is written to has the caret.
fn rows(field: &RaiseField, numbers: &Numbers, theme: &WorkflowTheme) -> Vec<Line<'static>> {
    let head = format!("  {:<7}{:>8}  {:>8}  New", "", "Used", "Now");
    let mut lines = vec![Line::styled(head, theme.muted)];
    for (at, name) in ROWS.iter().enumerate() {
        let (used, now) = figures(numbers, at);
        let is_here = at == field.at;
        let lead = if is_here { "> " } else { "  " };
        let mut parts = vec![
            Span::styled(
                format!("{lead}{name:<7}{used:>8}  {now:>8}  "),
                theme.normal,
            ),
            Span::styled(sanitize(&field.texts[at]).into_owned(), theme.normal),
        ];
        if is_here {
            let caret = theme.normal.add_modifier(Modifier::REVERSED);
            parts.push(Span::styled(" ", caret));
        }
        lines.push(Line::from(parts));
    }
    lines
}

/// Keep as many rows as there is room for. If some are left out, the last one says so: nobody should
/// agree to a question of which a part is missing without a word.
pub(super) fn fit(
    lines: &mut Vec<Line<'static>>,
    (width, room): (u16, usize),
    theme: &WorkflowTheme,
) {
    let all = lines.len();
    if all <= room {
        return;
    }
    lines.truncate(room.saturating_sub(1));
    let more = all - lines.len();
    let texts = [
        format!("{more} more lines. Make the window larger to read all of it."),
        format!("{more} more lines: enlarge the window."),
        format!("{more} more lines"),
    ];
    let text = texts.iter().find(|text| text.width() <= width.into());
    let text = text.unwrap_or(&texts[2]).clone();
    lines.push(Line::styled(text, theme.warning));
}

pub(super) fn draw(
    area: Rect,
    keys: Keys<'_>,
    theme: &WorkflowTheme,
    styles: Option<&ViewStyles>,
    buf: &mut Buffer,
) {
    let state = keys.state;
    let (Some(field), Some(numbers)) = (state.raise(), state.numbers()) else {
        return;
    };
    let width = area.width.saturating_sub(2);
    let room = usize::from(area.height.saturating_sub(4));
    if width < 12 || room == 0 {
        return;
    }
    let inside = width - 4;
    let wrapped = |text: &str, style| {
        let rows = word_wrapped(&sanitize(text), inside).into_iter();
        rows.map(move |row| Line::styled(row, style))
            .collect::<Vec<_>>()
    };
    let mut lines = match &field.question {
        Some(question) => {
            let mut lines = wrapped(&question.text, theme.normal);
            let revision: String = question.revision.chars().take(12).collect();
            lines.push(Line::styled(format!("Revision {revision}"), theme.muted));
            lines
        }
        None => rows(field, &numbers, theme),
    };
    match &state.footer {
        Some(problem) => lines.extend(wrapped(problem, theme.warning)),
        None if field.question.is_none() => {
            let help = "The new number is for the whole run. 3M and 500k are fine, too.";
            lines.extend(wrapped(help, theme.muted));
        }
        None => {}
    }
    fit(&mut lines, (inside, room), theme);
    let height = (lines.len() + 2) as u16;
    let place = Rect::new(area.x + 1, area.bottom() - 1 - height, width, height);
    Clear.render(place, buf);
    let hints: &[&str] = match &field.question {
        Some(_) => &[" y Raise them · Esc Back ", " y · Esc "],
        None => &[
            " Enter See what it costs · Tab Next row · Esc Close ",
            " Enter Next · Tab Row · Esc Close ",
            " Enter · Tab · Esc ",
        ],
    };
    let fits = |hint: &&&str| hint.width() <= usize::from(width - 2);
    let hint = hints.iter().find(fits).copied().unwrap_or_default();
    workflow_block(" Limits of the swarm ".to_owned(), theme, styles)
        .title_bottom(Line::styled(hint, theme.muted))
        .render(place, buf);
    for (y, line) in lines.into_iter().enumerate() {
        line.render(
            Rect::new(place.x + 2, place.y + 1 + y as u16, inside, 1),
            buf,
        );
    }
}
