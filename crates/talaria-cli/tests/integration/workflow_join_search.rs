//! `talaria workflow join --find-failing`: naming the work that makes the check fail and joining
//! the rest, run as a process.

use crate::{
    workflow_join_check::{
        LIMIT, branch, finished, go_on, holds, join, joined_branches, kill, record, short, until,
    },
    workflow_join_cli::{RUN, Run, commit, err, git, out},
    workflow_join_safety::on_terminal,
};
use std::{fs, path::PathBuf, process::Stdio};

/// Passes when no file says that it is bad.
const NONE_BAD: &str = "! grep -sx bad *.rs";
const SEARCH: [&str; 3] = ["--check", NONE_BAD, "--find-failing"];
const MAY_BE_FINE: &str = "Work that is set aside for the check may be fine by itself, and fail only together with work that was joined before it.\n";

fn three() -> (Run, Vec<String>) {
    finished(&[
        ("parser", "parser.rs", "good\n"),
        ("fixer", "fixer.rs", "bad\n"),
        ("docs", "docs.rs", "good\n"),
    ])
}
fn log(run: &Run, number: usize) -> PathBuf {
    run.dir.join(format!("joins/1/check-{number}.log"))
}
fn checks(run: &Run) -> usize {
    let lines = record(run, 1);
    let ended = lines.iter().filter(|line| line["t"] == "check_finished");
    ended.count()
}
/// The report counts every commit of the agents once.
fn adds_up(text: &str, commits: usize) {
    let line = text.lines().find(|line| line.starts_with("Commits"));
    let line = line.unwrap_or_else(|| panic!("{text}"));
    let numbers = line
        .split([' ', ','])
        .filter_map(|word| word.parse::<usize>().ok());
    assert_eq!(numbers.sum::<usize>(), commits, "{text}");
}

#[test]
fn work_that_makes_the_check_fail_is_named_and_the_rest_is_joined() {
    let (run, ids) = three();
    let text = join(&run, &SEARCH, 5);
    let tip = git(&run.repo, &["rev-parse", &branch(1)]);
    let of = git(&run.repo, &["branch", "--contains", &ids[1]]);
    assert_eq!(
        text,
        format!(
            "Joined the work of 2 of 3 agents. The check passed.
Branch {} is at {}. It is not pushed and not merged.
Commits: 2 landed, 1 set aside, 0 left out, 0 saved.

Set aside:
  fixer (1 commit): the check passed without it and failed with it (2 of 2 each), after 1 other
    {} on {}
    Log: {}

{MAY_BE_FINE}",
            branch(1),
            short(&tip),
            short(&ids[1]),
            of.trim_start_matches(['+', '*', ' ']),
            log(&run, 5).display(),
        )
    );
    assert_eq!(fs::read_to_string(log(&run, 5)).unwrap(), "fixer.rs:bad\n");
    let held = holds(&run, &branch(1));
    let held: Vec<bool> = ids.iter().map(|id| held.contains(id)).collect();
    assert_eq!(held, [true, false, true]);
    assert_eq!(checks(&run), 7);
}

#[test]
fn a_failed_check_names_the_option_that_goes_on_from_there() {
    let (run, _) = three();
    let plain = &SEARCH[..2];
    let text = join(&run, plain, 1);
    let start = format!(
        "The check failed with exit code 1, so no branch was made.
Log: {}
The same command with --find-failing looks for the work that makes it fail, in up to 6 more checks of less than a second each, and more if the work of several agents fails.
The joined files are in ",
        run.dir.join("joins/1/check.log").display()
    );
    assert!(text.starts_with(&start), "{text}");
    adds_up(&text, 3);
    let before = record(&run, 1);
    join(&run, &SEARCH, 5);
    assert_eq!(record(&run, 1)[..before.len()], before);
    assert_eq!(checks(&run), 7);
    assert_eq!(joined_branches(&run), branch(1));
    // Without the option it now tells of the branch that there is.
    join(&run, plain, 5);
    assert_eq!(checks(&run), 7);
    assert!(!run.dir.join("joins/2").exists());

    // What says nothing about the work is not looked into.
    let text = join(&run, &["--check", "no-such-command", "--find-failing"], 1);
    let start = "The check could not run a command (exit code 127), so no branch was made.\n";
    assert!(
        text.starts_with(start) && !text.contains("--find-failing"),
        "{text}"
    );
}

