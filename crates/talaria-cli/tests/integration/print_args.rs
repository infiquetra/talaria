//! The headless command line: forms, print-only options, and refusals.

use std::fs;
use std::net::TcpListener;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, Output};
use std::time::Duration;

use clap::Parser;
use talaria_cli::args::{Cli, validate_print_options};

use crate::support;

fn parse(args: &[&str]) -> Cli {
    Cli::try_parse_from(args).expect("the form parses")
}

#[test]
fn print_forms_parse() {
    for args in [
        ["talaria", "-p", "hello"].as_slice(),
        ["talaria", "--print", "hello"].as_slice(),
        ["talaria", "-p"].as_slice(),
        ["talaria", "-p", "hi", "--output-format", "json"].as_slice(),
        ["talaria", "-p", "hi", "--output-format", "text"].as_slice(),
        ["talaria", "-p", "hi", "--timeout", "30"].as_slice(),
        ["talaria", "-p", "-c", "hello"].as_slice(),
        ["talaria", "-p", "--resume", "local-session-1", "hello"].as_slice(),
        [
            "talaria",
            "-p",
            "--model",
            "m",
            "--provider",
            "p",
            "--effort",
            "high",
            "hi",
        ]
        .as_slice(),
        [
            "talaria",
            "-p",
            "--profile",
            "fixture",
            "--no-ensure",
            "--record",
            "rec.jsonl",
            "hi",
        ]
        .as_slice(),
    ] {
        let cli = parse(args);
        assert!(cli.print, "{args:?}");
        validate_print_options(&cli).expect("a valid form");
    }
}

#[test]
fn print_only_options_need_print() {
    for (args, option) in [
        (
            ["talaria", "hello"].as_slice(),
            "a prompt on the command line",
        ),
        (
            ["talaria", "--output-format", "json"].as_slice(),
            "--output-format",
        ),
        (["talaria", "--timeout", "5"].as_slice(), "--timeout"),
        (
            ["talaria", "--budget-tokens", "5"].as_slice(),
            "--budget-tokens",
        ),
    ] {
        let cli = parse(args);
        let error = validate_print_options(&cli).expect_err("needs -p");
        assert_eq!(error.what, format!("{option} only works with -p."));
        assert_eq!(error.next_step, format!("Add -p, or drop {option}."));
    }
}

#[test]
fn print_refusals_exit_2() {
    // Bare --resume under -p needs an id.
    let cli = parse(&["talaria", "-p", "--resume"]);
    let error = validate_print_options(&cli).expect_err("resume needs an id");
    assert_eq!(error.what, "talaria -p needs a session id after --resume.");
    let cli = parse(&["talaria", "-p", "--output-format", "stream-json", "hi"]);
    validate_print_options(&cli).expect("stream-json accepted");
    let cli = parse(&["talaria", "-p", "--output-format", "yaml", "hi"]);
    let error = validate_print_options(&cli).expect_err("bad output format");
    assert_eq!(
        error.what,
        "--output-format takes text, json or stream-json."
    );
    assert_eq!(error.next_step, "Pick one of those values.");
    // Other bad formats and timeouts are refused too.
    for args in [
        ["talaria", "-p", "--output-format", "yaml", "hi"].as_slice(),
        ["talaria", "-p", "--timeout", "0", "hi"].as_slice(),
        ["talaria", "-p", "--timeout", "99999", "hi"].as_slice(),
        ["talaria", "-p", "--timeout", "soon", "hi"].as_slice(),
        ["talaria", "-p", "--timeout", "-5", "hi"].as_slice(),
    ] {
        let cli = parse(args);
        validate_print_options(&cli).expect_err("a bad value");
    }
}

fn isolated_talaria(args: &[&str], home: &Path) -> Command {
    let mut cmd = support::talaria(args, home);
    cmd.env("PATH", home.join("empty-path"));
    cmd
}

