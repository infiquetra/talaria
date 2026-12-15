//! `talaria usage` through the binary: the gateway's account and totals, the local workflow
//! runs, and what is left when a part of that cannot be read.

use crate::support;

use crate::capabilities_fixture;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use capabilities_fixture::mock_gateway::{StandaloneGateway, list_row};
use serde_json::{Value, json};

const LIVE_SESSION: &str = "local-0a11ce0000000000000000000000000000000000000000000000000000000000";
const DAY_MS: i64 = 86_400_000;
/// A value only the dashboard's reply carries, in a key this client does not read.
const BODY_MARK: &str = "body-only-mark-7f3a91";

fn now_ms() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

fn usage(home: &Path, args: &[&str]) -> Output {
    let mut all = vec!["usage"];
    all.extend_from_slice(args);
    let mut command = support::talaria(&all, home);
    command
        .env("TALARIA_CONFIG_DIR", home.join("config"))
        .env("TALARIA_RUNS_DIR", home.join("runs"))
        .env("TALARIA_FLIGHT_DIR", home.join("flights"));
    support::captured(command, Duration::from_secs(30))
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("stdout is UTF-8")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("stderr is UTF-8")
}

fn report(output: &Output) -> Value {
    serde_json::from_str(&stdout(output)).unwrap_or_else(|error| {
        panic!(
            "stdout is not one JSON document ({error}): {}{}",
            stdout(output),
            stderr(output)
        )
    })
}

/// One finished workflow run in `<home>/runs`, as the runner leaves it. `usage` is the usage
/// of its one settled turn; `None` leaves the run without a settled turn.
fn run_folder(home: &Path, id: &str, name: &str, started_at_ms: i64, usage: Option<Value>) {
    let calls: Vec<Value> = usage.into_iter().collect();
    run_folder_of_calls(home, id, name, started_at_ms, &calls);
}

/// A finished run with one agent call for each of `calls`: the usage of that call's one
/// settled turn.
fn run_folder_of_calls(home: &Path, id: &str, name: &str, started_at_ms: i64, calls: &[Value]) {
    let dir = home.join("runs").join(id);
    fs::create_dir_all(&dir).unwrap();
    let script = "b".repeat(64);
    let manifest = json!({
        "v": 1, "run_id": id, "created_at_ms": started_at_ms,
        "workflow": {"name": name, "script_sha256": script},
        "args": null, "started_at_ms": started_at_ms, "seed": 7, "profile": "fixture",
        "on_unknown": "wait", "talaria_version": "0.7.0", "hermes": {}, "roster": {},
        "approval_policy": {}
    });
    fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    let mut records = vec![json!({"t": "run_started", "run_id": id, "script_sha256": script})];
    // A run always intends its first call, settled or not.
    for index in 0..calls.len().max(1) {
        let key = format!("{:x}", index + 10).repeat(32);
        records.push(json!({"t": "call_intent", "key": key, "attempt": 0,
            "call_id": {"digest": "1".repeat(64), "occurrence": index}, "label": "review",
            "phase": null, "workflow_path": [],
            "launch": {"profile": "fixture", "model": "model", "toolsets": [], "skills": []},
            "request_id": format!("wf:fixture:{key}")}));
        if let Some(usage) = calls.get(index) {
            records.push(
                json!({"t": "turn_settled", "key": key, "attempt": 0, "turn": 0,
                "admission_id": format!("admission-{index}"), "outcome": "completed",
                "final_text": "ok", "result_meta": {}, "usage": usage}),
            );
            records.push(json!({"t": "call_finished", "key": key, "attempt": 0,
                "outcome": {"kind": "completed", "value": "ok"}, "turns": 1}));
        }
    }
    records.push(json!({"t": "run_finished", "outcome": "completed",
        "summary": {"completed": 0, "failed": 0, "skipped": 0, "parked": 0, "unfinished": 0}}));
    let mut journal = String::new();
    for (index, mut record) in records.into_iter().enumerate() {
        record["v"] = json!(1);
        record["seq"] = json!(index + 1);
        record["at_ms"] = json!(index);
        journal.push_str(&record.to_string());
        journal.push('\n');
    }
    fs::write(dir.join("journal.jsonl"), journal).unwrap();
}

/// Three runs: one with a recorded cost, one that spent tokens with no usable cost, and one
/// from before a 30-day window.
fn three_runs(home: &Path) {
    let now = now_ms();
    run_folder(
        home,
        "00000000000000000000000003",
        "review-branch",
        now - 3_600_000,
        Some(json!({"total_tokens": 1200,
            "session_cost": {"cost_status": "estimated", "estimated_cost_usd": 0.42}})),
    );
    run_folder(
        home,
        "00000000000000000000000002",
        "attempts",
        now - 2 * DAY_MS,
        Some(json!({"total_tokens": 800,
            "session_cost": {"cost_status": "unknown", "estimated_cost_usd": 0.0}})),
    );
    run_folder(
        home,
        "00000000000000000000000001",
        "old-run",
        now - 40 * DAY_MS,
        Some(json!({"total_tokens": 50000,
            "session_cost": {"cost_status": "estimated", "estimated_cost_usd": 9.0}})),
    );
}

/// The reply of Hermes's `GET /api/analytics/usage`: a cost nobody recorded arrives as zero.
fn dashboard() -> Value {
    json!({
        "daily": [
            {"day": "2026-12-13", "input_tokens": 1000, "output_tokens": 200,
                "cache_read_tokens": 50, "reasoning_tokens": 0, "estimated_cost": 0.25,
                "actual_cost": 0, "sessions": 2, "api_calls": 9},
            {"day": "2026-12-14", "input_tokens": 3000, "output_tokens": 400,
                "cache_read_tokens": 0, "reasoning_tokens": 0, "estimated_cost": 0,
                "actual_cost": 0, "sessions": 1, "api_calls": 4}
        ],
        "by_model": [
            {"model": "model-a", "billing_provider": "provider-a", "input_tokens": 1000,
                "output_tokens": 200, "estimated_cost": 0.25, "actual_cost": 0,
                "sessions": 2, "api_calls": 9},
            {"model": "model-b", "billing_provider": "provider-b", "input_tokens": 3000,
                "output_tokens": 400, "estimated_cost": 0, "actual_cost": 1.5,
                "sessions": 1, "api_calls": 4}
        ],
        "by_task": [],
        "totals": {"total_input": 4000, "total_output": 600, "total_cache_read": 50,
            "total_reasoning": 0, "total_estimated_cost": 0.25, "total_actual_cost": 0,
            "total_sessions": 3, "total_api_calls": 13},
        "period_days": 30,
        "skills": {"private_marker": BODY_MARK},
        "tools": []
    })
}

