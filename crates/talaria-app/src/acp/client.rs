//! Standard input/output transport and decoding for agent sessions.

use std::collections::VecDeque;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use talaria_core::fleet::acp::{AcpMapping, AcpSessionKey, AcpUpdate};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use super::{AcpAgentEntry, AcpError};
use crate::child_flight::{ProcessCapture, Stream};

const HANDSHAKE: Duration = Duration::from_secs(10);
const EXIT_GRACE: Duration = Duration::from_secs(2);
/// An agent may be busy and read again later, so this only leads to a note.
#[cfg(not(test))]
pub(crate) const UNREAD_NOTE: Duration = Duration::from_secs(60);
#[cfg(test)]
pub(crate) const UNREAD_NOTE: Duration = Duration::from_secs(2);
const STDERR_LIMIT: usize = 64 * 1024;

/// Whether the agent takes what is written to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    Read,
    /// It has taken nothing for [`UNREAD_NOTE`], and more is waiting.
    Unread,
    /// It cannot be written to any more.
    Broken,
}

pub(crate) struct Transport {
    child: Child,
    /// Messages for the task that writes them, so an agent that does not read holds up nothing.
    outbox: Option<mpsc::UnboundedSender<Vec<u8>>>,
    pub input: watch::Receiver<Input>,
    writer: JoinHandle<()>,
    output: BufReader<ChildStdout>,
    read_buffer: Vec<u8>,
    pub stderr: watch::Receiver<String>,
    flight: Option<ProcessCapture>,
    stdout_bytes: usize,
    stderr_bytes: Arc<AtomicUsize>,
}

pub(crate) struct Initialization {
    pub agent_name: String,
    pub auth_methods: Vec<Value>,
}

