//! Notes that the person leaves for a running swarm. Each is read at the start of the next turn of
//! whom it is for, and interrupts nobody.

use serde::{Deserialize, Serialize};

use super::state::COORDINATOR;

/// The longest note, in characters.
pub const LONGEST: usize = 2_000;
/// How many notes may wait for their reader.
pub const MOST_WAITING: usize = 20;
/// Why the verifier gets none.
pub const NOT_THE_VERIFIER: &str =
    "The verifier does not get it, because it goes by the criteria alone.";

/// Whom a note is for.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub enum Reader {
    Coordinator,
    /// The coordinator and every worker, also those who come later.
    Everybody,
    /// A worker, by a name such as `@parser`.
    Worker(String),
}

const EVERYBODY: &str = "all";

impl From<Reader> for String {
    fn from(reader: Reader) -> Self {
        match reader {
            Reader::Coordinator => COORDINATOR.into(),
            Reader::Everybody => EVERYBODY.into(),
            Reader::Worker(name) => name,
        }
    }
}
impl TryFrom<String> for Reader {
    type Error = String;

    fn try_from(name: String) -> Result<Self, String> {
        match name.trim() {
            COORDINATOR => Ok(Self::Coordinator),
            EVERYBODY => Ok(Self::Everybody),
            "verifier" => Err(NOT_THE_VERIFIER.into()),
            name if name.len() > 1 && name.starts_with('@') => Ok(Self::Worker(name.into())),
            _ => Err(format!(
                "a note is for `{COORDINATOR}`, for `{EVERYBODY}` or for a worker such as `@parser`"
            )),
        }
    }
}

impl Reader {
    /// Whether a member with this name reads it.
    pub fn includes(&self, member: &str) -> bool {
        match self {
            Self::Coordinator => member == COORDINATOR,
            Self::Everybody => member == COORDINATOR || member.starts_with('@'),
            Self::Worker(name) => name == member,
        }
    }

    /// Whom it is for, in the middle of a sentence.
    pub fn named(&self) -> &str {
        match self {
            Self::Coordinator => "the coordinator",
            Self::Everybody => "everybody",
            Self::Worker(name) => name,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// Names it, so that the same one is not taken twice.
    pub id: String,
    pub to: Reader,
    pub text: String,
}

impl Note {
    /// A note with a text that is safe to keep and to show: of what is no letter, only line breaks
    /// and tabs stay.
    pub fn new(id: String, to: Reader, text: &str) -> Result<Self, String> {
        let is_odd = |letter: &char| {
            let turns = matches!(letter, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
            turns || (letter.is_control() && !matches!(letter, '\n' | '\t'))
        };
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text: String = text.chars().filter(|letter| !is_odd(letter)).collect();
        let text = text.trim();
        let length = text.chars().count();
        if text.is_empty() {
            return Err("the note is empty".into());
        }
        if length > LONGEST {
            return Err(format!(
                "the note has {length} characters, and {LONGEST} is the most"
            ));
        }
        let is_id = |letter: char| letter.is_ascii_alphanumeric() || letter == '-';
        if id.is_empty() || id.len() > 64 || !id.chars().all(is_id) {
            return Err("the note has no usable id".into());
        }
        Ok(Self {
            id,
            to,
            text: text.into(),
        })
    }
}
