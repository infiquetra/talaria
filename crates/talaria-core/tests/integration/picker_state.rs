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

// The conversations of Claude Code and Codex.

use std::sync::Arc;

use talaria_core::directory::foreign::{
    Copy, CopyEnd, Done, Facts, Failure, Folder, ForeignEffect, ForeignInput, ForeignPage,
    ForeignPreview, ForeignRow, ForeignSource, Load, Order, PREVIEW_CHARS, Page, Size, Turn,
    question_lines,
};

fn act(state: &mut PickerState, action: PickerAction) -> Vec<PickerEffect> {
    update(state, PickerInput::Action(action), PAGE)
}

fn answer(state: &mut PickerState, input: ForeignInput) -> Vec<PickerEffect> {
    update(state, PickerInput::Foreign(Box::new(input)), PAGE)
}

/// The one request that these effects make.
fn request(effects: Vec<PickerEffect>) -> ForeignEffect {
    match <[PickerEffect; 1]>::try_from(effects) {
        Ok([PickerEffect::Foreign(effect)]) => *effect,
        other => panic!("one request was expected: {other:?}"),
    }
}

fn found_row(id: &str) -> ForeignRow {
    ForeignRow {
        id: id.to_owned(),
        title: format!("Title {id}"),
        folder: Some("/work/app".to_owned()),
        changed_at: Some(1_792_700_000.0),
        turns: 312,
    }
}

fn found_page(ids: &[&str], next_offset: Option<u64>, unreadable: u64) -> ForeignPage {
    ForeignPage {
        rows: ids.iter().map(|id| found_row(id)).collect(),
        next_offset,
        host: "workstation".to_owned(),
        unreadable,
    }
}

fn turns(count: usize, text: &str) -> Vec<Turn> {
    (0..count)
        .map(|index| Turn {
            is_person: index % 2 == 0,
            text: text.to_owned(),
        })
        .collect()
}

fn preview_of(total: u64, archive: Option<&str>) -> ForeignPreview {
    let end = turns(usize::try_from(total.min(40)).unwrap(), &"word ".repeat(20));
    ForeignPreview {
        shown: end.clone(),
        turns: Arc::new(end),
        total,
        archive: archive.map(str::to_owned),
        folder: Some("/work/app".to_owned()),
    }
}

/// A picker with a foreground session, and its first request for conversations of Claude Code.
fn with_claude_list() -> (PickerState, u64) {
    let mut state = PickerState::new();
    update(&mut state, opened(1, Vec::new()), PAGE);
    match request(act(&mut state, PickerAction::Source)) {
        ForeignEffect::List {
            token,
            source: ForeignSource::Claude,
            offset: 0,
        } => (state, token),
        other => panic!("the first page of Claude Code was expected: {other:?}"),
    }
}

/// The same picker with one conversation, and its preview on the screen.
fn with_preview(total: u64, archive: Option<&str>) -> PickerState {
    with_this_preview(preview_of(total, archive))
}

fn with_this_preview(preview: ForeignPreview) -> PickerState {
    let (mut state, token) = with_claude_list();
    answer(
        &mut state,
        ForeignInput::Listed {
            token,
            result: Ok(found_page(&["a"], None, 0)),
        },
    );
    let ForeignEffect::Preview { token, id, profile } =
        request(act(&mut state, PickerAction::Open))
    else {
        panic!("a preview was expected");
    };
    assert_eq!((id.as_str(), profile.as_str()), ("a", "fixture"));
    answer(
        &mut state,
        ForeignInput::Previewed {
            token,
            result: Ok(Box::new(preview)),
        },
    );
    state
}

fn page(state: &PickerState) -> &Page {
    state.foreign().expect("another program is shown").page()
}

fn question_text(state: &PickerState) -> String {
    question_lines(page(state)).join("\n")
}

fn say_yes(state: &mut PickerState) -> (u64, Order) {
    match request(answer(state, ForeignInput::Yes)) {
        ForeignEffect::Copy { token, order } => (token, *order),
        other => panic!("a copy was expected: {other:?}"),
    }
}

fn facts() -> Facts {
    Facts {
        archive: "20261228_101500_abcdef123456".to_owned(),
        title: Some("Old work".to_owned()),
        turns: 312,
        missing: 0,
        size: Size {
            bytes: 204_800,
            chars: 200_000,
            is_exact: true,
            is_cut: false,
        },
        folder: Folder::There("/work/app".to_owned()),
        copies: Vec::new(),
        number: 1,
    }
}

