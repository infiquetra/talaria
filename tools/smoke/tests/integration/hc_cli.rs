//! `HcCli` against the fake `hc` executable: the exact argument lists, recorded replies,
//! error mapping, key table, and inherited environment scrubbing.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use smoke::{HcCli, NewTab, PaneId, ReadSource, TabId, TermError, Terminal};

struct FakeHc {
    _root: tempfile::TempDir,
    state_dir: PathBuf,
    wrapper: PathBuf,
}

struct FakeHcBuilder {
    replies: BTreeMap<String, Vec<(&'static str, i32)>>,
    private_profile: bool,
}

impl FakeHcBuilder {
    fn new() -> Self {
        Self {
            replies: BTreeMap::new(),
            private_profile: false,
        }
    }

    /// For a fake the client is going to kill. A killed process can leave a coverage profile
    /// cut short, which would spoil the whole run's merge, so this fake writes its profile
    /// inside its own temporary folder instead of the run's collector.
    fn killed_by_the_client(mut self) -> Self {
        self.private_profile = true;
        self
    }

    fn reply(mut self, command: &str, file: &'static str, status: i32) -> Self {
        self.replies
            .entry(command.to_owned())
            .or_default()
            .push((file, status));
        self
    }

    fn build(self) -> FakeHc {
        let root = tempfile::tempdir().expect("temporary folder for fake hc");
        let state_dir = root.path().join("state");
        fs::create_dir(&state_dir).expect("create fake hc state folder");

        let mut map = serde_json::Map::new();
        for (command, items) in self.replies {
            let entries: Vec<Value> = items
                .into_iter()
                .map(|(file, status)| json!({ "file": file, "status": status }))
                .collect();
            map.insert(command, Value::Array(entries));
        }
        fs::write(
            state_dir.join("replies.json"),
            Value::Object(map).to_string(),
        )
        .expect("write replies.json");

        let wrapper = root.path().join("hc");
        let fake_exe = PathBuf::from(env!("CARGO_BIN_EXE_fake-hc"));
        let profile = if self.private_profile {
            let pattern = root.path().join("profiles").join("%p-%m.profraw");
            format!(
                "LLVM_PROFILE_FILE={}\nexport LLVM_PROFILE_FILE\n",
                shell_quote(&pattern.to_string_lossy())
            )
        } else {
            String::new()
        };
        // `exec` keeps the process id, so `pid` names the fake itself.
        let body = format!(
            "#!/bin/sh\nFAKE_HC_DIR={dir}\nexport FAKE_HC_DIR\n{profile}\
             printf '%s' \"$$\" > \"$FAKE_HC_DIR/pid\"\n\
             printf '%s' \"$LLVM_PROFILE_FILE\" > \"$FAKE_HC_DIR/profile-target\"\n\
             exec {exe} \"$@\"\n",
            dir = shell_quote(&state_dir.to_string_lossy()),
            exe = shell_quote(&fake_exe.to_string_lossy()),
        );
        write_executable(&wrapper, &body);

        FakeHc {
            _root: root,
            state_dir,
            wrapper,
        }
    }
}

impl FakeHc {
    fn builder() -> FakeHcBuilder {
        FakeHcBuilder::new()
    }

    fn executable(&self) -> &Path {
        &self.wrapper
    }

    fn log(&self) -> Vec<Vec<String>> {
        read_json_lines(&self.state_dir.join("log"))
    }

    fn env_log(&self) -> Vec<Vec<String>> {
        read_json_lines(&self.state_dir.join("env.log"))
    }

    /// The process id of the last fake this wrapper started.
    fn pid(&self) -> u32 {
        fs::read_to_string(self.state_dir.join("pid"))
            .expect("the wrapper recorded its process id")
            .parse()
            .expect("a process id")
    }

