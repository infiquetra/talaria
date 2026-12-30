//! The Agent Client Protocol bridge as seen by an editor and a Hermes gateway.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use capabilities_fixture::mock_gateway::{
    SESSION_ID, Seen, StandaloneGateway, recorded_create_snapshot, stream_tool_payloads,
};
use serde_json::{Value, json};

#[path = "../../talaria-app/tests/support/capabilities_fixture.rs"]
mod capabilities_fixture;
mod support;

const WAIT: Duration = Duration::from_secs(10);
const CWD: &str = "/work/proj";

struct Editor {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: Receiver<Vec<u8>>,
    stderr: PathBuf,
    frames: Vec<Value>,
}

impl Editor {
    fn spawn(home: &Path, mut command: Command) -> Self {
        let stderr = home.join("editor-stderr");
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(File::create(&stderr).expect("capture editor stderr"))
            .spawn()
            .expect("launch talaria acp serve");
        let stdin = child.stdin.take().expect("editor input pipe");
        let mut stdout = BufReader::new(child.stdout.take().expect("editor output pipe"));
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            loop {
                let mut line = Vec::new();
                if stdout
                    .read_until(b'\n', &mut line)
                    .expect("read editor output")
                    == 0
                {
                    break;
                }
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            stdin: Some(stdin),
            stdout: receiver,
            stderr,
            frames: Vec::new(),
        }
    }

    fn diagnostics(&self) -> String {
        fs::read_to_string(&self.stderr).expect("read editor stderr")
    }

    fn send_line(&mut self, line: &str) {
        let sent = writeln!(self.stdin.as_mut().expect("open editor input"), "{line}");
        assert!(
            sent.is_ok(),
            "writing editor input: {sent:?}; {}",
            self.diagnostics()
        );
    }

    fn send(&mut self, frame: Value) {
        self.send_line(&frame.to_string());
    }

    fn request(&mut self, id: u64, method: &str, params: Value) {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
    }

    fn close_input(&mut self) {
        self.stdin.take();
    }

    fn parse(&mut self, line: &[u8]) -> Value {
        let frame: Value = serde_json::from_slice(line).unwrap_or_else(|error| {
            panic!(
                "stdout does not carry a JSON-RPC frame: {error}; {:?}",
                String::from_utf8_lossy(line)
            )
        });
        assert_eq!(
            line.last(),
            Some(&b'\n'),
            "stdout frame lacks a newline: {frame}"
        );
        assert_eq!(frame["jsonrpc"], "2.0", "stdout frame: {frame}");
        if let Some(method) = frame["method"].as_str() {
            assert!(
                !method.starts_with("fs/") && !method.starts_with("terminal/"),
                "the bridge requested local editor powers: {frame}"
            );
        } else {
            assert!(
                frame.get("id").is_some(),
                "stdout response has no id: {frame}"
            );
            assert_ne!(
                frame.get("result").is_some(),
                frame.get("error").is_some(),
                "stdout response: {frame}"
            );
        }
        self.frames.push(frame.clone());
        frame
    }

    fn until(&mut self, description: &str, predicate: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + WAIT;
        loop {
            let line = self
                .stdout
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|error| {
                    panic!(
                        "waiting for {description}: {error}; stderr: {}; frames: {:?}",
                        self.diagnostics(),
                        self.frames
                    )
                });
            let frame = self.parse(&line);
            if predicate(&frame) {
                return frame;
            }
        }
    }

    fn response(&mut self, id: u64) -> Value {
        self.until(&format!("response to request {id}"), |frame| {
            frame.get("method").is_none() && frame["id"] == id
        })
    }

    fn result(&mut self, id: u64) -> Value {
        let frame = self.response(id);
        assert!(frame["result"].is_object(), "request {id} failed: {frame}");
        frame["result"].clone()
    }

    fn server_request(&mut self, method: &str) -> Value {
        self.until(method, |frame| {
            frame["method"] == method && frame.get("id").is_some()
        })
    }

    fn initialize(&mut self, elicitation: bool) {
        // ACP uses version 1 framing. The preview elicitation method is opt-in.
        let capabilities = if elicitation {
            json!({"elicitation": {"form": {}}})
        } else {
            json!({})
        };
        self.request(
            1,
            "initialize",
            json!({"protocolVersion": 1, "clientCapabilities": capabilities}),
        );
        let result = self.result(1);
        assert_eq!(result["protocolVersion"], 1);
        assert_eq!(result["agentCapabilities"]["loadSession"], true);
    }

    fn new_session(&mut self) -> Value {
        self.request(2, "session/new", json!({"cwd": CWD, "mcpServers": []}));
        self.result(2)
    }

    fn prompt(&mut self, id: u64, session_id: &str, text: &str) {
        self.request(
            id,
            "session/prompt",
            json!({
                "sessionId": session_id,
                "prompt": [{"type": "text", "text": text}],
            }),
        );
    }

    fn finish(&mut self) -> ExitStatus {
        // Leave stdin in its current state so fail-fast tests prove exit with a live editor pipe.
        let deadline = Instant::now() + WAIT;
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("wait for editor process") {
                break status;
            }
            assert!(
                Instant::now() < deadline,
                "talaria acp serve did not exit; {}",
                self.diagnostics()
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        // Read until the stdout pipe closes, including frames that followed the final response.
        loop {
            match self.stdout.recv_timeout(WAIT) {
                Ok(line) => {
                    self.parse(&line);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(error) => panic!("editor stdout did not close: {error}"),
            }
        }
        status
    }

    fn disconnect(&mut self) {
        self.close_input();
        assert!(self.finish().success(), "{}", self.diagnostics());
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Rig {
    gateway: StandaloneGateway,
    home: tempfile::TempDir,
}

impl Rig {
    fn new() -> Self {
        let home = tempfile::tempdir().expect("isolated editor home");
        let gateway = StandaloneGateway::start(home.path());
        gateway.set_session_create_descriptor(
            &["cli", "tui", "acp"],
            &[
                "source",
                "request_id",
                "cwd",
                "model",
                "provider",
                "reasoning",
            ],
        );
        Self { gateway, home }
    }

    fn home(&self) -> &Path {
        self.home.path()
    }

    fn flights(&self) -> PathBuf {
        self.home().join("flights")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = support::talaria(args, self.home());
        command
            .env("TALARIA_CONFIG_DIR", self.home())
            .env("TALARIA_FLIGHT_DIR", self.flights());
        command
    }

    fn editor(&self, elicitation: bool) -> Editor {
        let mut editor = Editor::spawn(
            self.home(),
            self.command(&["acp", "serve", "--profile", "fixture"]),
        );
        editor.initialize(elicitation);
        editor
    }

    fn seen(&self, method: &str, index: usize) -> Seen {
        self.gateway
            .wait_request(method, index, WAIT)
            .unwrap_or_else(|| panic!("Hermes never read {method} request {index}"))
    }

    fn complete(&self, admission: &str, outcome: &str, text: &str) {
        self.gateway.block_on(self.gateway.send_stream_event(
            "message.complete",
            admission,
            1,
            json!({
                "admission_id": admission,
                "content": text,
                "outcome": outcome,
                "status": if outcome == "cancelled" { "interrupted" } else { "complete" },
            }),
        ));
    }

    fn approval(&self, prompt_id: &str, timeout_s: f64) {
        self.gateway
            .block_on(self.gateway.approval_request_with(json!({
                "kind": "approval",
                "prompt_id": prompt_id,
                "execution_generation": 1,
                "command": "ls -a",
                "description": "List the fixture folder",
                "choices": ["once", "deny", "session", "always"],
                "timeout_s": timeout_s,
            })));
    }

    fn assert_decision(&self, index: usize, prompt_id: &str, choice: &str) {
        assert_eq!(
            self.seen("approval.respond", index).params,
            json!({
                "session_id": SESSION_ID,
                "execution_generation": 1,
                "prompt_id": prompt_id,
                "choice": choice,
            })
        );
    }

    fn request_from_gateway(&self, method: &str, params: Value) -> String {
        self.gateway
            .block_on(self.gateway.server_request_with(method, params))
    }

    fn reply_to_gateway(&self, id: &str) -> Seen {
        assert!(
            self.gateway
                .wait_until(WAIT, |mock| !mock.answers_for(id).is_empty()),
            "Hermes never received a reply to {id}"
        );
        let answers = self.gateway.answers_for(id);
        assert_eq!(answers.len(), 1, "Hermes received multiple replies to {id}");
        answers.into_iter().next().expect("one reply")
    }

    fn inspect_flight(&self, flight: &str) {
        let output = support::captured(
            self.command(&[
                "flight",
                "summary",
                flight,
                "--json",
                "--flight-dir",
                self.flights().to_str().unwrap(),
            ]),
            WAIT,
        );
        assert!(
            output.status.success(),
            "flight summary {flight}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let summary: Value = serde_json::from_slice(&output.stdout).expect("JSON flight summary");
        assert_eq!(summary["flight_id"], flight);
        assert!(
            summary["event_count"].as_u64().unwrap_or_default() > 0,
            "{summary}"
        );
        assert_eq!(summary["truncated_tail"], false);
    }
}

fn session_id(result: &Value) -> &str {
    result["sessionId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .expect("editor session id")
}

fn assert_metadata<'a>(result: &'a Value, hermes_id: &str) -> &'a str {
    let meta = result["_meta"].as_object().expect("bridge metadata");
    assert_eq!(meta.len(), 2, "unexpected bridge metadata: {meta:?}");
    assert_eq!(meta.get("hermes_session_id"), Some(&json!(hermes_id)));
    meta.get("flight_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .expect("flight id")
}

fn update<'a>(frame: &'a Value, session: &str) -> Option<&'a Value> {
    (frame["method"] == "session/update" && frame["params"]["sessionId"] == session)
        .then(|| &frame["params"]["update"])
}

fn chunk<'a>(frame: &'a Value, session: &str) -> Option<&'a str> {
    let update = update(frame, session)?;
    if update["sessionUpdate"] == "agent_message_chunk" && update["content"]["type"] == "text" {
        return update["content"]["text"].as_str();
    }
    None
}

fn completed_receipt(answer: &str) -> Value {
    json!({
        "admission_id": "adm-1", "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
        "sequence": 1, "status": "terminal", "outcome": "completed",
        "authority_epoch": 1, "execution_generation": 1,
        "result": {
            "completed": true, "failed": false, "partial": false, "interrupted": false,
            "final_response": answer,
        },
    })
}

fn select_permission(editor: &mut Editor, request: &Value, kind: &str) -> Value {
    let option = request["params"]["options"]
        .as_array()
        .expect("permission options")
        .iter()
        .find(|option| option["kind"] == kind)
        .expect("requested permission option");
    let option_id = option["optionId"].as_str().expect("option id");
    editor.send(json!({
        "jsonrpc": "2.0", "id": request["id"],
        "result": {"outcome": {"outcome": "selected", "optionId": option_id}},
    }));
    option.clone()
}

#[test]
fn v1_session_new_load_prompt_updates_and_cancel_link_to_an_inspectable_flight() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let flight = assert_metadata(&created, SESSION_ID);
    assert_eq!(rig.gateway.created_sessions(), [SESSION_ID]);

    editor.request(
        3,
        "session/load",
        json!({"sessionId": SESSION_ID, "cwd": CWD, "mcpServers": []}),
    );
    let loaded = editor.result(3);
    let loaded_flight = assert_metadata(&loaded, SESSION_ID);
    assert_eq!(
        rig.seen("session.resume", 0).params["session_id"],
        SESSION_ID
    );

    let session = session_id(&created);
    editor.prompt(4, session, "List the fixture folder");
    let submit = rig.seen("prompt.submit", 0);
    assert_eq!(submit.params["session_id"], SESSION_ID);
    assert_eq!(submit.params["text"], "List the fixture folder");
    assert_ne!(submit.params["unattended"], true);
    assert!(submit.params.get("hermes_launched").is_none());

    let gateway = &rig.gateway;
    let (tool_start, tool_complete) = stream_tool_payloads();
    gateway.block_on(async {
        gateway.send_event("message.start", json!({})).await;
        gateway
            .send_event(
                "message.delta",
                json!({"text": "This is the fixture reply."}),
            )
            .await;
        gateway.send_event("tool.start", tool_start).await;
        gateway.send_event("tool.complete", tool_complete).await;
    });
    rig.complete("adm-1", "completed", "This is the fixture reply.");
    let completed = editor.result(4);
    assert_eq!(completed["stopReason"], "end_turn");
    let prompt_flight = assert_metadata(&completed, SESSION_ID);
    assert!(
        editor
            .frames
            .iter()
            .any(|frame| chunk(frame, session) == Some("This is the fixture reply."))
    );
    for kind in ["tool_call", "tool_call_update"] {
        assert!(
            editor
                .frames
                .iter()
                .filter_map(|frame| update(frame, session))
                .any(|update| {
                    update["sessionUpdate"] == kind && update["toolCallId"] == "call_1"
                }),
            "missing {kind}: {:?}",
            editor.frames
        );
    }

    editor.prompt(5, session, "Stop this turn");
    let submit = rig.seen("prompt.submit", 1);
    assert_ne!(submit.params["unattended"], true);
    assert!(submit.params.get("hermes_launched").is_none());
    editor.send(
        json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": session}}),
    );
    assert!(
        gateway.wait_until(WAIT, |mock| {
            ["session.interrupt", "prompt.cancel"].iter().any(|method| {
                mock.requests(method)
                    .iter()
                    .any(|call| call.params["session_id"] == SESSION_ID)
            })
        }),
        "editor cancel did not reach Hermes"
    );
    rig.complete("adm-2", "cancelled", "");
    let cancelled = editor.result(5);
    assert_eq!(cancelled["stopReason"], "cancelled");
    let cancelled_flight = assert_metadata(&cancelled, SESSION_ID);
    editor.disconnect();
    assert_eq!(gateway.submissions().len(), 2);
    gateway.assert_no_violations();
    for linked in [flight, loaded_flight, prompt_flight, cancelled_flight] {
        rig.inspect_flight(linked);
    }
}

