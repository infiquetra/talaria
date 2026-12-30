//! Redacting frame recorder, frame log version 3.
//!
//! `record_inbound` and `record_outbound` push raw text onto a bounded queue and return. One
//! writer thread owns the [`Redactor`], so frames are redacted in arrival order and raw text
//! never leaves memory. A full queue drops the frame and counts it; the file says how many were
//! lost. See `docs/formats/frame-log.md` for the format.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::thread::JoinHandle;
use std::time::Instant;

use flight_recorder::redact::TICKET_PREFIX;
use flight_recorder::{Event, FlightMode, FlightRedactor, FlightWriter, PinReason, Severity};
use serde::Serialize;
use serde_json::{Value, json};

use crate::redact::{OpenRequests, REDACTED, Redaction, Redactor, deny_keys, redact_url};

/// The frame log layout this recorder writes.
pub const FRAME_LOG_VERSION: u32 = 3;

/// How many frames wait for the writer before new ones are dropped.
const DEFAULT_QUEUE_CAPACITY: usize = 4_096;

static FLIGHT: OnceLock<Weak<FlightWriter>> = OnceLock::new();
static PRIVATE_WIRE_CONTENT: AtomicBool = AtomicBool::new(false);
static NEXT_CONNECTION: AtomicUsize = AtomicUsize::new(1);

/// Share the invocation's flight sink with transport and process services.
/// The CLI owns the writer and is responsible for finishing it.
pub fn install_flight(writer: Weak<FlightWriter>) {
    let _ = FLIGHT.set(writer);
}

/// Borrow the invocation's flight sink without waiting for capture or teardown.
pub fn flight() -> Option<Arc<FlightWriter>> {
    FLIGHT.get()?.upgrade()
}

/// Once a private prompt is sent, a gateway can echo it in later replies, replay, or history.
/// Keep transport envelopes, but stop recording content for the rest of the invocation.
pub fn hide_flight_content() {
    PRIVATE_WIRE_CONTENT.store(true, Ordering::SeqCst);
}

/// Whether this invocation has sent a draft that must stay out of later captures.
pub fn flight_content_hidden() -> bool {
    PRIVATE_WIRE_CONTENT.load(Ordering::SeqCst)
}

pub(crate) fn capture_content(writer: &FlightWriter) -> bool {
    writer.mode() == FlightMode::Full && !flight_content_hidden()
}

pub(crate) fn connection_id() -> String {
    NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed).to_string()
}

pub(crate) fn has_literal(value: &Value, needle: &str) -> bool {
    match value {
        Value::String(value) => value.contains(needle),
        Value::Object(fields) => fields
            .iter()
            .any(|(key, value)| key.contains(needle) || has_literal(value, needle)),
        Value::Array(items) => items.iter().any(|value| has_literal(value, needle)),
        _ => false,
    }
}

pub(crate) fn emit_payload(
    writer: &FlightWriter,
    mut event: Event,
    field: &str,
    payload: Option<(Value, usize)>,
) {
    const INLINE_BYTES: usize = 4_096;
    let mut blob = None;
    if capture_content(writer)
        && let Some((value, bytes)) = payload
    {
        if bytes > INLINE_BYTES && value.to_string().len() > INLINE_BYTES {
            blob = Some(FlightRedactor::json_blob(&value));
        } else {
            event.attrs[field] = value;
        }
    }
    let mut event = FlightRedactor::event(event, writer.mode());
    if let Some(blob) = blob {
        event = event.with_blob(blob);
    }
    writer.enqueue(event);
}

/// The purpose of a Hermes WebSocket connection in the client.
#[derive(Clone, Copy)]
pub enum FlightRole {
    Foreground,
    Side,
    Fleet,
    Peek,
}

impl FlightRole {
    fn name(self) -> &'static str {
        match self {
            Self::Foreground => "foreground",
            Self::Side => "side",
            Self::Fleet => "fleet",
            Self::Peek => "peek",
        }
    }
}

#[derive(Clone)]
pub(crate) struct FlightSocket {
    id: Arc<str>,
    pub(crate) role: FlightRole,
    frames: Arc<Mutex<FlightFrames>>,
}

struct FlightFrames {
    redactor: Redactor,
    calls: OpenRequests,
    ticket: Option<zeroize::Zeroizing<String>>,
}

impl FlightSocket {
    pub(crate) fn open(ticket: Option<&str>) -> Option<Self> {
        let _ = flight()?;
        Some(Self {
            id: connection_id().into(),
            role: FlightRole::Foreground,
            frames: Arc::new(Mutex::new(FlightFrames {
                redactor: Redactor::new(Vec::new()).ok()?,
                calls: OpenRequests::default(),
                ticket: ticket.map(|ticket| zeroize::Zeroizing::new(ticket.to_owned())),
            })),
        })
    }

