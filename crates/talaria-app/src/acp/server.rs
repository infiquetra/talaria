//! Agent Client Protocol (ACP) stdio server bridging an editor to Hermes.
//!
//! Standard output carries only newline-delimited JSON-RPC 2.0 frames.
//! All prompts execute on Hermes; no local processes or filesystem accesses are
//! performed on behalf of the editor, and no ACP `fs/*` or `terminal/*` powers
//! are advertised or requested.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::time::Duration;

use flight_recorder::{Event as FlightEvent, FlightRedactor, Severity};
use hermes_client::liveness::{LinkEvent, LinkState};
use hermes_client::rpc::{CallError, CallOptions};
use hermes_client::{Client, Inbound, Responder};
use hermes_contract::schemas::ClarifyRequestParams;
use hermes_contract::server_requests::ServerRequest as ContractRequest;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::connection::OpenConnection;
use crate::launch::{NewSession, SESSION_SOURCE, SessionRequest, new_launch_id, new_request_id};
use crate::sessions::{OpenError, OpenedSession, SessionService, submission_id};

/// Maximum accepted inbound ACP JSON-RPC line length (4 MiB).
pub const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// Default permission timeout when Hermes omits `timeout_s`.
const DEFAULT_PERMISSION_TIMEOUT: Duration = Duration::from_secs(290);

/// Bound for denying open permissions or detaching sessions during shutdown.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

/// Bound on remembered settled server-request ids so late editor replies stay silent.
const MAX_SETTLED_IDS: usize = 256;

const JSONRPC_PARSE_ERROR: i64 = -32700;
const JSONRPC_INVALID_REQUEST: i64 = -32600;
const JSONRPC_METHOD_NOT_FOUND: i64 = -32601;
const JSONRPC_INVALID_PARAMS: i64 = -32602;
const JSONRPC_INTERNAL_ERROR: i64 = -32603;
const JSONRPC_SERVER_ERROR: i64 = -32000;

/// Options controlling the ACP stdio bridge.
#[derive(Debug, Clone, Default)]
pub struct ServeOptions {
    /// Optional Hermes session identifier to attach on the first `session/new`.
    pub default_session: Option<String>,
    /// Active Flight Recorder identifier stamped into `_meta.flight_id`.
    pub flight_id: Option<String>,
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
}

struct ActivePrompt {
    turn_seq: u64,
    rpc_id: Value,
    admission_id: Option<String>,
    execution_generation: Option<i64>,
    cancel_requested: bool,
}

struct PendingPermission {
    rpc_id: Value,
    session_id: String,
    prompt_id: String,
    execution_generation: i64,
    valid_choices: Vec<String>,
    deadline: Instant,
}

struct PendingElicitation {
    rpc_id: Value,
    responder: Responder,
    qids: Vec<String>,
}

enum StdinItem {
    Frame(Value),
    ParseError,
    InvalidRequest,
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
    Recovered {
        session_id: String,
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
    output: W,
) -> ServeOutcome
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin,
{
    let (stdin_tx, stdin_rx) = mpsc::channel(64);
    tokio::spawn(read_stdin_loop(BufReader::new(input), stdin_tx));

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
        caps: ClientCapabilities::default(),
        sessions: HashMap::new(),
        pending_permissions: Vec::new(),
        pending_elicitations: Vec::new(),
        settled_rpc_ids: VecDeque::new(),
        settled_rpc_set: HashSet::new(),
        next_server_rpc_id: 1,
        next_submission: 0,
        next_turn_seq: 0,
        jobs: JoinSet::new(),
        output,
    };

