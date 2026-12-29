//! The profile's approval mode when it changes outside this window, and why a change is refused.

use std::time::Instant;

use talaria_core::permissions::{
    ApprovalMode::{self, Manual, Off, Smart},
    CallFailure, HermesCommandResult, PermissionsCommand, PermissionsEffect, PermissionsInput,
    PermissionsState, Reading,
};
use talaria_core::session::{NoticeKind, SessionId, SessionState};

const S1: &str = "s-1";
const OUTSIDE: &str = "Approvals were turned off for profile fixture outside this window.";
const PINNED: &str = "Hermes refused the change: approvals.mode is managed by your administrator.";

/// A session in front of a reducer, and what the reducer did last.
struct Window {
    state: PermissionsState,
    reads: Vec<u64>,
    bypass_reads: Vec<u64>,
    writes: Vec<u64>,
    /// The mode of the last write.
    asked: ApprovalMode,
    lines: Vec<(NoticeKind, String)>,
    redraws: usize,
}

impl Window {
    /// The session is open, and Hermes confirmed this mode and no bypass.
    fn open(mode: ApprovalMode) -> Self {
        let mut window = Self {
            state: PermissionsState::new("fixture".to_owned()),
            reads: Vec::new(),
            bypass_reads: Vec::new(),
            writes: Vec::new(),
            asked: mode,
            lines: Vec::new(),
            redraws: 0,
        };
        window.feed(PermissionsInput::SessionOpened {
            session_id: S1.to_owned(),
        });
        window.confirm(Ok(mode));
        window.confirm_bypass(false);
        window.is_quiet("after opening");
        window
    }

    fn feed(&mut self, input: PermissionsInput) {
        for effect in self.state.update(input, Some("Shift+Tab")) {
            match effect {
                PermissionsEffect::ReadProfileMode { generation } => self.reads.push(generation),
                PermissionsEffect::ReadSessionOff { generation, .. } => {
                    self.bypass_reads.push(generation);
                }
                PermissionsEffect::SetProfileMode { generation, mode } => {
                    self.asked = mode;
                    self.writes.push(generation);
                }
                PermissionsEffect::SetSessionOff { generation, .. } => self.writes.push(generation),
                PermissionsEffect::Notice { kind, text } => self.lines.push((kind, text)),
                PermissionsEffect::Redraw => self.redraws += 1,
                other => panic!("nobody asked for {other:?}"),
            }
        }
        assert!(self.reads.len() <= 1, "one read at a time");
    }

    fn event(&mut self, mode: ApprovalMode) {
        self.feed(PermissionsInput::ModeAnnounced { mode });
    }

    /// The answer to the one read on its way.
    fn confirm(&mut self, result: Result<ApprovalMode, CallFailure>) {
        assert_eq!(self.reads.len(), 1, "a read of the mode is on its way");
        let generation = self.reads.remove(0);
        self.feed(PermissionsInput::ProfileModeRead { generation, result });
    }

    fn confirm_bypass(&mut self, off: bool) {
        let generation = self.bypass_reads.remove(0);
        self.feed(PermissionsInput::SessionOffRead {
            session_id: S1.to_owned(),
            generation,
            result: Ok(off),
        });
    }

    fn command(&mut self, mode: ApprovalMode) {
        // `off` is asked for twice.
        for _ in 0..if mode == Off { 2 } else { 1 } {
            self.feed(PermissionsInput::Command {
                command: PermissionsCommand::Profile(mode),
                now: Instant::now(),
            });
        }
        if mode == Off {
            self.lines.remove(0);
        }
    }

    fn written(&mut self, result: Result<ApprovalMode, CallFailure>) {
        let generation = self.writes.remove(0);
        self.feed(PermissionsInput::ProfileModeSet {
            generation,
            sent: self.asked,
            result,
        });
    }

    fn turn_ends(&mut self) {
        self.feed(PermissionsInput::TurnCompleted {
            session_id: S1.to_owned(),
        });
    }

    fn shown(&self) -> String {
        self.state.segment().map(|s| s.text).unwrap_or_default()
    }

    /// The lines since the last look.
    fn told(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines)
            .into_iter()
            .map(|(_, text)| text)
            .collect()
    }

    fn is_quiet(&mut self, when: &str) {
        assert_eq!(self.told(), [""; 0], "{when}");
        assert!(
            self.reads.is_empty() && self.bypass_reads.is_empty(),
            "{when}"
        );
        self.redraws = 0;
    }
}

fn pinned(field: Option<&str>, detail: &str) -> CallFailure {
    CallFailure::RefusedBecause {
        field: field.map(str::to_owned),
        detail: detail.to_owned(),
    }
}

