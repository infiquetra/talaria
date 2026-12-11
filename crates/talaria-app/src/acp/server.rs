//! Agent Client Protocol (ACP) stdio server bridging an editor to Hermes.
//!
//! Standard output carries only newline-delimited JSON-RPC 2.0 frames.
//! All prompts execute on Hermes; no local processes or filesystem accesses are
//! performed on behalf of the editor, and no ACP `fs/*` or `terminal/*` powers
//! are advertised or requested.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use flight_recorder::{Event as FlightEvent, FlightRedactor, Severity};
use hermes_client::liveness::{LinkEvent, LinkState};
use hermes_client::rpc::{CallError, CallOptions};
use hermes_client::{Client, Inbound, Responder};
use hermes_contract::schemas::ClarifyRequestParams;
use hermes_contract::server_requests::ServerRequest as ContractRequest;
use serde_json::{Map, Value, json};
use talaria_core::session::TurnState;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::connection::OpenConnection;
use crate::launch::{NewSession, SESSION_SOURCE, SessionRequest, new_launch_id, new_request_id};
use crate::sessions::{OpenError, OpenedSession, SessionService, submission_id};

/// Maximum accepted inbound ACP JSON-RPC line length (4 MiB).
pub const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// Maximum concurrent in-flight `session/new` / `session/load` opens accepted by one bridge.
pub const MAX_PENDING_SESSION_OPENS: usize = 8;

/// Maximum sessions retained concurrently in one bridge instance.
pub const MAX_RETAINED_SESSIONS: usize = 64;

/// Default permission or clarification timeout when Hermes omits `timeout_s`.
const DEFAULT_PERMISSION_TIMEOUT: Duration = Duration::from_secs(290);

/// Bound for denying open permissions, skipping clarifications, or detaching during shutdown.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

/// Bound on remembered settled server-request ids so late editor replies stay silent.
const MAX_SETTLED_IDS: usize = 256;

/// Bound on buffered completion events while awaiting a `prompt.submit` acknowledgement.
const MAX_BUFFERED_COMPLETIONS: usize = 16;

/// Bound on idempotent `prompt.submit` retries after a lost acknowledgement across reconnect
/// or an acknowledgement timeout on a live socket.
const MAX_RESUBMIT_ATTEMPTS: u8 = 2;

/// Default delay before retrying an idempotent `prompt.submit` after an acknowledgement timeout
/// on a healthy socket.
const DEFAULT_SUBMIT_RECONCILE_DELAY: Duration = Duration::from_secs(1);

/// Maximum queued outbound stdout bytes before treating a wedged editor pipe as closed.
const MAX_PENDING_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

const JSONRPC_PARSE_ERROR: i64 = -32700;
const JSONRPC_INVALID_REQUEST: i64 = -32600;
const JSONRPC_METHOD_NOT_FOUND: i64 = -32601;
const JSONRPC_INVALID_PARAMS: i64 = -32602;
const JSONRPC_INTERNAL_ERROR: i64 = -32603;
const JSONRPC_SERVER_ERROR: i64 = -32000;

/// Options controlling the ACP stdio bridge.
#[derive(Debug, Clone)]
pub struct ServeOptions {
    /// Optional Hermes session identifier to attach on the first `session/new`.
    pub default_session: Option<String>,
    /// Active Flight Recorder identifier stamped into `_meta.flight_id`.
    pub flight_id: Option<String>,
    /// Maximum concurrent pending `session/new` or `session/load` requests.
    pub max_pending_session_opens: usize,
    /// Maximum sessions retained in memory concurrently.
    pub max_retained_sessions: usize,
    /// Timeout for each `prompt.submit` RPC call before reconciling an unknown outcome.
    pub submit_timeout: Duration,
    /// Delay before retrying an idempotent `prompt.submit` after a live-socket timeout.
    pub submit_reconcile_delay: Duration,
}

impl Default for ServeOptions {
    fn default() -> Self {
        Self {
            default_session: None,
            flight_id: None,
            max_pending_session_opens: MAX_PENDING_SESSION_OPENS,
            max_retained_sessions: MAX_RETAINED_SESSIONS,
            submit_timeout: hermes_client::rpc::DEFAULT_CALL_TIMEOUT,
            submit_reconcile_delay: DEFAULT_SUBMIT_RECONCILE_DELAY,
        }
    }
}

/// Reason the ACP bridge terminated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServeOutcome {
    /// The editor closed standard input cleanly.
    EditorClosed,
    /// The Hermes gateway link closed or failed permanently.
    GatewayClosed(String),
    /// Writing to standard output failed.
    OutputClosed,
}

#[derive(Debug, Default, Clone, Copy)]
struct ClientCapabilities {
    form_elicitation: bool,
}

struct BridgedSession {
    opened: OpenedSession,
    active_prompt: Option<ActivePrompt>,
    /// Monotonic counter incremented only after `session.resume` reattaches or recovers this session.
    attached_generation: u64,
    /// Monotonic counter incremented whenever a snapshot recovery or session reattach supersedes older recovery jobs.
    recovery_generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubmitState {
    InFlight,
    Admitted,
    UnknownAfterDisconnect,
    UnknownAfterTimeout { retry_at: Instant },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TurnResolution {
    EndTurn,
    Cancelled,
    Error(String),
}

#[derive(Debug, Clone)]
struct BufferedCompletion {
    admission_id: Option<String>,
    submission_id: Option<String>,
    outcome: Option<String>,
    status: Option<String>,
    failure_detail: Option<String>,
}

struct ActivePrompt {
    turn_seq: u64,
    rpc_id: Value,
    submission_id: String,
    text: String,
    admission_id: Option<String>,
    /// Execution generation belonging exclusively to this editor admission once known.
    execution_generation: Option<i64>,
    /// Whether this editor admission has actually started running (false while queued or in-flight).
    admission_started: bool,
    cancel_requested: bool,
    cancel_sent: bool,
    submit_state: SubmitState,
    submit_generation: u64,
    resubmit_attempts: u8,
    saw_gap: bool,
    saw_untagged_completion: bool,
    receipt_in_flight: bool,
    recheck_receipt_after: bool,
    streamed_text: String,
    delivered_any_delta: bool,
    buffered_completions: Vec<BufferedCompletion>,
}

struct PendingPermission {
    rpc_id: Value,
    session_id: String,
    prompt_id: String,
    execution_generation: i64,
    valid_choices: Vec<String>,
    deadline: Instant,
    settled: Arc<AtomicBool>,
    cancel_timer: Option<oneshot::Sender<()>>,
}

struct PendingElicitation {
    rpc_id: Value,
    responder: Responder,
    questions: Vec<ClarifyFieldSpec>,
}

struct PendingClarifyEvent {
    rpc_id: Value,
    session_id: String,
    prompt_id: String,
    execution_generation: i64,
    multi_select: bool,
    deadline: Instant,
    settled: Arc<AtomicBool>,
    cancel_timer: Option<oneshot::Sender<()>>,
}

#[derive(Debug, Clone)]
struct ClarifyFieldSpec {
    qid: String,
    multi_select: bool,
}

enum StdinItem {
    Frame(Value),
    ParseError,
    InvalidRequest(&'static str),
    Overlong,
}

enum JobReply {
    SessionOpened {
        rpc_id: Value,
        result: Result<OpenedSession, OpenError>,
    },
    PromptSubmitted {
        session_id: String,
        turn_seq: u64,
        result: Result<Value, CallError>,
    },
    PromptReceipt {
        session_id: String,
        turn_seq: u64,
        result: Result<Value, CallError>,
    },
    PromptCancelled {
        session_id: String,
        turn_seq: u64,
        result: Result<Value, CallError>,
    },
    Recovered {
        session_id: String,
        recovery_generation: u64,
        originating_turn_seq: Option<u64>,
        gap: hermes_client::replay::ReplayGap,
        attempt: u8,
        result: Result<OpenedSession, OpenError>,
    },
    Ignored,
}

/// Run the ACP bridge over `tokio::io::stdin()` and `tokio::io::stdout()`.
pub async fn serve_stdio(connection: OpenConnection, options: ServeOptions) -> ServeOutcome {
    serve_streams(connection, options, tokio::io::stdin(), tokio::io::stdout()).await
}

/// Run the ACP bridge over arbitrary async reader/writer streams.
pub async fn serve_streams<R, W>(
    connection: OpenConnection,
    options: ServeOptions,
    input: R,
    mut output: W,
) -> ServeOutcome
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (stdin_tx, stdin_rx) = mpsc::channel(64);
    tokio::spawn(read_stdin_loop(BufReader::new(input), stdin_tx));

    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(1);
    let writer_handle = tokio::spawn(async move {
        while let Some(bytes) = out_rx.recv().await {
            if output.write_all(&bytes).await.is_err() {
                return false;
            }
            if output.flush().await.is_err() {
                return false;
            }
        }
        let _ = output.flush().await;
        true
    });

    let client = connection.link.client();
    let launch_id = new_launch_id();
    let service = SessionService::with_client(launch_id.clone(), client.clone());
    let mut bridge = Bridge {
        connection,
        client,
        service,
        launch_id,
        flight_id: options
            .flight_id
            .or_else(|| hermes_client::record::flight().and_then(|w| w.id().map(str::to_owned))),
        default_session: options.default_session,
        max_pending_session_opens: options.max_pending_session_opens.max(1),
        max_retained_sessions: options.max_retained_sessions.max(1),
        submit_timeout: options.submit_timeout.max(Duration::from_millis(1)),
        submit_reconcile_delay: options.submit_reconcile_delay,
        pending_session_opens: 0,
        caps: ClientCapabilities::default(),
        sessions: HashMap::new(),
        pending_permissions: Vec::new(),
        pending_elicitations: Vec::new(),
        pending_clarify_events: Vec::new(),
        settled_rpc_ids: VecDeque::new(),
        settled_rpc_set: HashSet::new(),
        next_server_rpc_id: 1,
        next_submission: 0,
        next_turn_seq: 0,
        jobs: JoinSet::new(),
        out_tx: Some(out_tx),
        pending_out: VecDeque::new(),
        pending_out_bytes: 0,
    };

    let outcome = bridge.run(stdin_rx).await;
    bridge.drain_output().await;
    bridge.shutdown().await;
    drop(bridge.out_tx.take());
    let _ = tokio::time::timeout(SHUTDOWN_TIMEOUT, writer_handle).await;
    outcome
}

async fn read_stdin_loop<R: AsyncBufRead + Unpin>(mut reader: R, sender: mpsc::Sender<StdinItem>) {
    let mut buf = Vec::new();
    let mut oversized = false;
    loop {
        let available = match reader.fill_buf().await {
            Ok([]) => {
                if oversized {
                    let _ = sender.send(StdinItem::Overlong).await;
                } else if !buf.is_empty() {
                    let _ = sender.send(parse_stdin_line(&buf)).await;
                }
                break;
            }
            Ok(chunk) => chunk,
            Err(_) => break,
        };

        let newline = available.iter().position(|&b| b == b'\n');
        let take = newline.map_or(available.len(), |idx| idx + 1);
        let segment = &available[..take];

        if !oversized {
            let line_part = if newline.is_some() {
                &segment[..segment.len().saturating_sub(1)]
            } else {
                segment
            };
            if buf.len().saturating_add(line_part.len()) > MAX_FRAME_BYTES {
                oversized = true;
                buf.clear();
            } else {
                buf.extend_from_slice(line_part);
            }
        }

        reader.consume(take);

        if newline.is_some() {
            let item = if oversized {
                oversized = false;
                Some(StdinItem::Overlong)
            } else if buf.iter().all(|b| b.is_ascii_whitespace()) {
                buf.clear();
                None
            } else {
                let parsed = parse_stdin_line(&buf);
                buf.clear();
                Some(parsed)
            };
            if let Some(item) = item
                && sender.send(item).await.is_err()
            {
                break;
            }
        }
    }
}

fn is_valid_jsonrpc_id(id: &Value) -> bool {
    matches!(id, Value::Null | Value::Number(_) | Value::String(_))
}

fn parse_stdin_line(line: &[u8]) -> StdinItem {
    let trimmed = trim_cr(line);
    match serde_json::from_slice::<Value>(trimmed) {
        Ok(value) if value.is_object() => {
            if value.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
                return StdinItem::InvalidRequest(
                    "Invalid Request: expected a JSON-RPC 2.0 object.",
                );
            }
            if let Some(id) = value.get("id")
                && !is_valid_jsonrpc_id(id)
            {
                return StdinItem::InvalidRequest(
                    "Invalid Request: JSON-RPC id must be a string, number, or null.",
                );
            }
            StdinItem::Frame(value)
        }
        Ok(_) => StdinItem::InvalidRequest("Invalid Request: expected a JSON-RPC 2.0 object."),
        Err(_) => StdinItem::ParseError,
    }
}

fn trim_cr(bytes: &[u8]) -> &[u8] {
    bytes.strip_suffix(b"\r").unwrap_or(bytes)
}

struct Bridge {
    connection: OpenConnection,
    client: Client,
    service: SessionService,
    launch_id: String,
    flight_id: Option<String>,
    default_session: Option<String>,
    max_pending_session_opens: usize,
    max_retained_sessions: usize,
    submit_timeout: Duration,
    submit_reconcile_delay: Duration,
    pending_session_opens: usize,
    caps: ClientCapabilities,
    sessions: HashMap<String, BridgedSession>,
    pending_permissions: Vec<PendingPermission>,
    pending_elicitations: Vec<PendingElicitation>,
    pending_clarify_events: Vec<PendingClarifyEvent>,
    settled_rpc_ids: VecDeque<String>,
    settled_rpc_set: HashSet<String>,
    next_server_rpc_id: u64,
    next_submission: u64,
    next_turn_seq: u64,
    jobs: JoinSet<JobReply>,
    out_tx: Option<mpsc::Sender<Vec<u8>>>,
    pending_out: VecDeque<Vec<u8>>,
    pending_out_bytes: usize,
}

impl Bridge {
    async fn run(&mut self, mut stdin_rx: mpsc::Receiver<StdinItem>) -> ServeOutcome {
        loop {
            let next_deadline = self.next_prompt_deadline();
            let has_output = !self.pending_out.is_empty() && self.out_tx.is_some();

            tokio::select! {
                stdin_item = stdin_rx.recv() => {
                    match stdin_item {
                        Some(item) => {
                            if self.handle_stdin(item).await.is_err() {
                                return ServeOutcome::OutputClosed;
                            }
                        }
                        None => return ServeOutcome::EditorClosed,
                    }
                }
                link_event = self.connection.inbound.recv() => {
                    match link_event {
                        Some(LinkEvent::State(LinkState::Failed { reason, .. })) => {
                            let _ = self.fail_active_prompts(&reason).await;
                            return ServeOutcome::GatewayClosed(reason);
                        }
                        Some(LinkEvent::State(LinkState::Closed)) => {
                            let reason = "gateway connection closed".to_owned();
                            let _ = self.fail_active_prompts(&reason).await;
                            return ServeOutcome::GatewayClosed(reason);
                        }
                        Some(event) => {
                            if self.handle_link_event(event).await.is_err() {
                                return ServeOutcome::OutputClosed;
                            }
                        }
                        None => {
                            let reason = "gateway event channel closed".to_owned();
                            let _ = self.fail_active_prompts(&reason).await;
                            return ServeOutcome::GatewayClosed(reason);
                        }
                    }
                }
                Some(joined) = self.jobs.join_next() => {
                    if let Ok(reply) = joined
                        && self.handle_job_reply(reply).await.is_err()
                    {
                        return ServeOutcome::OutputClosed;
                    }
                }
                permit = reserve_output(self.out_tx.as_ref()), if has_output => {
                    match permit {
                        Ok(permit) => {
                            if let Some(bytes) = self.pending_out.pop_front() {
                                self.pending_out_bytes =
                                    self.pending_out_bytes.saturating_sub(bytes.len());
                                permit.send(bytes);
                            }
                        }
                        Err(()) => return ServeOutcome::OutputClosed,
                    }
                }
                () = wait_deadline(next_deadline) => {
                    self.prune_expired_prompts().await;
                }
            }
        }
    }

