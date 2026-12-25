//! What an approved Hyper run does with the committed work of its assignments when they are done.
use super::*;

/// A harness whose folder is a repository, and an approved plan for it.
struct Hyper {
    h: Harness,
    repo: PathBuf,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "git {args:?}: {error}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}
fn commit(dir: &Path, file: &str, text: &str) {
    fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-q", "-m", &format!("write {file}")]);
}
fn list(value: &Value) -> Vec<Value> {
    value.as_array().cloned().unwrap_or_default()
}
/// The journal's events of the join, in order.
fn join_events(folder: &Path) -> Vec<String> {
    let records = records(folder);
    let steps = records
        .iter()
        .filter(|r| r["event"]["event"] == "work_join");
    steps
        .map(|r| r["event"]["step"]["kind"].as_str().unwrap().to_owned())
        .collect()
}

impl Hyper {
    fn new() -> Self {
        let h = Harness::new("throw new Error('must use the approved plan');");
        let repo = h.root.join("source-repo");
        init_repository(&repo);
        let repo = repo.canonicalize().unwrap();
        Self { h, repo }
    }
    /// The assignment `id` writes `text` to `file` and commits it.
    fn writes(&self, id: &str, file: &str, text: &str) {
        let (file, text) = (file.to_owned(), text.to_owned());
        self.works(id, move |dir| commit(dir, &file, &text));
    }
    fn works(&self, id: &str, work: impl Fn(&Path) + Send + Sync + 'static) {
        self.h.wire.work(&format!("work on {id}\n"), work);
    }
    /// `nodes` are ids, with more words for the prompt behind a `:` and the ids of the nodes they
    /// depend on behind a `<`.
    fn plan(check: Option<&str>, nodes: &[&str]) -> Value {
        let node = |node: &&str| {
            let (id, after) = node.split_once('<').unwrap_or((node, ""));
            let (id, more) = id.split_once(':').unwrap_or((id, ""));
            let after: Vec<&str> = after.split(',').filter(|id| !id.is_empty()).collect();
            json!({"id":id,"title":format!("Title {id}"),"prompt":format!("work on {id}\n{more}"),
                "expected_result":"A commit","depends_on":after,"model":"scripted-model",
                "provider":"scripted","effort":"low","toolsets":["terminal"]})
        };
        let nodes: Vec<Value> = nodes.iter().map(node).collect();
        let mut plan = json!({"name":"joined","description":"Work to join","nodes":nodes});
        if let Some(check) = check {
            plan["check"] = json!(check);
        }
        plan
    }
    fn start(&self, check: Option<&str>, nodes: &[&str]) -> Worker {
        self.start_with(check, nodes, |_| {})
    }
    fn start_with(
        &self,
        check: Option<&str>,
        nodes: &[&str],
        change: impl FnOnce(&mut RunRequest),
    ) -> Worker {
        let mut request = self.h.request();
        request.cwd = self.repo.clone();
        let plan = serde_json::from_value(Self::plan(check, nodes)).unwrap();
        request.approved_plan = Some(Box::new(plan));
        change(&mut request);
        Worker::start(Start::New(request), services(&self.h.wire, true))
    }
    /// Run a plan to its end. Gives the exit code, the run's folder and its outcome.
    fn run(&self, check: Option<&str>, nodes: &[&str]) -> (i32, PathBuf, Value) {
        self.end(self.start(check, nodes))
    }
    fn end(&self, worker: Worker) -> (i32, PathBuf, Value) {
        let folder = run_folder(&worker);
        let (exit, events) = worker.finish();
        assert!(
            folder.join("outcome.json").exists(),
            "{:?} {events:?}",
            exit.problems
        );
        (exit.code, folder.clone(), outcome_file(&folder))
    }
    fn resume(&self, folder: &Path) -> (i32, Value) {
        let target = folder.file_name().unwrap().to_str().unwrap();
        let resume = Start::Resume(self.h.resume(target));
        let worker = Worker::start(resume, services(&self.h.wire, true));
        let (code, _, outcome) = self.end(worker);
        (code, outcome)
    }
    fn file(&self, branch: &Value, file: &str) -> String {
        git(
            &self.repo,
            &["show", &format!("{}:{file}", branch.as_str().unwrap())],
        )
    }
}

#[test]
fn work_that_fits_is_joined_checked_and_put_on_one_branch() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.writes("b", "b.txt", "from b");
    let before = git(&hyper.repo, &["rev-parse", "HEAD"]);
    // It sees the work of both, in a folder of its own.
    let check = "test -f a.txt && test -f b.txt && pwd && echo looked";
    let (code, folder, outcome) = hyper.run(Some(check), &["a", "b"]);
    assert_eq!(
        (code, &outcome["outcome"]),
        (0, &json!("completed")),
        "{outcome}"
    );
    assert!(outcome.get("reason").is_none(), "{outcome}");
    let work = &outcome["joined_work"];
    let run = folder.file_name().unwrap().to_str().unwrap();
    assert_eq!(
        work["branch"],
        format!("talaria/joined/{run}-1"),
        "{outcome}"
    );
    assert_eq!(work["assignments"], json!(["Title a", "Title b"]));
    assert_eq!(work["check"]["command"], check);
    assert_eq!(work["check"]["passed"], true);
    for file in ["a", "b"] {
        assert_eq!(
            hyper.file(&work["branch"], &format!("{file}.txt")),
            format!("from {file}")
        );
    }
    let tip = git(
        &hyper.repo,
        &["rev-parse", work["branch"].as_str().unwrap()],
    );
    assert_eq!(work["commit"], tip);
    let log = fs::read_to_string(folder.join("joins/1/check.log")).unwrap();
    assert!(
        log.contains("/joins/1/checkout") && log.ends_with("looked\n"),
        "{log}"
    );
    assert_eq!(join_events(&folder), ["joining", "checking"]);
    // The person's checkout is as it was, and nothing of the join is left in the way.
    assert_eq!(git(&hyper.repo, &["rev-parse", "HEAD"]), before);
    assert_eq!(git(&hyper.repo, &["status", "--porcelain"]), "");
    assert!(!folder.join("joins/1/checkout").exists());
}

