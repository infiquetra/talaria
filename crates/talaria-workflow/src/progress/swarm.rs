//! What the board of a run says about its swarms.
//!
//! [`Boards::apply`] takes the board's lines one after another. The same lines give the same state
//! however they arrive, and the first lines alone give the state as it was then. The journal knows
//! what the agents are doing right now; a function that takes a [`RunProgress`] asks it as well.

use super::{AgentNode, AgentState, RunProgress, RunState};
use crate::swarm::{
    Asked, SwarmOutcome, SwarmTurn,
    added::Addition,
    board::{Line, Post},
    charter::{Charter, Route},
    land::{End, Failure, Landed},
    limits::Raise,
    notes::Note,
    route::Move,
    shift::Shift,
    state::{OUT_OF_TURNS, PieceOutcome, Question},
    verdict::Verdict,
    wishes::Stop,
};
use std::collections::HashMap;

/// Every swarm of a run, in the order they opened.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Boards {
    pub swarms: Vec<Board>,
    last: u64,
}

/// One swarm.
#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    pub number: u32,
    /// As it was approved, with what the person has raised and added since.
    pub charter: Option<Charter>,
    /// The coordinator's turns that ended, in order.
    pub rounds: Vec<Round>,
    /// In the order the coordinator handed them out.
    pub pieces: Vec<Piece>,
    pub ended: Option<Ended>,
    /// How the latest landing ended: where the joined work is.
    pub landed: Option<Landed>,
    /// What the verifier said last, while no other work has come since.
    pub verdict: Option<Verdict>,
    /// What each turn of the verifier came to, oldest first.
    pub judged: Vec<Judged>,
    /// What the person told the swarm, oldest first.
    pub notes: Vec<Noted>,
    /// The pieces that the person stopped, and why that changed nothing.
    pub stops: Vec<(Stop, Option<String>)>,
    /// The pieces that the person moved, and why that changed nothing.
    pub shifts: Vec<(Shift, Option<String>)>,
    /// What the person raised, and why that was not taken.
    pub raises: Vec<(Raise, Option<String>)>,
    /// The models that the person added, and why one was not taken. [`Board::charter`] has those
    /// that were.
    pub additions: Vec<(Addition, Option<String>)>,
    /// What the swarm waits for the person to decide.
    pub asked: Option<Asked>,
    /// The call whose end caused the latest line; `None` while only the opening lines exist.
    pub after: Option<String>,
    index: HashMap<String, usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Round {
    /// The coordinator's call.
    pub call: Option<String>,
    pub plan: String,
    /// Every question as it stood after this turn.
    pub questions: Vec<Question>,
    /// Why the turn could not be used.
    pub refused: Option<String>,
    /// How far the swarm got, from a final turn that could not say that the work is done.
    pub answer: Option<String>,
    /// The criteria that the coordinator takes for met, by number from 1.
    pub met: Vec<usize>,
    /// It was told to try something else, because nothing had moved for a while.
    pub replan: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub id: String,
    pub worker: String,
    pub title: String,
    pub why: String,
    /// `goal`, a question's id or a piece.
    pub from: String,
    pub needs: Vec<String>,
    pub brief: String,
    pub done_when: String,
    /// What it may change. One without files investigates.
    pub files: Vec<String>,
    /// The round it was added in, from 1.
    pub round: usize,
    /// The calls it was started as, oldest first.
    pub calls: Vec<String>,
    /// The same calls, with what is known of each try.
    pub tries: Vec<Try>,
    /// Who let it start above the first step of the ladder.
    pub raised: Option<Moved>,
    /// The step that the person gave its next turn, until that begins.
    pub next_step: Option<usize>,
    /// The person stopped it. Its turn may still have to end.
    pub is_stopped: bool,
    /// It was stopped so that something is left of the budget for the final answer, and nobody has
    /// gone on with it yet.
    pub is_cut_off: bool,
    pub report: Option<Report>,
}

