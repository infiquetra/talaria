//! The session flows of the first usable binary, driven against the in-process Hermes mock.
//!
//! Three levels are used. The session service is called with a client attached to the mock
//! (`MockGateway::start`). The pure `update` function is fed messages with no network. And the
//! whole application loop, `run`, is driven with a screen that only records what it is told, on
//! a link that reaches the mock through its control socket and loopback port
//! (`StandaloneGateway`). Every test uses real time and real sockets; a call that could hang is
//! wrapped in `within`, so a wrong implementation fails instead of waiting.

use crate::mock_gateway;

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use proptest::prelude::*;

use hermes_client::InboundStream;
use hermes_client::liveness::{LinkEvent, LinkState};
use hermes_client::replay::{Cursor, GapReason, ReplayGap};
use hermes_contract::events::EventFrame;
use hermes_contract::schemas::CanonicalSnapshot;
use mock_gateway::{Behavior, MockGateway, Reply, StandaloneGateway};
use serde_json::{Value, json};
use talaria_app::app::{
    AppEffect, AppMessage, AppState, ComposerDeadline, HELD_FULL_NOTICE, Outcome, REFRESHED_NOTICE,
    RunSetup, SESSION_GONE_NOTICE, STILL_WORKING, Screen, SessionCleared, Slash, StatusHost,
    UserAction, View, apply_inbound, drive_composer, drive_status, folder_notice, hold_prompt,
    interrupt, link_notice, list_sessions, note_connection, other_folder_notice, quit,
    quit_while_opening, resume_history, run, slash_line, startup_notices, update,
};
use talaria_app::connection::{ConnectionService, ensure_invocations};
use talaria_app::failure::{
    create_lost_twice, folder_unknown, nothing_to_continue, resume_not_found, voice_stop_notice,
};
use talaria_app::launch::{
    Choice, Launch, ListRow, NewSession, SessionRequest, StartMode, format_rows, merge_rows,
    parse_choice,
};
use talaria_app::prompts::PromptService;
use talaria_app::sessions::{
    DetachOutcome, ExecuteOutcome, OpenError, OpenedSession, SessionService, accept_event,
    detach_params,
};
use talaria_app::switch::HELD_PROMPTS_TEXT;
use talaria_core::commands::LocalAction;
use talaria_core::queue::SubmissionId;
use talaria_core::session::{
    Cell, Effect, Event, NoticeKind, PromptKey, PromptKind, SessionId, SessionState, TurnState,
};
use tokio::sync::mpsc;
use zeroize::Zeroizing;

const LAUNCH_ID: &str = "0123456789abcdef";
const REQUEST_ID: &str = "0123456789abcdef0123456789abcdef";

// ---------------------------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------------------------

fn new_request() -> SessionRequest {
    SessionRequest::New(NewSession {
        request_id: REQUEST_ID.to_string(),
        source: "tui".to_string(),
        cwd: Some(PathBuf::from("/work/proj")),
        model: Some("minimax-m3.1-flash".to_string()),
        provider: Some("ollama-cloud".to_string()),
        reasoning: Some("high".to_string()),
    })
}

fn latest(workspace: &str) -> SessionRequest {
    SessionRequest::Latest {
        workspace: PathBuf::from(workspace),
    }
}

fn by_id(session_id: &str) -> SessionRequest {
    SessionRequest::ById {
        session_id: session_id.to_string(),
    }
}

/// The recorded resume snapshot, renamed so a test can ask for one id and receive another.
fn snapshot_named(session_id: &str) -> Value {
    let mut snapshot = resume_snapshot("/work/proj");
    snapshot["session_id"] = json!(session_id);
    snapshot["stored_session_id"] = json!(session_id);
    snapshot
}

fn gap_for(session_id: &str) -> ReplayGap {
    ReplayGap {
        session_id: session_id.to_string(),
        reason: GapReason::ServerOverflow,
        latest_seq: Some(1),
        replay_epoch: None,
    }
}

fn session_ids(result: &Result<OpenedSession, OpenError>) -> Result<String, OpenError> {
    match result {
        Ok(opened) => Ok(opened.session_id.clone()),
        Err(error) => Err(error.clone()),
    }
}

fn tracked_or_resynced(effects: &[AppEffect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::Track { session_id, .. } | AppEffect::Resync { session_id, .. } => {
                Some(session_id.clone())
            }
            _ => None,
        })
        .collect()
}

/// Wait for a future for this many seconds of real time, then fail the test.
async fn within<T>(seconds: u64, what: &str, future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(seconds), future)
        .await
        .unwrap_or_else(|_| panic!("timed out after {seconds} s: {what}"))
}

/// Poll a condition every 10 ms for up to 20 seconds.
async fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Let the link task apply a command the loop has just sent it.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(300)).await;
}

fn sorted_keys(value: &Value) -> Vec<String> {
    let mut keys: Vec<String> = value
        .as_object()
        .map(|object| object.keys().cloned().collect())
        .unwrap_or_default();
    keys.sort();
    keys
}

fn snapshot_of(value: &Value) -> CanonicalSnapshot {
    serde_json::from_value(value.clone())
        .unwrap_or_else(|error| panic!("the snapshot does not decode: {error}"))
}

fn user_lines(state: &SessionState) -> Vec<String> {
    state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::User(cell) => Some(cell.text.clone()),
            _ => None,
        })
        .collect()
}

fn cell_text(cell: &Cell) -> String {
    match cell {
        Cell::User(cell) => format!("user: {}", cell.text),
        Cell::Assistant(cell) => format!("assistant: {}", cell.text),
        Cell::Reasoning(cell) => format!("reasoning: {}", cell.text),
        Cell::Tool(cell) => format!("tool: {}", cell.name),
        Cell::Notice(cell) => format!("notice: {}", cell.text),
        Cell::Prompt(cell) => format!("prompt: {}", cell.command.clone().unwrap_or_default()),
        Cell::Shell(cell) => format!("shell: {}", cell.command),
        Cell::Side(cell) => format!("side: {}", cell.question),
        Cell::HermesCommand(cell) => format!("hermes-command: {}", cell.typed),
        Cell::Background(cell) => format!("background: {}", cell.task_id),
        Cell::Council(cell) => cell.receipt(),
    }
}

/// The recorded resume snapshot with no open prompt and this folder, as the mock answers it by
/// default.
fn resume_snapshot(cwd: &str) -> Value {
    let mut snapshot = mock_gateway::recorded_resume_snapshot();
    snapshot["prompts"] = json!([]);
    snapshot["info"]["cwd"] = json!(cwd);
    snapshot
}

fn with_messages(mut snapshot: Value, messages: Vec<Value>) -> Value {
    snapshot["message_count"] = json!(messages.len());
    snapshot["messages"] = json!(messages.clone());
    snapshot["display_messages"] = json!(messages);
    snapshot
}

/// The open approval snapshot of this crate's test data, with a turn running.
fn approval_while_running(cwd: &str) -> Value {
    let mut snapshot = mock_gateway::data_snapshot("open_approval.json");
    snapshot["running"] = json!(true);
    snapshot["info"]["cwd"] = json!(cwd);
    snapshot
}

fn running_turn(cwd: &str) -> Value {
    let mut snapshot = mock_gateway::data_snapshot("running_turn.json");
    snapshot["info"]["cwd"] = json!(cwd);
    snapshot
}

/// The mock, and a session service calling through a client attached to it.
struct InProcess {
    mock: MockGateway,
    service: SessionService,
    _inbound: InboundStream,
}

async fn in_process() -> InProcess {
    let (mock, client, inbound) = MockGateway::start().await;
    InProcess {
        mock,
        service: SessionService::with_client(LAUNCH_ID, client),
        _inbound: inbound,
    }
}

impl InProcess {
    async fn open(&self, request: SessionRequest) -> Result<OpenedSession, OpenError> {
        within(15, "the session call", self.service.open(request)).await
    }

    /// Resume this snapshot by its id.
    async fn open_snapshot(&self, snapshot: Value) -> OpenedSession {
        let id = snapshot["session_id"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        self.mock.set_resume_snapshot(snapshot);
        self.open(by_id(&id)).await.expect("the snapshot opens")
    }
}

fn opened_effects(state: &mut AppState, opened: OpenedSession) -> Vec<AppEffect> {
    update(
        state,
        AppMessage::Opened {
            opened,
            notice: None,
        },
    )
}

/// Every line the effects commit, in order.
fn committed_lines(effects: &[AppEffect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::CommitLines(lines) => Some(lines.clone()),
            AppEffect::FailureNotice { text, .. } => Some(vec![format!("· {text}")]),
            _ => None,
        })
        .flatten()
        .collect()
}

/// The `(text, submission_id)` of every prompt the effects send.
fn sent_prompts(effects: &[AppEffect]) -> Vec<(String, String)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::Send(Effect::SendPrompt {
                text,
                submission_id,
                ..
            }) => Some((text.clone(), submission_id.clone())),
            _ => None,
        })
        .collect()
}

fn submit(state: &mut AppState, text: &str) -> Vec<AppEffect> {
    update(
        state,
        AppMessage::User(UserAction::Submit(text.to_string())),
    )
}

// ---------------------------------------------------------------------------------------------
// The whole application loop on a recording screen
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct ScreenLog {
    queue: Option<talaria_core::queue::QueueView>,
    generation: Option<i64>,
    notice_rows: Vec<ratatui::text::Line<'static>>,
    lines: Vec<String>,
    cells: Vec<String>,
    draws: usize,
    draws_after_restore: usize,
    session: Option<String>,
    restored: bool,
    masked: Vec<talaria_app::prompts::LiveMaskedTarget>,
    /// The prompts of the transcript view, and what it says about older history.
    transcript: Vec<String>,
    older: Option<talaria_core::session::OlderBanner>,
    /// The ids in the picker, the selected one, and what it says about the messages.
    picker: Vec<String>,
    picked: Option<String>,
    picker_notes: Vec<talaria_core::directory::words::WordsNote>,
}

type Log = Arc<Mutex<ScreenLog>>;

fn locked(log: &Log) -> MutexGuard<'_, ScreenLog> {
    log.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A screen that keeps what the loop commits and draws, and hands every input back as the
/// action it already is.
struct Probe {
    log: Log,
}

impl ComposerDeadline for Probe {
    fn tick(&mut self, _now: Instant) {}

    fn next_tick(&self) -> Option<Instant> {
        None
    }
}

impl StatusHost for Probe {
    fn on_tick(&mut self, _now: Instant) {}

    fn next_wake(&self, _now: Instant) -> Option<Instant> {
        None
    }

    fn shutdown(&mut self) -> impl Future<Output = ()> + Send {
        std::future::ready(())
    }
}

impl Screen for Probe {
    type Input = UserAction;

    fn input(&mut self, input: UserAction, _view: &View<'_>, _now: Instant) -> Vec<UserAction> {
        vec![input]
    }

    fn draw(&mut self, view: &View<'_>) {
        let mut log = locked(&self.log);
        log.draws += 1;
        if log.restored {
            log.draws_after_restore += 1;
        }
        log.session = view.session_id.map(str::to_string);
        let id = |row: &talaria_core::directory::rows::DirectoryRow| row.key.session_id.clone();
        let picker = view.picker;
        log.picker = picker.map_or_else(Vec::new, |picker| {
            picker.visible_rows().into_iter().map(id).collect()
        });
        log.picked = picker.and_then(|picker| picker.selected()).map(id);
        log.picker_notes = picker.map_or_else(Vec::new, |picker| picker.found_notes());
        log.queue = view
            .state
            .map(|state| state.queue.view(state.turn() == &TurnState::Running));
        log.generation = view.state.and_then(SessionState::execution_generation);
        log.masked = view.masked.iter().map(|info| info.target()).collect();
        let own = view.state.map_or(&[][..], SessionState::cells);
        let prompt = |cell: &Cell| match cell {
            Cell::User(cell) => Some(cell.text.clone()),
            _ => None,
        };
        log.older = view.older.and_then(|older| older.banner());
        log.transcript = match view.older {
            Some(older) => older.cells(own).iter().filter_map(prompt).collect(),
            None => own.iter().filter_map(prompt).collect(),
        };
    }

    fn commit_lines(&mut self, lines: Vec<String>) {
        let mut log = locked(&self.log);
        log.notice_rows
            .extend(talaria_tui::history::committed_text_rows(
                lines.clone(),
                120,
            ));
        log.lines.extend(lines);
    }

    fn commit_context(&mut self, _block: &talaria_app::context::ContextBlock) {}

    fn commit_cells(&mut self, cells: &[Cell]) {
        use talaria_tui::history::{CellLines, PlainCellLines};
        let mut log = locked(&self.log);
        for cell in cells.iter().filter(|cell| matches!(cell, Cell::Notice(_))) {
            log.notice_rows.extend(PlainCellLines.lines(cell, 120));
        }
        log.cells.extend(cells.iter().map(cell_text));
    }

    fn load_draft(&mut self, _text: &str) {}

    fn restore(&mut self) {
        locked(&self.log).restored = true;
    }
}

/// What a test does while `run` is going.
struct Driver {
    inputs: mpsc::UnboundedSender<UserAction>,
    log: Log,
}

impl Driver {
    fn send(&self, action: UserAction) {
        self.inputs.send(action).expect("the loop is running");
    }

    fn submit(&self, text: &str) {
        self.send(UserAction::Submit(text.to_string()));
    }

    fn quit(&self) {
        self.send(UserAction::Quit);
    }

    /// Wait until the loop has drawn an opened session.
    async fn opened(&self) {
        let log = self.log.clone();
        eventually("the session to open", move || {
            locked(&log).session.is_some()
        })
        .await;
    }

    /// Wait until a committed line contains this text.
    async fn line(&self, text: &str) {
        let log = self.log.clone();
        let text = text.to_string();
        eventually(&format!("the line {text}"), move || {
            locked(&log).lines.iter().any(|line| line.contains(&text))
        })
        .await;
    }

    async fn masked_targets(&self, count: usize) -> Vec<talaria_app::prompts::LiveMaskedTarget> {
        let log = self.log.clone();
        eventually("the masked cards", move || {
            locked(&log).masked.len() >= count
        })
        .await;
        locked(&self.log).masked.clone()
    }

    /// Wait until the loop has given the terminal back, which is the last thing it does.
    async fn finished(&self) {
        let log = self.log.clone();
        eventually("the loop to finish", move || locked(&log).restored).await;
    }
}

/// A gateway on a loopback port with its own home, and a folder to launch in.
struct Rig {
    gateway: StandaloneGateway,
    folder: PathBuf,
    _home: tempfile::TempDir,
    _folder: tempfile::TempDir,
}

impl Rig {
    fn start() -> Self {
        let home = tempfile::tempdir().expect("home");
        let folder = tempfile::tempdir().expect("folder");
        let gateway = StandaloneGateway::start(home.path());
        let canonical = std::fs::canonicalize(folder.path()).expect("canonical folder");
        Self {
            gateway,
            folder: canonical,
            _home: home,
            _folder: folder,
        }
    }

    fn launch(&self, mode: StartMode) -> Launch {
        Launch {
            mode,
            model: None,
            provider: None,
            effort: None,
            profile: "fixture".to_string(),
            folder: self.folder.clone(),
            record: None,
            bench_replay: None,
            no_ensure: true,
        }
    }

    fn setup(&self) -> RunSetup {
        RunSetup {
            remote_gateway: false,
            remote_host: None,
            herdr: None,
            user_home: Some(self.gateway.home().to_path_buf()),
            home: self.gateway.home().to_path_buf(),
            launch_id: LAUNCH_ID.to_string(),
            preopened: None,
            list_title: None,
            notices: Vec::new(),
            keys: BTreeMap::new(),
            fleet: None,
        }
    }

    /// Where a loop that did not end in time had got to.
    fn stuck(&self, log: &Log, scripted: bool) -> String {
        let log = locked(log);
        let seen = self.gateway.seen();
        let last: Vec<String> = seen
            .iter()
            .rev()
            .take(8)
            .rev()
            .map(|frame| {
                let what = frame.method.as_deref().unwrap_or("answer");
                format!("{what} {} on socket {}", frame.id, frame.connection)
            })
            .collect();
        let written = self.gateway.written();
        let last_written: Vec<&str> = written
            .iter()
            .rev()
            .take(8)
            .rev()
            .map(|frame| frame.method.as_str())
            .collect();
        format!(
            "the loop did not end within 90 s; script finished: {scripted}, session: {:?}, \
             terminal restored: {}, draws: {}, masked cards: {}, last lines: {:?}; \
             {} frames read, last {last:?}; {} written, last {last_written:?}",
            log.session,
            log.restored,
            log.draws,
            log.masked.len(),
            &log.lines[log.lines.len().saturating_sub(4)..],
            seen.len(),
            written.len(),
        )
    }

    /// Run the loop for this launch while the script drives it.
    async fn drive<F, Fut>(&self, mode: StartMode, script: F) -> (Outcome, Log)
    where
        F: FnOnce(Driver) -> Fut,
        Fut: Future<Output = ()>,
    {
        self.drive_launch(self.launch(mode), script).await
    }

    async fn drive_launch<F, Fut>(&self, launch: Launch, script: F) -> (Outcome, Log)
    where
        F: FnOnce(Driver) -> Fut,
        Fut: Future<Output = ()>,
    {
        self.drive_setup(launch, self.setup(), script).await
    }

    async fn drive_setup<F, Fut>(
        &self,
        launch: Launch,
        setup: RunSetup,
        script: F,
    ) -> (Outcome, Log)
    where
        F: FnOnce(Driver) -> Fut,
        Fut: Future<Output = ()>,
    {
        let log = Log::default();
        let mut screen = Probe { log: log.clone() };
        let (inputs, receiver) = mpsc::unbounded_channel();
        let driver = Driver {
            inputs,
            log: log.clone(),
        };
        let limit = Duration::from_secs(90);
        let running = tokio::time::timeout(limit, run(launch, setup, &mut screen, receiver));
        let scripted = std::cell::Cell::new(false);
        let script = async {
            script(driver).await;
            scripted.set(true);
        };
        let running = async {
            running
                .await
                .unwrap_or_else(|_| panic!("{}", self.stuck(&log, scripted.get())))
        };
        // The order matters. The loop's `try_recv` parks this thread for a moment when a sender
        // is halfway through, and that park uses up the thread's one wake-up, whoever it was
        // for. The loop polls everything again afterwards, but a script polled before the loop
        // would never hear of its own. Polled second, it always looks after the last park.
        let (outcome, ()) = tokio::join!(biased; running, script);
        (outcome, log)
    }
}

const STOP_SESSION: &str = "local-session-1";

fn stop_app() -> AppState {
    let mut app = AppState::new(LAUNCH_ID);
    app.profile = "fixture".into();
    opened_effects(
        &mut app,
        OpenedSession::from_snapshot(snapshot_of(&running_turn("/work/proj"))),
    );
    app
}

fn interrupt_holds(effects: &[AppEffect]) -> Vec<bool> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::Interrupt(Effect::Interrupt { hold_queue, .. }) => Some(*hold_queue),
            _ => None,
        })
        .collect()
}

#[test]
fn typed_stop_immediate_and_settled_keys_request_one_hold() {
    use talaria_core::rewind::INTERRUPT_SETTLE_MS;

    let immediate = update(&mut stop_app(), AppMessage::User(UserAction::Interrupt));
    assert_eq!(interrupt_holds(&immediate), [true]);
    let mut app = stop_app();
    for now_ms in [1000, 1300] {
        update(&mut app, AppMessage::Tick { now_ms });
        let effects = update(
            &mut app,
            AppMessage::ForegroundKey(UserAction::InterruptKey),
        );
        assert!(interrupt_holds(&effects).is_empty());
    }
    let effects = update(
        &mut app,
        AppMessage::Tick {
            now_ms: 1300 + INTERRUPT_SETTLE_MS,
        },
    );
    assert_eq!(interrupt_holds(&effects), [true]);
}

