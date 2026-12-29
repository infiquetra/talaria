//! The one receipt for several calls of one tool of a tool server.

use ratatui::text::Line;
use serde_json::json;
use talaria_core::layout::ToolVerbosity::{self, Compact, Full, Off, Quiet};
use talaria_core::session::tool_runs::Folding;
use talaria_core::session::{Cell, CellId, ToolCell, ToolStatus};
use talaria_tui::history::{CellLines, PlainCellLines};
use talaria_tui::tool_cell::{
    ApprovalDisplay, Detail, FoldPlan, ToolCellLines, ToolRenderOptions, ToolTheme,
};
use unicode_width::UnicodeWidthStr;

fn echo(id: u64) -> ToolCell {
    ToolCell {
        id: CellId::new(id),
        tool_id: format!("call-{id}"),
        name: "mcp__lab__echo".to_owned(),
        context: Some(format!("text {id}")),
        args: Some(json!({"text": format!("text {id}")})),
        labels: vec![json!({
            "kind": "mcp", "app": "Lab", "action": "echo", "text": "Lab \u{b7} echo",
            "name": "mcp__lab__echo", "emoji": "", "preview": format!("text {id}"),
        })],
        status: ToolStatus::Succeeded,
        progress: None,
        summary: None,
        result: Some(json!({"result": format!("answer {id}")}).to_string()),
        diff: None,
        duration_s: Some(0.2),
        folder: None,
        approval_origin: None,
    }
}

fn named(id: u64, text: &str) -> ToolCell {
    let mut call = echo(id);
    call.labels[0]["text"] = json!(text);
    call
}

fn read(id: u64) -> ToolCell {
    let mut call = echo(id);
    call.name = "read_file".to_owned();
    call.labels.clear();
    call.args = Some(json!({"path": format!("{id}.rs")}));
    call.result = Some(json!({"content": "x"}).to_string());
    call
}

fn cells(calls: impl IntoIterator<Item = ToolCell>) -> Vec<Cell> {
    calls.into_iter().map(Cell::Tool).collect()
}

fn renderer(width: u16, mode: ToolVerbosity) -> ToolCellLines {
    let options = ToolRenderOptions {
        width,
        theme: ToolTheme::default(),
        color: true,
        detail: Detail::Compact,
        expand_hint: None,
        elapsed: None,
    };
    let mut tools = ToolCellLines::new(Box::new(PlainCellLines), options).in_conversation();
    tools.set_display(mode, ApprovalDisplay::On);
    tools
}

fn rows(lines: &[Line<'_>]) -> Vec<String> {
    lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        })
        .collect()
}

fn draw(
    cells: &[Cell],
    open: Option<std::ops::Range<usize>>,
    folding: impl Into<Folding>,
    mode: ToolVerbosity,
    width: u16,
) -> Vec<String> {
    let tools = renderer(width, mode);
    let plan = FoldPlan::for_display(cells, open, folding, &tools);
    cells
        .iter()
        .flat_map(|cell| {
            rows(
                &plan
                    .lines(cell, width, &tools)
                    .unwrap_or_else(|| tools.lines(cell, width)),
            )
        })
        .collect()
}

#[test]
fn twelve_calls_are_one_line_with_the_name_and_the_number() {
    let calls = cells((1..=12).map(echo));
    for mode in [Compact, Full] {
        assert_eq!(
            draw(&calls, None, true, mode, 60),
            [" \u{2713} Lab \u{b7} echo \u{b7} 12 calls"]
        );
    }
}

#[test]
fn a_failure_between_them_keeps_its_own_line_and_its_reason() {
    let mut calls: Vec<ToolCell> = (1..=12).map(echo).collect();
    calls[5].status = ToolStatus::Failed;
    calls[5].result = Some(json!({"error": "no room"}).to_string());
    assert_eq!(
        draw(&cells(calls), None, true, Compact, 60),
        [
            " \u{2713} Lab \u{b7} echo \u{b7} 5 calls",
            " \u{2717} Lab \u{b7} echo  no room \u{b7} 0.2s",
            " \u{2713} Lab \u{b7} echo \u{b7} 6 calls",
        ]
    );
}