#[test]
fn a_mode_of_an_event_is_read_and_not_shown_before() {
    let mut window = Window::open(Smart);
    window.event(Off);
    assert_eq!(window.reads.len(), 1);
    assert_eq!(
        window.shown(),
        "",
        "neither the old mode nor the word of the event"
    );
    assert_eq!(*window.state.profile(), Reading::Pending);
    assert_eq!(window.redraws, 1);
    assert_eq!(window.lines, [], "nothing is confirmed yet");
    window.confirm(Ok(Off));
    assert_eq!(window.shown(), "approvals: off");
    assert_eq!(window.lines, [(NoticeKind::Warning, OUTSIDE.to_owned())]);
    assert!(window.state.is_changed_elsewhere());

    // Back on is no line.
    window.lines.clear();
    window.event(Manual);
    window.confirm(Ok(Manual));
    assert_eq!(window.shown(), "approvals: manual");
    window.is_quiet("after manual");

    // The bypass of the session is another value, and nothing asks for it.
    window.feed(PermissionsInput::Command {
        command: PermissionsCommand::SessionOff,
        now: Instant::now(),
    });
    let generation = window.writes.remove(0);
    window.feed(PermissionsInput::SessionOffSet {
        session_id: S1.to_owned(),
        generation,
        sent: true,
        result: Ok(true),
    });
    window.lines.clear();
    window.event(Smart);
    assert_eq!(window.shown(), "approvals: off (this session)");
    window.confirm(Ok(Smart));
    assert_eq!(window.shown(), "approvals: off (this session)");
    window.is_quiet("the bypass stays");
}

#[test]
fn an_event_without_a_change_asks_for_nothing() {
    let mut window = Window::open(Smart);
    for _ in 0..100 {
        window.event(Smart);
    }
    assert_eq!(window.redraws, 0);
    window.is_quiet("the same mode");
    window.event(Manual);
    window.redraws = 0;
    for _ in 0..100 {
        window.event(Manual);
    }
    assert_eq!((window.reads.len(), window.redraws), (1, 0));
    window.confirm(Ok(Manual));
    window.is_quiet("one read for all of them");

    // A mode that can't be read is asked for again by another mode, not by each event.
    window.event(Off);
    window.confirm(Err(CallFailure::Unknown));
    assert_eq!(window.shown(), "approvals: unknown");
    assert_eq!(window.told().len(), 1);
    window.event(Off);
    window.is_quiet("the read for it failed");
    window.event(Smart);
    window.confirm(Ok(Smart));
    assert_eq!(window.shown(), "approvals: smart");
    window.is_quiet("smart");
}

#[test]
fn several_changes_end_with_the_last_one() {
    let mut window = Window::open(Smart);
    window.event(Off);
    window.event(Manual);
    window.event(Smart);
    // Asked before the last events: neither its value nor its failure counts.
    window.confirm(Ok(Off));
    assert_eq!(window.shown(), "");
    window.event(Off);
    window.confirm(Err(CallFailure::Unknown));
    assert_eq!(window.shown(), "");
    window.event(Smart);
    window.confirm(Ok(Off));
    window.confirm(Ok(Smart));
    assert_eq!(window.shown(), "approvals: smart");
    window.is_quiet("it was off for a moment only");
}

#[test]
fn an_answer_asked_for_before_the_event_does_not_count() {
    // The end of a turn asks for both values, and then the event comes.
    let mut window = Window::open(Smart);
    window.turn_ends();
    window.event(Off);
    assert_eq!(window.shown(), "");
    window.confirm(Ok(Smart));
    assert_eq!(window.shown(), "", "smart was asked for before the event");
    // The next read does not wait for the bypass.
    window.confirm(Ok(Off));
    assert_eq!(window.told(), [OUTSIDE]);
    window.confirm_bypass(false);
    window.is_quiet("after the bypass");

    // The event comes while the first value of a session is asked for.
    window.feed(PermissionsInput::SessionOpened {
        session_id: S1.to_owned(),
    });
    window.event(Manual);
    window.confirm(Ok(Off));
    assert_eq!(window.shown(), "");
    window.confirm(Ok(Manual));
    window.confirm_bypass(false);
    assert_eq!(window.shown(), "approvals: manual");
    window.is_quiet("after opening again");

    // A read that is newer than the change comes before its event: still one line.
    window.event(Manual);
    window.turn_ends();
    window.confirm(Ok(Off));
    window.confirm_bypass(false);
    window.event(Off);
    assert_eq!(window.told(), [OUTSIDE]);
    window.is_quiet("the event brings nothing new");
}

