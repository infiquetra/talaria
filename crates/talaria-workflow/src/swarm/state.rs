//! The rules of a swarm.
//!
//! [`Swarm::update`] takes one delivery, which is how one turn ended, and returns what happens
//! next. It reads no clock, file, catalogue or budget, so the same deliveries always give the
//! same actions: the engine and the board both follow from the journal, and a resume finds
//! every finished turn again.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    SESSIONS, SwarmOutcome, SwarmTurn,
    board::Post,
    brief::{self, Order, Reply},
    charter::Charter,
    clip, shorten,
};
use crate::{
    engine::{AgentOutcome, AgentRequest, CallId, Isolation, turn_id},
    worktree::{own_saved_branch_in, saved_branch_in},
};

pub(crate) const COORDINATOR: &str = "coordinator";
pub(crate) const RUNNER: &str = "runner";
/// Names a worker cannot have, because its words would be taken for someone else's.
const RESERVED: &[&str] = &[
    "coordinator",
    "runner",
    "verifier",
    "you",
    "everyone",
    "talaria",
    "hermes",
];
/// Coordinator turns in a row that failed or could not be used before the swarm is stuck.
const MISSES: u32 = 3;
const QUESTIONS: usize = 100;
const NAME_LIMIT: usize = 40;
pub(super) const LINE_LIMIT: usize = 300;
pub(super) const TEXT_LIMIT: usize = 8_000;
pub(super) const ANSWER_LIMIT: usize = 50_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Write a line on the board.
    Post { by: String, post: Post },
    /// Start this agent call.
    Start(Box<AgentRequest>),
    /// The swarm is over and this is what the script gets.
    Close(Closed),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Closed {
    pub outcome: SwarmOutcome,
    pub reason: String,
    pub result: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub text: String,
    pub open: bool,
}

