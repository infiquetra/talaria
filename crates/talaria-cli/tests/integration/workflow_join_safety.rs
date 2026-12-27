//! `talaria workflow join --check` among links, odd files and terminals that go away.
//! Every folder a test can lose lies in the test's own temporary folder.

use crate::{
    support::{Launch, Terminal, signal},
    workflow_join_check::{
        LIMIT, Waiting, branch, finished, holds, join, joined_branches, kill, record, short, until,
    },
    workflow_join_cli::{Any, RUN, Run, commit, err, git, out},
};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::{fs::symlink, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use talaria_workflow::{
    join::{Choice, Joined, Place, Selection, Whereabouts, plan},
    worktree::save_agent_worktree,
};

fn one_agent() -> Run {
    finished(&[("parser", "parser.rs", "parser\n")]).0
}
/// A folder of somebody else, laid out like the one of the joins, with files in it to lose.
struct SomebodyElses(PathBuf);
impl SomebodyElses {
    fn new(run: &Run) -> Self {
        let folder = run.temp.path().canonicalize().unwrap().join("other");
        fs::create_dir_all(folder.join("1/checkout")).unwrap();
        fs::write(folder.join("keep.txt"), "keep").unwrap();
        fs::write(folder.join("1/checkout/keep.txt"), "keep").unwrap();
        Self(folder)
    }
    fn assert_whole(&self, said: &str) {
        for file in ["keep.txt", "1/checkout/keep.txt"] {
            let left = fs::read_to_string(self.0.join(file));
            assert_eq!(left.unwrap_or_default(), "keep", "{file}: {said}");
        }
    }
}
/// Start a join, kill it during its check, let the check end and give the check's command back.
fn killed_in_its_check(run: &Run, then: &str) -> String {
    let root = run.temp.path().canonicalize().unwrap();
    let (ran, go) = (root.join("ran"), root.join("go"));
    let check = format!(
        "touch '{}'; while [ ! -e '{}' ]; do sleep 0.02; done; {then}",
        ran.display(),
        go.display()
    );
    let mut command = run.command(RUN, &["--check", &check, "--yes"]);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = command.spawn().unwrap();
    until("the check never started", || ran.exists());
    kill(child);
    let lock = fs::File::open(run.dir.join("joins/1/checkout.lock")).unwrap();
    fs::write(&go, "").unwrap();
    until("the old check never ended", || lock.try_lock().is_ok());
    lock.unlock().unwrap();
    check
}
/// Start a join on a terminal.
pub(crate) fn on_terminal(run: &Run, extra: &[&str]) -> Terminal {
    let home = run.temp.path().join("home");
    let runs = run.dir.parent().unwrap().to_str().unwrap();
    let args = [&["workflow", "join", RUN, "--runs-dir", runs][..], extra].concat();
    Launch::new(&home).args(&args).size(40, 200).spawn()
}
/// Run a join that something is in the way of, and see that it says what and where.
fn refused(run: &Run, extra: &[&str], place: &Path, what: &str) {
    let output = run.join_run(RUN, extra);
    let said = err(&output);
    assert_eq!(output.status.code(), Some(2), "{said}{}", out(&output));
    let start = format!("{} is {what}. ", place.display());
    assert!(said.lines().any(|line| line.starts_with(&start)), "{said}");
}

#[test]
fn a_link_in_place_of_anything_a_join_keeps_costs_nobody_a_file_or_folder() {
    let run = one_agent();
    let check = killed_in_its_check(&run, "echo no >&0");
    let other = SomebodyElses::new(&run);
    let again = ["--check", &check, "--yes"];
    let kept = run.dir.join("kept");
    for (place, to) in [
        ("joins", ""),
        ("joins/1", "1"),
        ("joins/1/checkout", "1/checkout"),
        ("joins/1/join.lock", "keep.txt"),
        ("joins/1/check.log", "keep.txt"),
        ("joins/1/join.jsonl", "keep.txt"),
    ] {
        let (place, to) = (run.dir.join(place), other.0.join(to));
        fs::rename(&place, &kept).unwrap();
        symlink(&to, &place).unwrap();
        refused(&run, &again, &place, &format!("a link to {}", to.display()));
        other.assert_whole(&place.display().to_string());
        fs::remove_file(&place).unwrap();
        fs::rename(&kept, &place).unwrap();
    }
    // Real files and folders in the place of the join's folder are somebody else's as well.
    let folder = run.dir.join("joins/1/checkout");
    fs::rename(&folder, &kept).unwrap();
    fs::write(&folder, "keep").unwrap();
    refused(&run, &again, &folder, "a file and not a folder");
    assert_eq!(fs::read_to_string(&folder).unwrap(), "keep");
    fs::remove_file(&folder).unwrap();
    // A folder can have come there by a copy or a backup, so the join goes on beside it.
    fs::rename(other.0.join("1/checkout"), &folder).unwrap();
    let output = run.join_run(RUN, &again);
    let said = err(&output);
    assert_eq!(output.status.code(), Some(0), "{said}{}", out(&output));
    let note = format!(
        "it runs in {0}-2, because {0} is not the folder this join made",
        folder.display()
    );
    assert!(said.contains(&note), "{said}");
    fs::rename(&folder, other.0.join("1/checkout")).unwrap();
    other.assert_whole("the folder");
}

#[test]
fn a_finished_join_that_is_asked_again_removes_nothing_that_is_not_its_own() {
    let run = one_agent();
    let folder = run.dir.join("joins/1/checkout");
    // The run's own folder may be anywhere, also behind a link.
    let runs = run.dir.parent().unwrap();
    let real = runs.with_file_name("elsewhere");
    fs::rename(runs, &real).unwrap();
    symlink(&real, runs).unwrap();
    let first = run.join_run(RUN, &["--no-check", "--yes"]);
    assert_eq!(first.status.code(), Some(0), "{}", err(&first));
    fs::remove_file(runs).unwrap();
    fs::rename(&real, runs).unwrap();

    symlink(&run.repo, &folder).unwrap();
    // Without --yes: it only prints the report again.
    let link = format!("a link to {}", run.repo.display());
    refused(&run, &["--no-check"], &folder, &link);
    assert!(run.repo.join(".git/HEAD").exists());
    fs::remove_file(&folder).unwrap();

    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("keep.txt"), "keep").unwrap();
    let again = run.join_run(RUN, &["--no-check"]);
    let left = format!(
        "\n{} is not the folder this join made, or its .git was changed. It was left alone.\n",
        folder.display()
    );
    assert_eq!(again.status.code(), Some(0), "{}", err(&again));
    assert_eq!(out(&again).replacen(&left, "\n", 1), out(&first));
    assert!(out(&again).contains(&left), "{}", out(&again));
    assert_eq!(fs::read_to_string(folder.join("keep.txt")).unwrap(), "keep");
}

