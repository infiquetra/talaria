//! Which keys reach the question before a session is stopped, ended or archived, and when.

use crossterm::event::{Event, KeyEventKind};
use talaria_app::app::{AppEffect, Screen};
use talaria_core::directory::rows::{DirectoryRow, RowKey, RowOrigin};
use talaria_core::directory::state::{PickerAction, PickerInput, PickerState};
use talaria_core::fleet::{FleetBackend, FleetRow, RowState};
use talaria_core::fleet_view::{FleetViewEffect, FleetViewInput, FleetViewState, Focus};
use talaria_core::put_away::{Deed, Facts, Order, Outcome, Work};

use super::super::ScreenInput;
use super::*;

const X: KeyCode = KeyCode::Char('x');
const END: KeyCode = KeyCode::Char('X');
const YES: KeyCode = KeyCode::Char('y');
const NO: KeyCode = KeyCode::Char('n');

fn key(id: &str) -> RowKey {
    RowKey {
        profile: "default".into(),
        session_id: id.into(),
    }
}

struct Terminal {
    app: AppState,
    screen: TuiScreen<Vec<u8>>,
    _home: tempfile::TempDir,
}

impl Terminal {
    fn new(prepare: impl FnOnce(&mut AppState)) -> Self {
        let home = tempfile::tempdir().unwrap();
        let screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let mut app = AppState::new("default");
        prepare(&mut app);
        let mut terminal = Self {
            app,
            screen,
            _home: home,
        };
        terminal.draw();
        terminal
    }

    fn fleet() -> Self {
        Self::new(|app| {
            let mut fleet = FleetViewState::new(None, 10.0);
            let row = FleetRow {
                context: Default::default(),
                key: key("parser"),
                title: "Fix the parser".into(),
                model: None,
                source: None,
                started_at: None,
                message_count: 1,
                state: RowState::Working,
                state_since: 0.,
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
                terminal_location: None,
            };
            let snapshot = FleetViewInput::Snapshot {
                version: 1,
                rows: vec![row],
                queue: vec![],
                profiles: vec![],
                scope_note: None,
                link_note: None,
            };
            talaria_core::fleet_view::update(&mut fleet, snapshot, 5);
            app.fleet = Some(fleet);
        })
    }

    fn picker() -> Self {
        Self::new(|app| {
            let mut picker = PickerState::new();
            let row = DirectoryRow {
                key: key("parser"),
                title: "Fix the parser".into(),
                source: Some("tui".into()),
                started_at: None,
                details: None,
                message_count: 1,
                running: true,
                model: None,
                origin: RowOrigin::Live,
            };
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
                    rows: vec![row],
                    skipped: 0,
                },
            ] {
                talaria_core::directory::state::update(&mut picker, input, 5);
            }
            app.picker = Some(picker);
        })
    }

    fn draw(&mut self) {
        self.screen.sync_picker(self.app.picker.as_ref());
        self.screen.sync_fleet(&self.app.view());
        self.screen.draw(&self.app.view());
    }

    /// Press a key `ms` after now. Hermes is asked by what comes back.
    fn press_as(&mut self, key: KeyEvent, ms: u64) -> Vec<AppEffect> {
        let at = Instant::now() + Duration::from_millis(ms);
        let input = ScreenInput::Terminal(Event::Key(key));
        let actions = self.screen.input(input, &self.app.view(), at);
        let effects = actions
            .into_iter()
            .flat_map(|action| update(&mut self.app, AppMessage::User(action)))
            .collect();
        self.draw();
        effects
    }

    fn press(&mut self, code: KeyCode, ms: u64) -> Vec<AppEffect> {
        self.press_as(KeyEvent::from(code), ms)
    }

    /// Hermes says how the session stands, and the question comes up.
    fn ask(&mut self, effects: Vec<AppEffect>) {
        let (op, order) = order(&effects).expect("an order");
        assert_eq!(order.work, Work::Look(Deed::End));
        self.answer(op, order, Outcome::Found(at_work()));
    }

    fn answer(&mut self, op: u64, order: Order, outcome: Outcome) {
        let done = talaria_app::app::PutAwayDone { op, order, outcome };
        let _ = update(&mut self.app, AppMessage::PutAway(Box::new(done)));
        self.draw();
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        let input = ScreenInput::Terminal(Event::Resize(cols, rows));
        let _ = self.screen.input(input, &self.app.view(), Instant::now());
        self.draw();
    }
}

fn at_work() -> Facts {
    Facts {
        running: true,
        ..Facts::default()
    }
}

fn order(effects: &[AppEffect]) -> Option<(u64, Order)> {
    effects.iter().find_map(|effect| match effect {
        AppEffect::PutAway { op, order } => Some((*op, (**order).clone())),
        _ => None,
    })
}

