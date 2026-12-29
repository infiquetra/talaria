//! The question before a session is stopped, ended or archived, what is said afterwards, and the
//! archived conversations, at the widths of a small and a wide terminal.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use talaria_core::directory::rows::{DirectoryRow, RowKey, RowOrigin};
use talaria_core::directory::state::{
    PickerAction, PickerEffect, PickerInput, PickerState, update as picker_update,
};
use talaria_core::fleet::{FleetBackend, FleetRow, RowState};
use talaria_core::fleet_view::{FleetAction, FleetViewInput, FleetViewState, update};
use talaria_core::put_away::{Before, Facts, Input, Numbers, Outcome};
use talaria_tui::fleet_view::{FleetTheme, FleetView, is_question_whole};
use talaria_tui::session_picker::{PickerTheme, SessionPickerView, is_put_away_whole};
use talaria_tui::theme::surfaces::ViewStyles;

const NOW: f64 = 1_798_502_428.0;
const SIZES: [(u16, u16); 2] = [(60, 24), (120, 40)];

fn text(buffer: &Buffer) -> Vec<String> {
    let area = buffer.area;
    (0..area.height)
        .map(|y| {
            let row: String = (0..area.width).map(|x| buffer[(x, y)].symbol()).collect();
            row.trim_end().to_owned()
        })
        .collect()
}

/// The rows as one line, so that a sentence is found wherever it was wrapped.
fn flat(rows: &[String]) -> String {
    let words: Vec<&str> = rows.iter().flat_map(|row| row.split_whitespace()).collect();
    words.join(" ")
}

fn key(id: &str) -> RowKey {
    RowKey {
        profile: "default".into(),
        session_id: id.into(),
    }
}

fn busy() -> Facts {
    Facts {
        numbers: Numbers {
            revision: 1,
            generation: 2,
        },
        running: true,
        waiting: true,
        queued: vec!["a".into(), "b".into()],
        scheduled: false,
    }
}

fn row(id: &str, title: &str, origin: RowOrigin) -> DirectoryRow {
    DirectoryRow {
        key: key(id),
        title: title.into(),
        source: Some("tui".into()),
        started_at: Some(NOW - 60.0),
        details: None,
        message_count: 2,
        running: false,
        model: None,
        origin,
    }
}

fn picker() -> PickerState {
    let mut state = PickerState::new();
    let live = (0..30)
        .map(|index| {
            row(
                &format!("s{index}"),
                &format!("Task {index}"),
                RowOrigin::Live,
            )
        })
        .collect();
    for input in [
        PickerInput::Opened {
            profiles: vec!["default".into()],
            foreground: None,
            scope_note: None,
            cached: vec![],
            generation: 1,
        },
        PickerInput::Capabilities {
            generation: 1,
            picker: false,
            cursor: false,
        },
        PickerInput::Listed {
            generation: 1,
            profile: "default".into(),
            origin: RowOrigin::Live,
            rows: live,
            skipped: 0,
        },
    ] {
        picker_update(&mut state, input, 10);
    }
    state
}

fn tell(state: &mut PickerState, input: Input) {
    picker_update(state, PickerInput::PutAway(Box::new(input)), 10);
}

fn act(state: &mut PickerState, action: PickerAction) -> Vec<PickerEffect> {
    picker_update(state, PickerInput::Action(action), 10)
}

/// Press the key, and give this answer to what Hermes is asked.
fn ask(state: &mut PickerState, action: PickerAction, op: u64, outcome: Outcome) {
    act(state, action);
    tell(state, Input::Sent(op));
    tell(state, Input::Answered { op, outcome });
}

fn draw_picker(state: &PickerState, (cols, rows): (u16, u16)) -> Vec<String> {
    let area = Rect::new(0, 0, cols, rows);
    let mut plain = Buffer::empty(area);
    SessionPickerView::draw(state, area, &mut plain, NOW, &PickerTheme::new());
    let mut themed = Buffer::empty(area);
    SessionPickerView::draw_with_theme(state, area, &mut themed, NOW, &ViewStyles::default());
    assert_eq!(text(&plain), text(&themed));
    text(&plain)
}