#[test]
fn a_stopped_call_says_so_on_its_own_line_in_every_mode() {
    let mut stopped = echo(3);
    stopped.result = Some("[Tool execution cancelled \u{2014} echo was abandoned: stop]".into());
    let calls = cells([echo(1), echo(2), stopped]);
    for mode in [Compact, Full, Quiet, Off] {
        let drawn = draw(&calls, None, true, mode, 60);
        assert_eq!(
            drawn.last().map(String::as_str),
            Some(" \u{25cc} Lab \u{b7} echo  stopped \u{b7} 0.2s"),
            "{mode:?}"
        );
        assert!(!drawn.concat().contains('3'), "{mode:?}: {drawn:?}");
    }
}

#[test]
fn one_call_alone_and_calls_without_folding_look_as_before() {
    let one = cells([echo(1)]);
    let two = cells([echo(1), echo(2)]);
    let single = rows(&renderer(60, Compact).lines(&one[0], 60));
    assert_eq!(single, [" \u{2713} Lab \u{b7} echo   \u{b7} 0.2s"]);
    let twice = [single.clone(), single.clone()].concat();
    assert_eq!(draw(&one, None, true, Compact, 60), single);
    assert_eq!(draw(&one, Some(0..1), true, Compact, 60), single);
    assert_eq!(draw(&two, None, false, Compact, 60), twice);
    assert_eq!(draw(&two, Some(0..2), false, Compact, 60), twice);
}

#[test]
fn each_setting_turns_off_only_its_own_kind_of_run() {
    let calls = cells([echo(1), echo(2), read(3), read(4)]);
    let of = |read_only, repeated| {
        let folding = Folding {
            read_only,
            repeated,
        };
        draw(&calls, None, folding, Compact, 80)
    };
    assert_eq!(
        of(true, true),
        [
            " \u{2713} Lab \u{b7} echo \u{b7} 2 calls",
            " \u{2713} Explored \u{b7} Read 3.rs, 4.rs"
        ]
    );
    assert_eq!(of(true, false).len(), 3);
    assert_eq!(
        of(true, false)[2],
        " \u{2713} Explored \u{b7} Read 3.rs, 4.rs"
    );
    assert_eq!(of(false, true).len(), 3);
    assert_eq!(
        of(false, true)[0],
        " \u{2713} Lab \u{b7} echo \u{b7} 2 calls"
    );
}

#[test]
fn a_run_that_goes_on_is_one_row_with_every_call_in_its_number() {
    let mut calls: Vec<ToolCell> = (1..=5).map(echo).collect();
    calls[4].status = ToolStatus::Running;
    calls[4].result = None;
    let live = draw(&cells(calls), Some(0..5), true, Compact, 60);
    assert_eq!(live, [" \u{2026} Lab \u{b7} echo \u{b7} 5 calls"]);
}

#[test]
fn a_strange_or_long_name_stays_on_one_row_and_never_cuts_the_number() {
    let names = [
        format!("Lab \u{b7} {}", "very ".repeat(60)),
        "\u{6f22}\u{5b57}".repeat(60),
        "Lab\u{1b}[31m \u{b7} e\u{7}cho\nnext\r\u{202e}back\u{9b}2J".to_owned(),
        "   ".to_owned(),
    ];
    for name in &names {
        let calls = cells((1..=137).map(|id| named(id, name)));
        for width in [1, 3, 8, 11, 12, 20, 60, 120] {
            for open in [None, Some(0..137)] {
                let drawn = draw(&calls, open, true, Compact, width);
                assert_eq!(drawn.len(), 1, "{width}: {drawn:?}");
                assert!(drawn[0].width() <= usize::from(width), "{width}: {drawn:?}");
                assert!(
                    !drawn[0].chars().any(|c| c.is_control() || c == '\u{202e}'),
                    "{drawn:?}"
                );
                if width >= 12 {
                    assert!(drawn[0].ends_with("137 calls"), "{width}: {drawn:?}");
                }
            }
        }
    }
}

#[test]
fn a_receipt_never_claims_that_the_tool_only_read() {
    let calls = cells((1..=3).map(echo));
    for open in [None, Some(0..3)] {
        let drawn = draw(&calls, open, true, Compact, 120).concat();
        for word in ["Read", "Explor", "read"] {
            assert!(!drawn.contains(word), "{drawn}");
        }
    }
}

#[test]
fn quiet_and_off_count_these_calls_as_they_always_did() {
    let calls = cells((1..=4).map(echo));
    let quiet = draw(&calls, None, true, Quiet, 80);
    assert_eq!(quiet, [" 4 tools succeeded"]);
    assert!(draw(&calls, None, true, Off, 80).is_empty());
}
