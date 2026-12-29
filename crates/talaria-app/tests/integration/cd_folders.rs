//! The folders behind `/cd`, from the typed line to the move.

use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
use talaria_app::cd_folders::{FolderLook, FolderLooks};
use talaria_app::sessions::OpenedSession;
use talaria_core::commands::folders::FolderListing;
use talaria_core::commands::{PaletteInput, RowKind};
use talaria_core::workspace::CdEffect;

const LONG: Duration = Duration::from_secs(30);

fn state_in(folder: &Path) -> AppState {
    let mut state = AppState::new("cd-folders");
    let mut value: Value =
        serde_json::from_str(include_str!("../data/running_turn.json")).expect("snapshot");
    value["session_id"] = json!("s1");
    value["running"] = json!(false);
    value["info"]["cwd"] = json!(folder.to_str().unwrap());
    let snapshot = serde_json::from_value(value).expect("contract snapshot");
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: OpenedSession::from_snapshot(snapshot),
            notice: None,
        },
    );
    state
}

fn typed(state: &mut AppState, text: &str) -> Vec<AppEffect> {
    update(
        state,
        AppMessage::ForegroundKey(UserAction::DraftEdited {
            text: text.into(),
            caret: text.len(),
            typed: true,
            recalled: false,
            now: Instant::now(),
        }),
    )
}

fn look(effects: Vec<AppEffect>) -> Option<FolderLook> {
    effects.into_iter().find_map(|effect| match effect {
        AppEffect::ListFolders(look) => Some(*look),
        _ => None,
    })
}

/// Run a look as the loop does, on the real disk.
fn read(look: FolderLook) -> (u64, FolderListing) {
    let (sender, answers) = mpsc::channel();
    FolderLooks::default().start(look, move |id, listing| {
        let _ = sender.send((id, listing));
    });
    answers.recv_timeout(LONG).expect("an answer")
}

/// Type `text` and let its answer arrive.
fn listed(state: &mut AppState, text: &str) -> Vec<String> {
    let effects = typed(state, text);
    let (request_id, listing) = read(look(effects).expect("a look"));
    let _ = update(
        state,
        AppMessage::FoldersListed {
            request_id,
            listing: Box::new(listing),
        },
    );
    let rows = state.palette.rows.iter();
    rows.filter(|row| row.kind == RowKind::Folder)
        .map(|row| row.name.clone())
        .collect()
}

fn key(state: &mut AppState, input: PaletteInput) -> Vec<AppEffect> {
    update(state, AppMessage::ForegroundKey(UserAction::Palette(input)))
}

#[test]
fn what_the_list_completes_arrives_at_that_folder() {
    let root = tempfile::tempdir().unwrap();
    let names = [
        "it's \"here\"",
        "größe 日本",
        "-",
        "$HOME; x",
        "two  blanks",
    ];
    for name in names {
        let folder = root.path().join("top").join(name).join("deep");
        std::fs::create_dir_all(folder).unwrap();
    }
    std::fs::create_dir(root.path().join("~else")).unwrap();
    let mut state = state_in(root.path());
    assert_eq!(listed(&mut state, "/cd "), ["top/"]);
    for name in names {
        let text = format!("/cd top/{name}");
        assert_eq!(listed(&mut state, &text), [format!("top/{name}/")]);
        let loaded = key(&mut state, PaletteInput::Accept);
        let line = format!("/cd top/{name}/");
        assert!(
            loaded
                .iter()
                .any(|effect| matches!(effect, AppEffect::LoadDraft(text) if *text == line)),
            "{line}"
        );
        let mut state = state_in(root.path());
        let _ = typed(&mut state, &line);
        let effects = update(
            &mut state,
            AppMessage::ForegroundKey(UserAction::Submit(line)),
        );
        let target = effects.iter().find_map(|effect| match effect {
            AppEffect::Cd(CdEffect::CheckFolder { target, .. }) => Some(target.clone()),
            _ => None,
        });
        assert_eq!(target, Some(root.path().join("top").join(name)));
    }
}

#[test]
fn a_tab_that_waited_changes_only_the_line_it_was_pressed_for() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("docs")).unwrap();
    let mut state = state_in(root.path());
    let effects = typed(&mut state, "/cd d");
    let _ = key(&mut state, PaletteInput::Accept);
    assert_eq!(state.draft, "/cd d", "nothing waits for the disk");
    let (request_id, listing) = read(look(effects).unwrap());
    let effects = update(
        &mut state,
        AppMessage::FoldersListed {
            request_id,
            listing: Box::new(listing),
        },
    );
    assert!(effects.iter().any(|effect| matches!(
        effect,
        AppEffect::CompleteDraft { from, to } if from == "/cd d" && to == "/cd docs/"
    )));
}

#[test]
fn a_remote_session_shows_the_usage_and_reads_no_disk() {
    let root = tempfile::tempdir().unwrap();
    let mut state = state_in(root.path());
    state.attached_to_remote_gateway();
    assert_eq!(look(typed(&mut state, "/cd ")), None);
    let rows: Vec<_> = state.palette.rows.iter().map(|row| row.kind).collect();
    assert_eq!(rows, [RowKind::Hint]);

    let mut none = AppState::new("no-session");
    assert_eq!(look(typed(&mut none, "/cd ")), None);
}