impl Transport {
    pub async fn launch(
        entry: &AcpAgentEntry,
        powers: bool,
    ) -> Result<(Self, Initialization), AcpError> {
        let mut child = Command::new(&entry.command)
            .args(&entry.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| {
                AcpError(format!(
                    "Could not start {}: {}",
                    entry.display_name,
                    error.kind()
                ))
            })?;
        let flight = ProcessCapture::spawned("acp", "acp_agent", child.id());
        let input = child
            .stdin
            .take()
            .ok_or_else(|| AcpError("Agent input is unavailable.".into()))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| AcpError("Agent output is unavailable.".into()))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| AcpError("Agent diagnostics are unavailable.".into()))?;
        let (sender, receiver) = watch::channel(String::new());
        let stderr_bytes = Arc::new(AtomicUsize::new(0));
        tokio::spawn(capture_stderr(stderr, sender, stderr_bytes.clone()));
        let (outbox, messages) = mpsc::unbounded_channel();
        let (input_sender, input_state) = watch::channel(Input::Read);
        let writer = tokio::spawn(write_input(input, messages, input_sender));
        let mut transport = Self {
            child,
            outbox: Some(outbox),
            input: input_state,
            writer,
            output: BufReader::new(output),
            read_buffer: Vec::new(),
            stderr: receiver,
            flight,
            stdout_bytes: 0,
            stderr_bytes,
        };
        let initialized = async {
            transport.send(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
                "protocolVersion":1,
                "clientInfo":{"name":"talaria","version":env!("CARGO_PKG_VERSION")},
                "clientCapabilities":{"fs":{"readTextFile":powers && entry.allow_fs,"writeTextFile":powers && entry.allow_fs},"terminal":powers && entry.allow_terminal}
            }}))?;
            loop {
                let response = transport
                    .read()
                    .await?
                    .ok_or_else(|| AcpError("Agent exited during initialization.".into()))?;
                if response.get("id") != Some(&json!(1)) {
                    continue;
                }
                if let Some(error) = response.get("error") {
                    return Err(AcpError(format!(
                        "Agent initialization failed: {}",
                        safe_text(error["message"].as_str().unwrap_or("refused"))
                    )));
                }
                let result = response
                    .get("result")
                    .filter(|value| value.is_object())
                    .ok_or_else(|| AcpError("Malformed agent initialization response.".into()))?;
                let version = result
                    .get("protocolVersion")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| AcpError("Agent did not provide a protocol version.".into()))?;
                if version != 1 {
                    return Err(AcpError(format!(
                        "Agent protocol version {version} does not match offered version 1."
                    )));
                }
                let name = result
                    .pointer("/agentInfo/name")
                    .and_then(Value::as_str)
                    .filter(|name| !name.is_empty())
                    .unwrap_or(&entry.display_name);
                let methods = result
                    .get("authMethods")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                return Ok(Initialization {
                    agent_name: safe_text(name),
                    auth_methods: methods,
                });
            }
        };
        let deadline = if powers {
            HANDSHAKE
        } else {
            HANDSHAKE - EXIT_GRACE
        };
        match tokio::time::timeout(deadline, initialized).await {
            Ok(Ok(init)) => Ok((transport, init)),
            Ok(Err(mut error)) => {
                let tail = transport.last_words().await;
                if !tail.is_empty() {
                    error.0.push_str(&format!(" ({tail})"));
                }
                Err(error)
            }
            Err(_) => {
                let tail = transport.last_words().await;
                let detail = if tail.is_empty() {
                    String::new()
                } else {
                    format!(" ({tail})")
                };
                Err(AcpError(format!("Agent initialization timed out.{detail}")))
            }
        }
    }

    /// Hand a message to the task that writes to the agent, without waiting for the agent.
    pub fn send(&mut self, value: &Value) -> Result<(), AcpError> {
        let outbox = self
            .outbox
            .as_ref()
            .ok_or_else(|| AcpError("Agent input is closed.".into()))?;
        let mut bytes = serde_json::to_vec(value)
            .map_err(|_| AcpError("Could not encode agent message.".into()))?;
        bytes.push(b'\n');
        outbox
            .send(bytes)
            .map_err(|_| AcpError("Could not write to agent.".into()))?;
        if let Some(flight) = &self.flight {
            record_exchange(flight, "wire.acp.outbound", value);
        }
        Ok(())
    }

    pub async fn read(&mut self) -> Result<Option<Value>, AcpError> {
        let result = read_output(
            &mut self.output,
            &mut self.read_buffer,
            &mut self.stdout_bytes,
            self.flight.as_ref(),
        )
        .await?;
        if let (Some(flight), Some(value)) = (&self.flight, &result) {
            record_exchange(flight, "wire.acp.inbound", value);
        }
        Ok(result)
    }

    pub async fn wait(&mut self) -> std::io::Result<ExitStatus> {
        let status = self.child.wait().await?;
        self.record_exit(Some(status), !status.success());
        Ok(status)
    }

    pub async fn terminate(&mut self) {
        self.outbox.take();
        if tokio::time::timeout(EXIT_GRACE, self.wait()).await.is_err() {
            if let Some(flight) = &self.flight {
                flight.stop("SIGKILL", "shutdown");
            }
            let _ = self.child.kill().await;
            let status = self.child.wait().await.ok();
            self.record_exit(status, false);
        }
    }

    /// End the agent and return its diagnostics up to the last line. They are read by a task of
    /// its own, which can still be behind when the process is gone. A program the agent started
    /// may hold the stream open, so the wait ends with the grace given to the agent.
    async fn last_words(&mut self) -> String {
        let deadline = tokio::time::Instant::now() + EXIT_GRACE;
        self.terminate().await;
        let ended = async { while self.stderr.changed().await.is_ok() {} };
        let _ = tokio::time::timeout_at(deadline, ended).await;
        self.stderr.borrow().clone()
    }

    fn record_exit(&mut self, status: Option<ExitStatus>, crashed: bool) {
        if let Some(flight) = self.flight.take() {
            flight.exited(
                status.and_then(|status| status.code()),
                crashed,
                Stream::counted(
                    self.stdout_bytes + self.read_buffer.len() + self.output.buffer().len(),
                ),
                Stream::counted(self.stderr_bytes.load(Ordering::Relaxed)),
            );
        }
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        // A program that the agent started can keep the pipe open, and the task would then wait
        // for a reader for ever.
        self.writer.abort();
        if self.flight.is_none() {
            return;
        }
        let status = self.child.try_wait().ok().flatten();
        if let Some(flight) = &self.flight
            && status.is_none()
        {
            flight.stop("SIGKILL", "drop");
        }
        self.record_exit(status, status.is_some_and(|status| !status.success()));
    }
}