fn account() -> Value {
    json!({
        "lines": ["Plan limits", "5-hour session: 42% used, resets in 2h"],
        "nous_lines": [],
        "nous_route": false
    })
}

/// A gateway with one open session and an account answer for each of `asks` runs.
fn gateway(home: &Path, asks: usize) -> StandaloneGateway {
    let gateway = StandaloneGateway::start(home);
    gateway.set_list_rows(
        "live",
        vec![list_row(
            LIVE_SESSION,
            "Open work",
            Some(1.0),
            Some("model-a"),
            3,
            false,
        )],
    );
    for _ in 0..asks {
        gateway.push_method_result("session.account_usage", account());
    }
    gateway
}

fn dashboard_paths(gateway: &StandaloneGateway) -> Vec<String> {
    gateway
        .configure_rest_requests()
        .into_iter()
        .map(|(method, path, _)| format!("{method} {path}"))
        .filter(|line| line.contains("/api/analytics/"))
        .collect()
}

fn flight_dir(home: &Path) -> PathBuf {
    let dirs: Vec<_> = fs::read_dir(home.join("flights"))
        .expect("flight root")
        .map(Result::unwrap)
        .filter(|entry| entry.file_type().unwrap().is_dir())
        .map(|entry| entry.path())
        .collect();
    assert_eq!(dirs.len(), 1, "{dirs:?}");
    dirs.into_iter().next().unwrap()
}

/// Every file of a recording, as bytes, with its path.
fn flight_files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(next).unwrap().map(Result::unwrap) {
            if entry.file_type().unwrap().is_dir() {
                pending.push(entry.path());
            } else {
                files.push((entry.path(), fs::read(entry.path()).unwrap()));
            }
        }
    }
    files
}

/// The keys of a JSON value at every level; an array is described by its first row.
fn shape(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), shape(value)))
                .collect(),
        ),
        Value::Array(rows) => rows.first().map_or(json!([]), |row| json!([shape(row)])),
        _ => json!("leaf"),
    }
}

/// The example object on the format's page.
fn documented_example() -> Value {
    let page = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/formats/usage-report-v1.md");
    let text = fs::read_to_string(page).expect("the format page");
    let (_, rest) = text.split_once("```json\n").expect("a JSON example");
    let (example, _) = rest.split_once("\n```").expect("the example's end");
    serde_json::from_str(example).expect("the example is JSON")
}

fn holds(bytes: &[u8], needle: &str) -> bool {
    bytes
        .windows(needle.len())
        .any(|part| part == needle.as_bytes())
}

