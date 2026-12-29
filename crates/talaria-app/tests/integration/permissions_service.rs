//! Tests 18 and 19 (#237): the permissions service wire shapes and failures.

use crate::mock_gateway;

use std::sync::Arc;
use std::time::Duration;

use hermes_client::{CallError, CallOptions, RpcError};
use hermes_contract::methods::canonical::config_get;
use hermes_contract::schemas::ConfigGetParams;
use mock_gateway::{Behavior, MockGateway};
use serde_json::{Value, json};
use talaria_app::permissions::PermissionsService;
use talaria_core::permissions::{ApprovalMode, CallFailure, PermissionsEffect, PermissionsInput};
use talaria_core::session::NoticeKind;

const SID: &str = "s-1";

fn get_params(key: &str, session: Option<&str>) -> ConfigGetParams {
    ConfigGetParams {
        cwd: None,
        key: key.to_owned(),
        profile: None,
        session_id: session.map(str::to_owned),
    }
}

#[tokio::test]
async fn wire_params_results_and_traps() {
    let (mock, client, _inbound) = MockGateway::start().await;
    let service = PermissionsService::new(Arc::new(client));

    // The profile read sends only the key and decodes the configured mode.
    let input = service
        .execute(PermissionsEffect::ReadProfileMode { generation: 0 })
        .await;
    assert_eq!(
        input,
        Some(PermissionsInput::ProfileModeRead {
            generation: 0,
            result: Ok(ApprovalMode::Manual),
        })
    );
    let frames = mock.requests("config.get");
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].params, json!({"key": "approvals.mode"}));
    mock.set_approvals_mode("smart");
    let input = service
        .execute(PermissionsEffect::ReadProfileMode { generation: 1 })
        .await;
    assert_eq!(
        input,
        Some(PermissionsInput::ProfileModeRead {
            generation: 1,
            result: Ok(ApprovalMode::Smart),
        })
    );

    // The bypass read names its session and decodes the stored bypass.
    let input = service
        .execute(PermissionsEffect::ReadSessionOff {
            session_id: SID.to_owned(),
            generation: 2,
        })
        .await;
    assert_eq!(
        input,
        Some(PermissionsInput::SessionOffRead {
            session_id: SID.to_owned(),
            generation: 2,
            result: Ok(false),
        })
    );
    let frames = mock.requests("config.get");
    assert_eq!(frames[2].params, json!({"session_id": SID, "key": "yolo"}));
    mock.set_session_bypass(SID, true);
    let input = service
        .execute(PermissionsEffect::ReadSessionOff {
            session_id: SID.to_owned(),
            generation: 3,
        })
        .await;
    assert_eq!(
        input,
        Some(PermissionsInput::SessionOffRead {
            session_id: SID.to_owned(),
            generation: 3,
            result: Ok(true),
        })
    );

    // The bypass write sends words and stores them.
    let input = service
        .execute(PermissionsEffect::SetSessionOff {
            session_id: SID.to_owned(),
            generation: 4,
            off: false,
        })
        .await;
    assert_eq!(
        input,
        Some(PermissionsInput::SessionOffSet {
            session_id: SID.to_owned(),
            generation: 4,
            sent: false,
            result: Ok(false),
        })
    );
    let frames = mock.requests("config.set");
    assert_eq!(frames.len(), 1);
    assert_eq!(
        frames[0].params,
        json!({"session_id": SID, "key": "yolo", "value": "0"})
    );
    let input = service
        .execute(PermissionsEffect::SetSessionOff {
            session_id: SID.to_owned(),
            generation: 5,
            off: true,
        })
        .await;
    assert_eq!(
        input,
        Some(PermissionsInput::SessionOffSet {
            session_id: SID.to_owned(),
            generation: 5,
            sent: true,
            result: Ok(true),
        })
    );
    let frames = mock.requests("config.set");
    assert_eq!(
        frames[1].params,
        json!({"session_id": SID, "key": "yolo", "value": "1"})
    );
    let input = service
        .execute(PermissionsEffect::ReadSessionOff {
            session_id: SID.to_owned(),
            generation: 6,
        })
        .await;
    assert_eq!(
        input,
        Some(PermissionsInput::SessionOffRead {
            session_id: SID.to_owned(),
            generation: 6,
            result: Ok(true),
        })
    );

    // The profile write sends the word without a session and stores it.
    let input = service
        .execute(PermissionsEffect::SetProfileMode {
            generation: 7,
            mode: ApprovalMode::Manual,
        })
        .await;
    assert_eq!(
        input,
        Some(PermissionsInput::ProfileModeSet {
            generation: 7,
            sent: ApprovalMode::Manual,
            result: Ok(ApprovalMode::Manual),
        })
    );
    let frames = mock.requests("config.set");
    assert_eq!(
        frames[2].params,
        json!({"key": "approvals.mode", "value": "manual"})
    );
    let input = service
        .execute(PermissionsEffect::ReadProfileMode { generation: 8 })
        .await;
    assert_eq!(
        input,
        Some(PermissionsInput::ProfileModeRead {
            generation: 8,
            result: Ok(ApprovalMode::Manual),
        })
    );

    // Notices and redraws need no call.
    let input = service
        .execute(PermissionsEffect::Notice {
            kind: NoticeKind::System,
            text: "shown".to_owned(),
        })
        .await;
    assert_eq!(input, None);
    let input = service.execute(PermissionsEffect::Redraw).await;
    assert_eq!(input, None);

    // No scope was ever sent, and neither trap ever fired.
    for frame in mock.seen() {
        if frame.method.as_deref() == Some("config.set") {
            assert!(
                frame.params.get("scope").is_none(),
                "a scope was sent: {}",
                frame.params
            );
        }
    }
    assert!(!mock.yolo_global_flip());
    assert!(!mock.yolo_toggle());
    mock.assert_no_violations();
}

