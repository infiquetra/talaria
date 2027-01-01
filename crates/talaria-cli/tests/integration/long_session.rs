//! The release gate drives the same interactive client, gateway link and recorder as a user.
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use flight_recorder::{Severity, query};
use serde_json::{Value, json};

use crate::mock_gateway::{SESSION_ID, Seen, StandaloneGateway};
use crate::support::{Launch, Terminal};

const LIMIT: Duration = Duration::from_secs(15);
const MAX_ELAPSED: Duration = Duration::from_secs(300);
const BATCH_INTERVAL: usize = 100;
const UNEXPECTED: &str = "unexpected soak error";

#[tokio::test]
async fn gateway_answers_only_an_empty_heartbeat() {
    use hermes_client::rpc::{CallError, CallOptions};

    let (gateway, client, _inbound) = crate::mock_gateway::MockGateway::start().await;
    let options = CallOptions {
        timeout: Some(LIMIT),
    };
    let reply = client
        .call_raw("gateway.ping", json!({}), options)
        .await
        .unwrap();
    assert_eq!(reply, json!({"ok": true}));
    gateway.assert_no_violations();

    let error = client
        .call_raw("gateway.ping", json!({"extra": true}), options)
        .await
        .unwrap_err();
    assert!(matches!(error, CallError::Rpc(e) if e.reason.as_deref() == Some("invalid_params")));
}

#[test]
fn short_session_survives_faults() {
    soak(20, None, false).unwrap();
}

#[test]
fn long_session_detects_unexplained_error() {
    let error = soak(10, None, true).unwrap_err();
    assert!(
        error.contains("app.notice") && error.contains(UNEXPECTED),
        "{error}"
    );
}

#[test]
#[ignore = "1,000 interactive turns at release-candidate time"]
fn long_session_survives_faults_within_memory_budget() {
    let budgets: toml::Value =
        toml::from_str(include_str!("../../../../tools/bench/budgets.toml")).unwrap();
    let turns = budgets["scenario"]["long_session_turns"]
        .as_integer()
        .unwrap();
    let mb = budgets["memory"]["long_session_max"].as_integer().unwrap();
    // budgets.toml specifies decimal megabytes, just like the replay benchmark.
    soak(
        usize::try_from(turns).unwrap(),
        Some(u64::try_from(mb).unwrap() * 1_000_000),
        false,
    )
    .unwrap();
}

fn screen(terminal: &Terminal, expected: &str, ready: impl Fn(&str) -> bool) {
    assert!(
        terminal.wait_screen(LIMIT, ready),
        "waiting for {expected}\n{}",
        terminal.screen_text()
    );
}

fn request(gateway: &StandaloneGateway, method: &str, index: usize) -> Seen {
    gateway.block_on(gateway.wait_for_request(method, index))
}

fn event(turn: usize, kind: &str, payload: Value) -> Value {
    // The mock stamps the real sequence, session, replay epoch and generation.
    json!({"params": {
        "type": kind, "authority_epoch": 1, "execution_generation": 1,
        "admission_id": format!("adm-{turn}"), "payload": payload
    }})
}

fn delegation(turn: usize, frames: &mut Vec<Value>) {
    for kind in ["subagent.start", "subagent.complete"] {
        for index in 0..2 {
            let mut payload = json!({
                "subagent_id": format!("worker-{turn}-{index}"),
                "delegation_id": format!("batch-{turn}"),
                "goal": format!("task {index}"), "task_index": index, "task_count": 2
            });
            if kind == "subagent.complete" {
                payload["status"] = json!("completed");
            }
            frames.push(event(turn, kind, payload));
        }
    }
}

