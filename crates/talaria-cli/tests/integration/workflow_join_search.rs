//! `talaria workflow join --find-failing`: naming the work that makes the check fail and joining
//! the rest, run as a process.

use crate::{
    workflow_join_check::{
        LIMIT, branch, finished, holds, join, joined_branches, kill, record, short, until,
    },
    workflow_join_cli::{RUN, Run, commit, err, git, out},
    workflow_join_safety::on_terminal,
};
use serde_json::Value;
use std::{fs, path::PathBuf, process::Stdio};

/// Passes when no file says that it is bad.
const NONE_BAD: &str = "! grep -sx bad *.rs";
const SEARCH: [&str; 3] = ["--check", NONE_BAD, "--find-failing"];
const MAY_BE_FINE: &str = "Work that is set aside for the check may be fine by itself. It can fail only together with work that was joined, or only because work that it needs is set aside too. To join it, give the command again with --skip for the work that is really broken, and only that.\n";
const CONFLICTED: &str = "Work that conflicted on the second try may only have needed work that came later. To try it without the conflict, give the command again with --skip for the work that it conflicts with.\n";
const TAKES: &str = "up to 6 more checks, and more if the work of several agents fails. The one that failed took less than a second; one that passes can take longer.";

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
The same command with --find-failing looks for the work that makes it fail, in {TAKES}
The joined files are in ",
        run.dir.join("joins/1/check.log").display()
    );
    assert!(text.starts_with(&start), "{text}");
    adds_up(&text, 3);
    let before = record(&run, 1);
    let output = run.join_run(RUN, &[&SEARCH[..], &["--yes"]].concat());
    assert_eq!(output.status.code(), Some(5), "{}", err(&output));
    let line = |number: usize| {
        let log = log(&run, number);
        let log = log.display();
        format!("Check {number}, up to 7. What it prints is in {log}\n")
    };
    assert_eq!(err(&output), (2..=7).map(line).collect::<String>());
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
    let question =
        format!("The check failed. Look for the work that makes it fail? That takes {TAKES} [y/N]");
    for (keys, code, checked) in [("y\n", 5, 7), ("n\n", 1, 1), ("\u{3}", 130, 1)] {
        let (run, _) = three();
        let mut terminal = on_terminal(&run, &SEARCH[..2]);
        assert!(terminal.wait_for_text("Start? [y/N]", LIMIT));
        terminal.type_keys("y\n");
        let there = terminal.wait_for_text("longer. [y/N]", LIMIT);
        let text = terminal.screen_text().replace('\n', "");
        assert!(there && text.contains(&question), "{text}");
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
    let (run, _) = finished(&[("one", "one.rs", "good\n"), ("two", "two.rs", "good\n")]);
    let look = "looks for the work that makes it fail";
    let text = join(&run, &["--check", "kill -SEGV $$"], 1);
    let start = "The check crashed, so no branch was made.\n";
    assert!(text.starts_with(start) && text.contains(look), "{text}");
    for (check, how) in [
        ("kill -TERM $$", ""),
        // One command of a longer check: the shell makes a number of the signal.
        ("sh -c 'kill -KILL $$' || exit $?", " (exit code 137)"),
    ] {
        let text = join(&run, &["--check", check], 1);
        let start = format!("The check was ended by a signal{how}, so no branch was made.\n");
        assert!(text.starts_with(&start) && !text.contains(look), "{text}");
    }
}

#[test]
fn with_one_agents_work_there_is_nothing_to_look_for_and_no_other_work_to_blame() {
    let mut run = Run::new();
    // A folder with a character that a terminal does not show as it is.
    let runs = run.dir.parent().unwrap();
    let odd = runs.with_file_name("ru\u{a0}ns");
    fs::rename(runs, &odd).unwrap();
    run.dir = odd.join(RUN);
    let one = run.agent("one");
    commit(&one.tree, "one.rs", "bad");
    run.complete(&one);
    run.end("completed");
    let text = join(&run, &SEARCH[..2], 1);
    assert!(!text.contains("--find-failing"), "{text}");
    // A command that names another folder is not printed.
    assert!(text.contains("/ru?ns/"), "{text}");
    assert!(!text.contains("Remove them with"), "{text}");
    // Asked for it is done all the same.
    let text = join(&run, &SEARCH, 1);
    assert!(text.contains("\n  one (1 commit): the check "), "{text}");
    assert!(!text.contains("may be fine"), "{text}");
}

