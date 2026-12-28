//! A scheduled run in front: what is said about replies, the question before the first one, and
//! when the run counts as read.

use super::*;
use crate::first_reply::{LOCAL_RUN, NOW_A_CHAT, REMOTE_RUN, REMOTE_RUN_ANYWHERE};
use talaria_core::cron::{CronAction, InboxItem, InboxReply};

const RUN: &str = "cron_a1b2c3d4e5f6_20261023_090000";

/// The session as `session.resume` gives it.
fn session(id: &str, source: &str) -> OpenedSession {
    let mut snapshot = switch_gateway::canonical_result("session.resume", id).unwrap();
    for key in ["session_id", "stored_session_id"] {
        snapshot[key] = json!(id);
    }
    snapshot["info"]["source"] = json!(source);
    snapshot["running"] = json!(false);
    for list in ["messages", "pending", "prompts"] {
        snapshot[list] = json!([]);
    }
    for key in ["display_messages", "open_requests", "pending_connection"] {
        snapshot.as_object_mut().unwrap().remove(key);
    }
    OpenedSession::from_snapshot(serde_json::from_value(snapshot).unwrap())
}

fn gateway(remote: bool) -> AppState {
    let mut state = AppState::new("launch");
    state.profile = "fixture".into();
    state.link_state = LinkView::Connected;
    if remote {
        state.attached_to_remote_gateway();
    }
    state
}

fn open(state: &mut AppState, source: &str) -> Vec<AppEffect> {
    opened_session(state, session(RUN, source), None)
}

fn remote_run() -> AppState {
    let mut state = gateway(true);
    open(&mut state, "cron");
    state
}

fn submit_line(state: &mut AppState, text: &str) -> Vec<AppEffect> {
    update(state, AppMessage::User(UserAction::Submit(text.into())))
}

fn answer(state: &mut AppState, key: ConfirmKey) -> Vec<AppEffect> {
    update(state, AppMessage::User(UserAction::FirstReply(key)))
}

fn sent(effects: &[AppEffect]) -> Vec<&str> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::Send(Effect::SendPrompt { text, .. }) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn said(effects: &[AppEffect]) -> String {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::CommitLines(lines) => Some(lines.join("\n")),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn drafts(effects: &[AppEffect]) -> Vec<&str> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::LoadDraft(text) | AppEffect::LoadLiteralDraft(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// Hermes tells every client what kind of session this is now.
fn told_source(state: &mut AppState, source: &str) -> Vec<AppEffect> {
    let opened = state.opened.as_ref().unwrap();
    let raw = json!({
        "type": "session.info", "session_id": RUN,
        "seq": opened.cursor.last_sequence + 1, "replay_epoch": opened.cursor.replay_epoch,
        "payload": {"source": source}
    });
    update(state, inbound(raw))
}

fn inbound(raw: Value) -> AppMessage {
    AppMessage::Link(LinkEvent::Inbound {
        item: Inbound::Event(hermes_client::channel::InboundEvent {
            generation: hermes_client::channel::Generation(1),
            frame: EventFrame::from_params(&raw).unwrap(),
            raw,
        }),
        replayed: false,
    })
}

#[test]
fn a_run_on_a_local_gateway_says_that_nobody_answers_and_asks_nothing() {
    let mut state = gateway(false);
    let text = said(&open(&mut state, "cron"));
    assert!(text.contains(LOCAL_RUN), "{text}");
    assert!(LOCAL_RUN.contains("/clear"));
    assert!(talaria_core::commands::local::lookup("clear").is_some());
    let effects = submit_line(&mut state, "hello");
    assert_eq!(sent(&effects), ["hello"], "Hermes answers in its own words");
    assert!(!state.view().first_reply);
}

#[test]
fn a_run_that_became_a_chat_is_an_ordinary_chat_everywhere() {
    for remote in [false, true] {
        let mut state = gateway(remote);
        let text = said(&open(&mut state, "gui"));
        assert!(!text.contains("scheduled run"), "{text}");
        assert_eq!(sent(&submit_line(&mut state, "hello")), ["hello"]);
        assert!(!state.view().first_reply);
    }
}

#[test]
fn a_run_on_a_signed_in_gateway_says_what_a_reply_does() {
    let mut state = gateway(true);
    assert!(said(&open(&mut state, "cron")).contains(REMOTE_RUN_ANYWHERE));

    let mut state = with_inbox(true);
    assert!(said(&open(&mut state, "cron")).contains(REMOTE_RUN));
}

#[test]
fn the_first_reply_asks_once_before_it_is_sent() {
    let mut state = remote_run();
    let effects = submit_line(&mut state, "hello");
    assert!(sent(&effects).is_empty(), "{effects:?}");
    assert!(state.view().first_reply);
    let effects = answer(&mut state, ConfirmKey::Accept);
    assert_eq!(sent(&effects), ["hello"]);
    assert!(!state.view().first_reply);
    assert_eq!(sent(&submit_line(&mut state, "and more")), ["and more"]);
}

#[test]
fn a_no_sends_nothing_and_gives_the_text_back() {
    let mut state = remote_run();
    submit_line(&mut state, "hello");
    let effects = answer(&mut state, ConfirmKey::Decline);
    assert!(sent(&effects).is_empty());
    assert_eq!(drafts(&effects), ["hello"]);
    assert!(!state.view().first_reply);
    assert!(sent(&submit_line(&mut state, "hello")).is_empty());
    assert!(
        state.view().first_reply,
        "a no is not a yes for the next time"
    );
}

#[test]
fn a_no_gives_a_paste_and_pasted_text_back_as_they_were() {
    let paste = "error α\n\tfirst detail\nsecond detail\nthird detail\nlast detail";
    let mut state = remote_run();
    let label = state.attachments.chips.collapse_paste(paste);
    let draft = format!("Look at this: {label}");
    submit_line(&mut state, &draft);
    let effects = answer(&mut state, ConfirmKey::Decline);
    assert_eq!(drafts(&effects), [draft.as_str()]);
    submit_line(&mut state, &draft);
    let effects = answer(&mut state, ConfirmKey::Accept);
    assert_eq!(sent(&effects), [format!("Look at this: {paste}")]);

    let mut state = remote_run();
    let literal = "/not a command".to_owned();
    update(
        &mut state,
        AppMessage::User(UserAction::SubmitLiteral(literal.clone())),
    );
    let effects = answer(&mut state, ConfirmKey::Decline);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::LoadLiteralDraft(text) if *text == literal)),
        "{effects:?}"
    );
}

