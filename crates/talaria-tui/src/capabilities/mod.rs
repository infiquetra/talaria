mod render;
mod setup;

#[doc(hidden)]
pub use render::skill_preview_render_count;
pub use render::{draw_capabilities, draw_capabilities_with_secret, draw_capabilities_with_theme};

use crate::keys::{Key, KeyCode, KeyContext, KeyKind, KeyMap};
pub use talaria_core::capabilities::{CapInput, CapTab, CapView, KeyAction};

/// Resolve the binding first so a modal or a text field still takes precedence.
pub fn route_capabilities_in_area(
    view: &CapView,
    map: &KeyMap,
    key: &Key,
    area: ratatui::layout::Rect,
    views: &crate::theme::surfaces::ViewStyles,
) -> Option<CapInput> {
    if view.dialog
        && let Some(
            action @ (KeyAction::Up
            | KeyAction::Down
            | KeyAction::PageUp
            | KeyAction::PageDown
            | KeyAction::Home
            | KeyAction::End),
        ) = map.resolve_capabilities(KeyContext::Capabilities, key)
        && key.kind != KeyKind::Release
    {
        // A question that does not fit scrolls. To answer it, a person must be able to read it.
        let max_offset = render::message_scroll_limit(view, area);
        if max_offset > 0 {
            return Some(CapInput::ScrollDetail {
                key: action,
                max_offset,
            });
        }
    }
    let input = route_capabilities(view, map, key)?;
    if view.detail_focus
        && view.skill_metadata.is_some()
        && let CapInput::Key(
            key @ (KeyAction::Up
            | KeyAction::Down
            | KeyAction::PageUp
            | KeyAction::PageDown
            | KeyAction::Home
            | KeyAction::End),
        ) = input
    {
        return Some(CapInput::ScrollDetail {
            key,
            max_offset: render::detail_scroll_limit(view, area, views),
        });
    }
    Some(input)
}

/// Translate a key into an overlay input, giving text entry its fixed keys.
pub fn route_capabilities(view: &CapView, map: &KeyMap, key: &Key) -> Option<CapInput> {
    if key.kind == KeyKind::Release {
        return None;
    }
    if view.secret.is_some() {
        // The characters of a key stay with the terminal. Here only the way out counts.
        return (key.code == KeyCode::Esc).then_some(CapInput::Key(KeyAction::Cancel));
    }
    if view.text_focus {
        if key.mods.ctrl || key.mods.alt || key.mods.super_key || key.mods.other {
            return None;
        }
        return match key.code {
            KeyCode::Char(c) if !c.is_control() => Some(CapInput::Char(c)),
            KeyCode::Backspace if !key.mods.shift => Some(CapInput::Backspace),
            KeyCode::Enter if !key.mods.shift => Some(CapInput::Key(KeyAction::Enter)),
            KeyCode::Esc if !key.mods.shift => Some(CapInput::Key(KeyAction::Cancel)),
            _ => None,
        };
    }
    if view.dialog || view.hints == "y confirm  any other key cancels" {
        return Some(CapInput::Key(
            if map.resolve_capabilities(KeyContext::Capabilities, key) == Some(KeyAction::Confirm) {
                KeyAction::Confirm
            } else {
                KeyAction::Cancel
            },
        ));
    }
    map.resolve_capabilities(KeyContext::Capabilities, key)
        .map(CapInput::Key)
}
