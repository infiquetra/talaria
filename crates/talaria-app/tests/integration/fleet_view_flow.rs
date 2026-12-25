//! Foreground rows, opening the overlay, a remapped key, and the frame budgets.

use crate::mock_gateway;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use mock_gateway::StandaloneGateway;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use talaria_app::app::{self, AppEffect, AppMessage, AppState, UserAction};
use talaria_app::config::parse;
use talaria_app::fleet_actions;
use talaria_core::directory::rows::RowKey;
use talaria_core::fleet::{FleetRow, ProfileStatus, RowState};
use talaria_core::fleet_view::{
    self, FleetViewEffect, FleetViewInput, FleetViewState, ReplyOutcome,
};
use talaria_tui::fleet_view::{FleetTheme, FleetView};
use talaria_tui::keys::{Action, Key, KeyContext, KeyMap};

const NOW: f64 = 1_792_700_000.0;

mod triage {
    use super::*;
    use crate::attention_fleet::triage_snapshot;
    use serde_json::{Value, json};
    use talaria_app::fleet::FleetNotice;
    use talaria_app::peek::{CardAnswer, PeekTimeouts};
    use talaria_core::fleet_view::{FleetAction, Focus};
    use talaria_core::session::{PromptKey, SessionId};

    const FIRST: Request = Request("fixture", "session-a", "approve-a", 3);
    const SECOND: Request = Request("fixture", "session-b", "approve-b", 7);
    const THIRD: Request = Request("fixture", "session-c", "approve-c", 11);
    const ALSO_FIRST: Request = Request("fixture", "session-a", "another", 3);

    #[tokio::test]
    async fn two_sessions_answer_only_their_own_waiting_request() {
        let mut pass = Pass::start(&[FIRST, SECOND]).await;
        pass.assert_armed(FIRST);
        pass.answer(FIRST, 0).await;
        pass.assert_wire(&[FIRST]);
        pass.assert_armed(SECOND);
        pass.answer(SECOND, 1).await;
        pass.assert_wire(&[FIRST, SECOND]);
        pass.assert_done();
    }

    #[tokio::test]
    async fn three_requests_advance_without_another_answer_key() {
        let requests = [FIRST, SECOND, THIRD];
        let mut pass = Pass::start(&requests).await;
        for (index, request) in requests.iter().enumerate() {
            pass.assert_armed(*request);
            pass.assert_wire(&requests[..index]);
            pass.answer(*request, index).await;
        }
        pass.assert_wire(&requests);
        pass.assert_done();
    }

    #[tokio::test]
    async fn manual_peeks_can_answer_both_profiles_without_a_pass() {
        let other = Request("default", "other-profile", "approve-b", 5);
        let requests = [FIRST, other];
        let mut pass = Pass::seeded(&requests);
        pass.publish(&requests, 1).await;
        pass.drive(AppMessage::User(UserAction::Submit("/fleet".into())))
            .await;
        for (index, request) in requests.into_iter().enumerate() {
            let open = pass.app.fleet.as_mut().unwrap().open_at(request.row());
            for effect in open {
                for input in fleet_actions::execute(&mut pass.app, effect).await {
                    pass.input(input).await;
                }
            }
            pass.next_frame().await;
            pass.input(FleetViewInput::Action(FleetAction::Answer))
                .await;
            pass.answer(request, index).await;
        }
        pass.assert_wire(&requests);
        assert_profile_links(&pass.gateway);
    }

    #[tokio::test]
    async fn profile_switch_binds_each_answer_to_its_own_link() {
        let other = Request("default", "other-profile", "approve-b", 5);
        let mut pass = Pass::start(&[FIRST, other]).await;
        pass.answer(FIRST, 0).await;
        pass.assert_wire(&[FIRST]);
        pass.answer(other, 1).await;
        pass.assert_wire(&[FIRST, other]);
        assert_profile_links(&pass.gateway);
    }

    fn assert_profile_links(gateway: &StandaloneGateway) {
        let responses = gateway.requests("approval.respond");
        assert_ne!(responses[0].connection, responses[1].connection);
        let tickets = gateway
            .ticket_records()
            .into_iter()
            .filter(|ticket| ticket.purpose == "interactive")
            .collect::<Vec<_>>();
        assert_eq!(tickets.len(), 2);
        for (index, home) in [
            gateway.home().join("profiles/fixture"),
            gateway.home().to_owned(),
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(tickets[index].scope, "profile");
            assert_eq!(tickets[index].profile_id, home.to_string_lossy());
            assert!(tickets[index].at <= responses[index].at);
        }
    }

