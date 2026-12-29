//! What the person wants of a running swarm. Each wish waits in the folder of the run until the
//! runner has written it to the journal.

use serde::{Deserialize, Serialize};

use super::{added::Addition, limits::Raise, notes::Note, shift::Shift};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Wish {
    Note(Note),
    Stop(Stop),
    Raise(Raise),
    Shift(Shift),
    Addition(Addition),
}

/// End this piece, with what it has done so far.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stop {
    /// Names the wish, so that the same one is not taken twice.
    pub id: String,
    pub piece: String,
}

impl Wish {
    pub fn id(&self) -> &str {
        match self {
            Self::Note(note) => &note.id,
            Self::Stop(stop) => &stop.id,
            Self::Raise(raise) => &raise.id,
            Self::Shift(shift) => &shift.id,
            Self::Addition(addition) => &addition.id,
        }
    }
}
