//! The conversations that were found by their messages, below the titles of the picker.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use serde_json::json;
use talaria_core::directory::rows::{DirectoryRow, RowKey, RowOrigin};
use talaria_core::directory::state::{
    PickerAction, PickerEffect, PickerInput, PickerState, update,
};
use talaria_core::directory::words::{Answer, Found, FoundLine, Who, WordsEffect, WordsInput};
use talaria_tui::session_picker::{PickerTheme, SessionPickerView};
use unicode_width::UnicodeWidthStr;

const NOW: f64 = 1_792_700_000.0;
const QUERY: &str = "zebra deploy";

fn key(id: &str) -> RowKey {
    RowKey {
        profile: "default".into(),
        session_id: id.into(),
    }
}

fn found(id: &str, is_archived: bool, who: Who, snippet: &str) -> Found {
    let row = json!({
        "session_id": id, "lineage_root": id, "role": "user", "title": format!("Notes on {id}"),
        "archived": is_archived, "message_count": 3, "last_active": NOW - 120.0,
        "preview": "Good morning",
    });
    let line = FoundLine::new(Some(who), snippet, QUERY, |_| None);
    Found::from_row("default", &row, line).unwrap()
}

/// A picker with one title. `result` is what became of the search in the messages.
fn picker(has_title: bool, result: Option<Result<Answer, String>>) -> PickerState {
    let mut state = PickerState::new();
    let mut effects = Vec::new();
    let title = DirectoryRow {
        key: key("title"),
        title: "The zebra deploy".into(),
        source: Some("tui".into()),
        started_at: Some(NOW - 600.0),
        details: None,
        message_count: 2,
        running: false,
        model: None,
        origin: RowOrigin::Stored,
    };
    for input in [
        PickerInput::Opened {
            profiles: vec!["default".into()],
            foreground: None,
            scope_note: None,
            cached: vec![],
            generation: 1,
        },
        listed(RowOrigin::Live, vec![]),
        listed(
            RowOrigin::Stored,
            if has_title { vec![title] } else { vec![] },
        ),
        PickerInput::Action(PickerAction::Search),
        PickerInput::Paste(QUERY.into()),
    ] {
        effects = update(&mut state, input, 5);
    }
    let Some(PickerEffect::Words(WordsEffect::Pause(token))) = effects.pop() else {
        panic!("no search: {effects:?}");
    };
    if let Some(result) = result {
        words(&mut state, WordsInput::Rested(token));
        words(
            &mut state,
            WordsInput::Answered {
                token,
                profile: "default".into(),
                result,
            },
        );
    }
    state
}

fn listed(origin: RowOrigin, rows: Vec<DirectoryRow>) -> PickerInput {
    PickerInput::Listed {
        generation: 1,
        profile: "default".into(),
        origin,
        rows,
        skipped: 0,
    }
}

fn words(state: &mut PickerState, input: WordsInput) {
    update(state, PickerInput::Words(Box::new(input)), 5);
}

fn three() -> Answer {
    let far = "and so on ".repeat(12);
    Answer {
        found: vec![
            found(
                "parser",
                false,
                Who::Person,
                &format!("{far} the >>>zebra<<< {far} the >>>deploy<<< {far}"),
            ),
            found("pipes", true, Who::Hermes, ">>>Zebra<<< and >>>deploy<<<"),
            found("safari", false, Who::Tool, "only the >>>zebra<<<\u{1b}[2J"),
        ],
        has_more: false,
    }
}

fn draw(state: &PickerState, width: u16, height: u16) -> Buffer {
    let area = Rect::new(0, 0, width, height);
    let mut buf = Buffer::empty(area);
    SessionPickerView::draw(state, area, &mut buf, NOW, &PickerTheme::new());
    buf
}

fn lines(buf: &Buffer) -> Vec<String> {
    (0..buf.area.height)
        .map(|y| {
            let cells = (0..buf.area.width).map(|x| buf[(x, y)].symbol());
            cells.collect::<String>().trim_end().to_owned()
        })
        .collect()
}

fn at(lines: &[String], text: &str) -> usize {
    lines
        .iter()
        .position(|line| line.contains(text))
        .unwrap_or_else(|| panic!("{text} is not in\n{}", lines.join("\n")))
}

#[test]
fn found_ones_come_below_the_titles_with_the_line_that_shows_why() {
    let state = picker(true, Some(Ok(three())));
    for width in [60, 80, 120, 200] {
        let buf = draw(&state, width, 40);
        let lines = lines(&buf);
        let heading = at(&lines, " In messages, in all folders (3)");
        assert!(at(&lines, "The zebra deploy") < heading);
        let parser = at(&lines, "Notes on parser");
        assert_eq!(parser, heading + 1);
        let line = &lines[parser + 1];
        assert!(line.starts_with("     You: "), "{line}");
        assert!(line.contains("zebra") && line.contains("deploy"), "{line}");
        assert!(line.width() <= usize::from(width), "{line}");
        assert!(lines[at(&lines, "Notes on pipes")].contains("· archived"));
        assert_eq!(at(&lines, "Hermes: Zebra and deploy"), parser + 3);
        let safari = &lines[at(&lines, "Not all words · Tool: only the zebra")];
        assert!(!safari.contains('\u{1b}'));
    }
}