#[test]
fn approvals_round_trip_and_the_always_option_names_permanent_effect() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    editor.prompt(3, session_id(&created), "Ask before running the tool");
    rig.seen("prompt.submit", 0);
    for (index, (prompt_id, kind, choice)) in [
        ("approval-once", "allow_once", "once"),
        ("approval-always", "allow_always", "always"),
    ]
    .into_iter()
    .enumerate()
    {
        rig.approval(prompt_id, 5.0);
        let request = editor.server_request("session/request_permission");
        assert_eq!(request["params"]["sessionId"], session_id(&created));
        let option = select_permission(&mut editor, &request, kind);
        if choice == "always" {
            assert!(
                option["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_lowercase()
                    .contains("permanent"),
                "{option}"
            );
        }
        rig.assert_decision(index, prompt_id, choice);
    }
    rig.complete("adm-1", "completed", "The tool finished.");
    assert_eq!(editor.result(3)["stopReason"], "end_turn");
    editor.disconnect();
    assert_eq!(rig.gateway.requests("approval.respond").len(), 2);
}

#[test]
fn permission_error_timeout_and_editor_disconnect_deny_hermes() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    editor.prompt(3, session_id(&created), "Ask before running the tool");
    rig.seen("prompt.submit", 0);

    rig.approval("editor-error", 5.0);
    let request = editor.server_request("session/request_permission");
    editor.send(json!({"jsonrpc": "2.0", "id": request["id"], "error": {
        "code": -32603, "message": "Editor could not display the permission dialog",
    }}));
    rig.assert_decision(0, "editor-error", "deny");

    rig.approval("editor-timeout", 0.5);
    editor.server_request("session/request_permission");
    rig.assert_decision(1, "editor-timeout", "deny");

    rig.approval("editor-disconnect", 5.0);
    editor.server_request("session/request_permission");
    editor.close_input();
    rig.assert_decision(2, "editor-disconnect", "deny");
    assert!(editor.finish().success(), "{}", editor.diagnostics());
    assert_eq!(rig.gateway.requests("approval.respond").len(), 3);
}

#[test]
fn another_viewer_settles_approval_before_the_editor_responds() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    editor.prompt(3, session, "Ask before running the tool");
    rig.seen("prompt.submit", 0);
    rig.approval("settled-elsewhere", 5.0);
    let request = editor.server_request("session/request_permission");

    // The fixture emits the authority event that a second viewer's answer would cause.
    rig.gateway.block_on(async {
        rig.gateway.approval_settled("settled-elsewhere", 1).await;
        rig.gateway
            .send_event(
                "message.delta",
                json!({"text": "The other viewer answered."}),
            )
            .await;
    });
    editor.until("the update after external settlement", |frame| {
        chunk(frame, session) == Some("The other viewer answered.")
    });
    select_permission(&mut editor, &request, "allow_once");
    rig.complete("adm-1", "completed", "The other viewer answered.");
    assert_eq!(editor.result(3)["stopReason"], "end_turn");
    editor.disconnect();
    assert!(
        rig.gateway.requests("approval.respond").is_empty(),
        "late editor answer reached Hermes"
    );
    assert!(
        editor
            .frames
            .iter()
            .all(|frame| frame.get("error").is_none()),
        "{:?}",
        editor.frames
    );
}

#[test]
fn reconnect_replays_a_missed_chunk_without_repeating_the_delivered_chunk() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    editor.prompt(3, session, "Stream across a reconnect");
    let submitted = rig.seen("prompt.submit", 0);
    let gateway = &rig.gateway;
    let seq = gateway.block_on(async {
        gateway.send_event("message.start", json!({})).await;
        gateway
            .send_event("message.delta", json!({"text": "Before reconnect. "}))
            .await
    });
    editor.until("the first streamed chunk", |frame| {
        chunk(frame, session) == Some("Before reconnect. ")
    });

    let snapshot = recorded_create_snapshot();
    let epoch = &snapshot["replay_epoch"];
    let event = |seq, text| {
        json!({
            "type": "message.delta", "session_id": SESSION_ID, "seq": seq, "replay_epoch": epoch,
            "authority_epoch": 1, "execution_generation": 1, "admission_id": "adm-1",
            "payload": {"text": text},
        })
    };
    // Include a duplicate sequence on purpose, along with a chunk only available from replay.
    gateway.push_method_result("session.events.since", json!({
        "events": [event(seq, "Before reconnect. "), event(seq + 1, "Missed while disconnected.")],
        "latest_seq": seq + 1, "last_sequence": seq + 1, "epoch": epoch, "replay_epoch": epoch,
        "truncated": false, "snapshot_required": false, "count": 2,
    }));
    gateway.block_on(gateway.kill_connection());
    let resumed = rig.seen("session.resume", 0);
    let replay = rig.seen("session.events.since", 0);
    assert_ne!(resumed.connection, submitted.connection);
    assert_eq!(replay.connection, resumed.connection);
    assert_eq!(replay.params["session_id"], SESSION_ID);
    assert_eq!(replay.params["last_sequence"], seq);
    editor.until("the replayed chunk", |frame| {
        chunk(frame, session) == Some("Missed while disconnected.")
    });

    gateway.block_on(gateway.send_event_params(event(seq + 1, "Missed while disconnected.")));
    rig.complete(
        "adm-1",
        "completed",
        "Before reconnect. Missed while disconnected.",
    );
    let completed = editor.result(3);
    assert_eq!(completed["stopReason"], "end_turn");
    assert_metadata(&completed, SESSION_ID);
    editor.disconnect();
    let chunks: Vec<_> = editor
        .frames
        .iter()
        .filter_map(|frame| chunk(frame, session))
        .collect();
    assert_eq!(chunks, ["Before reconnect. ", "Missed while disconnected."]);
    assert_eq!(
        gateway.submissions().len(),
        1,
        "reconnect submitted the editor's prompt again"
    );
}

#[test]
fn receipt_before_delayed_replay_does_not_repeat_the_answer_or_hide_other_viewers() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    let gateway = &rig.gateway;
    let snapshot = recorded_create_snapshot();
    let epoch = &snapshot["replay_epoch"];
    let seq = snapshot["last_sequence"].as_u64().unwrap_or(0);
    let answer = "Finished while offline.";
    let other = "Another viewer's update.";
    let event = |seq: u64, kind: &str, admission: &str, payload: Value| {
        json!({
            "type": kind, "session_id": SESSION_ID, "seq": seq, "replay_epoch": epoch,
            "authority_epoch": 1, "execution_generation": 1, "admission_id": admission,
            "payload": payload,
        })
    };
    gateway.hold("session.resume");
    gateway.queue_behavior(
        "prompt.submit",
        capabilities_fixture::mock_gateway::Behavior::DropBeforeReply,
    );
    editor.prompt(3, session, "Submitted before outage");
    let first = rig.seen("prompt.submit", 0);
    rig.seen("session.resume", 0);
    gateway.push_method_result_after(
        "session.events.since",
        Duration::from_millis(400),
        json!({
            "events": [
                event(seq + 1, "message.delta", "adm-1", json!({"text": answer})),
                event(seq + 2, "message.complete", "adm-1",
                    json!({"content": answer, "status": "complete", "outcome": "completed"})),
                event(seq + 3, "message.delta", "adm-other", json!({"text": other})),
            ],
            "latest_seq": seq + 3, "last_sequence": seq + 3, "epoch": epoch, "replay_epoch": epoch,
            "truncated": false, "snapshot_required": false, "count": 3,
        }),
    );
    let mut admission = completed_receipt(answer);
    admission
        .as_object_mut()
        .expect("admission object")
        .remove("result");
    gateway.push_method_result("prompt.submit", admission);
    gateway.push_method_result("prompt.receipt", completed_receipt(answer));
    gateway.release("session.resume");
    let retry = rig.seen("prompt.submit", 1);
    assert_eq!(first.params["submission_id"], retry.params["submission_id"]);
    assert_eq!(
        rig.seen("prompt.receipt", 0).params["admission_id"],
        "adm-1"
    );
    assert_eq!(editor.result(3)["stopReason"], "end_turn");
    assert!(
        editor
            .frames
            .iter()
            .any(|frame| chunk(frame, session) == Some(answer))
    );
    editor.until("other viewer's replayed update", |frame| {
        chunk(frame, session) == Some(other)
    });
    editor.disconnect();
    let chunks: Vec<_> = editor
        .frames
        .iter()
        .filter_map(|f| chunk(f, session))
        .collect();
    assert_eq!(chunks, [answer, other]);
    assert_eq!(editor.frames.iter().filter(|f| f["id"] == 3).count(), 1);
}

#[test]
fn masked_hermes_requests_get_method_not_found_and_a_plain_notice() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    for method in ["sudo", "secret", "vault.code", "vault.unlock_prompt"] {
        let id = rig.request_from_gateway(method, json!({}));
        let answer = rig.reply_to_gateway(&id);
        assert!(answer.is_error, "{method}: {:?}", answer.raw);
        assert_eq!(answer.params["code"], -32601, "{method}");
        editor.until("a plain notice about the masked input", |frame| {
            chunk(frame, session).is_some_and(|text| {
                let lower = text.to_lowercase();
                lower.contains("masked")
                    || lower.contains("password")
                    || lower.contains("secret")
                    || lower.contains("sudo")
                    || lower.contains("vault")
            })
        });
    }
    editor.disconnect();
    assert!(
        editor.frames.iter().all(|frame| {
            frame["method"] != "session/request_permission"
                && frame["method"] != "elicitation/create"
        }),
        "masked request reached an editor input dialog: {:?}",
        editor.frames
    );
    rig.gateway.assert_no_duplicate_answers();
}

fn free_text_question() -> Value {
    json!({"qid": "label", "question": "What label should be used?"})
}

fn region_question() -> Value {
    json!({"qid": "region", "question": "Which region?", "choices": ["east", "west"]})
}

#[test]
fn v1_refuses_free_text_and_multiple_questions_with_a_session_notice() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    let single_choice_question =
        json!({"qid": "format", "question": "Which format?", "choices": ["short", "long"]});
    for questions in [
        json!([free_text_question()]),
        json!([region_question(), single_choice_question]),
    ] {
        let id = rig.request_from_gateway("clarify", json!({"questions": questions}));
        let answer = rig.reply_to_gateway(&id);
        assert!(answer.is_error, "{:?}", answer.raw);
        assert_eq!(answer.params["code"], -32601);
        editor.until(
            "a plain notice about the unsupported clarification",
            |frame| {
                chunk(frame, session).is_some_and(|text| {
                    let lower = text.to_lowercase();
                    lower.contains("clarif")
                        || lower.contains("elicitation")
                        || lower.contains("question")
                })
            },
        );
    }
    editor.disconnect();
    assert!(
        editor.frames.iter().all(|frame| {
            frame["method"] != "session/request_permission"
                && frame["method"] != "elicitation/create"
        }),
        "unsupported clarification reached an editor input dialog: {:?}",
        editor.frames
    );
    rig.gateway.assert_no_duplicate_answers();
}

#[test]
fn negotiated_elicitation_maps_free_text_and_multiple_answers_back_to_hermes() {
    let rig = Rig::new();
    let mut editor = rig.editor(true);
    let created = editor.new_session();
    let id = rig.request_from_gateway(
        "clarify",
        json!({"questions": [free_text_question(), region_question()]}),
    );
    let request = editor.server_request("elicitation/create");
    let params = &request["params"];
    assert_eq!(params["mode"], "form");
    assert_eq!(params["sessionId"], session_id(&created));
    let properties = &params["requestedSchema"]["properties"];
    assert_eq!(properties.as_object().expect("elicitation fields").len(), 2);
    assert_eq!(properties["label"]["type"], "string");
    assert_eq!(properties["region"]["type"], "string");
    assert_eq!(properties["region"]["enum"], json!(["east", "west"]));
    let answers = json!({"label": "Release candidate", "region": "west"});
    editor.send(json!({"jsonrpc": "2.0", "id": request["id"], "result": {
        "action": "accept", "content": answers,
    }}));
    let answer = rig.reply_to_gateway(&id);
    assert!(!answer.is_error, "{:?}", answer.raw);
    assert_eq!(answer.params["answers"], answers);
    editor.disconnect();
    rig.gateway.assert_no_duplicate_answers();
}

#[test]
fn malformed_and_overlong_input_receive_protocol_errors_and_the_editor_can_continue() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    editor.send_line("{bad json}");
    let parse_error = editor.until("a JSON parse error", |frame| frame.get("error").is_some());
    assert!(parse_error["id"].is_null());
    assert_eq!(parse_error["error"]["code"], -32700);
    editor.request(2, "test/unknown", json!({}));
    assert_eq!(editor.response(2)["error"]["code"], -32601);

    // More than the existing ACP transport's four-mebibyte maximum, even before JSON framing.
    let padding = "x".repeat(4 * 1024 * 1024 + 1);
    editor.request(3, "test/unknown", json!({"padding": padding}));
    let refusal = editor.until("an overlong input error", |frame| {
        frame.get("error").is_some()
    });
    let message = refusal["error"]["message"]
        .as_str()
        .expect("overlong input error message");
    let lower = message.to_lowercase();
    assert!(
        lower.contains("limit") || lower.contains("maximum") || lower.contains("exceed"),
        "{refusal}"
    );
    assert!(
        message.chars().any(|c| c.is_ascii_digit()),
        "the error does not state the limit: {refusal}"
    );

    let created = editor.new_session();
    assert_metadata(&created, SESSION_ID);
    editor.disconnect();
}