fn rpc(code: i64, message: &str, reason: Option<&str>) -> CallError {
    CallError::Rpc(RpcError {
        code,
        message: message.to_owned(),
        reason: reason.map(str::to_owned),
        data: reason.map(|reason| json!({"reason": reason})),
    })
}

#[tokio::test]
async fn classify_every_call_error() {
    let (mock, client, _inbound) = MockGateway::start().await;
    let service = PermissionsService::new(Arc::new(client));

    // Calls that never left are not sent.
    assert_eq!(
        service.classify(&CallError::NotConnected),
        CallFailure::NotSent
    );
    assert_eq!(service.classify(&CallError::Encode), CallFailure::NotSent);
    assert_eq!(
        service.classify(&CallError::InvalidTimeout),
        CallFailure::NotSent
    );

    // A refusal that says why keeps those words, each as one line; one without them stays as it is.
    let refusal = |reason: &str, data: Value| {
        CallError::Rpc(RpcError {
            code: 4001,
            message: reason.to_owned(),
            reason: Some(reason.to_owned()),
            data: Some(data),
        })
    };
    let because = |field: Option<&str>, detail: &str| CallFailure::RefusedBecause {
        field: field.map(str::to_owned),
        detail: detail.to_owned(),
    };
    let managed = "managed by your administrator";
    for (data, failure) in [
        (
            json!({"detail": managed, "field": "approvals.mode", "reason": "permission_denied"}),
            because(Some("approvals.mode"), managed),
        ),
        (json!({"detail": managed}), because(None, managed)),
        (
            json!({"detail": "\u{1b}managed by\u{7} IT.\nCall them.", "field": 3}),
            because(None, "managed by IT"),
        ),
    ] {
        let error = refusal("permission_denied", data);
        assert_eq!(service.classify(&error), failure);
    }
    for (reason, data) in [
        ("permission_denied", json!({"field": "approvals.mode"})),
        ("permission_denied", json!({"detail": " \u{1b} "})),
        ("invalid_params", json!({"detail": managed})),
    ] {
        let failure = CallFailure::Refused {
            reason: reason.to_owned(),
            rpc_code: 4001,
            message: reason.to_owned(),
        };
        assert_eq!(service.classify(&refusal(reason, data)), failure);
    }

    // Refusals keep code, reason and message.
    for (error, failure) in [
        (
            rpc(4001, "permission_denied", Some("permission_denied")),
            CallFailure::Refused {
                reason: "permission_denied".to_owned(),
                rpc_code: 4001,
                message: "permission_denied".to_owned(),
            },
        ),
        (
            rpc(4001, "invalid_params", Some("invalid_params")),
            CallFailure::Refused {
                reason: "invalid_params".to_owned(),
                rpc_code: 4001,
                message: "invalid_params".to_owned(),
            },
        ),
        (
            rpc(4001, "storage_unavailable", Some("storage_unavailable")),
            CallFailure::Refused {
                reason: "storage_unavailable".to_owned(),
                rpc_code: 4001,
                message: "storage_unavailable".to_owned(),
            },
        ),
        (
            rpc(5001, "storage_unavailable", Some("storage_unavailable")),
            CallFailure::Refused {
                reason: "storage_unavailable".to_owned(),
                rpc_code: 5001,
                message: "storage_unavailable".to_owned(),
            },
        ),
        (
            rpc(-32601, "unknown method: config.get", Some("unknown_method")),
            CallFailure::Refused {
                reason: "unknown_method".to_owned(),
                rpc_code: -32601,
                message: "unknown method: config.get".to_owned(),
            },
        ),
        (
            rpc(-32602, "boom", None),
            CallFailure::Refused {
                reason: String::new(),
                rpc_code: -32602,
                message: "boom".to_owned(),
            },
        ),
    ] {
        assert_eq!(service.classify(&error), failure);
    }

    // A reply that never arrives, or arrives unreadable, is unknown or unreadable.
    let (quiet, quiet_client, _inbound) = MockGateway::start().await;
    let quiet_service = PermissionsService::new(Arc::new(quiet_client.clone()));
    quiet.set_behavior("config.get", Behavior::Silent);
    let error = quiet_client
        .call_with::<config_get::Marker>(
            get_params("approvals.mode", None),
            CallOptions {
                timeout: Some(Duration::from_millis(50)),
            },
        )
        .await
        .expect_err("a silent gateway times out");
    assert!(matches!(error, CallError::TimedOut { .. }));
    assert_eq!(quiet_service.classify(&error), CallFailure::Unknown);

    let (dropped, dropped_client, _inbound) = MockGateway::start().await;
    let dropped_service = PermissionsService::new(Arc::new(dropped_client.clone()));
    dropped.set_behavior("config.get", Behavior::DropAfterFrame);
    let error = dropped_client
        .call::<config_get::Marker>(get_params("approvals.mode", None))
        .await
        .expect_err("a dropped socket is unknown");
    assert!(matches!(error, CallError::Unknown { .. }));
    assert_eq!(dropped_service.classify(&error), CallFailure::Unknown);

    // A numeric value where a string/bool/null union belongs fails to decode as unreadable.
    let (mixed, mixed_client, _inbound) = MockGateway::start().await;
    let mixed_service = PermissionsService::new(Arc::new(mixed_client.clone()));
    mixed.queue_config_raw(
        "config.get",
        json!({"key": "yolo", "value": 42, "scope": "session"}),
    );
    let error = mixed_client
        .call::<config_get::Marker>(get_params("yolo", Some(SID)))
        .await
        .expect_err("a numeric value does not decode");
    assert!(matches!(error, CallError::BadResult { .. }));
    assert_eq!(mixed_service.classify(&error), CallFailure::Unreadable);

    // A boolean get result decodes under the v1.0.0 union but still counts as unreadable.
    mixed.queue_config_raw(
        "config.get",
        json!({"key": "yolo", "value": true, "scope": "session"}),
    );
    let input = mixed_service
        .execute(PermissionsEffect::ReadSessionOff {
            session_id: SID.to_owned(),
            generation: 0,
        })
        .await;
    assert_eq!(
        input,
        Some(PermissionsInput::SessionOffRead {
            session_id: SID.to_owned(),
            generation: 0,
            result: Err(CallFailure::Unreadable),
        })
    );

    // A boolean set result decodes but still counts as unreadable.
    mixed.queue_config_raw(
        "config.set",
        json!({"key": "yolo", "value": true, "scope": "session"}),
    );
    let input = mixed_service
        .execute(PermissionsEffect::SetSessionOff {
            session_id: SID.to_owned(),
            generation: 0,
            off: true,
        })
        .await;
    assert_eq!(
        input,
        Some(PermissionsInput::SessionOffSet {
            session_id: SID.to_owned(),
            generation: 0,
            sent: true,
            result: Err(CallFailure::Unreadable),
        })
    );

    mock.assert_no_violations();
    quiet.assert_no_violations();
    mixed.assert_no_violations();
}

