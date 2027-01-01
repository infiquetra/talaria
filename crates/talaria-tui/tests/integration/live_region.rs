//! How the live region at the bottom is redrawn: nothing is written when nothing changed, a frame
//! costs bytes in proportion to what changed and never to the history above, synchronized output
//! brackets every write only when the terminal supports it, and a region that shrinks, grows or
//! changes text leaves no stale rows behind.

use crate::support;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use support::{Alac, ByteSink, Vt, live_view_sections, probe, tagged};
use talaria_tui::live::{
    ComposerGap, ConversationStart, FrameStats, LiveSection, LiveView, PlainTextSection,
    max_live_height,
};
use talaria_tui::status::StatusPalette;
use talaria_tui::terminal::{InlineTerminal, RestoreLink};

const COLS: u16 = 80;
const ROWS: u16 = 24;

/// Opens a synchronized update.
const SYNC_OPEN: &[u8] = b"\x1b[?2026h";

/// Closes a synchronized update.
const SYNC_CLOSE: &[u8] = b"\x1b[?2026l";

#[test]
fn composer_gap_never_takes_a_row_from_the_live_tail_docks_composer_or_palette() {
    let [tail, dock, working, composer, palette, status] = [
        "reply\nmore",
        "Building a workflow\nPlanning",
        "Working",
        "╭──╮\n│> │\n╰──╯",
        "one\ntwo\nthree",
        "ready",
    ]
    .map(PlainTextSection::new);
    let mut view = LiveView {
        sections: vec![&tail, &dock, &working, &composer, &palette, &status],
    };
    let plain = LiveView {
        sections: view.sections.clone(),
    };
    view.sections.insert(3, &ComposerGap);
    let required: u16 = plain.sections.iter().map(|s| s.height(COLS)).sum();
    for budget in 0..=max_live_height(ROWS) {
        let mut layout = view.layout(COLS, budget);
        for (i, rect) in layout.iter().enumerate() {
            assert_eq!(view.rows_of(i, COLS, budget), rect.height);
        }
        assert_eq!(layout.remove(3).height, u16::from(budget > required));
        for (actual, expected) in layout.iter().zip(plain.layout(COLS, budget)) {
            assert_eq!(actual.height, expected.height, "budget {budget}");
        }
    }
}

#[test]
fn composer_gap_keeps_default_inline_background_and_stays_out_of_prompt_zones() {
    use ratatui::style::Color;
    use talaria_tui::history::{ScrollbackZone, ZonedLines};
    use talaria_tui::terminal::TerminalFeatures;
    use talaria_tui::theme::Rgb;

    if crate::color::run_with_terminal_colors(
        "live_region::composer_gap_keeps_default_inline_background_and_stays_out_of_prompt_zones",
    ) {
        return;
    }
    let mut rig = Rig::new(true, 3);
    rig.term.set_features(TerminalFeatures::resolve(
        Some("xterm-ghostty"),
        false,
        true,
    ));
    rig.term.set_inline_theme(
        Some((Style::new().bg(Color::Blue), Rgb(255, 255, 255))),
        false,
    );
    let composer = PlainTextSection::new("╭──╮\n│> │\n╰──╯");
    let working = PlainTextSection::new("Working");
    let view = LiveView {
        sections: vec![&working, &ComposerGap, &composer],
    };
    rig.term.draw_live(&view).unwrap();
    rig.term
        .commit_zoned(vec![
            ZonedLines {
                zone: ScrollbackZone::Prompt,
                lines: vec!["question".into()],
            },
            ZonedLines {
                zone: ScrollbackZone::OutputEnd { exit_code: 0 },
                lines: vec!["answer".into()],
            },
        ])
        .unwrap();
    rig.term.draw_live(&view).unwrap();
    let bytes = rig.sink.take();
    let mut vt = vt100::Parser::new(ROWS, COLS, 0);
    vt.process(&rig.setup);
    vt.process(&bytes);
    let screen = vt.screen();
    let lines: Vec<_> = screen.rows(0, COLS).collect();
    let border = lines.iter().position(|row| row.starts_with('╭')).unwrap();
    assert_eq!(lines[border - 2].trim(), "Working");
    assert!(lines[border - 1].trim().is_empty());
    let gap = u16::try_from(border - 1).unwrap();
    for col in 0..COLS {
        assert_eq!(
            screen.cell(gap, col).unwrap().bgcolor(),
            vt100::Color::Default
        );
        assert_ne!(
            screen.cell(gap + 1, col).unwrap().bgcolor(),
            vt100::Color::Default
        );
    }
    let zones: Vec<_> = find_all(&bytes, b"\x1b]133;")
        .into_iter()
        .map(|at| bytes[at + b"\x1b]133;".len()])
        .collect();
    assert_eq!(zones, b"ABCD");
}

