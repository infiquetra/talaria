//! What a swarm may still spend. The engine reads the run's budget when a turn ends and records it
//! with that end, so a resume decides by the same numbers.

use std::fmt::Write;

use super::limits::{self, Limits};
use crate::engine::{BudgetSnapshot, NO_MONEY, NO_TOKENS, exhausted};

#[derive(Clone, Debug)]
pub(super) struct Funds {
    now: BudgetSnapshot,
    /// When the swarm opened, to know what a turn costs.
    opened: BudgetSnapshot,
    /// What only the coordinator's final turn may use: a share of what was left when the swarm
    /// opened, or when the budget was changed. So a raised budget always leaves room for work.
    kept: (u64, f64),
    /// What was used when turns had to end so that the rest is left for the final one. Some of it
    /// was only streamed and may never be on record, so a reading below it says nothing new.
    least: u64,
}

impl Funds {
    pub fn new(now: BudgetSnapshot, held_back: f64) -> Self {
        let kept = kept(&now, held_back);
        Self {
            now,
            opened: now,
            kept,
            least: 0,
        }
    }

    pub fn read(&mut self, now: BudgetSnapshot) {
        self.now = BudgetSnapshot {
            tokens_spent: now.tokens_spent.max(self.least),
            ..now
        };
    }

    /// How many tokens are used when only the part for the final turn is left.
    pub fn share_begins(&self) -> Option<u64> {
        let total = self.now.tokens_total?;
        (self.kept.0 > 0).then(|| total.saturating_sub(self.kept.0))
    }

    /// The turns that work now have to end for the final one, whatever is read later.
    pub fn only_the_share_is_left(&mut self, now: BudgetSnapshot) {
        self.least = now.tokens_spent;
        self.read(now);
    }

    pub fn kept_tokens(&self) -> u64 {
        self.kept.0
    }

    pub fn keeps_a_share(&self) -> bool {
        self.kept.0 > 0 || self.kept.1 > 0.0
    }

    pub fn limits(&self, turns: Option<u32>) -> Limits {
        limits::of_budget(&self.now, turns)
    }

    /// What is known of the budget, with these limits.
    pub fn raised(&self, to: &Limits) -> BudgetSnapshot {
        BudgetSnapshot {
            tokens_total: to.tokens.or(self.now.tokens_total),
            money_total: to.usd.or(self.now.money_total),
            ..self.now
        }
    }

    pub fn spent(&self) -> (u64, f64) {
        (self.now.tokens_spent, self.now.money_spent)
    }

    /// Whether somebody gave the run another budget since.
    pub fn differs(&self, now: &BudgetSnapshot) -> bool {
        (self.now.tokens_total, self.now.money_total) != (now.tokens_total, now.money_total)
    }

    /// Whether nothing at all was left, and now something is.
    pub fn has_room_again(&self, now: &BudgetSnapshot) -> bool {
        self.used_up().is_some() && exhausted(now).is_none()
    }

    pub fn change(&mut self, now: BudgetSnapshot, held_back: f64) {
        self.now = now;
        self.kept = kept(&now, held_back);
        self.least = 0;
    }

    /// Not even the final turn can start.
    pub fn used_up(&self) -> Option<String> {
        exhausted(&self.now)
    }

    /// Why no more work can start: only the part for the final turn is left.
    pub fn low(&self) -> Option<String> {
        let now = &self.now;
        let rest = "the rest is kept for the final answer";
        self.used_up()
            .or_else(|| {
                let total = now.tokens_total?;
                (now.tokens_spent >= total.saturating_sub(self.kept.0)).then(|| {
                    format!(
                        "{NO_TOKENS} (spent {} of {total}; {rest})",
                        now.tokens_spent
                    )
                })
            })
            .or_else(|| {
                let total = now.money_total?;
                (now.money_spent >= total - self.kept.1)
                    .then(|| format!("{NO_MONEY} (spent {} of {total}; {rest})", now.money_spent))
            })
    }

    /// What the coordinator is told after `ended` turns, when `most` can come before its final one.
    /// The final turn has nothing to plan.
    pub fn told(&self, ended: u32, most: Option<u32>) -> String {
        let (now, turns) = (&self.now, f64::from(ended.max(1)));
        let mut out = String::new();
        let mut room = f64::INFINITY;
        if let Some(total) = now.tokens_total {
            let left = total.saturating_sub(now.tokens_spent);
            let _ = write!(out, "Tokens left: {left} of {total}");
            if self.kept.0 > 0 {
                let _ = write!(out, "; the last {} are for your final turn", self.kept.0);
            }
            out.push_str(".\n");
            let each = now.tokens_spent.saturating_sub(self.opened.tokens_spent) as f64 / turns;
            if each > 0.0 {
                let _ = writeln!(out, "A turn has used about {each:.0} tokens so far.");
                room = room.min(left.saturating_sub(self.kept.0) as f64 / each);
            }
        }
        if let Some(total) = now.money_total {
            let left = (total - now.money_spent).max(0.0);
            let _ = write!(out, "Money left: ${left:.2} of ${total:.2}");
            if self.kept.1 > 0.0 {
                let _ = write!(
                    out,
                    "; the last ${:.2} are for your final turn",
                    self.kept.1
                );
            }
            out.push_str(".\n");
            let each = (now.money_spent - self.opened.money_spent) / turns;
            if each > 0.0 {
                room = room.min((left - self.kept.1).max(0.0) / each);
            }
        }
        if ended > 0
            && room.is_finite()
            && let Some(most) = most
        {
            let room = room.min(most.into());
            let _ = writeln!(
                out,
                "At that rate there is room for about {room:.0} more turns before the final one, yours included. Plan the work to fit."
            );
        }
        out
    }
}

fn kept(now: &BudgetSnapshot, held_back: f64) -> (u64, f64) {
    let tokens = now
        .tokens_total
        .map_or(0, |total| total.saturating_sub(now.tokens_spent));
    let money = now
        .money_total
        .map_or(0.0, |total| (total - now.money_spent).max(0.0));
    (
        (tokens as f64 * held_back).round() as u64,
        money * held_back,
    )
}
