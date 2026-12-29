//! Focus reports: on only when asked for, and off whenever another program has the terminal.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use talaria_tui::terminal::{InlineTerminal, ProbeReply, RestoreLink};

const ON: &str = "\u{1b}[?1004h";
const OFF: &str = "\u{1b}[?1004l";

#[derive(Clone, Default)]
struct Wire(Arc<Mutex<Vec<u8>>>);

impl Write for Wire {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Wire {
    /// The switches since the last look.
    fn switches(&self) -> Vec<&'static str> {
        let bytes = std::mem::take(&mut *self.0.lock().unwrap());
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let mut found: Vec<_> = [ON, OFF]
            .into_iter()
            .flat_map(|switch| text.match_indices(switch).map(move |(at, _)| (at, switch)))
            .collect();
        found.sort_unstable();
        found.into_iter().map(|(_, switch)| switch).collect()
    }
}

fn terminal(reports: bool) -> (Wire, RestoreLink, InlineTerminal<Wire>) {
    let wire = Wire::default();
    let link = RestoreLink::detached();
    let mut terminal = InlineTerminal::new(
        wire.clone(),
        (80, 24),
        4,
        ProbeReply::default(),
        link.clone(),
    )
    .unwrap();
    if reports {
        terminal.report_focus().unwrap();
    }
    (wire, link, terminal)
}

#[test]
fn without_the_setting_nothing_is_switched() {
    let (wire, _link, mut terminal) = terminal(false);
    terminal.release().unwrap();
    terminal
        .reacquire(&mut || Ok(ProbeReply::default()))
        .unwrap();
    terminal.reassert_modes().unwrap();
    terminal.restore().unwrap();
    assert_eq!(wire.switches(), Vec::<&str>::new());
}

#[test]
fn another_program_and_the_shell_get_a_terminal_that_reports_nothing() {
    let (wire, _link, mut terminal) = terminal(true);
    assert_eq!(wire.switches(), [ON]);
    terminal.release().unwrap();
    assert_eq!(wire.switches(), [OFF]);
    terminal
        .reacquire(&mut || Ok(ProbeReply::default()))
        .unwrap();
    assert_eq!(wire.switches(), [ON]);
    terminal.reassert_modes().unwrap();
    assert_eq!(wire.switches(), [OFF, ON], "asked anew after a stop");
    terminal.restore().unwrap();
    assert_eq!(wire.switches(), [OFF]);
    terminal.restore().unwrap();
    assert_eq!(wire.switches(), Vec::<&str>::new());
}

#[test]
fn a_crash_ends_the_reports() {
    let (wire, link, _terminal) = terminal(true);
    wire.switches();
    let mut out = wire.clone();
    assert!(link.restore_on_panic(&mut out));
    assert_eq!(wire.switches(), [OFF]);
}

#[test]
fn a_crash_while_an_editor_is_open_changes_nothing_twice() {
    let (wire, link, mut terminal) = terminal(true);
    terminal.release().unwrap();
    wire.switches();
    let mut out = wire.clone();
    link.restore_on_panic(&mut out);
    assert_eq!(wire.switches(), Vec::<&str>::new());
}