    fn event(&self, name: &'static str) -> Event {
        let mut event = Event::new(name);
        event.attrs = json!({"conn_id": self.id.as_ref(), "role": self.role.name()});
        event
    }

    pub(crate) fn inbound(&self, bytes: &[u8]) {
        self.record(bytes, false);
    }

    pub(crate) fn outbound(&self, text: &str) {
        self.record(text.as_bytes(), true);
    }

    pub(crate) fn disconnect(&self, reason: &str, unexpected: bool) {
        if let Some(writer) = flight() {
            let mut event = self.event("wire.ws.disconnect");
            event.attrs["reason"] = json!(reason);
            event.attrs["unexpected"] = json!(unexpected);
            if unexpected {
                event.severity = Severity::Error;
                event.pin = Some(PinReason::UnexpectedDisconnect);
            }
            emit_payload(&writer, event, "frame", None);
        }
    }

    fn record(&self, bytes: &[u8], outbound: bool) {
        let Some(writer) = flight() else { return };
        let mut event = self.event(if outbound {
            "wire.ws.outbound"
        } else {
            "wire.ws.inbound"
        });
        event.attrs["bytes"] = json!(bytes.len());
        let Some(mut frame) =
            crate::rpc::parse_frame(bytes).filter(|frame| frame.is_object() || frame.is_array())
        else {
            event.attrs["frame_type"] = json!("malformed");
            event.severity = Severity::Error;
            event.pin = Some(PinReason::ParseError);
            emit_payload(&writer, event, "frame", None);
            return;
        };
        let mut frames = lock(&self.frames);
        let has_ticket = capture_content(&writer)
            && frames
                .ticket
                .as_ref()
                .is_some_and(|ticket| has_literal(&frame, ticket));
        match &mut frame {
            Value::Array(items) => {
                event.attrs["frame_type"] = json!("batch");
                for item in items {
                    if !item.is_object() {
                        *item = json!(REDACTED);
                    } else {
                        let (_, frame_type) = frames.inspect(item, outbound);
                        if frame_type == "error" {
                            event.severity = Severity::Error;
                        }
                    }
                }
            }
            _ => {
                let (method, frame_type) = frames.inspect(&mut frame, outbound);
                event.attrs["frame_type"] = json!(frame_type);
                if frame_type == "error" {
                    event.severity = Severity::Error;
                }
                if let Some(method) = method.filter(|method| {
                    !frames
                        .ticket
                        .as_ref()
                        .is_some_and(|ticket| method.contains(ticket.as_str()))
                        && (!flight_content_hidden()
                            || method == "event"
                            || match frame_type {
                                "request" | "notification" => outbound,
                                "reply" | "error" => !outbound,
                                _ => false,
                            })
                }) {
                    event.attrs["method"] = json!(method);
                }
                event.request_id = frame.get("id").and_then(|id| match id {
                    Value::Number(n) => Some(n.to_string()),
                    Value::String(s)
                        if !flight_content_hidden()
                            && !frames
                                .ticket
                                .as_ref()
                                .is_some_and(|ticket| s.contains(ticket.as_str())) =>
                    {
                        Some(s.clone())
                    }
                    _ => None,
                });
            }
        }
        let payload = if capture_content(&writer) && !has_ticket {
            frames
                .redactor
                .redact_decoded(frame, outbound)
                .frame
                .map(|frame| (frame, bytes.len()))
        } else {
            // Metadata and suppressed frames still advance server-request correlation.
            if outbound {
                frames.redactor.forget_answers(&frame);
            } else {
                frames.redactor.learn(&frame);
            }
            None
        };
        emit_payload(&writer, event, "frame", payload);
    }
}