#[test]
fn work_that_does_not_fit_is_set_aside_with_its_branch_and_the_reason() {
    let hyper = Hyper::new();
    hyper.writes("a", "tracked", "from a");
    hyper.writes("b", "tracked", "from b");
    hyper.writes("c", "c.txt", "from c");
    let (code, _, outcome) = hyper.run(Some("test -f c.txt"), &["a", "b", "c"]);
    assert_eq!(code, 5, "{outcome}");
    assert_eq!(outcome["outcome"], "completed_with_failures");
    assert_eq!(
        outcome["reason"],
        "the work of 1 assignment could not be joined"
    );
    // The assignments are done, whatever became of their work.
    assert!(outcome.get("failed_agents").is_none(), "{outcome}");
    assert_eq!(outcome["result"]["b"], "READY");
    let work = &outcome["joined_work"];
    assert_eq!(work["assignments"], json!(["Title a", "Title c"]));
    assert_eq!(work["check"]["passed"], true);
    let aside = &work["set_aside"][0];
    assert_eq!(aside["assignment"], "Title b");
    assert_eq!(
        aside["why"],
        "conflicts in tracked (also changed by Title a)"
    );
    assert_eq!(hyper.file(&aside["branches"][0], "tracked"), "from b");
    assert_eq!(hyper.file(&work["branch"], "tracked"), "from a");
}

