//! Agent working folders that still hold uncommitted changes when a run ends.
use crate::{
    engine::{CallId, EngineEvent, Isolation},
    journal::{CallOutcome, ROUTE_WARNING, Record, RecordLine},
    worktree::{GitWorktrees, SavedWork, save_uncommitted, submodules_hold_more},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    io::{ErrorKind, Read},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// One agent working folder with edits nobody committed, or a folder agents ran in without
/// worktree isolation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftoverFolder {
    pub path: String,
    /// Entries `git status` reports in an agent worktree. Not counted (zero) when git could not
    /// tell, and for a folder agents ran in without isolation, where no git command is run.
    pub changed_files: usize,
    /// The branch that holds a copy of the changes, new build output aside. `None` when there is
    /// nothing else or the save failed. The folder keeps its changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_branch: Option<String>,
    /// For a folder agents ran in without isolation: the agents that ended badly there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<String>,
    /// True for a folder agents ran in without worktree isolation. Talaria does not look at
    /// what they changed there: anything they changed is already there, and nothing was saved.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_place: bool,
    /// True for the folder of a swarm's turn that may change files only to try something out. What
    /// it left there is no part of the work.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tried_out: bool,
}

/// How long one `git status` may run before it is killed.
const STATUS_LIMIT: Duration = Duration::from_secs(20);

/// How one agent call ended, by its last record in the journal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CallEnding {
    /// It completed in full.
    Completed,
    /// It completed because it ran out of steps, so its work is partial.
    CutShort,
    Failed,
    Stopped,
    Skipped,
    /// The run ended without a record of how the call ended.
    Unfinished,
}
impl CallEnding {
    fn of(outcome: &CallOutcome) -> Self {
        match outcome {
            CallOutcome::Completed {
                cut_short: None, ..
            } => Self::Completed,
            CallOutcome::Completed { .. } => Self::CutShort,
            CallOutcome::Skipped => Self::Skipped,
            CallOutcome::Failed { .. } | CallOutcome::FailedWithReport { .. } => Self::Failed,
            CallOutcome::Stopped { .. } => Self::Stopped,
        }
    }
    /// Whether the agent may have left work it did not finish.
    fn badly(self) -> bool {
        !matches!(self, Self::Completed | Self::Skipped)
    }
}

/// What the journal says about one call: where it ran and how it ended.
pub(crate) struct Call<'a> {
    pub call_id: &'a CallId,
    pub label: &'a str,
    cwd: Option<&'a str>,
    pub isolated: bool,
    pub ending: CallEnding,
    /// The journal sequence number of the call's last start.
    pub started: u64,
    /// The journal sequence number of its end, which orders the agents as they finished.
    pub finished: Option<u64>,
}

impl Call<'_> {
    /// The name of its folder, or of itself if it had none of its own.
    pub fn folder(&self) -> String {
        let folder = self.cwd.filter(|_| self.isolated);
        let name = folder.and_then(|folder| Path::new(folder).file_name());
        name.map_or_else(
            || format!("{}-{}", self.call_id.digest, self.call_id.occurrence),
            |name| name.to_string_lossy().into_owned(),
        )
    }
}

pub(crate) fn calls(records: &[RecordLine]) -> Vec<Call<'_>> {
    let mut calls: BTreeMap<&str, Call<'_>> = BTreeMap::new();
    for record in records {
        match &record.record {
            Record::CallIntent {
                key,
                call_id,
                label,
                launch,
                ..
            } => {
                calls.insert(
                    key,
                    Call {
                        call_id,
                        label,
                        cwd: launch.cwd.as_deref(),
                        isolated: launch.isolation == Some(Isolation::Worktree),
                        ending: CallEnding::Unfinished,
                        started: record.seq,
                        finished: None,
                    },
                );
            }
            Record::CallFinished { key, outcome, .. } => {
                if let Some(call) = calls.get_mut(key.as_str()) {
                    call.ending = CallEnding::of(outcome);
                    call.finished = Some(record.seq);
                }
            }
            _ => {}
        }
    }
    calls.into_values().collect()
}

