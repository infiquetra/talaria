//! A separate test binary keeps the process-wide grammar loader cold at startup.

use talaria_tui::markdown::highlight::load_starts;
use talaria_tui::terminal::{InlineTerminal, ProbeReply, RestoreLink};

#[test]
fn opening_inline_terminals_starts_grammar_loading_once() {
    assert_eq!(load_starts(), 0);
    for _ in 0..2 {
        let _terminal = InlineTerminal::new(
            std::io::sink(),
            (80, 24),
            3,
            ProbeReply::default(),
            RestoreLink::detached(),
        )
        .unwrap();
        assert_eq!(load_starts(), 1);
    }
}
