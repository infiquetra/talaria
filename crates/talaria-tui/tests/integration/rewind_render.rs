//! Rewind overlay drawing and keys. Issue 233. Checkpoint rewind and diff.
//!
//! Tests 37 to 43 call `draw_rewind` first. Test 44 calls `key_to_rewind` first. The diff
//! render options type is not on this branch, so the draw takes the view's own document.

use crate::support;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use support::{Alac, ByteSink, probe};
use talaria_core::rewind::{
    DiffDoc, LineStyle, RewindKey, RewindScreen, RewindState, RewindView, ViewLine, ViewRow,
};
use talaria_tui::diff_view::DiffTints;
use talaria_tui::rewind::{RewindTheme, draw_rewind, key_to_rewind};
use talaria_tui::terminal::{InlineTerminal, RestoreLink};
use talaria_tui::tool_cell::ToolTheme;

fn theme() -> RewindTheme {
    RewindTheme {
        selected: Style::default(),
        dim: Style::default(),
        warning: Style::default(),
        accent: Style::default(),
        diff: ToolTheme::default(),
        tints: DiffTints::default(),
    }
}

fn draw(view: &RewindView<'_>, cols: u16, rows: u16) -> Buffer {
    let area = Rect::new(0, 0, cols, rows);
    let mut buf = Buffer::empty(area);
    draw_rewind(view, area, &mut buf, &theme());
    buf
}

fn row_text(buf: &Buffer, y: u16) -> String {
    let mut text = String::new();
    for x in 0..buf.area.width {
        text.push_str(buf[(x, y)].symbol());
    }
    text.trim_end().to_string()
}

fn rows_of(buf: &Buffer) -> Vec<String> {
    (0..buf.area.height).map(|y| row_text(buf, y)).collect()
}

fn line(text: &str, style: LineStyle) -> ViewLine {
    ViewLine {
        text: text.to_string(),
        style,
    }
}

fn turns_view() -> RewindView<'static> {
    RewindView {
        screen: RewindScreen::Turns,
        title: "Rewind · choose a prompt to go back to".to_string(),
        rows: vec![
            ViewRow {
                mark: true,
                label: "#3".to_string(),
                age: "2m ago".to_string(),
                clock: String::new(),
                text: "change alpha to beta in notes.txt",
                tail: "files",
            },
            ViewRow {
                mark: false,
                label: "#2".to_string(),
                age: "5m ago".to_string(),
                clock: String::new(),
                text: "create notes.txt with the line alpha",
                tail: "files",
            },
            ViewRow {
                mark: false,
                label: "#1".to_string(),
                age: "9m ago".to_string(),
                clock: String::new(),
                text: "hello",
                tail: "·",
            },
            ViewRow {
                mark: false,
                label: "#4".to_string(),
                age: String::new(),
                clock: String::new(),
                text: "no time",
                tail: "",
            },
        ],
        selected: 0,
        first_visible: 0,
        body: Vec::new(),
        diff: None,
        diff_scroll: 0,
        footer: "↑↓ choose · enter open · esc close".to_string(),
    }
}

#[test]
fn turn_list_layout_80x24() {
    let buf = draw(&turns_view(), 80, 24);
    let rows = rows_of(&buf);
    assert_eq!(rows[0], " Rewind · choose a prompt to go back to");
    assert_eq!(
        rows[1],
        " › #3  2m ago    change alpha to beta in notes.txt                        files"
    );
    assert_eq!(
        rows[2],
        "   #2  5m ago    create notes.txt with the line alpha                     files"
    );
    assert_eq!(
        rows[3],
        "   #1  9m ago    hello                                                        ·"
    );
    assert!(
        rows[4].contains("no time") && !rows[4].contains("ago"),
        "a missing time leaves the age blank: {}",
        rows[4]
    );
    assert_eq!(rows[23], "↑↓ choose · enter open · esc close");
}

