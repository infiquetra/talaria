//! OSC 9;4 native tab progress transitions, teardown/panic clearing, and zero idle frames.

use crate::support;

use support::{ByteSink, Vt, probe};
use talaria_core::{BlockKind, SeatState};
use talaria_tui::live::{LiveSection, LiveView, PlainTextSection};
use talaria_tui::terminal::{
    InlineTerminal, ProbeReply, RestoreLink, StatusSupport, TerminalFeatures,
    clear_progress_record, progress_record,
};

const PROGRESS_CLEAR: &[u8] = b"\x1b]9;4;0\x07";
const PROGRESS_WORKING: &[u8] = b"\x1b]9;4;3\x07";
const PROGRESS_PAUSED: &[u8] = b"\x1b]9;4;4\x07";
const PROGRESS_ERROR: &[u8] = b"\x1b]9;4;2;100\x07";

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn each_seat_state_encodes_exact_osc9_4_bytes() {
    assert_eq!(progress_record(SeatState::Working), PROGRESS_WORKING);
    assert_eq!(
        progress_record(SeatState::Blocked(Some(BlockKind::Permission))),
        PROGRESS_PAUSED
    );
    assert_eq!(
        progress_record(SeatState::Blocked(Some(BlockKind::Question))),
        PROGRESS_PAUSED
    );
    assert_eq!(
        progress_record(SeatState::Blocked(Some(BlockKind::Auth))),
        PROGRESS_PAUSED
    );
    assert_eq!(progress_record(SeatState::Blocked(None)), PROGRESS_PAUSED);
    assert_eq!(progress_record(SeatState::Error), PROGRESS_ERROR);
    assert_eq!(progress_record(SeatState::Done), PROGRESS_CLEAR);
    assert_eq!(progress_record(SeatState::Idle), PROGRESS_CLEAR);
    assert_eq!(clear_progress_record(), PROGRESS_CLEAR);
}

#[test]
fn transitions_deduplicate_work_without_osc7501_and_keep_zero_idle_frames() {
    let sink = ByteSink::default();
    let mut term = InlineTerminal::new(
        sink.clone(),
        (80, 24),
        2,
        probe(false, false, Some((0, 23))),
        RestoreLink::detached(),
    )
    .expect("inline terminal");
    // Typical modern terminal (Ghostty/Kitty/WezTerm): no OSC 7501 status answer.
    term.set_features(TerminalFeatures::resolve(
        Some("xterm-ghostty"),
        false,
        true,
    ));

    let section = PlainTextSection::new("composer");
    let view = LiveView {
        sections: vec![&section as &dyn LiveSection],
    };
    let first = term.draw_live(&view).expect("initial draw");
    assert!(first.drew);
    let rev_after_first = term.frame_revision();
    sink.take();

    // Idle startup writes zero OSC 9;4 bytes and zero frames.
    term.report_seat(SeatState::Idle).expect("initial idle");
    assert!(sink.take().is_empty(), "initial idle writes nothing");
    let idle = term.draw_live(&view).expect("idle draw");
    assert!(!idle.drew && idle.bytes == 0);
    assert_eq!(term.frame_revision(), rev_after_first);

    // Working -> Blocked -> Error -> Done -> Idle transitions.
    term.report_seat(SeatState::Working).expect("working");
    assert_eq!(sink.take(), PROGRESS_WORKING);
    term.report_seat(SeatState::Working)
        .expect("repeat working");
    assert!(sink.take().is_empty(), "unchanged state writes nothing");

    term.report_seat(SeatState::Blocked(Some(BlockKind::Permission)))
        .expect("blocked permission");
    assert_eq!(sink.take(), PROGRESS_PAUSED);
    term.report_seat(SeatState::Blocked(Some(BlockKind::Question)))
        .expect("blocked question");
    assert!(
        sink.take().is_empty(),
        "same OSC 9;4 paused payload is deduplicated"
    );

    term.report_seat(SeatState::Error).expect("error");
    assert_eq!(sink.take(), PROGRESS_ERROR);

    term.report_seat(SeatState::Done).expect("done");
    assert_eq!(sink.take(), PROGRESS_CLEAR);
    term.report_seat(SeatState::Idle).expect("idle after done");
    assert!(sink.take().is_empty(), "redundant clear writes nothing");

    // Zero idle frames were drawn across all state transitions.
    assert_eq!(term.frame_revision(), rev_after_first);
    let idle_after = term.draw_live(&view).expect("idle after transitions");
    assert!(!idle_after.drew && idle_after.bytes == 0);

    // OSC 9;4 leaves no visible artifacts in vt100.
    let mut vt = Vt::new(80, 24);
    vt.feed(PROGRESS_WORKING);
    vt.feed(PROGRESS_PAUSED);
    vt.feed(PROGRESS_ERROR);
    vt.feed(PROGRESS_CLEAR);
    assert!(vt.rows().iter().all(|row| row.is_empty()));
}

