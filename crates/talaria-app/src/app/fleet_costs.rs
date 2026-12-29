//! The costs in the fleet view. They are read when the view opens and after a turn has ended in
//! it, never by a timer, and never while it is closed.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use hermes_client::rest::RestError;
use hermes_client::session_costs_api::session_costs;
use talaria_core::directory::rows::RowKey;
use talaria_core::fleet::{FleetBackend, ListedCost, RowState, listed_costs};

use super::{AppEffect, AppMessage, AppState, Executor};
use crate::local_hermes::LocalHermes;

/// How long the end of one turn waits for the ends of others.
const TOGETHER: Duration = Duration::from_secs(1);

#[derive(Default, PartialEq)]
enum Stage {
    #[default]
    Rests,
    Waits,
    Asks,
}

/// How a row stood at the last look.
struct Seen {
    runs: bool,
    messages: u64,
    /// The end was seen, and the list has not counted its messages yet.
    uncounted: bool,
}

/// What the open view wants to know.
#[derive(Default)]
pub(super) struct FleetCosts {
    stage: Stage,
    wanted: BTreeSet<String>,
    /// Profiles that this opening has asked for, and whether each has the list at all.
    known: HashMap<String, bool>,
    seen: HashMap<RowKey, Seen>,
}

/// What one profile answered.
#[derive(Debug)]
pub struct ProfileCosts {
    profile: String,
    /// Seconds since 1970, before the request went out.
    asked_at: f64,
    /// `None` when there is no answer to use.
    costs: Option<Vec<(String, ListedCost)>>,
    has_route: bool,
}

/// The view opened or closed: nothing of the last opening counts any more.
pub(super) fn restart(state: &mut AppState) {
    let costs = &mut state.fleet_costs;
    costs.wanted.clear();
    costs.known.clear();
    costs.seen.clear();
}

/// The open view has new rows.
pub(super) fn look(state: &mut AppState) -> Vec<AppEffect> {
    let (Some(snapshot), true) = (&state.fleet_snapshot, state.fleet.is_some()) else {
        return Vec::new();
    };
    let FleetCosts {
        wanted,
        known,
        seen,
        ..
    } = &mut *state.fleet_costs;
    let mut together = false;
    let rows = snapshot.rows.iter();
    for row in rows.filter(|row| row.backend == FleetBackend::Hermes) {
        let profile = &row.key.profile;
        let mut now = Seen {
            runs: matches!(row.state, RowState::Working | RowState::NeedsYou),
            messages: row.message_count,
            uncounted: false,
        };
        let turn_ended = seen.get(&row.key).is_some_and(|before| {
            let counted = before.messages != now.messages;
            if before.runs {
                now.uncounted = !now.runs && !counted;
                return !now.runs;
            }
            // A short turn shows only in the number of messages. One more is the prompt of a turn
            // that begins; it counts as soon as the answer is there as well.
            if !before.uncounted && now.messages == before.messages + 1 {
                now.messages = before.messages;
                return false;
            }
            now.uncounted = before.uncounted && !counted;
            !now.runs && counted && !before.uncounted
        });
        seen.insert(row.key.clone(), now);
        match known.get(profile) {
            None => {
                known.insert(profile.clone(), true);
                wanted.insert(profile.clone());
            }
            Some(true) if turn_ended => {
                wanted.insert(profile.clone());
                together = true;
            }
            Some(_) => {}
        }
    }
    next(state, together)
}

/// Ask for what is wanted, one read at a time.
fn next(state: &mut AppState, together: bool) -> Vec<AppEffect> {
    let costs = &mut state.fleet_costs;
    if costs.stage != Stage::Rests || costs.wanted.is_empty() {
        return Vec::new();
    }
    if together {
        costs.stage = Stage::Waits;
        return vec![AppEffect::FleetCosts(None)];
    }
    costs.stage = Stage::Asks;
    vec![AppEffect::FleetCosts(Some(std::mem::take(
        &mut costs.wanted,
    )))]
}

/// The ends of turns were waited for together.
pub(super) fn waited(state: &mut AppState) -> Vec<AppEffect> {
    state.fleet_costs.stage = Stage::Rests;
    if state.fleet.is_none() {
        return Vec::new();
    }
    next(state, false)
}

/// Hermes answered, or did not. What it does not know leaves the view as it is.
pub(super) fn answered(state: &mut AppState, answers: Vec<ProfileCosts>) -> Vec<AppEffect> {
    state.fleet_costs.stage = Stage::Rests;
    for answer in answers {
        if !answer.has_route {
            state
                .fleet_costs
                .known
                .insert(answer.profile.clone(), false);
        }
        if let (Some(fleet), Some(costs)) = (&state.fleet_service, answer.costs) {
            fleet.observe_costs(answer.profile, costs, answer.asked_at);
        }
    }
    if state.fleet.is_none() {
        return Vec::new();
    }
    next(state, true)
}

/// Carry out one step: wait for more ends, or ask for the costs of these profiles.
// The future is large, so it is built outside the loop that runs every effect.
#[inline(never)]
pub(super) fn spawn(executor: &Executor, state: &AppState, profiles: Option<BTreeSet<String>>) {
    let sender = executor.sender.clone();
    let Some(profiles) = profiles else {
        executor.spawn(async move {
            tokio::time::sleep(TOGETHER).await;
            let _ = sender.send(AppMessage::FleetCosts(None));
        });
        return;
    };
    let local = state.local_hermes();
    executor.spawn(async move {
        let mut answers = Vec::new();
        for profile in profiles {
            answers.push(ask(&local, profile).await);
        }
        let _ = sender.send(AppMessage::FleetCosts(Some(answers)));
    });
}

async fn ask(local: &LocalHermes, profile: String) -> ProfileCosts {
    let asked_at = crate::fleet::now_secs();
    let read = async {
        let gateway = local.discover().await.ok()?;
        let id = gateway.endpoint().resolve_profile(&profile).ok()?;
        Some(session_costs(&gateway.rest(id).ok()?, &profile).await)
    };
    let answer = read.await;
    ProfileCosts {
        asked_at,
        has_route: !matches!(answer, Some(Err(RestError::NotFound { .. }))),
        costs: answer
            .and_then(Result::ok)
            .map(|answer| listed_costs(&answer)),
        profile,
    }
}

#[cfg(test)]
mod tests;
