//! Files that assignments of a Hyper plan may both change at the same time.
use serde::Deserialize;
use talaria_workflow::hivecode_plan::{HivecodePlan, PlanNode};

fn node(id: &str, prompt: &str, depends_on: &[&str]) -> PlanNode {
    PlanNode {
        id: id.into(),
        title: format!("Title of {id}"),
        prompt: prompt.into(),
        expected_result: "The commit and its branch.".into(),
        model: "m".into(),
        provider: "p".into(),
        effort: "low".into(),
        depends_on: depends_on.iter().map(|id| (*id).into()).collect(),
        toolsets: vec!["file".into(), "terminal".into()],
    }
}

fn plan(nodes: Vec<PlanNode>) -> HivecodePlan {
    let plan = HivecodePlan {
        name: "plan".into(),
        description: "A plan".into(),
        check: None,
        nodes,
    };
    plan.validate().unwrap();
    plan
}

fn shared(nodes: Vec<PlanNode>) -> Vec<(String, Vec<String>)> {
    plan(nodes)
        .shared_files()
        .into_iter()
        .map(|shared| (shared.file, shared.assignments))
        .collect()
}

/// The files the prompt is taken to change: the ones it shares with an assignment that declares
/// all of them.
fn changed(prompt: &str) -> Vec<String> {
    let all = "Files to change: src/a.rs, src/b.rs, tests/a.rs, docs/a.md, README.md";
    shared(vec![node("all", all, &[]), node("one", prompt, &[])])
        .into_iter()
        .map(|(file, _)| file)
        .collect()
}

#[test]
fn a_file_two_parallel_assignments_change_is_named_with_both() {
    let found = plan(vec![
        node("login", "Add the login route to src/routes.rs.", &[]),
        node("logout", "Add the logout route to `src/routes.rs`.", &[]),
    ])
    .shared_files();
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].to_string(),
        "src/routes.rs: login and logout may change it at the same time"
    );
}

#[test]
fn assignments_that_wait_for_each_other_are_not_reported() {
    let edit = "Update src/routes.rs.";
    // Directly, and through an assignment between them.
    assert!(shared(vec![node("a", edit, &[]), node("b", edit, &["a"])]).is_empty());
    assert!(
        shared(vec![
            node("c", edit, &["b"]),
            node("b", "Run the tests.", &["a"]),
            node("a", edit, &[]),
        ])
        .is_empty()
    );
    // Two branches meet in a third, which waits for both and is not part of the clash.
    assert_eq!(
        shared(vec![
            node("a", edit, &[]),
            node("b", edit, &[]),
            node("join", edit, &["a", "b"]),
        ]),
        [("src/routes.rs".into(), vec!["a".into(), "b".into()])]
    );
}

#[test]
fn a_file_that_is_only_read_or_mentioned_does_not_count() {
    for prompt in [
        "Read src/a.rs and list what it exports.",
        "Follow the pattern in src/a.rs.",
        "Implement the parser described in docs/a.md.",
        "Do not touch src/a.rs.",
        "Fix the crash without changing src/a.rs.",
        "Leave src/a.rs and src/b.rs alone.",
        "Run `cargo test --test a tests/a.rs` and fix what fails.",
        "Write unit tests for the lexer in src/a.rs.",
        "Another assignment will change src/a.rs.",
        "src/a.rs holds the parser. Write a new lexer.",
        "Off-limits:\n- src/a.rs\n- src/b.rs",
        "Add the command (see src/a.rs for the shape).",
        "Review the change in src/a.rs.",
        "Do not edit any files. Suggest how to fix src/a.rs.",
        "Read-only review. Say how you would fix src/a.rs.",
        "Avoid changing src/a.rs.",
        "Make no changes to src/a.rs.",
        "If you need to change src/a.rs, stop and report.",
        "Make sure src/a.rs still compiles.",
        "Ensure tests/a.rs passes.",
        "Write a summary of src/a.rs.",
        "The login assignment handles src/b.rs.",
        "Login owns src/b.rs.",
        "The previous assignment added a parser to src/a.rs. Write a lexer.",
        "Report the bug in src/a.rs. Do not fix it.",
        "Read docs/a.md and implement it.",
        "See docs/a.md for the design. Find the bug in the lexer and fix it.",
        "Read docs/a.md. If the parser disagrees, fix it.",
        "Read src/a.rs for the pattern, then find the slow query and fix it.",
        "Keep changes out of src/a.rs.",
        "Your scope excludes src/a.rs.",
        "Out of scope is src/a.rs.",
        "Create src/new.rs next to src/a.rs.",
        "Build a CLI on top of the API in src/a.rs.",
        "Implement src/new.rs so that it satisfies the trait in src/a.rs.",
        "Someone else is editing src/a.rs, so stay out of it.",
        "Write a new module src/cache.rs. It must not depend on src/a.rs.",
        "Count the TODO comments in src/a.rs and src/b.rs.",
        "Update https://example.com/docs/a.md and /tmp/src/a.rs.",
    ] {
        assert_eq!(changed(prompt), [] as [&str; 0], "{prompt}");
    }
}

