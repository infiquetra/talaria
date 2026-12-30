//! Oversized prompt cards draw a fixed number of lines and return promptly.

use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use talaria_core::session::{CellId, PromptCell, PromptKey, PromptKind, PromptState};
use talaria_tui::live::LiveSection;
use talaria_tui::prompts::approval::wrap_hint_segments;
use talaria_tui::prompts::{LiveMaskedTarget, MaskedView, PromptStack};
use unicode_width::UnicodeWidthStr;

use crate::stopwatch::best_of;

const MAIN: &str = "sess-main";
const WIDTH: u16 = 40;
const LINE_BUDGET: u16 = 24;
const TIME_BUDGET: Duration = Duration::from_millis(1000);

fn prompt_key(prompt: &str) -> PromptKey {
    PromptKey {
        session_id: MAIN.into(),
        prompt_id: prompt.to_owned(),
        execution_generation: 1,
    }
}

fn approval(command: &str, description: &str) -> PromptCell {
    PromptCell {
        id: CellId::new(1),
        key: prompt_key("approval"),
        kind: PromptKind::Approval,
        command: Some(command.to_owned()),
        description: Some(description.to_owned()),
        question: None,
        context: talaria_core::session::ApprovalContext::default(),
        choices: vec!["once".to_owned(), "deny".to_owned()],
        multi_select: false,
        edit: None,
        timeout_s: None,
        state: PromptState::Open,
        jobs: Vec::new(),
        sealed: false,
    }
}

fn clarify(question: &str, choices: &[&str]) -> PromptCell {
    PromptCell {
        id: CellId::new(2),
        key: prompt_key("clarify"),
        kind: PromptKind::Clarify,
        command: None,
        description: None,
        question: Some(question.to_owned()),
        context: talaria_core::session::ApprovalContext::default(),
        choices: choices.iter().map(|choice| (*choice).to_owned()).collect(),
        multi_select: false,
        edit: None,
        timeout_s: None,
        state: PromptState::Open,
        jobs: Vec::new(),
        sealed: false,
    }
}

fn draw(stack: &PromptStack) -> (u16, Vec<String>, Duration) {
    draw_at(stack, WIDTH)
}

fn draw_at(stack: &PromptStack, width: u16) -> (u16, Vec<String>, Duration) {
    let (elapsed, (height, rows, buf)) = best_of(TIME_BUDGET, || {
        let section = stack.section().expect("a card should be drawn");
        let height = section.height(width);
        let rows = height.min(LINE_BUDGET);
        let mut buf = Buffer::empty(Rect::new(0, 0, width, rows.max(1)));
        section.render(Rect::new(0, 0, width, rows.max(1)), &mut buf);
        (height, rows, buf)
    });
    let lines = (0..rows)
        .map(|y| {
            (0..width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .filter(|line| !line.is_empty())
        .collect();
    (height, lines, elapsed)
}

#[test]
fn c1_controls_stay_within_drawn_cap() {
    let controls = "\u{0085}".repeat(2_000);
    for cell in [
        approval("", &controls),
        clarify(&controls, &["yes"]),
        clarify("Which file?", &[&controls]),
    ] {
        let mut stack = PromptStack::new();
        stack.sync(Some(MAIN), &[&cell], &[], true, Instant::now());
        let (height, lines, _) = draw_at(&stack, 80);
        assert!(height <= LINE_BUDGET, "card drew {height} lines");
        let shown: Vec<_> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.contains("U+0085"))
            .map(|(index, _)| index)
            .collect();
        assert!(!shown.is_empty());
        assert!(shown.len() <= 10, "field drew {} lines", shown.len());
        let marker = lines
            .get(shown[shown.len() - 1] + 1)
            .expect("truncation marker");
        assert!(
            marker.contains("more lines"),
            "expected truncation marker, got {marker:?}"
        );
    }
}

#[test]
fn approval_renders_a_presence_only_edit() {
    let mut cell = approval("true", "");
    cell.edit = Some(serde_json::json!({}));
    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[&cell], &[], true, Instant::now());
    let (_, lines, _) = draw_at(&stack, 80);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("This approval carries a proposed edit."))
    );
}