#[test]
fn choosing_both_a_local_profile_and_a_remote_is_a_usage_error() {
    let rig = Rig::new();
    let command = rig.command(&["acp", "serve", "--profile", "fixture", "--remote", "work"]);
    let mut editor = Editor::spawn(rig.home(), command);
    assert_eq!(editor.finish().code(), Some(2));
    assert!(
        editor.frames.is_empty(),
        "usage output reached editor stdout: {:?}",
        editor.frames
    );
    let diagnostics = editor.diagnostics();
    assert!(
        diagnostics.contains("--profile") && diagnostics.contains("--remote"),
        "{diagnostics}"
    );
    assert!(rig.gateway.control_requests().is_empty());
}

#[test]
fn signed_out_remote_exits_with_a_login_hint_while_editor_input_is_open() {
    let rig = Rig::new();
    fs::write(
        rig.home().join("remotes.toml"),
        format!("[remotes.work]\nurl = {:?}\n", rig.gateway.api_origin()),
    )
    .expect("write remote fixture");
    let marker = rig.home().join("browser-opened");
    let browser = rig.home().join("browser");
    fs::write(&browser, "#!/bin/sh\nprintf opened > \"$BROWSER_MARKER\"\n")
        .expect("write browser stand-in");
    fs::set_permissions(&browser, fs::Permissions::from_mode(0o700))
        .expect("make stand-in executable");
    fs::hard_link(&browser, rig.home().join("xdg-open")).expect("intercept xdg-open");
    fs::hard_link(&browser, rig.home().join("open")).expect("intercept open");
    let mut command = rig.command(&["acp", "serve", "--remote", "work"]);
    command
        .env("BROWSER", &browser)
        .env("BROWSER_MARKER", &marker)
        .env("PATH", rig.home());
    let mut editor = Editor::spawn(rig.home(), command);
    let status = editor.finish();
    assert!(status.code().is_some_and(|code| code != 0));
    assert!(
        editor.frames.is_empty(),
        "startup output reached editor stdout: {:?}",
        editor.frames
    );
    assert!(
        editor.diagnostics().contains("talaria remote login work"),
        "{}",
        editor.diagnostics()
    );
    assert!(!marker.exists(), "the command opened a browser");
    assert_eq!(rig.gateway.websocket_connections(), 0);
    assert!(rig.gateway.control_requests().is_empty());
}

#[test]
fn local_serve_uses_attach_only_discovery_without_spawning_hermes() {
    let home = tempfile::tempdir().expect("isolated home");
    let marker = home.path().join("hermes-spawned");
    let fake_hermes = home.path().join("hermes");
    fs::write(
        &fake_hermes,
        "#!/bin/sh\nprintf spawned > \"$HERMES_MARKER\"\nexit 0\n",
    )
    .expect("write fake hermes");
    fs::set_permissions(&fake_hermes, fs::Permissions::from_mode(0o700))
        .expect("chmod fake hermes");
    let mut command = support::talaria(&["acp", "serve", "--profile", "fixture"], home.path());
    command
        .env("TALARIA_CONFIG_DIR", home.path())
        .env("TALARIA_FLIGHT_DIR", home.path().join("flights"))
        .env("HERMES_MARKER", &marker)
        .env("PATH", home.path());
    let mut editor = Editor::spawn(home.path(), command);
    let status = editor.finish();
    assert!(status.code().is_some_and(|code| code != 0));
    assert!(
        editor.frames.is_empty(),
        "startup error leaked to stdout: {:?}",
        editor.frames
    );
    assert!(
        !marker.exists(),
        "talaria acp serve spawned hermes instead of using attach-only discovery"
    );
}

#[test]
fn clarify_request_events_handle_v1_skip_v2_multi_select_and_concurrent_settlement() {
    // 1. Pure ACP v1 editor: clarify.request event skips cleanly via clarify.respond and notifies.
    let rig_v1 = Rig::new();
    let mut v1 = rig_v1.editor(false);
    let created = v1.new_session();
    let session = session_id(&created);
    rig_v1.gateway.block_on(rig_v1.gateway.clarify_request(
        "clarify-v1",
        1,
        "Which target?",
        &["staging", "prod"],
        false,
    ));
    let skipped = rig_v1.seen("clarify.respond", 0);
    assert_eq!(skipped.params["prompt_id"], "clarify-v1");
    assert_eq!(skipped.params["answer"], "");
    v1.until("a plain notice about the skipped clarify event", |frame| {
        chunk(frame, session).is_some_and(|text| {
            let lower = text.to_lowercase();
            lower.contains("clarif") || lower.contains("elicitation")
        })
    });
    v1.disconnect();
    assert!(
        v1.frames
            .iter()
            .all(|frame| frame["method"] != "elicitation/create"),
        "v1 editor received elicitation/create: {:?}",
        v1.frames
    );

    // 2. Negotiated form elicitation editor: preserves multi_select and handles clarify.settled.
    let rig_v2 = Rig::new();
    let mut v2 = rig_v2.editor(true);
    let created = v2.new_session();
    let session = session_id(&created);
    rig_v2.gateway.block_on(rig_v2.gateway.clarify_request(
        "env-multi",
        1,
        "Which environments?",
        &["staging", "prod", "qa"],
        true,
    ));
    let req = v2.server_request("elicitation/create");
    assert_eq!(req["params"]["sessionId"], session);
    assert_eq!(req["params"]["mode"], "form");
    let field = &req["params"]["requestedSchema"]["properties"]["env-multi"];
    assert_eq!(field["type"], "array");
    assert_eq!(field["items"]["enum"], json!(["staging", "prod", "qa"]));
    v2.send(json!({
        "jsonrpc": "2.0",
        "id": req["id"],
        "result": {"action": "accept", "content": {"env-multi": ["staging", "prod"]}},
    }));
    let answered = rig_v2.seen("clarify.respond", 0);
    assert_eq!(answered.params["prompt_id"], "env-multi");
    assert_eq!(answered.params["answer"], "[\"staging\",\"prod\"]");

    // A second clarify.request settled elsewhere ignores a late editor reply.
    rig_v2.gateway.block_on(rig_v2.gateway.clarify_request(
        "settled-clarify",
        1,
        "Any notes?",
        &[],
        false,
    ));
    let late_req = v2.server_request("elicitation/create");
    rig_v2.gateway.block_on(async {
        rig_v2.gateway.clarify_settled("settled-clarify", 1).await;
        rig_v2
            .gateway
            .send_event(
                "message.delta",
                json!({"text": "Clarification settled elsewhere."}),
            )
            .await;
    });
    v2.until("the update after external clarify settlement", |frame| {
        chunk(frame, session) == Some("Clarification settled elsewhere.")
    });
    v2.send(json!({
        "jsonrpc": "2.0",
        "id": late_req["id"],
        "result": {"action": "accept", "content": {"settled-clarify": "too late"}},
    }));
    v2.disconnect();
    assert_eq!(rig_v2.gateway.requests("clarify.respond").len(), 1);
}

const COMPLETION_ANSWER: &str = "Delivered only in the completion.";

fn check_completion_text(
    before_ack: bool,
    prefix: &str,
    mut payload: Value,
    receipt_answer: Option<&str>,
    expected: &[&str],
) {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    let gateway = &rig.gateway;
    if before_ack {
        gateway.queue_behavior(
            "prompt.submit",
            capabilities_fixture::mock_gateway::Behavior::Delay(Duration::from_millis(350)),
        );
    }
    if let Some(answer) = receipt_answer {
        gateway.push_method_result("prompt.receipt", completed_receipt(answer));
    }
    editor.prompt(3, session, "Check the final answer");
    rig.seen("prompt.submit", 0);
    if !before_ack {
        assert!(gateway.wait_until(WAIT, |mock| {
            mock.written()
                .iter()
                .any(|frame| frame.method == "prompt.submit")
        }));
    }
    gateway.block_on(gateway.send_stream_event("message.start", "adm-1", 1, json!({})));
    if !prefix.is_empty() {
        gateway.block_on(gateway.send_stream_event(
            "message.delta",
            "adm-1",
            1,
            json!({"text": prefix}),
        ));
        editor.until("streamed answer", |frame| {
            chunk(frame, session) == Some(prefix)
        });
    }
    payload["status"] = json!("complete");
    payload["outcome"] = json!("completed");
    gateway.block_on(gateway.send_stream_event("message.complete", "adm-1", 1, payload));
    assert_eq!(editor.result(3)["stopReason"], "end_turn");
    let chunks: Vec<_> = editor
        .frames
        .iter()
        .filter_map(|f| chunk(f, session))
        .collect();
    assert_eq!(chunks, expected);
    editor.disconnect();
    let written = gateway.written();
    let ack = written
        .iter()
        .position(|f| f.method == "prompt.submit")
        .unwrap();
    let completion = written
        .iter()
        .position(|f| f.event_type.as_deref() == Some("message.complete"))
        .unwrap();
    assert_eq!(completion < ack, before_ack);
    assert_eq!(
        gateway.requests("prompt.receipt").len(),
        usize::from(receipt_answer.is_some())
    );
}

#[test]
fn completion_text_after_ack_delivers_the_unstreamed_answer() {
    check_completion_text(
        false,
        "",
        json!({"text": COMPLETION_ANSWER}),
        None,
        &[COMPLETION_ANSWER],
    );
}

#[test]
fn completion_text_before_ack_delivers_the_unstreamed_answer() {
    check_completion_text(
        true,
        "",
        json!({"content": COMPLETION_ANSWER}),
        None,
        &[COMPLETION_ANSWER],
    );
}

#[test]
fn completion_text_missing_before_ack_uses_the_receipt() {
    check_completion_text(
        true,
        "",
        json!({}),
        Some(COMPLETION_ANSWER),
        &[COMPLETION_ANSWER],
    );
}

#[test]
fn completion_text_too_large_to_buffer_uses_the_receipt() {
    let answer = "x".repeat(16 * 1024 + 1);
    check_completion_text(true, "", json!({"text": answer}), Some(&answer), &[&answer]);
}

#[test]
fn completion_text_after_a_streamed_prefix_delivers_only_the_suffix() {
    check_completion_text(
        false,
        "Delivered ",
        json!({"final_response": COMPLETION_ANSWER}),
        None,
        &["Delivered ", "only in the completion."],
    );
}

#[test]
fn completion_text_already_streamed_is_not_repeated() {
    check_completion_text(
        false,
        COMPLETION_ANSWER,
        json!({"text": COMPLETION_ANSWER}),
        None,
        &[COMPLETION_ANSWER],
    );
}

#[test]
fn another_viewers_completion_before_submit_ack_does_not_resolve_editor_prompt() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);

    // Delay prompt.submit's reply without blocking the mock gateway's event loop.
    rig.gateway.queue_behavior(
        "prompt.submit",
        capabilities_fixture::mock_gateway::Behavior::Delay(Duration::from_millis(300)),
    );
    editor.prompt(3, session, "Editor turn");
    let _ = rig.seen("prompt.submit", 0);

    // Another viewer's turn completes while our prompt.submit ack is still in flight.
    rig.complete("adm-other", "completed", "Other viewer finished.");
    std::thread::sleep(Duration::from_millis(400));

    // Now finish our own turn and verify only our admission resolves request 3.
    rig.gateway.block_on(
        rig.gateway
            .send_event("message.delta", json!({"text": "Editor answer."})),
    );
    rig.complete("adm-1", "completed", "Editor answer.");

    let completed = editor.result(3);
    assert_eq!(completed["stopReason"], "end_turn");
    assert!(
        editor
            .frames
            .iter()
            .any(|frame| chunk(frame, session) == Some("Editor answer.")),
        "editor prompt resolved before its own turn ran: {:?}",
        editor.frames
    );
    editor.disconnect();
}

#[test]
fn lost_submit_ack_preserves_submission_id_and_replay_gap_reconciles_via_receipt() {
    // 1. Drop before prompt.submit reply: bridge preserves the exact submission_id across reconnect.
    let rig_drop = Rig::new();
    let mut editor = rig_drop.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    let snapshot = recorded_create_snapshot();
    let epoch = &snapshot["replay_epoch"];
    let last_seq = snapshot["last_sequence"].as_u64().unwrap_or(0);
    rig_drop.gateway.push_method_result(
        "session.events.since",
        json!({
            "events": [],
            "latest_seq": last_seq,
            "last_sequence": last_seq,
            "epoch": epoch,
            "replay_epoch": epoch,
            "truncated": false,
            "snapshot_required": false,
            "count": 0,
        }),
    );
    rig_drop.gateway.queue_behavior(
        "prompt.submit",
        capabilities_fixture::mock_gateway::Behavior::DropBeforeReply,
    );
    editor.prompt(3, session, "Survive lost ack");
    let first = rig_drop.seen("prompt.submit", 0);
    let second = rig_drop.seen("prompt.submit", 1);
    assert_eq!(
        first.params["submission_id"], second.params["submission_id"],
        "submission_id changed across reconnect retry"
    );
    rig_drop.complete("adm-2", "completed", "Recovered turn.");
    let done = editor.result(3);
    assert_eq!(done["stopReason"], "end_turn");
    editor.disconnect();

    // 2. Replay gap while a prompt is running reconciles via prompt.receipt instead of hanging.
    let rig_gap = Rig::new();
    let mut editor = rig_gap.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    editor.prompt(3, session, "Turn across gap");
    let _ = rig_gap.seen("prompt.submit", 0);
    rig_gap.gateway.block_on(rig_gap.gateway.send_event(
        "session.replay_gap",
        json!({"latest_seq": 50, "replay_epoch": "epoch-gap"}),
    ));
    let receipt = rig_gap.seen("prompt.receipt", 0);
    assert_eq!(receipt.params["session_id"], SESSION_ID);
    assert_eq!(receipt.params["admission_id"], "adm-1");
    let done = editor.result(3);
    assert_eq!(done["stopReason"], "end_turn");
    let recovered_chunks: Vec<_> = editor
        .frames
        .iter()
        .filter_map(|frame| chunk(frame, session))
        .collect();
    assert_eq!(
        recovered_chunks,
        ["5555"],
        "receipt recovery must deliver result.final_response once before end_turn: {:?}",
        editor.frames
    );
    editor.disconnect();
}

