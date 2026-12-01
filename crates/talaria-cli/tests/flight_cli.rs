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
    cmd.env("TALARIA_FLIGHT_DIR", root).arg("flight");
    cmd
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
        BTreeSet::from([
            "iana-time-zone-haiku",
            "psm",
            "ring",
            "rquickjs-sys",
            "stacker"
        ])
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

fn inventory(path: &Path, result: &mut Vec<(PathBuf, SystemTime, u64)>) {
    let meta = path.metadata().unwrap();
    result.push((path.to_owned(), meta.modified().unwrap(), meta.len()));
    if meta.is_dir() {
        for entry in path.read_dir().unwrap() {
            inventory(&entry.unwrap().path(), result);
        }
    }
    result.sort();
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
    let mut before = vec![];
    inventory(root.path(), &mut before);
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
    let mut after = vec![];
    inventory(root.path(), &mut after);
    assert_eq!(before, after);
}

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
