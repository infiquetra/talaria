//! `/swarm` through the binary: one sentence becomes a charter on disk, and the two commands that
//! the screen gives work in a shell.
#![cfg(unix)]

use crate::{
    mock_gateway::{StandaloneGateway, recorded_resume_snapshot},
    support::{Launch, Terminal},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(10);
const COMMAND: &str = "/swarm Find out why two requests go out.";
const STAFFING: &str = "[defaults]\ntier = 'cheap'\n[tiers.cheap]\nmodel = 'small'\n\
    provider = 'two'\neffort = 'low'\n";

fn git(folder: &Path, args: &[&str]) {
    let mut git = Command::new("git");
    git.args(["-c", "user.name=t", "-c", "user.email=t@t"]);
    git.args(["-c", "commit.gpgsign=false"]);
    let done = git.current_dir(folder).args(args).output().unwrap();
    assert!(done.status.success(), "{done:?}");
}

/// The text that the program put on the clipboard at the `nth` time.
fn copied(terminal: &Terminal, nth: usize) -> String {
    let deadline = Instant::now() + WAIT;
    let encoded = loop {
        let raw = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
        let text = raw.split("\x1b]52;c;").nth(nth);
        match text.and_then(|text| text.split_once(['\x07', '\x1b'])) {
            Some((text, _)) => break text.to_owned(),
            None => assert!(Instant::now() < deadline, "{}", terminal.screen_text()),
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let decode = format!("printf %s '{encoded}' | base64 --decode");
    let text = Command::new("/bin/sh").args(["-c", &decode]).output();
    String::from_utf8(text.unwrap().stdout).unwrap()
}

/// A command in a shell of the same person, in another folder and without a gateway.
fn shell(home: &Path, command: &str) -> Output {
    let program = Path::new(env!("CARGO_BIN_EXE_talaria")).parent().unwrap();
    let path = format!("{}:/usr/bin:/bin", program.display());
    let elsewhere = home.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let mut shell = Command::new("/bin/sh");
    shell.env_clear().env("PATH", path).env("HOME", home);
    shell.env("HERMES_HOME", &elsewhere).current_dir(&elsewhere);
    shell.args(["-c", command]).output().unwrap()
}

/// The program in a folder with a commit and a new file, and the gateway that it talks to.
fn open(home: &Path, config_reply: Value) -> (StandaloneGateway, Terminal) {
    let work = home.join("my work");
    fs::create_dir_all(home.join(".talaria")).unwrap();
    fs::create_dir(&work).unwrap();
    let config = "[fleet]\nenabled = false\n";
    fs::write(home.join(".talaria/config.toml"), config).unwrap();
    fs::write(home.join(".talaria/staffing.toml"), STAFFING).unwrap();
    git(&work, &["init", "-q"]);
    git(&work, &["commit", "-q", "--allow-empty", "-m", "one"]);
    fs::write(work.join("new"), "").unwrap();

    let gateway = StandaloneGateway::start(home);
    gateway.set_config_reply(config_reply);
    let id = format!("local-5ee5a151{}", "0".repeat(56));
    let mut snapshot = recorded_resume_snapshot();
    snapshot["session_id"] = json!(id);
    snapshot["stored_session_id"] = json!(id);
    snapshot["prompts"] = json!([]);
    snapshot["running"] = json!(false);
    snapshot["info"]["cwd"] = json!(work);
    snapshot["info"]["model"] = json!("big");
    snapshot["info"]["provider"] = json!("one");
    gateway.set_resume_snapshot(snapshot);
    let mut terminal = Launch::new(home)
        .args(&["--resume", &id, "--profile", "fixture"])
        .cwd(&work)
        .size(40, 120)
        .answer_queries()
        .spawn();
    assert!(terminal.wait_for_text("── Resumed:", WAIT));
    (gateway, terminal)
}

/// Press a key and wait for what it shows.
fn press(terminal: &mut Terminal, key: &str, shown: &str) {
    terminal.type_keys(key);
    let is_shown = terminal.wait_for_text(shown, WAIT);
    assert!(is_shown, "{shown}:\n{}", terminal.screen_text());
}

#[test]
fn one_sentence_becomes_a_charter_that_a_shell_can_check_and_start() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let (gateway, mut terminal) = open(home, json!({}));
    press(&mut terminal, COMMAND, COMMAND);
    // Longer than an Enter still counts as part of a paste.
    std::thread::sleep(Duration::from_millis(250));
    press(&mut terminal, "\r", "1 changed file here is not in it.");
    assert!(terminal.screen_text().contains("● 1 row needs you"));

    // The session has no effort, so the coordinator gets one on its page.
    press(&mut terminal, "\r", "> Effort");
    press(&mut terminal, "\x1b[C", "not started yet");
    press(&mut terminal, "\x1b", "Enter Model, effort, tools");
    // The command is there once the effort is in the file.
    press(&mut terminal, "s", "--charter-revision");
    terminal.type_keys("\r");
    let start = copied(&terminal, 1);
    press(&mut terminal, "\x1b[A", "> Check it");
    terminal.type_keys("\r");
    let check = copied(&terminal, 2);
    let (_, revision) = start.split_once("--charter-revision ").unwrap();
    let (revision, folder) = revision.split_once(' ').unwrap();

    let checked = shell(home, &check);
    let said = String::from_utf8_lossy(&checked.stdout);
    assert!(
        checked.status.success() && said.contains(revision),
        "{checked:?}"
    );
    // Everything up to the gateway is right.
    assert_eq!(folder, "--cwd ~/'my work' --profile fixture");
    let started = shell(home, &start);
    let said = String::from_utf8_lossy(&started.stderr);
    assert!(said.starts_with("gateway not found"), "{started:?}");
    // Writing a charter costs nothing.
    assert!(gateway.requests("prompt.submit").is_empty());
}

/// What was applied and has no file is in one that the terminal names once the screen is gone.
#[test]
fn a_change_that_could_not_be_saved_outlives_the_program() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let (_gateway, mut terminal) = open(home, json!({}));
    press(&mut terminal, COMMAND, COMMAND);
    std::thread::sleep(Duration::from_millis(250));
    press(&mut terminal, "\r", "1 changed file here is not in it.");
    fs::rename(home.join(".talaria/drafts"), home.join("away")).unwrap();
    press(&mut terminal, "\r", "> Effort");
    press(&mut terminal, "\x1b[C", "Not saved");
    press(&mut terminal, "\x1b", "Enter Model, effort, tools");
    press(&mut terminal, "\x1b", "/swarm opens it again");
    press(&mut terminal, "/quit", "/quit");
    std::thread::sleep(Duration::from_millis(250));
    terminal.type_keys("\r");
    terminal.wait_exit(WAIT);
    let raw = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
    let (_, path) = raw
        .rsplit_once("Its text is in ")
        .expect("no file is named");
    let path = path.lines().next().unwrap().trim();
    let text = fs::read_to_string(path).unwrap();
    assert!(text.contains("\"goal\": \"Find out why two requests go out.\""));
    assert!(text.contains("\"effort\": \"medium\""), "{text}");
}

/// The configuration of the gateway decides whether the run would be refused.
#[test]
fn the_fallbacks_of_hermes_are_asked_for_when_a_charter_is_opened() {
    let home = tempfile::tempdir().unwrap();
    let fallback = json!({"provider": "two", "model": "small"});
    let config = json!({"fallback_providers": [fallback]});
    let (_gateway, mut terminal) = open(home.path(), config);
    press(&mut terminal, COMMAND, COMMAND);
    std::thread::sleep(Duration::from_millis(250));
    // The workers have this model from the staffing table.
    press(&mut terminal, "\r", "by itself with small on two.");
    let screen = terminal.screen_text();
    assert_eq!(screen.matches("by itself with").count(), 1, "{screen}");
    assert!(screen.contains("● 1 row needs you"), "{screen}");
}