    let outcome = bridge.run(stdin_rx).await;
    bridge.shutdown().await;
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

fn parse_stdin_line(line: &[u8]) -> StdinItem {
    let trimmed = trim_cr(line);
    match serde_json::from_slice::<Value>(trimmed) {
        Ok(value) if value.is_object() => {
            if value.get("jsonrpc").and_then(Value::as_str) == Some("2.0") {
                StdinItem::Frame(value)
            } else {
                StdinItem::InvalidRequest
            }
        }
        Ok(_) => StdinItem::InvalidRequest,
        Err(_) => StdinItem::ParseError,
    }
}

fn trim_cr(bytes: &[u8]) -> &[u8] {
    bytes.strip_suffix(b"\r").unwrap_or(bytes)
}

struct Bridge<W: AsyncWrite + Unpin> {
    connection: OpenConnection,
    client: Client,
    service: SessionService,
    launch_id: String,
    flight_id: Option<String>,
    default_session: Option<String>,
    caps: ClientCapabilities,
    sessions: HashMap<String, BridgedSession>,
    pending_permissions: Vec<PendingPermission>,
    pending_elicitations: Vec<PendingElicitation>,
    settled_rpc_ids: VecDeque<String>,
    settled_rpc_set: HashSet<String>,
    next_server_rpc_id: u64,
    next_submission: u64,
    next_turn_seq: u64,
    jobs: JoinSet<JobReply>,
    output: W,
}

impl<W: AsyncWrite + Unpin> Bridge<W> {
    async fn run(&mut self, mut stdin_rx: mpsc::Receiver<StdinItem>) -> ServeOutcome {
        loop {
            let next_deadline = self
                .pending_permissions
                .iter()
                .map(|pending| pending.deadline)
                .min();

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
                () = wait_deadline(next_deadline) => {
                    self.expire_permissions().await;
                }
            }
        }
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
        for perm in now_pending {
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
        let _ = self.output.flush().await;
    }