#[test]
fn text_and_json_report_the_account_the_totals_and_the_workflow_runs() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    let gateway = gateway(home.path(), 2);
    gateway.configure_rest_route("GET", "/api/analytics/usage", |_| (200, dashboard()));

    let text = usage(home.path(), &["--profile", "fixture"]);
    assert_eq!(text.status.code(), Some(0), "{}", stderr(&text));
    assert_eq!(stderr(&text), "");
    let shown = stdout(&text);
    for expected in [
        "Usage for the last 30 days, profile fixture\n",
        "Account\n",
        "  Plan: Plus (healthy), renews Jul 1\n",
        "  plan: 30% used, $6.00 spent, $14.00 left of $20.00\n",
        "  Left to spend: $14.00\n",
        &format!("  Limits of the provider session {LIVE_SESSION} runs on:\n"),
        "    Plan limits\n",
        "    5-hour session: 42% used, resets in 2h\n",
        "Gateway totals from the dashboard, last 30 days\n",
        "  Tokens: 4,000 input, 600 output, 50 cache read, 0 reasoning\n",
        "  Sessions: 3, API calls: 13\n",
        "  Estimated cost: $0.25\n",
        // The dashboard sent an actual cost of zero beside 4,650 tokens.
        "  Actual cost: not recorded\n",
        "Workflow runs on this machine, last 30 days\n",
        "  2 runs, 2,000 tokens\n  Estimated cost: $0.42\n  Actual cost: not recorded\n  1 run has usage with no recorded cost\n",
        "Do not add the two.\n",
    ] {
        assert!(
            shown.contains(expected),
            "{expected:?} is missing from\n{shown}"
        );
    }
    let row = |needle: &str| {
        shown
            .lines()
            .find(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("no line with {needle:?} in\n{shown}"))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(
        row("model-b"),
        "model-b provider-b 3,000 400 1 not recorded $1.50"
    );
    assert_eq!(
        row("2026-12-14"),
        "2026-12-14 3,000 400 1 not recorded not recorded"
    );
    assert!(
        row("attempts").ends_with("attempts fixture completed 800 not recorded not recorded"),
        "{}",
        row("attempts")
    );
    assert!(
        row("review-branch").ends_with("review-branch fixture completed 1,200 $0.42 not recorded"),
        "{}",
        row("review-branch")
    );
    // The run from 40 days ago is outside the window, and no amount is a zero beside tokens.
    assert!(!shown.contains("old-run"), "{shown}");
    assert!(!shown.contains("$0.00"), "{shown}");
    assert!(!shown.contains(home.path().to_str().unwrap()), "{shown}");

    let json = usage(home.path(), &["--profile", "fixture", "--json"]);
    assert_eq!(json.status.code(), Some(0), "{}", stderr(&json));
    assert_eq!(stderr(&json), "");
    let value = report(&json);
    assert_eq!(value["format"], "talaria.usage.v1");
    assert_eq!(value["days"], 30);
    assert_eq!(
        value["target"],
        json!({"kind": "local", "profile": "fixture"})
    );
    // The page that documents the format shows this object's keys, level by level.
    assert_eq!(shape(&documented_example()), shape(&value));
    assert_eq!(
        value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [
            "days",
            "format",
            "gateway",
            "notes",
            "target",
            "workflow_runs"
        ]
    );
    let gateway_part = &value["gateway"];
    assert_eq!(gateway_part["available"], true);
    assert_eq!(gateway_part["unavailable_reason"], Value::Null);
    assert_eq!(gateway_part["plan"]["name"], "Plus");
    assert_eq!(gateway_part["plan"]["bars"][0]["percent_used"], 30);
    assert_eq!(gateway_part["account"]["session_id"], LIVE_SESSION);
    assert_eq!(
        gateway_part["account"]["lines"],
        json!(["Plan limits", "5-hour session: 42% used, resets in 2h"])
    );
    assert_eq!(gateway_part["account"]["balance"], Value::Null);
    let totals = &gateway_part["analytics"]["totals"];
    assert_eq!(totals["input_tokens"], 4000);
    assert_eq!(totals["estimated_cost_usd"], json!(0.25));
    assert_eq!(totals["actual_cost_usd"], Value::Null);
    assert_eq!(
        gateway_part["analytics"]["by_model"][1],
        json!({"model": "model-b", "provider": "provider-b", "input_tokens": 3000,
            "output_tokens": 400, "cache_read_tokens": null, "reasoning_tokens": null,
            "sessions": 1, "api_calls": 4, "estimated_cost_usd": null,
            "actual_cost_usd": 1.5})
    );
    assert_eq!(
        gateway_part["analytics"]["daily"][1]["estimated_cost_usd"],
        Value::Null
    );
    let runs = &value["workflow_runs"];
    assert_eq!(runs["available"], true);
    assert_eq!(
        runs["totals"],
        json!({"runs": 2, "tokens": 2000, "cache_read_tokens": 0,
            "estimated_cost_usd": 0.42, "actual_cost_usd": null,
            "runs_with_unrecorded_cost": 1})
    );
    assert_eq!(runs["unreadable_runs"], 0);
    assert_eq!(runs["runs"][0]["run_id"], "00000000000000000000000003");
    assert_eq!(runs["runs"][0]["estimated_cost_usd"], json!(0.42));
    assert_eq!(runs["runs"][0]["actual_cost_usd"], Value::Null);
    assert_eq!(runs["runs"][0]["calls_without_recorded_cost"], 0);
    assert_eq!(runs["runs"][1]["name"], "attempts");
    assert_eq!(runs["runs"][1]["tokens"], 800);
    assert_eq!(runs["runs"][1]["estimated_cost_usd"], Value::Null);
    assert_eq!(runs["runs"][1]["actual_cost_usd"], Value::Null);
    assert_eq!(runs["runs"][1]["calls_without_recorded_cost"], 1);
    assert_eq!(runs["runs"].as_array().unwrap().len(), 2);
    // The body's unread key reaches neither form.
    assert!(!stdout(&json).contains(BODY_MARK) && !shown.contains(BODY_MARK));

    // What was asked: the plan, one open session, its account, and one dashboard read each.
    for seen in gateway.requests("usage.bars") {
        assert_eq!(seen.params, json!({}));
    }
    assert_eq!(gateway.requests("usage.bars").len(), 2);
    for seen in gateway.requests("session.list") {
        assert_eq!(seen.params, json!({"scope": "live", "limit": 50}));
    }
    for seen in gateway.requests("session.account_usage") {
        assert_eq!(seen.params, json!({"session_id": LIVE_SESSION}));
    }
    assert_eq!(gateway.requests("session.account_usage").len(), 2);
    assert_eq!(
        dashboard_paths(&gateway),
        [
            "GET /api/analytics/usage?days=30",
            "GET /api/analytics/usage?days=30"
        ]
    );
    // A report changes nothing: no session is made, resumed or written to.
    for method in [
        "session.create",
        "session.resume",
        "prompt.submit",
        "session.mutate",
        "config.set",
    ] {
        assert!(gateway.requests(method).is_empty(), "{method} was called");
    }
    assert!(
        gateway.violations().is_empty(),
        "{:?}",
        gateway.violations()
    );

    // A window of 365 days takes in the older run, and the dashboard is asked for the same.
    gateway.push_method_result("session.account_usage", account());
    let year = usage(
        home.path(),
        &["--days", "365", "--profile", "fixture", "--json"],
    );
    assert_eq!(year.status.code(), Some(0), "{}", stderr(&year));
    let value = report(&year);
    assert_eq!(value["days"], 365);
    assert_eq!(value["workflow_runs"]["totals"]["runs"], 3);
    assert_eq!(value["workflow_runs"]["totals"]["tokens"], 52000);
    assert_eq!(
        dashboard_paths(&gateway).last().map(String::as_str),
        Some("GET /api/analytics/usage?days=365")
    );
}