    /// Where the last fake was told to write its coverage profile; empty when nowhere.
    fn profile_target(&self) -> String {
        fs::read_to_string(self.state_dir.join("profile-target"))
            .expect("the wrapper recorded its profile destination")
    }
}

/// Whether a process with this id still exists.
fn process_exists(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("run kill -0")
        .success()
}

/// The profiles one process left in the run's coverage collector, or `None` when this run is
/// not collecting coverage. The collector is the folder of this process's own
/// `LLVM_PROFILE_FILE`; a file belongs to `pid` when its name starts as the pattern does with
/// the process id filled in.
fn collector_profiles_of(pid: u32) -> Option<Vec<PathBuf>> {
    let pattern = PathBuf::from(std::env::var_os("LLVM_PROFILE_FILE")?);
    let name = pattern.file_name()?.to_str()?;
    let (before, _) = name.split_once("%p")?;
    if before.contains('%') {
        return None;
    }
    let prefix = format!("{before}{pid}");
    let mut found = Vec::new();
    for entry in fs::read_dir(pattern.parent()?).ok()? {
        let path = entry.ok()?.path();
        let file = path.file_name()?.to_string_lossy().into_owned();
        let next_is_digit = file
            .strip_prefix(&prefix)
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
        if file.starts_with(&prefix) && !next_is_digit {
            found.push(path);
        }
    }
    Some(found)
}

/// The toolchain's `llvm-profdata`, when the component is installed.
fn llvm_profdata() -> Option<PathBuf> {
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(rustc)
        .args(["--print", "target-libdir"])
        .output()
        .ok()?;
    let libdir = PathBuf::from(String::from_utf8(output.stdout).ok()?.trim());
    let tool = libdir.parent()?.join("bin").join("llvm-profdata");
    tool.is_file().then_some(tool)
}

/// A fake that ended on its own left a profile the merge can read, in the collector.
fn assert_collector_profile_is_readable(pid: u32) {
    let Some(profiles) = collector_profiles_of(pid) else {
        return;
    };
    assert!(
        !profiles.is_empty(),
        "process {pid} ended on its own and left no profile in the collector"
    );
    let Some(tool) = llvm_profdata() else {
        return;
    };
    for profile in profiles {
        let shown = Command::new(&tool)
            .arg("show")
            .arg(&profile)
            .output()
            .expect("run llvm-profdata");
        assert!(
            shown.status.success(),
            "{}: {}",
            profile.display(),
            String::from_utf8_lossy(&shown.stderr)
        );
    }
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Writes an executable script.
///
/// The file is written by a child process, never by this one. Tests run on many threads and
/// each starts processes; a process started while this one held the script open for writing
/// would inherit that handle for a moment, and running the script in that moment fails with
/// "Text file busy".
fn write_executable(path: &Path, body: &str) {
    use std::io::Write as _;
    let mut writer = Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("start the script writer");
    writer
        .stdin
        .take()
        .expect("script writer input")
        .write_all(body.as_bytes())
        .expect("write executable");
    assert!(
        writer.wait().expect("script writer").success(),
        "write executable"
    );
}

fn read_json_lines(path: &Path) -> Vec<Vec<String>> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| serde_json::from_str::<Vec<String>>(line).ok())
        .collect()
}

fn read_recording(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/support/hc_recordings")
        .join(name);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read recording {name}: {error}"))
}

fn read_recording_json(name: &str) -> Value {
    let text = read_recording(name);
    serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("cannot parse recording {name} as JSON: {error}"))
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn text(path: &Path) -> &str {
    path.to_str().expect("the temporary folder is valid text")
}

fn expected_foreground(recording: &Value) -> Vec<String> {
    let argv: Vec<&str> = recording["foreground"]["argv"]
        .as_array()
        .expect("foreground.argv array")
        .iter()
        .map(|item| item.as_str().expect("argv string"))
        .collect();
    if argv.is_empty() {
        Vec::new()
    } else {
        vec![argv.join(" ")]
    }
}

#[test]
fn check_runs_hc_ls() {
    let fake = FakeHc::builder().reply("ls", "ls.json", 0).build();
    let client = HcCli::new(fake.executable());

    assert_eq!(client.check(), Ok(()));
    assert_eq!(fake.log(), vec![args(&["ls"])]);
}

