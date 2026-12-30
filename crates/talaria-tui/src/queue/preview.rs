//! Indicator, preview, and the composer title for a queue.
//!
//! Issue 232. Queue and steer.

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use talaria_core::queue::{QueueView, QueuedRow, RowStatus, WaitingAge};

use crate::history::sanitize;
use crate::keys::{Action, KeyMap};
use crate::prompts::approval::wrap_hint_segments;
use crate::theme::surfaces::{ViewStyles, tokens as t};
use crate::tool_cell::{cut_to, spaces, text_width};

/// The preview shows at most this many lines.
const PREVIEW_LINES: usize = 5;
/// The selection window shows at most this many rows.
const WINDOW_ROWS: usize = 8;
/// From this width the label spells `queued`; narrower it is `q(n)`.
const WIDE: u16 = 60;
/// From this width the hint line is written out in full.
const FULL_HINT: u16 = 100;
/// The label always sits at least this far from the text it follows.
const GAP: usize = 2;
/// Leave room for a wide character and the ellipsis before adding a shortcut.
const MIN_PROMPT_WIDTH: usize = 3;
/// The age of a row is left out before its prompt gets shorter than this.
const PROMPT_BEFORE_AGE: usize = 16;
/// The name of the sender is left out when it has no more columns than this.
const MIN_SENDER_WIDTH: usize = 6;

const STEERING_PREFIX: &str = "↳ steering into the running turn: ";
const LOST_ROW: &str = "⚠ lost in a gateway restart · d to discard";
const HINT_FULL: &str =
    "enter edit · d remove · s steer · n send now (stops the turn) · K/J move · esc back";
const HINT_MID: &str = "enter edit · d remove · s steer · n now · K/J move · esc";
const HINT_NARROW: &str = "⏎ e · d · s · n · K/J · esc";

/// Active shortcuts shared by the queue preview and the composer. Unbound actions have no label.
#[derive(Debug)]
pub struct QueueKeyLabels {
    pub select: Option<String>,
    pub resume: Option<String>,
    pub send_now: Option<String>,
    pub steer: Option<String>,
}

impl QueueKeyLabels {
    #[must_use]
    pub fn from_keymap(keys: &KeyMap) -> Self {
        Self {
            select: keys.label(Action::QueueSelect),
            resume: keys.label(Action::QueueResume),
            send_now: keys.label(Action::ComposerSendNow),
            steer: keys.label(Action::ComposerSteer),
        }
    }
}

/// The right-aligned count. No label when `count` is 0.
///
/// Issue 232. Queue and steer.
#[must_use]
pub fn render_indicator(count: usize, paused: bool, width: u16) -> Span<'static> {
    Span::styled(indicator_text(count, paused, width), dim())
}

/// At most five dimmed preview lines, or at most ten selection lines.
///
/// `show_select_hint` includes the default selection key.
#[must_use]
pub fn render_preview(view: &QueueView, width: u16, show_select_hint: bool) -> Vec<Line<'static>> {
    render_preview_with_theme(view, width, show_select_hint, &ViewStyles::default())
}

/// Draw the queue on the inline conversation surface using the current theme.
#[must_use]
pub fn render_preview_with_theme(
    view: &QueueView,
    width: u16,
    show_select_hint: bool,
    theme: &ViewStyles,
) -> Vec<Line<'static>> {
    static DEFAULTS: std::sync::LazyLock<QueueKeyLabels> =
        std::sync::LazyLock::new(|| QueueKeyLabels::from_keymap(&KeyMap::defaults()));
    render_preview_with_keys(view, width, show_select_hint, theme, &DEFAULTS)
}