/// One try of a piece.
#[derive(Clone, Debug, PartialEq)]
pub struct Try {
    pub call: String,
    /// The step of the ladder that it is on, from 1, and how many there are, if more than one.
    pub step: Option<[usize; 2]>,
    /// How the check failed with its work.
    pub broke: Option<Failure>,
    /// Why the next try has another model.
    pub moved: Option<Moved>,
}

/// Work went on with another model.
#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    pub kind: Move,
    /// `runner`, or `coordinator` with its own words as the reason.
    pub by: String,
    pub from: Route,
    pub to: Route,
    pub reason: String,
}

impl Piece {
    /// The step of the ladder that it is on, if that is not the first.
    pub fn higher_step(&self) -> Option<usize> {
        let [step, _] = self.tries.last()?.step?;
        (step > 1).then_some(step)
    }

    /// How the check failed last with its work.
    pub fn failure(&self) -> Option<&Failure> {
        self.tries.iter().rev().find_map(|one| one.broke.as_ref())
    }
}

/// How a piece ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub outcome: PieceOutcome,
    pub summary: String,
    pub not_done: Vec<String>,
    pub saved_branch: Option<String>,
    /// The commit that its work landed as.
    pub landed: Option<String>,
    /// Why it did not land, what it changed and was not allowed to, and the commit that has it.
    pub not_landed: Option<String>,
    pub outside: Vec<String>,
    /// What it changed besides its own files, because its work needed it.
    pub taken: Vec<String>,
    pub work: Option<String>,
    /// The latest round when it came.
    pub round: usize,
}

/// What a turn of the verifier came to.
#[derive(Clone, Debug, PartialEq)]
pub struct Judged {
    /// The call that was its turn.
    pub call: Option<String>,
    pub verdict: Option<Verdict>,
    /// Why there is no verdict.
    pub why: Option<String>,
    /// The latest round when it came.
    pub round: usize,
    /// How many members had work by then.
    pub members: usize,
}

/// A note of the person.
#[derive(Clone, Debug, PartialEq)]
pub struct Noted {
    pub note: Note,
    /// Why nobody can read it.
    pub refused: Option<String>,
    /// Who has read it, in order.
    pub read_by: Vec<String>,
}

/// One worker and the work it was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member<'a> {
    pub name: &'a str,
    /// Its pieces in order, as places in [`Board::pieces`]. There is at least one.
    pub pieces: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ended {
    pub outcome: SwarmOutcome,
    pub reason: String,
    pub answer: String,
}

impl Ended {
    /// It ended because it had used all of its turns.
    pub fn is_out_of_turns(&self) -> bool {
        is_out_of_turns(&self.reason)
    }
}

/// How the work goes on after a swarm that has used all of its turns, with its joined work on
/// `branch`.
pub fn after_the_last_turn(branch: Option<&str>) -> String {
    match branch {
        Some(branch) => format!(
            "Its turns were used up. To go on, check out its branch {branch} and start a new run there, with more turns."
        ),
        None => "Its turns were used up. To go on, start a new run with more turns.".into(),
    }
}

/// Whether a swarm that ended for this reason had used all of its turns.
pub fn is_out_of_turns(reason: &str) -> bool {
    reason.starts_with(OUT_OF_TURNS)
}

/// Where a piece or the coordinator is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Waits for other pieces, for its worker or for a free place.
    Waiting,
    /// Handed out, and the gateway does not have its turn yet.
    Queued,
    Working,
    /// Its agent waits for a person.
    NeedsYou,
    Stopping,
    /// Its worker is done, and its work is being joined and checked.
    Joining,
    Done,
    /// Done, and its work is on the branch of the swarm.
    Joined,
    /// Done, and its work is not on the branch.
    NotJoined,
    /// The check failed with its work, so another try is to come.
    SentBack,
    CutShort,
    Failed,
    Skipped,
    /// The person stopped it.
    StoppedByYou,
    /// Its agent ended and the swarm did not hear of it, as when the budget ran out, or no agent
    /// got its turn. A resume starts that turn again. When the run is over, also whoever was still
    /// at work.
    Stopped,
    /// The swarm ended first.
    NeverStarted,
}