#[test]
fn every_way_to_send_asks_first() {
    type Way = fn(&mut AppState) -> Vec<AppEffect>;
    let ways: [(&str, Way); 6] = [
        ("literal", |state| {
            update(
                state,
                AppMessage::User(UserAction::SubmitLiteral("hello".into())),
            )
        }),
        ("send now", |state| {
            state.draft = "hello".into();
            let intent = QueueIntent::SendDraftNow("hello".into());
            update(state, AppMessage::ForegroundKey(UserAction::Queue(intent)))
        }),
        ("steer", |state| {
            state.draft = "hello".into();
            let intent = QueueIntent::SteerText("hello".into());
            update(state, AppMessage::ForegroundKey(UserAction::Queue(intent)))
        }),
        ("/queue", |state| submit_line(state, "/queue hello")),
        ("a command of Hermes", |state| {
            let outcome = CommandOutcome::Submit {
                text: "the whole skill".into(),
                display: "hello".into(),
                notice: None,
            };
            command_done(state, "/skill", outcome)
        }),
        ("typed before the session opened", |state| {
            let run = state.opened.take().unwrap();
            submit_line(state, "hello");
            opened_session(state, run, None)
        }),
    ];
    for (name, way) in ways {
        let mut state = remote_run();
        let effects = way(&mut state);
        assert!(sent(&effects).is_empty(), "{name}: {effects:?}");
        assert!(state.view().first_reply, "{name}");
        let effects = answer(&mut state, ConfirmKey::Decline);
        assert_eq!(drafts(&effects).last(), Some(&"hello"), "{name}");
        way(&mut state);
        let effects = answer(&mut state, ConfirmKey::Accept);
        assert_eq!(sent(&effects).len(), 1, "{name}: {effects:?}");
    }
}

#[test]
fn a_yes_without_a_connection_keeps_the_text() {
    let mut state = remote_run();
    submit_line(&mut state, "hello");
    state.link_failed = true;
    let effects = answer(&mut state, ConfirmKey::Accept);
    assert!(sent(&effects).is_empty());
    assert_eq!(drafts(&effects), ["hello"]);
    assert!(said(&effects).contains(LINK_STOPPED_NOTICE));
}

#[test]
fn a_run_that_somebody_else_continues_needs_no_answer_any_more() {
    let mut state = remote_run();
    submit_line(&mut state, "hello");
    let effects = told_source(&mut state, "gui");
    assert!(said(&effects).contains(NOW_A_CHAT));
    assert_eq!(drafts(&effects), ["hello"], "nothing goes out by itself");
    assert!(sent(&effects).is_empty());
    assert!(!state.view().first_reply);
    assert_eq!(sent(&submit_line(&mut state, "hello")), ["hello"]);

    let mut state = gateway(false);
    open(&mut state, "cron");
    assert!(said(&told_source(&mut state, "gui")).contains(NOW_A_CHAT));
    assert!(!said(&told_source(&mut state, "gui")).contains(NOW_A_CHAT));
}

#[test]
fn the_own_yes_needs_no_word_about_somebody() {
    let mut state = remote_run();
    submit_line(&mut state, "hello");
    answer(&mut state, ConfirmKey::Accept);
    assert_eq!(said(&told_source(&mut state, "gui")), "");
}

#[test]
fn a_reconnect_keeps_the_question_and_says_nothing_twice() {
    let mut state = remote_run();
    submit_line(&mut state, "hello");
    assert!(!said(&open(&mut state, "cron")).contains("scheduled run"));
    assert!(state.view().first_reply);
    let effects = open(&mut state, "gui");
    assert!(said(&effects).contains(NOW_A_CHAT));
    assert_eq!(drafts(&effects), ["hello"]);

    // Without a message that waits, what was said when it opened is still not true any more.
    let mut state = gateway(false);
    open(&mut state, "cron");
    assert!(said(&open(&mut state, "gui")).contains(NOW_A_CHAT));
}

