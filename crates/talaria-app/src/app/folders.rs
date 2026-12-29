//! The folders behind `/cd`: which place to look in, and what the answer does to the line.

use std::path::PathBuf;
use std::time::Duration;

use talaria_core::commands::folders::{FolderListing, plans};
use talaria_core::commands::{PaletteEffect, PaletteInput};

use crate::cd_folders::FolderLook;

use super::{AppEffect, AppMessage, AppState, Executor, palette};

/// The look for a changed line. Nothing without a session, because `/cd` would move none, and
/// nothing on a remote, because its folders are not on this computer's disk.
pub(super) fn look(
    state: &AppState,
    request_id: u64,
    typed: &str,
    after: Duration,
) -> Option<AppEffect> {
    let is_here = state.chosen_remote().is_none() && state.remote_target.is_none();
    if !is_here || state.opened.is_none() || state.session_gone {
        return None;
    }
    let session = state.folder.cwd.as_ref().map(PathBuf::from);
    let plans = plans(typed, session.as_deref(), state.home.as_deref());
    (!plans.is_empty()).then(|| {
        AppEffect::ListFolders(Box::new(FolderLook {
            request_id,
            plans,
            session,
            home: state.home.clone(),
            after,
        }))
    })
}

/// The folders arrived. A Tab that was pressed before them completes the line now, unless the
/// person typed on in the meantime.
pub(super) fn arrived(
    state: &mut AppState,
    request_id: u64,
    listing: FolderListing,
) -> Vec<AppEffect> {
    let (mut effects, produced) = palette(
        state,
        PaletteInput::FoldersArrived {
            request_id,
            listing,
        },
    );
    effects.extend(produced.into_iter().filter_map(|effect| match effect {
        PaletteEffect::ReplaceDraft { text } => Some(AppEffect::CompleteDraft {
            from: state.draft.clone(),
            to: text,
        }),
        _ => None,
    }));
    effects.push(AppEffect::Redraw);
    effects
}

pub(super) fn spawn(executor: &Executor, look: FolderLook) {
    let sender = executor.sender.clone();
    executor
        .folder_looks
        .start(look, move |request_id, listing| {
            let _ = sender.send(AppMessage::FoldersListed {
                request_id,
                listing: Box::new(listing),
            });
        });
}
