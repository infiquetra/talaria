//! Guided setup through the installed command's cooked terminal and batch entry points.
#![cfg(unix)]

#[path = "../../talaria-app/tests/support/capabilities_fixture.rs"]
mod capabilities_fixture;
#[path = "../../talaria-tui/tests/support/nested_cargo.rs"]
mod nested_cargo;
mod support;

use capabilities_fixture::mock_gateway::{
    HeadlessScenario, StandaloneGateway, write_logging_stand_in,
};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime};
use support::{Launch, Terminal};
use tempfile::{TempDir, tempdir};

const WAIT: Duration = Duration::from_secs(20);
const INSTALL: &str = "curl -fsSL https://hermes-agent.nousresearch.com/install.sh | bash";

struct Fixture {
    root: TempDir,
    bin: PathBuf,
    config: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = tempdir().unwrap();
        let bin = root.path().join("bin");
        let config = root.path().join(".talaria/config.toml");
        fs::create_dir(&bin).unwrap();
        fs::create_dir(config.parent().unwrap()).unwrap();
        Self { root, bin, config }
    }

    fn home(&self) -> &Path {
        self.root.path()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = support::talaria(args, self.home());
        cmd.env_remove("HERMES_HOME").env("PATH", &self.bin);
        cmd
    }

    fn terminal(&self, args: &[&str]) -> Launch {
        // Launch normally sets HERMES_HOME, which would mask the configuration being tested.
        let script = format!(
            "unset HERMES_HOME; exec \"$TEST_TALARIA\" {}",
            shell_words::join(args.iter().copied())
        );
        Launch::new(self.home())
            .script(&script)
            .env("TEST_TALARIA", env!("CARGO_BIN_EXE_talaria"))
            .env("PATH", self.bin.to_str().unwrap())
            .env("HTTPS_PROXY", "http://127.0.0.1:1")
            .env("HTTP_PROXY", "http://127.0.0.1:1")
            .env("NO_PROXY", "127.0.0.1,localhost")
            .env(
                "TALARIA_FLIGHT_DIR",
                self.home().join("flights").to_str().unwrap(),
            )
            .answer_queries()
    }

    fn mock_home(&self, name: &str) -> (PathBuf, StandaloneGateway) {
        let path = self.home().join(name);
        fs::create_dir_all(&path).unwrap();
        let gateway = StandaloneGateway::start(&path);
        let sample = path.join("profiles/fixture/operator-settings");
        fs::write(&sample, b"# keep exactly\r\n\x00\xff").unwrap();
        fs::set_permissions(&sample, fs::Permissions::from_mode(0o640)).unwrap();
        (path, gateway)
    }

    fn hermes(&self, name: &str) -> PathBuf {
        write_logging_stand_in(
            &self.bin,
            name,
            &self.home().join("hermes.calls"),
            "printf '%s\\n' 'Hermes Agent v1.0.0'",
        )
    }

    fn remote_default(&self) {
        fs::write(&self.config, "[hermes]\ndefault_remote = 'work'\n").unwrap();
        fs::write(
            self.config.with_file_name("remotes.toml"),
            "[remotes.work]\nurl = 'http://127.0.0.1:1'\n",
        )
        .unwrap();
    }
}

