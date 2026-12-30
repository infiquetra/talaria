//! The page of group chats on a screen: its wishes, its keys and what of it is recorded.

use crossterm::event::Event;
use hermes_contract::schemas::{GroupsLogResult, GroupsStateResult};
use talaria_app::app::{AppEffect, Screen};
use talaria_core::rooms::{RoomList, RoomsEffect, RoomsInput};

use super::super::ScreenInput;
use super::*;

struct Terminal {
    app: AppState,
    screen: TuiScreen<Vec<u8>>,
    sent: tokio::sync::mpsc::UnboundedReceiver<ScreenInput>,
    /// The requests of the page.
    asked: Vec<RoomsEffect>,
    count: usize,
    _home: tempfile::TempDir,
}

fn room() -> serde_json::Value {
    json!({"room_id": "r", "name": "canary-room", "authority_epoch": 1,
        "authority_gateway_id": "g", "created_at": 1.0, "revision": 1, "updated_at": 2.0,
        "members": [{"member_id": "m1", "profile": "ada"}]})
}

impl Terminal {
    fn new(count: usize) -> Self {
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let (sender, sent) = tokio::sync::mpsc::unbounded_channel();
        screen.sender = sender;
        let mut app = AppState::new("default");
        let connected = hermes_client::liveness::LinkState::Connected { generation: 1 };
        let link = hermes_client::liveness::LinkEvent::State(connected);
        let _ = update(&mut app, AppMessage::Link(link));
        Self {
            app,
            screen,
            sent,
            asked: Vec::new(),
            count,
            _home: home,
        }
    }

    fn message(&mut self, message: AppMessage) {
        let mut messages = vec![message];
        loop {
            while let Some(message) = messages.pop() {
                for effect in update(&mut self.app, message) {
                    if let AppEffect::Rooms(effect) = effect {
                        messages.push(AppMessage::Rooms(Box::new(self.answer(&effect))));
                        self.asked.push(effect);
                    }
                }
            }
            self.screen.draw(&self.app.view());
            self.screen.flight_after_draw(&self.app.view());
            while let Ok(input) = self.sent.try_recv() {
                let actions = self.screen.input(input, &self.app.view(), Instant::now());
                messages.extend(actions.into_iter().map(AppMessage::User));
            }
            if messages.is_empty() {
                break;
            }
        }
    }

    fn answer(&self, effect: &RoomsEffect) -> RoomsInput {
        match *effect {
            RoomsEffect::List { serial } => {
                let mut list = RoomList::default();
                list.add("two", &[serde_json::from_value(room()).unwrap()]);
                let result = Ok(list);
                RoomsInput::Listed { serial, result }
            }
            RoomsEffect::State { serial, .. } => {
                let mut room = room();
                room["latest_seq"] = json!(self.count);
                let driver = json!({"running": true, "working": false, "blocked": false,
                    "counts": {}, "member_activity": [], "peer_routes": [], "pending_actions": [
                        {"kind": "approval", "member_id": "m1",
                            "approval": {"command": "canary-command"}}]});
                let value = json!({"room": room, "driver_status": driver});
                let state: GroupsStateResult = serde_json::from_value(value).unwrap();
                let result = Ok(Box::new(state));
                RoomsInput::State { serial, result }
            }
            RoomsEffect::Log {
                serial,
                since,
                limit,
                ..
            } => {
                let end = (since + limit).min(self.count as u64);
                let event = |seq: u64| {
                    json!({"room_id": "r", "seq": seq, "event_id": format!("e{seq}"),
                        "kind": "message.user", "actor": {"kind": "user", "id": "desktop"},
                        "payload": {"text": format!("canary-text {seq}")}, "created_at": 1.0})
                };
                let events: Vec<_> = (since + 1..=end).map(event).collect();
                let page: GroupsLogResult = serde_json::from_value(json!({"events": events,
                    "cursor": end, "latest_seq": self.count, "has_more": end < self.count as u64,
                    "authority": {"epoch": 1, "gateway_id": "g"}}))
                .unwrap();
                let result = Ok(Box::new(page));
                RoomsInput::Log { serial, result }
            }
            RoomsEffect::Pause { .. } => panic!("nothing is lost here"),
        }
    }

