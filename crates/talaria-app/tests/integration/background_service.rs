use hermes_client::liveness::{LinkEvent, LinkState};
use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
use talaria_app::sessions::{OpenError, OpenedSession, SessionInfoSummary};
use talaria_core::background::{BackgroundEffect, BackgroundEvent, BgState};
use talaria_core::session::{Cell, NoticeKind, SessionId, SessionState};

#[test]
fn unknown_output_uses_current_app_time_without_a_frame_tick() {
    use hermes_client::Inbound;
    use hermes_client::channel::{Generation, InboundEvent};
    use hermes_contract::events::EventFrame;
    use serde_json::json;

    let mut app = AppState::new("launch-background-clock");
    let effects = update(
        &mut app,
        AppMessage::Opened {
            opened: opened_fixture(),
            notice: None,
        },
    );
    let list_request = |effects: &[AppEffect]| {
        effects.iter().find_map(|effect| match effect {
            AppEffect::Background {
                effect: BackgroundEffect::ListProcesses { request },
                ..
            } => Some(*request),
            _ => None,
        })
    };
    let mut request = list_request(&effects).expect("opening lists once");
    for (sequence, now_ms) in [(1, 1_100), (2, 2_200)] {
        let _ = update(
            &mut app,
            AppMessage::BackgroundDone {
                session_id: SessionId::new("session-background-safety"),
                generation: 1,
                event: BackgroundEvent::Listed {
                    request,
                    processes: Vec::new(),
                    now_ms: now_ms - 1_100,
                },
            },
        );
        app.now_ms = now_ms;
        let raw = json!({
            "session_id": "session-background-safety",
            "replay_epoch": "epoch-background-safety",
            "seq": sequence,
            "type": "agent.terminal.output",
            "payload": {"process_id": "proc_new", "chunk": "tick\n"}
        });
        let effects = update(
            &mut app,
            AppMessage::Link(LinkEvent::Inbound {
                item: Inbound::Event(InboundEvent {
                    generation: Generation(1),
                    frame: EventFrame::from_params(&raw).expect("output frame"),
                    raw,
                }),
                replayed: false,
            }),
        );
        request = list_request(&effects).expect("a later unknown chunk can list again");
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, AppEffect::Redraw)),
            "closed-overlay chunks must not draw at event frequency"
        );
    }
}

fn opened_fixture() -> OpenedSession {
    let id = "session-background-safety";
    OpenedSession {
        state: SessionState::empty(SessionId::new(id)),
        session_id: id.into(),
        stored_session_id: id.into(),
        subscription_id: "subscription-background-safety".into(),
        info: SessionInfoSummary {
            model: None,
            provider: None,
            cwd: None,
            branch: None,
        },
        title: None,
        cursor: hermes_client::replay::Cursor {
            replay_epoch: "epoch-background-safety".into(),
            last_sequence: 0,
        },
        revision: 0,
        execution_generation: 0,
        launch_notices: Vec::new(),
        effort: None,
    }
}

#[test]
fn a_missing_recovery_closes_both_process_overlay_states() {
    let mut app = AppState::new("launch-background-safety");
    let _ = update(
        &mut app,
        AppMessage::Opened {
            opened: opened_fixture(),
            notice: None,
        },
    );
    let _ = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/processes".into())),
    );
    assert!(
        app.processes_open,
        "the process overlay was actually opened"
    );
    assert!(
        app.opened
            .as_ref()
            .expect("open session")
            .state
            .background()
            .overlay_open()
    );

    let _ = update(
        &mut app,
        AppMessage::BackgroundRecovered {
            session_id: "session-background-safety".into(),
            result: Err(OpenError::NotFound),
        },
    );
    assert!(app.session_gone);
    assert!(!app.processes_open);
    assert!(
        !app.opened
            .as_ref()
            .expect("retained gone session")
            .state
            .background()
            .overlay_open()
    );
}

