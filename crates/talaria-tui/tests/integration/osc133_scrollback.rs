//! OSC 133 semantic prompt/output turn zones in inline scrollback.

use crate::support;

use ratatui::text::Line;
use support::{Alac, ByteSink, Vt, probe};
use talaria_core::session::{AssistantCell, Cell, CellId, NoticeCell, NoticeKind, UserCell};
use talaria_tui::history::{CellLines, PlainCellLines, render_zoned_cells};
use talaria_tui::live::{LiveSection, LiveView, PlainTextSection};
use talaria_tui::markdown::{MarkdownOptions, render_markdown};
use talaria_tui::reply_commit::{CUT_OFF_NOTICE, ReplyCommits};
use talaria_tui::terminal::{
    InlineTerminal, RestoreLink, ScrollbackZone, TerminalFeatures, flight_cast_scrollback,
};

const PROMPT_START: &[u8] = b"\x1b]133;A\x07";
const PROMPT_END: &[u8] = b"\x1b]133;B\x07";
const OUTPUT_START: &[u8] = b"\x1b]133;C\x07";
const OUTPUT_OK: &[u8] = b"\x1b]133;D;0\x07";
const OUTPUT_ERR: &[u8] = b"\x1b]133;D;1\x07";

struct MarkdownCells;

impl CellLines for MarkdownCells {
    fn lines(&self, cell: &Cell, width: u16) -> Vec<Line<'static>> {
        match cell {
            Cell::Assistant(reply) => render_markdown(
                &reply.text,
                &MarkdownOptions {
                    width,
                    ..MarkdownOptions::default()
                },
            ),
            _ => PlainCellLines.lines(cell, width),
        }
    }
}

fn user(id: u64, text: &str) -> Cell {
    Cell::User(UserCell {
        id: CellId::new(id),
        text: text.to_owned(),
        expanded_paste: None,
    })
}

fn assistant(id: u64, text: &str, sealed: bool) -> Cell {
    Cell::Assistant(AssistantCell {
        id: CellId::new(id),
        text: text.to_owned(),
        sealed,
        interim: false,
        transformed: false,
    })
}

fn notice(id: u64, kind: NoticeKind, text: &str) -> Cell {
    Cell::Notice(NoticeCell {
        id: CellId::new(id),
        kind,
        text: text.to_owned(),
        detail: None,
        body: None,
        refusal: false,
    })
}

fn count_seq(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .filter(|window| *window == needle)
        .count()
}

