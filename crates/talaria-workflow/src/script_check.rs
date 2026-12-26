//! Check a workflow script before a run: no gateway, no agent, no spend.
//!
//! What it checks, in order, stopping at the first stage that cannot continue:
//!
//! 1. the `meta` block and the script's imports, by the same parser a run uses;
//! 2. JavaScript syntax, by compiling the body in the same wrapper a run uses without calling it;
//! 3. a probe: the script runs against stand-in agents that answer instantly with made-up
//!    values shaped like the call's `schema`. The probe finds options the engine refuses, a
//!    provider named without a model, a tier the staffing table lacks, nested workflows that do
//!    not resolve or compile, and use of `Date.now()` or `Math.random()`. A swarm's charter and
//!    the tiers of its roles are checked the same way; its coordinator answers `done` at once.
//!
//! What it cannot check: anything that depends on real agent answers, models and providers
//! (they need the gateway's roster), whether agents will succeed, or code the probe never
//! reaches because a stand-in answer sent the script down another branch. A refusal raised
//! inside `parallel()` or `pipeline()` is turned into a `null` result by those functions, so
//! the probe cannot see it either.

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures::future::BoxFuture;
use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    engine::{
        self, AgentBackend, AgentOutcome, AgentRequest, BudgetSnapshot, EngineConfig, EngineEvent,
        ParsedScript, RunOutcome, ScriptError,
    },
    runner::FilesystemResolver,
    staffing::{StaffingTable, max_turns_lines, script_routes},
};

/// Errors a script author caused and a run would hit regardless of what the agents answer.
const DEFINITE_FAILURES: &[&str] = &[
    "WorkflowOptionError",
    "SchemaError",
    "DeterminismError",
    "ItemLimitError",
    "NestedWorkflowError",
    "WorkflowScriptError",
    "WorkflowNotFoundError",
];