fn record_exchange(flight: &ProcessCapture, direction: &'static str, value: &Value) {
    let request_id = value.get("id").and_then(|id| match id {
        Value::Number(id) => Some(id.to_string()),
        Value::String(id) if id.len() <= 1024 => {
            Some(flight_recorder::FlightRedactor::blob(id).digest())
        }
        _ => None,
    });
    // Prompt, tool, filesystem and terminal content is arbitrary in both directions.
    let mut message = json!({ "jsonrpc": "2.0" });
    if let Some(method) = value.get("method").and_then(Value::as_str) {
        message["method"] = match method {
            "initialize"
            | "authenticate"
            | "session/new"
            | "session/prompt"
            | "session/cancel"
            | "session/close"
            | "session/update"
            | "session/request_permission"
            | "fs/read_text_file"
            | "fs/write_text_file"
            | "terminal/create"
            | "terminal/output"
            | "terminal/wait_for_exit"
            | "terminal/kill"
            | "terminal/release" => method,
            _ => "extension",
        }
        .into();
    }
    for field in ["params", "result", "error"] {
        if value.get(field).is_some() {
            message[field] = json!({});
            if let Some(version) = value[field]["protocolVersion"].as_u64() {
                message[field]["protocolVersion"] = version.into();
            }
        }
    }
    if let Some(code) = value.pointer("/error/code").and_then(Value::as_i64) {
        message["error"]["code"] = code.into();
    }
    flight.acp_message(direction, request_id, message);
}

/// Write the messages in order, until there are no more or the agent cannot be written to. Its
/// input is closed at the end.
async fn write_input<W: AsyncWrite + Unpin>(
    mut input: W,
    mut messages: mpsc::UnboundedReceiver<Vec<u8>>,
    state: watch::Sender<Input>,
) {
    while let Some(message) = messages.recv().await {
        let mut rest = message.as_slice();
        while !rest.is_empty() {
            let write = input.write(rest);
            tokio::pin!(write);
            let written = match tokio::time::timeout(UNREAD_NOTE, &mut write).await {
                Ok(written) => written,
                Err(_) => {
                    state.send_replace(Input::Unread);
                    write.await
                }
            };
            match written {
                Ok(count) if count > 0 => rest = &rest[count..],
                _ => {
                    state.send_replace(Input::Broken);
                    return;
                }
            }
            state.send_if_modified(|state| std::mem::replace(state, Input::Read) != Input::Read);
        }
        if input.flush().await.is_err() {
            state.send_replace(Input::Broken);
            return;
        }
    }
}

async fn read_output<R: AsyncBufRead + Unpin>(
    output: &mut R,
    pending: &mut Vec<u8>,
    stdout_bytes: &mut usize,
    flight: Option<&ProcessCapture>,
) -> Result<Option<Value>, AcpError> {
    const MAX_FRAME: usize = 4 * 1024 * 1024;
    let count = output
        .take((MAX_FRAME + 1 - pending.len()) as u64)
        .read_until(b'\n', pending)
        .await
        .map_err(|_| AcpError("Could not read agent output.".into()))?;
    if count == 0 && pending.is_empty() {
        return Ok(None);
    }
    let value = if pending.len() <= MAX_FRAME && pending.last() == Some(&b'\n') {
        serde_json::from_slice::<Value>(pending).ok()
    } else {
        None
    };
    let Some(value) =
        value.filter(|value| value.get("jsonrpc").and_then(Value::as_str) == Some("2.0"))
    else {
        if let Some(flight) = flight {
            flight.acp_parse_error();
        }
        if pending.len() > MAX_FRAME {
            return Err(AcpError("Agent message is too large.".into()));
        }
        return Err(AcpError("Agent sent malformed protocol output.".into()));
    };
    *stdout_bytes = stdout_bytes.saturating_add(pending.len());
    pending.clear();
    Ok(Some(value))
}