#[test]
fn the_dashboard_totals_are_optional() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    let gateway = gateway(home.path(), 5);
    // No such route on this gateway's dashboard: the mock answers 404.
    gateway.enable_configure_rest();
    let missing = usage(home.path(), &["--profile", "fixture", "--json"]);
    assert_eq!(missing.status.code(), Some(0), "{}", stderr(&missing));
    assert_eq!(stderr(&missing), "");
    let value = report(&missing);
    assert_eq!(value["gateway"]["available"], true);
    assert_eq!(value["gateway"]["analytics"], Value::Null);
    assert_eq!(value["gateway"]["plan"]["name"], "Plus");
    assert_eq!(value["gateway"]["account"]["session_id"], LIVE_SESSION);
    assert_eq!(value["workflow_runs"]["totals"]["runs"], 2);
    assert_eq!(
        value["notes"],
        json!([
            "This gateway's dashboard does not offer usage totals, so token and cost totals are not shown."
        ])
    );
    assert_eq!(dashboard_paths(&gateway).len(), 1);
    let text = usage(home.path(), &["--profile", "fixture"]);
    assert_eq!(text.status.code(), Some(0), "{}", stderr(&text));
    let shown = stdout(&text);
    assert!(!shown.contains("Gateway totals"), "{shown}");
    assert!(
        shown.contains("  Plan: Plus (healthy), renews Jul 1\n"),
        "{shown}"
    );
    assert!(
        shown.contains("  This gateway's dashboard does not offer usage totals, so token and cost totals are not shown.\n"),
        "{shown}"
    );

    // A dashboard that fails, and one that answers with something else, cost only the totals.
    // The mock remembers the unanswered target with its query, so the route names it too.
    gateway.configure_rest_route("GET", "/api/analytics/usage?days=30", |_| {
        (
            500,
            json!({"detail": "database is locked at /srv/private/state.db"}),
        )
    });
    let failed = usage(home.path(), &["--profile", "fixture", "--json"]);
    assert_eq!(failed.status.code(), Some(0), "{}", stderr(&failed));
    let value = report(&failed);
    assert_eq!(value["gateway"]["analytics"], Value::Null);
    assert_eq!(
        value["notes"],
        json!(["The dashboard's usage totals could not be read (server error)."])
    );
    assert!(
        !stdout(&failed).contains("/srv/private"),
        "{}",
        stdout(&failed)
    );
    gateway.configure_rest_route("GET", "/api/analytics/usage?days=30", |_| {
        (200, json!(["usage"]))
    });
    let odd = usage(home.path(), &["--profile", "fixture", "--json"]);
    assert_eq!(odd.status.code(), Some(0), "{}", stderr(&odd));
    let value = report(&odd);
    assert_eq!(value["gateway"]["analytics"], Value::Null);
    assert_eq!(
        value["notes"],
        json!([
            "The dashboard's usage totals could not be read (the reply was not a JSON object)."
        ])
    );
    assert_eq!(value["gateway"]["plan"]["name"], "Plus");

    // A reply larger than the client reads is dropped whole, not buffered.
    gateway.configure_rest_route("GET", "/api/analytics/usage?days=30", |_| {
        (200, json!({"skills": "x".repeat(3 * 1024 * 1024)}))
    });
    let large = usage(home.path(), &["--profile", "fixture", "--json"]);
    assert_eq!(large.status.code(), Some(0), "{}", stderr(&large));
    let value = report(&large);
    assert_eq!(value["gateway"]["analytics"], Value::Null);
    assert_eq!(
        value["notes"],
        json!(["The dashboard's usage totals could not be read (response body too large)."])
    );
    assert_eq!(value["gateway"]["account"]["session_id"], LIVE_SESSION);
}

#[test]
fn a_profile_without_an_open_session_or_an_account_answer_still_reports() {
    let home = tempfile::tempdir().unwrap();
    let gateway = StandaloneGateway::start(home.path());
    gateway.configure_rest_route("GET", "/api/analytics/usage", |_| (200, dashboard()));
    // No session is open: none is created or restored to ask about its provider.
    let idle = usage(home.path(), &["--profile", "fixture", "--json"]);
    assert_eq!(idle.status.code(), Some(0), "{}", stderr(&idle));
    let value = report(&idle);
    assert_eq!(value["gateway"]["account"], Value::Null);
    assert_eq!(value["gateway"]["plan"]["name"], "Plus");
    assert_eq!(value["gateway"]["analytics"]["totals"]["sessions"], 3);
    assert_eq!(
        value["notes"],
        json!([
            "Provider plan limits are read from an open session's route, and this profile has no open session."
        ])
    );
    assert_eq!(
        value["workflow_runs"]["totals"],
        json!({"runs": 0, "tokens": 0, "cache_read_tokens": 0, "estimated_cost_usd": 0.0,
            "actual_cost_usd": 0.0, "runs_with_unrecorded_cost": 0})
    );
    assert!(gateway.requests("session.account_usage").is_empty());
    assert!(gateway.requests("session.create").is_empty());
    assert!(gateway.requests("session.resume").is_empty());

    // A session is open and the gateway refuses the account request: the rest still stands.
    gateway.set_list_rows(
        "live",
        vec![list_row(
            LIVE_SESSION,
            "Open work",
            Some(1.0),
            None,
            1,
            true,
        )],
    );
    gateway.script_error("session.account_usage", None, 4004, "not_found");
    gateway.script_error("usage.bars", None, 5030, "provider_unavailable");
    let refused = usage(home.path(), &["--profile", "fixture"]);
    assert_eq!(refused.status.code(), Some(0), "{}", stderr(&refused));
    let shown = stdout(&refused);
    for expected in [
        "  Plan: not read\n",
        "  Provider plan limits: not read\n",
        "  The gateway did not answer the plan request.\n",
        "  Provider plan limits could not be read (the gateway refused the request).\n",
        "Gateway totals from the dashboard, last 30 days\n",
    ] {
        assert!(
            shown.contains(expected),
            "{expected:?} is missing from\n{shown}"
        );
    }
}

#[test]
fn an_unreachable_gateway_still_reports_local_workflow_runs() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    let text = usage(home.path(), &[]);
    assert_eq!(text.status.code(), Some(0), "{}", stderr(&text));
    assert_eq!(stderr(&text), "");
    let shown = stdout(&text);
    assert!(
        shown.starts_with(
            "Usage for the last 30 days, profile default\n\nAccount\n  Gateway unavailable: "
        ),
        "{shown}"
    );
    for expected in [
        "Workflow runs on this machine, last 30 days\n",
        "  2 runs, 2,000 tokens\n  Estimated cost: $0.42\n  Actual cost: not recorded\n  1 run has usage with no recorded cost\n",
        "so only local workflow runs are shown.\n",
    ] {
        assert!(
            shown.contains(expected),
            "{expected:?} is missing from\n{shown}"
        );
    }
    assert!(!shown.contains("Gateway totals"), "{shown}");
    assert!(!shown.contains(home.path().to_str().unwrap()), "{shown}");

    let json = usage(home.path(), &["--days", "7", "--json"]);
    assert_eq!(json.status.code(), Some(0), "{}", stderr(&json));
    assert_eq!(stderr(&json), "");
    let value = report(&json);
    assert_eq!(value["format"], "talaria.usage.v1");
    assert_eq!(value["days"], 7);
    assert_eq!(
        value["target"],
        json!({"kind": "local", "profile": "default"})
    );
    assert_eq!(value["gateway"]["available"], false);
    let reason = value["gateway"]["unavailable_reason"].as_str().unwrap();
    assert!(!reason.is_empty());
    for part in ["plan", "account", "analytics"] {
        assert_eq!(value["gateway"][part], Value::Null, "{part}");
    }
    assert_eq!(value["workflow_runs"]["available"], true);
    assert_eq!(value["workflow_runs"]["totals"]["runs"], 2);
    assert_eq!(
        value["notes"],
        json!([format!(
            "The gateway is not available ({reason}), so only local workflow runs are shown."
        )])
    );
    assert!(!stdout(&json).contains(home.path().to_str().unwrap()));
}