#[test]
fn session_open_capacity_and_invalid_jsonrpc_ids_return_protocol_errors() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);

    // Invalid JSON-RPC id types must be rejected with id: null and -32600.
    for bad in [
        r#"{"jsonrpc":"2.0","id":[1,2],"method":"initialize"}"#,
        r#"{"jsonrpc":"2.0","id":true,"method":"initialize"}"#,
    ] {
        editor.send_line(bad);
        let err = editor.until("invalid request error", |frame| {
            frame.get("error").is_some()
        });
        assert!(err["id"].is_null(), "echoed invalid id: {err}");
        assert_eq!(err["error"]["code"], -32600, "{err}");
    }

    // Hold session.create and send MAX_PENDING_SESSION_OPENS + 1 opens: the extra call fails fast.
    rig.gateway.hold("session.create");
    let limit = talaria_app::acp::MAX_PENDING_SESSION_OPENS;
    // Concurrent opens can reach Hermes out of order. The mock assigns
    // SESSION_ID to the first create it sees, which we check below.
    editor.request(100, "session/new", json!({"cwd": CWD, "mcpServers": []}));
    rig.seen("session.create", 0);
    for idx in 1..=limit {
        let req_id = 100 + idx as u64;
        editor.request(req_id, "session/new", json!({"cwd": CWD, "mcpServers": []}));
    }
    let overflow_id = 100 + limit as u64;
    let overflow = editor.response(overflow_id);
    assert_eq!(overflow["error"]["code"], -32000, "{overflow}");
    let msg = overflow["error"]["message"].as_str().unwrap_or("");
    assert!(msg.to_lowercase().contains("limit"), "{overflow}");

    rig.gateway.release("session.create");
    let first = editor.result(100);
    assert_metadata(&first, SESSION_ID);
    editor.disconnect();
}

#[test]
fn blocked_stdout_does_not_postpone_permission_timeout_denial() {
    let rig = Rig::new();
    let mut child = rig
        .command(&["acp", "serve", "--profile", "fixture"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn acp serve");
    let mut stdin = child.stdin.take().expect("child stdin");
    // Deliberately keep child.stdout unopened/unread so its OS pipe fills up completely.
    let _blocked_stdout = child.stdout.take().expect("child stdout");

    for line in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":CWD,"mcpServers":[]}}),
    ] {
        writeln!(stdin, "{line}").expect("write request");
    }
    stdin.flush().expect("flush");
    let _ = rig.seen("session.create", 0);

    // Flood stdout past typical 64 KiB OS pipe buffers and the 128-frame writer queue.
    let chunk_text = "x".repeat(4096);
    rig.gateway.block_on(async {
        for _ in 0..200 {
            rig.gateway
                .send_event("message.delta", json!({"text": chunk_text}))
                .await;
        }
    });

    rig.approval("blocked-stdout-timeout", 0.25);
    rig.assert_decision(0, "blocked-stdout-timeout", "deny");

    drop(stdin);
    drop(_blocked_stdout);
    let _ = child.wait();
}

#[test]
fn reconnect_waits_for_session_reattach_before_resubmitting_prompt() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    let snapshot = recorded_create_snapshot();
    let epoch = &snapshot["replay_epoch"];
    let last_seq = snapshot["last_sequence"].as_u64().unwrap_or(0);
    rig.gateway.push_method_result(
        "session.events.since",
        json!({
            "events": [],
            "latest_seq": last_seq,
            "last_sequence": last_seq,
            "epoch": epoch,
            "replay_epoch": epoch,
            "truncated": false,
            "snapshot_required": false,
            "count": 0,
        }),
    );
    rig.gateway.queue_behavior(
        "prompt.submit",
        capabilities_fixture::mock_gateway::Behavior::DropBeforeReply,
    );
    rig.gateway.queue_behavior(
        "session.resume",
        capabilities_fixture::mock_gateway::Behavior::Delay(Duration::from_millis(350)),
    );

    editor.prompt(3, session, "Wait until reattached");
    let first_submit = rig.seen("prompt.submit", 0);
    let resume = rig.seen("session.resume", 0);
    assert_ne!(resume.connection, first_submit.connection);

    // The new socket keeps reading while the session.resume reply is delayed, so an early
    // resubmit would be read before that reply was written.
    let second_submit = rig.seen("prompt.submit", 1);
    assert_eq!(second_submit.connection, resume.connection);
    assert_eq!(
        second_submit.params["submission_id"],
        first_submit.params["submission_id"]
    );
    let resumed_at = rig
        .gateway
        .written()
        .into_iter()
        .find(|reply| reply.method == "session.resume" && reply.connection == resume.connection)
        .expect("session.resume was answered before the resubmit")
        .at;
    assert!(
        second_submit.at >= resumed_at,
        "bridge retried prompt.submit {:?} before session.resume was answered",
        resumed_at.duration_since(second_submit.at)
    );

    rig.complete("adm-2", "completed", "Reattached cleanly.");
    assert_eq!(editor.result(3)["stopReason"], "end_turn");
    editor.disconnect();
}

#[test]
fn ack_timeout_on_healthy_socket_reconciles_and_never_leaves_editor_stuck() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

    let rig = Rig::new();
    let home = rig.home().to_path_buf();
    let gateway = &rig.gateway;

    gateway.block_on(async {
        let launch = talaria_app::launch::Launch {
            mode: talaria_app::launch::StartMode::New,
            model: None,
            provider: None,
            effort: None,
            profile: "fixture".into(),
            folder: PathBuf::from(CWD),
            record: None,
            bench_replay: None,
            no_ensure: true,
        };
        let connection = talaria_app::connection::ConnectionService::open(&launch, &home, None)
            .await
            .expect("open connection to fixture gateway");
        let (mut editor_write, bridge_read) = tokio::io::duplex(64 * 1024);
        let (bridge_write, editor_read) = tokio::io::duplex(64 * 1024);
        let mut reader = tokio::io::BufReader::new(editor_read);

        let bridge = tokio::spawn(talaria_app::acp::serve_streams(
            connection,
            talaria_app::acp::ServeOptions {
                submit_timeout: Duration::from_millis(150),
                submit_reconcile_delay: Duration::from_millis(40),
                ..talaria_app::acp::ServeOptions::default()
            },
            bridge_read,
            bridge_write,
        ));

        async fn write_req(
            writer: &mut tokio::io::DuplexStream,
            id: u64,
            method: &str,
            params: Value,
        ) {
            let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
                .to_string();
            writer
                .write_all(format!("{line}\n").as_bytes())
                .await
                .expect("write frame");
            writer.flush().await.expect("flush frame");
        }

        async fn read_response(
            reader: &mut tokio::io::BufReader<tokio::io::DuplexStream>,
            id: u64,
        ) -> Value {
            let deadline = tokio::time::Instant::now() + WAIT;
            loop {
                let mut line = String::new();
                let n = tokio::time::timeout_at(deadline, reader.read_line(&mut line))
                    .await
                    .expect("timed out waiting for response")
                    .expect("read response line");
                assert!(n > 0, "bridge closed stdout unexpectedly");
                let frame: Value = serde_json::from_str(&line).expect("valid JSON-RPC frame");
                if frame.get("method").is_none() && frame["id"] == id {
                    return frame;
                }
            }
        }

        async fn wait_request_async(
            gateway: &StandaloneGateway,
            method: &str,
            nth: usize,
        ) -> Seen {
            let deadline = tokio::time::Instant::now() + WAIT;
            loop {
                if let Some(seen) = gateway.requests(method).into_iter().nth(nth) {
                    return seen;
                }
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "timed out waiting for {method} request {nth}"
                );
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }

        write_req(
            &mut editor_write,
            1,
            "initialize",
            json!({"protocolVersion": 1, "clientCapabilities": {}}),
        )
        .await;
        let init = read_response(&mut reader, 1).await;
        assert_eq!(init["result"]["protocolVersion"], 1);

        write_req(
            &mut editor_write,
            2,
            "session/new",
            json!({"cwd": CWD, "mcpServers": []}),
        )
        .await;
        let created = read_response(&mut reader, 2).await;
        let sid = created["result"]["sessionId"]
            .as_str()
            .expect("sessionId")
            .to_owned();

        // 1. Healthy-socket timeout followed by a successful idempotent retry that reconciles a
        // buffered admission-only completion without dropping the connection.
        gateway.queue_behavior(
            "prompt.submit",
            capabilities_fixture::mock_gateway::Behavior::Silent,
        );
        write_req(
            &mut editor_write,
            3,
            "session/prompt",
            json!({"sessionId": sid, "prompt": [{"type": "text", "text": "Timeout then reconcile"}]}),
        )
        .await;
        let first = wait_request_async(gateway, "prompt.submit", 0).await;
        // Emit an admission-only completion while the first submit is silent so it is buffered.
        gateway
            .send_stream_event(
                "message.complete",
                "adm-1",
                1,
                json!({
                    "admission_id": "adm-1",
                    "content": "Done during timeout.",
                    "outcome": "completed",
                    "status": "complete",
                }),
            )
            .await;

        let second = wait_request_async(gateway, "prompt.submit", 1).await;
        assert_eq!(
            second.connection, first.connection,
            "healthy-socket retry should not require reconnection"
        );
        assert_eq!(
            second.params["submission_id"],
            first.params["submission_id"]
        );
        let done = read_response(&mut reader, 3).await;
        assert_eq!(done["result"]["stopReason"], "end_turn", "{done}");

        // 2. Persistent silence on a healthy socket resolves with a definite error after bounded
        // retries and leaves the session usable for the next prompt.
        for _ in 0..3 {
            gateway.queue_behavior(
                "prompt.submit",
                capabilities_fixture::mock_gateway::Behavior::Silent,
            );
        }
        write_req(
            &mut editor_write,
            4,
            "session/prompt",
            json!({"sessionId": sid, "prompt": [{"type": "text", "text": "Persistent silence"}]}),
        )
        .await;
        let failed = read_response(&mut reader, 4).await;
        assert_eq!(failed["error"]["code"], -32000, "{failed}");
        let attempt_a = wait_request_async(gateway, "prompt.submit", 2).await;
        let attempt_b = wait_request_async(gateway, "prompt.submit", 3).await;
        let attempt_c = wait_request_async(gateway, "prompt.submit", 4).await;
        assert_eq!(attempt_a.connection, attempt_b.connection);
        assert_eq!(attempt_b.connection, attempt_c.connection);
        assert_eq!(
            attempt_a.params["submission_id"],
            attempt_c.params["submission_id"]
        );

        // Next prompt is NOT refused as "already running".
        write_req(
            &mut editor_write,
            5,
            "session/prompt",
            json!({"sessionId": sid, "prompt": [{"type": "text", "text": "Follow-up prompt"}]}),
        )
        .await;
        let _ = wait_request_async(gateway, "prompt.submit", 5).await;
        gateway
            .send_stream_event(
                "message.complete",
                "adm-2",
                1,
                json!({
                    "admission_id": "adm-2",
                    "content": "Unblocked.",
                    "outcome": "completed",
                    "status": "complete",
                }),
            )
            .await;
        let ok = read_response(&mut reader, 5).await;
        assert_eq!(ok["result"]["stopReason"], "end_turn", "{ok}");

        drop(editor_write);
        let outcome = tokio::time::timeout(WAIT, bridge)
            .await
            .expect("bridge shutdown")
            .expect("bridge join");
        assert_eq!(outcome, talaria_app::acp::ServeOutcome::EditorClosed);
    });
}

#[test]
fn replay_gap_receipt_delivers_missing_suffix_once_or_errors_when_unreconstructable() {
    // 1. Partial prefix delivered before gap: only the missing suffix is emitted once.
    let rig_suffix = Rig::new();
    let mut editor = rig_suffix.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    editor.prompt(3, session, "Partial then gap");
    let _ = rig_suffix.seen("prompt.submit", 0);
    rig_suffix.gateway.block_on(
        rig_suffix
            .gateway
            .send_event("message.delta", json!({"text": "Hello "})),
    );
    editor.until("first partial chunk", |frame| {
        chunk(frame, session) == Some("Hello ")
    });
    rig_suffix.gateway.push_method_result(
        "prompt.receipt",
        json!({
            "admission_id": "adm-1",
            "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
            "sequence": 1,
            "status": "terminal",
            "outcome": "completed",
            "authority_epoch": 1,
            "execution_generation": 1,
            "result": {
                "completed": true,
                "failed": false,
                "partial": false,
                "interrupted": false,
                "final_response": "Hello world",
            },
        }),
    );
    rig_suffix.gateway.block_on(rig_suffix.gateway.send_event(
        "session.replay_gap",
        json!({"latest_seq": 50, "replay_epoch": "epoch-gap-suffix"}),
    ));
    let done = editor.result(3);
    assert_eq!(done["stopReason"], "end_turn");
    let chunks: Vec<_> = editor
        .frames
        .iter()
        .filter_map(|frame| chunk(frame, session))
        .collect();
    assert_eq!(chunks, ["Hello ", "world"]);
    editor.disconnect();

    // 2. Terminal receipt with no saved result after a gap returns a definite gap error.
    let rig_missing = Rig::new();
    let mut editor = rig_missing.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    editor.prompt(3, session, "Gap without receipt result");
    let _ = rig_missing.seen("prompt.submit", 0);
    rig_missing.gateway.push_method_result(
        "prompt.receipt",
        json!({
            "admission_id": "adm-1",
            "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
            "sequence": 1,
            "status": "terminal",
            "outcome": "completed",
            "authority_epoch": 1,
            "execution_generation": 1,
        }),
    );
    rig_missing.gateway.block_on(rig_missing.gateway.send_event(
        "session.replay_gap",
        json!({"latest_seq": 50, "replay_epoch": "epoch-gap-missing"}),
    ));
    let err = editor.response(3);
    assert_eq!(err["error"]["code"], -32000, "{err}");
    editor.disconnect();
}

