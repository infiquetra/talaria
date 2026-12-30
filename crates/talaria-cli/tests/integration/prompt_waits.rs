//! Through the binary: what a person types while the connection to Hermes is gone waits, and is
//! sent once when the session is attached again. Without anything that waits the screen is idle.

use crate::mock_gateway;
use crate::support;

use std::path::Path;
use std::time::Duration;

use mock_gateway::{Behavior, Seen, StandaloneGateway};
use serde_json::json;
use support::{Launch, Terminal};
use tokio::sync::oneshot;

const WAIT: Duration = Duration::from_secs(30);
const WAITS: &str = "waits for Hermes to come back";

const COMMANDS: [&str; 20] = [
    "/undo",
    "/undo 2",
    "/retry",
    "/rewind",
    "/rollback",
    "/rollback diff 1",
    "/diff",
    "/context",
    "/compact the harbor",
    "/branch The harbor",
    "/rename The harbor",
    "/bg look at the harbor",
    "/stop",
    "/configure a quieter bell",
    "/permissions smart",
    "/second-opinion",
    "/cd /",
    "/effort high",
    "/model fake",
    "/handoff",
];

struct Place {
    home: tempfile::TempDir,
    gateway: StandaloneGateway,
    id: String,
}

impl Place {
    fn new(config: &str) -> Self {
        let home = tempfile::tempdir().expect("home");
        std::fs::create_dir(home.path().join(".talaria")).expect("config folder");
        let config = format!("[fleet]\nenabled = false\n{config}");
        std::fs::write(home.path().join(".talaria/config.toml"), config).expect("config");
        let gateway = StandaloneGateway::start(home.path());
        let id = format!("local-3a17{}", "0".repeat(60));
        let mut snapshot = mock_gateway::recorded_resume_snapshot();
        snapshot["session_id"] = json!(id);
        snapshot["stored_session_id"] = json!(id);
        snapshot["prompts"] = json!([]);
        snapshot["running"] = json!(false);
        gateway.set_resume_snapshot(snapshot);
        Self { home, gateway, id }
    }

    fn home(&self) -> &Path {
        self.home.path()
    }

    fn open(&self) -> Terminal {
        let mut terminal = Launch::new(self.home())
            .args(&["--resume", &self.id, "--profile", "fixture"])
            .size(30, 100)
            .answer_queries()
            .spawn();
        shows(&mut terminal, "── Resumed: ");
        terminal
    }

    /// The connection is gone, and the next one is held until the sender is used.
    fn go_away(&self) -> oneshot::Sender<()> {
        let connection = self.gateway.requests("session.resume")[0].connection;
        let (reached, release) = self.gateway.hold_next_handshake();
        self.gateway.drop_session_socket(connection);
        let reached = async { tokio::time::timeout(WAIT, reached).await };
        let reached = self.gateway.block_on(reached);
        reached
            .expect("a new connection")
            .expect("the gate is there");
        release
    }

    fn prompts(&self) -> Vec<Seen> {
        self.gateway.requests("prompt.submit")
    }
}

fn shows(terminal: &mut Terminal, text: &str) {
    assert!(
        terminal.wait_for_text(text, WAIT),
        "{text:?} is missing:\n{}",
        terminal.screen_text()
    );
}

fn is_gone(terminal: &Terminal, text: &str) {
    assert!(
        terminal.wait_screen(WAIT, |screen| !screen.contains(text)),
        "{text:?} stays:\n{}",
        terminal.screen_text()
    );
}

#[test]
fn prompts_typed_while_hermes_is_away_leave_once_and_in_order() {
    let place = Place::new("");
    let mut terminal = place.open();
    let release = place.go_away();
    terminal.type_line("the first one");
    shows(&mut terminal, WAITS);
    terminal.type_line("the second one");
    let both = |screen: &str| screen.matches(WAITS).count() == 2;
    assert!(
        terminal.wait_screen(WAIT, both),
        "{}",
        terminal.screen_text()
    );
    assert!(place.prompts().is_empty());
    let screen = terminal.screen_text();
    for word in ["refused", "not_connected"] {
        assert!(!screen.contains(word), "{screen}");
    }

    release.send(()).expect("the gateway waits");
    let both = place
        .gateway
        .wait_until(WAIT, |mock| mock.requests("prompt.submit").len() >= 2);
    assert!(both, "{}", terminal.screen_text());
    is_gone(&terminal, WAITS);
    let texts: Vec<String> = place
        .prompts()
        .iter()
        .map(|seen| seen.params["text"].as_str().expect("a text").to_owned())
        .collect();
    assert_eq!(texts, ["the first one", "the second one"]);

    // Nothing waits any more, so nothing runs.
    std::thread::sleep(Duration::from_millis(1_000));
    let settled = terminal.raw_output().len();
    std::thread::sleep(Duration::from_millis(1_500));
    assert_eq!(terminal.raw_output().len(), settled, "the screen is idle");
    assert_eq!(place.prompts().len(), 2);
}