    async fn drain_output(&mut self) {
        let Some(tx) = self.out_tx.clone() else {
            return;
        };
        let _ = tokio::time::timeout(SHUTDOWN_TIMEOUT, async {
            while let Some(bytes) = self.pending_out.pop_front() {
                self.pending_out_bytes = self.pending_out_bytes.saturating_sub(bytes.len());
                if tx.send(bytes).await.is_err() {
                    break;
                }
            }
        })
        .await;
    }

    fn next_prompt_deadline(&self) -> Option<Instant> {
        let perm_min = self
            .pending_permissions
            .iter()
            .map(|pending| pending.deadline)
            .min();
        let clarify_min = self
            .pending_clarify_events
            .iter()
            .map(|pending| pending.deadline)
            .min();
        let submit_min = self
            .sessions
            .values()
            .filter_map(
                |session| match session.active_prompt.as_ref()?.submit_state {
                    SubmitState::UnknownAfterTimeout { retry_at } => Some(retry_at),
                    _ => None,
                },
            )
            .min();
        [perm_min, clarify_min, submit_min]
            .into_iter()
            .flatten()
            .min()
    }

    async fn fail_active_prompts(&mut self, reason: &str) -> std::io::Result<()> {
        let mut active_ids = Vec::new();
        for session in self.sessions.values_mut() {
            if let Some(active) = session.active_prompt.take() {
                active_ids.push(active.rpc_id);
            }
        }
        for rpc_id in active_ids {
            self.send_error(rpc_id, JSONRPC_SERVER_ERROR, reason)
                .await?;
        }
        Ok(())
    }

    async fn shutdown(&mut self) {
        let now_pending = std::mem::take(&mut self.pending_permissions);
        let mut cleanup = JoinSet::new();
        for mut perm in now_pending {
            let _ = perm.cancel_timer.take();
            if perm
                .settled
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                let client = self.client.clone();
                cleanup.spawn(async move {
                    let _ = send_approval_decision(
                        &client,
                        &perm.session_id,
                        perm.execution_generation,
                        &perm.prompt_id,
                        "deny",
                    )
                    .await;
                });
            }
        }
        let open_clarify_events = std::mem::take(&mut self.pending_clarify_events);
        for mut pending in open_clarify_events {
            let _ = pending.cancel_timer.take();
            if pending
                .settled
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                let client = self.client.clone();
                cleanup.spawn(async move {
                    let _ = send_clarify_event_answer(
                        &client,
                        &pending.session_id,
                        pending.execution_generation,
                        &pending.prompt_id,
                        "",
                    )
                    .await;
                });
            }
        }
        let open_elicitations = std::mem::take(&mut self.pending_elicitations);
        for pending in open_elicitations {
            cleanup.spawn(async move {
                let _ = pending
                    .responder
                    .respond(&json!({"outcome": "cancelled"}))
                    .await;
            });
        }
        let sessions: Vec<OpenedSession> = self
            .sessions
            .drain()
            .map(|(_, session)| session.opened)
            .collect();
        for opened in sessions {
            let service = self.service.clone();
            cleanup.spawn(async move {
                let _ = service.detach(&opened).await;
            });
        }

