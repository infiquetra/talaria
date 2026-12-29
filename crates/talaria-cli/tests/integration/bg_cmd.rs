//! Command-line background launch. Step 0 exits 0 and writes nothing.

use crate::support;

use std::io::Read;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use support::talaria;

fn invoke(home: &Path, args: &[&str], stdin: Option<&[u8]>, limit: Duration) -> Output {
    let mut command = talaria(args, home);
    if stdin.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.spawn().expect("spawn talaria");
    if let Some(bytes) = stdin {
        let owned = bytes.to_vec();
        let mut pipe = child.stdin.take().expect("stdin");
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = pipe.write_all(&owned);
        });
    }
    let mut stdout = child.stdout.take().expect("stdout");
    let mut stderr = child.stderr.take().expect("stderr");
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let _ = stdout.read_to_end(&mut out);
        let _ = stderr.read_to_end(&mut err);
        (out, err)
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("try_wait") {
            break status;
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            break child.wait().expect("wait");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let (out, err) = reader.join().unwrap_or_default();
    Output {
        status,
        stdout: out,
        stderr: err,
    }
}

fn usage(what: &str, next: &str) -> String {
    format!("talaria: {what}\nNext step: {next}\n")
}

fn help_usage(what: &str) -> String {
    usage(what, "Run talaria --help.")
}

struct Expect {
    name: &'static str,
    args: Vec<String>,
    stdin: Option<Vec<u8>>,
    code: i32,
    stderr: String,
    stdout_has: Option<String>,
}

fn check(home: &Path, expect: &Expect) {
    let args: Vec<&str> = expect.args.iter().map(String::as_str).collect();
    let output = invoke(home, &args, expect.stdin.as_deref(), Duration::from_secs(3));
    let code = output.status.code();
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let code_ok = code == Some(expect.code);
    let err_ok = expect.stderr.is_empty() || stderr.contains(&expect.stderr);
    let out_ok = expect
        .stdout_has
        .as_ref()
        .is_none_or(|needle| stdout.contains(needle));
    assert!(
        code_ok && err_ok && out_ok,
        "{}: expected exit {} got {:?} stderr {:?} stdout {:?}",
        expect.name,
        expect.code,
        code,
        stderr.as_ref(),
        stdout.as_ref()
    );
}

fn prompt_and_flag_cases(prompt: &str) -> Vec<Expect> {
    vec![
        Expect {
            name: "no prompt",
            args: vec!["--bg".to_owned()],
            stdin: None,
            code: 2,
            stderr: help_usage(
                "talaria --bg needs a prompt: pass it as an argument or on standard input.",
            ),
            stdout_has: None,
        },
        Expect {
            name: "whitespace prompt",
            args: vec!["--bg".to_owned(), "   ".to_owned()],
            stdin: None,
            code: 2,
            stderr: help_usage(
                "talaria --bg needs a prompt: pass it as an argument or on standard input.",
            ),
            stdout_has: None,
        },
        Expect {
            name: "bg with print",
            args: vec!["--bg".to_owned(), "-p".to_owned(), prompt.to_owned()],
            stdin: None,
            code: 2,
            stderr: help_usage("talaria --bg cannot be combined with -p."),
            stdout_has: None,
        },
        Expect {
            name: "bg with continue",
            args: vec!["--bg".to_owned(), "-c".to_owned(), prompt.to_owned()],
            stdin: None,
            code: 2,
            stderr: help_usage(
                "talaria --bg starts a new session; it cannot be combined with -c or --resume.",
            ),
            stdout_has: None,
        },
        Expect {
            name: "bg with resume",
            args: vec!["--bg".to_owned(), "--resume".to_owned(), prompt.to_owned()],
            stdin: None,
            code: 2,
            stderr: help_usage(
                "talaria --bg starts a new session; it cannot be combined with -c or --resume.",
            ),
            stdout_has: None,
        },
        // Without `--bg` a worktree launch is interactive, and that takes no prompt.
        Expect {
            name: "worktree without bg, with a prompt",
            args: vec!["--worktree".to_owned(), prompt.to_owned()],
            stdin: None,
            code: 2,
            stderr: usage(
                "a prompt on the command line only works with -p.",
                "Add -p, or drop a prompt on the command line.",
            ),
            stdout_has: None,
        },
        Expect {
            name: "name without worktree",
            args: vec![
                "--bg".to_owned(),
                "--name".to_owned(),
                "fix".to_owned(),
                prompt.to_owned(),
            ],
            stdin: None,
            code: 2,
            stderr: help_usage("talaria --name needs --worktree."),
            stdout_has: None,
        },
    ]
}

