//! A prompt that names a skill after its first word, and the message that loads it.
//!
//! Hermes reads `/skill` only at the very start of a line it is asked to run. Elsewhere in a
//! prompt the name is plain text for the model. So Talaria asks `slash.exec` for the message of
//! `<skill> <prompt>`, which holds the skill's whole text, and submits that message.
//!
//! Hermes writes the message in one of two forms: one skill, with the prompt at the end, or
//! several skills, with the prompt in the heading. This module writes the line to ask with, puts
//! the prompt into the answer exactly as it was typed, and reads both forms back.

use serde_json::Value;

/// How many skills Hermes loads for one line. A sixth name stays in the text.
pub const MAX_SKILLS: usize = 5;

const HEAD: &str = "[IMPORTANT: The user has invoked the \"";
const ONE_LOADED: &str = "The full skill content is loaded below.]";
const ONE_PROMPT: &str =
    "The user has provided the following instruction alongside the skill invocation: ";
const RUNTIME_NOTE: &str = "\n\n[Runtime note: ";
const SEVERAL: &str = " stacked skill bundle, loading ";
const SEVERAL_LOADED: &str = "Skills loaded: ";
const SEVERAL_PROMPT: &str = "\n\nUser instruction: ";
const SEVERAL_BLOCK: &str = "\n\n[Loaded as part of the stacked skill invocation \"";
/// Goes in front of a prompt that starts with `/`, so that Hermes does not take its first word
/// for one more skill. It is cut out of the answer.
const GUARD: &str = "Request: ";

/// Why a reply cannot be sent as the prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotLoaded {
    /// Hermes answered with words of its own.
    Said(String),
    /// Hermes left these skills out.
    Missing(String),
    /// The answer does not hold the prompt where Talaria expects it.
    Unknown,
}

/// The prompt as it stands in the line to ask with.
fn asked(prompt: &str) -> String {
    let prompt = prompt.trim();
    if prompt.starts_with('/') {
        format!("{GUARD}{prompt}")
    } else {
        prompt.to_owned()
    }
}

/// The line for `slash.exec` that loads `names` (`/skill`, at most [`MAX_SKILLS`]) for `prompt`.
#[must_use]
pub fn request(names: &[String], prompt: &str) -> String {
    format!("{} {}", names.join(" "), asked(prompt))
}

/// The message to submit, out of Hermes's reply to [`request`]: the skills' text with the prompt
/// exactly as typed.
///
/// # Errors
///
/// When the reply does not load every skill, or does not hold the prompt.
pub fn message(reply: &Value, names: &[String], prompt: &str) -> Result<String, NotLoaded> {
    let text = |field: &str| reply.get(field).and_then(Value::as_str).unwrap_or_default();
    if text("type") != "skill" {
        let said = text("output").trim();
        return Err(if said.is_empty() {
            NotLoaded::Unknown
        } else {
            NotLoaded::Said(said.to_owned())
        });
    }
    let message = text("message");
    if !message.starts_with(HEAD) {
        return Err(NotLoaded::Unknown);
    }
    let asked = asked(prompt);
    let several = names.len() > 1;
    let (start, end) = if several {
        let loaded = message
            .lines()
            .find_map(|line| line.strip_prefix(SEVERAL_LOADED))
            .map_or(0, |loaded| loaded.split(", ").count());
        if loaded != names.len() {
            let notice = text("notice").trim();
            return Err(NotLoaded::Missing(notice.to_owned()));
        }
        let marker = format!("{SEVERAL_PROMPT}{asked}{SEVERAL_BLOCK}");
        let at = message.find(&marker).ok_or(NotLoaded::Unknown)?;
        let start = at + SEVERAL_PROMPT.len();
        (start, start + asked.len())
    } else {
        // The skill's text may hold the marker as well, so the prompt follows the last one.
        let marker = format!("{ONE_PROMPT}{asked}");
        let at = message.rfind(&marker).ok_or(NotLoaded::Unknown)?;
        let end = at + marker.len();
        let rest = &message[end..];
        if !rest.is_empty() && !rest.starts_with(RUNTIME_NOTE) {
            return Err(NotLoaded::Unknown);
        }
        (at + ONE_PROMPT.len(), end)
    };
    Ok(format!("{}{prompt}{}", &message[..start], &message[end..]))
}

