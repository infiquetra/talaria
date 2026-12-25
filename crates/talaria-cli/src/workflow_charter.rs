//! What `workflow check` and `workflow run` do with a `.charter.json`.
use std::{collections::BTreeMap, fs, path::Path};

use talaria_workflow::{
    runner,
    script_check::{self, CheckOptions, CheckReport},
    staffing::{self, Limits, RunBudget, StaffingTable},
    swarm::charter::file::{self, CharterFile},
};

use crate::{
    workflow::safe,
    workflow_check::{CheckArgs, render_text},
};

/// The staffing table a run would read. Only the wording of a problem depends on it, so one that
/// cannot be read is no problem of the charter.
fn staffing(path: Option<&Path>) -> Option<StaffingTable> {
    let home = staffing::talaria_home().unwrap_or_else(runner::runs::configuration_dir);
    let path = path.map_or_else(|| StaffingTable::default_path(&home), Path::to_path_buf);
    StaffingTable::load(&path).ok()
}

async fn report(args: &CheckArgs) -> (CheckReport, Option<CharterFile>) {
    if args.args.is_some() || args.args_file.is_some() {
        let told = "a charter takes no --args: everything it needs is in the file";
        return (script_check::input_problem(told), None);
    }
    let charter = match file::read(&args.script, staffing(args.staffing.as_deref()).as_ref()) {
        Ok(charter) => charter,
        Err(problems) => return (script_check::input_problems(problems), None),
    };
    let cwd = args
        .cwd
        .clone()
        .map_or_else(std::env::current_dir, Ok)
        .and_then(fs::canonicalize);
    let cwd = match cwd {
        Ok(cwd) => cwd,
        Err(error) => {
            let told = format!("cannot use the working folder: {error}");
            return (script_check::input_problem(told), None);
        }
    };
    let options = CheckOptions {
        args: None,
        workflows_dir: runner::workflows_dir(args.workflows_dir.as_deref()),
        script_dir: cwd.clone(),
        cwd,
        // The script names no tier, so there is nothing to look up.
        staffing: StaffingTable {
            tiers: BTreeMap::new(),
            default_tier: None,
            limits: Limits { max_in_flight: 1 },
            providers: BTreeMap::new(),
            budget: RunBudget {
                tokens: None,
                money_usd: None,
            },
        },
    };
    let mut report = script_check::check_script(&charter.script(), &options).await;
    if report.ok {
        report.charter_revision = Some(charter.revision.clone());
    }
    (report, Some(charter))
}

/// `talaria workflow check` for a charter: its problems, or what a person approves with the
/// revision.
pub async fn check(args: &CheckArgs) -> u8 {
    let (report, charter) = report(args).await;
    if args.json {
        match serde_json::to_string(&report) {
            Ok(line) => println!("{line}"),
            Err(error) => {
                eprintln!("{error}");
                return 1;
            }
        }
    } else {
        print!("{}", render_text(&args.script.to_string_lossy(), &report));
        if let (Some(charter), Some(revision)) = (charter, &report.charter_revision) {
            for line in charter.terms() {
                println!("{}", safe(&line));
            }
            println!("Charter revision {revision}");
        }
    }
    if report.ok { 0 } else { 2 }
}

/// The charter to run, if the revision on the command line is that of the file as it is now.
pub(crate) fn approved(
    path: &Path,
    revision: Option<&str>,
    staffing_path: Option<&Path>,
) -> Result<CharterFile, Vec<String>> {
    let Some(revision) = revision else {
        return Err(vec![
            "review the charter with `talaria workflow check` and supply its --charter-revision before starting"
                .into(),
        ]);
    };
    let charter = file::read(path, staffing(staffing_path).as_ref())?;
    if charter.revision != revision {
        return Err(vec![
            "this charter changed after approval; review the current revision".into(),
        ]);
    }
    Ok(charter)
}