#[test]
fn a_check_that_fails_makes_no_branch_and_keeps_the_files_and_the_log() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.writes("b", "b.txt", "from b");
    let (code, folder, outcome) = hyper.run(Some("echo broken; exit 9"), &["a", "b"]);
    assert_eq!(code, 5, "{outcome}");
    assert_eq!(outcome["reason"], "the check failed on the joined work");
    let work = &outcome["joined_work"];
    assert!(work.get("branch").is_none(), "{outcome}");
    assert_eq!(work["check"]["passed"], false);
    assert_eq!(work["check"]["exit"], 9);
    let log = work["check"]["log"].as_str().unwrap();
    assert_eq!(fs::read_to_string(log).unwrap(), "broken\n");
    let files = Path::new(work["folder"].as_str().unwrap());
    assert!(files.join("a.txt").exists() && files.join("b.txt").exists());
    assert_eq!(
        git(&hyper.repo, &["branch", "--list", "talaria/joined/*"]),
        ""
    );
    assert_eq!(
        git(&hyper.repo, &["branch", "--list", "talaria/wf/*"])
            .lines()
            .count(),
        2
    );
    // The run is closed: a resume shows the same again and runs nothing.
    let sent = hyper.h.wire.frames().len();
    assert_eq!(hyper.resume(&folder).0, 5);
    assert_eq!(hyper.h.wire.frames().len(), sent);
    assert!(!folder.join("joins/2").exists());
}

#[test]
fn without_a_check_the_work_is_joined_and_the_run_completes() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.writes("b", "b.txt", "from b");
    let (code, folder, outcome) = hyper.run(None, &["a", "b"]);
    assert_eq!(
        (code, &outcome["outcome"]),
        (0, &json!("completed")),
        "{outcome}"
    );
    let work = &outcome["joined_work"];
    assert!(work.get("check").is_none(), "{outcome}");
    assert_eq!(hyper.file(&work["branch"], "b.txt"), "from b");
    assert_eq!(join_events(&folder), ["joining"]);
}

#[test]
fn a_run_with_nothing_to_join_says_nothing_about_it() {
    // Nobody committed anything, with a check and without; and one branch that nothing tests.
    for (check, commits) in [(Some("false"), false), (None, false), (None, true)] {
        let hyper = Hyper::new();
        if commits {
            hyper.writes("a", "a.txt", "from a");
        }
        let (code, folder, outcome) = hyper.run(check, &["a", "b"]);
        assert_eq!(
            (code, &outcome["outcome"]),
            (0, &json!("completed")),
            "{outcome}"
        );
        assert!(outcome.get("joined_work").is_none(), "{outcome}");
        assert!(!folder.join("joins").exists());
        assert!(join_events(&folder).is_empty());
    }
    // An agent without a worktree needs no repository.
    let h = Harness::new("");
    let mut plan = Hyper::plan(Some("false"), &["a"]);
    plan["nodes"][0]["toolsets"] = json!(["todo"]);
    let mut request = h.request();
    request.approved_plan = Some(Box::new(serde_json::from_value(plan).unwrap()));
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    assert_eq!(worker.finish().0.code, 0);
    assert!(outcome_file(&folder).get("joined_work").is_none());
}

#[test]
fn one_branch_is_checked_too() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    let (code, _, outcome) = hyper.run(Some("test -f a.txt"), &["a", "b<a"]);
    assert_eq!(code, 0, "{outcome}");
    assert_eq!(outcome["joined_work"]["assignments"], json!(["Title a"]));
    assert_eq!(outcome["joined_work"]["check"]["passed"], true);
}

#[test]
fn work_nobody_committed_is_named_and_the_check_that_did_not_run_too() {
    let hyper = Hyper::new();
    hyper.works("a", |dir| fs::write(dir.join("a.txt"), "x").unwrap());
    let (code, _, outcome) = hyper.run(Some("true"), &["a"]);
    assert_eq!(code, 5, "{outcome}");
    assert_eq!(outcome["reason"], "the check did not run");
    let work = &outcome["joined_work"];
    assert_eq!(work["check"]["passed"], Value::Null);
    let left = &work["left_out"][0];
    assert_eq!(left["assignment"], "Title a");
    assert_eq!(left["why"], "saved uncommitted work");
    assert_eq!(hyper.file(&left["branches"][0], "a.txt"), "x");
    // Without a check the run is not worse for it.
    let hyper = Hyper::new();
    hyper.works("a", |dir| fs::write(dir.join("a.txt"), "x").unwrap());
    let (code, _, outcome) = hyper.run(None, &["a"]);
    assert_eq!(code, 0, "{outcome}");
    assert_eq!(
        list(&outcome["joined_work"]["left_out"]).len(),
        1,
        "{outcome}"
    );
}

