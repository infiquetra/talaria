//! A process ends, the list of processes says so, and Hermes runs a turn to report it. The list
//! or the end of the turn can come first; the person hears of it once.

use talaria_core::attention::{AlertKind, AttentionConfig, AttentionTracker};
use talaria_core::background::{
    BackgroundEffect, BackgroundEvent, BackgroundWork, ListedProcess, ProcessId,
    update as background,
};

use super::super::*;

const HERE: &str = "local-session-1";
const REPORT: &str =
    "[IMPORTANT: Background process proc_1 exited (exit code 1).\nCommand: make\nOutput:\n]";

fn listed(status: &str, code: Option<i64>) -> ListedProcess {
    ListedProcess {
        id: ProcessId("proc_1".into()),
        command: "make all --token abc".into(),
        status_raw: status.into(),
        exit_code: code,
        started_epoch_s: Some(100.0),
        exited_at_s: code.map(|_| 130.0),
        completion_reason: code.map(|_| "exited".into()),
        output_tail: None,
    }
}

fn list(work: &mut BackgroundWork, now_ms: u64, process: ListedProcess) {
    // It ends the wait for a list that nobody answers here, and asks for a new one.
    let mut effects = background(work, BackgroundEvent::Attached { now_ms });
    effects.extend(background(
        work,
        BackgroundEvent::ForegroundChanged {
            foreground: true,
            now_ms,
        },
    ));
    let request = effects.iter().find_map(|effect| match effect {
        BackgroundEffect::ListProcesses { request } => Some(*request),
        _ => None,
    });
    let _ = background(
        work,
        BackgroundEvent::Listed {
            request: request.expect("a list was asked for"),
            processes: vec![process],
            now_ms,
        },
    );
}

/// A session in front that runs a turn begun like this, and whose process still runs.
fn state(start: Value) -> AppState {
    let all = vec![AlertKind::NeedsYou, AlertKind::Done, AlertKind::Failed];
    state_with(start, all)
}

fn state_with(start: Value, bell: Vec<AlertKind>) -> AppState {
    let snapshot = json!({"session_id": HERE, "stored_session_id": HERE, "messages": [],
        "message_count": 0, "running": false, "authority_epoch": 1,
        "replay_epoch": "epoch-1", "last_sequence": 3, "subscription_id": "sub-1",
        "revision": 1, "execution_generation": 0, "pending": [], "prompts": [],
        "info": {"desktop_protocol": "1", "cwd": "/work/proj", "profile_id": "fixture"}});
    let session = OpenedSession::from_snapshot(serde_json::from_value(snapshot).unwrap());
    let mut state = AppState::new("fixture");
    state.profile = "fixture".into();
    state.attention = AttentionTracker::new(AttentionConfig {
        bell,
        desktop: Vec::new(),
        speech: Vec::new(),
        done_after: Duration::ZERO,
    });
    opened_session(&mut state, session, None);
    list(work(&mut state), 1_000, listed("running", None));
    // The first message after an opening compares with the session before it.
    alerts(&mut state, quiet());
    assert_eq!(
        event(&mut state, 4, "message.start", start),
        Vec::<String>::new()
    );
    state
}

/// A message that changes nothing.
fn quiet() -> AppMessage {
    AppMessage::User(UserAction::Notice(String::new()))
}

fn work(state: &mut AppState) -> &mut BackgroundWork {
    state.opened.as_mut().unwrap().state.background_mut()
}

fn alerts(state: &mut AppState, message: AppMessage) -> Vec<String> {
    let effects = update(state, message);
    // Two alerts within two seconds are one for another reason than the one tested here.
    state.attention_at += Duration::from_secs(5);
    let texts = effects.into_iter().filter_map(|effect| match effect {
        AppEffect::Alert(alert) => Some(alert.text),
        _ => None,
    });
    texts.collect()
}

fn process_ends(state: &mut AppState, code: i64) -> Vec<String> {
    list(work(state), 6_000, listed("exited", Some(code)));
    alerts(state, quiet())
}

fn event(state: &mut AppState, seq: u64, name: &str, payload: Value) -> Vec<String> {
    let raw = json!({"type": name, "session_id": HERE, "seq": seq, "replay_epoch": "epoch-1",
        "authority_epoch": 1, "execution_generation": 1, "payload": payload});
    let item = Inbound::Event(InboundEvent {
        generation: hermes_client::Generation(1),
        frame: EventFrame::from_params(&raw).unwrap(),
        raw,
    });
    let event = LinkEvent::Inbound {
        item,
        replayed: false,
    };
    alerts(state, AppMessage::Link(event))
}

fn turn_ends(state: &mut AppState) -> Vec<String> {
    let end = json!({"text": "It failed.", "status": "complete"});
    event(state, 5, "message.complete", end)
}

/// The start of the turn that Hermes runs to report the end.
fn report() -> Value {
    json!({"turn_id": "t-1", "text": REPORT, "display_kind": "process_complete"})
}

#[test]
fn the_list_is_first_and_the_report_is_silent() {
    let mut state = state(report());
    assert_eq!(process_ends(&mut state, 1), ["make all ended with 1"]);
    assert_eq!(turn_ends(&mut state), Vec::<String>::new());
}

#[test]
fn the_report_is_first_and_waits_for_the_list() {
    let mut state = state(report());
    assert_eq!(turn_ends(&mut state), Vec::<String>::new());
    assert_eq!(process_ends(&mut state, 1), ["make all ended with 1"]);
    assert_eq!(process_ends(&mut state, 1), Vec::<String>::new());
}

#[test]
fn a_turn_of_the_person_alerts_beside_the_work() {
    let mut state = state(json!({"turn_id": "t-1", "user_text": "go"}));
    assert_eq!(process_ends(&mut state, 0), ["make all ended with 0"]);
    assert_eq!(turn_ends(&mut state).len(), 1);
}

#[test]
fn an_end_that_earns_no_alert_leaves_the_turn_its_own() {
    let mut state = state_with(report(), vec![AlertKind::Done]);
    assert_eq!(turn_ends(&mut state), Vec::<String>::new());
    assert_eq!(process_ends(&mut state, 1).len(), 1, "the turn was done");
}

#[test]
fn a_process_that_the_list_loses_leaves_the_turn_its_own() {
    let mut state = state(report());
    assert_eq!(turn_ends(&mut state), Vec::<String>::new());
    for now_ms in [6_000, 11_000] {
        let other = ListedProcess {
            id: ProcessId("proc_2".into()),
            ..listed("running", None)
        };
        list(work(&mut state), now_ms, other);
    }
    assert_eq!(alerts(&mut state, quiet()).len(), 1);
    assert_eq!(alerts(&mut state, quiet()), Vec::<String>::new());
}
