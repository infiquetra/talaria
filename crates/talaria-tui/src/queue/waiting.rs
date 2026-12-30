//! The prompts that wait for Hermes to come back, below the queue.

use ratatui::text::Line;
use talaria_core::queue::waiting::{WaitingRow, WaitingView, WaitsFor};

use super::preview::{PreviewStyles, QueueKeyLabels, body_line, first_words};
use crate::theme::surfaces::ViewStyles;
use crate::tool_cell::text_width;

/// The prompt keeps at least this many columns before the words behind it get shorter.
const MIN_PROMPT: usize = 16;

/// One line for each waiting prompt of this conversation, oldest first, and one for those of
/// other conversations. No line when nothing waits.
#[must_use]
pub fn render_waiting(
    view: &WaitingView,
    width: u16,
    keys: &QueueKeyLabels,
    theme: &ViewStyles,
) -> Vec<Line<'static>> {
    let styles = PreviewStyles::new(theme);
    let columns = usize::from(width);
    let next_back = view.rows.iter().rposition(|row| row.can_go_back);
    let mut lines: Vec<Line<'static>> = view
        .rows
        .iter()
        .enumerate()
        .map(|(at, row)| {
            let hint = (next_back == Some(at)).then(|| hint(view, keys)).flatten();
            let suffix = suffix(row, hint.as_deref(), columns);
            body_line("", &first_words(&row.text), &suffix, styles.text(), columns)
        })
        .collect();
    if view.elsewhere > 0 {
        let count = view.elsewhere;
        let text = if count == 1 {
            "1 prompt for another session waits for Hermes to come back".to_owned()
        } else {
            format!("{count} prompts for other sessions wait for Hermes to come back")
        };
        lines.push(body_line("", &text, "", styles.text(), columns));
    }
    lines
}

/// The key that takes back the newest one that can go back. Esc belongs to a turn while one runs.
fn hint(view: &WaitingView, keys: &QueueKeyLabels) -> Option<String> {
    let key = if view.turn_running {
        keys.select.as_deref()?
    } else {
        "esc"
    };
    Some(format!(" · {key} takes it back"))
}

/// The longest words that leave room for the prompt.
fn suffix(row: &WaitingRow, hint: Option<&str>, columns: usize) -> String {
    let (long, short) = match row.waits_for {
        WaitsFor::Hermes => (" · waits for Hermes to come back", " · waits for Hermes"),
        WaitsFor::Receipt => (" · waits for Hermes to confirm it", " · not confirmed"),
    };
    let extra = row.text.lines().count().saturating_sub(1);
    let more = if extra > 0 {
        format!(" (+{extra} lines)")
    } else {
        String::new()
    };
    let prompt = text_width(&first_words(&row.text)).min(MIN_PROMPT);
    // The key stands nowhere else, so the other words get shorter before it goes.
    let with_key = hint.into_iter().flat_map(|hint| {
        [
            format!("{more}{long}{hint}"),
            format!("{more}{short}{hint}"),
            format!("{short}{hint}"),
        ]
    });
    with_key
        .chain([format!("{more}{long}"), long.to_owned(), short.to_owned()])
        .find(|suffix| text_width(suffix) + prompt <= columns)
        .unwrap_or_default()
}
