//! `/swarm` through the binary: one sentence becomes a charter on disk, and then a swarm at work.
#![cfg(unix)]

use crate::{
    mock_gateway::{SIDE_TASK_ID, StandaloneGateway, recorded_resume_snapshot},
    support::{Launch, Terminal, signal},
    workflow_swarm_resume::{Place, Runner, plan},
};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(10);
const COMMAND: &str = "/swarm Find out why two requests go out.";
const STAFFING: &str = "[defaults]\ntier = 'cheap'\n[tiers.cheap]\nmodel = 'small'\n\
    provider = 'two'\neffort = 'low'\n";

fn git(folder: &Path, args: &[&str]) -> String {
    let mut git = Command::new("git");
    git.args(["-c", "user.name=t", "-c", "user.email=t@t"]);
    git.args(["-c", "commit.gpgsign=false"]);
    let done = git.current_dir(folder).args(args).output().unwrap();
    assert!(done.status.success(), "{done:?}");
    String::from_utf8(done.stdout).unwrap().trim().to_owned()
}

fn head(folder: &Path) -> String {
    git(folder, &["rev-parse", "HEAD"])
}

/// What the agent of the session number `at` has checked out.
fn begins_at(place: &Place, at: usize) -> String {
    let sessions = || place.gateway.requests("session.create");
    place.wait_for("the next agent", || sessions().len() > at);
    head(Path::new(sessions()[at].params["cwd"].as_str().unwrap()))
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
    let launch = Launch::new(home);
    let terminal = resume(&gateway, launch, &work, ("big", "one"));
    (gateway, terminal)
}

fn chat_id() -> String {
    format!("local-5ee5a151{}", "0".repeat(56))
}