#[test]
fn typed_stop_fleet_key_on_foreground_row_does_not_request_a_hold() {
    use talaria_core::fleet::{FleetBackend, FleetRow, RowKey, RowState};
    use talaria_core::fleet_view::{FleetAction, FleetViewInput, FleetViewState};

    let mut app = stop_app();
    let key = RowKey {
        profile: app.profile.clone(),
        session_id: STOP_SESSION.into(),
    };
    app.fleet = Some(FleetViewState::new(Some(key.clone()), 0.0));
    let row = FleetRow {
        context: Default::default(),
        key,
        title: "working".into(),
        state: RowState::Working,
        state_since: 0.0,
        foreground: true,
        message_count: 1,
        backend: FleetBackend::Hermes,
        subscribed: false,
        stale: false,
        gone: false,
        unlisted: false,
        source: None,
        model: None,
        started_at: None,
        outcome: None,
        activity: None,
        cost_usd: None,
        agent: None,
        occupancy: None,
        cost: None,
        terminal_location: None,
    };
    update(
        &mut app,
        AppMessage::FleetView(FleetViewInput::Snapshot {
            version: 1,
            rows: vec![row],
            queue: vec![],
            profiles: vec![],
            scope_note: None,
            link_note: None,
        }),
    );
    let stop = || AppMessage::FleetView(FleetViewInput::Action(FleetAction::Stop));
    assert!(interrupt_holds(&update(&mut app, stop())).is_empty());
    assert_eq!(interrupt_holds(&update(&mut app, stop())), [false]);
}

fn stop_snapshot(rig: &Rig, session: &str) -> Value {
    let mut snapshot = running_turn(&rig.folder.display().to_string());
    snapshot["session_id"] = json!(session);
    snapshot["stored_session_id"] = json!(session);
    snapshot["pending"] = Value::Array(
        (1..=2)
            .map(|i| {
                json!({
                    "admission_id":format!("waiting-{i}"),"input_id":format!("input-{i}"),
                    "text":format!("queued question {i}"),
                    "ref":{"profile_id":"fixture","session_id":session},
                    "authority_epoch":1,"execution_generation":null,"sequence":i,
                    "status":"queued","outcome":null,"steering":false,"controls":["replace"]
                })
            })
            .collect(),
    );
    snapshot
}

fn stop_rig(version: Option<&str>, accept: bool) -> Rig {
    let rig = Rig::start();
    if let Some(version) = version {
        rig.gateway.set_gateway_version(version);
    }
    if accept {
        rig.gateway.accept_hold_queue();
    }
    rig.gateway
        .set_resume_snapshot(stop_snapshot(&rig, STOP_SESSION));
    rig.gateway
        .push_method_result("process.stop", json!({"killed":0,"delegations":0}));
    rig
}

fn stop_mode() -> StartMode {
    StartMode::Resume(Some(STOP_SESSION.into()))
}

fn turn_stop(session: &str, generation: i64, hold: bool) -> (&'static str, Value) {
    let mut params = json!({"session_id":session,"execution_generation":generation});
    if hold {
        params["hold_queue"] = json!(true);
    }
    ("session.interrupt", params)
}

fn process_stop() -> (&'static str, Value) {
    ("process.stop", json!({"session_id":STOP_SESSION}))
}

fn assert_stops(gateway: &MockGateway, expected: &[(&str, Value)]) {
    let seen = gateway.seen();
    let calls = seen
        .iter()
        .filter_map(|frame| {
            let method = frame.method.as_deref()?;
            matches!(method, "session.interrupt" | "process.stop")
                .then(|| (method, frame.params.clone()))
        })
        .collect::<Vec<_>>();
    assert_eq!(calls, expected, "stop requests in wire order");
}

fn assert_hold_notes(log: &Log, count: usize) {
    let screen = locked(log);
    let notes = screen
        .notice_rows
        .iter()
        .filter(|line| {
            let text = line.to_string().to_lowercase();
            text.contains("queue") && text.contains("not held")
        })
        .collect::<Vec<_>>();
    assert_eq!(notes.len(), count, "{:?}", screen.notice_rows);
    for line in notes {
        assert!(
            line.style
                .add_modifier
                .contains(ratatui::style::Modifier::DIM),
            "expected a dim note: {line:?}"
        );
        let line = line.to_string();
        assert!(
            line.starts_with("· ") && line.contains("Stop") && line.contains("connection"),
            "{line}"
        );
        assert!(
            !line.contains("refus")
                && !line.contains("invalid_params")
                && !line.contains(char::is_numeric),
            "{line}"
        );
    }
    assert!(
        !screen
            .lines
            .iter()
            .chain(&screen.cells)
            .any(|line| line.contains("did not stop") || line.contains("invalid_params")),
        "{:?}",
        screen.lines
    );
}