mod permission_rules {
    use super::*;
    use crate::settings_service::rules_dashboard::{ALLOWED, BLOCKED, Dashboard, KEPT, ROUTE};
    use hermes_client::liveness::{LinkEvent, LinkState};
    use ratatui::{buffer::Buffer, layout::Rect};
    use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
    use talaria_app::launch::SessionRequest;
    use talaria_app::sessions::SessionService;
    use talaria_tui::{
        keys::{Key, KeyCode, KeyKind, Mods},
        permission_rules_view,
    };

    // Include directory timestamps to catch temporary files created and removed during a write.
    fn home_snapshot(
        home: &std::path::Path,
    ) -> Vec<(std::path::PathBuf, std::time::SystemTime, Vec<u8>)> {
        let mut files = vec![];
        let mut pending = vec![home.to_owned()];
        while let Some(path) = pending.pop() {
            let meta = std::fs::symlink_metadata(&path).unwrap();
            let bytes = if meta.is_dir() {
                pending.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
                Vec::new()
            } else {
                assert!(meta.is_file());
                std::fs::read(&path).unwrap()
            };
            files.push((path, meta.modified().unwrap(), bytes));
        }
        files.sort();
        files
    }

    struct Session {
        app: AppState,
        dashboard: Dashboard,
        service: PermissionsService,
        socket: MockGateway,
        _inbound: hermes_client::InboundStream,
        home: tempfile::TempDir,
    }

