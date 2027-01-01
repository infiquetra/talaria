//! The fixtures under `fixtures/frames/` exist, replay in order through the shared decode
//! function, and carry the evidence each scenario promises.
//!
//! These tests read the real files. They fail with the message
//! `expected thirty-six fixtures in fixtures/frames, found N` when a file is missing. A failure
//! names the fixture and the rule, never the content of a frame. The directory also holds
//! the model-switch and the three queue recordings, covered by their own replay tests.

use crate::support;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use hermes_client::{
    Decoded, Generation, Inbound, MalformedKind, ReplayItem, ReplaySource, Responder, Speed,
    decode_frame,
};
use serde_json::Value;
use tokio::sync::mpsc;

const NAMES: [&str; 32] = [
    "background-work",
    "attachments-mention-image",
    "plain-answer",
    "tool-diff",
    "approval",
    "clarification",
    "interrupted",
    "subagent-batch",
    "subagent-control",
    "queued-prompt",
    "slash-palette",
    "rewind-and-rollback",
    "context-compaction",
    "shell-and-btw",
    "todo-checklist",
    "permissions-cd",
    "hermes-commands",
    "session-picker",
    "model-switch",
    "queue-edit-remove",
    "queue-steer",
    "queue-move-send-now",
    "fleet-registry",
    "fleet-peek",
    "bg-launch",
    "review-session-info",
    "review-oneshot",
    "edit-and-resume",
    "profiles",
    "p5-09-hivecode-skill",
    "sudo-prompt",
    "secret-prompt",
];

/// What each fixture's header must list as `expectedStatuses`, from the scenario table.
fn expected_statuses(name: &str) -> &'static [&'static str] {
    match name {
        "interrupted" => &["interrupted"],
        "queued-prompt" => &["complete", "complete"],
        "rewind-and-rollback" => &["complete", "complete", "complete"],
        "context-compaction" => &["complete"; 17],
        // The permissions run holds no turn, so no turn ever completes.
        "permissions-cd" => &[],
        // The command scenario submits no prompt, so no turn ends in the recording.
        "hermes-commands" => &[],
        // The picker and the model switch submit no prompt either.
        "session-picker" => &["complete"],
        "model-switch" => &[],
        // The queue scenarios settle two of their prompts without a status, so their
        // headers list the outcome the turn ended with.
        "queue-edit-remove" => &["cancelled", "cancelled", "complete", "complete", "complete"],
        "queue-steer" => &["complete", "steered"],
        "queue-move-send-now" => &[
            "cancelled",
            "interrupted",
            "complete",
            "complete",
            "complete",
        ],
        // The finished turn, then the probe turn after its approval was denied.
        "fleet-registry" => &["complete", "complete"],
        // The shell command, the queued reply, and the denied command, across two sessions.
        "fleet-peek" => &["complete", "complete", "complete"],
        // The launch detaches as soon as the prompt is admitted, before any turn ends.
        "bg-launch" => &[],
        // The review only reads the session and drafts one message; no turn runs.
        "review-session-info" | "review-oneshot" => &[],
        // The profiles list reads no session and runs no turn.
        "profiles" => &[],
        // The sudo and secret recordings hold an empty expectedStatuses header.
        "sudo-prompt" | "secret-prompt" => &[],
        _ => &["complete"],
    }
}

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("fixtures/frames")
}

/// The `*.jsonl` files directly inside `fixtures/frames`, in name order. A missing directory
/// counts as none.
fn jsonl_files() -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(fixtures_dir()) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .collect();
    files.sort();
    files
}

/// Asserts the listed fixtures exist, then returns `(name, path)` for each, in the order of
/// `NAMES`. Every test in this file starts here so that none of them can index into a missing
/// file.
fn listed_fixtures() -> Vec<(&'static str, PathBuf)> {
    let files = jsonl_files();
    assert!(
        files.len() == 36,
        "expected thirty-six fixtures in fixtures/frames, found {}",
        files.len()
    );
    // The progress journal has its own reader; the idempotency capture has its own checks.
    assert!(files.contains(&fixtures_dir().join("p5-04-model-options.jsonl")));
    assert!(files.contains(&fixtures_dir().join("p5-05-progress.jsonl")));
    assert!(files.contains(&fixtures_dir().join("p5-02-idempotency.jsonl")));
    // The goal completion recording is reduced by talaria-app's automation replay test.
    assert!(files.contains(&fixtures_dir().join("goal-completion-shared.jsonl")));
    NAMES
        .iter()
        .map(|name| {
            let path = fixtures_dir().join(format!("{name}.jsonl"));
            assert!(
                files.contains(&path),
                "expected fixture {name}.jsonl in fixtures/frames"
            );
            (*name, path)
        })
        .collect()
}