/// The program in a chat with this model, in this folder.
fn resume(
    gateway: &StandaloneGateway,
    launch: Launch,
    work: &Path,
    (model, provider): (&str, &str),
) -> Terminal {
    let id = chat_id();
    let mut snapshot = recorded_resume_snapshot();
    snapshot["session_id"] = json!(id);
    snapshot["stored_session_id"] = json!(id);
    snapshot["prompts"] = json!([]);
    snapshot["running"] = json!(false);
    snapshot["info"]["cwd"] = json!(work);
    snapshot["info"]["model"] = json!(model);
    snapshot["info"]["provider"] = json!(provider);
    gateway.set_resume_snapshot(snapshot);
    let mut terminal = launch
        .args(&["--resume", &id, "--profile", "fixture"])
        .cwd(work)
        .size(40, 120)
        .answer_queries()
        .spawn();
    assert!(terminal.wait_for_text("── Resumed:", WAIT));
    terminal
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
    press(&mut terminal, "\x1b[C", "ready to start");
    // The command that starts it is only there once the draft is saved.
    press(&mut terminal, "", "· saved, ");
    press(&mut terminal, "\x1b", "Enter Model, effort, tools");
    press(&mut terminal, "t", "> Check it");
    terminal.type_keys("\r");
    let check = copied(&terminal, 1);
    press(&mut terminal, "\x1b[B", "> Start it");
    terminal.type_keys("\r");
    let start = copied(&terminal, 2);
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

fn in_repository(place: &Place) -> Terminal {
    let home = place.path("");
    let launch = Launch::new(&home)
        .path_prefix(&place.path("bin"))
        .hermes_home(&place.path("gateway"))
        .env(
            "TALARIA_CONFIG_DIR",
            &place.path("config").to_string_lossy(),
        )
        .env("TALARIA_RUNS_DIR", &place.path("runs").to_string_lossy());
    let model = ("scripted-model", "scripted");
    resume(&place.gateway, launch, &place.path("repo"), model)
}

/// A chat in a repository, with a gateway whose turns end when the test says so.
fn chat(place: &Place) -> Terminal {
    let tier = "[defaults]\ntier = 'cheap'\n[tiers.cheap]\nmodel = 'scripted-model'\n\
        provider = 'scripted'\neffort = 'low'\n";
    fs::write(place.path("config/staffing.toml"), tier).unwrap();
    let config = "[fleet]\nenabled = false\n";
    fs::write(place.path("config/config.toml"), config).unwrap();
    let mut terminal = in_repository(place);
    press(&mut terminal, COMMAND, COMMAND);
    std::thread::sleep(Duration::from_millis(250));
    press(&mut terminal, "\r", "● 1 row needs you");
    press(&mut terminal, "\r", "> Effort");
    press(&mut terminal, "\x1b[C", "ready to start");
    press(&mut terminal, "\x1b", "Ctrl+A Approve and start");
    // The first key only shows what would start.
    approve(&mut terminal);
    assert!(!place.path("runs").exists());
    terminal
}

/// Open the approval, and wait until an Enter is for it.
fn approve(terminal: &mut Terminal) {
    press(terminal, "\x01", "Enter Approve and start");
    std::thread::sleep(Duration::from_secs(1));
}

fn runs(place: &Place) -> Vec<PathBuf> {
    let runs = fs::read_dir(place.path("runs")).into_iter().flatten();
    runs.map(|run| run.unwrap().path()).collect()
}

fn shows(terminal: &mut Terminal, words: &str) {
    let is_shown = terminal.wait_for_text(words, Duration::from_secs(30));
    assert!(is_shown, "{words}:\n{}", terminal.screen_text());
}

/// No second terminal: a goal, two keys, and the board of the swarm fills.
#[test]
fn a_swarm_is_started_left_and_found_again() {
    let place = Place::new();
    let mut terminal = chat(&place);
    let answer = |id: &str| {
        json!({"piece": id, "worker": format!("@{id}"), "title": format!("Read the {id} code"),
            "why": "It may send it.", "from": "goal", "needs": [],
            "brief": "Read it.", "done_when": "It is read."})
    };
    terminal.type_keys("\r");
    place.wait_for("the run", || !runs(&place).is_empty());
    let folders = runs(&place);
    let [run] = &folders[..] else {
        panic!("{folders:?}");
    };
    let _runner = Runner(run.clone());
    let gateway = &place.gateway;
    // Somebody goes on in the folder. Every agent works on the commit that was approved.
    let repo = place.path("repo");
    let approved = head(&repo);
    assert_eq!(begins_at(&place, 0), approved);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "meanwhile"]);
    let first = plan(&[answer("layout"), answer("frames")], false, "");
    gateway.end_turn("Coordinator turn 1", Ok(&first));
    shows(&mut terminal, "0/2 done");
    shows(&mut terminal, "@layout");
    assert_eq!(begins_at(&place, 1), approved);
    assert_eq!(begins_at(&place, 2), approved);
    assert_ne!(head(&repo), approved);

    // Back in the chat, which says how to get there again.
    press(&mut terminal, "\x1b", "Type a message");
    shows(
        &mut terminal,
        "Workflow run started: find-out-why-two-requests",
    );
    press(&mut terminal, "/swarm", "/swarm");
    std::thread::sleep(Duration::from_millis(250));
    press(&mut terminal, "\r", "The swarm that this chat started.");
    press(&mut terminal, "\r", "0/2 done");

    let found = json!({"summary": "It does not.", "not_done": []}).to_string();
    gateway.end_turn("You are @layout", Ok(&found));
    gateway.end_turn("You are @frames", Ok(&found));
    gateway.end_turn(
        "Coordinator turn",
        Ok(&plan(&[], true, "A timer sends both.")),
    );
    shows(&mut terminal, "✓ Finished");
    // The swarm has finished a little before its run.
    place.wait_for_outcome(run);
    let read = |file: &str| -> Value {
        serde_json::from_slice(&fs::read(run.join(file)).unwrap()).unwrap()
    };
    assert_eq!(
        read("outcome.json")["result"]["answer"],
        "A timer sends both."
    );
    // What ran is what was approved, and the draft is still there.
    let approved = &read("manifest.json")["approval_policy"]["charter"];
    let drafts = fs::read_dir(place.path("config/drafts")).unwrap();
    let draft = drafts.map(|draft| draft.unwrap().path()).next().unwrap();
    let revision = talaria_workflow::hivecode_plan::revision(&fs::read(draft).unwrap());
    assert_eq!(approved["revision"], json!(revision));
    assert_eq!(runs(&place).len(), 1);
    // The chat itself said nothing to its model.
    let sent = gateway.requests("prompt.submit");
    assert!(sent.len() >= 4);
    let chat = json!(chat_id());
    assert!(sent.iter().all(|sent| sent.params["session_id"] != chat));
}

