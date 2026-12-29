//! Workflow viewer I/O. The app channel owns every asynchronous result.
use crate::app::AppMessage;
use crate::local_hermes::LocalHermes;
use hermes_client::{CallError, CallOptions, Client};
use hermes_contract::{
    methods::{canonical, legacy},
    native::NativeMethod,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use talaria_core::fleet::{Accept, ParkedAnswer, ParkedCall, RunRow};
use talaria_workflow::{
    journal::{JournalError, JournalReader, RunDir},
    progress::{
        ControlOutcome, ControlRequest, RunControl, blobs,
        live::{self, GatewayFailure, ProgressEffect, ProgressInput, ProgressState},
    },
    swarm::board,
};
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug, thiserror::Error)]
pub enum ProgressError {
    #[error("{0}")]
    Journal(#[from] JournalError),
    #[error("workflow viewer task failed")]
    Task,
}
pub struct ProgressService {
    pub run_dir: RunDir,
    pub offset: u64,
    client: Option<Client>,
    sender: Option<UnboundedSender<AppMessage>>,
}
impl ProgressService {
    pub fn new(run_dir: RunDir) -> Self {
        Self {
            run_dir,
            offset: 0,
            client: None,
            sender: None,
        }
    }
    pub fn set_connection(&mut self, client: Option<Client>, sender: UnboundedSender<AppMessage>) {
        self.client = client;
        self.sender = Some(sender);
    }
    pub async fn poll_once(&mut self, state: &mut ProgressState) -> Result<(), ProgressError> {
        let dir = self.run_dir.clone();
        let offset = self.offset;
        let result = tokio::task::spawn_blocking(move || {
            let (lines, offset) =
                JournalReader::read_from(&dir.path().join("journal.jsonl"), offset)?;
            Ok::<_, JournalError>((lines, offset, RunControl::pending(&dir)))
        })
        .await
        .map_err(|_| ProgressError::Task)?;
        let result = result
            .map_err(|e| {
                talaria_workflow::progress::tail::absolute_error(e, state.progress.last_seq)
            })
            .and_then(|(lines, offset, pending)| {
                talaria_workflow::progress::tail::check_sequence(&lines, state.progress.last_seq)?;
                Ok((lines, offset, pending))
            });
        match result {
            Ok((lines, offset, pending)) => {
                self.offset = offset;
                live::update(state, ProgressInput::Journal(lines));
                live::update(state, ProgressInput::Controls(pending));
            }
            Err(error) => {
                live::update(state, ProgressInput::Error(error.to_string()));
                return Err(error.into());
            }
        }
        Ok(())
    }
    pub async fn execute(
        &mut self,
        state: &mut ProgressState,
        effects: Vec<ProgressEffect>,
    ) -> Result<(), ProgressError> {
        let stop = effects.iter().any(|e| {
            matches!(
                e,
                ProgressEffect::Interrupt { .. } | ProgressEffect::CancelQueued { .. }
            )
        });
        if let Some(sender) = self.sender.clone() {
            let client = self.client.clone();
            let dir = self.run_dir.clone();
            let at_ms = state.now_ms;
            let keys: HashMap<String, String> = state
                .progress
                .agents
                .iter()
                .flat_map(|a| {
                    [a.session_id.clone(), a.stored_session_id.clone()]
                        .into_iter()
                        .flatten()
                        .map(|s| (s, a.key.clone()))
                })
                .collect();
            tokio::spawn(async move {
                // Sequential attach is intentional: opening a run never fans resume calls out.
                for effect in effects {
                    for input in perform(&dir, client.as_ref(), effect, &keys, at_ms).await {
                        let _ = sender.send(AppMessage::WorkflowProgress {
                            run: dir.path().to_path_buf(),
                            input,
                        });
                    }
                }
            });
        } else {
            // The offline harness has no application loop. It still uses the same file writer.
            for effect in effects {
                let keymap = state
                    .progress
                    .agents
                    .iter()
                    .flat_map(|a| {
                        [a.session_id.clone(), a.stored_session_id.clone()]
                            .into_iter()
                            .flatten()
                            .map(|id| (id, a.key.clone()))
                    })
                    .collect();
                let inputs = perform(
                    &self.run_dir,
                    self.client.as_ref(),
                    effect,
                    &keymap,
                    state.now_ms,
                )
                .await;
                for input in inputs {
                    live::update(state, input);
                }
            }
            if stop {
                self.poll_once(state).await?;
            }
        }
        Ok(())
    }
    pub async fn selected_prompt(&self, state: &mut ProgressState) -> Result<(), ProgressError> {
        let Some(key) = state.selected_agent_key() else {
            return Ok(());
        };
        let Some(a) = state.progress.agent(key) else {
            return Ok(());
        };
        if let Some(text) = &a.prompt {
            live::update(
                state,
                ProgressInput::PromptLoaded(text.lines().next().unwrap_or_default().into()),
            );
        } else if let Some(reference) = a.prompt_ref.clone() {
            let dir = self.run_dir.clone();
            let text = tokio::task::spawn_blocking(move || blobs::load_text(&dir, &reference))
                .await
                .map_err(|_| ProgressError::Task)?
                .map(|t| t.lines().next().unwrap_or_default().to_string())
                .unwrap_or_else(|_| "(prompt unavailable — journal blob missing)".into());
            live::update(state, ProgressInput::PromptLoaded(text));
        }
        Ok(())
    }
}
async fn typed<M: NativeMethod>(client: &Client, params: Value) -> Result<Value, CallError>
where
    M::Params: serde::de::DeserializeOwned,
    M::Result: serde::Serialize,
{
    let params = serde_json::from_value(params).map_err(|_| CallError::Encode)?;
    client
        .call_with::<M>(
            params,
            CallOptions {
                timeout: Some(Duration::from_secs(10)),
            },
        )
        .await
        .and_then(|r| serde_json::to_value(r).map_err(|_| CallError::Encode))
}
async fn perform(
    dir: &RunDir,
    client: Option<&Client>,
    effect: ProgressEffect,
    keys: &HashMap<String, String>,
    at_ms: i64,
) -> Vec<ProgressInput> {
    if let ProgressEffect::LoadEvidence { id, agent } = effect {
        let path = dir.path().to_owned();
        let loaded = tokio::task::spawn_blocking(move || {
            let value = if let Some(agent) = agent {
                let runs = path
                    .parent()
                    .ok_or_else(|| "run folder has no parent".to_owned())?;
                let target = path
                    .file_name()
                    .ok_or_else(|| "run folder has no name".to_owned())?
                    .to_string_lossy();
                talaria_workflow::runner::agents::agent_result(runs, &target, &agent)
                    .map_err(|error| error.to_string())?
                    .value
                    .ok_or_else(|| "agent has no saved report".to_owned())?
            } else {
                talaria_workflow::runner::evidence::run_document(&path)
                    .map_err(|error| error.to_string())?
            };
            Ok(evidence_text(&value))
        })
        .await
        .unwrap_or_else(|error| Err(format!("could not load evidence: {error}")));
        return vec![ProgressInput::EvidenceLoaded { id, result: loaded }];
    }
    if let ProgressEffect::WriteControl(id, request) = effect {
        let dir = dir.clone();
        let result = tokio::task::spawn_blocking(move || {
            let outcome = match request {
                ControlRequest::Pause => RunControl::request_pause(&dir, at_ms),
                ControlRequest::Resume => RunControl::request_resume(&dir),
                ControlRequest::Stop => RunControl::request_stop(&dir, at_ms),
                ControlRequest::Restart { key } => RunControl::request_restart(&dir, &key, at_ms),
                ControlRequest::Note { to, text } => Ok(RunControl::leave_note(&dir, to, &text)),
                ControlRequest::OfferShift { piece, step } => {
                    Ok(RunControl::offer_shift(&dir, &piece, step))
                }
                ControlRequest::Shift {
                    piece,
                    step,
                    revision,
                } => Ok(RunControl::shift(&dir, &piece, step, &revision)),
                ControlRequest::Raise { to, revision } => {
                    Ok(RunControl::raise(&dir, to, &revision))
                }
                ControlRequest::StopPiece { piece } => Ok(RunControl::stop_piece(&dir, &piece)),
                request @ (ControlRequest::ListModels
                | ControlRequest::OfferModel(_)
                | ControlRequest::AddModel { .. }) => {
                    let asks = RunControl::models(&dir, &request);
                    Ok(tokio::runtime::Handle::current().block_on(asks))
                }
                ControlRequest::AgentStop { key, restart } => {
                    RunControl::note_agent_stop(&dir, &key, restart, at_ms)
                }
            };
            (outcome, RunControl::pending(&dir))
        })
        .await;
        let (outcome, controls) = match result {
            Ok((outcome, controls)) => (
                outcome.unwrap_or_else(|e| ControlOutcome::Refused {
                    reason: e.to_string(),
                }),
                Some(controls),
            ),
            Err(_) => (
                ControlOutcome::Refused {
                    reason: "control request task failed".into(),
                },
                None,
            ),
        };
        let mut inputs = vec![ProgressInput::ControlDone(id, outcome)];
        if let Some(controls) = controls {
            inputs.push(ProgressInput::Controls(controls));
        }
        return inputs;
    }
    let session = match &effect {
        ProgressEffect::Attach { session_id }
        | ProgressEffect::AttachAndReconcile { session_id }
        | ProgressEffect::OpenSession { session_id }
        | ProgressEffect::Steer { session_id, .. }
        | ProgressEffect::Interrupt { session_id, .. }
        | ProgressEffect::CancelQueued { session_id, .. }
        | ProgressEffect::CheckStopped { session_id, .. }
        | ProgressEffect::SubSteer { session_id, .. }
        | ProgressEffect::SubInterrupt { session_id, .. } => session_id.clone(),
        _ => String::new(),
    };
    let key = keys.get(&session).cloned().unwrap_or_default();
    if let ProgressEffect::CheckStopped {
        session_id,
        admission_id,
        attempt,
    } = effect
    {
        let outcome =
            if let Some(client) = client {
                typed::<canonical::prompt_receipt::Marker>(client, json!({
                "session_id": session_id, "admission_id": admission_id, "include_result": true,
            })).await.ok().filter(|r| r["status"] == "terminal")
                .and_then(|r| r["outcome"].as_str().map(str::to_owned))
            } else {
                None
            };
        return vec![ProgressInput::StopReceipt {
            session_id,
            admission_id,
            attempt,
            outcome,
        }];
    }
    let Some(client) = client else {
        return vec![ProgressInput::GatewayResponse {
            session_id: session.clone(),
            key,
            result: Err(GatewayFailure {
                reason: "gateway disconnected — showing the journal".into(),
                stale_generation: false,
                disconnected: true,
            }),
        }];
    };
    let reconcile = matches!(effect, ProgressEffect::AttachAndReconcile { .. });
    let open = matches!(effect, ProgressEffect::OpenSession { .. });
    match effect {
        ProgressEffect::Attach { session_id }
        | ProgressEffect::AttachAndReconcile { session_id }
        | ProgressEffect::OpenSession { session_id } => {
            // Keep the request minimal; the generated resume params serialise default flags.
            let mut params = json!({"session_id": session_id});
            if !open {
                // Only what an agent waits for and does is read from this answer.
                params = crate::sessions::without_history(params);
            }
            let reply = client
                .call_raw(
                    "session.resume",
                    params,
                    CallOptions {
                        timeout: Some(Duration::from_secs(10)),
                    },
                )
                .await
                .and_then(|v| {
                    serde_json::from_value::<canonical::session_resume::Result>(v).map_err(|_| {
                        CallError::BadResult {
                            method: "session.resume".into(),
                            reason: "result did not decode",
                        }
                    })
                })
                .and_then(|v| serde_json::to_value(v).map_err(|_| CallError::Encode));
            match reply {
                Ok(snapshot) => {
                    let Some(runtime_id) = accepted_runtime_id(&session_id, &snapshot, keys) else {
                        return vec![ProgressInput::GatewayResponse {
                            session_id: session.clone(),
                            key,
                            result: Err(GatewayFailure {
                                reason: crate::sessions::DIFFERENT_SESSION.into(),
                                stale_generation: false,
                                disconnected: false,
                            }),
                        }];
                    };
                    let mut inputs = vec![ProgressInput::Attached {
                        session_id,
                        runtime_id: runtime_id.clone(),
                        generation: snapshot["execution_generation"].as_i64(),
                    }];
                    if let Ok(hydrated) = serde_json::from_value(snapshot.clone()) {
                        inputs.push(ProgressInput::Hydrated {
                            session_id: runtime_id.clone(),
                            snapshot: hydrated,
                        });
                    }
                    if reconcile {
                        match typed::<legacy::subagent_list::Marker>(
                            client,
                            json!({"session_id":runtime_id}),
                        )
                        .await
                        .and_then(|v| serde_json::from_value(v).map_err(|_| CallError::Encode))
                        {
                            Ok(list) => inputs.push(ProgressInput::Reconciled {
                                session_id: runtime_id.clone(),
                                list,
                            }),
                            Err(e) => inputs.push(ProgressInput::GatewayResponse {
                                session_id: runtime_id.clone(),
                                key: key.clone(),
                                result: Err(failure(e)),
                            }),
                        }
                    }
                    if open {
                        inputs.push(ProgressInput::Opened(runtime_id));
                    }
                    inputs
                }
                Err(e) => vec![ProgressInput::GatewayResponse {
                    session_id: session.clone(),
                    key,
                    result: Err(failure(e)),
                }],
            }
        }
        effect => {
            let result = match effect {
                ProgressEffect::Steer {
                    session_id,
                    generation,
                    text,
                } => typed::<canonical::session_steer::Marker>(
                    client,
                    json!({"session_id":session_id,"execution_generation":generation,"text":text}),
                )
                .await,
                ProgressEffect::Interrupt {
                    session_id,
                    generation,
                } => {
                    typed::<canonical::session_interrupt::Marker>(
                        client,
                        json!({"session_id":session_id,"execution_generation":generation}),
                    )
                    .await
                }
                ProgressEffect::CancelQueued {
                    session_id,
                    admission_id,
                } => {
                    typed::<canonical::prompt_cancel::Marker>(
                        client,
                        json!({"session_id":session_id,"admission_id":admission_id}),
                    )
                    .await
                }
                ProgressEffect::SubSteer {
                    session_id,
                    subagent_id,
                    text,
                } => {
                    typed::<legacy::subagent_steer::Marker>(
                        client,
                        json!({"session_id":session_id,"subagent_id":subagent_id,"text":text}),
                    )
                    .await
                }
                ProgressEffect::SubInterrupt {
                    session_id,
                    subagent_id,
                } => {
                    typed::<legacy::subagent_interrupt::Marker>(
                        client,
                        json!({"session_id":session_id,"subagent_id":subagent_id}),
                    )
                    .await
                }
                _ => return vec![],
            };
            vec![ProgressInput::GatewayResponse {
                session_id: session.clone(),
                key,
                result: result.map_err(failure),
            }]
        }
    }
}

fn evidence_text(value: &Value) -> Vec<String> {
    fn append(lines: &mut Vec<String>, value: &Value) {
        let text = value.as_str().map(str::to_owned).unwrap_or_else(|| {
            serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".into())
        });
        lines.extend(text.lines().map(str::to_owned));
    }
    let mut lines = Vec::new();
    if let Value::Object(fields) = value {
        let priority = ["status", "summary", "final"];
        for key in priority.iter().copied().chain(
            fields
                .keys()
                .map(String::as_str)
                .filter(|key| !priority.contains(key)),
        ) {
            if let Some(value) = fields.get(key) {
                lines.push(format!("{key}:"));
                append(&mut lines, value);
                lines.push(String::new());
            }
        }
    } else {
        append(&mut lines, value);
    }
    lines
}
/// The runtime id of a resume, when it names the attempt that was requested.
///
/// A returned id that differs from the requested id is accepted only when the journal
/// already binds it to the same agent.
fn accepted_runtime_id(
    requested_id: &str,
    snapshot: &Value,
    keys: &HashMap<String, String>,
) -> Option<String> {
    let returned = snapshot["session_id"].as_str().unwrap_or("");
    if crate::sessions::requested_session_matches(requested_id, returned) {
        return Some(returned.to_string());
    }
    let requested = requested_id.trim();
    let stored = snapshot["stored_session_id"].as_str().unwrap_or("");
    if requested.is_empty() || returned.trim().is_empty() || stored != requested {
        return None;
    }
    let agent = keys.get(requested)?;
    (keys.get(returned) == Some(agent)).then(|| returned.to_string())
}

fn failure(error: CallError) -> GatewayFailure {
    let stale_generation = matches!(&error,CallError::Rpc(e) if e.code==4001&&e.reason.as_deref()==Some("stale_generation"));
    let disconnected = matches!(error, CallError::NotConnected | CallError::Unknown { .. });
    let reason = match error {
        CallError::Rpc(e) => e.reason.unwrap_or(e.message),
        CallError::TimedOut { .. } => "no answer — the journal has not moved".into(),
        _ => "gateway request failed".into(),
    };
    GatewayFailure {
        reason: reason
            .chars()
            .filter(|c| !c.is_control())
            .take(240)
            .collect(),
        stale_generation,
        disconnected,
    }
}

/// One state per run survives closing the overlay. No discovery is performed here.
#[derive(Default)]
pub struct ProgressViews {
    pub picker: Option<talaria_workflow::runner::ProgressPicker>,
    pub states: HashMap<PathBuf, ProgressState>,
    pub active: Option<PathBuf>,
    pub offsets: HashMap<PathBuf, u64>,
    pub polling: std::collections::HashSet<PathBuf>,
    pub last_poll_ms: u64,
    pub profiles: HashMap<PathBuf, String>,
    pub scoped: std::collections::HashSet<PathBuf>,
    pub last_tick_ms: u64,
    /// The row to select once a run that is being read again has loaded.
    pub pending_selection: Option<(PathBuf, talaria_workflow::progress::live::NodeKey)>,
}
impl ProgressViews {
    pub(crate) fn next_tick_ms(&self) -> Option<u64> {
        let view = self.states.get(self.active.as_ref()?)?;
        view.error
            .is_none()
            .then_some(self.last_tick_ms.max(self.last_poll_ms).saturating_add(250))
    }
}

pub(crate) fn load_picker(read_local_cache: bool) -> talaria_workflow::runner::ProgressPicker {
    talaria_workflow::runner::ProgressPicker::load_with_local_cache(
        &talaria_workflow::runner::runs_dir(None),
        read_local_cache,
    )
}

/// One local scan. The runner may still count a call as parked while it waits for
/// the next reply. Only unanswered attention records belong in the operator queue.
#[derive(Default, PartialEq)]
pub(crate) struct FleetRuns {
    pub rows: Vec<RunRow>,
    pub waiting: Vec<(i64, ParkedCall)>,
}

pub(crate) fn fleet_runs(root: &Path, profile: Option<&str>) -> FleetRuns {
    use talaria_workflow::runner::{ProgressPicker, RunStatus, runs::GateState};
    let picker = ProgressPicker::load_with_local_cache(root, false);
    let mut result = FleetRuns::default();
    for run in picker.rows() {
        if !matches!(
            run.status,
            RunStatus::Running | RunStatus::Starting | RunStatus::Parked | RunStatus::Unreadable
        ) || profile.is_some_and(|p| !run.profile.is_empty() && p != run.profile)
        {
            continue;
        }
        let path = Path::new(&run.run_dir);
        let Some(id) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let mut row = RunRow {
            run_id: id.into(),
            name: run.name.clone(),
            profile: run.profile.clone(),
            status: run.status.as_str().into(),
            paused: run.gate == Some(GateState::Paused),
            agents_finished: run.agents_finished,
            agents_total_known: run.agents_total_known,
            parked: run.parked,
            tokens_spent: run.tokens_spent,
        };
        let calls = if id != run.run_id || path.is_symlink() || run.status == RunStatus::Unreadable
        {
            None
        } else if run.parked > 0 {
            parked_calls(path, id).ok()
        } else {
            Some(Vec::new())
        };
        if let Some(calls) = calls {
            for (at, call) in calls {
                // A published answer is final even before the runner consumes its file.
                let file = format!("{}.{}.{}.json", call.key, call.attempt, call.episode);
                if !path.join("resolutions").join(file).exists() {
                    result.waiting.push((at, call));
                }
            }
        } else {
            row.name = id.into();
            row.status = "unreadable".into();
            row.parked = 0;
        }
        result.rows.push(row);
    }
    result.waiting.sort_by_key(|(at, _)| *at);
    result
}

fn parked_calls(path: &Path, id: &str) -> Result<Vec<(i64, ParkedCall)>, JournalError> {
    use talaria_workflow::journal::{AttentionCause, replay_parked};
    let dir = RunDir::open(path)?;
    Ok(replay_parked(&dir)?
        .into_iter()
        .map(|(at, call)| {
            (
                at,
                ParkedCall {
                    run_id: id.into(),
                    key: call.key,
                    attempt: call.attempt,
                    episode: call.episode,
                    label: call.label,
                    detail: call.detail,
                    stopped: call.cause == AttentionCause::Stopped,
                    accept: match call.cause {
                        AttentionCause::NoAnswer => Some(Accept::Unchecked),
                        AttentionCause::NotMet => Some(Accept::NotMet),
                        _ => None,
                    },
                    swarm: call.cause.is_of_a_swarm(),
                },
            )
        })
        .collect())
}

pub(crate) fn publish_parked(
    root: &Path,
    call: &ParkedCall,
    answer: ParkedAnswer,
    local: &std::sync::Weak<()>,
) -> Result<&'static str, String> {
    use talaria_workflow::{
        journal::Resolution,
        runner::{AnswerError, answer_parked},
    };
    const ALREADY: &str = "This workflow call was already answered.";
    let path = root.join(&call.run_id);
    if local.strong_count() == 0 || path.is_symlink() || path.parent() != Some(root) {
        return Err("This local workflow is no longer available.".into());
    }
    let calls = parked_calls(&path, &call.run_id).map_err(|error| error.to_string())?;
    if !calls.iter().any(|(_, current)| current == call) {
        return Ok(ALREADY);
    }
    let resolution = match answer {
        ParkedAnswer::Fail => Resolution::Fail,
        ParkedAnswer::Rerun => Resolution::Rerun,
        ParkedAnswer::Abort => Resolution::Abort,
        ParkedAnswer::UseReply => Resolution::UseReply,
        ParkedAnswer::Accept => Resolution::Accept,
    };
    if local.strong_count() == 0 {
        return Err("The local fleet closed before the answer was sent.".into());
    }
    // An explicit path avoids resolving a same-named directory in the process working directory.
    let target = path
        .to_str()
        .ok_or("Cannot read the workflow folder name.")?;
    match answer_parked(
        root,
        target,
        &call.key,
        call.attempt,
        call.episode,
        resolution,
    ) {
        Ok(()) => Ok("Workflow answer published."),
        Err(AnswerError::AlreadyAnswered { .. }) => Ok(ALREADY),
        Err(error) => Err(error.to_string()),
    }
}