#[test]
fn after_a_failed_check_the_person_is_asked() {
    let question = "The check failed. Look for the work that makes it fail? That takes up to 6 more checks of less than a second each, and more if the work of several agents fails. [y/N]";
    for (keys, code, checked) in [("y\n", 5, 7), ("n\n", 1, 1), ("\u{3}", 130, 1)] {
        let (run, _) = three();
        let mut terminal = on_terminal(&run, &SEARCH[..2]);
        assert!(terminal.wait_for_text("Start? [y/N]", LIMIT));
        terminal.type_keys("y\n");
        let there = terminal.wait_for_text("fails. [y/N]", LIMIT);
        let text = terminal.screen_text().replace('\n', "");
        assert!(there && text.contains(question), "{text}");
        terminal.type_keys(keys);
        let screen = terminal.finish(LIMIT);
        assert_eq!(screen.exit_code, Some(code), "{keys:?}: {}", screen.text);
        assert_eq!(checks(&run), checked, "{keys:?}");
        let made = if code == 5 { branch(1) } else { String::new() };
        assert_eq!(joined_branches(&run), made, "{keys:?}");
    }
    // Who said not to be asked is not asked here either.
    let (run, _) = three();
    let mut terminal = on_terminal(&run, &["--yes", SEARCH[0], SEARCH[1]]);
    until("it waits for an answer", || terminal.exited());
    let screen = terminal.finish(LIMIT);
    assert_eq!(screen.exit_code, Some(1), "{}", screen.text);
    assert!(!screen.text.contains("[y/N]"), "{}", screen.text);
    // Asked for from the start, the first question says what it can come to.
    let mut terminal = on_terminal(&run, &SEARCH);
    assert!(terminal.wait_for_text("Start? [y/N]", LIMIT));
    let text = terminal.screen_text();
    let goes_on = "This goes on with the join whose check failed.";
    let more = "in up to 6 more checks, and more if the work of several agents fails.";
    assert!(text.contains(goes_on) && text.contains(more), "{text}");
    terminal.type_keys("y\n");
    assert_eq!(terminal.finish(LIMIT).exit_code, Some(5));
}

#[test]
fn a_check_that_tells_nothing_about_the_work_blames_nobody() {
    let (run, _) = three();
    let text = join(&run, &["--check", "echo no; false", "--find-failing"], 1);
    let start = format!(
        "The check also fails on {}, without any agent's work. So it cannot tell whose work fails, and no branch was made.
Log: {}
The joined files are in ",
        short(&run.base),
        log(&run, 2).display()
    );
    assert!(text.starts_with(&start), "{text}");
    assert!(!text.contains("Set aside:"), "{text}");
    adds_up(&text, 3);
    assert_eq!(joined_branches(&run), "");

    // Fails, passes, passes, passes, passes, fails.
    let (run, _) = finished(&[("one", "one.rs", "good\n"), ("two", "two.rs", "good\n")]);
    let ran = run.temp.path().join("ran");
    let check = format!(
        "echo x >> '{0}'; n=$(wc -l < '{0}'); [ $n -ne 1 ] && [ $n -ne 6 ]",
        ran.display()
    );
    let text = join(&run, &["--check", &check, "--find-failing"], 1);
    let start = format!(
        "The check gives different answers for the same files: it passed 2 of 4 times. So it cannot tell whose work fails, and no branch was made.\nLog: {}\n",
        log(&run, 6).display()
    );
    assert!(text.starts_with(&start), "{text}");
    adds_up(&text, 2);
    assert_eq!(joined_branches(&run), "");

    // It passes with a lead of two, which is told and is no plain success.
    let (run, _) = finished(&[("one", "one.rs", "good\n")]);
    let ran = run.temp.path().join("ran");
    let check = format!("echo x >> '{0}'; [ $(wc -l < '{0}') -ne 1 ]", ran.display());
    let text = join(&run, &["--check", &check, "--find-failing"], 5);
    let note = "The check gave different answers for the same files, so do not rely on it.\n";
    assert!(text.contains(note), "{text}");
    adds_up(&text, 1);
    assert_eq!(joined_branches(&run), branch(1));
}

#[test]
fn a_check_that_cannot_run_stops_the_search_and_the_same_command_goes_on() {
    let (run, _) = three();
    let ran = run.temp.path().join("ran");
    // The tool it needs is away for the third check.
    let check = format!(
        "echo x >> '{0}'; if [ $(wc -l < '{0}') -eq 3 ]; then no-such-command; else {NONE_BAD}; fi",
        ran.display()
    );
    let search = ["--check", &check, "--find-failing"];
    let text = join(&run, &search, 1);
    let start = format!(
        "The check could not run a command (exit code 127), which says nothing about anybody's work. So the search stopped, and no branch was made. The same command goes on from there.\nLog: {}\n",
        log(&run, 3).display()
    );
    assert!(text.starts_with(&start), "{text}");
    adds_up(&text, 3);
    join(&run, &search, 5);
    assert_eq!(checks(&run), 8);
    assert_eq!(joined_branches(&run), branch(1));
}

