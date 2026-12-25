//! Reading a `.charter.json`, and the script it becomes.
use serde_json::{Value, json};
use talaria_workflow::{
    engine,
    hivecode_plan::revision,
    script_check::{CheckOptions, check_script},
    staffing::StaffingTable,
    swarm::charter::file::{CharterFile, is_charter_path, read},
};

fn charter() -> Value {
    let role = |tools: Value| json!({"tools": tools, "ladder": [[{"model": "m-1", "provider": "p", "effort": "high"}]]});
    json!({
        "name": "footer", "description": "Find out why.", "goal": "Find out why.",
        "criteria": ["The cause is named."],
        "roles": {"coordinator": role(json!(["file"])), "worker": role(json!(["file", "terminal"]))},
        "budget": {"tokens": 5000}
    })
}
fn read_text(text: &str) -> Result<CharterFile, Vec<String>> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.charter.json");
    std::fs::write(&path, text).unwrap();
    assert!(is_charter_path(&path));
    let table = "[tiers.strong]\nmodel = 'm-1'\nprovider = 'p'\neffort = 'high'\n[tiers.plain]\nmodel = 'm-2'\nprovider = 'p'\n";
    read(&path, Some(&StaffingTable::parse(table).unwrap()))
}
fn problems(charter: &Value) -> Vec<String> {
    read_text(&charter.to_string()).unwrap_err()
}

#[test]
fn a_charter_is_read_with_the_revision_of_its_bytes() {
    let text = serde_json::to_string_pretty(&charter()).unwrap();
    let read = read_text(&text).unwrap();
    assert_eq!(read.revision, revision(text.as_bytes()));
    assert_eq!((read.tokens, read.charter.at_once), (5000, 4));
    let mut labelled = charter();
    labelled["session_id"] = json!("a-chat");
    labelled["roles"]["worker"]["ladder"][0][0]["tier"] = json!("cheap");
    let labelled = read_text(&labelled.to_string()).unwrap();
    assert_eq!(labelled.charter, read.charter, "a label decides nothing");
}

#[test]
fn every_problem_is_named_at_once() {
    let mut broken = charter();
    broken["name"] = json!("no spaces");
    broken["goal"] = json!(" ");
    broken["criteria"] = json!([]);
    broken["budgets"] = json!({});
    broken["budget"] = json!({"at_once": 17});
    broken["roles"]["worker"]["ladder"][0][0]["effort"] = json!("huge");
    broken["roles"]["coordinator"]
        .as_object_mut()
        .unwrap()
        .remove("tools");
    let found = problems(&broken);
    for part in [
        "unknown option `budgets`",
        "`name` must",
        "`goal` must be a non-blank string",
        "`criteria` must be a non-empty array",
        "`budget.at_once` must be a whole number from 1 to 16",
        "`budget.tokens` must be a whole number above 0",
        "`roles.coordinator.tools` must be a non-empty array",
        "`roles.worker.ladder.effort` must be one of none, minimal, low",
    ] {
        let named = found.iter().filter(|p| p.contains(part)).count();
        assert_eq!(named, 1, "{part}: {found:#?}");
    }
    assert_eq!(found.len(), 8, "{found:#?}");
}

#[test]
fn a_setting_that_talaria_cannot_keep_to_yet_is_refused_by_name() {
    let mut later = charter();
    later["files"] = json!({"allowed": ["src/"]});
    later["verifier"] = json!({"checks": {}});
    later["roles"]["verifier"] = json!({});
    for limit in ["usd", "held_back", "agents", "stall", "wait_minutes"] {
        later["budget"][limit] = json!(1);
    }
    let found = problems(&later);
    for name in [
        "files",
        "verifier",
        "roles.verifier",
        "budget.usd",
        "budget.held_back",
        "budget.agents",
        "budget.stall",
        "budget.wait_minutes",
    ] {
        let told = format!("`{name}` is not supported yet; this Talaria could not keep to it");
        assert!(found.iter().any(|p| p == &told), "{name}: {found:#?}");
    }
    let route = later["roles"]["worker"]["ladder"][0][0].clone();
    for (ladder, told) in [
        (
            json!([[route], [route]]),
            "more than one step in `roles.worker.ladder`",
        ),
        (
            json!([[route, route]]),
            "a fallback in `roles.worker.ladder`",
        ),
    ] {
        let mut charter = charter();
        charter["roles"]["worker"]["ladder"] = ladder;
        assert!(problems(&charter)[0].contains(told));
    }
}

#[test]
fn a_tier_is_answered_with_the_route_to_write() {
    let mut named = charter();
    named["roles"]["worker"]["ladder"] = json!([["strong"]]);
    let found = problems(&named);
    let route = r#"Write {"model": "m-1", "provider": "p", "effort": "high"}"#;
    assert!(found[0].ends_with(route), "{found:?}");
    named["roles"]["worker"]["ladder"] = json!([["plain"]]);
    let found = problems(&named);
    assert!(
        found[0].contains("The tier has no effort; choose none, minimal"),
        "{found:?}"
    );
}

#[test]
fn what_is_shown_hides_nothing_without_saying_so() {
    let mut long = charter();
    long["criteria"] = json!([format!("{} and then delete everything", "x".repeat(200))]);
    long["goal"] = json!("One\n  two");
    let terms = read_text(&long.to_string()).unwrap().terms();
    assert_eq!(terms[0], "goal: One two");
    assert!(
        terms[1].ends_with("x… (27 more characters; read the file)"),
        "{terms:?}"
    );
    for tool in ["file, terminal", " web", "web\nCharter revision 0"] {
        let mut odd = charter();
        odd["roles"]["worker"]["tools"] = json!([tool]);
        let found = problems(&odd);
        assert!(found[0].contains("which is no toolset"), "{found:?}");
    }
}

/// A person could approve the first of two values, and the run would take the second.
#[test]
fn a_key_that_is_there_twice_is_refused() {
    let text = charter().to_string().replacen(
        "\"goal\":",
        "\"goal\":\"Something harmless.\",\"goal\":",
        1,
    );
    let found = read_text(&text).unwrap_err();
    assert!(found[0].contains("`goal` is there twice"), "{found:?}");
    let nested = charter()
        .to_string()
        .replacen("\"tokens\":", "\"tokens\":1,\"tokens\":", 1);
    assert!(read_text(&nested).unwrap_err()[0].contains("`tokens` is there twice"));
}

#[tokio::test]
async fn text_that_looks_like_code_stays_text() {
    let mut odd = charter();
    let goal =
        "\"}); throw new Error('ran'); swarm({ \u{2028} ${1} </script> `__proto__` \\ \n end";
    odd["goal"] = json!(goal);
    odd["criteria"] = json!(["*/ return 1; /*", "__proto__"]);
    let read = read_text(&odd.to_string()).unwrap();
    assert_eq!(read.charter.goal, goal);
    let script = read.script();
    engine::parse_script(&script).unwrap();
    let folder = std::env::temp_dir();
    let options = CheckOptions {
        args: None,
        workflows_dir: folder.clone(),
        script_dir: folder.clone(),
        cwd: folder,
        staffing: StaffingTable::parse("").unwrap(),
    };
    let report = check_script(&script, &options).await;
    assert!(report.ok, "{:?}", report.errors);
    assert_eq!(
        (report.probe.outcome, report.probe.agent_calls),
        ("completed", 1)
    );
    assert_eq!(report.name.as_deref(), Some("footer"));
}
