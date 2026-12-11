//! Counterfactual session branching from a recorded flight anchor (`talaria flight fork`).
//!
//! Uses only typed Hermes gateway calls (`SessionService::open` and `MutationClient::send`
//! with `session.mutate` `branch` + `through_message_id`, plus optional `model` mutation).

use std::fs::File;
use std::io::{self, BufRead, BufReader, IsTerminal};
use std::path::{Path, PathBuf};

use flight_recorder::{EventRecord, FlightError, FlightMode, Manifest, query::Recording};
use serde_json::{Map, Value, json};
use talaria_app::connection::ConnectionService;
use talaria_app::launch::{Launch, SessionRequest, StartMode, new_launch_id};
use talaria_app::mutation::MutationClient;
use talaria_app::sessions::{OpenError, SessionService};
use talaria_core::mutation::{MutationLedger, MutationOutcome};

use crate::flight::FlightCmdError;

/// Parsed CLI options for `talaria flight fork`.
#[derive(Debug, Clone)]
pub(crate) struct ForkOptions {
    pub at_turn: Option<String>,
    pub at_seq: Option<u64>,
    pub at_mark: Option<String>,
    pub model: Option<String>,
    pub open: bool,
    pub profile: Option<String>,
}

/// Result of a committed counterfactual branch.
#[derive(Debug, Clone)]
pub(crate) struct ForkOutcome {
    pub forked_session_id: String,
    pub source_flight_id: String,
    pub fork_seq: u64,
    pub attach_command: String,
    pub profile: String,
}

impl ForkOutcome {
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "forked_session_id": self.forked_session_id,
            "source_flight_id": self.source_flight_id,
            "fork_seq": self.fork_seq,
            "attach_command": self.attach_command,
        })
    }
}

/// Verified offline plan extracted from a recording before touching the gateway.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ForkPlan {
    source_session_id: String,
    fork_seq: u64,
    through_message_id: i64,
}

/// Execute `talaria flight fork` against the live Hermes gateway.
pub(crate) fn run_fork(
    dir: &Path,
    manifest: Manifest,
    options: &ForkOptions,
) -> Result<ForkOutcome, FlightCmdError> {
    if options.open && (!io::stdin().is_terminal() || !io::stdout().is_terminal()) {
        return Err(FlightCmdError::msg(
            "`talaria flight fork --open` requires an interactive terminal (TTY).",
        ));
    }
    if manifest.mode != FlightMode::Full {
        return Err(FlightCmdError::msg(
            "cannot fork a metadata-only recording: full transcript content payloads are required.",
        ));
    }

    let recording = open_unscrubbed_recording(dir, manifest)?;
    let plan = resolve_fork_plan(&recording, options)?;
    let profile = options
        .profile
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("default")
        .to_owned();
    let folder = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let launch = Launch {
        mode: StartMode::Resume(Some(plan.source_session_id.clone())),
        model: None,
        provider: None,
        effort: None,
        profile: profile.clone(),
        folder,
        record: None,
        bench_replay: None,
        no_ensure: false,
    };

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|_| FlightCmdError::msg("could not start the async runtime for flight fork."))?;

    let child_id = runtime.block_on(branch_on_gateway(&launch, &plan, options.model.as_deref()))?;
    drop(runtime);

    let attach_command = if profile == "default" {
        format!("talaria attach {child_id}")
    } else {
        format!("talaria attach --profile {profile} {child_id}")
    };

    Ok(ForkOutcome {
        forked_session_id: child_id,
        source_flight_id: recording.manifest.flight_id.clone(),
        fork_seq: plan.fork_seq,
        attach_command,
        profile,
    })
}

fn open_unscrubbed_recording(dir: &Path, manifest: Manifest) -> Result<Recording, FlightCmdError> {
    match Recording::open(dir.to_path_buf(), manifest) {
        Ok(recording) => Ok(recording),
        Err(FlightError::Json(_)) if looks_like_scrubbed_stream(dir) => Err(FlightCmdError::msg(
            "cannot fork a scrubbed recording: transcript content payloads were removed.",
        )),
        Err(error) => Err(error.into()),
    }
}

