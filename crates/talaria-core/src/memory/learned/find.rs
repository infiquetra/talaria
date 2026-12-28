//! How an edit finds its entry again in a list that somebody else may have rewritten.
//!
//! The rule that everything here serves: a text is offered for an entry only if that entry is the
//! one it was written for. An entry that stood beside it in the list never is.

use super::{LearnedCheck, LearnedEntry, LearnedKind, LearnedText};
use std::collections::BTreeSet;
use unicode_segmentation::UnicodeSegmentation;

const TOO_OLD: &str = "This Hermes is too old to change a memory here: it names one only by its \
                       place in the list, which can move. You can read it.";
const LIKE_A_MEMORY: &str = "Hermes takes the name of this skill for a memory, so Talaria does \
                             not change it. You can read it.";

/// The part of a memory's id that comes from its text. Older versions of Hermes send none.
pub(super) fn fingerprint(id: &str) -> Option<&str> {
    let mut parts = id.split(':');
    let print = parts.nth(3)?;
    (parts.next().is_none() && !print.is_empty()).then_some(print)
}

/// Whether an entry can be changed without the risk of changing another one.
pub fn changeable(kind: LearnedKind, id: &str) -> Result<(), &'static str> {
    let file = match kind {
        LearnedKind::Skill if id.starts_with("memory:") => return Err(LIKE_A_MEMORY),
        LearnedKind::Skill => return Ok(()),
        LearnedKind::Memory => "memory:memory:",
        LearnedKind::Profile => "memory:profile:",
    };
    if id.starts_with(file) && fingerprint(id).is_some() {
        Ok(())
    } else {
        Err(TOO_OLD)
    }
}

/// Whether two ids name the same entry. The place in the list, which the id of a memory carries
/// too, says nothing about that.
pub(super) fn same(a: (LearnedKind, &str), b: (LearnedKind, &str)) -> bool {
    a.0 == b.0
        && match (a.0.is_skill(), fingerprint(a.1), fingerprint(b.1)) {
            (false, Some(a), Some(b)) => a == b,
            _ => a.1 == b.1,
        }
}

/// The text as Hermes has it after it stored it.
pub(super) fn stored(kind: LearnedKind, text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    if kind.is_skill() {
        return text;
    }
    text.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .to_owned()
}

/// Where the entry of an edit is now.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Found {
    /// It has the text that the edit started from.
    Same { id: String, text: LearnedText },
    /// Hermes has the edited text already.
    Arrived { id: String },
    /// It is the same entry, and somebody else gave it another text.
    Changed { id: String, text: LearnedText },
    /// It is not there, or nothing says for certain which one it is.
    Nowhere,
}

/// A memory of the list that an edit came from.
#[derive(Clone)]
pub(super) struct Seen {
    pub kind: LearnedKind,
    pub id: String,
    /// Its text, or as much of it as the list had.
    pub text: LearnedText,
}

/// What an edit remembers about its entry and the list it came from.
pub(super) struct Origin<'a> {
    pub kind: LearnedKind,
    pub id: &'a str,
    pub base: &'a str,
    pub mine: &'a str,
    /// The memories in the order of the files, as the person saw them.
    pub seen: &'a [Seen],
}

pub(super) fn find(origin: &Origin<'_>, now: &LearnedCheck) -> Found {
    if origin.kind.is_skill() {
        return match &now.skill {
            Some(Ok(text))
                if stored(origin.kind, text.as_str()) == stored(origin.kind, origin.base) =>
            {
                Found::Same {
                    id: origin.id.to_owned(),
                    text: text.clone(),
                }
            }
            Some(Ok(text))
                if stored(origin.kind, text.as_str()) == stored(origin.kind, origin.mine) =>
            {
                Found::Arrived {
                    id: origin.id.to_owned(),
                }
            }
            Some(Ok(text)) => Found::Changed {
                id: origin.id.to_owned(),
                text: text.clone(),
            },
            _ => Found::Nowhere,
        };
    }
    let file: Vec<&LearnedEntry> = now
        .entries
        .iter()
        .filter(|entry| entry.kind == origin.kind)
        .collect();
    let has = |id: &str| {
        file.iter()
            .position(|entry| same((entry.kind, &entry.id), (origin.kind, id)))
    };
    let mine = stored(origin.kind, origin.mine);
    // The old text first: an edit can have the words of another entry that was there before.
    if let Some(entry) = has(origin.id).and_then(|at| file.get(at)) {
        let id = entry.id.clone();
        // Hermes drops the space around a memory, so an edit of that alone leaves the same text.
        return if mine == stored(origin.kind, origin.base) {
            Found::Arrived { id }
        } else {
            Found::Same {
                id,
                text: origin.base.into(),
            }
        };
    }
    if let Some(entry) = file
        .iter()
        .find(|entry| entry.whole && entry.text.as_str() == mine)
    {
        return Found::Arrived {
            id: entry.id.clone(),
        };
    }
    successor(origin, &file).map_or(Found::Nowhere, |entry| Found::Changed {
        id: entry.id.clone(),
        text: entry.text.clone(),
    })
}

