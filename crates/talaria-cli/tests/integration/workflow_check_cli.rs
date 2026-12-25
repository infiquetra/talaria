use clap::CommandFactory;
use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const GOOD: &str = "export const meta = { name: 'sample', description: 'A sample.' };\nconst r = await agent('say hi', { schema: { type: 'object', properties: { ok: { type: 'boolean' } } } });\nreturn r;\n";

fn talaria(args: &[&str], home: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_talaria"))
        .args(args)
        .env("TALARIA_CONFIG_DIR", home.join("cfg"))
        .env("HERMES_HOME", home.join("no-hermes"))
        .output()
        .unwrap()
}

#[test]
fn saved_workflow_drafts_keep_their_original_name_and_revision() {
    use talaria_workflow::hivecode_plan::{read, revision};
    let home = tempfile::tempdir().unwrap();
    for name in ["hivecode", "hyper"] {
        let path = home.path().join(format!("{name}.plan.json"));
        let document = serde_json::json!({"name":name,"session_id":"fixture-session","description":"Review output","nodes":[
            {"id":"read","title":"Read","prompt":"Read the input","expected_result":"Summary",
             "depends_on":[],"model":"m","provider":"p","effort":"low","toolsets":["todo"]}
        ]}).to_string();
        fs::write(&path, &document).unwrap();
        let (plan, digest) = read(&path).unwrap();
        assert_eq!(plan.name, name);
        assert_eq!(digest, revision(document.as_bytes()));
    }
}

#[test]
fn hivecode_plan_checks_all_nodes_and_refuses_changed_or_unapproved_drafts() {
    use serde_json::json;
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("review.plan.json");
    let path = file.to_str().unwrap();
    let mut plan = json!({"name":"review","session_id":"fixture-session","description":"Review output","nodes":[
        {"id":"read","title":"Read","prompt":"Read the input","expected_result":"Summary",
         "depends_on":[],"model":"m","provider":"p","effort":"low","toolsets":["todo"]}
    ]});
    fs::write(path, plan.to_string()).unwrap();
    let check = talaria(&["workflow", "check", path, "--json"], t.path());
    let report: Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(report["probe"]["agent_calls"], 1, "{report}");
    let revision = report["plan_revision"].as_str().unwrap();
    assert_eq!(revision.len(), 64);
    for args in [
        vec!["workflow", "run", path],
        vec!["workflow", "run", path, "--plan-revision", revision],
    ] {
        plan["nodes"][0]["effort"] = json!("high");
        fs::write(path, plan.to_string()).unwrap();
        let run = talaria(&args, t.path());
        assert_eq!(run.status.code(), Some(2));
        let diagnostic = String::from_utf8_lossy(&run.stderr);
        assert!(
            diagnostic.contains("--plan-revision") || diagnostic.contains("changed after approval"),
            "{diagnostic}"
        );
    }
    plan["nodes"][0]["depends_on"] = json!(["read"]);
    fs::write(path, plan.to_string()).unwrap();
    let check = talaria(&["workflow", "check", path], t.path());
    assert_eq!(check.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&check.stdout).contains("cycle"));
    assert!(!t.path().join("cfg/runs").exists());
}

#[test]
fn a_plan_whose_parallel_assignments_share_a_file_passes_with_a_warning() {
    use serde_json::json;
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("routes.plan.json");
    let path = file.to_str().unwrap();
    let node = |id: &str, after: &[&str]| {
        json!({"id":id,"title":id,"prompt":format!("Add the {id} route to src/routes.rs."),
            "expected_result":"A commit","depends_on":after,"model":"m","provider":"p",
            "effort":"low","toolsets":["file"]})
    };
    let mut plan = json!({"name":"routes","description":"Add routes",
        "nodes":[node("login", &[]), node("logout", &[])]});
    let text = plan.to_string();
    fs::write(path, &text).unwrap();
    let check = talaria(&["workflow", "check", path, "--json"], t.path());
    assert_eq!(check.status.code(), Some(0));
    let report: Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(report["ok"], true);
    assert_eq!(report["errors"], json!([]));
    assert_eq!(report["warnings"].as_array().unwrap().len(), 1, "{report}");
    assert_eq!(report["warnings"][0]["kind"], "files");
    assert_eq!(
        report["plan_revision"],
        talaria_workflow::hivecode_plan::revision(text.as_bytes())
    );
    let check = talaria(&["workflow", "check", path], t.path());
    assert_eq!(check.status.code(), Some(0));
    let shown = String::from_utf8(check.stdout).unwrap();
    assert!(
        shown.starts_with(
            "warning (files): src/routes.rs: login and logout may change it at the same time. "
        ),
        "{shown}"
    );
    assert!(
        shown.contains("ok: routes is acceptable (1 warning)"),
        "{shown}"
    );

    plan["nodes"][1] = node("logout", &["login"]);
    fs::write(path, plan.to_string()).unwrap();
    let check = talaria(&["workflow", "check", path, "--json"], t.path());
    let report: Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(report["warnings"], json!([]), "{report}");
}

