//! A swarm: a coordinator that hands out work as it goes, and named workers that do it.
//!
//! [`state`] holds the rules, one pure function from a delivery to the next actions. The engine
//! feeds it and starts what it asks for. The journal feeds it the same deliveries to write the
//! [`board`]. So `journal.jsonl` alone decides what happened and in which order.

pub mod board;
mod brief;
pub mod charter;
mod funds;
mod progress;
pub mod route;
pub mod state;

use serde::{Deserialize, Serialize};

use crate::journal::AttentionCause;
use route::Spare;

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
    /// Its role lists other routes too, so a turn that cannot start on this one can be given back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spare: Option<Spare>,
}

impl SwarmTurn {
    /// Whether the turn is given back when its route is limited, and does not wait there.
    pub(crate) fn can_move(&self) -> bool {
        self.spare == Some(Spare::Moves)
    }
    /// Whether the swarm can do something else with a turn that would never start here.
    pub(crate) fn can_be_given_back(&self) -> bool {
        self.spare.is_some()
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
