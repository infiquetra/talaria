//! Only the part of the budget that is kept for the final turn is left, while others still work.
//! They are stopped, so that the coordinator can say how far the swarm got. What a worker has done
//! stays in its folder, and with a larger budget it goes on there. Only tokens decide this: Hermes
//! says what a turn has cost when it has ended, and not before.

use super::*;
use crate::{engine::exhausted, swarm::route::OUT_OF_BUDGET};

/// What the result says of such a piece.
pub(super) const NOT_FINISHED: &str = "its worker was stopped so that something of the budget is left for the final answer; with a larger budget it goes on";

impl Swarm {
    /// How many tokens the run has used when the turns that work now have to end. `None` when
    /// nothing is kept for a final turn, or nobody works who would have to make room for it.
    pub fn stops_at(&self) -> Option<u64> {
        let is_over = self.closed || self.ending.is_some() || self.paused.is_some();
        let has_to_end = |(session, (seat, _)): (&u32, &(Seat, Place))| {
            !self.cut_off.contains(session) && self.makes_room(*seat)
        };
        if is_over || !self.running.iter().any(has_to_end) {
            return None;
        }
        self.funds.as_ref()?.share_begins()
    }

    /// Whether a turn in this seat ends for the final one. A verdict is about an answer that is
    /// there already, and what the person stopped ends anyway.
    fn makes_room(&self, seat: Seat) -> bool {
        match seat {
            Seat::Coordinator => self.last.is_none(),
            Seat::Worker(index) => !self.pieces[index].is_stopped,
            Seat::Verifier => false,
        }
    }

    /// The budget reads this by now, so these turns end, if they still work. When it is used up as
    /// a whole there is nothing to make room for, and the budget itself stops them.
    pub fn only_the_share_is_left(&mut self, left: BudgetSnapshot, turns: &[u32]) -> Vec<Action> {
        let is_reached = self.stops_at().is_some_and(|at| left.tokens_spent >= at);
        if !is_reached || exhausted(&left).is_some() {
            return Vec::new();
        }
        let seat = |session: &u32| Some((*session, self.running.get(session)?.0));
        let ending: Vec<(u32, Seat)> = turns
            .iter()
            .filter_map(seat)
            .filter(|(session, seat)| !self.cut_off.contains(session) && self.makes_room(*seat))
            .collect();
        if ending.is_empty() {
            return Vec::new();
        }
        let mut pieces = Vec::new();
        let mut coordinator = false;
        for (session, seat) in ending {
            self.cut_off.insert(session);
            match seat {
                Seat::Worker(index) => pieces.push(self.pieces[index].id.clone()),
                Seat::Coordinator | Seat::Verifier => coordinator = true,
            }
        }
        let kept = self.funds.as_mut().map_or(0, |funds| {
            funds.only_the_share_is_left(left);
            funds.kept_tokens()
        });
        vec![post(
            RUNNER,
            Post::Share {
                spent: left.tokens_spent,
                total: left.tokens_total.unwrap_or_default(),
                kept,
                pieces,
                coordinator,
            },
        )]
    }

    /// The final turn that the budget called for, when there is room for work again.
    pub fn needless_turn(&self) -> Option<u32> {
        let has_room = self.funds.as_ref()?.low().is_none();
        let mut turns = self.running.iter();
        let (session, _) = turns.find(|(_, (seat, _))| matches!(seat, Seat::Coordinator))?;
        let is_needless = has_room && self.last == Some(Final::Budget);
        (is_needless && !self.cut_off.contains(session)).then_some(*session)
    }

    /// Nobody has asked for the final turn yet, so it ends without an answer, and the work goes on.
    pub fn lets_go(&mut self) -> Option<u32> {
        let session = self.needless_turn()?;
        self.cut_off.insert(session);
        Some(session)
    }

    /// Whether this turn has to end because only the part for the final one was left.
    pub fn is_cut_off(&self, session: u32) -> bool {
        self.cut_off.contains(&session)
    }

    /// Whether a turn that just ended was cut off. One that was done first counts like every other,
    /// and what the person decided comes before what the budget would do.
    pub(super) fn was_cut_off(&mut self, session: u32, seat: Seat, outcome: &AgentOutcome) -> bool {
        let is_done = matches!(
            outcome,
            AgentOutcome::Completed(_) | AgentOutcome::CutShort { .. }
        );
        let by_the_person =
            matches!(seat, Seat::Worker(index) if self.is_ended_by_the_stop(index, outcome));
        self.cut_off.remove(&session) && !is_done && !by_the_person
    }

    /// Its work is as open as before, and it goes on where it was once there is budget for it. It
    /// has not failed, so nothing is held against it or its route.
    pub(super) fn puts_off(
        &mut self,
        seat: Seat,
        route: Place,
        outcome: &AgentOutcome,
        end: &TurnEnd,
    ) {
        self.closures.now(end.at_ms);
        if end.failure.is_some()
            && let Some(on) = self.routes_for(seat).get(route.at).cloned()
        {
            self.closures.failed(&on, end);
        }
        let call = match seat {
            Seat::Worker(index) => {
                let folder = self.pieces[index].folder();
                self.pieces[index].call = None;
                folder
            }
            Seat::Coordinator | Seat::Verifier => None,
        };
        let saved = match outcome {
            AgentOutcome::Failed { reason } | AgentOutcome::FailedWithReport { reason, .. } => {
                saved_branch(reason, call.as_ref())
            }
            _ => None,
        };
        let try_ = Try {
            route,
            over: false,
            failed: false,
            reason: OUT_OF_BUDGET.into(),
            until_ms: None,
            branch: end.branch.clone(),
            saved_branch: saved.or_else(|| end.saved_branch.clone()),
        };
        // One that nobody had begun leaves nothing behind.
        let has_begun = !end.unpaid;
        match seat {
            Seat::Worker(index) => {
                let piece = &mut self.pieces[index];
                piece.tries.extend(has_begun.then_some(try_));
                if let Some(step) = piece.moves_to {
                    piece.move_to(step, YOU, BY_THE_PERSON);
                }
            }
            Seat::Coordinator | Seat::Verifier => {
                self.tries.extend(has_begun.then_some(try_));
                self.rounds -= 1;
                self.wake = true;
                (self.last, self.warned) = (None, None);
                self.put_back();
            }
        }
    }

    /// Why there is no final answer when nothing at all is left of the budget, although a part of it
    /// was kept for one.
    pub fn why_no_answer(&self) -> Option<String> {
        let is_kept = self.funds.as_ref().is_some_and(Funds::keeps_a_share);
        let is_there = self.finishing.is_some() || self.judging.is_open();
        let why = match self.final_answer {
            _ if !is_kept || is_there => return None,
            FinalAnswer::Given => return None,
            FinalAnswer::AskedFor => "its turn used up the rest of the budget",
            FinalAnswer::Open => "the work used up what was kept for it too",
        };
        let what = match self.answer.is_empty() {
            true => "no final answer",
            false => "no new final answer",
        };
        Some(format!("there is {what}, because {why}"))
    }
}

/// How far the swarm is with the answer that it owes when this budget is used up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum FinalAnswer {
    #[default]
    Open,
    AskedFor,
    Given,
}

impl Piece {
    /// The try that was cut off so that the coordinator could still answer, while nobody has gone
    /// on from it.
    pub fn cut_off(&self) -> Option<&Try> {
        let last = self.tries.last().filter(|_| self.is_waiting());
        last.filter(|last| last.is_cut_off())
    }
}

impl Try {
    pub fn is_cut_off(&self) -> bool {
        self.reason == OUT_OF_BUDGET
    }
}