fn assert_bounded(label: &str, stack: &PromptStack) {
    let (height, lines, elapsed) = draw(stack);
    assert!(height <= LINE_BUDGET, "{label} drew {height} lines");
    assert!(elapsed < TIME_BUDGET, "{label} took {elapsed:?}");
    assert!(
        lines.iter().any(|line| line.contains("more lines")),
        "{label} hid the overflow without a marker: {lines:?}"
    );
}

#[test]
fn prompt_cards_render_oversized_fields_with_a_line_cap() {
    let huge = "A".repeat(8 * 1024 * 1024);
    let now = Instant::now();

    let view = MaskedView {
        request_id: "srq-huge".to_owned(),
        session_id: Some(MAIN.to_owned()),
        method: "sudo".to_owned(),
        fields: vec![("command".to_owned(), huge.clone())],
        target: LiveMaskedTarget {
            token: "srq-huge".to_owned(),
            session_id: Some(MAIN.to_owned()),
            generation: 1,
            instance_id: 1,
            service_id: 1,
        },
    };
    let mut masked = PromptStack::new();
    masked.sync(Some(MAIN), &[], &[view], true, now);
    assert_bounded("sudo.command", &masked);

    let cell = approval("true", &huge);
    let mut described = PromptStack::new();
    described.sync(Some(MAIN), &[&cell], &[], true, now);
    assert_bounded("approval.description", &described);

    let command = approval(&huge, "short description");
    let mut commanded = PromptStack::new();
    commanded.sync(Some(MAIN), &[&command], &[], true, now);
    assert_bounded("approval.command", &commanded);

    let question = clarify(&huge, &["yes", "no"]);
    let mut asked = PromptStack::new();
    asked.sync(Some(MAIN), &[&question], &[], true, now);
    assert_bounded("clarify.question", &asked);

    let choice = clarify("Which file?", &[&huge]);
    let mut labeled = PromptStack::new();
    labeled.sync(Some(MAIN), &[&choice], &[], true, now);
    assert_bounded("clarify choice", &labeled);

    let wide = "é".repeat(8 * 1024 * 1024);
    let marked = clarify("Which file?", &[&wide]);
    let mut non_ascii = PromptStack::new();
    non_ascii.sync(Some(MAIN), &[&marked], &[], true, now);
    assert_bounded("non-ascii choice", &non_ascii);

    let carriage = clarify("Which file?", &["a\rb"]);
    let mut returns = PromptStack::new();
    returns.sync(Some(MAIN), &[&carriage], &[], true, now);
    let (_, lines, elapsed) = draw(&returns);
    assert!(elapsed < TIME_BUDGET, "carriage return took {elapsed:?}");
    assert!(
        lines.iter().any(|line| line.contains('\u{240d}')),
        "a bare CR was dropped: {lines:?}"
    );

    let many: Vec<String> = (0..1_000).map(|n| format!("choice-{n}")).collect();
    let refs: Vec<&str> = many.iter().map(String::as_str).collect();
    let flooded = clarify("Which file?", &refs);
    let (synced, flood) = best_of(TIME_BUDGET, || {
        let mut flood = PromptStack::new();
        flood.sync(Some(MAIN), &[&flooded], &[], true, now);
        flood
    });
    let (height, lines, elapsed) = draw(&flood);
    assert!(
        synced + elapsed < TIME_BUDGET,
        "choice flood took {synced:?} to sync and {elapsed:?} to draw"
    );
    assert!(height <= 80, "choice flood drew {height} lines");
    assert!(
        lines.iter().any(|line| line.contains("more choices")),
        "hidden choices had no marker: {lines:?}"
    );
}

