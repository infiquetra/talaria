//! What happens on the board one step after another: what was said last, what moves between the
//! coordinator and its members, and the replay of the rounds.

use super::{Focus, Past, SwarmView, first_focus};
use crate::{
    progress::swarm::{Ended, Piece, at_round},
    swarm::board::Post,
};
use std::ops::Range;

/// How long a replay shows each round.
const STEP_MS: u64 = 1_500;

/// What moves at the same time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moves {
    /// Another one for every step.
    pub id: u64,
    /// When it happened, by the clock of the run view.
    pub at_ms: i64,
    pub moves: Vec<Move>,
}

/// One thing that moves, by the id of its piece.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// New work goes out to its member.
    Work(String),
    /// A result comes back.
    Result(String),
}

/// What was said last on the board.
#[derive(Clone, Debug, PartialEq)]
pub enum Said<'a> {
    /// A piece ended and reported.
    Result(&'a Piece),
    /// The coordinator gave out these pieces.
    NewWork(Vec<&'a Piece>),
    /// The swarm ended.
    End(&'a Ended),
}

pub(super) struct Replay {
    number: u32,
    /// Since when the round on the screen is shown.
    since_ms: i64,
    back: Back,
}

/// Where a person was when the replay began.
struct Back {
    /// `None` is the present.
    round: Option<usize>,
    focus: Focus,
    page: Option<usize>,
}

impl SwarmView {
    /// The last step, for a screen that shows it move.
    pub fn moves(&self) -> Option<&Moves> {
        self.moves.as_ref()
    }

    /// The rounds are being replayed. Any key stops that.
    pub fn replays(&self) -> bool {
        self.replay.is_some()
    }

    pub fn said(&self) -> Option<Said<'_>> {
        let board = self.board()?;
        let there = self.past.as_ref().map_or(self.lines.len(), |p| p.lines);
        let mut given = Vec::new();
        for line in self.lines[..there].iter().rev() {
            if line.swarm != board.number {
                continue;
            }
            match &line.post {
                Post::Closed { .. } => return board.ended.as_ref().map(Said::End),
                Post::Piece { piece, .. } => given.extend(board.piece(piece)),
                Post::Result { .. } | Post::Planned { .. } if !given.is_empty() => break,
                Post::Result { piece, .. } => return board.piece(piece).map(Said::Result),
                _ => {}
            }
        }
        given.reverse();
        (!given.is_empty()).then_some(Said::NewWork(given))
    }

    /// Let what the lines say about swarm `number` move.
    pub(super) fn show_moves(&mut self, lines: Range<usize>, number: u32, at_ms: i64) {
        let lines = self.lines[lines].iter();
        let moves: Vec<_> = lines
            .filter(|line| line.swarm == number)
            .filter_map(|line| match &line.post {
                Post::Piece { piece, .. } => Some(Move::Work(piece.clone())),
                Post::Result { piece, .. } => Some(Move::Result(piece.clone())),
                _ => None,
            })
            .collect();
        if !moves.is_empty() {
            self.steps += 1;
            self.moves = Some(Moves {
                id: self.steps,
                at_ms,
                moves,
            });
        }
    }

    /// Show the rounds of the swarm on the screen from its start. `false` before the first one.
    pub(super) fn start_replay(&mut self, now_ms: i64) -> bool {
        let Some(number) = self.board().map(|board| board.number) else {
            return false;
        };
        if self.round().1 == 0 {
            return false;
        }
        let back = Back {
            round: self.past.as_ref().map(|past| past.round),
            focus: self.focus.clone(),
            page: self.page.take(),
        };
        self.replay = Some(Replay {
            number,
            since_ms: now_ms,
            back,
        });
        self.moves = None;
        self.go(number, 0);
        true
    }

    /// Go on with the replay once its round was shown long enough, and tell whether it did.
    pub(in crate::progress) fn go_on(&mut self, now_ms: i64) -> bool {
        let Some(replay) = &mut self.replay else {
            return false;
        };
        if now_ms.abs_diff(replay.since_ms) < STEP_MS {
            return false;
        }
        replay.since_ms = now_ms;
        let number = replay.number;
        let (round, last) = self.round();
        if round >= last {
            return self.stop_replay();
        }
        let from = at_round(&self.lines, number, round).len();
        self.go(number, round + 1);
        let to = self.past.as_ref().map_or(self.lines.len(), |p| p.lines);
        self.show_moves(from..to, number, now_ms);
        true
    }

    /// Return to where the replay began, and tell whether there was one.
    pub(in crate::progress) fn stop_replay(&mut self) -> bool {
        let Some(Replay { number, back, .. }) = self.replay.take() else {
            return false;
        };
        let last = self.now.swarms.last();
        let is_latest = last.is_some_and(|board| board.number == number);
        // Another swarm may have begun meanwhile. A person who was reading stays where they were.
        let round = back.round.or_else(|| {
            let board = self.now.swarm(number)?;
            (!is_latest && back.page.is_some()).then_some(board.rounds.len())
        });
        self.past = round.map(|round| Past::of(&self.lines, number, round));
        self.moves = None;
        self.page = back.page;
        self.focus = match self.board() {
            Some(board) if Self::place(board, &back.focus).is_none() => first_focus(board),
            _ => back.focus,
        };
        true
    }
}