        let _ = tokio::time::timeout(SHUTDOWN_TIMEOUT, async {
            while cleanup.join_next().await.is_some() {}
        })
        .await;
        cleanup.abort_all();
        self.jobs.abort_all();
    }

    async fn write_frame(&mut self, frame: &Value) -> std::io::Result<()> {
        let Some(tx) = &self.out_tx else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "stdout closed",
            ));
        };
        if tx.is_closed() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "stdout writer closed",
            ));
        }
        let mut bytes = serde_json::to_vec(frame)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        bytes.push(b'\n');
        // Fast path: hand straight to the writer task without queuing when idle.
        if self.pending_out.is_empty() {
            match tx.try_send(bytes) {
                Ok(()) => return Ok(()),
                Err(mpsc::error::TrySendError::Full(returned)) => {
                    bytes = returned;
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::BrokenPipe,
                        "stdout writer closed",
                    ));
                }
            }
        }
        if self.pending_out_bytes.saturating_add(bytes.len()) > MAX_PENDING_OUTPUT_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "stdout output queue exceeded maximum pending bytes",
            ));
        }
        self.pending_out_bytes = self.pending_out_bytes.saturating_add(bytes.len());
        self.pending_out.push_back(bytes);
        Ok(())
    }

    async fn send_result(&mut self, id: Value, result: Value) -> std::io::Result<()> {
        self.write_frame(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result,
        }))
        .await
    }

    async fn send_error(&mut self, id: Value, code: i64, message: &str) -> std::io::Result<()> {
        let safe_id = if is_valid_jsonrpc_id(&id) {
            id
        } else {
            Value::Null
        };
        self.write_frame(&json!({
            "jsonrpc": "2.0",
            "id": safe_id,
            "error": {
                "code": code,
                "message": sanitize_line(message),
            },
        }))
        .await
    }

    async fn send_update(&mut self, session_id: &str, update: Value) -> std::io::Result<()> {
        self.write_frame(&json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": session_id,
                "update": update,
            },
        }))
        .await
    }

    async fn send_notice(&mut self, session_id: &str, text: &str) -> std::io::Result<()> {
        self.send_update(
            session_id,
            json!({
                "sessionUpdate": "agent_message_chunk",
                "content": {
                    "type": "text",
                    "text": text,
                },
            }),
        )
        .await
    }

    fn alloc_server_rpc_id(&mut self) -> Value {
        let id = self.next_server_rpc_id;
        self.next_server_rpc_id = self.next_server_rpc_id.saturating_add(1);
        Value::String(format!("talaria-acp-{id}"))
    }

    fn remember_settled_rpc_id(&mut self, id: &Value) {
        let key = id.to_string();
        if self.settled_rpc_set.insert(key.clone()) {
            self.settled_rpc_ids.push_back(key);
            while self.settled_rpc_ids.len() > MAX_SETTLED_IDS {
                if let Some(old) = self.settled_rpc_ids.pop_front() {
                    self.settled_rpc_set.remove(&old);
                }
            }
        }
    }

    fn metadata(&self, hermes_session_id: &str) -> Value {
        bridge_meta(hermes_session_id, self.flight_id.as_deref())
    }

    fn session_open_capacity_error(&self, existing_session_id: Option<&str>) -> Option<String> {
        if self.pending_session_opens >= self.max_pending_session_opens {
            return Some(format!(
                "Too many concurrent session open requests (limit: {}).",
                self.max_pending_session_opens
            ));
        }
        let already_retained =
            existing_session_id.is_some_and(|sid| self.sessions.contains_key(sid));
        if !already_retained
            && self
                .sessions
                .len()
                .saturating_add(self.pending_session_opens)
                >= self.max_retained_sessions
        {
            return Some(format!(
                "Maximum retained sessions reached (limit: {}).",
                self.max_retained_sessions
            ));
        }
        None
    }

    async fn handle_stdin(&mut self, item: StdinItem) -> std::io::Result<()> {
        match item {
            StdinItem::ParseError => {
                record_acp_flight_event("acp.parse_error", Severity::Error, json!({}));
                self.send_error(
                    Value::Null,
                    JSONRPC_PARSE_ERROR,
                    "Parse error: invalid JSON.",
                )
                .await
            }
            StdinItem::InvalidRequest(reason) => {
                self.send_error(Value::Null, JSONRPC_INVALID_REQUEST, reason)
                    .await
            }
            StdinItem::Overlong => {
                record_acp_flight_event(
                    "acp.overlong_frame",
                    Severity::Warn,
                    json!({"limit_bytes": MAX_FRAME_BYTES}),
                );
                let message =
                    format!("Input line exceeds the {MAX_FRAME_BYTES}-byte maximum frame limit.");
                self.send_error(Value::Null, JSONRPC_INVALID_REQUEST, &message)
                    .await
            }
            StdinItem::Frame(frame) => self.handle_frame(frame).await,
        }
    }

    async fn handle_frame(&mut self, frame: Value) -> std::io::Result<()> {
        if let Some(id) = frame.get("id")
            && !is_valid_jsonrpc_id(id)
        {
            return self
                .send_error(
                    Value::Null,
                    JSONRPC_INVALID_REQUEST,
                    "Invalid Request: JSON-RPC id must be a string, number, or null.",
                )
                .await;
        }
        if let Some(method) = frame.get("method").and_then(Value::as_str) {
            let id = frame.get("id").cloned();
            let params = frame.get("params").cloned().unwrap_or(Value::Null);
            self.handle_editor_call(method, id, params).await
        } else if let Some(id) = frame.get("id").cloned()
            && (frame.get("result").is_some() || frame.get("error").is_some())
        {
            self.handle_editor_response(id, frame).await;
            Ok(())
        } else {
            self.send_error(
                frame.get("id").cloned().unwrap_or(Value::Null),
                JSONRPC_INVALID_REQUEST,
                "Invalid Request: missing method or response payload.",
            )
            .await
        }
    }

    async fn handle_editor_call(
        &mut self,
        method: &str,
        id: Option<Value>,
        params: Value,
    ) -> std::io::Result<()> {
        record_acp_flight_event(
            "acp.inbound",
            Severity::Info,
            json!({"method": known_acp_method(method)}),
        );
        match method {
            "initialize" => {
                let Some(id) = id else { return Ok(()) };
                self.caps = negotiate_capabilities(&params);
                self.send_result(
                    id,
                    json!({
                        "protocolVersion": 1,
                        "agentInfo": {
                            "name": "talaria",
                            "version": env!("CARGO_PKG_VERSION"),
                        },
                        "agentCapabilities": {
                            "loadSession": true,
                            "promptCapabilities": {
                                "embeddedContext": false,
                                "image": false,
                                "audio": false,
                            },
                        },
                    }),
                )
                .await
            }
            "authenticate" => {
                if let Some(id) = id {
                    self.send_result(id, json!({})).await?;
                }
                Ok(())
            }
            "session/new" => {
                let Some(id) = id else { return Ok(()) };
                let existing_hint = self.default_session.as_deref();
                if let Some(reason) = self.session_open_capacity_error(existing_hint) {
                    return self.send_error(id, JSONRPC_SERVER_ERROR, &reason).await;
                }
                let cwd = params
                    .get("cwd")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."));
                let request = if let Some(default_id) = self.default_session.take() {
                    SessionRequest::ById {
                        session_id: default_id,
                    }
                } else {
                    let source =
                        choose_session_source(&self.connection.describe.session_create.sources);
                    SessionRequest::New(NewSession {
                        request_id: new_request_id(),
                        source,
                        cwd,
                        model: None,
                        provider: None,
                        reasoning: None,
                    })
                };
                self.pending_session_opens = self.pending_session_opens.saturating_add(1);
                let service = self.service.clone();
                self.jobs.spawn(async move {
                    let result = service.open_planned(request).await;
                    JobReply::SessionOpened { rpc_id: id, result }
                });
                Ok(())
            }
            "session/load" => {
                let Some(id) = id else { return Ok(()) };
                let Some(session_id) = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                else {
                    return self
                        .send_error(
                            id,
                            JSONRPC_INVALID_PARAMS,
                            "session/load requires a non-empty sessionId.",
                        )
                        .await;
                };
                if let Some(reason) = self.session_open_capacity_error(Some(&session_id)) {
                    return self.send_error(id, JSONRPC_SERVER_ERROR, &reason).await;
                }
                if self.default_session.as_deref() == Some(session_id.as_str()) {
                    self.default_session = None;
                }
                self.pending_session_opens = self.pending_session_opens.saturating_add(1);
                let service = self.service.clone();
                self.jobs.spawn(async move {
                    let result = service
                        .open_planned(SessionRequest::ById { session_id })
                        .await;
                    JobReply::SessionOpened { rpc_id: id, result }
                });
                Ok(())
            }
            "session/prompt" => {
                let Some(id) = id else { return Ok(()) };
                let Some(session_id) = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                else {
                    return self
                        .send_error(
                            id,
                            JSONRPC_INVALID_PARAMS,
                            "session/prompt requires sessionId.",
                        )
                        .await;
                };
                let Some(text) = extract_prompt_text(&params) else {
                    return self
                        .send_error(
                            id,
                            JSONRPC_INVALID_PARAMS,
                            "session/prompt requires a prompt block array.",
                        )
                        .await;
                };
                let Some(session) = self.sessions.get_mut(&session_id) else {
                    return self
                        .send_error(id, JSONRPC_INVALID_PARAMS, "Unknown sessionId.")
                        .await;
                };
                if session.active_prompt.is_some() {
                    return self
                        .send_error(
                            id,
                            JSONRPC_SERVER_ERROR,
                            "A prompt is already running for this session.",
                        )
                        .await;
                }
                self.next_submission = self.next_submission.saturating_add(1);
                self.next_turn_seq = self.next_turn_seq.saturating_add(1);
                let turn_seq = self.next_turn_seq;
                let sub_id = submission_id(&self.launch_id, self.next_submission);
                let wire_params = match build_prompt_submit_wire(&session_id, &text, &sub_id) {
                    Ok(params) => params,
                    Err(reason) => {
                        return self.send_error(id, JSONRPC_INTERNAL_ERROR, &reason).await;
                    }
                };
                let submit_generation = session.attached_generation;
                session.active_prompt = Some(ActivePrompt {
                    turn_seq,
                    rpc_id: id,
                    submission_id: sub_id,
                    text,
                    admission_id: None,
                    execution_generation: None,
                    admission_started: false,
                    cancel_requested: false,
                    cancel_sent: false,
                    submit_state: SubmitState::InFlight,
                    submit_generation,
                    resubmit_attempts: 0,
                    saw_gap: false,
                    saw_untagged_completion: false,
                    receipt_in_flight: false,
                    recheck_receipt_after: false,
                    streamed_text: String::new(),
                    delivered_any_delta: false,
                    buffered_completions: Vec::new(),
                });
                self.spawn_prompt_submit(session_id, turn_seq, wire_params);
                Ok(())
            }
            "session/cancel" => {
                if let Some(session_id) = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    self.request_cancel(session_id);
                }
                if let Some(id) = id {
                    self.send_result(id, json!({})).await?;
                }
                Ok(())
            }
            _ => {
                if let Some(id) = id {
                    let msg = format!("Method not found: {}", sanitize_line(method));
                    self.send_error(id, JSONRPC_METHOD_NOT_FOUND, &msg).await?;
                }
                Ok(())
            }
        }
    }

    fn spawn_prompt_submit(&mut self, session_id: String, turn_seq: u64, wire_params: Value) {
        let client = self.client.clone();
        let timeout = self.submit_timeout;
        self.jobs.spawn(async move {
            let result = client
                .call_raw(
                    "prompt.submit",
                    wire_params,
                    CallOptions {
                        timeout: Some(timeout),
                    },
                )
                .await;
            JobReply::PromptSubmitted {
                session_id,
                turn_seq,
                result,
            }
        });
    }

    fn request_prompt_receipt(&mut self, session_id: &str) {
        let spawn = {
            let Some(session) = self.sessions.get_mut(session_id) else {
                return;
            };
            let Some(active) = session.active_prompt.as_mut() else {
                return;
            };
            let Some(admission_id) = active.admission_id.clone() else {
                return;
            };
            if active.receipt_in_flight {
                active.recheck_receipt_after = true;
                return;
            }
            active.receipt_in_flight = true;
            active.recheck_receipt_after = false;
            Some((active.turn_seq, admission_id))
        };
        if let Some((turn_seq, admission_id)) = spawn {
            self.spawn_prompt_receipt(session_id.to_owned(), turn_seq, admission_id);
        }
    }

    fn spawn_prompt_receipt(&mut self, session_id: String, turn_seq: u64, admission_id: String) {
        let client = self.client.clone();
        self.jobs.spawn(async move {
            let result = client
                .call_raw(
                    "prompt.receipt",
                    json!({
                        "session_id": session_id,
                        "admission_id": admission_id,
                        "include_result": true,
                    }),
                    CallOptions::default(),
                )
                .await;
            JobReply::PromptReceipt {
                session_id,
                turn_seq,
                result,
            }
        });
    }

    fn maybe_resubmit_unknown_prompt(&mut self, session_id: &str) {
        let resubmit = {
            let Some(session) = self.sessions.get_mut(session_id) else {
                return;
            };
            let Some(active) = session.active_prompt.as_mut() else {
                return;
            };
            if !matches!(
                active.submit_state,
                SubmitState::UnknownAfterDisconnect | SubmitState::UnknownAfterTimeout { .. }
            ) || active.resubmit_attempts >= MAX_RESUBMIT_ATTEMPTS
            {
                return;
            }
            let Ok(wire_params) =
                build_prompt_submit_wire(session_id, &active.text, &active.submission_id)
            else {
                return;
            };
            active.resubmit_attempts = active.resubmit_attempts.saturating_add(1);
            active.submit_state = SubmitState::InFlight;
            active.submit_generation = session.attached_generation;
            Some((active.turn_seq, wire_params))
        };
        if let Some((turn_seq, wire_params)) = resubmit {
            self.spawn_prompt_submit(session_id.to_owned(), turn_seq, wire_params);
        }
    }

    fn request_cancel(&mut self, session_id: &str) {
        let dispatch = {
            let Some(session) = self.sessions.get_mut(session_id) else {
                return;
            };
            let Some(active) = session.active_prompt.as_mut() else {
                return;
            };
            active.cancel_requested = true;
            // Retain cancellation intent until Hermes confirms our admission_id so we never
            // send a session-wide interrupt that could cancel another viewer's running turn.
            let Some(admission_id) = active.admission_id.clone() else {
                return;
            };
            if active.cancel_sent {
                return;
            }
            active.cancel_sent = true;
            Some((active.turn_seq, admission_id))
        };
        if let Some((turn_seq, admission_id)) = dispatch {
            self.spawn_cancel_admission(session_id.to_owned(), turn_seq, admission_id);
        }
    }

    fn spawn_cancel_admission(&mut self, session_id: String, turn_seq: u64, admission_id: String) {
        let client = self.client.clone();
        self.jobs.spawn(async move {
            let result = client
                .call_raw(
                    "prompt.cancel",
                    json!({
                        "session_id": session_id,
                        "admission_id": admission_id,
                    }),
                    CallOptions::default(),
                )
                .await;
            JobReply::PromptCancelled {
                session_id,
                turn_seq,
                result,
            }
        });
    }

    fn spawn_legacy_interrupt(&mut self, session_id: String, execution_generation: i64) {
        let client = self.client.clone();
        self.jobs.spawn(async move {
            let _ = client
                .call_raw(
                    "session.interrupt",
                    json!({
                        "session_id": session_id,
                        "execution_generation": execution_generation,
                    }),
                    CallOptions::default(),
                )
                .await;
            JobReply::Ignored
        });
    }

    async fn handle_editor_response(&mut self, id: Value, frame: Value) {
        if let Some(pos) = self
            .pending_permissions
            .iter()
            .position(|pending| pending.rpc_id == id)
        {
            let mut pending = self.pending_permissions.remove(pos);
            let _ = pending.cancel_timer.take();
            let now = Instant::now();
            let choice =
                apply_permission_reply(&frame, &pending.valid_choices, pending.deadline, now)
                    .to_owned();
            if pending
                .settled
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                let client = self.client.clone();
                self.jobs.spawn(async move {
                    let _ = send_approval_decision(
                        &client,
                        &pending.session_id,
                        pending.execution_generation,
                        &pending.prompt_id,
                        &choice,
                    )
                    .await;
                    JobReply::Ignored
                });
            }
            return;
        }

        if let Some(pos) = self
            .pending_clarify_events
            .iter()
            .position(|pending| pending.rpc_id == id)
        {
            let mut pending = self.pending_clarify_events.remove(pos);
            let _ = pending.cancel_timer.take();
            let now = Instant::now();
            let answer = if now >= pending.deadline {
                String::new()
            } else {
                clarify_event_answer_from_reply(&frame, &pending.prompt_id, pending.multi_select)
            };
            if pending
                .settled
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                let client = self.client.clone();
                self.jobs.spawn(async move {
                    let _ = send_clarify_event_answer(
                        &client,
                        &pending.session_id,
                        pending.execution_generation,
                        &pending.prompt_id,
                        &answer,
                    )
                    .await;
                    JobReply::Ignored
                });
            }
            return;
        }

        if let Some(pos) = self
            .pending_elicitations
            .iter()
            .position(|pending| pending.rpc_id == id)
        {
            let pending = self.pending_elicitations.remove(pos);
            let reply = clarification_from_reply(&frame, &pending.questions);
            self.jobs.spawn(async move {
                let _ = pending.responder.respond(&reply).await;
                JobReply::Ignored
            });
            return;
        }

        // Late responses to permissions/clarifications settled by another viewer or timed out are ignored cleanly.
        let _ = self.settled_rpc_set.contains(&id.to_string());
    }

    async fn prune_expired_prompts(&mut self) {
        let now = Instant::now();
        let mut expired_perms = Vec::new();
        let mut remaining_perms = Vec::with_capacity(self.pending_permissions.len());
        for pending in self.pending_permissions.drain(..) {
            if pending.deadline <= now || pending.settled.load(Ordering::Acquire) {
                expired_perms.push(pending);
            } else {
                remaining_perms.push(pending);
            }
        }
        self.pending_permissions = remaining_perms;
        for mut perm in expired_perms {
            let _ = perm.cancel_timer.take();
            self.remember_settled_rpc_id(&perm.rpc_id);
            if perm
                .settled
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                let client = self.client.clone();
                self.jobs.spawn(async move {
                    let _ = send_approval_decision(
                        &client,
                        &perm.session_id,
                        perm.execution_generation,
                        &perm.prompt_id,
                        "deny",
                    )
                    .await;
                    JobReply::Ignored
                });
            }
        }

        let mut expired_clarifies = Vec::new();
        let mut remaining_clarifies = Vec::with_capacity(self.pending_clarify_events.len());
        for pending in self.pending_clarify_events.drain(..) {
            if pending.deadline <= now || pending.settled.load(Ordering::Acquire) {
                expired_clarifies.push(pending);
            } else {
                remaining_clarifies.push(pending);
            }
        }
        self.pending_clarify_events = remaining_clarifies;
        for mut clarify in expired_clarifies {
            let _ = clarify.cancel_timer.take();
            self.remember_settled_rpc_id(&clarify.rpc_id);
            if clarify
                .settled
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                let client = self.client.clone();
                self.jobs.spawn(async move {
                    let _ = send_clarify_event_answer(
                        &client,
                        &clarify.session_id,
                        clarify.execution_generation,
                        &clarify.prompt_id,
                        "",
                    )
                    .await;
                    JobReply::Ignored
                });
            }
        }
        let due_submits: Vec<String> = self
            .sessions
            .iter()
            .filter_map(
                |(sid, session)| match session.active_prompt.as_ref()?.submit_state {
                    SubmitState::UnknownAfterTimeout { retry_at } if retry_at <= now => {
                        Some(sid.clone())
                    }
                    _ => None,
                },
            )
            .collect();
        for sid in due_submits {
            self.maybe_resubmit_unknown_prompt(&sid);
        }
    }

    async fn handle_job_reply(&mut self, reply: JobReply) -> std::io::Result<()> {
        match reply {
            JobReply::SessionOpened { rpc_id, result } => {
                self.pending_session_opens = self.pending_session_opens.saturating_sub(1);
                match result {
                    Ok(opened) => {
                        let sid = opened.session_id.clone();
                        if !self.sessions.contains_key(&sid)
                            && self.sessions.len() >= self.max_retained_sessions
                        {
                            let service = self.service.clone();
                            self.jobs.spawn(async move {
                                let _ = service.detach(&opened).await;
                                JobReply::Ignored
                            });
                            let reason = format!(
                                "Maximum retained sessions reached (limit: {}).",
                                self.max_retained_sessions
                            );
                            return self.send_error(rpc_id, JSONRPC_SERVER_ERROR, &reason).await;
                        }
                        let cursor = opened.cursor.clone();
                        if let Some(existing) = self.sessions.get_mut(&sid) {
                            existing.opened = opened;
                            existing.attached_generation =
                                existing.attached_generation.saturating_add(1);
                            existing.recovery_generation =
                                existing.recovery_generation.saturating_add(1);
                        } else {
                            self.sessions.insert(
                                sid.clone(),
                                BridgedSession {
                                    opened,
                                    active_prompt: None,
                                    attached_generation: 0,
                                    recovery_generation: 0,
                                },
                            );
                        }
                        self.connection.link.track(&sid, cursor);
                        let meta = self.metadata(&sid);
                        self.send_result(
                            rpc_id,
                            json!({
                                "sessionId": sid,
                                "_meta": meta,
                            }),
                        )
                        .await
                    }
                    Err(error) => {
                        let message = open_error_message(&error);
                        self.send_error(rpc_id, JSONRPC_SERVER_ERROR, &message)
                            .await
                    }
                }
            }
            JobReply::PromptSubmitted {
                session_id,
                turn_seq,
                result,
            } => {
                let matches_turn = self
                    .sessions
                    .get(&session_id)
                    .and_then(|session| session.active_prompt.as_ref())
                    .is_some_and(|active| active.turn_seq == turn_seq);
                if !matches_turn {
                    return Ok(());
                }
                match result {
                    Ok(value) => {
                        if value.get("voice_stopped").and_then(Value::as_bool) == Some(true) {
                            if let Some(active) = self
                                .sessions
                                .get_mut(&session_id)
                                .and_then(|session| session.active_prompt.take())
                            {
                                return self
                                    .send_error(
                                        active.rpc_id,
                                        JSONRPC_SERVER_ERROR,
                                        "Hermes treated the prompt as a voice-stop phrase and did not admit a turn.",
                                    )
                                    .await;
                            }
                            return Ok(());
                        }
                        let admission_id = value
                            .get("admission_id")
                            .and_then(Value::as_str)
                            .filter(|id| !id.is_empty())
                            .map(str::to_owned);
                        let status = value.get("status").and_then(Value::as_str);
                        let outcome = value.get("outcome").and_then(Value::as_str);
                        let generation = value.get("execution_generation").and_then(Value::as_i64);

                        if status == Some("unknown") {
                            if let Some(active) = self
                                .sessions
                                .get_mut(&session_id)
                                .and_then(|session| session.active_prompt.take())
                            {
                                return self
                                    .send_error(
                                        active.rpc_id,
                                        JSONRPC_SERVER_ERROR,
                                        "Hermes returned an indeterminate prompt submission status.",
                                    )
                                    .await;
                            }
                            return Ok(());
                        }
                        if admission_id.is_none() && status != Some("terminal") {
                            if let Some(active) = self
                                .sessions
                                .get_mut(&session_id)
                                .and_then(|session| session.active_prompt.take())
                            {
                                return self
                                    .send_error(
                                        active.rpc_id,
                                        JSONRPC_SERVER_ERROR,
                                        "Hermes did not return an admission identifier for prompt.submit.",
                                    )
                                    .await;
                            }
                            return Ok(());
                        }

                        let mut send_cancel = None;
                        let mut buffered_resolution = None;
                        let mut need_receipt = false;
                        let mut immediate_resolution = None;

                        if let Some(session) = self.sessions.get_mut(&session_id)
                            && let Some(active) = session.active_prompt.as_mut()
                        {
                            active.admission_id = admission_id.clone();
                            active.submit_state = SubmitState::Admitted;
                            if matches!(status, Some("started" | "streaming")) {
                                active.admission_started = true;
                            }
                            if let Some(exec_gen) = generation {
                                active.execution_generation = Some(exec_gen);
                                session.opened.execution_generation = exec_gen;
                            }

                            if let Some(adm) = admission_id.as_deref()
                                && let Some(matched) =
                                    active.buffered_completions.iter().find(|item| {
                                        item.admission_id.as_deref() == Some(adm)
                                            || item.submission_id.as_deref()
                                                == Some(active.submission_id.as_str())
                                    })
                            {
                                buffered_resolution = Some(classify_turn_completion(
                                    matched.outcome.as_deref(),
                                    matched.status.as_deref(),
                                    None,
                                    matched.failure_detail.as_deref(),
                                    None,
                                    active.cancel_requested,
                                ));
                            } else if status == Some("terminal") {
                                let result_obj =
                                    value.get("result").filter(|item| item.is_object());
                                let resolution = classify_turn_completion(
                                    outcome,
                                    None,
                                    result_obj,
                                    None,
                                    None,
                                    active.cancel_requested,
                                );
                                match resolution {
                                    TurnResolution::Error(_) | TurnResolution::Cancelled => {
                                        immediate_resolution = Some(resolution);
                                    }
                                    TurnResolution::EndTurn => {
                                        if admission_id.is_some() {
                                            active.saw_gap = true;
                                            need_receipt = true;
                                        } else {
                                            immediate_resolution = Some(TurnResolution::Error(
                                                "Replay gap occurred while prompt was active; turn receipt could not be queried without an admission identifier.".into(),
                                            ));
                                        }
                                    }
                                }
                            } else {
                                active.buffered_completions.clear();
                                if (active.saw_gap || active.saw_untagged_completion)
                                    && admission_id.is_some()
                                {
                                    active.saw_untagged_completion = false;
                                    need_receipt = true;
                                }
                                if active.cancel_requested
                                    && !active.cancel_sent
                                    && let Some(adm) = active.admission_id.clone()
                                {
                                    active.cancel_sent = true;
                                    send_cancel = Some((active.turn_seq, adm));
                                }
                            }
                        }

                        if let Some(resolution) = buffered_resolution.or(immediate_resolution) {
                            return self
                                .finish_active_prompt(&session_id, resolution, None)
                                .await;
                        }
                        if need_receipt {
                            self.request_prompt_receipt(&session_id);
                        }
                        if let Some((turn_seq, admission_id)) = send_cancel {
                            self.spawn_cancel_admission(session_id, turn_seq, admission_id);
                        }
                        Ok(())
                    }
                    Err(error) => {
                        if matches!(error, CallError::TimedOut { .. }) {
                            let mut retry_now = false;
                            let mut exhausted_rpc_id = None;
                            if let Some(session) = self.sessions.get_mut(&session_id)
                                && let Some(active) = session.active_prompt.as_mut()
                            {
                                if active.resubmit_attempts >= MAX_RESUBMIT_ATTEMPTS {
                                    exhausted_rpc_id =
                                        session.active_prompt.take().map(|a| a.rpc_id);
                                } else if session.attached_generation > active.submit_generation {
                                    active.submit_state = SubmitState::UnknownAfterDisconnect;
                                    retry_now = true;
                                } else {
                                    active.submit_state = SubmitState::UnknownAfterTimeout {
                                        retry_at: Instant::now() + self.submit_reconcile_delay,
                                    };
                                }
                            }
                            if let Some(rpc_id) = exhausted_rpc_id {
                                return self
                                    .send_error(
                                        rpc_id,
                                        JSONRPC_SERVER_ERROR,
                                        "Prompt submission timed out without acknowledgement from Hermes; turn state is unknown.",
                                    )
                                    .await;
                            }
                            if retry_now {
                                self.maybe_resubmit_unknown_prompt(&session_id);
                            }
                            return Ok(());
                        }
                        if matches!(error, CallError::Unknown { .. }) {
                            let mut retry_now = false;
                            let mut exhausted_rpc_id = None;
                            if let Some(session) = self.sessions.get_mut(&session_id)
                                && let Some(active) = session.active_prompt.as_mut()
                            {
                                if active.resubmit_attempts >= MAX_RESUBMIT_ATTEMPTS {
                                    exhausted_rpc_id =
                                        session.active_prompt.take().map(|a| a.rpc_id);
                                } else {
                                    active.submit_state = SubmitState::UnknownAfterDisconnect;
                                    retry_now =
                                        session.attached_generation > active.submit_generation;
                                }
                            }
                            if let Some(rpc_id) = exhausted_rpc_id {
                                return self
                                    .send_error(
                                        rpc_id,
                                        JSONRPC_SERVER_ERROR,
                                        "Prompt submission outcome remained unknown after reconnect.",
                                    )
                                    .await;
                            }
                            if retry_now {
                                self.maybe_resubmit_unknown_prompt(&session_id);
                            }
                            return Ok(());
                        }
                        let Some(active) = self
                            .sessions
                            .get_mut(&session_id)
                            .and_then(|session| session.active_prompt.take())
                        else {
                            return Ok(());
                        };
                        let message = format!("Hermes rejected prompt.submit: {error}");
                        self.send_error(active.rpc_id, JSONRPC_SERVER_ERROR, &message)
                            .await
                    }
                }
            }
            JobReply::PromptReceipt {
                session_id,
                turn_seq,
                result,
            } => {
                let Some(recheck) = self
                    .sessions
                    .get_mut(&session_id)
                    .and_then(|session| session.active_prompt.as_mut())
                    .filter(|active| active.turn_seq == turn_seq)
                    .map(|active| {
                        active.receipt_in_flight = false;
                        std::mem::take(&mut active.recheck_receipt_after)
                    })
                else {
                    return Ok(());
                };
                match result {
                    Ok(receipt) => {
                        let status = receipt.get("status").and_then(Value::as_str);
                        let outcome = receipt.get("outcome").and_then(Value::as_str);
                        let result_obj = receipt.get("result").filter(|item| item.is_object());
                        if status == Some("terminal")
                            || matches!(
                                outcome,
                                Some(
                                    "completed"
                                        | "cancelled"
                                        | "interrupted"
                                        | "failed"
                                        | "error"
                                        | "unknown"
                                )
                            )
                        {
                            let (cancel_requested, saw_gap, delivered_any_delta, streamed_text) = {
                                let Some(active) = self
                                    .sessions
                                    .get(&session_id)
                                    .and_then(|session| session.active_prompt.as_ref())
                                else {
                                    return Ok(());
                                };
                                (
                                    active.cancel_requested,
                                    active.saw_gap,
                                    active.delivered_any_delta,
                                    active.streamed_text.clone(),
                                )
                            };
                            let resolution = classify_turn_completion(
                                outcome,
                                None,
                                result_obj,
                                None,
                                None,
                                cancel_requested,
                            );
                            let final_response = result_obj
                                .and_then(|obj| obj.get("final_response"))
                                .and_then(Value::as_str);
                            match resolution {
                                TurnResolution::Error(msg) => {
                                    return self
                                        .finish_active_prompt(
                                            &session_id,
                                            TurnResolution::Error(msg),
                                            None,
                                        )
                                        .await;
                                }
                                TurnResolution::Cancelled => {
                                    let missing = missing_recovered_text(
                                        &streamed_text,
                                        delivered_any_delta,
                                        final_response,
                                        false,
                                    )
                                    .ok()
                                    .flatten();
                                    return self
                                        .finish_active_prompt(
                                            &session_id,
                                            TurnResolution::Cancelled,
                                            missing,
                                        )
                                        .await;
                                }
                                TurnResolution::EndTurn => {
                                    match missing_recovered_text(
                                        &streamed_text,
                                        delivered_any_delta,
                                        final_response,
                                        saw_gap,
                                    ) {
                                        Ok(missing) => {
                                            return self
                                                .finish_active_prompt(
                                                    &session_id,
                                                    TurnResolution::EndTurn,
                                                    missing,
                                                )
                                                .await;
                                        }
                                        Err(gap_error) => {
                                            return self
                                                .finish_active_prompt(
                                                    &session_id,
                                                    TurnResolution::Error(gap_error.to_owned()),
                                                    None,
                                                )
                                                .await;
                                        }
                                    }
                                }
                            }
                        }
                        if matches!(status, Some("running" | "queued" | "started")) {
                            if let Some(session) = self.sessions.get_mut(&session_id)
                                && let Some(active) = session.active_prompt.as_mut()
                            {
                                if matches!(status, Some("running" | "started")) {
                                    active.admission_started = true;
                                }
                                if let Some(exec_gen) =
                                    receipt.get("execution_generation").and_then(Value::as_i64)
                                {
                                    active.execution_generation = Some(exec_gen);
                                }
                            }
                            if recheck {
                                self.request_prompt_receipt(&session_id);
                            }
                            return Ok(());
                        }
                        let Some(active) = self
                            .sessions
                            .get_mut(&session_id)
                            .and_then(|session| session.active_prompt.take())
                        else {
                            return Ok(());
                        };
                        self.send_error(
                            active.rpc_id,
                            JSONRPC_SERVER_ERROR,
                            "Replay gap occurred while prompt was active; turn state could not be reconciled.",
                        )
                        .await
                    }
                    Err(error) => {
                        let saw_gap = self
                            .sessions
                            .get(&session_id)
                            .and_then(|session| session.active_prompt.as_ref())
                            .is_some_and(|active| active.saw_gap);
                        if !saw_gap && error.outcome_unknown() {
                            return Ok(());
                        }
                        let Some(active) = self
                            .sessions
                            .get_mut(&session_id)
                            .and_then(|session| session.active_prompt.take())
                        else {
                            return Ok(());
                        };
                        let message = if saw_gap {
                            "Replay gap occurred while prompt was active; turn receipt could not be read."
                        } else {
                            "Could not verify turn completion via prompt.receipt."
                        };
                        self.send_error(active.rpc_id, JSONRPC_SERVER_ERROR, message)
                            .await
                    }
                }
            }
            JobReply::PromptCancelled {
                session_id,
                turn_seq,
                result,
            } => {
                let mut resolve_withdrawn = false;
                let mut legacy_interrupt_gen = None;
                if let Some(session) = self.sessions.get_mut(&session_id)
                    && let Some(active) = session.active_prompt.as_mut()
                    && active.turn_seq == turn_seq
                {
                    match result {
                        Ok(value) => {
                            let status = value.get("status").and_then(Value::as_str);
                            let outcome = value.get("outcome").and_then(Value::as_str);
                            if let Some(exec_gen) =
                                value.get("execution_generation").and_then(Value::as_i64)
                            {
                                active.execution_generation = Some(exec_gen);
                            }
                            if status == Some("started") {
                                active.admission_started = true;
                            }
                            if !active.admission_started
                                && status == Some("terminal")
                                && matches!(outcome, Some("cancelled" | "interrupted"))
                            {
                                resolve_withdrawn = true;
                            }
                        }
                        Err(CallError::Rpc(rpc_error))
                            if rpc_error.code == JSONRPC_METHOD_NOT_FOUND
                                || rpc_error.reason.as_deref() == Some("unknown_method") =>
                        {
                            // Only fall back to session.interrupt for older gateways when this
                            // editor owns the active started turn and knows its own generation.
                            if active.admission_started {
                                legacy_interrupt_gen = active.execution_generation;
                            }
                        }
                        Err(_) => {}
                    }
                }
                if resolve_withdrawn {
                    return self
                        .finish_active_prompt(&session_id, TurnResolution::Cancelled, None)
                        .await;
                }
                if let Some(exec_gen) = legacy_interrupt_gen {
                    self.spawn_legacy_interrupt(session_id, exec_gen);
                }
                Ok(())
            }
            JobReply::Recovered {
                session_id,
                recovery_generation,
                originating_turn_seq,
                gap,
                attempt,
                result,
            } => {
                let is_current_recovery = self
                    .sessions
                    .get(&session_id)
                    .is_some_and(|session| session.recovery_generation == recovery_generation);
                if !is_current_recovery {
                    return Ok(());
                }
                match result {
                    Ok(opened) => {
                        let turn_running = matches!(opened.state.turn(), TurnState::Running);
                        let mut action = RecoveryAction::None;
                        if let Some(session) = self.sessions.get_mut(&session_id) {
                            let cursor = opened.cursor.clone();
                            session.opened = opened;
                            session.attached_generation =
                                session.attached_generation.saturating_add(1);
                            self.connection.link.resync(&session_id, cursor);
                            if let Some(active) = session.active_prompt.as_mut() {
                                if matches!(
                                    active.submit_state,
                                    SubmitState::UnknownAfterDisconnect
                                        | SubmitState::UnknownAfterTimeout { .. }
                                ) {
                                    action = RecoveryAction::Resubmit;
                                } else if originating_turn_seq == Some(active.turn_seq) {
                                    active.saw_gap = true;
                                    if active.admission_id.is_some() {
                                        action = RecoveryAction::ReconcileReceipt;
                                    } else if !turn_running
                                        && active.submit_state != SubmitState::InFlight
                                    {
                                        action = RecoveryAction::FailGap;
                                    }
                                }
                            }
                        }
                        match action {
                            RecoveryAction::None => Ok(()),
                            RecoveryAction::Resubmit => {
                                self.maybe_resubmit_unknown_prompt(&session_id);
                                Ok(())
                            }
                            RecoveryAction::ReconcileReceipt => {
                                self.request_prompt_receipt(&session_id);
                                Ok(())
                            }
                            RecoveryAction::FailGap => {
                                if let Some(active) = self
                                    .sessions
                                    .get_mut(&session_id)
                                    .and_then(|session| session.active_prompt.take())
                                {
                                    self.send_error(
                                        active.rpc_id,
                                        JSONRPC_SERVER_ERROR,
                                        "Replay gap occurred while prompt was active; turn completion was lost.",
                                    )
                                    .await?;
                                }
                                Ok(())
                            }
                        }
                    }
                    Err(error) => {
                        let mut retry_resync = None;
                        let pending = self.sessions.get_mut(&session_id).and_then(|session| {
                            let matches_origin = originating_turn_seq.is_some()
                                && session
                                    .active_prompt
                                    .as_ref()
                                    .is_some_and(|a| Some(a.turn_seq) == originating_turn_seq);
                            if matches_origin {
                                session.active_prompt.take()
                            } else {
                                // An older recovery failed after a newer prompt started: do NOT
                                // terminate the newer prompt, and perform one bounded resync retry
                                // so ReplayTracker exits Gapped and delivers the newer turn's events.
                                if session.active_prompt.is_some() && attempt == 0 {
                                    session.recovery_generation =
                                        session.recovery_generation.saturating_add(1);
                                    retry_resync = Some(session.recovery_generation);
                                }
                                None
                            }
                        });
                        if let Some(next_gen) = retry_resync {
                            let service = self.service.clone();
                            let sid = session_id.clone();
                            self.jobs.spawn(async move {
                                let result = service.recover(gap.clone()).await;
                                JobReply::Recovered {
                                    session_id: sid,
                                    recovery_generation: next_gen,
                                    originating_turn_seq: None,
                                    gap,
                                    attempt: 1,
                                    result,
                                }
                            });
                        }
                        if let Some(active) = pending {
                            let message = open_error_message(&error);
                            self.send_error(active.rpc_id, JSONRPC_SERVER_ERROR, &message)
                                .await?;
                        }
                        Ok(())
                    }
                }
            }
            JobReply::Ignored => Ok(()),
        }
    }

    async fn finish_active_prompt(
        &mut self,
        session_id: &str,
        resolution: TurnResolution,
        recovered_text: Option<&str>,
    ) -> std::io::Result<()> {
        let Some(active) = self
            .sessions
            .get_mut(session_id)
            .and_then(|session| session.active_prompt.take())
        else {
            return Ok(());
        };
        if let Some(text) = recovered_text.filter(|text| !text.is_empty()) {
            self.send_update(
                session_id,
                json!({
                    "sessionUpdate": "agent_message_chunk",
                    "content": {
                        "type": "text",
                        "text": text,
                    },
                }),
            )
            .await?;
        }
        match resolution {
            TurnResolution::Error(message) => {
                self.send_error(active.rpc_id, JSONRPC_SERVER_ERROR, &message)
                    .await
            }
            TurnResolution::Cancelled => {
                let meta = self.metadata(session_id);
                self.send_result(
                    active.rpc_id,
                    json!({
                        "stopReason": "cancelled",
                        "_meta": meta,
                    }),
                )
                .await
            }
            TurnResolution::EndTurn => {
                let meta = self.metadata(session_id);
                self.send_result(
                    active.rpc_id,
                    json!({
                        "stopReason": "end_turn",
                        "_meta": meta,
                    }),
                )
                .await
            }
        }
    }

    async fn handle_link_event(&mut self, event: LinkEvent) -> std::io::Result<()> {
        match event {
            LinkEvent::Inbound {
                item: Inbound::Event(event),
                ..
            } => {
                let raw = event.raw;
                let payload = raw.get("payload").cloned().unwrap_or(Value::Null);
                let kind = raw.get("type").and_then(Value::as_str).unwrap_or("");
                let session_id = event
                    .frame
                    .session_id
                    .as_deref()
                    .filter(|id| !id.is_empty())
                    .or_else(|| {
                        payload
                            .get("session_id")
                            .and_then(Value::as_str)
                            .filter(|id| !id.is_empty())
                    })
                    .map(str::to_owned);
                self.handle_hermes_event(kind, session_id.as_deref(), &raw, &payload)
                    .await
            }
            LinkEvent::Inbound {
                item: Inbound::ServerRequest(request),
                ..
            } => self.handle_hermes_server_request(request).await,
            LinkEvent::Reattached {
                session_id,
                subscription_id,
            } => {
                // Retry unknown prompt submissions only after `session.resume` reattaches this
                // session on the new connection (never on raw socket `Connected`).
                if let Some(session) = self.sessions.get_mut(&session_id) {
                    session.opened.subscription_id = subscription_id;
                    session.attached_generation = session.attached_generation.saturating_add(1);
                    session.recovery_generation = session.recovery_generation.saturating_add(1);
                }
                self.maybe_resubmit_unknown_prompt(&session_id);
                Ok(())
            }
            LinkEvent::Gap(gap) => {
                if let Some(session) = self.sessions.get_mut(&gap.session_id) {
                    session.recovery_generation = session.recovery_generation.saturating_add(1);
                    let recovery_generation = session.recovery_generation;
                    let originating_turn_seq = session.active_prompt.as_mut().map(|active| {
                        active.saw_gap = true;
                        active.turn_seq
                    });
                    let session_id = gap.session_id.clone();
                    let service = self.service.clone();
                    self.jobs.spawn(async move {
                        let result = service.recover(gap.clone()).await;
                        JobReply::Recovered {
                            session_id,
                            recovery_generation,
                            originating_turn_seq,
                            gap,
                            attempt: 0,
                            result,
                        }
                    });
                }
                Ok(())
            }
            LinkEvent::SessionGone { session_id } => {
                if let Some(mut session) = self.sessions.remove(&session_id)
                    && let Some(active) = session.active_prompt.take()
                {
                    self.send_error(
                        active.rpc_id,
                        JSONRPC_SERVER_ERROR,
                        "Hermes session is no longer available.",
                    )
                    .await?;
                }
                Ok(())
            }
            LinkEvent::State(_) | LinkEvent::Inbound { .. } => Ok(()),
        }
    }

    async fn handle_hermes_event(
        &mut self,
        kind: &str,
        session_id: Option<&str>,
        raw: &Value,
        payload: &Value,
    ) -> std::io::Result<()> {
        if matches!(kind, "approval.settled" | "approval.cancelled") {
            if let Some(prompt_id) = payload.get("prompt_id").and_then(Value::as_str) {
                let mut settled_ids = Vec::new();
                let mut remaining = Vec::with_capacity(self.pending_permissions.len());
                for mut pending in self.pending_permissions.drain(..) {
                    let matched = pending.prompt_id == prompt_id
                        && session_id.is_none_or(|sid| sid == pending.session_id);
                    if matched {
                        pending.settled.store(true, Ordering::Release);
                        let _ = pending.cancel_timer.take();
                        settled_ids.push(pending.rpc_id);
                    } else {
                        remaining.push(pending);
                    }
                }
                self.pending_permissions = remaining;
                for rpc_id in settled_ids {
                    self.remember_settled_rpc_id(&rpc_id);
                }
            }
            return Ok(());
        }

        if matches!(kind, "clarify.settled" | "clarify.cancelled") {
            if let Some(prompt_id) = payload.get("prompt_id").and_then(Value::as_str) {
                let mut settled_ids = Vec::new();
                let mut remaining = Vec::with_capacity(self.pending_clarify_events.len());
                for mut pending in self.pending_clarify_events.drain(..) {
                    let matched = pending.prompt_id == prompt_id
                        && session_id.is_none_or(|sid| sid == pending.session_id);
                    if matched {
                        pending.settled.store(true, Ordering::Release);
                        let _ = pending.cancel_timer.take();
                        settled_ids.push(pending.rpc_id);
                    } else {
                        remaining.push(pending);
                    }
                }
                self.pending_clarify_events = remaining;
                for rpc_id in settled_ids {
                    self.remember_settled_rpc_id(&rpc_id);
                }
            }
            return Ok(());
        }

        let Some(session_id) = session_id else {
            return Ok(());
        };
        if !self.sessions.contains_key(session_id) {
            return Ok(());
        }

        let event_admission = payload
            .get("admission_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .or_else(|| {
                raw.get("admission_id")
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty())
            });
        let generation = raw
            .get("execution_generation")
            .and_then(Value::as_i64)
            .or_else(|| payload.get("execution_generation").and_then(Value::as_i64));
        if let Some(session) = self.sessions.get_mut(session_id) {
            if let Some(generation) = generation {
                session.opened.execution_generation = generation;
            }
            // Only bind execution generation and started state from events that explicitly match
            // this editor's admitted turn, so another viewer's turn never taints cancellation.
            if let Some(active) = session.active_prompt.as_mut()
                && active.admission_id.is_some()
                && event_admission == active.admission_id.as_deref()
            {
                if let Some(generation) = generation {
                    active.execution_generation = Some(generation);
                }
                if matches!(
                    kind,
                    "message.start" | "message.delta" | "reasoning.delta" | "tool.start"
                ) {
                    active.admission_started = true;
                }
            }
        }

        match kind {
            "message.delta" => {
                if let Some(text) = payload
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty())
                {
                    if let Some(session) = self.sessions.get_mut(session_id)
                        && let Some(active) = session.active_prompt.as_mut()
                        && active.admission_id.is_some()
                        && (event_admission == active.admission_id.as_deref()
                            || (event_admission.is_none() && active.admission_started))
                    {
                        active.streamed_text.push_str(text);
                        active.delivered_any_delta = true;
                    }
                    self.send_update(
                        session_id,
                        json!({
                            "sessionUpdate": "agent_message_chunk",
                            "content": {
                                "type": "text",
                                "text": text,
                            },
                        }),
                    )
                    .await?;
                }
            }
            "reasoning.delta" => {
                if let Some(text) = payload
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty())
                {
                    self.send_update(
                        session_id,
                        json!({
                            "sessionUpdate": "agent_thought_chunk",
                            "content": {
                                "type": "text",
                                "text": text,
                            },
                        }),
                    )
                    .await?;
                }
            }
            "tool.start" => {
                let tool_call_id = payload
                    .get("tool_call_id")
                    .or_else(|| payload.get("tool_id"))
                    .and_then(Value::as_str)
                    .unwrap_or("tool");
                let title = tool_title(payload);
                let mut update = json!({
                    "sessionUpdate": "tool_call",
                    "toolCallId": tool_call_id,
                    "title": title,
                    "status": "in_progress",
                });
                if let Some(args) = payload.get("args") {
                    update["rawInput"] = args.clone();
                }
                self.send_update(session_id, update).await?;
            }
            "tool.complete" => {
                let tool_call_id = payload
                    .get("tool_call_id")
                    .or_else(|| payload.get("tool_id"))
                    .and_then(Value::as_str)
                    .unwrap_or("tool");
                let failed = payload
                    .get("is_error")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let mut update = json!({
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": tool_call_id,
                    "status": if failed { "failed" } else { "completed" },
                });
                if let Some(result) = payload.get("result") {
                    update["rawOutput"] = result.clone();
                }
                self.send_update(session_id, update).await?;
            }
            "approval.request" => {
                self.handle_approval_event(session_id, raw, payload).await?;
            }
            "clarify.request" => {
                self.handle_clarify_event(session_id, raw, payload).await?;
            }
            "message.complete" => {
                let event_submission = payload
                    .get("submission_id")
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty())
                    .or_else(|| {
                        raw.get("submission_id")
                            .and_then(Value::as_str)
                            .filter(|id| !id.is_empty())
                    });
                let outcome = payload.get("outcome").and_then(Value::as_str);
                let status = payload.get("status").and_then(Value::as_str);
                let failure_reason = payload.get("failure_reason").and_then(Value::as_str);
                let error_text = payload.get("error").and_then(Value::as_str);

                let mut verify_receipt = false;
                let resolution = {
                    let Some(session) = self.sessions.get_mut(session_id) else {
                        return Ok(());
                    };
                    let Some(active) = session.active_prompt.as_mut() else {
                        return Ok(());
                    };
                    match correlate_completion(active, event_admission, event_submission) {
                        CompletionMatch::Matches => Some(classify_turn_completion(
                            outcome,
                            status,
                            None,
                            failure_reason,
                            error_text,
                            active.cancel_requested,
                        )),
                        CompletionMatch::VerifyReceipt => {
                            verify_receipt = true;
                            None
                        }
                        CompletionMatch::BufferUntilAck => {
                            if event_admission.is_none() && event_submission.is_none() {
                                active.saw_untagged_completion = true;
                            } else if active.buffered_completions.len() < MAX_BUFFERED_COMPLETIONS {
                                active.buffered_completions.push(BufferedCompletion {
                                    admission_id: event_admission.map(str::to_owned),
                                    submission_id: event_submission.map(str::to_owned),
                                    outcome: outcome.map(str::to_owned),
                                    status: status.map(str::to_owned),
                                    failure_detail: failure_reason
                                        .or(error_text)
                                        .map(str::to_owned),
                                });
                            }
                            None
                        }
                        CompletionMatch::OtherTurn => None,
                    }
                };
                if verify_receipt {
                    self.request_prompt_receipt(session_id);
                } else if let Some(resolution) = resolution {
                    self.finish_active_prompt(session_id, resolution, None)
                        .await?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    async fn handle_approval_event(
        &mut self,
        session_id: &str,
        raw: &Value,
        payload: &Value,
    ) -> std::io::Result<()> {
        let Some(prompt_id) = payload
            .get("prompt_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
        else {
            return Ok(());
        };
        if self
            .pending_permissions
            .iter()
            .any(|pending| pending.prompt_id == prompt_id && pending.session_id == session_id)
        {
            return Ok(());
        }
        let execution_generation = payload
            .get("execution_generation")
            .and_then(Value::as_i64)
            .or_else(|| raw.get("execution_generation").and_then(Value::as_i64))
            .or_else(|| {
                self.sessions
                    .get(session_id)
                    .map(|session| session.opened.execution_generation)
            })
            .unwrap_or(1);

        let raw_choices: Vec<String> = payload
            .get("choices")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let (valid_choices, options) = build_permission_options(&raw_choices);
        let title = payload
            .get("description")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| payload.get("command").and_then(Value::as_str))
            .unwrap_or("Hermes approval request");
        let mut tool_call = json!({
            "toolCallId": prompt_id,
            "title": title,
        });
        if let Some(command) = payload.get("command").and_then(Value::as_str) {
            tool_call["rawInput"] = json!({"command": command});
        }
        let timeout = payload
            .get("timeout_s")
            .and_then(Value::as_f64)
            .filter(|secs| secs.is_finite() && *secs > 0.0)
            .map(|secs| Duration::from_secs_f64(secs.clamp(0.05, 300.0)))
            .unwrap_or(DEFAULT_PERMISSION_TIMEOUT);
        let deadline = Instant::now() + timeout;
        let settled = Arc::new(AtomicBool::new(false));
        let (cancel_tx, cancel_rx) = oneshot::channel();

        // Independent deadline task so even a blocked stdout writer never postpones denial to Hermes.
        spawn_permission_deadline_watcher(
            self.client.clone(),
            session_id.to_owned(),
            execution_generation,
            prompt_id.clone(),
            deadline,
            Arc::clone(&settled),
            cancel_rx,
        );

        let rpc_id = self.alloc_server_rpc_id();
        self.pending_permissions.push(PendingPermission {
            rpc_id: rpc_id.clone(),
            session_id: session_id.to_owned(),
            prompt_id,
            execution_generation,
            valid_choices,
            deadline,
            settled,
            cancel_timer: Some(cancel_tx),
        });

        self.write_frame(&json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "method": "session/request_permission",
            "params": {
                "sessionId": session_id,
                "toolCall": tool_call,
                "options": options,
            },
        }))
        .await
    }

    async fn handle_clarify_event(
        &mut self,
        session_id: &str,
        raw: &Value,
        payload: &Value,
    ) -> std::io::Result<()> {
        let Some(prompt_id) = payload
            .get("prompt_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
        else {
            return Ok(());
        };
        if self
            .pending_clarify_events
            .iter()
            .any(|pending| pending.prompt_id == prompt_id && pending.session_id == session_id)
        {
            return Ok(());
        }
        let execution_generation = payload
            .get("execution_generation")
            .and_then(Value::as_i64)
            .or_else(|| raw.get("execution_generation").and_then(Value::as_i64))
            .or_else(|| {
                self.sessions
                    .get(session_id)
                    .map(|session| session.opened.execution_generation)
            })
            .unwrap_or(1);

        if !self.caps.form_elicitation {
            // Signed-off ACP v1 event disposition: a `clarify.request` arrives as a Hermes
            // session event with no JSON-RPC request ID to answer with -32601, so the bridge
            // sends `clarify.respond` with an empty skip answer (preventing a gateway stall)
            // and emits an informative session notice to the editor.
            let client = self.client.clone();
            let sid = session_id.to_owned();
            let pid = prompt_id.clone();
            self.jobs.spawn(async move {
                let _ =
                    send_clarify_event_answer(&client, &sid, execution_generation, &pid, "").await;
                JobReply::Ignored
            });
            self.send_notice(
                session_id,
                "Hermes asked a clarification question that requires ACP form elicitation; skipped because this editor did not negotiate elicitation.",
            )
            .await?;
            return Ok(());
        }

        let question = payload
            .get("question")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Hermes requested clarification.");
        let choices: Vec<String> = payload
            .get("choices")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let multi_select = payload
            .get("multi_select")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let timeout = payload
            .get("timeout_s")
            .and_then(Value::as_f64)
            .filter(|secs| secs.is_finite() && *secs > 0.0)
            .map(|secs| Duration::from_secs_f64(secs.clamp(0.05, 300.0)))
            .unwrap_or(DEFAULT_PERMISSION_TIMEOUT);
        let deadline = Instant::now() + timeout;
        let settled = Arc::new(AtomicBool::new(false));
        let (cancel_tx, cancel_rx) = oneshot::channel();

        spawn_clarify_deadline_watcher(
            self.client.clone(),
            session_id.to_owned(),
            execution_generation,
            prompt_id.clone(),
            deadline,
            Arc::clone(&settled),
            cancel_rx,
        );

        let schema = build_single_clarify_schema(&prompt_id, question, &choices, multi_select);
        let rpc_id = self.alloc_server_rpc_id();
        self.pending_clarify_events.push(PendingClarifyEvent {
            rpc_id: rpc_id.clone(),
            session_id: session_id.to_owned(),
            prompt_id,
            execution_generation,
            multi_select,
            deadline,
            settled,
            cancel_timer: Some(cancel_tx),
        });

        self.write_frame(&json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "method": "elicitation/create",
            "params": {
                "sessionId": session_id,
                "mode": "form",
                "message": question,
                "requestedSchema": schema,
            },
        }))
        .await
    }

    async fn handle_hermes_server_request(
        &mut self,
        request: hermes_client::ServerRequest,
    ) -> std::io::Result<()> {
        let target_session = request
            .session_id
            .as_deref()
            .filter(|id| self.sessions.contains_key(*id))
            .map(str::to_owned);

        match request.request {
            ContractRequest::Sudo(_)
            | ContractRequest::DisplayInstallSudo(_)
            | ContractRequest::Secret(_)
            | ContractRequest::VaultCode(_)
            | ContractRequest::VaultUnlockPrompt(_) => {
                let kind = server_request_name(&request.request);
                let responder = request.responder;
                self.jobs.spawn(async move {
                    let _ = responder
                        .fail(
                            JSONRPC_METHOD_NOT_FOUND,
                            &format!("talaria acp serve does not support masked request: {kind}"),
                        )
                        .await;
                    JobReply::Ignored
                });
                if let Some(session_id) = target_session {
                    let notice = format!(
                        "Hermes requested masked input ({kind}), which is not supported over ACP; continue in the terminal with `talaria attach`."
                    );
                    self.send_notice(&session_id, &notice).await?;
                }
                Ok(())
            }
            ContractRequest::Clarify(params) => {
                self.handle_clarify_request(target_session, params, request.responder)
                    .await
            }
            other => {
                let kind = server_request_name(&other);
                let responder = request.responder;
                self.jobs.spawn(async move {
                    let _ = responder
                        .fail(
                            JSONRPC_METHOD_NOT_FOUND,
                            &format!("talaria acp serve does not support server request: {kind}"),
                        )
                        .await;
                    JobReply::Ignored
                });
                Ok(())
            }
        }
    }

    async fn handle_clarify_request(
        &mut self,
        target_session: Option<String>,
        params: ClarifyRequestParams,
        responder: Responder,
    ) -> std::io::Result<()> {
        let Some(session_id) = target_session else {
            self.jobs.spawn(async move {
                let _ = responder
                    .fail(
                        JSONRPC_METHOD_NOT_FOUND,
                        "talaria acp serve cannot route clarification without an attached session",
                    )
                    .await;
                JobReply::Ignored
            });
            return Ok(());
        };

        if !self.caps.form_elicitation {
            // Signed-off ACP v1 server-request disposition: a `clarify` JSON-RPC server request
            // carries a request ID, so the bridge refuses it with -32601 and emits a plain notice.
            self.jobs.spawn(async move {
                let _ = responder
                    .fail(
                        JSONRPC_METHOD_NOT_FOUND,
                        "talaria acp serve requires negotiated ACP form elicitation for clarify requests",
                    )
                    .await;
                JobReply::Ignored
            });
            self.send_notice(
                &session_id,
                "Hermes asked a clarification question that requires ACP form elicitation; refused because this editor did not negotiate elicitation.",
            )
            .await?;
            return Ok(());
        }

        let (schema, questions, message) = build_elicitation_schema(&params);
        let rpc_id = self.alloc_server_rpc_id();
        self.pending_elicitations.push(PendingElicitation {
            rpc_id: rpc_id.clone(),
            responder,
            questions,
        });
        self.write_frame(&json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "method": "elicitation/create",
            "params": {
                "sessionId": session_id,
                "mode": "form",
                "message": message,
                "requestedSchema": schema,
            },
        }))
        .await
    }
}