#[test]
fn a_link_the_check_puts_in_place_of_the_records_folder_costs_nobody_a_folder() {
    let run = one_agent();
    let other = SomebodyElses::new(&run);
    let to = other.0.join("1");
    // The check is code that agents wrote.
    let check = format!("cd ../..; mv 1 old; ln -s '{}' 1", to.display());
    let place = run.dir.join("joins/1");
    let link = format!("a link to {}", to.display());
    refused(&run, &["--check", &check, "--yes"], &place, &link);
    other.assert_whole("the check");
    assert_eq!(joined_branches(&run), "");
}

#[test]
fn work_another_agent_started_from_is_in_the_report_when_it_does_not_fit() {
    let mut run = Run::new();
    let (rival, first) = (run.agent("rival"), run.agent("first"));
    let theirs = commit(&rival.tree, "README.md", "rival");
    let lost = commit(&first.tree, "README.md", "first");
    // The person takes the first one's work over while the run goes on, and a later agent starts there.
    git(&run.repo, &["merge", "-q", "--ff-only", &first.branch]);
    let later = run.agent("later");
    git(&run.repo, &["switch", "-q", "-c", "side", &rival.branch]);
    let after = run.agent("after");
    git(&run.repo, &["switch", "-q", "-"]);
    for agent in [&rival, &first, &after, &later] {
        run.complete(agent);
    }
    run.end("completed");
    let counts = |landed, aside, left_out| {
        format!("\nCommits: {landed} landed, {aside} set aside, {left_out} left out, 0 saved.\n")
    };
    let named = |id: &str, branch: &str| format!("\n    {} on {branch}\n", short(id));
    let text = join(&run, &["--no-check"], 5);
    let start = "Joined the work of 1 of 2 agents. No check was asked for.\n";
    assert!(text.starts_with(start), "{text}");
    assert!(text.contains(&counts(1, 1, 0)), "{text}");
    let clash = "\n  first: conflicts in README.md (also changed by rival)";
    assert!(
        text.contains(&(clash.to_owned() + &named(&lost, &first.branch))),
        "{text}"
    );

    // The later one's work is built on it, as another one's is on the rival's. It counts once,
    // where it was made.
    let own = commit(&later.tree, "later.txt", "later");
    commit(&after.tree, "after.txt", "after");
    let base = ["--no-check", "--base", &run.base];
    let text = join(&run, &base, 5);
    assert!(text.contains(&counts(2, 2, 0)), "{text}");
    assert!(
        text.contains(&(clash.to_owned() + &named(&lost, &first.branch))),
        "{text}"
    );
    assert!(text.contains(&named(&own, &later.branch)), "{text}");
    // Work that others stand on comes before the rest. The one that made a change is named for it.
    let text = join(&run, &[&base[..], &["--skip", "after"]].concat(), 5);
    assert!(text.contains(&counts(2, 1, 1)), "{text}");
    let clash = "\n  rival: conflicts in README.md (also changed by first)";
    assert!(
        text.contains(&(clash.to_owned() + &named(&theirs, &rival.branch))),
        "{text}"
    );
    for [one, other] in [["rival", "after"], ["first", "later"]] {
        let skip = ["--skip", one, "--skip", other];
        let text = join(&run, &[&base[..], &skip].concat(), 5);
        assert!(text.contains(&counts(2, 0, 2)), "{text}");
    }
}

