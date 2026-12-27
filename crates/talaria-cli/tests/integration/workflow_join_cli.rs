//! `talaria workflow join`, run as a process on run folders and repositories made by hand.

use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use talaria_workflow::{
    engine::CallId,
    hermes::WorktreeProvider,
    worktree::{GitWorktrees, save_agent_worktree},
};

pub(crate) const RUN: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

/// Git as an agent runs it, except that a read never refreshes an index: the tests compare
/// every file before and after the command.
pub(crate) fn git(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["-c", "user.name=Test", "-c", "user.email=t@example.invalid"])
        .args(args.iter().map(OsStr::new))
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}
const DAY: u64 = 24 * 60 * 60;
/// The time this many days ago, in seconds.
fn days_ago(days: u64) -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    (now - Duration::from_secs(days * DAY)).as_secs()
}
/// A rebase, merge or am that stops at a conflict.
fn git_stops(folder: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["-c", "user.name=Test", "-c", "user.email=t@example.invalid"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(!output.status.success(), "git {args:?} did not stop");
}
pub(crate) fn commit(folder: &Path, file: &str, subject: &str) -> String {
    fs::write(folder.join(file), subject).unwrap();
    git(folder, &["add", "--", file]);
    git(folder, &["commit", "-q", "-m", subject]);
    git(folder, &["rev-parse", "HEAD"])
}

/// One agent of a run: its worktree, the branch the run made for it, and its journal key.
pub(crate) struct Agent {
    pub tree: PathBuf,
    pub branch: String,
    key: String,
}

/// A run folder and the repository it was started from.
pub(crate) struct Run {
    pub temp: tempfile::TempDir,
    pub repo: PathBuf,
    pub dir: PathBuf,
    pub base: String,
    records: Vec<Value>,
    /// What the command finds in its environment beside the usual.
    pub env: Vec<(&'static str, &'static str)>,
}
impl Run {
    pub fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (repo, dir) = (root.join("repo"), root.join("runs").join(RUN));
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir(root.join("home")).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        // Git tidies up behind a commit in the background, and its lock would come and go while a
        // test reads the folder.
        git(&repo, &["config", "maintenance.auto", "false"]);
        fs::write(repo.join("README.md"), "start\n").unwrap();
        fs::write(repo.join(".gitignore"), "*.env\ntarget/\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "start"]);
        let base = git(&repo, &["rev-parse", "HEAD"]);
        fs::write(dir.join("run.lock"), "").unwrap();
        fs::write(dir.join("launch.json"), json!({"cwd": repo}).to_string()).unwrap();
        let mut run = Self {
            temp,
            repo,
            dir,
            base,
            records: Vec::new(),
            env: Vec::new(),
        };
        run.started(0);
        run.record(json!({"t":"run_started","run_id":RUN,"script_sha256":"b".repeat(64)}));
        run
    }
    /// Let the run have started this many days ago.
    pub fn started(&self, days: u64) {
        let at = days_ago(days) * 1000;
        fs::write(
            self.dir.join("manifest.json"),
            json!({"v":1,"run_id":RUN,"created_at_ms":at,
                "workflow":{"name":"fixture","script_sha256":"b".repeat(64)},"args":null,
                "started_at_ms":at,"seed":7,"profile":"fixture","on_unknown":"wait",
                "talaria_version":"0.7.0","hermes":{},"roster":{},"approval_policy":{}})
            .to_string(),
        )
        .unwrap();
    }
    fn record(&mut self, mut record: Value) {
        record["v"] = 1.into();
        record["seq"] = (self.records.len() + 1).into();
        record["at_ms"] = self.records.len().into();
        self.records.push(record);
        let text: String = self.records.iter().map(|r| format!("{r}\n")).collect();
        fs::write(self.dir.join("journal.jsonl"), text).unwrap();
    }
    /// Start an agent in a worktree of its own.
    pub fn agent(&mut self, label: &str) -> Agent {
        let number = self.records.len();
        let digest = format!("{number:064x}");
        let tree = GitWorktrees::new(self.dir.clone(), self.repo.clone(), RUN.into())
            .for_call(&digest, 0)
            .unwrap();
        let agent = Agent {
            branch: format!("talaria/wf/{RUN}/{digest}-0"),
            key: format!("{number:032x}"),
            tree,
        };
        self.record(json!({"t":"call_intent","key":agent.key,"attempt":0,
            "call_id":{"digest":digest,"occurrence":0},"label":label,
            "phase":null,"workflow_path":[],
            "launch":{"profile":"fixture","model":"model","toolsets":[],"skills":[],
                "isolation":"worktree","cwd":agent.tree},
            "request_id":format!("wf:fixture:{number}")}));
        agent
    }
    /// Where Git keeps the data of the agent's folder.
    fn data(&self, agent: &Agent) -> PathBuf {
        let name = agent.tree.file_name().unwrap();
        self.repo.join(".git/worktrees").join(name)
    }
    pub fn fail(&mut self, agent: &Agent) {
        self.finish(agent, json!({"kind":"failed","reason":"gave up"}));
    }
    pub fn finish(&mut self, agent: &Agent, outcome: Value) {
        self.record(json!({"t":"call_finished","key":agent.key,"attempt":0,
            "outcome":outcome,"turns":1}));
    }
    pub fn complete(&mut self, agent: &Agent) {
        self.finish(agent, json!({"kind":"completed","value":"done"}));
    }
    pub fn end(&mut self, outcome: &str) {
        self.record(json!({"t":"run_finished","outcome":outcome,
            "summary":{"completed":0,"failed":0,"skipped":0,"parked":0,"unfinished":0}}));
    }
    pub fn join_run(&self, target: &str, extra: &[&str]) -> Output {
        self.command(target, extra).output().unwrap()
    }
    pub fn command(&self, target: &str, extra: &[&str]) -> Command {
        let root = self.temp.path().canonicalize().unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_talaria"));
        command
            .args(["workflow", "join", target, "--runs-dir"])
            .arg(self.dir.parent().unwrap())
            .args(extra)
            .current_dir(&root)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", root.join("home"))
            .envs(self.env.iter().copied());
        if let Some(profile) = crate::support::coverage_profile() {
            command.env("LLVM_PROFILE_FILE", profile);
        }
        command
    }
    /// What the command printed, when it ended with `code` and said nothing on standard error.
    fn printed(&self, extra: &[&str], code: i32) -> String {
        let output = self.join_run(RUN, extra);
        assert_eq!(err(&output), "");
        assert_eq!(output.status.code(), Some(code), "{}", out(&output));
        out(&output)
    }
    /// The complete plan as text.
    fn text(&self) -> String {
        self.printed(&[], 0)
    }
    fn plan(&self) -> Value {
        let plan: Value = serde_json::from_str(&self.printed(&["--json"], 0)).unwrap();
        assert_eq!(plan["complete"], true);
        plan
    }
    /// The plan of a run some of whose work could not be read.
    fn incomplete(&self) -> Value {
        let plan: Value = serde_json::from_str(&self.printed(&["--json"], 1)).unwrap();
        assert_eq!(plan["complete"], false);
        plan
    }
}
pub(crate) fn out(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}
pub(crate) fn err(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

/// The plan's entry for the agent with this label.
fn of<'a>(plan: &'a Value, label: &str) -> &'a Value {
    plan["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["agent"] == label)
        .unwrap_or_else(|| panic!("no agent {label} in {plan:#}"))
}
/// The commits of one agent the plan puts to `purpose` (`join` or `saved`), in order.
fn commits(agent: &Value, purpose: &str) -> Vec<String> {
    agent["sources"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|source| source["use"] == purpose)
        .flat_map(|source| source["commits"].as_array().unwrap().clone())
        .map(|commit| commit["id"].as_str().unwrap().to_owned())
        .collect()
}
/// The commits of one agent the plan names as on no branch.
fn loose(agent: &Value) -> Vec<&str> {
    let commits = agent["on_no_branch"].as_array().unwrap();
    commits.iter().map(|c| c["id"].as_str().unwrap()).collect()
}
/// The branch each of the agent's sources names, in order.
fn branches(agent: &Value) -> Vec<Option<&str>> {
    let sources = agent["sources"].as_array().unwrap();
    sources.iter().map(|s| s["branch"].as_str()).collect()
}
/// The agent's listed commits that no agent's log shows being made.
fn maker_unknown(agent: &Value) -> Vec<&str> {
    let ids = agent["maker_unknown"].as_array();
    ids.into_iter()
        .flatten()
        .map(|id| id.as_str().unwrap())
        .collect()
}
/// The commits listed under an agent that others made which did not complete.
fn not_completed(agent: &Value) -> Value {
    agent["from_incomplete_agents"].clone()
}
/// What could not be read of one agent.
fn problem<'a>(plan: &'a Value, label: &str) -> &'a str {
    of(plan, label)["problem"].as_str().unwrap_or("")
}

#[test]
fn untracked_bytecode_is_harmless_and_a_real_file_beside_it_is_not() {
    let mut run = Run::new();
    let cached = |tree: &Path| {
        fs::create_dir(tree.join("__pycache__")).unwrap();
        fs::write(tree.join("__pycache__/tool.cpython-313.pyc"), "x").unwrap();
    };
    let quiet = run.agent("quiet");
    cached(&quiet.tree);
    let noted = run.agent("noted");
    cached(&noted.tree);
    fs::write(noted.tree.join("notes.txt"), "keep me").unwrap();
    // A folder with the right name and something else in it is a real folder.
    let posing = run.agent("posing");
    cached(&posing.tree);
    fs::write(posing.tree.join("__pycache__/tool.py"), "print(1)").unwrap();
    // A manifest beside `dist` says that the project builds, not that the folder was built.
    let built = run.agent("built");
    commit(&built.tree, "package.json", "add a manifest");
    fs::create_dir(built.tree.join("dist")).unwrap();
    fs::write(built.tree.join("dist/page.html"), "by hand").unwrap();
    for agent in [&quiet, &noted, &posing, &built] {
        run.complete(agent);
    }
    run.end("completed");

    let plan = run.plan();
    let folder = |label: &str| of(&plan, label)["folder"].clone();
    assert_eq!(folder("quiet")["build_output"], json!(["__pycache__/"]));
    assert_eq!(folder("quiet")["untracked"], json!([]));
    assert_eq!(folder("noted")["build_output"], json!(["__pycache__/"]));
    assert_eq!(folder("noted")["untracked"], json!(["notes.txt"]));
    assert_eq!(folder("posing")["build_output"], json!([]));
    assert_eq!(folder("posing")["untracked"], json!(["__pycache__/"]));
    assert_eq!(folder("built")["build_output"], json!([]));
    assert_eq!(folder("built")["untracked"], json!(["dist/"]));

    let text = run.text();
    assert!(
        text.contains("  1 holds only build output (__pycache__/)\n"),
        "{text}"
    );
    assert!(
        text.contains("  noted: 1 new file or folder not committed (notes.txt)\n"),
        "{text}"
    );
}

#[test]
fn a_commit_on_two_branches_counts_once() {
    let mut run = Run::new();
    let first = run.agent("first");
    let shared = commit(&first.tree, "shared.txt", "shared work");
    // The second agent builds on the first one's commit, on a branch of its own.
    let second = run.agent("second");
    git(&second.tree, &["merge", "-q", "--ff-only", &first.branch]);
    git(&second.tree, &["switch", "-q", "-c", "more-work"]);
    let more = commit(&second.tree, "more.txt", "more work");
    // The third one finishes with nothing but the first one's commit.
    let third = run.agent("third");
    git(&third.tree, &["merge", "-q", "--ff-only", &first.branch]);
    run.complete(&first);
    run.complete(&second);
    run.complete(&third);
    run.end("completed");

    let plan = run.plan();
    assert_eq!(
        plan["commits"],
        json!({"to_join": 2, "saved": 0, "on_no_branch": 0})
    );
    assert_eq!(
        commits(of(&plan, "first"), "join"),
        std::slice::from_ref(&shared)
    );
    assert_eq!(commits(of(&plan, "second"), "join"), [more]);
    assert!(commits(of(&plan, "third"), "join").is_empty());
    assert_eq!(
        of(&plan, "third")["sources"][0]["counted_elsewhere"],
        1,
        "{plan:#}"
    );
    let text = run.text();
    assert!(text.contains("2 commits from 2 agents"), "{text}");
    assert_eq!(text.matches(&shared[..12]).count(), 1, "{text}");
}

