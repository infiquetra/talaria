//! The agent diagnostics command.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

fn mock_binary() -> PathBuf {
    static BINARY: OnceLock<PathBuf> = OnceLock::new();
    BINARY
        .get_or_init(|| {
            if let Some(path) = std::env::var_os("TALARIA_MOCK_ACP_BIN") {
                return path.into();
            }
            let target = std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"));
            let binary = target.join("debug/mock-acp-agent");
            if !binary.is_file() {
                let status = crate::nested_cargo::cargo()
                    .args(["build", "-p", "talaria-app", "--bin", "mock-acp-agent"])
                    .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
                    .status()
                    .expect("build mock agent");
                assert!(status.success(), "mock agent build");
            }
            binary
        })
        .clone()
}

fn run(root: &Path, args: &[&str], mode: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_talaria"))
        .args(args)
        .env("HOME", root)
        .env("HERMES_HOME", root)
        .env("TALARIA_MOCK_ACP_MODE", mode)
        .env("TALARIA_MOCK_ACP_LOG", root.join("log.jsonl"))
        .env("TALARIA_MOCK_ACP_PID_FILE", root.join("pid"))
        .env_remove("TALARIA_MOCK_ACP_SCRIPT")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("talaria command");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if child.try_wait().expect("process status").is_some() {
            break;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("diagnostics command timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().expect("command output")
}
fn config(root: &Path, text: &str) {
    std::fs::create_dir_all(root.join(".talaria")).expect("config directory");
    std::fs::write(root.join(".talaria/config.toml"), text).expect("configuration");
}
fn agent_config(binary: &Path) -> String {
    let command = serde_json::to_string(&binary.to_string_lossy()).expect("quoted command");
    format!(
        "[[acp.agents]]\nid = \"fixture\"\ndisplay_name = \"Fixture Agent\"\ncommand = {command}\n"
    )
}
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
fn log(root: &Path) -> Vec<Value> {
    std::fs::read_to_string(root.join("log.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

#[test]
fn agents_lists_configured_agents() {
    let tmp = tempfile::tempdir().expect("temporary directory");
    let first = agent_config(&mock_binary());
    let rest = "\n[[acp.agents]]\nid = \"missing\"\ndisplay_name = \"Missing Agent\"\ncommand = \"missing-agent-acp\"\n\n[[acp.agents]]\nid = \"empty\"\ncommand = \"  \"\n\n[[acp.agents]]\nid = \"fixture\"\ndisplay_name = \"Duplicate\"\ncommand = \"another-command\"\n";
    config(tmp.path(), &format!("{first}{rest}"));
    let out = run(tmp.path(), &["acp", "agents"], "");
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        text(&out.stdout),
        "fixture: Fixture Agent - ok\nmissing: Missing Agent - missing: command \"missing-agent-acp\" not found\n"
    );
}

#[test]
fn probe_handshakes_without_a_session() {
    let tmp = tempfile::tempdir().expect("temporary directory");
    config(tmp.path(), &agent_config(&mock_binary()));
    let out = run(tmp.path(), &["acp", "agents", "--probe"], "");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        text(&out.stdout),
        "fixture: Fixture Agent - ok - Mock Agent, protocol 1\n"
    );
    let events = log(tmp.path());
    let init = events
        .iter()
        .find_map(|v| v.get("seen").filter(|m| m["method"] == "initialize"))
        .expect("initialization");
    assert_eq!(
        init["params"]["clientCapabilities"],
        serde_json::json!({"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false})
    );
    assert!(events.iter().all(
        |v| v.pointer("/seen/method") != Some(&Value::from("session/new"))
            && v.pointer("/seen/method") != Some(&Value::from("authenticate"))
    ));
    assert_eq!(
        events.last().expect("counts")["counts"],
        serde_json::json!({"session/new":0,"authenticate":0})
    );
}

#[test]
fn probe_wrong_version_exits_one() {
    let tmp = tempfile::tempdir().expect("temporary directory");
    config(tmp.path(), &agent_config(&mock_binary()));
    let out = run(tmp.path(), &["acp", "agents", "--probe"], "wrong_version");
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stdout).is_empty());
    let error = text(&out.stderr);
    assert!(error.contains('1') && error.contains("99"));
    let pid = std::fs::read_to_string(tmp.path().join("pid")).expect("agent pid");
    assert!(
        !Command::new("kill")
            .args(["-0", pid.trim()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("pid check")
            .success()
    );
}

/// The reason an agent gives for stopping is the last thing it writes, so the probe must read to
/// the end of its diagnostics even when the process is already gone.
#[test]
fn probe_failure_shows_the_last_line_the_agent_wrote() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().expect("temporary directory");
    let agent = tmp.path().join("agent.sh");
    std::fs::write(
        &agent,
        "#!/bin/sh\nyes 'starting up' | head -n 300 >&2\necho 'sign in first' >&2\nexit 1\n",
    )
    .expect("agent script");
    std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o755)).expect("agent mode");
    config(tmp.path(), &agent_config(&agent));
    // `output` reads while the command runs; this much text can fill a pipe nobody reads.
    let out = Command::new(env!("CARGO_BIN_EXE_talaria"))
        .args(["acp", "agents", "--probe"])
        .env("HOME", tmp.path())
        .env("HERMES_HOME", tmp.path())
        .stdin(Stdio::null())
        .output()
        .expect("probe command");
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("sign in first"),
        "the last line is missing after {} bytes of diagnostics",
        stderr.len()
    );
}

#[test]
fn probe_failure_diagnostics_are_sanitized() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().expect("temporary directory");
    let child = tmp.path().join("child.py");
    let child_payload = diagnostic("child-stderr");
    let child_literal =
        serde_json::to_string(&format!("{child_payload}\n")).expect("child literal");
    std::fs::write(
        &child,
        format!(
            "#!/usr/bin/env python3\nimport sys\nsys.stderr.write({child_literal})\nsys.stderr.flush()\nraise SystemExit(1)\n"
        ),
    )
    .expect("child script");
    std::fs::set_permissions(&child, std::fs::Permissions::from_mode(0o755)).expect("child mode");
    let broken = tmp.path().join("broken");
    std::fs::write(&broken, "#!/no/such/talaria-interp\n").expect("broken script");
    std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o755)).expect("broken mode");
    let spawn_payload = diagnostic("spawn-error");
    #[derive(serde::Serialize)]
    struct Root {
        acp: Agents,
    }
    #[derive(serde::Serialize)]
    struct Agents {
        agents: Vec<Agent>,
    }
    #[derive(serde::Serialize)]
    struct Agent {
        id: &'static str,
        display_name: String,
        command: String,
    }
    let document = toml::to_string(&Root {
        acp: Agents {
            agents: vec![
                Agent {
                    id: "child",
                    display_name: "Child".into(),
                    command: child.display().to_string(),
                },
                Agent {
                    id: "spawn",
                    display_name: spawn_payload,
                    command: broken.display().to_string(),
                },
            ],
        },
    })
    .expect("configuration text");
    config(tmp.path(), &document);
    let out = Command::new(env!("CARGO_BIN_EXE_talaria"))
        .args(["acp", "agents", "--probe"])
        .env("HOME", tmp.path())
        .env("HERMES_HOME", tmp.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("probe command");
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("probe failed"),
        "diagnostic missing: {stderr:?}"
    );
    assert_marked(&stderr, "child-stderr");
    assert_marked(&stderr, "spawn-error");
    assert!(
        !stderr.contains('\u{240a}'),
        "newline was replaced with a stand-in: {stderr:?}"
    );
    for character in stderr.chars() {
        let code = u32::from(character);
        if character == '\n' {
            continue;
        }
        assert!(
            code > 0x1f
                && code != 0x7f
                && !(0x80..=0x9f).contains(&code)
                && !matches!(
                    character,
                    '\u{2028}' | '\u{2029}' | '\u{200b}' | '\u{200d}' | '\u{2060}' | '\u{2800}'
                ),
            "raw control U+{code:04X} in {stderr:?}"
        );
    }
    assert!(!stderr.contains('\t'), "raw tab in {stderr:?}");
}

