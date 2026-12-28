use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::SystemTime,
};
use tempfile::TempDir;

const ID: &str = "00000000000000000000000000000001";
const OTHER: &str = "00000000000000000000000000000002";
const ACTIVE: &str = "00000000000000000000000000000003";

fn command(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_talaria"));
    cmd.env("TALARIA_FLIGHT_DIR", root)
        .env_remove("HOME")
        .arg("flight");
    cmd
}

fn flight_cmd_with_home(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_talaria"));
    cmd.env("HOME", home)
        .env_remove("TALARIA_FLIGHT_DIR")
        .arg("flight");
    cmd
}

fn write_config(home: &Path, body: &str) {
    let config_dir = home.join(".talaria");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(config_dir.join("config.toml"), body).unwrap();
}

fn success(out: Output) -> Vec<u8> {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn run(root: &Path, args: &[&str]) -> Vec<u8> {
    success(command(root).args(args).output().unwrap())
}

fn json_run(root: &Path, args: &[&str]) -> Value {
    serde_json::from_slice(&run(root, args)).unwrap()
}

fn row(seq: u64, name: &str, cause: Option<u64>, attrs: Value) -> Value {
    json!({"seq":seq,"ts_ms":1000+seq,"event_name":name,"attrs":attrs,
           "severity":if seq==8 {"error"} else {"info"},"cause_seq":cause,
           "span_id":if [3,4].contains(&seq) {Some(12)} else {None},
           "request_id":if [4,5,6].contains(&seq) { Some("private-request") } else {None},
           "effects":[],"notices":[],"errors":[],"blob_refs":[]})
}

fn seed(root: &Path, id: &str, pinned: bool) -> PathBuf {
    let dir = root.join(id);
    fs::create_dir_all(&dir).unwrap();
    File::create(dir.join(".active.lock")).unwrap();
    let manifest = json!({"schema_version":1,"flight_id":id,"command":"talaria","mode":"full",
        "started_at_ms":1000,"ended_at_ms":1050,"terminal":{"cols":40,"rows":8},
        "talaria_version":"test","exit_code":1,"pinned":pinned,"pin_reasons":[],
        "dropped_events":0,"event_count":10,"first_error_seq":8,"marks":[9]});
    fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    let screens = dir.join("snapshots");
    fs::create_dir(&screens).unwrap();
    let mut snapshot = GzEncoder::new(
        File::create(screens.join("2.json.gz")).unwrap(),
        Compression::fast(),
    );
    serde_json::to_writer(
        &mut snapshot,
        &json!({"cols":40,"rows":8,"reason":"submit","lines":["Ready"],"styles":[]}),
    )
    .unwrap();
    snapshot.finish().unwrap();
    let rows = [
        row(
            1,
            "input.key",
            None,
            json!({"key":"Enter","action":"submit","kind":"press","outcome":"matched"}),
        ),
        row(
            2,
            "screen.keyframe",
            Some(1),
            json!({"reason":"submit","cols":40,"rows":8,"snapshot_seq":2}),
        ),
        row(
            3,
            "app.message",
            Some(2),
            json!({"turn_id":"turn-a","state_summary":"private-prompt"}),
        ),
        row(
            4,
            "wire.ws.outbound",
            None,
            json!({"frame":{"jsonrpc":"2.0","id":1,"method":"test","params":{"token":"fixture-secret"}}}),
        ),
        row(
            5,
            "wire.http.request",
            None,
            json!({"method":"GET","path":"/example"}),
        ),
        row(
            6,
            "wire.http.response",
            None,
            json!({"status":403,"duration_ms":3,"body":"private-file"}),
        ),
        row(7, "wire.ws.disconnect", Some(6), json!({"unexpected":true})),
        row(8, "app.notice", Some(7), json!({"message":"private-reply"})),
        row(9, "user.mark", Some(8), json!({"note":"private-mark"})),
        row(10, "input.resize", Some(9), json!({"cols":20,"rows":10})),
    ];
    let mut file = File::create(dir.join("events.jsonl")).unwrap();
    for event in rows {
        writeln!(file, "{event}").unwrap();
    }
    fs::write(dir.join("terminal.cast"), "{\"version\":3,\"term\":{\"cols\":40,\"rows\":8},\"timestamp\":1}\n[0.001,\"o\",\"Ready\"]\n").unwrap();
    dir
}

#[test]
fn recent_listing_and_causal_report_fit_budget_with_forty_older_flights() {
    let root = TempDir::new().unwrap();
    // The newest start time belongs to the smallest ID, independent of directory order.
    for age in 0..=40 {
        let id = format!("{age:032x}");
        let dir = root.path().join(&id);
        fs::create_dir(&dir).unwrap();
        let count = if age == 0 { 600 } else { 3 };
        let manifest = json!({
            "schema_version":1, "flight_id":id, "command":"talaria", "mode":"full",
            "started_at_ms":1000-age, "ended_at_ms":2000, "terminal":{"cols":80,"rows":24},
            "talaria_version":"test", "pinned":false, "pin_reasons":[], "dropped_events":0,
            "event_count":count, "first_error_seq":(age == 0).then_some(300), "marks":[]
        });
        fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
        let mut events = File::create(dir.join("events.jsonl")).unwrap();
        for seq in 1..=count {
            let mut event = row(seq, "wire.ws.inbound", None, json!({}));
            event["request_id"] = json!("req-1");
            event["severity"] = json!(if seq == 300 { "error" } else { "info" });
            writeln!(events, "{event}").unwrap();
        }
    }

    let listing = run(root.path(), &["ls", "--json"]);
    let causal = run(
        root.path(),
        &[
            "causal",
            "--last",
            "--around-error",
            "--max-tokens",
            "6000",
            "--json",
        ],
    );
    let tokens = (listing.len() + causal.len()).div_ceil(4);
    assert!(
        tokens < 8000,
        "combined output used {tokens} estimated tokens"
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&causal).unwrap()["events"][0]["seq"],
        300
    );

    let page: Value = serde_json::from_slice(&listing).unwrap();
    assert_eq!(page["total"], 41);
    assert_eq!(page["omitted"], 21);
    let rows = page["flights"].as_array().unwrap();
    assert_eq!(rows.len(), 20);
    for (age, flight) in rows.iter().enumerate() {
        assert_eq!(flight["flight_id"], format!("{age:032x}"));
    }
    let one = json_run(root.path(), &["ls", "--limit", "1", "--json"]);
    assert_eq!(one["flights"], json!([rows[0]]));
    assert_eq!(one["omitted"], 40);
    let all = json_run(root.path(), &["ls", "--all", "--json"]);
    assert_eq!(all["flights"].as_array().unwrap().len(), 41);
    assert_eq!(all["omitted"], 0);
    let human = String::from_utf8(run(root.path(), &["ls"])).unwrap();
    assert!(human.contains("20 of 41 flights (21 omitted)"));
}

#[test]
fn listing_keeps_flights_with_large_index_rows_in_the_default_budget() {
    let root = TempDir::new().unwrap();
    let dir = seed(root.path(), ID, true);
    let path = dir.join("manifest.json");
    let mut manifest: Value = serde_json::from_reader(File::open(&path).unwrap()).unwrap();
    manifest["marks"] = json!((1..3000).collect::<Vec<_>>());
    fs::write(path, manifest.to_string()).unwrap();

    let page = run(root.path(), &["ls", "--json"]);
    assert!(page.len().div_ceil(4) < 2000);
    let page: Value = serde_json::from_slice(&page).unwrap();
    assert_eq!(page["omitted"], 0);
    assert_eq!(page["flights"][0]["flight_id"], ID);
    assert_eq!(page["flights"][0]["details_omitted"], true);
    assert!(page["flights"][0].to_string().len() <= 384);
    let full = json_run(root.path(), &["ls", "--limit", "1", "--json"]);
    assert_eq!(full["flights"][0]["marks"], manifest["marks"]);
}

#[test]
fn external_flight_recorder_reads_v095_manifest_and_scrubs_talaria_allowlist() {
    const LEGACY_FRAME: &str = r#"{"jsonrpc":"2.0","id":3,"method":"session.list","params":{"token":"private-legacy-token"}}"#;
    const BLOB_SHA256: &str = "b125f2aecb897e5f40c338a611ddf1bebbec5260e6beb66ef4be34c58b87acb9";
    const SCREEN: &str = "private-legacy-screen";

    let root = TempDir::new().unwrap();
    let output = TempDir::new().unwrap();
    let dir = root.path().join(ID);
    fs::create_dir(&dir).unwrap();
    // These files use the v0.9.5 on-disk schema directly, with synthetic content.
    let manifest = json!({
        "schema_version":1, "flight_id":ID, "parent_flight_id":null, "seat":null,
        "command":"talaria", "mode":"full", "started_at_ms":1000, "ended_at_ms":1020,
        "talaria_version":"0.9.5", "git_commit":null, "terminal":{"cols":40,"rows":8},
        "exit_code":1, "pinned":true, "pin_reasons":["non_zero_exit"], "dropped_events":0,
        "event_count":7, "first_error_seq":6, "marks":[]
    });
    fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    let mut message = row(
        2,
        "app.message",
        Some(1),
        json!({"overlay":"workflow_progress","action":"workflow_view","message_kind":"user",
               "state_summary":"private-legacy-state"}),
    );
    message["effects"] = json!(["workflow_open", "private-legacy-effect"]);
    let mut wire = row(
        4,
        "wire.ws.outbound",
        Some(3),
        json!({"role":"fleet","generation":2}),
    );
    wire["blob_refs"] = json!([BLOB_SHA256]);
    let mut error = row(
        6,
        "app.notice",
        Some(5),
        json!({"level":"error","message":"private-legacy-notice"}),
    );
    error["severity"] = json!("error");
    let mut events = File::create(dir.join("events.jsonl")).unwrap();
    for event in [
        row(1, "input.key", None, json!({"key":"Enter","kind":"press"})),
        message,
        row(
            3,
            "screen.keyframe",
            Some(2),
            json!({"reason":"overlay_open","snapshot_seq":3,"cols":40,"rows":8}),
        ),
        wire,
        row(5, "turn.started", Some(4), json!({"turn_id":"legacy-turn"})),
        error,
        row(7, "proc.exit", Some(6), json!({"role":"git","exit_code":1})),
    ] {
        writeln!(events, "{event}").unwrap();
    }
    let blobs = dir.join("blobs");
    fs::create_dir(&blobs).unwrap();
    fs::write(blobs.join(BLOB_SHA256), LEGACY_FRAME).unwrap();
    let snapshots = dir.join("snapshots");
    fs::create_dir(&snapshots).unwrap();
    let mut snapshot = GzEncoder::new(
        File::create(snapshots.join("3.json.gz")).unwrap(),
        Compression::fast(),
    );
    serde_json::to_writer(
        &mut snapshot,
        &json!({"cols":40,"rows":8,"reason":"overlay_open","lines":[SCREEN],"styles":[]}),
    )
    .unwrap();
    snapshot.finish().unwrap();

    let listing = json_run(root.path(), &["ls", "--json"]);
    assert_eq!(listing["total"], 1);
    assert_eq!(listing["omitted"], 0);
    let listed = &listing["flights"][0];
    assert_eq!(listed["flight_id"], ID);
    assert_eq!(listed["command"], "talaria");
    assert!(listed.get("app_name").is_none());
    assert!(listed.to_string().len() <= 384);

    let summary = json_run(root.path(), &["summary", "--json"]);
    assert_eq!(summary["flight_id"], ID);
    assert_eq!(summary["event_count"], 7);
    assert_eq!(summary["first_error"]["seq"], 6);
    assert_eq!(summary["truncated_tail"], false);

    let causal = json_run(root.path(), &["causal", "--around-error", "--json"]);
    let chain = causal["events"].as_array().unwrap();
    assert_eq!(chain[0]["seq"], 6);
    assert!(
        chain
            .iter()
            .any(|event| event["screen"]["lines"][0] == SCREEN)
    );

    let slice = json_run(root.path(), &["slice", "--from-seq", "1", "--json"]);
    let sliced = slice["events"].as_array().unwrap();
    assert_eq!(sliced.len(), 7);
    assert_eq!(sliced[0]["seq"], 1);
    assert_eq!(sliced[3]["blob_previews"], json!([LEGACY_FRAME]));

    let archive = output.path().join("scrubbed.json.gz");
    run(
        root.path(),
        &[
            "bundle",
            "--scrub-content",
            "--output",
            archive.to_str().unwrap(),
        ],
    );
    let scrubbed: Value =
        serde_json::from_reader(GzDecoder::new(File::open(archive).unwrap())).unwrap();
    assert_eq!(scrubbed["scrub_content"], true);
    let scrubbed_message = &scrubbed["events"][1];
    assert_eq!(scrubbed_message["event_name"], "app.message");
    assert_eq!(
        scrubbed_message["attrs"],
        json!({
            "overlay":"workflow_progress", "action":"workflow_view", "message_kind":"user"
        })
    );
    assert_eq!(scrubbed_message["effects"], json!(["workflow_open"]));
    assert_eq!(scrubbed["events"][3]["attrs"]["role"], "fleet");
    assert_eq!(scrubbed["events"][4]["event_name"], "turn.started");
    assert!(!scrubbed.to_string().contains("private-legacy-"));
    for attachment in ["blobs", "snapshots", "terminal_cast"] {
        assert!(scrubbed.get(attachment).is_none(), "included {attachment}");
    }

    let export = json_run(root.path(), &["export", "--perfetto"]);
    let trace = export["traceEvents"].as_array().unwrap();
    for name in ["Talaria", "Talaria transports", "Talaria subprocesses"] {
        assert!(
            trace.iter().any(|event| {
                event["ph"] == "M"
                    && event["name"] == "process_name"
                    && event["args"]["name"] == name
            }),
            "missing {name} process lane"
        );
    }
    assert!(trace.iter().any(|event| event["name"] == "app.message"));

    let fixture = output.path().join("regression");
    run(
        root.path(),
        &["to-fixture", "--output", fixture.to_str().unwrap()],
    );
    let replay =
        hermes_client::replay_source::ReplaySource::open(&fixture.join("frames.jsonl")).unwrap();
    let mut frames = replay.outbound();
    let frame = frames.next().unwrap();
    assert!(frames.next().is_none());
    assert_eq!(frame.generation, 2);
    assert_eq!(frame.frame["method"], "session.list");
    assert!(!frame.frame.to_string().contains("private-legacy-token"));
    let steps: Value =
        serde_json::from_reader(File::open(fixture.join("steps.json")).unwrap()).unwrap();
    assert_eq!(steps["screens"]["3"]["lines"][0], SCREEN);
    assert_eq!(steps["screens"]["3"]["reason"], "overlay_open");
    assert!(
        steps["steps"].as_array().unwrap().iter().any(|step| {
            step["kind"] == "websocket" && step["seq"] == 4 && step["frame_seq"] == 1
        })
    );
    let regression = fs::read_to_string(fixture.join("regression.rs")).unwrap();
    assert!(regression.contains("use hermes_client::ReplaySource;"));
}

#[test]
fn workspace_dependency_tree_stays_pure_rust() {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cargo_output = |args: &[&str]| {
        let mut cmd = Command::new(&cargo);
        cmd.current_dir(&root).args(args);
        let out = cmd.output().expect("could not run cargo");
        assert!(
            out.status.success(),
            "{cmd:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let tree = |args: &[&str]| {
        let base = [
            "tree",
            "--locked",
            "-e",
            "normal,build",
            "--target",
            "all",
            "--prefix",
            "none",
            "--color",
            "never",
        ];
        cargo_output(&[base.as_slice(), args].concat())
    };
    fn crate_names(tree: &str) -> BTreeSet<&str> {
        tree.lines()
            .filter_map(|line| line.split_whitespace().next())
            .collect()
    }

    let workspace = tree(&["--workspace"]);
    let names = crate_names(&workspace);
    for name in [
        "flight-sql",
        "flight-mcp",
        "rusqlite",
        "libsqlite3-sys",
        "duckdb",
    ] {
        assert!(!names.contains(name), "Talaria depends on {name}");
    }

    let consumer_tree = tree(&["-p", "flight-recorder"]);

    // Cargo can only enable all features for members of the selected workspace.
    // Use the exact recorder checkout resolved by Talaria's lockfile for that check.
    let metadata: Value = serde_json::from_str(&cargo_output(&[
        "metadata",
        "--locked",
        "--format-version",
        "1",
    ]))
    .unwrap();
    let manifest = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|package| package["name"] == "flight-recorder")
        .unwrap()["manifest_path"]
        .as_str()
        .unwrap();
    let recorder = tree(&[
        "--manifest-path",
        manifest,
        "-p",
        "flight-recorder",
        "--all-features",
    ]);
    for graph in [&consumer_tree, &recorder] {
        let names = crate_names(graph);
        assert!(names.contains("flight-recorder"));
        for name in [
            "cc",
            "flight-sql",
            "flight-mcp",
            "rusqlite",
            "libsqlite3-sys",
            "duckdb",
        ] {
            assert!(!names.contains(name), "flight-recorder depends on {name}");
        }
    }

    let reverse = tree(&["--workspace", "-i", "cc", "--depth", "1"]);
    let mut dependents = crate_names(&reverse);
    assert!(dependents.remove("cc"));
    assert_eq!(
        dependents,
        BTreeSet::from(["psm", "ring", "rquickjs-sys", "stacker"])
    );
}

#[test]
fn causal_around_error_and_mark_walks_request_and_cause_seq_under_token_budget() {
    let root = TempDir::new().unwrap();
    seed(root.path(), ID, true);
    let list = run(root.path(), &["ls", "--json"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&list).unwrap()["flights"][0]["flight_id"],
        ID
    );
    for (selector, anchor) in [("--around-error", 8), ("--at-mark", 9)] {
        let output = run(
            root.path(),
            &["causal", selector, "--max-tokens", "6000", "--json"],
        );
        assert!((output.len() + list.len()).div_ceil(4) < 8000);
        let doc: Value = serde_json::from_slice(&output).unwrap();
        let rows = doc["events"].as_array().unwrap();
        assert_eq!(rows[0]["seq"], anchor);
        assert_eq!(
            rows.iter().find(|e| e["seq"] == 2).unwrap()["screen"]["lines"][0],
            "Ready"
        );
        for seq in 1..=10 {
            assert!(rows.iter().any(|e| e["seq"] == seq));
        }
        let tiny = run(
            root.path(),
            &["causal", selector, "--max-tokens", "48", "--json"],
        );
        assert!(tiny.len() <= 192);
        assert_eq!(
            serde_json::from_slice::<Value>(&tiny).unwrap()["events"][0]["seq"],
            anchor
        );
    }
}

#[test]
fn truncated_tail_in_crashed_flight_recovers_prior_events_and_flags_truncation() {
    let root = TempDir::new().unwrap();
    let dir = seed(root.path(), ID, false);
    for name in ["terminal.cast", "events.jsonl"] {
        OpenOptions::new()
            .append(true)
            .open(dir.join(name))
            .unwrap()
            .write_all(b"{broken")
            .unwrap();
        let doc = json_run(
            root.path(),
            &["slice", ID, "--from-seq", "4", "--to-seq", "6", "--json"],
        );
        assert_eq!(doc["truncated_tail"], true);
        assert_eq!(doc["events"].as_array().unwrap().len(), 3);
    }
}

#[test]
fn bundle_scrub_content_strips_prompts_replies_and_workspace_text_while_keeping_structure() {
    let root = TempDir::new().unwrap();
    let output = TempDir::new().unwrap();
    seed(root.path(), ID, true);
    let archive = output.path().join("share.json.gz");
    run(
        root.path(),
        &[
            "bundle",
            ID,
            "--scrub-content",
            "--output",
            archive.to_str().unwrap(),
        ],
    );
    let doc: Value = serde_json::from_reader(GzDecoder::new(File::open(archive).unwrap())).unwrap();
    let text = doc.to_string();
    for secret in [
        "private-prompt",
        "private-file",
        "private-reply",
        "private-mark",
        "private-request",
        "fixture-secret",
        "Ready",
    ] {
        assert!(!text.contains(secret));
    }
    assert_eq!(doc["events"][1]["attrs"]["cols"], 40);
    assert_eq!(doc["events"][5]["attrs"]["status"], 403);
    assert_eq!(
        doc["events"][4]["request_id"],
        doc["events"][5]["request_id"]
    );
    assert!(doc["events"][4]["request_id"].is_string());
}

#[test]
fn export_perfetto_emits_valid_chrome_trace_slices_and_flows() {
    let root = TempDir::new().unwrap();
    seed(root.path(), ID, false);
    let trace = json_run(root.path(), &["export", ID, "--perfetto"]);
    for phase in ["X", "i", "s", "f"] {
        assert!(
            trace["traceEvents"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["ph"] == phase)
        );
    }
}

#[test]
fn tail_follows_append_only_events_without_opening_sockets() {
    let root = TempDir::new().unwrap();
    let dir = seed(root.path(), ID, false);
    let held = File::open(dir.join(".active.lock")).unwrap();
    held.lock().unwrap();
    let mut child = command(root.path())
        .args(["tail", ID, "--limit", "11", "--follow-ms", "4000", "--json"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert_eq!(
        serde_json::from_str::<Value>(&lines.next().unwrap().unwrap()).unwrap()["seq"],
        1
    );
    writeln!(
        OpenOptions::new()
            .append(true)
            .open(dir.join("events.jsonl"))
            .unwrap(),
        "{}",
        row(11, "proc.exit", Some(10), json!({"exit_code":0}))
    )
    .unwrap();
    let last = lines.last().unwrap().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&last).unwrap()["seq"], 11);
    assert!(child.wait().unwrap().success());
}