fn looks_like_scrubbed_stream(dir: &Path) -> bool {
    let Ok(file) = File::open(dir.join("events.jsonl")) else {
        return false;
    };
    let mut saw_row = false;
    for line in BufReader::new(file).lines() {
        let Ok(line) = line else {
            return false;
        };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&line) else {
            return false;
        };
        if !obj.contains_key("seq") || !obj.contains_key("event_name") {
            return false;
        }
        saw_row = true;
    }
    saw_row
}

/// Build an interactive `Launch` targeting the forked child session for `--open`.
pub(crate) fn open_child_launch(outcome: &ForkOutcome) -> Result<Launch, FlightCmdError> {
    let folder = std::env::current_dir()
        .map(|path| path.canonicalize().unwrap_or(path))
        .map_err(|_| FlightCmdError::msg("could not read the current working folder."))?;
    Ok(Launch {
        mode: StartMode::Resume(Some(outcome.forked_session_id.clone())),
        profile: outcome.profile.clone(),
        folder,
        model: None,
        provider: None,
        effort: None,
        record: None,
        bench_replay: None,
        no_ensure: false,
    })
}

async fn branch_on_gateway(
    launch: &Launch,
    plan: &ForkPlan,
    model: Option<&str>,
) -> Result<String, FlightCmdError> {
    let hermes_home = hermes_client::default_home();
    let connection = ConnectionService::open(launch, &hermes_home, None)
        .await
        .map_err(|failure| {
            FlightCmdError::msg(format!("{} ({})", failure.what, failure.next_step))
        })?;
    let client = connection.link.client();
    let launch_id = new_launch_id();
    let service = SessionService::with_client(launch_id.clone(), client.clone());

    let opened = match service
        .open(SessionRequest::ById {
            session_id: plan.source_session_id.clone(),
        })
        .await
    {
        Ok(opened) => opened,
        Err(error) => {
            connection.link.close().await;
            return Err(map_open_error(&plan.source_session_id, error));
        }
    };

    let mut ledger = MutationLedger::new(&launch_id);
    ledger
        .fences_mut(&opened.session_id)
        .adopt(Some(opened.revision), Some(opened.execution_generation));

    let mutation = MutationClient::new(client);
    let mut branch_payload = Map::new();
    branch_payload.insert(
        "through_message_id".to_owned(),
        Value::from(plan.through_message_id),
    );
    let branch_receipt = match send_fenced_mutation(
        &mutation,
        &mut ledger,
        &opened.session_id,
        "branch",
        branch_payload,
    )
    .await
    {
        Ok(receipt) => receipt,
        Err(error) => {
            let _ = service.detach(&opened).await;
            connection.link.close().await;
            return Err(error);
        }
    };

    let Some(child_id) = branch_receipt
        .get("branched_session_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
    else {
        let _ = service.detach(&opened).await;
        connection.link.close().await;
        return Err(FlightCmdError::msg(
            "gateway branch receipt omitted branched_session_id.",
        ));
    };

    if let Some(model_id) = model.map(str::trim).filter(|value| !value.is_empty()) {
        ledger.fences_mut(&child_id).adopt(
            branch_receipt.get("revision").and_then(Value::as_i64),
            branch_receipt
                .get("execution_generation")
                .and_then(Value::as_i64),
        );
        let mut model_payload = Map::new();
        model_payload.insert("model".to_owned(), Value::String(model_id.to_owned()));
        if let Err(error) =
            send_fenced_mutation(&mutation, &mut ledger, &child_id, "model", model_payload).await
        {
            let _ = service.detach(&opened).await;
            connection.link.close().await;
            return Err(error);
        }
    }

    let _ = service.detach(&opened).await;
    connection.link.close().await;
    Ok(child_id)
}

async fn send_fenced_mutation(
    mutation: &MutationClient,
    ledger: &mut MutationLedger,
    session_id: &str,
    operation: &str,
    payload: Map<String, Value>,
) -> Result<Value, FlightCmdError> {
    let request = ledger
        .build(session_id, operation, payload, true)
        .map_err(|outcome| describe_mutation_failure(operation, &outcome))?;
    let mut outcome = mutation.send(&request).await;
    ledger.settle(&request, &outcome);
    if matches!(outcome, MutationOutcome::FenceRefused { .. })
        && let Some(retry) = ledger.retry_after_fence(&request, &outcome)
    {
        outcome = mutation.send(&retry).await;
        ledger.settle(&retry, &outcome);
    }
    match outcome {
        MutationOutcome::Committed(receipt) | MutationOutcome::Deferred(receipt) => Ok(receipt),
        other => Err(describe_mutation_failure(operation, &other)),
    }
}

fn describe_mutation_failure(operation: &str, outcome: &MutationOutcome) -> FlightCmdError {
    let detail = match outcome {
        MutationOutcome::Refused { reason, detail, .. } => match detail {
            Some(detail) if !detail.is_empty() => format!("{reason} ({detail})"),
            _ => reason.clone(),
        },
        MutationOutcome::FenceRefused { reason, .. } => {
            format!("session changed concurrently ({reason})")
        }
        MutationOutcome::NeedsConfirmation(conf) => {
            format!(
                "gateway requires confirmation for {}: {}",
                conf.target_model, conf.message
            )
        }
        MutationOutcome::OtherStatus { status, .. } => format!("unexpected status '{status}'"),
        MutationOutcome::Unknown => "gateway outcome was unknown after disconnect".into(),
        MutationOutcome::Unreadable => "gateway returned an unreadable mutation receipt".into(),
        MutationOutcome::NotSent { reason } => reason.clone(),
        MutationOutcome::Committed(_) | MutationOutcome::Deferred(_) => "ok".into(),
    };
    FlightCmdError::msg(format!(
        "Hermes refused session.mutate {operation}: {detail}"
    ))
}

fn map_open_error(session_id: &str, error: OpenError) -> FlightCmdError {
    match error {
        OpenError::NotFound => FlightCmdError::msg(format!(
            "source session '{session_id}' was not found on the live gateway."
        )),
        OpenError::Refused { reason } => FlightCmdError::msg(format!(
            "source session '{session_id}' could not be opened: {reason}"
        )),
        OpenError::MismatchedSession { .. } => {
            FlightCmdError::msg("gateway returned a different session than the recorded source.")
        }
        OpenError::Unknown => {
            FlightCmdError::msg("source session open outcome was unknown after disconnect.")
        }
        OpenError::Link(reason) => FlightCmdError::msg(format!("gateway link failed: {reason}")),
        OpenError::NotInFolder { .. } | OpenError::FolderUnknown => FlightCmdError::msg(format!(
            "source session '{session_id}' did not match the requested folder."
        )),
    }
}

fn resolve_fork_plan(
    recording: &Recording,
    options: &ForkOptions,
) -> Result<ForkPlan, FlightCmdError> {
    if recording.manifest.mode != FlightMode::Full {
        return Err(FlightCmdError::msg(
            "cannot fork a metadata-only recording: full transcript content payloads are required.",
        ));
    }
    if recording.events.is_empty() {
        return Err(FlightCmdError::msg(
            "cannot fork an empty recording: no transcript events were found.",
        ));
    }

    let has_wire_payload = recording.events.iter().any(has_recorded_frame);
    if !has_wire_payload {
        return Err(FlightCmdError::msg(
            "cannot fork a scrubbed recording: transcript content payloads were removed.",
        ));
    }

    let anchor_seq = resolve_anchor_seq(recording, options)?;

    let mut source_session_id: Option<String> = None;
    let mut through_message_id: Option<i64> = None;
    for event in &recording.events {
        if event.seq > anchor_seq {
            break;
        }
        if let Some(sid) = extract_session_id(event) {
            source_session_id = Some(sid);
        }
        if let Some(row_id) = extract_stored_message_id(event) {
            through_message_id = Some(row_id);
        }
    }

    let Some(through_message_id) = through_message_id else {
        return Err(FlightCmdError::msg(format!(
            "cannot prove a stored message anchor mapping at sequence {anchor_seq}: no durable message id appeared at or before that point."
        )));
    };
    let Some(source_session_id) = source_session_id else {
        return Err(FlightCmdError::msg(format!(
            "cannot resolve the source session id at or before sequence {anchor_seq}."
        )));
    };

    Ok(ForkPlan {
        source_session_id,
        fork_seq: anchor_seq,
        through_message_id,
    })
}

fn resolve_anchor_seq(recording: &Recording, options: &ForkOptions) -> Result<u64, FlightCmdError> {
    if let Some(seq) = options.at_seq {
        return recording
            .events
            .iter()
            .find(|event| event.seq == seq)
            .map(|event| event.seq)
            .ok_or_else(|| {
                FlightCmdError::msg(format!(
                    "anchor sequence {seq} was not found in the flight."
                ))
            });
    }
    if let Some(turn_id) = options.at_turn.as_deref() {
        let indices = turn_event_indices(&recording.events, turn_id);
        return indices
            .last()
            .map(|&idx| recording.events[idx].seq)
            .ok_or_else(|| {
                FlightCmdError::msg(format!(
                    "anchor turn '{turn_id}' was not found in the flight."
                ))
            });
    }
    if let Some(mark) = options.at_mark.as_deref() {
        let idx = find_mark_index(recording, mark).ok_or_else(|| {
            FlightCmdError::msg(format!("bookmark '{mark}' was not found in the flight."))
        })?;
        return Ok(recording.events[idx].seq);
    }
    recording
        .events
        .last()
        .map(|event| event.seq)
        .ok_or_else(|| FlightCmdError::msg("recording contains no events."))
}

pub(crate) fn is_mark_event(event: &EventRecord) -> bool {
    matches!(event.event_name.as_str(), "mark" | "user.mark")
}

/// Resolve a bookmark selector supporting `"latest"`, a sequence number, a 1-based mark index,
/// or a bookmark `note` / `label` string.
pub(crate) fn find_mark_index(recording: &Recording, selector: &str) -> Option<usize> {
    let marks: Vec<(usize, &EventRecord)> = recording
        .events
        .iter()
        .enumerate()
        .filter(|(_, event)| is_mark_event(event) || recording.manifest.marks.contains(&event.seq))
        .collect();
    if selector == "latest" {
        return marks.last().map(|(idx, _)| *idx);
    }
    if let Ok(number) = selector.parse::<u64>() {
        if let Some((idx, _)) = marks.iter().find(|(_, event)| event.seq == number) {
            return Some(*idx);
        }
        if let Some(zero_based) = number.checked_sub(1).and_then(|n| usize::try_from(n).ok())
            && let Some((idx, _)) = marks.get(zero_based)
        {
            return Some(*idx);
        }
    }
    marks
        .iter()
        .rev()
        .find(|(_, event)| {
            ["note", "label", "name"]
                .into_iter()
                .filter_map(|key| event.attrs.get(key).and_then(Value::as_str))
                .any(|text| text == selector)
        })
        .map(|(idx, _)| *idx)
}

/// Collect indices belonging to a recorded `turn_id` (tagged events and untagged events between
/// that turn's `turn.started` and `turn.settled`).
pub(crate) fn turn_event_indices(events: &[EventRecord], target_turn: &str) -> Vec<usize> {
    let mut active = false;
    let mut selected = Vec::new();
    for (idx, event) in events.iter().enumerate() {
        let tagged = event.attrs.get("turn_id").and_then(Value::as_str);
        if event.event_name == "turn.started" && tagged == Some(target_turn) {
            active = true;
            selected.push(idx);
            continue;
        }
        if event.event_name == "turn.settled" && tagged == Some(target_turn) {
            selected.push(idx);
            active = false;
            continue;
        }
        if tagged == Some(target_turn) || (active && tagged.is_none()) {
            selected.push(idx);
        }
    }
    selected
}

fn has_recorded_frame(event: &EventRecord) -> bool {
    matches!(
        event.event_name.as_str(),
        "wire.ws.inbound" | "wire.ws.outbound"
    ) && event.attrs.get("frame").is_some_and(Value::is_object)
}

fn extract_session_id(event: &EventRecord) -> Option<String> {
    if let Some(frame) = event.attrs.get("frame") {
        for pointer in [
            "/result/session_id",
            "/result/stored_session_id",
            "/params/session_id",
            "/params/payload/session_id",
        ] {
            if let Some(sid) = frame
                .pointer(pointer)
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
            {
                return Some(sid.to_owned());
            }
        }
    }
    event
        .attrs
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn extract_stored_message_id(event: &EventRecord) -> Option<i64> {
    if event.event_name != "wire.ws.inbound" {
        return None;
    }
    let frame = event.attrs.get("frame")?;
    if let Some(result) = frame.get("result") {
        for key in ["messages", "display_messages"] {
            if let Some(last) = result
                .get(key)
                .and_then(Value::as_array)
                .and_then(|list| list.last())
                && let Some(row_id) = message_row_id(last)
            {
                return Some(row_id);
            }
        }
    }
    if frame.get("method").and_then(Value::as_str) == Some("event")
        && let Some(payload) = frame.pointer("/params/payload")
    {
        for pointer in [
            "/persisted_turn/assistant_message_id",
            "/persisted_turn/user_message_id",
            "/message_id",
            "/row_id",
        ] {
            if let Some(id) = payload.pointer(pointer).and_then(Value::as_i64) {
                return Some(id);
            }
        }
    }
    None
}

fn message_row_id(entry: &Value) -> Option<i64> {
    ["row_id", "message_id", "id"]
        .into_iter()
        .find_map(|key| entry.get(key).and_then(Value::as_i64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flight_recorder::{Geometry, Manifest, Severity};
    use std::path::PathBuf;

    fn sample_recording(mode: FlightMode, events: Vec<EventRecord>) -> Recording {
        Recording {
            dir: PathBuf::from("."),
            manifest: Manifest {
                schema_version: 1,
                flight_id: "0123456789abcdef0123456789abcdef".into(),
                parent_flight_id: None,
                seat: None,
                command: "talaria".into(),
                mode,
                started_at_ms: 1000,
                ended_at_ms: Some(1010),
                app_name: "talaria".into(),
                app_version: "0.9.5".into(),
                git_commit: None,
                terminal: Geometry::default(),
                exit_code: Some(0),
                pinned: false,
                pin_reasons: vec![],
                dropped_events: 0,
                event_count: events.len() as u64,
                first_error_seq: None,
                marks: vec![3],
            },
            events,
            truncated_tail: false,
        }
    }

    fn ev(seq: u64, name: &str, attrs: Value) -> EventRecord {
        EventRecord {
            seq,
            ts_ms: 1000 + seq,
            cause_seq: None,
            span_id: None,
            event_name: name.into(),
            severity: Severity::Info,
            attrs,
            effects: vec![],
            notices: vec![],
            errors: vec![],
            blob_refs: vec![],
            request_id: None,
        }
    }

    #[test]
    fn resolve_fork_plan_maps_turn_seq_and_mark_and_rejects_unmapped_or_metadata() {
        let make_events = || {
            vec![
                ev(
                    1,
                    "turn.started",
                    json!({"turn_id": "1", "session_id": "s1"}),
                ),
                ev(
                    2,
                    "wire.ws.inbound",
                    json!({"frame": {"jsonrpc": "2.0", "id": 1, "result": {
                        "session_id": "s1",
                        "messages": [{"row_id": 101, "role": "user", "content": "hi"}]
                    }}}),
                ),
                ev(3, "user.mark", json!({"note": "cp"})),
                ev(4, "turn.settled", json!({"turn_id": "1"})),
            ]
        };
        let full = sample_recording(FlightMode::Full, make_events());
        let by_mark = resolve_fork_plan(
            &full,
            &ForkOptions {
                at_turn: None,
                at_seq: None,
                at_mark: Some("cp".into()),
                model: None,
                open: false,
                profile: None,
            },
        )
        .expect("mark plan");
        assert_eq!(
            by_mark,
            ForkPlan {
                source_session_id: "s1".into(),
                fork_seq: 3,
                through_message_id: 101,
            }
        );

        let unmapped = resolve_fork_plan(
            &full,
            &ForkOptions {
                at_turn: None,
                at_seq: Some(1),
                at_mark: None,
                model: None,
                open: false,
                profile: None,
            },
        )
        .expect_err("seq 1 has no stored row id");
        assert!(unmapped.to_string().contains("mapping"));

        let metadata = sample_recording(FlightMode::Metadata, make_events());
        let meta_err = resolve_fork_plan(
            &metadata,
            &ForkOptions {
                at_turn: None,
                at_seq: Some(2),
                at_mark: None,
                model: None,
                open: false,
                profile: None,
            },
        )
        .expect_err("metadata mode rejected");
        assert!(meta_err.to_string().contains("metadata"));
    }
}