enum RecoveryAction {
    None,
    Resubmit,
    ReconcileReceipt,
    FailGap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompletionMatch {
    Matches,
    BufferUntilAck,
    VerifyReceipt,
    OtherTurn,
}

fn correlate_completion(
    active: &ActivePrompt,
    event_admission: Option<&str>,
    event_submission: Option<&str>,
) -> CompletionMatch {
    if let Some(ev_sub) = event_submission {
        return if ev_sub == active.submission_id {
            CompletionMatch::Matches
        } else {
            CompletionMatch::OtherTurn
        };
    }
    if let Some(known_adm) = active.admission_id.as_deref() {
        return match event_admission {
            Some(ev_adm) if ev_adm == known_adm => CompletionMatch::Matches,
            Some(_) => CompletionMatch::OtherTurn,
            // An untagged completion may belong to another viewer on the same session;
            // verify against our own admission receipt before resolving the editor's turn.
            None => CompletionMatch::VerifyReceipt,
        };
    }
    // Submission acknowledgement has not arrived yet: never let another viewer's turn resolve
    // the editor's prompt prematurely. Buffer until `prompt.submit` returns our `admission_id`.
    CompletionMatch::BufferUntilAck
}

fn classify_turn_completion(
    outcome: Option<&str>,
    completion_status: Option<&str>,
    result: Option<&Value>,
    failure_reason: Option<&str>,
    error_text: Option<&str>,
    cancel_requested: bool,
) -> TurnResolution {
    let flag = |key: &str| {
        result
            .and_then(|value| value.get(key))
            .and_then(Value::as_bool)
    };
    let detail = [
        failure_reason,
        error_text,
        result.and_then(|r| r.get("error")).and_then(Value::as_str),
        result
            .and_then(|r| r.get("failure_reason"))
            .and_then(Value::as_str),
        result
            .and_then(|r| r.get("turn_exit_reason"))
            .and_then(Value::as_str),
    ]
    .into_iter()
    .flatten()
    .map(str::trim)
    .find(|text| !text.is_empty());

    if outcome == Some("unknown") {
        return TurnResolution::Error(match detail {
            Some(reason) => format!("Hermes turn outcome is unknown: {reason}"),
            None => "Hermes turn ended with an unknown outcome.".to_owned(),
        });
    }
    if matches!(outcome, Some("failed" | "error"))
        || completion_status == Some("error")
        || flag("failed") == Some(true)
    {
        return TurnResolution::Error(match detail {
            Some(reason) => format!("Hermes turn failed: {reason}"),
            None => "Hermes turn failed.".to_owned(),
        });
    }
    if matches!(outcome, Some("cancelled" | "interrupted"))
        || completion_status == Some("interrupted")
        || flag("interrupted") == Some(true)
    {
        return TurnResolution::Cancelled;
    }
    if flag("completed") == Some(false) || flag("partial") == Some(true) {
        return TurnResolution::Error(match detail {
            Some(reason) => format!("Hermes turn did not complete cleanly: {reason}"),
            None => "Hermes turn did not complete cleanly.".to_owned(),
        });
    }
    if outcome == Some("completed")
        || completion_status == Some("complete")
        || flag("completed") == Some(true)
    {
        if cancel_requested && outcome != Some("completed") && completion_status != Some("complete")
        {
            return TurnResolution::Cancelled;
        }
        return TurnResolution::EndTurn;
    }
    if cancel_requested && outcome.is_none() && completion_status.is_none() {
        return TurnResolution::Cancelled;
    }
    TurnResolution::Error(match detail {
        Some(reason) => format!("Hermes turn ended with an unrecognized outcome: {reason}"),
        None => "Hermes turn ended with an unrecognized outcome.".to_owned(),
    })
}

fn missing_recovered_text<'a>(
    streamed: &str,
    delivered_any_delta: bool,
    final_response: Option<&'a str>,
    require_answer: bool,
) -> Result<Option<&'a str>, &'static str> {
    match final_response {
        Some(full) => {
            if !delivered_any_delta || streamed.is_empty() {
                Ok((!full.is_empty()).then_some(full))
            } else if let Some(suffix) = full.strip_prefix(streamed) {
                Ok((!suffix.is_empty()).then_some(suffix))
            } else if require_answer {
                Err(
                    "Replay gap occurred while prompt was active; missing output could not be reconstructed cleanly.",
                )
            } else {
                Ok(None)
            }
        }
        None => {
            if require_answer {
                Err(
                    "Replay gap occurred while prompt was active; turn receipt did not include the final answer.",
                )
            } else {
                Ok(None)
            }
        }
    }
}