#[test]
fn no_other_program_is_asked_before_a_person_changes_to_it() {
    let mut state = PickerState::new();
    let mut effects = update(&mut state, opened(1, Vec::new()), PAGE);
    for action in [
        PickerAction::Down,
        PickerAction::Refresh,
        PickerAction::ProfileNext,
        PickerAction::Bottom,
    ] {
        effects.extend(act(&mut state, action));
    }
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, PickerEffect::Foreign(_))),
        "{effects:?}"
    );
    assert!(state.foreign().is_none());
    let ForeignEffect::List { source, .. } = request(act(&mut state, PickerAction::Source)) else {
        panic!("a list was expected");
    };
    assert_eq!(source, ForeignSource::Claude, "and Codex is not asked");
}

#[test]
fn the_sources_follow_each_other_and_a_list_is_asked_once() {
    let (mut state, token) = with_claude_list();
    answer(
        &mut state,
        ForeignInput::Listed {
            token,
            result: Ok(found_page(&["a", "b"], None, 0)),
        },
    );
    let ForeignEffect::List {
        token,
        source: ForeignSource::Codex,
        ..
    } = request(act(&mut state, PickerAction::Source))
    else {
        panic!("Codex was expected");
    };
    assert_eq!(act(&mut state, PickerAction::Source), Vec::new());
    assert!(state.foreign().is_none(), "Hermes is in front again");
    // The answer for Codex comes while Hermes is in front, and is kept.
    answer(
        &mut state,
        ForeignInput::Listed {
            token,
            result: Ok(found_page(&["c"], None, 0)),
        },
    );
    assert_eq!(act(&mut state, PickerAction::Source), Vec::new());
    assert_eq!(state.foreign().unwrap().list().rows().len(), 2);
    assert_eq!(act(&mut state, PickerAction::Source), Vec::new());
    assert_eq!(state.foreign().unwrap().list().rows()[0].id, "c");
}

#[test]
fn a_list_loads_more_when_a_person_goes_past_its_end() {
    let (mut state, token) = with_claude_list();
    assert_eq!(act(&mut state, PickerAction::Down), Vec::new(), "loading");
    answer(
        &mut state,
        ForeignInput::Listed {
            token,
            result: Ok(found_page(&["a", "b"], Some(10), 8)),
        },
    );
    assert_eq!(act(&mut state, PickerAction::Down), Vec::new());
    let more = request(act(&mut state, PickerAction::Down));
    let ForeignEffect::List { token, offset, .. } = more else {
        panic!("more was expected: {more:?}");
    };
    assert_eq!(offset, 10);
    assert_eq!(act(&mut state, PickerAction::Down), Vec::new(), "loading");
    answer(
        &mut state,
        ForeignInput::Listed {
            token,
            result: Ok(found_page(&["b", "c"], None, 1)),
        },
    );
    let list = state.foreign().unwrap().list();
    let ids: Vec<_> = list.rows().iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, ["a", "b", "c"], "a row that moved is there once");
    assert_eq!(list.cursor(), 1);
    assert_eq!(
        list.unreadable().as_deref(),
        Some("9 logs could not be read.")
    );
    assert_eq!(
        list.summary(ForeignSource::Claude),
        "Claude Code conversations found on workstation: 3"
    );
    act(&mut state, PickerAction::Down);
    assert_eq!(act(&mut state, PickerAction::Down), Vec::new(), "the end");
}

#[test]
fn a_page_without_a_readable_log_can_still_load_more() {
    let (mut state, token) = with_claude_list();
    answer(
        &mut state,
        ForeignInput::Listed {
            token,
            result: Ok(found_page(&[], Some(10), 10)),
        },
    );
    for action in [PickerAction::Open, PickerAction::Down] {
        let mut copy_token = 0;
        if let ForeignEffect::List { token, offset, .. } = request(act(&mut state, action)) {
            assert_eq!(offset, 10);
            copy_token = token;
        }
        answer(
            &mut state,
            ForeignInput::Listed {
                token: copy_token,
                result: Ok(found_page(&[], Some(10), 0)),
            },
        );
    }
}

