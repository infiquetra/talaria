//! The keys and pastes of the shell hooks page, and what of them counts.

use std::time::Instant;

use ratatui::layout::Rect;
use talaria_app::app::UserAction;
use talaria_core::hooks::{HooksInput, HooksKey, HooksState, Phase};
use talaria_tui::hooks_view::{Watch, handle_key};
use talaria_tui::keys::{Key, KeyMap};

use crate::run::{CONFIRMATION_GUARD, HELD_KEY};

/// The action of a key. An answer to a question counts only after the whole question was on the
/// screen, and only as a press of its own, `before` being the time of the key before it.
pub(crate) fn key(
    page: &HooksState,
    key: Key,
    area: Rect,
    keymap: &KeyMap,
    watch: &Watch,
    before: Option<Instant>,
    now: Instant,
) -> Option<UserAction> {
    let mut input = handle_key(page, key, area, keymap)?;
    if input == HooksInput::Key(HooksKey::Enter)
        && matches!(page.phase(), Phase::Question(_))
        && let Err(held) = watch.answer(before, now, CONFIRMATION_GUARD, HELD_KEY)
    {
        input = HooksInput::Held(held);
    }
    Some(UserAction::Hooks(Box::new(input)))
}

/// A paste goes into the field with the cursor, and nowhere else.
pub(crate) fn paste(page: &HooksState, text: String) -> Option<UserAction> {
    page.takes_text()
        .then(|| UserAction::Hooks(Box::new(HooksInput::Text(text))))
}