    impl Session {
        async fn new() -> Self {
            let home = tempfile::tempdir().unwrap();
            let mut app = AppState::new("0123456789abcdef");
            app.profile = "fixture".into();
            app.hermes_home = home.path().join(".hermes");
            let profile = app.hermes_home.join("profiles/fixture");
            std::fs::create_dir_all(&profile).unwrap();
            std::fs::write(profile.join("config.yaml"), "# unchanged\n").unwrap();
            let dashboard = Dashboard::new().await;
            let (socket, client, inbound) = MockGateway::start().await;
            let snapshot = mock_gateway::recorded_resume_snapshot();
            let session_id = snapshot["session_id"].as_str().unwrap().to_owned();
            socket.set_resume_snapshot(snapshot);
            let opened = SessionService::with_client("0123456789abcdef", client.clone())
                .open(SessionRequest::ById { session_id })
                .await
                .unwrap();
            update(
                &mut app,
                AppMessage::Opened {
                    opened,
                    notice: None,
                },
            );
            let service =
                PermissionsService::new(Arc::new(client)).with_settings(dashboard.settings.clone());
            Self {
                app,
                dashboard,
                service,
                socket,
                _inbound: inbound,
                home,
            }
        }

        async fn send(&mut self, message: AppMessage) {
            let before = home_snapshot(self.home.path());
            let mut pending = std::collections::VecDeque::from([message]);
            let mut replies = 0;
            while let Some(message) = pending.pop_front() {
                for effect in update(&mut self.app, message) {
                    match effect {
                        AppEffect::Permissions(effect) => {
                            replies += 1;
                            assert!(replies <= 8, "unexpected permissions retry loop");
                            assert!(!format!("{effect:?}").contains("configuration-canary"));
                            if let Some(reply) = self.service.execute(effect).await {
                                pending.push_back(AppMessage::Permissions(reply));
                            }
                        }
                        AppEffect::Settings {
                            effect: talaria_core::settings::SettingsEffect::Write { .. },
                            ..
                        }
                        | AppEffect::SetSessionOff { .. } => {
                            panic!("unexpected write outside the permissions service")
                        }
                        AppEffect::CommitLines(lines) | AppEffect::CommitUnrecordedLines(lines) => {
                            for line in lines {
                                assert!(!line.contains("canary"), "rule leaked into transcript");
                            }
                        }
                        _ => {}
                    }
                }
            }
            assert!(self.socket.requests("config.set").is_empty());
            assert_eq!(
                before,
                home_snapshot(self.home.path()),
                "Hermes home changed"
            );
        }