    #[tokio::test]
    async fn another_open_prompt_on_the_same_row_cannot_be_answered_out_of_order() {
        let mut pass = Pass::start(&[FIRST, ALSO_FIRST]).await;
        let frame = pass.app.peek_frame.as_ref().unwrap();
        assert_eq!(frame.state.open_prompts().count(), 2);
        // A real, answerable approval on the same session and generation. Only
        // the pass knows that this is not the request currently being shown.
        pass.submit(ALSO_FIRST.prompt());
        assert!(
            pass.view()
                .notice()
                .is_some_and(|line| line.contains("No answer was sent"))
        );
        pass.flush_answers(FIRST).await;
        pass.assert_wire(&[]);
    }

    #[tokio::test]
    async fn live_masked_request_without_prompt_generation_sends_only_its_own_answer() {
        use talaria_app::prompts::MaskedTarget;
        use talaria_core::fleet::{NeedDetail, NeedSlot, NeedSummary};
        let mut pass = Pass::start(&[FIRST]).await;
        let id = pass
            .gateway
            .server_request_with(
                "sudo",
                json!({"session_id":FIRST.1, "command":"echo ready"}),
            )
            .await;
        let mut snapshot = triage_snapshot(&[(FIRST.row(), FIRST.2, FIRST.3)]);
        snapshot.version = 2;
        let item = &mut snapshot.queue[0];
        item.id.slot = NeedSlot::Masked(id.clone());
        item.execution_generation = None;
        item.detail = NeedDetail::Known(NeedSummary::Sudo);
        item.choices.clear();
        pass.drive(AppMessage::Fleet(FleetNotice::Changed(snapshot.into())))
            .await;
        assert_eq!(pass.view().focus(), &Focus::List);
        pass.next_frame().await;
        let request = &pass.app.peek_frame.as_ref().unwrap().masked[0];
        assert_eq!(request.id, id);
        let target = request.target();
        assert_eq!(pass.view().focus(), &Focus::Answer);
        let decline = |pass: &mut Pass, target| {
            let answer = CardAnswer::Masked {
                row: FIRST.row(),
                target: MaskedTarget::Live(target),
                value: String::new(),
            };
            app::apply_without_screen(
                &mut pass.app,
                AppMessage::User(UserAction::FleetAnswer(answer)),
            );
        };
        let mut stale = target.clone();
        stale.instance_id += 1;
        decline(&mut pass, stale);
        assert!(pass.view().triage_armed());
        decline(&mut pass, target.clone());
        assert!(!pass.view().triage_armed());
        decline(&mut pass, target);
        pass.effects(vec![AppEffect::FleetPeek(FleetViewEffect::ClosePeek)])
            .await;
        assert_eq!(pass.gateway.answers_for(&id).len(), 1);
        pass.assert_wire(&[]);
    }

    #[tokio::test]
    async fn masked_request_on_the_same_row_is_not_the_current_approval() {
        use talaria_app::prompts::MaskedTarget;
        let mut pass = Pass::start(&[FIRST, SECOND]).await;
        let id = pass
            .gateway
            .server_request_with(
                "sudo",
                json!({"session_id":FIRST.1, "command":"echo ready"}),
            )
            .await;
        pass.next_frame().await;
        let frame = pass.app.peek_frame.as_ref().unwrap();
        let target = frame.masked.first().expect("live masked request").target();
        let answer = CardAnswer::Masked {
            row: FIRST.row(),
            target: MaskedTarget::Live(target),
            value: String::new(),
        };
        app::apply_without_screen(
            &mut pass.app,
            AppMessage::User(UserAction::FleetAnswer(answer)),
        );
        // The detach reply is a round trip on the same socket. It also
        // flushes any response to the server request before we count it.
        pass.effects(vec![AppEffect::FleetPeek(FleetViewEffect::ClosePeek)])
            .await;
        assert_eq!(pass.gateway.requests("session.detach").len(), 1);
        assert!(
            pass.gateway.answers_for(&id).is_empty(),
            "a decline is also an answer"
        );
        pass.assert_wire(&[]);
    }