fn name_and_effort_cases(prompt: &str) -> Vec<Expect> {
    vec![
        Expect {
            name: "name dashes",
            args: vec![
                "--bg".to_owned(),
                "--worktree".to_owned(),
                "--name=--".to_owned(),
                prompt.to_owned(),
            ],
            stdin: None,
            code: 2,
            stderr: help_usage("talaria --name needs at least one ASCII letter or digit."),
            stdout_has: None,
        },
        Expect {
            name: "name marks",
            args: vec![
                "--bg".to_owned(),
                "--worktree".to_owned(),
                "--name".to_owned(),
                "!!".to_owned(),
                prompt.to_owned(),
            ],
            stdin: None,
            code: 2,
            stderr: help_usage("talaria --name needs at least one ASCII letter or digit."),
            stdout_has: None,
        },
        Expect {
            name: "name accent",
            args: vec![
                "--bg".to_owned(),
                "--worktree".to_owned(),
                "--name".to_owned(),
                "é".to_owned(),
                prompt.to_owned(),
            ],
            stdin: None,
            code: 2,
            stderr: help_usage("talaria --name needs at least one ASCII letter or digit."),
            stdout_has: None,
        },
        Expect {
            name: "name spaces",
            args: vec![
                "--bg".to_owned(),
                "--worktree".to_owned(),
                "--name".to_owned(),
                "   ".to_owned(),
                prompt.to_owned(),
            ],
            stdin: None,
            code: 2,
            stderr: help_usage("talaria --name needs at least one ASCII letter or digit."),
            stdout_has: None,
        },
        Expect {
            name: "timeout with bg",
            args: vec![
                "--bg".to_owned(),
                "--timeout".to_owned(),
                "5".to_owned(),
                prompt.to_owned(),
            ],
            stdin: None,
            code: 2,
            stderr: help_usage("--timeout only works with -p."),
            stdout_has: None,
        },
        Expect {
            name: "unknown effort",
            args: vec![
                "--bg".to_owned(),
                "--effort".to_owned(),
                "hgih".to_owned(),
                prompt.to_owned(),
            ],
            stdin: None,
            code: 2,
            stderr: usage(
                "--effort must be one of none, minimal, low, medium, high, xhigh, max, ultra (got hgih).",
                "Pick one of those values.",
            ),
            stdout_has: None,
        },
    ]
}

#[test]
fn usage_errors() {
    let home = tempfile::tempdir().expect("home");
    let prompt = "hello";
    let flags = prompt_and_flag_cases(prompt);
    let names = name_and_effort_cases(prompt);
    for case in flags.iter().chain(names.iter()) {
        check(home.path(), case);
    }

    let recording = home.path().join("taken-recording");
    std::fs::write(&recording, "taken").expect("recording");
    check(
        home.path(),
        &Expect {
            name: "record exists",
            args: vec![
                "--bg".to_owned(),
                "--record".to_owned(),
                "taken-recording".to_owned(),
                prompt.to_owned(),
            ],
            stdin: None,
            code: 1,
            stderr: usage(
                "the recording file already exists.",
                "Choose a new path for --record.",
            ),
            stdout_has: None,
        },
    );
    check(
        home.path(),
        &Expect {
            name: "blank model",
            args: vec![
                "--bg".to_owned(),
                "--model".to_owned(),
                String::new(),
                prompt.to_owned(),
            ],
            stdin: None,
            code: 2,
            stderr: "the value is empty".to_owned(),
            stdout_has: None,
        },
    );

    let mut big = vec![b'a'; 1_048_577];
    big.push(b'\n');
    check(
        home.path(),
        &Expect {
            name: "prompt over 1 MiB",
            args: vec!["--bg".to_owned()],
            stdin: Some(big),
            code: 2,
            stderr: help_usage("talaria --bg: the prompt is larger than 1 MiB."),
            stdout_has: None,
        },
    );
    check(
        home.path(),
        &Expect {
            name: "stdin not utf-8",
            args: vec!["--bg".to_owned()],
            stdin: Some(vec![0xff, 0xfe]),
            code: 2,
            stderr: help_usage("talaria --bg: standard input is not valid UTF-8."),
            stdout_has: None,
        },
    );
}