#[test]
fn a_signed_in_gateway_without_an_inbox_answers_no_messages_either() {
    let mut state = with_inbox(true);
    cron_input(
        &mut state,
        CronInput::Key(CronKey::Action(CronAction::Reload)),
    );
    cron_input(
        &mut state,
        CronInput::InboxListed {
            seq: 2,
            result: Err(cron::InboxFailure::NoMethod),
        },
    );
    assert!(said(&open(&mut state, "cron")).contains(LOCAL_RUN));
    assert_eq!(sent(&submit_line(&mut state, "hello")), ["hello"]);
}

#[test]
fn a_waiting_message_stays_with_its_run() {
    for (back, text) in [("cron", None), ("gui", Some("hello"))] {
        let mut state = remote_run();
        submit_line(&mut state, "hello");
        opened_session(&mut state, session("other", "tui"), None);
        assert!(!state.view().first_reply);
        assert_eq!(sent(&submit_line(&mut state, "elsewhere")), ["elsewhere"]);
        let effects = open(&mut state, back);
        assert_eq!(state.view().first_reply, text.is_none());
        assert_eq!(drafts(&effects), Vec::from_iter(text));
    }
}

/// `/cron` with its Inbox on the screen, and one unread run in it.
fn with_inbox(remote: bool) -> AppState {
    let mut state = gateway(remote);
    cron_sync_profile(&mut state);
    state.cron.state = Some(Box::new(CronState::new("fixture".into(), Ok(()))));
    open_cron(&mut state, CronOpen::List);
    let item = InboxItem {
        session_id: RUN.into(),
        job_id: "a1b2c3d4e5f6".into(),
        job_name: "daily digest".into(),
        delivered_at: 0.0,
        preview: "done".into(),
        unread: true,
        running: false,
    };
    cron_input(
        &mut state,
        CronInput::InboxListed {
            seq: 1,
            result: Ok(InboxReply {
                items: vec![item],
                unread_count: 1,
            }),
        },
    );
    cron_input(&mut state, CronInput::Key(CronKey::Tab));
    state
}

fn read(effects: &[AppEffect]) -> Vec<&CronEffect> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::Cron(effect @ CronEffect::InboxRead { .. }) => Some(effect),
            _ => None,
        })
        .collect()
}

fn enter(state: &mut AppState) -> Vec<AppEffect> {
    let effects = cron_input(state, CronInput::Key(CronKey::Enter));
    assert!(read(&effects).is_empty(), "not before it is open");
    effects
}

#[test]
fn a_run_counts_as_read_when_its_session_is_in_front() {
    let mut state = with_inbox(false);
    let effects = enter(&mut state);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::Switch { key } if key.session_id == RUN))
    );
    assert!(
        cron_view(&state).is_none(),
        "the session is what is on the screen"
    );
    let effects = update(
        &mut state,
        AppMessage::Switched {
            outcome: SwitchOutcome::Switched {
                notice: String::new(),
            },
            install: Some(SwitchInstall {
                opened: session(RUN, "cron"),
                service: SessionService::new("launch"),
                link: None,
                profile_id: None,
            }),
            reason: None,
        },
    );
    assert_eq!(
        read(&effects),
        [&CronEffect::InboxRead {
            session_id: RUN.into(),
            read: true
        }]
    );
    assert!(said(&effects).contains(LOCAL_RUN));
}

#[test]
fn a_run_that_is_in_front_already_counts_as_read_too() {
    let mut state = with_inbox(false);
    open(&mut state, "cron");
    enter(&mut state);
    let effects = update(
        &mut state,
        AppMessage::Switched {
            outcome: SwitchOutcome::AlreadyHere,
            install: None,
            reason: None,
        },
    );
    assert_eq!(read(&effects).len(), 1);
}

#[test]
fn a_run_that_does_not_open_stays_unread() {
    let mut state = with_inbox(false);
    enter(&mut state);
    let effects = update(
        &mut state,
        AppMessage::Switched {
            outcome: SwitchOutcome::Failed {
                text: "Hermes refused to open the session.".into(),
            },
            install: None,
            reason: None,
        },
    );
    assert!(read(&effects).is_empty());
    assert!(effects.iter().any(
        |effect| matches!(effect, AppEffect::CronNotice(text) if text.contains("refused to open"))
    ));

    let mut state = with_inbox(false);
    state.switching = true;
    let effects = enter(&mut state);
    assert!(read(&effects).is_empty());
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::CronNotice(_)))
    );
}

#[test]
fn sessions_changed_asks_for_the_inbox_while_it_is_on_the_screen() {
    let event = || inbound(json!({"type": "sessions.changed", "payload": {}}));
    let mut state = with_inbox(false);
    let before = state.cron.deadline.unwrap();
    update(&mut state, event());
    assert!(state.cron.deadline.unwrap() < before);
    cron_input(&mut state, CronInput::Close);
    update(&mut state, event());
    assert!(state.cron.deadline.is_none());
}