#[test]
fn a_run_that_failed_or_ran_out_of_budget_joins_what_there_is_and_keeps_its_status() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.writes("b", "b.txt", "from b");
    // It commits and fails, so its commit is saved and not joined.
    hyper.works("f", |dir| commit(dir, "f.txt", "from f"));
    let (code, _, outcome) = hyper.run(
        Some("test ! -e f.txt"),
        &["a", "b", "f:overflow sweepfails", "d<f"],
    );
    assert_eq!(
        (code, &outcome["outcome"]),
        (1, &json!("failed")),
        "{outcome}"
    );
    let work = &outcome["joined_work"];
    assert_eq!(
        work["assignments"],
        json!(["Title a", "Title b"]),
        "{outcome}"
    );
    assert_eq!(work["left_out"][0]["why"], "failed");

    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.writes("b", "b.txt", "from b");
    let worker = hyper.start_with(Some("true"), &["a", "b:hold usage:1000 "], |request| {
        request.budget_tokens = Some(500);
    });
    let (code, _, outcome) = hyper.end(worker);
    assert_eq!(
        (code, &outcome["outcome"]),
        (4, &json!("budget_exhausted")),
        "{outcome}"
    );
    let work = &outcome["joined_work"];
    assert_eq!(work["assignments"], json!(["Title a"]), "{outcome}");
    assert_eq!(work["check"]["passed"], true);
    assert_eq!(work["left_out"][0]["why"], "stopped", "{outcome}");
    assert!(
        outcome["reason"].as_str().unwrap().contains("budget"),
        "{outcome}"
    );
}

/// A check that starts a child, writes both process ids to `pids`, and waits.
fn waiting_check(pids: &Path) -> String {
    let pids = pids.display();
    format!("sleep 300 & echo $$ $! > {pids}.new; mv {pids}.new {pids}; wait")
}
fn alive(pid: &str) -> bool {
    let state = fs::read_to_string(format!("/proc/{pid}/stat"));
    // A zombie has ended, and only waits for its parent.
    state.is_ok_and(|stat| !stat.rsplit(") ").next().unwrap().starts_with('Z'))
}