/// What the run left in agent folders, in path order, and notes about saves (one that could
/// not be made, or paths git could not add). A worktree Talaria made for one of the run's
/// agents is listed when it holds uncommitted changes, or when git cannot tell whether it does.
/// One that is gone is only noted.
/// They are also saved to a branch, however the agent ended (see `save_agent_worktree`); a branch
/// that holds exactly them already is named again. Only folders under the run's own `worktrees`
/// folder, named by the journal's records, are inspected with git: an agent can write repository
/// configuration, so no other folder is trusted with a git command. A folder agents ran in
/// without isolation is listed once, with those that ended badly, and no git command runs in it.
/// Nothing is deleted. `stays` says why a folder without uncommitted changes is still there, when
/// that is worth a note. For one that is gone it may put the folder back first. `tries_out` says
/// which calls only tried something out.
pub(crate) fn leftover_folders(
    records: &[RecordLine],
    run_dir: &Path,
    run_id: &str,
    tries_out: &dyn Fn(&CallId) -> bool,
    stays: &mut dyn FnMut(&CallId) -> Option<String>,
) -> (Vec<LeftoverFolder>, Vec<String>) {
    let mut found = Vec::new();
    let mut problems = Vec::new();
    let calls = calls(records);
    let root = run_dir.join("worktrees").canonicalize().ok();
    // A folder in the run's worktrees folder is an agent worktree whatever the launch says, also
    // when it is gone or a link by now; any other folder is one agents ran in without isolation
    // unless the launch asked for isolation.
    let inside = |path: &str| {
        let above = Path::new(path).parent();
        root.is_some() && above.and_then(|above| above.canonicalize().ok()) == root
    };
    // An agent that ran again under another key is described by its last start.
    let mut last: BTreeMap<&str, &Call<'_>> = BTreeMap::new();
    for call in &calls {
        if let Some(path) = call.cwd.filter(|path| inside(path))
            && last.get(path).is_none_or(|c| c.started < call.started)
        {
            last.insert(path, call);
        }
    }
    let run = GitWorktrees::of_run(run_dir);
    let mut staying: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (path, call) in last {
        let place = Path::new(path);
        let gone = || {
            place
                .symlink_metadata()
                .is_err_and(|e| e.kind() == ErrorKind::NotFound)
        };
        let missing = gone().then(|| stays(call.call_id)).flatten();
        if gone() {
            // Talaria deletes the record when it removes a folder and its branch.
            if place.with_extension("json").exists() {
                let why = missing.map_or_else(String::new, |why| format!(" ({why})"));
                problems.push(format!(
                    "runner: the working folder of agent {} is gone, and nothing was saved from it now: {path}{why}",
                    call.label
                ));
            }
            continue;
        }
        let folder = run
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|run| run.agent_folder(place));
        let changed_files = folder
            .as_ref()
            .ok()
            .and_then(|folder| changed_files(folder));
        if changed_files == Some(0)
            && folder
                .as_ref()
                .is_ok_and(|folder| !submodules_hold_more(folder))
        {
            if let Some(why) = stays(call.call_id) {
                staying.entry(why).or_default().push(call.label);
            }
            continue;
        }
        let branch = crate::worktree::saved_branch_for(run_id, place);
        let ended = if call.ending == CallEnding::Completed {
            "ended. The agent had finished and left it uncommitted."
        } else {
            "ended without the agent finishing."
        };
        let message = format!(
            "Save uncommitted work of workflow agent '{}'\n\nTalaria saved this when run {run_id} {ended} The agent's worktree was left as it was.",
            call.label
        );
        // A status that failed or took too long does not mean that the save does.
        let saved = folder.and_then(|folder| save_uncommitted(&folder, &branch, &message));
        if changed_files.is_none()
            && saved
                .as_ref()
                .is_ok_and(|work| *work == SavedWork::default())
        {
            continue;
        }
        let saved_branch = match saved {
            Ok(saved) => {
                if let Some(note) = saved.skipped_note() {
                    problems.push(format!(
                        "runner: saving the uncommitted work of agent {}: {note}",
                        call.label
                    ));
                }
                saved.branch
            }
            Err(error) => {
                problems.push(format!(
                    "runner: could not save the uncommitted work of agent {} in {path} to a branch: {error}",
                    call.label
                ));
                None
            }
        };
        found.push(LeftoverFolder {
            path: path.into(),
            changed_files: changed_files.unwrap_or(0),
            saved_branch,
            agents: Vec::new(),
            in_place: false,
            tried_out: tries_out(call.call_id),
        });
    }
    if !staying.is_empty() {
        let staying = staying
            .iter()
            .map(|(why, agents)| format!("{} ({why})", agents.join(", ")));
        problems.push(format!(
            "runner: working folders that stay: {}",
            staying.collect::<Vec<_>>().join("; ")
        ));
    }
    let mut in_place: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for call in calls.iter().filter(|c| !c.isolated && c.ending.badly()) {
        if let Some(path) = call.cwd.filter(|path| !inside(path)) {
            let agents = in_place.entry(path).or_default();
            if !agents.iter().any(|a| a == call.label) {
                agents.push(call.label.to_owned());
            }
        }
    }
    found.extend(in_place.into_iter().map(|(path, agents)| LeftoverFolder {
        path: path.into(),
        changed_files: 0,
        saved_branch: None,
        agents,
        in_place: true,
        tried_out: false,
    }));
    found.sort_by(|a, b| a.path.cmp(&b.path));
    (found, problems)
}

