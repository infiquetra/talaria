//! The rules of a swarm.
//!
//! [`Swarm::update`] takes one delivery, which is how one turn ended, and returns what happens
//! next. It reads no clock, file, catalogue or budget, so the same deliveries always give the
//! same actions: the engine and the board both follow from the journal, and a resume finds
//! every finished turn again.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    Asked, Decision, SwarmOutcome, SwarmTurn,
    board::Post,
    brief::{self, Order, Reply},
    charter::{Charter, Role},
    clip,
    files::{self, Changed, Home, Place, Stand},
    funds::Funds,
    progress::Progress,
    route::{Closures, Move, Next, OPEN_AGAIN, TurnEnd, utc},
    shorten,
};
use crate::{
    engine::{AgentOutcome, AgentRequest, BudgetSnapshot, CallId, Isolation, ask_key, turn_id},
    journal::{AttentionCause, ResolutionSource},
    worktree::{own_saved_branch_in, saved_branch_in},
};

pub(crate) const COORDINATOR: &str = "coordinator";
pub(crate) const RUNNER: &str = "runner";
const YOU: &str = "you";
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
/// Tries of one piece or one round that failed, however often a person has the models tried again.
const MOST_TRIES: usize = 24;
/// Tries that were only given back. A long run with short limits has dozens of them. The number is
/// there for a clock that jumps and a queue that disagrees with it, which must not go on for ever.
const MOST_GIVEN_BACK: usize = 500;
const GIVEN_UP: &str = "The coordinator has given up this piece, because no model was open for it.";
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
    /// There is work in its folder that another piece can go on with.
    pub keeps: bool,
    /// What is changed there that it may not change, and why there can be more.
    pub outside: Vec<String>,
    /// What others left in doubt there, and nobody who has it is done with.
    pub in_doubt: Vec<String>,
    pub unknown: Option<String>,
    /// The branches with commits that are not joined, because they were not checked out at the end,
    /// and where they are.
    pub elsewhere: BTreeMap<String, String>,
}
impl PieceResult {
    fn new(nth: u32, outcome: PieceOutcome, summary: String) -> Self {
        Self {
            nth,
            outcome,
            summary,
            not_done: Vec::new(),
            saved_branch: None,
            keeps: false,
            outside: Vec::new(),
            in_doubt: Vec::new(),
            unknown: None,
            elsewhere: BTreeMap::new(),
        }
    }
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
    /// Its earlier tries, which another route went on from.
    pub tries: Vec<Try>,
    /// What it may change. One without files investigates.
    pub files: Vec<String>,
    /// The call whose folder it works in, once it has begun to change files.
    pub home: Option<String>,
    /// What it found there, if others had worked there.
    pub found: Option<Stand>,
    /// The files that are in doubt only because of this piece.
    pub doubted: Vec<String>,
    /// The place of the first piece in whose work this one stands, which can be itself.
    pub line: usize,
}

/// A turn that could not go on and whose work the next one takes over.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Try {
    route: usize,
    /// The routes were opened again since, so this one is tried once more.
    over: bool,
    /// The work failed on this route. It did not when the turn was only given back.
    pub failed: bool,
    pub reason: String,
    until_ms: Option<i64>,
    /// Where its commits are, and what it had not committed.
    pub branch: Option<String>,
    pub saved_branch: Option<String>,
}

impl Piece {
    /// The call that its folder was made for.
    fn folder(&self) -> Option<CallId> {
        let mut call = self.call.clone()?;
        if let Some(home) = &self.home {
            call.digest.clone_from(home);
        }
        Some(call)
    }

    fn is_waiting(&self) -> bool {
        self.call.is_none() && self.result.is_none()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Remark {
    /// Nothing in the reply counts. The reason can repeat words of the reply.
    Unusable(String),
    /// It said done while pieces were running, waiting or unread.
    NotDoneYet,
}

/// Why a turn of the coordinator is its final one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Final {
    /// The charter allows no more turns.
    Turns,
    /// What is left of the budget was kept for it.
    Budget,
}

#[derive(Clone, Copy, Debug)]
enum Seat {
    Coordinator,
    Worker(usize),
}

#[derive(Clone, Debug)]
pub struct Swarm {
    number: u32,
    workflow_path: Vec<String>,
    pub(super) charter: Charter,
    /// Who works in which session, and on which route of the role.
    running: BTreeMap<u32, (Seat, usize)>,
    /// Sessions started, and how many of them were the coordinator's. A round that another route
    /// went on with counts once.
    sessions: u32,
    pub(super) rounds: u32,
    /// Sessions that have ended.
    ended: u32,
    /// Those among them that no model worked in. They count as no turn.
    unpaid: u32,
    closures: Closures,
    /// How the turn ended that [`Swarm::update`] is told next.
    end: Option<TurnEnd>,
    /// The route on which new work of the coordinator and of the workers starts.
    current: [usize; 2],
    /// What was in each folder with files when its last turn ended, by the call it was made for.
    ends: BTreeMap<String, Stand>,
    /// The files in each folder that are as somebody left them who may not change them, who did not
    /// finish, or of whom nobody can tell what they did. A piece that has them and is done there
    /// takes them out.
    in_doubt: BTreeMap<String, BTreeSet<String>>,
    /// The coordinator has heard that no model is open, and no worker has worked since.
    heard: bool,
    /// Its current turn may give up the pieces that wait for one.
    offered: bool,
    /// The pieces that its last reply gave up.
    dropped: Vec<usize>,
    /// The earlier tries of the coordinator's current round.
    pub(super) tries: Vec<Try>,
    /// What may still be spent. A swarm that was recorded without it does not know.
    pub(super) funds: Option<Funds>,
    /// The coordinator's current turn is its final one.
    pub(super) last: Option<Final>,
    /// The budget was used up. Nothing starts until it is changed.
    paused: Option<String>,
    /// The budget was changed and no coordinator turn has made use of that yet.
    pub(super) refilled: bool,
    /// The coordinator's current turn was told so.
    told: bool,
    pub(super) progress: Progress,
    /// The coordinator's current turn was told that so many rounds went by without progress.
    pub(super) warned: Option<u32>,
    /// The swarm waits for the person. If only the coordinator has no model, pieces still start.
    asking: Option<Asked>,
    /// It asked last because the coordinator has no model.
    lead_is_shut: bool,
    /// Questions to the person so far.
    asks: u32,
    /// The last turn that could be used was one round too many without progress.
    stalled: bool,
    pub(super) met: Vec<usize>,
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
    pub(super) answer: String,
    ending: Option<(SwarmOutcome, String)>,
    closed: bool,
}

impl Swarm {
    /// Open swarm `number` of a run, called from the workflow at `workflow_path`.
    pub fn open(number: u32, workflow_path: Vec<String>, charter: Charter) -> (Self, Vec<Action>) {
        Self::open_with(number, workflow_path, charter, None)
    }

