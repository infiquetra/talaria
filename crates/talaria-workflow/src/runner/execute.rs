use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{broadcast, mpsc};

use crate::{
    engine::{
        self, AgentRequest, CallId, CutShort, EngineEvent, OutcomeKind, ParsedScript, RunOutcome,
        RunOutcomeKind,
    },
    hermes::{
        AgentFeedItem, AgentFeedReceiver, ExplicitLaunch, HermesPort, LaunchDefaults,
        SchemaTurnPolicy, StopResult,
    },
    hivecode_plan::STARTS_FROM,
    journal::{
        AdmissionGate, AdmissionState, GatewayPort, JournalNotice, JournaledBackend, NewManifest,
        OnUnknown, RetryPolicy, RunDir, RunJournal, StartLock,
    },
    progress::RunControl,
    schedule::{MoneySource, Scheduler, SchedulerConfig, Spend},
    staffing::{
        PriceBook, Roster, RosterError, RunBudget, StaffedLaunch, StaffingResolver, StaffingTable,
        check_script_routes, check_tiers, estimate_run_cost, script_routes, staffing_drift,
        uses_name,
    },
    swarm::{
        SwarmOutcome,
        added::Addition,
        charter::{self, file::CharterFile, rows::Setting},
        route::{Listed, Used, hermes_fallbacks, same_model},
    },
    tokens::Reading,
    worktree::{GitWorktrees, commit_of},
};

pub use super::services::RunnerServices;
use super::{
    control::{self, PausingGate},
    files::{self, AgentNote, FailureView, LaunchFile, OutcomeFile, RunnerFile},
    joined_work::{self, JoinedWork, KEPT_FROM, Kept},
    plan_starts,
    resolver::FilesystemResolver,
    runs::{self, Fold, LockProbe},
    services,
    starts::{AnyFolder, Starts},
};

/// How the line starts that says, before a run, what it may cost.
pub const ESTIMATED_COST: &str = "Estimated cost: ";
/// Where the manifest's `approval_policy` says that a yes for the whole session covered the run.
pub(crate) const SESSION_YES: &str = "session_yes";
/// What the manifest's `approval_policy.mode` of `finite-only` means, in plain words.
const APPROVAL_POLICY_SOURCE: &str = "workflow agents' turns are sent as finite turns: a command \
     that needs approval is refused at once unless the Hermes profile allows it, and no approval \
     waits for a person";

pub struct RunRequest {
    pub script: PathBuf,
    /// The in-memory draft whose exact bytes the operator approved before launch.
    pub approved_plan: Option<Box<crate::hivecode_plan::HivecodePlan>>,
    /// The swarm charter whose exact bytes the operator approved before launch.
    pub approved_charter: Option<Box<CharterFile>>,
    /// The full id of the commit that was approved with that charter. Without one the swarm works
    /// on the commit that `cwd` is at when the run starts.
    pub approved_commit: Option<String>,
    pub args: Value,
    pub profile: String,
    /// The model and provider the calling session runs on, as `(model, provider)`; it stands in
    /// for the profile's configured model wherever a call names no model or tier.
    pub session_model: Option<(String, String)>,
    pub staffing: Option<PathBuf>,
    pub cwd: PathBuf,
    pub budget_tokens: Option<u64>,
    pub budget_usd: Option<f64>,
    pub on_unknown: OnUnknown,
    pub runs_dir: PathBuf,
    pub workflows_dir: PathBuf,
    pub talaria_version: String,
    /// The commit the running build came from and whether its tree was modified.
    pub build: crate::journal::BuildStamp,
    pub json: bool,
    pub record: Option<PathBuf>,
    pub settle_bound: Duration,
    pub receipt_poll: Duration,
}
pub struct ResumeRequest {
    pub target: String,
    pub script: Option<PathBuf>,
    pub staffing: Option<PathBuf>,
    pub cwd: Option<PathBuf>,
    pub budget_tokens: Option<u64>,
    pub budget_usd: Option<f64>,
    pub record: Option<PathBuf>,
    pub settle_bound: Duration,
    pub receipt_poll: Duration,
    pub runs_dir: PathBuf,
    pub workflows_dir: PathBuf,
    pub json: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpendView {
    /// Tokens the budget counts: everything except cache reads. A turn whose cache reads Hermes
    /// did not report is counted whole here.
    pub tokens: u64,
    /// Cache reads Hermes reported. They are not in `tokens` and not in the budget.
    #[serde(default)]
    pub cache_read_tokens: u64,
    /// Turns whose cache reads Hermes did not report; their tokens are all in `tokens`.
    #[serde(default)]
    pub cache_unknown_turns: u32,
    pub money_usd: Option<f64>,
    pub money_source: String,
}
impl SpendView {
    fn from_spend(spend: Spend) -> Self {
        let money_source = serde_json::to_value(&spend.money_source)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "none".into());
        Self {
            tokens: spend.tokens,
            cache_read_tokens: spend.cache_read_tokens,
            cache_unknown_turns: spend.cache_unknown_turns,
            money_usd: if matches!(spend.money_source, MoneySource::None) {
                None
            } else {
                Some(spend.money_usd)
            },
            money_source,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum RunnerEvent {
    Diagnostic {
        text: String,
    },
    RunStarted {
        run_id: String,
        run_dir: PathBuf,
    },
    Phase {
        title: String,
    },
    Log {
        message: String,
    },
    AgentStarted {
        label: String,
        model: String,
        provider: String,
    },
    AgentFinished {
        label: String,
        state: String,
    },
    Scheduler(Value),
    Parked {
        run_id: String,
        label: String,
        key: String,
        attempt: u32,
        episode: u32,
        /// Why the call is parked: `unknown`, `lost`, `identity_conflict` or `stopped`.
        /// `stalled` when a swarm asks, which is no call.
        cause: String,
        /// The reason in plain words.
        reason: String,
        /// The answers `talaria workflow resolve --resolution` accepts for it.
        choices: Vec<String>,
        /// The branch the parked attempt's uncommitted work was saved to, when it ran in its own
        /// worktree and left changes there.
        saved_branch: Option<String>,
    },
    /// A stopped agent the operator answered with use-reply waits for the next reply on its
    /// Hermes session; nothing ends the wait but that reply.
    WaitingForReply {
        run_id: String,
        label: String,
        key: String,
        session_id: String,
    },
    Finished {
        run_id: String,
        outcome: String,
        result: Option<Value>,
        spend: SpendView,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunExit {
    pub code: i32,
    pub run_id: Option<String>,
    /// All that was said, warnings too.
    pub problems: Vec<String>,
    /// How many of them are only warnings, when a run is refused. They come first.
    pub warnings: usize,
    /// What is wrong with the roles of a charter, once more in the words of its rows.
    pub refused: Vec<Refusal>,
}

/// Why a charter was not started, for somebody who sees its rows and not the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The row to put it right in, if there is one.
    pub row: Option<Setting>,
    pub text: String,
}

struct Output<'a> {
    out: &'a mut dyn FnMut(&RunnerEvent),
    problems: Vec<String>,
    warnings: Option<usize>,
    refused: Vec<Refusal>,
    run_id: Option<String>,
}
impl<'a> Output<'a> {
    fn new(out: &'a mut dyn FnMut(&RunnerEvent)) -> Self {
        Self {
            out,
            problems: Vec::new(),
            warnings: None,
            refused: Vec::new(),
            run_id: None,
        }
    }
    /// `label` is a role, or one of its routes.
    fn refuse_role(&mut self, label: &str, text: String) {
        let row = if label.starts_with("coordinator") {
            Setting::Coordinator
        } else if label.starts_with("verifier") {
            Setting::Verifier
        } else {
            Setting::Workers
        };
        let row = Some(row);
        self.refused.push(Refusal { row, text });
    }
    fn diagnostic(&mut self, text: impl Into<String>) {
        let text = text.into();
        (self.out)(&RunnerEvent::Diagnostic { text: text.clone() });
        self.problems.push(text);
    }
    fn exit(&self, code: i32) -> RunExit {
        RunExit {
            code,
            run_id: self.run_id.clone(),
            problems: self.problems.clone(),
            // Alone, the last one is the reason.
            warnings: (self.warnings).unwrap_or(self.problems.len().saturating_sub(1)),
            refused: self.refused.clone(),
        }
    }
    fn started(&mut self, dir: &RunDir) {
        self.run_id = Some(dir.run_id().as_str().into());
        (self.out)(&RunnerEvent::RunStarted {
            run_id: dir.run_id().as_str().into(),
            run_dir: dir.path().into(),
        });
    }
}

pub struct PreparedRun {
    pub dir: RunDir,
    parsed: ParsedScript,
    source: String,
    launch: LaunchFile,
    services: RunnerServices,
    preflight: Preflight,
    restart_keys: Vec<String>,
    /// The token budget of a resume, when a charter had approved another number.
    other_budget: Option<u64>,
    /// The raises and the models that this execution was made with.
    seen_wishes: std::collections::BTreeSet<String>,
    /// The models that the person added to the swarms of the run, also those that nobody has taken
    /// yet.
    added: Vec<(u32, Addition)>,
    /// Held from the moment a new run's folder exists until its journal is open, so the run
    /// lists as starting in between. A resumed run has none.
    start_lock: Option<StartLock>,
}
struct Preflight {
    table: StaffingTable,
    budget: RunBudget,
    roster: Arc<Roster>,
    snapshot: Value,
    /// The effective Hermes configuration, or why it could not be read.
    config: Result<Value, String>,
}
/// The staffing table. A run from a charter gets its limits and no tier.
fn staffing(
    path: Option<&Path>,
    charter: bool,
    output: &mut Output<'_>,
) -> Result<StaffingTable, i32> {
    let default = || {
        StaffingTable::default_path(
            &crate::staffing::talaria_home().unwrap_or_else(runs::configuration_dir),
        )
    };
    match (path, charter) {
        (Some(path), true) => StaffingTable::load_limits(path, true),
        (None, true) => StaffingTable::load_limits(&default(), false),
        (Some(path), false) => StaffingTable::load_override(path),
        (None, false) => StaffingTable::load(&default()),
    }
    .map_err(|e| {
        output.diagnostic(e.to_string());
        2
    })
}
async fn preflight(
    table: StaffingTable,
    (tokens, usd): (Option<u64>, Option<f64>),
    profile: &str,
    session_model: Option<&(String, String)>,
    services: &RunnerServices,
    roles: Option<&[AgentRequest]>,
    output: &mut Output<'_>,
) -> Result<Preflight, i32> {
    let budget = RunBudget::resolve(tokens, usd, &table);
    let roster = services.rosters.load(profile).await.map_err(|e| {
        output.diagnostic(match e {
            RosterError::NotServed(_) => format!("gateway not found: {e}"),
            _ => e.to_string(),
        });
        1
    })?;
    let roster = session_roster(roster, session_model);
    // What a charter's roles run on takes the place of the tiers. A route that cannot be used is
    // reported for the swarm later, by the name of the role.
    let priced = roles.map(|roles| charter::priced(roles, &table));
    let mut check = check_tiers(
        priced.as_ref().unwrap_or(&table),
        &roster,
        &budget,
        services.clock.now(),
    );
    if roles.is_some() {
        check.problems.clear();
    }
    for warning in check.warnings {
        output.diagnostic(match roles {
            Some(_) => warning.replacen("tier ", "role ", 1),
            None => warning,
        });
    }
    let refused = !check.problems.is_empty();
    for problem in check.problems {
        output.diagnostic(problem);
    }
    if refused {
        return Err(2);
    }
    let estimate =
        estimate_run_cost(priced.as_ref().unwrap_or(&table), &roster, budget.tokens).to_string();
    output.diagnostic(format!(
        "{ESTIMATED_COST}{}",
        match roles {
            Some(_) => estimate.replace("unpriced tiers", "unpriced roles"),
            None => estimate,
        }
    ));
    let config = warn_harmful_settings(services, profile, output).await;
    if let Some(roles) = roles {
        let mut known = Roster::clone(&roster);
        if let Ok(config) = &config {
            known = known.with_config(config);
        }
        let misfits = charter::misfits(roles, &known);
        misfits.into_iter().for_each(|line| output.diagnostic(line));
    }
    let snapshot = roster.snapshot_with(&table, &budget);
    Ok(Preflight {
        table,
        budget,
        roster,
        snapshot,
        config,
    })
}
/// Warns, before any agent starts, about a Hermes setting that makes workflow agents fail late.
/// It is a warning only: a configuration that cannot be read, or reads fine, adds nothing, and
/// the run starts either way.
async fn warn_harmful_settings(
    services: &RunnerServices,
    profile: &str,
    output: &mut Output<'_>,
) -> Result<Value, String> {
    let effective = services.config.effective(profile).await?;
    for finding in talaria_core::config_check::findings(&effective) {
        if let Some(warning) = finding.workflow_warning(profile) {
            output.diagnostic(warning);
        }
    }
    Ok(effective)
}
/// The roster with the session's model as its current pair, when the run has one.
fn session_roster(roster: Arc<Roster>, session_model: Option<&(String, String)>) -> Arc<Roster> {
    match session_model {
        Some((model, provider)) => {
            Arc::new(Roster::clone(&roster).with_session_model(model, provider))
        }
        None => roster,
    }
}
/// The token and money budget the run started with, as its manifest's roster snapshot records
/// them; a resume keeps them unless its own flags replace them.
fn stored_budget(snapshot: &Value) -> (Option<u64>, Option<f64>) {
    (
        snapshot["budget"]["tokens"].as_u64(),
        snapshot["budget"]["money_usd"].as_f64(),
    )
}
fn read_script(path: &Path, output: &mut Output<'_>) -> Result<(String, ParsedScript), i32> {
    let source = super::resolver::read_script(path).map_err(|e| {
        output.diagnostic(format!("cannot read workflow script: {e}"));
        2
    })?;
    let parsed = engine::parse_script(&source).map_err(|e| {
        output.diagnostic(e.to_string());
        2
    })?;
    Ok((source, parsed))
}
fn seed(started_at_ms: i64, source: &str) -> u64 {
    let hash = hex::encode(Sha256::digest(source.as_bytes()));
    let bytes = Sha256::digest(format!("{started_at_ms}{hash}").as_bytes());
    let mut first = [0u8; 8];
    first.copy_from_slice(&bytes[..8]);
    u64::from_be_bytes(first)
}
/// A new approved run can start from this assignment in an earlier Hyper run.
#[derive(Clone, Copy)]
pub struct FromNode<'a> {
    pub id: &'a str,
    pub prior_run: &'a str,
}

impl FromNode<'_> {
    fn verified_outputs(
        self,
        req: &RunRequest,
        plan: &crate::hivecode_plan::HivecodePlan,
    ) -> Result<BTreeMap<String, Value>, String> {
        let ids = plan.reuse_ids(self.id)?;
        crate::journal::reusable_node_outputs(
            &req.runs_dir,
            self.prior_run,
            &req.profile,
            plan,
            &ids,
        )
    }
}

fn request_script(
    req: &RunRequest,
    from: Option<FromNode<'_>>,
    args: &mut Option<Value>,
    output: &mut Output<'_>,
) -> Result<(String, ParsedScript), i32> {
    if let Some(charter) = &req.approved_charter {
        *args = None;
        let source = charter.script();
        let parsed = engine::parse_script(&source).map_err(|e| {
            output.diagnostic(e.to_string());
            2
        })?;
        return Ok((source, parsed));
    }
    let Some(plan) = &req.approved_plan else {
        if from.is_some() {
            output.diagnostic("--from-node requires an approved Hyper plan");
            return Err(2);
        }
        return read_script(&req.script, output);
    };
    let reused = from
        .map(|selection| selection.verified_outputs(req, plan))
        .transpose()
        .map_err(|e| {
            output.diagnostic(e);
            2
        })?
        .unwrap_or_default();
    let source = plan.script_with_reused(&reused, true).map_err(|e| {
        output.diagnostic(e);
        2
    })?;
    let mut inputs = plan.arguments();
    let starts = plan.starts(&reused);
    if !starts.is_empty() {
        inputs[STARTS_FROM] = json!(starts);
    }
    if !reused.is_empty() {
        inputs["hivecode_reused"] = json!(reused);
        inputs[KEPT_FROM] = json!(made_in(req, from, reused.keys()));
    }
    *args = Some(inputs);
    let parsed = engine::parse_plan_script(&source).map_err(|e| {
        output.diagnostic(e.to_string());
        2
    })?;
    Ok((source, parsed))
}

/// The run that made the work of each kept assignment. The prior run can have kept some itself.
fn made_in<'a>(
    req: &RunRequest,
    from: Option<FromNode<'_>>,
    kept: impl Iterator<Item = &'a String>,
) -> BTreeMap<String, String> {
    let prior_run = from.map_or("", |from| from.prior_run);
    let prior = req.runs_dir.join(prior_run).join("manifest.json");
    let prior = files::read_json::<Value>(&prior).unwrap_or_default();
    let origin = |id: &String| match &prior["args"][KEPT_FROM][id.as_str()] {
        Value::String(run) => run.clone(),
        _ => prior_run.to_owned(),
    };
    kept.map(|id| (id.clone(), origin(id))).collect()
}