impl Standing {
    /// How much a piece says about what its member does now: most when a person has to act.
    pub fn weight(self) -> u8 {
        match self {
            Self::NeedsYou => 3,
            Self::Working | Self::Queued | Self::Stopping | Self::Joining => 2,
            Self::Waiting | Self::SentBack => 1,
            _ => 0,
        }
    }
}

impl Member<'_> {
    /// Which of its pieces stands for the member now, as a place in [`Member::pieces`]: the one
    /// that says most, and the newest of those. `standings` has every piece of the board.
    pub fn current(&self, standings: &[Standing]) -> usize {
        let places = 0..self.pieces.len();
        let current = places.max_by_key(|&at| (standings[self.pieces[at]].weight(), at));
        current.unwrap_or(0)
    }
}

/// How many pieces there are of each kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub total: usize,
    /// Ended with a report, the ones that were cut short included.
    pub done: usize,
    pub cut_short: usize,
    /// Those of them whose work is not on the branch.
    pub not_joined: usize,
    pub working: usize,
    pub queued: usize,
    pub needs_you: usize,
    pub waiting: usize,
    pub failed: usize,
    pub skipped: usize,
    pub stopped_by_you: usize,
    pub stopped: usize,
    pub never_started: usize,
}

impl Tally {
    /// Whether a piece has yet to come back.
    pub fn is_out(&self) -> bool {
        self.working + self.queued + self.needs_you + self.waiting > 0
    }
}

impl Boards {
    pub fn read<'a>(lines: impl IntoIterator<Item = &'a Line>) -> Self {
        let mut boards = Self::default();
        for line in lines {
            boards.apply(line);
        }
        boards
    }

    /// Take one more line, and tell whether it is new. One of an unknown type is, though it
    /// changes nothing here.
    pub fn apply(&mut self, line: &Line) -> bool {
        if line.n <= self.last {
            return false;
        }
        self.last = line.n;
        if line.post == Post::Unknown {
            return true;
        }
        let at = self.swarms.iter().position(|s| s.number == line.swarm);
        let at = at.unwrap_or_else(|| {
            self.swarms.push(Board::new(line.swarm));
            self.swarms.len() - 1
        });
        self.swarms[at].apply(line);
        true
    }

    pub fn swarm(&self, number: u32) -> Option<&Board> {
        self.swarms.iter().find(|board| board.number == number)
    }
}

/// The lines there were when `round` of swarm `number` was the latest one, that is up to the
/// coordinator's next turn. Round 0 is the time before its first turn ended.
pub fn at_round(lines: &[Line], number: u32, round: usize) -> &[Line] {
    let next = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.swarm == number && matches!(line.post, Post::Planned { .. }))
        .nth(round);
    next.map_or(lines, |(at, _)| &lines[..at])
}

impl Board {
    /// How the work goes on after a swarm that has used all of its turns.
    pub fn after_the_last_turn(&self) -> String {
        let landed = self.landed.as_ref();
        after_the_last_turn(landed.and_then(|landed| landed.branch.as_deref()))
    }

    fn new(number: u32) -> Self {
        Self {
            number,
            charter: None,
            rounds: Vec::new(),
            pieces: Vec::new(),
            ended: None,
            landed: None,
            verdict: None,
            judged: Vec::new(),
            notes: Vec::new(),
            stops: Vec::new(),
            raises: Vec::new(),
            additions: Vec::new(),
            shifts: Vec::new(),
            asked: None,
            after: None,
            index: HashMap::new(),
        }
    }