/// Draw the queue with the shortcuts active in this terminal.
#[must_use]
pub fn render_preview_with_keys(
    view: &QueueView,
    width: u16,
    show_select_hint: bool,
    theme: &ViewStyles,
    keys: &QueueKeyLabels,
) -> Vec<Line<'static>> {
    let styles = PreviewStyles::new(theme);
    let columns = usize::from(width);
    let label = cut_to(
        &indicator_text(view.rows.len(), view.paused, width),
        columns,
    );
    let selecting = view.selected.is_some() && view.editing.is_none();
    let held = view.paused
        && !view
            .rows
            .first()
            .is_some_and(|row| row.status == RowStatus::Unknown);
    let mut hint = String::new();
    if show_select_hint
        && !selecting
        && !held
        && view.editing.is_none()
        && !label.is_empty()
        && let Some(select) = &keys.select
    {
        // A lost prompt needs enough space to explain why the queue paused.
        let minimum = if view.paused {
            text_width("⚠ lost in a gateway restart")
        } else {
            MIN_PROMPT_WIDTH
        };
        let room = columns.saturating_sub(text_width(&label) + GAP + minimum);
        let full = format!(" · {select} select");
        if text_width(&full) <= room {
            hint = full;
        } else if text_width(select) < room {
            hint = format!(" {select}");
        }
    }

    // The label takes the end of the first line, so that line's text gives way for it.
    let reserve = if label.is_empty() {
        0
    } else {
        text_width(&label) + text_width(&hint) + GAP
    };
    let mut lines: Vec<Line<'static>> = Vec::new();
    if let Some(newest) = view.steering.last() {
        let more = view.steering.len() - 1;
        let suffix = if more > 0 {
            format!(" (+{more} more)")
        } else {
            String::new()
        };
        lines.push(body_line(
            STEERING_PREFIX,
            &first_line(newest),
            &suffix,
            styles.action,
            columns.saturating_sub(reserve),
        ));
    }

    if selecting {
        push_selection(&mut lines, view, columns, reserve, &styles, keys, held);
    } else {
        let mut banner = if held {
            held_hint(keys, width)
        } else {
            Vec::new()
        };
        // Keep room for the first prompt even with a steering line on a narrow screen.
        banner.truncate(PREVIEW_LINES - lines.len() - 1);
        let room = PREVIEW_LINES - lines.len() - banner.len();
        push_preview(&mut lines, view, columns, reserve, &styles, room);
        lines.extend(
            banner
                .into_iter()
                .map(|text| Line::styled(text, styles.action)),
        );
    }

    if let Some(first) = lines.first_mut() {
        add_label(first, &label, hint, columns, &styles);
    }
    lines
}

/// Composer title while an edit is open, or `Sending…` while a submit is unconfirmed.
///
/// Issue 232. Queue and steer.
#[must_use]
pub fn composer_title(view: &QueueView) -> Option<String> {
    if let Some((index, total)) = view.editing {
        return Some(format!(
            "editing queued prompt {index} of {total} · enter save · esc cancel"
        ));
    }
    (view.sending > 0).then(|| "Sending…".to_string())
}

fn dim() -> Style {
    Style::default().add_modifier(Modifier::DIM)
}

pub(super) struct PreviewStyles {
    label: Style,
    text: Style,
    selected: Style,
    warning: Style,
    action: Style,
    overflow: Style,
}

impl PreviewStyles {
    pub(super) fn new(theme: &ViewStyles) -> Self {
        Self {
            label: theme.inline(t::QUEUE_LABEL, dim()),
            text: theme.inline(t::QUEUE_TEXT, dim()),
            selected: theme.inline_selection(t::QUEUE_SELECTED, Style::default().bold()),
            warning: theme.inline(t::ALERT_WARNING, dim()),
            action: theme.inline(t::QUEUE_ACTION, dim()),
            overflow: theme.inline(t::QUEUE_OVERFLOW, dim()),
        }
    }

    pub(super) fn text(&self) -> Style {
        self.text
    }

    fn row(&self, row: &QueuedRow) -> Style {
        if row.status == RowStatus::Unknown {
            self.warning
        } else {
            self.text
        }
    }
}