#[test]
fn to_fixture_compiles_sanitized_replay_and_screen_assertion_test() {
    let root = TempDir::new().unwrap();
    let dest = TempDir::new().unwrap();
    seed(root.path(), ID, false);
    let out = dest.path().join("regression");
    run(
        root.path(),
        &["to-fixture", ID, "--output", out.to_str().unwrap()],
    );
    let frames = out.join("frames.jsonl");
    let replay = hermes_client::replay_source::ReplaySource::open(&frames).unwrap();
    assert_eq!(replay.outbound().count(), 1);
    assert!(
        !fs::read_to_string(frames)
            .unwrap()
            .contains("fixture-secret")
    );
    let script: Value =
        serde_json::from_reader(File::open(out.join("steps.json")).unwrap()).unwrap();
    assert_eq!(script["screens"]["2"]["lines"][0], "Ready");
    assert_eq!(script["unsupported_transports"][0]["transport"], "http");
    assert_eq!(
        script["unsupported_transports"][0]["sequences"],
        json!([5, 6])
    );
    for kind in ["resize", "key", "screen"] {
        assert!(
            script["steps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["kind"] == kind)
        );
    }
    let code = fs::read_to_string(out.join("regression.rs")).unwrap();
    for word in ["TestBackend", "vt100", "assert"] {
        assert!(code.contains(word));
    }
}

#[test]
fn purge_removes_unpinned_flights_and_preserves_pinned_and_active_flights() {
    let root = TempDir::new().unwrap();
    let gone = seed(root.path(), ID, false);
    let pinned = seed(root.path(), OTHER, true);
    let active = seed(root.path(), ACTIVE, false);
    let held = File::open(active.join(".active.lock")).unwrap();
    held.lock().unwrap();
    run(root.path(), &["purge", "--all", "--dry-run"]);
    assert!(gone.exists());
    run(root.path(), &["purge", "--all"]);
    assert!(!gone.exists() && pinned.exists() && active.exists());
    run(root.path(), &["purge", "--all", "--include-pinned"]);
    assert!(!pinned.exists() && active.exists());
}

fn store_snapshot(root: &Path) -> Vec<(PathBuf, SystemTime, Option<Vec<u8>>)> {
    let mut pending = vec![root.to_owned()];
    let mut entries = Vec::new();
    while let Some(path) = pending.pop() {
        let meta = path.symlink_metadata().unwrap();
        let bytes = if meta.is_dir() {
            pending.extend(path.read_dir().unwrap().map(|entry| entry.unwrap().path()));
            None
        } else {
            assert!(meta.is_file(), "unexpected store entry {path:?}");
            Some(fs::read(&path).unwrap())
        };
        entries.push((path, meta.modified().unwrap(), bytes));
    }
    entries.sort();
    entries
}

#[test]
fn read_only_commands_never_mutate_flight_store_or_record_self_flights() {
    let root = TempDir::new().unwrap();
    let missing = root.path().join("missing");
    assert_eq!(
        json_run(&missing, &["ls", "--json"]),
        json!({"flights":[],"total":0,"omitted":0})
    );
    assert!(!missing.exists());
    seed(root.path(), ID, true);
    let output = TempDir::new().unwrap();
    let archive = output.path().join("diag.gz");
    let fixture = output.path().join("test");
    let before = store_snapshot(root.path());
    for args in [
        vec!["ls"],
        vec!["summary", "--last"],
        vec!["causal", "--at-mark"],
        vec!["slice", "--from-ms", "1001"],
        vec!["status"],
        vec!["tail", "--once"],
        vec!["export", "--perfetto"],
        vec!["bundle", "--output", archive.to_str().unwrap()],
        vec!["to-fixture", "--output", fixture.to_str().unwrap()],
    ] {
        run(root.path(), &args);
    }
    let mut report = fork_terminal::talaria(
        &["flight", "report", "--last", "--yes", "--output"],
        output.path(),
    );
    report
        .arg(output.path().join("report.gz"))
        .env("TALARIA_FLIGHT_DIR", root.path());
    success(fork_terminal::captured(
        report,
        std::time::Duration::from_secs(15),
    ));
    let clip = output.path().join("clip.cast");
    run(
        root.path(),
        &["clip", "--yes", "--out", clip.to_str().unwrap()],
    );
    for played in [ID, clip.to_str().unwrap()] {
        let mut player = fork_terminal::Launch::new(output.path())
            .args(&["flight", "replay", played])
            .env("TALARIA_FLIGHT_DIR", root.path().to_str().unwrap())
            .spawn();
        assert!(player.wait_for_text("Ready", std::time::Duration::from_secs(15)));
        player.type_keys("q");
        let exit = player.wait_exit(std::time::Duration::from_secs(15));
        assert_eq!(exit.code, Some(0));
    }
    assert_eq!(before, store_snapshot(root.path()));
}

mod report_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    const SECTIONS: [&str; 6] = [
        "generated_by",
        "system",
        "terminal",
        "doctor",
        "config",
        "flight",
    ];
    const REMOTE: &str = "private-report-remote";
    const NOTICE: &str = "private_setting_0123456789abcdef0123456789abcdef";
    const TOKEN: &str = "private_token_0123456789abcdef0123456789abcdef";
    // The invalid scope produces a notice with embedded quotation marks.
    const SETTINGS: &str = "[flight]\nunknown_option = 'private-setting-value'\n[notifications]\nfleet_finished = 'invalid'\n";
    // The control probe has a five-second timeout. Bound the process too, including startup.
    const LIMIT: Duration = Duration::from_secs(15);

    #[test]
    fn report_writes_versions_doctor_notices_and_scrubbed_flight() {
        let f = Fixture::new();
        let mut doctor =
            fork_terminal::talaria(&["--no-flight", "doctor", "--json"], f.home.path());
        doctor.env_remove("HERMES_HOME");
        let offline = fork_terminal::captured(doctor, LIMIT);
        assert_eq!(offline.status.code(), Some(1));
        let reference: Value = serde_json::from_slice(&offline.stdout).unwrap();
        assert_offline(&reference);
        let (doc, text) = f.write();
        assert_eq!(doc["format"], "talaria.flight-report.v1");
        assert!(!doc["summary"].as_str().unwrap().trim().is_empty());
        assert_eq!(
            doc["generated_by"]["talaria_version"],
            env!("CARGO_PKG_VERSION")
        );
        assert_eq!(
            doc["generated_by"]["build_commit"],
            env!("TALARIA_BUILD_COMMIT")
        );
        assert_eq!(
            doc["generated_by"]["hermes_tested"],
            hermes_contract::pinned::TAG
        );
        assert_eq!(doc["system"]["os"], std::env::consts::OS);
        assert_eq!(doc["system"]["arch"], std::env::consts::ARCH);
        assert_eq!(doc["terminal"]["program"], "example-terminal");
        for field in ["columns", "rows"] {
            assert!(doc["terminal"].get(field).is_some());
        }
        assert_offline(&doc["doctor"]);
        for id in ["gateway", "talaria_config", "flight_recorder"] {
            assert_eq!(check(&doc["doctor"], id), check(&reference, id));
        }
        assert_eq!(doc["config"]["source"], "file");
        assert_eq!(doc["config"]["fail_safe"], false);
        assert!(!doc["config"]["notices"].as_array().unwrap().is_empty());
        let flight = &doc["flight"];
        assert_eq!(flight["id"], ID);
        assert_eq!(flight["mode"], "full");
        assert_eq!(flight["recorded_by"]["talaria_version"], "0.9.5");
        assert_eq!(flight["recorded_by"]["build_commit"], "0123456789ab");
        assert_eq!(flight["error_kinds"], json!(["unknown"]));
        let bundle = f.home.path().join("reference.gz");
        run(
            &f.store,
            &[
                "bundle",
                ID,
                "--scrub-content",
                "--output",
                bundle.to_str().unwrap(),
            ],
        );
        assert_eq!(flight["bundle"], archive(&bundle));
        for name in SECTIONS {
            assert_eq!(
                doc["sizes"][name],
                serde_json::to_vec(&doc[name]).unwrap().len()
            );
        }
        assert_eq!(
            fs::metadata(&f.out).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(text.contains(f.out.to_str().unwrap()));
        assert!(text.contains("https://github.com/infiquetra/talaria/issues/new"));
    }

    #[test]
    fn report_archive_contains_no_prompt_reply_or_screen_text() {
        use sha2::{Digest, Sha256};
        let f = Fixture::new();
        let dir = f.store.join(ID);
        let attachment = b"private-attachment";
        let digest = hex::encode(Sha256::digest(attachment));
        fs::create_dir(dir.join("blobs")).unwrap();
        fs::write(dir.join("blobs").join(&digest), attachment).unwrap();
        let path = f.home.path().join("private-workspace");
        let mut events = f.events();
        events[3]["blob_refs"] = json!([digest]);
        events[3]["attrs"]["frame"]["params"] = json!({"path": path, "token": TOKEN});
        f.set_events(&events);
        // The recovery notice quotes the selected alias, and the unknown key comes from disk.
        let remote = f.remote();
        let config = f.home.path().join(".talaria/config.toml");
        fs::write(
            config.with_added_extension("last-good"),
            format!("[flight]\n{NOTICE} = true\n[hermes]\ndefault_remote = '{REMOTE}'\n"),
        )
        .unwrap();
        fs::write(config, "[broken").unwrap();
        let notices = talaria_app::config::load_user_config(f.home.path())
            .notices
            .join(" ");
        assert!(
            notices.contains(REMOTE) && notices.contains(NOTICE),
            "{notices}"
        );
        let mut cmd = f.command(&f.out);
        cmd.arg("--yes")
            .env("HERMES_HOME", f.home.path().join("override"))
            .env("TERM_PROGRAM", format!("{} {TOKEN}", path.display()));
        let (output, counts) = gateways(&f, cmd, false);
        let text = written(output);
        assert_eq!(counts, [0, 0, 1]);
        let doc = archive(&f.out);
        assert!(!doc["config"]["notices"].as_array().unwrap().is_empty());
        assert_eq!(doc["doctor"]["format"], "talaria-doctor-v1");
        assert!(doc["doctor"].to_string().contains("1.2.34"));
        assert!(
            check(&doc["doctor"], "profiles")["details"]
                .to_string()
                .contains("parked")
        );
        assert!(doc["flight"]["bundle"].get("attachments").is_none());
        let address = remote.local_addr().unwrap().to_string();
        for marker in [
            "private-prompt",
            "private-file",
            "private-reply",
            "private-mark",
            "private-request",
            "Ready",
            "private-attachment",
            "private-workspace",
            TOKEN,
            NOTICE,
            REMOTE,
            &address,
            "private-doctor-path",
            "private_doctor_token",
        ] {
            assert!(!doc.to_string().contains(marker), "archive leaked {marker}");
            assert!(!text.contains(marker), "preview leaked {marker}");
        }
    }

    #[test]
    fn report_preview_lists_sections_and_writes_nothing_without_yes() {
        let f = Fixture::new();
        let gateway = fork_gateway::StandaloneGateway::start(f.home.path());
        gateway.doctor_set_state("starting");
        let launch = |yes: bool| {
            let mut args = vec![
                "flight",
                "report",
                "--last",
                "--output",
                f.out.to_str().unwrap(),
            ];
            if yes {
                args.push("--yes");
            }
            fork_terminal::Launch::new(f.home.path())
                .args(&args)
                .env("TALARIA_FLIGHT_DIR", f.store.to_str().unwrap())
                .env("TERM_PROGRAM", "example-terminal")
                .size(40, 120)
                .spawn()
        };
        let mut decline = launch(false);
        let preview = before_answer(&mut decline, &f.out);
        decline.type_keys("no\r");
        assert!(!decline.wait_exit(LIMIT).timed_out);
        assert!(!f.out.exists());

        let mut accept = launch(false);
        let confirmed = before_answer(&mut accept, &f.out);
        // A second settings read after confirmation must not change the payload.
        write_config(f.home.path(), "[flight]\nmode = 'off'\n");
        accept.type_keys("yes\r");
        assert_eq!(accept.wait_exit(LIMIT).code, Some(0));
        let bytes = fs::read(&f.out).unwrap();
        let doc = archive(&f.out);
        assert_eq!(doc["terminal"]["columns"], 120);
        assert_eq!(doc["terminal"]["rows"], 40);
        assert!(doc["doctor"].to_string().contains("0.22.4"));
        assert!(!doc["config"]["notices"].as_array().unwrap().is_empty());
        for shown in [&preview, &confirmed] {
            check_preview(shown, &doc, bytes.len());
        }
        fs::remove_file(&f.out).unwrap();
        write_config(f.home.path(), SETTINGS);
        let mut script = launch(true);
        assert_eq!(script.wait_exit(LIMIT).code, Some(0));
        script.settle();
        check_preview(
            &String::from_utf8(script.raw_output()).unwrap(),
            &doc,
            bytes.len(),
        );
        assert_eq!(fs::read(&f.out).unwrap(), bytes);
    }

    #[test]
    fn report_rechecks_the_output_folder_after_confirmation() {
        let f = Fixture::new();
        let folder = f.home.path().join("destination");
        fs::create_dir(&folder).unwrap();
        let path = folder.join("report.gz");
        let before = store_snapshot(&f.store);
        let mut terminal = fork_terminal::Launch::new(f.home.path())
            .args(&["flight", "report", "--output", path.to_str().unwrap()])
            .env("TALARIA_FLIGHT_DIR", f.store.to_str().unwrap())
            .spawn();
        before_answer(&mut terminal, &path);
        fs::remove_dir(&folder).unwrap();
        std::os::unix::fs::symlink(&f.store, &folder).unwrap();
        terminal.type_keys("yes\r");
        assert_eq!(terminal.wait_exit(LIMIT).code, Some(1));
        assert_eq!(before, store_snapshot(&f.store));
        assert!(!path.exists());
    }

    #[test]
    fn report_refuses_without_terminal_or_yes() {
        let f = Fixture::new();
        let mut no_home = f.command(&f.out);
        no_home.env_remove("HOME").env_remove("TALARIA_FLIGHT_DIR");
        for cmd in [f.command(&f.out), no_home] {
            let output = fork_terminal::captured(cmd, LIMIT);
            assert_eq!(output.status.code(), Some(2));
            let message = transcript(&output);
            assert!(message.contains("--yes"), "{message}");
            assert!(!f.out.exists());
        }
    }

    #[test]
    fn report_refuses_existing_output_and_paths_inside_the_store() {
        let f = Fixture::new();
        fs::write(&f.out, b"keep this file").unwrap();
        let inside = f.store.join(ID).join("report.gz");
        for (path, reason) in [(&f.out, "exists"), (&inside, "flight store")] {
            let mut cmd = f.command(path);
            cmd.arg("--yes");
            let out = fork_terminal::captured(cmd, LIMIT);
            assert!(!out.status.success());
            assert!(transcript(&out).contains(reason), "{}", transcript(&out));
            assert_eq!(fs::read(&f.out).unwrap(), b"keep this file");
            assert!(!inside.exists());
        }
    }

    #[test]
    fn report_says_when_flight_is_metadata_only() {
        for mode in ["metadata", "full"] {
            let f = Fixture::new();
            f.manifest(|m| {
                m["mode"] = json!(mode);
                m["exit_code"] = json!(0);
                m["event_count"] = json!(1);
                m["first_error_seq"] = Value::Null;
                m["marks"] = json!([]);
            });
            f.set_events(&[row(1, "input.resize", None, json!({"cols":80,"rows":24}))]);
            let (doc, text) = f.write();
            assert_eq!(doc["flight"]["mode"], mode);
            assert_eq!(doc["flight"]["error_kinds"], json!([]));
            let summary = doc["summary"].as_str().unwrap();
            let first = text.lines().next().unwrap();
            assert!(first.contains(summary), "{first}");
            let summary = summary.to_lowercase();
            if mode == "metadata" {
                assert!(summary.contains("metadata"), "{summary}");
            } else {
                assert!(summary.contains("no error"), "{summary}");
            }
        }
    }

    #[test]
    fn report_error_kinds_match_the_failure_card_and_fold_unknown_notices() {
        use super::report_events::{SESSION, ev};
        use talaria_core::session::{SessionId, SessionState, failure_card, update};
        let mut state = SessionState::empty(SessionId::new(SESSION));
        update(&mut state, ev(1, "message.start", json!({})));
        update(
            &mut state,
            ev(
                2,
                "message.complete",
                json!({
                    "status": "error", "error": "private-reply",
                    "error_surface": {"layer":"provider","code":"busy","retryable":true}
                }),
            ),
        );
        let card = failure_card(&state).unwrap();
        assert_eq!(card.kind.as_str(), "provider_unavailable");
        for kind in ["provider_unavailable", "private-unrecognized-kind", "http"] {
            let f = Fixture::new();
            let mut events = f.events();
            events[7]["attrs"]["error_kind"] = json!(kind);
            f.set_events(&events);
            let (doc, _) = f.write();
            let expected = if kind == "provider_unavailable" {
                card.kind.as_str()
            } else {
                "unknown"
            };
            assert_eq!(doc["flight"]["error_kinds"], json!([expected]));
            assert!(!doc.to_string().contains("private-unrecognized-kind"));
            if kind == "provider_unavailable" {
                assert_eq!(
                    doc["flight"]["bundle"]["events"][7]["attrs"]["error_kind"],
                    expected
                );
            }
        }
    }

    #[test]
    fn report_lists_unique_sorted_error_notices_only() {
        let f = Fixture::new();
        let mut events = f.events();
        for (index, kind) in ["submit_not_sent", "session_gone", "submit_not_sent"]
            .into_iter()
            .enumerate()
        {
            events[index]["event_name"] = json!("app.notice");
            events[index]["severity"] = json!("error");
            events[index]["attrs"] = json!({"level":"error", "error_kind":kind});
        }
        events[3]["event_name"] = json!("app.notice");
        events[3]["attrs"] = json!({"level":"info", "error_kind":"submit_outcome_unknown"});
        events[4]["severity"] = json!("error");
        events[4]["attrs"]["error_kind"] = json!("provider_unavailable");
        f.set_events(&events);
        let (doc, _) = f.write();
        assert_eq!(
            doc["flight"]["error_kinds"],
            json!(["session_gone", "submit_not_sent", "unknown"])
        );
    }

    #[test]
    fn report_scrubs_short_setting_and_profile_names_and_invalid_build_metadata() {
        let f = Fixture::new();
        write_config(f.home.path(), "[flight]\nprivate_key_name = true\n");
        f.manifest(|m| {
            m["talaria_version"] = json!("private-version");
            m["git_commit"] = json!("private-commit");
        });
        let mut cmd = f.command(&f.out);
        cmd.arg("--yes");
        let (output, _) = gateways(&f, cmd, false);
        let text = written(output);
        let doc = archive(&f.out);
        for marker in [
            "private_key_name",
            "private-profile",
            "private-version",
            "private-commit",
        ] {
            assert!(!doc.to_string().contains(marker), "archive leaked {marker}");
            assert!(!text.contains(marker), "preview leaked {marker}");
        }
    }

    #[test]
    fn report_contacts_only_the_configured_home() {
        let doc = target(Target::Configured, [0, 1, 0]);
        assert_eq!(check(&doc["doctor"], "gateway")["summary"], "starting");
    }

    #[test]
    fn report_explicit_home_overrides_configured_home_and_default_remote() {
        let doc = target(Target::Override, [0, 0, 1]);
        assert_eq!(check(&doc["doctor"], "gateway")["summary"], "starting");
    }

    #[test]
    fn report_default_remote_contacts_nothing_and_discloses_no_target() {
        let doc = target(Target::Remote, [0, 0, 0]);
        assert_eq!(doc["doctor"], json!({"unavailable":"remote_gateway"}));
    }

    #[test]
    fn report_silent_gateway_finishes_with_real_doctor_timeout_row() {
        let doc = target(Target::Silent, [0, 1, 0]);
        assert_offline(&doc["doctor"]);
        let gateway = check(&doc["doctor"], "gateway");
        assert!(
            gateway.to_string().contains("gateway did not answer"),
            "{gateway}"
        );
    }

    struct Fixture {
        home: TempDir,
        store: PathBuf,
        out: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let home = TempDir::new().unwrap();
            let store = home.path().join(".talaria/flights");
            let out = home.path().join("report.json.gz");
            seed(&store, ID, true);
            write_config(home.path(), SETTINGS);
            let f = Self { home, store, out };
            f.manifest(|m| {
                m["talaria_version"] = json!("0.9.5");
                m["git_commit"] = json!("0123456789ab");
            });
            let mut events = f.events();
            events[7]["attrs"]["level"] = json!("error");
            f.set_events(&events);
            f
        }

        fn manifest(&self, edit: impl FnOnce(&mut Value)) {
            let path = self.store.join(ID).join("manifest.json");
            let mut m = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            edit(&mut m);
            fs::write(path, m.to_string()).unwrap();
        }

        fn events(&self) -> Vec<Value> {
            fs::read_to_string(self.store.join(ID).join("events.jsonl"))
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect()
        }

        fn set_events(&self, rows: &[Value]) {
            let mut file = File::create(self.store.join(ID).join("events.jsonl")).unwrap();
            for event in rows {
                writeln!(file, "{event}").unwrap();
            }
        }

        fn command(&self, out: &Path) -> Command {
            let mut cmd =
                fork_terminal::talaria(&["flight", "report", ID, "--output"], self.home.path());
            cmd.arg(out)
                .env_remove("HERMES_HOME")
                .env("TERM_PROGRAM", "example-terminal")
                .env("TALARIA_FLIGHT_DIR", &self.store);
            cmd
        }

        fn write(&self) -> (Value, String) {
            let mut cmd = self.command(&self.out);
            cmd.arg("--yes");
            let text = written(fork_terminal::captured(cmd, LIMIT));
            (archive(&self.out), text)
        }

        fn remote(&self) -> std::net::TcpListener {
            // Background services can connect to new localhost listeners during the
            // silent-gateway test. Prefer a distinct loopback address where available.
            let listener = std::net::TcpListener::bind("127.0.0.2:0")
                .or_else(|_| std::net::TcpListener::bind("127.0.0.1:0"))
                .unwrap();
            listener.set_nonblocking(true).unwrap();
            let url = format!("https://{}", listener.local_addr().unwrap());
            hermes_client::remote::validate_base(&url.parse().unwrap()).unwrap();
            fs::write(
                self.home.path().join(".talaria/remotes.toml"),
                format!("[remotes.{REMOTE}]\nurl = '{url}'\n"),
            )
            .unwrap();
            listener
        }
    }

    fn transcript(output: &Output) -> String {
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    }

    fn written(output: Output) -> String {
        let text = transcript(&output);
        assert!(output.status.success(), "{}: {text}", output.status);
        text
    }

    fn archive(path: &Path) -> Value {
        serde_json::from_reader(GzDecoder::new(File::open(path).unwrap())).unwrap()
    }

    fn check<'a>(doctor: &'a Value, id: &str) -> &'a Value {
        assert_eq!(doctor["format"], "talaria-doctor-v1");
        assert_eq!(doctor["profile"], "default");
        doctor["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap_or_else(|| panic!("missing {id}: {doctor}"))
    }

    fn assert_offline(doctor: &Value) {
        assert_eq!(doctor["overall"], "fail");
        assert_eq!(check(doctor, "gateway")["severity"], "fail");
        for id in ["talaria_config", "flight_recorder"] {
            assert_ne!(check(doctor, id)["severity"], "skip");
        }
    }

    fn before_answer(terminal: &mut fork_terminal::Terminal, path: &Path) -> String {
        assert!(terminal.wait_first_frame(LIMIT).is_some());
        terminal.settle();
        let preview = String::from_utf8(terminal.raw_output()).unwrap();
        assert!(!terminal.exited(), "{preview}");
        assert!(!path.exists());
        preview
    }

    fn check_preview(text: &str, doc: &Value, compressed: usize) {
        fn check_strings(text: &str, value: &Value) {
            match value {
                Value::String(s) => assert!(text.contains(s), "missing {s:?} from {text}"),
                Value::Array(a) => a.iter().for_each(|v| check_strings(text, v)),
                Value::Object(o) => {
                    for (key, v) in o {
                        // Structural labels and the embedded archive are not free text.
                        if !matches!(
                            key.as_str(),
                            "bundle"
                                | "id"
                                | "format"
                                | "severity"
                                | "overall"
                                | "mode"
                                | "source"
                                | "error_kinds"
                        ) {
                            check_strings(text, v);
                        }
                    }
                }
                _ => {}
            }
        }
        check_strings(text, doc);
        let lower = text.to_lowercase();
        for name in SECTIONS {
            let size = serde_json::to_vec(&doc[name]).unwrap().len();
            assert_eq!(doc["sizes"][name], size);
            assert!(
                lower
                    .lines()
                    .any(|line| line.replace(' ', "_").contains(name)
                        && line
                            .split(|c: char| !c.is_ascii_digit())
                            .any(|n| n == size.to_string())),
                "missing {name} ({size} bytes) in {text}"
            );
        }
        assert!(
            lower
                .lines()
                .any(|line| (line.contains("compress") || line.contains("gzip"))
                    && line
                        .split(|c: char| !c.is_ascii_digit())
                        .any(|n| n == compressed.to_string())),
            "missing compressed size {compressed} in {text}"
        );
    }

    enum Target {
        Configured,
        Override,
        Remote,
        Silent,
    }

    fn target(case: Target, expected: [usize; 3]) -> Value {
        let f = Fixture::new();
        let home = f.home.path();
        // The silent probe only uses the configured Unix socket. A TCP listener
        // left open for the entire timeout can receive unrelated loopback traffic.
        let listener = (!matches!(case, Target::Silent)).then(|| f.remote());
        let mut settings = String::from("[hermes]\nhome = '~/configured'\n");
        if matches!(case, Target::Remote | Target::Override) {
            settings.push_str(&format!("default_remote = '{REMOTE}'\n"));
        }
        write_config(home, &settings);
        let bin = home.join("bin");
        fs::create_dir(&bin).unwrap();
        for program in ["talaria", "hermes", "tput"] {
            let path = bin.join(program);
            fs::write(
                &path,
                "#!/bin/sh\necho \"$0\" >> \"$HOME/invoked\"\nexit 99\n",
            )
            .unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let mut cmd = f.command(&f.out);
        cmd.arg("--yes")
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()));
        if matches!(case, Target::Override) {
            cmd.env("HERMES_HOME", home.join("override"));
        }
        let before = store_snapshot(&f.store);
        let (output, counts) = gateways(&f, cmd, matches!(case, Target::Silent));
        assert_eq!(before, store_snapshot(&f.store));
        assert!(
            !home.join("invoked").exists(),
            "report started a child command"
        );
        let text = written(output);
        assert_eq!(
            counts, expected,
            "connections to default, configured, override"
        );
        let doc = archive(&f.out);
        assert_eq!(doc["flight"]["id"], ID);
        let address = listener.map(|listener| {
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
            listener.local_addr().unwrap().to_string()
        });
        for marker in std::iter::once(REMOTE).chain(address.as_deref()) {
            assert!(!doc.to_string().contains(marker), "archive leaked {marker}");
            assert!(!text.contains(marker), "command output leaked {marker}");
        }
        doc
    }

    // Count accepted connections, including a client which disconnects before writing a verb.
    // A starting gateway gives doctor an identity without requiring a live session service.
    fn gateways(f: &Fixture, cmd: Command, silent: bool) -> (Output, [usize; 3]) {
        use std::os::unix::net::UnixListener;
        let listeners = [".hermes", "configured", "override"].map(|name| {
            let home = f.home.path().join(name);
            fs::create_dir(&home).unwrap();
            fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
            let path = home.join("gateway.sock");
            let listener = UnixListener::bind(&path).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
            listener.set_nonblocking(true).unwrap();
            listener
        });
        let reply = json!({"protocol":1,"id":1,"ok":true,"result":{
            "runtime_protocol":1,"state":"starting","code_version":"1.2.34",
            "served_profiles":[{"home":f.home.path()}],
            "parked_profiles":{"private-profile":format!("{} private_doctor_token_0123456789abcdef0123456789abcdef",
                f.home.path().join("private-doctor-path").display())}
        }});
        let mut counts = [0; 3];
        let child = std::thread::spawn(move || fork_terminal::captured(cmd, LIMIT));
        loop {
            // Drain even after exit, so a forbidden last-moment connection is counted.
            let finished = child.is_finished();
            for (index, listener) in listeners.iter().enumerate() {
                loop {
                    let (mut socket, _) = match listener.accept() {
                        Ok(pair) => pair,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(e) => panic!("accept: {e}"),
                    };
                    socket.set_nonblocking(false).unwrap();
                    counts[index] += 1;
                    socket.set_read_timeout(Some(LIMIT)).unwrap();
                    let mut line = String::new();
                    let mut reader = BufReader::new(&socket);
                    reader.read_line(&mut line).unwrap();
                    let request: Value = serde_json::from_str(&line).unwrap();
                    assert_eq!(request["verb"], "identify");
                    if silent {
                        // Let the real doctor timeout close the connection.
                        assert_eq!(reader.read_line(&mut line).unwrap(), 0);
                    } else {
                        writeln!(socket, "{reply}").unwrap();
                    }
                }
            }
            if finished {
                return (child.join().unwrap(), counts);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[path = "../../talaria-core/tests/support/events.rs"]
mod report_events;

#[test]
fn windows_budgets_and_bookmarks_use_recorded_values() {
    let root = TempDir::new().unwrap();
    let dir = seed(root.path(), ID, false);
    let mut file = OpenOptions::new()
        .append(true)
        .open(dir.join("events.jsonl"))
        .unwrap();
    for row in [
        row(11, "turn.started", None, json!({"turn_id":"a"})),
        row(
            12,
            "proc.spawn",
            Some(11),
            json!({"program":"large".repeat(2000)}),
        ),
        row(13, "turn.settled", Some(12), json!({"turn_id":"a"})),
        row(14, "user.mark", None, json!({})),
    ] {
        writeln!(file, "{row}").unwrap();
    }
    let selected = json_run(
        root.path(),
        &[
            "slice",
            "--turn",
            "a",
            "--from-ms",
            "1012",
            "--to-ms",
            "1013",
            "--json",
        ],
    );
    assert_eq!(selected["events"][0]["seq"], 12);
    assert_eq!(selected["events"][1]["seq"], 13);
    for (mark, seq) in [("1", 9), ("2", 14), ("9", 9)] {
        let report = json_run(root.path(), &["causal", "--at-mark", mark, "--json"]);
        assert_eq!(report["events"][0]["seq"], seq);
    }
    let summary = json_run(root.path(), &["summary", "--json"]);
    assert_eq!(summary["latest_mark"]["seq"], 14);
    assert_eq!(summary["first_error"]["highlight"], "private-reply");
    assert_eq!(summary["event_count"], 14);
    for cap in [1, 2, 8, 20, 40, 80, 300] {
        for json_mode in [false, true] {
            let mut args = vec!["slice", "--turn", "a", "--max-tokens"];
            let number = cap.to_string();
            args.push(&number);
            if json_mode {
                args.push("--json");
            }
            let output = run(root.path(), &args);
            assert!(output.len() <= 4 * cap);
            if json_mode {
                serde_json::from_slice::<Value>(&output).unwrap();
            }
        }
    }
    assert!(
        !command(root.path())
            .args(["slice", "--from-ms", "1020", "--to-ms", "1000"])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn incomplete_lines_are_recoverable_only_at_the_end_of_a_stream() {
    let root = TempDir::new().unwrap();
    let dir = seed(root.path(), ID, false);
    let mut cast = OpenOptions::new()
        .append(true)
        .open(dir.join("terminal.cast"))
        .unwrap();
    writeln!(cast, "null").unwrap();
    assert_eq!(
        json_run(root.path(), &["summary", "--json"])["truncated_tail"],
        true
    );
    let tail = run(root.path(), &["tail", "--once", "--cast", "--json"]);
    assert!(
        String::from_utf8(tail)
            .unwrap()
            .contains("\"truncated_tail\":true")
    );
    writeln!(cast, "[0.0,\"o\",\"after corruption\"]").unwrap();
    assert!(
        !command(root.path())
            .arg("summary")
            .output()
            .unwrap()
            .status
            .success()
    );
    fs::remove_file(dir.join("terminal.cast")).unwrap();
    let path = dir.join("events.jsonl");
    let complete = row(11, "user.mark", None, json!({})).to_string();
    let mut events = OpenOptions::new().append(true).open(path).unwrap();
    write!(events, "{complete}").unwrap();
    let summary = json_run(root.path(), &["summary", "--json"]);
    assert_eq!(summary["truncated_tail"], true);
    assert_eq!(summary["event_count"], 10);
    writeln!(events).unwrap();
    assert_eq!(
        json_run(root.path(), &["summary", "--json"])["event_count"],
        11
    );
}

#[test]
fn status_age_filter_and_export_destinations_respect_store_boundaries() {
    let root = TempDir::new().unwrap();
    let dir = seed(root.path(), ID, false);
    let pinned = seed(root.path(), OTHER, true);
    let held = File::open(pinned.join(".active.lock")).unwrap();
    held.lock().unwrap();
    let status = json_run(root.path(), &["status", "--json"]);
    for field in ["pinned_count", "unpinned_count", "active_count"] {
        assert_eq!(status[field], 1);
    }
    assert!(status["pinned_bytes"].as_u64().unwrap() > 0);
    assert_eq!(status["max_unpinned_bytes"], 512 << 20);
    for path in [dir.join("new.gz"), dir.join("manifest.json")] {
        assert!(
            !command(root.path())
                .args(["bundle", "--output"])
                .arg(&path)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    fs::remove_file(dir.join(".active.lock")).unwrap();
    let removed = json_run(
        root.path(),
        &["purge", "--older-than", "2h", "--include-pinned", "--json"],
    );
    assert_eq!(removed["flights"], json!([]));
    assert!(dir.is_dir() && pinned.is_dir());
}

#[test]
fn flight_commands_honor_configured_dir_and_retention_limits() {
    let home = TempDir::new().unwrap();
    let configured_dir = home.path().join("custom-flights");
    write_config(
        home.path(),
        "[flight]\ndir = \"~/custom-flights\"\nmax_bytes = 12345678\nmax_age_days = 3\nmax_pinned_bytes = 23456789\n",
    );

    // Missing configured store still exits 0 with an empty list and does not create the folder.
    let missing_ls: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(home.path())
            .args(["ls", "--json"])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert_eq!(missing_ls, json!({"flights":[],"total":0,"omitted":0}));
    assert!(!configured_dir.exists());

    let missing_status: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(home.path())
            .args(["status", "--json"])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert!(!configured_dir.exists());
    assert_eq!(missing_status["root"], configured_dir.to_str().unwrap());
    assert_eq!(missing_status["total_flights"], 0);
    assert_eq!(missing_status["max_unpinned_bytes"], 12_345_678);
    assert_eq!(missing_status["max_age_days"], 3);
    assert_eq!(missing_status["max_pinned_bytes"], 23_456_789);

    // Seed configured store and a decoy recording in the default ~/.talaria/flights directory.
    let configured_unpinned = seed(&configured_dir, ID, false);
    seed(&configured_dir, OTHER, true);
    let decoy = seed(&home.path().join(".talaria/flights"), ACTIVE, false);

    let listed: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(home.path())
            .args(["ls", "--json"])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert_eq!(listed["total"], 2);
    let listed_ids: BTreeSet<&str> = listed["flights"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["flight_id"].as_str().unwrap())
        .collect();
    assert_eq!(listed_ids, BTreeSet::from([ID, OTHER]));

    let status: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(home.path())
            .args(["status", "--json"])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert_eq!(status["root"], configured_dir.to_str().unwrap());
    assert_eq!(status["total_flights"], 2);
    assert_eq!(status["unpinned_count"], 1);
    assert_eq!(status["pinned_count"], 1);
    assert_eq!(status["max_unpinned_bytes"], 12_345_678);
    assert_eq!(status["max_age_days"], 3);
    assert_eq!(status["max_pinned_bytes"], 23_456_789);

    let dry_run: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(home.path())
            .args(["purge", "--dry-run", "--all", "--json"])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert_eq!(dry_run["dry_run"], true);
    assert_eq!(dry_run["flights"], json!([ID]));
    assert!(configured_unpinned.exists());
    assert!(decoy.exists());

    // Malformed config.toml falls back safely to ~/.talaria/flights and default limits.
    let bad_home = TempDir::new().unwrap();
    write_config(bad_home.path(), "[flight\nnot valid toml");
    seed(&bad_home.path().join(".talaria/flights"), ID, false);
    let fallback_ls: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(bad_home.path())
            .args(["ls", "--json"])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert_eq!(fallback_ls["total"], 1);
    assert_eq!(fallback_ls["flights"][0]["flight_id"], ID);
    let fallback_status: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(bad_home.path())
            .args(["status", "--json"])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert_eq!(fallback_status["max_unpinned_bytes"], 512 << 20);
    assert_eq!(fallback_status["max_age_days"], 14);
    assert_eq!(fallback_status["max_pinned_bytes"], 1 << 30);
}

#[test]
fn flight_dir_cli_precedence_and_help_follow_four_level_order() {
    const FLAG_ID: &str = "10000000000000000000000000000001";
    const ENV_ID: &str = "20000000000000000000000000000002";
    const CONFIG_ID: &str = "30000000000000000000000000000003";
    const DEFAULT_ID: &str = "40000000000000000000000000000004";

    let home = TempDir::new().unwrap();
    let flag_dir = TempDir::new().unwrap();
    let env_dir = TempDir::new().unwrap();
    let config_dir = TempDir::new().unwrap();
    let default_dir = home.path().join(".talaria/flights");

    seed(flag_dir.path(), FLAG_ID, false);
    seed(env_dir.path(), ENV_ID, false);
    seed(config_dir.path(), CONFIG_ID, false);
    seed(&default_dir, DEFAULT_ID, false);

    write_config(
        home.path(),
        &format!("[flight]\ndir = '{}'\n", config_dir.path().display()),
    );

    // 1. --flight-dir beats TALARIA_FLIGHT_DIR, config.toml, and ~/.talaria/flights.
    let from_flag: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(home.path())
            .env("TALARIA_FLIGHT_DIR", env_dir.path())
            .args([
                "--flight-dir",
                flag_dir.path().to_str().unwrap(),
                "ls",
                "--json",
            ])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert_eq!(from_flag["flights"][0]["flight_id"], FLAG_ID);

    // 2. TALARIA_FLIGHT_DIR beats config.toml and ~/.talaria/flights.
    let from_env: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(home.path())
            .env("TALARIA_FLIGHT_DIR", env_dir.path())
            .args(["ls", "--json"])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert_eq!(from_env["flights"][0]["flight_id"], ENV_ID);

    // Empty TALARIA_FLIGHT_DIR falls through to config.toml.
    let from_empty_env: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(home.path())
            .env("TALARIA_FLIGHT_DIR", "")
            .args(["ls", "--json"])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert_eq!(from_empty_env["flights"][0]["flight_id"], CONFIG_ID);

    // 3. [flight] dir in config.toml beats ~/.talaria/flights.
    let from_config: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(home.path())
            .args(["ls", "--json"])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert_eq!(from_config["flights"][0]["flight_id"], CONFIG_ID);

    // 4. Without flag, env, or config dir, falls back to ~/.talaria/flights.
    write_config(home.path(), "[flight]\n");
    let from_default: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(home.path())
            .args(["ls", "--json"])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert_eq!(from_default["flights"][0]["flight_id"], DEFAULT_ID);

    // An empty explicit --flight-dir is rejected instead of silently falling back.
    let empty_flag = flight_cmd_with_home(home.path())
        .args(["--flight-dir", "", "purge", "--all", "--dry-run"])
        .output()
        .unwrap();
    assert_eq!(empty_flag.status.code(), Some(2));

    // When none of the four sources is set, talaria flight fails cleanly.
    let no_source = Command::new(env!("CARGO_BIN_EXE_talaria"))
        .env_remove("HOME")
        .env_remove("TALARIA_FLIGHT_DIR")
        .args(["flight", "ls"])
        .output()
        .unwrap();
    assert!(!no_source.status.success());

    // --help documents the four-step precedence order.
    let help = String::from_utf8(success(
        flight_cmd_with_home(home.path())
            .arg("--help")
            .output()
            .unwrap(),
    ))
    .unwrap();
    for needle in [
        "--flight-dir",
        "TALARIA_FLIGHT_DIR",
        "[flight] dir",
        "~/.talaria/flights",
    ] {
        assert!(help.contains(needle), "help missing {needle}:\n{help}");
    }
}

#[test]
fn recorder_and_flight_ls_agree_on_configured_folder() {
    let home = TempDir::new().unwrap();
    let configured_dir = home.path().join("recorded-flights");
    let default_dir = home.path().join(".talaria/flights");
    write_config(home.path(), "[flight]\ndir = \"~/recorded-flights\"\n");

    let recorded = Command::new(env!("CARGO_BIN_EXE_talaria"))
        .env("HOME", home.path())
        .env_remove("TALARIA_FLIGHT_DIR")
        .args(["acp", "agents"])
        .output()
        .unwrap();
    assert!(
        recorded.status.success(),
        "{}",
        String::from_utf8_lossy(&recorded.stderr)
    );
    assert!(configured_dir.is_dir());
    assert!(!default_dir.exists());

    let listed: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(home.path())
            .args(["ls", "--json"])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["flights"][0]["command"], "acp");
    let flight_id = listed["flights"][0]["flight_id"].as_str().unwrap();
    assert!(
        configured_dir
            .join(flight_id)
            .join("manifest.json")
            .is_file()
    );

    // When TALARIA_FLIGHT_DIR overrides config.toml, recorder and ls still agree.
    let env_dir = TempDir::new().unwrap();
    let recorded_env = Command::new(env!("CARGO_BIN_EXE_talaria"))
        .env("HOME", home.path())
        .env("TALARIA_FLIGHT_DIR", env_dir.path())
        .args(["acp", "agents"])
        .output()
        .unwrap();
    assert!(
        recorded_env.status.success(),
        "{}",
        String::from_utf8_lossy(&recorded_env.stderr)
    );
    let listed_env: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(home.path())
            .env("TALARIA_FLIGHT_DIR", env_dir.path())
            .args(["ls", "--json"])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert_eq!(listed_env["total"], 1);
    assert_eq!(listed_env["flights"][0]["command"], "acp");
    let env_flight_id = listed_env["flights"][0]["flight_id"].as_str().unwrap();
    assert!(
        env_dir
            .path()
            .join(env_flight_id)
            .join("manifest.json")
            .is_file()
    );
    // The earlier configured store still has only its original recording.
    let listed_after: Value = serde_json::from_slice(&success(
        flight_cmd_with_home(home.path())
            .args(["ls", "--json"])
            .output()
            .unwrap(),
    ))
    .unwrap();
    assert_eq!(listed_after["total"], 1);
    assert_eq!(listed_after["flights"][0]["flight_id"], flight_id);
}

#[test]
fn resolve_flight_dir_table_covers_four_level_precedence() {
    let flag = Path::new("/flag/flights");
    let env = Path::new("/env/flights");
    let config = Path::new("/config/flights");
    let home = Path::new("/user/home");
    let empty = Path::new("");

    struct Case<'a> {
        name: &'a str,
        flag: Option<&'a Path>,
        env: Option<&'a Path>,
        config: Option<&'a Path>,
        home: Option<&'a Path>,
        expected: Option<PathBuf>,
    }

    let cases = [
        Case {
            name: "flag beats env, config, and home",
            flag: Some(flag),
            env: Some(env),
            config: Some(config),
            home: Some(home),
            expected: Some(flag.to_path_buf()),
        },
        Case {
            name: "env beats config and home",
            flag: None,
            env: Some(env),
            config: Some(config),
            home: Some(home),
            expected: Some(env.to_path_buf()),
        },
        Case {
            name: "config beats home default",
            flag: None,
            env: None,
            config: Some(config),
            home: Some(home),
            expected: Some(config.to_path_buf()),
        },
        Case {
            name: "home default is used when higher tiers are absent",
            flag: None,
            env: None,
            config: None,
            home: Some(home),
            expected: Some(home.join(".talaria/flights")),
        },
        Case {
            name: "none when every tier is absent",
            flag: None,
            env: None,
            config: None,
            home: None,
            expected: None,
        },
        Case {
            name: "empty flag falls through to env",
            flag: Some(empty),
            env: Some(env),
            config: Some(config),
            home: Some(home),
            expected: Some(env.to_path_buf()),
        },
        Case {
            name: "empty env falls through to config",
            flag: None,
            env: Some(empty),
            config: Some(config),
            home: Some(home),
            expected: Some(config.to_path_buf()),
        },
        Case {
            name: "empty config falls through to home default",
            flag: None,
            env: None,
            config: Some(empty),
            home: Some(home),
            expected: Some(home.join(".talaria/flights")),
        },
        Case {
            name: "all empty values resolve to none",
            flag: Some(empty),
            env: Some(empty),
            config: Some(empty),
            home: Some(empty),
            expected: None,
        },
    ];

    for case in &cases {
        assert_eq!(
            talaria_cli::flight::resolve_flight_dir(case.flag, case.env, case.config, case.home),
            case.expected,
            "case: {}",
            case.name
        );
    }

    let settings = talaria_app::config::FlightSettings {
        max_bytes: 9_876_543,
        max_age_days: 5,
        max_pinned_bytes: 19_876_543,
        ..talaria_app::config::FlightSettings::default()
    };
    let policy = talaria_cli::flight::ring_policy(&settings);
    assert_eq!(policy.max_bytes, 9_876_543);
    assert_eq!(policy.max_age_days, 5);
    assert_eq!(policy.max_pinned_bytes, 19_876_543);
}

// Write a recording made solely of client requests, replies and gateway notifications.
fn wire_flight(root: &Path, id: &str, frames: &[Value]) {
    let dir = root.join(id);
    fs::create_dir_all(&dir).unwrap();
    let manifest = json!({
        "schema_version": 1, "flight_id": id, "command": "talaria", "mode": "full",
        "started_at_ms": 1000, "ended_at_ms": 1000 + frames.len(), "terminal": {"cols": 80, "rows": 24},
        "app_name": "talaria", "app_version": "0.9.5", "exit_code": 0,
        "pinned": false, "pin_reasons": [], "dropped_events": 0, "event_count": frames.len(),
        "first_error_seq": null, "marks": []
    });
    fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    let mut file = File::create(dir.join("events.jsonl")).unwrap();
    for (index, frame) in frames.iter().enumerate() {
        let name = if frame.get("id").is_some() && frame.get("method").is_some() {
            "wire.ws.outbound"
        } else {
            "wire.ws.inbound"
        };
        let mut event = row(
            index as u64 + 1,
            name,
            None,
            json!({
                "role": "foreground", "conn_id": "fg-1", "frame": frame
            }),
        );
        event["severity"] = json!("info");
        writeln!(file, "{event}").unwrap();
    }
}

#[path = "../../talaria-app/tests/support/mock_gateway.rs"]
mod fork_gateway;
#[path = "support/mod.rs"]
mod fork_terminal;

mod fork_tests {
    use super::fork_gateway::{StandaloneGateway, recorded_resume_snapshot};
    use super::*;

    const SOURCE: &str = "local-session-1";
    const PRIVATE: &str = "transcript canary stays in the recording";
    const MODEL: &str = "fixture-alternate-model";

    fn snapshot(count: usize) -> Value {
        let mut snap = recorded_resume_snapshot();
        let messages = [
            json!({"row_id":101,"role":"user","content":PRIVATE}),
            json!({"row_id":202,"role":"assistant","content":"later reply"}),
        ];
        snap["session_id"] = json!(SOURCE);
        snap["stored_session_id"] = json!(SOURCE);
        snap["running"] = json!(false);
        snap["prompts"] = json!([]);
        snap["revision"] = json!(7);
        snap["execution_generation"] = json!(4);
        snap["messages"] = json!(messages[..count]);
        snap["display_messages"] = snap["messages"].clone();
        snap["message_count"] = json!(count);
        snap
    }

    fn write_events(dir: &Path, events: &[Value]) {
        let mut file = File::create(dir.join("events.jsonl")).unwrap();
        for event in events {
            writeln!(file, "{event}").unwrap();
        }
    }

    // A recorded resume reply identifies the durable row. The sequence number,
    // turn number and row id deliberately differ, and the live session has moved on.
    fn source_flight(store: &Path, mode: &str) -> PathBuf {
        let dir = seed(store, ID, false);
        let path = dir.join("manifest.json");
        let mut manifest: Value = serde_json::from_reader(File::open(&path).unwrap()).unwrap();
        manifest["mode"] = json!(mode);
        manifest["event_count"] = json!(9);
        manifest["marks"] = json!([5]);
        manifest["first_error_seq"] = Value::Null;
        fs::write(path, manifest.to_string()).unwrap();
        let wire = |seq: u64, outbound: bool, id: u64, count: usize| {
            let (name, kind, frame) = if outbound {
                (
                    "wire.ws.outbound",
                    "request",
                    json!({"jsonrpc":"2.0","id":id,"method":"session.resume","params":{"session_id":SOURCE}}),
                )
            } else {
                (
                    "wire.ws.inbound",
                    "reply",
                    json!({"jsonrpc":"2.0","id":id,"result":snapshot(count)}),
                )
            };
            let mut attrs = json!({"role":"foreground","generation":1,"method":"session.resume","frame_type":kind});
            if mode == "full" {
                attrs["frame"] = frame;
            }
            let mut event = row(seq, name, None, attrs);
            event["request_id"] = json!(id.to_string());
            event["severity"] = json!("info");
            event
        };
        let turn = |seq, name, id| row(seq, name, None, json!({"turn_id":id,"session_id":SOURCE}));
        write_events(
            &dir,
            &[
                turn(1, "turn.started", "1"),
                wire(2, true, 70, 1),
                wire(3, false, 70, 1),
                turn(4, "turn.settled", "1"),
                row(5, "user.mark", Some(4), json!({"note":"before-change"})),
                turn(6, "turn.started", "2"),
                wire(7, true, 71, 2),
                wire(8, false, 71, 2),
                turn(9, "turn.settled", "2"),
            ],
        );
        dir
    }

    fn gateway(home: &Path) -> StandaloneGateway {
        let gateway = StandaloneGateway::start(home);
        gateway.set_resume_snapshot(snapshot(2));
        gateway.set_live_session_ids([SOURCE]);
        gateway.set_mutation_state(SOURCE, 7, 4, "original", false, 2);
        // The mock models the branch and model handlers separately: handle_mutate("branch")
        // seeds child-1 in mutate_state at entry.revision + 1 (8, 4), which session.resume
        // returns when fork reads child-1's own fences before switching models.
        gateway.set_mutate_fences(8, 4);
        gateway
    }

    fn fork(home: &Path, args: &[&str]) -> Output {
        let mut cmd = fork_terminal::talaria(&["flight", "fork", ID], home);
        cmd.env("TALARIA_FLIGHT_DIR", home.join("store"))
            .args(args)
            .stdin(Stdio::null());
        fork_terminal::captured(cmd, std::time::Duration::from_secs(15))
    }

    fn refuses(out: Output, reasons: &[&str]) {
        let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
        assert!(!out.status.success() && out.status.code().is_some());
        assert!(
            !stderr.contains("unrecognized subcommand") && !stderr.contains("panicked"),
            "{stderr}"
        );
        assert!(
            !stderr.contains('\u{1b}') && reasons.iter().any(|reason| stderr.contains(reason)),
            "{stderr}"
        );
    }

    #[test]
    fn fork_branches_live_session_and_refuses_content_scrubbed_recordings() {
        for (selector, anchor, seq, through) in [
            ("--at-turn", "1", 3..=4, 101),
            ("--at-seq", "8", 8..=8, 202),
            ("--at-mark", "before-change", 5..=5, 101),
        ] {
            let home = TempDir::new().unwrap();
            let store = home.path().join("store");
            let dir = source_flight(&store, "full");
            let gateway = gateway(home.path());
            let doc: Value = serde_json::from_slice(&success(fork(
                home.path(),
                &[selector, anchor, "--model", MODEL, "--json"],
            )))
            .unwrap();
            let keys: BTreeSet<_> = doc
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            assert_eq!(
                keys,
                BTreeSet::from([
                    "forked_session_id",
                    "source_flight_id",
                    "fork_seq",
                    "attach_command"
                ])
            );
            assert_eq!(doc["forked_session_id"], "child-1");
            assert_eq!(doc["source_flight_id"], ID);
            assert!(seq.contains(&doc["fork_seq"].as_u64().unwrap()), "{doc}");
            let attach = doc["attach_command"].as_str().unwrap();
            assert!(
                attach.contains("talaria") && attach.contains("child-1"),
                "{attach}"
            );
            let requests = gateway.requests("session.mutate");
            let branches: Vec<_> = requests
                .iter()
                .filter(|request| request.params["operation"] == "branch")
                .collect();
            assert_eq!(branches.len(), 1);
            assert_eq!(branches[0].params["session_id"], SOURCE);
            assert_eq!(branches[0].params["payload"]["through_message_id"], through);
            assert!(gateway.requests("prompt.submit").is_empty());
            assert!(
                gateway
                    .seen()
                    .iter()
                    .all(|request| !request.raw.to_string().contains(PRIVATE))
            );
            let changes: Vec<_> = requests
                .iter()
                .filter(|request| request.params["operation"] == "model")
                .collect();
            assert_eq!(changes.len(), 1);
            assert_eq!(changes[0].params["session_id"], "child-1");
            assert_eq!(changes[0].params["payload"]["model"], MODEL);
            assert!(changes[0].index > branches[0].index);

            // Use the actual scrubber, then materialize its event stream in the
            // source recording. Its mode still says full but the frames are gone.
            let archive = home.path().join("scrubbed.json.gz");
            run(
                &store,
                &[
                    "bundle",
                    ID,
                    "--scrub-content",
                    "--output",
                    archive.to_str().unwrap(),
                ],
            );
            let scrubbed: Value =
                serde_json::from_reader(GzDecoder::new(File::open(archive).unwrap())).unwrap();
            write_events(&dir, scrubbed["events"].as_array().unwrap());
            refuses(
                fork(home.path(), &["--at-seq", "8"]),
                &["scrub", "transcript", "content", "payload"],
            );
            assert_eq!(gateway.requests("session.mutate").len(), requests.len());
            assert!(gateway.requests("session.create").is_empty());
        }
    }

    #[test]
    fn fork_refuses_metadata_open_on_pipe_and_unmapped_anchor_before_branching() {
        for (mode, args, reasons) in [
            (
                "metadata",
                vec!["--at-seq", "8"],
                vec!["metadata", "transcript", "content"],
            ),
            (
                "full",
                vec!["--open", "--at-seq", "8"],
                vec!["terminal", "tty"],
            ),
            (
                "full",
                vec!["--at-seq", "1"],
                vec!["anchor", "message", "mapping", "transcript"],
            ),
        ] {
            let home = TempDir::new().unwrap();
            source_flight(&home.path().join("store"), mode);
            let gateway = gateway(home.path());
            refuses(fork(home.path(), &args), &reasons);
            assert!(gateway.requests("session.mutate").is_empty());
            assert!(gateway.requests("session.create").is_empty());
        }
    }

    #[test]
    fn fork_open_enters_the_child_session_on_a_terminal() {
        use std::time::Duration;
        let home = TempDir::new().unwrap();
        let store = home.path().join("store");
        source_flight(&store, "full");
        let gateway = gateway(home.path());
        let limit = Duration::from_secs(10);
        let mut terminal = fork_terminal::Launch::new(home.path())
            .args(&["flight", "fork", ID, "--at-seq", "8", "--open"])
            .env("TALARIA_FLIGHT_DIR", store.to_str().unwrap())
            .answer_queries()
            .spawn();
        assert!(
            terminal.wait_for_text(PRIVATE, limit),
            "{}",
            terminal.screen_text()
        );
        assert!(
            gateway
                .attaches()
                .iter()
                .any(|attach| attach.session_id == "child-1")
        );
        terminal.type_keys("follow up on the child");
        assert!(terminal.wait_for_text("follow up on the child", limit));
        terminal.settle();
        terminal.type_keys("\r");
        let request = gateway
            .wait_request("prompt.submit", 0, limit)
            .expect("child submission");
        assert_eq!(request.params["session_id"], "child-1");
    }

    #[test]
    fn fork_refuses_missing_source_and_conflicting_selectors() {
        let home = TempDir::new().unwrap();
        source_flight(&home.path().join("store"), "full");
        let gateway = StandaloneGateway::start(home.path());
        gateway.set_live_session_ids(Vec::<String>::new());
        gateway.set_behavior(
            "session.resume",
            fork_gateway::Behavior::Refuse("not_found".into()),
        );
        refuses(
            fork(home.path(), &["--at-seq", "8"]),
            &["source", "session", "not found"],
        );
        let out = fork(home.path(), &["--at-turn", "1", "--at-seq", "2"]);
        assert_eq!(out.status.code(), Some(2));
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("--at-turn") && err.contains("--at-seq"),
            "{err}"
        );
        assert!(gateway.requests("session.create").is_empty());
        assert!(gateway.requests("prompt.submit").is_empty());
    }

    #[test]
    fn fork_binds_persisted_turn_rejects_stale_or_peek_rows_and_surfaces_child_on_model_refusal() {
        // 1. Valid Hermes PersistedTurn (complete=true, final_assistant_row_id) forks cleanly;
        //    incomplete turn 2 with interleaved peek traffic is refused instead of reusing turn 1.
        let home = TempDir::new().unwrap();
        let store = home.path().join("store");
        let dir = seed(&store, ID, false);
        let manifest_path = dir.join("manifest.json");
        let mut manifest: Value =
            serde_json::from_reader(File::open(&manifest_path).unwrap()).unwrap();
        manifest["mode"] = json!("full");
        manifest["event_count"] = json!(9);
        manifest["marks"] = json!([]);
        manifest["first_error_seq"] = Value::Null;
        fs::write(&manifest_path, manifest.to_string()).unwrap();

        let ev = |seq: u64, name: &str, attrs: Value| {
            let mut e = row(seq, name, None, attrs);
            e["severity"] = json!("info");
            e
        };
        write_events(
            &dir,
            &[
                ev(
                    1,
                    "turn.started",
                    json!({"turn_id": "1", "session_id": SOURCE}),
                ),
                ev(
                    2,
                    "wire.ws.outbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                        "jsonrpc": "2.0", "id": 8, "method": "prompt.submit",
                        "params": {"session_id": SOURCE, "submission_id": "sub-1", "text": "turn 1 question"}
                    }}),
                ),
                ev(
                    3,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete",
                            "session_id": SOURCE,
                            "payload": {
                                "text": "done turn 1",
                                "persisted_turn": {
                                    "complete": true,
                                    "submission_id": "sub-1",
                                    "final_assistant_row_id": 305,
                                    "row_ids": [304, 305],
                                    "user_row_id": 304
                                }
                            }
                        }
                    }}),
                ),
                ev(
                    4,
                    "turn.settled",
                    json!({"turn_id": "1", "session_id": SOURCE}),
                ),
                ev(
                    5,
                    "turn.started",
                    json!({"turn_id": "2", "session_id": SOURCE}),
                ),
                ev(
                    6,
                    "wire.ws.outbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                        "jsonrpc": "2.0", "id": 9, "method": "prompt.submit",
                        "params": {"session_id": SOURCE, "submission_id": "sub-2", "text": "turn 2 question"}
                    }}),
                ),
                // Peek connection on a different session must never supply a row for SOURCE.
                ev(
                    7,
                    "wire.ws.inbound",
                    json!({"role": "peek", "conn_id": "peek-1", "method": "session.resume", "frame": {
                        "jsonrpc": "2.0", "id": 10, "result": {
                            "session_id": "other-session-9",
                            "messages": [{"row_id": 999, "role": "assistant", "content": "other"}]
                        }
                    }}),
                ),
                // Incomplete persistence on turn 2 must refuse rather than fall back to row 305.
                ev(
                    8,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete",
                            "session_id": SOURCE,
                            "payload": {
                                "text": "partial turn 2",
                                "persisted_turn": {
                                    "complete": false,
                                    "submission_id": "sub-2",
                                    "final_assistant_row_id": 402,
                                    "row_ids": [401, 402],
                                    "user_row_id": 401
                                }
                            }
                        }
                    }}),
                ),
                ev(
                    9,
                    "turn.settled",
                    json!({"turn_id": "2", "session_id": SOURCE}),
                ),
            ],
        );

        let gw1 = gateway(home.path());
        refuses(
            fork(home.path(), &["--at-turn", "2"]),
            &["mapping", "anchor", "message"],
        );
        assert!(gw1.requests("session.mutate").is_empty());

        let doc: Value =
            serde_json::from_slice(&success(fork(home.path(), &["--at-turn", "1", "--json"])))
                .unwrap();
        assert_eq!(doc["forked_session_id"], "child-1");
        let branches = gw1.requests("session.mutate");
        assert_eq!(branches.len(), 1);
        assert_eq!(branches[0].params["payload"]["through_message_id"], 305);

        // 2. If --model is refused AFTER child creation, the error surfaces child-1 + attach hint.
        let home2 = TempDir::new().unwrap();
        source_flight(&home2.path().join("store"), "full");
        let gw2 = gateway(home2.path());
        gw2.queue_behavior("session.mutate", fork_gateway::Behavior::Normal);
        gw2.queue_behavior(
            "session.mutate",
            fork_gateway::Behavior::Refuse("model_not_available".into()),
        );
        let out = fork(home2.path(), &["--at-seq", "8", "--model", MODEL]);
        assert!(!out.status.success());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("child-1") && stderr.contains("talaria attach"),
            "post-branch model refusal dropped child session id: {stderr}"
        );
    }

    #[test]
    fn fork_reads_blob_backed_resume_frame_and_rejects_tampered_blob() {
        use flight_recorder::{Event, FlightConfig, FlightMode, FlightRedactor, FlightWriter};

        let home = TempDir::new().unwrap();
        let store = home.path().join("store");
        let writer = FlightWriter::open(
            &store,
            FlightConfig {
                mode: FlightMode::Full,
                ..FlightConfig::for_app("talaria", "0.9.5")
            },
        );
        let mut start = Event::new("turn.started");
        start.attrs = json!({"turn_id": "1", "session_id": SOURCE});
        writer
            .enqueue(FlightRedactor::event(start, writer.mode()))
            .unwrap();

        // Build a > 4,096-byte session.resume reply stored via FlightRedactor::json_blob.
        let mut large_snapshot = snapshot(2);
        large_snapshot["messages"][1]["content"] = json!("x".repeat(5_200));
        let large_frame = json!({"jsonrpc": "2.0", "id": 70, "result": large_snapshot});
        let mut inbound = Event::new("wire.ws.inbound");
        inbound.attrs =
            json!({"role": "foreground", "method": "session.resume", "frame_type": "reply"});
        let blob = FlightRedactor::json_blob(&large_frame);
        let blob_digest = blob.digest();
        writer
            .enqueue(FlightRedactor::event(inbound, writer.mode()).with_blob(blob))
            .unwrap();

        let mut settled = Event::new("turn.settled");
        settled.attrs = json!({"turn_id": "1", "session_id": SOURCE});
        writer
            .enqueue(FlightRedactor::event(settled, writer.mode()))
            .unwrap();
        writer.finish(0).unwrap();
        let flight_id = writer.id().unwrap().to_owned();

        let gateway = gateway(home.path());
        let mut cmd = fork_terminal::talaria(&["flight", "fork", &flight_id], home.path());
        cmd.env("TALARIA_FLIGHT_DIR", &store)
            .args(["--at-turn", "1", "--json"])
            .stdin(Stdio::null());
        let doc: Value = serde_json::from_slice(&success(fork_terminal::captured(
            cmd,
            std::time::Duration::from_secs(15),
        )))
        .unwrap();
        assert_eq!(doc["forked_session_id"], "child-1");
        let branches = gateway.requests("session.mutate");
        assert_eq!(branches.len(), 1);
        assert_eq!(branches[0].params["payload"]["through_message_id"], 202);

        // Tampering with the blob must trigger a checksum refusal before touching the gateway.
        let blob_path = store.join(&flight_id).join("blobs").join(&blob_digest);
        let mut corrupted = fs::read(&blob_path).unwrap();
        corrupted[0] ^= 0xff;
        fs::write(&blob_path, corrupted).unwrap();

        let mut cmd2 = fork_terminal::talaria(&["flight", "fork", &flight_id], home.path());
        cmd2.env("TALARIA_FLIGHT_DIR", &store)
            .args(["--at-turn", "1"])
            .stdin(Stdio::null());
        refuses(
            fork_terminal::captured(cmd2, std::time::Duration::from_secs(15)),
            &["checksum", "blob"],
        );
        assert_eq!(gateway.requests("session.mutate").len(), 1);
    }

    #[test]
    fn fork_refuses_explicit_background_anchor_instead_of_branching_foreground() {
        let home = TempDir::new().unwrap();
        let store = home.path().join("store");
        let dir = seed(&store, ID, false);
        let manifest_path = dir.join("manifest.json");
        let mut manifest: Value =
            serde_json::from_reader(File::open(&manifest_path).unwrap()).unwrap();
        manifest["mode"] = json!("full");
        manifest["event_count"] = json!(4);
        manifest["marks"] = json!([]);
        manifest["first_error_seq"] = Value::Null;
        fs::write(&manifest_path, manifest.to_string()).unwrap();

        let ev = |seq: u64, name: &str, attrs: Value| {
            let mut e = row(seq, name, None, attrs);
            e["severity"] = json!("info");
            e
        };
        write_events(
            &dir,
            &[
                ev(
                    1,
                    "turn.started",
                    json!({"turn_id": "1", "session_id": SOURCE}),
                ),
                ev(
                    2,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete",
                            "session_id": SOURCE,
                            "payload": {
                                "text": "done turn 1",
                                "persisted_turn": {
                                    "complete": true,
                                    "final_assistant_row_id": 305,
                                    "row_ids": [304, 305],
                                    "user_row_id": 304
                                }
                            }
                        }
                    }}),
                ),
                ev(
                    3,
                    "turn.settled",
                    json!({"turn_id": "1", "session_id": SOURCE}),
                ),
                // Explicit background peek sequence naming another session: fork must refuse
                // rather than silently branching foreground SOURCE at row 305.
                ev(
                    4,
                    "wire.ws.inbound",
                    json!({"role": "peek", "conn_id": "peek-1", "method": "session.resume", "frame": {
                        "jsonrpc": "2.0", "id": 10, "result": {
                            "session_id": "other-session-9",
                            "messages": [{"row_id": 999, "role": "assistant", "content": "other"}]
                        }
                    }}),
                ),
            ],
        );

        let gw = gateway(home.path());
        refuses(
            fork(home.path(), &["--at-seq", "4"]),
            &["background", "peek"],
        );
        assert!(gw.requests("session.mutate").is_empty());
    }

    #[test]
    fn fork_refuses_running_snapshot_and_mismatched_persisted_submission_id() {
        let home = TempDir::new().unwrap();
        let store = home.path().join("store");
        let dir = seed(&store, ID, false);
        let manifest_path = dir.join("manifest.json");
        let mut manifest: Value =
            serde_json::from_reader(File::open(&manifest_path).unwrap()).unwrap();
        manifest["mode"] = json!("full");
        manifest["event_count"] = json!(9);
        manifest["marks"] = json!([]);
        manifest["first_error_seq"] = Value::Null;
        fs::write(&manifest_path, manifest.to_string()).unwrap();

        let ev = |seq: u64, name: &str, attrs: Value| {
            let mut e = row(seq, name, None, attrs);
            e["severity"] = json!("info");
            e
        };
        let mut running_snap = snapshot(1);
        running_snap["running"] = json!(true);
        running_snap["messages"][0]["row_id"] = json!(305);

        write_events(
            &dir,
            &[
                ev(
                    1,
                    "turn.started",
                    json!({"turn_id": "1", "session_id": SOURCE}),
                ),
                ev(
                    2,
                    "wire.ws.outbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                        "jsonrpc": "2.0", "id": 1, "method": "prompt.submit",
                        "params": {"session_id": SOURCE, "submission_id": "sub-1", "text": "turn 1"}
                    }}),
                ),
                ev(
                    3,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete",
                            "session_id": SOURCE,
                            "payload": {
                                "text": "turn 1 reply",
                                "persisted_turn": {
                                    "complete": true,
                                    "submission_id": "sub-1",
                                    "final_assistant_row_id": 305,
                                    "row_ids": [304, 305],
                                    "user_row_id": 304
                                }
                            }
                        }
                    }}),
                ),
                ev(
                    4,
                    "turn.settled",
                    json!({"turn_id": "1", "session_id": SOURCE}),
                ),
                ev(
                    5,
                    "turn.started",
                    json!({"turn_id": "2", "session_id": SOURCE}),
                ),
                ev(
                    6,
                    "wire.ws.outbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                        "jsonrpc": "2.0", "id": 2, "method": "prompt.submit",
                        "params": {"session_id": SOURCE, "submission_id": "sub-2", "text": "turn 2"}
                    }}),
                ),
                // Mid-turn resume snapshot while turn 2 is still running carries only turn 1's row.
                ev(
                    7,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "method": "session.resume", "frame": {
                        "jsonrpc": "2.0", "id": 3, "result": running_snap
                    }}),
                ),
                // A completion carrying turn 1's submission_id must NOT be accepted for sub-2.
                ev(
                    8,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete",
                            "session_id": SOURCE,
                            "payload": {
                                "text": "stale completion",
                                "persisted_turn": {
                                    "complete": true,
                                    "submission_id": "sub-1",
                                    "final_assistant_row_id": 306,
                                    "row_ids": [306]
                                }
                            }
                        }
                    }}),
                ),
                // Matching completion for sub-2 proves persistence of row 410.
                ev(
                    9,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete",
                            "session_id": SOURCE,
                            "payload": {
                                "text": "turn 2 reply",
                                "persisted_turn": {
                                    "complete": true,
                                    "submission_id": "sub-2",
                                    "final_assistant_row_id": 410,
                                    "row_ids": [409, 410],
                                    "user_row_id": 409
                                }
                            }
                        }
                    }}),
                ),
            ],
        );

        let gw = gateway(home.path());
        refuses(
            fork(home.path(), &["--at-seq", "7"]),
            &["mapping", "anchor", "message"],
        );
        refuses(
            fork(home.path(), &["--at-seq", "8"]),
            &["mapping", "anchor", "message"],
        );
        assert!(gw.requests("session.mutate").is_empty());

        let doc: Value =
            serde_json::from_slice(&success(fork(home.path(), &["--at-seq", "9", "--json"])))
                .unwrap();
        assert_eq!(doc["forked_session_id"], "child-1");
        let branches = gw.requests("session.mutate");
        assert_eq!(branches.len(), 1);
        assert_eq!(branches[0].params["payload"]["through_message_id"], 410);
    }

    #[test]
    fn fork_model_switch_reads_child_fences_lower_than_parent_revision() {
        let home = TempDir::new().unwrap();
        source_flight(&home.path().join("store"), "full");

        // Parent is at revision 15 (post-branch receipt reports 16, gen 4), while the new child
        // starts at its own much lower initial fences (revision 1, execution_generation 0).
        let gw = StandaloneGateway::start(home.path());
        let mut parent_snap = snapshot(2);
        parent_snap["revision"] = json!(15);
        parent_snap["execution_generation"] = json!(4);
        let mut child_snap = snapshot(2);
        child_snap["session_id"] = json!("child-1");
        child_snap["stored_session_id"] = json!("child-1");
        child_snap["revision"] = json!(1);
        child_snap["execution_generation"] = json!(0);

        gw.set_resume_snapshot(parent_snap.clone());
        // Use push_method_result so child-1's session.resume returns its genuine lower
        // initial fences (1, 0) instead of mock_gateway's attach() copying parent+1 (16, 4).
        gw.push_method_result("session.resume", parent_snap);
        gw.push_method_result("session.resume", child_snap);
        gw.set_live_session_ids([SOURCE]);
        gw.set_mutation_state(SOURCE, 15, 4, "original", false, 2);
        gw.set_mutate_fences(1, 0);

        let doc: Value = serde_json::from_slice(&success(fork(
            home.path(),
            &["--at-seq", "8", "--model", MODEL, "--json"],
        )))
        .unwrap();
        assert_eq!(doc["forked_session_id"], "child-1");

        let resumes = gw.requests("session.resume");
        assert!(
            resumes
                .iter()
                .any(|req| req.params["session_id"] == "child-1"),
            "fork did not read child-1's own fences via session.resume: {resumes:?}"
        );
        let model_calls: Vec<_> = gw
            .requests("session.mutate")
            .into_iter()
            .filter(|req| req.params["operation"] == "model")
            .collect();
        assert_eq!(model_calls.len(), 1);
        assert_eq!(model_calls[0].params["session_id"], "child-1");
        assert_eq!(model_calls[0].params["expected_revision"], 1);
        assert_eq!(model_calls[0].params["expected_generation"], 0);
        assert_eq!(model_calls[0].params["payload"]["model"], MODEL);
    }

    #[test]
    fn fork_resolves_persisted_turn_from_batch_and_events_since_replay() {
        let home = TempDir::new().unwrap();
        let store = home.path().join("store");
        let dir = seed(&store, ID, false);
        let manifest_path = dir.join("manifest.json");
        let mut manifest: Value =
            serde_json::from_reader(File::open(&manifest_path).unwrap()).unwrap();
        manifest["mode"] = json!("full");
        manifest["event_count"] = json!(5);
        manifest["marks"] = json!([]);
        manifest["first_error_seq"] = Value::Null;
        fs::write(&manifest_path, manifest.to_string()).unwrap();

        let ev = |seq: u64, name: &str, attrs: Value| {
            let mut e = row(seq, name, None, attrs);
            e["severity"] = json!("info");
            e
        };
        write_events(
            &dir,
            &[
                ev(
                    1,
                    "turn.started",
                    json!({"turn_id": "1", "session_id": SOURCE}),
                ),
                // Outbound prompt.submit delivered inside a JSON-RPC batch array.
                ev(
                    2,
                    "wire.ws.outbound",
                    json!({"role": "foreground", "frame_type": "batch", "frame": [
                        {
                            "jsonrpc": "2.0", "id": 10, "method": "prompt.submit",
                            "params": {"session_id": SOURCE, "submission_id": "sub-replay", "text": "hello"}
                        }
                    ]}),
                ),
                ev(
                    3,
                    "wire.ws.outbound",
                    json!({"role": "foreground", "method": "session.events.since", "frame": {
                        "jsonrpc": "2.0", "id": 11, "method": "session.events.since",
                        "params": {"session_id": SOURCE, "last_sequence": 0, "replay_epoch": "ep-1"}
                    }}),
                ),
                // Completion arrived inside session.events.since reply after reconnect.
                ev(
                    4,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "method": "session.events.since", "frame": {
                        "jsonrpc": "2.0", "id": 11, "result": {
                            "events": [
                                {
                                    "type": "message.complete",
                                    "session_id": SOURCE,
                                    "seq": 2,
                                    "replay_epoch": "ep-1",
                                    "payload": {
                                        "text": "replayed answer",
                                        "status": "complete",
                                        "outcome": "completed",
                                        "persisted_turn": {
                                            "complete": true,
                                            "submission_id": "sub-replay",
                                            "final_assistant_row_id": 512,
                                            "row_ids": [511, 512],
                                            "user_row_id": 511
                                        }
                                    }
                                }
                            ],
                            "latest_seq": 2, "last_sequence": 2,
                            "epoch": "ep-1", "replay_epoch": "ep-1",
                            "truncated": false, "snapshot_required": false, "count": 1
                        }
                    }}),
                ),
                ev(
                    5,
                    "turn.settled",
                    json!({"turn_id": "1", "session_id": SOURCE}),
                ),
            ],
        );

        let gw = gateway(home.path());
        let doc: Value =
            serde_json::from_slice(&success(fork(home.path(), &["--at-turn", "1", "--json"])))
                .unwrap();
        assert_eq!(doc["forked_session_id"], "child-1");
        let branches = gw.requests("session.mutate");
        assert_eq!(branches.len(), 1);
        assert_eq!(branches[0].params["payload"]["through_message_id"], 512);
    }

    #[test]
    fn fork_refuses_foreground_anchor_first_seen_on_peek() {
        let home = TempDir::new().unwrap();
        let store = home.path().join("store");
        let dir = seed(&store, ID, false);
        let manifest_path = dir.join("manifest.json");
        let mut manifest: Value =
            serde_json::from_reader(File::open(&manifest_path).unwrap()).unwrap();
        manifest["mode"] = json!("full");
        manifest["event_count"] = json!(5);
        manifest["marks"] = json!([]);
        manifest["first_error_seq"] = Value::Null;
        fs::write(&manifest_path, manifest.to_string()).unwrap();

        let ev = |seq: u64, name: &str, attrs: Value| {
            let mut e = row(seq, name, None, attrs);
            e["severity"] = json!("info");
            e
        };
        let other_event = json!({
            "jsonrpc": "2.0",
            "method": "event",
            "params": {
                "type": "tool.complete",
                "session_id": "other-session-b",
                "replay_epoch": "ep-other",
                "seq": 20,
                "payload": {"name": "search_files", "is_error": false, "result": "ok"}
            }
        });
        write_events(
            &dir,
            &[
                ev(
                    1,
                    "wire.ws.outbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                        "jsonrpc": "2.0", "id": 1, "method": "prompt.submit",
                        "params": {"session_id": SOURCE, "submission_id": "sub-1", "text": "turn 1"}
                    }}),
                ),
                ev(
                    2,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete", "session_id": SOURCE,
                            "payload": {"persisted_turn": {"complete": true, "submission_id": "sub-1", "final_assistant_row_id": 101}}
                        }
                    }}),
                ),
                ev(
                    3,
                    "turn.settled",
                    json!({"turn_id": "1", "session_id": SOURCE}),
                ),
                // Peek connection observes other-session-b's (ep-other, 20) first.
                ev(
                    4,
                    "wire.ws.inbound",
                    json!({"role": "peek", "conn_id": "peek-1", "frame": other_event}),
                ),
                // Foreground later observes the same (other-session-b, ep-other, 20).
                // Fork must keep that anchor's session identity (other-session-b) and refuse
                // instead of falling back to SOURCE at row 101.
                ev(
                    5,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": other_event}),
                ),
            ],
        );

        let gw = gateway(home.path());
        refuses(
            fork(home.path(), &["--at-seq", "5"]),
            &["other-session-b", "mapping"],
        );
        assert!(gw.requests("session.mutate").is_empty());
    }

    #[test]
    fn fork_keeps_submission_binding_through_turn_start_marker() {
        let home = TempDir::new().unwrap();
        let store = home.path().join("store");
        let dir = seed(&store, ID, false);
        let manifest_path = dir.join("manifest.json");
        let mut manifest: Value =
            serde_json::from_reader(File::open(&manifest_path).unwrap()).unwrap();
        manifest["mode"] = json!("full");
        manifest["event_count"] = json!(7);
        manifest["marks"] = json!([]);
        manifest["first_error_seq"] = Value::Null;
        fs::write(&manifest_path, manifest.to_string()).unwrap();

        let ev = |seq: u64, name: &str, attrs: Value| {
            let mut e = row(seq, name, None, attrs);
            e["severity"] = json!("info");
            e
        };
        write_events(
            &dir,
            &[
                ev(
                    1,
                    "wire.ws.outbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                        "jsonrpc": "2.0", "id": 1, "method": "prompt.submit",
                        "params": {"session_id": SOURCE, "submission_id": "sub-1", "text": "turn 1"}
                    }}),
                ),
                ev(
                    2,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete", "session_id": SOURCE,
                            "payload": {"persisted_turn": {"complete": true, "submission_id": "sub-1", "final_assistant_row_id": 101}}
                        }
                    }}),
                ),
                // Turn 2 real arrival order: prompt.submit -> message.start -> derived turn.started.
                ev(
                    3,
                    "wire.ws.outbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                        "jsonrpc": "2.0", "id": 2, "method": "prompt.submit",
                        "params": {"session_id": SOURCE, "submission_id": "sub-2", "text": "turn 2"}
                    }}),
                ),
                ev(
                    4,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.start", "session_id": SOURCE, "payload": {}
                        }
                    }}),
                ),
                ev(
                    5,
                    "turn.started",
                    json!({"turn_id": "2", "session_id": SOURCE}),
                ),
                // Completion with wrong submission_id must be refused even after turn.started.
                ev(
                    6,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete", "session_id": SOURCE,
                            "payload": {"persisted_turn": {"complete": true, "submission_id": "sub-1", "final_assistant_row_id": 205}}
                        }
                    }}),
                ),
                // Matching completion for sub-2 closes the binding on row 410.
                ev(
                    7,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete", "session_id": SOURCE,
                            "payload": {"persisted_turn": {"complete": true, "submission_id": "sub-2", "final_assistant_row_id": 410}}
                        }
                    }}),
                ),
            ],
        );

        let gw = gateway(home.path());
        refuses(
            fork(home.path(), &["--at-seq", "6"]),
            &["mapping", "anchor", "message"],
        );
        assert!(gw.requests("session.mutate").is_empty());

        let doc: Value =
            serde_json::from_slice(&success(fork(home.path(), &["--at-seq", "7", "--json"])))
                .unwrap();
        assert_eq!(doc["forked_session_id"], "child-1");
        let branches = gw.requests("session.mutate");
        assert_eq!(branches.len(), 1);
        assert_eq!(branches[0].params["payload"]["through_message_id"], 410);
    }

    #[test]
    fn fork_refuses_completion_without_recorded_submission() {
        let home = TempDir::new().unwrap();
        let store = home.path().join("store");
        let dir = seed(&store, ID, false);
        let manifest_path = dir.join("manifest.json");
        let mut manifest: Value =
            serde_json::from_reader(File::open(&manifest_path).unwrap()).unwrap();
        manifest["mode"] = json!("full");
        manifest["event_count"] = json!(3);
        manifest["marks"] = json!([]);
        manifest["first_error_seq"] = Value::Null;
        fs::write(&manifest_path, manifest.to_string()).unwrap();

        let ev = |seq: u64, name: &str, attrs: Value| {
            let mut e = row(seq, name, None, attrs);
            e["severity"] = json!("info");
            e
        };
        write_events(
            &dir,
            &[
                ev(
                    1,
                    "turn.started",
                    json!({"turn_id": "1", "session_id": SOURCE}),
                ),
                ev(
                    2,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete", "session_id": SOURCE,
                            "payload": {"persisted_turn": {"complete": true, "submission_id": "sub-1", "final_assistant_row_id": 305}}
                        }
                    }}),
                ),
                ev(
                    3,
                    "turn.settled",
                    json!({"turn_id": "1", "session_id": SOURCE}),
                ),
            ],
        );

        let gw = gateway(home.path());
        refuses(
            fork(home.path(), &["--at-turn", "1"]),
            &["mapping", "anchor", "message"],
        );
        refuses(
            fork(home.path(), &["--at-seq", "2"]),
            &["mapping", "anchor", "message"],
        );
        assert!(gw.requests("session.mutate").is_empty());
    }

    #[test]
    fn fork_ignores_replayed_older_completion_after_binding() {
        let home = TempDir::new().unwrap();
        let store = home.path().join("store");
        let dir = seed(&store, ID, false);
        let manifest_path = dir.join("manifest.json");
        let mut manifest: Value =
            serde_json::from_reader(File::open(&manifest_path).unwrap()).unwrap();
        manifest["mode"] = json!("full");
        manifest["event_count"] = json!(5);
        manifest["marks"] = json!([]);
        manifest["first_error_seq"] = Value::Null;
        fs::write(&manifest_path, manifest.to_string()).unwrap();

        let ev = |seq: u64, name: &str, attrs: Value| {
            let mut e = row(seq, name, None, attrs);
            e["severity"] = json!("info");
            e
        };
        write_events(
            &dir,
            &[
                ev(
                    1,
                    "wire.ws.outbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                        "jsonrpc": "2.0", "id": 1, "method": "prompt.submit",
                        "params": {"session_id": SOURCE, "submission_id": "sub-1", "text": "turn 1"}
                    }}),
                ),
                ev(
                    2,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete", "session_id": SOURCE, "replay_epoch": "ep-1", "seq": 10,
                            "payload": {"persisted_turn": {"complete": true, "submission_id": "sub-1", "final_assistant_row_id": 305}}
                        }
                    }}),
                ),
                ev(
                    3,
                    "wire.ws.outbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                        "jsonrpc": "2.0", "id": 2, "method": "prompt.submit",
                        "params": {"session_id": SOURCE, "submission_id": "sub-2", "text": "turn 2"}
                    }}),
                ),
                ev(
                    4,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete", "session_id": SOURCE, "replay_epoch": "ep-1", "seq": 12,
                            "payload": {"persisted_turn": {"complete": true, "submission_id": "sub-2", "final_assistant_row_id": 410}}
                        }
                    }}),
                ),
                // Replayed older completion arrives after turn 2 is already bound (even on a new
                // replay_epoch so ReplayFilter admits it): must NOT overwrite or clear row 410.
                ev(
                    5,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete", "session_id": SOURCE, "replay_epoch": "ep-2", "seq": 1,
                            "payload": {"persisted_turn": {"complete": true, "submission_id": "sub-1", "final_assistant_row_id": 305}}
                        }
                    }}),
                ),
            ],
        );

        let gw = gateway(home.path());
        let doc: Value =
            serde_json::from_slice(&success(fork(home.path(), &["--at-seq", "5", "--json"])))
                .unwrap();
        assert_eq!(doc["forked_session_id"], "child-1");
        let branches = gw.requests("session.mutate");
        assert_eq!(branches.len(), 1);
        assert_eq!(branches[0].params["payload"]["through_message_id"], 410);
    }

    fn submit(id: u64) -> Value {
        json!({"jsonrpc":"2.0", "id":id, "method":"prompt.submit", "params":{
            "session_id":SOURCE, "submission_id":format!("sub-{id}"), "text":"question"
        }})
    }

    fn receipt(id: u64, session: &str, admission: &str) -> Value {
        json!({"jsonrpc":"2.0", "id":id, "result":{
            "ref":{"session_id":session, "profile_id":"fixture"}, "admission_id":admission,
            "status":"started", "sequence":id, "authority_epoch":1, "execution_generation":1
        }})
    }

    fn completion(admission: &str, row_id: u64) -> Value {
        json!({"jsonrpc":"2.0", "method":"event", "params":{
            "session_id":SOURCE, "type":"message.complete", "admission_id":admission,
            "payload":{"persisted_turn":{"complete":true, "final_assistant_row_id":row_id}}
        }})
    }

    // The rejected completion must leave the second submission available for its own answer.
    fn check_fork_admission(mut frames: Vec<Value>, rejected: Value) {
        let home = TempDir::new().unwrap();
        frames.push(rejected);
        let unproven = frames.len().to_string();
        frames.push(completion("A2", 202));
        wire_flight(&home.path().join("store"), ID, &frames);
        let gw = gateway(home.path());
        refuses(
            fork(home.path(), &["--at-seq", &unproven]),
            &["mapping", "anchor"],
        );
        assert!(gw.requests("session.mutate").is_empty());
        success(fork(home.path(), &["--json"]));
        let branches = gw.requests("session.mutate");
        assert_eq!(branches.len(), 1);
        assert_eq!(branches[0].params["payload"]["through_message_id"], 202);
    }

    #[test]
    fn fork_binding_ignores_cancel_reply_for_another_admission() {
        check_fork_admission(
            vec![
                submit(2),
                receipt(2, SOURCE, "A2"),
                json!({"jsonrpc":"2.0", "id":3, "method":"prompt.cancel",
                    "params":{"session_id":SOURCE,"admission_id":"A1"}}),
                receipt(3, SOURCE, "A1"),
            ],
            completion("A1", 101),
        );
    }

    #[test]
    fn fork_binding_ignores_delayed_earlier_submit_reply() {
        check_fork_admission(
            vec![
                submit(1),
                submit(2),
                receipt(2, SOURCE, "A2"),
                receipt(1, SOURCE, "A1"),
            ],
            completion("A1", 101),
        );
    }

    #[test]
    fn fork_binding_ignores_receipt_for_a_different_requests_session() {
        let mut other = submit(1);
        other["params"]["session_id"] = json!("other-session");
        check_fork_admission(
            vec![
                other,
                submit(2),
                receipt(2, SOURCE, "A2"),
                receipt(1, SOURCE, "A1"),
            ],
            completion("A1", 101),
        );
    }

    #[test]
    fn fork_binding_refuses_payload_only_admission() {
        let mut unproven = completion("A2", 101);
        unproven["params"]
            .as_object_mut()
            .unwrap()
            .remove("admission_id");
        unproven["params"]["payload"]["admission_id"] = json!("A2");
        check_fork_admission(vec![submit(2), receipt(2, SOURCE, "A2")], unproven);
    }

    #[test]
    fn fork_binding_requires_replay_anchor_to_name_its_own_session() {
        let home = TempDir::new().unwrap();
        let mut params = completion("A2", 101)["params"].take();
        params.as_object_mut().unwrap().remove("session_id");
        params["seq"] = json!(3);
        let mut replay = json!({"jsonrpc":"2.0","id":3,"result":{
            "replay_epoch":"epoch-1","events":[params],"truncated":false,"snapshot_required":false
        }});
        let mut frames = vec![
            submit(2),
            receipt(2, SOURCE, "A2"),
            json!({"jsonrpc":"2.0", "id":3, "method":"session.events.since",
                "params":{"session_id":SOURCE, "last_sequence":2, "replay_epoch":"epoch-1"}}),
            replay.clone(),
        ];
        let store = home.path().join("store");
        wire_flight(&store, ID, &frames);
        let gw = gateway(home.path());
        refuses(fork(home.path(), &["--at-seq", "4"]), &["wire", "session"]);
        assert!(gw.requests("session.mutate").is_empty());

        replay["result"]["session_id"] = json!(SOURCE);
        frames[3] = replay;
        wire_flight(&store, ID, &frames);
        success(fork(home.path(), &["--at-seq", "4"]));
        let branches = gw.requests("session.mutate");
        assert_eq!(branches.len(), 1);
        assert_eq!(branches[0].params["payload"]["through_message_id"], 101);
    }

    #[test]
    fn fork_refuses_wire_anchor_naming_no_session() {
        let home = TempDir::new().unwrap();
        let store = home.path().join("store");
        let dir = seed(&store, ID, false);
        let manifest_path = dir.join("manifest.json");
        let mut manifest: Value =
            serde_json::from_reader(File::open(&manifest_path).unwrap()).unwrap();
        manifest["mode"] = json!("full");
        manifest["event_count"] = json!(4);
        manifest["marks"] = json!([]);
        manifest["first_error_seq"] = Value::Null;
        fs::write(&manifest_path, manifest.to_string()).unwrap();

        let ev = |seq: u64, name: &str, attrs: Value| {
            let mut e = row(seq, name, None, attrs);
            e["severity"] = json!("info");
            e
        };
        write_events(
            &dir,
            &[
                ev(
                    1,
                    "wire.ws.outbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                        "jsonrpc": "2.0", "id": 1, "method": "prompt.submit",
                        "params": {"session_id": SOURCE, "submission_id": "sub-1", "text": "turn 1"}
                    }}),
                ),
                ev(
                    2,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "method": "event", "params": {
                            "type": "message.complete", "session_id": SOURCE,
                            "payload": {"persisted_turn": {"complete": true, "submission_id": "sub-1", "final_assistant_row_id": 305}}
                        }
                    }}),
                ),
                ev(
                    3,
                    "wire.ws.inbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                        "jsonrpc": "2.0", "id": 99, "result": {"ok": true}
                    }}),
                ),
                ev(
                    4,
                    "wire.ws.outbound",
                    json!({"role": "foreground", "conn_id": "fg-1", "method": "gateway.ping", "frame": {
                        "jsonrpc": "2.0", "id": 100, "method": "gateway.ping", "params": {}
                    }}),
                ),
            ],
        );

        let gw = gateway(home.path());
        refuses(fork(home.path(), &["--at-seq", "3"]), &["wire", "session"]);
        refuses(fork(home.path(), &["--at-seq", "4"]), &["wire", "session"]);
        assert!(gw.requests("session.mutate").is_empty());
    }

    #[test]
    fn fork_uses_no_raw_gateway_call() {
        for module in ["flight.rs", "flight_fork.rs"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("src")
                .join(module);
            let source = fs::read_to_string(&path).unwrap_or_else(|e| {
                panic!(
                    "could not inspect {} for typed gateway calls: {e}",
                    path.display()
                )
            });
            assert!(
                !source.contains(".call_raw("),
                "{module} bypasses the typed gateway API"
            );
        }
    }
}