#[test]
fn a_stop_while_the_check_runs_ends_all_of_it_and_a_resume_runs_it_again() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.writes("b", "b.txt", "from b");
    let (pids, done) = (hyper.h.root.join("pids"), hyper.h.root.join("done"));
    let check = format!(
        "test -e {} || {{ {}; }}",
        done.display(),
        waiting_check(&pids)
    );
    let worker = hyper.start(Some(&check), &["a", "b"]);
    let folder = run_folder(&worker);
    wait_for(|| pids.exists());
    // Nobody may take the run for finished, or for one at rest.
    let summary = talaria_workflow::runner::runs::summarize_run(&folder);
    assert_eq!(summary.status.as_str(), "running");
    let view = |folder: &Path| {
        let dir = RunDir::open(folder).unwrap();
        talaria_workflow::progress::Tail::open(&dir)
            .unwrap()
            .0
            .run
            .clone()
    };
    wait_for(|| view(&folder).at() == "running the check");
    assert_eq!(view(&folder).state, RunState::Running);
    // Whoever changes the run's inputs now does not change what was approved.
    let manifest = folder.join("manifest.json");
    let mut inputs: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let forged = hyper.h.root.join("forged");
    inputs["args"]["hivecode_plan"]["check"] = json!(format!("touch {}", forged.display()));
    fs::write(&manifest, inputs.to_string()).unwrap();

    let target = folder.file_name().unwrap().to_str().unwrap();
    let stop = request_stop(&hyper.h.runs, target, budget(Duration::from_secs(10)));
    assert_eq!(stop, StopExit::Stopped);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 3, "{:?}", exit.problems);
    let started = fs::read_to_string(&pids).unwrap();
    assert!(started.split_whitespace().count() == 2, "{started}");
    assert!(!started.split_whitespace().any(alive), "{started}");
    let outcome = outcome_file(&folder);
    assert_eq!(
        (&outcome["outcome"], &outcome["reason"]),
        (&json!("aborted"), &json!("stopped"))
    );
    assert!(outcome.get("joined_work").is_none(), "{outcome}");

    let sessions = sessions(&hyper.h);
    fs::write(&done, "").unwrap();
    let (code, outcome) = hyper.resume(&folder);
    assert_eq!(code, 0, "{outcome}");
    assert_eq!(outcome["joined_work"]["check"]["command"], check.as_str());
    assert!(
        outcome["joined_work"]["branch"]
            .as_str()
            .unwrap()
            .ends_with("-1")
    );
    assert!(!forged.exists());
    assert_eq!(super::sessions(&hyper.h), sessions, "no agent runs again");
    assert_eq!(view(&folder).at(), "completed");
}

/// Set the run back to where a kill would have left it: without its end, and with the first
/// `lines` lines of its join, or without the join for `None`.
fn killed(folder: &Path, journal: &str, join: &str, lines: Option<usize>) {
    fs::remove_file(folder.join("outcome.json")).unwrap();
    let closed = journal
        .lines()
        .position(|line| line.contains("\"run_finished\""))
        .unwrap();
    let kept: String = journal.split_inclusive('\n').take(closed).collect();
    fs::write(folder.join("journal.jsonl"), kept).unwrap();
    match lines {
        Some(lines) => {
            let kept: String = join.split_inclusive('\n').take(lines).collect();
            fs::write(folder.join("joins/1/join.jsonl"), kept).unwrap();
        }
        None => fs::remove_dir_all(folder.join("joins")).unwrap(),
    }
}

#[test]
fn a_run_killed_at_any_point_of_its_end_comes_to_the_same_end() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.writes("b", "b.txt", "from b");
    let count = hyper.h.root.join("count");
    let check = format!("echo ran >> {}", count.display());
    let (code, folder, unbroken) = hyper.run(Some(&check), &["a", "b"]);
    assert_eq!(code, 0, "{unbroken}");
    let runs = || fs::read_to_string(&count).unwrap().lines().count();
    let sessions = sessions(&hyper.h);
    let branch = unbroken["joined_work"]["branch"]
        .as_str()
        .unwrap()
        .to_owned();
    let journal = fs::read_to_string(folder.join("journal.jsonl")).unwrap();
    let join = fs::read_to_string(folder.join("joins/1/join.jsonl")).unwrap();
    let all = join.lines().count();
    let checked = 1 + join
        .lines()
        .position(|line| line.contains("check_finished"))
        .unwrap();
    assert_eq!(all, checked + 1, "{join}");
    for (lines, has_branch) in [(None, false)]
        .into_iter()
        .chain((1..=checked).map(|lines| (Some(lines), false)))
        .chain([(Some(checked), true), (Some(all), true)])
    {
        let ran = runs();
        killed(&folder, &journal, &join, lines);
        if !has_branch {
            git(&hyper.repo, &["branch", "-q", "-D", &branch]);
        }
        let (code, outcome) = hyper.resume(&folder);
        assert_eq!(code, 0, "{lines:?} {outcome}");
        let (mut now, mut then) = (
            outcome["joined_work"].clone(),
            unbroken["joined_work"].clone(),
        );
        if lines.is_none() {
            // A join that starts anew has new merge commits, with the same content.
            let tree = |work: &Value| {
                let commit = work["commit"].as_str().unwrap();
                git(&hyper.repo, &["rev-parse", &format!("{commit}^{{tree}}")])
            };
            assert_eq!(tree(&now), tree(&then));
            now["commit"] = Value::Null;
            then["commit"] = Value::Null;
        } else {
            assert_eq!(
                git(&hyper.repo, &["rev-parse", &branch]),
                now["commit"].as_str().unwrap()
            );
        }
        assert_eq!(now, then, "{lines:?}");
        let again = usize::from(lines.is_none_or(|lines| lines < checked));
        assert_eq!(runs(), ran + again, "{lines:?}");
        assert!(!folder.join("joins/2").exists(), "{lines:?}");
    }
    assert_eq!(super::sessions(&hyper.h), sessions, "no agent runs again");
}