    #[tokio::test]
    async fn same_row_waits_for_fresh_prompt_state_and_never_repeats_an_answer() {
        let mut pass = Pass::start(&[FIRST, ALSO_FIRST]).await;
        pass.assert_armed(FIRST);
        pass.submit(FIRST.prompt());
        pass.gateway.wait_for_request("approval.respond", 0).await;
        let mut effects = pass.frame_effects().await;
        // The queue loses the first prompt while the second is still open.
        let mut snapshot = triage_snapshot(&[(ALSO_FIRST.row(), ALSO_FIRST.2, ALSO_FIRST.3)]);
        snapshot.version = 2;
        effects.extend(app::update(
            &mut pass.app,
            AppMessage::Fleet(FleetNotice::Changed(snapshot.into())),
        ));
        assert_eq!(
            pass.view().focus(),
            &Focus::List,
            "the previous status cannot arm a new prompt"
        );
        assert!(effects.iter().any(|effect| matches!(effect, AppEffect::FleetPeek(FleetViewEffect::OpenPeek(row)) if row == &FIRST.row())));
        pass.gateway.add_session_snapshot(ALSO_FIRST.snapshot());
        pass.effects(effects).await;
        assert_eq!(
            pass.view().focus(),
            &Focus::List,
            "a row status alone cannot arm a prompt"
        );
        pass.next_frame().await;
        pass.assert_armed(ALSO_FIRST);
        pass.submit(FIRST.prompt());
        pass.flush_answers(ALSO_FIRST).await;
        pass.assert_wire(&[FIRST]);
        pass.submit(ALSO_FIRST.prompt());
        pass.flush_answers(ALSO_FIRST).await;
        pass.assert_wire(&[FIRST, ALSO_FIRST]);
    }

    #[tokio::test]
    async fn foreground_is_never_peeked_and_a_placeholder_cannot_answer() {
        use talaria_core::fleet::{NeedDetail, NeedSlot};
        let mut pass = Pass::seeded(&[FIRST, SECOND, THIRD]);
        let mut pending = triage_snapshot(&[
            (FIRST.row(), FIRST.2, FIRST.3),
            (SECOND.row(), SECOND.2, SECOND.3),
            (THIRD.row(), THIRD.2, THIRD.3),
        ]);
        pending.rows[0].foreground = true;
        pending.queue[0].foreground = true;
        pending.queue[1].exact = false;
        pending.queue[1].execution_generation = None;
        pending.queue[1].id.slot = NeedSlot::Waiting;
        pending.queue[1].detail = NeedDetail::Waiting;
        pass.drive(AppMessage::Fleet(FleetNotice::Changed(pending.into())))
            .await;
        pass.drive(AppMessage::AttentionNext).await;
        assert_eq!(pass.view().cursor(), Some(&SECOND.row()));
        if pass.view().peek().is_some() {
            pass.next_frame().await;
        }
        assert_eq!(pass.view().focus(), &Focus::List);
        pass.input(FleetViewInput::Action(FleetAction::PageDown))
            .await;
        assert_eq!(pass.view().peek().unwrap().0, &THIRD.row());
        pass.next_frame().await;
        pass.assert_armed(THIRD);
        assert!(
            !pass
                .gateway
                .requests("session.resume")
                .iter()
                .any(|call| call.params["session_id"] == FIRST.1)
        );
        pass.assert_wire(&[]);
    }

    #[tokio::test]
    async fn skips_and_escape_leave_every_request_unanswered() {
        let mut pass = Pass::start(&[FIRST, SECOND, THIRD]).await;
        for next in [SECOND, THIRD] {
            pass.input(FleetViewInput::Action(FleetAction::PageDown))
                .await;
            assert_eq!(pass.view().peek().unwrap().0, &next.row());
            pass.next_frame().await;
            pass.assert_armed(next);
        }
        pass.input(FleetViewInput::Escape).await;
        assert_eq!(pass.view().focus(), &Focus::List);
        pass.assert_wire(&[]);
    }

