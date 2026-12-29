//! What the last turn cost, read from the receipt Hermes keeps of it.
//!
//! The result in a receipt holds running totals: the tokens and the estimated cost since Hermes
//! built its agent for the session. They start again after a model switch, a compaction and a
//! restart of the gateway, and they also grow between turns when Hermes keeps the prompt cache
//! warm. Only `usage`, beside the result, counts the turn alone, and it has no cost.
//!
//! So the cost of a turn is read in two cases and in no other. When the total tokens are the
//! turn's own, the total cost is the turn's. When they are the totals of an earlier receipt of
//! the same session plus the turn's own, the turn's cost is the difference of the two costs.

use std::collections::VecDeque;

use serde_json::Value;

/// Receipts that can be on their way at once. A Hermes that never answers holds no more.
const MAX_ASKED: usize = 8;

/// How Hermes knows a cost. A cost it does not know has no status here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CostStatus {
    /// Reported by the provider.
    Actual,
    /// Calculated from the model's price.
    Estimated,
    /// Covered by a subscription, so nothing is charged for it.
    Included,
}

impl CostStatus {
    fn read(value: &str) -> Option<Self> {
        match value {
            "actual" => Some(Self::Actual),
            "estimated" => Some(Self::Estimated),
            "included" => Some(Self::Included),
            _ => None,
        }
    }

    /// Hermes's own word for it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Actual => "actual",
            Self::Estimated => "estimated",
            Self::Included => "included",
        }
    }
}

/// The cost of one turn in US dollars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurnCost {
    /// Finite and not negative.
    pub usd: f64,
    /// How Hermes knows it.
    pub status: CostStatus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Tokens {
    input: u64,
    output: u64,
}

impl Tokens {
    fn read(value: &Value) -> Option<Self> {
        Some(Self {
            input: value.get("input_tokens")?.as_u64()?,
            output: value.get("output_tokens")?.as_u64()?,
        })
    }