pub struct OpenedRun {
    pub path: PathBuf,
    pub profile: String,
    pub state: ProgressState,
    pub offset: u64,
}
pub struct PollBatch {
    pub lines: Vec<talaria_workflow::journal::RecordLine>,
    pub offset: u64,
    pub controls: talaria_workflow::progress::PendingControls,
    pub verdict: Option<talaria_workflow::runner::evidence::Verdict>,
    /// Whether a runner held the run lock; `None` when the lock could not be read.
    pub runner_alive: Option<bool>,
    pub board: BoardRead,
}
/// The next lines of a swarm's board and where the ones after them begin, or why it cannot be
/// read. A run without a swarm has none.
pub type BoardRead = Result<(Vec<board::Line>, u64), String>;

fn read_board(run: &Path, offset: u64) -> BoardRead {
    board::read_from(&run.join(board::FILE), offset).map_err(|error| error.to_string())
}
pub(crate) fn open_run(path: PathBuf, read_local_cache: bool) -> Result<OpenedRun, String> {
    let dir = match RunDir::open(&path) {
        Ok(dir) => dir,
        Err(error) => {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("workflow")
                .to_string();
            let mut state =
                ProgressState::new(talaria_workflow::progress::RunProgress::empty(name));
            state.error = Some(error.to_string());
            return Ok(OpenedRun {
                path,
                profile: String::new(),
                state,
                offset: 0,
            });
        }
    };
    // Before the journal, so that every turn the board names is in it.
    let board = read_board(&path, 0);
    let (mut state, offset) =
        match talaria_workflow::progress::Tail::open_with_local_cache(&dir, read_local_cache) {
            Ok((progress, tail)) => (ProgressState::new(progress), tail.offset),
            Err(error) => {
                let mut state = ProgressState::new(
                    talaria_workflow::progress::RunProgress::from_records(dir.manifest(), &[]),
                );
                state.error = Some(error.to_string());
                (state, 0)
            }
        };
    if !matches!(&board, Ok((lines, _)) if lines.is_empty()) {
        live::update(&mut state, ProgressInput::Board(board));
    }
    state.runs_flag = talaria_workflow::runner::runs_dir_flag(path.parent());
    Ok(OpenedRun {
        profile: dir.manifest().profile.clone(),
        path,
        state,
        offset,
    })
}
pub(crate) fn poll_run(
    path: &std::path::Path,
    offset: u64,
    board_offset: u64,
    last_seq: u64,
) -> Result<PollBatch, String> {
    let dir = RunDir::open(path).map_err(|e| e.to_string())?;
    // Probe before reading: a runner that writes its last record and exits is then read whole.
    let runner_alive = talaria_workflow::runner::runs::runner_alive(path).ok();
    // Before the journal, so that every turn the board names is in it.
    let board = read_board(path, board_offset);
    let (lines, offset) = JournalReader::read_from(&path.join("journal.jsonl"), offset)
        .map_err(|e| talaria_workflow::progress::tail::absolute_error(e, last_seq).to_string())?;
    talaria_workflow::progress::tail::check_sequence(&lines, last_seq)
        .map_err(|e| e.to_string())?;
    Ok(PollBatch {
        verdict: lines
            .last()
            .filter(|line| {
                matches!(
                    line.record,
                    talaria_workflow::journal::Record::RunFinished { .. }
                )
            })
            .map(|_| talaria_workflow::runner::evidence::verdict(path)),
        lines,
        offset,
        controls: RunControl::pending(&dir),
        runner_alive,
        board,
    })
}
pub(crate) fn spawn_effects(
    path: PathBuf,
    connection: WorkflowConnection,
    sender: UnboundedSender<AppMessage>,
    effects: Vec<ProgressEffect>,
    keys: HashMap<String, String>,
    at_ms: i64,
) {
    tokio::spawn(async move {
        let target = path.clone();
        let dir = tokio::task::spawn_blocking(move || RunDir::open(&target)).await;
        if let Ok(Ok(dir)) = dir {
            let local_only = !effects.is_empty()
                && effects.iter().all(|e| {
                    matches!(
                        e,
                        ProgressEffect::WriteControl(..) | ProgressEffect::LoadEvidence { .. }
                    )
                });
            let client = match if local_only {
                Ok(None)
            } else {
                connection.client(&dir, &sender).await
            } {
                Ok(client) => client,
                Err(reason) => {
                    let _ = sender.send(AppMessage::WorkflowProgress {
                        run: path,
                        input: ProgressInput::Error(reason),
                    });
                    return;
                }
            };
            for effect in effects {
                for input in perform(&dir, client.as_ref(), effect, &keys, at_ms).await {
                    let _ = sender.send(AppMessage::WorkflowProgress {
                        run: path.clone(),
                        input,
                    });
                }
            }
        }
    });
}