#[test]
fn version_trims_and_is_empty_on_failure() {
    let fake = FakeHc::builder()
        .reply("--version", "version.txt", 0)
        .reply("--version", "keys_unknown.json", 6)
        .build();
    let client = HcCli::new(fake.executable());

    let expected = read_recording("version.txt");
    assert_eq!(client.version(), expected.trim());
    assert_eq!(client.version(), "");
    assert_eq!(fake.log(), vec![args(&["--version"]), args(&["--version"])]);
}

#[test]
fn send_keys_passes_each_key() {
    let fake = FakeHc::builder().reply("keys", "keys_ok.json", 0).build();
    let client = HcCli::new(fake.executable());
    let pane = PaneId("term_x".to_owned());

    client
        .send_keys(&pane, &["esc", "enter"])
        .expect("send_keys");

    assert_eq!(fake.log(), vec![args(&["keys", "term_x", "esc", "enter"])]);
}

#[test]
fn single_character_uses_keys_not_send() {
    let fake = FakeHc::builder()
        .reply("keys", "keys_blocked.json", 0)
        .build();
    let client = HcCli::new(fake.executable());
    let pane = PaneId("term_x".to_owned());

    client.send_text(&pane, "1").expect("send_text");

    let log = fake.log();
    assert_eq!(log, vec![args(&["keys", "term_x", "1"])]);
    assert!(
        !log.iter()
            .any(|entry| entry.first().is_some_and(|cmd| cmd == "send"))
    );
}

#[test]
fn read_uses_hc_read_without_a_source() {
    let fake = FakeHc::builder()
        .reply("read", "read_screen.txt", 0)
        .reply("read", "read_lines.txt", 0)
        .build();
    let client = HcCli::new(fake.executable());
    let pane = PaneId("term_x".to_owned());

    let screen = client
        .read(&pane, ReadSource::Visible, None)
        .expect("read visible");
    assert_eq!(screen, read_recording("read_screen.txt"));

    let recent = client
        .read(&pane, ReadSource::RecentUnwrapped, Some(5))
        .expect("read lines");
    assert_eq!(recent, read_recording("read_lines.txt"));

    let log = fake.log();
    assert_eq!(
        log,
        vec![
            args(&["read", "term_x"]),
            args(&["read", "term_x", "--lines", "5"]),
        ]
    );
    for entry in &log {
        assert!(
            !entry.iter().any(|arg| matches!(
                arg.as_str(),
                "--source" | "visible" | "recent" | "recent-unwrapped"
            )),
            "hc read must not pass --source or a source name: {entry:?}"
        );
    }
}

#[test]
fn close_runs_kill_then_rm() {
    let fake = FakeHc::builder()
        .reply("kill", "kill_live.json", 0)
        .reply("rm", "rm_finished.json", 0)
        .build();
    let client = HcCli::new(fake.executable());

    client
        .close_tab(&TabId("term_x".to_owned()))
        .expect("close_tab");

    assert_eq!(
        fake.log(),
        vec![args(&["kill", "term_x"]), args(&["rm", "term_x"])]
    );
}

