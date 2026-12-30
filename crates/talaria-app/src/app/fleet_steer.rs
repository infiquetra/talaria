//! Words from the fleet view for the running turn of the session in front.
//!
//! The view hands them over like those for any other row. The call leaves the queue of the
//! session alone, and nothing here makes a prompt of the words.

use std::collections::HashSet;

use talaria_core::directory::rows::RowKey;
use talaria_core::fleet_view::{FleetViewInput, SteerInput, SteerOutcome};
use talaria_core::session::{Effect, TurnState};

use super::{AppEffect, AppState, fleet_foreground_key, fleet_input};
use crate::peek::{SteerAnswer, SteerCall};

/// What outlives one opening of the view.
#[derive(Default)]
pub(super) struct FleetSteer {
    /// Profiles whose Hermes has no steer.
    without: HashSet<String>,
    /// How the words in the session in front stood at the last look: waiting, open.
    seen: (bool, bool),
}

fn settled(input: SteerInput) -> FleetViewInput {
    FleetViewInput::Steer(Box::new(input))
}

/// The view opened: tell it what an earlier one learned.
pub(super) fn opened(state: &mut AppState) {
    let without = state.fleet_steer.without.clone();
    if let Some(view) = state.fleet.as_mut() {
        view.set_without_steer(without);
    }
}

/// The view closes.
pub(super) fn closed(state: &mut AppState, view: &talaria_core::fleet_view::FleetViewState) {
    state.fleet_steer.without.clone_from(view.without_steer());
    state.fleet_steer.seen = (false, false);
}

/// The key in the reply line of the session in front.
pub(super) fn start(state: &mut AppState, key: RowKey, text: String) -> AppEffect {
    let effect = state
        .opened
        .as_ref()
        .and_then(|opened| talaria_core::queue::hand_over(&opened.state, text));
    match effect {
        Some(effect) => AppEffect::FleetSteer { key, effect },
        None => AppEffect::FleetInput(settled(SteerInput::Done {
            key,
            outcome: SteerOutcome::NothingRuns,
        })),
    }
}

/// The call of [`start`], or the answer when there is no connection.
pub(super) fn call(
    state: &AppState,
    key: &RowKey,
    effect: Effect,
) -> Result<SteerCall, Box<SteerAnswer>> {
    let client = state
        .service
        .as_ref()
        .and_then(crate::sessions::SessionService::client)
        .cloned();
    match client {
        Some(client) => Ok(SteerCall::new(
            client,
            &key.session_id,
            effect,
            state.peek_timeouts.call,
        )),
        None => Err(Box::new(SteerAnswer::not_connected())),
    }
}

/// Hermes answered.
pub(super) fn answered(state: &mut AppState, key: RowKey, answer: SteerAnswer) -> Vec<AppEffect> {
    let session = match &mut state.opened {
        Some(opened) if opened.session_id == key.session_id => Some(opened),
        _ => state.retained_sessions.get_mut(&key),
    };
    let outcome = match session {
        Some(opened) => answer.settle(&mut opened.state),
        None => answer.outcome(),
    };
    if outcome == SteerOutcome::HandedOver {
        state.fleet_steer.seen = (true, true);
    }
    fleet_input(state, settled(SteerInput::Done { key, outcome }))
}

/// Tell the view how the turn in front went on with its words. Words of the composer are left
/// for the composer.
pub(super) fn follow(state: &mut AppState) -> Vec<AppEffect> {
    let Some(key) = fleet_foreground_key(state) else {
        return Vec::new();
    };
    let (Some(view), Some(opened)) = (state.fleet.as_mut(), state.opened.as_mut()) else {
        return Vec::new();
    };
    view.front_runs(&key, *opened.state.turn() == TurnState::Running);
    if !view.follows_words(&key) {
        return Vec::new();
    }
    let handed = &mut opened.state.queue.handed;
    let now = (handed.is_waiting(), handed.is_open());
    let was = std::mem::replace(&mut state.fleet_steer.seen, now);
    let input = if let Some(text) = handed.take_unread() {
        SteerInput::Returned {
            key,
            text,
            certain: true,
        }
    } else if was.1 && !now.1 {
        SteerInput::Read(key)
    } else if was.0 && !now.0 {
        SteerInput::Step(key)
    } else {
        return Vec::new();
    };
    fleet_input(state, settled(input))
}
