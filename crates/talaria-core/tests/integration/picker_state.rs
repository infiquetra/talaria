//! Red-run tests 8 to 10 (#231): the picker state machine.

use talaria_core::directory::export::ExportFormat;
use talaria_core::directory::rows::{DirectoryRow, RowKey, RowOrigin};
use talaria_core::directory::state::{
    ExportDialog, PickerAction, PickerEffect, PickerInput, PickerMode, PickerState, WaitingFor,
    update,
};

const PAGE: usize = 10;

fn key(profile: &str, id: &str) -> RowKey {
    RowKey {
        profile: profile.to_owned(),
        session_id: id.to_owned(),
    }
}

fn row(profile: &str, id: &str, title: &str, origin: RowOrigin) -> DirectoryRow {
    DirectoryRow {
        key: key(profile, id),
        title: title.to_owned(),
        source: Some("tui".to_owned()),
        started_at: Some(1_792_700_000.0),
        details: None,
        message_count: 1,
        running: false,
        model: Some("minimax-m3.1-flash".to_owned()),
        origin,
    }
}

fn opened(generation: u64, cached: Vec<DirectoryRow>) -> PickerInput {
    PickerInput::Opened {
        profiles: vec!["default".to_owned(), "fixture".to_owned()],
        foreground: Some(key("fixture", "s-1")),
        scope_note: None,
        cached,
        generation,
    }
}

fn listed(
    generation: u64,
    profile: &str,
    origin: RowOrigin,
    rows: Vec<DirectoryRow>,
) -> PickerInput {
    PickerInput::Listed {
        generation,
        profile: profile.to_owned(),
        origin,
        rows,
        skipped: 0,
    }
}

fn connected(picker: bool, cursor: bool) -> PickerState {
    let mut state = PickerState::new();
    update(
        &mut state,
        PickerInput::Opened {
            profiles: vec!["fixture".into()],
            foreground: None,
            scope_note: None,
            cached: vec![],
            generation: 1,
        },
        PAGE,
    );
    update(
        &mut state,
        PickerInput::Capabilities {
            generation: 1,
            picker,
            cursor,
        },
        PAGE,
    );
    state
}

fn stored_page(generation: u64, ids: &[&str], next: Option<&str>) -> PickerInput {
    PickerInput::Page {
        generation,
        profile: "fixture".into(),
        rows: ids
            .iter()
            .map(|id| row("fixture", id, id, RowOrigin::Stored))
            .collect(),
        skipped: 0,
        next_cursor: next.map(str::to_owned),
    }
}

#[test]
fn search_and_folder_changes_replace_rows_and_drop_late_replies() {
    use talaria_core::directory::state::FolderScope;
    let mut state = connected(true, true);
    assert_eq!(state.list_request().scope, FolderScope::ThisFolder);
    update(&mut state, stored_page(1, &["initial"], Some("old")), PAGE);
    update(&mut state, PickerInput::Action(PickerAction::Search), PAGE);
    assert_eq!(
        update(&mut state, PickerInput::Text('q'), PAGE),
        [PickerEffect::List { generation: 2 }]
    );
    assert_eq!(state.list_request().query.as_deref(), Some("q"));
    assert!(state.list_request().page.is_none());
    update(
        &mut state,
        stored_page(2, &["query"], Some("filtered")),
        PAGE,
    );
    assert_eq!(state.selected().unwrap().title, "query");
    assert_eq!(
        update(&mut state, PickerInput::Right, PAGE),
        [PickerEffect::List { generation: 3 }]
    );
    assert_eq!(state.list_request().scope, FolderScope::AllFolders);
    assert_eq!(state.list_request().query.as_deref(), Some("q"));
    update(&mut state, stored_page(3, &["query-wide"], None), PAGE);
    update(
        &mut state,
        stored_page(2, &["query-stale"], Some("stale")),
        PAGE,
    );
    update(
        &mut state,
        listed(
            2,
            "fixture",
            RowOrigin::Live,
            vec![row("fixture", "q", "q", RowOrigin::Live)],
        ),
        PAGE,
    );
    assert_eq!(state.visible_rows().len(), 1);
    assert_eq!(state.selected().unwrap().title, "query-wide");
    assert_eq!(
        update(&mut state, PickerInput::Escape, PAGE),
        [PickerEffect::List { generation: 4 }]
    );
    assert_eq!(state.list_request().query, None);
    update(&mut state, stored_page(4, &["initial"], None), PAGE);
    assert_eq!(state.selected().unwrap().title, "initial");
    assert_eq!(
        update(&mut state, PickerInput::Left, PAGE),
        [PickerEffect::List { generation: 5 }]
    );
    assert_eq!(state.list_request().scope, FolderScope::ThisFolder);
}

