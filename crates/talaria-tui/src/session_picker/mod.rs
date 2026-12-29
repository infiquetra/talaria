//! The session picker overlay (#231).

pub mod draw;
mod foreign;
mod found;
mod window;

use ratatui::layout::Rect;
use talaria_core::directory::state::PickerState;

pub use draw::{PickerTheme, SessionPickerView, is_put_away_whole};

/// How far the text in front can be scrolled up, at most `wanted` rows. None when no text of an
/// old conversation is in front.
#[must_use]
pub fn preview_scroll(state: &PickerState, area: Rect, wanted: usize) -> Option<usize> {
    foreign::scroll_limit(state.foreign()?, area, wanted)
}

/// The rows of an old conversation that are on the screen at once.
#[must_use]
pub fn preview_height(area: Rect) -> usize {
    usize::from(foreign::page_height(area))
}

/// Whether a question is in front and every row of it is on the screen, so that a yes counts.
#[must_use]
pub fn is_question_whole(state: &PickerState, area: Rect) -> bool {
    state
        .foreign()
        .is_some_and(|foreign| foreign.asks() && foreign::is_question_whole(foreign, area))
}