fn spawn_permission_deadline_watcher(
    client: Client,
    session_id: String,
    execution_generation: i64,
    prompt_id: String,
    deadline: Instant,
    settled: Arc<AtomicBool>,
    cancel_rx: oneshot::Receiver<()>,
) {
    tokio::spawn(async move {
        tokio::select! {
            _ = cancel_rx => {}
            () = tokio::time::sleep_until(deadline) => {
                if settled
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    let _ = send_approval_decision(
                        &client,
                        &session_id,
                        execution_generation,
                        &prompt_id,
                        "deny",
                    )
                    .await;
                }
            }
        }
    });
}

fn spawn_clarify_deadline_watcher(
    client: Client,
    session_id: String,
    execution_generation: i64,
    prompt_id: String,
    deadline: Instant,
    settled: Arc<AtomicBool>,
    cancel_rx: oneshot::Receiver<()>,
) {
    tokio::spawn(async move {
        tokio::select! {
            _ = cancel_rx => {}
            () = tokio::time::sleep_until(deadline) => {
                if settled
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    let _ = send_clarify_event_answer(
                        &client,
                        &session_id,
                        execution_generation,
                        &prompt_id,
                        "",
                    )
                    .await;
                }
            }
        }
    });
}

async fn reserve_output(
    tx: Option<&mpsc::Sender<Vec<u8>>>,
) -> Result<mpsc::OwnedPermit<Vec<u8>>, ()> {
    let Some(tx) = tx else {
        return std::future::pending().await;
    };
    tx.clone().reserve_owned().await.map_err(|_| ())
}