fn assert_usage(output: Output, expected: &[&str], args: &[&str]) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{args:?}: {stderr}");
    assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
    assert!(
        expected.iter().all(|word| stderr.contains(word)),
        "{args:?}: expected {expected:?}, got {stderr}"
    );
}

#[test]
fn budget_is_positive_in_every_print_format() {
    let home = tempfile::tempdir().unwrap();
    for format in ["text", "json", "stream-json"] {
        let args = [
            "-p",
            "hi",
            "--output-format",
            format,
            "--budget-tokens",
            "0",
        ];
        assert_usage(
            support::captured(
                isolated_talaria(&args, home.path()),
                Duration::from_secs(10),
            ),
            &["--budget-tokens", "positive"],
            &args,
        );
        for target in [&["--local"][..], &["--remote", "work"]] {
            let args = [
                &["talaria"][..],
                target,
                &[
                    "-p",
                    "hi",
                    "--output-format",
                    format,
                    "--budget-tokens",
                    "18446744073709551615",
                ],
            ]
            .concat();
            validate_print_options(&parse(&args)).expect("a positive u64 budget works with print");
        }
    }
    for value in ["-1", "1.5", "18446744073709551616"] {
        let args = ["-p", "hi", "--budget-tokens", value];
        assert_usage(
            support::captured(
                isolated_talaria(&args, home.path()),
                Duration::from_secs(10),
            ),
            &["--budget-tokens", "positive"],
            &args,
        );
    }
}

#[test]
fn budget_exit_5_is_reserved_for_print_and_stream_budget_exhaustion() {
    let exits = include_str!("../../../../docs/formats/exit-codes.md");
    for command in ["print", "stream", "background"] {
        let prefix = format!("| `{command}` | 5 |");
        let entries: Vec<_> = exits
            .lines()
            .filter(|line| line.starts_with(&prefix))
            .collect();
        if command == "background" {
            assert!(entries.is_empty(), "exit 5 conflicts with {entries:?}");
        } else {
            assert_eq!(entries.len(), 1, "exit 5 for {command}: {entries:?}");
            assert!(entries[0].contains("budget"), "{}", entries[0]);
        }
    }
}

#[test]
fn print_usage_errors_precede_local_and_remote_startup() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".talaria");
    fs::create_dir(&config).unwrap();
    fs::create_dir(home.path().join("directory.json")).unwrap();
    fs::write(home.path().join("broken.json"), "{").unwrap();
    fs::write(home.path().join("invalid.json"), r#"{"type":7}"#).unwrap();
    fs::write(home.path().join("schema.json"), r#"{"type":"object"}"#).unwrap();

    let local = UnixListener::bind(home.path().join("gateway.sock")).unwrap();
    local.set_nonblocking(true).unwrap();
    let remote = TcpListener::bind("127.0.0.1:0").unwrap();
    remote.set_nonblocking(true).unwrap();
    fs::write(
        config.join("remotes.toml"),
        format!(
            "[remotes.work]\nurl = 'http://{}'\n",
            remote.local_addr().unwrap()
        ),
    )
    .unwrap();
    fs::write(
        config.join("config.toml"),
        "[hermes]\ndefault_remote = 'work'\n",
    )
    .unwrap();

    for (args, expected) in [
        (
            ["-p", "hi", "--json-schema", "missing.json"].as_slice(),
            ["--json-schema", "missing.json"].as_slice(),
        ),
        (
            &["-p", "hi", "--json-schema", "directory.json"],
            &["--json-schema", "directory.json"],
        ),
        (
            &["-p", "hi", "--json-schema", "broken.json"],
            &["--json-schema", "broken.json"],
        ),
        (
            &["-p", "hi", "--json-schema", "invalid.json"],
            &["--json-schema", "invalid.json"],
        ),
        (
            &[
                "-p",
                "hi",
                "--output-format",
                "stream-json",
                "--json-schema",
                "schema.json",
            ],
            &["--json-schema", "stream-json"],
        ),
        (
            &["--bg", "hi", "--json-schema", "schema.json"],
            &["--json-schema", "--bg"],
        ),
        (
            &["-p", "hi", "--budget-tokens", "0"],
            &["--budget-tokens", "positive"],
        ),
        (
            &["--bg", "hi", "--budget-tokens", "5"],
            &["--budget-tokens", "only works with -p"],
        ),
    ] {
        for target in [&["--local"][..], &["--remote", "work"], &[]] {
            let args = [target, args].concat();
            let mut cmd = isolated_talaria(&args, home.path());
            if target != ["--local"] {
                cmd.env_remove("HERMES_HOME");
            }
            assert_usage(
                support::captured(cmd, Duration::from_secs(10)),
                expected,
                &args,
            );
            assert_eq!(
                local.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock,
                "{args:?}"
            );
            assert_eq!(
                remote.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock,
                "{args:?}"
            );
        }
    }
}

#[test]
fn schema_and_no_correction_require_print() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("schema.json"), r#"{"type":"object"}"#).unwrap();
    for (args, expected) in [
        (["--json-schema", "schema.json"].as_slice(), "--json-schema"),
        (&["--no-correction"], "--no-correction"),
        (&["--bg", "hi", "--no-correction"], "--no-correction"),
    ] {
        assert_usage(
            support::captured(isolated_talaria(args, home.path()), Duration::from_secs(10)),
            &[expected, "only works with -p"],
            args,
        );
    }
}