#[test]
fn snapshot_retry_recovers_a_prompt_completed_during_an_idle_gap() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    let gateway = &rig.gateway;
    let answer = "Done while resyncing.";
    gateway.push_method_result_after(
        "session.resume",
        Duration::from_millis(500),
        json!({"malformed": true}),
    );
    gateway.push_method_result("prompt.receipt", completed_receipt(answer));
    gateway.block_on(gateway.send_event(
        "session.replay_gap",
        json!({"latest_seq": 50, "replay_epoch": "epoch-idle-gap"}),
    ));
    rig.seen("session.resume", 0);
    editor.prompt(3, session, "Start during recovery");
    rig.seen("prompt.submit", 0);
    gateway.block_on(gateway.send_event("message.delta", json!({"text": answer})));
    rig.complete("adm-1", "completed", answer);

    // The retry's snapshot cursor includes both events, so replay cannot deliver either.
    let retry = rig.seen("session.resume", 1);
    let receipt = rig.seen("prompt.receipt", 0);
    assert!(receipt.index > retry.index);
    assert_eq!(receipt.params["admission_id"], "adm-1");
    assert_eq!(editor.result(3)["stopReason"], "end_turn");
    let chunks: Vec<_> = editor
        .frames
        .iter()
        .filter_map(|f| chunk(f, session))
        .collect();
    assert_eq!(chunks, [answer]);

    editor.prompt(4, session, "Can I continue?");
    rig.seen("prompt.submit", 1);
    rig.complete("adm-2", "completed", "Yes.");
    assert_eq!(editor.result(4)["stopReason"], "end_turn");
    editor.disconnect();
    assert_eq!(editor.frames.iter().filter(|f| f["id"] == 3).count(), 1);
}

#[test]
fn older_recovery_failure_does_not_terminate_newer_prompt() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);

    // Trigger an idle replay gap whose snapshot recovery fails after a delay.
    rig.gateway.push_method_result_after(
        "session.resume",
        Duration::from_millis(350),
        json!({"malformed": true}),
    );
    rig.gateway.block_on(rig.gateway.send_event(
        "session.replay_gap",
        json!({"latest_seq": 50, "replay_epoch": "epoch-idle-gap"}),
    ));
    let _ = rig.seen("session.resume", 0);

    // Start a brand-new prompt while the older idle recovery is still in flight.
    rig.gateway.push_method_result(
        "prompt.receipt",
        json!({
            "admission_id": "adm-1", "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
            "sequence": 1, "status": "running", "outcome": null,
            "authority_epoch": 1, "execution_generation": 1,
        }),
    );
    editor.prompt(3, session, "New prompt after idle gap");
    let _ = rig.seen("prompt.submit", 0);

    // Wait past the delayed failure of the older recovery job and verify the resync retry ran.
    let _ = rig.seen("session.resume", 1);
    assert_eq!(
        rig.seen("prompt.receipt", 0).params["admission_id"],
        "adm-1"
    );

    rig.gateway.block_on(
        rig.gateway
            .send_event("message.delta", json!({"text": "Newer turn survived."})),
    );
    rig.complete("adm-1", "completed", "Newer turn survived.");
    let done = editor.result(3);
    assert_eq!(done["stopReason"], "end_turn");
    assert!(
        editor
            .frames
            .iter()
            .any(|frame| chunk(frame, session) == Some("Newer turn survived.")),
        "{:?}",
        editor.frames
    );

    // Also verify a stale recovery superseded by session/load never terminates a newer prompt.
    rig.gateway.push_method_result_after(
        "session.resume",
        Duration::from_millis(350),
        json!({"malformed": true}),
    );
    rig.gateway.block_on(rig.gateway.send_event(
        "session.replay_gap",
        json!({"latest_seq": 60, "replay_epoch": "epoch-idle-gap-2"}),
    ));
    let _ = rig.seen("session.resume", 2);
    editor.request(
        4,
        "session/load",
        json!({"sessionId": SESSION_ID, "cwd": CWD, "mcpServers": []}),
    );
    let _ = editor.result(4);
    editor.prompt(5, session, "Prompt after reload during stale recovery");
    let _ = rig.seen("prompt.submit", 1);
    std::thread::sleep(Duration::from_millis(450));
    rig.gateway.block_on(
        rig.gateway
            .send_event("message.delta", json!({"text": "Survived after reload."})),
    );
    rig.complete("adm-2", "completed", "Survived after reload.");
    let done_2 = editor.result(5);
    assert_eq!(done_2["stopReason"], "end_turn");
    assert!(
        editor
            .frames
            .iter()
            .any(|frame| chunk(frame, session) == Some("Survived after reload.")),
        "{:?}",
        editor.frames
    );
    assert!(
        editor
            .frames
            .iter()
            .all(|frame| frame.get("error").is_none()),
        "stale recovery emitted an error: {:?}",
        editor.frames
    );
    editor.disconnect();
}

#[test]
fn untagged_foreign_completion_checks_receipt_instead_of_finishing_editor_prompt() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    let snapshot = recorded_create_snapshot();
    let epoch = snapshot["replay_epoch"]
        .as_str()
        .expect("replay epoch")
        .to_owned();

    // 1. Editor's turn is running; an untagged foreign completion triggers a receipt check that
    // reports "running", so the editor's turn stays active until its own completion arrives.
    editor.prompt(3, session, "Own turn");
    let _ = rig.seen("prompt.submit", 0);
    rig.gateway.push_method_result(
        "prompt.receipt",
        json!({
            "admission_id": "adm-1",
            "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
            "sequence": 1,
            "status": "running",
            "outcome": null,
            "authority_epoch": 1,
            "execution_generation": 1,
        }),
    );
    let seq = rig
        .gateway
        .block_on(rig.gateway.send_event("message.start", json!({})));
    rig.gateway.block_on(rig.gateway.send_event_params(json!({
        "type": "message.complete",
        "session_id": SESSION_ID,
        "seq": seq + 1,
        "replay_epoch": epoch,
        "authority_epoch": 1,
        "execution_generation": 1,
        "payload": {
            "content": "Other viewer untagged finish.",
            "outcome": "completed",
            "status": "complete",
        },
    })));
    let receipt = rig.seen("prompt.receipt", 0);
    assert_eq!(receipt.params["admission_id"], "adm-1");

    rig.gateway.block_on(
        rig.gateway
            .send_event("message.delta", json!({"text": "Editor own answer."})),
    );
    editor.until("editor delta after foreign untagged completion", |frame| {
        chunk(frame, session) == Some("Editor own answer.")
    });
    assert!(
        editor
            .frames
            .iter()
            .all(|frame| !(frame.get("method").is_none() && frame["id"] == 3)),
        "foreign untagged completion resolved request 3 prematurely: {:?}",
        editor.frames
    );
    rig.complete("adm-1", "completed", "Editor own answer.");
    assert_eq!(editor.result(3)["stopReason"], "end_turn");

    // 2. When an untagged completion genuinely belongs to the editor's turn, receipt verification
    // resolves it cleanly without duplicating already-streamed text.
    editor.prompt(4, session, "Untagged own turn");
    let _ = rig.seen("prompt.submit", 1);
    rig.gateway.push_method_result(
        "prompt.receipt",
        json!({
            "admission_id": "adm-2",
            "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
            "sequence": 2,
            "status": "terminal",
            "outcome": "completed",
            "authority_epoch": 1,
            "execution_generation": 1,
            "result": {
                "completed": true,
                "failed": false,
                "partial": false,
                "interrupted": false,
                "final_response": "Verified via receipt.",
            },
        }),
    );
    let delta_seq = rig.gateway.block_on(async {
        rig.gateway
            .send_stream_event(
                "message.delta",
                "adm-2",
                1,
                json!({"text": "Verified via receipt."}),
            )
            .await;
        rig.gateway.send_event("message.start", json!({})).await
    });
    rig.gateway.block_on(rig.gateway.send_event_params(json!({
        "type": "message.complete",
        "session_id": SESSION_ID,
        "seq": delta_seq + 1,
        "replay_epoch": epoch,
        "authority_epoch": 1,
        "execution_generation": 1,
        "payload": {
            "content": "Verified via receipt.",
            "outcome": "completed",
            "status": "complete",
        },
    })));
    let _ = rig.seen("prompt.receipt", 1);
    assert_eq!(editor.result(4)["stopReason"], "end_turn");
    assert_eq!(
        editor
            .frames
            .iter()
            .filter(|frame| chunk(frame, session) == Some("Verified via receipt."))
            .count(),
        1
    );
    editor.disconnect();
}

#[test]
fn cancelling_pre_ack_or_queued_prompt_uses_prompt_cancel_without_interrupting_other_viewer() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);

    // 1. Cancel sent before prompt.submit ack arrives: retain cancel intent until admission_id is
    // known, then send prompt.cancel for our admission without calling session.interrupt.
    let queued = |number: u64| {
        json!({
            "admission_id": format!("adm-{number}"),
            "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
            "sequence": number,
            "status": "queued",
            "outcome": null,
            "authority_epoch": 1,
            "execution_generation": null,
        })
    };
    // Withhold only this reply. Holding the entire socket also blocks the
    // other viewer's events and hides any premature cancellation requests.
    rig.gateway.queue_behavior(
        "prompt.submit",
        capabilities_fixture::mock_gateway::Behavior::Silent,
    );
    rig.gateway.push_method_result(
        "prompt.cancel",
        json!({
            "admission_id": "adm-1",
            "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
            "sequence": 1,
            "status": "terminal",
            "outcome": "cancelled",
            "authority_epoch": 1,
            "execution_generation": null,
        }),
    );

    editor.prompt(3, session, "Queued prompt cancelled pre-ack");
    let submit = rig.seen("prompt.submit", 0);
    editor.send(
        json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": session}}),
    );
    // This local reply proves the bridge has read the preceding notification.
    editor.request(5, "authenticate", json!({}));
    editor.result(5);
    rig.gateway.block_on(rig.gateway.send_stream_event(
        "message.delta",
        "adm-other",
        99,
        json!({"text": "Other viewer streaming."}),
    ));
    editor.until("other viewer delta before acknowledgement", |frame| {
        chunk(frame, session) == Some("Other viewer streaming.")
    });
    assert!(
        rig.gateway.requests("session.interrupt").is_empty(),
        "pre-ack cancel sent session.interrupt"
    );
    assert!(
        rig.gateway.requests("prompt.cancel").is_empty(),
        "pre-ack cancel fired before admission_id arrived"
    );

    rig.gateway.block_on(rig.gateway.send_raw_text(
        &json!({"jsonrpc": "2.0", "id": submit.id, "result": queued(1)}).to_string(),
    ));
    let cancel_1 = rig.seen("prompt.cancel", 0);
    assert_eq!(
        cancel_1.params,
        json!({"session_id": SESSION_ID, "admission_id": "adm-1"})
    );
    assert_eq!(editor.result(3)["stopReason"], "cancelled");
    assert!(rig.gateway.requests("session.interrupt").is_empty());

    // 2. Cancel an already-acknowledged queued admission while another viewer's events stream.
    rig.gateway.push_method_result("prompt.submit", queued(2));
    rig.gateway.push_method_result(
        "prompt.cancel",
        json!({
            "admission_id": "adm-2",
            "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
            "sequence": 2,
            "status": "terminal",
            "outcome": "cancelled",
            "authority_epoch": 1,
            "execution_generation": null,
        }),
    );
    editor.prompt(4, session, "Queued prompt cancelled post-ack");
    let _ = rig.seen("prompt.submit", 1);
    rig.gateway.block_on(rig.gateway.send_stream_event(
        "message.delta",
        "adm-other",
        42,
        json!({"text": "Other viewer still running."}),
    ));
    editor.until("other viewer delta", |frame| {
        chunk(frame, session) == Some("Other viewer still running.")
    });
    editor.send(
        json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": session}}),
    );
    let cancel_2 = rig.seen("prompt.cancel", 1);
    assert_eq!(
        cancel_2.params,
        json!({"session_id": SESSION_ID, "admission_id": "adm-2"})
    );
    assert_eq!(editor.result(4)["stopReason"], "cancelled");
    assert!(
        rig.gateway.requests("session.interrupt").is_empty(),
        "cancelling queued editor prompts must never call session.interrupt"
    );
    editor.disconnect();
}

#[test]
fn voice_stopped_and_error_or_unknown_completions_return_explicit_errors() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);

    // 1. Non-admission voice_stopped: true resolves immediately with a protocol error.
    rig.gateway.queue_behavior(
        "prompt.submit",
        capabilities_fixture::mock_gateway::Behavior::VoiceStopped,
    );
    editor.prompt(3, session, "stop");
    let voice_err = editor.response(3);
    assert_eq!(voice_err["error"]["code"], -32000, "{voice_err}");
    assert!(
        voice_err["error"]["message"]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .contains("voice"),
        "{voice_err}"
    );

    // 2. Live completion with status: error and outcome: unknown returns an explicit error.
    editor.prompt(4, session, "Indeterminate turn");
    let _ = rig.seen("prompt.submit", 1);
    rig.gateway.block_on(rig.gateway.send_stream_event(
        "message.complete",
        "adm-1",
        1,
        json!({
            "admission_id": "adm-1",
            "status": "error",
            "outcome": "unknown",
            "failure_reason": "worker lost",
        }),
    ));
    let unknown_err = editor.response(4);
    assert_eq!(unknown_err["error"]["code"], -32000, "{unknown_err}");

    // 3. Live completion with status: error (and no outcome) returns an explicit error.
    editor.prompt(5, session, "Failed turn");
    let _ = rig.seen("prompt.submit", 2);
    rig.gateway.block_on(rig.gateway.send_stream_event(
        "message.complete",
        "adm-2",
        1,
        json!({
            "admission_id": "adm-2",
            "status": "error",
            "error": "provider outage",
        }),
    ));
    let failed_err = editor.response(5);
    assert_eq!(failed_err["error"]["code"], -32000, "{failed_err}");
    assert!(
        failed_err["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("provider outage"),
        "{failed_err}"
    );

    // 4. Subsequent normal turn still succeeds cleanly.
    editor.prompt(6, session, "Normal follow-up");
    let _ = rig.seen("prompt.submit", 3);
    rig.complete("adm-3", "completed", "All good.");
    assert_eq!(editor.result(6)["stopReason"], "end_turn");
    editor.disconnect();
}