    #[tokio::test]
    async fn ended_session_advances_and_late_frames_cannot_replace_the_new_card() {
        let mut pass = Pass::start(&[FIRST, SECOND]).await;
        let previous = pass.app.peek_frame.clone().unwrap();
        pass.publish(&[SECOND], 2).await;
        assert_eq!(pass.view().peek().unwrap().0, &SECOND.row());
        assert!(pass.view().notice().is_some());
        pass.next_frame().await;
        pass.assert_armed(SECOND);
        pass.input(FleetViewInput::Peek {
            key: FIRST.row(),
            status: fleet_view::PeekStatus::Open {
                has_open_prompt: true,
                running: true,
            },
        })
        .await;
        pass.drive(AppMessage::Peek(fleet_actions::PeekReport::Frame(
            Box::new(previous),
        )))
        .await;
        pass.assert_armed(SECOND);
        pass.assert_wire(&[]);
    }

    #[tokio::test]
    async fn timed_out_prompt_leaves_a_live_session_without_sending_an_answer() {
        let mut pass = Pass::seeded(&[FIRST, SECOND]);
        let mut snapshot = triage_snapshot(&[
            (FIRST.row(), FIRST.2, FIRST.3),
            (SECOND.row(), SECOND.2, SECOND.3),
        ]);
        snapshot.queue[0].since = snapshot.as_of;
        snapshot.queue[0].timeout_s = Some(30.0);
        pass.drive(AppMessage::Fleet(FleetNotice::Changed(
            snapshot.clone().into(),
        )))
        .await;
        pass.drive(AppMessage::AttentionNext).await;
        pass.next_frame().await;
        // Hermes reports the timeout by withdrawing the request. The same
        // session remains live and the old peek can still show its card.
        snapshot.as_of += 31.0;
        snapshot.version += 1;
        snapshot.queue.remove(0);
        snapshot.rows[0].state = RowState::Working;
        snapshot.counts.needs_you -= 1;
        snapshot.counts.needs_you_items -= 1;
        snapshot.counts.working += 1;
        pass.drive(AppMessage::Fleet(FleetNotice::Changed(snapshot.into())))
            .await;
        assert_eq!(pass.view().peek().unwrap().0, &SECOND.row());
        assert!(pass.view().notice().is_some());
        pass.next_frame().await;
        pass.assert_armed(SECOND);
        pass.assert_wire(&[]);
    }

    #[tokio::test]
    async fn another_client_settles_the_current_approval_without_a_local_answer() {
        let mut pass = Pass::start(&[FIRST, SECOND]).await;
        pass.gateway.approval_settled(FIRST.2, FIRST.3).await;
        pass.next_frame().await;
        assert_eq!(pass.view().peek().unwrap().0, &SECOND.row());
        assert!(pass.view().notice().is_some());
        pass.next_frame().await;
        pass.assert_armed(SECOND);
        pass.assert_wire(&[]);
    }

    #[tokio::test]
    async fn stale_session_generation_or_prompt_and_duplicate_presses_never_send_twice() {
        let mut pass = Pass::start(&[FIRST, SECOND]).await;
        pass.assert_armed(FIRST);
        for session in [FIRST.1, SECOND.1] {
            for prompt in [FIRST.2, SECOND.2] {
                for generation in [FIRST.3, SECOND.3] {
                    let key = Request("fixture", session, prompt, generation).prompt();
                    if key != FIRST.prompt() {
                        pass.submit(key);
                    }
                }
            }
        }
        pass.flush_answers(FIRST).await;
        pass.assert_wire(&[]);
        pass.assert_armed(FIRST);
        pass.submit(FIRST.prompt());
        pass.submit(FIRST.prompt());
        pass.flush_answers(FIRST).await;
        pass.assert_wire(&[FIRST]);
    }

