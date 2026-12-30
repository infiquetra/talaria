//! The keys of the page of group chats.

use crossterm::event::{Event, MouseEventKind};
use talaria_app::app::UserAction;
use talaria_core::rooms::RoomsState;
use talaria_tui::keys::{Action, Key, KeyCode, KeyContext, KeyKind, KeyMap, Mods};
use talaria_tui::rooms_view::{Sheet, handle_key};

/// What an event does on the page. A paste does nothing: there is nothing to write into.
pub(crate) fn actions(
    page: &RoomsState,
    event: Event,
    keymap: &KeyMap,
    sheet: &mut Sheet,
) -> Vec<UserAction> {
    let key = match event {
        Event::Key(raw) => Key::from(raw),
        Event::Mouse(mouse) => {
            let code = match mouse.kind {
                MouseEventKind::ScrollUp => KeyCode::Up,
                MouseEventKind::ScrollDown => KeyCode::Down,
                _ => return Vec::new(),
            };
            Key {
                code,
                mods: Mods::default(),
                kind: KeyKind::Press,
            }
        }
        _ => return Vec::new(),
    };
    // The page names this key where a member needs an approval.
    let action = keymap.resolve(&key, KeyContext::Composer);
    if action == Some(Action::AttentionNext) && key.kind == KeyKind::Press {
        return vec![UserAction::AttentionNext];
    }
    let input = handle_key(page, key, keymap, sheet);
    let action = input.map(|input| UserAction::Rooms(Box::new(input)));
    action.into_iter().collect()
}