mod eval_and_diff {
    use super::*;
    use flight_recorder::redact::{REDACTED, redact_text};

    const PROMPT: &str = "Look in the synthetic notebook";
    const ARGUMENT: &str = "synthetic-notebook.txt";
    const RESULT: &str = "A private notebook passage";
    const REPLY: &str = "The private notebook answer";

    fn notification(kind: &str, payload: Value) -> Value {
        json!({"jsonrpc":"2.0","method":"event","params":{
            "session_id":"fixture-session","type":kind,"payload":payload}})
    }

    // Write at the on-disk boundary, bypassing capture-time redaction on purpose.
    // The export must also protect recordings produced by older clients.
    fn recording(root: &Path, id: &str, changed: bool, content: [&str; 4]) -> PathBuf {
        let [prompt, argument, result, reply] = content;
        let dir = root.join(id);
        fs::create_dir_all(&dir).unwrap();
        let mut file = File::create(dir.join("events.jsonl")).unwrap();
        let mut seq = 0;
        let mut now = 1_000;
        for turn in 1..=2 {
            let second = turn == 2;
            let differs = second && changed;
            let tool = if differs { "search_files" } else { "read_file" };
            let tool_id = format!("call-{turn}");
            let turn_id = turn.to_string();
            let mut emit = |name: &str, attrs: Value, elapsed: u64, severity: &str| {
                seq += 1;
                now += elapsed;
                let mut event = row(seq, name, None, attrs);
                event["ts_ms"] = json!(now);
                event["severity"] = json!(severity);
                event["span_id"] = Value::Null;
                event["request_id"] = Value::Null;
                writeln!(file, "{event}").unwrap();
            };
            let turn_attrs = json!({"turn_id":turn_id,"session_id":"fixture-session"});
            emit("turn.started", turn_attrs.clone(), 0, "info");
            let submit = json!({"jsonrpc":"2.0","id":turn,"method":"prompt.submit","params":{
                "session_id":"fixture-session","submission_id":turn_id,
                "text":if second { prompt } else { "first turn question" }}});
            emit(
                "wire.ws.outbound",
                json!({"frame":submit,"method":"prompt.submit"}),
                1,
                "info",
            );
            let start = notification(
                "tool.start",
                json!({"name":tool,"tool_id":tool_id,
                "args":{"path":if second { argument } else { "first-turn.txt" }}}),
            );
            emit(
                "wire.ws.inbound",
                json!({"frame":start,"method":"event"}),
                1,
                "info",
            );
            let end = notification(
                "tool.complete",
                json!({"name":tool,"tool_id":tool_id,
                "is_error":differs,"result":if second { result } else { "first turn tool result" }}),
            );
            emit(
                "wire.ws.inbound",
                json!({"frame":end,"method":"event"}),
                if differs { 81 } else { 1 },
                "info",
            );
            let usage = notification(
                "session.usage",
                json!({
                    "model":if differs { "model-b" } else { "model-a" },
                    "provider":if differs { "provider-b" } else { "provider-a" },
                    "total_tokens":if differs { 174 } else { 100 },
                    "session_cost":{"estimated_cost_usd":if differs { 0.625 } else { 0.125 },"cost_status":"estimated"}
                }),
            );
            emit(
                "wire.ws.inbound",
                json!({"frame":usage,"method":"event"}),
                1,
                "info",
            );
            let complete = notification(
                "message.complete",
                json!({
                "text":if second { reply } else { "first turn answer" },
                "status":if differs { "error" } else { "complete" },
                "outcome":if differs { "failed" } else { "completed" }}),
            );
            emit(
                "wire.ws.inbound",
                json!({"frame":complete,"method":"event"}),
                1,
                "info",
            );
            if second {
                emit(
                    "app.notice",
                    json!({"level":if differs { "error" } else { "info" },"message":reply}),
                    1,
                    if differs { "error" } else { "info" },
                );
            } else {
                emit("user.mark", json!({"note":"checkpoint"}), 1, "info");
            }
            emit("turn.settled", turn_attrs, 1, "info");
        }
        fs::write(
            dir.join("manifest.json"),
            json!({
                "schema_version":1,"flight_id":id,"command":"talaria","mode":"full",
                "started_at_ms":1000,"ended_at_ms":now,"terminal":{"cols":80,"rows":24},
                "app_name":"talaria","app_version":"0.9.5","exit_code":if changed { 1 } else { 0 },
                "pinned":false,"pin_reasons":[],"dropped_events":0,"event_count":seq,
                "first_error_seq":if changed { Some(15) } else { None },"marks":[7]
            })
            .to_string(),
        )
        .unwrap();
        dir
    }