#[test]
fn an_empty_source_and_an_older_gateway_say_so() {
    let (mut state, token) = with_claude_list();
    answer(
        &mut state,
        ForeignInput::Listed {
            token,
            result: Ok(found_page(&[], None, 0)),
        },
    );
    assert_eq!(
        state
            .foreign()
            .unwrap()
            .list()
            .summary(ForeignSource::Claude),
        "No Claude Code conversations found on workstation"
    );
    assert_eq!(act(&mut state, PickerAction::Open), Vec::new());

    let (mut state, token) = with_claude_list();
    answer(
        &mut state,
        ForeignInput::Listed {
            token,
            result: Err(Failure::NotOffered),
        },
    );
    let Load::Failed(failure) = state.foreign().unwrap().list().load() else {
        panic!("the list failed");
    };
    let text = talaria_core::directory::foreign::failure_text(failure);
    assert!(
        text.contains("this gateway does not offer import"),
        "{text}"
    );
    // Codex says the same, and the sessions of Hermes are there as before.
    act(&mut state, PickerAction::Source);
    act(&mut state, PickerAction::Source);
    assert!(state.foreign().is_none());
    assert_eq!(state.mode(), &PickerMode::List);
}

#[test]
fn an_answer_for_a_page_that_was_left_changes_nothing() {
    let (mut state, token) = with_claude_list();
    answer(
        &mut state,
        ForeignInput::Listed {
            token,
            result: Ok(found_page(&["a", "b"], None, 0)),
        },
    );
    let ForeignEffect::Preview { token: old, .. } = request(act(&mut state, PickerAction::Open))
    else {
        panic!("a preview was expected");
    };
    update(&mut state, PickerInput::Escape, PAGE);
    act(&mut state, PickerAction::Down);
    act(&mut state, PickerAction::Open);
    answer(
        &mut state,
        ForeignInput::Previewed {
            token: old,
            result: Ok(Box::new(preview_of(2, None))),
        },
    );
    let Page::Preview(shown) = page(&state) else {
        panic!("the second preview is in front");
    };
    assert_eq!(shown.row.id, "b");
    assert!(shown.result.is_none(), "it still waits for its own answer");
}

#[test]
fn the_question_names_turns_size_folder_and_profile_and_copies_nothing_yet() {
    let mut state = with_preview(312, None);
    assert_eq!(act(&mut state, PickerAction::Open), Vec::new());
    let text = question_text(&state);
    for part in [
        "Continue in Hermes?",
        "Copies the whole conversation: 312 turns, about 30.5 KiB of text (an estimate).",
        "roughly 7,800 tokens",
        "Folder: /work/app (when it is gone: the default folder of the profile)",
        "Profile: fixture",
        "No prompt is sent now, and nothing is spent.",
    ] {
        assert!(text.contains(part), "{part} is missing in:\n{text}");
    }
    assert_eq!(answer(&mut state, ForeignInput::No), Vec::new());
    assert!(matches!(page(&state), Page::Preview(_)));
}

#[test]
fn turns_that_are_too_long_for_a_preview_make_the_size_a_lower_limit() {
    let mut long = preview_of(20, None);
    let mut turns = long.turns.to_vec();
    turns[4].text = "x".repeat(PREVIEW_CHARS);
    long.turns = Arc::new(turns);
    let mut state = with_this_preview(long);
    act(&mut state, PickerAction::Open);
    let text = question_text(&state);
    for part in [
        "20 turns, about 9.7 KiB of text or more (an estimate, because the preview does not hold long turns in full).",
        "roughly 2,500 tokens or more",
    ] {
        assert!(text.contains(part), "{part} is missing in:\n{text}");
    }
}

#[test]
fn a_copy_that_is_in_front_already_only_closes_the_picker() {
    let copy = "20261228_101500_abcdef123456-c1";
    let mut state = with_preview(312, Some("20261228_101500_abcdef123456"));
    let ForeignEffect::Find { token, .. } = request(act(&mut state, PickerAction::Open)) else {
        panic!("a look was expected");
    };
    let mut known = facts();
    known.copies = vec![Copy {
        session_id: copy.to_owned(),
        title: "Title a (continued)".to_owned(),
    }];
    answer(
        &mut state,
        ForeignInput::Found {
            token,
            result: Ok(Box::new(known)),
        },
    );
    update(
        &mut state,
        PickerInput::Opened {
            profiles: vec!["fixture".to_owned()],
            foreground: Some(key("fixture", copy)),
            scope_note: None,
            cached: Vec::new(),
            generation: 2,
        },
        PAGE,
    );
    assert_eq!(
        answer(&mut state, ForeignInput::OpenCopy),
        [PickerEffect::Close]
    );
}