#[test]
fn neither_source_readable_exits_1() {
    let home = tempfile::tempdir().unwrap();
    // The runs folder is a file, so it cannot be listed, and no gateway is running.
    fs::write(home.path().join("runs"), "not a folder").unwrap();
    let json = usage(home.path(), &["--json"]);
    assert_eq!(json.status.code(), Some(1), "{}", stderr(&json));
    let value = report(&json);
    assert_eq!(value["format"], "talaria.usage.v1");
    assert_eq!(value["gateway"]["available"], false);
    assert_eq!(value["workflow_runs"]["available"], false);
    assert_eq!(
        value["workflow_runs"]["totals"]["estimated_cost_usd"],
        Value::Null
    );
    assert_eq!(
        stderr(&json),
        "talaria usage: neither the gateway nor the local workflow runs could be read.\n"
    );
    let text = usage(home.path(), &[]);
    assert_eq!(text.status.code(), Some(1));
    assert!(
        stdout(&text).contains("Workflow runs on this machine, last 30 days\n  not read\n"),
        "{}",
        stdout(&text)
    );
}

#[test]
fn invalid_arguments_exit_2_before_anything_is_contacted() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    let gateway = gateway(home.path(), 0);
    gateway.configure_rest_route("GET", "/api/analytics/usage", |_| (200, dashboard()));
    let days = "talaria usage: --days must be a whole number from 1 to 365.\n";
    let both = "talaria usage: cannot combine --profile and --remote.\n";
    let name = "talaria usage: the remote name is not valid.\n";
    let other = "talaria usage: invalid arguments. Run talaria usage --help.\n";
    let cases: [(&[&str], &str); 16] = [
        (&["--days", "0"], days),
        (&["--days", "-1"], days),
        (&["--days", "366"], days),
        (&["--days", "99999999999999999999"], days),
        (&["--days", "7.5"], days),
        (&["--days", "week"], days),
        (&["--days", ""], days),
        (&["--days=+7"], days),
        (&["--days"], other),
        (&["--profile", "fixture", "--remote", "work"], both),
        (&["--remote", "work", "--profile", "fixture"], both),
        (&["--remote", "no such/remote"], name),
        (&["--profile", "  "], other),
        (&["--no-such-flag"], other),
        (&["extra"], other),
        (&["--json", "--json"], other),
    ];
    for (args, message) in cases {
        let output = usage(home.path(), args);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?}: {}",
            stderr(&output)
        );
        assert_eq!(stdout(&output), "", "{args:?}");
        assert_eq!(stderr(&output), message, "{args:?}");
    }
    // Nothing was asked of the gateway, and no recording was started.
    assert!(gateway.requests("usage.bars").is_empty());
    assert!(gateway.requests("runtime.describe").is_empty());
    assert!(dashboard_paths(&gateway).is_empty());
    assert!(!home.path().join("flights").exists());

    let help = usage(home.path(), &["--help"]);
    assert_eq!(help.status.code(), Some(0), "{}", stderr(&help));
    let shown = stdout(&help);
    for flag in [
        "--days <N>",
        "--profile <NAME>",
        "--remote <NAME>",
        "--json",
    ] {
        assert!(shown.contains(flag), "{flag} is missing from\n{shown}");
    }
    assert!(gateway.requests("usage.bars").is_empty());
}

#[test]
fn a_remote_target_never_asks_the_local_gateway() {
    let home = tempfile::tempdir().unwrap();
    three_runs(home.path());
    // A local gateway is running, and its dashboard offers the totals.
    let gateway = gateway(home.path(), 1);
    gateway.configure_rest_route("GET", "/api/analytics/usage", |_| (200, dashboard()));
    fs::create_dir_all(home.path().join("config")).unwrap();
    fs::write(
        home.path().join("config/remotes.toml"),
        "[remotes.work]\nurl = \"http://127.0.0.1:9\"\n",
    )
    .unwrap();
    for args in [
        &["--remote", "work", "--json"][..],
        &["--remote", "absent", "--json"][..],
    ] {
        let output = usage(home.path(), args);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{args:?}: {}",
            stderr(&output)
        );
        assert_eq!(stderr(&output), "", "{args:?}");
        let value = report(&output);
        assert_eq!(
            value["target"],
            json!({"kind": "remote", "remote": args[1]})
        );
        assert_eq!(value["gateway"]["available"], false);
        assert_eq!(value["gateway"]["analytics"], Value::Null);
        assert_eq!(value["workflow_runs"]["totals"]["runs"], 2);
        let reason = value["gateway"]["unavailable_reason"].as_str().unwrap();
        let expected = if args[1] == "work" {
            "not signed in to work; run talaria remote login work"
        } else {
            "no remote named absent is configured"
        };
        assert_eq!(reason, expected);
    }
    let text = usage(home.path(), &["--remote", "work"]);
    assert_eq!(text.status.code(), Some(0), "{}", stderr(&text));
    assert!(
        stdout(&text).starts_with(
            "Usage for the last 30 days, remote gateway work\n\nAccount\n  Gateway unavailable: not signed in to work; run talaria remote login work\n"
        ),
        "{}",
        stdout(&text)
    );
    // The local gateway was never dialed: no socket, no request, no dashboard read.
    for method in [
        "runtime.describe",
        "usage.bars",
        "session.list",
        "session.account_usage",
    ] {
        assert!(gateway.requests(method).is_empty(), "{method} was called");
    }
    assert!(gateway.configure_rest_requests().is_empty());
}