fn stored_script(
    dir: &RunDir,
    hash: &str,
    output: &mut Output<'_>,
) -> Result<(String, ParsedScript), i32> {
    let path = dir.path().join("scripts").join(format!("{hash}.js"));
    if !path.is_file() {
        output.diagnostic(format!(
            "stored script for run {} is missing: scripts/{hash}.js",
            dir.run_id().as_str()
        ));
        return Err(2);
    }
    let mut result = read_script(&path, output)?;
    if is_second_opinion(dir)
        && (crate::builtins::get("review-branch").is_none_or(|b| b.source != result.0)
            || crate::journal::sha(result.0.as_bytes()) != hash)
    {
        output.diagnostic("the stored /second-opinion script changed after approval");
        return Err(2);
    }
    if dir.manifest().approval_policy["hivecode_plan"] == true {
        if crate::hivecode_plan::revision(result.0.as_bytes())
            != dir.manifest().workflow.script_sha256
        {
            output.diagnostic("the stored Hyper plan script changed after approval");
            return Err(2);
        }
        // Only here is the check known to be the approved one.
        result.1 = engine::parse_plan_script(&result.0).map_err(|e| {
            output.diagnostic(e.to_string());
            2
        })?;
    }
    // Compared with the approved hash and not with `hash`, which the latest resume named.
    if approved_tokens(dir).is_some()
        && crate::journal::sha(result.0.as_bytes()) != dir.manifest().workflow.script_sha256
    {
        output.diagnostic("the stored charter script changed after approval");
        return Err(2);
    }
    Ok(result)
}

/// What a resume says of a limit that was raised, and of the one that was typed for it.
fn raise_told(to: String, typed: Option<String>) -> String {
    match typed {
        None => format!("the limit was raised to {to}, and this resume uses that"),
        Some(typed) => format!(
            "the limit was raised to {to}; this resume uses the {typed} that you gave it instead"
        ),
    }
}
/// The token budget that was approved with a charter, if the run was started from one.
fn approved_tokens(dir: &RunDir) -> Option<u64> {
    dir.manifest().approval_policy["charter"]["tokens"].as_u64()
}

/// The commit that the agents of a new run with an approved charter start from: the one that
/// `HEAD` has now, which has to be the approved one if one was approved.
fn charter_commit(req: &RunRequest) -> Result<Option<String>, String> {
    if req.approved_charter.is_none() {
        return Ok(None);
    }
    let folder = req.cwd.display();
    let now = commit_of(&req.cwd, "HEAD").and_then(|now| now.ok_or("Make one first".into()));
    let now = now.map_err(|why| {
        format!("a swarm works on a commit, and {folder} has none. Nothing was started. {why}")
    })?;
    match &req.approved_commit {
        Some(approved) if *approved != now => {
            let short = |id: &str| id.get(..12).unwrap_or(id).to_owned();
            Err(format!(
                "the charter was approved for commit {}, and {folder} is at {} now. Nothing was started. Look at the charter again to approve the commit that is there now, or go back to the approved one",
                short(approved),
                short(&now)
            ))
        }
        _ => Ok(Some(now)),
    }
}

fn is_second_opinion(dir: &RunDir) -> bool {
    dir.manifest()
        .approval_policy
        .get("second_opinion")
        .is_some()
}

/// The script and every tier are fixed at confirmation. Never consult editable installations.
fn review_input(req: &RunRequest, table: &StaffingTable) -> Result<(&'static str, String), String> {
    let builtin = crate::builtins::get("review-branch").ok_or("missing embedded review-branch")?;
    let commit = |key: &str| {
        req.args[key].as_str().is_some_and(|id| {
            matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
        })
    };
    if req.args.as_object().is_none_or(|args| args.len() != 2)
        || !commit("base")
        || !commit("head")
        || req.args["base"] == req.args["head"]
    {
        return Err("/second-opinion needs two distinct full commit IDs".into());
    }
    if req.approved_plan.is_some()
        || req.staffing.is_some()
        || req.budget_tokens.is_none_or(|tokens| tokens == 0)
        || req.budget_usd.is_some()
        || table.budget.money_usd.is_some()
        || builtin
            .roles
            .iter()
            .flat_map(|role| role.default_tiers)
            .any(|tier| !table.tiers.contains_key(*tier))
    {
        return Err("/second-opinion needs the complete approved staffing and token budget".into());
    }
    let text = toml::to_string(table).map_err(|e| e.to_string())?;
    if StaffingTable::parse(&text).map_err(|e| e.to_string())? != *table {
        return Err("could not preserve the approved staffing".into());
    }
    Ok((builtin.source, text))
}

fn write_review_staffing(run: &Path, text: &str) -> io::Result<()> {
    let mut file = crate::journal::private_file(&run.join("staffing.toml"), true)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    files::sync_dir(run)
}

/// Bind the child to the same checkout, revisions, profile, budget and exact staffing bytes.
fn review_approval(
    cwd: &Path,
    args: &Option<Value>,
    profile: &str,
    tokens: Option<u64>,
    staffing: &str,
) -> io::Result<Value> {
    let bytes = serde_json::to_vec(&(cwd, args, profile, tokens, staffing))?;
    Ok(json!({"sha256": crate::journal::sha(&bytes), "staffing_bytes": staffing.len()}))
}