#[test]
fn cursor_pages_append_once_and_stop_after_null() {
    let mut state = connected(false, true);
    update(
        &mut state,
        listed(1, "fixture", RowOrigin::Live, vec![]),
        PAGE,
    );
    update(&mut state, stored_page(1, &["a"], Some("page two")), PAGE);
    let down = PickerInput::Action(PickerAction::Down);
    assert_eq!(
        update(&mut state, down.clone(), PAGE),
        [PickerEffect::List { generation: 2 }]
    );
    assert_eq!(
        state.list_request().page,
        Some(("fixture".into(), "page two".into()))
    );
    assert!(update(&mut state, down.clone(), PAGE).is_empty());
    update(&mut state, stored_page(2, &["a", "b", "b"], None), PAGE);
    assert_eq!(
        state
            .visible_rows()
            .iter()
            .map(|row| row.title.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert!(state.list_request().page.is_none());
    for _ in 0..10 {
        assert!(update(&mut state, down.clone(), PAGE).is_empty());
        assert!(
            update(
                &mut state,
                PickerInput::Action(PickerAction::PageDown),
                PAGE
            )
            .is_empty()
        );
    }
}

#[test]
fn paging_does_not_wait_for_or_discard_a_slow_live_list() {
    let mut state = connected(false, true);
    update(&mut state, stored_page(1, &["a"], Some("next")), PAGE);
    let down = PickerInput::Action(PickerAction::Down);
    assert_eq!(
        update(&mut state, down, PAGE),
        [PickerEffect::List { generation: 2 }]
    );
    let live = row("fixture", "live", "Live", RowOrigin::Live);
    update(
        &mut state,
        listed(1, "fixture", RowOrigin::Live, vec![live]),
        PAGE,
    );
    update(&mut state, stored_page(2, &["b"], None), PAGE);
    assert_eq!(state.visible_rows().len(), 3);
    assert!(state.pending_profile().is_none());
}

#[test]
fn cached_rows_prefer_live_sessions_too() {
    let mut state = PickerState::new();
    let cached = [RowOrigin::Stored, RowOrigin::Live]
        .into_iter()
        .map(|origin| row("fixture", "same", "Title", origin))
        .collect();
    update(&mut state, opened(1, cached), PAGE);
    assert_eq!(state.visible_rows().len(), 1);
    assert_eq!(state.selected().unwrap().origin, RowOrigin::Live);
}

#[test]
fn local_filter_and_scope_stay_unchanged_without_extensions() {
    use talaria_core::directory::state::FolderScope;
    let mut state = connected(false, false);
    assert_eq!(state.list_request().scope, FolderScope::AllFolders);
    assert!(update(&mut state, PickerInput::Left, PAGE).is_empty());
    update(
        &mut state,
        listed(
            1,
            "fixture",
            RowOrigin::Live,
            vec![row("fixture", "a", "Alpha", RowOrigin::Live)],
        ),
        PAGE,
    );
    update(&mut state, PickerInput::Action(PickerAction::Search), PAGE);
    assert!(update(&mut state, PickerInput::Text('z'), PAGE).is_empty());
    assert!(state.visible_rows().is_empty());
    assert!(update(&mut state, PickerInput::Backspace, PAGE).is_empty());
    assert_eq!(state.selected().unwrap().title, "Alpha");
}

#[test]
fn paging_uses_the_filtered_profiles_cursor_and_preserves_other_profiles() {
    let mut state = PickerState::new();
    update(&mut state, opened(1, vec![]), PAGE);
    update(
        &mut state,
        PickerInput::Capabilities {
            generation: 1,
            picker: false,
            cursor: true,
        },
        PAGE,
    );
    for profile in ["fixture", "default"] {
        update(
            &mut state,
            listed(1, profile, RowOrigin::Live, vec![]),
            PAGE,
        );
        update(
            &mut state,
            PickerInput::Page {
                generation: 1,
                profile: profile.into(),
                rows: vec![row(profile, "same", "Same", RowOrigin::Stored)],
                skipped: 0,
                next_cursor: Some(format!("{profile}-next")),
            },
            PAGE,
        );
    }
    update(
        &mut state,
        PickerInput::Action(PickerAction::ProfilePrev),
        PAGE,
    );
    let more = PickerInput::Action(PickerAction::PageDown);
    assert_eq!(
        update(&mut state, more.clone(), PAGE),
        [PickerEffect::List { generation: 2 }]
    );
    assert_eq!(
        state.list_request().page,
        Some(("fixture".into(), "fixture-next".into()))
    );
    update(&mut state, stored_page(2, &["more"], None), PAGE);
    update(
        &mut state,
        PickerInput::Action(PickerAction::ProfileNext),
        PAGE,
    );
    assert_eq!(state.selected().unwrap().key, key("default", "same"));
    assert_eq!(
        update(&mut state, more, PAGE),
        [PickerEffect::List { generation: 3 }]
    );
    assert_eq!(
        state.list_request().page,
        Some(("default".into(), "default-next".into()))
    );
}

#[test]
fn live_and_stored_duplicates_show_once_per_profile_in_either_order() {
    let mut state = PickerState::new();
    update(&mut state, opened(1, vec![]), PAGE);
    for (profile, origins) in [
        ("default", [RowOrigin::Live, RowOrigin::Stored]),
        ("fixture", [RowOrigin::Stored, RowOrigin::Live]),
    ] {
        for origin in origins {
            let session = row(profile, "same", "One session", origin);
            update(&mut state, listed(1, profile, origin, vec![session]), PAGE);
        }
    }
    let rows = state.visible_rows();
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].key.profile, rows[1].key.profile);
    assert!(rows.iter().all(|row| row.origin == RowOrigin::Live));
}