async fn capture_stderr(
    mut stream: tokio::process::ChildStderr,
    sender: watch::Sender<String>,
    flight_bytes: Arc<AtomicUsize>,
) {
    let mut chunk = [0u8; 4096];
    let mut pending = Vec::new();
    let mut tail: VecDeque<String> = VecDeque::new();
    let mut bytes = 0usize;
    let mut too_long = false;
    loop {
        let count = stream.read(&mut chunk).await.unwrap_or_default();
        flight_bytes.fetch_add(count, Ordering::Relaxed);
        for byte in &chunk[..count] {
            if *byte == b'\n' {
                let line = if too_long {
                    "[oversized agent diagnostic]".to_owned()
                } else {
                    safe_text(&String::from_utf8_lossy(&pending))
                };
                pending.clear();
                too_long = false;
                if !line.is_empty() {
                    bytes += line.len() + 1;
                    tail.push_back(line);
                    while bytes > STDERR_LIMIT {
                        if let Some(old) = tail.pop_front() {
                            bytes = bytes.saturating_sub(old.len() + 1);
                        } else {
                            break;
                        }
                    }
                    sender.send_replace(tail.iter().cloned().collect::<Vec<_>>().join("\n"));
                }
            } else if pending.len() < STDERR_LIMIT && !too_long {
                pending.push(*byte);
            } else {
                pending.clear();
                too_long = true;
            }
        }
        if count == 0 {
            if !pending.is_empty() || too_long {
                let line = if too_long {
                    "[oversized agent diagnostic]".to_owned()
                } else {
                    safe_text(&String::from_utf8_lossy(&pending))
                };
                if !line.is_empty() {
                    bytes += line.len() + 1;
                    tail.push_back(line);
                    while bytes > STDERR_LIMIT {
                        if let Some(old) = tail.pop_front() {
                            bytes = bytes.saturating_sub(old.len() + 1);
                        } else {
                            break;
                        }
                    }
                    sender.send_replace(tail.iter().cloned().collect::<Vec<_>>().join("\n"));
                }
            }
            break;
        }
    }
}