async fn prepare(
    req: &RunRequest,
    mut args: Option<Value>,
    from: Option<FromNode<'_>>,
    services: Option<RunnerServices>,
    review: Option<StaffingTable>,
    session_yes: Option<&str>,
    output: &mut Output<'_>,
) -> Result<PreparedRun, i32> {
    // A window that starts a plan under a person's yes keeps others apart itself.
    let start = req.approved_plan.as_ref().filter(|_| session_yes.is_none());
    let start = start.map(|plan| (plan, plan_starts::begin(&req.runs_dir)));
    if let Some((plan, _)) = &start
        && from.is_none()
    {
        let mut runs = plan_starts::plan_runs(&req.runs_dir, plan).into_iter();
        if let Some(run) = runs.find(|run| run.is_under_yes && run.status.is_active()) {
            let id = run.run_id;
            output.diagnostic(format!(
                "Talaria started this plan already, and it still runs: {id}"
            ));
            return Err(2);
        }
    }
    let (source, parsed, table, review_text) = if let Some(table) = review {
        let (source, text) = review_input(req, &table).map_err(|e| {
            output.diagnostic(e);
            2
        })?;
        let parsed = engine::parse_script(source).map_err(|e| {
            output.diagnostic(e.to_string());
            2
        })?;
        (source.to_owned(), parsed, table, Some(text))
    } else {
        let (source, parsed) = request_script(req, from, &mut args, output)?;
        let charter = req.approved_charter.is_some();
        let table = staffing(req.staffing.as_deref(), charter, output)?;
        (source, parsed, table, None)
    };
    // Before the gateway is asked: a commit that is made from now on changes nothing any more.
    let commit = charter_commit(req).map_err(|e| {
        output.diagnostic(e);
        2
    })?;
    let services = match services {
        Some(services) => services,
        None => services::production(req.record.as_deref(), &req.profile).map_err(|error| {
            output.diagnostic(error);
            1
        })?,
    };
    let roles = (req.approved_charter.as_ref()).map(|approved| approved.charter.routes());
    let preflight = preflight(
        table,
        (
            (req.approved_charter.as_ref())
                .map(|charter| charter.tokens)
                .or(req.budget_tokens),
            req.budget_usd,
        ),
        &req.profile,
        req.session_model.as_ref(),
        &services,
        roles.as_deref(),
        output,
    )
    .await?;
    // A misspelt model would otherwise fail only when its agent starts, after earlier agents
    // have spent.
    let unknown = check_script_routes(&preflight.roster, &script_routes(&parsed.body));
    for problem in &unknown {
        output.diagnostic(problem);
    }
    if !unknown.is_empty() {
        return Err(2);
    }
    let script_dir = req.script.parent().unwrap_or(Path::new("."));
    let resolver = FilesystemResolver::new(req.workflows_dir.clone(), script_dir.into())
        .with_cwd(req.cwd.clone());
    refuse(
        swarm_problems(
            &parsed,
            &args,
            &preflight,
            resolver,
            roles.is_some(),
            output,
        )
        .await,
        output,
    )?;
    if let Some(roles) = &roles {
        refuse(unlisted(roles, &preflight, true, output), output)?;
    }
    let wire = services.wires.open(&req.profile).await.map_err(|e| {
        output.diagnostic(e.to_string());
        1
    })?;
    let describe = wire
        .call(
            "runtime.describe",
            serde_json::Map::new(),
            Duration::from_secs(10),
        )
        .await
        .map_err(|e| {
            output.diagnostic(e.to_string());
            1
        })?;
    let script_path = files::absolute(&req.script).map_err(|e| {
        output.diagnostic(e.to_string());
        2
    })?;
    let cwd = fs::canonicalize(&req.cwd).map_err(|e| {
        output.diagnostic(e.to_string());
        2
    })?;
    let workflows_dir = files::absolute(&req.workflows_dir).map_err(|e| {
        output.diagnostic(e.to_string());
        2
    })?;
    let launch = LaunchFile {
        v: 1,
        script_dir: script_path.parent().unwrap_or(Path::new(".")).into(),
        script_path,
        cwd,
        workflows_dir,
    };
    let started_at_ms = files::now_ms();
    let mut approval_policy = json!({"mode":"finite-only","source":APPROVAL_POLICY_SOURCE});
    if req.approved_plan.is_some() {
        approval_policy["hivecode_plan"] = true.into();
    }
    if let Some(charter) = &req.approved_charter {
        approval_policy["charter"] =
            json!({"revision": charter.revision, "tokens": charter.tokens, "commit": commit});
    }
    if let Some(revision) = session_yes {
        approval_policy[SESSION_YES] =
            json!({"revision": revision, "tokens": preflight.budget.tokens});
    }
    if let Some(text) = &review_text {
        approval_policy["second_opinion"] =
            review_approval(&launch.cwd, &args, &req.profile, req.budget_tokens, text).map_err(
                |e| {
                    output.diagnostic(e.to_string());
                    2
                },
            )?;
    }
    let manifest = NewManifest {
        workflow_name: parsed.meta.name.clone(),
        args,
        started_at_ms,
        seed: seed(started_at_ms, &source),
        profile: req.profile.clone(),
        on_unknown: req.on_unknown,
        talaria_version: req.talaria_version.clone(),
        build: req.build.clone(),
        hermes: json!({"describe":describe}),
        roster: preflight.snapshot.clone(),
        approval_policy,
    };
    files::private_dir(&req.runs_dir).map_err(|e| {
        output.diagnostic(e.to_string());
        1
    })?;
    #[cfg(unix)]
    let created = RunDir::create_starting(&req.runs_dir, manifest, &source)
        .map(|(dir, lock)| (dir, Some(lock)));
    #[cfg(not(unix))]
    let created = RunDir::create(&req.runs_dir, manifest, &source).map(|dir| (dir, None));
    let (dir, start_lock) = created.map_err(|e| {
        output.diagnostic(e.to_string());
        1
    })?;
    if let Some(text) = review_text {
        write_review_staffing(dir.path(), &text).map_err(|e| {
            output.diagnostic(format!("cannot create run staffing: {e}"));
            1
        })?;
    }
    files::write_json(&dir.path().join("launch.json"), &launch).map_err(|e| {
        output.diagnostic(e.to_string());
        1
    })?;
    Ok(PreparedRun {
        dir,
        parsed,
        source,
        launch,
        services,
        preflight,
        restart_keys: Vec::new(),
        other_budget: None,
        seen_wishes: Default::default(),
        added: Vec::new(),
        start_lock,
    })
}

/// Print every problem and end with exit 2 when there is one.
fn refuse(problems: Vec<String>, output: &mut Output<'_>) -> Result<(), i32> {
    if !problems.is_empty() {
        output.warnings = Some(output.problems.len());
    }
    for problem in &problems {
        output.diagnostic(problem);
    }
    if problems.is_empty() { Ok(()) } else { Err(2) }
}

/// Why a swarm of this script could not run: options that are refused, a role whose route cannot
/// be used, or no token budget. A trial run with stand-in agents finds the swarms, so one that
/// only a real answer or a child workflow leads to is checked when it opens instead.
async fn swarm_problems(
    parsed: &engine::ParsedScript,
    args: &Option<Value>,
    preflight: &Preflight,
    resolver: FilesystemResolver,
    is_charter: bool,
    output: &mut Output<'_>,
) -> Vec<String> {
    if !uses_name(&parsed.body, "swarm") {
        return Vec::new();
    }
    let trial = crate::script_check::try_swarms(
        parsed.clone(),
        args.clone(),
        swarm_budget(preflight),
        resolver,
    )
    .await;
    let mut problems = role_problems(&trial.roles, preflight, output);
    // A charter is refused for them instead.
    if !is_charter {
        unlisted(&trial.roles, preflight, false, output);
    }
    problems.extend(trial.refused);
    problems.sort();
    problems.dedup();
    problems
}

fn swarm_budget(preflight: &Preflight) -> engine::BudgetSnapshot {
    engine::BudgetSnapshot {
        tokens_total: preflight.budget.tokens,
        money_total: preflight.budget.money_usd,
        ..engine::BudgetSnapshot::default()
    }
}

/// Whether the run has started agents and none of them took a tier, so that an edited tier says
/// nothing about them. One that named neither a tier nor a model may have had the default tier, or
/// may get one now.
fn calls_without_a_tier(
    dir: &RunDir,
    records: &[crate::journal::RecordLine],
    table: &StaffingTable,
) -> bool {
    let tiers = dir.manifest().roster["tiers"].as_object();
    let default = tiers.is_some_and(|tiers| !tiers.is_empty()) || table.default_tier.is_some();
    let mut calls = 0;
    for line in records {
        let event = crate::journal::stored_engine_event(dir.path(), &line.record, line.seq);
        if let Ok(Some(EngineEvent::AgentStarted { request, .. })) = event {
            if request.model.is_none() && (request.tier.is_some() || default) {
                return false;
            }
            calls += 1;
        }
    }
    calls > 0
}

/// Why a swarm with these roles could not go on.
fn role_problems(
    roles: &[AgentRequest],
    preflight: &Preflight,
    output: &mut Output<'_>,
) -> Vec<String> {
    if roles.is_empty() {
        return Vec::new();
    }
    let routes = StaffingResolver::new(Arc::new(preflight.table.clone()), preflight.roster.clone());
    let check = |call: &AgentRequest| match routes.route(call) {
        Ok(_) => Ok(()),
        Err(error) => Err(error.to_string()),
    };
    let (refused, passed_over) = charter::usable(roles, check);
    for (label, error) in passed_over {
        output.diagnostic(format!(
            "the swarm's {label}: {error}; the swarm uses the others that this role lists"
        ));
    }
    let refused = refused.into_iter().map(|(label, error)| {
        let told = format!("the swarm's {label}: {error}");
        output.refuse_role(&label, error);
        told
    });
    engine::needs_budget(&swarm_budget(preflight))
        .err()
        .into_iter()
        .chain(refused)
        .collect()
}

/// Hermes itself goes on with the models in its own configuration when one fails, and a session
/// cannot switch that off. So a model that a role does not list could do its work. That breaks what
/// was approved with a charter, and for a script it is only said.
fn unlisted(
    roles: &[AgentRequest],
    preflight: &Preflight,
    is_charter: bool,
    output: &mut Output<'_>,
) -> Vec<String> {
    let profile = preflight.roster.profile();
    let config = match &preflight.config {
        Ok(config) => config,
        Err(error) if !roles.is_empty() => {
            output.diagnostic(format!(
                "the Hermes configuration of profile '{profile}' could not be read ({error}), so nobody checked whether Hermes goes on with a model that this swarm does not list; the board shows it if it does"
            ));
            return Vec::new();
        }
        Err(_) => return Vec::new(),
    };
    let routes = StaffingResolver::new(Arc::new(preflight.table.clone()), preflight.roster.clone());
    let mut found = Vec::new();
    let mut lacking: Vec<(&str, Vec<Used>)> = Vec::new();
    for used in hermes_fallbacks(config) {
        for (role, calls) in charter::by_role(roles) {
            let calls: Vec<_> = (calls.iter())
                .filter_map(|call| match (&call.model, &call.provider) {
                    (Some(model), Some(provider)) => Some((model.clone(), provider.clone())),
                    (named, _) => {
                        let route = routes.route(call).ok();
                        let route = route.map(|route| (route.model, route.provider));
                        let is_it = |(model, provider): &(String, String)| {
                            same_model((model, provider), (&used.model, &used.provider))
                        };
                        // Nobody wrote the model of a tier here, so its name alone says nothing.
                        (route.filter(is_it)).or(named.clone().map(|model| (model, String::new())))
                    }
                })
                .collect();
            let listed = calls
                .iter()
                .map(|(model, provider)| (&**model, &**provider));
            let Used { model, provider } = &used;
            let mut providers = preflight.roster.providers().iter();
            let is_known = providers.any(|p| p.slug == *provider);
            match used.listed_in(listed, is_known) {
                Listed::Yes => continue,
                Listed::Perhaps => {
                    output.diagnostic(format!(
                        "`fallback_providers` in the Hermes configuration of profile '{profile}' names {model} on {provider}, a provider that the gateway does not list by that name. If it is not the one that the {role} lists for this model, take it out"
                    ));
                    continue;
                }
                Listed::No => {}
            }
            if is_charter {
                match lacking.iter_mut().find(|(at, _)| *at == role) {
                    Some((_, them)) => them.push(used.clone()),
                    None => lacking.push((role, vec![used.clone()])),
                }
            }
            let place = if is_charter {
                format!(
                    "add it to `roles.{role}.ladder` in the charter, so that it is approved like the others"
                )
            } else {
                format!("add it to the ladder of the {role} in the script")
            };
            found.push(format!(
                    "when a model fails, Hermes goes on with {model} on {provider}, which the {role} does not list. Either {place}, or take it out of `fallback_providers` in the Hermes configuration of profile '{profile}'"
                ));
        }
    }
    found.sort();
    found.dedup();
    for (role, them) in &lacking {
        output.refuse_role(role, charter::problems::goes_on_with(them));
    }
    if is_charter {
        return found;
    }
    for warning in found {
        output.diagnostic(warning);
    }
    Vec::new()
}