#[test]
fn the_ways_a_prompt_orders_a_change_count() {
    for (prompt, files) in [
        ("Fix the panic in src/a.rs:120.", &["src/a.rs"][..]),
        ("In ./src/a.rs, add a flag.", &["src/a.rs"]),
        ("src/a.rs: rename the type.", &["src/a.rs"]),
        ("Read src/b.rs, then update src/a.rs.", &["src/a.rs"]),
        (
            "Move the lexer from src/a.rs to src/b.rs.",
            &["src/a.rs", "src/b.rs"],
        ),
        ("Write tests for the lexer in tests/a.rs.", &["tests/a.rs"]),
        (
            "You own:\n- src/a.rs\n- src/b.rs\n\nRead README.md first.",
            &["src/a.rs", "src/b.rs"],
        ),
        ("Do not edit anything except src/a.rs.", &["src/a.rs"]),
        ("Do not edit files outside src/a.rs.", &["src/a.rs"]),
        ("Update src/a.rs, but not src/b.rs.", &["src/a.rs"]),
        ("Update src/a.rs (not src/b.rs).", &["src/a.rs"]),
        (
            "Document the behaviour of src/a.rs in docs/a.md.",
            &["docs/a.md"],
        ),
        (
            "Add tests covering src/a.rs to tests/a.rs.",
            &["tests/a.rs"],
        ),
        ("Find the panic in src/a.rs and fix it.", &["src/a.rs"]),
        ("The bug is in src/a.rs. Fix it there.", &["src/a.rs"]),
        ("The bug is in src/a.rs. Fix it in src/b.rs.", &["src/b.rs"]),
        ("If src/a.rs has no flag, add one there.", &["src/a.rs"]),
        ("Keep your changes to src/a.rs.", &["src/a.rs"]),
        ("Your scope is src/a.rs.", &["src/a.rs"]),
        (
            "Fix src/a.rs. The table is in a.rs too, so sort it.",
            &["src/a.rs"],
        ),
    ] {
        assert_eq!(changed(prompt), files, "{prompt}");
    }
}

#[test]
fn a_declared_list_names_the_files() {
    assert_eq!(
        changed("Fix the parser.\n\n**Files to change:** src/b.rs, `docs/a.md`"),
        ["docs/a.md", "src/b.rs"]
    );
    assert_eq!(
        changed("Files to change:\n- src/a.rs\n- docs/a.md\n\nDone."),
        ["docs/a.md", "src/a.rs"]
    );
    assert!(changed("Fix src/a.rs.\nFiles to change: none").is_empty());
    assert_eq!(
        changed("Fix the parser. FILES TO CHANGE: `src/a.rs`, docs/a.md."),
        ["docs/a.md", "src/a.rs"]
    );
    // The text orders a change that its own line forgot.
    assert_eq!(
        changed("Fix src/a.rs. Read docs/a.md.\nFiles to change: src/b.rs"),
        ["src/a.rs", "src/b.rs"]
    );
    // A folder holds the files below it.
    assert_eq!(changed("Files to change: src/"), ["src/a.rs", "src/b.rs"]);
}

