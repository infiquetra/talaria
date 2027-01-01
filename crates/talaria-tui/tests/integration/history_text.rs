//! Pure history text: what `sanitize` replaces, how many rows `wrap_lines` gives, and which cells
//! the commit ledger hands out.
//!
//! Hostile inputs live here, never under `src/`: the source tree may not contain an escape byte
//! outside the terminal module.

use crate::support;

use std::borrow::Cow;

use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use talaria_core::session::Cell;
use talaria_tui::history::{CommitLedger, sanitize, wrap_lines};
use talaria_tui::live::{LiveSection, PlainTextSection};
use unicode_segmentation::UnicodeSegmentation;

#[test]
fn sanitize_replaces_controls_with_visible_stand_ins() {
    let cases: Vec<(&str, &str)> = vec![
        // The screen-clearing sequence and its relatives.
        ("\u{1b}[2J", "\u{241b}[2J"),
        ("\u{1b}[H", "\u{241b}[H"),
        ("\u{7}", "\u{2407}"),
        ("\r", "\u{240d}"),
        ("\n", "\u{240a}"),
        ("a\nb", "a\u{240a}b"),
        ("\u{0}", "\u{2400}"),
        ("\u{8}", "\u{2408}"),
        ("\u{1f}", "\u{241f}"),
        // Tab is four spaces, not a Control Picture.
        ("\t", "    "),
        ("a\tb", "a    b"),
        // Delete.
        ("\u{7f}", "\u{2421}"),
        // The C1 controls, at both ends of the range and the single-byte CSI.
        ("\u{80}", "\u{2039}U+0080\u{203a}"),
        ("\u{9b}", "\u{2039}U+009B\u{203a}"),
        ("\u{9f}", "\u{2039}U+009F\u{203a}"),
        // Direction marks and separators.
        ("\u{61c}", "\u{2039}U+061C\u{203a}"),
        ("\u{200e}", "\u{2039}U+200E\u{203a}"),
        ("\u{200f}", "\u{2039}U+200F\u{203a}"),
        ("\u{202a}", "\u{2039}U+202A\u{203a}"),
        ("\u{202b}", "\u{2039}U+202B\u{203a}"),
        ("\u{202c}", "\u{2039}U+202C\u{203a}"),
        ("\u{202d}", "\u{2039}U+202D\u{203a}"),
        ("\u{202e}", "\u{2039}U+202E\u{203a}"),
        ("\u{2066}", "\u{2039}U+2066\u{203a}"),
        ("\u{2067}", "\u{2039}U+2067\u{203a}"),
        ("\u{2068}", "\u{2039}U+2068\u{203a}"),
        ("\u{2069}", "\u{2039}U+2069\u{203a}"),
        ("\u{2028}", "\u{2039}U+2028\u{203a}"),
        ("\u{2029}", "\u{2039}U+2029\u{203a}"),
        // The tag block: five hex digits, upper case.
        ("\u{e0000}", "\u{2039}U+E0000\u{203a}"),
        ("\u{e0020}", "\u{2039}U+E0020\u{203a}"),
        ("\u{e007f}", "\u{2039}U+E007F\u{203a}"),
        // Hermes's 24-bit colour sequence is shown, not obeyed.
        (
            "\u{1b}[38;2;255;255;255;48;2;120;20;20m",
            "\u{241b}[38;2;255;255;255;48;2;120;20;20m",
        ),
        // A hostile line as a whole.
        (
            "HOSTILE \u{1b}[2J\u{1b}[H\u{7}\u{202e} END",
            "HOSTILE \u{241b}[2J\u{241b}[H\u{2407}\u{2039}U+202E\u{203a} END",
        ),
        // Blank-width spaces and format characters are visible stand-ins.
        ("\u{a0}", "\u{2039}U+00A0\u{203a}"),
        ("\u{200b}", "\u{2039}U+200B\u{203a}"),
        ("\u{200d}", "\u{2039}U+200D\u{203a}"),
        ("\u{202f}", "\u{2039}U+202F\u{203a}"),
        ("\u{206a}", "\u{2039}U+206A\u{203a}"),
        // Characters next to the replaced ranges are left alone.
        ("\u{ff}", "\u{ff}"),
        ("\u{2027}", "\u{2027}"),
        ("\u{2065}", "\u{2065}"),
        ("\u{fe0e}", "\u{fe0e}"),
        ("\u{fe0f}", "\u{fe0f}"),
        ("\u{dffff}", "\u{dffff}"),
        ("\u{e0080}", "\u{e0080}"),
        ("\u{ffff}", "\u{ffff}"),
        ("\u{10ffff}", "\u{10ffff}"),
        // Several replacements in a row.
        ("\u{1b}\u{1b}", "\u{241b}\u{241b}"),
        (
            "\u{9b}\u{9b}",
            "\u{2039}U+009B\u{203a}\u{2039}U+009B\u{203a}",
        ),
    ];
    for (input, expected) in cases {
        let got = sanitize(input);
        assert_eq!(got, expected, "input {input:?}");
        assert!(
            matches!(got, Cow::Owned(_)) || input == expected,
            "changed text must come back owned: {input:?}"
        );
    }

    // Clean text is borrowed, not copied.
    for clean in [
        "",
        "plain ascii",
        "caf\u{e9} \u{754c} \u{1f642}",
        "e\u{301}",
        "\u{2764}\u{fe0f}",
        "\u{fe0e}",
        "\u{2027}",
    ] {
        assert!(
            matches!(sanitize(clean), Cow::Borrowed(text) if text == clean),
            "clean text must be borrowed: {clean:?}"
        );
    }

    let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
    let joined = sanitize(family);
    assert!(matches!(joined, Cow::Owned(_)));
    assert!(!joined.contains('\u{200d}'));
    assert!(joined.contains("\u{2039}U+200D\u{203a}"));
}