#[test]
fn the_report_says_that_work_can_need_other_work_and_how_to_join_it() {
    let (run, ids) = finished(&[
        ("docs", "docs.rs", "good\n"),
        ("api", "api.rs", "v2\n"),
        ("callers", "callers.rs", "v2\n"),
        ("broken", "broken.rs", "bad\n"),
    ]);
    // Each half of the change alone fails.
    let check = format!("{NONE_BAD} && [ $(cat api.rs callers.rs 2> /dev/null | wc -l) -ne 1 ]");
    let text = join(&run, &["--check", &check, "--find-failing"], 5);
    let aside = text
        .lines()
        .filter(|line| line.contains("the check passed without it"));
    assert_eq!(aside.count(), 3, "{text}");
    assert!(text.ends_with(&format!("\n\n{MAY_BE_FINE}")), "{text}");
    adds_up(&text, 4);
    let text = join(&run, &["--check", &check, "--skip", "broken"], 5);
    let start = "Joined the work of 3 agents. The check passed.\n";
    assert!(text.starts_with(start), "{text}");
    let held = holds(&run, &branch(2));
    let held: Vec<bool> = ids.iter().map(|id| held.contains(id)).collect();
    assert_eq!(held, [true, true, true, false]);

    // Also when nothing was joined before it.
    let (run, _) = finished(&[
        ("tests", "tests.rs", "bad\n"),
        ("docs", "docs.rs", "good\n"),
    ]);
    let text = join(&run, &SEARCH, 5);
    assert!(text.contains("(2 of 2 each)\n"), "{text}");
    assert!(text.ends_with(MAY_BE_FINE), "{text}");
}

#[test]
fn the_report_says_what_came_back_and_what_it_needed() {
    let needs = |other: &str| format!("{NONE_BAD} && {{ [ ! -e tests.rs ] || [ -e {other} ]; }}");
    let agents = [
        ("docs", "docs.rs", "good\n"),
        ("tests", "tests.rs", "good\n"),
        ("broken", "broken.rs", "bad\n"),
        ("code", "code.rs", "good\n"),
        ("more", "more.rs", "good\n"),
    ];
    // With another one behind the broken one, two can be what it needed.
    for (agents, line) in [
        (
            &agents[..4],
            "tests: needed code, and the check failed before that was there",
        ),
        (
            &agents[..],
            "tests: the check failed with it at first, and passes with it now that the others are there",
        ),
    ] {
        let (run, ids) = finished(agents);
        let check = needs("code.rs");
        let search = ["--check", &check, "--find-failing"];
        let text = join(&run, &search, 5);
        let (of, landed) = (agents.len(), agents.len() - 1);
        let start = format!("Joined the work of {landed} of {of} agents. The check passed.\n");
        assert!(text.starts_with(&start), "{text}");
        let parts = format!(
            "\n\nSet aside at first, and joined on the second try:\n  {line}\n\nSet aside:\n  broken (1 commit): the check passed without it and failed with it (2 of 2 each), after 1 other\n"
        );
        assert!(text.contains(&parts), "{text}");
        assert!(text.ends_with(&format!("\n\n{MAY_BE_FINE}")), "{text}");
        adds_up(&text, of);
        let held = holds(&run, &branch(1));
        let missing: Vec<_> = (0..of).filter(|&at| !held.contains(&ids[at])).collect();
        assert_eq!(missing, [2]);
        // Asked again, it tells the same and checks nothing.
        let ran = checks(&run);
        assert_eq!(join(&run, &search, 5), text);
        assert_eq!(checks(&run), ran);
    }

    // The check is killed when it runs on that for the first time.
    let (run, _) = finished(&agents[..4]);
    let check = format!(
        "[ -e broken.rs ] || [ ! -e tests.rs ] || [ ! -e code.rs ] || exit 137; {}",
        needs("code.rs")
    );
    let text = join(&run, &["--check", &check, "--find-failing"], 5);
    let start = "Joined the work of 2 of 4 agents. The check passed.\n";
    assert!(text.starts_with(start), "{text}");
    assert!(!text.contains("second try"), "{text}");
    let end = format!(
        "\n\n{MAY_BE_FINE}Not all of it was tried again on top of everything that was joined, so it can also need work that came later.\n"
    );
    assert!(text.ends_with(&end), "{text}");
    adds_up(&text, 4);
}