#[derive(Clone, Debug)]
pub struct CheckOptions {
    pub args: Option<Value>,
    /// Where `workflow("name")` finds named workflows.
    pub workflows_dir: PathBuf,
    /// Where `workflow({scriptPath})` looks first.
    pub script_dir: PathBuf,
    /// Where `workflow({scriptPath})` looks second.
    pub cwd: PathBuf,
    pub staffing: StaffingTable,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Finding {
    /// `input`, `meta`, `import`, `syntax`, `option`, `route`, `probe`, or `files` or `check` for a
    /// Hyper plan.
    pub kind: &'static str,
    pub message: String,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

/// A model and provider a call names, as the script spells them. Not checked against any roster.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NamedRoute {
    pub line: u32,
    pub model: String,
    pub provider: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Probe {
    pub ran: bool,
    /// `completed`, `failed`, `aborted` or `skipped`.
    pub outcome: &'static str,
    /// How many agent calls the probe reached; none of them was run.
    pub agent_calls: u32,
    /// The distinct tiers the reached calls named.
    pub tiers: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CheckReport {
    pub version: u32,
    /// Hash of the exact draft that passed the plan check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_revision: Option<String>,
    /// The command that plan runs on the joined work, as it would run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_check: Option<String>,
    /// Hash of the exact swarm charter that passed the check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charter_revision: Option<String>,
    pub ok: bool,
    pub name: Option<String>,
    pub description: Option<String>,
    /// The phases the trial run reached, in the order it reached them. A phase the script declares
    /// in `meta.phases` but the trial run never reached is not listed; a warning names it.
    pub phases: Vec<String>,
    pub errors: Vec<Finding>,
    pub warnings: Vec<Finding>,
    pub named_routes: Vec<NamedRoute>,
    pub probe: Probe,
}

impl CheckReport {
    fn new() -> Self {
        Self {
            version: 1,
            plan_revision: None,
            plan_check: None,
            charter_revision: None,
            ok: false,
            name: None,
            description: None,
            phases: Vec::new(),
            errors: Vec::new(),
            warnings: Vec::new(),
            named_routes: Vec::new(),
            probe: Probe {
                ran: false,
                outcome: "skipped",
                agent_calls: 0,
                tiers: Vec::new(),
            },
        }
    }
    fn finish(mut self) -> Self {
        self.ok = self.errors.is_empty();
        self
    }
}

const STAND_IN: &str = "stand-in answer";
/// How long a run's start waits for the trial run of a script that opens a swarm.
const TRIAL_TIME: Duration = Duration::from_secs(10);

/// A stand-in for an agent's answer: a value shaped like `schema`, or a short sentence.
fn stand_in(schema: Option<&Value>) -> Value {
    let Some(schema) = schema else {
        return json!(STAND_IN);
    };
    // A field the script branches on lists its allowed words with `enum`: answer with the first
    // one, so the script's usual path runs further than a made-up sentence would take it.
    if let Some(first) = schema["enum"].as_array().and_then(|values| values.first()) {
        return first.clone();
    }
    if let Some(value) = schema.get("const") {
        return value.clone();
    }
    match schema["type"].as_str() {
        Some("object") => Value::Object(
            schema["properties"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(key, child)| (key.clone(), stand_in(Some(child))))
                .collect(),
        ),
        Some("array") => json!([stand_in(Some(&schema["items"]))]),
        Some("number" | "integer") => json!(1),
        Some("boolean") => json!(true),
        Some("null") => Value::Null,
        _ => json!(STAND_IN),
    }
}

#[derive(Clone, Default)]
struct StandInBackend {
    calls: Arc<Mutex<Vec<AgentRequest>>>,
    /// One call for each role of each swarm that was opened.
    roles: Arc<Mutex<Vec<AgentRequest>>>,
    budget: BudgetSnapshot,
}
impl AgentBackend for StandInBackend {
    fn run_agent(&self, request: AgentRequest) -> BoxFuture<'static, AgentOutcome> {
        let value = if request.swarm.is_some() {
            json!({"plan": STAND_IN, "done": true, "answer": STAND_IN})
        } else {
            stand_in(request.schema.as_ref())
        };
        if let Ok(mut calls) = self.calls.lock() {
            calls.push(request);
        }
        Box::pin(async move {
            tokio::task::yield_now().await;
            AgentOutcome::Completed(value)
        })
    }
    fn budget(&self) -> BudgetSnapshot {
        self.budget
    }
    fn admit_swarm(&self, routes: &[AgentRequest]) -> Result<(), String> {
        if let Ok(mut roles) = self.roles.lock() {
            roles.extend_from_slice(routes);
        }
        Ok(())
    }
    fn swarm_start(&self) -> Result<String, String> {
        Ok(STAND_IN.into())
    }
}

/// What a trial run shows of the swarms a script opens.
#[derive(Default)]
pub(crate) struct SwarmTrial {
    /// One call for each role whose route the script itself names.
    pub roles: Vec<AgentRequest>,
    /// Why the options of a swarm were refused. Only said when no agent answered before it,
    /// because a real answer could have given other options than a stand-in does.
    pub refused: Option<String>,
}

/// Run a script against stand-in agents to find its swarms before anything is paid for.
pub(crate) async fn try_swarms(
    parsed: ParsedScript,
    args: Option<Value>,
    budget: BudgetSnapshot,
    resolver: FilesystemResolver,
) -> SwarmTrial {
    let backend = StandInBackend {
        budget,
        ..StandInBackend::default()
    };
    let mut config = EngineConfig::new("check", 0, 0);
    config.args = args;
    let handle = engine::spawn(
        parsed,
        config,
        Arc::new(backend.clone()),
        Arc::new(resolver),
    );
    // A script that loops until an agent says the right words never ends here.
    let outcome = tokio::time::timeout(TRIAL_TIME, handle.outcome).await;
    handle.cancel.cancel();
    let refused = match outcome {
        Ok(Ok(RunOutcome::Failed { error })) if error.message.starts_with("swarm(): ") => {
            let unaided = backend.calls.lock().is_ok_and(|calls| calls.is_empty());
            unaided.then_some(error.message)
        }
        _ => None,
    };
    let mut roles = backend
        .roles
        .lock()
        .map(|roles| roles.clone())
        .unwrap_or_default();
    roles.retain(|role| {
        ![&role.tier, &role.model, &role.provider]
            .into_iter()
            .flatten()
            .any(|name| name.contains(STAND_IN))
    });
    SwarmTrial { roles, refused }
}

fn finding(
    kind: &'static str,
    message: impl Into<String>,
    at: (Option<u32>, Option<u32>),
) -> Finding {
    Finding {
        kind,
        message: message.into(),
        line: at.0,
        column: at.1,
    }
}

/// Problems the staffing table alone settles for a call the probe reached.
fn route_problems(call: &AgentRequest, table: &StaffingTable) -> Option<String> {
    if call.model.is_some() {
        return None;
    }
    if let Some(provider) = &call.provider {
        return Some(format!(
            "agent \"{}\": provider '{provider}' needs a model; to move a tier to another provider, edit staffing.toml",
            call.label
        ));
    }
    let tier = call.tier.as_ref()?;
    if table.tiers.contains_key(tier) {
        return None;
    }
    Some(if table.tiers.is_empty() {
        format!(
            "agent \"{}\": tier '{tier}' needs a staffing table, and none defines any tier",
            call.label
        )
    } else {
        format!(
            "agent \"{}\": tier '{tier}' is not in the staffing table; defined tiers: {}",
            call.label,
            table.tiers.keys().cloned().collect::<Vec<_>>().join(", ")
        )
    })
}

/// A report for input the check could not even start on: an unreadable file, bad arguments
/// JSON, or a staffing table that does not load.
pub fn input_problem(message: impl Into<String>) -> CheckReport {
    input_problems(vec![message.into()])
}

/// [`input_problem`] for several of them.
pub fn input_problems(messages: Vec<String>) -> CheckReport {
    let mut report = CheckReport::new();
    let findings = messages
        .into_iter()
        .map(|message| finding("input", message, (None, None)));
    report.errors.extend(findings);
    report.finish()
}

pub async fn check_script(source: &str, options: &CheckOptions) -> CheckReport {
    let mut report = CheckReport::new();
    let parsed = match engine::parse_script(source) {
        Ok(parsed) => parsed,
        Err(error) => {
            let (kind, at) = match &error {
                ScriptError::MetaMissing { line } => ("meta", (Some(*line), None)),
                ScriptError::MetaNotLiteral { line, column, .. } => {
                    ("meta", (Some(*line), Some(*column)))
                }
                ScriptError::MetaField { .. } => ("meta", (None, None)),
                ScriptError::ImportNotAllowed { line, column } => {
                    ("import", (Some(*line), Some(*column)))
                }
            };
            report.errors.push(finding(kind, error.to_string(), at));
            return report.finish();
        }
    };
    report.name = Some(parsed.meta.name.clone());
    report.description = Some(parsed.meta.description.clone());
    let declared_phases: Vec<String> = parsed.meta.phases.iter().map(|p| p.title.clone()).collect();
    let max_turns_lines = max_turns_lines(&parsed.body);
    let calls_phase = parsed.body.contains("phase(");
    for warning in &parsed.warnings {
        report
            .warnings
            .push(finding("meta", warning.clone(), (None, None)));
    }
    report.named_routes = script_routes(&parsed.body)
        .into_iter()
        .map(|r| NamedRoute {
            line: r.line,
            model: r.model,
            provider: r.provider,
        })
        .collect();
    if let Err(issue) = engine::check_syntax(&parsed).await {
        report
            .errors
            .push(finding("syntax", issue.message, (issue.line, issue.column)));
        return report.finish();
    }

    let backend = StandInBackend::default();
    let mut config = EngineConfig::new("check", 0, 0);
    config.args = options.args.clone();
    let resolver = Arc::new(
        FilesystemResolver::new(options.workflows_dir.clone(), options.script_dir.clone())
            .with_cwd(options.cwd.clone()),
    );
    let handle = engine::spawn(parsed, config, Arc::new(backend.clone()), resolver);
    let outcome = handle.outcome.await;
    let mut events = handle.events;
    // The trial run has ended, so every event it sent is already queued.
    while let Ok(event) = events.try_recv() {
        if let EngineEvent::Phase {
            title,
            workflow_path,
        } = event
            && workflow_path.is_empty()
            && !report.phases.contains(&title)
        {
            report.phases.push(title);
        }
    }
    report.probe.ran = true;
    match outcome {
        Ok(RunOutcome::Completed { .. }) => report.probe.outcome = "completed",
        Ok(RunOutcome::Failed { error }) => {
            report.probe.outcome = "failed";
            let definite = DEFINITE_FAILURES.contains(&error.name.as_str());
            let at = (error.line, error.column);
            if definite {
                report.errors.push(finding(
                    "option",
                    format!("{}: {}", error.name, error.message),
                    at,
                ));
            } else {
                report.warnings.push(finding(
                    "probe",
                    format!(
                        "the probe run stopped with {}: {}. The probe uses the --args you gave and made-up agent answers, so a real run may not stop here",
                        error.name, error.message
                    ),
                    at,
                ));
            }
        }
        Ok(RunOutcome::Aborted { reason }) => {
            report.probe.outcome = "aborted";
            report.warnings.push(finding(
                "probe",
                format!("the probe run was aborted: {reason}"),
                (None, None),
            ));
        }
        Err(_) => {
            report.probe.outcome = "aborted";
            report.warnings.push(finding(
                "probe",
                "the probe worker stopped before it finished",
                (None, None),
            ));
        }
    }
    let calls = backend.calls.lock().map(|c| c.clone()).unwrap_or_default();
    let roles = backend.roles.lock().map(|r| r.clone()).unwrap_or_default();
    report.probe.agent_calls = u32::try_from(calls.len()).unwrap_or(u32::MAX);
    report.probe.tiers = calls
        .iter()
        .chain(&roles)
        .filter_map(|c| c.tier.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut seen = BTreeSet::new();
    // A swarm's turns take the route of their role, so the role alone is judged.
    for call in calls.iter().filter(|c| c.swarm.is_none()).chain(&roles) {
        if let Some(problem) = route_problems(call, &options.staffing)
            && seen.insert(problem.clone())
        {
            report.errors.push(finding("route", problem, (None, None)));
        }
    }
    // A nested workflow has phases of its own; only the top-level script's calls count here.
    for call in calls.iter().filter(|call| call.workflow_path.is_empty()) {
        if let Some(phase) = &call.phase
            && !report.phases.contains(phase)
        {
            report.phases.push(phase.clone());
        }
    }
    if calls_phase || !report.phases.is_empty() {
        warn_unexercised_phases(&mut report, &declared_phases);
    }
    warn_max_turns(&mut report, &calls, &max_turns_lines);
    report.finish()
}

/// A trial run that returned early leaves later phases untested. Say so, instead of letting the
/// declared phase list read as if the probe had covered all of it.
fn warn_unexercised_phases(report: &mut CheckReport, declared: &[String]) {
    if !report.probe.ran || report.errors.iter().any(|e| e.kind == "option") {
        return;
    }
    let missed: Vec<&str> = declared
        .iter()
        .filter(|title| !report.phases.contains(title))
        .map(String::as_str)
        .collect();
    if missed.is_empty() {
        return;
    }
    let (verb, place) = match (report.probe.outcome, report.phases.last()) {
        ("completed", Some(last)) => ("returned", format!("at phase {last}")),
        ("completed", None) => ("returned", "before its first phase".to_owned()),
        (_, Some(last)) => ("stopped", format!("at phase {last}")),
        (_, None) => ("stopped", "before its first phase".to_owned()),
    };
    let (noun, were) = if missed.len() == 1 {
        ("phase", "was")
    } else {
        ("phases", "were")
    };
    report.warnings.push(finding(
        "probe",
        format!(
            "the trial run {verb} {place}; {noun} {} {were} not exercised. The trial run answers every agent with made-up values, so a real run may go further",
            missed.join(", ")
        ),
        (None, None),
    ));
}

/// A step cap stops an agent between tool calls: it cannot commit its work or report. Warn, never
/// refuse; the script is still valid.
fn warn_max_turns(report: &mut CheckReport, calls: &[AgentRequest], lines: &[u32]) {
    let labels: Vec<String> = calls
        .iter()
        .filter(|call| call.max_turns.is_some())
        .map(|call| format!("\"{}\"", call.label))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let first_line = lines.first().copied();
    let advice = "A step cap can stop an agent before it commits its work or reports, and the run ends with its work unfinished. Leave maxTurns out: the token budget is the only limit";
    if !labels.is_empty() {
        report.warnings.push(finding(
            "option",
            format!("maxTurns is set on agent {}. {advice}", labels.join(", ")),
            (first_line, None),
        ));
    } else if let Some(line) = first_line {
        report.warnings.push(finding(
            "option",
            format!(
                "the script writes maxTurns at line {line}; no agent call the trial run made had it set. {advice}"
            ),
            (Some(line), None),
        ));
    }
}