#[test]
fn rename_keeps_its_target_across_refreshes() {
    for keep_target in [false, true] {
        let mut state = PickerState::new();
        let a = row("fixture", "a", "Alpha", RowOrigin::Live);
        let mut b = row("fixture", "b", "Beta", RowOrigin::Live);
        update(&mut state, opened(1, vec![a.clone(), b.clone()]), PAGE);
        assert_eq!(state.selected().unwrap().key, a.key);
        update(&mut state, PickerInput::Action(PickerAction::Rename), PAGE);
        update(&mut state, PickerInput::Text('!'), PAGE);
        b.started_at = Some(1_800_000_000.0);
        let rows = if keep_target {
            vec![b, a.clone()]
        } else {
            vec![b]
        };
        update(
            &mut state,
            listed(1, "fixture", RowOrigin::Live, rows),
            PAGE,
        );
        let effects = update(&mut state, PickerInput::Enter, PAGE);
        if keep_target {
            assert_eq!(
                effects,
                [PickerEffect::Rename {
                    key: a.key,
                    title: "Alpha!".into()
                }]
            );
        } else {
            assert!(
                effects.is_empty(),
                "a removed session must not rename another row"
            );
            assert_eq!(state.mode(), &PickerMode::List);
            assert!(state.notice().is_some());
        }
    }
}

