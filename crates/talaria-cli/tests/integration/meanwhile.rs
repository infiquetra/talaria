//! What finished while Talaria was closed, through the binary: the first start, one after sessions
//! ended, and the next one.

use crate::mock_gateway::{StandaloneGateway, recorded_resume_snapshot};
use crate::support::{Launch, Terminal, signal};

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(20);
/// What the clock of the gateway says at each start. No computer that runs this has that time.
const FIRST: (&str, f64) = ("Sun, 09 Sep 2001 01:46:40 GMT", 1_000_000_000.0);
const SECOND: (&str, f64) = ("Sun, 09 Sep 2001 02:46:40 GMT", 1_000_003_600.0);
const THIRD: (&str, f64) = ("Sun, 09 Sep 2001 03:46:40 GMT", 1_000_007_200.0);

fn id(name: &str) -> String {
    format!("local-{name:0<64}")
}

/// A session that rests and that Hermes ended after nobody watched it any more.
fn row(name: &str, last_active: f64) -> Value {
    json!({"id": id(name), "title": name, "source": "local", "created_source": "tui",
        "message_count": 2, "started_at": 1.0, "last_active": last_active,
        "ended_at": last_active + 1.0, "end_reason": "ws_orphan_reap", "archived": false,
        "hidden": false, "last_activity_description": "", "cwd": "/elsewhere",
        "git_repo_root": null})
}

/// Start, and wait until the file has the new time. By then each of the two profiles of the gateway
/// was asked once more, and no more than that.
fn start(home: &Path, gateway: &StandaloneGateway, nth: usize, now: f64) -> Terminal {
    let mut terminal = Launch::new(home)
        .args(&["--resume", &id("f"), "--profile", "fixture"])
        .answer_queries()
        .spawn();
    assert!(terminal.wait_for_text("── Resumed:", WAIT));
    let file = home.join(".talaria/last-closed.json");
    let is_written = || {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let kept: Value = serde_json::from_str(&text).unwrap_or_default();
        let gateways = kept["gateways"].as_object();
        gateways
            .and_then(|gateways| gateways.values().next())
            .is_some_and(|gateway| gateway["fixture"]["at"] == now)
    };
    assert!(gateway.wait_until(WAIT, |_| is_written()));
    let asked = gateway.recent_requests();
    for profile in ["&profile=default", "&profile=fixture"] {
        let times = asked.iter().filter(|path| path.ends_with(profile)).count();
        assert_eq!(times, nth, "{asked:?}");
    }
    terminal
}

fn end(terminal: Terminal) {
    signal(terminal.pid(), "-TERM");
    assert_eq!(terminal.finish(WAIT).exit_code, Some(143));
}

#[test]
fn one_line_at_the_start_says_what_finished_since_the_last_end() {
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    let mut snapshot = recorded_resume_snapshot();
    snapshot["session_id"] = json!(id("f"));
    snapshot["stored_session_id"] = json!(id("f"));
    snapshot["prompts"] = json!([]);
    snapshot["running"] = json!(false);
    gateway.set_resume_snapshot(snapshot);

    let old = row("a", FIRST.1 - 60.0);
    gateway.set_recent_sessions(json!([old]), FIRST.0);
    let terminal = start(home.path(), &gateway, 1, FIRST.1);
    end(terminal);

    let rows = json!([row("c", SECOND.1 - 60.0), row("b", SECOND.1 - 90.0), old]);
    gateway.set_recent_sessions(rows.clone(), SECOND.0);
    let mut terminal = start(home.path(), &gateway, 2, SECOND.1);
    let line = "2 sessions finished while Talaria was closed, none of them in this folder";
    assert!(
        terminal.wait_for_text(line, WAIT),
        "{}",
        terminal.screen_text()
    );
    end(terminal);

    gateway.set_recent_sessions(rows, THIRD.0);
    let mut terminal = start(home.path(), &gateway, 3, THIRD.1);
    // What is typed now is drawn after everything that the start had to say.
    terminal.type_keys("the next prompt");
    assert!(terminal.wait_for_text("the next prompt", WAIT));
    let screen = terminal.screen_text();
    assert!(!screen.contains("finished while"), "{screen}");
    end(terminal);
    assert_eq!(gateway.recent_requests().len(), 6, "no question later");
}