pub async fn prepare_new(
    req: &RunRequest,
    out: &mut dyn FnMut(&RunnerEvent),
) -> Result<PreparedRun, RunExit> {
    prepare_new_with_args(req, Some(req.args.clone()), out).await
}
pub async fn prepare_new_with_args(
    req: &RunRequest,
    args: Option<Value>,
    out: &mut dyn FnMut(&RunnerEvent),
) -> Result<PreparedRun, RunExit> {
    prepare_new_from(req, args, None, out).await
}
pub async fn prepare_new_from(
    req: &RunRequest,
    args: Option<Value>,
    from: Option<FromNode<'_>>,
    out: &mut dyn FnMut(&RunnerEvent),
) -> Result<PreparedRun, RunExit> {
    let mut output = Output::new(out);
    prepare(req, args, from, None, None, None, &mut output)
        .await
        .map_err(|code| output.exit(code))
}
/// Prepare a one-shot review from the operator's confirmed plan. The script comes only
/// from this binary, and the detached child receives the run's private staffing file.
pub async fn prepare_second_opinion(
    req: &RunRequest,
    table: StaffingTable,
    services: Option<RunnerServices>,
    out: &mut dyn FnMut(&RunnerEvent),
) -> Result<PreparedRun, RunExit> {
    let mut output = Output::new(out);
    prepare(
        req,
        Some(req.args.clone()),
        None,
        services,
        Some(table),
        None,
        &mut output,
    )
    .await
    .map_err(|code| output.exit(code))
}
/// Prepare the run of an approved plan or charter that a person's yes for the whole session
/// covers. Its own files say so. The window that holds the yes is the only caller: no option of
/// a command, no variable and no script leads here.
pub async fn prepare_under_session_yes(
    req: &RunRequest,
    revision: &str,
    services: Option<RunnerServices>,
    out: &mut dyn FnMut(&RunnerEvent),
) -> Result<PreparedRun, RunExit> {
    let mut output = Output::new(out);
    let revision = Some(revision);
    prepare(req, None, None, services, None, revision, &mut output)
        .await
        .map_err(|code| output.exit(code))
}
/// Prepare a new run with the given services, as [`prepare_new`] does with the real ones.
pub async fn prepare_new_with_services(
    req: &RunRequest,
    services: RunnerServices,
    out: &mut dyn FnMut(&RunnerEvent),
) -> Result<PreparedRun, RunExit> {
    let mut output = Output::new(out);
    prepare(
        req,
        Some(req.args.clone()),
        None,
        Some(services),
        None,
        None,
        &mut output,
    )
    .await
    .map_err(|code| output.exit(code))
}
pub async fn run_new(req: RunRequest, out: &mut dyn FnMut(&RunnerEvent)) -> RunExit {
    let args = Some(req.args.clone());
    run_new_with_args(req, args, out).await
}
pub async fn run_new_with_args(
    req: RunRequest,
    args: Option<Value>,
    out: &mut dyn FnMut(&RunnerEvent),
) -> RunExit {
    run_new_from(req, args, None, out).await
}
pub async fn run_new_from(
    req: RunRequest,
    args: Option<Value>,
    from: Option<FromNode<'_>>,
    out: &mut dyn FnMut(&RunnerEvent),
) -> RunExit {
    let output = Output::new(out);
    run_new_with(req, args, from, None, output).await
}
pub async fn run_new_with_services(
    req: RunRequest,
    services: RunnerServices,
    out: &mut dyn FnMut(&RunnerEvent),
) -> RunExit {
    let args = Some(req.args.clone());
    run_new_with(req, args, None, Some(services), Output::new(out)).await
}
async fn run_new_with(
    req: RunRequest,
    args: Option<Value>,
    from: Option<FromNode<'_>>,
    services: Option<RunnerServices>,
    mut output: Output<'_>,
) -> RunExit {
    match prepare(&req, args, from, services, None, None, &mut output).await {
        Ok(prepared) => {
            execute(
                prepared,
                req.settle_bound,
                req.receipt_poll,
                false,
                &mut output,
            )
            .await
        }
        Err(code) => output.exit(code),
    }
}

pub async fn run_resume(req: ResumeRequest, out: &mut dyn FnMut(&RunnerEvent)) -> RunExit {
    resume(req, None, out).await
}
pub async fn run_resume_with_services(
    req: ResumeRequest,
    services: RunnerServices,
    out: &mut dyn FnMut(&RunnerEvent),
) -> RunExit {
    resume(req, Some(services), out).await
}
async fn resume(
    req: ResumeRequest,
    injected: Option<RunnerServices>,
    out: &mut dyn FnMut(&RunnerEvent),
) -> RunExit {
    let mut output = Output::new(out);
    let mut replayed_code = 0;
    let result = async {
        let path = runs::find_run(&req.runs_dir, &req.target).map_err(|e| {
            output.diagnostic(e.to_string());
            2
        })?;
        // A run that is still starting has a live writer that has not taken the journal lock
        // yet; the lock probe below would find that lock free and open a second writer.
        if crate::journal::start_lock_held(&path).map_err(|e| {
            output.diagnostic(format!("lock probe failed: {e}"));
            1
        })? {
            output.diagnostic(format!(
                "run {} is still starting in another runner",
                path.file_name().unwrap_or_default().to_string_lossy()
            ));
            return Err(1);
        }
        let dir = RunDir::open(&path).map_err(|e| {
            output.diagnostic(e.to_string());
            2
        })?;
        output.run_id = Some(dir.run_id().as_str().into());
        if is_second_opinion(&dir) {
            output
                .diagnostic("this review cannot be resumed. Confirm a new /second-opinion instead");
            return Err(2);
        }
        if req.script.is_some() && dir.manifest().approval_policy["hivecode_plan"] == true {
            output.diagnostic("resume the approved Hyper plan without a replacement script");
            return Err(2);
        }
        let approved = approved_tokens(&dir);
        if req.script.is_some() && approved.is_some() {
            output.diagnostic("resume the approved charter without a replacement script");
            return Err(2);
        }
        let mut probe = runs::probe_lock(&path).map_err(|e| {
            output.diagnostic(format!("lock probe failed: {e}"));
            1
        })?;
        // A cancelled worker releases its engine thread and journal asynchronously.
        for _ in 0..5 {
            if !matches!(probe, LockProbe::Held) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
            probe = runs::probe_lock(&path).map_err(|e| {
                output.diagnostic(format!("lock probe failed: {e}"));
                1
            })?;
        }
        let lease = match probe {
            LockProbe::Held => {
                output.diagnostic(format!(
                    "run {} is already open in another runner",
                    dir.run_id().as_str()
                ));
                return Err(1);
            }
            LockProbe::Free(file) => file,
        };
        let mut records = control::read_records(&path).map_err(|e| {
            output.diagnostic(e.to_string());
            2
        })?;
        let fold = Fold::records(&records).map_err(|e| {
            output.diagnostic(e.to_string());
            2
        })?;
        let mut pending_restarts = control::restart_keys(&dir);
        if !pending_restarts.is_empty() {
            // A restart can have been asked for before a swarm opened that was built on the agent.
            let kept = crate::journal::kept_keys(&path, &records).map_err(|e| {
                output.diagnostic(e.to_string());
                2
            })?;
            let mut settled = Vec::new();
            for agent in super::agents::agents(&records) {
                if let Some(kept) = kept.get(&agent.key)
                    && pending_restarts.contains(&agent.key)
                {
                    output.diagnostic(format!(
                        "agent {} is not restarted: {}",
                        agent.label,
                        kept.why()
                    ));
                    settled.push(agent.key);
                }
            }
            files::consume_restarts(dir.path(), &settled).map_err(|e| {
                output.diagnostic(e.to_string());
                1
            })?;
            pending_restarts.retain(|key| !settled.contains(key));
        }
        let restarting =
            control::restart_needs_execution(&records, &pending_restarts).map_err(|e| {
                output.diagnostic(e);
                2
            })?;
        // A run its budget ended replays like a completed one unless a new budget is given:
        // with its own budget kept, a new execution could only be refused again.
        let stored = stored_budget(&dir.manifest().roster);
        let given = crate::journal::raised_budget(dir.path(), &records, stored)
            .map_err(|e| {
                output.diagnostic(e.to_string());
                2
            })?;
        let replay = match fold.terminal.as_deref() {
            Some("completed") => Some(("completed", 0)),
            Some("completed_with_failures") => Some(("completed_with_failures", 5)),
            Some("budget_exhausted")
                if req.budget_tokens.is_none() && req.budget_usd.is_none() && !given.has_room =>
            {
                Some(("budget_exhausted", 4))
            }
            _ => None,
        };
        if let Some((outcome, code)) = replay.filter(|_| !restarting) {
            let fold = if fold.cache_unknown_turns == 0 {
                fold
            } else {
                crate::tokens::recover_stored_cache(&mut records);
                Fold::records(&records).map_err(|e| {
                    output.diagnostic(e.to_string());
                    2
                })?
            };
            if let Some(path) = &req.record {
                super::recording::open(path, false)
                    .and_then(|recording| recording.finish().map(|_| ()).map_err(|e| e.to_string()))
                    .map_err(|e| {
                        output.diagnostic(e);
                        1
                    })?;
            }
            crate::journal::restore_board(&path, &records).map_err(|e| {
                output.diagnostic(e.to_string());
                2
            })?;
            files::consume_restarts(
                dir.path(),
                &pending_restarts.iter().cloned().collect::<Vec<_>>(),
            )
            .map_err(|e| {
                output.diagnostic(e.to_string());
                1
            })?;
            replayed_code = replay_finished(&dir, fold, outcome, code, &mut output);
            drop(lease);
            return Ok(None);
        }
        let (source, parsed) = if let Some(script) = &req.script {
            let result = read_script(script, &mut output)?;
            dir.store_script(&result.0).map_err(|e| {
                output.diagnostic(e.to_string());
                2
            })?;
            result
        } else {
            let last = crate::journal::last_script(dir.path(), &records).map_err(|e| {
                output.diagnostic(e.to_string());
                2
            })?;
            let hash = last.unwrap_or_else(|| dir.manifest().workflow.script_sha256.clone());
            if fold.latest_script.is_some_and(|latest| latest != hash) {
                output.diagnostic(
                    "the latest script failed before the recorded swarms were open again, so the run goes on with the one before it; name another with --script",
                );
            }
            stored_script(&dir, &hash, &mut output)?
        };
        let mut launch: LaunchFile =
            files::read_json(&dir.path().join("launch.json")).map_err(|e| {
                output.diagnostic(format!("cannot read launch.json: {e}"));
                2
            })?;
        if let Some(cwd) = &req.cwd {
            launch.cwd = files::absolute(cwd).map_err(|e| {
                output.diagnostic(e.to_string());
                2
            })?;
        }
        launch.workflows_dir = files::absolute(&req.workflows_dir).map_err(|e| {
            output.diagnostic(e.to_string());
            2
        })?;
        let table = staffing(req.staffing.as_deref(), approved.is_some(), &mut output)?;
        let services = match injected {
            Some(services) => services,
            None => services::production(req.record.as_deref(), &dir.manifest().profile).map_err(
                |e| {
                    output.diagnostic(e);
                    1
                },
            )?,
        };
        let resolver =
            FilesystemResolver::new(launch.workflows_dir.clone(), launch.script_dir.clone())
                .with_cwd(launch.cwd.clone());
        // What a charter's run costs is said again, also when it was stopped before its swarm.
        let roles = match approved {
            None => None,
            Some(_) => match crate::journal::last_swarm(dir.path(), &records, &given.added) {
                Ok(Some((charter, _))) => Some(charter.routes()),
                // One that cannot be read is reported below.
                _ => {
                    let budget = engine::BudgetSnapshot::default();
                    let resolver = resolver.clone();
                    let trial = crate::script_check::try_swarms(parsed.clone(), None, budget, resolver);
                    Some(trial.await.roles)
                }
            },
        };
        let preflight = preflight(
            table,
            (
                req.budget_tokens.or(given.tokens),
                req.budget_usd.or(given.usd),
            ),
            &dir.manifest().profile,
            Roster::session_model_in(&dir.manifest().roster).as_ref(),
            &services,
            roles.as_deref(),
            &mut output,
        )
        .await?;
        let raised = [
            (given.tokens != stored.0).then(|| {
                let (to, typed) = (given.tokens.unwrap_or_default(), req.budget_tokens);
                raise_told(format!("{to} tokens"), typed.map(|n| format!("{n} tokens")))
            }),
            (given.usd != stored.1).then(|| {
                let (to, typed) = (given.usd.unwrap_or_default(), req.budget_usd);
                raise_told(format!("${to:.2}"), typed.map(|n| format!("${n:.2}")))
            }),
        ];
        raised.into_iter().flatten().for_each(|line| output.diagnostic(line));
        // The number that a person types here is an approval of its own.
        let other_budget = req.budget_tokens.filter(|now| approved != Some(*now));
        let other_budget = approved.and(other_budget);
        if let (Some(approved), Some(now)) = (approved, other_budget) {
            output.diagnostic(format!(
                "token budget approved with the charter: {approved}; now: {now}"
            ));
        }
        let drifted = if calls_without_a_tier(&dir, &records, &preflight.table) {
            Vec::new()
        } else {
            staffing_drift(&dir.manifest().roster, &preflight.table)
        };
        for drift in drifted {
            output.diagnostic(format!(
                "{}: {} -> {}",
                drift.tier, drift.before, drift.after
            ));
        }
        // The start checks what a swarm needs before anything is paid for, and so does a resume.
        // The swarm that is open says what it needs. A swarm still to come is tried out, and one
        // that comes after another is checked when it opens.
        let problems = match crate::journal::last_swarm(dir.path(), &records, &given.added) {
            Ok(None) => {
                let args = &dir.manifest().args;
                let mut problems =
                    swarm_problems(&parsed, args, &preflight, resolver, roles.is_some(), &mut output)
                        .await;
                if let Some(roles) = &roles {
                    problems.extend(unlisted(roles, &preflight, true, &mut output));
                }
                problems
            }
            Ok(Some((_, true))) => Vec::new(),
            Ok(Some((charter, false))) => {
                let calls = charter.routes();
                let mut problems = role_problems(&calls, &preflight, &mut output);
                problems.extend(unlisted(&calls, &preflight, approved.is_some(), &mut output));
                problems
            }
            Err(error) => vec![error.to_string()],
        };
        refuse(problems, &mut output)?;
        files::clear_transient_controls(dir.path()).map_err(|e| {
            output.diagnostic(e.to_string());
            1
        })?;
        // A new execution starts: stop notes whose turn has settled since are stale.
        dir.prune_agent_stops().map_err(|e| {
            output.diagnostic(e.to_string());
            1
        })?;
        control::remove_stale_runner(dir.path()).map_err(|e| {
            output.diagnostic(e.to_string());
            1
        })?;
        drop(lease);
        Ok(Some(PreparedRun {
            dir,
            parsed,
            source,
            launch,
            services,
            preflight,
            restart_keys: pending_restarts.into_iter().collect(),
            other_budget,
            seen_wishes: given.seen,
            added: given.added,
            start_lock: None,
        }))
    }
    .await;
    match result {
        Ok(Some(prepared)) => {
            execute(
                prepared,
                req.settle_bound,
                req.receipt_poll,
                false,
                &mut output,
            )
            .await
        }
        Ok(None) => output.exit(replayed_code),
        Err(code) => output.exit(code),
    }
}