#[test]
fn checkpoint_notes_stay_muted_even_when_clipped_or_containing_shortcuts() {
    use crate::view_colours_support::at_text;
    use talaria_core::rewind::text;
    use talaria_tui::theme::ColorDepth;
    use unicode_width::UnicodeWidthStr;

    let resolved = crate::review_render::automatic(ColorDepth::TrueColor);
    let mut view = turns_view();
    let off = text::FOOTER_CHECKPOINTS_OFF;
    let unknown = text::footer_checkpoints_unknown("busy\u{1b} · esc retry\u{202e}");
    for (note, width, visible) in [
        (off, 80, off),
        (off, 42, "chec…"),
        (
            unknown.as_str(),
            90,
            "checkpoints unknown: busy␛ · esc retry‹U+202E›",
        ),
    ] {
        view.footer = text::turns_footer(Some(note));
        let mut buf = Buffer::empty(Rect::new(0, 0, width, 7));
        resolved.draw_rewind(&view, true, buf.area, &mut buf);
        let footer = row_text(&buf, 6);
        assert_eq!(footer, text::turns_footer(Some(visible)));
        let muted = at_text(&buf, "close").style();
        assert_eq!(muted.fg, resolved.elements["rewind.metadata"].fg);
        let key_fg = resolved.elements["dialog.key"].fg;
        for key in ["enter", "esc close"] {
            assert_eq!(Some(at_text(&buf, key).fg), key_fg);
        }
        let start = u16::try_from(text::TURNS_FOOTER.width()).unwrap();
        let end = u16::try_from(footer.width()).unwrap();
        for x in start..end {
            assert_eq!(buf[(x, 6)].style(), muted, "{visible} at column {x}");
        }
    }
}

#[test]
fn actions_and_confirm_panels() {
    let state = RewindState::default();
    let mut view = state.view(0);
    view.screen = RewindScreen::Actions;
    view.title = "Prompt #3 · 2m ago".to_string();
    view.body = vec![
        line("change alpha to beta in notes.txt", LineStyle::Normal),
        line(
            "c  Rewind the conversation to before this prompt (files stay as they are)",
            LineStyle::Normal,
        ),
        line(
            "f  Also restore files to checkpoint abcdef01 · 14:02 · before patch",
            LineStyle::Normal,
        ),
        line("d  Show file changes since this prompt", LineStyle::Normal),
        line(
            "This is the oldest checkpoint Hermes still keeps. Edits made after this prompt but before 14:02 may not be undone.",
            LineStyle::Warning,
        ),
        line(
            "Checkpoints belong to the folder: edits other sessions made here since then are undone too. Files changed since Hermes last wrote them (by hand, or by a shell command) are kept; /rollback 3 --all overwrites them.",
            LineStyle::Warning,
        ),
        line("esc back", LineStyle::Dim),
    ];
    let buf = draw(&view, 80, 24);
    let text = rows_of(&buf).join("\n");
    assert!(text.contains("Also restore files to checkpoint abcdef01"));
    assert!(text.contains("oldest checkpoint Hermes still keeps"));
    assert!(text.contains("Checkpoints belong to the folder"));

    view.screen = RewindScreen::Confirm;
    view.body = vec![
        line(
            "Remove prompt #3 and everything after it (6 messages) from the conversation?",
            LineStyle::Normal,
        ),
        line(
            "Hermes will not rewind while a reply runs or prompts are queued (2 queued).",
            LineStyle::Warning,
        ),
        line("esc back", LineStyle::Dim),
    ];
    let blocked = draw(&view, 80, 24);
    let blocked_text = rows_of(&blocked).join("\n");
    assert!(blocked_text.contains("2 queued"));
    assert!(!blocked_text.contains("enter confirm"));
}

#[test]
fn checkpoint_list_layout() {
    let view = RewindView {
        screen: RewindScreen::Checkpoints,
        title: "Checkpoints · newest first".to_string(),
        rows: vec![
            ViewRow {
                mark: true,
                label: "1".to_string(),
                age: "2m ago".to_string(),
                clock: "14:02".to_string(),
                text: "before patch",
                tail: "",
            },
            ViewRow {
                mark: false,
                label: "2".to_string(),
                age: "5m ago".to_string(),
                clock: "13:58".to_string(),
                text: "before write_file",
                tail: "",
            },
            ViewRow {
                mark: false,
                label: "3".to_string(),
                age: "9m ago".to_string(),
                clock: "13:51".to_string(),
                text: "before write_file",
                tail: "",
            },
        ],
        selected: 0,
        first_visible: 0,
        body: Vec::new(),
        diff: None,
        diff_scroll: 0,
        footer: "↑↓ choose · enter diff · r restore · esc close".to_string(),
    };
    let buf = draw(&view, 80, 24);
    let rows = rows_of(&buf);
    assert_eq!(rows[0], "Checkpoints · newest first");
    assert!(rows[1].contains('1') && rows[1].contains("14:02") && rows[1].contains("before patch"));
    assert!(rows[2].contains("13:58") && rows[2].contains("before write_file"));
    assert!(rows[3].contains("13:51"));
    assert_eq!(rows[23], "↑↓ choose · enter diff · r restore · esc close");
}

