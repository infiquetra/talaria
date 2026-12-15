//! The key sheet: what it lists, how the filter and the keys behave, and what is drawn.
//!
//! Expected screens are text files under `snapshots/key_sheet/`, one per size. Set
//! `TALARIA_RECORD_KEY_SHEET=1` to write them again after a deliberate change.

use std::collections::BTreeMap;
use std::path::PathBuf;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use talaria_core::commands::LocalCommandTable;
use talaria_tui::key_sheet::{
    COMMANDS_TITLE, CONTEXT_ORDER, FocusNote, KeySheet, RowKind, SheetFocus, SheetKey, UNBOUND,
    context_title,
};
use talaria_tui::keys::{Key, KeyCode, KeyContext, KeyKind, KeyMap, Mods};
use talaria_tui::theme::surfaces::ViewStyles;

fn press(code: KeyCode) -> Key {
    Key {
        code,
        mods: Mods::default(),
        kind: KeyKind::Press,
    }
}

fn area(width: u16, height: u16) -> Rect {
    Rect::new(0, 0, width, height)
}

fn sheet_of(map: &KeyMap, focus: SheetFocus) -> KeySheet {
    KeySheet::new(map, focus, &LocalCommandTable::builtin())
}

fn default_sheet() -> KeySheet {
    sheet_of(&KeyMap::defaults(), SheetFocus::composer())
}

fn key_map(pairs: &[(&str, &[&str])]) -> KeyMap {
    let entries: BTreeMap<String, Vec<String>> = pairs
        .iter()
        .map(|(name, chords)| {
            (
                (*name).to_owned(),
                chords.iter().map(|chord| (*chord).to_owned()).collect(),
            )
        })
        .collect();
    let (map, notices) = KeyMap::from_entries(&entries);
    assert!(notices.is_empty(), "{notices:?}");
    map
}

fn type_text(sheet: &mut KeySheet, text: &str, area: Rect) {
    for character in text.chars() {
        assert_eq!(
            sheet.handle_key(&press(KeyCode::Char(character)), area),
            SheetKey::Open
        );
    }
}

fn draw(sheet: &KeySheet, area: Rect) -> Buffer {
    let mut buffer = Buffer::empty(area);
    let _ = sheet.render(area, &mut buffer, &ViewStyles::default());
    buffer
}

/// Where the sheet puts the insertion cursor.
fn cursor(sheet: &KeySheet, area: Rect) -> Option<(u16, u16)> {
    sheet.render(area, &mut Buffer::empty(area), &ViewStyles::default())
}

fn rows(buffer: &Buffer) -> Vec<String> {
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

fn screen(sheet: &KeySheet, width: u16, height: u16) -> Vec<String> {
    rows(&draw(sheet, area(width, height)))
}

/// The configuration names of the rows the filter keeps, in order.
fn names(sheet: &KeySheet) -> Vec<String> {
    sheet
        .visible()
        .into_iter()
        .filter(|(_, row)| row.kind == RowKind::Binding)
        .map(|(_, row)| row.config_name.clone())
        .collect()
}

fn snapshot_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots/key_sheet")
        .join(format!("{name}.txt"))
}

