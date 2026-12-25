//! Listing and removing the worktrees a finished run left behind, on request.
//!
//! The run's `launch.json` names the source checkout and the run's own sidecar records name each
//! worktree; the journal supplies agent labels. Removal never happens automatically.

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    files::OutcomeFile,
    runs::{self, Fold, RunStatus, runner_alive, summarize_run},
};
use crate::{
    journal::{JournalReader, Record, start_lock_held},
    worktree::{CleanupAction, CleanupEntry, GitWorktrees, SAVED_SUFFIX, WorktreeReport},
};

/// Why a cleanup did not start.
#[derive(Debug, PartialEq, Eq)]
pub enum CleanupError {
    /// A runner holds the run's lock, so its worktrees are in use. Not overridable.
    Running,
    /// The run has no recorded end (parked, interrupted or unreadable), so its agents may still
    /// be working in their folders. Only `force` overrides this.
    NotFinished(RunStatus),
    Failed(String),
}

/// What a cleanup did, and the state of the run it did it to.
#[derive(Debug)]
pub struct CleanupOutcome {
    pub entries: Vec<CleanupEntry>,
    pub status: RunStatus,
}

#[derive(Deserialize)]
struct LaunchCwd {
    cwd: PathBuf,
}

fn has_worktrees(run_dir: &Path) -> bool {
    run_dir.join("worktrees").symlink_metadata().is_ok()
}

fn provider(run_dir: &Path) -> Result<GitWorktrees, String> {
    let launch: LaunchCwd = fs::read(run_dir.join("launch.json"))
        .map_err(|e| e.to_string())
        .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|e| e.to_string()))
        .map_err(|e| format!("cannot read launch.json: {e}"))?;
    let id = run_dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("the run folder has no usable name")?;
    Ok(GitWorktrees::new(
        run_dir.to_path_buf(),
        launch.cwd,
        id.to_owned(),
    ))
}

/// Agent labels by call name (`<digest>-<occurrence>`), read tolerantly: a damaged journal line
/// only costs the labels it would have given.
fn agent_labels(run_dir: &Path) -> BTreeMap<String, String> {
    let mut labels = BTreeMap::new();
    let Ok(bytes) = crate::journal::read_journal_bytes(&run_dir.join("journal.jsonl"), 0) else {
        return labels;
    };
    for line in bytes.split(|&b| b == b'\n') {
        let Ok(record) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if record["t"] != "call_intent" {
            continue;
        }
        let call = &record["call_id"];
        if let (Some(digest), Some(occurrence), Some(label)) = (
            call["digest"].as_str(),
            call["occurrence"].as_u64(),
            record["label"].as_str(),
        ) {
            labels.insert(format!("{digest}-{occurrence}"), label.to_owned());
        }
    }
    labels
}

fn label_all<'a>(run_dir: &Path, rows: impl Iterator<Item = &'a mut WorktreeReport>) {
    let labels = agent_labels(run_dir);
    for row in rows {
        row.agent = labels.get(&row.call).filter(|l| !l.is_empty()).cloned();
    }
}

/// The run's retained worktrees. Safe on a running run: it only reads.
pub fn list(run_dir: &Path) -> Result<Vec<WorktreeReport>, String> {
    if !has_worktrees(run_dir) {
        return Ok(Vec::new());
    }
    let mut rows = provider(run_dir)?.inspect()?;
    label_all(run_dir, rows.iter_mut());
    Ok(rows)
}

/// What a bulk prune did with one worktree, or would do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PruneEntry {
    #[serde(flatten)]
    pub entry: CleanupEntry,
    pub run_status: RunStatus,
    /// When the run finished, for a completed run whose finish time could be read.
    pub finished_at_ms: Option<i64>,
}
/// Every worktree a bulk prune looked at, and the runs it could not look into.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PruneReport {
    pub entries: Vec<PruneEntry>,
    pub warnings: Vec<String>,
    /// False when the runs directory itself could not be read. No entries then means that
    /// nothing was looked at, not that there is nothing to prune.
    pub complete: bool,
}

/// Across every run in `runs_dir`, remove the worktrees of runs that completed at least
/// `older_than` ago, where the folder is clean and its work is already in the source
/// checkout's HEAD. Everything else is kept, each entry with its reason. Unless `apply` is
/// set nothing is changed and the entries say what would be removed.
pub fn prune(runs_dir: &Path, older_than: Duration, apply: bool, now_ms: i64) -> PruneReport {
    prune_observed(runs_dir, older_than, apply, now_ms, &mut |_| {})
}

/// [`prune`], calling `observe` with each worktree's branch when that worktree comes up, before
/// the checks that decide its removal.
fn prune_observed(
    runs_dir: &Path,
    older_than: Duration,
    apply: bool,
    now_ms: i64,
    observe: &mut dyn FnMut(&str),
) -> PruneReport {
    let mut report = PruneReport {
        entries: Vec::new(),
        warnings: Vec::new(),
        complete: true,
    };
    let older_ms = i64::try_from(older_than.as_millis()).unwrap_or(i64::MAX);
    let mut folders: Vec<PathBuf> = match fs::read_dir(runs_dir) {
        Ok(entries) => entries.flatten().map(|entry| entry.path()).collect(),
        // No runs directory yet: no run was ever started, so there is nothing to prune.
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => {
            report.complete = false;
            report
                .warnings
                .push(format!("cannot read {}: {e}", runs_dir.display()));
            Vec::new()
        }
    };
    folders.sort();
    for dir in folders {
        let Some(id) = dir.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if runs::is_run_folder(&dir) && has_worktrees(&dir) {
            prune_run(&dir, id, older_ms, apply, now_ms, observe, &mut report);
        }
    }
    report
}

/// A completed run old enough to prune, held so that no runner can start on it.
struct Candidate {
    lock: File,
    finished_at_ms: i64,
    older_ms: i64,
    now_ms: i64,
}
/// Whether `path` still names the file `held` has open. `None` where that cannot be told.
#[cfg(unix)]
fn same_file(held: &File, path: &Path) -> Option<bool> {
    use std::os::unix::fs::MetadataExt;
    Some(match (held.metadata(), fs::metadata(path)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    })
}
/// Only Unix gives a file an identity that can be compared. A file at the same path proves
/// nothing: it may be a new lock that a runner holds.
#[cfg(not(unix))]
fn same_file(_held: &File, _path: &Path) -> Option<bool> {
    None
}
/// Why a held lock no longer vouches for its run, given what [`same_file`] found.
fn lock_doubt(same: Option<bool>) -> Option<&'static str> {
    match same {
        Some(true) => None,
        Some(false) => Some(
            "the run's lock file was replaced, so the lock this prune holds no longer keeps a runner out",
        ),
        None => Some(
            "this system gives Talaria no way to tell whether the run's lock file was replaced, so the lock this prune holds may not keep a runner out",
        ),
    }
}

/// Why a whole run is left alone, and its finish time when that was read.
struct Left {
    reason: String,
    finished_at_ms: Option<i64>,
}
impl Left {
    fn because(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            finished_at_ms: None,
        }
    }
    fn undated(why: impl std::fmt::Display) -> Self {
        Self::because(format!("the run's finish time cannot be read: {why}"))
    }
}

