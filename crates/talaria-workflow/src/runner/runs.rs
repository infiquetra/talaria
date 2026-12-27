use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

use serde::Serialize;
use serde_json::Value;

use crate::{
    engine::WorkJoin,
    journal::{
        JournalError, JournalReader, Manifest, OpenQuestion, RecordLine, START_LOCK,
        start_lock_held,
    },
    tokens::{CacheTracker, recover_stored_cache},
};

pub fn configuration_dir() -> PathBuf {
    env::var_os("TALARIA_CONFIG_DIR")
        .filter(|p| !p.to_string_lossy().trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            env::var_os("HOME")
                .or_else(|| env::var_os("USERPROFILE"))
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(".talaria")
        })
}
pub fn runs_dir(explicit: Option<&Path>) -> PathBuf {
    explicit
        .filter(|p| !p.as_os_str().to_string_lossy().trim().is_empty())
        .map(Path::to_owned)
        .or_else(|| {
            env::var_os("TALARIA_RUNS_DIR")
                .filter(|p| !p.to_string_lossy().trim().is_empty())
                .map(PathBuf::from)
        })
        .unwrap_or_else(|| configuration_dir().join("runs"))
}
/// ` --runs-dir <path>` for a command, when `runs_dir` is not the default runs folder, else nothing.
/// What cannot be shown has a stand-in there.
pub fn runs_dir_flag(runs_dir: Option<&Path>) -> String {
    let flag = exact_runs_dir_flag(runs_dir).replace('\n', "\\n");
    talaria_core::text::sanitize_with_options(
        &flag.replace('\r', "\\r"),
        talaria_core::text::SanitizeOptions::CLI,
        talaria_core::text::Replacement::Char('?'),
    )
    .into_owned()
}
/// [`runs_dir_flag`] with the path as it is, for a program.
pub(super) fn exact_runs_dir_flag(runs_dir: Option<&Path>) -> String {
    let Some(used) = runs_dir.and_then(|dir| std::path::absolute(dir).ok()) else {
        return String::new();
    };
    // The run's folder is reported in its resolved form, so compare resolved forms.
    let resolved = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let default = std::path::absolute(self::runs_dir(None));
    if default.is_ok_and(|default| resolved(&default) == resolved(&used)) {
        return String::new();
    }
    let text = used.to_string_lossy();
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "/._-+=:@%".contains(c);
    if text.chars().all(is_plain) {
        format!(" --runs-dir {text}")
    } else {
        format!(" --runs-dir '{}'", text.replace('\'', "'\\''"))
    }
}
pub fn workflows_dir(explicit: Option<&Path>) -> PathBuf {
    explicit
        .filter(|p| !p.as_os_str().to_string_lossy().trim().is_empty())
        .map(Path::to_owned)
        .unwrap_or_else(|| configuration_dir().join("workflows"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    /// The run folder exists and a live process is about to open its journal. Reported on Unix
    /// only; elsewhere a run goes straight to `Running`.
    Starting,
    Parked,
    Completed,
    /// The script returned, but at least one agent failed.
    CompletedWithFailures,
    /// The script returned, but the budget refused or stopped at least one agent.
    BudgetExhausted,
    Failed,
    Aborted,
    Interrupted,
    Unreadable,
}
impl RunStatus {
    /// Whether the run reached a recorded end. Running, starting, parked, interrupted and
    /// unreadable runs have not: their agents may still be working or may be resumed.
    pub fn is_finished(self) -> bool {
        matches!(
            self,
            Self::Completed
                | Self::CompletedWithFailures
                | Self::BudgetExhausted
                | Self::Failed
                | Self::Aborted
        )
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Starting => "starting",
            Self::Parked => "parked",
            Self::Completed => "completed",
            Self::CompletedWithFailures => "completed_with_failures",
            Self::BudgetExhausted => "budget_exhausted",
            Self::Failed => "failed",
            Self::Aborted => "aborted",
            Self::Interrupted => "interrupted",
            Self::Unreadable => "unreadable",
        }
    }
    /// Whether it works or waits for an answer.
    pub fn is_active(self) -> bool {
        matches!(self, Self::Running | Self::Starting | Self::Parked)
    }
    /// The status as a person reads it: the raw word with its underscores as spaces. JSON keeps
    /// [`Self::as_str`].
    pub fn label(self) -> String {
        self.as_str().replace('_', " ")
    }
}
/// Whether a run a runner holds lets new agent turns start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GateState {
    Open,
    /// A pause request is published: turns already admitted finish, and no new one starts.
    Paused,
    /// The pause request could not be read, so whether the runner holds new turns is not
    /// known.
    Unknown,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RunSummary {
    pub run_id: String,
    pub name: String,
    pub profile: String,
    pub started_at_ms: i64,
    pub status: RunStatus,
    /// The admission gate of a run a runner holds or is starting: paused while a pause request
    /// is published (`workflow pause`, or the progress view). `None` when no runner holds the
    /// run, because then nothing admits turns.
    pub gate: Option<GateState>,
    pub agents_finished: u32,
    pub agents_total_known: u32,
    pub parked: u32,
    /// Tokens the budget counts: everything except cache reads. A turn whose cache reads Hermes
    /// did not report is counted whole.
    pub tokens_spent: Option<u64>,
    /// Cache reads Hermes reported; not in `tokens_spent`. `None` when no turn reported tokens.
    pub cache_read_tokens: Option<u64>,
    /// Settled turns whose cache reads were not reported (every turn of a run journaled before
    /// cache reads were kept apart); their tokens are all in `tokens_spent`.
    pub cache_unknown_turns: u32,
    pub money_spent_usd: Option<f64>,
    pub run_dir: String,
    pub warning: Option<String>,
    /// What a running run does with the work of its agents, after the last one.
    #[serde(skip)]
    pub work_join: Option<WorkJoin>,
    /// What a finished run left for its reader to look at.
    #[serde(flatten)]
    pub attention: RunAttention,
}
impl RunSummary {
    /// What the run is at, in the words of a view.
    pub fn at(&self) -> String {
        match &self.work_join {
            Some(step) => step.describe(),
            None => self.status.as_str().into(),
        }
    }
}

/// What the gateway reported a run's calls cost, with actual and estimated amounts kept apart.
///
/// A settled turn carries its session's running amount and what the gateway calls it. A call
/// whose turns were all called actual adds its last amount to `actual_usd`; one whose turns
/// were all called estimated adds it to `estimated_usd`. A turn the gateway called included in
/// a plan adds nothing, so it changes neither.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RunCost {
    /// `None` when no call's cost was reported as actual.
    pub actual_usd: Option<f64>,
    /// `None` when no call's cost was reported as estimated.
    pub estimated_usd: Option<f64>,
    /// Calls with a settled turn whose cost is in neither amount: the gateway reported no
    /// amount for a turn, called every turn included in a plan, or called the one session's
    /// amount actual on one turn and estimated on another.
    pub unrecorded_calls: u32,
}

