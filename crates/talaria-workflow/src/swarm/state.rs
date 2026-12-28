//! The rules of a swarm.
//!
//! [`Swarm::update`] takes one delivery, which is how one turn ended, and returns what happens
//! next. It reads no clock, file, catalogue or budget, so the same deliveries always give the
//! same actions: the engine and the board both follow from the journal, and a resume finds
//! every finished turn again.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use running_out::{FinalAnswer, NOT_FINISHED};

use super::{
    Asked, Decision, SwarmOutcome, SwarmTurn,
    added::Addition,
    board::Post,
    brief::{self, Order, Reply},
    charter::{Charter, Place, Role, Route, Step, Who},
    clip,
    files::{self, Changed, Home},
    funds::Funds,
    land::{
        Answer, Check, Checked, End, Failure, Kind, Landed, Landing, PASSED_ON_AN_OLD_BUILD, Says,
        Work,
    },
    progress::Progress,
    route::{
        BY_THE_PERSON, CHECK_FAILED, Closures, Move, Next, OPEN_AGAIN, TurnEnd,
        is_the_routes_fault, utc,
    },
    shorten,
    verdict::Verdict,
};
use crate::{
    engine::{AgentOutcome, AgentRequest, BudgetSnapshot, CallId, Isolation, ask_key, turn_id},
    journal::{AttentionCause, ResolutionSource},
    worktree::{own_saved_branch_in, saved_branch_in},
};

mod adding;
mod judging;
mod moving;
mod noting;
mod others;
mod raising;
mod running_out;
mod stopping;

pub(crate) const COORDINATOR: &str = "coordinator";
pub(crate) const VERIFIER: &str = "verifier";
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
/// How often the check may fail with the work of a piece before its coordinator gets it.
const MOST_BROKE: usize = 2;
/// Tries of one piece or one round that failed, however often a person has the models tried again.
const MOST_TRIES: usize = 24;
/// Tries that were only given back. A long run with short limits has dozens of them. The number is
/// there for a clock that jumps and a queue that disagrees with it, which must not go on for ever.
const MOST_GIVEN_BACK: usize = 500;
const GIVEN_UP: &str = "The coordinator has given up this piece, because no model was open for it.";
const GIVEN_UP_TOO: &str =
    "The coordinator has given up this piece, because work that it needs was not joined.";
/// Why the work of a piece that came back did not land after all.
pub(super) const NOT_MENDED: &str =
    "the check passes without it and fails with it, and nobody mended that";
/// Whoever gets the joined work has to know it.
const NOT_CHECKED: &str = "not checked";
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
    /// The person stopped it.
    Stopped,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PieceResult {
    /// How many turns of the swarm had ended with this one.
    pub nth: u32,
    pub outcome: PieceOutcome,
    pub summary: String,
    pub not_done: Vec<String>,
    pub saved_branch: Option<String>,
    /// The commit that its work landed as.
    pub landed: Option<String>,
    /// What it changed and may not change.
    pub outside: Vec<String>,
    /// Why its work did not land, and the commit that has it.
    pub not_landed: Option<String>,
    pub work: Option<String>,
    /// The branch of its folder.
    pub branch: Option<String>,
}
impl PieceResult {
    /// Whether work of a piece that changes files is not in the joined project, or never began.
    fn is_missing(&self) -> bool {
        let is_done = self.outcome == PieceOutcome::Completed;
        self.landed.is_none() && (self.not_landed.is_some() || !is_done)
    }

