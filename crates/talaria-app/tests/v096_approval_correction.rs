//! Approval correction is a keyed operation. Drive the public card and application entry points.

#[path = "support/mock_gateway.rs"]
mod mock_gateway;

use std::future::{Future, ready};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hermes_client::liveness::{LinkEvent, LinkState};
use mock_gateway::{SESSION_ID, StandaloneGateway};
use ratatui::{buffer::Buffer, layout::Rect};
use serde_json::{Value, json};
use talaria_app::app::{
    AppEffect, AppMessage, AppState, ComposerDeadline, RunSetup, Screen, StatusHost, UserAction,
    View, run, update,
};
use talaria_app::context::ContextBlock;
use talaria_app::launch::{Launch, StartMode};
use talaria_app::sessions::OpenedSession;
use talaria_core::configure::{ConfigureInput, ConfigureKey};
use talaria_core::fleet_view::FleetViewInput;
use talaria_core::queue::{AdmissionId, InFlight, QueueAction};
use talaria_core::session::{Cell, PromptKey, SessionId};
use talaria_tui::keys::{Key, KeyCode, KeyKind, Mods};
use talaria_tui::live::LiveSection;
use talaria_tui::prompts::{KeyOutcome, PromptIntent, PromptStack};
use tokio::sync::{Notify, mpsc};

const ID: &str = "original-approval";
const NEXT: &str = "replacement-approval";
const OTHER: &str = "other-session";
const GEN: i64 = 5;
const TEXT: &str = "private correction 東京🦀";
const OCCUPIED: &str = "unrelated unsent draft";

fn snapshot(session: &str, prompt: &str, generation: i64, choices: &[&str]) -> Value {
    let mut value = mock_gateway::recorded_create_snapshot();
    value["session_id"] = json!(session);
    value["stored_session_id"] = json!(format!("stored-{session}"));
    value["running"] = json!(true);
    value["revision"] = json!(1);
    value["replay_epoch"] = json!("approval-oracle");
    value["last_sequence"] = json!(0);
    value["execution_generation"] = json!(generation);
    value["prompts"] = json!([{
        "kind": "approval", "prompt_id": prompt, "execution_generation": generation,
        "command": "list fixtures", "choices": choices,
    }]);
    value
}

fn opened(session: &str, prompt: &str, generation: i64, choices: &[&str]) -> OpenedSession {
    OpenedSession::from_snapshot(
        serde_json::from_value(snapshot(session, prompt, generation, choices)).unwrap(),
    )
}

fn key() -> PromptKey {
    PromptKey {
        session_id: SessionId::new(SESSION_ID),
        prompt_id: ID.into(),
        execution_generation: GEN,
    }
}

fn correction() -> UserAction {
    UserAction::CorrectApproval {
        key: key(),
        text: TEXT.into(),
    }
}

fn press(code: KeyCode) -> Key {
    Key {
        code,
        kind: KeyKind::Press,
        mods: Mods::default(),
    }
}

fn intent(outcome: KeyOutcome) -> Option<PromptIntent> {
    match outcome {
        KeyOutcome::Consumed {
            intent,
            interrupt_requested: false,
            interrupt_session: None,
            notice: None,
        } => intent,
        _ => panic!("the approval must consume the input without requesting a stop or notice"),
    }
}

fn approval_stack(choices: &[&str]) -> (PromptStack, Instant) {
    let opened = opened(SESSION_ID, ID, GEN, choices);
    let now = Instant::now();
    let mut stack = PromptStack::new();
    stack.enable_corrections();
    stack.sync(
        Some(SESSION_ID),
        &opened.state.open_prompts().collect::<Vec<_>>(),
        &[],
        true,
        now,
    );
    (stack, now + Duration::from_secs(1))
}

