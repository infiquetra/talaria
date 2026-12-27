//! The person moves a piece to another step of the ladder, from its next turn. Every step was
//! approved with the charter, and the limits stay.

use super::*;
use crate::swarm::shift::{Shift, revision};

/// What helps a piece for which the charter has no stronger model.
const ON_THE_LAST: &str = ", and that is the last one. For stronger models, start a new run with a charter that has another step";

/// Where a piece is, for whoever wants to move it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnStep {
    /// The step of its next turn, from 1.
    pub step: usize,
    /// It is at work, or its work is being joined, so there may be no next turn.
    pub is_busy: bool,
}

impl Swarm {
    /// The step of this piece, or why it cannot be moved.
    pub fn on_step(&self, piece: &str) -> Result<OnStep, String> {
        if self.closed || self.ending.is_some() {
            return Err("the swarm is over".into());
        }
        if self.charter.roles.worker.ladder.len() < 2 {
            return Err("the charter has only one step for the workers".into());
        }
        let found = self.pieces.iter().find(|one| one.id == piece);
        let piece = found.ok_or("no piece has this id")?;
        if piece.result.is_some() {
            return Err("it has ended already".into());
        }
        if piece.is_stopped {
            return Err("it is being stopped".into());
        }
        Ok(OnStep {
            step: piece.next_step() + 1,
            is_busy: !piece.is_waiting(),
        })
    }

    /// Why no model of this step can be used now, as far as the swarm knows.
    pub fn is_closed(&self, step: usize) -> Option<String> {
        let routes = self.charter.roles.worker.ladder.get(step.checked_sub(1)?)?;
        (!self.closures.any_open(routes)).then(|| self.closures.shut(routes).0)
    }

    pub fn why_no_shift(&self, shift: &Shift) -> Option<String> {
        let now = match self.on_step(&shift.piece) {
            Ok(on) => on.step,
            Err(why) => return Some(why),
        };
        let steps = self.charter.roles.worker.ladder.len();
        let is_last = now == steps && shift.step >= steps;
        let last = if is_last { ON_THE_LAST } else { "" };
        if !(1..=steps).contains(&shift.step) {
            return Some(format!("the charter has the steps 1 to {steps}{last}"));
        }
        if now == shift.step {
            return Some(format!("it is on step {now} already{last}"));
        }
        let approved = revision(&self.charter, &shift.piece, now, shift.step);
        (approved != shift.revision)
            .then(|| format!("it is not where you saw it any more, but on step {now}"))
    }

    /// The person moves this piece.
    pub fn shifted(&mut self, shift: Shift) -> Vec<Action> {
        if self.moves.contains(&shift.id) || self.closed {
            return Vec::new();
        }
        self.moves.push(shift.id.clone());
        let refused = self.why_no_shift(&shift);
        let index = self.pieces.iter().position(|one| one.id == shift.piece);
        let (index, step) = (
            index.filter(|_| refused.is_none()),
            shift.step.saturating_sub(1),
        );
        let mut actions = vec![post(YOU, Post::Shift { shift, refused })];
        if let Some(index) = index {
            let piece = &mut self.pieces[index];
            if piece.is_waiting() {
                piece.move_to(step, YOU, BY_THE_PERSON);
                self.asks_anew(&mut actions);
                self.go_on(&mut actions);
            } else {
                piece.moves_to = Some(step).filter(|step| *step != piece.step);
            }
        }
        actions
    }

    /// The question about a model was about the models before, so it goes. If those of the new step
    /// are closed as well, another one follows.
    fn asks_anew(&mut self, actions: &mut Vec<Action>) {
        let is_theirs = self.shut.iter().all(|step| step.who == Who::Worker);
        let is_it = |ask: &mut Asked| is_theirs && ask.cause == AttentionCause::NoRoute;
        if let Some(ask) = self.asking.take_if(is_it) {
            actions.push(post(RUNNER, Post::Withdrawn { key: ask.key }));
        }
    }
}
