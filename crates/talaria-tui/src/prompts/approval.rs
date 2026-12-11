//! The approval card: choice ordering, scoped labels, timeout wording, and hint wrapping.

use std::borrow::Cow;
use std::time::Instant;

use unicode_segmentation::UnicodeSegmentation;

use crate::history::{grapheme_width, sanitize};

/// Upper bound on the quoted description inside an option label on wide terminals.
const MAX_DESC_COLS: usize = 48;
/// Upper bound on the profile name inside a permanent approval label.
const MAX_PROFILE_COLS: usize = 24;
/// Raw character cap scanned from an untrusted description or profile before sanitizing,
/// keeping worst-case label formatting O(1) even for multi-megabyte payloads.
const MAX_RAW_CHARS: usize = 512;

/// The offered choices in display order: once, session, always, deny, then unknown ones.
pub fn display_choices(offered: &[String]) -> Vec<&str> {
    let mut result = Vec::new();
    for known in ["once", "session", "always", "deny"] {
        if offered.iter().any(|choice| choice == known) {
            result.push(known);
        }
    }
    result.extend(
        offered
            .iter()
            .map(String::as_str)
            .filter(|choice| !matches!(*choice, "once" | "session" | "always" | "deny")),
    );
    result
}

/// Whether `wire` is the permanent-allowlist approval choice.
#[must_use]
pub fn is_permanent_choice(wire: &str) -> bool {
    wire == "always"
}

/// Whether `wire` is one of the known scoped approval choices whose label is formatted locally.
#[must_use]
pub fn is_known_choice(wire: &str) -> bool {
    matches!(wire, "once" | "session" | "always" | "deny")
}

/// Initial highlighted row for an approval card. The permanent choice (`always`) is never the
/// default selection when any other choice is offered.
#[must_use]
pub fn default_selection(choices: &[&str]) -> usize {
    if choices.first().copied().is_some_and(is_permanent_choice) {
        if let Some(deny) = choices.iter().position(|&choice| choice == "deny") {
            return deny;
        }
        if let Some(safe) = choices
            .iter()
            .position(|&choice| !is_permanent_choice(choice))
        {
            return safe;
        }
    }
    0
}

/// Format an offered approval choice for display on a card of `card_width` columns whose row
/// marker + number prefix occupies `prefix_cols` columns.
///
/// Unknown wire choices are returned borrowed so the caller can apply its own bounded display
/// cap and sanitization without allocating for oversized payloads.
#[must_use]
pub fn format_choice_label<'a>(
    wire: &'a str,
    description: Option<&str>,
    profile: &str,
    card_width: u16,
    prefix_cols: usize,
) -> Cow<'a, str> {
    match wire {
        "once" => Cow::Borrowed("Allow once"),
        "deny" => Cow::Borrowed("Deny"),
        "session" => {
            // Fixed columns of "Allow '' for this session" = 25.
            let desc_budget = description_budget(card_width, prefix_cols, 25);
            match bounded_inline_text(description, desc_budget) {
                Some(desc) => Cow::Owned(format!("Allow '{desc}' for this session")),
                None => Cow::Borrowed("Allow for this session"),
            }
        }
        "always" => {
            let scope = match bounded_inline_text(Some(profile), MAX_PROFILE_COLS) {
                Some(name) => format!("in profile {name}"),
                None => "in this profile".to_owned(),
            };
            let suffix = format!("{scope} (saved to Hermes config)");
            // Fixed columns of "Always allow '' " (16) + suffix.
            let fixed_cols = 16 + display_cols(&suffix);
            let desc_budget = description_budget(card_width, prefix_cols, fixed_cols);
            match bounded_inline_text(description, desc_budget) {
                Some(desc) => Cow::Owned(format!("Always allow '{desc}' {suffix}")),
                None => Cow::Owned(format!("Always allow {suffix}")),
            }
        }
        other => Cow::Borrowed(other),
    }
}