#[test]
fn diff_view_renders_with_p2_01_and_scrolls() {
    let title = "Changes since the oldest kept checkpoint".to_string();
    let doc = DiffDoc::Text {
        title: title.clone(),
        subtitle: Some(
            "Includes every change in this folder since then: the agent's, yours and other sessions'."
                .to_string(),
        ),
        stat: " notes.txt | 2 +-\n 1 file changed, 1 insertion(+), 1 deletion(-)".to_string(),
        diff: "--- a/notes.txt\n+++ b/notes.txt\n@@ -1 +1 @@\n-alpha\n+beta\n".to_string(),
        stat_only: false,
        cut_note: Some(
            "Hermes cut this diff to fit one message: showing 300 of 900 lines.".to_string(),
        ),
    };
    let view = RewindView {
        screen: RewindScreen::Diff,
        title,
        rows: Vec::new(),
        selected: 0,
        first_visible: 0,
        body: vec![line("Comparing files…", LineStyle::Dim)],
        diff: Some(&doc),
        diff_scroll: 0,
        footer: "↑↓ scroll · pgup/pgdn page · home/end · esc back".to_string(),
    };
    // The 88-character subtitle fits one row at 100 columns.
    let buf = draw(&view, 100, 24);
    let text = rows_of(&buf).join("\n");
    assert!(text.contains(
        "Includes every change in this folder since then: the agent's, yours and other sessions'."
    ));
    assert!(text.contains("showing 300 of 900 lines"));
    assert!(text.contains("- alpha"));
    assert!(text.contains("+ beta"));

    let loading_state = RewindState::default();
    let mut loading = loading_state.view(0);
    loading.screen = RewindScreen::Loading;
    loading.body = vec![line("Comparing files…", LineStyle::Dim)];
    let loading_buf = draw(&loading, 80, 24);
    assert!(
        rows_of(&loading_buf)
            .join("\n")
            .contains("Comparing files…")
    );
}

#[test]
fn narrow_and_tiny_terminals() {
    let wide = draw(&turns_view(), 49, 24);
    let mid = rows_of(&wide).join("\n");
    assert!(
        !mid.contains("2m ago"),
        "below 50 columns the age column is dropped"
    );
    assert!(mid.contains("#3"));
    assert!(mid.contains("change alpha to beta"));

    let narrow = draw(&turns_view(), 29, 24);
    let slim = rows_of(&narrow).join("\n");
    assert!(slim.contains("#3"));
    assert!(!slim.contains("14:02"));
    assert!(!slim.contains("2m ago"));

    let tiny = draw(&turns_view(), 80, 2);
    assert!(
        rows_of(&tiny).iter().all(|row| row.is_empty()),
        "under 3 rows the overlay draws nothing"
    );
}

#[test]
fn hostile_text_never_reaches_the_terminal() {
    let prompt = "a\u{1b}]0;pwned\u{7}b";
    let message = "clear\u{1b}[2Jnow";
    let diff_line = "left\u{202e}right";
    let rendered = "\u{1b}[31msecret from rendered\u{1b}[0m";
    let doc = DiffDoc::Text {
        title: "Checkpoint abcd1234 compared with the files now".to_string(),
        subtitle: None,
        stat: message.to_string(),
        diff: diff_line.to_string(),
        stat_only: false,
        cut_note: None,
    };
    let view = RewindView {
        screen: RewindScreen::Diff,
        title: prompt.to_string(),
        rows: vec![ViewRow {
            mark: true,
            label: "#1".to_string(),
            age: String::new(),
            clock: String::new(),
            text: prompt,
            tail: "",
        }],
        selected: 0,
        first_visible: 0,
        body: vec![line(message, LineStyle::Normal)],
        diff: Some(&doc),
        diff_scroll: 0,
        footer: "esc back".to_string(),
    };
    let buf = draw(&view, 80, 24);
    let text = rows_of(&buf).join("\n");
    assert!(text.contains("␛]0;pwned␇"), "{text}");
    assert!(text.contains("␛[2J"), "{text}");
    assert!(text.contains("‹U+202E›"), "{text}");
    assert!(!text.contains(rendered));
    assert!(!text.contains("secret from rendered"));
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            let symbol = buf[(x, y)].symbol();
            assert!(!symbol.contains('\u{1b}'));
            assert!(!symbol.contains('\u{7}'));
            assert!(!symbol.contains('\u{202e}'));
        }
    }
}