#[test]
fn workspace_composer_gap_has_the_transcript_background_and_yields_to_the_hint() {
    use ratatui::style::Color;
    use talaria_tui::history::PlainCellLines;
    use talaria_tui::pager::Details;
    use talaria_tui::workspace::{self, WorkspaceView, menu::MenuState};

    if crate::color::run_with_terminal_colors(
        "live_region::workspace_composer_gap_has_the_transcript_background_and_yields_to_the_hint",
    ) {
        return;
    }
    let file = talaria_app::theme_file::parse(
        r##"
schema = 1
extends = "dark"
[elements."transcript.background"]
bg = "#102030"
[elements."workspace.background"]
bg = "#302010"
"##,
    )
    .unwrap();
    let theme = crate::view_colours_support::resolve(Some(&file)).theme;
    for (height, gap) in [(1, true), (usize::from(max_live_height(ROWS)) - 2, false)] {
        let dock = PlainTextSection::new(&vec!["dock"; height].join("\n"));
        let composer = PlainTextSection::new("composer");
        let footer = LiveView {
            sections: vec![&dock, &ComposerGap, &composer],
        };
        let view = WorkspaceView {
            entries: &[],
            details: Details::Expanded,
            panel: Default::default(),
            menu: MenuState::hidden(),
            checklist: None,
            checklist_expanded: false,
            footer: &footer,
            work: None,
        };
        let mut buffer = Buffer::empty(Rect::new(0, 0, COLS, ROWS));
        workspace::draw_with_theme(
            &view,
            buffer.area,
            &mut buffer,
            &PlainCellLines,
            &theme.views,
        );
        let rows = crate::view_colours_support::text(&buffer);
        assert!(rows[23].contains("Ctrl+O transcript"));
        assert_eq!(rows[22].trim(), "composer");
        assert_eq!(
            rows.iter().filter(|row| row.trim() == "dock").count(),
            height
        );
        if gap {
            assert_eq!(rows[20].trim(), "dock");
            assert!(rows[21].trim().is_empty());
            for col in 0..COLS {
                assert_eq!(buffer[(col, 21)].bg, Color::Rgb(16, 32, 48));
            }
        } else {
            assert_eq!(rows[21].trim(), "dock");
        }
    }
}