#[test]
fn a_long_conversation_says_that_hermes_summarizes_it_first() {
    let mut state = with_preview(6_000, None);
    act(&mut state, PickerAction::Open);
    let text = question_text(&state);
    assert!(text.contains("6,000 turns"), "{text}");
    assert!(text.contains("one more model request"), "{text}");
    assert!(text.contains("not the whole history"), "{text}");
}

#[test]
fn a_second_enter_makes_no_second_request() {
    let mut state = with_preview(312, None);
    act(&mut state, PickerAction::Open);
    let (_, order) = say_yes(&mut state);
    assert_eq!((order.turns, order.number), (312, 1));
    assert_eq!(order.id.as_deref(), Some("a"));
    assert_eq!(answer(&mut state, ForeignInput::Yes), Vec::new());
    assert_eq!(act(&mut state, PickerAction::Open), Vec::new());
    assert_eq!(update(&mut state, PickerInput::Enter, PAGE), Vec::new());
}

#[test]
fn a_missing_answer_repeats_the_same_request() {
    let mut state = with_preview(312, None);
    act(&mut state, PickerAction::Open);
    let (token, order) = say_yes(&mut state);
    let end = CopyEnd::Unknown("The connection dropped.".to_owned());
    answer(&mut state, ForeignInput::Copied { token, end });
    let ForeignEffect::Copy {
        token: again,
        order: same,
    } = request(act(&mut state, PickerAction::Open))
    else {
        panic!("the copy was expected again");
    };
    assert_eq!((again, *same), (token, order));
}

#[test]
fn a_finished_copy_opens_and_stays_at_hand_when_it_does_not() {
    let mut state = with_preview(312, None);
    act(&mut state, PickerAction::Open);
    let (token, _) = say_yes(&mut state);
    let copy = key("fixture", "20261228_101500_abcdef123456-c1");
    let done = Done {
        key: copy.clone(),
        title: "Title a (continued)".to_owned(),
        source: ForeignSource::Claude,
        turns: 312,
        folder: Folder::There("/work/app".to_owned()),
    };
    let effects = answer(
        &mut state,
        ForeignInput::Copied {
            token,
            end: CopyEnd::Done(Box::new(done)),
        },
    );
    assert_eq!(effects, [PickerEffect::Open(copy.clone())]);
    state.end_wait("Could not open it.");
    assert!(matches!(page(&state), Page::Made(_)));
    assert_eq!(
        state.foreign().unwrap().notice(),
        Some("Could not open it.")
    );
    assert_eq!(
        act(&mut state, PickerAction::Open),
        [PickerEffect::Open(copy)]
    );
}

#[test]
fn an_import_that_is_there_is_looked_up_before_the_question() {
    let mut state = with_preview(312, Some("20261228_101500_abcdef123456"));
    let ForeignEffect::Find { token, order } = request(act(&mut state, PickerAction::Open)) else {
        panic!("a look was expected");
    };
    assert_eq!(
        order.archive.as_deref(),
        Some("20261228_101500_abcdef123456")
    );
    assert!(question_text(&state).is_empty(), "no question yet");
    let mut known = facts();
    known.folder = Folder::Gone("/work/app".to_owned());
    known.copies = vec![Copy {
        session_id: "20261228_101500_abcdef123456-c1".to_owned(),
        title: "Title a (continued)".to_owned(),
    }];
    known.number = 2;
    answer(
        &mut state,
        ForeignInput::Found {
            token,
            result: Ok(Box::new(known)),
        },
    );
    let text = question_text(&state);
    for part in [
        "312 turns, 200.0 KiB of text.",
        "because /work/app is gone",
        "A copy exists already: \"Title a (continued)\". You can open it instead.",
        "New session: \"Title a (continued 2)\"",
    ] {
        assert!(text.contains(part), "{part} is missing in:\n{text}");
    }
    assert_eq!(
        answer(&mut state, ForeignInput::OpenCopy),
        [PickerEffect::Open(key(
            "fixture",
            "20261228_101500_abcdef123456-c1"
        ))]
    );
    state.end_wait("It did not open.");
    assert_eq!(say_yes(&mut state).1.number, 2);
}

