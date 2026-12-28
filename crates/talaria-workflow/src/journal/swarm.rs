//! What a journal says about its swarms, and the board that is written from it.
//!
//! A swarm's rules follow from its deliveries, so a resume must hand it the same ones in the
//! same order. Every execution writes the deliveries it replays again, and a kill can leave a
//! later execution shorter than an earlier one. [`SwarmLog`] therefore keeps the longest
//! sequence, and an execution that disagrees with it is an error.
//!
//! What a swarm is asked can hold the answers of the agents that ended before it opened. Those
//! keep their recorded outcome too, or a resume would build another swarm.

use super::{
    replay::{CallHistory, Index},
    run_dir::private_file,
    *,
};
use crate::{
    engine::{
        AgentOutcome, BudgetReadings, BudgetSnapshot, CallId, EngineEvent, OutcomeKind,
        RecordedSwarm, ReplayEntry, RunOutcomeKind, SwarmReplay, Told,
    },
    swarm::{
        SwarmTurn,
        added::Addition,
        board,
        board::{Ledger, Written},
        charter::Charter,
        route::TurnEnd,
        state::Swarm,
        wishes::Wish,
    },
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::File,
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Why a call keeps its outcome for good, so that nobody can have it run again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kept {
    /// It is a turn of a swarm.
    Turn,
    /// It ended before a swarm opened.
    BeforeSwarm,
}
impl Kept {
    pub fn why(self) -> &'static str {
        match self {
            Self::Turn => {
                "a turn of a swarm is not restarted, because the swarm goes on from how each turn ends; its coordinator decides whether the work is tried again"
            }
            Self::BeforeSwarm => {
                "a swarm was opened after this agent ended and may be built on its answer, so the agent keeps its outcome; start a new run to have it tried again"
            }
        }
    }
}

/// Whether the script or a swarm got to see how the call ended. A turn that the budget stopped or
/// that never started runs again on a resume. So does an ordinary call the budget stopped, and
/// the engine opens no new swarm after it in the same execution.
fn had_outcome(kind: &OutcomeKind) -> bool {
    !matches!(
        kind,
        OutcomeKind::Stopped { .. } | OutcomeKind::NotStarted { .. }
    )
}

/// The key of a call whose launch could not be resolved.
pub(super) fn unresolved_key(call: &CallId, reason: &str) -> String {
    let id = serde_json::json!({"v":1,"call":call,"resolver_error":reason});
    sha(canonical(&id).as_bytes())[..32].to_owned()
}

#[derive(Clone, Debug, PartialEq)]
enum Item {
    Opened {
        swarm: u32,
        workflow_path: Vec<String>,
        charter: Box<Charter>,
        budget: BudgetReadings,
        left: Option<BudgetSnapshot>,
        tip: Option<String>,
    },
    Ended {
        call: CallId,
        kind: OutcomeKind,
        left: Option<BudgetSnapshot>,
        end: Option<Box<TurnEnd>>,
    },
    Told {
        swarm: u32,
        told: Told,
    },
}
impl Item {
    /// Whether another execution came to the same. An edited script may read the budget less often.
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Ended { call: a, .. }, Self::Ended { call: b, .. }) => a == b,
            (Self::Told { .. }, Self::Told { .. }) => self == other,
            (
                Self::Opened {
                    swarm: a,
                    workflow_path: path,
                    charter,
                    ..
                },
                Self::Opened {
                    swarm: b,
                    workflow_path,
                    charter: other,
                    ..
                },
            ) => a == b && path == workflow_path && charter == other,
            _ => false,
        }
    }
}

/// One execution of the run.
#[derive(Debug, Default)]
pub(super) struct Execution {
    /// The calls whose outcome the script or a swarm got, in order.
    pub handed: Vec<CallId>,
    /// How many swarms it opened.
    pub swarms: usize,
    /// How many of the outcomes came before the last of them.
    pub fixed: usize,
    /// It left the order that was recorded before it.
    pub diverged: bool,
}

/// The order in which a run with swarms hands out what it recorded.
///
/// A swarm's goal can hold answers in the order they came. So the execution that was the first to
/// open the last swarm fixes the order of everything before that. After it, the latest execution
/// that got as far counts. One that opened fewer swarms was killed early or refused.
pub(super) fn recorded_order(executions: &[Execution]) -> Vec<CallId> {
    let most = executions.iter().map(|e| e.swarms).max();
    let first = executions.iter().find(|e| Some(e.swarms) == most);
    let fixed = first.map_or(&[][..], |e| &e.handed[..e.fixed]);
    let mut latest: Vec<&Execution> = executions.iter().rev().collect();
    latest.sort_by_key(|e| Reverse(e.swarms));
    let rest = latest.into_iter().flat_map(|e| &e.handed);
    let mut known = HashSet::new();
    let calls = fixed.iter().chain(rest);
    calls.filter(|call| known.insert(*call)).cloned().collect()
}