#[test]
fn an_own_change_is_told_once_in_either_order() {
    for is_event_first in [true, false] {
        let mut window = Window::open(Smart);
        window.event(Smart);
        window.command(Off);
        if is_event_first {
            window.event(Off);
            assert_eq!(window.shown(), "");
            assert_eq!(window.lines, [], "the answer is on its way");
        }
        window.written(Ok(Off));
        if !is_event_first {
            window.event(Off);
        }
        assert_eq!(window.shown(), "approvals: off");
        assert_eq!(
            window.told(),
            ["Approvals for every session of profile fixture: off."]
        );
        assert!(!window.state.is_changed_elsewhere());
        window.is_quiet("one line and no read");
    }
}

#[test]
fn a_change_elsewhere_beside_an_own_one_is_not_lost() {
    let mut window = Window::open(Smart);
    window.command(Manual);
    window.event(Off);
    window.written(Ok(Manual));
    assert_eq!(
        window.shown(),
        "",
        "which of both was the last is not known"
    );
    window.confirm(Ok(Off));
    assert_eq!(
        window.told(),
        [
            "Approvals for every session of profile fixture: manual.",
            OUTSIDE
        ]
    );

    // A reading that an own change held back is made up afterwards.
    window.command(Smart);
    window.turn_ends();
    assert!(window.reads.is_empty());
    window.confirm_bypass(false);
    window.written(Ok(Smart));
    assert_eq!(window.shown(), "approvals: smart");
    window.confirm(Ok(Smart));
    window.lines.clear();
    window.is_quiet("made up");

    // So is one whose answer a refused change made worthless.
    window.turn_ends();
    window.reads.clear();
    window.command(Manual);
    window.written(Err(CallFailure::Refused {
        reason: "storage_unavailable".to_owned(),
        rpc_code: 4001,
        message: String::new(),
    }));
    window.confirm(Ok(Smart));
}

#[test]
fn an_unanswered_own_change_is_still_an_own_one() {
    let mut window = Window::open(Smart);
    window.event(Smart);
    window.command(Off);
    window.written(Err(CallFailure::Unknown));
    window.confirm(Ok(Off));
    assert!(!window.lines.iter().any(|(_, text)| text == OUTSIDE));

    let mut window = Window::open(Smart);
    window.event(Smart);
    window.command(Off);
    window.state.retire_connection();
    window.feed(PermissionsInput::ConnectionOpened);
    window.confirm(Ok(Off));
    assert_eq!(window.told(), [""; 0]);
    // It is used up: the next change is another one's.
    window.confirm_bypass(false);
    for mode in [Manual, Off] {
        window.event(mode);
        window.confirm(Ok(mode));
    }
    assert_eq!(window.told(), [OUTSIDE]);
}

#[test]
fn a_change_with_approvals_or_the_settings_is_an_own_one() {
    let mut window = Window::open(Smart);
    window.feed(PermissionsInput::ModeAnswered);
    window.is_quiet("nothing was asked");
    window.feed(PermissionsInput::ModeAsked { mode: Off });
    window.event(Off);
    window.confirm(Ok(Off));
    window.feed(PermissionsInput::HermesCommandFinished {
        session_id: S1.to_owned(),
        name: "approvals".to_owned(),
        result: HermesCommandResult::Ran,
    });
    window.confirm(Ok(Off));
    window.confirm_bypass(false);
    assert!(!window.state.is_changed_elsewhere());
    window.is_quiet("Hermes's own command says it");

    // The settings: their answer comes first.
    window.feed(PermissionsInput::ModeAsked { mode: Manual });
    window.feed(PermissionsInput::ModeAnswered);
    window.confirm(Ok(Manual));
    window.event(Manual);
    assert!(!window.state.is_changed_elsewhere());
    window.is_quiet("saved in the settings");

    // One that was refused explains nothing later.
    window.feed(PermissionsInput::ModeAsked { mode: Off });
    window.feed(PermissionsInput::ModeAnswered);
    window.confirm(Ok(Manual));
    window.event(Off);
    window.confirm(Ok(Off));
    assert_eq!(window.told(), [OUTSIDE]);
}

#[test]
fn a_gateway_without_the_mode_in_its_events_stays_silent() {
    let mut window = Window::open(Smart);
    window.turn_ends();
    window.confirm(Ok(Off));
    window.confirm_bypass(false);
    assert_eq!(window.shown(), "approvals: off");
    window.is_quiet("an older gateway");
    // The first event that names it: the gateway was not an older one.
    window.event(Off);
    window.event(Off);
    assert_eq!(window.told(), [OUTSIDE]);
    window.is_quiet("told once");

    // Changed while the connection was away.
    window.event(Smart);
    window.confirm(Ok(Smart));
    window.state.retire_connection();
    window.feed(PermissionsInput::ConnectionOpened);
    window.confirm(Ok(Off));
    window.confirm_bypass(false);
    assert_eq!(window.told(), [OUTSIDE]);
}