#[test]
fn exit_codes_and_messages_against_mock() {
    let home = tempfile::tempdir().expect("home");
    let gateway = mock_gateway_start(home.path());
    let cases = [
        (
            4001_i64,
            "session.create",
            4,
            "Hermes refused to create the session",
        ),
        (
            -32601,
            "session.create",
            4,
            "this Hermes gateway does not know session.create",
        ),
        (
            5001,
            "session.create",
            4,
            "Hermes did not confirm that the session was created",
        ),
        (
            5001,
            "prompt.submit",
            1,
            "the prompt may have started, but the reply from Hermes was lost",
        ),
    ];
    for (code, method, exit, text) in cases {
        gateway.set_behavior("session.create", Behavior::Normal);
        gateway.set_behavior("prompt.submit", Behavior::Normal);
        gateway.set_behavior(
            method,
            Behavior::FailCode {
                code,
                message: "refused".to_owned(),
                reason: Some("invalid_params".to_owned()),
            },
        );
        let output = invoke(
            home.path(),
            &[
                "--bg",
                "--profile",
                "fixture",
                "--output-format",
                "json",
                "hello",
            ],
            None,
            Duration::from_secs(3),
        );
        assert_eq!(
            output.status.code(),
            Some(exit),
            "{method} {code}: expected exit {exit}, got {:?}",
            output.status.code()
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(text),
            "{method} {code}: missing refusal text"
        );
    }
}

#[test]
fn prompt_from_standard_input() {
    let home = tempfile::tempdir().expect("home");
    let _gateway = mock_gateway_start(home.path());
    let output = invoke(
        home.path(),
        &["--bg", "--output-format", "json"],
        Some(b"hello from stdin"),
        Duration::from_secs(3),
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("\"status\":\"launched\""),
        "stdout missing launched status"
    );
    let both = invoke(
        home.path(),
        &["--bg", "--output-format", "json", "from the argument"],
        Some(b"from stdin"),
        Duration::from_secs(3),
    );
    let text = String::from_utf8_lossy(&both.stdout);
    assert!(text.contains("\"status\":\"launched\""));
}

#[test]
fn signal_before_submit_rolls_back() {
    let home = tempfile::tempdir().expect("home");
    let gateway = mock_gateway_start(home.path());
    gateway.hold("session.create");
    let mut command = talaria(&["--bg", "--profile", "fixture", "hello"], home.path());
    let mut child = command.spawn().expect("spawn");
    assert!(
        gateway.wait_for_method("session.create").is_some(),
        "the create never reached the gateway"
    );
    let _ = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status();
    // Give the signal time to reach the command before the held reply is let go.
    std::thread::sleep(Duration::from_millis(100));
    gateway.release("session.create");
    let status = child.wait().expect("wait");
    assert_eq!(
        status.code(),
        Some(130),
        "expected exit 130, got {status:?}"
    );
    let detaches = gateway.requests("session.detach");
    let abandoned = detaches
        .iter()
        .any(|frame| frame.params["end_reason"] == "launch_abandoned");
    assert!(abandoned, "missing launch_abandoned detach");
    assert!(gateway.requests("prompt.submit").is_empty());
}

#[test]
#[allow(unexpected_cfgs, reason = "cargo-llvm-cov defines the coverage cfg")]
fn launch_time_budget() {
    let home = tempfile::tempdir().expect("home");
    let _gateway = mock_gateway_start(home.path());
    let output = invoke(
        home.path(),
        &[
            "--bg",
            "--profile",
            "fixture",
            "--output-format",
            "json",
            "hello",
        ],
        None,
        Duration::from_secs(3),
    );
    assert!(output.status.success(), "warm launch failed: {output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("\"status\":\"launched\""),
        "stdout missing launched status"
    );
    let budget = Duration::from_millis(300);
    let mut best = Duration::MAX;
    // The best of up to five rounds. A busy machine can spoil a round; launches that are too
    // slow spoil every one.
    for _ in 0..5 {
        let mut samples = Vec::new();
        for _ in 0..20 {
            let started = Instant::now();
            let output = invoke(
                home.path(),
                &[
                    "--bg",
                    "--profile",
                    "fixture",
                    "--output-format",
                    "json",
                    "hello",
                ],
                None,
                Duration::from_secs(3),
            );
            samples.push(started.elapsed());
            assert!(output.status.success(), "sample launch failed: {output:?}");
            assert!(
                String::from_utf8_lossy(&output.stdout).contains("\"status\":\"launched\""),
                "sample missing launched status: {output:?}"
            );
        }
        samples.sort();
        best = best.min(samples[18]);
        if best <= budget {
            break;
        }
    }
    // Instrumented exits include profile writes; every launch still has a bounded wait.
    // Measure the unchanged process-exit budget with the ordinary executable.
    if !cfg!(coverage) {
        assert!(best <= budget, "p95 {best:?}");
    }
}

