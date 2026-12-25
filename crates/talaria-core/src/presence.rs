//! Session presence and terminal idle time for the current gateway binding.

use std::time::Duration;

use hermes_contract::schemas::{Basis, ClientActivityParams, SessionsItem};

const MAX_SESSIONS: usize = 16;
const KEY_REPORT_INTERVAL: Duration = Duration::from_secs(30);

/// Computes presence reports from the current binding's view, keys and terminal state.
#[derive(Debug, Default)]
pub struct PresenceTracker {
    enabled: bool,
    sessions: Vec<SessionsItem>,
    last_activity: Option<Duration>,
    last_report: Option<Duration>,
    away: bool,
}

impl PresenceTracker {
    /// Start a fresh binding with the gateway's negotiated capability.
    pub fn bind(&mut self, client_activity: bool) {
        *self = Self {
            enabled: client_activity,
            ..Self::default()
        };
    }

    /// Report changes to the bounded view, keeping the foreground session first.
    pub fn view<'a>(
        &mut self,
        now: Duration,
        foreground: Option<&'a str>,
        other_views: impl IntoIterator<Item = &'a str>,
        can_alert: bool,
    ) -> Option<ClientActivityParams> {
        if !self.enabled {
            return None;
        }

        let mut candidates = foreground.into_iter().chain(other_views).peekable();
        // Match the existing prefix before allocating or parsing any session IDs.
        let prefix_len = self
            .sessions
            .iter()
            .take_while(|id| candidates.next_if_eq(&id.as_str()).is_some())
            .count();
        if prefix_len == self.sessions.len()
            && (prefix_len == MAX_SESSIONS || candidates.peek().is_none())
        {
            return None;
        }

        let mut sessions = self.sessions[..prefix_len].to_vec();
        for id in candidates {
            if !sessions.iter().any(|session| session.as_str() == id)
                && let Ok(session) = SessionsItem::try_from(id)
            {
                sessions.push(session);
                if sessions.len() == MAX_SESSIONS {
                    break;
                }
            }
        }
        if sessions == self.sessions {
            return None;
        }
        self.sessions = sessions;
        Some(self.report(now, can_alert))
    }

    /// Record terminal activity and send a key-only report when the interval permits.
    pub fn key(&mut self, now: Duration, can_alert: bool) -> Option<ClientActivityParams> {
        if !self.enabled || self.away {
            return None;
        }
        self.last_activity = self.last_activity.max(Some(now));
        if self.sessions.is_empty()
            || self
                .last_report
                .is_some_and(|last| now.saturating_sub(last) < KEY_REPORT_INTERVAL)
        {
            return None;
        }
        Some(self.report(now, can_alert))
    }

    /// Report a suspend or a return to the terminal immediately after the first view.
    pub fn set_away(
        &mut self,
        now: Duration,
        away: bool,
        can_alert: bool,
    ) -> Option<ClientActivityParams> {
        // A shell may have stopped us directly, without a preceding Ctrl+Z.
        if !self.enabled || (self.away && away) {
            return None;
        }
        self.away = away;
        if !away {
            self.last_activity = self.last_activity.max(Some(now));
        }
        self.last_report?;
        Some(self.report(now, can_alert))
    }

    fn report(&mut self, now: Duration, can_alert: bool) -> ClientActivityParams {
        let last_activity = *self.last_activity.get_or_insert(now);
        self.last_report = self.last_report.max(Some(now));
        // With no session in view the report withdraws presence. Hermes 1.1 reads an empty list
        // with this field as "the person is at this computer", so only a view carries it.
        let can_alert = (!self.sessions.is_empty()).then_some(can_alert);
        ClientActivityParams {
            sessions: self.sessions.clone(),
            basis: Basis::Page,
            idle_seconds: now.saturating_sub(last_activity).as_secs_f64(),
            can_alert,
            away: self.away,
        }
    }
}
