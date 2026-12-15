//! Counterfactual session branching from a recorded flight anchor (`talaria flight fork`).
//!
//! Uses only typed Hermes gateway calls (`SessionService::open` and `MutationClient::send`
//! with `session.mutate` `branch` + `through_message_id`, plus optional `model` mutation).

use std::collections::{BTreeSet, HashMap};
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

use crate::flight::{
    FlightCmdError, ReplayFilter, jsonrpc_id_key, resolve_recording_frames, wire_conn_key,
};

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

fn attach_command_for(profile: &str, child_id: &str) -> String {
    if profile == "default" {
        format!("talaria attach {child_id}")
    } else {
        format!("talaria attach --profile {profile} {child_id}")
    }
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

    let attach_command = attach_command_for(&profile, &child_id);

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
        // Hermes increments the parent's revision on branch and creates the child with its own
        // initial revision and execution generation. Read the child's own fences via session.resume
        // rather than adopting the parent's branch receipt fences.
        let child_opened = match service
            .open(SessionRequest::ById {
                session_id: child_id.clone(),
            })
            .await
        {
            Ok(child_opened) => child_opened,
            Err(error) => {
                let _ = service.detach(&opened).await;
                connection.link.close().await;
                let attach = attach_command_for(&launch.profile, &child_id);
                let detail = map_open_error(&child_id, error);
                return Err(FlightCmdError::msg(format!(
                    "fork created child session '{child_id}' (attach with `{attach}`), but reading child fences for model switch to '{model_id}' failed: {detail}"
                )));
            }
        };
        ledger.fences_mut(&child_id).adopt(
            Some(child_opened.revision),
            Some(child_opened.execution_generation),
        );
        let mut model_payload = Map::new();
        model_payload.insert("model".to_owned(), Value::String(model_id.to_owned()));
        let model_result =
            send_fenced_mutation(&mutation, &mut ledger, &child_id, "model", model_payload).await;
        let _ = service.detach(&child_opened).await;
        if let Err(error) = model_result {
            let _ = service.detach(&opened).await;
            connection.link.close().await;
            let attach = attach_command_for(&launch.profile, &child_id);
            return Err(FlightCmdError::msg(format!(
                "fork created child session '{child_id}' (attach with `{attach}`), but switching model to '{model_id}' failed: {error}"
            )));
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
        OpenError::FolderRefused => FlightCmdError::msg(format!(
            "source session '{session_id}' could not be opened: invalid_params"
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

fn is_background_role(event: &EventRecord) -> bool {
    matches!(
        event.attrs.get("role").and_then(Value::as_str),
        Some("peek" | "fleet" | "side")
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BoundRow {
    row_id: i64,
    #[cfg_attr(not(test), allow(dead_code))]
    submission_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingSubmission {
    submission_id: Option<String>,
    admission_id: Option<String>,
}

#[derive(Debug, Default)]
struct SessionForkState {
    bound: Option<BoundRow>,
    floor: Option<i64>,
    pending: Option<PendingSubmission>,
}

impl SessionForkState {
    fn record_prompt_submit(&mut self, submission_id: Option<String>) {
        if let Some(prev) = self.bound.take() {
            self.floor = Some(self.floor.map_or(prev.row_id, |old| old.max(prev.row_id)));
        }
        self.pending = Some(PendingSubmission {
            submission_id,
            admission_id: None,
        });
    }

    fn record_admission(&mut self, admission_id: String) {
        if let Some(pending) = self.pending.as_mut() {
            pending.admission_id = Some(admission_id);
        }
    }

    fn apply_snapshot(&mut self, result: &Value) {
        if !is_session_snapshot(result) {
            return;
        }
        // Never treat a resume snapshot's last stored row as the current turn's anchor when a
        // turn is running, pending, truncated, or awaiting persistence of a submitted prompt.
        let running = result.get("running").and_then(Value::as_bool) == Some(true);
        let has_pending = result
            .get("pending")
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty());
        let messages_omitted =
            result.get("messages_omitted").and_then(Value::as_bool) == Some(true);
        if running || has_pending || messages_omitted || self.pending.is_some() {
            self.bound = None;
            return;
        }
        match extract_snapshot_row_id(result) {
            Some(Some(row_id)) => {
                if self.floor.is_some_and(|floor| row_id <= floor) {
                    self.bound = None;
                } else {
                    self.bound = Some(BoundRow {
                        row_id,
                        submission_id: None,
                    });
                }
            }
            Some(None) => {
                self.bound = None;
            }
            None => {}
        }
    }

    fn apply_completion(&mut self, params: &Value) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        let payload = params.get("payload").unwrap_or(&Value::Null);
        let event_admission = params
            .get("admission_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty());
        let persisted_sub = payload
            .pointer("/persisted_turn/submission_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty());
        let event_sub = persisted_sub
            .or_else(|| {
                payload
                    .get("submission_id")
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty())
            })
            .or_else(|| {
                params
                    .get("submission_id")
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty())
            });

        let matched = match event_sub {
            Some(sub) => pending.submission_id.as_deref() == Some(sub),
            None => event_admission.is_some() && event_admission == pending.admission_id.as_deref(),
        };
        if !matched {
            return;
        }

        let matched_sub = event_sub
            .map(str::to_owned)
            .or_else(|| pending.submission_id.clone());
        self.pending = None;

        let Some(row_id) = extract_persisted_turn_row_id(payload) else {
            self.bound = None;
            return;
        };
        if self.floor.is_some_and(|floor| row_id <= floor) {
            self.bound = None;
            return;
        }
        self.bound = Some(BoundRow {
            row_id,
            submission_id: matched_sub,
        });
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

    let resolved = resolve_recording_frames(recording)?;
    let frames = &resolved.rows;
    let has_wire_payload = frames.iter().any(|items| !items.is_empty());
    if !has_wire_payload {
        return Err(FlightCmdError::msg(
            "cannot fork a scrubbed recording: transcript content payloads were removed.",
        ));
    }

    let anchor_idx = resolve_anchor_index(recording, options)?;
    let anchor_event = &recording.events[anchor_idx];
    let anchor_seq = anchor_event.seq;

    if is_background_role(anchor_event) {
        let role = anchor_event
            .attrs
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("background");
        return Err(FlightCmdError::msg(format!(
            "cannot fork at sequence {anchor_seq}: event belongs to a background '{role}' stream rather than a proven foreground session anchor."
        )));
    }

    let mut session_states: HashMap<String, SessionForkState> = HashMap::new();
    let mut prompt_submit_reqs: HashMap<(String, String), String> = HashMap::new();
    let mut replay_filter = ReplayFilter::default();
    let mut last_foreground_session: Option<String> = None;
    let mut active_turn_session: Option<String> = None;

    for (idx, event) in recording.events.iter().enumerate() {
        if idx > anchor_idx {
            break;
        }
        if is_background_role(event) {
            continue;
        }
        let event_frames = &frames[idx];
        let conn_key = wire_conn_key(event);

        match event.event_name.as_str() {
            "turn.started" => {
                // Local turn markers never touch fork binding state; only outbound prompt.submit
                // opens a pending binding and only a matching completion closes it.
                if let Some(sid) = extract_event_session_id(event, event_frames.first()) {
                    last_foreground_session = Some(sid.clone());
                    active_turn_session = Some(sid);
                } else if let Some(sid) = last_foreground_session.clone() {
                    active_turn_session = Some(sid);
                }
            }
            "turn.settled" => {
                if let Some(sid) = extract_event_session_id(event, event_frames.first()) {
                    last_foreground_session = Some(sid);
                }
                active_turn_session = None;
            }
            "wire.ws.outbound" => {
                for frame in event_frames {
                    // An outbound answer to a server request uses a separate ID space.
                    let Some(method) = frame.get("method").and_then(Value::as_str) else {
                        continue;
                    };
                    let req_key = jsonrpc_id_key(frame.get("id")).map(|id| (conn_key.clone(), id));
                    if let Some(key) = &req_key {
                        prompt_submit_reqs.remove(key);
                    }
                    if method == "prompt.submit" {
                        if let Some(sid) = frame_session_id(frame) {
                            let sub_id = ["/params/submission_id", "/params/input_id"]
                                .into_iter()
                                .find_map(|path| {
                                    frame
                                        .pointer(path)
                                        .and_then(Value::as_str)
                                        .filter(|id| !id.is_empty())
                                })
                                .map(str::to_owned);
                            // Only the current submit for this session can still supply its
                            // admission, even if an earlier submit has not replied yet.
                            prompt_submit_reqs.retain(|_, owner| owner != &sid);
                            if let Some(key) = req_key {
                                prompt_submit_reqs.insert(key, sid.clone());
                            }
                            session_states
                                .entry(sid.clone())
                                .or_default()
                                .record_prompt_submit(sub_id);
                            last_foreground_session = Some(sid);
                        }
                    } else if let Some(sid) = frame_session_id(frame) {
                        last_foreground_session = Some(sid);
                    }
                }
            }
            "wire.ws.inbound" => {
                for frame in event_frames {
                    if !replay_filter.admit(frame) {
                        continue;
                    }
                    if let Some(result) = frame.get("result") {
                        let req_sid = jsonrpc_id_key(frame.get("id"))
                            .and_then(|id| prompt_submit_reqs.remove(&(conn_key.clone(), id)));
                        let result_sid = result_session_id(result);
                        if let Some(admission) = result
                            .get("admission_id")
                            .and_then(Value::as_str)
                            .filter(|id| !id.is_empty())
                        {
                            // Cancel and receipt replies share the submit result shape.
                            // Require the exact client request and reject a conflicting owner.
                            if let Some(owner) = req_sid
                                && result_sid.as_ref().is_none_or(|sid| sid == &owner)
                                && let Some(state) = session_states.get_mut(&owner)
                            {
                                state.record_admission(admission.to_owned());
                            }
                        } else if let Some(sid) = result_sid {
                            last_foreground_session = Some(sid.clone());
                            if is_session_snapshot(result) {
                                session_states
                                    .entry(sid)
                                    .or_default()
                                    .apply_snapshot(result);
                            }
                        }
                    } else if frame.get("error").is_some() {
                        if let Some(id) = jsonrpc_id_key(frame.get("id")) {
                            prompt_submit_reqs.remove(&(conn_key.clone(), id));
                        }
                    } else if frame.get("method").and_then(Value::as_str) == Some("event") {
                        let params = frame.get("params").unwrap_or(&Value::Null);
                        let kind = params.get("type").and_then(Value::as_str);
                        let sid = frame_session_id(frame);
                        if kind == Some("message.complete") {
                            if let Some(sid) = sid {
                                last_foreground_session = Some(sid.clone());
                                session_states
                                    .entry(sid)
                                    .or_default()
                                    .apply_completion(params);
                            }
                        } else if let Some(sid) = sid {
                            last_foreground_session = Some(sid);
                        }
                    }
                }
            }
            _ => {
                if let Some(sid) = event
                    .attrs
                    .get("session_id")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                {
                    last_foreground_session = Some(sid.to_owned());
                }
            }
        }
    }

    let is_wire_anchor = matches!(
        anchor_event.event_name.as_str(),
        "wire.ws.inbound" | "wire.ws.outbound"
    );
    let anchor_sids: BTreeSet<String> = if is_wire_anchor {
        resolved
            .explicit_frames(anchor_idx)
            .filter_map(frame_session_id)
            .collect()
    } else {
        let mut set = BTreeSet::new();
        if let Some(sid) = extract_event_session_id(anchor_event, None) {
            set.insert(sid);
        }
        set
    };
    if anchor_sids.len() > 1 {
        return Err(FlightCmdError::msg(format!(
            "cannot fork at sequence {anchor_seq}: anchor references multiple sessions ({}).",
            anchor_sids.into_iter().collect::<Vec<_>>().join(", ")
        )));
    }
    if is_wire_anchor && anchor_sids.is_empty() {
        return Err(FlightCmdError::msg(format!(
            "cannot fork at sequence {anchor_seq}: wire anchor frame does not identify a session."
        )));
    }

    let target_session_id = anchor_sids
        .into_iter()
        .next()
        .or(active_turn_session)
        .or(last_foreground_session);

    let Some(source_session_id) = target_session_id else {
        return Err(FlightCmdError::msg(format!(
            "cannot resolve the source session id at or before sequence {anchor_seq}."
        )));
    };

    let Some(through_message_id) = session_states
        .get(&source_session_id)
        .and_then(|state| state.bound.as_ref().map(|bound| bound.row_id))
    else {
        return Err(FlightCmdError::msg(format!(
            "cannot prove a stored message anchor mapping for session '{source_session_id}' at sequence {anchor_seq}: no verified durable message id belongs to that session and turn."
        )));
    };

    Ok(ForkPlan {
        source_session_id,
        fork_seq: anchor_seq,
        through_message_id,
    })
}

fn resolve_anchor_index(
    recording: &Recording,
    options: &ForkOptions,
) -> Result<usize, FlightCmdError> {
    if let Some(seq) = options.at_seq {
        return recording
            .events
            .iter()
            .position(|event| event.seq == seq)
            .ok_or_else(|| {
                FlightCmdError::msg(format!(
                    "anchor sequence {seq} was not found in the flight."
                ))
            });
    }
    if let Some(turn_id) = options.at_turn.as_deref() {
        let indices = turn_event_indices(&recording.events, turn_id);
        return indices.last().copied().ok_or_else(|| {
            FlightCmdError::msg(format!(
                "anchor turn '{turn_id}' was not found in the flight."
            ))
        });
    }
    if let Some(mark) = options.at_mark.as_deref() {
        return find_mark_index(recording, mark).ok_or_else(|| {
            FlightCmdError::msg(format!("bookmark '{mark}' was not found in the flight."))
        });
    }
    recording
        .events
        .len()
        .checked_sub(1)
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

/// Collect indices belonging to a recorded `turn_id` (tagged events and untagged foreground
/// events between that turn's `turn.started` and `turn.settled`).
pub(crate) fn turn_event_indices(events: &[EventRecord], target_turn: &str) -> Vec<usize> {
    let mut active = false;
    let mut active_session: Option<String> = None;
    let mut selected = Vec::new();
    for (idx, event) in events.iter().enumerate() {
        let tagged = event.attrs.get("turn_id").and_then(Value::as_str);
        if event.event_name == "turn.started" && tagged == Some(target_turn) {
            active = true;
            active_session = event
                .attrs
                .get("session_id")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_owned);
            selected.push(idx);
            continue;
        }
        if event.event_name == "turn.settled" && tagged == Some(target_turn) {
            selected.push(idx);
            active = false;
            active_session = None;
            continue;
        }
        if tagged == Some(target_turn) {
            selected.push(idx);
        } else if active && tagged.is_none() && !is_background_role(event) {
            let ev_sid = event
                .attrs
                .get("session_id")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty());
            if match (active_session.as_deref(), ev_sid) {
                (Some(want), Some(have)) => want == have,
                _ => true,
            } {
                selected.push(idx);
            }
        }
    }
    selected
}

fn frame_session_id(frame: &Value) -> Option<String> {
    for pointer in [
        "/result/session_id",
        "/result/ref/session_id",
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
    None
}

fn result_session_id(result: &Value) -> Option<String> {
    for pointer in ["/session_id", "/ref/session_id", "/stored_session_id"] {
        if let Some(sid) = result
            .pointer(pointer)
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        {
            return Some(sid.to_owned());
        }
    }
    None
}

fn extract_event_session_id(event: &EventRecord, frame: Option<&Value>) -> Option<String> {
    if let Some(sid) = frame.and_then(frame_session_id) {
        return Some(sid);
    }
    event
        .attrs
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn is_session_snapshot(result: &Value) -> bool {
    result.get("messages").is_some_and(Value::is_array)
        || result.get("display_messages").is_some_and(Value::is_array)
        || result
            .get("messages_omitted")
            .and_then(Value::as_bool)
            .is_some()
}

/// Extract a durable row id from a `session.resume` / `session.create` snapshot result.
///
/// Returns `Some(Some(row_id))` when the snapshot contains a durable last message row id,
/// `Some(None)` when the snapshot carries a message list without proven row ids (clearing any
/// stale anchor), and `None` when the RPC reply is not a session snapshot.
fn extract_snapshot_row_id(result: &Value) -> Option<Option<i64>> {
    let mut saw_messages = false;
    for key in ["messages", "display_messages"] {
        if let Some(list) = result.get(key).and_then(Value::as_array) {
            saw_messages = true;
            if let Some(last) = list.last()
                && let Some(row_id) = message_row_id(last)
            {
                return Some(Some(row_id));
            }
        }
    }
    saw_messages.then_some(None)
}

/// Extract a durable SQLite message row id from a `message.complete` payload using the pinned
/// Hermes `PersistedTurn` contract (`complete`, `final_assistant_row_id`, `row_ids`,
/// `user_row_id`, `user_row_ids`). Returns `None` whenever persistence is incomplete or unproven.
fn extract_persisted_turn_row_id(payload: &Value) -> Option<i64> {
    if let Some(turn) = payload.get("persisted_turn") {
        if turn.get("complete").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        return turn
            .get("final_assistant_row_id")
            .and_then(Value::as_i64)
            .or_else(|| {
                turn.get("row_ids")
                    .and_then(Value::as_array)
                    .and_then(|ids| ids.last())
                    .and_then(Value::as_i64)
            })
            .or_else(|| turn.get("user_row_id").and_then(Value::as_i64))
            .or_else(|| {
                turn.get("user_row_ids")
                    .and_then(Value::as_array)
                    .and_then(|ids| ids.last())
                    .and_then(Value::as_i64)
            });
    }
    payload
        .get("row_id")
        .or_else(|| payload.get("message_id"))
        .and_then(Value::as_i64)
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

    #[test]
    fn resolve_fork_plan_binds_persisted_turn_and_rejects_stale_or_unrelated_rows() {
        let events = vec![
            ev(
                1,
                "turn.started",
                json!({"turn_id": "1", "session_id": "s1"}),
            ),
            ev(
                2,
                "wire.ws.outbound",
                json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                    "jsonrpc": "2.0", "id": 1, "method": "prompt.submit",
                    "params": {"session_id": "s1", "submission_id": "sub-1", "text": "turn 1"}
                }}),
            ),
            ev(
                3,
                "wire.ws.inbound",
                json!({"role": "foreground", "conn_id": "fg-1", "frame": {"jsonrpc": "2.0", "method": "event", "params": {
                    "type": "message.complete",
                    "session_id": "s1",
                    "payload": {
                        "persisted_turn": {
                            "complete": true,
                            "submission_id": "sub-1",
                            "final_assistant_row_id": 305,
                            "row_ids": [304, 305],
                            "user_row_id": 304
                        }
                    }
                }}}),
            ),
            ev(
                4,
                "turn.settled",
                json!({"turn_id": "1", "session_id": "s1"}),
            ),
            ev(
                5,
                "turn.started",
                json!({"turn_id": "2", "session_id": "s1"}),
            ),
            ev(
                6,
                "wire.ws.outbound",
                json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                    "jsonrpc": "2.0", "id": 2, "method": "prompt.submit",
                    "params": {"session_id": "s1", "submission_id": "sub-2", "text": "turn 2"}
                }}),
            ),
            // Unrelated peek connection on another session must never supply a row for s1.
            ev(
                7,
                "wire.ws.inbound",
                json!({"role": "peek", "frame": {"jsonrpc": "2.0", "id": 9, "result": {
                    "session_id": "s2",
                    "messages": [{"row_id": 999, "role": "assistant", "content": "other"}]
                }}}),
            ),
            // Turn 2 completes with incomplete persistence: must refuse rather than reuse row 305.
            ev(
                8,
                "wire.ws.inbound",
                json!({"role": "foreground", "conn_id": "fg-1", "frame": {"jsonrpc": "2.0", "method": "event", "params": {
                    "type": "message.complete",
                    "session_id": "s1",
                    "payload": {
                        "persisted_turn": {
                            "complete": false,
                            "submission_id": "sub-2",
                            "final_assistant_row_id": 402,
                            "row_ids": [401, 402],
                            "user_row_id": 401
                        }
                    }
                }}}),
            ),
            ev(
                9,
                "turn.settled",
                json!({"turn_id": "2", "session_id": "s1"}),
            ),
        ];
        let rec = sample_recording(FlightMode::Full, events);

        let turn1 = resolve_fork_plan(
            &rec,
            &ForkOptions {
                at_turn: Some("1".into()),
                at_seq: None,
                at_mark: None,
                model: None,
                open: false,
                profile: None,
            },
        )
        .expect("turn 1 has verified PersistedTurn row");
        assert_eq!(
            turn1,
            ForkPlan {
                source_session_id: "s1".into(),
                fork_seq: 4,
                through_message_id: 305,
            }
        );

        let turn2_err = resolve_fork_plan(
            &rec,
            &ForkOptions {
                at_turn: Some("2".into()),
                at_seq: None,
                at_mark: None,
                model: None,
                open: false,
                profile: None,
            },
        )
        .expect_err("incomplete turn 2 must refuse instead of reusing turn 1 or peek row");
        assert!(turn2_err.to_string().contains("mapping"));
    }

    #[test]
    fn turn_marker_never_clears_pending_submission() {
        // Real client order: outbound prompt.submit, inbound message.start, then derived
        // local turn.started marker. A mismatched completion arriving afterward must be rejected,
        // and the pending submission must stay open until its matching completion arrives.
        let events = vec![
            ev(
                1,
                "wire.ws.outbound",
                json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                    "jsonrpc": "2.0", "id": 1, "method": "prompt.submit",
                    "params": {"session_id": "s1", "submission_id": "sub-1", "text": "turn 1"}
                }}),
            ),
            ev(
                2,
                "wire.ws.inbound",
                json!({"role": "foreground", "conn_id": "fg-1", "frame": {"jsonrpc": "2.0", "method": "event", "params": {
                    "type": "message.complete", "session_id": "s1",
                    "payload": {"persisted_turn": {"complete": true, "submission_id": "sub-1", "final_assistant_row_id": 101}}
                }}}),
            ),
            ev(
                3,
                "wire.ws.outbound",
                json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                    "jsonrpc": "2.0", "id": 2, "method": "prompt.submit",
                    "params": {"session_id": "s1", "submission_id": "sub-2", "text": "turn 2"}
                }}),
            ),
            ev(
                4,
                "wire.ws.inbound",
                json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                    "jsonrpc": "2.0", "id": 2, "result": {"session_id": "s1", "admission_id": "adm-2"}
                }}),
            ),
            ev(
                5,
                "wire.ws.inbound",
                json!({"role": "foreground", "conn_id": "fg-1", "frame": {"jsonrpc": "2.0", "method": "event", "params": {
                    "type": "message.start", "session_id": "s1", "admission_id": "adm-2", "payload": {}
                }}}),
            ),
            ev(
                6,
                "turn.started",
                json!({"turn_id": "2", "session_id": "s1"}),
            ),
            // Wrong submission_id arrives after turn.started: must NOT bind row 205 or clear pending.
            ev(
                7,
                "wire.ws.inbound",
                json!({"role": "foreground", "conn_id": "fg-1", "frame": {"jsonrpc": "2.0", "method": "event", "params": {
                    "type": "message.complete", "session_id": "s1",
                    "payload": {"persisted_turn": {"complete": true, "submission_id": "sub-1", "final_assistant_row_id": 205}}
                }}}),
            ),
            // Matching completion arrives (using envelope admission_id when submission_id is absent).
            ev(
                8,
                "wire.ws.inbound",
                json!({"role": "foreground", "conn_id": "fg-1", "frame": {"jsonrpc": "2.0", "method": "event", "params": {
                    "type": "message.complete", "session_id": "s1", "admission_id": "adm-2",
                    "payload": {"persisted_turn": {"complete": true, "final_assistant_row_id": 310}}
                }}}),
            ),
            // Late replayed older completion after binding must be ignored.
            ev(
                9,
                "wire.ws.inbound",
                json!({"role": "foreground", "conn_id": "fg-1", "frame": {"jsonrpc": "2.0", "method": "event", "params": {
                    "type": "message.complete", "session_id": "s1",
                    "payload": {"persisted_turn": {"complete": true, "submission_id": "sub-1", "final_assistant_row_id": 101}}
                }}}),
            ),
        ];
        let rec = sample_recording(FlightMode::Full, events);

        let err = resolve_fork_plan(
            &rec,
            &ForkOptions {
                at_turn: None,
                at_seq: Some(7),
                at_mark: None,
                model: None,
                open: false,
                profile: None,
            },
        )
        .expect_err("wrong submission_id after turn.started must be refused");
        assert!(err.to_string().contains("mapping"));

        let at_8 = resolve_fork_plan(
            &rec,
            &ForkOptions {
                at_turn: None,
                at_seq: Some(8),
                at_mark: None,
                model: None,
                open: false,
                profile: None,
            },
        )
        .expect("matching admission_id completion after turn.started must bind");
        assert_eq!(at_8.through_message_id, 310);

        let at_9 = resolve_fork_plan(
            &rec,
            &ForkOptions {
                at_turn: None,
                at_seq: Some(9),
                at_mark: None,
                model: None,
                open: false,
                profile: None,
            },
        )
        .expect("replayed older completion must not disturb bound row");
        assert_eq!(at_9.through_message_id, 310);

        // Direct state-machine check on BoundRow.submission_id.
        let mut state = SessionForkState::default();
        state.record_prompt_submit(Some("sub-direct".into()));
        state.apply_completion(&json!({
            "type": "message.complete",
            "payload": {"persisted_turn": {"complete": true, "submission_id": "sub-direct", "final_assistant_row_id": 500}}
        }));
        assert_eq!(
            state.bound,
            Some(BoundRow {
                row_id: 500,
                submission_id: Some("sub-direct".into()),
            })
        );
        assert!(state.pending.is_none());
    }
}