    fn export(root: &Path, id: &str, path: &Path, args: &[&str]) -> Vec<Value> {
        success(
            command(root)
                .args(["to-eval", id])
                .args(args)
                .arg("--output")
                .arg(path)
                .output()
                .unwrap(),
        );
        let lines = fs::read_to_string(path).unwrap();
        assert!(!lines.is_empty(), "empty evaluation dataset");
        lines
            .lines()
            .map(|line| {
                let case: Value = serde_json::from_str(line).expect("one JSON case per line");
                assert!(case["case_id"].as_str().is_some_and(|id| !id.is_empty()));
                assert_eq!(case["source_flight_id"], id);
                assert!(case["anchor_seq"].is_u64());
                for field in [
                    "conversation_prefix",
                    "observed_tool_trajectory",
                    "observed_outcome",
                    "rubric_hints",
                ] {
                    assert!(!case[field].is_null(), "missing {field} in {case}");
                }
                assert_redacted(&case);
                case
            })
            .collect()
    }

    fn assert_redacted(value: &Value) {
        match value {
            Value::String(text) => assert_eq!(text, &redact_text(text), "exported sensitive text"),
            Value::Array(items) => items.iter().for_each(assert_redacted),
            Value::Object(fields) => {
                for (key, value) in fields {
                    assert_eq!(key, &redact_text(key));
                    assert_redacted(value);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn to_eval_writes_redacted_jsonl_outside_store() {
        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();
        // Only the tool result carries this credential. A marker in the trajectory
        // cannot come from an argument or the prompt.
        let credential = format!("sk-{}", "synthetic01234".repeat(3));
        let result = format!("tool returned {credential}");
        assert_eq!(redact_text(&result), REDACTED);
        recording(root.path(), ID, true, [PROMPT, ARGUMENT, &result, REPLY]);
        let selected = export(
            root.path(),
            ID,
            &out.path().join("turn.jsonl"),
            &["--turn", "2"],
        );
        for case in &selected {
            assert!((9..=16).contains(&case["anchor_seq"].as_u64().unwrap()));
        }
        let text = json!(selected).to_string();
        assert!(text.contains(PROMPT) && text.contains(ARGUMENT));
        assert!(!text.contains(&credential));
        assert!(
            selected
                .iter()
                .any(|c| c["observed_tool_trajectory"].to_string().contains(REDACTED))
        );
        let repeated = export(
            root.path(),
            ID,
            &out.path().join("again.jsonl"),
            &["--turn", "2"],
        );
        assert_eq!(selected, repeated, "dataset changed on a second export");

        for (name, selector, anchor) in [
            ("mark", &["--at-mark", "checkpoint"][..], 7),
            ("error", &["--around-error"][..], 15),
        ] {
            let cases = export(root.path(), ID, &out.path().join(name), selector);
            assert!(
                cases.iter().any(|case| case["anchor_seq"] == anchor),
                "{name}: {cases:?}"
            );
            if name == "mark" {
                assert!(
                    !json!(cases).to_string().contains(PROMPT),
                    "later turn leaked into bookmark"
                );
            }
        }
        let scrubbed = export(
            root.path(),
            ID,
            &out.path().join("structural.jsonl"),
            &["--turn", "2", "--scrub-content"],
        );
        let structural = json!(scrubbed).to_string();
        for raw in [
            PROMPT,
            ARGUMENT,
            REPLY,
            "call-2",
            "provider-b",
            "first turn question",
            "first turn tool result",
            &credential,
        ] {
            assert!(!structural.contains(raw), "scrubbed export contains {raw}");
        }
    }

    #[test]
    fn to_eval_redacts_prompt_arguments_and_outcome() {
        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();
        let taint = |field| format!("Bearer synthetic-{field}-fixture");
        let sensitive = [taint("prompt"), taint("argument"), taint("reply")];
        for raw in &sensitive {
            assert_eq!(redact_text(raw), REDACTED);
        }
        recording(
            root.path(),
            ID,
            true,
            [&sensitive[0], &sensitive[1], RESULT, &sensitive[2]],
        );
        let cases = export(
            root.path(),
            ID,
            &out.path().join("cases.jsonl"),
            &["--turn", "2"],
        );
        for field in ["conversation_prefix", "observed_tool_trajectory"] {
            assert!(
                cases
                    .iter()
                    .any(|c| c[field].to_string().contains(REDACTED)),
                "missing redaction in {field}"
            );
        }
        assert!(
            cases
                .iter()
                .any(|c| c["observed_tool_trajectory"].to_string().contains(RESULT))
        );
        for raw in sensitive {
            assert!(!json!(cases).to_string().contains(&raw));
        }
    }

    #[test]
    fn metadata_flight_supports_structural_eval_and_diff() {
        use flight_recorder::{Event, FlightConfig, FlightMode, FlightRedactor, FlightWriter};
        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();
        let writer = FlightWriter::open(
            root.path(),
            FlightConfig {
                mode: FlightMode::Metadata,
                ..FlightConfig::for_app("talaria", "0.9.5")
            },
        );
        for name in ["turn.started", "app.notice", "turn.settled"] {
            let mut event = Event::new(name);
            event.attrs = json!({"turn_id":"1","message":PROMPT});
            writer
                .enqueue(FlightRedactor::event(event, writer.mode()))
                .unwrap();
        }
        writer.finish(0).unwrap();
        let id = writer.id().unwrap();
        let cases = export(
            root.path(),
            id,
            &out.path().join("metadata.jsonl"),
            &["--scrub-content"],
        );
        assert!(!json!(cases).to_string().contains(PROMPT));
        let report = json_run(root.path(), &["diff", id, id, "--json"]);
        assert_eq!(report.get("first_divergence"), Some(&Value::Null));
    }

    #[test]
    fn to_eval_refuses_in_store_paths_and_preserves_existing_output() {
        let home = TempDir::new().unwrap();
        let root = home.path().join("configured-store");
        let dir = recording(&root, ID, false, [PROMPT, ARGUMENT, RESULT, REPLY]);
        write_config(home.path(), &format!("[flight]\ndir = {:?}\n", root));
        let existing = home.path().join("cases.jsonl");
        fs::write(&existing, b"previous evaluation\n").unwrap();
        for (path, diagnostic) in [
            (root.join("cases.jsonl"), "outside the flight store"),
            (dir.join("cases.jsonl"), "outside the flight store"),
            (existing.clone(), "already exists"),
        ] {
            let out = flight_cmd_with_home(home.path())
                .args(["to-eval", ID, "--output"])
                .arg(&path)
                .output()
                .unwrap();
            assert!(!out.status.success());
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(err.contains(diagnostic), "{err}");
            if path != existing {
                assert!(!path.exists());
            }
        }
        assert_eq!(fs::read(existing).unwrap(), b"previous evaluation\n");
    }

    #[test]
    fn diff_identifies_first_divergence_and_cost_latency_deltas() {
        let root = TempDir::new().unwrap();
        recording(root.path(), ID, false, [PROMPT, ARGUMENT, RESULT, REPLY]);
        recording(root.path(), OTHER, true, [PROMPT, ARGUMENT, RESULT, REPLY]);
        let args = ["diff", ID, OTHER, "--json"];
        let report = json_run(root.path(), &args);
        assert!(report.is_object());
        assert_eq!(report, json_run(root.path(), &args));
        let first = &report["first_divergence"];
        assert_eq!(first["turn"], 2);
        assert_eq!(first["seq"], 11, "the first changed tool.start in turn 2");
        for tool in ["read_file", "search_files"] {
            assert!(
                first.to_string().contains(tool),
                "unidentified tool in {first}"
            );
        }
        let deltas = &report["deltas"];
        assert_eq!(deltas["turns"], 0);
        assert_eq!(deltas["duration_ms"], 80);
        assert_eq!(deltas["total_tokens"], 74);
        assert_eq!(deltas["cost_usd"], 0.5);
        let reverse = json_run(root.path(), &["diff", OTHER, ID, "--json"]);
        assert_eq!(reverse["deltas"]["duration_ms"], -80);
        assert_eq!(reverse["deltas"]["total_tokens"], -74);
        assert_eq!(reverse["deltas"]["cost_usd"], -0.5);
        let human = String::from_utf8(run(root.path(), &["diff", ID, OTHER])).unwrap();
        let machine = report.to_string();
        for output in [&human, &machine] {
            for label in [
                "read_file",
                "search_files",
                "model-a",
                "model-b",
                "provider-a",
                "provider-b",
                "error",
            ] {
                assert!(
                    output.to_lowercase().contains(label),
                    "missing {label} in {output}"
                );
            }
            for private in [
                PROMPT,
                ARGUMENT,
                RESULT,
                REPLY,
                "first turn question",
                "first-turn.txt",
                "first turn answer",
            ] {
                assert!(!output.contains(private), "diff disclosed {private}");
            }
        }
        for value in ["80", "74", "0.5"] {
            assert!(human.contains(value), "missing delta {value} in {human}");
        }
    }

    #[test]
    fn diff_locates_a_changed_tool_error_when_the_call_sequence_matches() {
        let root = TempDir::new().unwrap();
        recording(root.path(), ID, false, [PROMPT, ARGUMENT, RESULT, REPLY]);
        let dir = recording(root.path(), OTHER, false, [PROMPT, ARGUMENT, RESULT, REPLY]);
        let path = dir.join("events.jsonl");
        let mut events: Vec<Value> = fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let result = &mut events[11];
        assert_eq!(result["seq"], 12);
        let params = &mut result["attrs"]["frame"]["params"];
        assert_eq!(params["type"], "tool.complete");
        params["payload"]["is_error"] = json!(true);
        let mut stream = File::create(path).unwrap();
        for event in events {
            writeln!(stream, "{event}").unwrap();
        }
        let report = json_run(root.path(), &["diff", ID, OTHER, "--json"]);
        let first = &report["first_divergence"];
        assert_eq!(first["turn"], 2);
        assert_eq!(first["seq"], 12);
        assert!(
            first.to_string().to_lowercase().contains("error"),
            "{first}"
        );
    }

    #[test]
    fn diff_ignores_changes_to_private_text_when_structure_matches() {
        let root = TempDir::new().unwrap();
        recording(root.path(), ID, false, [PROMPT, ARGUMENT, RESULT, REPLY]);
        recording(
            root.path(),
            OTHER,
            false,
            ["new question", "other.txt", "other passage", "new answer"],
        );
        let report = json_run(root.path(), &["diff", ID, OTHER, "--json"]);
        assert_eq!(report.get("first_divergence"), Some(&Value::Null));
        assert_eq!(report["deltas"]["duration_ms"], 0);
        assert_eq!(report["deltas"]["total_tokens"], 0);
        assert_eq!(report["deltas"]["cost_usd"].as_f64(), Some(0.0));
    }

    #[test]
    fn to_eval_preserves_key_aware_redaction_and_scopes_to_selected_session() {
        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();
        let dir = root.path().join(ID);
        fs::create_dir_all(&dir).unwrap();
        let mut file = File::create(dir.join("events.jsonl")).unwrap();
        let mut seq = 0u64;
        let mut emit = |name: &str, attrs: Value| {
            seq += 1;
            let mut event = row(seq, name, None, attrs);
            event["ts_ms"] = json!(1_000 + seq);
            event["severity"] = json!("info");
            writeln!(file, "{event}").unwrap();
        };

        // Session A turn (must NOT leak into Session B's eval export).
        emit(
            "turn.started",
            json!({"turn_id": "a-1", "session_id": "sess-a"}),
        );
        emit(
            "wire.ws.outbound",
            json!({"role": "foreground", "conn_id": "conn-a", "method": "prompt.submit", "frame": {
                "jsonrpc": "2.0", "id": 1, "method": "prompt.submit",
                "params": {"session_id": "sess-a", "text": "session A private prompt"}
            }}),
        );
        emit(
            "wire.ws.inbound",
            json!({"role": "foreground", "conn_id": "conn-a", "method": "event", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-a", "type": "message.complete",
                    "payload": {"text": "session A private reply", "status": "complete", "outcome": "completed"}
                }
            }}),
        );
        emit(
            "turn.settled",
            json!({"turn_id": "a-1", "session_id": "sess-a"}),
        );

        // Session B turn 1 (earlier context for Session B — MUST be retained in prefix).
        emit(
            "turn.started",
            json!({"turn_id": "b-1", "session_id": "sess-b"}),
        );
        emit(
            "wire.ws.outbound",
            json!({"role": "foreground", "conn_id": "conn-b", "method": "prompt.submit", "frame": {
                "jsonrpc": "2.0", "id": 2, "method": "prompt.submit",
                "params": {"session_id": "sess-b", "text": "session B earlier prompt"}
            }}),
        );
        emit(
            "wire.ws.inbound",
            json!({"role": "foreground", "conn_id": "conn-b", "method": "event", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-b", "type": "message.complete",
                    "payload": {"text": "session B earlier reply", "status": "complete", "outcome": "completed"}
                }
            }}),
        );
        emit(
            "turn.settled",
            json!({"turn_id": "b-1", "session_id": "sess-b"}),
        );

        // Session B turn 2 with interleaved peek traffic and opaque credential fields.
        emit(
            "turn.started",
            json!({"turn_id": "b-2", "session_id": "sess-b"}),
        );
        emit(
            "wire.ws.outbound",
            json!({"role": "foreground", "conn_id": "conn-b", "method": "prompt.submit", "frame": {
                "jsonrpc": "2.0", "id": 3, "method": "prompt.submit",
                "params": {"session_id": "sess-b", "text": "session B target prompt"}
            }}),
        );
        // Interleaved peek tool result for Session A during Session B's turn.
        emit(
            "wire.ws.inbound",
            json!({"role": "peek", "conn_id": "conn-peek", "method": "event", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-a", "type": "tool.complete",
                    "payload": {"name": "peek_tool", "tool_id": "peek-1", "is_error": false, "result": "peek secret output"}
                }
            }}),
        );
        emit(
            "wire.ws.inbound",
            json!({"role": "foreground", "conn_id": "conn-b", "method": "event", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-b", "type": "tool.start",
                    "payload": {
                        "name": "http_fetch", "tool_id": "call-b2",
                        "args": {
                            "path": "public-doc.md",
                            "api_key": "opaque-api-key-val",
                            "password": "opaque-password-val",
                            "system_prompt": "hidden system instructions"
                        }
                    }
                }
            }}),
        );
        emit(
            "wire.ws.inbound",
            json!({"role": "foreground", "conn_id": "conn-b", "method": "event", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-b", "type": "tool.complete",
                    "payload": {
                        "name": "http_fetch", "tool_id": "call-b2", "is_error": false,
                        "result": {"access_token": "opaque-access-token", "status": "ok"}
                    }
                }
            }}),
        );
        emit(
            "wire.ws.inbound",
            json!({"role": "foreground", "conn_id": "conn-b", "method": "event", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-b", "type": "message.complete",
                    "payload": {"text": "session B target reply", "status": "complete", "outcome": "completed"}
                }
            }}),
        );
        emit(
            "turn.settled",
            json!({"turn_id": "b-2", "session_id": "sess-b"}),
        );

        fs::write(
            dir.join("manifest.json"),
            json!({
                "schema_version": 1, "flight_id": ID, "command": "talaria", "mode": "full",
                "started_at_ms": 1000, "ended_at_ms": 1000 + seq, "terminal": {"cols": 80, "rows": 24},
                "app_name": "talaria", "app_version": "0.9.5", "exit_code": 0,
                "pinned": false, "pin_reasons": [], "dropped_events": 0, "event_count": seq,
                "first_error_seq": null, "marks": []
            })
            .to_string(),
        )
        .unwrap();

        let cases = export(
            root.path(),
            ID,
            &out.path().join("scoped.jsonl"),
            &["--turn", "b-2"],
        );
        assert_eq!(cases.len(), 1);
        let serialized = cases[0].to_string();
        assert!(serialized.contains("session B earlier prompt"));
        assert!(serialized.contains("session B earlier reply"));
        assert!(serialized.contains("session B target prompt"));
        assert!(serialized.contains("public-doc.md"));
        for forbidden in [
            "session A private prompt",
            "session A private reply",
            "peek_tool",
            "peek secret output",
            "opaque-api-key-val",
            "opaque-password-val",
            "hidden system instructions",
            "opaque-access-token",
        ] {
            assert!(
                !serialized.contains(forbidden),
                "leaked {forbidden} into scoped eval: {serialized}"
            );
        }
        let step = &cases[0]["observed_tool_trajectory"][0];
        assert_eq!(step["args"]["api_key"], REDACTED);
        assert_eq!(step["args"]["password"], REDACTED);
        assert_eq!(step["args"]["system_prompt"], REDACTED);
        assert_eq!(step["result"]["access_token"], REDACTED);
    }

    #[test]
    fn diff_redacts_divergence_reasons_sanitizes_terminal_and_renders_include_content() {
        let root = TempDir::new().unwrap();
        let secret = "Bearer synthetic-diff-tool-secret";
        recording(root.path(), ID, false, [PROMPT, ARGUMENT, RESULT, REPLY]);
        let dir_b = recording(root.path(), OTHER, true, [PROMPT, ARGUMENT, RESULT, REPLY]);

        // Inject a secret + ANSI escape in tool name and an opaque credential key in tool args.
        let events_path = dir_b.join("events.jsonl");
        let mut events: Vec<Value> = fs::read_to_string(&events_path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        events[10]["attrs"]["frame"]["params"]["payload"]["name"] =
            json!(format!("\u{1b}[31m{secret}\u{1b}[0m"));
        events[10]["attrs"]["frame"]["params"]["payload"]["args"] =
            json!({"path": "diverged.txt", "api_key": "opaque-diff-api-key"});
        let mut stream = File::create(&events_path).unwrap();
        for event in events {
            writeln!(stream, "{event}").unwrap();
        }

        let default_json = json_run(root.path(), &["diff", ID, OTHER, "--json"]);
        let default_md = String::from_utf8(run(root.path(), &["diff", ID, OTHER])).unwrap();
        for output in [default_json.to_string(), default_md.clone()] {
            assert!(!output.contains(secret), "secret leaked: {output}");
            assert!(
                !output.contains("opaque-diff-api-key"),
                "key leaked: {output}"
            );
            assert!(
                !output.contains("diverged.txt"),
                "content leaked by default: {output}"
            );
        }
        assert!(
            !default_md.contains('\u{1b}'),
            "ANSI leaked into markdown: {default_md}"
        );
        assert!(
            default_json["first_divergence"]["reason"]
                .as_str()
                .is_some_and(|r| r.contains(REDACTED)),
            "divergence reason not redacted: {default_json}"
        );

        let content_md =
            String::from_utf8(run(root.path(), &["diff", ID, OTHER, "--include-content"])).unwrap();
        assert!(content_md.contains("Content A:"), "{content_md}");
        assert!(content_md.contains("Content B:"), "{content_md}");
        assert!(content_md.contains("diverged.txt"), "{content_md}");
        assert!(!content_md.contains("opaque-diff-api-key"), "{content_md}");
        assert!(!content_md.contains(secret), "{content_md}");
        assert!(!content_md.contains('\u{1b}'), "{content_md}");
    }

    #[test]
    fn blob_backed_frames_work_across_eval_and_diff_and_reject_tampered_checksum() {
        use flight_recorder::{Event, FlightConfig, FlightMode, FlightRedactor, FlightWriter};

        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();
        let make_blob_flight = |is_error: bool, result_body: String| -> (String, String) {
            let writer = FlightWriter::open(
                root.path(),
                FlightConfig {
                    mode: FlightMode::Full,
                    ..FlightConfig::for_app("talaria", "0.9.5")
                },
            );
            let mut start = Event::new("turn.started");
            start.attrs = json!({"turn_id": "1", "session_id": "blob-sess"});
            writer
                .enqueue(FlightRedactor::event(start, writer.mode()))
                .unwrap();

            let large_complete = json!({
                "jsonrpc": "2.0",
                "method": "event",
                "params": {
                    "session_id": "blob-sess",
                    "type": "tool.complete",
                    "payload": {
                        "name": "read_large",
                        "tool_id": "blob-call-1",
                        "is_error": is_error,
                        "result": {
                            "body": result_body,
                            "api_key": "opaque-blob-secret"
                        }
                    }
                }
            });
            let mut inbound = Event::new("wire.ws.inbound");
            inbound.attrs = json!({"role": "foreground", "method": "event"});
            let blob = FlightRedactor::json_blob(&large_complete);
            let digest = blob.digest();
            writer
                .enqueue(FlightRedactor::event(inbound, writer.mode()).with_blob(blob))
                .unwrap();

            let mut settled = Event::new("turn.settled");
            settled.attrs = json!({"turn_id": "1", "session_id": "blob-sess"});
            writer
                .enqueue(FlightRedactor::event(settled, writer.mode()))
                .unwrap();
            writer.finish(0).unwrap();
            (writer.id().unwrap().to_owned(), digest)
        };

        let large_text_a = format!("LARGE_BLOB_MARKER_A {}", "a".repeat(5_000));
        let large_text_b = format!("LARGE_BLOB_MARKER_B {}", "b".repeat(5_000));
        let (id_a, digest_a) = make_blob_flight(false, large_text_a);
        let (id_b, _) = make_blob_flight(true, large_text_b);

        let cases = export(
            root.path(),
            &id_a,
            &out.path().join("blob.jsonl"),
            &["--turn", "1"],
        );
        let exported = cases[0].to_string();
        assert!(exported.contains("LARGE_BLOB_MARKER_A"), "{exported}");
        assert!(!exported.contains("opaque-blob-secret"), "{exported}");

        let diff = json_run(root.path(), &["diff", &id_a, &id_b, "--json"]);
        assert_eq!(diff["first_divergence"]["kind"], "tool.complete");
        assert_eq!(diff["first_divergence"]["b"]["is_error"], true);

        // Corrupt the blob file and verify both to-eval and diff fail on checksum mismatch.
        let blob_path = root.path().join(&id_a).join("blobs").join(&digest_a);
        let mut bytes = fs::read(&blob_path).unwrap();
        bytes[0] ^= 0xff;
        fs::write(&blob_path, bytes).unwrap();

        let eval_bad = command(root.path())
            .args(["to-eval", &id_a, "--output"])
            .arg(out.path().join("bad-blob.jsonl"))
            .output()
            .unwrap();
        assert!(!eval_bad.status.success());
        assert!(
            String::from_utf8_lossy(&eval_bad.stderr)
                .to_lowercase()
                .contains("checksum")
        );

        let diff_bad = command(root.path())
            .args(["diff", &id_a, &id_b, "--json"])
            .output()
            .unwrap();
        assert!(!diff_bad.status.success());
        assert!(
            String::from_utf8_lossy(&diff_bad.stderr)
                .to_lowercase()
                .contains("checksum")
        );
    }

    #[test]
    fn authoritative_completion_usage_and_unavailable_vs_measured_zero_in_diff_and_eval() {
        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();
        let id_c = "00000000000000000000000000000003";

        let write_usage_flight = |id: &str, mode: &str| {
            let dir = root.path().join(id);
            fs::create_dir_all(&dir).unwrap();
            let mut file = File::create(dir.join("events.jsonl")).unwrap();
            let mut seq = 0u64;
            let mut emit = |name: &str, attrs: Value| {
                seq += 1;
                let mut e = row(seq, name, None, attrs);
                e["ts_ms"] = json!(1_000 + seq);
                e["severity"] = json!("info");
                writeln!(file, "{e}").unwrap();
            };
            emit(
                "turn.started",
                json!({"turn_id": "1", "session_id": "fixture-session"}),
            );
            match mode {
                "authoritative" => {
                    // Earlier estimate overridden by authoritative message.complete.usage.
                    emit(
                        "wire.ws.inbound",
                        json!({"frame": notification("session.usage", json!({
                            "total_tokens": 100,
                            "cost_usd": 0.05
                        }))}),
                    );
                    emit(
                        "wire.ws.inbound",
                        json!({"frame": notification("message.complete", json!({
                            "text": "done",
                            "status": "complete",
                            "outcome": "completed",
                            "usage": {
                                "total": 420,
                                "input": 300,
                                "output": 120,
                                "cost_usd": 0.25,
                                "model": "claude-sonnet"
                            }
                        }))}),
                    );
                }
                "zero" => {
                    emit(
                        "wire.ws.inbound",
                        json!({"frame": notification("message.complete", json!({
                            "text": "cached",
                            "status": "complete",
                            "outcome": "completed",
                            "usage": {
                                "total": 0,
                                "cost_usd": 0.0,
                                "model": "claude-sonnet"
                            }
                        }))}),
                    );
                }
                _ => {
                    emit(
                        "wire.ws.inbound",
                        json!({"frame": notification("message.complete", json!({
                            "text": "no usage",
                            "status": "complete",
                            "outcome": "completed"
                        }))}),
                    );
                }
            }
            emit(
                "turn.settled",
                json!({"turn_id": "1", "session_id": "fixture-session"}),
            );
            fs::write(
                dir.join("manifest.json"),
                json!({
                    "schema_version": 1, "flight_id": id, "command": "talaria", "mode": "full",
                    "started_at_ms": 1000, "ended_at_ms": 1000 + seq, "terminal": {"cols": 80, "rows": 24},
                    "app_name": "talaria", "app_version": "0.9.5", "exit_code": 0,
                    "pinned": false, "pin_reasons": [], "dropped_events": 0, "event_count": seq,
                    "first_error_seq": null, "marks": []
                })
                .to_string(),
            )
            .unwrap();
        };

        write_usage_flight(ID, "authoritative");
        write_usage_flight(OTHER, "zero");
        write_usage_flight(id_c, "unavailable");

        let cases = export(
            root.path(),
            ID,
            &out.path().join("auth.jsonl"),
            &["--turn", "1"],
        );
        assert_eq!(cases[0]["observed_outcome"]["total_tokens"], 420);
        assert_eq!(cases[0]["observed_outcome"]["cost_usd"], 0.25);
        assert_eq!(cases[0]["observed_outcome"]["model"], "claude-sonnet");

        let diff_a_b = json_run(root.path(), &["diff", ID, OTHER, "--json"]);
        assert_eq!(diff_a_b["flight_a"]["total_tokens"], 420);
        assert_eq!(diff_a_b["flight_b"]["total_tokens"], 0);
        assert_eq!(diff_a_b["deltas"]["total_tokens"], -420);
        assert_eq!(diff_a_b["deltas"]["cost_usd"], -0.25);

        let diff_b_b = json_run(root.path(), &["diff", OTHER, OTHER, "--json"]);
        assert_eq!(diff_b_b["deltas"]["total_tokens"], 0);
        assert_eq!(diff_b_b["deltas"]["cost_usd"].as_f64(), Some(0.0));

        let diff_a_c = json_run(root.path(), &["diff", ID, id_c, "--json"]);
        assert!(diff_a_c["flight_b"]["total_tokens"].is_null());
        assert!(diff_a_c["flight_b"]["cost_usd"].is_null());
        assert!(diff_a_c["deltas"]["total_tokens"].is_null());
        assert!(diff_a_c["deltas"]["cost_usd"].is_null());
    }

    #[test]
    fn scrubbed_event_streams_support_diff_and_to_eval_and_partial_slices_report_partial() {
        use flate2::read::GzDecoder;

        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();
        let dir_a = recording(root.path(), ID, false, [PROMPT, ARGUMENT, RESULT, REPLY]);
        let dir_b = recording(root.path(), OTHER, true, [PROMPT, ARGUMENT, RESULT, REPLY]);

        // Partial slice without message.complete or turn.settled must report partial/incomplete.
        let partial = export(
            root.path(),
            ID,
            &out.path().join("partial.jsonl"),
            &["--from-seq", "1", "--to-seq", "3"],
        );
        assert_eq!(partial.len(), 1);
        assert_eq!(partial[0]["observed_outcome"]["status"], "partial");
        assert_eq!(partial[0]["observed_outcome"]["outcome"], "incomplete");
        assert!(
            partial[0]["rubric_hints"]
                .as_array()
                .is_some_and(|hints| hints.iter().any(|h| h == "partial_slice")),
            "{partial:?}"
        );

        // Materialize real bundle --scrub-content event streams (omitting notices and blob_refs).
        for (id, dir) in [(ID, &dir_a), (OTHER, &dir_b)] {
            let archive = out.path().join(format!("{id}-scrubbed.json.gz"));
            run(
                root.path(),
                &[
                    "bundle",
                    id,
                    "--scrub-content",
                    "--output",
                    archive.to_str().unwrap(),
                ],
            );
            let scrubbed: Value =
                serde_json::from_reader(GzDecoder::new(File::open(&archive).unwrap())).unwrap();
            let mut file = File::create(dir.join("events.jsonl")).unwrap();
            for event in scrubbed["events"].as_array().unwrap() {
                writeln!(file, "{event}").unwrap();
            }
        }

        let diff = json_run(root.path(), &["diff", ID, OTHER, "--json"]);
        assert!(diff["first_divergence"].is_object());
        assert_eq!(diff["deltas"]["errors"], 1);
        assert!(!diff.to_string().contains(PROMPT));
        assert!(!diff.to_string().contains(REPLY));

        let eval_cases = export(
            root.path(),
            ID,
            &out.path().join("from-scrubbed.jsonl"),
            &[],
        );
        assert_eq!(eval_cases.len(), 2);
        let text = json!(eval_cases).to_string();
        assert!(!text.contains(PROMPT));
        assert!(!text.contains(REPLY));
        assert_eq!(eval_cases[0]["observed_outcome"]["scrubbed"], true);
    }

    #[test]
    fn to_eval_pins_peek_anchor_session_and_refuses_ambiguous_multi_session_range() {
        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();
        let dir = root.path().join(ID);
        fs::create_dir_all(&dir).unwrap();
        let mut file = File::create(dir.join("events.jsonl")).unwrap();
        let mut seq = 0u64;
        let mut emit = |name: &str, attrs: Value| {
            seq += 1;
            let mut event = row(seq, name, None, attrs);
            event["ts_ms"] = json!(1_000 + seq);
            event["severity"] = json!("info");
            writeln!(file, "{event}").unwrap();
        };

        // Session A turn 1 (seq 1..4).
        emit(
            "turn.started",
            json!({"turn_id": "a-1", "session_id": "sess-a"}),
        );
        emit(
            "wire.ws.outbound",
            json!({"role": "foreground", "conn_id": "conn-a", "method": "prompt.submit", "frame": {
                "jsonrpc": "2.0", "id": 1, "method": "prompt.submit",
                "params": {"session_id": "sess-a", "text": "session A earlier prompt"}
            }}),
        );
        emit(
            "wire.ws.inbound",
            json!({"role": "foreground", "conn_id": "conn-a", "method": "event", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-a", "type": "message.complete",
                    "payload": {"text": "session A earlier reply", "status": "complete", "outcome": "completed"}
                }
            }}),
        );
        emit(
            "turn.settled",
            json!({"turn_id": "a-1", "session_id": "sess-a"}),
        );

        // Session B turn 1 (seq 5..6) interleaved with a peek tool result for Session A at seq 7.
        emit(
            "turn.started",
            json!({"turn_id": "b-1", "session_id": "sess-b"}),
        );
        emit(
            "wire.ws.outbound",
            json!({"role": "foreground", "conn_id": "conn-b", "method": "prompt.submit", "frame": {
                "jsonrpc": "2.0", "id": 2, "method": "prompt.submit",
                "params": {"session_id": "sess-b", "text": "session B unrelated prompt"}
            }}),
        );
        // Seq 7: peek event naming sess-a.
        emit(
            "wire.ws.inbound",
            json!({"role": "peek", "conn_id": "conn-peek", "method": "event", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-a", "type": "tool.complete",
                    "payload": {"name": "peek_tool", "tool_id": "peek-1", "is_error": false, "result": "peek target output"}
                }
            }}),
        );
        // Seq 8: untagged notice after two sessions.
        emit(
            "app.notice",
            json!({"level": "info", "message": "generic notice"}),
        );

        fs::write(
            dir.join("manifest.json"),
            json!({
                "schema_version": 1, "flight_id": ID, "command": "talaria", "mode": "full",
                "started_at_ms": 1000, "ended_at_ms": 1000 + seq, "terminal": {"cols": 80, "rows": 24},
                "app_name": "talaria", "app_version": "0.9.5", "exit_code": 0,
                "pinned": false, "pin_reasons": [], "dropped_events": 0, "event_count": seq,
                "first_error_seq": null, "marks": []
            })
            .to_string(),
        )
        .unwrap();

        // Range 5..=7 ends on the peek event for sess-a: must pin to sess-a, export sess-a's
        // prefix and peek_tool result, and omit sess-b completely.
        let peek_cases = export(
            root.path(),
            ID,
            &out.path().join("peek-anchor.jsonl"),
            &["--from-seq", "5", "--to-seq", "7"],
        );
        assert_eq!(peek_cases.len(), 1);
        assert_eq!(peek_cases[0]["anchor_seq"], 7);
        let peek_text = peek_cases[0].to_string();
        assert!(
            peek_text.contains("session A earlier prompt"),
            "{peek_text}"
        );
        assert!(peek_text.contains("session A earlier reply"), "{peek_text}");
        assert!(peek_text.contains("peek_tool"), "{peek_text}");
        assert!(peek_text.contains("peek target output"), "{peek_text}");
        assert!(
            !peek_text.contains("session B unrelated prompt"),
            "foreground session B leaked into peek-anchored export: {peek_text}"
        );

        // Range 1..=8 spans both sess-a and sess-b and ends on an untagged notice -> must refuse.
        let ambig_path = out.path().join("ambiguous.jsonl");
        let ambig = command(root.path())
            .args([
                "to-eval",
                ID,
                "--from-seq",
                "1",
                "--to-seq",
                "8",
                "--output",
            ])
            .arg(&ambig_path)
            .output()
            .unwrap();
        assert!(!ambig.status.success());
        let stderr = String::from_utf8_lossy(&ambig.stderr).to_lowercase();
        assert!(
            stderr.contains("ambiguous") || stderr.contains("multiple sessions"),
            "{stderr}"
        );
        assert!(!ambig_path.exists());
    }

    #[test]
    fn batch_arrays_and_events_since_replies_deduplicate_in_eval_and_diff() {
        use flight_recorder::{Event, FlightConfig, FlightMode, FlightRedactor, FlightWriter};

        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();

        // Build flight A with an inline batch array, a blob-backed batch array, and a
        // session.events.since replay containing both duplicates and a new missed completion.
        let writer_a = FlightWriter::open(
            root.path(),
            FlightConfig {
                mode: FlightMode::Full,
                ..FlightConfig::for_app("talaria", "0.9.5")
            },
        );
        let mut s = Event::new("turn.started");
        s.attrs = json!({"turn_id": "1", "session_id": "s-batch"});
        writer_a
            .enqueue(FlightRedactor::event(s, writer_a.mode()))
            .unwrap();

        let tool_start_ev = json!({
            "type": "tool.start", "session_id": "s-batch", "seq": 10, "replay_epoch": "ep-b",
            "payload": {"name": "batch_tool", "tool_id": "bt-1", "args": {"path": "a.rs"}}
        });
        let tool_complete_ev = json!({
            "type": "tool.complete", "session_id": "s-batch", "seq": 11, "replay_epoch": "ep-b",
            "payload": {
                "name": "batch_tool", "tool_id": "bt-1", "is_error": false,
                "result": {"text": format!("BLOB_BATCH_OK {}", "z".repeat(4_800))}
            }
        });
        let complete_ev = json!({
            "type": "message.complete", "session_id": "s-batch", "seq": 12, "replay_epoch": "ep-b",
            "payload": {
                "text": "replayed batch reply", "status": "complete", "outcome": "completed",
                "usage": {"total": 250, "cost_usd": 0.15, "model": "claude-sonnet"}
            }
        });

        // Inline JSON-RPC batch array carrying tool.start.
        let mut inline_batch = Event::new("wire.ws.inbound");
        inline_batch.attrs = json!({
            "role": "foreground", "frame_type": "batch",
            "frame": [
                {"jsonrpc": "2.0", "method": "event", "params": tool_start_ev}
            ]
        });
        writer_a
            .enqueue(FlightRedactor::event(inline_batch, writer_a.mode()))
            .unwrap();

        // Blob-backed JSON-RPC batch array (>4 KiB) carrying tool.complete.
        let mut blob_batch = Event::new("wire.ws.inbound");
        blob_batch.attrs = json!({"role": "foreground", "frame_type": "batch"});
        let batch_blob = FlightRedactor::json_blob(&json!([
            {"jsonrpc": "2.0", "method": "event", "params": tool_complete_ev}
        ]));
        writer_a
            .enqueue(FlightRedactor::event(blob_batch, writer_a.mode()).with_blob(batch_blob))
            .unwrap();

        // session.events.since reply repeating seq 10 & 11 (must dedup) and delivering seq 12.
        let mut since_reply = Event::new("wire.ws.inbound");
        since_reply.attrs = json!({
            "role": "foreground", "method": "session.events.since",
            "frame": {
                "jsonrpc": "2.0", "id": 5, "result": {
                    "events": [tool_start_ev, tool_complete_ev, complete_ev],
                    "latest_seq": 12, "last_sequence": 12,
                    "epoch": "ep-b", "replay_epoch": "ep-b",
                    "truncated": false, "snapshot_required": false, "count": 3
                }
            }
        });
        writer_a
            .enqueue(FlightRedactor::event(since_reply, writer_a.mode()))
            .unwrap();

        let mut e = Event::new("turn.settled");
        e.attrs = json!({"turn_id": "1", "session_id": "s-batch"});
        writer_a
            .enqueue(FlightRedactor::event(e, writer_a.mode()))
            .unwrap();
        writer_a.finish(0).unwrap();
        let id_a = writer_a.id().unwrap().to_owned();

        // Build flight B with normal individual live frames and the same usage/tool.
        let writer_b = FlightWriter::open(
            root.path(),
            FlightConfig {
                mode: FlightMode::Full,
                ..FlightConfig::for_app("talaria", "0.9.5")
            },
        );
        let mut sb = Event::new("turn.started");
        sb.attrs = json!({"turn_id": "1", "session_id": "s-batch"});
        writer_b
            .enqueue(FlightRedactor::event(sb, writer_b.mode()))
            .unwrap();
        for ev_params in [
            json!({"type": "tool.start", "session_id": "s-batch", "seq": 10, "replay_epoch": "ep-b",
                   "payload": {"name": "batch_tool", "tool_id": "bt-1", "args": {"path": "a.rs"}}}),
            json!({"type": "tool.complete", "session_id": "s-batch", "seq": 11, "replay_epoch": "ep-b",
                   "payload": {"name": "batch_tool", "tool_id": "bt-1", "is_error": false, "result": {"text": "ok"}}}),
            complete_ev,
        ] {
            let mut inb = Event::new("wire.ws.inbound");
            inb.attrs = json!({
                "role": "foreground", "method": "event",
                "frame": {"jsonrpc": "2.0", "method": "event", "params": ev_params}
            });
            writer_b
                .enqueue(FlightRedactor::event(inb, writer_b.mode()))
                .unwrap();
        }
        let mut eb = Event::new("turn.settled");
        eb.attrs = json!({"turn_id": "1", "session_id": "s-batch"});
        writer_b
            .enqueue(FlightRedactor::event(eb, writer_b.mode()))
            .unwrap();
        writer_b.finish(0).unwrap();
        let id_b = writer_b.id().unwrap().to_owned();

        let cases = export(
            root.path(),
            &id_a,
            &out.path().join("batch-eval.jsonl"),
            &["--turn", "1"],
        );
        assert_eq!(cases.len(), 1);
        assert_eq!(
            cases[0]["observed_tool_trajectory"]
                .as_array()
                .unwrap()
                .len(),
            1,
            "replay duplicates were not deduplicated: {}",
            cases[0]
        );
        assert_eq!(
            cases[0]["observed_tool_trajectory"][0]["tool"],
            "batch_tool"
        );
        assert!(
            cases[0]["observed_tool_trajectory"][0]["result"]
                .to_string()
                .contains("BLOB_BATCH_OK")
        );
        assert_eq!(cases[0]["observed_outcome"]["total_tokens"], 250);
        assert_eq!(cases[0]["observed_outcome"]["cost_usd"], 0.15);
        assert_eq!(
            cases[0]["observed_outcome"]["reply"],
            "replayed batch reply"
        );

        let diff = json_run(root.path(), &["diff", &id_a, &id_b, "--json"]);
        assert_eq!(diff["flight_a"]["tools"], json!(["batch_tool"]));
        assert_eq!(diff["flight_b"]["tools"], json!(["batch_tool"]));
        assert_eq!(diff["flight_a"]["total_tokens"], 250);
        assert_eq!(diff["flight_b"]["total_tokens"], 250);
        assert_eq!(diff["deltas"]["total_tokens"], 0);
        assert_eq!(diff["first_divergence"], Value::Null);
    }

    #[test]
    fn diff_aggregates_cumulative_usage_per_session_and_detects_completion_model_change() {
        let root = TempDir::new().unwrap();
        let id_c = "00000000000000000000000000000003";
        let id_d = "00000000000000000000000000000004";

        let write_multi = |id: &str, s1_turns: &[(u64, f64, &str)], s2_usage: (u64, f64, &str)| {
            let dir = root.path().join(id);
            fs::create_dir_all(&dir).unwrap();
            let mut file = File::create(dir.join("events.jsonl")).unwrap();
            let mut seq = 0u64;
            let mut emit = |name: &str, attrs: Value| {
                seq += 1;
                let mut e = row(seq, name, None, attrs);
                e["ts_ms"] = json!(1_000 + seq);
                e["severity"] = json!("info");
                writeln!(file, "{e}").unwrap();
            };
            for (idx, &(tokens, cost, model)) in s1_turns.iter().enumerate() {
                let tid = format!("s1-{}", idx + 1);
                emit(
                    "turn.started",
                    json!({"turn_id": tid, "session_id": "sess-1"}),
                );
                emit(
                    "wire.ws.inbound",
                    json!({"frame": {"jsonrpc": "2.0", "method": "event", "params": {
                        "session_id": "sess-1", "type": "message.complete",
                        "payload": {
                            "text": "s1", "status": "complete", "outcome": "completed",
                            "usage": {"total": tokens, "cost_usd": cost, "model": model}
                        }
                    }}}),
                );
                emit(
                    "turn.settled",
                    json!({"turn_id": tid, "session_id": "sess-1"}),
                );
            }
            emit(
                "turn.started",
                json!({"turn_id": "s2-1", "session_id": "sess-2"}),
            );
            emit(
                "wire.ws.inbound",
                json!({"frame": {"jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-2", "type": "message.complete",
                    "payload": {
                        "text": "s2", "status": "complete", "outcome": "completed",
                        "usage": {"total": s2_usage.0, "cost_usd": s2_usage.1, "model": s2_usage.2}
                    }
                }}}),
            );
            emit(
                "turn.settled",
                json!({"turn_id": "s2-1", "session_id": "sess-2"}),
            );

            fs::write(
                dir.join("manifest.json"),
                json!({
                    "schema_version": 1, "flight_id": id, "command": "talaria", "mode": "full",
                    "started_at_ms": 1000, "ended_at_ms": 1000 + seq, "terminal": {"cols": 80, "rows": 24},
                    "app_name": "talaria", "app_version": "0.9.5", "exit_code": 0,
                    "pinned": false, "pin_reasons": [], "dropped_events": 0, "event_count": seq,
                    "first_error_seq": null, "marks": []
                })
                .to_string(),
            )
            .unwrap();
        };

        // 1. Session 1 increases 30 -> 60 while Session 2 stays at 10 (reported last).
        write_multi(
            ID,
            &[(30, 0.03, "claude-sonnet")],
            (10, 0.01, "claude-sonnet"),
        );
        write_multi(
            OTHER,
            &[(30, 0.03, "claude-sonnet"), (60, 0.06, "claude-sonnet")],
            (10, 0.01, "claude-sonnet"),
        );

        let diff = json_run(root.path(), &["diff", ID, OTHER, "--json"]);
        assert_eq!(diff["flight_a"]["total_tokens"], 40);
        assert_eq!(diff["flight_b"]["total_tokens"], 70);
        assert_eq!(diff["deltas"]["total_tokens"], 30);
        assert_eq!(diff["flight_a"]["cost_usd"], 0.04);
        assert_eq!(diff["flight_b"]["cost_usd"], 0.07);
        assert_eq!(diff["deltas"]["cost_usd"], 0.03);

        // 2. Model change reported ONLY on message.complete produces a non-null first_divergence.
        write_multi(
            id_c,
            &[(30, 0.03, "claude-sonnet")],
            (10, 0.01, "claude-sonnet"),
        );
        write_multi(id_d, &[(30, 0.03, "gpt-5")], (10, 0.01, "claude-sonnet"));
        let model_diff = json_run(root.path(), &["diff", id_c, id_d, "--json"]);
        assert_eq!(model_diff["flight_a"]["models"], json!(["claude-sonnet"]));
        assert_eq!(
            model_diff["flight_b"]["models"],
            json!(["gpt-5", "claude-sonnet"])
        );
        assert_eq!(model_diff["first_divergence"]["kind"], "message.complete");
        assert_eq!(
            model_diff["first_divergence"]["a"]["model"],
            "claude-sonnet"
        );
        assert_eq!(model_diff["first_divergence"]["b"]["model"], "gpt-5");
    }

    #[test]
    fn scrubbed_bundle_preserves_message_kind_divergence_and_tool_trajectory() {
        use flate2::read::GzDecoder;

        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();

        let write_app_msg_flight = |id: &str, message_kinds: &[&str]| -> PathBuf {
            let dir = root.path().join(id);
            fs::create_dir_all(&dir).unwrap();
            let mut file = File::create(dir.join("events.jsonl")).unwrap();
            let mut seq = 0u64;
            let mut emit = |name: &str, attrs: Value| {
                seq += 1;
                let mut e = row(seq, name, None, attrs);
                e["ts_ms"] = json!(1_000 + seq);
                e["severity"] = json!("info");
                writeln!(file, "{e}").unwrap();
            };
            emit("turn.started", json!({"turn_id": "1"}));
            for mk in message_kinds {
                emit(
                    "app.message",
                    json!({"message_kind": mk, "private_attr": "must-not-survive-scrub"}),
                );
            }
            emit("turn.settled", json!({"turn_id": "1"}));
            fs::write(
                dir.join("manifest.json"),
                json!({
                    "schema_version": 1, "flight_id": id, "command": "talaria", "mode": "full",
                    "started_at_ms": 1000, "ended_at_ms": 1000 + seq, "terminal": {"cols": 80, "rows": 24},
                    "app_name": "talaria", "app_version": "0.9.5", "exit_code": 0,
                    "pinned": false, "pin_reasons": [], "dropped_events": 0, "event_count": seq,
                    "first_error_seq": null, "marks": []
                })
                .to_string(),
            )
            .unwrap();

            // Run the actual bundle --scrub-content command and materialize its scrubbed stream.
            let archive = out.path().join(format!("{id}-mk.json.gz"));
            run(
                root.path(),
                &[
                    "bundle",
                    id,
                    "--scrub-content",
                    "--output",
                    archive.to_str().unwrap(),
                ],
            );
            let scrubbed: Value =
                serde_json::from_reader(GzDecoder::new(File::open(&archive).unwrap())).unwrap();
            let mut scrubbed_file = File::create(dir.join("events.jsonl")).unwrap();
            for event in scrubbed["events"].as_array().unwrap() {
                writeln!(scrubbed_file, "{event}").unwrap();
            }
            dir
        };

        write_app_msg_flight(ID, &["tool.start", "tool.complete"]);
        write_app_msg_flight(OTHER, &["thinking.delta", "message.complete"]);

        let diff = json_run(root.path(), &["diff", ID, OTHER, "--json"]);
        assert!(
            diff["first_divergence"].is_object(),
            "scrubbed tool.start vs thinking.delta must diverge: {diff}"
        );
        assert_eq!(diff["first_divergence"]["a"]["message_kind"], "tool.start");
        assert_eq!(
            diff["first_divergence"]["b"]["message_kind"],
            "thinking.delta"
        );
        assert!(!diff.to_string().contains("must-not-survive-scrub"));

        let tool_cases = export(root.path(), ID, &out.path().join("scrub-tool.jsonl"), &[]);
        assert_eq!(tool_cases.len(), 1);
        assert_eq!(
            tool_cases[0]["observed_tool_trajectory"],
            json!([{"step": 1, "completed": true, "is_error": false, "scrubbed": true}])
        );
        assert!(
            tool_cases[0]["rubric_hints"]
                .as_array()
                .is_some_and(|hints| hints.iter().any(|h| h == "observed_tool_calls:1")),
            "{tool_cases:?}"
        );

        let think_cases = export(
            root.path(),
            OTHER,
            &out.path().join("scrub-think.jsonl"),
            &[],
        );
        assert_eq!(think_cases.len(), 1);
        assert_eq!(think_cases[0]["observed_tool_trajectory"], json!([]));
    }

    #[test]
    fn to_eval_reused_peek_anchor_scopes_to_named_session() {
        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();
        let dir = root.path().join(ID);
        fs::create_dir_all(&dir).unwrap();
        let mut file = File::create(dir.join("events.jsonl")).unwrap();
        let mut seq = 0u64;
        let mut emit = |name: &str, attrs: Value| {
            seq += 1;
            let mut e = row(seq, name, None, attrs);
            e["ts_ms"] = json!(1_000 + seq);
            e["severity"] = json!("info");
            writeln!(file, "{e}").unwrap();
        };

        // Earlier foreground prompts for session A and session B.
        emit(
            "wire.ws.outbound",
            json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                "jsonrpc": "2.0", "id": 1, "method": "prompt.submit",
                "params": {"session_id": "sess-a", "text": "session A prompt must stay out"}
            }}),
        );
        emit(
            "wire.ws.outbound",
            json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                "jsonrpc": "2.0", "id": 2, "method": "prompt.submit",
                "params": {"session_id": "sess-b", "text": "session B target prompt"}
            }}),
        );
        // Reused peek connection first inspects session A, then session B, then repeats session B's
        // event (same session_id, replay_epoch, seq).
        emit(
            "wire.ws.inbound",
            json!({"role": "peek", "conn_id": "peek-1", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-a", "replay_epoch": "ep-a", "seq": 1, "type": "tool.complete",
                    "payload": {"name": "a_tool", "is_error": false, "result": "session A tool output"}
                }
            }}),
        );
        let sess_b_tool = json!({
            "jsonrpc": "2.0", "method": "event", "params": {
                "session_id": "sess-b", "replay_epoch": "ep-b", "seq": 5, "type": "tool.complete",
                "payload": {"name": "b_tool", "tool_id": "tb-1", "is_error": false, "result": "B_REPEATED_RESULT"}
            }
        });
        emit(
            "wire.ws.inbound",
            json!({"role": "peek", "conn_id": "peek-1", "frame": sess_b_tool}),
        );
        // Seq 5: repeated session B event selected by itself.
        emit(
            "wire.ws.inbound",
            json!({"role": "peek", "conn_id": "peek-1", "frame": sess_b_tool}),
        );

        fs::write(
            dir.join("manifest.json"),
            json!({
                "schema_version": 1, "flight_id": ID, "command": "talaria", "mode": "full",
                "started_at_ms": 1000, "ended_at_ms": 1000 + seq, "terminal": {"cols": 80, "rows": 24},
                "app_name": "talaria", "app_version": "0.9.5", "exit_code": 0,
                "pinned": false, "pin_reasons": [], "dropped_events": 0, "event_count": seq,
                "first_error_seq": null, "marks": []
            })
            .to_string(),
        )
        .unwrap();

        let cases = export(
            root.path(),
            ID,
            &out.path().join("reused-peek.jsonl"),
            &["--from-seq", "5", "--to-seq", "5"],
        );
        assert_eq!(cases.len(), 1);
        let serialized = cases[0].to_string();
        assert!(
            serialized.contains("session B target prompt"),
            "{serialized}"
        );
        assert!(serialized.contains("b_tool"), "{serialized}");
        assert!(serialized.contains("B_REPEATED_RESULT"), "{serialized}");
        assert!(
            !serialized.contains("session A prompt must stay out"),
            "session A leaked: {serialized}"
        );
        assert!(
            !serialized.contains("a_tool"),
            "session A tool leaked: {serialized}"
        );
        assert_eq!(
            cases[0]["observed_tool_trajectory"]
                .as_array()
                .map(Vec::len),
            Some(1)
        );
    }

    #[test]
    fn to_eval_foreground_turn_keeps_event_first_seen_on_peek() {
        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();
        let dir = root.path().join(ID);
        fs::create_dir_all(&dir).unwrap();
        let mut file = File::create(dir.join("events.jsonl")).unwrap();
        let mut seq = 0u64;
        let mut emit = |name: &str, attrs: Value| {
            seq += 1;
            let mut e = row(seq, name, None, attrs);
            e["ts_ms"] = json!(1_000 + seq);
            e["severity"] = json!("info");
            writeln!(file, "{e}").unwrap();
        };

        let shared_tool_complete = json!({
            "jsonrpc": "2.0", "method": "event", "params": {
                "session_id": "sess-fg", "replay_epoch": "ep-fg", "seq": 7, "type": "tool.complete",
                "payload": {"name": "fg_tool", "tool_id": "t-fg", "is_error": false, "result": "FG_TOOL_OUTPUT"}
            }
        });
        // Peek observes the event first before the foreground turn's own stream records it.
        emit(
            "wire.ws.inbound",
            json!({"role": "peek", "conn_id": "peek-1", "frame": shared_tool_complete}),
        );
        emit(
            "turn.started",
            json!({"turn_id": "1", "session_id": "sess-fg"}),
        );
        emit(
            "wire.ws.outbound",
            json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                "jsonrpc": "2.0", "id": 1, "method": "prompt.submit",
                "params": {"session_id": "sess-fg", "text": "foreground question"}
            }}),
        );
        emit(
            "wire.ws.inbound",
            json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-fg", "replay_epoch": "ep-fg", "seq": 6, "type": "tool.start",
                    "payload": {"name": "fg_tool", "tool_id": "t-fg", "args": {"path": "README.md"}}
                }
            }}),
        );
        emit(
            "wire.ws.inbound",
            json!({"role": "foreground", "conn_id": "fg-1", "frame": shared_tool_complete}),
        );
        emit(
            "wire.ws.inbound",
            json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-fg", "replay_epoch": "ep-fg", "seq": 8, "type": "message.complete",
                    "payload": {"text": "foreground answer", "status": "complete", "outcome": "completed"}
                }
            }}),
        );
        emit(
            "turn.settled",
            json!({"turn_id": "1", "session_id": "sess-fg"}),
        );

        fs::write(
            dir.join("manifest.json"),
            json!({
                "schema_version": 1, "flight_id": ID, "command": "talaria", "mode": "full",
                "started_at_ms": 1000, "ended_at_ms": 1000 + seq, "terminal": {"cols": 80, "rows": 24},
                "app_name": "talaria", "app_version": "0.9.5", "exit_code": 0,
                "pinned": false, "pin_reasons": [], "dropped_events": 0, "event_count": seq,
                "first_error_seq": null, "marks": []
            })
            .to_string(),
        )
        .unwrap();

        let cases = export(
            root.path(),
            ID,
            &out.path().join("fg-after-peek.jsonl"),
            &["--turn", "1"],
        );
        assert_eq!(cases.len(), 1);
        let tools = cases[0]["observed_tool_trajectory"].as_array().unwrap();
        assert_eq!(tools.len(), 1, "{tools:?}");
        assert_eq!(tools[0]["tool"], "fg_tool");
        assert_eq!(tools[0]["completed"], true);
        assert_eq!(tools[0]["result"], "FG_TOOL_OUTPUT");
    }

    #[test]
    fn to_eval_unsessioned_peek_frame_not_attributed_to_later_session() {
        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();
        let dir = root.path().join(ID);
        fs::create_dir_all(&dir).unwrap();
        let mut file = File::create(dir.join("events.jsonl")).unwrap();
        let mut seq = 0u64;
        let mut emit = |name: &str, attrs: Value| {
            seq += 1;
            let mut e = row(seq, name, None, attrs);
            e["ts_ms"] = json!(1_000 + seq);
            e["severity"] = json!("info");
            writeln!(file, "{e}").unwrap();
        };

        emit(
            "wire.ws.outbound",
            json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                "jsonrpc": "2.0", "id": 1, "method": "prompt.submit",
                "params": {"session_id": "sess-a", "text": "session A prompt"}
            }}),
        );
        emit(
            "wire.ws.outbound",
            json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                "jsonrpc": "2.0", "id": 2, "method": "prompt.submit",
                "params": {"session_id": "sess-b", "text": "session B prompt"}
            }}),
        );
        // Reused peek connection: session A event, then an unsessioned frame on the same conn_id,
        // then session B's anchor event.
        emit(
            "wire.ws.inbound",
            json!({"role": "peek", "conn_id": "peek-1", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-a", "type": "tool.start",
                    "payload": {"name": "a_only_tool"}
                }
            }}),
        );
        emit(
            "wire.ws.inbound",
            json!({"role": "peek", "conn_id": "peek-1", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "type": "tool.complete",
                    "payload": {"name": "unsessioned_peek_tool", "is_error": false, "result": "UNSESSIONED_LEAK"}
                }
            }}),
        );
        emit(
            "wire.ws.inbound",
            json!({"role": "peek", "conn_id": "peek-1", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-b", "type": "tool.complete",
                    "payload": {"name": "b_tool", "is_error": false, "result": "CLEAN_B_RESULT"}
                }
            }}),
        );

        fs::write(
            dir.join("manifest.json"),
            json!({
                "schema_version": 1, "flight_id": ID, "command": "talaria", "mode": "full",
                "started_at_ms": 1000, "ended_at_ms": 1000 + seq, "terminal": {"cols": 80, "rows": 24},
                "app_name": "talaria", "app_version": "0.9.5", "exit_code": 0,
                "pinned": false, "pin_reasons": [], "dropped_events": 0, "event_count": seq,
                "first_error_seq": null, "marks": []
            })
            .to_string(),
        )
        .unwrap();

        let cases = export(
            root.path(),
            ID,
            &out.path().join("unsessioned-peek.jsonl"),
            &["--from-seq", "4", "--to-seq", "5"],
        );
        assert_eq!(cases.len(), 1);
        let serialized = cases[0].to_string();
        assert!(serialized.contains("session B prompt"), "{serialized}");
        assert!(serialized.contains("b_tool"), "{serialized}");
        assert!(serialized.contains("CLEAN_B_RESULT"), "{serialized}");
        assert!(
            !serialized.contains("unsessioned_peek_tool")
                && !serialized.contains("UNSESSIONED_LEAK")
                && !serialized.contains("session A prompt"),
            "unsessioned peek frame leaked into session B: {serialized}"
        );
    }

    fn stamped_event(sid: &str, epoch: &str, seq: u64, kind: &str, payload: Value) -> Value {
        json!({"jsonrpc":"2.0","method":"event","params":{
            "session_id":sid,"replay_epoch":epoch,"seq":seq,"type":kind,"payload":payload
        }})
    }

    fn answer(epoch: &str, seq: u64, text: &str, tokens: u64) -> Value {
        stamped_event(
            "A",
            epoch,
            seq,
            "message.complete",
            json!({
                "text":text,"status":"complete","outcome":"completed",
                "usage":{"total":tokens,"cost_usd":tokens as f64 / 100.0}
            }),
        )
    }

    fn replay(frame: &Value) -> Value {
        json!({"jsonrpc":"2.0","id":7,"result":{
            "events":[frame["params"]],"truncated":false,"snapshot_required":false
        }})
    }

    #[test]
    fn to_eval_selected_replay_excludes_its_answer_from_history() {
        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();
        let prompt = |id: u64, text: &str| {
            json!({
                "jsonrpc":"2.0","method":"prompt.submit","id":id,
                "params":{"session_id":"A","submission_id":format!("sub-{id}"),"text":text}
            })
        };
        let selected = answer("first", 8, "expected answer", 30);
        wire_flight(
            root.path(),
            ID,
            &[
                prompt(1, "earlier question"),
                answer("first", 2, "earlier answer", 15),
                prompt(2, "current question"),
                selected.clone(),
                replay(&selected),
            ],
        );
        let cases = export(
            root.path(),
            ID,
            &out.path().join("replay.jsonl"),
            &["--from-seq", "5"],
        );
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0]["observed_outcome"]["reply"], "expected answer");
        let history: Vec<_> = cases[0]["conversation_prefix"]
            .as_array()
            .unwrap()
            .iter()
            .map(|message| message["text"].as_str().unwrap())
            .collect();
        assert_eq!(
            history,
            ["earlier question", "earlier answer", "current question"]
        );
    }

    fn mid_session_frames() -> [Value; 3] {
        [
            stamped_event("A", "old", 7, "message.start", json!({})),
            answer("new", 1, "latest answer", 60),
            replay(&answer("old", 8, "earlier answer", 30)),
        ]
    }

    #[test]
    fn diff_mid_session_first_event_orders_epochs_without_a_submit() {
        let root = TempDir::new().unwrap();
        let frames = mid_session_frames();
        wire_flight(root.path(), ID, &frames);
        let [start, new, old] = frames;
        wire_flight(root.path(), OTHER, &[start, old, new]);
        let diff = json_run(root.path(), &["diff", ID, OTHER, "--json"]);
        for flight in ["flight_a", "flight_b"] {
            assert_eq!(diff[flight]["total_tokens"], 60);
            assert_eq!(diff[flight]["cost_usd"], 0.60);
        }
        assert_eq!(diff["deltas"]["total_tokens"], 0);
        assert_eq!(diff["deltas"]["cost_usd"], 0.0);
    }

    #[test]
    fn to_eval_mid_session_orders_epochs_before_the_selected_range() {
        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();
        wire_flight(root.path(), ID, &mid_session_frames());
        let cases = export(
            root.path(),
            ID,
            &out.path().join("epochs.jsonl"),
            &["--from-seq", "2"],
        );
        let outcome = &cases[0]["observed_outcome"];
        assert_eq!(outcome["reply"], "latest answer");
        assert_eq!(outcome["total_tokens"], 60);
        assert_eq!(outcome["cost_usd"], 0.60);
        assert_eq!(outcome["event_count"], 2);
    }

    #[test]
    fn diff_inbound_tool_activity_without_measurements_makes_totals_unavailable() {
        let root = TempDir::new().unwrap();
        let measured = answer("first", 8, "measured zero", 0);
        wire_flight(root.path(), ID, std::slice::from_ref(&measured));
        let start = stamped_event("B", "second", 1, "message.start", json!({}));
        let tool = stamped_event(
            "B",
            "second",
            2,
            "tool.start",
            json!({"tool_id":"t1", "name":"read_file"}),
        );
        let done = stamped_event(
            "B",
            "second",
            3,
            "tool.complete",
            json!({"tool_id":"t1", "result":"ok"}),
        );
        for activity in [
            vec![start.clone(), tool.clone(), done.clone()],
            vec![tool, done],
            vec![start],
        ] {
            let mut frames = vec![measured.clone()];
            frames.extend(activity);
            wire_flight(root.path(), OTHER, &frames);
            let diff = json_run(root.path(), &["diff", ID, OTHER, "--json"]);
            assert_eq!(diff["flight_a"]["total_tokens"], 0);
            assert_eq!(diff["flight_a"]["cost_usd"], 0.0);
            for field in ["total_tokens", "cost_usd"] {
                assert!(diff["flight_b"][field].is_null(), "{diff}");
                assert!(diff["deltas"][field].is_null(), "{diff}");
            }
        }
    }

    #[test]
    fn to_eval_late_replay_keeps_latest_cumulative_usage() {
        let root = TempDir::new().unwrap();
        let out = TempDir::new().unwrap();
        let dir = root.path().join(ID);
        fs::create_dir_all(&dir).unwrap();
        let mut file = File::create(dir.join("events.jsonl")).unwrap();
        let mut seq = 0u64;
        let mut emit = |name: &str, attrs: Value| {
            seq += 1;
            let mut e = row(seq, name, None, attrs);
            e["ts_ms"] = json!(1_000 + seq);
            e["severity"] = json!("info");
            writeln!(file, "{e}").unwrap();
        };

        emit(
            "turn.started",
            json!({"turn_id": "1", "session_id": "sess-1"}),
        );
        emit(
            "wire.ws.outbound",
            json!({"role": "foreground", "conn_id": "fg-1", "method": "prompt.submit", "frame": {
                "jsonrpc": "2.0", "id": 1, "method": "prompt.submit",
                "params": {"session_id": "sess-1", "text": "question"}
            }}),
        );
        // Live event at gateway seq 12 arrives first.
        emit(
            "wire.ws.inbound",
            json!({"role": "foreground", "conn_id": "fg-1", "frame": {
                "jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-1", "replay_epoch": "ep-1", "seq": 12, "type": "message.complete",
                    "payload": {
                        "text": "latest answer", "status": "complete", "outcome": "completed",
                        "usage": {"total": 60, "cost_usd": 0.60, "model": "claude-sonnet"}
                    }
                }
            }}),
        );
        // Late session.events.since replay delivers older seq 10 and duplicate seq 12.
        emit(
            "wire.ws.inbound",
            json!({"role": "foreground", "conn_id": "fg-1", "method": "session.events.since", "frame": {
                "jsonrpc": "2.0", "id": 2, "result": {
                    "session_id": "sess-1", "replay_epoch": "ep-1",
                    "truncated": false, "snapshot_required": false,
                    "events": [
                        {
                            "type": "message.complete", "session_id": "sess-1", "replay_epoch": "ep-1", "seq": 10,
                            "payload": {
                                "text": "older answer", "status": "complete", "outcome": "completed",
                                "usage": {"total": 30, "cost_usd": 0.30, "model": "claude-sonnet"}
                            }
                        },
                        {
                            "type": "message.complete", "session_id": "sess-1", "replay_epoch": "ep-1", "seq": 12,
                            "payload": {
                                "text": "latest answer", "status": "complete", "outcome": "completed",
                                "usage": {"total": 60, "cost_usd": 0.60, "model": "claude-sonnet"}
                            }
                        }
                    ]
                }
            }}),
        );
        emit(
            "turn.settled",
            json!({"turn_id": "1", "session_id": "sess-1"}),
        );

        fs::write(
            dir.join("manifest.json"),
            json!({
                "schema_version": 1, "flight_id": ID, "command": "talaria", "mode": "full",
                "started_at_ms": 1000, "ended_at_ms": 1000 + seq, "terminal": {"cols": 80, "rows": 24},
                "app_name": "talaria", "app_version": "0.9.5", "exit_code": 0,
                "pinned": false, "pin_reasons": [], "dropped_events": 0, "event_count": seq,
                "first_error_seq": null, "marks": []
            })
            .to_string(),
        )
        .unwrap();

        let cases = export(
            root.path(),
            ID,
            &out.path().join("late-replay.jsonl"),
            &["--turn", "1"],
        );
        assert_eq!(cases.len(), 1);
        assert_eq!(cases[0]["observed_outcome"]["total_tokens"], 60);
        assert_eq!(cases[0]["observed_outcome"]["cost_usd"], 0.6);
        assert_eq!(cases[0]["observed_outcome"]["reply"], "latest answer");
    }

    #[test]
    fn diff_late_replay_does_not_roll_usage_backward() {
        let root = TempDir::new().unwrap();
        let id_c = "00000000000000000000000000000003";

        let write_flight = |id: &str, events: Vec<(&str, Value)>| {
            let dir = root.path().join(id);
            fs::create_dir_all(&dir).unwrap();
            let mut file = File::create(dir.join("events.jsonl")).unwrap();
            let mut seq = 0u64;
            for (name, attrs) in events {
                seq += 1;
                let mut e = row(seq, name, None, attrs);
                e["ts_ms"] = json!(1_000 + seq);
                e["severity"] = json!("info");
                writeln!(file, "{e}").unwrap();
            }
            fs::write(
                dir.join("manifest.json"),
                json!({
                    "schema_version": 1, "flight_id": id, "command": "talaria", "mode": "full",
                    "started_at_ms": 1000, "ended_at_ms": 1000 + seq, "terminal": {"cols": 80, "rows": 24},
                    "app_name": "talaria", "app_version": "0.9.5", "exit_code": 0,
                    "pinned": false, "pin_reasons": [], "dropped_events": 0, "event_count": seq,
                    "first_error_seq": null, "marks": []
                })
                .to_string(),
            )
            .unwrap();
        };

        let ev10 = json!({
            "type": "message.complete", "session_id": "sess-1", "replay_epoch": "ep-1", "seq": 10,
            "payload": {"text": "t1", "status": "complete", "outcome": "completed", "usage": {"total": 30, "cost_usd": 0.30}}
        });
        let ev12 = json!({
            "type": "message.complete", "session_id": "sess-1", "replay_epoch": "ep-1", "seq": 12,
            "payload": {"text": "t2", "status": "complete", "outcome": "completed", "usage": {"total": 60, "cost_usd": 0.60}}
        });

        // Flight A: ordinary delivery (seq 10 then seq 12).
        write_flight(
            ID,
            vec![
                (
                    "wire.ws.inbound",
                    json!({"frame": {"jsonrpc": "2.0", "method": "event", "params": ev10}}),
                ),
                (
                    "wire.ws.inbound",
                    json!({"frame": {"jsonrpc": "2.0", "method": "event", "params": ev12}}),
                ),
            ],
        );

        // Flight B: live seq 12, then late recovery replay of seq 10 and seq 12.
        write_flight(
            OTHER,
            vec![
                (
                    "wire.ws.inbound",
                    json!({"frame": {"jsonrpc": "2.0", "method": "event", "params": ev12}}),
                ),
                (
                    "wire.ws.inbound",
                    json!({"method": "session.events.since", "frame": {
                        "jsonrpc": "2.0", "id": 9, "result": {
                            "session_id": "sess-1", "replay_epoch": "ep-1",
                            "truncated": false, "snapshot_required": false,
                            "events": [ev10, ev12]
                        }
                    }}),
                ),
            ],
        );

        let diff = json_run(root.path(), &["diff", ID, OTHER, "--json"]);
        assert_eq!(diff["flight_a"]["total_tokens"], 60);
        assert_eq!(diff["flight_b"]["total_tokens"], 60);
        assert_eq!(diff["deltas"]["total_tokens"], 0);
        assert_eq!(diff["flight_a"]["cost_usd"], 0.6);
        assert_eq!(diff["flight_b"]["cost_usd"], 0.6);
        assert_eq!(diff["deltas"]["cost_usd"].as_f64(), Some(0.0));

        // Flight C: new replay_epoch ep-2 restarts seq at 1 and supersedes ep-1 seq 12.
        write_flight(
            id_c,
            vec![
                (
                    "wire.ws.inbound",
                    json!({"frame": {"jsonrpc": "2.0", "method": "event", "params": ev12}}),
                ),
                (
                    "wire.ws.inbound",
                    json!({"frame": {"jsonrpc": "2.0", "method": "event", "params": {
                        "type": "message.complete", "session_id": "sess-1", "replay_epoch": "ep-2", "seq": 1,
                        "payload": {"text": "t3", "status": "complete", "outcome": "completed", "usage": {"total": 90, "cost_usd": 0.90}}
                    }}}),
                ),
            ],
        );
        let epoch_diff = json_run(root.path(), &["diff", ID, id_c, "--json"]);
        assert_eq!(epoch_diff["flight_b"]["total_tokens"], 90);
        assert_eq!(epoch_diff["deltas"]["total_tokens"], 30);
        assert_eq!(epoch_diff["flight_b"]["cost_usd"], 0.9);
        assert_eq!(epoch_diff["deltas"]["cost_usd"], 0.3);
    }

    #[test]
    fn diff_partial_usage_reports_unavailable() {
        let root = TempDir::new().unwrap();

        let write_two_sessions = |id: &str, s2_usage: Value| {
            let dir = root.path().join(id);
            fs::create_dir_all(&dir).unwrap();
            let mut file = File::create(dir.join("events.jsonl")).unwrap();
            let mut seq = 0u64;
            let mut emit = |name: &str, attrs: Value| {
                seq += 1;
                let mut e = row(seq, name, None, attrs);
                e["ts_ms"] = json!(1_000 + seq);
                e["severity"] = json!("info");
                writeln!(file, "{e}").unwrap();
            };
            emit(
                "wire.ws.inbound",
                json!({"frame": {"jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-1", "type": "message.complete",
                    "payload": {
                        "text": "s1", "status": "complete", "outcome": "completed",
                        "usage": {"total": 0, "cost_usd": 0.0, "model": "claude-sonnet"}
                    }
                }}}),
            );
            emit(
                "wire.ws.inbound",
                json!({"frame": {"jsonrpc": "2.0", "method": "event", "params": {
                    "session_id": "sess-2", "type": "message.complete",
                    "payload": {
                        "text": "s2", "status": "complete", "outcome": "completed",
                        "usage": s2_usage
                    }
                }}}),
            );
            fs::write(
                dir.join("manifest.json"),
                json!({
                    "schema_version": 1, "flight_id": id, "command": "talaria", "mode": "full",
                    "started_at_ms": 1000, "ended_at_ms": 1000 + seq, "terminal": {"cols": 80, "rows": 24},
                    "app_name": "talaria", "app_version": "0.9.5", "exit_code": 0,
                    "pinned": false, "pin_reasons": [], "dropped_events": 0, "event_count": seq,
                    "first_error_seq": null, "marks": []
                })
                .to_string(),
            )
            .unwrap();
        };

        // Flight A: both sessions measured at zero.
        write_two_sessions(
            ID,
            json!({"total": 0, "cost_usd": 0.0, "model": "claude-sonnet"}),
        );
        // Flight B: sess-1 measured at zero, sess-2 reports only its model (no tokens/cost).
        write_two_sessions(OTHER, json!({"model": "claude-sonnet"}));

        let diff = json_run(root.path(), &["diff", ID, OTHER, "--json"]);
        assert_eq!(diff["flight_a"]["total_tokens"], 0);
        assert_eq!(diff["flight_a"]["cost_usd"].as_f64(), Some(0.0));
        assert!(
            diff["flight_b"]["total_tokens"].is_null(),
            "partial flight reported tokens instead of null: {diff}"
        );
        assert!(
            diff["flight_b"]["cost_usd"].is_null(),
            "partial flight reported cost instead of null: {diff}"
        );
        assert!(diff["deltas"]["total_tokens"].is_null());
        assert!(diff["deltas"]["cost_usd"].is_null());

        let md = String::from_utf8(run(root.path(), &["diff", ID, OTHER])).unwrap();
        assert!(md.contains("| Total tokens | 0 | - | - |"), "{md}");
        assert!(md.contains("| Cost (USD) | 0 | - | - |"), "{md}");
    }

    #[test]
    fn diff_attributes_batch_errors_to_failing_member() {
        let root = TempDir::new().unwrap();
        let id_c = "00000000000000000000000000000003";

        let tool_start = json!({
            "jsonrpc": "2.0", "method": "event", "params": {
                "session_id": "sess-1", "type": "tool.start",
                "payload": {"name": "read_file", "args": {"path": "README.md"}}
            }
        });
        let rpc_err = json!({
            "jsonrpc": "2.0", "id": 7,
            "error": {"code": -32000, "message": "gateway failure"}
        });

        let write_rows = |id: &str, rows: Vec<(&str, &str, Value)>| {
            let dir = root.path().join(id);
            fs::create_dir_all(&dir).unwrap();
            let mut file = File::create(dir.join("events.jsonl")).unwrap();
            let mut seq = 0u64;
            for (name, severity, attrs) in rows {
                seq += 1;
                let mut e = row(seq, name, None, attrs);
                e["ts_ms"] = json!(1_000 + seq);
                e["severity"] = json!(severity);
                writeln!(file, "{e}").unwrap();
            }
            fs::write(
                dir.join("manifest.json"),
                json!({
                    "schema_version": 1, "flight_id": id, "command": "talaria", "mode": "full",
                    "started_at_ms": 1000, "ended_at_ms": 1000 + seq, "terminal": {"cols": 80, "rows": 24},
                    "app_name": "talaria", "app_version": "0.9.5", "exit_code": 0,
                    "pinned": false, "pin_reasons": [], "dropped_events": 0, "event_count": seq,
                    "first_error_seq": null, "marks": []
                })
                .to_string(),
            )
            .unwrap();
        };

        // Flight A: separate rows (tool.start info + rpc error).
        write_rows(
            ID,
            vec![
                ("wire.ws.inbound", "info", json!({"frame": tool_start})),
                ("wire.ws.inbound", "error", json!({"frame": rpc_err})),
            ],
        );
        // Flight B: single batch row marked Severity::Error by recorder because of the error reply.
        write_rows(
            OTHER,
            vec![(
                "wire.ws.inbound",
                "error",
                json!({"frame_type": "batch", "frame": [tool_start, rpc_err]}),
            )],
        );

        let diff = json_run(root.path(), &["diff", ID, OTHER, "--json"]);
        assert_eq!(diff["flight_a"]["errors"], 1);
        assert_eq!(diff["flight_b"]["errors"], 1);
        assert_eq!(diff["deltas"]["errors"], 0);
        assert!(
            diff["first_divergence"].is_null(),
            "batch error tainted successful sibling tool.start: {diff}"
        );

        // Flight C: unattributed row-level error (no failing frame in batch) counts once as its
        // own step without tainting the successful tool.start step.
        write_rows(
            id_c,
            vec![(
                "wire.ws.inbound",
                "error",
                json!({"frame_type": "batch", "frame": [tool_start]}),
            )],
        );
        let unattr = json_run(root.path(), &["diff", ID, id_c, "--json"]);
        assert_eq!(unattr["flight_b"]["errors"], 1);
        assert!(
            unattr["first_divergence"].is_null(),
            "unattributed row error should emit one wire.ws.inbound error step after tool.start: {unattr}"
        );
    }

    #[test]
    fn scrubbed_fallback_drops_unknown_vocabulary() {
        let root = TempDir::new().unwrap();
        let id_c = "00000000000000000000000000000003";

        let write_scrubbed_rows = |id: &str, rows: Vec<Value>| {
            let dir = root.path().join(id);
            fs::create_dir_all(&dir).unwrap();
            let mut file = File::create(dir.join("events.jsonl")).unwrap();
            let count = rows.len() as u64;
            for r in rows {
                writeln!(file, "{r}").unwrap();
            }
            fs::write(
                dir.join("manifest.json"),
                json!({
                    "schema_version": 1, "flight_id": id, "command": "talaria", "mode": "full",
                    "started_at_ms": 1000, "ended_at_ms": 1000 + count, "terminal": {"cols": 80, "rows": 24},
                    "app_name": "talaria", "app_version": "0.9.5", "exit_code": 0,
                    "pinned": false, "pin_reasons": [], "dropped_events": 0, "event_count": count,
                    "first_error_seq": null, "marks": []
                })
                .to_string(),
            )
            .unwrap();
        };

        // Scrubbed rows (no notices/blob_refs) carrying free-form strings outside recorder vocabulary.
        write_scrubbed_rows(
            ID,
            vec![
                json!({
                    "seq": 1, "ts_ms": 1001, "event_name": "app.message", "severity": "info",
                    "attrs": {
                        "message_kind": "tool.start",
                        "action": "freeform-action-alpha",
                        "reason": "startup",
                        "overlay": "freeform-overlay-alpha",
                        "error_kind": "freeform-error-alpha"
                    },
                    "effects": ["freeform-effect-alpha"], "errors": []
                }),
                json!({
                    "seq": 2, "ts_ms": 1002, "event_name": "custom.freeform.alpha", "severity": "info",
                    "attrs": {"message_kind": "freeform-kind-alpha", "reason": "heartbeat_timeout"},
                    "effects": [], "errors": []
                }),
            ],
        );
        write_scrubbed_rows(
            OTHER,
            vec![
                json!({
                    "seq": 1, "ts_ms": 1001, "event_name": "app.message", "severity": "info",
                    "attrs": {
                        "message_kind": "tool.start",
                        "action": "freeform-action-beta",
                        "reason": "resize",
                        "overlay": "freeform-overlay-beta",
                        "error_kind": "freeform-error-beta"
                    },
                    "effects": ["freeform-effect-beta"], "errors": []
                }),
                json!({
                    "seq": 2, "ts_ms": 1002, "event_name": "custom.freeform.beta", "severity": "info",
                    "attrs": {"message_kind": "freeform-kind-beta", "reason": "normal_exit"},
                    "effects": [], "errors": []
                }),
            ],
        );
        write_scrubbed_rows(
            id_c,
            vec![
                json!({
                    "seq": 1, "ts_ms": 1001, "event_name": "app.message", "severity": "info",
                    "attrs": {"message_kind": "thinking.delta"},
                    "effects": [], "errors": []
                }),
                json!({
                    "seq": 2, "ts_ms": 1002, "event_name": "custom.freeform.gamma", "severity": "info",
                    "attrs": {},
                    "effects": [], "errors": []
                }),
            ],
        );

        let diff_json = json_run(root.path(), &["diff", ID, OTHER, "--json"]);
        let diff_md = String::from_utf8(run(root.path(), &["diff", ID, OTHER])).unwrap();
        assert!(
            diff_json["first_divergence"].is_null(),
            "free-form scrubbed values must be dropped before comparison: {diff_json}"
        );
        for leaked in [
            "freeform-action-alpha",
            "freeform-action-beta",
            "freeform-overlay-alpha",
            "freeform-error-alpha",
            "freeform-effect-alpha",
            "freeform-kind-alpha",
            "custom.freeform.alpha",
            "custom.freeform.beta",
        ] {
            assert!(!diff_json.to_string().contains(leaked), "leaked {leaked}");
            assert!(!diff_md.contains(leaked), "leaked {leaked} in markdown");
        }

        // Valid allowlisted vocabulary (tool.start vs thinking.delta) is still preserved.
        let valid_diff = json_run(root.path(), &["diff", ID, id_c, "--json"]);
        assert_eq!(
            valid_diff["first_divergence"]["a"]["message_kind"],
            "tool.start"
        );
        assert_eq!(
            valid_diff["first_divergence"]["b"]["message_kind"],
            "thinking.delta"
        );
    }
}