#[test]
fn schema_preflight_takes_precedence_over_a_missing_target() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("schema.json"), r#"{"type":"object"}"#).unwrap();
    let run = |file: &str| {
        let args = [
            "-p",
            "hi",
            "--output-format",
            "json",
            "--no-correction",
            "--json-schema",
            file,
        ];
        support::captured(
            isolated_talaria(&args, home.path()),
            Duration::from_secs(10),
        )
    };

    let invalid = run("missing.json");
    let stderr = String::from_utf8_lossy(&invalid.stderr);
    assert_eq!(invalid.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("missing.json"), "{stderr}");
    assert!(invalid.stdout.is_empty());

    let valid = run("schema.json");
    assert_eq!(valid.status.code(), Some(4), "{valid:?}");
    let result: serde_json::Value = serde_json::from_slice(&valid.stdout).unwrap();
    assert_eq!(result["status"], "not_started");
}

#[test]
fn schema_file_controls_the_answer_printed_by_the_binary() {
    use crate::mock_gateway::{HeadlessScenario, StandaloneGateway};

    for (kind, code) in [("integer", 0), ("object", 1)] {
        let home = tempfile::tempdir().unwrap();
        let gateway = StandaloneGateway::start(home.path());
        gateway.configure_headless(HeadlessScenario::Complete);
        fs::write(
            home.path().join("answer.json"),
            format!(r#"{{"type":"{kind}"}}"#),
        )
        .unwrap();
        let args = [
            "-p",
            "answer",
            "--json-schema",
            "answer.json",
            "--no-correction",
            "--output-format",
            "json",
        ];
        let output = support::captured(
            isolated_talaria(&args, home.path()),
            Duration::from_secs(10),
        );
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        assert_eq!(gateway.requests("prompt.submit").len(), 1);
        let line: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(line["text"], "5555");
        if code == 0 {
            assert_eq!(line["structured"], 5555);
        } else {
            assert!(line["structured"].is_null());
            assert!(!line["schema_errors"].as_array().unwrap().is_empty());
        }
    }
}

#[test]
fn schema_file_is_not_needed_to_show_print_help() {
    let home = tempfile::tempdir().unwrap();
    let args = ["-p", "--json-schema", "missing.json", "--help"];
    let output = support::captured(
        isolated_talaria(&args, home.path()),
        Duration::from_secs(10),
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("--json-schema <FILE>"));
    assert!(help.contains("--no-correction"));
    assert!(help.contains("--budget-tokens <N>"));
    assert!(help.contains("5 token budget exhausted"));
}