#[test]
fn a_conflict_on_the_second_try_is_the_reason_that_is_given() {
    let mut run = Run::new();
    let mut ids = Vec::new();
    let works = [
        ("docs", vec![("docs.rs", "good\n")]),
        (
            "tests",
            vec![("tests.rs", "good\n"), ("shared.rs", "tests\n")],
        ),
        ("broken", vec![("broken.rs", "bad\n")]),
        ("code", vec![("code.rs", "good\n")]),
        ("other", vec![("shared.rs", "other\n")]),
    ];
    let agents: Vec<_> = works.iter().map(|(name, _)| run.agent(name)).collect();
    for (agent, (_, files)) in agents.iter().zip(&works) {
        for (file, text) in files {
            fs::write(agent.tree.join(file), text).unwrap();
        }
        git(&agent.tree, &["add", "-A"]);
        git(&agent.tree, &["commit", "-q", "-m", "work"]);
        ids.push(git(&agent.tree, &["rev-parse", "HEAD"]));
        run.complete(agent);
    }
    run.end("completed");
    let check = format!("{NONE_BAD} && {{ [ ! -e tests.rs ] || [ -e code.rs ]; }}");
    let search = ["--check", &check, "--find-failing"];
    let text = join(&run, &search, 5);
    let line = "\n  tests (1 commit): the check passed without it and failed with it (2 of 2 each), after 1 other; on the second try it conflicts in shared.rs (also changed by other), so it was not checked there\n";
    assert!(text.contains(line), "{text}");
    // What can be wrong with the other work is not said of this.
    let other = MAY_BE_FINE.replacen("Work", "Other work", 1);
    assert!(
        text.ends_with(&format!("\n\n{CONFLICTED}{other}")),
        "{text}"
    );
    adds_up(&text, 5);
    assert_eq!(join(&run, &search, 5), text);

    // Doing what it says joins that work.
    let text = join(&run, &[&search[..], &["--skip", "other"]].concat(), 5);
    let back = "\n  tests: needed code, and the check failed before that was there\n";
    assert!(text.contains(back) && !text.contains("conflict"), "{text}");
    let held = holds(&run, &branch(2));
    let held: Vec<bool> = ids.iter().map(|id| held.contains(id)).collect();
    assert_eq!(held, [true, true, false, true, false]);
}

#[test]
fn work_built_on_work_that_comes_back_comes_back_too() {
    for (docs, joined, back) in [("good\n", 3, "docs"), ("bad\n", 2, "parser")] {
        let mut run = Run::new();
        let work = [
            ("parser", "good\n"),
            ("docs", docs),
            ("broken", "bad\n"),
            ("code", "good\n"),
        ];
        let agents = work.map(|(name, _)| run.agent(name));
        for (agent, (name, text)) in agents.iter().zip(work) {
            if name == "docs" {
                git(&agent.tree, &["merge", "-q", &agents[0].branch]);
            }
            fs::write(agent.tree.join(format!("{name}.rs")), text).unwrap();
            git(&agent.tree, &["add", "-A"]);
            git(&agent.tree, &["commit", "-q", "-m", "work"]);
            run.complete(agent);
        }
        run.end("completed");
        let check = format!("{NONE_BAD} && {{ [ ! -e parser.rs ] || [ -e code.rs ]; }}");
        let search = ["--check", &check, "--find-failing"];
        let text = join(&run, &search, 5);
        let start = format!("Joined the work of {joined} of 4 agents. The check passed.\n");
        assert!(text.starts_with(&start), "{text}");
        // It is named once, whether the work it is built on came in with it or by itself.
        let parts = format!(
            "\n\nSet aside at first, and joined on the second try:\n  {back}: needed code, and the check failed before that was there\n\nSet aside:\n"
        );
        assert!(text.contains(&parts), "{text}");
        assert!(!text.contains("built on"), "{text}");
        adds_up(&text, 4);
        assert_eq!(join(&run, &search, 5), text);

        // A version that joined the same work in another order was cut short.
        let file = run.dir.join("joins/1/join.jsonl");
        let record = fs::read_to_string(&file).unwrap();
        let mut first: Value = serde_json::from_str(record.lines().next().unwrap()).unwrap();
        let pieces = first["request"]["pieces"].as_array_mut().unwrap();
        pieces.swap(0, 1);
        fs::write(&file, format!("{first}\n")).unwrap();
        let output = run.join_run(RUN, &[&search[..], &["--yes"]].concat());
        assert!(err(&output).starts_with("Talaria cannot use the record of join 1, "));
        assert_eq!(fs::read_to_string(&file).unwrap(), format!("{first}\n"));
        assert!(run.dir.join("joins/2").exists());
    }
}

#[test]
fn a_finished_join_whose_record_another_version_made_is_not_repeated_without_a_word() {
    let (run, _) = three();
    join(&run, &SEARCH, 5);
    let said = "Talaria cannot use the record of join 1, which another version may have made. If it was the same join, it is done again now, and its branch stays as it is.\n";
    let again = || err(&run.join_run(RUN, &[&SEARCH[..], &["--yes"]].concat()));
    assert_eq!(again(), "");
    // Before there was a second try, the branch came right after the search.
    let file = run.dir.join("joins/1/join.jsonl");
    let text = fs::read_to_string(&file).unwrap();
    let mut lines: Vec<&str> = text.lines().collect();
    let tried = lines.len() - 3..lines.len() - 1;
    let named = |line: &&str| line.contains("fixer");
    assert!(lines[tried.clone()].iter().all(named), "{text}");
    lines.drain(tried);
    fs::write(&file, lines.join("\n") + "\n").unwrap();
    let first = git(&run.repo, &["rev-parse", &branch(1)]);
    assert!(again().starts_with(said));
    assert_eq!(git(&run.repo, &["rev-parse", &branch(1)]), first);
    assert_eq!(again(), "");
    assert!(run.dir.join("joins/2").exists() && !run.dir.join("joins/3").exists());
}

