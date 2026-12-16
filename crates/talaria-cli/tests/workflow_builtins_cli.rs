#[path = "../../talaria-app/tests/support/mock_gateway.rs"]
mod mock_gateway;
mod support;

use mock_gateway::{HeadlessScenario, StandaloneGateway};
use serde_json::Value;
use std::{
    fs,
    process::{Command, Output},
    time::Duration,
};
fn run(args: &[&str], home: &std::path::Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_talaria"))
        .args(args)
        .env("TALARIA_CONFIG_DIR", home.join("cfg"))
        .env("HERMES_HOME", home.join("empty-hermes"))
        .output()
        .unwrap()
}
#[test]
fn list_json_has_five_entries() {
    let t = tempfile::tempdir().unwrap();
    let o = run(&["workflow", "builtins", "list", "--json"], t.path());
    assert!(o.status.success());
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let names: Vec<_> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "fix-failing-tests",
            "research",
            "review-branch",
            "hyper",
            "attempts"
        ]
    );
    assert!(
        v.as_array()
            .unwrap()
            .iter()
            .all(|x| x["installed"] == "not-installed")
    );
}
#[test]
fn show_prints_exact_source() {
    let t = tempfile::tempdir().unwrap();
    let o = run(&["workflow", "builtins", "show", "review-branch"], t.path());
    assert!(o.status.success());
    assert_eq!(
        String::from_utf8(o.stdout).unwrap(),
        include_str!("../../talaria-workflow/workflows/review-branch.js")
    );
}
#[test]
fn install_prints_one_line_each() {
    let t = tempfile::tempdir().unwrap();
    let o = run(&["workflow", "builtins", "install"], t.path());
    assert!(o.status.success());
    let text = String::from_utf8(o.stdout).unwrap();
    assert!(text.lines().next().unwrap().starts_with("created folder"));
    assert_eq!(
        text.lines().filter(|s| s.starts_with("created ")).count(),
        6
    );
    assert!(text.lines().any(|s| s.ends_with("attempts.js")), "{text}");
}
#[test]
fn unknown_name_exits_2() {
    let t = tempfile::tempdir().unwrap();
    let o = run(
        &["workflow", "builtins", "show", "no-such-workflow"],
        t.path(),
    );
    assert_eq!(o.status.code(), Some(2));
}
#[test]
fn check_reports_missing_tiers_with_exit_2() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("staffing.toml");
    fs::write(
        &file,
        "[tiers.survey]\nmodel='m'\nprovider='p'\n[tiers.judge]\nmodel='m'\nprovider='p'\n",
    )
    .unwrap();
    let o = run(
        &[
            "workflow",
            "builtins",
            "check",
            "review-branch",
            "--staffing",
            file.to_str().unwrap(),
        ],
        t.path(),
    );
    assert_eq!(o.status.code(), Some(2));
    let text = String::from_utf8(o.stdout).unwrap();
    for i in 0..3 {
        assert!(text.contains(&format!("reviewers[{i}]: tier 'reviewer-{}'", i + 1)));
    }
    assert!(text.contains("missing tiers:"));
}
#[test]
fn check_ok_with_fixture_staffing() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("staffing.toml");
    let data = ["survey", "judge", "reviewer-1", "reviewer-2", "reviewer-3"]
        .iter()
        .map(|n| format!("[tiers.{n}]\nmodel='m'\nprovider='p'\n"))
        .collect::<String>();
    fs::write(&file, data).unwrap();
    let o = run(
        &[
            "workflow",
            "builtins",
            "check",
            "review-branch",
            "--staffing",
            file.to_str().unwrap(),
        ],
        t.path(),
    );
    assert!(o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("ok"));
}
#[test]
fn workflow_run_hivecode_installs_and_resolves_hyper() {
    let home = tempfile::tempdir().unwrap();
    let workflows = home.path().join("cfg/workflows");
    let output = run(&["workflow", "run", "hivecode"], home.path());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("installed built-in workflows into"),
        "{}",
        transcript(&output)
    );
    assert!(workflows.join("hyper.js").is_file());
    assert!(!workflows.join("hivecode.js").exists());
    for name in ["hyper", "hivecode"] {
        assert_eq!(
            talaria_cli::workflow::resolve_run_script(name, &workflows).unwrap(),
            workflows.join("hyper.js")
        );
    }
}