#[test]
fn close_continues_after_a_failed_kill() {
    let fake = FakeHc::builder()
        .reply("run", "run_split.json", 0)
        .reply("kill", "get_removed.json", 3)
        .reply("kill", "get_removed.json", 3)
        .reply("rm", "rm_finished.json", 0)
        .reply("rm", "rm_finished.json", 0)
        .reply("rm", "rm_finished.json", 0)
        .build();
    let client = HcCli::new(fake.executable());
    let cwd = tempfile::tempdir().expect("temporary working folder");

    let split_addr = read_recording_json("run_split.json")["address"]
        .as_str()
        .expect("run_split.json address")
        .to_owned();
    let split = client
        .split_pane(&PaneId("term_x".to_owned()), cwd.path())
        .expect("split_pane");
    assert_eq!(split, PaneId(split_addr.clone()));

    let error = client
        .close_tab(&TabId("term_x".to_owned()))
        .expect_err("failed kill returns error");
    let expected_stderr = read_recording("get_removed.json").trim().to_owned();
    assert_eq!(error, TermError::Io(expected_stderr));

    assert_eq!(
        fake.log(),
        vec![
            args(&["run", "--bg", "--no-parent", "--cwd", text(cwd.path())]),
            args(&["kill", &split_addr]),
            args(&["rm", &split_addr]),
            args(&["kill", "term_x"]),
            args(&["rm", "term_x"]),
        ]
    );

    client
        .close_tab(&TabId("term_x".to_owned()))
        .expect("second close_tab");
    let log = fake.log();
    assert_eq!(
        &log[5..],
        &[args(&["kill", "term_x"]), args(&["rm", "term_x"])]
    );
    assert!(
        !log[5..].iter().any(|entry| entry.contains(&split_addr)),
        "second close_tab must not log split address {split_addr}: {log:?}"
    );
}

#[test]
fn create_tab_parses_the_json_address() {
    let fake = FakeHc::builder()
        .reply("run", "run_bg.json", 0)
        .reply("run", "version.txt", 0)
        .build();
    let client = HcCli::new(fake.executable());
    let cwd = tempfile::tempdir().expect("temporary working folder");

    let expected_addr = read_recording_json("run_bg.json")["address"]
        .as_str()
        .expect("run_bg.json address")
        .to_owned();
    let created = client
        .create_tab("talaria-smoke-abc", cwd.path())
        .expect("create_tab");
    assert_eq!(
        created,
        NewTab {
            tab: TabId(expected_addr.clone()),
            pane: PaneId(expected_addr),
        }
    );

    let second = client.create_tab("talaria-smoke-abc", cwd.path());
    assert!(
        matches!(second, Err(TermError::Parse(_))),
        "expected Parse error, got {second:?}"
    );

    let expected_call = args(&[
        "run",
        "--bg",
        "--no-parent",
        "--name",
        "talaria-smoke-abc",
        "--cwd",
        text(cwd.path()),
    ]);
    assert_eq!(fake.log(), vec![expected_call.clone(), expected_call]);
}

#[test]
fn split_pane_has_no_name() {
    let fake = FakeHc::builder().reply("run", "run_split.json", 0).build();
    let client = HcCli::new(fake.executable());
    let cwd = tempfile::tempdir().expect("temporary working folder");

    let expected_addr = read_recording_json("run_split.json")["address"]
        .as_str()
        .expect("run_split.json address")
        .to_owned();
    let pane = client
        .split_pane(&PaneId("term_x".to_owned()), cwd.path())
        .expect("split_pane");
    assert_eq!(pane, PaneId(expected_addr));

    let log = fake.log();
    assert_eq!(
        log,
        vec![args(&[
            "run",
            "--bg",
            "--no-parent",
            "--cwd",
            text(cwd.path()),
        ])]
    );
    assert!(!log[0].iter().any(|arg| arg == "--name"));
}

#[test]
fn foreground_and_pane_get_read_hc_get() {
    let fake = FakeHc::builder()
        .reply("get", "get_shell.json", 0)
        .reply("get", "get_shell.json", 0)
        .reply("get", "get_idle.json", 0)
        .reply("get", "get_idle.json", 0)
        .build();
    let client = HcCli::new(fake.executable());
    let pane = PaneId("term_x".to_owned());

    let shell = read_recording_json("get_shell.json");
    let idle = read_recording_json("get_idle.json");

    let fg_shell = client.foreground(&pane);
    assert_ne!(
        fg_shell,
        Err(TermError::Parse("pane get is not supported".to_owned()))
    );
    assert_eq!(
        fg_shell.expect("first foreground"),
        expected_foreground(&shell)
    );

    let pg_shell = client.pane_get(&pane);
    assert_ne!(
        pg_shell,
        Err(TermError::Parse("pane get is not supported".to_owned()))
    );
    assert_eq!(pg_shell.expect("first pane_get"), "\n");

    let fg_idle = client.foreground(&pane);
    assert_ne!(
        fg_idle,
        Err(TermError::Parse("pane get is not supported".to_owned()))
    );
    assert_eq!(
        fg_idle.expect("second foreground"),
        expected_foreground(&idle)
    );

    let pg_idle = client.pane_get(&pane);
    assert_ne!(
        pg_idle,
        Err(TermError::Parse("pane get is not supported".to_owned()))
    );
    let app = idle["status"]["app"].as_str().expect("status.app");
    let state = idle["status"]["state"].as_str().expect("status.state");
    assert_eq!(pg_idle.expect("second pane_get"), format!("{app}\n{state}"));

    let expected_call = args(&["get", "term_x", "--json"]);
    assert_eq!(
        fake.log(),
        vec![
            expected_call.clone(),
            expected_call.clone(),
            expected_call.clone(),
            expected_call,
        ]
    );
}