#[test]
fn every_workflow_subcommand_has_a_help_line() {
    let command = talaria_cli::workflow::WorkflowArgs::command();
    for sub in command.get_subcommands().filter(|s| s.get_name() != "help") {
        let about = sub.get_about().map(ToString::to_string).unwrap_or_default();
        assert!(
            !about.trim().is_empty(),
            "`workflow {}` has no description",
            sub.get_name()
        );
    }
}

#[test]
fn the_printed_help_gives_every_command_a_description() {
    let t = tempfile::tempdir().unwrap();
    let out = talaria(&["workflow", "--help"], t.path());
    let text = String::from_utf8(out.stdout).unwrap();
    let commands: Vec<&str> = text
        .lines()
        .skip_while(|l| *l != "Commands:")
        .skip(1)
        .take_while(|l| !l.trim().is_empty())
        .collect();
    assert!(commands.len() >= 10, "{text}");
    for line in commands {
        let mut words = line.split_whitespace();
        let name = words.next().unwrap();
        assert!(
            words.next().is_some(),
            "`{name}` is listed without a description"
        );
    }
}

#[test]
fn compile_is_described_as_the_kanban_compiler_and_check_is_named() {
    let t = tempfile::tempdir().unwrap();
    let out = talaria(&["workflow", "--help"], t.path());
    let text = String::from_utf8(out.stdout).unwrap();
    let line = text
        .lines()
        .find(|l| l.trim_start().starts_with("compile"))
        .unwrap();
    assert!(line.contains("kanban"), "{line}");
    assert!(line.contains("check"), "{line}");
}

#[test]
fn an_acceptable_script_exits_zero_and_json_is_stable() {
    let t = tempfile::tempdir().unwrap();
    let script = t.path().join("good.workflow");
    fs::write(&script, GOOD).unwrap();
    let out = talaria(
        &["workflow", "check", script.to_str().unwrap(), "--json"],
        t.path(),
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["version"], 1);
    assert_eq!(v["ok"], true);
    assert_eq!(v["name"], "sample");
    assert_eq!(v["errors"], serde_json::json!([]));
    assert_eq!(v["probe"]["outcome"], "completed");
    assert_eq!(v["probe"]["agent_calls"], 1);
    // Nothing was run: no run folder appears.
    assert!(!t.path().join("cfg").join("runs").exists());
}

#[test]
fn a_syntax_error_exits_two_with_line_and_column() {
    let t = tempfile::tempdir().unwrap();
    let script = t.path().join("bad.workflow");
    fs::write(
        &script,
        "export const meta = { name: 'bad', description: 'x' };\nconst a = 'oops;\nreturn a;\n",
    )
    .unwrap();
    let out = talaria(&["workflow", "check", script.to_str().unwrap()], t.path());
    assert_eq!(out.status.code(), Some(2));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains("error (syntax) at line 2, column 11"),
        "{text}"
    );
    assert!(text.contains("not acceptable"), "{text}");
    let json = talaria(
        &["workflow", "check", script.to_str().unwrap(), "--json"],
        t.path(),
    );
    assert_eq!(json.status.code(), Some(2));
    let v: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["errors"][0]["kind"], "syntax");
    assert_eq!(v["errors"][0]["line"], 2);
}