    fn new(nth: u32, outcome: PieceOutcome, summary: String) -> Self {
        Self {
            nth,
            outcome,
            summary,
            not_done: Vec::new(),
            saved_branch: None,
            landed: None,
            outside: Vec::new(),
            not_landed: None,
            work: None,
            branch: None,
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
    /// The step of the workers' ladder that it is on.
    pub step: usize,
    /// The route that its latest try started on, and the step of that.
    on: Option<Route>,
    on_step: usize,
    /// It has moved up and nobody has started on the new step yet.
    raised: Option<Raised>,
    /// The step that its next turn starts on, because the person moved it.
    moves_to: Option<usize>,
    /// The step of the work with which the check failed last.
    broke_on: usize,
    /// How often the check had failed with it when it came to this step.
    broke_before: usize,
    /// A model did the work and it ended by itself, for good or bad.
    was_tried: bool,
    /// The person stopped it. It may still have to end.
    is_stopped: bool,
    /// What it may change. One without files investigates.
    pub files: Vec<String>,
    /// Those of them that it was not given.
    pub taken: Vec<String>,
    /// The call whose folder it works in, once it has begun to change files.
    pub home: Option<String>,
    /// Where it began, and what its work is compared with if that is another commit.
    pub start: Option<String>,
    pub base: Option<String>,
    /// How the check failed with its work so far.
    pub broke: Vec<Failure>,
    /// All that its latest work changed.
    changed: Vec<String>,
    /// How many pieces had been joined when its folder was made.
    seen: usize,
    /// Those that were joined beside the work with which the check failed last, by their places.
    missed: std::ops::Range<usize>,
    /// It is done with this result and its work, and that has still to land.
    pub lands: Option<(PieceResult, String)>,
    /// What it did before the check sent it back, in case nobody gets to mend it.
    pub sent_back: Option<(PieceResult, String)>,
}

/// Why a piece is on a higher step than it, or the piece it follows from, was before.
#[derive(Clone, Debug, PartialEq)]
struct Raised {
    kind: Move,
    by: &'static str,
    from: Route,
    reason: String,
}

/// A turn that could not go on and whose work the next one takes over.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Try {
    route: Place,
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

    /// It has this result, and no other one comes after it. What its worker left behind is named
    /// here, whoever ends it.
    fn ends(&mut self, mut result: PieceResult) {
        if let Some((_, work)) = self.sent_back.take()
            && result.landed.is_none()
            && result.work.is_none()
        {
            result.not_landed.get_or_insert(NOT_MENDED.into());
            result.work = Some(work);
        }
        let is_cut_off = matches!(result.outcome, PieceOutcome::Failed | PieceOutcome::Stopped);
        if is_cut_off && result.saved_branch.is_none() {
            let saved = |earlier: &Try| earlier.saved_branch.clone();
            result.saved_branch = self.tries.iter().rev().find_map(saved);
        }
        self.result = Some(result);
    }

    /// The line on the board that says how it ended.
    fn told(&self, by: &str) -> Option<Action> {
        let result = self.result.as_ref()?;
        let told = Post::Result {
            piece: self.id.clone(),
            outcome: result.outcome,
            summary: result.summary.clone(),
            not_done: result.not_done.clone(),
            saved_branch: result.saved_branch.clone(),
            outside: result.outside.clone(),
            taken: self.taken.clone(),
            landed: result.landed.clone(),
            not_landed: result.not_landed.clone(),
            work: result.work.clone(),
        };
        Some(post(by, told))
    }

    /// How it stands when nobody mends what the check sent back.
    fn not_mended(&self) -> Option<PieceResult> {
        let (result, work) = self.sent_back.clone()?;
        Some(PieceResult {
            not_landed: Some(NOT_MENDED.into()),
            work: Some(work),
            ..result
        })
    }

    /// The models of another step did the work with which the check failed last.
    pub fn is_moved(&self) -> bool {
        self.broke_on != self.step
    }

    /// The step that its next turn starts on.
    fn next_step(&self) -> usize {
        self.moves_to.unwrap_or(self.step)
    }

    /// It goes on with this step, on which nobody has failed with it yet.
    fn move_to(&mut self, step: usize, by: &'static str, reason: &str) {
        let kind = if step < self.on_step {
            Move::Down
        } else {
            Move::Up
        };
        let from = self.on.clone().filter(|_| step != self.on_step);
        self.raised = from.map(|from| Raised {
            kind,
            by,
            from,
            reason: reason.into(),
        });
        (self.step, self.moves_to) = (step, None);
        self.broke_before = self.broke.len();
    }

    fn is_waiting(&self) -> bool {
        self.call.is_none() && self.result.is_none() && self.lands.is_none()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Remark {
    /// Nothing in the reply counts. The reason can repeat words of the reply.
    Unusable(String),
    /// It said done while pieces were running, waiting or unread.
    NotDoneYet,
    /// It said done, and the last check failed.
    CheckFailed { command: String, failure: Failure },
    /// It said done, and the verifier did not see every criterion as met.
    NotMet(Verdict),
    /// It said done, and has not read yet what the person told it.
    NoteFirst,
}

/// Why a check ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reason {
    /// Before anybody began.
    Start,
    /// Work was joined. When it failed then and stayed, it had failed without that work too.
    Join,
    /// The coordinator said that the work is done.
    Done,
}

/// Why a turn of the coordinator is its final one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Final {
    /// The charter allows no more turns.
    Turns,
    /// What is left of the budget was kept for it.
    Budget,
}

/// How the reason begins when a swarm ends because of its turns.
pub(crate) const OUT_OF_TURNS: &str = "the swarm used all of";

#[derive(Clone, Copy, Debug)]
enum Seat {
    Coordinator,
    Worker(usize),
    Verifier,
}

#[derive(Clone, Debug)]
pub struct Swarm {
    number: u32,
    workflow_path: Vec<String>,
    pub(super) charter: Charter,
    /// Who works in which session, and on which route of the role.
    running: BTreeMap<u32, (Seat, Place)>,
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
    /// The place of the route on which new work of a step starts, if it is not the first.
    current: BTreeMap<Step, usize>,
    /// The newest joined commit, where every turn starts. A swarm without files has none.
    tip: Option<String>,
    /// The branch that holds it, once something has landed.
    pub(super) branch: Option<String>,
    /// What lands now, and how many landings there were with it.
    landing: Option<Landing>,
    landings: u32,
    /// The latest check on the tip.
    pub(super) checked: Option<Checked>,
    /// Why that one ran.
    pub(super) checked_for: Reason,
    /// How long each check took the first time that it came to an answer.
    usual_ms: BTreeMap<Kind, u64>,
    /// The coordinator gave its answer, and the last check decides. If that turn was a final one, why.
    finishing: Option<Option<Final>>,
    /// After that the verifier decides.
    judging: judging::Judging,
    /// The commit that the swarm began at.
    pub(super) began: Option<String>,
    /// What landed since a check passed that said the work was done.
    pub(super) since: Vec<String>,
    /// The places of all pieces whose work was joined, in that order.
    joined: Vec<usize>,
    /// The coordinator has heard that no model is open, and no worker has worked since.
    heard: bool,
    /// Its current turn may give up pieces that wait.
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
    /// The turns that have to end because only the part for the final one is left.
    cut_off: BTreeSet<u32>,
    final_answer: running_out::FinalAnswer,
    /// The budget was changed and no coordinator turn has made use of that yet.
    pub(super) refilled: bool,
    /// The coordinator's current turn was told so.
    told: bool,
    pub(super) progress: Progress,
    /// The coordinator's current turn was told that so many rounds went by without progress.
    pub(super) warned: Option<u32>,
    /// The swarm waits for the person. If only the coordinator has no model, pieces still start.
    asking: Option<Asked>,
    /// The steps without a model that it asked about last.
    shut: Vec<Step>,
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
    /// What the person told it, oldest first.
    notes: Vec<noting::Taken>,
    /// The ids of the wishes to stop a piece.
    stops: Vec<String>,
    /// The raises that it knows, by their ids.
    raises: Vec<String>,
    /// The moves that it knows, by their ids.
    moves: Vec<String>,
    /// The models that the person wanted to add, and whether the charter has them.
    additions: Vec<(Addition, bool)>,
    /// The ids of the notes that it could not take.
    refused: Vec<String>,
    /// The notes that the coordinator's current turn got.
    reading_notes: Vec<String>,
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
        Self::open_at(number, workflow_path, charter, left, None)
    }

