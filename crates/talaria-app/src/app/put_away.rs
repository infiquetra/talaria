//! Ending a session, archiving one and taking it back: from the views to Hermes, and what became
//! of it to the views, the fleet and the chat.

use std::collections::HashSet;

use talaria_core::fleet_view::{FleetViewEffect, FleetViewInput};
use talaria_core::put_away::{Change, Input, Order, Outcome, Place, Work, change, sentence};

use super::*;
use crate::put_away::archived::{self, Source};
use crate::put_away::{Gateway, run};

/// For a chat, where no key undoes an archive.
const HOW_BACK: &str = "/resume has it among the archived conversations.";

/// What Hermes was asked for and has not answered.
#[derive(Default)]
pub(super) struct Running {
    ops: HashSet<u64>,
    /// `/resume` closed meanwhile, and its connection with it once nothing needs it.
    close_side: bool,
}

/// What became of an order.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub op: u64,
    pub order: Order,
    pub outcome: Outcome,
}

/// The number of a new order, and the effect that carries it out.
pub(super) fn send(state: &mut AppState, order: Order) -> (Input, AppEffect) {
    let op = state.next_op();
    state.put_away.ops.insert(op);
    if order.place == Place::Fleet && !matches!(order.work, Work::Look(_)) {
        // The peek of this session closes with it.
        state.peek_frame = None;
    }
    let effect = AppEffect::PutAway {
        op,
        order: Box::new(order),
    };
    (Input::Sent(op), effect)
}

/// Whether the side connection may close now. If not, it closes after the last answer.
pub(super) fn may_close_side(state: &mut AppState) -> bool {
    state.put_away.close_side = !state.put_away.ops.is_empty();
    !state.put_away.close_side
}

pub(super) fn answered(state: &mut AppState, done: Done) -> Vec<AppEffect> {
    let Done { op, order, outcome } = done;
    state.put_away.ops.remove(&op);
    let mut effects = Vec::new();
    if let Some(fleet) = &state.fleet_service {
        match change(&outcome, order.key.clone()) {
            Some(Change::Ended(key)) => fleet.put_away(key, false),
            Some(Change::Archived(key)) => fleet.put_away(key, true),
            Some(Change::TakenBack(key)) => fleet.taken_back(key),
            None => {}
        }
    }
    let in_picker = order.place == Place::Resume
        && state
            .picker
            .as_ref()
            .is_some_and(|picker| picker.put_away().is_waiting_for(op));
    let in_fleet = order.place == Place::Fleet
        && state
            .fleet
            .as_ref()
            .is_some_and(|fleet| fleet.put_away().is_waiting_for(op));
    if in_picker {
        let input = Box::new(Input::Answered { op, outcome });
        effects.extend(picker_input(state, PickerInput::PutAway(input)));
        effects.push(AppEffect::Redraw);
    } else if in_fleet {
        let input = Box::new(Input::Answered { op, outcome });
        effects.extend(fleet_input(state, FleetViewInput::PutAway(input)));
    } else if !matches!(order.work, Work::Look(_)) {
        // The view is closed, so the chat says it.
        let mut text = sentence(Place::Fleet, order.work.deed(), &order.title, &outcome);
        if matches!(outcome, Outcome::Archived(_)) {
            text = format!("{text} {HOW_BACK}");
        }
        effects.push(notice_lines(&text));
    }
    if state.put_away.close_side && state.put_away.ops.is_empty() {
        state.put_away.close_side = false;
        if state.picker.is_none() {
            effects.push(AppEffect::CloseSide);
        }
    }
    effects
}

// The future is large, so it is built outside the loop that runs every effect.
#[inline(never)]
pub(super) fn spawn(executor: &Executor, state: &AppState, op: u64, order: Order) {
    let gateway = Gateway {
        link: old_conversation_link(executor, state),
        profile: order.key.profile.clone(),
    };
    // A peek holds the session open, and Talaria would keep it alive itself.
    let closing = (order.place == Place::Fleet && !matches!(order.work, Work::Look(_)))
        .then_some(state.peek_worker.as_ref())
        .flatten()
        .map(|worker| worker.run(FleetViewEffect::ClosePeek));
    let sender = executor.sender.clone();
    executor.spawn(async move {
        if let Some(closing) = closing {
            drop(tokio::time::timeout(Duration::from_secs(3), closing).await);
        }
        let outcome = run(&gateway, &order).await;
        let _ = sender.send(AppMessage::PutAway(Box::new(Done { op, order, outcome })));
    });
}

#[inline(never)]
pub(super) fn spawn_list(
    executor: &Executor,
    state: &AppState,
    generation: u64,
    profiles: Vec<String>,
) {
    let source = match &state.host_target {
        HostTarget::Local => Source::Local(state.local_hermes()),
        HostTarget::Remote { config, store } => Source::Remote {
            config: config.clone(),
            store: store.as_ref().clone(),
        },
        HostTarget::UnboundRemote => Source::Unbound,
    };
    let sender = executor.sender.clone();
    executor.spawn(async move {
        for profile in profiles {
            let input = match archived::list(&source, &profile).await {
                Ok(archived) => PickerInput::ListedArchived {
                    generation,
                    profile,
                    rows: archived.rows,
                    skipped: archived.skipped,
                    has_more: archived.has_more,
                },
                Err(reason) => PickerInput::ListFailed {
                    generation,
                    profile,
                    origin: talaria_core::directory::rows::RowOrigin::Archived,
                    reason,
                },
            };
            let _ = sender.send(AppMessage::Picker(input));
        }
    });
}
