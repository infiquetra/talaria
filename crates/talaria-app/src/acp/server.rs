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
use hermes_client::replay::Cursor;
use hermes_client::rpc::{CallError, CallOptions};
use hermes_client::{Client, Inbound, InboundEvent, Responder};
use hermes_contract::schemas::ClarifyRequestParams;
use hermes_contract::server_requests::ServerRequest as ContractRequest;
use serde_json::{Map, Value, json};
use talaria_core::session::prompts::{all_or_none, listed_jobs, named_jobs};
use talaria_core::session::{ApprovalContext, ListedJob, PromptCell, PromptKind};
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

/// The time limit here for what waited before the editor came: none that matters.
const HERMES_DECIDES: Duration = Duration::from_secs(365 * 24 * 60 * 60);

/// Bound on remembered approvals and questions, so loading a session never asks one again.
const MAX_ASKED: usize = 256;

/// A receipt can settle a turn before the same admission's events arrive in replay.
const MAX_SETTLED_ADMISSIONS: usize = 64;

/// Bound on buffered completion events while awaiting a `prompt.submit` acknowledgement.
const MAX_BUFFERED_COMPLETIONS: usize = 16;

/// Larger early answers are read from the receipt once the admission is known.
const MAX_BUFFERED_ANSWER_BYTES: usize = 16 * 1024;

/// Bound on distinct pre-ack admissions tracked in `pre_ack_text`.
const MAX_PRE_ACK_TEXT: usize = 16;

/// Maximum sends for `prompt.submit` (initial send plus two idempotent retries).
const MAX_SUBMIT_SENDS: u8 = 3;

/// Maximum sends for `prompt.receipt` (initial send plus two retries after unknown outcomes).
const MAX_RECEIPT_SENDS: u8 = 3;

/// Maximum sends for `prompt.cancel` per cancel cycle (initial send plus two retries after unknown outcomes).
const MAX_CANCEL_SENDS: u8 = 3;

/// Maximum snapshot recovery attempts per gap episode before entering `SessionSync::Stalled`.
const MAX_RECOVERY_ATTEMPTS: u8 = 2;

/// Delay before retrying a failed snapshot recovery while the link is up.
const DEFAULT_RECOVERY_RETRY_DELAY: Duration = Duration::from_millis(50);

/// Default delay before retrying an idempotent `prompt.submit` after an acknowledgement timeout
/// on a healthy socket.
const DEFAULT_SUBMIT_RECONCILE_DELAY: Duration = Duration::from_secs(1);

/// Default deadline for an active turn on a detached session to reattach before failing.
const DEFAULT_REATTACH_DEADLINE: Duration = Duration::from_secs(60);

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

/// Maximum queued outbound stdout bytes before treating a wedged editor pipe as closed.
const MAX_PENDING_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

/// Bound on the events kept for sessions that are still being opened.
const MAX_EARLY_BYTES: usize = 4 * 1024 * 1024;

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
    /// Maximum time an active turn waits for its session to reattach before failing.
    pub reattach_deadline: Duration,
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
            reattach_deadline: DEFAULT_REATTACH_DEADLINE,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    Idle,
    Owed { retry_at: Option<Instant> },
    InFlight { sent_on: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Obligation {
    state: Pending,
    sends: u8,
}

impl Obligation {
    const fn idle() -> Self {
        Self {
            state: Pending::Idle,
            sends: 0,
        }
    }

    const fn owed(retry_at: Option<Instant>) -> Self {
        Self {
            state: Pending::Owed { retry_at },
            sends: 0,
        }
    }

    fn is_in_flight(self) -> bool {
        matches!(self.state, Pending::InFlight { .. })
    }

    fn due_at(self, now: Instant) -> bool {
        matches!(self.state, Pending::Owed { retry_at } if retry_at.is_none_or(|at| at <= now))
    }

    fn retry_at(self) -> Option<Instant> {
        match self.state {
            Pending::Owed { retry_at } => retry_at,
            Pending::Idle | Pending::InFlight { .. } => None,
        }
    }

    fn matches_in_flight(self, sent_on: u64, send: u8) -> bool {
        self.state == Pending::InFlight { sent_on } && self.sends == send
    }

    fn rearm_stale_in_flight(&mut self, current_generation: u64) {
        if let Pending::InFlight { sent_on } = self.state
            && sent_on < current_generation
        {
            self.state = Pending::Owed { retry_at: None };
        }
    }
}

/// Constant-space ledger of UTF-8 text already forwarded to the editor for one turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TextLedger {
    bytes: u64,
    fnv: u64,
    exact: bool,
}

impl Default for TextLedger {
    fn default() -> Self {
        Self::new()
    }
}

impl TextLedger {
    const fn new() -> Self {
        Self {
            bytes: 0,
            fnv: FNV_OFFSET_BASIS,
            exact: true,
        }
    }

    fn record(&mut self, chunk: &str) {
        if !self.exact {
            return;
        }
        let Some(next_bytes) = self.bytes.checked_add(chunk.len() as u64) else {
            self.exact = false;
            return;
        };
        let mut hash = self.fnv;
        for &byte in chunk.as_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
        self.bytes = next_bytes;
        self.fnv = hash;
    }

    fn mark_inexact(&mut self) {
        self.exact = false;
    }