#[test]
fn what_differs_from_the_question_is_asked_again() {
    let mut state = with_preview(312, None);
    act(&mut state, PickerAction::Open);
    let (token, _) = say_yes(&mut state);
    let mut known = facts();
    known.turns = 300;
    known.missing = 12;
    let end = CopyEnd::Ask(Box::new(known), "The import is older.".to_owned());
    assert_eq!(
        answer(&mut state, ForeignInput::Copied { token, end }),
        Vec::new()
    );
    let text = question_text(&state);
    assert!(text.contains("The import is older."), "{text}");
    assert!(text.contains("Copies 300 of 312 turns"), "{text}");
    let (_, order) = say_yes(&mut state);
    assert_eq!((order.turns, order.missing), (300, 12));
}

#[test]
fn escape_leaves_a_copy_that_was_not_asked_for_yet() {
    let mut state = with_preview(312, None);
    act(&mut state, PickerAction::Open);
    let (token, _) = say_yes(&mut state);
    assert_eq!(
        request(update(&mut state, PickerInput::Escape, PAGE)),
        ForeignEffect::Leave { token }
    );
    answer(
        &mut state,
        ForeignInput::Copied {
            token,
            end: CopyEnd::Stopped,
        },
    );
    assert!(matches!(page(&state), Page::Preview(_)));
    assert_eq!(
        state.foreign().unwrap().notice(),
        Some("Stopped. Nothing was copied.")
    );
}

#[test]
fn a_conversation_above_the_limits_is_never_imported() {
    let mut state = with_preview(10_001, None);
    assert_eq!(act(&mut state, PickerAction::Open), Vec::new());
    let text = question_text(&state);
    assert!(text.contains("10,001 turns"), "{text}");
    assert!(text.contains("Nothing is copied."), "{text}");
    let ForeignEffect::Excerpt {
        text,
        profile,
        folder,
    } = request(answer(&mut state, ForeignInput::Yes))
    else {
        panic!("the last turns were expected");
    };
    assert_eq!(profile, "fixture");
    assert_eq!(folder.as_deref(), Some("/work/app"));
    assert!(text.starts_with("The last 40 turns of an earlier conversation in Claude Code"));
    assert!(text.contains("\nMe: word"));
    assert!(text.contains("\nAssistant: word"));
    answer(
        &mut state,
        ForeignInput::ExcerptFailed("No session.".to_owned()),
    );
    assert!(matches!(page(&state), Page::TooLarge(_)));
}

#[test]
fn an_import_in_front_asks_with_the_draft() {
    let archive = key("fixture", "20261228_101500_abcdef123456");
    let (mut state, effects) =
        PickerState::for_import(ForeignSource::Codex, archive, "Old work".to_owned(), true);
    let ForeignEffect::Find { token, order } = request(effects) else {
        panic!("a look was expected");
    };
    assert_eq!(order.id, None);
    answer(
        &mut state,
        ForeignInput::Found {
            token,
            result: Ok(Box::new(facts())),
        },
    );
    let text = question_text(&state);
    assert!(
        text.contains("Continue in a new session with your draft?"),
        "{text}"
    );
    assert!(text.contains("It is not sent."), "{text}");
    assert_eq!(
        answer(&mut state, ForeignInput::No),
        [PickerEffect::Close],
        "back to the conversation"
    );
}

#[test]
fn keys_of_hermes_sessions_say_that_they_do_not_apply() {
    let (mut state, token) = with_claude_list();
    answer(
        &mut state,
        ForeignInput::Listed {
            token,
            result: Ok(found_page(&["a"], None, 0)),
        },
    );
    for action in [
        PickerAction::Rename,
        PickerAction::Export,
        PickerAction::Branch,
        PickerAction::Search,
    ] {
        assert_eq!(act(&mut state, action), Vec::new());
        assert_eq!(state.mode(), &PickerMode::List);
        assert!(state.foreign().unwrap().notice().is_some());
    }
    act(&mut state, PickerAction::ProfileNext);
    let ForeignEffect::Preview { profile, .. } = request(act(&mut state, PickerAction::Open))
    else {
        panic!("a preview was expected");
    };
    assert_eq!(profile, "default", "the copy goes into the chosen profile");
}