#[test]
fn closing_overlay_leaves_nothing_in_scrollback() {
    let mut view = turns_view();
    view.title = "REWIND OVERLAY MARKER".to_string();
    let area = Rect::new(0, 0, 80, 24);
    let mut buf = Buffer::empty(area);
    draw_rewind(&view, area, &mut buf, &theme());

    let sink = ByteSink::default();
    let mut term = InlineTerminal::new(
        sink.clone(),
        (80, 24),
        2,
        probe(false, false, Some((0, 23))),
        RestoreLink::detached(),
    )
    .expect("terminal");
    let mut alac = Alac::new(80, 24);
    term.open_overlay().expect("open overlay");
    let opened = alac.absorb(&sink);
    term.draw_overlay(|overlay_area, overlay_buf| {
        draw_rewind(&view, overlay_area, overlay_buf, &theme());
    })
    .expect("draw overlay");
    let drawn = alac.absorb(&sink);
    term.close_overlay().expect("close overlay");
    let closed = alac.absorb(&sink);
    term.commit_lines(vec![Line::from("kept scrollback cell")])
        .expect("commit");
    let committed = alac.absorb(&sink);
    let bytes = [&opened[..], &drawn[..], &closed[..], &committed[..]].concat();
    let screen = alac.history_and_screen().join("\n");
    assert!(screen.contains("kept scrollback cell"));
    assert!(!screen.contains("REWIND OVERLAY MARKER"));
    // The overlay opens and leaves the alternate screen; drawing it switches no mode.
    assert!(closed.windows(8).any(|window| window == b"\x1b[?1049l"));
    assert!(!drawn.windows(8).any(|window| window == b"\x1b[?1049h"));
    assert!(!drawn.windows(8).any(|window| window == b"\x1b[?2004h"));
    assert!(!bytes.windows(2).any(|window| window == b"\x1b]"));
}

fn press(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, mods)
}

fn plain(code: KeyCode) -> KeyEvent {
    press(code, KeyModifiers::empty())
}

#[test]
fn keys_map_to_inputs() {
    let up = key_to_rewind(&plain(KeyCode::Up), RewindScreen::Turns);
    assert_eq!(up, Some(RewindKey::Up));
    assert_eq!(
        key_to_rewind(&plain(KeyCode::Char('k')), RewindScreen::Turns),
        Some(RewindKey::Up)
    );
    assert_eq!(
        key_to_rewind(&plain(KeyCode::Char('j')), RewindScreen::Checkpoints),
        Some(RewindKey::Down)
    );
    assert_eq!(
        key_to_rewind(&plain(KeyCode::Char('y')), RewindScreen::Turns),
        None
    );
    assert_eq!(
        key_to_rewind(&plain(KeyCode::Tab), RewindScreen::Actions),
        None
    );
    assert_eq!(
        key_to_rewind(
            &press(KeyCode::Char('c'), KeyModifiers::CONTROL),
            RewindScreen::Diff
        ),
        Some(RewindKey::Close)
    );
    assert_eq!(
        key_to_rewind(&plain(KeyCode::Char('c')), RewindScreen::Actions),
        Some(RewindKey::C)
    );
    assert_eq!(
        key_to_rewind(&plain(KeyCode::Char('f')), RewindScreen::Actions),
        Some(RewindKey::F)
    );
    assert_eq!(
        key_to_rewind(&plain(KeyCode::Char('d')), RewindScreen::Checkpoints),
        Some(RewindKey::D)
    );
    assert_eq!(
        key_to_rewind(&plain(KeyCode::Char('r')), RewindScreen::Checkpoints),
        Some(RewindKey::R)
    );
    assert_eq!(
        key_to_rewind(&plain(KeyCode::Enter), RewindScreen::Confirm),
        Some(RewindKey::Enter)
    );
    assert_eq!(
        key_to_rewind(&plain(KeyCode::Char('n')), RewindScreen::CheckpointConfirm),
        Some(RewindKey::Esc)
    );
    assert_eq!(
        key_to_rewind(&plain(KeyCode::Esc), RewindScreen::Loading),
        Some(RewindKey::Esc)
    );
    assert_eq!(
        key_to_rewind(&plain(KeyCode::Char(' ')), RewindScreen::Diff),
        Some(RewindKey::PageDown)
    );
}

#[test]
fn fork_key_is_not_f() {
    assert_eq!(
        key_to_rewind(&plain(KeyCode::Char('b')), RewindScreen::Actions),
        Some(RewindKey::Branch)
    );
    assert_eq!(
        key_to_rewind(&plain(KeyCode::Char('f')), RewindScreen::Actions),
        Some(RewindKey::F)
    );
}

/// source: synthetic, a one-word edit, an unchanged row and an added row with no pair
fn edit_doc() -> DiffDoc {
    DiffDoc::Text {
        title: "Checkpoint abcd1234 compared with the files now".to_string(),
        subtitle: None,
        stat: " calc.rs | 3 ++-".to_string(),
        diff: "--- a/calc.rs\n+++ b/calc.rs\n@@ -1,3 +1,4 @@\n let count = 3;\n-let total = count + 1;\n+let total = count + 2;\n total\n+let extra = 4;\n"
            .to_string(),
        stat_only: false,
        cut_note: None,
    }
}

