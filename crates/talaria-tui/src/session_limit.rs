//! The question for the token limit that goes with a yes for the whole session.

use ratatui::{buffer::Buffer, layout::Rect};
use talaria_app::hivecode_plan::LimitField;

use crate::{
    composer::wrap::display_width,
    history::word_wrapped,
    hivecode_plan::{fit, put, put_hints},
    theme::surfaces::ViewStyles,
    workflow_view::WorkflowTheme,
};

const QUESTION: [&str; 2] = [
    "Say yes to plans and swarms for this whole session?",
    "Yes for this whole session?",
];
const TOKENS: [&str; 2] = ["Most tokens for each plan: ", "Tokens per plan: "];
const COVERED: &str = "Later ones start without a question. A new check, a plan from a file and \
                       whatever is unclear still ask. /session-yes off takes it back.";
const KEYS: [&str; 3] = [
    "Enter Yes, and start this one · 0-9 Another limit · Esc Back",
    "Enter Yes, start · 0-9 Limit · Esc Back",
    "Enter Yes · Esc Back",
];

/// Fills `area` with the question. Gives the place of the text cursor.
pub(crate) fn draw(
    limit: &LimitField,
    area: Rect,
    buf: &mut Buffer,
    theme: &WorkflowTheme,
    styles: &ViewStyles,
) -> Option<(u16, u16)> {
    let last = area.height.checked_sub(1)?;
    let number = limit.text();
    let room = usize::from(area.width).saturating_sub(display_width(number) + 1);
    let label = TOKENS.iter().find(|label| display_width(label) <= room);
    let label = label.unwrap_or(&TOKENS[1]);
    let (note, is_wrong) = limit.note();
    let note_style = if is_wrong { theme.warning } else { theme.muted };
    let note = match (note, is_wrong) {
        ("", _) => Vec::new(),
        (note, true) => word_wrapped(note, area.width),
        (note, false) => word_wrapped(&format!("Proposed: {note}."), area.width),
    };
    let covered = word_wrapped(COVERED, area.width);
    // The empty rows give way first.
    let gap = u16::from(note.len() + covered.len() + 5 <= usize::from(last));
    put(area, 0, fit(&QUESTION, area.width), theme.selected, buf);
    let row = 1 + gap;
    put(area, row, &format!("{label}{number}"), theme.normal, buf);
    let texts = note.iter().map(|line| Some((line, note_style)));
    let gaps = std::iter::repeat_n(None, usize::from(gap));
    let texts = texts
        .chain(gaps)
        .chain(covered.iter().map(|line| Some((line, theme.normal))));
    for (row, text) in (row + 1..last).zip(texts) {
        if let Some((text, style)) = text {
            put(area, row, text, style, buf);
        }
    }
    put_hints(area, last, fit(&KEYS, area.width), theme, styles, buf);
    let before = display_width(label) + display_width(&number[..limit.caret()]);
    let column = u16::try_from(before).ok()?.min(area.width.checked_sub(1)?);
    Some((area.x + column, area.y + row))
}