impl FlightFrames {
    /// Correlate replies before masking bodies. The map belongs to one socket generation.
    fn inspect(&mut self, frame: &mut Value, outbound: bool) -> (Option<String>, &'static str) {
        let Some(object) = frame.as_object_mut() else {
            return (None, "unknown");
        };
        if let Some(method) = object
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_owned)
        {
            if outbound && let Some(id) = object.get("id").filter(|id| !id.is_null()) {
                self.calls.remember(id, &method);
            }
            if outbound
                && matches!(
                    method.as_str(),
                    "prompt.submit" | "prompt.replace_queued" | "groups.send"
                )
                && object
                    .get("params")
                    .and_then(|params| {
                        params
                            .get("text")
                            .or_else(|| params.pointer("/payload/text"))
                    })
                    .and_then(Value::as_str)
                    .is_some_and(|text| text.starts_with(' '))
            {
                hide_flight_content();
            }
            if method == "shell.exec"
                && let Some(params) = object.get_mut("params")
            {
                *params = json!(REDACTED);
            }
            let kind = if object.get("id").is_some_and(|id| !id.is_null()) {
                "request"
            } else {
                "notification"
            };
            return (Some(method), kind);
        }
        if object.contains_key("result") || object.contains_key("error") {
            let method = object.get("id").and_then(|id| {
                if outbound {
                    self.redactor.server_method(id).map(str::to_owned)
                } else {
                    self.calls.take(id)
                }
            });
            // Sensitive operations can echo inputs under unlabelled `result` or `error` fields.
            if method
                .as_deref()
                .is_some_and(|method| method == "shell.exec" || deny_keys(method).is_some())
                && let Some(result) = object.get_mut("result")
                && !matches!(
                    method.as_deref(),
                    Some(
                        "session.create"
                            | "session.resume"
                            | "prompt.submit"
                            | "prompt.replace_queued"
                    )
                )
            {
                *result = json!(REDACTED);
            }
            if let Some(error) = object.get_mut("error") {
                *error =
                    json!({"code": error.get("code").and_then(Value::as_i64), "message": REDACTED});
            }
            let kind = if object.contains_key("error") {
                "error"
            } else {
                "reply"
            };
            return (method, kind);
        }
        (None, "unknown")
    }
}

/// The gateway build identifiers that `identify` reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewayIdentity {
    pub code_version: String,
    pub code_sha: String,
}

/// What the header records and how a recording is processed.
#[derive(Clone, Default)]
pub struct RecorderOptions {
    pub endpoint: String,
    pub subprotocols: Vec<String>,
    pub gateway: Option<GatewayIdentity>,
    pub scenario: Option<String>,
    pub expected_statuses: Vec<String>,
    pub substitutions: Vec<(String, String)>,
    /// Frames the queue holds before it drops; `None` means 4,096.
    pub queue_capacity: Option<usize>,
}

impl std::fmt::Debug for RecorderOptions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut substitutions = self.substitutions.clone();
        substitutions.sort_by_key(|(needle, _)| std::cmp::Reverse(needle.chars().count()));
        let mut endpoint = redact_url(&self.endpoint);
        for (needle, replacement) in &substitutions {
            if needle.chars().count() >= 4 {
                endpoint = endpoint.replace(needle, replacement);
            }
        }
        let protocols: Vec<_> = self
            .subprotocols
            .iter()
            .filter(|protocol| !protocol.starts_with(TICKET_PREFIX))
            .collect();
        let pairs = self
            .substitutions
            .iter()
            .map(|(_, replacement)| format!("<redacted> -> {replacement}"))
            .collect::<Vec<_>>()
            .join(", ");
        formatter
            .debug_struct("RecorderOptions")
            .field("endpoint", &endpoint)
            .field("subprotocols", &protocols)
            .field("gateway", &self.gateway)
            .field("scenario", &self.scenario)
            .field("expected_statuses", &self.expected_statuses)
            .field("substitutions", &format_args!("[{pairs}]"))
            .field("queue_capacity", &self.queue_capacity)
            .finish()
    }
}

/// What `finish` reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordSummary {
    pub frames: usize,
    pub redactions: usize,
    pub dropped: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RecordError {
    #[error("the recording file already exists")]
    AlreadyExists,
    #[error("a substitution needle is shorter than four characters")]
    NeedleTooShort,
    #[error("recording failed: {0:?}")]
    Io(std::io::ErrorKind),
}

impl From<std::io::Error> for RecordError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.kind())
    }
}

/// A cheap, cloneable handle on one recording.
#[derive(Debug, Clone)]
pub struct Recorder {
    shared: Arc<Shared>,
}

#[derive(Clone, Copy)]
enum Direction {
    In,
    Out,
}

struct Item {
    direction: Direction,
    generation: u64,
    at: Instant,
    text: String,
}

/// What the writer thread counted.
struct Written {
    frames: usize,
    redactions: usize,
}

