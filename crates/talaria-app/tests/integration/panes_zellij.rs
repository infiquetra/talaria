//! Opening a session in a new Zellij pane: what Zellij is asked, and what its answers mean.
//!
//! The answers are the ones of Zellij 0.46.0, written down from a private session.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;

use talaria_app::panes::{
    CommandRunner, CommandSpec, DirectionSetting, Multiplexer, MultiplexerSetting, PaneEnv,
    PaneOutcome, PaneRefusal, PaneRequest, PaneSettings, RunResult, attach_command_line, detect,
    open_in_pane,
};
use talaria_core::directory::rows::RowKey;

const LIST: &str = r#"[{"id":0,"is_plugin":true,"title":"tab-bar"},{"id":0,"is_plugin":false,"title":"a"},{"id":7,"is_plugin":false,"title":"b"}]"#;

/// Answers from a script and writes down what it was asked.
struct Zellij {
    calls: Mutex<Vec<CommandSpec>>,
    answers: Mutex<VecDeque<RunResult>>,
}

impl Zellij {
    fn new(answers: impl IntoIterator<Item = RunResult>) -> Self {
        Self {
            calls: Mutex::default(),
            answers: Mutex::new(answers.into_iter().collect()),
        }
    }

    fn calls(&self) -> Vec<Vec<String>> {
        let calls = self.calls.lock().expect("calls");
        calls
            .iter()
            .map(|call| {
                assert_eq!(call.program.to_str(), Some("zellij"));
                assert!(call.env_remove.is_empty());
                call.args
                    .iter()
                    .map(|arg| arg.to_str().expect("text").to_owned())
                    .collect()
            })
            .collect()
    }
}

impl CommandRunner for Zellij {
    fn run(
        &self,
        spec: &CommandSpec,
        _timeout: Duration,
    ) -> Pin<Box<dyn Future<Output = RunResult> + Send + '_>> {
        self.calls.lock().expect("calls").push(spec.clone());
        let answer = self.answers.lock().expect("answers").pop_front();
        Box::pin(async move { answer.expect("a call too many") })
    }
}

fn said(code: i32, stdout: &str, stderr: &str) -> RunResult {
    RunResult {
        code: Some(code),
        stdout: stdout.to_owned(),
        stderr: stderr.to_owned(),
        timed_out: false,
    }
}

fn silent() -> RunResult {
    RunResult {
        code: None,
        stdout: String::new(),
        stderr: String::new(),
        timed_out: true,
    }
}

fn zellij_env() -> PaneEnv {
    PaneEnv {
        // Zellij sets this one to `0`, not to `1`.
        zellij: Some("0".to_owned()),
        zellij_pane_id: Some("0".to_owned()),
        zellij_session_name: Some("-lab".to_owned()),
        ..PaneEnv::default()
    }
}

fn key(id: &str, profile: &str) -> RowKey {
    RowKey {
        profile: profile.to_owned(),
        session_id: id.to_owned(),
    }
}

fn exe() -> std::path::PathBuf {
    std::env::current_exe().expect("the test binary")
}

fn request(title: &str) -> PaneRequest {
    PaneRequest {
        key: key("local-ab", "fixture"),
        title: title.to_owned(),
        exe: exe(),
        cwd: Some(std::env::temp_dir()),
        remote: None,
        cols: 160,
        rows: 48,
    }
}

async fn open(zellij: &Zellij, settings: &PaneSettings, request: &PaneRequest) -> PaneOutcome {
    open_in_pane(zellij, &zellij_env(), settings, request).await
}

const OPENED: PaneOutcome = PaneOutcome::Opened {
    multiplexer: "Zellij",
};