#[test]
fn an_unreadable_script_and_bad_arguments_are_reported_as_input_problems() {
    let t = tempfile::tempdir().unwrap();
    let missing = t.path().join("missing.workflow");
    let out = talaria(
        &["workflow", "check", missing.to_str().unwrap(), "--json"],
        t.path(),
    );
    assert_eq!(out.status.code(), Some(2));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["errors"][0]["kind"], "input");
    let script = t.path().join("good.workflow");
    fs::write(&script, GOOD).unwrap();
    let out = talaria(
        &[
            "workflow",
            "check",
            script.to_str().unwrap(),
            "--args",
            "{nope",
            "--json",
        ],
        t.path(),
    );
    assert_eq!(out.status.code(), Some(2));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        v["errors"][0]["message"]
            .as_str()
            .unwrap()
            .contains("arguments JSON")
    );
}

#[test]
fn a_tier_the_staffing_table_lacks_fails_the_check() {
    let t = tempfile::tempdir().unwrap();
    let script = t.path().join("tiered.workflow");
    fs::write(&script, "export const meta = { name: 'tiered', description: 'x' };\nawait agent('go', { tier: 'builder' });\n").unwrap();
    let table = t.path().join("staffing.toml");
    fs::write(&table, "[tiers.survey]\nmodel = 'm'\nprovider = 'p'\n").unwrap();
    let out = talaria(
        &[
            "workflow",
            "check",
            script.to_str().unwrap(),
            "--staffing",
            table.to_str().unwrap(),
        ],
        t.path(),
    );
    assert_eq!(out.status.code(), Some(2));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains("tier 'builder' is not in the staffing table"),
        "{text}"
    );
}

#[test]
fn cwd_lets_check_find_a_nested_script_like_run_does() {
    let t = tempfile::tempdir().unwrap();
    let work = t.path().join("work");
    fs::create_dir(&work).unwrap();
    fs::write(
        work.join("child.js"),
        "export const meta = { name: 'child', description: 'x' };\nreturn 1;\n",
    )
    .unwrap();
    let script = t.path().join("parent.workflow");
    fs::write(
        &script,
        "export const meta = { name: 'parent', description: 'x' };\nawait workflow({ scriptPath: 'child.js' });\n",
    )
    .unwrap();
    let without = talaria(&["workflow", "check", script.to_str().unwrap()], t.path());
    assert_eq!(without.status.code(), Some(2));
    let with = talaria(
        &[
            "workflow",
            "check",
            script.to_str().unwrap(),
            "--cwd",
            work.to_str().unwrap(),
        ],
        t.path(),
    );
    assert_eq!(
        with.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&with.stdout)
    );
}

#[test]
fn a_check_of_the_joined_work_is_one_visible_line() {
    use serde_json::json;
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("routes.plan.json");
    let path = file.to_str().unwrap();
    let check = |command: Option<&str>, args: &[&str]| {
        let mut plan = json!({"name":"routes","description":"Add routes","nodes":[
            {"id":"login","title":"Login","prompt":"Add the login route","expected_result":"A commit",
             "depends_on":[],"model":"m","provider":"p","effort":"low","toolsets":["file"]}
        ]});
        if let Some(command) = command {
            plan["check"] = json!(command);
        }
        fs::write(path, plan.to_string()).unwrap();
        let out = talaria(&[&["workflow", "check", path], args].concat(), t.path());
        (out.status.code(), String::from_utf8(out.stdout).unwrap())
    };
    let (code, shown) = check(None, &[]);
    assert_eq!(code, Some(0), "{shown}");
    let none = "No check: the work is joined, and nothing tests it.\nPlan revision ";
    assert!(shown.contains(none), "{shown}");
    // A program reads the command as it is, and a person sees what is unusual in it.
    let odd = "cargo test\u{202e} --all";
    let (code, shown) = check(Some(odd), &[]);
    assert_eq!(code, Some(0), "{shown}");
    assert!(
        shown.starts_with("warning (check): the check has characters"),
        "{shown}"
    );
    assert!(shown.contains("\n  cargo test‹U+202E› --all\n"), "{shown}");
    let (_, json) = check(Some(odd), &["--json"]);
    let report: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["plan_check"], odd);
    for bad in ["a\nb", "", "a\u{1b}[2J"] {
        let (code, shown) = check(Some(bad), &[]);
        assert_eq!(code, Some(2), "{shown}");
        assert!(
            shown.contains("the check must be one line without control characters"),
            "{shown}"
        );
        assert!(!shown.contains("Plan revision"), "{shown}");
    }
}
