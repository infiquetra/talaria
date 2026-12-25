//! Through the binary: while Hyper builds a workflow, a block above the composer says which
//! step the agent is on. An interrupted build leaves one line that says it stopped, and the idle
//! screen afterwards draws nothing.

use crate::support;

use crate::mock_gateway;

use std::time::{Duration, Instant};

use mock_gateway::{Fixture, StandaloneGateway, fixture_event};
use serde_json::json;
use support::Launch;

fn temp_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().expect("home");
    std::fs::create_dir(home.path().join(".talaria")).expect("config folder");
    std::fs::write(
        home.path().join(".talaria/config.toml"),
        "[fleet]\nenabled = false\n",
    )
    .expect("disable unrelated fleet polling");
    home
}

fn wait_for(terminal: &support::Terminal, limit: Duration, check: impl Fn(&str) -> bool) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        if check(&terminal.screen_text()) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

// The approval text can already be on the screen behind the chooser. Leaving
// the planner also restores that screen before the inline region is redrawn.
fn wait_for_chat(terminal: &support::Terminal, text: &str, limit: Duration) {
    assert!(
        wait_for(terminal, limit, |frame| {
            frame.contains(text) && !frame.contains("Choose how to review")
        }),
        "waiting for chat with {text:?}:\n{}",
        terminal.screen_text()
    );
}

/// Feed a draft back through the same path a lead writing its plan in the gateway uses.
/// Holding the submission lets the test publish the draft before the recorded turn ends.
fn publish_plan(
    gateway: &StandaloneGateway,
    nth: usize,
    home: &std::path::Path,
    document: &serde_json::Value,
) -> std::path::PathBuf {
    let request = gateway
        .wait_request("prompt.submit", nth, Duration::from_secs(10))
        .expect("the routed planning request");
    let text = request.params["text"].as_str().unwrap();
    let drafts = home
        .join(".talaria/drafts")
        .canonicalize()
        .expect("draft directory");
    let path = text
        .split('"')
        .map(std::path::Path::new)
        .find(|path| {
            path.file_name()
                .is_some_and(|s| s.to_string_lossy().ends_with(".plan.json"))
                && path.parent().and_then(|p| p.canonicalize().ok()).as_ref() == Some(&drafts)
                && !path.exists()
        })
        .expect("new session-bound draft destination");
    std::fs::write(path, document.to_string()).unwrap();
    // The mock admits each new prompt under a different id. Replay the recorded
    // turn with that id so a second prompt does not look like the first turn.
    let admission = format!("adm-{}", nth + 1);
    let frames = ["message.start", "message.complete"]
        .into_iter()
        .map(|kind| {
            let mut frame = fixture_event(Fixture::PlainAnswer, kind);
            frame["params"]["admission_id"] = json!(admission);
            frame
        })
        .collect();
    gateway.queue_replay_after("prompt.submit", frames);
    gateway.release("prompt.submit");
    path.to_path_buf()
}

fn open_review_choice(
    home: &tempfile::TempDir,
    gateway: &StandaloneGateway,
) -> (support::Terminal, std::path::PathBuf) {
    open_review_choice_with(home, gateway, None)
}