#[test]
fn herdr_and_tmux_come_first_and_the_setting_chooses_zellij() {
    let zellij = zellij_env();
    let is_zellij = |mux: Option<Multiplexer>| matches!(mux, Some(Multiplexer::Zellij { .. }));
    assert!(is_zellij(detect(&zellij, MultiplexerSetting::Auto)));
    assert!(is_zellij(detect(&zellij, MultiplexerSetting::Zellij)));
    for setting in [
        MultiplexerSetting::Off,
        MultiplexerSetting::Herdr,
        MultiplexerSetting::Tmux,
    ] {
        assert_eq!(detect(&zellij, setting), None);
    }
    let herdr = PaneEnv {
        herdr_env: Some("1".to_owned()),
        herdr_pane_id: Some("w1:p1".to_owned()),
        herdr_bin_path: Some("/bin/herdr".to_owned()),
        ..zellij_env()
    };
    let hc = PaneEnv {
        hc_terminal_id: Some("parent".to_owned()),
        ..zellij_env()
    };
    let tmux = PaneEnv {
        tmux: Some("/tmp/tmux-1/default,1,0".to_owned()),
        tmux_pane: Some("%1".to_owned()),
        ..zellij_env()
    };
    for (env, name) in [(herdr, "Herdr"), (hc, "Herdr"), (tmux, "tmux")] {
        let found = detect(&env, MultiplexerSetting::Auto).expect("a multiplexer");
        assert_eq!(found.name(), name);
        assert!(is_zellij(detect(&env, MultiplexerSetting::Zellij)));
    }
    // A pane of a plugin or a shell that only inherited half of it is not a place to split.
    let half = PaneEnv {
        zellij_pane_id: None,
        ..zellij_env()
    };
    assert_eq!(detect(&half, MultiplexerSetting::Zellij), None);
}

#[tokio::test]
async fn one_call_opens_the_pane_and_one_looks_that_it_is_there() {
    let zellij = Zellij::new([said(0, "terminal_7\n", ""), said(0, LIST, "")]);
    let outcome = open(&zellij, &PaneSettings::default(), &request("build api")).await;
    assert_eq!(outcome, OPENED);
    let calls = zellij.calls();
    assert_eq!(calls.len(), 2);
    let folder = std::env::temp_dir();
    let exe = exe();
    let before: Vec<&str> = calls[0].iter().map(String::as_str).collect();
    let script = before[13];
    assert_eq!(
        before,
        [
            "--session=-lab",
            "action",
            "new-pane",
            "--no-focus",
            "--close-on-exit",
            "--direction",
            "right",
            "--cwd",
            folder.to_str().expect("text"),
            "--name=build api",
            "--",
            "/bin/sh",
            "-c",
            script,
            "talaria",
            exe.to_str().expect("text"),
            "attach",
            "local-ab",
            "--profile",
            "fixture",
        ]
    );
    assert!(!script.contains("local-ab") && !script.contains("fixture"));
    assert_eq!(
        calls[1],
        ["--session=-lab", "action", "list-panes", "--json"]
    );
}

#[tokio::test]
async fn direction_and_focus_are_obeyed() {
    let zellij = Zellij::new([
        said(0, "terminal_7\n", ""),
        said(0, "", ""),
        said(0, LIST, ""),
    ]);
    let settings = PaneSettings {
        direction: DirectionSetting::Down,
        focus: true,
        ..PaneSettings::default()
    };
    assert_eq!(open(&zellij, &settings, &request("a")).await, OPENED);
    let calls = zellij.calls();
    assert!(
        calls[0]
            .windows(2)
            .any(|two| two == ["--direction", "down"])
    );
    assert_eq!(calls[1][1..], ["action", "focus-pane-id", "terminal_7"]);
    assert_eq!(calls.len(), 3);

    // Zellij did not move the focus: the pane is there all the same.
    let zellij = Zellij::new([
        said(0, "terminal_7\n", ""),
        said(2, "", "no such pane"),
        said(0, LIST, ""),
    ]);
    assert_eq!(open(&zellij, &settings, &request("a")).await, OPENED);
}

