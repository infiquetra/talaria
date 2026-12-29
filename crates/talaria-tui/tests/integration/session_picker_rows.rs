//! What the lists of the session picker say about the rows that are not on the screen.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use talaria_core::directory::foreign::{ForeignInput, ForeignPage, ForeignRow};
use talaria_core::directory::rows::{DirectoryRow, RowKey, RowOrigin};
use talaria_core::directory::state::{PickerAction, PickerInput, PickerState, update};
use talaria_tui::session_picker::{PickerTheme, SessionPickerView};
use talaria_tui::theme::surfaces::ViewStyles;
use unicode_width::UnicodeWidthStr;

const NOW: f64 = 1_792_700_000.0;

fn render(state: &PickerState, cols: u16, rows: u16) -> Vec<String> {
    let area = Rect::new(0, 0, cols, rows);
    let mut plain = Buffer::empty(area);
    SessionPickerView::draw(state, area, &mut plain, NOW, &PickerTheme::new());
    let mut themed = Buffer::empty(area);
    SessionPickerView::draw_with_theme(state, area, &mut themed, NOW, &ViewStyles::default());
    let text = |buffer: &Buffer| -> Vec<String> {
        (0..rows)
            .map(|y| {
                (0..cols)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect()
    };
    assert_eq!(text(&plain), text(&themed));
    text(&plain)
}

fn session(origin: RowOrigin, index: usize) -> DirectoryRow {
    DirectoryRow {
        key: RowKey {
            profile: "fixture".to_owned(),
            session_id: format!("id-{index}"),
        },
        title: format!("T-{index:02}"),
        source: Some("tui".to_owned()),
        started_at: Some(NOW - 60.0 * (index as f64 + 1.0)),
        details: None,
        message_count: 12,
        running: false,
        model: None,
        origin,
    }
}

fn send(state: &mut PickerState, input: PickerInput) {
    update(state, input, 20);
}

fn press(state: &mut PickerState, action: PickerAction) {
    send(state, PickerInput::Action(action));
}

fn list(state: &mut PickerState, generation: u64, live: usize, stored: usize) {
    for (origin, range) in [
        (RowOrigin::Live, 0..live),
        (RowOrigin::Stored, live..live + stored),
    ] {
        send(
            state,
            PickerInput::Listed {
                generation,
                profile: "fixture".to_owned(),
                origin,
                rows: range.map(|index| session(origin, index)).collect(),
                skipped: 0,
            },
        );
    }
}

/// A list of `live` running sessions and `stored` earlier ones, the first one selected.
fn hermes(live: usize, stored: usize) -> PickerState {
    let mut state = PickerState::new();
    send(
        &mut state,
        PickerInput::Opened {
            profiles: vec!["fixture".to_owned()],
            foreground: None,
            scope_note: None,
            cached: Vec::new(),
            generation: 1,
        },
    );
    list(&mut state, 1, live, stored);
    press(&mut state, PickerAction::Top);
    state
}

fn conversations(range: std::ops::Range<usize>) -> Vec<ForeignRow> {
    range
        .map(|index| ForeignRow {
            id: format!("id-{index}"),
            title: format!("T-{index:02}"),
            folder: Some("/work/average".to_owned()),
            changed_at: Some(NOW - 7_200.0),
            turns: 7,
        })
        .collect()
}

fn page(state: &mut PickerState, token: u64, rows: Vec<ForeignRow>, next_offset: Option<u64>) {
    let page = ForeignPage {
        rows,
        next_offset,
        host: "build-host".to_owned(),
        unreadable: 0,
    };
    let input = ForeignInput::Listed {
        token,
        result: Ok(page),
    };
    send(state, PickerInput::Foreign(Box::new(input)));
}

/// The first page of another program's conversations. `presses` of the source key choose it.
fn foreign(presses: usize, rows: usize, next_offset: Option<u64>) -> PickerState {
    let mut state = hermes(1, 0);
    for _ in 0..presses {
        press(&mut state, PickerAction::Source);
    }
    page(
        &mut state,
        presses as u64,
        conversations(0..rows),
        next_offset,
    );
    state
}

/// The numbers of the talks on the screen, from the top down.
fn talks(screen: &[String]) -> Vec<usize> {
    screen
        .iter()
        // The details name the selected talk a second time, right of the list or below it.
        .take_while(|line| !line.trim_start().starts_with("Selected session"))
        .filter_map(|line| {
            let (before, after) = line.split_once("T-")?;
            (before.width() <= 5).then(|| after[..2].parse().unwrap())
        })
        .collect()
}

fn mark(screen: &[String]) -> Option<String> {
    screen
        .iter()
        .find(|line| line.starts_with(" Rows "))
        .map(|line| line.split('│').next().unwrap().trim().to_owned())
}

/// The mark has to say what the screen shows, and the selected talk has to be on it.
fn assert_honest(state: &PickerState, selected: usize, total: usize, suffix: &str, size: [u16; 2]) {
    let [cols, rows] = size;
    let screen = render(state, cols, rows);
    let shown = talks(&screen);
    let context = format!("{cols}x{rows}, talk {selected}:\n{}", screen.join("\n"));
    assert!(shown.contains(&selected), "the selected talk: {context}");
    let (first, last) = (shown[0] + 1, shown[shown.len() - 1] + 1);
    assert_eq!(shown.len(), last + 1 - first, "no gap: {context}");
    let said = mark(&screen);
    if shown.len() == total && suffix.is_empty() {
        assert_eq!(said, None, "{context}");
        return;
    }
    let said = said.unwrap_or_else(|| panic!("no mark: {context}"));
    let start = format!("Rows {first}–{last} of {total}{suffix}");
    let rest = said
        .strip_prefix(&start)
        .unwrap_or_else(|| panic!("{start}: {context}"));
    let above = rest.contains("More above") || rest.contains('↑');
    let below = rest.contains("More below") || rest.contains('↓');
    assert_eq!(above, first > 1, "{context}");
    assert_eq!(below, last < total, "{context}");
    if cols >= 60 {
        assert!(!rest.contains(['↑', '↓', '…']), "{context}");
    }
}

fn sizes(narrowest: u16) -> impl Iterator<Item = [u16; 2]> {
    [24, 40, 48, 54, 60, 80, 112, 120]
        .into_iter()
        .filter(move |cols| *cols >= narrowest)
        .flat_map(|cols| (6..=46).map(move |rows| [cols, rows]))
}

#[test]
fn a_long_list_says_which_rows_are_on_the_screen() {
    let mut state = hermes(8, 32);
    let screen = render(&state, 60, 20);
    assert_eq!(
        mark(&screen).as_deref(),
        Some("Rows 1–7 of 40 · More below")
    );
    press(&mut state, PickerAction::PageDown);
    let screen = render(&state, 60, 20);
    assert_eq!(
        mark(&screen).as_deref(),
        Some("Rows 14–21 of 40 · More above · More below")
    );
    press(&mut state, PickerAction::Bottom);
    let screen = render(&state, 60, 20);
    assert_eq!(
        mark(&screen).as_deref(),
        Some("Rows 33–40 of 40 · More above")
    );
}

#[test]
fn the_numbers_are_right_at_every_size_and_place() {
    let mut state = hermes(8, 32);
    for selected in 0..40 {
        if [0, 1, 7, 8, 9, 20, 38, 39].contains(&selected) {
            for size in sizes(24) {
                assert_honest(&state, selected, 40, "", size);
            }
        }
        press(&mut state, PickerAction::Down);
    }
}

#[test]
fn a_list_that_fits_says_nothing_and_gives_no_row_away() {
    // 24 rows less the header, the search line, the columns, the two last lines and the details.
    let state = hermes(0, 12);
    let screen = render(&state, 80, 24);
    assert_eq!(mark(&screen), None);
    assert_eq!(talks(&screen).len(), 12);
    let state = hermes(0, 13);
    let screen = render(&state, 80, 24);
    assert_eq!(
        mark(&screen).as_deref(),
        Some("Rows 1–11 of 13 · More below")
    );
}

#[test]
fn a_heading_that_scrolled_away_is_no_row_above() {
    let mut state = hermes(0, 13);
    for _ in 0..12 {
        press(&mut state, PickerAction::Down);
    }
    // One line is missing for the heading and the thirteen rows, so only the heading is hidden.
    let screen = render(&state, 80, 24);
    assert_eq!(talks(&screen).len(), 13, "{}", screen.join("\n"));
    assert_eq!(mark(&screen), None);
}

#[test]
fn the_numbers_follow_a_filter_and_a_refresh() {
    let mut state = hermes(8, 32);
    press(&mut state, PickerAction::Bottom);
    press(&mut state, PickerAction::Search);
    // "T-1" leaves ten rows, "T-11" one.
    for text in ['T', '-', '1'] {
        send(&mut state, PickerInput::Text(text));
    }
    assert_eq!(state.visible_rows().len(), 10);
    let screen = render(&state, 60, 16);
    let shown = talks(&screen);
    let selected = state.selected().unwrap().title.clone();
    assert!(screen.iter().any(|line| line.contains(&selected)));
    let first = shown[0] - 9;
    assert!(
        mark(&screen)
            .unwrap()
            .starts_with(&format!("Rows {first}–{} of 10", first + shown.len() - 1)),
        "{}",
        screen.join("\n")
    );
    send(&mut state, PickerInput::Text('1'));
    assert_eq!(mark(&render(&state, 60, 16)), None);

    let mut state = hermes(8, 32);
    press(&mut state, PickerAction::Refresh);
    list(&mut state, 2, 8, 20);
    assert_honest(&state, 0, 28, "", [60, 20]);
}

#[test]
fn a_click_on_the_mark_chooses_nothing() {
    let state = hermes(8, 32);
    let area = Rect::new(3, 2, 60, 20);
    let screen = render(&state, 60, 20);
    let line = screen
        .iter()
        .position(|line| line.starts_with(" Rows "))
        .unwrap() as u16;
    let hit = |y: u16| SessionPickerView::hit_test(&state, area, area.x + 6, area.y + y);
    assert_eq!(hit(line), None);
    assert_eq!(hit(line - 1).unwrap().session_id, "id-6");
    assert!(screen[usize::from(line) - 1].contains("T-06"));
}

#[test]
fn a_hermes_list_with_pages_to_load_says_that_there_are_more() {
    let mut state = hermes(0, 0);
    send(
        &mut state,
        PickerInput::Capabilities {
            generation: 1,
            picker: false,
            cursor: true,
        },
    );
    send(
        &mut state,
        PickerInput::Page {
            generation: 1,
            profile: "fixture".to_owned(),
            rows: (0..5)
                .map(|index| session(RowOrigin::Stored, index))
                .collect(),
            skipped: 0,
            next_cursor: Some("next".to_owned()),
        },
    );
    press(&mut state, PickerAction::Top);
    assert_honest(&state, 0, 5, "+", [80, 24]);
    assert_eq!(
        mark(&render(&state, 80, 24)).as_deref(),
        Some("Rows 1–5 of 5+")
    );
}

#[test]
fn the_lists_of_claude_code_and_codex_count_the_same_way() {
    for presses in [1, 2] {
        let mut state = foreign(presses, 30, None);
        for selected in 0..30 {
            if [0, 1, 9, 15, 28, 29].contains(&selected) {
                for size in sizes(40) {
                    assert_honest(&state, selected, 30, "", size);
                }
            }
            press(&mut state, PickerAction::Down);
        }
        let screen = render(&foreign(presses, 5, None), 60, 20);
        assert_eq!(mark(&screen), None);
    }
}

#[test]
fn pages_that_are_not_loaded_are_said_with_a_plus() {
    let mut state = foreign(1, 10, Some(10));
    assert_eq!(
        mark(&render(&state, 80, 24)).as_deref(),
        Some("Rows 1–10 of 10+")
    );
    for selected in 0..10 {
        for size in sizes(40) {
            assert_honest(&state, selected, 10, "+", size);
        }
        if selected < 9 {
            press(&mut state, PickerAction::Down);
        }
    }
    // The line about the next page stays, on the smallest screen too.
    for size in [[24, 6], [60, 20]] {
        let screen = render(&state, size[0], size[1]).join("\n");
        assert!(screen.contains("Press ↓ on the last"), "{screen}");
    }
    press(&mut state, PickerAction::Down);
    assert!(render(&state, 60, 20).join("\n").contains("Loading more…"));
    page(&mut state, 2, conversations(10..13), None);
    assert_honest(&state, 9, 13, "", [60, 12]);
    assert_eq!(mark(&render(&state, 60, 24)), None);
}

#[test]
fn a_notice_covers_neither_the_selected_row_nor_the_numbers() {
    let mut state = foreign(1, 30, None);
    press(&mut state, PickerAction::Bottom);
    let failed = "Hermes could not read this conversation, because the log of it was moved or \
                  removed after the list was made. Refresh the list and choose it again.";
    send(
        &mut state,
        PickerInput::Foreign(Box::new(ForeignInput::ExcerptFailed(failed.to_owned()))),
    );
    for rows in [12, 16, 24] {
        let screen = render(&state, 40, rows);
        assert!(screen.join("\n").contains("Hermes could not"));
        assert_honest(&state, 29, 30, "", [40, rows]);
    }
}