#[test]
fn commits_on_switched_branches_and_detached_heads_are_found() {
    let mut run = Run::new();
    // Finished on a branch of its own, after a commit on the run's branch.
    let switched = run.agent("switched");
    let on_recorded = commit(&switched.tree, "a.txt", "on the run's branch");
    git(&switched.tree, &["switch", "-q", "-c", "own-branch"]);
    let on_own = commit(&switched.tree, "b.txt", "on its own branch");
    // Finished on no branch.
    let detached = run.agent("detached");
    git(&detached.tree, &["switch", "-q", "--detach"]);
    let on_none = commit(&detached.tree, "c.txt", "on no branch");
    // Committed on a branch of its own and on no branch, then went back to the run's branch.
    let returned = run.agent("returned");
    git(&returned.tree, &["switch", "-q", "-c", "left-branch"]);
    let left = commit(&returned.tree, "d.txt", "left on a branch");
    git(&returned.tree, &["switch", "-q", "--detach", &run.base]);
    let lost = commit(&returned.tree, "e.txt", "left on no branch");
    git(&returned.tree, &["switch", "-q", &returned.branch]);
    // Looked at a branch that was there before the run: none of that is the agent's work.
    git(&run.repo, &["switch", "-q", "-c", "older"]);
    commit(&run.repo, "older.txt", "the person's own work");
    git(&run.repo, &["switch", "-q", "main"]);
    let looked = run.agent("looked");
    git(&looked.tree, &["switch", "-q", "older"]);
    // Replaced its first commit: only the second one is its work.
    let amended = run.agent("amended");
    let first_try = commit(&amended.tree, "f.txt", "first try");
    git(
        &amended.tree,
        &["commit", "-q", "--amend", "-m", "second try"],
    );
    let kept = git(&amended.tree, &["rev-parse", "HEAD"]);
    // Renamed the branch the run made for it.
    let renamed = run.agent("renamed");
    let under_a_new_name = commit(&renamed.tree, "g.txt", "on a renamed branch");
    git(&renamed.tree, &["branch", "-m", "better-name"]);
    // Made two commits and dropped the first by a rebase, which writes the second again.
    let rebased = run.agent("rebased");
    let first = commit(&rebased.tree, "i.txt", "to drop");
    let second = commit(&rebased.tree, "j.txt", "to keep");
    git(
        &rebased.tree,
        &["rebase", "-q", "--onto", "HEAD~2", "HEAD~1"],
    );
    let rewritten = git(&rebased.tree, &["rev-parse", "HEAD"]);
    // Left a branch and deleted it.
    let deleted = run.agent("deleted");
    git(&deleted.tree, &["switch", "-q", "-c", "try-out"]);
    let dropped = commit(&deleted.tree, "h.txt", "on a deleted branch");
    git(&deleted.tree, &["switch", "-q", &deleted.branch]);
    git(&deleted.tree, &["branch", "-q", "-D", "try-out"]);
    for agent in [
        &switched, &detached, &returned, &looked, &amended, &renamed, &rebased, &deleted,
    ] {
        run.complete(agent);
    }
    run.end("completed");

    let plan = run.plan();
    assert_eq!(
        plan["commits"],
        json!({"to_join": 7, "saved": 0, "on_no_branch": 5})
    );
    let agent = of(&plan, "switched");
    assert_eq!(commits(agent, "join"), [on_recorded, on_own]);
    // The branch it finished on holds both commits.
    assert_eq!(branches(agent), [Some("own-branch")]);
    let agent = of(&plan, "detached");
    assert_eq!(commits(agent, "join"), std::slice::from_ref(&on_none));
    assert_eq!(agent["sources"][0]["branch"], Value::Null);
    assert_eq!(agent["sources"][0]["tip"], on_none);
    let agent = of(&plan, "returned");
    assert_eq!(commits(agent, "join"), [left]);
    assert_eq!(agent["sources"][0]["branch"], "left-branch");
    // A commit nothing points at any more is named, so it is not lost without a word.
    assert_eq!(loose(agent), [lost]);
    assert_eq!(of(&plan, "looked")["sources"], json!([]));
    assert_eq!(
        plan["notes"],
        json!([
            "agent looked had branch older checked out; no agent's log shows who made 1 commit there, so this plan leaves it out"
        ])
    );
    let agent = of(&plan, "amended");
    assert_eq!(commits(agent, "join"), [kept]);
    assert_eq!(loose(agent), [first_try]);
    let agent = of(&plan, "renamed");
    assert_eq!(commits(agent, "join"), [under_a_new_name]);
    assert_eq!(agent["sources"][0]["branch"], "better-name");
    let agent = of(&plan, "rebased");
    assert_eq!(commits(agent, "join"), [rewritten]);
    assert_eq!(loose(agent), [first, second]);
    let agent = of(&plan, "deleted");
    assert_eq!(agent["sources"], json!([]));
    assert_eq!(loose(agent), [dropped.as_str()]);

    let text = run.text();
    for line in [
        "  detached (on no branch): ",
        &format!("  deleted:  {} on a deleted branch\n", &dropped[..12]),
        "  These are usually older versions of the commits above, left by an amend, a rebase or a reset. Talaria does not check that, so look at any you do not recognise.\n",
        "No commits of their own to join: looked\n",
        "  8 hold nothing uncommitted\n",
        "  agent looked had branch older checked out; ",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
}

/// Every path of the repository and the run with what it holds and when it was written. The home
/// folder is left out: Talaria keeps its flight recording of every command there.
pub(crate) fn everything(run: &Run) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
    let mut found = BTreeMap::new();
    let mut folders = vec![run.repo.clone(), run.dir.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = path.symlink_metadata().unwrap();
            let bytes = if meta.is_dir() {
                folders.push(path.clone());
                Vec::new()
            } else {
                fs::read(&path).unwrap()
            };
            found.insert(path, (bytes, meta.modified().unwrap()));
        }
    }
    found
}

#[test]
fn a_plan_changes_no_ref_file_or_folder() {
    let mut run = Run::new();
    let worker = run.agent("worker");
    commit(&worker.tree, "work.txt", "work");
    fs::create_dir(worker.tree.join("__pycache__")).unwrap();
    fs::write(worker.tree.join("__pycache__/a.pyc"), "x").unwrap();
    // Written again with the same text, so `git status` would like to refresh the index.
    fs::write(worker.tree.join("README.md"), "start\n").unwrap();
    let drifter = run.agent("drifter");
    git(&drifter.tree, &["switch", "-q", "--detach"]);
    commit(&drifter.tree, "drift.txt", "drift");
    git(&drifter.tree, &["switch", "-q", &drifter.branch]);
    fs::write(drifter.tree.join("draft.txt"), "draft").unwrap();
    let gone = run.agent("gone");
    commit(&gone.tree, "gone.txt", "gone");
    fs::remove_dir_all(&gone.tree).unwrap();
    for agent in [&worker, &drifter, &gone] {
        run.complete(agent);
    }
    run.end("completed");
    // Programs the repository names would be run by a careless read.
    let marker = run.temp.path().join("a-program-ran");
    let program = run.temp.path().join("program.sh");
    fs::write(
        &program,
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    }
    git(
        &run.repo,
        &["config", "core.fsmonitor", program.to_str().unwrap()],
    );
    git(
        &run.repo,
        &["config", "filter.agent.clean", program.to_str().unwrap()],
    );
    fs::create_dir_all(run.repo.join(".git/info")).unwrap();
    fs::write(run.repo.join(".git/info/attributes"), "* filter=agent\n").unwrap();

    let look = || {
        (
            git(&run.repo, &["for-each-ref"]),
            git(&run.repo, &["worktree", "list", "--porcelain"]),
            git(&run.repo, &["rev-parse", "HEAD"]),
        )
    };
    let refs = look();
    let files = everything(&run);
    let _ = fs::remove_file(&marker);
    let text = run.text();
    assert!(text.contains("2 commits from 2 agents"), "{text}");
    run.plan();
    assert!(!marker.exists(), "a program the repository names was run");
    let after = everything(&run);
    assert_eq!(
        files.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    for (path, before) in &files {
        assert!(after[path] == *before, "{} changed", path.display());
    }
    assert_eq!(look(), refs);
}

#[test]
fn an_unfinished_run_is_refused() {
    // Interrupted: no recorded end and no runner.
    let mut run = Run::new();
    let agent = run.agent("worker");
    commit(&agent.tree, "work.txt", "work");
    for extra in [&[][..], &["--json"]] {
        let refused = run.join_run(RUN, extra);
        assert_eq!(refused.status.code(), Some(2));
        assert_eq!(out(&refused), "");
        let said = err(&refused);
        assert!(
            said.contains(&format!("run {RUN} was interrupted")),
            "{said}"
        );
    }
    // Parked: an agent waits for an answer.
    run.record(
        json!({"t":"call_attention","key":agent.key,"attempt":0,"episode":0,
        "cause":"unknown","turn":0,"admission_id":"admission-0","execution_generation":1,
        "detail":"receipt unknown"}),
    );
    let refused = run.join_run(RUN, &[]);
    assert_eq!(refused.status.code(), Some(2));
    let said = err(&refused);
    assert!(said.contains(&format!("run {RUN} is parked")), "{said}");
    // Held by a runner, even one that has written the end already.
    run.complete(&agent);
    run.end("completed");
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .open(run.dir.join("run.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let refused = run.join_run(RUN, &[]);
    assert_eq!(refused.status.code(), Some(2));
    let said = err(&refused);
    assert!(
        said.contains(&format!("run {RUN} is still running")),
        "{said}"
    );
    // The same run is planned once the runner lets it go.
    lock.unlock().unwrap();
    assert_eq!(run.plan()["commits"]["to_join"], 1);
}

#[test]
fn commits_of_agents_cut_short_or_failed_are_saved_not_joined() {
    let mut run = Run::new();
    let good = run.agent("good");
    let landed = commit(&good.tree, "good.txt", "good work");
    let cut = run.agent("cut");
    let half = commit(&cut.tree, "half.txt", "half the work");
    fs::write(cut.tree.join("rest.txt"), "the rest").unwrap();
    // The branch the runner makes when it saves what a cut short agent left.
    let snapshot = format!("{}-saved", cut.branch);
    save_agent_worktree(&run.dir, &cut.tree, &snapshot, "Save uncommitted work").unwrap();
    let rest = git(&run.repo, &["rev-parse", &snapshot]);
    let failed = run.agent("failed");
    let broken = commit(&failed.tree, "broken.txt", "broken work");
    let stopped = run.agent("stopped");
    let early = commit(&stopped.tree, "early.txt", "stopped early");
    // Never finished: the run ended without it.
    let open = run.agent("open");
    let unknown = commit(&open.tree, "open.txt", "still open");
    // Finished on top of what the failed agent committed, so that commit is joined with it.
    let rescue = run.agent("rescue");
    let salvaged = commit(&failed.tree, "salvage.txt", "worth keeping");
    git(&rescue.tree, &["merge", "-q", "--ff-only", &failed.branch]);
    git(&failed.tree, &["reset", "-q", "--hard", &broken]);
    let last = commit(&failed.tree, "last.txt", "last try");
    run.finish(
        &cut,
        json!({"kind":"completed","value":"partial","cut_short":{"steps":60,"limit":60,"saved_branch":snapshot}}),
    );
    run.finish(&failed, json!({"kind":"failed","reason":"gave up"}));
    run.finish(&stopped, json!({"kind":"stopped","reason":"over budget"}));
    run.complete(&rescue);
    run.complete(&good);
    run.end("completed_with_failures");

    let plan = run.plan();
    assert_eq!(plan["run_status"], "completed_with_failures");
    assert_eq!(
        plan["commits"],
        json!({"to_join": 3, "saved": 5, "on_no_branch": 0})
    );
    assert_eq!(commits(of(&plan, "good"), "join"), [landed]);
    assert_eq!(commits(of(&plan, "rescue"), "join"), [broken, salvaged]);
    for (label, ending, saved) in [
        ("cut", "cut_short", vec![half, rest]),
        ("failed", "failed", vec![last]),
        ("stopped", "stopped", vec![early]),
        ("open", "unfinished", vec![unknown]),
    ] {
        let agent = of(&plan, label);
        assert_eq!(agent["ending"], ending);
        assert_eq!(commits(agent, "join"), Vec::<String>::new(), "{label}");
        assert_eq!(commits(agent, "saved"), saved, "{label}");
        assert_eq!(
            agent["sources"][0]["saved_because"], "agent_did_not_complete",
            "{label}"
        );
    }
    let kept = &of(&plan, "cut")["sources"][1];
    assert_eq!(kept["branch"], snapshot);
    assert_eq!(kept["saved_because"], "uncommitted_work");
    // Agents come in the order they finished; one that never did comes last.
    let order: Vec<_> = plan["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|agent| agent["agent"].as_str().unwrap())
        .collect();
    assert_eq!(
        order,
        ["cut", "failed", "stopped", "rescue", "good", "open"]
    );

    let text = run.text();
    let (to_join, saved) = text.split_once("\nSaved, not joined:\n").unwrap();
    assert!(to_join.contains("good work"), "{text}");
    for subject in ["half the work", "last try", "stopped early", "still open"] {
        assert!(saved.contains(subject), "{subject}: {text}");
        assert!(!to_join.contains(subject), "{subject}: {text}");
    }
    assert!(saved.contains("  cut (cut short): "), "{text}");
}

#[test]
fn what_a_finished_agent_left_uncommitted_is_saved_and_not_joined() {
    let mut run = Run::new();
    let save = |run: &Run, agent: &Agent| {
        fs::write(agent.tree.join("notes.txt"), "keep me").unwrap();
        fs::create_dir(agent.tree.join("__pycache__")).unwrap();
        fs::write(agent.tree.join("__pycache__/tool.cpython-313.pyc"), "x").unwrap();
        let name = format!("{}-saved", agent.branch);
        save_agent_worktree(&run.dir, &agent.tree, &name, "Save uncommitted work").unwrap();
        git(&run.repo, &["rev-parse", &name])
    };
    let coder = run.agent("coder");
    let landed = commit(&coder.tree, "code.txt", "finished work");
    let rest = save(&run, &coder);
    let writer = run.agent("writer");
    let only = save(&run, &writer);
    run.complete(&coder);
    run.complete(&writer);
    run.end("completed");

    // Complete, and without a note about work of unknown origin.
    let plan = run.plan();
    assert_eq!(plan["notes"], json!([]));
    assert_eq!(
        plan["commits"],
        json!({"to_join": 1, "saved": 2, "on_no_branch": 0})
    );
    assert_eq!(commits(of(&plan, "coder"), "join"), [landed]);
    assert_eq!(commits(of(&plan, "writer"), "join"), Vec::<String>::new());
    for (label, agent, saved) in [("coder", &coder, &rest), ("writer", &writer, &only)] {
        let entry = of(&plan, label);
        assert_eq!(entry["ending"], "completed");
        assert_eq!(commits(entry, "saved"), [saved.as_str()], "{label}");
        let source = entry["sources"].as_array().unwrap().last().unwrap();
        assert_eq!(source["saved_because"], "uncommitted_work");
        assert_eq!(source["branch"], format!("{}-saved", agent.branch));
        // What the plan calls work is in the saved commit, and what it calls build output is not.
        assert_eq!(entry["folder"]["untracked"], json!(["notes.txt"]));
        assert_eq!(entry["folder"]["build_output"], json!(["__pycache__/"]));
        let files = git(&run.repo, &["show", "--format=", "--name-only", saved]);
        assert_eq!(files, "notes.txt", "{label}");
    }

    let text = run.text();
    let (to_join, saved) = text.split_once("\nSaved, not joined:\n").unwrap();
    assert!(to_join.contains("finished work"), "{text}");
    for label in ["coder", "writer"] {
        let line = format!("  {label} (saved uncommitted work):");
        assert!(saved.contains(&line), "{text}");
    }
}

#[test]
fn a_deleted_agent_folder_still_gives_its_commits() {
    let mut run = Run::new();
    // Git still remembers what this folder had checked out, which was no branch.
    let detached = run.agent("detached");
    git(&detached.tree, &["switch", "-q", "--detach"]);
    let on_none = commit(&detached.tree, "b.txt", "on no branch");
    fs::remove_dir_all(&detached.tree).unwrap();
    run.complete(&detached);
    run.end("completed");

    let plan = run.plan();
    let agent = of(&plan, "detached");
    assert_eq!(commits(agent, "join"), [on_none]);
    assert_eq!(agent["folder"]["exists"], false);
    assert_eq!(agent["problem"], Value::Null);
    let text = run.text();
    assert!(text.contains("  1 gone: detached\n"), "{text}");
}

#[test]
fn a_worktree_git_no_longer_keeps_makes_the_plan_incomplete() {
    let mut run = Run::new();
    let mut known = Vec::new();
    for label in ["pruned", "removed", "moved"] {
        let agent = run.agent(label);
        let recorded = commit(
            &agent.tree,
            "a.txt",
            &format!("{label}, on the run's branch"),
        );
        // What the plan cannot find once Git has forgotten the folder.
        git(&agent.tree, &["switch", "-q", "--detach"]);
        commit(&agent.tree, "b.txt", "on no branch");
        run.complete(&agent);
        known.push((label, agent, recorded));
    }
    run.end("completed");
    fs::remove_dir_all(&known[0].1.tree).unwrap();
    git(&run.repo, &["worktree", "prune"]);
    let tree = |n: usize| known[n].1.tree.to_str().unwrap();
    git(&run.repo, &["worktree", "remove", "--force", tree(1)]);
    let elsewhere = run.temp.path().join("kept");
    git(
        &run.repo,
        &["worktree", "move", tree(2), elsewhere.to_str().unwrap()],
    );

    let plan = run.incomplete();
    for (label, _, recorded) in known {
        assert_eq!(commits(of(&plan, label), "join"), [recorded], "{label}");
        let problem = problem(&plan, label);
        assert!(
            problem.contains("Git keeps no worktree at its folder"),
            "{label}: {problem}"
        );
    }
}

#[test]
fn a_moved_runs_folder_is_read_from_the_agents_folders() {
    let mut run = Run::new();
    let switched = run.agent("switched");
    git(&switched.tree, &["switch", "-q", "-c", "own-work"]);
    let on_own = commit(&switched.tree, "a.txt", "on its own branch");
    let detached = run.agent("detached");
    git(&detached.tree, &["switch", "-q", "--detach"]);
    let on_none = commit(&detached.tree, "b.txt", "on no branch");
    run.complete(&switched);
    run.complete(&detached);
    run.end("completed");
    let moved = run.temp.path().canonicalize().unwrap().join("moved");
    fs::rename(run.dir.parent().unwrap(), &moved).unwrap();
    run.dir = moved.join(RUN);

    let plan = run.plan();
    assert_eq!(commits(of(&plan, "switched"), "join"), [on_own]);
    assert_eq!(commits(of(&plan, "detached"), "join"), [on_none]);
}

#[test]
fn an_agent_whose_worktree_and_record_are_gone_is_named() {
    let mut run = Run::new();
    let gone = run.agent("gone");
    git(&gone.tree, &["switch", "-q", "-c", "own-work"]);
    commit(&gone.tree, "a.txt", "on its own branch");
    run.complete(&gone);
    run.end("completed");
    // A swarm that was killed while it removed the folder leaves this. It says nothing of what
    // became of the folder since.
    fs::write(gone.tree.with_extension("deleting"), "").unwrap();
    GitWorktrees::new(run.dir.clone(), run.repo.clone(), RUN.into())
        .remove(&gone.tree, true)
        .unwrap();
    let plan = run.incomplete();
    assert_eq!(
        plan["notes"],
        json!([
            "1 agent has no worktree left in this run, so what it committed is not known: gone"
        ])
    );
}

/// A swarm removes the folders in which nobody changed anything.
#[test]
fn an_agent_whose_worktree_went_because_it_was_untouched_is_not_missed() {
    let mut run = Run::new();
    let quiet = run.agent("quiet");
    let worker = run.agent("worker");
    let work = commit(&worker.tree, "a.txt", "work");
    run.complete(&quiet);
    run.complete(&worker);
    run.end("completed");
    let name = quiet.tree.file_name().unwrap().to_str().unwrap();
    let call = CallId {
        digest: name.strip_suffix("-0").unwrap().to_owned(),
        occurrence: 0,
    };
    GitWorktrees::new(run.dir.clone(), run.repo.clone(), RUN.into())
        .remove_untouched(&call)
        .unwrap();
    assert!(!quiet.tree.exists());
    let plan = run.plan();
    assert_eq!(commits(of(&plan, "worker"), "join"), [work]);
    assert_eq!(plan["agents"].as_array().unwrap().len(), 1);
    assert_eq!(plan["notes"], json!([]));
}

#[test]
fn the_json_plan_is_one_object_with_every_field() {
    let mut run = Run::new();
    let worker = run.agent("worker");
    let id = commit(&worker.tree, "work.txt", "work");
    fs::write(worker.tree.join("README.md"), "changed\n").unwrap();
    fs::write(worker.tree.join("new.txt"), "new").unwrap();
    fs::write(worker.tree.join("local.env"), "secret").unwrap();
    fs::create_dir(worker.tree.join("target")).unwrap();
    fs::write(worker.tree.join("target/CACHEDIR.TAG"), "").unwrap();
    run.complete(&worker);
    run.end("completed");

    let output = run.join_run(RUN, &["--json"]);
    assert_eq!(output.status.code(), Some(0), "{}", err(&output));
    assert_eq!(out(&output).lines().count(), 1);
    let call = worker.tree.file_name().unwrap().to_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&out(&output)).unwrap(),
        json!({
            "format": "talaria.workflow-join-plan.v1",
            "run_id": RUN,
            "run_status": "completed",
            "source_checkout": run.repo,
            "starting_commits": [run.base],
            "commits": {"to_join": 1, "saved": 0, "on_no_branch": 0},
            "agents": [{
                "agent": "worker",
                "call": call,
                "ending": "completed",
                "starting_commit": run.base,
                "sources": [{
                    "use": "join",
                    "saved_because": null,
                    "branch": worker.branch,
                    "tip": id,
                    "commits": [{"id": id, "subject": "work"}],
                    "in_starting_commits": [],
                    "counted_elsewhere": 0,
                }],
                "on_no_branch": [],
                "maker_unknown": [], "from_incomplete_agents": [],
                "folder": {
                    "path": worker.tree,
                    "exists": true,
                    "changed": ["README.md"],
                    "untracked": ["new.txt"],
                    "ignored": ["local.env"],
                    "build_output": ["target/"],
                    "not_examined": [],
                },
                "problem": null,
            }],
            "notes": [],
            "complete": true,
        })
    );
}

#[test]
fn a_run_that_does_not_exist_is_refused_by_name() {
    let run = Run::new();
    for extra in [&[][..], &["--json"]] {
        let refused = run.join_run("no-such-run", extra);
        assert_eq!(refused.status.code(), Some(2));
        assert_eq!(out(&refused), "");
        let said = err(&refused);
        assert!(said.contains("unknown run 'no-such-run'"), "{said}");
    }
}

#[test]
fn a_plan_that_could_not_read_everything_says_so_and_exits_one() {
    let mut run = Run::new();
    let fine = run.agent("fine");
    commit(&fine.tree, "fine.txt", "fine work");
    // Without this file the folder is no worktree, and Git would look in the folders above it.
    let cut_off = run.agent("cut-off");
    let known = commit(&cut_off.tree, "known.txt", "known work");
    fs::remove_file(cut_off.tree.join(".git")).unwrap();
    run.complete(&fine);
    run.complete(&cut_off);
    run.end("completed");

    let output = run.join_run(RUN, &["--json"]);
    assert_eq!(output.status.code(), Some(1), "{}", err(&output));
    let plan: Value = serde_json::from_str(&out(&output)).unwrap();
    assert_eq!(plan["complete"], false);
    let agent = of(&plan, "cut-off");
    assert_eq!(commits(agent, "join"), [known]);
    assert!(
        agent["problem"]
            .as_str()
            .unwrap()
            .contains("is not a git worktree of the source repository"),
        "{agent:#}"
    );
    let text = run.join_run(RUN, &[]);
    assert_eq!(text.status.code(), Some(1));
    assert!(
        out(&text).contains("This plan is incomplete: "),
        "{}",
        out(&text)
    );

    // A run whose source checkout is gone cannot be planned at all.
    fs::remove_dir_all(&run.repo).unwrap();
    let refused = run.join_run(RUN, &[]);
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(out(&refused), "");
    assert!(err(&refused).contains(&format!("run {RUN}: ")));
}

#[cfg(unix)]
#[test]
fn each_worktree_that_cannot_be_read_says_why() {
    let mut run = Run::new();
    // A link in place of the folder: what it leads to is not this run's.
    let linked = run.agent("linked");
    let known = commit(&linked.tree, "a.txt", "known work");
    let outside = run.temp.path().join("outside");
    fs::rename(&linked.tree, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &linked.tree).unwrap();
    // Nothing is left but the record.
    let vanished = run.agent("vanished");
    commit(&vanished.tree, "b.txt", "gone work");
    fs::remove_dir_all(&vanished.tree).unwrap();
    git(&run.repo, &["worktree", "prune"]);
    git(&run.repo, &["branch", "-q", "-D", &vanished.branch]);
    // On a new branch without a commit, which hides nothing.
    let unborn = run.agent("unborn");
    git(&unborn.tree, &["switch", "-q", "--orphan", "empty"]);
    for agent in [&linked, &vanished, &unborn] {
        run.complete(agent);
    }
    run.end("completed");

    let output = run.join_run(RUN, &["--json"]);
    assert_eq!(output.status.code(), Some(1), "{}", err(&output));
    let plan: Value = serde_json::from_str(&out(&output)).unwrap();
    assert_eq!(commits(of(&plan, "linked"), "join"), [known]);
    for (label, why) in [
        ("linked", "leads outside the run's worktrees folder"),
        ("vanished", "Git keeps no worktree at its folder"),
        ("unborn", ""),
    ] {
        let problem = problem(&plan, label);
        assert_eq!(problem.is_empty(), why.is_empty(), "{label}: {problem}");
        assert!(problem.contains(why), "{label}: {problem}");
    }
}

#[test]
fn a_run_without_agent_worktrees_has_nothing_to_join() {
    let mut run = Run::new();
    run.record(json!({"t":"call_intent","key":"a".repeat(32),"attempt":0,
        "call_id":{"digest":"1".repeat(64),"occurrence":0},"label":"in-place",
        "phase":null,"workflow_path":[],
        "launch":{"profile":"fixture","model":"model","toolsets":[],"skills":[],"cwd":run.repo},
        "request_id":"wf:fixture:k"}));
    run.end("completed");
    let plan = run.plan();
    assert_eq!(plan["agents"], json!([]));
    assert_eq!(
        plan["commits"],
        json!({"to_join": 0, "saved": 0, "on_no_branch": 0})
    );
    let text = run.text();
    assert!(text.contains("nothing to join"), "{text}");
    assert!(
        text.contains("1 agent ran without a worktree of its own"),
        "{text}"
    );
}

#[test]
fn work_a_later_agent_started_from_is_not_joined_twice() {
    let mut run = Run::new();
    let early = run.agent("early");
    commit(&early.tree, "early.txt", "early work");
    run.complete(&early);
    // The run merged the first agent's work into its own checkout before the next one started.
    git(&run.repo, &["merge", "-q", "--ff-only", &early.branch]);
    let next = git(&run.repo, &["rev-parse", "HEAD"]);
    let late = run.agent("late");
    let work = commit(&late.tree, "late.txt", "late work");
    run.complete(&late);
    run.end("completed");

    let plan = run.plan();
    assert_eq!(plan["starting_commits"], json!([run.base, next]));
    assert_eq!(
        plan["commits"],
        json!({"to_join": 1, "saved": 0, "on_no_branch": 0})
    );
    assert_eq!(commits(of(&plan, "late"), "join"), [work]);
    let agent = of(&plan, "early");
    assert_eq!(agent["sources"][0]["commits"], json!([]));
    assert_eq!(
        agent["sources"][0]["in_starting_commits"],
        json!([{"starting_commit": next, "commits": 1}])
    );
    assert_eq!(agent["sources"][0]["counted_elsewhere"], 0);
    let text = run.text();
    assert!(
        text.contains(&format!(
            "starting from 2 different commits ({}, {})",
            &run.base[..12],
            &next[..12]
        )),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "\nAlready in a commit that another agent started from:\n  early: 1 commit, in {}\n",
            &next[..12]
        )),
        "{text}"
    );
    assert!(!text.contains("No commits of their own"), "{text}");
}