#[tokio::test]
async fn a_refusal_gives_the_reason_and_the_command_and_is_not_tried_again() {
    let old =
        "error: Found argument '--no-focus' which wasn't expected, or isn't valid in this context";
    let newer = "error: unexpected argument '--no-focus' found\n\n  tip: to pass it as a value";
    for (answer, reason) in [
        (
            said(2, "", old),
            "this version is too old, 0.46 or newer is needed",
        ),
        (
            said(2, "", newer),
            "this version is too old, 0.46 or newer is needed",
        ),
        (
            said(2, "", "No room for a new pane\n"),
            "No room for a new pane",
        ),
        (
            said(1, "", "There is no active session!"),
            "There is no active session!",
        ),
        (silent(), "timed out after 5 s"),
        (said(0, "", ""), "it gave no answer"),
        (said(0, "plugin_3\n", ""), "unexpected reply: plugin_3"),
        (said(3, "terminal_7\n", ""), "exit code 3"),
    ] {
        let zellij = Zellij::new([answer]);
        let request = request("a");
        let command = attach_command_line(&request.exe, &request.key).expect("a command");
        let outcome = open(&zellij, &PaneSettings::default(), &request).await;
        let PaneOutcome::SplitFailed {
            multiplexer,
            reason: given,
            command: shown,
        } = outcome
        else {
            panic!("{reason}: {outcome:?}");
        };
        assert_eq!((multiplexer, shown), ("Zellij", command));
        assert_eq!(given, reason);
        assert_eq!(zellij.calls().len(), 1, "{reason}");
    }
}

/// Zellij names the session in the environment of a pane once. After a rename that name is wrong.
#[tokio::test]
async fn a_renamed_session_is_found_when_it_is_the_only_one_and_said_otherwise() {
    let missing = || {
        let text = "Session '-lab' not found. The following sessions are active:\nother\n";
        said(1, "", text)
    };
    let zellij = Zellij::new([missing(), said(0, "terminal_7\n", ""), said(0, LIST, "")]);
    let outcome = open(&zellij, &PaneSettings::default(), &request("a")).await;
    assert_eq!(outcome, OPENED);
    let calls = zellij.calls();
    assert_eq!(
        calls[0][1..],
        calls[1][..],
        "the same call without the name"
    );
    assert_eq!(calls[2], ["action", "list-panes", "--json"]);

    // With other sessions Zellij waits for good when it gets no name.
    let zellij = Zellij::new([missing(), silent()]);
    let outcome = open(&zellij, &PaneSettings::default(), &request("a")).await;
    let expected = "Session '-lab' not found. Was it renamed?";
    assert!(
        matches!(&outcome, PaneOutcome::SplitFailed { reason, .. } if reason == expected),
        "{outcome:?}"
    );
    assert_eq!(zellij.calls().len(), 2);
}