    fn reconcile<'a>(
        &self,
        final_response: Option<&'a str>,
        require_answer: bool,
    ) -> Result<Option<&'a str>, &'static str> {
        const UNRECONSTRUCTABLE: &str = "Replay gap occurred while prompt was active; missing output could not be reconstructed cleanly.";
        const MISSING_ANSWER: &str = "Replay gap occurred while prompt was active; turn receipt did not include the final answer.";

        if !self.exact {
            return if require_answer {
                Err(UNRECONSTRUCTABLE)
            } else {
                Ok(None)
            };
        }
        match final_response {
            Some(full) => {
                if self.bytes == 0 {
                    return Ok((!full.is_empty()).then_some(full));
                }
                let Ok(prefix_len) = usize::try_from(self.bytes) else {
                    return if require_answer {
                        Err(UNRECONSTRUCTABLE)
                    } else {
                        Ok(None)
                    };
                };
                if full.len() < prefix_len || !full.is_char_boundary(prefix_len) {
                    return if require_answer {
                        Err(UNRECONSTRUCTABLE)
                    } else {
                        Ok(None)
                    };
                }
                if fnv1a_64(&full.as_bytes()[..prefix_len]) == self.fnv {
                    let suffix = &full[prefix_len..];
                    Ok((!suffix.is_empty()).then_some(suffix))
                } else if require_answer {
                    Err(UNRECONSTRUCTABLE)
                } else {
                    Ok(None)
                }
            }
            None => {
                if require_answer {
                    Err(MISSING_ANSWER)
                } else {
                    Ok(None)
                }
            }
        }
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

#[derive(Debug, Clone)]
enum SessionSync {
    Live,
    Recovering {
        gap: hermes_client::replay::ReplayGap,
        attempts: u8,
    },
    RetryAt {
        gap: hermes_client::replay::ReplayGap,
        attempts: u8,
        at: Instant,
    },
    Stalled {
        gap: hermes_client::replay::ReplayGap,
    },
}

struct BridgedSession {
    opened: OpenedSession,
    active_prompt: Option<ActivePrompt>,
    settled_admissions: VecDeque<String>,
    /// Link generation on which this session is currently attached via create/resume/reattach.
    attached_on: Option<u64>,
    /// Session-owned snapshot recovery state for replay gaps.
    sync: SessionSync,
    /// Deadline for a detached session with an active prompt to reattach before failing.
    attach_deadline: Option<Instant>,
    /// Monotonic counter incremented whenever a snapshot recovery or session attach supersedes older jobs.
    recovery_generation: u64,
}

impl BridgedSession {
    fn finish_recovery(&mut self) {
        if !matches!(self.sync, SessionSync::Live)
            && let Some(active) = self.active_prompt.as_mut()
            && active.text_gap
            && active.admission_id.is_some()
        {
            active.arm_receipt();
        }
        self.sync = SessionSync::Live;
    }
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
    final_text: Option<String>,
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
    submit: Obligation,
    receipt: Obligation,
    recheck: bool,
    cancel: Obligation,
    rearm_cancel: bool,
    text_gap: bool,
    saw_untagged_completion: bool,
    delivered: TextLedger,
    pre_ack_text: Vec<(String, TextLedger)>,
    pre_ack_ambiguous: bool,
    completions_overflowed: bool,
    buffered_completions: Vec<BufferedCompletion>,
}

impl ActivePrompt {
    fn record_pre_ack_chunk(&mut self, event_admission: Option<&str>, text: &str) {
        let Some(adm) = event_admission else {
            self.pre_ack_ambiguous = true;
            return;
        };
        if let Some((_, ledger)) = self.pre_ack_text.iter_mut().find(|(id, _)| id == adm) {
            ledger.record(text);
        } else if self.pre_ack_text.len() < MAX_PRE_ACK_TEXT {
            let mut ledger = TextLedger::new();
            ledger.record(text);
            self.pre_ack_text.push((adm.to_owned(), ledger));
        } else {
            self.pre_ack_ambiguous = true;
        }
    }

    fn adopt_admission(&mut self, admission_id: String) {
        if self.admission_id.is_some() {
            return;
        }
        if let Some(pos) = self
            .pre_ack_text
            .iter()
            .position(|(id, _)| id == &admission_id)
        {
            let (_, ledger) = self.pre_ack_text.swap_remove(pos);
            if self.pre_ack_ambiguous {
                self.delivered.mark_inexact();
            } else {
                self.delivered = ledger;
            }
        } else if self.pre_ack_ambiguous {
            self.delivered.mark_inexact();
        }
        self.pre_ack_text.clear();
        self.pre_ack_ambiguous = false;
        self.admission_id = Some(admission_id);
    }

    fn arm_receipt(&mut self) {
        match self.receipt.state {
            Pending::InFlight { .. } => {
                self.recheck = true;
            }
            Pending::Owed { .. } => {
                self.receipt.state = Pending::Owed { retry_at: None };
            }
            Pending::Idle => {
                self.receipt = Obligation::owed(None);
            }
        }
    }

    fn arm_cancel(&mut self) {
        self.cancel_requested = true;
        if self.cancel.is_in_flight() {
            self.rearm_cancel = true;
        } else {
            self.cancel = Obligation::owed(None);
            self.rearm_cancel = false;
        }
    }

    fn rearm_stale_in_flight(&mut self, current_generation: u64) {
        self.submit.rearm_stale_in_flight(current_generation);
        self.receipt.rearm_stale_in_flight(current_generation);
        self.cancel.rearm_stale_in_flight(current_generation);
    }
}

struct PendingPermission {
    rpc_id: Value,
    session_id: String,
    prompt_id: String,
    execution_generation: i64,
    valid_choices: Vec<String>,
    /// The jobs of a schedule card that asks about several. An allow has to name them.
    jobs: Vec<ListedJob>,
    deadline: Instant,
    settled: Arc<AtomicBool>,
    cancel_timer: Option<oneshot::Sender<()>>,
    /// It waited before this editor opened the session. Hermes ends it, or another viewer
    /// answers it; the editor going away must not.
    waiting_before: bool,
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
    /// It waited before this editor opened the session. Hermes ends it, or another viewer
    /// answers it; the editor going away must not.
    waiting_before: bool,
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
        opened_on: Option<u64>,
        result: Result<OpenedSession, OpenError>,
    },
    PromptSubmitted {
        session_id: String,
        turn_seq: u64,
        sent_on: u64,
        send: u8,
        result: Result<Value, CallError>,
    },
    PromptReceipt {
        session_id: String,
        turn_seq: u64,
        sent_on: u64,
        send: u8,
        result: Result<Value, CallError>,
    },
    PromptCancelled {
        session_id: String,
        turn_seq: u64,
        sent_on: u64,
        send: u8,
        result: Result<Value, CallError>,
    },
    Recovered {
        session_id: String,
        recovery_generation: u64,
        recovered_on: Option<u64>,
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
    let link_generation = client.generation().0;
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
        reattach_deadline: options.reattach_deadline.max(Duration::from_millis(1)),
        link_generation,
        link_up: true,
        pending_session_opens: 0,
        early: EarlyArrivals::default(),
        caps: ClientCapabilities::default(),
        sessions: HashMap::new(),
        pending_permissions: Vec::new(),
        pending_elicitations: Vec::new(),
        pending_clarify_events: Vec::new(),
        asked: VecDeque::new(),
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

/// What Hermes sent for sessions that are still being opened, in order.
///
/// The reply that opens a session and its events reach the main loop by different ways, so an
/// event can be here before the session is registered.
#[derive(Default)]
struct EarlyArrivals {
    items: VecDeque<EarlyArrival>,
    bytes: usize,
}

struct EarlyArrival {
    session_id: String,
    bytes: usize,
    item: Inbound,
}

impl EarlyArrivals {
    /// Keep an item. Past the bound the oldest event goes, one that asks or settles nothing
    /// first. The client bounds the server requests that are open.
    fn keep(&mut self, session_id: String, item: Inbound, limit: usize) {
        let bytes = match &item {
            Inbound::Event(event) => event.raw.to_string().len(),
            _ => 0,
        };
        self.bytes = self.bytes.saturating_add(bytes);
        self.items.push_back(EarlyArrival {
            session_id,
            bytes,
            item,
        });
        while self.bytes > limit {
            let event = |arrival: &EarlyArrival| matches!(arrival.item, Inbound::Event(_));
            let Some(oldest) = self
                .items
                .iter()
                .position(|arrival| event(arrival) && !is_about_a_question(&arrival.item))
                .or_else(|| self.items.iter().position(event))
            else {
                return;
            };
            if let Some(dropped) = self.items.remove(oldest) {
                self.bytes = self.bytes.saturating_sub(dropped.bytes);
            }
        }
    }

    /// Take what came for one session.
    fn take(&mut self, session_id: &str) -> Vec<Inbound> {
        let (taken, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.items)
            .into_iter()
            .partition(|arrival| arrival.session_id == session_id);
        self.items = rest.into();
        self.bytes = self.items.iter().map(|arrival| arrival.bytes).sum();
        taken.into_iter().map(|arrival| arrival.item).collect()
    }

    fn take_all(&mut self) -> Vec<Inbound> {
        self.bytes = 0;
        self.items.drain(..).map(|arrival| arrival.item).collect()
    }
}

fn event_kind(event: &InboundEvent) -> &str {
    event.raw.get("type").and_then(Value::as_str).unwrap_or("")
}

/// Whether an event asks the person something, or says that it needs no answer any more.
fn is_about_a_question(item: &Inbound) -> bool {
    match item {
        Inbound::Event(event) => {
            let kind = event_kind(event);
            kind.starts_with("approval.") || kind.starts_with("clarify.")
        }
        _ => false,
    }
}

/// The session an item is for, when it names one.
fn inbound_session(item: &Inbound) -> Option<String> {
    let named = match item {
        Inbound::Event(event) => event
            .frame
            .session_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .or_else(|| event.raw["payload"]["session_id"].as_str()),
        Inbound::ServerRequest(request) => request.session_id.as_deref(),
        _ => None,
    };
    named.filter(|id| !id.is_empty()).map(str::to_owned)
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
    reattach_deadline: Duration,
    link_generation: u64,
    link_up: bool,
    pending_session_opens: usize,
    early: EarlyArrivals,
    caps: ClientCapabilities,
    sessions: HashMap<String, BridgedSession>,
    pending_permissions: Vec<PendingPermission>,
    pending_elicitations: Vec<PendingElicitation>,
    pending_clarify_events: Vec<PendingClarifyEvent>,
    /// The session and id of the last approvals and questions this editor has been given.
    asked: VecDeque<(String, String)>,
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
                    if self.prune_expired_prompts().await.is_err() {
                        return ServeOutcome::OutputClosed;
                    }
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
        let attach_min = self
            .sessions
            .values()
            .filter_map(|session| session.attach_deadline)
            .min();
        let recovery_min = if self.link_up {
            self.sessions
                .values()
                .filter_map(|session| match session.sync {
                    SessionSync::RetryAt { at, .. } => Some(at),
                    SessionSync::Live
                    | SessionSync::Recovering { .. }
                    | SessionSync::Stalled { .. } => None,
                })
                .min()
        } else {
            None
        };
        let obligation_min = if self.link_up {
            self.sessions
                .values()
                .filter(|session| session.attached_on == Some(self.link_generation))
                .filter_map(|session| {
                    let active = session.active_prompt.as_ref()?;
                    let submit_at = active.submit.retry_at();
                    let (receipt_at, cancel_at) = if active.admission_id.is_some() {
                        (active.receipt.retry_at(), active.cancel.retry_at())
                    } else {
                        (None, None)
                    };
                    [submit_at, receipt_at, cancel_at]
                        .into_iter()
                        .flatten()
                        .min()
                })
                .min()
        } else {
            None
        };
        [
            perm_min,
            clarify_min,
            attach_min,
            recovery_min,
            obligation_min,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    async fn fail_active_prompts(&mut self, reason: &str) -> std::io::Result<()> {
        let mut active_ids = Vec::new();
        for session in self.sessions.values_mut() {
            session.attach_deadline = None;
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
            if !perm.waiting_before
                && perm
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
                        None,
                    )
                    .await;
                });
            }
        }
        let open_clarify_events = std::mem::take(&mut self.pending_clarify_events);
        for mut pending in open_clarify_events {
            let _ = pending.cancel_timer.take();
            if !pending.waiting_before
                && pending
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
                        cwd: Some(cwd),
                        model: None,
                        provider: None,
                        reasoning: None,
                    })
                };
                self.pending_session_opens = self.pending_session_opens.saturating_add(1);
                let service = self.service.clone();
                let client = self.client.clone();
                self.jobs.spawn(async move {
                    let gen_before = client.generation().0;
                    let result = service.open_planned(request).await;
                    let gen_after = client.generation().0;
                    let opened_on = (gen_before == gen_after).then_some(gen_after);
                    JobReply::SessionOpened {
                        rpc_id: id,
                        opened_on,
                        result,
                    }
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
                let client = self.client.clone();
                self.jobs.spawn(async move {
                    let gen_before = client.generation().0;
                    let result = service
                        .open_planned(SessionRequest::ById { session_id })
                        .await;
                    let gen_after = client.generation().0;
                    let opened_on = (gen_before == gen_after).then_some(gen_after);
                    JobReply::SessionOpened {
                        rpc_id: id,
                        opened_on,
                        result,
                    }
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
                let restart_gap = {
                    let Some(session) = self.sessions.get(&session_id) else {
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
                    match &session.sync {
                        SessionSync::Stalled { gap } => Some(gap.clone()),
                        SessionSync::Live
                        | SessionSync::Recovering { .. }
                        | SessionSync::RetryAt { .. } => None,
                    }
                };
                self.next_submission = self.next_submission.saturating_add(1);
                self.next_turn_seq = self.next_turn_seq.saturating_add(1);
                let turn_seq = self.next_turn_seq;
                let sub_id = submission_id(&self.launch_id, self.next_submission);
                if let Err(reason) = build_prompt_submit_wire(&session_id, &text, &sub_id) {
                    return self.send_error(id, JSONRPC_INTERNAL_ERROR, &reason).await;
                }
                if let Some(session) = self.sessions.get_mut(&session_id) {
                    session.active_prompt = Some(ActivePrompt {
                        turn_seq,
                        rpc_id: id,
                        submission_id: sub_id,
                        text,
                        admission_id: None,
                        execution_generation: None,
                        admission_started: false,
                        cancel_requested: false,
                        submit: Obligation::owed(None),
                        receipt: Obligation::idle(),
                        recheck: false,
                        cancel: Obligation::idle(),
                        rearm_cancel: false,
                        text_gap: false,
                        saw_untagged_completion: false,
                        delivered: TextLedger::new(),
                        pre_ack_text: Vec::new(),
                        pre_ack_ambiguous: false,
                        completions_overflowed: false,
                        buffered_completions: Vec::new(),
                    });
                }
                if let Some(gap) = restart_gap {
                    self.start_recovery(&session_id, gap, 1);
                }
                self.drive_turn(&session_id).await
            }
            "session/cancel" => {
                if let Some(session_id) = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                {
                    if let Some(session) = self.sessions.get_mut(&session_id)
                        && let Some(active) = session.active_prompt.as_mut()
                    {
                        active.arm_cancel();
                    }
                    self.drive_turn(&session_id).await?;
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

    fn mark_generation_lost(&mut self, lost_gen: u64) {
        if lost_gen != self.link_generation {
            return;
        }
        self.link_up = false;
        let now = Instant::now();
        for session in self.sessions.values_mut() {
            if session.attached_on.is_some_and(|g| g <= lost_gen) {
                session.attached_on = None;
            }
            ensure_attach_deadline(
                session,
                false,
                self.link_generation,
                self.reattach_deadline,
                now,
            );
        }
    }

    fn start_recovery(
        &mut self,
        session_id: &str,
        gap: hermes_client::replay::ReplayGap,
        attempt: u8,
    ) {
        let Some(session) = self.sessions.get_mut(session_id) else {
            return;
        };
        if !self.link_up {
            session.sync = SessionSync::RetryAt {
                gap,
                attempts: attempt.saturating_sub(1),
                at: Instant::now(),
            };
            return;
        }
        session.recovery_generation = session.recovery_generation.saturating_add(1);
        let recovery_generation = session.recovery_generation;
        session.sync = SessionSync::Recovering {
            gap: gap.clone(),
            attempts: attempt,
        };
        let sid = session_id.to_owned();
        let service = self.service.clone();
        let client = self.client.clone();
        let started_on = self.link_generation;
        self.jobs.spawn(async move {
            let result = service.recover(gap).await;
            let gen_after = client.generation().0;
            let recovered_on = (gen_after == started_on).then_some(started_on);
            JobReply::Recovered {
                session_id: sid,
                recovery_generation,
                recovered_on,
                result,
            }
        });
    }

    async fn drive_turn(&mut self, session_id: &str) -> std::io::Result<()> {
        let now = Instant::now();
        let link_up = self.link_up;
        let link_generation = self.link_generation;
        let reattach_deadline = self.reattach_deadline;
        let (plan, submit_wire) = {
            let Some(session) = self.sessions.get_mut(session_id) else {
                return Ok(());
            };
            ensure_attach_deadline(session, link_up, link_generation, reattach_deadline, now);
            let Some(active) = session.active_prompt.as_mut() else {
                return Ok(());
            };
            let plan = plan_turn_sends(session.attached_on, link_up, link_generation, active, now);
            let submit_wire = if plan.send_submit.is_some() {
                // A pending snapshot can advance past this turn's entire event stream.
                // Mark it at dispatch so a prompt waiting for reattachment stays live
                // if its first submit only goes out after recovery.
                if !matches!(session.sync, SessionSync::Live) {
                    active.text_gap = true;
                }
                Some(build_prompt_submit_wire(
                    session_id,
                    &active.text,
                    &active.submission_id,
                ))
            } else {
                None
            };
            (plan, submit_wire)
        };

        if let Some(reason) = plan.fail_reason {
            return self
                .finish_active_prompt(session_id, TurnResolution::Error(reason.to_owned()), None)
                .await;
        }
        if let Some((turn_seq, send)) = plan.send_submit {
            match submit_wire {
                Some(Ok(wire_params)) => {
                    self.spawn_prompt_submit(
                        session_id.to_owned(),
                        turn_seq,
                        link_generation,
                        send,
                        wire_params,
                    );
                }
                Some(Err(reason)) => {
                    return self
                        .finish_active_prompt(session_id, TurnResolution::Error(reason), None)
                        .await;
                }
                None => {}
            }
        }
        if let Some((turn_seq, send, admission_id)) = plan.send_receipt {
            self.spawn_prompt_receipt(
                session_id.to_owned(),
                turn_seq,
                link_generation,
                send,
                admission_id,
            );
        }
        if let Some((turn_seq, send, admission_id)) = plan.send_cancel {
            self.spawn_cancel_admission(
                session_id.to_owned(),
                turn_seq,
                link_generation,
                send,
                admission_id,
            );
        }
        Ok(())
    }

    fn spawn_prompt_submit(
        &mut self,
        session_id: String,
        turn_seq: u64,
        sent_on: u64,
        send: u8,
        wire_params: Value,
    ) {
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
                sent_on,
                send,
                result,
            }
        });
    }

    fn spawn_prompt_receipt(
        &mut self,
        session_id: String,
        turn_seq: u64,
        sent_on: u64,
        send: u8,
        admission_id: String,
    ) {
        let client = self.client.clone();
        let timeout = self.submit_timeout;
        self.jobs.spawn(async move {
            let result = client
                .call_raw(
                    "prompt.receipt",
                    json!({
                        "session_id": session_id,
                        "admission_id": admission_id,
                        "include_result": true,
                    }),
                    CallOptions {
                        timeout: Some(timeout),
                    },
                )
                .await;
            JobReply::PromptReceipt {
                session_id,
                turn_seq,
                sent_on,
                send,
                result,
            }
        });
    }

    fn spawn_cancel_admission(
        &mut self,
        session_id: String,
        turn_seq: u64,
        sent_on: u64,
        send: u8,
        admission_id: String,
    ) {
        let client = self.client.clone();
        let timeout = self.submit_timeout;
        self.jobs.spawn(async move {
            let result = client
                .call_raw(
                    "prompt.cancel",
                    json!({
                        "session_id": session_id,
                        "admission_id": admission_id,
                    }),
                    CallOptions {
                        timeout: Some(timeout),
                    },
                )
                .await;
            JobReply::PromptCancelled {
                session_id,
                turn_seq,
                sent_on,
                send,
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
                        named_jobs(&pending.jobs, &choice),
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

    async fn prune_expired_prompts(&mut self) -> std::io::Result<()> {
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
                        None,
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

        let expired_detached: Vec<String> = self
            .sessions
            .iter()
            .filter_map(|(sid, session)| {
                let deadline = session.attach_deadline?;
                let attached = self.link_up && session.attached_on == Some(self.link_generation);
                (deadline <= now && !attached && session.active_prompt.is_some())
                    .then(|| sid.clone())
            })
            .collect();
        for sid in expired_detached {
            self.finish_active_prompt(
                &sid,
                TurnResolution::Error(
                    "Session did not reattach before the reattach deadline; turn state is unknown."
                        .into(),
                ),
                None,
            )
            .await?;
        }

        if self.link_up {
            let due_recoveries: Vec<(String, hermes_client::replay::ReplayGap, u8)> = self
                .sessions
                .iter()
                .filter_map(|(sid, session)| match &session.sync {
                    SessionSync::RetryAt { gap, attempts, at } if *at <= now => {
                        Some((sid.clone(), gap.clone(), attempts.saturating_add(1)))
                    }
                    _ => None,
                })
                .collect();
            for (sid, gap, next_attempt) in due_recoveries {
                self.start_recovery(&sid, gap, next_attempt);
            }

            let due_sessions: Vec<String> = self
                .sessions
                .iter()
                .filter_map(|(sid, session)| {
                    if session.attached_on != Some(self.link_generation) {
                        return None;
                    }
                    let active = session.active_prompt.as_ref()?;
                    let submit_due = active.submit.due_at(now);
                    let post_ack_due = active.admission_id.is_some()
                        && (active.receipt.due_at(now) || active.cancel.due_at(now));
                    (submit_due || post_ack_due).then(|| sid.clone())
                })
                .collect();
            for sid in due_sessions {
                self.drive_turn(&sid).await?;
            }
        }

        Ok(())
    }

    async fn register_session(
        &mut self,
        rpc_id: Value,
        opened_on: Option<u64>,
        result: Result<OpenedSession, OpenError>,
    ) -> std::io::Result<()> {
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
                let attached_on =
                    opened_on.filter(|&link_gen| self.link_up && link_gen == self.link_generation);
                let now = Instant::now();
                let mut drive_after = false;
                if let Some(existing) = self.sessions.get_mut(&sid) {
                    existing.opened = opened;
                    existing.attached_on = attached_on;
                    existing.sync = SessionSync::Live;
                    existing.recovery_generation = existing.recovery_generation.saturating_add(1);
                    if let Some(active) = existing.active_prompt.as_mut() {
                        // `session/load` resets the replay cursor to the new snapshot, so
                        // intermediate deltas may be skipped: open a text gap and reconcile.
                        active.text_gap = true;
                        if active.admission_id.is_some() {
                            active.arm_receipt();
                        }
                        drive_after = true;
                    }
                    ensure_attach_deadline(
                        existing,
                        self.link_up,
                        self.link_generation,
                        self.reattach_deadline,
                        now,
                    );
                } else {
                    self.sessions.insert(
                        sid.clone(),
                        BridgedSession {
                            opened,
                            active_prompt: None,
                            settled_admissions: VecDeque::new(),
                            attached_on,
                            sync: SessionSync::Live,
                            attach_deadline: None,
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
                .await?;
                self.ask_waiting(&sid).await?;
                if drive_after {
                    self.drive_turn(&sid).await?;
                }
                Ok(())
            }
            Err(error) => {
                let message = open_error_message(&error);
                self.send_error(rpc_id, JSONRPC_SERVER_ERROR, &message)
                    .await
            }
        }
    }

    fn remember_asked(&mut self, session_id: &str, prompt_id: &str) {
        if self.asked.len() >= MAX_ASKED {
            self.asked.pop_front();
        }
        self.asked
            .push_back((session_id.to_owned(), prompt_id.to_owned()));
    }

    /// Ask what the snapshot says is waiting for an answer and was not asked here: when the
    /// session was opened, and after events were lost.
    ///
    /// None of it is this editor's to end: it stays open when nobody answers here, until Hermes
    /// ends it by its own time limit.
    async fn ask_waiting(&mut self, session_id: &str) -> std::io::Result<()> {
        let Some(session) = self.sessions.get(session_id) else {
            return Ok(());
        };
        let waiting: Vec<PromptCell> = session
            .opened
            .state
            .open_prompts()
            .filter(|prompt| {
                !self
                    .asked
                    .iter()
                    .any(|(session, id)| session == session_id && *id == prompt.key.prompt_id)
            })
            .cloned()
            .collect();
        for prompt in waiting {
            let mut payload = json!({
                "prompt_id": prompt.key.prompt_id,
                "execution_generation": prompt.key.execution_generation,
                "choices": prompt.choices,
                "multi_select": prompt.multi_select,
            });
            for (name, value) in [
                ("command", prompt.command.map(Value::from)),
                (
                    "description",
                    all_or_none(prompt.description, &prompt.jobs).map(Value::from),
                ),
                ("question", prompt.question.map(Value::from)),
                (
                    "approval_kind",
                    prompt.context.kind.map(|kind| Value::from(kind.as_str())),
                ),
                ("why", prompt.context.why.map(Value::from)),
                ("runs_on", prompt.context.runs_on.map(Value::from)),
                (
                    "boundary",
                    prompt
                        .context
                        .boundary
                        .and_then(|boundary| serde_json::to_value(boundary).ok()),
                ),
            ] {
                if let Some(value) = value {
                    payload[name] = value;
                }
            }
            match prompt.kind {
                PromptKind::Approval => {
                    self.ask_permission(session_id, &Value::Null, &payload, prompt.jobs, true)
                        .await?;
                }
                PromptKind::Clarify if self.caps.form_elicitation => {
                    self.handle_clarify_event(session_id, &Value::Null, &payload, true)
                        .await?;
                }
                PromptKind::Clarify => {
                    // Another viewer may be about to answer it, so it is not skipped here.
                    self.remember_asked(session_id, &prompt.key.prompt_id);
                    let question = payload["question"].as_str().unwrap_or("a question");
                    let notice = format!(
                        "Hermes waits for an answer to a question that this editor cannot show: {question} Answer it in the terminal with `talaria attach`."
                    );
                    self.send_notice(session_id, &notice).await?;
                }
                PromptKind::ServerRequest => {}
            }
        }
        Ok(())
    }

    /// Hand over what came for the session while it was being opened. When no session is being
    /// opened any more, the rest belongs to nobody.
    async fn release_early(&mut self, opened: Option<(String, Cursor)>) -> std::io::Result<()> {
        if let Some((session_id, cursor)) = opened
            && self.sessions.contains_key(&session_id)
        {
            for item in self.early.take(&session_id) {
                if let Inbound::Event(event) = &item
                    && let Some(epoch) = event.frame.replay_epoch.as_deref()
                    && let Some(seq) = event.frame.seq
                {
                    if epoch != cursor.replay_epoch {
                        continue;
                    }
                    if seq <= cursor.last_sequence {
                        // The snapshot already holds this one. Only its open questions are not
                        // read from there.
                        let payload = &event.raw["payload"];
                        match event_kind(event) {
                            "approval.request" => {
                                self.handle_approval_event(&session_id, &event.raw, payload)
                                    .await?;
                                continue;
                            }
                            "clarify.request" => {
                                self.handle_clarify_event(&session_id, &event.raw, payload, false)
                                    .await?;
                                continue;
                            }
                            _ if is_about_a_question(&item) => {}
                            _ => continue,
                        }
                    }
                }
                self.handle_link_event(LinkEvent::Inbound {
                    item,
                    replayed: false,
                })
                .await?;
            }
        }
        if self.pending_session_opens == 0 {
            for item in self.early.take_all() {
                // Hermes waits for an answer to a request, so say that nobody can be asked.
                if let Inbound::ServerRequest(request) = item {
                    self.handle_hermes_server_request(request).await?;
                }
            }
        }
        Ok(())
    }

    async fn handle_job_reply(&mut self, reply: JobReply) -> std::io::Result<()> {
        match reply {
            JobReply::SessionOpened {
                rpc_id,
                opened_on,
                result,
            } => {
                self.pending_session_opens = self.pending_session_opens.saturating_sub(1);
                let opened = result.as_ref().ok();
                let opened = opened.map(|o| (o.session_id.clone(), o.cursor.clone()));
                self.register_session(rpc_id, opened_on, result).await?;
                self.release_early(opened).await
            }
            JobReply::PromptSubmitted {
                session_id,
                turn_seq,
                sent_on,
                send,
                result,
            } => {
                let matches_call = self
                    .sessions
                    .get(&session_id)
                    .and_then(|session| session.active_prompt.as_ref())
                    .is_some_and(|active| {
                        active.turn_seq == turn_seq
                            && active.submit.matches_in_flight(sent_on, send)
                    });
                if !matches_call {
                    return Ok(());
                }
                match result {
                    Ok(value) => {
                        if let Some(active) = self
                            .sessions
                            .get_mut(&session_id)
                            .and_then(|session| session.active_prompt.as_mut())
                        {
                            active.submit = Obligation::idle();
                        }
                        if value.get("voice_stopped").and_then(Value::as_bool) == Some(true) {
                            return self
                                .finish_active_prompt(
                                    &session_id,
                                    TurnResolution::Error(
                                        "Hermes treated the prompt as a voice-stop phrase and did not admit a turn.".into(),
                                    ),
                                    None,
                                )
                                .await;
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
                            return self
                                .finish_active_prompt(
                                    &session_id,
                                    TurnResolution::Error(
                                        "Hermes returned an indeterminate prompt submission status."
                                            .into(),
                                    ),
                                    None,
                                )
                                .await;
                        }
                        if admission_id.is_none() && status != Some("terminal") {
                            return self
                                .finish_active_prompt(
                                    &session_id,
                                    TurnResolution::Error(
                                        "Hermes did not return an admission identifier for prompt.submit.".into(),
                                    ),
                                    None,
                                )
                                .await;
                        }

                        let mut finish = None;

                        if let Some(session) = self.sessions.get_mut(&session_id)
                            && let Some(active) = session.active_prompt.as_mut()
                        {
                            if let Some(adm) = admission_id {
                                active.adopt_admission(adm);
                            }
                            if matches!(status, Some("started" | "streaming")) {
                                active.admission_started = true;
                            }
                            if let Some(exec_gen) = generation {
                                active.execution_generation = Some(exec_gen);
                                session.opened.execution_generation = exec_gen;
                            }

                            let buffered = std::mem::take(&mut active.buffered_completions);
                            if let Some(adm) = active.admission_id.as_deref()
                                && let Some(matched) = buffered.into_iter().find(|item| {
                                    item.admission_id.as_deref() == Some(adm)
                                        || item.submission_id.as_deref()
                                            == Some(active.submission_id.as_str())
                                })
                            {
                                let resolution = classify_turn_completion(
                                    matched.outcome.as_deref(),
                                    matched.status.as_deref(),
                                    None,
                                    matched.failure_detail.as_deref(),
                                    None,
                                    active.cancel_requested,
                                );
                                if resolution == TurnResolution::EndTurn
                                    && matched.final_text.is_none()
                                {
                                    active.text_gap = true;
                                    active.arm_receipt();
                                } else {
                                    finish = Some((resolution, matched.final_text));
                                }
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
                                        finish = Some((resolution, None));
                                    }
                                    TurnResolution::EndTurn => {
                                        if active.admission_id.is_some() {
                                            active.text_gap = true;
                                            active.arm_receipt();
                                        } else {
                                            let reason = "Replay gap occurred while prompt was active; turn receipt could not be queried without an admission identifier.";
                                            finish =
                                                Some((TurnResolution::Error(reason.into()), None));
                                        }
                                    }
                                }
                            } else if (active.text_gap && matches!(session.sync, SessionSync::Live))
                                || active.saw_untagged_completion
                                || active.completions_overflowed
                            {
                                // If the snapshot is still pending, finish_recovery checks the gap.
                                active.saw_untagged_completion = false;
                                active.completions_overflowed = false;
                                active.arm_receipt();
                            }
                        }

                        if let Some((resolution, final_text)) = finish {
                            return self
                                .finish_active_prompt(
                                    &session_id,
                                    resolution,
                                    final_text.as_deref(),
                                )
                                .await;
                        }
                        self.drive_turn(&session_id).await
                    }
                    Err(error) => {
                        if matches!(error, CallError::TimedOut { .. }) {
                            let exhausted = self
                                .sessions
                                .get_mut(&session_id)
                                .and_then(|session| session.active_prompt.as_mut())
                                .is_some_and(|active| {
                                    if active.submit.sends >= MAX_SUBMIT_SENDS {
                                        true
                                    } else {
                                        active.submit.state = Pending::Owed {
                                            retry_at: Some(
                                                Instant::now() + self.submit_reconcile_delay,
                                            ),
                                        };
                                        false
                                    }
                                });
                            if exhausted {
                                return self
                                    .finish_active_prompt(
                                        &session_id,
                                        TurnResolution::Error(
                                            "Prompt submission timed out without acknowledgement from Hermes; turn state is unknown.".into(),
                                        ),
                                        None,
                                    )
                                    .await;
                            }
                            return self.drive_turn(&session_id).await;
                        }
                        if matches!(error, CallError::Unknown { .. } | CallError::NotConnected) {
                            let exhausted = self
                                .sessions
                                .get_mut(&session_id)
                                .and_then(|session| session.active_prompt.as_mut())
                                .is_some_and(|active| {
                                    if active.submit.sends >= MAX_SUBMIT_SENDS {
                                        true
                                    } else {
                                        active.submit.state = Pending::Owed { retry_at: None };
                                        false
                                    }
                                });
                            if exhausted {
                                return self
                                    .finish_active_prompt(
                                        &session_id,
                                        TurnResolution::Error(
                                            "Prompt submission outcome remained unknown after reconnect.".into(),
                                        ),
                                        None,
                                    )
                                    .await;
                            }
                            self.mark_generation_lost(sent_on);
                            return self.drive_turn(&session_id).await;
                        }
                        if let Some(active) = self
                            .sessions
                            .get_mut(&session_id)
                            .and_then(|session| session.active_prompt.as_mut())
                        {
                            active.submit = Obligation::idle();
                        }
                        let message = format!("Hermes rejected prompt.submit: {error}");
                        self.finish_active_prompt(&session_id, TurnResolution::Error(message), None)
                            .await
                    }
                }
            }
            JobReply::PromptReceipt {
                session_id,
                turn_seq,
                sent_on,
                send,
                result,
            } => {
                let matches_call = self
                    .sessions
                    .get(&session_id)
                    .and_then(|session| session.active_prompt.as_ref())
                    .is_some_and(|active| {
                        active.turn_seq == turn_seq
                            && active.receipt.matches_in_flight(sent_on, send)
                    });
                if !matches_call {
                    return Ok(());
                }
                match result {
                    Ok(receipt) => {
                        let recheck = self
                            .sessions
                            .get_mut(&session_id)
                            .and_then(|session| session.active_prompt.as_mut())
                            .map(|active| {
                                active.receipt = Obligation::idle();
                                std::mem::take(&mut active.recheck)
                            })
                            .unwrap_or(false);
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
                            let Some(active) = self
                                .sessions
                                .get(&session_id)
                                .and_then(|session| session.active_prompt.as_ref())
                            else {
                                return Ok(());
                            };
                            let resolution = classify_turn_completion(
                                outcome,
                                None,
                                result_obj,
                                None,
                                None,
                                active.cancel_requested,
                            );
                            let final_response = result_obj
                                .and_then(|obj| obj.get("final_response"))
                                .and_then(Value::as_str);
                            return self
                                .finish_active_prompt(&session_id, resolution, final_response)
                                .await;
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
                                if recheck {
                                    active.arm_receipt();
                                }
                            }
                            return self.drive_turn(&session_id).await;
                        }
                        self.finish_active_prompt(
                            &session_id,
                            TurnResolution::Error(
                                "Replay gap occurred while prompt was active; turn state could not be reconciled.".into(),
                            ),
                            None,
                        )
                        .await
                    }
                    Err(error) => {
                        let text_gap = self
                            .sessions
                            .get(&session_id)
                            .and_then(|session| session.active_prompt.as_ref())
                            .is_some_and(|active| active.text_gap);
                        let fail_message = if text_gap {
                            "Replay gap occurred while prompt was active; turn receipt could not be read."
                        } else {
                            "Could not verify turn completion via prompt.receipt."
                        };
                        if matches!(error, CallError::TimedOut { .. }) {
                            let exhausted = self
                                .sessions
                                .get_mut(&session_id)
                                .and_then(|session| session.active_prompt.as_mut())
                                .is_some_and(|active| {
                                    if active.receipt.sends >= MAX_RECEIPT_SENDS {
                                        true
                                    } else {
                                        active.receipt.state = Pending::Owed {
                                            retry_at: Some(
                                                Instant::now() + self.submit_reconcile_delay,
                                            ),
                                        };
                                        false
                                    }
                                });
                            if exhausted {
                                return self
                                    .finish_active_prompt(
                                        &session_id,
                                        TurnResolution::Error(fail_message.to_owned()),
                                        None,
                                    )
                                    .await;
                            }
                            return self.drive_turn(&session_id).await;
                        }
                        if matches!(error, CallError::Unknown { .. } | CallError::NotConnected) {
                            let exhausted = self
                                .sessions
                                .get_mut(&session_id)
                                .and_then(|session| session.active_prompt.as_mut())
                                .is_some_and(|active| {
                                    if active.receipt.sends >= MAX_RECEIPT_SENDS {
                                        true
                                    } else {
                                        active.receipt.state = Pending::Owed { retry_at: None };
                                        false
                                    }
                                });
                            if exhausted {
                                return self
                                    .finish_active_prompt(
                                        &session_id,
                                        TurnResolution::Error(fail_message.to_owned()),
                                        None,
                                    )
                                    .await;
                            }
                            self.mark_generation_lost(sent_on);
                            return self.drive_turn(&session_id).await;
                        }
                        if let Some(active) = self
                            .sessions
                            .get_mut(&session_id)
                            .and_then(|session| session.active_prompt.as_mut())
                        {
                            active.receipt = Obligation::idle();
                        }
                        self.finish_active_prompt(
                            &session_id,
                            TurnResolution::Error(fail_message.to_owned()),
                            None,
                        )
                        .await
                    }
                }
            }
            JobReply::PromptCancelled {
                session_id,
                turn_seq,
                sent_on,
                send,
                result,
            } => {
                let matches_call = self
                    .sessions
                    .get(&session_id)
                    .and_then(|session| session.active_prompt.as_ref())
                    .is_some_and(|active| {
                        active.turn_seq == turn_seq
                            && active.cancel.matches_in_flight(sent_on, send)
                    });
                if !matches_call {
                    return Ok(());
                }
                let mut resolve_withdrawn = false;
                let mut legacy_interrupt_gen = None;
                let mut cancel_exhausted = false;
                let mut lost_generation = false;
                let mut drive_after = false;

                if let Some(session) = self.sessions.get_mut(&session_id)
                    && let Some(active) = session.active_prompt.as_mut()
                {
                    match result {
                        Ok(value) => {
                            active.cancel = Obligation::idle();
                            active.rearm_cancel = false;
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
                            active.cancel = Obligation::idle();
                            active.rearm_cancel = false;
                            // Only fall back to session.interrupt for older gateways when this
                            // editor owns the active started turn and knows its own generation.
                            if active.admission_started {
                                legacy_interrupt_gen = active.execution_generation;
                            }
                        }
                        Err(CallError::TimedOut { .. }) => {
                            if active.cancel.sends >= MAX_CANCEL_SENDS {
                                cancel_exhausted = true;
                            } else {
                                active.cancel.state = Pending::Owed {
                                    retry_at: Some(Instant::now() + self.submit_reconcile_delay),
                                };
                                drive_after = true;
                            }
                        }
                        Err(CallError::Unknown { .. } | CallError::NotConnected) => {
                            if active.cancel.sends >= MAX_CANCEL_SENDS {
                                cancel_exhausted = true;
                            } else {
                                active.cancel.state = Pending::Owed { retry_at: None };
                                lost_generation = true;
                                drive_after = true;
                            }
                        }
                        Err(_) => {
                            // Definite refusal from Hermes clears this attempt so a subsequent
                            // editor `session/cancel` can re-arm cancellation for this admission.
                            active.cancel = Obligation::idle();
                            if std::mem::take(&mut active.rearm_cancel) {
                                active.cancel = Obligation::owed(None);
                                drive_after = true;
                            }
                        }
                    }
                }
                if resolve_withdrawn {
                    return self
                        .finish_active_prompt(&session_id, TurnResolution::Cancelled, None)
                        .await;
                }
                if cancel_exhausted {
                    return self
                        .finish_active_prompt(
                            &session_id,
                            TurnResolution::Error(
                                "Cancellation timed out without acknowledgement from Hermes."
                                    .into(),
                            ),
                            None,
                        )
                        .await;
                }
                if lost_generation {
                    self.mark_generation_lost(sent_on);
                }
                if let Some(exec_gen) = legacy_interrupt_gen {
                    self.spawn_legacy_interrupt(session_id.clone(), exec_gen);
                }
                if drive_after {
                    self.drive_turn(&session_id).await?;
                }
                Ok(())
            }
            JobReply::Recovered {
                session_id,
                recovery_generation,
                recovered_on,
                result,
            } => {
                let Some((gap, attempts)) = self.sessions.get(&session_id).and_then(|session| {
                    if session.recovery_generation != recovery_generation {
                        return None;
                    }
                    match &session.sync {
                        SessionSync::Recovering { gap, attempts } => Some((gap.clone(), *attempts)),
                        SessionSync::Live
                        | SessionSync::RetryAt { .. }
                        | SessionSync::Stalled { .. } => None,
                    }
                }) else {
                    return Ok(());
                };
                match result {
                    Ok(opened) => {
                        let cursor = opened.cursor.clone();
                        let now = Instant::now();
                        if let Some(session) = self.sessions.get_mut(&session_id) {
                            session.opened = opened;
                            session.finish_recovery();
                            if recovered_on.is_some_and(|link_gen| {
                                self.link_up && link_gen == self.link_generation
                            }) {
                                session.attached_on = Some(self.link_generation);
                            }
                            ensure_attach_deadline(
                                session,
                                self.link_up,
                                self.link_generation,
                                self.reattach_deadline,
                                now,
                            );
                            self.connection.link.resync(&session_id, cursor);
                        }
                        // The events that asked for an answer may be among those lost.
                        self.ask_waiting(&session_id).await?;
                        self.drive_turn(&session_id).await
                    }
                    Err(error) => {
                        let mut fail_message = None;
                        if let Some(session) = self.sessions.get_mut(&session_id) {
                            if attempts < MAX_RECOVERY_ATTEMPTS {
                                session.sync = SessionSync::RetryAt {
                                    gap,
                                    attempts,
                                    at: Instant::now() + DEFAULT_RECOVERY_RETRY_DELAY,
                                };
                            } else {
                                session.sync = SessionSync::Stalled { gap };
                                session.attached_on = None;
                                session.attach_deadline = None;
                                if session.active_prompt.is_some() {
                                    fail_message = Some(open_error_message(&error));
                                }
                            }
                        }
                        if let Some(message) = fail_message {
                            return self
                                .finish_active_prompt(
                                    &session_id,
                                    TurnResolution::Error(message),
                                    None,
                                )
                                .await;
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
        final_text: Option<&str>,
    ) -> std::io::Result<()> {
        let Some(session) = self.sessions.get_mut(session_id) else {
            return Ok(());
        };
        let Some(active) = session.active_prompt.take() else {
            return Ok(());
        };
        session.attach_deadline = None;
        if !matches!(resolution, TurnResolution::Error(_))
            && let Some(admission) = active.admission_id
        {
            if session.settled_admissions.len() == MAX_SETTLED_ADMISSIONS {
                session.settled_admissions.pop_front();
            }
            session.settled_admissions.push_back(admission);
        }
        // Receipts and completions (including those received before the submit reply)
        // describe the whole answer. Only send the part the editor has not seen.
        let (resolution, missing) = match resolution {
            TurnResolution::Error(_) => (resolution, None),
            TurnResolution::EndTurn | TurnResolution::Cancelled => {
                let require_answer = active.text_gap && resolution == TurnResolution::EndTurn;
                match active.delivered.reconcile(final_text, require_answer) {
                    Ok(suffix) => (resolution, suffix),
                    Err(reason) => (TurnResolution::Error(reason.to_owned()), None),
                }
            }
        };
        if let Some(text) = missing {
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
        let event = match event {
            LinkEvent::Inbound { item, replayed } if self.pending_session_opens > 0 => {
                match inbound_session(&item) {
                    Some(session_id) if !self.sessions.contains_key(&session_id) => {
                        self.early.keep(session_id, item, MAX_EARLY_BYTES);
                        return Ok(());
                    }
                    _ => LinkEvent::Inbound { item, replayed },
                }
            }
            event => event,
        };
        match event {
            LinkEvent::State(LinkState::Connected { generation }) => {
                let now = Instant::now();
                if generation > self.link_generation {
                    self.link_generation = generation;
                    self.link_up = true;
                    for session in self.sessions.values_mut() {
                        if session.attached_on.is_some_and(|g| g < generation) {
                            session.attached_on = None;
                        }
                        if let Some(active) = session.active_prompt.as_mut() {
                            active.rearm_stale_in_flight(generation);
                        }
                        if let SessionSync::Recovering { gap, .. } = &session.sync {
                            let gap = gap.clone();
                            session.recovery_generation =
                                session.recovery_generation.saturating_add(1);
                            session.sync = SessionSync::RetryAt {
                                gap,
                                attempts: 0,
                                at: now + DEFAULT_RECOVERY_RETRY_DELAY,
                            };
                        }
                        ensure_attach_deadline(
                            session,
                            true,
                            generation,
                            self.reattach_deadline,
                            now,
                        );
                    }
                } else {
                    self.link_up = true;
                }
                Ok(())
            }
            LinkEvent::State(LinkState::Reconnecting { .. }) => {
                self.link_up = false;
                let now = Instant::now();
                for session in self.sessions.values_mut() {
                    session.attached_on = None;
                    ensure_attach_deadline(
                        session,
                        false,
                        self.link_generation,
                        self.reattach_deadline,
                        now,
                    );
                }
                Ok(())
            }
            LinkEvent::Inbound {
                item: item @ Inbound::Event(_),
                ..
            } => {
                let session_id = inbound_session(&item);
                let Inbound::Event(event) = item else {
                    return Ok(());
                };
                let raw = event.raw;
                let payload = raw.get("payload").cloned().unwrap_or(Value::Null);
                let kind = raw.get("type").and_then(Value::as_str).unwrap_or("");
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
                // Only send owed turn steps after `session.resume` reattaches this session
                // on the current link generation (never on raw socket `Connected`).
                if let Some(session) = self.sessions.get_mut(&session_id) {
                    session.opened.subscription_id = subscription_id;
                    session.attached_on = self.link_up.then_some(self.link_generation);
                    session.attach_deadline = None;
                    session.finish_recovery();
                    session.recovery_generation = session.recovery_generation.saturating_add(1);
                }
                self.drive_turn(&session_id).await
            }
            LinkEvent::Gap(gap) => {
                let session_id = gap.session_id.clone();
                if let Some(session) = self.sessions.get_mut(&session_id) {
                    if let Some(active) = session.active_prompt.as_mut() {
                        active.text_gap = true;
                    }
                    self.start_recovery(&session_id, gap, 1);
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
            if matches!(kind, "message.delta" | "message.complete")
                && let Some(admission) = event_admission
                && session.settled_admissions.iter().any(|id| id == admission)
            {
                return Ok(());
            }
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
                    let mut forward = true;
                    if let Some(session) = self.sessions.get_mut(session_id)
                        && let Some(active) = session.active_prompt.as_mut()
                    {
                        if let Some(known_adm) = active.admission_id.as_deref() {
                            let is_ours = event_admission == Some(known_adm)
                                || (event_admission.is_none() && active.admission_started);
                            if is_ours {
                                if active.text_gap {
                                    // Once text may have been lost, stop forwarding this turn's own
                                    // chunks so only a final source resolves the missing suffix.
                                    forward = false;
                                } else {
                                    active.delivered.record(text);
                                }
                            }
                        } else if active.text_gap {
                            forward = false;
                        } else {
                            active.record_pre_ack_chunk(event_admission, text);
                        }
                    }
                    if forward {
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
                self.handle_clarify_event(session_id, raw, payload, false)
                    .await?;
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
                let final_text = completion_final_text(payload);

                let mut drive_receipt = false;
                let mut finish = None;
                {
                    let Some(session) = self.sessions.get_mut(session_id) else {
                        return Ok(());
                    };
                    let Some(active) = session.active_prompt.as_mut() else {
                        return Ok(());
                    };
                    match correlate_completion(active, event_admission, event_submission) {
                        CompletionMatch::Matches => {
                            if active.admission_id.is_none() {
                                if let Some(ev_adm) = event_admission {
                                    active.adopt_admission(ev_adm.to_owned());
                                } else if active.pre_ack_ambiguous
                                    || !active.pre_ack_text.is_empty()
                                {
                                    active.delivered.mark_inexact();
                                }
                            }
                            let resolution = classify_turn_completion(
                                outcome,
                                status,
                                None,
                                failure_reason,
                                error_text,
                                active.cancel_requested,
                            );
                            if resolution == TurnResolution::EndTurn
                                && active.text_gap
                                && final_text.is_none()
                                && active.admission_id.is_some()
                            {
                                active.arm_receipt();
                                drive_receipt = true;
                            } else {
                                finish = Some(resolution);
                            }
                        }
                        CompletionMatch::VerifyReceipt => {
                            active.arm_receipt();
                            drive_receipt = true;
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
                                    final_text: final_text
                                        .filter(|text| text.len() <= MAX_BUFFERED_ANSWER_BYTES)
                                        .map(str::to_owned),
                                });
                            } else {
                                active.completions_overflowed = true;
                            }
                        }
                        CompletionMatch::OtherTurn => {}
                    }
                }
                if drive_receipt {
                    self.drive_turn(session_id).await?;
                } else if let Some(resolution) = finish {
                    self.finish_active_prompt(session_id, resolution, final_text)
                        .await?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Ask the editor about an approval as Hermes sent it.
    async fn handle_approval_event(
        &mut self,
        session_id: &str,
        raw: &Value,
        payload: &Value,
    ) -> std::io::Result<()> {
        let description = payload["description"].as_str().map(str::to_owned);
        let jobs = listed_jobs(&payload["jobs"]);
        let description = all_or_none(description, &jobs);
        if jobs.is_empty() {
            return self
                .ask_permission(session_id, raw, payload, jobs, false)
                .await;
        }
        let mut payload = payload.clone();
        payload["description"] = json!(description);
        self.ask_permission(session_id, raw, &payload, jobs, false)
            .await
    }

    /// `jobs` are those the description already names.
    async fn ask_permission(
        &mut self,
        session_id: &str,
        raw: &Value,
        payload: &Value,
        jobs: Vec<ListedJob>,
        waiting_before: bool,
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
        self.remember_asked(session_id, &prompt_id);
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
        if let Some(text) = permission_context(payload) {
            tool_call["content"] = json!([{
                "type": "content",
                "content": {"type": "text", "text": text},
            }]);
        }
        let timeout = payload
            .get("timeout_s")
            .and_then(Value::as_f64)
            .filter(|secs| secs.is_finite() && *secs > 0.0)
            .map(|secs| Duration::from_secs_f64(secs.clamp(0.05, 300.0)))
            .unwrap_or(DEFAULT_PERMISSION_TIMEOUT);
        let deadline = Instant::now()
            + if waiting_before {
                HERMES_DECIDES
            } else {
                timeout
            };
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
            jobs,
            deadline,
            settled,
            cancel_timer: Some(cancel_tx),
            waiting_before,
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
        waiting_before: bool,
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
        self.remember_asked(session_id, &prompt_id);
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
        let deadline = Instant::now()
            + if waiting_before {
                HERMES_DECIDES
            } else {
                timeout
            };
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
            waiting_before,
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

#[derive(Debug, Default, PartialEq, Eq)]
struct TurnDispatchPlan {
    send_submit: Option<(u64, u8)>,
    send_receipt: Option<(u64, u8, String)>,
    send_cancel: Option<(u64, u8, String)>,
    fail_reason: Option<&'static str>,
}

fn ensure_attach_deadline(
    session: &mut BridgedSession,
    link_up: bool,
    link_generation: u64,
    reattach_deadline: Duration,
    now: Instant,
) {
    let attached = link_up && session.attached_on == Some(link_generation);
    if session.active_prompt.is_some() && !attached {
        session
            .attach_deadline
            .get_or_insert(now + reattach_deadline);
    } else if attached || session.active_prompt.is_none() {
        session.attach_deadline = None;
    }
}

fn plan_turn_sends(
    attached_on: Option<u64>,
    link_up: bool,
    link_generation: u64,
    active: &mut ActivePrompt,
    now: Instant,
) -> TurnDispatchPlan {
    let mut plan = TurnDispatchPlan::default();
    if !link_up || attached_on != Some(link_generation) {
        return plan;
    }
    if active.submit.due_at(now) {
        if active.submit.sends >= MAX_SUBMIT_SENDS {
            plan.fail_reason =
                Some("Prompt submission outcome remained unknown after bounded retries.");
            return plan;
        }
        active.submit.sends = active.submit.sends.saturating_add(1);
        active.submit.state = Pending::InFlight {
            sent_on: link_generation,
        };
        plan.send_submit = Some((active.turn_seq, active.submit.sends));
    }
    if active.receipt.due_at(now)
        && let Some(admission_id) = active.admission_id.clone()
    {
        if active.receipt.sends >= MAX_RECEIPT_SENDS {
            plan.fail_reason = Some(if active.text_gap {
                "Replay gap occurred while prompt was active; turn receipt could not be read."
            } else {
                "Could not verify turn completion via prompt.receipt."
            });
            return plan;
        }
        active.receipt.sends = active.receipt.sends.saturating_add(1);
        active.receipt.state = Pending::InFlight {
            sent_on: link_generation,
        };
        active.recheck = false;
        plan.send_receipt = Some((active.turn_seq, active.receipt.sends, admission_id));
    }
    if active.cancel.due_at(now)
        && let Some(admission_id) = active.admission_id.clone()
    {
        if active.cancel.sends >= MAX_CANCEL_SENDS {
            plan.fail_reason = Some("Cancellation timed out without acknowledgement from Hermes.");
            return plan;
        }
        active.cancel.sends = active.cancel.sends.saturating_add(1);
        active.cancel.state = Pending::InFlight {
            sent_on: link_generation,
        };
        plan.send_cancel = Some((active.turn_seq, active.cancel.sends, admission_id));
    }
    plan
}

fn completion_final_text(payload: &Value) -> Option<&str> {
    payload
        .get("content")
        .and_then(Value::as_str)
        .or_else(|| payload.get("text").and_then(Value::as_str))
        .or_else(|| payload.get("final_response").and_then(Value::as_str))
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
                        None,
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
    include: Option<Vec<i64>>,
) -> Result<Value, CallError> {
    let mut params = json!({
        "session_id": session_id,
        "execution_generation": execution_generation,
        "prompt_id": prompt_id,
        "choice": choice,
    });
    // An older Hermes refuses the key, and only a card with several jobs needs it.
    if let Some(include) = include {
        params["include"] = json!(include);
    }
    client
        .call_raw(
            "approval.respond",
            params,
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

/// What the editor's question says besides the command: the kind, when this client does not know it,
/// where the command would run and why Hermes asks.
fn permission_context(payload: &Value) -> Option<String> {
    let context = ApprovalContext::read(
        payload.get("approval_kind"),
        payload.get("why"),
        payload.get("runs_on"),
        payload.get("boundary"),
    );
    let place = context.place(false).map(|place| place.text);
    let kind = context.kind.map(|kind| format!("Kind of approval: {kind}"));
    let lines: Vec<String> = kind
        .into_iter()
        .chain(place)
        .chain(context.reason())
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n\n"))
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
        // Worded as before the folder refusal had its own variant.
        OpenError::FolderRefused => "Hermes refused session request: invalid_params".into(),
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
        ContractRequest::PluginRequest(_) => "plugin.request",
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
    fn early_events_are_bounded_and_questions_outlast_text() {
        let event = |kind: &str, text: &str| {
            let raw = json!({"type": kind, "session_id": "s", "payload": {"text": text, "prompt_id": "p"}});
            Inbound::Event(InboundEvent {
                generation: hermes_client::channel::Generation(1),
                frame: hermes_contract::events::EventFrame::from_params(&raw).expect("an event"),
                raw,
            })
        };
        let mut early = EarlyArrivals::default();
        early.keep("s".into(), event("approval.request", "first"), 1_000);
        early.keep("other".into(), event("message.delta", "other"), 1_000);
        for n in 0..50 {
            early.keep("s".into(), event("message.delta", &n.to_string()), 1_000);
            assert!(early.bytes <= 1_000);
        }
        let taken = early.take("s");
        let texts: Vec<_> = taken
            .iter()
            .map(|item| match item {
                Inbound::Event(event) => event.raw["payload"]["text"].as_str().unwrap(),
                _ => unreachable!("only events were kept"),
            })
            .collect();
        assert_eq!(texts.first(), Some(&"first"), "the question is kept");
        assert_eq!(texts.last(), Some(&"49"), "the newest text is kept");
        assert!(texts.len() > 2, "{texts:?}");
        assert!(texts[1..].windows(2).all(|pair| {
            pair[0].parse::<u32>().unwrap() + 1 == pair[1].parse::<u32>().unwrap()
        }));
        assert!(early.take_all().is_empty(), "the oldest text went first");
        assert_eq!(early.bytes, 0);
    }

    #[test]
    fn a_refused_folder_keeps_the_bridge_wording_it_had() {
        assert_eq!(
            open_error_message(&OpenError::FolderRefused),
            open_error_message(&OpenError::Refused {
                reason: "invalid_params".into()
            })
        );
    }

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

    fn sample_active_prompt() -> ActivePrompt {
        ActivePrompt {
            turn_seq: 1,
            rpc_id: json!(3),
            submission_id: "sub-editor-1".into(),
            text: "hi".into(),
            admission_id: None,
            execution_generation: None,
            admission_started: false,
            cancel_requested: false,
            submit: Obligation::owed(None),
            receipt: Obligation::idle(),
            recheck: false,
            cancel: Obligation::idle(),
            rearm_cancel: false,
            text_gap: false,
            saw_untagged_completion: false,
            delivered: TextLedger::new(),
            pre_ack_text: Vec::new(),
            pre_ack_ambiguous: false,
            completions_overflowed: false,
            buffered_completions: Vec::new(),
        }
    }

    #[test]
    fn correlate_completion_buffers_until_ack_and_requires_receipt_for_untagged_completions() {
        let mut active = sample_active_prompt();
        active.submit.state = Pending::InFlight { sent_on: 1 };
        active.submit.sends = 1;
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

        active.adopt_admission("adm-editor".into());
        active.submit = Obligation::idle();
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
    fn text_ledger_reconciles_only_exact_prefixes() {
        assert!(std::mem::size_of::<TextLedger>() <= 32);

        // Empty ledger returns the full final answer once.
        let empty = TextLedger::new();
        assert_eq!(empty.reconcile(Some("5555"), true), Ok(Some("5555")));
        assert_eq!(empty.reconcile(Some(""), true), Ok(None));
        assert!(empty.reconcile(None, true).is_err());
        assert_eq!(empty.reconcile(None, false), Ok(None));

        // Chunk boundaries do not affect FNV-1a prefix hashing, including multi-byte UTF-8.
        let mut split_a = TextLedger::new();
        split_a.record("Hel");
        split_a.record("lo ");
        let mut split_b = TextLedger::new();
        split_b.record("Hello ");
        assert_eq!(split_a, split_b);
        assert_eq!(
            split_a.reconcile(Some("Hello world"), true),
            Ok(Some("world"))
        );
        assert_eq!(split_a.reconcile(Some("Hello "), true), Ok(None));

        let mut utf8 = TextLedger::new();
        utf8.record("caf");
        utf8.record("é ");
        assert_eq!(utf8.reconcile(Some("café crème"), true), Ok(Some("crème")));

        // Byte-length landing mid-character fails cleanly without panicking.
        let mut two_bytes = TextLedger::new();
        two_bytes.record("é"); // 2 UTF-8 bytes
        assert!(two_bytes.reconcile(Some("aé"), true).is_err());
        assert_eq!(two_bytes.reconcile(Some("aé"), false), Ok(None));

        // Divergent prefix or shorter final response errors when exact recovery is required.
        assert!(split_a.reconcile(Some("Jello world"), true).is_err());
        assert!(split_a.reconcile(Some("Hi"), true).is_err());
        assert_eq!(split_a.reconcile(Some("Jello world"), false), Ok(None));

        // Inexact ledger cannot reconstruct after a gap.
        let mut inexact = split_a;
        inexact.mark_inexact();
        assert!(inexact.reconcile(Some("Hello world"), true).is_err());
        assert_eq!(inexact.reconcile(Some("Hello world"), false), Ok(None));
    }

    #[test]
    fn pre_ack_text_adopts_acknowledged_admission() {
        let mut active = sample_active_prompt();
        active.record_pre_ack_chunk(Some("adm-other"), "Other viewer ");
        active.record_pre_ack_chunk(Some("adm-1"), "Hel");
        active.record_pre_ack_chunk(Some("adm-1"), "lo ");
        assert_eq!(active.pre_ack_text.len(), 2);
        assert!(!active.pre_ack_ambiguous);

        active.adopt_admission("adm-1".into());
        assert_eq!(active.admission_id.as_deref(), Some("adm-1"));
        assert!(active.pre_ack_text.is_empty());
        assert_eq!(
            active.delivered.reconcile(Some("Hello world"), true),
            Ok(Some("world"))
        );

        // Untagged chunk before acknowledgement marks delivered text inexact.
        let mut ambiguous = sample_active_prompt();
        ambiguous.record_pre_ack_chunk(Some("adm-1"), "Hello ");
        ambiguous.record_pre_ack_chunk(None, "Untagged ");
        assert!(ambiguous.pre_ack_ambiguous);
        ambiguous.adopt_admission("adm-1".into());
        assert!(!ambiguous.delivered.exact);
        assert!(
            ambiguous
                .delivered
                .reconcile(Some("Hello world"), true)
                .is_err()
        );

        // More than MAX_PRE_ACK_TEXT distinct admissions caps storage and marks ambiguous.
        let mut overflow = sample_active_prompt();
        for idx in 0..=MAX_PRE_ACK_TEXT {
            overflow.record_pre_ack_chunk(Some(&format!("adm-{idx}")), "chunk");
        }
        assert_eq!(overflow.pre_ack_text.len(), MAX_PRE_ACK_TEXT);
        assert!(overflow.pre_ack_ambiguous);
        overflow.adopt_admission(format!("adm-{MAX_PRE_ACK_TEXT}"));
        assert!(!overflow.delivered.exact);
        assert!(
            overflow
                .delivered
                .reconcile(Some("chunk tail"), true)
                .is_err()
        );
    }

    #[test]
    fn drive_sends_only_when_attached_on_current_link() {
        let now = Instant::now();
        let future = now + Duration::from_secs(1);

        // Detached, link down, or attached on an older generation sends nothing.
        let mut active = sample_active_prompt();
        assert_eq!(
            plan_turn_sends(Some(1), false, 1, &mut active, now),
            TurnDispatchPlan::default()
        );
        assert_eq!(
            plan_turn_sends(None, true, 1, &mut active, now),
            TurnDispatchPlan::default()
        );
        assert_eq!(
            plan_turn_sends(Some(1), true, 2, &mut active, now),
            TurnDispatchPlan::default()
        );
        assert_eq!(active.submit.sends, 0);

        // Retry delay gates dispatch even when attached on the current link.
        active.submit.state = Pending::Owed {
            retry_at: Some(future),
        };
        assert_eq!(
            plan_turn_sends(Some(2), true, 2, &mut active, now),
            TurnDispatchPlan::default()
        );
        assert_eq!(active.submit.sends, 0);

        // Once attached on the current generation and retry_at has passed, submit sends.
        let sent = plan_turn_sends(Some(2), true, 2, &mut active, future);
        assert_eq!(sent.send_submit, Some((1, 1)));
        assert_eq!(active.submit.state, Pending::InFlight { sent_on: 2 });
        assert_eq!(active.submit.sends, 1);

        // Advancing link generation re-arms older in-flight calls without touching current ones.
        active.rearm_stale_in_flight(2);
        assert_eq!(active.submit.state, Pending::InFlight { sent_on: 2 });
        active.rearm_stale_in_flight(3);
        assert_eq!(active.submit.state, Pending::Owed { retry_at: None });

        // Receipt and cancel wait for admission_id and reattachment on the current generation.
        active.submit = Obligation::idle();
        active.arm_receipt();
        active.arm_cancel();
        assert_eq!(
            plan_turn_sends(Some(3), true, 3, &mut active, future),
            TurnDispatchPlan::default()
        );
        active.adopt_admission("adm-1".into());
        assert_eq!(
            plan_turn_sends(Some(2), true, 3, &mut active, future),
            TurnDispatchPlan::default()
        );
        let post_ack = plan_turn_sends(Some(3), true, 3, &mut active, future);
        assert_eq!(post_ack.send_receipt, Some((1, 1, "adm-1".into())));
        assert_eq!(post_ack.send_cancel, Some((1, 1, "adm-1".into())));
        assert_eq!(active.receipt.state, Pending::InFlight { sent_on: 3 });
        assert_eq!(active.cancel.state, Pending::InFlight { sent_on: 3 });

        // Exhausting budget produces a definite failure plan.
        let mut exhausted = sample_active_prompt();
        exhausted.submit = Obligation {
            state: Pending::Owed { retry_at: None },
            sends: MAX_SUBMIT_SENDS,
        };
        let failed = plan_turn_sends(Some(3), true, 3, &mut exhausted, future);
        assert!(failed.fail_reason.is_some());
        assert!(failed.send_submit.is_none());
    }
}