    #[derive(Clone, Copy, Debug)]
    struct Request(&'static str, &'static str, &'static str, i64);

    impl Request {
        fn row(self) -> RowKey {
            key(self.0, self.1)
        }

        fn prompt(self) -> PromptKey {
            PromptKey {
                session_id: SessionId::new(self.1),
                prompt_id: self.2.into(),
                execution_generation: self.3,
            }
        }

        fn snapshot(self) -> Value {
            let mut value = mock_gateway::data_snapshot("open_approval.json");
            value["session_id"] = json!(self.1);
            value["stored_session_id"] = json!(self.1);
            value["running"] = json!(true);
            value["execution_generation"] = json!(self.3);
            value["prompts"][0]["session_id"] = json!(self.1);
            value["prompts"][0]["prompt_id"] = json!(self.2);
            value["prompts"][0]["execution_generation"] = json!(self.3);
            value
        }
    }

    struct Pass {
        app: AppState,
        reports: tokio::sync::mpsc::UnboundedReceiver<AppMessage>,
        gateway: StandaloneGateway,
        _home: tempfile::TempDir,
    }

    impl Pass {
        fn seeded(requests: &[Request]) -> Self {
            let home = tempfile::tempdir().unwrap();
            let gateway = StandaloneGateway::start(home.path());
            let mut app = AppState::new("triage");
            app.hermes_home = home.path().to_owned();
            app.profile = "fixture".into();
            app.peek_timeouts = PeekTimeouts::scaled_for_tests();
            let (sender, reports) = tokio::sync::mpsc::unbounded_channel();
            app.sender = Some(sender);
            let mut snapshots = BTreeMap::new();
            for request in requests {
                let snapshot = snapshots.entry(request.1).or_insert_with(|| {
                    let mut value = request.snapshot();
                    value["prompts"] = json!([]);
                    value
                });
                snapshot["prompts"]
                    .as_array_mut()
                    .unwrap()
                    .push(request.snapshot()["prompts"][0].clone());
            }
            for snapshot in snapshots.into_values() {
                gateway.add_session_snapshot(snapshot);
            }
            Self {
                app,
                reports,
                gateway,
                _home: home,
            }
        }

        async fn start(requests: &[Request]) -> Self {
            let mut pass = Self::seeded(requests);
            pass.publish(requests, 1).await;
            pass.drive(AppMessage::AttentionNext).await;
            pass.next_frame().await;
            pass
        }

        async fn next_frame(&mut self) {
            let effects = self.frame_effects().await;
            self.effects(effects).await;
        }

        async fn frame_effects(&mut self) -> Vec<AppEffect> {
            tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    let message = self.reports.recv().await.expect("worker still running");
                    if matches!(
                        &message,
                        AppMessage::Peek(fleet_actions::PeekReport::Frame(_))
                    ) {
                        break app::update(&mut self.app, message);
                    }
                    self.drive(message).await;
                }
            })
            .await
            .expect("worker published the new prompt state")
        }

        async fn publish(&mut self, requests: &[Request], version: u64) {
            let needs = requests
                .iter()
                .map(|req| (req.row(), req.2, req.3))
                .collect::<Vec<_>>();
            let mut snapshot = triage_snapshot(&needs);
            snapshot.version = version;
            self.drive(AppMessage::Fleet(FleetNotice::Changed(snapshot.into())))
                .await;
        }

        fn view(&self) -> &FleetViewState {
            self.app.fleet.as_ref().expect("fleet stays open")
        }

        async fn input(&mut self, input: FleetViewInput) {
            self.drive(AppMessage::FleetView(input)).await;
        }

        async fn drive(&mut self, message: AppMessage) {
            let effects = app::update(&mut self.app, message);
            self.effects(effects).await;
        }

        async fn effects(&mut self, effects: Vec<AppEffect>) {
            let mut pending = std::collections::VecDeque::from(effects);
            while let Some(effect) = pending.pop_front() {
                match effect {
                    AppEffect::OpenFleetViewAt(row) => {
                        pending.extend(app::update(&mut self.app, AppMessage::FleetOpenAt(row)));
                    }
                    AppEffect::FleetPeek(effect) => {
                        let inputs = tokio::time::timeout(
                            Duration::from_secs(10),
                            fleet_actions::execute(&mut self.app, effect),
                        )
                        .await
                        .expect("peek completed");
                        for input in inputs {
                            pending
                                .extend(app::update(&mut self.app, AppMessage::FleetView(input)));
                        }
                    }
                    AppEffect::FleetAnswer(_) | AppEffect::FleetVoiceAnswer { .. } => {
                        panic!("automatic answer")
                    }
                    _ => {}
                }
            }
        }

        fn assert_armed(&self, request: Request) {
            assert_eq!(
                self.view().focus(),
                &Focus::Answer,
                "expected {request:?} without another key"
            );
            assert_eq!(self.view().peek().unwrap().0, &request.row());
            let frame = self.app.peek_frame.as_ref().expect("live worker frame");
            assert_eq!(frame.key, request.row());
            assert!(
                frame
                    .state
                    .open_prompts()
                    .any(|prompt| prompt.key == request.prompt())
            );
        }

        fn submit(&mut self, key: PromptKey) {
            let answer = CardAnswer::Approve {
                key,
                choice: "deny".into(),
                note: None,
            };
            app::apply_without_screen(
                &mut self.app,
                AppMessage::User(UserAction::FleetAnswer(answer)),
            );
        }

        // The worker serializes jobs. Reopening the current row is a no-op
        // and its reply proves all preceding answers have finished.
        async fn flush_answers(&mut self, request: Request) {
            let before = self.gateway.requests("session.resume").len();
            let result =
                fleet_actions::execute(&mut self.app, FleetViewEffect::OpenPeek(request.row()))
                    .await;
            assert!(matches!(
                result.as_slice(),
                [FleetViewInput::Peek {
                    status: fleet_view::PeekStatus::Open { .. },
                    ..
                }]
            ));
            assert_eq!(self.gateway.requests("session.resume").len(), before);
        }

        async fn answer(&mut self, request: Request, index: usize) {
            self.assert_armed(request);
            let key = self
                .app
                .peek_frame
                .as_ref()
                .unwrap()
                .state
                .open_prompts()
                .next()
                .unwrap()
                .key
                .clone();
            assert_eq!(key, request.prompt());
            self.submit(key);
            self.gateway
                .wait_for_request("approval.respond", index)
                .await;
            self.next_frame().await;
            if self
                .view()
                .peek()
                .is_some_and(|(row, _)| *row != request.row())
            {
                self.next_frame().await;
            }
        }

        fn assert_wire(&self, requests: &[Request]) {
            let responses = self.gateway.requests("approval.respond");
            assert_eq!(responses.len(), requests.len());
            for (frame, request) in responses.iter().zip(requests) {
                assert_eq!(
                    frame.params,
                    json!({"session_id":request.1, "prompt_id":request.2, "execution_generation":request.3, "choice":"deny"})
                );
                let resume = self
                    .gateway
                    .requests("session.resume")
                    .into_iter()
                    .find(|call| call.params["session_id"] == request.1)
                    .expect("peeked session");
                assert_eq!(frame.connection, resume.connection);
            }
            assert!(self.gateway.requests("clarify.respond").is_empty());
            self.gateway.assert_no_violations();
        }

        fn assert_done(&self) {
            assert_eq!(self.view().focus(), &Focus::List);
            assert!(self.view().peek().is_none());
            assert_eq!(
                self.view().notice(),
                Some("Nothing in the background needs you.")
            );
        }
    }
}