#[derive(Debug, PartialEq)]
struct Entry {
    mode: u32,
    size: u64,
    modified: SystemTime,
    bytes: Vec<u8>,
    target: Option<PathBuf>,
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Entry> {
    fn walk(root: &Path, path: &Path, out: &mut BTreeMap<PathBuf, Entry>) {
        let meta = path.symlink_metadata().unwrap();
        out.insert(
            path.strip_prefix(root).unwrap().to_owned(),
            Entry {
                mode: meta.mode(),
                size: meta.len(),
                modified: meta.modified().unwrap(),
                bytes: if meta.is_file() {
                    fs::read(path).unwrap()
                } else {
                    vec![]
                },
                target: meta.is_symlink().then(|| fs::read_link(path).unwrap()),
            },
        );
        if meta.is_dir() {
            for child in fs::read_dir(path).unwrap() {
                walk(root, &child.unwrap().path(), out);
            }
        }
    }
    let mut entries = BTreeMap::new();
    if root.exists() {
        walk(root, root, &mut entries);
    }
    entries
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + WAIT;
    while !condition() {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

fn transcript(term: &Terminal) -> String {
    String::from_utf8_lossy(&term.raw_output()).into_owned()
}

fn expect(term: &mut Terminal, needle: &str) {
    let lower = needle.to_lowercase();
    // An exit does not end the wait: the last output can still be on its way to the reader.
    assert!(
        wait_until(|| transcript(term).to_lowercase().contains(&lower)),
        "expected {needle:?}: {}",
        transcript(term)
    );
}

fn menu(term: &mut Terminal) {
    for choice in ["install", "path", "remote"] {
        expect(term, choice);
    }
    assert!(
        support::cooked_mode(&term.termios()),
        "wizard must run with echo and line editing"
    );
    assert!(!transcript(term).contains("\x1b[?1049h"));
}

fn no_cast_frames(f: &Fixture) {
    for (path, entry) in snapshot(&f.home().join("flights")) {
        if path.extension().is_some_and(|ext| ext == "cast") {
            for line in entry
                .bytes
                .split(|b| *b == b'\n')
                .filter(|line| !line.is_empty())
            {
                let value: serde_json::Value = serde_json::from_slice(line).unwrap();
                assert!(
                    !matches!(
                        value.get(1).and_then(serde_json::Value::as_str),
                        Some("o" | "i")
                    ),
                    "setup recorded a terminal frame in {path:?}"
                );
            }
        }
    }
}

#[test]
fn check_reads_the_selected_gateway_without_writing_either_home() {
    let f = Fixture::new();
    let (home, gateway) = f.mock_home("hermes-home");
    f.hermes("hermes");
    let client_before = snapshot(f.config.parent().unwrap());
    let before = snapshot(&home);
    let mut cmd = f.command(&["setup", "--check"]);
    cmd.env("HERMES_HOME", &home);
    let result = support::captured(cmd, WAIT);
    assert_eq!(before, snapshot(&home));
    assert_eq!(client_before, snapshot(f.config.parent().unwrap()));
    assert!(result.status.success(), "{}", text(&result));
    assert!(
        gateway
            .control_requests()
            .iter()
            .any(|r| r.verb == "identify")
    );
    no_cast_frames(&f);
}

fn custom(term: &mut Terminal, binary: &Path, home: &Path) {
    menu(term);
    term.type_keys(&format!("2\r{}\r{}\r", binary.display(), home.display()));
}

#[test]
fn bare_setup_adopts_custom_home_and_enters_a_live_session_in_the_same_process() {
    let f = Fixture::new();
    let (home, gateway) = f.mock_home("moved-home");
    let before = snapshot(&home);
    let binary = f.hermes("moved-hermes");
    let mut term = f.terminal(&[]).spawn();
    custom(&mut term, &binary, &home);
    expect(&mut term, "/providers");
    // Continue without launching provider sign-in.
    term.type_keys("\r");
    assert!(
        gateway.wait_request("session.create", 0, WAIT).is_some(),
        "{}",
        transcript(&term)
    );
    assert!(
        gateway.wait_request("model.options", 0, WAIT).is_some(),
        "provider readiness was never checked"
    );
    let config: toml::Table = toml::from_str(&fs::read_to_string(&f.config).unwrap()).unwrap();
    assert_eq!(
        config["hermes"]["binary"].as_str(),
        fs::canonicalize(&binary).unwrap().to_str()
    );
    assert_eq!(
        config["hermes"]["home"].as_str(),
        fs::canonicalize(&home).unwrap().to_str()
    );
    assert_eq!(fs::metadata(&f.config).unwrap().mode() & 0o777, 0o600);
    assert_eq!(before, snapshot(&home));
}

#[test]
fn reentry_atomically_replaces_only_the_hermes_table() {
    let f = Fixture::new();
    let (home, _gateway) = f.mock_home("custom-home");
    let before = snapshot(&home);
    let binary = f.hermes("custom-hermes");
    let prefix = "# top comment\r\n[ui]\r\n# formatting matters\r\n\r\n";
    let suffix = "[theme]\r\n# another comment\r\ncolors = 'none'\r\n";
    let old = format!("{prefix}[hermes]\r\nbinary = '/moved-away'\r\n{suffix}");
    fs::write(&f.config, &old).unwrap();
    let mut old_file = fs::File::open(&f.config).unwrap();
    let mut term = f.terminal(&["setup"]).spawn();
    custom(&mut term, &binary, &home);
    term.type_keys("\r");
    assert!(
        wait_until(|| fs::read_to_string(&f.config)
            .is_ok_and(|s| s.contains(fs::canonicalize(&binary).unwrap().to_str().unwrap()))),
        "{}",
        transcript(&term)
    );
    let new = fs::read_to_string(&f.config).unwrap();
    assert!(new.starts_with(prefix) && new.ends_with(suffix), "{new}");
    assert_eq!(
        toml::from_str::<toml::Table>(&new).unwrap()["hermes"]["home"].as_str(),
        fs::canonicalize(&home).unwrap().to_str()
    );
    let mut retained = String::new();
    old_file.read_to_string(&mut retained).unwrap();
    assert_eq!(retained, old, "in-place writes change an already open file");
    assert_eq!(before, snapshot(&home));
    no_cast_frames(&f);
}

#[test]
fn symlinked_config_is_refused_without_replacing_its_target() {
    let f = Fixture::new();
    let (home, _gateway) = f.mock_home("custom-home");
    let binary = f.hermes("custom-hermes");
    let outside = f.home().join("operator.toml");
    fs::write(&outside, "# must remain untouched\n").unwrap();
    symlink(&outside, &f.config).unwrap();
    let mut term = f.terminal(&["setup"]).spawn();
    term.type_keys(&format!("2\r{}\r{}\r\r", binary.display(), home.display()));
    expect(&mut term, "link");
    let exit = term.wait_exit(WAIT);
    assert!(!exit.timed_out && exit.code.is_some_and(|code| code != 0));
    assert_eq!(fs::read_link(&f.config).unwrap(), outside);
    assert_eq!(
        fs::read_to_string(outside).unwrap(),
        "# must remain untouched\n"
    );
}

#[test]
fn upstream_installer_is_shown_before_consent_and_runs_only_on_yes() {
    for consent in [false, true] {
        let f = Fixture::new();
        let log = f.home().join("curl.calls");
        let ensure = f.home().join("ensure.calls");
        let staged = f.home().join("staged-hermes");
        fs::write(&staged, concat!(
            "#!/bin/sh\ncase \"$*\" in\n",
            "  *'gateway ensure'*) echo ensure >> \"$HOME/ensure.calls\"\n",
            "    for i in 1 2 3 4 5 6 7 8 9 10; do [ -S \"$HOME/.hermes/gateway.sock\" ] && break; /bin/sleep 0.1; done\n",
            "    echo '{\"state\":\"ready\",\"reason_code\":\"started\"}';;\n",
            "  *) echo 'Hermes Agent v1.0.0';;\nesac\n"
        )).unwrap();
        fs::set_permissions(&staged, fs::Permissions::from_mode(0o700)).unwrap();
        // The only downloader on this PATH returns a local, harmless script.
        write_logging_stand_in(
            &f.bin,
            "curl",
            &log,
            "printf '%s\\n' '/bin/cp \"$HOME/staged-hermes\" \"$HOME/bin/hermes\"' 'echo installed > \"$HOME/installer-ran\"'",
        );
        symlink("/bin/bash", f.bin.join("bash")).unwrap();
        let mut term = f.terminal(&["setup"]).spawn();
        menu(&mut term);
        let home = f.home().join(".hermes");
        fs::create_dir_all(&home).unwrap();
        let gateway = StandaloneGateway::start_absent(&home, &ensure);
        term.type_keys("1\r");
        expect(&mut term, INSTALL);
        assert!(!log.exists());
        term.type_keys(if consent { "yes\r" } else { "no\r" });
        if consent {
            assert!(
                wait_until(|| f.home().join("installer-ran").exists()),
                "{}",
                transcript(&term)
            );
            assert!(
                fs::read_to_string(log)
                    .unwrap()
                    .contains("https://hermes-agent.nousresearch.com/install.sh")
            );
            assert!(
                wait_until(|| ensure.exists()),
                "installed Hermes never received gateway ensure"
            );
            assert!(
                gateway.wait_request("model.options", 0, WAIT).is_some(),
                "provider readiness after install"
            );
        } else {
            term.type_keys("\x04");
            term.wait_exit(WAIT);
            assert!(!log.exists() && !f.home().join("installer-ran").exists());
        }
        no_cast_frames(&f);
    }
}

#[test]
fn missing_target_never_opens_a_wizard_for_automated_callers() {
    let cases: &[(&[&str], bool)] = &[
        (&["-p", "ping"], false),
        (&["--bg", "ping"], false),
        (&["--bg", "--worktree", "ping"], false),
        (&["--worktree"], false),
        (&["--no-ensure"], false),
        (&["--bench-replay", "missing-fixture"], false),
        (&[], true),
    ];
    for &(args, managed) in cases {
        let f = Fixture::new();
        let mut launch = f.terminal(args);
        if managed {
            launch = launch.env("HC_TERMINAL_ID", "fixture");
        }
        let mut term = launch.spawn();
        let exit = term.wait_exit(WAIT);
        term.settle();
        assert!(
            !exit.timed_out && exit.code.is_some_and(|code| code != 0),
            "{args:?}: {}",
            transcript(&term)
        );
        let out = transcript(&term);
        if args.contains(&"--bench-replay") {
            assert!(out.contains("missing-fixture"), "{args:?}: {out}");
        } else {
            assert_eq!(out.matches("talaria setup").count(), 1, "{args:?}: {out}");
        }
        assert!(!out.to_lowercase().contains("installer"), "{out}");
        assert!(!f.config.exists());
    }
}

#[test]
fn missing_target_with_either_terminal_stream_redirected_exits_with_remediation() {
    let f = Fixture::new();
    for redirection in ["</dev/null", ">/dev/null", "</dev/null >/dev/null"] {
        let script = format!("unset HERMES_HOME; exec \"$TEST_TALARIA\" {redirection}");
        let mut term = f.terminal(&[]).script(&script).spawn();
        let exit = term.wait_exit(WAIT);
        term.settle();
        assert!(
            !exit.timed_out && exit.code.is_some_and(|code| code != 0),
            "{redirection}"
        );
        assert!(
            transcript(&term).contains("talaria setup"),
            "{redirection}: {}",
            transcript(&term)
        );
    }
}

#[test]
fn existing_local_gateway_skips_the_wizard() {
    let f = Fixture::new();
    f.hermes("hermes");
    let (_home, gateway) = f.mock_home(".hermes");
    let term = f.terminal(&[]).spawn();
    assert!(gateway.wait_request("session.create", 0, WAIT).is_some());
    assert!(!transcript(&term).to_lowercase().contains("installer"));
}

#[test]
fn default_remote_routes_bare_launch_and_doctor_and_rejects_local_only_modes() {
    let f = Fixture::new();
    f.remote_default();
    f.hermes("hermes");
    let mut term = f.terminal(&[]).spawn();
    let exit = term.wait_exit(WAIT);
    term.settle();
    assert_eq!(exit.code, Some(1), "{}", transcript(&term));
    expect(&mut term, "talaria remote login work");
    assert!(!transcript(&term).to_lowercase().contains("install hermes"));
    let doctor = support::captured(f.command(&["doctor"]), WAIT);
    assert!(
        text(&doctor).contains("work") && text(&doctor).to_lowercase().contains("remote"),
        "{}",
        text(&doctor)
    );
    for mode in ["-p", "--bg"] {
        let result = support::captured(f.command(&[mode, "ping", "--output-format", "json"]), WAIT);
        assert_eq!(result.status.code(), Some(4), "{mode}: {}", text(&result));
        let body: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(body["status"], "not_started");
        assert_eq!(body["error"]["next_step"], "talaria remote login work");
    }
    for args in [
        &["--bg", "--worktree", "ping"][..],
        &["--worktree"],
        &["workflow", "list"],
    ] {
        let result = support::captured(f.command(args), WAIT);
        assert_eq!(result.status.code(), Some(2), "{args:?}: {}", text(&result));
        assert!(text(&result).contains("default_remote") && text(&result).contains("work"));
    }
    assert!(!f.home().join("hermes.calls").exists());
}

#[test]
fn explicit_remote_overrides_the_saved_default() {
    let f = Fixture::new();
    f.remote_default();
    fs::write(f.config.with_file_name("remotes.toml"),
        "[remotes.work]\nurl = 'http://127.0.0.1:1'\n[remotes.alternate]\nurl = 'http://127.0.0.1:2'\n").unwrap();
    for args in [
        &["--remote", "alternate"][..],
        &["doctor", "--remote", "alternate"],
    ] {
        let result = support::captured(f.command(args), WAIT);
        assert!(text(&result).contains("alternate"), "{}", text(&result));
        assert!(!text(&result).contains("remote login work"));
    }
}

#[test]
fn cli_and_doctor_use_the_selected_home_and_ignore_project_configuration() {
    let f = Fixture::new();
    f.hermes("hermes");
    let (configured, one) = f.mock_home("configured");
    let (override_path, two) = f.mock_home("override");
    let (_, three) = f.mock_home(".hermes");
    let cwd = f.home().join("checkout");
    fs::create_dir_all(cwd.join(".talaria")).unwrap();
    fs::write(
        cwd.join(".talaria/config.toml"),
        "[hermes]\nhome='/invalid/project-choice'",
    )
    .unwrap();
    for (contents, env_home, selected) in [
        (String::new(), None, &three),
        (
            format!("[hermes]\nhome={:?}", configured.to_str().unwrap()),
            None,
            &one,
        ),
        (
            format!("[hermes]\nhome={:?}", configured.to_str().unwrap()),
            Some(&override_path),
            &two,
        ),
    ] {
        fs::write(&f.config, contents).unwrap();
        selected.configure_headless(HeadlessScenario::Complete);
        for args in [
            &["doctor", "--profile", "fixture"][..],
            &["-p", "ping", "--profile", "fixture"],
        ] {
            let count = selected.control_requests().len();
            let mut cmd = f.command(args);
            cmd.current_dir(&cwd);
            if let Some(home) = env_home {
                cmd.env("HERMES_HOME", home);
            }
            let result = support::captured(cmd, WAIT);
            assert!(
                selected.control_requests()[count..]
                    .iter()
                    .any(|r| r.verb == "identify"),
                "{args:?}: {}",
                text(&result)
            );
        }
    }
}

#[test]
fn configured_program_precedes_path_for_local_launch() {
    let f = Fixture::new();
    fs::create_dir(f.home().join(".hermes")).unwrap();
    let path_log = f.home().join("path.calls");
    write_logging_stand_in(&f.bin, "hermes", &path_log, "exit 1");
    let chosen_log = f.home().join("chosen.calls");
    let chosen = write_logging_stand_in(&f.bin, "moved", &chosen_log, "exit 1");
    fs::write(
        &f.config,
        format!("[hermes]\nbinary = {:?}\n", chosen.to_str().unwrap()),
    )
    .unwrap();
    let _ = support::captured(f.command(&["-p", "ping"]), WAIT);
    assert!(
        fs::read_to_string(chosen_log)
            .unwrap()
            .contains("gateway ensure")
    );
    assert!(!path_log.exists());
}

fn repository(f: &Fixture) -> PathBuf {
    let repo = f.home().join("project");
    fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .env_clear()
            .env("HOME", f.home())
            .env("PATH", "/usr/bin:/bin")
            .current_dir(&repo)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", text(&output));
    };
    git(&["init", "-b", "main"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "--allow-empty",
        "-m",
        "fixture",
    ]);
    git(&["clone", "--bare", ".", "../origin.git"]);
    git(&["remote", "add", "origin", "../origin.git"]);
    git(&["fetch", "origin"]);
    git(&["remote", "set-head", "origin", "main"]);
    repo
}

#[test]
fn profiles_startup_profile_key_saves_and_clears_without_changing_the_live_session() {
    let f = Fixture::new();
    let (_, gateway) = f.mock_home(".hermes");
    fs::write(&f.config, "[hermes]\n# keep this comment\n").unwrap();
    gateway.push_matched_result(
        "profiles.list",
        serde_json::json!({"include_sessions": false}),
        serde_json::json!({"profiles": [
            {"name":"default", "is_default":true, "path":"<home>"},
            {"name":"fixture", "path":"<home>/profiles/fixture"}
        ]}),
    );
    let mut term = f.terminal(&["--no-ensure"]).size(32, 120).spawn();
    gateway.wait_request("session.create", 0, WAIT).unwrap();
    term.type_keys("/profiles");
    term.settle();
    term.type_keys("\r");
    assert!(
        term.wait_for_text("2 served", WAIT),
        "{}",
        term.screen_text()
    );
    term.type_keys("\x1b[BD");
    assert!(
        term.wait_for_text("startup default", WAIT),
        "{}",
        term.screen_text()
    );
    let config = || fs::read_to_string(&f.config).unwrap();
    let parsed: toml::Table = toml::from_str(&config()).unwrap();
    assert_eq!(
        parsed["hermes"]["default_profile"].as_str(),
        Some("fixture")
    );
    term.type_keys("D");
    assert!(wait_until(|| !config().contains("default_profile")));
    assert!(config().contains("# keep this comment"));
    assert_eq!(gateway.requests("session.create").len(), 1);
}

#[test]
fn a_deleted_startup_profile_also_reports_the_override_for_batch_launches() {
    let f = Fixture::new();
    let (_, _gateway) = f.mock_home(".hermes");
    fs::write(&f.config, "[hermes]\ndefault_profile = 'gone'\n").unwrap();
    for mode in ["-p", "--bg"] {
        let output = support::captured(f.command(&["--no-ensure", mode, "hello"]), WAIT);
        assert_eq!(output.status.code(), Some(4), "{}", text(&output));
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        assert!(diagnostic.contains("gone"), "{diagnostic}");
        assert!(diagnostic.contains("default_profile"), "{diagnostic}");
        assert!(diagnostic.contains("--profile default"), "{diagnostic}");
    }
}

#[test]
fn a_deleted_startup_profile_reports_the_gateway_error_and_override() {
    let f = Fixture::new();
    let (_, _gateway) = f.mock_home(".hermes");
    fs::write(&f.config, "[hermes]\ndefault_profile = 'gone'\n").unwrap();
    let mut term = f.terminal(&["--no-ensure"]).spawn();
    let exit = term.wait_exit(WAIT);
    term.settle();
    assert_eq!(exit.code, Some(1), "{}", transcript(&term));
    for message in [
        "never discovered a profile named gone",
        "default_profile",
        "--profile default",
    ] {
        expect(&mut term, message);
    }
}

#[test]
fn explicit_profile_keeps_the_default_remote_and_local_overrides_select_the_local_gateway() {
    let f = Fixture::new();
    f.remote_default();
    let (home, gateway) = f.mock_home(".hermes");
    let remote = support::captured(f.command(&["--profile", "fixture"]), WAIT);
    assert!(
        text(&remote).contains("remote login work"),
        "{}",
        text(&remote)
    );
    let print = support::captured(f.command(&["--profile", "fixture", "-p", "ping"]), WAIT);
    assert_eq!(print.status.code(), Some(4), "{}", text(&print));
    assert!(
        text(&print).contains("talaria remote login work"),
        "{}",
        text(&print)
    );
    assert!(gateway.control_requests().is_empty());
    gateway.configure_headless(HeadlessScenario::Complete);
    let mut cmd = f.command(&["--profile", "fixture", "-p", "ping"]);
    cmd.env("HERMES_HOME", home);
    let local = support::captured(cmd, WAIT);
    assert!(local.status.success(), "{}", text(&local));
    assert!(!gateway.requests("prompt.submit").is_empty());
}

#[test]
fn workflow_profile_never_overrides_a_saved_remote() {
    let f = Fixture::new();
    f.remote_default();
    let (_, gateway) = f.mock_home(".hermes");
    for args in [
        &[
            "workflow",
            "skill",
            "status",
            "--profile",
            "fixture",
            "--json",
        ][..],
        &["workflow", "roster", "--profile=fixture"],
        &["workflow", "--profile", "fixture", "list"],
        &["workflow", "list"],
        &["workflow", "run", "--", "--local"],
    ] {
        let output = support::captured(f.command(args), WAIT);
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {}", text(&output));
        for term in [
            "default_remote",
            "work",
            "Next step: pass --local",
            "HERMES_HOME",
        ] {
            assert!(error.contains(term), "{args:?}: {error}");
        }
        assert!(!error.contains("pass --profile"), "{error}");
    }
    assert!(gateway.control_requests().is_empty());
}

#[test]
fn workflow_local_target_applies_the_configured_profile_unless_overridden() {
    let f = Fixture::new();
    f.remote_default();
    fs::write(
        &f.config,
        "[hermes]\ndefault_remote = 'work'\ndefault_profile = 'fixture'\n",
    )
    .unwrap();
    let (home, gateway) = f.mock_home(".hermes");
    for (args, home_set, expected) in [
        (
            &["workflow", "--local", "skill", "status", "--json"][..],
            false,
            "fixture",
        ),
        (
            &[
                "workflow",
                "skill",
                "status",
                "--local",
                "--profile=default",
                "--json",
            ],
            false,
            "default",
        ),
        (
            &[
                "workflow",
                "--local",
                "--profile",
                "default",
                "skill",
                "status",
                "--json",
            ],
            false,
            "default",
        ),
        (&["workflow", "skill", "status", "--json"], true, "fixture"),
    ] {
        let mut cmd = f.command(args);
        if home_set {
            cmd.env("HERMES_HOME", &home);
        }
        let output = support::captured(cmd, WAIT);
        assert!(output.status.success(), "{args:?}: {}", text(&output));
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["profile"], expected, "{args:?}: {value}");
    }
    assert!(
        gateway
            .control_requests()
            .iter()
            .any(|r| r.verb == "identify")
    );
}

#[test]
fn explicit_local_uses_local_hermes_even_with_default_remote() {
    for args in [
        &["--local", "--profile", "fixture", "-p", "ping"][..],
        &["--local", "--profile", "fixture", "--bg", "ping"],
        &[
            "--local",
            "--profile",
            "fixture",
            "--bg",
            "--worktree",
            "--name",
            "setup-check",
            "ping",
        ],
        &[
            "workflow",
            "--local",
            "skill",
            "status",
            "--profile",
            "fixture",
            "--json",
        ],
    ] {
        let f = Fixture::new();
        f.remote_default();
        let (_, gateway) = f.mock_home(".hermes");
        if args.contains(&"-p") {
            gateway.configure_headless(HeadlessScenario::Complete);
        }
        let repo = repository(&f);
        let mut cmd = f.command(args);
        cmd.current_dir(repo).env("PATH", "/usr/bin:/bin");
        let output = support::captured(cmd, WAIT);
        assert!(output.status.success(), "{args:?}: {}", text(&output));
        assert!(
            gateway
                .control_requests()
                .iter()
                .any(|r| r.verb == "identify"),
            "{args:?}"
        );
        if args[0] != "workflow" {
            assert!(!gateway.requests("prompt.submit").is_empty(), "{args:?}");
        }
    }
}

struct Gated {
    process: Child,
    base: String,
}
impl Gated {
    fn start() -> Self {
        // This is the same executable used by the remote command integration tests.
        let debug = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_owned();
        let binary = debug.join("examples/mock_gated_gateway");
        let status = nested_cargo::cargo()
            .args([
                "build",
                "--locked",
                "--workspace",
                "--example",
                "mock_gated_gateway",
                "--target-dir",
            ])
            .arg(debug.parent().unwrap())
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .status()
            .unwrap();
        assert!(status.success());
        let mut process = Command::new(binary)
            .arg("--auto-approve")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(process.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let base = line.trim().to_owned();
        assert!(base.starts_with("http://127.0.0.1:"));
        Self { process, base }
    }
    fn callback(&self, authorize: &url::Url) -> String {
        let base_url = url::Url::parse(&self.base).unwrap();
        assert_eq!(
            authorize.origin().ascii_serialization(),
            base_url.origin().ascii_serialization()
        );
        assert!(
            authorize
                .as_str()
                .starts_with(self.base.trim_end_matches('/')),
            "{authorize} vs {}",
            self.base
        );
        let mut socket = TcpStream::connect(("127.0.0.1", authorize.port().unwrap())).unwrap();
        socket.set_read_timeout(Some(WAIT)).unwrap();
        write!(
            socket,
            "GET {}?{} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
            authorize.path(),
            authorize.query().unwrap(),
            authorize.authority()
        )
        .unwrap();
        let mut reply = String::new();
        socket.read_to_string(&mut reply).unwrap();
        assert!(reply.lines().next().unwrap().contains("302"));
        reply
            .lines()
            .find_map(|line| {
                let (header, value) = line.split_once(':')?;
                header
                    .eq_ignore_ascii_case("location")
                    .then(|| value.trim().to_owned())
            })
            .expect("callback redirect")
    }
}
impl Drop for Gated {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[test]
fn remote_only_setup_pairs_using_the_paste_callback_and_existing_token_store() {
    use hermes_client::remote::{RemoteName, TokenStore};
    let f = Fixture::new();
    let dir = f.config.parent().unwrap();
    let remotes = dir.join("remotes.toml");
    fs::write(
        &remotes,
        "[remotes.earlier]\nurl = 'https://example.invalid'\n",
    )
    .unwrap();
    let mut term = f.terminal(&["setup", "--paste"]).spawn();
    menu(&mut term);
    let gateway = Gated::start();
    term.type_keys(&format!("3\rwork\r{}\r", gateway.base));
    expect(&mut term, "/auth/native/authorize?");
    let out = transcript(&term);
    let authorize = out
        .split_whitespace()
        .find(|w| w.contains("/auth/native/authorize?"))
        .unwrap();
    let callback = gateway.callback(&url::Url::parse(authorize).unwrap());
    term.type_keys(&format!("{callback}\r"));
    assert!(
        wait_until(|| fs::read_to_string(&f.config).is_ok_and(|s| s.contains("default_remote"))),
        "remote did not complete sign-in"
    );
    let prefs: toml::Table = toml::from_str(&fs::read_to_string(&f.config).unwrap()).unwrap();
    assert_eq!(prefs["hermes"]["default_remote"].as_str(), Some("work"));
    let sites: toml::Table = toml::from_str(&fs::read_to_string(remotes).unwrap()).unwrap();
    assert_eq!(
        sites["remotes"]["earlier"]["url"].as_str(),
        Some("https://example.invalid")
    );
    assert_eq!(
        sites["remotes"]["work"]["url"]
            .as_str()
            .unwrap()
            .trim_end_matches('/'),
        gateway.base.trim_end_matches('/')
    );
    let sign_in = sites["remotes"]["work"]["sign_in"]
        .as_str()
        .expect("remotes.toml must record sign_in folder");
    let cred_folder = dir.join("remote-credentials").join(sign_in);
    assert_eq!(cred_folder.metadata().unwrap().mode() & 0o777, 0o700);
    let gw_file = cred_folder.join("gateway");
    assert_eq!(gw_file.metadata().unwrap().mode() & 0o777, 0o600);
    assert_eq!(
        fs::read_to_string(&gw_file).unwrap().trim(),
        gateway.base.trim_end_matches('/')
    );
    let store = TokenStore::new(&cred_folder, RemoteName::parse("work").unwrap());
    assert_eq!(store.load().unwrap().unwrap().user_id, "fixture-user");
    assert_eq!(store.path().metadata().unwrap().mode() & 0o777, 0o600);
    assert_eq!(
        cred_folder.join("remote-tokens").metadata().unwrap().mode() & 0o777,
        0o700
    );
    let exit = term.wait_exit(WAIT);
    term.settle();
    assert!(
        !exit.timed_out && exit.code == Some(0),
        "{}",
        transcript(&term)
    );
    let final_out = transcript(&term);
    assert!(
        !final_out.contains("fixture-user"),
        "setup must not print account identifiers: {final_out}"
    );
    assert!(
        final_out.contains("/providers"),
        "remote setup must inspect/report provider readiness: {final_out}"
    );
    no_cast_frames(&f);
}

#[test]
fn signed_out_check_neither_accepts_nor_recommends_environment_credentials() {
    let f = Fixture::new();
    f.remote_default();
    let mut cmd = f.command(&["setup", "--check"]);
    let sentinel = "synthetic-fixture-value";
    for name in ["HERMES_TOKEN", "TALARIA_REMOTE_TOKEN", "HERMES_API_KEY"] {
        cmd.env(name, sentinel);
    }
    let result = support::captured(cmd, WAIT);
    let out = text(&result).to_lowercase();
    assert!(
        !result.status.success() && out.contains("login") && out.contains("work"),
        "{out}"
    );
    for forbidden in [
        sentinel,
        "export ",
        "hermes_token",
        "talaria_remote_token",
        "hermes_api_key",
    ] {
        assert!(!out.contains(forbidden), "{out}");
    }
    assert!(
        !f.config
            .with_file_name("remote-tokens")
            .join("work.json")
            .exists()
    );
}

#[test]
fn remote_setup_refuses_changing_existing_remote_url_and_preserves_tokens() {
    let f = Fixture::new();
    let dir = f.config.parent().unwrap();
    let remotes_path = dir.join("remotes.toml");
    let orig_remotes = "[remotes.work]\nurl = \"http://127.0.0.1:1\"\n";
    fs::write(&remotes_path, orig_remotes).unwrap();
    let token_dir = dir.join("remote-tokens");
    fs::create_dir_all(&token_dir).unwrap();
    fs::set_permissions(&token_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let token_file = token_dir.join("work.json");
    let orig_tokens = r#"{"version":1,"access_token":"orig-access","refresh_token":"orig-refresh","expires_at":4102444800,"provider":"basic","user_id":"orig","saved_at":1}"#;
    fs::write(&token_file, orig_tokens).unwrap();
    fs::set_permissions(&token_file, fs::Permissions::from_mode(0o600)).unwrap();

    let mut term = f.terminal(&["setup", "--paste"]).spawn();
    menu(&mut term);
    term.type_keys("3\rwork\rhttp://127.0.0.1:2\r");
    let exit = term.wait_exit(WAIT);
    term.settle();
    assert!(
        !exit.timed_out && exit.code.is_some_and(|code| code != 0),
        "{}",
        transcript(&term)
    );
    let out = transcript(&term);
    assert!(
        out.contains("talaria remote remove work"),
        "expected refusal directing removal first: {out}"
    );
    assert_eq!(fs::read_to_string(&remotes_path).unwrap(), orig_remotes);
    assert_eq!(fs::read_to_string(&token_file).unwrap(), orig_tokens);
    no_cast_frames(&f);
}

#[test]
fn remote_setup_refuses_config_dir_inside_hermes_home_or_symlink_without_writing() {
    let f = Fixture::new();
    let hermes_home = f.home().join(".hermes");
    fs::create_dir_all(&hermes_home).unwrap();
    fs::write(hermes_home.join("sentinel"), b"keep").unwrap();
    let before = snapshot(&hermes_home);

    let nested = hermes_home.join("talaria-cfg");
    let linked = f.home().join("linked-cfg");
    symlink(&hermes_home, &linked).unwrap();

    for bad_dir in [nested, linked] {
        let mut term = f
            .terminal(&["setup", "--paste"])
            .env("TALARIA_CONFIG_DIR", bad_dir.to_str().unwrap())
            .spawn();
        menu(&mut term);
        term.type_keys("3\r");
        let exit = term.wait_exit(WAIT);
        assert!(
            !exit.timed_out && exit.code.is_some_and(|code| code != 0),
            "{bad_dir:?}: {}",
            transcript(&term)
        );
        assert_eq!(
            snapshot(&hermes_home),
            before,
            "Hermes home was modified for {bad_dir:?}"
        );
    }
    no_cast_frames(&f);
}

#[test]
fn setup_preserves_multiline_toml_string_containing_hermes_and_replaces_quoted_header() {
    let f = Fixture::new();
    let (home, _gateway) = f.mock_home("custom-hermes");
    let binary = f.hermes("custom-hermes");
    let before =
        "[editor]\ncommand = \"\"\"\n[hermes]\nbinary = \"/fake\"\n\"\"\"\n\n[ui]\nmouse = true\n";
    fs::write(&f.config, before).unwrap();

    let mut term = f.terminal(&["setup"]).spawn();
    menu(&mut term);
    term.type_keys(&format!(
        "2\r{}\r{}\r",
        binary.to_str().unwrap(),
        home.to_str().unwrap()
    ));
    expect(&mut term, "/providers");
    term.type_keys("\r");
    let exit = term.wait_exit(WAIT);
    assert!(
        !exit.timed_out && exit.code == Some(0),
        "{}",
        transcript(&term)
    );
    let after = fs::read_to_string(&f.config).unwrap();
    let parsed: toml::Table = toml::from_str(&after).unwrap();
    assert_eq!(
        parsed["editor"]["command"].as_str(),
        Some("[hermes]\nbinary = \"/fake\"\n")
    );
    assert_eq!(parsed["ui"]["mouse"].as_bool(), Some(true));
    assert_eq!(
        parsed["hermes"]["binary"].as_str(),
        Some(fs::canonicalize(&binary).unwrap().to_str().unwrap())
    );

    // Also verify legal quoted `["hermes"]` table headers are replaced cleanly.
    fs::write(
        &f.config,
        "[ui]\nmouse = true\n[\"hermes\"]\nbinary = '/old'\n[theme]\ncolors = 'none'\n",
    )
    .unwrap();
    let mut term = f.terminal(&["setup"]).spawn();
    menu(&mut term);
    term.type_keys(&format!(
        "2\r{}\r{}\r",
        binary.to_str().unwrap(),
        home.to_str().unwrap()
    ));
    expect(&mut term, "/providers");
    term.type_keys("\r");
    let exit = term.wait_exit(WAIT);
    assert!(
        !exit.timed_out && exit.code == Some(0),
        "{}",
        transcript(&term)
    );
    let parsed: toml::Table = toml::from_str(&fs::read_to_string(&f.config).unwrap()).unwrap();
    assert_eq!(parsed["ui"]["mouse"].as_bool(), Some(true));
    assert_eq!(parsed["theme"]["colors"].as_str(), Some("none"));
    assert_eq!(
        parsed["hermes"]["binary"].as_str(),
        Some(fs::canonicalize(&binary).unwrap().to_str().unwrap())
    );
    no_cast_frames(&f);
}

#[test]
fn stale_configured_binary_home_or_deleted_default_remote_triggers_missing_target_recovery() {
    let f = Fixture::new();

    // Moved / nonexistent configured binary.
    fs::write(
        &f.config,
        "[hermes]\nbinary = '/nonexistent/moved-hermes'\n",
    )
    .unwrap();
    let res = support::captured(f.command(&["-p", "ping"]), WAIT);
    assert_eq!(res.status.code(), Some(4), "{}", text(&res));
    assert!(text(&res).contains("talaria setup"), "{}", text(&res));

    // Deleted configured home.
    fs::write(&f.config, "[hermes]\nhome = '/nonexistent/deleted-home'\n").unwrap();
    let res = support::captured(f.command(&["-p", "ping"]), WAIT);
    assert_eq!(res.status.code(), Some(4), "{}", text(&res));
    assert!(text(&res).contains("talaria setup"), "{}", text(&res));

    // Deleted default_remote alias not in remotes.toml.
    fs::write(&f.config, "[hermes]\ndefault_remote = 'gone'\n").unwrap();
    let res = support::captured(f.command(&[]), WAIT);
    assert_eq!(res.status.code(), Some(1), "{}", text(&res));
    assert!(text(&res).contains("talaria setup"), "{}", text(&res));
}

#[test]
fn empty_hc_terminal_id_still_suppresses_interactive_wizard() {
    let f = Fixture::new();
    let mut term = f.terminal(&[]).env("HC_TERMINAL_ID", "").spawn();
    let exit = term.wait_exit(WAIT);
    term.settle();
    assert!(
        !exit.timed_out && exit.code.is_some_and(|code| code != 0),
        "{}",
        transcript(&term)
    );
    let out = transcript(&term);
    assert_eq!(out.matches("talaria setup").count(), 1, "{out}");
    assert!(!out.to_lowercase().contains("select an option"), "{out}");
    assert!(!f.config.exists());
}

#[test]
fn missing_target_automation_json_output_and_usage_validation() {
    let f = Fixture::new();

    // `-p --output-format json` exits 4 with a valid print-result-v1 JSON record on stdout.
    let print_res = support::captured(f.command(&["-p", "ping", "--output-format", "json"]), WAIT);
    assert_eq!(print_res.status.code(), Some(4), "{}", text(&print_res));
    let print_json: serde_json::Value =
        serde_json::from_slice(&print_res.stdout).expect("valid print JSON on stdout");
    assert_eq!(print_json["type"], "result");
    assert_eq!(print_json["version"], 1);
    assert_eq!(print_json["status"], "not_started");
    assert_eq!(print_json["exit_code"], 4);
    assert!(
        print_json["error"]["next_step"]
            .as_str()
            .is_some_and(|s| s.contains("talaria setup")),
        "{print_json}"
    );

    // `--bg --output-format json` exits 4 with a valid bg-result-v1 JSON record on stdout.
    let bg_res = support::captured(
        f.command(&["--bg", "ping", "--output-format", "json"]),
        WAIT,
    );
    assert_eq!(bg_res.status.code(), Some(4), "{}", text(&bg_res));
    let bg_json: serde_json::Value =
        serde_json::from_slice(&bg_res.stdout).expect("valid bg JSON on stdout");
    assert_eq!(bg_json["format"], "talaria.bg.v1");
    assert_eq!(bg_json["status"], "not_started");
    assert!(
        bg_json["error"]["next_step"]
            .as_str()
            .is_some_and(|s| s.contains("talaria setup")),
        "{bg_json}"
    );

    // Usage errors must exit 2 (with empty stdout) even when no Hermes target exists.
    for args in [
        &["--worktree", "-c"][..],
        &["--worktree", "-p", "ping"],
        &["--name", "fix"],
        &["-p", "--bg", "ping"],
    ] {
        let res = support::captured(f.command(args), WAIT);
        assert_eq!(res.status.code(), Some(2), "{args:?}: {}", text(&res));
        assert!(
            res.stdout.is_empty(),
            "{args:?} stdout should be empty: {:?}",
            String::from_utf8_lossy(&res.stdout)
        );
    }

    // `--worktree` alone is an interactive launch, so with no Hermes target it fails as one
    // does: exit 1 and the setup hint, with nothing on standard output and no tree made.
    let tree_res = support::captured(f.command(&["--worktree"]), WAIT);
    assert_eq!(tree_res.status.code(), Some(1), "{}", text(&tree_res));
    assert!(tree_res.stdout.is_empty(), "{}", text(&tree_res));
    assert_eq!(
        text(&tree_res).matches("talaria setup").count(),
        1,
        "{}",
        text(&tree_res)
    );
    assert!(
        !text(&tree_res).contains("needs --bg"),
        "{}",
        text(&tree_res)
    );
}

#[test]
fn local_setup_offers_hermes_model_when_zero_providers_authenticated() {
    let f = Fixture::new();
    let (home, _gateway) = f.mock_home("custom-home");
    let binary = f.hermes("custom-hermes");

    let mut term = f.terminal(&["setup"]).spawn();
    menu(&mut term);
    term.type_keys(&format!(
        "2\r{}\r{}\r",
        binary.to_str().unwrap(),
        home.to_str().unwrap()
    ));
    expect(&mut term, "hermes --profile default model");
    term.type_keys("y\r");
    let exit = term.wait_exit(WAIT);
    assert!(
        !exit.timed_out && exit.code == Some(0),
        "{}",
        transcript(&term)
    );
    let calls = fs::read_to_string(f.home().join("hermes.calls")).unwrap();
    assert!(
        calls.contains("--profile default model"),
        "expected `hermes --profile default model` to be invoked when user answered y: {calls}"
    );
    no_cast_frames(&f);
}

#[test]
fn relative_binary_path_is_resolved_to_absolute_and_accepted_by_config_loader() {
    let f = Fixture::new();
    let (home, _gateway) = f.mock_home("rel-home");
    let binary = f.hermes("rel-hermes");
    let script = format!(
        "unset HERMES_HOME; cd {:?}; exec \"$TEST_TALARIA\" setup",
        f.home()
    );
    let mut term = f.terminal(&[]).script(&script).spawn();
    menu(&mut term);
    term.type_keys(&format!(
        "2\r./bin/rel-hermes\r{}\r",
        home.to_str().unwrap()
    ));
    expect(&mut term, "/providers");
    term.type_keys("\r");
    let exit = term.wait_exit(WAIT);
    assert!(
        !exit.timed_out && exit.code == Some(0),
        "{}",
        transcript(&term)
    );
    let raw = fs::read_to_string(&f.config).unwrap();
    let loaded = talaria_app::config::parse(&raw);
    assert!(
        loaded.notices.is_empty(),
        "saved config produced notices: {:?}",
        loaded.notices
    );
    assert_eq!(
        loaded.config.hermes.binary,
        Some(fs::canonicalize(&binary).unwrap())
    );
    no_cast_frames(&f);
}

#[test]
fn expired_remote_access_token_reports_local_token_state_and_public_status_separately() {
    let f = Fixture::new();
    let gateway = Gated::start();
    let dir = f.config.parent().unwrap();
    let sign_in = "work.0123456789abcdef0123456789abcdef";
    fs::write(&f.config, "[hermes]\ndefault_remote = 'work'\n").unwrap();
    fs::write(
        dir.join("remotes.toml"),
        format!(
            "[remotes.work]\nurl = {:?}\nsign_in = {:?}\n",
            gateway.base, sign_in
        ),
    )
    .unwrap();
    let cred_dir = dir.join("remote-credentials").join(sign_in);
    let token_dir = cred_dir.join("remote-tokens");
    fs::create_dir_all(&token_dir).unwrap();
    fs::set_permissions(
        dir.join("remote-credentials"),
        fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    fs::set_permissions(&cred_dir, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&token_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let gw_file = cred_dir.join("gateway");
    fs::write(&gw_file, gateway.base.trim_end_matches('/')).unwrap();
    fs::set_permissions(&gw_file, fs::Permissions::from_mode(0o600)).unwrap();
    let token_file = token_dir.join("work.json");
    fs::write(
        &token_file,
        r#"{"version":1,"access_token":"expired-access","refresh_token":"valid-refresh","expires_at":1,"provider":"basic","user_id":"fixture-user","saved_at":1}"#,
    )
    .unwrap();
    fs::set_permissions(&token_file, fs::Permissions::from_mode(0o600)).unwrap();

    for args in [&["setup", "--check"][..], &["doctor"][..]] {
        let res = support::captured(f.command(args), WAIT);
        let out = text(&res);
        assert!(res.status.success(), "{args:?}: {out}");
        let lower = out.to_lowercase();
        assert!(
            lower.contains("refresh") && lower.contains("revocation is not checked"),
            "{args:?}: {out}"
        );
        assert!(lower.contains("public status endpoint"), "{args:?}: {out}");
        assert!(
            !lower.contains("refreshable"),
            "{args:?} overstated refreshability: {out}"
        );
        assert!(
            !out.contains("fixture-user"),
            "{args:?} leaked user_id: {out}"
        );
    }

    let doc_json = support::captured(f.command(&["doctor", "--json"]), WAIT);
    assert!(doc_json.status.success(), "{}", text(&doc_json));
    let json_stdout = String::from_utf8_lossy(&doc_json.stdout);
    assert!(
        !json_stdout.to_lowercase().contains("refreshable"),
        "doctor --json overstated refreshability: {json_stdout}"
    );
    let parsed: serde_json::Value = serde_json::from_str(&json_stdout).expect("doctor json");
    assert_eq!(
        parsed["expires"].as_str(),
        Some("expired (refresh token saved)"),
        "{parsed}"
    );
}

#[test]
fn setup_honors_hermes_home_env_over_entered_home_during_verification() {
    let f = Fixture::new();
    let (env_home, env_gateway) = f.mock_home("env-hermes");
    let entered_home = f.home().join("entered-hermes");
    fs::create_dir_all(&entered_home).unwrap();
    let binary = f.hermes("custom-hermes");

    let script = format!(
        "export HERMES_HOME={:?}; exec \"$TEST_TALARIA\" setup",
        env_home
    );
    let mut term = f.terminal(&[]).script(&script).spawn();
    menu(&mut term);
    term.type_keys(&format!(
        "2\r{}\r{}\r",
        binary.to_str().unwrap(),
        entered_home.to_str().unwrap()
    ));
    expect(&mut term, "/providers");
    term.type_keys("\r");
    let exit = term.wait_exit(WAIT);
    term.settle();
    assert!(
        !exit.timed_out && exit.code == Some(0),
        "{}",
        transcript(&term)
    );
    let out = transcript(&term);
    assert!(
        out.contains("HERMES_HOME is set in this shell and takes precedence"),
        "{out}"
    );
    assert!(
        env_gateway
            .control_requests()
            .iter()
            .any(|r| r.verb == "identify"),
        "setup did not probe HERMES_HOME gateway"
    );
    assert!(
        env_gateway.wait_request("model.options", 0, WAIT).is_some(),
        "setup did not check providers against HERMES_HOME gateway"
    );
    no_cast_frames(&f);
}

#[test]
fn mismatched_remote_credential_destination_is_refused_before_use() {
    let f = Fixture::new();
    let dir = f.config.parent().unwrap();
    let gw1 = Gated::start();
    let mut term = f.terminal(&["setup", "--paste"]).spawn();
    menu(&mut term);
    term.type_keys(&format!("3\rwork\r{}\r", gw1.base));
    expect(&mut term, "/auth/native/authorize?");
    let out = transcript(&term);
    let authorize = out
        .split_whitespace()
        .find(|w| w.contains("/auth/native/authorize?"))
        .unwrap();
    let callback = gw1.callback(&url::Url::parse(authorize).unwrap());
    term.type_keys(&format!("{callback}\r"));
    let exit = term.wait_exit(WAIT);
    assert!(
        !exit.timed_out && exit.code == Some(0),
        "{}",
        transcript(&term)
    );
    let sites: toml::Table =
        toml::from_str(&fs::read_to_string(dir.join("remotes.toml")).unwrap()).unwrap();
    let sign_in = sites["remotes"]["work"]["sign_in"]
        .as_str()
        .expect("setup must record sign_in");
    assert!(
        dir.join("remote-credentials")
            .join(sign_in)
            .join("gateway")
            .exists(),
        "setup did not record destination binding"
    );

    // Rewrite remotes.toml to point `work` at a different gateway while keeping the old `sign_in`.
    let gw2 = Gated::start();
    fs::write(
        dir.join("remotes.toml"),
        format!(
            "[remotes.work]\nurl = {:?}\nsign_in = {:?}\n",
            gw2.base, sign_in
        ),
    )
    .unwrap();

    for args in [
        &["--remote", "work"][..],
        &["remote", "status", "work"],
        &["setup", "--check"],
        &["doctor"],
    ] {
        let res = support::captured(f.command(args), WAIT);
        let out = text(&res);
        assert!(!res.status.success(), "{args:?} should fail: {out}");
        assert!(
            out.contains("different gateway address") || out.contains("talaria remote logout work"),
            "{args:?} missing destination mismatch refusal: {out}"
        );
    }
    no_cast_frames(&f);
}

#[test]
fn remote_setup_refuses_when_remote_tokens_is_hermes_home() {
    let f = Fixture::new();
    let talaria_dir = f.home().join("custom-talaria");
    let hermes_home = talaria_dir.join("remote-tokens");
    fs::create_dir_all(&hermes_home).unwrap();
    fs::set_permissions(&hermes_home, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(hermes_home.join("sentinel"), b"keep-readonly").unwrap();
    let before = snapshot(&hermes_home);

    let script = format!(
        "export HERMES_HOME={:?}; export TALARIA_CONFIG_DIR={:?}; exec \"$TEST_TALARIA\" setup --paste",
        hermes_home, talaria_dir
    );
    let mut term = f.terminal(&[]).script(&script).spawn();
    menu(&mut term);
    term.type_keys("3\r");
    let exit = term.wait_exit(WAIT);
    assert!(
        !exit.timed_out && exit.code.is_some_and(|code| code != 0),
        "{}",
        transcript(&term)
    );
    assert_eq!(
        snapshot(&hermes_home),
        before,
        "Hermes home (at remote-tokens) was modified or chmodded"
    );
    no_cast_frames(&f);
}

#[test]
fn nonexistent_hermes_home_and_regular_file_socket_trigger_recovery() {
    let f = Fixture::new();

    // Case 1: nonexistent HERMES_HOME with no executable on PATH.
    let missing_home = f.home().join("does-not-exist");
    for (args, expected_code) in [(&["-p", "hello"][..], 4), (&[][..], 1)] {
        let mut cmd = f.command(args);
        cmd.env("HERMES_HOME", &missing_home);
        let res = support::captured(cmd, WAIT);
        let out = text(&res);
        assert_eq!(res.status.code(), Some(expected_code), "{args:?}: {out}");
        assert!(out.contains("talaria setup"), "{args:?}: {out}");
    }

    // Case 2: regular file at ~/.hermes/gateway.sock (not a Unix socket).
    let hermes_dir = f.home().join(".hermes");
    fs::create_dir_all(&hermes_dir).unwrap();
    fs::write(hermes_dir.join("gateway.sock"), b"not a socket").unwrap();
    for (args, expected_code) in [(&["-p", "hello"][..], 4), (&[][..], 1)] {
        let res = support::captured(f.command(args), WAIT);
        let out = text(&res);
        assert_eq!(res.status.code(), Some(expected_code), "{args:?}: {out}");
        assert!(out.contains("talaria setup"), "{args:?}: {out}");
    }

    // Case 3: gateway.sock.path pointing to a regular file.
    fs::remove_file(hermes_dir.join("gateway.sock")).unwrap();
    let fake_sock = f.home().join("regular-file.sock");
    fs::write(&fake_sock, b"not a socket").unwrap();
    fs::write(
        hermes_dir.join("gateway.sock.path"),
        format!("{}\n", fake_sock.display()),
    )
    .unwrap();
    for (args, expected_code) in [(&["-p", "hello"][..], 4), (&[][..], 1)] {
        let res = support::captured(f.command(args), WAIT);
        let out = text(&res);
        assert_eq!(res.status.code(), Some(expected_code), "{args:?}: {out}");
        assert!(out.contains("talaria setup"), "{args:?}: {out}");
    }
}

#[test]
fn empty_stdin_print_and_bg_return_usage_exit_2_even_without_hermes() {
    let f = Fixture::new();

    for args in [
        &["-p"][..],
        &["-p", "--output-format", "json"],
        &["--bg"],
        &["--bg", "--output-format", "json"],
    ] {
        let res = support::captured(f.command(args), WAIT);
        assert_eq!(res.status.code(), Some(2), "{args:?}: {}", text(&res));
        assert!(
            res.stdout.is_empty(),
            "{args:?} wrote unexpected stdout: {:?}",
            String::from_utf8_lossy(&res.stdout)
        );
    }

    // Valid prompts with JSON output still return exit 4 + valid JSON naming talaria setup.
    let print_res = support::captured(f.command(&["-p", "ping", "--output-format", "json"]), WAIT);
    assert_eq!(print_res.status.code(), Some(4), "{}", text(&print_res));
    let print_json: serde_json::Value =
        serde_json::from_slice(&print_res.stdout).expect("valid print json");
    assert_eq!(print_json["exit_code"], 4);

    let bg_res = support::captured(
        f.command(&["--bg", "ping", "--output-format", "json"]),
        WAIT,
    );
    assert_eq!(bg_res.status.code(), Some(4), "{}", text(&bg_res));
    let bg_json: serde_json::Value = serde_json::from_slice(&bg_res.stdout).expect("valid bg json");
    assert_eq!(bg_json["status"], "not_started");
}

#[test]
fn auto_entry_forwards_requested_profile_to_probe_and_hermes_model() {
    let f = Fixture::new();
    let (home, gateway) = f.mock_home("profiled-home");
    let before = snapshot(&home);
    let binary = f.hermes("profiled-hermes");

    let mut term = f.terminal(&["--profile", "fixture"]).spawn();
    custom(&mut term, &binary, &home);
    expect(&mut term, "hermes --profile fixture model");
    term.type_keys("y\r");

    assert!(
        gateway.wait_request("session.create", 0, WAIT).is_some(),
        "{}",
        transcript(&term)
    );
    assert!(
        gateway.wait_request("model.options", 0, WAIT).is_some(),
        "provider readiness was never checked"
    );
    std::thread::sleep(std::time::Duration::from_secs(2));
    // The start also reads the lists of the other profiles, to say what finished meanwhile.
    let tickets = gateway.ticket_records();
    let mut connections = tickets
        .iter()
        .filter(|ticket| ticket.purpose != "native-http")
        .peekable();
    assert!(
        connections.peek().is_some()
            && connections.all(|ticket| ticket.profile_id.ends_with("/profiles/fixture")),
        "setup or live launch minted a ticket for the wrong profile: {tickets:?}"
    );
    let calls = fs::read_to_string(f.home().join("hermes.calls")).unwrap();
    assert!(
        calls.contains("--profile fixture model"),
        "expected `hermes --profile fixture model` call, got: {calls}"
    );
    assert_eq!(before, snapshot(&home));

    // Requesting an unserved profile must report unavailable rather than falling back to default.
    let f2 = Fixture::new();
    let (home2, gateway2) = f2.mock_home("unserved-home");
    let binary2 = f2.hermes("unserved-hermes");
    let mut term2 = f2.terminal(&["setup", "--profile", "nonexistent"]).spawn();
    custom(&mut term2, &binary2, &home2);
    expect(&mut term2, "could not verify model provider readiness");
    term2.type_keys("\r");
    let exit = term2.wait_exit(WAIT);
    assert!(
        !exit.timed_out && exit.code == Some(0),
        "{}",
        transcript(&term2)
    );
    assert!(
        gateway2.ticket_records().is_empty(),
        "unserved profile must not mint tickets for a fallback profile"
    );
}

#[test]
fn stale_socket_without_hermes_triggers_recovery() {
    use std::os::unix::net::UnixListener;

    let f = Fixture::new();
    let hermes_dir = f.home().join(".hermes");
    fs::create_dir_all(&hermes_dir).unwrap();
    let sock = hermes_dir.join("gateway.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o600)).unwrap();
    drop(listener);

    for (args, expected_code) in [(&["-p", "hello"][..], 4), (&[][..], 1)] {
        let res = support::captured(f.command(args), WAIT);
        let out = text(&res);
        assert_eq!(res.status.code(), Some(expected_code), "{args:?}: {out}");
        assert!(
            out.contains("talaria setup"),
            "stale ~/.hermes/gateway.sock must trigger setup recovery ({args:?}): {out}"
        );
    }

    // Same check when HERMES_HOME points at a directory containing a stale socket.
    let env_home = f.home().join("env-stale");
    fs::create_dir_all(&env_home).unwrap();
    let env_sock = env_home.join("gateway.sock");
    let env_listener = UnixListener::bind(&env_sock).unwrap();
    fs::set_permissions(&env_sock, fs::Permissions::from_mode(0o600)).unwrap();
    drop(env_listener);
    for (args, expected_code) in [(&["-p", "hello"][..], 4), (&[][..], 1)] {
        let mut cmd = f.command(args);
        cmd.env("HERMES_HOME", &env_home);
        let res = support::captured(cmd, WAIT);
        let out = text(&res);
        assert_eq!(res.status.code(), Some(expected_code), "{args:?}: {out}");
        assert!(
            out.contains("talaria setup"),
            "stale HERMES_HOME/gateway.sock must trigger setup recovery ({args:?}): {out}"
        );
    }
}

#[test]
fn interactive_no_ensure_reports_setup_for_stale_socket_and_regular_file() {
    for stale in [true, false] {
        let f = Fixture::new();
        let home = f.home().join(".hermes");
        fs::create_dir(&home).unwrap();
        let socket = home.join("gateway.sock");
        if stale {
            drop(std::os::unix::net::UnixListener::bind(&socket).unwrap());
        } else {
            fs::write(&socket, b"not a socket").unwrap();
        }
        fs::set_permissions(&socket, fs::Permissions::from_mode(0o600)).unwrap();
        let mut term = f.terminal(&["--no-ensure"]).spawn();
        let exit = term.wait_exit(WAIT);
        term.settle();
        let out = transcript(&term);
        assert_eq!(exit.code, Some(1), "{out}");
        assert_eq!(out.matches("talaria setup").count(), 1, "{out}");
        assert!(!out.contains("installer"), "{out}");
        assert!(!f.config.exists());
    }
}

fn refuse_ambiguous_home(dangling: bool) {
    let f = Fixture::new();
    let config_dir = f.config.parent().unwrap();
    fs::remove_dir(config_dir).unwrap();
    let home = if dangling {
        let link = f.home().join("hermes-link");
        symlink(config_dir, &link).unwrap();
        link
    } else {
        config_dir.join("../.talaria")
    };
    let binary = f.hermes("custom-hermes");
    let script = format!("export HERMES_HOME={home:?}; exec \"$TEST_TALARIA\" setup");
    let mut term = f.terminal(&[]).script(&script).spawn();
    menu(&mut term);
    term.type_keys(&format!("2\r{}\r\r\r", binary.display()));
    let exit = term.wait_exit(WAIT);
    term.settle();
    let out = transcript(&term);
    assert_eq!(exit.code, Some(1), "{out}");
    assert!(
        out.contains("Hermes home") && out.contains("ambiguous"),
        "{out}"
    );
    assert!(
        !config_dir.exists(),
        "created a directory before checking the Hermes home"
    );
}

#[test]
fn setup_refuses_dangling_hermes_home_before_creating_config_dir() {
    refuse_ambiguous_home(true);
}

#[test]
fn setup_refuses_missing_hermes_home_component_before_parent() {
    refuse_ambiguous_home(false);
}

#[test]
fn custom_adoption_never_writes_into_the_selected_home() {
    let f = Fixture::new();
    let env_hermes = f.home().join("env-hermes");
    fs::create_dir_all(&env_hermes).unwrap();
    let binary = f.hermes("custom-hermes");

    // Select `f.home()` itself as the Hermes home while a DIFFERENT `HERMES_HOME` is set in env.
    // `~/.talaria` sits inside `f.home()`, so saving would write into the newly selected home.
    let selected_home = f.home().to_path_buf();
    let sentinel = selected_home.join("hermes-sentinel");
    fs::write(&sentinel, b"readonly-selected").unwrap();
    let before = snapshot(&selected_home);

    let script = format!(
        "export HERMES_HOME={:?}; exec \"$TEST_TALARIA\" setup",
        env_hermes
    );
    let mut term = f.terminal(&[]).script(&script).spawn();
    menu(&mut term);
    term.type_keys(&format!(
        "2\r{}\r{}\r",
        binary.to_str().unwrap(),
        selected_home.to_str().unwrap()
    ));
    let exit = term.wait_exit(WAIT);
    term.settle();
    assert!(
        !exit.timed_out && exit.code.is_some_and(|code| code != 0),
        "setup must refuse writing ~/.talaria/config.toml inside the newly selected home: {}",
        transcript(&term)
    );
    assert!(
        transcript(&term).contains("Hermes home"),
        "{}",
        transcript(&term)
    );
    assert!(
        !f.config.exists(),
        "config.toml must not be created inside selected Hermes home"
    );
    assert_eq!(
        snapshot(&selected_home),
        before,
        "selected Hermes home was mutated"
    );
    no_cast_frames(&f);
}

#[test]
fn default_profile_is_passed_to_hermes_model() {
    let f = Fixture::new();
    let (home, _gateway) = f.mock_home("default-profile-home");
    let before = snapshot(&home);
    let binary = f.hermes("default-profile-hermes");

    let mut term = f.terminal(&["setup", "--profile", "default"]).spawn();
    custom(&mut term, &binary, &home);
    expect(&mut term, "hermes --profile default model");
    term.type_keys("y\r");
    let exit = term.wait_exit(WAIT);
    term.settle();
    assert!(
        !exit.timed_out && exit.code == Some(0),
        "{}",
        transcript(&term)
    );
    let calls = fs::read_to_string(f.home().join("hermes.calls")).unwrap();
    assert!(
        calls.contains("--profile default model"),
        "explicit --profile default must be passed to hermes model, got: {calls}"
    );
    assert_eq!(before, snapshot(&home));
    no_cast_frames(&f);
}

#[test]
fn legacy_unbound_tokens_require_sign_in_again() {
    let f = Fixture::new();
    let gateway = Gated::start();
    let dir = f.config.parent().unwrap();
    fs::write(&f.config, "[hermes]\ndefault_remote = 'work'\n").unwrap();
    fs::write(
        dir.join("remotes.toml"),
        format!("[remotes.work]\nurl = {:?}\n", gateway.base),
    )
    .unwrap();
    let legacy_dir = dir.join("remote-tokens");
    fs::create_dir_all(&legacy_dir).unwrap();
    fs::set_permissions(&legacy_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let legacy_file = legacy_dir.join("work.json");
    fs::write(
        &legacy_file,
        r#"{"version":1,"access_token":"legacy-access","refresh_token":"legacy-refresh","expires_at":4102444800,"provider":"basic","user_id":"legacy-user","saved_at":1}"#,
    )
    .unwrap();
    fs::set_permissions(&legacy_file, fs::Permissions::from_mode(0o600)).unwrap();

    let list = support::captured(f.command(&["remote", "list"]), WAIT);
    assert!(list.status.success(), "{}", text(&list));
    assert!(
        text(&list).contains("signed out"),
        "legacy unbound tokens must appear signed out: {}",
        text(&list)
    );

    for args in [
        &["--remote", "work"][..],
        &["remote", "status", "work"],
        &["setup", "--check"],
        &["doctor"],
    ] {
        let res = support::captured(f.command(args), WAIT);
        let out = text(&res);
        assert!(
            !res.status.success(),
            "legacy unbound tokens must not authenticate ({args:?}): {out}"
        );
        assert!(
            out.to_lowercase().contains("login") && out.contains("work"),
            "expected sign-in prompt for {args:?}, got: {out}"
        );
    }
    no_cast_frames(&f);
}