/// Every line of a fixture, parsed. A line that is not JSON fails with the file name and number.
fn records(name: &str, path: &PathBuf) -> Vec<Value> {
    let text =
        std::fs::read_to_string(path).unwrap_or_else(|_| panic!("{name}.jsonl could not be read"));
    assert!(
        text.ends_with('\n'),
        "{name}.jsonl does not end with a newline"
    );
    text.lines()
        .enumerate()
        .map(|(index, line)| {
            serde_json::from_str(line)
                .unwrap_or_else(|_| panic!("{name}.jsonl line {} is not JSON", index + 1))
        })
        .collect()
}

/// `(event type, params)` of every inbound event frame, in file order.
fn inbound_events(records: &[Value]) -> Vec<(String, Value)> {
    records
        .iter()
        .filter(|record| record["kind"] == "frame" && record["dir"] == "in")
        .filter(|record| record["frame"]["method"] == "event")
        .filter_map(|record| {
            let params = &record["frame"]["params"];
            Some((params["type"].as_str()?.to_owned(), params.clone()))
        })
        .collect()
}

fn position(events: &[(String, Value)], kind: &str, from: usize) -> Option<usize> {
    events
        .iter()
        .enumerate()
        .skip(from)
        .find(|(_, (event_kind, _))| event_kind == kind)
        .map(|(index, _)| index)
}

/// How a turn ended: its `status`, or its `outcome` when it settled without a status. The
/// recorder that wrote the headers uses the same rule, so a turn that was cancelled or
/// steered reads the same here as it does there.
fn turn_status(payload: &Value) -> String {
    ["status", "outcome"]
        .iter()
        .filter_map(|key| payload[*key].as_str())
        .find(|text| !text.is_empty())
        .unwrap_or_default()
        .to_owned()
}

fn completed_statuses(events: &[(String, Value)]) -> Vec<String> {
    events
        .iter()
        .filter(|(kind, _)| kind == "message.complete")
        .map(|(_, params)| turn_status(&params["payload"]))
        .collect()
}

#[test]
fn listed_fixtures_exist() {
    let fixtures = listed_fixtures();
    assert_eq!(fixtures.len(), NAMES.len());
    assert_eq!(fixtures.len(), 32);
}

