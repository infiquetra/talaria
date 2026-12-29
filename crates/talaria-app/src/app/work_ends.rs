//! One alert for one end of background work. Which ends are news and what they say is decided in
//! `talaria_core::background`.

use talaria_core::attention::{Activity, Alert};
use talaria_core::background::{EndAlerts, reported_ends};
use talaria_core::session::Cell;

use super::{AppEffect, AppState};

/// Another session is in front, so the list of the one before is not read any more.
pub(super) fn leave(state: &mut AppState) -> Option<AppEffect> {
    let alert = state.end_alerts.overdue(|_| false)?;
    send(state, alert).map(AppEffect::Alert)
}

/// The alerts for work that ended since the last message, in any session that Talaria still
/// hears of.
pub(super) fn alerts(state: &mut AppState) -> Vec<AppEffect> {
    let front = state.opened.iter_mut();
    let sessions = front.chain(state.retained_sessions.values_mut());
    let ends: Vec<_> = sessions
        .filter(|opened| opened.state.background().has_ends())
        .flat_map(|opened| opened.state.background_mut().take_ends())
        .collect();
    let mut effects = Vec::new();
    for end in ends {
        let alert = state.attention.work_ended(&end);
        if let Some(alert) = alert.and_then(|alert| send(state, alert)) {
            state.end_alerts.told(&end.id);
            effects.push(AppEffect::Alert(alert));
        }
    }
    let AppState {
        opened, end_alerts, ..
    } = &mut *state;
    let work = opened.as_ref().map(|opened| opened.state.background());
    let overdue = end_alerts.overdue(|id| work.is_some_and(|work| work.will_see_end(id)));
    if let Some(alert) = overdue.and_then(|alert| send(state, alert)) {
        effects.push(AppEffect::Alert(alert));
    }
    effects
}

/// Through the limit that all alerts share.
fn send(state: &mut AppState, alert: Alert) -> Option<Alert> {
    let alert = state.hub.on_foreground_alert(alert, state.attention_at)?;
    state
        .attention
        .record_admitted(state.attention_at, alert.kind);
    Some(alert)
}

/// The alert for something that happened in the session in front. The end of a turn that only
/// reports background work gives none beside the one for the work.
pub(super) fn of_activity(state: &mut AppState, was_end: bool, alert: Alert) -> Option<Alert> {
    let alert = if was_end {
        let AppState {
            opened, end_alerts, ..
        } = state;
        match opened {
            Some(opened) => {
                let ids = reports(opened.state.cells());
                let work = opened.state.background();
                end_alerts.turn_ended(ids, |id| work.will_see_end(id), alert)?
            }
            None => alert,
        }
    } else {
        alert
    };
    send(state, alert)
}

pub(super) fn is_turn_end(activity: &Activity) -> bool {
    matches!(activity, Activity::TurnEnded { .. })
}

/// The processes that the latest turn reports, when Hermes began it for them.
fn reports(cells: &[Cell]) -> Vec<String> {
    match cells.iter().rev().find(|cell| cell.starts_turn()) {
        Some(Cell::Notice(notice)) => notice
            .body
            .as_deref()
            .map(reported_ends)
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// The type of the field in the state.
pub(super) type Told = EndAlerts;

#[cfg(test)]
mod tests;