    fn apply(&mut self, line: &Line) {
        self.after.clone_from(&line.after);
        match &line.post {
            Post::Opened { charter } => self.charter = Some(charter.as_ref().clone()),
            Post::Planned {
                turn: _,
                plan,
                questions,
                refused,
                answer,
                met,
                replan,
            } => self.rounds.push(Round {
                call: line.after.clone(),
                plan: plan.clone(),
                questions: questions.clone(),
                refused: refused.clone(),
                answer: answer.clone(),
                met: met.clone(),
                replan: *replan,
            }),
            Post::Piece {
                piece,
                worker,
                title,
                why,
                from,
                needs,
                brief,
                done_when,
                files,
            } => {
                if self.index.contains_key(piece) {
                    return;
                }
                self.index.insert(piece.clone(), self.pieces.len());
                self.pieces.push(Piece {
                    id: piece.clone(),
                    worker: worker.clone(),
                    title: title.clone(),
                    why: why.clone(),
                    from: from.clone(),
                    needs: needs.clone(),
                    brief: brief.clone(),
                    done_when: done_when.clone(),
                    files: files.clone(),
                    round: self.rounds.len(),
                    calls: Vec::new(),
                    tries: Vec::new(),
                    raised: None,
                    next_step: None,
                    is_stopped: false,
                    is_cut_off: false,
                    report: None,
                });
            }
            Post::Started {
                piece, call, step, ..
            } => {
                if let Some(piece) = self.piece_mut(piece) {
                    piece.calls.push(call.clone());
                    piece.next_step = None;
                    piece.is_cut_off = false;
                    piece.tries.push(Try {
                        call: call.clone(),
                        step: *step,
                        broke: None,
                        moved: None,
                    });
                }
            }
            Post::Result {
                piece,
                outcome,
                summary,
                not_done,
                saved_branch,
                outside,
                taken,
                landed,
                not_landed,
                work,
            } => {
                let round = self.rounds.len();
                if let Some(piece) = self.piece_mut(piece) {
                    piece.report = Some(Report {
                        outcome: *outcome,
                        summary: summary.clone(),
                        not_done: not_done.clone(),
                        saved_branch: saved_branch.clone(),
                        outside: outside.clone(),
                        taken: taken.clone(),
                        landed: landed.clone(),
                        not_landed: not_landed.clone(),
                        work: work.clone(),
                        round,
                    });
                }
            }
            Post::Landed(landed) => {
                for answer in &landed.pieces {
                    if let End::Broke { failure, .. } = &answer.end
                        && let Some(piece) = self.piece_mut(&answer.piece)
                        && let Some(last) = piece.tries.last_mut()
                    {
                        last.broke = Some(failure.clone());
                    }
                }
                let has_moved = |before: &Landed| before.tip != landed.tip;
                if self.landed.as_ref().is_none_or(has_moved) {
                    self.verdict = None;
                }
                self.landed = Some(landed.as_ref().clone());
            }
            Post::Route {
                kind,
                piece: Some(piece),
                from,
                to,
                reason,
                ..
            } => {
                let moved = Moved {
                    kind: *kind,
                    by: line.by.clone(),
                    from: from.clone(),
                    to: to.clone(),
                    reason: reason.clone(),
                };
                if let Some(piece) = self.piece_mut(piece) {
                    match piece.tries.last_mut() {
                        Some(last) => last.moved = Some(moved),
                        None => piece.raised = Some(moved),
                    }
                }
            }
            Post::Verdict { criteria, why, .. } => {
                self.verdict.clone_from(criteria);
                self.judged.push(Judged {
                    call: line.after.clone(),
                    verdict: criteria.clone(),
                    why: why.clone(),
                    round: self.rounds.len(),
                    members: self.members().len(),
                });
            }
            Post::Note { note, refused } => self.notes.push(Noted {
                note: note.clone(),
                refused: refused.clone(),
                read_by: Vec::new(),
            }),
            Post::Read { notes } => {
                for noted in &mut self.notes {
                    if notes.contains(&noted.note.id) {
                        noted.read_by.push(line.by.clone());
                    }
                }
            }
            Post::Stop { stop, refused } => {
                if let Some(piece) = self.piece_mut(&stop.piece)
                    && refused.is_none()
                {
                    piece.is_stopped = true;
                    if let Some(asked) = &mut self.asked {
                        asked.held.retain(|id| *id != stop.piece);
                    }
                }
                self.stops.push((stop.clone(), refused.clone()));
            }
            Post::Share { pieces, .. } => {
                for id in pieces {
                    if let Some(piece) = self.piece_mut(id) {
                        piece.is_cut_off = true;
                    }
                }
            }
            Post::Shift { shift, refused } => {
                if let (Some(piece), None) = (self.piece_mut(&shift.piece), refused) {
                    piece.next_step = Some(shift.step);
                }
                self.shifts.push((shift.clone(), refused.clone()));
            }
            Post::Raise { raise, refused, .. } => {
                if let (Some(charter), None) = (&mut self.charter, refused) {
                    charter.turns = raise.to.turns.or(charter.turns);
                }
                self.raises.push((raise.clone(), refused.clone()));
            }
            Post::Addition { addition, refused } => {
                if let (Some(charter), None) = (&mut self.charter, refused) {
                    charter.add(addition);
                }
                self.additions.push((addition.clone(), refused.clone()));
            }
            Post::Asked(ask) => self.asked = Some(ask.clone()),
            Post::Answered { .. } | Post::Withdrawn { .. } => self.asked = None,
            Post::Closed {
                outcome,
                reason,
                answer,
            } => {
                self.ended = Some(Ended {
                    outcome: *outcome,
                    reason: reason.clone(),
                    answer: answer.clone(),
                });
            }
            Post::Route { .. } | Post::Outside { .. } | Post::Unknown => {}
        }
    }