fn rows(stack: &PromptStack, width: u16, main: bool) -> String {
    let area = Rect::new(0, 0, width, 15);
    let mut buf = Buffer::empty(area);
    let section = stack.section().expect("approval card");
    if main {
        section.render(area, &mut buf);
    } else {
        section.without_correction().render(area, &mut buf);
    }
    (0..15)
        .map(|y| {
            let row: String = (0..width).map(|x| buf[(x, y)].symbol()).collect();
            row.trim_end().to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn approval_card_sending_precedes_stop_and_paste() {
    let (mut stack, now) = approval_stack(&["once", "deny"]);
    for width in [80, 160] {
        let main = rows(&stack, width, true);
        assert!(main.contains("tell Hermes what to do instead"), "{main}");
        assert!(!rows(&stack, width, false).contains("tell Hermes what to do instead"));
    }
    assert!(intent(stack.handle_key_without_correction(press(KeyCode::Char('3')), now)).is_none());
    assert!(intent(stack.handle_key(press(KeyCode::Char('3')), now)).is_none());
    assert!(intent(stack.handle_key(press(KeyCode::Enter), now)).is_none());
    assert!(intent(stack.handle_paste(&format!("  {TEXT}  \r\nignore this"), now)).is_none());
    match intent(stack.handle_key(press(KeyCode::Enter), now)) {
        Some(PromptIntent::CorrectApproval { key: got, text }) => {
            assert_eq!(got, key());
            assert_eq!(text, TEXT);
        }
        actual => panic!("expected the main correction intent, got {actual:?}"),
    }
    let sending = rows(&stack, 80, true);
    assert!(sending.contains("sending the correction"), "{sending}");
    for code in [
        KeyCode::Enter,
        KeyCode::Char('1'),
        KeyCode::Char('3'),
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Esc,
        KeyCode::Tab,
        KeyCode::Char('x'),
        KeyCode::Backspace,
    ] {
        assert!(
            intent(stack.handle_key(press(code), now)).is_none(),
            "{code:?}"
        );
    }
    let mut ctrl_c = press(KeyCode::Char('c'));
    ctrl_c.mods.ctrl = true;
    assert!(intent(stack.handle_key(ctrl_c, now)).is_none());
    assert!(intent(stack.handle_paste("must not be appended", now)).is_none());
    assert_eq!(rows(&stack, 80, true), sending);

    // The next sync sees the same approval answering "deny" while Hermes owes its reply.
    // Keep both input paths consumed after this lifecycle transition, too.
    let mut session = opened(SESSION_ID, ID, GEN, &["once", "deny"]);
    let deny = talaria_core::session::update(
        &mut session.state,
        talaria_core::session::Event::AnswerApproval {
            key: key(),
            choice: "deny".into(),
        },
    );
    assert!(
        matches!(deny.as_slice(), [talaria_core::session::Effect::RespondApproval { choice, .. }] if choice == "deny")
    );
    stack.sync(
        Some(SESSION_ID),
        &session.state.open_prompts().collect::<Vec<_>>(),
        &[],
        true,
        now,
    );
    let awaiting_reply = rows(&stack, 80, true);
    let mut ctrl_c = press(KeyCode::Char('c'));
    ctrl_c.mods.ctrl = true;
    assert!(intent(stack.handle_key(ctrl_c, now)).is_none());
    assert!(intent(stack.handle_paste("ignored while denying", now)).is_none());
    assert_eq!(rows(&stack, 80, true), awaiting_reply);
}

#[test]
fn ordinary_note_survives_abandoned_correction_and_deny_free_cards_offer_no_row() {
    for (digit, expected) in [('1', "once"), ('2', "deny")] {
        let (mut stack, now) = approval_stack(&["once", "deny"]);
        assert!(intent(stack.handle_key(press(KeyCode::Tab), now)).is_none());
        assert!(intent(stack.handle_paste("ordinary note", now)).is_none());
        assert!(intent(stack.handle_key(press(KeyCode::Tab), now)).is_none());
        assert!(intent(stack.handle_key(press(KeyCode::Char('3')), now)).is_none());
        assert!(intent(stack.handle_paste(TEXT, now)).is_none());
        assert!(intent(stack.handle_key(press(KeyCode::Esc), now)).is_none());
        match intent(stack.handle_key(press(KeyCode::Char(digit)), now)) {
            Some(PromptIntent::Approve {
                key: got,
                choice,
                note,
            }) => {
                assert_eq!(got, key());
                assert_eq!(choice, expected);
                assert_eq!(note.as_deref(), Some("ordinary note"));
            }
            actual => panic!("expected ordinary approval, got {actual:?}"),
        }
    }
    let (mut stack, now) = approval_stack(&["once", "always"]);
    assert!(!rows(&stack, 80, true).contains("tell Hermes what to do instead"));
    assert!(intent(stack.handle_key(press(KeyCode::Char('3')), now)).is_none());
}

#[test]
fn correction_intent_debug_counts_unicode_without_logging_text_even_when_nested() {
    let intent = PromptIntent::CorrectApproval {
        key: key(),
        text: TEXT.into(),
    };
    let direct = format!("{intent:?}");
    let nested = format!("{:#?}", Some(vec![intent]));
    assert_ne!(TEXT.chars().count(), TEXT.len());
    for diagnostic in [direct, nested] {
        assert!(diagnostic.contains(&format!("text_chars: {}", TEXT.chars().count())));
        assert!(!diagnostic.contains("private correction"));
        assert!(!diagnostic.contains("東京"));
        assert!(!diagnostic.contains('🦀'));
    }
}

fn app_state() -> AppState {
    let mut state = AppState::new("correction-oracle");
    state.profile = "fixture".into();
    state.fleet_enabled = true;
    update(
        &mut state,
        AppMessage::Link(LinkEvent::State(LinkState::Connected { generation: 1 })),
    );
    update(
        &mut state,
        AppMessage::Opened {
            opened: opened(SESSION_ID, ID, GEN, &["once", "deny"]),
            notice: None,
        },
    );
    state
}

fn assert_no_calls(effects: &[AppEffect]) {
    assert!(
        !effects.iter().any(|effect| matches!(
            effect,
            AppEffect::Respond { .. }
                | AppEffect::Interrupt(_)
                | AppEffect::Send(_)
                | AppEffect::Queue(_)
                | AppEffect::CorrectionSteer { .. }
                | AppEffect::CorrectionSubmit { .. }
        )),
        "unexpected call effects: {effects:?}"
    );
}

#[test]
fn local_queue_contention_does_not_deny_or_send_the_correction() {
    let mut state = app_state();
    let held = InFlight {
        action: QueueAction::Remove,
        admission_id: Some(AdmissionId("already-in-flight".into())),
        submission_id: None,
        params_text: None,
        retried: false,
        awaiting_reconcile: false,
    };
    state.opened.as_mut().unwrap().state.queue.in_flight = Some(held.clone());
    let effects = update(&mut state, AppMessage::User(correction()));
    assert_no_calls(&effects);
    assert_eq!(
        state.opened.as_ref().unwrap().state.queue.in_flight,
        Some(held)
    );
    assert_eq!(
        effects
            .iter()
            .filter(|effect| matches!(effect, AppEffect::OfferDraft(draft) if draft == TEXT))
            .count(),
        1
    );
    assert!(
        state
            .view()
            .state
            .unwrap()
            .open_prompts()
            .any(|prompt| prompt.key == key())
    );
}

fn queued_steer() -> Value {
    json!({"status": "queued", "text": TEXT, "execution_generation": GEN, "authority_epoch": 1})
}

fn manual_deny() -> UserAction {
    UserAction::Approve {
        key: key(),
        choice: "deny".into(),
        note: None,
    }
}

fn deny_params() -> Value {
    json!({"session_id": SESSION_ID, "prompt_id": ID, "execution_generation": GEN, "choice": "deny"})
}

#[tokio::test]
async fn failed_deny_retries_the_original_deny_without_another_steer() {
    let gateway = run_wire(false, |gateway, observer, input| async move {
        gateway.push_method_result("session.steer", queued_steer());
        gateway.queue_respond_reply(mock_gateway::Reply::Error("permission_denied"));
        observer.wait("original approval", |log| log.prompt).await;
        send(&input, correction());
        gateway.wait_for_request("approval.respond", 0).await;
        observer
            .wait("failed denial notice", |log| {
                log.text.iter().any(|line| {
                    line.contains("could not answer") && line.contains("permission_denied")
                })
            })
            .await;
        send(&input, manual_deny());
        gateway.wait_for_request("approval.respond", 1).await;
        send(&input, UserAction::Quit);
    })
    .await;
    let steers = gateway.requests("session.steer");
    let denials = gateway.requests("approval.respond");
    assert_eq!(steers.len(), 1);
    assert_eq!(denials.len(), 2);
    assert!(steers[0].index < denials[0].index);
    for denial in denials {
        assert_eq!(denial.params, deny_params());
    }
    assert!(gateway.requests("prompt.submit").is_empty());
    assert!(gateway.requests("session.interrupt").is_empty());
}

#[derive(Clone, Copy, Debug)]
enum Departure {
    Fleet,
    Configure,
    Switch,
    ReplacementPrompt,
    Connection,
    Generation,
}

#[tokio::test]
async fn late_steer_never_answers_after_focus_departure_or_identity_replacement() {
    for departure in [
        Departure::Fleet,
        Departure::Configure,
        Departure::Switch,
        Departure::ReplacementPrompt,
        Departure::Connection,
        Departure::Generation,
    ] {
        let gateway = run_wire(
            matches!(departure, Departure::Fleet),
            |gateway, observer, input| async move {
                if matches!(departure, Departure::Fleet) {
                    // Fleet shares the gateway. Release the reply on the socket that sent the steer.
                    gateway.hold("session.steer");
                    gateway.push_method_result("session.steer", queued_steer());
                } else {
                    gateway.set_silent("session.steer", true);
                }
                gateway.set_envelope_generation(GEN);
                observer.wait("original approval", |log| log.prompt).await;
                send(&input, correction());
                let steer = gateway.wait_for_request("session.steer", 0).await;
                let eligible = match departure {
                    Departure::Fleet => {
                        send(&input, UserAction::FleetOpen);
                        observer.wait("fleet view", |log| log.fleet).await;
                        send(&input, UserAction::Fleet(FleetViewInput::Escape));
                        observer.wait("fleet view closed", |log| !log.fleet).await;
                        true
                    }
                    Departure::Configure => {
                        send(
                            &input,
                            UserAction::Submit("/configure adjust settings".into()),
                        );
                        observer.wait("configure view", |log| log.configure).await;
                        send(
                            &input,
                            UserAction::Configure(Box::new(ConfigureInput::Key(ConfigureKey::Esc))),
                        );
                        observer
                            .wait("configure view closed", |log| !log.configure)
                            .await;
                        true
                    }
                    Departure::Switch => {
                        send(&input, UserAction::Submit(format!("/resume {OTHER}")));
                        observer
                            .wait("different session", |log| {
                                log.session.as_deref() == Some(OTHER)
                            })
                            .await;
                        send(&input, UserAction::Submit(format!("/resume {SESSION_ID}")));
                        observer
                            .wait("original approval again", |log| log.prompt)
                            .await;
                        true
                    }
                    Departure::ReplacementPrompt => {
                        gateway.approval_settled(ID, GEN).await;
                        gateway
                            .approval_request(NEXT, GEN, "list next fixture", &["once", "deny"])
                            .await;
                        observer
                            .wait("replacement approval", |log| log.replacement)
                            .await;
                        false
                    }
                    Departure::Connection => {
                        let next = gateway.next_expected_request("runtime.describe");
                        gateway.kill_connection().await;
                        gateway.wait_for_request("runtime.describe", next).await;
                        false
                    }
                    Departure::Generation => {
                        gateway.set_envelope_generation(GEN + 1);
                        gateway.send_event("message.start", json!({})).await;
                        observer
                            .wait("new execution generation", |log| {
                                log.generation == Some(GEN + 1)
                            })
                            .await;
                        false
                    }
                };
                if matches!(departure, Departure::Fleet) {
                    gateway.release("session.steer");
                } else if !matches!(departure, Departure::Connection) {
                    let frame = json!({"jsonrpc": "2.0", "id": steer.id, "result": queued_steer()});
                    gateway.send_raw_text(&frame.to_string()).await;
                }
                assert!(
                    tokio::time::timeout(
                        Duration::from_millis(150),
                        gateway.wait_for_request("approval.respond", 0)
                    )
                    .await
                    .is_err(),
                    "focus or identity change must not answer automatically: {departure:?}",
                );
                if eligible {
                    send(&input, manual_deny());
                    let denial = gateway.wait_for_request("approval.respond", 0).await;
                    assert_eq!(denial.params, deny_params());
                }
                if matches!(departure, Departure::Fleet) {
                    let id = steer.id.to_string();
                    assert!(gateway.written().iter().any(|frame| {
                        frame.method == "session.steer"
                            && frame.connection == steer.connection
                            && frame.id.as_deref() == Some(&id)
                    }));
                }
                send(&input, UserAction::Quit);
            },
        )
        .await;
        assert_eq!(gateway.requests("session.steer").len(), 1, "{departure:?}");
        assert_eq!(
            gateway.requests("approval.respond").len(),
            usize::from(matches!(
                departure,
                Departure::Fleet | Departure::Configure | Departure::Switch
            )),
            "{departure:?}"
        );
        assert!(
            gateway.requests("prompt.submit").is_empty(),
            "{departure:?}"
        );
        assert!(
            gateway.requests("session.interrupt").is_empty(),
            "{departure:?}"
        );
    }
}

#[derive(Default)]
struct ScreenLog {
    session: Option<String>,
    prompt: bool,
    replacement: bool,
    generation: Option<i64>,
    configure: bool,
    fleet: bool,
    draft: String,
    text: Vec<String>,
    offers: Vec<String>,
}

#[derive(Default)]
struct Observer {
    log: Mutex<ScreenLog>,
    changed: Notify,
}

impl Observer {
    async fn wait(&self, label: &str, condition: impl Fn(&ScreenLog) -> bool) {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let changed = self.changed.notified();
                if condition(&self.log.lock().unwrap()) {
                    return;
                }
                changed.await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {label}"));
    }

    fn change(&self, change: impl FnOnce(&mut ScreenLog)) {
        change(&mut self.log.lock().unwrap());
        self.changed.notify_one();
    }
}

struct Probe(Arc<Observer>);

impl ComposerDeadline for Probe {
    fn tick(&mut self, _: Instant) {}
    fn next_tick(&self) -> Option<Instant> {
        None
    }
}

impl StatusHost for Probe {
    fn on_tick(&mut self, _: Instant) {}
    fn next_wake(&self, _: Instant) -> Option<Instant> {
        None
    }
    fn shutdown(&mut self) -> impl Future<Output = ()> + Send {
        ready(())
    }
}

impl Screen for Probe {
    type Input = UserAction;

    fn input(&mut self, input: UserAction, _: &View<'_>, _: Instant) -> Vec<UserAction> {
        if let UserAction::DraftEdited { text, .. } = &input {
            self.load_draft(text);
        }
        vec![input]
    }

    fn draw(&mut self, view: &View<'_>) {
        self.0.change(|log| {
            log.session = view.session_id.map(str::to_owned);
            log.prompt = view
                .state
                .is_some_and(|state| state.open_prompts().any(|p| p.key == key()));
            log.replacement = view
                .state
                .is_some_and(|state| state.open_prompts().any(|p| p.key.prompt_id == NEXT));
            log.generation = view
                .state
                .and_then(talaria_core::session::SessionState::execution_generation);
            log.configure = view.configure.is_some();
            log.fleet = view.fleet.is_some();
        });
    }

    fn commit_lines(&mut self, lines: Vec<String>) {
        self.0.change(|log| log.text.extend(lines));
    }
    fn commit_context(&mut self, _: &ContextBlock) {}
    fn commit_cells(&mut self, cells: &[Cell]) {
        self.0.change(|log| {
            log.text.extend(cells.iter().filter_map(|cell| match cell {
                Cell::Notice(notice) => Some(notice.text.clone()),
                _ => None,
            }))
        });
    }
    fn load_draft(&mut self, text: &str) {
        self.0.change(|log| text.clone_into(&mut log.draft));
    }
    fn draft_snapshot(&self) -> Option<(String, usize)> {
        let text = self.0.log.lock().unwrap().draft.clone();
        let caret = text.chars().count();
        Some((text, caret))
    }
    fn offer_draft(&mut self, text: &str) {
        self.0.change(|log| {
            log.offers.push(text.into());
            if log.draft.is_empty() {
                text.clone_into(&mut log.draft);
            }
        });
    }
    fn restore(&mut self) {}
}

async fn run_wire<F: Future<Output = ()>>(
    fleet: bool,
    script: impl FnOnce(Arc<StandaloneGateway>, Arc<Observer>, mpsc::UnboundedSender<UserAction>) -> F,
) -> Arc<StandaloneGateway> {
    let home = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let gateway = Arc::new(StandaloneGateway::start(home.path()));
    let original = snapshot(SESSION_ID, ID, GEN, &["once", "deny"]);
    gateway.set_create_template(original.clone());
    gateway.add_session_snapshot(original);
    gateway.add_session_snapshot(snapshot(OTHER, NEXT, GEN, &["once", "deny"]));
    let observer = Arc::new(Observer::default());
    let mut screen = Probe(observer.clone());
    let (input, rx) = mpsc::unbounded_channel();
    let launch = Launch {
        mode: StartMode::New,
        model: None,
        provider: None,
        effort: None,
        profile: "fixture".into(),
        folder: folder.path().into(),
        record: None,
        bench_replay: None,
        no_ensure: true,
    };
    let setup = RunSetup {
        user_home: Some(home.path().into()),
        home: home.path().into(),
        launch_id: "approval-oracle".into(),
        preopened: None,
        list_title: None,
        notices: Vec::new(),
        keys: Default::default(),
        fleet: fleet.then(Default::default),
        herdr: None,
        remote_gateway: false,
        remote_host: None,
    };
    let (outcome, ()) = tokio::join!(
        run(launch, setup, &mut screen, rx),
        script(gateway.clone(), observer, input)
    );
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    gateway
}

fn send(input: &mpsc::UnboundedSender<UserAction>, action: UserAction) {
    assert!(
        input.send(action).is_ok(),
        "application loop must still be running"
    );
}

fn edit_draft(text: &str) -> UserAction {
    UserAction::DraftEdited {
        text: text.into(),
        caret: text.chars().count(),
        typed: true,
        recalled: false,
        now: Instant::now(),
    }
}

#[derive(Clone, Copy, Debug)]
enum SubmitReply {
    Accepted,
    Refused,
    Lost,
}

#[tokio::test]
async fn fallback_submit_completion_returns_rejected_or_lost_text_to_its_origin_once() {
    for (reply, occupied) in [
        (SubmitReply::Accepted, false),
        (SubmitReply::Refused, false),
        (SubmitReply::Refused, true),
        (SubmitReply::Lost, false),
        (SubmitReply::Lost, true),
    ] {
        fallback_after_switch(reply, occupied).await;
    }
}

async fn fallback_after_switch(reply: SubmitReply, occupied: bool) {
    let home = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let gateway = StandaloneGateway::start(home.path());
    let original = snapshot(SESSION_ID, ID, GEN, &["once", "deny"]);
    let replacement = snapshot(OTHER, NEXT, GEN, &["once", "deny"]);
    gateway.set_create_template(original.clone());
    gateway.add_session_snapshot(original);
    gateway.add_session_snapshot(replacement);
    gateway.set_silent("prompt.submit", true);
    gateway.push_method_result(
        "session.steer",
        json!({
            "status": "rejected", "text": TEXT, "execution_generation": GEN,
            "authority_epoch": 1, "delivered": false,
        }),
    );
    let observer = Arc::new(Observer::default());
    let mut screen = Probe(observer.clone());
    let (input, rx) = mpsc::unbounded_channel();
    let launch = Launch {
        mode: StartMode::New,
        model: None,
        provider: None,
        effort: None,
        profile: "fixture".into(),
        folder: folder.path().into(),
        record: None,
        bench_replay: None,
        no_ensure: true,
    };
    let setup = RunSetup {
        user_home: Some(home.path().into()),
        home: home.path().into(),
        launch_id: "approval-oracle".into(),
        preopened: None,
        list_title: None,
        notices: Vec::new(),
        keys: Default::default(),
        fleet: None,
        herdr: None,
        remote_gateway: false,
        remote_host: None,
    };
    let script = async {
        observer.wait("original approval", |log| log.prompt).await;
        send(&input, correction());
        let steer = gateway.wait_for_request("session.steer", 0).await;
        let submit = gateway.wait_for_request("prompt.submit", 0).await;
        assert!(steer.index < submit.index);
        assert_eq!(
            steer.params,
            json!({"session_id": SESSION_ID, "text": TEXT, "execution_generation": GEN})
        );
        assert_eq!(submit.params["session_id"], SESSION_ID);
        assert_eq!(submit.params["text"], TEXT);
        assert!(gateway.requests("approval.respond").is_empty());

        send(&input, UserAction::Submit(format!("/resume {OTHER}")));
        observer
            .wait("a different session", |log| {
                log.session.as_deref() == Some(OTHER)
            })
            .await;
        if occupied {
            send(&input, edit_draft(OCCUPIED));
            observer
                .wait("occupied composer", |log| log.draft == OCCUPIED)
                .await;
        }

        match reply {
            SubmitReply::Accepted | SubmitReply::Refused => {
                let frame = if matches!(reply, SubmitReply::Accepted) {
                    json!({"jsonrpc": "2.0", "id": submit.id, "result": {
                        "status": "queued", "admission_id": "fallback-admission", "authority_epoch": 1,
                        "execution_generation": null, "outcome": null, "sequence": 1,
                        "input_id": submit.params["submission_id"],
                        "ref": { "profile_id": "fixture", "session_id": SESSION_ID },
                    }})
                } else {
                    json!({"jsonrpc": "2.0", "id": submit.id, "error": {
                        "code": 4001, "message": "permission_denied", "data": {"reason": "permission_denied"},
                    }})
                };
                gateway.send_raw_text(&frame.to_string()).await;
                gateway.send_raw_text(&frame.to_string()).await;
            }
            SubmitReply::Lost => {
                let next = gateway.next_expected_request("runtime.describe");
                gateway.kill_connection().await;
                gateway.wait_for_request("runtime.describe", next).await;
                observer
                    .wait("reconnected to the replacement session", |log| {
                        log.session.as_deref() == Some(OTHER)
                            && log.text.iter().any(|line| line.contains("Reconnected"))
                    })
                    .await;
            }
        }
        {
            let log = observer.log.lock().unwrap();
            assert!(
                log.text.iter().all(|line| !line.contains(TEXT)),
                "correction reached the replacement transcript: {reply:?}"
            );
            assert!(
                log.offers.is_empty(),
                "correction reached the replacement composer: {reply:?}"
            );
        }
        assert!(gateway.requests("approval.respond").is_empty(), "{reply:?}");

        // The operator can come back without submitting the occupied composer.
        send(
            &input,
            UserAction::MenuCommand(format!("/resume {SESSION_ID}")),
        );
        observer
            .wait("original approval again", |log| log.prompt)
            .await;
        if !matches!(reply, SubmitReply::Accepted) {
            observer
                .wait("a transcript recovery in the original session", |log| {
                    log.text.iter().any(|line| line.contains(TEXT))
                })
                .await;
        }
        send(&input, UserAction::Quit);
    };
    // The script goes second in every poll: see `Rig::drive_setup` in session_flow.rs.
    let (outcome, ()) = tokio::join!(biased; run(launch, setup, &mut screen, rx), script);
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_eq!(gateway.requests("session.steer").len(), 1, "{reply:?}");
    assert_eq!(gateway.requests("prompt.submit").len(), 1, "{reply:?}");
    assert!(gateway.requests("approval.respond").is_empty(), "{reply:?}");
    assert!(
        gateway.requests("session.interrupt").is_empty(),
        "{reply:?}"
    );
    let log = observer.log.lock().unwrap();
    let copies = log.text.iter().filter(|line| line.contains(TEXT)).count();
    if matches!(reply, SubmitReply::Accepted) {
        assert_eq!(copies, 0);
        assert!(log.offers.is_empty());
    } else {
        assert_eq!(copies, 1, "{reply:?}");
        if occupied {
            assert_eq!(log.draft, OCCUPIED, "{reply:?}");
        } else {
            assert_eq!(log.offers, [TEXT], "{reply:?}");
            assert_eq!(log.draft, TEXT, "{reply:?}");
        }
    }
}
