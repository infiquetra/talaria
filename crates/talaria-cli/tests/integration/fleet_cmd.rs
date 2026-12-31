//! `talaria fleet list` against the mock gateway.

use crate::mock_gateway;

use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use mock_gateway::StandaloneGateway;
use talaria_app::fleet::{FleetLinkState, FleetSnapshot};
use talaria_app::side_connection::SideScope;
use talaria_cli::fleet_cmd;
use talaria_core::attention::{AlertKind, NeedSummary};
use talaria_core::fleet::{
    FleetRow, NeedDetail, NeedId, NeedItem, NeedSlot, ParkedCall, ProfileStatus, RowKey, RowState,
    RunRow,
};

fn home() -> tempfile::TempDir {
    tempfile::tempdir().expect("a temporary home")
}

fn run(home: &Path, args: &[&str]) -> Output {
    let child = crate::support::command(home)
        .args(args)
        .env("HERMES_HOME", home)
        .env("TALARIA_RUNS_DIR", home.join("runs"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the talaria binary could not be started");
    let pid = child.id();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(child.wait_with_output());
    });
    // Only against a hang. A busy machine can take more than five seconds.
    match receiver.recv_timeout(Duration::from_secs(30)) {
        Ok(result) => result.expect("the talaria binary could not be read"),
        Err(_) => {
            let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
            panic!("the fleet command did not exit");
        }
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn text_and_json_output() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_fleet_profiles(vec!["fixture".into()]);
    let hostile = "wide 宽 \u{1b}[31mred\u{202e}title".to_string();
    gateway.set_fleet_session(
        "fixture",
        serde_json::json!({
            "id": "local-3f2a",
            "title": hostile,
            "source": "tui",
            "status": "idle",
            "message_count": 1,
            "model": "minimax-m3.1-flash",
            "started_at": 1_792_690_000.0
        }),
    );
    let output = run(home.path(), &["fleet", "list"]);
    assert!(
        home.path().join(".talaria/flights").is_dir(),
        "fleet records in the test home"
    );
    let stdout = text(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "exit");
    assert!(
        stdout.contains('\u{241b}'),
        "a colour introducer is shown as its stand-in"
    );
    assert!(
        stdout.contains("‹U+202E›"),
        "a direction override is shown as its stand-in"
    );
    assert!(
        !stdout.contains('\u{1b}'),
        "the raw colour introducer is not printed"
    );
    assert!(
        !stdout.contains('\u{202e}'),
        "the raw direction override is not printed"
    );
    assert!(stdout.contains('宽'), "a wide title is printed");
    assert!(
        stdout.contains("IDLE") || stdout.contains("idle"),
        "an idle group is printed"
    );
    let broken = home.path().join("runs/broken");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join("manifest.json"), b"{").unwrap();
    let json_out = run(home.path(), &["fleet", "list", "--json"]);
    let json_text = text(&json_out.stdout);
    assert!(json_out.status.success(), "{}", text(&json_out.stderr));
    let snapshot: serde_json::Value = serde_json::from_str(&json_text).unwrap();
    assert_eq!(snapshot["runs"][0]["status"], "unreadable");
    assert_eq!(snapshot["runs"][0]["run_id"], "broken");
    assert!(
        snapshot["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["session_id"] != "broken")
    );
    assert!(
        json_text.contains("\"format\":\"talaria.fleet.v1\""),
        "json uses the fleet list format"
    );
    assert!(
        json_text.contains("\"kind\":\"snapshot\""),
        "one snapshot object"
    );
    let _ = gateway;
}

#[test]
fn exit_codes_and_messages() {
    let empty = home();
    let missing = run(empty.path(), &["fleet", "list"]);
    let stderr = text(&missing.stderr);
    assert_eq!(missing.status.code(), Some(1), "no gateway exits 1");
    assert_eq!(
        stderr.trim_end(),
        "talaria fleet: no Hermes gateway is running for this Hermes home. Start one with \"hermes gateway ensure\", or start talaria."
    );
    assert!(text(&missing.stdout).is_empty(), "stdout stays empty");

    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_parked_profile("fixture-2", "draining");
    let unknown = run(home.path(), &["fleet", "list", "--profile", "fixture-9"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert_eq!(
        text(&unknown.stderr).trim_end(),
        "talaria fleet: profile \"fixture-9\" is not served by this gateway (2 profiles are served; run without --profile to see them)."
    );
    let parked = run(home.path(), &["fleet", "list", "--profile", "fixture-2"]);
    assert_eq!(parked.status.code(), Some(2));
    assert!(
        text(&parked.stderr).contains("is parked by this gateway:"),
        "a parked profile names the gateway's reason"
    );

    let usage = run(home.path(), &["fleet", "list", "--for", "1"]);
    let usage_err = text(&usage.stderr);
    assert_eq!(
        usage.status.code(),
        Some(2),
        "--for without --watch exits 2"
    );
    assert!(
        usage_err.starts_with("error:"),
        "a usage error starts with error:"
    );
    let bad = run(home.path(), &["fleet", "list", "--not-a-flag"]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(text(&bad.stderr).starts_with("error:"));
}

#[test]
fn profile_filter_hides_other_profiles() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_fleet_profiles(vec!["default".into(), "fixture".into()]);
    for profile in ["default", "fixture"] {
        gateway.set_fleet_session(
            profile,
            serde_json::json!({
                "id": format!("{profile}-session"),
                "title": "",
                "status": "idle",
                "message_count": 1,
                "model": "minimax-m3.1-flash"
            }),
        );
    }
    let output = run(home.path(), &["fleet", "list", "--profile", "fixture"]);
    let stdout = text(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "exit");
    assert!(
        stdout.contains("  fixture"),
        "the named profile's row is shown"
    );
    assert!(
        !stdout.contains("default"),
        "another profile's name is not shown"
    );
    let json_out = run(
        home.path(),
        &["fleet", "list", "--json", "--profile", "fixture"],
    );
    let json_text = text(&json_out.stdout);
    assert!(json_text.contains("fixture-session"), "{json_text}");
    assert!(
        !json_text.contains("default"),
        "another profile's name is not in the json"
    );
}

fn row(session: &str, state: RowState, stale: bool) -> FleetRow {
    FleetRow {
        context: Default::default(),
        terminal_location: None,
        key: key(session),
        title: String::new(),
        model: Some("minimax-m3.1-flash".into()),
        source: Some("tui".into()),
        started_at: Some(1_792_690_000.0),
        message_count: 1,
        state,
        state_since: 1_792_690_000.0,
        outcome: None,
        foreground: false,
        subscribed: false,
        stale,
        gone: false,
        unlisted: false,
        activity: None,
        cost_usd: None,
        backend: talaria_core::fleet::FleetBackend::Hermes,
        agent: None,
        occupancy: None,
        cost: None,
    }
}

fn key(session: &str) -> RowKey {
    RowKey {
        profile: "fixture".into(),
        session_id: session.into(),
    }
}

fn need(session: &str, seq: u64) -> NeedItem {
    NeedItem {
        id: NeedId {
            key: key(session),
            slot: NeedSlot::Prompt("a1b2".into()),
        },
        seq,
        since: 1_792_690_001.0,
        detail: NeedDetail::Known(NeedSummary::Approval {
            command: "rm -rf ./talaria-fleet-probe".into(),
            description: String::new(),
        }),
        choices: vec!["once".into(), "deny".into()],
        execution_generation: None,
        timeout_s: None,
        exact: false,
        foreground: false,
        external_options: Vec::new(),
    }
}

fn snapshot(rows: Vec<FleetRow>, queue: Vec<NeedItem>, link: FleetLinkState) -> FleetSnapshot {
    FleetSnapshot {
        version: 1,
        scope: SideScope::Host {
            profiles: vec!["fixture".into()],
        },
        link,
        profiles: vec![("fixture".into(), ProfileStatus::Listed { truncated: false })],
        rows,
        runs: Vec::new(),
        queue,
        counts: Default::default(),
        diagnostics: Vec::new(),
        as_of: 1_792_690_002.0,
    }
}

#[test]
fn fleet_json_includes_an_empty_runs_array_without_workflows() {
    let snapshot = snapshot(
        vec![row("s1", RowState::Idle, false)],
        Vec::new(),
        FleetLinkState::Connected,
    );
    let value = fleet_cmd::snapshot_json(&snapshot);
    assert_eq!(value["runs"], serde_json::json!([]));
    assert_eq!(value["rows"][0]["session_id"], "s1");
}

#[test]
fn fleet_formats_show_workflow_progress_alongside_session_needs() {
    let first = snapshot(
        vec![row("s1", RowState::NeedsYou, false)],
        vec![need("s1", 1)],
        FleetLinkState::Connected,
    );
    let mut running = first.clone();
    running.runs.push(RunRow {
        run_id: "run-1".into(),
        name: "Review\u{1b}[31m".into(),
        profile: "fixture".into(),
        status: "parked".into(),
        paused: true,
        agents_finished: 1,
        agents_total_known: 2,
        parked: 1,
        tokens_spent: None,
    });
    let parked = ParkedCall {
        run_id: "run-1".into(),
        key: "agent-1".into(),
        attempt: 1,
        episode: 1,
        label: "Review agent".into(),
        detail: "Waiting for a decision".into(),
        stopped: true,
        accept: None,
        swarm: false,
    };
    running.queue.push(parked.need(2, first.as_of));

    let baseline = fleet_cmd::snapshot_json(&first);
    let value = fleet_cmd::snapshot_json(&running);
    assert_eq!(value["format"], "talaria.fleet.v1");
    assert_eq!(value["rows"], baseline["rows"]);
    assert_eq!(value["needs_you"], baseline["needs_you"]);
    assert_eq!(
        value["runs"],
        serde_json::json!([{
            "run_id": "run-1",
            "name": "Review\u{1b}[31m",
            "profile": "fixture",
            "status": "parked",
            "paused": true,
            "agents_finished": 1,
            "agents_total_known": 2,
            "parked": 1,
            "tokens_spent": null,
        }])
    );
    let rendered = fleet_cmd::render_text(&running, None, running.as_of);
    let run_line = "fixture Review␛[31m (run-1)  parked (paused)  agents 1/2  parked 1  tokens -";
    assert!(rendered.contains(&format!("WORKFLOWS (1)\n  {run_line}\n")));
    assert!(!rendered.contains('\u{1b}'));

    let clock = "12:00:00.000";
    assert_eq!(
        fleet_cmd::watch_lines(&first, &running, clock),
        [format!("{clock} workflow {run_line}")]
    );
    assert!(fleet_cmd::watch_json(&first, &running).is_empty());

    let mut progressing = running.clone();
    progressing.queue = first.queue.clone();
    let run = &mut progressing.runs[0];
    run.status = "running".into();
    run.paused = false;
    run.agents_finished = 2;
    run.parked = 0;
    run.tokens_spent = Some(1024);
    assert_eq!(
        fleet_cmd::watch_lines(&running, &progressing, clock),
        [
            "12:00:00.000 workflow fixture Review␛[31m (run-1)  running  agents 2/2  parked 0  tokens 1024"
        ]
    );
    assert!(fleet_cmd::watch_json(&running, &progressing).is_empty());
    assert_eq!(
        fleet_cmd::watch_lines(&progressing, &first, clock),
        ["12:00:00.000 workflow fixture Review␛[31m (run-1) removed"]
    );
}

#[test]
fn watch_lines_and_flag_rules() {
    let clock = "12:00:00.000";
    let first = snapshot(
        vec![
            row("s1", RowState::Working, false),
            row("gone", RowState::Idle, false),
        ],
        Vec::new(),
        FleetLinkState::Connected,
    );
    let waiting = snapshot(
        vec![
            row("s1", RowState::NeedsYou, true),
            row("s2", RowState::Working, false),
        ],
        vec![need("s1", 1)],
        FleetLinkState::Reconnecting {
            reason: "connection closed".into(),
        },
    );
    let lines = fleet_cmd::watch_lines(&first, &waiting, clock);
    assert_eq!(
        lines,
        vec![
            "12:00:00.000 fixture (untitled) working -> needs you".to_string(),
            "12:00:00.000 fixture (untitled) new -> working".to_string(),
            "12:00:00.000 needs you: fixture (untitled) approval: rm -rf ./talaria-fleet-probe"
                .to_string(),
            "12:00:00.000 link: reconnecting: connection closed".to_string(),
        ],
        "a removed row and a stale flip print nothing"
    );
    let answered = snapshot(
        vec![
            row("s1", RowState::Working, true),
            row("s2", RowState::Working, false),
        ],
        Vec::new(),
        FleetLinkState::Connected,
    );
    assert_eq!(
        fleet_cmd::watch_lines(&waiting, &answered, clock),
        vec![
            "12:00:00.000 fixture (untitled) needs you -> working".to_string(),
            "12:00:00.000 cleared: fixture (untitled)".to_string(),
            "12:00:00.000 link: connected".to_string(),
        ]
    );
    let mut refined_from = snapshot(
        vec![row("s1", RowState::NeedsYou, false)],
        vec![need("s1", 4)],
        FleetLinkState::Connected,
    );
    refined_from.queue[0].id.slot = NeedSlot::Waiting;
    refined_from.queue[0].detail = NeedDetail::Waiting;
    let refined_to = snapshot(
        vec![row("s1", RowState::NeedsYou, false)],
        vec![need("s1", 4)],
        FleetLinkState::Connected,
    );
    assert!(
        fleet_cmd::watch_lines(&refined_from, &refined_to, clock).is_empty(),
        "a refined need prints no line"
    );

    let mut kinds: Vec<String> = fleet_cmd::watch_json(&first, &waiting)
        .into_iter()
        .chain(fleet_cmd::watch_json(&waiting, &answered))
        .chain(std::iter::once(fleet_cmd::attention_json(
            AlertKind::NeedsYou,
            &key("s1"),
        )))
        .chain(std::iter::once(fleet_cmd::snapshot_json(&first)))
        .map(|line| {
            assert_eq!(line["format"], "talaria.fleet.v1");
            line["kind"].as_str().unwrap_or_default().to_string()
        })
        .collect();
    let mut profile_changed = waiting.clone();
    profile_changed.profiles[0].1 = ProfileStatus::Loading;
    kinds.extend(
        fleet_cmd::watch_json(&waiting, &profile_changed)
            .into_iter()
            .map(|line| line["kind"].as_str().unwrap_or_default().to_string()),
    );
    for kind in [
        "snapshot",
        "row",
        "row_removed",
        "need_opened",
        "need_closed",
        "attention",
        "profile",
        "link",
    ] {
        assert!(
            kinds.iter().any(|seen| seen == kind),
            "json watch includes {kind}"
        );
    }

    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_fleet_session(
        "fixture",
        serde_json::json!({"id": "local-3f2a", "title": "", "status": "idle", "message_count": 1}),
    );
    let bare_for = run(home.path(), &["fleet", "list", "--for", "5"]);
    assert_eq!(
        bare_for.status.code(),
        Some(2),
        "--for without --watch exits 2"
    );
    let watched = run(home.path(), &["fleet", "list", "--watch", "--for", "1"]);
    let stdout = text(&watched.stdout);
    assert_eq!(watched.status.code(), Some(0), "--watch --for 1 exits 0");
    assert!(
        stdout.contains("IDLE (1)"),
        "the first snapshot is printed: {stdout}"
    );
    let json_watch = run(
        home.path(),
        &["fleet", "list", "--json", "--watch", "--for", "1"],
    );
    assert_eq!(json_watch.status.code(), Some(0));
    let first_line = text(&json_watch.stdout);
    assert!(
        first_line
            .lines()
            .next()
            .is_some_and(|line| line.contains("\"kind\":\"snapshot\"")),
        "json watch starts with a snapshot: {first_line}"
    );
}

const ROW_CONTEXT_KEYS: [&str; 6] = [
    "cwd",
    "git_branch",
    "last_active_at",
    "last_reply",
    "subagents",
    "background",
];

#[test]
fn json_rows_carry_the_new_keys_and_null_when_unknown() {
    let mut known = row("s-known", RowState::Working, false);
    known.context.cwd = Some("/home/fixture/work/talaria".into());
    known.context.folder = Some("~/work/talaria".into());
    known.context.git_branch = Some("feat/rows".into());
    known.context.last_active_at = Some(1_792_690_120.5);
    known.context.last_reply = Some("All 12 tests pass.".into());
    known.context.subagents = Some(2);
    known.context.background = Some(0);
    known.context.quiet_at = Some(1_792_690_720.5);
    let unknown = row("s-unknown", RowState::Idle, false);
    let value = fleet_cmd::snapshot_json(&snapshot(
        vec![known, unknown],
        Vec::new(),
        FleetLinkState::Connected,
    ));
    assert_eq!(
        value["format"], "talaria.fleet.v1",
        "the format stays version 1"
    );
    let rows = value["rows"].as_array().expect("rows");
    assert_eq!(
        rows[0]["cwd"], "/home/fixture/work/talaria",
        "the folder as Hermes sent it"
    );
    assert_eq!(rows[0]["git_branch"], "feat/rows");
    assert_eq!(rows[0]["last_active_at"], 1_792_690_120.5);
    assert_eq!(rows[0]["last_reply"], "All 12 tests pass.");
    assert_eq!(rows[0]["subagents"], 2);
    assert_eq!(rows[0]["background"], 0, "a known zero is a number");
    for name in ROW_CONTEXT_KEYS {
        let row = rows[1].as_object().expect("a row object");
        assert!(row.contains_key(name), "{name} is present when unknown");
        assert!(row[name].is_null(), "{name} is null when unknown");
    }
    for name in ["folder", "quiet_at"] {
        assert!(
            rows[0].get(name).is_none(),
            "{name} is for the screen and is not part of the format"
        );
    }
}

fn json_rows(home: &Path) -> (serde_json::Value, String) {
    let output = run(home, &["fleet", "list", "--json"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "exit: {}",
        text(&output.stderr)
    );
    let stdout = text(&output.stdout);
    let value = serde_json::from_str(stdout.trim()).expect("one JSON object");
    (value, text(&output.stderr))
}

fn placed_session() -> serde_json::Value {
    serde_json::json!({
        "id": "local-3f2a",
        "title": "rows",
        "source": "tui",
        "status": "working",
        "message_count": 3,
        "model": "minimax-m3.1-flash",
        "started_at": 1_792_690_000.0,
        "cwd": "/home/fixture/work/talaria",
        "git_branch": "feat/rows",
        "last_active_at": 1_792_690_120.0,
        "last_reply": "done\u{1b}[31m\nsecond \u{202e}line",
        "subagents": 2,
        "background": 1
    })
}

#[test]
fn fleet_list_json_reads_folder_branch_reply_and_counts_from_the_gateway() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_fleet_profiles(vec!["fixture".into()]);
    gateway.set_fleet_session("fixture", placed_session());
    gateway.set_fleet_session(
        "fixture",
        serde_json::json!({
            "id": "local-9c1d",
            "title": "bare",
            "status": "idle",
            "message_count": 1
        }),
    );
    let (value, _) = json_rows(home.path());
    let rows = value["rows"].as_array().expect("rows");
    let placed = rows
        .iter()
        .find(|row| row["session_id"] == "local-3f2a")
        .expect("the placed row");
    assert_eq!(placed["cwd"], "/home/fixture/work/talaria");
    assert_eq!(placed["git_branch"], "feat/rows");
    assert_eq!(placed["last_active_at"], 1_792_690_120.0);
    assert_eq!(
        placed["last_reply"], "done\u{241b}[31m second \u{2039}U+202E\u{203a}line",
        "the reply is one line with its control characters made visible"
    );
    assert_eq!(placed["subagents"], 2);
    assert_eq!(placed["background"], 1);
    let bare = rows
        .iter()
        .find(|row| row["session_id"] == "local-9c1d")
        .expect("the bare row");
    for name in ["cwd", "git_branch", "last_active_at", "last_reply"] {
        assert!(bare[name].is_null(), "{name} was not sent, so it is null");
    }
    assert_eq!(bare["subagents"], 0, "the roster answered and left it out");
    assert_eq!(bare["background"], 0);
    assert_eq!(value["diagnostics"], serde_json::json!([]));
    let listing = gateway.requests("session.list");
    assert!(
        listing
            .iter()
            .any(|seen| seen.params["picker"] == serde_json::json!(true)),
        "the listing asks for the picker fields"
    );
    let rosters = gateway.requests("subagent.roster");
    let asked: Vec<&serde_json::Value> = rosters
        .iter()
        .filter(|seen| seen.params["profile"] == "fixture")
        .map(|seen| &seen.params)
        .collect();
    assert_eq!(
        asked,
        [&serde_json::json!({"profile": "fixture"})],
        "one roster call for the profile, with the profile and nothing else"
    );
}

#[test]
fn fleet_list_json_keeps_the_profile_when_the_gateway_refuses_picker_and_the_roster() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_fleet_profiles(vec!["fixture".into()]);
    gateway.set_fleet_session("fixture", placed_session());
    // Hermes v0.23.0 refuses the unknown key, and this gateway refuses the roster too. The
    // gateway also serves its `default` profile, so each refusal is scripted once per profile.
    for _ in 0..2 {
        gateway.script_error_for_flag("session.list", "picker", true, 4001, "invalid_params");
        gateway.script_error("subagent.roster", None, -32601, "method not found");
    }
    let (value, stderr) = json_rows(home.path());
    let profile = value["profiles"]
        .as_array()
        .expect("profiles")
        .iter()
        .find(|profile| profile["name"] == "fixture")
        .expect("the fixture profile");
    assert_eq!(
        *profile,
        serde_json::json!({
            "name": "fixture",
            "status": "listed",
            "truncated": false,
            "reason": null
        }),
        "the profile is listed, not failed"
    );
    let rows = value["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "the session is still listed");
    for name in ROW_CONTEXT_KEYS {
        assert!(
            rows[0][name].is_null(),
            "{name} is null, not zero or empty: {}",
            rows[0][name]
        );
    }
    assert_eq!(value["diagnostics"], serde_json::json!([]), "nothing warns");
    assert!(
        stderr.trim().is_empty(),
        "nothing is printed as a warning: {stderr}"
    );
    let listing = gateway.requests("session.list");
    let with: Vec<bool> = listing
        .iter()
        .filter(|seen| seen.params["scope"] == "live" && seen.params["profile"] == "fixture")
        .map(|seen| seen.params.get("picker").is_some())
        .collect();
    assert_eq!(
        with,
        [true, false],
        "one call with picker, then one without"
    );
}

/// Replies a session might end on. Each holds a credential that is short or punctuated, so no
/// rule about long runs of letters and digits catches it. The second text is the credential.
const CREDENTIAL_REPLIES: [(&str, &str); 6] = [
    (
        "Sent it with curl -H 'Authorization: Bearer ab12.cd-34' to the test host.",
        "ab12.cd-34",
    ),
    ("Set password = \"p@ss!w0rd\" in the env file.", "p@ss!w0rd"),
    ("Exported API_KEY='k-1.2x' for the run.", "k-1.2x"),
    (
        "The service answered {\"client_secret\":\"s3.cr-et\"}.",
        "s3.cr-et",
    ),
    ("token: t0k/en+9= was rejected.", "t0k/en+9="),
    (
        "First line is fine.\nAuthorization: Basic dXNlcjpwYXNz\nLast line is fine.",
        "dXNlcjpwYXNz",
    ),
];

fn sessions_with_credential_replies(gateway: &StandaloneGateway) {
    gateway.set_fleet_profiles(vec!["fixture".into()]);
    for (index, (reply, _)) in CREDENTIAL_REPLIES.iter().enumerate() {
        let mut session = placed_session();
        session["id"] = serde_json::json!(format!("local-c{index}"));
        session["status"] = serde_json::json!("idle");
        session["last_reply"] = serde_json::json!(reply);
        session["subagents"] = serde_json::json!(0);
        session["background"] = serde_json::json!(0);
        gateway.set_fleet_session("fixture", session);
    }
    let mut plain = placed_session();
    plain["id"] = serde_json::json!("local-plain");
    plain["status"] = serde_json::json!("idle");
    plain["last_reply"] = serde_json::json!("All 12 tests pass.");
    gateway.set_fleet_session("fixture", plain);
}

#[test]
fn a_reply_holding_a_short_or_punctuated_credential_is_not_exported() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    sessions_with_credential_replies(&gateway);
    let output = run(home.path(), &["fleet", "list", "--json"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    for (reply, credential) in CREDENTIAL_REPLIES {
        assert!(
            !stdout.contains(credential),
            "the JSON holds the credential of: {reply}"
        );
    }
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("one JSON object");
    let rows = value["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), CREDENTIAL_REPLIES.len() + 1);
    for row in rows {
        let wanted = if row["session_id"] == "local-plain" {
            "All 12 tests pass."
        } else {
            "<redacted>"
        };
        assert_eq!(row["last_reply"], wanted, "{}", row["session_id"]);
    }
    // The text listing prints no reply at all.
    let listing = text(&run(home.path(), &["fleet", "list"]).stdout);
    for (_, credential) in CREDENTIAL_REPLIES {
        assert!(!listing.contains(credential));
    }
}

#[test]
fn a_reply_holding_a_short_or_punctuated_credential_is_not_drawn() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    sessions_with_credential_replies(&gateway);
    let cfg = talaria_app::fleet::FleetConfig {
        only_profile: Some("fixture".into()),
        ..talaria_app::fleet::FleetConfig::default()
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let snapshot = runtime
        .block_on(talaria_app::fleet::list_once(home.path(), &cfg))
        .expect("a snapshot");
    assert_eq!(snapshot.rows.len(), CREDENTIAL_REPLIES.len() + 1);

    let mut state = talaria_core::fleet_view::FleetViewState::new(None, snapshot.as_of);
    talaria_core::fleet_view::update(
        &mut state,
        talaria_core::fleet_view::FleetViewInput::Snapshot {
            version: 1,
            rows: snapshot.rows.clone(),
            queue: Vec::new(),
            profiles: snapshot.profiles.clone(),
            scope_note: None,
            link_note: None,
        },
        30,
    );
    let area = ratatui::layout::Rect::new(0, 0, 180, 30);
    let mut buffer = ratatui::buffer::Buffer::empty(area);
    talaria_tui::fleet_view::FleetView::draw(
        &state,
        None,
        area,
        &mut buffer,
        &talaria_tui::fleet_view::FleetTheme::default(),
    );
    let screen: String = (0..area.height)
        .map(|y| {
            (0..area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                + "\n"
        })
        .collect();
    assert!(screen.contains("All 12 tests pass."), "{screen}");
    assert_eq!(
        screen.matches("<redacted>").count(),
        CREDENTIAL_REPLIES.len(),
        "each reply with a credential is drawn as the mark alone:\n{screen}"
    );
    for (reply, credential) in CREDENTIAL_REPLIES {
        assert!(
            !screen.contains(credential),
            "the screen holds the credential of: {reply}\n{screen}"
        );
    }
}

/// Text a gateway might send for a title, a folder and a branch: an escape, a delete, a
/// direction override, a one-byte control sequence introducer and a line separator.
const HOSTILE_TITLE: &str = "wide \u{5bbd} \u{1b}[31mred\u{7f}";
const HOSTILE_FOLDER: &str = "/srv/work/a\u{202e}b";
const HOSTILE_BRANCH: &str = "ma\u{9b}31min\u{2028}x";

fn hostile_session() -> serde_json::Value {
    let mut session = placed_session();
    session["title"] = serde_json::json!(HOSTILE_TITLE);
    session["cwd"] = serde_json::json!(HOSTILE_FOLDER);
    session["git_branch"] = serde_json::json!(HOSTILE_BRANCH);
    session["last_reply"] = serde_json::json!("fine");
    session
}

/// Every line of JSON output is printable as it stands, and decodes to the gateway's text.
fn assert_printable_json(stdout: &str) -> Vec<serde_json::Value> {
    assert!(!stdout.trim().is_empty(), "no output");
    stdout
        .lines()
        .map(|line| {
            if let Some(found) = line
                .chars()
                .find(|c| talaria_core::text::is_neutralized(*c))
            {
                panic!(
                    "U+{:04X} is written as itself in: {}",
                    u32::from(found),
                    line.escape_debug()
                );
            }
            serde_json::from_str(line).expect("a JSON line")
        })
        .collect()
}

#[test]
fn json_output_escapes_terminal_controls_and_decodes_to_the_exact_text() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_fleet_profiles(vec!["fixture".into()]);
    gateway.set_fleet_session("fixture", hostile_session());
    let output = run(home.path(), &["fleet", "list", "--json"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    let values = assert_printable_json(&stdout);
    assert_eq!(values.len(), 1, "one snapshot line");
    assert!(stdout.contains("\\u202e"), "the override is an escape");
    assert!(stdout.contains("\\u009b"), "the introducer is an escape");
    assert!(stdout.contains("\\u007f"), "the delete is an escape");
    assert!(stdout.contains("\\u2028"), "the separator is an escape");
    assert!(
        stdout.contains('\u{5bbd}'),
        "a wide character stays readable"
    );
    let row = &values[0]["rows"][0];
    assert_eq!(row["title"], HOSTILE_TITLE, "the title decodes exactly");
    assert_eq!(row["cwd"], HOSTILE_FOLDER, "the folder decodes exactly");
    assert_eq!(
        row["git_branch"], HOSTILE_BRANCH,
        "the branch decodes exactly"
    );
}

#[test]
fn watch_json_escapes_terminal_controls_in_the_snapshot_and_in_each_event() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_fleet_profiles(vec!["fixture".into()]);
    gateway.set_fleet_session("fixture", hostile_session());
    let stdout = text(
        &run(
            home.path(),
            &["fleet", "list", "--json", "--watch", "--for", "1"],
        )
        .stdout,
    );
    let values = assert_printable_json(&stdout);
    assert_eq!(values[0]["kind"], "snapshot");
    assert_eq!(values[0]["rows"][0]["cwd"], HOSTILE_FOLDER);
    assert_eq!(values[0]["rows"][0]["git_branch"], HOSTILE_BRANCH);

    // The same holds for each line a change writes.
    let before = snapshot(
        vec![row("s-1", RowState::Working, false)],
        Vec::new(),
        FleetLinkState::Connected,
    );
    let mut changed = row("s-1", RowState::Working, false);
    changed.title = HOSTILE_TITLE.into();
    changed.context.cwd = Some(HOSTILE_FOLDER.into());
    changed.context.git_branch = Some(HOSTILE_BRANCH.into());
    let mut asked = need("s-1", 1);
    asked.detail = NeedDetail::Known(NeedSummary::Question("pick \u{202e}one\u{9b}".into()));
    let after = snapshot(vec![changed], vec![asked], FleetLinkState::Connected);
    let lines: Vec<String> = fleet_cmd::watch_json(&before, &after)
        .iter()
        .map(fleet_cmd::json_line)
        .chain([fleet_cmd::json_line(&fleet_cmd::snapshot_json(&after))])
        .collect();
    assert!(lines.len() >= 3, "a row line, a need line and a snapshot");
    let values = assert_printable_json(&lines.join("\n"));
    let row_line = values
        .iter()
        .find(|value| value["kind"] == "row")
        .expect("a row line");
    assert_eq!(row_line["row"]["title"], HOSTILE_TITLE);
    assert_eq!(row_line["row"]["cwd"], HOSTILE_FOLDER);
    assert_eq!(row_line["row"]["git_branch"], HOSTILE_BRANCH);
    let need_line = values
        .iter()
        .find(|value| value["kind"] == "need_opened")
        .expect("a need line");
    assert_eq!(need_line["need"]["summary"], "pick \u{202e}one\u{9b}");
}

#[test]
fn a_roster_entry_that_cannot_be_read_exports_null_and_never_zero() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_fleet_profiles(vec!["fixture".into()]);
    for id in ["local-bad", "local-good", "local-left-out"] {
        let mut session = placed_session();
        session["id"] = serde_json::json!(id);
        gateway.set_fleet_session("fixture", session);
    }
    // The gateway names `local-bad` with a count that is not a number.
    gateway.push_matched_result(
        "subagent.roster",
        serde_json::json!({"profile": "fixture"}),
        serde_json::json!({"sessions": [
            {"session_id": "local-bad", "subagents": "bad", "background": 3},
            {"session_id": "local-good", "subagents": 1, "background": 2}
        ]}),
    );
    let (value, _) = json_rows(home.path());
    let counts = |id: &str| {
        let row = value["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .find(|row| row["session_id"] == id)
            .unwrap_or_else(|| panic!("the row of {id}"));
        (row["subagents"].clone(), row["background"].clone())
    };
    let null = serde_json::Value::Null;
    assert_eq!(
        counts("local-bad"),
        (null.clone(), null.clone()),
        "counts that could not be read are unknown, not zero"
    );
    assert_eq!(
        counts("local-good"),
        (serde_json::json!(1), serde_json::json!(2)),
        "the healthy entry keeps its counts"
    );
    assert_eq!(
        counts("local-left-out"),
        (serde_json::json!(0), serde_json::json!(0)),
        "a session the reply leaves out has nothing running"
    );
}

#[test]
fn json_line_escapes_exactly_the_characters_the_terminal_views_replace() {
    // A delete, a no-break space, a zero-width joiner, a language tag outside the basic plane,
    // a byte-order mark, then text that stays as it is: a wide character and an emoji.
    let hostile = "a\u{7f}b\u{a0}c\u{200d}d\u{e0001}e\u{feff}f \u{5bbd} \u{1f600} \"q\" \\ \n\t";
    let value = serde_json::json!({"text": hostile, "list": [hostile], "n": 1.5, "ok": null});
    let line = fleet_cmd::json_line(&value);
    // The text is in the value twice, so each escape is in the line twice. The language tag is
    // outside the basic plane and is written as its two surrogates.
    for unit in [0x7f_u32, 0xa0, 0x200d, 0xdb40, 0xdc01, 0xfeff] {
        let escape = format!("{}u{unit:04x}", '\\');
        assert_eq!(line.matches(&escape).count(), 2, "{escape} in {line}");
    }
    assert_eq!(
        line.matches('\u{5bbd}').count(),
        2,
        "a wide character stays"
    );
    assert_eq!(line.matches('\u{1f600}').count(), 2, "an emoji stays");
    assert!(!line.chars().any(talaria_core::text::is_neutralized));
    let decoded: serde_json::Value = serde_json::from_str(&line).expect("valid JSON");
    assert_eq!(decoded, value, "decoding returns the exact value");

    // A value with nothing to escape is written as before.
    let plain = serde_json::json!({"title": "plain \u{5bbd}", "rows": []});
    assert_eq!(fleet_cmd::json_line(&plain), plain.to_string());
}
