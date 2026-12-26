//! Joining the work of a swarm while it goes on.
//!
//! A swarm has one line of joined commits, and its newest one is the tip. Every turn starts there.
//! What a piece changed until it ended lands on the tip as one commit, whole or not at all.
//! Nobody else has its files meanwhile, so nothing can be in its way.

use serde::{Deserialize, Serialize};

/// The work of pieces that are done, in the order in which they ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Landing {
    pub swarm: u32,
    /// Its number in the swarm, from 1.
    pub nth: u32,
    pub tip: String,
    /// The branch that holds the tip, once something has landed.
    pub branch: Option<String>,
    pub pieces: Vec<Work>,
}

/// What one piece did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Work {
    pub piece: String,
    pub worker: String,
    pub title: String,
    /// The call that its folder was made for.
    pub folder: String,
    /// The commit that its work is compared with: the tip when it began.
    pub base: String,
    /// The commit with everything, also what it had not committed.
    pub all: String,
}

/// How a landing ended. This is its line in the journal, and before that line nothing has happened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Landed {
    pub nth: u32,
    pub tip: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// One for each piece of the landing, in its order.
    pub pieces: Vec<Answer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub piece: String,
    /// The folder it worked in and what it was when the piece ended, for whoever cleans up.
    pub folder: String,
    pub all: String,
    #[serde(flatten)]
    pub end: End,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "end", rename_all = "snake_case")]
pub enum End {
    Landed { commit: String },
    NotLanded { why: String },
}