fn indicator_text(count: usize, paused: bool, width: u16) -> String {
    if count == 0 {
        return String::new();
    }
    match (width >= WIDE, paused) {
        (true, true) => format!("queued ({count}) · paused"),
        (true, false) => format!("queued ({count})"),
        (false, true) => format!("q({count})!"),
        (false, false) => format!("q({count})"),
    }
}

/// The default shortcuts and the command fit together at 60 columns.
fn held_hint(keys: &QueueKeyLabels, width: u16) -> Vec<String> {
    let select = keys.select.as_deref().unwrap_or("/queue");
    let action = match &keys.resume {
        Some(resume) => format!("{select} then {resume} to resume"),
        None => format!("{select} select"),
    };
    wrap_hint_segments(
        &format!(
            "Held after Stop · {action} · /queue resume · A new message releases the hold · Held prompts run first"
        ),
        width,
    )
}

/// Rows from the head, then `+m more`, within the space left by steering and the hold notice.
fn push_preview(
    lines: &mut Vec<Line<'static>>,
    view: &QueueView,
    columns: usize,
    reserve: usize,
    styles: &PreviewStyles,
    room: usize,
) {
    let rows = &view.rows;
    let shown = if room == 1 {
        rows.len().min(1)
    } else if rows.len() <= room {
        rows.len()
    } else {
        room.saturating_sub(1)
    };
    for row in &rows[..shown] {
        let room = room_for(lines, columns, reserve);
        lines.push(row_line(
            "",
            row,
            view.waiting_ages.get(&row.admission_id),
            view.sent_by.get(&row.admission_id).map(String::as_str),
            styles.row(row),
            room,
        ));
    }
    if shown < rows.len() && shown < room {
        let rest = rows.len() - shown;
        let room = room_for(lines, columns, reserve);
        lines.push(body_line(
            "",
            &format!("+{rest} more"),
            "",
            styles.overflow,
            room,
        ));
    }
}

/// A window of up to eight rows around the selection, then the hint line.
fn push_selection(
    lines: &mut Vec<Line<'static>>,
    view: &QueueView,
    columns: usize,
    reserve: usize,
    styles: &PreviewStyles,
    keys: &QueueKeyLabels,
    held: bool,
) {
    let total = view.rows.len();
    let selected = view.selected.unwrap_or(0).min(total.saturating_sub(1));
    // The window only moves when the selection would leave it.
    let start = selected.saturating_sub(WINDOW_ROWS - 1);
    let end = (start + WINDOW_ROWS).min(total);
    for (index, row) in view.rows.iter().enumerate().take(end).skip(start) {
        let (prefix, style) = if index == selected {
            ("› ", styles.selected)
        } else {
            ("  ", styles.row(row))
        };
        let room = room_for(lines, columns, reserve);
        lines.push(row_line(
            prefix,
            row,
            view.waiting_ages.get(&row.admission_id),
            view.sent_by.get(&row.admission_id).map(String::as_str),
            style,
            room,
        ));
    }
    let above = start;
    let below = total - end;
    let suffix = if above > 0 || below > 0 {
        format!(" (+{above} above, +{below} below)")
    } else {
        String::new()
    };
    let hint = if columns >= usize::from(FULL_HINT) {
        HINT_FULL
    } else if columns >= usize::from(WIDE) {
        HINT_MID
    } else {
        HINT_NARROW
    };
    let with_resume;
    let hint = if held && let Some(resume) = &keys.resume {
        let verb = if columns >= usize::from(WIDE) {
            " resume"
        } else {
            ""
        };
        with_resume = format!("{resume}{verb} · {hint}");
        &with_resume
    } else {
        hint
    };
    let room = room_for(lines, columns, reserve);
    lines.push(body_line("", hint, &suffix, styles.action, room));
}