/// The row text and the style of every character, for rows made of any number of spans.
fn styled_chars(row: &Line<'_>) -> Vec<(char, Style)> {
    row.spans
        .iter()
        .flat_map(|span| span.content.chars().map(|c| (c, span.style)))
        .collect()
}

fn row_text(row: &Line<'_>) -> String {
    row.spans.iter().map(|span| span.content.as_ref()).collect()
}

fn row_width(row: &Line<'_>) -> usize {
    row_text(row)
        .graphemes(true)
        .map(|grapheme| usize::from(grapheme.cell_width()))
        .sum()
}

/// Wrap one line of `text` at `width` and check what holds for every wrap: no row is wider than
/// the width, and the rows together hold exactly the original graphemes in order, none split.
fn wrap_text(text: &str, width: u16) -> Vec<String> {
    let rows = wrap_lines(vec![Line::from(text.to_string())], width);
    let limit = usize::from(width.max(1));
    for row in &rows {
        assert!(
            row_width(row) <= limit,
            "row {:?} is wider than {limit} for input {text:?}",
            row_text(row)
        );
    }
    let before: Vec<&str> = text.graphemes(true).collect();
    let texts: Vec<String> = rows.iter().map(row_text).collect();
    let after: Vec<&str> = texts.iter().flat_map(|row| row.graphemes(true)).collect();
    assert_eq!(
        after, before,
        "rows must hold the original graphemes whole and in order: {texts:?}"
    );
    texts
}

#[test]
fn wrap_lines_counts_rows_exactly() {
    let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
    let heart = "\u{2764}\u{fe0f}";
    let combining = "e\u{301}";
    let cases: Vec<(&str, String, u16, usize)> = vec![
        ("empty line is one row", String::new(), 10, 1),
        ("ten letters", "abcdefghij".to_string(), 10, 1),
        ("eleven letters", "abcdefghijk".to_string(), 10, 2),
        (
            "nine letters and a wide character",
            "abcdefghi\u{754c}".to_string(),
            10,
            2,
        ),
        ("five wide characters", "\u{754c}".repeat(5), 10, 1),
        ("six smiling faces", "\u{1f642}".repeat(6), 10, 2),
        ("five family emoji", family.repeat(5), 10, 1),
        ("six family emoji", family.repeat(6), 10, 2),
        ("six red hearts with selector", heart.repeat(6), 10, 2),
        (
            "ten letters with combining marks",
            combining.repeat(10),
            10,
            1,
        ),
        (
            "eleven letters with combining marks",
            combining.repeat(11),
            10,
            2,
        ),
        ("width zero counts as one", "abc".to_string(), 0, 3),
        ("width one", "abc".to_string(), 1, 3),
        ("exactly two rows", "a".repeat(20), 10, 2),
        ("one more than two rows", "a".repeat(21), 10, 3),
    ];
    for (name, text, width, expected) in cases {
        let rows = wrap_text(&text, width);
        assert_eq!(rows.len(), expected, "{name}: rows {rows:?}");
    }

    // The wide character that does not fit moves down whole.
    assert_eq!(
        wrap_text("abcdefghi\u{754c}", 10),
        vec!["abcdefghi".to_string(), "\u{754c}".to_string()]
    );
    // Eleven letters break after the tenth.
    assert_eq!(
        wrap_text("abcdefghijk", 10),
        vec!["abcdefghij".to_string(), "k".to_string()]
    );
    // A family emoji never splits, so the sixth starts the second row.
    assert_eq!(
        wrap_text(&family.repeat(6), 10),
        vec![family.repeat(5), family.to_string()]
    );
    assert_eq!(
        wrap_text(&heart.repeat(6), 10),
        vec![heart.repeat(5), heart.to_string()]
    );
    assert_eq!(wrap_text("abc", 0), vec!["a", "b", "c"]);

    // A zero-width character stays on the current row and takes no column.
    assert_eq!(wrap_text("a\u{200b}b", 2), vec!["a\u{200b}b".to_string()]);

    // Each source line is wrapped on its own: an empty line stays one empty row.
    let rows = wrap_lines(
        vec![
            Line::from("ab"),
            Line::from(""),
            Line::from("abcdefghijk"),
            Line::from("cd"),
        ],
        10,
    );
    let texts: Vec<String> = rows.iter().map(row_text).collect();
    assert_eq!(texts, vec!["ab", "", "abcdefghij", "k", "cd"]);
    assert!(wrap_lines(Vec::new(), 10).is_empty());
}