/// Cached I/O resources only; reducer state stays on the application channel.
#[derive(Default)]
pub(crate) struct WorkflowConnections {
    runs: tokio::sync::Mutex<HashMap<PathBuf, ScopedConnection>>,
}
impl WorkflowConnections {
    /// Leave the gateway on this computer: a remote is the target now.
    pub(crate) async fn close(&self) {
        self.runs.lock().await.clear();
    }
}
struct ScopedConnection {
    client: Client,
    /// Kept until the connection is dropped so the reader is not detached early.
    /// Dropping the handle detaches the reader; it is not aborted. Aborting it would drop
    /// a queued server request and write `-32603`.
    inbound: tokio::task::JoinHandle<()>,
}
pub(crate) struct WorkflowConnection {
    pub local: LocalHermes,
    pub fallback: Option<Client>,
    pub cache: Arc<WorkflowConnections>,
}
impl WorkflowConnection {
    async fn client(
        &self,
        dir: &RunDir,
        sender: &UnboundedSender<AppMessage>,
    ) -> Result<Option<Client>, String> {
        if !self.local.is_open() {
            return Ok(None);
        }
        let profile = &dir.manifest().profile;
        // A same-profile run used to borrow the foreground client. That client is the prompt
        // owner, so a workflow session request was answered there. Every named profile opens
        // its own passive link instead.
        if profile.is_empty() {
            return Ok(self.fallback.clone());
        }
        let mut runs = self.cache.runs.lock().await;
        if let Some(cached) = runs.get(dir.path())
            && !cached.inbound.is_finished()
        {
            let _ = sender.send(AppMessage::WorkflowScoped(dir.path().to_path_buf()));
            let _ = sender.send(AppMessage::WorkflowProgress {
                run: dir.path().to_path_buf(),
                input: ProgressInput::Connected(true),
            });
            return Ok(Some(cached.client.clone()));
        }
        runs.remove(dir.path());
        let gateway = match self.local.discover().await {
            Ok(gateway) => gateway,
            // In-process clients and replay tests have no discovery socket.
            Err(_) => return Ok(self.fallback.clone()),
        };
        let resolved = gateway
            .endpoint()
            .resolve_profile(profile)
            .map_err(|e| e.to_string())?;
        let ticket = gateway.ticket(&resolved).await.map_err(|e| e.to_string())?;
        let mut connection = hermes_client::connect(gateway.endpoint(), ticket)
            .await
            .map_err(|e| e.to_string())?;
        connection.set_flight_role(hermes_client::record::FlightRole::Side);
        hermes_client::handshake(&mut connection)
            .await
            .map_err(|e| e.to_string())?;
        let (client, inbound) = Client::start_with_policy(
            connection.into_parts(),
            hermes_client::ServerRequestPolicy::IgnoreAll,
        );
        let run = dir.path().to_path_buf();
        let _ = sender.send(AppMessage::WorkflowScoped(run.clone()));
        let _ = sender.send(AppMessage::WorkflowProgress {
            run: run.clone(),
            input: ProgressInput::Connected(true),
        });
        let tx = sender.clone();
        let task = tokio::spawn(async move {
            // Keep reading after the app channel closes. Returning would drop queued
            // server requests and write `-32603` while this client is still connected.
            let mut inbound = crate::passive_inbound::PassiveInbound::new(inbound);
            while let Some(item) = inbound.next().await {
                for input in workflow_inbound(item) {
                    if tx
                        .send(AppMessage::WorkflowProgress {
                            run: run.clone(),
                            input,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }
        });
        runs.insert(
            dir.path().to_path_buf(),
            ScopedConnection {
                client: client.clone(),
                inbound: task,
            },
        );
        Ok(Some(client))
    }
}
fn workflow_inbound(item: hermes_client::Inbound) -> Vec<ProgressInput> {
    match item {
        hermes_client::Inbound::Event(event) => {
            // Hermes sends broadcasts with an empty session id; none belongs to a run.
            let Some(session_id) = event.frame.session_id.filter(|s| !s.is_empty()) else {
                return vec![];
            };
            let mut inputs = vec![];
            if let Some(generation) = event.frame.execution_generation {
                inputs.push(ProgressInput::Generation {
                    session_id: session_id.clone(),
                    generation,
                });
            }
            inputs.push(
                if let Some(event) = talaria_core::subagents::SubagentEvent::from_notification(
                    &event.frame.notification,
                ) {
                    ProgressInput::Subagent { session_id, event }
                } else {
                    ProgressInput::Gateway {
                        session_id,
                        event: event.frame.notification,
                    }
                },
            );
            inputs
        }
        hermes_client::Inbound::Closed(_) => vec![ProgressInput::Connected(false)],
        // A dropped responder writes `-32603`, which Hermes reads as a skip for every viewer.
        hermes_client::Inbound::ServerRequest(request) => {
            request.responder.ignore();
            vec![]
        }
        hermes_client::Inbound::Malformed(_) => vec![],
    }
}

#[cfg(test)]
#[path = "../tests/support/mock_gateway.rs"]
mod progress_mock_gateway;

#[cfg(test)]
#[path = "../../talaria-workflow/tests/support/swarm_story.rs"]
mod swarm_story;

#[cfg(test)]
mod connection_tests {
    use super::*;
    use progress_mock_gateway::StandaloneGateway;
    use talaria_workflow::progress::swarm_view::Tab;

    #[test]
    fn evidence_puts_summary_first_and_keeps_report_lines_readable() {
        let lines = evidence_text(
            &json!({"builders":[1], "final":"one\ntwo", "summary":"done", "status":"verified"}),
        );
        assert_eq!(&lines[..3], &["status:", "verified", ""]);
        assert!(lines.windows(2).any(|pair| pair == ["one", "two"]));
        assert!(
            lines.iter().position(|line| line == "final:").unwrap()
                < lines.iter().position(|line| line == "builders:").unwrap()
        );
    }

    #[tokio::test]
    async fn run_evidence_loads_without_a_gateway() {
        let root = tempfile::tempdir().unwrap();
        let dir = run(root.path());
        std::fs::write(
            dir.path().join("outcome.json"),
            r#"{"result":{"status":"verified"}}"#,
        )
        .unwrap();
        let input = perform(
            &dir,
            None,
            ProgressEffect::LoadEvidence { id: 4, agent: None },
            &HashMap::new(),
            0,
        )
        .await;
        assert!(
            matches!(&input[..], [ProgressInput::EvidenceLoaded { id: 4, result: Ok(lines) }] if lines.iter().any(|line| line == "verified"))
        );
    }

    fn run(root: &std::path::Path) -> RunDir {
        let folder = root.join("01JB2X9Q4M8Z7K3T5V6W8Y0A1C");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("manifest.json"), serde_json::to_vec(&json!({
            "v":1,"run_id":"01JB2X9Q4M8Z7K3T5V6W8Y0A1C","created_at_ms":1000,
            "workflow":{"name":"review-branch","script_sha256":"a".repeat(64)},
            "args":null,"started_at_ms":1,"seed":4242,"profile":"fixture",
            "on_unknown":"wait","talaria_version":env!("CARGO_PKG_VERSION"),"hermes":{},"roster":{},"approval_policy":{}
        })).unwrap()).unwrap();
        RunDir::open(&folder).unwrap()
    }

    /// Write the first `board` and `journal` lines of a story, as its runner had by then.
    fn write(dir: &RunDir, told: &swarm_story::Story, (board, journal): (usize, usize)) -> Vec<u8> {
        fn text(lines: &[impl serde::Serialize]) -> Vec<u8> {
            let lines = lines.iter().map(|line| serde_json::to_vec(line).unwrap());
            lines
                .flat_map(|line| [line, b"\n".to_vec()].concat())
                .collect()
        }
        let board = text(&told.board[..board]);
        std::fs::write(dir.path().join("board.jsonl"), &board).unwrap();
        let journal = text(&told.journal[..journal]);
        std::fs::write(dir.path().join("journal.jsonl"), journal).unwrap();
        board
    }

    #[test]
    fn a_run_with_a_swarm_opens_on_the_swarm() {
        let runs = tempfile::tempdir().unwrap();
        let dir = run(runs.path());
        let told = swarm_story::shutdown();
        for (what, pieces) in [("coordinator #1", 3), ("finished", 11)] {
            let moment = told.moment(what);
            write(&dir, &told, (moment.board, moment.journal));
            let state = open_run(dir.path().to_path_buf(), false).unwrap().state;
            assert_eq!(state.swarm.board().unwrap().pieces.len(), pieces);
            assert_eq!(state.swarm.tab(), Some(Tab::Swarm));
        }
    }

    /// The command that lets a run go on finds one in another folder only with that folder.
    #[test]
    fn an_opened_run_knows_the_folder_it_was_found_in() {
        let runs = tempfile::tempdir().unwrap();
        let state = open_run(run(runs.path()).path().to_path_buf(), false).unwrap();
        let folder = runs.path().display();
        assert_eq!(state.state.runs_flag, format!(" --runs-dir {folder}"));
    }

    #[test]
    fn a_swarm_that_goes_on_is_followed_from_where_its_board_was_read_to() {
        let runs = tempfile::tempdir().unwrap();
        let dir = run(runs.path());
        let path = dir.path().to_path_buf();
        let told = swarm_story::shutdown();
        let at = |what| {
            let moment = told.moment(what);
            (moment.board, moment.journal)
        };
        let open = || open_run(path.clone(), false).unwrap();
        let poll = |state: &mut ProgressState, offset: &mut u64| {
            let batch =
                poll_run(&path, *offset, state.swarm.offset, state.progress.last_seq).unwrap();
            *offset = batch.offset;
            live::update(state, ProgressInput::Journal(batch.lines));
            live::update(state, ProgressInput::Board(batch.board));
        };
        write(&dir, &told, at("coordinator #1"));
        let OpenedRun {
            mut state,
            mut offset,
            ..
        } = open();
        assert_eq!(state.swarm.board().unwrap().pieces.len(), 3);
        poll(&mut state, &mut offset);
        let quiet = state.revision;
        poll(&mut state, &mut offset);
        assert_eq!(state.revision, quiet, "nothing new was read");

        // The runner is in the middle of a line.
        let board = write(&dir, &told, at("coordinator #3"));
        std::fs::write(path.join("board.jsonl"), &board[..board.len() - 9]).unwrap();
        poll(&mut state, &mut offset);
        std::fs::write(path.join("board.jsonl"), &board).unwrap();
        poll(&mut state, &mut offset);
        assert_eq!(state.swarm.offset, board.len() as u64);
        assert_eq!(state.swarm.board(), open().state.swarm.board());

        // A resume writes the same board again from its start.
        std::fs::write(path.join("board.jsonl"), &board[..40]).unwrap();
        poll(&mut state, &mut offset);
        write(&dir, &told, at("finished"));
        poll(&mut state, &mut offset);
        assert_eq!(state.swarm.problem, None);
        assert_eq!(state.swarm.board(), open().state.swarm.board());
        assert!(state.swarm.board().unwrap().ended.is_some());
    }

    #[test]
    fn a_board_that_cannot_be_read_does_not_hide_the_run() {
        let runs = tempfile::tempdir().unwrap();
        let dir = run(runs.path());
        let path = dir.path().to_path_buf();
        let told = swarm_story::shutdown();
        let moment = told.moment("coordinator #1");
        write(&dir, &told, (moment.board, moment.journal));
        std::fs::write(path.join("board.jsonl"), "not a line\n").unwrap();
        let opened = open_run(path.clone(), false).unwrap().state;
        assert!(!opened.progress.agents.is_empty() && opened.error.is_none());
        let problem = opened.swarm.problem.unwrap();
        assert!(problem.contains("board.jsonl"), "{problem}");
        let batch = poll_run(&path, 0, 0, 0).unwrap();
        assert!(!batch.lines.is_empty() && batch.board.is_err());
        // Without a swarm there is no board, and nothing is said about one.
        std::fs::remove_file(path.join("board.jsonl")).unwrap();
        let opened = open_run(path.clone(), false).unwrap().state;
        assert!(opened.swarm.board().is_none() && opened.swarm.problem.is_none());
        assert_eq!(opened.revision, 0);
        assert_eq!(poll_run(&path, 0, 0, 0).unwrap().board, Ok((vec![], 0)));
    }

    #[test]
    fn foreign_workflow_reuses_profile_ticket_and_forwards_inbound() {
        let home = tempfile::tempdir().unwrap();
        let runs = tempfile::tempdir().unwrap();
        let dir = run(runs.path());
        let gateway = StandaloneGateway::start(home.path());
        gateway.block_on(async {
            let binding = WorkflowConnection {
                local: LocalHermes::of_this_computer(home.path().to_path_buf()),
                fallback: None,
                cache: Arc::default(),
            };
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let client = binding.client(&dir, &tx).await.unwrap().unwrap();
            assert!(matches!(
                rx.recv().await.unwrap(),
                AppMessage::WorkflowScoped(_)
            ));
            assert!(matches!(
                rx.recv().await.unwrap(),
                AppMessage::WorkflowProgress {
                    input: ProgressInput::Connected(true),
                    ..
                }
            ));
            let _ = binding.client(&dir, &tx).await.unwrap().unwrap();
            assert_eq!(gateway.tickets_issued(), 1);
            let ticket = gateway.ticket_records().remove(0);
            assert_eq!(ticket.scope, "profile");
            assert_eq!(
                ticket.profile_id,
                home.path()
                    .join("profiles/fixture")
                    .canonicalize()
                    .unwrap()
                    .to_string_lossy()
            );
            assert_eq!(ticket.purpose, "interactive");
            let snapshot = client
                .call_raw(
                    "session.resume",
                    json!({"session_id":progress_mock_gateway::SESSION_ID}),
                    CallOptions::default(),
                )
                .await
                .unwrap();
            assert!(snapshot["session_id"].is_string());
            gateway
                .send_event("message.delta", json!({"text":"fixture-only"}))
                .await;
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    if let AppMessage::WorkflowProgress {
                        run,
                        input: ProgressInput::Gateway { session_id, .. },
                    } = rx.recv().await.unwrap()
                    {
                        assert_eq!(run, dir.path());
                        assert_eq!(session_id, progress_mock_gateway::SESSION_ID);
                        break;
                    }
                }
            })
            .await
            .unwrap();
            client.close().await;
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    if matches!(
                        rx.recv().await.unwrap(),
                        AppMessage::WorkflowProgress {
                            input: ProgressInput::Connected(false),
                            ..
                        }
                    ) {
                        break;
                    }
                }
            })
            .await
            .unwrap();
        });
    }

    #[test]
    fn scoped_link_drops_session_less_broadcasts() {
        let event = |params: Value| {
            hermes_client::Inbound::Event(hermes_client::InboundEvent {
                generation: hermes_client::Generation(1),
                frame: hermes_contract::events::EventFrame::from_params(&params).unwrap(),
                raw: params,
            })
        };
        let broadcast = workflow_inbound(event(
            json!({"type":"platforms.changed","session_id":"","payload":{}}),
        ));
        assert!(broadcast.is_empty(), "a broadcast reached the view");
        let owned = workflow_inbound(event(json!({
            "type":"message.delta","session_id":progress_mock_gateway::SESSION_ID,
            "payload":{"text":"fixture-only"}
        })));
        assert!(matches!(
            owned.as_slice(),
            [ProgressInput::Gateway { session_id, .. }]
                if session_id == progress_mock_gateway::SESSION_ID
        ));
    }

    #[test]
    fn a_poll_reports_whether_the_runner_holds_the_lock() {
        let runs = tempfile::tempdir().unwrap();
        let dir = run(runs.path());
        std::fs::write(dir.path().join("journal.jsonl"), b"").unwrap();
        let free = poll_run(dir.path(), 0, 0, 0).unwrap();
        assert_eq!(free.runner_alive, Some(false));
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.path().join("run.lock"))
            .unwrap();
        lock.lock().unwrap();
        let held = poll_run(dir.path(), 0, 0, 0).unwrap();
        assert_eq!(held.runner_alive, Some(true));
    }

    #[tokio::test]
    async fn agents_attach_without_the_history_and_keep_what_waits_for_an_answer() {
        let runs = tempfile::tempdir().unwrap();
        let dir = run(runs.path());
        let (gateway, client, _inbound) = progress_mock_gateway::MockGateway::start().await;
        let mut waiting = progress_mock_gateway::data_snapshot("open_approval.json");
        waiting["running"] = json!(true);
        let id = waiting["session_id"].as_str().unwrap().to_owned();
        gateway.add_session_snapshot(waiting.clone());
        for (effect, is_whole) in [
            (
                ProgressEffect::Attach {
                    session_id: id.clone(),
                },
                false,
            ),
            (
                ProgressEffect::AttachAndReconcile {
                    session_id: id.clone(),
                },
                false,
            ),
            (
                ProgressEffect::OpenSession {
                    session_id: id.clone(),
                },
                true,
            ),
        ] {
            let before = gateway.requests("session.resume").len();
            let inputs = perform(&dir, Some(&client), effect, &HashMap::new(), 0).await;
            let asked = &gateway.requests("session.resume")[before..];
            assert_eq!(asked.len(), 1);
            assert_eq!(asked[0].params.get("omit_messages").is_none(), is_whole);
            let snapshot = inputs
                .iter()
                .find_map(|input| match input {
                    ProgressInput::Hydrated { snapshot, .. } => Some(snapshot),
                    _ => None,
                })
                .expect("the state of the agent");
            assert!(snapshot.running);
            assert_eq!(snapshot.prompts.len(), 1);
            assert_eq!(
                json!(snapshot.prompts[0].prompt_id),
                waiting["prompts"][0]["prompt_id"]
            );
        }
    }

    #[tokio::test]
    async fn absent_discovery_uses_mock_client() {
        let runs = tempfile::tempdir().unwrap();
        let dir = run(runs.path());
        let (gateway, client, _inbound) = progress_mock_gateway::MockGateway::start().await;
        let home = tempfile::tempdir().unwrap();
        let binding = WorkflowConnection {
            local: LocalHermes::of_this_computer(home.path().to_path_buf()),
            fallback: Some(client),
            cache: Arc::default(),
        };
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let fallback = binding.client(&dir, &tx).await.unwrap().unwrap();
        fallback
            .call_raw(
                "session.resume",
                json!({"session_id":progress_mock_gateway::SESSION_ID}),
                CallOptions::default(),
            )
            .await
            .unwrap();
        assert_eq!(gateway.requests("session.resume").len(), 1);
    }

    #[test]
    fn discovered_gateway_ticket_refusal_never_uses_foreground_client() {
        let home = tempfile::tempdir().unwrap();
        let runs = tempfile::tempdir().unwrap();
        let dir = run(runs.path());
        let gateway = StandaloneGateway::start(home.path());
        gateway.set_refuse_tickets(true);
        gateway.block_on(async {
            let (_fallback_gateway, fallback, _inbound) =
                progress_mock_gateway::MockGateway::start().await;
            let binding = WorkflowConnection {
                local: LocalHermes::of_this_computer(home.path().to_path_buf()),
                fallback: Some(fallback),
                cache: Arc::default(),
            };
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            assert!(binding.client(&dir, &tx).await.is_err());
        });
    }

    #[test]
    fn same_profile_workflow_link_ignores_server_requests() {
        let home = tempfile::tempdir().unwrap();
        let runs = tempfile::tempdir().unwrap();
        let dir = run(runs.path());
        let gateway = StandaloneGateway::start(home.path());
        gateway.block_on(async {
            let (_other, fallback, _inbound) = progress_mock_gateway::MockGateway::start().await;
            let binding = WorkflowConnection {
                local: LocalHermes::of_this_computer(home.path().to_path_buf()),
                fallback: Some(fallback),
                cache: Arc::default(),
            };
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let client = binding
                .client(&dir, &tx)
                .await
                .unwrap()
                .expect("same-profile monitoring opens its own link");
            assert_eq!(gateway.tickets_issued(), 1);
            let id = gateway.server_request("sudo").await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            let answers = gateway.answers_for(&id);
            assert!(
                answers.is_empty(),
                "the same-profile workflow link wrote an answer: {answers:?}"
            );
            drop(client);
            drop(binding);
            tokio::time::sleep(Duration::from_millis(200)).await;
            let answers = gateway.answers_for(&id);
            assert!(
                answers.is_empty(),
                "closing the same-profile workflow link wrote an answer: {answers:?}"
            );
        });
    }

    #[test]
    fn workflow_scoped_link_ignores_server_requests() {
        let home = tempfile::tempdir().unwrap();
        let runs = tempfile::tempdir().unwrap();
        let dir = run(runs.path());
        let gateway = StandaloneGateway::start(home.path());
        gateway.block_on(async {
            let binding = WorkflowConnection {
                local: LocalHermes::of_this_computer(home.path().to_path_buf()),
                fallback: None,
                cache: Arc::default(),
            };
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let client = binding.client(&dir, &tx).await.unwrap().unwrap();
            let id = gateway.server_request("sudo").await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            let answers = gateway.answers_for(&id);
            assert!(
                answers.is_empty(),
                "the workflow link wrote an answer: {answers:?}"
            );
            drop(client);
            drop(binding);
            tokio::time::sleep(Duration::from_millis(200)).await;
            let answers = gateway.answers_for(&id);
            assert!(
                answers.is_empty(),
                "closing the workflow link wrote an answer: {answers:?}"
            );
        });
    }
}