/// The read-only status command. The shared worktree policy switches off every repository-named
/// program, submodules are not entered, and the command takes no optional locks.
fn status_command(folder: &Path) -> Result<Command, String> {
    let args = crate::worktree::STATUS.map(OsStr::new);
    let mut command = crate::worktree::safe_git_command(folder, &args)?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    Ok(command)
}

/// How many entries `git status` reports, or `None` when it cannot tell.
pub(crate) fn changed_files(folder: &Path) -> Option<usize> {
    let mut child = status_command(folder).ok()?.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut entries = Vec::new();
        let _ = stdout.read_to_end(&mut entries);
        entries
    });
    let deadline = Instant::now() + STATUS_LIMIT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let entries = reader.join().ok()?;
    // Git ends each entry with a NUL, whatever its name holds.
    status?
        .success()
        .then(|| entries.iter().filter(|byte| **byte == 0).count())
}

/// The plain sentence shown for one leftover folder.
pub(crate) fn describe(folder: &LeftoverFolder) -> String {
    if folder.in_place {
        return format!(
            "agents ran in {} without worktree isolation ({}): anything they changed is already there, and nothing was saved",
            folder.path,
            folder.agents.join(", ")
        );
    }
    let (left, count) = match folder.changed_files {
        0 => ("may be left", "git could not count them".to_owned()),
        1 => ("left", "1 changed file".to_owned()),
        n => ("left", format!("{n} changed files")),
    };
    let what = if folder.tried_out {
        "an agent of the swarm tried something out, and that is no part of the work: ".to_owned()
    } else {
        format!("uncommitted changes {left} in an agent working folder: ")
    };
    format!(
        "{what}{} ({count}){}",
        folder.path,
        folder
            .saved_branch
            .as_ref()
            .map(|b| format!("; a copy is saved on branch {b}"))
            .unwrap_or_default()
    )
}

