//! `talaria workflow join`, run as a process on run folders and repositories made by hand.

use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use talaria_workflow::worktree::GitWorktrees;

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
            .arg(root.join("runs"))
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
    /// The plan as text, from a command that succeeded and said nothing on standard error.
    fn text(&self) -> String {
        let output = self.join_run(RUN, &[]);
        assert_eq!(output.status.code(), Some(0), "{}", err(&output));
        assert_eq!(err(&output), "");
        out(&output)
    }
    fn plan(&self) -> Value {
        let output = self.join_run(RUN, &["--json"]);
        assert_eq!(output.status.code(), Some(0), "{}", err(&output));
        assert_eq!(err(&output), "");
        serde_json::from_str(&out(&output)).unwrap()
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
    let replaced = commit(&amended.tree, "f.txt", "first try");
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
    assert_eq!(plan["commits"], json!({"to_join": 7, "saved": 2}));
    let agent = of(&plan, "switched");
    assert_eq!(commits(agent, "join"), [on_recorded, on_own]);
    assert_eq!(agent["sources"][0]["branch"], switched.branch);
    assert_eq!(agent["sources"][1]["branch"], "own-branch");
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
            "agent looked ended with branch older checked out; 1 commit there was not made in its folder, so this plan leaves it out"
        ])
    );
    let agent = of(&plan, "amended");
    assert_eq!(commits(agent, "join"), [kept]);
    assert_eq!(agent["replaced"][0]["id"], replaced);
    assert_eq!(agent["replaced"].as_array().unwrap().len(), 1);
    let agent = of(&plan, "renamed");
    assert_eq!(commits(agent, "join"), [under_a_new_name]);
    assert_eq!(agent["sources"][0]["branch"], "better-name");
    let agent = of(&plan, "rebased");
    assert_eq!(commits(agent, "join"), [rewritten]);
    let replaced: Vec<_> = agent["replaced"].as_array().unwrap().iter().collect();
    assert_eq!(replaced.len(), 2);
    assert!(replaced.iter().any(|commit| commit["id"] == first));
    assert!(replaced.iter().any(|commit| commit["id"] == second));
    let agent = of(&plan, "deleted");
    assert_eq!(commits(agent, "saved"), [dropped]);
    assert_eq!(agent["sources"][0]["saved_because"], "on_no_branch");

    let text = run.text();
    for line in [
        "  detached (on no branch): ",
        "  returned (left on no branch): ",
        "No commits of their own to join: looked\n",
        "3 commits that agents amended, rebased or dropped are left out; --json lists them.\n",
        "  8 hold nothing uncommitted\n",
        "  agent looked ended with branch older checked out; ",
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
    git(&cut.tree, &["switch", "-q", "-c", &snapshot]);
    let rest = commit(&cut.tree, "rest.txt", "Save uncommitted work");
    git(&cut.tree, &["switch", "-q", &cut.branch]);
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
fn a_deleted_agent_folder_still_gives_its_commits() {
    let mut run = Run::new();
    // Its branch is all that is left: Git was told that the folder is gone.
    let pruned = run.agent("pruned");
    let on_branch = commit(&pruned.tree, "a.txt", "on the run's branch");
    fs::remove_dir_all(&pruned.tree).unwrap();
    git(&run.repo, &["worktree", "prune"]);
    // Git still remembers what this folder had checked out, which was no branch.
    let detached = run.agent("detached");
    git(&detached.tree, &["switch", "-q", "--detach"]);
    let on_none = commit(&detached.tree, "b.txt", "on no branch");
    fs::remove_dir_all(&detached.tree).unwrap();
    run.complete(&pruned);
    run.complete(&detached);
    run.end("completed");

    let plan = run.plan();
    assert_eq!(plan["commits"], json!({"to_join": 2, "saved": 0}));
    assert_eq!(plan["complete"], true);
    for (label, commit) in [("pruned", on_branch), ("detached", on_none)] {
        let agent = of(&plan, label);
        assert_eq!(commits(agent, "join"), [commit], "{label}");
        assert_eq!(agent["folder"]["exists"], false, "{label}");
        assert_eq!(agent["problem"], Value::Null, "{label}");
    }
    let text = run.text();
    assert!(text.contains("  2 deleted: pruned, detached\n"), "{text}");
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
    // On a new branch without a commit.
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
        ("vanished", "is gone"),
        ("unborn", "it is on a branch without a commit"),
    ] {
        let problem = of(&plan, label)["problem"].to_string();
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
    assert_eq!(agent["sources"][0]["counted_elsewhere"], 1);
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
        text.contains("No commits of their own to join: early\n"),
        "{text}"
    );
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
    fs::write(record(&damaged), "{").unwrap();
    for agent in [&known, &unrecorded, &damaged] {
        run.complete(agent);
    }
    run.end("completed");

    let output = run.join_run(RUN, &["--json"]);
    assert_eq!(output.status.code(), Some(1), "{}", err(&output));
    let plan: Value = serde_json::from_str(&out(&output)).unwrap();
    assert_eq!(plan["complete"], false);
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
}