    /// The number of a piece in [`Board::pieces`].
    pub fn position(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub fn piece(&self, id: &str) -> Option<&Piece> {
        self.position(id).map(|at| &self.pieces[at])
    }

    /// The workers in the order they joined, that is of their first pieces.
    pub fn members(&self) -> Vec<Member<'_>> {
        let mut members: Vec<Member<'_>> = Vec::new();
        let mut seats = HashMap::new();
        for (at, piece) in self.pieces.iter().enumerate() {
            let seat = *seats.entry(piece.worker.as_str()).or_insert_with(|| {
                members.push(Member {
                    name: &piece.worker,
                    pieces: Vec::new(),
                });
                members.len() - 1
            });
            members[seat].pieces.push(at);
        }
        members
    }

    fn piece_mut(&mut self, id: &str) -> Option<&mut Piece> {
        self.index.get(id).map(|at| &mut self.pieces[*at])
    }

    /// Where `piece` is. Without `agents`, as when looking back, the board alone decides.
    pub fn standing(&self, piece: &Piece, agents: Option<&RunProgress>) -> Standing {
        if let Some(report) = &piece.report {
            return match report.outcome {
                PieceOutcome::Completed if report.landed.is_some() => Standing::Joined,
                PieceOutcome::Completed if report.not_landed.is_some() => Standing::NotJoined,
                PieceOutcome::Completed => Standing::Done,
                PieceOutcome::CutShort => Standing::CutShort,
                PieceOutcome::Failed => Standing::Failed,
                PieceOutcome::Skipped => Standing::Skipped,
                PieceOutcome::Stopped => Standing::StoppedByYou,
            };
        }
        if self.is_held_up(Some(&piece.id), agents) {
            return Standing::Stopped;
        }
        let over = self.over(agents);
        if piece.is_stopped && !over {
            return Standing::Stopping;
        }
        if piece.is_cut_off {
            let call = piece.calls.last();
            let agent = agents.zip(call).and_then(|(a, call)| a.for_call(call, 0));
            // One that was done first is not cut off. Whoever looks back sees it when it had ended.
            match agent.map(|agent| agent.state) {
                Some(AgentState::Done) => {}
                _ if over => return Standing::Stopped,
                Some(state) if !state.terminal() => return Standing::Stopping,
                None if agents.is_some() => return Standing::Stopping,
                _ => return Standing::Waiting,
            }
        }
        let Some(call) = piece.calls.last() else {
            return if over {
                Standing::NeverStarted
            } else {
                Standing::Waiting
            };
        };
        if !over && piece.tries.last().is_some_and(|last| last.broke.is_some()) {
            return Standing::SentBack;
        }
        match agents.map(|agents| (agents.for_call(call, 0), agents.run.state)) {
            // Its result comes when its work has landed.
            Some((Some(agent), RunState::Running))
                if !over
                    && !piece.files.is_empty()
                    && agent_standing(agent, RunState::Running) == Standing::Done =>
            {
                Standing::Joining
            }
            // The runner says when a piece has failed. Until then only a try has: it stopped for its
            // model, and the piece goes on with another one or when that opens again.
            Some((Some(agent), RunState::Running))
                if !over && agent_standing(agent, RunState::Running) == Standing::Failed =>
            {
                Standing::Waiting
            }
            Some((Some(agent), run)) => agent_standing(agent, run),
            _ if over => Standing::Stopped,
            Some((None, _)) => Standing::Queued,
            None => Standing::Working,
        }
    }

