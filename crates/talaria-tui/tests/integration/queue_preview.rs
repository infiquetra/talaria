//! Issue 232. Queue and steer. The queue section on a 30-row screen.
//!
//! Widths are 60, 100 and 160. Nothing draws the section until the preview
//! functions return lines.

use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use talaria_core::queue::waiting::{WaitingRow, WaitingView, WaitsFor};
use talaria_core::queue::{
    AdmissionId, Controls, QueueView, QueuedRow, RowStatus, SubmissionId, WaitingAge,
};
use talaria_tui::history::sanitize;
use talaria_tui::keys::KeyMap;
use talaria_tui::queue::{
    QueueKeyLabels, composer_title, render_indicator, render_preview, render_waiting,
};
use talaria_tui::theme::surfaces::ViewStyles;
use vt100::Callbacks;

struct TitleGrab(String);

impl Callbacks for TitleGrab {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.0 = String::from_utf8_lossy(title).into_owned();
    }
}

fn row(id: &str, text: &str, seq: i64) -> QueuedRow {
    QueuedRow {
        display_kind: None,
        admission_id: AdmissionId(id.to_string()),
        input_id: SubmissionId(format!("in-{id}")),
        text: text.to_string(),
        status: RowStatus::Queued,
        outcome: None,
        controls: Controls {
            steer: true,
            replace: true,
        },
        steering: false,
        sequence: seq,
        execution_generation: Some(1),
    }
}

fn view(rows: Vec<QueuedRow>, selected: Option<usize>, paused: bool, running: bool) -> QueueView {
    QueueView {
        waiting_ages: Default::default(),
        sent_by: Default::default(),
        rows,
        steering: Vec::new(),
        selected,
        paused,
        running,
        editing: None,
        sending: 0,
    }
}

fn span_text(span: &Span<'_>) -> String {
    span.content.to_string()
}