#[test]
fn a_background_reply_from_an_older_connection_is_dropped() {
    let mut app = AppState::new("launch-background-safety");
    let _ = update(
        &mut app,
        AppMessage::Opened {
            opened: opened_fixture(),
            notice: None,
        },
    );
    let _ = update(
        &mut app,
        AppMessage::Link(LinkEvent::State(LinkState::Connected { generation: 2 })),
    );
    let session_id = SessionId::new("session-background-safety");
    let effects = update(
        &mut app,
        AppMessage::BackgroundDone {
            session_id: session_id.clone(),
            generation: 2,
            event: BackgroundEvent::BgCommand {
                text: "Reply with exactly: bg-ok".into(),
                now_ms: 1,
            },
        },
    );
    let request = effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Background {
                effect: BackgroundEffect::StartBackground { request, .. },
                ..
            } => Some(*request),
            _ => None,
        })
        .expect("the current connection starts a real background request");
    let before = app
        .opened
        .as_ref()
        .expect("open session")
        .state
        .background()
        .bg_tasks()
        .to_vec();
    assert!(matches!(before[0].state, BgState::Starting));
    let cells_before = app
        .opened
        .as_ref()
        .expect("open session")
        .state
        .cells()
        .len();
    let event = BackgroundEvent::BgAccepted {
        request,
        task_id: "bg_safety".into(),
        now_ms: 2,
    };
    let stale = update(
        &mut app,
        AppMessage::BackgroundDone {
            session_id: session_id.clone(),
            generation: 1,
            event: event.clone(),
        },
    );
    assert!(
        stale.is_empty(),
        "the stale reply cannot draw or schedule a call"
    );
    let state = &app.opened.as_ref().expect("open session").state;
    assert_eq!(state.background().bg_tasks(), before);
    assert_eq!(state.cells().len(), cells_before);

    let _ = update(
        &mut app,
        AppMessage::BackgroundDone {
            session_id,
            generation: 2,
            event,
        },
    );
    let state = &app.opened.as_ref().expect("open session").state;
    assert!(
        matches!(&state.background().bg_tasks()[0].state, BgState::Running { task_id, .. } if task_id == "bg_safety")
    );
    assert!(
        state.cells().len() > cells_before,
        "the same reply on the current connection is applied"
    );
}

#[test]
fn a_newer_gateway_gets_no_connect_notice_and_an_older_one_gets_one_once() {
    let newest_tested = hermes_contract::compat::CURRENT.newest_tested;
    let parts: Vec<u64> = newest_tested
        .strip_prefix('v')
        .unwrap_or(newest_tested)
        .split('.')
        .map(|part| part.parse::<u64>().expect("numeric version component"))
        .collect();
    let above = format!("{}.{}.{}", parts[0], parts[1], parts[2] + 1);
    let floor = hermes_contract::compat::CURRENT.floor;
    let floor_parts: Vec<u64> = floor
        .strip_prefix('v')
        .unwrap_or(floor)
        .split('.')
        .map(|part| part.parse::<u64>().expect("numeric floor component"))
        .collect();
    let below = if floor_parts[1] > 0 {
        format!("{}.{}.{}", floor_parts[0], floor_parts[1] - 1, 9)
    } else {
        format!("{}.{}.{}", floor_parts[0].saturating_sub(1), 99, 9)
    };
    let expected = format!(
        "This gateway runs Hermes {below}, older than {floor}, the oldest this Talaria was tested against, so some features may not work. See docs/compatibility.md."
    );

    let warnings = |state: &AppState| -> Vec<String> {
        state
            .opened
            .as_ref()
            .expect("open session")
            .state
            .cells()
            .iter()
            .filter_map(|cell| match cell {
                Cell::Notice(notice) if notice.kind == NoticeKind::Warning => {
                    Some(notice.text.clone())
                }
                _ => None,
            })
            .collect()
    };
    let connect = |app: &mut AppState, generation: u64| {
        let _ = update(
            app,
            AppMessage::Link(LinkEvent::State(LinkState::Connected { generation })),
        );
    };
    let open = |version: String, id: &str| {
        let mut app = AppState::new(id);
        app.gateway_version = Some(version);
        let _ = update(
            &mut app,
            AppMessage::Opened {
                opened: opened_fixture(),
                notice: None,
            },
        );
        app
    };

    let mut newer = open(above, "launch-connect-newer");
    connect(&mut newer, 1);
    connect(&mut newer, 2);
    assert_eq!(warnings(&newer), Vec::<String>::new());

    let mut older = open(below, "launch-connect-older");
    connect(&mut older, 1);
    assert_eq!(warnings(&older), vec![expected.clone()]);
    connect(&mut older, 2);
    assert_eq!(warnings(&older), vec![expected]);
}