#[test]
fn a_declared_list_ends_where_the_sentence_goes_on() {
    for (prompt, files) in [
        (
            "Files to change: src/a.rs. Do not touch src/b.rs.",
            &["src/a.rs"][..],
        ),
        ("Files to change: none. Read src/a.rs.", &[]),
        (
            "Files to change: src/a.rs; src/b.rs",
            &["src/a.rs", "src/b.rs"],
        ),
        (
            "Files to change: src/a.rs; do not touch src/b.rs",
            &["src/a.rs"],
        ),
        ("Files to change: none (only reads src/a.rs)", &[]),
        ("Files to change: none\n- Read src/b.rs first.", &[]),
        (
            "Files to change: src/a.rs (follow src/b.rs for style)",
            &["src/a.rs"],
        ),
        (
            "Files to change:\n- src/a.rs: same shape as src/b.rs",
            &["src/a.rs"],
        ),
        (
            "Files to change: src/a.rs\n\n- Read src/b.rs first.",
            &["src/a.rs"],
        ),
        (
            "Files to change: `src/a.rs` and src/b.rs",
            &["src/a.rs", "src/b.rs"],
        ),
        ("Files to change: src", &["src/a.rs", "src/b.rs"]),
        ("Files to change: src/*.rs", &["src/a.rs", "src/b.rs"]),
        // No list after the label: the text decides.
        ("Fix src/a.rs. Files to change: the parser", &["src/a.rs"]),
    ] {
        assert_eq!(changed(prompt), files, "{prompt}");
    }
}

