//! The conversations of Claude Code and Codex in the picker, as a person sees them.

use std::sync::Arc;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use talaria_core::directory::foreign::{
    CopyEnd, Failure, ForeignInput, ForeignPage, ForeignPreview, ForeignRow, Turn,
};
use talaria_core::directory::rows::{DirectoryRow, RowKey, RowOrigin};
use talaria_core::directory::state::{PickerAction, PickerInput, PickerState, update};
use talaria_tui::session_picker::{
    PickerTheme, SessionPickerView, is_question_whole, preview_height, preview_scroll,
};

const NOW: f64 = 1_792_700_000.0;

fn render(state: &PickerState, cols: u16, rows: u16) -> Vec<String> {
    let area = Rect::new(0, 0, cols, rows);
    let mut buffer = Buffer::empty(area);
    SessionPickerView::draw(state, area, &mut buffer, NOW, &PickerTheme::new());
    (0..rows)
        .map(|y| {
            (0..cols)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

fn key(id: &str) -> RowKey {
    RowKey {
        profile: "fixture".to_owned(),
        session_id: id.to_owned(),
    }
}

fn hermes(rows: Vec<DirectoryRow>) -> PickerState {
    let mut state = PickerState::new();
    update(
        &mut state,
        PickerInput::Opened {
            profiles: vec!["fixture".to_owned()],
            foreground: Some(key("s1")),
            scope_note: None,
            cached: Vec::new(),
            generation: 1,
        },
        20,
    );
    for (origin, rows) in [(RowOrigin::Live, rows), (RowOrigin::Stored, Vec::new())] {
        update(
            &mut state,
            PickerInput::Listed {
                generation: 1,
                profile: "fixture".to_owned(),
                origin,
                rows,
                skipped: 0,
            },
            20,
        );
    }
    state
}

fn session(id: &str, title: &str, source: &str) -> DirectoryRow {
    DirectoryRow {
        key: key(id),
        title: title.to_owned(),
        source: Some(source.to_owned()),
        started_at: Some(NOW - 120.0),
        details: None,
        message_count: 12,
        running: false,
        model: None,
        origin: RowOrigin::Live,
    }
}

fn answer(state: &mut PickerState, input: ForeignInput) {
    update(state, PickerInput::Foreign(Box::new(input)), 20);
}

fn press(state: &mut PickerState, action: PickerAction) {
    update(state, PickerInput::Action(action), 20);
}

fn row(id: &str, title: &str, folder: Option<&str>, turns: u64) -> ForeignRow {
    ForeignRow {
        id: id.to_owned(),
        title: title.to_owned(),
        folder: folder.map(str::to_owned),
        changed_at: Some(NOW - 7_200.0),
        turns,
    }
}

fn listed(rows: Vec<ForeignRow>, next_offset: Option<u64>, unreadable: u64) -> PickerState {
    let mut state = hermes(vec![session("s1", "Review the parser", "tui")]);
    press(&mut state, PickerAction::Source);
    answer(
        &mut state,
        ForeignInput::Listed {
            token: 1,
            result: Ok(ForeignPage {
                rows,
                next_offset,
                host: "build-host".to_owned(),
                unreadable,
            }),
        },
    );
    state
}

fn turns(count: usize) -> Vec<Turn> {
    (0..count)
        .map(|index| Turn {
            is_person: index % 2 == 0,
            text: format!("text {index}"),
        })
        .collect()
}

fn previewed(turns: Vec<Turn>, total: u64) -> PickerState {
    let mut state = listed(
        vec![row(
            "a",
            "Fix the build",
            Some("/home/me/work/parser"),
            total,
        )],
        None,
        0,
    );
    press(&mut state, PickerAction::Open);
    answer(
        &mut state,
        ForeignInput::Previewed {
            token: 2,
            result: Ok(Box::new(ForeignPreview {
                shown: turns.clone(),
                turns: Arc::new(turns),
                total,
                archive: None,
                folder: Some("/home/me/work/parser".to_owned()),
            })),
        },
    );
    state
}

fn assert_fits(lines: &[String], cols: u16) {
    use unicode_width::UnicodeWidthStr;
    for line in lines {
        assert!(
            line.width() <= usize::from(cols),
            "{line:?} is wider than {cols}"
        );
    }
}

#[test]
fn the_list_shows_title_folder_age_and_turns_at_both_widths() {
    let state = listed(
        vec![
            row("a", "Fix the build", Some("/home/me/work/parser"), 312),
            row("b", "Write the release notes", None, 1_204),
        ],
        Some(10),
        2,
    );
    for cols in [60, 120] {
        let lines = render(&state, cols, 20);
        assert_fits(&lines, cols);
        let text = lines.join("\n");
        for part in [
            "Sessions · Claude Code · copies go to profile fixture",
            "Claude Code conversations found on build-host: 2",
            "2 logs could not be read.",
            "▸ Fix the build",
            "parser",
            "312",
            "2h",
            "Write the release notes",
            "1,204",
            "Press ↓ on the last row to load more.",
            "Folder: /home/me/work/parser",
            "Enter read",
            "s Codex",
            "Esc close",
        ] {
            assert!(text.contains(part), "{part} is missing at {cols}:\n{text}");
        }
    }
}

#[test]
fn a_page_without_rows_and_an_older_gateway_are_one_line_each() {
    let text = render(&listed(Vec::new(), None, 0), 60, 12).join("\n");
    assert!(
        text.contains("No Claude Code conversations found on build-host"),
        "{text}"
    );
    let mut state = hermes(Vec::new());
    press(&mut state, PickerAction::Source);
    let text = render(&state, 60, 12).join("\n");
    assert!(text.contains("Reading the conversations."), "{text}");
    answer(
        &mut state,
        ForeignInput::Listed {
            token: 1,
            result: Err(Failure::NotOffered),
        },
    );
    let text = render(&state, 60, 12).join("\n");
    assert!(
        text.contains("this gateway does not offer import"),
        "{text}"
    );
}

#[test]
fn the_list_of_hermes_names_the_key_for_the_other_sources() {
    for (state, cols) in [
        (hermes(vec![session("s1", "One", "tui")]), 60),
        (hermes(vec![session("s1", "One", "tui")]), 120),
        (hermes(Vec::new()), 60),
    ] {
        let text = render(&state, cols, 20).join("\n");
        assert!(
            text.contains("s source") || text.contains("s Claude Code, Codex"),
            "{text}"
        );
    }
}

#[test]
fn an_import_and_its_copy_look_different_in_the_list_of_hermes() {
    let state = hermes(vec![
        session("s2", "Fix the build (continued)", "cli"),
        session("s1", "Fix the build", "claude-code"),
    ]);
    for cols in [60, 120] {
        let text = render(&state, cols, 24).join("\n");
        let marked: Vec<&str> = text
            .lines()
            .filter(|line| line.contains("read-only import"))
            .collect();
        assert!(!marked.is_empty(), "{text}");
        assert!(
            marked.iter().all(|line| !line.contains("(continued)")),
            "{text}"
        );
        assert!(text.contains("Fix the build (continued)"), "{text}");
    }
}

#[test]
fn a_preview_says_how_much_is_shown_and_starts_at_the_end() {
    let state = previewed(turns(40), 312);
    for cols in [60, 120] {
        let lines = render(&state, cols, 16);
        assert_fits(&lines, cols);
        let text = lines.join("\n");
        assert!(text.contains("Preview: last 40 of 312 turns"), "{text}");
        assert_eq!(text.matches("Tool results are not part").count(), 1);
        assert!(text.contains("text 39"), "the end is on the screen: {text}");
        assert!(!text.contains("text 3\n"), "{text}");
        assert!(text.contains("Enter continue in Hermes"), "{text}");
    }
    let text = render(&previewed(turns(4), 4), 60, 24).join("\n");
    assert!(text.contains("Preview: all 4 turns"), "{text}");
    assert!(text.contains("text 0"), "{text}");
}

#[test]
fn a_preview_scrolls_to_its_first_turn_and_no_further() {
    let mut state = previewed(turns(40), 312);
    let area = Rect::new(0, 0, 60, 16);
    let height = preview_height(area);
    assert_eq!(preview_scroll(&state, area, 5), Some(5));
    let top = preview_scroll(&state, area, usize::MAX / 2).expect("a preview");
    assert_eq!(top, 40 * 3 - height, "three rows for each turn");
    answer(&mut state, ForeignInput::Scroll(top));
    let text = render(&state, 60, 16).join("\n");
    assert!(text.contains("text 0"), "{text}");
    assert_eq!(preview_scroll(&listed(Vec::new(), None, 0), area, 5), None);
}

#[test]
fn what_another_program_wrote_moves_nothing_on_the_screen() {
    let mut words = turns(2);
    words[1].text = "red \u{1b}[31m and \u{202e}back\nsecond line".to_owned();
    let mut state = previewed(words, 2);
    let text = render(&state, 60, 16).join("\n");
    assert!(
        !text.contains('\u{1b}') && !text.contains('\u{202e}'),
        "{text}"
    );
    assert!(text.contains("␛[31m"), "{text}");
    assert!(text.contains("  second line"), "{text}");
    state = listed(
        vec![row("a", "one\ntwo \u{1b}[2J", Some("/a\u{7}b"), 3)],
        None,
        0,
    );
    let lines = render(&state, 60, 16);
    assert!(
        lines.iter().any(|line| line.contains("one␊two ␛[2J")),
        "{lines:?}"
    );
    assert!(lines.iter().any(|line| line.contains("a␇b")), "{lines:?}");
}

#[test]
fn the_question_is_whole_at_60_columns_and_a_yes_needs_that() {
    let mut state = previewed(turns(40), 312);
    press(&mut state, PickerAction::Open);
    for (cols, rows) in [(60, 24), (120, 24)] {
        let lines = render(&state, cols, rows);
        assert_fits(&lines, cols);
        let text = lines.join("\n");
        for part in [
            "Continue in Hermes?",
            "312 turns",
            "(an estimate)",
            "/home/me/work/parser",
            "Profile: fixture",
            "\"Fix the build (continued)\"",
            "nothing is spent",
            "Enter or y",
        ] {
            assert!(
                text.replace("\n ", " ").contains(part),
                "{part} is missing at {cols}:\n{text}"
            );
        }
        assert!(is_question_whole(&state, Rect::new(0, 0, cols, rows)));
    }
    let small = Rect::new(0, 0, 60, 10);
    assert!(!is_question_whole(&state, small));
    let text = render(&state, 60, 10).join("\n");
    assert!(text.contains("Make the window larger"), "{text}");
    assert!(!text.contains("Enter or y"), "{text}");
}

#[test]
fn a_copy_that_runs_and_one_with_an_unknown_end_say_what_enter_and_esc_do() {
    let mut state = previewed(turns(4), 4);
    press(&mut state, PickerAction::Open);
    answer(&mut state, ForeignInput::Yes);
    let text = render(&state, 60, 12).join("\n");
    assert!(
        text.contains("Copying 4 turns into a new Hermes session"),
        "{text}"
    );
    assert!(text.contains("Esc stop"), "{text}");
    answer(
        &mut state,
        ForeignInput::Copied {
            token: 3,
            end: CopyEnd::Unknown("The connection dropped.".to_owned()),
        },
    );
    let text = render(&state, 60, 12).join("\n").replace("\n ", " ");
    assert!(text.contains("never makes a second one"), "{text}");
    assert!(text.contains("Enter ask again"), "{text}");
}

#[test]
fn a_long_notice_is_wrapped_and_covers_no_question() {
    let mut state = previewed(turns(6), 6);
    let failed = "Could not open \"20261228_120001_abcdef123456-c1\": Hermes refused the resume \
                  (not connected). Still in the old session. Try again when Hermes is back.";
    answer(&mut state, ForeignInput::ExcerptFailed(failed.to_owned()));
    let shown = render(&state, 60, 30);
    assert_fits(&shown, 60);
    assert!(
        shown.join(" ").contains("Try again when"),
        "{}",
        shown.join("\n")
    );
    press(&mut state, PickerAction::Open);
    answer(&mut state, ForeignInput::ExcerptFailed(failed.to_owned()));
    for rows in 10..30 {
        let text = render(&state, 60, rows).join("\n");
        if is_question_whole(&state, Rect::new(0, 0, 60, rows)) {
            assert!(text.contains("nothing is spent."), "{rows}:\n{text}");
        }
        assert!(text.contains("Could not open"), "{rows}:\n{text}");
    }
}
