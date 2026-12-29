//! `talaria workflow worktrees`: list and remove the worktrees and branches runs leave behind.
//! Nothing is removed unless a person runs `remove` or `prune --apply`.
use std::{
    io::{self, Write},
    path::PathBuf,
    time::Duration,
};

use clap::{Args, Subcommand};
use serde_json::{Value, json};
use talaria_workflow::{
    runner::{
        self, FindError, RunStatus,
        worktrees::{CleanupError, PruneReport, span_text},
    },
    worktree::{CleanupAction, CleanupEntry, WorktreeReport},
};

use crate::{
    args::{required_path, required_text},
    workflow::{now_ms, safe},
};

/// List or remove the git worktrees and branches that workflow runs keep for review.
#[derive(Clone, Debug, Args)]
pub struct WorktreesArgs {
    #[command(subcommand)]
    pub command: WorktreesCommand,
}
#[derive(Clone, Debug, Subcommand)]
pub enum WorktreesCommand {
    /// List a run's agent worktrees (or every run's): folder, branch, uncommitted changes, and
    /// commits the source checkout's HEAD does not contain.
    List(ListArgs),
    /// Remove a run's agent worktrees and their branches. Without --force, keeps any worktree
    /// with changes or commits that the source checkout's HEAD lacks.
    Remove(RemoveArgs),
    /// Across every run, remove the worktrees of runs that completed long enough ago, where the
    /// source checkout's HEAD already has all that is in the folder. Shows what it would do and
    /// changes nothing unless --apply is given.
    Prune(PruneArgs),
}
#[derive(Clone, Debug, Args)]
pub struct PruneArgs {
    /// Remove the worktrees the preview lists as "would remove".
    #[arg(long, conflicts_with = "dry_run")]
    pub apply: bool,
    /// Show what would happen and change nothing. This is also what happens without --apply.
    #[arg(long)]
    pub dry_run: bool,
    /// How long ago a run must have finished: a whole number and a unit, d for days, h for
    /// hours or m for minutes (7d, 36h, 90m).
    #[arg(long, value_name = "AGE", default_value = "7d", value_parser = age)]
    pub older_than: Duration,
    /// Print one JSON object instead of text.
    #[arg(long)]
    pub json: bool,
    /// Use this runs directory instead of the configured one.
    #[arg(long, value_parser = required_path)]
    pub runs_dir: Option<PathBuf>,
}
/// An age as `--older-than` takes it.
fn age(text: &str) -> Result<Duration, String> {
    let refused = || {
        format!(
            "'{text}' is not an age: use a whole number and a unit, d for days, h for hours or m for minutes, for example 7d or 36h"
        )
    };
    let mut characters = text.chars();
    let unit: u64 = match characters.next_back() {
        Some('d') => 86_400,
        Some('h') => 3_600,
        Some('m') => 60,
        _ => return Err(refused()),
    };
    let digits = characters.as_str();
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(refused());
    }
    digits
        .parse::<u64>()
        .ok()
        .and_then(|count| count.checked_mul(unit))
        .map(Duration::from_secs)
        .ok_or_else(refused)
}
#[derive(Clone, Debug, Args)]
pub struct ListArgs {
    /// The run to list; every run in the runs directory when left out.
    #[arg(value_name = "RUN", value_parser = required_text)]
    pub target: Option<String>,
    /// Print one JSON object instead of text.
    #[arg(long)]
    pub json: bool,
    /// Use this runs directory instead of the configured one.
    #[arg(long, value_parser = required_path)]
    pub runs_dir: Option<PathBuf>,
}
#[derive(Clone, Debug, Args)]
pub struct RemoveArgs {
    /// The run whose worktrees to remove.
    #[arg(value_name = "RUN", value_parser = required_text)]
    pub target: String,
    /// Also remove worktrees with uncommitted changes or unmerged commits, and say what is lost.
    #[arg(long)]
    pub force: bool,
    /// Show what would happen and change nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Print one JSON object instead of text.
    #[arg(long)]
    pub json: bool,
    /// Use this runs directory instead of the configured one.
    #[arg(long, value_parser = required_path)]
    pub runs_dir: Option<PathBuf>,
}

fn fail(text: impl std::fmt::Display, code: u8) -> u8 {
    eprintln!("{}", safe(&text.to_string()));
    code
}

fn print(text: &str) -> u8 {
    match io::stdout().write_all(text.as_bytes()) {
        Ok(()) => 0,
        Err(e) => fail(e, 1),
    }
}