async fn wait_deadline(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending::<()>().await,
    }
}

async fn send_approval_decision(
    client: &Client,
    session_id: &str,
    execution_generation: i64,
    prompt_id: &str,
    choice: &str,
) -> Result<Value, CallError> {
    client
        .call_raw(
            "approval.respond",
            json!({
                "session_id": session_id,
                "execution_generation": execution_generation,
                "prompt_id": prompt_id,
                "choice": choice,
            }),
            CallOptions {
                timeout: Some(Duration::from_secs(300)),
            },
        )
        .await
}

async fn send_clarify_event_answer(
    client: &Client,
    session_id: &str,
    execution_generation: i64,
    prompt_id: &str,
    answer: &str,
) -> Result<Value, CallError> {
    client
        .call_raw(
            "clarify.respond",
            json!({
                "session_id": session_id,
                "execution_generation": execution_generation,
                "prompt_id": prompt_id,
                "answer": answer,
            }),
            CallOptions {
                timeout: Some(Duration::from_secs(300)),
            },
        )
        .await
}

fn negotiate_capabilities(params: &Value) -> ClientCapabilities {
    let form_elicitation = params
        .pointer("/clientCapabilities/elicitation/form")
        .is_some_and(|value| !value.is_null() && value != &Value::Bool(false));
    ClientCapabilities { form_elicitation }
}

