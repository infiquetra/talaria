//! A turn that asks advisor models first, through the binary: the count while they work, their
//! first lines above the composer, one receipt in the scrollback, and every text in the
//! transcript view. The frames have the shape and the order recorded from stock Hermes 1.1.1.

use crate::support;

use crate::mock_gateway;

use std::time::Duration;

use mock_gateway::StandaloneGateway;
use serde_json::{Value, json};
use support::{Launch, Terminal};

const LIMIT: Duration = Duration::from_secs(10);
const REFUSED: &str = "[failed: Error code: 400 - {'error': {'message': 'refuse says no: the \
    request was refused', 'type': 'invalid_request_error', 'code': 400}}]";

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

fn attached(home: &tempfile::TempDir, rows: u16, cols: u16) -> (StandaloneGateway, Terminal) {
    let gateway = StandaloneGateway::start(home.path());
    let id = format!("local-5ee5a852{}", "0".repeat(56));
    let mut snapshot = mock_gateway::recorded_resume_snapshot();
    snapshot["session_id"] = json!(id);
    snapshot["stored_session_id"] = json!(id);
    snapshot["prompts"] = json!([]);
    snapshot["running"] = json!(false);
    gateway.set_resume_snapshot(snapshot);
    let mut terminal = Launch::new(home.path())
        .args(&["attach", &id, "--profile", "fixture"])
        .size(rows, cols)
        .answer_queries()
        .spawn();
    assert!(
        terminal.wait_for_text("── Resumed: ", LIMIT),
        "the session never opened:\n{}",
        terminal.screen_text()
    );
    assert!(terminal.wait_for_text("Type a message", LIMIT));
    (gateway, terminal)
}

fn send(gateway: &StandaloneGateway, frames: &[(&str, Value)]) {
    for (name, payload) in frames {
        gateway.block_on(gateway.send_event(name, payload.clone()));
    }
}

fn progress(label: &str, done: i64) -> (&'static str, Value) {
    (
        "moa.progress",
        json!({"label": label, "refs_done": done, "refs_total": 3}),
    )
}

fn reference(index: i64, label: &str, text: &str) -> (&'static str, Value) {
    (
        "moa.reference",
        json!({"count": 3, "index": index, "label": label, "text": text}),
    )
}