#[test]
fn missing_executable_is_not_found() {
    let dir = tempfile::tempdir().expect("temporary folder");
    let missing = dir.path().join("no-such-hc");
    let missing_text = text(&missing);
    let client = HcCli::new(&missing);
    let pane = PaneId("term_x".to_owned());
    let tab = TabId("term_x".to_owned());

    let answers = [
        ("check", client.check()),
        ("send_keys", client.send_keys(&pane, &["esc"])),
        (
            "read",
            client.read(&pane, ReadSource::Visible, None).map(|_| ()),
        ),
        ("close_tab", client.close_tab(&tab)),
        (
            "create_tab",
            client.create_tab("label", dir.path()).map(|_| ()),
        ),
        (
            "split_pane",
            client.split_pane(&pane, dir.path()).map(|_| ()),
        ),
        ("run", client.run(&pane, "echo hi")),
        ("send_text keys", client.send_text(&pane, "hi")),
        ("send_text framed", client.send_text(&pane, "@!_:?")),
        ("foreground", client.foreground(&pane).map(|_| ())),
        ("pane_get", client.pane_get(&pane).map(|_| ())),
    ];
    for (name, answer) in answers {
        match answer {
            Err(TermError::NotFound(message)) => assert!(
                message.contains(missing_text),
                "{name}: NotFound message must contain {missing_text:?}, got {message:?}"
            ),
            other => panic!("{name}: expected NotFound, got {other:?}"),
        }
    }
}

#[test]
fn tab_exists_reads_piped_ls() {
    let fake = FakeHc::builder()
        .reply("ls", "ls.json", 0)
        .reply("ls", "ls.json", 0)
        .reply("ls", "ls.json", 0)
        .reply("ls", "version.txt", 0)
        .build();
    let client = HcCli::new(fake.executable());

    let ls_doc = read_recording_json("ls.json");
    let live_addresses: Vec<String> = ls_doc["terminals"]
        .as_array()
        .expect("ls.json terminals array")
        .iter()
        .filter(|entry| entry["state"].as_str() == Some("live"))
        .map(|entry| {
            entry["address"]
                .as_str()
                .expect("live entry address")
                .to_owned()
        })
        .collect();
    assert!(!live_addresses.is_empty());

    for address in &live_addresses {
        assert_eq!(client.tab_exists(&TabId(address.clone())), Ok(true));
    }
    assert_eq!(client.tab_exists(&TabId("other".to_owned())), Ok(false));

    let invalid = client.tab_exists(&TabId("other".to_owned()));
    assert!(
        matches!(invalid, Err(TermError::Parse(_))),
        "expected Parse error, got {invalid:?}"
    );

    let log = fake.log();
    assert_eq!(log.len(), live_addresses.len() + 2);
    for entry in &log {
        assert_eq!(entry, &args(&["ls"]));
        assert!(!entry.iter().any(|arg| arg == "--json"));
    }
}