struct Shared {
    /// `None` once the recording is finished; every clone then records nothing.
    sender: Mutex<Option<SyncSender<Item>>>,
    /// Frames not queued because the queue was full.
    dropped: Arc<AtomicUsize>,
    /// Set by the writer when a write failed.
    stopped: Arc<AtomicBool>,
    worker: Mutex<Option<JoinHandle<Result<Written, RecordError>>>>,
    outcome: Mutex<Option<Result<RecordSummary, RecordError>>>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Recorder")
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl Shared {
    /// Close the queue for every clone, wait for the writer, and keep the outcome.
    fn finish(&self) -> Result<RecordSummary, RecordError> {
        let mut outcome = lock(&self.outcome);
        if let Some(done) = outcome.as_ref() {
            return done.clone();
        }
        lock(&self.sender).take();
        let worker = lock(&self.worker).take();
        let result = match worker.map(JoinHandle::join) {
            Some(Ok(Ok(written))) => Ok(RecordSummary {
                frames: written.frames,
                redactions: written.redactions,
                dropped: self.dropped.load(Ordering::SeqCst),
            }),
            Some(Ok(Err(error))) => Err(error),
            Some(Err(_)) | None => Err(RecordError::Io(std::io::ErrorKind::Other)),
        };
        *outcome = Some(result.clone());
        result
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Header<'a> {
    kind: &'static str,
    version: u32,
    started_at: String,
    endpoint: String,
    subprotocols: Vec<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gateway: Option<HeaderGateway<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scenario: Option<&'a str>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    expected_statuses: &'a [String],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HeaderGateway<'a> {
    code_version: &'a str,
    code_sha: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FrameRecord<'a> {
    kind: &'static str,
    seq: u64,
    t_ms: u64,
    generation: u64,
    dir: &'static str,
    frame: &'a Option<Value>,
    #[serde(skip_serializing_if = "<[RedactionEntry]>::is_empty")]
    redactions: Vec<RedactionEntry<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parse_error: Option<&'a str>,
}

#[derive(Serialize)]
struct RedactionEntry<'a> {
    path: &'a str,
    reason: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DroppedRecord {
    kind: &'static str,
    seq: u64,
    t_ms: u64,
    count: usize,
}

impl Recorder {
    /// Create `path` (never overwriting it, private to its owner) and write the header.
    pub fn create(path: &Path, options: RecorderOptions) -> Result<Recorder, RecordError> {
        let redactor = Redactor::new(options.substitutions.clone())?;
        let mut open = OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o600);
        }
        let file = open.open(path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                RecordError::AlreadyExists
            } else {
                RecordError::from(error)
            }
        })?;
        Self::start(file, options, redactor)
    }

    /// Record into any writer. The header is written before this returns.
    pub fn from_writer<W: Write + Send + 'static>(
        writer: W,
        options: RecorderOptions,
    ) -> Result<Recorder, RecordError> {
        let redactor = Redactor::new(options.substitutions.clone())?;
        Self::start(writer, options, redactor)
    }

    fn start<W: Write + Send + 'static>(
        mut writer: W,
        options: RecorderOptions,
        redactor: Redactor,
    ) -> Result<Recorder, RecordError> {
        let created = Instant::now();
        let header = Header {
            kind: "header",
            version: FRAME_LOG_VERSION,
            started_at: started_at(),
            endpoint: redactor.substitute(&redact_url(&options.endpoint)),
            subprotocols: options
                .subprotocols
                .iter()
                .map(String::as_str)
                .filter(|protocol| !protocol.starts_with(TICKET_PREFIX))
                .collect(),
            gateway: options.gateway.as_ref().map(|gateway| HeaderGateway {
                code_version: &gateway.code_version,
                code_sha: &gateway.code_sha,
            }),
            scenario: options.scenario.as_deref(),
            expected_statuses: &options.expected_statuses,
        };
        write_line(&mut writer, &header)?;

        let capacity = options
            .queue_capacity
            .unwrap_or(DEFAULT_QUEUE_CAPACITY)
            .max(1);
        let (sender, receiver) = mpsc::sync_channel(capacity);
        let dropped = Arc::new(AtomicUsize::new(0));
        let stopped = Arc::new(AtomicBool::new(false));
        let mut thread = WriterThread {
            writer,
            redactor,
            created,
            seq: 0,
            last_t_ms: 0,
            dropped_written: 0,
            dropped: Arc::clone(&dropped),
            stopped: Arc::clone(&stopped),
            written: Written {
                frames: 0,
                redactions: 0,
            },
        };
        let worker = std::thread::Builder::new()
            .name("frame-recorder".to_owned())
            .spawn(move || thread.run(receiver))?;
        Ok(Recorder {
            shared: Arc::new(Shared {
                sender: Mutex::new(Some(sender)),
                dropped,
                stopped,
                worker: Mutex::new(Some(worker)),
                outcome: Mutex::new(None),
            }),
        })
    }

    /// Queue a frame read from the gateway. Never blocks.
    pub fn record_inbound(&self, generation: u64, text: &str) {
        self.record(Direction::In, generation, text);
    }

    /// Queue a frame written to the gateway. Never blocks.
    pub fn record_outbound(&self, generation: u64, text: &str) {
        self.record(Direction::Out, generation, text);
    }

    fn record(&self, direction: Direction, generation: u64, text: &str) {
        if self.shared.stopped.load(Ordering::SeqCst) {
            return;
        }
        let sender = lock(&self.shared.sender);
        let Some(sender) = sender.as_ref() else {
            return;
        };
        let item = Item {
            direction,
            generation,
            at: Instant::now(),
            text: text.to_owned(),
        };
        if let Err(TrySendError::Full(_)) = sender.try_send(item) {
            self.shared.dropped.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Close the queue for every clone, write what is pending, and report.
    pub fn finish(self) -> Result<RecordSummary, RecordError> {
        self.shared.finish()
    }
}

struct WriterThread<W> {
    writer: W,
    redactor: Redactor,
    created: Instant,
    seq: u64,
    last_t_ms: u64,
    dropped_written: usize,
    dropped: Arc<AtomicUsize>,
    stopped: Arc<AtomicBool>,
    written: Written,
}

impl<W: Write> WriterThread<W> {
    fn run(&mut self, receiver: Receiver<Item>) -> Result<Written, RecordError> {
        let result = self.drain(&receiver);
        if result.is_err() {
            self.stopped.store(true, Ordering::SeqCst);
        }
        // Dropping the receiver makes every later send fail without counting as a drop.
        drop(receiver);
        result.map(|()| Written {
            frames: self.written.frames,
            redactions: self.written.redactions,
        })
    }

    fn drain(&mut self, receiver: &Receiver<Item>) -> Result<(), RecordError> {
        while let Ok(item) = receiver.recv() {
            self.write_dropped(item.at)?;
            self.write_frame(item)?;
        }
        // The queue is closed: no frame follows, so a pending drop is written now.
        self.write_dropped(Instant::now())
    }

    fn t_ms(&mut self, at: Instant) -> u64 {
        let elapsed = at.saturating_duration_since(self.created).as_millis();
        let t_ms = u64::try_from(elapsed)
            .unwrap_or(u64::MAX)
            .max(self.last_t_ms);
        self.last_t_ms = t_ms;
        t_ms
    }

    fn write_dropped(&mut self, at: Instant) -> Result<(), RecordError> {
        let total = self.dropped.load(Ordering::SeqCst);
        let count = total.saturating_sub(self.dropped_written);
        if count == 0 {
            return Ok(());
        }
        self.seq += 1;
        let record = DroppedRecord {
            kind: "dropped",
            seq: self.seq,
            t_ms: self.t_ms(at),
            count,
        };
        write_line(&mut self.writer, &record)?;
        self.dropped_written = total;
        Ok(())
    }

    fn write_frame(&mut self, item: Item) -> Result<(), RecordError> {
        let redacted = match item.direction {
            Direction::In => self.redactor.redact_inbound(&item.text),
            Direction::Out => self.redactor.redact_outbound(&item.text),
        };
        drop(item.text);
        self.seq += 1;
        let record = FrameRecord {
            kind: "frame",
            seq: self.seq,
            t_ms: self.t_ms(item.at),
            generation: item.generation,
            dir: match item.direction {
                Direction::In => "in",
                Direction::Out => "out",
            },
            frame: &redacted.frame,
            redactions: redacted
                .redactions
                .iter()
                .map(|Redaction { path, reason }| RedactionEntry { path, reason })
                .collect(),
            parse_error: redacted.parse_error.as_deref(),
        };
        write_line(&mut self.writer, &record)?;
        self.written.frames += 1;
        self.written.redactions += redacted.redactions.len();
        Ok(())
    }
}

/// One JSON line, written in one call and flushed.
fn write_line<W: Write, T: Serialize>(writer: &mut W, record: &T) -> Result<(), RecordError> {
    let mut line =
        serde_json::to_vec(record).map_err(|_| RecordError::Io(std::io::ErrorKind::InvalidData))?;
    line.push(b'\n');
    writer.write_all(&line)?;
    writer.flush()?;
    Ok(())
}

/// Now, as ISO 8601 in UTC with milliseconds.
fn started_at() -> String {
    let now = time::OffsetDateTime::now_utc();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second(),
        now.millisecond()
    )
}