#[test]
fn the_picker_shows_the_whole_question_and_the_row_it_is_about() {
    for size in SIZES {
        let mut state = picker();
        act(&mut state, PickerAction::Bottom);
        ask(&mut state, PickerAction::End, 1, Outcome::Found(busy()));
        let rows = draw_picker(&state, size);
        let all = flat(&rows);
        let question = state.put_away().question().unwrap();
        assert!(all.contains(&question), "{rows:#?}");
        assert_eq!(rows.last().unwrap(), " y end it · n go back");
        assert!(
            all.contains("▸ Task 9"),
            "the row stays in sight: {rows:#?}"
        );
        assert!(is_put_away_whole(&state, Rect::new(0, 0, size.0, size.1)));
    }
}

#[test]
fn a_question_that_does_not_fit_says_so() {
    let mut state = picker();
    ask(&mut state, PickerAction::End, 1, Outcome::Found(busy()));
    let rows = draw_picker(&state, (60, 7));
    assert!(flat(&rows).contains("Make the window larger to read the whole question."));
    assert!(!flat(&rows).contains("y end it"), "{rows:#?}");
    assert!(!is_put_away_whole(&state, Rect::new(0, 0, 60, 7)));
}

#[test]
fn an_archive_names_the_key_that_undoes_it() {
    for size in SIZES {
        let mut state = picker();
        let numbers = Numbers::default();
        let rest = Facts::default();
        ask(&mut state, PickerAction::Archive, 1, Outcome::Found(rest));
        assert!(flat(&draw_picker(&state, size)).contains("y archive it · n go back"));
        tell(&mut state, Input::Yes);
        tell(&mut state, Input::Sent(2));
        let outcome = Outcome::Archived(numbers);
        tell(&mut state, Input::Answered { op: 2, outcome });
        let rows = draw_picker(&state, size);
        assert!(
            flat(&rows).contains("Archived \"Task 0\". u takes it back."),
            "{rows:#?}"
        );
        assert!(rows.last().unwrap().contains("Enter open"), "the keys stay");
        act(&mut state, PickerAction::Search);
        picker_update(&mut state, PickerInput::Escape, 10);
        assert!(!flat(&draw_picker(&state, size)).contains("takes it back"));
    }
}

/// Whatever the width, the key and what it does stand in one row.
#[test]
fn the_key_that_undoes_an_archive_is_not_parted_from_its_words() {
    for width in 40..100 {
        let mut state = picker();
        let rest = Facts::default();
        ask(&mut state, PickerAction::Archive, 1, Outcome::Found(rest));
        tell(&mut state, Input::Yes);
        tell(&mut state, Input::Sent(2));
        let outcome = Outcome::Archived(Numbers::default());
        tell(&mut state, Input::Answered { op: 2, outcome });
        let rows = draw_picker(&state, (width, 24));
        assert!(
            rows.iter().any(|row| row.contains("u takes it back.")),
            "{width}: {rows:#?}"
        );
    }
}

#[test]
fn a_long_sentence_is_read_whole() {
    for size in SIZES {
        let mut state = picker();
        ask(&mut state, PickerAction::Archive, 1, Outcome::Found(busy()));
        let said = state.notice().unwrap().to_owned();
        let rows = draw_picker(&state, size);
        assert!(flat(&rows).contains(&said), "{rows:#?}");
    }
}

#[test]
fn the_list_names_the_new_keys() {
    let state = picker();
    let at = |size| flat(&draw_picker(&state, size));
    for size in SIZES {
        assert!(
            at(size).contains("X end · A archive · a archived"),
            "{size:?}"
        );
    }
    assert!(at((120, 40)).contains("Ctrl+R refresh · s Claude Code, Codex"));
}