#[test]
fn retained_session_capacity_rejects_new_sessions_and_allows_reloading_existing() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let limit = talaria_app::acp::MAX_RETAINED_SESSIONS;

    let mut distinct_ids = HashSet::with_capacity(limit);
    for idx in 0..limit {
        let req_id = 100 + idx as u64;
        editor.request(req_id, "session/new", json!({"cwd": CWD, "mcpServers": []}));
        let res = editor.result(req_id);
        let sid = session_id(&res).to_owned();
        assert_metadata(&res, &sid);
        distinct_ids.insert(sid);
    }
    assert_eq!(distinct_ids.len(), limit);
    assert_eq!(rig.gateway.created_sessions().len(), limit);

    // The next distinct session/new is rejected at capacity before hitting Hermes.
    editor.request(500, "session/new", json!({"cwd": CWD, "mcpServers": []}));
    let overflow_new = editor.response(500);
    assert_eq!(overflow_new["error"]["code"], -32000, "{overflow_new}");
    let new_msg = overflow_new["error"]["message"].as_str().unwrap_or("");
    assert!(
        new_msg.to_lowercase().contains("retained") && new_msg.contains(&limit.to_string()),
        "{overflow_new}"
    );
    assert_eq!(rig.gateway.created_sessions().len(), limit);

    // Loading a new, unretained session is also rejected at capacity.
    editor.request(
        501,
        "session/load",
        json!({"sessionId": "local-session-999", "cwd": CWD, "mcpServers": []}),
    );
    let overflow_load = editor.response(501);
    assert_eq!(overflow_load["error"]["code"], -32000, "{overflow_load}");

    // Reloading an existing retained session succeeds even at capacity.
    editor.request(
        502,
        "session/load",
        json!({"sessionId": SESSION_ID, "cwd": CWD, "mcpServers": []}),
    );
    let reloaded = editor.result(502);
    assert_eq!(session_id(&reloaded), SESSION_ID);
    assert_metadata(&reloaded, SESSION_ID);

    editor.disconnect();
}

async fn write_duplex_req(
    writer: &mut tokio::io::DuplexStream,
    id: u64,
    method: &str,
    params: Value,
) {
    use tokio::io::AsyncWriteExt;

    let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
    writer
        .write_all(format!("{line}\n").as_bytes())
        .await
        .expect("write frame");
    writer.flush().await.expect("flush frame");
}

async fn read_duplex_response(
    reader: &mut tokio::io::BufReader<tokio::io::DuplexStream>,
    id: u64,
) -> Value {
    use tokio::io::AsyncBufReadExt;

    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let mut line = String::new();
        let n = tokio::time::timeout_at(deadline, reader.read_line(&mut line))
            .await
            .expect("timed out waiting for response")
            .expect("read response line");
        assert!(n > 0, "bridge closed stdout unexpectedly");
        let frame: Value = serde_json::from_str(&line).expect("valid JSON-RPC frame");
        if frame.get("method").is_none() && frame["id"] == id {
            return frame;
        }
    }
}

async fn wait_request_async(gateway: &StandaloneGateway, method: &str, nth: usize) -> Seen {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if let Some(seen) = gateway.requests(method).into_iter().nth(nth) {
            return seen;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {method} request {nth}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[test]
fn submit_retry_waits_for_reattach_after_drop_during_retry_delay() {
    let rig = Rig::new();
    let home = rig.home().to_path_buf();
    let gateway = &rig.gateway;

    gateway.block_on(async {
        let launch = talaria_app::launch::Launch {
            mode: talaria_app::launch::StartMode::New,
            model: None,
            provider: None,
            effort: None,
            profile: "fixture".into(),
            folder: PathBuf::from(CWD),
            record: None,
            bench_replay: None,
            no_ensure: true,
        };
        let connection = talaria_app::connection::ConnectionService::open(&launch, &home, None)
            .await
            .expect("open connection to fixture gateway");
        let (mut editor_write, bridge_read) = tokio::io::duplex(64 * 1024);
        let (bridge_write, editor_read) = tokio::io::duplex(64 * 1024);
        let mut reader = tokio::io::BufReader::new(editor_read);

        let bridge = tokio::spawn(talaria_app::acp::serve_streams(
            connection,
            talaria_app::acp::ServeOptions {
                submit_timeout: Duration::from_millis(120),
                submit_reconcile_delay: Duration::from_millis(200),
                ..talaria_app::acp::ServeOptions::default()
            },
            bridge_read,
            bridge_write,
        ));

        write_duplex_req(
            &mut editor_write,
            1,
            "initialize",
            json!({"protocolVersion": 1, "clientCapabilities": {}}),
        )
        .await;
        assert_eq!(
            read_duplex_response(&mut reader, 1).await["result"]["protocolVersion"],
            1
        );

        write_duplex_req(
            &mut editor_write,
            2,
            "session/new",
            json!({"cwd": CWD, "mcpServers": []}),
        )
        .await;
        let created = read_duplex_response(&mut reader, 2).await;
        let sid = created["result"]["sessionId"]
            .as_str()
            .expect("sessionId")
            .to_owned();

        let snapshot = recorded_create_snapshot();
        let epoch = &snapshot["replay_epoch"];
        let last_seq = snapshot["last_sequence"].as_u64().unwrap_or(0);
        gateway.push_method_result(
            "session.events.since",
            json!({
                "events": [],
                "latest_seq": last_seq,
                "last_sequence": last_seq,
                "epoch": epoch,
                "replay_epoch": epoch,
                "truncated": false,
                "snapshot_required": false,
                "count": 0,
            }),
        );
        gateway.queue_behavior(
            "prompt.submit",
            capabilities_fixture::mock_gateway::Behavior::Silent,
        );
        gateway.queue_behavior(
            "session.resume",
            capabilities_fixture::mock_gateway::Behavior::Delay(Duration::from_millis(450)),
        );

        write_duplex_req(
            &mut editor_write,
            3,
            "session/prompt",
            json!({"sessionId": sid, "prompt": [{"type": "text", "text": "Drop during retry delay"}]}),
        )
        .await;
        let first = wait_request_async(gateway, "prompt.submit", 0).await;

        // Wait past the 120 ms submit timeout so the retry timer is armed, then drop the socket.
        tokio::time::sleep(Duration::from_millis(160)).await;
        gateway.kill_connection().await;

        let resume = wait_request_async(gateway, "session.resume", 0).await;
        assert_ne!(resume.connection, first.connection);

        // Wait well past the original 200 ms retry timer while session.resume is still delayed.
        tokio::time::sleep(Duration::from_millis(260)).await;
        assert_eq!(
            gateway.requests("prompt.submit").len(),
            1,
            "retry timer fired before session.resume reattached on the replacement socket"
        );

        let second = wait_request_async(gateway, "prompt.submit", 1).await;
        assert_eq!(second.connection, resume.connection);
        assert_eq!(
            second.params["submission_id"],
            first.params["submission_id"]
        );
        assert!(
            second.at.duration_since(resume.at) >= Duration::from_millis(350),
            "retry arrived before delayed session.resume completed: {:?}",
            second.at.duration_since(resume.at)
        );

        gateway
            .send_stream_event(
                "message.complete",
                "adm-1",
                1,
                json!({
                    "admission_id": "adm-1",
                    "content": "Retried after reattach.",
                    "outcome": "completed",
                    "status": "complete",
                }),
            )
            .await;
        let done = read_duplex_response(&mut reader, 3).await;
        assert_eq!(done["result"]["stopReason"], "end_turn", "{done}");

        drop(editor_write);
        let outcome = tokio::time::timeout(WAIT, bridge)
            .await
            .expect("bridge shutdown")
            .expect("bridge join");
        assert_eq!(outcome, talaria_app::acp::ServeOutcome::EditorClosed);
    });
}

#[test]
fn delayed_ack_early_tagged_chunk_counts_toward_receipt() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);

    rig.gateway.queue_behavior(
        "prompt.submit",
        capabilities_fixture::mock_gateway::Behavior::Delay(Duration::from_millis(300)),
    );
    editor.prompt(3, session, "Early chunk before ack");
    let _ = rig.seen("prompt.submit", 0);

    // Emit another viewer's chunk and our own early tagged chunk before prompt.submit replies.
    rig.gateway.block_on(async {
        rig.gateway
            .send_stream_event(
                "message.delta",
                "adm-other",
                1,
                json!({"text": "Other viewer. "}),
            )
            .await;
        rig.gateway
            .send_stream_event("message.delta", "adm-1", 1, json!({"text": "Hello "}))
            .await;
    });
    editor.until("early tagged chunk", |frame| {
        chunk(frame, session) == Some("Hello ")
    });

    rig.gateway.push_method_result(
        "prompt.receipt",
        json!({
            "admission_id": "adm-1",
            "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
            "sequence": 1,
            "status": "terminal",
            "outcome": "completed",
            "authority_epoch": 1,
            "execution_generation": 1,
            "result": {
                "completed": true,
                "failed": false,
                "partial": false,
                "interrupted": false,
                "final_response": "Hello world",
            },
        }),
    );
    rig.gateway.block_on(rig.gateway.send_event(
        "session.replay_gap",
        json!({"latest_seq": 50, "replay_epoch": "epoch-early-chunk"}),
    ));

    let receipt = rig.seen("prompt.receipt", 0);
    assert_eq!(receipt.params["admission_id"], "adm-1");
    assert_eq!(editor.result(3)["stopReason"], "end_turn");

    let chunks: Vec<_> = editor
        .frames
        .iter()
        .filter_map(|frame| chunk(frame, session))
        .collect();
    assert_eq!(
        chunks,
        ["Other viewer. ", "Hello ", "world"],
        "early tagged chunk must not be repeated by receipt recovery: {:?}",
        editor.frames
    );
    editor.disconnect();
}

#[test]
fn running_receipt_keeps_gap_until_completion_supplies_suffix() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);

    editor.prompt(3, session, "Gap while still running");
    let _ = rig.seen("prompt.submit", 0);
    rig.gateway.block_on(rig.gateway.send_stream_event(
        "message.delta",
        "adm-1",
        1,
        json!({"text": "Hello "}),
    ));
    editor.until("prefix chunk before gap", |frame| {
        chunk(frame, session) == Some("Hello ")
    });

    rig.gateway.push_method_result(
        "prompt.receipt",
        json!({
            "admission_id": "adm-1",
            "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
            "sequence": 1,
            "status": "running",
            "outcome": null,
            "authority_epoch": 1,
            "execution_generation": 1,
        }),
    );
    rig.gateway.block_on(rig.gateway.send_event(
        "session.replay_gap",
        json!({"latest_seq": 50, "replay_epoch": "epoch-running-gap"}),
    ));
    let _ = rig.seen("prompt.receipt", 0);
    std::thread::sleep(Duration::from_millis(50));

    // Once text_gap is open, own chunks must not be forwarded; completion supplies the missing suffix.
    rig.gateway.block_on(rig.gateway.send_stream_event(
        "message.delta",
        "adm-1",
        1,
        json!({"text": "suppressed-post-gap-chunk"}),
    ));
    rig.complete("adm-1", "completed", "Hello from the gap");

    assert_eq!(editor.result(3)["stopReason"], "end_turn");
    let chunks: Vec<_> = editor
        .frames
        .iter()
        .filter_map(|frame| chunk(frame, session))
        .collect();
    assert_eq!(
        chunks,
        ["Hello ", "from the gap"],
        "missing suffix must be delivered once and post-gap deltas suppressed: {:?}",
        editor.frames
    );
    editor.disconnect();
}

#[test]
fn exhausted_recovery_fails_newer_prompt_then_next_prompt_recovers() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);

    // Two failing snapshot recoveries exhaust the session recovery budget.
    rig.gateway.push_method_result_after(
        "session.resume",
        Duration::from_millis(250),
        json!({"malformed": true}),
    );
    rig.gateway
        .push_method_result("session.resume", json!({"malformed": true}));
    rig.gateway.block_on(rig.gateway.send_event(
        "session.replay_gap",
        json!({"latest_seq": 50, "replay_epoch": "epoch-exhausted"}),
    ));
    let _ = rig.seen("session.resume", 0);

    editor.prompt(3, session, "Newer prompt during broken recovery");
    let _ = rig.seen("prompt.submit", 0);
    let _ = rig.seen("session.resume", 1);

    // Even if Hermes sends a completion while ReplayTracker is gapped, the exhausted recovery
    // fails prompt 3 cleanly instead of leaving the editor waiting indefinitely.
    rig.complete("adm-1", "completed", "Held behind broken recovery.");
    let failed = editor.response(3);
    assert_eq!(failed["error"]["code"], -32000, "{failed}");

    // The next prompt restarts recovery (now succeeding) and completes normally.
    editor.prompt(4, session, "Next prompt recovers session");
    let _ = rig.seen("session.resume", 2);
    let _ = rig.seen("prompt.submit", 1);
    rig.gateway.block_on(rig.gateway.send_stream_event(
        "message.delta",
        "adm-2",
        1,
        json!({"text": "Recovered next turn."}),
    ));
    rig.complete("adm-2", "completed", "Recovered next turn.");

    let recovered = editor.result(4);
    assert_eq!(recovered["stopReason"], "end_turn");
    assert!(
        editor
            .frames
            .iter()
            .any(|frame| chunk(frame, session) == Some("Recovered next turn.")),
        "{:?}",
        editor.frames
    );
    editor.disconnect();
}