        async fn open(&mut self) {
            self.send(AppMessage::User(UserAction::Submit(
                "/permissions rules".into(),
            )))
            .await;
        }
    }

    #[tokio::test]
    async fn opening_rules_reads_the_dashboard_without_writing() {
        let mut session = Session::new().await;
        session.open().await;
        session.dashboard.assert_sequence(0, &["GET"]).await;
        session.dashboard.assert_saved(&ALLOWED).await;
    }

    impl Session {
        fn is_open(&self) -> bool {
            self.app.view().permission_rules.is_some()
        }

        fn screen(&self) -> String {
            let view = self.app.view();
            let rules = view.permission_rules.expect("permission rules view");
            assert!(!format!("{rules:?}").contains("configuration-canary"));
            let area = Rect::new(0, 0, 80, 30);
            let mut buffer = Buffer::empty(area);
            permission_rules_view::render(rules, area, &mut buffer);
            let text = buffer
                .content
                .chunks(80)
                .map(|row| {
                    row.iter()
                        .map(|cell| cell.symbol())
                        .collect::<String>()
                        .trim_end()
                        .to_owned()
                })
                .collect::<Vec<_>>()
                .join("\n");
            assert!(!text.contains("configuration-canary"));
            text
        }

        async fn press(&mut self, code: KeyCode) {
            let key = Key {
                code,
                mods: Mods::default(),
                kind: KeyKind::Press,
            };
            if let Some(input) = permission_rules_view::handle_key(key) {
                self.send(AppMessage::User(UserAction::PermissionRules(input)))
                    .await;
            }
        }

        async fn review(&mut self) {
            self.open().await;
            let list = self.screen();
            for expected in [
                "fixture",
                "first",
                "rule-canary",
                "blocked-canary",
                "/config",
            ] {
                assert!(list.contains(expected), "{list}");
            }
            assert!(list.to_lowercase().contains("session"), "{list}");
            self.press(KeyCode::Down).await;
            self.press(KeyCode::Char('x')).await;
            let review = self.screen().to_lowercase();
            for expected in ["rule-canary", "before", "after", "enter"] {
                assert!(review.contains(expected), "{review}");
            }
            assert!(review.contains('2') || review.contains("two"), "{review}");
            self.dashboard.assert_sequence(0, &["GET"]).await;
        }

        async fn confirm_once(&mut self) -> String {
            let start = self.dashboard.mock.requests().await.len();
            self.press(KeyCode::Enter).await;
            let result = self.screen().to_lowercase();
            self.press(KeyCode::Enter).await;
            self.press(KeyCode::Enter).await;
            self.dashboard
                .assert_sequence(start, &["GET", "PUT", "GET"])
                .await;
            result
        }
    }

    #[tokio::test]
    async fn escape_then_enter_twice_and_reopen_never_writes() {
        let mut session = Session::new().await;
        session.review().await;
        for code in [KeyCode::Esc, KeyCode::Enter, KeyCode::Enter] {
            session.press(code).await;
        }
        let list = session.screen();
        assert!(
            list.contains("blocked-canary") && list.contains("rule-canary"),
            "{list}"
        );
        session.dashboard.assert_sequence(0, &["GET"]).await;
        session.press(KeyCode::Esc).await;
        assert!(!session.is_open());
        session.open().await;
        session.press(KeyCode::Enter).await;
        assert!(session.screen().contains("rule-canary"));
        session.dashboard.assert_sequence(0, &["GET", "GET"]).await;
        session.dashboard.assert_saved(&ALLOWED).await;
    }

    #[tokio::test]
    async fn removal_keeps_the_reviewed_profile_and_only_removes_exact_duplicates() {
        let mut session = Session::new().await;
        session.review().await;
        session.dashboard.load_other_profile().await;
        let result = session.confirm_once().await;
        assert!(result.contains("removed"), "{result}");
        session.dashboard.assert_other_profile_still_active().await;
        session.dashboard.assert_saved(&KEPT).await;
    }

