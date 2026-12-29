//! What a session has cost, from the list of the dashboard. No form of `session.list` has it.

use serde_json::Value;

use super::FleetRow;

/// What Hermes says about the cost of one session.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ListedCost {
    Amount(f64),
    /// A plan pays for it, so no request has a price.
    Included,
    /// Hermes has no price for it. Its sum is then 0, or lacks a part.
    Unknown,
}

/// A cost, and when Hermes was asked for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Dated {
    pub(crate) cost: ListedCost,
    pub(crate) asked_at: f64,
}

/// The costs in one answer of `GET /api/sessions`, by each id that the session has had. A row
/// without the fields is left out.
#[must_use]
pub fn listed_costs(answer: &Value) -> Vec<(String, ListedCost)> {
    let mut costs = Vec::new();
    for row in answer["sessions"].as_array().into_iter().flatten() {
        let Some(cost) = listed_cost(row) else {
            continue;
        };
        let older = row["_lineage_ids"].as_array().into_iter().flatten();
        for id in [&row["id"], &row["_lineage_root_id"]]
            .into_iter()
            .chain(older)
        {
            if let Some(id) = id.as_str()
                && !costs.iter().any(|(known, _)| known == id)
            {
                costs.push((id.to_owned(), cost));
            }
        }
    }
    costs
}

/// Hermes itself trusts a sum only with a status or a source. The status is that of the last
/// model, also when an earlier one had a price.
fn listed_cost(row: &Value) -> Option<ListedCost> {
    let word = |name: &str| {
        row[name]
            .as_str()
            .map(str::trim)
            .filter(|word| !word.is_empty())
    };
    let amount = |name: &str| {
        row[name]
            .as_f64()
            .filter(|usd| usd.is_finite() && *usd >= 0.0)
    };
    row.get("cost_status").or(row.get("estimated_cost_usd"))?;
    let estimated = amount("estimated_cost_usd");
    let sum = match word("cost_status") {
        // A part before the plan can have had a price.
        Some("included") => {
            let paid = estimated.filter(|usd| *usd > 0.0);
            return Some(paid.map_or(ListedCost::Included, ListedCost::Amount));
        }
        Some("actual") => amount("actual_cost_usd").or(estimated),
        Some("estimated") => estimated,
        None if word("cost_source").is_some_and(|source| source != "none") => estimated,
        _ => None,
    };
    Some(sum.map_or(ListedCost::Unknown, ListedCost::Amount))
}

/// What a row knows about its cost beside the number that it shows.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CostMemo {
    /// When the session itself reported the number.
    reported_at: Option<f64>,
}

impl CostMemo {
    /// The session itself reports, from the turns that it has seen.
    pub(crate) fn report(
        &mut self,
        row: &mut FleetRow,
        usd: Option<f64>,
        before: Option<f64>,
        at: f64,
    ) {
        if let Some(usd) = usd {
            self.reported_at = Some(at);
            row.cost_usd = Some(usd);
            row.context.cost_included = false;
        } else if before.is_some() {
            // It no longer trusts its number.
            self.reported_at = None;
            row.cost_usd = None;
        }
    }

    /// Take the number of the list. One that the session reported stays, unless Hermes was asked
    /// later and nobody watches the session any more: a cost only grows.
    pub(crate) fn list(&mut self, row: &mut FleetRow, listed: Dated, reports: bool) {
        if let Some(at) = self.reported_at {
            let newer = matches!((listed.cost, row.cost_usd), (ListedCost::Amount(new), Some(old)) if new >= old);
            if reports || listed.asked_at <= at || !newer {
                return;
            }
            self.reported_at = None;
        }
        row.context.cost_included = listed.cost == ListedCost::Included;
        row.cost_usd = match listed.cost {
            ListedCost::Amount(usd) => Some(usd),
            ListedCost::Included | ListedCost::Unknown => None,
        };
    }
}