#[test]
fn wrap_lines_keeps_span_styles() {
    let bold = Style::default().add_modifier(Modifier::BOLD);
    let red = Style::default().fg(Color::Red);
    let plain = Style::default();
    let line = Line::from(vec![
        Span::styled("abcdef", bold),
        Span::styled("ghijkl", red),
        Span::raw("mn"),
    ]);
    let rows = wrap_lines(vec![line], 5);
    let got: Vec<Vec<(char, Style)>> = rows.iter().map(styled_chars).collect();
    let expected: Vec<Vec<(char, Style)>> = vec![
        "abcde".chars().map(|c| (c, bold)).collect(),
        std::iter::once(('f', bold))
            .chain("ghij".chars().map(|c| (c, red)))
            .collect(),
        "kl".chars()
            .map(|c| (c, red))
            .chain("mn".chars().map(|c| (c, plain)))
            .collect(),
    ];
    assert_eq!(got, expected);
}

fn render_section_rows(section: &dyn LiveSection, width: u16, height: u16) -> Vec<String> {
    let area = Rect::new(0, 0, width, height);
    let mut buf = Buffer::empty(area);
    section.render(area, &mut buf);
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

#[test]
fn plain_rows_match_ratatui_at_an_offset_with_styles_and_wide_text() {
    let area = Rect::new(4, 2, 7, 3);
    let mut expected = Buffer::empty(Rect::new(1, 1, 12, 5));
    expected.set_style(
        expected.area,
        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
    );
    let mut actual = expected.clone();
    let text = " a b~! \n你e\u{301}\n\tb";
    let section = PlainTextSection::new(text);
    section.render(area, &mut actual);
    for (y, line) in (2..5).zip([" a b~! ", "你e\u{301}", "    b"]) {
        expected.set_line(4, y, &Line::from(line), 7);
    }
    assert_eq!(actual, expected);
}

#[test]
fn wrap_lines_borrows_unsplit_ascii_spans_and_plain_text_reuses_width() {
    let bold = Style::default().add_modifier(Modifier::BOLD);
    let red = Style::default().fg(Color::Red);
    let plain = Style::default();

    let printable = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~";
    let single = wrap_lines(vec![Line::from(Span::styled(printable, bold))], 95);
    assert_eq!(single.len(), 1);
    assert_eq!(single[0].spans.len(), 1);
    assert!(
        matches!(single[0].spans[0].content, Cow::Borrowed(text) if text == printable),
        "expected unsplit printable ASCII span to remain borrowed: {:?}",
        single[0].spans[0]
    );
    assert_eq!(single[0].spans[0].style, bold);

    let single_raw = wrap_lines(vec![Line::from(Span::raw("hello, world!"))], 20);
    assert_eq!(single_raw.len(), 1);
    assert_eq!(single_raw[0].spans.len(), 1);
    assert!(
        matches!(
            single_raw[0].spans[0].content,
            Cow::Borrowed("hello, world!")
        ),
        "expected raw printable ASCII span to remain borrowed: {:?}",
        single_raw[0].spans[0]
    );
    assert_eq!(single_raw[0].spans[0].style, plain);

    for width in [16, 30] {
        let multi = wrap_lines(
            vec![Line::from(vec![
                Span::raw("hi "),
                Span::styled("talaria", bold),
                Span::styled(" 12345", red),
            ])],
            width,
        );
        assert_eq!(multi.len(), 1);
        assert_eq!(multi[0].spans.len(), 3);
        let expected = [("hi ", plain), ("talaria", bold), (" 12345", red)];
        for (span, (expected_text, expected_style)) in multi[0].spans.iter().zip(expected) {
            assert!(
                matches!(span.content, Cow::Borrowed(text) if text == expected_text),
                "expected multi-span printable ASCII piece {expected_text:?} to stay borrowed at width {width}: {span:?}"
            );
            assert_eq!(span.style, expected_style);
        }
    }

    // Long printable-ASCII splitting at exact width boundaries.
    let long_rows = wrap_lines(vec![Line::from(Span::styled("abcdefghijklmnop", bold))], 5);
    let long_texts: Vec<String> = long_rows.iter().map(row_text).collect();
    assert_eq!(long_texts, vec!["abcde", "fghij", "klmno", "p"]);
    assert!(
        long_rows
            .iter()
            .flat_map(|row| row.spans.iter())
            .all(|span| span.style == bold)
    );
    assert_eq!(
        wrap_lines(vec![Line::from(Span::raw("abc"))], 0)
            .iter()
            .map(row_text)
            .collect::<Vec<_>>(),
        vec!["a", "b", "c"]
    );

    // Splitting when a preceding span leaves 0 < used < width.
    let partial_rows = wrap_lines(
        vec![Line::from(vec![
            Span::styled("ab", bold),
            Span::styled("cdefghijkl", red),
            Span::raw("mn"),
        ])],
        5,
    );
    let partial_chars: Vec<Vec<(char, Style)>> = partial_rows.iter().map(styled_chars).collect();
    assert_eq!(
        partial_chars,
        vec![
            "ab".chars()
                .map(|c| (c, bold))
                .chain("cde".chars().map(|c| (c, red)))
                .collect::<Vec<_>>(),
            "fghij".chars().map(|c| (c, red)).collect::<Vec<_>>(),
            "kl".chars()
                .map(|c| (c, red))
                .chain("mn".chars().map(|c| (c, plain)))
                .collect::<Vec<_>>(),
        ]
    );

    // Splitting when a preceding span fills used == width (both short and long trailing spans).
    let exact_short = wrap_lines(
        vec![Line::from(vec![
            Span::styled("abcde", bold),
            Span::styled("fgh", red),
        ])],
        5,
    );
    assert_eq!(
        exact_short.iter().map(styled_chars).collect::<Vec<_>>(),
        vec![
            "abcde".chars().map(|c| (c, bold)).collect::<Vec<_>>(),
            "fgh".chars().map(|c| (c, red)).collect::<Vec<_>>(),
        ]
    );
    let exact_long = wrap_lines(
        vec![Line::from(vec![
            Span::styled("abcde", bold),
            Span::styled("fghijkl", red),
        ])],
        5,
    );
    assert_eq!(
        exact_long.iter().map(styled_chars).collect::<Vec<_>>(),
        vec![
            "abcde".chars().map(|c| (c, bold)).collect::<Vec<_>>(),
            "fghij".chars().map(|c| (c, red)).collect::<Vec<_>>(),
            "kl".chars().map(|c| (c, red)).collect::<Vec<_>>(),
        ]
    );

    // Control-char and wide-Unicode wrapping behavior remains unchanged.
    assert_eq!(
        wrap_lines(vec![Line::from(Span::raw("ab\tcde"))], 4)
            .iter()
            .map(row_text)
            .collect::<Vec<_>>(),
        vec!["ab\tcd", "e"]
    );
    assert_eq!(
        wrap_lines(vec![Line::from(Span::raw("ab\u{7}cde"))], 4)
            .iter()
            .map(row_text)
            .collect::<Vec<_>>(),
        vec!["ab\u{7}cd", "e"]
    );
    assert_eq!(
        wrap_lines(
            vec![Line::from(vec![
                Span::raw("abcd"),
                Span::raw("\u{7}ef"),
                Span::styled("\u{754c}", bold),
            ])],
            5,
        )
        .iter()
        .map(row_text)
        .collect::<Vec<_>>(),
        vec!["abcd\u{7}e", "f\u{754c}"]
    );
    assert_eq!(
        wrap_lines(
            vec![Line::from(vec![
                Span::raw("abc"),
                Span::styled("\u{754c}xy", red),
            ])],
            4,
        )
        .iter()
        .map(styled_chars)
        .collect::<Vec<_>>(),
        vec![
            "abc".chars().map(|c| (c, plain)).collect::<Vec<_>>(),
            "\u{754c}xy".chars().map(|c| (c, red)).collect::<Vec<_>>(),
        ]
    );

    // Reusing one PlainTextSection across widths recomputes cleanly.
    let section = PlainTextSection::new("alpha beta gamma delta\nsecond\tline");
    assert_eq!(section.height(40), 2);
    assert_eq!(
        render_section_rows(&section, 40, 2),
        vec!["alpha beta gamma delta", "second    line"]
    );
    assert_eq!(section.height(12), 4);
    assert_eq!(
        render_section_rows(&section, 12, 4),
        vec!["alpha beta", "gamma delta", "second", "line"]
    );
    assert_eq!(section.height(40), 2);
    assert_eq!(
        render_section_rows(&section, 40, 2),
        vec!["alpha beta gamma delta", "second    line"]
    );
}

fn user_cell(text: &str) -> Cell {
    Cell::User(talaria_core::session::UserCell {
        id: talaria_core::session::CellId::new(1),
        text: text.to_owned(),
        expanded_paste: None,
    })
}

fn notice_cell(text: &str) -> Cell {
    Cell::Notice(talaria_core::session::NoticeCell {
        id: talaria_core::session::CellId::new(2),
        kind: talaria_core::session::NoticeKind::System,
        text: text.to_owned(),
        detail: None,
        body: None,
        refusal: false,
    })
}

fn plain_rows(cell: &Cell, width: u16) -> Vec<String> {
    use talaria_tui::history::{CellLines, PlainCellLines};
    PlainCellLines
        .lines(cell, width)
        .iter()
        .map(row_text)
        .collect()
}

#[test]
fn user_and_notice_cells_wrap_at_word_boundaries() {
    let prose = "alpha beta gamma delta epsilon zeta eta theta iota kappa";
    assert_eq!(
        plain_rows(&user_cell(prose), 20),
        vec![
            "> alpha beta gamma",
            "  delta epsilon",
            "  zeta eta theta",
            "  iota kappa",
        ]
    );
    assert_eq!(
        plain_rows(&notice_cell(prose), 20),
        vec![
            "\u{b7} alpha beta gamma",
            "  delta epsilon",
            "  zeta eta theta",
            "  iota kappa",
        ]
    );
}

#[test]
fn second_prompt_line_hangs_under_the_marker() {
    assert_eq!(
        plain_rows(&user_cell("first line\nsecond line"), 40),
        vec!["> first line", "  second line"]
    );
}

#[test]
fn long_unbreakable_token_still_hard_breaks() {
    let path = "/srv/example/projects/demo/src/module/inner/file_name.rs";
    let rows = plain_rows(&notice_cell(path), 20);
    for row in &rows {
        assert!(row.chars().count() <= 20, "{row:?} is wider than 20");
    }
    let rejoined: String = rows
        .iter()
        .map(|row| &row[row.char_indices().nth(2).unwrap().0..])
        .collect();
    assert_eq!(rejoined, path);
}

#[test]
fn wrapped_user_prompt_keeps_inner_spacing() {
    assert_eq!(
        plain_rows(&user_cell("a    b\n    indented"), 40),
        vec!["> a    b", "      indented"]
    );
}

#[test]
fn trailing_spaces_at_the_wrap_width_add_no_blank_row() {
    assert_eq!(
        plain_rows(&user_cell("abcdefghijklmnopqr  \nnext"), 20),
        vec!["> abcdefghijklmnopqr", "  next"]
    );
    assert_eq!(
        plain_rows(&notice_cell("abcdefghijklmnopqr  "), 20),
        vec!["\u{b7} abcdefghijklmnopqr"]
    );
}

#[test]
fn empty_prompt_line_keeps_its_blank_row() {
    assert_eq!(
        plain_rows(&user_cell("first\n\nthird"), 20),
        vec!["> first", "", "  third"]
    );
}

#[test]
fn wrapped_cell_rows_pass_through_commit_wrap_unchanged() {
    use talaria_tui::history::{CellLines, PlainCellLines};
    let text = "a sentence with several words, a /long/path/without/any/spaces/at/all and \
                \u{4e2d}\u{6587} wide text";
    for width in 4..=80 {
        for cell in [user_cell(text), notice_cell(text)] {
            let rows = PlainCellLines.lines(&cell, width);
            let count = rows.len();
            assert_eq!(
                wrap_lines(rows, width).len(),
                count,
                "width {width} must need no commit-time break"
            );
        }
    }
}

fn ids(cells: &[Cell]) -> Vec<String> {
    cells.iter().map(|cell| format!("{cell:?}")).collect()
}

#[test]
fn ledger_commits_longest_final_prefix_once() {
    let mut ledger = CommitLedger::new();

    // Final, final, live, final: the live cell holds back the one after it.
    let waiting = support::cells(&[true, true, false, true]);
    let first = ledger.take_ready(&waiting);
    assert_eq!(first, &waiting[0..2]);
    assert_eq!(ids(first), ids(&waiting[0..2]));

    // Asking again with nothing changed gives nothing.
    assert!(ledger.take_ready(&waiting).is_empty());

    // The third cell becomes final: the two remaining cells come out together.
    let settled = support::cells(&[true; 4]);
    let second = ledger.take_ready(&settled);
    assert_eq!(second, &settled[2..4]);

    // Everything has been handed out.
    assert!(ledger.take_ready(&settled).is_empty());

    // A new foreground session starts again from the first cell.
    ledger.reset();
    assert_eq!(ledger.take_ready(&settled), &settled[..]);
    assert!(ledger.take_ready(&settled).is_empty());
}

#[test]
fn ledger_holds_back_everything_behind_a_live_cell() {
    let mut ledger = CommitLedger::new();
    assert!(ledger.take_ready(&[]).is_empty());

    // A live first cell holds back every later cell, even final ones.
    let live_first = support::cells(&[false, true, true]);
    assert!(ledger.take_ready(&live_first).is_empty());

    // Cells appended after the ones already handed out come out on their own.
    let all = support::cells(&[true, true, true, true, false]);
    assert_eq!(ledger.take_ready(&all), &all[0..4]);
    let more = support::cells(&[true, true, true, true, true, true]);
    assert_eq!(ledger.take_ready(&more), &more[4..6]);
    assert!(ledger.take_ready(&more).is_empty());
}

fn committed_text(lines: &[&str], width: u16) -> Vec<String> {
    talaria_tui::history::committed_text_rows(
        lines.iter().map(|line| (*line).to_owned()).collect(),
        width,
    )
    .iter()
    .map(|row| row.spans.iter().map(|span| span.content.as_ref()).collect())
    .collect()
}

#[test]
fn a_committed_notice_line_breaks_between_words_under_a_hanging_indent() {
    let rows = committed_text(
        &[
            "\u{b7} Connected to profile example. To start on this profile next time: talaria --profile example",
        ],
        60,
    );
    assert_eq!(
        rows,
        [
            "\u{b7} Connected to profile example. To start on this profile",
            "  next time: talaria --profile example",
        ]
    );
}

#[test]
fn a_committed_plain_line_breaks_between_words_with_no_indent() {
    let rows = committed_text(
        &["Transcript refreshed after the gateway came back with news"],
        31,
    );
    assert_eq!(
        rows,
        [
            "Transcript refreshed after the",
            "gateway came back with news"
        ]
    );
}

#[test]
fn committed_lines_that_fit_or_are_preformatted_keep_their_shape() {
    // A line that fits is untouched, spacing and all.
    assert_eq!(committed_text(&["\u{b7} a   b"], 20), ["\u{b7} a   b"]);
    // Leading indentation, an indented line under the marker, and a table border carry
    // meaning, so they keep the terminal's plain hard wrap.
    assert_eq!(
        committed_text(&["    indented output that runs long"], 20),
        ["    indented output ", "that runs long"]
    );
    assert_eq!(
        committed_text(&["\u{b7}   nested item that runs long"], 20),
        ["\u{b7}   nested item that", " runs long"]
    );
    assert_eq!(
        committed_text(&["\u{2502} cell one \u{2502} cell two \u{2502}"], 12),
        ["\u{2502} cell one \u{2502}", " cell two \u{2502}"]
    );
}