#[test]
fn a_failed_check_of_a_run_that_was_not_closed_runs_once_more() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    let (code, folder, _) = hyper.run(Some("exit 9"), &["a"]);
    assert_eq!(code, 5);
    let journal = fs::read_to_string(folder.join("journal.jsonl")).unwrap();
    let join = fs::read_to_string(folder.join("joins/1/join.jsonl")).unwrap();
    killed(&folder, &journal, &join, Some(join.lines().count()));
    let (code, outcome) = hyper.resume(&folder);
    assert_eq!(code, 5, "{outcome}");
    let log = outcome["joined_work"]["check"]["log"].as_str().unwrap();
    assert!(log.ends_with("joins/2/check.log"), "{log}");
}

#[test]
fn a_checkout_that_moved_during_the_run_gives_the_newest_start() {
    let hyper = Hyper::new();
    let repo = hyper.repo.clone();
    hyper.works("a", move |dir| {
        commit(dir, "a.txt", "from a");
        commit(&repo, "mine.txt", "from the person");
    });
    hyper.writes("b", "b.txt", "from b");
    // The second assignment starts when the first is done, so from the person's commit.
    let (code, _, outcome) = hyper.run(Some("test -f mine.txt"), &["a", "b<a"]);
    assert_eq!(code, 0, "{outcome}");
    let work = &outcome["joined_work"];
    assert_eq!(work["assignments"], json!(["Title a", "Title b"]));
    assert_eq!(hyper.file(&work["branch"], "a.txt"), "from a");
    assert!(work.get("notes").is_none(), "{outcome}");
}

#[test]
fn starts_that_no_commit_holds_are_not_joined_and_the_run_says_what_to_do() {
    let hyper = Hyper::new();
    let repo = hyper.repo.clone();
    hyper.works("a", move |dir| {
        commit(dir, "a.txt", "from a");
        // The person rewrites the commit the first assignment started from.
        git(
            &repo,
            &["commit", "-q", "--amend", "-m", "another first commit"],
        );
    });
    hyper.writes("b", "b.txt", "from b");
    let (code, folder, outcome) = hyper.run(Some("test -f 'a.txt'"), &["a", "b<a"]);
    assert_eq!(
        (code, &outcome["reason"]),
        (5, &json!("the work was not joined")),
        "{outcome}"
    );
    assert_eq!(outcome["result"], json!({"a":"READY","b":"READY"}));
    let work = &outcome["joined_work"];
    assert!(
        work["problem"]
            .as_str()
            .unwrap()
            .contains("--base <commit>"),
        "{outcome}"
    );
    let run = folder.file_name().unwrap().to_str().unwrap();
    let runs = hyper.h.runs.canonicalize().unwrap();
    let later = format!(
        r"talaria workflow join {run} --runs-dir {} --check 'test -f '\''a.txt'\'''",
        runs.display()
    );
    assert_eq!(work["join_later"], later);
    assert!(!folder.join("joins").exists());
}