fn open_review_choice_with(
    home: &tempfile::TempDir,
    gateway: &StandaloneGateway,
    check: Option<&str>,
) -> (support::Terminal, std::path::PathBuf) {
    let limit = Duration::from_secs(10);
    let id = format!("local-5ee5a130{}", "1".repeat(56));
    let mut snapshot = mock_gateway::recorded_resume_snapshot();
    snapshot["session_id"] = json!(id);
    snapshot["stored_session_id"] = json!(id);
    snapshot["prompts"] = json!([]);
    snapshot["running"] = json!(false);
    gateway.set_resume_snapshot(snapshot);
    let mut terminal = Launch::new(home.path())
        .size(38, 136)
        .args(&["--hyper", "--resume", &id, "--profile", "fixture"])
        .answer_queries()
        .spawn();
    assert!(terminal.wait_for_text("── Resumed: ", limit));
    gateway.hold("prompt.submit");
    terminal.type_keys("\x1b[200~Plan a parser compatibility review\x1b[201~");
    assert!(terminal.wait_for_text("parser compatibility", limit));
    terminal.type_keys("\r");
    let mut document = json!({"session_id":id,"name":"check-parser","description":"Assess parser compatibility","nodes":[
        {"id":"inspect","title":"Inspect parser","prompt":"Inspect parser examples","expected_result":"List examples",
         "model":"survey-model","provider":"fixture","effort":"low","toolsets":["file"],"depends_on":[]},
        {"id":"review","title":"Review examples","prompt":"Assess the examples","expected_result":"Summarize compatibility",
         "model":"review-model","provider":"fixture","effort":"medium","toolsets":["todo"],"depends_on":["inspect"]},
        {"id":"inputs","title":"Check inputs","prompt":"Check input coverage","expected_result":"List input gaps",
         "model":"survey-model","provider":"fixture","effort":"low","toolsets":["file"],"depends_on":["inspect"]},
        {"id":"summary","title":"Write summary","prompt":"Summarize both reviews","expected_result":"A combined report",
         "model":"review-model","provider":"fixture","effort":"medium","toolsets":["todo"],"depends_on":["review","inputs"]}
    ]});
    if let Some(check) = check {
        document["check"] = json!(check);
    }
    let draft = publish_plan(gateway, 0, home.path(), &document);
    assert!(
        terminal.wait_for_text("Hyper plan · Choose how to review", limit),
        "{}",
        terminal.screen_text()
    );
    (terminal, draft)
}