    /// Open a swarm that knows what it may spend.
    pub fn open_with(
        number: u32,
        workflow_path: Vec<String>,
        charter: Charter,
        left: Option<BudgetSnapshot>,
    ) -> (Self, Vec<Action>) {
        let funds = left.zip(charter.held_back);
        let mut swarm = Self {
            number,
            workflow_path,
            running: BTreeMap::new(),
            sessions: 0,
            rounds: 0,
            ended: 0,
            unpaid: 0,
            closures: Closures::default(),
            end: None,
            current: [0; 2],
            ends: BTreeMap::new(),
            in_doubt: BTreeMap::new(),
            heard: false,
            offered: false,
            dropped: Vec::new(),
            tries: Vec::new(),
            funds: funds.map(|(left, share)| Funds::new(left, share)),
            last: None,
            paused: None,
            refilled: false,
            told: false,
            progress: Progress::new(charter.stall),
            warned: None,
            asking: None,
            lead_is_shut: false,
            asks: 0,
            stalled: false,
            met: Vec::new(),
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

    /// What the budget reads when the turn ended that [`Swarm::update`] is told next.
    pub fn read_budget(&mut self, left: Option<BudgetSnapshot>) {
        if let (Some(funds), Some(left)) = (&mut self.funds, left) {
            funds.read(left);
        }
    }

    /// What else is known of the end of the turn that [`Swarm::update`] is told next.
    pub fn read_end(&mut self, end: Option<TurnEnd>) {
        self.end = end;
    }

    /// Whether a role has more than one route, so that the end of a turn can decide on the next.
    pub fn has_fallbacks(&self) -> bool {
        let roles = &self.charter.roles;
        roles.coordinator.routes().len() > 1 || roles.worker.routes().len() > 1
    }

    /// A call for each route of each role, to ask about. None is ever started.
    pub(crate) fn routes(&self) -> Vec<AgentRequest> {
        self.charter.routes()
    }

    /// Whether a route is closed that only a person can open. A resume tells the swarm with
    /// [`Swarm::resumed`], so that it is tried again.
    pub fn waits_for_a_person(&self) -> bool {
        !self.closed && self.closures.wait_for_a_person()
    }

    /// The run goes on after somebody had time to put things right.
    pub fn resumed(&mut self) -> Vec<Action> {
        let mut actions = Vec::new();
        self.closures.resumed();
        // Whoever resumed the run had time to put it right, so nobody has to answer as well.
        if let Some(ask) = &mut self.asking
            && ask.cause == AttentionCause::NoRoute
            && self
                .closures
                .any_open(self.charter.roles.of(self.lead_is_shut))
        {
            ask.until_ms = Some(0);
        }
        self.go_on(&mut actions);
        actions
    }

    /// How many turns the swarm has had, those that run included.
    pub(super) fn used(&self) -> u32 {
        self.sessions - self.unpaid
    }

    /// How many turns have ended.
    pub(super) fn done(&self) -> u32 {
        self.ended - self.unpaid
    }

    /// Whether the swarm has to be told of this budget with [`Swarm::change_budget`]: another one
    /// was given, or there is room again in the same one. Tokens that a killed turn had streamed
    /// and never settled are not in the journal, so a resume can read less than the end of the run.
    pub fn has_other_budget(&self, left: &BudgetSnapshot) -> bool {
        let Some(funds) = self.funds.as_ref().filter(|_| !self.closed) else {
            return false;
        };
        let has_room = self.paused.is_some() && funds.has_room_again(left);
        funds.differs(left) || has_room
    }

    /// The person gave the run another budget.
    pub fn change_budget(&mut self, left: BudgetSnapshot) -> Vec<Action> {
        let mut actions = Vec::new();
        if let (Some(funds), Some(share)) = (&mut self.funds, self.charter.held_back) {
            funds.change(left, share);
            // Whoever pays for more work wants it to go on.
            self.progress.again();
            // Also if the turn that works now was told of an earlier change.
            (self.refilled, self.told) = (true, false);
            if self.paused.take().is_some() {
                self.wake = true;
            }
            self.go_on(&mut actions);
        }
        actions
    }

    /// Why the swarm can only go on with a larger budget, once nothing runs any more.
    pub fn paused(&self) -> Option<&str> {
        self.paused.as_deref().filter(|_| self.running.is_empty())
    }

    /// What the person has to decide before anything else starts.
    pub fn asking(&self) -> Option<&Asked> {
        self.asking.as_ref().filter(|_| !self.closed)
    }

    /// The person answered, or the run was started to end in such a case.
    pub fn answered(&mut self, answer: Decision, source: ResolutionSource) -> Vec<Action> {
        let mut actions = Vec::new();
        let Some(ask) = self.asking.take() else {
            return actions;
        };
        let by = match source {
            ResolutionSource::Operator => YOU,
            ResolutionSource::Policy | ResolutionSource::Reopened => RUNNER,
        };
        let key = ask.key;
        actions.push(post(by, Post::Answered { key, answer }));
        match answer {
            Decision::Rerun if ask.cause == AttentionCause::NoRoute => {
                match (source, ask.until_ms) {
                    (ResolutionSource::Reopened, Some(until)) => self.closures.passed(until),
                    _ => self.closures.open_all(),
                }
                let waiting = self.pieces.iter_mut().filter(|piece| piece.is_waiting());
                let tries = waiting.flat_map(|piece| &mut piece.tries);
                tries
                    .chain(&mut self.tries)
                    .for_each(|earlier| earlier.over = true);
            }
            Decision::Rerun => self.progress.again(),
            Decision::Fail => {
                let who = match source {
                    ResolutionSource::Operator => "you ended it",
                    _ => "the run was started with --on-unknown fail",
                };
                self.end(SwarmOutcome::Stuck, format!("{}, and {who}", ask.reason));
            }
        }
        self.go_on(&mut actions);
        actions
    }

    /// When a route opens that work waits for, in milliseconds since 1970. Whoever runs the swarm
    /// tells it with [`Swarm::passed`]. What a question waits for is not in it: that is in
    /// [`Asked::until_ms`].
    pub fn opens_at(&self) -> Option<i64> {
        let is_over = self.ending.is_some() || self.paused.is_some() || self.last.is_some();
        let lead_asks = self.asks_for_the_lead();
        if is_over || (self.asking.is_some() && !lead_asks) {
            return None;
        }
        let waits = |seat| matches!(self.next(seat), Next::Soon | Next::Shut);
        let lead = self.wake && !lead_asks && !self.coordinates() && waits(Seat::Coordinator);
        let can_work = self.used() + 1 < self.charter.most_turns()
            && self.funds.as_ref().and_then(Funds::low).is_none();
        let work =
            can_work && (0..self.pieces.len()).any(|at| self.ready(at) && waits(Seat::Worker(at)));
        let roles = [(lead, true), (work, false)].into_iter();
        let waiting = roles.filter(|(waits, _)| *waits);
        waiting
            .filter_map(|(_, lead)| self.closures.opens_at(self.charter.roles.of(lead)))
            .min()
    }

    /// It is this time by now, and work that waited for it can start.
    pub fn passed(&mut self, at_ms: i64) -> Vec<Action> {
        let mut actions = Vec::new();
        self.closures.passed(at_ms);
        self.go_on(&mut actions);
        actions
    }

    /// The question is for a model of the coordinator, so the workers go on.
    fn asks_for_the_lead(&self) -> bool {
        let ask = self.asking.as_ref();
        ask.is_some_and(|ask| ask.cause == AttentionCause::NoRoute) && self.lead_is_shut
    }

    fn coordinates(&self) -> bool {
        let mut seats = self.running.values();
        seats.any(|(seat, _)| matches!(seat, Seat::Coordinator))
    }

    /// What the swarm has so far, in the form in which [`Closed`] gives its end.
    pub fn so_far(&self, reason: &str) -> Value {
        self.result("paused", reason)
    }

    /// One turn ended. A session that is not running changes nothing.
    pub fn update(&mut self, session: u32, outcome: &AgentOutcome) -> Vec<Action> {
        let mut actions = Vec::new();
        let Some((seat, route)) = self.running.remove(&session) else {
            return actions;
        };
        self.ended += 1;
        let end = self.end.take().unwrap_or_default();
        self.unpaid += u32::from(end.unpaid);
        if let Some(used) = &end.outside {
            let (piece, role) = self.whose(seat);
            let used = used.clone();
            actions.push(post(RUNNER, Post::Outside { piece, role, used }));
        }
        let mut gone = None;
        let is_done = matches!(outcome, AgentOutcome::Completed(_));
        let not_looked = || is_done.then(|| Changed::unknown("nobody looked".into()));
        if let Seat::Worker(index) = seat
            && let Some(home) = self.pieces[index].home.clone()
            // One that did not even start has done nothing there.
            && let Some(changed) = end.changed.clone().or_else(not_looked)
        {
            let doubted = files::doubted(&self.pieces, index, &changed, is_done);
            let in_doubt = self.in_doubt.entry(home.clone()).or_default();
            // Each try is compared with what the piece found, so this says what earlier ones left too.
            if doubted.is_some() {
                let mut own = BTreeSet::from_iter(std::mem::take(&mut self.pieces[index].doubted));
                in_doubt.retain(|file| !own.contains(file));
                // An earlier try may have committed something else than what is there now.
                if is_done {
                    let left = |file: &String| {
                        files::shared(std::slice::from_ref(file), &changed.left).is_some()
                    };
                    in_doubt.extend(own.extract_if(.., |file| left(file)));
                }
                let there = files::all_there(&self.pieces, index);
                files::narrow(in_doubt, &there, &changed.files);
                in_doubt.retain(|file| files::is_still_work(&self.pieces, index, &changed, file));
            }
            let doubted = doubted.unwrap_or_else(|| {
                let mut all = files::all_there(&self.pieces, index);
                all.extend(changed.files.iter().cloned());
                all
            });
            let new = doubted
                .into_iter()
                .filter(|file| in_doubt.insert(file.clone()));
            self.pieces[index].doubted.extend(new);
            // What is unknown is in doubt, so the next one can be compared with what is there now. If
            // nobody knows that either, all that differs from an older state is in doubt already.
            if let Some(end) = changed.end {
                self.ends.insert(home.clone(), end);
            }
            gone = changed.gone.then_some(home);
        }
        if !self.falls_back(seat, route, outcome, &end) {
            match seat {
                Seat::Coordinator => self.coordinator_ended(outcome, &mut actions),
                Seat::Worker(index) => self.worker_ended(index, outcome, end, &mut actions),
            }
        }
        // Nobody goes on in a folder that is gone.
        for piece in self.pieces.iter_mut().filter(|_| gone.is_some()) {
            if piece.home != gone {
                continue;
            }
            match &mut piece.result {
                Some(result) => result.keeps = false,
                None => (piece.home, piece.found) = (None, None),
            }
        }
        self.go_on(&mut actions);
        actions
    }

    fn role(&self, seat: Seat) -> &Role {
        match seat {
            Seat::Coordinator => &self.charter.roles.coordinator,
            Seat::Worker(_) => &self.charter.roles.worker,
        }
    }

    fn tries(&self, seat: Seat) -> &[Try] {
        match seat {
            Seat::Coordinator => &self.tries,
            Seat::Worker(index) => &self.pieces[index].tries,
        }
    }

    /// The piece that a worker's turn is for, or the role of the coordinator's.
    fn whose(&self, seat: Seat) -> (Option<String>, Option<String>) {
        match seat {
            Seat::Coordinator => (None, Some(COORDINATOR.into())),
            Seat::Worker(index) => (Some(self.pieces[index].id.clone()), None),
        }
    }

    /// Whether the work of a turn that could not go on is started again on another route. For the
    /// coordinator it is the same round then, and for a worker the same piece.
    fn falls_back(
        &mut self,
        seat: Seat,
        route: usize,
        outcome: &AgentOutcome,
        end: &TurnEnd,
    ) -> bool {
        let routes = self.role(seat).routes().to_vec();
        let Some(on) = routes.get(route) else {
            return false;
        };
        self.closures.now(end.at_ms);
        let (AgentOutcome::Failed { reason } | AgentOutcome::FailedWithReport { reason, .. }) =
            outcome
        else {
            return false;
        };
        let (given_back, failed) = self
            .tries(seat)
            .iter()
            .partition::<Vec<_>, _>(|t| !t.failed);
        let has_room = failed.len() < MOST_TRIES && given_back.len() < MOST_GIVEN_BACK;
        // It is noted also for a role with one route, because the other role may list the same.
        let can_help = self.closures.failed(on, end) && routes.len() > 1;
        if !can_help || self.ending.is_some() || !has_room {
            return false;
        }
        // One that only had to wait has not failed there.
        let failed = !end.given_back;
        let mut tried = self.failed_on(seat);
        let code = end.failure.as_deref().unwrap_or_default();
        tried.extend((failed && self.closures.outlasts(on, code)).then_some(route));
        let next = self.closures.next(&routes, &tried);
        // The last turn is the coordinator's.
        let most = self.charter.most_turns() - u32::from(matches!(seat, Seat::Worker(_)));
        if next == Next::Nowhere || self.used() >= most {
            return false;
        }
        let call = match seat {
            Seat::Coordinator => None,
            Seat::Worker(index) => {
                let folder = self.pieces[index].folder();
                self.pieces[index].call = None;
                folder
            }
        };
        let try_ = Try {
            route,
            over: false,
            failed,
            reason: end.failure.clone().unwrap_or_default(),
            until_ms: end.until_ms,
            branch: end.branch.clone(),
            saved_branch: saved_branch(reason, call.as_ref()),
        };
        match seat {
            Seat::Worker(index) => self.pieces[index].tries.push(try_),
            Seat::Coordinator => {
                self.tries.push(try_);
                self.rounds -= 1;
                self.wake = true;
                (self.last, self.warned) = (None, None);
                self.put_back();
            }
        }
        true
    }

    fn has_others(&self, is_worker: bool) -> bool {
        self.charter.roles.of(!is_worker).len() > 1
    }

    /// Whatever this work failed on may be tried once more.
    fn try_again(&mut self, seat: Seat) {
        let tries = match seat {
            Seat::Coordinator => &mut self.tries,
            Seat::Worker(index) => &mut self.pieces[index].tries,
        };
        tries.iter_mut().for_each(|earlier| earlier.over = true);
    }

    /// The routes that this work has to stay away from, because it failed there.
    fn failed_on(&self, seat: Seat) -> Vec<usize> {
        let routes = self.role(seat).routes();
        let stays =
            |t: &&Try| t.failed && !t.over && self.closures.outlasts(&routes[t.route], &t.reason);
        let failed = self.tries(seat).iter().filter(stays);
        failed.map(|t| t.route).collect()
    }

    /// Where this work starts.
    fn next(&self, seat: Seat) -> Next {
        let routes = self.role(seat).routes();
        self.closures.next(routes, &self.failed_on(seat))
    }

    /// Whether this work cannot start because no route of its role is open.
    fn is_shut(&self, seat: Seat) -> bool {
        self.next(seat) == Next::Shut
    }

    /// Why pieces wait that could start if the workers had a model.
    pub(super) fn no_model(&self) -> Option<String> {
        let waits =
            (0..self.pieces.len()).any(|at| self.ready(at) && self.is_shut(Seat::Worker(at)));
        waits.then(|| self.closures.shut(self.charter.roles.worker.routes()).0)
    }

    /// Ask the person what to do without a model for this role.
    fn ask_for_a_model(&mut self, role: &str, actions: &mut Vec<Action>) {
        self.lead_is_shut = role == COORDINATOR;
        let routes = self.charter.roles.of(self.lead_is_shut);
        let (why, until_ms) = self.closures.shut(routes);
        let mut reason = format!("no model of the {role} is open ({why})");
        if let Some(at) = until_ms.and_then(utc) {
            reason.push_str(&format!("; it goes on by itself at {at}"));
        }
        self.ask(AttentionCause::NoRoute, reason, until_ms, actions);
    }

    /// Nobody has made use of what this coordinator turn read, so the next one reads it in full.
    fn put_back(&mut self) {
        for index in std::mem::take(&mut self.reading) {
            self.pieces[index].unread = true;
        }
    }

    /// The route that work starts on now, with a line on the board if it is another one than
    /// before.
    fn choose(&mut self, seat: Seat, actions: &mut Vec<Action>) -> usize {
        let routes = self.role(seat).routes().to_vec();
        // It waited because all were closed, and what opened is one that it failed on.
        if self.next(seat) == Next::Nowhere {
            self.try_again(seat);
        }
        // Nothing is started that has to wait.
        let route = match self.next(seat) {
            Next::Start(route) => route,
            Next::Soon | Next::Shut | Next::Nowhere => 0,
        };
        let last = self.tries(seat).last().cloned();
        let current = &mut self.current[usize::from(matches!(seat, Seat::Worker(_)))];
        let from = last.as_ref().map_or(*current, |last| last.route);
        // The next piece starts on the first route again, if that one is still open.
        if last.is_none() || matches!(seat, Seat::Coordinator) {
            *current = route;
        }
        if from == route {
            return route;
        }
        let (reason, until_ms) = match &last {
            Some(last) => (last.reason.clone(), last.until_ms),
            None => match self.closures.why(&routes[from]) {
                Some((reason, until)) => (reason.to_owned(), until),
                None => (OPEN_AGAIN.to_owned(), None),
            },
        };
        let (piece, role) = match (seat, last) {
            (Seat::Worker(_), None) => (None, Some("worker".into())),
            _ => self.whose(seat),
        };
        actions.push(post(
            RUNNER,
            Post::Route {
                kind: Move::Sideways,
                piece,
                role,
                from: routes[from].clone(),
                to: routes[route].clone(),
                reason,
                until_ms,
            },
        ));
        route
    }

    fn coordinator_ended(&mut self, outcome: &AgentOutcome, actions: &mut Vec<Action>) {
        self.tries.clear();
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
                self.refilled &= !self.told;
                (None, new)
            }
            Err(why) => {
                self.misses += 1;
                self.wake = true;
                self.put_back();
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
        let last = self.last.take();
        let replan = self.warned.take().is_some();
        match last {
            Some(Final::Turns) => self.end(SwarmOutcome::Stuck, self.out_of_turns()),
            Some(Final::Budget) if self.ending.is_none() => {
                // Paused, unless the budget was raised while this turn worked.
                self.paused = self.funds.as_ref().and_then(Funds::low);
                self.wake = true;
            }
            _ => {}
        }
        let is_over = matches!(self.ending, Some((SwarmOutcome::Done, _)));
        let is_final = last.is_some() && !is_over && refused.is_none();
        let answer = (is_final && !self.answer.is_empty()).then(|| self.answer.clone());
        actions.push(post(
            COORDINATOR,
            Post::Planned {
                turn: self.rounds,
                plan: self.plan.clone(),
                questions: self.questions.clone(),
                refused,
                answer,
                met: self.met.clone(),
                replan,
            },
        ));
        for index in std::mem::take(&mut self.dropped) {
            let piece = &self.pieces[index];
            let given_up = Post::Result {
                elsewhere: Vec::new(),
                piece: piece.id.clone(),
                outcome: PieceOutcome::Skipped,
                summary: GIVEN_UP.into(),
                not_done: Vec::new(),
                saved_branch: None,
                outside: Vec::new(),
                in_doubt: piece
                    .result
                    .as_ref()
                    .map(|result| result.in_doubt.clone())
                    .unwrap_or_default(),
                unknown: None,
            };
            actions.push(post(COORDINATOR, given_up));
        }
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
                    files: piece.files.clone(),
                },
            )
        }));
        // Before a final turn there is nothing to decide: no more work can start anyway.
        let can_work = self.used() + 1 < self.charter.most_turns()
            && self.funds.as_ref().and_then(Funds::low).is_none();
        // Without a model the other question comes first. This one is put off.
        let can_work = can_work && self.no_model().is_none();
        if std::mem::take(&mut self.stalled) && self.ending.is_none() && can_work {
            let rounds = self.progress.limit.unwrap_or_default();
            let reason = format!(
                "the swarm made no progress in {rounds} {}: no question was closed and no criterion was met",
                if rounds == 1 { "round" } else { "rounds" }
            );
            self.ask(AttentionCause::Stalled, reason, None, actions);
        }
    }

    fn ask(
        &mut self,
        cause: AttentionCause,
        reason: String,
        until_ms: Option<i64>,
        actions: &mut Vec<Action>,
    ) {
        // Without a model for the coordinator, pieces with an open one do not wait for the answer.
        let is_held = |at: &usize| {
            let is_shut = || self.is_shut(Seat::Worker(*at));
            self.pieces[*at].is_waiting() && (cause != AttentionCause::NoRoute || is_shut())
        };
        let held = (0..self.pieces.len()).filter(is_held);
        let ask = Asked {
            key: ask_key(&self.workflow_path, self.number, self.asks),
            cause,
            reason,
            until_ms,
            held: held.map(|at| self.pieces[at].id.clone()).collect(),
        };
        self.asks += 1;
        actions.push(post(RUNNER, Post::Asked(ask.clone())));
        self.asking = Some(ask);
    }

    /// Take over a coordinator's reply, all of it or nothing, and return how many pieces it
    /// added. The error is what the coordinator is told in its next brief.
    fn take(&mut self, reply: Reply) -> Result<usize, String> {
        let questions = self.asked(&reply);
        if self.last.is_some() {
            return Ok(self.take_final(&reply, questions));
        }
        let questions = questions?;
        let mut pieces: Vec<Piece> = Vec::new();
        for order in &reply.pieces {
            let piece = self.piece(order, &questions, &pieces)?;
            pieces.push(piece);
        }
        // It may give up pieces only when it was told that they have no model.
        let offered = std::mem::take(&mut self.offered);
        let given_up = |piece: &Piece| {
            offered && piece.is_waiting() && reply.drop.iter().any(|id| id.trim() == piece.id)
        };
        let waits = |piece: &&Piece| piece.is_waiting() && !given_up(piece);
        let waiting = self.pieces.iter().filter(waits).count();
        let most = self.charter.most_turns();
        let left = (most - 1).saturating_sub(self.used()) as usize;
        if !pieces.is_empty() && waiting + pieces.len() > left {
            return Err(format!(
                "you handed out {} pieces, and with {waiting} still waiting only {left} worker {} are left of {most}",
                pieces.len(),
                self.turns()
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
        for index in 0..self.pieces.len() {
            if given_up(&self.pieces[index]) {
                self.dropped.push(index);
                let skipped = PieceOutcome::Skipped;
                let home = self.pieces[index].home.as_ref();
                let in_doubt = home.and_then(|home| self.in_doubt.get(home));
                let given_up = PieceResult {
                    in_doubt: in_doubt.into_iter().flatten().cloned().collect(),
                    ..PieceResult::new(self.ended, skipped, GIVEN_UP.into())
                };
                self.pieces[index].result = Some(given_up);
            }
        }
        self.met = self.met(&reply);
        let is_read = (self.pieces.iter()).map(|piece| piece.result.is_some() && !piece.unread);
        let is_stalled = self.progress.turn(&self.questions, &self.met, is_read, new);
        // One that says done ends as soon as the last work is in. If it goes on instead, the
        // question comes then.
        self.stalled = is_stalled && !reply.done;
        self.pieces.extend(pieces);
        self.remark = (reply.done && busy).then_some(Remark::NotDoneYet);
        if reply.done && !busy {
            self.answer = clip(reply.answer.trim(), ANSWER_LIMIT);
            self.end(SwarmOutcome::Done, "the coordinator gave its answer".into());
        }
        Ok(new)
    }

    /// The criteria that the reply takes for met. A number that names none is passed over, because
    /// a turn costs more than the slip.
    fn met(&self, reply: &Reply) -> Vec<usize> {
        let criteria = 1..=self.charter.criteria.len();
        let numbers = reply.met.iter().filter_map(Value::as_u64);
        let met: BTreeSet<_> = (numbers.filter_map(|number| usize::try_from(number).ok()))
            .filter(|number| criteria.contains(number))
            .collect();
        met.into_iter().collect()
    }

    /// The questions as they stand after this reply.
    fn asked(&self, reply: &Reply) -> Result<Vec<Question>, String> {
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
        Ok(questions)
    }

    /// The final turn always counts: whatever it could not finish is still worth reading. Pieces
    /// it hands out could not start.
    fn take_final(&mut self, reply: &Reply, questions: Result<Vec<Question>, String>) -> usize {
        self.plan = clip(reply.plan.trim(), TEXT_LIMIT);
        // An answer from before the budget was raised is better than none.
        let answered = !reply.answer.trim().is_empty();
        if answered {
            self.answer = clip(reply.answer.trim(), ANSWER_LIMIT);
        }
        self.remark = None;
        self.met = self.met(reply);
        let Ok(questions) = questions else { return 0 };
        self.questions = questions;
        if reply.done && answered && self.questions.iter().all(|q| !q.open) {
            self.end(SwarmOutcome::Done, "the coordinator gave its answer".into());
        }
        0
    }

    /// An older Talaria said sessions. What it recorded has to come out the same again.
    fn turns(&self) -> &'static str {
        self.charter.turns.map_or("sessions", |_| "turns")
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
        // Nobody asked a swarm without files for any, so they are no reason to lose a turn.
        let files = match &self.charter.files {
            Some(rules) => rules.wanted(&id, &order.files)?,
            None => Vec::new(),
        };
        let line = files::line(&id, &files, self.pieces.iter().chain(new))?;
        Ok(Piece {
            files,
            home: None,
            found: None,
            doubted: Vec::new(),
            line: line.unwrap_or(self.pieces.len() + new.len()),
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
            tries: Vec::new(),
            id,
        })
    }

    fn worker_ended(
        &mut self,
        index: usize,
        outcome: &AgentOutcome,
        end: TurnEnd,
        actions: &mut Vec<Action>,
    ) {
        self.heard = false;
        let nth = self.ended;
        let ended = |outcome, summary: &str, saved_branch| PieceResult {
            saved_branch,
            ..PieceResult::new(nth, outcome, clip(summary, TEXT_LIMIT))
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
        let mut result = match outcome {
            AgentOutcome::Completed(value) => {
                reported(value, PieceOutcome::Completed, end.saved_branch)
            }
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
                saved_branch(reason, self.pieces[index].folder().as_ref()),
            ),
        };
        if let Some(files) = &self.charter.files {
            let (left, elsewhere) = match &end.changed {
                Some(changed) => (changed.left.clone(), changed.elsewhere.clone()),
                None => Default::default(),
            };
            files.judge(&self.pieces, index, end.changed, &mut result);
            let piece = &self.pieces[index];
            let home = piece.home.as_ref();
            // Each is named by the piece that left it.
            let there = self.pieces.iter().filter(|other| other.home == piece.home);
            let named = there.filter_map(|other| other.result.as_ref());
            let named: BTreeSet<_> = named.flat_map(|result| &result.elsewhere).collect();
            let new = elsewhere.into_iter();
            let new = new.filter(|(name, tip)| !named.contains(&(name, tip)));
            result.elsewhere = new.collect();
            // What it did to a file in doubt can be on one of these.
            let is_settled = result.outcome == PieceOutcome::Completed
                && result.unknown.is_none()
                && result.elsewhere.is_empty();
            if let Some(in_doubt) = home.and_then(|home| self.in_doubt.get_mut(home)) {
                if is_settled {
                    files::settle(in_doubt, &piece.files, &left);
                }
                // What it left like that itself is said in other words.
                let is_said = |file: &&String| {
                    let is_unknown = result.unknown.is_some() && piece.doubted.contains(file);
                    result.outside.contains(file) || is_unknown
                };
                let others = in_doubt.iter().filter(|file| !is_said(file));
                result.in_doubt = others.cloned().collect();
            }
        }
        self.settle(index, result, None, actions);
    }

    /// The piece has this result, said by its worker unless somebody else is named.
    fn settle(
        &mut self,
        index: usize,
        mut result: PieceResult,
        by: Option<&str>,
        actions: &mut Vec<Action>,
    ) {
        let piece = &mut self.pieces[index];
        if result.outcome == PieceOutcome::Failed && result.saved_branch.is_none() {
            let saved = |earlier: &Try| earlier.saved_branch.clone();
            result.saved_branch = piece.tries.iter().rev().find_map(saved);
        }
        actions.push(post(
            by.unwrap_or(&piece.worker),
            Post::Result {
                piece: piece.id.clone(),
                elsewhere: result.elsewhere.keys().cloned().collect(),
                outcome: result.outcome,
                summary: result.summary.clone(),
                not_done: result.not_done.clone(),
                saved_branch: result.saved_branch.clone(),
                outside: result.outside.clone(),
                in_doubt: result.in_doubt.clone(),
                unknown: result.unknown.clone(),
            },
        ));
        piece.result = Some(result);
        piece.unread = true;
        self.wake = true;
    }

    fn out_of_turns(&self) -> String {
        let most = self.charter.most_turns();
        let but = if self.answer.is_empty() {
            "without an answer"
        } else {
            "before the work was done; the answer says how far it got"
        };
        format!("the swarm used all of its {most} {} {but}", self.turns())
    }

    /// Start whatever can start now, or close. Afterwards something runs, or the swarm is closed
    /// or paused.
    fn go_on(&mut self, actions: &mut Vec<Action>) {
        if self.ending.is_none() {
            self.end_what_cannot_start(actions);
            self.fill_seats(actions);
            let stands = |swarm: &Self| {
                swarm.running.is_empty() && swarm.paused.is_none() && swarm.asking.is_none()
            };
            // The coordinator hears it first, also if its own model opens only in a few minutes.
            let hears_soon = self.wake && self.next(Seat::Coordinator) == Next::Soon;
            if stands(self) && !hears_soon && self.no_model().is_some() {
                self.ask_for_a_model("worker", actions);
            }
            if stands(self) && self.opens_at().is_none() {
                self.end(SwarmOutcome::Stuck, self.out_of_turns());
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
                result: self.result(outcome, reason),
            }));
        }
    }

    /// The coordinator was told when it handed them out, unless the files came apart later.
    fn end_what_cannot_start(&mut self, actions: &mut Vec<Action>) {
        for index in 0..self.pieces.len() {
            let piece = &self.pieces[index];
            if !piece.is_waiting() || piece.files.is_empty() {
                continue;
            }
            let Place::Apart(ids) = files::place(&self.pieces, index) else {
                continue;
            };
            let why = files::apart(&piece.id, &piece.files.join(", "), &ids);
            let why = format!("It did not start: {why}.");
            let result = PieceResult::new(self.ended, PieceOutcome::Failed, why);
            self.settle(index, result, Some(RUNNER), actions);
        }
    }

    fn fill_seats(&mut self, actions: &mut Vec<Action>) {
        let seats = self.charter.at_once as usize;
        let most = self.charter.most_turns();
        // A final turn was told that nothing starts beside it, also if the budget was raised since.
        let asks = self.asking.is_some();
        if self.paused.is_some() || self.last.is_some() || (asks && !self.asks_for_the_lead()) {
            return;
        }
        let low = self.funds.as_ref().and_then(Funds::low);
        if low.is_some() {
            if !self.running.is_empty() || asks {
                return;
            }
            self.paused = self.funds.as_ref().and_then(Funds::used_up);
            if self.paused.is_some() {
                return;
            }
            // It says what the swarm found, also if it has nothing new to read.
            self.wake = true;
        }
        // Other work took the turns that a piece needed to go on, so the coordinator is told where
        // it stands.
        let is_left = |piece: &Piece| piece.is_waiting() && !piece.tries.is_empty();
        let no_model = self.no_model().is_some();
        self.wake |= self.running.is_empty()
            && self.used() + 1 == most
            && (no_model || self.pieces.iter().any(is_left));
        // It may know another way before a person is called.
        self.wake |= no_model && !self.heard;
        // The last turn has to read everything, so it waits until nothing runs.
        let its_turn = self.used() + 1 < most || (self.used() < most && self.running.is_empty());
        let its_turn = self.wake && !asks && !self.coordinates() && its_turn;
        let next = self.next(Seat::Coordinator);
        if its_turn && next == Next::Shut {
            self.ask_for_a_model(COORDINATOR, actions);
        } else if its_turn && next != Next::Soon && self.running.len() < seats {
            self.heard |= no_model;
            self.offered = no_model;
            self.wake = false;
            self.rounds += 1;
            self.sessions += 1;
            // A swarm that was recorded without this limit had no final turn of this kind.
            // After the last of the turns no budget helps, so that is the reason to name.
            self.last = (self.charter.turns == Some(self.used()))
                .then_some(Final::Turns)
                .or(low.as_ref().map(|_| Final::Budget));
            self.told = self.refilled;
            let is_there = self.pieces.iter().map(|piece| piece.result.is_some());
            self.warned = (self.progress.warning(is_there)).filter(|_| self.last.is_none());
            let route = self.choose(Seat::Coordinator, actions);
            let label = label(format!("coordinator #{}", self.rounds), &self.tries);
            let role = &self.charter.roles.coordinator;
            let mut request = role.request(route, label, brief::coordinator(self));
            request.schema = Some(brief::reply_schema(
                self.offered,
                self.charter.files.is_some(),
            ));
            self.reading.clear();
            for (index, piece) in self.pieces.iter_mut().enumerate() {
                if std::mem::take(&mut piece.unread) {
                    self.reading.push(index);
                }
            }
            self.start(request, COORDINATOR.into(), None, None, actions);
            let turn = (Seat::Coordinator, route);
            self.running.insert(self.sessions, turn);
        }
        for index in 0..self.pieces.len() {
            // The last turn is the coordinator's, so that what was found is read.
            if low.is_some() || self.running.len() >= seats || self.used() + 1 >= most {
                return;
            }
            let waits =
                |swarm: &Self| matches!(swarm.next(Seat::Worker(index)), Next::Soon | Next::Shut);
            if !self.ready(index) || waits(self) {
                continue;
            }
            self.sessions += 1;
            let route = self.choose(Seat::Worker(index), actions);
            let piece = &self.pieces[index];
            let label = clip(&format!("{} {}", piece.worker, piece.id), 120);
            let label = self::label(label, &piece.tries);
            let role = &self.charter.roles.worker;
            let mut request = role.request(route, label, brief::worker(self, piece));
            request.schema = Some(brief::report_schema());
            let (worker, id) = (piece.worker.clone(), piece.id.clone());
            let try_ = self.pieces[index].tries.len() as u32 + 1;
            let home = self.home(index);
            let own = home.is_some();
            self.pieces[index].found = home.as_ref().and_then(|home| home.from.clone());
            let call = self.start(request, worker, Some((id, try_)), home.clone(), actions);
            let home = home.and_then(|home| home.call);
            self.pieces[index].home = home.or_else(|| own.then(|| call.digest.clone()));
            self.pieces[index].call = Some(call);
            let turn = (Seat::Worker(index), route);
            self.running.insert(self.sessions, turn);
        }
    }

    /// Whether a piece can start: its worker is free and every piece it needs has ended. A piece
    /// that failed has ended too; whoever needs it is told.
    fn ready(&self, index: usize) -> bool {
        let piece = &self.pieces[index];
        piece.is_waiting()
            && !self.running.values().any(|(seat, _)| {
                matches!(seat, Seat::Worker(other) if self.pieces[*other].worker == piece.worker)
            })
            && self
                .pieces
                .iter()
                .all(|other| other.result.is_some() || !piece.needs.contains(&other.id))
            && (piece.files.is_empty()
                || matches!(files::place(&self.pieces, index), Place::In(_)))
    }

    pub(super) fn home_of(&self, piece: &Piece) -> Option<Home> {
        let index = self.pieces.iter().position(|other| other.id == piece.id);
        self.home(index?)
    }

    /// The folder of a piece that may change files.
    fn home(&self, index: usize) -> Option<Home> {
        let has_files = !self.pieces[index].files.is_empty();
        has_files.then(|| match files::place(&self.pieces, index) {
            Place::In(call) => {
                let piece = &self.pieces[index];
                let found = || self.ends.get(call.as_ref()?).cloned();
                let from = match piece.home {
                    Some(_) => piece.found.clone(),
                    None => found(),
                };
                let mut files = piece.files.clone();
                let before = call
                    .iter()
                    .flat_map(|home| files::worked_in(&self.pieces, home));
                files.extend(before.flat_map(|other| other.files.clone()));
                Home { call, from, files }
            }
            Place::Later | Place::Apart(_) => Home::default(),
        })
    }

    fn start(
        &self,
        mut request: AgentRequest,
        member: String,
        piece: Option<(String, u32)>,
        home: Option<Home>,
        actions: &mut Vec<Action>,
    ) -> CallId {
        request.isolation = Some(Isolation::Worktree);
        request.workflow_path = self.workflow_path.clone();
        request.swarm = Some(Box::new(SwarmTurn {
            swarm: self.number,
            session: self.sessions,
            member: member.clone(),
            piece: piece.as_ref().map(|(piece, _)| piece.clone()),
            others: self.has_others(piece.is_some()),
            home,
        }));
        request.call_id = turn_id(&request, self.ended);
        if let Some((piece, attempt)) = piece {
            actions.push(post(
                RUNNER,
                Post::Started {
                    piece,
                    worker: member,
                    attempt,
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

    fn result(&self, status: impl Serialize, reason: &str) -> Value {
        let pieces: Vec<Value> = self
            .pieces
            .iter()
            .map(|piece| {
                let result = piece.result.as_ref();
                let mut said = json!({
                    "piece": piece.id,
                    "worker": piece.worker,
                    "title": piece.title,
                    "outcome": result.map(|r| r.outcome),
                    "summary": result.map(|r| &r.summary),
                    "not_done": result.map(|r| &r.not_done),
                    "saved_branch": result.and_then(|r| r.saved_branch.as_ref()),
                });
                // Only a swarm that changes files has something to say of them.
                if !piece.files.is_empty() {
                    said["files"] = json!(piece.files);
                }
                if let Some(result) = result.filter(|r| !r.outside.is_empty()) {
                    said["outside"] = json!(result.outside);
                }
                if let Some(result) = result.filter(|r| !r.in_doubt.is_empty()) {
                    said["in_doubt"] = json!(result.in_doubt);
                }
                if let Some(result) = result.filter(|r| !r.elsewhere.is_empty()) {
                    said["not_checked_out"] = json!(result.elsewhere.keys().collect::<Vec<_>>());
                }
                if let Some(why) = result.and_then(|r| r.unknown.as_ref()) {
                    said["changes_unknown"] = json!(why);
                }
                said
            })
            .collect();
        json!({
            "status": status,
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

/// What a turn is called. One that goes on after others says so.
fn label(first: String, tries: &[Try]) -> String {
    match tries.len() {
        0 => first,
        tries => format!("{first} (try {})", tries + 1),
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