#[test]
fn run_sends_into_the_existing_terminal() {
    let fake = FakeHc::builder().reply("send", "send_idle.json", 0).build();
    let client = HcCli::new(fake.executable());
    let pane = PaneId("term_x".to_owned());

    client.run(&pane, "echo hi").expect("run");

    let log = fake.log();
    assert_eq!(log, vec![args(&["send", "term_x", "echo hi"])]);
    assert_eq!(log[0].len(), 3);
    assert!(!log[0].iter().any(|arg| arg == "run"));
}

#[test]
fn send_text_uses_the_key_table() {
    let fake = FakeHc::builder()
        .reply("keys", "keys_ok.json", 0)
        .reply("keys", "keys_ok.json", 0)
        .reply("keys", "keys_ok.json", 0)
        .reply("keys", "keys_ok.json", 0)
        .build();
    let client = HcCli::new(fake.executable());
    let pane = PaneId("term_x".to_owned());

    client.send_text(&pane, "ab").expect("send ab");
    client.send_text(&pane, "a b").expect("send a b");
    client.send_text(&pane, "A").expect("send A");
    client
        .send_text(&pane, "',-./;=[\\]`")
        .expect("send supported punctuation");
    assert_eq!(client.send_text(&pane, ""), Ok(()));

    assert_eq!(
        fake.log(),
        vec![
            args(&["keys", "term_x", "a", "b"]),
            args(&["keys", "term_x", "a", "space", "b"]),
            args(&["keys", "term_x", "shift+a"]),
            args(&[
                "keys", "term_x", "'", ",", "-", ".", "/", ";", "=", "[", "\\", "]", "`"
            ]),
        ]
    );
}

#[test]
fn child_drops_hc_identity() {
    let fake = FakeHc::builder().reply("ls", "ls.json", 0).build();

    let output = Command::new(env!("CARGO_BIN_EXE_hc-env-probe"))
        .arg(fake.executable())
        .env("HC_TERMINAL_ID", "term_x")
        .env("HC_SCOPE", "scope")
        .output()
        .expect("run hc-env-probe");
    assert!(
        output.status.success(),
        "hc-env-probe failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    assert_eq!(fake.log(), vec![args(&["ls"])]);
    assert_eq!(fake.env_log(), vec![Vec::<String>::new()]);
}

#[test]
fn punctuation_and_utf8_use_framed_attach_without_enter() {
    for automatic_input in [Some(true), Some(false), None] {
        let fake = FakeHc::builder().build();
        fs::write(
            fake.state_dir.join("connect.json"),
            json!({ "automatic_input": automatic_input }).to_string(),
        )
        .unwrap();
        let client = HcCli::new(fake.executable());
        let text = "ab @!_:? \"(c)\" café 日本語";
        client
            .send_text(&PaneId("term_x".to_owned()), text)
            .expect("framed UTF-8 input");
        assert_eq!(
            fs::read(fake.state_dir.join("input.bin")).unwrap(),
            text.as_bytes()
        );
        assert_eq!(fake.log(), vec![args(&["connect"])]);
        assert!(
            fake.state_dir.join("connect-exited").exists(),
            "delivery must wait for EOF and child exit"
        );
        // A fake that is not killed keeps writing to the run's collector.
        assert_eq!(
            fake.profile_target(),
            std::env::var("LLVM_PROFILE_FILE").unwrap_or_default()
        );
        assert!(!process_exists(fake.pid()));
        assert_collector_profile_is_readable(fake.pid());
    }
}

#[test]
fn framed_input_rejects_failed_hello_attach_and_child_exit() {
    // The client kills the fake on the first three: it refuses the reply while the fake is
    // still running or on its way out. On the last the fake ends by itself with a failure.
    for (config, killed, reason) in [
        (
            json!({ "hello_error": true }),
            true,
            "hc connect did not accept framed hello",
        ),
        (
            json!({ "framed": false }),
            true,
            "hc connect did not accept framed hello",
        ),
        (json!({ "attach_error": true }), true, "hc terminal.attach"),
        (
            json!({ "exit_failure": true }),
            false,
            "hc connect: exit status",
        ),
    ] {
        let builder = FakeHc::builder();
        let fake = if killed {
            builder.killed_by_the_client().build()
        } else {
            builder.build()
        };
        fs::write(fake.state_dir.join("connect.json"), config.to_string()).unwrap();
        let error = HcCli::new(fake.executable())
            .send_text(&PaneId("term_x".to_owned()), "@!_:?")
            .expect_err("failed connect must be reported");
        match (&error, killed) {
            (TermError::Parse(text), true) | (TermError::Io(text), false) => {
                assert!(text.contains(reason), "{config}: {text}");
            }
            _ => panic!("{config}: {error:?}"),
        }
        assert_eq!(fake.log(), vec![args(&["connect"])]);
        let pid = fake.pid();
        assert!(!process_exists(pid), "{config}: the fake is still running");

        let inherited = std::env::var("LLVM_PROFILE_FILE").unwrap_or_default();
        if killed {
            let target = fake.profile_target();
            assert!(
                Path::new(&target).starts_with(fake._root.path()),
                "{config}: a fake that is killed must keep its profile to itself: {target:?}"
            );
            assert!(target.contains("%p") && target.contains("%m"), "{target:?}");
            assert_eq!(
                collector_profiles_of(pid).unwrap_or_default(),
                Vec::<PathBuf>::new(),
                "{config}: a killed fake left a profile in the collector"
            );
        } else {
            assert_eq!(fake.profile_target(), inherited, "{config}");
            assert_collector_profile_is_readable(pid);
        }
    }
}

#[test]
fn collector_profiles_are_matched_by_whole_process_id() {
    // Process 12 must not claim the profile of process 123.
    let Some(mine) = collector_profiles_of(std::process::id()) else {
        return;
    };
    // This process has not ended, so it has written nothing yet.
    assert_eq!(mine, Vec::<PathBuf>::new());
}

#[test]
fn framed_child_drops_hc_identity() {
    let fake = FakeHc::builder().build();
    let output = Command::new(env!("CARGO_BIN_EXE_hc-env-probe"))
        .arg(fake.executable())
        .arg("@!_:?")
        .env("HC_TERMINAL_ID", "term_x")
        .env("HC_SCOPE", "scope")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fake.env_log(), vec![Vec::<String>::new()]);
    assert_eq!(
        fs::read(fake.state_dir.join("input.bin")).unwrap(),
        b"@!_:?"
    );
}