/// The gateway says something in the chat. The program can have a newer socket than that.
fn happens(gateway: &StandaloneGateway, kind: &str, mut payload: Value) {
    let chat = gateway.requests("session.resume")[0].connection;
    payload["prompt_id"] = json!("prompt-9");
    payload["execution_generation"] = json!(1);
    let params = json!({"type": kind, "authority_epoch": 1, "execution_generation": 1,
        "admission_id": "adm-1", "timestamp": 1_761_177_600.0, "payload": payload});
    gateway.replay_on(chat, &[json!({ "params": params })]);
}

/// The card of a tool is over the approval, and the key that answers it comes twice, or somebody
/// else was faster.
#[test]
fn an_enter_that_was_meant_for_a_card_starts_nothing() {
    let once = json!("once");
    for (gap, key, choice) in [
        (60, "\r", &once),
        (150, "\r", &once),
        (300, "1", &once),
        (300, "\x1b", &json!("deny")),
        (60, "", &Value::Null),
    ] {
        let place = Place::new();
        let mut terminal = chat(&place);
        let gateway = &place.gateway;
        let card = json!({"kind": "approval", "command": "rm -rf ./build", "description": "",
            "choices": ["once", "deny"]});
        happens(gateway, "approval.request", card);
        shows(&mut terminal, "Allow once");
        std::thread::sleep(Duration::from_millis(400));
        if !key.is_empty() {
            terminal.type_keys(key);
            let answer = gateway.wait_request("approval.respond", 0, WAIT);
            assert_eq!(answer.unwrap().params["choice"], *choice);
        }
        happens(gateway, "approval.settled", json!({}));
        shows(&mut terminal, "start the swarm?");
        std::thread::sleep(Duration::from_millis(gap));
        // The answer to the card did what it was for.
        let screen = terminal.screen_text();
        assert!(!screen.contains(TOO_SOON), "{screen}");
        terminal.type_keys("\r");
        starts_only_with_the_next(&place, &mut terminal);
    }
}

const TOO_SOON: &str = "That Enter came too soon.";

/// The last Enter gets an answer and starts nothing. The next one does, after a while.
fn starts_only_with_the_next(place: &Place, terminal: &mut Terminal) {
    shows(terminal, TOO_SOON);
    std::thread::sleep(Duration::from_secs(2));
    let screen = terminal.screen_text();
    assert!(runs(place).is_empty(), "{screen}");
    assert!(screen.contains("Enter Approve and start"), "{screen}");
    assert!(!screen.contains(TOO_SOON), "{screen}");
    terminal.type_keys("\r");
    place.wait_for("the run", || !runs(place).is_empty());
    let _runner = Runner(runs(place).remove(0));
}

/// Somebody writes to the chat and does not see that the approval is there. A terminal that does
/// not mark what is pasted sends it as keys, all at once.
#[test]
fn an_enter_that_ends_a_message_starts_nothing() {
    for (text, gap) in [("ok go on", 120), ("y", 300), ("please look at this", 0)] {
        let place = Place::new();
        let mut terminal = chat(&place);
        if gap == 0 {
            terminal.type_keys(&format!("{text}\r"));
        } else {
            for key in text.chars() {
                terminal.type_keys(&key.to_string());
                std::thread::sleep(Duration::from_millis(gap));
            }
            terminal.type_keys("\r");
        }
        starts_only_with_the_next(&place, &mut terminal);
    }
}

/// As many keys as there are rows, and Enter, before anybody can have read them.
#[test]
fn an_enter_on_rows_that_flew_by_starts_nothing() {
    let place = Place::new();
    let mut terminal = chat(&place);
    terminal.resize(12, 40);
    shows(&mut terminal, "Read on, ");
    std::thread::sleep(Duration::from_secs(1));
    let screen = terminal.screen_text();
    let (_, rows) = screen.split_once("Read on, ").unwrap();
    let rows = rows.split(' ').next().unwrap().parse().unwrap();
    terminal.type_keys(&("\x1b[B".repeat(rows) + "\r"));
    // The only words that fit there.
    shows(&mut terminal, "Too soon. Wait a second.");
    shows(&mut terminal, "costs tokens");
    std::thread::sleep(Duration::from_secs(1));
    assert!(runs(&place).is_empty(), "{}", terminal.screen_text());
    terminal.type_keys("\r");
    place.wait_for("the run", || !runs(&place).is_empty());
    let _runner = Runner(runs(&place).remove(0));
}

