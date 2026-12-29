//! How a command, and the other texts of a hook, are written so that nothing in them can pass for
//! something else.

use std::fmt::Write;

use unicode_segmentation::UnicodeSegmentation;

use crate::text::is_neutralized;

/// How many letters outside ASCII a warning names.
const NAMED: usize = 4;
/// So many spaces in a row can push the rest of a command out of sight.
const MANY_SPACES: usize = 8;

/// One line of a page about a hook. Presentation wraps it and picks its colour.
#[derive(Clone, PartialEq, Eq)]
pub enum Part {
    Title(String),
    Text(String),
    Muted(String),
    Warning(String),
    /// One of several things.
    Item(String),
    /// Every character of it counts, so it is cut at the edge and not between words.
    Exact(String),
    Gap,
}

// A command can hold a key.
impl std::fmt::Debug for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Part(<private>)")
    }
}

/// A text as it is shown.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Shown {
    pub text: String,
    /// How many characters stand as a sign or as their code.
    coded: usize,
    first: String,
    foreign: Vec<char>,
    has_wide_gap: bool,
}

/// Characters that a terminal does not show, that change the order or the look of others, or that
/// this page uses for such ones itself.
fn needs_code(c: char) -> bool {
    if matches!(c, ' '..='~') {
        return false;
    }
    let is_right_to_left = matches!(u32::from(c),
        0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF);
    let is_private = matches!(u32::from(c), 0xE000..=0xF8FF | 0xF0000..);
    let is_ours = matches!(c, '\u{2400}'..='\u{2426}' | '\u{2039}' | '\u{203a}');
    is_neutralized(c) || is_right_to_left || is_private || is_ours || joins(c)
}

/// Whether it is drawn onto the character before it.
fn joins(c: char) -> bool {
    let pair: String = ['a', c].iter().collect();
    pair.graphemes(true).nth(1).is_none()
}

/// Write a text with nothing hidden in it: a control character as its picture, and any other
/// that does not show by itself as its code.
#[must_use]
pub fn visible(text: &str) -> Shown {
    let mut shown = Shown {
        has_wide_gap: text.contains(&" ".repeat(MANY_SPACES)),
        ..Shown::default()
    };
    for c in text.chars() {
        if !needs_code(c) {
            shown.text.push(c);
            if !c.is_ascii() && !shown.foreign.contains(&c) {
                shown.foreign.push(c);
            }
            continue;
        }
        let from = shown.text.len();
        match u32::from(c) {
            code @ 0..=0x1f => shown
                .text
                .push(char::from_u32(0x2400 + code).unwrap_or('\u{fffd}')),
            0x7f => shown.text.push('\u{2421}'),
            code => {
                let _ = write!(shown.text, "\u{2039}U+{code:04X}\u{203a}");
            }
        }
        if shown.coded == 0 {
            shown.first = shown.text[from..].to_owned();
        }
        shown.coded += 1;
    }
    shown
}

impl Shown {
    /// What to say below it when it is not what it seems at first sight.
    #[must_use]
    pub fn warnings(&self) -> Vec<Part> {
        let mut parts = Vec::new();
        let first = &self.first;
        match self.coded {
            0 => {}
            1 => parts.push(Part::Warning(format!(
                "1 character of it does not show by itself. It stands there as {first}."
            ))),
            n => parts.push(Part::Warning(format!(
                "{n} characters of it do not show by themselves. They stand there as signs or codes, the first one as {first}."
            ))),
        }
        if self.has_wide_gap {
            parts.push(Part::Warning(
                "It has many spaces in a row, and more text after them.".to_owned(),
            ));
        }
        if !self.foreign.is_empty() {
            let mut named: Vec<_> = self
                .foreign
                .iter()
                .take(NAMED)
                .map(|c| format!("{c} (U+{:04X})", u32::from(*c)))
                .collect();
            if self.foreign.len() > NAMED {
                named.push("others".to_owned());
            }
            parts.push(Part::Warning(format!(
                "It has characters that can look like plain letters or signs and are not: {}.",
                named.join(", ")
            )));
        }
        parts
    }
}

/// Without the space around it, by the rule of Hermes, which takes it off before it saves.
#[must_use]
pub fn trimmed(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

/// Whether Hermes would put the value of a setting into this text before it uses it.
#[must_use]
pub fn has_reference(text: &str) -> bool {
    text.split_once("${")
        .is_some_and(|(_, rest)| rest.contains('}'))
}

/// `a`, `a and b`, `a, b and c`.
pub(super) fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// `1 second`, `60 seconds`.
#[must_use]
pub fn seconds(count: u64) -> String {
    match count {
        1 => "1 second".to_owned(),
        _ => format!("{count} seconds"),
    }
}

/// What an event is, for the ones that people use hooks for.
#[must_use]
pub fn event_text(event: &str) -> &'static str {
    match event {
        "pre_tool_call" => "before a tool runs; the hook can stop it",
        "on_tool_start" => "when a tool starts",
        "post_tool_call" => "after a tool has run",
        "pre_llm_call" => "before a turn asks the model",
        "post_llm_call" => "after the model has answered a turn",
        "on_session_start" => "with the first turn of a session",
        "on_session_open" => "when a session is made or opened",
        "on_session_end" => "at the end of a turn",
        "on_session_finalize" => "when a session is closed",
        "on_session_reset" => "when a session is cleared",
        "pre_approval_request" => "before you are asked for approval",
        "post_approval_response" => "after you have answered",
        "on_human_input_request" => "when Hermes waits for you",
        "on_human_input_resolved" => "when it no longer waits for you",
        "subagent_start" => "when a subagent starts",
        "subagent_stop" => "when a subagent ends",
        "pre_verify" => "before the agent finishes after an edit",
        "post_compaction" => "after a conversation was shortened",
        _ => "",
    }
}