#[test]
fn restore_and_panic_restore_always_clear_once_written() {
    // 1. Normal teardown after Working clears OSC 9;4 once.
    let sink = ByteSink::default();
    let mut term = InlineTerminal::new(
        sink.clone(),
        (80, 24),
        2,
        ProbeReply::default(),
        RestoreLink::detached(),
    )
    .expect("inline terminal");
    term.set_features(TerminalFeatures::resolve(
        Some("xterm-256color"),
        false,
        true,
    ));
    sink.take();

    term.report_seat(SeatState::Working).expect("working");
    assert_eq!(sink.take(), PROGRESS_WORKING);

    term.restore().expect("first restore");
    let restored = sink.take();
    assert!(
        contains_bytes(&restored, PROGRESS_CLEAR),
        "restore after active progress must clear OSC 9;4: {restored:?}"
    );
    term.restore().expect("second restore");
    assert!(sink.take().is_empty(), "second restore writes nothing");

    // 2. Panic restore while Working clears OSC 9;4 unconditionally.
    let link = RestoreLink::detached();
    let sink = ByteSink::default();
    let mut term = InlineTerminal::new(
        sink.clone(),
        (80, 24),
        2,
        ProbeReply::default(),
        link.clone(),
    )
    .expect("inline terminal");
    term.set_features(TerminalFeatures::resolve(
        Some("xterm-256color"),
        false,
        true,
    ));
    sink.take();

    term.report_seat(SeatState::Working).expect("working");
    assert_eq!(sink.take(), PROGRESS_WORKING);

    let mut panic_bytes = Vec::new();
    assert!(link.restore_on_panic(&mut panic_bytes));
    assert!(
        contains_bytes(&panic_bytes, PROGRESS_CLEAR),
        "restore_on_panic must clear OSC 9;4: {panic_bytes:?}"
    );
    let mut second_panic = Vec::new();
    assert!(!link.restore_on_panic(&mut second_panic));
    assert!(second_panic.is_empty());

    // 3. No OSC 9;4 clear emitted when progress was never written.
    let sink = ByteSink::default();
    let mut untouched = InlineTerminal::new(
        sink.clone(),
        (80, 24),
        2,
        ProbeReply::default(),
        RestoreLink::detached(),
    )
    .expect("inline terminal");
    untouched.set_features(TerminalFeatures::resolve(
        Some("xterm-256color"),
        false,
        true,
    ));
    sink.take();
    untouched.restore().expect("restore untouched");
    let untouched_restore = sink.take();
    assert!(
        !contains_bytes(&untouched_restore, b"]9;4;"),
        "restore without prior progress must not emit OSC 9;4: {untouched_restore:?}"
    );
}

#[test]
fn suppressed_for_dumb_and_multiplexers_and_independent_of_7501_and_semantic_prompts() {
    for (label, features) in [
        (
            "TERM=dumb",
            TerminalFeatures::resolve(Some("dumb"), false, true),
        ),
        (
            "$TMUX set",
            TerminalFeatures::resolve(Some("xterm-256color"), true, true),
        ),
        (
            "TERM=tmux-256color",
            TerminalFeatures::resolve(Some("tmux-256color"), false, true),
        ),
        (
            "TERM=screen",
            TerminalFeatures::resolve(Some("screen"), false, true),
        ),
    ] {
        let sink = ByteSink::default();
        let mut term = InlineTerminal::new(
            sink.clone(),
            (80, 24),
            2,
            ProbeReply::default(),
            RestoreLink::detached(),
        )
        .expect("inline terminal");
        term.set_features(features);
        sink.take();
        term.report_seat(SeatState::Working).expect("working");
        term.report_seat(SeatState::Error).expect("error");
        term.restore().expect("restore");
        let bytes = sink.take();
        assert!(
            !contains_bytes(&bytes, b"]9;4;"),
            "{label}: expected zero OSC 9;4 bytes"
        );
    }

    // semantic_prompts = false and status_reporting = false still emit OSC 9;4 on normal TTYs.
    let sink = ByteSink::default();
    let probe_7501 = ProbeReply {
        status: Some(StatusSupport {
            working: true,
            idle: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut term = InlineTerminal::new(
        sink.clone(),
        (80, 24),
        2,
        probe_7501,
        RestoreLink::detached(),
    )
    .expect("inline terminal");
    term.set_features(TerminalFeatures::resolve(
        Some("xterm-256color"),
        false,
        false,
    ));
    term.set_status_reporting(false);
    sink.take();

    term.report_seat(SeatState::Working).expect("working");
    let bytes = sink.take();
    assert_eq!(
        bytes, PROGRESS_WORKING,
        "OSC 9;4 must still emit when OSC 7501 and OSC 133 are disabled"
    );
}
