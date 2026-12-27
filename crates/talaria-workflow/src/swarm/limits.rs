//! The limits of a running swarm, and how the person raises them.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::charter::{Charter, MOST_TURNS, Route};
use crate::{engine::BudgetSnapshot, staffing::PriceBook};

/// What a run and its swarm may use, all in all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turns: Option<u32>,
}

/// Go on up to these limits. What it does not name stays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Raise {
    /// Names the wish, so that the same one is not taken twice.
    pub id: String,
    pub to: Limits,
    /// What the person approved, by [`revision`].
    pub revision: String,
}

/// `n` with a comma after every three digits.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let first = digits.len() % 3;
    let mut text = digits[..first].to_owned();
    for at in (first..digits.len()).step_by(3) {
        if !text.is_empty() {
            text.push(',');
        }
        text.push_str(&digits[at..at + 3]);
    }
    text
}

impl Limits {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// These limits with those that `to` names in their place.
    pub fn with(&self, to: &Self) -> Self {
        Self {
            tokens: to.tokens.or(self.tokens),
            usd: to.usd.or(self.usd),
            turns: to.turns.or(self.turns),
        }
    }

    /// For a sentence, such as `2,000,000 tokens, $5.00 and 40 turns`.
    pub fn words(&self) -> String {
        let parts = [
            self.tokens
                .map(|tokens| format!("{} tokens", grouped(tokens))),
            self.usd.map(|usd| format!("${usd:.2}")),
            self.turns.map(|turns| format!("{turns} turns")),
        ];
        let mut parts: Vec<_> = parts.into_iter().flatten().collect();
        match parts.pop() {
            None => "no limit".into(),
            Some(last) if parts.is_empty() => last,
            Some(last) => format!("{} and {last}", parts.join(", ")),
        }
    }

    /// Why a swarm that has these limits, and has used this much, cannot have those of `to`.
    pub fn why_not(&self, spent: (u64, f64), to: &Self) -> Option<String> {
        if to.is_empty() {
            return Some("no limit is named".into());
        }
        let (tokens, usd) = spent;
        let mut problems = Vec::new();
        match (self.tokens, to.tokens) {
            (None, Some(_)) => problems.push("the run has no limit on tokens".into()),
            (Some(now), Some(to)) if to <= now => problems.push(format!(
                "a limit can only go up, and tokens are at {} now",
                grouped(now)
            )),
            (_, Some(to)) if to <= tokens => {
                problems.push(format!("{} tokens are used already", grouped(tokens)));
            }
            _ => {}
        }
        match (self.usd, to.usd) {
            (_, Some(to)) if !to.is_finite() => problems.push("the money is no number".into()),
            (None, Some(_)) => problems.push("the run has no limit on money".into()),
            (Some(now), Some(to)) if to <= now => problems.push(format!(
                "a limit can only go up, and money is at ${now:.2} now"
            )),
            (_, Some(to)) if to <= usd => problems.push(format!("${usd:.2} are spent already")),
            _ => {}
        }
        match (self.turns, to.turns) {
            (Some(now), Some(to)) if to <= now => problems.push(format!(
                "a limit can only go up, and turns are at {now} now"
            )),
            (_, Some(to)) if u64::from(to) > MOST_TURNS => {
                problems.push(format!("a swarm has at most {MOST_TURNS} turns"));
            }
            _ => {}
        }
        (!problems.is_empty()).then(|| problems.join("; "))
    }
}

/// What a person approves with new limits: the whole charter, the limits before and those after.
/// So two raises that were made from the same numbers cannot both be taken.
pub fn revision(charter: &Charter, now: &Limits, to: &Limits) -> String {
    let all = serde_json::json!({"charter": charter, "now": now, "to": now.with(to)});
    hex::encode(Sha256::digest(all.to_string().as_bytes()))
}

/// The limits that a budget has.
pub(crate) fn of_budget(budget: &BudgetSnapshot, turns: Option<u32>) -> Limits {
    Limits {
        tokens: budget.tokens_total,
        usd: budget.money_total,
        turns,
    }
}