#[test]
fn a_file_git_always_calls_changed_is_merged_like_any_other() {
    let mut run = Run::new();
    // Committed with CRLF before the attributes came: Git calls it changed in every new checkout.
    fs::write(run.repo.join("run.bat"), "@echo one\r\n@echo two\r\n").unwrap();
    git(&run.repo, &["add", "run.bat"]);
    git(&run.repo, &["commit", "-q", "-m", "a script"]);
    commit(&run.repo, ".gitattributes", "*.bat text eol=crlf\n");
    let agents = ["script", "rival", "docs"].map(|name| run.agent(name));
    let [script, rival, docs] = &agents;
    for (agent, text) in [(script, "@echo 2\r\n"), (rival, "@echo zwei\r\n")] {
        fs::write(agent.tree.join("run.bat"), text).unwrap();
        git(&agent.tree, &["commit", "-qam", "edit the script"]);
    }
    commit(&docs.tree, "docs.md", "docs");
    for agent in &agents {
        run.complete(agent);
    }
    run.end("completed");
    // The check finds every file in its place.
    let check = "grep -q 2 run.bat && test -e docs.md";
    let text = join(&run, &["--check", check], 5);
    let clash = "\nSet aside:\n  rival: conflicts in run.bat (also changed by script)\n";
    assert!(text.contains("\nCommits: 2 landed, 1 set aside,"), "{text}");
    assert!(text.contains(clash), "{text}");
    let file = |commit: &str| git(&run.repo, &["rev-parse", &format!("{commit}:run.bat")]);
    assert_eq!(file(&branch(1)), file(&script.branch));
}

#[test]
fn a_conflict_over_a_renamed_file_names_the_agent_and_not_the_start() {
    let mut run = Run::new();
    let lines: String = (0..20).map(|n| format!("line {n}\n")).collect();
    fs::write(run.repo.join("a.txt"), &lines).unwrap();
    git(&run.repo, &["add", "a.txt"]);
    git(&run.repo, &["commit", "-q", "-m", "a file"]);
    let (editor, mover) = (run.agent("editor"), run.agent("mover"));
    fs::write(
        editor.tree.join("a.txt"),
        lines.replace("line 5\n", "LINE five\n"),
    )
    .unwrap();
    git(&editor.tree, &["commit", "-qam", "edit"]);
    git(&mover.tree, &["mv", "a.txt", "b.txt"]);
    fs::write(
        mover.tree.join("b.txt"),
        lines.replace("line 5\n", "line V\n"),
    )
    .unwrap();
    git(&mover.tree, &["commit", "-qam", "move and edit"]);
    run.complete(&editor);
    run.complete(&mover);
    run.end("completed");
    let text = join(&run, &["--no-check"], 5);
    let clash = "\n  mover: conflicts in b.txt (also changed by editor)\n";
    assert!(text.contains(clash), "{text}");
}

#[test]
fn a_check_that_asks_on_the_terminal_does_not_hang_the_join() {
    let run = one_agent();
    // Asking for an answer, and turning the echo of a password off.
    for (number, check) in [
        "read answer < /dev/tty; echo got",
        "stty -echo < /dev/tty; echo off",
    ]
    .iter()
    .enumerate()
    {
        let mut terminal = on_terminal(&run, &["--yes", "--check", check]);
        until("the join waits for the check for ever", || {
            terminal.exited()
        });
        let screen = terminal.finish(LIMIT);
        let why = "The check wanted to ask something on the terminal, where it cannot get an answer, so no branch was made.";
        assert!(screen.text.contains(why), "{}", screen.text);
        assert_eq!(screen.exit_code, Some(1), "{}", screen.text);
        let log = run.dir.join(format!("joins/{}/check.log", number + 1));
        assert_eq!(fs::read_to_string(log).unwrap(), "");
    }
    assert_eq!(joined_branches(&run), "");
}

#[test]
fn a_terminal_that_goes_away_gives_the_exit_code_of_the_hangup() {
    let run = one_agent();
    let ran = run.temp.path().canonicalize().unwrap().join("ran");
    // It has time to tidy up.
    let tidy = ran.with_file_name("tidy");
    let check = format!(
        "trap \"touch '{}'; exit 1\" TERM; touch '{}'; while :; do sleep 0.02; done",
        tidy.display(),
        ran.display()
    );
    let mut command = run.command(RUN, &["--check", &check, "--yes"]);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    until("the check never started", || ran.exists());
    // Writing to a terminal that is gone fails in the same way.
    drop((child.stdout.take(), child.stderr.take()));
    signal(child.id(), "-HUP");
    assert_eq!(child.wait().unwrap().code(), Some(129));
    assert!(tidy.exists());
}

