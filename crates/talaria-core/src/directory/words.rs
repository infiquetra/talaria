//! The conversations whose messages contain the words of a search, below the titles of the picker.
//!
//! Hermes answers this from another place than the list, later than the list, and one profile at a
//! time. So each search has a number: an answer with another number changes nothing. The words and
//! the lines are what people wrote, so no `Debug` form of these types shows them.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::ops::Range;

use super::rows::{DirectoryRow, PickerDetails, RowKey, RowOrigin};
use crate::text::sanitize;

/// With fewer letters and digits nearly every conversation would match.
const LEAST_CHARS: usize = 3;
/// Hermes puts these around a word that it found.
const OPEN: &str = ">>>";
const CLOSE: &str = "<<<";
/// From this length on, a half word at the end of a line can be the rest of a credential.
const PIECE_CHARS: usize = 16;
/// Lines of a private key are this long without a sign in them.
const KEY_CHARS: usize = 60;
/// A word without spaces can be endless, such as a picture as text. No screen is that wide.
const LONGEST_PART: usize = 400;

/// The number of a search. The first part tells the picker, so that an answer for a picker that was
/// closed is none for the next one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Token {
    picker: u64,
    count: u64,
}

/// What the application does for a search.
#[derive(Clone, PartialEq, Eq)]
pub enum WordsEffect {
    /// Give [`WordsInput::Rested`] back when the person has not typed for a moment.
    Pause(Token),
    /// Ask Hermes, one profile after the other.
    Find {
        token: Token,
        query: String,
        profiles: Vec<String>,
    },
}

impl fmt::Debug for WordsEffect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pause(token) => f.debug_tuple("Pause").field(token).finish(),
            Self::Find { token, .. } => f.debug_struct("Find").field("token", token).finish(),
        }
    }
}

#[derive(Clone, PartialEq)]
pub enum WordsInput {
    /// The person stopped typing after this search.
    Rested(Token),
    Answered {
        token: Token,
        profile: String,
        /// A failure is a phrase.
        result: Result<Answer, String>,
    },
}

impl fmt::Debug for WordsInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rested(token) => f.debug_tuple("Rested").field(token).finish(),
            Self::Answered { token, result, .. } => f
                .debug_struct("Answered")
                .field("token", token)
                .field("is_ok", &result.is_ok())
                .finish(),
        }
    }
}

/// What Hermes found in one profile.
#[derive(Clone, Default, PartialEq)]
pub struct Answer {
    pub found: Vec<Found>,
    /// Hermes stopped at its limit.
    pub has_more: bool,
}

/// A conversation with a message that has the words.
#[derive(Clone, PartialEq)]
pub struct Found {
    pub row: DirectoryRow,
    /// The first part of a conversation that Hermes went on with under a new id.
    pub root: Option<String>,
    pub line: FoundLine,
}

impl Found {
    /// Read one row of the search. None for a row that names no message, such as a hit in a title.
    pub fn from_row(profile: &str, row: &serde_json::Value, line: FoundLine) -> Option<Self> {
        row.get("role")?.as_str()?;
        let text = |name: &str| row.get(name)?.as_str().map(str::to_owned);
        let number = |name: &str| row.get(name).and_then(serde_json::Value::as_f64);
        let is_archived = row.get("archived").and_then(serde_json::Value::as_bool) == Some(true);
        Some(Self {
            row: DirectoryRow {
                key: RowKey {
                    profile: profile.to_owned(),
                    session_id: text("session_id").filter(|id| !id.is_empty())?,
                },
                title: text("title").unwrap_or_default(),
                source: text("source"),
                started_at: number("started_at").or_else(|| number("session_started")),
                details: Some(Box::new(PickerDetails {
                    preview: text("preview"),
                    last_active_at: number("last_active"),
                    ..PickerDetails::default()
                })),
                message_count: row
                    .get("message_count")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0),
                running: false,
                model: text("model"),
                origin: if is_archived {
                    RowOrigin::Archived
                } else {
                    RowOrigin::Stored
                },
            },
            root: text("lineage_root"),
            line,
        })
    }

    /// Whether this is the conversation with that key.
    fn is(&self, key: &RowKey) -> bool {
        self.row.key.profile == key.profile
            && (self.row.key.session_id == key.session_id
                || self.root.as_deref() == Some(key.session_id.as_str()))
    }
}