#[test]
fn lost_receipt_for_untagged_completion_retried_after_reattach() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    let snapshot = recorded_create_snapshot();
    let epoch = snapshot["replay_epoch"]
        .as_str()
        .expect("replay epoch")
        .to_owned();

    editor.prompt(3, session, "Untagged completion with lost receipt");
    let submit = rig.seen("prompt.submit", 0);

    // Hold session.resume across the disconnect so we can script the post-reconnect receipt reply
    // without racing the DropBeforeReply on the first prompt.receipt call.
    rig.gateway.hold("session.resume");
    rig.gateway.queue_behavior(
        "prompt.receipt",
        capabilities_fixture::mock_gateway::Behavior::DropBeforeReply,
    );
    let seq = rig
        .gateway
        .block_on(rig.gateway.send_event("message.start", json!({})));
    rig.gateway.push_method_result(
        "session.events.since",
        json!({
            "events": [],
            "latest_seq": seq + 1,
            "last_sequence": seq + 1,
            "epoch": epoch,
            "replay_epoch": epoch,
            "truncated": false,
            "snapshot_required": false,
            "count": 0,
        }),
    );
    rig.gateway.block_on(rig.gateway.send_event_params(json!({
        "type": "message.complete",
        "session_id": SESSION_ID,
        "seq": seq + 1,
        "replay_epoch": epoch,
        "authority_epoch": 1,
        "execution_generation": 1,
        "payload": {
            "content": "Untagged finish.",
            "outcome": "completed",
            "status": "complete",
        },
    })));

    let first_receipt = rig.seen("prompt.receipt", 0);
    assert_eq!(first_receipt.params["admission_id"], "adm-1");
    let resumed = rig.seen("session.resume", 0);
    assert_ne!(resumed.connection, submit.connection);

    rig.gateway.push_method_result(
        "prompt.receipt",
        json!({
            "admission_id": "adm-1",
            "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
            "sequence": 1,
            "status": "terminal",
            "outcome": "completed",
            "authority_epoch": 1,
            "execution_generation": 1,
            "result": {
                "completed": true,
                "failed": false,
                "partial": false,
                "interrupted": false,
                "final_response": "Verified after reattach.",
            },
        }),
    );
    rig.gateway.release("session.resume");

    let _ = rig.seen("session.events.since", 0);
    let second_receipt = rig.seen("prompt.receipt", 1);
    assert_eq!(second_receipt.connection, resumed.connection);
    assert_eq!(second_receipt.params["admission_id"], "adm-1");

    assert_eq!(editor.result(3)["stopReason"], "end_turn");
    assert!(
        editor
            .frames
            .iter()
            .any(|frame| chunk(frame, session) == Some("Verified after reattach.")),
        "{:?}",
        editor.frames
    );
    editor.disconnect();
}

#[test]
fn refused_cancel_can_be_retried() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);

    rig.gateway.queue_submit_status("queued");
    rig.gateway.queue_behavior(
        "prompt.cancel",
        capabilities_fixture::mock_gateway::Behavior::Refuse("temporarily_busy".into()),
    );
    editor.prompt(3, session, "Retry refused cancel");
    let _ = rig.seen("prompt.submit", 0);

    editor.request(10, "session/cancel", json!({"sessionId": session}));
    let _ = editor.result(10);
    let first_cancel = rig.seen("prompt.cancel", 0);
    assert_eq!(first_cancel.params["admission_id"], "adm-1");

    // Allow the refusal reply to settle in the bridge, then script a successful retry.
    std::thread::sleep(Duration::from_millis(60));
    rig.gateway.push_method_result(
        "prompt.cancel",
        json!({
            "admission_id": "adm-1",
            "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
            "sequence": 1,
            "status": "terminal",
            "outcome": "cancelled",
            "authority_epoch": 1,
            "execution_generation": null,
        }),
    );

    editor.request(11, "session/cancel", json!({"sessionId": session}));
    let _ = editor.result(11);
    let second_cancel = rig.seen("prompt.cancel", 1);
    assert_eq!(second_cancel.params["admission_id"], "adm-1");

    assert_eq!(editor.result(3)["stopReason"], "cancelled");
    assert_eq!(rig.gateway.requests("prompt.cancel").len(), 2);
    assert!(rig.gateway.requests("session.interrupt").is_empty());
    editor.disconnect();
}

#[test]
fn full_pre_ack_completion_buffer_forces_receipt() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);

    rig.gateway.queue_behavior(
        "prompt.submit",
        capabilities_fixture::mock_gateway::Behavior::Delay(Duration::from_millis(350)),
    );
    rig.gateway.push_method_result(
        "prompt.receipt",
        json!({
            "admission_id": "adm-1",
            "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
            "sequence": 1,
            "status": "terminal",
            "outcome": "completed",
            "authority_epoch": 1,
            "execution_generation": 1,
            "result": {
                "completed": true,
                "failed": false,
                "partial": false,
                "interrupted": false,
                "final_response": "Reconciled after buffer overflow.",
            },
        }),
    );

    editor.prompt(3, session, "Overflow pre-ack completion buffer");
    let _ = rig.seen("prompt.submit", 0);

    // Fill the 16-entry pre-ack completion buffer with other admissions, then overflow with ours.
    for idx in 0..16 {
        rig.complete(&format!("adm-foreign-{idx}"), "completed", "Foreign turn.");
    }
    rig.complete("adm-1", "completed", "Reconciled after buffer overflow.");

    let receipt = rig.seen("prompt.receipt", 0);
    assert_eq!(receipt.params["admission_id"], "adm-1");
    assert_eq!(editor.result(3)["stopReason"], "end_turn");
    assert!(
        editor
            .frames
            .iter()
            .any(|frame| chunk(frame, session) == Some("Reconciled after buffer overflow.")),
        "{:?}",
        editor.frames
    );
    editor.disconnect();
}

#[test]
fn detached_turn_past_reattach_deadline_errors() {
    let rig = Rig::new();
    let home = rig.home().to_path_buf();
    let gateway = &rig.gateway;

    gateway.block_on(async {
        let launch = talaria_app::launch::Launch {
            mode: talaria_app::launch::StartMode::New,
            model: None,
            provider: None,
            effort: None,
            profile: "fixture".into(),
            folder: PathBuf::from(CWD),
            record: None,
            bench_replay: None,
            no_ensure: true,
        };
        let connection = talaria_app::connection::ConnectionService::open(&launch, &home, None)
            .await
            .expect("open connection to fixture gateway");
        let (mut editor_write, bridge_read) = tokio::io::duplex(64 * 1024);
        let (bridge_write, editor_read) = tokio::io::duplex(64 * 1024);
        let mut reader = tokio::io::BufReader::new(editor_read);

        let bridge = tokio::spawn(talaria_app::acp::serve_streams(
            connection,
            talaria_app::acp::ServeOptions {
                reattach_deadline: Duration::from_millis(250),
                ..talaria_app::acp::ServeOptions::default()
            },
            bridge_read,
            bridge_write,
        ));

        write_duplex_req(
            &mut editor_write,
            1,
            "initialize",
            json!({"protocolVersion": 1, "clientCapabilities": {}}),
        )
        .await;
        assert_eq!(
            read_duplex_response(&mut reader, 1).await["result"]["protocolVersion"],
            1
        );

        write_duplex_req(
            &mut editor_write,
            2,
            "session/new",
            json!({"cwd": CWD, "mcpServers": []}),
        )
        .await;
        let created = read_duplex_response(&mut reader, 2).await;
        let sid = created["result"]["sessionId"]
            .as_str()
            .expect("sessionId")
            .to_owned();

        let snapshot = recorded_create_snapshot();
        let epoch = &snapshot["replay_epoch"];
        let last_seq = snapshot["last_sequence"].as_u64().unwrap_or(0);
        gateway.push_method_result(
            "session.events.since",
            json!({
                "events": [],
                "latest_seq": last_seq,
                "last_sequence": last_seq,
                "epoch": epoch,
                "replay_epoch": epoch,
                "truncated": false,
                "snapshot_required": false,
                "count": 0,
            }),
        );

        write_duplex_req(
            &mut editor_write,
            3,
            "session/prompt",
            json!({"sessionId": sid, "prompt": [{"type": "text", "text": "Stuck detached"}]}),
        )
        .await;
        let _ = wait_request_async(gateway, "prompt.submit", 0).await;

        gateway.hold("session.resume");
        gateway.kill_connection().await;

        let failed = read_duplex_response(&mut reader, 3).await;
        assert_eq!(failed["error"]["code"], -32000, "{failed}");
        let msg = failed["error"]["message"].as_str().unwrap_or("");
        assert!(
            msg.to_lowercase().contains("reattach") || msg.to_lowercase().contains("deadline"),
            "{failed}"
        );

        gateway.release("session.resume");
        let _ = wait_request_async(gateway, "session.resume", 0).await;
        let _ = wait_request_async(gateway, "session.events.since", 0).await;

        write_duplex_req(
            &mut editor_write,
            4,
            "session/prompt",
            json!({"sessionId": sid, "prompt": [{"type": "text", "text": "Recovered after release"}]}),
        )
        .await;
        let _ = wait_request_async(gateway, "prompt.submit", 1).await;
        gateway
            .send_stream_event(
                "message.complete",
                "adm-2",
                1,
                json!({
                    "admission_id": "adm-2",
                    "content": "Back online.",
                    "outcome": "completed",
                    "status": "complete",
                }),
            )
            .await;
        let ok = read_duplex_response(&mut reader, 4).await;
        assert_eq!(ok["result"]["stopReason"], "end_turn", "{ok}");

        drop(editor_write);
        let outcome = tokio::time::timeout(WAIT, bridge)
            .await
            .expect("bridge shutdown")
            .expect("bridge join");
        assert_eq!(outcome, talaria_app::acp::ServeOutcome::EditorClosed);
    });
}

#[test]
fn session_load_during_turn_opens_text_gap() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);

    editor.prompt(3, session, "Reload mid-turn");
    let _ = rig.seen("prompt.submit", 0);
    rig.gateway.block_on(rig.gateway.send_stream_event(
        "message.delta",
        "adm-1",
        1,
        json!({"text": "Hello "}),
    ));
    editor.until("prefix before reload", |frame| {
        chunk(frame, session) == Some("Hello ")
    });

    rig.gateway.push_method_result(
        "prompt.receipt",
        json!({
            "admission_id": "adm-1",
            "ref": {"profile_id": "fixture", "session_id": SESSION_ID},
            "sequence": 1,
            "status": "running",
            "outcome": null,
            "authority_epoch": 1,
            "execution_generation": 1,
        }),
    );
    editor.request(
        4,
        "session/load",
        json!({"sessionId": SESSION_ID, "cwd": CWD, "mcpServers": []}),
    );
    let reloaded = editor.result(4);
    assert_metadata(&reloaded, SESSION_ID);
    let _ = rig.seen("prompt.receipt", 0);
    std::thread::sleep(Duration::from_millis(50));

    // Post-load deltas for this turn must be suppressed once session/load opens a text gap.
    rig.gateway.block_on(rig.gateway.send_stream_event(
        "message.delta",
        "adm-1",
        1,
        json!({"text": "suppressed-after-load"}),
    ));
    rig.complete("adm-1", "completed", "Hello after reload");

    assert_eq!(editor.result(3)["stopReason"], "end_turn");
    let chunks: Vec<_> = editor
        .frames
        .iter()
        .filter_map(|frame| chunk(frame, session))
        .collect();
    assert_eq!(
        chunks,
        ["Hello ", "after reload"],
        "session/load during a turn must suppress post-load deltas and deliver only the missing suffix: {:?}",
        editor.frames
    );
    editor.disconnect();
}

/// Open a session while Hermes holds the reply back, and let `meanwhile` happen before it.
fn open_slowly(rig: &Rig, editor: &mut Editor, load: bool, meanwhile: impl FnOnce()) -> Value {
    let (hermes, method, params) = if load {
        let params = json!({"sessionId": SESSION_ID, "cwd": CWD, "mcpServers": []});
        ("session.resume", "session/load", params)
    } else {
        let params = json!({"cwd": CWD, "mcpServers": []});
        ("session.create", "session/new", params)
    };
    rig.gateway.queue_behavior(
        hermes,
        capabilities_fixture::mock_gateway::Behavior::Delay(Duration::from_millis(700)),
    );
    editor.request(2, method, params);
    let _ = rig.seen(hermes, 0);
    meanwhile();
    editor.result(2)
}

#[test]
fn an_approval_that_comes_while_a_session_opens_reaches_the_editor() {
    for load in [false, true] {
        let rig = Rig::new();
        let mut editor = rig.editor(false);
        let opened = open_slowly(&rig, &mut editor, load, || {
            rig.approval("early", 60.0);
            rig.approval("early", 60.0);
        });
        assert_eq!(session_id(&opened), SESSION_ID, "load: {load}");
        let asked = editor.server_request("session/request_permission");
        assert_eq!(asked["params"]["sessionId"], SESSION_ID);
        assert_eq!(asked["params"]["toolCall"]["toolCallId"], "early");
        select_permission(&mut editor, &asked, "allow_once");
        rig.assert_decision(0, "early", "once");
        rig.approval("later", 60.0);
        let asked = editor.server_request("session/request_permission");
        assert_eq!(asked["params"]["toolCall"]["toolCallId"], "later");
        let asked = editor
            .frames
            .iter()
            .filter(|frame| frame["method"] == "session/request_permission")
            .count();
        assert_eq!(asked, 2, "each approval is asked once");
        editor.disconnect();
    }
}