fn diff_screen(doc: &DiffDoc) -> RewindView<'_> {
    RewindView {
        screen: RewindScreen::Diff,
        title: "Checkpoint abcd1234 compared with the files now".to_string(),
        rows: Vec::new(),
        selected: 0,
        first_visible: 0,
        body: Vec::new(),
        diff: Some(doc),
        diff_scroll: 0,
        footer: "esc back".to_string(),
    }
}

/// The screen row whose text holds `needle`.
fn row_holding(buf: &Buffer, needle: &str) -> u16 {
    (0..buf.area.height)
        .find(|y| row_text(buf, *y).contains(needle))
        .unwrap_or_else(|| panic!("no row holds {needle:?}: {:?}", rows_of(buf)))
}

/// The one background every cell of row `y` has.
fn row_background(buf: &Buffer, y: u16) -> ratatui::style::Color {
    let background = buf[(0, y)].bg;
    for x in 0..buf.area.width {
        assert_eq!(buf[(x, y)].bg, background, "column {x} of row {y}");
    }
    background
}

/// The column of the changed word `2` in the added row.
fn changed_word(buf: &Buffer, y: u16) -> u16 {
    let text = row_text(buf, y);
    u16::try_from(text.find("2;").expect("the changed word")).unwrap()
}

/// The diff screen draws its rows in the selected theme's colours, and tints added and
/// removed rows across the whole width, as the review does.
#[test]
fn the_diff_screen_follows_the_selected_theme_and_tints_whole_rows() {
    use ratatui::style::{Color, Modifier};
    use talaria_app::theme_file::ColorValue;
    use talaria_tui::theme::ColorDepth;

    let doc = edit_doc();
    let view = diff_screen(&doc);
    let area = Rect::new(0, 0, 80, 24);
    let set = [
        ("diff.added.line", ColorValue::Rgb(20, 70, 20)),
        ("diff.removed.line", ColorValue::Rgb(70, 20, 20)),
    ];
    for (authored, depth) in [
        (&[][..], ColorDepth::TrueColor),
        (&set[..], ColorDepth::TrueColor),
        (&set[..], ColorDepth::Ansi256),
    ] {
        let resolved = crate::review_render::themed(authored, depth);
        let added = resolved.elements["diff.added.line"].bg.expect("a tint");
        let removed = resolved.elements["diff.removed.line"].bg.expect("a tint");
        match (authored.is_empty(), depth) {
            (true, _) => assert!(matches!((added, removed), (Color::Rgb(..), Color::Rgb(..)))),
            (false, ColorDepth::TrueColor) => {
                assert_eq!(
                    (added, removed),
                    (Color::Rgb(20, 70, 20), Color::Rgb(70, 20, 20))
                );
            }
            // The nearest palette colours to the ones the file set.
            (false, _) => assert_eq!((added, removed), (Color::Indexed(22), Color::Indexed(52))),
        }
        let mut buf = Buffer::empty(area);
        resolved.draw_rewind(&view, true, area, &mut buf);
        let surface = buf[(0, 0)].bg;
        assert!(added != surface && removed != surface, "{depth:?}");

        let removed_row = row_holding(&buf, "- let total = count + 1;");
        let added_row = row_holding(&buf, "+ let total = count + 2;");
        let lone_row = row_holding(&buf, "+ let extra = 4;");
        assert_eq!(row_background(&buf, removed_row), removed, "{depth:?}");
        assert_eq!(row_background(&buf, added_row), added, "{depth:?}");
        assert_eq!(row_background(&buf, lone_row), added, "{depth:?}");
        let tinted = [removed_row, added_row, lone_row];
        for y in (0..area.height).filter(|y| !tinted.contains(y)) {
            assert_eq!(row_background(&buf, y), surface, "{depth:?} row {y}");
        }

        // Row colours come from the theme, not from the fixed green and red.
        let sign = u16::try_from(row_text(&buf, added_row).find('+').unwrap()).unwrap();
        assert_eq!(
            buf[(sign, added_row)].fg,
            resolved.elements["diff.added"].fg.unwrap()
        );
        assert_ne!(buf[(sign, added_row)].fg, Color::Green);
        let sign = u16::try_from(row_text(&buf, removed_row).find('-').unwrap()).unwrap();
        assert_eq!(
            buf[(sign, removed_row)].fg,
            resolved.elements["diff.removed"].fg.unwrap()
        );
        let word = changed_word(&buf, added_row);
        assert!(buf[(word, added_row)].modifier.contains(Modifier::BOLD));
        assert_eq!(
            buf[(word, added_row)].fg,
            resolved.elements["diff.added.word"].fg.unwrap()
        );
        assert!(!buf[(word - 2, added_row)].modifier.contains(Modifier::BOLD));
        // A row with no pair is never marked.
        let text = row_text(&buf, lone_row);
        for x in 0..u16::try_from(text.len()).unwrap() {
            assert!(
                !buf[(x, lone_row)].modifier.contains(Modifier::BOLD),
                "column {x}"
            );
        }
    }
}