#[test]
fn a_join_that_cannot_be_done_still_closes_the_run() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    let runs = hyper.h.runs.clone();
    // Something stands where the join keeps its records, as on a disk that takes no more folders.
    hyper.works("b", move |dir| {
        commit(dir, "b.txt", "from b");
        let run = fs::read_dir(&runs).unwrap().next().unwrap().unwrap().path();
        fs::write(run.join("joins"), "").unwrap();
    });
    let (code, folder, outcome) = hyper.run(None, &["a", "b"]);
    assert_eq!(
        (code, &outcome["reason"]),
        (5, &json!("the work was not joined")),
        "{outcome}"
    );
    let work = &outcome["joined_work"];
    assert!(
        work["problem"].as_str().unwrap().contains("/joins"),
        "{outcome}"
    );
    let later = work["join_later"].as_str().unwrap();
    assert!(
        later.contains(" --base ") && later.ends_with(" --no-check"),
        "{later}"
    );
    assert!(records(&folder).iter().any(|r| r["t"] == "run_finished"));

    // A repository that is gone: what the agents did is not lost from the result.
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    let repo = hyper.repo.clone();
    hyper.works("b", move |_| {
        fs::rename(repo.join(".git"), repo.join("gone")).unwrap()
    });
    let (code, _, outcome) = hyper.run(None, &["a", "b"]);
    assert_eq!(
        (code, &outcome["reason"]),
        (5, &json!("the work was not joined")),
        "{outcome}"
    );
    assert_eq!(outcome["result"], json!({"a":"READY","b":"READY"}));
}

#[test]
fn a_run_without_an_approved_plan_never_runs_a_check() {
    let h = Harness::new("");
    let ran = h.root.join("ran");
    let source = format!(
        "export const meta = {{name:'fixture',description:'x',check:'touch {}'}};\nreturn await agent('one', {{label:'one', tier:'first'}});\n",
        ran.display()
    );
    fs::write(&h.source, source).unwrap();
    let worker = Worker::start(Start::New(h.request()), services(&h.wire, true));
    let folder = run_folder(&worker);
    assert_eq!(worker.finish().0.code, 0);
    assert!(!ran.exists());
    assert!(!folder.join("joins").exists());
    let started = records(&folder);
    let started = started
        .iter()
        .find(|r| r["event"]["event"] == "started")
        .unwrap();
    assert!(started["event"]["meta"].get("check").is_none(), "{started}");
    let warnings = started["event"]["warnings"].to_string();
    assert!(
        warnings.contains("unknown meta key `check` ignored"),
        "{warnings}"
    );
}

#[test]
fn the_check_is_one_visible_line_and_part_of_the_approved_script() {
    use talaria_workflow::hivecode_plan::{HivecodePlan, revision};
    let plan = |check: Option<&str>| -> HivecodePlan {
        serde_json::from_value(Hyper::plan(check, &["a"])).unwrap()
    };
    for check in [
        "",
        " ",
        "a\nb",
        "a\rb",
        "a\u{0}b",
        "a\u{1b}[2Jb",
        "a\u{2028}b",
        " a",
        "a ",
    ] {
        let error = plan(Some(check)).validate().unwrap_err();
        assert!(
            error.contains("the check must be one line"),
            "{check:?}: {error}"
        );
    }
    let (none, one, other) = (plan(None), plan(Some("true")), plan(Some("false")));
    assert_ne!(one.script().unwrap(), other.script().unwrap());
    // A plan without a check, as older versions write it, has the script it always had.
    assert!(serde_json::to_value(&none).unwrap().get("check").is_none());
    let script = approved_hivecode_plan().script().unwrap();
    assert_eq!(revision(script.as_bytes()), OLD_SCRIPT);
    assert!(!script.contains("check"));
}
/// The script of `approved_hivecode_plan` before plans had a check.
const OLD_SCRIPT: &str = "6b3be52a194b3fa0895fc7a2501311acb341dff7de227a50456e5223ea31451c";
