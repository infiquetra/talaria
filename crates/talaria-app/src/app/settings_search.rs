//! The settings that the slash list searches: read once, when somebody first searches.

use std::sync::Arc;

use talaria_core::commands::{PaletteInput, SettingsSearch};
use talaria_core::settings::{SettingsIndex, SettingsInput};

use super::{AppEffect, AppMessage, AppState, Executor, palette, settings_input};

/// Which read the list waits for. The answer to an older one is not for this list.
#[derive(Default)]
pub(super) struct SettingsRead {
    request: u64,
    profile: String,
}

/// Another profile or another Hermes can have other settings: forget what was read.
pub(super) fn follow_profile(state: &mut AppState) {
    if state.settings_read.profile != state.profile {
        state.settings_read.profile.clone_from(&state.profile);
        forget(state);
    }
}

pub(super) fn forget(state: &mut AppState) {
    state.settings_read.request += 1;
    state.palette.settings = SettingsSearch::Unread;
}

pub(super) fn read(state: &mut AppState) -> AppEffect {
    state.settings_read.request += 1;
    AppEffect::ReadSettings {
        request: state.settings_read.request,
        profile: state.profile.clone(),
        home: state.hermes_home.clone(),
    }
}

pub(super) fn arrived(
    state: &mut AppState,
    request: u64,
    index: Option<Arc<SettingsIndex>>,
) -> Vec<AppEffect> {
    if request != state.settings_read.request {
        return Vec::new();
    }
    let (mut effects, _) = palette(state, PaletteInput::Settings(index));
    effects.push(AppEffect::Redraw);
    effects
}

/// Open `/config` on the setting that was chosen in the list.
pub(super) fn open(state: &mut AppState, key: String) -> Vec<AppEffect> {
    let profile = state.profile.clone();
    settings_input(state, SettingsInput::OpenAt { profile, key }, None)
}

/// Read them on the side, over the same way that `/config` takes.
pub(super) fn spawn(executor: &Executor, request: u64, profile: String, home: std::path::PathBuf) {
    executor.send_later(async move {
        let index = match crate::settings::discover_service(home).await {
            Some(service) => service.settings_index(&profile).await.ok(),
            None => None,
        };
        AppMessage::SettingsRead {
            request,
            index: index.map(Arc::new),
        }
    });
}