/// Without the keyboard protocol of newer terminals a held key is the same key many times.
#[test]
fn an_enter_that_is_held_down_starts_nothing() {
    let place = Place::new();
    let mut terminal = chat(&place);
    press(&mut terminal, "\x1b", "ready to start");
    terminal.type_keys("\x01\r");
    // It repeats after a while, and then fast.
    std::thread::sleep(Duration::from_millis(600));
    for _ in 0..60 {
        terminal.type_keys("\r");
        std::thread::sleep(Duration::from_millis(30));
    }
    starts_only_with_the_next(&place, &mut terminal);
}

/// The chat goes to a model only after its price was there to be read.
#[test]
fn an_enter_that_was_meant_for_the_chat_asks_no_model() {
    let place = Place::new();
    let mut terminal = chat(&place);
    press(&mut terminal, "\x1b", "ready to start");
    let asked = || place.gateway.requests("prompt.btw");
    for typed in ["d\r", "\x1bd\r\r\r"] {
        terminal.type_keys(typed);
        shows(&mut terminal, TOO_SOON);
        shows(&mut terminal, "Enter Send, costs tokens");
        assert!(asked().is_empty(), "{}", terminal.screen_text());
    }
    std::thread::sleep(Duration::from_secs(1));
    press(&mut terminal, "\r", "A model is writing a goal");
    let sent = place.gateway.wait_request("prompt.btw", 0, WAIT).unwrap();
    let text = sent.params["text"].as_str().unwrap();
    assert!(
        text.contains("> Find out why two requests go out."),
        "{text}"
    );

    // Its answer changes nothing until the person takes it.
    let answer = "GOAL\nFind the second timer.\nDONE MEANS\n- Its line is named.";
    let answer = json!({"task_id": SIDE_TASK_ID, "question": text, "text": answer});
    happens(&place.gateway, "btw.complete", answer);
    shows(&mut terminal, "A new goal is here");
    press(&mut terminal, "d", "Find the second timer.");
    press(&mut terminal, "\r", "Done. d has what was there before.");
    press(&mut terminal, "\x1b", "Type a message");
    let screen = terminal.screen_text();
    assert!(!screen.contains("btw ·"), "{screen}");
    assert_eq!(asked().len(), 1);
}

/// Talaria was closed, and the swarm works on. The files know it, not the memory of the program.
#[test]
fn a_running_charter_says_so_after_a_restart_and_warnings_are_in_the_chat() {
    let place = Place::new();
    let config = json!({"compression": {"in_place": false}});
    place.gateway.set_config_reply(config);
    let mut terminal = chat(&place);
    terminal.type_keys("\r");
    place.wait_for("the run", || !runs(&place).is_empty());
    let _runner = Runner(runs(&place).remove(0));
    shows(&mut terminal, "Swarm run");
    press(&mut terminal, "\x1b", "Type a message");
    shows(&mut terminal, "The start of the swarm warned:");
    shows(&mut terminal, "in_place");
    signal(terminal.pid(), "-TERM");
    terminal.finish(WAIT);

    let mut terminal = in_repository(&place);
    press(&mut terminal, "/swarm", "/swarm");
    std::thread::sleep(Duration::from_millis(250));
    press(&mut terminal, "\r", "find-out-why");
    press(&mut terminal, "\r", "ready to start");
    approve(&mut terminal);
    shows(&mut terminal, "This charter is running already.");
    assert_eq!(runs(&place).len(), 1);
}