#[test]
fn the_question_shows_what_is_joined_and_only_that_is_joined() {
    let (run, ids) = finished(&[("parser", "parser.rs", "parser\n")]);
    let tree = git(&run.repo, &["worktree", "list", "--porcelain"]);
    let tree = tree.rsplit("worktree ").next().unwrap();
    let tree = PathBuf::from(tree.lines().next().unwrap());
    let lost = format!("talaria/wf/{RUN}/lost");
    git(&run.repo, &["branch", &lost]);
    commit(&run.repo, "main.txt", "the person goes on");
    git(&run.repo, &["branch", "-f", &lost]);
    let asked = |terminal: &mut Terminal, parts: &[&str]| {
        let there = terminal.wait_for_text("Start? [y/N]", LIMIT);
        let text = terminal.screen_text();
        assert!(there, "it does not ask: {text}");
        for part in parts {
            assert!(text.contains(part), "{part}: {text}");
        }
    };
    // Printed as it is, this check would take the question off the screen and ask its own.
    let check = "true '\u{1b}[2J\u{1b}[HTidy up? '";
    let joining = "1 commit from 1 agent to join";
    let mut terminal = on_terminal(&run, &["--accept-incomplete", "--check", check]);
    let incomplete = "The plan is incomplete, so work may be missing.";
    asked(&mut terminal, &[joining, incomplete, "[2J", "Tidy up? '"]);
    // Work that comes in while the question stands was not part of it.
    commit(&tree, "more.rs", "more");
    terminal.type_keys("y\n");
    let screen = terminal.finish(LIMIT);
    assert_eq!(screen.exit_code, Some(2), "{}", screen.text);
    let changed = "has changed since you were asked, so nothing was joined";
    assert!(screen.text.contains(changed), "{}", screen.text);
    assert_eq!(joined_branches(&run), "");
    git(&tree, &["reset", "-q", "--hard", &ids[0]]);
    git(&run.repo, &["branch", "-q", "-D", &lost]);

    // Going on with a join that was cut short runs the check again, so it asks as well.
    let ran = run.temp.path().canonicalize().unwrap().join("ran");
    let check = killed_in_its_check(&run, "true");
    fs::remove_file(&ran).unwrap();
    let mut terminal = on_terminal(&run, &["--check", &check]);
    asked(
        &mut terminal,
        &["This goes on with a join that was cut short."],
    );
    terminal.type_keys("n\n");
    assert_eq!(terminal.finish(LIMIT).exit_code, Some(2));
    assert!(!ran.exists());
}

#[test]
fn a_join_says_what_it_leaves_and_takes_no_number_twice() {
    let mut run = Run::new();
    let agent = run.agent("writer");
    let lost = commit(&agent.tree, "text.txt", "first try");
    git(
        &agent.tree,
        &["commit", "-q", "--amend", "-m", "second try"],
    );
    let mut saved = Vec::new();
    for (name, text) in [("saved", "older"), ("saved-2", "newer")] {
        fs::write(agent.tree.join("draft.txt"), text).unwrap();
        let name = format!("{}-{name}", agent.branch);
        save_agent_worktree(&run.dir, &agent.tree, &name, "Save uncommitted work").unwrap();
        saved.push(git(&run.repo, &["rev-parse", &name]));
    }
    run.complete(&agent);
    run.end("completed");
    git(&run.repo, &["branch", &branch(1)]);
    let text = join(&run, &["--no-check"], 0);
    let note = "\n1 commit on no branch was not joined. The plan lists it.\n";
    assert!(text.contains(note), "{text}");
    assert!(!holds(&run, &branch(2)).contains(&lost));
    // The report of a join whose branch is gone would not be true any more.
    git(&run.repo, &["branch", "-q", "-D", &branch(2)]);
    let text = join(&run, &["--no-check"], 0);
    assert!(text.contains(&branch(3)), "{text}");
    // Of two saves the newer one lands.
    let text = join(&run, &["--no-check", "--include", "writer"], 5);
    assert!(
        text.contains("  writer (saved uncommitted work): conflicts in draft.txt"),
        "{text}"
    );
    let held = holds(&run, &branch(4));
    assert_eq!([0, 1].map(|at| held.contains(&saved[at])), [false, true]);
}

#[test]
fn other_commands_say_that_a_join_is_at_work() {
    let run = one_agent();
    let root = run.temp.path().canonicalize().unwrap();
    let (ran, go) = (root.join("ran"), root.join("go"));
    let check = format!(
        "touch '{}'; while [ ! -e '{}' ]; do sleep 0.02; done",
        ran.display(),
        go.display()
    );
    let mut join = run.command(RUN, &["--check", &check, "--yes"]);
    let join = join.stdin(Stdio::null()).stdout(Stdio::piped());
    let join = join.stderr(Stdio::piped()).spawn().unwrap();
    until("the check never started", || ran.exists());
    let runs = run.dir.parent().unwrap().to_str().unwrap();
    let said: Vec<_> = [&["worktrees", "remove"][..], &["resume"]]
        .map(|command| {
            let mut other = Command::new(env!("CARGO_BIN_EXE_talaria"));
            other
                .arg("workflow")
                .args(command)
                .args([RUN, "--runs-dir", runs]);
            let output = other.env("HOME", root.join("home")).output().unwrap();
            (err(&output), output.status.code())
        })
        .into();
    fs::write(&go, "").unwrap();
    let output = join.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", err(&output));
    for (said, code) in said {
        assert!(
            said.starts_with(&format!("a join of run {RUN} is at work; ")),
            "{said}"
        );
        assert_eq!(code, Some(1), "{said}");
    }
    let log = run.dir.join("joins/1/check.log");
    let runs = format!("The check runs. What it prints is in {}\n", log.display());
    assert_eq!(err(&output), runs);
}