fn stops(effects: &[AppEffect]) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, AppEffect::FleetPeek(FleetViewEffect::Stop(_))))
}

#[test]
fn two_stops_in_one_go_stop_nothing() {
    let mut terminal = Terminal::fleet();
    assert!(!stops(&terminal.press(X, 0)));
    assert!(!stops(&terminal.press(X, 1)), "the same go");
    let fleet = terminal.app.fleet.as_ref().unwrap();
    assert_eq!(fleet.focus(), &Focus::ConfirmStop, "the question stays");
    assert!(stops(&terminal.press(X, 400)), "a person who has read it");
}

#[test]
fn another_key_keeps_the_turn_running() {
    let mut terminal = Terminal::fleet();
    terminal.press(X, 0);
    assert!(!stops(&terminal.press(KeyCode::Char('q'), 400)));
    let fleet = terminal.app.fleet.as_ref().unwrap();
    assert_eq!(fleet.focus(), &Focus::List);
    assert_eq!(fleet.notice(), Some("Stop cancelled."));
}

#[test]
fn a_question_takes_a_yes_only_after_a_moment() {
    for mut terminal in [Terminal::fleet(), Terminal::picker()] {
        let effects = terminal.press(END, 0);
        terminal.ask(effects);
        assert_eq!(order(&terminal.press(YES, 100)), None);
        assert_eq!(order(&terminal.press(KeyCode::Enter, 200)), None);
        assert_eq!(order(&terminal.press(END, 400)), None, "the key again");
        let effects = terminal.press(YES, 400);
        let (_, order) = order(&effects).expect("an order");
        assert_eq!(order.work, Work::End(at_work()));
        assert_eq!(order.key, key("parser"));
    }
}

#[test]
fn a_held_key_and_a_shortcut_are_no_yes() {
    let mut terminal = Terminal::picker();
    let effects = terminal.press(END, 0);
    terminal.ask(effects);
    let held = KeyEvent::new_with_kind(YES, KeyModifiers::NONE, KeyEventKind::Repeat);
    assert_eq!(order(&terminal.press_as(held, 400)), None);
    let other = KeyEvent::new(YES, KeyModifiers::CONTROL);
    assert_eq!(order(&terminal.press_as(other, 400)), None);
    assert!(terminal.app.picker.as_ref().unwrap().put_away().asks());
}

#[test]
fn escape_and_n_say_no() {
    for code in [KeyCode::Esc, NO] {
        let mut terminal = Terminal::picker();
        let effects = terminal.press(END, 0);
        terminal.ask(effects);
        assert_eq!(order(&terminal.press(code, 400)), None);
        let picker = terminal.app.picker.as_ref().expect("the list stays open");
        assert!(!picker.put_away().asks());
        assert!(picker.notice().unwrap().starts_with("Not ended."));
    }
}

#[test]
fn a_question_that_does_not_fit_takes_a_no_only() {
    for mut terminal in [Terminal::fleet(), Terminal::picker()] {
        terminal.resize(60, 6);
        let effects = terminal.press(END, 0);
        terminal.ask(effects);
        assert_eq!(order(&terminal.press(YES, 400)), None);
        // The guard begins again once the whole question is there.
        terminal.resize(60, 24);
        assert_eq!(order(&terminal.press(YES, 100)), None);
        assert!(order(&terminal.press(YES, 400)).is_some());
    }
}

#[test]
fn letters_of_a_search_end_nothing() {
    let mut terminal = Terminal::picker();
    terminal.press(KeyCode::Char('/'), 0);
    for code in [END, KeyCode::Char('A'), KeyCode::Char('a'), YES] {
        assert_eq!(order(&terminal.press(code, 400)), None);
    }
    assert_eq!(terminal.app.picker.as_ref().unwrap().query(), "XAay");
}

#[test]
fn an_answer_after_the_list_closed_is_said_in_the_chat() {
    let mut terminal = Terminal::picker();
    let effects = terminal.press(END, 0);
    terminal.ask(effects);
    let effects = terminal.press(YES, 400);
    let (op, order) = order(&effects).expect("an order");
    let _ = update(
        &mut terminal.app,
        AppMessage::User(UserAction::Picker(PickerInput::Action(PickerAction::Close))),
    );
    assert!(terminal.app.picker.is_none());
    let done = talaria_app::app::PutAwayDone {
        op,
        order,
        outcome: Outcome::KeptOpen(Default::default()),
    };
    let effects = update(&mut terminal.app, AppMessage::PutAway(Box::new(done)));
    let said = effects.iter().any(|effect| {
        matches!(effect, AppEffect::CommitLines(lines)
            if lines.iter().any(|line| line.contains("Hermes keeps \"Fix the parser\" open")))
    });
    assert!(said, "{effects:?}");
}