fn assert_snapshot(name: &str, drawn: &[String]) {
    let path = snapshot_path(name);
    let text = format!("{}\n", drawn.join("\n"));
    if std::env::var_os("TALARIA_RECORD_KEY_SHEET").is_some() {
        std::fs::create_dir_all(path.parent().expect("snapshot folder")).expect("folder");
        std::fs::write(&path, &text).expect("write snapshot");
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    assert_eq!(text, expected, "{name} differs from {}", path.display());
}

#[test]
fn the_sheet_opens_on_the_composer_section_and_shows_the_attention_key_at_120_by_30() {
    let drawn = screen(&default_sheet(), 120, 30);
    assert_eq!(drawn[1], "Composer", "the composer section comes first");
    assert_eq!(
        drawn[2],
        format!("> {:<55}  {:<30}  submit", "Submit the draft.", "Enter"),
        "a row is what it does, its keys, then its configuration name"
    );
    let attention = drawn
        .iter()
        .find(|row| row.ends_with("attention_next"))
        .expect("attention_next is on the first screen");
    assert!(attention.contains("Alt+A"), "{attention:?}");
    assert!(
        attention.contains("Start with the oldest waiting background request."),
        "{attention:?}"
    );
    for row in &drawn {
        assert!(
            !row.contains("move_left"),
            "the caret keys come after the keys that open something: {row:?}"
        );
    }
    assert_snapshot("120x30", &drawn);
}

#[test]
fn the_sheet_drops_the_configuration_names_first_at_80_by_24() {
    let drawn = screen(&default_sheet(), 80, 24);
    assert_eq!(drawn[1], "Composer");
    assert_eq!(
        drawn[2],
        format!("> {:<46}  Enter", "Submit the draft."),
        "the row keeps what the key does and its chords"
    );
    let list = &drawn[1..20];
    assert!(
        list.iter().all(|row| !row.contains("flight_mark")),
        "no configuration name column at 80 columns"
    );
    assert!(
        list.iter()
            .any(|row| row.contains("Shift+Enter, Alt+Enter, Ctrl+J")),
        "every chord of a row still fits"
    );
    assert!(
        drawn[21].starts_with("submit · Enter · Submit the draft."),
        "the selected row's configuration name is under the list: {:?}",
        drawn[21]
    );
    assert_snapshot("80x24", &drawn);
}

#[test]
fn the_sheet_stays_legible_at_40_by_10() {
    let mut sheet = default_sheet();
    let size = area(40, 10);
    let drawn = screen(&sheet, 40, 10);
    assert!(drawn[0].starts_with("Keys  Filter: "), "{:?}", drawn[0]);
    assert_eq!(drawn[1], "Composer");
    assert_eq!(drawn[2], "> Submit the draft.       Enter");
    assert_eq!(
        drawn[4], "  Insert a newline.       Shift+Enter +2",
        "a row with more chords than fit shows the first and how many more"
    );
    assert_eq!(drawn[8], "submit · Enter · Submit the draft.");
    assert_eq!(drawn[9], "Esc close   ↑/↓ move   PgUp/PgDn page");
    for row in &drawn {
        assert!(
            unicode_width::UnicodeWidthStr::width(row.as_str()) <= 40,
            "{row:?}"
        );
    }
    assert_snapshot("40x10", &drawn);

    // The row under the list carries what the narrow columns cut.
    sheet.handle_key(&press(KeyCode::Down), size);
    sheet.handle_key(&press(KeyCode::Down), size);
    let drawn = screen(&sheet, 40, 10);
    assert_eq!(drawn[4], "> Insert a newline.       Shift+Enter +2");
    assert_eq!(drawn[8], "newline · Shift+Enter, Alt+Enter, Ctrl+J");
}

#[test]
fn a_rebound_action_shows_its_new_chord_and_an_unbound_one_says_so() {
    let map = key_map(&[
        ("fleet_view_open", &["f12", "alt+l"]),
        ("attention_next", &[]),
        ("cron_run_now", &["f6"]),
    ]);
    let mut sheet = sheet_of(&map, SheetFocus::composer());
    let size = area(120, 30);
    let row_of = |sheet: &KeySheet, name: &str| {
        sheet
            .visible()
            .into_iter()
            .map(|(_, row)| row.clone())
            .find(|row| row.config_name == name)
            .unwrap_or_else(|| panic!("{name} is not listed"))
    };
    assert_eq!(row_of(&sheet, "fleet_view_open").keys_text(), "F12, Alt+L");
    assert_eq!(row_of(&sheet, "attention_next").keys_text(), UNBOUND);
    assert_eq!(row_of(&sheet, "session_picker_open").keys_text(), UNBOUND);
    assert_eq!(row_of(&sheet, "cron_run_now").keys_text(), "F6");
    assert_eq!(row_of(&sheet, "submit").keys_text(), "Enter");

    type_text(&mut sheet, "fleet_view_open", size);
    let drawn = screen(&sheet, 120, 30);
    assert_eq!(
        drawn[2],
        format!(
            "> {:<55}  {:<30}  fleet_view_open",
            "List live sessions and keep the current draft.", "F12, Alt+L"
        )
    );
    sheet.handle_key(&press(KeyCode::Esc), size);
    type_text(&mut sheet, "attention_next", size);
    let drawn = screen(&sheet, 120, 30);
    assert_eq!(
        drawn[2],
        format!(
            "> {:<55}  {:<30}  attention_next",
            "Start with the oldest waiting background request.", UNBOUND
        )
    );
}

#[test]
fn the_filter_work_keeps_the_workflow_and_panel_rows_and_drops_submit() {
    let mut sheet = default_sheet();
    let size = area(120, 30);
    assert!(names(&sheet).contains(&"submit".to_owned()));
    type_text(&mut sheet, "work", size);
    assert_eq!(sheet.filter(), "work");
    let kept = names(&sheet);
    assert!(kept.contains(&"workflow_view".to_owned()), "{kept:?}");
    assert!(kept.contains(&"layout_panel".to_owned()), "{kept:?}");
    assert!(!kept.contains(&"submit".to_owned()), "{kept:?}");
    for (_, row) in sheet.visible() {
        let text = format!(
            "{} {} {}",
            row.description,
            row.keys_text(),
            row.config_name
        )
        .to_lowercase();
        let typed = row.kind == RowKind::Command && row.keys_text().contains("work");
        assert!(text.contains("work") || typed, "{row:?}");
    }
    let drawn = screen(&sheet, 120, 30);
    assert!(drawn[0].starts_with("Keys  Filter: work"), "{:?}", drawn[0]);
    assert_eq!(
        cursor(&sheet, size),
        Some((18, 0)),
        "the cursor follows the filter text"
    );
    assert_eq!(
        cursor(&default_sheet(), size),
        Some((14, 0)),
        "with no filter the cursor is where the text will start"
    );
    assert!(drawn.iter().any(|row| row.ends_with("workflow_view")));
    assert!(drawn.iter().any(|row| row.ends_with("layout_panel")));
    assert!(drawn.iter().all(|row| !row.ends_with("  submit")));
}

#[test]
fn the_filter_matches_what_a_key_does_its_chord_or_its_configuration_name() {
    let size = area(120, 30);
    let filtered = |text: &str| {
        let mut sheet = default_sheet();
        type_text(&mut sheet, text, size);
        names(&sheet)
    };
    assert_eq!(filtered("oldest waiting"), ["attention_next"]);
    assert_eq!(filtered("OLDEST Waiting"), ["attention_next"]);
    assert_eq!(filtered("attention_n"), ["attention_next"]);
    assert_eq!(filtered("alt+w"), ["workflow_view"]);
    assert_eq!(filtered("Alt+W"), ["workflow_view"]);
    // Every word must be found, in any order and in any column.
    assert_eq!(filtered("alt+a request"), ["attention_next"]);
    assert_eq!(
        filtered("unbound picker"),
        ["session_picker_open"],
        "an action without a key is found by the word the sheet shows for it"
    );
    assert!(filtered("no such key anywhere").is_empty());
}

#[test]
fn a_filter_with_no_match_says_so_and_escape_clears_it() {
    let mut sheet = default_sheet();
    let size = area(80, 24);
    type_text(&mut sheet, "zzzz", size);
    let drawn = screen(&sheet, 80, 24);
    assert_eq!(drawn[1], "No key matches \"zzzz\".");
    assert!(drawn[23].starts_with("Esc clear filter"), "{:?}", drawn[23]);
    assert!(sheet.selected().is_none());
    for code in [KeyCode::Down, KeyCode::PageDown, KeyCode::End, KeyCode::Up] {
        assert_eq!(sheet.handle_key(&press(code), size), SheetKey::Open);
    }
    assert_eq!(screen(&sheet, 80, 24)[1], "No key matches \"zzzz\".");
}

#[test]
fn backspace_edits_the_filter_and_escape_clears_it_before_it_closes_the_sheet() {
    let mut sheet = default_sheet();
    let size = area(120, 30);
    let all = names(&sheet).len();
    type_text(&mut sheet, "workx", size);
    assert!(names(&sheet).is_empty());
    assert_eq!(
        sheet.handle_key(&press(KeyCode::Backspace), size),
        SheetKey::Open
    );
    assert_eq!(sheet.filter(), "work");
    assert!(names(&sheet).contains(&"workflow_view".to_owned()));

    assert_eq!(
        sheet.handle_key(&press(KeyCode::Esc), size),
        SheetKey::Open,
        "the first Esc clears the filter and keeps the sheet open"
    );
    assert_eq!(sheet.filter(), "");
    assert_eq!(names(&sheet).len(), all);
    assert_eq!(
        sheet.handle_key(&press(KeyCode::Esc), size),
        SheetKey::Close,
        "the second Esc closes the sheet"
    );

    // Backspace on an empty filter changes nothing, and a leading space is not kept.
    let mut sheet = default_sheet();
    assert_eq!(
        sheet.handle_key(&press(KeyCode::Backspace), size),
        SheetKey::Open
    );
    type_text(&mut sheet, " ", size);
    assert_eq!(sheet.filter(), "");
    assert_eq!(names(&sheet).len(), all);
}

#[test]
fn the_arrow_and_page_keys_move_the_selection_and_keep_it_on_screen() {
    let mut sheet = default_sheet();
    let size = area(120, 30);
    let selected = |sheet: &KeySheet| sheet.selected().expect("a row").config_name.clone();
    let marked = |sheet: &KeySheet| {
        let drawn = screen(sheet, 120, 30);
        let rows: Vec<&String> = drawn[1..26]
            .iter()
            .filter(|row| row.starts_with("> "))
            .collect();
        assert_eq!(rows.len(), 1, "one row is marked: {drawn:#?}");
        rows[0].clone()
    };
    assert_eq!(selected(&sheet), "submit");
    sheet.handle_key(&press(KeyCode::Up), size);
    assert_eq!(selected(&sheet), "submit", "Up stops at the first row");
    sheet.handle_key(&press(KeyCode::Down), size);
    assert_eq!(selected(&sheet), "flight_mark");
    assert!(marked(&sheet).ends_with("flight_mark"));

    // A page is the height of the list: 25 rows at 120 by 30.
    sheet.handle_key(&press(KeyCode::PageDown), size);
    let after_page = names(&sheet)[26].clone();
    assert_eq!(selected(&sheet), after_page);
    assert!(marked(&sheet).ends_with(&after_page));
    assert_eq!(
        screen(&sheet, 120, 30)[25],
        marked(&sheet),
        "the list moved only as far as the selected row needed"
    );
    sheet.handle_key(&press(KeyCode::PageUp), size);
    assert_eq!(selected(&sheet), "flight_mark");
    assert!(marked(&sheet).ends_with("flight_mark"));

    sheet.handle_key(&press(KeyCode::End), size);
    let last = sheet.visible().len() - 1;
    let drawn = screen(&sheet, 120, 30);
    assert!(drawn[0].ends_with(&format!("{}/{}", last + 1, last + 1)));
    assert!(marked(&sheet).contains("/stop"), "{:?}", marked(&sheet));
    sheet.handle_key(&press(KeyCode::Down), size);
    assert!(
        marked(&sheet).contains("/stop"),
        "Down stops at the last row"
    );
    sheet.handle_key(&press(KeyCode::Home), size);
    assert_eq!(selected(&sheet), "submit");
    assert_eq!(screen(&sheet, 120, 30)[1], "Composer");
}

#[test]
fn a_sections_first_row_keeps_its_heading_on_screen() {
    let mut sheet = default_sheet();
    let size = area(80, 12);
    let composer = sheet.sections()[0].rows.len();
    for _ in 0..composer {
        sheet.handle_key(&press(KeyCode::Down), size);
    }
    let drawn = screen(&sheet, 80, 12);
    let marked = drawn
        .iter()
        .position(|row| row.starts_with("> "))
        .expect("a marked row");
    assert_eq!(drawn[marked - 1], "Workflow progress", "{drawn:#?}");
}

#[test]
fn every_key_is_taken_and_one_with_no_use_changes_nothing() {
    let mut sheet = default_sheet();
    let size = area(120, 30);
    type_text(&mut sheet, "work", size);
    sheet.handle_key(&press(KeyCode::Down), size);
    let before = sheet.clone();
    let chord = |code, ctrl, alt| Key {
        code,
        mods: Mods {
            ctrl,
            alt,
            ..Mods::default()
        },
        kind: KeyKind::Press,
    };
    let unused = [
        press(KeyCode::Enter),
        press(KeyCode::Tab),
        press(KeyCode::Left),
        press(KeyCode::Right),
        press(KeyCode::Delete),
        press(KeyCode::Insert),
        press(KeyCode::F(1)),
        press(KeyCode::F(3)),
        press(KeyCode::Other),
        chord(KeyCode::Char('c'), true, false),
        chord(KeyCode::Char('w'), false, true),
        chord(KeyCode::Char('a'), false, true),
        chord(KeyCode::Up, true, false),
        chord(KeyCode::Backspace, false, true),
        Key {
            kind: KeyKind::Release,
            ..press(KeyCode::Esc)
        },
        Key {
            kind: KeyKind::Release,
            ..press(KeyCode::Char('x'))
        },
    ];
    for key in unused {
        assert_eq!(sheet.handle_key(&key, size), SheetKey::Open, "{key:?}");
        assert_eq!(sheet, before, "{key:?} changed the sheet");
    }
    // A held key repeats as a press does.
    let repeat = Key {
        kind: KeyKind::Repeat,
        ..press(KeyCode::Down)
    };
    assert_eq!(sheet.handle_key(&repeat, size), SheetKey::Open);
    assert_ne!(sheet, before);
}

#[test]
fn the_sections_follow_the_focus_then_the_documented_order_then_the_commands() {
    let sheet = default_sheet();
    let titles: Vec<&str> = sheet
        .sections()
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    let mut expected = vec![context_title(KeyContext::Composer)];
    expected.extend(
        CONTEXT_ORDER
            .into_iter()
            .filter(|context| *context != KeyContext::Composer)
            .map(context_title),
    );
    expected.push(COMMANDS_TITLE);
    assert_eq!(titles, expected);

    let bindings: usize = sheet
        .sections()
        .iter()
        .flat_map(|section| &section.rows)
        .filter(|row| row.kind == RowKind::Binding)
        .count();
    assert_eq!(
        bindings,
        KeyMap::defaults().rows().len(),
        "every binding of every table is listed once"
    );

    let queue = sheet_of(
        &KeyMap::defaults(),
        SheetFocus {
            context: KeyContext::QueueSelection,
            note: None,
        },
    );
    assert_eq!(queue.sections()[0].title, "Queue selection");
    assert_eq!(queue.sections()[1].title, "Workflow progress");
    assert_eq!(queue.sections().len(), sheet.sections().len());
}

#[test]
fn the_last_section_lists_talarias_own_slash_commands_with_their_summaries() {
    let sheet = default_sheet();
    let table = LocalCommandTable::builtin();
    let section = sheet.sections().last().expect("a section");
    assert_eq!(section.title, COMMANDS_TITLE);
    assert_eq!(section.rows.len(), table.iter().count());
    for (row, command) in section.rows.iter().zip(table.iter()) {
        assert_eq!(row.kind, RowKind::Command);
        assert_eq!(row.description, command.summary);
        assert_eq!(row.keys_text(), format!("/{}", command.name));
        assert_eq!(row.config_name, "");
    }

    let mut sheet = default_sheet();
    let size = area(120, 30);
    type_text(&mut sheet, "/quit", size);
    let drawn = screen(&sheet, 120, 30);
    assert_eq!(drawn[1], COMMANDS_TITLE);
    assert_eq!(
        drawn[2],
        format!(
            "> {:<55}  /quit",
            "Leave Talaria; the session keeps running in Hermes"
        )
    );
    assert_eq!(
        drawn[27], "/quit · /exit · Leave Talaria; the session keeps running in Hermes",
        "the row under the list names the alias"
    );
    // An alias and an argument hint are found too.
    let mut sheet = default_sheet();
    type_text(&mut sheet, "/checkpoint", size);
    assert_eq!(sheet.selected().expect("a row").keys_text(), "/rewind");
}

#[test]
fn help_for_a_focus_the_key_map_does_not_describe_comes_before_every_section() {
    let note = FocusNote {
        title: "Prompt card keys".to_owned(),
        lines: vec![
            "Up / Down select".to_owned(),
            "Enter or 1–9 answer".to_owned(),
            "Tab add a note".to_owned(),
        ],
    };
    let sheet = sheet_of(
        &KeyMap::defaults(),
        SheetFocus {
            context: KeyContext::Composer,
            note: Some(note),
        },
    );
    let drawn = screen(&sheet, 80, 24);
    assert_eq!(
        &drawn[1..8],
        [
            "Prompt card keys",
            "> Up / Down select",
            "  Enter or 1–9 answer",
            "  Tab add a note",
            "",
            "Composer",
            &format!("  {:<46}  Enter", "Submit the draft."),
        ]
    );
    assert_eq!(sheet.sections()[0].rows[0].kind, RowKind::Note);

    // A long line wraps instead of being cut, and the filter reaches it.
    let long = "Esc returns to the confirmation card. When its keys appear, Enter or y switches \
                models and Esc or n keeps the current model.";
    let mut sheet = sheet_of(
        &KeyMap::defaults(),
        SheetFocus {
            context: KeyContext::Composer,
            note: Some(FocusNote {
                title: "Model confirmation keys".to_owned(),
                lines: vec![long.to_owned()],
            }),
        },
    );
    let drawn = screen(&sheet, 40, 10);
    assert_eq!(
        &drawn[1..6],
        [
            "Model confirmation keys",
            "> Esc returns to the confirmation card.",
            "  When its keys appear, Enter or y",
            "  switches models and Esc or n keeps the",
            "  current model.",
        ]
    );
    type_text(&mut sheet, "switches models", area(40, 10));
    assert_eq!(sheet.visible().len(), 1);
    assert_eq!(screen(&sheet, 40, 10)[1], "Model confirmation keys");
}

#[test]
fn the_selected_row_is_marked_without_colour() {
    let sheet = default_sheet();
    let buffer = draw(&sheet, area(80, 24));
    let reversed = |y: u16| buffer[(4, y)].modifier.contains(Modifier::REVERSED);
    assert!(reversed(2), "the selected row is reversed");
    assert!(!reversed(3), "the row under it is not");
    assert!(
        buffer[(0, 1)].modifier.contains(Modifier::BOLD),
        "a heading is bold"
    );
    assert_eq!(buffer[(0, 2)].symbol(), ">");
}

#[test]
fn the_sheets_own_keys_are_none_of_the_keys_another_layer_may_take() {
    let mut sheet = default_sheet();
    let size = area(120, 30);
    let before = sheet.clone();
    let ctrl = |character| Key {
        code: KeyCode::Char(character),
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
        kind: KeyKind::Press,
    };
    for key in [
        press(KeyCode::F(1)),
        press(KeyCode::F(2)),
        ctrl('b'),
        ctrl('s'),
    ] {
        assert_eq!(sheet.handle_key(&key, size), SheetKey::Open);
        assert_eq!(sheet, before, "{key:?} is not a key of the sheet");
    }
    for (filter, width) in [("", 120), ("", 40), ("work", 120), ("zzzz", 80)] {
        let mut sheet = default_sheet();
        type_text(&mut sheet, filter, area(width, 30));
        let drawn = screen(&sheet, width, 30);
        let own = format!("{} {}", drawn[0], drawn[29]);
        for taken in ["F1", "F2", "Ctrl+B", "Ctrl+S"] {
            assert!(!own.contains(taken), "{own:?} names {taken}");
        }
    }
}

#[test]
fn the_sheet_draws_at_any_size_without_leaving_its_area() {
    let mut sheet = default_sheet();
    for width in 0..=24u16 {
        for height in 0..=12u16 {
            let outer = area(30, 14);
            let inner = Rect::new(3, 1, width, height);
            let mut buffer = Buffer::empty(outer);
            let cursor = sheet.render(inner, &mut buffer, &ViewStyles::default());
            assert!(
                cursor.is_none_or(|place| inner.contains(place.into())),
                "{width}x{height}: the cursor is outside the area"
            );
            for y in 0..outer.height {
                for x in 0..outer.width {
                    let inside = inner.contains((x, y).into());
                    assert!(
                        inside || buffer[(x, y)].symbol() == " ",
                        "{width}x{height}: wrote outside the area at {x},{y}"
                    );
                }
            }
            for code in [KeyCode::PageDown, KeyCode::Down, KeyCode::Up, KeyCode::End] {
                sheet.handle_key(&press(code), inner);
            }
            sheet.handle_key(&press(KeyCode::Home), inner);
        }
    }
    type_text(&mut sheet, &"long filter text ".repeat(8), area(24, 6));
    assert_eq!(sheet.filter().chars().count(), 64, "the filter is bounded");
    let drawn = screen(&sheet, 24, 6);
    assert!(drawn[0].starts_with("Keys  Filter: …"), "{:?}", drawn[0]);
}