/// Whether text holds anything shaped like a credential: a sensitive name before `=` or `:`, or
/// a token shape the secret scan knows.
pub(crate) fn holds_credential(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let sensitive = [
        "password=",
        "password:",
        "secret=",
        "secret:",
        "token=",
        "token:",
        "authorization:",
    ]
    .iter()
    .any(|key| lower.contains(key))
        || lower.split_inclusive(['=', ':']).any(|part| {
            let Some(prefix) = part.strip_suffix(['=', ':']) else {
                return false;
            };
            let prefix = prefix.trim_end().trim_end_matches(['\'', '"']);
            let key = prefix
                .rsplit(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_' && ch != '-')
                .next()
                .unwrap_or_default();
            hermes_client::redact::is_suspicious_key(key)
        });
    sensitive || !hermes_client::redact::scan_for_secrets(text).is_empty()
}

pub(crate) fn safe_text(text: &str) -> String {
    if holds_credential(text) {
        "[redacted]".into()
    } else {
        talaria_core::text::sanitize(text).into_owned()
    }
}

pub(crate) fn decode_update(key: &AcpSessionKey, update: &Value) -> Vec<AcpUpdate> {
    let kind = update
        .get("sessionUpdate")
        .and_then(Value::as_str)
        .unwrap_or("missing");
    let string = |name: &str| update.get(name).and_then(Value::as_str).map(str::to_owned);
    let key = key.clone();
    let one = match kind {
        "user_message_chunk" | "agent_message_chunk" => update
            .pointer("/content/text")
            .and_then(Value::as_str)
            .map(|text| AcpUpdate::MessageChunk {
                key,
                text: text.into(),
            }),
        "agent_thought_chunk" => {
            update
                .pointer("/content/text")
                .and_then(Value::as_str)
                .map(|text| AcpUpdate::ThoughtChunk {
                    key,
                    text: text.into(),
                })
        }
        "tool_call" => string("toolCallId").map(|id| AcpUpdate::ToolCall {
            key,
            id,
            title: string("title").unwrap_or_default(),
        }),
        "tool_call_update" => string("toolCallId").map(|id| AcpUpdate::ToolCallPatch {
            key,
            id,
            title: string("title"),
            body: update.get("content").map(content_text),
            status: string("status"),
        }),
        "plan" => Some(AcpUpdate::Plan {
            key,
            summary: update
                .get("entries")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.get("content").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default(),
        }),
        "available_commands_update" => Some(AcpUpdate::AvailableCommands {
            key,
            names: update
                .get("availableCommands")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| {
                            item.get("name").and_then(Value::as_str).map(str::to_owned)
                        })
                        .collect()
                })
                .unwrap_or_default(),
        }),
        "current_mode_update" => string("currentModeId").map(|name| AcpUpdate::Mode { key, name }),
        "session_info_update" => string("title").map(|title| AcpUpdate::SessionInfo { key, title }),
        "usage_update" => Some(AcpUpdate::UsageFields {
            key,
            used: update.get("used").and_then(Value::as_u64),
            size: update.get("size").and_then(Value::as_u64),
            cost_amount: update.pointer("/cost/amount").and_then(Value::as_f64),
            cost_currency: update
                .pointer("/cost/currency")
                .and_then(Value::as_str)
                .map(str::to_owned),
        }),
        "notice" => Some(AcpUpdate::Notice {
            key,
            text: string("message").unwrap_or_default(),
        }),
        "session_compaction" | "session_compacted" | "compaction" => Some(AcpUpdate::Compaction {
            key,
            text: String::new(),
        }),
        "config_option_update" => {
            return update
                .get("configOptions")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|item| {
                    if item.get("category").and_then(Value::as_str) != Some("model") {
                        return None;
                    }
                    let current = item.get("currentValue").and_then(Value::as_str)?;
                    let label = item
                        .get("options")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .find(|option| option.get("value").and_then(Value::as_str) == Some(current))
                        .and_then(|option| option.get("name").and_then(Value::as_str))
                        .unwrap_or(current);
                    Some(AcpUpdate::ConfigOption {
                        key: key.clone(),
                        name: "model".into(),
                        value: label.into(),
                    })
                })
                .collect();
        }
        _ => Some(AcpUpdate::Unknown {
            key,
            kind: kind.into(),
        }),
    };
    one.into_iter().collect()
}

fn content_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(content_text)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(object) => object
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| object.get("content").map(content_text))
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// Replay protocol notifications from an operator-supplied recording.
pub fn replay_recording(recording: &str) -> Result<AcpMapping, AcpError> {
    let key = AcpSessionKey {
        agent_id: "replay".into(),
        session_id: "replay".into(),
    };
    let mut mapping = AcpMapping::default();
    mapping.start_turn();
    for line in recording.lines().filter(|line| !line.trim().is_empty()) {
        let item: Value = serde_json::from_str(line)
            .map_err(|_| AcpError("Malformed agent recording.".into()))?;
        let frame = item.get("frame").unwrap_or(&item);
        if frame.get("method").and_then(Value::as_str) == Some("session/update") {
            if let Some(update) = frame.pointer("/params/update") {
                for event in decode_update(&key, update) {
                    mapping.apply(event);
                }
            }
        } else if let Some(reason) = frame.pointer("/result/stopReason").and_then(Value::as_str) {
            mapping.finish(reason);
        }
    }
    Ok(mapping)
}

#[cfg(test)]
mod transport_tests {
    use super::{read_output, safe_text};
    use serde_json::json;
    use std::time::Duration;
    use tokio::io::{AsyncWriteExt, BufReader};

