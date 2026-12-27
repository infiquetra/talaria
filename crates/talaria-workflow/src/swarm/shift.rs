//! The person gives a piece another step of the workers' ladder.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::charter::{Charter, Route};
use crate::staffing::{Price, PriceBook, PriceValue};

/// Start the next turn of this piece on this step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shift {
    /// Names the wish, so that the same one is not taken twice.
    pub id: String,
    pub piece: String,
    /// From 1.
    pub step: usize,
    /// What the person approved, by [`revision`].
    pub revision: String,
}

/// What a person approves with another step: the whole charter, the piece, the step it was on and
/// the one it gets.
pub fn revision(charter: &Charter, piece: &str, now: usize, step: usize) -> String {
    let all = serde_json::json!({"charter": charter, "piece": piece, "step": now, "to": step});
    hex::encode(Sha256::digest(all.to_string().as_bytes()))
}

/// The models of a step with what they cost, for a question.
fn models(charter: &Charter, prices: &PriceBook, step: usize) -> String {
    let routes = charter.roles.worker.ladder.get(step.wrapping_sub(1));
    let routes = routes.map(Vec::as_slice).unwrap_or_default().iter();
    let named = routes.map(|route| {
        let price = match route {
            Route::Tier(_) => None,
            Route::Full {
                model, provider, ..
            } => prices.of(provider, model),
        };
        let price = match price.filter(|price| price.known()) {
            Some(Price {
                input: PriceValue::Free,
                output: PriceValue::Free,
                ..
            }) => "free".into(),
            Some(price) => format!(
                "{} in and {} out for a million tokens",
                price.input.text(),
                price.output.text()
            ),
            None => "no price is listed".into(),
        };
        format!("{} ({price})", route.named())
    });
    named.collect::<Vec<_>>().join(", or ")
}

/// The question that comes before a move. `is_busy` says that the piece may have no next turn, and
/// `closed` why no model of the new step can be used now.
pub(crate) fn question(
    charter: &Charter,
    prices: &PriceBook,
    piece: &str,
    (now, step): (usize, usize),
    is_busy: bool,
    closed: Option<&str>,
) -> String {
    let when = match is_busy {
        true => {
            "It has a turn now, and that goes on as it is. The step counts only if the piece gets another turn."
        }
        false => "Its next turn starts on that step.",
    };
    let closed = closed.map_or(String::new(), |why| {
        format!(" As far as the swarm knows, no model of step {step} can be used now ({why}).")
    });
    format!(
        "Move piece {piece} from step {now}, {}, to step {step}, {}? {when}{closed} The limits of the swarm stay as they are.",
        models(charter, prices, now),
        models(charter, prices, step),
    )
}