#[test]
fn text_from_outside_cannot_change_the_terminal_and_no_ticket_is_printed() {
    let home = tempfile::tempdir().unwrap();
    let hostile = "evil\u{1b}[2J\u{202e}txt\u{7}\r\nnext\u{9b}31m";
    run_folder(
        home.path(),
        "00000000000000000000000009",
        hostile,
        now_ms() - 1000,
        Some(json!({"total_tokens": 5,
            "session_cost": {"cost_status": "estimated", "estimated_cost_usd": 0.01}})),
    );
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_list_rows(
        "live",
        vec![list_row(
            LIVE_SESSION,
            hostile,
            Some(1.0),
            Some(hostile),
            3,
            false,
        )],
    );
    let plan = json!({
        "ok": true, "available": true, "status": hostile, "plan_name": hostile,
        "renews_display": hostile, "total_spendable_display": hostile, "has_topup": false,
        "plan_bar": {"kind": "plan", "remaining_display": hostile, "total_display": hostile,
            "spent_display": hostile, "pct_used": 30, "fill_fraction": 0.7}
    });
    let mut reply = dashboard();
    reply["by_model"][0]["model"] = json!(hostile);
    reply["by_model"][0]["billing_provider"] = json!(hostile);
    reply["daily"][0]["day"] = json!(hostile);
    for _ in 0..2 {
        gateway.push_method_result("usage.bars", plan.clone());
        gateway.push_method_result(
            "session.account_usage",
            json!({"lines": [hostile, "x".repeat(4000)], "nous_lines": [hostile],
                "nous_route": false}),
        );
    }
    let served = reply.clone();
    gateway.configure_rest_route("GET", "/api/analytics/usage", move |_| {
        (200, served.clone())
    });

    let text = usage(home.path(), &["--profile", "fixture"]);
    assert_eq!(text.status.code(), Some(0), "{}", stderr(&text));
    let json = usage(home.path(), &["--profile", "fixture", "--json"]);
    assert_eq!(json.status.code(), Some(0), "{}", stderr(&json));
    let value = report(&json);
    assert_eq!(
        value["gateway"]["plan"]["name"],
        "evil␛[2J‹U+202E›txt␇ next‹U+009B›31m"
    );
    assert_eq!(
        value["gateway"]["account"]["lines"][1]
            .as_str()
            .unwrap()
            .chars()
            .count(),
        300
    );
    assert_eq!(
        value["workflow_runs"]["runs"][0]["name"],
        "evil␛[2J‹U+202E›txt␇ next‹U+009B›31m"
    );
    for output in [&text, &json] {
        let shown = stdout(output);
        assert!(
            !shown.chars().any(|c| {
                (c.is_control() && c != '\n')
                    || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}')
            }),
            "{shown:?}"
        );
        assert!(
            !shown.contains("\\u001b") && !shown.contains("\\u009b"),
            "{shown}"
        );
        assert_eq!(stderr(output), "");
    }
    assert!(
        stdout(&text).contains("evil␛[2J‹U+202E›txt␇ next"),
        "{}",
        stdout(&text)
    );

    // Each dashboard read carried its own ticket, and none of them is in what was printed.
    let recorded = gateway.configure_rest_recorded();
    let tickets: Vec<String> = recorded
        .iter()
        .flat_map(|request| request.headers.iter())
        .filter(|(name, _)| name.eq_ignore_ascii_case("x-hermes-gateway-ticket"))
        .map(|(_, value)| value.clone())
        .collect();
    assert_eq!(tickets.len(), 2, "one ticket for each read");
    assert_ne!(tickets[0], tickets[1]);
    for ticket in &tickets {
        assert!(
            ticket.len() >= 8,
            "the mock's ticket is long enough to search for"
        );
        for output in [&text, &json] {
            assert!(!stdout(output).contains(ticket.as_str()));
            assert!(!stderr(output).contains(ticket.as_str()));
        }
    }
}

