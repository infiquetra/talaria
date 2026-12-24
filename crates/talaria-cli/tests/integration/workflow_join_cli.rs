//! `talaria workflow join`, run as a process on run folders and repositories made by hand.

use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use talaria_workflow::worktree::{GitWorktrees, save_agent_worktree};

const RUN: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

/// Git as an agent runs it, except that a read never refreshes an index: the tests compare
/// every file before and after the command.
fn git(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["-c", "user.name=Test", "-c", "user.email=t@example.invalid"])
        .args(args.iter().map(OsStr::new))
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}
fn commit(folder: &Path, file: &str, subject: &str) -> String {
    fs::write(folder.join(file), subject).unwrap();
    git(folder, &["add", "--", file]);
    git(folder, &["commit", "-q", "-m", subject]);
    git(folder, &["rev-parse", "HEAD"])
}

/// One agent of a run: its worktree, the branch the run made for it, and its journal key.
struct Agent {
    tree: PathBuf,
    branch: String,
    key: String,
}

/// A run folder and the repository it was started from.
struct Run {
    temp: tempfile::TempDir,
    repo: PathBuf,
    dir: PathBuf,
    base: String,
    records: Vec<Value>,
}
impl Run {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (repo, dir) = (root.join("repo"), root.join("runs").join(RUN));
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir(root.join("home")).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        fs::write(repo.join("README.md"), "start\n").unwrap();
        fs::write(repo.join(".gitignore"), "*.env\ntarget/\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "start"]);
        let base = git(&repo, &["rev-parse", "HEAD"]);
        fs::write(dir.join("run.lock"), "").unwrap();
        fs::write(dir.join("launch.json"), json!({"cwd": repo}).to_string()).unwrap();
        fs::write(
            dir.join("manifest.json"),
            json!({"v":1,"run_id":RUN,"created_at_ms":1000,
                "workflow":{"name":"fixture","script_sha256":"b".repeat(64)},"args":null,
                "started_at_ms":1000,"seed":7,"profile":"fixture","on_unknown":"wait",
                "talaria_version":"0.7.0","hermes":{},"roster":{},"approval_policy":{}})
            .to_string(),
        )
        .unwrap();
        let mut run = Self {
            temp,
            repo,
            dir,
            base,
            records: Vec::new(),
        };
        run.record(json!({"t":"run_started","run_id":RUN,"script_sha256":"b".repeat(64)}));
        run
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
    fn agent(&mut self, label: &str) -> Agent {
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
    fn finish(&mut self, agent: &Agent, outcome: Value) {
        self.record(json!({"t":"call_finished","key":agent.key,"attempt":0,
            "outcome":outcome,"turns":1}));
    }
    fn complete(&mut self, agent: &Agent) {
        self.finish(agent, json!({"kind":"completed","value":"done"}));
    }
    fn end(&mut self, outcome: &str) {
        self.record(json!({"t":"run_finished","outcome":outcome,
            "summary":{"completed":0,"failed":0,"skipped":0,"parked":0,"unfinished":0}}));
    }
    fn join_run(&self, target: &str, extra: &[&str]) -> Output {
        let root = self.temp.path().canonicalize().unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_talaria"));
        command
            .args(["workflow", "join", target, "--runs-dir"])
            .arg(self.dir.parent().unwrap())
            .args(extra)
            .current_dir(&root)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", root.join("home"));
        if let Some(profile) = crate::support::coverage_profile() {
            command.env("LLVM_PROFILE_FILE", profile);
        }
        command.output().unwrap()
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
fn out(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}
fn err(output: &Output) -> String {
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
/// The commits of one agent the plan counts as replaced.
fn replaced(agent: &Value) -> Vec<&str> {
    let commits = agent["replaced"].as_array().unwrap();
    commits.iter().map(|c| c["id"].as_str().unwrap()).collect()
}
/// The branch each of the agent's sources names, in order.
fn branches(agent: &Value) -> Vec<Option<&str>> {
    let sources = agent["sources"].as_array().unwrap();
    sources.iter().map(|s| s["branch"].as_str()).collect()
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
    assert_eq!(plan["commits"], json!({"to_join": 2, "saved": 0}));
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
    assert_eq!(plan["commits"], json!({"to_join": 7, "saved": 3}));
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
    // A commit nothing points at any more is listed, so it is not lost without a word.
    assert_eq!(commits(agent, "saved"), [lost]);
    assert_eq!(agent["sources"][1]["branch"], Value::Null);
    assert_eq!(agent["sources"][1]["saved_because"], "on_no_branch");
    assert_eq!(of(&plan, "looked")["sources"], json!([]));
    assert_eq!(
        plan["notes"],
        json!([
            "agent looked had branch older checked out; 1 commit there was not made in its folder, so this plan leaves it out"
        ])
    );
    let agent = of(&plan, "amended");
    assert_eq!(commits(agent, "join"), [kept]);
    assert_eq!(replaced(agent), [first_try]);
    let agent = of(&plan, "renamed");
    assert_eq!(commits(agent, "join"), [under_a_new_name]);
    assert_eq!(agent["sources"][0]["branch"], "better-name");
    let agent = of(&plan, "rebased");
    assert_eq!(commits(agent, "join"), [rewritten]);
    // Nothing says that the first one was not wanted, only that it is on no branch.
    assert_eq!(replaced(agent), [second]);
    assert_eq!(commits(agent, "saved"), [first]);
    let agent = of(&plan, "deleted");
    assert_eq!(commits(agent, "saved"), [dropped]);
    assert_eq!(agent["sources"][0]["saved_because"], "on_no_branch");

    let text = run.text();
    for line in [
        "  detached (on no branch): ",
        "  returned (left on no branch): ",
        "No commits of their own to join: looked\n",
        "2 commits that agents amended or rebased are left out, because what replaced them is listed; --json names them.\n",
        "  8 hold nothing uncommitted\n",
        "  agent looked had branch older checked out; ",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
}

/// Every path of the repository and the run with what it holds and when it was written. The home
/// folder is left out: Talaria keeps its flight recording of every command there.
fn everything(run: &Run) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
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
    assert_eq!(plan["commits"], json!({"to_join": 3, "saved": 5}));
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
    assert_eq!(plan["commits"], json!({"to_join": 1, "saved": 2}));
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
            "commits": {"to_join": 1, "saved": 0},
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
                "replaced": [],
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
    assert_eq!(plan["commits"], json!({"to_join": 0, "saved": 0}));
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
    assert_eq!(plan["commits"], json!({"to_join": 1, "saved": 0}));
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
    commit(&run.repo, "two.txt", "the person's change");
    // A rebase that stopped at a conflict: the branch still holds the three commits.
    git(&stopped.tree, &["switch", "-q", "-c", "feat"]);
    let parts = ["one.txt", "two.txt", "three.txt"].map(|f| commit(&stopped.tree, f, f));
    let halted = Command::new("git")
        .arg("-C")
        .arg(&stopped.tree)
        .args(["-c", "user.name=Test", "-c", "user.email=t@example.invalid"])
        .args(["rebase", "main"])
        .output()
        .unwrap();
    assert!(!halted.status.success());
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
    assert_eq!(commits(agent, "join"), parts, "{agent:#}");
    assert_eq!(branches(agent), [Some("feat")]);
    // The rebase wrote the first part again before it stopped.
    assert_eq!(replaced(agent).len(), 1);
    let agent = of(&plan, "other");
    assert_eq!(branches(agent), [Some("feat-b"), Some("feat-a")]);
    let listed = commits(agent, "join");
    assert_eq!((listed.len(), &listed[0]), (3, &on_b), "{agent:#}");
    assert_eq!(replaced(agent), [before]);
    let agent = of(&plan, "orphan");
    assert_eq!(commits(agent, "join"), [on_work, on_pages]);
    assert_eq!(branches(agent), [Some("work"), Some("pages")]);
    let agent = of(&plan, "backup");
    assert_eq!(commits(agent, "join"), [kept]);
    assert_eq!(branches(agent), [Some("feature-x")]);
    for label in ["stopped", "other", "orphan", "backup"] {
        assert!(commits(of(&plan, label), "saved").is_empty(), "{label}");
    }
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
        assert_eq!(commits(agent, "saved"), [lost], "{agent:#}");
        assert_eq!(agent["sources"][0]["saved_because"], "on_no_branch");
        assert!(replaced(agent).is_empty());
    }
    assert_eq!(commits(of(&plan, "second"), "join"), [kept]);
    assert_eq!(commits(of(&plan, "fourth"), "join"), [tried]);
}

#[test]
fn a_commit_counts_as_replaced_only_with_proof() {
    let mut run = Run::new();
    let amended = run.agent("amended");
    let drafts = ["first", "second"].map(|text| {
        fs::write(amended.tree.join("a.txt"), text).unwrap();
        git(&amended.tree, &["add", "a.txt"]);
        let how: &[&str] = if text == "first" { &[] } else { &["--amend"] };
        let args = [&["commit", "-q", "-m", text][..], how].concat();
        git(&amended.tree, &args);
        git(&amended.tree, &["rev-parse", "HEAD"])
    });
    git(&amended.tree, &["commit", "-q", "--amend", "-m", "third"]);
    // Three commits made one: the plan does not guess that nothing of them is missing.
    let squashed = run.agent("squashed");
    let parts = ["b.txt", "c.txt"].map(|file| commit(&squashed.tree, file, file));
    git(&squashed.tree, &["reset", "-q", "--soft", &run.base]);
    git(&squashed.tree, &["commit", "-q", "-m", "both"]);
    // The same change by hand, and one that only differs in white space.
    let redone = run.agent("redone");
    let twin = commit(
        &redone.tree,
        "d.txt",
        "a line
",
    );
    git(&redone.tree, &["reset", "-q", "--hard", &run.base]);
    let spaced = commit(
        &redone.tree,
        "e.txt",
        "  a line
",
    );
    git(&redone.tree, &["reset", "-q", "--hard", &run.base]);
    fs::write(
        redone.tree.join("d.txt"),
        "a line
",
    )
    .unwrap();
    fs::write(
        redone.tree.join("e.txt"),
        "a line
",
    )
    .unwrap();
    for file in ["d.txt", "e.txt"] {
        git(&redone.tree, &["add", file]);
        git(&redone.tree, &["commit", "-q", "-m", "again"]);
    }
    // Two versions of a dropped commit: one of them is listed.
    let dropped = run.agent("dropped");
    commit(&dropped.tree, "f.txt", "unwanted");
    commit(&run.repo, "g.txt", "the person's change");
    git(&dropped.tree, &["rebase", "-q", "main"]);
    let latest = git(&dropped.tree, &["rev-parse", "HEAD"]);
    git(&dropped.tree, &["reset", "-q", "--hard", &run.base]);
    for agent in [&amended, &squashed, &redone, &dropped] {
        run.complete(agent);
    }
    run.end("completed");

    let plan = run.plan();
    let agent = of(&plan, "amended");
    let mut gone = replaced(agent);
    gone.sort_unstable();
    let mut drafts = drafts.to_vec();
    drafts.sort_unstable();
    assert_eq!(gone, drafts);
    let agent = of(&plan, "squashed");
    assert_eq!(commits(agent, "saved"), parts);
    assert!(replaced(agent).is_empty());
    let agent = of(&plan, "redone");
    assert_eq!(replaced(agent), [twin]);
    assert_eq!(commits(agent, "saved"), [spaced]);
    let agent = of(&plan, "dropped");
    assert_eq!(commits(agent, "saved"), [latest]);
    assert_eq!(replaced(agent).len(), 1);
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
    run.finish(&bad, json!({"kind":"failed","reason":"gave up"}));
    run.complete(&good);
    run.end("completed_with_failures");

    let plan = run.plan();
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
    let log = |run: &Run, agent: &Agent| {
        let name = agent.tree.file_name().unwrap();
        run.repo.join(".git/worktrees").join(name).join("logs/HEAD")
    };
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
    // Never kept a log.
    git(&run.repo, &["config", "core.logAllRefUpdates", "false"]);
    let silent = run.agent("silent");
    git(&silent.tree, &["switch", "-q", "-c", "unlogged"]);
    let unlogged = commit(&silent.tree, "d.txt", "without a log");
    for agent in [&expired, &late, &torn, &moved, &left, &silent] {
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
        ("silent", "Git keeps no log"),
    ] {
        let problem = problem(&plan, label);
        assert!(problem.contains(why), "{label}: {problem}");
    }
    assert_eq!(commits(of(&plan, "late"), "join"), [on_own]);
    assert_eq!(commits(of(&plan, "torn"), "saved"), [lost]);
    assert_eq!(commits(of(&plan, "moved"), "join"), [after]);
    assert_eq!(commits(of(&plan, "left"), "join"), [finished]);
    assert_eq!(commits(of(&plan, "silent"), "join"), [unlogged]);
    assert_eq!(plan["notes"], json!([]), "no note may contradict the list");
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
    // A program the inner repository names must not run.
    let marker = run.temp.path().join("a-program-ran");
    let program = format!("touch '{}'", marker.display());
    git(
        &edited.tree.join("lib"),
        &["config", "core.fsmonitor", &program],
    );
    for agent in [&empty, &committed, &edited, &staged, &nested, &linked] {
        run.complete(agent);
    }
    run.end("completed");

    let plan = run.incomplete();
    for (label, changed, untracked, inside) in [
        ("empty", None, None, None),
        ("committed", Some("lib"), None, Some("lib/")),
        ("edited", None, None, Some("lib/")),
        ("staged", Some("lib"), None, Some("lib/")),
        ("nested", None, Some("web/"), Some("web/")),
        ("linked", None, None, Some("app/")),
    ] {
        let folder = &of(&plan, label)["folder"];
        let list = |name: Option<&str>| json!(name.into_iter().collect::<Vec<_>>());
        assert_eq!(folder["changed"], list(changed), "{label}");
        assert_eq!(folder["untracked"], list(untracked), "{label}");
        assert_eq!(folder["not_examined"], list(inside), "{label}");
        let problem = problem(&plan, label);
        match inside {
            Some(inside) => assert!(
                problem.contains(&format!("{inside} is a repository of its own")),
                "{label}: {problem}"
            ),
            None => assert_eq!(problem, "", "{label}"),
        }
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
    // What the commit changed cannot be read here, so nothing proves it was replaced.
    assert_eq!(commits(agent, "saved"), [lost]);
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