/// Watching a recording, and cutting a part out of it.
mod screens {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    const LIMIT: Duration = Duration::from_secs(15);
    const STARTED: u64 = 1_700_000_000_000;

    /// A recorded session of one minute: it scrolls, is hidden while something is typed, changes
    /// its size, and has an error, an approval, a bookmark and a long pause.
    struct Session {
        root: TempDir,
        out: TempDir,
    }

    fn frame(rows: &[(u16, &str)]) -> String {
        let mut text = String::from("\x1b[2J");
        for (row, line) in rows {
            text.push_str(&format!("\x1b[{row};1H{line}"));
        }
        text
    }

    impl Session {
        fn new() -> Self {
            let this = Self {
                root: TempDir::new().unwrap(),
                out: TempDir::new().unwrap(),
            };
            let records = [
                (500, "o", frame(&[(1, "Welcome"), (6, "> draft box")])),
                (1_000, "o", frame(&[(1, "[redacted]")])),
                (2_000, "o", frame(&[(1, "You asked"), (6, "> draft box")])),
                (
                    2_500,
                    "o",
                    "\x1b[6;1H\r\nscrolled past\r\nfinished row".to_owned()
                        + &frame(&[
                            (2, "scrolled past"),
                            (3, "finished row"),
                            (6, "> draft box"),
                        ]),
                ),
                (
                    3_000,
                    "m",
                    "look here, a note that is quite long and stays whole".to_owned(),
                ),
                (
                    30_000,
                    "o",
                    frame(&[(2, "It failed: no such file"), (6, "> draft box")]),
                ),
                (31_000, "r", "60x10".to_owned()),
                (
                    31_010,
                    "o",
                    frame(&[(1, "May I run this?"), (10, "> a wider draft box")]),
                ),
                (
                    40_000,
                    "o",
                    "\x1b]0;title\x07\x1b[2J\x1b[1;1H\x1b[31mGoodbye".to_owned(),
                ),
                (60_000, "x", "0".to_owned()),
            ];
            seed(this.root.path(), ID, false);
            this.record(&records);
            let approval = json!({"jsonrpc":"2.0","method":"event",
                "params":{"type":"approval.request","session_id":"s","seq":4,"replay_epoch":"e"}});
            let events = [
                (
                    1,
                    2_900,
                    "turn.started",
                    "info",
                    json!({"turn_id":"turn-a"}),
                ),
                (
                    2,
                    3_000,
                    "user.mark",
                    "info",
                    json!({"note":"look here, a note that is quite long and stays whole"}),
                ),
                (
                    3,
                    29_990,
                    "app.notice",
                    "error",
                    json!({"message":"no such file","turn_id":"turn-a"}),
                ),
                (
                    4,
                    31_005,
                    "wire.ws.inbound",
                    "info",
                    json!({"frame":approval}),
                ),
                (
                    5,
                    39_990,
                    "turn.settled",
                    "info",
                    json!({"turn_id":"turn-a"}),
                ),
            ];
            let mut file = File::create(this.dir().join("events.jsonl")).unwrap();
            for (seq, at, name, severity, attrs) in events {
                let mut event = row(seq, name, None, attrs);
                event["ts_ms"] = json!(STARTED + at);
                event["severity"] = json!(severity);
                writeln!(file, "{event}").unwrap();
            }
            this
        }