#[test]
fn a_mode_that_may_be_in_a_lost_event_is_read_and_told() {
    let mut window = Window::open(Smart);
    window.feed(PermissionsInput::EventsLost);
    assert_eq!(*window.state.profile(), Reading::Pending);
    window.confirm(Ok(Smart));
    assert_eq!(*window.state.profile(), Reading::Known(Smart));
    window.is_quiet("nothing had changed");

    // No event of this gateway has named a mode yet. The one that would have is lost.
    window.feed(PermissionsInput::EventsLost);
    window.feed(PermissionsInput::EventsLost);
    window.confirm(Ok(Smart));
    window.confirm(Ok(Off));
    assert_eq!(*window.state.profile(), Reading::Known(Off));
    assert_eq!(window.told(), [OUTSIDE]);
    window.is_quiet("told once");
}

#[test]
fn a_pinned_mode_is_said_and_read_again() {
    let mut window = Window::open(Manual);
    window.command(Smart);
    window.written(Err(pinned(
        Some("approvals.mode"),
        "managed by your administrator",
    )));
    assert_eq!(window.lines, [(NoticeKind::Error, PINNED.to_owned())]);
    assert_eq!(window.shown(), "", "manual is in doubt");
    window.confirm(Ok(Manual));
    assert_eq!(window.shown(), "approvals: manual");
    assert_eq!(window.told().len(), 1);
    window.is_quiet("read once");

    // The bypass of the session has the same words, and only a word about the mode is read.
    for (field, is_read, words) in [
        (
            Some("approvals.mode"),
            true,
            "approvals.mode is managed by your administrator",
        ),
        (
            Some("approvals.yolo"),
            false,
            "approvals.yolo is managed by your administrator",
        ),
        (None, false, "this setting is managed by your administrator"),
    ] {
        window.feed(PermissionsInput::Command {
            command: PermissionsCommand::SessionOff,
            now: Instant::now(),
        });
        let generation = window.writes.remove(0);
        window.feed(PermissionsInput::SessionOffSet {
            session_id: S1.to_owned(),
            generation,
            sent: true,
            result: Err(pinned(field, "managed by your administrator")),
        });
        assert_eq!(
            window.told(),
            [format!("Hermes refused the change: {words}.")]
        );
        assert_eq!(window.reads.len(), usize::from(is_read), "{field:?}");
        if is_read {
            window.confirm(Ok(Manual));
        }
        assert_eq!(window.shown(), "approvals: manual");
    }
}

#[test]
fn a_long_reason_is_cut_between_two_letters() {
    let mut window = Window::open(Manual);
    // Each letter is two characters: an `e` and its accent.
    let detail = "e\u{301}".repeat(400);
    window.command(Smart);
    window.written(Err(pinned(None, &detail)));
    let line = window.told().remove(0);
    let words = line
        .strip_prefix("Hermes refused the change: this setting is ")
        .and_then(|line| line.strip_suffix("\u{2026}."))
        .expect(&line);
    assert_eq!(words, "e\u{301}".repeat(300 - 1 - "this setting is ".len()));
}

#[test]
fn the_log_names_a_change_from_elsewhere() {
    let mut session = SessionState::empty(SessionId::new(S1));
    // The first mode of a log is no change.
    session.note_mode_elsewhere(Reading::Known(Smart));
    session.set_approval_mode(Reading::Known(Smart), Reading::Known(false));
    session.set_approval_mode(Reading::Pending, Reading::Known(false));
    session.note_mode_elsewhere(Reading::Pending);
    for _ in 0..2 {
        session.note_mode_elsewhere(Reading::Known(Off));
        session.set_approval_mode(Reading::Known(Off), Reading::Known(false));
    }
    session.set_approval_mode(Reading::Known(Manual), Reading::Known(false));
    let log = session.permissions_log();
    let count = |words: &str| log.matches(words).count();
    assert_eq!(count("Mode confirmed: profile approvals smart"), 1, "{log}");
    assert_eq!(count("outside this window"), 1, "{log}");
    assert_eq!(
        count("Mode changed outside this window: profile approvals off"),
        1,
        "{log}"
    );
    assert_eq!(
        count("Mode confirmed: profile approvals manual"),
        1,
        "{log}"
    );
}