/// At 16 colours, with colour off and without a theme file no row has a background, whatever
/// the file says. The signs and the bold changed word remain.
#[test]
fn no_row_has_a_background_at_sixteen_colours_or_with_colour_off() {
    use ratatui::style::{Color, Modifier};
    use talaria_app::theme_file::ColorValue;
    use talaria_tui::theme::ColorDepth;

    let doc = edit_doc();
    let view = diff_screen(&doc);
    let area = Rect::new(0, 0, 80, 24);
    let authored = [
        ("diff.added.line", ColorValue::Rgb(20, 70, 20)),
        ("diff.removed.line", ColorValue::Rgb(70, 20, 20)),
    ];
    let check = |buf: &Buffer, what: &str| {
        let removed_row = row_holding(buf, "- let total = count + 1;");
        let added_row = row_holding(buf, "+ let total = count + 2;");
        let lone_row = row_holding(buf, "+ let extra = 4;");
        assert!(removed_row < added_row, "{what}");
        for y in removed_row - 1..=lone_row {
            assert_eq!(row_background(buf, y), Color::Reset, "{what}: diff row {y}");
        }
        let word = changed_word(buf, added_row);
        assert!(
            buf[(word, added_row)].modifier.contains(Modifier::BOLD),
            "{what}"
        );
        assert!(
            !buf[(word - 2, added_row)].modifier.contains(Modifier::BOLD),
            "{what}"
        );
    };

    for (depth, colour) in [(ColorDepth::Ansi16, true), (ColorDepth::None, false)] {
        let resolved = crate::review_render::themed(&authored, depth);
        let theme = resolved.rewind_theme(colour);
        assert_eq!(theme.tints, DiffTints::default(), "{depth:?}");
        let mut buf = Buffer::empty(area);
        draw_rewind(&view, area, &mut buf, &theme);
        check(&buf, &format!("{depth:?}"));

        // Drawn as the application draws it, the overlay's own fill is the only background.
        let mut buf = Buffer::empty(area);
        resolved.draw_rewind(&view, colour, area, &mut buf);
        let fill = buf[(0, 0)].bg;
        assert!(buf.content.iter().all(|cell| cell.bg == fill), "{depth:?}");
        if depth == ColorDepth::None {
            assert!(buf.content.iter().all(|cell| cell.fg == Color::Reset));
        }
    }

    // The 256-colour palette has no faint shade, so there a row is tinted only when the file
    // says so.
    let resolved = crate::review_render::themed(&[], ColorDepth::Ansi256);
    assert_eq!(resolved.rewind_theme(true).tints, DiffTints::default());
    let mut buf = Buffer::empty(area);
    draw_rewind(&view, area, &mut buf, &resolved.rewind_theme(true));
    check(&buf, "256 colours");

    // Without a theme file the overlay keeps the terminal's background.
    let mut buf = Buffer::empty(area);
    draw_rewind(&view, area, &mut buf, &theme());
    check(&buf, "no theme");
    let added_row = row_holding(&buf, "+ let total = count + 2;");
    let sign = u16::try_from(row_text(&buf, added_row).find('+').unwrap()).unwrap();
    assert_eq!(buf[(sign, added_row)].fg, Color::Green);
}