    /// The same for one that changes files, with the commit that it begins at.
    pub fn open_at(
        number: u32,
        workflow_path: Vec<String>,
        charter: Charter,
        left: Option<BudgetSnapshot>,
        tip: Option<String>,
    ) -> (Self, Vec<Action>) {
        let funds = left.zip(charter.held_back);
        let mut swarm = Self {
            number,
            workflow_path,
            began: tip.clone(),
            running: BTreeMap::new(),
            sessions: 0,
            rounds: 0,
            ended: 0,
            unpaid: 0,
            closures: Closures::default(),
            end: None,
            current: BTreeMap::new(),
            tip,
            branch: None,
            landing: None,
            landings: 0,
            checked: None,
            checked_for: Reason::Start,
            usual_ms: BTreeMap::new(),
            finishing: None,
            judging: judging::Judging::default(),
            since: Vec::new(),
            joined: Vec::new(),
            heard: false,
            offered: false,
            dropped: Vec::new(),
            tries: Vec::new(),
            funds: funds.map(|(left, share)| Funds::new(left, share)),
            last: None,
            paused: None,
            cut_off: BTreeSet::new(),
            final_answer: FinalAnswer::Open,
            refilled: false,
            told: false,
            progress: Progress::new(charter.stall),
            warned: None,
            asking: None,
            shut: Vec::new(),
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
            notes: Vec::new(),
            stops: Vec::new(),
            raises: Vec::new(),
            moves: Vec::new(),
            additions: Vec::new(),
            refused: Vec::new(),
            reading_notes: Vec::new(),
            answer: String::new(),
            ending: None,
            closed: false,
            charter,
        };
        let mut actions = vec![post(
            RUNNER,
            Post::Opened {
                charter: Box::new(swarm.charter.clone()),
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

    /// Whether a role has more than one route, so that how a turn ended can decide on what is next.
    pub fn has_fallbacks(&self) -> bool {
        let roles = &self.charter.roles;
        let has_more = |role: &Role| role.places().nth(1).is_some();
        has_more(&roles.coordinator)
            || has_more(&roles.worker)
            || roles.verifier.as_ref().is_some_and(has_more)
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
            && self.closures.any_open(self.charter.roles.on(&self.shut))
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

    /// Whether it may still work, after what was its final turn.
    fn has_turns(&self) -> bool {
        self.used() < self.charter.turns_to_work()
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
            self.final_answer = FinalAnswer::Open;
            if self.paused.take().is_some() {
                self.wake = true;
            }
            self.go_on(&mut actions);
        }
        actions
    }

    /// Why the swarm can only go on with a larger budget, once nothing runs any more.
    pub fn paused(&self) -> Option<&str> {
        self.paused.as_deref().filter(|_| self.is_idle())
    }

    /// Nothing runs and nothing lands.
    fn is_idle(&self) -> bool {
        self.running.is_empty() && self.landing.is_none()
    }

    /// The work that has to land now. Whoever runs the swarm says with [`Swarm::landed`] how it went.
    pub fn landing(&self) -> Option<&Landing> {
        self.landing.as_ref()
    }

    /// The landing has ended. The error says that it is another one than the swarm waits for.
    pub fn landed(&mut self, landed: Landed) -> Result<Vec<Action>, String> {
        let ours = |landing: &mut Landing| {
            let pieces = landing.pieces.iter().map(|work| &work.piece);
            landing.nth == landed.nth && pieces.eq(landed.pieces.iter().map(|end| &end.piece))
        };
        if self.landing.take_if(ours).is_none() {
            return Err(format!("landing {} of swarm {}", landed.nth, self.number));
        }
        let mut actions = vec![post(RUNNER, Post::Landed(Box::new(landed.clone())))];
        // What a check said is about the commit that it ran on.
        self.checked
            .take_if(|_| self.tip.as_ref() != Some(&landed.tip));
        (self.tip, self.branch) = (Some(landed.tip), landed.branch);
        let was_empty = landed.pieces.is_empty();
        for Answer { piece, end, .. } in landed.pieces {
            let index = self.pieces.iter().position(|other| other.id == piece);
            let Some(index) = index else { continue };
            let Some((mut result, work)) = self.pieces[index].lands.take() else {
                continue;
            };
            match end {
                End::Landed { commit } => {
                    self.since.push(piece);
                    self.joined.push(index);
                    result.landed = Some(commit);
                }
                End::NotLanded { why } => {
                    (result.not_landed, result.work) = (Some(why), Some(work));
                }
                End::Broke {
                    commit,
                    base,
                    failure,
                } => {
                    let piece = &mut self.pieces[index];
                    // Its folder has what landed before it, and not what lands behind it.
                    piece.missed = piece.seen..self.joined.len();
                    piece.seen = piece.missed.end;
                    piece.broke.push(failure);
                    piece.broke_on = piece.on_step;
                    let here = piece.broke.len() - piece.broke_before;
                    let is_spent = here.is_multiple_of(MOST_BROKE);
                    let can_rise = piece.step + 1 < self.charter.roles.worker.ladder.len();
                    // A stronger model cannot do either what the piece does not allow.
                    let gives_up = piece.broke.len() > 1 && !result.not_done.is_empty();
                    // It was done before the stop came, and nobody tries it again.
                    let gives_up = gives_up || piece.is_stopped;
                    let moves_to = piece.moves_to;
                    let goes_on = !is_spent || can_rise || moves_to.is_some();
                    if goes_on && !gives_up && self.ending.is_none() {
                        // What the person wants comes before what the check would do.
                        if let Some(step) = moves_to {
                            piece.move_to(step, YOU, BY_THE_PERSON);
                        } else if is_spent {
                            piece.move_to(piece.step + 1, RUNNER, CHECK_FAILED);
                        }
                        // Its worker goes on where its work and that of the others is.
                        (piece.start, piece.base) = (Some(commit), Some(base));
                        (piece.home, piece.call) = (None, None);
                        piece.tries.clear();
                        piece.sent_back = Some((result, work));
                        continue;
                    }
                    let why = format!(
                        "the check passes without it and fails with it, after {} {}",
                        piece.broke.len(),
                        if piece.broke.len() == 1 {
                            "try"
                        } else {
                            "tries"
                        }
                    );
                    (result.not_landed, result.work) = (Some(why), Some(work));
                }
            }
            self.settle(index, result, None, &mut actions);
        }
        if let Some(checked) = landed.check {
            self.take_check(checked, was_empty, &mut actions);
        }
        self.go_on(&mut actions);
        Ok(actions)
    }

    /// What a check said. One without new work is the first of the swarm or the last.
    fn take_check(&mut self, checked: Checked, is_alone: bool, actions: &mut Vec<Action>) {
        if !matches!(checked.says, Says::Nothing { .. }) {
            self.usual_ms.entry(checked.kind).or_insert(checked.took_ms);
        }
        let command = self.command(checked.kind).unwrap_or_default();
        let says = checked.says.clone();
        self.checked = Some(checked);
        self.checked_for = match is_alone {
            false => Reason::Join,
            true if self.finishing.is_some() => Reason::Done,
            true => Reason::Start,
        };
        if !is_alone {
            return;
        }
        let Some(last) = self.finishing.take() else {
            // Without an answer that ends the swarm there was one before anybody began.
            if let Says::Nothing { why } = says {
                let why = format!("the check `{command}` {why}. No agent was started");
                self.end(SwarmOutcome::Stuck, why);
            }
            return;
        };
        match says {
            Says::Passed => {
                self.since.clear();
                self.is_done(
                    last,
                    "the coordinator gave its answer, and the check passed",
                );
            }
            Says::Nothing { why } => {
                // The answer waits for what the person decides.
                self.finishing = Some(last);
                let why = format!("the check `{command}` at the end {why}");
                self.ask(AttentionCause::NoAnswer, why, None, actions);
            }
            Says::Failed(_) if last == Some(Final::Turns) && !self.has_turns() => {
                let why = format!(
                    "{}: the check `{command}` failed at the end",
                    self.out_of_turns()
                );
                self.end(SwarmOutcome::Stuck, why);
            }
            Says::Failed(failure) => {
                if last == Some(Final::Budget) {
                    self.paused = self.funds.as_ref().and_then(Funds::low);
                }
                self.remark = Some(Remark::CheckFailed { command, failure });
                self.wake = true;
            }
        }
    }

    pub(super) fn command(&self, kind: Kind) -> Option<String> {
        let checks = self.charter.checks.as_ref()?;
        match kind {
            Kind::Quick => checks.quick.clone(),
            Kind::All => checks.all.clone(),
        }
    }

    /// It passed on the tip, and not only on top of an old build.
    fn has_passed(&self, kind: Kind) -> bool {
        let checked = self.checked.as_ref();
        checked.is_some_and(|checked| {
            checked.kind == kind && checked.is_new && checked.says == Says::Passed
        })
    }

    fn check(&self, kind: Kind) -> Option<Check> {
        Some(Check {
            kind,
            command: self.command(kind)?,
            has_passed: self.has_passed(kind),
            has_answered: self.usual_ms.contains_key(&kind),
            usual_ms: self.usual_ms.get(&kind).copied(),
        })
    }

    /// The coordinator gave its answer. It counts when the last check passes: `all`, or `quick` if
    /// that is the only one and has not passed on this very work already.
    fn finish(&mut self) {
        let last = self.command(Kind::All).map_or(Kind::Quick, |_| Kind::All);
        let is_checked = last == Kind::Quick && self.has_passed(last);
        match self.command(last) {
            Some(_) if !is_checked => self.finishing = Some(self.last),
            _ => self.is_done(self.last, "the coordinator gave its answer"),
        }
    }

    /// Everything that is done lands together, one landing after the other.
    fn land(&mut self) {
        let Some(tip) = self.tip.clone().filter(|_| self.landing.is_none()) else {
            return;
        };
        let work = |piece: &Piece| {
            let (result, all) = piece.lands.as_ref()?;
            let work = Work {
                piece: piece.id.clone(),
                worker: piece.worker.clone(),
                title: piece.title.clone(),
                folder: piece.home.clone()?,
                base: piece.base.clone().or_else(|| piece.start.clone())?,
                files: piece.files.clone(),
                all: all.clone(),
            };
            Some((result.nth, work))
        };
        let mut pieces: Vec<(u32, Work)> = self.pieces.iter().filter_map(work).collect();
        pieces.sort_by_key(|(nth, _)| *nth);
        let check = if !pieces.is_empty() {
            self.check(Kind::Quick)
        } else if self.asking.is_some() {
            None
        } else if self.finishing.is_some() {
            self.check(Kind::All).or_else(|| self.check(Kind::Quick))
        } else if self.landings == 0 {
            // Before anybody is paid: can it run at all, and does it pass?
            self.check(Kind::Quick).or_else(|| self.check(Kind::All))
        } else {
            None
        };
        if pieces.is_empty() && check.is_none() {
            return;
        }
        self.landings += 1;
        self.landing = Some(Landing {
            swarm: self.number,
            nth: self.landings,
            tip,
            branch: self.branch.clone(),
            check,
            held: (self.pieces.iter().filter(|piece| piece.lands.is_none()))
                .filter_map(|piece| piece.sent_back.as_ref().and(piece.start.clone()))
                .collect(),
            pieces: pieces.into_iter().map(|(_, work)| work).collect(),
        });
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
                    .chain(&mut self.judging.tries)
                    .for_each(|earlier| earlier.over = true);
            }
            // The check runs again, or the answer counts without it.
            Decision::Rerun if ask.cause == AttentionCause::NoAnswer => {}
            Decision::Rerun if ask.cause == AttentionCause::NotMet => {
                self.progress.again();
                self.judge_again();
            }
            Decision::Accept if ask.cause == AttentionCause::NotMet => {
                self.accept_the_work(judging::without_hint(&ask.reason));
            }
            Decision::Accept => {
                let why = format!(
                    "the coordinator gave its answer. It was not checked: {}, and you finished without the check",
                    ask.reason
                );
                self.finishing = None;
                self.end(SwarmOutcome::Done, why);
            }
            Decision::Rerun => self.progress.again(),
            Decision::Fail => {
                self.finishing = None;
                self.judging.is_over();
                let who = match source {
                    ResolutionSource::Operator => "you ended it",
                    _ => "the run was started with --on-unknown fail",
                };
                let reason = judging::without_hint(&ask.reason);
                self.end(SwarmOutcome::Stuck, format!("{reason}, and {who}"));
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
        if self.judging.is_open() {
            let is_waiting = self.running.is_empty() && waits(Seat::Verifier);
            let routes = self.routes_for(Seat::Verifier);
            return is_waiting.then(|| self.closures.opens_at(routes)).flatten();
        }
        let can_work = self.used() + 1 < self.charter.turns_to_work()
            && self.funds.as_ref().and_then(Funds::low).is_none();
        let ready = (0..self.pieces.len()).filter(|at| can_work && self.ready(*at));
        let work = ready.map(Seat::Worker).filter(|seat| waits(*seat));
        let waiting = lead.then_some(Seat::Coordinator).into_iter().chain(work);
        waiting
            .filter_map(|seat| self.closures.opens_at(self.routes_for(seat)))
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
        ask.is_some_and(|ask| ask.cause == AttentionCause::NoRoute)
            && self.shut.iter().any(|step| step.who == Who::Coordinator)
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
        if self.was_cut_off(session, seat, outcome) {
            self.puts_off(seat, route, outcome, &end);
        } else if !self.falls_back(seat, route, outcome, &end) {
            match seat {
                Seat::Coordinator => self.coordinator_ended(outcome, &mut actions),
                Seat::Worker(index) => self.worker_ended(index, outcome, end, &mut actions),
                Seat::Verifier => self.verifier_ended(outcome, &mut actions),
            }
        }
        self.go_on(&mut actions);
        actions
    }

    /// The step that this work is on.
    fn step(&self, seat: Seat) -> Step {
        let (who, step) = match seat {
            Seat::Coordinator => (Who::Coordinator, 0),
            Seat::Worker(index) => (Who::Worker, self.pieces[index].step),
            Seat::Verifier => (Who::Verifier, 0),
        };
        Step { who, step }
    }

    /// The step that this work is on, from 1, and how many there are, if there is more than one.
    fn steps(&self, seat: Seat) -> Option<[usize; 2]> {
        let steps = match seat {
            Seat::Coordinator | Seat::Verifier => return None,
            Seat::Worker(_) => self.charter.roles.worker.ladder.len(),
        };
        (steps > 1).then(|| [self.step(seat).step + 1, steps])
    }

    /// The routes that this work can take.
    fn routes_for(&self, seat: Seat) -> &[Route] {
        self.charter.roles.of(self.step(seat))
    }

    fn tries(&self, seat: Seat) -> &[Try] {
        match seat {
            Seat::Coordinator => &self.tries,
            Seat::Worker(index) => &self.pieces[index].tries,
            Seat::Verifier => &self.judging.tries,
        }
    }

    /// The piece that a worker's turn is for, or the role of the coordinator's.
    fn whose(&self, seat: Seat) -> (Option<String>, Option<String>) {
        match seat {
            Seat::Coordinator => (None, Some(COORDINATOR.into())),
            Seat::Worker(index) => (Some(self.pieces[index].id.clone()), None),
            Seat::Verifier => (None, Some(VERIFIER.into())),
        }
    }

    /// Whether the work of a turn that could not go on is started again on another route. For the
    /// coordinator it is the same round then, and for a worker the same piece.
    fn falls_back(
        &mut self,
        seat: Seat,
        route: Place,
        outcome: &AgentOutcome,
        end: &TurnEnd,
    ) -> bool {
        let routes = self.routes_for(seat).to_vec();
        let Some(on) = routes.get(route.at) else {
            return false;
        };
        self.closures.now(end.at_ms);
        // No other model goes on with what the person stopped.
        if let Seat::Worker(index) = seat
            && self.is_ended_by_the_stop(index, outcome)
        {
            return false;
        }
        let (AgentOutcome::Failed { reason } | AgentOutcome::FailedWithReport { reason, .. }) =
            outcome
        else {
            return false;
        };
        let step = self.step(seat).step;
        let moves_to = match seat {
            Seat::Worker(index) => self.pieces[index].moves_to,
            Seat::Coordinator | Seat::Verifier => None,
        };
        let here = self
            .tries(seat)
            .iter()
            .filter(|earlier| earlier.route.step == step && !earlier.is_cut_off());
        let (given_back, failed) = here.partition::<Vec<_>, _>(|t| !t.failed);
        let has_room = failed.len() < MOST_TRIES && given_back.len() < MOST_GIVEN_BACK;
        // It is noted also for a role with one route, because the other role may list the same.
        let can_help = self.closures.failed(on, end) && (routes.len() > 1 || moves_to.is_some());
        // On another step nobody has failed yet.
        let has_room = has_room || moves_to.is_some();
        if !can_help || self.ending.is_some() || !has_room {
            return false;
        }
        // One that only had to wait has not failed there.
        let failed = !end.given_back;
        let mut tried = self.failed_on(seat);
        let code = end.failure.as_deref().unwrap_or_default();
        tried.extend((failed && self.closures.outlasts(on, code)).then_some(route.at));
        let next = self.closures.next(&routes, &tried);
        // The last turn is the coordinator's, and one after it the verifier's.
        let most = match seat {
            Seat::Verifier => self.charter.most_turns(),
            Seat::Coordinator => self.charter.turns_to_work(),
            Seat::Worker(_) => self.charter.turns_to_work() - 1,
        };
        if (next == Next::Nowhere && moves_to.is_none()) || self.used() >= most {
            return false;
        }
        let call = match seat {
            Seat::Coordinator | Seat::Verifier => None,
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
            Seat::Worker(index) => {
                let piece = &mut self.pieces[index];
                piece.tries.push(try_);
                if let Some(step) = piece.moves_to {
                    piece.move_to(step, YOU, BY_THE_PERSON);
                }
            }
            Seat::Verifier => self.judging.is_put_back(try_),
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

    /// Whatever this work failed on may be tried once more.
    fn try_again(&mut self, seat: Seat) {
        let tries = match seat {
            Seat::Coordinator => &mut self.tries,
            Seat::Worker(index) => &mut self.pieces[index].tries,
            Seat::Verifier => &mut self.judging.tries,
        };
        tries.iter_mut().for_each(|earlier| earlier.over = true);
    }

    /// The routes that this work has to stay away from, because it failed there.
    fn failed_on(&self, seat: Seat) -> Vec<usize> {
        let (step, routes) = (self.step(seat).step, self.routes_for(seat));
        let stays = |t: &&Try| {
            let is_here = t.route.step == step;
            is_here && t.failed && !t.over && self.closures.outlasts(&routes[t.route.at], &t.reason)
        };
        let failed = self.tries(seat).iter().filter(stays);
        failed.map(|t| t.route.at).collect()
    }

    /// Where this work starts.
    fn next(&self, seat: Seat) -> Next {
        let routes = self.routes_for(seat);
        self.closures.next(routes, &self.failed_on(seat))
    }

    /// Whether this work cannot start because no route of its role is open.
    fn is_shut(&self, seat: Seat) -> bool {
        self.next(seat) == Next::Shut
    }

    /// Why pieces wait that could start if the workers had a model.
    pub(super) fn no_model(&self) -> Option<String> {
        let steps = self.shut_steps();
        let shut = || self.closures.shut(self.charter.roles.on(&steps)).0;
        (!steps.is_empty()).then(shut)
    }

    /// The steps on which pieces wait that could start if a model of it were open.
    fn shut_steps(&self) -> Vec<Step> {
        let ready = (0..self.pieces.len()).filter(|at| self.ready(*at));
        let shut = ready.map(Seat::Worker).filter(|seat| self.is_shut(*seat));
        let steps: BTreeSet<Step> = shut.map(|seat| self.step(seat)).collect();
        steps.into_iter().collect()
    }

    /// Ask the person what to do without a model for this role.
    fn ask_for_a_model(&mut self, role: &str, actions: &mut Vec<Action>) {
        self.shut = match role {
            COORDINATOR => vec![self.step(Seat::Coordinator)],
            VERIFIER => vec![self.step(Seat::Verifier)],
            _ => self.shut_steps(),
        };
        let (why, until_ms) = self.closures.shut(self.charter.roles.on(&self.shut));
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
        self.takes_notes_back();
    }

    /// The route that work starts on now, with a line on the board if it is another one than
    /// before.
    fn choose(&mut self, seat: Seat, actions: &mut Vec<Action>) -> Place {
        let (step, routes) = (self.step(seat), self.routes_for(seat).to_vec());
        // It waited because all were closed, and what opened is one that it failed on.
        if self.next(seat) == Next::Nowhere {
            self.try_again(seat);
        }
        // Nothing is started that has to wait.
        let route = match self.next(seat) {
            Next::Start(route) => route,
            Next::Soon | Next::Shut | Next::Nowhere => 0,
        };
        let last = self.tries(seat).last();
        let last = last.filter(|last| last.route.step == step.step).cloned();
        let current = self.current.entry(step).or_default();
        let from = last.as_ref().map_or(*current, |last| last.route.at);
        // The next piece starts on the first route again, if that one is still open.
        if last.is_none() || !matches!(seat, Seat::Worker(_)) {
            *current = route;
        }
        let place = Place {
            step: step.step,
            at: route,
        };
        let raised = match seat {
            Seat::Worker(index) => {
                self.pieces[index].on = routes.get(route).cloned();
                self.pieces[index].on_step = step.step;
                self.pieces[index].raised.take()
            }
            Seat::Coordinator | Seat::Verifier => None,
        };
        if let Some(raised) = raised {
            let moved = Post::Route {
                kind: raised.kind,
                piece: self.whose(seat).0,
                role: None,
                from: raised.from,
                to: routes[route].clone(),
                reason: raised.reason,
                until_ms: None,
            };
            actions.push(post(raised.by, moved));
        }
        if from == route {
            return place;
        }
        // One that made room for the final answer did not leave its route for that.
        let (reason, until_ms) = match last.as_ref().filter(|last| !last.is_cut_off()) {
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
        place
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
            // The last check or the verdict decides.
            _ if self.finishing.is_some() || self.judging.is_open() => {}
            Some(Final::Turns) if self.has_turns() => {
                // The person gave it more while this turn worked.
                self.wake = true;
            }
            Some(Final::Turns) => self.end(SwarmOutcome::Stuck, self.out_of_turns()),
            Some(Final::Budget) if self.ending.is_none() => {
                // Paused, unless the budget was raised while this turn worked.
                self.paused = self.funds.as_ref().and_then(Funds::low);
                self.wake = true;
            }
            _ => {}
        }
        let is_over = self.finishing.is_some()
            || self.judging.is_open()
            || matches!(self.ending, Some((SwarmOutcome::Done, _)));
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
            actions.extend(self.pieces[index].told(COORDINATOR));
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
        let can_work = self.used() + 1 < self.charter.turns_to_work()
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
        // It may give up pieces only when it was told that they have no model, or that work is
        // missing which they need.
        let offered = std::mem::take(&mut self.offered);
        let given_up = |piece: &Piece| {
            offered && piece.is_waiting() && reply.drop.iter().any(|id| id.trim() == piece.id)
        };
        let waits = |piece: &&Piece| piece.is_waiting() && !given_up(piece);
        let waiting = self.pieces.iter().filter(waits).count();
        let most = self.charter.turns_to_work();
        let left = (most - 1).saturating_sub(self.used()) as usize;
        if !pieces.is_empty() && waiting + pieces.len() > left {
            return Err(format!(
                "you handed out {} pieces, and with {waiting} still waiting only {left} worker {} are left of {most}",
                pieces.len(),
                self.turns()
            ));
        }
        let busy =
            !self.is_idle() || self.pieces.iter().any(|p| p.unread) || (waiting > 0 && left > 0);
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
                let is_without = self.missing(index).next().is_some();
                let why = if is_without { GIVEN_UP_TOO } else { GIVEN_UP };
                let given_up = PieceResult::new(self.ended, skipped, why.into());
                self.pieces[index].ends(given_up);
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
            self.finish();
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
        self.final_answer = FinalAnswer::Given;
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
            self.finish();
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
        let (step, raised) = self.start_step(&id, from, order.stronger.trim())?;
        // Nobody asked a swarm without files for any, so they are no reason to lose a turn.
        let files = match &self.charter.files {
            Some(rules) => rules.wanted(&id, &order.files)?,
            None => Vec::new(),
        };
        Ok(Piece {
            files,
            taken: Vec::new(),
            home: None,
            start: None,
            base: None,
            broke: Vec::new(),
            changed: Vec::new(),
            seen: 0,
            missed: 0..0,
            lands: None,
            sent_back: None,
            worker: format!("@{worker}"),
            title: clip(order.title.trim(), LINE_LIMIT),
            why: clip(order.why.trim(), TEXT_LIMIT),
            from: from.into(),
            step,
            raised,
            on: None,
            on_step: 0,
            moves_to: None,
            broke_on: 0,
            broke_before: 0,
            was_tried: false,
            is_stopped: false,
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

    /// The step that a new piece starts on. The coordinator can ask for one above that of a piece
    /// that was tried. One that goes on from a piece which the check failed starts where that ended.
    fn start_step(
        &self,
        id: &str,
        from: &str,
        stronger: &str,
    ) -> Result<(usize, Option<Raised>), String> {
        let steps = self.charter.roles.worker.ladder.len();
        // Nobody asked a swarm with one step for this.
        if steps < 2 {
            return Ok((0, None));
        }
        let earlier = self.pieces.iter().find(|piece| piece.id == from);
        if stronger.is_empty() {
            let failed = earlier.filter(|piece| {
                !piece.broke.is_empty() && piece.result.as_ref().is_some_and(|r| r.landed.is_none())
            });
            return Ok((failed.map_or(0, |piece| piece.step), None));
        }
        let refused = |why: String| Err(format!("piece {id} asks for stronger models, {why}"));
        let Some(earlier) = earlier else {
            return refused("but its `from` names no piece that others worked on".into());
        };
        let on = earlier.on.clone();
        let Some(on) = on.filter(|_| earlier.was_tried && earlier.result.is_some()) else {
            return refused(format!(
                "but {from} has no result of its own that shows a need"
            ));
        };
        if earlier.step + 1 >= steps {
            return refused(format!("and {from} already had the strongest ones"));
        }
        let raised = Raised {
            kind: Move::Up,
            by: COORDINATOR,
            from: on,
            reason: clip(stronger, LINE_LIMIT),
        };
        Ok((earlier.step + 1, Some(raised)))
    }

    fn worker_ended(
        &mut self,
        index: usize,
        outcome: &AgentOutcome,
        end: TurnEnd,
        actions: &mut Vec<Action>,
    ) {
        self.heard = false;
        self.pieces[index].was_tried = match outcome {
            AgentOutcome::Completed(_) | AgentOutcome::CutShort { .. } => true,
            AgentOutcome::Failed { .. } | AgentOutcome::FailedWithReport { .. } => {
                !end.unpaid && !is_the_routes_fault(end.failure.as_deref())
            }
            _ => false,
        };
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
            | AgentOutcome::Abort { reason }
                if self.is_ended_by_the_stop(index, outcome) =>
            {
                ended(
                    PieceOutcome::Stopped,
                    &stopping::words(),
                    saved_branch(reason, self.pieces[index].folder().as_ref()),
                )
            }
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
        if let Some(changed) = self.changed(index, outcome, end.changed) {
            if changed.unknown.is_none() {
                // It had its earlier work in its folder.
                self.pieces[index].sent_back = None;
            }
            result.branch = end.branch;
            if let Some(files) = &self.charter.files {
                let others = files.outside(&self.pieces[index].files, &changed.files);
                if files.can_take(&self.pieces, index, &others) {
                    let piece = &mut self.pieces[index];
                    piece.files.extend(others.iter().cloned());
                    piece.taken.extend(others);
                } else {
                    result.outside = others;
                }
            }
            let is_done = result.outcome == PieceOutcome::Completed;
            result.not_landed = match (changed.unknown, &changed.all) {
                (Some(why), _) => Some(format!("nobody knows all that it changed: {why}")),
                (None, _) if changed.files.is_empty() => None,
                _ if !result.outside.is_empty() => {
                    Some("it changed files that it may not change".into())
                }
                _ if !is_done => Some("it is not finished".into()),
                (None, None) => Some("nobody knows which commit has it".into()),
                (None, Some(all)) => {
                    self.pieces[index].changed = changed.files;
                    self.pieces[index].lands = Some((result, all.clone()));
                    return;
                }
            };
            result.work = changed.all.filter(|_| result.not_landed.is_some());
        }
        self.settle(index, result, None, actions);
    }

    /// What a piece changed. `None` for one that changes no files, or whose turn never began.
    fn changed(
        &self,
        index: usize,
        outcome: &AgentOutcome,
        changed: Option<Changed>,
    ) -> Option<Changed> {
        self.pieces[index].home.as_ref()?;
        let has_worked = matches!(
            outcome,
            AgentOutcome::Completed(_) | AgentOutcome::CutShort { .. }
        );
        changed.or_else(|| has_worked.then(|| Changed::unknown("nobody looked".into())))
    }

    /// The piece has this result, said by its worker unless somebody else is named.
    fn settle(
        &mut self,
        index: usize,
        result: PieceResult,
        by: Option<&str>,
        actions: &mut Vec<Action>,
    ) {
        let piece = &mut self.pieces[index];
        piece.ends(result);
        actions.extend(piece.told(by.unwrap_or(&piece.worker)));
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
        let turns = self.turns();
        // The rest is kept for a verdict.
        if self.used() < most && self.charter.roles.verifier.is_some() {
            let used = self.used();
            return format!(
                "{OUT_OF_TURNS} the {turns} that it had for the work, {used} of its {most}, {but}"
            );
        }
        format!("{OUT_OF_TURNS} its {most} {turns} {but}")
    }

    /// Start whatever can start now, or close. Afterwards something runs or lands, or the swarm is
    /// closed or paused.
    fn go_on(&mut self, actions: &mut Vec<Action>) {
        self.land();
        if self.ending.is_none() {
            self.fill_seats(actions);
            let stands =
                |swarm: &Self| swarm.is_idle() && swarm.paused.is_none() && swarm.asking.is_none();
            // The coordinator hears it first, also if its own model opens only in a few minutes.
            let hears_soon = self.wake && self.next(Seat::Coordinator) == Next::Soon;
            if stands(self) && !hears_soon && self.no_model().is_some() {
                self.ask_for_a_model("worker", actions);
            }
            if stands(self) && self.opens_at().is_none() {
                self.end(SwarmOutcome::Stuck, self.out_of_turns());
            }
        }
        if self.ending.is_some() && self.is_idle() && !self.closed {
            for index in 0..self.pieces.len() {
                if let Some(result) = self.pieces[index].not_mended() {
                    self.settle(index, result, None, actions);
                }
            }
        }
        if let Some((outcome, reason)) = &self.ending
            && self.is_idle()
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

    fn fill_seats(&mut self, actions: &mut Vec<Action>) {
        let seats = self.charter.at_once as usize;
        let most = self.charter.turns_to_work();
        // A final turn was told that nothing starts beside it, also if the budget was raised since.
        let asks = self.asking.is_some();
        // Nobody starts before the first check and after the answer.
        let is_checked = |landing: &Landing| landing.pieces.is_empty();
        if self.finishing.is_some() || self.landing.as_ref().is_some_and(is_checked) {
            return;
        }
        if self.judging.is_open() {
            return self.judge(actions);
        }
        if self.paused.is_some() || self.last.is_some() || (asks && !self.asks_for_the_lead()) {
            return;
        }
        let low = self.funds.as_ref().and_then(Funds::low);
        if low.is_some() {
            if !self.is_idle() || asks {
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
        let is_left = |piece: &Piece| {
            piece.is_waiting() && !(piece.tries.is_empty() && piece.broke.is_empty())
        };
        let no_model = self.no_model().is_some();
        self.wake |= self.is_idle()
            && self.used() + 1 == most
            && (no_model || self.pieces.iter().any(is_left));
        // It may know another way before a person is called.
        self.wake |= no_model && !self.heard;
        // The last turn has to read everything, so it waits until nothing runs or lands.
        let its_turn = self.used() + 1 < most || (self.used() < most && self.is_idle());
        let its_turn = self.wake && !asks && !self.coordinates() && its_turn;
        let next = self.next(Seat::Coordinator);
        if its_turn && next == Next::Shut {
            self.ask_for_a_model(COORDINATOR, actions);
        } else if its_turn && next != Next::Soon && self.running.len() < seats {
            self.heard |= no_model;
            self.offered = no_model || !self.left_without().is_empty();
            self.wake = false;
            self.rounds += 1;
            self.sessions += 1;
            // A swarm that was recorded without this limit had no final turn of this kind.
            // After the last of the turns no budget helps, so that is the reason to name.
            self.last = (self.charter.turns.is_some() && self.used() == most)
                .then_some(Final::Turns)
                .or(low.as_ref().map(|_| Final::Budget));
            if self.last.is_some() {
                self.final_answer = FinalAnswer::AskedFor;
            }
            self.told = self.refilled;
            let is_there = self.pieces.iter().map(|piece| piece.result.is_some());
            self.warned = (self.progress.warning(is_there)).filter(|_| self.last.is_none());
            let route = self.choose(Seat::Coordinator, actions);
            let label = label_of(format!("coordinator #{}", self.rounds), self.tries.len());
            let role = &self.charter.roles.coordinator;
            let mut request = role.request(route, label, brief::coordinator(self));
            request.schema = Some(brief::reply_schema(
                self.offered,
                self.charter.files.is_some(),
                self.charter.roles.worker.ladder.len() > 1,
            ));
            self.reading.clear();
            for (index, piece) in self.pieces.iter_mut().enumerate() {
                if std::mem::take(&mut piece.unread) {
                    self.reading.push(index);
                }
            }
            let notes = self.notes_for(COORDINATOR, None);
            self.reading_notes = notes.map(|note| note.id.clone()).collect();
            self.gives_notes(COORDINATOR, None, actions);
            self.start(request, Seat::Coordinator, None, None, actions);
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
            let label = label_of(label, piece.tries.len() + piece.broke.len());
            let role = &self.charter.roles.worker;
            let mut request = role.request(route, label, brief::worker(self, piece));
            request.schema = Some(brief::report_schema());
            let id = piece.id.clone();
            let piece = &self.pieces[index];
            let try_ = (piece.tries.len() + piece.broke.len()) as u32 + 1;
            let home = self.home_of(&self.pieces[index]);
            let is_first = self.pieces[index].home.is_none();
            if home.is_some() && self.pieces[index].start.is_none() {
                self.pieces[index].start.clone_from(&self.tip);
                self.pieces[index].seen = self.joined.len();
            }
            let is_writer = home.is_some();
            let worker = self.pieces[index].worker.clone();
            self.gives_notes(&worker, Some(&id), actions);
            let call = self.start(
                request,
                Seat::Worker(index),
                Some((id, try_)),
                home,
                actions,
            );
            if is_writer && is_first {
                self.pieces[index].home = Some(call.digest.clone());
            }
            self.pieces[index].call = Some(call);
            let turn = (Seat::Worker(index), route);
            self.running.insert(self.sessions, turn);
        }
    }

    /// Whether a piece can start: its worker is free and every piece it needs has ended. A piece
    /// that failed has ended too; whoever needs it is told. If its work was to be joined and is
    /// not, the coordinator decides first, because it may hand out both together.
    fn ready(&self, index: usize) -> bool {
        let piece = &self.pieces[index];
        let is_heard = |at: usize| {
            !self.pieces[at].unread && !(self.coordinates() && self.reading.contains(&at))
        };
        piece.is_waiting()
            && self.missing(index).all(is_heard)
            && !self.running.values().any(|(seat, _)| {
                matches!(seat, Seat::Worker(other) if self.pieces[*other].worker == piece.worker)
            })
            && self
                .pieces
                .iter()
                .all(|other| other.result.is_some() || !piece.needs.contains(&other.id))
            && files::are_free(&self.pieces, index)
    }

    pub(super) fn tip(&self) -> Option<&String> {
        self.tip.as_ref()
    }

    pub(super) fn judge_tries(&self) -> &[Try] {
        &self.judging.tries
    }

    /// The pieces that this one needs and whose work is not in the joined project.
    fn missing(&self, index: usize) -> impl Iterator<Item = usize> {
        let needs = &self.pieces[index].needs;
        let is_missing = |piece: &Piece| {
            let result = piece.result.as_ref();
            !piece.files.is_empty() && result.is_some_and(PieceResult::is_missing)
        };
        let all = self.pieces.iter().enumerate();
        all.filter(move |(_, piece)| needs.contains(&piece.id) && is_missing(piece))
            .map(|(at, _)| at)
    }

    /// The waiting pieces that need work which is not joined, or need another one of these, when
    /// the coordinator has not heard of it yet. Each comes with what it needs.
    pub(super) fn left_without(&self) -> Vec<(&Piece, Vec<&str>)> {
        let mut found: Vec<(&Piece, Vec<&str>)> = Vec::new();
        for (index, piece) in self.pieces.iter().enumerate() {
            let missing = self.missing(index).filter(|&at| self.pieces[at].unread);
            let mut needs: Vec<&str> = missing.map(|at| self.pieces[at].id.as_str()).collect();
            let others = found.iter().map(|(other, _)| other.id.as_str());
            needs.extend(others.filter(|id| piece.needs.iter().any(|need| need == id)));
            if piece.is_waiting() && !needs.is_empty() {
                found.push((piece, needs));
            }
        }
        found
    }

    pub(super) fn quick(&self) -> Option<&String> {
        self.charter.checks.as_ref()?.quick.as_ref()
    }

    pub(super) fn changes_files(&self) -> bool {
        self.charter.files.is_some()
    }

    /// The folder of a piece that may change files.
    pub(super) fn home_of(&self, piece: &Piece) -> Option<Home> {
        (!piece.files.is_empty()).then(|| Home {
            call: piece.home.clone(),
            base: piece.base.clone(),
            files: piece.files.clone(),
        })
    }

    fn start(
        &self,
        mut request: AgentRequest,
        seat: Seat,
        piece: Option<(String, u32)>,
        home: Option<Home>,
        actions: &mut Vec<Action>,
    ) -> CallId {
        let member = match seat {
            Seat::Coordinator => COORDINATOR.to_owned(),
            Seat::Worker(index) => self.pieces[index].worker.clone(),
            Seat::Verifier => VERIFIER.to_owned(),
        };
        request.isolation = Some(Isolation::Worktree);
        request.workflow_path = self.workflow_path.clone();
        let begun = piece.as_ref().zip(home.as_ref()).and_then(|((id, _), _)| {
            let own = self.pieces.iter().find(|piece| piece.id == *id);
            own?.start.clone()
        });
        request.swarm = Some(Box::new(SwarmTurn {
            swarm: self.number,
            session: self.sessions,
            member: member.clone(),
            piece: piece.as_ref().map(|(piece, _)| piece.clone()),
            others: self.routes_for(seat).len() > 1,
            home,
            start: begun.or_else(|| self.tip.clone()),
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
                    step: self.steps(seat),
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
                PieceOutcome::Stopped => "stopped by the person",
            },
            None if piece.is_stopped => "being stopped by the person",
            None if piece.lands.is_some() => "done, and its work is being joined",
            None if piece.call.is_some() => "running",
            None if piece.raised.as_ref().is_some_and(|up| up.by == RUNNER) => {
                "waiting: the check failed twice with its work, so stronger models get it"
            }
            None if !piece.broke.is_empty() => {
                "waiting: the check failed with its work, so its worker gets it back"
            }
            None if piece.cut_off().is_some() => match self.last {
                Some(_) => {
                    "not finished: it was stopped so that something is left of the budget for this turn"
                }
                None => "waiting: it was stopped when the budget ran low, and goes on where it was",
            },
            None => "waiting",
        }
    }

    /// What is known of the joined work, in one word or two.
    fn said_by_checks(&self) -> &'static str {
        match self.checked.as_ref().map(|checked| &checked.says) {
            Some(Says::Passed) if self.checked.as_ref().is_some_and(|checked| checked.is_new) => {
                "passed"
            }
            Some(Says::Passed) => PASSED_ON_AN_OLD_BUILD,
            Some(Says::Failed(_)) => "failed",
            None | Some(Says::Nothing { .. }) => NOT_CHECKED,
        }
    }

    fn result(&self, status: impl Serialize, reason: &str) -> Value {
        let pieces: Vec<Value> = self
            .pieces
            .iter()
            .map(|piece| {
                let sent_back = piece.not_mended().filter(|_| piece.result.is_none());
                let result = piece.result.as_ref().or(sent_back.as_ref());
                let mut said = json!({
                    "piece": piece.id,
                    "worker": piece.worker,
                    "title": piece.title,
                    "outcome": result.map(|r| r.outcome),
                    "summary": result.map(|r| &r.summary),
                    "not_done": result.map(|r| &r.not_done),
                    "saved_branch": match result {
                        Some(result) => result.saved_branch.as_ref(),
                        None => piece.cut_off().and_then(|last| last.saved_branch.as_ref()),
                    },
                });
                let steps = self.charter.roles.worker.ladder.len();
                if steps > 1 {
                    said["step"] = json!(piece.step + 1);
                }
                if let Some(last) = piece.cut_off() {
                    said["not_finished"] = json!(NOT_FINISHED);
                    said["branch"] = json!(last.branch);
                }
                // Only a swarm that changes files has something to say of them.
                if !piece.files.is_empty() {
                    said["files"] = json!(piece.files);
                }
                if let Some(result) = result.filter(|r| !r.outside.is_empty()) {
                    said["outside"] = json!(result.outside);
                }
                if !piece.taken.is_empty() {
                    said["taken"] = json!(piece.taken);
                }
                if let Some(result) = result {
                    if let Some(commit) = &result.landed {
                        said["landed"] = json!(commit);
                    }
                    if let Some(why) = &result.not_landed {
                        said["not_landed"] = json!(why);
                        said["work"] = json!(result.work);
                    }
                }
                said
            })
            .collect();
        let mut result = json!({
            "status": status,
            "reason": reason,
            "answer": self.answer,
            "plan": self.plan,
            "questions": self.questions,
            "pieces": pieces,
        });
        if self.charter.files.is_some() {
            result["branch"] = json!(self.branch);
            result["commit"] = json!(self.tip);
            result["checks"] = json!(self.said_by_checks());
        }
        if let Some(verdict) = self.criteria() {
            result["verdict"] = verdict;
        }
        let not_read = self.not_read();
        if !not_read.is_empty() {
            result["notes_not_read"] = json!(not_read);
        }
        let added = self.added_models();
        if !added.is_empty() {
            result["added_models"] = json!(added);
        }
        result
    }
}

fn post(by: &str, post: Post) -> Action {
    Action::Post {
        by: by.into(),
        post,
    }
}

/// What a turn is called. One that goes on after others says so.
fn label_of(first: String, tries: usize) -> String {
    match tries {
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