    async fn write_frame(&mut self, frame: &Value) -> std::io::Result<()> {
        let mut bytes = serde_json::to_vec(frame)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        bytes.push(b'\n');
        self.output.write_all(&bytes).await?;
        self.output.flush().await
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
        self.write_frame(&json!({
            "jsonrpc": "2.0",
            "id": id,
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
            StdinItem::InvalidRequest => {
                self.send_error(
                    Value::Null,
                    JSONRPC_INVALID_REQUEST,
                    "Invalid Request: expected a JSON-RPC 2.0 object.",
                )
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
                if self.default_session.as_deref() == Some(session_id.as_str()) {
                    self.default_session = None;
                }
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
                session.active_prompt = Some(ActivePrompt {
                    turn_seq,
                    rpc_id: id,
                    admission_id: None,
                    execution_generation: Some(session.opened.execution_generation),
                    cancel_requested: false,
                });
                let client = self.client.clone();
                let target = session_id.clone();
                self.jobs.spawn(async move {
                    let result = client
                        .call_raw("prompt.submit", wire_params, CallOptions::default())
                        .await;
                    JobReply::PromptSubmitted {
                        session_id: target,
                        turn_seq,
                        result,
                    }
                });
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

    fn request_cancel(&mut self, session_id: &str) {
        let Some(session) = self.sessions.get_mut(session_id) else {
            return;
        };
        let Some(active) = session.active_prompt.as_mut() else {
            return;
        };
        active.cancel_requested = true;
        let execution_generation = active
            .execution_generation
            .unwrap_or(session.opened.execution_generation);
        let admission_id = active.admission_id.clone();
        self.spawn_cancel_call(session_id.to_owned(), execution_generation, admission_id);
    }

    fn spawn_cancel_call(
        &mut self,
        session_id: String,
        execution_generation: i64,
        admission_id: Option<String>,
    ) {
        let client = self.client.clone();
        self.jobs.spawn(async move {
            let interrupt_params = json!({
                "session_id": session_id,
                "execution_generation": execution_generation,
            });
            let interrupt = client
                .call_raw(
                    "session.interrupt",
                    interrupt_params,
                    CallOptions::default(),
                )
                .await;
            if interrupt.is_err()
                && let Some(admission_id) = admission_id
            {
                let _ = client
                    .call_raw(
                        "prompt.cancel",
                        json!({
                            "session_id": session_id,
                            "admission_id": admission_id,
                        }),
                        CallOptions::default(),
                    )
                    .await;
            }
            JobReply::Ignored
        });
    }

    async fn handle_editor_response(&mut self, id: Value, frame: Value) {
        if let Some(pos) = self
            .pending_permissions
            .iter()
            .position(|pending| pending.rpc_id == id)
        {
            let pending = self.pending_permissions.remove(pos);
            let choice = permission_choice_from_reply(&frame, &pending.valid_choices).to_owned();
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
            return;
        }

        if let Some(pos) = self
            .pending_elicitations
            .iter()
            .position(|pending| pending.rpc_id == id)
        {
            let pending = self.pending_elicitations.remove(pos);
            let reply = clarification_from_reply(&frame, &pending.qids);
            self.jobs.spawn(async move {
                let _ = pending.responder.respond(&reply).await;
                JobReply::Ignored
            });
            return;
        }

        // Late responses to permissions settled by another viewer or timed out are ignored cleanly.
        let _ = self.settled_rpc_set.contains(&id.to_string());
    }

    async fn expire_permissions(&mut self) {
        let now = Instant::now();
        let mut expired = Vec::new();
        let mut remaining = Vec::with_capacity(self.pending_permissions.len());
        for pending in self.pending_permissions.drain(..) {
            if pending.deadline <= now {
                expired.push(pending);
            } else {
                remaining.push(pending);
            }
        }
        self.pending_permissions = remaining;
        for perm in expired {
            self.remember_settled_rpc_id(&perm.rpc_id);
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

    async fn handle_job_reply(&mut self, reply: JobReply) -> std::io::Result<()> {
        match reply {
            JobReply::SessionOpened { rpc_id, result } => match result {
                Ok(opened) => {
                    let sid = opened.session_id.clone();
                    let cursor = opened.cursor.clone();
                    if let Some(existing) = self.sessions.get_mut(&sid) {
                        existing.opened = opened;
                    } else {
                        self.sessions.insert(
                            sid.clone(),
                            BridgedSession {
                                opened,
                                active_prompt: None,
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
            },
            JobReply::PromptSubmitted {
                session_id,
                turn_seq,
                result,
            } => {
                let Some(session) = self.sessions.get_mut(&session_id) else {
                    return Ok(());
                };
                let matches_turn = session
                    .active_prompt
                    .as_ref()
                    .is_some_and(|active| active.turn_seq == turn_seq);
                if !matches_turn {
                    return Ok(());
                }
                match result {
                    Ok(value) => {
                        let mut send_cancel = None;
                        if let Some(active) = session.active_prompt.as_mut() {
                            active.admission_id = value
                                .get("admission_id")
                                .and_then(Value::as_str)
                                .map(str::to_owned);
                            if let Some(generation) =
                                value.get("execution_generation").and_then(Value::as_i64)
                            {
                                active.execution_generation = Some(generation);
                                session.opened.execution_generation = generation;
                            }
                            if active.cancel_requested {
                                send_cancel = Some((
                                    active
                                        .execution_generation
                                        .unwrap_or(session.opened.execution_generation),
                                    active.admission_id.clone(),
                                ));
                            }
                        }
                        if let Some((generation, admission_id)) = send_cancel {
                            self.spawn_cancel_call(session_id, generation, admission_id);
                        }
                        Ok(())
                    }
                    Err(error) => {
                        let Some(active) = session.active_prompt.take() else {
                            return Ok(());
                        };
                        let message = format!("Hermes rejected prompt.submit: {error}");
                        self.send_error(active.rpc_id, JSONRPC_SERVER_ERROR, &message)
                            .await
                    }
                }
            }
            JobReply::Recovered { session_id, result } => match result {
                Ok(opened) => {
                    if let Some(session) = self.sessions.get_mut(&session_id) {
                        let cursor = opened.cursor.clone();
                        session.opened = opened;
                        self.connection.link.resync(&session_id, cursor);
                    }
                    Ok(())
                }
                Err(error) => {
                    let pending = self
                        .sessions
                        .get_mut(&session_id)
                        .and_then(|session| session.active_prompt.take());
                    if let Some(active) = pending {
                        let message = open_error_message(&error);
                        self.send_error(active.rpc_id, JSONRPC_SERVER_ERROR, &message)
                            .await?;
                    }
                    Ok(())
                }
            },
            JobReply::Ignored => Ok(()),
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
                if let Some(session) = self.sessions.get_mut(&session_id) {
                    session.opened.subscription_id = subscription_id;
                }
                Ok(())
            }
            LinkEvent::Gap(gap) => {
                if self.sessions.contains_key(&gap.session_id) {
                    let session_id = gap.session_id.clone();
                    let service = self.service.clone();
                    self.jobs.spawn(async move {
                        let result = service.recover(gap).await;
                        JobReply::Recovered { session_id, result }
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
                self.pending_permissions.retain(|pending| {
                    let matched = pending.prompt_id == prompt_id
                        && session_id.is_none_or(|sid| sid == pending.session_id);
                    if matched {
                        settled_ids.push(pending.rpc_id.clone());
                    }
                    !matched
                });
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

        if let Some(generation) = raw
            .get("execution_generation")
            .and_then(Value::as_i64)
            .or_else(|| payload.get("execution_generation").and_then(Value::as_i64))
            && let Some(session) = self.sessions.get_mut(session_id)
        {
            session.opened.execution_generation = generation;
            if let Some(active) = session.active_prompt.as_mut() {
                active.execution_generation = Some(generation);
            }
        }

        match kind {
            "message.delta" => {
                if let Some(text) = payload
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty())
                {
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
            "message.complete" => {
                let event_admission = payload
                    .get("admission_id")
                    .and_then(Value::as_str)
                    .or_else(|| raw.get("admission_id").and_then(Value::as_str));
                let completed = {
                    let Some(session) = self.sessions.get_mut(session_id) else {
                        return Ok(());
                    };
                    let should_complete = match (&session.active_prompt, event_admission) {
                        (Some(active), Some(ev_adm)) => active
                            .admission_id
                            .as_deref()
                            .is_none_or(|known| known == ev_adm),
                        (Some(_), None) => true,
                        (None, _) => false,
                    };
                    if should_complete {
                        session.active_prompt.take()
                    } else {
                        None
                    }
                };
                if let Some(active) = completed {
                    let outcome = payload.get("outcome").and_then(Value::as_str);
                    let status = payload.get("status").and_then(Value::as_str);
                    let stop_reason = if outcome == Some("cancelled")
                        || status == Some("interrupted")
                        || (active.cancel_requested && outcome != Some("completed"))
                    {
                        "cancelled"
                    } else {
                        "end_turn"
                    };
                    let meta = self.metadata(session_id);
                    self.send_result(
                        active.rpc_id,
                        json!({
                            "stopReason": stop_reason,
                            "_meta": meta,
                        }),
                    )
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

        let rpc_id = self.alloc_server_rpc_id();
        self.pending_permissions.push(PendingPermission {
            rpc_id: rpc_id.clone(),
            session_id: session_id.to_owned(),
            prompt_id,
            execution_generation,
            valid_choices,
            deadline: Instant::now() + timeout,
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

        let (schema, qids, message) = build_elicitation_schema(&params);
        let rpc_id = self.alloc_server_rpc_id();
        self.pending_elicitations.push(PendingElicitation {
            rpc_id: rpc_id.clone(),
            responder,
            qids,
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
    let mut meta = Map::new();
    meta.insert(
        "hermes_session_id".into(),
        Value::String(hermes_session_id.to_owned()),
    );
    if let Some(flight_id) = flight_id.filter(|id| !id.is_empty()) {
        meta.insert("flight_id".into(), Value::String(flight_id.to_owned()));
    }
    Value::Object(meta)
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

fn build_elicitation_schema(params: &ClarifyRequestParams) -> (Value, Vec<String>, String) {
    let mut properties = Map::new();
    let mut required = Vec::new();
    let mut qids = Vec::new();
    let mut prompts = Vec::new();
    for question in &params.questions {
        let mut field = Map::new();
        field.insert("type".into(), Value::String("string".into()));
        field.insert("title".into(), Value::String(question.question.clone()));
        field.insert(
            "description".into(),
            Value::String(question.question.clone()),
        );
        if let Some(choices) = &question.choices
            && !choices.is_empty()
        {
            field.insert("enum".into(), json!(choices));
        }
        properties.insert(question.qid.clone(), Value::Object(field));
        required.push(Value::String(question.qid.clone()));
        qids.push(question.qid.clone());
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
    (schema, qids, message)
}

fn clarification_from_reply(frame: &Value, qids: &[String]) -> Value {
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
    for qid in qids {
        if let Some(value) = content.get(qid) {
            let mapped = match value {
                Value::String(text) => Value::String(text.clone()),
                Value::Null => Value::Null,
                other => Value::String(other.to_string()),
            };
            answers.insert(qid.clone(), mapped);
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
        ContractRequest::Unknown(_) => "unknown",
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
    fn bridge_meta_carries_only_session_and_flight_ids() {
        let full = bridge_meta("sess-1", Some("0123456789abcdef0123456789abcdef"));
        let object = full.as_object().expect("meta object");
        assert_eq!(object.len(), 2);
        assert_eq!(object["hermes_session_id"], "sess-1");
        assert_eq!(object["flight_id"], "0123456789abcdef0123456789abcdef");

        let without_flight = bridge_meta("sess-1", None);
        assert_eq!(without_flight, json!({"hermes_session_id": "sess-1"}));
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
    fn permission_reply_defaults_to_deny_on_error_cancel_or_unknown() {
        let valid = vec!["once".into(), "always".into(), "deny".into()];
        assert_eq!(
            permission_choice_from_reply(
                &json!({"result": {"outcome": {"outcome": "selected", "optionId": "once"}}}),
                &valid
            ),
            "once"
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
    fn clarification_reply_maps_accept_and_cancels_decline_or_error() {
        let qids = vec!["label".into(), "count".into()];
        let accepted = clarification_from_reply(
            &json!({"result": {"action": "accept", "content": {"label": "rc1", "count": 3}}}),
            &qids,
        );
        assert_eq!(
            accepted,
            json!({"answers": {"label": "rc1", "count": "3"}, "outcome": "submitted"})
        );
        assert_eq!(
            clarification_from_reply(&json!({"result": {"action": "decline"}}), &qids),
            json!({"outcome": "cancelled"})
        );
        assert_eq!(
            clarification_from_reply(
                &json!({"error": {"code": -32603, "message": "boom"}}),
                &qids
            ),
            json!({"outcome": "cancelled"})
        );
    }

    #[test]
    fn extract_prompt_text_and_parse_stdin_line_handle_valid_and_invalid_inputs() {
        let prompt = json!({
            "prompt": [
                {"type": "text", "text": "first"},
                "second",
                {"type": "image", "data": "ignored"}
            ]
        });
        assert_eq!(
            extract_prompt_text(&prompt).as_deref(),
            Some("first\nsecond")
        );
        assert!(extract_prompt_text(&json!({})).is_none());

        assert!(matches!(
            parse_stdin_line(b"{bad json}"),
            StdinItem::ParseError
        ));
        assert!(matches!(parse_stdin_line(b"[]"), StdinItem::InvalidRequest));
        assert!(matches!(
            parse_stdin_line(br#"{"id":1,"method":"initialize"}"#),
            StdinItem::InvalidRequest
        ));
        assert!(matches!(
            parse_stdin_line(br#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#),
            StdinItem::Frame(_)
        ));
    }
}
