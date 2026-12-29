use std::process::Command;

use clap::{CommandFactory, Parser};
use talaria_app::launch::{StartMode, parse_effort};
use talaria_cli::args::{Cli, validate_print_options};

fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
    Cli::try_parse_from(args)
}

#[test]
fn forms_defaults_and_refusals() {
    for args in [
        &["talaria", "--model", ""][..],
        &["talaria", "--model", " "],
        &["talaria", "--provider", ""],
        &["talaria", "--profile", ""],
        &["talaria", "--record", ""],
        &["talaria", "--record", "   "],
        &["talaria", "--resume", ""],
        &["talaria", "--resume", "  "],
        &["talaria", "--effort", ""],
        &["talaria", "-c", "--resume"],
        &["talaria", "--continue", "--resume", "local-session-1"],
    ] {
        assert!(parse(args).is_err(), "{args:?} must be a usage error");
    }

    let plain = parse(&["talaria"]).expect("no arguments");
    assert_eq!(plain.profile, None);
    assert!(!plain.local);
    assert!(plain.model.is_none());
    assert!(plain.provider.is_none());
    assert!(plain.effort.is_none());
    assert!(!plain.continue_session);
    assert!(plain.resume.is_none());
    assert!(!plain.no_ensure);
    let launch = plain.into_launch().expect("new session");
    assert_eq!(launch.mode, StartMode::New);
    assert_eq!(launch.profile, "default");
    assert!(launch.folder.is_absolute());

    let continued = parse(&[
        "talaria",
        "-c",
        "--model",
        "minimax-m3.1-flash",
        "--effort",
        "high",
    ])
    .expect("continue parses; the option clash is reported by the launch");
    let error = continued.into_launch().expect_err("new-session options");
    match error {
        talaria_app::launch::UsageError::NewSessionOptionsWithResume { given } => {
            assert_eq!(given, ["--model", "--effort"]);
        }
        other => panic!("expected the new-session option refusal, got {other:?}"),
    }

    let listed = parse(&["talaria", "--resume"]).expect("resume list");
    assert_eq!(listed.resume, Some(None));
    let listed = listed.into_launch().expect("list");
    assert_eq!(listed.mode, StartMode::Resume(None));

    let named = parse(&[
        "talaria",
        "--resume",
        " local-session-1 ",
        "--profile",
        "fixture",
    ])
    .expect("resume id");
    let named = named.into_launch().expect("resume");
    assert_eq!(
        named.mode,
        StartMode::Resume(Some("local-session-1".to_string()))
    );
    assert_eq!(named.profile, "fixture");
}

#[test]
fn effort_values_checked() {
    let levels = [
        "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
    ];
    for level in levels {
        let cli = parse(&["talaria", "--effort", level]).expect(level);
        assert_eq!(cli.effort.as_deref(), Some(level));
        assert_eq!(parse_effort(level).expect(level), level);
    }
    for refused in ["hgih", "HIGH", "false", "disabled", "High"] {
        let error = parse_effort(refused).expect_err(refused);
        let rendered = talaria_app::failure::LaunchFailure::from(error).render();
        let expected = format!(
            "talaria: --effort must be one of none, minimal, low, medium, high, xhigh, max, ultra (got {refused}).\n\
             Next step: Pick one of those values.\n"
        );
        assert_eq!(rendered, expected);
    }
}

#[test]
fn hyper_is_the_only_listed_workflow_flag_and_legacy_launchers_still_parse() {
    assert!(!parse(&["talaria"]).expect("plain").hivecode);
    for flag in ["--hyper", "--hivecode", "--ultracode"] {
        assert!(parse(&["talaria", flag]).expect(flag).hivecode);
    }
    let help = Cli::command().render_long_help().to_string();
    assert!(help.contains("--hyper"), "{help}");
    assert!(!help.to_lowercase().contains("hivecode"), "{help}");
    assert!(!help.to_lowercase().contains("ultracode"), "{help}");
}