    /// Where every piece is, in their order.
    pub fn standings(&self, agents: Option<&RunProgress>) -> Vec<Standing> {
        let pieces = self.pieces.iter();
        pieces.map(|piece| self.standing(piece, agents)).collect()
    }

    /// Where the coordinator is. The board says only that a turn ended, so the journal has to say
    /// that one began.
    pub fn coordinator(&self, agents: Option<&RunProgress>) -> Standing {
        match &self.ended {
            Some(ended) if ended.outcome == SwarmOutcome::Done => return Standing::Done,
            Some(_) => return Standing::Failed,
            None if self.is_held_up(None, agents) => return Standing::Stopped,
            None if self.question(agents).is_some() && !self.over(agents) => {
                return Standing::NeedsYou;
            }
            None => {}
        }
        let latest = agents.and_then(|agents| {
            let agent = self.coordinator_turn(agents)?;
            Some(agent_standing(agent, agents.run.state))
        });
        if let Some(standing) = latest
            && !matches!(
                standing,
                Standing::Done | Standing::CutShort | Standing::Failed | Standing::Skipped
            )
        {
            standing
        } else if self.over(agents) {
            Standing::Stopped
        } else if self.rounds.is_empty() && latest.is_none() {
            Standing::Working
        } else {
            Standing::Waiting
        }
    }

    /// What the swarm waits for the person to decide, with the episode to answer. The board has the
    /// question also when the swarm could not go on for another reason and nobody was asked.
    pub fn question(&self, agents: Option<&RunProgress>) -> Option<(&Asked, u32)> {
        let asked = self.asked.as_ref()?;
        let (key, episode) = agents?.question()?;
        (key == asked.key).then_some((asked, episode))
    }