fn find_seq(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn make_terminal(features: TerminalFeatures) -> (InlineTerminal<ByteSink>, ByteSink) {
    let sink = ByteSink::default();
    let mut term = InlineTerminal::new(
        sink.clone(),
        (80, 24),
        2,
        probe(false, false, Some((0, 23))),
        RestoreLink::detached(),
    )
    .expect("inline terminal");
    term.set_features(features);
    sink.take();
    (term, sink)
}

#[test]
fn single_turn_emits_paired_markers_renders_cleanly_and_keeps_cast_clean() {
    let features = TerminalFeatures::resolve(Some("xterm-ghostty"), false, true);
    let (mut term, sink) = make_terminal(features);
    let mut in_turn = false;
    let prompt_cell = user(1, "Explain rust lifetimes");
    let reply_cell = assistant(2, "Lifetimes track borrow scope.", true);

    let prompt_chunks = render_zoned_cells(&[prompt_cell], &MarkdownCells, 80, &mut in_turn, None);
    let reply_chunks = render_zoned_cells(&[reply_cell], &MarkdownCells, 80, &mut in_turn, Some(0));

    // Cast scrollback receives plain lines and must never contain raw OSC 133 bytes.
    let flat_lines: Vec<Line<'static>> = prompt_chunks
        .iter()
        .chain(&reply_chunks)
        .flat_map(|chunk| chunk.lines.iter().cloned())
        .collect();
    let cast = flight_cast_scrollback(&flat_lines, 24);
    let cast_text = format!("{cast:?}");
    assert!(
        !cast_text.contains("]133;"),
        "flight cast output must never include OSC 133: {cast_text}"
    );

    term.commit_zoned(prompt_chunks).expect("commit prompt");
    term.commit_zoned(reply_chunks).expect("commit reply");
    let bytes = sink.take();

    assert_eq!(count_seq(&bytes, PROMPT_START), 1, "expected one 133;A");
    assert_eq!(count_seq(&bytes, PROMPT_END), 1, "expected one 133;B");
    assert_eq!(count_seq(&bytes, OUTPUT_START), 1, "expected one 133;C");
    assert_eq!(count_seq(&bytes, OUTPUT_OK), 1, "expected one 133;D;0");
    assert_eq!(count_seq(&bytes, OUTPUT_ERR), 0, "unexpected 133;D;1");

    let a = find_seq(&bytes, PROMPT_START).unwrap();
    let prompt_text = find_seq(&bytes, b"Explain rust lifetimes").unwrap();
    let b = find_seq(&bytes, PROMPT_END).unwrap();
    let c = find_seq(&bytes, OUTPUT_START).unwrap();
    let reply_text = find_seq(&bytes, b"Lifetimes track borrow scope.").unwrap();
    let d = find_seq(&bytes, OUTPUT_OK).unwrap();
    assert!(
        a < prompt_text && prompt_text < b && b < c && c < reply_text && reply_text < d,
        "markers out of order: a={a} prompt={prompt_text} b={b} c={c} reply={reply_text} d={d}"
    );

    // Verify both vt100 and alacritty_terminal render zero stray artifacts from OSC 133.
    let mut vt = Vt::new(80, 24);
    vt.feed(&bytes);
    let vt_text = vt.rows().join("\n");
    assert!(vt_text.contains("> Explain rust lifetimes"), "{vt_text}");
    assert!(
        vt_text.contains("Lifetimes track borrow scope."),
        "{vt_text}"
    );
    assert!(!vt_text.contains("133;"), "stray OSC text in vt: {vt_text}");

    let mut alac = Alac::new(80, 24);
    alac.feed(&bytes);
    let alac_text = alac.history_and_screen().join("\n");
    assert!(
        alac_text.contains("> Explain rust lifetimes"),
        "{alac_text}"
    );
    assert!(
        alac_text.contains("Lifetimes track borrow scope."),
        "{alac_text}"
    );
    assert!(
        !alac_text.contains("133;"),
        "stray OSC text in alac: {alac_text}"
    );
}

#[test]
fn multi_chunk_streaming_reply_stays_inside_one_output_zone() {
    let features = TerminalFeatures::resolve(Some("xterm-kitty"), false, true);
    let (mut term, sink) = make_terminal(features);
    let mut commits = ReplyCommits::new();
    let mut in_turn = false;

    // Commit user prompt first.
    let prompt_chunks = commits.final_lines_zoned(
        &[user(1, "Write three sections")],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(prompt_chunks).expect("commit prompt");

    // Stream three separate Markdown blocks through ReplyCommits::before_frame_zoned.
    let stream_1 = "Paragraph one.\n\nParagraph two.\n";
    let chunks_1 = commits.before_frame_zoned(
        &[assistant(2, stream_1, false)],
        0,
        true,
        &MarkdownCells,
        80,
    );
    assert_eq!(chunks_1.len(), 1);
    assert_eq!(chunks_1[0].zone, ScrollbackZone::Output);
    term.commit_zoned(chunks_1).expect("chunk 1");

    let stream_2 = "Paragraph one.\n\nParagraph two.\n\nParagraph three.\n";
    let chunks_2 = commits.before_frame_zoned(
        &[assistant(2, stream_2, false)],
        0,
        true,
        &MarkdownCells,
        80,
    );
    assert_eq!(chunks_2.len(), 1);
    assert_eq!(chunks_2[0].zone, ScrollbackZone::Output);
    term.commit_zoned(chunks_2).expect("chunk 2");

    // Finalize reply and close turn with exit 0.
    let full = "Paragraph one.\n\nParagraph two.\n\nParagraph three.\n";
    let final_chunks = commits.final_lines_zoned(
        &[assistant(2, full, true)],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(final_chunks).expect("final chunk");
    term.finish_output_zone(0).expect("finish output zone");
    // Repeated finish_output_zone on an already-closed turn emits nothing.
    term.finish_output_zone(0).expect("second finish");

    let bytes = sink.take();
    assert_eq!(count_seq(&bytes, PROMPT_START), 1);
    assert_eq!(count_seq(&bytes, PROMPT_END), 1);
    assert_eq!(
        count_seq(&bytes, OUTPUT_START),
        1,
        "multi-chunk streaming reply must not open multiple 133;C zones"
    );
    assert_eq!(
        count_seq(&bytes, OUTPUT_OK),
        1,
        "multi-chunk streaming reply must close with exactly one 133;D;0"
    );
    let c = find_seq(&bytes, OUTPUT_START).unwrap();
    let p1 = find_seq(&bytes, b"Paragraph one.").unwrap();
    let p2 = find_seq(&bytes, b"Paragraph two.").unwrap();
    let p3 = find_seq(&bytes, b"Paragraph three.").unwrap();
    let d = find_seq(&bytes, OUTPUT_OK).unwrap();
    assert!(c < p1 && p1 < p2 && p2 < p3 && p3 < d);
}

#[test]
fn failed_interrupted_and_cutoff_turns_close_with_nonzero_status() {
    let features = TerminalFeatures::resolve(Some("xterm-256color"), false, true);

    // Failed / interrupted turn via finish_output_zone(1).
    let (mut term, sink) = make_terminal(features);
    let mut in_turn = false;
    let prompt_chunks = render_zoned_cells(
        &[user(1, "Run failing check")],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    let error_chunks = render_zoned_cells(
        &[notice(2, NoticeKind::Error, "Command failed.")],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(prompt_chunks).expect("prompt");
    term.commit_zoned(error_chunks).expect("error notice");
    term.finish_output_zone(1).expect("finish error");
    let bytes = sink.take();
    assert_eq!(count_seq(&bytes, PROMPT_START), 1);
    assert_eq!(count_seq(&bytes, OUTPUT_START), 1);
    assert_eq!(count_seq(&bytes, OUTPUT_ERR), 1);
    assert_eq!(count_seq(&bytes, OUTPUT_OK), 0);

    // Streaming reply cut off by session reload emits CUT_OFF_NOTICE and 133;D;1.
    let (mut term, sink) = make_terminal(features);
    let mut commits = ReplyCommits::new();
    let early = commits.before_frame_zoned(
        &[assistant(1, "Part one.\n\nPart two.\n", false)],
        0,
        true,
        &MarkdownCells,
        80,
    );
    term.commit_zoned(early).expect("early chunk");
    let cut = commits
        .replaced_zoned(&MarkdownCells, 80)
        .expect("cut-off notice");
    assert_eq!(cut.zone, ScrollbackZone::OutputEnd { exit_code: 1 });
    term.commit_zoned(vec![cut]).expect("cut-off commit");
    let bytes = sink.take();
    assert_eq!(count_seq(&bytes, OUTPUT_START), 1);
    assert_eq!(count_seq(&bytes, OUTPUT_ERR), 1);
    assert!(
        find_seq(&bytes, CUT_OFF_NOTICE.as_bytes()).is_some(),
        "cut-off notice missing"
    );
}

#[test]
fn suppressed_for_dumb_terminal_multiplexers_and_disabled_setting() {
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
            "TERM=screen-256color",
            TerminalFeatures::resolve(Some("screen-256color"), false, true),
        ),
        (
            "semantic_prompts=false",
            TerminalFeatures::resolve(Some("xterm-256color"), false, false),
        ),
    ] {
        let (mut term, sink) = make_terminal(features);
        let mut in_turn = false;
        let chunks = render_zoned_cells(
            &[user(1, "hello"), assistant(2, "world", true)],
            &MarkdownCells,
            80,
            &mut in_turn,
            Some(0),
        );
        term.commit_zoned(chunks).expect("commit");
        term.finish_output_zone(0).expect("finish");
        let bytes = sink.take();
        assert_eq!(
            count_seq(&bytes, b"\x1b]133;"),
            0,
            "{label}: expected zero OSC 133 bytes"
        );
    }
}

#[test]
fn suppressed_while_overlay_or_workspace_owns_screen_and_flushed_on_return() {
    let features = TerminalFeatures::resolve(Some("xterm-256color"), false, true);

    // Temporary overlay suppresses OSC 133 while open and flushes paired markers on close.
    let (mut term, sink) = make_terminal(features);
    term.open_overlay().expect("open overlay");
    sink.take();

    let mut in_turn = false;
    let prompt = render_zoned_cells(
        &[user(1, "during overlay")],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    let reply = render_zoned_cells(
        &[assistant(2, "overlay answer", true)],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(prompt).expect("queue prompt");
    term.commit_zoned(reply).expect("queue reply");
    term.finish_output_zone(0).expect("queue finish");
    let while_open = sink.take();
    assert!(
        while_open.is_empty(),
        "no bytes may be written to scrollback while overlay owns screen: {while_open:?}"
    );

    term.close_overlay().expect("close overlay");
    let after_close = sink.take();
    assert_eq!(count_seq(&after_close, PROMPT_START), 1);
    assert_eq!(count_seq(&after_close, PROMPT_END), 1);
    assert_eq!(count_seq(&after_close, OUTPUT_START), 1);
    assert_eq!(count_seq(&after_close, OUTPUT_OK), 1);

    // Persistent workspace suppresses OSC 133 while active and flushes paired markers on leave.
    let (mut term, sink) = make_terminal(features);
    term.enter_workspace().expect("enter workspace");
    sink.take();

    let mut in_turn = false;
    let chunks = render_zoned_cells(
        &[
            user(1, "in workspace"),
            assistant(2, "workspace answer", true),
        ],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(chunks).expect("queue in workspace");
    term.finish_output_zone(0)
        .expect("queue finish in workspace");
    assert!(
        sink.take().is_empty(),
        "no OSC 133 bytes may be written while workspace owns screen"
    );

    term.leave_workspace().expect("leave workspace");
    let after_leave = sink.take();
    assert_eq!(count_seq(&after_leave, PROMPT_START), 1);
    assert_eq!(count_seq(&after_leave, PROMPT_END), 1);
    assert_eq!(count_seq(&after_leave, OUTPUT_START), 1);
    assert_eq!(count_seq(&after_leave, OUTPUT_OK), 1);
}

#[test]
fn startup_notices_stay_plain_and_multi_turn_batches_close_each_turn() {
    let features = TerminalFeatures::resolve(Some("xterm-256color"), false, true);
    let (mut term, sink) = make_terminal(features);
    let mut in_turn = false;

    let startup = render_zoned_cells(
        &[notice(1, NoticeKind::System, "Connected to Hermes.")],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    assert_eq!(startup.len(), 1);
    assert_eq!(startup[0].zone, ScrollbackZone::Plain);
    term.commit_zoned(startup).expect("commit startup notice");
    assert_eq!(count_seq(&sink.take(), b"\x1b]133;"), 0);

    let two_turns = render_zoned_cells(
        &[
            user(2, "first"),
            assistant(3, "one", true),
            user(4, "second"),
            assistant(5, "two", true),
        ],
        &MarkdownCells,
        80,
        &mut in_turn,
        Some(0),
    );
    term.commit_zoned(two_turns).expect("commit two turns");
    let bytes = sink.take();
    assert_eq!(count_seq(&bytes, PROMPT_START), 2);
    assert_eq!(count_seq(&bytes, PROMPT_END), 2);
    assert_eq!(count_seq(&bytes, OUTPUT_START), 2);
    assert_eq!(count_seq(&bytes, OUTPUT_OK), 2);

    // Idle redraws emit zero OSC 133 bytes and zero frames after the first draw.
    let section = PlainTextSection::new("ready");
    let view = LiveView {
        sections: vec![&section as &dyn LiveSection],
    };
    assert!(term.draw_live(&view).expect("first draw").drew);
    sink.take();
    let idle = term.draw_live(&view).expect("idle draw");
    assert!(!idle.drew && idle.bytes == 0);
    assert!(sink.take().is_empty());
}

#[test]
fn zero_row_output_zones_emit_c_and_d_for_empty_reply_error_and_interrupt() {
    let features = TerminalFeatures::resolve(Some("xterm-ghostty"), false, true);

    // 1. Successful empty reply (no assistant text): A B C D;0.
    let (mut term, sink) = make_terminal(features);
    let mut in_turn = false;
    let prompt = render_zoned_cells(
        &[user(1, "empty reply please")],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    assert!(in_turn, "prompt must keep turn active until completion");
    term.commit_zoned(prompt).expect("commit prompt");
    term.finish_output_zone(0).expect("finish empty reply");
    let bytes = sink.take();
    assert_eq!(count_seq(&bytes, PROMPT_START), 1);
    assert_eq!(count_seq(&bytes, PROMPT_END), 1);
    assert_eq!(count_seq(&bytes, OUTPUT_START), 1);
    assert_eq!(count_seq(&bytes, OUTPUT_OK), 1);
    assert_eq!(count_seq(&bytes, OUTPUT_ERR), 0);
    let b = find_seq(&bytes, PROMPT_END).unwrap();
    let c = find_seq(&bytes, OUTPUT_START).unwrap();
    let d = find_seq(&bytes, OUTPUT_OK).unwrap();
    assert!(b < c && c < d, "expected B < C < D;0");

    // 2. Zero-row interruption or failure without text: A B C D;1.
    let (mut term, sink) = make_terminal(features);
    let mut in_turn = false;
    let prompt = render_zoned_cells(
        &[user(1, "stop immediately")],
        &MarkdownCells,
        80,
        &mut in_turn,
        Some(1),
    );
    assert!(
        !in_turn,
        "final_exit closes in_turn even without output rows"
    );
    term.commit_zoned(prompt)
        .expect("commit prompt + empty end");
    let bytes = sink.take();
    assert_eq!(count_seq(&bytes, PROMPT_START), 1);
    assert_eq!(count_seq(&bytes, PROMPT_END), 1);
    assert_eq!(count_seq(&bytes, OUTPUT_START), 1);
    assert_eq!(count_seq(&bytes, OUTPUT_ERR), 1);
    assert_eq!(count_seq(&bytes, OUTPUT_OK), 0);

    // 3. Error notice and interrupted notice while in_turn stays true classify as Output.
    for (kind, text) in [
        (NoticeKind::Error, "Provider failed."),
        (NoticeKind::Diagnostic, "Interrupted."),
    ] {
        let (mut term, sink) = make_terminal(features);
        let mut in_turn = false;
        let prompt = render_zoned_cells(
            &[user(1, "run turn")],
            &MarkdownCells,
            80,
            &mut in_turn,
            None,
        );
        assert!(in_turn);
        let notice_chunks = render_zoned_cells(
            &[notice(2, kind, text)],
            &MarkdownCells,
            80,
            &mut in_turn,
            None,
        );
        assert_eq!(notice_chunks.len(), 1);
        assert_eq!(notice_chunks[0].zone, ScrollbackZone::Output);
        term.commit_zoned(prompt).expect("prompt");
        term.commit_zoned(notice_chunks).expect("notice");
        term.finish_output_zone(1).expect("finish");
        let bytes = sink.take();
        assert_eq!(count_seq(&bytes, PROMPT_START), 1);
        assert_eq!(count_seq(&bytes, PROMPT_END), 1);
        assert_eq!(count_seq(&bytes, OUTPUT_START), 1);
        assert_eq!(count_seq(&bytes, OUTPUT_ERR), 1);
        assert_eq!(count_seq(&bytes, OUTPUT_OK), 0);
        let c = find_seq(&bytes, OUTPUT_START).unwrap();
        let body = find_seq(&bytes, text.as_bytes()).unwrap();
        let d = find_seq(&bytes, OUTPUT_ERR).unwrap();
        assert!(c < body && body < d);
    }
}

#[test]
fn overlay_open_across_failed_turn_and_succeeded_turn_preserves_exit_codes_1_then_0() {
    let features = TerminalFeatures::resolve(Some("xterm-ghostty"), false, true);
    let (mut term, sink) = make_terminal(features);
    let mut commits = ReplyCommits::new();
    let mut in_turn = false;

    // Turn 1 starts inline and streams one closed paragraph into scrollback.
    let p1 = commits.final_lines_zoned(
        &[user(1, "first prompt")],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(p1).expect("commit p1");
    let early = commits.before_frame_zoned(
        &[assistant(
            2,
            "First paragraph.\n\nSecond paragraph.\n",
            false,
        )],
        0,
        true,
        &MarkdownCells,
        80,
    );
    term.commit_zoned(early).expect("commit early");
    let before_overlay = sink.take();
    assert_eq!(count_seq(&before_overlay, PROMPT_START), 1);
    assert_eq!(count_seq(&before_overlay, OUTPUT_START), 1);
    assert_eq!(count_seq(&before_overlay, OUTPUT_OK), 0);
    assert_eq!(count_seq(&before_overlay, OUTPUT_ERR), 0);

    // Open an overlay (such as `/processes`) while Turn 1 fails and queued Turn 2 succeeds.
    term.open_overlay().expect("open overlay");
    sink.take();

    let rest_and_err = commits.final_lines_zoned(
        &[
            assistant(2, "First paragraph.\n\nSecond paragraph.\n", true),
            notice(3, NoticeKind::Error, "Turn 1 failed."),
        ],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(rest_and_err).expect("queue turn 1 end");
    term.finish_output_zone(1).expect("queue turn 1 exit=1");
    in_turn = false;

    let p2 = commits.final_lines_zoned(
        &[user(4, "second prompt")],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(p2).expect("queue p2");
    let r2 = commits.final_lines_zoned(
        &[assistant(5, "Second answer.", true)],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(r2).expect("queue r2");
    term.finish_output_zone(0).expect("queue turn 2 exit=0");
    assert!(
        sink.take().is_empty(),
        "no OSC 133 bytes may be written while overlay is open"
    );

    // Closing the overlay must emit D;1 for Turn 1 followed by A B C D;0 for Turn 2.
    term.close_overlay().expect("close overlay");
    let after_close = sink.take();
    assert_eq!(
        count_seq(&after_close, OUTPUT_ERR),
        1,
        "turn 1 must close with D;1"
    );
    assert_eq!(
        count_seq(&after_close, OUTPUT_OK),
        1,
        "turn 2 must close with D;0"
    );
    assert_eq!(count_seq(&after_close, PROMPT_START), 1);
    assert_eq!(count_seq(&after_close, OUTPUT_START), 1);
    let d1 = find_seq(&after_close, OUTPUT_ERR).unwrap();
    let a2 = find_seq(&after_close, PROMPT_START).unwrap();
    let d2 = find_seq(&after_close, OUTPUT_OK).unwrap();
    assert!(
        d1 < a2 && a2 < d2,
        "expected turn 1 D;1 ({d1}) < turn 2 A ({a2}) < turn 2 D;0 ({d2})"
    );
}

#[test]
fn restore_and_panic_restore_close_open_output_zone_and_pending_prompt_as_interrupted() {
    let features = TerminalFeatures::resolve(Some("xterm-ghostty"), false, true);

    // 1. Clean /quit restore while a streaming reply has opened OSC 133;C emits OSC 133;D;1.
    let (mut term, sink) = make_terminal(features);
    let mut commits = ReplyCommits::new();
    let mut in_turn = false;
    let prompt = commits.final_lines_zoned(
        &[user(1, "stream this")],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(prompt).expect("prompt");
    let partial = commits.before_frame_zoned(
        &[assistant(
            2,
            "First paragraph.\n\nSecond paragraph.\n",
            false,
        )],
        0,
        true,
        &MarkdownCells,
        80,
    );
    term.commit_zoned(partial).expect("partial");
    let streamed = sink.take();
    assert_eq!(count_seq(&streamed, OUTPUT_START), 1);
    assert_eq!(count_seq(&streamed, OUTPUT_ERR), 0);

    term.restore().expect("restore during streaming");
    let restored = sink.take();
    assert_eq!(
        count_seq(&restored, OUTPUT_ERR),
        1,
        "restore during open output zone must emit OSC 133;D;1: {restored:?}"
    );

    // 2. Clean restore while only prompt A/B was emitted closes with zero-row C + D;1.
    let (mut term, sink) = make_terminal(features);
    let mut in_turn = false;
    let prompt = render_zoned_cells(
        &[user(1, "quit before reply")],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(prompt).expect("prompt");
    sink.take();
    term.restore().expect("restore with pending prompt");
    let restored = sink.take();
    assert_eq!(count_seq(&restored, OUTPUT_START), 1);
    assert_eq!(count_seq(&restored, OUTPUT_ERR), 1);
    assert!(find_seq(&restored, OUTPUT_START).unwrap() < find_seq(&restored, OUTPUT_ERR).unwrap());

    // 3. Panic restore while output zone is open emits OSC 133;D;1.
    let link = RestoreLink::detached();
    let sink = ByteSink::default();
    let mut term = InlineTerminal::new(
        sink.clone(),
        (80, 24),
        2,
        probe(false, false, Some((0, 23))),
        link.clone(),
    )
    .expect("inline terminal");
    term.set_features(features);
    sink.take();
    let mut in_turn = false;
    let chunks = render_zoned_cells(
        &[user(1, "panic mid-stream"), assistant(2, "half", false)],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(chunks).expect("commit");
    sink.take();
    let mut panic_bytes = Vec::new();
    assert!(link.restore_on_panic(&mut panic_bytes));
    assert_eq!(
        count_seq(&panic_bytes, OUTPUT_ERR),
        1,
        "panic restore during open output zone must emit OSC 133;D;1: {panic_bytes:?}"
    );

    // 4. Clean restore after a properly closed turn emits zero extra OSC 133 bytes.
    let (mut term, sink) = make_terminal(features);
    let mut in_turn = false;
    let chunks = render_zoned_cells(
        &[user(1, "done"), assistant(2, "ok", true)],
        &MarkdownCells,
        80,
        &mut in_turn,
        Some(0),
    );
    term.commit_zoned(chunks).expect("commit closed turn");
    sink.take();
    term.restore().expect("restore after closed turn");
    assert_eq!(count_seq(&sink.take(), b"\x1b]133;"), 0);
}

#[test]
fn covered_finish_output_zone_tracks_pending_zone_incrementally_across_many_chunks() {
    let features = TerminalFeatures::resolve(Some("xterm-ghostty"), false, true);
    let (mut term, sink) = make_terminal(features);
    term.open_overlay().expect("open overlay");
    sink.take();

    let mut in_turn = false;
    let prompt = render_zoned_cells(
        &[user(1, "long turn")],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(prompt).expect("queue prompt");
    for i in 0..200 {
        let chunk = render_zoned_cells(
            &[assistant(i + 2, &format!("chunk {i}"), true)],
            &MarkdownCells,
            80,
            &mut in_turn,
            None,
        );
        term.commit_zoned(chunk).expect("queue output chunk");
    }
    // Repeated redraw finishes while covered must remain O(1) and emit only one end marker.
    for _ in 0..200 {
        term.finish_output_zone(1).expect("finish while covered");
    }
    assert!(sink.take().is_empty());

    term.close_overlay().expect("close overlay");
    let flushed = sink.take();
    assert_eq!(count_seq(&flushed, PROMPT_START), 1);
    assert_eq!(count_seq(&flushed, OUTPUT_START), 1);
    assert_eq!(count_seq(&flushed, OUTPUT_ERR), 1);
    assert_eq!(count_seq(&flushed, OUTPUT_OK), 0);
}

#[test]
fn panic_during_paused_first_output_batch_never_emits_d_before_c() {
    use std::io;
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread;

    struct PauseBeforeOutputBatch {
        stream: Arc<Mutex<Vec<u8>>>,
        armed: Arc<Mutex<bool>>,
        entered_tx: Mutex<Option<mpsc::SyncSender<()>>>,
        resume_rx: Mutex<Option<mpsc::Receiver<()>>>,
    }

    impl io::Write for PauseBeforeOutputBatch {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            // Pause BEFORE writing the first output batch containing `OSC 133;C` to the sink.
            if *self.armed.lock().unwrap() && find_seq(buf, OUTPUT_START).is_some() {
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
    let writer = PauseBeforeOutputBatch {
        stream: Arc::clone(&stream),
        armed: Arc::clone(&armed),
        entered_tx: Mutex::new(Some(entered_tx)),
        resume_rx: Mutex::new(Some(resume_rx)),
    };

    let mut term = InlineTerminal::new(
        writer,
        (80, 24),
        2,
        probe(false, false, Some((0, 23))),
        link.clone(),
    )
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
        entered_rx.recv().expect("writer entered output batch");
        let mut panic_bytes = Vec::new();
        assert!(panic_link.restore_on_panic(&mut panic_bytes));
        panic_stream.lock().unwrap().extend_from_slice(&panic_bytes);
        resume_tx.send(()).expect("resume output batch");
    });

    let mut in_turn = true;
    let output_chunks = render_zoned_cells(
        &[assistant(1, "streaming paragraph", false)],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(output_chunks)
        .expect("paused first output batch");
    panic_thread.join().expect("panic thread");
    term.restore().expect("clean teardown after panic");

    let combined = stream.lock().unwrap().clone();
    assert_eq!(
        count_seq(&combined, OUTPUT_START),
        1,
        "expected exactly one C marker: {combined:?}"
    );
    assert_eq!(
        count_seq(&combined, OUTPUT_ERR),
        1,
        "expected exactly one D;1 marker: {combined:?}"
    );
    let c = find_seq(&combined, OUTPUT_START).expect("C marker");
    let d1 = find_seq(&combined, OUTPUT_ERR).expect("D;1 marker");
    assert!(
        c < d1,
        "OSC 133;D;1 must never be emitted before OSC 133;C: {combined:?}"
    );
}

fn extract_osc133_markers(bytes: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 6 <= bytes.len() {
        if &bytes[i..i + 6] == b"\x1b]133;" {
            let start = i + 6;
            if let Some(rel_end) = bytes[start..].iter().position(|&b| b == 0x07) {
                out.push(String::from_utf8_lossy(&bytes[start..start + rel_end]).into_owned());
                i = start + rel_end + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

#[test]
fn panic_during_first_reply_batch_after_prompt_emits_single_balanced_zone() {
    use std::io;
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread;

    struct PauseOnMarker {
        stream: Arc<Mutex<Vec<u8>>>,
        needle: &'static [u8],
        armed: Arc<Mutex<bool>>,
        pause_after_write: bool,
        entered_tx: Mutex<Option<mpsc::SyncSender<()>>>,
        resume_rx: Mutex<Option<mpsc::Receiver<()>>>,
    }

    impl io::Write for PauseOnMarker {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let trigger = *self.armed.lock().unwrap() && find_seq(buf, self.needle).is_some();
            if trigger && !self.pause_after_write {
                *self.armed.lock().unwrap() = false;
                if let Some(tx) = self.entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = self.resume_rx.lock().unwrap().take() {
                    let _ = rx.recv();
                }
            }
            self.stream.lock().unwrap().extend_from_slice(buf);
            if trigger && self.pause_after_write {
                *self.armed.lock().unwrap() = false;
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

    // Cover both pausing BEFORE the first reply's `OSC 133;C` bytes reach the sink and AFTER
    // they reach the sink (before `send` finishes), starting from an already emitted `A B` prompt.
    for pause_after_write in [false, true] {
        let stream = Arc::new(Mutex::new(Vec::new()));
        let armed = Arc::new(Mutex::new(false));
        let (entered_tx, entered_rx) = mpsc::sync_channel(0);
        let (resume_tx, resume_rx) = mpsc::sync_channel(0);
        let link = RestoreLink::detached();
        let writer = PauseOnMarker {
            stream: Arc::clone(&stream),
            needle: OUTPUT_START,
            armed: Arc::clone(&armed),
            pause_after_write,
            entered_tx: Mutex::new(Some(entered_tx)),
            resume_rx: Mutex::new(Some(resume_rx)),
        };
        let mut term = InlineTerminal::new(
            writer,
            (80, 24),
            2,
            probe(false, false, Some((0, 23))),
            link.clone(),
        )
        .expect("inline terminal");
        term.set_features(TerminalFeatures::resolve(
            Some("xterm-ghostty"),
            false,
            true,
        ));
        stream.lock().unwrap().clear();

        // Emit the preceding prompt (`A B`) first so `ZONE_PROMPT_PENDING` is published.
        let mut in_turn = false;
        let prompt = render_zoned_cells(
            &[user(1, "preceding prompt")],
            &MarkdownCells,
            80,
            &mut in_turn,
            None,
        );
        term.commit_zoned(prompt).expect("prompt commit");
        *armed.lock().unwrap() = true;

        let panic_link = link.clone();
        let panic_stream = Arc::clone(&stream);
        let panic_thread = thread::spawn(move || {
            entered_rx.recv().expect("writer entered first output");
            let mut panic_bytes = Vec::new();
            assert!(panic_link.restore_on_panic(&mut panic_bytes));
            panic_stream.lock().unwrap().extend_from_slice(&panic_bytes);
            resume_tx.send(()).expect("resume first output");
        });

        let output = render_zoned_cells(
            &[assistant(2, "streaming first reply", false)],
            &MarkdownCells,
            80,
            &mut in_turn,
            None,
        );
        term.commit_zoned(output)
            .expect("first reply batch during panic");
        panic_thread.join().expect("panic thread");
        term.restore().expect("clean teardown after panic");

        let combined = stream.lock().unwrap().clone();
        assert_eq!(
            extract_osc133_markers(&combined),
            vec!["A", "B", "C", "D;1"],
            "panic during first reply batch after A B must emit single balanced zone (pause_after_write={pause_after_write}): {combined:?}"
        );
    }
}

#[test]
fn panic_during_finish_output_zone_and_output_end_emits_single_end_marker() {
    use std::io;
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread;

    struct PauseOnEnd {
        stream: Arc<Mutex<Vec<u8>>>,
        armed: Arc<Mutex<bool>>,
        pause_after_write: bool,
        entered_tx: Mutex<Option<mpsc::SyncSender<()>>>,
        resume_rx: Mutex<Option<mpsc::Receiver<()>>>,
    }

    impl io::Write for PauseOnEnd {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let trigger = *self.armed.lock().unwrap() && find_seq(buf, OUTPUT_OK).is_some();
            if trigger && !self.pause_after_write {
                *self.armed.lock().unwrap() = false;
                if let Some(tx) = self.entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = self.resume_rx.lock().unwrap().take() {
                    let _ = rx.recv();
                }
            }
            self.stream.lock().unwrap().extend_from_slice(buf);
            if trigger && self.pause_after_write {
                *self.armed.lock().unwrap() = false;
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

    // 1. Panic claiming while `finish_output_zone(0)` is paused before or after writing `D;0`.
    // 2. Panic claiming while an `OutputEnd` batch is paused before or after writing `D;0`.
    for (via_batch, pause_after_write) in
        [(false, false), (false, true), (true, false), (true, true)]
    {
        let stream = Arc::new(Mutex::new(Vec::new()));
        let armed = Arc::new(Mutex::new(false));
        let (entered_tx, entered_rx) = mpsc::sync_channel(0);
        let (resume_tx, resume_rx) = mpsc::sync_channel(0);
        let link = RestoreLink::detached();
        let writer = PauseOnEnd {
            stream: Arc::clone(&stream),
            armed: Arc::clone(&armed),
            pause_after_write,
            entered_tx: Mutex::new(Some(entered_tx)),
            resume_rx: Mutex::new(Some(resume_rx)),
        };
        let mut term = InlineTerminal::new(
            writer,
            (80, 24),
            2,
            probe(false, false, Some((0, 23))),
            link.clone(),
        )
        .expect("inline terminal");
        term.set_features(TerminalFeatures::resolve(
            Some("xterm-ghostty"),
            false,
            true,
        ));
        stream.lock().unwrap().clear();

        let mut in_turn = false;
        let open = render_zoned_cells(
            &[user(1, "prompt"), assistant(2, "first half", false)],
            &MarkdownCells,
            80,
            &mut in_turn,
            None,
        );
        term.commit_zoned(open).expect("open turn");
        *armed.lock().unwrap() = true;

        let panic_link = link.clone();
        let panic_stream = Arc::clone(&stream);
        let panic_thread = thread::spawn(move || {
            entered_rx.recv().expect("writer paused on D;0");
            let mut panic_bytes = Vec::new();
            assert!(panic_link.restore_on_panic(&mut panic_bytes));
            panic_stream.lock().unwrap().extend_from_slice(&panic_bytes);
            resume_tx.send(()).expect("resume D;0 write");
        });

        if via_batch {
            let end = render_zoned_cells(
                &[assistant(3, "final half", true)],
                &MarkdownCells,
                80,
                &mut in_turn,
                Some(0),
            );
            term.commit_zoned(end).expect("output end batch");
        } else {
            term.finish_output_zone(0).expect("finish output zone");
        }
        panic_thread.join().expect("panic thread");
        term.restore().expect("clean teardown");

        let combined = stream.lock().unwrap().clone();
        assert_eq!(
            extract_osc133_markers(&combined),
            vec!["A", "B", "C", "D;0"],
            "must emit exactly one start and one end (via_batch={via_batch}, pause_after_write={pause_after_write}): {combined:?}"
        );
    }

    // 3. Panic claiming BEFORE `finish_output_zone(0)` starts: panic emits `D;1`, finish emits nothing.
    let stream = Arc::new(Mutex::new(Vec::new()));
    let link = RestoreLink::detached();
    let writer = PauseOnEnd {
        stream: Arc::clone(&stream),
        armed: Arc::new(Mutex::new(false)),
        pause_after_write: false,
        entered_tx: Mutex::new(None),
        resume_rx: Mutex::new(None),
    };
    let mut term = InlineTerminal::new(
        writer,
        (80, 24),
        2,
        probe(false, false, Some((0, 23))),
        link.clone(),
    )
    .expect("inline terminal");
    term.set_features(TerminalFeatures::resolve(
        Some("xterm-ghostty"),
        false,
        true,
    ));
    stream.lock().unwrap().clear();
    let mut in_turn = false;
    let open = render_zoned_cells(
        &[user(1, "prompt"), assistant(2, "reply", false)],
        &MarkdownCells,
        80,
        &mut in_turn,
        None,
    );
    term.commit_zoned(open).expect("open turn");
    let mut panic_bytes = Vec::new();
    assert!(link.restore_on_panic(&mut panic_bytes));
    stream.lock().unwrap().extend_from_slice(&panic_bytes);
    term.finish_output_zone(0)
        .expect("finish after panic is a no-op");
    term.restore().expect("clean restore after panic");
    let combined = stream.lock().unwrap().clone();
    assert_eq!(
        extract_osc133_markers(&combined),
        vec!["A", "B", "C", "D;1"],
        "panic before finish_output_zone must emit exactly one D;1 and zero D;0: {combined:?}"
    );
}
