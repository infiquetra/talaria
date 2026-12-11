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