async fn drive_stop(rig: &Rig, action: UserAction, wait_for: &str) -> Log {
    let (outcome, log) = rig
        .drive(stop_mode(), |driver| async move {
            driver.opened().await;
            assert_eq!(locked(&driver.log).queue.as_ref().unwrap().rows.len(), 2);
            driver.send(action);
            rig.gateway.wait_for_request(wait_for, 0).await;
            settle().await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    log
}

#[tokio::test]
async fn typed_stop_retries_only_the_interrupt_after_named_refusal() {
    let rig = stop_rig(Some("1.0.0"), false);
    let log = drive_stop(&rig, UserAction::Submit("/stop".into()), "process.stop").await;
    assert_stops(
        &rig.gateway,
        &[
            turn_stop(STOP_SESSION, 2, true),
            turn_stop(STOP_SESSION, 2, false),
            process_stop(),
        ],
    );
    let violations = rig.gateway.violations();
    assert_eq!(violations.len(), 1);
    assert_eq!(violations[0].fields, ["hold_queue"]);
    assert_hold_notes(&log, 1);
}

#[tokio::test]
async fn typed_stop_holds_two_prompts_and_shows_how_to_resume() {
    let rig = stop_rig(Some("1.0.0"), true);
    let gateway = &rig.gateway;
    let (outcome, log) = rig
        .drive(stop_mode(), |driver| async move {
            driver.opened().await;
            assert_eq!(locked(&driver.log).queue.as_ref().unwrap().rows.len(), 2);
            driver.submit("/stop");
            gateway.wait_for_request("process.stop", 0).await;
            assert_stops(gateway, &[turn_stop(STOP_SESSION, 2, true), process_stop()]);
            gateway
                .send_event(
                    "session.info",
                    json!({"execution_generation":2,"running":false,"queue_held":true}),
                )
                .await;
            eventually("held queue", || {
                locked(&driver.log).queue.as_ref().is_some_and(|q| q.paused)
            })
            .await;
            let queue = locked(&driver.log).queue.clone().unwrap();
            assert_eq!(queue.rows.len(), 2);
            assert!(queue.selected.is_none());
            let text = talaria_tui::queue::render_preview(&queue, 80, true)
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" ");
            assert!(
                text.contains("Stop") && text.contains("/queue resume"),
                "{text}"
            );
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_stops(gateway, &[turn_stop(STOP_SESSION, 2, true), process_stop()]);
    assert_hold_notes(&log, 0);
    gateway.assert_no_violations();
}

#[tokio::test]
async fn typed_stop_older_gateway_still_stops_and_notes_once() {
    let rig = stop_rig(None, false);
    let log = drive_stop(&rig, UserAction::Submit("/stop".into()), "process.stop").await;
    assert_stops(
        &rig.gateway,
        &[turn_stop(STOP_SESSION, 2, false), process_stop()],
    );
    rig.gateway.assert_no_violations();
    assert_hold_notes(&log, 1);
}

#[tokio::test]
async fn typed_stop_idle_only_stops_processes() {
    let rig = stop_rig(Some("1.0.0"), true);
    let mut idle = stop_snapshot(&rig, STOP_SESSION);
    idle["running"] = json!(false);
    rig.gateway.set_resume_snapshot(idle);
    let log = drive_stop(&rig, UserAction::Submit("/stop".into()), "process.stop").await;
    assert_stops(&rig.gateway, &[process_stop()]);
    assert_hold_notes(&log, 0);
}

#[tokio::test]
async fn typed_stop_ctrl_c_holds_without_stopping_processes() {
    let rig = stop_rig(Some("1.0.0"), true);
    let log = drive_stop(&rig, UserAction::Interrupt, "session.interrupt").await;
    assert_stops(&rig.gateway, &[turn_stop(STOP_SESSION, 2, true)]);
    assert_hold_notes(&log, 0);
}

#[tokio::test]
async fn typed_stop_note_and_fallback_memory_belong_to_the_open_session() {
    let rig = stop_rig(Some("1.0.0"), false);
    let gateway = &rig.gateway;
    gateway.add_session_snapshot(stop_snapshot(&rig, "s-two"));
    gateway.set_detached(Some(false));
    let (outcome, log) = rig
        .drive(stop_mode(), |driver| async move {
            driver.opened().await;
            driver.submit("/stop");
            gateway.wait_for_request("process.stop", 0).await;
            gateway.track_generation(STOP_SESSION, 3);
            gateway
                .send_event("message.start", json!({"execution_generation":3}))
                .await;
            eventually("the next turn", || {
                locked(&driver.log).generation == Some(3)
            })
            .await;
            driver.send(UserAction::Interrupt);
            // Both requests in the fallback for the first turn must precede this one.
            eventually("second turn interrupted", || {
                gateway
                    .requests("session.interrupt")
                    .iter()
                    .any(|frame| frame.params["execution_generation"] == 3)
            })
            .await;
            settle().await;
            driver.submit("/resume s-two");
            eventually("new foreground session", || {
                locked(&driver.log).session.as_deref() == Some("s-two")
            })
            .await;
            assert_hold_notes(&driver.log, 1);
            driver.send(UserAction::Interrupt);
            eventually("new session interrupted", || {
                gateway
                    .requests("session.interrupt")
                    .iter()
                    .any(|frame| frame.params["session_id"] == "s-two")
            })
            .await;
            settle().await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_stops(
        gateway,
        &[
            turn_stop(STOP_SESSION, 2, true),
            turn_stop(STOP_SESSION, 2, false),
            process_stop(),
            turn_stop(STOP_SESSION, 3, false),
            turn_stop("s-two", 2, true),
            turn_stop("s-two", 2, false),
        ],
    );
    assert_hold_notes(&log, 2);
}

async fn check_unavailable_hold(version: Option<&str>) {
    use hermes_client::liveness::GatewayDial;
    let rig = stop_rig(Some(version.unwrap_or("1.0.0")), true);
    let gateway = &rig.gateway;
    let launch = rig.launch(stop_mode());
    let mut setup = rig.setup();
    if version.is_none() {
        let dial = GatewayDial::new(setup.home.clone(), launch.profile.clone());
        setup.preopened = Some(
            ConnectionService::open_with_dial(&launch, dial)
                .await
                .unwrap(),
        );
    }
    let (outcome, log) = rig
        .drive_setup(launch, setup, |driver| async move {
            driver.opened().await;
            driver.submit("/stop");
            gateway.wait_for_request("process.stop", 0).await;
            gateway.track_generation(STOP_SESSION, 3);
            gateway
                .send_event("message.start", json!({"execution_generation":3}))
                .await;
            eventually("the next turn", || {
                locked(&driver.log).generation == Some(3)
            })
            .await;
            driver.send(UserAction::Interrupt);
            gateway.wait_for_request("session.interrupt", 1).await;
            settle().await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_stops(
        gateway,
        &[
            turn_stop(STOP_SESSION, 2, false),
            process_stop(),
            turn_stop(STOP_SESSION, 3, false),
        ],
    );
    assert_hold_notes(&log, 1);
}

#[tokio::test]
async fn typed_stop_before_one_notes_once_across_both_stop_sources() {
    check_unavailable_hold(Some("0.23.1")).await;
}

#[tokio::test]
async fn typed_stop_unparseable_version_notes_once() {
    check_unavailable_hold(Some("unparseable")).await;
}

#[tokio::test]
async fn typed_stop_supplied_dial_has_no_discovered_version() {
    check_unavailable_hold(None).await;
}

#[tokio::test]
async fn typed_stop_processes_overlay_stops_only_processes() {
    let rig = stop_rig(Some("1.0.0"), true);
    let action = UserAction::Processes(talaria_core::background::ProcessesIntent::StopAll);
    let log = drive_stop(&rig, action, "process.stop").await;
    assert_stops(&rig.gateway, &[process_stop()]);
    assert_hold_notes(&log, 0);
}

#[tokio::test]
async fn typed_stop_send_now_interrupts_without_a_hold() {
    use talaria_core::queue::{Direction, QueueIntent};
    let rig = stop_rig(Some("1.0.0"), true);
    let gateway = &rig.gateway;
    let (outcome, log) = rig
        .drive(stop_mode(), |driver| async move {
            driver.opened().await;
            for intent in [
                QueueIntent::EnterSelection,
                QueueIntent::Select(Direction::Up),
                QueueIntent::SendNow,
            ] {
                driver.send(UserAction::Queue(intent));
            }
            gateway.wait_for_request("session.interrupt", 0).await;
            settle().await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_stops(gateway, &[turn_stop(STOP_SESSION, 2, false)]);
    assert_hold_notes(&log, 0);
}

#[tokio::test]
async fn typed_stop_peek_interrupts_without_a_hold() {
    use talaria_app::peek::{PeekService, PeekTimeouts};
    let rig = stop_rig(Some("1.0.0"), true);
    rig.gateway
        .add_session_snapshot(stop_snapshot(&rig, "peek-session"));
    let mut peek = PeekService::new(
        rig.launch(StartMode::New),
        rig.gateway.home().into(),
        Arc::new(crate::fake_fleet::FakeFleetSink::new()),
        Box::new(|| "unused".into()),
        PeekTimeouts::scaled_for_tests(),
    );
    peek.open(talaria_core::directory::rows::RowKey {
        profile: "fixture".into(),
        session_id: "peek-session".into(),
    })
    .await
    .expect("peek");
    assert!(matches!(
        peek.stop().await,
        talaria_core::fleet_view::StopOutcome::Stopping
    ));
    assert_stops(&rig.gateway, &[turn_stop("peek-session", 2, false)]);
}

#[tokio::test]
async fn typed_stop_fleet_foreground_row_interrupts_without_a_hold() {
    use talaria_core::fleet_view::FleetViewEffect;
    let rig = stop_rig(Some("1.0.0"), true);
    let ready = talaria_app::app::connect_and_open(
        rig.launch(stop_mode()),
        rig.gateway.home().into(),
        LAUNCH_ID.into(),
        None,
    )
    .await
    .unwrap();
    let mut app = AppState::new(LAUNCH_ID);
    app.profile = "fixture".into();
    opened_effects(&mut app, ready.opened);
    app.set_session_service(ready.service, ready.connection.link);
    let key = talaria_core::directory::rows::RowKey {
        profile: app.profile.clone(),
        session_id: STOP_SESSION.into(),
    };
    talaria_app::fleet_actions::execute(&mut app, FleetViewEffect::Stop(key)).await;
    assert_stops(&rig.gateway, &[turn_stop(STOP_SESSION, 2, false)]);
    assert_eq!(rig.gateway.requests("session.resume").len(), 1);
}

#[tokio::test]
async fn typed_stop_workflow_agent_interrupts_without_a_hold() {
    use talaria_app::workflow_progress::ProgressService;
    use talaria_workflow::progress::live::{ProgressEffect, ProgressState};
    let rig = stop_rig(Some("1.0.0"), true);
    let ready = talaria_app::app::connect_and_open(
        rig.launch(stop_mode()),
        rig.gateway.home().into(),
        LAUNCH_ID.into(),
        None,
    )
    .await
    .unwrap();
    let (_temp, dir) = crate::replay::empty_run();
    let mut service = ProgressService::new(dir.clone());
    let (tx, mut rx) = mpsc::unbounded_channel();
    service.set_connection(Some(ready.connection.link.client()), tx);
    let mut state = ProgressState::blank(dir.manifest());
    service
        .execute(
            &mut state,
            vec![ProgressEffect::Interrupt {
                session_id: STOP_SESSION.into(),
                generation: 2,
            }],
        )
        .await
        .unwrap();
    within(10, "workflow stop reply", rx.recv()).await.unwrap();
    assert_stops(&rig.gateway, &[turn_stop(STOP_SESSION, 2, false)]);
}

#[tokio::test]
async fn typed_stop_settled_interrupt_key_holds_without_stopping_processes() {
    let rig = stop_rig(Some("1.0.0"), true);
    let gateway = &rig.gateway;
    let (outcome, log) = rig
        .drive(stop_mode(), |driver| async move {
            driver.opened().await;
            driver.send(UserAction::InterruptKey);
            driver.send(UserAction::InterruptKey);
            gateway.wait_for_request("session.interrupt", 0).await;
            settle().await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_stops(gateway, &[turn_stop(STOP_SESSION, 2, true)]);
    assert_hold_notes(&log, 0);
}

#[tokio::test]
async fn typed_stop_queue_resume_sends_only_resume() {
    let rig = stop_rig(Some("1.0.0"), true);
    let mut snapshot = stop_snapshot(&rig, STOP_SESSION);
    snapshot["running"] = json!(false);
    snapshot["queue_held"] = json!(true);
    rig.gateway.set_resume_snapshot(snapshot);
    let gateway = &rig.gateway;
    gateway.push_method_result("prompt.resume_queue", json!({
        "instance_id":"fixture-instance","authority_epoch":1,"execution_generation":2,
        "execution_state":"idle","revision":2,"ref":{"session_id":STOP_SESSION,"profile_id":"fixture"}
    }));
    let (outcome, _) = rig
        .drive(stop_mode(), |driver| async move {
            driver.opened().await;
            driver.submit("/queue resume");
            eventually("a queue command", || {
                !gateway.requests("prompt.resume_queue").is_empty()
                    || !gateway.requests("prompt.submit").is_empty()
            })
            .await;
            settle().await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    let calls = gateway
        .seen()
        .into_iter()
        .filter(|frame| {
            frame.method.as_deref().is_some_and(|name| {
                name.starts_with("prompt.")
                    || matches!(name, "session.steer" | "session.interrupt" | "process.stop")
            })
        })
        .map(|frame| (frame.method.unwrap(), frame.params))
        .collect::<Vec<_>>();
    assert_eq!(
        calls,
        [(
            "prompt.resume_queue".into(),
            json!({"session_id":STOP_SESSION})
        )]
    );
}

#[test]
fn typed_stop_queue_resume_with_arguments_queues_literal_text() {
    for (line, expected) in [
        ("/queue add resume", "resume"),
        ("/queue resume foo", "resume foo"),
    ] {
        let mut app = AppState::new(LAUNCH_ID);
        opened_effects(
            &mut app,
            OpenedSession::from_snapshot(snapshot_of(&running_turn("/work/proj"))),
        );
        let effects = submit(&mut app, line);
        let prompts = sent_prompts(&effects);
        assert_eq!(prompts.len(), 1, "{effects:?}");
        assert_eq!(prompts[0].0, expected);
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, AppEffect::Queue(_) | AppEffect::Interrupt(_)))
        );
    }
}

#[test]
fn typed_stop_queue_resume_when_not_held_explains_and_sends_nothing() {
    let mut app = AppState::new(LAUNCH_ID);
    opened_effects(
        &mut app,
        OpenedSession::from_snapshot(snapshot_of(&resume_snapshot("/work/proj"))),
    );
    let effects = submit(&mut app, "/queue resume");
    assert!(
        !effects.iter().any(|e| matches!(
            e,
            AppEffect::Send(_) | AppEffect::Queue(_) | AppEffect::Interrupt(_)
        )),
        "{effects:?}"
    );
    let mut notices = committed_lines(&effects);
    notices.extend(app.view().state.unwrap().cells().iter().map(cell_text));
    assert!(
        notices.iter().any(|n| {
            let text = n.to_lowercase();
            text.contains("not held") || text.contains("nothing") || text.contains("not paused")
        }),
        "{notices:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// Creating and continuing
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn new_session_creates_with_cwd_and_tracks_cursor() {
    let rig = in_process().await;
    let opened = rig.open(new_request()).await.expect("created");

    let frames = rig.mock.requests("session.create");
    assert_eq!(frames.len(), 1);
    assert_eq!(
        sorted_keys(&frames[0].params),
        [
            "cwd",
            "model",
            "provider",
            "reasoning",
            "request_id",
            "source"
        ]
    );
    assert_eq!(frames[0].params["request_id"], REQUEST_ID);
    assert_eq!(frames[0].params["source"], "tui");
    assert_eq!(frames[0].params["cwd"], "/work/proj");
    assert_eq!(frames[0].params["model"], "minimax-m3.1-flash");
    assert_eq!(frames[0].params["provider"], "ollama-cloud");
    assert_eq!(frames[0].params["reasoning"], "high");
    rig.mock.assert_no_violations();

    let recorded = mock_gateway::recorded_create_snapshot();
    assert_eq!(opened.session_id, "local-session-1");
    assert_eq!(
        opened.stored_session_id,
        recorded["stored_session_id"].as_str().unwrap_or_default()
    );
    assert!(!opened.subscription_id.is_empty());
    assert_eq!(opened.info.cwd.as_deref(), Some("/work/proj"));
    assert_eq!(opened.info.model.as_deref(), Some("minimax-m3.1-flash"));
    assert_eq!(opened.info.provider.as_deref(), Some("ollama-cloud"));
    assert_eq!(
        opened.cursor.replay_epoch,
        recorded["replay_epoch"].as_str().unwrap_or_default()
    );
    assert_eq!(
        Some(opened.cursor.last_sequence),
        recorded["last_sequence"].as_u64()
    );
    let expected = SessionState::from_snapshot(snapshot_of(&recorded));
    assert_eq!(opened.state.cells(), expected.cells());

    // The loop hands that cursor to the link when the session arrives.
    let mut state = AppState::new(LAUNCH_ID);
    let effects = opened_effects(&mut state, opened.clone());
    let tracked: Vec<(String, Cursor)> = effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::Track { session_id, cursor } => Some((session_id.clone(), cursor.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(tracked.len(), 1);
    assert_eq!(tracked[0].0, "local-session-1");
    assert_eq!(tracked[0].1.replay_epoch, opened.cursor.replay_epoch);
    assert_eq!(tracked[0].1.last_sequence, opened.cursor.last_sequence);
}

// Slow: the link redials on its back-off ladder, about a second for each lost reply.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_retry_after_unknown_reuses_request_id() {
    // One lost reply: the session was made, the socket dropped, and the retry finds the same one.
    let rig = Rig::start();
    let connection = within(
        30,
        "connecting",
        ConnectionService::open(&rig.launch(StartMode::New), rig.gateway.home(), None),
    )
    .await
    .unwrap_or_else(|failure| panic!("no connection: {}", failure.render()));
    let service = SessionService::with_client(LAUNCH_ID, connection.link.client());
    rig.gateway
        .queue_behavior("session.create", Behavior::DropBeforeReply);
    let opened = within(60, "the create and its retry", service.open(new_request()))
        .await
        .expect("the retry is answered");
    let frames = rig.gateway.requests("session.create");
    assert_eq!(frames.len(), 2, "one frame and one retry");
    assert_eq!(frames[0].params, frames[1].params);
    assert_eq!(frames[0].params["request_id"], REQUEST_ID);
    assert_ne!(frames[0].connection, frames[1].connection);
    assert_eq!(
        rig.gateway.created_sessions().len(),
        1,
        "one session, not two"
    );
    assert_eq!(opened.session_id, rig.gateway.created_sessions()[0]);
    rig.gateway.assert_no_violations();

    // Two lost replies: the launch fails and the text says an empty session may remain.
    let rig = Rig::start();
    let connection = within(
        30,
        "connecting",
        ConnectionService::open(&rig.launch(StartMode::New), rig.gateway.home(), None),
    )
    .await
    .unwrap_or_else(|failure| panic!("no connection: {}", failure.render()));
    let service = SessionService::with_client(LAUNCH_ID, connection.link.client());
    rig.gateway
        .queue_behavior("session.create", Behavior::DropBeforeReply);
    rig.gateway
        .queue_behavior("session.create", Behavior::DropBeforeReply);
    let error = within(60, "the create and its retry", service.open(new_request()))
        .await
        .expect_err("a second loss fails");
    assert_eq!(error, OpenError::Unknown);
    assert_eq!(
        rig.gateway.requests("session.create").len(),
        2,
        "no third try"
    );
    let failure = create_lost_twice();
    assert_eq!(failure.exit_code, 1);
    assert_eq!(
        failure.render(),
        "talaria: the connection dropped while the session was being created; Hermes may have \
         created an empty session.\nNext step: Run the command again.\n"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn continue_sends_latest_with_workspace() {
    let rig = in_process().await;
    let opened = rig
        .open(latest("/work/proj"))
        .await
        .expect("the session of this folder resumes");
    let frames = rig.mock.requests("session.resume");
    assert_eq!(frames.len(), 1);
    assert_eq!(
        sorted_keys(&frames[0].params),
        ["display_projection", "latest", "workspace"]
    );
    assert_eq!(frames[0].params["latest"], "tui");
    assert_eq!(frames[0].params["workspace"], "/work/proj");
    assert_eq!(frames[0].params["display_projection"], true);
    rig.mock.assert_no_violations();
    assert_eq!(opened.info.cwd.as_deref(), Some("/work/proj"));
    let expected = SessionState::from_snapshot(snapshot_of(&resume_snapshot("/work/proj")));
    assert!(!expected.cells().is_empty());
    assert_eq!(opened.state.cells(), expected.cells());
    assert!(
        rig.mock.detaches().is_empty(),
        "a session of this folder is kept"
    );

    // From a subfolder of a repository the workspace is the repository's top level.
    let rig = Rig::start();
    let top = rig.folder.clone();
    let status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&top)
        .status()
        .expect("git runs");
    assert!(status.success(), "git init failed");
    let sub = top.join("sub");
    std::fs::create_dir(&sub).expect("subfolder");
    rig.gateway.set_resume_cwd(Some(&sub.display().to_string()));
    let mut launch = rig.launch(StartMode::Continue);
    launch.folder = std::fs::canonicalize(&sub).expect("canonical subfolder");
    let (outcome, _log) = rig
        .drive_launch(launch, |driver| async move {
            driver.opened().await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    let frames = rig.gateway.requests("session.resume");
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].params["workspace"], top.display().to_string());
    rig.gateway.assert_no_violations();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn continue_refuses_other_or_unknown_folder_and_detaches() {
    // The service: a session of another folder, then one with no folder, each detached again.
    let rig = in_process().await;
    rig.mock.set_resume_cwd(Some("/work/other"));
    let error = rig
        .open(latest("/work/proj"))
        .await
        .expect_err("outside the workspace");
    assert_eq!(
        error,
        OpenError::NotInFolder {
            session_cwd: "/work/other".to_string()
        }
    );
    rig.mock.set_resume_cwd(None);
    let error = rig
        .open(latest("/work/proj"))
        .await
        .expect_err("no folder is reported");
    assert_eq!(error, OpenError::FolderUnknown);

    let detaches = rig.mock.detaches();
    let attaches = rig.mock.attaches();
    assert_eq!(detaches.len(), 2, "each refused session is detached");
    assert_eq!(attaches.len(), 2);
    for (detach, attach) in detaches.iter().zip(&attaches) {
        assert_eq!(detach.session_id, "local-session-1");
        assert_eq!(detach.subscription_id, attach.subscription_id);
        assert!(!detach.had_end_reason);
        assert!(detach.detached);
    }
    for frame in rig.mock.requests("session.detach") {
        assert_eq!(
            sorted_keys(&frame.params),
            ["session_id", "subscription_id"]
        );
    }
    rig.mock.assert_no_violations();
    assert!(
        detach_params("local-session-1", "sub-1")
            .get("end_reason")
            .is_none()
    );

    // The launch: exit 1, the folder text, and nothing about the other session in any output.
    for (cwd, failure) in [
        (Some("/work/other"), nothing_to_continue()),
        (None, folder_unknown()),
    ] {
        let rig = Rig::start();
        rig.gateway.set_resume_cwd(cwd);
        let (outcome, log) = rig
            .drive(StartMode::Continue, |driver| async move {
                driver.finished().await;
            })
            .await;
        assert_eq!(outcome.code, 1);
        assert_eq!(outcome.stderr, failure.render());
        assert!(outcome.stdout.is_empty(), "{}", outcome.stdout);
        for text in ["/work/other", "local-session-1", "stored-1"] {
            assert!(!outcome.stderr.contains(text), "{}", outcome.stderr);
            assert!(!locked(&log).lines.iter().any(|line| line.contains(text)));
        }
        assert!(
            locked(&log).cells.is_empty(),
            "no history of the other session"
        );
        assert_eq!(
            rig.gateway.detaches().len(),
            1,
            "the refused session is detached"
        );
        assert!(!rig.gateway.detaches()[0].had_end_reason);
    }
}

#[test]
fn not_found_texts_are_plain() {
    let missing = nothing_to_continue();
    assert_eq!(missing.exit_code, 1);
    assert_eq!(
        missing.render(),
        "talaria: no earlier session found for this folder.\nNext step: Start a new one with \
         talaria, or choose one with talaria --resume.\n"
    );
    let unknown = resume_not_found("local-session-1", "fixture");
    assert_eq!(unknown.exit_code, 1);
    assert_eq!(
        unknown.render(),
        "talaria: no session with the id local-session-1 in the profile fixture.\nNext step: \
         Session ids belong to one profile. Check --profile, or list sessions with talaria \
         --resume.\n"
    );
    assert_eq!(
        folder_unknown().render(),
        "talaria: the most recent session cannot be checked against this folder.\nNext step: \
         Choose a session with talaria --resume, or start a new one with talaria.\n"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn not_found_is_reported_with_the_right_text_for_each_form() {
    let rig = Rig::start();
    rig.gateway.set_latest_missing(true);
    let (outcome, _log) = rig
        .drive(StartMode::Continue, |driver| async move {
            driver.finished().await;
        })
        .await;
    assert_eq!(outcome.code, 1);
    assert_eq!(outcome.stderr, nothing_to_continue().render());

    let rig = Rig::start();
    let (outcome, _log) = rig
        .drive(
            StartMode::Resume(Some("no-such-session".to_string())),
            |driver| async move {
                driver.finished().await;
            },
        )
        .await;
    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        resume_not_found("no-such-session", "fixture").render()
    );
}

// ---------------------------------------------------------------------------------------------
// Resuming by id
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resume_by_id_notice_when_outside_workspace() {
    assert_eq!(
        other_folder_notice("/work/other"),
        "This session works in /work/other, not in the current folder."
    );
    let workspace = Path::new("/work/proj");
    assert_eq!(
        folder_notice(Some("/work/other"), workspace).as_deref(),
        Some("This session works in /work/other, not in the current folder.")
    );
    assert_eq!(folder_notice(Some("/work/proj"), workspace), None);
    assert_eq!(folder_notice(Some("/work/proj/sub"), workspace), None);
    assert!(folder_notice(Some("/work/proj2"), workspace).is_some());
    assert_eq!(folder_notice(None, workspace), None);

    // In the loop the notice is committed once, only for a session outside the launch folder.
    for case in ["outside", "inside", "unknown"] {
        let rig = Rig::start();
        let cwd = match case {
            "outside" => Some("/work/other".to_string()),
            "inside" => Some(rig.folder.join("sub").display().to_string()),
            _ => None,
        };
        rig.gateway.set_resume_cwd(cwd.as_deref());
        let (outcome, log) = rig
            .drive(
                StartMode::Resume(Some("local-session-1".to_string())),
                |driver| async move {
                    driver.opened().await;
                    settle().await;
                    driver.quit();
                },
            )
            .await;
        assert_eq!(outcome.code, 0, "{}", outcome.stderr);
        let notices = locked(&log)
            .lines
            .iter()
            .filter(|line| line.contains("works in"))
            .count();
        let expected = usize::from(case == "outside");
        assert_eq!(notices, expected, "{case}: {:?}", locked(&log).lines);
        if case == "outside" {
            assert!(locked(&log).lines.iter().any(|line| {
                line.contains("This session works in /work/other, not in the current folder.")
            }));
        }
    }
}

#[tokio::test]
async fn resume_by_id_builds_the_same_cells_as_replay() {
    let rig = in_process().await;
    let snapshot = resume_snapshot("/work/proj");
    let restored = SessionState::from_snapshot(snapshot_of(&snapshot));
    assert!(!user_lines(&restored).is_empty());
    rig.mock.set_resume_snapshot(snapshot);
    let opened = rig
        .open(by_id("local-session-1"))
        .await
        .expect("the session resumes");
    let frames = rig.mock.requests("session.resume");
    assert_eq!(frames.len(), 1);
    assert_eq!(
        sorted_keys(&frames[0].params),
        ["display_projection", "session_id"]
    );
    assert_eq!(frames[0].params["session_id"], "local-session-1");
    assert_eq!(frames[0].params["display_projection"], true);
    rig.mock.assert_no_violations();
    assert_eq!(user_lines(&opened.state), user_lines(&restored));
    assert_eq!(opened.state.cells(), restored.cells());
}

#[tokio::test]
async fn an_archived_conversation_says_so_when_it_opens() {
    for archived in [true, false] {
        let rig = in_process().await;
        let mut snapshot = resume_snapshot("/work/proj");
        snapshot["info"]["archived"] = json!(archived);
        rig.mock.set_resume_snapshot(snapshot);
        let opened = rig
            .open(by_id("local-session-1"))
            .await
            .expect("the session resumes");
        let says = opened
            .launch_notices
            .iter()
            .any(|text| text == talaria_app::sessions::ARCHIVED);
        assert_eq!(says, archived, "{:?}", opened.launch_notices);
    }
}

#[tokio::test]
async fn resume_by_id_rejects_a_snapshot_for_another_session() {
    let rig = in_process().await;
    rig.mock.queue_resume_snapshot(snapshot_named("session-b"));
    let result = rig.open(by_id("session-a")).await;

    let mut state = AppState::new(LAUNCH_ID);
    let effects = match result.clone() {
        Ok(opened) => opened_effects(&mut state, opened),
        Err(_) => Vec::new(),
    };
    assert_eq!(
        session_ids(&result),
        Err(OpenError::MismatchedSession {
            requested: "session-a".to_string(),
            returned: "session-b".to_string(),
        })
    );
    assert!(
        state.opened.is_none(),
        "a substituted session is not installed"
    );
    assert!(
        !tracked_or_resynced(&effects)
            .iter()
            .any(|id| id == "session-b"),
        "a substituted session is not tracked"
    );
}

#[tokio::test]
async fn recover_rejects_a_snapshot_for_another_session() {
    let rig = in_process().await;
    let requested = snapshot_named("session-a");
    rig.mock.queue_resume_snapshot(snapshot_named("session-b"));
    let result = within(
        15,
        "the recovery resume",
        rig.service.recover(gap_for("session-a")),
    )
    .await;

    let mut state = AppState::new(LAUNCH_ID);
    state.opened = Some(OpenedSession::from_snapshot(snapshot_of(&requested)));
    let effects = update(&mut state, AppMessage::Recovered(result.clone()));
    assert_eq!(
        session_ids(&result),
        Err(OpenError::MismatchedSession {
            requested: "session-a".to_string(),
            returned: "session-b".to_string(),
        })
    );
    assert_eq!(
        state
            .opened
            .as_ref()
            .map(|opened| opened.session_id.as_str()),
        Some("session-a"),
        "recovery does not install the substituted session"
    );
    assert!(
        !tracked_or_resynced(&effects)
            .iter()
            .any(|id| id == "session-b"),
        "recovery does not resync the tracker to the substituted session"
    );
    let notice = committed_lines(&effects).join("\n");
    assert!(
        notice.contains("could not be refreshed"),
        "recovery still says the refresh failed: {notice}"
    );
    assert!(
        notice.contains("different session"),
        "recovery names the mismatched snapshot: {notice}"
    );
}

#[tokio::test]
async fn resume_by_id_rejects_an_empty_session_id() {
    let rig = in_process().await;
    rig.mock.queue_resume_snapshot(snapshot_named(""));
    let empty_reply = rig.open(by_id("session-a")).await;
    assert_eq!(
        session_ids(&empty_reply),
        Err(OpenError::MismatchedSession {
            requested: "session-a".to_string(),
            returned: String::new(),
        })
    );

    let rig = in_process().await;
    rig.mock.queue_resume_snapshot(snapshot_named(""));
    let empty_request = rig.open(by_id("")).await;
    assert_eq!(
        session_ids(&empty_request),
        Err(OpenError::MismatchedSession {
            requested: String::new(),
            returned: String::new(),
        })
    );

    let rig = in_process().await;
    rig.mock.queue_resume_snapshot(snapshot_named("session-a"));
    let blank_request = rig.open(by_id("   ")).await;
    assert_eq!(
        session_ids(&blank_request),
        Err(OpenError::MismatchedSession {
            requested: String::new(),
            returned: "session-a".to_string(),
        })
    );
}

#[tokio::test]
async fn matching_snapshot_opens_the_requested_session() {
    let rig = in_process().await;
    let snapshot = snapshot_named("session-a");
    rig.mock.set_resume_snapshot(snapshot.clone());
    let opened = rig
        .open(by_id("session-a"))
        .await
        .expect("a matching snapshot resumes");
    assert_eq!(opened.session_id, "session-a");
    let mut state = AppState::new(LAUNCH_ID);
    let effects = opened_effects(&mut state, opened);
    assert_eq!(
        state
            .opened
            .as_ref()
            .map(|opened| opened.session_id.as_str()),
        Some("session-a")
    );
    assert_eq!(tracked_or_resynced(&effects), ["session-a".to_string()]);

    rig.mock.queue_resume_snapshot(snapshot);
    let recovered = within(
        15,
        "the matching recovery",
        rig.service.recover(gap_for("session-a")),
    )
    .await
    .expect("a matching snapshot recovers");
    assert_eq!(recovered.session_id, "session-a");
    let effects = update(&mut state, AppMessage::Recovered(Ok(recovered)));
    assert_eq!(
        state
            .opened
            .as_ref()
            .map(|opened| opened.session_id.as_str()),
        Some("session-a")
    );
    assert!(
        tracked_or_resynced(&effects)
            .iter()
            .any(|id| id == "session-a")
    );
    assert!(
        !tracked_or_resynced(&effects)
            .iter()
            .any(|id| id == "session-b")
    );
}

#[tokio::test]
async fn resume_restores_open_approval_and_running_turn() {
    let rig = in_process().await;
    let opened = rig
        .open_snapshot(approval_while_running("/work/proj"))
        .await;
    let prompts: Vec<_> = opened.state.open_prompts().collect();
    assert_eq!(prompts.len(), 1, "one open approval");
    assert_eq!(prompts[0].kind, PromptKind::Approval);
    assert_eq!(prompts[0].command.as_deref(), Some("rm -rf .pytest_cache"));
    assert_eq!(prompts[0].choices, ["once", "session", "always", "deny"]);
    assert_eq!(opened.state.turn(), &TurnState::Running);

    let rig = in_process().await;
    let opened = rig.open_snapshot(running_turn("/work/proj")).await;
    assert_eq!(opened.state.turn(), &TurnState::Running);
    assert_eq!(opened.state.open_prompts().count(), 0);

    // A queued admission alone makes no card.
    let rig = in_process().await;
    let mut snapshot = running_turn("/work/proj");
    snapshot["pending"] = json!([{
        "admission_id": "adm-1",
        "authority_epoch": 1,
        "execution_generation": null,
        "input_id": "input-1",
        "outcome": null,
        "ref": {"profile_id": "fixture", "session_id": "local-session-1"},
        "sequence": 1,
        "status": "queued",
        "text": "queued sentence that is not a question",
    }]);
    let opened = rig.open_snapshot(snapshot).await;
    assert_eq!(opened.state.open_prompts().count(), 0);
}

#[tokio::test]
async fn resume_history_is_capped_with_a_marker() {
    let messages: Vec<Value> = (0..120)
        .map(|index| json!({"role": "user", "text": format!("line {index}")}))
        .collect();
    let mut snapshot = with_messages(running_turn("/work/proj"), messages);
    snapshot["running"] = json!(false);
    let state = SessionState::from_snapshot(snapshot_of(&snapshot));
    let lines = resume_history(state.cells(), "untitled session");
    assert_eq!(
        lines[0],
        "\u{2500}\u{2500} Resumed: untitled session \u{2500}\u{2500}"
    );
    assert_eq!(lines[1], "(70 earlier messages not shown)");
    assert_eq!(lines.len(), 52, "{lines:?}");
    assert!(lines[2].contains("line 70"), "{lines:?}");
    assert!(lines[51].contains("line 119"), "{lines:?}");

    // The same through the loop: the separator and marker first, then the last 50 cells.
    let rig = in_process().await;
    let opened = rig.open_snapshot(snapshot.clone()).await;
    let mut app = AppState::new(LAUNCH_ID);
    let effects = opened_effects(&mut app, opened);
    let committed = committed_lines(&effects);
    assert_eq!(
        committed,
        [
            "\u{2500}\u{2500} Resumed: line 0 \u{2500}\u{2500}".to_string(),
            "(70 earlier messages not shown)".to_string()
        ]
    );
    let ranges: Vec<_> = effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::CommitCells(range) => Some(range.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(ranges.len(), 1);
    assert_eq!((ranges[0].start, ranges[0].end), (70, 120));
    assert!(matches!(effects[0], AppEffect::CommitLines(_)));
    assert!(matches!(effects[1], AppEffect::CommitCells(_)));
    assert_eq!(app.committed_cells, 120);
}

#[tokio::test]
async fn resume_separator_title_comes_from_the_session_then_the_list_then_the_first_prompt() {
    let rig = in_process().await;
    let long = format!("{}\nsecond line", "x".repeat(80));
    let separator = |title: &str| format!("\u{2500}\u{2500} Resumed: {title} \u{2500}\u{2500}");

    // The session's own title wins.
    let mut snapshot = mock_gateway::data_snapshot("open_approval.json");
    snapshot["info"]["cwd"] = json!("/work/proj");
    let opened = rig.open_snapshot(snapshot).await;
    let mut app = AppState::new(LAUNCH_ID);
    app.list_title = Some("From the list".to_string());
    let lines = committed_lines(&opened_effects(&mut app, opened));
    assert_eq!(lines[0], separator("Cache"));

    // Then the picked list row's title.
    let messages = vec![json!({"role": "user", "text": long})];
    let mut snapshot = with_messages(running_turn("/work/proj"), messages);
    snapshot["running"] = json!(false);
    let opened = rig.open_snapshot(snapshot.clone()).await;
    let mut app = AppState::new(LAUNCH_ID);
    app.list_title = Some("From the list".to_string());
    let lines = committed_lines(&opened_effects(&mut app, opened));
    assert_eq!(lines[0], separator("From the list"));

    // Then the first line of the first user message. A mark says that more of it follows.
    let opened = rig.open_snapshot(snapshot).await;
    let mut app = AppState::new(LAUNCH_ID);
    let lines = committed_lines(&opened_effects(&mut app, opened));
    assert_eq!(lines[0], separator(&format!("{}…", "x".repeat(59))));

    // Then a fixed name.
    let messages = vec![json!({"role": "assistant", "text": "hello"})];
    let mut snapshot = with_messages(running_turn("/work/proj"), messages);
    snapshot["running"] = json!(false);
    let opened = rig.open_snapshot(snapshot).await;
    let mut app = AppState::new(LAUNCH_ID);
    let lines = committed_lines(&opened_effects(&mut app, opened));
    assert_eq!(lines[0], separator("untitled session"));

    // A new session with no cells commits nothing.
    let created = in_process().await;
    let opened = created.open(new_request()).await.expect("created");
    let mut app = AppState::new(LAUNCH_ID);
    let effects = opened_effects(&mut app, opened);
    assert!(committed_lines(&effects).is_empty());
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::CommitCells(_)))
    );
}

proptest::proptest! {
    #![proptest_config(proptest_config())]
    #[test]
    fn events_at_or_below_snapshot_sequence_are_dropped(seq in 0u64..40u64, last in 0u64..40u64) {
        let cursor = Cursor {
            replay_epoch: "epoch-1".to_string(),
            last_sequence: last,
        };
        let keep = accept_event(&cursor, Some("epoch-1"), Some(seq));
        if seq <= last {
            prop_assert!(!keep);
        } else {
            prop_assert!(keep);
        }
        prop_assert!(accept_event(&cursor, None, Some(seq)));
        prop_assert!(accept_event(&cursor, Some("epoch-1"), None));
        prop_assert!(accept_event(&cursor, Some("epoch-2"), Some(0)));
    }
}

fn proptest_config() -> proptest::test_runner::Config {
    proptest::test_runner::Config {
        cases: 8,
        failure_persistence: None,
        ..proptest::test_runner::Config::default()
    }
}

// ---------------------------------------------------------------------------------------------
// The resume list
// ---------------------------------------------------------------------------------------------

fn row(id: &str, title: Option<&str>, started: Option<f64>, running: bool) -> ListRow {
    ListRow {
        session_id: id.to_string(),
        title: title.map(str::to_string),
        started_at: started,
        model: None,
        message_count: 2,
        running,
    }
}

#[test]
fn resume_list_merges_live_and_stored() {
    let live = ListRow {
        session_id: "same".to_string(),
        title: Some("Live".to_string()),
        started_at: Some(50.0),
        model: Some("minimax-m3.1-flash".to_string()),
        message_count: 2,
        running: true,
    };
    let stored = ListRow {
        session_id: "same".to_string(),
        title: Some("Stored".to_string()),
        started_at: Some(10.0),
        model: None,
        message_count: 9,
        running: false,
    };
    let merged = merge_rows(vec![live], vec![stored]);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].title.as_deref(), Some("Live"));
    assert!(merged[0].running);
    assert_eq!(parse_choice("", merged.len()), Choice::Cancel);
    assert!(matches!(parse_choice("9", 1), Choice::OutOfRange(9)));

    // Newest first, a missing time last, at most twenty.
    let many: Vec<ListRow> = (0..30)
        .map(|index| row(&format!("s{index}"), None, Some(f64::from(index)), false))
        .collect();
    let merged = merge_rows(many, vec![row("none", None, None, false)]);
    assert_eq!(merged.len(), 20);
    assert_eq!(merged[0].session_id, "s29");
    assert_eq!(merged[19].session_id, "s10");
    let merged = merge_rows(
        vec![
            row("a", None, None, false),
            row("b", None, Some(1.0), false),
        ],
        Vec::new(),
    );
    assert_eq!(merged[0].session_id, "b");

    // Ages, placeholders and the working mark.
    let now = 1_000_000.0;
    let rows = vec![
        row("r-now", Some("Fresh"), Some(now - 30.0), true),
        row("r-minutes", None, Some(now - 300.0), false),
        row("r-hours", None, Some(now - 3.0 * 3600.0), false),
        row("r-days", None, Some(now - 2.0 * 86400.0), false),
        row("r-none", None, None, false),
        row("r-future", None, Some(now + 500.0), false),
    ];
    let text = format_rows(&rows, now);
    let line = |id: &str| {
        text.lines()
            .find(|line| line.ends_with(id))
            .unwrap_or_else(|| panic!("no row for {id} in {text}"))
            .to_string()
    };
    assert!(line("r-now").contains("just now"));
    assert!(line("r-now").contains("Fresh"));
    assert!(line("r-now").contains("working"));
    assert!(line("r-minutes").contains("5m ago"));
    assert!(line("r-minutes").contains("(untitled)"));
    assert!(!line("r-minutes").contains("working"));
    assert!(line("r-hours").contains("3h ago"));
    assert!(line("r-days").contains("2d ago"));
    assert!(line("r-none").contains("  -  "));
    assert!(line("r-future").contains("just now"));
    assert_eq!(text.lines().count(), rows.len());
    assert_eq!(parse_choice("2", 6), Choice::Row(2));
    assert_eq!(parse_choice("0", 6), Choice::OutOfRange(0));
    assert_eq!(
        parse_choice("abc-123", 6),
        Choice::Id("abc-123".to_string())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resume_list_reads_both_scopes_and_survives_a_failed_stored_call() {
    let rig = Rig::start();
    rig.gateway.set_list_rows(
        "live",
        vec![mock_gateway::list_row(
            "same",
            "Live",
            Some(50.0),
            Some("m"),
            2,
            true,
        )],
    );
    rig.gateway.set_list_rows(
        "stored",
        vec![
            mock_gateway::list_row("same", "Stored", Some(10.0), None, 9, false),
            mock_gateway::list_row("older", "Older", Some(5.0), None, 1, false),
        ],
    );
    let connection = within(
        30,
        "connecting",
        ConnectionService::open(
            &rig.launch(StartMode::Resume(None)),
            rig.gateway.home(),
            None,
        ),
    )
    .await
    .unwrap_or_else(|failure| panic!("no connection: {}", failure.render()));
    let rows = within(15, "the list", list_sessions(&connection, LAUNCH_ID))
        .await
        .unwrap_or_else(|failure| panic!("no list: {}", failure.render()));
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].session_id, "same");
    assert_eq!(rows[0].title.as_deref(), Some("Live"));
    assert!(rows[0].running);
    assert_eq!(rows[1].session_id, "older");
    let frames = rig.gateway.requests("session.list");
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].params, json!({"scope": "live", "limit": 20}));
    assert_eq!(frames[1].params, json!({"scope": "stored", "limit": 20}));
    rig.gateway.assert_no_violations();

    // The stored call fails: the live rows are used.
    rig.gateway
        .set_list_error("stored", Some("permission_denied"));
    let rows = within(15, "the list", list_sessions(&connection, LAUNCH_ID))
        .await
        .unwrap_or_else(|failure| panic!("no list: {}", failure.render()));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].session_id, "same");

    // The live call fails: the launch fails.
    rig.gateway.set_list_error("live", Some("runtime_draining"));
    let failure = within(15, "the list", list_sessions(&connection, LAUNCH_ID))
        .await
        .expect_err("the live call failed");
    assert_eq!(failure.exit_code, 1);
}

// ---------------------------------------------------------------------------------------------
// Quitting
// ---------------------------------------------------------------------------------------------

const HINT: &str = "Resume this session with:\n  talaria --resume stored-1 --profile fixture\n  talaria -c opens the newest session in this folder.\n";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn picker_search_reaches_the_next_stored_list() {
    use talaria_core::directory::state::{PickerAction, PickerInput};

    let rig = Rig::start();
    let gateway = &rig.gateway;
    let (outcome, _) = rig
        .drive(StartMode::New, |driver| async move {
            driver.opened().await;
            // Only the side connection will see these capabilities.
            gateway.set_list_capabilities(&["session-list-picker-v1", "session-list-cursor-v1"]);
            driver.submit("/resume");
            eventually("initial picker lists", || {
                gateway.requests("session.list").len() == 4
            })
            .await;
            driver.send(UserAction::Picker(PickerInput::Action(
                PickerAction::Search,
            )));
            driver.send(UserAction::Picker(PickerInput::Text('q')));
            eventually("stored session search", || {
                gateway
                    .requests("session.list")
                    .iter()
                    .any(|call| call.params["scope"] == "stored" && call.params["query"] == "q")
            })
            .await;
            driver.send(UserAction::Picker(PickerInput::Escape));
            driver.send(UserAction::Picker(PickerInput::Escape));
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert!(
        gateway
            .requests("session.list")
            .iter()
            .all(|call| call.params["workspace"] == json!(rig.folder)
                && (call.params["scope"] != "live" || call.params.get("query").is_none()))
    );
    gateway.assert_no_violations();
}

fn message_hit(id: &str) -> Value {
    json!({
        "session_id": id, "lineage_root": id, "id": id, "role": "user", "source": "local",
        "snippet": "the >>>zebra<<<", "title": "Notes", "message_count": 2, "archived": false,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_picker_searches_the_messages_when_the_person_stops_typing() {
    use talaria_core::directory::state::{PickerAction, PickerInput};

    let rig = Rig::start();
    let gateway = &rig.gateway;
    gateway.set_search_reply(json!({"results": [message_hit("first"), message_hit("second")]}));
    let (outcome, _) = rig
        .drive(StartMode::New, |driver| async move {
            driver.opened().await;
            gateway.set_list_capabilities(&["session-list-picker-v1", "session-list-cursor-v1"]);
            driver.submit("/resume");
            eventually("initial picker lists", || {
                gateway.requests("session.list").len() == 4
            })
            .await;
            let picker = |input| driver.send(UserAction::Picker(input));
            picker(PickerInput::Action(PickerAction::Search));
            gateway.hold_search(true);
            for letter in "zebr".chars() {
                picker(PickerInput::Text(letter));
            }
            eventually("the first search", || gateway.searches().len() == 1).await;
            // The titles answer while the search is held back, and the next letter too.
            picker(PickerInput::Text('a'));
            eventually("the titles", || {
                gateway
                    .requests("session.list")
                    .iter()
                    .any(|call| call.params["scope"] == "stored" && call.params["query"] == "zebra")
            })
            .await;
            eventually("the second search", || gateway.searches().len() == 2).await;
            assert!(!locked(&driver.log).picker.contains(&"first".to_owned()));
            gateway.hold_search(false);
            eventually("both profiles", || gateway.searches().len() == 3).await;
            eventually("the found ones", || {
                locked(&driver.log)
                    .picker
                    .ends_with(&["first".into(), "second".into()])
            })
            .await;
            picker(PickerInput::Action(PickerAction::Bottom));
            picker(PickerInput::Enter);
            eventually("the last one", || {
                locked(&driver.log).picked.as_deref() == Some("second")
            })
            .await;
            picker(PickerInput::Escape);
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    // The newer search ended the older one before that asked the second profile.
    let searches = gateway.searches();
    let wanted = [
        ("zebr", "default"),
        ("zebra", "default"),
        ("zebra", "fixture"),
    ];
    assert_eq!(searches.len(), wanted.len(), "{searches:?}");
    for (search, (word, profile)) in searches.iter().zip(wanted) {
        let start = format!("/api/sessions/search?q={word}&limit=100&exclude_sources=cron,");
        assert!(search.starts_with(&start), "{search}");
        assert!(search.ends_with(&format!("&profile={profile}")), "{search}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gateway_without_the_search_keeps_the_picker_as_it_was() {
    use talaria_core::directory::state::{PickerAction, PickerInput};
    use talaria_core::directory::words::WordsNote;

    let rig = Rig::start();
    let gateway = &rig.gateway;
    let (outcome, _) = rig
        .drive(StartMode::New, |driver| async move {
            driver.opened().await;
            driver.submit("/resume");
            eventually("the lists", || gateway.requests("session.list").len() == 4).await;
            let picker = |input| driver.send(UserAction::Picker(input));
            picker(PickerInput::Action(PickerAction::Search));
            picker(PickerInput::Paste("zebra".into()));
            eventually("the quiet line", || {
                let why = "this Hermes gateway cannot do it".to_owned();
                locked(&driver.log).picker_notes == [WordsNote::NotSearched(why)]
            })
            .await;
            picker(PickerInput::Escape);
            eventually("the end of the search", || {
                locked(&driver.log).picker_notes.is_empty()
            })
            .await;
            picker(PickerInput::Escape);
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_eq!(gateway.searches().len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quit_detaches_without_end_reason() {
    // With no session there is nothing to detach and nothing to resume: no hint, exit 0.
    let mut empty = AppState::new(LAUNCH_ID);
    assert_eq!(
        quit(&mut empty).await,
        (DetachOutcome::Skipped, 0, String::new())
    );
    assert!(empty.quitting);

    // A session that has a prompt but no connection to detach through: the hint still names
    // the stored id, and the profile when it is not the default.
    let rig = in_process().await;
    let opened = rig.open_snapshot(resume_snapshot("/work/proj")).await;
    let mut state = AppState::new(LAUNCH_ID);
    state.profile = "fixture".to_string();
    opened_effects(&mut state, opened.clone());
    let (_detached, code, hint) = quit(&mut state).await;
    assert_eq!(code, 0);
    assert_eq!(hint, HINT);

    // After the session is gone: exit 1 and no hint. After a failed link: exit 1 and the hint.
    let mut gone = AppState::new(LAUNCH_ID);
    gone.profile = "fixture".to_string();
    opened_effects(&mut gone, opened.clone());
    gone.session_gone = true;
    assert_eq!(
        quit(&mut gone).await,
        (DetachOutcome::Skipped, 1, String::new())
    );
    let mut failed = AppState::new(LAUNCH_ID);
    failed.profile = "fixture".to_string();
    opened_effects(&mut failed, opened);
    failed.link_failed = true;
    assert_eq!(
        quit(&mut failed).await,
        (DetachOutcome::Skipped, 1, HINT.to_string())
    );

    // A session with a prompt: detach, then the exact hint, and exit 0.
    let rig = Rig::start();
    let gateway = &rig.gateway;
    let (outcome, log) = rig
        .drive(StartMode::New, |driver| async move {
            driver.opened().await;
            driver.submit("hello");
            eventually("the prompt to be admitted", || {
                gateway.submissions().len() == 1
            })
            .await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_eq!(outcome.stdout, HINT);
    assert!(outcome.stderr.is_empty(), "{}", outcome.stderr);
    let detaches = rig.gateway.detaches();
    assert_eq!(detaches.len(), 1);
    assert_eq!(detaches[0].session_id, "local-session-1");
    assert_eq!(
        detaches[0].subscription_id,
        rig.gateway.attaches()[0].subscription_id
    );
    assert!(!detaches[0].had_end_reason);
    assert!(detaches[0].detached);
    let frames = rig.gateway.requests("session.detach");
    assert_eq!(frames.len(), 1);
    assert_eq!(
        sorted_keys(&frames[0].params),
        ["session_id", "subscription_id"]
    );
    rig.gateway.assert_no_violations();
    assert!(locked(&log).restored);
    assert!(locked(&log).draws > 0);
    assert_eq!(
        locked(&log).draws_after_restore,
        0,
        "nothing is drawn after the restore"
    );

    // A session nobody wrote to is detached but leaves no hint.
    let rig = Rig::start();
    let (outcome, _log) = rig
        .drive(StartMode::New, |driver| async move {
            driver.opened().await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_eq!(outcome.stdout, "");
    assert_eq!(rig.gateway.detaches().len(), 1);

    // A turn still running is said so above the hint.
    let rig = Rig::start();
    rig.gateway.set_resume_snapshot(running_turn("/work/proj"));
    let (outcome, _log) = rig
        .drive(
            StartMode::Resume(Some("local-session-1".to_string())),
            |driver| async move {
                driver.opened().await;
                driver.quit();
            },
        )
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_eq!(outcome.stdout, format!("{STILL_WORKING}\n{HINT}"));
    assert_eq!(rig.gateway.detaches().len(), 1);
    assert!(!rig.gateway.detaches()[0].had_end_reason);
}

// Slow: the link redials after the drop, about a second.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quit_after_session_gone_skips_the_detach_and_exits_1() {
    let rig = Rig::start();
    let gateway = &rig.gateway;
    let (outcome, _log) = rig
        .drive(StartMode::New, |driver| async move {
            driver.opened().await;
            driver.submit("hello");
            eventually("the prompt to be admitted", || {
                gateway.submissions().len() == 1
            })
            .await;
            settle().await;
            // The re-attach after the reconnect finds no such session.
            gateway.queue_behavior("session.resume", Behavior::Refuse("not_found".to_string()));
            gateway.kill_connection().await;
            driver.line(SESSION_GONE_NOTICE).await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 1, "{}", outcome.stderr);
    assert_eq!(outcome.stdout, "", "no hint for a session that is gone");
    assert!(rig.gateway.detaches().is_empty(), "nothing is detached");
}

// Slow: the link tries to redial after the drop and gives up.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quit_after_a_failed_link_skips_the_detach_but_prints_the_hint() {
    let rig = Rig::start();
    let gateway = &rig.gateway;
    let socket = rig.gateway.home().join("gateway.sock");
    let (outcome, log) = rig
        .drive(StartMode::New, |driver| async move {
            driver.opened().await;
            driver.submit("hello");
            eventually("the prompt to be admitted", || {
                gateway.submissions().len() == 1
            })
            .await;
            settle().await;
            // A gateway node that is no longer a socket is something the link will not retry.
            std::fs::remove_file(&socket).expect("the socket is there");
            std::fs::write(&socket, b"").expect("a file in its place");
            gateway.kill_connection().await;
            driver.line("Next step:").await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 1, "{}", outcome.stderr);
    assert_eq!(outcome.stdout, HINT, "the session is still on the gateway");
    assert!(rig.gateway.detaches().is_empty(), "nothing is detached");
    assert!(locked(&log).restored);
}

// Slow: the second case waits the full five seconds.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quit_while_connecting_detaches_a_late_session() {
    // Nothing is in flight: nothing to wait for, nothing to detach, no hint.
    let mut idle = AppState::new(LAUNCH_ID);
    assert_eq!(
        quit_while_opening(&mut idle).await,
        (DetachOutcome::Skipped, 0, String::new())
    );

    // The reply arrives after two seconds: the quit waits for it, detaches, and prints no hint.
    let rig = Rig::start();
    rig.gateway
        .queue_behavior("session.create", Behavior::Delay(Duration::from_secs(2)));
    let gateway = &rig.gateway;
    let started = Instant::now();
    let (outcome, log) = rig
        .drive(StartMode::New, |driver| async move {
            gateway.wait_for_request("session.create", 0).await;
            driver.submit("typed before the session exists");
            driver.quit();
            driver.finished().await;
        })
        .await;
    assert!(
        started.elapsed() < Duration::from_secs(9),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_eq!(outcome.stdout, "", "no prompt was sent, so no hint");
    let detaches = rig.gateway.detaches();
    assert_eq!(detaches.len(), 1, "the late session is detached");
    assert_eq!(detaches[0].session_id, "local-session-1");
    assert!(!detaches[0].had_end_reason);
    assert!(
        rig.gateway.submissions().is_empty(),
        "a prompt typed before the session existed is not sent after a quit"
    );
    assert!(
        outcome.stderr.contains("1 typed prompt was never sent:"),
        "{}",
        outcome.stderr
    );
    assert!(outcome.stderr.contains("  typed before the session exists"));
    assert!(locked(&log).restored);

    // No reply at all: the quit gives up after five seconds and detaches nothing.
    let rig = Rig::start();
    rig.gateway
        .queue_behavior("session.create", Behavior::Silent);
    let gateway = &rig.gateway;
    let started = Instant::now();
    let (outcome, _log) = rig
        .drive(StartMode::New, |driver| async move {
            gateway.wait_for_request("session.create", 0).await;
            driver.quit();
            driver.finished().await;
        })
        .await;
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_secs(4) && waited < Duration::from_secs(9),
        "waited {waited:?}"
    );
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_eq!(outcome.stdout, "");
    assert!(rig.gateway.detaches().is_empty());
}

// ---------------------------------------------------------------------------------------------
// Gaps
// ---------------------------------------------------------------------------------------------

/// Tell the app that the gateway dropped events it cannot replay: the link raises a gap for the
/// tracked session.
async fn overflow(gateway: &MockGateway) {
    let epoch = mock_gateway::recorded_resume_snapshot()["replay_epoch"].clone();
    gateway
        .send_event_params(json!({
            "type": "session.replay_gap",
            "session_id": gateway.session_id(),
            "replay_epoch": epoch,
            "payload": {"latest_seq": 100, "replay_epoch": epoch},
        }))
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gap_resumes_rebuilds_resyncs_without_duplicates() {
    // A gap whose snapshot starts with the cells already shown: only the new cell is committed.
    let rig = Rig::start();
    let folder = rig.folder.display().to_string();
    let first = resume_snapshot(&folder);
    let mut messages = first["display_messages"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    messages.push(json!({"role": "user", "text": "And one more thing."}));
    let extended = with_messages(first.clone(), messages);
    rig.gateway.set_resume_snapshot(first.clone());
    let gateway = &rig.gateway;
    let next = extended.clone();
    let (outcome, log) = rig
        .drive(
            StartMode::Resume(Some("local-session-1".to_string())),
            |driver| async move {
                driver.opened().await;
                settle().await;
                gateway.queue_resume_snapshot(next);
                overflow(gateway).await;
                driver.line(REFRESHED_NOTICE).await;
                settle().await;
                driver.quit();
            },
        )
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    let resumes = rig.gateway.requests("session.resume");
    assert_eq!(resumes.len(), 2, "the launch's resume and one recovery");
    assert_eq!(
        resumes[1].params,
        json!({"session_id": "local-session-1", "display_projection": true})
    );
    let compat_notice = "notice: This gateway runs Hermes 0.22.4, older than v0.23.0, the oldest this Talaria was tested against, so some features may not work. See docs/compatibility.md.".to_string();
    let initial_len = SessionState::from_snapshot(snapshot_of(&first))
        .cells()
        .len();
    let mut shown: Vec<String> = SessionState::from_snapshot(snapshot_of(&extended))
        .cells()
        .iter()
        .map(cell_text)
        .collect();
    shown.insert(initial_len, compat_notice.clone());
    assert_eq!(
        locked(&log).cells,
        shown,
        "each cell is committed once, in order"
    );
    assert!(
        !locked(&log)
            .lines
            .iter()
            .any(|line| line.contains("Transcript refreshed"))
    );
    assert_eq!(
        locked(&log)
            .lines
            .iter()
            .filter(|line| line.contains(REFRESHED_NOTICE))
            .count(),
        1
    );
    // The later detach names the subscription the recovery received.
    let detaches = rig.gateway.detaches();
    assert_eq!(detaches.len(), 1);
    assert_eq!(rig.gateway.attaches().len(), 2);
    assert_eq!(
        detaches[0].subscription_id,
        rig.gateway.attaches()[1].subscription_id
    );
    rig.gateway.assert_no_violations();

    // A gap whose snapshot does not start with what was shown: the transcript is shown again.
    let rig = Rig::start();
    let folder = rig.folder.display().to_string();
    let first = resume_snapshot(&folder);
    let mut messages = first["display_messages"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    messages[0] = json!({"role": "user", "text": "A different first message."});
    let rewritten = with_messages(first.clone(), messages);
    rig.gateway.set_resume_snapshot(first.clone());
    let gateway = &rig.gateway;
    let next = rewritten.clone();
    let (_outcome, log) = rig
        .drive(
            StartMode::Resume(Some("local-session-1".to_string())),
            |driver| async move {
                driver.opened().await;
                settle().await;
                gateway.queue_resume_snapshot(next);
                overflow(gateway).await;
                driver.line(REFRESHED_NOTICE).await;
                settle().await;
                driver.quit();
            },
        )
        .await;
    let before: Vec<String> = SessionState::from_snapshot(snapshot_of(&first))
        .cells()
        .iter()
        .map(cell_text)
        .collect();
    let after: Vec<String> = SessionState::from_snapshot(snapshot_of(&rewritten))
        .cells()
        .iter()
        .map(cell_text)
        .collect();
    let committed = locked(&log).cells.clone();
    let mut expected = before;
    expected.push(compat_notice);
    expected.extend(after);
    assert_eq!(committed, expected);
    let lines = locked(&log).lines.clone();
    let marker = lines
        .iter()
        .position(|line| line.contains("\u{2500}\u{2500} Transcript refreshed \u{2500}\u{2500}"))
        .unwrap_or_else(|| panic!("no refresh marker in {lines:?}"));
    assert!(
        marker
            < lines
                .iter()
                .position(|line| line.contains(REFRESHED_NOTICE))
                .unwrap_or(0)
    );
}

/// A user row Hermes wrote, as a resumed snapshot holds it: drawn as one diagnostic notice.
fn injected_row() -> Value {
    json!({
        "role": "user",
        "text": "[ASYNC DELEGATION BATCH COMPLETE — deleg_0001]\nTask 1: check the parser\nResult: ok",
        "display_kind": "async_delegation_complete",
        "display_metadata": {
            "display_text": "Subagent Tasks Completed: check the parser (1 task)",
            "notification_category": "diagnostic"
        }
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gap_after_a_turn_hermes_wrote_keeps_what_was_shown() {
    // Resumed: the snapshot already held the notice of a turn Hermes wrote. A gap whose snapshot
    // only adds a message commits that message and nothing else.
    let rig = Rig::start();
    let folder = rig.folder.display().to_string();
    let base = resume_snapshot(&folder);
    let mut messages = base["display_messages"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    messages.push(injected_row());
    messages.push(json!({"role": "assistant", "text": "Subagent done."}));
    let first = with_messages(base.clone(), messages.clone());
    messages.push(json!({"role": "user", "text": "And one more thing."}));
    let extended = with_messages(base, messages);
    rig.gateway.set_resume_snapshot(first.clone());
    let gateway = &rig.gateway;
    let next = extended.clone();
    let (outcome, log) = rig
        .drive(
            StartMode::Resume(Some("local-session-1".to_string())),
            |driver| async move {
                driver.opened().await;
                settle().await;
                gateway.queue_resume_snapshot(next);
                overflow(gateway).await;
                driver.line(REFRESHED_NOTICE).await;
                settle().await;
                driver.quit();
            },
        )
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    let lines = locked(&log).lines.clone();
    assert!(
        !lines
            .iter()
            .any(|line| line.contains("Transcript refreshed")),
        "gap recovery reprinted the transcript: {lines:#?}"
    );
    let notices = locked(&log)
        .cells
        .iter()
        .filter(|cell| cell.contains("Subagent Tasks Completed"))
        .count();
    assert_eq!(notices, 1, "the notice is committed once");
}

#[test]
fn gap_after_a_live_turn_hermes_wrote_keeps_what_was_shown() {
    // Live: the notice came from message.start, as a diagnostic. The snapshot draws the same
    // notice from the stored row, so the gap commits only the new message.
    let base = resume_snapshot("/work/proj");
    let mut messages = base["display_messages"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let row = injected_row();
    messages.push(row.clone());
    messages.push(json!({"role": "assistant", "text": "Subagent done."}));
    messages.push(json!({"role": "user", "text": "And one more thing."}));
    let extended = with_messages(base.clone(), messages);
    let mut state = AppState::new(LAUNCH_ID);
    update(
        &mut state,
        AppMessage::Opened {
            opened: OpenedSession::from_snapshot(snapshot_of(&base)),
            notice: None,
        },
    );
    let session = state
        .opened
        .as_ref()
        .map(|opened| opened.session_id.clone())
        .unwrap_or_default();
    let frames = [
        (
            "message.start",
            json!({
                "display_kind": row["display_kind"],
                "display_text": row["display_metadata"]["display_text"],
                "text": row["text"],
                "notification_category": "diagnostic"
            }),
        ),
        ("message.delta", json!({"text": "Subagent done."})),
        ("message.complete", json!({"outcome": "completed"})),
    ];
    // After the snapshot's last sequence, so the events are new.
    for (seq, (kind, payload)) in (20_u64..).zip(frames) {
        let raw = json!({
            "type": kind,
            "session_id": session,
            "seq": seq,
            "replay_epoch": base["replay_epoch"],
            "authority_epoch": 1,
            "execution_generation": 3,
            "admission_id": "adm-hermes",
            "payload": payload,
        });
        let frame = EventFrame::from_params(&raw).expect("contract event");
        update(
            &mut state,
            AppMessage::Link(LinkEvent::Inbound {
                item: hermes_client::Inbound::Event(hermes_client::InboundEvent {
                    generation: hermes_client::Generation(1),
                    frame,
                    raw,
                }),
                replayed: false,
            }),
        );
    }
    let shown: Vec<String> = state
        .opened
        .as_ref()
        .map(|opened| opened.state.cells().iter().map(cell_text).collect())
        .unwrap_or_default();
    assert!(
        shown
            .iter()
            .any(|cell| cell.contains("Subagent Tasks Completed")),
        "the live notice is drawn: {shown:#?}"
    );
    let effects = update(
        &mut state,
        AppMessage::Recovered(Ok(OpenedSession::from_snapshot(snapshot_of(&extended)))),
    );
    let refreshed = effects.iter().any(|effect| {
        matches!(effect, AppEffect::CommitLines(lines)
            if lines.iter().any(|line| line.contains("Transcript refreshed")))
    });
    assert!(
        !refreshed,
        "gap recovery reprinted the transcript: {effects:#?}"
    );
}

#[test]
fn gap_after_a_live_plugin_card_draws_the_card_once() {
    // Live: the card came from plugin.card. Hermes also stores it as a user row whose text is a
    // line written for the model and whose display text is the card, as v0.23.5
    // `gateway/plugin_cards.py` and `gateway/session_completion_notes.py` write it. The snapshot
    // draws the same notice from that row, so the gap commits only the newer message.
    const CARD: &str = "[read more](https://example.invalid/card) \x1b[31mliteral\x1b[0m";
    const MODEL_LINE: &str = "[example-plugin posted a card 0123456789abcdef]";
    let base = resume_snapshot("/work/proj");
    let mut messages = base["display_messages"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    messages.push(json!({
        "role": "user",
        "text": MODEL_LINE,
        "display_kind": "plugin_card",
        "display_metadata": {
            "completion_note": ["plugin-card:example-plugin:card-1"],
            "display_text": CARD,
            "plugin_card": {"plugin_id": "example-plugin", "card_id": "card-1",
                "directive": {"name": "open", "attrs": {"url": "https://example.invalid/action"}}}
        }
    }));
    messages.push(json!({"role": "user", "text": "And one more thing."}));
    let extended = with_messages(base.clone(), messages);
    let mut state = AppState::new(LAUNCH_ID);
    update(
        &mut state,
        AppMessage::Opened {
            opened: OpenedSession::from_snapshot(snapshot_of(&base)),
            notice: None,
        },
    );
    let session = state
        .opened
        .as_ref()
        .map(|opened| opened.session_id.clone())
        .unwrap_or_default();
    let raw = json!({
        "type": "plugin.card",
        "session_id": session,
        "seq": 20,
        "replay_epoch": base["replay_epoch"],
        "authority_epoch": 1,
        "payload": {
            "plugin_id": "example-plugin", "card_id": "card-1", "text": CARD,
            "directive": {"name": "open", "attrs": {"url": "https://example.invalid/action"}}
        },
    });
    let frame = EventFrame::from_params(&raw).expect("contract event");
    let live = update(
        &mut state,
        AppMessage::Link(LinkEvent::Inbound {
            item: hermes_client::Inbound::Event(hermes_client::InboundEvent {
                generation: hermes_client::Generation(1),
                frame,
                raw,
            }),
            replayed: false,
        }),
    );
    // Drawing is the only thing the card causes: no call, no command, no opened link.
    assert!(
        live.iter()
            .all(|effect| matches!(effect, AppEffect::CommitCells(_) | AppEffect::Redraw)),
        "a card did more than draw: {live:#?}"
    );
    let committed = |state: &AppState, effects: &[AppEffect]| -> Vec<String> {
        let cells = state
            .opened
            .as_ref()
            .map(|opened| opened.state.cells())
            .unwrap_or_default();
        effects
            .iter()
            .filter_map(|effect| match effect {
                AppEffect::CommitCells(range) => Some(range.clone()),
                _ => None,
            })
            .flatten()
            .filter_map(|index| cells.get(index).map(cell_text))
            .collect()
    };
    assert_eq!(committed(&state, &live), [format!("notice: {CARD}")]);
    let effects = update(
        &mut state,
        AppMessage::Recovered(Ok(OpenedSession::from_snapshot(snapshot_of(&extended)))),
    );
    assert!(
        !committed_lines(&effects)
            .iter()
            .any(|line| line.contains("Transcript refreshed")),
        "gap recovery reprinted the transcript: {effects:#?}"
    );
    let after = committed(&state, &effects);
    assert_eq!(
        after,
        ["user: And one more thing.".to_string()],
        "gap recovery commits only the newer message"
    );
    let all: Vec<String> = state
        .opened
        .as_ref()
        .map(|opened| opened.state.cells().iter().map(cell_text).collect())
        .unwrap_or_default();
    assert_eq!(all.iter().filter(|cell| cell.contains(CARD)).count(), 1);
    assert!(
        !all.iter().any(|cell| cell.contains(MODEL_LINE)),
        "the model-facing row text was drawn: {all:#?}"
    );
}

/// The stored rows of a turn that asked one question, wrote a line of commentary and ran one
/// command, as the pinned gateway's display projection writes them: tool rows carry their
/// arguments, not their result, and the commentary row does not say it was interim.
fn question_and_command_rows(command: &str) -> Vec<Value> {
    // synthetic
    vec![
        json!({"role": "tool", "name": "clarify", "tool_call_id": "call-q1",
               "context": "Which parser first?",
               "args": {"questions": [{"question": "Which parser first?", "choices": ["fast", "strict"]}]}}),
        json!({"role": "assistant", "text": "Running the tests."}),
        json!({"role": "tool", "name": "terminal", "tool_call_id": "call-t1",
               "context": command, "args": {"command": command}}),
        json!({"role": "assistant", "text": "All tests pass."}),
    ]
}

/// Opens `base`, then plays the same turn live: the question asked and settled, the commentary
/// sent as `message.interim`, the command run with its result and duration, and the reply.
/// Returns the state with that turn shown.
fn live_question_and_command_turn(base: &Value) -> AppState {
    let mut state = AppState::new(LAUNCH_ID);
    update(
        &mut state,
        AppMessage::Opened {
            opened: OpenedSession::from_snapshot(snapshot_of(base)),
            notice: None,
        },
    );
    let session = state
        .opened
        .as_ref()
        .map(|opened| opened.session_id.clone())
        .unwrap_or_default();
    let question =
        json!({"questions": [{"question": "Which parser first?", "choices": ["fast", "strict"]}]});
    let frames = [
        ("message.start", json!({})),
        (
            "tool.start",
            json!({"tool_id": "call-q1", "name": "clarify",
                   "context": "Which parser first?", "args": question}),
        ),
        (
            "clarify.request",
            json!({"kind": "clarify", "prompt_id": "q1", "execution_generation": 3,
                   "question": "Which parser first?", "choices": ["fast", "strict"],
                   "multi_select": false}),
        ),
        (
            "clarify.settled",
            json!({"prompt_id": "q1", "execution_generation": 3}),
        ),
        (
            "tool.complete",
            json!({"tool_id": "call-q1", "name": "clarify", "duration_s": 4.2,
                   "result": json!({"responses": [{"question": "Which parser first?",
                       "status": "answered", "user_response": "strict"}],
                       "outcome": "submitted"}).to_string()}),
        ),
        (
            "message.interim",
            json!({"text": "Running the tests.", "already_streamed": false}),
        ),
        (
            "tool.start",
            json!({"tool_id": "call-t1", "name": "terminal", "context": "cargo test",
                   "args": {"command": "cargo test"}}),
        ),
        (
            "tool.complete",
            json!({"tool_id": "call-t1", "name": "terminal", "duration_s": 1.5,
                   "summary": "ran 3 tests",
                   "result": json!({"output": "3 passed", "exit_code": 0}).to_string()}),
        ),
        ("message.delta", json!({"text": "All tests pass."})),
        ("message.complete", json!({"outcome": "completed"})),
    ];
    for (seq, (kind, payload)) in (20_u64..).zip(frames) {
        let raw = json!({
            "type": kind,
            "session_id": session,
            "seq": seq,
            "replay_epoch": base["replay_epoch"],
            "authority_epoch": 1,
            "execution_generation": 3,
            "admission_id": "adm-live",
            "payload": payload,
        });
        let frame = EventFrame::from_params(&raw).expect("contract event");
        update(
            &mut state,
            AppMessage::Link(LinkEvent::Inbound {
                item: hermes_client::Inbound::Event(hermes_client::InboundEvent {
                    generation: hermes_client::Generation(1),
                    frame,
                    raw,
                }),
                replayed: false,
            }),
        );
    }
    state
}

fn transcript_refreshed(effects: &[AppEffect]) -> bool {
    effects.iter().any(|effect| {
        matches!(effect, AppEffect::CommitLines(lines)
            if lines.iter().any(|line| line.contains("Transcript refreshed")))
    })
}

#[test]
fn gap_after_a_live_question_and_command_keeps_what_was_shown() {
    // Live, the command's row has an outcome, a duration and a summary, the question has a
    // prompt row and the commentary is marked interim; the stored rows have none of those. They
    // are still the same cells, so the gap commits only the new message.
    let base = resume_snapshot("/work/proj");
    let mut messages = base["display_messages"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    messages.extend(question_and_command_rows("cargo test"));
    messages.push(json!({"role": "user", "text": "And one more thing."}));
    let extended = with_messages(base.clone(), messages);
    let mut state = live_question_and_command_turn(&base);
    let shown: Vec<String> = state
        .opened
        .as_ref()
        .map(|opened| opened.state.cells().iter().map(cell_text).collect())
        .unwrap_or_default();
    assert!(
        shown.iter().any(|cell| cell.starts_with("prompt:")),
        "the live question has its prompt row: {shown:#?}"
    );
    let interim = state.opened.as_ref().is_some_and(|opened| {
        opened.state.cells().iter().any(
            |cell| matches!(cell, Cell::Assistant(a) if a.interim && a.text == "Running the tests."),
        )
    });
    assert!(interim, "the live commentary is interim: {shown:#?}");
    let effects = update(
        &mut state,
        AppMessage::Recovered(Ok(OpenedSession::from_snapshot(snapshot_of(&extended)))),
    );
    assert!(
        !transcript_refreshed(&effects),
        "gap recovery reprinted the transcript: {effects:#?}"
    );
    let total = state
        .opened
        .as_ref()
        .map_or(0, |opened| opened.state.cells().len());
    let committed: Vec<_> = effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::CommitCells(range) => Some(range.clone()),
            _ => None,
        })
        .collect();
    assert!(
        committed.iter().all(|range| range.end - range.start <= 1)
            && committed.iter().all(|range| range.end == total),
        "only the new message is committed: {committed:?} of {total}"
    );
}

#[test]
fn gap_after_a_live_command_that_differs_reprints_the_transcript() {
    // The stored command is not the one shown: a real difference still shows the transcript
    // again.
    let base = resume_snapshot("/work/proj");
    let mut messages = base["display_messages"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    messages.extend(question_and_command_rows("cargo build"));
    let extended = with_messages(base.clone(), messages);
    let mut state = live_question_and_command_turn(&base);
    let effects = update(
        &mut state,
        AppMessage::Recovered(Ok(OpenedSession::from_snapshot(snapshot_of(&extended)))),
    );
    assert!(
        transcript_refreshed(&effects),
        "a different command was not shown again: {effects:#?}"
    );
}

/// Plays these frames on the open session, after the snapshot's last sequence.
fn play_live(state: &mut AppState, base: &Value, frames: Vec<(&str, Value)>) {
    let session = state
        .opened
        .as_ref()
        .map(|opened| opened.session_id.clone())
        .unwrap_or_default();
    for (seq, (kind, payload)) in (20_u64..).zip(frames) {
        let raw = json!({
            "type": kind,
            "session_id": session,
            "seq": seq,
            "replay_epoch": base["replay_epoch"],
            "authority_epoch": 1,
            "execution_generation": 3,
            "admission_id": "adm-live",
            "payload": payload,
        });
        let frame = EventFrame::from_params(&raw).expect("contract event");
        update(
            state,
            AppMessage::Link(LinkEvent::Inbound {
                item: hermes_client::Inbound::Event(hermes_client::InboundEvent {
                    generation: hermes_client::Generation(1),
                    frame,
                    raw,
                }),
                replayed: false,
            }),
        );
    }
}

fn opened_on(base: &Value) -> AppState {
    let mut state = AppState::new(LAUNCH_ID);
    update(
        &mut state,
        AppMessage::Opened {
            opened: OpenedSession::from_snapshot(snapshot_of(base)),
            notice: None,
        },
    );
    state
}

fn failed_session(layer: &str, code: &str, retryable: bool) -> AppState {
    let mut base = snapshot_named("failed-session");
    base["running"] = json!(false);
    base["last_sequence"] = json!(1);
    let mut state = opened_on(&base);
    play_live(
        &mut state,
        &base,
        vec![
            ("message.start", json!({})),
            (
                "message.complete",
                json!({
                    "status":"error", "error":"Try later.",
                    "error_surface":{"layer":layer,"code":code,"retryable":retryable}
                }),
            ),
        ],
    );
    state
}

fn failure_action(state: &AppState, key: Option<talaria_core::session::FailureKey>) -> UserAction {
    UserAction::Failure {
        source_epoch: state.source_epoch,
        notice_id: state
            .opened
            .as_ref()
            .unwrap()
            .state
            .failure_notice_id()
            .unwrap(),
        key,
    }
}

#[test]
fn failure_card_keys_dispatch_the_same_actions_as_typed_commands() {
    use talaria_core::session::FailureKey::*;
    for (layer, code, retryable, key, command) in [
        ("provider", "busy", true, Continue, "continue"),
        ("provider", "busy", true, Resend, "/retry"),
        ("streaming", "drop", true, SwitchModel, "/model"),
        ("provider", "context_overflow", false, Compact, "/compact"),
        ("auth", "auth", false, OpenProviders, "/providers"),
        ("gateway", "loop_error", false, RunDoctor, "/doctor"),
    ] {
        let mut from_card = failed_session(layer, code, retryable);
        let mut typed = failed_session(layer, code, retryable);
        let action = failure_action(&from_card, Some(key));
        let actual = update(&mut from_card, AppMessage::User(action));
        let expected = submit(&mut typed, command);
        let names =
            |effects: &[AppEffect]| effects.iter().map(<&'static str>::from).collect::<Vec<_>>();
        assert_eq!(names(&actual), names(&expected), "{command}");
        assert_eq!(sent_prompts(&actual), sent_prompts(&expected), "{command}");
        assert_eq!(
            committed_lines(&actual),
            committed_lines(&expected),
            "{command}"
        );
        assert!(
            from_card
                .opened
                .as_ref()
                .unwrap()
                .state
                .failed_turn()
                .is_none()
        );
        assert_eq!(key.command(), Some(command));
    }
}

#[test]
fn failure_card_rechecks_offered_keys_and_retires_on_switch_or_dismissal() {
    use talaria_core::session::FailureKey::Resend;
    let no_action = |effects: Vec<AppEffect>| {
        assert!(
            effects.iter().all(|e| matches!(e, AppEffect::Redraw)),
            "{effects:?}"
        );
    };
    let mut state = failed_session("billing", "billing", true);
    let forbidden = failure_action(&state, Some(Resend));
    no_action(update(&mut state, AppMessage::User(forbidden)));
    assert!(state.opened.as_ref().unwrap().state.failed_turn().is_some());
    let dismiss = failure_action(&state, None);
    update(&mut state, AppMessage::User(dismiss));
    assert!(state.opened.as_ref().unwrap().state.failed_turn().is_none());

    let mut state = failed_session("provider", "busy", true);
    let stale = failure_action(&state, Some(Resend));
    let open = |id| OpenedSession::from_snapshot(snapshot_of(&snapshot_named(id)));
    opened_effects(&mut state, open("other-session"));
    no_action(update(&mut state, AppMessage::User(stale)));
    assert!(state.opened.as_ref().unwrap().state.failed_turn().is_none());
    opened_effects(&mut state, open("failed-session"));
    assert!(state.opened.as_ref().unwrap().state.failed_turn().is_none());
}

/// Recovers from `extended` after a gap and returns whether the transcript was shown again,
/// and the cell ranges committed, with the count of cells the fresh state holds.
fn recover_from(
    state: &mut AppState,
    extended: &Value,
) -> (bool, Vec<std::ops::Range<usize>>, usize) {
    let effects = update(
        state,
        AppMessage::Recovered(Ok(OpenedSession::from_snapshot(snapshot_of(extended)))),
    );
    let committed = effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::CommitCells(range) => Some(range.clone()),
            _ => None,
        })
        .collect();
    let total = state
        .opened
        .as_ref()
        .map_or(0, |opened| opened.state.cells().len());
    (transcript_refreshed(&effects), committed, total)
}

/// A routed Hivecode prompt shown live as typed (`typed`), then a gap whose snapshot holds the
/// row Hermes stored for it (`stored`, the request as Hermes folds it).
fn gap_after_routed_prompt(
    typed: &str,
    stored: &str,
) -> (bool, Vec<std::ops::Range<usize>>, usize) {
    let base = resume_snapshot("/work/proj");
    let mut messages = base["display_messages"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    // synthetic: the skill_invocation row the pinned gateway's history projection writes.
    messages.push(json!({"role": "user", "display_kind": "skill_invocation",
        "text": format!("/talaria-workflows {stored} Session model: m1 on p1")}));
    messages.push(json!({"role": "assistant", "text": "Done."}));
    messages.push(json!({"role": "user", "text": "And one more thing."}));
    let extended = with_messages(base.clone(), messages);
    let mut state = opened_on(&base);
    update(
        &mut state,
        AppMessage::PromptDone {
            events: vec![Event::SubmitCommand {
                text: format!(
                    "[IMPORTANT: The user has invoked the \"talaria-workflows\" skill.]\nBODY\n\n\
                     The user has provided the following instruction alongside the skill \
                     invocation: {typed}\nSession model: m1 on p1"
                ),
                display: typed.to_owned(),
                submission_id: "routed-1".into(),
            }],
            notices: Vec::new(),
            masked: None,
        },
    );
    play_live(
        &mut state,
        &base,
        vec![
            ("message.start", json!({})),
            ("message.delta", json!({"text": "Done."})),
            ("message.complete", json!({"outcome": "completed"})),
        ],
    );
    let live_text = state.opened.as_ref().and_then(|opened| {
        opened.state.cells().iter().find_map(|cell| match cell {
            Cell::User(user) if user.text == typed => Some(()),
            _ => None,
        })
    });
    assert!(live_text.is_some(), "the live prompt shows as typed");
    recover_from(&mut state, &extended)
}

#[test]
fn gap_after_a_routed_prompt_hermes_folded_keeps_what_was_shown() {
    // Hermes stores a routed request with every run of whitespace folded to one space, so a
    // prompt typed on two lines, or with a doubled space, comes back as one line.
    for (typed, stored) in [
        ("Plan the parser work.", "Plan the parser work."),
        (
            "Plan the parser work.\nThen run the tests.",
            "Plan the parser work. Then run the tests.",
        ),
        ("Plan the  parser work.", "Plan the parser work."),
    ] {
        let (refreshed, committed, total) = gap_after_routed_prompt(typed, stored);
        assert!(
            !refreshed,
            "{typed:?}: gap recovery reprinted the transcript"
        );
        assert!(
            committed
                .iter()
                .all(|range| range.end - range.start <= 1 && range.end == total),
            "{typed:?}: only the new message is committed: {committed:?} of {total}"
        );
    }
    // Different words are still a difference.
    let (refreshed, _, _) = gap_after_routed_prompt(
        "Plan the parser work.\nThen run the tests.",
        "Plan the lexer work. Then run the tests.",
    );
    assert!(refreshed, "a different stored request was not shown again");
}

/// A turn that ran one command and got its reasoning only with `message.complete`, as Hermes
/// sends it when the provider does not stream reasoning; then a gap. `earlier` is the reasoning
/// the stored tool-calling step carries, if any.
fn gap_after_tool_turn_with_end_of_turn_reasoning(
    earlier: Option<&str>,
    last: &str,
) -> (bool, Vec<std::ops::Range<usize>>, usize) {
    let base = resume_snapshot("/work/proj");
    let mut messages = base["display_messages"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if let Some(earlier) = earlier {
        messages.push(json!({"role": "assistant", "text": "", "reasoning": earlier}));
    }
    messages.push(
        json!({"role": "tool", "name": "terminal", "tool_call_id": "call-t1",
        "context": "cargo test", "args": {"command": "cargo test"}}),
    );
    messages.push(json!({"role": "assistant", "text": "All tests pass.", "reasoning": last}));
    messages.push(json!({"role": "user", "text": "And one more thing."}));
    let extended = with_messages(base.clone(), messages);
    let mut state = opened_on(&base);
    play_live(
        &mut state,
        &base,
        vec![
            ("message.start", json!({})),
            (
                "tool.start",
                json!({"tool_id": "call-t1", "name": "terminal", "context": "cargo test",
                       "args": {"command": "cargo test"}}),
            ),
            (
                "tool.complete",
                json!({"tool_id": "call-t1", "name": "terminal", "duration_s": 1.5,
                       "result": json!({"output": "3 passed", "exit_code": 0}).to_string()}),
            ),
            ("message.delta", json!({"text": "All tests pass."})),
            (
                "message.complete",
                json!({"text": "All tests pass.",
                       "reasoning": "The output shows three passing tests."}),
            ),
        ],
    );
    let recap = state.opened.as_ref().is_some_and(|opened| {
        opened
            .state
            .cells()
            .iter()
            .any(|cell| matches!(cell, Cell::Reasoning(block) if block.latest_step))
    });
    assert!(recap, "the live reasoning is the turn's end-of-turn recap");
    recover_from(&mut state, &extended)
}

#[test]
fn gap_after_a_tool_turn_with_end_of_turn_reasoning_keeps_what_was_shown() {
    for earlier in [None, Some("I should run the tests first.")] {
        let (refreshed, committed, total) = gap_after_tool_turn_with_end_of_turn_reasoning(
            earlier,
            "The output shows three passing tests.",
        );
        assert!(
            !refreshed,
            "{earlier:?}: gap recovery reprinted the transcript"
        );
        assert!(
            committed
                .iter()
                .all(|range| range.end - range.start <= 1 && range.end == total),
            "{earlier:?}: only the new message is committed: {committed:?} of {total}"
        );
    }
    // Stored reasoning that differs from the recap shown is still a difference.
    let (refreshed, _, _) = gap_after_tool_turn_with_end_of_turn_reasoning(
        Some("I should run the tests first."),
        "The output shows two failing tests.",
    );
    assert!(refreshed, "a different stored recap was not shown again");
}
// ---------------------------------------------------------------------------------------------
// Prompts
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn refused_or_unknown_submit_tells_the_reducer_and_is_not_resent() {
    let cases: [(Behavior, &str, &str); 3] = [
        (
            Behavior::Refuse("permission_denied".to_string()),
            "Hermes refused the prompt (permission_denied). The connection is not attached to \
             this session; it will reconnect.",
            "refused",
        ),
        (
            Behavior::DropBeforeReply,
            "The connection dropped while this prompt was being sent. It is shown above if \
             Hermes received it; send it again if it is not.",
            "unknown",
        ),
        (
            Behavior::VoiceStopped,
            "Hermes took that text as the stop phrase of a voice chat on this session, so it \
             was not sent as a prompt.",
            "voice",
        ),
    ];
    let mut notices = Vec::new();
    for (behavior, expected, kind) in cases {
        let rig = in_process().await;
        let opened = rig.open(new_request()).await.expect("created");
        let mut app = AppState::new(LAUNCH_ID);
        opened_effects(&mut app, opened);

        // The reducer places the prompt and asks for it to be sent.
        let effects = submit(&mut app, "hello");
        let sends = sent_prompts(&effects);
        assert_eq!(sends.len(), 1);
        let id = sends[0].1.clone();
        let effect = effects
            .into_iter()
            .find_map(|effect| match effect {
                AppEffect::Send(effect) => Some(effect),
                _ => None,
            })
            .expect("a send");

        // The service sends it exactly once.
        rig.mock.queue_behavior("prompt.submit", behavior);
        let outcome = within(15, "the submit", rig.service.execute(effect)).await;
        let frames = rig.mock.requests("prompt.submit");
        assert_eq!(frames.len(), 1, "{kind}: one frame");
        assert_eq!(
            sorted_keys(&frames[0].params),
            ["session_id", "submission_id", "text"]
        );
        assert_eq!(frames[0].params["submission_id"], id.as_str());
        match kind {
            "refused" => assert_eq!(
                outcome,
                ExecuteOutcome::Refused {
                    reason: "permission_denied".to_string()
                }
            ),
            "unknown" => assert_eq!(outcome, ExecuteOutcome::OutcomeUnknown),
            _ => assert_eq!(outcome, ExecuteOutcome::VoiceStopped),
        }
        assert!(
            rig.mock
                .no_new_frames_within(Duration::from_millis(400))
                .await,
            "{kind}: nothing is sent again"
        );
        assert_eq!(rig.mock.requests("prompt.submit").len(), 1);
        rig.mock.assert_no_violations();

        // The loop turns the outcome into the reducer's failure event and its own notice.
        let effects = update(
            &mut app,
            AppMessage::SubmitDone {
                submission_id: id.clone(),
                outcome,
            },
        );
        let lines = committed_lines(&effects);
        assert!(sent_prompts(&effects).is_empty(), "{kind}: no resend");
        let cells = app
            .opened
            .as_ref()
            .map(|opened| opened.state.cells().to_vec());
        let told = cells
            .unwrap_or_default()
            .iter()
            .any(|cell| matches!(cell, Cell::Notice(notice) if notice.kind == NoticeKind::Error));
        if kind == "unknown" {
            // #232: a lost reply is not a failure yet. The submission waits for the next queue
            // frame or the reconcile wait, then is retried once with the same id.
            assert!(!told, "{kind}: not a failure yet");
            let waiting = app.opened.as_ref().is_some_and(|opened| {
                opened
                    .state
                    .queue
                    .ledger
                    .get(&SubmissionId(id.clone()))
                    .is_some_and(|entry| entry.awaiting_reconcile)
            });
            assert!(waiting, "{kind}: awaiting reconcile");
        } else {
            assert!(
                lines.iter().any(|line| line.contains(expected)),
                "{kind}: {lines:?}"
            );
            assert!(told, "{kind}: the reducer was told");
        }
        notices.push(lines.join("\n"));
    }
    assert_ne!(notices[0], notices[1]);
    assert_ne!(notices[1], notices[2]);
    assert_ne!(notices[0], notices[2]);
    assert!(voice_stop_notice().contains("stop phrase"));

    // Another refusal gets the plain sentence without the reconnect remark.
    let rig = in_process().await;
    let opened = rig.open(new_request()).await.expect("created");
    let mut app = AppState::new(LAUNCH_ID);
    opened_effects(&mut app, opened);
    let sends = sent_prompts(&submit(&mut app, "hello"));
    let effects = update(
        &mut app,
        AppMessage::SubmitDone {
            submission_id: sends[0].1.clone(),
            outcome: ExecuteOutcome::Refused {
                reason: "invalid_params".to_string(),
            },
        },
    );
    let lines = committed_lines(&effects);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Hermes refused the prompt (invalid_params)."))
    );
    assert!(!lines.iter().any(|line| line.contains("it will reconnect")));
}

#[tokio::test]
async fn enter_during_a_running_turn_sends_prompt_submit() {
    let rig = in_process().await;
    let opened = rig.open_snapshot(running_turn("/work/proj")).await;
    assert_eq!(opened.state.turn(), &TurnState::Running);
    let mut app = AppState::new(LAUNCH_ID);
    opened_effects(&mut app, opened);

    let effects = submit(&mut app, "and then");
    let sends = sent_prompts(&effects);
    assert_eq!(
        sends,
        [(
            "and then".to_string(),
            "talaria-0123456789abcdef-1".to_string()
        )]
    );
    let effect = effects
        .into_iter()
        .find_map(|effect| match effect {
            AppEffect::Send(effect) => Some(effect),
            _ => None,
        })
        .expect("a send");
    assert_eq!(
        effect,
        Effect::SendPrompt {
            session_id: SessionId::new("local-session-1"),
            text: "and then".to_string(),
            submission_id: "talaria-0123456789abcdef-1".to_string(),
            attachments: Vec::new(),
        }
    );
    assert_eq!(
        within(15, "the submit", rig.service.execute(effect)).await,
        ExecuteOutcome::Sent
    );
    let frames = rig.mock.requests("prompt.submit");
    assert_eq!(frames.len(), 1);
    assert_eq!(
        frames[0].params,
        json!({
            "session_id": "local-session-1",
            "text": "and then",
            "submission_id": "talaria-0123456789abcdef-1",
        })
    );
    assert_eq!(rig.mock.submissions().len(), 1);
    rig.mock.assert_no_violations();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn prompts_held_until_ready_in_order_with_cap() {
    let rig = in_process().await;
    let opened = rig.open(new_request()).await.expect("created");
    let mut app = AppState::new(LAUNCH_ID);

    // Three typed before the session exists are kept, not sent.
    for text in ["first", "second", "third"] {
        let effects = submit(&mut app, text);
        assert!(sent_prompts(&effects).is_empty());
    }
    assert_eq!(app.held, ["first", "second", "third"]);

    // They go out in order, each with its own number, when the session arrives.
    let effects = opened_effects(&mut app, opened);
    let sends = sent_prompts(&effects);
    assert_eq!(
        sends,
        [
            (
                "first".to_string(),
                "talaria-0123456789abcdef-1".to_string()
            ),
            (
                "second".to_string(),
                "talaria-0123456789abcdef-2".to_string()
            ),
            (
                "third".to_string(),
                "talaria-0123456789abcdef-3".to_string()
            ),
        ]
    );
    assert!(app.held.is_empty());

    // The eleventh before the session exists is refused with a notice and left in the composer.
    let mut app = AppState::new(LAUNCH_ID);
    for index in 0..10 {
        assert!(
            submit(&mut app, &format!("prompt {index}"))
                .iter()
                .all(|effect| { !matches!(effect, AppEffect::LoadDraft(_)) })
        );
    }
    let effects = submit(&mut app, "eleventh");
    assert_eq!(app.held.len(), 10);
    assert!(
        committed_lines(&effects)
            .iter()
            .any(|line| line.contains(HELD_FULL_NOTICE))
    );
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::LoadDraft(text) if text == "eleventh"))
    );
    let refused = hold_prompt(&mut app, "twelfth").expect_err("the cap holds");
    assert!(refused.contains("Too many prompts are waiting for Hermes."));
    assert_eq!(app.held.len(), 10);

    // A blank line does nothing at all.
    let mut app = AppState::new(LAUNCH_ID);
    assert!(sent_prompts(&submit(&mut app, "   ")).is_empty());
    assert!(app.held.is_empty());

    // In the loop: typed while the create reply is late, sent in order once it arrives, and
    // never before it. Ten prompts, the most that are held, so a reordering shows.
    let rig = Rig::start();
    rig.gateway
        .queue_behavior("session.create", Behavior::Delay(Duration::from_secs(1)));
    let gateway = &rig.gateway;
    let (outcome, _log) = rig
        .drive(StartMode::New, |driver| async move {
            gateway.wait_for_request("session.create", 0).await;
            for index in 0..10 {
                driver.submit(&format!("prompt {index}"));
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(gateway.requests("prompt.submit").is_empty());
            eventually("all prompts to be sent", || {
                gateway.requests("prompt.submit").len() == 10
            })
            .await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    let sent = rig.gateway.submissions();
    assert_eq!(sent.len(), 10);
    for (index, submission) in sent.iter().enumerate() {
        assert_eq!(submission.text, format!("prompt {index}"));
        assert_eq!(
            submission.submission_id,
            format!("talaria-0123456789abcdef-{}", index + 1)
        );
    }
    rig.gateway.assert_no_violations();
}

// Slow: the reconnect cases wait for the link's back-off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interrupt_with_open_approval_denies_first() {
    // With no session, no running turn and no connection nothing is sent.
    let mut empty = AppState::new(LAUNCH_ID);
    assert!(matches!(
        interrupt(&mut empty).await,
        ExecuteOutcome::Refused { .. }
    ));
    let none = update(&mut empty, AppMessage::User(UserAction::Interrupt));
    assert!(
        !none
            .iter()
            .any(|effect| matches!(effect, AppEffect::Interrupt(_)))
    );

    // With an approval open the frames are the deny, then the interrupt.
    let rig = Rig::start();
    let folder = rig.folder.display().to_string();
    rig.gateway
        .set_resume_snapshot(approval_while_running(&folder));
    let gateway = &rig.gateway;
    let (outcome, _log) = rig
        .drive(
            StartMode::Resume(Some("local-session-1".to_string())),
            |driver| async move {
                driver.opened().await;
                settle().await;
                driver.send(UserAction::Interrupt);
                gateway.wait_for_request("session.interrupt", 0).await;
                driver.quit();
            },
        )
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    let methods: Vec<String> = rig
        .gateway
        .seen()
        .iter()
        .filter_map(|frame| frame.method.clone())
        .filter(|method| method == "approval.respond" || method == "session.interrupt")
        .collect();
    assert_eq!(methods, ["approval.respond", "session.interrupt"]);
    let deny = &rig.gateway.requests("approval.respond")[0].params;
    assert_eq!(deny["choice"], "deny");
    assert_eq!(deny["session_id"], "local-session-1");
    assert_eq!(deny["prompt_id"], "prompt-1");
    assert_eq!(
        rig.gateway.requests("session.interrupt")[0].params,
        json!({"session_id": "local-session-1", "execution_generation": 1})
    );
    rig.gateway.assert_no_violations();

    // A deny that fails does not stop the interrupt.
    let rig = Rig::start();
    let folder = rig.folder.display().to_string();
    rig.gateway
        .set_resume_snapshot(approval_while_running(&folder));
    rig.gateway
        .set_respond_reply(Reply::Error("permission_denied"));
    let gateway = &rig.gateway;
    let (_outcome, _log) = rig
        .drive(
            StartMode::Resume(Some("local-session-1".to_string())),
            |driver| async move {
                driver.opened().await;
                settle().await;
                driver.send(UserAction::Interrupt);
                gateway.wait_for_request("session.interrupt", 0).await;
                driver.quit();
            },
        )
        .await;
    assert_eq!(rig.gateway.requests("approval.respond").len(), 1);
    assert_eq!(rig.gateway.requests("session.interrupt").len(), 1);

    // A refusal for a stale number shows its notice and clears the latch: the next press sends
    // an interrupt again, with the number the reducer holds by then.
    let rig = Rig::start();
    let folder = rig.folder.display().to_string();
    rig.gateway.set_resume_snapshot(running_turn(&folder));
    let gateway = &rig.gateway;
    let (_outcome, log) = rig
        .drive(
            StartMode::Resume(Some("local-session-1".to_string())),
            |driver| async move {
                driver.opened().await;
                settle().await;
                // The gateway has moved on to generation 3; the snapshot said 2.
                gateway.track_generation("local-session-1", 3);
                driver.send(UserAction::Interrupt);
                driver
                    .line("Hermes did not stop the turn (stale_generation). If it is still running, press Esc again.")
                    .await;
                assert_eq!(gateway.requests("session.interrupt").len(), 1);
                // A new turn starts at the number the gateway holds.
                gateway
                    .send_event("message.start", json!({"execution_generation": 3}))
                    .await;
                settle().await;
                driver.send(UserAction::Interrupt);
                gateway.wait_for_request("session.interrupt", 1).await;
                settle().await;
                driver.quit();
            },
        )
        .await;
    let frames = rig.gateway.requests("session.interrupt");
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].params["execution_generation"], 2);
    assert_eq!(frames[1].params["execution_generation"], 3);
    assert_eq!(
        locked(&log)
            .lines
            .iter()
            .filter(|line| line.contains("press Esc again"))
            .count(),
        1,
        "only the refused one has a notice"
    );

    // Presses while one sequence is in flight send nothing more.
    let rig = Rig::start();
    let folder = rig.folder.display().to_string();
    rig.gateway.set_resume_snapshot(running_turn(&folder));
    rig.gateway
        .set_delay("session.interrupt", Some(Duration::from_millis(800)));
    let (_outcome, _log) = rig
        .drive(
            StartMode::Resume(Some("local-session-1".to_string())),
            |driver| async move {
                driver.opened().await;
                settle().await;
                driver.send(UserAction::Interrupt);
                driver.send(UserAction::Interrupt);
                driver.send(UserAction::Interrupt);
                tokio::time::sleep(Duration::from_millis(1500)).await;
                driver.quit();
            },
        )
        .await;
    assert_eq!(rig.gateway.requests("session.interrupt").len(), 1);
    assert_eq!(
        talaria_app::failure::interrupt_refused_notice("stale_generation"),
        "Hermes did not stop the turn (stale_generation). If it is still running, press Esc again."
    );
}

#[tokio::test]
async fn other_slash_lines_are_not_sent() {
    assert_eq!(slash_line("/quit"), Slash::Quit);
    assert_eq!(slash_line("/quit "), Slash::Quit);

    // `/quit`, with or without trailing space, quits and sends nothing.
    for text in ["/quit", "/quit "] {
        let mut app = AppState::new(LAUNCH_ID);
        let effects = submit(&mut app, text);
        assert!(app.quitting, "{text:?}");
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, AppEffect::Quit))
        );
        assert!(sent_prompts(&effects).is_empty());
    }
}

// ---------------------------------------------------------------------------------------------
// Server requests and link notices
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_server_request_gets_one_answer() {
    let rig = Rig::start();
    let gateway = &rig.gateway;
    let (outcome, _log) = rig
        .drive(StartMode::New, |driver| async move {
            driver.opened().await;
            settle().await;
            let sent = gateway.every_server_request().await;
            assert_eq!(sent.len(), 21);
            let mut ids: Vec<&String> = sent.iter().map(|(_, id)| id).collect();
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), 21, "distinct ids");

            // Kinds Talaria does not support are refused at once.
            let masked: Vec<&(String, String)> = sent
                .iter()
                .filter(|(kind, _)| {
                    matches!(
                        talaria_app::prompts::policy_for(kind),
                        talaria_app::prompts::ServerRequestPolicy::Masked(_)
                    )
                })
                .collect();
            assert_eq!(masked.len(), 4, "the four masked kinds");
            eventually("the refusals", || gateway.answers().len() >= 17).await;
            for (kind, id) in &sent {
                if masked.iter().any(|(_, masked_id)| masked_id == id) {
                    continue;
                }
                let answers = gateway.answers_for(id);
                assert_eq!(answers.len(), 1, "{kind}");
                assert!(answers[0].is_error, "{kind}");
                assert_eq!(answers[0].params["code"], -32601, "{kind}");
            }

            // The masked kinds wait for the person; declining each one answers it.
            let targets = driver.masked_targets(masked.len()).await;
            for target in targets {
                driver.send(UserAction::Masked {
                    target: talaria_app::prompts::MaskedTarget::Live(target),
                    value: Zeroizing::new(String::new()),
                });
            }
            eventually("the declines", || gateway.answers().len() >= 21).await;
            settle().await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_eq!(
        rig.gateway.answers().len(),
        21,
        "exactly one answer for each"
    );
    rig.gateway.assert_no_duplicate_answers();
    rig.gateway.assert_no_violations();
}

#[tokio::test]
async fn link_notices_session_gone_and_failed() {
    let gone = LinkEvent::SessionGone {
        session_id: "local-session-1".to_string(),
    };
    let notice = link_notice(&gone).expect("gone");
    assert_eq!(notice, SESSION_GONE_NOTICE);
    let failed = LinkEvent::State(LinkState::Failed {
        reason: "the gateway closed the connection".to_string(),
        next_step: "Try again.".to_string(),
    });
    let notice = link_notice(&failed).expect("failed");
    assert!(notice.contains("the gateway closed the connection"));
    assert!(notice.contains("Next step: Try again."));

    // A session that is gone: the notice is shown and nothing more is sent.
    let rig = in_process().await;
    let opened = rig.open(new_request()).await.expect("created");
    let mut app = AppState::new(LAUNCH_ID);
    opened_effects(&mut app, opened);
    let effects = update(&mut app, AppMessage::Link(gone));
    assert!(
        committed_lines(&effects)
            .iter()
            .any(|line| line.contains("This session no longer exists on the gateway."))
    );
    assert!(app.session_gone);
    let effects = submit(&mut app, "anything");
    assert!(sent_prompts(&effects).is_empty());
    assert!(
        committed_lines(&effects)
            .iter()
            .any(|line| line.contains("This session no longer exists on the gateway."))
    );

    // A failed link: both lines are shown, the screen stays open, and nothing more is sent.
    let mut app = AppState::new(LAUNCH_ID);
    let opened = rig.open(latest("/work/proj")).await.expect("resumed");
    opened_effects(&mut app, opened);
    let effects = update(&mut app, AppMessage::Link(failed));
    let lines = committed_lines(&effects);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("the gateway closed the connection"))
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Next step: Try again."))
    );
    assert!(!app.quitting);
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::Quit))
    );
    assert!(app.link_failed);
    let effects = submit(&mut app, "anything");
    assert!(sent_prompts(&effects).is_empty());
    assert!(!app.quitting);
}

// ---------------------------------------------------------------------------------------------
// Ensure
// ---------------------------------------------------------------------------------------------

#[test]
fn ensure_runs_at_most_once_per_launch() {
    assert_eq!(ensure_invocations(false), 1);
    assert_eq!(ensure_invocations(true), 0);

    // The real count needs a stand-in `hermes` first on the search path, so each case runs in a
    // child of this test binary with that path.
    if let Ok(case) = std::env::var("TALARIA_FLOW_ENSURE_CASE") {
        ensure_child(&case);
        return;
    }
    for (case, runs) in [("ensure", 1usize), ("never", 0usize)] {
        let root = tempfile::tempdir().expect("root");
        let home = root.path().join("home");
        let bin = root.path().join("bin");
        std::fs::create_dir(&home).expect("home");
        std::fs::create_dir(&bin).expect("bin");
        let counter = root.path().join("ensure-count");
        mock_gateway::write_ensure_stand_in(&bin, &counter, &home);
        let path = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let output = Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "session_flow::ensure_runs_at_most_once_per_launch",
                "--exact",
                "--nocapture",
            ])
            .env("TALARIA_FLOW_ENSURE_CASE", case)
            .env("TALARIA_FLOW_ENSURE_HOME", &home)
            .env("TALARIA_FLOW_ENSURE_COUNTER", &counter)
            .env("PATH", path)
            .output()
            .expect("the child runs");
        assert!(
            output.status.success(),
            "{case}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(mock_gateway::ensure_runs(&counter), runs, "{case}");
    }
}

/// The body of one ensure case, run in a child process.
fn ensure_child(case: &str) {
    let home = PathBuf::from(std::env::var("TALARIA_FLOW_ENSURE_HOME").expect("home"));
    let counter = PathBuf::from(std::env::var("TALARIA_FLOW_ENSURE_COUNTER").expect("counter"));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("runtime");
    let gateway = StandaloneGateway::start_absent(&home, &counter);
    let launch = Launch {
        mode: StartMode::New,
        model: None,
        provider: None,
        effort: None,
        profile: "fixture".to_string(),
        folder: home.clone(),
        record: None,
        bench_replay: None,
        no_ensure: case == "never",
    };
    let opened = runtime.block_on(ConnectionService::open(&launch, &home, None));
    if case == "never" {
        let failure = opened.err().expect("no gateway, and ensure is off");
        assert_eq!(failure.exit_code, 1);
        assert!(!gateway.is_present());
        return;
    }
    let connection = opened.unwrap_or_else(|failure| panic!("{}", failure.render()));
    // A forced reconnect redials without running ensure again.
    runtime.block_on(gateway.kill_connection());
    let deadline = Instant::now() + Duration::from_secs(20);
    while gateway.websocket_connections() < 2 {
        assert!(Instant::now() < deadline, "the link did not redial");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(mock_gateway::ensure_runs(&counter), 1);
    runtime.block_on(connection.link.close());
}

// ---------------------------------------------------------------------------------------------
// Start-up pieces
// ---------------------------------------------------------------------------------------------

#[test]
fn user_config_and_key_map_notices_are_committed_at_start() {
    let write = |home: &Path, text: &str| {
        let directory = home.join(".talaria");
        std::fs::create_dir_all(&directory).expect("dir");
        std::fs::write(directory.join("config.toml"), text).expect("config");
    };

    // A table Talaria does not read gives a notice from the file reader. [theme] is read since
    // #227, so a typo table stands in.
    let home = tempfile::tempdir().expect("home");
    write(home.path(), "[theme_typo]\nname = \"x\"\n");
    let notices = startup_notices(home.path());
    assert!(
        notices
            .iter()
            .any(|notice| notice.contains("Ignoring [theme_typo]")),
        "{notices:?}"
    );

    // A key spelling the key map cannot read gives a notice from the key map, over the entries
    // the file reader passes on.
    let home = tempfile::tempdir().expect("home");
    write(home.path(), "[keys]\nsubmit = [\"ctrl-j\"]\n");
    let loaded = talaria_app::config::load_user_config(home.path());
    assert_eq!(startup_notices(home.path()), loaded.notices);
    let (_map, key_notices) = talaria_tui::keys::KeyMap::from_entries(&loaded.config.keys);
    assert!(!key_notices.is_empty(), "{key_notices:?}");

    // A valid custom key is applied and raises nothing.
    let home = tempfile::tempdir().expect("home");
    write(home.path(), "[keys]\nsubmit = [\"ctrl+g\"]\n");
    let loaded = talaria_app::config::load_user_config(home.path());
    assert!(startup_notices(home.path()).is_empty());
    assert_eq!(loaded.config.keys["submit"], ["ctrl+g"]);
    let (_map, key_notices) = talaria_tui::keys::KeyMap::from_entries(&loaded.config.keys);
    assert!(key_notices.is_empty(), "{key_notices:?}");
}

struct ComposerProbe {
    ticks: u32,
    due: Option<Instant>,
}

impl ComposerDeadline for ComposerProbe {
    fn tick(&mut self, _now: Instant) {
        self.ticks += 1;
    }

    fn next_tick(&self) -> Option<Instant> {
        self.due
    }
}

#[test]
fn composer_tick_runs_at_next_tick_deadline() {
    let due = Instant::now();
    let mut probe = ComposerProbe {
        ticks: 0,
        due: Some(due),
    };
    drive_composer(&mut probe, due);
    assert_eq!(probe.ticks, 1);
    drive_composer(&mut probe, due - Duration::from_secs(1));
    assert_eq!(probe.ticks, 1);
}

struct StatusProbe {
    ticks: u32,
    shut: bool,
}

impl StatusHost for StatusProbe {
    fn on_tick(&mut self, _now: Instant) {
        self.ticks += 1;
    }

    fn next_wake(&self, now: Instant) -> Option<Instant> {
        Some(now + Duration::from_secs(5))
    }

    fn shutdown(&mut self) -> impl Future<Output = ()> + Send {
        self.shut = true;
        std::future::ready(())
    }
}

#[tokio::test]
async fn status_command_service_ticks_with_redaction_and_shuts_down_on_quit() {
    let mut probe = StatusProbe {
        ticks: 0,
        shut: false,
    };
    drive_status(&mut probe, hermes_client::is_suspicious_key).await;
    assert!(probe.ticks >= 1);
    assert!(probe.shut);
    assert!(hermes_client::is_suspicious_key("api_key"));
    assert!(!hermes_client::is_suspicious_key("model"));
}

#[test]
fn inbound_session_event_passes_full_params_as_raw_to_reducer() {
    let params = json!({
        "type": "not.a.real.event",
        "session_id": "local-session-1",
        "seq": 1,
        "replay_epoch": "epoch-1",
        "payload": {"marker": "kept"}
    });
    let frame = EventFrame::from_params(&params).expect("unknown event decodes");
    let mut state = SessionState::empty(SessionId::new("local-session-1"));
    let _ = apply_inbound(&mut state, "local-session-1", frame.clone(), params.clone());
    assert!(
        state
            .unknown_event_types()
            .iter()
            .any(|name| name == "not.a.real.event")
    );
    let direct = talaria_core::session::update(
        &mut SessionState::empty(SessionId::new("local-session-1")),
        Event::Session {
            session_id: SessionId::new("local-session-1"),
            frame,
            raw: params,
        },
    );
    assert!(direct.is_empty());
}

#[test]
fn new_connection_feeds_connection_opened_generation_to_reducer() {
    let mut state = SessionState::empty(SessionId::new("local-session-1"));
    let params = json!({
        "type": "not.a.real.event",
        "session_id": "local-session-1",
        "seq": 1,
        "replay_epoch": "epoch-1",
        "payload": {}
    });
    let frame = EventFrame::from_params(&params).expect("frame");
    talaria_core::session::update(
        &mut state,
        Event::Session {
            session_id: SessionId::new("local-session-1"),
            frame,
            raw: params,
        },
    );
    assert!(!state.unknown_event_types().is_empty());
    note_connection(&mut state, 2);
    assert!(state.unknown_event_types().is_empty());
}

#[tokio::test]
async fn clear_detaches_and_creates_in_the_same_folder() {
    assert_eq!(
        slash_line("/clear"),
        Slash::Local(LocalAction::Clear, String::new())
    );
    assert_eq!(
        slash_line("/clear extra"),
        Slash::Notice("/clear does not take an argument.".to_string())
    );

    // 1. Success: detaches the open session and creates a new session in the same folder.
    let rig = Rig::start();
    let gateway = &rig.gateway;
    let folder_str = rig.folder.display().to_string();
    let (outcome, _) = rig
        .drive(StartMode::New, |driver| async move {
            driver.opened().await;
            let previous_id = locked(&driver.log).session.clone().expect("open session");
            driver.submit("/clear");
            driver.line("Started a new session in this folder.").await;
            eventually("the foreground session id to change", || {
                locked(&driver.log)
                    .session
                    .as_deref()
                    .is_some_and(|id| id != previous_id)
            })
            .await;

            let detaches = gateway.requests("session.detach");
            assert_eq!(detaches.len(), 1);
            assert_eq!(detaches[0].params["session_id"], previous_id);
            let creates = gateway.requests("session.create");
            assert_eq!(creates.len(), 2);
            assert_eq!(creates[1].params["cwd"], folder_str);
            assert!(
                creates[1].params["request_id"]
                    .as_str()
                    .is_some_and(|id| !id.is_empty())
            );
            assert_eq!(creates[1].params["source"], "tui");

            let resume_flag = format!("talaria --resume {previous_id} --profile fixture");
            let notice_found = locked(&driver.log).lines.iter().any(|line| {
                line.contains(
                    "Started a new session in this folder. The previous session was not ended; resume it with",
                ) && line.ends_with(&resume_flag)
            });
            assert!(
                notice_found,
                "expected REQ-2 success sentence with {resume_flag}, got {:?}",
                locked(&driver.log).lines
            );
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);

    // 2. No session: commits the no-session notice and sends nothing.
    let mut no_session = AppState::new(LAUNCH_ID);
    let effects = submit(&mut no_session, "/clear");
    assert!(
        committed_lines(&effects)
            .iter()
            .any(|line| line.contains("\u{b7} No session is open."))
    );
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::ClearSession { .. }))
    );

    // 3. Running turn: commits only the running-turn notice and sends no detach or create.
    let rig = Rig::start();
    let gateway = &rig.gateway;
    rig.gateway.set_resume_snapshot(running_turn("/work/proj"));
    let (outcome, _) = rig
        .drive(
            StartMode::Resume(Some("local-session-1".to_string())),
            |driver| async move {
                driver.opened().await;
                let before = locked(&driver.log).lines.len();
                driver.submit("/clear");
                driver
                    .line("Finish or interrupt the current turn before /clear.")
                    .await;
                let new_lines = locked(&driver.log).lines[before..].to_vec();
                assert_eq!(
                    new_lines,
                    vec!["Finish or interrupt the current turn before /clear."]
                );
                assert!(gateway.requests("session.detach").is_empty());
                assert!(gateway.requests("session.create").is_empty());
                driver.quit();
            },
        )
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);

    // 4. Stale subscription: still creates a new session and commits the success notice.
    let rig = Rig::start();
    let gateway = &rig.gateway;
    let (outcome, _) = rig
        .drive(StartMode::New, |driver| async move {
            driver.opened().await;
            gateway.set_detached(Some(false));
            driver.submit("/clear");
            driver.line("Started a new session in this folder.").await;
            assert_eq!(gateway.requests("session.create").len(), 2);
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);

    // 5. Detach fails: leaves session unchanged, creates nothing, commits the failure notice.
    let rig = Rig::start();
    let gateway = &rig.gateway;
    let (outcome, _) = rig
        .drive(StartMode::New, |driver| async move {
            driver.opened().await;
            let previous_id = locked(&driver.log).session.clone().expect("open session");
            gateway.queue_behavior("session.detach", Behavior::Refuse("not_sent".into()));
            driver.submit("/clear");
            driver
                .line(
                    "Could not leave the current session: RpcError { code: 4001, reason: Some(\"not_sent\"), message_length: 8, data_length: 21 }. You are still in it.",
                )
                .await;
            assert_eq!(locked(&driver.log).session.as_deref(), Some(previous_id.as_str()));
            assert_eq!(gateway.requests("session.create").len(), 1);
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);

    // 6. Create fails after detach: clears opened session and commits the left-but-failed notice.
    let rig = Rig::start();
    let gateway = &rig.gateway;
    let (outcome, _) = rig
        .drive(StartMode::New, |driver| async move {
            driver.opened().await;
            let previous_id = locked(&driver.log).session.clone().expect("open session");
            gateway.queue_behavior("session.create", Behavior::Refuse("not_sent".into()));
            driver.submit("/clear");
            driver
                .line("Left the previous session, but a new one could not be started: not_sent.")
                .await;
            let resume_flag = format!("talaria --resume {previous_id} --profile fixture");
            let notice_found = locked(&driver.log).lines.iter().any(|line| {
                line.contains(
                    "Left the previous session, but a new one could not be started: not_sent. Resume the previous session with ",
                ) && line.ends_with(&resume_flag)
            });
            assert!(
                notice_found,
                "expected create-failed notice with {resume_flag}, got {:?}",
                locked(&driver.log).lines
            );
            assert_eq!(gateway.requests("session.detach").len(), 1);
            assert_eq!(gateway.requests("session.create").len(), 2);
            assert!(locked(&driver.log).session.is_none());
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);

    // 7. Held prompts: refuses with HELD_PROMPTS_TEXT and leaves held prompts intact.
    let ip = in_process().await;
    let opened = ip.open(new_request()).await.expect("opened");
    let mut held_state = AppState::new(LAUNCH_ID);
    held_state.profile = "fixture".to_string();
    opened_effects(&mut held_state, opened.clone());
    held_state.held.push_back("unsent words".to_string());
    let effects = submit(&mut held_state, "/clear");
    assert!(
        committed_lines(&effects)
            .iter()
            .any(|line| line.contains(HELD_PROMPTS_TEXT))
    );
    assert!(
        held_state
            .held
            .iter()
            .any(|prompt| prompt == "unsent words")
    );
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::ClearSession { .. }))
    );

    // 8. Link failed and session gone.
    let mut failed_state = AppState::new(LAUNCH_ID);
    failed_state.profile = "fixture".to_string();
    opened_effects(&mut failed_state, opened.clone());
    failed_state.link_failed = true;
    let effects = submit(&mut failed_state, "/clear");
    assert!(committed_lines(&effects).iter().any(|line| {
        line.contains("This prompt was not sent: the connection to Hermes has stopped.")
    }));
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::ClearSession { .. }))
    );

    let mut gone_state = AppState::new(LAUNCH_ID);
    gone_state.profile = "fixture".to_string();
    opened_effects(&mut gone_state, opened.clone());
    gone_state.session_gone = true;
    gone_state.link_failed = false;
    let effects = submit(&mut gone_state, "/clear");
    assert!(effects.iter().any(|effect| matches!(
        effect,
        AppEffect::ClearSession {
            skip_detach: true,
            ..
        }
    )));
    assert!(
        !committed_lines(&effects)
            .iter()
            .any(|line| line.contains("resume it with"))
    );

    let effects = update(
        &mut gone_state,
        AppMessage::SessionCleared(SessionCleared::OpenFailed {
            previous_id: opened.session_id,
            reason: String::from("not_sent"),
            left: false,
        }),
    );
    let lines = committed_lines(&effects);
    assert!(lines.iter().any(|line| {
        line.contains(
            "The previous session had ended, and a new one could not be started: not_sent.",
        )
    }));
    assert!(!lines.iter().any(|line| line.contains("talaria --resume")));
}

#[tokio::test]
async fn refused_note_follow_up_offers_the_draft() {
    async fn shared_note_setup() -> (MockGateway, InboundStream, AppState) {
        let (mock, client, inbound) = MockGateway::start().await;
        let service = SessionService::with_client(LAUNCH_ID, client.clone());
        let opened = within(15, "the session call", service.open(new_request()))
            .await
            .expect("opened");
        let mut app = AppState::new(LAUNCH_ID);
        opened_effects(&mut app, opened.clone());

        let mut prompt_service = PromptService::new(Box::new(|| String::from("note-sub-1")));
        let key = PromptKey {
            session_id: SessionId::new(&opened.session_id),
            prompt_id: String::from("note-1"),
            execution_generation: 1,
        };
        prompt_service.set_note(&key, String::from("go 2"));
        let executed = prompt_service
            .execute(
                &client,
                Effect::RespondApproval {
                    key: key.clone(),
                    choice: String::from("once"),
                    include: None,
                },
            )
            .await;
        assert_eq!(
            executed.events,
            vec![
                Event::AnswerAccepted { key },
                Event::Submit {
                    text: String::from("go 2"),
                    display: String::from("go 2"),
                    submission_id: String::from("note-sub-1"),
                    attachments: Vec::new(),
                },
            ]
        );
        assert!(executed.notices.is_empty());
        assert!(mock.requests("prompt.submit").is_empty());

        let effects = update(
            &mut app,
            AppMessage::PromptDone {
                events: executed.events,
                notices: Vec::new(),
                masked: None,
            },
        );
        assert_eq!(
            sent_prompts(&effects),
            vec![(String::from("go 2"), String::from("note-sub-1"))]
        );
        let entry = app
            .opened
            .as_ref()
            .expect("opened")
            .state
            .queue
            .ledger
            .get(&SubmissionId(String::from("note-sub-1")))
            .expect("ledger entry");
        assert_eq!(entry.text, "go 2");
        assert!(!entry.retried);
        (mock, inbound, app)
    }

    // Block B: Sent follow-up does not offer a draft.
    {
        let (_mock, _inbound, mut app) = shared_note_setup().await;
        let effects = update(
            &mut app,
            AppMessage::SubmitDone {
                submission_id: String::from("note-sub-1"),
                outcome: ExecuteOutcome::Sent,
            },
        );
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, AppEffect::OfferDraft(_)))
        );
    }

    // Block C: First refusal of a composer submit does not offer a draft.
    {
        let (_mock, client, _inbound) = MockGateway::start().await;
        let service = SessionService::with_client(LAUNCH_ID, client);
        let opened = within(15, "the session call", service.open(new_request()))
            .await
            .expect("opened");
        let mut app = AppState::new(LAUNCH_ID);
        opened_effects(&mut app, opened);
        let sends = sent_prompts(&submit(&mut app, "hello"));
        let effects = update(
            &mut app,
            AppMessage::SubmitDone {
                submission_id: sends[0].1.clone(),
                outcome: ExecuteOutcome::Refused {
                    reason: String::from("runtime_draining"),
                },
            },
        );
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, AppEffect::OfferDraft(_)))
        );
    }

    // Block D: Lost reply keeps the ledger entry awaiting reconcile and offers no draft.
    {
        let (_mock, _inbound, mut app) = shared_note_setup().await;
        let effects = update(
            &mut app,
            AppMessage::SubmitDone {
                submission_id: String::from("note-sub-1"),
                outcome: ExecuteOutcome::OutcomeUnknown,
            },
        );
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, AppEffect::OfferDraft(_)))
        );
        let entry = app
            .opened
            .as_ref()
            .expect("opened")
            .state
            .queue
            .ledger
            .get(&SubmissionId(String::from("note-sub-1")))
            .expect("ledger entry remains");
        assert!(entry.awaiting_reconcile);
    }

    // Block A: Refused note follow-up offers the draft, removes the ledger row, and logs both notices.
    {
        let (_mock, _inbound, mut app) = shared_note_setup().await;
        let effects = update(
            &mut app,
            AppMessage::SubmitDone {
                submission_id: String::from("note-sub-1"),
                outcome: ExecuteOutcome::Refused {
                    reason: String::from("runtime_draining"),
                },
            },
        );
        let offers: Vec<&str> = effects
            .iter()
            .filter_map(|effect| match effect {
                AppEffect::OfferDraft(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(offers, vec!["go 2"]);
        assert!(sent_prompts(&effects).is_empty());
        assert!(
            !app.opened
                .as_ref()
                .expect("opened")
                .state
                .queue
                .ledger
                .contains_key(&SubmissionId(String::from("note-sub-1")))
        );
        let lines = committed_lines(&effects);
        let refusal_pos = lines
            .iter()
            .position(|line| line.contains("Hermes refused the prompt (runtime_draining)."))
            .expect("refusal notice");
        let note_pos = lines
            .iter()
            .position(|line| line.contains("note not sent: go 2"))
            .expect("note not sent notice");
        assert!(note_pos > refusal_pos);
    }
}

/// The transcript view is open over a session of which Hermes left the first four turns out.
fn older_rig(capabilities: &[&str]) -> Rig {
    let rig = Rig::start();
    let mut rows: Vec<Value> = older_rows(5..=8);
    for row in &mut rows {
        row.as_object_mut().expect("a row").remove("row_kind");
    }
    let mut snapshot = with_messages(resume_snapshot(&rig.folder.display().to_string()), rows);
    snapshot["session_id"] = json!(STOP_SESSION);
    snapshot["messages"][0]["archived_truncated"] = json!(true);
    rig.gateway.set_resume_snapshot(snapshot);
    rig.gateway.set_list_capabilities(capabilities);
    rig
}

fn older_rows(turns: std::ops::RangeInclusive<i64>) -> Vec<Value> {
    turns
        .map(|n| {
            json!({"row_kind": "message", "role": "user", "text": format!("prompt {n}"),
                "timestamp": 1_792_700_000 + n})
        })
        .collect()
}

fn older_page(turns: std::ops::RangeInclusive<i64>, next: Option<&str>, reset: bool) -> Value {
    json!({"session_id": STOP_SESSION, "rows": older_rows(turns), "next_cursor": next, "reset": reset})
}

fn control_o() -> UserAction {
    UserAction::Input(talaria_app::app::InputKey {
        code: talaria_app::app::InputCode::Char('o'),
        ctrl: true,
        alt: false,
        shift: false,
        super_key: false,
        other: false,
    })
}

#[tokio::test]
async fn going_up_reads_page_after_page_until_the_first_prompt() {
    use talaria_core::session::{OlderBanner, OlderFailure};
    let rig = older_rig(&["session-transcript-v1"]);
    let gateway = &rig.gateway;
    let (outcome, log) = rig
        .drive(stop_mode(), |driver| async move {
            let says = |banner: Option<OlderBanner>| {
                let log = driver.log.clone();
                async move {
                    let what = format!("the line {banner:?}");
                    eventually(&what, || locked(&log).older == banner).await;
                }
            };
            driver.opened().await;
            driver.send(UserAction::OlderHistory);
            driver.send(control_o());
            says(Some(OlderBanner::Offer)).await;
            settle().await;
            assert!(gateway.requests("session.transcript").is_empty());

            // Hermes refuses once. The same step works again.
            gateway.script_error("session.transcript", None, 5000, "busy");
            driver.send(UserAction::OlderHistory);
            says(Some(OlderBanner::Failed(OlderFailure::Refused))).await;
            // The first page holds only what is shown, so the next one follows by itself.
            gateway.push_method_result("session.transcript", older_page(5..=8, Some("5"), true));
            gateway.push_method_result("session.transcript", older_page(3..=4, Some("3"), false));
            driver.send(UserAction::OlderHistory);
            says(Some(OlderBanner::Offer)).await;
            assert_eq!(locked(&driver.log).transcript.len(), 6);
            settle().await;
            assert_eq!(gateway.requests("session.transcript").len(), 3);
            gateway.push_method_result("session.transcript", older_page(1..=2, None, false));
            driver.send(UserAction::OlderHistory);
            says(None).await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    let asked = gateway.requests("session.transcript");
    let cursors: Vec<_> = asked
        .iter()
        .map(|seen| seen.params["cursor"].as_str())
        .collect();
    assert_eq!(cursors, [None, None, Some("5"), Some("3")]);
    let first = &asked[1].params;
    assert_eq!(first["session_id"], json!(STOP_SESSION));
    assert_eq!(
        (&first["order"], &first["limit"]),
        (&json!("latest"), &json!(500))
    );
    let log = locked(&log);
    let all: Vec<String> = (1..=8).map(|n| format!("prompt {n}")).collect();
    assert_eq!(log.transcript, all);
    assert!(
        !log.cells
            .iter()
            .any(|cell| cell.contains("prompt 1") || cell.contains("prompt 4")),
        "nothing older goes into the scrollback: {:?}",
        log.cells
    );
}

#[tokio::test]
async fn a_gateway_without_the_transcript_read_is_not_asked_for_pages() {
    let rig = older_rig(&[]);
    let gateway = &rig.gateway;
    let (outcome, log) = rig
        .drive(stop_mode(), |driver| async move {
            driver.opened().await;
            let before = gateway.requests("runtime.describe").len();
            driver.send(control_o());
            eventually("the question for the read", || {
                gateway.requests("runtime.describe").len() > before
            })
            .await;
            settle().await;
            driver.send(UserAction::OlderHistory);
            settle().await;
            driver.quit();
        })
        .await;
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert!(gateway.requests("session.transcript").is_empty());
    assert_eq!(locked(&log).older, None);
}