#[test]
fn the_archived_conversations_have_a_page_of_their_own() {
    for size in SIZES {
        let mut state = picker();
        let [PickerEffect::ListArchived { generation }] =
            act(&mut state, PickerAction::Archived)[..]
        else {
            panic!("no list");
        };
        let listed = |rows| PickerInput::ListedArchived {
            generation,
            profile: "default".into(),
            rows,
            skipped: 0,
            has_more: false,
        };
        picker_update(&mut state, listed(vec![]), 10);
        let rows = draw_picker(&state, size);
        assert!(rows[0].starts_with(" Archived conversations"), "{rows:#?}");
        assert!(
            flat(&rows).contains("No archived conversations."),
            "{rows:#?}"
        );
        assert!(flat(&rows).contains("a back to the sessions"), "{rows:#?}");

        let away = row("away", "Last week", RowOrigin::Archived);
        picker_update(&mut state, listed(vec![(away, Numbers::default())]), 10);
        let rows = draw_picker(&state, size);
        assert!(flat(&rows).contains("Archived (1)"), "{rows:#?}");
        assert!(flat(&rows).contains("▸ Last week"), "{rows:#?}");
        assert!(flat(&rows).contains("A take it back"), "{rows:#?}");
    }
}

fn fleet(state: RowState, backend: FleetBackend) -> FleetViewState {
    let mut view = FleetViewState::new(None, NOW);
    let rows = vec![FleetRow {
        context: Default::default(),
        terminal_location: None,
        key: key("parser"),
        title: "Fix the parser".into(),
        model: None,
        source: Some("tui".into()),
        started_at: Some(NOW - 60.0),
        message_count: 2,
        state,
        state_since: NOW - 20.0,
        outcome: None,
        foreground: false,
        subscribed: false,
        stale: false,
        gone: false,
        unlisted: false,
        activity: None,
        cost_usd: None,
        backend,
        agent: None,
        occupancy: None,
        cost: None,
    }];
    let snapshot = FleetViewInput::Snapshot {
        version: 1,
        rows,
        queue: vec![],
        profiles: vec![],
        scope_note: None,
        link_note: None,
    };
    update(&mut view, snapshot, 10);
    view
}

fn draw_fleet(state: &FleetViewState, (cols, rows): (u16, u16)) -> Vec<String> {
    let area = Rect::new(0, 0, cols, rows);
    let mut buffer = Buffer::empty(area);
    FleetView::draw(state, None, area, &mut buffer, &FleetTheme::default());
    text(&buffer)
}

#[test]
fn the_fleet_shows_the_whole_question_before_an_end() {
    for size in SIZES {
        let mut state = fleet(RowState::NeedsYou, FleetBackend::Hermes);
        assert!(flat(&draw_fleet(&state, size)).contains("X end · A archive"));
        update(&mut state, FleetViewInput::Action(FleetAction::End), 10);
        for input in [
            Input::Sent(1),
            Input::Answered {
                op: 1,
                outcome: Outcome::Found(busy()),
            },
        ] {
            update(&mut state, FleetViewInput::PutAway(Box::new(input)), 10);
        }
        let (_, question) = state.question().unwrap();
        let rows = draw_fleet(&state, size);
        assert!(flat(&rows).contains(&question), "{rows:#?}");
        assert_eq!(rows.last().unwrap(), " y end it · n go back");
        assert!(flat(&rows).contains("Fix the parser"));
        assert!(is_question_whole(&state, Rect::new(0, 0, size.0, size.1)));

        for input in [
            Input::Yes,
            Input::Sent(2),
            Input::Answered {
                op: 2,
                outcome: Outcome::KeptOpen(Before {
                    dropped: 2,
                    stopped: true,
                }),
            },
        ] {
            update(&mut state, FleetViewInput::PutAway(Box::new(input)), 10);
        }
        let rows = draw_fleet(&state, size);
        let said = "Its 2 queued prompts are dropped. Its turn is stopped.";
        assert!(flat(&rows).contains(said), "{rows:#?}");
    }
}

#[test]
fn the_question_before_a_stop_is_whole_too() {
    for size in SIZES {
        let mut state = fleet(RowState::Working, FleetBackend::Hermes);
        update(&mut state, FleetViewInput::Action(FleetAction::Stop), 10);
        let (_, question) = state.question().unwrap();
        let rows = draw_fleet(&state, size);
        assert!(flat(&rows).contains(&question), "{rows:#?}");
        assert_eq!(
            rows.last().unwrap(),
            " x stop it · any other key keeps it running"
        );
    }
}

#[test]
fn an_agent_of_another_program_has_no_keys_for_it() {
    let state = fleet(RowState::Working, FleetBackend::Acp);
    assert!(!flat(&draw_fleet(&state, (120, 40))).contains("A archive"));
}
