//! Retired `talaria herdr` command and fleet output checks.

use crate::mock_gateway;

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

fn mock_binary() -> PathBuf {
    static BINARY: OnceLock<PathBuf> = OnceLock::new();
    BINARY
        .get_or_init(|| {
            if let Some(path) = std::env::var_os("TALARIA_MOCK_HERDR_BIN") {
                return path.into();
            }
            let target = std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"));
            let binary = target.join("debug/mock-herdr");
            if !binary.is_file() {
                let status = crate::nested_cargo::cargo()
                    .args(["build", "-p", "talaria-app", "--bin", "mock-herdr"])
                    .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
                    .status()
                    .expect("build mock");
                assert!(status.success(), "mock build");
            }
            binary
        })
        .clone()
}

fn run(root: &Path, args: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_talaria"))
        .args(args)
        .env("HOME", root)
        .env("HERMES_HOME", root)
        .env("TALARIA_MOCK_HERDR_STATE", root.join("state.json"))
        .env("TALARIA_MOCK_HERDR_LOG", root.join("log.jsonl"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("talaria command");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if child.try_wait().expect("status").is_some() {
            break;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("command timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().expect("output")
}

fn prepare(root: &Path) {
    std::fs::create_dir(root.join(".talaria")).expect("configuration directory");
    let binary = serde_json::to_string(&mock_binary().to_string_lossy()).expect("binary path");
    std::fs::write(
        root.join(".talaria/config.toml"),
        format!("[herdr]\nenabled = true\nbinary = {binary}\npoll_interval_ms = 100\n"),
    )
    .expect("config");
    std::fs::write(
        root.join("state.json"),
        json!({
            "agents": [{
                "pane_id": "wfixture:p1",
                "workspace_id": "wfixture",
                "tab_id": "wfixture:t1",
                "agent": "codex",
                "name": "fixture",
                "agent_status": "working",
                "terminal_title_stripped": "Task"
            }],
            "visible": {"wfixture:p1": "hello"}
        })
        .to_string(),
    )
    .expect("mock state");
}

fn calls(root: &Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(root.join("log.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let v: Value = serde_json::from_str(line).ok()?;
            Some(
                v["argv"]
                    .as_array()?
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect(),
            )
        })
        .collect()
}

#[test]
fn retired_panes_exits_2_points_to_hc_and_starts_no_subprocess() {
    let tmp = tempfile::tempdir().expect("temporary directory");
    prepare(tmp.path());
    for args in [&["herdr", "panes"][..], &["herdr", "panes", "--probe"][..]] {
        let output = run(tmp.path(), args);
        assert_eq!(output.status.code(), Some(2), "args={args:?}");
        assert!(
            output.stdout.is_empty(),
            "retired stub must write nothing to stdout: {:?}",
            String::from_utf8_lossy(&output.stdout)
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("hc ls --json"),
            "stderr must point to hc ls --json: {stderr:?}"
        );
    }
    assert!(
        calls(tmp.path()).is_empty(),
        "retired herdr panes must start no subprocess: {:?}",
        calls(tmp.path())
    );
}

#[test]
fn fleet_list_json_omits_herdr() {
    let tmp = tempfile::tempdir().expect("temporary directory");
    prepare(tmp.path());
    let gateway = mock_gateway::StandaloneGateway::start(tmp.path());
    gateway.set_fleet_profiles(vec!["fixture".into()]);
    gateway.set_fleet_session(
        "fixture",
        json!({"id":"session-1","title":"Hermes","status":"idle","message_count":0}),
    );
    let output = run(tmp.path(), &["fleet", "list", "--json"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).expect("fleet snapshot");
    let rows = value["rows"].as_array().expect("rows");
    assert!(
        !rows.iter().any(|row| row["backend"] == "herdr"),
        "fleet list must not include Herdr pane rows: {rows:?}"
    );
}