#[test]
fn a_check_that_reads_more_than_the_files_makes_no_branch_that_it_failed_on() {
    let mut run = Run::new();
    let (first, wip, last) = (run.agent("first"), run.agent("wip"), run.agent("last"));
    commit(&first.tree, "first.rs", "good");
    git(&wip.tree, &["commit", "-q", "--allow-empty", "-m", "WIP b"]);
    commit(&last.tree, "last.rs", "good");
    for agent in [&first, &wip, &last] {
        run.complete(agent);
    }
    run.end("completed");
    let check = "! git log --format=%s | grep ^WIP";
    let text = join(&run, &["--check", check, "--find-failing"], 1);
    let start = format!(
        "The check passed on these files, and fails on the commit that would become the branch, which has the same ones. So it depends on more than the files, such as the history, or it can give two answers for the same files. What the search found cannot be relied on. No branch was made.\nLog: {}\nThe joined files are in ",
        log(&run, 6).display()
    );
    assert!(text.starts_with(&start), "{text}");
    assert!(!text.contains("different answers"), "{text}");
    assert_eq!(fs::read_to_string(log(&run, 6)).unwrap(), "WIP b\n");
    adds_up(&text, 3);
    assert_eq!(joined_branches(&run), "");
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
    fs::write(&go, "").unwrap();
    let text = join(&run, &search[..2], 5);
    assert!(text.contains("  fixer (1 commit): "), "{text}");
    adds_up(&text, 3);
    assert_eq!(record(&run, 1)[..lines.len()], lines);
    assert_eq!(checks(&run), 7);
    assert_eq!(fs::read_to_string(&ran).unwrap().lines().count(), 8);
    assert_eq!(joined_branches(&run), branch(1));
}

#[cfg(unix)]
#[test]
fn git_that_breaks_while_a_search_begins_says_nothing_about_the_work() {
    let (run, _) = three();
    join(&run, &SEARCH[..2], 1);
    let before = record(&run, 1);
    let fault = run.temp.path().join("fault");
    // The next Git command with what is in the file fails.
    let script = format!(
        "what=$(cat '{0}' 2> /dev/null); case \" $* \" in *\"${{what:-no such}}\"*) rm '{0}'; echo 'fatal: no space left' >&2; exit 128;; esac",
        fault.display()
    );
    let path = crate::hyper_joined_work::other_git(run.temp.path(), &script);
    for what in [
        "--no-walk",
        " check-ref-format ",
        "^{tree}",
        " init ",
        " checkout ",
    ] {
        fs::write(&fault, what).unwrap();
        let mut command = run.command(RUN, &[&SEARCH[..], &["--yes"]].concat());
        let output = command.env("PATH", &path).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{what}: {}", err(&output));
        assert!(err(&output).contains("no space left"), "{}", err(&output));
        assert!(!fault.exists(), "{what}");
        assert_eq!(record(&run, 1)[..before.len()], before);
        assert_eq!(checks(&run), 1, "{what}");
    }
    join(&run, &SEARCH, 5);
    assert_eq!(checks(&run), 7);
    assert!(!run.dir.join("joins/2").exists());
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
    // The work that holds the first one's is checked before it. The second one's conflicted with
    // both, and fits without them.
    let failed = "(1 commit): the check passed without it and failed with it (2 of 2 each)";
    let (first, built) = (
        format!("\n  parser {failed}"),
        format!("\n  docs {failed}; it is built on parser"),
    );
    let again = "; on the second try it conflicts in same.rs (also changed by rival), so it was not checked there\n";
    for work in [&first, &built] {
        assert!(text.contains(&format!("{work}{again}")), "{text}");
    }
    assert!(text.ends_with(CONFLICTED), "{text}");
    adds_up(&text, 3);

    let only = [&search[..], &["--skip", "rival"]].concat();
    let output = run.join_run(RUN, &[&only[..], &["--yes"]].concat());
    let text = out(&output);
    assert_eq!(output.status.code(), Some(1), "{}", err(&output));
    let start = "No agent's work could be joined, so no branch was made.\n";
    assert!(text.starts_with(start), "{text}");
    for work in [&first, &built] {
        assert!(text.contains(&format!("{work}\n")), "{text}");
    }
    adds_up(&text, 3);
    // Asked again, it tells the same and checks nothing.
    assert_eq!(join(&run, &only, 1), text);
    assert!(!run.dir.join("joins/3").exists());
}