/// The journal's notes about work found on an agent's route that the run was not following,
/// without their fixed opening words.
pub(crate) fn untracked_work(records: &[RecordLine]) -> Vec<String> {
    records
        .iter()
        .filter_map(|r| match &r.record {
            Record::Engine {
                event: Some(EngineEvent::Log { message, .. }),
                ..
            } => message.strip_prefix(ROUTE_WARNING).map(str::to_owned),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::ResolvedLaunch;
    use std::{ffi::OsStr, path::PathBuf};

    /// What a run without a swarm leaves.
    fn leftover_folders(
        records: &[RecordLine],
        run_dir: &Path,
        run_id: &str,
    ) -> (Vec<LeftoverFolder>, Vec<String>) {
        super::leftover_folders(records, run_dir, run_id, &|_| false, &mut |_| None)
    }
    fn intent(cwd: &Path) -> RecordLine {
        call(cwd, 'k', "a", None)
    }
    /// The intent of call `id` (one character, repeated into its key and digest).
    fn call(cwd: &Path, id: char, label: &str, isolation: Option<Isolation>) -> RecordLine {
        RecordLine {
            v: 1,
            seq: 1,
            at_ms: 0,
            record: Record::CallIntent {
                key: id.to_string().repeat(32),
                attempt: 0,
                call_id: crate::engine::CallId {
                    digest: id.to_string().repeat(64),
                    occurrence: 0,
                },
                label: label.into(),
                phase: None,
                workflow_path: vec![],
                launch: ResolvedLaunch {
                    profile: "p".into(),
                    model: "m".into(),
                    provider: None,
                    effort: None,
                    toolsets: vec![],
                    skills: vec![],
                    max_turns: None,
                    isolation,
                    start: None,
                    cwd: Some(cwd.to_string_lossy().into_owned()),
                },
                request_id: "r".into(),
                report_baseline: None,
            },
        }
    }
    fn finished(id: char, outcome: CallOutcome) -> RecordLine {
        RecordLine {
            v: 1,
            seq: 2,
            at_ms: 0,
            record: Record::CallFinished {
                key: id.to_string().repeat(32),
                attempt: 0,
                outcome,
                turns: 1,
            },
        }
    }
    fn completed() -> CallOutcome {
        CallOutcome::Completed {
            value: Some(serde_json::json!("done")),
            value_ref: None,
            cut_short: None,
        }
    }
    fn failed() -> CallOutcome {
        CallOutcome::Failed {
            reason: "stopped in Hermes".into(),
        }
    }
    fn git(dir: &Path, args: &[&str]) {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(dir)
                .status()
                .unwrap()
                .success()
        );
    }

    #[test]
    fn the_status_command_switches_off_programs_a_repository_can_name() {
        let temp = tempfile::tempdir().unwrap();
        git(temp.path(), &["init", "-q"]);
        let command = status_command(temp.path()).unwrap();
        let args: Vec<&OsStr> = command.get_args().collect();
        for setting in [
            "core.fsmonitor=false",
            "core.untrackedCache=false",
            if cfg!(windows) {
                "core.hooksPath=NUL"
            } else {
                "core.hooksPath=/dev/null"
            },
            "commit.gpgSign=false",
        ] {
            assert!(args.contains(&OsStr::new(setting)), "{args:?}");
        }
        assert!(
            args.ends_with(
                [
                    "status",
                    "--porcelain",
                    "-z",
                    "--no-renames",
                    "--untracked-files=normal",
                    "--ignore-submodules=dirty",
                ]
                .map(OsStr::new)
                .as_slice()
            )
        );
        for (name, value) in [
            ("GIT_OPTIONAL_LOCKS", "0"),
            // Neither may it fetch: the repository can name the program that does.
            ("GIT_NO_LAZY_FETCH", "1"),
            ("GIT_ALLOW_PROTOCOL", ""),
        ] {
            let set = command.get_envs().find(|(set, _)| *set == OsStr::new(name));
            assert_eq!(set, Some((OsStr::new(name), Some(OsStr::new(value)))));
        }
    }

    #[test]
    fn only_folders_under_the_runs_worktrees_are_inspected_and_no_repository_program_runs() {
        let temp = tempfile::tempdir().unwrap();
        let (run, own) = isolated(temp.path());
        let worktrees = run.join("worktrees");
        let foreign = temp.path().join("elsewhere");
        std::fs::create_dir(&foreign).unwrap();
        repository(&foreign);
        for folder in [&own, &foreign] {
            std::fs::write(folder.join("edit.txt"), "x").unwrap();
        }
        // The agent's own repository configuration names a program for git to run.
        let marker = temp.path().join("ran");
        let script = temp.path().join("monitor.sh");
        std::fs::write(
            &script,
            format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        git(
            &own,
            &[
                "config",
                "--local",
                "core.fsmonitor",
                script.to_str().unwrap(),
            ],
        );
        git(
            &foreign,
            &[
                "config",
                "--local",
                "core.fsmonitor",
                script.to_str().unwrap(),
            ],
        );
        // Both agents completed, so the folder run in without isolation is not listed.
        let records = [
            call(&own, 'a', "own", None),
            finished('a', completed()),
            call(&foreign, 'b', "foreign", None),
            finished('b', completed()),
        ];
        let (found, problems) = leftover_folders(&records, &run, "run1");
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(
            found,
            vec![LeftoverFolder {
                path: own.to_string_lossy().into_owned(),
                changed_files: 1,
                saved_branch: Some(format!("talaria/wf/run1/{}-0-saved", "e".repeat(64))),
                agents: Vec::new(),
                in_place: false,
                tried_out: false,
            }]
        );
        assert!(
            !marker.exists(),
            "a repository program ran during the status or the save"
        );
        // The worktrees directory itself and a path that only looks like it are not inspected.
        let lookalike = run.join("worktrees-copy");
        std::fs::create_dir_all(&lookalike).unwrap();
        git(&lookalike, &["init", "-q"]);
        std::fs::write(lookalike.join("edit.txt"), "x").unwrap();
        let records = [
            call(&lookalike, 'c', "c", Some(Isolation::Worktree)),
            call(&worktrees, 'd', "d", Some(Isolation::Worktree)),
        ];
        assert!(leftover_folders(&records, &run, "run1").0.is_empty());
        assert!(!intent(&own).record.kind().is_empty());
    }

    #[test]
    fn agents_without_isolation_in_a_folder_that_is_not_a_git_repository_lose_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let plain = temp.path().join("project");
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::write(plain.join("draft.txt"), "x").unwrap();
        let records = [
            call(&plain, 'a', "writer", None),
            finished('a', failed()),
            call(&plain, 'b', "checker", None),
            call(&plain, 'c', "done", None),
            finished('c', completed()),
        ];
        let (found, problems) = leftover_folders(&records, temp.path(), "run1");
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(found.len(), 1, "{found:?}");
        let folder = &found[0];
        assert!(folder.in_place && folder.saved_branch.is_none());
        assert_eq!(
            folder.agents,
            vec!["writer".to_string(), "checker".to_string()]
        );
        let said = describe(folder);
        // Nothing checked whether they changed anything, so the sentence does not say they did.
        assert!(!said.contains("edited"), "{said}");
        assert!(
            said.starts_with(&format!(
                "agents ran in {} without worktree isolation (writer, checker): ",
                plain.display()
            )),
            "{said}"
        );
        assert!(
            said.ends_with("anything they changed is already there, and nothing was saved"),
            "{said}"
        );
        assert!(!said.contains("uncommitted changes left"), "{said}");
        let body = serde_json::to_value(folder).unwrap();
        assert_eq!(body["in_place"], true);
        // The folder itself was not touched.
        assert!(!plain.join(".git").exists() && plain.join("draft.txt").exists());
    }

    /// Make `folder` a repository with one commit.
    fn repository(folder: &Path) {
        git(folder, &["init", "-q", "-b", "main"]);
        git(folder, &["config", "user.name", "Fixture"]);
        git(folder, &["config", "user.email", "fixture@example.invalid"]);
        git(folder, &["commit", "-q", "--allow-empty", "-m", "base"]);
    }
    /// A run folder `run1` with the worktree of the isolated agent `e`.
    fn isolated(temp: &Path) -> (PathBuf, PathBuf) {
        let (repo, run) = (temp.join("repo"), temp.join("run1"));
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&run).unwrap();
        repository(&repo);
        let launch = serde_json::json!({"cwd": repo}).to_string();
        std::fs::write(run.join("launch.json"), launch).unwrap();
        let tree = crate::worktree::GitWorktrees::new(run.clone(), repo, "run1".into())
            .for_call(&"e".repeat(64), 0)
            .unwrap();
        (run, tree)
    }
    fn message(folder: &Path, branch: &str) -> String {
        let args = ["log", "-1", "--format=%B", branch].map(OsStr::new);
        let output = crate::worktree::safe_git_command(folder, &args)
            .unwrap()
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn an_unfinished_isolated_agent_has_its_work_saved_when_the_run_ends() {
        let temp = tempfile::tempdir().unwrap();
        let (run, tree) = isolated(temp.path());
        std::fs::write(tree.join("half.txt"), "x").unwrap();
        let records = [call(&tree, 'e', "builder", Some(Isolation::Worktree))];
        let (found, problems) = leftover_folders(&records, &run, "run1");
        assert!(problems.is_empty(), "{problems:?}");
        let expected = format!("talaria/wf/run1/{}-0-saved", "e".repeat(64));
        assert_eq!(found[0].saved_branch.as_deref(), Some(expected.as_str()));
        assert_eq!(found[0].changed_files, 1);
        assert!(describe(&found[0]).contains(&format!("a copy is saved on branch {expected}")));
        assert!(message(&tree, &expected).contains("run run1 ended without the agent finishing."));
        // The folder still holds its change; asking again names the same branch.
        assert!(tree.join("half.txt").exists());
        let (again, _) = leftover_folders(&records, &run, "run1");
        assert_eq!(again[0].saved_branch, found[0].saved_branch);
    }

    #[test]
    fn a_finished_agents_files_are_saved_once_and_again_only_when_they_changed() {
        let temp = tempfile::tempdir().unwrap();
        let (run, tree) = isolated(temp.path());
        let agent = || call(&tree, 'e', "builder", Some(Isolation::Worktree));
        let done = [agent(), finished('e', completed())];
        let saved = |records: &[RecordLine]| {
            let (mut found, problems) = leftover_folders(records, &run, "run1");
            assert!(problems.is_empty(), "{problems:?}");
            assert_eq!(found.len(), 1, "{found:?}");
            found.remove(0).saved_branch
        };
        // Build output alone is listed as before and makes no branch.
        std::fs::create_dir(tree.join("__pycache__")).unwrap();
        std::fs::write(tree.join("__pycache__/tool.cpython-313.pyc"), "x").unwrap();
        assert_eq!(saved(&done), None);
        std::fs::write(tree.join("notes.txt"), "one").unwrap();
        let first = format!("talaria/wf/run1/{}-0-saved", "e".repeat(64));
        assert_eq!(saved(&done).as_deref(), Some(first.as_str()));
        let text = message(&tree, &first);
        assert!(
            text.contains("when run run1 ended. The agent had finished and left it uncommitted."),
            "{text}"
        );
        assert!(!text.contains("without the agent finishing"), "{text}");
        // Another end of the run, after a resume or a restart of another agent, names the same
        // branch, and so does one that counts the agent as failed.
        assert_eq!(saved(&done).as_deref(), Some(first.as_str()));
        let failed = [agent(), finished('e', failed())];
        assert_eq!(saved(&failed).as_deref(), Some(first.as_str()));
        // What changed since is saved beside it, and the run names the newer copy.
        std::fs::write(tree.join("notes.txt"), "two").unwrap();
        assert_eq!(saved(&done), Some(format!("{first}-2")));
        assert_eq!(saved(&done), Some(format!("{first}-2")));
    }

    #[test]
    fn a_folder_two_calls_ran_in_is_described_by_the_last_one_that_started() {
        let temp = tempfile::tempdir().unwrap();
        let (run, tree) = isolated(temp.path());
        std::fs::write(tree.join("notes.txt"), "x").unwrap();
        // The agent failed, and a resume with another model ran it again under another key.
        for (failing, finishing) in [('a', 'b'), ('b', 'a')] {
            let mut again = call(&tree, finishing, "builder", Some(Isolation::Worktree));
            again.seq = 3;
            let records = [
                call(&tree, failing, "builder", Some(Isolation::Worktree)),
                finished(failing, failed()),
                again,
                finished(finishing, completed()),
            ];
            let (found, problems) = leftover_folders(&records, &run, "run1");
            assert!(problems.is_empty(), "{problems:?}");
            assert_eq!(found.len(), 1, "{found:?}");
            let text = message(&tree, found[0].saved_branch.as_deref().unwrap());
            assert!(text.contains("The agent had finished"), "{text}");
        }
    }

    #[test]
    fn a_folder_whose_status_git_cannot_tell_is_saved_and_listed() {
        let temp = tempfile::tempdir().unwrap();
        let (run, tree) = isolated(temp.path());
        std::fs::write(tree.join("notes.txt"), "x").unwrap();
        let args = ["rev-parse", "--absolute-git-dir"].map(OsStr::new);
        let output = crate::worktree::safe_git_command(&tree, &args)
            .unwrap()
            .output()
            .unwrap();
        let data = String::from_utf8(output.stdout).unwrap();
        std::fs::write(Path::new(data.trim()).join("index"), "broken").unwrap();
        let records = [
            call(&tree, 'e', "builder", Some(Isolation::Worktree)),
            finished('e', completed()),
        ];
        let (found, problems) = leftover_folders(&records, &run, "run1");
        assert_eq!(found.len(), 1, "{problems:?}");
        assert!(found[0].saved_branch.is_some(), "{found:?} {problems:?}");
        let said = describe(&found[0]);
        assert!(said.contains("git could not count them"), "{said}");
        assert!(said.contains("; a copy is saved on branch "), "{said}");
        // What the agent had staged is not known.
        assert_eq!(problems.len(), 1, "{problems:?}");
        for part in ["agent builder", "staged files", "build output may be saved"] {
            assert!(problems[0].contains(part), "{part}: {problems:?}");
        }
    }

    // Other systems refuse a name that is not UTF-8.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_name_that_is_not_utf8_counts_like_any_other() {
        use std::os::unix::ffi::OsStrExt;
        let temp = tempfile::tempdir().unwrap();
        let (run, tree) = isolated(temp.path());
        git(&tree, &["config", "core.quotePath", "false"]);
        std::fs::write(tree.join(OsStr::from_bytes(b"caf\xe9.txt")), "x").unwrap();
        std::fs::write(tree.join("two\nlines.txt"), "x").unwrap();
        let records = [call(&tree, 'e', "builder", Some(Isolation::Worktree))];
        let (found, problems) = leftover_folders(&records, &run, "run1");
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(found.len(), 1, "the folder is listed");
        assert_eq!(found[0].changed_files, 2);
        assert!(found[0].saved_branch.is_some());
    }

    #[test]
    fn a_folder_that_is_no_longer_the_agents_worktree_is_named_and_nothing_is_written() {
        let refs = |repo: &Path| {
            let args = ["for-each-ref"].map(OsStr::new);
            let output = crate::worktree::safe_git_command(repo, &args)
                .unwrap()
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        let gone = |tree: &Path| std::fs::remove_file(tree.join(".git")).unwrap();
        let own = |tree: &Path| {
            gone(tree);
            repository(tree);
        };
        let elsewhere = |tree: &Path| {
            let other = tree.ancestors().nth(3).unwrap().join("other");
            std::fs::create_dir(&other).unwrap();
            std::fs::write(other.join("diary.txt"), "x").unwrap();
            git(tree, &["config", "extensions.worktreeConfig", "true"]);
            let other = other.to_str().unwrap();
            git(tree, &["config", "--worktree", "core.worktree", other]);
        };
        let the_persons = |tree: &Path| {
            let data = tree.ancestors().nth(3).unwrap().join("repo/.git");
            std::fs::write(tree.join(".git"), format!("gitdir: {}\n", data.display())).unwrap();
        };
        let ways: [&dyn Fn(&Path); 4] = [&gone, &own, &elsewhere, &the_persons];
        for (number, change) in ways.into_iter().enumerate() {
            // The run's folder is itself inside a repository, such as a home folder kept in git.
            let temp = tempfile::tempdir().unwrap();
            repository(temp.path());
            let (run, tree) = isolated(temp.path());
            std::fs::write(tree.join("notes.txt"), "x").unwrap();
            change(&tree);
            let repo = temp.path().join("repo");
            let before = (refs(temp.path()), refs(&repo));
            let records = [
                call(&tree, 'e', "builder", Some(Isolation::Worktree)),
                finished('e', completed()),
            ];
            let (found, problems) = leftover_folders(&records, &run, "run1");
            assert_eq!((refs(temp.path()), refs(&repo)), before, "case {number}");
            assert_eq!(problems.len(), 1, "case {number}: {problems:?}");
            let place = tree.to_string_lossy();
            for part in ["agent builder", &*place, "nothing was saved"] {
                assert!(problems[0].contains(part), "case {number}: {problems:?}");
            }
            assert_eq!(found.len(), 1, "case {number}");
            assert_eq!(found[0].saved_branch, None, "case {number}");
        }
    }

    #[test]
    fn a_folder_that_is_not_in_its_place_is_named() {
        let temp = tempfile::tempdir().unwrap();
        let (run, tree) = isolated(temp.path());
        let records = [
            call(&tree, 'e', "builder", Some(Isolation::Worktree)),
            finished('e', completed()),
        ];
        let moved = temp.path().join("moved");
        std::fs::rename(&tree, &moved).unwrap();
        let place = tree.to_string_lossy();
        let named = |problems: &[String]| {
            assert_eq!(problems.len(), 1, "{problems:?}");
            for part in ["agent builder", &*place] {
                assert!(problems[0].contains(part), "{problems:?}");
            }
        };
        let (found, problems) = leftover_folders(&records, &run, "run1");
        named(&problems);
        // There is no folder to look into.
        assert!(found.is_empty(), "{found:?}");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&moved, &tree).unwrap();
            named(&leftover_folders(&records, &run, "run1").1);
            std::fs::remove_file(&tree).unwrap();
        }
        // Talaria deletes its record with a worktree that a person removes.
        std::fs::remove_file(tree.with_extension("json")).unwrap();
        assert!(leftover_folders(&records, &run, "run1").1.is_empty());
    }

    #[test]
    fn what_stays_of_a_swarm_is_said_in_one_line() {
        let temp = tempfile::tempdir().unwrap();
        let (run, _) = isolated(temp.path());
        let provider = GitWorktrees::of_run(&run).unwrap();
        let mut records = Vec::new();
        let mut folder = |id: char, label: &str| {
            let digest = id.to_string().repeat(64);
            let tree = provider.for_call(&digest, 0).unwrap();
            records.push(call(&tree, id, label, Some(Isolation::Worktree)));
            records.push(finished(id, completed()));
            tree
        };
        for (id, label) in [('a', "gone"), ('b', "one"), ('c', "two"), ('d', "three")] {
            folder(id, label);
        }
        std::fs::write(folder('f', "changed").join("notes.txt"), "x").unwrap();
        let mut why = |call: &CallId| match &call.digest[..1] {
            "a" => None,
            "d" => Some("a stash".to_owned()),
            _ => Some("a commit".to_owned()),
        };
        let (found, problems) =
            super::leftover_folders(&records, &run, "run1", &|_| true, &mut why);
        let line = "runner: working folders that stay: one, two (a commit); three (a stash)";
        assert_eq!(problems, [line]);
        // What is uncommitted is saved and listed as for every agent, and not said twice.
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].saved_branch.is_some());
        let says = describe(&found[0]);
        assert!(says.contains("that is no part of the work"), "{says}");
        // Without one that stays there is no line.
        let (_, problems) =
            super::leftover_folders(&records, &run, "run1", &|_| false, &mut |_| None);
        assert!(problems.is_empty(), "{problems:?}");
    }

    /// A removal that was killed can have set the folder aside. It is put back first, and what
    /// was written into it since is saved.
    #[test]
    fn a_folder_that_is_put_back_is_looked_at() {
        let temp = tempfile::tempdir().unwrap();
        let (run, tree) = isolated(temp.path());
        let records = [
            call(&tree, 'e', "builder", Some(Isolation::Worktree)),
            finished('e', completed()),
        ];
        std::fs::write(tree.join("notes.txt"), "x").unwrap();
        let aside = temp.path().join("aside");
        std::fs::rename(&tree, &aside).unwrap();
        let mut cannot = |_: &CallId| Some("it is still aside".to_owned());
        let (found, problems) =
            super::leftover_folders(&records, &run, "run1", &|_| false, &mut cannot);
        assert!(found.is_empty() && problems.len() == 1, "{problems:?}");
        assert!(problems[0].contains("of agent builder is gone"));
        assert!(
            problems[0].ends_with(" (it is still aside)"),
            "{problems:?}"
        );
        let mut put_back = |_: &CallId| {
            std::fs::rename(&aside, &tree).unwrap();
            Some("changed".to_owned())
        };
        let (found, problems) =
            super::leftover_folders(&records, &run, "run1", &|_| false, &mut put_back);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(found[0].changed_files, 1);
        assert!(found[0].saved_branch.is_some());
    }

    #[test]
    fn work_an_agent_left_in_a_submodule_only_is_not_passed_over() {
        let temp = tempfile::tempdir().unwrap();
        let (run, tree) = isolated(temp.path());
        let inside = tree.join("sub");
        std::fs::create_dir(&inside).unwrap();
        repository(&inside);
        for args in [
            &["add", "sub"][..],
            &["config", "user.name", "Fixture"],
            &["config", "user.email", "fixture@example.invalid"],
            &["commit", "-q", "-m", "sub"],
        ] {
            git(&tree, args);
        }
        let records = [
            call(&tree, 'e', "builder", Some(Isolation::Worktree)),
            finished('e', completed()),
        ];
        assert!(leftover_folders(&records, &run, "run1").0.is_empty());
        // `git status` in the worktree says nothing of the file.
        let commit = || git(&inside, &["commit", "-q", "--allow-empty", "-m", "work"]);
        let file = || std::fs::write(inside.join("new.txt"), "x").unwrap();
        for work in [&file as &dyn Fn(), &commit] {
            work();
            let (found, problems) = leftover_folders(&records, &run, "run1");
            assert_eq!(found.len(), 1);
            assert!(problems[0].contains(": sub ("), "{problems:?}");
        }
    }
}
