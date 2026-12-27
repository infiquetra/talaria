//! `talaria workflow join --check`: joining a finished run into one checked branch, run as a
//! process on run folders and repositories made by hand.

use crate::{
    support::{Launch, discard_killed_profile, signal},
    workflow_join_cli::{RUN, Run, commit, err, everything, git, out},
};
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    time::{Duration, Instant},
};
use talaria_workflow::worktree::save_agent_worktree;

pub(crate) const LIMIT: Duration = Duration::from_secs(60);

pub(crate) fn branch(number: usize) -> String {
    format!("talaria/joined/{RUN}-{number}")
}
pub(crate) fn short(id: &str) -> &str {
    &id[..12]
}
/// A run whose agents finished, each with one commit that writes its text to its file.
pub(crate) fn finished(agents: &[(&str, &str, &str)]) -> (Run, Vec<String>) {
    finished_from(|_| {}, agents)
}
/// The same, with something done in the repository first.
fn finished_from(first: impl Fn(&Run), agents: &[(&str, &str, &str)]) -> (Run, Vec<String>) {
    let mut run = Run::new();
    first(&run);
    let made: Vec<_> = agents.iter().map(|(name, ..)| run.agent(name)).collect();
    let mut ids = Vec::new();
    for (agent, (name, file, text)) in made.iter().zip(agents) {
        fs::write(agent.tree.join(file), text).unwrap();
        git(&agent.tree, &["add", "--", file]);
        git(
            &agent.tree,
            &["commit", "-q", "-m", &format!("{name} work")],
        );
        ids.push(git(&agent.tree, &["rev-parse", "HEAD"]));
        run.complete(agent);
    }
    run.end("completed");
    (run, ids)
}
pub(crate) fn holds(run: &Run, branch: &str) -> Vec<String> {
    let commits = git(&run.repo, &["rev-list", branch]);
    commits.lines().map(str::to_owned).collect()
}
pub(crate) fn joined_branches(run: &Run) -> String {
    git(
        &run.repo,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads/talaria/joined",
        ],
    )
}
/// Run the command and give what it printed, when it ended with `code`.
pub(crate) fn join(run: &Run, extra: &[&str], code: i32) -> String {
    let output = run.join_run(RUN, &[extra, &["--yes"]].concat());
    let said = format!("{}{}", out(&output), err(&output));
    assert_eq!(output.status.code(), Some(code), "{said}");
    out(&output)
}
pub(crate) fn record(run: &Run, number: usize) -> Vec<Value> {
    let file = run.dir.join(format!("joins/{number}/join.jsonl"));
    let text = fs::read_to_string(file).unwrap_or_default();
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}
pub(crate) fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < LIMIT, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}
pub(crate) fn kill(mut child: Child) {
    child.kill().unwrap();
    child.wait().unwrap();
    discard_killed_profile(child.id());
}

