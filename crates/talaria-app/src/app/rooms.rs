//! The page of `/rooms`: when it is told something, and the way of its requests to Hermes.

use std::sync::Arc;
use std::time::Duration;

use hermes_client::Inbound;
use hermes_client::liveness::LinkEvent;
use hermes_contract::events::Notification;
use talaria_core::fleet::FleetRow;
use talaria_core::rooms::{RoomsEffect, RoomsInput, RoomsState};

use super::{
    AppEffect, AppMessage, AppState, Executor, LinkView, attention_next, fleet_input,
    fleet_snapshot_input, notice_lines, old_conversation_link,
};
use crate::connection::HostTarget;
use crate::fleet::FleetSnapshot;
use crate::rooms::{Gateway, go_on, list, log, send, state as room_state, stop};

/// The page while it is the one on the screen. The fleet view can stand over it.
pub(super) fn view(state: &AppState) -> Option<&RoomsState> {
    Some(&*state.rooms).filter(|page| page.is_open() && state.fleet.is_none())
}

fn connection(state: &AppState) -> Option<u64> {
    let is_connected = matches!(state.link_state, LinkView::Connected);
    is_connected.then_some(state.connection_generation)
}

/// Say which Hermes is in front, and what time it is.
fn tell_place(state: &mut AppState) {
    let host = match &state.host_target {
        HostTarget::Local => "",
        // No name of a remote Hermes can be a space.
        HostTarget::UnboundRemote => " ",
        HostTarget::Remote { config, .. } => config.name.as_str(),
    };
    // The time of day goes on while the computer sleeps.
    let now_ms = super::wall_ms();
    state.rooms.at(host, &state.launch_id, now_ms);
}

fn requests(effects: Vec<RoomsEffect>) -> impl Iterator<Item = AppEffect> {
    effects.into_iter().map(|effect| match effect {
        RoomsEffect::Tell(text) => notice_lines(&text),
        effect => AppEffect::Rooms(effect),
    })
}

#[inline(never)]
pub(super) fn open(state: &mut AppState) -> Vec<AppEffect> {
    state.rooms_host = state.profiles_host_epoch;
    tell_place(state);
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
    tell_place(state);
    let is_list = matches!(input, RoomsInput::Listed { .. });
    let effects = state.rooms.update(input);
    let named = if is_list {
        show_names(state)
    } else {
        Vec::new()
    };
    requests(effects).chain(named).chain(redraw).collect()
}

/// Put the names of the rooms into the titles of the sessions of their members.
pub(super) fn name_sessions(state: &AppState, snapshot: Arc<FleetSnapshot>) -> Arc<FleetSnapshot> {
    let title = |row: &FleetRow| state.rooms.member_title(&row.title, &row.key.profile);
    if !snapshot.rows.iter().any(|row| title(row).is_some()) {
        return snapshot;
    }
    let mut named = Arc::unwrap_or_clone(snapshot);
    for row in &mut named.rows {
        if let Some(title) = title(row) {
            row.title = title;
        }
    }
    Arc::new(named)
}

/// Read the names of rooms whose sessions are listed by their ids: once for each, on one connection.
pub(super) fn ask_names(state: &mut AppState) -> Option<AppEffect> {
    let connection = connection(state)?;
    let snapshot = state.fleet_snapshot.clone()?;
    tell_place(state);
    let titles = snapshot.rows.iter().map(|row| row.title.as_str());
    state
        .rooms
        .ask_names(titles, connection)
        .map(AppEffect::Rooms)
}

/// The names have come: show them in `/fleet` too.
fn show_names(state: &mut AppState) -> Vec<AppEffect> {
    let Some(before) = state.fleet_snapshot.clone() else {
        return Vec::new();
    };
    let named = name_sessions(state, Arc::clone(&before));
    if Arc::ptr_eq(&before, &named) {
        return Vec::new();
    }
    state.fleet_snapshot = Some(Arc::clone(&named));
    if state.fleet.is_none() {
        return Vec::new();
    }
    fleet_input(state, fleet_snapshot_input(&named))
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
        if !state.rooms.is_busy() {
            return Vec::new();
        }
        // What was sent is looked after while the page is closed.
        tell_place(state);
        let connection = connection(state);
        return requests(state.rooms.connection(connection)).collect();
    }
    if state.rooms_host != state.profiles_host_epoch {
        state.rooms.close();
        tell_place(state);
        let said = "The page of group chats was closed, because another Hermes is open now.";
        return vec![notice_lines(said), AppEffect::Redraw];
    }
    tell_place(state);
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
        RoomsEffect::Send {
            serial,
            key,
            event_id,
            text,
        } => executor.send_later(async move {
            let result = send(&gateway, &key, event_id, &text).await;
            answer(RoomsInput::Sent { serial, result })
        }),
        RoomsEffect::Stop {
            serial,
            key,
            cancel_id,
        } => executor.send_later(async move {
            let result = stop(&gateway, &key, cancel_id).await;
            answer(RoomsInput::Stopped { serial, result })
        }),
        RoomsEffect::Continue {
            serial,
            key,
            discussion,
        } => executor.send_later(async move {
            let result = go_on(&gateway, &key, discussion).await;
            answer(RoomsInput::Continued { serial, result })
        }),
        // It is a line of the conversation, which is made without a request.
        RoomsEffect::Tell(_) => {}
        RoomsEffect::Pause { serial, millis } => executor.send_later(async move {
            tokio::time::sleep(Duration::from_millis(millis)).await;
            answer(RoomsInput::Again { serial })
        }),
    }
}

#[cfg(test)]
mod tests;
