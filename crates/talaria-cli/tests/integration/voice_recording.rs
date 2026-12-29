//! In a real terminal: every full-screen view shows a recording, and Esc ends it before the view.

use crate::support;

use crate::mock_gateway;

use std::time::Duration;

use mock_gateway::StandaloneGateway;
use support::{Launch, Terminal};

const LIMIT: Duration = Duration::from_secs(8);
const THROW_AWAY: &str = "Esc to throw it away";

fn sees(terminal: &Terminal, what: &str, ready: impl Fn(&str) -> bool) {
    assert!(
        terminal.wait_screen(LIMIT, ready),
        "{what}: {}",
        terminal.screen_text()
    );
}

#[test]
fn a_view_shows_a_recording_and_one_esc_ends_only_the_recording() {
    for (rows, columns) in [(30, 100), (24, 60)] {
        let home = tempfile::tempdir().expect("home");
        let settings = home.path().join(".talaria");
        std::fs::create_dir(&settings).expect("config directory");
        // This recorder sends no sound and ends when its input closes.
        std::fs::write(
            settings.join("config.toml"),
            "[voice]\nbackend = \"client-bridge\"\ncapture_command = [\"sh\", \"-c\", \"cat > /dev/null\"]\n",
        )
        .expect("config");
        let _gateway = StandaloneGateway::start(home.path());
        let mut terminal = Launch::new(home.path())
            .args(&["--no-ensure"])
            .size(rows, columns)
            .answer_queries()
            .spawn();
        sees(&terminal, "no composer", |screen| {
            screen.contains("Type a message")
        });
        terminal.type_keys("/voice on");
        sees(&terminal, "the command was not typed", |screen| {
            screen.contains("/voice on")
        });
        // An Enter right behind fast input adds a line instead of sending.
        std::thread::sleep(Duration::from_millis(400));
        terminal.type_keys("\r");
        sees(&terminal, "voice did not start", |screen| {
            screen.contains("Client voice on.")
        });
        // Without a session there is nothing to record for, and the key says so.
        sees(&terminal, "no session", |screen| {
            screen.contains("approvals: manual")
        });
        // The key sheet, the transcript and the fleet: none of them has a status line.
        for (keys, title) in [
            ("\x1bOR", "Filter:"),
            ("\x0f", "Transcript"),
            ("\x1bl", "Fleet"),
        ] {
            terminal.type_keys("\x1br");
            sees(&terminal, "the chat does not show it", |screen| {
                screen.contains("REC 0:0")
            });
            terminal.type_keys(keys);
            sees(&terminal, "the view hides it", |screen| {
                screen.contains(title) && screen.contains(THROW_AWAY)
            });
            for second in ["REC 0:02", "REC 0:03"] {
                sees(&terminal, "the clock stands still", |screen| {
                    screen.contains(title) && screen.contains(second)
                });
            }
            terminal.type_keys("\x1b");
            sees(&terminal, "Esc did not end the recording alone", |screen| {
                screen.contains(title)
                    && screen.contains("Recording thrown away.")
                    && !screen.contains(THROW_AWAY)
            });
            terminal.type_keys("\x1b");
            sees(&terminal, "the next Esc did not close the view", |screen| {
                screen.contains("Type a message") && !screen.contains(THROW_AWAY)
            });
        }
    }
}
