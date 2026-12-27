//! The field for another step of a piece, and the question that comes before it counts.
use super::{Keys, WorkflowTheme, workflow_block};
use crate::{
    history::{sanitize, word_wrapped},
    theme::surfaces::ViewStyles,
};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    text::Line,
    widgets::{Clear, Widget},
};
use unicode_width::UnicodeWidthStr;

pub(super) fn draw(
    area: Rect,
    keys: Keys<'_>,
    theme: &WorkflowTheme,
    styles: Option<&ViewStyles>,
    buf: &mut Buffer,
) {
    let state = keys.state;
    let Some(field) = state.step_field() else {
        return;
    };
    let width = area.width.saturating_sub(2);
    let room = usize::from(area.height.saturating_sub(4));
    if width < 12 || room == 0 {
        return;
    }
    let inside = width - 4;
    let mut lines: Vec<(String, Style)> = Vec::new();
    // What stands before the text of a row is as wide in the rows below it.
    let mut say = |lead: &str, text: &str, style| {
        let indent = lead.width() as u16;
        let rows = word_wrapped(&sanitize(text), inside.saturating_sub(indent));
        for (at, row) in rows.into_iter().enumerate() {
            let lead = if at == 0 {
                lead
            } else {
                &" ".repeat(indent.into())
            };
            lines.push((format!("{lead}{row}"), style));
        }
    };
    if let Some(offer) = &field.question {
        say("", &offer.question, theme.normal);
        let revision: String = offer.revision.chars().take(12).collect();
        say("", &format!("Revision {revision}"), theme.muted);
    } else {
        for (at, models) in field.steps.iter().enumerate() {
            let lead = if at == field.at { "> " } else { "  " };
            let last = match field.last == Some(at) {
                true => " · where it is now",
                false => "",
            };
            let text = format!("{models}{last}");
            say(&format!("{lead}Step {}  ", at + 1), &text, theme.normal);
        }
        if state.footer.is_none() {
            let help = match field.last == Some(field.steps.len() - 1) {
                true => {
                    "It is on the last step. For stronger models, start a new run with a charter that has another one."
                }
                false => "Step 1 is the weakest. A stronger model costs more, and the limits stay.",
            };
            say("", help, theme.muted);
        }
    }
    if let Some(problem) = &state.footer {
        say("", problem, theme.warning);
    }
    lines.truncate(room);
    let height = (lines.len() + 2) as u16;
    let place = Rect::new(area.x + 1, area.bottom() - 1 - height, width, height);
    Clear.render(place, buf);
    let hints: &[&str] = match &field.question {
        Some(_) => &[" y Move it · Esc Back ", " y · Esc "],
        None => &[
            " Enter See what it means · Up Down Another step · Esc Close ",
            " Enter Next · Up Down Step · Esc Close ",
            " Enter · Up Down · Esc ",
        ],
    };
    let fits = |hint: &&&str| hint.width() <= usize::from(width - 2);
    let hint = hints.iter().find(fits).copied().unwrap_or_default();
    let title = format!(" Step of {} ", sanitize(&field.piece));
    workflow_block(title, theme, styles)
        .title_bottom(Line::styled(hint, theme.muted))
        .render(place, buf);
    for (y, (text, style)) in lines.into_iter().enumerate() {
        let row = Rect::new(place.x + 2, place.y + 1 + y as u16, inside, 1);
        Line::styled(text, style).render(row, buf);
    }
}