/// One run of a spend window: its listing row and its cost by kind.
#[derive(Clone, Debug, PartialEq)]
pub struct RunSpend {
    pub summary: RunSummary,
    pub cost: RunCost,
}

/// The runs of a spend window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpendWindow {
    /// The runs that started at or after the cutoff, newest first.
    pub runs: Vec<RunSpend>,
    /// Run folders changed since the cutoff whose manifest or journal could not be read, each
    /// with the reason as its warning. A folder whose manifest still says it started before
    /// the cutoff is left out. None of them is in `runs`.
    pub unreadable: Vec<RunSummary>,
}

/// The problems a finished run's reader should not miss, as counts. All zero (and no status)
/// for a run that has not finished.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RunAttention {
    pub failed_agents: u32,
    pub cut_short_agents: u32,
    /// Agent worktrees that still held uncommitted changes when the run ended.
    pub uncommitted_edits: u32,
    /// Distinct branches Talaria saved uncommitted agent work to.
    pub saved_branches: u32,
    /// Phases the script's `meta.phases` declares that never started.
    pub phases_not_started: u32,
    /// The titles of those phases, in the order the script declares them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub phases_not_started_names: Vec<String>,
    /// The `status` string at the top of the script's own result object, when it has one. It
    /// is the script's word, not Talaria's outcome.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script_status: Option<String>,
    /// Agents with a turn stopped by a Hermes guardrail in their current attempt.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guardrail_halts: Vec<GuardrailHalt>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recovered_reports: Vec<ReportLink>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GuardrailHalt {
    pub label: String,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReportLink {
    pub label: String,
    pub key: String,
    pub path: String,
}
impl RunAttention {
    /// Count what the run folder's `outcome.json` and journal say. A missing or unreadable
    /// outcome file gives no counts.
    pub(crate) fn read(path: &Path, records: &[RecordLine], latest_script: Option<&str>) -> Self {
        let Ok(outcome) = fs::read(path.join("outcome.json"))
            .map_err(|e| e.to_string())
            .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string()))
        else {
            return Self::default();
        };
        let list = |name: &str| outcome[name].as_array().cloned().unwrap_or_default();
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        // What an agent of a swarm only tried out is no work that somebody could miss.
        let mut leftovers = list("leftover_edits");
        leftovers.retain(|entry| entry["tried_out"] != true);
        let mut saved = BTreeSet::new();
        for entry in list("failed_agents")
            .iter()
            .chain(&list("cut_short_agents"))
            .chain(&leftovers)
        {
            if let Some(branch) = entry["saved_branch"].as_str() {
                saved.insert(branch.to_owned());
            }
        }
        let declared = latest_script
            .and_then(|sha| fs::read_to_string(path.join("scripts").join(format!("{sha}.js"))).ok())
            .and_then(|source| crate::engine::parse_script(&source).ok())
            .map(|parsed| parsed.meta.phases)
            .unwrap_or_default();
        let started: BTreeSet<&str> = records
            .iter()
            .filter_map(|line| match &line.record {
                // A nested workflow's phases are its own, even under the parent's titles.
                crate::journal::Record::Engine {
                    event:
                        Some(crate::engine::EngineEvent::Phase {
                            title,
                            workflow_path,
                        }),
                    ..
                } if workflow_path.is_empty() => Some(title.as_str()),
                _ => None,
            })
            .collect();
        let not_started: Vec<String> = declared
            .iter()
            .filter(|phase| !started.contains(phase.title.as_str()))
            .map(|phase| phase.title.clone())
            .collect();
        let agents = super::agents::agents(records);
        let recovered_reports = agents
            .iter()
            .filter_map(|agent| {
                let file = match &agent.outcome {
                    Some(crate::journal::CallOutcome::FailedWithReport { path, .. }) => {
                        path.clone()
                    }
                    Some(crate::journal::CallOutcome::Failed { .. }) => {
                        super::evidence::associated(path, agent.seq)
                            .ok()??
                            .report
                            .path
                    }
                    _ => return None,
                };
                Some(ReportLink {
                    label: agent.label.clone(),
                    key: agent.key.clone(),
                    path: file,
                })
            })
            .collect();
        Self {
            failed_agents: count(list("failed_agents").len()),
            cut_short_agents: count(list("cut_short_agents").len()),
            uncommitted_edits: count(
                leftovers
                    .iter()
                    .filter(|entry| entry["in_place"] != true)
                    .count(),
            ),
            saved_branches: count(saved.len()),
            phases_not_started: count(not_started.len()),
            phases_not_started_names: not_started,
            script_status: outcome["result"]["status"].as_str().map(str::to_owned),
            recovered_reports,
            guardrail_halts: agents
                .into_iter()
                .filter_map(|agent| {
                    agent.guardrail_halt.map(|warning| GuardrailHalt {
                        label: agent.label,
                        reason: warning
                            .split_once(": ")
                            .map_or(warning.as_str(), |(summary, _)| summary)
                            .into(),
                    })
                })
                .collect(),
        }
    }
}