#[test]
fn opening_aligns_the_real_commands_and_uses_a_small_layout_when_space_runs_out() {
    let start = ConversationStart::new(&StatusPalette::default());
    let draw = |width, height| {
        let area = Rect::new(3, 2, width, height);
        let mut buffer = Buffer::empty(area);
        start.render(area, &mut buffer);
        (area.y..area.bottom())
            .map(|y| {
                (area.x..area.right())
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(start.height(80), 7);
    let wide = draw(80, 7);
    assert!(wide[1].contains("Talaria"));
    let command_column = |row: &str| row.chars().position(|symbol| symbol == '/');
    let column = command_column(&wide[3]).unwrap();
    assert_eq!(command_column(&wide[4]), Some(column));
    assert_eq!(command_column(&wide[5]), Some(column));
    assert!(wide[4].contains("/workflows   Browse workflows"));

    for (width, height) in [(35, 3), (80, 2)] {
        let compact = draw(width, height);
        assert!(compact[0].contains("Talaria"));
        assert!(compact[1].contains("/resume"));
    }
    assert_eq!(start.height(19), 0);
}

#[test]
fn clearing_a_viewport_at_row_zero_never_erases_the_display_from_home() {
    for operation in ["draw", "resize", "commit", "close overlay", "restore"] {
        let sink = ByteSink::default();
        let mut term = InlineTerminal::new(
            sink.clone(),
            (COLS, ROWS),
            2,
            probe(false, false, Some((0, 0))),
            RestoreLink::detached(),
        )
        .expect("new terminal at row zero");
        let mut vt = vt100::Parser::new(ROWS, COLS, 0);
        let mut alac = Alac::new(COLS, ROWS);
        let setup = sink.take();
        vt.process(&setup);
        alac.feed(&setup);
        let sections = texts(&["LIVE# one", "LIVE# two"]);
        if operation != "draw" {
            term.draw_live(&view_of(&sections)).expect("initial frame");
            let bytes = sink.take();
            vt.process(&bytes);
            alac.feed(&bytes);
        }
        assert_eq!(term.viewport().y, 0);

        let rows = if operation == "resize" { 3 } else { ROWS };
        match operation {
            "draw" => {
                term.draw_live(&view_of(&sections)).expect("draw");
            }
            "resize" => {
                vt.screen_mut().set_size(rows, COLS);
                alac.resize(COLS, rows);
                term.resize(COLS, rows).expect("shrink to three rows");
                assert_eq!(term.viewport().y, 0);
            }
            "commit" => term.commit_lines(tagged(1)).expect("commit at row zero"),
            "close overlay" => {
                term.open_overlay().expect("open overlay");
                let bytes = sink.take();
                vt.process(&bytes);
                alac.feed(&bytes);
                term.close_overlay().expect("close overlay");
            }
            "restore" => term.restore().expect("restore"),
            _ => unreachable!(),
        }
        let bytes = sink.take();
        let mut cleared_first_row = false;
        let mut erased_from_second_row = false;
        for (at, byte) in bytes.iter().enumerate() {
            let (row, _) = vt.screen().cursor_position();
            if bytes[at..].starts_with(b"\x1b[K") && row == 0 {
                cleared_first_row = true;
            }
            if bytes[at..].starts_with(b"\x1b[J") {
                assert!(row > 0, "{operation} erased the display from row zero");
                erased_from_second_row |= row == 1;
            }
            vt.process(std::slice::from_ref(byte));
        }
        assert!(cleared_first_row, "{operation} did not clear the first row");
        assert!(
            erased_from_second_row,
            "{operation} did not erase from row one"
        );
        alac.feed(&bytes);
        let screen: Vec<String> = vt
            .screen()
            .rows(0, COLS)
            .map(|line| line.trim_end().to_owned())
            .collect();
        assert_eq!(alac.screen(), screen, "{operation} emulator disagreement");
        let mut expected = vec![String::new(); usize::from(rows)];
        match operation {
            "draw" => {
                expected[0] = "LIVE# one".into();
                expected[1] = "LIVE# two".into();
            }
            "commit" => {
                expected[0] = "line 0001".into();
                expected[1] = "LIVE# one".into();
                expected[2] = "LIVE# two".into();
            }
            _ => {}
        }
        assert_eq!(screen, expected, "{operation} changed the screen contents");
        let expected_cursor_row = match operation {
            "commit" => 1,
            _ => 0,
        };
        assert_eq!(
            vt.screen().cursor_position(),
            (expected_cursor_row, 0),
            "{operation} left the cursor on the wrong row"
        );
    }
}

/// A terminal under test, the sink it writes into and the bytes its set-up wrote.
struct Rig {
    term: InlineTerminal<ByteSink>,
    sink: ByteSink,
    setup: Vec<u8>,
}

impl Rig {
    /// 80x24, the probe cursor at the bottom row, so the viewport is bottom-anchored.
    fn new(sync: bool, live_height: u16) -> Self {
        let sink = ByteSink::default();
        let term = InlineTerminal::new(
            sink.clone(),
            (COLS, ROWS),
            live_height,
            probe(sync, false, Some((0, ROWS - 1))),
            RestoreLink::detached(),
        )
        .expect("new terminal");
        let setup = sink.take();
        Self { term, sink, setup }
    }

    /// Draw the sections and return what the call reported and the bytes it wrote. The report
    /// must agree with the bytes.
    fn draw(&mut self, sections: &[PlainTextSection]) -> (FrameStats, Vec<u8>) {
        let stats = self.term.draw_live(&view_of(sections)).expect("draw_live");
        let bytes = self.sink.take();
        assert_eq!(
            stats.bytes,
            bytes.len(),
            "the frame must report every byte it wrote"
        );
        assert_eq!(
            stats.drew,
            !bytes.is_empty(),
            "`drew` is true exactly when a byte was written"
        );
        (stats, bytes)
    }

    /// Draw and let the emulator see the bytes.
    fn draw_into(&mut self, vt: &mut Vt, sections: &[PlainTextSection]) -> FrameStats {
        let (stats, bytes) = self.draw(sections);
        vt.feed(&bytes);
        stats
    }
}

/// A live view that borrows the given sections.
fn view_of(sections: &[PlainTextSection]) -> LiveView<'_> {
    LiveView {
        sections: sections
            .iter()
            .map(|section| section as &dyn LiveSection)
            .collect(),
    }
}

/// One section per text.
fn texts(lines: &[&str]) -> Vec<PlainTextSection> {
    lines
        .iter()
        .map(|line| PlainTextSection::new(line))
        .collect()
}

/// The 24 screen rows: `above` blank rows, then the given rows, then blank rows to the bottom.
fn screen_of(above: usize, rows: &[&str]) -> Vec<String> {
    let below = usize::from(ROWS) - above - rows.len();
    std::iter::repeat_n("", above)
        .chain(rows.iter().copied())
        .chain(std::iter::repeat_n("", below))
        .map(String::from)
        .collect()
}

/// Positions of every `needle` in `haystack`.
fn find_all(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    haystack
        .windows(needle.len())
        .enumerate()
        .filter(|(_, window)| *window == needle)
        .map(|(at, _)| at)
        .collect()
}

/// Printable form of some bytes for failure messages.
fn shown(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\x1b', "ESC")
}

#[test]
fn idle_draw_writes_zero_bytes() {
    let mut rig = Rig::new(false, 2);
    let sections = live_view_sections(2);
    let nothing = FrameStats {
        drew: false,
        bytes: 0,
    };

    let (first, _) = rig.draw(&sections);
    assert!(first.drew && first.bytes > 0, "the first frame paints");

    let (second, bytes) = rig.draw(&sections);
    assert_eq!(second, nothing, "the same view again changes nothing");
    assert!(bytes.is_empty(), "wrote {}", shown(&bytes));

    rig.term.resize(COLS, ROWS).expect("same-size resize");
    assert!(
        rig.sink.is_empty(),
        "a same-size resize wrote {}",
        shown(&rig.sink.take())
    );
    let (third, bytes) = rig.draw(&sections);
    assert_eq!(third, nothing, "the draw after a same-size resize is idle");
    assert!(bytes.is_empty(), "wrote {}", shown(&bytes));

    let changed = texts(&["LIVE# 1", "LIVE# changed"]);
    let (fourth, _) = rig.draw(&changed);
    assert!(fourth.drew, "control: a real change does draw");
}

#[test]
fn activity_sweep_frame_writes_only_changed_cells() {
    use talaria_tui::activity::{ActivityClock, ActivityLine, ActivityStyle, FRAME_MS};
    use talaria_tui::theme::{
        ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource, Rgb,
        TerminalColors, ThemeInputs, resolve,
    };
    let terminal = TerminalColors {
        background: Some(Rgb(0, 0, 0)),
        foreground: Some(Rgb(200, 200, 200)),
    };
    let theme = resolve(&ThemeInputs {
        skin: None,
        skipped: &[],
        follow_hermes_skin: true,
        polarity: (Polarity::Dark, PolaritySource::Default),
        depth: (ColorDepth::TrueColor, DepthSource::Default),
        motion: (Motion::Full, MotionSource::Default),
        terminal,
    });
    let style = ActivityStyle::from_theme(&theme, terminal);
    let composer = PlainTextSection::new("LIVE# composer");
    let mut rig = Rig::new(false, 2);
    let mut draw = |sections: Vec<&dyn LiveSection>| {
        let stats = rig
            .term
            .draw_live(&LiveView { sections })
            .expect("draw_live");
        let bytes = rig.sink.take();
        assert_eq!(stats.bytes, bytes.len());
        bytes.len()
    };
    let row = |elapsed_ms| ActivityLine {
        activity: None,
        elapsed_ms,
        tokens: None,
        quiet_ms: None,
        interrupt: Some("Esc"),
        interrupt_armed: false,
        style: &style,
    };

    // Idle: no row, and the same view again writes nothing and asks for no wake.
    assert!(draw(vec![&composer]) > 0, "the first frame paints");
    assert_eq!(draw(vec![&composer]), 0, "an idle redraw writes nothing");
    let idle = ActivityClock::default();
    assert_eq!(
        idle.next_wake(Motion::Full, std::time::Instant::now()),
        None
    );

    let start = row(500);
    assert!(draw(vec![&start, &composer]) > 0, "the row appears");
    assert_eq!(
        draw(vec![&start, &composer]),
        0,
        "the same moment again writes nothing"
    );
    let next = row(500 + FRAME_MS);
    let frame = draw(vec![&next, &composer]);
    assert!(frame > 0, "the glow moved");
    assert!(
        frame < 1_200,
        "one sweep frame rewrites only the cells near the glow: {frame} bytes"
    );
}

/// Bytes of one single-character change after `history` committed lines, from a fresh terminal.
fn one_character_change_bytes(history: usize) -> usize {
    let mut rig = Rig::new(false, 2);
    rig.term.commit_lines(tagged(history)).expect("commit");
    rig.sink.take();

    let (first, _) = rig.draw(&texts(&["LIVE# status ok", "LIVE# value a"]));
    assert!(first.drew && first.bytes > 0);
    let (changed, _) = rig.draw(&texts(&["LIVE# status ok", "LIVE# value b"]));
    assert!(changed.drew && changed.bytes > 0, "the change must draw");
    changed.bytes
}

#[test]
fn frame_bytes_do_not_grow_with_history() {
    let after_ten = one_character_change_bytes(10);
    let after_a_thousand = one_character_change_bytes(1_000);
    assert!(
        after_ten.abs_diff(after_a_thousand) <= 16,
        "a one-character frame wrote {after_ten} bytes after 10 lines and {after_a_thousand} \
         after 1,000"
    );
}

/// Six rows of 69 columns whose fourth row carries `marker`.
fn six_rows(marker: char) -> Vec<PlainTextSection> {
    (1..=6)
        .map(|number| {
            let mark = if number == 4 { marker } else { 'm' };
            let row = format!("LIVE# {number} {}{mark}{}", "a".repeat(30), "b".repeat(30));
            PlainTextSection::new(&row)
        })
        .collect()
}

#[test]
fn one_character_change_writes_less_than_full_repaint() {
    let mut rig = Rig::new(false, 6);
    assert_eq!(rig.term.viewport(), Rect::new(0, 18, COLS, 6));

    let (first, _) = rig.draw(&six_rows('m'));
    assert!(first.drew && first.bytes > 0);

    let (one, _) = rig.draw(&six_rows('n'));
    assert!(one.drew && one.bytes > 0, "the change must draw");

    rig.term.resize(COLS - 1, ROWS).expect("resize");
    rig.sink.take();
    let (full, _) = rig.draw(&six_rows('n'));
    assert!(full.drew);
    assert!(
        one.bytes * 2 < full.bytes,
        "one changed character wrote {} bytes, a full repaint of six rows wrote {}",
        one.bytes,
        full.bytes
    );
}

/// One write the sequence under test made, with text that must sit inside the update.
struct Step {
    name: &'static str,
    bytes: Vec<u8>,
    inside: Vec<&'static str>,
}

/// Every kind of write, in an order a real session produces them.
fn run_sequence(sync: bool) -> Vec<Step> {
    let mut rig = Rig::new(sync, 2);
    let mut steps = vec![Step {
        name: "set-up",
        bytes: std::mem::take(&mut rig.setup),
        inside: vec![],
    }];

    let first = texts(&["LIVE# one", "LIVE# PPPPP"]);
    let (_, bytes) = rig.draw(&first);
    steps.push(Step {
        name: "first live frame",
        bytes,
        inside: vec!["LIVE#"],
    });

    let (idle, bytes) = rig.draw(&first);
    assert_eq!(idle.bytes, 0);
    steps.push(Step {
        name: "idle live frame",
        bytes,
        inside: vec![],
    });

    let (_, bytes) = rig.draw(&texts(&["LIVE# one", "LIVE# QQQQQ"]));
    steps.push(Step {
        name: "changed live frame",
        bytes,
        inside: vec!["QQQQQ"],
    });

    rig.term.commit_lines(tagged(3)).expect("commit");
    steps.push(Step {
        name: "history batch",
        bytes: rig.sink.take(),
        inside: vec!["line 0001", "line 0002", "line 0003"],
    });

    rig.term.resize(COLS, 20).expect("resize");
    steps.push(Step {
        name: "resize clear",
        bytes: rig.sink.take(),
        inside: vec!["\x1b[J"],
    });

    let after_resize = texts(&["LIVE# one", "LIVE# QQQQQ"]);
    let (_, bytes) = rig.draw(&after_resize);
    steps.push(Step {
        name: "live frame after resize",
        bytes,
        inside: vec!["LIVE#"],
    });

    rig.term.open_overlay().expect("open overlay");
    steps.push(Step {
        name: "overlay open",
        bytes: rig.sink.take(),
        inside: vec![],
    });

    rig.term
        .draw_overlay(|_area: Rect, buf: &mut Buffer| {
            buf.set_string(0, 0, "OVERLAYTEXT", Style::default());
        })
        .expect("draw overlay");
    steps.push(Step {
        name: "overlay frame",
        bytes: rig.sink.take(),
        inside: vec!["OVERLAYTEXT"],
    });

    rig.term.close_overlay().expect("close overlay");
    steps.push(Step {
        name: "overlay close",
        bytes: rig.sink.take(),
        inside: vec![],
    });

    let (_, bytes) = rig.draw(&after_resize);
    steps.push(Step {
        name: "live frame after overlay",
        bytes,
        inside: vec!["LIVE#"],
    });

    steps
}

/// Every occurrence of `needle` has exactly one update open at that point.
fn assert_inside_update(step: &Step, needle: &str) {
    let at = find_all(&step.bytes, needle.as_bytes());
    assert!(
        !at.is_empty(),
        "step `{}` never wrote `{needle}`: {}",
        step.name,
        shown(&step.bytes)
    );
    for position in at {
        let opened = find_all(&step.bytes[..position], SYNC_OPEN).len();
        let closed = find_all(&step.bytes[..position], SYNC_CLOSE).len();
        assert_eq!(
            opened,
            closed + 1,
            "step `{}` wrote `{needle}` outside a synchronized update: {}",
            step.name,
            shown(&step.bytes)
        );
    }
}

/// Opens and closes alternate, starting with an open, and none is left open.
fn assert_paired(name: &str, bytes: &[u8]) {
    let mut marks: Vec<(usize, bool)> = find_all(bytes, SYNC_OPEN)
        .into_iter()
        .map(|at| (at, true))
        .chain(
            find_all(bytes, SYNC_CLOSE)
                .into_iter()
                .map(|at| (at, false)),
        )
        .collect();
    marks.sort_unstable();
    let mut open = false;
    for (_, is_open) in marks {
        assert_ne!(
            open,
            is_open,
            "unpaired update markers in `{name}`: {}",
            shown(bytes)
        );
        open = is_open;
    }
    assert!(
        !open,
        "`{name}` left a synchronized update open: {}",
        shown(bytes)
    );
}

#[test]
fn synchronized_output_only_when_supported() {
    let with_support = run_sequence(true);
    let mut everything = Vec::new();
    for step in &with_support {
        assert_paired(step.name, &step.bytes);
        for needle in &step.inside {
            assert_inside_update(step, needle);
        }
        everything.extend_from_slice(&step.bytes);
    }
    assert_paired("the whole sequence", &everything);
    let idle = with_support
        .iter()
        .find(|step| step.name == "idle live frame")
        .expect("idle step");
    assert!(idle.bytes.is_empty(), "an idle frame writes nothing at all");

    for step in run_sequence(false) {
        assert!(
            find_all(&step.bytes, b"\x1b[?2026").is_empty(),
            "step `{}` wrote synchronized output without support: {}",
            step.name,
            shown(&step.bytes)
        );
    }
}

#[test]
fn same_height_draws_clear_old_text_across_changed_and_idle_frames() {
    let mut rig = Rig::new(false, 2);
    let mut vt = Vt::new(COLS, ROWS);
    vt.feed(&rig.setup);
    for lines in [
        ["first long row", "second long row"],
        ["new", "short"],
        ["x", "y"],
    ] {
        let view = texts(&lines);
        assert!(rig.draw_into(&mut vt, &view).drew);
        assert_eq!(vt.rows(), screen_of(22, &lines));
        assert!(!rig.draw_into(&mut vt, &view).drew);
    }
}

#[test]
fn shrinking_live_region_leaves_no_stale_rows() {
    let mut rig = Rig::new(false, 8);
    let mut vt = Vt::new(COLS, ROWS);
    vt.feed(&rig.setup);
    assert_eq!(rig.term.viewport(), Rect::new(0, 16, COLS, 8));

    let tall = live_view_sections(8);
    rig.draw_into(&mut vt, &tall);
    assert_eq!(
        vt.rows(),
        screen_of(
            16,
            &[
                "LIVE# 1", "LIVE# 2", "LIVE# 3", "LIVE# 4", "LIVE# 5", "LIVE# 6", "LIVE# 7",
                "LIVE# 8",
            ]
        )
    );

    let short = live_view_sections(3);
    rig.draw_into(&mut vt, &short);
    assert_eq!(rig.term.viewport(), Rect::new(0, 16, COLS, 3));
    assert_eq!(
        vt.rows(),
        screen_of(16, &["LIVE# 1", "LIVE# 2", "LIVE# 3"]),
        "the top stays and the five freed rows are blank"
    );
}

#[test]
fn growing_live_region_leaves_no_stale_rows() {
    let mut rig = Rig::new(false, 2);
    let mut vt = Vt::new(COLS, ROWS);
    vt.feed(&rig.setup);

    rig.draw_into(&mut vt, &texts(&["PREVIOUS-1", "PREVIOUS-2"]));
    assert_eq!(rig.term.viewport(), Rect::new(0, 22, COLS, 2));
    assert_eq!(vt.rows(), screen_of(22, &["PREVIOUS-1", "PREVIOUS-2"]));

    rig.draw_into(&mut vt, &texts(&["\n\nNEW-3\nNEW-4"]));
    assert_eq!(rig.term.viewport(), Rect::new(0, 20, COLS, 4));
    let rows = vt.rows();
    assert_eq!(rows, screen_of(20, &["", "", "NEW-3", "NEW-4"]));
    assert!(
        rows.iter().all(|row| !row.contains("OLD")),
        "old live text survived the growth: {rows:?}"
    );
}

#[test]
fn changed_line_shows_its_new_text() {
    let mut rig = Rig::new(false, 2);
    let mut vt = Vt::new(COLS, ROWS);
    vt.feed(&rig.setup);

    let first = rig.draw_into(&mut vt, &texts(&["LIVE# fixed", "LIVE# alpha"]));
    assert_eq!(vt.rows(), screen_of(22, &["LIVE# fixed", "LIVE# alpha"]));

    let second = rig.draw_into(&mut vt, &texts(&["LIVE# fixed", "LIVE# alphb"]));
    assert!(
        second.bytes < first.bytes,
        "the one-character frame wrote {} bytes, the first frame {}",
        second.bytes,
        first.bytes
    );
    assert_eq!(vt.rows()[23], "LIVE# alphb");

    rig.draw_into(&mut vt, &texts(&["LIVE# fixed", "LIVE# a"]));
    assert_eq!(
        vt.rows(),
        screen_of(22, &["LIVE# fixed", "LIVE# a"]),
        "a shortened line keeps no tail of the old text"
    );
}

fn numbered(count: usize) -> Vec<ratatui::text::Line<'static>> {
    (1..=count)
        .map(|n| ratatui::text::Line::from(format!("row {n:02}")))
        .collect()
}

fn line_texts(lines: &[ratatui::text::Line<'_>]) -> Vec<String> {
    lines.iter().map(ToString::to_string).collect()
}

/// The rows a cut tail draws into `height` rows.
fn drawn_tail(lines: Vec<ratatui::text::Line<'static>>, height: u16) -> Vec<String> {
    let section =
        talaria_tui::markdown::section::MarkdownTailSection::cut_with(lines, 15, |hidden| {
            ratatui::text::Line::from(format!("marker {hidden}"))
        });
    let area = Rect::new(0, 0, 20, height.min(section.height(20)));
    let mut buf = Buffer::empty(area);
    section.render(area, &mut buf);
    (0..area.height)
        .map(|y| {
            (0..area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

#[test]
fn a_tail_that_fits_is_drawn_whole_without_a_marker() {
    let lines = numbered(15);
    assert_eq!(drawn_tail(lines.clone(), 22), line_texts(&lines));
}

#[test]
fn a_cut_tail_starts_with_a_marker_counting_every_row_not_drawn() {
    let lines = numbered(40);
    let kept = drawn_tail(lines.clone(), 22);
    assert_eq!(
        kept.len(),
        15,
        "the cap stays at 15 rows, the marker among them"
    );
    assert_eq!(kept[0], "marker 26");
    assert_eq!(kept[1..], line_texts(&lines[26..]));
}

#[test]
fn a_tail_the_layout_shortens_keeps_the_marker_and_counts_the_rows_it_drops() {
    let lines = numbered(40);
    let kept = drawn_tail(lines.clone(), 10);
    assert_eq!(kept[0], "marker 31");
    assert_eq!(kept[1..], line_texts(&lines[31..]));
    // Rows that fit the cap but not the layout get the marker too.
    let lines = numbered(12);
    let kept = drawn_tail(lines.clone(), 10);
    assert_eq!(kept[0], "marker 3");
    assert_eq!(kept[1..], line_texts(&lines[3..]));
    // One row holds only the marker.
    assert_eq!(drawn_tail(numbered(12), 1), ["marker 12"]);
}

#[test]
fn the_cut_marker_says_how_many_rows_wait_and_which_key_shows_them() {
    use talaria_tui::live::tail_cut_text;
    assert_eq!(
        tail_cut_text(26, false, Some("Ctrl+O")),
        "\u{2191} 26 earlier rows are not in scrollback yet \u{b7} Ctrl+O shows them now"
    );
    assert_eq!(
        tail_cut_text(1, false, Some("F2")),
        "\u{2191} 1 earlier row is not in scrollback yet \u{b7} F2 shows it now"
    );
    // A long reply already trimmed before the cut: the count is a floor.
    assert_eq!(
        tail_cut_text(26, true, Some("Ctrl+O")),
        "\u{2191} more than 26 earlier rows are not in scrollback yet \u{b7} Ctrl+O shows them now"
    );
    // No key opens the transcript: name the view instead.
    assert_eq!(
        tail_cut_text(26, false, None),
        "\u{2191} 26 earlier rows are not in scrollback yet \u{b7} the transcript view shows them"
    );
}