/// Decide whether the run in `dir` may be pruned at all. A run that may be is returned with
/// its lock held; every doubt leaves the run alone.
fn judge(dir: &Path, older_ms: i64, now_ms: i64) -> (RunStatus, Result<Candidate, Left>) {
    // Read the status before taking our own lock, which the status probe would see as a runner.
    let summary = summarize_run(dir);
    let status = summary.status;
    (status, judge_completed(dir, &summary, older_ms, now_ms))
}
fn judge_completed(
    dir: &Path,
    summary: &runs::RunSummary,
    older_ms: i64,
    now_ms: i64,
) -> Result<Candidate, Left> {
    let status = summary.status;
    match status {
        RunStatus::Completed => {}
        RunStatus::Running | RunStatus::Starting => {
            return Err(Left::because(format!(
                "a runner holds the run (status {})",
                status.label()
            )));
        }
        RunStatus::Unreadable => {
            return Err(Left::because(format!(
                "the run's record cannot be read, so Talaria cannot tell how it ended ({})",
                summary.warning.as_deref().unwrap_or("status unreadable")
            )));
        }
        _ => {
            return Err(Left::because(format!(
                "the run did not complete (status {})",
                status.label()
            )));
        }
    }
    let unsure = |what: &str, error: io::Error, doing: &str| {
        Left::because(format!(
            "cannot {what} ({error}), so Talaria cannot tell that no runner is {doing}"
        ))
    };
    match start_lock_held(dir) {
        Ok(false) => {}
        Ok(true) => return Err(Left::because("a runner is starting on the run")),
        Err(e) => return Err(unsure("test the run's start lock", e, "starting on it")),
    }
    let lock = match OpenOptions::new()
        .read(true)
        .write(true)
        .open(dir.join("run.lock"))
    {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(Left::because(
                "the run has no run.lock, so Talaria cannot tell that no runner is working on it",
            ));
        }
        Err(e) => return Err(unsure("open the run's lock", e, "working on it")),
    };
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => {
            return Err(Left::because("a runner holds the run's lock"));
        }
        Err(fs::TryLockError::Error(e)) => {
            return Err(unsure("lock the run", e, "working on it"));
        }
    }
    // The lock is held from here. What the summary said is read again under it, from the
    // records themselves.
    match read_held(dir, older_ms, now_ms) {
        Ok(finished_at_ms) => Ok(Candidate {
            lock,
            finished_at_ms,
            older_ms,
            now_ms,
        }),
        Err(left) => {
            // Unlocked rather than only closed: a lock outlives its file's closing for as long
            // as a child process that was being started at that moment still has the file.
            let _ = File::unlock(&lock);
            Err(left)
        }
    }
}
/// With the run's lock held: when the run in `dir` completed, read from its journal and its
/// outcome file themselves. An error says why the run is left alone.
fn read_held(dir: &Path, older_ms: i64, now_ms: i64) -> Result<i64, Left> {
    let journal_path = dir.join("journal.jsonl");
    let records = JournalReader::read_from(&journal_path, 0)
        .map(|(records, _)| records)
        .map_err(|e| Left::because(format!("the run's journal cannot be read: {e}")))?;
    let fold = Fold::records(&records)
        .map_err(|e| Left::because(format!("the run's journal cannot be read: {e}")))?;
    if fold.terminal.as_deref() != Some("completed") {
        return Err(Left::because(
            "the run's journal no longer ends with a completed run",
        ));
    }
    if fold.parked > 0 {
        return Err(Left::because(if fold.parked == 1 {
            "1 agent of the run is still waiting for an answer".to_string()
        } else {
            format!(
                "{} agents of the run are still waiting for an answer",
                fold.parked
            )
        }));
    }
    let journal_at = records
        .iter()
        .rev()
        .find(|line| matches!(line.record, Record::RunFinished { .. }))
        .map(|line| line.at_ms)
        .ok_or_else(|| Left::undated("the journal has no finish record"))?;
    let outcome = match fs::read(dir.join("outcome.json")) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(Left::undated("outcome.json is missing"));
        }
        Err(e) => return Err(Left::undated(format!("outcome.json cannot be read: {e}"))),
    };
    let file: OutcomeFile = serde_json::from_slice(&outcome)
        .map_err(|e| Left::undated(format!("outcome.json cannot be read: {e}")))?;
    if file.v != 1 {
        return Err(Left::undated(format!(
            "outcome.json has version {}, which this Talaria does not read",
            file.v
        )));
    }
    if file.outcome != "completed" {
        return Err(Left::because(format!(
            "the run's records disagree: outcome.json says {} where the journal says completed",
            file.outcome
        )));
    }
    if file.finished_at_ms <= 0 {
        return Err(Left::undated("outcome.json carries no finish time"));
    }
    if journal_at <= 0 {
        return Err(Left::undated("the journal's finish record carries no time"));
    }
    // The later of the two times: a run is never taken for older than either record says.
    let finished_at_ms = journal_at.max(file.finished_at_ms);
    if finished_at_ms > now_ms {
        return Err(Left::undated("it is in the future"));
    }
    let age = now_ms - finished_at_ms;
    if age < older_ms {
        return Err(Left {
            reason: format!(
                "the run finished {} ago; only runs that finished at least {} ago are pruned",
                span_text(age),
                span_text(older_ms)
            ),
            finished_at_ms: Some(finished_at_ms),
        });
    }
    Ok(finished_at_ms)
}

impl Candidate {
    /// What changed in the run folder since the run was judged. Anything here means the run
    /// is no longer known to be the one that was judged, so its worktrees stay.
    fn changes(&self, dir: &Path) -> Vec<String> {
        let mut changes = Vec::new();
        if let Some(doubt) = lock_doubt(same_file(&self.lock, &dir.join("run.lock"))) {
            changes.push(doubt.to_string());
        }
        // The journal and the outcome file are read again in full and judged as they were the
        // first time. Their size and time would not do: a replaced file can keep both.
        match read_held(dir, self.older_ms, self.now_ms) {
            Ok(finished_at_ms) if finished_at_ms == self.finished_at_ms => {}
            Ok(_) => changes
                .push("the run's finish time changed while its worktrees were pruned".to_string()),
            Err(left) => changes.push(format!(
                "the run's record changed while its worktrees were pruned: {}",
                left.reason
            )),
        }
        changes
    }
}

/// The snapshot branches that hold work saved from the worktree whose own branch is `branch`.
fn saved_branches(repo: &Path, run_id: &str, branch: &str) -> Result<Vec<String>, String> {
    let under = format!("refs/heads/talaria/wf/{run_id}");
    let output = crate::worktree::safe_git_command(
        repo,
        &[
            "for-each-ref".as_ref(),
            "--format=%(refname)".as_ref(),
            under.as_ref(),
        ],
    )?
    .output()
    .map_err(|e| format!("cannot run git: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr)
            .lines()
            .next()
            .unwrap_or("git for-each-ref failed")
            .trim()
            .to_string());
    }
    let saved = format!("{branch}{SAVED_SUFFIX}");
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix("refs/heads/"))
        .filter(|name| {
            name.strip_prefix(saved.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        })
        .map(str::to_owned)
        .collect())
}

fn prune_run(
    dir: &Path,
    id: &str,
    older_ms: i64,
    apply: bool,
    now_ms: i64,
    observe: &mut dyn FnMut(&str),
    report: &mut PruneReport,
) {
    let (run_status, judged) = judge(dir, older_ms, now_ms);
    let (mut entries, finished_at_ms) = match judged {
        Err(left) => {
            let entries = list(dir).map(|rows| {
                rows.into_iter()
                    .map(|worktree| CleanupEntry {
                        worktree,
                        action: CleanupAction::Kept,
                        reasons: vec![left.reason.clone()],
                        discarded: Vec::new(),
                        deleted_branches: Vec::new(),
                        kept_branches: Vec::new(),
                    })
                    .collect::<Vec<_>>()
            });
            (entries, left.finished_at_ms)
        }
        Ok(candidate) => {
            let entries = provider(dir).and_then(|worktrees| {
                worktrees.prune(!apply, &mut |repo, branch| {
                    observe(branch);
                    let mut reasons = candidate.changes(dir);
                    match saved_branches(repo, id, branch) {
                        Ok(saved) => reasons.extend(saved.into_iter().map(|name| {
                            format!("saved branch {name} holds work an agent left uncommitted")
                        })),
                        Err(e) => reasons.push(format!(
                            "cannot list the run's branches ({e}), so Talaria cannot tell that none holds saved work"
                        )),
                    }
                    reasons
                })
            });
            let _ = File::unlock(&candidate.lock);
            (entries, Some(candidate.finished_at_ms))
        }
    };
    match &mut entries {
        Ok(entries) => label_all(dir, entries.iter_mut().map(|row| &mut row.worktree)),
        Err(e) => report.warnings.push(format!("run {id}: {e}")),
    }
    report.entries.extend(
        entries
            .unwrap_or_default()
            .into_iter()
            .map(|entry| PruneEntry {
                entry,
                run_status,
                finished_at_ms,
            }),
    );
}