#[test]
fn a_starting_commit_only_a_checkout_holds_is_not_also_on_no_branch() {
    let mut run = Run::new();
    let early = run.agent("early");
    git(&early.tree, &["switch", "-q", "--detach"]);
    commit(&early.tree, "one.txt", "one");
    let start = commit(&early.tree, "two.txt", "two");
    let last = commit(&early.tree, "three.txt", "three");
    // A later agent starts from the second commit and leaves it again.
    git(&run.repo, &["switch", "-q", "--detach", &start]);
    let late = run.agent("late");
    git(&run.repo, &["switch", "-q", "main"]);
    git(&late.tree, &["reset", "-q", "--hard", &run.base]);
    run.complete(&early);
    run.complete(&late);
    run.end("completed");

    let plan = run.plan();
    let agent = of(&plan, "early");
    assert_eq!(commits(agent, "join"), [last]);
    assert_eq!(
        agent["sources"][0]["in_starting_commits"],
        json!([{"starting_commit": start, "commits": 2}])
    );
    assert_eq!(loose(agent), [""; 0]);
    assert_eq!(loose(of(&plan, "late")), [""; 0]);
}

#[test]
fn work_without_a_usable_record_is_named_and_the_plan_is_incomplete() {
    let mut run = Run::new();
    let known = run.agent("known");
    commit(&known.tree, "known.txt", "known work");
    // The record of the starting commit is gone, but the branch is there.
    let unrecorded = run.agent("unrecorded");
    commit(&unrecorded.tree, "lost.txt", "lost work");
    let record = |agent: &Agent| agent.tree.with_extension("json");
    fs::remove_file(record(&unrecorded)).unwrap();
    let damaged = run.agent("damaged");
    commit(&damaged.tree, "worse.txt", "work behind a damaged record");
    fs::write(record(&damaged), "{").unwrap();
    // Without its record and under another branch name, only the folder is left to name.
    let renamed = run.agent("renamed");
    commit(&renamed.tree, "nice.txt", "work under a nicer name");
    git(&renamed.tree, &["branch", "-m", "nice-name"]);
    fs::remove_file(record(&renamed)).unwrap();
    // No agent of the run is known to have made this one.
    let stray = run.dir.join("worktrees/stray");
    fs::create_dir(&stray).unwrap();
    for agent in [&known, &unrecorded, &damaged, &renamed] {
        run.complete(agent);
    }
    run.end("completed");

    let plan = run.incomplete();
    assert_eq!(plan["agents"].as_array().unwrap().len(), 1, "{plan:#}");
    let notes = plan["notes"].to_string();
    for (branch, label) in [
        (&unrecorded.branch, "unrecorded"),
        (&damaged.branch, "damaged"),
    ] {
        assert!(
            notes.contains(&format!("branch {branch} (agent {label}) has no usable")),
            "{notes}"
        );
    }
    for (folder, agent) in [
        (&unrecorded.tree, " (agent unrecorded)"),
        (&damaged.tree, " (agent damaged)"),
        (&renamed.tree, " (agent renamed)"),
        (&stray, ""),
    ] {
        let named = format!("folder {}{agent} has no usable", folder.display());
        assert!(notes.contains(&named), "{notes}");
    }
    assert!(!notes.contains("no worktree left"), "{notes}");
    assert!(notes.contains(&format!("{} cannot be used", record(&damaged).display())));
    let text = out(&run.join_run(RUN, &[]));
    assert!(
        text.contains("could not be read. The notes say which.\n"),
        "{text}"
    );
}