/// Who wrote the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Person,
    Hermes,
    Tool,
}

impl Who {
    #[must_use]
    pub fn of_role(role: &str) -> Option<Self> {
        match role {
            "user" => Some(Self::Person),
            "assistant" => Some(Self::Hermes),
            "tool" => Some(Self::Tool),
            _ => None,
        }
    }
}

/// A piece of a found line.
#[derive(Clone, PartialEq, Eq)]
pub struct Part {
    pub text: String,
    /// Which word of the search this is. None for the text around the words.
    pub word: Option<usize>,
}

/// The line that shows why a conversation is in the list. It is one line, and everything that could
/// do something on a screen is a stand-in.
#[derive(Clone, PartialEq, Eq)]
pub struct FoundLine {
    pub who: Option<Who>,
    pub parts: Vec<Part>,
    /// Every word of the search is in this line. Hermes also answers with messages that have only
    /// some of the words, and says so nowhere.
    pub has_all: bool,
}

/// Text without the marks of Hermes, and where the marked words are.
struct Unmarked {
    text: String,
    words: Vec<Range<usize>>,
}

/// Take the marks out. They can stand in the middle of a credential, so this comes before anything
/// that looks for one.
fn unmark(snippet: &str) -> Unmarked {
    let mut text = String::with_capacity(snippet.len());
    let mut words = Vec::new();
    let mut open = None;
    let mut rest = snippet;
    while let Some(at) = rest.find(['>', '<']) {
        text.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix(OPEN) {
            open = Some(text.len());
            rest = after;
        } else if let Some(after) = rest.strip_prefix(CLOSE) {
            if let Some(start) = open.take().filter(|start| *start < text.len()) {
                words.push(start..text.len());
            }
            rest = after;
        } else {
            // Both characters take one byte.
            text.push_str(&rest[..1]);
            rest = &rest[1..];
        }
    }
    text.push_str(rest);
    Unmarked { text, words }
}

/// The words of a search as Hermes reads them: what is between spaces and signs, without case.
fn words_of(query: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in query.split(|c: char| !c.is_alphanumeric()) {
        let word = word.to_lowercase();
        if !word.is_empty() && !words.contains(&word) {
            words.push(word);
        }
    }
    words
}

/// Whether a word of the text begins like this. Chinese and Japanese put no spaces between words.
fn holds(folded: &str, word: &str) -> bool {
    folded
        .split(|c: char| !c.is_alphanumeric())
        .any(|part| part.starts_with(word))
        || (!word.is_ascii() && folded.contains(word))
}

/// Where the words are in a line that Hermes did not mark. It looked for letters then, so they
/// can be in the middle of a word.
fn find_words(text: &str, words: &[String]) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = Vec::new();
    let mut end = 0;
    for (at, _) in text.char_indices() {
        if at < end {
            continue;
        }
        let hit = words
            .iter()
            .find_map(|word| folded_prefix(&text[at..], word));
        if let Some(length) = hit {
            end = at + length;
            found.push(at..end);
        }
    }
    found
}

/// How many bytes of `text` are `word`, whatever their case.
fn folded_prefix(text: &str, word: &str) -> Option<usize> {
    let mut wanted = word;
    for (at, c) in text.char_indices() {
        if wanted.is_empty() {
            return Some(at);
        }
        for lower in c.to_lowercase() {
            wanted = wanted.strip_prefix(lower)?;
        }
    }
    wanted.is_empty().then_some(text.len())
}

/// Whether a half word at the end of the line can be the rest of a credential whose beginning,
/// by which it is known, was cut off.
fn is_piece(word: &str) -> bool {
    word.len() >= PIECE_CHARS
        && word.bytes().any(|b| b.is_ascii_digit())
        && word.bytes().any(|b| b.is_ascii_alphabetic())
}

/// The characters of credentials.
fn is_code(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '/' | '=' | '.')
}

/// Whether the line holds a line of a private key. The first line, by which a key is known, can be
/// outside of what Hermes sent.
fn is_key_text(line: &str) -> bool {
    line.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')))
        .any(|run| {
            run.len() >= KEY_CHARS
                && run.bytes().any(|b| b.is_ascii_digit())
                && run.bytes().any(|b| b.is_ascii_uppercase())
                && run.bytes().any(|b| b.is_ascii_lowercase())
        })
}