/// The attention counts of one finished run folder, read from its outcome file and journal.
pub fn run_attention(path: &Path) -> RunAttention {
    let Ok((records, _)) = JournalReader::read_from(&path.join("journal.jsonl"), 0) else {
        return RunAttention::default();
    };
    let latest = Fold::records(&records)
        .ok()
        .and_then(|fold| fold.latest_script);
    RunAttention::read(path, &records, latest.as_deref())
}

#[derive(Debug, thiserror::Error)]
pub enum FindError {
    #[error("unknown run '{id}' (searched {searched})")]
    UnknownId { id: String, searched: PathBuf },
    #[error("'{path}' is not a run folder")]
    NotAFolder { path: PathBuf },
    #[error("{0}")]
    Io(#[from] io::Error),
}

pub(crate) fn is_run_folder(path: &Path) -> bool {
    // A start lock marks a run folder only where start locks are taken.
    path.is_dir()
        && (["manifest.json", "journal.jsonl", "run.lock"]
            .iter()
            .any(|name| path.join(name).exists())
            || (cfg!(unix) && path.join(START_LOCK).exists()))
}
pub fn find_run(runs_dir: &Path, id_or_path: &str) -> Result<PathBuf, FindError> {
    let target = Path::new(id_or_path);
    let is_path = target.is_absolute() || target.components().count() != 1 || target.exists();
    let candidate = if is_path {
        target.to_owned()
    } else {
        runs_dir.join(target)
    };
    if is_run_folder(&candidate) {
        return candidate.canonicalize().map_err(FindError::Io);
    }
    if is_path || candidate.exists() {
        Err(FindError::NotAFolder { path: candidate })
    } else {
        Err(FindError::UnknownId {
            id: id_or_path.into(),
            searched: runs_dir.into(),
        })
    }
}

/// Whether a runner holds the run lock now, or is starting and about to take it. A free or
/// missing lock means no runner. Read access is enough to test the lock, so a viewer that
/// cannot write the run folder still gets an answer.
pub fn runner_alive(dir: &Path) -> io::Result<bool> {
    if start_lock_held(dir)? {
        return Ok(true);
    }
    let file = match File::open(dir.join("run.lock")) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    match file.try_lock() {
        Ok(()) => {
            let _ = file.unlock();
            Ok(false)
        }
        Err(fs::TryLockError::WouldBlock) => Ok(true),
        Err(fs::TryLockError::Error(e)) => Err(e),
    }
}
pub(crate) enum LockProbe {
    Free(Option<File>),
    Held,
}
pub(crate) fn probe_lock(dir: &Path) -> io::Result<LockProbe> {
    let file = match OpenOptions::new()
        .read(true)
        .write(true)
        .open(dir.join("run.lock"))
    {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(LockProbe::Free(None)),
        Err(e) => return Err(e),
    };
    match file.try_lock() {
        Ok(()) => {
            let _ = file.unlock();
            Ok(LockProbe::Free(Some(file)))
        }
        Err(fs::TryLockError::WouldBlock) => Ok(LockProbe::Held),
        Err(fs::TryLockError::Error(e)) => Err(e),
    }
}

#[derive(Default)]
pub(crate) struct Fold {
    pub terminal: Option<String>,
    pub latest_script: Option<String>,
    pub work_join: Option<WorkJoin>,
    pub summary: Option<Value>,
    pub finished: u32,
    pub total: u32,
    pub parked: u32,
    pub tokens: Option<u64>,
    pub cache_read_tokens: u64,
    pub cache_unknown_turns: u32,
    pub money: Option<f64>,
    pub cost: RunCost,
}
/// What the settled turns of one call said about its cost.
#[derive(Default)]
struct CallCost {
    amount: f64,
    actual: bool,
    estimated: bool,
    unrecorded: bool,
}
impl Fold {
    pub fn records(records: &[RecordLine]) -> Result<Self, serde_json::Error> {
        let mut folded = Self::default();
        let mut keys = BTreeSet::new();
        let mut finished = BTreeSet::new();
        let mut parked = BTreeSet::new();
        let mut question = OpenQuestion::default();
        let mut money = BTreeMap::new();
        let mut costs: BTreeMap<(String, u64), CallCost> = BTreeMap::new();
        let mut unknown_money = false;
        let mut settled = false;
        let mut cache = CacheTracker::new();
        for line in records {
            question.apply(&line.record);
            let record = serde_json::to_value(&line.record)?;
            let kind = record["t"].as_str().unwrap_or_default();
            let key = record["key"].as_str().unwrap_or_default();
            if [
                "call_intent",
                "session_bound",
                "turn_intent",
                "turn_admitted",
                "turn_settled",
                "call_attention",
                "call_resolved",
                "call_finished",
            ]
            .contains(&kind)
            {
                keys.insert(key.to_owned());
            }
            match kind {
                "run_started" | "run_resumed" => {
                    folded.terminal = None;
                    folded.summary = None;
                    folded.work_join = None;
                    folded.latest_script = record["script_sha256"].as_str().map(str::to_owned);
                }
                "run_finished" => {
                    folded.terminal = record["outcome"].as_str().map(str::to_owned);
                    folded.summary = Some(record["summary"].clone());
                }
                "engine" if record["event"]["event"] == "work_join" => {
                    folded.work_join = serde_json::from_value(record["event"]["step"].clone()).ok();
                }
                "engine" if record["event"]["event"] == "swarm_checking" => {
                    let check = serde_json::from_value(record["event"].clone()).ok();
                    folded.work_join = check.map(|check| WorkJoin::of_swarm(check, line.at_ms));
                }
                "engine"
                    if WorkJoin::ends_with(
                        record["event"]["event"].as_str().unwrap_or_default(),
                    ) =>
                {
                    folded.work_join = None;
                }
                "call_attention" => {
                    parked.insert(key.to_owned());
                }
                // A use-reply answer leaves the call waiting for a reply someone has to give,
                // so it still waits for the operator until that reply settles its turn.
                "call_resolved" if record["resolution"] != "use_reply" => {
                    parked.remove(key);
                }
                "call_intent" => {
                    parked.remove(key);
                    finished.remove(key);
                }
                "call_finished" => {
                    parked.remove(key);
                    if record["retry"] != true {
                        finished.insert(key.to_owned());
                    }
                }
                "turn_settled" => {
                    parked.remove(key);
                    settled = true;
                    let usage = &record["usage"];
                    let attempt = record["attempt"].as_u64().unwrap_or_default();
                    if let Some(turn) = cache.settle((key.to_owned(), attempt), usage) {
                        folded.tokens = Some(
                            folded
                                .tokens
                                .unwrap_or_default()
                                .saturating_add(turn.tokens.counted),
                        );
                        folded.cache_read_tokens = folded
                            .cache_read_tokens
                            .saturating_add(turn.tokens.cache_read);
                        if !turn.cache_known {
                            folded.cache_unknown_turns =
                                folded.cache_unknown_turns.saturating_add(1);
                        }
                    }
                    let cost = &usage["session_cost"];
                    let amount = cost["estimated_cost_usd"]
                        .as_f64()
                        .filter(|n| n.is_finite() && *n >= 0.0);
                    if !matches!(
                        cost["cost_status"].as_str(),
                        Some("actual" | "estimated" | "included")
                    ) || amount.is_none()
                    {
                        unknown_money = true;
                    }
                    let call = costs.entry((key.to_owned(), attempt)).or_default();
                    match (cost["cost_status"].as_str(), amount) {
                        (Some("actual"), Some(amount)) => {
                            call.actual = true;
                            call.amount = amount;
                        }
                        (Some("estimated"), Some(amount)) => {
                            call.estimated = true;
                            call.amount = amount;
                        }
                        (Some("included"), Some(amount)) => call.amount = amount,
                        _ => call.unrecorded = true,
                    }
                    if let Some(amount) = amount {
                        money.insert(
                            (
                                key.to_owned(),
                                record["attempt"].as_u64().unwrap_or_default(),
                            ),
                            amount,
                        );
                    }
                }
                _ => {}
            }
        }
        folded.finished = u32::try_from(finished.len()).unwrap_or(u32::MAX);
        folded.total = keys.len().try_into().unwrap_or(u32::MAX);
        let waiting = parked.len() + usize::from(question.get().is_some());
        folded.parked = waiting.try_into().unwrap_or(u32::MAX);
        if settled && !unknown_money {
            let total: f64 = money.values().sum();
            if total.is_finite() {
                folded.money = Some(total);
            }
        }
        let add = |sum: Option<f64>, amount: f64| Some(sum.unwrap_or(0.0) + amount);
        for call in costs.values() {
            match (call.unrecorded, call.actual, call.estimated) {
                (false, true, false) => {
                    folded.cost.actual_usd = add(folded.cost.actual_usd, call.amount)
                }
                (false, false, true) => {
                    folded.cost.estimated_usd = add(folded.cost.estimated_usd, call.amount);
                }
                // No amount for a turn, a plan that covers every turn, or both kinds in the one
                // session's amount, which cannot be told apart again.
                _ => folded.cost.unrecorded_calls = folded.cost.unrecorded_calls.saturating_add(1),
            }
        }
        // A sum too large to hold is not an amount.
        folded.cost.actual_usd = folded.cost.actual_usd.filter(|sum| sum.is_finite());
        folded.cost.estimated_usd = folded.cost.estimated_usd.filter(|sum| sum.is_finite());
        Ok(folded)
    }
}

/// What the runner of the run in `path` reads its admission gate as. Only the pause request is
/// read, so nothing else in the control folder can hold a listing up.
fn gate_of(path: &Path) -> GateState {
    use crate::progress::{PauseFile, RunControl};
    match RunControl::pause_file(path) {
        PauseFile::Requested(_) => GateState::Paused,
        // The runner holds no turn for a file it does not read as a pause.
        PauseFile::Absent | PauseFile::Invalid(_) => GateState::Open,
        PauseFile::Unreadable(_) => GateState::Unknown,
    }
}
fn unreadable(path: &Path, id: &str, warning: String) -> RunSummary {
    RunSummary {
        run_id: id.into(),
        name: "(unreadable)".into(),
        profile: String::new(),
        started_at_ms: 0,
        status: RunStatus::Unreadable,
        gate: None,
        agents_finished: 0,
        agents_total_known: 0,
        parked: 0,
        tokens_spent: None,
        cache_read_tokens: None,
        cache_unknown_turns: 0,
        money_spent_usd: None,
        run_dir: path.to_string_lossy().into_owned(),
        warning: Some(warning),
        work_join: None,
        attention: RunAttention::default(),
    }
}
/// The row of a run whose start lock is held: a live process made the folder and has not
/// opened the journal yet. Nothing else in the folder is settled, so only the manifest is read,
/// and the run lock is not probed. Before the manifest exists the row carries the folder's
/// name and the time its run id was made.
fn starting(path: &Path, id: &str) -> RunSummary {
    let manifest = fs::read(path.join("manifest.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Manifest>(&bytes).ok())
        .filter(|manifest| manifest.v == 1);
    let mut row = unreadable(path, id, String::new());
    row.status = RunStatus::Starting;
    row.gate = Some(gate_of(path));
    row.warning = None;
    match manifest {
        Some(manifest) => {
            row.run_id = manifest.run_id.as_str().into();
            row.name = crate::builtins::canonical_name(&manifest.workflow.name).to_owned();
            row.profile = manifest.profile;
            row.started_at_ms = manifest.started_at_ms;
        }
        None => {
            row.name = "(starting)".into();
            row.started_at_ms = crate::journal::RunId::parse(id)
                .map(|id| id.created_at_ms())
                .unwrap_or_default();
        }
    }
    row
}
fn summarize(path: &Path, id: &str, read_local_cache: bool) -> RunSummary {
    summarize_into(path, id, read_local_cache, &mut RunCost::default())
}
/// The run's row, with its cost by kind written to `cost`. A run that cannot be read, or has
/// not started its journal, leaves `cost` as it was.
fn summarize_into(path: &Path, id: &str, read_local_cache: bool, cost: &mut RunCost) -> RunSummary {
    // A lock that cannot be tested is not taken for a held one: the checks below then say
    // what is wrong with the folder.
    if start_lock_held(path).unwrap_or(false) {
        return starting(path, id);
    }
    let bytes = match fs::read(path.join("manifest.json")) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return unreadable(path, id, "missing manifest.json".into());
        }
        Err(e) => return unreadable(path, id, format!("corrupt manifest.json: {e}")),
    };
    let manifest: Manifest = match serde_json::from_slice(&bytes) {
        Ok(manifest) => manifest,
        Err(e) => return unreadable(path, id, format!("corrupt manifest.json: {e}")),
    };
    if manifest.v != 1 {
        return unreadable(
            path,
            id,
            "corrupt manifest.json: unsupported manifest version".into(),
        );
    }
    let mut records = match JournalReader::read_from(&path.join("journal.jsonl"), 0) {
        Ok((records, _)) => records,
        Err(JournalError::Corrupt { line, reason }) => {
            return unreadable(
                path,
                id,
                format!("corrupt journal.jsonl at line {line}: {reason}"),
            );
        }
        Err(JournalError::Io(e)) if e.kind() == io::ErrorKind::NotFound => {
            return unreadable(path, id, "missing journal.jsonl".into());
        }
        Err(e) => return unreadable(path, id, format!("corrupt journal.jsonl at line 1: {e}")),
    };
    if read_local_cache {
        recover_stored_cache(&mut records);
    }
    let fold = match Fold::records(&records) {
        Ok(fold) => fold,
        Err(e) => return unreadable(path, id, format!("corrupt journal.jsonl at line 1: {e}")),
    };
    let running = match probe_lock(path) {
        Ok(LockProbe::Held) => true,
        Ok(LockProbe::Free(file)) => {
            drop(file);
            false
        }
        Err(e) => return unreadable(path, id, format!("lock probe failed: {e}")),
    };
    let may_hang =
        (fold.work_join.as_ref()).is_some_and(|step| step.may_hang(crate::journal::now_ms()));
    let status = match fold.terminal.as_deref() {
        Some("completed") => RunStatus::Completed,
        Some("completed_with_failures") => RunStatus::CompletedWithFailures,
        Some("budget_exhausted") => RunStatus::BudgetExhausted,
        Some("failed") => RunStatus::Failed,
        Some("aborted") => RunStatus::Aborted,
        _ if fold.parked > 0 => RunStatus::Parked,
        _ if running && may_hang => RunStatus::Parked,
        _ if running => RunStatus::Running,
        _ => RunStatus::Interrupted,
    };
    *cost = fold.cost;
    RunSummary {
        run_id: manifest.run_id.as_str().into(),
        name: crate::builtins::canonical_name(&manifest.workflow.name).to_owned(),
        profile: manifest.profile,
        started_at_ms: manifest.started_at_ms,
        status,
        gate: (running && fold.terminal.is_none()).then(|| gate_of(path)),
        agents_finished: fold.finished,
        agents_total_known: fold.total,
        parked: fold.parked + u32::from(running && may_hang),
        tokens_spent: fold.tokens,
        cache_read_tokens: fold.tokens.map(|_| fold.cache_read_tokens),
        cache_unknown_turns: fold.cache_unknown_turns,
        money_spent_usd: fold.money,
        run_dir: path.to_string_lossy().into_owned(),
        warning: None,
        work_join: fold
            .work_join
            .filter(|_| status == RunStatus::Running || (status == RunStatus::Parked && may_hang)),
        attention: if status.is_finished() {
            RunAttention::read(path, &records, fold.latest_script.as_deref())
        } else {
            RunAttention::default()
        },
    }
}
/// One run folder's summary, derived exactly as `workflow list` derives it.
pub fn summarize_run(path: &Path) -> RunSummary {
    let id = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    summarize(path, &id, true)
}
/// The run in `path` by its own folder alone: nothing Hermes keeps is read.
pub(crate) fn summarize_folder(path: &Path) -> RunSummary {
    summarize(path, "", false)
}
/// How the runs stand that were started from the charter with this revision.
pub fn charter_runs(runs_dir: &Path, revision: &str) -> Vec<RunStatus> {
    let entries = fs::read_dir(runs_dir).into_iter().flatten().flatten();
    let folders = entries.map(|entry| entry.path()).filter(|path| {
        let manifest = super::files::read_json::<Value>(&path.join("manifest.json"));
        manifest.is_ok_and(|it| it["approval_policy"]["charter"]["revision"] == revision)
    });
    folders.map(|path| summarize_folder(&path).status).collect()
}
pub fn discover_runs(runs_dir: &Path) -> Vec<RunSummary> {
    discover_runs_with_local_cache(runs_dir, true)
}
pub(crate) fn discover_runs_with_local_cache(
    runs_dir: &Path,
    read_local_cache: bool,
) -> Vec<RunSummary> {
    let entries = match fs::read_dir(runs_dir) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    let mut runs = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(id) = name.to_str() else { continue };
        let path = entry.path();
        if is_run_folder(&path) {
            runs.push(summarize(&path, id, read_local_cache));
        }
    }
    runs.sort_by(|a, b| {
        b.started_at_ms
            .cmp(&a.started_at_ms)
            .then_with(|| a.run_id.cmp(&b.run_id))
    });
    runs
}
/// The run folders last changed at or after `since_ms`, with their names. A folder last
/// changed well before the cutoff is left out without reading it.
fn changed_since(runs_dir: &Path, since_ms: i64) -> Vec<(PathBuf, String)> {
    let entries = match fs::read_dir(runs_dir) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    // A coarse file system clock may stamp a new folder slightly before the cutoff.
    let cutoff = since_ms.saturating_sub(5_000);
    let mut folders = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(id) = name.to_str() else { continue };
        let path = entry.path();
        let changed_ms = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|at| i64::try_from(at.as_millis()).unwrap_or(i64::MAX));
        if changed_ms.is_some_and(|ms| ms < cutoff) || !is_run_folder(&path) {
            continue;
        }
        folders.push((path, id.to_owned()));
    }
    folders
}
fn newest_first(a: &RunSummary, b: &RunSummary) -> std::cmp::Ordering {
    b.started_at_ms
        .cmp(&a.started_at_ms)
        .then_with(|| a.run_id.cmp(&b.run_id))
}
/// The runs that started at or after `since_ms`, newest first. A folder last changed well
/// before the cutoff is skipped without reading it, so a frequent check stays cheap.
pub fn discover_runs_since(runs_dir: &Path, since_ms: i64) -> Vec<RunSummary> {
    let mut runs: Vec<RunSummary> = changed_since(runs_dir, since_ms)
        .iter()
        // This path runs on a timer to detect starts and finishes.
        .map(|(path, id)| summarize(path, id, false))
        .filter(|summary| summary.started_at_ms >= since_ms)
        .collect();
    runs.sort_by(newest_first);
    runs
}
/// The runs that started at or after `since_ms` with what each cost, and the run folders of
/// the window that could not be read. [`discover_runs_since`] drops an unreadable folder,
/// because a folder that cannot be read has no start time; a sum over the window must say
/// that it is missing something instead.
pub fn discover_spend_since(runs_dir: &Path, since_ms: i64) -> SpendWindow {
    let mut window = SpendWindow::default();
    for (path, id) in changed_since(runs_dir, since_ms) {
        let mut cost = RunCost::default();
        let summary = summarize_into(&path, &id, false, &mut cost);
        if summary.status == RunStatus::Unreadable {
            // The manifest may still say when the run started, even when its journal is lost.
            let started = fs::read(path.join("manifest.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Manifest>(&bytes).ok())
                .filter(|manifest| manifest.v == 1)
                .map(|manifest| manifest.started_at_ms);
            if started.is_none_or(|ms| ms >= since_ms) {
                window.unreadable.push(summary);
            }
        } else if summary.started_at_ms >= since_ms {
            window.runs.push(RunSpend { summary, cost });
        }
    }
    window
        .runs
        .sort_by(|a, b| newest_first(&a.summary, &b.summary));
    window.unreadable.sort_by(|a, b| a.run_id.cmp(&b.run_id));
    window
}

#[cfg(test)]
mod attention_tests {
    use super::*;
    use crate::engine::EngineEvent;
    use crate::journal::Record;

    fn phase(title: &str) -> RecordLine {
        RecordLine {
            v: 1,
            seq: 1,
            at_ms: 0,
            record: Record::Engine {
                event: Some(EngineEvent::Phase {
                    title: title.into(),
                    workflow_path: vec![],
                }),
                event_ref: None,
            },
        }
    }

    #[test]
    fn a_nested_workflows_phase_does_not_start_the_parents_phase_of_the_same_title() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        fs::create_dir(dir.join("scripts")).unwrap();
        let source = "export const meta = {name: 'x', description: 'd', phases: [{title: 'Review'}, {title: 'Report'}]};\nreturn 1;";
        fs::write(dir.join("scripts").join("abc.js"), source).unwrap();
        fs::write(dir.join("outcome.json"), r#"{"outcome":"completed"}"#).unwrap();
        // The parent awaited a nested workflow whose own phase is called Review, then returned
        // before its own Review phase.
        let nested = RecordLine {
            v: 1,
            seq: 1,
            at_ms: 0,
            record: Record::Engine {
                event: Some(EngineEvent::Phase {
                    title: "Review".into(),
                    workflow_path: vec!["review-branch".into()],
                }),
                event_ref: None,
            },
        };
        let counts = RunAttention::read(dir, &[nested], Some("abc"));
        assert_eq!(
            counts.phases_not_started_names,
            ["Review".to_owned(), "Report".to_owned()]
        );
        assert_eq!(counts.phases_not_started, 2);
    }

    #[test]
    fn counts_come_from_the_outcome_file_and_the_declared_phases() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        fs::create_dir(dir.join("scripts")).unwrap();
        let source = "export const meta = {name: 'x', description: 'd', phases: [{title: 'Plan'}, {title: 'Build'}, {title: 'Check'}]};\nreturn 1;";
        fs::write(dir.join("scripts").join("abc.js"), source).unwrap();
        fs::write(
            dir.join("outcome.json"),
            serde_json::json!({
                "outcome": "completed",
                "failed_agents": [{"label": "a", "reason": "r", "saved_branch": "b1"}],
                "cut_short_agents": [{"label": "c", "reason": "r", "saved_branch": "b2"}],
                "leftover_edits": [
                    {"path": "/w/a", "changed_files": 1, "saved_branch": "b1"},
                    {"path": "/w/c", "changed_files": 2, "saved_branch": "b2"},
                    {"path": "/w/d", "changed_files": 1},
                    {"path": "/w/v", "changed_files": 1, "saved_branch": "b3", "tried_out": true},
                    {"path": "/project", "changed_files": 0, "in_place": true, "agents": ["e"]}
                ],
                "result": {"status": "partial", "items": []}
            })
            .to_string(),
        )
        .unwrap();
        let counts = RunAttention::read(dir, &[phase("Plan")], Some("abc"));
        assert_eq!(
            counts,
            RunAttention {
                failed_agents: 1,
                cut_short_agents: 1,
                uncommitted_edits: 3,
                saved_branches: 2,
                phases_not_started: 2,
                phases_not_started_names: vec!["Build".into(), "Check".into()],
                script_status: Some("partial".into()),
                guardrail_halts: vec![],
                recovered_reports: vec![],
            }
        );
        // A list row carries the names beside the count.
        let row = serde_json::to_value(&counts).unwrap();
        assert_eq!(
            row["phases_not_started_names"],
            serde_json::json!(["Build", "Check"])
        );
        assert!(
            serde_json::to_value(RunAttention::default())
                .unwrap()
                .get("phases_not_started_names")
                .is_none()
        );
        // A result without a top-level status string, and no outcome file at all.
        fs::write(
            dir.join("outcome.json"),
            r#"{"outcome":"completed","result":"done"}"#,
        )
        .unwrap();
        assert_eq!(RunAttention::read(dir, &[], None).script_status, None);
        fs::remove_file(dir.join("outcome.json")).unwrap();
        assert_eq!(
            RunAttention::read(dir, &[], Some("abc")),
            RunAttention::default()
        );
    }

    fn line(seq: u64, record: Record) -> RecordLine {
        RecordLine {
            v: 1,
            seq,
            at_ms: 0,
            record,
        }
    }

    #[test]
    fn a_call_waiting_for_its_reply_after_use_reply_still_waits_for_the_operator() {
        use crate::journal::{AttentionCause, Resolution, ResolutionSource};
        let key = "a".repeat(32);
        let mut records = vec![
            line(
                1,
                Record::CallAttention {
                    key: key.clone(),
                    attempt: 0,
                    episode: 0,
                    cause: AttentionCause::Stopped,
                    turn: Some(0),
                    admission_id: Some("admission-1".into()),
                    execution_generation: None,
                    detail: "stopped".into(),
                    seen_admissions: Vec::new(),
                },
            ),
            line(
                2,
                Record::CallResolved {
                    key: key.clone(),
                    attempt: 0,
                    episode: 0,
                    resolution: Resolution::UseReply,
                    source: ResolutionSource::Operator,
                },
            ),
        ];
        // Answered with use-reply, the call waits for a reply someone has to give.
        assert_eq!(Fold::records(&records).unwrap().parked, 1);
        records.push(line(
            3,
            Record::TurnSettled {
                key: key.clone(),
                attempt: 0,
                turn: 0,
                admission_id: "admission-2".into(),
                outcome: "completed".into(),
                final_text: Some("done".into()),
                final_text_ref: None,
                result_meta: serde_json::json!({}),
                usage: None,
            },
        ));
        // The reply settled the turn: nothing waits any more.
        assert_eq!(Fold::records(&records).unwrap().parked, 0);
        // Any other answer ends the wait at once.
        let mut rerun = records[..1].to_vec();
        rerun.push(line(
            2,
            Record::CallResolved {
                key,
                attempt: 0,
                episode: 0,
                resolution: Resolution::Rerun,
                source: ResolutionSource::Operator,
            },
        ));
        assert_eq!(Fold::records(&rerun).unwrap().parked, 0);
    }
}

#[cfg(test)]
mod spend_tests {
    use super::*;
    use serde_json::json;

    /// One settled turn of the call `key`, with the session cost the gateway reported.
    fn settled(seq: u64, key: &str, turn: u64, cost: Value) -> RecordLine {
        serde_json::from_value(json!({
            "v": 1, "seq": seq, "at_ms": 0, "t": "turn_settled", "key": key.repeat(32),
            "attempt": 0, "turn": turn, "admission_id": format!("admission-{seq}"),
            "outcome": "completed", "final_text": "ok", "result_meta": {},
            "usage": {"total_tokens": 100, "session_cost": cost},
        }))
        .expect("a settled turn")
    }

    fn cost(status: &str, amount: f64) -> Value {
        json!({"cost_status": status, "estimated_cost_usd": amount})
    }

    #[test]
    fn actual_and_estimated_amounts_are_kept_apart() {
        let records = [
            settled(1, "a", 0, cost("actual", 1.25)),
            settled(2, "b", 0, cost("estimated", 0.75)),
        ];
        let fold = Fold::records(&records).unwrap();
        assert_eq!(
            fold.cost,
            RunCost {
                actual_usd: Some(1.25),
                estimated_usd: Some(0.75),
                unrecorded_calls: 0
            }
        );
        // The single figure the listing shows still adds every amount.
        assert_eq!(fold.money, Some(2.0));
    }

    #[test]
    fn a_call_counts_its_sessions_last_amount_once() {
        // The amount is the session's running one: 0.10 after the first turn, 0.30 after the
        // second. A turn a plan covers adds nothing and changes no kind.
        let records = [
            settled(1, "a", 0, cost("estimated", 0.10)),
            settled(2, "a", 1, cost("estimated", 0.30)),
            settled(3, "a", 2, cost("included", 0.30)),
            settled(4, "b", 0, cost("actual", 2.0)),
            settled(5, "b", 1, cost("actual", 2.5)),
        ];
        assert_eq!(
            Fold::records(&records).unwrap().cost,
            RunCost {
                actual_usd: Some(2.5),
                estimated_usd: Some(0.30),
                unrecorded_calls: 0
            }
        );
    }

    #[test]
    fn a_call_whose_cost_has_no_one_kind_is_in_neither_amount() {
        let records = [
            // One session's amount called actual, then estimated: the two cannot be parted.
            settled(1, "a", 0, cost("actual", 1.0)),
            settled(2, "a", 1, cost("estimated", 1.5)),
            // A plan covers every turn.
            settled(3, "b", 0, cost("included", 0.0)),
            // No status, a status nobody knows, no amount, and an amount that is not one.
            settled(4, "c", 0, json!({"estimated_cost_usd": 0.5})),
            settled(5, "d", 0, cost("unknown", 0.5)),
            settled(6, "e", 0, json!({"cost_status": "actual"})),
            settled(7, "f", 0, cost("estimated", -1.0)),
            // A turn without a cost leaves the whole call unrecorded, whatever came later.
            settled(8, "0", 0, json!({})),
            settled(9, "0", 1, cost("estimated", 0.25)),
        ];
        let fold = Fold::records(&records).unwrap();
        assert_eq!(
            fold.cost,
            RunCost {
                actual_usd: None,
                estimated_usd: None,
                unrecorded_calls: 7
            }
        );
        assert_eq!(fold.money, None);
        assert_eq!(Fold::records(&[]).unwrap().cost, RunCost::default());
    }

    /// A run folder under `runs` with a manifest that started at `started_at_ms`.
    fn run_folder(runs: &Path, id: &str, started_at_ms: i64, journal: &str) -> PathBuf {
        let dir = runs.join(id);
        fs::create_dir_all(&dir).unwrap();
        let manifest = json!({
            "v": 1, "run_id": id, "created_at_ms": started_at_ms,
            "workflow": {"name": "spend", "script_sha256": "b".repeat(64)},
            "args": null, "started_at_ms": started_at_ms, "seed": 7, "profile": "fixture",
            "on_unknown": "wait", "talaria_version": "0.7.0", "hermes": {}, "roster": {},
            "approval_policy": {}
        });
        fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
        fs::write(dir.join("journal.jsonl"), journal).unwrap();
        dir
    }

    fn journal(records: &[RecordLine]) -> String {
        records
            .iter()
            .map(|line| format!("{}\n", serde_json::to_string(line).unwrap()))
            .collect()
    }

    #[test]
    fn a_spend_window_holds_each_runs_cost_and_names_the_folders_it_could_not_read() {
        let temp = tempfile::tempdir().unwrap();
        let runs = temp.path();
        let whole = journal(&[
            settled(1, "a", 0, cost("actual", 1.25)),
            settled(2, "b", 0, cost("estimated", 0.75)),
        ]);
        run_folder(runs, "00000000000000000000000002", 900, &whole);
        run_folder(runs, "00000000000000000000000001", 100, &whole);
        // A journal that cannot be read, in the window and before it.
        let broken = "{\"v\":1,\"seq\":1,\"at_ms\":0,\"t\":\"run_started\"}\nnot JSON\n{}\n";
        run_folder(runs, "00000000000000000000000003", 800, broken);
        run_folder(runs, "00000000000000000000000004", 100, broken);
        // A folder with no manifest cannot say when it started, so it is not left out.
        let bare = runs.join("00000000000000000000000005");
        fs::create_dir_all(&bare).unwrap();
        fs::write(bare.join("journal.jsonl"), &whole).unwrap();

        let window = discover_spend_since(runs, 500);
        assert_eq!(window.runs.len(), 1);
        assert_eq!(window.runs[0].summary.run_id, "00000000000000000000000002");
        assert_eq!(
            window.runs[0].cost,
            RunCost {
                actual_usd: Some(1.25),
                estimated_usd: Some(0.75),
                unrecorded_calls: 0
            }
        );
        let unreadable: Vec<(&str, &str)> = window
            .unreadable
            .iter()
            .map(|run| (run.run_id.as_str(), run.warning.as_deref().unwrap_or("")))
            .collect();
        assert_eq!(unreadable.len(), 2, "{unreadable:?}");
        assert_eq!(unreadable[0].0, "00000000000000000000000003");
        assert!(unreadable[0].1.starts_with("corrupt journal.jsonl"));
        assert_eq!(
            unreadable[1],
            ("00000000000000000000000005", "missing manifest.json")
        );
        assert!(
            window
                .unreadable
                .iter()
                .all(|run| run.status == RunStatus::Unreadable)
        );

        // The listing by start time is unchanged: it never holds an unreadable folder.
        let listed: Vec<String> = discover_runs_since(runs, 500)
            .into_iter()
            .map(|run| run.run_id)
            .collect();
        assert_eq!(listed, ["00000000000000000000000002"]);
        assert_eq!(
            discover_spend_since(&runs.join("missing"), 0),
            SpendWindow::default()
        );
    }
}