#[test]
fn the_words_stand_out_in_the_line() {
    let buf = draw(&picker(true, Some(Ok(three()))), 80, 40);
    let lines = lines(&buf);
    let y = at(&lines, "Hermes: Zebra and deploy") as u16;
    let is_bold = |x: u16| buf[(x, y)].modifier.contains(Modifier::BOLD);
    let bold: String = (0..80)
        .filter(|x| is_bold(*x))
        .map(|x| buf[(x, y)].symbol())
        .collect();
    assert_eq!(bold, "Zebradeploy");
}

#[test]
fn a_click_on_the_line_is_a_click_on_its_session() {
    let state = picker(true, Some(Ok(three())));
    let area = Rect::new(0, 0, 80, 40);
    let lines = lines(&draw(&state, 80, 40));
    let hit = |text: &str| {
        let row = at(&lines, text) as u16;
        SessionPickerView::hit_test(&state, area, 10, row).cloned()
    };
    assert_eq!(hit("Notes on pipes"), Some(key("pipes")));
    assert_eq!(hit("Hermes: Zebra and deploy"), Some(key("pipes")));
    assert_eq!(hit("In messages"), None);
}

#[test]
fn the_line_of_the_selected_session_is_in_view_in_a_short_window() {
    let mut state = picker(true, Some(Ok(three())));
    for (title, line) in [
        ("The zebra deploy", "The zebra deploy"),
        ("Notes on parser", "You: "),
        ("Notes on pipes", "Hermes: Zebra"),
        ("Notes on safari", "only the zebra"),
    ] {
        for height in [9, 12, 16] {
            let lines = lines(&draw(&state, 60, height));
            let row = &lines[at(&lines, title)];
            assert!(row.contains('\u{25b8}'), "{height}: {row}");
            at(&lines, line);
        }
        update(&mut state, PickerInput::Action(PickerAction::Down), 5);
    }
}

#[test]
fn every_state_of_the_search_says_what_it_is_at_60_columns() {
    let empty = || Some(Ok(Answer::default()));
    let old = || Some(Err("this Hermes gateway cannot do it".to_owned()));
    let mut cut = three();
    cut.has_more = true;
    for (has_title, result, wanted, unwanted) in [
        (true, None, "   Searching\u{2026}", "No titles"),
        (true, empty(), "   No message has these words.", "No titles"),
        (false, empty(), " No titles or IDs match.", "No sessions"),
        (
            true,
            old(),
            " Messages not searched: this Hermes gateway cannot do it.",
            "In messages",
        ),
        (false, old(), " No sessions found.", "In messages"),
        (
            true,
            Some(Ok(cut)),
            " In messages, in all folders (3, there may be more)",
            "Searching",
        ),
    ] {
        let lines = lines(&draw(&picker(has_title, result), 60, 30));
        assert!(
            lines.iter().any(|line| line == wanted),
            "{wanted}\n{}",
            lines.join("\n")
        );
        assert!(
            !lines.iter().any(|line| line.contains(unwanted)),
            "{unwanted}"
        );
    }
}

#[test]
fn a_list_of_titles_that_has_not_answered_is_not_called_empty() {
    let mut state = picker(false, Some(Ok(three())));
    update(&mut state, PickerInput::Enter, 5);
    update(&mut state, PickerInput::Action(PickerAction::Refresh), 5);
    let lines = lines(&draw(&state, 60, 30));
    at(&lines, " Searching titles and IDs\u{2026}");
    assert!(!lines.iter().any(|line| line.contains("No titles")));
}

#[test]
fn a_title_and_a_line_from_a_stranger_stay_text() {
    let mut row = found(
        "x",
        false,
        Who::Tool,
        "\u{1b}]52;c;AAAA\u{7}\u{202e}>>>zebra<<<\u{9b}31m",
    );
    row.row.title = "\u{1b}[31mred\u{7}".into();
    let answer = Answer {
        found: vec![row],
        has_more: false,
    };
    for width in [24, 40, 60, 120] {
        let buf = draw(&picker(false, Some(Ok(answer.clone()))), width, 30);
        for cell in buf.content() {
            let text = cell.symbol();
            assert!(
                !text.chars().any(|c| c.is_control() || c == '\u{202e}'),
                "{text:?}"
            );
        }
    }
}
