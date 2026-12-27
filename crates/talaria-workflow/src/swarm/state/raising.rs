//! The person raises the limits while the swarm works.

use super::*;
use crate::swarm::limits::{Limits, Raise, revision};

impl Swarm {
    pub fn charter(&self) -> &Charter {
        &self.charter
    }

    /// What is used, in tokens and in money, as far as the swarm has heard.
    pub fn spent(&self) -> (u64, f64) {
        self.funds.as_ref().map(Funds::spent).unwrap_or_default()
    }

    /// Whether work can go on when the run has this budget, which a resume can have changed.
    pub fn has_room_with(mut self, tokens: Option<u64>, usd: Option<f64>) -> bool {
        let to = Limits {
            tokens,
            usd,
            turns: None,
        };
        let left = self.funds.as_ref().map(|funds| funds.raised(&to));
        if let Some(left) = left.filter(|left| self.has_other_budget(left)) {
            self.change_budget(left);
        }
        let is_used_up = |funds: &Funds| funds.used_up().is_some();
        !self.closed && self.paused.is_none() && !self.funds.as_ref().is_some_and(is_used_up)
    }

    /// What the run and this swarm may use. `None` for one that an older Talaria recorded without
    /// such limits.
    pub fn limits(&self) -> Option<Limits> {
        let funds = self.funds.as_ref()?;
        self.charter.held_back?;
        Some(funds.limits(Some(self.charter.turns?)))
    }

    /// Why these limits cannot be taken.
    pub fn why_no_raise(&self, raise: &Raise) -> Option<String> {
        if self.closed {
            return Some("the swarm is over".into());
        }
        if self.ending.is_some() {
            return Some("the swarm is ending".into());
        }
        let (Some(now), Some(funds)) = (self.limits(), &self.funds) else {
            return Some("an older Talaria started this swarm without such limits".into());
        };
        if raise.revision != revision(&self.charter, &now, &raise.to) {
            return Some(format!(
                "the limits are not the ones that you saw any more: {} now",
                now.words()
            ));
        }
        now.why_not(funds.spent(), &raise.to)
    }

    /// The person raises the limits, and the swarm goes on by them at once.
    pub fn raised(&mut self, raise: Raise) -> Vec<Action> {
        if self.raises.contains(&raise.id) || self.closed {
            return Vec::new();
        }
        self.raises.push(raise.id.clone());
        let refused = self.why_no_raise(&raise);
        let was = self.limits().unwrap_or_default();
        let to = raise.to;
        let is_taken = refused.is_none();
        let mut actions = vec![post(
            YOU,
            Post::Raise {
                raise,
                was,
                refused,
            },
        )];
        if is_taken {
            self.charter.turns = to.turns.or(self.charter.turns);
            let left = self.funds.as_ref().map(|funds| funds.raised(&to));
            if let Some(left) = left {
                actions.extend(self.change_budget(left));
            }
        }
        actions
    }
}