/// The gateway does not answer, and the person does not want to wait for it.
#[test]
fn a_quit_during_a_start_says_so_and_can_be_cut_short() {
    for is_key in [true, false] {
        let place = Place::new();
        let mut terminal = chat(&place);
        let (reached, _release) = place.gateway.hold_next_handshake();
        terminal.type_keys("\r");
        let asked = async { tokio::time::timeout(WAIT, reached).await };
        place.gateway.block_on(asked).unwrap().unwrap();
        signal(terminal.pid(), "-TERM");
        shows(
            &mut terminal,
            "Waiting for the swarm to start. Ctrl+C stops waiting.",
        );
        assert!(!terminal.exited());
        if is_key {
            terminal.type_keys("\x03");
        } else {
            signal(terminal.pid(), "-TERM");
        }
        let end = terminal.finish(Duration::from_secs(5));
        assert_eq!(end.exit_code, Some(143), "{}", end.text);
        assert!(crate::support::cooked_mode(&end.termios), "{}", end.text);
        let told = end.text.replace("\r\n", " ");
        assert!(
            told.contains("It is not known whether the swarm of the charter"),
            "{told}"
        );
        assert!(runs(&place).is_empty());
    }
}

/// The gateway takes its time, and the person quits meanwhile.
#[test]
fn a_start_outlives_the_program_that_began_it() {
    let place = Place::new();
    let mut terminal = chat(&place);
    let (reached, release) = place.gateway.hold_next_handshake();
    terminal.type_keys("\r");
    let asked = async { tokio::time::timeout(WAIT, reached).await };
    place.gateway.block_on(asked).unwrap().unwrap();
    signal(terminal.pid(), "-TERM");
    // Longer than the program waits for work that nobody told it of.
    std::thread::sleep(Duration::from_secs(3));
    assert!(!terminal.exited());
    release.send(()).unwrap();
    let end = terminal.finish(WAIT).text;
    let folders = runs(&place);
    let [run] = &folders[..] else {
        panic!("{folders:?}\n{end}");
    };
    let _runner = Runner(run.clone());
    let name = run.file_name().unwrap().to_str().unwrap();
    assert!(end.contains("was started."), "{end}");
    assert!(end.replace('\n', "").contains(name), "{end}");
    // It works without the program.
    let plan = plan(&[], true, "A timer sends both.");
    place.gateway.end_turn("Coordinator turn 1", Ok(&plan));
    place.wait_for_outcome(run);
}

/// The configuration of Hermes changed while the charter was open.
#[test]
fn a_start_that_is_refused_says_why_at_the_row() {
    let place = Place::new();
    let mut terminal = chat(&place);
    let other = json!([{"provider": "two", "model": "small"}]);
    let config = json!({"fallback_providers": other});
    place.gateway.set_config_reply(config);
    press(&mut terminal, "\r", "● 2 rows need you");
    let screen = terminal.screen_text();
    assert_eq!(screen.matches("by itself with").count(), 2, "{screen}");
    assert!(screen.contains("It was not started."), "{screen}");
    assert!(runs(&place).is_empty());
    assert!(place.gateway.requests("session.create").is_empty());
}

/// Somebody commits after Talaria compared the commit, and before the run does.
#[test]
fn a_commit_at_the_last_moment_starts_nothing_until_it_is_approved() {
    let place = Place::new();
    let mut terminal = chat(&place);
    let repo = place.path("repo");
    let approved = head(&repo);
    // Only the run asks Git in these words.
    let script = format!(
        "#!/bin/sh\nPATH=${{PATH#*:}}\ncase \"$*\" in *'--end-of-options HEAD^{{commit}}')\n\
         mkdir '{0}/once' 2>/dev/null && git -C '{1}' -c user.name=t -c user.email=t@t \
         -c commit.gpgsign=false commit -q --allow-empty -m later;;\nesac\nexec git \"$@\"\n",
        place.path("").display(),
        repo.display()
    );
    let program = place.path("bin/git");
    fs::create_dir(place.path("bin")).unwrap();
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();

    press(&mut terminal, "\r", "the charter was approved for commit");
    let now = head(&repo);
    assert_ne!(now, approved);
    let there = format!("commit {}", &now[..8]);
    let screen = terminal.screen_text();
    assert!(screen.contains(&there), "{screen}");
    assert!(runs(&place).is_empty());
    assert!(place.gateway.requests("session.create").is_empty());

    approve(&mut terminal);
    let screen = terminal.screen_text();
    assert!(screen.contains(&there), "{screen}");
    terminal.type_keys("\r");
    place.wait_for("the run", || !runs(&place).is_empty());
    let _runner = Runner(runs(&place).remove(0));
    assert_eq!(begins_at(&place, 0), now);
}