/// Ctrl+C in a terminal goes to every program in the foreground, also to Git.
#[test]
fn ctrl_c_ends_a_join_as_a_stop_also_while_git_works() {
    // Git is ended while it looks at something, and finishes what it changes.
    for (mark, before, last) in [
        ("merge-base ", true, "started"),
        ("-m Join parser", false, "landed"),
    ] {
        let run = one_agent();
        let mark = mark.replace("merge-base ", &format!("merge-base {}", run.base));
        let waiting = Waiting::at(&run, &mark, before);
        let mut command = run.command(RUN, &["--no-check", "--yes"]);
        command.env("PATH", &waiting.path).process_group(0);
        command.stdin(Stdio::null()).stdout(Stdio::null());
        let join = command.stderr(Stdio::piped()).spawn().unwrap();
        until("the step never came", || waiting.held.exists());
        let group = format!("-{}", join.id());
        let sent = Command::new("kill").args(["-INT", "--", &group]).status();
        assert!(sent.unwrap().success());
        fs::write(&waiting.go, "").unwrap();
        let output = join.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(130), "{mark}: {}", err(&output));
        assert_eq!(record(&run, 1).last().unwrap()["t"], last, "{mark}");
        assert_eq!(joined_branches(&run), "", "{mark}");
    }
}

#[test]
fn a_commit_a_join_claims_and_does_not_have_is_missing() {
    let run = one_agent();
    let plan = plan(&run.dir).unwrap();
    let selection = Selection::of(&plan, &Choice::default()).unwrap();
    let claimed = Joined {
        pieces: vec![Place::Landed],
        commit: run.base.clone(),
        check: None,
        search: None,
        came_back: vec![],
        kept_both: vec![],
        not_both: vec![],
        branch: Some(branch(1)),
        folder: None,
        left_alone: None,
    };
    let found = selection.ledger(&plan, &claimed).unwrap().found;
    let places: Vec<_> = found.iter().map(|f| (f.commits.len(), f.place)).collect();
    assert_eq!(places, [(1, Whereabouts::Missing)]);
}

/// Give the person a filter without which Git takes no file of this kind, and that fails, as with
/// a file whose content is stored somewhere else and is not there.
fn failing_filter(run: &Run, smudge: &str) {
    let settings =
        format!("[filter \"big\"]\n\tclean = cat\n\tsmudge = \"{smudge}\"\n\trequired = true\n");
    fs::write(run.temp.path().join("home/.gitconfig"), settings).unwrap();
}
/// Put a file in the index whose folder has a name no disk takes.
fn add_a_long_name(tree: &Path) {
    let blob = git(tree, &["rev-parse", "HEAD:README.md"]);
    let entry = format!("100644,{blob},z/{}/file", "n".repeat(300));
    git(tree, &["update-index", "--add", "--cacheinfo", &entry]);
}

/// Git ends in the middle of a merge when it cannot make a folder. By then it has put a link in
/// the place of a folder that the index still has files in.
#[test]
fn a_merge_that_breaks_off_removes_nothing_behind_a_link_an_agent_committed() {
    let mut run = Run::new();
    fs::create_dir(run.repo.join("docs")).unwrap();
    commit(&run.repo, "docs/guide.md", "guide");
    let agent = run.agent("mover");
    fs::remove_dir_all(agent.tree.join("docs")).unwrap();
    symlink(run.repo.join("docs"), agent.tree.join("docs")).unwrap();
    git(&agent.tree, &["add", "docs"]);
    add_a_long_name(&agent.tree);
    git(&agent.tree, &["commit", "-q", "-m", "move the docs"]);
    run.complete(&agent);
    run.end("completed");
    // The person's own work, not committed.
    let work = "an afternoon of work";
    fs::write(run.repo.join("docs/guide.md"), work).unwrap();
    let output = run.join_run(RUN, &["--no-check", "--yes", "--accept-incomplete"]);
    let said = err(&output);
    let left = fs::read_to_string(run.repo.join("docs/guide.md"));
    assert_eq!(left.unwrap_or_default(), work, "{said}");
    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(said.starts_with("mover: git cannot merge "), "{said}");
    assert!(said.contains("File name too long"), "{said}");
}