/// The part of the text that is shown, when Hermes cut it at the ends.
fn whole_words(text: &str, is_cut: (bool, bool)) -> Range<usize> {
    let mut range = 0..text.len();
    if is_cut.0 {
        let end = text.find(|c| !is_code(c)).unwrap_or(text.len());
        if is_piece(&text[..end]) {
            range.start = end;
        }
    }
    if is_cut.1 {
        let start = text
            .char_indices()
            .rfind(|(_, c)| !is_code(*c))
            .map_or(0, |(at, c)| at + c.len_utf8());
        if start >= range.start && is_piece(&text[start..]) {
            range.end = start;
        }
    }
    range
}

/// The texts of a line, before anything is cut that is too long for it.
#[derive(Default)]
struct Builder {
    parts: Vec<Part>,
}

impl Builder {
    /// Add text with its spaces and line breaks as one space each.
    fn push(&mut self, text: &str, word: Option<usize>) {
        let mut clean = String::with_capacity(text.len());
        let mut after_space = self
            .parts
            .last()
            .is_none_or(|part| part.text.ends_with(' '));
        for c in text.chars() {
            if matches!(c, ' ' | '\t' | '\n' | '\r') {
                if !after_space {
                    clean.push(' ');
                }
                after_space = true;
            } else {
                clean.push(c);
                after_space = false;
            }
        }
        if clean.is_empty() {
            return;
        }
        match self.parts.last_mut() {
            Some(last) if last.word.is_none() && word.is_none() => last.text.push_str(&clean),
            _ => self.parts.push(Part { text: clean, word }),
        }
    }

    /// Whether every word of the search can be seen.
    fn has_all(&self, words: &[String]) -> bool {
        let text: String = self.parts.iter().map(|part| part.text.as_str()).collect();
        let folded = text.to_lowercase();
        let marked: Vec<(String, usize)> = self
            .parts
            .iter()
            .filter_map(|part| Some((part.text.to_lowercase(), part.word?)))
            .collect();
        let missing = words
            .iter()
            .filter(|word| {
                !holds(&folded, word) && !marked.iter().any(|(text, _)| text.contains(*word))
            })
            .count();
        // Hermes finds "cafe" in "café". It marks what it found, and that is a word more.
        let others: BTreeSet<&str> = marked
            .iter()
            .filter(|(_, word)| *word == words.len())
            .map(|(text, _)| text.as_str())
            .collect();
        words.len() < 2 || missing <= others.len()
    }

    fn finish(mut self) -> Vec<Part> {
        if let Some(last) = self.parts.last_mut() {
            last.text.truncate(last.text.trim_end().len());
            if last.text.is_empty() {
                self.parts.pop();
            }
        }
        for part in &mut self.parts {
            part.text = sanitize(&shorten(&part.text)).into_owned();
        }
        self.parts
    }
}

/// A text without its middle, when it is too long. The words that were found are at its ends.
fn shorten(text: &str) -> Cow<'_, str> {
    let count = text.chars().count();
    if count <= LONGEST_PART {
        return Cow::Borrowed(text);
    }
    let at = |place: usize| {
        text.char_indices()
            .nth(place)
            .map_or(text.len(), |(at, _)| at)
    };
    let half = LONGEST_PART / 2;
    Cow::Owned(format!(
        "{}\u{2026}{}",
        &text[..at(half)],
        &text[at(count - half)..]
    ))
}