    #[tokio::test]
    async fn outside_change_before_confirmation_refuses_the_write() {
        let mut session = Session::new().await;
        session
            .dashboard
            .outside_edit("GET", "GET", &["newly-added", "rule-canary"])
            .await;
        session.review().await;
        session.press(KeyCode::Enter).await;
        let result = session.screen().to_lowercase();
        assert!(
            result.contains("changed") && result.contains("newly-added"),
            "{result}"
        );
        session.dashboard.assert_sequence(0, &["GET", "GET"]).await;
        session
            .dashboard
            .assert_saved(&["newly-added", "rule-canary"])
            .await;
    }

    #[tokio::test]
    async fn managed_rule_still_present_is_reported_without_retry() {
        let mut session = Session::new().await;
        session
            .dashboard
            .mock
            .managed_keys(["command_allowlist".into()])
            .await;
        session.review().await;
        let result = session.confirm_once().await;
        assert!(
            result.contains("still") && result.contains("report"),
            "{result}"
        );
        session.dashboard.assert_saved(&ALLOWED).await;
    }

    #[tokio::test]
    async fn outside_change_after_write_is_shown_without_retry() {
        let mut session = Session::new().await;
        session
            .dashboard
            .outside_edit("PUT", "GET", &["later-edit"])
            .await;
        session.review().await;
        let result = session.confirm_once().await;
        assert!(
            result.contains("changed") && result.contains("later-edit"),
            "{result}"
        );
        session.dashboard.assert_saved(&["later-edit"]).await;
    }

    #[tokio::test]
    async fn intervening_edit_overwritten_by_put_is_invisible_to_read_back() {
        let mut session = Session::new().await;
        session.review().await;
        session
            .dashboard
            .outside_edit("GET", "PUT", &["lost-addition"])
            .await;
        let result = session.confirm_once().await;
        assert!(result.contains("removed"), "{result}");
        session.dashboard.assert_saved(&KEPT).await;
    }

    #[tokio::test]
    async fn refused_write_is_read_back_without_retry() {
        let mut session = Session::new().await;
        session
            .dashboard
            .mock
            .fail_status("PUT", ROUTE, 403, Some("forbidden"))
            .await;
        session.review().await;
        let result = session.confirm_once().await;
        assert!(
            result.contains("refused") && result.contains("rule-canary"),
            "{result}"
        );
        session.dashboard.assert_saved(&ALLOWED).await;
    }

    #[tokio::test]
    async fn unauthorized_write_is_not_replayed_with_a_fresh_ticket() {
        let mut session = Session::new().await;
        session
            .dashboard
            .mock
            .fail_status("PUT", ROUTE, 401, None)
            .await;
        session.review().await;
        let result = session.confirm_once().await;
        assert!(
            result.contains("refused") && result.contains("unauthorized"),
            "{result}"
        );
        session.dashboard.assert_saved(&ALLOWED).await;
    }

    #[tokio::test]
    async fn reconnect_during_comparison_discards_the_pending_write() {
        let mut session = Session::new().await;
        session.review().await;
        let check = session.next_request().await;
        disconnect(&mut session.app);
        session.send(AppMessage::Permissions(check)).await;
        assert!(!session.is_open());
        session.dashboard.assert_sequence(0, &["GET", "GET"]).await;
    }

    impl Session {
        async fn next_request(&mut self) -> PermissionsInput {
            use talaria_core::permissions::permission_rules::RulesKey;
            let request = self.request(AppMessage::User(UserAction::PermissionRules(
                RulesKey::Enter,
            )));
            self.service.execute(request).await.unwrap()
        }

        fn request(&mut self, message: AppMessage) -> PermissionsEffect {
            update(&mut self.app, message)
                .into_iter()
                .find_map(|effect| match effect {
                    AppEffect::Permissions(request) => Some(request),
                    _ => None,
                })
                .unwrap()
        }
    }