/// Everything below `folder`, links as what they are.
fn everything(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let kind = fs::symlink_metadata(&path).unwrap().file_type();
            let content = if kind.is_symlink() {
                fs::read_link(&path)
                    .unwrap()
                    .into_os_string()
                    .into_encoded_bytes()
            } else if kind.is_dir() {
                folders.push(path.clone());
                Vec::new()
            } else {
                fs::read(&path).unwrap()
            };
            found.insert(path, content);
        }
    }
    found
}

/// Agents put links to folders outside in the place of folders and files, and Git breaks some of
/// the merges off half way. `TALARIA_JOIN_CASES` asks for more than the few cases of every run.
#[test]
fn no_link_an_agent_commits_leads_a_join_outside() {
    let cases = std::env::var("TALARIA_JOIN_CASES");
    let cases = cases.map_or(6, |cases| cases.parse().unwrap());
    let (mut broken_off, mut joined) = (0, 0);
    for seed in (1..=cases).map(|case| case * 11) {
        let mut any = Any(seed);
        let mut run = Run::new();
        let root = run.temp.path().canonicalize().unwrap();
        failing_filter(&run, "false");
        let outside = root.join("outside");
        let files = [
            "docs/guide.md",
            "docs/deep/notes.md",
            "lib/guide.md",
            // Always changed for Git: it was committed before the attributes came.
            "lib/run.bat",
            "src/guide.md",
            "src/deep/notes.md",
        ];
        for file in [&run.repo, &outside]
            .iter()
            .flat_map(|at| files.map(|f| at.join(f)))
        {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "one\r\ntwo\r\n").unwrap();
        }
        // A link was there before the agents, too.
        symlink(outside.join("docs"), run.repo.join("linked")).unwrap();
        git(&run.repo, &["add", "."]);
        git(&run.repo, &["commit", "-q", "-m", "files"]);
        let attributes = "*.bat text eol=crlf\n*.big filter=big\n";
        commit(&run.repo, ".gitattributes", attributes);
        let agents = ["a", "b", "c"].map(|name| run.agent(name));
        for agent in &agents {
            let tree = &agent.tree;
            let mut edited = false;
            for _ in 0..=any.below(3) {
                let name = Path::new(files[any.below(6)]);
                let file = tree.join(name);
                let to = [&outside, &run.repo][any.below(2)];
                // What is behind a link is not the agent's to change here.
                let real = fs::canonicalize(&file).is_ok_and(|real| real == file);
                match any.below(7) {
                    0..=3 if real => {
                        let folder = name.iter().next().unwrap();
                        fs::remove_dir_all(tree.join(folder)).unwrap();
                        symlink(to.join(folder), tree.join(folder)).unwrap();
                    }
                    4 if real => {
                        fs::remove_file(&file).unwrap();
                        symlink(to.join(name), file).unwrap();
                    }
                    5 => {
                        let _ = fs::remove_file(tree.join("linked"));
                        fs::create_dir_all(tree.join("linked")).unwrap();
                        fs::write(tree.join("linked/guide.md"), "real\n").unwrap();
                    }
                    _ if real => {
                        fs::write(file, format!("{}\n", any.below(9))).unwrap();
                        edited |= name.ends_with("run.bat");
                    }
                    _ => {}
                }
            }
            git(tree, &["add", "--all"]);
            if !edited && !tree.join("lib").is_symlink() {
                // Adding it as it is changes it.
                git(tree, &["reset", "-q", "--", "lib/run.bat"]);
            }
            match any.below(6) {
                0 => add_a_long_name(tree),
                1 => {
                    fs::write(tree.join("z.big"), "stored somewhere else\n").unwrap();
                    git(tree, &["add", "z.big"]);
                }
                _ => {}
            }
            git(tree, &["commit", "-q", "--allow-empty", "-m", "work"]);
        }
        for agent in &agents {
            run.complete(agent);
        }
        run.end("completed");
        // The person's own work, not committed.
        fs::write(run.repo.join("lib/guide.md"), "an afternoon of work").unwrap();
        let before = [everything(&outside), everything(&run.repo)];
        let data = run.repo.join(".git");
        let theirs = |mut all: BTreeMap<PathBuf, Vec<u8>>| {
            all.retain(|path, _| !path.starts_with(&data));
            all
        };
        let before = before.map(theirs);
        let output = run.join_run(RUN, &["--no-check", "--yes", "--accept-incomplete"]);
        let said = err(&output) + &out(&output);
        let after = [everything(&outside), everything(&run.repo)].map(theirs);
        assert_eq!(before, after, "case {seed}: {said}");
        match output.status.code() {
            Some(1) if said.contains(": git cannot merge ") => broken_off += 1,
            Some(0 | 5) => joined += 1,
            code => panic!("case {seed}: {code:?} {said}"),
        }
    }
    assert!(broken_off > 1 && joined > 1, "{broken_off} {joined}");
}