fn lines_text(lines: &[Line<'_>]) -> String {
    lines
        .iter()
        .map(|line| line.spans.iter().map(span_text).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The word stands where a waiting prompt has its age, so the row does not look like one that waits.
#[test]
fn a_prompt_in_a_state_that_is_not_known_has_the_word_of_hermes() {
    let mut held = row("a", "alpha", 1);
    held.status = RowStatus::Other(serde_json::from_str("\"on_hold\"").expect("a word"));
    let shown = lines_text(&render_preview(
        &view(vec![held], None, false, true),
        60,
        true,
    ));
    assert!(shown.contains("alpha · on_hold"), "{shown}");
}

fn draw(lines: &[Line<'_>], cols: u16) -> vt100::Parser<TitleGrab> {
    let mut parser = vt100::Parser::new_with_callbacks(30, cols, 0, TitleGrab(String::new()));
    let mut bytes = Vec::new();
    for line in lines {
        for span in &line.spans {
            if span.style.add_modifier.contains(Modifier::DIM) {
                bytes.extend_from_slice(b"\x1b[2m");
            }
            bytes.extend_from_slice(span.content.to_string().as_bytes());
            if span.style.add_modifier.contains(Modifier::DIM) {
                bytes.extend_from_slice(b"\x1b[0m");
            }
        }
        bytes.extend_from_slice(b"\r\n");
    }
    parser.process(&bytes);
    parser
}

fn alpha_bravo() -> Vec<QueuedRow> {
    vec![
        row("adm-a", "Reply with the word alpha in capital letters.", 1),
        row("adm-b", "Reply with the word bravo in capital letters.", 2),
        row(
            "adm-c",
            "Reply with the word charlie in capital letters.\nsecond line\nthird line",
            3,
        ),
    ]
}

#[test]
fn indicator_at_60_100_160_columns() {
    for width in [60_u16, 100, 160] {
        let span = render_indicator(2, false, width);
        let text = span_text(&span);
        assert!(text.contains("queued (2)"), "width {width}");
        assert!(text.trim_end().ends_with("queued (2)"), "width {width}");
        let quiet = render_indicator(0, false, width);
        assert!(
            !span_text(&quiet).contains("queued"),
            "no label when nothing is counted"
        );
    }
}

#[test]
fn indicator_idle_on_preview_line() {
    let rows = alpha_bravo();
    for width in [40_u16, 60, 100, 160] {
        let hinted = render_preview(&view(rows.clone(), None, false, false), width, true);
        let text = lines_text(&hinted);
        assert!(text.contains(if width < 60 { "q(3)" } else { "queued (3)" }));
        assert!(text.contains("Alt+Up select"), "width {width}: {text}");
        assert!(hinted.iter().all(|line| line.width() <= usize::from(width)));
        let quiet = render_preview(&view(rows.clone(), None, false, false), width, false);
        assert!(!lines_text(&quiet).contains("select"));
    }
}

#[test]
fn narrow_select_hint_keeps_the_first_prompt_visible() {
    let queued = view(alpha_bravo(), None, false, false);
    for width in 19..=22 {
        let lines = render_preview(&queued, width, true);
        let first = lines[0].to_string();
        assert!(first.starts_with("Reply"), "width {width}: {first}");
        assert!(first.ends_with("q(3) Alt+Up"), "width {width}: {first}");
        assert!(lines[0].width() <= usize::from(width));
    }
}

#[test]
fn indicator_paused_and_short() {
    let wide = render_indicator(2, true, 60);
    assert!(span_text(&wide).contains("queued (2) · paused"));
    let narrow = render_indicator(2, true, 40);
    assert!(span_text(&narrow).contains("q(2)!"));
    let running = render_indicator(2, false, 40);
    assert!(span_text(&running).contains("q(2)"));
    assert!(!span_text(&running).contains('!'));
}

#[test]
fn preview_three_rows_and_more() {
    let lines = render_preview(&view(alpha_bravo(), None, false, true), 100, true);
    assert!(lines.len() <= 5);
    let text = lines_text(&lines);
    assert!(text.contains("Reply with the word alpha in capital letters."));
    assert!(text.contains("(+2 lines)"));
    assert!(text.contains("+") && text.contains("more") || text.contains("(+"));
}

#[test]
fn preview_is_dimmed() {
    let lines = render_preview(&view(alpha_bravo(), None, false, true), 100, false);
    let parser = draw(&lines, 100);
    let screen = parser.screen();
    let cell = screen.cell(0, 0).expect("cell");
    assert!(cell.dim(), "preview rows are dimmed");
}

#[test]
fn steering_line_newest_and_count() {
    let mut shown = view(alpha_bravo(), None, false, true);
    shown.steering = vec![
        row("adm-s1", "older steer", 1),
        row("adm-s2", "The code word is PELICAN.", 2),
    ];
    let text = lines_text(&render_preview(&shown, 100, true));
    assert!(text.contains("↳ steering into the running turn: The code word is PELICAN."));
    assert!(text.contains("(+1 more)"));
}

#[test]
fn selection_window_scrolls() {
    let rows: Vec<_> = (0..12)
        .map(|index| row(&format!("adm-{index}"), &format!("row {index} text"), index))
        .collect();
    let lines = render_preview(&view(rows, Some(10), false, false), 100, false);
    assert!(lines.len() <= 10);
    let text = lines_text(&lines);
    assert!(text.contains("› "));
    assert!(text.contains("above"));
    assert!(text.contains("below"));
}

#[test]
fn hint_line_shortens() {
    let rows = alpha_bravo();
    let wide = lines_text(&render_preview(
        &view(rows.clone(), Some(0), false, false),
        100,
        false,
    ));
    assert!(wide.contains(
        "enter edit · d remove · s steer · n send now (stops the turn) · K/J move · esc back"
    ));
    let mid = lines_text(&render_preview(
        &view(rows.clone(), Some(0), false, false),
        80,
        false,
    ));
    assert!(mid.contains("enter edit · d remove · s steer · n now · K/J move · esc"));
    let narrow = lines_text(&render_preview(
        &view(rows, Some(0), false, false),
        40,
        false,
    ));
    assert!(narrow.contains("⏎ e · d · s · n · K/J · esc"));
}

#[test]
fn held_outside_selection_explains_release_with_the_active_keys() {
    use talaria_tui::keys::KeyMap;
    use talaria_tui::queue::render_preview_with_keys;

    let (rebound, warnings) = KeyMap::from_entries(&std::collections::BTreeMap::from([
        ("queue_select".into(), vec!["alt+u".into()]),
        ("queue_resume".into(), vec!["z".into()]),
    ]));
    assert!(warnings.is_empty(), "{warnings:?}");
    let held = view(
        vec![row("a", "alpha", 1), row("b", "bravo", 2)],
        None,
        true,
        false,
    );
    for map in [KeyMap::defaults(), rebound] {
        let keys = QueueKeyLabels::from_keymap(&map);
        for width in [60, 80, 120] {
            let lines = render_preview_with_keys(&held, width, true, &Default::default(), &keys);
            assert!(lines.iter().all(|line| line.width() <= usize::from(width)));
            let text = lines_text(&lines)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            for expected in ["Stop", "/queue resume"] {
                assert!(
                    text.contains(expected),
                    "missing {expected} at {width} columns: {text}"
                );
            }
            for key in [
                keys.select.as_deref().unwrap(),
                keys.resume.as_deref().unwrap(),
            ] {
                assert!(
                    text.split(|ch: char| !ch.is_alphanumeric() && ch != '+')
                        .any(|word| word == key),
                    "missing shortcut {key} at {width} columns: {text}"
                );
            }
            let lower = text.to_lowercase();
            assert!(lower.contains("new") && lower.contains("first"), "{text}");
        }
    }
}

#[test]
fn held_preview_keeps_the_command_when_shortcuts_are_unbound() {
    use talaria_tui::queue::render_preview_with_keys;

    let keys = QueueKeyLabels {
        select: None,
        resume: None,
        send_now: None,
        steer: None,
    };
    let held = view(alpha_bravo(), None, true, false);
    for width in [0, 1, 30, 60, 80, 120] {
        let lines = render_preview_with_keys(&held, width, false, &Default::default(), &keys);
        assert!(lines.len() <= 5, "{lines:?}");
        assert!(lines.iter().all(|line| line.width() <= usize::from(width)));
        if width >= 60 {
            let text = lines_text(&lines);
            assert!(
                text.contains("alpha") && text.contains("/queue resume"),
                "{text}"
            );
            assert!(
                text.contains("releases the hold") && text.contains("run first"),
                "{text}"
            );
            assert!(
                !text.contains("Alt+Up") && !text.contains("R resume"),
                "{text}"
            );
        }
    }
}

#[test]
fn unknown_head_is_not_a_stop_hold() {
    let mut rows = alpha_bravo();
    rows[0].status = RowStatus::Unknown;
    let lost = view(rows, None, true, false);
    for width in [60, 80, 120] {
        let text = lines_text(&render_preview(&lost, width, true));
        assert!(text.contains("lost in a gateway restart"), "{text}");
        assert!(
            !text.contains("Stop") && !text.contains("/queue resume"),
            "{text}"
        );
    }
}

#[test]
fn lost_row_label() {
    let mut lost = row("adm-lost", "lost prompt", 1);
    lost.status = RowStatus::Unknown;
    let text = lines_text(&render_preview(
        &view(vec![lost], None, true, false),
        100,
        false,
    ));
    assert!(text.contains("⚠ lost in a gateway restart · d to discard"));
}

#[test]
fn edit_mode_composer_title() {
    let mut editing = view(alpha_bravo(), None, false, true);
    editing.editing = Some((1, 2));
    assert_eq!(
        composer_title(&editing).as_deref(),
        Some("editing queued prompt 1 of 2 · enter save · esc cancel")
    );
    let mut sending = view(Vec::new(), None, false, true);
    sending.sending = 1;
    assert_eq!(composer_title(&sending).as_deref(), Some("Sending…"));
}

#[test]
fn untrusted_text_is_literal() {
    let mut parser = vt100::Parser::new_with_callbacks(30, 80, 0, TitleGrab(String::new()));
    parser.process(b"\x1b]2;queued\x07");
    assert_eq!(parser.callbacks().0, "queued");
    let hostile = "hello\u{1b}[2J\u{202e}there".to_string();
    let clean = sanitize(&hostile);
    let lines = render_preview(
        &view(vec![row("adm-h", &hostile, 1)], None, false, false),
        80,
        false,
    );
    let rendered = lines_text(&lines);
    assert!(!rendered.contains('\u{1b}'));
    assert!(!rendered.contains('\u{202e}'));
    assert!(rendered.contains(clean.as_ref()));
}

#[test]
fn live_region_height_bounded() {
    let rows: Vec<_> = (0..12)
        .map(|index| {
            row(
                &format!("adm-{index}"),
                &format!("row {index}\nextra"),
                index,
            )
        })
        .collect();
    for width in [60_u16, 100, 160] {
        let preview = render_preview(&view(rows.clone(), None, false, true), width, true);
        assert!(preview.len() <= 5, "preview width {width}");
        let selection = render_preview(&view(rows.clone(), Some(8), false, true), width, false);
        assert!(selection.len() <= 10, "selection width {width}");
        let parser = draw(&selection, width);
        for row_index in 0..selection.len() {
            let row = u16::try_from(row_index).unwrap_or(u16::MAX);
            assert!(!parser.screen().row_wrapped(row), "width {width} wraps");
        }
    }
}

#[test]
fn waiting_age_wording_at_operator_screen_sizes() {
    use ratatui::{Terminal, backend::TestBackend, widgets::Paragraph};

    let mut shown = view(
        vec![
            row(
                "measured",
                "Background process completed. Review the output before continuing.",
                1,
            ),
            row(
                "minimum",
                "Work already waiting when this session opened.",
                2,
            ),
            row(
                "hour",
                "A longer queued request with details that give way to its waiting age.",
                3,
            ),
        ],
        None,
        false,
        true,
    );
    for (id, minutes, minimum) in [
        ("measured", 27, false),
        ("minimum", 27, true),
        ("hour", 62, false),
    ] {
        shown
            .waiting_ages
            .insert(AdmissionId(id.into()), WaitingAge { minutes, minimum });
    }
    for (width, height, expected) in [
        (
            80,
            24,
            vec![
                "Background process completed. Review the output befor… · waiting 27m  queued (3)",
                "Work already waiting when this session opened. · waiting 27m+",
                "A longer queued request with details that give way to its waiti… · waiting 1h02m",
            ],
        ),
        (
            120,
            40,
            vec![
                "Background process completed. Review the output before continuing. · waiting 27m                              queued (3)",
                "Work already waiting when this session opened. · waiting 27m+",
                "A longer queued request with details that give way to its waiting age. · waiting 1h02m",
            ],
        ),
    ] {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| {
                frame.render_widget(
                    Paragraph::new(render_preview(&shown, width, false)),
                    frame.area(),
                )
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        let rows: Vec<String> = (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect();
        println!("{width}x{height}:\n{}", rows[..3].join("\n"));
        assert_eq!(rows[..3], expected);
        assert!(rows[3..].iter().all(String::is_empty));
    }
}

/// The first line of a preview without its label, for a row that another program sent.
fn sent_row(text: &str, sender: &str, minutes: Option<u64>, width: u16) -> String {
    let mut shown = view(
        vec![row("own", "mine", 1), row("theirs", text, 2)],
        None,
        false,
        true,
    );
    shown
        .sent_by
        .insert(AdmissionId("theirs".into()), sender.to_owned());
    if let Some(minutes) = minutes {
        let minimum = false;
        shown.waiting_ages.insert(
            AdmissionId("theirs".into()),
            WaitingAge { minutes, minimum },
        );
    }
    let lines = render_preview(&shown, width, false);
    assert!(!lines_text(&lines[..1]).contains("from"));
    lines_text(&lines[1..2])
}

#[test]
fn a_row_of_another_program_names_it() {
    for width in [60, 120] {
        assert_eq!(
            sent_row("Check the nightly build", "build-bot", None, width),
            "Check the nightly build · from build-bot"
        );
        assert_eq!(
            sent_row("Check the nightly build", "talaria", Some(3), width),
            "Check the nightly build · from talaria · waiting 3m"
        );
    }
    assert_eq!(
        sent_row("One\nTwo", "build-bot", None, 60),
        "One (+1 lines) · from build-bot"
    );
}

#[test]
fn the_name_gives_way_before_the_age_and_both_before_the_prompt() {
    let text = "Check the nightly build and say what broke";
    let long = "a-program-with-a-long-name";
    assert_eq!(
        sent_row(text, long, Some(3), 120),
        format!("{text} · from {long} · waiting 3m")
    );
    // 60 columns: the prompt and its age fit, the name does not.
    assert_eq!(
        sent_row(text, long, Some(3), 60),
        format!("{text} · waiting 3m")
    );
    // Without an age the first letters of the name fit.
    assert_eq!(
        sent_row(text, long, None, 60),
        format!("{text} · from a-program…")
    );
    // Very narrow: the prompt stays.
    assert_eq!(
        sent_row(text, long, Some(3), 24),
        "Check the nightly build…"
    );
}

#[test]
fn the_name_of_a_program_is_shown_as_plain_text() {
    let shown = sent_row("Hello", "evil\u{1b}[31m\nname", None, 120);
    assert!(
        !shown.contains('\u{1b}') && !shown.contains('\n'),
        "{shown:?}"
    );
}

fn waiting_rows(view: &WaitingView, width: u16) -> Vec<String> {
    let keys = QueueKeyLabels::from_keymap(&KeyMap::defaults());
    let lines = render_waiting(view, width, &keys, &ViewStyles::default());
    for line in &lines {
        assert!(line.width() <= usize::from(width), "{line:?}");
    }
    lines
        .iter()
        .map(|line| lines_text(std::slice::from_ref(line)))
        .collect()
}

fn waits(text: &str, waits_for: WaitsFor) -> WaitingRow {
    WaitingRow {
        text: text.to_owned(),
        waits_for,
        can_go_back: waits_for == WaitsFor::Hermes,
    }
}

#[test]
fn prompts_that_wait_say_so_and_the_newest_names_the_key() {
    let mut view = WaitingView {
        rows: vec![
            waits("look at the harbor", WaitsFor::Hermes),
            waits("then at the lighthouse", WaitsFor::Hermes),
        ],
        elsewhere: 0,
        turn_running: false,
    };
    for width in [100, 120] {
        assert_eq!(
            waiting_rows(&view, width),
            [
                "look at the harbor · waits for Hermes to come back",
                "then at the lighthouse · waits for Hermes to come back · esc takes it back",
            ]
        );
    }
    // Esc ends the turn while one runs, so the row names the other key.
    view.turn_running = true;
    let rows = waiting_rows(&view, 120);
    assert!(!rows[1].contains("esc"), "{rows:?}");
    assert!(rows[1].ends_with("takes it back"), "{rows:?}");
}

#[test]
fn narrow_rows_keep_the_prompt_and_what_it_waits_for() {
    let view = WaitingView {
        rows: vec![
            waits(
                "Check the nightly build and say what broke in it\nand why",
                WaitsFor::Hermes,
            ),
            waits("And the one before", WaitsFor::Receipt),
        ],
        elsewhere: 2,
        turn_running: false,
    };
    assert_eq!(
        waiting_rows(&view, 60),
        [
            "Check the nightly bu… · waits for Hermes · esc takes it back",
            "And the one before · waits for Hermes to confirm it",
            "2 prompts for other sessions wait for Hermes to come back",
        ]
    );
    assert_eq!(
        waiting_rows(&view, 40)[..2],
        [
            "Check the nightly bu… · waits for Hermes",
            "And the one before · not confirmed",
        ]
    );
    // A row that names no key keeps the longer words.
    let view = WaitingView {
        rows: vec![
            waits("Check the nightly build and say", WaitsFor::Hermes),
            waits("Check the nightly build again", WaitsFor::Hermes),
        ],
        elsewhere: 0,
        turn_running: false,
    };
    assert_eq!(
        waiting_rows(&view, 60),
        [
            "Check the nightly build and… · waits for Hermes to come back",
            "Check the nightly bu… · waits for Hermes · esc takes it back",
        ]
    );
}

#[test]
fn nothing_that_waits_takes_no_line_and_text_is_plain() {
    assert!(waiting_rows(&WaitingView::default(), 80).is_empty());
    let view = WaitingView {
        rows: vec![waits("one\u{1b}[31mred", WaitsFor::Hermes)],
        elsewhere: 0,
        turn_running: false,
    };
    assert!(!waiting_rows(&view, 80)[0].contains('\u{1b}'));
}
