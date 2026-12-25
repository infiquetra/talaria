//! `talaria workflow check`: judge a script before a run, without the gateway or any agent.
use std::{fs, path::PathBuf};

use clap::Args;
use serde_json::Value;
use talaria_workflow::{
    builtins::{ScriptArg, get, resolve_script_arg},
    hivecode_plan::{HivecodePlan, shown_command},
    runner,
    script_check::{self, CheckOptions, CheckReport, Finding},
    staffing::{self, StaffingTable},
    swarm::charter::file::is_charter_path,
};

use crate::{args::required_path, workflow::safe};

#[derive(Clone, Debug, Args)]
pub struct CheckArgs {
    /// The script to check: a file path, or the name of an installed or built-in workflow. Also a
    /// .plan.json or a .charter.json file.
    #[arg(value_name = "SCRIPT", value_parser = required_path)]
    pub script: PathBuf,
    /// Print one JSON object (`version`, `ok`, `errors`, `warnings`, `probe`; for a Hyper plan also
    /// `plan_revision` and `plan_check`) instead of text.
    #[arg(long)]
    pub json: bool,
    /// The JSON the script would receive as `args`, as `run --args` takes it.
    #[arg(long, conflicts_with = "args_file")]
    pub args: Option<String>,
    /// A file holding the JSON the script would receive as `args`.
    #[arg(long, value_parser = required_path)]
    pub args_file: Option<PathBuf>,
    /// The staffing table to check tier names against; defaults to the one `run` reads.
    #[arg(long, value_parser = required_path)]
    pub staffing: Option<PathBuf>,
    /// The run's working folder: `workflow({scriptPath})` falls back to it, as it does for `run
    /// --cwd`. Defaults to the current folder.
    #[arg(long, value_parser = required_path)]
    pub cwd: Option<PathBuf>,
    /// Where named workflows are found; defaults to the one `run` reads.
    #[arg(long, value_parser = required_path)]
    pub workflows_dir: Option<PathBuf>,
}

fn location(finding: &Finding) -> String {
    match (finding.line, finding.column) {
        (Some(line), Some(column)) => format!(" at line {line}, column {column}"),
        (Some(line), None) => format!(" at line {line}"),
        _ => String::new(),
    }
}