#[test]
fn a_merge_that_breaks_off_says_why() {
    let mut run = Run::new();
    failing_filter(&run, "false");
    fs::write(run.repo.join("run.bat"), "one\r\n").unwrap();
    git(&run.repo, &["add", "run.bat"]);
    git(&run.repo, &["commit", "-q", "-m", "a script"]);
    commit(
        &run.repo,
        ".gitattributes",
        "*.bat text eol=crlf\n*.big filter=big\n",
    );
    let agents = ["model", "script"].map(|name| run.agent(name));
    for (agent, file) in agents.iter().zip(["README.md", "run.bat"]) {
        fs::write(agent.tree.join("z.big"), "stored somewhere else\n").unwrap();
        fs::write(agent.tree.join(file), "changed\r\n").unwrap();
        git(&agent.tree, &["add", "z.big", file]);
        git(&agent.tree, &["commit", "-q", "-m", "work"]);
        run.complete(agent);
    }
    run.end("completed");
    let filter = "external filter 'false' failed 1";
    // The second try of the other one fails for another reason than the first.
    let changed = "Your local changes to the following files would be overwritten by merge; and";
    for (name, other, parts) in [
        ("model", "script", &[filter][..]),
        ("script", "model", &[changed, filter]),
    ] {
        let output = run.join_run(RUN, &["--no-check", "--yes", "--skip", other]);
        let said = err(&output);
        assert_eq!(output.status.code(), Some(1), "{said}");
        assert!(
            said.starts_with(&format!("{name}: git cannot merge ")),
            "{said}"
        );
        for part in parts {
            assert_eq!(said.matches(part).count(), 1, "{part}: {said}");
        }
        assert!(!said.contains("untracked"), "{said}");
    }
}

#[test]
fn a_merge_is_tried_again_only_when_there_were_changed_files() {
    let mut run = Run::new();
    let tries = run.temp.path().join("tries");
    let filter = format!("echo >> '{}'; false", tries.display());
    failing_filter(&run, &filter);
    let agent = run.agent("model");
    commit(&agent.tree, ".gitattributes", "*.big filter=big\n");
    commit(&agent.tree, "z.big", "stored somewhere else\n");
    run.complete(&agent);
    run.end("completed");
    let output = run.join_run(RUN, &["--no-check", "--yes"]);
    let said = err(&output);
    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(
        said.contains(&format!("external filter '{filter}")),
        "{said}"
    );
    assert_eq!(fs::read_to_string(&tries).unwrap(), "\n");
}

#[test]
fn a_file_in_the_place_of_a_joins_folder_is_named() {
    let run = one_agent();
    let joins = run.dir.join("joins");
    fs::write(&joins, "keep").unwrap();
    let say = ["--no-check", "--yes"];
    refused(&run, &say, &joins, "a file and not a folder");
    assert_eq!(fs::read_to_string(&joins).unwrap(), "keep");
    fs::remove_file(&joins).unwrap();
    fs::create_dir(&joins).unwrap();
    let file = joins.join("7");
    fs::write(&file, "keep").unwrap();
    refused(&run, &say, &file, "a file and not a folder");
    assert_eq!(fs::read_to_string(&file).unwrap(), "keep");
}

/// A kill can leave the folder of the check at any point: empty, half filled or without its `.git`.
#[test]
fn a_join_killed_while_the_folder_of_its_check_is_made_goes_on() {
    for keeps in [None, Some(".git"), Some("README.md")] {
        let run = one_agent();
        let check = killed_in_its_check(&run, "true");
        for entry in fs::read_dir(run.dir.join("joins/1/checkout")).unwrap() {
            let path = entry.unwrap().path();
            match keeps {
                Some(name) if path.ends_with(name) => {}
                _ if path.is_dir() => fs::remove_dir_all(path).unwrap(),
                _ => fs::remove_file(path).unwrap(),
            }
        }
        join(&run, &["--check", &check], 0);
    }
}

/// `git worktree add` names the repository in the folder first, and writes the rest after that.
#[test]
fn a_join_killed_while_git_makes_its_folder_goes_on() {
    let run = one_agent();
    let real = std::process::Command::new("sh")
        .args(["-c", "command -v git"])
        .output();
    let real = String::from_utf8(real.unwrap().stdout).unwrap();
    // This Git breaks off in the middle of the work.
    let script = format!(
        "case \" $* \" in *' worktree add '*) for last; do :; done; data='{0}'/.git/worktrees/merging; '{1}' \"$@\" || exit; cd '{2}'/joins/1/merging && ls -A | grep -v '^.git$' | xargs rm -rf; rm \"$data/HEAD\" \"$data/commondir\" \"$data/index\"; echo initializing > \"$data/locked\"; exit 1;; esac",
        run.repo.display(),
        real.trim(),
        run.dir.display(),
    );
    let path = crate::hyper_joined_work::other_git(run.temp.path(), &script);
    let mut command = run.command(RUN, &["--check", "true", "--yes"]);
    let output = command.env("PATH", path).output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", err(&output));
    assert!(run.dir.join("joins/1/merging/.git").exists());
    join(&run, &["--check", "true"], 0);
}