#[test]
fn read_strips_only_a_trailing_incomplete_footer() {
    let footer = "[hc] incomplete: older output may be missing";
    let cases = [
        ("output\nprompt$\n".to_owned(), "output\nprompt$\n"),
        ("output\nprompt$".to_owned(), "output\nprompt$"),
        (format!("output\nprompt$\n{footer}\n"), "output\nprompt$\n"),
        (format!("output\nprompt$\n{footer}"), "output\nprompt$\n"),
        (
            format!("output\r\nprompt$\r\n{footer}\r\n"),
            "output\r\nprompt$\r\n",
        ),
        (
            format!("{footer}\noutput\n"),
            "[hc] incomplete: older output may be missing\noutput\n",
        ),
        (
            format!("prompt$ {footer}\n"),
            "prompt$ [hc] incomplete: older output may be missing\n",
        ),
        (format!("{footer}\n"), ""),
        (String::new(), ""),
    ];
    let fake = FakeHc::builder().build();
    let capture = fake.state_dir.join("read.txt");
    let replies: Vec<_> = cases
        .iter()
        .map(|_| json!({"file": capture, "status": 0}))
        .collect();
    fs::write(
        fake.state_dir.join("replies.json"),
        json!({"read": replies}).to_string(),
    )
    .unwrap();
    let client = HcCli::new(fake.executable());
    for (output, expected) in cases {
        fs::write(&capture, &output).unwrap();
        assert_eq!(
            client.read(
                &PaneId("term_x".to_owned()),
                ReadSource::RecentUnwrapped,
                Some(3000)
            ),
            Ok(expected.to_owned()),
            "capture: {output:?}"
        );
    }
}
