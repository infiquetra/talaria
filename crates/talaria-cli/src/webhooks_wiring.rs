//! The keys of the page of webhooks, and which of them count.

use std::time::Instant;

use ratatui::layout::Rect;
use talaria_core::connectors::{ConnectorsInput, ConnectorsKey, ConnectorsView};
use talaria_tui::connectors::webhooks::{question_sight, scrolled};
use talaria_tui::hooks_view::Watch;
use talaria_tui::keys::{Key, KeyCode, KeyKind, Mods};

use crate::run::{CONFIRMATION_GUARD, HELD_KEY};

/// What was on the screen, and when the key that switches was down.
#[derive(Default)]
pub(crate) struct WebhooksWatch {
    question: Watch,
    switched: Option<Instant>,
}

impl WebhooksWatch {
    /// Take note of what was drawn just now.
    pub(crate) fn drawn(&mut self, view: Option<&ConnectorsView>, area: Rect, now: Instant) {
        let sight = view.and_then(|view| question_sight(view, area));
        self.question.note(sight, area.width, now);
    }

    /// What a key does on the page. `action` is what it stands for in `/messaging`, and `before`
    /// the time of the key before it. A yes counts only after the whole question was on the
    /// screen, and a switch only as a press of its own: a held key would go on after the answer.
    pub(crate) fn key(
        &mut self,
        view: &ConnectorsView,
        key: Key,
        action: Option<ConnectorsKey>,
        area: Rect,
        before: Option<Instant>,
        now: Instant,
    ) -> Option<ConnectorsInput> {
        let is_press = key.kind == KeyKind::Press;
        let action = if key.code == KeyCode::Esc && key.mods == Mods::default() {
            ConnectorsKey::Close
        } else {
            action?
        };
        if let Some(top) = scrolled(view, action, area) {
            return Some(ConnectorsInput::ReviewScroll(top));
        }
        match action {
            ConnectorsKey::Up | ConnectorsKey::Down => {}
            ConnectorsKey::Toggle => {
                let last = self.switched.replace(now);
                if !is_press || last.is_some_and(|last| now < last + HELD_KEY) {
                    return None;
                }
            }
            _ if !is_press => return None,
            ConnectorsKey::Confirm => {
                let guard = CONFIRMATION_GUARD;
                if let Err(held) = self.question.answer(before, now, guard, HELD_KEY) {
                    return Some(ConnectorsInput::WebhookHeld(held));
                }
            }
            _ => {}
        }
        Some(ConnectorsInput::Key(action))
    }
}