#[test]
fn a_run_becomes_one_checked_branch() {
    let (run, ids) = finished(&[
        ("parser", "parser.rs", "parser\n"),
        ("tests", "tests.rs", "tests\n"),
        ("docs", "docs.md", "docs\n"),
    ]);
    let refs = || {
        let refs = git(&run.repo, &["for-each-ref"]);
        let refs = refs.lines().filter(|line| !line.contains("/joined/"));
        refs.map(str::to_owned).collect::<Vec<_>>()
    };
    let (before, files) = (refs(), everything(&run));
    let text = join(&run, &["--check", "cat parser.rs tests.rs docs.md"], 0);
    let tip = git(&run.repo, &["rev-parse", &branch(1)]);
    assert_eq!(
        text,
        format!(
            "Joined the work of 3 agents. The check passed.
Branch {} is at {}. It is not pushed and not merged.
Commits: 3 landed, 0 set aside, 0 left out, 0 saved.
",
            branch(1),
            short(&tip)
        )
    );
    let held = holds(&run, &branch(1));
    assert!(ids.iter().all(|id| held.contains(id)));
    assert_eq!(refs(), before);
    // The checkout, the index, HEAD and the agents' folders are as they were.
    let after = everything(&run);
    for (path, (bytes, _)) in &files {
        if path.starts_with(run.repo.join(".git")) && !path.ends_with(".git/index") {
            continue;
        }
        if path.is_file() {
            assert!(after[path].0 == *bytes, "{} changed", path.display());
        }
    }
    assert_eq!(git(&run.repo, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert_eq!(git(&run.repo, &["status", "--porcelain"]), "");
    assert!(!run.dir.join("joins/1/checkout").exists());

    // Asked again, it names the branch it made and runs nothing.
    let lines = record(&run, 1).len();
    let again = run.join_run(RUN, &["--check", "cat parser.rs tests.rs docs.md"]);
    assert_eq!((out(&again), again.status.code()), (text, Some(0)));
    assert_eq!(
        (record(&run, 1).len(), joined_branches(&run)),
        (lines, branch(1))
    );
    // The plan of the run is what it was.
    assert_eq!(run.join_run(RUN, &[]).status.code(), Some(0));
}

#[test]
fn a_conflict_is_named_with_its_rival_and_exits_five() {
    let (run, ids) = finished(&[
        ("intro", "README.md", "intro\n"),
        ("tidy", "README.md", "tidy\n"),
        ("docs", "docs.md", "docs\n"),
    ]);
    let text = join(&run, &["--no-check"], 5);
    assert!(
        text.starts_with("Joined the work of 2 of 3 agents. No check was asked for.\n"),
        "{text}"
    );
    assert!(
        text.contains("Commits: 2 landed, 1 set aside, 0 left out, 0 saved.\n"),
        "{text}"
    );
    let tidy = git(
        &run.repo,
        &[
            "for-each-ref",
            "--points-at",
            &ids[1],
            "--format=%(refname:short)",
        ],
    );
    assert!(
        text.contains(&format!(
            "\nSet aside:\n  tidy: conflicts in README.md (also changed by intro)\n    {} on {tidy}\n",
            short(&ids[1])
        )),
        "{text}"
    );
    let held = holds(&run, &branch(1));
    assert!(held.contains(&ids[0]) && !held.contains(&ids[1]) && held.contains(&ids[2]));
}

/// Two agents add a line at the same place of a program. The check says whether both can stay.
#[test]
fn text_of_two_agents_at_one_place_of_a_program_needs_a_check_that_passes() {
    let agents = [("one", "code.py", "one\n"), ("two", "code.py", "two\n")];
    let start = |run: &Run| {
        fs::write(run.repo.join("code.py"), "").unwrap();
        git(&run.repo, &["add", "code.py"]);
        git(&run.repo, &["commit", "-q", "-m", "a program"]);
    };
    let program = |run: &Run| git(&run.repo, &["show", &format!("{}:code.py", branch(1))]);
    let (run, _) = finished_from(start, &agents);
    let text = join(&run, &["--check", "test -s code.py"], 0);
    let there = "In code.py, two added text where other work had added some too. All of it is there, in the order it was joined, and the check passed with it.\n";
    assert!(text.contains(there), "{text}");
    assert_eq!(program(&run), "one\ntwo");

    let (run, _) = finished_from(start, &agents);
    let output = run.join_run(RUN, &["--check", "! grep two code.py", "--yes"]);
    let (text, said) = (out(&output), err(&output));
    assert_eq!(output.status.code(), Some(5), "{text}{said}");
    let first = said.find("The check runs. What it prints").unwrap();
    let again = "The check failed. It runs again without the text of several agents at the same place of a program. What it prints";
    assert!(first < said.find(again).unwrap(), "{said}");
    assert!(
        text.contains("\n  two: conflicts in code.py (also changed by one)\n"),
        "{text}"
    );
    let gone = "The check failed while code.py had the text of several agents at the same place. So that counts as a conflict, and the check ran again without it.\n";
    assert!(text.contains(gone), "{text}");
    assert_eq!(program(&run), "one");

    let (run, _) = finished_from(start, &agents);
    join(&run, &["--no-check"], 5);
    assert_eq!(program(&run), "one");
}

#[test]
fn a_failed_check_makes_no_branch_and_exits_one() {
    let (run, _) = finished(&[("parser", "parser.rs", "parser\n")]);
    let marker = run.temp.path().join("fixed");
    let check = format!("echo looking; test -e '{}'", marker.display());
    let text = join(&run, &["--check", &check], 1);
    let (log, folder) = (
        run.dir.join("joins/1/check.log"),
        run.dir.join("joins/1/checkout"),
    );
    assert!(
        text.starts_with("The check failed with exit code 1, so no branch was made.\n"),
        "{text}"
    );
    assert!(
        text.contains(&format!("Log: {}\n", log.display())),
        "{text}"
    );
    assert_eq!(fs::read_to_string(log).unwrap(), "looking\n");
    // The command it names removes the folder.
    let remove = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("Remove them with: "));
    let remove = remove.unwrap().to_owned();
    assert!(folder.join("parser.rs").exists());
    let status = std::process::Command::new("sh")
        .args(["-c", &remove])
        .status();
    assert!(status.unwrap().success(), "{remove}");
    assert!(!folder.exists());
    assert_eq!(joined_branches(&run), "");
    assert!(
        text.contains("Commits in the joined files: 1 landed, 0 set aside, 0 left out, 0 saved.\n"),
        "{text}"
    );
    // Asked again, the check runs again, in a join of its own.
    fs::write(&marker, "").unwrap();
    join(&run, &["--check", &check], 0);
    assert_eq!(joined_branches(&run), branch(2));
}

#[test]
fn nothing_runs_without_a_yes() {
    let (run, _) = finished(&[("parser", "parser.rs", "parser\n")]);
    let marker = run.temp.path().join("ran");
    let check = format!("touch '{}'", marker.display());
    let files = everything(&run);
    let refused = run.join_run(RUN, &["--check", &check]);
    assert_eq!(
        (refused.status.code(), out(&refused).as_str()),
        (Some(2), "")
    );
    let said = err(&refused);
    assert!(said.contains("--yes"), "{said}");
    let home = run.temp.path().join("home");
    let runs = run.dir.parent().unwrap().to_str().unwrap();
    let args = [
        "workflow",
        "join",
        RUN,
        "--runs-dir",
        runs,
        "--check",
        &check,
    ];
    let answer = |keys: &str| {
        let mut terminal = Launch::new(&home).args(&args).size(40, 200).spawn();
        assert!(
            terminal.wait_for_text("Start? [y/N]", LIMIT),
            "{}",
            terminal.screen_text()
        );
        assert!(!marker.exists());
        terminal.type_keys(keys);
        terminal.finish(LIMIT)
    };
    for keys in ["\n", "n\n", "yellow\n"] {
        let screen = answer(keys);
        assert_eq!(screen.exit_code, Some(2), "{}", screen.text);
        for part in [
            "1 commit from 1 agent to join",
            "This runs code the agents wrote, as you, on this computer.",
            &check,
            &branch(1),
        ] {
            assert!(screen.text.contains(part), "{part}: {}", screen.text);
        }
    }
    let after = everything(&run);
    assert_eq!(
        files.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    assert!(files.iter().all(|(path, before)| after[path] == *before));
    assert_eq!(joined_branches(&run), "");
    let screen = answer("y\n");
    assert_eq!(screen.exit_code, Some(0), "{}", screen.text);
    assert!(
        screen.text.contains("Joined the work of 1 agent."),
        "{}",
        screen.text
    );
    assert!(marker.exists());
}

#[test]
fn every_commit_has_a_place_in_the_end() {
    let mut run = Run::new();
    let good = run.agent("good");
    let shared = commit(&good.tree, "good.txt", "good work");
    // Built on the first one's commit, which is then on two branches.
    let more = run.agent("more");
    git(&more.tree, &["merge", "-q", "--ff-only", &good.branch]);
    let extra = commit(&more.tree, "more.txt", "more work");
    let failed = run.agent("failed");
    let half = commit(&failed.tree, "half.txt", "half the work");
    let extras = run.agent("extras");
    let left = commit(&extras.tree, "left.txt", "to leave out");
    // Uncommitted work of an agent that finished, and of one that did not.
    let mut saved = Vec::new();
    for (agent, file) in [(&good, "good-draft.txt"), (&failed, "failed-draft.txt")] {
        fs::write(agent.tree.join(file), "draft\n").unwrap();
        let name = format!("{}-saved", agent.branch);
        save_agent_worktree(&run.dir, &agent.tree, &name, "Save uncommitted work").unwrap();
        saved.push(git(&run.repo, &["rev-parse", &name]));
    }
    run.complete(&good);
    run.complete(&more);
    run.fail(&failed);
    run.complete(&extras);
    run.end("completed_with_failures");
    let has = |number: usize, ids: &[&String]| {
        let held = holds(&run, &branch(number));
        ids.iter().map(|id| held.contains(id)).collect::<Vec<_>>()
    };

    // What the run saved is not joined by itself, which is no failure of the join.
    let text = join(&run, &["--check", "true"], 0);
    assert!(
        text.contains("Commits: 3 landed, 0 set aside, 0 left out, 3 saved.\n"),
        "{text}"
    );
    for (name, id) in [
        ("failed (failed)", &half),
        ("good (saved uncommitted work)", &saved[0]),
        ("failed (saved uncommitted work)", &saved[1]),
    ] {
        let line = format!("  {name}: {} on talaria/wf/{RUN}/", short(id));
        assert!(text.contains(&line), "{line}: {text}");
    }
    let all = [&shared, &extra, &left, &half, &saved[0], &saved[1]];
    assert_eq!(has(1, &all), [true, true, true, false, false, false]);

    // Taken in by name, with what was saved of it. The other one is left out.
    let args = ["--check", "true", "--include", "failed", "--skip", "extras"];
    let text = join(&run, &args, 5);
    assert!(
        text.contains("Commits: 4 landed, 0 set aside, 1 left out, 1 saved.\n"),
        "{text}"
    );
    assert!(
        text.contains(&format!("\nLeft out:\n  extras: {} on ", short(&left))),
        "{text}"
    );
    assert_eq!(has(2, &all), [true, true, false, true, false, true]);

    // Leaving out an agent that another one built on does not keep its work out, and says so.
    let text = join(&run, &["--no-check", "--skip", "good"], 5);
    assert!(
        text.contains("Work of good came in all the same, because other work is built on it."),
        "{text}"
    );
    assert_eq!(has(3, &all), [true, true, true, false, false, false]);

    for (args, part) in [
        (
            &["--include", "nobody"][..],
            "no agent of this run is called nobody",
        ),
        (&["--include", "extras"], "nothing of extras is saved"),
        (&["--include", "failed", "--skip", "failed"], "both"),
    ] {
        let refused = run.join_run(RUN, &[args, &["--no-check", "--yes"]].concat());
        assert_eq!(refused.status.code(), Some(2));
        assert!(err(&refused).contains(part), "{part}: {}", err(&refused));
    }
    assert!(!run.dir.join("joins/4").exists());
}

#[test]
fn an_incomplete_plan_is_only_joined_when_that_is_asked_for() {
    let (run, ids) = finished(&[("parser", "parser.rs", "parser\n")]);
    // A branch of the run that no record tells of: its work is in no list.
    git(
        &run.repo,
        &["branch", &format!("talaria/wf/{RUN}/lost"), &ids[0]],
    );
    let lost = format!("talaria/wf/{RUN}/lost");
    let folder = run.temp.path().join("elsewhere");
    git(
        &run.repo,
        &["worktree", "add", "-q", folder.to_str().unwrap(), &lost],
    );
    commit(&folder, "lost.txt", "lost work");
    let refused = run.join_run(RUN, &["--no-check", "--yes"]);
    assert_eq!(refused.status.code(), Some(2));
    let said = err(&refused);
    for part in ["is incomplete", &lost, "--accept-incomplete"] {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert_eq!(joined_branches(&run), "");
    // Never a full success: something can be missing.
    let text = join(&run, &["--no-check", "--accept-incomplete"], 5);
    assert!(text.contains("The plan was incomplete"), "{text}");
    assert!(holds(&run, &branch(1)).contains(&ids[0]));
}

#[test]
fn agents_with_different_starts_need_a_base() {
    let mut run = Run::new();
    let old = run.agent("old");
    let first = commit(&old.tree, "old.txt", "old work");
    let newer = commit(&run.repo, "main.txt", "the person goes on");
    let new = run.agent("new");
    let second = commit(&new.tree, "new.txt", "new work");
    run.complete(&old);
    run.complete(&new);
    run.end("completed");
    let refused = run.join_run(RUN, &["--no-check", "--yes"]);
    assert_eq!(refused.status.code(), Some(2));
    let said = err(&refused);
    for part in ["--base", short(&run.base), short(&newer)] {
        assert!(said.contains(part), "{part}: {said}");
    }
    let refused = run.join_run(RUN, &["--no-check", "--yes", "--base", "no-such-thing"]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(err(&refused).contains("no-such-thing"));
    join(&run, &["--no-check", "--base", "main"], 0);
    let held = holds(&run, &branch(1));
    assert!([&first, &second, &newer].iter().all(|id| held.contains(id)));
}

#[test]
fn inherited_git_variables_reach_neither_the_merges_nor_the_check() {
    let (mut run, _) = finished(&[
        ("intro", "README.md", "intro\n"),
        ("tidy", "README.md", "tidy\n"),
    ]);
    run.env.extend([
        ("GIT_DIR", "/nowhere"),
        ("GIT_INDEX_FILE", "/nowhere/index"),
        ("GIT_AUTHOR_NAME", "Somebody Else"),
        // Git refuses to create a branch, and reads the names of files in another way, with these.
        ("GIT_QUARANTINE_PATH", "/nowhere"),
        ("GIT_LITERAL_PATHSPECS", "1"),
        ("KEPT", "yes"),
    ]);
    let text = join(&run, &["--check", "env; git rev-parse --show-toplevel"], 5);
    assert!(text.contains("(also changed by intro)"), "{text}");
    let log = fs::read_to_string(run.dir.join("joins/1/check.log")).unwrap();
    assert!(!log.contains("GIT_"), "{log}");
    assert!(log.contains("KEPT=yes\n"), "{log}");
    assert!(log.contains("joins/1/checkout\n"), "{log}");
}

/// Many people have another name and other addresses for the folder that the work of a company is
/// in. The check runs in a folder of Talaria.
#[test]
fn what_the_person_set_for_the_place_of_the_project_holds_in_the_check() {
    let (run, _) = finished(&[("parser", "parser.rs", "parser\n")]);
    let home = run.temp.path().canonicalize().unwrap().join("home");
    let config = format!(
        "[user]\n\tname = Private\n\temail = me@private.invalid\n\
         [filter \"loud\"]\n\tsmudge = tr a-z A-Z\n\tclean = tr A-Z a-z\n\
         [includeIf \"gitdir:{}/\"]\n\tpath = work\n[init]\n\tdefaultBranch = last\n",
        run.repo.display()
    );
    let work = r#"[user]
	name = Work
	email = "me #\tor \"I\" \\ @work.invalid"
[include]
	path = more
[alias]
	greet = !echo hello from work
[url "https://a \"quoted\" \\ mirror.invalid/A.b/"]
	insteadOf = work:
[pull]
	rebase
[core]
	hooksPath = /hooks/of/work
	worktree = /nowhere
[init]
	defaultBranch = first
[filter "loud"]
	required
"#;
    let more = "[alias]\n\tgreet = !false\n\tmore = !echo more\n";
    for (file, text) in [(".gitconfig", &*config), ("work", work), ("more", more)] {
        fs::write(home.join(file), text).unwrap();
    }
    git(&run.repo, &["config", "user.name", "Project"]);
    fs::create_dir_all(run.repo.join(".git/info")).unwrap();
    let attributes = run.repo.join(".git/info/attributes");
    fs::write(attributes, "parser.rs filter=loud\n").unwrap();
    let check = r#"cat parser.rs; git config user.name; git config user.email; git greet; git more
        git ls-remote --get-url work:one
        git config --type=bool pull.rebase; git config core.hooksPath || echo no hooks
        git config init.defaultBranch; git rev-parse --show-toplevel"#;
    join(&run, &["--check", check], 0);
    let folder = run.dir.join("joins/1");
    let log = fs::read_to_string(folder.join("check.log")).unwrap();
    let told: Vec<&str> = log.lines().collect();
    let folder = folder.join("checkout").display().to_string();
    let expected = [
        "PARSER",
        "Project",
        "me #\tor \"I\" \\ @work.invalid",
        "hello from work",
        "more",
        "https://a \"quoted\" \\ mirror.invalid/A.b/one",
        "true",
        "no hooks",
        "last",
        &folder,
    ];
    assert_eq!(told, expected, "{log}");
}

/// A `git` for the command that waits at one step until the file `go` is there. `mark` is part of
/// the arguments of that step. The file `held` says that it waits.
pub(crate) struct Waiting {
    pub held: PathBuf,
    pub go: PathBuf,
    pub path: String,
}
impl Waiting {
    pub fn at(run: &Run, mark: &str, before: bool) -> Self {
        let root = run.temp.path().canonicalize().unwrap();
        let (held, go, bin) = (root.join("held"), root.join("go"), root.join("bin"));
        for file in [&held, &go] {
            let _ = fs::remove_file(file);
        }
        fs::create_dir_all(&bin).unwrap();
        let path = std::env::var("PATH").unwrap();
        let real = std::env::split_paths(&path).map(|dir| dir.join("git"));
        let real = real.into_iter().find(|git| git.is_file()).unwrap();
        let wait = format!(
            "touch '{}'; while [ ! -e '{}' ]; do sleep 0.02; done",
            held.display(),
            go.display()
        );
        let real = real.display();
        let step = if before {
            format!("{wait}; exec '{real}' \"$@\"")
        } else {
            format!("'{real}' \"$@\"; code=$?; {wait}; exit $code")
        };
        let script = format!(
            "#!/bin/sh\ncase \" $* \" in *'{mark}'*) {step} ;; esac\nexec '{real}' \"$@\"\n"
        );
        fs::write(bin.join("git"), script).unwrap();
        fs::set_permissions(bin.join("git"), fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            held,
            go,
            path: format!("{}:{path}", bin.display()),
        }
    }
    /// Start the command, let it come to the step and kill it there.
    fn kill_there(&self, run: &Run, check: &str) {
        let mut command = run.command(RUN, &["--check", check, "--yes"]);
        command.env("PATH", &self.path);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let child = command.spawn().unwrap();
        until("the step never came", || self.held.exists());
        kill(child);
    }
}

/// Start again after a kill. As long as the step that was going on is not over, that is refused.
pub(crate) fn go_on(run: &Run, asked: &[&str], go: &Path) -> String {
    let refused = run.join_run(RUN, asked);
    assert_eq!(refused.status.code(), Some(2), "{}", err(&refused));
    assert!(err(&refused).contains("still runs"), "{}", err(&refused));
    fs::write(go, "").unwrap();
    let mut text = String::new();
    until("the join never went on", || {
        let output = run.join_run(RUN, asked);
        text = out(&output);
        output.status.code() != Some(2)
    });
    text
}

#[test]
fn a_killed_join_lands_the_same_commits_once() {
    let work = [
        ("first", "first.txt", "first\n"),
        ("second", "second.txt", "second\n"),
        ("third", "third.txt", "third\n"),
    ];
    let update = format!("update-ref -m talaria: join refs/heads/{}", branch(1));
    for (mark, before) in [
        ("worktree add", true),
        ("worktree add", false),
        ("-m Join second", true),
        ("-m Join second", false),
        (update.as_str(), true),
        (update.as_str(), false),
        ("worktree remove", true),
    ] {
        let (run, ids) = finished(&work);
        let ran = run.temp.path().join("ran");
        let check = format!("echo x >> '{}'", ran.display());
        let waiting = Waiting::at(&run, mark, before);
        waiting.kill_there(&run, &check);
        let lines = record(&run, 1);
        let text = go_on(&run, &["--check", &check, "--yes"], &waiting.go);
        assert!(
            text.contains("Commits: 3 landed, 0 set aside, 0 left out, 0 saved.\n"),
            "{mark}: {text}"
        );
        assert_eq!(record(&run, 1)[..lines.len()], lines, "{mark}");
        assert_eq!(fs::read_to_string(&ran).unwrap(), "x\n", "{mark}");
        assert_eq!(joined_branches(&run), branch(1), "{mark}");
        let range = format!("{}..{}", run.base, branch(1));
        let merges = git(&run.repo, &["rev-list", "--merges", &range]);
        assert_eq!(merges.lines().count(), 3, "{mark}");
        let held = holds(&run, &branch(1));
        assert!(ids.iter().all(|id| held.contains(id)), "{mark}");
        assert!(!run.dir.join("joins/1/checkout").exists(), "{mark}");
        assert!(!run.dir.join("joins/2").exists(), "{mark}");
    }
}

#[test]
fn a_join_killed_during_its_check_runs_only_the_check_again() {
    let (run, _) = finished(&[
        ("first", "first.txt", "first\n"),
        ("second", "second.txt", "second\n"),
    ]);
    let root = run.temp.path().canonicalize().unwrap();
    let ran = root.join("ran");
    // The first one waits. Its patience ends, so that it can say that nobody ended it.
    let check = format!(
        "echo x >> '{0}'; [ $(wc -l < '{0}') -gt 1 ] || {{ sleep 20; echo y >> '{0}'; }}",
        ran.display()
    );
    let mut command = run.command(RUN, &["--check", &check, "--yes"]);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = command.spawn().unwrap();
    until("the check never started", || {
        record(&run, 1)
            .last()
            .is_some_and(|line| line["t"] == "check_started")
            && ran.exists()
    });
    // Another join of the run has to wait, whatever it is asked for.
    let refused = run.join_run(RUN, &["--no-check", "--yes"]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(err(&refused).contains("still running"), "{}", err(&refused));
    kill(child);
    let lines = record(&run, 1);
    // Nobody waits for the old check. It is ended.
    join(&run, &["--check", &check], 0);
    assert_eq!(record(&run, 1)[..lines.len()], lines);
    assert_eq!(fs::read_to_string(&ran).unwrap(), "x\nx\n");
    assert_eq!(joined_branches(&run), branch(1));
}

#[test]
fn a_signal_ends_the_check_and_the_join_can_go_on() {
    let (run, _) = finished(&[("first", "first.txt", "first\n")]);
    let root = run.temp.path().canonicalize().unwrap();
    let (pid, go) = (root.join("pid"), root.join("go"));
    let check = format!(
        "sleep 1000 & echo $! > '{}'; [ -e '{}' ] || wait; kill $!",
        pid.display(),
        go.display()
    );
    for (name, code) in [("-INT", 130), ("-TERM", 143), ("-HUP", 129)] {
        let _ = fs::remove_file(&pid);
        let mut command = run.command(RUN, &["--check", &check, "--yes"]);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = command.spawn().unwrap();
        until("the check never started", || {
            fs::read_to_string(&pid).is_ok_and(|pid| pid.ends_with('\n'))
        });
        signal(child.id(), name);
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(code), "{}", err(&output));
        assert!(err(&output).contains("Stopped"), "{}", err(&output));
        let helper = fs::read_to_string(&pid).unwrap();
        until("the check's helper is left", || {
            let state = std::process::Command::new("ps")
                .args(["-o", "stat=", "-p", helper.trim()])
                .output()
                .unwrap();
            let state = String::from_utf8(state.stdout).unwrap();
            state.trim().is_empty() || state.trim().starts_with('Z')
        });
        assert_eq!(joined_branches(&run), "");
    }
    fs::write(&go, "").unwrap();
    join(&run, &["--check", &check], 0);
    assert_eq!(joined_branches(&run), branch(1));
}

#[test]
fn a_run_with_nothing_to_join_makes_no_branch() {
    let mut run = Run::new();
    let failed = run.agent("failed");
    commit(&failed.tree, "half.txt", "half");
    run.fail(&failed);
    run.end("completed_with_failures");
    let output = run.join_run(RUN, &["--check", "true"]);
    assert_eq!(output.status.code(), Some(1), "{}", err(&output));
    assert!(err(&output).contains("nothing to join"), "{}", err(&output));
    assert!(!run.dir.join("joins").exists());
    // What a run left unfinished is refused as for the plan, and options need a join.
    for args in [
        &["--yes"][..],
        &["--include", "failed"],
        &["--check", ""],
        &["--check", "x", "--no-check"],
    ] {
        assert_eq!(run.join_run(RUN, args).status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn work_that_fits_nowhere_makes_no_branch() {
    let mut run = Run::new();
    let intro = run.agent("intro");
    fs::write(intro.tree.join("README.md"), "intro\n").unwrap();
    git(&intro.tree, &["commit", "-qam", "intro"]);
    fs::write(run.repo.join("README.md"), "mine\n").unwrap();
    git(&run.repo, &["commit", "-qam", "mine"]);
    run.complete(&intro);
    run.end("completed");
    let marker = run.temp.path().join("ran");
    let check = format!("touch '{}'", marker.display());
    let text = join(&run, &["--check", &check, "--base", "main"], 1);
    assert!(
        text.starts_with("No agent's work could be joined, so no branch was made.\n"),
        "{text}"
    );
    assert!(
        text.contains(
            "  intro: conflicts in README.md (also changed by where the branch starts)\n"
        ),
        "{text}"
    );
    assert!(!marker.exists());
    assert_eq!(joined_branches(&run), "");
    assert!(!run.dir.join("joins/1/checkout").exists());
}

#[test]
fn agents_of_one_name_are_told_apart_and_saved_work_gives_way() {
    let mut run = Run::new();
    // The one that failed was done first, and still comes behind the ones that completed.
    let failed = run.agent("failed");
    commit(&failed.tree, "both.txt", "half done");
    run.fail(&failed);
    let (one, two) = (run.agent("fix"), run.agent("fix"));
    let first = commit(&one.tree, "both.txt", "whole");
    let second = commit(&two.tree, "two.txt", "two");
    run.complete(&one);
    run.complete(&two);
    run.end("completed_with_failures");
    let refused = run.join_run(RUN, &["--no-check", "--yes", "--skip", "fix"]);
    assert_eq!(refused.status.code(), Some(2));
    let said = err(&refused);
    assert!(
        said.contains("2 agents of this run are called fix: fix ["),
        "{said}"
    );
    // The name of its worktree always tells an agent apart.
    let two = two.branch.rsplit('/').next().unwrap();
    let text = join(
        &run,
        &["--no-check", "--skip", two, "--include", "failed"],
        5,
    );
    assert!(
        text.contains(&format!(
            "\nSet aside:\n  failed: conflicts in both.txt (also changed by fix [{}-0])\n",
            &one.branch.rsplit('/').next().unwrap()[..8]
        )),
        "{text}"
    );
    let held = holds(&run, &branch(1));
    assert!(held.contains(&first) && !held.contains(&second));
}