#[test]
fn hyper_chooser_stays_in_chat_and_keeps_keyboard_navigation_at_minimum_size() {
    let limit = Duration::from_secs(10);
    let home = temp_home();
    let gateway = StandaloneGateway::start(home.path());
    let (mut terminal, _) = open_review_choice(&home, &gateway);
    assert!(
        !terminal.screen().alternate_screen(),
        "{}",
        terminal.screen_text()
    );
    assert!(
        wait_for(&terminal, limit, |frame| {
            let Some((above, below)) = frame.split_once("Hyper plan · Choose how to review")
            else {
                return false;
            };
            above.contains("parser compatibility")
                && below.contains("Hyper workflow")
                && below.contains("> [C] Auto-plan in chat")
        }),
        "{}",
        terminal.screen_text()
    );

    let screen = terminal.screen();
    let (_, cols) = screen.size();
    let top = screen
        .rows(0, cols)
        .position(|line| line.contains("Hyper plan · Choose"))
        .unwrap();
    for y in top..top + 6 {
        for x in 0..cols {
            let cell = screen.cell(y as u16, x).unwrap();
            if cell.contents().trim().is_empty() {
                assert_eq!(cell.bgcolor(), vt100::Color::Default, "blank at {x},{y}");
            }
        }
    }

    terminal.resize(8, 32);
    assert!(
        terminal.wait_for_text("Hyper plan · Review", limit),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys("\x1b[B");
    assert!(
        wait_for(&terminal, limit, |frame| {
            frame.contains("[C] Auto-plan in chat")
                && frame.contains("> [P] Open populated planner")
                && frame.contains("[G] Dependency graph")
                && frame.contains("↑↓")
                && frame.contains("Enter")
                && frame.contains("C/P/G")
        }),
        "{}",
        terminal.screen_text()
    );
    assert!(!terminal.screen().alternate_screen());
    terminal.type_keys("\r");
    assert!(terminal.wait_for_text("Hyper planner", limit));
    assert!(terminal.screen().alternate_screen());
    terminal.resize(38, 136);
    assert!(terminal.wait_for_text("Inspect parser", limit));
    terminal.type_keys("\x1b");
    wait_for_chat(&terminal, "Type yes to approve", limit);
    assert!(!terminal.screen().alternate_screen());
    assert_eq!(gateway.requests("prompt.submit").len(), 1);
}

#[test]
fn hyper_chooser_escape_keeps_the_workspace_and_returns_to_chat() {
    let limit = Duration::from_secs(10);
    let home = temp_home();
    std::fs::write(
        home.path().join(".talaria/config.toml"),
        "[fleet]\nenabled = false\n[ui]\nwork_panel = true\n",
    )
    .unwrap();
    let gateway = StandaloneGateway::start(home.path());
    let (mut terminal, _) = open_review_choice(&home, &gateway);
    assert!(
        wait_for(&terminal, limit, |frame| {
            frame.contains("Hyper workflow") && frame.contains("parser compatibility")
        }),
        "{}",
        terminal.screen_text()
    );
    assert!(terminal.screen().alternate_screen());
    terminal.type_keys("\x1b");
    wait_for_chat(&terminal, "Type yes to approve", limit);
    assert!(terminal.screen().alternate_screen());
    assert_eq!(gateway.requests("prompt.submit").len(), 1);
}

#[test]
fn enter_approves_a_check_only_when_the_window_shows_all_of_it() {
    let limit = Duration::from_secs(10);
    let home = temp_home();
    let gateway = StandaloneGateway::start(home.path());
    let check = "cargo test --workspace --all-features && cargo clippy --all-targets";
    let (mut terminal, draft) = open_review_choice_with(&home, &gateway, Some(check));
    terminal.type_keys("p");
    assert!(terminal.wait_for_text("Inspect parser", limit));
    assert!(
        terminal
            .screen_text()
            .contains("Check        cargo test --workspace")
    );
    terminal.resize(8, 32);
    assert!(
        terminal.wait_for_text("^S Save", limit),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys("\x01");
    assert!(
        wait_for(&terminal, limit, |frame| {
            frame.contains("The check does not fit") && !frame.contains("Enter Approve")
        }),
        "{}",
        terminal.screen_text()
    );
    // Nothing happens on Enter: the next key still goes back to the planner. The window changes
    // only then, because a key at the same moment can make the program miss the new size.
    terminal.type_keys("\r\x1b");
    assert!(
        terminal.wait_for_text("^S Save", limit),
        "{}",
        terminal.screen_text()
    );
    terminal.resize(24, 80);
    assert!(
        terminal.wait_for_text("Plan overview", limit),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys("\x01");
    assert!(
        wait_for(&terminal, limit, |frame| {
            frame.contains(check) && frame.contains("Enter Approve")
        }),
        "{}",
        terminal.screen_text()
    );
    assert_eq!(gateway.requests("prompt.submit").len(), 1);
    terminal.type_keys("\r");
    let approved = gateway
        .wait_request("prompt.submit", 1, limit)
        .expect("the approval of a check that can be read");
    let digest = talaria_workflow::hivecode_plan::revision(&std::fs::read(draft).unwrap());
    let text = approved.params["text"].as_str().unwrap();
    assert!(text.contains(&format!("--plan-revision {digest}")));
}

#[test]
fn hivecode_chat_review_approves_the_displayed_revision() {
    let limit = Duration::from_secs(10);
    let home = temp_home();
    let gateway = StandaloneGateway::start(home.path());
    let (mut terminal, draft) = open_review_choice(&home, &gateway);
    assert!(!terminal.screen().alternate_screen());
    terminal.type_keys("c");
    wait_for_chat(&terminal, "Type yes to approve", limit);
    assert!(!terminal.screen().alternate_screen());
    assert_eq!(gateway.requests("prompt.submit").len(), 1);
    terminal.type_keys("\x1b[200~yes\x1b[201~\r");
    let approved = gateway
        .wait_request("prompt.submit", 1, limit)
        .expect("approval from chat");
    let digest = talaria_workflow::hivecode_plan::revision(&std::fs::read(draft).unwrap());
    assert!(
        approved.params["text"]
            .as_str()
            .unwrap()
            .contains(&format!("--plan-revision {digest}"))
    );
}

/// The complete card, including its blank cells and edge junctions, carries focus.
fn assert_focused_card(screen: &vt100::Screen, id: &str) {
    let (_, width) = screen.size();
    let marker = format!("> {id} ");
    let (row, line) = screen
        .rows(0, width)
        .enumerate()
        .find(|(_, line)| line.contains(&marker))
        .expect("focused card title");
    let (before, after) = line.split_once(&marker).unwrap();
    let left = before.rfind(['┌', '╭', '╔', '+']).unwrap();
    let right = after.find(['┐', '╮', '╗', '+']).unwrap();
    let x = before[..left].chars().count();
    let end = before.chars().count() + marker.chars().count() + after[..right].chars().count();
    for y in row..row + 3 {
        for col in x..=end {
            assert!(
                screen.cell(y as u16, col as u16).unwrap().inverse(),
                "unhighlighted cell ({col}, {y}) in {id}"
            );
        }
    }
    let inverted = (0..screen.size().0)
        .flat_map(|y| (0..width).map(move |x| screen.cell(y, x).unwrap()))
        .filter(|cell| cell.inverse())
        .count();
    assert_eq!(inverted, (end - x + 1) * 3, "only {id} is highlighted");
}

#[test]
fn graph_review_opens_an_assignment_and_returns_to_its_card() {
    let limit = Duration::from_secs(10);
    let home = temp_home();
    std::fs::write(
        home.path().join(".talaria/config.toml"),
        "[fleet]\nenabled = false\n[ui]\nmouse = true\n[theme]\nfile = 'homebrew'\ncolors = 'truecolor'\n",
    )
    .unwrap();
    let gateway = StandaloneGateway::start(home.path());
    let (mut terminal, _) = open_review_choice(&home, &gateway);
    assert!(!terminal.screen().alternate_screen());
    terminal.type_keys("g");
    assert!(
        wait_for(&terminal, limit, |frame| {
            frame.contains("Hyper graph · check-parser")
                && frame.contains("Branch map")
                && frame.contains("Inspector")
                && frame.contains("> check-parser ")
        }),
        "{}",
        terminal.screen_text()
    );
    assert!(terminal.screen().alternate_screen());
    assert_focused_card(&terminal.screen(), "check-parser");
    terminal.type_keys("\x1b[C\x1b[C\x1b[B");
    assert!(
        wait_for(&terminal, limit, |frame| {
            frame.contains("Check input coverage")
                && frame.contains("> inputs ")
                && frame.contains("Check inputs")
                && frame.contains("⋈ Write summary")
                && frame.contains("↗ Reference")
        }),
        "{}",
        terminal.screen_text()
    );
    assert_focused_card(&terminal.screen(), "inputs");
    terminal.type_keys("\r");
    assert!(terminal.wait_for_text("Assignment ID", limit));
    terminal.type_keys("\x1b");
    // The terminal can receive the header before the selected assignment's details.
    assert!(
        wait_for(&terminal, limit, |frame| {
            frame.contains("Branch map")
                && frame.contains("Check input coverage")
                && frame.contains("> inputs ")
        }),
        "{}",
        terminal.screen_text()
    );
    assert_focused_card(&terminal.screen(), "inputs");
    let frame = terminal.screen_text();
    let (x, y) = frame
        .lines()
        .enumerate()
        .find_map(|(row, line)| {
            line.split_once("Review examples")
                .map(|(before, _)| (before.chars().count() + 1, row + 1))
        })
        .expect("visible sibling card");
    terminal.type_keys(&format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m"));
    assert!(
        terminal.wait_for_text("Assess the examples", limit),
        "{}",
        terminal.screen_text()
    );
    assert_focused_card(&terminal.screen(), "review");
    terminal.type_keys("\x01");
    assert!(terminal.wait_for_text("Approve this saved revision", limit));
    terminal.type_keys("\x1b");
    assert!(terminal.wait_for_text("Branch map", limit));
    terminal.resize(12, 43);
    assert!(terminal.wait_for_text("→", limit));
    terminal.type_keys("g");
    assert!(terminal.wait_for_text("Assignment ID", limit));
    terminal.type_keys("g");
    assert!(terminal.wait_for_text("Branch map", limit));
    terminal.resize(38, 136);
    assert!(terminal.wait_for_text("Assess the examples", limit));
    terminal.type_keys("\x1b");
    wait_for_chat(&terminal, "Type yes to approve", limit);
    assert!(!terminal.screen().alternate_screen());
    assert_eq!(gateway.requests("prompt.submit").len(), 1);
}

#[test]
fn graph_focus_follows_a_reference_without_color() {
    let home = temp_home();
    std::fs::write(
        home.path().join(".talaria/config.toml"),
        "[fleet]\nenabled = false\n[theme]\nfile = 'homebrew'\ncolors = 'none'\n",
    )
    .unwrap();
    let gateway = StandaloneGateway::start(home.path());
    let (mut terminal, _) = open_review_choice(&home, &gateway);
    let limit = Duration::from_secs(10);
    terminal.type_keys("g");
    assert!(terminal.wait_for_text("Branch map", limit));
    terminal.type_keys("\x1b[C\x1b[C\x1b[B\x1b[C");
    assert!(terminal.wait_for_text("Reference · summary", limit));
    let screen = terminal.screen();
    assert_focused_card(&screen, "summary");
    let (height, width) = screen.size();
    assert!((0..height).all(|y| (0..width).all(|x| {
        let cell = screen.cell(y, x).unwrap();
        cell.fgcolor() == vt100::Color::Default && cell.bgcolor() == vt100::Color::Default
    })));
    terminal.type_keys("\x1b[C");
    assert!(terminal.wait_for_text("Assignment · summary", limit));
    assert_focused_card(&terminal.screen(), "summary");
}

#[test]
fn hivecode_planner_round_trip_in_the_terminal() {
    let limit = Duration::from_secs(10);
    let home = temp_home();
    let gateway = StandaloneGateway::start(home.path());
    let (mut terminal, _) = open_review_choice(&home, &gateway);
    assert!(!terminal.screen().alternate_screen());
    terminal.type_keys("p");
    assert!(
        terminal.wait_for_text("Inspect parser", limit),
        "{}",
        terminal.screen_text()
    );
    assert!(terminal.screen().alternate_screen());
    // Change the survey model in the editor, then ask chat to change a different assignment.
    // This gateway lists no models, so the Route control takes the route as typed.
    terminal.type_keys("\x1b[C\x1b[B\x1b[B\x1b[B\x1b[B\r");
    assert!(
        terminal.wait_for_text("Route >", limit),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys("survey-model-edited on fixture\r\x13");
    assert!(
        terminal.wait_for_text("Saved.", limit),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys("\x1b");
    wait_for_chat(&terminal, "/hyper plan", limit);
    assert!(!terminal.screen().alternate_screen());
    gateway.hold("prompt.submit");
    terminal.type_keys(
        "\x1b[200~Give the reviewer high effort and rename it Review contracts\x1b[201~",
    );
    assert!(terminal.wait_for_text("Give the reviewer high effort", limit));
    terminal.type_keys("\r");
    let request = gateway
        .wait_request("prompt.submit", 1, limit)
        .expect("plan revision request");
    let baseline = request.params["text"]
        .as_str()
        .unwrap()
        .split('"')
        .map(std::path::Path::new)
        .find(|path| path.to_string_lossy().ends_with(".plan.json") && path.is_file())
        .expect("saved baseline for the requested correction");
    let mut document: serde_json::Value =
        serde_json::from_slice(&std::fs::read(baseline).unwrap()).unwrap();
    assert_eq!(document["nodes"][0]["model"], "survey-model-edited");
    document["nodes"][1]["title"] = json!("Review contracts");
    document["nodes"][1]["effort"] = json!("high");
    let revised = publish_plan(&gateway, 1, home.path(), &document);
    assert!(
        terminal.wait_for_text("Hyper planner · check-parser", limit),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys("\x1b[H");
    assert!(
        terminal.wait_for_text("Review contracts", limit),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys("\x01");
    assert!(
        terminal.wait_for_text("Approve this saved revision", limit),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys("\r");
    let approval = gateway
        .wait_request("prompt.submit", 2, limit)
        .unwrap_or_else(|| panic!("approval was not submitted: {}", terminal.screen_text()));
    let digest = talaria_workflow::hivecode_plan::revision(&std::fs::read(&revised).unwrap());
    let text = approval.params["text"].as_str().unwrap();
    assert!(
        text.contains(&format!("--plan-revision {digest}")),
        "{text}"
    );
    terminal.type_keys("\x03");
    let _ = terminal.finish(limit);
}

#[test]
fn building_block_shows_each_step_and_leaves_one_line_when_stopped() {
    let home = temp_home();
    let gateway = StandaloneGateway::start(home.path());
    let id = format!("local-5ee5a130{}", "0".repeat(56));
    let mut snapshot = mock_gateway::recorded_resume_snapshot();
    snapshot["session_id"] = json!(id);
    snapshot["stored_session_id"] = json!(id);
    snapshot["prompts"] = json!([]);
    snapshot["running"] = json!(false);
    gateway.set_resume_snapshot(snapshot);
    // The routed prompt starts a turn that writes a workflow script and keeps running.
    let mut write = fixture_event(Fixture::Approval, "tool.start");
    write["params"]["payload"]["name"] = json!("write_file");
    write["params"]["payload"]["tool_name"] = json!("write_file");
    write["params"]["payload"]["context"] = json!("fixture.workflow");
    write["params"]["payload"]["args"] = json!({
        "path": "/home/fixture/.talaria/drafts/fixture.workflow",
        "content": "export const meta = {name:'fixture', description:'fixture'};"
    });
    gateway.replay_after(
        "prompt.submit",
        vec![fixture_event(Fixture::Approval, "message.start"), write],
    );
    gateway.replay_after(
        "session.interrupt",
        vec![fixture_event(Fixture::Interrupted, "message.complete")],
    );

    let mut terminal = Launch::new(home.path())
        .args(&["--hyper", "--resume", &id, "--profile", "fixture"])
        .answer_queries()
        .spawn();
    assert!(
        terminal.wait_for_text("── Resumed: ", Duration::from_secs(10)),
        "the session never opened:\n{}",
        terminal.screen_text()
    );
    terminal.type_keys("\x1b[200~fix the parser\x1b[201~");
    assert!(terminal.wait_for_text("fix the parser", Duration::from_secs(10)));
    terminal.type_keys("\r");
    assert!(
        wait_for(&terminal, Duration::from_secs(10), |screen| {
            screen.contains("⚙ Hyper · building a workflow · ")
                && screen.contains("Step 2 of 5: writing the workflow script · fixture.workflow")
        }),
        "no building block while the workflow script is written:\n{}",
        terminal.screen_text()
    );
    let screen = terminal.screen_text();
    assert!(
        !screen.contains("handling this prompt as a workflow"),
        "the block replaces the interim line:\n{screen}"
    );

    // Esc asks for a second press before it interrupts.
    terminal.type_keys("\x1b");
    assert!(terminal.wait_for_text("again to interrupt", Duration::from_secs(10)));
    terminal.type_keys("\x1b");
    assert!(
        gateway
            .wait_request("session.interrupt", 0, Duration::from_secs(10))
            .is_some(),
        "the interrupt key sent no interrupt"
    );
    assert!(
        wait_for(&terminal, Duration::from_secs(10), |screen| {
            screen.contains(
                "Hyper stopped: interrupted while writing the workflow script (fixture.workflow) after",
            ) && !screen.contains("building a workflow")
        }),
        "the stopped build left no line, or the block stayed:\n{}",
        terminal.screen_text()
    );
    // The block is gone and the screen is idle: nothing is drawn while nothing changes.
    terminal.settle();
    let settled = terminal.raw_output().len();
    std::thread::sleep(Duration::from_millis(1_500));
    let idle = terminal.raw_output().len() - settled;
    assert_eq!(idle, 0, "the idle screen wrote {idle} bytes");

    terminal.type_keys("\x03");
    let _ = terminal.finish(Duration::from_secs(10));
}