/// A sent message that loads skills its prompt names after the first word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillMessage<'a> {
    /// The skills, as the prompt names them (`/skill`).
    pub names: Vec<&'a str>,
    /// What the person typed.
    pub typed: &'a str,
}

/// Read a message that [`message`] built. `None` for every other text, also for a skill that
/// was run from the start of the line: there the prompt does not name it.
#[must_use]
pub fn read(text: &str) -> Option<SkillMessage<'_>> {
    let rest = text.strip_prefix(HEAD)?;
    let (loaded, rest) = rest.split_once('"')?;
    let header = rest.lines().next()?;
    let typed = if header.starts_with(SEVERAL) {
        let after = rest.split_once(SEVERAL_PROMPT)?.1;
        after.split_once(SEVERAL_BLOCK)?.0
    } else if header.starts_with(" skill, ") && header.ends_with(ONE_LOADED) {
        let after = &rest[rest.rfind(ONE_PROMPT)? + ONE_PROMPT.len()..];
        after.split(RUNTIME_NOTE).next()?
    } else {
        return None;
    };
    let names = if header.starts_with(SEVERAL) {
        loaded
            .split(' ')
            .map(|name| named(typed, name))
            .collect::<Option<Vec<_>>>()?
    } else {
        vec![named(typed, loaded)?]
    };
    Some(SkillMessage { names, typed })
}

/// What the person typed, when `text` is a message that [`read`] knows.
#[must_use]
pub fn typed(text: &str) -> Option<&str> {
    read(text).map(|message| message.typed)
}

/// The prompt of a row that Hermes replays as `/skill <prompt>`, when the prompt itself names
/// the skill: then the name in front is Hermes's, not the person's.
#[must_use]
pub fn replayed(text: &str) -> Option<&str> {
    let mut rest = text;
    let mut names = Vec::new();
    while let Some(word) = rest
        .split_whitespace()
        .next()
        .filter(|w| w.starts_with('/'))
    {
        names.push(word);
        rest = rest.trim_start()[word.len()..].trim_start();
    }
    // The prompt can start with a name too, so names go back to it until every one is found.
    (1..=names.len()).rev().find_map(|count| {
        let front = &names[..count];
        let last = front.last()?;
        let end = last.as_ptr() as usize - text.as_ptr() as usize + last.len();
        let prompt = text[end..].trim_start();
        (!prompt.is_empty() && front.iter().all(|name| named(prompt, name).is_some()))
            .then_some(prompt)
    })
}

/// The first `/word` of `text` that is the command of the skill `name`.
fn named<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let wanted = slug(name);
    if wanted.is_empty() {
        return None;
    }
    places(text)
        .map(|range| &text[range])
        .find(|word| slug(word) == wanted)
}

/// Every `/word` of `text` that stands at its start, at the start of a line or after a space.
pub(super) fn places(text: &str) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    text.match_indices('/').filter_map(|(start, _)| {
        let free = text[..start]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        let end = start + 1 + name_len(&text[start + 1..]);
        (free && end > start + 1 && !text[end..].starts_with('/')).then_some(start..end)
    })
}

/// How many bytes at the start of `text` belong to a skill's name. A `:` belongs to it only
/// between two parts, so the name in `use /review: the parser` ends before it.
pub(super) fn name_len(text: &str) -> usize {
    let mut chars = text.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        let inside = ch != ':' || chars.peek().is_some_and(|(_, next)| next.is_alphanumeric());
        if !is_name_char(ch) || !inside {
            return index;
        }
    }
    text.len()
}

/// Letters and digits of every script, `-`, `_`, and the `:` in the name of a plugin's skill.
pub(super) fn is_name_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '-' | '_' | ':')
}

/// The command Hermes makes of a skill's name, without the slash.
fn slug(name: &str) -> String {
    let mut slug = String::new();
    for ch in name.trim_start_matches('/').to_lowercase().chars() {
        let ch = if matches!(ch, ' ' | '_') { '-' } else { ch };
        if is_name_char(ch) && !(ch == '-' && slug.ends_with('-')) {
            slug.push(ch);
        }
    }
    slug.trim_matches('-').to_owned()
}