        fn dir(&self) -> PathBuf {
            self.root.path().join(ID)
        }

        fn record(&self, records: &[(u64, &str, String)]) {
            let mut manifest: Value =
                serde_json::from_reader(File::open(self.dir().join("manifest.json")).unwrap())
                    .unwrap();
            manifest["started_at_ms"] = json!(STARTED);
            manifest["ended_at_ms"] = json!(STARTED + 60_000);
            manifest["first_error_seq"] = json!(3);
            manifest["marks"] = json!([2]);
            manifest["terminal"] = json!({"cols":40,"rows":6});
            fs::write(self.dir().join("manifest.json"), manifest.to_string()).unwrap();
            let mut cast = File::create(self.dir().join("terminal.cast")).unwrap();
            let header = json!({"version":3,"term":{"cols":40,"rows":6},"timestamp":STARTED/1000});
            writeln!(cast, "{header}").unwrap();
            let mut last = 0;
            for (at, kind, data) in records {
                writeln!(cast, "{}", json!([(at - last) as f64 / 1000.0, kind, data])).unwrap();
                last = *at;
            }
        }

        fn replay(&self, args: &[&str], rows: u16, cols: u16) -> fork_terminal::Terminal {
            let mut all = vec!["flight", "replay"];
            all.extend_from_slice(args);
            fork_terminal::Launch::new(self.out.path())
                .args(&all)
                .env("TALARIA_FLIGHT_DIR", self.root.path().to_str().unwrap())
                .size(rows, cols)
                .spawn()
        }

