//! Skill names in the middle of a prompt: where a list may open, and which names were chosen.
//!
//! A name that the person chose from the list is bound to its place in the draft. Only a bound
//! name loads its skill; the same word typed by hand, pasted or quoted stays plain text. The
//! place moves with the edits around it, and a change to the name itself unbinds it.

use std::collections::VecDeque;
use std::ops::Range;

use super::parse::parse_slash_line;
use super::skill_message::{is_name_char, name_len, places};

/// How many sent prompts are remembered with the skills they were sent with.
const REMEMBERED: usize = 64;

/// A skill's name that was chosen from the list, and its place in the draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundSkill {
    /// The bytes of the name, with its slash.
    pub range: Range<usize>,
    /// The name, as `/skill`.
    pub name: String,
}

/// The `/word` that ends at the caret, when a list of skills may open for it.
///
/// The slash stands after a space or at the start of a line, but not at the start of the draft:
/// there it begins a command. The word has a letter in it, ends at the caret, and is not code.
#[must_use]
pub fn word_at(text: &str, caret: usize) -> Option<Range<usize>> {
    let head = text.get(..caret)?;
    let start = head
        .char_indices()
        .rev()
        .find(|(_, ch)| !is_name_char(*ch))
        .filter(|(_, ch)| *ch == '/')
        .map(|(index, _)| index)?;
    let before = head[..start].chars().next_back()?;
    let after = text[caret..].chars().next();
    let ends = after.is_none_or(|ch| ch != '/' && !(is_name_char(ch) && ch != ':'));
    let word = &head[start + 1..];
    (is_prompt(text)
        && before.is_whitespace()
        && ends
        && word.chars().any(char::is_alphabetic)
        && !in_code(head, start))
    .then_some(start..caret)
}

/// Whether the place `at` is between backticks. An opening run without its closing run counts,
/// because the closing one is written last. A run of one or two reaches to the next empty line,
/// a fence of three or more to its closing fence.
fn in_code(text: &str, at: usize) -> bool {
    let mut open: Option<usize> = None;
    let mut rest = &text[..at];
    while let Some(ch) = rest.chars().next() {
        if ch == '`' {
            let run = rest.len() - rest.trim_start_matches('`').len();
            open = match open {
                None => Some(run),
                Some(opened) if opened == run || (opened >= 3 && run >= opened) => None,
                still => still,
            };
            rest = &rest[run..];
            continue;
        }
        if open.is_some_and(|run| run < 3) && rest.starts_with("\n\n") {
            open = None;
        }
        rest = &rest[ch.len_utf8()..];
    }
    open.is_some()
}

/// The first place of each name in `text` that no other name took.
fn first_places(text: &str, names: &[&str]) -> Vec<BoundSkill> {
    let mut found: Vec<BoundSkill> = Vec::new();
    for name in names {
        let place = places(text).find(|range| {
            text[range.clone()].eq_ignore_ascii_case(name)
                && found.iter().all(|skill| skill.range != *range)
        });
        if let Some(range) = place {
            found.push(BoundSkill {
                range,
                name: (*name).to_owned(),
            });
        }
    }
    found.sort_by_key(|skill| skill.range.start);
    found
}

/// The bound names of the open draft, and of the prompts sent from here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptSkills {
    /// The draft the places belong to.
    text: String,
    bound: Vec<BoundSkill>,
    /// Prompts and the names they were sent with, the latest last. A prompt that comes back into
    /// the composer gets its names back from here.
    sent: VecDeque<(String, Vec<BoundSkill>)>,
}

impl PromptSkills {
    /// The person edited the draft: `caret` is where the edit ended.
    pub fn edited(&mut self, text: &str, caret: usize) {
        if text == self.text {
            return;
        }
        let edit = Edit::between(&self.text, text, caret);
        self.bound.retain_mut(|skill| {
            if skill.range.start >= edit.old_end {
                skill.range = edit.moved(skill.range.start)..edit.moved(skill.range.end);
            } else if skill.range.end > edit.start {
                return false;
            }
            stands(text, skill)
        });
        text.clone_into(&mut self.text);
    }

    /// The program put `text` into the composer: a prompt from the history, a queued prompt
    /// that is edited, or a prompt that was not sent. A prompt that was sent with skills has
    /// them again. Any other text is followed as an edit.
    pub fn loaded(&mut self, text: &str, caret: usize) {
        if text == self.text {
            return;
        }
        let skills = self.sent_places(text);
        if skills.is_empty() {
            self.edited(text, caret);
            return;
        }
        self.bound = skills.to_vec();
        text.clone_into(&mut self.text);
    }

    /// The composer's text from `range` becomes `put`, which starts with the chosen `name`.
    pub fn choose(&mut self, range: Range<usize>, name: &str, put: &str) {
        let mut text = self.text.clone();
        if text.get(range.clone()).is_none() {
            return;
        }
        text.replace_range(range.clone(), put);
        self.edited(&text, range.start + put.len());
        self.bound.push(BoundSkill {
            range: range.start..range.start + name.len(),
            name: name.to_owned(),
        });
        self.bound.sort_by_key(|skill| skill.range.start);
    }