    /// The agent of the coordinator's latest turn.
    pub fn coordinator_turn<'a>(&self, agents: &'a RunProgress) -> Option<&'a AgentNode> {
        self.latest_turn(agents, SwarmTurn::coordinates)
    }

    /// The agent of the verifier's latest turn.
    pub fn verifier_turn<'a>(&self, agents: &'a RunProgress) -> Option<&'a AgentNode> {
        self.latest_turn(agents, SwarmTurn::judges)
    }

    fn latest_turn<'a>(
        &self,
        agents: &'a RunProgress,
        is_its: impl Fn(&SwarmTurn) -> bool,
    ) -> Option<&'a AgentNode> {
        agents
            .agents
            .iter()
            .filter_map(|agent| Some((agent.swarm.as_deref()?, agent)))
            .filter(|(turn, _)| turn.swarm == self.number && is_its(turn))
            .max_by_key(|(turn, _)| turn.session)
            .map(|(_, agent)| agent)
    }

    pub fn has_verifier(&self) -> bool {
        let charter = self.charter.as_ref();
        charter.is_some_and(|charter| charter.roles.verifier.is_some())
    }

    /// Where the verifier is. [`Standing::Done`] says that it came to its latest word, which is the
    /// last of [`Board::judged`].
    pub fn verifier(&self, agents: Option<&RunProgress>) -> Standing {
        let latest = agents.and_then(|agents| {
            let agent = self.verifier_turn(agents)?;
            Some(agent_standing(agent, agents.run.state))
        });
        match latest {
            Some(standing) if standing.weight() > 0 || standing == Standing::Stopped => standing,
            _ if !self.judged.is_empty() => Standing::Done,
            Some(standing) => standing,
            None if self.over(agents) => Standing::NeverStarted,
            None => Standing::Waiting,
        }
    }

    /// The agent of the verifier, while it is at work.
    pub fn verifier_at_work<'a>(&self, agents: &'a RunProgress) -> Option<&'a AgentNode> {
        let agent = self.verifier_turn(agents);
        agent.filter(|agent| !agent.state.terminal())
    }

    pub fn tally(&self, agents: Option<&RunProgress>) -> Tally {
        let mut tally = Tally::default();
        for piece in &self.pieces {
            let standing = self.standing(piece, agents);
            tally.total += 1;
            tally.cut_short += usize::from(standing == Standing::CutShort);
            tally.not_joined += usize::from(standing == Standing::NotJoined);
            *match standing {
                Standing::Done | Standing::Joined | Standing::NotJoined | Standing::CutShort => {
                    &mut tally.done
                }
                Standing::Working | Standing::Stopping | Standing::Joining => &mut tally.working,
                Standing::Queued => &mut tally.queued,
                Standing::NeedsYou => &mut tally.needs_you,
                Standing::Waiting | Standing::SentBack => &mut tally.waiting,
                Standing::Failed => &mut tally.failed,
                Standing::Skipped => &mut tally.skipped,
                Standing::StoppedByYou => &mut tally.stopped_by_you,
                Standing::Stopped => &mut tally.stopped,
                Standing::NeverStarted => &mut tally.never_started,
            } += 1;
        }
        tally
    }

    fn is_held_up(&self, piece: Option<&str>, agents: Option<&RunProgress>) -> bool {
        agents.is_some_and(|agents| agents.not_started(self.number, piece).is_some())
    }

    /// Nothing more happens in this swarm unless the run is resumed.
    fn over(&self, agents: Option<&RunProgress>) -> bool {
        self.ended.is_some() || agents.is_some_and(|a| a.run.state != RunState::Running)
    }
}

/// What an agent does. Nobody works for a run that is over, though the journal may have heard no
/// more of them.
fn agent_standing(agent: &AgentNode, run: RunState) -> Standing {
    let standing = match agent.state {
        AgentState::Unknown | AgentState::Waiting => Standing::NeedsYou,
        AgentState::Ended => Standing::Stopped,
        _ if agent.stopped => Standing::Stopped,
        AgentState::Queued if agent.is_admitted() => Standing::Working,
        AgentState::Queued => Standing::Queued,
        AgentState::Running => Standing::Working,
        AgentState::Stopping => Standing::Stopping,
        AgentState::Done if agent.cut_short.is_some() => Standing::CutShort,
        AgentState::Done => Standing::Done,
        AgentState::Failed => Standing::Failed,
        AgentState::Skipped => Standing::Skipped,
    };
    match standing {
        Standing::Queued | Standing::Working | Standing::Stopping if run != RunState::Running => {
            Standing::Stopped
        }
        standing => standing,
    }
}
