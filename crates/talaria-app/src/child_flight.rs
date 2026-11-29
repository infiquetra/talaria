//! Flight capture for local process lifecycles and their bounded output streams.

use std::sync::Arc;
use std::time::Instant;

use flight_recorder::{
    Event, FlightMode, FlightRedactor, FlightWriter, PinReason, RedactedBlob, Severity,
};
use serde_json::{Value, json};

const STREAM_CAP: usize = 256 * 1024;

/// A view over the bytes already read by the caller. The recorder never changes pipe limits.
#[derive(Clone, Copy, Default)]
pub struct Stream<'a> {
    bytes: &'a [u8],
    total: usize,
    stopped_early: bool,
}

impl<'a> Stream<'a> {
    /// Text from a pipe. A source-side cap may have stopped the pipe before its end.
    pub fn text(bytes: &'a [u8], stopped_early: bool) -> Self {
        Self {
            bytes,
            total: bytes.len(),
            stopped_early,
        }
    }

    /// A stream that can only be counted, such as binary audio or diagnostics with secrets.
    pub fn counted(total: usize) -> Self {
        Self {
            total,
            ..Self::default()
        }
    }

    fn truncated(self) -> bool {
        self.stopped_early || self.total > STREAM_CAP
    }

    fn attachment(self) -> Option<RedactedBlob> {
        let prefix = &self.bytes[..self.bytes.len().min(STREAM_CAP)];
        let prefix = if self.truncated() {
            // A token split by the cap could escape redaction. Keep only complete lines.
            &prefix[..=prefix.iter().rposition(|byte| *byte == b'\n')?]
        } else {
            prefix
        };
        if prefix.is_empty() {
            return None;
        }
        let text = std::str::from_utf8(prefix).ok()?;
        if text
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\r' | '\n' | '\t'))
        {
            return None;
        }
        let blob = FlightRedactor::blob(text);
        if blob.as_bytes().len() > STREAM_CAP {
            return Some(FlightRedactor::blob("[redacted]"));
        }
        Some(blob)
    }
}

/// The flight metadata for a child from successful spawn through exit.
pub struct ProcessCapture {
    writer: Arc<FlightWriter>,
    role: &'static str,
    id: String,
    started: Instant,
}

impl ProcessCapture {
    /// `program` is an integration label. Configured paths, arguments and environment stay private.
    pub fn spawned(role: &'static str, program: &'static str, pid: Option<u32>) -> Option<Self> {
        let writer = hermes_client::record::flight()?;
        let id = pid?.to_string();
        let mut event = Event::new("proc.spawn");
        event.attrs = json!({ "proc_id": id, "role": role, "program": program });
        writer.enqueue(FlightRedactor::event(event, writer.mode()));
        Some(Self {
            writer,
            role,
            id,
            started: Instant::now(),
        })
    }

    /// Record an initiated signal while the child is still owned by its runner.
    pub fn stop(&self, signal: &'static str, reason: &'static str) {
        record_stop(&self.writer, self.role, &self.id, signal, reason);
    }

    /// Record a signal from a separate owner, including synchronous cleanup.
    pub fn stop_for(role: &'static str, pid: u32, signal: &'static str, reason: &'static str) {
        if let Some(writer) = hermes_client::record::flight() {
            record_stop(&writer, role, &pid.to_string(), signal, reason);
        }
    }

    /// Record exit and pin an unexpected process failure.
    pub fn exited(self, code: Option<i32>, crashed: bool, stdout: Stream<'_>, stderr: Stream<'_>) {
        let mut event = Event::new("proc.exit");
        event.attrs = json!({
            "proc_id": self.id,
            "role": self.role,
            "exit_code": code,
            "duration_ms": self.started.elapsed().as_millis() as u64,
        });
        if crashed {
            event.pin = Some(PinReason::SubprocessCrash);
            event.severity = Severity::Error;
        }
        record_streams(&self.writer, event, stdout, stderr);
    }

    pub(crate) fn acp_message(&self, direction: &'static str, id: Option<String>, message: Value) {
        let mut event = Event::new(direction);
        event.request_id = id;
        event.attrs = json!({ "conn_id": self.id, "role": "acp", "message": message });
        if let Some(method) = message.get("method") {
            event.attrs["method"] = method.clone();
        }
        self.writer
            .enqueue(FlightRedactor::event(event, self.writer.mode()));
    }

    pub(crate) fn acp_parse_error(&self) {
        let mut event = Event::new("wire.acp.parse_error");
        event.attrs = json!({ "conn_id": self.id, "role": "acp" });
        event.pin = Some(PinReason::ParseError);
        event.severity = Severity::Error;
        self.writer
            .enqueue(FlightRedactor::event(event, self.writer.mode()));
    }
}

fn record_stop(
    writer: &FlightWriter,
    role: &'static str,
    id: &str,
    signal: &'static str,
    reason: &'static str,
) {
    let mut event = Event::new("proc.stop");
    event.attrs = json!({ "proc_id": id, "role": role, "signal": signal, "reason": reason });
    writer.enqueue(FlightRedactor::event(event, writer.mode()));
}

pub(crate) fn record_streams(
    writer: &FlightWriter,
    mut event: Event,
    stdout: Stream<'_>,
    stderr: Stream<'_>,
) {
    let mut attachments = Vec::new();
    for (name, stream) in [("stdout", stdout), ("stderr", stderr)] {
        event.attrs[format!("{name}_bytes")] = json!(stream.total.min(STREAM_CAP));
        event.attrs[format!("{name}_truncated")] = json!(stream.truncated());
        event.attrs[format!("{name}_total_bytes")] = json!(stream.total);
        if writer.mode() == FlightMode::Full
            && !hermes_client::record::flight_content_hidden()
            && let Some(blob) = stream.attachment()
        {
            event.attrs[format!("{name}_blob_index")] = json!(attachments.len());
            attachments.push(blob);
        }
    }
    let mut record = FlightRedactor::event(event, writer.mode());
    for blob in attachments {
        record = record.with_blob(blob);
    }
    writer.enqueue(record);
}