    /// Whether a chosen name ends at the caret, so that no list opens for it.
    #[must_use]
    pub fn ends_at(&self, caret: usize) -> bool {
        self.bound.iter().any(|skill| skill.range.end == caret)
    }

    /// The names that the open draft loads when it is sent.
    #[must_use]
    pub fn live(&self) -> &[BoundSkill] {
        if loads(&self.text, &self.bound) {
            &self.bound
        } else {
            &[]
        }
    }

    /// The names that `text`, which was the draft, is sent with.
    #[must_use]
    pub fn sent_with(&self, text: &str) -> Vec<BoundSkill> {
        // The composer cuts the space at the end of a draft it sends.
        if self.text.trim_end() == text.trim_end() {
            self.live()
                .iter()
                .filter(|skill| skill.range.end <= text.len())
                .cloned()
                .collect()
        } else {
            Vec::new()
        }
    }

    /// Remember with which names `text` was sent, or that it was sent without any.
    pub fn remember(&mut self, text: &str, skills: Vec<BoundSkill>) {
        self.sent.retain(|(sent, _)| sent != text);
        if skills.is_empty() {
            return;
        }
        if self.sent.len() == REMEMBERED {
            self.sent.pop_front();
        }
        self.sent.push_back((text.to_owned(), skills));
    }

    /// Remember a sent message that holds its skills' text, as the prompt a person sees of it.
    /// The places are known already where the prompt was sent from here.
    pub fn remember_message(&mut self, message: &str) {
        let Some(message) = super::skill_message::read(message) else {
            return;
        };
        let known = self.names(message.typed);
        if known.len() != message.names.len()
            || !known
                .iter()
                .all(|name| message.names.contains(&name.as_str()))
        {
            self.remember(message.typed, first_places(message.typed, &message.names));
        }
    }

    /// The skills that `text` was sent with the last time, each once, in their order.
    #[must_use]
    pub fn names(&self, text: &str) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for skill in self.sent_places(text) {
            if !names.contains(&skill.name) {
                names.push(skill.name.clone());
            }
        }
        names
    }

    fn sent_places(&self, text: &str) -> &[BoundSkill] {
        self.sent
            .iter()
            .find(|(sent, _)| sent == text)
            .map_or(&[], |(_, skills)| skills.as_slice())
    }

    /// A prompt that was not sent comes back in front of the open draft: the composer will hold
    /// `text`, which starts with `sent` and ends with the draft. Both keep their skills.
    pub fn put_in_front(&mut self, sent: &str, text: &str) {
        let mut skills = self.sent_places(sent).to_vec();
        if let Some(shift) = text.len().checked_sub(self.text.len())
            && text.ends_with(&self.text)
        {
            skills.extend(self.bound.drain(..).map(|skill| BoundSkill {
                range: skill.range.start + shift..skill.range.end + shift,
                name: skill.name,
            }));
        }
        self.bound = skills;
        text.clone_into(&mut self.text);
    }

    /// The names in the open draft become plain text.
    pub fn unbind(&mut self) {
        self.bound.clear();
    }
}

/// Whether the names in `text` are loaded: in a prompt, and also where the first word is a chosen
/// skill and more names follow.
fn loads(text: &str, bound: &[BoundSkill]) -> bool {
    let after_a_skill = bound.len() > 1 && bound[0].range.start == 0;
    is_prompt(text) || after_a_skill
}

/// Whether `text` goes to the model as a prompt. A draft that starts with a command belongs to
/// that command, also over several lines, and a `!` line is a shell command.
fn is_prompt(text: &str) -> bool {
    !text.starts_with('!') && parse_slash_line(text).is_none()
}

/// Whether the name still stands in `text` as a word of its own.
fn stands(text: &str, skill: &BoundSkill) -> bool {
    text.get(skill.range.clone()) == Some(skill.name.as_str())
        && text[..skill.range.start]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace)
        && name_len(&text[skill.range.start + 1..]) + 1 == skill.name.len()
        && !text[skill.range.end..].starts_with('/')
}

/// One change of a text: what stood from `start` to `old_end` became what stands from `start` to
/// `new_end`.
struct Edit {
    start: usize,
    old_end: usize,
    new_end: usize,
}

impl Edit {
    /// The caret stands after what was put in, so the text behind it is what did not change.
    /// Where that does not hold, the longest equal end is taken instead.
    fn between(old: &str, new: &str, caret: usize) -> Self {
        let tail = match new.get(caret..) {
            Some(tail) if old.ends_with(tail) => tail.len(),
            _ => common(old.chars().rev(), new.chars().rev()),
        };
        let start = common(
            old[..old.len() - tail].chars(),
            new[..new.len() - tail].chars(),
        );
        Self {
            start,
            old_end: old.len() - tail,
            new_end: new.len() - tail,
        }
    }

    fn moved(&self, place: usize) -> usize {
        place - self.old_end + self.new_end
    }
}

/// The bytes of the characters that both start with.
fn common(left: impl Iterator<Item = char>, right: impl Iterator<Item = char>) -> usize {
    left.zip(right)
        .take_while(|(left, right)| left == right)
        .map(|(ch, _)| ch.len_utf8())
        .sum()
}