/// Print a finished run's stored result as its runner printed it at the end, and return the
/// exit code it ended with. `workflow resume` of a finished run and `workflow result` both use
/// it, so the two print the same lines.
fn replay_finished(dir: &RunDir, fold: Fold, outcome: &str, code: i32, output: &mut Output) -> i32 {
    output.started(dir);
    let result = match files::read_json::<OutcomeFile>(&dir.path().join("outcome.json")) {
        Ok(saved) if saved.v == 1 && saved.outcome == outcome => saved.result,
        _ => {
            (output.out)(&RunnerEvent::Log {
                message: format!(
                    "stored result unavailable; {outcome} summary {}",
                    fold.summary.unwrap_or(Value::Null)
                ),
            });
            None
        }
    };
    (output.out)(&RunnerEvent::Finished {
        run_id: dir.run_id().as_str().into(),
        outcome: outcome.into(),
        result,
        spend: SpendView {
            tokens: fold.tokens.unwrap_or_default(),
            cache_read_tokens: fold.cache_read_tokens,
            cache_unknown_turns: fold.cache_unknown_turns,
            money_usd: fold.money,
            // The journal keeps only the costs Hermes reported, so a replay cannot show
            // money the live run priced from the price list.
            money_source: if fold.money.is_some() {
                "hermes"
            } else {
                "unrecorded"
            }
            .into(),
        },
    });
    code
}
/// Print a finished run's stored result: the same lines and exit
/// code as `workflow resume` prints when it replays a finished run, and for a run that failed
/// or was aborted, what its runner printed when it ended. Nothing is started, no execution is
/// opened, and a pending restart request is left for the next resume. A run that has not
/// finished is reported, with exit code 1.
pub fn replay_result(runs_dir: &Path, target: &str, out: &mut dyn FnMut(&RunnerEvent)) -> RunExit {
    let mut output = Output::new(out);
    let code = (|| {
        let path = runs::find_run(runs_dir, target).map_err(|e| {
            output.diagnostic(e.to_string());
            2
        })?;
        let dir = RunDir::open(&path).map_err(|e| {
            output.diagnostic(e.to_string());
            2
        })?;
        output.run_id = Some(dir.run_id().as_str().into());
        let mut records = control::read_records(&path).map_err(|e| {
            output.diagnostic(e.to_string());
            2
        })?;
        crate::tokens::recover_stored_cache(&mut records);
        let fold = Fold::records(&records).map_err(|e| {
            output.diagnostic(e.to_string());
            2
        })?;
        let ended = match fold.terminal.as_deref() {
            Some("completed") => Some(("completed", 0)),
            Some("budget_exhausted") => Some(("budget_exhausted", 4)),
            Some("completed_with_failures") => Some(("completed_with_failures", 5)),
            Some("failed") => Some(("failed", 1)),
            Some("aborted") => Some(("aborted", 3)),
            _ => None,
        };
        let Some((outcome, code)) = ended else {
            let status = runs::summarize_run(&path).status;
            output.diagnostic(format!(
                "run {} has not finished (it is {}), so it has no result yet; talaria workflow list shows its progress",
                dir.run_id().as_str(),
                status.as_str().replace('_', " ")
            ));
            return Err(1);
        };
        Ok(replay_finished(&dir, fold, outcome, code, &mut output))
    })();
    output.exit(code.unwrap_or_else(|code| code))
}
pub async fn run_child(run_dir: PathBuf, out: &mut dyn FnMut(&RunnerEvent)) -> RunExit {
    run_child_with_options(run_dir, ChildOptions::default(), out).await
}
#[derive(Default)]
pub struct ChildOptions {
    pub staffing: Option<PathBuf>,
    pub budget_tokens: Option<u64>,
    pub budget_usd: Option<f64>,
    pub workflows_dir: Option<PathBuf>,
    pub record: Option<PathBuf>,
    pub record_append: bool,
}

fn approved_review_table(
    dir: &RunDir,
    launch: &LaunchFile,
    options: &ChildOptions,
    start_lock: Option<&StartLock>,
) -> io::Result<StaffingTable> {
    let path = dir.path().join("staffing.toml");
    if options.staffing.as_deref() != Some(path.as_path()) || options.budget_usd.is_some() {
        return Err(io::Error::other(
            "expected the approved staffing and token budget",
        ));
    }
    let manifest = dir.manifest();
    let approval = &manifest.approval_policy["second_opinion"];
    let file = crate::untrusted_file::open_read_only(&path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || approval["staffing_bytes"].as_u64() != Some(metadata.len()) {
        return Err(io::Error::other("the approved staffing file changed"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.mode() & 0o777 != 0o600 || metadata.nlink() != 1 {
            return Err(io::Error::other(
                "the staffing file must be private to this run",
            ));
        }
    }
    let mut text = String::new();
    file.take(metadata.len().saturating_add(1))
        .read_to_string(&mut text)?;
    if review_approval(
        &launch.cwd,
        &manifest.args,
        &manifest.profile,
        options.budget_tokens,
        &text,
    )? != *approval
    {
        return Err(io::Error::other("the plan changed after approval"));
    }
    // Only the original detached child can run this plan. A later invocation of the
    // internal child command must not bypass the restriction on workflow resume.
    if (cfg!(unix) && (start_lock.is_none() || !crate::journal::start_lock_held(dir.path())?))
        || fs::metadata(dir.path().join("journal.jsonl"))?.len() != 0
    {
        return Err(io::Error::other(
            "confirm a new /second-opinion before starting again",
        ));
    }
    StaffingTable::parse(&text).map_err(io::Error::other)
}

pub async fn run_child_with_options(
    run_dir: PathBuf,
    options: ChildOptions,
    out: &mut dyn FnMut(&RunnerEvent),
) -> RunExit {
    // The process that launched this runner holds the run's start lock and passed it on as
    // standard input. It is taken over before anything else, so it is let go on every way out
    // of here: when the journal is open, or when the launch fails before that.
    #[cfg(unix)]
    let start_lock = StartLock::inherited(&run_dir);
    #[cfg(not(unix))]
    let start_lock = None;
    let mut output = Output::new(out);
    let result = async {
        let dir = RunDir::open(&run_dir).map_err(|e| {
            output.diagnostic(e.to_string());
            1
        })?;
        output.run_id = Some(dir.run_id().as_str().into());
        let mut launch =
            files::read_json::<LaunchFile>(&dir.path().join("launch.json")).map_err(|e| {
                output.diagnostic(e.to_string());
                1
            })?;
        if let Some(workflows_dir) = &options.workflows_dir {
            launch.workflows_dir = files::absolute(workflows_dir).map_err(|e| {
                output.diagnostic(e.to_string());
                2
            })?;
        }
        let (source, parsed) =
            stored_script(&dir, &dir.manifest().workflow.script_sha256, &mut output)?;
        let table = if is_second_opinion(&dir) {
            approved_review_table(&dir, &launch, &options, start_lock.as_ref()).map_err(|e| {
                output.diagnostic(format!("cannot verify /second-opinion staffing: {e}"));
                2
            })?
        } else {
            let charter = approved_tokens(&dir).is_some();
            staffing(options.staffing.as_deref(), charter, &mut output)?
        };
        let services = services::production_recording(
            options.record.as_deref(),
            &dir.manifest().profile,
            options.record_append,
        )
        .map_err(|e| {
            output.diagnostic(e);
            1
        })?;
        let budget = RunBudget::resolve(options.budget_tokens, options.budget_usd, &table);
        let roster = services
            .rosters
            .load(&dir.manifest().profile)
            .await
            .map_err(|e| {
                output.diagnostic(e.to_string());
                1
            })?;
        let snapshot = dir.manifest().roster.clone();
        let roster = session_roster(roster, Roster::session_model_in(&snapshot).as_ref());
        Ok(PreparedRun {
            dir,
            parsed,
            source,
            launch,
            services,
            preflight: Preflight {
                table,
                budget,
                roster,
                snapshot,
                // Whoever prepared the run has checked it.
                config: Ok(Value::Null),
            },
            restart_keys: Vec::new(),
            other_budget: None,
            seen_wishes: Default::default(),
            added: Vec::new(),
            start_lock,
        })
    }
    .await;
    match result {
        Ok(prepared) => {
            execute(
                prepared,
                Duration::from_secs(30),
                Duration::from_millis(250),
                true,
                &mut output,
            )
            .await
        }
        Err(code) => output.exit(code),
    }
}

/// Gives the id of the process, and what went wrong after it was there: the run goes on then, and
/// a second start would pay twice.
pub fn spawn_detached(
    mut prepared: PreparedRun,
    executable: &Path,
    extra_args: &[String],
) -> std::io::Result<(u32, Option<String>)> {
    use std::process::{Command, Stdio};
    prepared
        .services
        .finish_recording()
        .map_err(std::io::Error::other)?;
    let log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(prepared.dir.path().join("runner.log"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        log.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    // The child gets the run's start lock as its standard input and holds it until its journal
    // is open. The command keeps this process's copy of that file, so it lives only inside
    // this block: once the child exists, the lock is the child's alone, and a child that dies
    // frees it however long this process goes on.
    let mut child = {
        let mut command = Command::new(executable);
        if let Some(writer) = hermes_client::record::flight()
            && let Some(id) = writer.id()
        {
            command.env("TALARIA_PARENT_FLIGHT_ID", id);
        } else if std::env::args_os()
            .skip(1)
            .take_while(|arg| arg != "--")
            .any(|arg| arg == "--no-flight")
        {
            command.arg("--no-flight");
        }
        command
            .args(["workflow", "run", "--foreground-child", "--run-dir"])
            .arg(prepared.dir.path())
            .args(extra_args);
        if is_second_opinion(&prepared.dir) {
            let tokens = prepared
                .preflight
                .budget
                .tokens
                .ok_or_else(|| io::Error::other("missing /second-opinion token budget"))?;
            command
                .args(["--local", "--staffing"])
                .arg(prepared.dir.path().join("staffing.toml"))
                .arg("--budget-tokens")
                .arg(tokens.to_string());
            for key in crate::worktree::POINTS_ELSEWHERE {
                command.env_remove(key);
            }
            for key in ["GIT_CONFIG_COUNT", "GIT_CONFIG_PARAMETERS"] {
                command.env_remove(key);
            }
        }
        command
            .stdin(match prepared.start_lock.take() {
                Some(lock) => lock.into_stdin(),
                None => Stdio::null(),
            })
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log));
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x00000008 | 0x00000200);
        }
        command.spawn()?
    };
    let pid = child.id();
    let file = prepared.dir.path().join("runner.json");
    let mut note = || {
        let started_at_ms = files::now_ms();
        files::write_json(&file, &RunnerFile { pid, started_at_ms })?;
        if child.try_wait()?.is_some()
            && files::read_json::<RunnerFile>(&file).is_ok_and(|owner| owner.pid == pid)
        {
            files::remove(&file)?;
        }
        io::Result::Ok(())
    };
    let trouble = note().err().map(|error| {
        format!("the run was started as process {pid}, but that could not be written down: {error}")
    });
    Ok((pid, trouble))
}

enum Input {
    Engine(Box<EngineEvent>),
    Outcome(RunOutcome),
    Scheduler(Value),
    Notice(JournalNotice),
    Poll,
    Signal,
    Failure(String),
}
struct Tasks {
    handles: Vec<tokio::task::JoinHandle<()>>,
    cancel: tokio_util::sync::CancellationToken,
    forward: tokio::task::AbortHandle,
}
impl Drop for Tasks {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.forward.abort();
        for task in &self.handles {
            task.abort();
        }
    }
}