#[test]
fn flags_help_and_neutralised_errors() {
    let help = Cli::command().render_long_help().to_string();
    for flag in [
        "--record",
        "--bench-replay",
        "--bench-speed",
        "--bench-report",
        "--no-ensure",
        "--effort",
    ] {
        assert!(help.contains(flag), "{flag} missing from help:\n{help}");
    }

    let sentence = "Resume a session by its identifier. `talaria -c` reopens the most recent session for this folder.";
    let trimmed = help.trim_end();
    assert!(
        trimmed.ends_with(sentence),
        "help does not end with the resume sentence:\n{trimmed}"
    );
    let head = trimmed
        .strip_suffix(sentence)
        .expect("help ends with the resume sentence")
        .trim_end();
    assert!(
        !head.ends_with(sentence),
        "the resume sentence appears twice at the end:\n{head}"
    );
    let collapsed = head.split_whitespace().collect::<Vec<_>>().join(" ");
    let copies = collapsed.matches(sentence).count();
    assert_eq!(
        copies, 1,
        "the resume sentence appears {copies} times beside --resume"
    );

    let coverage = crate::support::coverage_profile();
    let output = Command::new(env!("CARGO_BIN_EXE_talaria"))
        .arg("--bo\u{1b}[31mgus")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .envs(
            coverage
                .iter()
                .map(|profile| ("LLVM_PROFILE_FILE", profile)),
        )
        .output()
        .expect("spawn");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("--bo?[31mgus"), "{stderr}");
    assert_eq!(
        stderr
            .bytes()
            .filter(|byte| *byte < 0x20 && *byte != b'\n' && *byte != b'\t')
            .count(),
        0,
        "{stderr}"
    );
    assert!(stderr.contains('\n'), "{stderr}");

    let long = format!("--{}", "a".repeat(80));
    let long_output = Command::new(env!("CARGO_BIN_EXE_talaria"))
        .arg(&long)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .envs(
            coverage
                .iter()
                .map(|profile| ("LLVM_PROFILE_FILE", profile)),
        )
        .output()
        .expect("spawn");
    let long_err = String::from_utf8_lossy(&long_output.stderr);
    assert!(!long_err.contains(&"a".repeat(80)), "{long_err}");
    assert_eq!(long_output.status.code(), Some(2));

    let plain = parse(&["talaria"]).expect("plain");
    let _ = plain.into_launch().expect("still a stub");
}

const HELP_STEP: &str = "Run talaria --help.";
const WORKTREE_NEW_SESSION: &str =
    "talaria --worktree starts a new session; it cannot be combined with -c or --resume.";

#[test]
fn worktree_without_bg_is_an_interactive_launch() {
    for args in [
        &["talaria", "-w"][..],
        &["talaria", "--worktree"],
        &["talaria", "-w", "--name", "fix"],
        &["talaria", "-w", "--model", "minimax-m3.1-flash"],
    ] {
        let cli = parse(args).expect("the grammar takes it");
        assert_eq!(validate_print_options(&cli), Ok(()), "{args:?}");
        assert!(cli.worktree && !cli.bg && !cli.print, "{args:?}");
        let launch = cli.into_launch().expect("a launch");
        assert_eq!(launch.mode, StartMode::New, "{args:?}");
    }
}

#[test]
fn worktree_refuses_what_a_new_interactive_session_cannot_take() {
    let cases: [(&[&str], &str, &str); 8] = [
        (&["talaria", "-w", "-c"], WORKTREE_NEW_SESSION, HELP_STEP),
        (
            &["talaria", "-w", "--resume"],
            WORKTREE_NEW_SESSION,
            HELP_STEP,
        ),
        (
            &["talaria", "-w", "--resume", "local-session-1"],
            WORKTREE_NEW_SESSION,
            HELP_STEP,
        ),
        (
            &["talaria", "-w", "-p", "hello"],
            "talaria --worktree cannot be combined with -p.",
            HELP_STEP,
        ),
        (
            &["talaria", "-p", "--worktree", "--name", "fix", "hello"],
            "talaria --worktree cannot be combined with -p.",
            HELP_STEP,
        ),
        (
            &["talaria", "--name", "fix"],
            "talaria --name needs --worktree.",
            HELP_STEP,
        ),
        (
            &["talaria", "-w", "--name", "!!"],
            "talaria --name needs at least one ASCII letter or digit.",
            HELP_STEP,
        ),
        // An interactive worktree launch takes no prompt on the command line.
        (
            &["talaria", "-w", "hello"],
            "a prompt on the command line only works with -p.",
            "Add -p, or drop a prompt on the command line.",
        ),
    ];
    for (args, what, next_step) in cases {
        let cli = parse(args).expect("the grammar takes it");
        let error = validate_print_options(&cli).expect_err("refused");
        assert_eq!(
            (error.what.as_str(), error.next_step.as_str()),
            (what, next_step),
            "{args:?}"
        );
    }
    // `--cwd` names a folder on a remote gateway's machine, and a worktree is made on this
    // one, so the grammar refuses the pair before anything else looks at it.
    let clash = parse(&["talaria", "-w", "--cwd", "/srv/project"]).expect_err("a clash");
    let rendered = clash.to_string();
    assert!(
        rendered.contains("--cwd") && rendered.contains("cannot be used with"),
        "{rendered}"
    );
}

