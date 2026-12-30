//! The page of group chats on a screen: its wishes, its keys and what of it is recorded.

use crossterm::event::Event;
use hermes_contract::schemas::{GroupsLogResult, GroupsStateResult};
use talaria_app::app::{AppEffect, Screen};
use talaria_core::rooms::{RoomList, RoomsEffect, RoomsInput, Sent};

use super::super::ScreenInput;
use super::*;

struct Terminal {
    app: AppState,
    screen: TuiScreen<Vec<u8>>,
    sent: tokio::sync::mpsc::UnboundedReceiver<ScreenInput>,
    /// The requests of the page.
    asked: Vec<RoomsEffect>,
    count: usize,
    /// What was sent into the room.
    said: Vec<String>,
    _home: tempfile::TempDir,
}

fn room() -> serde_json::Value {
    json!({"room_id": "r", "name": "canary-room", "authority_epoch": 1,
        "authority_gateway_id": "g", "created_at": 1.0, "revision": 1, "updated_at": 2.0,
        "members": [{"member_id": "m1", "profile": "ada", "handle": "ada"},
            {"member_id": "m2", "profile": "bob", "handle": "bob"}]})
}

impl Terminal {
    fn new(count: usize) -> Self {
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let (sender, sent) = tokio::sync::mpsc::unbounded_channel();
        screen.sender = sender;
        // A key of a test is a key and no part of a paste.
        screen.composer.set_bracketed_paste(true);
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
            said: Vec::new(),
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

    fn answer(&mut self, effect: &RoomsEffect) -> RoomsInput {
        match *effect {
            RoomsEffect::Send {
                serial, ref text, ..
            } => {
                self.said.push(text.clone());
                self.count += 1;
                let seq = self.count as u64;
                let result = Ok(Sent { seq });
                RoomsInput::Sent { serial, result }
            }
            RoomsEffect::Stop { serial, .. } => {
                let result = Ok(1);
                RoomsInput::Stopped { serial, result }
            }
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
                    "counts": {"running": 1}, "member_activity": [], "peer_routes": [], "pending_actions": [
                        {"kind": "approval", "member_id": "m1",
                            "approval": {"command": "canary-command"}}]});
                let context = json!({"routing": "everyone", "purpose": "", "notes": "",
                    "lead_member_id": ""});
                let value = json!({"room": room, "driver_status": driver, "context": context});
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
            RoomsEffect::Pause { .. } | RoomsEffect::Continue { .. } | RoomsEffect::Tell(_) => {
                panic!("nothing is lost here")
            }
        }
    }

    fn key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        let event = Event::Key(KeyEvent::new(code, modifiers));
        self.event(event, Instant::now());
    }

    fn event(&mut self, event: Event, now: Instant) {
        let input = ScreenInput::Terminal(event);
        let actions = self.screen.input(input, &self.app.view(), now);
        for action in actions {
            self.message(AppMessage::ForegroundKey(action));
        }
    }

    fn write(&mut self, text: &str) {
        for sign in text.chars() {
            self.press(KeyCode::Char(sign));
        }
    }

    fn in_room(count: usize) -> Self {
        let mut terminal = Self::new(count);
        terminal.message(AppMessage::User(UserAction::Submit("/rooms".into())));
        terminal.press(KeyCode::Enter);
        terminal
    }

    /// What stands in the box of the open room.
    fn box_text(&self) -> String {
        let page = self.app.view().rooms.unwrap();
        self.screen.rooms_sheet.draft(page).unwrap().to_owned()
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
    // Letters and pastes go into the box of the room, and never into the draft below.
    terminal.press(KeyCode::Char('x'));
    let paste = Event::Paste("pasted\ntwice".into());
    terminal.event(paste, Instant::now());
    assert_eq!(terminal.box_text(), "xpasted\ntwice");
    assert!(terminal.said.is_empty());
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
    // The draft is still there, and nothing has sent it.
    terminal.press(KeyCode::Enter);
    assert_eq!(terminal.box_text(), "xpasted\ntwice");
    assert!(terminal.said.is_empty());
    terminal.press(KeyCode::Enter);
    terminal.press(KeyCode::Enter);
    assert_eq!(
        terminal.said,
        ["xpasted\ntwice"],
        "once, whatever is pressed"
    );
    assert_eq!(terminal.box_text(), "");
    assert!(
        !terminal
            .screen
            .composer
            .history()
            .iter()
            .any(|text| text.contains("pasted"))
    );
    assert_eq!(terminal.screen.composer.text(), "my draft");
}

/// A terminal that does not mark a paste sends it as a fast row of keys.
#[test]
fn a_paste_as_keys_is_one_text_and_its_enter_sends_nothing() {
    use talaria_app::app::ComposerDeadline;
    let mut terminal = Terminal::in_room(3);
    terminal.screen.composer.set_bracketed_paste(false);
    terminal.screen.draw(&terminal.app.view());
    let mut now = Instant::now();
    for code in "one".chars().map(KeyCode::Char).chain([KeyCode::Enter]) {
        terminal.event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)), now);
        now += Duration::from_millis(1);
    }
    assert!(terminal.said.is_empty());
    let due = terminal
        .screen
        .next_tick()
        .expect("the text waits for its end");
    terminal.screen.tick(due);
    assert_eq!(terminal.box_text(), "one\n");
    let told = terminal.sent.try_recv().expect("the page is drawn again");
    assert!(matches!(told, ScreenInput::Rooms(RoomsInput::Typed)));
    assert!(terminal.said.is_empty());
}

#[test]
fn a_held_key_never_stops_the_members() {
    let mut terminal = Terminal::in_room(3);
    let start = Instant::now();
    let key = |code, modifiers| Event::Key(KeyEvent::new(code, modifiers));
    terminal.event(key(KeyCode::Char('x'), KeyModifiers::CONTROL), start);
    let is_asked = |terminal: &Terminal| {
        let page = terminal.app.view().rooms.unwrap();
        page.question().is_some()
    };
    assert!(is_asked(&terminal));
    let enter = || key(KeyCode::Enter, KeyModifiers::NONE);
    let mut at = start;
    for _ in 0..20 {
        at += Duration::from_millis(100);
        terminal.event(enter(), at);
    }
    let is_stop = |effect: &RoomsEffect| matches!(effect, RoomsEffect::Stop { .. });
    assert!(is_asked(&terminal) && !terminal.asked.iter().any(is_stop));
    terminal.event(enter(), at + Duration::from_secs(60));
    assert!(!is_asked(&terminal));
    assert_eq!(
        terminal
            .asked
            .iter()
            .filter(|effect| is_stop(effect))
            .count(),
        1
    );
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
        // The screen of a room is recorded as that of a conversation is, and a draft as a draft.
        assert!(!terminal.screen.flight.as_ref().unwrap().private_frame);
        assert!(!terminal.screen.flight.as_ref().unwrap().withheld_frame);
        terminal.write("canary-draft");
        terminal.event(Event::Paste("canary-paste".into()), Instant::now());
        if mode == flight_recorder::FlightMode::Full {
            assert!(terminal.screen.flight.as_ref().unwrap().withheld_frame);
        }
        terminal.press(KeyCode::Enter);
        assert_eq!(terminal.said, ["canary-draftcanary-paste"]);
        // A space in front keeps a message to a room out of a recording, as it does a prompt.
        assert!(!terminal.screen.flight.as_ref().unwrap().incognito);
        terminal.event(Event::Paste(" private".into()), Instant::now());
        terminal.screen.draw(&terminal.app.view());
        assert!(terminal.screen.flight.as_ref().unwrap().incognito);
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
