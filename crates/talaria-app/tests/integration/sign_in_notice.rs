//! Hermes 1.1 reports a sign-in to a model provider that stops working, once a client has asked.

use hermes_client::liveness::{LinkEvent, LinkState};
use hermes_client::{Decoded, Generation, Inbound, decode_frame};
use serde_json::{Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, update};
use talaria_app::sessions::OpenedSession;
use talaria_core::session::{Cell, NoticeKind};

fn connected(state: &mut AppState, generation: u64) -> Vec<AppEffect> {
    update(
        state,
        AppMessage::Link(LinkEvent::State(LinkState::Connected { generation })),
    )
}

fn open(state: &mut AppState) -> Vec<AppEffect> {
    let mut snapshot: Value =
        serde_json::from_str(include_str!("../data/open_approval.json")).expect("a snapshot");
    snapshot["prompts"] = json!([]);
    snapshot["running"] = json!(false);
    snapshot["info"]["provider"] = json!("openai-codex");
    update(
        state,
        AppMessage::Opened {
            opened: OpenedSession::from_snapshot(serde_json::from_value(snapshot).expect("typed")),
            notice: None,
        },
    )
}

fn questions(effects: &[AppEffect]) -> usize {
    effects
        .iter()
        .filter(
            |effect| matches!(effect, AppEffect::ReadSignIns { profile } if profile == "fixture"),
        )
        .count()
}

fn report(status: &str, at: f64) -> Value {
    json!({
        "provider": "openai-codex", "provider_label": "OpenAI Codex", "status": status,
        "reason": (status == "stale").then_some("refresh_rejected"),
        "cli_command": "hermes auth add openai-codex --type oauth",
        "checked_at": at, "profile": "fixture",
    })
}

/// The event as Hermes sends it: to every connection of the profile, with no session.
fn reported(state: &mut AppState, status: &str, at: f64) {
    let frame = json!({"jsonrpc": "2.0", "method": "event", "params": {
        "type": "provider.auth.changed", "session_id": "", "payload": report(status, at),
    }});
    let Decoded::Inbound(item) =
        decode_frame(Generation(1), frame.to_string().as_bytes(), &mut |_| {
            panic!("not a server request")
        })
    else {
        panic!("not an event");
    };
    assert!(matches!(item, Inbound::Event(_)));
    update(
        state,
        AppMessage::Link(LinkEvent::Inbound {
            item,
            replayed: false,
        }),
    );
}

fn notices(state: &AppState) -> Vec<(NoticeKind, String)> {
    let opened = state.opened.as_ref().expect("a session");
    opened
        .state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::Notice(notice) if notice.text.contains("sign-in") => {
                Some((notice.kind, notice.text.clone()))
            }
            _ => None,
        })
        .collect()
}

fn state() -> AppState {
    let mut state = AppState::new("sign-in-notice");
    state.profile = "fixture".into();
    state
}

#[test]
fn hermes_is_asked_once_for_each_connection() {
    let mut state = state();
    assert_eq!(questions(&connected(&mut state, 1)), 0, "no session yet");
    assert_eq!(questions(&open(&mut state)), 1);
    assert_eq!(questions(&open(&mut state)), 0, "the same connection");
    // A gateway that was restarted no longer knows that this client wants to be told.
    assert_eq!(questions(&connected(&mut state, 2)), 1);
}

#[test]
fn a_sign_in_that_stops_and_returns_is_told_in_the_conversation() {
    let mut state = state();
    connected(&mut state, 1);
    open(&mut state);
    reported(&mut state, "healthy", 1.0);
    assert_eq!(notices(&state), []);
    reported(&mut state, "stale", 2.0);
    reported(&mut state, "stale", 3.0);
    reported(&mut state, "healthy", 4.0);
    assert_eq!(
        notices(&state),
        [
            (
                NoticeKind::Warning,
                "The sign-in to OpenAI Codex has stopped working: the provider did not renew it. \
                 Sign in again with /providers accounts."
                    .to_owned()
            ),
            (
                NoticeKind::System,
                "The sign-in to OpenAI Codex works again.".to_owned()
            ),
        ]
    );
}

#[test]
fn a_dead_sign_in_of_the_provider_in_use_is_told_when_the_session_opens() {
    let mut state = state();
    connected(&mut state, 1);
    open(&mut state);
    let read = |profile: &str| AppMessage::SignInsRead {
        profile: profile.into(),
        reports: vec![serde_json::from_value(report("stale", 1.0)).expect("a report")],
    };
    update(&mut state, read("another"));
    assert_eq!(notices(&state).len(), 0, "an answer for the profile before");
    update(&mut state, read("fixture"));
    assert_eq!(notices(&state).len(), 1);
}
