//! The keys and pastes of the page of group chats, and what of them counts.

use std::time::Instant;

use crossterm::event::{Event, MouseEventKind};
use talaria_app::app::UserAction;
use talaria_core::rooms::{RoomsInput, RoomsState};
use talaria_tui::keys::{Action, Key, KeyContext, KeyKind, KeyMap};
use talaria_tui::rooms_view::{Sheet, handle_key, paste, scroll};

use crate::run::{CONFIRMATION_GUARD, HELD_KEY};

/// What an event does on the page. An answer to the question before a stop counts only after the
/// whole question was on the screen, and only as a press of its own, `before` being the time of the
/// key before it.
pub(crate) fn actions(
    page: &RoomsState,
    event: Event,
    keymap: &KeyMap,
    sheet: &mut Sheet,
    before: Option<Instant>,
    now: Instant,
) -> Vec<UserAction> {
    let act = |input: Option<RoomsInput>| -> Vec<UserAction> {
        let action = input.map(|input| UserAction::Rooms(Box::new(input)));
        action.into_iter().collect()
    };
    let key = match event {
        Event::Key(raw) => Key::from(raw),
        Event::Mouse(mouse) => {
            return match mouse.kind {
                MouseEventKind::ScrollUp => act(scroll(page, true, sheet)),
                MouseEventKind::ScrollDown => act(scroll(page, false, sheet)),
                _ => Vec::new(),
            };
        }
        Event::Paste(text) => return act(paste(page, &text, sheet)),
        _ => return Vec::new(),
    };
    // The page names this key where a member needs an approval.
    let action = keymap.resolve(&key, KeyContext::Composer);
    if action == Some(Action::AttentionNext) && key.kind == KeyKind::Press {
        return vec![UserAction::AttentionNext];
    }
    let mut input = handle_key(page, key, keymap, sheet);
    if input == Some(RoomsInput::Answer(true))
        && sheet
            .question()
            .answer(before, now, CONFIRMATION_GUARD, HELD_KEY)
            .is_err()
    {
        input = Some(RoomsInput::Hasty);
    }
    act(input)
}
