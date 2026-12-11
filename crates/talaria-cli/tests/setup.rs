//! Guided setup through the installed command's cooked terminal and batch entry points.
#![cfg(unix)]

#[path = "../../talaria-app/tests/support/capabilities_fixture.rs"]
mod capabilities_fixture;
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

const WAIT: Duration = Duration::from_secs(5);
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
    assert!(
        wait_until(|| transcript(term).to_lowercase().contains(&lower) || term.exited())
            && transcript(term).to_lowercase().contains(&lower),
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
    assert_eq!(config["hermes"]["binary"].as_str(), binary.to_str());
    assert_eq!(config["hermes"]["home"].as_str(), home.to_str());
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
        wait_until(
            || fs::read_to_string(&f.config).is_ok_and(|s| s.contains(binary.to_str().unwrap()))
        ),
        "{}",
        transcript(&term)
    );
    let new = fs::read_to_string(&f.config).unwrap();
    assert!(new.starts_with(prefix) && new.ends_with(suffix), "{new}");
    assert_eq!(
        toml::from_str::<toml::Table>(&new).unwrap()["hermes"]["home"].as_str(),
        home.to_str()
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
    expect(&mut term, "talaria remote login work");
    assert!(!transcript(&term).to_lowercase().contains("install hermes"));
    let doctor = support::captured(f.command(&["doctor"]), WAIT);
    assert!(
        text(&doctor).contains("work") && text(&doctor).to_lowercase().contains("remote"),
        "{}",
        text(&doctor)
    );
    for args in [
        &["-p", "ping"][..],
        &["--bg", "ping"],
        &["--bg", "--worktree", "ping"],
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
fn explicit_profile_uses_local_hermes_even_with_default_remote() {
    for args in [
        &["--profile", "fixture", "-p", "ping"][..],
        &["--profile", "fixture", "--bg", "ping"],
        &[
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
        let status = Command::new(env!("CARGO"))
            .args([
                "build",
                "--locked",
                "-p",
                "hermes-client",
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
    let store = TokenStore::new(dir, RemoteName::parse("work").unwrap());
    assert!(
        wait_until(|| store.path().exists()),
        "remote did not complete sign-in"
    );
    assert!(wait_until(
        || fs::read_to_string(&f.config).is_ok_and(|s| s.contains("default_remote"))
    ));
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
    assert_eq!(store.load().unwrap().unwrap().user_id, "fixture-user");
    assert_eq!(store.path().metadata().unwrap().mode() & 0o777, 0o600);
    assert_eq!(
        dir.join("remote-tokens").metadata().unwrap().mode() & 0o777,
        0o700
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
