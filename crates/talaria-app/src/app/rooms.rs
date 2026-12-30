//! The page of `/rooms`: when it is told something, and the way of its requests to Hermes.

use std::time::Duration;

use hermes_client::Inbound;
use hermes_client::liveness::LinkEvent;
use hermes_contract::events::Notification;
use talaria_core::rooms::{RoomsEffect, RoomsInput, RoomsState};

use super::{
    AppEffect, AppMessage, AppState, Executor, LinkView, attention_next, notice_lines,
    old_conversation_link,
};
use crate::connection::HostTarget;
use crate::rooms::{Gateway, list, log, state as room_state};

/// The page while it is the one on the screen. The fleet view can stand over it.
pub(super) fn view(state: &AppState) -> Option<&RoomsState> {
    Some(&*state.rooms).filter(|page| page.is_open() && state.fleet.is_none())
}

fn connection(state: &AppState) -> Option<u64> {
    let is_connected = matches!(state.link_state, LinkView::Connected);
    is_connected.then_some(state.connection_generation)
}

fn requests(effects: Vec<RoomsEffect>) -> impl Iterator<Item = AppEffect> {
    effects.into_iter().map(AppEffect::Rooms)
}

#[inline(never)]
pub(super) fn open(state: &mut AppState) -> Vec<AppEffect> {
    state.rooms_host = state.profiles_host_epoch;
    let is_remote = !matches!(state.host_target, HostTarget::Local);
    let connection = connection(state);
    let effects = state.rooms.open(connection, is_remote);
    requests(effects).chain([AppEffect::Redraw]).collect()
}

#[inline(never)]
pub(super) fn input(state: &mut AppState, input: RoomsInput) -> Vec<AppEffect> {
    // The screen tells these after it was drawn. They change nothing on it.
    let is_drawn = matches!(input, RoomsInput::Shown(_));
    let redraw = (state.rooms.is_open() && !is_drawn).then_some(AppEffect::Redraw);
    let effects = state.rooms.update(input);
    requests(effects).chain(redraw).collect()
}

/// Hermes says that rooms have changed. Nothing for any other event.
pub(super) fn changed(state: &mut AppState, event: &LinkEvent) -> Option<Vec<AppEffect>> {
    let LinkEvent::Inbound {
        item: Inbound::Event(event),
        ..
    } = event
    else {
        return None;
    };
    let Notification::GroupsChanged(changed) = &event.frame.notification else {
        return None;
    };
    let effects = state.rooms.changed(changed.room_ids.as_deref());
    Some(requests(effects).collect())
}

/// Tell the page what became of the connection and whether something stands over it.
pub(super) fn follow(state: &mut AppState) -> Vec<AppEffect> {
    if !state.rooms.is_open() {
        return Vec::new();
    }
    if state.rooms_host != state.profiles_host_epoch {
        state.rooms.close();
        let said = "The page of group chats was closed, because another Hermes is open now.";
        return vec![notice_lines(said), AppEffect::Redraw];
    }
    let was_connected = state.rooms.is_connected();
    let connection = connection(state);
    let mut effects = state.rooms.connection(connection);
    effects.extend(state.rooms.cover(state.fleet.is_some()));
    let is_same = effects.is_empty() && was_connected == state.rooms.is_connected();
    let redraw = (!is_same).then_some(AppEffect::Redraw);
    requests(effects).chain(redraw).collect()
}

/// Go to the request that waits longest. When there is none, the page says so: a line in the
/// conversation would stand behind it.
pub(super) fn attention(state: &mut AppState) -> Vec<AppEffect> {
    let mut effects = attention_next(state);
    for effect in &mut effects {
        if let AppEffect::CommitLines(lines) = effect {
            let text = lines.join(" ");
            state.rooms.tell(text.trim_start_matches("· ").to_owned());
            *effect = AppEffect::Redraw;
        }
    }
    effects
}

#[inline(never)]
pub(super) fn run(effect: RoomsEffect, state: &AppState, executor: &Executor) {
    let gateway = Gateway::new(old_conversation_link(executor, state));
    let answer = |input| AppMessage::Rooms(Box::new(input));
    match effect {
        RoomsEffect::List { serial } => executor.send_later(async move {
            let result = list(&gateway).await;
            answer(RoomsInput::Listed { serial, result })
        }),
        RoomsEffect::State {
            serial,
            key,
            with_disbanded,
        } => executor.send_later(async move {
            let result = room_state(&gateway, &key, with_disbanded).await;
            answer(RoomsInput::State { serial, result })
        }),
        RoomsEffect::Log {
            serial,
            key,
            since,
            limit,
        } => executor.send_later(async move {
            let result = log(&gateway, &key, since, limit).await;
            answer(RoomsInput::Log { serial, result })
        }),
        RoomsEffect::Pause { serial, millis } => executor.send_later(async move {
            tokio::time::sleep(Duration::from_millis(millis)).await;
            answer(RoomsInput::Again { serial })
        }),
    }
}

#[cfg(test)]
mod tests;