/// With no theme file selected, the review and the rewind overlay draw a tinted row in the
/// same colours: the ones the tint was measured against, so the text reads at 4.5:1 in both.
#[test]
fn review_and_rewind_draw_tinted_rows_in_the_same_measured_colours() {
    use ratatui::style::Color;
    use talaria_tui::theme::ColorDepth;
    use talaria_tui::theme::color::{contrast_ratio, rgb_of};

    let resolved = crate::review_render::automatic(ColorDepth::TrueColor);
    let tints = resolved.theme.views.diff_tints();
    assert!(matches!(tints.added, Some(Color::Rgb(..))), "{tints:?}");
    assert!(matches!(tints.removed, Some(Color::Rgb(..))), "{tints:?}");

    let state = crate::review_render::review_with_an_edit();
    let mut review = Buffer::empty(Rect::new(0, 0, 120, 40));
    resolved.draw_review(&state.view(), review.area, &mut review);
    let doc = edit_doc();
    let mut rewind = Buffer::empty(Rect::new(0, 0, 80, 24));
    resolved.draw_rewind(&diff_screen(&doc), true, rewind.area, &mut rewind);

    for (needle, sign, word, tint, row_token, word_token) in [
        (
            "+ let total = count + 2;",
            '+',
            "2;",
            tints.added,
            "diff.added",
            "diff.added.word",
        ),
        (
            "- let total = count + 1;",
            '-',
            "1;",
            tints.removed,
            "diff.removed",
            "diff.removed.word",
        ),
    ] {
        let tint = tint.expect("a tint");
        // The colours of the sign, the changed word and the line number of this row.
        let colours = |buf: &Buffer| {
            let y = row_holding(buf, needle);
            let text = row_text(buf, y);
            let column = |at: usize| u16::try_from(at).unwrap();
            let sign = column(text.find(sign).unwrap());
            let word = column(text.find(word).unwrap());
            let number = column(text.find(|c: char| c.is_ascii_digit()).unwrap());
            assert!(number < sign, "{text}");
            [sign, word, number].map(|x| (buf[(x, y)].fg, buf[(x, y)].bg))
        };
        let drawn = colours(&review);
        assert_eq!(drawn, colours(&rewind), "{needle}");
        let expected = [row_token, word_token, "diff.line_number"]
            .map(|token| (resolved.elements[token].fg.unwrap(), tint));
        assert_eq!(drawn, expected, "{needle}");
        for (ink, tint) in drawn {
            assert!(matches!(ink, Color::Rgb(..)), "{needle}: {ink:?}");
            let ratio = contrast_ratio(rgb_of(ink).unwrap(), rgb_of(tint).unwrap());
            assert!(
                ratio >= 4.5,
                "{needle}: {ink:?} on {tint:?} is {ratio:.2}:1"
            );
        }
    }
}

fn bold_text(line: &Line<'_>) -> String {
    line.spans
        .iter()
        .filter(|span| {
            span.style
                .add_modifier
                .contains(ratatui::style::Modifier::BOLD)
        })
        .map(|span| span.content.as_ref())
        .collect()
}

/// Words are compared only for the diff rows that reach the screen. Rows outside the window
/// are laid out the same, without marks.
#[test]
fn changed_words_are_compared_only_for_the_rows_on_show() {
    use talaria_core::diff::parse_diff;
    use talaria_tui::diff_view::{DiffRenderOptions, diff_lines, diff_lines_tinted};

    // A run of three replaced rows, then two single replaced rows: one screen row each.
    let model = parse_diff(
        "@@ -1,5 +1,5 @@\n-let a = 1;\n-let b = 2;\n-let c = 3;\n+let a = 10;\n+let b = 20;\n+let c = 30;\n-let d = 4;\n+let d = 40;\n-let e = 5;\n+let e = 50;\n",
    );
    let options = |width| DiffRenderOptions {
        width,
        indent: 1,
        max_rows: None,
        theme: ToolTheme::default(),
        color: true,
    };
    let all = diff_lines(&model, &options(100)).0;
    assert_eq!(
        all.iter().map(bold_text).collect::<Vec<_>>(),
        ["1", "2", "3", "10", "20", "30", "4", "40", "5", "50"]
    );
    // The window starts inside the run: its added rows are marked though their removed rows
    // are above the screen.
    let windowed = diff_lines_tinted(&model, &options(100), DiffTints::default(), 4..8).0;
    assert_eq!(
        windowed.iter().map(bold_text).collect::<Vec<_>>(),
        ["", "", "", "", "20", "30", "4", "40", "", ""]
    );
    assert_eq!(windowed[4..8], all[4..8]);
    for (windowed, all) in windowed.iter().zip(&all) {
        assert_eq!(windowed.to_string(), all.to_string());
    }
    // Nothing on show, nothing compared.
    for visible in [0..0, 10..40, 3..3] {
        let none = diff_lines_tinted(&model, &options(100), DiffTints::default(), visible).0;
        assert!(none.iter().all(|line| bold_text(line).is_empty()));
    }

    // Each of these two rows wraps onto three screen rows.
    let model = parse_diff(
        "@@ -1 +1 @@\n-first second third fourth fifth old_word seventh eighth\n+first second third fourth fifth new_word seventh eighth\n",
    );
    let all = diff_lines(&model, &options(30)).0;
    assert_eq!(all.len(), 6, "{all:?}");
    assert_eq!(
        all.iter().map(bold_text).collect::<Vec<_>>(),
        ["", "old_word", "", "", "new_word", ""]
    );
    // A row that starts above the window and reaches into it is marked.
    let reaching = diff_lines_tinted(&model, &options(30), DiffTints::default(), 1..5).0;
    assert_eq!(reaching, all);
    let reaching = diff_lines_tinted(&model, &options(30), DiffTints::default(), 2..4).0;
    assert_eq!(reaching, all);
    // A row that ends above the window is not.
    let below = diff_lines_tinted(&model, &options(30), DiffTints::default(), 3..6).0;
    assert_eq!(
        below.iter().map(bold_text).collect::<Vec<_>>(),
        ["", "", "", "", "new_word", ""]
    );
}