#[test]
fn only_what_agents_made_counts_as_their_work() {
    let mut run = Run::new();
    git(&run.repo, &["branch", "release"]);
    let old = ["one", "two", "three"].map(|name| commit(&run.repo, "main.txt", name));
    let (first, rival) = (run.agent("first"), run.agent("rival"));
    let lost = commit(&first.tree, "README.md", "first");
    let theirs = commit(&rival.tree, "README.md", "rival");
    // The person goes on and takes the first one's work over, and a later agent starts there.
    let mut mine = vec![commit(&run.repo, "main.txt", "four")];
    git(
        &run.repo,
        &["merge", "-q", "--no-ff", "--no-edit", &first.branch],
    );
    mine.push(git(&run.repo, &["rev-parse", "HEAD"]));
    let later = run.agent("later");
    let own = commit(&later.tree, "later.txt", "later");
    for agent in [&rival, &first, &later] {
        run.complete(agent);
    }
    run.end("completed");
    let look = |extra: &[&str], [landed, aside, left_out]: [usize; 3], along: usize| {
        let args = [&["--no-check", "--base", "release"], extra].concat();
        let text = join(&run, &args, 5);
        let counts = format!(
            "\nCommits: {landed} landed, {aside} set aside, {left_out} left out, 0 saved.\n\
             The branch also brings {along} commits that were not made in an agent's worktree \
             and are not in release.\n"
        );
        assert!(text.contains(&counts), "{text}");
        assert!(!old.iter().any(|id| text.contains(short(id))), "{text}");
        text
    };
    let named = |text: &str, ids: &[&String]| {
        let named = ids.iter().filter(|id| text.contains(short(id)));
        assert_eq!(named.count(), ids.len(), "{text}");
    };
    // What the later one stands on comes before the rest.
    let text = look(&[], [2, 1, 0], 5);
    named(&text, &[&theirs]);
    assert!(!mine.iter().any(|id| text.contains(short(id))), "{text}");
    let text = look(&["--skip", "rival"], [2, 0, 1], 5);
    named(&text, &[&theirs]);

    // With the folder and the branch of the first one gone, nobody can say what is its work. It
    // is among what came while the run went on, and all of that is named.
    let folder = first.tree.to_str().unwrap();
    git(&run.repo, &["worktree", "remove", "--force", folder]);
    git(&run.repo, &["branch", "-q", "-D", &first.branch]);
    let text = look(&["--accept-incomplete"], [1, 4, 0], 3);
    named(&text, &[&lost, &own, &mine[0], &mine[1]]);
}

#[test]
fn what_the_first_agent_started_from_is_no_agents_work() {
    let mut run = Run::new();
    git(&run.repo, &["branch", "release"]);
    let old = commit(&run.repo, "main.txt", "before the run");
    let first = run.agent("first");
    commit(&first.tree, "first.txt", "first");
    // This one starts from an older commit and takes the newer ones over with the other's work.
    git(&run.repo, &["switch", "-q", "release"]);
    let second = run.agent("second");
    git(
        &second.tree,
        &["merge", "-q", "--no-ff", "--no-edit", &first.branch],
    );
    commit(&second.tree, "README.md", "second");
    let third = run.agent("third");
    commit(&third.tree, "README.md", "third");
    for agent in [&third, &first, &second] {
        run.complete(agent);
    }
    run.end("completed");
    let args = ["--no-check", "--base", "release", "--skip", "first"];
    let text = join(&run, &args, 5);
    assert!(
        !text.contains(short(&old)) && !text.contains("also brings"),
        "{text}"
    );
    let text = join(
        &run,
        &["--no-check", "--base", "release", "--skip", "third"],
        5,
    );
    assert!(
        text.contains(" 3 landed, 0 set aside, 1 left out,"),
        "{text}"
    );
    assert!(text.contains("also brings 1 commit that was not"), "{text}");
}

#[test]
fn work_of_an_agent_nothing_is_left_of_is_named_by_its_time() {
    let mut run = Run::new();
    git(&run.repo, &["branch", "release"]);
    let old = commit(&run.repo, "main.txt", "before the run");
    std::thread::sleep(Duration::from_millis(1100));
    run.started(0);
    let first = run.agent("first");
    let lost = commit(&first.tree, "first.txt", "first");
    git(&run.repo, &["merge", "-q", "--ff-only", &first.branch]);
    let later = run.agent("later");
    commit(&later.tree, "later.txt", "later");
    for agent in [&first, &later] {
        run.complete(agent);
    }
    run.end("completed");
    let folder = first.tree.to_str().unwrap();
    git(&run.repo, &["worktree", "remove", "--force", folder]);
    git(&run.repo, &["branch", "-q", "-D", &first.branch]);
    fs::remove_file(format!("{folder}.json")).unwrap();
    let args = ["--no-check", "--accept-incomplete", "--base", "release"];
    let text = join(&run, &args, 5);
    let counts = "\nCommits: 2 landed, 0 set aside, 0 left out, 0 saved.\n\
                  The branch also brings 1 commit that was not made in an agent's worktree \
                  and is not in release.\n";
    assert!(text.contains(counts), "{text}");
    assert!(!text.contains(short(&old)), "{text}");
    assert!(holds(&run, &branch(1)).contains(&lost));
}