#[test]
fn open_list_and_failures() {
    let mut state = PickerState::new();
    let effects = update(&mut state, opened(1, Vec::new()), PAGE);
    assert_eq!(effects, [PickerEffect::List { generation: 1 }]);
    assert_eq!(state.mode(), &PickerMode::List);

    update(
        &mut state,
        listed(
            1,
            "fixture",
            RowOrigin::Live,
            vec![row("fixture", "s-1", "First", RowOrigin::Live)],
        ),
        PAGE,
    );
    update(
        &mut state,
        listed(
            1,
            "fixture",
            RowOrigin::Stored,
            vec![row("fixture", "s-2", "Second", RowOrigin::Stored)],
        ),
        PAGE,
    );
    assert_eq!(state.visible_rows().len(), 2);

    update(
        &mut state,
        PickerInput::ListFailed {
            generation: 1,
            profile: "default".to_owned(),
            origin: RowOrigin::Live,
            reason: "profile_mismatch".to_owned(),
        },
        PAGE,
    );
    assert_eq!(
        state.unavailable(),
        [(
            "default".to_owned(),
            RowOrigin::Live,
            "profile_mismatch".to_owned()
        )]
    );

    // An old generation is ignored.
    update(
        &mut state,
        listed(
            0,
            "default",
            RowOrigin::Live,
            vec![row("default", "s-old", "Old", RowOrigin::Live)],
        ),
        PAGE,
    );
    assert_eq!(state.visible_rows().len(), 2);

    // Cached rows show while the new generation lists.
    let mut cached = PickerState::new();
    update(
        &mut cached,
        opened(2, vec![row("fixture", "s-1", "First", RowOrigin::Live)]),
        PAGE,
    );
    assert_eq!(cached.visible_rows().len(), 1);

    // A reply of exactly 100 rows sets the limit notice.
    let mut limited = PickerState::new();
    update(&mut limited, opened(3, Vec::new()), PAGE);
    let hundred: Vec<DirectoryRow> = (0..100)
        .map(|n| row("fixture", &format!("s-{n}"), "Many", RowOrigin::Live))
        .collect();
    update(
        &mut limited,
        listed(3, "fixture", RowOrigin::Live, hundred),
        PAGE,
    );
    assert_eq!(
        limited.notice(),
        Some("fixture: only the newest 100 live sessions are listed.")
    );

    // Skipped rows set the row-read notice.
    let mut skipped = PickerState::new();
    update(&mut skipped, opened(4, Vec::new()), PAGE);
    update(
        &mut skipped,
        PickerInput::Listed {
            generation: 4,
            profile: "fixture".to_owned(),
            origin: RowOrigin::Live,
            rows: Vec::new(),
            skipped: 2,
        },
        PAGE,
    );
    assert_eq!(
        skipped.notice(),
        Some("2 rows from Hermes could not be read and are not shown.")
    );
}