#[test]
fn text_an_agent_chose_cannot_write_to_the_terminal() {
    let mut run = Run::new();
    let agent = run.agent("evil\u{1b}[2J\nname");
    commit(&agent.tree, "a.txt", "subject \u{1b}]0;title\u{7}end");
    fs::write(agent.tree.join("new\u{1b}[31m.txt"), "x").unwrap();
    git(&agent.tree, &["switch", "-q", "--detach"]);
    commit(&agent.tree, "b.txt", "tab\there \u{202e}flipped");
    run.complete(&agent);
    run.end("completed");
    let text = run.text();
    assert!(
        !text
            .chars()
            .any(|c| (c.is_control() && c != '\n') || c == '\u{202e}'),
        "{text:?}"
    );
    assert!(text.contains("evil"), "{text}");
    // The JSON is as harmless to look at, and a reader still gets the exact text.
    git(&agent.tree, &["switch", "-q", "-c", "b\u{202e}ranch\u{85}"]);
    fs::write(agent.tree.join("n\u{9b}\u{2066}.txt"), "x").unwrap();
    let line = run.printed(&["--json"], 0);
    let shown = line.trim_end_matches('\n');
    assert!(
        !shown.chars().any(talaria_core::text::is_neutralized),
        "{shown:?}"
    );
    let plan: Value = serde_json::from_str(&line).unwrap();
    let agent = &plan["agents"][0];
    assert_eq!(agent["agent"], "evil\u{1b}[2J\nname");
    assert!(branches(agent).contains(&Some("b\u{202e}ranch\u{85}")));
    assert_eq!(
        agent["folder"]["untracked"],
        json!(["new\u{1b}[31m.txt", "n\u{9b}\u{2066}.txt"])
    );
}

#[test]
fn a_commit_a_live_branch_holds_is_always_listed() {
    let mut run = Run::new();
    // The person changes a file on main that the first agent also changes.
    let stopped = run.agent("stopped");
    let backup = run.agent("backup");
    let orphan = run.agent("orphan");
    let other = run.agent("other");
    let change = commit(&run.repo, "two.txt", "the person's change");
    // A rebase that stopped at a conflict: the branch still holds the three commits.
    git(&stopped.tree, &["switch", "-q", "-c", "feat"]);
    let parts = ["one.txt", "two.txt", "three.txt"].map(|f| commit(&stopped.tree, f, f));
    git_stops(&stopped.tree, &["rebase", "main"]);
    // `git rebase <upstream> <branch>` checks the branch out without a checkout entry.
    git(&other.tree, &["switch", "-q", "-c", "feat-a"]);
    let before = commit(&other.tree, "a.txt", "on feat-a");
    git(&other.tree, &["switch", "-q", "-c", "feat-b", &run.base]);
    let on_b = commit(&other.tree, "b.txt", "on feat-b");
    git(&other.tree, &["rebase", "-q", "main", "feat-a"]);
    // A branch without history writes no checkout entry either.
    git(&orphan.tree, &["switch", "-q", "-c", "work"]);
    let on_work = commit(&orphan.tree, "c.txt", "on work");
    git(&orphan.tree, &["switch", "-q", "--orphan", "pages"]);
    let on_pages = commit(&orphan.tree, "index.html", "on pages");
    // Kept under another name, then taken off the run's branch.
    let kept = commit(&backup.tree, "d.txt", "kept elsewhere");
    git(&backup.tree, &["branch", "feature-x"]);
    git(&backup.tree, &["reset", "-q", "--hard", &run.base]);
    for agent in [&stopped, &other, &orphan, &backup] {
        run.complete(agent);
    }
    run.end("completed");

    let plan = run.plan();
    let agent = of(&plan, "stopped");
    // The rebase wrote the first part again before it stopped, on top of the person's change, and
    // the folder is there.
    let listed = commits(agent, "join");
    assert_eq!((&listed[..3], listed.len()), (&parts[..], 5), "{agent:#}");
    assert_eq!(listed[3], change);
    assert_eq!(branches(agent), [Some("feat"), Some("main"), None]);
    let agent = of(&plan, "other");
    assert_eq!(branches(agent), [Some("feat-b"), Some("feat-a")]);
    let listed = commits(agent, "join");
    // This one's rebase brought the person's change along too, which has its place already.
    assert_eq!((listed.len(), &listed[0]), (2, &on_b), "{agent:#}");
    assert_eq!(agent["sources"][1]["counted_elsewhere"], 1);
    assert_eq!(loose(agent), [before]);
    let agent = of(&plan, "orphan");
    assert_eq!(commits(agent, "join"), [on_work, on_pages]);
    assert_eq!(branches(agent), [Some("work"), Some("pages")]);
    let agent = of(&plan, "backup");
    assert_eq!(commits(agent, "join"), [kept]);
    assert_eq!(branches(agent), [Some("feature-x")]);
    assert_eq!(plan["commits"]["on_no_branch"], 1);
}

#[test]
fn a_branch_name_used_twice_hides_no_commit() {
    let mut run = Run::new();
    // The second agent takes the name by force.
    let first = run.agent("first");
    let second = run.agent("second");
    git(&first.tree, &["switch", "-q", "-c", "fix"]);
    let taken = commit(&first.tree, "a.txt", "the first fix");
    git(&first.tree, &["switch", "-q", &first.branch]);
    git(&second.tree, &["checkout", "-q", "-B", "fix", &run.base]);
    let kept = commit(&second.tree, "b.txt", "the second fix");
    // The third deletes its branch, and the fourth then uses the free name.
    let third = run.agent("third");
    let fourth = run.agent("fourth");
    git(&third.tree, &["switch", "-q", "-c", "try"]);
    let dropped = commit(&third.tree, "c.txt", "the third try");
    git(&third.tree, &["switch", "-q", &third.branch]);
    git(&third.tree, &["branch", "-q", "-D", "try"]);
    git(&fourth.tree, &["switch", "-q", "-c", "try"]);
    let tried = commit(&fourth.tree, "d.txt", "the fourth try");
    for agent in [&first, &second, &third, &fourth] {
        run.complete(agent);
    }
    run.end("completed");

    let plan = run.plan();
    for (label, lost) in [("first", taken), ("third", dropped)] {
        let agent = of(&plan, label);
        assert_eq!(agent["sources"], json!([]));
        assert_eq!(loose(agent), [lost], "{agent:#}");
    }
    assert_eq!(commits(of(&plan, "second"), "join"), [kept]);
    assert_eq!(commits(of(&plan, "fourth"), "join"), [tried]);
}

#[test]
fn every_commit_on_no_branch_is_named_once() {
    let mut run = Run::new();
    let amend = |agent: &Agent, file: &str| {
        fs::write(agent.tree.join(file), "again").unwrap();
        git(&agent.tree, &["add", file]);
        git(&agent.tree, &["commit", "-q", "--amend", "-m", "amended"]);
        git(&agent.tree, &["rev-parse", "HEAD"])
    };
    // Amended, and then taken back: the first version is what the folder ends on.
    let undone = run.agent("undone");
    git(&undone.tree, &["switch", "-q", "--detach"]);
    let wanted = commit(&undone.tree, "a.txt", "wanted after all");
    let unwanted = amend(&undone, "a.txt");
    git(&undone.tree, &["reset", "-q", "--hard", &wanted]);
    // A failed agent amends what another one ended on, and looks at what a third one left.
    let good = run.agent("good");
    git(&good.tree, &["switch", "-q", "--detach"]);
    let sound = commit(&good.tree, "b.txt", "sound work");
    let left = run.agent("left");
    git(&left.tree, &["switch", "-q", "--detach"]);
    let dropped = commit(&left.tree, "c.txt", "left behind");
    git(&left.tree, &["switch", "-q", &left.branch]);
    let bad = run.agent("bad");
    git(&bad.tree, &["switch", "-q", "--detach", &dropped]);
    git(&bad.tree, &["switch", "-q", "--detach", &sound]);
    let broken = amend(&bad, "b.txt");
    // The same line in two places is two changes, however alike the commits look.
    let twice = run.agent("twice");
    let item = "- item:\n    a: 1\n    b: 2\n    c: 3\n    d: 4\n";
    let list = |on: usize| -> String {
        let on = |n| if n == on { "    on: true\n" } else { "" };
        (0..6).map(|n| format!("{item}{}", on(n))).collect()
    };
    fs::write(twice.tree.join("list.yml"), item.repeat(6)).unwrap();
    git(&twice.tree, &["add", "list.yml"]);
    git(&twice.tree, &["commit", "-q", "-m", "the list"]);
    let set = |on: usize| {
        fs::write(twice.tree.join("list.yml"), list(on)).unwrap();
        git(&twice.tree, &["commit", "-q", "-a", "-m", "switch one on"]);
        git(&twice.tree, &["rev-parse", "HEAD"])
    };
    let second = set(1);
    git(&twice.tree, &["reset", "-q", "--hard", "HEAD~1"]);
    let fifth = set(4);
    // More versions than the text shows.
    let fussy = run.agent("fussy");
    let mut versions = vec![commit(&fussy.tree, "d.txt", "version")];
    versions.extend((0..7).map(|n| amend(&fussy, &format!("d{n}.txt"))));
    let kept = versions.pop().unwrap();
    run.fail(&bad);
    for agent in [&undone, &good, &left, &twice, &fussy] {
        run.complete(agent);
    }
    run.end("completed_with_failures");

    let plan = run.plan();
    let agent = of(&plan, "undone");
    assert_eq!(commits(agent, "join"), [wanted]);
    assert_eq!(loose(agent), [unwanted]);
    let agent = of(&plan, "good");
    assert_eq!(commits(agent, "join"), [sound]);
    let agent = of(&plan, "bad");
    assert_eq!(commits(agent, "saved"), [broken]);
    // The one that only looked at a commit finished first; it goes by who made it.
    assert!(loose(agent).is_empty(), "{agent:#}");
    assert_eq!(loose(of(&plan, "left")), [dropped.as_str()]);
    let agent = of(&plan, "twice");
    assert_eq!(commits(agent, "join")[1..], [fifth]);
    assert_eq!(loose(agent), [second]);
    let agent = of(&plan, "fussy");
    assert_eq!(commits(agent, "join"), [kept]);
    let mut named = loose(agent);
    named.sort_unstable();
    versions.sort_unstable();
    assert_eq!(named, versions);
    assert_eq!(plan["commits"]["on_no_branch"], 10);

    let text = run.text();
    let (_, group) = text.split_once("\nOn no branch, not joined:\n").unwrap();
    assert!(
        group.contains(&format!("  left:   {}", &dropped[..12])),
        "{text}"
    );
    assert_eq!(group.matches("  fussy: ").count(), 6, "{text}");
    assert!(
        group.contains("  fussy:  2 more, which --json names\n"),
        "{text}"
    );
}