#[test]
fn a_prompt_whose_receipt_got_lost_is_asked_about_with_its_own_id() {
    let place = Place::new("");
    let mut terminal = place.open();
    place
        .gateway
        .queue_behavior("prompt.submit", Behavior::DropBeforeReply);
    terminal.type_line("did you get this");
    let twice = place
        .gateway
        .wait_until(WAIT, |mock| mock.requests("prompt.submit").len() >= 2);
    assert!(twice, "{}", terminal.screen_text());
    let prompts = place.prompts();
    assert_eq!(
        prompts[0].params["submission_id"],
        prompts[1].params["submission_id"]
    );
    assert_eq!(prompts[0].params, prompts[1].params, "the same request");
    is_gone(&terminal, "waits for Hermes");
    let screen = terminal.screen_text();
    assert!(!screen.contains("refused"), "{screen}");
    // It is in the conversation, and not in the composer too.
    assert_eq!(screen.matches("did you get this").count(), 1, "{screen}");
}

/// Hermes took a prompt in the moment of its stop and did not run it. The answer is the receipt
/// that Hermes v1.1.1 keeps of such a prompt.
#[test]
fn a_prompt_that_hermes_took_and_did_not_run_is_back_in_the_composer() {
    let place = Place::new("");
    let mut terminal = place.open();
    terminal.type_line("say hello to the harbor");
    let is_taken = place
        .gateway
        .wait_until(WAIT, |mock| !mock.requests("prompt.submit").is_empty());
    assert!(is_taken, "{}", terminal.screen_text());
    is_gone(&terminal, "› say hello to the harbor");
    let receipt = json!({
        "admission_id": "adm-1", "authority_epoch": 1, "execution_generation": 1,
        "outcome": "completed", "ref": {"profile_id": "fixture", "session_id": place.id},
        "result": {
            "_messages_are_turn_suffix": true, "messages": [],
            "final_response":
                "⏳ Gateway is shutting down and is not accepting new work right now."
        },
        "sequence": 1, "status": "terminal", "usage": {}
    });
    place.gateway.push_method_result("prompt.receipt", receipt);
    assert!(place.gateway.requests("prompt.receipt").is_empty());
    let connection = place.gateway.requests("session.resume")[0].connection;
    place.gateway.drop_session_socket(connection);
    shows(&mut terminal, "Hermes did not run this prompt: ⏳ Gateway");
    shows(&mut terminal, "› say hello to the harbor");
    let asked = place.gateway.requests("prompt.receipt");
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0].params,
        json!({"session_id": place.id, "admission_id": "adm-1", "include_result": true})
    );
    assert_eq!(place.prompts().len(), 1, "nothing is sent again by itself");
}

#[test]
fn a_prompt_that_was_taken_back_is_not_sent() {
    let place = Place::new("");
    let mut terminal = place.open();
    let release = place.go_away();
    terminal.type_line("never mind");
    shows(&mut terminal, WAITS);
    terminal.type_keys("\x1b[27u");
    is_gone(&terminal, WAITS);
    shows(&mut terminal, "› never mind");
    release.send(()).expect("the gateway waits");
    assert!(
        place
            .gateway
            .wait_until(WAIT, |mock| mock.requests("session.resume").len() >= 2)
    );
    std::thread::sleep(Duration::from_millis(1_000));
    assert!(place.prompts().is_empty());
}

#[test]
fn a_command_that_did_not_run_is_back_in_the_composer() {
    let place = Place::new("");
    let mut terminal = place.open();
    let _release = place.go_away();
    terminal.type_line("/personality pirate");
    shows(&mut terminal, "did not run");
    shows(&mut terminal, "› /personality pirate");
    assert!(place.gateway.requests("slash.exec").is_empty());
}

/// The commands that Talaria runs itself need Hermes too. Without it each says so in one line,
/// and the line that was typed is in the composer again.
#[test]
fn a_command_of_talaria_that_needs_hermes_is_back_in_the_composer() {
    for some in COMMANDS.chunks(5) {
        std::thread::scope(|scope| {
            for command in some {
                scope.spawn(|| is_back(command));
            }
        });
    }
}

fn is_back(command: &str) {
    let place = Place::new("");
    let mut terminal = place.open();
    let _release = place.go_away();
    shows(&mut terminal, "reconnecting");
    terminal.type_line(command);
    let name = command.split(' ').next().expect("a name");
    shows(&mut terminal, &format!("so {name} did not run."));
    shows(&mut terminal, &format!("› {command}"));
}

#[test]
fn a_quit_leaves_the_waiting_prompts_where_they_can_be_found() {
    for (config, is_saved) in [("", true), ("[history]\nsave = false\n", false)] {
        let place = Place::new(config);
        let mut terminal = place.open();
        let _release = place.go_away();
        terminal.type_line("say hello to the harbor");
        shows(&mut terminal, WAITS);
        support::signal(terminal.pid(), "-TERM");
        let end = terminal.finish(WAIT).text;
        let line = "Hermes was away, so 1 prompt was not sent.";
        let (_, last) = end
            .rsplit_once(line)
            .unwrap_or_else(|| panic!("no line:\n{end}"));
        assert_eq!(last.contains("Press Up"), is_saved, "{end}");
        assert_eq!(last.contains("say hello to the harbor"), !is_saved, "{end}");
        let history = place.home().join(".talaria");
        let kept = walk(&history).contains("say hello to the harbor");
        assert_eq!(kept, is_saved);
    }
}

/// The text of every prompt history below `folder`.
fn walk(folder: &Path) -> String {
    let mut all = String::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            all.push_str(&walk(&path));
        } else if path.to_string_lossy().contains("history") {
            all.push_str(&std::fs::read_to_string(&path).unwrap_or_default());
        }
    }
    all
}