/// The entry that took the place of the one that is gone, if the list proves that it did.
///
/// Hermes replaces a memory in its place and adds a new one at the end. So an entry that nobody
/// saw before, between the same two neighbours, is the old one with new words. At the end of the
/// file it can also be an entry that was added after the old one was removed, and there only its
/// words can tell. Everywhere it has to be more like the old one than like any other entry that is
/// gone as well, because a review can also remove one and add it again with new words.
fn successor<'a>(origin: &Origin<'_>, file: &[&'a LearnedEntry]) -> Option<&'a LearnedEntry> {
    let seen: Vec<&Seen> = origin
        .seen
        .iter()
        .filter(|old| old.kind == origin.kind)
        .collect();
    let was = seen
        .iter()
        .position(|old| same((old.kind, &old.id), (origin.kind, origin.id)))?;
    let place = |id: &str| {
        file.iter()
            .position(|entry| same((entry.kind, &entry.id), (origin.kind, id)))
    };
    let start = match was.checked_sub(1).and_then(|at| seen.get(at)) {
        Some(before) => place(&before.id)? + 1,
        None => 0,
    };
    let next = seen.get(was + 1);
    let end = match next {
        Some(after) => place(&after.id)?,
        None => file.len(),
    };
    let between = file.get(start..end)?;
    // An entry of the old list between these two means that the order is another one by now.
    if between.iter().any(|entry| {
        seen.iter()
            .any(|old| same((entry.kind, &entry.id), (old.kind, &old.id)))
    }) {
        return None;
    }
    let mut alike = between
        .iter()
        .filter(|entry| entry.whole && resembles(origin.base, entry.text.as_str(), next.is_some()));
    let found = *alike.next()?;
    let new = words(found.text.as_str());
    let own = words(origin.base);
    let rival = seen
        .iter()
        .enumerate()
        .filter(|(at, old)| *at != was && place(&old.id).is_none())
        .any(|(_, old)| !closer(&new, &own, &words(old.text.as_str())));
    (alike.next().is_none() && !rival && (next.is_none() || between.len() == 1)).then_some(found)
}

/// Whether `new` has more in common with `one` than with `other`, by the share of all their words.
fn closer(new: &BTreeSet<String>, one: &BTreeSet<String>, other: &BTreeSet<String>) -> bool {
    let share = |with: &BTreeSet<String>| {
        let common = new.intersection(with).count();
        (common, new.len() + with.len() - common)
    };
    let ((one, of_one), (other, of_other)) = (share(one), share(other));
    one * of_other > other * of_one
}

/// Whether `new` reads like another version of `old`. `placed` is true where the place in the
/// list says so already. There a third of the text is enough, because a review often writes a
/// memory anew, and "it is gone" would be wrong. It is counted in letters: small words such as
/// "the" stand in every text and prove nothing.
fn resembles(old: &str, new: &str, placed: bool) -> bool {
    let (old, new) = (words(old), words(new));
    let shared: BTreeSet<String> = old.intersection(&new).cloned().collect();
    let common = shared.len();
    if placed {
        let third = |of: &BTreeSet<String>| letters(&shared) * 3 >= letters(of);
        return common >= 2 && (third(&old) || third(&new));
    }
    let most = |of: usize| common * 4 >= of * 3;
    common >= 3
        && (common == old.len() || common == new.len() || (most(old.len()) && most(new.len())))
}

fn letters(words: &BTreeSet<String>) -> usize {
    words.iter().map(|word| word.chars().count()).sum()
}

fn words(text: &str) -> BTreeSet<String> {
    text.unicode_words().map(str::to_lowercase).collect()
}
