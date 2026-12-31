//! The Learned tab: the skills and memories that Hermes keeps, for reading, correcting and
//! removing them.
//!
//! Hermes's own background review can rewrite the list at any moment. An edit therefore belongs
//! to the text that the person saw, never to a place in the list, and a text that did not reach
//! Hermes is kept here until it does or the person throws it away.

use super::MemoryEffect;
use std::fmt;

mod find;
mod shelf;
mod state;
mod view;
pub use find::changeable;
pub use state::Learned;
pub use view::{CompareLine, LearnedBody, LearnedHint, LearnedQuestion, LearnedRow, LearnedView};

/// A text of the person's, or one about them. Its debug output never shows it, so no log and no
/// recording of messages can hold it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LearnedText(String);
impl LearnedText {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }
}
impl From<&str> for LearnedText {
    fn from(text: &str) -> Self {
        Self(text.to_owned())
    }
}
impl fmt::Debug for LearnedText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LearnedText({} bytes)", self.0.len())
    }
}

/// The kind of one entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LearnedKind {
    Skill,
    /// An entry of `MEMORY.md`.
    Memory,
    /// An entry of `USER.md`.
    Profile,
}
impl LearnedKind {
    #[must_use]
    pub fn is_skill(self) -> bool {
        self == Self::Skill
    }
    /// The file of Hermes that holds an entry of this kind.
    #[must_use]
    pub fn file(self) -> &'static str {
        match self {
            Self::Skill => "SKILL.md",
            Self::Memory => "MEMORY.md",
            Self::Profile => "USER.md",
        }
    }
    fn noun(self) -> &'static str {
        if self.is_skill() { "skill" } else { "memory" }
    }
}

/// One entry of the list.
#[derive(Clone, PartialEq, Eq)]
pub struct LearnedEntry {
    pub id: String,
    pub kind: LearnedKind,
    /// The name of a skill, or the first line of a memory.
    pub title: LearnedText,
    /// What the list carries of the text of a memory.
    pub text: LearnedText,
    /// Whether `text` is known to be the whole text.
    pub whole: bool,
    /// Seconds since 1970, as Hermes sends them.
    pub at: Option<i64>,
    /// What Hermes noted about who made a skill.
    pub made_by: Option<String>,
    pub pinned: bool,
}
impl fmt::Debug for LearnedEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LearnedEntry")
            .field("kind", &self.kind)
            .field("text", &self.text)
            .finish_non_exhaustive()
    }
}

/// Why something could not be read. The sentences are those of Hermes.
#[derive(Clone, PartialEq, Eq)]
pub enum LearnedProblem {
    /// This Hermes has no route for learned entries.
    NoRoute,
    /// Hermes does not serve this profile.
    Profile(String),
    /// The entry is not there any more.
    Gone(String),
    /// A sentence that is ready to show.
    Other(String),
}
impl fmt::Debug for LearnedProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoRoute => "NoRoute",
            Self::Profile(_) => "Profile(<redacted>)",
            Self::Gone(_) => "Gone(<redacted>)",
            Self::Other(_) => "Other(<redacted>)",
        })
    }
}

/// A proposed change, with the complete preview for all its operations.
#[derive(Clone, PartialEq, Eq)]
pub struct PendingMemory {
    pub id: String,
    pub summary: LearnedText,
    pub text: LearnedText,
    pub stale: bool,
    pub unpinned: bool,
}
impl fmt::Debug for PendingMemory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingMemory").finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewOutcome {
    Count {
        done: usize,
        failed: usize,
        gone: usize,
        warned: bool,
    },
    Refused(LearnedProblem),
    Lost,
}

/// A change of one entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LearnedChange {
    Replace(LearnedText),
    Remove,
}

/// What the tab wants done. Every request has a number, and an answer to an older one is ignored.
#[derive(Clone, PartialEq, Eq)]
pub enum LearnedEffect {
    /// Read the list.
    List { op: u64 },
    /// The exact selection confirmed on the Learned tab, even when choosing all.
    Review {
        op: u64,
        ids: Vec<String>,
        all: bool,
        approve: bool,
    },
    /// Read the list with the whole text of every memory, and the text of this skill.
    Check { op: u64, skill: Option<String> },
    /// Read one text.
    Read { op: u64, id: String },
    /// Read the entry again, and make the change only if its text is still `seen`.
    Write {
        op: u64,
        id: String,
        seen: LearnedText,
        change: LearnedChange,
    },
    /// Open the text in the person's editor.
    Edit {
        op: u64,
        kind: LearnedKind,
        text: LearnedText,
    },
}
impl fmt::Debug for LearnedEffect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (name, op) = match self {
            Self::List { op } => ("List", op),
            Self::Review { op, .. } => ("Review", op),
            Self::Check { op, .. } => ("Check", op),
            Self::Read { op, .. } => ("Read", op),
            Self::Write { op, .. } => ("Write", op),
            Self::Edit { op, .. } => ("Edit", op),
        };
        f.debug_struct(name).field("op", op).finish_non_exhaustive()
    }
}

/// The list again, read to find an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LearnedCheck {
    pub entries: Vec<LearnedEntry>,
    pub skill: Option<Result<LearnedText, LearnedProblem>>,
}

/// How a change ended.
#[derive(Clone, PartialEq, Eq)]
pub enum LearnedWritten {
    /// Hermes made it, and says this.
    Done(String),
    /// Nothing was sent: the entry has another text by now.
    Changed(LearnedText),
    /// Nothing was sent: the entry is gone.
    Gone(String),
    /// Nothing was sent, because the entry could not be read or Hermes not be reached.
    NotSent(LearnedProblem),
    /// Hermes refused it.
    Refused(String),
    /// It was sent, and no answer came.
    Lost,
}
impl fmt::Debug for LearnedWritten {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Done(_) => "Done",
            Self::Changed(_) => "Changed",
            Self::Gone(_) => "Gone",
            Self::NotSent(_) => "NotSent",
            Self::Refused(_) => "Refused",
            Self::Lost => "Lost",
        })
    }
}

/// What the editor left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LearnedEdit {
    Unchanged,
    Changed(LearnedText),
    /// The editor failed. `left` is what it had saved by then.
    Failed {
        said: String,
        left: Option<LearnedText>,
    },
}

/// A key on this tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LearnedKey {
    Up,
    Down,
    Open,
    Edit,
    Delete,
    Approve,
    ApproveAll,
    DiscardAll,
    Reload,
    Copy,
    Save,
    Close,
    Left,
    Right,
    Tab,
    /// Move a long text to this row. The screen knows its size, so it has the row computed.
    Scroll(usize),
}

/// One input of this tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LearnedInput {
    Listed {
        op: u64,
        /// The clock when the list was read, in seconds since 1970.
        at: i64,
        result: Result<Vec<LearnedEntry>, LearnedProblem>,
        pending: Result<Vec<PendingMemory>, LearnedProblem>,
    },
    Reviewed {
        op: u64,
        outcome: ReviewOutcome,
    },
    Checked {
        op: u64,
        at: i64,
        result: Result<LearnedCheck, LearnedProblem>,
    },
    Read {
        op: u64,
        result: Result<LearnedText, LearnedProblem>,
    },
    Written {
        op: u64,
        outcome: LearnedWritten,
    },
    Edited {
        op: u64,
        result: LearnedEdit,
    },
}

fn effect(effect: LearnedEffect) -> Vec<MemoryEffect> {
    vec![MemoryEffect::Learned(effect)]
}