#[test]
fn keys_modes_and_cursor() {
    let mut state = PickerState::new();
    update(&mut state, opened(1, Vec::new()), PAGE);
    update(
        &mut state,
        listed(
            1,
            "fixture",
            RowOrigin::Live,
            vec![
                row("fixture", "s-1", "alpha j", RowOrigin::Live),
                row("fixture", "s-2", "beta", RowOrigin::Live),
            ],
        ),
        PAGE,
    );
    assert_eq!(
        state.selected().map(|row| row.key.session_id.as_str()),
        Some("s-1")
    );

    // Down moves; the cursor keeps its row by key across a refresh.
    update(&mut state, PickerInput::Action(PickerAction::Down), PAGE);
    assert_eq!(
        state.selected().map(|row| row.key.session_id.as_str()),
        Some("s-2")
    );
    update(
        &mut state,
        listed(
            1,
            "fixture",
            RowOrigin::Live,
            vec![
                row("fixture", "s-1", "alpha j", RowOrigin::Live),
                row("fixture", "s-2", "beta", RowOrigin::Live),
            ],
        ),
        PAGE,
    );
    assert_eq!(
        state.selected().map(|row| row.key.session_id.as_str()),
        Some("s-2")
    );

    // Search: q and j are text, Down still moves.
    update(&mut state, PickerInput::Action(PickerAction::Search), PAGE);
    assert_eq!(state.mode(), &PickerMode::Search);
    update(&mut state, PickerInput::Text('q'), PAGE);
    update(&mut state, PickerInput::Text('j'), PAGE);
    assert_eq!(state.visible_rows().len(), 0);
    update(&mut state, PickerInput::Backspace, PAGE);
    update(&mut state, PickerInput::Backspace, PAGE);
    assert_eq!(state.visible_rows().len(), 2);
    update(&mut state, PickerInput::Action(PickerAction::Down), PAGE);
    assert_eq!(
        state.selected().map(|row| row.key.session_id.as_str()),
        Some("s-2")
    );
    update(&mut state, PickerInput::Escape, PAGE);
    assert_eq!(state.mode(), &PickerMode::List);

    // Rename editor.
    update(&mut state, PickerInput::Action(PickerAction::Rename), PAGE);
    assert!(matches!(state.mode(), PickerMode::Rename(_)));
    update(&mut state, PickerInput::Escape, PAGE);
    assert_eq!(state.mode(), &PickerMode::List);

    // Export dialog: j picks JSON.
    update(&mut state, PickerInput::Action(PickerAction::Export), PAGE);
    assert!(matches!(
        state.mode(),
        PickerMode::Export(ExportDialog {
            format: ExportFormat::Markdown,
            ..
        })
    ));
    let effects = update(
        &mut state,
        PickerInput::Action(PickerAction::FormatJson),
        PAGE,
    );
    assert!(effects.is_empty());
    assert!(matches!(
        state.mode(),
        PickerMode::Export(ExportDialog {
            format: ExportFormat::Json,
            ..
        })
    ));
    update(&mut state, PickerInput::Escape, PAGE);
    assert_eq!(state.mode(), &PickerMode::List);

    // Waiting ignores keys except Esc and Ctrl+C.
    let opened_effects = update(&mut state, PickerInput::Action(PickerAction::Open), PAGE);
    assert_eq!(opened_effects, [PickerEffect::Open(key("fixture", "s-2"))]);
    assert!(matches!(state.mode(), PickerMode::Waiting(_)));
    let ignored = update(&mut state, PickerInput::Action(PickerAction::Down), PAGE);
    assert!(ignored.is_empty());
    let closed = update(&mut state, PickerInput::Escape, PAGE);
    assert_eq!(closed, [PickerEffect::Close]);
}

#[test]
fn branch_only_on_foreground_row() {
    let mut state = PickerState::new();
    update(&mut state, opened(1, Vec::new()), PAGE);
    update(
        &mut state,
        listed(
            1,
            "fixture",
            RowOrigin::Live,
            vec![
                row("fixture", "s-1", "First", RowOrigin::Live),
                row("fixture", "s-2", "Second", RowOrigin::Live),
            ],
        ),
        PAGE,
    );
    update(&mut state, PickerInput::Action(PickerAction::Down), PAGE);
    let effects = update(&mut state, PickerInput::Action(PickerAction::Branch), PAGE);
    assert!(effects.is_empty());
    assert_eq!(
        state.notice(),
        Some("Branch works on the session you are in. Open this one first (Enter), then press b.")
    );

    // On the foreground row a branch effect follows.
    update(&mut state, PickerInput::Action(PickerAction::Up), PAGE);
    let effects = update(&mut state, PickerInput::Action(PickerAction::Branch), PAGE);
    assert_eq!(effects, [PickerEffect::Branch { title: None }]);
    assert_eq!(state.mode(), &PickerMode::Waiting(WaitingFor::Branch));
}