#[derive(Default)]
pub(crate) struct SwarmLog {
    turns: BTreeMap<CallId, SwarmTurn>,
    stopped: BTreeMap<CallId, StopSource>,
    keys: BTreeMap<CallId, String>,
    /// The ordinary calls the script has had an outcome of in the current execution.
    handed: BTreeMap<CallId, OutcomeKind>,
    /// Those it had when a swarm opened, as they were the first time.
    settled: BTreeMap<CallId, OutcomeKind>,
    /// The lines of their answers.
    answers: BTreeSet<u64>,
    /// Every opening and delivery, in order, over the longest execution.
    items: Vec<Item>,
    /// How many of them the current execution has written.
    position: usize,
    /// The models that the person added, with the numbers of their swarms. Every execution says
    /// them again.
    added: Vec<(u32, Addition)>,
}
impl SwarmLog {
    pub fn resumed(&mut self) {
        self.position = 0;
        self.handed.clear();
    }
    /// Whether the run ever opened a swarm.
    pub fn any(&self) -> bool {
        !self.items.is_empty()
    }
    pub fn is_turn(&self, call: &CallId) -> bool {
        self.turns.contains_key(call)
    }
    pub fn kept(&self, call: &CallId) -> Option<Kept> {
        if self.is_turn(call) {
            Some(Kept::Turn)
        } else {
            self.settled.contains_key(call).then_some(Kept::BeforeSwarm)
        }
    }
    pub fn intent(&mut self, call: &CallId, key: &str) {
        if self.is_turn(call) {
            self.keys.insert(call.clone(), key.to_owned());
        }
    }
    pub fn key(&self, call: &CallId) -> Option<&String> {
        self.keys.get(call)
    }
    /// The charter that this swarm goes by now: the one that was approved, and what the person has
    /// added since.
    pub fn charter(&self, number: u32) -> Option<Charter> {
        let opened = self.items.iter().find_map(|item| match item {
            Item::Opened { swarm, charter, .. } if *swarm == number => Some(&**charter),
            _ => None,
        });
        let mut charter = opened?.clone();
        self.additions(number).for_each(|added| charter.add(added));
        Some(charter)
    }
    pub fn additions(&self, number: u32) -> impl Iterator<Item = &Addition> {
        let added = self.added.iter();
        added.filter_map(move |(swarm, added)| (*swarm == number).then_some(added))
    }
    /// What this event adds to the sequence of openings and deliveries.
    fn item(&self, event: &EngineEvent) -> Option<Item> {
        match event {
            EngineEvent::SwarmOpened {
                swarm,
                workflow_path,
                charter,
                budget,
                left,
                tip,
                ..
            } => Some(Item::Opened {
                swarm: *swarm,
                workflow_path: workflow_path.clone(),
                charter: Box::new(charter.clone()),
                budget: budget.clone(),
                left: *left,
                tip: tip.clone(),
            }),
            EngineEvent::SwarmLanded { swarm, landed } => Some(Item::Told {
                swarm: *swarm,
                told: Told::Landed(landed.clone()),
            }),
            EngineEvent::SwarmBudget { swarm, left } => Some(Item::Told {
                swarm: *swarm,
                told: Told::Budget(*left),
            }),
            EngineEvent::SwarmShare {
                swarm, left, turns, ..
            } => Some(Item::Told {
                swarm: *swarm,
                told: Told::Share(*left, turns.clone()),
            }),
            EngineEvent::SwarmLetGo { swarm, .. } => Some(Item::Told {
                swarm: *swarm,
                told: Told::LetGo,
            }),
            EngineEvent::SwarmResumed { swarm } => Some(Item::Told {
                swarm: *swarm,
                told: Told::Resumed,
            }),
            EngineEvent::SwarmTime { swarm, at_ms } => Some(Item::Told {
                swarm: *swarm,
                told: Told::Time(*at_ms),
            }),
            EngineEvent::SwarmAnswered {
                swarm,
                answer,
                source,
            } => Some(Item::Told {
                swarm: *swarm,
                told: Told::Answer(*answer, *source),
            }),
            EngineEvent::SwarmNote { swarm, note } => Some(Item::Told {
                swarm: *swarm,
                told: Told::Wish(Wish::Note(note.clone())),
            }),
            EngineEvent::SwarmStop { swarm, stop, .. } => Some(Item::Told {
                swarm: *swarm,
                told: Told::Wish(Wish::Stop(stop.clone())),
            }),
            EngineEvent::SwarmShift { swarm, shift, .. } => Some(Item::Told {
                swarm: *swarm,
                told: Told::Wish(Wish::Shift(shift.clone())),
            }),
            EngineEvent::SwarmAddition {
                swarm, addition, ..
            } => Some(Item::Told {
                swarm: *swarm,
                told: Told::Wish(Wish::Addition(addition.clone())),
            }),
            EngineEvent::SwarmRaise { swarm, raise, .. } => Some(Item::Told {
                swarm: *swarm,
                told: Told::Wish(Wish::Raise(raise.clone())),
            }),
            EngineEvent::AgentFinished {
                call_id,
                completion_seq: Some(_),
                outcome: kind,
                budget,
                end,
            } if self.is_turn(call_id) && had_outcome(kind) => Some(Item::Ended {
                call: call_id.clone(),
                kind: kind.clone(),
                left: *budget,
                end: end.clone(),
            }),
            _ => None,
        }
    }
    /// Whether the person's wish with this id was taken.
    pub fn has_wish(&self, id: &str) -> bool {
        self.items.iter().any(|item| {
            let Item::Told { told, .. } = item else {
                return false;
            };
            matches!(told, Told::Wish(wish) if wish.id() == id)
        })
    }
    /// The turns that have to end before they are done, and who wants that.
    pub fn stopped(&self) -> &BTreeMap<CallId, StopSource> {
        &self.stopped
    }
    /// Refuse an event that does not follow from what is recorded. This is asked before the line
    /// is written, because a journal that has such a line cannot be opened again.
    pub fn admits(&self, event: &EngineEvent) -> Result<(), JournalError> {
        if let EngineEvent::AgentStarted { request, .. } = event
            && let Some(turn) = &request.swarm
        {
            self.check(turn, &request.call_id)?;
        }
        match (self.item(event), self.items.get(self.position)) {
            (Some(item), Some(known)) if !known.same(&item) => Err(JournalError::Swarm(
                "the order of a swarm's turns no longer matches the recorded run, so the run was ended before that was written; resume with the script that started the run, or start a new run".into(),
            )),
            _ => Ok(()),
        }
    }
    pub fn event(&mut self, event: &EngineEvent, line: u64) -> Result<(), JournalError> {
        match event {
            EngineEvent::AgentStarted { request, .. } => {
                if let Some(turn) = &request.swarm {
                    let turn = turn.as_ref().clone();
                    self.turns.insert(request.call_id.clone(), turn);
                }
            }
            EngineEvent::AgentFinished {
                call_id,
                completion_seq: Some(_),
                outcome: kind,
                ..
            } if !self.is_turn(call_id) && had_outcome(kind) => {
                self.handed.insert(call_id.clone(), kind.clone());
            }
            EngineEvent::SwarmStop {
                call: Some(call), ..
            } => {
                let stopped = self.stopped.entry(call.clone());
                stopped.or_insert(StopSource::Piece);
            }
            EngineEvent::SwarmShare { calls, .. } => {
                for call in calls {
                    let stopped = self.stopped.entry(call.clone());
                    stopped.or_insert(StopSource::Share);
                }
            }
            EngineEvent::SwarmAddition {
                swarm,
                addition,
                is_refused: false,
                ..
            } => note_addition(&mut self.added, *swarm, addition),
            EngineEvent::SwarmLetGo { call, .. } => {
                let stopped = self.stopped.entry(call.clone());
                stopped.or_insert(StopSource::Needless);
            }
            EngineEvent::SwarmOpened { answers, .. } => {
                // Also when it opens again: a script that other agents led to the same goal
                // needs them.
                for (call, kind) in &self.handed {
                    let settled = self.settled.entry(call.clone());
                    settled.or_insert_with(|| kind.clone());
                }
                self.answers.extend(answers);
            }
            _ => {}
        }
        let Some(item) = self.item(event) else {
            return Ok(());
        };
        match self.items.get(self.position) {
            None => self.items.push(item),
            Some(known) if known.same(&item) => {}
            Some(_) => {
                return Err(corrupt(
                    line,
                    "a swarm's turns ended in another order than before",
                ));
            }
        }
        self.position += 1;
        Ok(())
    }
    /// Whether this start is the recorded one, when the journal has one for the same turn.
    fn check(&self, turn: &SwarmTurn, call: &CallId) -> Result<(), JournalError> {
        let recorded = self
            .turns
            .iter()
            .find(|(c, t)| (t.swarm, t.session) == (turn.swarm, turn.session) && *c != call);
        let Some((_, recorded)) = recorded else {
            return Ok(());
        };
        let who = |turn: &SwarmTurn| match &turn.piece {
            Some(piece) => format!("{} for {piece}", turn.member),
            None => turn.member.clone(),
        };
        let (was, now) = (who(recorded), who(turn));
        let differs = if was == now {
            format!(
                "the rules of this Talaria version start {now} on another route or at another point"
            )
        } else {
            format!("it was {was}, and the rules of this Talaria version make it {now}")
        };
        Err(JournalError::Swarm(format!(
            "session {} of swarm {} no longer matches the recorded run: {differs}. Nothing was started or paid for. Resume with the Talaria version that started the run, or start a new run",
            turn.session, turn.swarm,
        )))
    }
}