fn aggregating() -> [(&'static str, Value); 2] {
    [
        (
            "moa.phase",
            json!({"aggregator": "custom:agg", "phase": "aggregator", "refs_done": 3, "refs_total": 3}),
        ),
        ("moa.aggregating", json!({"aggregator": "custom:agg"})),
    ]
}

fn wait(terminal: &Terminal, text: &str) -> String {
    assert!(
        terminal.wait_screen(LIMIT, |screen| screen.contains(text)),
        "never saw {text:?}:\n{}",
        terminal.screen_text()
    );
    terminal.screen_text()
}

/// The row of the composer's lower edge, counted from the top.
fn composer_row(screen: &str) -> usize {
    screen
        .lines()
        .position(|line| line.starts_with('╰'))
        .unwrap_or_else(|| panic!("no composer:\n{screen}"))
}

/// Rows of the scrollback and the screen that hold a receipt.
fn receipts(terminal: &Terminal) -> Vec<String> {
    terminal
        .history_and_screen()
        .iter()
        .map(|row| row.trim().to_owned())
        .filter(|row| row.starts_with("council"))
        .collect()
}

/// An Enter right after the letters would belong to a paste, so it comes a moment later.
fn quit(mut terminal: Terminal) {
    terminal.type_keys("/quit");
    wait(&terminal, "\u{203a} /quit");
    std::thread::sleep(Duration::from_millis(250));
    terminal.type_keys("\r");
    let screen = terminal.finish(LIMIT);
    assert_eq!(screen.exit_code, Some(0), "{}", screen.text);
}

#[test]
fn council_turn_counts_shows_and_leaves_one_receipt() {
    for (rows, cols) in [(24, 60), (24, 80), (40, 120)] {
        let home = temp_home();
        let (gateway, mut terminal) = attached(&home, rows, cols);
        send(&gateway, &[("message.start", json!({}))]);
        wait(&terminal, "Working");
        send(
            &gateway,
            &[progress("custom:refuse", 1), progress("custom:alpha", 2)],
        );
        let screen = wait(&terminal, "2 of 3 advisors finished, last custom:alpha");
        assert!(!screen.contains("What the advisors said"), "{screen}");
        let composer = composer_row(&screen);

        send(
            &gateway,
            &[
                progress("custom:slow", 3),
                reference(
                    1,
                    "custom:alpha",
                    "Put a queue between the two parts.\nTest it first.",
                ),
                reference(2, "custom:slow", "Do not add a queue."),
                reference(3, "custom:refuse", REFUSED),
            ],
        );
        send(&gateway, &aggregating());
        let screen = wait(&terminal, "custom:refuse  failed: refuse says no");
        assert!(screen.contains("What the advisors said"), "{screen}");
        assert!(
            screen.contains("custom:alpha  Put a queue between"),
            "{screen}"
        );
        assert!(screen.contains("Do not add a queue."), "{screen}");
        assert!(!screen.contains("advisors finished"), "{screen}");
        assert!(receipts(&terminal).is_empty(), "no receipt before the end");
        assert!(
            composer_row(&screen) >= composer,
            "{rows}x{cols}: the composer moved up:\n{screen}"
        );

        // The transcript view already has the whole texts while the answer is written.
        terminal.type_keys("\x0f");
        let screen = wait(&terminal, "custom:refuse failed");
        assert!(screen.contains("Test it first."), "{screen}");
        assert!(screen.contains("council: 2 of 3 answered"), "{screen}");
        assert!(
            !screen.contains("written by"),
            "nothing is written yet:\n{screen}"
        );
        terminal.type_keys("q");
        wait(&terminal, "What the advisors said");

        send(
            &gateway,
            &[
                ("message.delta", json!({"text": "The final answer."})),
                (
                    "message.complete",
                    json!({"status": "complete", "text": "The final answer."}),
                ),
            ],
        );
        wait(&terminal, "council: 2 of 3 answered, written by custom:agg");
        assert!(terminal.wait_screen(LIMIT, |screen| !screen.contains("What the advisors said")));
        let found = receipts(&terminal);
        assert_eq!(found.len(), 1, "{found:?}");
        let all = terminal.history_and_screen();
        let at = |text: &str| {
            all.iter()
                .position(|row| row.contains(text))
                .unwrap_or_else(|| panic!("no {text:?} in {all:#?}"))
        };
        assert!(at("The final answer.") < at("council: 2 of 3"));
        assert!(at("council: 2 of 3") < at("✓ "));

        terminal.type_keys("\x0f");
        wait(&terminal, "Test it first.");
        let screen = terminal.screen_text();
        assert!(screen.contains("custom:refuse failed"), "{screen}");
        terminal.type_keys("q");
        wait(&terminal, "Type a message");
        quit(terminal);
    }
}

#[test]
fn council_second_round_leaves_the_composer_where_it_is() {
    let home = temp_home();
    let (gateway, terminal) = attached(&home, 24, 80);
    let round = |first: &str| {
        send(
            &gateway,
            &[
                progress("custom:refuse", 1),
                progress("custom:alpha", 2),
                progress("custom:slow", 3),
                reference(1, "custom:alpha", first),
                reference(2, "custom:slow", "Do not add a queue."),
                reference(3, "custom:refuse", REFUSED),
            ],
        );
        send(&gateway, &aggregating());
    };
    send(&gateway, &[("message.start", json!({}))]);
    round("Put a queue between the two parts.");
    wait(&terminal, "Put a queue between");
    send(
        &gateway,
        &[
            (
                "tool.start",
                json!({"tool_id": "one", "name": "read_file", "args": {"path": "README.md"}}),
            ),
            (
                "tool.complete",
                json!({"tool_id": "one", "name": "read_file", "duration_s": 0.1, "result": "hello"}),
            ),
        ],
    );
    let before = composer_row(&wait(&terminal, "Waiting for the model"));
    send(&gateway, &[progress("custom:refuse", 1)]);
    let screen = wait(&terminal, "1 of 3 advisors finished, last custom:refuse");
    assert!(screen.contains("Put a queue between"), "{screen}");
    assert_eq!(composer_row(&screen), before, "{screen}");
    round("Use a channel instead.");
    let screen = wait(&terminal, "Use a channel instead.");
    assert!(!screen.contains("Put a queue between"), "{screen}");
    send(
        &gateway,
        &[(
            "message.complete",
            json!({"status": "complete", "text": "Done."}),
        )],
    );
    wait(
        &terminal,
        "council: 2 rounds, 4 of 6 answered, written by custom:agg",
    );
    assert_eq!(receipts(&terminal).len(), 1);
    quit(terminal);
}

#[test]
fn council_of_a_stopped_turn_says_no_final_answer() {
    let home = temp_home();
    let (gateway, mut terminal) = attached(&home, 24, 80);
    send(
        &gateway,
        &[("message.start", json!({})), progress("custom:alpha", 1)],
    );
    wait(&terminal, "1 of 3 advisors finished, last custom:alpha");
    terminal.type_keys("\x1b");
    wait(&terminal, "Esc again to interrupt");
    std::thread::sleep(Duration::from_millis(300));
    terminal.type_keys("\x1b");
    assert!(
        gateway
            .wait_request("session.interrupt", 0, LIMIT)
            .is_some()
    );
    send(
        &gateway,
        &[
            reference(1, "custom:alpha", "Put a queue between the two parts."),
            reference(2, "custom:slow", "[skipped: interrupted by user]"),
            reference(3, "custom:refuse", REFUSED),
        ],
    );
    send(&gateway, &aggregating());
    send(
        &gateway,
        &[(
            "message.complete",
            json!({"status": "interrupted", "outcome": "cancelled",
                   "text": "Operation interrupted: waiting for model response (0.0s elapsed)."}),
        )],
    );
    wait(&terminal, "council: 1 of 3 answered, no final answer");
    assert_eq!(receipts(&terminal).len(), 1);
    assert!(
        !terminal
            .history_and_screen()
            .join("\n")
            .contains("written by")
    );
    quit(terminal);
}

#[test]
fn council_texts_cannot_reach_the_terminal() {
    let hostile = "\u{1b}[31mRED\u{1b}[0m \u{1b}]0;stolen title\u{7} bell\u{7} \u{1b}[2J\u{1b}[H\
        cleared \u{202e}turned\u{202c}\r\nsecond\tline\u{0} \u{9b}31m";
    let wide = "\u{4f1a}\u{8a71}\u{3092}\u{4e8c}\u{3064}\u{306b}".repeat(300);
    for cols in [60, 80, 120] {
        let home = temp_home();
        let (gateway, mut terminal) = attached(&home, 24, cols);
        send(
            &gateway,
            &[
                ("message.start", json!({})),
                progress("custom:evil\u{1b}]0;stolen label\u{7}", 1),
            ],
        );
        let composer = composer_row(&wait(&terminal, "1 of 3 advisors finished"));
        send(
            &gateway,
            &[
                reference(1, "custom:evil\u{1b}[2J", hostile),
                reference(2, "custom:wide", &wide),
                reference(3, "custom:long", &"x".repeat(9_000)),
                (
                    "moa.aggregating",
                    json!({"aggregator": "agg\u{1b}]0;stolen name\u{7}"}),
                ),
            ],
        );
        let screen = wait(&terminal, "custom:long");
        assert!(screen.contains("custom:wide"), "{screen}");
        assert!(composer_row(&screen) >= composer, "{screen}");
        // The view opens at the end of the longest text.
        terminal.type_keys("\x0f");
        wait(&terminal, "xxxxxxxxxxxxxxxxxxxx");
        wait(&terminal, "q close");
        terminal.type_keys("q");
        wait(&terminal, "What the advisors said");
        send(
            &gateway,
            &[(
                "message.complete",
                json!({"status": "complete", "text": "Done."}),
            )],
        );
        wait(&terminal, "council: 3 of 3 answered, written by agg");
        let raw = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
        for stolen in ["\u{1b}]0;stolen", "\u{1b}[31mRED", "\u{9b}31m", "\u{202e}"] {
            assert!(!raw.contains(stolen), "{stolen:?} reached the terminal");
        }
        quit(terminal);
    }
}
