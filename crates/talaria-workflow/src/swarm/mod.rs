//! A swarm: a coordinator that hands out work as it goes, and named workers that do it.
//!
//! [`state`] holds the rules, one pure function from a delivery to the next actions. The engine
//! feeds it and starts what it asks for. The journal feeds it the same deliveries to write the
//! [`board`]. So `journal.jsonl` alone decides what happened and in which order.

pub mod added;
pub mod board;
mod brief;
pub mod charter;
pub mod files;
mod funds;
pub mod land;
pub mod limits;
pub mod notes;
mod progress;
pub mod route;
pub mod shift;
pub mod state;
pub mod verdict;
pub mod wishes;

use serde::{Deserialize, Serialize};

use crate::journal::AttentionCause;

/// How many turns a swarm may take unless its charter says otherwise. The last one is kept for the
/// coordinator.
pub const TURNS: u32 = 60;

/// Which turn of a swarm an agent call is. It is part of the call's identity, so two turns never
/// share a call, however alike their briefs are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmTurn {
    /// The swarm's number in the run, from 1.
    pub swarm: u32,
    /// The session's number in the swarm, from 1.
    pub session: u32,
    /// `coordinator`, or a worker's name such as `@parser`.
    pub member: String,
    /// The piece a worker works on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub piece: Option<String>,
    /// Its role lists other routes too. So a turn that cannot start on this one is given back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub others: bool,
    /// It may change files, in this folder. Any other turn has a folder of its own, and nothing in
    /// it counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<files::Home>,
    /// The commit that its folder starts from. A swarm that changes no files has none, and starts
    /// where the run does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
}

impl SwarmTurn {
    /// It is a turn of the coordinator, and not of a worker or of the verifier.
    pub fn coordinates(&self) -> bool {
        self.piece.is_none() && !self.judges()
    }

    /// It is a turn of the verifier.
    pub fn judges(&self) -> bool {
        self.piece.is_none() && self.member == state::VERIFIER
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwarmOutcome {
    /// The coordinator said the work is done and gave its answer.
    Done,
    /// The swarm ended without an answer. The reason says why.
    Stuck,
}

/// What a swarm asks the person. Everything else in it waits for the answer; what runs, runs on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    /// Names the question in the journal and for `talaria workflow resolve`.
    pub key: String,
    pub cause: AttentionCause,
    /// Why, in plain words.
    pub reason: String,
    /// When it goes on by itself, because a model opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<i64>,
    /// The pieces that start if the swarm goes on.
    pub held: Vec<String>,
}

/// What the person decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// Go on.
    Rerun,
    /// Take the answer without a check that came to none, or although criteria are not met.
    Accept,
    /// End the swarm with what it has.
    Fail,
}

/// The first `limit` characters of `text`, and whether that is less than all of it.
fn head(text: &str, limit: usize) -> (&str, bool) {
    match text.char_indices().nth(limit) {
        None => (text, false),
        Some((at, _)) => (&text[..at], true),
    }
}
/// `text` cut to `limit` characters, with a mark after them that says so. So only a text that
/// was cut is longer than the limit.
fn clip(text: &str, limit: usize) -> String {
    match head(text, limit) {
        (text, false) => text.to_owned(),
        (text, true) => format!("{text} … (cut at {limit} characters)"),
    }
}
/// `text` cut to `limit` characters, to be repeated inside a sentence.
fn shorten(text: &str, limit: usize) -> String {
    match head(text, limit) {
        (text, false) => text.to_owned(),
        (text, true) => format!("{text}…"),
    }
}