/// How a piece ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PieceOutcome {
    Completed,
    /// The worker reached its step cap; its report was kept.
    CutShort,
    Failed,
    Skipped,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PieceResult {
    /// How many turns of the swarm had ended with this one.
    pub nth: u32,
    pub outcome: PieceOutcome,
    pub summary: String,
    pub not_done: Vec<String>,
    pub saved_branch: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Piece {
    pub id: String,
    pub worker: String,
    pub title: String,
    pub why: String,
    pub from: String,
    pub needs: Vec<String>,
    pub brief: String,
    pub done_when: String,
    /// The call it was started as.
    pub call: Option<CallId>,
    pub result: Option<PieceResult>,
    /// It ended and no coordinator turn has read the result yet.
    pub unread: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Remark {
    /// Nothing in the reply counts. The reason can repeat words of the reply.
    Unusable(String),
    /// It said done while pieces were running, waiting or unread.
    NotDoneYet,
}

#[derive(Clone, Debug)]
enum Seat {
    Coordinator,
    Worker(usize),
}

#[derive(Clone, Debug)]
pub struct Swarm {
    number: u32,
    workflow_path: Vec<String>,
    pub(super) charter: Charter,
    /// Who works in which session.
    running: BTreeMap<u32, Seat>,
    /// Sessions started, and how many of them were the coordinator's.
    pub(super) sessions: u32,
    pub(super) rounds: u32,
    /// Turns that have ended.
    ended: u32,
    pub(super) plan: String,
    pub(super) questions: Vec<Question>,
    pub(super) pieces: Vec<Piece>,
    /// What the coordinator is told about its last turn.
    pub(super) remark: Option<Remark>,
    misses: u32,
    /// The coordinator has something to read.
    wake: bool,
    /// The results the coordinator's current turn was given as new.
    reading: Vec<usize>,
    answer: String,
    ending: Option<(SwarmOutcome, String)>,
    closed: bool,
}

impl Swarm {
    /// Open swarm `number` of a run, called from the workflow at `workflow_path`.
    pub fn open(number: u32, workflow_path: Vec<String>, charter: Charter) -> (Self, Vec<Action>) {
        let mut swarm = Self {
            number,
            workflow_path,
            running: BTreeMap::new(),
            sessions: 0,
            rounds: 0,
            ended: 0,
            plan: String::new(),
            questions: Vec::new(),
            pieces: Vec::new(),
            remark: None,
            misses: 0,
            wake: true,
            reading: Vec::new(),
            answer: String::new(),
            ending: None,
            closed: false,
            charter,
        };
        let mut actions = vec![post(
            RUNNER,
            Post::Opened {
                charter: swarm.charter.clone(),
            },
        )];
        swarm.go_on(&mut actions);
        (swarm, actions)
    }

    /// One turn ended. A session that is not running changes nothing.
    pub fn update(&mut self, session: u32, outcome: &AgentOutcome) -> Vec<Action> {
        let mut actions = Vec::new();
        let Some(seat) = self.running.remove(&session) else {
            return actions;
        };
        self.ended += 1;
        match seat {
            Seat::Coordinator => self.coordinator_ended(outcome, &mut actions),
            Seat::Worker(index) => self.worker_ended(index, outcome, &mut actions),
        }
        self.go_on(&mut actions);
        actions
    }

    fn coordinator_ended(&mut self, outcome: &AgentOutcome, actions: &mut Vec<Action>) {
        let taken = match outcome {
            AgentOutcome::Completed(value) | AgentOutcome::CutShort { value, .. } => {
                brief::reply(value).and_then(|reply| self.take(reply))
            }
            AgentOutcome::Skipped => Err("the turn was skipped".into()),
            AgentOutcome::Failed { reason }
            | AgentOutcome::FailedWithReport { reason, .. }
            | AgentOutcome::NotStarted { reason }
            | AgentOutcome::Stopped { reason }
            | AgentOutcome::Abort { reason } => {
                Err(format!("the turn failed: {}", shorten(reason, LINE_LIMIT)))
            }
        };
        let (refused, new) = match taken {
            Ok(new) => {
                self.misses = 0;
                (None, new)
            }
            Err(why) => {
                self.misses += 1;
                self.wake = true;
                // Nobody has made use of what this turn read, so the next one reads it in full.
                for index in std::mem::take(&mut self.reading) {
                    self.pieces[index].unread = true;
                }
                if self.misses == MISSES {
                    self.end(
                        SwarmOutcome::Stuck,
                        format!("{MISSES} coordinator turns in a row could not be used; the last one: {why}"),
                    );
                }
                self.remark = Some(Remark::Unusable(why.clone()));
                (Some(why), 0)
            }
        };
        actions.push(post(
            COORDINATOR,
            Post::Planned {
                turn: self.rounds,
                plan: self.plan.clone(),
                questions: self.questions.clone(),
                refused,
            },
        ));
        let first = self.pieces.len() - new;
        actions.extend(self.pieces[first..].iter().map(|piece| {
            post(
                COORDINATOR,
                Post::Piece {
                    piece: piece.id.clone(),
                    worker: piece.worker.clone(),
                    title: piece.title.clone(),
                    why: piece.why.clone(),
                    from: piece.from.clone(),
                    needs: piece.needs.clone(),
                    brief: piece.brief.clone(),
                    done_when: piece.done_when.clone(),
                },
            )
        }));
    }

    /// Take over a coordinator's reply, all of it or nothing, and return how many pieces it
    /// added. The error is what the coordinator is told in its next brief.
    fn take(&mut self, reply: Reply) -> Result<usize, String> {
        let mut questions = self.questions.clone();
        for asked in &reply.questions {
            let id = name(&asked.id, "a question")?;
            if self.pieces.iter().any(|p| p.id == id) {
                return Err(format!(
                    "{id} is already the name of a piece, so no question can have it"
                ));
            }
            match questions.iter_mut().find(|q| q.id == id) {
                Some(known) => {
                    known.open = asked.open;
                    if !asked.text.trim().is_empty() {
                        known.text = clip(asked.text.trim(), LINE_LIMIT);
                    }
                }
                None if asked.text.trim().is_empty() => {
                    return Err(format!("question {id} is new and has no text"));
                }
                None => questions.push(Question {
                    id,
                    text: clip(asked.text.trim(), LINE_LIMIT),
                    open: asked.open,
                }),
            }
        }
        if questions.len() > QUESTIONS {
            return Err(format!("a swarm keeps at most {QUESTIONS} questions"));
        }
        let mut pieces: Vec<Piece> = Vec::new();
        for order in &reply.pieces {
            let piece = self.piece(order, &questions, &pieces)?;
            pieces.push(piece);
        }
        let waiting = self.pieces.iter().filter(|p| p.call.is_none()).count();
        let left = (SESSIONS - 1).saturating_sub(self.sessions) as usize;
        if !pieces.is_empty() && waiting + pieces.len() > left {
            return Err(format!(
                "you handed out {} pieces, and with {waiting} still waiting only {left} worker sessions are left of {SESSIONS}",
                pieces.len()
            ));
        }
        let busy = !self.running.is_empty()
            || self.pieces.iter().any(|p| p.unread)
            || (waiting > 0 && left > 0);
        if reply.done {
            if !pieces.is_empty() {
                return Err("you said done and handed out new pieces in the same reply".into());
            }
            if let Some(open) = questions.iter().find(|q| q.open) {
                return Err(format!(
                    "you said done, but {} is still open: close it or hand out a piece for it",
                    open.id
                ));
            }
            if reply.answer.trim().is_empty() {
                return Err("you said done and gave no answer".into());
            }
        } else if pieces.is_empty() && !busy {
            return Err("you handed out nothing while nothing is running: hand out a piece, or say done and give the answer".into());
        }
        self.plan = clip(reply.plan.trim(), TEXT_LIMIT);
        self.questions = questions;
        let new = pieces.len();
        self.pieces.extend(pieces);
        self.remark = (reply.done && busy).then_some(Remark::NotDoneYet);
        if reply.done && !busy {
            self.answer = clip(reply.answer.trim(), ANSWER_LIMIT);
            self.end(SwarmOutcome::Done, "the coordinator gave its answer".into());
        }
        Ok(new)
    }

    fn piece(&self, order: &Order, questions: &[Question], new: &[Piece]) -> Result<Piece, String> {
        let id = name(&order.piece, "a piece")?;
        if id == "goal"
            || questions.iter().any(|q| q.id == id)
            || self.pieces.iter().chain(new).any(|p| p.id == id)
        {
            return Err(format!(
                "{id} is already a name in this swarm; give the new piece another"
            ));
        }
        let worker = name(order.worker.trim().trim_start_matches('@'), "a worker")?.to_lowercase();
        if RESERVED.contains(&worker.as_str()) {
            return Err(format!(
                "@{worker} is not a worker; piece {id} needs another name"
            ));
        }
        for (field, text) in [
            ("title", &order.title),
            ("brief", &order.brief),
            ("done_when", &order.done_when),
        ] {
            if text.trim().is_empty() {
                return Err(format!("piece {id} has no `{field}`"));
            }
        }
        // Only a piece that was named before can be needed, so two pieces never wait for each other.
        let exists = |other: &str| self.pieces.iter().chain(new).any(|p| p.id == other);
        let mut needs = Vec::new();
        for need in &order.needs {
            let need = need.trim();
            if !exists(need) {
                return Err(format!(
                    "piece {id} needs {}, which is not a piece named before it",
                    shorten(need, NAME_LIMIT)
                ));
            }
            if !needs.iter().any(|n| n == need) {
                needs.push(need.to_owned());
            }
        }
        let from = match order.from.trim() {
            "" => "goal",
            from => from,
        };
        if from != "goal" && !exists(from) && !questions.iter().any(|q| q.id == from) {
            return Err(format!(
                "piece {id} follows from {}, which is not the goal, a question or a piece named before it",
                shorten(from, NAME_LIMIT)
            ));
        }
        Ok(Piece {
            worker: format!("@{worker}"),
            title: clip(order.title.trim(), LINE_LIMIT),
            why: clip(order.why.trim(), TEXT_LIMIT),
            from: from.into(),
            needs,
            brief: clip(order.brief.trim(), TEXT_LIMIT),
            done_when: clip(order.done_when.trim(), TEXT_LIMIT),
            call: None,
            result: None,
            unread: false,
            id,
        })
    }

    fn worker_ended(&mut self, index: usize, outcome: &AgentOutcome, actions: &mut Vec<Action>) {
        let nth = self.ended;
        let ended = |outcome, summary: &str, saved_branch| PieceResult {
            nth,
            outcome,
            summary: clip(summary, TEXT_LIMIT),
            not_done: Vec::new(),
            saved_branch,
        };
        let reported = |value: &Value, outcome, saved_branch| {
            let report = brief::report(value);
            PieceResult {
                not_done: report
                    .not_done
                    .iter()
                    .filter(|item| !item.trim().is_empty())
                    .take(QUESTIONS)
                    .map(|item| clip(item.trim(), LINE_LIMIT))
                    .collect(),
                ..ended(outcome, report.summary.trim(), saved_branch)
            }
        };
        let result = match outcome {
            AgentOutcome::Completed(value) => reported(value, PieceOutcome::Completed, None),
            AgentOutcome::CutShort { value, cut_short } => reported(
                value,
                PieceOutcome::CutShort,
                cut_short.saved_branch.clone(),
            ),
            AgentOutcome::Skipped => ended(PieceOutcome::Skipped, "The turn was skipped.", None),
            AgentOutcome::Failed { reason }
            | AgentOutcome::FailedWithReport { reason, .. }
            | AgentOutcome::NotStarted { reason }
            | AgentOutcome::Stopped { reason }
            | AgentOutcome::Abort { reason } => ended(
                PieceOutcome::Failed,
                &format!("The worker failed: {reason}"),
                saved_branch(reason, self.pieces[index].call.as_ref()),
            ),
        };
        let piece = &mut self.pieces[index];
        actions.push(post(
            &piece.worker,
            Post::Result {
                piece: piece.id.clone(),
                outcome: result.outcome,
                summary: result.summary.clone(),
                not_done: result.not_done.clone(),
                saved_branch: result.saved_branch.clone(),
            },
        ));
        piece.result = Some(result);
        piece.unread = true;
        self.wake = true;
    }

    /// Start whatever can start now, or close. Afterwards something runs or the swarm is closed.
    fn go_on(&mut self, actions: &mut Vec<Action>) {
        if self.ending.is_none() {
            self.fill_seats(actions);
            if self.running.is_empty() {
                self.end(
                    SwarmOutcome::Stuck,
                    format!("the swarm used all of its {SESSIONS} sessions without an answer"),
                );
            }
        }
        if let Some((outcome, reason)) = &self.ending
            && self.running.is_empty()
            && !self.closed
        {
            self.closed = true;
            actions.push(post(
                RUNNER,
                Post::Closed {
                    outcome: *outcome,
                    reason: reason.clone(),
                    answer: self.answer.clone(),
                },
            ));
            actions.push(Action::Close(Closed {
                outcome: *outcome,
                reason: reason.clone(),
                result: self.result(*outcome, reason),
            }));
        }
    }

    fn fill_seats(&mut self, actions: &mut Vec<Action>) {
        let seats = self.charter.at_once as usize;
        let coordinating = self
            .running
            .values()
            .any(|seat| matches!(seat, Seat::Coordinator));
        // The last session has to read everything, so it waits until nothing runs.
        let its_turn =
            self.sessions + 1 < SESSIONS || (self.sessions < SESSIONS && self.running.is_empty());
        if self.wake && !coordinating && self.running.len() < seats && its_turn {
            self.wake = false;
            self.rounds += 1;
            self.sessions += 1;
            let role = &self.charter.roles.coordinator;
            let mut request = role.request(
                format!("coordinator #{}", self.rounds),
                brief::coordinator(self),
            );
            request.schema = Some(brief::reply_schema());
            self.reading.clear();
            for (index, piece) in self.pieces.iter_mut().enumerate() {
                if std::mem::take(&mut piece.unread) {
                    self.reading.push(index);
                }
            }
            self.start(request, COORDINATOR.into(), None, actions);
            self.running.insert(self.sessions, Seat::Coordinator);
        }
        for index in 0..self.pieces.len() {
            // The last session is the coordinator's, so that what was found is read.
            if self.running.len() >= seats || self.sessions + 1 >= SESSIONS {
                return;
            }
            if !self.ready(index) {
                continue;
            }
            self.sessions += 1;
            let piece = &self.pieces[index];
            let label = clip(&format!("{} {}", piece.worker, piece.id), 120);
            let mut request = self
                .charter
                .roles
                .worker
                .request(label, brief::worker(self, piece));
            request.schema = Some(brief::report_schema());
            let (worker, id) = (piece.worker.clone(), piece.id.clone());
            let call = self.start(request, worker, Some(id), actions);
            self.pieces[index].call = Some(call);
            self.running.insert(self.sessions, Seat::Worker(index));
        }
    }

    /// Whether a piece can start: its worker is free and every piece it needs has ended. A piece
    /// that failed has ended too; whoever needs it is told.
    fn ready(&self, index: usize) -> bool {
        let piece = &self.pieces[index];
        piece.call.is_none()
            && !self.running.values().any(|seat| {
                matches!(seat, Seat::Worker(other) if self.pieces[*other].worker == piece.worker)
            })
            && self
                .pieces
                .iter()
                .all(|other| other.result.is_some() || !piece.needs.contains(&other.id))
    }

    fn start(
        &self,
        mut request: AgentRequest,
        member: String,
        piece: Option<String>,
        actions: &mut Vec<Action>,
    ) -> CallId {
        request.isolation = Some(Isolation::Worktree);
        request.workflow_path = self.workflow_path.clone();
        request.swarm = Some(Box::new(SwarmTurn {
            swarm: self.number,
            session: self.sessions,
            member: member.clone(),
            piece: piece.clone(),
        }));
        request.call_id = turn_id(&request, self.ended);
        if let Some(piece) = piece {
            actions.push(post(
                RUNNER,
                Post::Started {
                    piece,
                    worker: member,
                    attempt: 1,
                    call: request.call_id.digest.clone(),
                },
            ));
        }
        let call = request.call_id.clone();
        actions.push(Action::Start(Box::new(request)));
        call
    }

    fn end(&mut self, outcome: SwarmOutcome, reason: String) {
        if self.ending.is_none() {
            self.ending = Some((outcome, reason));
        }
    }

    /// Where a piece is, in one word.
    pub(super) fn standing(&self, piece: &Piece) -> &'static str {
        match &piece.result {
            Some(result) => match result.outcome {
                PieceOutcome::Completed => "completed",
                PieceOutcome::CutShort => "cut short at its step limit",
                PieceOutcome::Failed => "failed",
                PieceOutcome::Skipped => "skipped",
            },
            None if piece.call.is_some() => "running",
            None => "waiting",
        }
    }

    fn result(&self, outcome: SwarmOutcome, reason: &str) -> Value {
        let pieces: Vec<Value> = self
            .pieces
            .iter()
            .map(|piece| {
                let result = piece.result.as_ref();
                json!({
                    "piece": piece.id,
                    "worker": piece.worker,
                    "title": piece.title,
                    "outcome": result.map(|r| r.outcome),
                    "summary": result.map(|r| &r.summary),
                    "not_done": result.map(|r| &r.not_done),
                    "saved_branch": result.and_then(|r| r.saved_branch.as_ref()),
                })
            })
            .collect();
        json!({
            "status": outcome,
            "reason": reason,
            "answer": self.answer,
            "plan": self.plan,
            "questions": self.questions,
            "pieces": pieces,
        })
    }
}

fn post(by: &str, post: Post) -> Action {
    Action::Post {
        by: by.into(),
        post,
    }
}

/// The branch a failed worker's uncommitted work was saved to. A reason can end with the worker's
/// own words, so the name counts only when it is the one its call saves to. The rules do not know
/// which run they are in, so they take that part of the name as it stands.
fn saved_branch(reason: &str, call: Option<&CallId>) -> Option<String> {
    let named = saved_branch_in(reason)?;
    own_saved_branch_in(reason, named.split('/').nth(2)?, call?, true)
}

/// A name a model made up, checked: board lines, briefs and labels all repeat it.
fn name(raw: &str, what: &str) -> Result<String, String> {
    let text = raw.trim();
    let fits = (1..=NAME_LIMIT).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if fits {
        Ok(text.to_owned())
    } else {
        Err(format!(
            "\"{}\" cannot be the name of {what}: use 1 to {NAME_LIMIT} letters, digits, dots, hyphens or underscores",
            shorten(raw, NAME_LIMIT)
        ))
    }
}
