//! A yes for the whole session through the binary: what starts by itself, what its files say,
//! and what still asks.
#![cfg(unix)]

use crate::{
    mock_gateway::{Submission, recorded_resume_snapshot},
    support::{Launch, Terminal},
    workflow_swarm_resume::{Place, Runner},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

const WAIT: Duration = Duration::from_secs(30);
const STANDS: &str = "Your yes for this session is on.";
const ASKS: &str = "Choose how to review";

fn chat_id() -> String {
    format!("local-5ee5a152{}", "0".repeat(56))
}

/// A chat with Hyper on in a repository, and a budget in the staffing table.
fn chat(place: &Place) -> Terminal {
    let staffing = "[budget]\ntokens = 120000\n[defaults]\ntier = 'cheap'\n[tiers.cheap]\n\
        model = 'scripted-model'\nprovider = 'scripted'\neffort = 'low'\n";
    fs::write(place.path("config/staffing.toml"), staffing).unwrap();
    let config = "[fleet]\nenabled = false\n";
    fs::write(place.path("config/config.toml"), config).unwrap();
    let id = chat_id();
    let work = place.path("repo");
    let mut snapshot = recorded_resume_snapshot();
    snapshot["session_id"] = json!(id);
    snapshot["stored_session_id"] = json!(id);
    snapshot["prompts"] = json!([]);
    snapshot["running"] = json!(false);
    snapshot["info"]["cwd"] = json!(work);
    snapshot["info"]["model"] = json!("scripted-model");
    snapshot["info"]["provider"] = json!("scripted");
    place.gateway.set_resume_snapshot(snapshot);
    let mut terminal = Launch::new(&place.path(""))
        .path_prefix(&place.path("bin"))
        .hermes_home(&place.path("gateway"))
        .env(
            "TALARIA_CONFIG_DIR",
            &place.path("config").to_string_lossy(),
        )
        .env("TALARIA_RUNS_DIR", &place.path("runs").to_string_lossy())
        .args(&["--hyper", "--resume", &id, "--profile", "fixture"])
        .cwd(&work)
        .size(40, 120)
        .answer_queries()
        .spawn();
    shows(&mut terminal, "── Resumed:");
    terminal
}

fn shows(terminal: &mut Terminal, words: &str) {
    let is_shown = terminal.wait_for_text(words, WAIT);
    assert!(is_shown, "{words}:\n{}", terminal.screen_text());
}

/// One key after the other, as a person types.
fn types(terminal: &mut Terminal, text: &str) {
    for key in text.chars() {
        terminal.type_keys(&key.to_string());
        std::thread::sleep(Duration::from_millis(40));
    }
    std::thread::sleep(Duration::from_millis(250));
    terminal.type_keys("\r");
}

fn runs(place: &Place) -> Vec<PathBuf> {
    let runs = fs::read_dir(place.path("runs")).into_iter().flatten();
    let mut runs: Vec<_> = runs.map(|run| run.unwrap().path()).collect();
    runs.sort();
    runs
}

/// The folder of a run is there a moment before its manifest.
fn manifest(place: &Place, run: &Path) -> Value {
    let path = run.join("manifest.json");
    place.wait_for("the manifest", || path.exists());
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// What this chat sent to its lead.
fn sent(place: &Place) -> Vec<Value> {
    let chat = json!(chat_id());
    let sent = place.gateway.requests("prompt.submit").into_iter();
    sent.map(|request| request.params)
        .filter(|params| params["session_id"] == chat)
        .collect()
}

fn happens(place: &Place, admission: &str, generation: usize, kind: &str, mut payload: Value) {
    let chat = place.gateway.requests("session.resume")[0].connection;
    payload["prompt_id"] = json!(format!("prompt-{generation}"));
    payload["execution_generation"] = json!(generation);
    let params = json!({"type": kind, "authority_epoch": 1, "execution_generation": generation,
        "admission_id": admission, "timestamp": 1_761_177_600.0, "payload": payload});
    let events = [json!({ "params": params })];
    place.gateway.replay_in(&chat_id(), chat, &events);
}

/// The lead answers the prompt number `nth` of the chat with a plan of this name.
fn answers(place: &Place, nth: usize, name: &str, check: Option<&str>) -> PathBuf {
    let file = publishes(place, nth, name, check);
    ends(place, nth, "Here is the plan.");
    file
}

fn publishes(place: &Place, nth: usize, name: &str, check: Option<&str>) -> PathBuf {
    place.wait_for("the prompt", || sent(place).len() > nth);
    let prompt = sent(place).remove(nth);
    let text = prompt["text"].as_str().unwrap();
    let is_plan = |path: &&Path| path.to_string_lossy().ends_with(".plan.json") && !path.exists();
    let file = text.split('"').map(Path::new).find(is_plan).expect(text);
    let mut plan = json!({"session_id": chat_id(), "name": name, "description": "Read it",
        "nodes": [{"id": "read", "title": "Read it", "prompt": "Read the parser.",
            "expected_result": "What it does", "model": "scripted-model", "provider": "scripted",
            "effort": "low", "toolsets": ["todo"], "depends_on": []}]});
    if let Some(check) = check {
        plan["check"] = json!(check);
    }
    fs::write(file, plan.to_string()).unwrap();
    file.to_owned()
}

/// The turn of the prompt number `nth` of the chat runs and ends.
fn ends(place: &Place, nth: usize, text: &str) {
    place.wait_for("the prompt", || sent(place).len() > nth);
    let submission = &sent(place)[nth]["submission_id"];
    let is_it = |admitted: &Submission| json!(admitted.submission_id) == *submission;
    let at = || place.gateway.submissions().iter().position(is_it);
    place.wait_for("the admission", || at().is_some());
    let admission = format!("adm-{}", at().unwrap() + 1);
    let start = json!({"user_submission_id": submission});
    happens(place, &admission, nth + 1, "message.start", start);
    let row = [nth * 2 + 1];
    let end = json!({"text": text, "status": "complete", "persisted_turn": {"complete": true,
        "row_ids": row, "user_row_ids": row, "submission_id": submission}});
    happens(place, &admission, nth + 1, "message.complete", end);
}

fn says_yes(terminal: &mut Terminal, limit: &str) {
    types(terminal, &format!("/session-yes on{limit}"));
    shows(terminal, "Run /session-yes on again within 30 seconds");
    assert!(!terminal.screen_text().contains(STANDS));
    types(terminal, "/session-yes on");
    shows(terminal, STANDS);
    shows(terminal, "session yes");
}

#[test]
fn a_plan_starts_by_itself_and_its_files_say_so() {
    let place = Place::new();
    let mut terminal = chat(&place);
    says_yes(&mut terminal, " 900k");
    types(&mut terminal, "Read the parser");
    let file = answers(&place, 0, "first", None);
    place.wait_for("the run", || !runs(&place).is_empty());
    let run = runs(&place).remove(0);
    let _runner = Runner(run.clone());
    shows(
        &mut terminal,
        "Started under your yes for this session: the plan first",
    );
    // The budget of the staffing table holds as well, and it is lower.
    shows(&mut terminal, "at most 120,000 tokens");
    let manifest = manifest(&place, &run);
    let revision = talaria_workflow::hivecode_plan::revision(&fs::read(&file).unwrap());
    let policy = &manifest["approval_policy"];
    assert_eq!(
        policy["session_yes"]["revision"],
        json!(revision),
        "{policy}"
    );
    assert_eq!(policy["session_yes"]["tokens"], 120_000, "{policy}");
    // The lead hears of this one plan, and of nothing that stands.
    place.wait_for("the word to the lead", || sent(&place).len() > 1);
    let told = sent(&place)[1]["text"].as_str().unwrap().to_owned();
    assert!(
        told.contains(&revision) && told.contains("120,000"),
        "{told}"
    );
    ends(&place, 1, "It runs.");

    // The same plan again is started once under the yes, and then it asks.
    types(&mut terminal, "And once more");
    answers(&place, 2, "first", None);
    shows(&mut terminal, "a run of this plan is there already:");
    shows(&mut terminal, ASKS);
    assert_eq!(runs(&place).len(), 1);
    terminal.type_keys("\x1b");
    shows(&mut terminal, "Type yes to approve");

    // The lead can wait for the end of a run that it did not start.
    let id = run.file_name().unwrap().to_str().unwrap();
    let mut result = place.workflow(&["result", id, "--wait"]);
    let mut result = result.spawn().unwrap();
    std::thread::sleep(Duration::from_secs(3));
    assert!(result.try_wait().unwrap().is_none(), "the run still works");
    place
        .gateway
        .end_turn("Read the parser.", Ok("It reads tokens."));
    let result = result.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success(), "{result:?}");
    assert!(said.contains("It reads tokens."), "{said}");

    // The key takes the yes back, and the next plan asks.
    terminal.type_keys("\x1by");
    shows(&mut terminal, "Your yes for this session is off.");
    types(&mut terminal, "Read the lexer");
    answers(&place, 3, "second", None);
    shows(&mut terminal, "Hyper planner · second");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(runs(&place).len(), 1, "{}", terminal.screen_text());
}

/// The lead types the start command itself, in the turn in which it wrote the plan.
#[test]
fn a_plan_that_the_lead_started_itself_is_not_started_again() {
    let place = Place::new();
    let mut terminal = chat(&place);
    says_yes(&mut terminal, "");
    types(&mut terminal, "Read the parser");
    let file = publishes(&place, 0, "first", None);
    let revision = talaria_workflow::hivecode_plan::revision(&fs::read(&file).unwrap());
    let path = file.to_str().unwrap();
    let mut start = place.workflow(&["run", path, "--plan-revision", &revision, "--detach"]);
    let started = start.output().unwrap();
    assert!(started.status.success(), "{started:?}");
    let run = runs(&place).remove(0);
    let _runner = Runner(run.clone());
    ends(&place, 0, "It runs.");
    let id = run.file_name().unwrap().to_str().unwrap();
    shows(
        &mut terminal,
        &format!("a run of this plan is there already: {id}."),
    );
    shows(&mut terminal, "so your yes does not cover it.");
    shows(&mut terminal, ASKS);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(runs(&place).len(), 1, "{}", terminal.screen_text());
    let policy = &manifest(&place, &run)["approval_policy"];
    assert!(policy["session_yes"].is_null(), "{policy}");
}

/// An agent that is told of the run can still type the start command.
#[test]
fn the_lead_starts_no_second_run_beside_the_one_of_the_yes() {
    let place = Place::new();
    let mut terminal = chat(&place);
    says_yes(&mut terminal, "");
    types(&mut terminal, "Read the parser");
    let file = answers(&place, 0, "first", None);
    shows(&mut terminal, "the plan first (run ");
    let run = runs(&place).remove(0);
    let _runner = Runner(run.clone());
    let revision = talaria_workflow::hivecode_plan::revision(&fs::read(&file).unwrap());
    let path = file.to_str().unwrap();
    let mut start = place.workflow(&["run", path, "--plan-revision", &revision, "--detach"]);
    let refused = start.output().unwrap();
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
    let id = run.file_name().unwrap().to_str().unwrap();
    let why = format!("Talaria started this plan already, and it still runs: {id}");
    let told = String::from_utf8(refused.stderr).unwrap();
    assert!(told.contains(&why), "{told}");
    assert_eq!(runs(&place), [run]);
}

/// A terminal that does not mark what is pasted sends it as keys, all at once.
#[test]
fn a_pasted_yes_gives_nothing_and_a_new_check_asks() {
    let place = Place::new();
    let mut terminal = chat(&place);
    for _ in 0..2 {
        terminal.type_keys("\x1b[200~/session-yes on\x1b[201~");
        std::thread::sleep(Duration::from_millis(400));
        terminal.type_keys("\r");
        shows(&mut terminal, "counts only when you type it yourself");
        std::thread::sleep(Duration::from_millis(300));
    }
    assert!(!terminal.screen_text().contains(STANDS));
    says_yes(&mut terminal, "");
    types(&mut terminal, "Read the parser");
    answers(&place, 0, "checked", Some("cargo test --workspace"));
    shows(
        &mut terminal,
        "you have not approved this check in this session",
    );
    shows(&mut terminal, ASKS);
    std::thread::sleep(Duration::from_secs(1));
    assert!(runs(&place).is_empty(), "{}", terminal.screen_text());
}

/// The first swarm is approved on the screen, together with the yes. The second one starts on
/// Ctrl+A, and the files of both say that the yes covered them.
#[test]
fn a_swarm_starts_on_ctrl_a_once_the_yes_stands() {
    let place = Place::new();
    let mut terminal = chat(&place);
    writes_charter(&mut terminal, "Find out why two requests go out.");
    terminal.type_keys("\x01");
    shows(&mut terminal, "s Yes for this session");
    std::thread::sleep(Duration::from_secs(1));
    terminal.type_keys("s");
    shows(&mut terminal, "Most tokens for each plan");
    std::thread::sleep(Duration::from_secs(1));
    assert!(runs(&place).is_empty());
    terminal.type_keys("\r");
    place.wait_for("the first run", || !runs(&place).is_empty());
    let first = runs(&place).remove(0);
    let _runner = Runner(first.clone());
    is_marked(&place, &first);
    // The view of the swarm is open.
    shows(&mut terminal, "started under your yes for this session");
    terminal.type_keys("\x1b");
    shows(&mut terminal, STANDS);

    writes_charter(&mut terminal, "Find out who draws the footer twice.");
    terminal.type_keys("\x01");
    place.wait_for("the second run", || runs(&place).len() == 2);
    let second = runs(&place).into_iter().find(|run| *run != first).unwrap();
    let _runner = Runner(second.clone());
    is_marked(&place, &second);
    shows(&mut terminal, "started under your yes for this session");
    // The chat itself said nothing to its model.
    assert!(sent(&place).is_empty());
}

fn is_marked(place: &Place, run: &Path) {
    let manifest = manifest(place, run);
    let policy = &manifest["approval_policy"];
    let revision = &policy["session_yes"]["revision"];
    assert!(revision.is_string(), "{policy}");
    assert_eq!(*revision, policy["charter"]["revision"], "{policy}");
}

fn writes_charter(terminal: &mut Terminal, goal: &str) {
    types(terminal, &format!("/swarm {goal}"));
    shows(terminal, "● 1 row needs you");
    terminal.type_keys("\r");
    shows(terminal, "> Effort");
    terminal.type_keys("\x1b[C");
    shows(terminal, "ready to start");
    terminal.type_keys("\x1b");
    shows(terminal, "Ctrl+A Approve and start");
}
