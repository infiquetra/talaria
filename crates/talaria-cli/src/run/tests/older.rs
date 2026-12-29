//! Going up at the top of the transcript asks Hermes for older history, by key and by wheel.

use crossterm::event::{Event, MouseEvent, MouseEventKind};
use talaria_app::app::{AppEffect, Screen};
use talaria_app::sessions::OpenedSession;

use super::super::ScreenInput;
use super::*;

struct Terminal {
    app: AppState,
    screen: TuiScreen<Vec<u8>>,
    sent: tokio::sync::mpsc::UnboundedReceiver<ScreenInput>,
    _home: tempfile::TempDir,
}

impl Terminal {
    /// The transcript of a session of which Hermes left the beginning out.
    fn open() -> Self {
        let mut snapshot: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../talaria-app/tests/data/running_turn.json"
        ))
        .unwrap();
        let row = |n: i64| json!({"role": "user", "text": format!("prompt {n}"), "timestamp": n});
        snapshot["running"] = json!(false);
        snapshot["messages"] = (1_792_700_000..1_792_700_040).map(row).collect();
        snapshot["display_messages"] = snapshot["messages"].clone();
        snapshot["messages"][0]["archived_truncated"] = json!(true);
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let (sender, sent) = tokio::sync::mpsc::unbounded_channel();
        screen.sender = sender;
        let mut app = AppState::new("default");
        app.layout.mouse = true;
        let opened = AppMessage::Opened {
            opened: OpenedSession::from_snapshot(serde_json::from_value(snapshot).unwrap()),
            notice: None,
        };
        let _ = update(&mut app, opened);
        let mut terminal = Self {
            app,
            screen,
            sent,
            _home: home,
        };
        terminal.input(Event::Key(KeyEvent::new(
            KeyCode::Char('o'),
            KeyModifiers::CONTROL,
        )));
        assert!(terminal.app.pager_open);
        terminal
    }

    /// Put one input in, and whatever the screen sends on. Returns whether Hermes is asked.
    fn input(&mut self, event: Event) -> bool {
        let mut inputs = vec![ScreenInput::Terminal(event)];
        let mut is_asked = false;
        while let Some(input) = inputs.pop() {
            let actions = self.screen.input(input, &self.app.view(), Instant::now());
            for action in actions {
                for effect in update(&mut self.app, AppMessage::User(action)) {
                    match effect {
                        AppEffect::Transcript(action) => self.screen.transcript(action),
                        AppEffect::Older(_) => is_asked = true,
                        _ => {}
                    }
                }
            }
            self.screen.draw(&self.app.view());
            while let Ok(input) = self.sent.try_recv() {
                inputs.push(input);
            }
        }
        is_asked
    }

    /// How often it was put in until Hermes was asked.
    fn until_asked(&mut self, event: &Event) -> usize {
        (1..500)
            .find(|_| self.input(event.clone()))
            .unwrap_or_else(|| {
                let older = self.app.view().older;
                let can_load = older.map(talaria_core::session::OlderHistory::can_load);
                let is_open = self.screen.transcript.is_some();
                panic!("the top asks for nothing: {event:?} {can_load:?} {is_open}")
            })
    }
}

#[test]
fn going_up_at_the_top_asks_once_by_key_and_by_wheel() {
    let key = |code| Event::Key(KeyEvent::from(code));
    let wheel = Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollUp,
        column: 1,
        row: 5,
        modifiers: KeyModifiers::NONE,
    });
    for (event, least) in [
        (key(KeyCode::Up), 20),
        (key(KeyCode::PageUp), 2),
        (key(KeyCode::Home), 2),
        (wheel, 5),
    ] {
        let mut terminal = Terminal::open();
        assert!(terminal.until_asked(&event) >= least, "{event:?}");
        for _ in 0..3 {
            assert!(!terminal.input(event.clone()), "one request at a time");
        }
    }
}
