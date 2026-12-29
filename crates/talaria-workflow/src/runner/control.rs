use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
    time::{Duration, Instant},
};

use futures::{future::BoxFuture, poll};
use tokio::sync::Notify;

use crate::{
    engine::{AgentRequest, BudgetSnapshot},
    journal::{
        AdmissionGate, GateDecision, GateReason, JournalError, JournalReader, RecordLine,
        Resolution, ResolvedLaunch, RunDir, SettledTurn, start_lock_held,
    },
    progress::{ControlOutcome, RunControl},
    swarm::added::Addition,
};

use super::{
    files::{self, OutcomeFile},
    runs::{self, Fold, GateState, RunStatus},
};

#[derive(Clone)]
pub struct PausingGate {
    inner: Arc<dyn AdmissionGate>,
    state: Arc<PauseState>,
    /// The run folder whose pause request this gate reads at every admission.
    run_dir: Option<Arc<Path>>,
}
struct PauseState {
    paused: AtomicBool,
    stopping: AtomicBool,
    changed: Notify,
    line: Mutex<Line>,
    /// A turn joined the queue, or left the line.
    moved: Notify,
}
/// The turns that wait for admission, by the order in which they asked. A pause sends every
/// turn out of the scheduler's queue, and each joins it again when the engine next looks at it.
#[derive(Default)]
struct Line {
    next: u64,
    waiting: BTreeSet<u64>,
    /// Those of them that are not in the scheduler's queue.
    outside: BTreeSet<u64>,
}
/// A turn's number in the line, given back when the turn is admitted or cancelled.
struct Ticket {
    state: Arc<PauseState>,
    number: u64,
}
impl Ticket {
    fn take(state: &Arc<PauseState>) -> Self {
        let mut line = state.line();
        let number = line.next;
        line.next += 1;
        line.waiting.insert(number);
        line.outside.insert(number);
        Self {
            state: state.clone(),
            number,
        }
    }
    fn has_earlier_outside(&self) -> bool {
        let line = self.state.line();
        line.outside.first().is_some_and(|n| *n < self.number)
    }
    /// The turn is in the scheduler's queue, until the next pause or resume.
    fn joined(&self) {
        self.state.line().outside.remove(&self.number);
        self.state.moved.notify_waiters();
    }
}
impl Drop for Ticket {
    fn drop(&mut self) {
        let mut line = self.state.line();
        line.waiting.remove(&self.number);
        line.outside.remove(&self.number);
        self.state.moved.notify_waiters();
    }
}
impl PauseState {
    fn line(&self) -> MutexGuard<'_, Line> {
        self.line.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
impl PausingGate {
    pub fn new(inner: impl AdmissionGate) -> Self {
        Self {
            inner: Arc::new(inner),
            state: Arc::new(PauseState {
                paused: AtomicBool::new(false),
                stopping: AtomicBool::new(false),
                changed: Notify::new(),
                line: Mutex::default(),
                moved: Notify::new(),
            }),
            run_dir: None,
        }
    }
    /// A gate that also holds a turn for as long as the run in `run_dir` has a pause request
    /// published, whether or not the runner has read that request yet.
    pub fn for_run(inner: impl AdmissionGate, run_dir: &Path) -> Self {
        Self {
            run_dir: Some(run_dir.into()),
            ..Self::new(inner)
        }
    }
    /// Whether no new turn may be admitted now. A published pause request counts from the
    /// moment its file is there. The runner reads its controls only every so often, and a
    /// pause that was reported to the person who asked has to hold the very next turn.
    fn holds(&self) -> bool {
        if self.is_paused() {
            return true;
        }
        let requested = self
            .run_dir
            .as_deref()
            .is_some_and(RunControl::pause_requested);
        if requested {
            // The turn now waits as for any pause. The runner's next look at its controls
            // wakes it when the request has gone.
            self.state.paused.store(true, Ordering::SeqCst);
        }
        requested
    }
    pub fn set_paused(&self, paused: bool) {
        let mut line = self.state.line();
        if self.state.paused.swap(paused, Ordering::SeqCst) != paused {
            line.outside = line.waiting.clone();
            self.state.changed.notify_waiters();
        }
    }
    pub fn is_paused(&self) -> bool {
        self.state.paused.load(Ordering::SeqCst)
    }
    /// The run is being stopped: no agent may be restarted from now on.
    pub fn set_stopping(&self) {
        self.state.stopping.store(true, Ordering::SeqCst);
    }
}
impl AdmissionGate for PausingGate {
    fn acquire(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        reason: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        if reason == GateReason::Reattach {
            return self.inner.acquire(request, launch, reason);
        }
        let gate = self.clone();
        let request = request.clone();
        let launch = launch.clone();
        let ticket = Ticket::take(&gate.state);
        Box::pin(async move {
            loop {
                let changed = gate.state.changed.notified();
                let moved = gate.state.moved.notified();
                tokio::pin!(changed, moved);
                changed.as_mut().enable();
                moved.as_mut().enable();
                if gate.holds() {
                    changed.await;
                    continue;
                }
                // The engine can be looking at its turns one by one when the run goes on, so a
                // later turn can get here first. It lets the earlier ones join before it.
                if ticket.has_earlier_outside() {
                    tokio::select! { () = changed => {}, () = moved => {} }
                    continue;
                }
                let admission = gate.inner.acquire(&request, &launch, reason);
                tokio::pin!(admission);
                let joining = poll!(&mut admission);
                ticket.joined();
                let decision = match joining {
                    Poll::Ready(decision) => decision,
                    Poll::Pending => tokio::select! {
                        biased;
                        () = changed => continue,
                        decision = &mut admission => decision,
                    },
                };
                if gate.holds() {
                    drop(decision);
                    continue;
                }
                return decision;
            }
        })
    }
    fn budget(&self) -> BudgetSnapshot {
        self.inner.budget()
    }
    fn spent(&self, tokens: u64) -> BoxFuture<'static, BudgetSnapshot> {
        self.inner.spent(tokens)
    }
    fn raise(&self, tokens: Option<u64>, usd: Option<f64>) {
        self.inner.raise(tokens, usd);
    }
    fn add_model(&self, addition: &Addition) {
        self.inner.add_model(addition);
    }
    fn limited_until_ms(&self, launch: &ResolvedLaunch) -> Option<i64> {
        self.inner.limited_until_ms(launch)
    }
    fn retry_after_failure(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        turn: &SettledTurn,
        attempt: u32,
    ) -> bool {
        self.inner
            .retry_after_failure(request, launch, turn, attempt)
    }
    fn authorise_restart(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        turn: &SettledTurn,
        attempt: u32,
        restart: u32,
        max: u32,
    ) -> bool {
        !self.state.stopping.load(Ordering::SeqCst)
            && self
                .inner
                .authorise_restart(request, launch, turn, attempt, restart, max)
    }
    fn count_untracked_usage(&self, id: &str, reading: crate::tokens::Reading) {
        self.inner.count_untracked_usage(id, reading);
    }
    fn run_stopping(&self) -> bool {
        self.state.stopping.load(Ordering::SeqCst)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlWrite {
    Written,
    AlreadyRequested,
}
pub fn write_control(
    dir: &Path,
    kind: &str,
    key: Option<&str>,
    at_ms: i64,
) -> io::Result<ControlWrite> {
    let dir = RunDir::open(dir).map_err(io::Error::other)?;
    let outcome = match (kind, key) {
        ("pause", None) => RunControl::request_pause(&dir, at_ms),
        ("stop", None) => RunControl::request_stop(&dir, at_ms),
        ("restart", Some(key)) => RunControl::request_restart(&dir, key, at_ms),
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid workflow control request",
            ));
        }
    }
    .map_err(io::Error::other)?;
    match outcome {
        ControlOutcome::Published => Ok(ControlWrite::Written),
        ControlOutcome::AlreadyRequested => Ok(ControlWrite::AlreadyRequested),
        ControlOutcome::Refused { reason } | ControlOutcome::Kept { reason } => {
            Err(io::Error::other(reason))
        }
        // A note is no request of this kind.
        ControlOutcome::Removed
        | ControlOutcome::Left { .. }
        | ControlOutcome::Offered(_)
        | ControlOutcome::Models(_)
        | ControlOutcome::ModelOffered(_) => {
            Err(io::Error::other("control request was unexpectedly removed"))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopExit {
    Stopped,
    AlreadyFinished { outcome: String },
    Unconfirmed,
    UnknownId,
}
pub fn request_stop(runs_dir: &Path, target: &str, timeout: Duration) -> StopExit {
    let dir = match runs::find_run(runs_dir, target) {
        Ok(dir) => dir,
        Err(_) => return StopExit::UnknownId,
    };
    let journal_path = dir.join("journal.jsonl");
    let (mut records, mut offset) = match JournalReader::read_from(&journal_path, 0) {
        Ok(read) => read,
        Err(_) => return StopExit::Unconfirmed,
    };
    if let Ok(fold) = Fold::records(&records)
        && let Some(outcome) = fold.terminal
    {
        return StopExit::AlreadyFinished { outcome };
    }
    let requested_at = files::now_ms();
    if write_control(&dir, "stop", None, requested_at).is_err() {
        return StopExit::Unconfirmed;
    }
    let requested_at = RunDir::open(&dir)
        .ok()
        .and_then(|d| RunControl::pending(&d).stop)
        .map_or(requested_at, |r| r.at_ms);
    let started = Instant::now();
    loop {
        match JournalReader::read_from(&journal_path, offset) {
            Ok((new, next)) => {
                records.extend(new);
                offset = next;
            }
            Err(_) => return StopExit::Unconfirmed,
        }
        let fold = match Fold::records(&records) {
            Ok(fold) => fold,
            Err(_) => return StopExit::Unconfirmed,
        };
        match fold.terminal.as_deref() {
            Some("completed" | "completed_with_failures" | "budget_exhausted" | "failed") => {
                return StopExit::AlreadyFinished {
                    outcome: fold.terminal.unwrap_or_default(),
                };
            }
            Some("aborted") => {
                if let Ok(outcome) = files::read_json::<OutcomeFile>(&dir.join("outcome.json"))
                    && outcome.v == 1
                    && outcome.outcome == "aborted"
                    && outcome.finished_at_ms >= requested_at
                {
                    match outcome.reason.as_deref() {
                        Some("stopped") if !dir.join("control/stop.json").exists() => {
                            return StopExit::Stopped;
                        }
                        Some("stopped-unconfirmed") => return StopExit::Unconfirmed,
                        Some("operator-abort") => {
                            return StopExit::AlreadyFinished {
                                outcome: "aborted".into(),
                            };
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        let remaining = timeout.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return StopExit::Unconfirmed;
        }
        std::thread::sleep(remaining.min(Duration::from_millis(250)));
    }
}

/// What a pause or unpause request left the admission gate of a live run as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateChange {
    pub run_id: String,
    pub gate: GateState,
    /// False when the gate was already as asked.
    pub changed: bool,
    /// The run's status when the request was made.
    pub status: RunStatus,
    /// The run's folder, as the request found it.
    pub run_dir: PathBuf,
}
/// Why a run's admission gate was not paused or opened. No pause request is left behind.
#[derive(Debug, thiserror::Error)]
pub enum GateError {
    #[error("{0}")]
    Target(#[from] runs::FindError),
    #[error("run {run_id} already finished ({}), so there is nothing to {verb}", .status.label())]
    Finished {
        run_id: String,
        status: RunStatus,
        verb: &'static str,
    },
    #[error(
        "no runner is working on run {run_id} (status {}), so there is nothing to {verb}; talaria workflow resume {run_id} starts one",
        .status.label()
    )]
    NotRunning {
        run_id: String,
        status: RunStatus,
        verb: &'static str,
    },
    #[error("{0}")]
    Io(#[from] io::Error),
}
/// Ask the runner of a live run to admit no new agent turn. Turns it has already admitted
/// finish. A run that is still starting counts as live: its runner reads the request when it
/// starts. Asking twice changes nothing.
pub fn request_pause(runs_dir: &Path, target: &str, at_ms: i64) -> Result<GateChange, GateError> {
    pause_with(runs_dir, target, at_ms, &mut || {})
}
/// [`request_pause`], running `published` once the request is written and before the check
/// that the run has not ended meanwhile.
fn pause_with(
    runs_dir: &Path,
    target: &str,
    at_ms: i64,
    published: &mut dyn FnMut(),
) -> Result<GateChange, GateError> {
    let (dir, run_id) = locate(runs_dir, target)?;
    let status = live_status(&dir, &run_id, "pause")?;
    let mut outcome = RunControl::request_pause_in(&dir, at_ms).map_err(control_error)?;
    if outcome == ControlOutcome::AlreadyRequested && !RunControl::pause_requested(&dir) {
        // A file is in the way that the runner does not read as a pause.
        RunControl::clear_pause_in(&dir).map_err(control_error)?;
        outcome = RunControl::request_pause_in(&dir, at_ms).map_err(control_error)?;
    }
    published();
    // A runner that ends its run records the end and then clears the requests it can see. A
    // request written after that would stay on a run nobody runs, so the run is looked at
    // once more and the request taken back when its runner has gone.
    if let Err(gone) = live_status(&dir, &run_id, "pause") {
        RunControl::clear_pause_in(&dir).map_err(control_error)?;
        return Err(gone);
    }
    Ok(GateChange {
        run_id,
        gate: GateState::Paused,
        changed: outcome == ControlOutcome::Published,
        status,
        run_dir: dir,
    })
}
/// Take a pause request back, so the runner admits waiting agent turns again. Asking twice
/// changes nothing. This is not `workflow resume`: it starts no runner and takes no lock.
pub fn request_unpause(runs_dir: &Path, target: &str) -> Result<GateChange, GateError> {
    let (dir, run_id) = locate(runs_dir, target)?;
    // Taking a request away is safe whatever state the run is in, and a run that cannot use
    // one keeps none.
    let removed = RunControl::clear_pause_in(&dir).map_err(control_error)?;
    let status = live_status(&dir, &run_id, "unpause")?;
    Ok(GateChange {
        run_id,
        gate: GateState::Open,
        changed: removed,
        status,
        run_dir: dir,
    })
}
fn locate(runs_dir: &Path, target: &str) -> Result<(std::path::PathBuf, String), GateError> {
    let dir = runs::find_run(runs_dir, target)?;
    let run_id = dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok((dir, run_id))
}
fn control_error(error: crate::progress::ControlError) -> GateError {
    match error {
        crate::progress::ControlError::Io(e) => GateError::Io(e),
        other => GateError::Io(io::Error::other(other.to_string())),
    }
}
/// The status of a run whose runner can act on a request: one a runner holds or is starting,
/// and that has no recorded end. A run that is finished, or that no runner holds, keeps no
/// pause request, whoever left one.
fn live_status(dir: &Path, run_id: &str, verb: &'static str) -> Result<RunStatus, GateError> {
    let status = runs::summarize_run(dir).status;
    if status.is_finished() {
        RunControl::clear_pause_in(dir).map_err(control_error)?;
        return Err(GateError::Finished {
            run_id: run_id.into(),
            status,
            verb,
        });
    }
    if !runs::runner_alive(dir)? {
        clear_unowned(dir)?;
        return Err(GateError::NotRunning {
            run_id: run_id.into(),
            status,
            verb,
        });
    }
    Ok(status)
}
/// Remove the pause request a runner that has gone left on its run. The run's lock is held
/// while the request is removed, so no runner can take the run in that time and the request
/// removed cannot be one published for a runner that just started. When the lock cannot be
/// taken a runner has it: the request is then that runner's to read, and it stays.
fn clear_unowned(dir: &Path) -> Result<(), GateError> {
    let Ok(lock) = File::open(dir.join("run.lock")) else {
        // Without a lock file nothing keeps a starting runner out, so nothing is removed.
        return Ok(());
    };
    if lock.try_lock().is_err() {
        return Ok(());
    }
    let cleared = match start_lock_held(dir) {
        Ok(false) => RunControl::clear_pause_in(dir).map(|_| ()),
        // A runner is starting, or that cannot be told: its start clears what it finds.
        Ok(true) | Err(_) => Ok(()),
    };
    // Unlocked, not only closed: a lock outlives the closing of its file for as long as a
    // child process that was being started at that moment still has the file.
    let _ = lock.unlock();
    cleared.map_err(control_error)
}

#[derive(Debug, thiserror::Error)]
pub enum AnswerError {
    #[error("{0}")]
    Target(#[from] runs::FindError),
    #[error("already answered for {key} attempt {attempt} episode {episode}")]
    AlreadyAnswered {
        key: String,
        attempt: u32,
        episode: u32,
    },
    #[error("{0}")]
    Journal(#[from] JournalError),
    #[error(
        "use-reply answers only an agent that was stopped; {key} attempt {attempt} episode {episode} is not parked for that reason, so answer fail, rerun or abort"
    )]
    NotStopped {
        key: String,
        attempt: u32,
        episode: u32,
    },
    #[error(
        "accept answers only a swarm whose last check came to no answer or whose verifier did not see every criterion as met; {key} attempt {attempt} episode {episode} is not parked for that reason, so answer fail, rerun or abort"
    )]
    NothingToAccept {
        key: String,
        attempt: u32,
        episode: u32,
    },
}
pub fn answer_parked(
    runs_dir: &Path,
    target: &str,
    key: &str,
    attempt: u32,
    episode: u32,
    resolution: Resolution,
) -> Result<(), AnswerError> {
    let dir = RunDir::open(&runs::find_run(runs_dir, target)?)?;
    if resolution == Resolution::UseReply {
        let stopped = read_records(dir.path())?.iter().any(|line| {
            matches!(&line.record, crate::journal::Record::CallAttention {
                key: k, attempt: a, episode: e, cause: crate::journal::AttentionCause::Stopped, ..
            } if k == key && *a == attempt && *e == episode)
        });
        if !stopped {
            return Err(AnswerError::NotStopped {
                key: key.into(),
                attempt,
                episode,
            });
        }
    }
    if resolution == Resolution::Accept {
        let has_no_answer = read_records(dir.path())?.iter().any(|line| {
            matches!(&line.record, crate::journal::Record::HostStarted {
                key: k, episode: e, cause: crate::journal::AttentionCause::NoAnswer | crate::journal::AttentionCause::NotMet, ..
            } if k == key && attempt == 0 && *e == episode)
        });
        if !has_no_answer {
            return Err(AnswerError::NothingToAccept {
                key: key.into(),
                attempt,
                episode,
            });
        }
    }
    match dir.request_resolution(key, attempt, episode, resolution) {
        Ok(()) => Ok(()),
        Err(JournalError::ResolutionPending { .. }) => Err(AnswerError::AlreadyAnswered {
            key: key.into(),
            attempt,
            episode,
        }),
        Err(e) => Err(e.into()),
    }
}

#[derive(Clone, Debug)]
pub(crate) struct StopTarget {
    pub key: String,
    pub attempt: u32,
    pub turn: u32,
    pub profile: String,
    pub session_id: String,
    pub admission_id: String,
    pub status: String,
}
pub(crate) fn stop_targets(records: &[RecordLine]) -> Result<Vec<StopTarget>, serde_json::Error> {
    let mut profiles = BTreeMap::new();
    let mut sessions = BTreeMap::new();
    let mut targets = Vec::<StopTarget>::new();
    for line in records {
        let r = serde_json::to_value(&line.record)?;
        let key = r["key"].as_str().unwrap_or_default().to_owned();
        let attempt = r["attempt"].as_u64().unwrap_or_default();
        match r["t"].as_str() {
            Some("call_intent") => {
                profiles.insert(
                    (key, attempt),
                    r["launch"]["profile"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                );
            }
            Some("session_bound") => {
                sessions.insert(
                    (key, attempt),
                    r["session_id"].as_str().unwrap_or_default().to_owned(),
                );
            }
            Some("turn_admitted") => {
                let identity = (key, attempt);
                let turn = r["turn"].as_u64().unwrap_or_default() as u32;
                if let (Some(profile), Some(session_id)) =
                    (profiles.get(&identity), sessions.get(&identity))
                {
                    let target = StopTarget {
                        key: identity.0.clone(),
                        attempt: identity.1 as u32,
                        turn,
                        profile: profile.clone(),
                        session_id: session_id.clone(),
                        admission_id: r["admission_id"].as_str().unwrap_or_default().to_owned(),
                        status: r["status"].as_str().unwrap_or_default().to_owned(),
                    };
                    if let Some(slot) = targets
                        .iter_mut()
                        .find(|t| t.session_id == *session_id && t.profile == *profile)
                    {
                        *slot = target;
                    } else {
                        targets.push(target);
                    }
                }
            }
            Some("turn_settled") => {
                let id = r["admission_id"].as_str().unwrap_or_default();
                for target in &mut targets {
                    if target.admission_id == id {
                        target.status = "terminal".into();
                    }
                }
            }
            _ => {}
        }
    }
    targets.retain(|t| matches!(t.status.as_str(), "started" | "queued"));
    Ok(targets)
}

pub(crate) fn restart_keys(dir: &RunDir) -> BTreeSet<String> {
    RunControl::pending(dir)
        .restarts
        .into_iter()
        .filter_map(|request| request.key)
        .collect()
}
pub(crate) fn read_records(dir: &Path) -> Result<Vec<RecordLine>, JournalError> {
    JournalReader::read_from(&dir.join("journal.jsonl"), 0).map(|(r, _)| r)
}
pub(crate) fn restart_needs_execution(
    records: &[RecordLine],
    keys: &BTreeSet<String>,
) -> Result<bool, String> {
    let mut latest = BTreeMap::new();
    for line in records {
        if let Some((key, _)) = line.record.identity() {
            let value = serde_json::to_value(&line.record).map_err(|e| e.to_string())?;
            latest.insert(key.to_owned(), value);
        }
    }
    let mut required = false;
    for key in keys {
        let Some(record) = latest.get(key) else {
            continue;
        };
        required |= record["t"] != "call_finished"
            || matches!(
                record["outcome"]["kind"].as_str(),
                Some("failed" | "stopped")
            );
    }
    Ok(required)
}
pub(crate) fn restart_targets(
    records: &[RecordLine],
    keys: &[String],
) -> Result<Vec<StopTarget>, String> {
    let mut latest = BTreeMap::new();
    for line in records {
        if let Some((key, _)) = line.record.identity() {
            latest.insert(key.to_owned(), line.record.kind());
        }
    }
    for key in keys {
        if latest.get(key) == Some(&"turn_intent") {
            return Err(format!(
                "restart for {key} needs admission recovery before it can be granted"
            ));
        }
    }
    stop_targets(records)
        .map(|targets| {
            targets
                .into_iter()
                .filter(|target| {
                    keys.contains(&target.key) && latest.get(&target.key) == Some(&"turn_admitted")
                })
                .collect()
        })
        .map_err(|e| e.to_string())
}
pub(crate) fn uncertain_calls(records: &[RecordLine]) -> Result<Vec<String>, serde_json::Error> {
    let mut latest = BTreeMap::new();
    let mut sessions = BTreeMap::new();
    for line in records {
        let Some((key, attempt)) = line.record.identity() else {
            continue;
        };
        let value = serde_json::to_value(&line.record)?;
        let kind = value["t"].as_str().unwrap_or_default().to_owned();
        if kind == "session_bound" {
            sessions.insert(
                (key.to_owned(), attempt),
                value["session_id"].as_str().unwrap_or_default().to_owned(),
            );
        }
        latest.insert(key.to_owned(), (attempt, kind));
    }
    Ok(latest
        .into_iter()
        .filter_map(|(key, (attempt, kind))| {
            matches!(
                kind.as_str(),
                "call_intent" | "session_bound" | "turn_intent"
            )
            .then(|| {
                sessions
                    .get(&(key.clone(), attempt))
                    .cloned()
                    .unwrap_or_else(|| format!("unbound call {key}"))
            })
        })
        .collect())
}

pub(crate) fn remove_stale_runner(dir: &Path) -> io::Result<()> {
    files::remove(&dir.join("runner.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::{CallOutcome, Record};

    #[test]
    fn a_restarted_stopped_call_needs_another_execution() {
        let finish = |key: &str, outcome| RecordLine {
            v: 1,
            seq: 1,
            at_ms: 0,
            record: Record::CallFinished {
                key: key.into(),
                attempt: 0,
                outcome,
                turns: 1,
            },
        };
        let records = [
            finish(
                "stopped",
                CallOutcome::Stopped {
                    reason: "token budget exhausted (spent 20 of 10)".into(),
                },
            ),
            finish("skipped", CallOutcome::Skipped),
        ];
        let keys = |key: &str| BTreeSet::from([key.to_owned()]);
        assert_eq!(
            restart_needs_execution(&records, &keys("stopped")),
            Ok(true)
        );
        assert_eq!(
            restart_needs_execution(&records, &keys("skipped")),
            Ok(false)
        );
    }

    #[test]
    fn a_run_that_is_stopping_authorises_no_restart_after_a_context_overflow() {
        use crate::{
            engine::{AgentRequest, CallId},
            journal::{AdmissionGate, NoGate, ResolvedLaunch, SettledTurn},
        };
        let request = AgentRequest {
            call_id: CallId {
                digest: "0".repeat(64),
                occurrence: 0,
            },
            label: "review".into(),
            phase: None,
            prompt: "p".into(),
            schema: None,
            report_file: None,
            swarm: None,
            tier: None,
            model: None,
            provider: None,
            effort: None,
            profile: None,
            toolsets: None,
            skills: None,
            isolation: None,
            start_from: None,
            max_turns: None,
            workflow_path: vec![],
        };
        let launch = ResolvedLaunch {
            profile: "fixture".into(),
            model: "m".into(),
            provider: None,
            effort: None,
            toolsets: vec![],
            skills: vec![],
            max_turns: None,
            isolation: None,
            start: None,
            cwd: None,
        };
        let turn = SettledTurn {
            turn: 0,
            outcome: "failed".into(),
            final_text: None,
            result_meta: serde_json::json!({"failure_reason":"context_overflow"}),
            usage: None,
        };
        let gate = PausingGate::new(NoGate);
        assert!(gate.authorise_restart(&request, &launch, &turn, 0, 1, 3));
        // An operator pause only holds a restart at the gate; a stop ends it.
        gate.set_paused(true);
        assert!(gate.authorise_restart(&request, &launch, &turn, 0, 1, 3));
        gate.set_stopping();
        assert!(!gate.authorise_restart(&request, &launch, &turn, 0, 1, 3));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_published_pause_holds_the_next_turn_before_the_runner_has_read_it() {
        use crate::{
            engine::{AgentRequest, CallId},
            journal::{AdmissionGate, GateDecision, GateReason, NoGate, ResolvedLaunch},
        };
        let request = AgentRequest {
            call_id: CallId {
                digest: "0".repeat(64),
                occurrence: 0,
            },
            label: "review".into(),
            phase: None,
            prompt: "p".into(),
            schema: None,
            report_file: None,
            swarm: None,
            tier: None,
            model: None,
            provider: None,
            effort: None,
            profile: None,
            toolsets: None,
            skills: None,
            isolation: None,
            start_from: None,
            max_turns: None,
            workflow_path: vec![],
        };
        let launch = ResolvedLaunch {
            profile: "fixture".into(),
            model: "m".into(),
            provider: None,
            effort: None,
            toolsets: vec![],
            skills: vec![],
            max_turns: None,
            isolation: None,
            start: None,
            cwd: None,
        };
        let run = tempfile::tempdir().unwrap();
        let gate = PausingGate::for_run(NoGate, run.path());
        let admit = |gate: &PausingGate| gate.acquire(&request, &launch, GateReason::Fresh);
        let soon = Duration::from_millis(100);
        assert!(matches!(admit(&gate).await, GateDecision::Proceed(_)));

        // The request is published and the runner has not looked at its controls since: its
        // own flag still says open. The turn waits all the same.
        RunControl::request_pause_in(run.path(), 5).unwrap();
        assert!(!gate.is_paused());
        let mut waiting = admit(&gate);
        assert!(tokio::time::timeout(soon, &mut waiting).await.is_err());
        // The runner's next look agrees and changes nothing for the waiting turn.
        gate.set_paused(true);
        assert!(tokio::time::timeout(soon, &mut waiting).await.is_err());

        // The request goes, and the runner's next look lets the turn through, once.
        RunControl::clear_pause_in(run.path()).unwrap();
        gate.set_paused(false);
        let admitted = tokio::time::timeout(Duration::from_secs(10), waiting).await;
        assert!(matches!(admitted, Ok(GateDecision::Proceed(_))));

        // A turn that is rejoining work it already started is never held by a pause.
        RunControl::request_pause_in(run.path(), 6).unwrap();
        let rejoining = gate.acquire(&request, &launch, GateReason::Reattach).await;
        assert!(matches!(rejoining, GateDecision::Proceed(_)));

        // A gate that was given no run folder reads no file.
        let plain = PausingGate::new(NoGate);
        assert!(matches!(admit(&plain).await, GateDecision::Proceed(_)));
    }
}

#[cfg(test)]
mod gate_tests {
    use super::*;
    use crate::runner::runs::summarize_run;
    use serde_json::Value;
    use std::{
        fs::{self, File},
        path::PathBuf,
    };

    const RUN: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

    fn started() -> Value {
        serde_json::json!({"t":"run_started","run_id":RUN,"script_sha256":"b".repeat(64)})
    }
    fn intent() -> Value {
        serde_json::json!({"t":"call_intent","key":"a".repeat(32),"attempt":0,
            "call_id":{"digest":"1".repeat(64),"occurrence":0},"label":"review",
            "phase":null,"workflow_path":[],
            "launch":{"profile":"fixture","model":"model","toolsets":[],"skills":[]},
            "request_id":"wf:fixture:k"})
    }
    fn attention() -> Value {
        serde_json::json!({"t":"call_attention","key":"a".repeat(32),"attempt":0,"episode":0,
            "cause":"unknown","turn":0,"admission_id":"admission-0","execution_generation":1,
            "detail":"receipt unknown"})
    }
    fn finished(outcome: &str) -> Value {
        serde_json::json!({"t":"run_finished","outcome":outcome,
            "summary":{"completed":0,"failed":0,"skipped":0,"parked":0,"unfinished":0}})
    }
    fn journal(records: &[Value]) -> String {
        let mut text = String::new();
        for (index, record) in records.iter().enumerate() {
            let mut line = record.clone();
            line["v"] = 1.into();
            line["seq"] = (index + 1).into();
            line["at_ms"] = index.into();
            text.push_str(&format!("{line}\n"));
        }
        text
    }

    /// A runs directory holding one run folder whose journal holds `records`.
    fn runs_with(records: &[Value]) -> (tempfile::TempDir, PathBuf) {
        let runs = tempfile::tempdir().unwrap();
        let run = runs.path().join(RUN);
        fs::create_dir(&run).unwrap();
        fs::write(run.join("run.lock"), "").unwrap();
        fs::write(
            run.join("manifest.json"),
            serde_json::json!({"v":1,"run_id":RUN,"created_at_ms":1000,
                "workflow":{"name":"fixture","script_sha256":"b".repeat(64)},"args":null,
                "started_at_ms":1000,"seed":7,"profile":"fixture","on_unknown":"wait",
                "talaria_version":"0.7.0","hermes":{},"roster":{},"approval_policy":{}})
            .to_string(),
        )
        .unwrap();
        fs::write(run.join("journal.jsonl"), journal(records)).unwrap();
        (runs, run)
    }
    /// Hold the run's lock as its runner does.
    fn runner(run: &Path) -> File {
        let holder = File::options()
            .read(true)
            .write(true)
            .open(run.join("run.lock"))
            .unwrap();
        holder.try_lock().unwrap();
        holder
    }
    fn request(run: &Path) -> PathBuf {
        run.join("control/pause.json")
    }
    fn leave_request(run: &Path, bytes: &str) {
        fs::create_dir_all(run.join("control")).unwrap();
        fs::write(request(run), bytes).unwrap();
    }

    #[test]
    fn pausing_a_live_run_publishes_one_request_and_asking_again_changes_nothing() {
        let (runs, run) = runs_with(&[started(), intent()]);
        let _runner = runner(&run);
        assert_eq!(summarize_run(&run).gate, Some(GateState::Open));

        let first = request_pause(runs.path(), RUN, 5).unwrap();
        assert_eq!(
            first,
            GateChange {
                run_id: RUN.into(),
                gate: GateState::Paused,
                changed: true,
                status: RunStatus::Running,
                run_dir: run.canonicalize().unwrap(),
            }
        );
        let published = fs::read(request(&run)).unwrap();
        assert_eq!(published, br#"{"v":1,"kind":"pause","at_ms":5}"#);
        assert_eq!(summarize_run(&run).gate, Some(GateState::Paused));

        // The second request is the same request: the first one stays as it was written.
        let second = request_pause(runs.path(), RUN, 9).unwrap();
        assert_eq!(
            (second.gate, second.changed),
            (GateState::Paused, false),
            "{second:?}"
        );
        assert_eq!(fs::read(request(&run)).unwrap(), published);

        let opened = request_unpause(runs.path(), RUN).unwrap();
        assert_eq!(
            opened,
            GateChange {
                run_id: RUN.into(),
                gate: GateState::Open,
                changed: true,
                status: RunStatus::Running,
                run_dir: run.canonicalize().unwrap(),
            }
        );
        assert!(!request(&run).exists());
        assert_eq!(summarize_run(&run).gate, Some(GateState::Open));
        let again = request_unpause(runs.path(), RUN).unwrap();
        assert_eq!((again.gate, again.changed), (GateState::Open, false));
        assert!(!request(&run).exists());
    }

    #[test]
    fn the_gate_is_in_the_summary_as_json_and_absent_without_a_runner() {
        let (runs, run) = runs_with(&[started(), intent()]);
        // No runner: nothing admits turns, so there is no gate to report.
        let row = serde_json::to_value(summarize_run(&run)).unwrap();
        assert_eq!(row["status"], "interrupted");
        assert!(row["gate"].is_null(), "{row}");
        let _runner = runner(&run);
        let row = serde_json::to_value(summarize_run(&run)).unwrap();
        assert_eq!(
            (&row["status"], &row["gate"]),
            (&"running".into(), &"open".into())
        );
        request_pause(runs.path(), RUN, 5).unwrap();
        let row = serde_json::to_value(summarize_run(&run)).unwrap();
        assert_eq!(
            (&row["status"], &row["gate"]),
            (&"running".into(), &"paused".into())
        );
        // The same row is what a listing of the runs directory carries.
        let listed = runs::discover_runs(runs.path());
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].gate, Some(GateState::Paused));
    }

    #[test]
    fn a_parked_run_a_runner_still_holds_can_be_paused() {
        let (runs, run) = runs_with(&[started(), intent(), attention()]);
        let _runner = runner(&run);
        let change = request_pause(runs.path(), RUN, 5).unwrap();
        assert_eq!(change.status, RunStatus::Parked);
        assert_eq!(summarize_run(&run).gate, Some(GateState::Paused));
    }

    #[test]
    fn a_finished_run_is_refused_and_keeps_no_pause_request() {
        for (outcome, status) in [
            ("completed", RunStatus::Completed),
            ("completed_with_failures", RunStatus::CompletedWithFailures),
            ("budget_exhausted", RunStatus::BudgetExhausted),
            ("failed", RunStatus::Failed),
            ("aborted", RunStatus::Aborted),
        ] {
            let (runs, run) = runs_with(&[started(), finished(outcome)]);
            let refused = request_pause(runs.path(), RUN, 5).unwrap_err();
            assert!(
                matches!(&refused, GateError::Finished { status: s, verb: "pause", .. } if *s == status),
                "{outcome}: {refused:?}"
            );
            let said = refused.to_string();
            assert!(
                said.contains(&format!("run {RUN} already finished ({})", status.label())),
                "{said}"
            );
            assert!(said.contains("nothing to pause"), "{said}");
            assert!(!request(&run).exists(), "{outcome}");

            // A request somebody left on a finished run goes, whichever verb finds it.
            for unpause in [false, true] {
                leave_request(&run, r#"{"v":1,"kind":"pause","at_ms":1}"#);
                let refused = if unpause {
                    request_unpause(runs.path(), RUN).unwrap_err()
                } else {
                    request_pause(runs.path(), RUN, 5).unwrap_err()
                };
                assert!(
                    matches!(refused, GateError::Finished { .. }),
                    "{outcome}: {refused:?}"
                );
                assert!(!request(&run).exists(), "{outcome} unpause={unpause}");
            }
            assert_eq!(summarize_run(&run).gate, None, "{outcome}");

            // A runner that is still closing a finished run does not make it pausable.
            let closing = runner(&run);
            assert!(matches!(
                request_pause(runs.path(), RUN, 5).unwrap_err(),
                GateError::Finished { .. }
            ));
            assert!(!request(&run).exists(), "{outcome}");
            assert_eq!(summarize_run(&run).gate, None, "{outcome}");
            drop(closing);
        }
    }

    #[test]
    fn a_run_no_runner_holds_is_refused_and_keeps_no_pause_request() {
        let (runs, run) = runs_with(&[started(), intent()]);
        let refused = request_pause(runs.path(), RUN, 5).unwrap_err();
        assert!(
            matches!(
                &refused,
                GateError::NotRunning {
                    status: RunStatus::Interrupted,
                    verb: "pause",
                    ..
                }
            ),
            "{refused:?}"
        );
        let said = refused.to_string();
        assert!(said.contains("no runner is working on run"), "{said}");
        assert!(said.contains("interrupted"), "{said}");
        assert!(
            said.contains(&format!("talaria workflow resume {RUN}")),
            "{said}"
        );
        assert!(!run.join("control").exists(), "nothing was written");

        // A request a dead runner left behind is removed by either verb, which still says
        // that no runner is there to pause or to open anything.
        for verb in ["pause", "unpause"] {
            leave_request(&run, r#"{"v":1,"kind":"pause","at_ms":1}"#);
            assert_eq!(summarize_run(&run).gate, None);
            let refused = if verb == "pause" {
                request_pause(runs.path(), RUN, 5).unwrap_err()
            } else {
                request_unpause(runs.path(), RUN).unwrap_err()
            };
            assert!(
                matches!(&refused, GateError::NotRunning { verb: v, .. } if *v == verb),
                "{verb}: {refused:?}"
            );
            assert!(!request(&run).exists(), "{verb}");
        }
        // The run's lock is free again afterwards, so a runner can take the run.
        let _runner = runner(&run);
    }

    #[test]
    fn a_request_on_a_run_a_runner_has_just_taken_is_not_removed_as_left_behind() {
        let (_runs, run) = runs_with(&[started(), intent()]);
        leave_request(&run, r#"{"v":1,"kind":"pause","at_ms":1}"#);
        // The refusal was decided while no runner held the run. One has taken it since, so the
        // request is that runner's to read.
        let taken = runner(&run);
        clear_unowned(&run).unwrap();
        assert!(request(&run).exists());
        taken.unlock().unwrap();
        clear_unowned(&run).unwrap();
        assert!(!request(&run).exists());

        // Without a lock file nothing keeps a starting runner out, so nothing is removed.
        leave_request(&run, r#"{"v":1,"kind":"pause","at_ms":1}"#);
        fs::remove_file(run.join("run.lock")).unwrap();
        clear_unowned(&run).unwrap();
        assert!(request(&run).exists());
    }

    /// A folder outside the run holding a file named like a pause request.
    #[cfg(unix)]
    fn outside() -> (tempfile::TempDir, PathBuf) {
        let elsewhere = tempfile::tempdir().unwrap();
        let file = elsewhere.path().join("pause.json");
        fs::write(&file, "somebody else's file").unwrap();
        (elsewhere, file)
    }

    #[cfg(unix)]
    #[test]
    fn a_control_folder_that_is_a_link_is_never_written_through_or_cleared() {
        use std::os::unix::fs::symlink;
        // A finished run, a run nobody runs and a live run: each path that removes a request.
        for (records, live) in [
            (vec![started(), finished("completed")], false),
            (vec![started(), intent()], false),
            (vec![started(), intent()], true),
        ] {
            let (runs, run) = runs_with(&records);
            let (elsewhere, file) = outside();
            symlink(elsewhere.path(), run.join("control")).unwrap();
            let _runner = live.then(|| runner(&run));
            for verb in ["pause", "unpause"] {
                let refused = if verb == "pause" {
                    request_pause(runs.path(), RUN, 5).unwrap_err()
                } else {
                    request_unpause(runs.path(), RUN).unwrap_err()
                };
                let said = refused.to_string();
                assert!(
                    matches!(refused, GateError::Io(_)) && said.contains("control"),
                    "{verb} live={live}: {said}"
                );
                assert!(said.contains("is a link"), "{said}");
                assert_eq!(
                    fs::read_to_string(&file).unwrap(),
                    "somebody else's file",
                    "{verb} live={live}"
                );
                let names: Vec<_> = fs::read_dir(elsewhere.path())
                    .unwrap()
                    .map(|entry| entry.unwrap().file_name())
                    .collect();
                assert_eq!(names, ["pause.json"], "{verb} live={live}");
            }
            // What the link points at is not read as the run's request either.
            fs::write(&file, r#"{"v":1,"kind":"pause","at_ms":1}"#).unwrap();
            assert!(!RunControl::pause_requested(&run));
            assert_eq!(
                summarize_run(&run).gate,
                live.then_some(GateState::Unknown),
                "live={live}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_pause_request_that_is_a_link_is_left_alone_with_what_it_points_at() {
        use std::os::unix::fs::symlink;
        let (runs, run) = runs_with(&[started(), intent()]);
        let (_elsewhere, file) = outside();
        fs::write(&file, r#"{"v":1,"kind":"pause","at_ms":1}"#).unwrap();
        fs::create_dir(run.join("control")).unwrap();
        symlink(&file, request(&run)).unwrap();
        let _runner = runner(&run);
        // The link is not followed to a request, so the gate is not known to be paused.
        assert_eq!(summarize_run(&run).gate, Some(GateState::Unknown));
        for verb in ["pause", "unpause"] {
            let refused = if verb == "pause" {
                request_pause(runs.path(), RUN, 5).unwrap_err()
            } else {
                request_unpause(runs.path(), RUN).unwrap_err()
            };
            assert!(
                refused.to_string().contains("pause.json is a link"),
                "{refused}"
            );
            assert!(request(&run).is_symlink(), "{verb}");
            assert_eq!(
                fs::read_to_string(&file).unwrap(),
                r#"{"v":1,"kind":"pause","at_ms":1}"#,
                "{verb}"
            );
        }
    }

    #[test]
    fn a_pause_request_that_cannot_be_read_leaves_the_gate_unknown() {
        let (_runs, run) = runs_with(&[started(), intent()]);
        let _runner = runner(&run);
        // A folder where the request file belongs.
        fs::create_dir_all(request(&run)).unwrap();
        let row = serde_json::to_value(summarize_run(&run)).unwrap();
        assert_eq!(row["gate"], "unknown", "{row}");
        let pending = RunControl::pending_in(&run);
        assert_eq!(pending.pause, None);
        assert_eq!(pending.warnings, ["pause.json: not a regular file"]);

        // A file far larger than a request is not read through.
        fs::remove_dir(request(&run)).unwrap();
        fs::write(request(&run), vec![b' '; 100_000]).unwrap();
        assert_eq!(summarize_run(&run).gate, Some(GateState::Unknown));
        assert_eq!(
            RunControl::pending_in(&run).warnings,
            ["pause.json: larger than a control request"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_named_pipe_in_the_control_folder_holds_up_neither_a_listing_nor_the_runner() {
        let (runs, run) = runs_with(&[started(), intent()]);
        let _runner = runner(&run);
        fs::create_dir(run.join("control")).unwrap();
        for name in ["pause.json", "restart-note.json"] {
            let made = std::process::Command::new("mkfifo")
                .arg(run.join("control").join(name))
                .status()
                .unwrap();
            assert!(made.success());
        }
        // Opening a pipe for reading waits for a writer. Nothing here does.
        assert_eq!(summarize_run(&run).gate, Some(GateState::Unknown));
        assert_eq!(runs::discover_runs(runs.path()).len(), 1);
        let pending = RunControl::pending_in(&run);
        assert_eq!(pending.pause, None);
        assert_eq!(
            pending.warnings,
            ["pause.json: not a regular file", "not a regular file"]
        );
        // A pause replaces the pipe with a request the runner reads.
        assert!(request_pause(runs.path(), RUN, 5).unwrap().changed);
        assert_eq!(summarize_run(&run).gate, Some(GateState::Paused));
    }

    #[test]
    fn an_unknown_run_is_refused_and_nothing_is_created() {
        let (runs, _run) = runs_with(&[started(), intent()]);
        for refused in [
            request_pause(runs.path(), "01ARZ3NDEKTSV4RRFFQ69G5F00", 5).unwrap_err(),
            request_unpause(runs.path(), "01ARZ3NDEKTSV4RRFFQ69G5F00").unwrap_err(),
        ] {
            assert!(
                matches!(
                    refused,
                    GateError::Target(runs::FindError::UnknownId { .. })
                ),
                "{refused:?}"
            );
        }
        let names: Vec<_> = fs::read_dir(runs.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, [std::ffi::OsString::from(RUN)]);
    }

    #[test]
    fn a_file_the_runner_would_not_honour_is_replaced_by_a_real_request() {
        let (runs, run) = runs_with(&[started(), intent()]);
        let _runner = runner(&run);
        leave_request(&run, "not a request");
        // The runner reports such a file and does not pause for it.
        assert_eq!(summarize_run(&run).gate, Some(GateState::Open));
        let change = request_pause(runs.path(), RUN, 5).unwrap();
        assert!(change.changed, "{change:?}");
        assert_eq!(
            fs::read(request(&run)).unwrap(),
            br#"{"v":1,"kind":"pause","at_ms":5}"#
        );
        assert_eq!(summarize_run(&run).gate, Some(GateState::Paused));
    }

    #[test]
    fn a_run_that_ends_while_its_pause_is_written_keeps_no_request() {
        let (runs, run) = runs_with(&[started(), intent()]);
        let runner = runner(&run);
        let mut runner = Some(runner);
        // The runner ends the run after the request is published: it appends the finish and
        // clears the requests it can see, which may be just before this one lands.
        let refused = pause_with(runs.path(), RUN, 5, &mut || {
            fs::write(
                run.join("journal.jsonl"),
                journal(&[started(), intent(), finished("completed")]),
            )
            .unwrap();
            drop(runner.take());
        })
        .unwrap_err();
        assert!(
            matches!(
                &refused,
                GateError::Finished {
                    status: RunStatus::Completed,
                    ..
                }
            ),
            "{refused:?}"
        );
        assert!(!request(&run).exists());
    }

    #[test]
    fn a_run_whose_runner_dies_while_its_pause_is_written_keeps_no_request() {
        let (runs, run) = runs_with(&[started(), intent()]);
        let mut runner = Some(runner(&run));
        let refused = pause_with(runs.path(), RUN, 5, &mut || {
            // Unlocked, not only closed: a closed file's lock can outlive it for a moment
            // while another test is starting a child process.
            runner.take().unwrap().unlock().unwrap();
        })
        .unwrap_err();
        assert!(
            matches!(
                &refused,
                GateError::NotRunning {
                    status: RunStatus::Interrupted,
                    verb: "pause",
                    ..
                }
            ),
            "{refused:?}"
        );
        assert!(!request(&run).exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_run_that_is_still_starting_counts_as_live() {
        use crate::journal::{BuildStamp, NewManifest, OnUnknown};
        let runs = tempfile::tempdir().unwrap();
        let (dir, lock) = RunDir::create_starting(
            runs.path(),
            NewManifest {
                workflow_name: "fixture".into(),
                args: None,
                started_at_ms: 1,
                seed: 7,
                profile: "fixture".into(),
                on_unknown: OnUnknown::Wait,
                talaria_version: "0.9.6".into(),
                build: BuildStamp::default(),
                hermes: serde_json::json!({}),
                roster: serde_json::json!({}),
                approval_policy: serde_json::json!({}),
            },
            "return 1;",
        )
        .unwrap();
        let id = dir.run_id().as_str().to_owned();
        let row = summarize_run(dir.path());
        assert_eq!(
            (row.status, row.gate),
            (RunStatus::Starting, Some(GateState::Open))
        );

        let change = request_pause(runs.path(), &id, 5).unwrap();
        assert_eq!(
            (change.status, change.gate, change.changed),
            (RunStatus::Starting, GateState::Paused, true)
        );
        let row = summarize_run(dir.path());
        assert_eq!(
            (row.status, row.gate),
            (RunStatus::Starting, Some(GateState::Paused))
        );
        // The runner reads the same request when it starts.
        assert!(RunControl::pending(&dir).pause.is_some());

        let change = request_unpause(runs.path(), &id).unwrap();
        assert_eq!(
            (change.status, change.gate, change.changed),
            (RunStatus::Starting, GateState::Open, true)
        );
        // A launcher that dies before its runner opens the journal leaves no live run.
        drop(lock);
        let refused = request_pause(runs.path(), &id, 6).unwrap_err();
        assert!(
            matches!(refused, GateError::NotRunning { .. }),
            "{refused:?}"
        );
        assert!(!dir.path().join("control/pause.json").exists());
    }
}

#[cfg(test)]
mod resume_order_tests {
    use super::*;
    use crate::{engine::CallId, journal::GateDecision};

    /// A queue that a turn joins at its first poll, as in the scheduler, and leaves when dropped.
    #[derive(Clone, Default)]
    struct Queue(Arc<Mutex<Vec<String>>>);

    struct Joined(Queue, String);
    impl Drop for Joined {
        fn drop(&mut self) {
            self.0.0.lock().unwrap().retain(|label| *label != self.1);
        }
    }

    impl Queue {
        fn labels(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
    }

    impl AdmissionGate for Queue {
        fn acquire(
            &self,
            request: &AgentRequest,
            _: &ResolvedLaunch,
            _: GateReason,
        ) -> BoxFuture<'static, GateDecision> {
            let (queue, label) = (self.clone(), request.label.clone());
            Box::pin(async move {
                queue.0.lock().unwrap().push(label.clone());
                let _joined = Joined(queue, label);
                std::future::pending().await
            })
        }
        fn budget(&self) -> BudgetSnapshot {
            BudgetSnapshot::default()
        }
    }

    fn turn(gate: &PausingGate, label: &str) -> BoxFuture<'static, GateDecision> {
        let request = AgentRequest {
            call_id: CallId {
                digest: label.into(),
                occurrence: 0,
            },
            label: label.into(),
            phase: None,
            prompt: "p".into(),
            schema: None,
            report_file: None,
            swarm: None,
            tier: None,
            model: None,
            provider: None,
            effort: None,
            profile: None,
            toolsets: None,
            skills: None,
            isolation: None,
            start_from: None,
            max_turns: None,
            workflow_path: vec![],
        };
        let launch = ResolvedLaunch {
            profile: "fixture".into(),
            model: "m".into(),
            provider: None,
            effort: None,
            toolsets: vec![],
            skills: vec![],
            max_turns: None,
            isolation: None,
            start: None,
            cwd: None,
        };
        gate.acquire(&request, &launch, GateReason::Fresh)
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_resume_between_two_looks_keeps_the_order() {
        let queue = Queue::default();
        let gate = PausingGate::new(queue.clone());
        gate.set_paused(true);
        let (mut first, mut second) = (turn(&gate, "first"), turn(&gate, "second"));
        assert!(poll!(&mut first).is_pending());
        assert!(poll!(&mut second).is_pending());
        assert!(queue.labels().is_empty(), "a paused run admits nobody");

        // The run goes on just after the engine has looked at the first turn.
        assert!(poll!(&mut first).is_pending());
        gate.set_paused(false);
        assert!(poll!(&mut second).is_pending());
        assert!(poll!(&mut first).is_pending());
        assert!(poll!(&mut second).is_pending());
        assert_eq!(queue.labels(), ["first", "second"]);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_short_pause_keeps_the_order_of_the_queue() {
        let queue = Queue::default();
        let gate = PausingGate::new(queue.clone());
        let (mut first, mut second) = (turn(&gate, "first"), turn(&gate, "second"));
        assert!(poll!(&mut first).is_pending());
        assert!(poll!(&mut second).is_pending());
        assert_eq!(queue.labels(), ["first", "second"]);

        // Paused and resumed before the engine looks again, and it looks at the second one first.
        gate.set_paused(true);
        gate.set_paused(false);
        assert!(poll!(&mut second).is_pending());
        assert!(poll!(&mut first).is_pending());
        assert!(poll!(&mut second).is_pending());
        assert_eq!(queue.labels(), ["first", "second"]);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_cancelled_turn_holds_nobody_up_after_a_resume() {
        let queue = Queue::default();
        let gate = PausingGate::new(queue.clone());
        gate.set_paused(true);
        let (mut first, mut second) = (turn(&gate, "first"), turn(&gate, "second"));
        assert!(poll!(&mut first).is_pending());
        assert!(poll!(&mut second).is_pending());
        gate.set_paused(false);
        let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let waker = futures::task::waker(Arc::new(Count(woken.clone())));
        let mut cx = std::task::Context::from_waker(&waker);
        assert!(second.as_mut().poll(&mut cx).is_pending());
        let before = woken.load(Ordering::SeqCst);
        drop(first);
        assert!(
            woken.load(Ordering::SeqCst) > before || queue.labels() == ["second"],
            "the next turn is told that it can join"
        );
        assert!(second.as_mut().poll(&mut cx).is_pending());
        assert_eq!(queue.labels(), ["second"]);
    }

    struct Count(Arc<std::sync::atomic::AtomicUsize>);
    impl futures::task::ArcWake for Count {
        fn wake_by_ref(count: &Arc<Self>) {
            count.0.fetch_add(1, Ordering::SeqCst);
        }
    }
}
