//! The reasoning effort of a route: the levels it offers and the selector for them.

use super::Answer;
use crate::app::{InputCode, InputKey};
use talaria_core::models::Effort;

/// The bounded effort selector. `levels` holds only what the route offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffortSelector {
    pub levels: Vec<Effort>,
    pub selected: usize,
}

impl EffortSelector {
    /// Open on the offered level nearest to `effort`, unless there is no level to choose.
    pub(crate) fn new(levels: Option<Vec<Effort>>, effort: &str) -> Option<Self> {
        let levels = levels.filter(|levels| !levels.is_empty())?;
        let selected = Effort::parse(effort)
            .map(|effort| clamp_effort(&levels, effort))
            .and_then(|effort| levels.iter().position(|level| *level == effort))
            .unwrap_or(0);
        Some(Self { levels, selected })
    }

    pub(crate) fn key(&mut self, key: InputKey) -> Answer<Effort> {
        use InputCode::*;
        match (key.ctrl, key.code) {
            (false, Esc) => return Answer::Closed,
            (false, Up | Left) => self.selected = self.selected.saturating_sub(1),
            (false, Down | Right) => {
                self.selected = (self.selected + 1).min(self.levels.len() - 1);
            }
            (false, Enter) => return Answer::Chosen(self.levels[self.selected]),
            _ => {}
        }
        Answer::Open
    }
}

/// The level above or below `effort`, or `None` at either end.
pub(crate) fn step_effort(levels: &[Effort], effort: &str, up: bool) -> Option<Effort> {
    match Effort::parse(effort) {
        Some(current) if up => levels.iter().copied().find(|level| *level > current),
        Some(current) => levels.iter().rev().copied().find(|level| *level < current),
        None => levels.first().copied(),
    }
}

/// The nearest offered level at or below `effort`, or the lowest one offered.
pub(crate) fn clamp_effort(levels: &[Effort], effort: Effort) -> Effort {
    if levels.contains(&effort) {
        return effort;
    }
    levels
        .iter()
        .rev()
        .copied()
        .find(|level| *level < effort)
        .or_else(|| levels.first().copied())
        .unwrap_or(effort)
}