fn plural(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

pub fn render_text(script: &str, report: &CheckReport) -> String {
    let mut text = String::new();
    for (label, findings) in [("error", &report.errors), ("warning", &report.warnings)] {
        for finding in findings {
            text.push_str(&format!(
                "{label} ({}){}: {}\n",
                finding.kind,
                location(finding),
                safe(&finding.message)
            ));
        }
    }
    if report.ok {
        let warnings = if report.warnings.is_empty() {
            String::new()
        } else {
            format!(" ({})", plural(report.warnings.len(), "warning"))
        };
        text.push_str(&format!(
            "ok: {} is acceptable{warnings}\n",
            safe(report.name.as_deref().unwrap_or(script))
        ));
    } else {
        text.push_str(&format!(
            "not acceptable: {} in {}\n",
            plural(report.errors.len(), "error"),
            safe(script)
        ));
    }
    if report.probe.ran {
        text.push_str(&format!(
            "probe: {} with stand-in agent answers; reached {}; none was run\n",
            report.probe.outcome,
            plural(report.probe.agent_calls as usize, "agent call")
        ));
    }
    if report.ok {
        text.push_str("not checked: real agent answers, whether models and providers exist (that needs the gateway), and code the probe did not reach\n");
    }
    text
}

fn read_input(
    args: &CheckArgs,
    workflows_dir: &std::path::Path,
) -> Result<(String, PathBuf), String> {
    let name = args.script.to_string_lossy();
    match resolve_script_arg(&name, workflows_dir)? {
        ScriptArg::Path(path) | ScriptArg::Named { path, .. } => fs::read_to_string(&path)
            .map(|source| (source, path.clone()))
            .map_err(|e| format!("cannot read workflow script {}: {e}", path.display())),
        ScriptArg::MissingBuiltin { name, path } => get(&name)
            .map(|builtin| (builtin.source.to_owned(), path))
            .ok_or_else(|| format!("built-in workflow '{name}' is unknown")),
    }
}

/// What only a Hyper plan has: the revision to approve, the check of the joined work, and files its
/// assignments may both change.
#[derive(Default)]
struct PlanFacts {
    revision: Option<String>,
    check: Option<String>,
    /// The words about the check that every approval has.
    notice: Vec<String>,
    warnings: Vec<Finding>,
}

fn plan_facts(plan: &HivecodePlan, revision: &str) -> PlanFacts {
    let warning = |kind, message| Finding {
        kind,
        message,
        line: None,
        column: None,
    };
    let files = plan.shared_files();
    let files = files.iter().map(|shared| {
        let message =
            format!("{shared}. Let one depend on the other, or give the file to one of them");
        warning("files", message)
    });
    let coded = plan
        .check
        .as_ref()
        .filter(|check| shown_command(check) != **check);
    let coded = coded.map(|_| {
        let message = "the check has characters that are easy to misread; they are shown as codes";
        warning("check", message.into())
    });
    PlanFacts {
        revision: Some(revision.to_owned()),
        check: plan.check.clone(),
        notice: plan.check_notice(false).lines(),
        warnings: files.chain(coded).collect(),
    }
}

fn prepare(args: &CheckArgs) -> Result<(String, CheckOptions, PlanFacts), String> {
    let workflows_dir = runner::workflows_dir(args.workflows_dir.as_deref());
    let plan = if talaria_workflow::hivecode_plan::is_plan_path(&args.script) {
        Some(talaria_workflow::hivecode_plan::read(&args.script)?)
    } else {
        None
    };
    let (source, path) = match &plan {
        // The check is not for the trial run: it runs only after a plan was approved.
        Some((p, _)) => {
            let mut trial = p.clone();
            trial.check = None;
            (trial.script()?, args.script.clone())
        }
        None => read_input(args, &workflows_dir)?,
    };
    let input = match (&args.args, &args.args_file) {
        (Some(text), _) => Some(text.clone()),
        (_, Some(path)) => Some(
            fs::read_to_string(path)
                .map_err(|e| format!("cannot read --args-file {}: {e}", path.display()))?,
        ),
        _ => None,
    };
    let input: Option<Value> = input
        .map(|text| serde_json::from_str(&text))
        .transpose()
        .map_err(|e| format!("invalid workflow arguments JSON: {e}"))?;
    if plan.is_some() && input.is_some() {
        return Err("a Hyper plan includes its own inputs".into());
    }
    let facts = plan
        .as_ref()
        .map(|(plan, revision)| plan_facts(plan, revision))
        .unwrap_or_default();
    let input = plan.map(|(p, _)| p.arguments()).or(input);
    let table_path = args.staffing.clone().unwrap_or_else(|| {
        StaffingTable::default_path(
            &staffing::talaria_home().unwrap_or_else(runner::runs::configuration_dir),
        )
    });
    let table = StaffingTable::load(&table_path).map_err(|e| e.to_string())?;
    let cwd = args
        .cwd
        .clone()
        .map_or_else(std::env::current_dir, Ok)
        .and_then(fs::canonicalize)
        .map_err(|e| format!("cannot use the working folder: {e}"))?;
    let absolute = std::path::absolute(&path).unwrap_or(path);
    let script_dir = absolute.parent().map(PathBuf::from).unwrap_or_default();
    Ok((
        source,
        CheckOptions {
            args: input,
            workflows_dir: std::path::absolute(&workflows_dir).unwrap_or(workflows_dir),
            script_dir,
            cwd,
            staffing: table,
        },
        facts,
    ))
}

pub async fn execute(args: CheckArgs) -> u8 {
    if is_charter_path(&args.script) {
        return crate::workflow_charter::check(&args).await;
    }
    let mut notice = Vec::new();
    let report = match prepare(&args) {
        Ok((source, options, facts)) => {
            let mut report = script_check::check_script(&source, &options).await;
            if report.ok {
                report.plan_revision = facts.revision;
                report.plan_check = facts.check;
                notice = facts.notice;
            }
            report.warnings.extend(facts.warnings);
            report
        }
        Err(message) => script_check::input_problem(message),
    };
    if args.json {
        match serde_json::to_string(&report) {
            Ok(line) => println!("{line}"),
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        }
    } else {
        print!("{}", render_text(&args.script.to_string_lossy(), &report));
        if let Some(revision) = &report.plan_revision {
            notice.iter().for_each(|line| println!("{line}"));
            println!("Plan revision {revision}");
        }
    }
    if report.ok { 0 } else { 2 }
}
