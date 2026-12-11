use hermes_client::liveness::LinkEvent;
use hermes_client::{Decoded, Generation, Inbound, decode_frame};
use serde_json::{Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, LinkView, UserAction, update};
use talaria_app::sessions::OpenedSession;
use talaria_core::session::{Cell, Effect, NoticeKind, TurnState};

const LIVE: &str = "local-session-1";
const STORED: &str = "stored-1";
const DRAFT: &str = "a draft the operator has not submitted";

fn snapshot(id: &str, running: bool) -> OpenedSession {
    let mut value: Value =
        serde_json::from_str(include_str!("../data/open_approval.json")).unwrap();
    value["session_id"] = json!(id);
    value["running"] = json!(running);
    if !running {
        value["prompts"] = json!([]);
    }
    OpenedSession::from_snapshot(serde_json::from_value(value).unwrap())
}

fn foreground(running: bool) -> AppState {
    let mut state = AppState::new("reclaimed-session");
    state.link_state = LinkView::Connected;
    update(
        &mut state,
        AppMessage::Opened {
            opened: snapshot(LIVE, running),
            notice: None,
        },
    );
    update(
        &mut state,
        AppMessage::DraftSynced {
            text: DRAFT.into(),
            caret: DRAFT.len(),
        },
    );
    state
}

fn reclaim(state: &mut AppState, id: &str, stored: &str) -> Vec<AppEffect> {
    let frame = json!({"jsonrpc":"2.0","method":"event","params":{
        "type":"session.reclaimed","session_id":id,"seq":5,"replay_epoch":"epoch-1",
        "payload":{"session_id":id,"stored_session_id":stored,"reason":"idle"}
    }});
    let Decoded::Inbound(Inbound::Event(event)) =
        decode_frame(Generation(1), frame.to_string().as_bytes(), &mut |_| {
            panic!("unexpected request")
        })
    else {
        panic!("session.reclaimed must decode as a notification")
    };
    update(
        state,
        AppMessage::Link(LinkEvent::Inbound {
            item: Inbound::Event(event),
            replayed: false,
        }),
    )
}

fn sends_input(e: &AppEffect) -> bool {
    matches!(
        e,
        AppEffect::Send(_)
            | AppEffect::Respond { .. }
            | AppEffect::Interrupt(_)
            | AppEffect::Queue(_)
            | AppEffect::CorrectionSubmit { .. }
            | AppEffect::CorrectionSteer { .. }
    )
}

fn attaches(e: &AppEffect) -> bool {
    matches!(
        e,
        AppEffect::Recover(_)
            | AppEffect::Switch { .. }
            | AppEffect::Resync { .. }
            | AppEffect::ClearSession { .. }
            | AppEffect::StartInProfile { .. }
    )
}

#[test]
fn reclaim_settles_the_turn_and_approval_preserving_scrollback_and_draft() {
    let mut state = foreground(true);
    let before = &state.opened.as_ref().unwrap().state;
    assert_eq!(before.turn(), &TurnState::Running);
    assert!(before.open_prompts().any(|p| p.key.prompt_id == "prompt-1"));
    assert!(state.committed_cells > 0);

    let effects = reclaim(&mut state, LIVE, STORED);
    assert!(
        !effects.iter().any(attaches),
        "receipt started a new attachment"
    );
    assert!(!effects.iter().any(sends_input), "receipt sent input");
    assert_eq!(state.draft, DRAFT);
    let session = &state
        .opened
        .as_ref()
        .expect("the transcript stays visible")
        .state;
    assert_ne!(
        session.turn(),
        &TurnState::Running,
        "the old worker still shows as running"
    );
    assert_eq!(
        session.open_prompts().count(),
        0,
        "stale approval is still answerable"
    );
    assert!(
        session.cells()[..state.committed_cells]
            .iter()
            .any(|c| matches!(c, Cell::User(user) if user.text == "Remove the cache."))
    );
    assert!(
        !session
            .cells()
            .iter()
            .any(|c| matches!(c, Cell::Notice(n) if n.kind == NoticeKind::Error))
    );
    let notice = session
        .cells()
        .iter()
        .filter_map(|c| match c {
            Cell::Notice(n) => Some(n.text.as_str()),
            _ => None,
        })
        .chain(
            effects
                .iter()
                .filter_map(|e| match e {
                    AppEffect::CommitLines(lines) => Some(lines.iter().map(String::as_str)),
                    _ => None,
                })
                .flatten(),
        )
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    assert!(
        ["reclaim", "unload", "release", "resume", "reattach"]
            .iter()
            .any(|word| notice.contains(word)),
        "missing explanation: {notice}"
    );
}

#[test]
fn an_approval_key_queued_before_reclaim_cannot_answer_the_old_session() {
    let mut state = foreground(true);
    let key = state
        .opened
        .as_ref()
        .unwrap()
        .state
        .open_prompts()
        .find(|p| p.key.prompt_id == "prompt-1")
        .unwrap()
        .key
        .clone();
    reclaim(&mut state, LIVE, STORED);
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::Approve {
            key,
            choice: "once".into(),
            note: None,
        }),
    );
    assert!(
        !effects.iter().any(sends_input),
        "reclaimed approval was answered"
    );
}

#[test]
fn idle_reclaim_waits_for_explicit_input_before_requesting_recovery() {
    let mut state = foreground(false);
    let effects = reclaim(&mut state, LIVE, STORED);
    assert!(!effects.iter().any(|e| attaches(e) || sends_input(e)));
    let timer = update(&mut state, AppMessage::Tick { now_ms: 1_000 });
    assert!(!timer.iter().any(|e| attaches(e) || sends_input(e)));
    assert_eq!(state.draft, DRAFT);

    let followup = update(
        &mut state,
        AppMessage::User(UserAction::Submit("continue this session".into())),
    );
    assert!(
        !followup.iter().any(sends_input),
        "input went to the reclaimed worker"
    );
    assert!(
        followup.iter().any(|effect| match effect {
            AppEffect::Recover(gap) => [LIVE, STORED].contains(&gap.session_id.as_str()),
            AppEffect::Resync { session_id, .. } => [LIVE, STORED].contains(&session_id.as_str()),
            AppEffect::Switch { key } => [LIVE, STORED].contains(&key.session_id.as_str()),
            _ => false,
        }),
        "explicit interaction should request this session again"
    );

    let fresh = "new-worker";
    let installed = update(
        &mut state,
        AppMessage::Opened {
            opened: snapshot(fresh, false),
            notice: None,
        },
    );
    assert!(
        !installed.iter().any(
            |e| matches!(e, AppEffect::Send(Effect::SendPrompt { text, .. }) if text == DRAFT)
        )
    );
    let next = update(
        &mut state,
        AppMessage::User(UserAction::Submit("question for the new worker".into())),
    );
    assert!(next.iter().any(|e| matches!(e, AppEffect::Send(Effect::SendPrompt { session_id, text, .. }) if session_id.as_str() == fresh && text == "question for the new worker")));
}

#[test]
fn another_sessions_reclaim_leaves_foreground_input_available() {
    let mut state = foreground(false);
    let effects = reclaim(&mut state, "other-live", "other-stored");
    assert!(!effects.iter().any(|e| attaches(e) || sends_input(e)));
    assert_eq!(state.draft, DRAFT);
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::Submit(DRAFT.into())),
    );
    assert!(effects.iter().any(|e| matches!(e, AppEffect::Send(Effect::SendPrompt { session_id, text, .. }) if session_id.as_str() == LIVE && text == DRAFT)));
}