#[test]
fn each_has_v3_header_and_gapless_seq() {
    for (name, path) in listed_fixtures() {
        let records = records(name, &path);
        let header = &records[0];
        assert_eq!(header["kind"], "header", "{name}: line 1 is not a header");
        assert_eq!(header["version"], 3, "{name}: header version is not 3");
        for field in ["startedAt", "endpoint"] {
            assert!(
                header[field].as_str().is_some_and(|text| !text.is_empty()),
                "{name}: header has no {field}"
            );
        }
        assert!(
            header["subprotocols"].is_array(),
            "{name}: header has no subprotocols list"
        );
        let scenario = header["scenario"].as_str();
        let expected = if name == "p5-09-hivecode-skill"
            && scenario == Some("p5-09-hivecode-skill-synthetic")
        {
            "p5-09-hivecode-skill-synthetic"
        } else {
            name
        };
        assert_eq!(
            scenario,
            Some(expected),
            "{name}: header scenario does not match the file name"
        );
        let wanted: Vec<&str> = expected_statuses(name).to_vec();
        let listed: Vec<&str> = header["expectedStatuses"]
            .as_array()
            .map(|list| list.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        assert_eq!(listed, wanted, "{name}: header expectedStatuses");

        let mut last_t_ms = 0_u64;
        for (index, record) in records.iter().enumerate().skip(1) {
            let line = index + 1;
            assert_eq!(
                record["seq"].as_u64(),
                Some(index as u64),
                "{name} line {line}: seq is not gapless from 1"
            );
            let kind = record["kind"].as_str().unwrap_or("");
            assert!(
                kind == "frame" || kind == "dropped",
                "{name} line {line}: unexpected record kind"
            );
            let t_ms = record["tMs"].as_u64();
            assert!(t_ms.is_some(), "{name} line {line}: tMs missing");
            let t_ms = t_ms.unwrap_or(0);
            assert!(t_ms >= last_t_ms, "{name} line {line}: tMs went backwards");
            last_t_ms = t_ms;
            if kind == "frame" {
                assert!(
                    matches!(record["dir"].as_str(), Some("in" | "out")),
                    "{name} line {line}: dir is neither in nor out"
                );
                assert!(
                    record["generation"].as_u64().is_some(),
                    "{name} line {line}: generation missing"
                );
            }
        }
    }
}

#[test]
fn each_ends_with_expected_status() {
    for (name, path) in listed_fixtures() {
        let source = ReplaySource::open(&path)
            .unwrap_or_else(|error| panic!("{name}: could not open the fixture: {error}"));
        assert!(!source.truncated(), "{name}: the recording is cut short");
        // The same rule the `replay` command uses for "final statuses".
        let statuses: Vec<String> = source
            .inbound()
            .filter(|frame| {
                frame.frame["method"] == "event"
                    && frame.frame["params"]["type"] == "message.complete"
            })
            .map(|frame| turn_status(&frame.frame["params"]["payload"]))
            .collect();
        if matches!(name, "sudo-prompt" | "secret-prompt") {
            assert_eq!(
                statuses.len(),
                1,
                "{name}: expected one message.complete event"
            );
            assert!(
                source.header().expected_statuses.is_empty(),
                "{name}: header expectedStatuses"
            );
        } else {
            let wanted: Vec<String> = expected_statuses(name)
                .iter()
                .map(|status| (*status).to_owned())
                .collect();
            assert_eq!(statuses, wanted, "{name}: final statuses");
            assert_eq!(
                source.header().expected_statuses,
                wanted,
                "{name}: header expectedStatuses"
            );
        }
    }
}

#[tokio::test]
async fn each_replays_recorded_inbound_sequence() {
    for (name, path) in listed_fixtures() {
        // What the recorder wrote, read straight from the file.
        let written: Vec<(u64, Value)> = records(name, &path)
            .iter()
            .filter(|record| record["kind"] == "frame" && record["dir"] == "in")
            .filter(|record| !record["frame"].is_null())
            .map(|record| {
                (
                    record["generation"].as_u64().unwrap_or(0),
                    record["frame"].clone(),
                )
            })
            .collect();
        assert!(!written.is_empty(), "{name}: no inbound frames recorded");

        let source = ReplaySource::open(&path)
            .unwrap_or_else(|error| panic!("{name}: could not open the fixture: {error}"));
        let (sink, mut receiver) = mpsc::channel(written.len() + 1);
        let sent = source
            .run(Speed::Instant, sink)
            .await
            .unwrap_or_else(|error| panic!("{name}: replay failed: {error}"));
        let mut items: Vec<ReplayItem> = Vec::new();
        while let Ok(item) = receiver.try_recv() {
            items.push(item);
        }
        assert_eq!(sent, written.len(), "{name}: frames sent");
        assert_eq!(items.len(), written.len(), "{name}: frames received");

        let swallowed = Arc::new(AtomicU64::new(0));
        for (index, (item, (generation, frame))) in items.iter().zip(&written).enumerate() {
            let number = index + 1;
            assert_eq!(
                item.generation, *generation,
                "{name}: frame {number} generation"
            );
            let parsed: Value = serde_json::from_str(&item.text)
                .unwrap_or_else(|_| panic!("{name}: replayed frame {number} is not JSON"));
            assert_eq!(&parsed, frame, "{name}: replayed frame {number} differs");

            // Through the same decode function the live reader uses.
            let counter = Arc::clone(&swallowed);
            let decoded = decode_frame(
                Generation(item.generation),
                item.text.as_bytes(),
                &mut |_id| Responder::detached(Arc::clone(&counter)),
            );
            if let Decoded::Inbound(Inbound::Event(event)) = &decoded {
                assert_eq!(
                    event.raw, frame["params"],
                    "{name}: frame {number} lost raw event data"
                );
            }
            let is_response = frame.get("method").is_none()
                && !frame["id"].is_null()
                && (frame.get("result").is_some() || frame.get("error").is_some());
            match decoded {
                Decoded::Reply(_) => assert!(
                    is_response,
                    "{name}: frame {number} decoded as a reply but is not a response"
                ),
                Decoded::Inbound(Inbound::Malformed(malformed)) => assert!(
                    !matches!(
                        malformed.kind,
                        MalformedKind::NotJson | MalformedKind::NotObject
                    ),
                    "{name}: frame {number} was stored as JSON but decodes as not JSON"
                ),
                Decoded::Inbound(Inbound::Event(_) | Inbound::ServerRequest(_)) => assert!(
                    !is_response,
                    "{name}: frame {number} is a response but decoded as an inbound item"
                ),
                Decoded::Inbound(Inbound::Closed(_)) => {
                    panic!("{name}: frame {number} decoded as a closed connection")
                }
            }
        }
    }
}

/// Issue #223: a catalogue with a skill, two completion replies, five slash replies, and a
/// finished turn. Requests are matched to replies in file order because a later call can reuse
/// an earlier JSON-RPC id.
fn slash_palette_evidence(name: &str, records: &[Value], events: &[(String, Value)]) {
    let catalog = records.iter().any(|record| {
        record["dir"] == "in"
            && record["frame"]["result"]["skills"]
                .as_object()
                .is_some_and(|skills| !skills.is_empty())
    });
    assert!(catalog, "{name}: no commands.catalog result with a skill");
    let mut method_for: std::collections::HashMap<i64, String> = std::collections::HashMap::new();
    let mut complete = 0;
    let mut exec = 0;
    for record in records {
        let frame = &record["frame"];
        let Some(id) = frame["id"].as_i64() else {
            continue;
        };
        if record["dir"] == "out" {
            if let Some(method) = frame["method"].as_str() {
                method_for.insert(id, method.to_owned());
            }
        } else if record["dir"] == "in" {
            let Some(method) = method_for.get(&id) else {
                continue;
            };
            let replied = frame.get("result").is_some() || frame.get("error").is_some();
            if !replied {
                continue;
            }
            if method == "complete.slash" && frame["result"]["items"].is_array() {
                complete += 1;
            }
            if method == "slash.exec" {
                exec += 1;
            }
        }
    }
    assert_eq!(complete, 2, "{name}: complete.slash results");
    assert_eq!(exec, 5, "{name}: slash.exec replies");
    assert!(
        events.iter().any(|(kind, _)| kind == "message.complete"),
        "{name}: no message.complete"
    );
}

/// Issue #236. The recording shows the attach reads, the command steps, the mode round trip
/// and the control updates they produced.
fn hermes_commands_evidence(name: &str, records: &[Value], events: &[(String, Value)]) {
    let mut method_for: std::collections::HashMap<i64, String> = std::collections::HashMap::new();
    let (mut control, mut gets, mut exec) = (0_usize, 0_usize, 0_usize);
    for record in records {
        let frame = &record["frame"];
        let Some(id) = frame["id"].as_i64() else {
            continue;
        };
        if record["dir"] == "out" {
            if let Some(method) = frame["method"].as_str() {
                method_for.insert(id, method.to_owned());
            }
        } else if record["dir"] == "in" {
            let Some(method) = method_for.get(&id) else {
                continue;
            };
            let replied = frame.get("result").is_some() || frame.get("error").is_some();
            if !replied {
                continue;
            }
            match method.as_str() {
                "session.control.read" => control += 1,
                "config.get" => gets += 1,
                "slash.exec" => exec += 1,
                _ => {}
            }
        }
    }
    assert_eq!(control, 2, "{name}: session.control.read replies");
    assert_eq!(gets, 5, "{name}: config.get replies");
    assert_eq!(exec, 15, "{name}: slash.exec replies");
    let updates = events
        .iter()
        .filter(|(kind, _)| kind == "session.control.update")
        .count();
    assert!(
        updates >= 5,
        "{name}: session.control.update events: {updates}"
    );
    assert!(
        !events.iter().any(|(kind, _)| kind == "message.complete"),
        "{name}: the recording holds no turn"
    );
}

#[test]
fn scenario_evidence_present() {
    for (name, path) in listed_fixtures() {
        let records = records(name, &path);
        let events = inbound_events(&records);
        // The profiles recording is calls only: it lists and describes, and no
        // turn runs, so no session event exists to assert on.
        if name != "profiles" {
            assert!(!events.is_empty(), "{name}: no inbound events");
        }
        match name {
            "subagent-control" => {
                let source = hermes_client::ReplaySource::open(&path).expect("control recording");
                let methods: Vec<&str> = source
                    .outbound()
                    .filter_map(|row| row.frame["method"].as_str())
                    .collect();
                for method in [
                    "subagent.list",
                    "subagent.tail",
                    "subagent.steer",
                    "subagent.interrupt",
                ] {
                    assert!(methods.contains(&method), "{name}: missing {method}");
                }
                assert!(
                    events
                        .iter()
                        .any(|(kind, params)| kind == "subagent.complete"
                            && params["payload"]["status"] == "interrupted")
                );
            }
            "plain-answer" => {
                assert!(
                    position(&events, "message.delta", 0).is_some(),
                    "{name}: no message.delta"
                );
                assert!(
                    position(&events, "tool.start", 0).is_none(),
                    "{name}: a tool.start appears in a no-tools scenario"
                );
            }
            "tool-diff" => {
                let has_diff = events.iter().any(|(kind, params)| {
                    kind == "tool.complete"
                        && params["payload"]["inline_diff"]
                            .as_str()
                            .is_some_and(|diff| !diff.is_empty())
                });
                assert!(
                    has_diff,
                    "{name}: no tool.complete with a non-empty inline_diff"
                );
            }
            "approval" => {
                let request = position(&events, "approval.request", 0);
                assert!(request.is_some(), "{name}: no approval.request");
                let settled = position(&events, "approval.settled", request.unwrap_or(0));
                assert!(
                    settled.is_some(),
                    "{name}: no approval.settled after the approval.request"
                );
            }
            "clarification" => {
                let request = position(&events, "clarify.request", 0);
                assert!(request.is_some(), "{name}: no clarify.request");
                let settled = position(&events, "clarify.settled", request.unwrap_or(0));
                assert!(
                    settled.is_some(),
                    "{name}: no clarify.settled after the clarify.request"
                );
            }
            "interrupted" => {
                assert!(
                    completed_statuses(&events)
                        .iter()
                        .any(|status| status == "interrupted"),
                    "{name}: no message.complete with status interrupted"
                );
            }
            "subagent-batch" => {
                assert!(
                    position(&events, "subagent.start", 0).is_some(),
                    "{name}: no subagent.start"
                );
                assert!(
                    position(&events, "subagent.complete", 0).is_some(),
                    "{name}: no subagent.complete"
                );
            }
            "attachments-mention-image" => {
                assert_eq!(
                    completed_statuses(&events),
                    ["complete"],
                    "{name}: message.complete statuses"
                );
                let outbound: Vec<&Value> = records
                    .iter()
                    .filter(|record| record["kind"] == "frame" && record["dir"] == "out")
                    .map(|record| &record["frame"])
                    .collect();
                let call = |method: &str| {
                    outbound
                        .iter()
                        .find(|frame| frame["method"] == method)
                        .unwrap_or_else(|| panic!("{name}: no outbound {method}"))
                };
                assert_eq!(call("complete.path")["params"]["word"], "@calc", "{name}");
                let _ = call("image.attach_bytes");
                let submit = call("prompt.submit");
                assert_eq!(
                    submit["params"]["text"], "[Image #1] What colour is this image? One word.",
                    "{name}"
                );
                assert!(
                    submit["params"]["attachments"].is_array(),
                    "{name}: prompt.submit has no attachments"
                );
                let _ = call("session.resume");
            }
            "permissions-cd" => {
                let out: Vec<&Value> = records
                    .iter()
                    .filter(|record| record["kind"] == "frame" && record["dir"] == "out")
                    .collect();
                let sets = out
                    .iter()
                    .filter(|record| record["frame"]["method"] == "config.set")
                    .count();
                assert!(
                    sets >= 2,
                    "{name}: {sets} outbound config.set frames, want at least 2"
                );
                assert!(
                    out.iter()
                        .all(|record| record["frame"]["method"] != "session.cwd.set"),
                    "{name}: a raw session.cwd.set was recorded"
                );
                assert!(
                    position(&events, "session.info", 0).is_some(),
                    "{name}: no session.info"
                );
                assert!(
                    position(&events, "session.updated", 0).is_some(),
                    "{name}: no session.updated"
                );
            }
            "edit-and-resume" => {
                let resume = records
                    .iter()
                    .find(|record| record["frame"]["method"] == "session.resume")
                    .unwrap_or_else(|| panic!("{name}: no session.resume"));
                let id = &resume["frame"]["id"];
                let rows = records
                    .iter()
                    .filter(|record| record["dir"] == "in" && record["frame"]["id"] == *id)
                    .find_map(|record| record["frame"]["result"]["display_messages"].as_array())
                    .unwrap_or_else(|| panic!("{name}: no rows in the answer"));
                assert!(
                    rows.iter()
                        .any(|row| row["role"] == "tool" && row["name"] == "patch"),
                    "{name}: no stored edit"
                );
            }
            "queued-prompt" => {
                let first_complete = position(&events, "message.complete", 0);
                assert!(first_complete.is_some(), "{name}: no message.complete");
                let first_complete = first_complete.unwrap_or(0);
                let first_start = position(&events, "message.start", 0);
                assert!(first_start.is_some(), "{name}: no message.start");
                // The second turn starts only after the first one completed.
                let second_start = position(&events, "message.start", first_complete + 1);
                assert!(
                    second_start.is_some(),
                    "{name}: no second message.start after the first message.complete"
                );
                assert_eq!(
                    completed_statuses(&events),
                    ["complete", "complete"],
                    "{name}: message.complete statuses"
                );
            }
            "slash-palette" => slash_palette_evidence(name, &records, &events),
            "rewind-and-rollback" => {
                let sent: Vec<&Value> = records
                    .iter()
                    .filter(|record| record["dir"] == "out")
                    .map(|record| &record["frame"])
                    .collect();
                for method in [
                    "rollback.list",
                    "rollback.diff",
                    "rollback.restore",
                    "rollback.session_diff",
                ] {
                    assert!(
                        sent.iter().any(|frame| frame["method"] == method),
                        "{name}: no outbound {method}"
                    );
                }
                assert!(
                    sent.iter().any(|frame| frame["method"] == "session.mutate"
                        && frame["params"]["operation"] == "rewind"),
                    "{name}: no session.mutate with operation rewind"
                );
                assert!(
                    position(&events, "session.updated", 0).is_some(),
                    "{name}: no session.updated after the rewind"
                );
            }
            "context-compaction" => {
                assert!(
                    position(&events, "session.updated", 0).is_some(),
                    "{name}: no session.updated"
                );
            }
            "background-work" => {
                assert!(
                    position(&events, "background.complete", 0).is_some(),
                    "{name}: no background.complete"
                );
                for method in [
                    "process.list",
                    "process.kill",
                    "prompt.background",
                    "process.stop",
                ] {
                    assert!(
                        records
                            .iter()
                            .any(|record| record["dir"] == "out"
                                && record["frame"]["method"] == method),
                        "{name}: no {method}"
                    );
                }
            }
            "shell-and-btw" => {
                assert!(
                    position(&events, "btw.complete", 0).is_some(),
                    "{name}: no btw.complete"
                );
                let refused = records.iter().any(|record| {
                    record["kind"] == "frame"
                        && record["dir"] == "in"
                        && record["frame"]["error"]["data"]["reason"] == "dangerous_command"
                });
                assert!(refused, "{name}: no dangerous_command refusal");
            }
            "todo-checklist" => {
                assert!(
                    position(&events, "todo.updated", 0).is_some(),
                    "{name}: no todo.updated"
                );
            }
            "hermes-commands" => hermes_commands_evidence(name, &records, &events),
            "session-picker" => {
                assert!(
                    position(&events, "session.updated", 0).is_some()
                        || position(&events, "message.complete", 0).is_some(),
                    "{name}: no session event"
                );
            }
            "model-switch" => {
                let sent: Vec<&Value> = records
                    .iter()
                    .filter(|record| record["dir"] == "out")
                    .map(|record| &record["frame"])
                    .collect();
                let mutations = sent
                    .iter()
                    .filter(|frame| frame["method"] == "session.mutate")
                    .count();
                assert!(
                    mutations >= 3,
                    "{name}: {mutations} outbound session.mutate frames, want at least 3"
                );
            }
            "fleet-registry" => {
                let sent: Vec<&Value> = records
                    .iter()
                    .filter(|record| record["dir"] == "out")
                    .map(|record| &record["frame"])
                    .collect();
                for method in ["session.list", "session.active_list", "approval.pending"] {
                    assert!(
                        sent.iter().any(|frame| frame["method"] == method),
                        "{name}: no outbound {method}"
                    );
                }
                assert!(
                    position(&events, "approval.request", 0).is_some(),
                    "{name}: no approval.request"
                );
            }
            "bg-launch" => {
                let sent: Vec<&Value> = records
                    .iter()
                    .filter(|record| record["dir"] == "out")
                    .map(|record| &record["frame"])
                    .collect();
                let create = sent
                    .iter()
                    .find(|frame| frame["method"] == "session.create")
                    .expect("bg-launch: no session.create");
                assert_eq!(create["params"]["source"], "tui", "{name}: create source");
                assert!(
                    create["params"]["request_id"].is_string(),
                    "{name}: create has no request_id"
                );
                assert!(
                    sent.iter().any(|frame| frame["method"] == "prompt.submit"),
                    "{name}: no prompt.submit"
                );
                let detach = sent
                    .iter()
                    .find(|frame| frame["method"] == "session.detach")
                    .expect("bg-launch: no session.detach");
                assert!(
                    detach["params"].get("end_reason").is_none(),
                    "{name}: the detach carried an end reason"
                );
            }
            "fleet-peek" => {
                let text = serde_json::to_string(&events).unwrap_or_default();
                assert!(text.contains("peek-ok"), "{name}: no peek-ok cell");
                assert!(
                    position(&events, "approval.settled", 0).is_some(),
                    "{name}: no approval.settled"
                );
                assert!(
                    !records.iter().any(|record| {
                        record["dir"] == "out" && record["frame"]["method"] == "session.interrupt"
                    }),
                    "{name}: a session.interrupt was sent"
                );
            }
            "queue-edit-remove" | "queue-steer" | "queue-move-send-now" => {
                let sent: Vec<&Value> = records
                    .iter()
                    .filter(|record| record["dir"] == "out")
                    .map(|record| &record["frame"])
                    .collect();
                let submits = sent
                    .iter()
                    .filter(|frame| frame["method"] == "prompt.submit")
                    .count();
                assert!(
                    submits >= 2,
                    "{name}: {submits} outbound prompt.submit frames, want at least 2"
                );
                // The queue the session reported is what the scenario acts on.
                let pending = events
                    .iter()
                    .any(|(_, params)| params["payload"]["pending"].is_array());
                assert!(pending, "{name}: no session.info with a pending list");
                let wanted = match name {
                    "queue-edit-remove" => "prompt.cancel",
                    "queue-steer" => "prompt.steer_queued",
                    _ => "session.interrupt",
                };
                assert!(
                    sent.iter().any(|frame| frame["method"] == wanted),
                    "{name}: no outbound {wanted}"
                );
            }
            "review-session-info" | "review-oneshot" => {
                let method = if name == "review-oneshot" {
                    "llm.oneshot"
                } else {
                    "session.info"
                };
                let calls: Vec<&Value> = records
                    .iter()
                    .filter(|record| record["dir"] == "out" && record["frame"]["method"] == method)
                    .map(|record| &record["frame"])
                    .collect();
                assert_eq!(calls.len(), 1, "{name}: one outbound {method}");
                assert!(
                    calls[0]["params"]["session_id"].is_string(),
                    "{name}: {method} names no session"
                );
            }
            "p5-09-hivecode-skill" => {
                let slash = records
                    .iter()
                    .find(|r| r["dir"] == "out" && r["frame"]["method"] == "slash.exec")
                    .expect("skill slash request");
                assert_eq!(
                    slash["frame"]["params"]["command"],
                    "talaria-workflows What is 2 + 2? Answer in one word."
                );
                let result = records
                    .iter()
                    .find(|r| r["dir"] == "in" && r["frame"]["result"]["type"] == "skill")
                    .expect("skill reply");
                assert_eq!(result["frame"]["result"]["name"], "talaria-workflows");
                let submit = records
                    .iter()
                    .find(|r| r["dir"] == "out" && r["frame"]["method"] == "prompt.submit")
                    .expect("skill submission");
                assert_eq!(
                    submit["frame"]["params"]["text"],
                    result["frame"]["result"]["message"]
                );
                assert_eq!(
                    result["frame"]["result"]["display"],
                    "/talaria-workflows What is 2 + 2? Answer in one word."
                );
            }
            "profiles" => {
                let lists: Vec<&Value> = records
                    .iter()
                    .filter(|record| {
                        record["dir"] == "out" && record["frame"]["method"] == "profiles.list"
                    })
                    .map(|record| &record["frame"])
                    .collect();
                assert_eq!(lists.len(), 1, "{name}: one outbound profiles.list");
                assert_eq!(
                    lists[0]["params"],
                    serde_json::json!({"include_sessions": false}),
                    "{name}: profiles.list params"
                );
                let describes: Vec<&Value> = records
                    .iter()
                    .filter(|record| {
                        record["dir"] == "out" && record["frame"]["method"] == "profiles.describe"
                    })
                    .map(|record| &record["frame"])
                    .collect();
                assert_eq!(describes.len(), 1, "{name}: one outbound profiles.describe");
                assert!(
                    describes[0]["params"]["name"].is_string(),
                    "{name}: profiles.describe names no profile"
                );
            }
            "sudo-prompt" | "secret-prompt" => {
                let method = if name == "sudo-prompt" {
                    "sudo"
                } else {
                    "secret"
                };
                let (req_index, session_id) = records
                    .iter()
                    .enumerate()
                    .find_map(|(index, record)| {
                        let frame = &record["frame"];
                        if record["kind"] == "frame"
                            && record["dir"] == "in"
                            && frame["method"] == method
                        {
                            let params = &frame["params"];
                            assert!(
                                params["session_id"].is_string(),
                                "{name}: {method} params.session_id must be a string"
                            );
                            if method == "sudo" {
                                assert!(
                                    params["command"].is_string(),
                                    "{name}: sudo params.command must be a string"
                                );
                            } else {
                                assert!(
                                    params["env_var"].is_string(),
                                    "{name}: secret params.env_var must be a string"
                                );
                                assert!(
                                    params["prompt"].is_string(),
                                    "{name}: secret params.prompt must be a string"
                                );
                            }
                            Some((index, params["session_id"].as_str()?.to_owned()))
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| panic!("{name}: no inbound {method} frame"));
                let has_complete = records.iter().skip(req_index + 1).any(|record| {
                    let frame = &record["frame"];
                    record["kind"] == "frame"
                        && record["dir"] == "in"
                        && frame["method"] == "event"
                        && frame["params"]["type"] == "message.complete"
                        && frame["params"]["session_id"] == session_id
                });
                assert!(
                    has_complete,
                    "{name}: no inbound message.complete for session {session_id} after {method}"
                );
            }
            other => panic!("unlisted fixture {other}"),
        }
    }
}

#[test]
fn clarify_answer_is_withheld() {
    let fixtures = listed_fixtures();
    let (name, path) = fixtures
        .iter()
        .find(|(name, _)| *name == "clarification")
        .expect("the clarification fixture is in the list");
    let records = records(name, path);
    let answers: Vec<(usize, &Value)> = records
        .iter()
        .enumerate()
        .filter(|(_, record)| record["kind"] == "frame" && record["dir"] == "out")
        .filter(|(_, record)| record["frame"]["method"] == "clarify.respond")
        .collect();
    assert!(
        !answers.is_empty(),
        "{name}: no outbound clarify.respond was recorded"
    );
    for (index, record) in answers {
        let line = index + 1;
        let reasons: Vec<&str> = record["redactions"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|entry| entry["reason"].as_str())
                    .collect()
            })
            .unwrap_or_default();
        assert!(
            reasons.contains(&"deny-set:clarify.respond"),
            "{name} line {line}: the answer carries no deny-set:clarify.respond redaction"
        );
        assert_eq!(
            record["frame"]["params"]["answer"], "[redacted]",
            "{name} line {line}: the answer was not replaced by the marker"
        );
    }
}

#[test]
fn sudo_and_secret_fixtures_replay() {
    let (sudo_method, sudo_params) = support::replay_recorded_request("sudo-prompt");
    assert_eq!(sudo_method, "sudo");
    assert!(
        sudo_params.get("session_id").is_some(),
        "sudo params must contain session_id: {sudo_params:?}"
    );
    assert!(
        sudo_params.get("command").is_some(),
        "sudo params must contain command: {sudo_params:?}"
    );

    let (secret_method, secret_params) = support::replay_recorded_request("secret-prompt");
    assert_eq!(secret_method, "secret");
    assert!(
        secret_params.get("session_id").is_some(),
        "secret params must contain session_id: {secret_params:?}"
    );
    assert!(
        secret_params.get("env_var").is_some(),
        "secret params must contain env_var: {secret_params:?}"
    );
    assert!(
        secret_params.get("prompt").is_some(),
        "secret params must contain prompt: {secret_params:?}"
    );

    for (name, method) in [("sudo-prompt", "sudo"), ("secret-prompt", "secret")] {
        let path = fixtures_dir().join(format!("{name}.jsonl"));
        let source = ReplaySource::open(&path)
            .unwrap_or_else(|error| panic!("{name}: could not open the fixture: {error}"));
        let inbound: Vec<_> = source.inbound().collect();
        let req_index = inbound
            .iter()
            .position(|frame| frame.frame["method"] == method)
            .unwrap_or_else(|| panic!("{name}: no inbound {method} request"));
        let has_complete_after = inbound.iter().skip(req_index + 1).any(|frame| {
            frame.frame["method"] == "event" && frame.frame["params"]["type"] == "message.complete"
        });
        assert!(
            has_complete_after,
            "{name}: expected inbound message.complete after {method} request"
        );
    }
}