fn approve(terminal: &mut Terminal, gateway: &StandaloneGateway, turn: usize, connection: u64) {
    screen(terminal, "approval card", |s| {
        s.contains("echo soak-approval") && s.contains("Enter confirm")
    });
    // Fresh cards block held keys. Probe with navigation until the selection visibly
    // changes, then send exactly one answer, even if the gateway is slow. A busy machine can
    // draw two probes at once, so the selection may already be past the second choice.
    let deadline = Instant::now() + LIMIT;
    loop {
        terminal.type_keys("\x1b[B");
        if terminal.wait_screen(Duration::from_millis(100), |s| {
            s.contains("› 2. Deny") || s.contains("› 3. Deny")
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "approval never focused\n{}",
            terminal.screen_text()
        );
    }
    terminal.type_keys("1");
    let answer = request(gateway, "approval.respond", turn / BATCH_INTERVAL);
    assert_eq!(answer.connection, connection);
    assert_eq!(answer.params["session_id"], SESSION_ID);
    assert_eq!(answer.params["prompt_id"], format!("approval-{turn}"));
    assert_eq!(answer.params["choice"], "once");
    // An answered card stays until the gateway settles it, and takes every key until then.
    screen(terminal, "settled approval", |s| {
        !s.contains("Approval needed")
    });
}

fn submit(terminal: &mut Terminal, gateway: &StandaloneGateway, turn: usize, inject: bool) -> Seen {
    let prompt = format!("question-{turn:04}");
    let reply = format!("answer-{turn:04}");
    let mut frames = vec![event(turn, "message.start", json!({}))];
    let delegated = turn % BATCH_INTERVAL == 2;
    if delegated {
        delegation(turn, &mut frames);
    }
    let approval = turn % BATCH_INTERVAL == 3;
    if approval {
        frames.push(event(turn, "approval.request", json!({
            "kind": "approval", "command": "echo soak-approval", "description": "Test approval",
            "prompt_id": format!("approval-{turn}"), "execution_generation": 1, "choices": ["once", "deny"]
        })));
        gateway.queue_replay_after("prompt.submit", std::mem::take(&mut frames));
    }
    frames.push(event(turn, "message.delta", json!({"text": &reply})));
    frames.push(event(
        turn,
        "message.complete",
        json!({
            "admission_id": format!("adm-{turn}"), "text": &reply, "content": &reply,
            "status": "complete", "outcome": "completed", "active_subagents": 0,
            "usage": {"completion_tokens": 2, "output_tokens": 2, "input_tokens": 1}
        }),
    ));
    if inject {
        frames.push(event(
            turn,
            "notification.show",
            json!({
                "level":"error", "kind":"sticky", "text": UNEXPECTED
            }),
        ));
    }
    if !approval {
        gateway.queue_replay_after("prompt.submit", std::mem::take(&mut frames));
    }
    terminal.type_keys(&format!("{prompt}\r"));
    let seen = gateway
        .wait_request("prompt.submit", turn - 1, LIMIT)
        .unwrap_or_else(|| panic!("{prompt} was never sent\n{}", terminal.screen_text()));
    assert_eq!(seen.params["session_id"], SESSION_ID);
    assert_eq!(seen.params["text"], prompt);
    if approval {
        approve(terminal, gateway, turn, seen.connection);
        gateway.replay_on(seen.connection, &frames);
    }
    screen(terminal, &reply, |s| {
        s.rsplit_once(&reply)
            .is_some_and(|(_, tail)| tail.contains("✓ ") && tail.contains("Type a message"))
            && !s.contains("Esc interrupt")
            && !s.contains("Enter confirm")
    });
    if delegated {
        screen(terminal, "finished delegation", |s| {
            s.contains("2 finished · 2 done")
        });
    }
    if inject {
        screen(terminal, UNEXPECTED, |s| s.contains(UNEXPECTED));
    }
    seen
}

fn reconnect(gateway: &StandaloneGateway, socket: u64) -> u64 {
    let resumes = gateway.requests("session.resume").len();
    let replays = gateway.requests("session.events.since").len();
    let (epoch, seq) = gateway.drop_session_socket(socket);
    let resume = request(gateway, "session.resume", resumes);
    assert_ne!(resume.connection, socket);
    assert_eq!(resume.params["session_id"], SESSION_ID);
    let replay = request(gateway, "session.events.since", replays);
    assert_eq!(replay.connection, resume.connection);
    assert_eq!(replay.params["session_id"], SESSION_ID);
    assert_eq!(replay.params["last_sequence"], seq);
    assert_eq!(replay.params["replay_epoch"], epoch);
    resume.connection
}

fn interactive_gateway(home: &Path) -> StandaloneGateway {
    let gateway = StandaloneGateway::start(home);
    gateway.set_auto_settle(true);
    // The default mock emulates an older gateway that refuses these startup reads.
    // Give them real replies so even one unexpected RPC error fails the soak.
    gateway.set_control_snapshot(json!({
        "goal": null, "loop": null, "heartbeat": null, "revision": "", "updated_at": 0
    }));
    gateway.set_config_value("fast", json!("normal"));
    // Initial connection, session creation and each of two reconnects.
    for _ in 0..4 {
        gateway.push_matched_result(
            "config.get",
            json!({"key":"voice", "session_id": SESSION_ID}),
            json!({"key":"voice", "value":"off", "scope":"session"}),
        );
        gateway.push_matched_result("config.get", json!({"key":"full"}), json!({"config":{}}));
    }
    gateway
}

fn soak(turns: usize, limit: Option<u64>, inject: bool) -> Result<(), String> {
    let started = Instant::now();
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join(".talaria");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("config.toml"),
        "[flight]\nmode = 'full'\n[terminal]\npaste_burst = 'off'\n",
    )
    .unwrap();
    let gateway = interactive_gateway(home.path());
    let mut terminal = Launch::new(home.path())
        .args(&["--no-ensure", "--profile", "fixture"])
        .size(32, 120)
        .answer_queries()
        .spawn();
    screen(&terminal, "ready composer", |s| {
        s.contains("Type a message")
    });
    let mut socket = request(&gateway, "session.create", 0).connection;
    let mut drops = Vec::new();
    let (start, mut peak) = rss(terminal.pid());
    let mut mid = 0;
    let mut end = 0;
    for turn in 1..=turns {
        let seen = submit(&mut terminal, &gateway, turn, inject && turn == turns);
        assert_eq!(seen.connection, socket, "turn {turn}");
        if turn == 5 {
            terminal.type_keys("/compact\r");
            let compact = request(&gateway, "session.mutate", 0);
            assert_eq!(compact.connection, socket);
            assert_eq!(compact.params["session_id"], SESSION_ID);
            assert_eq!(compact.params["operation"], "compress");
            screen(&terminal, "compaction", |s| {
                s.contains("Compressed: 32 → 24 messages")
            });
        }
        if turn == turns / 3 || turn == 2 * turns / 3 {
            drops.push(seen.id.to_string());
            socket = reconnect(&gateway, socket);
            screen(&terminal, "recovered composer", |s| {
                s.contains("Type a message")
                    && !s.contains("Reconnecting")
                    && !s.contains("Disconnected")
            });
        }
        let (current, high) = rss(terminal.pid());
        peak = peak.max(high);
        if turn == turns / 2 {
            mid = current;
        }
        end = current;
        assert!(
            started.elapsed() <= MAX_ELAPSED,
            "five minutes exceeded on turn {turn}"
        );
    }
    terminal.type_keys("/quit\r");
    let exit = terminal.wait_exit(LIMIT);
    assert!(!exit.timed_out);
    assert_eq!(exit.signal, None);
    assert_eq!(exit.code, Some(0));
    assert_eq!(gateway.submissions().len(), turns);
    assert_eq!(
        gateway.requests("approval.respond").len(),
        (3..=turns).step_by(BATCH_INTERVAL).count()
    );
    assert!(gateway.requests("session.interrupt").is_empty());
    gateway.assert_no_violations();
    let result = check_flight(&root.join("flights"), &drops, turns);
    println!(
        "long-session turns={turns} elapsed={:.6}s rss_start_bytes={start} rss_mid_bytes={mid} rss_end_bytes={end} rss_peak_bytes={peak}",
        started.elapsed().as_secs_f64()
    );
    if let Some(max) = limit {
        assert!(peak <= max, "peak RSS {peak} exceeds {max} bytes");
        assert!(
            started.elapsed() <= MAX_ELAPSED,
            "soak exceeded five minutes"
        );
    }
    result
}