#[test]
fn the_dashboard_reply_stays_out_of_the_flight_recording() {
    let home = tempfile::tempdir().unwrap();
    let gateway = gateway(home.path(), 1);
    gateway.configure_rest_route("GET", "/api/analytics/usage", |_| (200, dashboard()));
    let output = usage(
        home.path(),
        &["--days", "7", "--profile", "fixture", "--json"],
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        report(&output)["gateway"]["analytics"]["totals"]["sessions"],
        3
    );

    let dir = flight_dir(home.path());
    let events: Vec<Value> = fs::read_to_string(dir.join("events.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let http: Vec<&Value> = events
        .iter()
        .filter(|event| {
            event["event_name"]
                .as_str()
                .is_some_and(|name| name.starts_with("wire.http."))
        })
        .collect();
    // The read is recorded under its route's name, without its query.
    let names: Vec<(&str, &str)> = http
        .iter()
        .map(|event| {
            (
                event["event_name"].as_str().unwrap(),
                event["attrs"]["path"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            ("wire.http.request", "/api/analytics/usage"),
            ("wire.http.response", "/api/analytics/usage")
        ]
    );
    assert_eq!(http[1]["attrs"]["status"], 200);
    assert_eq!(http[0]["attrs"]["method"], "GET");
    for event in &http {
        let text = event.to_string();
        // Neither event carries a body, in the event or as a stored blob.
        assert!(!text.contains("total_estimated_cost"), "{text}");
        assert!(!text.contains("by_model"), "{text}");
        assert!(!text.contains("days=7"), "{text}");
        assert!(
            event.get("payload").is_none_or(Value::is_null) || !text.contains("blob"),
            "{text}"
        );
    }
    // The recording is in the mode that keeps bodies for the routes that allow them.
    let manifest = fs::read_to_string(dir.join("manifest.json")).unwrap();
    assert!(manifest.contains("\"full\""), "{manifest}");

    // Nothing of the body, and no ticket, is anywhere in the recording's files.
    let tickets: Vec<String> = gateway
        .configure_rest_recorded()
        .iter()
        .flat_map(|request| request.headers.iter())
        .filter(|(name, _)| name.eq_ignore_ascii_case("x-hermes-gateway-ticket"))
        .map(|(_, value)| value.clone())
        .collect();
    assert_eq!(tickets.len(), 1);
    let files = flight_files(&dir);
    assert!(files.iter().any(|(path, _)| path.ends_with("events.jsonl")));
    for (path, bytes) in &files {
        for needle in [
            BODY_MARK,
            "private_marker",
            "total_estimated_cost",
            &tickets[0],
        ] {
            assert!(
                !holds(bytes, needle),
                "{needle} is in {}",
                path.strip_prefix(&dir).unwrap().display()
            );
        }
    }
}

fn notes(value: &Value) -> Vec<String> {
    value["notes"]
        .as_array()
        .expect("notes")
        .iter()
        .map(|note| note.as_str().expect("a note is text").to_owned())
        .collect()
}

#[test]
fn account_limits_are_asked_only_about_a_session_the_gateway_calls_live() {
    let home = tempfile::tempdir().unwrap();
    let gateway = StandaloneGateway::start(home.path());
    let row = list_row(
        LIVE_SESSION,
        "Open work",
        Some(1.0),
        Some("model-a"),
        3,
        false,
    );
    gateway.set_list_rows("live", vec![row.clone()]);
    let asked = || gateway.requests("session.account_usage").len();

    // The gateway marks its reply live: that session is asked about.
    gateway.push_method_result("session.account_usage", account());
    let live = usage(home.path(), &["--profile", "fixture", "--json"]);
    assert_eq!(live.status.code(), Some(0), "{}", stderr(&live));
    assert_eq!(
        report(&live)["gateway"]["account"]["session_id"],
        LIVE_SESSION
    );
    assert_eq!(asked(), 1);
    assert_eq!(gateway.requests("session.list")[0].params["scope"], "live");

    // A reply marked stored, one marked something else and one that does not say: reading
    // such a session would make the gateway restore it, so nothing is asked.
    for reply in [
        json!({"scope": "stored", "sessions": [row.clone()]}),
        json!({"scope": "archived", "sessions": [row.clone()]}),
        json!({"scope": null, "sessions": [row.clone()]}),
        json!({"sessions": [row.clone()]}),
    ] {
        gateway.push_method_result("session.list", reply.clone());
        let output = usage(home.path(), &["--profile", "fixture", "--json"]);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{reply}: {}",
            stderr(&output)
        );
        assert_eq!(
            asked(),
            1,
            "{reply}: a session the gateway did not call live was asked about"
        );
        let value = report(&output);
        assert_eq!(value["gateway"]["available"], true, "{reply}");
        assert_eq!(value["gateway"]["account"], Value::Null, "{reply}");
        assert_eq!(value["gateway"]["plan"]["name"], "Plus", "{reply}");
        assert!(
            notes(&value).contains(
                &"Provider plan limits could not be read (the gateway did not confirm which sessions are open)."
                    .to_owned()
            ),
            "{reply}: {value}"
        );
    }
    for method in ["session.create", "session.resume"] {
        assert!(gateway.requests(method).is_empty(), "{method}");
    }

    // A session with a turn running cannot be retired between the two requests, so it is
    // asked about before an idle one.
    let busy = "local-0b0b0b0000000000000000000000000000000000000000000000000000000000";
    gateway.set_list_rows(
        "live",
        vec![
            row,
            list_row(busy, "Busy work", Some(2.0), Some("model-a"), 1, true),
        ],
    );
    gateway.push_method_result("session.account_usage", account());
    let running = usage(home.path(), &["--profile", "fixture", "--json"]);
    assert_eq!(running.status.code(), Some(0), "{}", stderr(&running));
    assert_eq!(report(&running)["gateway"]["account"]["session_id"], busy);
    assert_eq!(asked(), 2);
}

#[test]
fn workflow_costs_keep_actual_and_estimated_apart() {
    let home = tempfile::tempdir().unwrap();
    run_folder_of_calls(
        home.path(),
        "00000000000000000000000007",
        "two-kinds",
        now_ms() - 60_000,
        &[
            json!({"total_tokens": 1000,
                "session_cost": {"cost_status": "actual", "estimated_cost_usd": 1.25}}),
            json!({"total_tokens": 500,
                "session_cost": {"cost_status": "estimated", "estimated_cost_usd": 0.75}}),
        ],
    );
    let json = usage(home.path(), &["--json"]);
    assert_eq!(json.status.code(), Some(0), "{}", stderr(&json));
    let value = report(&json);
    let run = &value["workflow_runs"]["runs"][0];
    let totals = &value["workflow_runs"]["totals"];
    for part in [run, totals] {
        assert_eq!(part["estimated_cost_usd"], 0.75, "{part}");
        assert_eq!(part["actual_cost_usd"], 1.25, "{part}");
    }
    assert_eq!(run["tokens"], 1500);
    assert_eq!(run["calls_without_recorded_cost"], 0);
    assert_eq!(totals["runs_with_unrecorded_cost"], 0);
    // The two are in no key and on no line as one amount.
    let encoded = stdout(&json);
    assert!(!encoded.contains(":2.0"), "{encoded}");
    let text = usage(home.path(), &[]);
    assert_eq!(text.status.code(), Some(0), "{}", stderr(&text));
    let shown = stdout(&text);
    assert!(shown.contains("  Estimated cost: $0.75\n"), "{shown}");
    assert!(shown.contains("  Actual cost: $1.25\n"), "{shown}");
    assert!(!shown.contains("$2.00"), "{shown}");
}

#[test]
fn usage_without_a_recorded_cost_never_reads_as_zero() {
    // A run that used nothing and cost nothing, beside one that spent tokens at no known cost.
    let home = tempfile::tempdir().unwrap();
    run_folder(
        home.path(),
        "00000000000000000000000005",
        "nothing-used",
        now_ms() - 120_000,
        Some(json!({"total_tokens": 0,
            "session_cost": {"cost_status": "estimated", "estimated_cost_usd": 0.0}})),
    );
    run_folder(
        home.path(),
        "00000000000000000000000006",
        "unknown-cost",
        now_ms() - 60_000,
        Some(json!({"total_tokens": 900, "session_cost": {"cost_status": "unknown"}})),
    );
    let json = usage(home.path(), &["--json"]);
    assert_eq!(json.status.code(), Some(0), "{}", stderr(&json));
    let value = report(&json);
    let totals = &value["workflow_runs"]["totals"];
    assert_eq!(totals["tokens"], 900);
    assert_eq!(totals["estimated_cost_usd"], Value::Null, "{totals}");
    assert_eq!(totals["actual_cost_usd"], Value::Null, "{totals}");
    assert_eq!(totals["runs_with_unrecorded_cost"], 1, "{totals}");
    let unknown = &value["workflow_runs"]["runs"][0];
    assert_eq!(unknown["name"], "unknown-cost");
    assert_eq!(unknown["estimated_cost_usd"], Value::Null, "{unknown}");
    assert_eq!(unknown["actual_cost_usd"], Value::Null, "{unknown}");
    assert_eq!(unknown["calls_without_recorded_cost"], 1, "{unknown}");
    let text = usage(home.path(), &[]);
    let shown = stdout(&text);
    assert!(
        shown.contains("  Estimated cost: not recorded\n"),
        "{shown}"
    );
    assert!(shown.contains("  Actual cost: not recorded\n"), "{shown}");
    let totals_lines = shown
        .split_once("Workflow runs on this machine")
        .expect("the runs section")
        .1
        .split_once("STARTED")
        .expect("the run table")
        .0;
    assert!(!totals_lines.contains("$0.00"), "{shown}");
}

#[test]
fn a_run_of_cache_reads_alone_has_no_recorded_cost() {
    // The run's only tokens were cache reads, which its token count leaves out, at a cost
    // of zero.
    let cached = tempfile::tempdir().unwrap();
    run_folder(
        cached.path(),
        "00000000000000000000000008",
        "cache-only",
        now_ms() - 60_000,
        Some(
            json!({"total_tokens": 400, "session_cache_read_tokens": 400,
            "session_cost": {"cost_status": "estimated", "estimated_cost_usd": 0.0}}),
        ),
    );
    let json = usage(cached.path(), &["--json"]);
    assert_eq!(json.status.code(), Some(0), "{}", stderr(&json));
    let value = report(&json);
    let run = &value["workflow_runs"]["runs"][0];
    assert_eq!(
        (&run["tokens"], &run["cache_read_tokens"]),
        (&json!(0), &json!(400))
    );
    for part in [run, &value["workflow_runs"]["totals"]] {
        assert_eq!(part["estimated_cost_usd"], Value::Null, "{part}");
        assert_eq!(part["actual_cost_usd"], Value::Null, "{part}");
    }
    assert!(!stdout(&json).contains("_usd\":0.0"), "{}", stdout(&json));
    let shown = stdout(&usage(cached.path(), &[]));
    assert!(!shown.contains("$0.00"), "{shown}");
    assert!(shown.contains("not recorded"), "{shown}");
}

#[test]
fn a_run_that_cannot_be_read_is_reported_and_never_counted_as_an_empty_window() {
    let home = tempfile::tempdir().unwrap();
    // A run of this window whose manifest is whole and whose journal is not.
    let broken = "00000000000000000000000004";
    run_folder(
        home.path(),
        broken,
        "broken-journal",
        now_ms() - 60_000,
        Some(json!({"total_tokens": 700,
            "session_cost": {"cost_status": "estimated", "estimated_cost_usd": 0.5}})),
    );
    let journal = home.path().join("runs").join(broken).join("journal.jsonl");
    let whole = fs::read_to_string(&journal).unwrap();
    let mut lines: Vec<&str> = whole.lines().collect();
    lines[1] = "{\"t\": \"call_intent\", this line is not JSON";
    fs::write(&journal, format!("{}\n", lines.join("\n"))).unwrap();

    // No gateway and no readable run: nothing was read, so the command fails.
    let json = usage(home.path(), &["--json"]);
    assert_eq!(json.status.code(), Some(1), "{}", stdout(&json));
    assert_eq!(
        stderr(&json),
        "talaria usage: neither the gateway nor the local workflow runs could be read.\n"
    );
    let value = report(&json);
    assert_eq!(value["workflow_runs"]["available"], false);
    assert_eq!(value["workflow_runs"]["unreadable_runs"], 1);
    assert_eq!(value["workflow_runs"]["totals"]["runs"], 0);
    for key in ["estimated_cost_usd", "actual_cost_usd"] {
        assert_eq!(value["workflow_runs"]["totals"][key], Value::Null, "{key}");
    }
    assert!(
        notes(&value).contains(
            &"The 1 workflow run folder changed in this window could not be read, so no workflow totals are shown."
                .to_owned()
        ),
        "{value}"
    );
    let text = usage(home.path(), &[]);
    assert_eq!(text.status.code(), Some(1), "{}", stdout(&text));
    let shown = stdout(&text);
    assert!(!shown.contains("$0.00"), "{shown}");
    assert!(
        shown.contains("Workflow runs on this machine, last 30 days\n  not read\n"),
        "{shown}"
    );

    // Beside a run that can be read, the broken one is named as missing from the totals.
    run_folder(
        home.path(),
        "00000000000000000000000003",
        "whole",
        now_ms() - 30_000,
        Some(json!({"total_tokens": 1200,
            "session_cost": {"cost_status": "estimated", "estimated_cost_usd": 0.42}})),
    );
    let json = usage(home.path(), &["--json"]);
    assert_eq!(json.status.code(), Some(0), "{}", stderr(&json));
    let value = report(&json);
    assert_eq!(value["workflow_runs"]["available"], true);
    assert_eq!(value["workflow_runs"]["unreadable_runs"], 1);
    assert_eq!(value["workflow_runs"]["totals"]["runs"], 1);
    assert_eq!(value["workflow_runs"]["totals"]["estimated_cost_usd"], 0.42);
    assert!(
        notes(&value).contains(
            &"1 workflow run folder changed in this window could not be read and is in no total."
                .to_owned()
        ),
        "{value}"
    );
    let shown = stdout(&usage(home.path(), &[]));
    assert!(
        shown.contains("  1 run folder could not be read and is in no total\n"),
        "{shown}"
    );

    // A broken run from before the window is not this window's business.
    let old = tempfile::tempdir().unwrap();
    run_folder(
        old.path(),
        broken,
        "old-broken",
        now_ms() - 40 * DAY_MS,
        None,
    );
    fs::write(
        old.path().join("runs").join(broken).join("journal.jsonl"),
        "{\"v\":1,\"seq\":1,\"at_ms\":0,\"t\":\"run_started\"}\nnot JSON\n{}\n",
    )
    .unwrap();
    let json = usage(old.path(), &["--json"]);
    assert_eq!(json.status.code(), Some(0), "{}", stderr(&json));
    let value = report(&json);
    assert_eq!(value["workflow_runs"]["available"], true);
    assert_eq!(value["workflow_runs"]["unreadable_runs"], 0);
}