#[test]
fn an_early_approval_that_was_settled_is_not_denied_later() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let _ = open_slowly(&rig, &mut editor, false, || {
        rig.approval("settled-early", 0.3);
        rig.gateway.block_on(
            rig.gateway
                .send_event("approval.settled", json!({"prompt_id": "settled-early"})),
        );
        rig.approval("open", 0.3);
    });
    rig.assert_decision(0, "open", "deny");
    editor.disconnect();
    assert_eq!(rig.gateway.requests("approval.respond").len(), 1);
}

#[test]
fn a_question_that_comes_while_a_session_opens_waits_for_the_outcome() {
    let rig = Rig::new();
    let mut editor = rig.editor(true);
    let mut asked = String::new();
    let _ = open_slowly(&rig, &mut editor, false, || {
        asked = rig.request_from_gateway("clarify", json!({"questions": [free_text_question()]}));
    });
    let form = editor.server_request("elicitation/create");
    assert_eq!(form["params"]["sessionId"], SESSION_ID);
    assert!(rig.gateway.answers_for(&asked).is_empty(), "refused early");
    editor.disconnect();

    // The session does not open, so nobody can be asked.
    let rig = Rig::new();
    let mut editor = rig.editor(true);
    rig.gateway.push_method_result_after(
        "session.create",
        Duration::from_millis(700),
        json!({"malformed": true}),
    );
    editor.request(2, "session/new", json!({"cwd": CWD, "mcpServers": []}));
    let _ = rig.seen("session.create", 0);
    let asked = rig.request_from_gateway("clarify", json!({"questions": [free_text_question()]}));
    assert!(editor.response(2)["error"].is_object());
    assert!(rig.reply_to_gateway(&asked).is_error);
    editor.disconnect();
}

/// The snapshot of a session in which these are already waiting for an answer.
fn snapshot_with_waiting(prompts: Value) -> Value {
    let mut snapshot = capabilities_fixture::mock_gateway::recorded_resume_snapshot();
    snapshot["session_id"] = json!(SESSION_ID);
    // Taken before anything this gateway sends.
    snapshot["last_sequence"] = json!(0);
    snapshot["prompts"] = prompts;
    snapshot
}

fn load(editor: &mut Editor, id: u64) {
    editor.request(
        id,
        "session/load",
        json!({"sessionId": SESSION_ID, "cwd": CWD, "mcpServers": []}),
    );
    assert_eq!(session_id(&editor.result(id)), SESSION_ID);
}

#[test]
fn a_loaded_session_asks_the_approval_that_was_already_waiting_once() {
    let waiting = || {
        snapshot_with_waiting(json!([{
            "kind": "approval", "prompt_id": "waiting", "execution_generation": 1,
            "command": "ls -a", "description": "List the fixture folder",
            "choices": ["once", "deny"], "timeout_s": 60,
        }]))
    };
    for event_too in [false, true] {
        let rig = Rig::new();
        let mut editor = rig.editor(false);
        rig.gateway.push_method_result_after(
            "session.resume",
            Duration::from_millis(700),
            waiting(),
        );
        editor.request(
            2,
            "session/load",
            json!({"sessionId": SESSION_ID, "cwd": CWD, "mcpServers": []}),
        );
        let _ = rig.seen("session.resume", 0);
        if event_too {
            rig.approval("waiting", 60.0);
        }
        let _ = editor.result(2);
        let asked = editor.server_request("session/request_permission");
        let call = &asked["params"]["toolCall"];
        assert_eq!(call["toolCallId"], "waiting");
        assert_eq!(call["title"], "List the fixture folder");
        assert_eq!(call["rawInput"]["command"], "ls -a");
        // Loaded again while it is open, and once more after the answer.
        rig.gateway.push_method_result("session.resume", waiting());
        load(&mut editor, 3);
        select_permission(&mut editor, &asked, "allow_once");
        rig.assert_decision(0, "waiting", "once");
        rig.gateway.push_method_result("session.resume", waiting());
        load(&mut editor, 4);
        editor.disconnect();
        let asked = editor
            .frames
            .iter()
            .filter(|frame| frame["method"] == "session/request_permission")
            .count();
        assert_eq!(asked, 1);
        assert_eq!(rig.gateway.requests("approval.respond").len(), 1);
    }
}

/// The editor shows where the command runs and why Hermes asks, whichever way the card reaches it.
#[test]
fn an_editor_is_told_where_a_command_runs_and_why_hermes_asks() {
    let card = |facts: bool| {
        let mut card = json!({
            "kind": "approval", "prompt_id": "place", "execution_generation": 1,
            "command": "ls -a", "description": "List the fixture folder",
            "choices": ["once", "deny"], "timeout_s": 60,
        });
        if facts {
            card["why"] = json!("Asked because approvals are set to Manual.");
            card["runs_on"] = json!("device");
            card["boundary"] = json!({
                "host": "device", "availability": "verified",
                "mounts": {"scope": "device", "source": "configured"},
                "network": {"policy": "unrestricted", "source": "configured"},
            });
        }
        card
    };
    for (waiting, facts) in [(false, true), (true, true), (false, false), (true, false)] {
        let case = format!("waiting: {waiting}, facts: {facts}");
        let rig = Rig::new();
        let mut editor = rig.editor(false);
        let prompts = if waiting {
            json!([card(facts)])
        } else {
            json!([])
        };
        rig.gateway
            .push_method_result("session.resume", snapshot_with_waiting(prompts));
        load(&mut editor, 2);
        if !waiting {
            rig.gateway
                .block_on(rig.gateway.approval_request_with(card(facts)));
        }
        let asked = editor.server_request("session/request_permission");
        let call = &asked["params"]["toolCall"];
        assert_eq!(call["title"], "List the fixture folder", "{case}");
        let expected = if facts {
            json!([{"type": "content", "content": {"type": "text", "text":
                "Runs on your own computer, not where the agent runs.\n\n\
                 Hermes: Asked because approvals are set to Manual."}}])
        } else {
            Value::Null
        };
        assert_eq!(call["content"], expected, "{case}");
        editor.disconnect();
    }
}

/// A kind of approval that the contract does not list goes to the person at the editor with its
/// word and the text of Hermes, and only their choice answers it.
#[test]
fn an_editor_is_asked_about_an_approval_of_a_new_kind() {
    let card = || {
        json!({
            "kind": "approval", "approval_kind": "spend", "prompt_id": "paid",
            "execution_generation": 1, "command": "<video_generate> (start a paid video)",
            "description": "$1.20 for 8 seconds of video.", "choices": ["once", "deny"],
            "timeout_s": 60,
        })
    };
    for waiting in [false, true] {
        let rig = Rig::new();
        let mut editor = rig.editor(false);
        let prompts = if waiting { json!([card()]) } else { json!([]) };
        rig.gateway
            .push_method_result("session.resume", snapshot_with_waiting(prompts));
        load(&mut editor, 2);
        if !waiting {
            rig.gateway
                .block_on(rig.gateway.approval_request_with(card()));
        }
        let asked = editor.server_request("session/request_permission");
        let call = &asked["params"]["toolCall"];
        assert_eq!(call["title"], "$1.20 for 8 seconds of video.");
        assert_eq!(
            call["content"][0]["content"]["text"],
            "Kind of approval: spend"
        );
        assert!(rig.gateway.requests("approval.respond").is_empty());
        select_permission(&mut editor, &asked, "allow_once");
        rig.assert_decision(0, "paid", "once");
        editor.disconnect();
    }
}

/// Hermes 1.1 asks about several scheduled jobs on one card and refuses an allow that does not
/// name them. The editor is told the number first, whichever way the card reaches it.
#[test]
fn allowing_a_card_with_several_jobs_names_them_to_hermes() {
    let card = || {
        json!({
            "kind": "approval", "prompt_id": "jobs", "execution_generation": 1,
            "command": "<cronjob_manage> (schedule \"one\")",
            "description": "Schedule these 2 jobs:",
            "choices": ["once", "deny"], "timeout_s": 60,
            "jobs": [{"index": 1, "name": "one"}, {"index": 2, "name": "two"}],
        })
    };
    for (waiting, option, choice) in [
        (false, "allow_once", "once"),
        (false, "reject_once", "deny"),
        (true, "allow_once", "once"),
        (true, "reject_once", "deny"),
    ] {
        let case = format!("waiting: {waiting}, {choice}");
        let rig = Rig::new();
        let mut editor = rig.editor(false);
        let prompts = if waiting { json!([card()]) } else { json!([]) };
        rig.gateway
            .push_method_result("session.resume", snapshot_with_waiting(prompts));
        load(&mut editor, 2);
        if !waiting {
            rig.gateway
                .block_on(rig.gateway.approval_request_with(card()));
        }
        let asked = editor.server_request("session/request_permission");
        assert_eq!(
            asked["params"]["toolCall"]["title"],
            "All 2 jobs or none: \"one\", \"two\". To keep only some, deny and tell Hermes which.\n\
             Schedule these 2 jobs:",
            "{case}"
        );
        select_permission(&mut editor, &asked, option);
        let mut expected = json!({
            "session_id": SESSION_ID,
            "execution_generation": 1,
            "prompt_id": "jobs",
            "choice": choice,
        });
        if choice == "once" {
            expected["include"] = json!([1, 2]);
        }
        assert_eq!(rig.seen("approval.respond", 0).params, expected, "{case}");
        editor.disconnect();
    }
}

/// Events were lost, and with them the request for an approval. Only the new snapshot holds it.
#[test]
fn an_approval_that_is_only_in_the_snapshot_after_lost_events_is_asked_once() {
    let rig = Rig::new();
    let mut editor = rig.editor(false);
    let created = editor.new_session();
    let session = session_id(&created);
    rig.approval("asked-before", 60.0);
    let before = editor.server_request("session/request_permission");
    let approval = |id: &str| {
        json!({
            "kind": "approval", "prompt_id": id, "execution_generation": 1,
            "command": "ls -a", "description": "List the fixture folder",
            "choices": ["once", "deny"], "timeout_s": 60,
        })
    };
    let lose_events = |latest: u64, waiting: &[&str]| {
        rig.gateway.push_method_result(
            "session.resume",
            snapshot_with_waiting(waiting.iter().map(|id| approval(id)).collect()),
        );
        rig.gateway.block_on(rig.gateway.send_event(
            "session.replay_gap",
            json!({"latest_seq": latest, "replay_epoch": "epoch-lost"}),
        ));
    };
    lose_events(50, &["asked-before", "lost"]);
    let asked = editor.server_request("session/request_permission");
    assert_eq!(asked["params"]["sessionId"], session);
    let call = &asked["params"]["toolCall"];
    assert_eq!(call["toolCallId"], "lost");
    assert_eq!(call["title"], "List the fixture folder");
    assert_eq!(call["rawInput"]["command"], "ls -a");

    // Events are lost once more while both are open: neither is asked again.
    lose_events(90, &["asked-before", "lost"]);
    let _ = rig.seen("session.resume", 1);
    select_permission(&mut editor, &asked, "allow_once");
    rig.assert_decision(0, "lost", "once");
    select_permission(&mut editor, &before, "allow_once");
    rig.assert_decision(1, "asked-before", "once");

    // A snapshot from before the answers arrived holds them still. Only the new one is asked.
    lose_events(130, &["asked-before", "lost", "new"]);
    let _ = editor.until("the new approval", |frame| {
        frame["params"]["toolCall"]["toolCallId"] == "new"
    });
    let asked: Vec<_> = editor
        .frames
        .iter()
        .filter(|frame| frame["method"] == "session/request_permission")
        .map(|frame| &frame["params"]["toolCall"]["toolCallId"])
        .collect();
    assert_eq!(asked, ["asked-before", "lost", "new"]);
    editor.disconnect();
}

#[test]
fn closing_the_editor_leaves_open_what_waited_before_it_came() {
    let rig = Rig::new();
    let mut editor = rig.editor(true);
    rig.gateway.push_method_result(
        "session.resume",
        snapshot_with_waiting(json!([
            {
                "kind": "approval", "prompt_id": "before", "execution_generation": 1,
                "command": "ls", "choices": ["once", "deny"], "timeout_s": 1,
            },
            {
                "kind": "clarify", "prompt_id": "which", "execution_generation": 1,
                "question": "Which region?", "choices": ["east", "west"], "timeout_s": 1,
            },
        ])),
    );
    load(&mut editor, 2);
    let mut asked = [(); 2].map(|()| {
        let request = editor.until("a waiting request", |frame| {
            frame["method"].is_string() && frame.get("id").is_some()
        });
        request["method"].as_str().map(str::to_owned)
    });
    asked.sort();
    assert_eq!(
        asked.each_ref().map(Option::as_deref),
        [
            Some("elicitation/create"),
            Some("session/request_permission")
        ]
    );
    // Past its limit, which is for Hermes to keep.
    std::thread::sleep(Duration::from_millis(1_500));
    rig.approval("during", 60.0);
    let _ = editor.server_request("session/request_permission");
    editor.disconnect();
    rig.assert_decision(0, "during", "deny");
    assert_eq!(rig.gateway.requests("approval.respond").len(), 1);
    assert!(rig.gateway.requests("clarify.respond").is_empty());
}

#[test]
fn a_loaded_session_asks_the_question_that_was_already_waiting() {
    for elicitation in [true, false] {
        let rig = Rig::new();
        let mut editor = rig.editor(elicitation);
        rig.gateway.push_method_result(
            "session.resume",
            snapshot_with_waiting(json!([{
                "kind": "clarify", "prompt_id": "which", "execution_generation": 1,
                "question": "Which region?", "choices": ["east", "west"],
            }])),
        );
        load(&mut editor, 2);
        if elicitation {
            let form = editor.server_request("elicitation/create");
            assert_eq!(form["params"]["message"], "Which region?");
        } else {
            // Another viewer may be about to answer it, so loading must not skip it.
            editor.until("a notice about the open question", |frame| {
                chunk(frame, SESSION_ID).is_some_and(|text| text.contains("Which region?"))
            });
            editor.disconnect();
            assert!(rig.gateway.requests("clarify.respond").is_empty());
        }
    }
}