#[test]
fn a_commit_only_checked_out_goes_to_the_agent_that_made_it() {
    let mut run = Run::new();
    let look = |agent: &Agent, at: &str| git(&agent.tree, &["switch", "-q", "--detach", at]);
    // One agent fails on no branch. Two others look at its commit, and one of them cleans up,
    // which writes a log entry that goes nowhere.
    let worker = run.agent("worker");
    look(&worker, "HEAD");
    let half = commit(&worker.tree, "a.txt", "half done");
    let reviewer = run.agent("reviewer");
    look(&reviewer, &half);
    let tidy = run.agent("tidy");
    look(&tidy, &half);
    git(&tidy.tree, &["reset", "-q", "--hard"]);
    // A third one tries something on top of it, on a branch, and goes back.
    let tester = run.agent("tester");
    git(&tester.tree, &["switch", "-q", "-c", "try", &half]);
    let tried = commit(&tester.tree, "try.txt", "an experiment");
    git(&tester.tree, &["reset", "-q", "--hard", "HEAD~1"]);
    // Failed and left its commit. Only the agent that found it still has it checked out.
    let quitter = run.agent("quitter");
    look(&quitter, "HEAD");
    let left = commit(&quitter.tree, "b.txt", "left behind");
    git(&quitter.tree, &["switch", "-q", &quitter.branch]);
    let finder = run.agent("finder");
    look(&finder, &left);
    // Two agents on one line of work. The first ends on what the second one added, and a third
    // goes one step back from there.
    let first = run.agent("first");
    look(&first, "HEAD");
    let sound = commit(&first.tree, "c.txt", "sound work");
    let second = run.agent("second");
    look(&second, &sound);
    let broken = commit(&second.tree, "d.txt", "broken work");
    look(&first, &broken);
    let stepper = run.agent("stepper");
    look(&stepper, &broken);
    git(&stepper.tree, &["reset", "-q", "--hard", "HEAD~1"]);
    // No agent made this one.
    let guest = run.agent("guest");
    let tree = ["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "a gift"];
    let gift = git(&run.repo, &tree);
    look(&guest, &gift);
    let glance = run.agent("glance");
    let tree = [
        "commit-tree",
        "HEAD^{tree}",
        "-p",
        "HEAD",
        "-m",
        "seen once",
    ];
    let seen = git(&run.repo, &tree);
    look(&glance, &seen);
    git(&glance.tree, &["switch", "-q", &glance.branch]);
    for agent in [
        &reviewer, &tidy, &tester, &finder, &stepper, &first, &guest, &glance,
    ] {
        run.complete(agent);
    }
    for agent in [&worker, &quitter, &second] {
        run.fail(agent);
    }
    run.end("completed_with_failures");

    let plan = run.plan();
    for (label, made, branch) in [
        ("worker", half, Some("try")),
        ("quitter", left, None),
        ("second", broken, None),
    ] {
        let agent = of(&plan, label);
        assert_eq!(commits(agent, "saved"), [made], "{agent:#}");
        assert_eq!(branches(agent), [branch], "{label}");
        assert_eq!(maker_unknown(agent), [""; 0], "{label}");
    }
    for label in ["reviewer", "tidy", "tester", "finder", "stepper"] {
        assert_eq!(of(&plan, label)["sources"], json!([]), "{label}");
    }
    assert_eq!(loose(of(&plan, "tester")), [tried]);
    assert_eq!(commits(of(&plan, "first"), "join"), [sound]);
    let agent = of(&plan, "guest");
    assert_eq!(commits(agent, "join"), [gift.as_str()]);
    assert_eq!(maker_unknown(agent), [gift.as_str()]);
    let agent = of(&plan, "glance");
    assert_eq!(loose(agent), [seen.as_str()]);
    assert_eq!(maker_unknown(agent), [seen.as_str()]);
    assert_eq!(
        plan["commits"],
        json!({"to_join": 2, "saved": 3, "on_no_branch": 2})
    );
    let text = run.text();
    for line in [
        format!(
            "  guest (on no branch, maker unknown): {} a gift\n",
            &gift[..12]
        ),
        format!("  glance (maker unknown): {} seen once\n", &seen[..12]),
        "  no agent's log shows who made 1 commit listed under agent guest; it may be yours, taken over by the agent\n".into(),
        "\nNo commits of their own to join: reviewer, tidy, finder, stepper\n".into(),
    ] {
        assert!(text.contains(&line), "{line}{text}");
    }
}

#[test]
fn work_taken_over_and_given_back_stays_with_its_maker() {
    let mut run = Run::new();
    let worker = run.agent("worker");
    let first = commit(&worker.tree, "a.txt", "half done");
    let second = commit(&worker.tree, "b.txt", "still half done");
    let take = |agent: &Agent| git(&agent.tree, &["merge", "-q", "--ff-only", &worker.branch]);
    // Took it over and went back to where it was.
    let integrator = run.agent("integrator");
    take(&integrator);
    git(&integrator.tree, &["reset", "-q", "--hard", "ORIG_HEAD"]);
    // Took it over on a branch of its own and left that branch.
    let visitor = run.agent("visitor");
    git(&visitor.tree, &["switch", "-q", "-c", "trial"]);
    take(&visitor);
    git(&visitor.tree, &["switch", "-q", &visitor.branch]);
    for agent in [&integrator, &visitor] {
        run.complete(agent);
    }
    run.fail(&worker);
    run.end("completed_with_failures");
    let plan = run.plan();
    let agent = of(&plan, "worker");
    assert_eq!(
        commits(agent, "saved"),
        [first.as_str(), second.as_str()],
        "{plan:#}"
    );
    for label in ["integrator", "visitor"] {
        assert_eq!(of(&plan, label)["sources"], json!([]), "{label}");
        assert_eq!(not_completed(of(&plan, label)), json!([]), "{label}");
    }
    assert_eq!(plan["notes"], json!([]));

    // This one gives back only the second commit, so the first is still its choice.
    let keeper = run.agent("keeper");
    take(&keeper);
    git(&keeper.tree, &["reset", "-q", "--hard", "HEAD~1"]);
    run.complete(&keeper);
    run.end("completed_with_failures");
    let plan = run.plan();
    assert_eq!(
        commits(of(&plan, "keeper"), "join"),
        std::slice::from_ref(&first)
    );
    assert_eq!(commits(of(&plan, "worker"), "saved"), [second]);
    let from = &not_completed(of(&plan, "keeper"))[0];
    assert_eq!(
        (&from["commit"], &from["agent"]),
        (&json!(first), &json!("worker"))
    );
}

#[test]
fn moving_over_the_work_of_others_takes_nothing_over() {
    let mut run = Run::new();
    let base = run.base.clone();
    let parser = run.agent("parser");
    let docs = run.agent("docs");
    let cache = run.agent("cache");
    let made = [(&parser, "parser"), (&docs, "docs"), (&cache, "cache")].map(|(agent, label)| {
        ["one.txt", "two.txt"].map(|file| commit(&agent.tree, file, &format!("{label}: {file}")))
    });
    // Looks at every agent's work on the same scratch branch.
    let reviewer = run.agent("reviewer");
    for agent in [&parser, &docs, &cache] {
        let at = agent.branch.as_str();
        git(&reviewer.tree, &["checkout", "-q", "-B", "review", at]);
    }
    git(&reviewer.tree, &["switch", "-q", &reviewer.branch]);
    git(&reviewer.tree, &["branch", "-q", "-D", "review"]);
    // Does the same on its own branch, and moves that back.
    let mover = run.agent("mover");
    git(
        &mover.tree,
        &["switch", "-q", "-C", &mover.branch, &docs.branch],
    );
    git(&mover.tree, &["switch", "-q", "-C", &mover.branch, &base]);
    // Fetches it into its own branch and resets that.
    let fetcher = run.agent("fetcher");
    for at in [&docs, &cache] {
        let into = format!("+{}:{}", at.branch, fetcher.branch);
        git(
            &fetcher.tree,
            &["fetch", "-q", "--update-head-ok", ".", &into],
        );
    }
    git(&fetcher.tree, &["reset", "-q", "--hard", &base]);
    // Applies patches on top of it, which stop, and gives up.
    let applier = run.agent("applier");
    git(&run.repo, &["switch", "-q", "-c", "patches"]);
    commit(&run.repo, "patch.txt", "a patch that fits");
    commit(&run.repo, "one.txt", "a patch that does not");
    let patches = git(&run.repo, &["format-patch", "--stdout", "main"]);
    git(&run.repo, &["switch", "-q", "main"]);
    let file = run.temp.path().join("patches");
    fs::write(&file, patches + "\n").unwrap();
    git(&applier.tree, &["switch", "-q", "--detach", &docs.branch]);
    git_stops(&applier.tree, &["am", "-q", file.to_str().unwrap()]);
    let patched = git(&applier.tree, &["rev-parse", "HEAD"]);
    git(&applier.tree, &["am", "--abort"]);
    git(&applier.tree, &["switch", "-q", &applier.branch]);
    // Rebases a merge onto it and takes that back.
    let rebaser = run.agent("rebaser");
    git(&rebaser.tree, &["switch", "-q", "-c", "side"]);
    let side = commit(&rebaser.tree, "side.txt", "side");
    git(&rebaser.tree, &["switch", "-q", &rebaser.branch]);
    let main = commit(&rebaser.tree, "main.txt", "main");
    git(&rebaser.tree, &["merge", "-q", "--no-edit", "side"]);
    let merge = git(&rebaser.tree, &["rev-parse", "HEAD"]);
    git(&rebaser.tree, &["rebase", "-q", "-r", &docs.branch]);
    git(&rebaser.tree, &["reset", "-q", "--hard", &merge]);
    // Begins the other kind of rebase onto it and gives up.
    let quitter = run.agent("quitter");
    commit(&quitter.tree, "two.txt", "its own");
    let own = git(&quitter.tree, &["rev-parse", "HEAD"]);
    git_stops(&quitter.tree, &["rebase", "-q", "--apply", &docs.branch]);
    git(&quitter.tree, &["rebase", "--abort"]);

    for agent in [
        &parser, &reviewer, &mover, &fetcher, &applier, &rebaser, &quitter,
    ] {
        run.complete(agent);
    }
    run.fail(&docs);
    run.fail(&cache);
    run.end("completed_with_failures");
    let plan = run.plan();
    for (label, purpose, commits_of) in [
        ("parser", "join", &made[0]),
        ("docs", "saved", &made[1]),
        ("cache", "saved", &made[2]),
    ] {
        assert_eq!(
            commits(of(&plan, label), purpose),
            commits_of,
            "{label}: {plan:#}"
        );
    }
    for label in ["reviewer", "mover", "fetcher", "applier"] {
        assert_eq!(of(&plan, label)["sources"], json!([]), "{label}");
    }
    assert_eq!(loose(of(&plan, "applier")), [patched.as_str()]);
    let mut listed = commits(of(&plan, "rebaser"), "join");
    listed.sort();
    let mut its = [side, main, merge];
    its.sort();
    assert_eq!(listed, its);
    assert_eq!(commits(of(&plan, "quitter"), "join"), [own]);
    assert_eq!(plan["notes"], json!([]));
}

#[test]
fn an_agent_that_saw_two_sides_of_a_branch_is_named_once() {
    let mut run = Run::new();
    let lookers = ["one", "two"].map(|label| run.agent(label));
    let sides = ["left", "right"].map(|side| {
        git(&run.repo, &["switch", "-q", "-c", side, &run.base]);
        commit(&run.repo, side, side)
    });
    git(&run.repo, &["switch", "-q", "main"]);
    for side in &sides {
        git(&run.repo, &["merge", "-q", "--no-ff", "--no-edit", side]);
    }
    git(&run.repo, &["branch", "-q", "-D", "left", "right"]);
    for looker in &lookers {
        for side in &sides {
            git(&looker.tree, &["switch", "-q", "--detach", side]);
        }
        git(&looker.tree, &["switch", "-q", &looker.branch]);
        run.complete(looker);
    }
    run.end("completed");
    assert_eq!(
        run.plan()["notes"],
        json!([
            "agents one and two had branch main checked out; no agent's log shows who made 2 commits there, so this plan leaves them out"
        ])
    );
}

#[test]
fn a_commit_no_log_tells_of_is_always_marked() {
    let mut run = Run::new();
    // A tool makes a commit, and all the log has is a reset to it.
    let squash = |agent: &Agent, onto: &str, subject: &str| {
        let args = ["commit-tree", "HEAD^{tree}", "-p", onto, "-m", subject];
        let made = git(&agent.tree, &args);
        git(&agent.tree, &["reset", "-q", "--hard", &made]);
        made
    };
    let base = run.base.clone();
    let failer = run.agent("failer");
    commit(&failer.tree, "a.txt", "one");
    commit(&failer.tree, "b.txt", "two");
    let squashed = squash(&failer, &base, "one and two");
    let taker = run.agent("taker");
    git(&taker.tree, &["merge", "-q", "--ff-only", &failer.branch]);
    // On a branch it then left, and nothing else tells of it.
    let leaver = run.agent("leaver");
    git(&leaver.tree, &["switch", "-q", "-c", "feat"]);
    squash(&leaver, &base, "on a branch it left");
    git(&leaver.tree, &["switch", "-q", &leaver.branch]);
    // A merge commit made right after a reset in a rebase, whose entry begins like the reset's.
    let rebaser = run.agent("rebaser");
    git(&rebaser.tree, &["switch", "-q", "-c", "topic"]);
    commit(&rebaser.tree, "t.txt", "topic");
    git(&rebaser.tree, &["switch", "-q", &rebaser.branch]);
    git(
        &rebaser.tree,
        &["merge", "-q", "--no-ff", "--no-edit", "topic"],
    );
    let heir = run.agent("heir");
    let lookers = ["first", "second", "third"].map(|label| run.agent(label));
    let user = commit(&run.repo, "u.txt", "by the user");
    git(&rebaser.tree, &["rebase", "-q", "-r", "main"]);
    let topic = git(&rebaser.tree, &["rev-parse", "HEAD^2"]);
    let merge = git(&rebaser.tree, &["rev-parse", "HEAD"]);
    git(&heir.tree, &["merge", "-q", "--ff-only", &rebaser.branch]);
    // Three that saw the branch get one note with the one that left it.
    for looker in &lookers {
        git(&looker.tree, &["switch", "-q", "--detach", "feat"]);
        git(&looker.tree, &["switch", "-q", &looker.branch]);
        run.complete(looker);
    }
    for agent in [&taker, &leaver, &heir] {
        run.complete(agent);
    }
    run.fail(&failer);
    run.fail(&rebaser);
    run.end("completed_with_failures");
    let plan = run.plan();
    let agent = of(&plan, "taker");
    assert_eq!(commits(agent, "join"), [squashed.as_str()], "{plan:#}");
    assert_eq!(agent["maker_unknown"], json!([squashed]));
    let agent = of(&plan, "heir");
    let mut listed = commits(agent, "join");
    listed.sort();
    let mut its = [user.as_str(), &topic, &merge];
    its.sort();
    assert_eq!(listed, its);
    assert_eq!(agent["maker_unknown"], json!([user]));
    let named = not_completed(agent);
    let named = named.as_array().unwrap().iter();
    let mut named: Vec<_> = named
        .map(|from| (&from["commit"], &from["agent"]))
        .collect();
    named.sort_by_key(|(commit, _)| commit.as_str());
    let mut made = [json!(topic), json!(merge)];
    made.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    let rebaser = json!("rebaser");
    assert_eq!(named, [(&made[0], &rebaser), (&made[1], &rebaser)]);
    let notes = plan["notes"].as_array().unwrap();
    let left_out = "agents first, second, third and leaver had branch feat checked out; no agent's log shows who made 1 commit there, so this plan leaves it out";
    assert_eq!(
        notes.iter().filter(|note| *note == left_out).count(),
        1,
        "{notes:#?}"
    );
    assert_eq!(
        notes
            .iter()
            .filter(|note| note.as_str().unwrap().contains("feat"))
            .count(),
        1
    );
}

/// Whatever an entry of a log is taken for, the plan may know less because of it, but it says
/// so: no commit goes to an agent that did not make it, or is left out, without a word.
#[test]
fn a_misread_entry_costs_a_mark_and_not_a_wrong_plan() {
    // In the last three an agent starts from a commit of another one whose entry is misread.
    for seed in (1..=4).chain([64, 122, 148]) {
        let mut any = Any(seed);
        let (run, agents, made) = any_history(&mut any);
        check_makers(
            &run,
            &agents,
            &made,
            &made.keys().collect(),
            &format!("history {seed}"),
        );
        let logs = agents
            .each_ref()
            .map(|agent| run.data(agent).join("logs/HEAD"));
        let whole = logs.each_ref().map(|log| fs::read_to_string(log).unwrap());
        for round in 0..4 {
            let mut told: BTreeSet<&String> = made.keys().collect();
            let mut changed = String::new();
            let entries: Vec<_> = made
                .iter()
                .filter_map(|(id, by)| Some((id, (*by)?)))
                .collect();
            // One entry in the first round, and about half of them in the others.
            let one = any.below(entries.len());
            let mut texts = whole.clone();
            for (number, &(id, by)) in entries.iter().enumerate() {
                if (round == 0 && number != one) || (round > 0 && any.below(2) == 0) {
                    continue;
                }
                let action = [
                    format!("reset: moving to {id}"),
                    "checkout: moving from a to b".to_owned(),
                    "words nobody thought of".to_owned(),
                ][any.below(3)]
                .clone();
                let lines = texts[by].lines().map(|line| {
                    let (entry, _) = line.split_once('\t').unwrap_or((line, ""));
                    let mut ids = entry.split(' ');
                    let new = ids.next() != Some(id) && ids.next() == Some(id);
                    if new && told.remove(id) {
                        format!("{entry}\t{action}\n")
                    } else {
                        format!("{line}\n")
                    }
                });
                texts[by] = lines.collect();
                assert!(!told.contains(id));
                changed += &format!("\n  {} of a{by}: {action}", &id[..12]);
            }
            for (log, text) in logs.iter().zip(&texts) {
                fs::write(log, text).unwrap();
            }
            check_makers(
                &run,
                &agents,
                &made,
                &told,
                &format!("history {seed}{changed}"),
            );
        }
    }
}

/// Numbers that look random and are the same in every run.
pub(crate) struct Any(pub u64);
impl Any {
    pub fn below(&mut self, end: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % end
    }
}

/// A run of three agents that commit, amend, merge, take over, give back, leave branches and look
/// at one another's work, and for each commit since the start the agent that made it. A commit
/// without one is the user's. The last agent starts later, at times from work of the first.
fn any_history(any: &mut Any) -> (Run, [Agent; 3], BTreeMap<String, Option<usize>>) {
    let mut run = Run::new();
    let mut agents = vec![run.agent("a0"), run.agent("a1")];
    let mut made = BTreeMap::new();
    let head = |tree: &Path| git(tree, &["rev-parse", "HEAD"]);
    for step in 0..18 {
        if step == 6 {
            if any.below(2) == 0 {
                let work = head(&agents[0].tree);
                git(&run.repo, &["merge", "-q", "--no-edit", &work]);
                made.entry(head(&run.repo)).or_insert(None);
            }
            agents.push(run.agent("a2"));
        }
        let by = any.below(agents.len());
        let tree = &agents[by].tree;
        let other = head(&agents[any.below(agents.len())].tree);
        let file = format!("{step}.txt");
        match any.below(12) {
            0..=3 => drop(commit(tree, &file, &format!("commit {step}"))),
            4 if head(tree) != run.base => {
                let subject = format!("amend {step}");
                git(tree, &["commit", "-q", "--amend", "-m", &subject]);
            }
            5 => drop(git(tree, &["merge", "-q", "--no-edit", &other])),
            6 | 7 => drop(git(tree, &["reset", "-q", "--hard", &other])),
            8 => drop(git(tree, &["reset", "-q", "--hard", &run.base])),
            9 => drop(git(
                tree,
                &["switch", "-q", "-c", &format!("branch-{step}")],
            )),
            10 => drop(git(tree, &["switch", "-q", &agents[by].branch])),
            11 if any.below(2) == 0 => {
                made.insert(commit(&run.repo, &file, &format!("user {step}")), None);
            }
            _ => drop(git(tree, &["switch", "-q", "--detach", &other])),
        }
        let new = head(tree);
        if new != run.base {
            made.entry(new).or_insert(Some(by));
        }
    }
    // Some of them take over what the user did.
    git(
        &agents[any.below(3)].tree,
        &["merge", "-q", "--no-edit", "main"],
    );
    for (by, agent) in agents.iter().enumerate() {
        made.entry(head(&agent.tree)).or_insert(Some(by));
        if any.below(2) == 0 {
            run.fail(agent);
        } else {
            run.complete(agent);
        }
    }
    made.remove(&run.base);
    run.end("completed_with_failures");
    let Ok(agents) = agents.try_into() else {
        panic!("three agents")
    };
    (run, agents, made)
}

/// Compare the plan with who `made` the commits. A log tells it of those in `told`.
fn check_makers(
    run: &Run,
    agents: &[Agent; 3],
    made: &BTreeMap<String, Option<usize>>,
    told: &BTreeSet<&String>,
    history: &str,
) {
    let plan = run.plan();
    let notes = plan["notes"].as_array().unwrap();
    let failed = |by: usize| of(&plan, &format!("a{by}"))["ending"] != "completed";
    for (id, &maker) in made {
        let told = maker.is_some() && told.contains(id);
        let lists = |agent: &Value| {
            let sources = commits(agent, "join")
                .into_iter()
                .chain(commits(agent, "saved"));
            sources
                .chain(loose(agent).iter().map(|&id| id.to_owned()))
                .any(|listed| listed == *id)
        };
        let of_agent = |by: &usize| of(&plan, &format!("a{by}"));
        let at = (0..agents.len()).find(|by| lists(of_agent(by)));
        let case =
            || format!("{id} made by {maker:?}, listed under {at:?}, in {history}\n{plan:#}");
        let Some(at) = at else {
            // A count at a branch tells of those another agent started from.
            let has = |tip: &Value| {
                let tip = tip.as_str().unwrap();
                git(&run.repo, &["rev-list", tip]).contains(id)
            };
            let sources = (0..agents.len()).flat_map(|by| of_agent(&by)["sources"].as_array());
            let counted = sources.flatten().any(|source| {
                let mut starts = source["in_starting_commits"].as_array().unwrap().iter();
                has(&source["tip"]) && starts.any(|start| has(&start["starting_commit"]))
            });
            // Else no log tells of it, and a note names where it is.
            assert!(counted || !told, "left out: {}", case());
            let contains = ["branch", "--format=%(refname:short)", "--contains", id];
            let holders = git(&run.repo, &contains);
            let named = holders.lines().any(|branch| {
                let named = format!("had branch {branch} checked out");
                notes
                    .iter()
                    .any(|note| note.as_str().unwrap().contains(&named))
            });
            assert!(
                counted || named || maker.is_none(),
                "left out without a word: {}",
                case()
            );
            continue;
        };
        let agent = of_agent(&at);
        let marked = agent["maker_unknown"]
            .as_array()
            .unwrap()
            .contains(&json!(id));
        assert_eq!(marked, !told, "marked: {}", case());
        let from = not_completed(agent);
        let from = from
            .as_array()
            .unwrap()
            .iter()
            .find(|from| from["commit"] == *id);
        let brought = maker.filter(|&by| told && by != at && failed(by) && !failed(at));
        assert_eq!(
            from.map(|from| from["agent"].clone()),
            brought.map(|by| json!(format!("a{by}"))),
            "made by: {}",
            case()
        );
    }
}

#[test]
fn an_entry_that_does_not_say_who_made_a_commit_is_the_weaker_claim() {
    let mut run = Run::new();
    let worker = run.agent("worker");
    let half = commit(&worker.tree, "a.txt", "half done");
    fs::write(worker.tree.join("README.md"), "edited\n").unwrap();
    let snapshot = format!("{}-saved", worker.branch);
    save_agent_worktree(&run.dir, &worker.tree, &snapshot, "Save uncommitted work").unwrap();
    let rest = git(&run.repo, &["rev-parse", &snapshot]);
    // Two that only came by, with commands whose entries say nothing.
    let mover = run.agent("mover");
    git(&mover.tree, &["switch", "-q", "-c", "scratch"]);
    git(&mover.tree, &["update-ref", "HEAD", &worker.branch]);
    git(&mover.tree, &["update-ref", "HEAD", &snapshot]);
    git(
        &mover.tree,
        &["update-ref", "-m", "have a look", "HEAD", "main"],
    );
    git(
        &mover.tree,
        &["update-ref", "-m", "look again", "HEAD", &worker.branch],
    );
    git(&mover.tree, &["switch", "-q", "--force", &mover.branch]);
    git(&mover.tree, &["branch", "-q", "-D", "scratch"]);
    let pointer = run.agent("pointer");
    for branch in [&worker.branch, &pointer.branch] {
        let to = format!("refs/heads/{branch}");
        git(&pointer.tree, &["symbolic-ref", "HEAD", &to]);
    }
    // A tool that makes commits in its own way and then moves the branch once.
    let by_tool = |agent: &Agent, subjects: &[&str]| -> Vec<String> {
        let mut made = vec!["HEAD".to_owned()];
        for subject in subjects {
            let on = made.last().unwrap();
            let args = ["commit-tree", "HEAD^{tree}", "-p", on, "-m", subject];
            made.push(git(&agent.tree, &args));
        }
        let args = [
            "update-ref",
            "-m",
            "tool: made it",
            "HEAD",
            &made[made.len() - 1],
        ];
        git(&agent.tree, &args);
        made.split_off(1)
    };
    let user = run.agent("user");
    git(&user.tree, &["switch", "-q", "-c", "tool"]);
    let tooled = by_tool(&user, &["by a tool"]).remove(0);
    let by_hand = commit(&user.tree, "h.txt", "by hand on top of it");
    git(&user.tree, &["switch", "-q", &user.branch]);
    // The same by one that failed. Another one took that over, and a commit of the user that
    // the failed one had also come by. No log tells who made these.
    let quitter = run.agent("quitter");
    let quit = by_tool(&quitter, &["one of a failed agent", "two of it"]);
    git(&run.repo, &["switch", "-q", "-c", "users"]);
    let users = commit(&run.repo, "u.txt", "by the user");
    git(&run.repo, &["switch", "-q", "main"]);
    git(&quitter.tree, &["update-ref", "HEAD", "users"]);
    git(&quitter.tree, &["update-ref", "HEAD", &quit[1]]);
    let heir = run.agent("heir");
    git(&heir.tree, &["merge", "-q", "--ff-only", &quitter.branch]);
    let built = commit(&heir.tree, "b.txt", "on top");
    let puller = run.agent("puller");
    git(&puller.tree, &["merge", "-q", "--ff-only", "users"]);

    for agent in [&mover, &pointer, &user, &heir, &puller] {
        run.complete(agent);
    }
    run.fail(&worker);
    run.fail(&quitter);
    run.end("completed_with_failures");
    let plan = run.plan();
    assert_eq!(
        commits(of(&plan, "worker"), "saved"),
        [half.as_str(), rest.as_str()],
        "{plan:#}"
    );
    for label in ["mover", "pointer"] {
        assert_eq!(of(&plan, label)["sources"], json!([]), "{label}");
    }
    let agent = of(&plan, "user");
    assert_eq!(commits(agent, "join"), [tooled.as_str(), by_hand.as_str()]);
    assert_eq!(agent["maker_unknown"], json!([tooled]));
    let agent = of(&plan, "heir");
    assert_eq!(
        commits(agent, "join"),
        [quit[0].as_str(), quit[1].as_str(), built.as_str()]
    );
    assert_eq!(agent["maker_unknown"], json!(quit));
    assert_eq!(not_completed(agent), json!([]));
    let agent = of(&plan, "puller");
    assert_eq!(commits(agent, "join"), [users.as_str()]);
    assert_eq!(agent["maker_unknown"], json!([users]));
    assert_eq!(not_completed(agent), json!([]));

    // A log that has lost the entry about it does not make the one that has it the maker.
    let log = run.data(&heir).join("logs/HEAD");
    let entries = fs::read_to_string(&log).unwrap();
    let kept = entries
        .lines()
        .filter(|line| !line.ends_with(": Fast-forward"));
    let kept: String = kept.map(|line| format!("{line}\n")).collect();
    assert_ne!(kept, entries);
    fs::write(&log, kept).unwrap();
    let plan = run.incomplete();
    assert_eq!(of(&plan, "heir")["maker_unknown"], json!(quit));
}

#[test]
fn a_notice_tells_agents_of_one_name_apart() {
    let mut run = Run::new();
    let first = run.agent("fix");
    let half = commit(&first.tree, "a.txt", "half done");
    let second = run.agent("fix");
    git(&second.tree, &["merge", "-q", "--ff-only", &first.branch]);
    run.complete(&second);
    run.fail(&first);
    run.end("completed_with_failures");
    let call = first.tree.file_name().unwrap().to_str().unwrap();
    assert_eq!(
        run.plan()["notes"],
        json!([format!(
            "1 commit to join with the work of agent fix was made by agent {call}, which did not complete (failed): {}",
            &half[..12]
        )])
    );
}

#[test]
fn work_built_on_an_agent_that_did_not_complete_says_so() {
    let mut run = Run::new();
    let base = run.base.clone();
    let on = |agent: &Agent, at: &str| git(&agent.tree, &["switch", "-q", "--detach", at]);
    let worker = run.agent("worker");
    let half = commit(&worker.tree, "a.txt", "half done");
    // One builds on it on its branch, one on no branch, and one only copies it.
    let builder = run.agent("builder");
    git(&builder.tree, &["merge", "-q", "--ff-only", &worker.branch]);
    let built = commit(&builder.tree, "b.txt", "the other half");
    let cut = run.agent("cut");
    let partial = commit(&cut.tree, "c.txt", "partial");
    let loner = run.agent("loner");
    on(&loner, &cut.branch);
    let alone = commit(&loner.tree, "d.txt", "on top of the partial work");
    let copier = run.agent("copier");
    on(&copier, &base);
    // Without `-x`, a copy made in the same second is the same commit.
    git(&copier.tree, &["cherry-pick", "-x", &worker.branch]);
    // Git has forgotten the folder of this one, so only its branch tells what it made.
    let gone = run.agent("gone");
    let from_gone = commit(&gone.tree, "e.txt", "who made this");
    let heir = run.agent("heir");
    git(
        &heir.tree,
        &["merge", "-q", "--no-ff", "--no-edit", &gone.branch],
    );
    let merged = git(&heir.tree, &["rev-parse", "HEAD"]);
    fs::remove_dir_all(&gone.tree).unwrap();
    git(&run.repo, &["worktree", "prune"]);
    for agent in [&builder, &loner, &copier, &heir] {
        run.complete(agent);
    }
    for agent in [&worker, &gone] {
        run.fail(agent);
    }
    run.finish(
        &cut,
        json!({"kind":"completed","value":"partial","cut_short":{"steps":60,"limit":60}}),
    );
    run.end("completed_with_failures");

    let plan = run.incomplete();
    for (label, other, base, own, ending) in [
        ("builder", &worker, &half, &built, "failed"),
        ("loner", &cut, &partial, &alone, "cut_short"),
        ("heir", &gone, &from_gone, &merged, "failed"),
    ] {
        let agent = of(&plan, label);
        // Its own work needs the other agent's commit, so both are to join.
        assert_eq!(
            commits(agent, "join"),
            [base.as_str(), own.as_str()],
            "{agent:#}"
        );
        let call = other.tree.file_name().unwrap().to_str().unwrap();
        let name = of(&plan, label)["agent"].as_str().unwrap();
        assert_eq!(name, label);
        let maker = &plan["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|agent| agent["call"] == call)
            .unwrap()["agent"];
        assert_eq!(
            not_completed(agent),
            json!([{"commit": base, "agent": maker, "call": call, "ending": ending}])
        );
        // One that is named is not called unknown, too.
        assert_eq!(agent["maker_unknown"], json!([]), "{label}");
    }
    assert_eq!(not_completed(of(&plan, "copier")), json!([]));
    let text = run.printed(&[], 1);
    for line in [
        format!(
            "  builder (made by worker, failed): {} half done\n",
            &half[..12]
        ),
        format!(
            "  1 commit to join with the work of agent builder was made by agent worker, which did not complete (failed): {}\n",
            &half[..12]
        ),
        format!(
            "  heir (made by gone, failed):      {} who made this\n",
            &from_gone[..12]
        ),
        format!(
            "  loner (made by cut, cut short):   {} partial\n",
            &partial[..12]
        ),
        format!(
            "  1 commit to join with the work of agent loner was made by agent cut, which did not complete (cut short): {}\n",
            &partial[..12]
        ),
    ] {
        assert!(text.contains(&line), "{line}{text}");
    }
}

#[test]
fn a_run_git_may_have_forgotten_commits_of_is_incomplete() {
    let mut run = Run::new();
    run.started(40);
    let worker = run.agent("worker");
    git(&worker.tree, &["switch", "-q", "--detach"]);
    let fix = commit(&worker.tree, "fix.py", "the only copy of the fix");
    git(&worker.tree, &["switch", "-q", &worker.branch]);
    let notes = commit(&worker.tree, "notes.md", "notes");
    run.complete(&worker);
    run.end("completed");
    // Let the log be as old as the run. The time stands before the time zone.
    let log = run.data(&worker).join("logs/HEAD");
    let entries = fs::read_to_string(&log).unwrap();
    let old = days_ago(40).to_string();
    let aged: String = entries
        .lines()
        .map(|line| {
            let (entry, action) = line.split_once('\t').unwrap_or((line, ""));
            let mut words: Vec<&str> = entry.split(' ').collect();
            let time = words.len() - 2;
            words[time] = &old;
            format!("{}\t{action}\n", words.join(" "))
        })
        .collect();
    fs::write(&log, aged).unwrap();
    let why = "this run goes back 40 days, and in this repository Git can forget commits on no branch after 30 days, so some that its agents left may already be gone";

    // Nothing is lost yet, but nothing can tell.
    let plan = run.incomplete();
    assert_eq!(loose(of(&plan, "worker")), [fix.as_str()]);
    assert_eq!(plan["notes"], json!([why]));
    // The limits Git documents as its own. Some versions take one for the other, and then the
    // entries about the branch go as well.
    let limits = [
        "gc.reflogExpire=90.days",
        "gc.reflogExpireUnreachable=30.days",
    ];
    let gc = ["-c", limits[0], "-c", limits[1], "gc", "-q", "--prune=now"];
    git(&run.repo, &gc);
    let plan = run.incomplete();
    let agent = of(&plan, "worker");
    assert_eq!(commits(agent, "join"), [notes]);
    assert_eq!(agent["on_no_branch"], json!([]), "Git kept the fix");
    assert_eq!(plan["notes"], json!([why]));
    let text = run.printed(&[], 1);
    assert!(text.contains(&format!("  {why}\n")), "{text}");
    assert!(text.contains("The notes say which.\n"), "{text}");

    // Without the old entries the run's own start still tells how old they were.
    let kept = fs::read_to_string(&log).unwrap();
    fs::write(&log, kept.replace(&old, &days_ago(0).to_string())).unwrap();
    assert_eq!(run.incomplete()["notes"], json!([why]));
    // An entry can also be older than the run, when an agent sets the date Git writes.
    run.started(0);
    assert_eq!(run.plan()["notes"], json!([]));
    fs::write(&log, kept).unwrap();
    let why = why.replace("this run goes back", "the logs of this run go back");
    assert_eq!(run.incomplete()["notes"], json!([why]));
}

#[test]
fn the_limit_git_uses_decides_when_a_plan_comes_too_late() {
    let mut run = Run::new();
    let agent = run.agent("agent");
    commit(&agent.tree, "a.txt", "work");
    run.complete(&agent);
    run.end("completed");
    let settings = run.temp.path().join("home/.gitconfig");
    let both = |of: &str, limit: &str| {
        format!("[gc{of}]\nreflogExpire = {limit}\nreflogExpireUnreachable = {limit}\n")
    };
    let short = "[gc]\nreflogExpireUnreachable = 2.days\n";
    for (settings_text, days, limit) in [
        (String::new(), 29, None),
        (String::new(), 31, Some("after 30 days")),
        (short.into(), 1, None),
        (short.into(), 3, Some("after 2 days")),
        // Entries older than this go too, whatever they tell of.
        (
            "[gc]\nreflogExpire = 1.week\n".into(),
            8,
            Some("after 7 days"),
        ),
        (both("", "now"), 0, Some("at once")),
        (both("", "never"), 4000, None),
        // Only one of the two is off. The other one still has its limit.
        (
            "[gc]\nreflogExpireUnreachable = never\n".into(),
            100,
            Some("after 30 days"),
        ),
        // Settings for some logs only. The one of a folder's HEAD goes by two names.
        (both(" \"refs/*\"", "now"), 3, None),
        (both(" \"*\"", "never"), 4000, None),
        (both(" \"*HEAD\"", "never"), 4000, None),
        (both(" \"worktrees/*\"", "never"), 31, Some("after 30 days")),
        (
            both(" \"worktrees/*/HEA?\"", "3.days"),
            4,
            Some("after 3 days"),
        ),
        // The first pattern that fits counts, and the last value for it.
        (
            both(" \"*\"", "never") + &both(" \"HEAD\"", "now"),
            100,
            None,
        ),
        (both(" \"*\"", "now") + &both(" \"*\"", "never"), 100, None),
        // What such a pattern fits is not worked out, so the shorter limit counts.
        (both(" \"[H]EAD\"", "3.days"), 4, Some("after 3 days")),
        (both(" \"[H]EAD\"", "never"), 31, Some("after 30 days")),
    ] {
        fs::write(&settings, &settings_text).unwrap();
        run.started(days);
        let plan = if limit.is_some() {
            run.incomplete()
        } else {
            run.plan()
        };
        let note = plan["notes"][0].as_str().unwrap_or("");
        assert!(
            limit.map_or(note.is_empty(), |limit| {
                note.contains(&format!("Git can forget commits on no branch {limit},"))
            }),
            "{days} days, {settings_text}: {note}"
        );
    }
    // The repository's own settings count as well.
    fs::write(&settings, "").unwrap();
    git(
        &run.repo,
        &["config", "gc.reflogExpireUnreachable", "5.days"],
    );
    run.started(6);
    let plan = run.incomplete();
    let note = plan["notes"][0].as_str().unwrap();
    assert!(note.contains("goes back 6 days"), "{note}");
    assert!(note.contains("after 5 days"), "{note}");
    // A value that is no time stops Git as well.
    git(
        &run.repo,
        &["config", "gc.reflogExpireUnreachable", "soon-ish"],
    );
    let plan = run.incomplete();
    let note = plan["notes"][0].as_str().unwrap();
    assert!(note.contains("cannot read how long Git keeps"), "{note}");
}

#[test]
fn what_lies_below_saved_changes_is_not_called_uncommitted() {
    let mut run = Run::new();
    let save = |run: &Run, agent: &Agent| {
        fs::write(agent.tree.join("README.md"), "edited\n").unwrap();
        let branch = format!("{}-saved", agent.branch);
        save_agent_worktree(&run.dir, &agent.tree, &branch, "Save uncommitted work").unwrap();
        git(&run.repo, &["rev-parse", &branch])
    };
    // Edited files on top of a commit of an agent that failed.
    let worker = run.agent("worker");
    git(&worker.tree, &["switch", "-q", "--detach"]);
    let half = commit(&worker.tree, "a.txt", "half done");
    let reviewer = run.agent("reviewer");
    git(&reviewer.tree, &["switch", "-q", "--detach", &half]);
    let edits = save(&run, &reviewer);
    // Only the branch with the saved changes still tells of this agent's commit.
    let forgotten = run.agent("forgotten");
    git(&forgotten.tree, &["switch", "-q", "--detach"]);
    let done = commit(&forgotten.tree, "b.txt", "done");
    let rest = save(&run, &forgotten);
    fs::remove_dir_all(&forgotten.tree).unwrap();
    git(&run.repo, &["worktree", "prune"]);
    for agent in [&reviewer, &forgotten] {
        run.complete(agent);
    }
    run.fail(&worker);
    run.end("completed_with_failures");

    let plan = run.incomplete();
    assert_eq!(commits(of(&plan, "worker"), "saved"), [half], "{plan:#}");
    let agent = of(&plan, "reviewer");
    assert_eq!(commits(agent, "saved"), [edits]);
    assert_eq!(commits(agent, "join"), [""; 0]);
    let agent = of(&plan, "forgotten");
    assert_eq!(commits(agent, "saved"), [rest]);
    assert_eq!(commits(agent, "join"), [done.as_str()]);
    assert_eq!(maker_unknown(agent), [done.as_str()]);
}

#[test]
fn a_gap_in_a_log_takes_no_commit_from_its_maker() {
    let mut run = Run::new();
    let worker = run.agent("worker");
    let half = commit(&worker.tree, "a.txt", "half done");
    git(&run.repo, &["switch", "-q", "-c", "idea"]);
    let idea = commit(&run.repo, "idea.txt", "the person's idea");
    git(&run.repo, &["switch", "-q", "main"]);
    // Looked at both, and its log lost the first entry.
    let reviewer = run.agent("reviewer");
    for at in [&worker.branch, &idea, &reviewer.branch] {
        git(&reviewer.tree, &["checkout", "-q", "--detach", at]);
    }
    let log = run.data(&reviewer).join("logs/HEAD");
    let entries = fs::read_to_string(&log).unwrap();
    fs::write(&log, entries.split_once('\n').unwrap().1).unwrap();
    // A folder that was made again at the commit starts there. That made nothing either.
    let again = run.agent("again");
    let folder = again.tree.to_str().unwrap();
    git(&run.repo, &["worktree", "remove", folder]);
    git(
        &run.repo,
        &["worktree", "add", "-q", "--detach", folder, &half],
    );
    for agent in [&reviewer, &again] {
        run.complete(agent);
    }
    run.fail(&worker);
    run.end("completed_with_failures");

    let plan = run.incomplete();
    let agent = of(&plan, "worker");
    assert_eq!(commits(agent, "saved"), [half], "{plan:#}");
    assert_eq!(maker_unknown(agent), [""; 0]);
    // Nothing drops out: the commit no log tells of stays listed, and says so.
    let agent = of(&plan, "reviewer");
    assert_eq!(commits(agent, "join"), [idea.as_str()]);
    assert_eq!(maker_unknown(agent), [idea.as_str()]);
    assert_eq!(of(&plan, "again")["sources"], json!([]));
    for label in ["reviewer", "again"] {
        let problem = problem(&plan, label);
        assert!(problem.contains("may be another agent's"), "{problem}");
    }
}

#[test]
fn commits_on_no_branch_say_how_their_agent_ended() {
    let mut run = Run::new();
    for (label, outcome) in [
        ("done", json!({"kind":"completed","value":"done"})),
        ("failed", json!({"kind":"failed","reason":"gave up"})),
        ("stopped", json!({"kind":"stopped","reason":"over budget"})),
        (
            "cut",
            json!({"kind":"completed","value":"partial","cut_short":{"steps":60,"limit":60}}),
        ),
    ] {
        let agent = run.agent(label);
        commit(&agent.tree, "a.txt", label);
        git(&agent.tree, &["reset", "-q", "--hard", &run.base]);
        run.finish(&agent, outcome);
    }
    run.end("completed_with_failures");
    let text = run.text();
    let (_, group) = text.split_once("\nOn no branch, not joined:\n").unwrap();
    for start in [
        "done: ",
        "failed (failed): ",
        "stopped (stopped): ",
        "cut (cut short): ",
    ] {
        let start = format!("  {start}");
        assert!(
            group.lines().any(|line| line.starts_with(&start)),
            "{start}: {text}"
        );
    }
}

#[test]
fn a_starting_commit_two_branches_share_is_counted_once() {
    let mut run = Run::new();
    let early = run.agent("early");
    let shared = commit(&early.tree, "a.txt", "shared");
    git(&run.repo, &["merge", "-q", "--ff-only", &early.branch]);
    let one = commit(&early.tree, "b.txt", "on the run's branch");
    git(&early.tree, &["switch", "-q", "-c", "side", &shared]);
    let two = commit(&early.tree, "c.txt", "on the side");
    let late = run.agent("late");
    for agent in [&early, &late] {
        run.complete(agent);
    }
    run.end("completed");
    let plan = run.plan();
    let agent = of(&plan, "early");
    assert_eq!(commits(agent, "join"), [one, two]);
    let counted: Vec<&Value> = agent["sources"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|source| source["in_starting_commits"].as_array().unwrap())
        .collect();
    assert_eq!(
        counted,
        [&json!({"starting_commit": shared, "commits": 1})],
        "{agent:#}"
    );
    let text = run.text();
    let line = format!("  early: 1 commit, in {}\n", &shared[..12]);
    assert_eq!(text.matches(&line).count(), 1, "{text}");
}

#[test]
fn a_stopped_rebase_is_noted() {
    let mut run = Run::new();
    let agents = ["branch", "detached", "patch"].map(|label| run.agent(label));
    let [branch, detached, patch] = &agents;
    commit(&run.repo, "two.txt", "the person's change");
    git(&branch.tree, &["switch", "-q", "-c", "feat"]);
    git(&detached.tree, &["switch", "-q", "--detach"]);
    for agent in &agents {
        commit(&agent.tree, "one.txt", "part one");
        commit(&agent.tree, "two.txt", "part two");
    }
    git_stops(&branch.tree, &["rebase", "main"]);
    git_stops(&detached.tree, &["rebase", "--apply", "main"]);
    // Applying a mailed patch keeps its data in the same place, and rewrites nothing.
    let mail = run.temp.path().join("mail");
    let shown = ["format-patch", "-1", "--stdout", "main"];
    fs::write(&mail, git(&run.repo, &shown) + "\n").unwrap();
    git_stops(&patch.tree, &["am", "-q", mail.to_str().unwrap()]);
    for agent in &agents {
        run.complete(agent);
    }
    run.end("completed");
    let plan = run.plan();
    let notes: Vec<&str> = plan["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|note| note.as_str().unwrap())
        .filter(|note| note.contains("rebase"))
        .collect();
    assert_eq!(
        notes,
        [
            "a rebase of branch feat stopped in the folder of agent branch, so a rewritten commit and its original may both be listed",
            "a rebase stopped in the folder of agent detached, so a rewritten commit and its original may both be listed",
        ]
    );
}

#[test]
fn a_branch_two_agents_shared_gives_each_its_own_commits() {
    let mut run = Run::new();
    let good = run.agent("good");
    let bad = run.agent("bad");
    git(&good.tree, &["switch", "-q", "-c", "shared"]);
    let sound = commit(&good.tree, "a.txt", "sound work");
    git(
        &bad.tree,
        &["switch", "-q", "--ignore-other-worktrees", "shared"],
    );
    let broken = commit(&bad.tree, "b.txt", "broken work");
    run.fail(&bad);
    run.complete(&good);
    run.end("completed_with_failures");

    // The second agent moved the branch the first one is on, which looks like lost log entries.
    let plan = run.incomplete();
    assert!(problem(&plan, "good").contains("does not end where the folder is"));
    let agent = of(&plan, "good");
    assert_eq!(commits(agent, "join"), [sound], "{plan:#}");
    assert_eq!(branches(agent), [Some("shared")]);
    let agent = of(&plan, "bad");
    assert_eq!(commits(agent, "saved"), [broken]);
    assert_eq!(agent["sources"][0]["counted_elsewhere"], 1);
}

#[test]
fn a_log_that_does_not_reach_the_start_makes_the_plan_incomplete() {
    let mut run = Run::new();
    let log = |run: &Run, agent: &Agent| run.data(agent).join("logs/HEAD");
    let expired = run.agent("expired");
    git(&expired.tree, &["switch", "-q", "-c", "hidden"]);
    commit(&expired.tree, "a.txt", "left behind");
    git(&expired.tree, &["switch", "-q", &expired.branch]);
    fs::write(log(&run, &expired), "").unwrap();
    // The oldest entries are gone, and the agent finished on a branch of its own.
    let late = run.agent("late");
    git(&late.tree, &["switch", "-q", "-c", "own"]);
    let on_own = commit(&late.tree, "b.txt", "on its own branch");
    let entries = fs::read_to_string(log(&run, &late)).unwrap();
    let last = entries.lines().last().unwrap();
    fs::write(log(&run, &late), format!("{last}\n")).unwrap();
    // One entry in the middle is gone. The next one still names the commit it made.
    let torn = run.agent("torn");
    git(&torn.tree, &["switch", "-q", "--detach"]);
    let lost = commit(&torn.tree, "c.txt", "left on no branch");
    git(&torn.tree, &["switch", "-q", &torn.branch]);
    let entries = fs::read_to_string(log(&run, &torn)).unwrap();
    let rest: Vec<&str> = entries
        .lines()
        .filter(|line| !line.contains("\tcommit: "))
        .collect();
    fs::write(log(&run, &torn), rest.join("\n") + "\n").unwrap();
    // Nothing is gone, but the branch was moved from outside, which leaves the same trace.
    let moved = run.agent("moved");
    commit(&moved.tree, "f.txt", "before the move");
    let to = format!("refs/heads/{}", moved.branch);
    git(&run.repo, &["update-ref", &to, "main"]);
    let after = commit(&moved.tree, "g.txt", "after the move");
    // All but the last entry is gone, which only looks like a visit to a finished branch.
    let left = run.agent("left");
    git(&left.tree, &["switch", "-q", "-c", "finished"]);
    let finished = commit(&left.tree, "e.txt", "on a finished branch");
    git(&left.tree, &["switch", "-q", &left.branch]);
    let entries = fs::read_to_string(log(&run, &left)).unwrap();
    let last = entries.lines().last().unwrap();
    fs::write(log(&run, &left), format!("{last}\n")).unwrap();
    // The newest entries are gone: the folder is not where the log ends.
    let cut = run.agent("cut");
    git(&cut.tree, &["switch", "-q", "--detach"]);
    let at_end = commit(&cut.tree, "h.txt", "where the folder is");
    let entries = fs::read_to_string(log(&run, &cut)).unwrap();
    let (rest, _) = entries.trim_end().rsplit_once('\n').unwrap();
    fs::write(log(&run, &cut), format!("{rest}\n")).unwrap();
    // The same on a branch. What the lost entries told of is on no branch, so it is not found.
    let behind = run.agent("behind");
    git(&behind.tree, &["switch", "-q", "--detach"]);
    commit(&behind.tree, "i.txt", "nobody can know");
    git(&behind.tree, &["switch", "-q", &behind.branch]);
    let on_branch = commit(&behind.tree, "j.txt", "on the branch");
    let entries = fs::read_to_string(log(&run, &behind)).unwrap();
    let kept: Vec<&str> = entries.lines().collect();
    let kept = kept[..kept.len() - 3].join("\n");
    fs::write(log(&run, &behind), kept + "\n").unwrap();
    // Never kept a log.
    git(&run.repo, &["config", "core.logAllRefUpdates", "false"]);
    let silent = run.agent("silent");
    git(&silent.tree, &["switch", "-q", "-c", "unlogged"]);
    let unlogged = commit(&silent.tree, "d.txt", "without a log");
    for agent in [
        &expired, &late, &torn, &moved, &left, &cut, &behind, &silent,
    ] {
        run.complete(agent);
    }
    run.end("completed");

    let plan = run.incomplete();
    for (label, why) in [
        ("expired", "Git keeps no log"),
        ("late", "does not reach back"),
        ("torn", "entries are missing"),
        ("moved", "or another folder moved its branch"),
        ("left", "does not reach back"),
        ("cut", "does not end where the folder is"),
        ("behind", "does not end where the folder is"),
        ("silent", "Git keeps no log"),
    ] {
        let problem = problem(&plan, label);
        assert!(problem.contains(why), "{label}: {problem}");
    }
    assert_eq!(commits(of(&plan, "late"), "join"), [on_own]);
    assert_eq!(loose(of(&plan, "torn")), [lost]);
    assert_eq!(commits(of(&plan, "moved"), "join"), [after]);
    assert_eq!(commits(of(&plan, "left"), "join"), [finished]);
    assert_eq!(commits(of(&plan, "cut"), "join"), [at_end]);
    assert_eq!(commits(of(&plan, "silent"), "join"), [unlogged]);
    assert_eq!(commits(of(&plan, "behind"), "join"), [on_branch]);
    for note in plan["notes"].as_array().unwrap() {
        let note = note.as_str().unwrap();
        assert!(note.contains("no agent's log shows"), "{note}");
        assert!(!note.contains("leaves"), "it contradicts the list: {note}");
    }
    let text = run.printed(&[], 1);
    assert!(!text.contains("No commits of their own"), "{text}");
}

#[test]
fn repositories_inside_an_agents_folder_are_named_and_not_examined() {
    let mut run = Run::new();
    let new_repository = |at: &Path| {
        fs::create_dir_all(at).unwrap();
        git(at, &["init", "-q", "-b", "main"]);
        commit(at, "page.html", "page");
    };
    // A submodule, added before the run. Each new worktree has an empty folder for it.
    let library = run.temp.path().join("library");
    new_repository(&library);
    let source = library.to_str().unwrap();
    let allow = ["-c", "protocol.file.allow=always", "submodule"];
    git(
        &run.repo,
        &[&allow[..], &["--quiet", "add", source, "lib"]].concat(),
    );
    git(&run.repo, &["commit", "-q", "-m", "add the library"]);
    let filled = |run: &mut Run, label: &str| {
        let agent = run.agent(label);
        git(
            &agent.tree,
            &[&allow[..], &["--quiet", "update", "--init"]].concat(),
        );
        agent
    };
    let empty = run.agent("empty");
    let committed = filled(&mut run, "committed");
    commit(&committed.tree.join("lib"), "fix.txt", "fix in the library");
    let edited = filled(&mut run, "edited");
    fs::write(edited.tree.join("lib/page.html"), "edited").unwrap();
    let staged = filled(&mut run, "staged");
    commit(&staged.tree.join("lib"), "fix.txt", "fix in the library");
    git(&staged.tree, &["add", "lib"]);
    // Repositories the agent made: one left alone, one committed as a link.
    let nested = run.agent("nested");
    new_repository(&nested.tree.join("web"));
    let linked = run.agent("linked");
    new_repository(&linked.tree.join("app"));
    git(&linked.tree, &["add", "app"]);
    git(&linked.tree, &["commit", "-q", "-m", "add the app"]);
    // Further down in a new folder and in build output, where Git does not report them. What a
    // link leads to is not in the folder.
    let deep = run.agent("deep");
    new_repository(&deep.tree.join("web/app"));
    new_repository(&deep.tree.join("target/src/tool"));
    fs::write(deep.tree.join("target/CACHEDIR.TAG"), "").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&library, deep.tree.join("web/link")).unwrap();
    // A repository without a checkout has no `.git` in it.
    let bare = run.agent("bare");
    fs::create_dir(bare.tree.join("backup")).unwrap();
    let copy = bare.tree.join("backup/copy.git");
    git(
        &run.repo,
        &["clone", "-q", "--mirror", source, copy.to_str().unwrap()],
    );
    // A program the inner repository names must not run.
    let marker = run.temp.path().join("a-program-ran");
    let program = format!("touch '{}'", marker.display());
    git(
        &edited.tree.join("lib"),
        &["config", "core.fsmonitor", &program],
    );
    for agent in [
        &empty, &committed, &edited, &staged, &nested, &linked, &deep, &bare,
    ] {
        run.complete(agent);
    }
    run.end("completed");

    let plan = run.incomplete();
    for (label, changed, untracked, inside) in [
        ("empty", &[][..], &[][..], &[][..]),
        ("committed", &["lib"], &[], &["lib/"]),
        ("edited", &[], &[], &["lib/"]),
        ("staged", &["lib"], &[], &["lib/"]),
        ("nested", &[], &["web/"], &["web/"]),
        ("linked", &[], &[], &["app/"]),
        ("deep", &[], &["web/"], &["target/src/tool/", "web/app/"]),
        ("bare", &[], &["backup/"], &["backup/copy.git/"]),
    ] {
        let folder = &of(&plan, label)["folder"];
        assert_eq!(folder["changed"], json!(changed), "{label}");
        assert_eq!(folder["untracked"], json!(untracked), "{label}");
        assert_eq!(folder["not_examined"], json!(inside), "{label}");
        let problem = problem(&plan, label);
        assert_eq!(problem.is_empty(), inside.is_empty(), "{label}: {problem}");
        assert!(problem.contains(&inside.join(", ")), "{label}: {problem}");
    }
    let text = run.printed(&[], 1);
    assert!(text.contains("  1 holds nothing uncommitted\n"), "{text}");
    assert!(!marker.exists(), "a program the inner repository names ran");
}

#[cfg(unix)]
#[test]
fn what_git_status_warns_about_makes_the_plan_incomplete() {
    let mut run = Run::new();
    let agent = run.agent("worker");
    fs::create_dir(agent.tree.join("data")).unwrap();
    fs::write(agent.tree.join("data/new.txt"), "new").unwrap();
    // Git cannot open an ignore file that is a link to itself. It warns and goes on.
    std::os::unix::fs::symlink(".gitignore", agent.tree.join("data/.gitignore")).unwrap();
    run.complete(&agent);
    run.end("completed");
    let plan = run.incomplete();
    assert_eq!(of(&plan, "worker")["folder"]["untracked"], json!(["data/"]));
    let problem = problem(&plan, "worker");
    assert!(problem.contains("data/.gitignore"), "{problem}");
}

#[test]
fn what_git_says_about_its_settings_does_not_make_the_plan_incomplete() {
    let mut run = Run::new();
    let agent = run.agent("worker");
    fs::write(agent.tree.join("README.md"), "changed\n").unwrap();
    run.complete(&agent);
    run.end("completed");
    // Newer Git calls this setting deprecated in every command.
    let settings = run.temp.path().join("home/.gitconfig");
    fs::write(settings, "[core]\n\tfsyncObjectFiles = true\n").unwrap();
    for traced in [&[][..], &[("GIT_TRACE", "1"), ("GIT_TRACE2_PERF", "1")]] {
        run.env = traced.to_vec();
        assert_eq!(problem(&run.plan(), "worker"), "");
    }
}

#[test]
fn edits_a_stopped_rebase_or_merge_set_aside_make_the_plan_incomplete() {
    let mut run = Run::new();
    let agents = ["rebase", "merge"].map(|how| (how, run.agent(how)));
    commit(&run.repo, "two.txt", "the person's change");
    let mut aside = Vec::new();
    for (how, agent) in &agents {
        commit(&agent.tree, "two.txt", "the agent's change");
        fs::write(agent.tree.join("README.md"), "a day of work\n").unwrap();
        git_stops(&agent.tree, &[how, "--autostash", "main"]);
        let data = run.data(agent);
        let kept = ["rebase-merge/autostash", "MERGE_AUTOSTASH"].map(|file| data.join(file));
        let id = kept.iter().find_map(|file| fs::read_to_string(file).ok());
        aside.push(id.unwrap().trim().to_owned());
        run.complete(agent);
    }
    run.end("completed");
    let plan = run.incomplete();
    for ((how, _), id) in agents.iter().zip(aside) {
        let problem = problem(&plan, how);
        assert!(
            problem.contains("set uncommitted changes aside"),
            "{problem}"
        );
        assert!(problem.contains(&id), "{problem}");
    }
}

#[test]
fn stash_entries_are_mentioned_once() {
    let mut run = Run::new();
    let agents = ["one", "two"].map(|label| run.agent(label));
    for agent in &agents {
        fs::write(agent.tree.join("README.md"), "a day of work\n").unwrap();
        git(&agent.tree, &["stash", "push", "-q"]);
        run.complete(agent);
    }
    run.end("completed");
    assert_eq!(
        run.plan()["notes"],
        json!([
            "the repository has stash entries; this plan did not look at them, so check `git stash list` for work of this run"
        ])
    );
}

#[test]
fn a_plan_fetches_nothing_in_a_partial_clone() {
    let mut run = Run::new();
    // The server has a file the clone does not: the start of a rename.
    let server = run.temp.path().join("server");
    fs::create_dir(&server).unwrap();
    git(&server, &["init", "-q", "-b", "main"]);
    git(&server, &["config", "uploadpack.allowFilter", "true"]);
    git(
        &server,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
    let lines: String = (0..200).map(|n| format!("line {n}\n")).collect();
    fs::write(server.join("old.txt"), &lines).unwrap();
    git(&server, &["add", "."]);
    git(&server, &["commit", "-q", "-m", "one"]);
    git(&server, &["mv", "old.txt", "new.txt"]);
    fs::write(server.join("new.txt"), lines + "more\n").unwrap();
    git(&server, &["commit", "-q", "-a", "-m", "two"]);
    fs::remove_dir_all(&run.repo).unwrap();
    let url = format!("file://{}", server.display());
    git(
        run.temp.path(),
        &["clone", "-q", "--filter=blob:none", &url, "repo"],
    );
    let agent = run.agent("worker");
    // The same files on top of the older commit, once left on no branch and once staged.
    git(&agent.tree, &["reset", "-q", "--soft", "HEAD~1"]);
    git(&agent.tree, &["commit", "-q", "-m", "all of it"]);
    let lost = git(&agent.tree, &["rev-parse", "HEAD"]);
    git(&agent.tree, &["reset", "-q", "--soft", "HEAD~1"]);
    run.complete(&agent);
    run.end("completed");
    let marker = run.temp.path().join("fetched");
    let serve = format!("touch '{}'; git-upload-pack", marker.display());
    git(&run.repo, &["config", "remote.origin.uploadpack", &serve]);
    let objects = || {
        let missing = ["rev-list", "--objects", "--all", "--missing=print"];
        git(&run.repo, &missing)
    };
    let before = objects();
    assert!(before.contains("\n?"), "the clone lacks nothing: {before}");

    let plan = run.plan();
    let agent = of(&plan, "worker");
    assert_eq!(agent["folder"]["changed"], json!(["new.txt", "old.txt"]));
    assert_eq!(loose(agent), [lost]);
    assert!(!marker.exists(), "the plan fetched from the server");
    assert_eq!(objects(), before);
}

// Other systems refuse a file name that is not UTF-8.
#[cfg(target_os = "linux")]
#[test]
fn a_branch_name_that_is_not_utf_8_does_not_stop_the_plan() {
    use std::os::unix::ffi::OsStrExt;
    let mut run = Run::new();
    let agent = run.agent("worker");
    let work = commit(&agent.tree, "a.txt", "work");
    let odd = run.agent("odd");
    let named = Command::new("git")
        .arg("-C")
        .arg(&odd.tree)
        .args(["switch", "-q", "-c"])
        .arg(OsStr::from_bytes(b"caf\xe9"))
        .output()
        .unwrap();
    assert!(named.status.success(), "{}", err(&named));
    let served = commit(&odd.tree, "b.txt", "coffee");
    run.complete(&agent);
    run.complete(&odd);
    run.end("completed");
    let plan = run.plan();
    assert_eq!(commits(of(&plan, "worker"), "join"), [work]);
    let agent = of(&plan, "odd");
    assert_eq!(commits(agent, "join"), [served]);
    assert_eq!(branches(agent), [Some("caf\u{fffd}")]);
}

#[test]
fn a_branch_an_agent_named_after_the_runs_branch_is_its_own() {
    let mut run = Run::new();
    let agent = run.agent("worker");
    let branch = format!("{}-fix", agent.branch);
    git(&agent.tree, &["switch", "-q", "-c", &branch]);
    let fixed = commit(&agent.tree, "a.txt", "fixed");
    run.complete(&agent);
    run.end("completed");
    let plan = run.plan();
    assert_eq!(commits(of(&plan, "worker"), "join"), [fixed]);
    assert_eq!(branches(of(&plan, "worker")), [Some(branch.as_str())]);
    assert_eq!(plan["notes"], json!([]));
}

#[test]
fn a_run_whose_files_cannot_be_read_exits_one() {
    let mut run = Run::new();
    let agent = run.agent("worker");
    run.complete(&agent);
    run.end("completed");
    let journal = run.dir.join("journal.jsonl");
    let good = fs::read_to_string(&journal).unwrap();
    fs::write(&journal, format!("{{garbage\n{good}")).unwrap();
    let refused = run.join_run(RUN, &[]);
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(out(&refused), "");
    assert!(err(&refused).contains("corrupt journal.jsonl at line 1"));
    fs::write(&journal, good).unwrap();
    fs::remove_file(run.dir.join("manifest.json")).unwrap();
    let refused = run.join_run(RUN, &["--json"]);
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(out(&refused), "");
    assert!(err(&refused).contains("missing manifest.json"));
}