async fn execute(
    prepared: PreparedRun,
    settle_bound: Duration,
    receipt_poll: Duration,
    child: bool,
    output: &mut Output<'_>,
) -> RunExit {
    let result = execute_inner(prepared, settle_bound, receipt_poll, child, output).await;
    match result {
        Ok(code) => output.exit(code),
        Err(error) => {
            output.diagnostic(error);
            output.exit(1)
        }
    }
}
async fn execute_inner(
    prepared: PreparedRun,
    settle_bound: Duration,
    receipt_poll: Duration,
    child: bool,
    output: &mut Output<'_>,
) -> Result<i32, String> {
    let PreparedRun {
        dir,
        parsed,
        source,
        launch,
        services,
        preflight,
        restart_keys,
        other_budget,
        seen_wishes,
        added,
        start_lock,
    } = prepared;
    let (journal, _, warnings) = RunJournal::open_with_budget(dir, &source, other_budget)
        .await
        .map_err(|e| e.to_string())?;
    let _ = journal.seen_wishes.set(seen_wishes);
    // The journal's writer lock is held from here on, so the run lists as running.
    if let Some(lock) = start_lock {
        lock.release();
    }
    let journal = Arc::new(journal);
    let dir = journal.dir().clone();
    if child {
        files::remove_other_runner(dir.path()).map_err(|e| e.to_string())?;
    }
    for warning in warnings {
        output.diagnostic(format!("journal warning: {warning:?}"));
    }
    output.started(&dir);
    let (port, feed) = services.port(&dir.manifest().profile).await?;
    let records = control::read_records(dir.path()).map_err(|e| e.to_string())?;
    for target in control::stop_targets(&records).map_err(|e| e.to_string())? {
        // The durable backend handles a failed attachment through its recovery policy.
        let _ = port.attach(target.profile, target.session_id).await;
    }
    if !restart_keys.is_empty() {
        verify_restarts(&port, dir.path(), &restart_keys, settle_bound).await?;
        journal
            .request_restart_keys(&restart_keys)
            .await
            .map_err(|e| e.to_string())?;
        files::consume_restarts(dir.path(), &restart_keys).map_err(|e| e.to_string())?;
    }
    let prices = PriceBook::from_snapshot(&dir.manifest().roster);
    let prices = (added.iter()).fold(prices, |prices, (_, added)| prices.with(added));
    let has_token_budget = preflight.budget.tokens.is_some();
    let (scheduler, mut scheduler_events) = Scheduler::start(
        SchedulerConfig::from_table(
            &preflight.table,
            preflight.budget,
            &dir.manifest().profile,
            prices,
        ),
        services.rosters.clone(),
        dir.path().join("journal.jsonl"),
        services.clock.clone(),
    )
    .await
    .map_err(|e| e.to_string())?;
    if has_token_budget {
        // Hermes went on with these while nobody worked on the run, and says how far it got only
        // with the next request. Nothing is decided before that is known.
        let asked = control::stop_targets(&records).map_err(|e| e.to_string())?;
        let asked = asked.iter().map(|target| async {
            let used = port.used(&target.profile, &target.session_id).await;
            Some((&target.session_id, used?))
        });
        for (session_id, used) in futures::future::join_all(asked).await.into_iter().flatten() {
            scheduler.observe_usage(session_id, used);
        }
    }
    let gate = PausingGate::for_run(scheduler.clone(), dir.path());
    gate.set_paused(RunControl::pending(&dir).pause.is_some());
    let original_cwd = if is_second_opinion(&dir) {
        launch.cwd.clone()
    } else {
        files::read_json::<LaunchFile>(&dir.path().join("launch.json"))
            .map_err(|e| format!("cannot read launch.json: {e}"))?
            .cwd
    };
    // A run of an older version has none, and goes on with where `HEAD` is.
    let commit = dir.manifest().approval_policy["charter"]["commit"].as_str();
    let run_id = dir.run_id().as_str().into();
    let worktrees = GitWorktrees::new(dir.path().to_path_buf(), original_cwd, run_id);
    let worktrees = Arc::new(worktrees.starting_from(commit.map(str::to_owned)));
    // Without this the next landing finds the joined work only by a branch that anybody can delete.
    let _ = worktrees.hold_joined();
    let approved = dir.manifest().approval_policy["hivecode_plan"] == true;
    let kept = approved.then(|| Kept::of(dir.path(), dir.manifest().args.as_ref()));
    let defaults = LaunchDefaults {
        profile: dir.manifest().profile.clone(),
        cwd: launch.cwd.clone(),
        toolsets: Some(Vec::new()),
        worktrees: Some(Arc::new(Starts::new(worktrees.clone(), kept.flatten()))),
    };
    let for_config = StaffedLaunch::new(
        StaffingResolver::new(Arc::new(preflight.table.clone()), preflight.roster.clone()),
        ExplicitLaunch::new(LaunchDefaults {
            worktrees: Some(Arc::new(AnyFolder(dir.path().to_path_buf()))),
            ..defaults.clone()
        }),
    );
    let config = journal
        .engine_config(&for_config)
        .map_err(|e| e.to_string())?;
    let launch_resolver = StaffedLaunch::new(
        StaffingResolver::new(Arc::new(preflight.table), preflight.roster),
        ExplicitLaunch::new(defaults),
    );
    let backend = Arc::new(JournaledBackend::new(
        journal.clone(),
        port.clone(),
        SchemaTurnPolicy,
        launch_resolver,
        gate.clone(),
        RetryPolicy::default(),
    ));
    let (durable_tx, durable_rx) = mpsc::unbounded_channel();
    let forward = journal.forward_events(durable_rx);
    let mut notices = journal.notices();
    let check = parsed.meta.check.clone();
    let mut engine = engine::spawn(
        parsed,
        config,
        backend.clone(),
        Arc::new(
            FilesystemResolver::new(launch.workflows_dir, launch.script_dir).with_cwd(launch.cwd),
        ),
    );
    let cancel = engine.cancel.clone();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut tasks = Tasks {
        handles: Vec::new(),
        cancel: cancel.clone(),
        forward: forward.abort_handle(),
    };
    let input = tx.clone();
    tasks.handles.push(tokio::spawn(async move {
        while let Some(event) = engine.events.recv().await {
            if input.send(Input::Engine(Box::new(event))).is_err() {
                return;
            }
        }
        let message = match engine.outcome.await {
            Ok(outcome) => Input::Outcome(outcome),
            Err(e) => Input::Failure(e.to_string()),
        };
        let _ = input.send(message);
    }));
    let input = tx.clone();
    tasks.handles.push(tokio::spawn(async move {
        while let Some(event) = scheduler_events.0.recv().await {
            match serde_json::to_value(event) {
                Ok(event) => {
                    if input.send(Input::Scheduler(event)).is_err() {
                        return;
                    }
                }
                Err(e) => {
                    let _ = input.send(Input::Failure(e.to_string()));
                    return;
                }
            }
        }
    }));
    let input = tx.clone();
    tasks.handles.push(tokio::spawn(async move {
        loop {
            match notices.recv().await {
                Ok(notice) => {
                    if input.send(Input::Notice(notice)).is_err() {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return,
            }
        }
    }));
    let input = tx.clone();
    tasks.handles.push(tokio::spawn(async move {
        let mut ticks = tokio::time::interval(Duration::from_millis(250));
        loop {
            ticks.tick().await;
            if input.send(Input::Poll).is_err() {
                return;
            }
        }
    }));
    tasks.handles.push(signal_task(tx.clone()));
    tasks
        .handles
        .push(tokio::spawn(follow_sessions(feed, scheduler.clone())));
    let inputs = tx.downgrade();
    drop(tx);
    let mut labels = BTreeMap::<CallId, String>::new();
    // Calls that run in their own worktree: only theirs can name a branch their work was saved to.
    let mut isolated = BTreeSet::<CallId>::new();
    let mut engine_outcome = None;
    let mut stopping: Option<futures::future::BoxFuture<'static, Vec<String>>> = None;
    let mut stopped = None;
    let mut stop_requested = false;
    // The gate starts open; only a change is journaled, so script logs stay in view.
    let mut journaled_paused = false;
    // Calls the budget refused or stopped, the latest reason, and turns whose stop is in
    // flight or was sent.
    let (mut refused, mut budget_stopped) = (0_usize, 0_usize);
    // The turns of swarms. A failed one is the swarm's to deal with, so only a swarm that got
    // stuck counts as a failure of the run.
    let mut swarm_turns = BTreeSet::<CallId>::new();
    let mut stuck: Option<String> = None;
    // Why a swarm could not go on: a turn that no agent got, or work that could not be joined. The
    // run must stay one that a resume runs on.
    let mut broke: Option<FailureView> = None;
    let mut budget_reason: Option<String> = None;
    // Why the last swarm that the budget ended has no final answer.
    let mut no_answer: Option<String> = None;
    // What a swarm had when the budget ended it.
    let mut paused: Option<Value> = None;
    // Agents that failed or were cut short, for the final result.
    let (mut failed_agents, mut cut_short_agents) =
        (Vec::<AgentNote>::new(), Vec::<AgentNote>::new());
    let stop_sent = Arc::new(std::sync::Mutex::new(BTreeSet::<String>::new()));
    let outcome = loop {
        tokio::select! {
            unsettled=async {match stopping.as_mut(){Some(f)=>f.await,None=>std::future::pending().await}},if stopping.is_some()=>{stopped=Some(unsettled);stopping=None;},
            message=rx.recv()=>match message {
                Some(Input::Engine(event))=>{
                    let event=*event;
                    if durable_tx.send(event.clone()).is_err() {
                        // The forwarder ends early only on an error, which says what went wrong.
                        cancel.cancel();
                        return Err(match forward.await {
                            Ok(Err(error)) => error.to_string(),
                            _ => "journal event forwarder closed".into(),
                        });
                    }
                    match event {
                        EngineEvent::Phase{title,..}=>(output.out)(&RunnerEvent::Phase{title}),
                        EngineEvent::Log{message,..}=>(output.out)(&RunnerEvent::Log{message}),
                        EngineEvent::AgentStarted{request,..}=>{
                            if request.isolation==Some(crate::engine::Isolation::Worktree){isolated.insert(request.call_id.clone());}
                            if request.swarm.is_some(){swarm_turns.insert(request.call_id.clone());}
                            labels.insert(request.call_id,request.label.clone());
                            (output.out)(&RunnerEvent::AgentStarted{label:request.label,model:request.model.unwrap_or_else(||request.tier.map_or_else(||"profile default".into(),|tier|format!("tier:{tier}"))),provider:request.provider.unwrap_or_else(||"profile default".into())});
                        }
                        EngineEvent::AgentRefused{label,reason,..}=>{
                            refused+=1;
                            output.diagnostic(format!("agent {label} refused: {reason}"));
                            budget_reason=Some(reason);
                            (output.out)(&RunnerEvent::AgentFinished{label,state:"refused".into()});
                        }
                        EngineEvent::AgentFinished{call_id,outcome,..}=>{
                            let label=labels.remove(&call_id).unwrap_or_default();
                            let state=match outcome {OutcomeKind::Completed=>"completed",OutcomeKind::CutShort{steps,limit,saved_branch}=>{let reason=CutShort{steps,limit,saved_branch:None}.describe();let kept=saved_branch.as_ref().map(|b|format!("; its uncommitted work was saved to branch {b}")).unwrap_or_default();output.diagnostic(format!("agent {label}: {reason}; its reply was kept{kept}"));cut_short_agents.push(AgentNote{label:label.clone(),reason:reason.clone(),saved_branch});"cut short"},OutcomeKind::Failed{reason}=>{output.diagnostic(reason.clone());let saved_branch=crate::worktree::own_saved_branch_in(&reason,dir.run_id().as_str(),&call_id,isolated.contains(&call_id));if !swarm_turns.contains(&call_id){failed_agents.push(AgentNote{label:label.clone(),reason,saved_branch});}"failed"},OutcomeKind::Skipped=>"skipped",OutcomeKind::NotStarted{reason}=>{output.diagnostic(format!("agent {label} was not started: {reason}"));broke.get_or_insert_with(||FailureView{name:engine::NOT_STARTED.into(),message:engine::not_started(&label,&reason)});failed_agents.push(AgentNote{label:label.clone(),reason,saved_branch:None});"not started"},OutcomeKind::Stopped{reason}=>{budget_stopped+=1;output.diagnostic(format!("agent {label} stopped: {reason}"));budget_reason=Some(reason);"stopped"},OutcomeKind::Aborted=>"aborted",OutcomeKind::Abandoned=>"abandoned"};
                            (output.out)(&RunnerEvent::AgentFinished{label,state:state.into()});
                        }
                        EngineEvent::SwarmLanded{landed,..}=>{
                            if let Some(message)=landed.red_from_the_start() {
                                (output.out)(&RunnerEvent::Log{message});
                            }
                        }
                        EngineEvent::SwarmClosed{outcome:SwarmOutcome::Stuck,reason,..}=>{
                            let reason=format!("the swarm is stuck: {reason}");
                            output.diagnostic(&reason);
                            stuck=Some(reason);
                        }
                        EngineEvent::SwarmNotJoined{reason,..}=>{
                            output.diagnostic(&reason);
                            broke.get_or_insert_with(||FailureView{name:engine::NOT_JOINED.into(),message:reason});
                        }
                        EngineEvent::SwarmShare{calls,..}=>{
                            (output.out)(&RunnerEvent::Log{message:"swarm: only the part of the budget for the final answer is left, so the agents that still work are stopped".into()});
                            // Once that is on record, they are stopped with the next look, and it comes at once.
                            if let (Some(call),Some(input))=(calls.into_iter().next(),inputs.upgrade()) {
                                let journal=journal.clone();
                                tasks.handles.push(tokio::spawn(async move {
                                    if journal.until_stopped(&call).await.is_ok() {
                                        let _=input.send(Input::Poll);
                                    }
                                }));
                            }
                        }
                        EngineEvent::SwarmPaused{reason,no_answer:why,result,..}=>{
                            budget_reason=Some(reason);
                            no_answer=why;
                            paused=Some(result);
                        }
                        _=>{},
                    }
                }
                Some(Input::Outcome(outcome))=>{if !stop_requested{break outcome;}engine_outcome=Some(outcome);}
                Some(Input::Scheduler(event))=>{
                    if let Some(message)=budget_note(&event,||gate.budget_stop()) {
                        journal.record_engine_event(&EngineEvent::Log{message,workflow_path:vec![]}).await.map_err(|e| e.to_string())?;
                    }
                    if event["event"]=="budget_reached" && !stop_requested {
                        stop_turns(&port,dir.path(),&stop_sent,&mut tasks.handles,crate::journal::StopSource::Budget,None);
                    }
                    (output.out)(&RunnerEvent::Scheduler(event));
                }
                Some(Input::Notice(JournalNotice::NeedsOperator{key,label,attempt,episode,cause,detail,..}))=>(output.out)(&RunnerEvent::Parked{run_id:dir.run_id().as_str().into(),label,key,attempt,episode,cause:cause.as_str().into(),saved_branch:crate::worktree::saved_branch_in(&detail),reason:detail,choices:cause.choices().iter().map(|c|(*c).to_owned()).collect()}),
                Some(Input::Notice(JournalNotice::WaitingForReply{key,label,session_id}))=>(output.out)(&RunnerEvent::WaitingForReply{run_id:dir.run_id().as_str().into(),label,key,session_id}),
                Some(Input::Notice(JournalNotice::Warning(warning)))=>output.diagnostic(format!("journal warning: {warning:?}")),
                Some(Input::Notice(JournalNotice::RouteNote{message}))=>(output.out)(&RunnerEvent::Log{message}),
                Some(Input::Notice(_))=>{},
                Some(Input::Signal) if stop_requested=>{cancel.cancel();drop(durable_tx);forward.abort();return Ok(3);}
                Some(Input::Signal|Input::Poll)=>{
                    let signal=matches!(message,Some(Input::Signal));
                    let pending=RunControl::pending(&dir);gate.set_paused(stop_requested || pending.pause.is_some());
                    if gate.is_paused() != journaled_paused {
                        journal.record_engine_event(&EngineEvent::Log {
                            message: if gate.is_paused() { "runner: admission gate paused" } else { "runner: admission gate open" }.into(),
                            workflow_path: vec![],
                        }).await.map_err(|e| e.to_string())?;
                        journaled_paused = gate.is_paused();
                    }
                    if (signal||pending.stop.is_some()) && !stop_requested {
                        stop_requested = true;
                        gate.set_stopping();
                        gate.set_paused(true);
                        cancel.cancel();
                    }
                    // A turn admitted after the budget ran out is stopped on the next tick, and a
                    // stop the gateway did not confirm is sent again.
                    if !stop_requested && gate.budget_stop().is_some() {
                        stop_turns(&port,dir.path(),&stop_sent,&mut tasks.handles,crate::journal::StopSource::Budget,None);
                    }
                    if !stop_requested {
                        // Its call noted that it has to end, so whoever reads the end knows why.
                        for (source,stopped) in journal.stopped_keys().unwrap_or_default() {
                            stop_turns(&port,dir.path(),&stop_sent,&mut tasks.handles,source,Some(&stopped));
                        }
                    }
                }
                Some(Input::Failure(error))=>{cancel.cancel();return Err(error);}
                None=>return Err("runner input channel closed".into()),
            },
        }
        if stop_requested && engine_outcome.is_some() && stopping.is_none() && stopped.is_none() {
            backend.cancel_queued().await.map_err(|e| e.to_string())?;
            let port = port.clone();
            let journal = journal.clone();
            let path = dir.path().to_owned();
            stopping = Some(Box::pin(async move {
                settle_stop(port, journal, path, settle_bound, receipt_poll).await
            }));
        }
        if stopped.is_some() && engine_outcome.is_some() {
            break RunOutcome::Aborted {
                reason: "cancelled".into(),
            };
        }
    };
    cancel.cancel();
    drop(durable_tx);
    forward
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let exhausted = refused + budget_stopped > 0 || paused.is_some();
    let budget_reason = || match (gate.budget_stop(), no_answer) {
        (Some(stop), Some(why)) => Some(format!("{stop}; {why}")),
        (stop, _) => stop.or(budget_reason),
    };
    let mut file = match outcome {
        // The script returned, but not every agent it asked for ran to the end.
        RunOutcome::Completed { result } if exhausted => OutcomeFile {
            v: 1,
            outcome: "budget_exhausted".into(),
            // `parallel` makes null of a swarm that the budget ended.
            result: Some(match paused {
                Some(paused) if result.is_null() => paused,
                _ => result,
            }),
            reason: budget_reason(),
            ..OutcomeFile::default()
        },
        // The script caught the error of a swarm that could not go on. A resume only shows the result of a run that completed, so this one has failed.
        RunOutcome::Completed { result } if broke.is_some() => OutcomeFile {
            v: 1,
            outcome: "failed".into(),
            result: Some(result),
            error: broke,
            ..OutcomeFile::default()
        },
        // The script returned normally, but at least one agent failed or a swarm got stuck.
        RunOutcome::Completed { result } if stuck.is_some() || !failed_agents.is_empty() => {
            OutcomeFile {
                v: 1,
                outcome: "completed_with_failures".into(),
                result: Some(result),
                reason: stuck.or_else(|| {
                    Some(match failed_agents.len() {
                        1 => "1 agent failed".to_owned(),
                        n => format!("{n} agents failed"),
                    })
                }),
                ..OutcomeFile::default()
            }
        }
        RunOutcome::Completed { result } => OutcomeFile {
            v: 1,
            outcome: "completed".into(),
            result: Some(result),
            ..OutcomeFile::default()
        },
        // The script let the budget error end it: the run ended on its budget, with no result.
        RunOutcome::Failed { error } if exhausted && error.name == "BudgetExhaustedError" => {
            OutcomeFile {
                v: 1,
                outcome: "budget_exhausted".into(),
                result: paused,
                error: Some(FailureView {
                    name: error.name,
                    message: error.message,
                }),
                reason: budget_reason(),
                ..OutcomeFile::default()
            }
        }
        RunOutcome::Failed { error } => OutcomeFile {
            v: 1,
            outcome: "failed".into(),
            error: Some(FailureView {
                name: error.name,
                message: error.message,
            }),
            ..OutcomeFile::default()
        },
        RunOutcome::Aborted { reason } => {
            let reason = if let Some(unsettled) = stopped {
                for session in &unsettled {
                    output.diagnostic(format!(
                        "stop unconfirmed: session {session} still unsettled"
                    ));
                }
                if unsettled.is_empty() {
                    "stopped"
                } else {
                    "stopped-unconfirmed"
                }
                .to_owned()
            } else if reason.contains("operator") || reason.contains("abort") {
                "operator-abort".into()
            } else {
                reason
            };
            OutcomeFile {
                v: 1,
                outcome: "aborted".into(),
                reason: Some(reason),
                ..OutcomeFile::default()
            }
        }
    };
    file.failed_agents = failed_agents;
    file.cut_short_agents = cut_short_agents;
    // Edits an agent left behind stay visible: they are listed here, in the journal and in the
    // result file. Nothing is deleted.
    let records = control::read_records(dir.path()).map_err(|e| e.to_string())?;
    file.untracked_work = super::leftover::untracked_work(&records);
    let (run_path, run_id) = (dir.path().to_owned(), dir.run_id().as_str().to_owned());
    let turns = journal.swarm_turns().map_err(|e| e.to_string())?;
    let (leftover_edits, save_problems) = tokio::task::spawn_blocking(move || {
        super::leftover::leftover_folders(
            &records,
            &run_path,
            &run_id,
            &|call| turns.contains_key(call),
            &mut |call| {
                if *turns.get(call)? {
                    worktrees.why_it_stays(call)
                } else {
                    Some("its turn did not finish".into())
                }
            },
        )
    })
    .await
    .map_err(|e| e.to_string())?;
    file.leftover_edits = leftover_edits;
    let messages = save_problems
        .into_iter()
        .chain(file.leftover_edits.iter().map(super::leftover::describe))
        .collect::<Vec<_>>();
    for message in messages {
        journal
            .record_engine_event(&EngineEvent::Log {
                message: message.clone(),
                workflow_path: vec![],
            })
            .await
            .map_err(|e| e.to_string())?;
        (output.out)(&RunnerEvent::Log { message });
    }
    if dir.manifest().approval_policy["hivecode_plan"] == true && file.outcome != "aborted" {
        let stop = tokio_util::sync::CancellationToken::new();
        let (say, mut said) = mpsc::unbounded_channel();
        let run_dir = dir.path().to_owned();
        let mut work = Box::pin(joined_work::join_work(run_dir, check, stop.clone(), say));
        let mut ended = None;
        while ended.is_none() || !said.is_empty() {
            tokio::select! {
                biased;
                Some(said) = said.recv() => {
                    journal.record_engine_event(&said.event).await.map_err(|e| e.to_string())?;
                    drop(said.written);
                    (output.out)(&RunnerEvent::Log { message: said.text });
                }
                result = &mut work, if ended.is_none() => ended = Some(result),
                Some(input) = rx.recv() => {
                    let asked = || RunControl::pending(&dir).stop.is_some();
                    if matches!(input, Input::Signal) || matches!(input, Input::Poll) && asked() {
                        stop.cancel();
                    }
                }
            }
        }
        match ended.unwrap_or(Ok(None)) {
            Ok(work) => {
                let failure = work.as_ref().and_then(JoinedWork::failure);
                if let Some(why) = failure
                    && matches!(
                        file.outcome.as_str(),
                        "completed" | "completed_with_failures"
                    )
                {
                    file.outcome = "completed_with_failures".into();
                    let reason = file.reason.take().map(|reason| format!("{reason}; {why}"));
                    file.reason = reason.or(Some(why));
                }
                file.joined_work = work;
            }
            Err(joined_work::Stopped) => {
                file.outcome = "aborted".into();
                file.reason = Some("stopped".into());
                (file.result, file.error) = (None, None);
            }
        }
    }
    let kind = match file.outcome.as_str() {
        "completed" => RunOutcomeKind::Completed,
        "completed_with_failures" => RunOutcomeKind::CompletedWithFailures,
        "budget_exhausted" => RunOutcomeKind::BudgetExhausted,
        "failed" => RunOutcomeKind::Failed,
        _ => RunOutcomeKind::Aborted,
    };
    let stored = journal.finish_after(kind, |summary| {
        file.summary = serde_json::to_value(summary)?;
        file.finished_at_ms = files::now_ms();
        files::write_json(&dir.path().join("outcome.json"), &file)
    });
    stored.await.map_err(|e| e.to_string())?;
    files::clear_transient_controls(dir.path()).map_err(|e| e.to_string())?;
    files::remove_owned_runner(dir.path()).map_err(|e| e.to_string())?;
    let spend = SpendView::from_spend(scheduler.status().spend);
    services.finish_recording()?;
    (output.out)(&RunnerEvent::Finished {
        run_id: dir.run_id().as_str().into(),
        outcome: file.outcome.clone(),
        result: file.result,
        spend,
    });
    Ok(match file.outcome.as_str() {
        "completed" => 0,
        "budget_exhausted" => 4,
        // The script returned, so the result is printed, but an agent failed: a caller that
        // reads only the exit code must not take the run for a clean one.
        "completed_with_failures" => 5,
        "failed" => 1,
        _ => 3,
    })
}

/// Count each agent session's streamed usage toward the run's budget as it arrives, and tell the
/// scheduler which agents have begun.
async fn follow_sessions(mut feed: AgentFeedReceiver, scheduler: Scheduler) {
    while let Some(item) = feed.recv().await {
        let AgentFeedItem::Event {
            session_id, frame, ..
        } = item
        else {
            continue;
        };
        if frame.type_name().is_some_and(shows_work) {
            scheduler.has_begun(&session_id);
        }
        if let hermes_contract::events::Notification::SessionUsage(p) = frame.notification
            && let Some(reading) = Reading::from_payload(&p)
        {
            scheduler.observe_usage(&session_id, reading);
        }
    }
}
/// Whether an event of this kind only comes from an agent that has asked its model. `agent.step` is
/// the first one. The others are for a gateway that does not send it.
fn shows_work(event: &str) -> bool {
    use hermes_contract::events::AGENT_STEP;
    event == AGENT_STEP || matches!(event, "message.delta" | "tool.start" | "message.complete")
}
/// The journal line for a budget event the scheduler reported, if it needs one.
fn budget_note(event: &Value, stop: impl FnOnce() -> Option<String>) -> Option<String> {
    match event["event"].as_str()? {
        "budget_reached" => Some(format!(
            "budget: {}; no new agents start and running agents are being stopped",
            stop().unwrap_or_else(|| "budget reached".into())
        )),
        "usage_unmetered" => Some(format!(
            "budget: agent {} streamed no token usage before its turn settled; its tokens count only when its turns settle",
            event["label"].as_str().unwrap_or_default()
        )),
        _ => None,
    }
}
/// Interrupt every admitted turn, or those of the calls with these keys, through the same stop the
/// operator's stop uses. The turns settle as stopped by `source`. `sent` holds the admissions
/// with a stop in flight or confirmed; a stop the gateway did not confirm leaves the set, so
/// the next tick sends it again while the turn is still admitted.
fn stop_turns(
    port: &HermesPort,
    dir: &Path,
    sent: &Arc<std::sync::Mutex<BTreeSet<String>>>,
    handles: &mut Vec<tokio::task::JoinHandle<()>>,
    source: crate::journal::StopSource,
    only: Option<&BTreeSet<String>>,
) {
    let Ok(targets) = control::read_records(dir)
        .map_err(|e| e.to_string())
        .and_then(|records| control::stop_targets(&records).map_err(|e| e.to_string()))
    else {
        return;
    };
    handles.retain(|handle| !handle.is_finished());
    let is_meant =
        |target: &control::StopTarget| only.is_none_or(|keys| keys.contains(&target.key));
    for target in targets.into_iter().filter(is_meant) {
        let fresh = sent
            .lock()
            .is_ok_and(|mut set| set.insert(target.admission_id.clone()));
        if fresh {
            // The note goes first, so a settlement a later execution reads still names the source.
            let noted = note_runner_stop(dir, &target, source);
            let (port, sent, dir) = (port.clone(), sent.clone(), dir.to_owned());
            handles.push(tokio::spawn(async move {
                // `NotRunning` can also mean the port has no receipt yet for a reattached turn.
                let stopped = port.stop(&target.profile, &target.session_id).await;
                if stopped != StopResult::Sent {
                    // A stop known not to have gone out must not claim the next settlement;
                    // the next tick writes the note again before it tries again. An unknown
                    // answer may still have reached Hermes, so its note stays.
                    if noted && stopped == StopResult::NotRunning {
                        clear_runner_stop(&dir, &target.key);
                    }
                    if let Ok(mut set) = sent.lock() {
                        set.remove(&target.admission_id);
                    }
                }
            }));
        }
    }
}

async fn verify_restarts(
    port: &HermesPort,
    path: &Path,
    keys: &[String],
    bound: Duration,
) -> Result<(), String> {
    let records = control::read_records(path).map_err(|e| e.to_string())?;
    for target in control::restart_targets(&records, keys)? {
        let receipt = tokio::time::timeout(bound, async {
            port.attach(target.profile.clone(), target.session_id.clone())
                .await?;
            port.receipt(target.profile, target.session_id, target.admission_id)
                .await
        })
        .await
        .map_err(|_| format!("restart for {} could not confirm settlement", target.key))?
        .map_err(|e| e.to_string())?;
        if receipt.status != AdmissionState::Terminal {
            return Err(format!(
                "restart for {} requires stopping and settling its running admission first",
                target.key
            ));
        }
    }
    Ok(())
}

async fn settle_stop(
    port: HermesPort,
    journal: Arc<RunJournal>,
    path: PathBuf,
    bound: Duration,
    poll: Duration,
) -> Vec<String> {
    let (targets, mut uncertain) = match control::read_records(&path).and_then(|r| {
        control::stop_targets(&r)
            .and_then(|targets| control::uncertain_calls(&r).map(|uncertain| (targets, uncertain)))
            .map_err(|e| crate::journal::JournalError::Io(std::io::Error::other(e)))
    }) {
        Ok(t) => t,
        Err(e) => return vec![format!("journal unavailable: {e}")],
    };
    let deadline = tokio::time::Instant::now() + bound;
    // The sessions whose stop is confirmed and journaled are ended in Hermes while the others
    // are still being confirmed, so a gateway that does not answer one end holds up nothing
    // else. Each end gives up at the stop's deadline.
    let mut ending = tokio::task::JoinSet::new();
    let mut pending = Vec::new();
    for target in targets {
        let attached = tokio::time::timeout_at(
            deadline,
            port.attach(target.profile.clone(), target.session_id.clone()),
        )
        .await;
        if !matches!(attached, Ok(Ok(()))) {
            // No stop goes out for this turn, so it gets no note: a later stop of that turn
            // by a person must park the call, not fail it as the run's.
            pending.push(target);
            continue;
        }
        // Each note goes before its stop, so a settlement that only a later execution reads
        // is still the run's stop and does not park.
        let noted = note_runner_stop(&path, &target, crate::journal::StopSource::RunStop);
        let stopped =
            tokio::time::timeout_at(deadline, port.stop(&target.profile, &target.session_id)).await;
        // A stop known not to have gone out leaves no note. An unknown answer, or one cut off
        // by the deadline, may still have reached Hermes, so its note stays.
        if noted && matches!(stopped, Ok(StopResult::NotRunning)) {
            clear_runner_stop(&path, &target.key);
        }
        pending.push(target);
    }
    while !pending.is_empty() && tokio::time::Instant::now() < deadline {
        let mut remaining = Vec::new();
        for target in pending {
            let poll_deadline = (tokio::time::Instant::now() + poll).min(deadline);
            let result = tokio::time::timeout_at(
                poll_deadline,
                port.receipt(
                    target.profile.clone(),
                    target.session_id.clone(),
                    target.admission_id.clone(),
                ),
            )
            .await;
            match result {
                Ok(Ok(receipt)) if receipt.status == AdmissionState::Terminal => {
                    if journal
                        .append(run_stop_settlement(
                            &target.key,
                            target.attempt,
                            target.turn,
                            receipt,
                        ))
                        .await
                        .is_ok()
                    {
                        // The settlement names the run's stop itself; its note is used up.
                        let _ = journal.dir().clear_agent_stop(&target.key);
                        // Only now, with the stop on disk, is the session ended. A settlement
                        // that could not be written ends nothing, and neither does a stop
                        // that was not confirmed: a later resume still has to read that turn.
                        let (journal, port) = (journal.clone(), port.clone());
                        ending.spawn(async move {
                            crate::journal::end_session_or_note(
                                &journal,
                                &port,
                                target.profile,
                                target.session_id,
                                deadline,
                            )
                            .await;
                        });
                    }
                }
                _ => remaining.push(target),
            }
        }
        pending = remaining;
        if !pending.is_empty() {
            tokio::time::sleep_until((tokio::time::Instant::now() + poll).min(deadline)).await;
        }
    }
    // Every end has answered, been refused or run out of time before the caller closes the
    // journal, so a note about one that failed is still written.
    while ending.join_next().await.is_some() {}
    uncertain.extend(pending.into_iter().map(|t| t.session_id));
    uncertain
}
/// Leave the durable note that the runner is about to stop `target`'s turn. A note that cannot
/// be written leaves the stop unattributed: a later execution then parks the agent for the
/// operator, which loses nothing.
/// Returns whether this call wrote the note; `false` when an earlier note for the same turn was kept.
fn note_runner_stop(
    run_dir: &Path,
    target: &control::StopTarget,
    source: crate::journal::StopSource,
) -> bool {
    let Ok(dir) = RunDir::open(run_dir) else {
        return false;
    };
    let turn = crate::journal::StopTurn {
        attempt: target.attempt,
        turn: target.turn,
        admission_id: Some(target.admission_id.clone()),
    };
    dir.note_stop_if_new(&target.key, source, &turn, files::now_ms())
        .unwrap_or(false)
}
/// Remove the note for a stop the runner meant to send but did not. Only a note this stop
/// wrote itself is removed; see `note_runner_stop`.
fn clear_runner_stop(run_dir: &Path, key: &str) {
    if let Ok(dir) = RunDir::open(run_dir) {
        let _ = dir.clear_agent_stop(key);
    }
}
/// A turn the run's stop settled, marked as stopped by the runner when it ended stopped, so a
/// later resume fails it as part of the stop instead of parking it for the operator.
fn run_stop_settlement(
    key: &str,
    attempt: u32,
    turn: u32,
    receipt: crate::journal::Receipt,
) -> crate::journal::Record {
    let mut record = crate::journal::settled_record(key, attempt, turn, receipt);
    if let crate::journal::Record::TurnSettled {
        outcome,
        result_meta,
        ..
    } = &mut record
        && crate::journal::stopped_outcome(outcome)
        && let Some(meta) = result_meta.as_object_mut()
    {
        meta.insert(
            crate::journal::STOPPED_BY.into(),
            crate::journal::StopSource::RunStop.as_str().into(),
        );
    }
    record
}
fn signal_task(sender: mpsc::UnboundedSender<Input>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            let (Ok(mut interrupt), Ok(mut terminate), Ok(mut hangup)) = (
                signal(SignalKind::interrupt()),
                signal(SignalKind::terminate()),
                signal(SignalKind::hangup()),
            ) else {
                return;
            };
            loop {
                tokio::select! {
                    value = interrupt.recv() => if value.is_none() { return; },
                    value = terminate.recv() => if value.is_none() { return; },
                    _ = hangup.recv() => continue,
                }
                if sender.send(Input::Signal).is_err() {
                    return;
                }
            }
        }
        #[cfg(not(unix))]
        loop {
            if tokio::signal::ctrl_c().await.is_err() || sender.send(Input::Signal).is_err() {
                return;
            }
        }
    })
}

#[cfg(test)]
mod second_opinion_tests {
    use super::*;

    #[test]
    fn explicit_missing_staffing_is_an_error_even_when_the_default_is_optional() {
        let home = tempfile::tempdir().unwrap();
        let path = StaffingTable::default_path(home.path());
        assert!(StaffingTable::load(&path).unwrap().tiers.is_empty());
        let mut ignore = |_: &RunnerEvent| {};
        let mut output = Output::new(&mut ignore);
        assert_eq!(staffing(Some(&path), false, &mut output).unwrap_err(), 2);
        assert!(output.problems[0].contains(path.to_str().unwrap()));
    }

    #[test]
    fn review_staffing_is_created_exclusively() {
        let run = tempfile::tempdir().unwrap();
        let path = run.path().join("staffing.toml");
        fs::write(&path, "already here").unwrap();
        let error = write_review_staffing(run.path(), "replacement").unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(path).unwrap(), "already here");
    }
}