// The mock lives in the application crate's test support. This binary includes it by path so the
// command is pointed at a gateway that records frames.
use crate::mock_gateway as gateway;

use gateway::{Behavior, Fixture, StandaloneGateway, fixture_events};

fn mock_gateway_start(home: &Path) -> StandaloneGateway {
    StandaloneGateway::start(home)
}

// ---------------------------------------------------------------------------------------------
// Worktree launches against a real repository: `--bg -w`, and `-w` alone, which is interactive.
// ---------------------------------------------------------------------------------------------

// The live background tests keep their own private copy of the same fixture.
#[allow(clippy::duplicate_mod)]
#[path = "../../../talaria-app/tests/support/git_fixture.rs"]
mod git_fixture;

use git_fixture::GitRepo;
use support::{Launch, Terminal};

const COMPOSER_ROW: &str = "Type a message";
/// Wide enough that a temporary folder's long path stays on one row.
const WIDE: (u16, u16) = (40, 240);

/// One value of the tree's record in the repository's git config, when it is set.
fn record_value(repo: &GitRepo, branch: &str, name: &str) -> Option<String> {
    let key = format!("branch.{branch}.talaria-{name}");
    let output = repo.run(&repo.repo, &["config", "--local", "--get", &key]);
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn tree_names(repo: &GitRepo) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(repo.repo.join(".worktrees"))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn branch_exists(repo: &GitRepo, branch: &str) -> bool {
    let reference = format!("refs/heads/{branch}");
    repo.run(
        &repo.repo,
        &["rev-parse", "--verify", "--quiet", &reference],
    )
    .status
    .success()
}

fn interactive_worktree(home: &Path, repo: &GitRepo, extra: &[&str]) -> Terminal {
    let mut args = vec!["-w", "--no-ensure", "--profile", "fixture"];
    args.extend_from_slice(extra);
    Launch::new(home)
        .cwd(&repo.repo)
        .args(&args)
        .size(WIDE.0, WIDE.1)
        .spawn()
}

#[test]
fn bg_worktree_is_unchanged() {
    let home = tempfile::tempdir().expect("home");
    let gateway = mock_gateway_start(home.path());
    let repo = GitRepo::new();
    let mut command = talaria(
        &[
            "--bg",
            "--worktree",
            "--name",
            "fix",
            "--profile",
            "fixture",
            "--output-format",
            "json",
            "hello",
        ],
        home.path(),
    );
    command.current_dir(&repo.repo);
    let output = support::captured(command, Duration::from_secs(20));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stdout}\n{stderr}");
    let result: serde_json::Value = serde_json::from_str(stdout.trim()).expect("one JSON line");
    let tree = repo.repo.join(".worktrees/talaria-fix");
    assert_eq!(result["status"], "launched", "{result}");
    assert_eq!(result["cwd"], tree.to_string_lossy().as_ref(), "{result}");
    assert_eq!(result["worktree"]["branch"], "talaria/fix", "{result}");
    assert_eq!(result["worktree"]["base_commit"], repo.origin_main.as_str());
    let creates = gateway.requests("session.create");
    assert_eq!(creates.len(), 1, "{creates:?}");
    assert_eq!(creates[0].params["cwd"], tree.to_string_lossy().as_ref());
    assert_eq!(gateway.requests("prompt.submit").len(), 1);
    assert_eq!(
        record_value(&repo, "talaria/fix", "session").as_deref(),
        result["session_id"].as_str()
    );
    assert!(tree.is_dir());

    // Outside a repository the launch is refused as before, and the session is never created.
    let outside = talaria(
        &["--bg", "--worktree", "--profile", "fixture", "hello"],
        home.path(),
    );
    let refused = support::captured(outside, Duration::from_secs(20));
    let refusal = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(4), "{refusal}");
    assert!(
        refusal.contains("is not inside a git repository.")
            && refusal.contains(
                "Next step: Run talaria --bg without --worktree, or start it from inside a \
                 repository."
            ),
        "{refusal}"
    );
    assert_eq!(gateway.requests("session.create").len(), 1);
}

