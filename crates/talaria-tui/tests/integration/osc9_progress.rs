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

#[test]
fn panic_restore_racing_first_progress_write_still_clears_tab_progress() {
    use std::io;
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread;

    struct PausingWriter {
        stream: Arc<Mutex<Vec<u8>>>,
        arm_pause: Arc<Mutex<bool>>,
        entered_tx: Mutex<Option<mpsc::SyncSender<()>>>,
        resume_rx: Mutex<Option<mpsc::Receiver<()>>>,
    }

    impl io::Write for PausingWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.stream.lock().unwrap().extend_from_slice(buf);
            if *self.arm_pause.lock().unwrap() && contains_bytes(buf, PROGRESS_WORKING) {
                *self.arm_pause.lock().unwrap() = false;
                if let Some(tx) = self.entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = self.resume_rx.lock().unwrap().take() {
                    let _ = rx.recv();
                }
            }
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let stream = Arc::new(Mutex::new(Vec::new()));
    let arm_pause = Arc::new(Mutex::new(false));
    let (entered_tx, entered_rx) = mpsc::sync_channel(0);
    let (resume_tx, resume_rx) = mpsc::sync_channel(0);

    let link = RestoreLink::detached();
    let writer = PausingWriter {
        stream: Arc::clone(&stream),
        arm_pause: Arc::clone(&arm_pause),
        entered_tx: Mutex::new(Some(entered_tx)),
        resume_rx: Mutex::new(Some(resume_rx)),
    };
    let mut term = InlineTerminal::new(writer, (80, 24), 2, ProbeReply::default(), link.clone())
        .expect("inline terminal");
    term.set_features(TerminalFeatures::resolve(
        Some("xterm-ghostty"),
        false,
        true,
    ));
    stream.lock().unwrap().clear();
    *arm_pause.lock().unwrap() = true;

    let panic_link = link.clone();
    let panic_stream = Arc::clone(&stream);
    let panic_thread = thread::spawn(move || {
        // Wait until the very first OSC 9;4;3 working bytes have been written and paused in flight.
        entered_rx.recv().expect("writer entered progress write");
        let mut panic_bytes = Vec::new();
        assert!(
            panic_link.restore_on_panic(&mut panic_bytes),
            "panic restore must run during the in-flight progress write"
        );
        panic_stream.lock().unwrap().extend_from_slice(&panic_bytes);
        resume_tx.send(()).expect("resume paused writer");
        panic_bytes
    });

    term.report_seat(SeatState::Working)
        .expect("in-flight progress write");
    let panic_bytes = panic_thread.join().expect("panic thread");
    assert!(
        contains_bytes(&panic_bytes, PROGRESS_CLEAR),
        "panic restore racing first progress write must emit OSC 9;4;0: {panic_bytes:?}"
    );

    // Subsequent clean restore is a no-op, and the combined output ends cleared (never stranded in working).
    term.restore().expect("clean restore after panic");
    let combined = stream.lock().unwrap().clone();
    let last_working = combined
        .windows(PROGRESS_WORKING.len())
        .rposition(|w| w == PROGRESS_WORKING)
        .expect("working bytes were written");
    let last_clear = combined
        .windows(PROGRESS_CLEAR.len())
        .rposition(|w| w == PROGRESS_CLEAR)
        .expect("clear bytes must follow working bytes");
    assert!(
        last_clear > last_working,
        "terminal stream must end with OSC 9;4;0 after racing panic restore: {combined:?}"
    );
}

#[test]
fn panic_before_first_progress_bytes_reach_sink_never_leaves_working_active() {
    use std::io;
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread;

    struct PauseBeforeProgressBytes {
        stream: Arc<Mutex<Vec<u8>>>,
        armed: Arc<Mutex<bool>>,
        entered_tx: Mutex<Option<mpsc::SyncSender<()>>>,
        resume_rx: Mutex<Option<mpsc::Receiver<()>>>,
    }

    impl io::Write for PauseBeforeProgressBytes {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            // Pause BEFORE `PROGRESS_WORKING` reaches the sink so panic runs first.
            if *self.armed.lock().unwrap() && contains_bytes(buf, PROGRESS_WORKING) {
                *self.armed.lock().unwrap() = false;
                if let Some(tx) = self.entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = self.resume_rx.lock().unwrap().take() {
                    let _ = rx.recv();
                }
            }
            self.stream.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let stream = Arc::new(Mutex::new(Vec::new()));
    let armed = Arc::new(Mutex::new(false));
    let (entered_tx, entered_rx) = mpsc::sync_channel(0);
    let (resume_tx, resume_rx) = mpsc::sync_channel(0);

    let link = RestoreLink::detached();
    let writer = PauseBeforeProgressBytes {
        stream: Arc::clone(&stream),
        armed: Arc::clone(&armed),
        entered_tx: Mutex::new(Some(entered_tx)),
        resume_rx: Mutex::new(Some(resume_rx)),
    };
    let mut term = InlineTerminal::new(writer, (80, 24), 2, ProbeReply::default(), link.clone())
        .expect("inline terminal");
    term.set_features(TerminalFeatures::resolve(
        Some("xterm-ghostty"),
        false,
        true,
    ));
    stream.lock().unwrap().clear();
    *armed.lock().unwrap() = true;

    let panic_link = link.clone();
    let panic_stream = Arc::clone(&stream);
    let panic_thread = thread::spawn(move || {
        entered_rx.recv().expect("writer reached progress write");
        let mut panic_bytes = Vec::new();
        assert!(panic_link.restore_on_panic(&mut panic_bytes));
        panic_stream.lock().unwrap().extend_from_slice(&panic_bytes);
        resume_tx.send(()).expect("resume writer");
    });

    term.report_seat(SeatState::Working)
        .expect("paused progress write");
    panic_thread.join().expect("panic thread");
    term.restore().expect("clean restore");

    let combined = stream.lock().unwrap().clone();
    let last_working = combined
        .windows(PROGRESS_WORKING.len())
        .rposition(|w| w == PROGRESS_WORKING)
        .expect("working written");
    let last_clear = combined
        .windows(PROGRESS_CLEAR.len())
        .rposition(|w| w == PROGRESS_CLEAR)
        .expect("trailing clear must follow working");
    assert!(
        last_clear > last_working,
        "stream must end cleared even when panic runs before working bytes reach sink: {combined:?}"
    );
}