    #[tokio::test]
    async fn interrupted_read_retains_the_incomplete_frame() {
        let (mut writer, reader) = tokio::io::duplex(128);
        let mut reader = BufReader::new(reader);
        let mut pending = Vec::new();
        let mut bytes = 0;
        writer.write_all(b"{\"jsonrpc\":\"2.0\",").await.unwrap();
        assert!(
            tokio::time::timeout(
                Duration::from_millis(10),
                read_output(&mut reader, &mut pending, &mut bytes, None)
            )
            .await
            .is_err()
        );
        writer
            .write_all(b"\"id\":7,\"result\":{}}\n")
            .await
            .unwrap();
        assert_eq!(
            read_output(&mut reader, &mut pending, &mut bytes, None)
                .await
                .unwrap(),
            Some(json!({"jsonrpc":"2.0","id":7,"result":{}}))
        );
        assert!(pending.is_empty());
    }

    #[test]
    fn diagnostic_assignments_with_credential_keys_are_redacted() {
        assert_eq!(safe_text("api_key=example-value"), "[redacted]");
        assert_eq!(
            safe_text(r#"{"detail":"x","api_key":"example"}"#),
            "[redacted]"
        );
        assert_eq!(
            safe_text("diagnostic line, not protocol"),
            "diagnostic line, not protocol"
        );
    }
}

#[cfg(test)]
mod input_tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn only_input_that_is_not_read_at_all_is_noted() {
        // The agent's input holds four bytes until it reads them.
        let (writer, mut agent) = tokio::io::duplex(4);
        let (outbox, messages) = mpsc::unbounded_channel();
        let (sender, state) = watch::channel(Input::Read);
        let task = tokio::spawn(write_input(writer, messages, sender));
        outbox.send(b"0123456789ab".to_vec()).unwrap();
        let mut four = [0; 4];

        // Slow, but it reads.
        tokio::time::sleep(UNREAD_NOTE - Duration::from_secs(1)).await;
        agent.read_exact(&mut four).await.unwrap();
        tokio::time::sleep(UNREAD_NOTE - Duration::from_secs(1)).await;
        assert_eq!(*state.borrow(), Input::Read);

        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(*state.borrow(), Input::Unread);

        // It goes on where it stopped, and nothing is lost.
        let mut rest = [0; 8];
        agent.read_exact(&mut rest).await.unwrap();
        assert_eq!((&four, &rest), (b"0123", b"456789ab"));
        drop(outbox);
        task.await.unwrap();
        assert_eq!(*state.borrow(), Input::Read);
        assert_eq!(
            agent.read(&mut four).await.unwrap(),
            0,
            "the input is closed"
        );
    }

    #[tokio::test]
    async fn an_input_that_is_closed_is_reported() {
        let (writer, agent) = tokio::io::duplex(4);
        let (outbox, messages) = mpsc::unbounded_channel();
        let (sender, state) = watch::channel(Input::Read);
        drop(agent);
        outbox.send(b"0123".to_vec()).unwrap();
        write_input(writer, messages, sender).await;
        assert_eq!(*state.borrow(), Input::Broken);
        assert!(outbox.send(Vec::new()).is_err());
    }

    #[tokio::test]
    async fn the_writing_ends_with_the_agent_although_its_child_holds_the_input() {
        let entry = AcpAgentEntry {
            id: "agent".into(),
            display_name: "agent".into(),
            command: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                r#"read -r _
echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
exec 3<&0
sleep 60 <&3 &
exec sleep 60"#
                    .into(),
            ],
            allow_fs: false,
            allow_terminal: false,
            auth_method: None,
        };
        let (mut transport, _) = Transport::launch(&entry, false).await.unwrap();
        let long = "x".repeat(1024 * 1024);
        transport.send(&json!({ "long": long })).unwrap();
        let mut input = transport.input.clone();
        transport.terminate().await;
        drop(transport);
        let ended = async { while input.changed().await.is_ok() {} };
        tokio::time::timeout(Duration::from_secs(20), ended)
            .await
            .expect("the task still waits for a reader");
    }
}