fn key(profile: &str, id: &str) -> RowKey {
    RowKey {
        profile: profile.to_owned(),
        session_id: id.to_owned(),
    }
}

fn foreground_row() -> FleetRow {
    FleetRow {
        context: Default::default(),
        terminal_location: None,
        key: key("fixture", "s-front"),
        title: "compile".to_owned(),
        model: Some("ollama-cloud/minimax-m3.1-flash".to_owned()),
        source: Some("tui".to_owned()),
        started_at: Some(NOW - 30.0),
        message_count: 2,
        state: RowState::Working,
        state_since: NOW - 10.0,
        outcome: None,
        foreground: true,
        subscribed: true,
        stale: false,
        gone: false,
        unlisted: false,
        activity: Some("compiling".to_owned()),
        cost_usd: None,
        backend: talaria_core::fleet::FleetBackend::Hermes,
        agent: None,
        occupancy: None,
        cost: None,
    }
}

fn committed(effects: &[AppEffect]) -> String {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::CommitLines(lines) => Some(lines.join("\n")),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// An app whose foreground session `s-front` (running) is open on a link to the mock, and the
/// link's events, which must stay open while the link is used.
async fn app_with_foreground(
    gateway: &StandaloneGateway,
    home: &std::path::Path,
) -> (
    AppState,
    tokio::sync::mpsc::Receiver<hermes_client::liveness::LinkEvent>,
) {
    let mut snapshot = mock_gateway::data_snapshot("running_turn.json");
    snapshot["session_id"] = serde_json::json!("s-front");
    snapshot["stored_session_id"] = serde_json::json!("s-front");
    gateway.add_session_snapshot(snapshot);
    let launch = talaria_app::launch::Launch {
        mode: talaria_app::launch::StartMode::New,
        model: None,
        provider: None,
        effort: None,
        profile: "fixture".to_owned(),
        folder: std::path::PathBuf::from("."),
        record: None,
        bench_replay: None,
        no_ensure: true,
    };
    let connection = talaria_app::connection::ConnectionService::open(&launch, home, None)
        .await
        .unwrap_or_else(|_| panic!("the foreground link did not open"));
    let service =
        talaria_app::sessions::SessionService::with_client("launch", connection.link.client());
    let opened = service
        .open(talaria_app::launch::SessionRequest::ById {
            session_id: "s-front".to_owned(),
        })
        .await
        .unwrap_or_else(|_| panic!("the foreground session did not open"));
    let mut app = AppState::new("launch");
    app.profile = "fixture".to_owned();
    let _ = app::update(
        &mut app,
        AppMessage::Opened {
            opened,
            notice: None,
        },
    );
    app.set_session_service(service, connection.link);
    (app, connection.inbound)
}

#[tokio::test]
async fn foreground_row_uses_foreground_paths() {
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    let (mut app, _events) = app_with_foreground(&gateway, home.path()).await;
    let row = foreground_row();
    let resumes_before = gateway.requests("session.resume").len();
    let inputs = fleet_actions::execute(
        &mut app,
        FleetViewEffect::SendReply {
            key: row.key.clone(),
            text: "hello from the foreground".to_owned(),
        },
    )
    .await;
    assert!(
        inputs.iter().any(|input| matches!(
            input,
            FleetViewInput::ReplyDone {
                outcome: ReplyOutcome::Sent | ReplyOutcome::Queued,
                ..
            }
        )),
        "the foreground reply was not sent on the foreground path: {inputs:?}"
    );
    let submits = gateway.requests("prompt.submit");
    assert_eq!(submits.len(), 1, "the foreground reply was sent once");
    assert_eq!(
        submits[0].connection,
        gateway.requests("session.resume")[0].connection,
        "the reply went out on the foreground link"
    );
    assert_eq!(
        gateway.requests("session.resume").len(),
        resumes_before,
        "the foreground row resumed a second time"
    );
    let peeked = fleet_actions::execute(&mut app, FleetViewEffect::OpenPeek(row.key.clone())).await;
    assert!(
        matches!(peeked.as_slice(), [FleetViewInput::Peek { .. }]),
        "the foreground peek reads the foreground state: {peeked:?}"
    );
    assert_eq!(gateway.requests("session.resume").len(), resumes_before);
    let stopped = fleet_actions::execute(&mut app, FleetViewEffect::Stop(row.key.clone())).await;
    assert!(!stopped.is_empty(), "the foreground stop sent nothing");
    assert_eq!(
        gateway.requests("session.interrupt").len(),
        1,
        "the foreground stop went out on the foreground link"
    );
    let answer = fleet_actions::execute(&mut app, FleetViewEffect::Close).await;
    assert!(
        answer
            .iter()
            .any(|input| matches!(input, FleetViewInput::PeekClosed)),
        "answer on the foreground row should close the overlay, saw {answer:?}"
    );
    assert!(
        !app.switching,
        "closing the overlay from an answer switched sessions"
    );
}

#[tokio::test]
async fn enter_closes_peek_then_switches() {
    let mut app = AppState::new("launch");
    let target = key("fixture", "s-other");
    let inputs = fleet_actions::execute(&mut app, FleetViewEffect::Open(target.clone())).await;
    assert!(
        inputs
            .iter()
            .any(|input| matches!(input, FleetViewInput::PeekClosed)),
        "enter did not close the peek before switching: {inputs:?}"
    );
    assert!(app.switching, "enter did not switch to the row");
}

#[tokio::test]
async fn fleet_disabled_and_arguments_open_nothing() {
    let mut app = AppState::new("launch");
    let argued = app::update(
        &mut app,
        AppMessage::User(UserAction::Submit("/fleet now".to_owned())),
    );
    let argued_text = committed(&argued);
    assert!(
        argued_text.contains("/fleet takes no arguments."),
        "argument notice was `{argued_text}`"
    );
    app.fleet_enabled = false;
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    let disabled = app::update(
        &mut app,
        AppMessage::User(UserAction::Submit("/fleet".to_owned())),
    );
    let text = committed(&disabled);
    assert!(
        text.contains("The fleet view is off: [fleet] enabled = false in Talaria's configuration."),
        "disabled notice was `{text}`"
    );
    assert_eq!(
        gateway.frame_count(),
        0,
        "a disabled fleet view opened a connection"
    );
    assert!(
        disabled
            .iter()
            .all(|effect| !matches!(effect, AppEffect::Redraw))
    );
}

#[tokio::test]
async fn remapped_fleet_key_works_and_footer_shows_it() {
    let loaded = parse("[keys]\nfleet_peek = [\"p\"]\n");
    assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
    let (map, notices) = KeyMap::from_entries(&loaded.config.keys);
    assert!(notices.is_empty(), "{notices:?}");
    let pressed = Key::from(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE));
    assert_eq!(
        map.resolve(&pressed, KeyContext::Fleet),
        Some(Action::FleetPeek)
    );

    let mut state = FleetViewState::new(None, NOW);
    fleet_view::update(
        &mut state,
        FleetViewInput::Snapshot {
            version: 1,
            rows: vec![foreground_row()],
            queue: Vec::new(),
            profiles: vec![(
                "fixture".to_owned(),
                ProfileStatus::Listed { truncated: false },
            )],
            scope_note: None,
            link_note: None,
        },
        8,
    );
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("terminal");
    terminal
        .draw(|frame| {
            FleetView::draw(
                &state,
                None,
                frame.area(),
                frame.buffer_mut(),
                // The footer names the keys the operator bound.
                &FleetTheme::with_key_map(&map),
            );
        })
        .expect("draw");
    let buffer = terminal.backend().buffer().clone();
    let screen: String = (0..24)
        .map(|y| (0..80).map(|x| buffer[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        screen.contains("p peek"),
        "the footer does not show the bound peek key"
    );
    let _ = BTreeMap::<String, Vec<String>>::new();
}

/// A fleet overlay frame shows the list, the loading line, or the too-small line.
/// The app loop's ordinary redraw is not that frame.
fn overlay_frame(app: &AppState) -> bool {
    let view = app.view();
    let Some(state) = view.fleet else {
        return false;
    };
    let mut terminal = Terminal::new(TestBackend::new(160, 48)).expect("terminal");
    terminal
        .draw(|frame| {
            FleetView::draw(
                state,
                None,
                frame.area(),
                frame.buffer_mut(),
                &FleetTheme::default(),
            );
        })
        .expect("draw");
    let buffer = terminal.backend().buffer().clone();
    let screen: String = (0..48)
        .map(|y| {
            (0..160)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    screen.contains("Fleet ·")
        || screen.contains("Looking for sessions")
        || screen.contains("Window too small")
}

#[tokio::test]
async fn first_frame_within_50ms_without_network() {
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    let budget = Duration::from_millis(50);
    let (took, app) = crate::stopwatch::best_of(budget, || {
        let mut app = AppState::new("launch");
        let _effects = app::update(
            &mut app,
            AppMessage::User(UserAction::Submit("/fleet".to_owned())),
        );
        app
    });
    assert!(overlay_frame(&app), "no overlay frame");
    assert!(took <= budget, "the first frame took {took:?}");
    assert_eq!(
        gateway.frame_count(),
        0,
        "the first frame waited on the network"
    );
}

#[tokio::test]
async fn idle_and_streaming_frame_counts() {
    let mut app = AppState::new("launch");
    let _effects = app::update(
        &mut app,
        AppMessage::User(UserAction::Submit("/fleet".to_owned())),
    );
    assert!(overlay_frame(&app), "no overlay frame");
    let mut frames = 1u32;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(1) {
        let more = app::update(&mut app, AppMessage::Tick { now_ms: 0 });
        if more
            .iter()
            .any(|effect| matches!(effect, AppEffect::Redraw))
        {
            frames += 1;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        frames, 1,
        "an idle overlay drew {frames} frames in one second"
    );
    let mut burst = 0u32;
    let burst_started = Instant::now();
    while burst_started.elapsed() < Duration::from_secs(1) {
        let more = app::update(&mut app, AppMessage::Tick { now_ms: 0 });
        if more
            .iter()
            .any(|effect| matches!(effect, AppEffect::Redraw))
        {
            burst += 1;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        burst <= 30,
        "a streaming peek drew {burst} frames in one second"
    );
}