    fn plus(self, other: Self) -> Option<Self> {
        Some(Self {
            input: self.input.checked_add(other.input)?,
            output: self.output.checked_add(other.output)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Totals {
    tokens: Tokens,
    cost: f64,
}

/// The figures of one finished receipt. The rest of a receipt, the turn's messages among it, is
/// not kept.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurnReceipt {
    totals: Totals,
    turn: Option<Tokens>,
    status: Option<CostStatus>,
    interrupted: bool,
}

impl TurnReceipt {
    /// Read the answer to `prompt.receipt` for `admission_id` of `session_id`. An answer about
    /// another turn, about one that has not ended or without totals gives nothing.
    #[must_use]
    pub fn read(answer: &Value, session_id: &str, admission_id: &str) -> Option<Self> {
        let names = |value: &Value, expected: &str| {
            value.is_null() || value.as_str().is_some_and(|value| value == expected)
        };
        if answer["status"].as_str() != Some("terminal")
            || !names(&answer["admission_id"], admission_id)
            || !names(&answer["ref"]["session_id"], session_id)
        {
            return None;
        }
        let result = &answer["result"];
        Some(Self {
            totals: Totals {
                tokens: Tokens::read(result)?,
                cost: result["estimated_cost_usd"]
                    .as_f64()
                    .filter(|cost| cost.is_finite() && *cost >= 0.0)?,
            },
            turn: Tokens::read(&answer["usage"]),
            status: result["cost_status"].as_str().and_then(CostStatus::read),
            interrupted: result["interrupted"].as_bool() == Some(true)
                || matches!(
                    answer["outcome"].as_str(),
                    Some("interrupted" | "cancelled")
                ),
        })
    }

    /// The cost of this turn, given the totals an earlier receipt of the session had.
    fn cost(&self, before: Option<Totals>) -> Option<TurnCost> {
        let status = self.status?;
        let turn = self.turn?;
        // The tokens of a call that was cut off are not counted, so the cost of a stopped turn
        // is not known. The same holds for a turn in which nothing was counted at all.
        if self.interrupted || (turn.input == 0 && turn.output == 0) {
            return None;
        }
        let usd = if self.totals.tokens == turn {
            self.totals.cost
        } else {
            let before = before?;
            if before.tokens.plus(turn)? != self.totals.tokens {
                return None;
            }
            self.totals.cost - before.cost
        };
        // The totals are sums of binary fractions; the difference keeps only what they say.
        let usd = (usd * 1e10).round() / 1e10;
        if !usd.is_finite() || usd < 0.0 {
            return None;
        }
        // A subscription charges nothing. A sum beside it is the cost of something else.
        if status == CostStatus::Included && usd > 0.0 {
            return None;
        }
        Some(TurnCost {
            // Without the sign that a difference of zero can have.
            usd: usd.abs(),
            status,
        })
    }
}

/// The cost of one session's last turn, and the receipts that are on their way for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TurnCosts {
    /// The turn that ended last, until its receipt is asked for.
    ended: Option<String>,
    /// The turn whose end was seen last, so a repeat of it asks for nothing.
    seen: Option<String>,
    /// The turns whose receipts were asked for, oldest first.
    asked: VecDeque<String>,
    /// The last turn, while its cost can still come.
    waiting: Option<String>,
    /// The totals of the newest receipt read.
    before: Option<Totals>,
    cost: Option<TurnCost>,
}

impl TurnCosts {
    /// What the last turn cost, once its receipt has been read and while no newer turn runs.
    #[must_use]
    pub fn cost(&self) -> Option<TurnCost> {
        self.cost
    }

    /// A turn began: what the one before it cost is no longer the last turn's cost.
    pub(crate) fn turn_started(&mut self) {
        self.ended = None;
        self.waiting = None;
        self.cost = None;
    }

    /// The turn of `admission_id` ended. A turn without one has no receipt to ask for.
    pub(crate) fn turn_ended(&mut self, admission_id: Option<&str>) {
        let admission_id = admission_id.filter(|id| !id.is_empty());
        if admission_id.is_some() && self.seen.as_deref() == admission_id {
            return;
        }
        self.turn_started();
        self.seen = admission_id.map(str::to_owned);
        self.ended = self.seen.clone();
    }

    /// The turn whose receipt has to be asked for now. Each turn is given once.
    pub fn take_request(&mut self) -> Option<String> {
        let admission = self.ended.take()?;
        if self.asked.len() == MAX_ASKED {
            self.asked.pop_front();
        }
        self.asked.push_back(admission.clone());
        self.waiting = Some(admission.clone());
        Some(admission)
    }

    /// The answer to a request, or `None` when none came. It sets the cost of its own turn only,
    /// and an answer older than one already read says nothing any more.
    pub fn answered(&mut self, admission_id: &str, receipt: Option<TurnReceipt>) {
        let Some(place) = self.asked.iter().position(|asked| asked == admission_id) else {
            return;
        };
        let Some(receipt) = receipt else {
            self.asked.remove(place);
            return;
        };
        self.asked.drain(..=place);
        let before = self.before.replace(receipt.totals);
        if self.waiting.as_deref() == Some(admission_id) {
            self.waiting = None;
            self.cost = receipt.cost(before);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{CostStatus, TurnCost, TurnCosts, TurnReceipt};

    const SESSION: &str = "20261228_101500_ab12cd";

    /// A receipt as Hermes 1.1.1 answers it, without the turn's messages.
    fn answer(admission: &str, totals: (u64, u64, f64), turn: (u64, u64), status: &str) -> Value {
        json!({
            "admission_id": admission,
            "authority_epoch": 2,
            "execution_generation": 2,
            "outcome": "completed",
            "ref": {"profile_id": "p", "session_id": SESSION},
            "result": {
                "api_calls": 1,
                "auxiliary_usage": {},
                "cache_read_tokens": 0,
                "cache_write_tokens": 0,
                "completed": true,
                "cost_source": "provider_models_api",
                "cost_status": status,
                "error": null,
                "estimated_cost_usd": totals.2,
                "failed": false,
                "failure_reason": null,
                "input_tokens": totals.0,
                "interrupted": false,
                "output_tokens": totals.1,
                "partial": false,
                "total_tokens": totals.0 + totals.1,
            },
            "sequence": 5,
            "status": "terminal",
            "usage": {
                "input_tokens": turn.0,
                "output_tokens": turn.1,
                "total_tokens": turn.0 + turn.1,
            },
        })
    }

    fn read(answer: &Value, admission: &str) -> Option<TurnReceipt> {
        TurnReceipt::read(answer, SESSION, admission)
    }

    /// End a turn, ask for its receipt and read `answer`.
    fn turn(costs: &mut TurnCosts, admission: &str, answer: &Value) -> Option<TurnCost> {
        costs.turn_started();
        costs.turn_ended(Some(admission));
        assert_eq!(costs.take_request().as_deref(), Some(admission));
        assert_eq!(
            costs.cost(),
            None,
            "unknown while the receipt is on its way"
        );
        costs.answered(admission, read(answer, admission));
        costs.cost()
    }

    fn estimated(usd: f64) -> Option<TurnCost> {
        Some(TurnCost {
            usd,
            status: CostStatus::Estimated,
        })
    }

    #[test]
    fn a_turn_costs_the_difference_of_the_running_totals() {
        let mut costs = TurnCosts::default();
        for (admission, totals, own, expected) in [
            ("a", (100_000, 600, 0.106), (100_000, 600), 0.106),
            ("b", (400_000, 2_100, 0.421), (300_000, 1_500), 0.315),
            ("c", (500_000, 2_600, 0.526), (100_000, 500), 0.105),
        ] {
            assert_eq!(
                turn(
                    &mut costs,
                    admission,
                    &answer(admission, totals, own, "estimated")
                ),
                estimated(expected),
                "{admission}"
            );
        }
        // Hermes built a new agent, for example after a model switch: the totals start again.
        assert_eq!(
            turn(
                &mut costs,
                "d",
                &answer("d", (100, 10, 0.02), (100, 10), "estimated")
            ),
            estimated(0.02)
        );
    }

    #[test]
    fn totals_that_the_receipts_do_not_explain_give_no_cost() {
        // The session ran before Talaria saw it.
        let mut costs = TurnCosts::default();
        let second = answer("b", (200, 20, 0.4), (100, 10), "estimated");
        assert_eq!(turn(&mut costs, "b", &second), None);
        // From then on the totals are known.
        let third = answer("c", (300, 30, 0.6), (100, 10), "estimated");
        assert_eq!(turn(&mut costs, "c", &third), estimated(0.2));
        // Hermes kept the prompt cache warm between two turns, which counts tokens and cost.
        let fourth = answer("d", (450, 40, 0.9), (100, 10), "estimated");
        assert_eq!(turn(&mut costs, "d", &fourth), None);
        let fifth = answer("e", (550, 51, 1.1), (100, 10), "estimated");
        assert_eq!(turn(&mut costs, "e", &fifth), None, "the output differs");
        // A total that fell although its tokens fit.
        let sixth = answer("f", (650, 61, 0.1), (100, 10), "estimated");
        assert_eq!(turn(&mut costs, "f", &sixth), None);
    }

    #[test]
    fn an_unknown_cost_is_never_zero_and_an_included_one_says_so() {
        for (status, total, expected) in [
            ("unknown", 0.0, None),
            ("unknown", 0.5, None),
            ("", 0.5, None),
            ("guessed", 0.5, None),
            (
                "included",
                0.0,
                Some(TurnCost {
                    usd: 0.0,
                    status: CostStatus::Included,
                }),
            ),
            ("included", 0.5, None),
            ("estimated", 0.0, estimated(0.0)),
            (
                "actual",
                0.5,
                Some(TurnCost {
                    usd: 0.5,
                    status: CostStatus::Actual,
                }),
            ),
        ] {
            let mut costs = TurnCosts::default();
            assert_eq!(
                turn(
                    &mut costs,
                    "a",
                    &answer("a", (100, 10, total), (100, 10), status)
                ),
                expected,
                "{status} {total}"
            );
        }
        // An unknown turn still moves the totals the next turn is measured from.
        let mut costs = TurnCosts::default();
        let unknown = answer("a", (100, 10, 0.0), (100, 10), "unknown");
        assert_eq!(turn(&mut costs, "a", &unknown), None);
        let known = answer("b", (200, 20, 0.2), (100, 10), "estimated");
        assert_eq!(turn(&mut costs, "b", &known), estimated(0.2));
    }

    #[test]
    fn a_stopped_turn_and_one_in_which_nothing_was_counted_have_no_cost() {
        let mut stopped = answer("a", (100, 10, 0.2), (100, 10), "estimated");
        stopped["result"]["interrupted"] = json!(true);
        assert_eq!(turn(&mut TurnCosts::default(), "a", &stopped), None);
        let mut costs = TurnCosts::default();
        let first = answer("a", (100, 10, 0.2), (100, 10), "estimated");
        assert_eq!(turn(&mut costs, "a", &first), estimated(0.2));
        let empty = answer("b", (100, 10, 0.2), (0, 0), "estimated");
        assert_eq!(turn(&mut costs, "b", &empty), None);
    }

    #[test]
    fn a_receipt_that_cannot_be_read_gives_no_cost() {
        let good = answer("a", (100, 10, 0.2), (100, 10), "estimated");
        assert!(read(&good, "a").is_some());
        for (pointer, value) in [
            ("/status", json!("running")),
            ("/status", json!(null)),
            ("/admission_id", json!("another")),
            ("/ref/session_id", json!("another")),
            ("/result", json!(null)),
            ("/result/estimated_cost_usd", json!(null)),
            ("/result/estimated_cost_usd", json!(-0.1)),
            ("/result/estimated_cost_usd", json!("0.2")),
            ("/result/input_tokens", json!(null)),
            ("/result/output_tokens", json!(-1)),
        ] {
            let mut answer = good.clone();
            *answer.pointer_mut(pointer).unwrap() = value.clone();
            assert_eq!(read(&answer, "a"), None, "{pointer} {value}");
        }
        for (pointer, value) in [
            ("/usage", json!({})),
            ("/usage", json!(null)),
            ("/usage/output_tokens", json!(null)),
            ("/result/cost_status", json!(null)),
        ] {
            let mut answer = good.clone();
            *answer.pointer_mut(pointer).unwrap() = value.clone();
            let mut costs = TurnCosts::default();
            assert_eq!(turn(&mut costs, "a", &answer), None, "{pointer} {value}");
        }
    }

    #[test]
    fn a_late_receipt_sets_no_other_turns_cost() {
        let first = answer("a", (100, 10, 0.2), (100, 10), "estimated");
        let second = answer("b", (200, 20, 0.5), (100, 10), "estimated");
        let mut costs = TurnCosts::default();
        costs.turn_ended(Some("a"));
        costs.take_request();
        costs.turn_started();
        costs.answered("a", read(&first, "a"));
        assert_eq!(costs.cost(), None, "a newer turn runs");
        costs.turn_ended(Some("b"));
        costs.take_request();
        assert_eq!(costs.cost(), None);
        costs.answered("a", read(&first, "a"));
        assert_eq!(costs.cost(), None, "a second answer about the first turn");
        costs.answered("b", read(&second, "b"));
        assert_eq!(costs.cost(), estimated(0.3), "its totals were still read");

        // The receipts arrive in the other order: the older one is dropped.
        let mut costs = TurnCosts::default();
        costs.turn_ended(Some("a"));
        costs.take_request();
        costs.turn_ended(Some("b"));
        costs.take_request();
        costs.answered("b", read(&second, "b"));
        assert_eq!(costs.cost(), None, "what came before it is not known");
        costs.answered("a", read(&first, "a"));
        assert_eq!(costs.cost(), None);
        let third = answer("c", (300, 30, 0.9), (100, 10), "estimated");
        assert_eq!(turn(&mut costs, "c", &third), estimated(0.4));
    }

    #[test]
    fn each_turn_is_asked_for_once_and_no_answer_is_the_end_of_it() {
        let mut costs = TurnCosts::default();
        assert_eq!(costs.take_request(), None);
        costs.turn_ended(None);
        assert_eq!(costs.take_request(), None, "no admission to ask about");
        costs.turn_ended(Some("a"));
        assert_eq!(costs.take_request().as_deref(), Some("a"));
        assert_eq!(costs.take_request(), None);
        costs.turn_ended(Some("a"));
        assert_eq!(costs.take_request(), None, "its end came twice");
        costs.answered("a", None);
        assert_eq!(costs.cost(), None);
        costs.turn_ended(Some("a"));
        assert_eq!(costs.take_request(), None, "no second try");
        // The next turn is not measured from totals that were never read.
        let second = answer("b", (200, 20, 0.5), (100, 10), "estimated");
        assert_eq!(turn(&mut costs, "b", &second), None);
        for turn in 0..100 {
            costs.turn_ended(Some(&format!("t{turn}")));
            costs.take_request();
        }
        assert_eq!(costs.asked.len(), super::MAX_ASKED);
    }
}