/// Put one commit on `origin` under `reference`.
fn publish(repo: &GitRepo, reference: &str) -> String {
    let other = repo.path().join("other");
    repo.ok(&other, &["push", "origin", &format!("HEAD:{reference}")]);
    repo.ok(&other, &["rev-parse", "HEAD"])
}

/// The gateway says that the commands of a new session run at `place`.
fn runs_at(gateway: &StandaloneGateway, place: &str) {
    let mut snapshot = gateway::recorded_create_snapshot();
    snapshot["info"]["terminal_backend"] = serde_json::json!(place);
    gateway.set_create_template(snapshot);
}

#[test]
fn a_background_session_starts_from_a_pull_request_and_says_what_that_means() {
    let home = tempfile::tempdir().expect("home");
    let gateway = mock_gateway_start(home.path());
    runs_at(&gateway, "ssh");
    let repo = GitRepo::new();
    let head = publish(&repo, "refs/pull/7/head");
    std::fs::write(repo.repo.join(".env"), "KEY=1").expect("a file");
    std::fs::write(repo.repo.join(".worktreeinclude"), ".env\n").expect("a list");
    let start = |base: &str, prompt: &str| {
        let mut command = talaria(
            &[
                "--bg",
                "-w",
                "--base",
                base,
                "--name",
                "fix",
                "--profile",
                "fixture",
                prompt,
            ],
            home.path(),
        );
        command.current_dir(&repo.repo);
        let output = support::captured(command, Duration::from_secs(20));
        let text = [&output.stdout[..], &output.stderr[..]].concat();
        (
            output.status.code(),
            String::from_utf8_lossy(&text).into_owned(),
        )
    };
    let (code, text) = start("#8", "hello");
    assert_eq!(code, Some(4), "{text}");
    assert!(text.contains("could not fetch pull request #8"), "{text}");
    assert!(tree_names(&repo).is_empty(), "{:?}", tree_names(&repo));
    assert!(gateway.requests("session.create").is_empty());

    let (code, text) = start("#7", "hello");
    assert_eq!(code, Some(0), "{text}");
    let tree = repo.repo.join(".worktrees/talaria-fix");
    assert_eq!(repo.ok(&tree, &["rev-parse", "HEAD"]), head);
    assert!(!tree.join(".env").exists());
    for part in [
        "branch talaria/fix from pull request #7",
        "somebody else's code",
        "instruction files steer the agent",
        "over ssh and do not reach this worktree",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert_eq!(gateway.requests("prompt.submit").len(), 1);
}

#[test]
fn an_interactive_session_names_the_pull_request_and_the_place_of_its_commands() {
    let home = tempfile::tempdir().expect("home");
    let gateway = mock_gateway_start(home.path());
    runs_at(&gateway, "docker");
    let repo = GitRepo::new();
    publish(&repo, "refs/pull/7/head");
    let mut terminal = interactive_worktree(home.path(), &repo, &["--name", "fix", "--base", "#7"]);
    for part in [
        "with somebody else's code from pull request #7.",
        "in a Docker container and may not reach this worktree",
        "terminal.docker_mount_cwd_to_workspace",
    ] {
        assert!(
            terminal.wait_for_text(part, Duration::from_secs(20)),
            "{part}:\n{}",
            terminal.screen_text()
        );
    }
    terminal.type_line("/quit");
    let screen = terminal.finish(Duration::from_secs(10));
    assert!(
        screen
            .text
            .contains("no commits that pull request #7 does not have"),
        "{}",
        screen.text
    );
}

#[test]
fn worktree_alone_opens_an_interactive_session_in_a_new_tree() {
    let home = tempfile::tempdir().expect("home");
    let gateway = mock_gateway_start(home.path());
    gateway.replay_after("prompt.submit", fixture_events(Fixture::PlainAnswer));
    let repo = GitRepo::new();
    let tree = repo.repo.join(".worktrees/talaria-fix");
    let shown = tree.to_string_lossy().into_owned();

    let mut terminal = interactive_worktree(home.path(), &repo, &["--name", "fix"]);
    let notice = format!("This session works in the new worktree {shown} on branch talaria/fix.");
    assert!(
        terminal.wait_for_text(&notice, Duration::from_secs(20)),
        "no notice confirms the tree:\n{}",
        terminal.screen_text()
    );
    let text = terminal.screen_text();
    assert!(
        text.contains("Folders listed in .worktreeinclude are shared with the main checkout"),
        "{text}"
    );
    // Before Hermes confirmed the folder the screen only said what was being opened.
    let opening = format!("Opening a session in the new worktree {shown} on branch talaria/fix.");
    match (text.find(&opening), text.find(&notice)) {
        (Some(opening), Some(confirmed)) => assert!(opening < confirmed, "{text}"),
        _ => panic!("the opening notice is missing:\n{text}"),
    }
    let create = gateway
        .wait_request("session.create", 0, Duration::from_secs(5))
        .unwrap_or_else(|| panic!("no session was created:\n{}", terminal.screen_text()));
    assert_eq!(create.params["cwd"], shown.as_str());

    terminal.type_line("What files are in this directory?");
    assert!(
        terminal.wait_for_text("pong", Duration::from_secs(5)),
        "the answer never reached the screen:\n{}",
        terminal.screen_text()
    );
    // Work the session left behind: the quit has to say so, and must not remove it.
    std::fs::write(tree.join("notes.txt"), "kept").expect("a file in the tree");
    terminal.type_line("/quit");
    let screen = terminal.finish(Duration::from_secs(10));
    assert_eq!(screen.exit_code, Some(0), "{}", screen.text);
    let lines: Vec<&str> = screen
        .text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    assert!(lines.len() >= 5, "{}", screen.text);
    assert_eq!(
        lines[lines.len() - 5..],
        [
            "Resume this session with:",
            "  talaria --resume stored-1 --profile fixture",
            "  talaria -c opens the newest session in this folder.",
            &format!("Worktree {shown} has uncommitted changes. Remove it with:"),
            &format!("  git worktree remove {shown}"),
        ],
        "{}",
        screen.text
    );
    assert!(!screen.text.contains('\u{1b}'), "{}", screen.text);
    assert_eq!(
        std::fs::read_to_string(tree.join("notes.txt"))
            .ok()
            .as_deref(),
        Some("kept")
    );
    assert!(branch_exists(&repo, "talaria/fix"));
    assert_eq!(
        record_value(&repo, "talaria/fix", "session").as_deref(),
        Some("local-session-1")
    );
    assert_eq!(
        record_value(&repo, "talaria/fix", "profile").as_deref(),
        Some("fixture")
    );
    gateway.assert_no_violations();
}

#[test]
fn a_worktree_whose_session_cannot_be_created_is_removed() {
    let home = tempfile::tempdir().expect("home");
    let gateway = mock_gateway_start(home.path());
    gateway.set_behavior(
        "session.create",
        Behavior::FailCode {
            code: 4001,
            message: "refused".to_owned(),
            reason: Some("invalid_params".to_owned()),
        },
    );
    let repo = GitRepo::new();
    let tree = repo.repo.join(".worktrees/talaria-work");

    let terminal = interactive_worktree(home.path(), &repo, &[]);
    let screen = terminal.finish(Duration::from_secs(30));
    assert_eq!(screen.exit_code, Some(1), "{}", screen.text);
    assert_eq!(gateway.requests("session.create").len(), 1);
    let removed = format!(
        "No session started, so the new worktree {} was removed.",
        tree.display()
    );
    let lines: Vec<&str> = screen
        .text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    assert!(lines.len() >= 3, "{}", screen.text);
    let tail = &lines[lines.len() - 3..];
    assert_eq!(tail[0], removed, "{}", screen.text);
    assert!(tail[1].starts_with("talaria: "), "{}", screen.text);
    assert!(tail[2].starts_with("Next step: "), "{}", screen.text);
    assert!(!screen.text.contains(COMPOSER_ROW), "{}", screen.text);
    assert!(!tree.exists(), "the tree was left behind");
    assert!(tree_names(&repo).is_empty(), "{:?}", tree_names(&repo));
    assert!(!branch_exists(&repo, "talaria/work"));
    assert_eq!(record_value(&repo, "talaria/work", "path"), None);
}

#[test]
fn a_worktree_that_cannot_be_prepared_exits_1_without_opening_the_screen() {
    let home = tempfile::tempdir().expect("home");
    let gateway = mock_gateway_start(home.path());
    // The home folder is no repository.
    let terminal = Launch::new(home.path())
        .args(&["-w", "--no-ensure", "--profile", "fixture"])
        .size(WIDE.0, WIDE.1)
        .spawn();
    let screen = terminal.finish(Duration::from_secs(20));
    assert_eq!(screen.exit_code, Some(1), "{}", screen.text);
    assert!(
        screen.text.contains("is not inside a git repository."),
        "{}",
        screen.text
    );
    assert!(
        screen.text.contains(
            "Next step: Run talaria --bg without --worktree, or start it from inside a repository."
        ),
        "{}",
        screen.text
    );
    assert!(!screen.text.contains(COMPOSER_ROW), "{}", screen.text);
    assert!(!screen.text.contains("needs --bg"), "{}", screen.text);
    assert!(gateway.requests("session.create").is_empty());
    assert!(!home.path().join(".worktrees").exists());
}

/// A `git` for the front of `PATH` that touches `marker` and then waits when asked to fetch,
/// and is the real git for everything else.
fn waiting_fetch_git(dir: &Path, marker: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let found = Command::new("/usr/bin/which")
        .arg("git")
        .output()
        .expect("which");
    let real = String::from_utf8_lossy(&found.stdout).trim().to_owned();
    assert!(
        found.status.success() && !real.is_empty(),
        "git is not installed"
    );
    let body = format!(
        "#!/bin/sh\nfor arg in \"$@\"; do\n  if [ \"$arg\" = fetch ]; then\n    : > '{}'\n    \
         i=0\n    while [ $i -lt 300 ]; do sleep 0.1; i=$((i+1)); done\n    break\n  fi\ndone\n\
         exec '{real}' \"$@\"\n",
        marker.display()
    );
    let script = dir.join("git");
    std::fs::write(&script, body).expect("the stand-in git");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("mode");
}

#[test]
fn a_signal_while_the_worktree_is_prepared_leaves_no_tree() {
    let home = tempfile::tempdir().expect("home");
    let gateway = mock_gateway_start(home.path());
    let repo = GitRepo::new();
    let bin = tempfile::tempdir().expect("bin");
    let marker = bin.path().join("fetching");
    waiting_fetch_git(bin.path(), &marker);

    let mut terminal = Launch::new(home.path())
        .cwd(&repo.repo)
        .path_prefix(bin.path())
        .args(&["-w", "--no-ensure", "--profile", "fixture"])
        .size(WIDE.0, WIDE.1)
        .spawn();
    let waited = Instant::now();
    while !marker.exists() && waited.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(marker.exists(), "the launch never fetched");
    support::signal(terminal.pid(), "-TERM");
    let exit = terminal.wait_exit(Duration::from_secs(20));
    terminal.settle();
    let text = terminal.screen_text();
    assert_eq!(exit.code, Some(143), "{text}");
    assert!(
        text.contains("talaria: stopped before the session started; nothing was started."),
        "{text}"
    );
    assert!(!text.contains(COMPOSER_ROW), "{text}");
    assert!(tree_names(&repo).is_empty(), "{:?}", tree_names(&repo));
    assert!(!branch_exists(&repo, "talaria/work"));
    assert_eq!(record_value(&repo, "talaria/work", "path"), None);
    assert!(gateway.requests("session.create").is_empty());
}

/// A session Hermes did not put in the worktree is refused before anything typed can reach
/// it: exit 1, no prompt sent, the unused session closed, nothing recorded, the tree removed.
fn refused_outside_the_worktree(reports_main_checkout: bool) {
    let home = tempfile::tempdir().expect("home");
    let gateway = mock_gateway_start(home.path());
    let repo = GitRepo::new();
    let main = repo.repo.to_string_lossy().into_owned();
    gateway.report_create_cwd(reports_main_checkout.then_some(main.as_str()));
    // The prompt is typed while the create is still unanswered.
    gateway.hold("session.create");
    let tree = repo.repo.join(".worktrees/talaria-work");

    let mut terminal = interactive_worktree(home.path(), &repo, &[]);
    assert!(
        gateway
            .wait_request("session.create", 0, Duration::from_secs(20))
            .is_some(),
        "no session was asked for:\n{}",
        terminal.screen_text()
    );
    assert!(
        terminal.wait_for_text(COMPOSER_ROW, Duration::from_secs(10)),
        "{}",
        terminal.screen_text()
    );
    terminal.type_line("change the files");
    gateway.release("session.create");
    let exit = terminal.wait_exit(Duration::from_secs(15));
    terminal.settle();
    let text = terminal.screen_text();

    assert!(
        !exit.timed_out,
        "the session opened outside the tree:\n{text}"
    );
    assert_eq!(exit.code, Some(1), "{text}");
    assert!(
        gateway.requests("prompt.submit").is_empty(),
        "a prompt reached a session outside the tree:\n{text}"
    );
    let closed = gateway.requests("session.detach");
    assert_eq!(closed.len(), 1, "{closed:?}");
    assert_eq!(closed[0].params["end_reason"], "launch_abandoned");
    assert!(
        text.contains("talaria: Hermes did not confirm that the session works in the new worktree"),
        "{text}"
    );
    assert!(text.contains("so the session was not opened."), "{text}");
    assert!(
        text.contains(&format!(
            "No session started, so the new worktree {} was removed.",
            tree.display()
        )),
        "{text}"
    );
    assert!(
        !text.contains("This session works in the new worktree"),
        "{text}"
    );
    assert!(!tree.exists(), "the tree was left behind");
    assert!(tree_names(&repo).is_empty(), "{:?}", tree_names(&repo));
    assert!(!branch_exists(&repo, "talaria/work"));
    assert_eq!(record_value(&repo, "talaria/work", "path"), None);
    assert_eq!(record_value(&repo, "talaria/work", "session"), None);
    gateway.assert_no_violations();
}

#[test]
fn a_session_reported_in_the_main_checkout_is_refused_before_any_prompt() {
    refused_outside_the_worktree(true);
}

#[test]
fn a_session_reported_without_a_folder_is_refused_before_any_prompt() {
    refused_outside_the_worktree(false);
}

#[test]
fn a_signal_before_the_create_is_answered_keeps_the_worktree() {
    let home = tempfile::tempdir().expect("home");
    let gateway = mock_gateway_start(home.path());
    // The create reaches Hermes and its answer never comes back.
    gateway.set_behavior("session.create", Behavior::Silent);
    let repo = GitRepo::new();
    let tree = repo.repo.join(".worktrees/talaria-fix");

    let mut terminal = interactive_worktree(home.path(), &repo, &["--name", "fix"]);
    assert!(
        gateway
            .wait_request("session.create", 0, Duration::from_secs(20))
            .is_some(),
        "no session was asked for:\n{}",
        terminal.screen_text()
    );
    support::signal(terminal.pid(), "-TERM");
    let exit = terminal.wait_exit(Duration::from_secs(15));
    terminal.settle();
    let text = terminal.screen_text();

    assert_eq!(exit.code, Some(143), "{text}");
    assert!(
        text.contains(&format!(
            "Hermes may have created a session in the new worktree {}, so the worktree was kept.",
            tree.display()
        )),
        "{text}"
    );
    assert!(
        text.contains(&format!("  git worktree remove {}", tree.display())),
        "{text}"
    );
    assert!(!text.contains("No session started"), "{text}");
    assert!(tree.is_dir(), "a tree that may hold a session was removed");
    assert!(branch_exists(&repo, "talaria/fix"));
    // The record is still there, so the tree is still known as one Talaria made.
    assert_eq!(
        record_value(&repo, "talaria/fix", "path").as_deref(),
        Some(".worktrees/talaria-fix")
    );
    assert_eq!(record_value(&repo, "talaria/fix", "session"), None);
}

#[test]
fn a_worktree_launch_without_a_terminal_makes_no_tree() {
    let home = tempfile::tempdir().expect("home");
    let _gateway = mock_gateway_start(home.path());
    let repo = GitRepo::new();
    let mut command = talaria(&["-w", "--profile", "fixture"], home.path());
    command.current_dir(&repo.repo);
    let output = support::captured(command, Duration::from_secs(20));
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "talaria: a terminal is required on standard input and standard output.\n\
         Next step: Run it in a terminal pane, or use talaria -p \"<prompt>\" in scripts.\n"
    );
    assert!(output.stdout.is_empty());
    assert!(tree_names(&repo).is_empty(), "{:?}", tree_names(&repo));
    assert!(!branch_exists(&repo, "talaria/work"));
}