/// A long diff on the rewind screen: every replaced row is on show at some scroll position.
fn long_doc() -> DiffDoc {
    let mut diff = String::from("--- a/calc.rs\n+++ b/calc.rs\n@@ -1,30 +1,30 @@\n");
    for n in 0..10 {
        diff.push_str(&format!(" let kept_{n} = {n};\n"));
        diff.push_str(&format!(
            "-let first_{n} = old_{n};\n-let second_{n} = old_{n};\n"
        ));
        diff.push_str(&format!(
            "+let first_{n} = new_{n};\n+let second_{n} = new_{n};\n"
        ));
    }
    DiffDoc::Text {
        title: "Checkpoint abcd1234 compared with the files now".to_string(),
        subtitle: Some("Two lines above the diff".to_string()),
        stat: " calc.rs | 40 ++++----\n 1 file changed".to_string(),
        diff,
        stat_only: false,
        cut_note: Some("The diff was cut.".to_string()),
    }
}

/// At every scroll position the rewind screen shows exactly the rows a window tall enough
/// for the whole diff shows there, marks and tints included.
#[test]
fn the_rewind_screen_marks_the_rows_on_show_wherever_it_is_scrolled() {
    let doc = long_doc();
    let resolved = crate::review_render::automatic(talaria_tui::theme::ColorDepth::TrueColor);
    let theme = resolved.rewind_theme(true);
    let screen = |scroll: usize, height: u16| {
        let mut view = diff_screen(&doc);
        view.diff_scroll = scroll;
        let mut buf = Buffer::empty(Rect::new(0, 0, 60, height));
        draw_rewind(&view, buf.area, &mut buf, &theme);
        buf
    };
    let whole = screen(0, 80);
    let body = (1..79)
        .rev()
        .find(|y| !row_text(&whole, *y).trim().is_empty())
        .unwrap();
    assert_eq!(row_text(&whole, body).trim(), "The diff was cut.");
    let body = usize::from(body);
    assert!(body > 50, "{body}");
    let marked = |buf: &Buffer| {
        buf.content
            .iter()
            .filter(|cell| cell.modifier.contains(ratatui::style::Modifier::BOLD))
            .count()
    };
    assert!(marked(&whole) > 100);

    let height = 9u16;
    let shown = usize::from(height) - 2;
    let last = body - shown;
    for scroll in (0..=last).chain([last + 1, 1000, usize::MAX]) {
        let buf = screen(scroll, height);
        let top = scroll.min(last);
        for y in 1..=shown {
            for x in 0..60u16 {
                let (here, there) = (
                    &buf[(x, u16::try_from(y).unwrap())],
                    &whole[(x, u16::try_from(top + y).unwrap())],
                );
                assert_eq!(here, there, "scroll {scroll}, row {y}, column {x}");
            }
        }
    }
}

/// A diff built to be slow to compare does not hold up the rewind screen: 512 replaced rows
/// of 512 marks with none in common. Keep the normal three-draw budget. Coverage
/// instruments the per-character layout work on every row, even off screen.
#[test]
fn a_diff_built_to_be_slow_to_compare_does_not_hold_up_the_rewind_screen() {
    let mut diff = String::from("--- a/data.txt\n+++ b/data.txt\n@@ -1,512 +1,512 @@\n");
    for _ in 0..512 {
        diff.push_str(&format!("-{}\n+{}\n", "!".repeat(512), "?".repeat(512)));
    }
    let doc = DiffDoc::Text {
        title: "Checkpoint abcd1234 compared with the files now".to_string(),
        subtitle: None,
        stat: String::new(),
        diff,
        stat_only: false,
        cut_note: None,
    };
    let mut view = diff_screen(&doc);
    // The work this thread does, not the time a busy machine takes to let it run.
    let cpu_time = || {
        let used = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
        std::time::Duration::try_from(used).expect("CPU time")
    };
    let started = cpu_time();
    for scroll in [0, 3000, usize::MAX] {
        view.diff_scroll = scroll;
        let buf = draw(&view, 80, 24);
        assert!(
            rows_of(&buf)
                .iter()
                .any(|row| row.contains("!!!!") || row.contains("????"))
        );
    }
    let took = cpu_time() - started;
    println!("three draws: {took:?}");
    let seconds = if std::env::var_os("LLVM_PROFILE_FILE").is_some() {
        6
    } else {
        3
    };
    assert!(took < std::time::Duration::from_secs(seconds), "{took:?}");
}
