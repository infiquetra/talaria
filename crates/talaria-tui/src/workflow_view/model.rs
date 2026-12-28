//! The field for one more model of a swarm, and the question that comes before it counts.
use super::{Keys, WorkflowTheme, clean, raise::fit, workflow_block};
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
use talaria_workflow::progress::model_field::{ModelField, Row};
use unicode_width::UnicodeWidthStr;

/// The most models that are listed at once.
const LISTED: usize = 6;
/// What the other rows and the frame need.
const REST: usize = 6;
/// The lead and the name of a row.
const NAMES: usize = 10;

/// A text in as many rows as it needs.
fn wrapped(text: &str, inside: u16, style: ratatui::style::Style) -> Vec<Line<'static>> {
    let rows = word_wrapped(&sanitize(text), inside).into_iter();
    rows.map(|row| Line::styled(row, style)).collect()
}

fn name(field: &ModelField, row: Row) -> String {
    let lead = if field.at == row { "> " } else { "  " };
    let name = match row {
        Row::Whom => "For",
        Row::Model => "Model",
        Row::Effort => "Effort",
    };
    format!("{lead}{name:<8}")
}

/// The rows of the field, with the models that fit what was typed below the second.
fn rows(field: &ModelField, room: usize, inside: u16, theme: &WorkflowTheme) -> Vec<Line<'static>> {
    let row = |row, text: &str| {
        let mark = if field.at == row { "‹ › " } else { "" };
        Line::styled(
            format!("{}{mark}{}", name(field, row), sanitize(text)),
            theme.normal,
        )
    };
    let mut lines = vec![row(Row::Whom, &field.whom())];
    let mut parts = vec![Span::styled(
        format!("{}{}", name(field, Row::Model), sanitize(&field.filter)),
        theme.normal,
    )];
    if field.at == Row::Model {
        let caret = theme.normal.add_modifier(Modifier::REVERSED);
        parts.push(Span::styled(" ", caret));
        if field.filter.is_empty() {
            parts.push(Span::styled(" type a part of its name", theme.muted));
        }
    }
    lines.push(Line::from(parts));
    let indent = " ".repeat(NAMES);
    let found: Vec<_> = field.found().collect();
    let most = LISTED.min(room.saturating_sub(REST)).max(1);
    let first = (field.picked + 1).saturating_sub(most);
    for (at, known) in found.iter().enumerate().skip(first).take(most) {
        let (lead, style) = match at == field.picked {
            true => ("> ", theme.normal),
            false => ("  ", theme.muted),
        };
        let price = known.price.as_deref().unwrap_or("no price is listed");
        let text = format!("{} on {} · {price}", known.model, known.provider);
        let text = clean(&text, inside.saturating_sub(NAMES as u16 + 2));
        lines.push(Line::styled(format!("{indent}{lead}{text}"), style));
    }
    let more = found.len().saturating_sub(first + most);
    let says = match &field.known {
        None => Some("Hermes is asked which models there are.".to_owned()),
        Some(_) if found.is_empty() => Some("No model has these words.".to_owned()),
        Some(_) if more > 0 || first > 0 => {
            Some(format!("{} of {}", field.picked + 1, found.len()))
        }
        Some(_) => None,
    };
    lines.extend(says.map(|says| Line::styled(format!("{indent}  {says}"), theme.muted)));
    lines.push(row(Row::Effort, field.effort.word()));
    lines
}

pub(super) fn draw(
    area: Rect,
    keys: Keys<'_>,
    theme: &WorkflowTheme,
    styles: Option<&ViewStyles>,
    buf: &mut Buffer,
) {
    let state = keys.state;
    let Some(field) = state.model_field() else {
        return;
    };
    let width = area.width.saturating_sub(2);
    let room = usize::from(area.height.saturating_sub(4));
    if width < 12 || room == 0 {
        return;
    }
    let inside = width - 4;
    let mut lines = match &field.question {
        Some(offer) => {
            let said = offer.lines.iter();
            let mut lines: Vec<_> = said
                .flat_map(|line| wrapped(line, inside, theme.normal))
                .collect();
            let revision: String = offer.revision().chars().take(12).collect();
            lines.push(Line::styled(format!("Revision {revision}"), theme.muted));
            lines
        }
        None => rows(field, room, inside, theme),
    };
    match &state.footer {
        _ if field.is_busy => {
            let says = "Hermes is asked about this model.";
            lines.extend(wrapped(says, inside, theme.muted));
        }
        Some(problem) => lines.extend(wrapped(problem, inside, theme.warning)),
        None if field.question.is_none() => {
            let help = "It gets work when the models before it are closed. The limits stay.";
            lines.extend(wrapped(help, inside, theme.muted));
        }
        None => {}
    }
    fit(&mut lines, (inside, room), theme);
    let height = (lines.len() + 2) as u16;
    let place = Rect::new(area.x + 1, area.bottom() - 1 - height, width, height);
    Clear.render(place, buf);
    let hints: &[&str] = match (&field.question, field.at) {
        (Some(_), _) => &[" y Add it · Esc Back ", " y · Esc "],
        (None, Row::Model) => &[
            " Enter See what it means · Up Down Choose · Tab Next row · Esc Close ",
            " Enter Next · Up Down Choose · Tab Row · Esc Close ",
            " Enter · Up Down · Tab · Esc ",
        ],
        (None, _) => &[
            " Enter See what it means · Left Right Change · Tab Next row · Esc Close ",
            " Enter Next · Left Right Change · Tab Row · Esc Close ",
            " Enter · Left Right · Tab · Esc ",
        ],
    };
    let fits = |hint: &&&str| hint.width() <= usize::from(width - 2);
    let hint = hints.iter().find(fits).copied().unwrap_or_default();
    workflow_block(" Add a model ".to_owned(), theme, styles)
        .title_bottom(Line::styled(hint, theme.muted))
        .render(place, buf);
    for (y, line) in lines.into_iter().enumerate() {
        let row = Rect::new(place.x + 2, place.y + 1 + y as u16, inside, 1);
        line.render(row, buf);
    }
}
