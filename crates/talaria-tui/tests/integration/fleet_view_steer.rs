//! The line below a reply: its two keys while a turn runs, and what became of the words.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use talaria_core::directory::rows::RowKey;
use talaria_core::fleet::{FleetBackend, FleetRow, RowState};
use talaria_core::fleet_view::{
    FleetAction, FleetViewInput, FleetViewState, SteerInput, SteerOutcome, update,
};
use talaria_tui::fleet_view::{FleetTheme, FleetView};

const WIDTHS: [u16; 3] = [60, 80, 120];

fn key() -> RowKey {
    RowKey {
        profile: "fixture".to_owned(),
        session_id: "s-1".to_owned(),
    }
}

/// The reply line of one row, open.
fn replying(state: RowState) -> FleetViewState {
    let row = FleetRow {
        context: Default::default(),
        terminal_location: None,
        key: key(),
        title: "compile".to_owned(),
        model: None,
        source: None,
        started_at: None,
        message_count: 1,
        state,
        state_since: 1.0,
        outcome: None,
        foreground: false,
        subscribed: false,
        stale: false,
        gone: false,
        unlisted: false,
        activity: None,
        cost_usd: None,
        backend: FleetBackend::Hermes,
        agent: None,
        occupancy: None,
        cost: None,
    };
    let mut view = FleetViewState::new(None, 1.0);
    let snapshot = FleetViewInput::Snapshot {
        version: 1,
        rows: vec![row],
        queue: vec![],
        profiles: vec![],
        scope_note: None,
        link_note: None,
    };
    let _ = update(&mut view, snapshot, 10);
    let _ = update(&mut view, FleetViewInput::Action(FleetAction::Reply), 10);
    view
}

fn screen(view: &FleetViewState, width: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, 24)).expect("terminal");
    terminal
        .draw(|frame| {
            let theme = FleetTheme::default();
            FleetView::draw(view, None, frame.area(), frame.buffer_mut(), &theme);
        })
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let line = |y| {
        (0..width)
            .map(|x| buffer[(x, y)].symbol())
            .collect::<String>()
    };
    (0..24).map(|y| line(y).trim_end().to_owned()).collect()
}

fn footer(view: &FleetViewState, width: u16) -> String {
    screen(view, width).pop().unwrap_or_default()
}

fn steer(view: &mut FleetViewState, text: &str, outcome: SteerOutcome) {
    for character in text.chars() {
        let _ = update(view, FleetViewInput::Text(character), 10);
    }
    let _ = update(view, FleetViewInput::Action(FleetAction::Steer), 10);
    let done = SteerInput::Done {
        key: key(),
        outcome,
    };
    let _ = update(view, FleetViewInput::Steer(Box::new(done)), 10);
}

#[test]
fn both_keys_are_named_only_while_a_turn_runs() {
    for width in WIDTHS {
        for state in [RowState::Working, RowState::NeedsYou] {
            assert_eq!(
                footer(&replying(state), width),
                "enter queue \u{b7} alt+k steer \u{b7} esc keep draft"
            );
        }
        assert_eq!(
            footer(&replying(RowState::Idle), width),
            "enter send \u{b7} esc keep draft"
        );
    }
}

#[test]
fn what_became_of_the_words_fits_in_60_columns() {
    let refused = || SteerOutcome::Refused {
        reason: "stale_generation".to_owned(),
    };
    for (outcome, line) in [
        (
            SteerOutcome::HandedOver,
            "Handed over. The agent reads it before its next step.",
        ),
        (
            refused(),
            "The turn ended first. Enter sends this as a new prompt.",
        ),
        (
            SteerOutcome::NothingRuns,
            "Nothing is running. Enter sends this as a new prompt.",
        ),
        (
            SteerOutcome::Unknown,
            "The agent may have this already. Enter sends it once more.",
        ),
        (
            SteerOutcome::Unsupported,
            "This Hermes cannot steer. Enter queues it after the turn.",
        ),
    ] {
        for width in WIDTHS {
            let mut view = replying(RowState::Working);
            steer(&mut view, "use rust", outcome.clone());
            let screen = screen(&view, width);
            assert_eq!(screen.last().map(String::as_str), Some(line));
            let keeps = outcome != SteerOutcome::HandedOver;
            assert_eq!(
                screen.iter().any(|row| row.contains("use rust")),
                keeps,
                "{screen:#?}"
            );
        }
    }
}