    fn key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        let event = Event::Key(KeyEvent::new(code, modifiers));
        let input = ScreenInput::Terminal(event);
        let actions = self.screen.input(input, &self.app.view(), Instant::now());
        for action in actions {
            self.message(AppMessage::ForegroundKey(action));
        }
    }

    fn press(&mut self, code: KeyCode) {
        self.key(code, KeyModifiers::NONE);
    }
}

#[test]
fn the_page_reads_the_marks_and_the_older_messages_that_the_screen_needs() {
    let mut terminal = Terminal::new(250);
    let open = AppMessage::User(UserAction::Submit("/rooms".into()));
    terminal.message(open);
    let page = terminal.app.view().rooms.unwrap();
    let mark = page.index().rows()[0]
        .mark()
        .expect("the row was on the screen");
    assert_eq!(mark.text, "ada needs your approval");
    assert_eq!(terminal.asked.len(), 2);

    terminal.screen.load_draft("my draft");
    terminal.press(KeyCode::Enter);
    let first = |terminal: &Terminal| {
        let page = terminal.app.view().rooms.unwrap();
        page.room().unwrap().log().entries()[0].seq
    };
    assert_eq!(first(&terminal), 151);
    for _ in 0..2_000 {
        if first(&terminal) == 1 {
            break;
        }
        terminal.press(KeyCode::PageUp);
    }
    assert_eq!(first(&terminal), 1);
    // Letters and pastes go nowhere, and least of all into the draft below.
    terminal.press(KeyCode::Char('x'));
    let paste = ScreenInput::Terminal(Event::Paste("pasted".into()));
    let actions = terminal
        .screen
        .input(paste, &terminal.app.view(), Instant::now());
    assert!(actions.is_empty());
    assert_eq!(terminal.screen.composer.text(), "my draft");

    terminal.press(KeyCode::F(2));
    assert!(terminal.app.view().rooms.unwrap().details().is_some());
    terminal.press(KeyCode::Esc);
    terminal.press(KeyCode::Esc);
    assert!(terminal.app.view().rooms.unwrap().room().is_none());
    terminal.press(KeyCode::Esc);
    assert!(terminal.app.view().rooms.is_none());
    terminal.screen.draw(&terminal.app.view());

    // It opens anew, and the marks are read again.
    terminal.asked.clear();
    terminal.message(AppMessage::User(UserAction::Submit("/rooms".into())));
    assert_eq!(terminal.asked.len(), 2);
}

#[test]
fn a_recording_without_contents_has_nothing_of_a_room() {
    for mode in [
        flight_recorder::FlightMode::Metadata,
        flight_recorder::FlightMode::Full,
    ] {
        let folder = tempfile::tempdir().unwrap();
        let writer = std::sync::Arc::new(flight_recorder::FlightWriter::open(
            folder.path(),
            flight_recorder::FlightConfig {
                app_name: "talaria".into(),
                app_version: "0.0.0-test".into(),
                command: "test".into(),
                mode,
                cast: mode == flight_recorder::FlightMode::Full,
                ..Default::default()
            },
        ));
        let mut terminal = Terminal::new(3);
        let settings = talaria_app::config::FlightSettings::default();
        let flight = super::super::ScreenFlight::new(writer.clone(), &settings);
        terminal.screen.flight = Some(flight);
        terminal.message(AppMessage::User(UserAction::Submit("/rooms".into())));
        terminal.press(KeyCode::Enter);
        let page = terminal.app.view().rooms.unwrap();
        assert_eq!(page.room().unwrap().log().entries().len(), 3);
        // The screen of a room is recorded as that of a conversation is.
        assert!(!terminal.screen.flight.as_ref().unwrap().private_frame);
        assert_eq!(terminal.screen.flight_overlay(), "rooms");
        terminal.screen.flight = None;
        let writer = std::sync::Arc::try_unwrap(writer).ok().unwrap();
        writer.finish(0).unwrap();
        let (dir, manifest) = flight_recorder::query::select(folder.path(), None).unwrap();
        let recording = flight_recorder::query::Recording::open(dir, manifest).unwrap();
        let events = std::fs::read_to_string(recording.dir.join("events.jsonl")).unwrap();
        assert!(!events.contains("canary"), "{mode:?}");
        let cast = std::fs::read_to_string(recording.dir.join("terminal.cast"));
        assert!(
            mode == flight_recorder::FlightMode::Full || cast.is_err(),
            "no screen without contents"
        );
    }
}