fn plural(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

pub fn execute(args: WorktreesArgs) -> u8 {
    match args.command {
        WorktreesCommand::List(args) => list(args),
        WorktreesCommand::Remove(args) => remove(args),
        WorktreesCommand::Prune(args) => prune(args),
    }
}

fn prune(args: PruneArgs) -> u8 {
    let runs = runner::runs_dir(args.runs_dir.as_deref());
    let report = runner::worktrees::prune(&runs, args.older_than, args.apply, now_ms());
    let failed = report
        .entries
        .iter()
        .any(|row| row.entry.action == CleanupAction::Failed);
    let code = print(&if args.json {
        format!("{}\n", prune_json(&report, args.apply, args.older_than))
    } else {
        prune_text(&report, args.apply, args.older_than)
    });
    // A runs directory that could not be read was not pruned, which is not a success.
    if failed || !report.complete { 1 } else { code }
}

/// What a prune did or would do, one line per worktree and a closing count.
fn prune_text(report: &PruneReport, apply: bool, older_than: Duration) -> String {
    let mut text = String::new();
    if !apply {
        text.push_str(
            "Preview: nothing is changed. Run it again with --apply to remove what is listed as would remove.\n",
        );
    }
    for row in &report.entries {
        text.push_str(&entry_text(&row.entry));
    }
    let count = |action| {
        report
            .entries
            .iter()
            .filter(|row| row.entry.action == action)
            .count()
    };
    if !report.complete {
        text.push_str("Could not look for workflow worktrees, so nothing was pruned.\n");
    } else if report.entries.is_empty() {
        // A run whose worktrees could not be listed is named in a warning below; saying that
        // none were found would be wrong then.
        if report.warnings.is_empty() {
            text.push_str("No workflow worktrees found.\n");
        }
    } else {
        let which = if older_than.is_zero() {
            "completed runs".to_string()
        } else {
            format!(
                "runs that completed at least {} ago",
                span_text(i64::try_from(older_than.as_millis()).unwrap_or(i64::MAX))
            )
        };
        text.push_str(&format!(
            "{} {}, {} kept, {} failed. Only worktrees of {which} are pruned, and only when the source checkout's HEAD contains all the work in them.\n",
            if apply { "Removed" } else { "Would remove" },
            count(CleanupAction::Removed) + count(CleanupAction::WouldRemove),
            count(CleanupAction::Kept),
            count(CleanupAction::Failed),
        ));
    }
    for warning in &report.warnings {
        text.push_str(&format!("warning: {}\n", safe(warning)));
    }
    text
}

fn prune_json(report: &PruneReport, apply: bool, older_than: Duration) -> Value {
    json!({
        "apply": apply,
        "older_than_seconds": older_than.as_secs(),
        "entries": report.entries,
        "warnings": report.warnings,
        "complete": report.complete,
    })
}

fn list(args: ListArgs) -> u8 {
    let runs = runner::runs_dir(args.runs_dir.as_deref());
    let mut rows = Vec::new();
    let mut warnings = Vec::new();
    if let Some(target) = &args.target {
        let dir = match runner::find_run(&runs, target) {
            Ok(dir) => dir,
            Err(e) => return fail(e, 2),
        };
        match runner::worktrees::list(&dir) {
            Ok(found) => rows = found,
            Err(e) => return fail(format!("run {target}: {e}"), 1),
        }
    } else {
        for run in runner::discover_runs(&runs) {
            match runner::worktrees::list(std::path::Path::new(&run.run_dir)) {
                Ok(found) => rows.extend(found),
                Err(e) => warnings.push(format!("run {}: {e}", run.run_id)),
            }
        }
    }
    if args.json {
        let body = json!({"worktrees": rows, "warnings": warnings});
        return print(&format!("{body}\n"));
    }
    let mut text = String::new();
    for row in &rows {
        text.push_str(&row_line(row));
    }
    if rows.is_empty() {
        text.push_str("No workflow worktrees found.\n");
    }
    for warning in &warnings {
        text.push_str(&format!("warning: {}\n", safe(warning)));
    }
    print(&text)
}

fn row_line(row: &WorktreeReport) -> String {
    let changes = if row.changed_files == 0 {
        "clean".to_string()
    } else {
        plural(row.changed_files, "changed file")
    };
    let changes = if row.ignored_entries == 0 {
        changes
    } else {
        format!(
            "{changes}, {} ({} verified build output{})",
            plural(row.ignored_entries, "ignored item"),
            row.ignored_build_output,
            if row.ignored_unverified == 0 {
                String::new()
            } else {
                format!(", {} not verified", row.ignored_unverified)
            }
        )
    };
    let commits = if row.unmerged_commits == 0 {
        "all commits in HEAD".to_string()
    } else {
        format!("{} not in HEAD", plural(row.unmerged_commits, "commit"))
    };
    let mut line = format!(
        "{}  agent {}  {}  branch {}{}  {}  {}\n",
        safe(&row.run_id),
        safe(row.agent.as_deref().unwrap_or("(unknown)")),
        safe(&row.path.to_string_lossy()),
        safe(&row.branch),
        if row.branch_exists {
            ""
        } else {
            " (branch missing)"
        },
        if row.folder_exists {
            changes
        } else {
            "folder missing".to_string()
        },
        commits,
    );
    for reason in row.ignored_details.iter().filter_map(|e| e.reason.as_ref()) {
        line.push_str(&format!("  ignored: {}\n", safe(reason)));
    }
    if let Some(problem) = &row.problem {
        line.push_str(&format!("  problem: {}\n", safe(problem)));
    }
    line
}

fn remove(args: RemoveArgs) -> u8 {
    let runs = runner::runs_dir(args.runs_dir.as_deref());
    let dir = match runner::find_run(&runs, &args.target) {
        Ok(dir) => dir,
        Err(e @ (FindError::UnknownId { .. } | FindError::NotAFolder { .. })) => {
            return fail(e, 2);
        }
        Err(e) => return fail(e, 1),
    };
    let run_id = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let outcome = match runner::worktrees::clean_up(&dir, args.force, args.dry_run) {
        Ok(outcome) => outcome,
        Err(CleanupError::Running) => {
            if let Some(why) = crate::workflow_join::at_work(&dir) {
                return fail(format!("{why}. Nothing was changed."), 1);
            }
            return fail(
                format!(
                    "run {run_id} is still running; stop it first (talaria workflow stop {run_id}). Nothing was changed."
                ),
                1,
            );
        }
        Err(CleanupError::NotFinished(status)) => {
            return fail(not_finished_message(&run_id, status), 1);
        }
        Err(CleanupError::Failed(e)) => return fail(format!("run {run_id}: {e}"), 1),
    };
    let (entries, status) = (outcome.entries, outcome.status);
    let failed = entries
        .iter()
        .any(|entry| entry.action == CleanupAction::Failed);
    if args.json {
        let body = json!({
            "run_id": run_id,
            "force": args.force,
            "dry_run": args.dry_run,
            "run_status": status.as_str(),
            "run_finished": status.is_finished(),
            "entries": entries,
        });
        let code = print(&format!("{body}\n"));
        return if failed { 1 } else { code };
    }
    let code = print(&remove_text(
        &run_id,
        status,
        &entries,
        args.force,
        args.dry_run,
    ));
    if failed { 1 } else { code }
}

/// Why a run without a recorded end is not touched, and what to do about it.
fn not_finished_message(run_id: &str, status: RunStatus) -> String {
    let why = match status {
        RunStatus::Interrupted => format!(
            "run {run_id} was interrupted and its agents may still be working at Hermes; resume or stop it first, or pass --force"
        ),
        RunStatus::Parked => {
            let waits = crate::workflow_join::parked(run_id);
            format!("run {run_id} {waits}. Or pass --force")
        }
        _ => format!(
            "run {run_id} has no readable record of how it ended, so its agents may still be working; pass --force to remove its worktrees anyway"
        ),
    };
    format!("{why}. Nothing was changed.")
}

/// One worktree of a removal: what was done with it, and what that discards or why it stayed.
fn entry_text(entry: &CleanupEntry) -> String {
    let mut text = String::new();
    let who = format!(
        "{} (agent {})",
        safe(&entry.worktree.path.to_string_lossy()),
        safe(entry.worktree.agent.as_deref().unwrap_or("unknown"))
    );
    match entry.action {
        CleanupAction::Removed | CleanupAction::WouldRemove => {
            let verb = if entry.action == CleanupAction::Removed {
                "removed"
            } else {
                "would remove"
            };
            let branches = match entry.deleted_branches.as_slice() {
                [] => String::new(),
                [one] => format!(" and branch {}", safe(one)),
                many => format!(
                    " and branches {}",
                    many.iter().map(|b| safe(b)).collect::<Vec<_>>().join(", ")
                ),
            };
            text.push_str(&format!("{verb} {who}{branches}\n"));
            for kept in &entry.kept_branches {
                text.push_str(&format!("  {}\n", safe(kept)));
            }
            let lost = if entry.action == CleanupAction::Removed {
                "discarded"
            } else {
                "would discard"
            };
            for item in &entry.discarded {
                text.push_str(&format!("  {lost}: {}\n", safe(item)));
            }
        }
        CleanupAction::Kept => text.push_str(&format!(
            "kept {who}: {}\n",
            safe(&entry.reasons.join("; "))
        )),
        CleanupAction::Failed => text.push_str(&format!(
            "failed {who}: {}\n",
            safe(&entry.reasons.join("; "))
        )),
    }
    text
}

fn remove_text(
    run_id: &str,
    status: RunStatus,
    entries: &[CleanupEntry],
    force: bool,
    dry_run: bool,
) -> String {
    let mut text = String::new();
    if !status.is_finished() {
        text.push_str(&format!(
            "Note: run {} did not finish (status {}); its agents may still be working in these folders.\n",
            safe(run_id),
            status.as_str()
        ));
    }
    if dry_run {
        text.push_str("Dry run: nothing is changed.\n");
    }
    for entry in entries {
        text.push_str(&entry_text(entry));
    }
    let count = |action| entries.iter().filter(|e| e.action == action).count();
    let removed = count(CleanupAction::Removed) + count(CleanupAction::WouldRemove);
    let kept = count(CleanupAction::Kept);
    let failed = count(CleanupAction::Failed);
    if entries.is_empty() {
        text.push_str(&format!(
            "Run {} has no worktrees to remove.\n",
            safe(run_id)
        ));
    } else {
        text.push_str(&format!(
            "{} {}, {} kept, {} failed.\n",
            if dry_run { "Would remove" } else { "Removed" },
            removed,
            kept,
            failed
        ));
        if let Some(summary) = kept_summary(entries, force) {
            text.push_str(&summary);
        }
    }
    text
}

/// One closing sentence naming the reasons the kept worktrees actually have, and whether
/// `--force` would take them.
fn kept_summary(entries: &[CleanupEntry], force: bool) -> Option<String> {
    let kept: Vec<&CleanupEntry> = entries
        .iter()
        .filter(|e| e.action == CleanupAction::Kept)
        .collect();
    if kept.is_empty() {
        return None;
    }
    let mut why: Vec<&str> = Vec::new();
    let mut add = |reason: &'static str| {
        if !why.contains(&reason) {
            why.push(reason);
        }
    };
    let mut forceable = false;
    for entry in &kept {
        let said = entry.reasons.join(" ");
        if said.contains("left untouched") || said.contains("is not under talaria/wf/") {
            add("folders or branches Talaria does not own, which it never removes");
            continue;
        }
        if said.contains("a removal that did not finish") {
            add("folders that an unfinished removal left aside");
            continue;
        }
        forceable = true;
        let row = &entry.worktree;
        if row.changed_files > 0 {
            add("uncommitted changes");
        }
        if said.contains("not contained in the source checkout's HEAD") {
            add("commits the source checkout lacks");
        }
        if row.ignored_entries > row.ignored_build_output {
            add("ignored files that are not verified build output");
        }
        let hidden = ["git status", "in it: ", "not finished", "only this folder"];
        if hidden.iter().any(|part| said.contains(part)) {
            add("work that git status does not show");
        }
        if said.contains("the folder is missing, and ") {
            add("work that only Git's data of a missing folder still has");
        }
        if row.problem.is_some() || said.contains("cannot compare") {
            add("folders that could not be examined completely");
        }
    }
    if why.is_empty() {
        why.push("the reasons listed above");
    }
    let list = match why.as_slice() {
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
        [] => unreachable!(),
    };
    let tail = if forceable && !force {
        "; --force removes them and discards that work"
    } else {
        ""
    };
    Some(format!("Kept worktrees have {list}{tail}.\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::{WorkflowCommand, parse};
    use std::{ffi::OsStr, fs, process::Command};
    use talaria_workflow::worktree::{GitWorktrees, IgnoredEntry, IgnoredKind};

    fn args(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|p| p.to_string()).collect()
    }

    fn worktrees(parts: &[&str]) -> WorktreesCommand {
        let parsed = parse(&args(parts)).unwrap();
        match parsed.command {
            WorkflowCommand::Worktrees(a) => a.command,
            other => panic!("not worktrees: {other:?}"),
        }
    }

    #[test]
    fn the_subcommands_and_their_flags_parse() {
        let WorktreesCommand::List(l) = worktrees(&["workflow", "worktrees", "list", "--json"])
        else {
            panic!()
        };
        assert!(l.target.is_none() && l.json);
        let WorktreesCommand::List(l) = worktrees(&["workflow", "worktrees", "list", "run1"])
        else {
            panic!()
        };
        assert_eq!(l.target.as_deref(), Some("run1"));
        let WorktreesCommand::Remove(r) = worktrees(&[
            "workflow",
            "worktrees",
            "remove",
            "run1",
            "--force",
            "--dry-run",
            "--json",
        ]) else {
            panic!()
        };
        assert!(r.force && r.dry_run && r.json && r.target == "run1");
        assert!(parse(&args(&["workflow", "worktrees", "remove"])).is_err());
    }

    fn git(repo: &std::path::Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["-c", "user.name=Test", "-c", "user.email=t@example.invalid"])
            .args(args.iter().map(OsStr::new))
            .status()
            .unwrap();
        assert!(status.success());
    }

    fn git_text(repo: &std::path::Path, args: &[&str]) -> String {
        let told = Command::new("git").arg("-C").arg(repo).args(args).output();
        let told = told.unwrap();
        assert!(told.status.success(), "{told:?}");
        String::from_utf8(told.stdout).unwrap().trim().into()
    }

    const RUN: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

    /// A runs directory holding one run with two worktrees: one clean, one dirty. The run
    /// reached a recorded end unless `records` says otherwise.
    fn runs_fixture() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
        runs_fixture_with(&["run_started", "run_finished"])
    }

    fn runs_fixture_with(kinds: &[&str]) -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-b", "main"]);
        git(&repo, &["commit", "--allow-empty", "-m", "base"]);
        let runs = temp.path().join("runs");
        let run = runs.join(RUN);
        fs::create_dir_all(&run).unwrap();
        fs::write(
            run.join("manifest.json"),
            serde_json::json!({"v":1,"run_id":RUN,"created_at_ms":1000,
                "workflow":{"name":"fixture","script_sha256":"b".repeat(64)},"args":null,
                "started_at_ms":1000,"seed":7,"profile":"fixture","on_unknown":"wait",
                "talaria_version":"0.7.0","hermes":{},"roster":{},"approval_policy":{}})
            .to_string(),
        )
        .unwrap();
        let record = |kind: &str| match kind {
            "run_started" => {
                serde_json::json!({"t":"run_started","run_id":RUN,"script_sha256":"b".repeat(64)})
            }
            "run_finished" => serde_json::json!({"t":"run_finished","outcome":"completed",
                "summary":{"completed":0,"failed":0,"skipped":0,"parked":0,"unfinished":0}}),
            _ => serde_json::json!({"t":"call_intent","key":"a".repeat(32),"attempt":0,
                "call_id":{"digest":"1".repeat(64),"occurrence":0},"label":"review",
                "phase":null,"workflow_path":[],
                "launch":{"profile":"fixture","model":"model","toolsets":[],"skills":[]},
                "request_id":"wf:fixture:k"}),
        };
        let journal: String = kinds
            .iter()
            .enumerate()
            .map(|(i, kind)| {
                let mut line = record(kind);
                line["v"] = 1.into();
                line["seq"] = (i + 1).into();
                line["at_ms"] = i.into();
                format!("{line}\n")
            })
            .collect();
        fs::write(run.join("journal.jsonl"), journal).unwrap();
        fs::write(run.join("run.lock"), "").unwrap();
        fs::write(
            run.join("launch.json"),
            serde_json::json!({"cwd": repo}).to_string(),
        )
        .unwrap();
        let provider = GitWorktrees::new(run.clone(), repo.clone(), RUN.into());
        let clean = provider.for_call(&"a".repeat(64), 0).unwrap();
        let dirty = provider.for_call(&"b".repeat(64), 0).unwrap();
        fs::write(dirty.join("note.txt"), "x").unwrap();
        (temp, runs, clean, dirty)
    }

    fn runs_arg(runs: &std::path::Path) -> String {
        runs.to_string_lossy().into_owned()
    }

    fn prune_args(parts: &[&str]) -> PruneArgs {
        let mut words = vec!["workflow", "worktrees", "prune"];
        words.extend(parts);
        match worktrees(&words) {
            WorktreesCommand::Prune(args) => args,
            other => panic!("not prune: {other:?}"),
        }
    }
    const DAY: u64 = 86_400;

    #[test]
    fn prune_previews_unless_told_to_apply_and_takes_an_age() {
        let args = prune_args(&[]);
        assert!(!args.apply && !args.dry_run && !args.json && args.runs_dir.is_none());
        assert_eq!(args.older_than, Duration::from_secs(7 * DAY));
        let args = prune_args(&["--dry-run", "--json"]);
        assert!(!args.apply && args.dry_run && args.json);
        let args = prune_args(&["--apply", "--older-than", "36h", "--runs-dir", "/runs"]);
        assert!(args.apply && !args.dry_run);
        assert_eq!(args.older_than, Duration::from_secs(36 * 3600));
        assert_eq!(
            args.runs_dir.as_deref(),
            Some(std::path::Path::new("/runs"))
        );
        // Asking for both a preview and the removal is not guessed at.
        let both = parse(&args_of(&["--apply", "--dry-run"])).unwrap_err();
        assert!(both.to_string().contains("cannot be used with"), "{both}");
        // Prune takes no run: it covers every run, and one run is `remove`'s job.
        assert!(parse(&args_of(&["run1"])).is_err());
        assert!(parse(&args_of(&["--force"])).is_err());
    }
    fn args_of(parts: &[&str]) -> Vec<String> {
        let mut words = vec!["workflow", "worktrees", "prune"];
        words.extend(parts);
        args(&words)
    }

    #[test]
    fn an_age_is_a_whole_number_of_days_hours_or_minutes() {
        for (text, seconds) in [
            ("7d", 7 * DAY),
            ("0d", 0),
            ("36h", 36 * 3600),
            ("90m", 90 * 60),
            ("1d", DAY),
            ("365d", 365 * DAY),
        ] {
            assert_eq!(age(text), Ok(Duration::from_secs(seconds)), "{text}");
        }
        for text in [
            "",
            "7",
            "d",
            "-1d",
            "1w",
            "1.5d",
            "7 d",
            "7D",
            "1d2h",
            "+3d",
            "٣d",
            "99999999999999999999d",
            "9223372036854775807d",
        ] {
            let refused = age(text).unwrap_err();
            assert!(
                refused.contains("a whole number and a unit")
                    && refused.contains("7d")
                    && refused.contains("36h"),
                "{text}: {refused}"
            );
            let through_clap = parse(&args_of(&["--older-than", text]));
            assert!(through_clap.is_err(), "{text}");
        }
    }

    /// The fixture's run, given the outcome file a run writes when it ends, a moment after the
    /// start of 1970: old enough for any age a person would ask for.
    fn completed_long_ago(runs: &std::path::Path) {
        fs::write(
            runs.join(RUN).join("outcome.json"),
            serde_json::json!({"v":1,"outcome":"completed","finished_at_ms":1,
                "summary":{"completed":0,"failed":0,"skipped":0,"parked":0,"unfinished":0}})
            .to_string(),
        )
        .unwrap();
    }
    fn branch_exists(repo: &std::path::Path, name: &str) -> bool {
        let output = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["branch", "--list", name])
            .output()
            .unwrap();
        !output.stdout.is_empty()
    }

    #[test]
    fn prune_through_the_command_changes_nothing_until_apply_and_then_only_clean_old_work() {
        let (temp, runs, clean, dirty) = runs_fixture();
        completed_long_ago(&runs);
        let repo = temp.path().join("repo");
        let clean_branch = format!("talaria/wf/{RUN}/{}-0", "a".repeat(64));
        let runs_dir = runs_arg(&runs);
        let prune = |extra: &[&str]| {
            let mut parts = vec!["--runs-dir", runs_dir.as_str()];
            parts.extend(extra);
            execute(WorktreesArgs {
                command: WorktreesCommand::Prune(prune_args(&parts)),
            })
        };
        // The default and the explicit preview decide and delete nothing, however often.
        for preview in [
            &[][..],
            &["--dry-run"],
            &["--json"],
            &["--older-than", "0d"],
        ] {
            assert_eq!(prune(preview), 0, "{preview:?}");
            assert!(clean.exists() && dirty.exists(), "{preview:?}");
            assert!(branch_exists(&repo, &clean_branch), "{preview:?}");
        }
        // An age the run has not reached keeps it, apply or not. The run finished in 1970.
        assert_eq!(prune(&["--apply", "--older-than", "40000d"]), 0);
        assert!(clean.exists() && dirty.exists());

        assert_eq!(prune(&["--apply"]), 0);
        assert!(!clean.exists(), "the clean worktree is removed");
        assert!(!branch_exists(&repo, &clean_branch));
        assert!(dirty.join("note.txt").exists(), "the dirty one is kept");
        // Applying again has nothing left to remove and still succeeds.
        for again in [&["--apply"][..], &["--apply", "--json"]] {
            assert_eq!(prune(again), 0);
            assert!(dirty.join("note.txt").exists());
        }
        // A runs directory that is not there is an empty one.
        let nowhere = runs_arg(&temp.path().join("nowhere"));
        assert_eq!(
            execute(WorktreesArgs {
                command: WorktreesCommand::Prune(prune_args(&["--runs-dir", &nowhere, "--apply"])),
            }),
            0
        );
        // One that is there and cannot be read was not pruned, and the command says so.
        let file = temp.path().join("a-file");
        fs::write(&file, "").unwrap();
        let file = runs_arg(&file);
        for extra in [&[][..], &["--apply"], &["--apply", "--json"]] {
            let mut parts = vec!["--runs-dir", file.as_str()];
            parts.extend(extra);
            assert_eq!(
                execute(WorktreesArgs {
                    command: WorktreesCommand::Prune(prune_args(&parts)),
                }),
                1,
                "{extra:?}"
            );
        }
    }

    #[test]
    fn the_prune_text_names_each_worktree_its_reason_and_what_the_rule_is() {
        let (_temp, runs, clean, dirty) = runs_fixture();
        completed_long_ago(&runs);
        let week = Duration::from_secs(7 * DAY);
        let report = runner::worktrees::prune(&runs, week, false, now_ms());
        let clean_branch = format!("talaria/wf/{RUN}/{}-0", "a".repeat(64));
        assert_eq!(
            prune_text(&report, false, week),
            format!(
                "Preview: nothing is changed. Run it again with --apply to remove what is listed as would remove.\n\
                 would remove {} (agent unknown) and branch {clean_branch}\n\
                 kept {} (agent unknown): 1 uncommitted changed file in the folder\n\
                 Would remove 1, 1 kept, 0 failed. Only worktrees of runs that completed at least 7 days ago are pruned, and only when the source checkout's HEAD contains all the work in them.\n",
                clean.display(),
                dirty.display()
            )
        );
        // The same report read as the result of an apply, with another age and a warning.
        let mut applied = report.clone();
        applied.entries[0].entry.action = CleanupAction::Removed;
        applied.entries[0].entry.discarded =
            vec!["1 verified build output folder deleted with the folder".into()];
        applied.entries[1].entry.action = CleanupAction::Failed;
        applied.entries[1].entry.reasons = vec!["cannot remove the folder: busy".into()];
        applied.warnings = vec!["run OTHER: cannot read launch.json: gone\u{1b}[2J".into()];
        let text = prune_text(&applied, true, Duration::from_secs(36 * 3600));
        assert_eq!(
            text,
            format!(
                "removed {} (agent unknown) and branch {clean_branch}\n\
                 \x20 discarded: 1 verified build output folder deleted with the folder\n\
                 failed {} (agent unknown): cannot remove the folder: busy\n\
                 Removed 1, 0 kept, 1 failed. Only worktrees of runs that completed at least 1 day 12 hours ago are pruned, and only when the source checkout's HEAD contains all the work in them.\n\
                 warning: run OTHER: cannot read launch.json: gone?[2J\n",
                clean.display(),
                dirty.display()
            )
        );
        // Nothing to look at is said plainly, in a preview and in an apply.
        let empty = PruneReport {
            entries: Vec::new(),
            warnings: Vec::new(),
            complete: true,
        };
        assert_eq!(
            prune_text(&empty, false, week),
            "Preview: nothing is changed. Run it again with --apply to remove what is listed as would remove.\nNo workflow worktrees found.\n"
        );
        assert_eq!(
            prune_text(&empty, true, week),
            "No workflow worktrees found.\n"
        );
        // A runs directory that could not be read is not an empty one.
        let unread = PruneReport {
            entries: Vec::new(),
            warnings: vec!["cannot read /runs: denied".into()],
            complete: false,
        };
        assert_eq!(
            prune_text(&unread, true, week),
            "Could not look for workflow worktrees, so nothing was pruned.\nwarning: cannot read /runs: denied\n"
        );
        assert_eq!(prune_json(&unread, true, week)["complete"], false);
        // Nor is a run whose worktrees could not be listed a run without any.
        let unlisted = PruneReport {
            entries: Vec::new(),
            warnings: vec!["run OTHER: cannot read launch.json: gone".into()],
            complete: true,
        };
        assert_eq!(
            prune_text(&unlisted, true, week),
            "warning: run OTHER: cannot read launch.json: gone\n"
        );
        // With no age asked for, the closing line does not name one.
        let text = prune_text(&report, false, Duration::ZERO);
        assert!(
            text.contains("0 failed. Only worktrees of completed runs are pruned, and only when"),
            "{text}"
        );
    }

    #[test]
    fn the_texts_say_that_uncommitted_files_go_because_they_have_landed() {
        let (temp, runs, clean, dirty) = runs_fixture();
        completed_long_ago(&runs);
        let (repo, run) = (temp.path().join("repo"), runs.join(RUN));
        // What a swarm notes when the work of this folder has landed, with the same commit in HEAD.
        let digest = "b".repeat(64);
        let branch = format!("talaria/wf/{RUN}/{digest}-0");
        let saved = format!("{branch}-saved");
        talaria_workflow::worktree::save_uncommitted(&dirty, &saved, "Save").unwrap();
        let all = git_text(&repo, &["rev-parse", &saved]);
        fs::write(repo.join("note.txt"), "x").unwrap();
        git(&repo, &["add", "note.txt"]);
        git(&repo, &["commit", "-m", "Write a note"]);
        let commit = git_text(&repo, &["rev-parse", "HEAD"]);
        let journal = run.join("journal.jsonl");
        let ended = fs::read_to_string(&journal).unwrap();
        let piece = serde_json::json!({
            "piece":"p","folder":digest,"all":all,"end":"landed","commit":commit
        });
        let landed = serde_json::json!({"v":1,"seq":2,"at_ms":1,"t":"engine","event":{
            "event":"swarm_landed","swarm":1,"nth":1,"tip":commit,"pieces":[piece]
        }});
        let ended = ended.replace("\"seq\":2", "\"seq\":3");
        let (first, last) = ended.split_once('\n').unwrap();
        fs::write(&journal, format!("{first}\n{landed}\n{last}")).unwrap();
        fs::write(run.join("board.jsonl"), "").unwrap();
        let text = |apply: bool| {
            let report = runner::worktrees::prune(&runs, Duration::ZERO, apply, now_ms());
            prune_text(&report, apply, Duration::ZERO)
        };
        let clean_branch = format!("talaria/wf/{RUN}/{}-0", "a".repeat(64));
        let (clean, dirty) = (clean.display(), dirty.display());
        let expected = |removed: &str, lost: &str| {
            format!(
                "{removed} {clean} (agent unknown) and branch {clean_branch}\n\
                 {removed} {dirty} (agent unknown) and branch {branch}\n\
                 \x20 branch {saved} kept: it has the same files, and saved work is only deleted by a person\n\
                 \x20 {lost}: 1 uncommitted changed file, because it has landed as it is, as commit {commit}\n"
            )
        };
        let preview = text(false);
        let told = expected("would remove", "would discard");
        assert!(preview.contains(&told), "{preview}");
        let note = std::path::Path::new(&dirty.to_string()).join("note.txt");
        fs::write(&note, "later").unwrap();
        let kept = text(false);
        assert!(
            kept.contains("1 uncommitted changed file in the folder"),
            "{kept}"
        );
        assert!(kept.contains("Would remove 1, 1 kept, 0 failed."), "{kept}");
        fs::write(&note, "x").unwrap();
        let applied = text(true);
        assert!(
            applied.contains(&expected("removed", "discarded")),
            "{applied}"
        );
        assert!(branch_exists(&repo, &saved) && !branch_exists(&repo, &branch));
    }

    #[test]
    fn the_prune_json_carries_every_entry_with_its_action_and_reasons() {
        let (_temp, runs, clean, dirty) = runs_fixture();
        completed_long_ago(&runs);
        let week = Duration::from_secs(7 * DAY);
        let report = runner::worktrees::prune(&runs, week, false, now_ms());
        let body = prune_json(&report, false, week);
        assert_eq!(body["apply"], false);
        assert_eq!(body["older_than_seconds"], 7 * DAY);
        assert_eq!(body["warnings"], serde_json::json!([]));
        assert_eq!(body["complete"], true);
        let entries = body["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        let (would, kept) = (&entries[0], &entries[1]);
        assert_eq!(would["path"], clean.to_string_lossy().as_ref());
        assert_eq!(would["action"], "would_remove");
        assert_eq!(would["reasons"], serde_json::json!([]));
        assert_eq!(would["run_id"], RUN);
        assert_eq!(would["run_status"], "completed");
        assert_eq!(would["finished_at_ms"], 1);
        assert_eq!(kept["path"], dirty.to_string_lossy().as_ref());
        assert_eq!(kept["action"], "kept");
        assert_eq!(
            kept["reasons"],
            serde_json::json!(["1 uncommitted changed file in the folder"])
        );
        let applied = prune_json(&report, true, Duration::from_secs(90 * 60));
        assert_eq!(applied["apply"], true);
        assert_eq!(applied["older_than_seconds"], 5400);
    }

    #[test]
    fn remove_through_the_command_keeps_dirty_work_and_force_takes_it() {
        let (_temp, runs, clean, dirty) = runs_fixture();
        let runs_dir = runs_arg(&runs);
        let remove = |extra: &[&str]| {
            let mut parts = vec!["workflow", "worktrees", "remove", RUN, "--runs-dir"];
            parts.push(&runs_dir);
            parts.extend(extra);
            let WorktreesCommand::Remove(a) = worktrees(&parts) else {
                panic!()
            };
            execute(WorktreesArgs {
                command: WorktreesCommand::Remove(a),
            })
        };
        assert_eq!(remove(&["--dry-run"]), 0);
        assert!(clean.exists() && dirty.exists());
        assert_eq!(remove(&[]), 0);
        assert!(!clean.exists(), "the clean worktree is removed");
        assert!(dirty.join("note.txt").exists(), "the dirty one is kept");
        assert_eq!(remove(&["--force"]), 0);
        assert!(!dirty.exists());
    }

    #[test]
    fn the_command_refuses_a_run_a_runner_holds_and_an_unknown_run() {
        let (_temp, runs, clean, _dirty) = runs_fixture();
        let runs_dir = runs_arg(&runs);
        let holder = fs::File::options()
            .read(true)
            .write(true)
            .open(runs.join(RUN).join("run.lock"))
            .unwrap();
        holder.try_lock().unwrap();
        let go = |target: &str| {
            let parts = [
                "workflow",
                "worktrees",
                "remove",
                target,
                "--force",
                "--runs-dir",
                &runs_dir,
            ];
            let WorktreesCommand::Remove(a) = worktrees(&parts) else {
                panic!()
            };
            execute(WorktreesArgs {
                command: WorktreesCommand::Remove(a),
            })
        };
        assert_eq!(go(RUN), 1);
        assert!(clean.exists());
        assert_eq!(go("no-such-run"), 2);
    }

    #[test]
    fn the_command_refuses_an_unfinished_run_unless_forced_and_says_so() {
        for kinds in [
            &["run_started", "call_intent"][..],
            &["run_started", "call_intent", "call_attention"][..],
        ] {
            let (_temp, runs, clean, dirty) = runs_fixture_with(kinds);
            let runs_dir = runs_arg(&runs);
            let go = |extra: &[&str]| {
                let mut parts = vec!["workflow", "worktrees", "remove", RUN, "--runs-dir"];
                parts.push(&runs_dir);
                parts.extend(extra);
                let WorktreesCommand::Remove(a) = worktrees(&parts) else {
                    panic!()
                };
                execute(WorktreesArgs {
                    command: WorktreesCommand::Remove(a),
                })
            };
            assert_eq!(go(&[]), 1, "{kinds:?}");
            assert_eq!(go(&["--dry-run"]), 1, "{kinds:?}");
            assert!(clean.exists() && dirty.exists(), "nothing changed");
            assert_eq!(go(&["--force"]), 0, "{kinds:?}");
            assert!(!clean.exists() && !dirty.exists());
        }
    }

    #[test]
    fn the_refusal_text_says_what_to_do() {
        let interrupted = not_finished_message("r1", RunStatus::Interrupted);
        assert!(interrupted.contains("interrupted") && interrupted.contains("--force"));
        assert!(interrupted.contains("Nothing was changed"));
        let parked = not_finished_message("r1", RunStatus::Parked);
        assert_eq!(
            parked,
            "run r1 is parked: it waits for your answer, and its agents may still be working at Hermes. talaria workflow resume r1 asks again and says how to answer; the answer abort ends the run. Or pass --force. Nothing was changed."
        );
        let note = remove_text("r1", RunStatus::Interrupted, &[], true, false);
        assert!(
            note.contains("did not finish (status interrupted)"),
            "{note}"
        );
    }

    #[test]
    fn row_lines_say_what_each_worktree_holds() {
        let (_temp, runs, _clean, _dirty) = runs_fixture();
        let rows = runner::worktrees::list(&runs.join(RUN)).unwrap();
        assert_eq!(rows.len(), 2);
        let first = row_line(&rows[0]);
        assert!(first.contains(RUN) && first.contains("clean"), "{first}");
        assert!(first.contains("all commits in HEAD"), "{first}");
        let second = row_line(&rows[1]);
        assert!(second.contains("1 changed file"), "{second}");
        let body = serde_json::to_value(&rows[1]).unwrap();
        assert_eq!(body["changed_files"], 1);
        assert_eq!(body["unmerged_commits"], 0);
        assert!(body["path"].is_string() && body["branch"].is_string());
        assert_eq!(body["ignored_entries"], 0);
        let mut ignored = rows[0].clone();
        ignored.ignored_entries = 3;
        ignored.ignored_build_output = 2;
        let line = row_line(&ignored);
        assert!(
            line.contains("3 ignored items (2 verified build output)"),
            "{line}"
        );
        ignored.ignored_unverified = 1;
        ignored.ignored_details = vec![IgnoredEntry {
            path: "build/".into(),
            kind: IgnoredKind::UnverifiedBuildOutput,
            reason: Some(
                "build/ was not accepted as build output: it has no project manifest beside it"
                    .into(),
            ),
        }];
        let line = row_line(&ignored);
        assert!(
            line.contains("3 ignored items (2 verified build output, 1 not verified)"),
            "{line}"
        );
        assert!(
            line.contains(
                "ignored: build/ was not accepted as build output: it has no project manifest"
            ),
            "{line}"
        );
    }

    #[test]
    fn the_closing_text_names_only_the_reasons_actually_listed() {
        let (_temp, runs, _clean, dirty) = runs_fixture();
        let run = runs.join(RUN);
        let entries = runner::worktrees::clean_up(&run, false, true)
            .unwrap()
            .entries;
        let text = remove_text(RUN, RunStatus::Completed, &entries, false, true);
        assert!(
            text.contains("Kept worktrees have uncommitted changes; --force removes them"),
            "{text}"
        );
        assert!(
            !text.contains("commits the source checkout lacks"),
            "{text}"
        );
        assert!(text.contains("would remove") && text.contains(" and branch talaria/wf/"));
        // Committed but unmerged work is named as such, and not as uncommitted changes.
        git(&dirty, &["add", "note.txt"]);
        git(&dirty, &["commit", "-m", "note"]);
        let entries = runner::worktrees::clean_up(&run, false, true)
            .unwrap()
            .entries;
        let text = remove_text(RUN, RunStatus::Completed, &entries, false, true);
        assert!(
            text.contains("Kept worktrees have commits the source checkout lacks; --force"),
            "{text}"
        );
        assert!(!text.contains("uncommitted changes"), "{text}");
        // So is a change that Git was told to overlook.
        git(&dirty, &["update-index", "--assume-unchanged", "note.txt"]);
        fs::write(dirty.join("note.txt"), "changed").unwrap();
        let entries = runner::worktrees::clean_up(&run, false, true)
            .unwrap()
            .entries;
        let text = remove_text(RUN, RunStatus::Completed, &entries, false, true);
        assert!(
            text.contains(
                "commits the source checkout lacks or work that git status does not show;"
            ),
            "{text}"
        );
        // So is a commit that only Git's data of a deleted folder still names.
        git(&dirty, &["switch", "--detach"]);
        git(&dirty, &["commit", "--allow-empty", "-m", "loose"]);
        fs::remove_dir_all(&dirty).unwrap();
        let entries = runner::worktrees::clean_up(&run, false, true)
            .unwrap()
            .entries;
        let text = remove_text(RUN, RunStatus::Completed, &entries, false, true);
        assert!(
            text.contains(
                "commits the source checkout lacks or work that only Git's data of a missing folder still has;"
            ),
            "{text}"
        );
        // With --force nothing is kept, so there is no closing sentence about kept worktrees.
        let entries = runner::worktrees::clean_up(&run, true, true)
            .unwrap()
            .entries;
        assert!(kept_summary(&entries, true).is_none());
    }

    #[test]
    fn a_folder_that_a_removal_left_aside_is_not_offered_to_force() {
        let (_temp, runs, clean, _dirty) = runs_fixture();
        let run = runs.join(RUN);
        let name = clean.file_name().unwrap().to_str().unwrap();
        let held = clean.with_file_name(format!(".{name}.removing"));
        let moved = ["worktree", "move", clean.to_str().unwrap()];
        git(&clean, &[&moved[..], &[held.to_str().unwrap()]].concat());
        let entries = runner::worktrees::clean_up(&run, true, true)
            .unwrap()
            .entries;
        for force in [false, true] {
            let text = remove_text(RUN, RunStatus::Completed, &entries, force, true);
            let why = "Kept worktrees have folders that an unfinished removal left aside.\n";
            assert!(text.contains(why), "{text}");
        }
    }

    #[test]
    fn a_switched_folder_lists_each_branch_it_deletes_or_keeps() {
        let (_temp, runs, clean, _dirty) = runs_fixture();
        git(&clean, &["switch", "-c", "agent-own"]);
        let entries = runner::worktrees::clean_up(&runs.join(RUN), false, true)
            .unwrap()
            .entries;
        let text = remove_text(RUN, RunStatus::Completed, &entries, false, true);
        assert!(text.contains(", agent-own\n"), "{text}");
        assert!(text.contains("would remove") && text.contains("and branches talaria/wf/"));
    }
}