impl FoundLine {
    /// The line of a snippet. `hide` gets each line of the text in order. It gives a stand-in for
    /// one that holds a credential, and nothing for every other.
    #[must_use]
    pub fn new(
        who: Option<Who>,
        snippet: &str,
        query: &str,
        mut hide: impl FnMut(&str) -> Option<String>,
    ) -> Self {
        let Unmarked { text, words: marks } = unmark(snippet);
        let words = words_of(query);
        let is_marked = !marks.is_empty();
        // Without its index Hermes cuts at both ends and says so nowhere.
        let is_cut = (
            !is_marked || text.starts_with("..."),
            !is_marked || text.ends_with("..."),
        );
        let marks = if is_marked {
            marks
        } else {
            find_words(&text, &words)
        };
        let mut line = Builder::default();
        let shown = whole_words(&text, is_cut);
        if shown.start > 0 {
            line.push("\u{2026} ", None);
        }
        let mut at = shown.start;
        for row in text[shown.clone()].split_inclusive('\n') {
            let range = at..at + row.len();
            at = range.end;
            let stand_in = hide(row.trim_end_matches(['\r', '\n']))
                .or_else(|| is_key_text(row).then(|| "\u{2026}".to_owned()));
            if let Some(stand_in) = stand_in {
                line.push(&stand_in, None);
                line.push(" ", None);
                continue;
            }
            let mut from = range.start;
            for mark in &marks {
                let (start, end) = (mark.start.max(from), mark.end.min(range.end));
                if start < end {
                    line.push(&text[from..start], None);
                    line.push(&text[start..end], Some(word_at(&text[start..end], &words)));
                    from = end;
                }
            }
            line.push(&text[from..range.end], None);
        }
        if shown.end < text.len() {
            line.push("\u{2026}", None);
        }
        Self {
            who,
            has_all: line.has_all(&words),
            parts: line.finish(),
        }
    }
}

/// Which word of the search a marked text is. Another number for one that is none of them.
fn word_at(text: &str, words: &[String]) -> usize {
    let folded = text.to_lowercase();
    words
        .iter()
        .position(|word| folded.contains(word.as_str()))
        .unwrap_or(words.len())
}

/// The search for words of one picker.
#[derive(Default)]
pub struct Words {
    token: Token,
    /// What is looked for. None when the search has too few letters.
    query: Option<String>,
    /// The profiles that were asked and have not answered.
    waiting: BTreeSet<String>,
    answered: BTreeSet<String>,
    /// The person has not stopped typing yet.
    is_resting: bool,
    found: Vec<Found>,
    /// The profiles in which Hermes has more.
    more: BTreeSet<String>,
    failed: Vec<(String, String)>,
    /// The places of the found ones that are listed: in view, and not among the titles.
    visible: Vec<usize>,
}

/// What the picker says about the search, besides the rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WordsNote {
    Searching,
    /// No message has the words.
    Nothing,
    /// The conversations that have them are all among the titles.
    NoOther,
    /// No profile could be searched.
    NotSearched(String),
    /// One profile could not be searched.
    NotSearchedIn {
        profile: String,
        why: String,
    },
}

impl Words {
    /// A picker opened. Answers for an earlier one have another number.
    pub(super) fn open(&mut self, picker: u64) {
        self.token.picker = picker;
    }

    /// End the search and forget what it found.
    pub(super) fn clear(&mut self) {
        self.token.count += 1;
        *self = Self {
            token: self.token,
            ..Self::default()
        };
    }

    /// Search again, or for something else. With `keep` the rows stay until the new ones are there.
    pub(super) fn start(&mut self, query: &str, keep: bool) -> Option<WordsEffect> {
        let kept = (
            std::mem::take(&mut self.found),
            std::mem::take(&mut self.visible),
        );
        self.clear();
        let query = query.trim();
        if query.chars().filter(|c| c.is_alphanumeric()).count() < LEAST_CHARS {
            return None;
        }
        if keep {
            (self.found, self.visible) = kept;
        }
        self.query = Some(query.to_owned());
        self.is_resting = true;
        Some(WordsEffect::Pause(self.token))
    }

    /// The person stopped typing: the question for the profiles that were not asked.
    pub(super) fn rested(&mut self, token: Token, profiles: Vec<String>) -> Option<WordsEffect> {
        if token != self.token || !self.is_resting {
            return None;
        }
        self.is_resting = false;
        self.ask(profiles)
    }

    /// Ask the profiles that came into view.
    pub(super) fn ask(&mut self, profiles: Vec<String>) -> Option<WordsEffect> {
        let query = self.query.clone().filter(|_| !self.is_resting)?;
        let profiles: Vec<String> = profiles
            .into_iter()
            .filter(|profile| !self.answered.contains(profile) && !self.waiting.contains(profile))
            .collect();
        self.waiting.extend(profiles.iter().cloned());
        (!profiles.is_empty()).then_some(WordsEffect::Find {
            token: self.token,
            query,
            profiles,
        })
    }

