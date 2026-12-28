//! The board: `board.jsonl` in the run folder, one JSON object a line, for people and views.
//!
//! It is written from the journal and nothing reads it to decide anything. [`Ledger`] turns the
//! journal's deliveries into lines, and [`read_from`] reads them back from any byte offset.

use std::{io, path::Path};

use serde::{Deserialize, Serialize};

use super::{
    Asked, Decision, SwarmOutcome, SwarmTurn,
    added::Addition,
    charter::{Charter, Route},
    land::Landed,
    limits::{Limits, Raise},
    notes::Note,
    route::{Move, TurnEnd, Used},
    shift::Shift,
    state::{Action, PieceOutcome, Question, Swarm},
    verdict::Verdict,
    wishes::{Stop, Wish},
};
use crate::{
    engine::{AgentOutcome, BudgetSnapshot, CallId},
    journal::{JournalError, ResolutionSource, read_board_bytes},
};

pub const FILE: &str = "board.jsonl";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub v: u32,
    /// The line's number, from 1.
    pub n: u64,
    /// The swarm's number in the run, from 1.
    pub swarm: u32,
    /// The call whose end caused this line, as `call_id.digest` in the journal. Its delivery is
    /// also the line's time. Absent for the lines that opened the swarm.
    pub after: Option<String>,
    /// `runner`, `you`, or the member that said it.
    pub by: String,
    #[serde(flatten)]
    pub post: Post,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Post {
    Opened {
        charter: Box<Charter>,
    },
    /// A coordinator turn ended.
    Planned {
        turn: u32,
        plan: String,
        /// Every question of the swarm as it stands after this turn.
        questions: Vec<Question>,
        /// Why the turn could not be used. Then nothing else in the swarm has changed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<String>,
        /// How far the swarm got, from a final turn that could not say that the work is done.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<String>,
        /// The criteria that the coordinator takes for met, by number from 1.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        met: Vec<usize>,
        /// The turn was told to try something else, because nothing had moved for a while.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        replan: bool,
    },
    Piece {
        piece: String,
        worker: String,
        title: String,
        why: String,
        /// `goal`, a question's id or a piece.
        from: String,
        needs: Vec<String>,
        brief: String,
        done_when: String,
        /// What it may change.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
    },
    Started {
        piece: String,
        worker: String,
        #[serde(rename = "try")]
        attempt: u32,
        /// The agent call, as `call_id.digest` in the journal.
        call: String,
        /// The step of the ladder that it is on, from 1, and how many there are, if more than one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<[usize; 2]>,
    },
    Result {
        piece: String,
        outcome: PieceOutcome,
        summary: String,
        not_done: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        saved_branch: Option<String>,
        /// What it changed and was not allowed to. Its work is then not joined.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        outside: Vec<String>,
        /// What it changed besides its own files, because its work needed it and nobody had it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        taken: Vec<String>,
        /// The commit that its work landed as.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        landed: Option<String>,
        /// Why its work did not land.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        not_landed: Option<String>,
        /// The commit that has the work which did not land.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        work: Option<String>,
    },
    /// The work of these pieces was joined, or not. Their results follow.
    Landed(Box<Landed>),
    /// What the verifier says of the work. `why` says why there is no verdict.
    Verdict {
        /// How many turns of the verifier there were with this one.
        turn: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        criteria: Option<Verdict>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    /// Work goes on with another route: the next try of a piece, or from now on all new work of
    /// a role.
    Route {
        kind: Move,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        piece: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<String>,
        from: Route,
        to: Route,
        /// Hermes' code for the failure, `not_usable`, or `open_again`. For a move up it is
        /// `check_failed`, or what the coordinator said, and then it wrote the line.
        reason: String,
        /// When the limit of the route ends that was left, in milliseconds since 1970.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until_ms: Option<i64>,
    },
    /// Hermes used a model that the role does not list.
    Outside {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        piece: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<String>,
        #[serde(flatten)]
        used: Used,
    },
    /// What the person told the swarm, by `you`.
    Note {
        #[serde(flatten)]
        note: Note,
        /// Why nobody can read it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<String>,
    },
    /// The person stopped a piece, by `you`.
    Stop {
        #[serde(flatten)]
        stop: Stop,
        /// Why that changes nothing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<String>,
    },
    /// Only the part of the budget that is kept for the final answer is left, so what still works
    /// is stopped, by `runner`.
    Share {
        /// Tokens that were used by then, and what the run may use.
        spent: u64,
        total: u64,
        /// How many of them are kept.
        kept: u64,
        /// The pieces that were at work or about to start.
        pieces: Vec<String>,
        /// The coordinator was at work too.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        coordinator: bool,
    },
    /// The person moved a piece to another step, by `you`.
    Shift {
        #[serde(flatten)]
        shift: Shift,
        /// Why that changes nothing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<String>,
    },
    /// The person raised the limits, by `you`.
    Raise {
        #[serde(flatten)]
        raise: Raise,
        /// The limits before.
        was: Limits,
        /// Why that changes nothing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<String>,
    },
    /// The person let a role use one more model, by `you`.
    Addition {
        #[serde(flatten)]
        addition: Addition,
        /// Why that changes nothing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<String>,
    },
    /// A member has these notes in the turn that starts now.
    Read {
        notes: Vec<String>,
    },
    /// The swarm waits for the person.
    Asked(Asked),
    /// By `you`, or by `runner` for a run that was started with `--on-unknown fail`.
    Answered {
        key: String,
        answer: Decision,
    },
    /// Nobody has to answer any more, because the person stopped the work that waited for it.
    Withdrawn {
        key: String,
    },
    Closed {
        outcome: SwarmOutcome,
        reason: String,
        answer: String,
    },
    /// A type a later version writes. Nothing here writes it, and a reader passes over it.
    #[serde(other)]
    Unknown,
}

/// Read the complete lines after byte `offset`, and return them with the offset to continue
/// from. Half a line at the end is left for the next read. A board that does not exist, or that
/// is shorter than `offset` because a resume is writing it again, has nothing new.
pub fn read_from(path: &Path, offset: u64) -> Result<(Vec<Line>, u64), JournalError> {
    let bytes = match read_board_bytes(path, offset) {
        Ok(bytes) => bytes,
        Err(JournalError::Io(error)) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    let used = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let lines = bytes[..used]
        .split_inclusive(|b| *b == b'\n')
        .map(|line| serde_json::from_slice(line).map_err(unreadable))
        .collect::<Result<_, _>>()?;
    Ok((lines, offset + used as u64))
}

fn unreadable(error: serde_json::Error) -> JournalError {
    JournalError::Swarm(format!(
        "board.jsonl holds a line that is not a board line: {error}"
    ))
}

/// Why a swarm that a Talaria between two releases recorded does not go on.
const EARLIER_RULES: &str = "this swarm changes files by the rules of an earlier Talaria, which did not join its work while it went on, so it cannot go on here. Nothing was started or removed, and its work is on the branches of its agents: talaria workflow join lists them. Start a new run to go on from there";

/// What one journal delivery adds to the board.
#[derive(Debug, Default)]
pub(crate) struct Written {
    pub bytes: Vec<u8>,
    /// The turns that start because of it, with the calls they are made as.
    pub started: Vec<(SwarmTurn, CallId)>,
}

/// The board so far, kept as the rules it follows from.
#[derive(Default)]
pub(crate) struct Ledger {
    swarm: Option<(u32, Swarm)>,
    lines: u64,
    /// The call of the last delivery.
    last: Option<String>,
}

impl Ledger {
    /// The latest swarm, by its number.
    pub fn swarm(self) -> Option<(u32, Swarm)> {
        self.swarm
    }

    pub fn opened(
        &mut self,
        number: u32,
        workflow_path: Vec<String>,
        charter: Charter,
        left: Option<BudgetSnapshot>,
        tip: Option<String>,
    ) -> Result<Written, JournalError> {
        if charter.files.is_some() && tip.is_none() {
            return Err(JournalError::Swarm(EARLIER_RULES.into()));
        }
        let (swarm, actions) = Swarm::open_at(number, workflow_path, charter, left, tip);
        self.swarm = Some((number, swarm));
        self.last = None;
        self.write(number, actions)
    }

    /// The person gave the run another budget. What follows has the time of the last delivery.
    pub fn budget(&mut self, left: BudgetSnapshot) -> Result<Written, JournalError> {
        let Some((number, swarm)) = &mut self.swarm else {
            return Err(JournalError::Swarm(
                "the journal changes the budget of a swarm, and none is open".into(),
            ));
        };
        let (number, actions) = (*number, swarm.change_budget(left));
        self.write(number, actions)
    }

    /// The person answered the open question.
    pub fn answered(
        &mut self,
        answer: Decision,
        source: ResolutionSource,
    ) -> Result<Written, JournalError> {
        let Some((number, swarm)) = &mut self.swarm else {
            return Err(JournalError::Swarm(
                "the journal answers a swarm, and none is open".into(),
            ));
        };
        let (number, actions) = (*number, swarm.answered(answer, source));
        self.write(number, actions)
    }

    /// The person wants something of the swarm.
    pub fn wished(&mut self, wish: Wish) -> Result<Written, JournalError> {
        let Some((number, swarm)) = &mut self.swarm else {
            return Err(JournalError::Swarm(
                "the journal has a wish for a swarm, and none is open".into(),
            ));
        };
        let actions = match wish {
            Wish::Note(note) => swarm.noted(note),
            Wish::Stop(stop) => swarm.stopped(stop),
            Wish::Raise(raise) => swarm.raised(raise),
            Wish::Shift(shift) => swarm.shifted(shift),
            Wish::Addition(addition) => swarm.added(addition),
        };
        let number = *number;
        self.write(number, actions)
    }

    /// Only the part of the budget for the final turn was left, and these turns had to end.
    pub fn share(&mut self, left: BudgetSnapshot, turns: &[u32]) -> Result<Written, JournalError> {
        let Some((number, swarm)) = &mut self.swarm else {
            return Err(JournalError::Swarm(
                "the journal ends turns of a swarm for its final one, and none is open".into(),
            ));
        };
        let (number, actions) = (*number, swarm.only_the_share_is_left(left, turns));
        self.write(number, actions)
    }

    /// The final turn had not begun when there was room for work again.
    pub fn let_go(&mut self) -> Result<Written, JournalError> {
        let Some((_, swarm)) = &mut self.swarm else {
            return Err(JournalError::Swarm(
                "the journal lets go of the final turn of a swarm, and none is open".into(),
            ));
        };
        swarm.lets_go();
        Ok(Written::default())
    }

    /// It was this time, and a route opened that work waited for.
    pub fn passed(&mut self, at_ms: i64) -> Result<Written, JournalError> {
        let Some((number, swarm)) = &mut self.swarm else {
            return Err(JournalError::Swarm(
                "the journal tells a swarm the time, and none is open".into(),
            ));
        };
        let (number, actions) = (*number, swarm.passed(at_ms));
        self.write(number, actions)
    }

    /// Work landed, or did not.
    pub fn landed(&mut self, landed: Landed) -> Result<Written, JournalError> {
        let Some((number, swarm)) = &mut self.swarm else {
            return Err(JournalError::Swarm(
                "the journal joins the work of a swarm, and none is open".into(),
            ));
        };
        let actions = swarm.landed(landed).map_err(|what| {
            JournalError::Swarm(format!(
                "the journal has {what}, and the swarm does not wait for it"
            ))
        })?;
        let number = *number;
        self.write(number, actions)
    }

    /// The run was resumed, and routes that only a person can open are tried again.
    pub fn resumed(&mut self) -> Result<Written, JournalError> {
        let Some((number, swarm)) = &mut self.swarm else {
            return Ok(Written::default());
        };
        let (number, actions) = (*number, swarm.resumed());
        self.write(number, actions)
    }

    pub fn ended(
        &mut self,
        turn: &SwarmTurn,
        call: &CallId,
        outcome: &AgentOutcome,
        left: Option<BudgetSnapshot>,
        end: Option<TurnEnd>,
    ) -> Result<Written, JournalError> {
        let actions = match &mut self.swarm {
            Some((number, swarm)) if *number == turn.swarm => {
                swarm.read_budget(left);
                swarm.read_end(end);
                swarm.update(turn.session, outcome)
            }
            _ => {
                return Err(JournalError::Swarm(format!(
                    "the journal ends a turn of swarm {}, which is not open",
                    turn.swarm
                )));
            }
        };
        self.last = Some(call.digest.clone());
        self.write(turn.swarm, actions)
    }

    fn write(&mut self, swarm: u32, actions: Vec<Action>) -> Result<Written, JournalError> {
        let mut written = Written::default();
        for action in actions {
            match action {
                Action::Post { by, post } => {
                    self.lines += 1;
                    let line = Line {
                        v: 1,
                        n: self.lines,
                        swarm,
                        after: self.last.clone(),
                        by,
                        post,
                    };
                    serde_json::to_writer(&mut written.bytes, &line).map_err(io::Error::from)?;
                    written.bytes.push(b'\n');
                }
                Action::Start(request) => {
                    if let Some(turn) = request.swarm {
                        written.started.push((*turn, request.call_id));
                    }
                }
                Action::Close(_) => {}
            }
        }
        Ok(written)
    }
}