fn choose_session_source(offered: &[String]) -> String {
    for preferred in ["acp", SESSION_SOURCE, "cli"] {
        if offered.iter().any(|source| source == preferred) {
            return preferred.to_owned();
        }
    }
    offered
        .first()
        .cloned()
        .unwrap_or_else(|| SESSION_SOURCE.to_owned())
}

fn extract_prompt_text(params: &Value) -> Option<String> {
    let blocks = params.get("prompt")?.as_array()?;
    let mut parts = Vec::new();
    for block in blocks {
        if let Some(text) = block.as_str() {
            parts.push(text.to_owned());
        } else if block.get("type").and_then(Value::as_str) == Some("text")
            && let Some(text) = block.get("text").and_then(Value::as_str)
        {
            parts.push(text.to_owned());
        }
    }
    Some(parts.join("\n"))
}

/// Validate through the typed contract override and emit only the minimal wire keys.
fn build_prompt_submit_wire(
    session_id: &str,
    text: &str,
    submission_id: &str,
) -> Result<Value, String> {
    let checked = hermes_contract::overrides::prompt_submit_params(session_id, text, submission_id);
    hermes_contract::overrides::check_prompt_submit(&checked).map_err(|error| error.to_string())?;
    Ok(crate::sessions::submit_params(
        &checked.session_id,
        &checked.text,
        checked.submission_id.as_deref().unwrap_or(submission_id),
    ))
}

fn bridge_meta(hermes_session_id: &str, flight_id: Option<&str>) -> Value {
    let flight = flight_id
        .filter(|id| !id.is_empty())
        .map_or(Value::Null, |id| Value::String(id.to_owned()));
    json!({
        "hermes_session_id": hermes_session_id,
        "flight_id": flight,
    })
}

fn build_permission_options(raw_choices: &[String]) -> (Vec<String>, Vec<Value>) {
    let source: Vec<String> = if raw_choices.is_empty() {
        vec!["once".into(), "deny".into()]
    } else {
        raw_choices.to_vec()
    };

    // Place "once" before "session" so editors choosing by `allow_once` pick single-use first.
    let mut ordered = Vec::new();
    for preferred in ["once", "session", "always", "deny"] {
        if source.iter().any(|choice| choice == preferred)
            && !ordered.iter().any(|choice| choice == preferred)
        {
            ordered.push(preferred.to_owned());
        }
    }
    for extra in &source {
        if !ordered.iter().any(|choice| choice == extra) {
            ordered.push(extra.clone());
        }
    }

    let options = ordered
        .iter()
        .map(|choice| {
            let (name, kind) = match choice.as_str() {
                "once" => ("Allow once".to_owned(), "allow_once"),
                "session" => ("Allow for this session".to_owned(), "allow_once"),
                "always" => (
                    "Always allow (permanent, saved to Hermes config)".to_owned(),
                    "allow_always",
                ),
                "deny" => ("Deny".to_owned(), "reject_once"),
                other => (sanitize_line(other), "allow_once"),
            };
            json!({
                "optionId": choice,
                "name": name,
                "kind": kind,
            })
        })
        .collect();

    (ordered, options)
}

fn apply_permission_reply<'a>(
    frame: &'a Value,
    valid_choices: &'a [String],
    deadline: Instant,
    now: Instant,
) -> &'a str {
    if now >= deadline {
        return "deny";
    }
    permission_choice_from_reply(frame, valid_choices)
}

fn permission_choice_from_reply<'a>(frame: &'a Value, valid_choices: &'a [String]) -> &'a str {
    if frame.get("error").is_some() {
        return "deny";
    }
    let outcome = frame.pointer("/result/outcome");
    if outcome
        .and_then(|value| value.get("outcome"))
        .and_then(Value::as_str)
        == Some("selected")
        && let Some(option_id) = outcome
            .and_then(|value| value.get("optionId"))
            .and_then(Value::as_str)
        && let Some(matched) = valid_choices
            .iter()
            .find(|choice| choice.as_str() == option_id)
    {
        return matched.as_str();
    }
    "deny"
}

fn build_clarify_field_schema(question: &str, choices: &[String], multi_select: bool) -> Value {
    let mut field = Map::new();
    field.insert("title".into(), Value::String(question.to_owned()));
    field.insert("description".into(), Value::String(question.to_owned()));
    if multi_select {
        field.insert("type".into(), Value::String("array".into()));
        let mut items = Map::new();
        items.insert("type".into(), Value::String("string".into()));
        if !choices.is_empty() {
            items.insert("enum".into(), json!(choices));
        }
        field.insert("items".into(), Value::Object(items));
    } else {
        field.insert("type".into(), Value::String("string".into()));
        if !choices.is_empty() {
            field.insert("enum".into(), json!(choices));
        }
    }
    Value::Object(field)
}

fn build_single_clarify_schema(
    prompt_id: &str,
    question: &str,
    choices: &[String],
    multi_select: bool,
) -> Value {
    let mut properties = Map::new();
    properties.insert(
        prompt_id.to_owned(),
        build_clarify_field_schema(question, choices, multi_select),
    );
    json!({
        "type": "object",
        "properties": properties,
        "required": [prompt_id],
    })
}

fn build_elicitation_schema(
    params: &ClarifyRequestParams,
) -> (Value, Vec<ClarifyFieldSpec>, String) {
    let mut properties = Map::new();
    let mut required = Vec::new();
    let mut questions = Vec::new();
    let mut prompts = Vec::new();
    for question in &params.questions {
        let choices = question.choices.as_deref().unwrap_or(&[]);
        properties.insert(
            question.qid.clone(),
            build_clarify_field_schema(&question.question, choices, question.multi_select),
        );
        required.push(Value::String(question.qid.clone()));
        questions.push(ClarifyFieldSpec {
            qid: question.qid.clone(),
            multi_select: question.multi_select,
        });
        prompts.push(question.question.clone());
    }
    let message = if prompts.is_empty() {
        "Hermes requested clarification.".into()
    } else {
        prompts.join("\n")
    };
    let schema = json!({
        "type": "object",
        "properties": properties,
        "required": required,
    });
    (schema, questions, message)
}

fn encode_clarify_answer(value: &Value, multi_select: bool) -> Option<String> {
    match value {
        Value::Null => None,
        Value::Array(items) => {
            let strings: Vec<String> = items
                .iter()
                .filter_map(|item| match item {
                    Value::String(text) if !text.is_empty() => Some(text.clone()),
                    Value::Null => None,
                    other => Some(other.to_string()),
                })
                .collect();
            if strings.is_empty() {
                Some(String::new())
            } else {
                serde_json::to_string(&strings).ok()
            }
        }
        Value::String(text) => {
            if multi_select {
                if text.trim().is_empty() {
                    Some(String::new())
                } else if serde_json::from_str::<Vec<String>>(text).is_ok() {
                    Some(text.clone())
                } else {
                    serde_json::to_string(&[text]).ok()
                }
            } else {
                Some(text.clone())
            }
        }
        other => {
            let rendered = other.to_string();
            if multi_select {
                serde_json::to_string(&[rendered]).ok()
            } else {
                Some(rendered)
            }
        }
    }
}

fn clarify_event_answer_from_reply(frame: &Value, prompt_id: &str, multi_select: bool) -> String {
    if frame.get("error").is_some() {
        return String::new();
    }
    if frame.pointer("/result/action").and_then(Value::as_str) != Some("accept") {
        return String::new();
    }
    let Some(content) = frame.pointer("/result/content").and_then(Value::as_object) else {
        return String::new();
    };
    let value = content
        .get(prompt_id)
        .or_else(|| content.get("answer"))
        .or_else(|| content.values().next());
    value
        .and_then(|val| encode_clarify_answer(val, multi_select))
        .unwrap_or_default()
}

fn clarification_from_reply(frame: &Value, questions: &[ClarifyFieldSpec]) -> Value {
    if frame.get("error").is_some() {
        return json!({"outcome": "cancelled"});
    }
    if frame.pointer("/result/action").and_then(Value::as_str) != Some("accept") {
        return json!({"outcome": "cancelled"});
    }
    let Some(content) = frame.pointer("/result/content").and_then(Value::as_object) else {
        return json!({"outcome": "cancelled"});
    };
    let mut answers = Map::new();
    for spec in questions {
        if let Some(value) = content.get(&spec.qid) {
            let mapped = match encode_clarify_answer(value, spec.multi_select) {
                Some(text) => Value::String(text),
                None => Value::Null,
            };
            answers.insert(spec.qid.clone(), mapped);
        }
    }
    json!({
        "answers": answers,
        "outcome": "submitted",
    })
}