        fn clip(&self, args: &[&str]) -> (Output, Vec<Value>) {
            let path = self.out.path().join("part.cast");
            let _ = fs::remove_file(&path);
            let output = command(self.root.path())
                .args(["clip", ID, "--yes", "--out"])
                .arg(&path)
                .args(args)
                .output()
                .unwrap();
            let rows = fs::read_to_string(&path)
                .unwrap_or_default()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            (output, rows)
        }
    }

    /// The played screen without its last line, and that line.
    fn shown(terminal: &fork_terminal::Terminal) -> (Vec<String>, String) {
        terminal.settle();
        let screen = terminal.screen();
        let (_, cols) = screen.size();
        let mut rows: Vec<String> = screen
            .rows(0, cols)
            .map(|row| row.trim_end().to_owned())
            .collect();
        let line = rows.pop().unwrap();
        while rows.last().is_some_and(String::is_empty) {
            rows.pop();
        }
        (rows, line)
    }

    fn quit(mut terminal: fork_terminal::Terminal, keys: &str, code: u32) {
        terminal.type_keys(keys);
        let screen = terminal.finish(LIMIT);
        assert_eq!(screen.exit_code, Some(code), "{}", screen.text);
        assert!(fork_terminal::cooked_mode(&screen.termios));
    }