#[test]
fn a_base_is_taken_only_beside_a_worktree_and_only_as_a_branch_or_a_pull_request() {
    for base in ["release-2", "#7", "https://github.com/acme/app/pull/7"] {
        for args in [
            &["talaria", "-w", "--base", base][..],
            &["talaria", "--bg", "-w", "--base", base, "hello"],
        ] {
            let cli = parse(args).expect("the grammar takes it");
            assert_eq!(validate_print_options(&cli), Ok(()), "{args:?}");
        }
        for args in [
            &["talaria", "--base", base][..],
            &["talaria", "--bg", "--base", base, "hello"],
            &["talaria", "-p", "--base", base, "hello"],
        ] {
            let cli = parse(args).expect("the grammar takes it");
            let error = validate_print_options(&cli).expect_err("refused");
            assert_eq!(error.what, "talaria --base needs --worktree.");
            assert_eq!(error.next_step, HELP_STEP);
        }
    }
    for base in ["", "-x", "--name", "a\u{1b}[31m", "refs/heads/main", "#0"] {
        let cli = parse(&["talaria", "-w", "--base", base]).expect("the grammar takes it");
        let error = validate_print_options(&cli).expect_err("refused");
        assert!(error.what.starts_with("--base "), "{}", error.what);
        assert!(!error.what.contains('\u{1b}'), "{:?}", error.what);
        assert!(error.next_step.contains("nothing was started"));
    }
}

#[test]
fn worktree_refusals_exit_2_and_make_nothing() {
    let home = tempfile::tempdir().expect("home");
    let run = |args: &[&str]| {
        let output = crate::support::captured(
            crate::support::talaria(args, home.path()),
            std::time::Duration::from_secs(5),
        );
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
            output.stdout,
        )
    };
    for (args, what) in [
        (&["-w", "-c"][..], WORKTREE_NEW_SESSION),
        (&["-w", "--resume"], WORKTREE_NEW_SESSION),
        (&["-w", "--resume", "local-session-1"], WORKTREE_NEW_SESSION),
        (
            &["-w", "-p", "hello"],
            "talaria --worktree cannot be combined with -p.",
        ),
        (&["--name", "fix"], "talaria --name needs --worktree."),
        (&["--base", "fix"], "talaria --base needs --worktree."),
    ] {
        let (code, stderr, stdout) = run(args);
        assert_eq!(code, Some(2), "{args:?}: {stderr}");
        assert_eq!(
            stderr,
            format!("talaria: {what}\nNext step: {HELP_STEP}\n"),
            "{args:?}"
        );
        assert!(stdout.is_empty(), "{args:?}");
    }
    let (code, stderr, _) = run(&["-w", "--cwd", "/srv/project"]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(
        stderr.contains("--cwd") && stderr.contains("cannot be used with"),
        "{stderr}"
    );
    // A remote gateway's session works on another machine, so `--remote` refuses the tree by
    // name, wherever the flags stand.
    for args in [
        &["--remote", "work", "-w"][..],
        &["-w", "--name", "fix", "--remote", "work"],
    ] {
        let (code, stderr, stdout) = run(args);
        assert_eq!(code, Some(2), "{args:?}: {stderr}");
        assert_eq!(
            stderr,
            "talaria: talaria --worktree makes its worktree on this machine; it cannot be \
             combined with --remote.\nNext step: Run talaria --help.\n",
            "{args:?}"
        );
        assert!(stdout.is_empty(), "{args:?}");
    }
    // A remote background launch cannot create a worktree on this machine.
    let (code, stderr, _) = run(&["--remote", "work", "--bg", "-w", "hello"]);
    assert_eq!(code, Some(2), "{stderr}");
    for flag in ["--worktree", "--name", "--local"] {
        assert!(stderr.contains(flag), "{stderr}");
    }
    assert!(!home.path().join(".worktrees").exists());
}

#[test]
fn help_says_worktree_opens_an_interactive_session() {
    let help = Cli::command().render_long_help().to_string();
    let flat = help.split_whitespace().collect::<Vec<_>>().join(" ");
    for sentence in [
        "Start the session in a new git worktree; with --bg, in the background",
        "talaria -w opens an interactive session in that worktree and takes no prompt",
        "--bg -w starts the session in the background",
        "Talaria never removes a worktree a session opened in",
        "git worktree remove",
        "--name sets the worktree's name and needs --worktree.",
        "Start the worktree from this branch of origin, or from a pull request",
    ] {
        assert!(
            flat.contains(sentence),
            "{sentence:?} missing from:\n{help}"
        );
    }
    assert!(!flat.contains("for the background session"), "{help}");
}