/// Every execution writes the additions before it again, and one counts once.
fn note_addition(added: &mut Vec<(u32, Addition)>, swarm: u32, addition: &Addition) {
    if !added.iter().any(|(_, known)| known.id == addition.id) {
        added.push((swarm, addition.clone()));
    }
}

impl Index {
    /// How a swarm turn ended, as the journal has it. The reason of a failure comes from the
    /// delivery, which keeps all of it; a value comes from the call's own finish.
    fn swarm_outcome(
        &self,
        dir: &Path,
        call: &CallId,
        kind: &OutcomeKind,
    ) -> Result<AgentOutcome, JournalError> {
        match kind {
            OutcomeKind::Failed { reason } => Ok(AgentOutcome::Failed {
                reason: reason.clone(),
            }),
            OutcomeKind::Skipped => Ok(AgentOutcome::Skipped),
            _ => {
                let line = self
                    .swarms
                    .key(call)
                    .and_then(|key| self.calls.get(key))
                    .and_then(CallHistory::last);
                match line.map(|line| (&line.record, line.seq)) {
                    Some((Record::CallFinished { outcome, .. }, seq)) => {
                        blobs::outcome(dir, outcome, seq)
                    }
                    _ => Err(JournalError::Swarm(format!(
                        "the journal says swarm turn {call} ended and has no result for it"
                    ))),
                }
            }
        }
    }
    /// The journal lines that say that a call ended in this way, with the keys it was tried as. One
    /// whose launch could not be resolved ended without an intent.
    fn ends<'a>(
        &'a self,
        call: &'a CallId,
        kind: &'a OutcomeKind,
    ) -> impl Iterator<Item = (&'a String, u64, &'a CallOutcome)> {
        let tried =
            self.calls
                .iter()
                .filter(move |(key, history)| match (history.intent(), kind) {
                    (Some((id, ..)), _) => id == call,
                    (None, OutcomeKind::Failed { reason }) => **key == unresolved_key(call, reason),
                    (None, _) => false,
                });
        tried.flat_map(move |(key, history)| {
            history.records.iter().filter_map(move |line| {
                let Record::CallFinished { outcome, .. } = &line.record else {
                    return None;
                };
                let same = match (kind, outcome) {
                    (OutcomeKind::Failed { .. }, CallOutcome::Failed { .. })
                    | (OutcomeKind::Failed { .. }, CallOutcome::FailedWithReport { .. })
                    | (OutcomeKind::Skipped, CallOutcome::Skipped) => true,
                    (OutcomeKind::Failed { .. } | OutcomeKind::Skipped, _) => false,
                    (_, outcome) => matches!(outcome, CallOutcome::Completed { .. }),
                };
                same.then_some((key, line.seq, outcome))
            })
        })
    }
    /// The lines of the answers that the script has had in this execution, for the swarm that
    /// opens now. A call can have answers on several routes, and an execution meets one of them.
    pub(super) fn answers(&self) -> Vec<u64> {
        let line = |(call, kind)| {
            let met =
                |(key, line, _): (&String, _, _)| self.encountered.contains(key).then_some(line);
            self.ends(call, kind).filter_map(met).max()
        };
        let mut lines: Vec<u64> = self.swarms.handed.iter().filter_map(line).collect();
        lines.sort_unstable();
        lines
    }
    /// The outcome an ordinary call had when a swarm opened after it, and the key it is known by.
    /// Its route may name another model by now, and the call may have an answer on that one too,
    /// so the opening of the swarm says which one the script had.
    pub(super) fn settled_outcome(
        &self,
        dir: &Path,
        call: &CallId,
    ) -> Result<Option<(String, AgentOutcome)>, JournalError> {
        let Some(kind) = self.swarms.settled.get(call) else {
            return Ok(None);
        };
        let given = self
            .ends(call, kind)
            .find(|(_, line, _)| self.swarms.answers.contains(line));
        let failed = |reason: &String| AgentOutcome::Failed {
            reason: reason.clone(),
        };
        Ok(Some(match (kind, given) {
            // The delivery keeps all of the reason.
            (OutcomeKind::Failed { reason }, Some((key, _, CallOutcome::Failed { .. }))) => {
                (key.clone(), failed(reason))
            }
            (_, Some((key, line, outcome))) => (key.clone(), blobs::outcome(dir, outcome, line)?),
            // Not even its intent could be written.
            (OutcomeKind::Failed { reason }, None) => {
                (unresolved_key(call, reason), failed(reason))
            }
            (_, None) => {
                return Err(JournalError::Swarm(format!(
                    "the journal does not say which answer of agent call {call} a swarm was built on"
                )));
            }
        }))
    }
    /// Whether the latest attempt of this swarm turn has an answer.
    pub(super) fn turn_answered(&self, call: &CallId) -> bool {
        self.swarms
            .key(call)
            .and_then(|key| self.calls.get(key))
            .is_some_and(CallHistory::answered)
    }
    /// What a resumed engine needs to hand every swarm its recorded deliveries again.
    pub(super) fn swarm_replay(&self, dir: &Path) -> Result<SwarmReplay, JournalError> {
        let mut replay = SwarmReplay::default();
        for item in &self.swarms.items {
            match item {
                Item::Opened {
                    workflow_path,
                    charter,
                    budget,
                    left,
                    tip,
                    ..
                } => replay.opened.push(RecordedSwarm {
                    workflow_path: workflow_path.clone(),
                    charter: (**charter).clone(),
                    budget: budget.clone(),
                    left: *left,
                    tip: tip.clone(),
                }),
                Item::Ended {
                    call,
                    kind,
                    left,
                    end,
                } => {
                    replay.delivered.push(ReplayEntry {
                        call_id: call.clone(),
                        outcome: self.swarm_outcome(dir, call, kind)?,
                    });
                    replay.budgets.push(*left);
                    replay.ends.push(end.clone());
                }
                Item::Told { swarm, told } => {
                    let place = replay.delivered.len();
                    replay.told.push((*swarm, place, told.clone()));
                }
            }
        }
        Ok(replay)
    }
    /// The launch this swarm turn was first started with. A turn keeps it, so an edited
    /// staffing table never sends a recorded turn again on another route. One that ended before
    /// it had an answer has none: its route can be the very thing that was put right.
    pub(super) fn swarm_launch(&self, call: &CallId) -> Option<ResolvedLaunch> {
        let history = self.calls.get(self.swarms.key(call)?)?;
        let ended = matches!(history.last()?.record, Record::CallFinished { .. });
        if ended && !history.answered() {
            return None;
        }
        history.intent().map(|(_, launch, _, _)| launch.clone())
    }
    /// Every swarm turn that was started in a folder of its own, and whether it is over. One that
    /// was stopped or that has no answer can run again when the run is resumed, unless the swarm
    /// has gone on without it.
    pub(super) fn swarm_turns(&self) -> BTreeMap<CallId, bool> {
        let heard = |item: &Item| match item {
            Item::Ended { call, .. } => Some(call.clone()),
            _ => None,
        };
        let heard: BTreeSet<CallId> = self.swarms.items.iter().filter_map(heard).collect();
        let over = |history: &CallHistory| {
            let last = history.last().map(|line| &line.record);
            matches!(last, Some(Record::CallFinished { outcome, .. })
                if !matches!(outcome, CallOutcome::Stopped { .. }))
                && history.answered()
        };
        let is_shared = |call: &CallId| {
            let turn = self.swarms.turns.get(call);
            turn.is_some_and(|turn| turn.home.is_some())
        };
        let turns = self.swarms.keys.iter();
        turns
            .filter(|(call, _)| !is_shared(call))
            .map(|(call, key)| {
                let is_over = heard.contains(call) || self.calls.get(key).is_some_and(over);
                (call.clone(), is_over)
            })
            .collect()
    }
}