    #[test]
    fn replay_steps_pauses_jumps_and_says_when_there_is_nothing_more() {
        let session = Session::new();
        let mut terminal = session.replay(&[ID], 12, 130);
        assert!(terminal.wait_for_text("Welcome", LIMIT));
        terminal.type_keys(" ");
        assert!(terminal.wait_for_text("paused", LIMIT));
        let (rows, line) = shown(&terminal);
        assert_eq!(rows, ["Welcome", "", "", "", "", "> draft box"]);
        for part in ["/ 1:00.0", "1x", "space play", "step", "speed", "q quit"] {
            assert!(line.contains(part), "{line}");
        }
        terminal.type_keys("\x1b[C");
        assert!(terminal.wait_for_text("hidden while typing", LIMIT));
        terminal.type_keys("\x1b[C\x1b[C");
        assert!(terminal.wait_for_text("finished row", LIMIT));
        let (rows, line) = shown(&terminal);
        assert_eq!(
            rows,
            ["", "scrolled past", "finished row", "", "", "> draft box"]
        );
        assert!(line.contains("0:02.5"), "{line}");
        terminal.type_keys("\x1b[D");
        assert!(terminal.wait_for_text("You asked", LIMIT));
        terminal.type_keys("m");
        assert!(terminal.wait_for_text("Mark: look here", LIMIT));
        terminal.type_keys("e");
        assert!(terminal.wait_for_text("It failed: no such file", LIMIT));
        let (_, line) = shown(&terminal);
        assert!(line.contains("0:30.0") && line.contains("paused"), "{line}");
        terminal.type_keys("a");
        assert!(terminal.wait_for_text("May I run this?", LIMIT));
        let (rows, _) = shown(&terminal);
        assert_eq!(rows.len(), 10);
        assert_eq!(rows[9], "> a wider draft box");
        for (key, says) in [
            ("a", "There is no further approval."),
            ("e", "There is no further error."),
            ("m", "There is no further mark."),
        ] {
            terminal.type_keys(key);
            assert!(terminal.wait_for_text(says, LIMIT), "{says}");
        }
        terminal.type_keys("+");
        assert!(terminal.wait_for_text("2x", LIMIT));
        terminal.type_keys(" ");
        assert!(terminal.wait_for_text("A pause of 8.9 s is shortened.", LIMIT));
        assert!(terminal.wait_for_text("Goodbye", LIMIT));
        assert!(terminal.wait_for_text("This is the end of the recording.", LIMIT));
        let raw = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
        assert!(!raw.contains("title") && !raw.contains("\x1b[31m"));
        quit(terminal, "q", 0);
    }

    #[test]
    fn replay_starts_at_a_time_an_error_or_a_mark_with_the_whole_screen_of_then() {
        let session = Session::new();
        let finished = ["", "scrolled past", "finished row", "", "", "> draft box"].as_slice();
        let failed = ["", "It failed: no such file", "", "", "", "> draft box"].as_slice();
        for (args, wanted) in [
            (["--at", "2.6"].as_slice(), finished),
            (&["--at=2900ms"], finished),
            (&["--at", "1700000002700"], finished),
            (&["--mark"], finished),
            (&["--around-mark=1"], finished),
            (&["--at-seq", "1"], finished),
            (&["--error"], failed),
            (&["--around-error"], failed),
            (&["--at", "0:30"], failed),
            (&["--at-seq", "3"], failed),
        ] {
            let mut all = vec![ID];
            all.extend_from_slice(args);
            let mut terminal = session.replay(&all, 12, 100);
            let text = wanted.iter().find(|row| !row.is_empty()).unwrap();
            assert!(terminal.wait_for_text(text, LIMIT), "{args:?}");
            terminal.type_keys(" ");
            assert_eq!(shown(&terminal).0, wanted, "{args:?}");
            quit(terminal, "\x1b", 0);
        }
        for (args, says) in [
            (["--mark", "9"].as_slice(), "no mark 9"),
            (&["--at-seq", "99"], "no event 99"),
            (&["--at-turn", "none"], "no turn none"),
        ] {
            let output = command(session.root.path())
                .args(["replay", ID])
                .args(args)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(1), "{args:?}");
            assert!(String::from_utf8_lossy(&output.stderr).contains(says));
        }
    }

    #[test]
    fn replay_shows_the_top_left_part_in_a_small_window_and_follows_its_size() {
        let session = Session::new();
        let mut terminal = session.replay(&[ID, "--error"], 4, 12);
        assert!(terminal.wait_for_text("It failed", LIMIT));
        terminal.type_keys(" ");
        assert_eq!(shown(&terminal).0, ["", "It failed: n"]);
        terminal.resize(8, 60);
        assert!(terminal.wait_for_text("> draft box", LIMIT));
        let (rows, line) = shown(&terminal);
        assert_eq!(rows[1], "It failed: no such file");
        assert!(line.contains("0:30.0") && line.contains("q quit"), "{line}");
        terminal.resize(1, 60);
        terminal.settle();
        assert!(shown(&terminal).1.contains("0:30.0"));
        quit(terminal, "q", 0);
    }

    #[test]
    fn every_way_out_of_replay_leaves_the_terminal_as_it_was() {
        let session = Session::new();
        let binary = env!("CARGO_BIN_EXE_talaria");
        for (end, status) in [
            ("q", 0),
            ("\x1b", 0),
            ("\x03", 0),
            ("-TERM", 143),
            ("-HUP", 129),
            ("-INT", 130),
        ] {
            let script = format!(
                "for n in 1 2 3 4 5 6 7 8 9; do echo before $n; done; '{binary}' flight replay {ID}; echo status $?; sleep 1"
            );
            let mut terminal = fork_terminal::Launch::new(session.out.path())
                .script(&script)
                .env("TALARIA_FLIGHT_DIR", session.root.path().to_str().unwrap())
                .size(6, 60)
                .spawn();
            assert!(terminal.wait_for_text("Welcome", LIMIT));
            assert!(terminal.screen().alternate_screen());
            if let Some(signal) = end.strip_prefix('-') {
                let player = terminal.children_of(terminal.pid());
                assert_eq!(player.len(), 1);
                fork_terminal::signal(player[0], &format!("-{signal}"));
            } else {
                terminal.type_keys(end);
            }
            assert!(
                terminal.wait_for_text(&format!("status {status}"), LIMIT),
                "{end:?}: {}",
                terminal.screen_text()
            );
            let screen = terminal.screen();
            assert!(
                !screen.alternate_screen() && !screen.hide_cursor(),
                "{end:?}"
            );
            let mut wanted: Vec<String> = (1..=9).map(|n| format!("before {n}")).collect();
            wanted.push(format!("status {status}"));
            let mut held = terminal.history_and_screen();
            while held.last().is_some_and(String::is_empty) {
                held.pop();
            }
            assert_eq!(held, wanted, "{end:?}");
            assert!(fork_terminal::cooked_mode(&terminal.finish(LIMIT).termios));
        }
    }

    #[test]
    fn replay_reports_missing_cast_for_metadata_flight_with_exit_1() {
        let session = Session::new();
        let refused = |args: &[&str], home: Option<&Path>| {
            let mut cmd = command(session.root.path());
            if let Some(home) = home {
                cmd.env("HOME", home);
            }
            let output = cmd.args(args).output().unwrap();
            (
                output.status.code(),
                String::from_utf8(output.stderr).unwrap(),
            )
        };
        // A good recording, but no terminal.
        let (code, says) = refused(&["replay", ID], None);
        assert_eq!(code, Some(2));
        assert_eq!(says.lines().count(), 1);
        assert!(says.contains("needs a terminal"), "{says}");

        fs::remove_file(session.dir().join("terminal.cast")).unwrap();
        let (code, says) = refused(&["replay", ID], None);
        assert_eq!(code, Some(1));
        assert!(
            says.contains("cast = false") && says.contains("older Talaria"),
            "{says}"
        );
        let home = TempDir::new().unwrap();
        write_config(home.path(), "[flight]\ncast = false\n");
        let (code, says) = refused(&["replay", "--last"], Some(home.path()));
        assert_eq!(code, Some(1));
        assert!(says.contains("is turned off"), "{says}");

        let path = session.dir().join("manifest.json");
        let mut manifest: Value = serde_json::from_reader(File::open(&path).unwrap()).unwrap();
        manifest["mode"] = json!("metadata");
        fs::write(&path, manifest.to_string()).unwrap();
        let (code, says) = refused(&["replay", ID], None);
        assert_eq!(code, Some(1));
        assert!(says.contains("metadata only"), "{says}");
        let clip = session.out.path().join("none.cast");
        let (code, says) = refused(
            &["clip", ID, "--yes", "--out", clip.to_str().unwrap()],
            None,
        );
        assert_eq!(code, Some(1));
        assert!(says.contains("metadata only") && !clip.exists(), "{says}");

        fs::write(
            session.dir().join("terminal.cast"),
            "{\"version\":3,\"term\":{\"cols\":40,\"rows\":8}}\n[1.0,\"x\",\"0\"]\n",
        )
        .unwrap();
        let (code, says) = refused(&["replay", ID], None);
        assert_eq!(code, Some(1));
        assert!(says.contains("holds no screens"), "{says}");

        fs::remove_dir_all(session.dir()).unwrap();
        write_config(home.path(), "[flight]\nmode = 'off'\n");
        let (code, says) = refused(&["replay"], Some(home.path()));
        assert_eq!(code, Some(1));
        assert!(says.contains("turned off"), "{says}");
        let (code, says) = refused(&["replay", "no-such-thing"], None);
        assert_eq!(code, Some(1));
        assert!(says.contains("no-such-thing"), "{says}");
    }

    #[test]
    fn a_damaged_recording_plays_up_to_the_damage_and_says_so() {
        for (damage, says) in [
            ("[0.5,\"o\",\"half a li", "cut off here"),
            ("}{\n[0.5,\"o\",\"never shown\"]\n", "damaged here"),
        ] {
            let session = Session::new();
            session.record(&[(100, "o", frame(&[(1, "Still good")]))]);
            fs::remove_file(session.dir().join("events.jsonl")).unwrap();
            OpenOptions::new()
                .append(true)
                .open(session.dir().join("terminal.cast"))
                .unwrap()
                .write_all(damage.as_bytes())
                .unwrap();
            let mut terminal = session.replay(&[ID], 10, 100);
            assert!(
                terminal.wait_for_text(says, LIMIT),
                "{}",
                terminal.screen_text()
            );
            assert_eq!(shown(&terminal).0, ["Still good"]);
            quit(terminal, "q", 0);
            let (output, rows) = session.clip(&[]);
            assert!(output.status.success());
            assert!(String::from_utf8_lossy(&output.stdout).contains("damaged"));
            // The header, the empty screen it began with and the one that was drawn.
            assert_eq!(rows.len(), 3);
        }
    }

    #[test]
    fn an_older_recording_keeps_the_finished_rows_above_the_input_area() {
        let session = Session::new();
        let live = |text: &str| frame(&[(4, "\u{256d} Message"), (5, text), (6, "\u{2570}")]);
        session.record(&[
            (100, "o", "\x1b[6;1H\r\nfirst\r\nsecond".to_owned()),
            (100, "o", live("> one")),
            (5_000, "o", "\x1b[6;1H\r\nIt failed".to_owned()),
            (30_000, "o", live("> two")),
        ]);
        for (at, wanted) in [
            (
                "0.2",
                [
                    "first",
                    "second",
                    "",
                    "\u{256d} Message",
                    "> one",
                    "\u{2570}",
                ],
            ),
            (
                "6",
                [
                    "second",
                    "It failed",
                    "",
                    "\u{256d} Message",
                    "> one",
                    "\u{2570}",
                ],
            ),
            (
                "30",
                [
                    "second",
                    "It failed",
                    "",
                    "\u{256d} Message",
                    "> two",
                    "\u{2570}",
                ],
            ),
        ] {
            let mut terminal = session.replay(&[ID, "--at", at], 10, 60);
            assert!(terminal.wait_for_text(wanted[4], LIMIT));
            terminal.type_keys(" ");
            assert!(terminal.wait_for_text("paused", LIMIT));
            assert_eq!(shown(&terminal).0, wanted, "{at}");
            quit(terminal, "q", 0);
        }
        let (output, rows) = session.clip(&["--from", "6"]);
        let preview = String::from_utf8(output.stdout).unwrap();
        assert!(preview.contains("  second\n  It failed\n"), "{preview}");
        assert!(rows[1][2].as_str().unwrap().contains("It failed"));
    }

    #[test]
    fn clip_writes_a_part_that_begins_with_the_whole_screen_and_plays_alone() {
        let session = Session::new();
        let (output, rows) = session.clip(&["--around-error", "--before", "2", "--after", "1.5s"]);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            (&rows[0]["version"], &rows[0]["width"], &rows[0]["height"]),
            (&json!(2), &json!(40), &json!(6))
        );
        assert_eq!(rows[1][0], 0.0);
        assert!(rows[1][2].as_str().unwrap().contains("scrolled past"));
        let kinds: Vec<(f64, &str)> = rows[1..]
            .iter()
            .map(|row| (row[0].as_f64().unwrap(), row[1].as_str().unwrap()))
            .collect();
        assert_eq!(
            kinds,
            [
                (0.0, "o"),
                (2.0, "o"),
                (3.0, "r"),
                (3.0, "o"),
                (3.01, "o"),
                (3.5, "o")
            ]
        );
        let path = session.out.path().join("part.cast");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        // By its path, also from another folder, with the error and the approval in it.
        let mut terminal = session.replay(&["part.cast", "--error"], 12, 100);
        assert!(terminal.wait_for_text("It failed", LIMIT));
        terminal.type_keys(" ");
        assert_eq!(
            shown(&terminal).0,
            ["", "It failed: no such file", "", "", "", "> draft box"]
        );
        terminal.type_keys("a");
        assert!(terminal.wait_for_text("May I run this?", LIMIT));
        quit(terminal, "\x03", 0);
    }

    #[test]
    fn clip_takes_the_selections_of_the_other_flight_commands() {
        let session = Session::new();
        for (args, first, last) in [
            ([].as_slice(), 0.0, "Goodbye"),
            (&["--turn", "turn-a"], 0.0, "Goodbye"),
            (&["--from-seq", "2", "--to-seq", "3"], 0.0, "It failed"),
            (&["--from", "2", "--to", "0:03"], 0.0, "finished row"),
            (&["--to-ms", "1700000030000"], 0.0, "It failed"),
            (
                &["--at-mark", "--before", "1", "--after", "1"],
                0.0,
                "finished row",
            ),
        ] {
            let (output, rows) = session.clip(args);
            assert!(output.status.success(), "{args:?}: {output:?}");
            assert_eq!(rows[1][0], first);
            let end = rows.iter().rfind(|row| row[1] == "o").unwrap();
            assert!(end[2].as_str().unwrap().contains(last), "{args:?}: {end}");
        }
        for (args, says) in [
            (
                ["--from", "50", "--to", "40"].as_slice(),
                "begins after its end",
            ),
            (&["--from", "2:00"], "ends at 1:00.0"),
            (&["--error", "--turn", "turn-a"], "either a place"),
            (&["--before", "3"], "belong to a place"),
            (&["--turn", "none"], "no event"),
        ] {
            let (output, rows) = session.clip(args);
            assert_eq!(output.status.code(), Some(1), "{args:?}");
            assert!(rows.is_empty());
            let error = String::from_utf8_lossy(&output.stderr).into_owned();
            assert!(error.contains(says), "{args:?}: {error}");
        }
    }

    #[test]
    fn clip_preview_prints_lines_and_writes_nothing_without_yes() {
        let session = Session::new();
        let path = session.out.path().join("part.cast");
        for (answer, code) in [("no\r", 1), ("\r", 1), ("y\r", 1), ("yes\r", 0)] {
            let mut terminal = fork_terminal::Launch::new(session.out.path())
                .args(&["flight", "clip", ID, "--out", "part.cast"])
                .env("TALARIA_FLIGHT_DIR", session.root.path().to_str().unwrap())
                .size(60, 100)
                .spawn();
            assert!(terminal.wait_for_text("Type yes to write this clip:", LIMIT));
            let text = terminal.screen_text();
            for line in [
                "This clip lasts 1 min 0 s and has 10 frames, 40 columns by 6 rows at its start.",
                "Hidden while typing or showing something private: 1.",
                "  Welcome",
                "  > draft box",
                "  You asked",
                "  scrolled past",
                "  finished row",
                "  It failed: no such file",
                "  May I run this?",
                "  > a wider draft box",
                "  Goodbye",
                "  look here, a note that is quite long and stays whole",
                "Only credentials are removed.",
                "Nothing is uploaded.",
            ] {
                assert!(text.contains(line), "{line:?} is missing in\n{text}");
            }
            assert!(!path.exists());
            terminal.type_keys(answer);
            assert_eq!(terminal.wait_exit(LIMIT).code, Some(code), "{answer:?}");
            assert_eq!(path.exists(), code == 0);
        }
        // Whatever the file shows was in the preview.
        let (output, rows) = session.clip(&[]);
        let preview = String::from_utf8(output.stdout).unwrap();
        for row in rows.iter().filter(|row| row[1] == "o") {
            for piece in row[2].as_str().unwrap().split('\x1b') {
                let text = piece.trim_start_matches(|ch: char| "[0123456789;".contains(ch));
                for line in text.trim_start_matches(['H', 'J', 'K']).lines() {
                    assert!(preview.contains(line.trim_end()), "{line:?}");
                }
            }
        }
    }

    #[test]
    fn clip_refuses_non_tty_without_yes_with_exit_2() {
        let session = Session::new();
        let path = session.out.path().join("part.cast");
        let output = command(session.root.path())
            .args(["clip", ID, "--out"])
            .arg(&path)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("--yes"));
        assert!(!path.exists());
    }

    #[test]
    fn clip_refuses_inside_store_and_existing_output() {
        let session = Session::new();
        let before = store_snapshot(session.root.path());
        let taken = session.out.path().join("taken.cast");
        fs::write(&taken, "keep this").unwrap();
        let link = session.out.path().join("link.cast");
        std::os::unix::fs::symlink(session.out.path().join("nowhere"), &link).unwrap();
        for (path, says) in [
            (session.dir().join("part.cast"), "outside the flight store"),
            (
                session.root.path().join("part.cast"),
                "outside the flight store",
            ),
            (
                session.dir().join("terminal.cast"),
                "outside the flight store",
            ),
            (taken.clone(), "already exists"),
            (link, "already exists"),
        ] {
            let output = command(session.root.path())
                .args(["clip", ID, "--yes", "--out"])
                .arg(&path)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(1), "{path:?}");
            let error = String::from_utf8_lossy(&output.stderr).into_owned();
            assert!(error.contains(says), "{path:?}: {error}");
        }
        assert_eq!(fs::read_to_string(&taken).unwrap(), "keep this");
        assert!(!session.out.path().join("nowhere").exists());
        assert_eq!(before, store_snapshot(session.root.path()));
    }
}