#[tokio::test]
async fn a_pane_that_is_not_in_the_list_is_not_claimed() {
    let gone = r#"[{"id":0,"is_plugin":false},{"id":7,"is_plugin":true}]"#;
    let silence = "it did not say whether the new pane is there (timed out after 5 s)";
    for (answer, reason) in [
        (said(0, gone, ""), "the new pane closed at once"),
        (silent(), silence),
    ] {
        let zellij = Zellij::new([said(0, "terminal_7\n", ""), answer]);
        let outcome = open(&zellij, &PaneSettings::default(), &request("a")).await;
        assert!(
            matches!(&outcome, PaneOutcome::SplitFailed { reason: given, .. } if given == reason),
            "{outcome:?}"
        );
        assert_eq!(zellij.calls().len(), 2);
    }
    // A list in a form of its own says nothing against the number that Zellij gave the pane.
    let zellij = Zellij::new([said(0, "terminal_7\n", ""), said(0, r#"{"panes":{}}"#, "")]);
    let outcome = open(&zellij, &PaneSettings::default(), &request("a")).await;
    assert_eq!(outcome, OPENED);
}

#[tokio::test]
async fn an_id_or_a_profile_with_other_characters_never_reaches_zellij() {
    for (id, profile) in [
        ("loc'al", "fixture"),
        ("a b", "fixture"),
        ("a\nb", "fixture"),
        ("$(id)", "fixture"),
        ("-x", "fixture"),
        ("local-ab", "fix ture"),
        ("local-ab", "\"x\""),
        ("local-ab", "a\nb"),
    ] {
        let zellij = Zellij::new([]);
        let mut request = request("a");
        request.key = key(id, profile);
        let outcome = open(&zellij, &PaneSettings::default(), &request).await;
        assert_eq!(outcome, PaneOutcome::Refused(PaneRefusal::UnsafeArgument));
        assert!(zellij.calls().is_empty());
    }
}

/// The words after `--` are run as Zellij runs them: each one is an argument.
#[cfg(unix)]
#[tokio::test]
async fn no_shell_reads_a_title_or_a_path_and_an_error_stays_in_front_of_a_shell() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().expect("a folder");
    let script = |name: &str, body: &str| {
        let path = folder.path().join(name);
        std::fs::write(&path, body).expect("a script");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("a mode");
        path
    };
    let fails = script(
        "a $(touch owned) \"b\"; c",
        "#!/bin/sh\nprintf '%s|' \"$@\"\necho no session >&2\nexit 1\n",
    );
    let shell = script("shell", "#!/bin/sh\necho the shell\n");
    let zellij = Zellij::new([said(0, "terminal_7\n", ""), said(0, LIST, "")]);
    let mut request = request("-t $(touch owned) `id` \"quoted\"\nline");
    request.exe = fails;
    assert_eq!(
        open(&zellij, &PaneSettings::default(), &request).await,
        OPENED
    );
    let call = zellij.calls().remove(0);
    assert!(
        call.iter().any(
            |arg| arg.starts_with("--name=-t $(touch owned) `id` \"quoted\"")
                && !arg.contains('\n')
        ),
        "{call:?}"
    );
    let at = call.iter().position(|arg| arg == "--").expect("the words");
    let output = std::process::Command::new(&call[at + 1])
        .args(&call[at + 2..])
        .env("SHELL", shell)
        .current_dir(folder.path())
        .output()
        .expect("the command of the pane");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "attach|local-ab|--profile|fixture|the shell\n"
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "no session\n");
    assert!(!folder.path().join("owned").exists());
}

/// The program itself, once missing and once one that never answers.
#[cfg(unix)]
#[test]
fn a_zellij_that_hangs_or_is_missing_costs_a_few_seconds_at_most() {
    use std::os::unix::fs::PermissionsExt;
    const PROBE: &str = "TALARIA_ZELLIJ_PANE_PROBE";
    if let Ok(expected) = std::env::var(PROBE) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let outcome = runtime.block_on(open_in_pane(
            &talaria_app::panes::SystemRunner,
            &zellij_env(),
            &PaneSettings::default(),
            &request("a"),
        ));
        assert!(
            matches!(&outcome, PaneOutcome::SplitFailed { reason, .. } if *reason == expected),
            "{outcome:?}"
        );
        return;
    }
    let folder = tempfile::tempdir().expect("a folder");
    let run = |expected: &str| {
        let started = std::time::Instant::now();
        let output = std::process::Command::new(exe())
            .args([
                "--exact",
                "panes_zellij::a_zellij_that_hangs_or_is_missing_costs_a_few_seconds_at_most",
            ])
            .env(PROBE, expected)
            .env("PATH", folder.path())
            .output()
            .expect("the probe");
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(output.status.success(), "{text}");
        started.elapsed()
    };
    run("the program zellij was not found");
    let fake = folder.path().join("zellij");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho x >> \"${0%/*}/calls\"\nexec /bin/sleep 600\n",
    )
    .expect("a script");
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).expect("a mode");
    // The program would sleep for ten minutes. Half a minute leaves room for a busy machine.
    assert!(run("timed out after 5 s") < Duration::from_secs(35));
    let calls = std::fs::read_to_string(folder.path().join("calls")).expect("calls");
    assert_eq!(calls, "x\n", "nothing is tried a second time");
}