fn tool_title(payload: &Value) -> String {
    let name = payload
        .get("tool_name")
        .or_else(|| payload.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("tool");
    match payload
        .get("context")
        .and_then(Value::as_str)
        .filter(|context| !context.trim().is_empty())
    {
        Some(context) => format!("{name}: {context}"),
        None => name.to_owned(),
    }
}

fn open_error_message(error: &OpenError) -> String {
    match error {
        OpenError::NotFound => "Hermes session was not found.".into(),
        OpenError::Refused { reason } => format!("Hermes refused session request: {reason}"),
        OpenError::MismatchedSession { .. } => "Hermes returned a different session.".into(),
        OpenError::Unknown => "Session open outcome was unknown after disconnect.".into(),
        OpenError::Link(reason) => format!("Gateway link error: {reason}"),
        OpenError::NotInFolder { .. } | OpenError::FolderUnknown => {
            "Hermes session did not match the requested folder.".into()
        }
    }
}

fn server_request_name(request: &ContractRequest) -> &'static str {
    match request {
        ContractRequest::Approval(_) => "approval",
        ContractRequest::Clarify(_) => "clarify",
        ContractRequest::DisplayInstallSudo(_) => "display.install.sudo",
        ContractRequest::PreviewAct(_) => "preview.act",
        ContractRequest::PreviewRead(_) => "preview.read",
        ContractRequest::Secret(_) => "secret",
        ContractRequest::SetupBeat(_) => "setup_beat",
        ContractRequest::Sudo(_) => "sudo",
        ContractRequest::TerminalRead(_) => "terminal.read",
        ContractRequest::ThemeApply(_) => "theme.apply",
        ContractRequest::ThemePick(_) => "theme.pick",
        ContractRequest::Tour(_) => "tour",
        ContractRequest::VaultCode(_) => "vault.code",
        ContractRequest::VaultSaveLogin(_) => "vault.save_login",
        ContractRequest::VaultUnlockPrompt(_) => "vault.unlock_prompt",
        ContractRequest::WindowRead(_) => "window.read",
        _ => "unknown",
    }
}

fn known_acp_method(method: &str) -> &'static str {
    match method {
        "initialize" => "initialize",
        "authenticate" => "authenticate",
        "session/new" => "session/new",
        "session/load" => "session/load",
        "session/prompt" => "session/prompt",
        "session/cancel" => "session/cancel",
        _ => "other",
    }
}

fn record_acp_flight_event(name: &'static str, severity: Severity, attrs: Value) {
    let Some(writer) = hermes_client::record::flight() else {
        return;
    };
    let mut event = FlightEvent::new(name);
    event.severity = severity;
    event.attrs = attrs;
    writer.enqueue(FlightRedactor::event(event, writer.mode()));
}

fn sanitize_line(text: &str) -> String {
    talaria_core::text::sanitize(text).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_meta_carries_only_session_and_flight_ids_and_null_when_off() {
        let full = bridge_meta("sess-1", Some("0123456789abcdef0123456789abcdef"));
        let object = full.as_object().expect("meta object");
        assert_eq!(object.len(), 2);
        assert_eq!(object["hermes_session_id"], "sess-1");
        assert_eq!(object["flight_id"], "0123456789abcdef0123456789abcdef");

        let without_flight = bridge_meta("sess-1", None);
        let obj = without_flight.as_object().expect("meta object");
        assert_eq!(obj.len(), 2);
        assert_eq!(obj["hermes_session_id"], "sess-1");
        assert!(obj["flight_id"].is_null());
    }

    #[test]
    fn prompt_submit_wire_omits_unattended_and_hermes_launched() {
        let wire = build_prompt_submit_wire("sess-1", "hello", "talaria-1-1").expect("valid");
        let object = wire.as_object().expect("wire object");
        assert_eq!(object.len(), 3);
        assert_eq!(object["session_id"], "sess-1");
        assert_eq!(object["text"], "hello");
        assert_eq!(object["submission_id"], "talaria-1-1");
        assert!(!object.contains_key("hermes_launched"));
        assert!(!object.contains_key("finite"));
    }

    #[test]
    fn permission_options_place_once_first_and_mark_always_permanent() {
        let choices = vec![
            "deny".into(),
            "session".into(),
            "always".into(),
            "once".into(),
        ];
        let (ordered, options) = build_permission_options(&choices);
        assert_eq!(ordered, vec!["once", "session", "always", "deny"]);
        assert_eq!(options[0]["optionId"], "once");
        assert_eq!(options[0]["kind"], "allow_once");
        assert_eq!(options[2]["optionId"], "always");
        assert_eq!(options[2]["kind"], "allow_always");
        assert!(
            options[2]["name"]
                .as_str()
                .expect("always label")
                .to_lowercase()
                .contains("permanent")
        );
    }

    #[test]
    fn permission_reply_enforces_deadline_and_defaults_to_deny() {
        let valid = vec!["once".into(), "always".into(), "deny".into()];
        let now = Instant::now();
        let future = now + Duration::from_secs(5);
        let past = now - Duration::from_millis(1);
        let allow_once =
            json!({"result": {"outcome": {"outcome": "selected", "optionId": "once"}}});

        assert_eq!(
            apply_permission_reply(&allow_once, &valid, future, now),
            "once"
        );
        assert_eq!(
            apply_permission_reply(&allow_once, &valid, past, now),
            "deny"
        );
        assert_eq!(
            apply_permission_reply(&allow_once, &valid, now, now),
            "deny"
        );
        assert_eq!(
            permission_choice_from_reply(
                &json!({"error": {"code": -32603, "message": "failed"}}),
                &valid
            ),
            "deny"
        );
        assert_eq!(
            permission_choice_from_reply(
                &json!({"result": {"outcome": {"outcome": "cancelled"}}}),
                &valid
            ),
            "deny"
        );
        assert_eq!(
            permission_choice_from_reply(
                &json!({"result": {"outcome": {"outcome": "selected", "optionId": "bogus"}}}),
                &valid
            ),
            "deny"
        );
    }

    #[test]
    fn negotiate_capabilities_only_enables_form_elicitation_when_offered() {
        assert!(!negotiate_capabilities(&json!({"clientCapabilities": {}})).form_elicitation);
        assert!(
            !negotiate_capabilities(
                &json!({"clientCapabilities": {"elicitation": {"form": false}}})
            )
            .form_elicitation
        );
        assert!(
            negotiate_capabilities(&json!({"clientCapabilities": {"elicitation": {"form": {}}}}))
                .form_elicitation
        );
    }

    #[test]
    fn clarification_reply_preserves_multi_select_and_cancels_decline_or_error() {
        let specs = vec![
            ClarifyFieldSpec {
                qid: "label".into(),
                multi_select: false,
            },
            ClarifyFieldSpec {
                qid: "envs".into(),
                multi_select: true,
            },
        ];
        let accepted = clarification_from_reply(
            &json!({"result": {"action": "accept", "content": {
                "label": "rc1",
                "envs": ["staging", "prod"]
            }}}),
            &specs,
        );
        assert_eq!(
            accepted,
            json!({
                "answers": {"label": "rc1", "envs": "[\"staging\",\"prod\"]"},
                "outcome": "submitted"
            })
        );
        assert_eq!(
            clarification_from_reply(&json!({"result": {"action": "decline"}}), &specs),
            json!({"outcome": "cancelled"})
        );
        assert_eq!(
            clarification_from_reply(
                &json!({"error": {"code": -32603, "message": "boom"}}),
                &specs
            ),
            json!({"outcome": "cancelled"})
        );

        let multi_schema = build_single_clarify_schema(
            "env-q",
            "Which environments?",
            &["staging".into(), "prod".into()],
            true,
        );
        assert_eq!(multi_schema["properties"]["env-q"]["type"], "array");
        assert_eq!(
            multi_schema["properties"]["env-q"]["items"]["enum"],
            json!(["staging", "prod"])
        );
        assert_eq!(
            clarify_event_answer_from_reply(
                &json!({"result": {"action": "accept", "content": {"env-q": ["staging", "prod"]}}}),
                "env-q",
                true
            ),
            "[\"staging\",\"prod\"]"
        );
    }

    #[test]
    fn parse_stdin_line_validates_jsonrpc_id_type() {
        assert!(matches!(
            parse_stdin_line(b"{bad json}"),
            StdinItem::ParseError
        ));
        assert!(matches!(
            parse_stdin_line(b"[]"),
            StdinItem::InvalidRequest(_)
        ));
        assert!(matches!(
            parse_stdin_line(br#"{"id":1,"method":"initialize"}"#),
            StdinItem::InvalidRequest(_)
        ));
        for bad in [
            br#"{"jsonrpc":"2.0","id":true,"method":"initialize"}"#.as_slice(),
            br#"{"jsonrpc":"2.0","id":[1,2],"method":"initialize"}"#.as_slice(),
            br#"{"jsonrpc":"2.0","id":{"a":1},"method":"initialize"}"#.as_slice(),
        ] {
            assert!(
                matches!(parse_stdin_line(bad), StdinItem::InvalidRequest(_)),
                "expected invalid id for {}",
                String::from_utf8_lossy(bad)
            );
        }
        for good in [
            br#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#.as_slice(),
            br#"{"jsonrpc":"2.0","id":"req-1","method":"initialize"}"#.as_slice(),
            br#"{"jsonrpc":"2.0","id":null,"method":"initialize"}"#.as_slice(),
            br#"{"jsonrpc":"2.0","method":"session/cancel"}"#.as_slice(),
        ] {
            assert!(
                matches!(parse_stdin_line(good), StdinItem::Frame(_)),
                "expected valid frame for {}",
                String::from_utf8_lossy(good)
            );
        }
    }

    #[test]
    fn correlate_completion_buffers_until_ack_and_requires_receipt_for_untagged_completions() {
        let mut active = ActivePrompt {
            turn_seq: 1,
            rpc_id: json!(3),
            submission_id: "sub-editor-1".into(),
            text: "hi".into(),
            admission_id: None,
            execution_generation: None,
            admission_started: false,
            cancel_requested: false,
            cancel_sent: false,
            submit_state: SubmitState::InFlight,
            submit_generation: 0,
            resubmit_attempts: 0,
            saw_gap: false,
            saw_untagged_completion: false,
            receipt_in_flight: false,
            recheck_receipt_after: false,
            streamed_text: String::new(),
            delivered_any_delta: false,
            buffered_completions: Vec::new(),
        };
        assert_eq!(
            correlate_completion(&active, Some("adm-other"), None),
            CompletionMatch::BufferUntilAck
        );
        assert_eq!(
            correlate_completion(&active, None, None),
            CompletionMatch::BufferUntilAck
        );
        assert_eq!(
            correlate_completion(&active, Some("adm-other"), Some("sub-other")),
            CompletionMatch::OtherTurn
        );
        assert_eq!(
            correlate_completion(&active, None, Some("sub-editor-1")),
            CompletionMatch::Matches
        );

        active.admission_id = Some("adm-editor".into());
        active.submit_state = SubmitState::Admitted;
        assert_eq!(
            correlate_completion(&active, Some("adm-other"), None),
            CompletionMatch::OtherTurn
        );
        assert_eq!(
            correlate_completion(&active, None, None),
            CompletionMatch::VerifyReceipt
        );
        assert_eq!(
            correlate_completion(&active, Some("adm-editor"), None),
            CompletionMatch::Matches
        );
    }

    #[test]
    fn classify_turn_completion_surfaces_error_and_unknown_as_errors() {
        assert_eq!(
            classify_turn_completion(Some("completed"), Some("complete"), None, None, None, false),
            TurnResolution::EndTurn
        );
        assert_eq!(
            classify_turn_completion(
                Some("cancelled"),
                Some("interrupted"),
                None,
                None,
                None,
                true
            ),
            TurnResolution::Cancelled
        );
        assert!(matches!(
            classify_turn_completion(Some("unknown"), Some("error"), None, None, None, false),
            TurnResolution::Error(_)
        ));
        assert!(matches!(
            classify_turn_completion(None, Some("error"), None, Some("provider failed"), None, false),
            TurnResolution::Error(msg) if msg.contains("provider failed")
        ));
        assert!(matches!(
            classify_turn_completion(Some("unknown"), Some("complete"), None, None, None, false),
            TurnResolution::Error(msg) if msg.contains("unknown")
        ));
        assert!(matches!(
            classify_turn_completion(
                Some("completed"),
                None,
                Some(&json!({"completed": false, "failed": true, "error": "tool crashed"})),
                None,
                None,
                false,
            ),
            TurnResolution::Error(msg) if msg.contains("tool crashed")
        ));
    }

    #[test]
    fn missing_recovered_text_delivers_only_missing_suffix_or_errors_when_unreconstructable() {
        assert_eq!(
            missing_recovered_text("", false, Some("5555"), true),
            Ok(Some("5555"))
        );
        assert_eq!(
            missing_recovered_text("Hello ", true, Some("Hello world"), true),
            Ok(Some("world"))
        );
        assert_eq!(
            missing_recovered_text("5555", true, Some("5555"), true),
            Ok(None)
        );
        assert!(missing_recovered_text("", false, None, true).is_err());
        assert!(missing_recovered_text("diverged", true, Some("other"), true).is_err());
        assert_eq!(missing_recovered_text("", false, None, false), Ok(None));
    }
}