/// A length of time in milliseconds as a person reads it, in its two largest units.
pub fn span_text(ms: i64) -> String {
    let minutes = ms.max(0) / 60_000;
    let shown: Vec<String> = [
        (minutes / 1440, "day"),
        (minutes / 60 % 24, "hour"),
        (minutes % 60, "minute"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .take(2)
    .map(|(count, unit)| format!("{count} {unit}{}", if count == 1 { "" } else { "s" }))
    .collect();
    if shown.is_empty() {
        "less than a minute".to_string()
    } else {
        shown.join(" ")
    }
}

/// Remove the run's worktrees as `GitWorktrees::clean_up` describes. A run that a runner holds
/// is always refused. A run without a recorded end is refused unless `force` is set. While it
/// works, this takes the run's own lock, so a runner cannot start on the run in between.
pub fn clean_up(
    run_dir: &Path,
    force: bool,
    dry_run: bool,
) -> Result<CleanupOutcome, CleanupError> {
    // Read the status before taking our own lock, which the status probe would see as a runner.
    let status = summarize_run(run_dir).status;
    if !force && !status.is_finished() {
        return Err(match runner_alive(run_dir) {
            Ok(false) => CleanupError::NotFinished(status),
            Ok(true) => CleanupError::Running,
            Err(e) => CleanupError::Failed(format!("cannot probe run.lock: {e}")),
        });
    }
    let held = match OpenOptions::new()
        .read(true)
        .write(true)
        .open(run_dir.join("run.lock"))
    {
        Ok(file) => Some(file),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(CleanupError::Failed(format!("cannot open run.lock: {e}"))),
    };
    if let Some(file) = &held {
        match file.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Err(CleanupError::Running),
            Err(fs::TryLockError::Error(e)) => {
                return Err(CleanupError::Failed(format!("cannot lock the run: {e}")));
            }
        }
    }
    let result = (|| {
        if !has_worktrees(run_dir) {
            return Ok(CleanupOutcome {
                entries: Vec::new(),
                status,
            });
        }
        let mut entries = provider(run_dir)?.clean_up(force, dry_run)?;
        label_all(run_dir, entries.iter_mut().map(|row| &mut row.worktree));
        Ok(CleanupOutcome { entries, status })
    })()
    .map_err(CleanupError::Failed);
    if let Some(file) = held {
        let _ = File::unlock(&file);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktree::CleanupAction;
    use std::{ffi::OsStr, process::Command};

    fn git(repo: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args.iter().map(OsStr::new))
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    const RUN_ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

    struct Fixture {
        _temp: tempfile::TempDir,
        repo: PathBuf,
        run: PathBuf,
    }

    fn started() -> Value {
        serde_json::json!({"t":"run_started","run_id":RUN_ID,"script_sha256":"b".repeat(64)})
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

    /// A run folder with a manifest and a journal holding `records`.
    fn fixture(records: &[Value]) -> Fixture {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-b", "main"]);
        git(&repo, &["commit", "--allow-empty", "-m", "base"]);
        let run = temp.path().join(RUN_ID);
        fs::create_dir(&run).unwrap();
        fs::write(run.join("run.lock"), "").unwrap();
        fs::write(
            run.join("launch.json"),
            serde_json::json!({"cwd": repo}).to_string(),
        )
        .unwrap();
        fs::write(
            run.join("manifest.json"),
            serde_json::json!({"v":1,"run_id":RUN_ID,"created_at_ms":1000,
                "workflow":{"name":"fixture","script_sha256":"b".repeat(64)},"args":null,
                "started_at_ms":1000,"seed":7,"profile":"fixture","on_unknown":"wait",
                "talaria_version":"0.7.0","hermes":{},"roster":{},"approval_policy":{}})
            .to_string(),
        )
        .unwrap();
        let mut journal = String::new();
        for (index, record) in records.iter().enumerate() {
            let mut line = record.clone();
            line["v"] = 1.into();
            line["seq"] = (index + 1).into();
            line["at_ms"] = index.into();
            journal.push_str(&format!("{line}\n"));
        }
        fs::write(run.join("journal.jsonl"), journal).unwrap();
        Fixture {
            _temp: temp,
            repo,
            run,
        }
    }

    fn done() -> Fixture {
        fixture(&[started(), finished("completed")])
    }

    #[test]
    fn oversized_journal_is_not_read_for_worktree_labels() {
        let fixture = fixture(&[started(), intent()]);
        File::create(fixture.run.join("journal.jsonl"))
            .unwrap()
            .set_len(64 * 1024 * 1024 + 1)
            .unwrap();
        assert!(agent_labels(&fixture.run).is_empty());
    }

    impl Fixture {
        fn tree(&self, digit: char) -> PathBuf {
            GitWorktrees::new(self.run.clone(), self.repo.clone(), RUN_ID.into())
                .for_call(&digit.to_string().repeat(64), 0)
                .unwrap()
        }
        fn hold(&self) -> File {
            let holder = File::options()
                .read(true)
                .write(true)
                .open(self.run.join("run.lock"))
                .unwrap();
            holder.try_lock().unwrap();
            holder
        }
    }

    #[test]
    fn labels_come_from_the_journal_and_damaged_lines_are_skipped() {
        let f = done();
        f.tree('a');
        f.tree('b');
        let call = |digit: char, label: &str| serde_json::json!({"t":"call_intent","call_id":{"digest":digit.to_string().repeat(64),"occurrence":0},"label":label});
        fs::write(
            f.run.join("journal.jsonl"),
            format!(
                "{}\nnot json at all\n{}\n{{\"t\":\"call_intent\"",
                call('a', "reviewer"),
                call('b', "")
            ),
        )
        .unwrap();
        let rows = list(&f.run).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].agent.as_deref(), Some("reviewer"));
        assert_eq!(rows[1].agent, None);
        assert!(rows.iter().all(|r| r.run_id == RUN_ID));
    }

    #[test]
    fn a_run_without_worktrees_lists_nothing_and_needs_no_launch_file() {
        let f = done();
        fs::remove_file(f.run.join("launch.json")).unwrap();
        assert!(list(&f.run).unwrap().is_empty());
        assert!(clean_up(&f.run, false, false).unwrap().entries.is_empty());
    }

    #[test]
    fn a_missing_launch_file_is_reported_when_worktrees_exist() {
        let f = done();
        f.tree('a');
        fs::remove_file(f.run.join("launch.json")).unwrap();
        assert!(list(&f.run).unwrap_err().contains("launch.json"));
    }

    #[test]
    fn a_run_a_runner_holds_is_refused_even_with_force_and_nothing_changes() {
        // One run with a recorded end, one without: a held lock refuses both, even with force.
        for records in [
            vec![started(), finished("completed")],
            vec![started(), intent()],
        ] {
            let f = fixture(&records);
            let tree = f.tree('a');
            let holder = f.hold();
            for (force, dry_run) in [(false, false), (true, false), (false, true), (true, true)] {
                assert_eq!(
                    clean_up(&f.run, force, dry_run).unwrap_err(),
                    CleanupError::Running,
                    "force={force} dry_run={dry_run}"
                );
            }
            assert!(tree.exists());
            // Listing only reads, so it still works on a running run.
            assert_eq!(list(&f.run).unwrap().len(), 1);
            holder.unlock().unwrap();
        }
    }

    #[test]
    fn a_finished_run_is_cleaned_without_force_whatever_its_outcome() {
        for outcome in [
            "completed",
            "completed_with_failures",
            "budget_exhausted",
            "failed",
            "aborted",
        ] {
            let f = fixture(&[started(), finished(outcome)]);
            let tree = f.tree('a');
            let done = clean_up(&f.run, false, false).unwrap();
            assert!(done.status.is_finished(), "{outcome}");
            assert_eq!(done.entries[0].action, CleanupAction::Removed, "{outcome}");
            assert!(!tree.exists());
        }
    }

    #[test]
    fn an_interrupted_or_parked_or_unreadable_run_is_refused_without_force() {
        let cases = [
            (vec![started(), intent()], RunStatus::Interrupted),
            (vec![started(), intent(), attention()], RunStatus::Parked),
            (Vec::new(), RunStatus::Unreadable),
        ];
        for (records, expected) in cases {
            let f = fixture(&records);
            if expected == RunStatus::Unreadable {
                fs::remove_file(f.run.join("manifest.json")).unwrap();
            }
            let tree = f.tree('a');
            for dry_run in [false, true] {
                assert_eq!(
                    clean_up(&f.run, false, dry_run).unwrap_err(),
                    CleanupError::NotFinished(expected),
                    "{expected:?} dry_run={dry_run}"
                );
            }
            assert!(tree.exists(), "{expected:?}");
            assert_eq!(list(&f.run).unwrap().len(), 1);
        }
    }

    #[test]
    fn force_removes_an_unfinished_runs_worktrees_and_reports_its_status() {
        let cases = [
            (vec![started(), intent()], RunStatus::Interrupted),
            (vec![started(), intent(), attention()], RunStatus::Parked),
        ];
        for (records, expected) in cases {
            let f = fixture(&records);
            let tree = f.tree('a');
            let preview = clean_up(&f.run, true, true).unwrap();
            assert_eq!(preview.status, expected);
            assert_eq!(preview.entries[0].action, CleanupAction::WouldRemove);
            assert!(tree.exists());
            let done = clean_up(&f.run, true, false).unwrap();
            assert_eq!(done.status, expected);
            assert_eq!(done.entries[0].action, CleanupAction::Removed);
            assert!(!tree.exists());
        }
    }

    #[test]
    fn cleanup_frees_the_runs_lock_when_it_is_done() {
        let f = done();
        f.tree('a');
        clean_up(&f.run, false, false).unwrap();
        let probe = File::options()
            .read(true)
            .write(true)
            .open(f.run.join("run.lock"))
            .unwrap();
        assert!(probe.try_lock().is_ok());
    }
}

#[cfg(test)]
mod prune_tests {
    use super::*;
    use crate::worktree::CleanupAction;
    use std::{cell::Cell, ffi::OsStr, process::Command};

    const DAY: i64 = 86_400_000;
    const NOW: i64 = 400 * DAY;
    const WEEK: Duration = Duration::from_secs(7 * 86_400);

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args.iter().map(OsStr::new))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    /// A source repository and a runs directory beside it.
    struct Yard {
        _temp: tempfile::TempDir,
        repo: PathBuf,
        runs: PathBuf,
        made: Cell<u32>,
    }
    struct Run {
        id: String,
        dir: PathBuf,
    }

    fn summary() -> Value {
        serde_json::json!({"completed":0,"failed":0,"skipped":0,"parked":0,"unfinished":0})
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
    fn write_journal(dir: &Path, lines: &[(Value, i64)]) {
        let mut text = String::new();
        for (index, (record, at_ms)) in lines.iter().enumerate() {
            let mut line = record.clone();
            line["v"] = 1.into();
            line["seq"] = (index + 1).into();
            line["at_ms"] = (*at_ms).into();
            text.push_str(&format!("{line}\n"));
        }
        fs::write(dir.join("journal.jsonl"), text).unwrap();
    }
    fn write_outcome(dir: &Path, outcome: &str, finished_at_ms: i64) {
        fs::write(
            dir.join("outcome.json"),
            serde_json::json!({"v":1,"outcome":outcome,"finished_at_ms":finished_at_ms,
                "summary":summary()})
            .to_string(),
        )
        .unwrap();
    }

    impl Yard {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let repo = temp.path().join("repo");
            fs::create_dir(&repo).unwrap();
            git(&repo, &["init", "-b", "main"]);
            fs::write(repo.join("base.txt"), "base\n").unwrap();
            fs::write(repo.join(".gitignore"), "*.env\ntarget\n").unwrap();
            git(&repo, &["add", "."]);
            git(&repo, &["commit", "-m", "base"]);
            let runs = temp.path().join("runs");
            fs::create_dir(&runs).unwrap();
            Self {
                _temp: temp,
                repo,
                runs,
                made: Cell::new(0),
            }
        }
        /// A run folder whose journal holds a start and then `rest`.
        fn run_with(&self, rest: &[(Value, i64)]) -> Run {
            let number = self.made.get() + 1;
            self.made.set(number);
            let id = format!("01ARZ3NDEKTSV4RRFFQ69G5F{number:02}");
            let dir = self.runs.join(&id);
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("run.lock"), "").unwrap();
            fs::write(
                dir.join("launch.json"),
                serde_json::json!({"cwd": self.repo}).to_string(),
            )
            .unwrap();
            fs::write(
                dir.join("manifest.json"),
                serde_json::json!({"v":1,"run_id":id,"created_at_ms":1000,
                    "workflow":{"name":"fixture","script_sha256":"b".repeat(64)},"args":null,
                    "started_at_ms":i64::from(number),"seed":7,"profile":"fixture",
                    "on_unknown":"wait","talaria_version":"0.7.0","hermes":{},"roster":{},
                    "approval_policy":{}})
                .to_string(),
            )
            .unwrap();
            let mut lines = vec![(
                serde_json::json!({"t":"run_started","run_id":id,"script_sha256":"b".repeat(64)}),
                1000,
            )];
            lines.extend(rest.iter().cloned());
            write_journal(&dir, &lines);
            Run { id, dir }
        }
        /// A run that ended with `outcome` this many days before [`NOW`], as both its journal
        /// and its outcome file record it.
        fn ended(&self, outcome: &str, days_ago: i64) -> Run {
            let at = NOW - days_ago * DAY;
            let run = self.run_with(&[(
                serde_json::json!({"t":"run_finished","outcome":outcome,"summary":summary()}),
                at,
            )]);
            write_outcome(&run.dir, outcome, at);
            run
        }
        fn completed(&self, days_ago: i64) -> Run {
            self.ended("completed", days_ago)
        }
        fn tree(&self, run: &Run, digit: char) -> PathBuf {
            GitWorktrees::new(run.dir.clone(), self.repo.clone(), run.id.clone())
                .for_call(&digit.to_string().repeat(64), 0)
                .unwrap()
        }
        fn branch(run: &Run, digit: char) -> String {
            format!("talaria/wf/{}/{}-0", run.id, digit.to_string().repeat(64))
        }
        fn sidecar(run: &Run, digit: char) -> PathBuf {
            run.dir
                .join("worktrees")
                .join(format!("{}-0.json", digit.to_string().repeat(64)))
        }
        fn has_branch(&self, name: &str) -> bool {
            !git(&self.repo, &["branch", "--list", name]).is_empty()
        }
        fn tip(&self, name: &str) -> String {
            git(&self.repo, &["rev-parse", &format!("refs/heads/{name}")])
        }
        /// Save a snapshot branch for the worktree of `run`, as a failed agent's leftovers get.
        fn save(&self, run: &Run, digit: char) -> String {
            let branch = Self::branch(run, digit);
            let saved = format!("{branch}{}", crate::worktree::SAVED_SUFFIX);
            git(&self.repo, &["branch", &saved, &branch]);
            saved
        }
        fn prune(&self, apply: bool) -> PruneReport {
            prune(&self.runs, WEEK, apply, NOW)
        }
    }
    fn hold(run: &Run) -> File {
        let holder = File::options()
            .read(true)
            .write(true)
            .open(run.dir.join("run.lock"))
            .unwrap();
        holder.try_lock().unwrap();
        holder
    }
    /// Let a held lock go at once. Closing the file alone can leave it held for a moment,
    /// while a child process another test is starting still has the file.
    fn let_go(holder: File) {
        holder.unlock().unwrap();
    }
    fn entry<'a>(report: &'a PruneReport, tree: &Path) -> &'a PruneEntry {
        report
            .entries
            .iter()
            .find(|e| e.entry.worktree.path == tree)
            .unwrap_or_else(|| panic!("no entry for {}: {report:?}", tree.display()))
    }
    fn said(entry: &PruneEntry) -> String {
        entry.entry.reasons.join("; ")
    }
    fn kept(report: &PruneReport, tree: &Path, why: &str) {
        let entry = entry(report, tree);
        assert_eq!(
            entry.entry.action,
            CleanupAction::Kept,
            "{}: {entry:?}",
            tree.display()
        );
        assert!(
            said(entry).contains(why),
            "wanted '{why}' in '{}'",
            said(entry)
        );
    }

    #[test]
    fn only_old_clean_merged_worktrees_of_completed_runs_are_pruned_and_the_rest_say_why() {
        let y = Yard::new();
        let old = y.completed(8);
        let old_tree = y.tree(&old, 'a');
        let recent = y.completed(2);
        let recent_tree = y.tree(&recent, 'a');
        let dirty = y.completed(30);
        let dirty_tree = y.tree(&dirty, 'a');
        fs::write(dirty_tree.join("base.txt"), "edited\n").unwrap();
        let untracked = y.completed(30);
        let untracked_tree = y.tree(&untracked, 'a');
        fs::write(untracked_tree.join("new.txt"), "x").unwrap();
        let ignored = y.completed(30);
        let ignored_tree = y.tree(&ignored, 'a');
        fs::write(ignored_tree.join("local.env"), "KEY=1").unwrap();
        let unmerged = y.completed(30);
        let unmerged_tree = y.tree(&unmerged, 'a');
        git(&unmerged_tree, &["commit", "--allow-empty", "-m", "work"]);
        let failed = y.ended("failed", 30);
        let failed_tree = y.tree(&failed, 'a');
        let failed_saved = y.save(&failed, 'a');
        let aborted = y.ended("aborted", 30);
        let aborted_tree = y.tree(&aborted, 'a');
        let aborted_saved = y.save(&aborted, 'a');
        let with_failures = y.ended("completed_with_failures", 30);
        let with_failures_tree = y.tree(&with_failures, 'a');
        let over_budget = y.ended("budget_exhausted", 30);
        let over_budget_tree = y.tree(&over_budget, 'a');
        let parked = y.run_with(&[(intent(), 2000), (attention(), 3000)]);
        let parked_tree = y.tree(&parked, 'a');
        let interrupted = y.run_with(&[(intent(), 2000)]);
        let interrupted_tree = y.tree(&interrupted, 'a');
        let running = y.run_with(&[(intent(), 2000)]);
        let running_tree = y.tree(&running, 'a');
        let _runner = hold(&running);
        let locked = y.completed(30);
        let locked_tree = y.tree(&locked, 'a');
        let _closing = hold(&locked);
        let lockless = y.completed(30);
        let lockless_tree = y.tree(&lockless, 'a');
        fs::remove_file(lockless.dir.join("run.lock")).unwrap();
        let no_outcome = y.completed(30);
        let no_outcome_tree = y.tree(&no_outcome, 'a');
        fs::remove_file(no_outcome.dir.join("outcome.json")).unwrap();
        let torn_outcome = y.completed(30);
        let torn_outcome_tree = y.tree(&torn_outcome, 'a');
        fs::write(torn_outcome.dir.join("outcome.json"), "{\"v\":1,").unwrap();
        let timeless = y.completed(30);
        let timeless_tree = y.tree(&timeless, 'a');
        write_outcome(&timeless.dir, "completed", 0);
        let undated = y.run_with(&[(
            serde_json::json!({"t":"run_finished","outcome":"completed","summary":summary()}),
            0,
        )]);
        write_outcome(&undated.dir, "completed", NOW - 30 * DAY);
        let undated_tree = y.tree(&undated, 'a');
        let future = y.completed(-1);
        let future_tree = y.tree(&future, 'a');
        let disputed = y.completed(30);
        let disputed_tree = y.tree(&disputed, 'a');
        write_outcome(&disputed.dir, "failed", NOW - 30 * DAY);
        let repaired = y.completed(30);
        let repaired_tree = y.tree(&repaired, 'a');
        let repaired_saved = y.save(&repaired, 'a');
        let switched = y.completed(30);
        let switched_tree = y.tree(&switched, 'a');
        git(&switched_tree, &["switch", "-c", "agent-own"]);
        let detached = y.completed(30);
        let detached_tree = y.tree(&detached, 'a');
        git(&detached_tree, &["switch", "--detach"]);
        // The script returned while one agent still waited for an answer.
        let at = NOW - 30 * DAY;
        let waiting = y.run_with(&[
            (intent(), 2000),
            (attention(), 3000),
            (
                serde_json::json!({"t":"run_finished","outcome":"completed","summary":summary()}),
                at,
            ),
        ]);
        write_outcome(&waiting.dir, "completed", at);
        let waiting_tree = y.tree(&waiting, 'a');
        // A run that never used worktrees is not part of a prune at all.
        let plain = y.completed(30);

        let all = [
            (&old, &old_tree),
            (&recent, &recent_tree),
            (&dirty, &dirty_tree),
            (&untracked, &untracked_tree),
            (&ignored, &ignored_tree),
            (&unmerged, &unmerged_tree),
            (&failed, &failed_tree),
            (&aborted, &aborted_tree),
            (&with_failures, &with_failures_tree),
            (&over_budget, &over_budget_tree),
            (&parked, &parked_tree),
            (&interrupted, &interrupted_tree),
            (&running, &running_tree),
            (&locked, &locked_tree),
            (&lockless, &lockless_tree),
            (&no_outcome, &no_outcome_tree),
            (&torn_outcome, &torn_outcome_tree),
            (&timeless, &timeless_tree),
            (&undated, &undated_tree),
            (&future, &future_tree),
            (&disputed, &disputed_tree),
            (&repaired, &repaired_tree),
            (&switched, &switched_tree),
            (&detached, &detached_tree),
            (&waiting, &waiting_tree),
        ];
        let saved = [&failed_saved, &aborted_saved, &repaired_saved];
        let saved_tips: Vec<String> = saved.iter().map(|name| y.tip(name)).collect();
        let intact = |skip: Option<&Path>| {
            for (run, tree) in all {
                if Some(tree.as_path()) == skip {
                    continue;
                }
                assert!(tree.exists(), "{} is gone", tree.display());
                assert!(y.has_branch(&Yard::branch(run, 'a')), "{}", run.id);
                assert!(Yard::sidecar(run, 'a').exists(), "{}", run.id);
            }
            assert!(y.has_branch("agent-own"));
            let tips: Vec<String> = saved.iter().map(|name| y.tip(name)).collect();
            assert_eq!(tips, saved_tips, "a saved branch moved");
        };
        let check_kept = |report: &PruneReport| {
            kept(
                report,
                &recent_tree,
                "the run finished 2 days ago; only runs that finished at least 7 days ago are pruned",
            );
            kept(
                report,
                &dirty_tree,
                "1 uncommitted changed file in the folder",
            );
            kept(
                report,
                &untracked_tree,
                "1 uncommitted changed file in the folder",
            );
            kept(
                report,
                &ignored_tree,
                "holds 1 ignored file or folder that removal would delete",
            );
            kept(
                report,
                &unmerged_tree,
                "1 commit not contained in the source checkout's HEAD",
            );
            kept(
                report,
                &failed_tree,
                "the run did not complete (status failed)",
            );
            kept(
                report,
                &aborted_tree,
                "the run did not complete (status aborted)",
            );
            kept(
                report,
                &with_failures_tree,
                "the run did not complete (status completed with failures)",
            );
            kept(
                report,
                &over_budget_tree,
                "the run did not complete (status budget exhausted)",
            );
            kept(
                report,
                &parked_tree,
                "the run did not complete (status parked)",
            );
            kept(
                report,
                &interrupted_tree,
                "the run did not complete (status interrupted)",
            );
            kept(
                report,
                &running_tree,
                "a runner holds the run (status running)",
            );
            kept(report, &locked_tree, "a runner holds the run's lock");
            kept(
                report,
                &lockless_tree,
                "the run has no run.lock, so Talaria cannot tell that no runner is working on it",
            );
            kept(
                report,
                &no_outcome_tree,
                "the run's finish time cannot be read: outcome.json is missing",
            );
            kept(
                report,
                &torn_outcome_tree,
                "the run's finish time cannot be read: outcome.json cannot be read",
            );
            kept(
                report,
                &timeless_tree,
                "the run's finish time cannot be read: outcome.json carries no finish time",
            );
            kept(
                report,
                &undated_tree,
                "the run's finish time cannot be read: the journal's finish record carries no time",
            );
            kept(
                report,
                &future_tree,
                "the run's finish time cannot be read: it is in the future",
            );
            kept(
                report,
                &disputed_tree,
                "outcome.json says failed where the journal says completed",
            );
            kept(
                report,
                &repaired_tree,
                &format!("saved branch {repaired_saved} holds work an agent left uncommitted"),
            );
            kept(
                report,
                &switched_tree,
                "the folder has branch agent-own checked out, not the branch the run made for it",
            );
            kept(
                report,
                &detached_tree,
                "the folder does not have the branch the run made for it checked out",
            );
            kept(
                report,
                &waiting_tree,
                "1 agent of the run is still waiting for an answer",
            );
            for entry in &report.entries {
                if entry.entry.action == CleanupAction::Kept {
                    assert!(
                        entry.entry.reasons.iter().all(|reason| !reason.is_empty())
                            && !entry.entry.reasons.is_empty(),
                        "a kept entry without a reason: {entry:?}"
                    );
                }
            }
        };

        // A preview decides everything and changes nothing.
        let preview = y.prune(false);
        assert!(preview.warnings.is_empty(), "{:?}", preview.warnings);
        assert_eq!(preview.entries.len(), all.len());
        let would = entry(&preview, &old_tree);
        assert_eq!(would.entry.action, CleanupAction::WouldRemove, "{would:?}");
        assert_eq!(would.entry.deleted_branches, [Yard::branch(&old, 'a')]);
        assert_eq!(would.run_status, RunStatus::Completed);
        assert_eq!(would.finished_at_ms, Some(NOW - 8 * DAY));
        assert_eq!(would.entry.worktree.agent.as_deref(), None);
        assert_eq!(
            preview
                .entries
                .iter()
                .filter(|e| e.entry.action != CleanupAction::Kept)
                .count(),
            1
        );
        check_kept(&preview);
        assert_eq!(
            entry(&preview, &recent_tree).finished_at_ms,
            Some(NOW - 2 * DAY)
        );
        assert_eq!(entry(&preview, &failed_tree).run_status, RunStatus::Failed);
        intact(None);
        // The preview is the same however often it is asked for.
        assert_eq!(y.prune(false), preview);
        intact(None);

        // Applying removes exactly what the preview named.
        let applied = y.prune(true);
        assert!(applied.warnings.is_empty(), "{:?}", applied.warnings);
        assert_eq!(applied.entries.len(), all.len());
        let removed = entry(&applied, &old_tree);
        assert_eq!(removed.entry.action, CleanupAction::Removed, "{removed:?}");
        assert!(!old_tree.exists());
        assert!(!y.has_branch(&Yard::branch(&old, 'a')));
        assert!(!Yard::sidecar(&old, 'a').exists());
        check_kept(&applied);
        intact(Some(&old_tree));
        // Nothing else of the pruned run goes: its record of what happened stays readable.
        assert!(old.dir.join("journal.jsonl").exists());
        assert!(old.dir.join("outcome.json").exists());
        assert!(plain.dir.join("journal.jsonl").exists());

        // Applying again finds nothing to remove and changes nothing.
        let again = y.prune(true);
        assert_eq!(again.entries.len(), all.len() - 1);
        assert!(
            again
                .entries
                .iter()
                .all(|e| e.entry.action == CleanupAction::Kept),
            "{again:?}"
        );
        check_kept(&again);
        intact(Some(&old_tree));
        let kept_before: Vec<_> = applied
            .entries
            .iter()
            .filter(|e| e.entry.action == CleanupAction::Kept)
            .collect();
        assert_eq!(again.entries.iter().collect::<Vec<_>>(), kept_before);
    }

    #[test]
    fn build_output_goes_with_a_pruned_worktree_and_an_unproven_folder_keeps_it() {
        let y = Yard::new();
        // A build folder that carries the marker cargo writes into one.
        let built = y.completed(30);
        let built_tree = y.tree(&built, 'a');
        fs::create_dir(built_tree.join("target")).unwrap();
        fs::write(built_tree.join("target/CACHEDIR.TAG"), "x").unwrap();
        fs::write(built_tree.join("target/out.bin"), "x").unwrap();
        // A folder with the same name and nothing that shows what it is.
        let unproven = y.completed(30);
        let unproven_tree = y.tree(&unproven, 'a');
        fs::create_dir(unproven_tree.join("target")).unwrap();
        fs::write(unproven_tree.join("target/notes.txt"), "x").unwrap();

        let preview = y.prune(false);
        let would = entry(&preview, &built_tree);
        assert_eq!(would.entry.action, CleanupAction::WouldRemove, "{would:?}");
        assert_eq!(
            would.entry.discarded,
            ["1 verified build output folder deleted with the folder"]
        );
        kept(
            &preview,
            &unproven_tree,
            "holds 1 ignored file or folder that removal would delete (not verified build output)",
        );
        assert!(built_tree.join("target/out.bin").exists());

        let applied = y.prune(true);
        let removed = entry(&applied, &built_tree);
        assert_eq!(removed.entry.action, CleanupAction::Removed, "{removed:?}");
        assert_eq!(removed.entry.discarded, would.entry.discarded);
        assert!(!built_tree.exists());
        kept(&applied, &unproven_tree, "not verified build output");
        assert!(unproven_tree.join("target/notes.txt").exists());
    }

    #[test]
    fn an_entry_carries_its_action_and_reasons_as_json() {
        let y = Yard::new();
        let old = y.completed(8);
        let old_tree = y.tree(&old, 'a');
        let recent = y.completed(2);
        let recent_tree = y.tree(&recent, 'a');
        let body = serde_json::to_value(y.prune(false)).unwrap();
        let rows = body["entries"].as_array().unwrap();
        let row = |tree: &Path| {
            rows.iter()
                .find(|row| row["path"] == tree.to_string_lossy().as_ref())
                .unwrap()
        };
        let would = row(&old_tree);
        assert_eq!(would["action"], "would_remove", "{would}");
        assert_eq!(would["run_id"], old.id.as_str());
        assert_eq!(would["run_status"], "completed");
        assert_eq!(would["finished_at_ms"], NOW - 8 * DAY);
        assert_eq!(would["reasons"], serde_json::json!([]));
        assert_eq!(
            would["deleted_branches"],
            serde_json::json!([Yard::branch(&old, 'a')])
        );
        let kept = row(&recent_tree);
        assert_eq!(kept["action"], "kept", "{kept}");
        assert_eq!(
            kept["reasons"],
            serde_json::json!([
                "the run finished 2 days ago; only runs that finished at least 7 days ago are pruned"
            ])
        );
        assert_eq!(body["warnings"], serde_json::json!([]));
    }

    #[test]
    fn a_shorter_age_prunes_younger_runs_and_no_age_prunes_every_completed_one() {
        let y = Yard::new();
        let recent = y.completed(2);
        let recent_tree = y.tree(&recent, 'a');
        let hour = Duration::from_secs(3600);
        let fresh = y.run_with(&[(
            serde_json::json!({"t":"run_finished","outcome":"completed","summary":summary()}),
            NOW - 90 * 60_000,
        )]);
        write_outcome(&fresh.dir, "completed", NOW - 90 * 60_000);
        let fresh_tree = y.tree(&fresh, 'a');

        let report = prune(&y.runs, 3 * 24 * hour, true, NOW);
        kept(
            &report,
            &recent_tree,
            "the run finished 2 days ago; only runs that finished at least 3 days ago are pruned",
        );
        let report = prune(&y.runs, 36 * hour, true, NOW);
        assert_eq!(
            entry(&report, &recent_tree).entry.action,
            CleanupAction::Removed
        );
        kept(
            &report,
            &fresh_tree,
            "the run finished 1 hour 30 minutes ago; only runs that finished at least 1 day 12 hours ago are pruned",
        );
        let report = prune(&y.runs, Duration::ZERO, true, NOW);
        assert_eq!(
            entry(&report, &fresh_tree).entry.action,
            CleanupAction::Removed
        );
        assert!(!fresh_tree.exists() && !recent_tree.exists());
    }

    #[test]
    fn a_candidate_that_changes_between_the_preview_and_the_removal_is_kept_with_the_reason() {
        let y = Yard::new();
        let run = y.completed(30);
        let tree = y.tree(&run, 'a');
        let would = |report: &PruneReport| entry(report, &tree).entry.action;
        assert_eq!(would(&y.prune(false)), CleanupAction::WouldRemove);

        // A runner takes the run after the preview.
        let runner = hold(&run);
        kept(&y.prune(true), &tree, "a runner holds the run's lock");
        assert!(tree.exists());
        let_go(runner);

        // An ignored file appears in the folder after the preview.
        assert_eq!(would(&y.prune(false)), CleanupAction::WouldRemove);
        fs::write(tree.join("local.env"), "KEY=1").unwrap();
        kept(
            &y.prune(true),
            &tree,
            "holds 1 ignored file or folder that removal would delete",
        );
        assert!(tree.join("local.env").exists());
        fs::remove_file(tree.join("local.env")).unwrap();

        // A saved branch appears after the preview.
        assert_eq!(would(&y.prune(false)), CleanupAction::WouldRemove);
        let saved = y.save(&run, 'a');
        let tip = y.tip(&saved);
        kept(
            &y.prune(true),
            &tree,
            "holds work an agent left uncommitted",
        );
        assert!(tree.exists());
        assert_eq!(y.tip(&saved), tip);
        git(&y.repo, &["branch", "-D", &saved]);

        // The run is resumed and fails after the preview.
        assert_eq!(would(&y.prune(false)), CleanupAction::WouldRemove);
        let ended = fs::read(run.dir.join("journal.jsonl")).unwrap();
        let outcome = fs::read(run.dir.join("outcome.json")).unwrap();
        write_journal(
            &run.dir,
            &[
                (
                    serde_json::json!({"t":"run_started","run_id":run.id,
                        "script_sha256":"b".repeat(64)}),
                    1000,
                ),
                (
                    serde_json::json!({"t":"run_finished","outcome":"failed","summary":summary()}),
                    NOW - 30 * DAY,
                ),
            ],
        );
        kept(
            &y.prune(true),
            &tree,
            "the run did not complete (status failed)",
        );
        assert!(tree.exists());
        fs::write(run.dir.join("journal.jsonl"), ended).unwrap();
        fs::write(run.dir.join("outcome.json"), outcome).unwrap();

        // Left alone, it goes.
        assert_eq!(would(&y.prune(true)), CleanupAction::Removed);
        assert!(!tree.exists());
    }

    /// Prune with `apply`, running `once` when the first worktree comes up for its checks.
    fn prune_and(y: &Yard, once: impl FnOnce()) -> PruneReport {
        let mut once = Some(once);
        prune_observed(&y.runs, WEEK, true, NOW, &mut |_| {
            if let Some(act) = once.take() {
                act();
            }
        })
    }

    #[test]
    fn each_worktree_is_examined_again_right_before_its_own_removal() {
        let y = Yard::new();
        let run = y.completed(30);
        let (first, second) = (y.tree(&run, 'a'), y.tree(&run, 'b'));
        // While the first worktree is being decided, the second one gains an ignored file.
        let report = prune_and(&y, || {
            fs::write(second.join("local.env"), "KEY=1").unwrap();
        });
        assert_eq!(entry(&report, &first).entry.action, CleanupAction::Removed);
        kept(
            &report,
            &second,
            "holds 1 ignored file or folder that removal would delete",
        );
        assert!(!first.exists());
        assert!(second.join("local.env").exists());
        assert!(y.has_branch(&Yard::branch(&run, 'b')));
    }

    #[test]
    fn a_finished_agents_saved_work_stays_until_a_person_removes_it() {
        let y = Yard::new();
        let run = y.completed(30);
        let tree = y.tree(&run, 'a');
        fs::write(tree.join("notes.txt"), "x").unwrap();
        let name = format!("{}{SAVED_SUFFIX}", Yard::branch(&run, 'a'));
        crate::worktree::save_agent_worktree(&run.dir, &tree, &name, "saved").unwrap();
        let tip = y.tip(&name);
        let row = list(&run.dir).unwrap().remove(0);
        assert_eq!((row.changed_files, row.saved.len()), (1, 1));
        assert_eq!(row.saved[0].branch, name);
        // The files are still in the folder: neither a prune nor a plain removal takes it.
        let holds = format!("saved branch {name} holds work an agent left uncommitted");
        kept(&y.prune(true), &tree, &holds);
        let done = clean_up(&run.dir, false, false).unwrap();
        assert_eq!(done.entries[0].action, CleanupAction::Kept);
        assert_eq!(
            done.entries[0].reasons,
            ["1 uncommitted changed file in the folder"]
        );
        // Somebody took the files out: a prune still leaves the folder to a person.
        fs::remove_file(tree.join("notes.txt")).unwrap();
        kept(&y.prune(true), &tree, &holds);
        assert!(tree.exists());
        let done = clean_up(&run.dir, false, false).unwrap();
        assert_eq!(done.entries[0].action, CleanupAction::Removed);
        assert!(!tree.exists());
        // The saved copy outlives the folder.
        assert_eq!(y.tip(&name), tip);
    }

    #[test]
    fn a_saved_branch_that_appears_while_pruning_keeps_its_worktree() {
        let y = Yard::new();
        let run = y.completed(30);
        let (first, second) = (y.tree(&run, 'a'), y.tree(&run, 'b'));
        let saved = Cell::new(None);
        let report = prune_and(&y, || {
            let name = y.save(&run, 'b');
            saved.set(Some((y.tip(&name), name)));
        });
        let (tip, name) = saved.take().unwrap();
        assert_eq!(entry(&report, &first).entry.action, CleanupAction::Removed);
        kept(
            &report,
            &second,
            &format!("saved branch {name} holds work an agent left uncommitted"),
        );
        assert!(second.exists());
        assert_eq!(y.tip(&name), tip);
    }

    #[test]
    fn a_run_whose_record_changes_while_pruning_keeps_every_worktree_still_there() {
        // The journal grows: the run is no longer the one that was judged.
        let y = Yard::new();
        let run = y.completed(30);
        let (first, second) = (y.tree(&run, 'a'), y.tree(&run, 'b'));
        let report = prune_and(&y, || {
            let mut journal = fs::read_to_string(run.dir.join("journal.jsonl")).unwrap();
            journal.push_str(
                &serde_json::json!({"v":1,"seq":3,"at_ms":NOW,"t":"run_resumed",
                    "script_sha256":"b".repeat(64),"resume_count":1})
                .to_string(),
            );
            journal.push('\n');
            fs::write(run.dir.join("journal.jsonl"), journal).unwrap();
        });
        for tree in [&first, &second] {
            kept(
                &report,
                tree,
                "the run's record changed while its worktrees were pruned: the run's journal no longer ends with a completed run",
            );
            assert!(tree.exists());
        }

        // The outcome file changes.
        let y = Yard::new();
        let run = y.completed(30);
        let (first, second) = (y.tree(&run, 'a'), y.tree(&run, 'b'));
        let report = prune_and(&y, || write_outcome(&run.dir, "failed", NOW - 30 * DAY));
        for tree in [&first, &second] {
            kept(
                &report,
                tree,
                "the run's record changed while its worktrees were pruned: the run's records disagree: outcome.json says failed",
            );
            assert!(tree.exists());
        }

        // The journal is replaced by one of the same size, with the time of its last change
        // put back. What it says is read again all the same, and it now says something else:
        // first that the run finished too recently, then that it finished at another time.
        for (finished, why) in [
            (
                NOW - DAY,
                "the run's record changed while its worktrees were pruned: the run finished 1 day ago",
            ),
            (
                NOW - 29 * DAY,
                "the run's finish time changed while its worktrees were pruned",
            ),
        ] {
            let y = Yard::new();
            let run = y.completed(30);
            let (first, second) = (y.tree(&run, 'a'), y.tree(&run, 'b'));
            let journal = run.dir.join("journal.jsonl");
            let report = prune_and(&y, || {
                let before = fs::metadata(&journal).unwrap();
                let was = format!("\"at_ms\":{}", NOW - 30 * DAY);
                let now = format!("\"at_ms\":{finished}");
                let text = fs::read_to_string(&journal).unwrap();
                assert_eq!((text.matches(&was).count(), was.len()), (1, now.len()));
                fs::write(&journal, text.replace(&was, &now)).unwrap();
                let file = File::options().write(true).open(&journal).unwrap();
                file.set_modified(before.modified().unwrap()).unwrap();
                let after = fs::metadata(&journal).unwrap();
                assert_eq!(
                    (after.len(), after.modified().unwrap()),
                    (before.len(), before.modified().unwrap())
                );
            });
            for tree in [&first, &second] {
                kept(&report, tree, why);
                assert!(tree.exists());
            }
        }

        // The lock file is replaced, so the lock this prune holds no longer guards the run.
        #[cfg(unix)]
        {
            let y = Yard::new();
            let run = y.completed(30);
            let (first, second) = (y.tree(&run, 'a'), y.tree(&run, 'b'));
            let report = prune_and(&y, || {
                fs::remove_file(run.dir.join("run.lock")).unwrap();
                fs::write(run.dir.join("run.lock"), "").unwrap();
            });
            for tree in [&first, &second] {
                kept(&report, tree, "the run's lock file was replaced");
                assert!(tree.exists());
            }
        }
    }

    #[test]
    fn a_prune_frees_each_runs_lock_and_reports_a_run_it_cannot_look_into() {
        let y = Yard::new();
        let run = y.completed(30);
        y.tree(&run, 'a');
        let unreadable = y.completed(30);
        y.tree(&unreadable, 'a');
        fs::remove_file(unreadable.dir.join("launch.json")).unwrap();
        for apply in [false, true] {
            let report = y.prune(apply);
            // The run and the file it lacks are named. What the system calls a missing file
            // differs from one system and language to the next, so that part is not compared.
            assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
            let named = format!("run {}: cannot read launch.json: ", unreadable.id);
            assert!(
                report.warnings[0].starts_with(&named) && report.warnings[0].len() > named.len(),
                "{:?}",
                report.warnings
            );
            assert!(report.complete);
            assert_eq!(report.entries.len(), 1);
            for run in [&run, &unreadable] {
                let_go(hold(run));
            }
        }
    }

    #[test]
    fn a_runs_directory_that_cannot_be_read_is_not_an_empty_one() {
        let temp = tempfile::tempdir().unwrap();
        // No runs directory yet: nothing was ever started, which is a complete answer.
        let none = prune(&temp.path().join("missing"), WEEK, true, NOW);
        assert!(none.complete && none.entries.is_empty() && none.warnings.is_empty());

        // A file where the runs directory belongs: nothing could be looked at.
        let file = temp.path().join("runs");
        fs::write(&file, "").unwrap();
        for apply in [false, true] {
            let report = prune(&file, WEEK, apply, NOW);
            assert!(!report.complete && report.entries.is_empty());
            assert_eq!(report.warnings.len(), 1);
            let named = format!("cannot read {}: ", file.display());
            assert!(
                report.warnings[0].starts_with(&named),
                "{:?}",
                report.warnings
            );
        }
    }

    #[test]
    fn a_lock_whose_identity_cannot_be_proved_keeps_the_run() {
        assert_eq!(lock_doubt(Some(true)), None);
        assert!(lock_doubt(Some(false)).unwrap().contains("was replaced"));
        // What a system without comparable file identities reports: the run is kept.
        assert!(lock_doubt(None).unwrap().contains("no way to tell"));
        #[cfg(unix)]
        {
            let y = Yard::new();
            let run = y.completed(30);
            let lock = File::open(run.dir.join("run.lock")).unwrap();
            assert_eq!(same_file(&lock, &run.dir.join("run.lock")), Some(true));
            assert_eq!(
                same_file(&lock, &run.dir.join("journal.jsonl")),
                Some(false)
            );
            assert_eq!(same_file(&lock, &run.dir.join("missing")), Some(false));
        }
    }

    #[test]
    fn spans_are_written_in_their_two_largest_units() {
        let minute = 60_000;
        for (ms, text) in [
            (0, "less than a minute"),
            (59_999, "less than a minute"),
            (minute, "1 minute"),
            (90 * minute, "1 hour 30 minutes"),
            (24 * 60 * minute, "1 day"),
            (36 * 60 * minute, "1 day 12 hours"),
            (7 * DAY, "7 days"),
            (2 * DAY + 3 * 60 * minute + 10 * minute, "2 days 3 hours"),
            (DAY + 5 * minute, "1 day 5 minutes"),
        ] {
            assert_eq!(span_text(ms), text, "{ms}");
        }
    }
}