    fn disconnect(app: &mut AppState) -> Vec<String> {
        let effects = update(
            app,
            AppMessage::Link(LinkEvent::State(LinkState::Reconnecting {
                attempt: 1,
                retry_in: Duration::from_secs(1),
                reason: "fixture".into(),
            })),
        );
        effects
            .into_iter()
            .flat_map(|effect| match effect {
                AppEffect::CommitLines(lines) => lines,
                _ => vec![],
            })
            .collect()
    }

    #[tokio::test]
    async fn reconnect_before_write_reply_reports_uncertainty_without_rule_text() {
        let mut session = Session::new().await;
        session.review().await;
        let check = session.next_request().await;
        let request = session.request(AppMessage::Permissions(check));
        let read_back = Arc::new(tokio::sync::Notify::new());
        let signal = read_back.clone();
        session.dashboard.mock.set_route("GET", ROUTE, move |_| {
            signal.notify_one();
            (
                200,
                json!({"command_allowlist": KEPT, "approvals": {"deny": BLOCKED}}),
            )
        });
        let (text, late) = {
            let write = session.service.execute(request);
            tokio::pin!(write);
            // Interrupt as the mock receives the read-back, before consuming its reply.
            let text = tokio::select! {
                biased;
                _ = read_back.notified() => disconnect(&mut session.app).join(" "),
                _ = &mut write => panic!("write finished without reading back"),
            };
            (text, write.await.unwrap())
        };
        assert!(
            text.contains("sent")
                && text.contains("could not be confirmed")
                && text.contains("/permissions rules")
                && !text.contains("canary"),
            "{text}"
        );
        session.send(AppMessage::Permissions(late)).await;
        assert!(!session.is_open());
        session
            .dashboard
            .assert_sequence(0, &["GET", "GET", "PUT", "GET"])
            .await;
    }

    #[tokio::test]
    async fn lost_reply_is_unconfirmed_even_when_the_write_took_effect() {
        let mut session = Session::new().await;
        session
            .dashboard
            .mock
            .drop_after_request("PUT", ROUTE)
            .await;
        session.review().await;
        let result = session.confirm_once().await;
        assert!(
            result.contains("not confirmed") || result.contains("unconfirmed"),
            "{result}"
        );
        session.dashboard.assert_saved(&KEPT).await;
    }

