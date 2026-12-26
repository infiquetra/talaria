//! Reading a `.charter.json`, and the script it becomes.
use serde_json::{Value, json};
use std::collections::BTreeMap;
use talaria_workflow::{
    engine,
    hivecode_plan::revision,
    script_check::{CheckOptions, check_script},
    staffing::StaffingTable,
    swarm::charter::{
        file::{CharterFile, is_charter_path, read},
        rows::Row,
    },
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

/// Whoever approves a charter sees what may be changed, and the run gets the same.
#[test]
fn the_files_a_swarm_may_change_are_shown_and_kept() {
    let mut charter = charter();
    let rows = |charter: &Value| {
        let rows = read_text(&charter.to_string()).unwrap().rows();
        let text = |row: &Row| row.lines.iter().map(|line| line.text.clone()).collect();
        let labelled = rows.iter().map(|row| (row.setting.label(), text(row)));
        labelled.collect::<BTreeMap<_, Vec<String>>>()
    };
    assert!(!rows(&charter).contains_key("May change"));
    charter["files"] = json!({"allowed": ["./src/", "Cargo.toml"], "off_limits": ["src/golden/"]});
    let shown = rows(&charter);
    assert_eq!(shown["May change"], ["src/", "Cargo.toml"]);
    assert_eq!(shown["Off limits"], ["src/golden/"]);
    let script = read_text(&charter.to_string()).unwrap().script();
    assert!(
        script
            .contains(r#""files":{"allowed":["src/","Cargo.toml"],"off_limits":["src/golden/"]}"#),
        "{script}"
    );
    charter["files"] = json!({"allowed": ["../other"]});
    assert_eq!(
        problems(&charter),
        ["`files.allowed`: \"../other\" is no path inside the project"]
    );
}

#[test]
fn a_person_approves_the_checks_word_for_word() {
    let mut charter = charter();
    let quick = "cargo test -p one &&\n  ./lint";
    charter["verifier"] = json!({"checks": {"quick": quick, "all": "cargo test"}});
    let needs = "`verifier.checks` needs `charter.files`: without them the swarm changes nothing that could be checked";
    assert_eq!(problems(&charter), [needs]);
    charter["files"] = json!({"allowed": ["src/"]});
    let file = read_text(&charter.to_string()).unwrap();
    let draft = talaria_workflow::swarm::charter::draft::Draft::from(&file);
    let rows = draft.rows().into_iter();
    let rows: Vec<(&str, Vec<String>)> = rows
        .map(|row| {
            (
                row.setting.label(),
                row.lines.into_iter().map(|line| line.text).collect(),
            )
        })
        .collect();
    let lines = |label: &str| {
        rows.iter()
            .find(|(one, _)| *one == label)
            .unwrap()
            .1
            .clone()
    };
    assert_eq!(
        lines("Check, always")[..2],
        ["cargo test -p one &&", "  ./lint"]
    );
    assert!(
        lines("Check, always")[2]
            .contains("Runs on your computer, as you, with code that agents wrote")
    );
    assert_eq!(lines("Check, at end")[0], "cargo test");
    // What the run gets is what was approved.
    assert_eq!(file.charter.checks.unwrap().quick.as_deref(), Some(quick));
    for (checks, told) in [
        (json!({}), "`verifier.checks` needs `quick`, `all` or both"),
        (
            json!({"quick": " "}),
            "`verifier.checks.quick` must be a shell command of at most 2000 characters",
        ),
        (
            json!({"all": {"run": "x", "fails_before": ["a"]}}),
            "`verifier.checks.all.fails_before` is not supported yet",
        ),
        (
            json!({"slow": "x"}),
            "unknown option `verifier.checks.slow`; allowed: quick, all",
        ),
    ] {
        charter["verifier"] = json!({"checks": checks});
        assert_eq!(problems(&charter), [told]);
    }
}

#[test]
fn a_setting_that_talaria_cannot_keep_to_yet_is_refused_by_name() {
    let mut later = charter();
    later["roles"]["verifier"] = json!({});
    later["budget"]["usd"] = json!(1);
    let found = problems(&later);
    for name in ["roles.verifier", "budget.usd"] {
        let told = format!("`{name}` is not supported yet; this Talaria could not keep to it");
        assert!(found.iter().any(|p| p == &told), "{name}: {found:#?}");
    }
    let route = later["roles"]["worker"]["ladder"][0][0].clone();
    for (ladder, told) in [
        (
            json!([[route], [route]]),
            "`roles.worker.ladder` names m-1 on p, effort high on two steps",
        ),
        (
            json!([[route, route]]),
            "`roles.worker.ladder` names m-1 on p, effort high after the same model",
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
fn a_list_of_tools_shows_each_of_them() {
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
