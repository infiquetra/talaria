//! The approval mode in the status line of the real program, when it changes outside this window
//! and when an administrator manages it.
#![cfg(unix)]

use crate::{
    mock_gateway::{Behavior, StandaloneGateway, recorded_resume_snapshot},
    support::{Launch, Terminal},
};
use serde_json::{Value, json};
use std::{
    fs,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(10);
const SESSION: &str = "local-5ee5a17000000000000000000000000000000000000000000000000000000000";
const OUTSIDE: &str = "Approvals were turned off for profile fixture outside this window.";
const PINNED: &str = "Hermes refused the change: approvals.mode is managed by your administrator.";

struct Window {
    _home: tempfile::TempDir,
    gateway: StandaloneGateway,
    terminal: Terminal,
}

/// The words of a text, wherever its lines are broken.
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Window {
    /// The program is open and idle at the mode `smart`.
    fn open(rows: u16, columns: u16) -> Self {
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        fs::create_dir(root.join(".talaria")).unwrap();
        fs::write(
            root.join(".talaria/config.toml"),
            "[fleet]\nenabled = false\n",
        )
        .unwrap();
        let gateway = StandaloneGateway::start(root);
        gateway.set_approvals_mode("smart");
        let mut snapshot = recorded_resume_snapshot();
        snapshot["session_id"] = json!(SESSION);
        snapshot["stored_session_id"] = json!(SESSION);
        snapshot["prompts"] = json!([]);
        snapshot["running"] = json!(false);
        gateway.set_resume_snapshot(snapshot);
        let terminal = Launch::new(root)
            .args(&["--resume", SESSION, "--profile", "fixture"])
            .env("NO_COLOR", "1")
            .size(rows, columns)
            .answer_queries()
            .spawn();
        let window = Self {
            _home: home,
            gateway,
            terminal,
        };
        window.shows("approvals: smart");
        window
    }

    fn wait(&self, what: &str, ready: impl Fn(&str) -> bool) {
        assert!(
            self.terminal
                .wait_screen(WAIT, |screen| ready(&words(screen))),
            "{what}:\n{}",
            self.terminal.screen_text()
        );
    }

    fn shows(&self, text: &str) {
        self.wait(text, |screen| screen.contains(text));
    }

    /// Somebody else sets the mode, and Hermes tells every open session.
    fn moves(&self, mode: &str) {
        self.gateway.set_approvals_mode(mode);
        let mut facts = recorded("facts");
        facts["approval_mode"] = json!(mode);
        self.sends(facts);
    }

    fn sends(&self, payload: Value) {
        let connection = self.gateway.requests("session.resume")[0].connection;
        let params = json!({"type": "session.info", "authority_epoch": 1,
            "timestamp": 1_798_497_270.0, "payload": payload});
        self.gateway
            .replay_in(SESSION, connection, &[json!({ "params": params })]);
    }

    /// How often the mode was asked for.
    fn reads(&self) -> usize {
        let reads = self.gateway.requests("config.get").into_iter();
        reads
            .filter(|read| read.params["key"] == "approvals.mode")
            .count()
    }

    fn told(&self, line: &str) -> usize {
        words(&self.terminal.history_and_screen().join("\n"))
            .matches(line)
            .count()
    }
}

fn recorded(kind: &str) -> Value {
    let recorded: Value = serde_json::from_str(include_str!(
        "../../../talaria-app/tests/data/session_info.json"
    ))
    .unwrap();
    recorded[kind].clone()
}

#[test]
fn a_change_outside_shows_without_a_key() {
    for (rows, columns) in [(30, 120), (30, 60)] {
        let window = Window::open(rows, columns);
        let before = window.reads();
        // While the read is on its way, neither the old nor the new mode stands there.
        window.gateway.hold("config.get");
        window.moves("off");
        window.wait("no mode", |screen| !screen.contains("approvals: "));
        assert_eq!(window.told(OUTSIDE), 0);
        window.gateway.release("config.get");
        window.shows("approvals: off");
        window.shows(OUTSIDE);
        assert_eq!(window.reads(), before + 1);

        // Hermes repeats the facts of a session often.
        for _ in 0..20 {
            window.moves("off");
            window.sends(recorded("queue"));
        }
        window.moves("manual");
        window.shows("approvals: manual");
        assert_eq!(window.reads(), before + 2);
        assert_eq!(window.told(OUTSIDE), 1);
        window.gateway.assert_no_violations();
    }
}

/// Hermes sends an event whatever it still has to answer on the same connection.
#[test]
fn a_change_shows_while_another_read_waits() {
    let mut window = Window::open(30, 120);
    window.gateway.hold("config.get");
    let before = window.gateway.requests("config.get").len();
    window.terminal.type_line("/verbose full");
    let asked = Instant::now();
    while window.gateway.requests("config.get").len() == before {
        assert!(asked.elapsed() < WAIT, "the display settings were not read");
        std::thread::sleep(Duration::from_millis(10));
    }
    window.moves("off");
    window.wait("no mode", |screen| !screen.contains("approvals: "));
    window.gateway.release("config.get");
    window.shows("approvals: off");
    window.shows(OUTSIDE);
}

#[test]
fn a_managed_mode_says_who_manages_it() {
    for (rows, columns) in [(30, 120), (30, 60)] {
        let mut window = Window::open(rows, columns);
        // It was pinned while Hermes ran: Hermes sends no event then.
        window.gateway.set_approvals_mode("off");
        let managed = Behavior::RefuseManaged {
            field: "approvals.mode".to_owned(),
        };
        window.gateway.queue_behavior("config.set", managed);
        window.terminal.type_line("/permissions manual");
        window.shows(PINNED);
        window.shows("approvals: off");
        assert_eq!(window.told(PINNED), 1);
    }
}