    #[tokio::test]
    async fn failed_read_back_never_reports_success_or_retries() {
        let mut session = Session::new().await;
        session.review().await;
        let reads = std::sync::atomic::AtomicUsize::new(0);
        session.dashboard.mock.set_route("GET", ROUTE, move |_| {
            if reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
                (
                    200,
                    json!({"command_allowlist": ALLOWED, "approvals": {"deny": BLOCKED}}),
                )
            } else {
                (503, json!({}))
            }
        });
        let result = session.confirm_once().await;
        assert!(
            result.contains("sent") && result.contains("read back"),
            "{result}"
        );
    }

    #[tokio::test]
    async fn missing_route_and_malformed_lists_expose_no_rules_and_cannot_write() {
        for response in [
            None,
            Some(json!({"command_allowlist": ["rule-canary", 3]})),
            Some(json!({"approvals": {"deny": ["blocked-canary", false]}})),
        ] {
            let mut session = Session::new().await;
            if let Some(patch) = response {
                session.dashboard.mock.merge_raw(&patch);
            } else {
                session
                    .dashboard
                    .mock
                    .fail_status("GET", ROUTE, 404, None)
                    .await;
            }
            session.open().await;
            let text = session.screen();
            assert!(
                !text.trim().is_empty() && !text.contains("canary"),
                "{text}"
            );
            session.press(KeyCode::Char('x')).await;
            session.press(KeyCode::Enter).await;
            session.dashboard.assert_sequence(0, &["GET"]).await;
        }
    }

    #[tokio::test]
    async fn remote_or_no_open_session_never_contacts_the_dashboard() {
        for remote in [true, false] {
            let mut session = Session::new().await;
            if remote {
                session.app.attached_to_remote_gateway();
            } else {
                session.app = AppState::new("0123456789abcdef");
            }
            session.open().await;
            let text = session.screen().to_lowercase();
            assert!(
                text.contains(if remote { "remote" } else { "session" }),
                "{text}"
            );
            assert!(!text.contains("canary"));
            session.press(KeyCode::Char('x')).await;
            session.press(KeyCode::Enter).await;
            session.dashboard.assert_sequence(0, &[]).await;
        }
    }

    #[tokio::test]
    async fn stale_reply_after_reopen_cannot_replace_the_current_list() {
        let mut session = Session::new().await;
        let effects = update(
            &mut session.app,
            AppMessage::User(UserAction::Submit("/permissions rules".into())),
        );
        let read = effects
            .into_iter()
            .find_map(|effect| match effect {
                AppEffect::Permissions(read) => Some(read),
                _ => None,
            })
            .expect("initial rules read");
        let stale = session.service.execute(read).await.expect("first reply");
        session.press(KeyCode::Esc).await;
        assert!(!session.is_open());
        session
            .dashboard
            .mock
            .merge_raw(&json!({"command_allowlist": ["new-list"]}));
        session.open().await;
        session.send(AppMessage::Permissions(stale)).await;
        let list = session.screen();
        assert!(
            list.contains("new-list") && !list.contains("rule-canary"),
            "{list}"
        );
        session.dashboard.assert_sequence(0, &["GET", "GET"]).await;
    }

    #[tokio::test]
    async fn connection_changes_discard_a_pending_review() {
        for state in [
            LinkState::Reconnecting {
                attempt: 1,
                retry_in: Duration::from_secs(1),
                reason: "fixture".into(),
            },
            LinkState::Closed,
        ] {
            let mut session = Session::new().await;
            session.review().await;
            session
                .send(AppMessage::Link(LinkEvent::State(state)))
                .await;
            assert!(!session.is_open());
            session.dashboard.assert_sequence(0, &["GET"]).await;
        }
    }

    #[tokio::test]
    async fn switching_session_or_profile_discards_the_review() {
        for change_profile in [false, true] {
            let mut session = Session::new().await;
            session.review().await;
            let mut opened = session.app.opened.clone().unwrap();
            if change_profile {
                session.app.profile = "other".into();
            } else {
                opened.session_id = "second-session".into();
                opened.stored_session_id.clone_from(&opened.session_id);
                opened.state = talaria_core::session::SessionState::empty(
                    talaria_core::session::SessionId::new(&opened.session_id),
                );
            }
            session
                .send(AppMessage::Opened {
                    opened,
                    notice: None,
                })
                .await;
            assert!(!session.is_open());
            session.dashboard.assert_sequence(0, &["GET"]).await;
        }
    }

    #[tokio::test]
    async fn sanitized_rule_is_rendered_in_full_only_during_review() {
        let mut session = Session::new().await;
        let rule = format!("prefix\u{1b}[31m{}-tail", "long".repeat(32));
        session
            .dashboard
            .mock
            .merge_raw(&json!({"command_allowlist": [rule]}));
        session.open().await;
        let list = session.screen();
        assert!(
            !list.contains('\u{1b}') && !list.contains("-tail"),
            "{list}"
        );
        assert!(list.contains('…') || list.contains("..."), "{list}");
        session.press(KeyCode::Delete).await;
        let review = session.screen();
        assert!(
            review.contains("prefix") && review.contains("-tail"),
            "{review}"
        );
        assert!(!review.contains('\u{1b}'));
        session.dashboard.assert_sequence(0, &["GET"]).await;
    }

    #[tokio::test]
    async fn empty_lists_have_no_removable_selection() {
        let mut session = Session::new().await;
        session
            .dashboard
            .mock
            .merge_raw(&json!({"command_allowlist": [], "approvals": {"deny": []}}));
        session.open().await;
        let list = session.screen().to_lowercase();
        assert!(
            list.contains("allowed") && list.contains("blocked"),
            "{list}"
        );
        assert!(
            list.contains("empty") || list.contains("none") || list.contains("no "),
            "{list}"
        );
        session.press(KeyCode::Delete).await;
        session.press(KeyCode::Enter).await;
        session.dashboard.assert_sequence(0, &["GET"]).await;
    }
}
