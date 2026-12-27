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

/// Initial highlighted row for an approval card.
///
/// The permanent choice (`always`) is never the default selection. When `always` is the sole
/// offered choice, returns `None` so the card opens unselected and plain Enter cannot confirm a
/// permanent grant by accident.
#[must_use]
pub fn default_selection(choices: &[&str]) -> Option<usize> {
    if choices.is_empty() {
        return None;
    }
    if choices.first().copied().is_some_and(is_permanent_choice) {
        if let Some(deny) = choices.iter().position(|&choice| choice == "deny") {
            return Some(deny);
        }
        return choices
            .iter()
            .position(|&choice| !is_permanent_choice(choice));
    }
    Some(0)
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

/// Format the permanent approval choice (`always`) inside a tight vertical budget (`max_rows`),
/// reserving visible space for `"Always allow"` and `"(saved to Hermes config)"` before any
/// description text so a long description cannot push the permanent-persistence warning off a
/// narrow screen (such as a `40×10` or `40×11` fleet peek).
#[must_use]
pub fn format_compact_permanent_lines(
    description: Option<&str>,
    profile: &str,
    card_width: u16,
    prefix: &str,
    index: usize,
    max_rows: usize,
) -> Vec<String> {
    const PERSIST: &str = "(saved to Hermes config)";
    let width = usize::from(card_width.max(1));
    let prefix_cols = display_cols(prefix);
    let inner = width.saturating_sub(prefix_cols);
    let scope = match bounded_inline_text(Some(profile), MAX_PROFILE_COLS) {
        Some(name) => format!("in profile {name}"),
        None => "in this profile".to_owned(),
    };

    if max_rows <= 1 {
        let number = format!("{}. ", index + 1);
        let one_row_plain = format!("Always allow {PERSIST}");
        if prefix_cols + display_cols(&one_row_plain) <= width {
            return vec![format!("{prefix}{one_row_plain}")];
        }
        if prefix.starts_with('›') {
            let marked = format!("› {one_row_plain}");
            if display_cols(&marked) <= width {
                return vec![marked];
            }
        }
        if display_cols(&number) + display_cols(&one_row_plain) <= width {
            return vec![format!("{number}{one_row_plain}")];
        }
        if display_cols(&one_row_plain) <= width {
            return vec![one_row_plain];
        }
        return vec![truncate_columns(&one_row_plain, width)];
    }

    // Try a single wide row first when everything (including scope and persistence) fits.
    let wide_suffix = format!("{scope} {PERSIST}");
    let wide_plain = format!("Always allow {wide_suffix}");
    if prefix_cols + display_cols(&wide_plain) <= width {
        let desc_room = width.saturating_sub(prefix_cols + 16 + display_cols(&wide_suffix));
        if desc_room >= 4
            && let Some(desc) = bounded_inline_text(description, desc_room.min(MAX_DESC_COLS))
        {
            return vec![format!("{prefix}Always allow '{desc}' {wide_suffix}")];
        }
        return vec![format!("{prefix}{wide_plain}")];
    }

    // Two-row compact form: Row 1 keeps "Always allow" + profile scope (plus a short description
    // only when room remains on Row 1); Row 2 keeps "(saved to Hermes config)" intact.
    let lead = "Always allow ";
    let lead_cols = display_cols(lead);
    let scope_row = if lead_cols + display_cols(&scope) <= inner {
        let desc_room = inner.saturating_sub(lead_cols + 3 + display_cols(&scope));
        if desc_room >= 4
            && let Some(desc) = bounded_inline_text(description, desc_room.min(MAX_DESC_COLS))
        {
            format!("{prefix}Always allow '{desc}' {scope}")
        } else {
            format!("{prefix}{lead}{scope}")
        }
    } else {
        let profile_lead = "Always allow in profile ";
        let profile_room = inner.saturating_sub(display_cols(profile_lead));
        if profile_room >= 3
            && let Some(name) = bounded_inline_text(Some(profile), profile_room)
        {
            format!("{prefix}{profile_lead}{name}")
        } else if display_cols("Always allow in this profile") <= inner {
            format!("{prefix}Always allow in this profile")
        } else {
            format!("{prefix}Always allow")
        }
    };

    let persist_row = if prefix_cols + display_cols(PERSIST) <= width {
        format!("{}{PERSIST}", " ".repeat(prefix_cols))
    } else if 2 + display_cols(PERSIST) <= width {
        format!("  {PERSIST}")
    } else if display_cols(PERSIST) <= width {
        PERSIST.to_owned()
    } else {
        truncate_columns(PERSIST, width)
    };

    vec![scope_row, persist_row]
}

/// Format a compact single-row label for the `session` choice when a narrow vertical budget
/// requires keeping choices concise.
#[must_use]
pub fn format_compact_session_line(
    description: Option<&str>,
    card_width: u16,
    prefix: &str,
) -> String {
    let width = usize::from(card_width.max(1));
    let prefix_cols = display_cols(prefix);
    let inner = width.saturating_sub(prefix_cols);
    // "Allow '' for this session" = 25 fixed columns.
    let desc_room = inner.saturating_sub(25);
    if desc_room >= 4
        && let Some(desc) = bounded_inline_text(description, desc_room.min(MAX_DESC_COLS))
    {
        return format!("{prefix}Allow '{desc}' for this session");
    }
    let plain = "Allow for this session";
    if prefix_cols + display_cols(plain) <= width {
        format!("{prefix}{plain}")
    } else {
        truncate_columns(&format!("{prefix}{plain}"), width)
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

/// Wrap only between actions. Clip an action that cannot fit on a line of its own.
#[must_use]
pub fn wrap_hint_segments(hint: &str, width: u16) -> Vec<String> {
    const SEP: &str = " · ";
    const SEP_COLS: usize = 3;

    if width == 0 {
        return Vec::new();
    }
    let limit = usize::from(width);
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_cols = 0usize;

    for segment in hint.split(SEP) {
        let seg_cols = display_cols(segment);
        if !current.is_empty() && current_cols + SEP_COLS + seg_cols > limit {
            lines.push(std::mem::take(&mut current));
            current_cols = 0;
        }
        if seg_cols > limit {
            lines.push(truncate_columns(segment, limit));
            continue;
        }
        if !current.is_empty() {
            current.push_str(SEP);
            current_cols += SEP_COLS;
        }
        current.push_str(segment);
        current_cols += seg_cols;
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

pub(super) fn truncate_columns(text: &str, max_cols: usize) -> String {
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

#[cfg(test)]
mod tests {
    use super::wrap_hint_segments;

    #[test]
    fn hint_segments_fit_exactly_or_move_as_a_whole() {
        let hint = "Enter send · Esc skip";
        assert_eq!(wrap_hint_segments(hint, 21), [hint]);
        assert_eq!(wrap_hint_segments(hint, 20), ["Enter send", "Esc skip"]);
    }

    #[test]
    fn ellipsis_preserves_whole_graphemes_and_adjacent_hints() {
        assert_eq!(
            wrap_hint_segments("Go · e\u{301}界界界 · Esc", 4),
            ["Go", "e\u{301}界…", "Esc"]
        );
        assert_eq!(wrap_hint_segments("界", 1), ["…"]);
        assert!(wrap_hint_segments("界", 0).is_empty());
    }
}