/// Plans of about 1 MiB that made a simpler version compare every path with every other one. That
/// took minutes. There is no time limit here: a guess at machine speed fails on a busy machine.
#[test]
fn a_plan_at_the_size_limit_does_not_compare_every_path_with_every_other() {
    let names = |count: usize, end: &str| {
        (0..count)
            .map(|n| format!("{n}{end}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    let many = format!("Update {}.", names(120_000, ".c"));
    plan(vec![node("a", &many, &[]), node("b", &many, &[])]).shared_files();
    let folders = format!("Files to change: {}", names(75_000, "/"));
    plan(vec![node("a", &folders, &[]), node("b", &folders, &[])]).shared_files();
    let below = (0..80_000).map(|n| format!("a/{n:x}")).collect::<Vec<_>>();
    let mut nodes = vec![node(
        "files",
        &format!("Files to change: {}", below.join(",")),
        &[],
    )];
    let mut last = "files".to_owned();
    for n in 0..998 {
        // One long chain: nothing clashes, so there is no early answer.
        let id = format!("n{n}");
        nodes.push(node(&id, "Files to change: a/", &[&last]));
        last = id;
    }
    assert!(plan(nodes).shared_files().is_empty());
}

#[test]
fn the_message_stays_short_and_does_not_claim_that_all_run_together() {
    let edit = "Update src/routes.rs.";
    let three = plan(vec![
        node("a", edit, &[]),
        node("b", edit, &["a"]),
        node("c", edit, &[]),
    ])
    .shared_files();
    assert_eq!(
        three[0].to_string(),
        "src/routes.rs: a, b and c may change it, some of them at the same time"
    );
    let many = (0..40).map(|n| node(&format!("n{n}"), edit, &[])).collect();
    assert_eq!(
        plan(many).shared_files()[0].to_string(),
        "src/routes.rs: n0, n1, n2, n3, n4 and 35 more may change it, some of them at the same time"
    );
}

#[test]
fn readers_that_say_none_in_other_words_share_nothing() {
    for none in [
        "none",
        "None.",
        "n/a",
        "N/A.",
        "TBD",
        "-",
        "unknown",
        "read-only",
        "no files",
        "nothing",
    ] {
        let reader = format!("Fix nothing, only report.\nFiles to change: {none}");
        let found = shared(vec![node("a", &reader, &[]), node("b", &reader, &[])]);
        assert!(found.is_empty(), "{none}: {found:?}");
    }
    let env = "Files to change: .env.example";
    assert_eq!(
        shared(vec![node("a", env, &[]), node("b", env, &[])])[0].0,
        ".env.example"
    );
}

#[test]
fn an_unclear_mention_counts_only_beside_a_parallel_assignment_that_changes_the_file() {
    let mention = "Handler in src/routes.rs, please.";
    let edit = "Update src/routes.rs.";
    assert!(shared(vec![node("a", mention, &[]), node("b", mention, &[])]).is_empty());
    assert_eq!(
        shared(vec![node("a", mention, &[]), node("b", edit, &[])]).len(),
        1
    );
    // The one that changes it waits for both.
    assert!(
        shared(vec![
            node("a", mention, &[]),
            node("b", mention, &[]),
            node("last", edit, &["a", "b"]),
        ])
        .is_empty()
    );
}

#[test]
fn an_assignment_without_a_tool_that_writes_changes_nothing() {
    let mut thinker = node("one", "Update src/a.rs.", &[]);
    thinker.toolsets = vec!["todo".into(), "web".into()];
    assert!(shared(vec![node("all", "Update src/a.rs.", &[]), thinker]).is_empty());
}

const RIGHT: usize = 48;
const FALSE_ALARMS: usize = 2;

#[derive(Deserialize)]
struct Labelled {
    plan: HivecodePlan,
    clashes: Vec<Clash>,
}

#[derive(Deserialize)]
struct Clash {
    file: String,
    assignments: Vec<String>,
}

/// Invented plans, written as different leads would write them by a writer who had not seen this
/// code, with the clashes that writer judged a careful reader would find. In `d.json` the leads
/// follow the `Files to change:` instruction; in the others they do not know it. Prints every
/// difference, so a change of the word lists shows what it wins and what it costs. The numbers
/// are what the code reaches now, after the word lists were tuned on these plans.
#[test]
fn realistic_plans_are_judged_as_a_careful_reader_would() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/hyper_plans");
    let (mut right, mut missed, mut false_alarms, mut quiet, mut quiet_plans) = (0, 0, 0, 0, 0);
    for name in ["a.json", "b.json", "c.json", "d.json"] {
        let text = std::fs::read_to_string(folder.join(name)).unwrap();
        let plans: Vec<Labelled> = serde_json::from_str(&text).unwrap();
        let before = (right, missed, false_alarms);
        for Labelled { plan, clashes } in &plans {
            plan.validate().unwrap();
            let found = plan.shared_files();
            quiet_plans += usize::from(clashes.is_empty());
            quiet += usize::from(clashes.is_empty() && found.is_empty());
            for clash in clashes {
                let hit = found.iter().any(|shared| {
                    shared.file == clash.file
                        && shared
                            .assignments
                            .iter()
                            .filter(|id| clash.assignments.contains(id))
                            .count()
                            > 1
                });
                if hit {
                    right += 1;
                } else {
                    missed += 1;
                    println!(
                        "missed in {}: {} {:?}",
                        plan.name, clash.file, clash.assignments
                    );
                }
            }
            for shared in found {
                if !clashes.iter().any(|clash| {
                    clash.file == shared.file
                        && shared
                            .assignments
                            .iter()
                            .all(|id| clash.assignments.contains(id))
                }) {
                    false_alarms += 1;
                    println!("false alarm in {}: {shared}", plan.name);
                }
            }
        }
        println!(
            "{name}: {} plans, {} right, {} missed, {} false alarms",
            plans.len(),
            right - before.0,
            missed - before.1,
            false_alarms - before.2,
        );
    }
    println!("{quiet} of {quiet_plans} plans without a clash stay quiet");
    assert!(
        right >= RIGHT,
        "{right} of {} clashes found",
        right + missed
    );
    assert!(false_alarms <= FALSE_ALARMS, "{false_alarms} false alarms");
}