// The summary only reports the *first* error. Check every event and account for
// the two injected disconnects by the prompt and foreground socket just before each.
fn check_flight(store: &Path, drops: &[String], turns: usize) -> Result<(), String> {
    let (dir, manifest) = query::select(store, None).unwrap();
    let summary = query::summary(&dir, &manifest).unwrap();
    assert_eq!(summary["active"], false);
    assert!(summary["ended_at_ms"].is_number());
    assert_eq!(summary["truncated_tail"], false);
    assert_eq!(manifest.dropped_events, 0);
    let mut started = 0;
    let mut settled = 0;
    let mut disconnects = 0;
    let mut last = None;
    let batches = query::EventBatches::open(&dir).unwrap();
    for e in batches.flat_map(|batch| batch.unwrap()) {
        match e.event_name.as_str() {
            "turn.started" => started += 1,
            "turn.settled" => settled += 1,
            "wire.ws.outbound"
                if e.attrs["method"] == "prompt.submit" && e.attrs["role"] == "foreground" =>
            {
                last = Some((e.attrs["conn_id"].clone(), e.request_id.unwrap()));
            }
            _ => {}
        }
        if !matches!(e.severity, Severity::Error | Severity::Fatal)
            && e.errors.is_empty()
            && e.attrs.get("error_kind").is_none()
        {
            continue;
        }
        if e.event_name == "wire.ws.disconnect"
            && e.attrs["unexpected"] == true
            && e.attrs["role"] == "foreground"
            && e.severity == Severity::Error
            && last.take().is_some_and(|(socket, id)| {
                socket == e.attrs["conn_id"] && Some(&id) == drops.get(disconnects)
            })
        {
            disconnects += 1;
        } else {
            return Err(format!(
                "unexplained flight error at {} {} {} {:?}",
                e.seq, e.event_name, e.attrs, e.errors
            ));
        }
    }
    assert_eq!((started, settled), (turns, turns));
    assert_eq!(disconnects, 2);
    Ok(())
}

/// Current and peak resident bytes of the Talaria child, excluding the test driver.
#[cfg(target_os = "linux")]
fn rss(pid: u32) -> (u64, u64) {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
    let bytes = |field: &str| {
        let line = status.lines().find_map(|l| l.strip_prefix(field)).unwrap();
        line.split_whitespace()
            .next()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            * 1024
    };
    (bytes("VmRSS:"), bytes("VmHWM:"))
}

#[cfg(not(target_os = "linux"))]
fn rss(pid: u32) -> (u64, u64) {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    assert!(out.status.success());
    let bytes = String::from_utf8(out.stdout)
        .unwrap()
        .trim()
        .parse::<u64>()
        .unwrap()
        * 1024;
    (bytes, bytes)
}