#[test]
fn a_check_that_crashes_is_told_apart_from_one_that_was_stopped() {
    let (run, _) = finished(&[("one", "one.rs", "good\n")]);
    let look = "looks for the work that makes it fail";
    let text = join(&run, &["--check", "kill -SEGV $$"], 1);
    let start = "The check crashed, so no branch was made.\n";
    assert!(text.starts_with(start) && text.contains(look), "{text}");
    let text = join(&run, &["--check", "kill -TERM $$"], 1);
    let start = "The check was ended by a signal, so no branch was made.\n";
    assert!(text.starts_with(start) && !text.contains(look), "{text}");
}

#[test]
fn a_search_killed_during_a_check_runs_only_that_check_again() {
    let (run, _) = three();
    let root = run.temp.path().canonicalize().unwrap();
    let (ran, go) = (root.join("ran"), root.join("go"));
    // The fourth check waits. Its patience ends, like that of the test.
    let check = format!(
        "echo x >> '{0}'; if [ $(wc -l < '{0}') -eq 4 ]; then for i in $(seq 1500); do [ -e '{1}' ] && break; sleep 0.02; done; fi; {NONE_BAD}",
        ran.display(),
        go.display()
    );
    let search = ["--check", &check, "--yes", "--find-failing"];
    let mut command = run.command(RUN, &search);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = command.spawn().unwrap();
    until("the fourth check never started", || {
        fs::read_to_string(&ran).is_ok_and(|ran| ran.lines().count() == 4)
            && record(&run, 1)
                .last()
                .is_some_and(|line| line["t"] == "check_started")
    });
    kill(child);
    let lines = record(&run, 1);
    // The search goes on without the option as well: it was begun.
    let text = go_on(&run, &search[..3], &go);
    assert!(text.contains("  fixer (1 commit): "), "{text}");
    adds_up(&text, 3);
    assert_eq!(record(&run, 1)[..lines.len()], lines);
    assert_eq!(checks(&run), 7);
    assert_eq!(fs::read_to_string(&ran).unwrap().lines().count(), 8);
    assert_eq!(joined_branches(&run), branch(1));
}

#[test]
fn work_built_on_work_that_fails_is_set_aside_with_it_and_counted_once() {
    let mut run = Run::new();
    let (parser, rival) = (run.agent("parser"), run.agent("rival"));
    commit(&parser.tree, "same.rs", "bad");
    commit(&rival.tree, "same.rs", "good");
    git(&run.repo, &["merge", "-q", "--ff-only", &parser.branch]);
    let docs = run.agent("docs");
    commit(&docs.tree, "docs.rs", "good");
    for agent in [&parser, &rival, &docs] {
        run.complete(agent);
    }
    run.end("completed");
    let search = [&SEARCH[..], &["--base", &run.base]].concat();
    let text = join(&run, &search, 5);
    let start = "Joined the work of 1 of 3 agents. The check passed.\n";
    assert!(text.starts_with(start), "{text}");
    // The second one's work conflicted with the first one's, and fits without it.
    let first =
        "\n  parser (1 commit): the check passed without it and failed with it (2 of 2 each)\n";
    let built = "\n  docs: conflicts in same.rs (also changed by rival)\n";
    assert!(text.contains(first) && text.contains(built), "{text}");
    adds_up(&text, 3);

    let only = [&search[..], &["--skip", "rival"]].concat();
    let output = run.join_run(RUN, &[&only[..], &["--yes"]].concat());
    let text = out(&output);
    assert_eq!(output.status.code(), Some(1), "{}", err(&output));
    let start = "No agent's work could be joined, so no branch was made.\n";
    assert!(text.starts_with(start), "{text}");
    let built = "\n  docs (1 commit): the check passed without it and failed with it (2 of 2 each); it is built on parser\n";
    assert!(text.contains(first) && text.contains(built), "{text}");
    adds_up(&text, 3);
    // Asked again, it tells the same and checks nothing.
    assert_eq!(join(&run, &only, 1), text);
    assert!(!run.dir.join("joins/3").exists());
}