fn diagnostic(marker: &str) -> String {
    format!(
        "{marker}\u{200b}\u{200d}\u{2060}\u{2800}\tstop\n{esc}[2J\n{esc}]52;c;dGVzdA==\u{7}\n\u{9b}2J\nbefore\rafter\n\u{2028}line\u{2029}sep",
        esc = '\u{1b}'
    )
}

fn assert_marked(stderr: &str, marker: &str) {
    let expected = format!(
        "{marker}\u{2039}U+200B\u{203a}\u{2039}U+200D\u{203a}\u{2039}U+2060\u{203a}\u{2039}U+2800\u{203a}    stop\n\u{241b}[2J\n\u{241b}]52;c;dGVzdA==\u{2407}\n\u{2039}U+009B\u{203a}2J\nbefore\u{240d}after\n\u{2039}U+2028\u{203a}line\u{2039}U+2029\u{203a}sep"
    );
    assert!(
        stderr.contains(&expected),
        "{marker} diagnostic was not sanitized on its own: {stderr:?}"
    );
}

#[test]
fn unreadable_config_exits_two() {
    let tmp = tempfile::tempdir().expect("temporary directory");
    config(tmp.path(), "[acp\n");
    let out = run(tmp.path(), &["acp", "agents"], "");
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let path = tmp.path().join(".talaria/config.toml");
    std::fs::write(&path, "").expect("valid config");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000))
            .expect("unreadable");
        let out = run(tmp.path(), &["acp", "agents"], "");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .expect("restore permissions");
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
    }
    std::fs::remove_file(&path).expect("remove config");
    let missing = run(tmp.path(), &["acp", "agents"], "");
    assert_eq!(missing.status.code(), Some(0));
    assert!(missing.stdout.is_empty());
    config(tmp.path(), "[ui]\n");
    let empty = run(tmp.path(), &["acp", "agents"], "");
    assert_eq!(empty.status.code(), Some(0));
    assert!(empty.stdout.is_empty());
}