#[test]
fn approval_60_column_hints_wrap_strictly_on_separator_boundaries() {
    let now = Instant::now();
    let mut cell = approval("chmod 777 ./notes.txt", "world/other-writable permissions");
    cell.choices = vec![
        "once".to_owned(),
        "session".to_owned(),
        "always".to_owned(),
        "deny".to_owned(),
    ];

    for (with_correction, segments) in [
        (
            false,
            vec![
                "1-4 answer at once",
                "Enter confirm",
                "Esc deny",
                "Tab note",
                "Ctrl+C deny and stop",
            ],
        ),
        (
            true,
            vec![
                "↑/↓ select",
                "1-4 answer at once",
                "Enter confirm",
                "Esc deny",
                "Tab note",
                "Ctrl+C deny and stop",
            ],
        ),
    ] {
        let mut stack = PromptStack::new();
        if with_correction {
            stack.enable_corrections();
        }
        stack.set_gateway("default", None);
        stack.sync(Some(MAIN), &[&cell], &[], true, now);

        for width in [60u16, 80] {
            let (_, lines, _) = draw_at(&stack, width);
            let after_last_choice = lines
                .iter()
                .rposition(|line| {
                    if with_correction {
                        line.contains("Deny and tell Hermes")
                    } else {
                        line.contains("4. Deny")
                    }
                })
                .expect("last choice row");
            let hint_rows = &lines[after_last_choice + 1..];
            assert!(
                !hint_rows.is_empty(),
                "width {width} correction={with_correction}: missing hint rows in {lines:?}"
            );
            for row in hint_rows {
                assert!(
                    !row.starts_with('·') && !row.ends_with('·'),
                    "width {width}: dangling separator in {row:?}"
                );
                assert!(
                    row.chars().count() <= usize::from(width),
                    "width {width}: hint row exceeded width: {row:?}"
                );
            }
            for segment in &segments {
                assert!(
                    hint_rows.iter().any(|row| row.contains(segment)),
                    "width {width} correction={with_correction}: segment {segment:?} was split across rows {hint_rows:?}"
                );
            }
        }
    }
}

#[test]
fn long_hint_segment_uses_a_single_ellipsis_at_60_columns() {
    let segment = "x".repeat(90);
    let clipped = format!("{}…", "x".repeat(59));
    assert_eq!(wrap_hint_segments(&segment, 60), [clipped.as_str()]);
    assert_eq!(
        wrap_hint_segments(&format!("Enter send · {segment} · Esc skip"), 60),
        ["Enter send", &clipped, "Esc skip"]
    );
}

#[test]
fn wide_hint_segment_is_clipped_in_display_columns() {
    let segment = "界".repeat(45);
    assert_eq!(segment.width(), 90);
    let lines = wrap_hint_segments(&segment, 60);
    assert_eq!(lines, [format!("{}…", "界".repeat(29))]);
    assert!(lines[0].width() <= 60);
    assert_eq!(wrap_hint_segments(&segment, 90), [segment]);
}

#[test]
fn approval_huge_description_stays_bounded_and_keeps_permanent_warning() {
    let huge = "world-writable-".repeat(500_000);
    let mut cell = approval("chmod 777 ./notes.txt", &huge);
    cell.choices = vec![
        "once".to_owned(),
        "session".to_owned(),
        "always".to_owned(),
        "deny".to_owned(),
    ];
    let mut stack = PromptStack::new();
    stack.set_gateway("default", None);
    stack.sync(Some(MAIN), &[&cell], &[], true, Instant::now());

    for width in [40u16, 60, 80, 100] {
        let (height, lines, elapsed) = draw_at(&stack, width);
        assert!(
            height <= LINE_BUDGET,
            "width {width}: drew {height} lines (> {LINE_BUDGET})"
        );
        assert!(elapsed < TIME_BUDGET, "width {width}: took {elapsed:?}");
        let joined = lines
            .iter()
            .map(|line| line.trim())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            joined.contains("Always allow") && joined.contains("(saved to Hermes config)"),
            "width {width}: missing permanent warning in {lines:?}"
        );
    }
}