/// `board.jsonl`, held by the run's one writer.
pub(super) struct Board {
    path: PathBuf,
    ledger: Ledger,
    /// How many items of the log are on the board.
    posted: usize,
    file: Option<File>,
    pub closed: bool,
}
impl Board {
    /// Compute the board from the journal and bring the file in line with it: a torn last line
    /// is cut and missing lines are added. A complete line that differs is an error, and then
    /// nothing was changed.
    pub fn restore(dir: &Path, index: &Index) -> Result<Self, JournalError> {
        let mut board = Self {
            path: dir.join(board::FILE),
            ledger: Ledger::default(),
            posted: 0,
            file: None,
            closed: false,
        };
        let mut lines = Vec::new();
        for item in &index.swarms.items {
            let written = board.fold(dir, index, item)?;
            for (turn, call) in &written.started {
                index.swarms.check(turn, call)?;
            }
            lines.extend(written.bytes);
        }
        if !lines.is_empty() {
            board.repair(&lines)?;
        }
        Ok(board)
    }
    fn fold(&mut self, dir: &Path, index: &Index, item: &Item) -> Result<Written, JournalError> {
        self.posted += 1;
        match item {
            Item::Opened {
                swarm,
                workflow_path,
                charter,
                left,
                tip,
                ..
            } => self.ledger.opened(
                *swarm,
                workflow_path.clone(),
                (**charter).clone(),
                *left,
                tip.clone(),
            ),
            Item::Told { told, .. } => match told {
                Told::Budget(left) => self.ledger.budget(*left),
                Told::Answer(answer, source) => self.ledger.answered(*answer, *source),
                Told::Time(at_ms) => self.ledger.passed(*at_ms),
                Told::Resumed => self.ledger.resumed(),
                Told::Landed(landed) => self.ledger.landed(landed.clone()),
                Told::Share(left, turns) => self.ledger.share(*left, turns),
                Told::LetGo => self.ledger.let_go(),
                Told::Wish(wish) => self.ledger.wished(wish.clone()),
            },
            Item::Ended {
                call,
                kind,
                left,
                end,
            } => {
                let turn = index.swarms.turns.get(call).ok_or_else(|| {
                    JournalError::Swarm(format!("swarm turn {call} never started"))
                })?;
                let outcome = index.swarm_outcome(dir, call, kind)?;
                let end = end.as_deref().cloned();
                self.ledger.ended(turn, call, &outcome, *left, end)
            }
        }
    }
    fn repair(&mut self, lines: &[u8]) -> Result<(), JournalError> {
        let there = match reader::read_file_bytes(&self.path, 0) {
            Ok(bytes) => bytes,
            Err(JournalError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        if there == lines {
            return Ok(());
        }
        let complete = there.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        if !lines.starts_with(&there[..complete]) {
            let same = there[..complete]
                .split_inclusive(|b| *b == b'\n')
                .zip(lines.split_inclusive(|b| *b == b'\n'))
                .take_while(|(a, b)| a == b)
                .count();
            return Err(JournalError::Swarm(format!(
                "board.jsonl line {} differs from what the journal says, so the run was not resumed. The journal decides: delete board.jsonl and resume, and it is written again",
                same + 1
            )));
        }
        let file = self.open()?;
        file.set_len(complete as u64)?;
        file.seek(SeekFrom::End(0))?;
        file.write_all(&lines[complete..])?;
        file.sync_data()?;
        Ok(())
    }
    fn open(&mut self) -> Result<&mut File, JournalError> {
        if self.file.is_none() {
            let mut file = private_file(&self.path, false)?;
            file.seek(SeekFrom::End(0))?;
            self.file = Some(file);
        }
        self.file
            .as_mut()
            .ok_or_else(|| io_error("board.jsonl is not open"))
    }
    /// Write the lines of every delivery that reached the journal since the last call.
    pub fn catch_up(&mut self, dir: &Path, index: &Mutex<Index>) -> Result<(), JournalError> {
        let mut lines = Vec::new();
        if let Ok(index) = index.lock() {
            while !self.closed
                && let Some(item) = index.swarms.items.get(self.posted)
            {
                lines.extend(self.fold(dir, &index, item)?.bytes);
            }
        }
        if !lines.is_empty() {
            let file = self.open()?;
            file.write_all(&lines)?;
            file.sync_data()?;
        }
        Ok(())
    }
}

/// The rules of the run's last swarm, as far as the journal goes.
fn last_rules(dir: &Path, records: &[RecordLine]) -> Result<Option<(u32, Swarm)>, JournalError> {
    let mut index = Index::default();
    for record in records {
        index.apply(record.clone(), dir)?;
    }
    let mut board = Board {
        path: dir.join(board::FILE),
        ledger: Ledger::default(),
        posted: 0,
        file: None,
        closed: false,
    };
    for item in &index.swarms.items {
        board.fold(dir, &index, item)?;
    }
    Ok(board.ledger.swarm())
}

/// The rules of the run's last swarm, as they are once it has taken the raises and the models that
/// wait in the folder of the run. So whoever wants something more sees what is wanted already.
pub(crate) fn rules_to_be(
    dir: &Path,
    records: &[RecordLine],
) -> Result<Option<(u32, Swarm)>, JournalError> {
    let mut last = last_rules(dir, records)?;
    if let Some((number, rules)) = &mut last {
        for (_, wish) in wishes::waiting(dir)
            .into_iter()
            .filter(|(swarm, _)| swarm == number)
        {
            match wish {
                Wish::Raise(raise) => drop(rules.raised(raise)),
                Wish::Addition(addition) => drop(rules.added(addition)),
                Wish::Note(_) | Wish::Stop(_) | Wish::Shift(_) => {}
            }
        }
    }
    Ok(last)
}

/// The models that the person added to the swarms of a run, as its journal has them.
fn additions(dir: &Path, records: &[RecordLine]) -> Result<Vec<(u32, Addition)>, JournalError> {
    let mut added = Vec::new();
    for line in records {
        if let Some(EngineEvent::SwarmAddition {
            swarm,
            addition,
            is_refused: false,
            ..
        }) = blobs::event(dir, &line.record, line.seq)?
        {
            note_addition(&mut added, swarm, &addition);
        }
    }
    Ok(added)
}

/// The budget of a run for its next execution.
pub(crate) struct Raised {
    pub tokens: Option<u64>,
    pub usd: Option<f64>,
    /// A raise gave its swarm room to go on.
    pub has_room: bool,
    /// The raises and the models that waited, by their ids. One that comes later is not in this.
    pub seen: BTreeSet<String>,
    /// The models that the person has added: those on record, and those that waited and that the
    /// swarm will take.
    pub added: Vec<(u32, Addition)>,
}

/// The budget that a run has which started with `stored`: with what was raised since, and with the
/// raises that wait in its folder and that its swarm will take.
pub(crate) fn raised_budget(
    dir: &Path,
    records: &[RecordLine],
    stored: (Option<u64>, Option<f64>),
) -> Result<Raised, JournalError> {
    let mut raises = Vec::new();
    for line in records {
        if let Some(EngineEvent::SwarmRaise {
            raise,
            is_refused: false,
            ..
        }) = blobs::event(dir, &line.record, line.seq)?
        {
            raises.push(raise.to);
        }
    }
    let mut added = additions(dir, records)?;
    let waiting = wishes::waiting(dir);
    let mut last = None;
    if !waiting.is_empty() || !raises.is_empty() {
        last = last_rules(dir, records)?;
    }
    let mut seen = BTreeSet::new();
    if let Some((number, rules)) = &mut last {
        for (_, wish) in waiting.into_iter().filter(|(swarm, _)| swarm == number) {
            seen.insert(wish.id().to_owned());
            match wish {
                Wish::Raise(raise) if rules.why_no_raise(&raise).is_none() => {
                    raises.push(raise.to);
                    rules.raised(raise);
                }
                Wish::Addition(addition) if rules.why_no_addition(&addition).is_none() => {
                    note_addition(&mut added, *number, &addition);
                    rules.added(addition);
                }
                _ => {}
            }
        }
    }
    let (mut tokens, mut usd) = stored;
    let is_raised = !raises.is_empty();
    // A limit only goes up, and every execution writes the raises before it again.
    for to in raises {
        tokens = tokens.max(to.tokens);
        usd = match (usd, to.usd) {
            (Some(now), Some(to)) => Some(now.max(to)),
            (now, to) => now.or(to),
        };
    }
    let has_room = is_raised && last.is_some_and(|(_, rules)| rules.has_room_with(tokens, usd));
    Ok(Raised {
        tokens,
        usd,
        has_room,
        seen,
        added,
    })
}

/// Write a finished run's board again when it is missing or torn. A run without a swarm has none.
pub(crate) fn restore_board(dir: &Path, records: &[RecordLine]) -> Result<(), JournalError> {
    if kept_keys(dir, records)?.is_empty() {
        return Ok(());
    }
    let mut index = Index::default();
    for record in records {
        index.apply(record.clone(), dir)?;
    }
    Board::restore(dir, &index).map(|_| ())
}

/// The keys of the calls that keep their outcome because of a swarm. A run without one has none.
pub(crate) fn kept_keys(
    dir: &Path,
    records: &[RecordLine],
) -> Result<BTreeMap<String, Kept>, JournalError> {
    let mut log = SwarmLog::default();
    let mut started: Vec<(&CallId, &String)> = Vec::new();
    for line in records {
        match &line.record {
            Record::RunResumed { .. } => log.resumed(),
            Record::CallIntent { key, call_id, .. } => started.push((call_id, key)),
            _ => {}
        }
        if let Some(event) = blobs::event(dir, &line.record, line.seq)? {
            log.event(&event, line.seq)?;
        }
    }
    let mut keys: BTreeMap<String, Kept> = started
        .into_iter()
        .filter_map(|(call, key)| Some((key.clone(), log.kept(call)?)))
        .collect();
    // A call whose launch could not be resolved ended without an intent.
    for (call, kind) in &log.settled {
        if let OutcomeKind::Failed { reason } = kind {
            keys.insert(unresolved_key(call, reason), Kept::BeforeSwarm);
        }
    }
    Ok(keys)
}

/// What the run's last swarm was opened with and what was added to it since, and whether it has
/// closed.
pub(crate) fn last_swarm(
    dir: &Path,
    records: &[RecordLine],
    added: &[(u32, Addition)],
) -> Result<Option<(Charter, bool)>, JournalError> {
    let mut last: Option<(u32, Charter, bool)> = None;
    for line in records {
        match blobs::event(dir, &line.record, line.seq)? {
            // A resume opens every swarm again, which does not make a closed one open.
            Some(EngineEvent::SwarmOpened { swarm, charter, .. })
                if last.as_ref().is_none_or(|(known, ..)| *known < swarm) =>
            {
                last = Some((swarm, charter, false));
            }
            Some(EngineEvent::SwarmClosed { swarm, .. }) => {
                if let Some((known, _, closed)) = &mut last
                    && *known == swarm
                {
                    *closed = true;
                }
            }
            _ => {}
        }
    }
    Ok(last.map(|(number, mut charter, closed)| {
        let added = added.iter().filter(|(swarm, _)| *swarm == number);
        added.for_each(|(_, added)| charter.add(added));
        (charter, closed)
    }))
}

/// The hash of the script that a resume goes on with when it is given none: the latest one. But one
/// that failed before it had opened the recorded swarms again was refused and would be again, so
/// it is passed over for the last one that got as far.
pub(crate) fn last_script(
    dir: &Path,
    records: &[RecordLine],
) -> Result<Option<String>, JournalError> {
    let (mut latest, mut good) = (None, None);
    let (mut opened, mut most) = (0, 0);
    for line in records {
        match &line.record {
            Record::RunStarted { script_sha256, .. } | Record::RunResumed { script_sha256, .. } => {
                latest = Some(script_sha256);
                opened = 0;
            }
            Record::RunFinished {
                outcome: RunOutcomeKind::Failed,
                ..
            } if opened < most => latest = good,
            record => {
                if let Some(EngineEvent::SwarmOpened { .. }) = blobs::event(dir, record, line.seq)?
                {
                    opened += 1;
                    if opened >= most {
                        (most, good) = (opened, latest);
                    }
                }
            }
        }
    }
    Ok(latest.cloned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_resume_goes_on_with_the_latest_script_that_was_not_refused() {
        let charter = json!({
            "charter": {"goal": "Find out why.", "criteria": ["The cause is named."]},
            "roles": {
                "coordinator": {"tools": ["file"], "ladder": [["strong"]]},
                "worker": {"tools": ["file"], "ladder": [["cheap"]]},
            },
        });
        let opened = Record::Engine {
            event: Some(EngineEvent::SwarmOpened {
                swarm: 1,
                workflow_path: Vec::new(),
                charter: Charter::parse(&charter).unwrap(),
                budget: BudgetReadings::default(),
                answers: Vec::new(),
                left: None,
                tip: None,
            }),
            event_ref: None,
        };
        let resumed = |script: &str| Record::RunResumed {
            script_sha256: script.into(),
            resume_count: 1,
            budget_tokens: None,
        };
        let failed = Record::RunFinished {
            outcome: RunOutcomeKind::Failed,
            summary: FinishSummary::default(),
        };
        // What happened to the script `b` after the run had opened a swarm with the script `a`.
        for (b, goes_on_with) in [
            (vec![failed.clone()], "a"),
            // Nobody knows whether it would have been refused.
            (vec![], "b"),
            (vec![opened.clone(), failed.clone()], "b"),
        ] {
            let mut records = vec![resumed("a"), opened.clone(), resumed("b")];
            records.extend(b);
            let line = |(at, record)| RecordLine {
                v: 1,
                seq: at as u64 + 1,
                at_ms: 0,
                record,
            };
            let mut lines: Vec<_> = records.into_iter().enumerate().map(line).collect();
            let last = last_script(Path::new("none"), &lines).unwrap();
            assert_eq!(last.as_deref(), Some(goes_on_with));
            // A run without a swarm goes on with the latest one.
            lines.retain(|line| !matches!(line.record, Record::Engine { .. }));
            let last = last_script(Path::new("none"), &lines).unwrap();
            assert_eq!(last.as_deref(), Some("b"));
        }
    }
}