/// What more tokens can cost.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extra {
    pub tokens: u64,
    /// All of them at the highest price in the charter. `None` if no price is known.
    pub most_usd: Option<f64>,
    /// The models of the charter without a price.
    pub unpriced: Vec<String>,
}

/// What `tokens` more can cost by the prices that the run started with.
pub fn extra(charter: &Charter, prices: &PriceBook, tokens: u64) -> Extra {
    let mut found = Extra {
        tokens,
        ..Extra::default()
    };
    let roles = &charter.roles;
    let roles = [
        Some(&roles.coordinator),
        Some(&roles.worker),
        roles.verifier.as_ref(),
    ];
    for route in roles
        .into_iter()
        .flatten()
        .flat_map(|role| role.ladder.iter().flatten())
    {
        let (name, price) = match route {
            Route::Tier(tier) => (tier, None),
            Route::Full {
                model, provider, ..
            } => (model, prices.of(provider, model)),
        };
        let price =
            price.and_then(|price| Some(price.input.dollars()?.max(price.output.dollars()?)));
        match price {
            Some(price) => {
                let usd = tokens as f64 * price / 1_000_000.0;
                found.most_usd = Some(found.most_usd.map_or(usd, |most| most.max(usd)));
            }
            None if !found.unpriced.contains(name) => found.unpriced.push(name.clone()),
            None => {}
        }
    }
    found
}

impl Extra {
    /// For the question that comes before a raise. `cap` is the limit on money after it.
    pub fn words(&self, cap: Option<f64>) -> String {
        let mut text = match self.most_usd {
            _ if self.tokens == 0 => return String::new(),
            Some(usd) => format!(
                "{} more tokens cost at most about ${usd:.2} more, at the highest price in the charter.",
                grouped(self.tokens)
            ),
            None => format!(
                "Nobody knows what {} more tokens cost: no model of the charter has a price.",
                grouped(self.tokens)
            ),
        };
        if self.most_usd.is_some() && !self.unpriced.is_empty() {
            text.push_str(&format!(
                " {} has no known price, so it can be more.",
                self.unpriced.join(", ")
            ));
        }
        if let Some(cap) = cap {
            text.push_str(&format!(
                " The run stops at ${cap:.2}, as far as its costs are reported."
            ));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(tokens: Option<u64>, usd: Option<f64>, turns: Option<u32>) -> Limits {
        Limits { tokens, usd, turns }
    }

    #[test]
    fn long_numbers_can_be_read() {
        let texts = [0, 12, 123, 1_234, 123_456, 2_000_000].map(grouped);
        assert_eq!(texts, ["0", "12", "123", "1,234", "123,456", "2,000,000"]);
    }

    #[test]
    fn a_limit_only_goes_up() {
        let now = limits(Some(1_000), None, Some(20));
        let why = |to| now.why_not((900, 0.5), &to);
        assert_eq!(why(limits(Some(2_000), None, None)), None);
        assert_eq!(why(limits(None, None, Some(21))), None);
        for (to, part) in [
            (limits(None, None, None), "no limit is named"),
            (limits(Some(1_000), None, None), "only go up"),
            (limits(None, Some(5.0), None), "no limit on money"),
            (limits(None, None, Some(20)), "turns are at 20 now"),
            (limits(None, None, Some(501)), "at most 500 turns"),
            (limits(None, Some(f64::NAN), None), "no number"),
        ] {
            assert!(why(to).unwrap().contains(part), "{to:?}");
        }
        // One that is used up already would change nothing.
        let used = now.why_not((3_000, 0.0), &limits(Some(2_000), None, None));
        assert!(used.unwrap().contains("3,000 tokens are used already"));
    }

    #[test]
    fn a_price_that_nobody_knows_is_named() {
        let none = Extra {
            tokens: 5,
            ..Extra::default()
        };
        assert!(none.words(None).starts_with("Nobody knows"));
        let some = Extra {
            most_usd: Some(1.5),
            unpriced: vec!["weak".into()],
            ..none
        };
        let words = some.words(Some(9.0));
        for part in [
            "about $1.50 more",
            "weak has no known price",
            "stops at $9.00",
        ] {
            assert!(words.contains(part), "{words}");
        }
    }
}