    /// Take an answer. False for one that belongs to another search.
    pub(super) fn answer(
        &mut self,
        token: Token,
        profile: String,
        result: Result<Answer, String>,
    ) -> bool {
        if token != self.token || !self.waiting.remove(&profile) {
            return false;
        }
        self.answered.insert(profile.clone());
        self.found.retain(|found| found.row.key.profile != profile);
        match result {
            Ok(answer) => {
                self.found.extend(answer.found);
                if answer.has_more {
                    self.more.insert(profile);
                }
            }
            Err(why) => self.failed.push((profile, why)),
        }
        true
    }

    /// List the found ones that are in view and not among the titles.
    pub(super) fn refresh(&mut self, titles: &HashSet<&RowKey>, is_in_view: impl Fn(&str) -> bool) {
        self.visible = (0..self.found.len())
            .filter(|at| {
                let found = &self.found[*at];
                is_in_view(&found.row.key.profile) && !is_among(found, titles)
            })
            .collect();
    }

    /// The found conversations in the order of Hermes, without those among the titles.
    pub fn listed(&self) -> impl ExactSizeIterator<Item = &Found> {
        self.visible.iter().map(|at| &self.found[*at])
    }

    pub(super) fn listed_at(&self, place: usize) -> Option<&Found> {
        self.visible.get(place).map(|at| &self.found[*at])
    }

    /// Change the row of a conversation, if it was found.
    pub(super) fn change(&mut self, key: &RowKey, change: impl Fn(&mut DirectoryRow)) -> bool {
        let mut is_there = false;
        for found in self.found.iter_mut().filter(|found| found.is(key)) {
            change(&mut found.row);
            is_there = true;
        }
        is_there
    }

    /// Whether a search for words is on.
    #[must_use]
    pub const fn is_on(&self) -> bool {
        self.query.is_some()
    }

    /// Whether Hermes has more conversations with these words in a profile in view.
    pub(super) fn has_more(&self, is_in_view: impl Fn(&str) -> bool) -> bool {
        self.more.iter().any(|profile| is_in_view(profile))
    }

    /// What to say below the rows.
    pub(super) fn notes(&self, is_in_view: impl Fn(&str) -> bool) -> Vec<WordsNote> {
        if !self.is_on() {
            return Vec::new();
        }
        let failed: Vec<&(String, String)> = self
            .failed
            .iter()
            .filter(|(profile, _)| is_in_view(profile))
            .collect();
        let is_waiting = self.is_resting
            || self.answered.is_empty()
            || self.waiting.iter().any(|profile| is_in_view(profile));
        let has_answer = self
            .answered
            .iter()
            .any(|name| is_in_view(name) && !failed.iter().any(|(profile, _)| profile == name));
        let mut notes = Vec::new();
        if is_waiting {
            notes.push(WordsNote::Searching);
        } else if has_answer && self.visible.is_empty() {
            let has_any = self
                .found
                .iter()
                .any(|found| is_in_view(&found.row.key.profile));
            notes.push(if has_any {
                WordsNote::NoOther
            } else {
                WordsNote::Nothing
            });
        }
        match failed.as_slice() {
            [] => {}
            [(_, why), rest @ ..]
                if !has_answer && !is_waiting && rest.iter().all(|(_, other)| other == why) =>
            {
                notes.push(WordsNote::NotSearched(why.clone()));
            }
            failed => notes.extend(
                failed
                    .iter()
                    .map(|(profile, why)| WordsNote::NotSearchedIn {
                        profile: profile.clone(),
                        why: why.clone(),
                    }),
            ),
        }
        notes
    }

    /// Whether both keys are of one conversation that Hermes went on with under a new id.
    pub(super) fn is_same(&self, one: &RowKey, other: &RowKey) -> bool {
        self.found
            .iter()
            .any(|found| found.is(one) && found.is(other))
    }
}

/// Whether one of these keys is this conversation.
fn is_among(found: &Found, keys: &HashSet<&RowKey>) -> bool {
    keys.contains(&found.row.key)
        || found.root.as_ref().is_some_and(|root| {
            keys.contains(&RowKey {
                profile: found.row.key.profile.clone(),
                session_id: root.clone(),
            })
        })
}

#[cfg(test)]
mod tests;