/// Format the approval timeout sentence strictly from event-driven timestamps (zero timers).
///
/// Restored or replayed cards omit any second count because Hermes replays the original
/// `timeout_s` without subtracting time elapsed before this client attached.
#[must_use]
pub fn format_timeout_notice(
    timeout_s: Option<f64>,
    arrived_at: Option<Instant>,
    now: Option<Instant>,
    replayed: bool,
) -> Option<String> {
    let seconds = timeout_s?;
    if replayed || !seconds.is_finite() || seconds < 0.0 {
        return Some("Hermes denies this if it is not answered in time.".to_owned());
    }
    let total = seconds.floor() as u64;
    let elapsed = arrived_at.zip(now).map_or(0, |(at, current)| {
        current.saturating_duration_since(at).as_secs()
    });
    if elapsed == 0 {
        Some(format!(
            "Hermes denies this after {total} s without an answer."
        ))
    } else {
        let remaining = total.saturating_sub(elapsed);
        Some(format!(
            "Hermes denies this after {total} s without an answer ({remaining} s left)."
        ))
    }
}

/// Pack ` · `-separated hint segments onto lines of at most `width` display columns, breaking
/// strictly on separator boundaries whenever each segment fits on a single line.
#[must_use]
pub fn wrap_hint_segments(hint: &str, width: u16) -> Vec<String> {
    const SEP: &str = " · ";
    const SEP_COLS: usize = 3;

    if !hint.contains(SEP) {
        return vec![hint.to_owned()];
    }
    let limit = usize::from(width.max(1));
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_cols = 0usize;

    for segment in hint.split(SEP) {
        let seg_cols = display_cols(segment);
        if current.is_empty() {
            current.push_str(segment);
            current_cols = seg_cols;
        } else if current_cols + SEP_COLS + seg_cols <= limit {
            current.push_str(SEP);
            current.push_str(segment);
            current_cols += SEP_COLS + seg_cols;
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(segment);
            current_cols = seg_cols;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn description_budget(card_width: u16, prefix_cols: usize, fixed_cols: usize) -> usize {
    let width = usize::from(card_width);
    let single_room = width.saturating_sub(prefix_cols.saturating_add(fixed_cols));
    if single_room >= 16 {
        single_room.min(MAX_DESC_COLS)
    } else {
        (width / 2).clamp(8, 24)
    }
}

fn bounded_inline_text(raw: Option<&str>, max_cols: usize) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Collapse ASCII line breaks, tabs and runs of spaces into single spaces, bounded to
    // MAX_RAW_CHARS so multi-megabyte untrusted payloads cannot stall rendering.
    let mut collapsed = String::new();
    let mut prev_space = false;
    let mut count = 0usize;
    let mut cut_raw = false;
    for ch in trimmed.chars() {
        if count >= MAX_RAW_CHARS {
            if !ch.is_ascii_whitespace() {
                cut_raw = true;
                break;
            }
            continue;
        }
        if matches!(ch, ' ' | '\t' | '\n' | '\r') {
            if !prev_space && !collapsed.is_empty() {
                collapsed.push(' ');
                prev_space = true;
                count += 1;
            }
        } else {
            collapsed.push(ch);
            prev_space = false;
            count += 1;
        }
    }
    let collapsed = collapsed.trim_end();
    if collapsed.is_empty() {
        return None;
    }
    let clean = sanitize(collapsed);
    if !cut_raw && display_cols(&clean) <= max_cols {
        return Some(clean.into_owned());
    }
    Some(truncate_columns(&clean, max_cols))
}

fn truncate_columns(text: &str, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }
    if max_cols == 1 {
        return "…".to_owned();
    }
    let budget = max_cols - 1;
    let mut out = String::new();
    let mut used = 0usize;
    for grapheme in text.graphemes(true) {
        let cols = usize::from(grapheme_width(grapheme));
        if used + cols > budget {
            break;
        }
        out.push_str(grapheme);
        used += cols;
    }
    let trimmed = out.trim_end();
    let mut result = trimmed.to_owned();
    result.push('…');
    result
}

pub(crate) fn display_cols(text: &str) -> usize {
    text.graphemes(true)
        .map(|g| usize::from(grapheme_width(g)))
        .sum()
}