/// Columns for the next line: the first line gives up the label's columns.
fn room_for(lines: &[Line<'static>], columns: usize, reserve: usize) -> usize {
    if lines.is_empty() {
        columns.saturating_sub(reserve)
    } else {
        columns
    }
}

fn row_line(
    prefix: &str,
    row: &QueuedRow,
    age: Option<&WaitingAge>,
    sender: Option<&str>,
    style: Style,
    columns: usize,
) -> Line<'static> {
    if row.status == RowStatus::Unknown {
        return body_line(prefix, LOST_ROW, "", style, columns);
    }
    let extra = row.text.lines().count().saturating_sub(1);
    let more = if extra > 0 {
        format!(" (+{extra} lines)")
    } else {
        String::new()
    };
    let age = match &row.status {
        RowStatus::Queued if !row.steering => age.map_or_else(String::new, age_text),
        // A state this client does not know, in the word of Hermes.
        RowStatus::Other(word) => format!(" · {word}"),
        _ => String::new(),
    };
    let text = first_line(row);
    let fixed = text_width(prefix) + text_width(&more);
    let room = columns.saturating_sub(fixed + text_width(&text) + text_width(&age));
    let from = sender.map_or_else(String::new, |name| sender_text(name, room));
    // A long prompt gives way to its age, but not so far that nobody can tell which one it is.
    let least = text_width(&text).min(PROMPT_BEFORE_AGE);
    let age = if fixed + least + text_width(&age) <= columns {
        age
    } else {
        String::new()
    };
    let suffix = format!("{more}{from}{age}");
    body_line(prefix, &text, &suffix, style, columns)
}

fn age_text(age: &WaitingAge) -> String {
    let elapsed = if age.minutes < 60 {
        format!("{}m", age.minutes)
    } else {
        format!("{}h{:02}m", age.minutes / 60, age.minutes % 60)
    };
    let minimum = if age.minimum { "+" } else { "" };
    format!(" · waiting {elapsed}{minimum}")
}

/// The program that sent a row, in the room that the prompt and its age leave. A name that has
/// no room for its first letters is left out.
fn sender_text(name: &str, room: usize) -> String {
    let name = sanitize(name.lines().next().unwrap_or(""));
    let lead = " · from ";
    let left = room.saturating_sub(text_width(lead));
    if text_width(&name) <= left {
        format!("{lead}{name}")
    } else if left > MIN_SENDER_WIDTH {
        format!("{lead}{}", cut_to(&name, left))
    } else {
        String::new()
    }
}

fn first_line(row: &QueuedRow) -> String {
    first_words(&row.text)
}

/// The first line of a text with controls and direction marks made visible.
pub(super) fn first_words(text: &str) -> String {
    sanitize(text.lines().next().unwrap_or("")).into_owned()
}

/// `prefix`, `text` and `suffix` in one line. The text gives way with `…` when they do not
/// fit, and the suffix stays whole. The line leaves room for a label at the end of the line.
pub(super) fn body_line(
    prefix: &str,
    text: &str,
    suffix: &str,
    style: Style,
    columns: usize,
) -> Line<'static> {
    let fixed = text_width(prefix) + text_width(suffix);
    let body = if fixed + text_width(text) <= columns {
        format!("{prefix}{text}{suffix}")
    } else if columns > fixed + 1 {
        format!("{prefix}{}{suffix}", cut_to(text, columns - fixed))
    } else {
        cut_to(&format!("{prefix}{text}{suffix}"), columns)
    };
    Line::from(Span::styled(body, style))
}

/// Right-align `label` on `line`, which was already cut to leave room for it.
fn add_label(
    line: &mut Line<'static>,
    label: &str,
    hint: String,
    columns: usize,
    styles: &PreviewStyles,
) {
    if label.is_empty() {
        return;
    }
    let used: usize = line
        .spans
        .iter()
        .map(|span| text_width(&span.content))
        .sum();
    let pad = columns.saturating_sub(used + text_width(label) + text_width(&hint));
    line.spans.push(Span::styled(spaces(pad), styles.label));
    line.spans
        .push(Span::styled(label.to_owned(), styles.label));
    if !hint.is_empty() {
        line.spans.push(Span::styled(hint, styles.action));
    }
}
