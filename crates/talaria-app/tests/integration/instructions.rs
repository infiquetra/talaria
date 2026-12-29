//! The page of `/instructions`: whom it belongs to, and what a person hears about it.

use std::time::Duration;

use serde_json::{Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
use talaria_app::context::ContextBlock;
use talaria_app::instructions::{Folders, check};
use talaria_app::sessions::OpenedSession;
use talaria_core::context::breakdown::{Breakdown, FileStatus};
use talaria_core::instructions::{
    Files, InstructionFile, InstructionsEffect, InstructionsInput, InstructionsKey, Phase, Place,
    Standing, Verdict,
};

fn open(state: &mut AppState, id: &str) {
    let mut value: Value =
        serde_json::from_str(include_str!("../data/running_turn.json")).expect("snapshot");
    value["session_id"] = json!(id);
    value["running"] = json!(false);
    let snapshot = serde_json::from_value(value).expect("contract snapshot");
    let _ = update(
        state,
        AppMessage::Opened {
            opened: OpenedSession::from_snapshot(snapshot),
            notice: None,
        },
    );
}

fn input(state: &mut AppState, input: InstructionsInput) -> Vec<InstructionsEffect> {
    requests(update(
        state,
        AppMessage::User(UserAction::Instructions(input)),
    ))
}

fn requests(effects: Vec<AppEffect>) -> Vec<InstructionsEffect> {
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            AppEffect::Instructions(effect) => Some(effect),
            _ => None,
        })
        .collect()
}

fn command(state: &mut AppState) -> u64 {
    let submit = UserAction::Submit("/instructions".into());
    match requests(update(state, AppMessage::ForegroundKey(submit)))[..] {
        [InstructionsEffect::Read { generation }] => generation,
        ref other => panic!("{other:?}"),
    }
}

fn files(path: &str) -> Files {
    Files {
        place: Place::Here,
        is_read: true,
        files: vec![InstructionFile {
            label: "AGENTS.md".into(),
            path: Some(path.into()),
            tokens: Some(3),
            standing: Standing::Known(FileStatus::Loaded),
        }],
        can_create: false,
    }
}

#[test]
fn a_late_list_reaches_no_other_page_and_no_other_session() {
    let mut state = AppState::new("instructions");
    open(&mut state, "s1");
    let first = command(&mut state);
    input(&mut state, InstructionsInput::Key(InstructionsKey::Close));
    assert!(state.view().instructions.is_none());

    let second = command(&mut state);
    assert_ne!(first, second);
    let late = InstructionsInput::Read {
        generation: first,
        result: Ok(files("/one/AGENTS.md")),
    };
    input(&mut state, late);
    let page = state.view().instructions.expect("the page");
    assert_eq!(page.phase(), &Phase::Loading);

    open(&mut state, "s2");
    assert!(state.view().instructions.is_none());
    let late = InstructionsInput::Read {
        generation: second,
        result: Ok(files("/one/AGENTS.md")),
    };
    assert!(input(&mut state, late).is_empty());
    assert!(state.view().instructions.is_none());
}

#[test]
fn a_chosen_file_is_looked_at_and_its_editor_starts_only_after_that() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().canonicalize().unwrap().join("AGENTS.md");
    std::fs::write(&path, "text").unwrap();
    let mut state = AppState::new("instructions");
    open(&mut state, "s1");
    let generation = command(&mut state);
    let result = Ok(files(path.to_str().unwrap()));
    input(&mut state, InstructionsInput::Read { generation, result });
    let asked = input(&mut state, InstructionsInput::Key(InstructionsKey::Enter));
    let [InstructionsEffect::Check { generation, choice }] = &asked[..] else {
        panic!("{asked:?}");
    };
    let folders = Folders {
        session: Some(folder.path().to_owned()),
        home: Some("/nobody".into()),
        hermes: "/nobody/.hermes".into(),
        place: Place::Here,
    };
    let verdict = check(choice, &folders);
    // A home that is not there gives no border, so only the session's own folder counts.
    assert!(matches!(verdict, Verdict::Open(_)), "{verdict:?}");
    let generation = *generation;
    let opened = input(
        &mut state,
        InstructionsInput::Checked {
            generation,
            verdict,
        },
    );
    assert!(matches!(opened[..], [InstructionsEffect::Edit { .. }]));
}

#[test]
fn context_names_the_page_when_hermes_read_files() {
    let mut state = AppState::new("instructions");
    open(&mut state, "s1");
    let _ = update(
        &mut state,
        AppMessage::Tick {
            now_ms: Duration::from_secs(1).as_millis() as u64,
        },
    );
    let mut says = |files: Value| {
        let result = serde_json::from_value(json!({
            "categories": [], "context_files": files, "context_max": 1000, "context_percent": 1,
            "context_used": 10, "context_estimated": false, "context_source": "provider_usage",
            "estimated_total": 10, "model": "m",
        }))
        .expect("a breakdown");
        let block = ContextBlock::Breakdown {
            typed: "/context".into(),
            breakdown: Breakdown::from_result(&result),
        };
        update(&mut state, AppMessage::ContextDone { block })
            .into_iter()
            .any(|effect| match effect {
                AppEffect::CommitLines(lines) => {
                    lines.iter().any(|line| line.contains("/instructions"))
                }
                _ => false,
            })
    };
    let file = json!({
        "label": "AGENTS.md", "path": "/p/AGENTS.md", "chars": 4, "est_tokens": 1,
        "loaded": true, "status": "loaded",
    });
    assert!(says(json!([file])));
    assert!(!says(json!([])));
}
