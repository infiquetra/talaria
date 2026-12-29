//! The approval mode of the status line follows a change that was made outside this window. The
//! events are the ones that Hermes v1.1.1 sends.

use hermes_client::liveness::{LinkEvent, LinkState};
use hermes_client::{Generation, Inbound, InboundEvent};
use hermes_contract::events::EventFrame;
use serde_json::{Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
use talaria_app::sessions::OpenedSession;
use talaria_core::commands::CommandOutcome;
use talaria_core::permissions::{
    ApprovalMode::{self, Manual, Off, Smart},
    CallFailure, PermissionsEffect, PermissionsInput,
};

const FRONT: &str = "local-session-1";
const BEHIND: &str = "local-session-2";
const OUTSIDE: &str = "Approvals were turned off for profile fixture outside this window.";

struct Window {
    state: AppState,
    seq: u64,
    /// The reads of the mode and of the bypass on their way.
    reads: Vec<u64>,
    bypass_reads: Vec<(String, u64)>,
    /// A write of the mode on its way.
    write: Option<u64>,
    lines: Vec<String>,
    /// How often the whole message asked for a drawing.
    redraws: usize,
}

impl Window {
    fn open(mode: ApprovalMode) -> Self {
        let mut state = AppState::new("fixture");
        state.profile = "fixture".to_owned();
        let mut window = Self {
            state,
            seq: 10,
            reads: Vec::new(),
            bypass_reads: Vec::new(),
            write: None,
            lines: Vec::new(),
            redraws: 0,
        };
        window.opens(FRONT, mode);
        window
    }

    fn opens(&mut self, session: &str, mode: ApprovalMode) {
        let mut snapshot: Value =
            serde_json::from_str(include_str!("../data/open_approval.json")).unwrap();
        snapshot["session_id"] = json!(session);
        snapshot["stored_session_id"] = json!(format!("stored-{session}"));
        let opened = OpenedSession::from_snapshot(serde_json::from_value(snapshot).unwrap());
        self.reads.clear();
        self.feed(AppMessage::Opened {
            opened,
            notice: None,
        });
        self.confirm(Ok(mode));
        self.confirm_bypass();
        self.lines.clear();
    }

    fn feed(&mut self, message: AppMessage) {
        self.redraws = 0;
        for effect in update(&mut self.state, message) {
            match effect {
                AppEffect::Permissions(PermissionsEffect::ReadProfileMode { generation }) => {
                    self.reads.push(generation);
                }
                AppEffect::Permissions(PermissionsEffect::ReadSessionOff {
                    session_id,
                    generation,
                }) => self.bypass_reads.push((session_id, generation)),
                AppEffect::Permissions(PermissionsEffect::SetProfileMode {
                    generation, ..
                }) => self.write = Some(generation),
                AppEffect::CommitLines(lines) | AppEffect::CommitUnrecordedLines(lines) => {
                    self.lines.extend(lines);
                }
                AppEffect::Redraw => self.redraws += 1,
                _ => {}
            }
        }
        assert!(self.reads.len() <= 1, "one read at a time");
    }

    fn event_on(&mut self, connection: u64, session: &str, payload: Value) {
        self.seq += 1;
        let raw = json!({"type": "session.info", "session_id": session, "seq": self.seq,
            "replay_epoch": "epoch-1", "authority_epoch": 1, "execution_generation": 1,
            "admission_id": "admission-1", "payload": payload});
        self.feed(AppMessage::Link(LinkEvent::Inbound {
            item: Inbound::Event(InboundEvent {
                generation: Generation(connection),
                frame: EventFrame::from_params(&raw).unwrap(),
                raw,
            }),
            replayed: false,
        }));
    }

    fn event(&mut self, session: &str, mode: &str) {
        self.event_on(1, session, facts(mode));
    }

    fn confirm(&mut self, result: Result<ApprovalMode, CallFailure>) {
        assert_eq!(self.reads.len(), 1, "a read of the mode is on its way");
        let generation = self.reads.remove(0);
        self.feed(AppMessage::Permissions(PermissionsInput::ProfileModeRead {
            generation,
            result,
        }));
    }

    fn confirm_bypass(&mut self) {
        let (session_id, generation) = self.bypass_reads.remove(0);
        self.feed(AppMessage::Permissions(PermissionsInput::SessionOffRead {
            session_id,
            generation,
            result: Ok(false),
        }));
    }

    fn types(&mut self, text: &str) {
        self.feed(AppMessage::User(UserAction::Submit(text.to_owned())));
    }

    fn shown(&self) -> String {
        let segment = self.state.view().approvals;
        segment.map(|segment| segment.text).unwrap_or_default()
    }

    /// The lines about approvals since the last look.
    fn told(&mut self) -> Vec<String> {
        let lines = std::mem::take(&mut self.lines).into_iter();
        let lines = lines.filter(|line| line.to_lowercase().contains("approvals"));
        lines
            .map(|line| line.trim_start_matches("\u{b7} ").to_owned())
            .collect()
    }

    fn log(&mut self) -> String {
        self.lines.clear();
        self.types("/permissions log");
        std::mem::take(&mut self.lines).join("\n")
    }
}

/// The event with the facts of a session, at this mode.
fn facts(mode: &str) -> Value {
    let mut facts = recorded("facts");
    facts["approval_mode"] = json!(mode);
    facts
}

fn recorded(kind: &str) -> Value {
    let recorded: Value = serde_json::from_str(include_str!("../data/session_info.json")).unwrap();
    recorded[kind].clone()
}

#[test]
fn a_change_outside_is_read_before_it_is_shown() {
    let mut window = Window::open(Smart);
    assert_eq!(window.shown(), "approvals: smart");
    window.event(FRONT, "off");
    assert_eq!(window.shown(), "", "the old mode is not true any more");
    assert_eq!(window.told(), [""; 0]);
    window.confirm(Ok(Off));
    assert_eq!(window.shown(), "approvals: off");
    assert_eq!(window.told(), [OUTSIDE]);
    let log = window.log();
    let outside = "Mode changed outside this window: profile approvals off";
    assert_eq!(log.matches(outside).count(), 1, "{log}");

    window.event(FRONT, "manual");
    window.confirm(Ok(Manual));
    assert_eq!(window.shown(), "approvals: manual");
    assert_eq!(window.told(), [""; 0], "only the segment says it");
    let log = window.log();
    assert_eq!(log.matches("outside this window").count(), 2, "{log}");
    // The card of the session waits for its answer all the time.
    let opened = window.state.opened.as_ref().unwrap();
    assert_eq!(opened.state.open_prompts().count(), 1);
}

#[test]
fn an_event_without_news_does_nothing() {
    let mut window = Window::open(Smart);
    let mut unknown = facts("smart");
    unknown["approval_mode"] = json!("strict");
    let mut yolo = facts("smart");
    yolo["yolo"] = json!(true);
    for payload in [facts("smart"), recorded("queue"), unknown, yolo] {
        window.event_on(1, FRONT, payload);
        assert_eq!(window.shown(), "approvals: smart");
        assert!(window.reads.is_empty() && window.bypass_reads.is_empty());
        assert_eq!(window.told(), [""; 0]);
    }
    // A session that nobody opened here, whatever its profile is.
    window.event("local-session-9", "off");
    // An event that came before the one seen last.
    window.seq = 1;
    window.event(FRONT, "off");
    assert_eq!(window.shown(), "approvals: smart");
    assert!(window.reads.is_empty());
}

#[test]
fn an_event_of_an_old_connection_does_not_count() {
    let mut window = Window::open(Smart);
    window.feed(AppMessage::Link(LinkEvent::State(LinkState::Connected {
        generation: 2,
    })));
    window.confirm(Ok(Smart));
    window.confirm_bypass();
    window.event_on(1, FRONT, facts("off"));
    assert_eq!(window.shown(), "approvals: smart");
    assert!(window.reads.is_empty());
    window.event_on(2, FRONT, facts("off"));
    assert_eq!(window.shown(), "");
    window.confirm(Ok(Off));
    assert_eq!(window.told(), [OUTSIDE]);
}

#[test]
fn every_session_of_the_profile_shows_the_new_mode() {
    let mut window = Window::open(Smart);
    window.opens(BEHIND, Smart);
    window.opens(FRONT, Smart);
    // Hermes tells each session of the profile. The first event is the news.
    window.event(BEHIND, "smart");
    assert_eq!((window.reads.len(), window.redraws), (0, 0));
    window.event(BEHIND, "off");
    assert_eq!(
        window.redraws, 1,
        "the line of the session in front changes"
    );
    assert_eq!(window.shown(), "");
    window.event(FRONT, "off");
    window.confirm(Ok(Off));
    assert_eq!(window.shown(), "approvals: off");
    assert_eq!(window.told(), [OUTSIDE], "once for all sessions");
    window.opens(BEHIND, Off);
    assert_eq!(window.shown(), "approvals: off");
    let log = window.log();
    assert_eq!(log.matches("outside this window").count(), 1, "{log}");
}

#[test]
fn an_own_change_gives_one_line() {
    for is_event_first in [true, false] {
        let mut window = Window::open(Smart);
        window.event(FRONT, "smart");
        window.types("/permissions off");
        window.types("/permissions off");
        window.lines.clear();
        if is_event_first {
            window.event(FRONT, "off");
            assert_eq!(window.shown(), "");
        }
        let generation = window.write.take().unwrap();
        window.feed(AppMessage::Permissions(PermissionsInput::ProfileModeSet {
            generation,
            sent: Off,
            result: Ok(Off),
        }));
        if !is_event_first {
            window.event(FRONT, "off");
        }
        assert_eq!(window.shown(), "approvals: off");
        assert_eq!(
            window.told(),
            ["Approvals for every session of profile fixture: off."]
        );
        assert!(window.reads.is_empty());
        assert!(!window.log().contains("outside"));
    }
}

#[test]
fn a_change_with_the_command_of_hermes_is_an_own_one() {
    let mut window = Window::open(Smart);
    window.event(FRONT, "smart");
    window.types("/approvals off");
    window.lines.clear();
    // The change watcher of Hermes can be faster than the answer to the command.
    window.event(FRONT, "off");
    window.confirm(Ok(Off));
    window.feed(AppMessage::CommandDone {
        typed: "/approvals off".to_owned(),
        outcome: CommandOutcome::Output {
            line: "/approvals off".to_owned(),
            text: "Approval mode: off (persistent profile setting).".to_owned(),
        },
    });
    window.confirm(Ok(Off));
    window.confirm_bypass();
    assert_eq!(window.shown(), "approvals: off");
    assert!(!window.told().iter().any(|line| line == OUTSIDE));

    // One that did not run explains nothing later.
    window.event(FRONT, "manual");
    window.confirm(Ok(Manual));
    window.types("/approvals off");
    window.feed(AppMessage::CommandDone {
        typed: "/approvals off".to_owned(),
        outcome: CommandOutcome::Refused {
            name: "approvals".to_owned(),
            message: "Not now.".to_owned(),
            dim: false,
        },
    });
    window.confirm(Ok(Manual));
    window.lines.clear();
    window.event(FRONT, "off");
    window.confirm(Ok(Off));
    assert_eq!(window.told(), [OUTSIDE]);
}