#[test]
fn run_installs_missing_builtins_first() {
    let t = tempfile::tempdir().unwrap();
    let o = run(&["workflow", "run", "review-branch"], t.path());
    assert!(String::from_utf8_lossy(&o.stderr).contains("installed built-in workflows into"));
    for n in [
        "review-branch",
        "research",
        "fix-failing-tests",
        "hyper",
        "attempts",
    ] {
        assert!(
            t.path()
                .join("cfg/workflows")
                .join(format!("{n}.js"))
                .is_file()
        );
    }
}

/// A headless `workflow run attempts` against a gateway that records what it is asked for.
struct Headless {
    gateway: StandaloneGateway,
    home: tempfile::TempDir,
}
impl Headless {
    fn new(budget: &str) -> Self {
        let home = tempfile::tempdir().unwrap();
        let gateway = StandaloneGateway::start(home.path());
        gateway.configure_headless(HeadlessScenario::Complete);
        gateway.replay_after("prompt.submit", Vec::new());
        gateway.set_session_create_descriptor(
            &["tool", "tui", "cli"],
            &[
                "request_id",
                "source",
                "model",
                "provider",
                "reasoning",
                "cwd",
                "cwd_explicit",
                "toolsets",
                "skills",
                "max_turns",
            ],
        );
        let roster: Value = serde_json::from_str(include_str!("data/runner/roster.json")).unwrap();
        gateway.set_model_options(roster.clone(), roster);
        let tiers = ["builder", "survey", "judge"]
            .iter()
            .map(|n| format!("[tiers.{n}]\nmodel='scripted-model'\nprovider='scripted'\n"))
            .collect::<String>();
        fs::write(home.path().join("staffing.toml"), tiers + budget).unwrap();
        Self { gateway, home }
    }
    fn command(&self) -> Command {
        let mut command = support::talaria(
            &[
                "workflow",
                "run",
                "--json",
                "--profile",
                "fixture",
                "attempts",
            ],
            self.home.path(),
        );
        command
            .env("TALARIA_CONFIG_DIR", self.home.path().join("config"))
            .arg("--runs-dir")
            .arg(self.home.path().join("runs"))
            .arg("--staffing")
            .arg(self.home.path().join("staffing.toml"));
        command
    }
    fn run(&self, extra: &[&str]) -> Output {
        let mut command = self.command();
        command
            .args([
                "--args",
                r#"{"task":"Add a rounding mode.","testCommand":"cargo test"}"#,
            ])
            .args(extra);
        support::captured(command, Duration::from_secs(60))
    }
    /// How many agent sessions the gateway was asked to create, and how many prompts it got.
    fn dispatches(&self) -> (usize, usize) {
        (
            self.gateway.requests("session.create").len(),
            self.gateway.requests("prompt.submit").len(),
        )
    }
}
fn transcript(output: &Output) -> String {
    format!(
        "{}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}
fn finished(output: &Output) -> Value {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| line["event"] == "run_finished")
        .unwrap_or_else(|| panic!("missing workflow result:\n{}", transcript(output)))
}

/// The labels of the agents the runner started, in order.
fn started(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["event"] == "agent_started")
        .map(|line| line["label"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn headless_attempts_without_a_budget_starts_no_agent() {
    let headless = Headless::new("");
    let output = headless.run(&[]);
    let finished = finished(&output);
    // Nothing reached the gateway and the runner started nothing: the run is complete, and its
    // result says which flags set the budget it needs.
    assert_eq!(headless.dispatches(), (0, 0), "{}", transcript(&output));
    assert_eq!(started(&output), [""; 0], "{}", transcript(&output));
    assert!(output.status.success(), "{}", transcript(&output));
    assert_eq!(finished["outcome"], "completed");
    let result = &finished["result"];
    assert_eq!(result["status"], "no-budget", "{finished}");
    assert_eq!(result["max_agents"], 7);
    assert_eq!(result["attempts"], serde_json::json!([]));
    assert_eq!(result["winner"], Value::Null);
    assert_eq!(finished["spend"]["tokens"], 0);
    let next = result["next_steps"].as_str().unwrap();
    for guidance in [
        "No agent was started.",
        "--budget-tokens",
        "--budget-usd",
        "/hyper",
    ] {
        assert!(
            next.contains(guidance),
            "{guidance} is missing from: {next}"
        );
    }
    // The line a person reads names the status too.
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(printed.contains("Script status \"no-budget\""), "{printed}");

    // A plan revision approves a plan file; beside a built-in's name it starts nothing.
    let mut command = headless.command();
    command.args(["--plan-revision", &"0".repeat(64)]);
    let refused = support::captured(command, Duration::from_secs(60));
    assert_eq!(refused.status.code(), Some(2), "{}", transcript(&refused));
    assert!(
        String::from_utf8_lossy(&refused.stderr)
            .contains("--plan-revision requires a .plan.json file"),
        "{}",
        transcript(&refused)
    );
    assert_eq!(headless.dispatches(), (0, 0));

    // Bad arguments stop the run before the budget is looked at.
    let mut command = headless.command();
    command.args(["--args", r#"{"task":"t","testCommand":"cargo test; id"}"#]);
    let invalid = support::captured(command, Duration::from_secs(60));
    assert!(!invalid.status.success(), "{}", transcript(&invalid));
    assert!(
        transcript(&invalid).contains("'testCommand' must be one command with its arguments"),
        "{}",
        transcript(&invalid)
    );
    assert_eq!(started(&invalid), [""; 0]);
    assert_eq!(headless.dispatches(), (0, 0));
}

#[test]
fn headless_attempts_under_a_budget_starts_its_attempters() {
    // The same run, with a token budget named each way an operator can name one, alone and
    // beside a money budget. The scratch folder is no git repository, so each attempter stops
    // at its worktree; what matters here is that the runner was asked to start them.
    for (budget, flags) in [
        ("", vec!["--budget-tokens", "200000"]),
        ("", vec!["--budget-tokens", "200000", "--budget-usd", "5"]),
        ("[budget]\ntokens = 200000\n", vec![]),
        ("[budget]\ntokens = 200000\nmoney_usd = 5.0\n", vec![]),
    ] {
        let headless = Headless::new(budget);
        let output = headless.run(&flags);
        let finished = finished(&output);
        assert_eq!(
            started(&output),
            ["attempt 1", "attempt 2", "attempt 3"],
            "{budget:?} {flags:?}\n{}",
            transcript(&output)
        );
        assert_ne!(finished["result"]["status"], "no-budget", "{finished}");
        assert_eq!(finished["result"]["winner"], Value::Null, "{finished}");
    }
}

#[test]
fn headless_attempts_with_only_a_money_budget_starts_no_agent() {
    // The fixture tiers have no price and the gateway reports no cost, so a money budget
    // would never see what these agents spend.
    for (budget, flags) in [
        ("", vec!["--budget-usd", "5"]),
        ("[budget]\nmoney_usd = 5.0\n", vec![]),
    ] {
        let headless = Headless::new(budget);
        let output = headless.run(&flags);
        let finished = finished(&output);
        assert_eq!(headless.dispatches(), (0, 0), "{}", transcript(&output));
        assert_eq!(started(&output), [""; 0], "{}", transcript(&output));
        assert!(output.status.success(), "{}", transcript(&output));
        let result = &finished["result"];
        assert_eq!(result["status"], "no-budget", "{finished}");
        let next = result["next_steps"].as_str().unwrap();
        assert!(next.starts_with("No agent was started."), "{next}");
        assert!(
            next.contains("A money budget alone cannot bound this workflow"),
            "{next}"
        );
        assert!(next.contains("--budget-tokens"), "{next}");
    }
}
