//! A word that Hermes sent where the contract lists words, and this one is not in the list.
//!
//! The generator gives every word list that Hermes sends a last variant `NotInContract(Word)`, so an
//! answer of a newer Hermes is read as a whole. The word is only ever read: what Talaria sends has
//! types without it.

use std::collections::BTreeSet;
use std::fmt::{self, Write as _};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// How many bytes of a word are kept. The longest word of the contract has less than half of it.
const MAX_BYTES: usize = 128;
/// How many different words are kept in one run. All later ones read as [`TOO_MANY`].
const MAX_WORDS: usize = 4096;
const TOO_MANY: &str = "(another new word)";

/// Every word is kept once and for the whole run. That keeps the generated types `Copy`.
static WORDS: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

/// How many characters of a word are shown.
const SHOWN: usize = 40;

/// One word as Hermes sent it. Displayed, it is one short piece of text that is safe on a screen;
/// serialized, it is what Hermes sent.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Word(&'static str);

impl Word {
    /// The word as Hermes sent it. It is text from outside, so a screen gets the displayed form.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        self.0
    }

    fn keep(text: &str) -> Self {
        let text = &text[..text.floor_char_boundary(MAX_BYTES)];
        let mut words = WORDS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(word) = words.get(text) {
            return Self(word);
        }
        if words.len() >= MAX_WORDS {
            return Self(TOO_MANY);
        }
        let word: &'static str = Box::leak(text.into());
        words.insert(word);
        Self(word)
    }
}

impl fmt::Display for Word {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, c) in self.0.chars().enumerate() {
            if at == SHOWN {
                return f.write_str("…");
            }
            let plain = c.is_alphanumeric() || c.is_ascii_graphic() || c == ' ';
            f.write_char(if plain { c } else { '\u{fffd}' })?;
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for Word {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(|text| Self::keep(&text))
    }
}

impl Serialize for Word {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::Word;

    fn read(text: &str) -> Word {
        serde_json::from_value(text.into()).expect("a word is read")
    }

    #[test]
    fn a_word_is_kept_once_and_written_as_it_came() {
        let word = read("send_next");
        assert_eq!(word, read("send_next"));
        assert!(std::ptr::eq(word.as_str(), read("send_next").as_str()));
        assert_eq!(serde_json::to_value(word).unwrap(), "send_next");
        assert_eq!(word.to_string(), "send_next");
    }

    #[test]
    fn a_word_on_the_screen_is_short_and_has_no_control_characters() {
        let word = read("a\u{1b}[2J\nb");
        assert_eq!(word.to_string(), "a\u{fffd}[2J\u{fffd}b");
        assert_eq!(serde_json::to_value(word).unwrap(), "a\u{1b}[2J\nb");
        assert_eq!(read(&"x".repeat(60)).to_string(), "x".repeat(40) + "…");
    }

    #[test]
    fn a_very_long_word_is_cut_between_two_characters() {
        let kept = read(&"ä".repeat(500)).as_str();
        assert!(kept.len() <= super::MAX_BYTES);
        assert!(kept.chars().all(|c| c == 'ä'));
    }

    #[test]
    fn only_text_is_a_word() {
        for value in [serde_json::json!(null), 3.into(), true.into()] {
            assert!(serde_json::from_value::<Word>(value).is_err());
        }
    }
}
