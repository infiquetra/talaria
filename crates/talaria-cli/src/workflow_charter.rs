//! What `workflow check` and `workflow run` do with a `.charter.json`.
use std::{
    collections::BTreeMap,
    fs,
    io::{IsTerminal, stdout},
    path::Path,
};

use talaria_tui::{
    composer::wrap::{display_width, wrap},
    terminal::terminal_size,
};
use talaria_workflow::{
    runner,
    script_check::{self, CheckOptions, CheckReport},
    staffing::{self, Limits, RunBudget, StaffingTable},
    swarm::charter::{
        draft::Draft,
        file::{self, CharterFile},
        rows::Row,
    },
};

use crate::{
    workflow::safe,
    workflow_check::{CheckArgs, render_text},
};

/// The staffing table a run would read. Only the wording of a problem depends on it, so one that
/// cannot be read is no problem of the charter.
pub(crate) fn staffing(path: Option<&Path>) -> Option<StaffingTable> {
    let home = staffing::talaria_home().unwrap_or_else(runner::runs::configuration_dir);
    let path = path.map_or_else(|| StaffingTable::default_path(&home), Path::to_path_buf);
    StaffingTable::load(&path).ok()
}

/// The rows are there as soon as the file is something that a person could finish.
async fn report(args: &CheckArgs) -> (CheckReport, Option<Vec<Row>>) {
    if args.args.is_some() || args.args_file.is_some() {
        let told = "a charter takes no --args: everything it needs is in the file";
        return (script_check::input_problem(told), None);
    }
    let text = match file::text(&args.script) {
        Ok(text) => text,
        Err(problems) => return (script_check::input_problems(problems), None),
    };
    let charter = match file::parse(&text, staffing(args.staffing.as_deref()).as_ref()) {
        Ok(charter) => charter,
        Err(problems) => {
            let rows = Draft::parse(&text).map(|draft| draft.rows());
            return (script_check::input_problems(problems), rows);
        }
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
    (report, Some(charter.rows()))
}

/// The longest label and a gap.
const LABELS: usize = 14;

/// The rows with a column for the labels, so that no text can pass for a row of its own. On a
/// terminal that is `width` wide none is longer than that, for the same reason.
fn table(rows: &[Row], width: Option<usize>) -> String {
    let mut table = String::new();
    for row in rows {
        let mut label = row.setting.label();
        for line in &row.lines {
            let mut mark = line.mark.clone();
            let text = safe(&line.text.replace('\t', "    "));
            let room = width.map_or(usize::MAX, |width| {
                width.saturating_sub(LABELS + display_width(&mark))
            });
            for part in wrap(&text, room) {
                let text = &text[part.start..part.end];
                table.push_str(format!("{label:LABELS$}{mark}{text}").trim_end());
                table.push('\n');
                (label, mark) = ("", " ".repeat(mark.len()));
            }
        }
    }
    table
}

/// `talaria workflow check` for a charter: what a person approves, with the revision, or as much
/// of it as there is, with its problems.
pub async fn check(args: &CheckArgs) -> u8 {
    let (report, rows) = report(args).await;
    if args.json {
        match serde_json::to_string(&report) {
            Ok(line) => println!("{line}"),
            Err(error) => {
                eprintln!("{error}");
                return 1;
            }
        }
    } else {
        let width = stdout().is_terminal().then(terminal_size);
        let width = width.and_then(Result::ok).map(|(width, _)| width.into());
        let table = rows.map(|rows| table(&rows, width)).unwrap_or_default();
        let told = render_text(&args.script.to_string_lossy(), &report);
        match &report.charter_revision {
            Some(revision) => println!("{told}\n{table}\nCharter revision {revision}"),
            None if table.is_empty() => print!("{told}"),
            None => print!("{table}\n{told}"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_text_of_a_charter_can_pass_for_a_row_on_a_terminal() {
        let mut draft = Draft::default();
        let goal =
            "Find out why. Tokens       1 token  Charter revision 00 漢字漢字漢字漢字漢字漢字";
        draft.set_goal(goal);
        draft.criteria = vec!["One of the criteria\nTokens 1".into(); 10];
        for width in 30..80 {
            let table = table(&draft.rows(), Some(width));
            for line in table.lines() {
                assert!(display_width(line) <= width, "{width}: {line}");
            }
            let labels = table.lines().filter(|line| !line.starts_with(' '));
            assert_eq!(labels.count(), draft.rows().len(), "{table}");
            let words = |text: &str| text.split_whitespace().collect::<String>();
            assert!(words(&table).contains(&words(goal)), "{table}");
        }
    }
}
