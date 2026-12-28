//! Tool cell rows. Issue 221. Expected rows are written out by hand.

use std::time::{Duration, Instant};

use ratatui::style::{Color, Modifier};
use ratatui::text::Line;
use serde_json::json;
use talaria_core::session::{Cell, CellId, ToolCell, ToolProgress, ToolStatus};
use talaria_tui::history::{CellLines, PlainCellLines};
use talaria_tui::live::LiveSection;
use talaria_tui::tool_cell::{
    Detail, DraftingLine, ToolCellLines, ToolClock, ToolRenderOptions, ToolTheme, tool_lines,
};
use unicode_width::UnicodeWidthStr;

fn cell(name: &str, status: ToolStatus) -> ToolCell {
    ToolCell {
        id: CellId::new(1),
        tool_id: "call-1".to_string(),
        name: name.to_string(),
        context: None,
        args: None,
        labels: Vec::new(),
        status,
        progress: None,
        summary: None,
        result: None,
        diff: None,
        duration_s: None,
        folder: None,
        approval_origin: None,
    }
}

fn options(width: u16) -> ToolRenderOptions {
    ToolRenderOptions {
        width,
        theme: ToolTheme::default(),
        color: true,
        detail: Detail::Compact,
        expand_hint: None,
        elapsed: None,
    }
}

fn row(line: &Line<'_>) -> String {
    line.spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect()
}

fn rows(lines: &[Line<'_>]) -> Vec<String> {
    lines.iter().map(row).collect()
}

#[test]
fn turn_receipt_is_one_muted_line_and_drops_tokens_first_in_both_renderers() {
    use crate::view_colours_support::{full_file, resolve};
    use talaria_core::session::{NoticeCell, NoticeKind};
    use talaria_tui::pager::{Details, PagerCellLines};
    use talaria_tui::theme::cells::ThemedCells;

    let short = "interrupted · 123m 45s · 1234 tools · 456 files edited +12345 -67890";
    let full = format!("{short} · 123456789 tok");
    let cell = Cell::Notice(NoticeCell {
        id: CellId::new(1),
        kind: NoticeKind::TurnReceipt,
        text: full.clone(),
        detail: None,
        body: None,
        refusal: false,
    });
    let resolved = resolve(Some(&full_file()));
    let theme = &resolved.theme;
    let inline = ThemedCells {
        theme,
        transcript_key: Some("Ctrl+O"),
    };
    let check = |renderer: &dyn CellLines| {
        assert_eq!(rows(&renderer.lines(&cell, 120)), [full.as_str()]);
        let lines = renderer.lines(&cell, 80);
        assert_eq!(rows(&lines), [short]);
        assert_eq!(lines[0].style.fg, resolved.elements["transcript.notice"].fg);
        assert!(lines[0].style.fg.is_some() && lines[0].style.bg.is_none());
        for width in [1, 12, 39, 60] {
            let narrow = renderer.lines(&cell, width);
            assert_eq!(narrow.len(), 1);
            assert!(narrow[0].width() <= usize::from(width));
            assert!(!row(&narrow[0]).contains("tok"));
        }
    };
    check(&inline);
    for details in [Details::Compact, Details::Expanded] {
        let pager = PagerCellLines {
            details,
            markdown: Default::default(),
            theme: theme.views.pager_theme(),
            other: &PlainCellLines,
        }
        .with_theme(&theme.views);
        check(&pager);
    }
}

mod verbosity {
    use super::*;
    use talaria_core::layout::ToolVerbosity::{self, *};
    use talaria_core::session::{ApprovalsOffSource, ToolApprovalOrigin};
    use talaria_tui::tool_cell::{ApprovalDisplay, FoldPlan};

    fn render(mode: ToolVerbosity, approvals: ApprovalDisplay, cells: &[Cell]) -> Vec<String> {
        let mut opts = options(100);
        opts.expand_hint = Some("Ctrl+O to view".into());
        let mut tools = ToolCellLines::new(Box::new(PlainCellLines), opts).in_conversation();
        tools.set_display(mode, approvals);
        let plan = FoldPlan::for_display(cells, None, true, &tools);
        cells
            .iter()
            .flat_map(|cell| {
                let lines = plan
                    .lines(cell, 100, &tools)
                    .unwrap_or_else(|| tools.lines(cell, 100));
                rows(&lines)
            })
            .collect()
    }

    fn call(id: u64, name: &str) -> ToolCell {
        let mut tool = cell(name, ToolStatus::Succeeded);
        tool.args = Some(json!({"command":"echo test", "code":"print(1)"}));
        tool.id = CellId::new(id);
        tool.result =
            Some(json!({"output":"out 1\nout 2\nout 3\nlast line","exit_code":0}).to_string());
        tool
    }

    #[test]
    fn verbosity_groups_successes_only_and_preserves_the_complete_transcript() {
        use ApprovalDisplay::*;
        let batch = [
            Cell::Tool(call(1, "terminal")),
            Cell::Tool(call(2, "execute_code")),
        ];
        let preview = render(Full, On, &batch).join("\n");
        assert_eq!(preview.matches("out 1").count(), 2);
        assert!(!preview.contains("last line"));
        let headers = render(Compact, On, &batch);
        assert_eq!(headers.len(), 2);
        assert!(headers[0].contains("Shell") && headers[1].contains("Code"));
        assert!(!headers.join("").contains("out 1"));
        for (mode, approvals, description) in [
            (Quiet, On, "2 tools succeeded"),
            (Off, Unknown, "2 tools succeeded"),
            (Off, Bypassed, "2 tools auto-approved"),
            (Off, SessionVisible, "2 tools auto-approved"),
        ] {
            let lines = render(mode, approvals, &batch);
            assert_eq!(lines.len(), 1, "{lines:?}");
            assert!(
                lines[0].contains(description) && lines[0].contains("Ctrl+O"),
                "{lines:?}"
            );
        }
        assert!(render(Off, On, &batch).is_empty());
        let mut opts = options(100);
        opts.detail = Detail::Full;
        let mut pager = ToolCellLines::new(Box::new(PlainCellLines), opts);
        pager.set_display(Off, On);
        assert!(
            rows(&pager.lines(&batch[0], 100))
                .join("")
                .contains("last line")
        );
    }

    #[test]
    fn nonzero_shell_and_code_exits_keep_the_error_preview_without_an_error_flag() {
        for (name, code, message) in [
            ("terminal", 101, "error[E0425]: cannot find value"),
            ("execute_code", 3, "ValueError: invalid field"),
        ] {
            let mut tool = call(1, name);
            tool.result = Some(json!({"exit_code":code,"output":message}).to_string());
            for mode in [Compact, Quiet, Off, Full] {
                let text =
                    render(mode, ApprovalDisplay::On, &[Cell::Tool(tool.clone())]).join("\n");
                assert!(text.contains(message), "{name} {mode:?}: {text}");
                assert!(
                    text.contains(&format!("exit {code}")),
                    "{name} {mode:?}: {text}"
                );
                assert!(!text.contains("succeeded"), "{name} {mode:?}: {text}");
            }
        }
    }

    #[test]
    fn plain_text_terminal_timeout_keeps_its_error_preview() {
        let message = "Error executing tool terminal: timed out after 300.0s";
        let mut tool = call(1, "terminal");
        tool.result = Some(message.into());
        let cells = [Cell::Tool(tool)];
        for mode in [Compact, Quiet, Off, Full] {
            let text = render(mode, ApprovalDisplay::On, &cells).join("\n");
            assert!(
                text.contains(message) && text.contains('✗'),
                "{mode:?}: {text}"
            );
            assert!(!text.contains("succeeded"), "{mode:?}: {text}");
        }
    }

    #[test]
    fn result_errors_break_read_runs_and_are_never_counted_or_hidden() {
        let timeout = "Error executing tool 'read_file': timed out after 420.0s";
        for (name, body, message) in [
            ("read_file", timeout.to_owned(), timeout),
            (
                "read_file",
                json!({"error":"File not found: /tmp/missing.txt"}).to_string(),
                "File not found: /tmp/missing.txt",
            ),
            (
                "patch",
                json!({"success":false,"error":"Could not find the old string"}).to_string(),
                "Could not find the old string",
            ),
        ] {
            let mut tool = call(2, name);
            tool.result = Some(body);
            let cells = [
                Cell::Tool(call(1, "read_file")),
                Cell::Tool(tool),
                Cell::Tool(call(3, "read_file")),
            ];
            for mode in [Compact, Quiet, Off, Full] {
                let text = render(mode, ApprovalDisplay::On, &cells).join("\n");
                assert!(
                    text.contains(message) && text.contains('✗'),
                    "{name} {mode:?}: {text}"
                );
                assert!(!text.contains("Explored"), "{name} {mode:?}: {text}");
                if mode == Quiet {
                    assert_eq!(text.matches("1 tool succeeded").count(), 2, "{text}");
                }
                if mode == Off {
                    assert!(!text.contains("succeeded"), "{text}");
                }
            }
        }
    }

    #[test]
    fn verbosity_keeps_failures_rules_running_calls_and_questions_between_counts() {
        let mut failed = call(2, "terminal");
        failed.status = ToolStatus::Failed;
        failed.result = Some(json!({"exit_code":2,"output":"syntax error"}).to_string());
        let mut rule = call(3, "terminal");
        rule.result = Some(json!({"approval":"Approved by saved rule xyz"}).to_string());
        let mut running = call(4, "execute_code");
        running.status = ToolStatus::Running;
        let batch = [
            Cell::Tool(call(1, "read_file")),
            Cell::Tool(failed),
            Cell::Tool(rule),
            Cell::Tool(running),
            Cell::Tool(call(5, "clarify")),
            Cell::Tool(call(6, "terminal")),
        ];
        for mode in [Compact, Full, Quiet, Off] {
            let output = render(mode, ApprovalDisplay::On, &batch).join("\n");
            for required in ["✗", "syntax error", "saved rule xyz", "Code", "Question"] {
                assert!(output.contains(required), "{mode:?} {required}: {output}");
            }
            if mode == Quiet {
                assert_eq!(output.matches("1 tool succeeded").count(), 2, "{output}");
            }
        }
    }

    #[test]
    fn verbosity_never_loses_a_session_trace_or_hides_a_profile_or_wire_note() {
        use ApprovalDisplay::*;
        let mut tool = call(1, "terminal");
        for source in [
            ApprovalsOffSource::Session,
            ApprovalsOffSource::Profile,
            ApprovalsOffSource::ProfileAndSession,
        ] {
            tool.approval_origin = Some(ToolApprovalOrigin::ConfirmedApprovalsOff(source));
            let batch = [Cell::Tool(tool.clone())];
            for mode in [Full, Compact, Quiet, Off] {
                for approvals in [On, Unknown, Bypassed, SessionVisible] {
                    let output = render(mode, approvals, &batch).join("\n");
                    let covered =
                        approvals == SessionVisible && source == ApprovalsOffSource::Session;
                    assert_eq!(
                        output.contains(source.provenance_line()),
                        !covered,
                        "{mode:?} {approvals:?} {output}"
                    );
                    if mode == Off
                        && matches!(approvals, Bypassed | SessionVisible)
                        && source == ApprovalsOffSource::Session
                    {
                        assert!(
                            output.contains("1 tool auto-approved") && output.contains("Ctrl+O"),
                            "{output}"
                        );
                    }
                }
            }
            let mut opts = options(100);
            opts.detail = Detail::Full;
            assert!(
                rows(&tool_lines(&tool, &opts))
                    .join("")
                    .contains(source.provenance_line())
            );
        }
        tool.approval_origin = Some(ToolApprovalOrigin::ConfirmedApprovalsOff(
            ApprovalsOffSource::Session,
        ));
        tool.result = Some(json!({"approval":"Approvals off (this session)"}).to_string());
        for mode in [Full, Compact, Quiet, Off] {
            assert!(
                render(mode, SessionVisible, &[Cell::Tool(tool.clone())])
                    .join("")
                    .contains("Approvals off (this session)")
            );
        }
    }

    #[test]
    fn off_keeps_the_transcript_key_and_inline_warning_in_a_narrow_split() {
        let mut opts = options(22);
        opts.expand_hint = Some("Ctrl+O to view".into());
        let mut tools = ToolCellLines::new(Box::new(PlainCellLines), opts).in_conversation();
        tools.set_display(Off, ApprovalDisplay::Bypassed);
        let mut tool = call(1, "terminal");
        tool.approval_origin = Some(ToolApprovalOrigin::ConfirmedApprovalsOff(
            ApprovalsOffSource::Session,
        ));
        let lines = rows(&tools.lines(&Cell::Tool(tool), 22));
        assert!(
            lines[0].contains("1 auto") && lines[0].contains("Ctrl+O"),
            "{lines:?}"
        );
        assert!(
            lines[1..]
                .join(" ")
                .contains("Approvals off (this session)"),
            "{lines:?}"
        );
    }

    #[test]
    fn conversation_checks_the_actual_approvals_piece_at_every_width() {
        use ratatui::{buffer::Buffer, layout::Rect};
        use talaria_tui::status::{
            ApprovalsSegment, StatusInputs, StatusPalette, StatusSection, Tone,
        };
        let text = "approvals: off (this session)";
        let inputs = StatusInputs {
            approvals: Some(ApprovalsSegment {
                text: text.into(),
                tone: Tone::Warning,
            }),
            model: Some("model-with-a-long-name".into()),
            ..Default::default()
        };
        let palette = StatusPalette::default();
        let section = StatusSection::new(&inputs, None, &palette).in_conversation();
        for width in 1..=120 {
            let area = Rect::new(0, 0, width, 1);
            let mut buf = Buffer::empty(area);
            section.render_into(area, &mut buf);
            let shown: String = buf.content.iter().map(|c| c.symbol()).collect();
            assert_eq!(
                section.shows_approvals(width),
                shown.contains(text),
                "{width}: {shown}"
            );
        }
        assert!(!section.shows_approvals(20));
        assert!(section.shows_approvals(120));
    }
}

fn assert_refusal(name: &str, result: serde_json::Value) {
    let mut call = cell(name, ToolStatus::Failed);
    call.args = Some(json!({"command":"run check","code":"check()"}));
    call.result = Some(result.to_string());
    for width in [80, 160] {
        let lines = rows(&tool_lines(&call, &options(width)));
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains('✗'), "{lines:?}");
        assert_eq!(
            lines[0].matches("Commande refusée.").count(),
            1,
            "{lines:?}"
        );
        assert!(!lines[0].contains("exit"), "{lines:?}");
    }
}

#[test]
fn receipt_blocked_command_shows_only_the_sentence() {
    assert_refusal(
        "terminal",
        json!({"status":"blocked","exit_code":4,
        "user_summary":"Commande refusée.","output":"internal reason"}),
    );
}

#[test]
fn receipt_negative_one_with_a_summary_shows_only_the_sentence() {
    assert_refusal(
        "terminal",
        json!({"exit_code":-1,"user_summary":"Commande refusée."}),
    );
}

#[test]
fn receipt_code_execution_error_without_an_exit_shows_only_the_sentence() {
    assert_refusal(
        "execute_code",
        json!({"status":"error","user_summary":"Commande refusée.",
        "error":"execution was stopped"}),
    );
}

#[test]
fn receipt_keeps_real_failures_and_the_approval_reason() {
    let mut call = cell("terminal", ToolStatus::Failed);
    call.result = Some(json!({"exit_code":-9}).to_string());
    assert!(row(&tool_lines(&call, &options(80))[0]).contains("exit -9"));
    let reason = "Command required approval (fixture) and was approved by the user";
    call.result =
        Some(json!({"exit_code":1,"user_summary":"Tests failed.","approval":reason}).to_string());
    let lines = rows(&tool_lines(&call, &options(80)));
    assert!(lines[0].contains("exit 1: Tests failed."), "{lines:?}");
    assert!(lines[1].contains("Approved by user"), "{lines:?}");
}

#[test]
fn receipt_renderer_uses_the_supplied_home_for_outside_paths() {
    let mut call = cell("read_file", ToolStatus::Succeeded);
    call.args = Some(json!({"path":"/home/reader/other/notes.txt"}));
    let renderer = ToolCellLines::new(Box::new(PlainCellLines), options(80))
        .with_home(Some("/home/reader".into()))
        .in_conversation();
    let lines = renderer.lines(&Cell::Tool(call), 80);
    assert!(row(&lines[0]).contains("Read(~/other/notes.txt)"));
}

#[test]
fn receipt_has_one_result_fact_at_both_widths() {
    for width in [80, 160] {
        for (name, result, fact) in [
            ("read_file", json!({"content":"one\ntwo\n"}), "2 lines"),
            ("search_files", json!({"total_count":0}), "no matches"),
            ("patch", json!({"content":"one\ntwo\n"}), "+1 -1"),
            ("terminal", json!({"exit_code":2}), "exit 2"),
        ] {
            let mut call = cell(name, ToolStatus::Succeeded);
            call.result = Some(result.to_string());
            call.summary = Some("duplicate fact".into());
            if name == "patch" {
                call.diff = Some(INLINE.to_string());
            }
            let first = row(&tool_lines(&call, &options(width))[0]);
            assert_eq!(first.matches(fact).count(), 1, "{first}");
            assert!(!first.contains("duplicate fact"), "{first}");
        }
    }
}

#[test]
fn receipt_drops_the_fact_before_shortening_a_path_at_eighty_columns() {
    let path = format!("src/{}/notes.txt", "a".repeat(53));
    for name in ["read_file", "patch"] {
        let mut call = cell(name, ToolStatus::Succeeded);
        call.args = Some(json!({"path":path}));
        call.result = Some(json!({"content":"a\nb\n"}).to_string());
        let fact = if name == "patch" {
            call.diff = Some(INLINE.into());
            "+1 -1"
        } else {
            "2 lines"
        };
        let wide = row(&tool_lines(&call, &options(160))[0]);
        assert!(wide.contains(fact), "{wide}");
        let narrow = row(&tool_lines(&call, &options(80))[0]);
        assert!(narrow.contains(&path) && narrow.contains('✓'), "{narrow}");
        assert!(!narrow.contains(fact), "{narrow}");
        assert!(narrow.width() <= 80);
    }
}

#[test]
fn compact_receipt_wraps_all_provenance_in_its_theme_color_at_sixty_columns() {
    use talaria_tui::theme::{
        ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource, TerminalColors,
        ThemeInputs, resolve_with_theme_file,
    };
    let file = talaria_app::theme_file::parse(
        "schema = 1\nextends = 'dark'\n[elements.\"tool.provenance\"]\nfg = '#59efc9'\n",
    )
    .expect("tool.provenance is a public theme element");
    let inputs = ThemeInputs {
        skin: None,
        skipped: &[],
        follow_hermes_skin: false,
        polarity: (Polarity::Dark, PolaritySource::Config),
        depth: (ColorDepth::TrueColor, DepthSource::Config),
        motion: (Motion::Full, MotionSource::Default),
        terminal: TerminalColors::default(),
    };
    let mut opts = options(60);
    opts.theme = resolve_with_theme_file(&inputs, Some(&file)).theme.tool;
    let render = ToolCellLines::new(Box::new(PlainCellLines), opts).in_conversation();
    let note = "Future gateway policy reviewed this example command under the extended verification policy for this session";
    let mut tool = cell("terminal", ToolStatus::Succeeded);
    tool.result = Some(json!({"output": "ordinary output", "approval": note}).to_string());
    let lines = render.lines(&Cell::Tool(tool), 60);
    let mut colored = Vec::new();
    for line in &lines {
        assert!(line.width() <= 60, "{line}");
        let text: String = line
            .spans
            .iter()
            .filter(|span| line.style.patch(span.style).fg == Some(Color::Rgb(89, 239, 201)))
            .map(|span| span.content.as_ref())
            .collect();
        if !text.trim().is_empty() {
            colored.push(text);
        }
    }
    assert!(colored.len() >= 2, "{lines:?}");
    let text = colored
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(text.contains(note), "{text}");
    assert!(
        !text.contains("ordinary output") && !text.contains("Shell"),
        "{text}"
    );
}

/// The inner document is longer than 65,536 characters. The outer result keeps 32,768.
fn hermes_cut() -> (String, String) {
    let mut inner = String::from("{\"output\": \"");
    let mut number = 1u32;
    while inner.len() <= 65_536 {
        inner.push_str(&number.to_string());
        inner.push_str("\\n");
        number += 1;
    }
    inner.push_str("\", \"exit_code\": 0, \"error\": null}");
    let kept: String = inner.chars().take(32_768).collect();
    let outer = serde_json::to_string(&json!({"output": &kept, "truncated": true})).unwrap();
    (outer, kept)
}

fn cut_lines(kept: &str) -> usize {
    let rest = kept
        .strip_prefix("{\"output\": \"")
        .expect("the kept text starts at the output key");
    let rest = rest.strip_suffix('\\').unwrap_or(rest);
    let escapes = rest.matches("\\n").count();
    let after = rest
        .rsplit_once("\\n")
        .map(|(_, tail)| tail)
        .unwrap_or(rest);
    escapes + usize::from(!after.is_empty())
}

const INLINE: &str = "\
  ┊ review diff
a/notes.txt → b/notes.txt
@@ -1,2 +1,2 @@
 alpha
-beta
+gamma
";

#[test]
fn running_header_with_elapsed_and_progress() {
    // synthetic: name and context. source: contract schema ToolProgressPayload
    let mut tool = cell("mcp_indexer_build", ToolStatus::Running);
    tool.context = Some("src".to_string());
    tool.progress = Some(ToolProgress {
        progress: 42.0,
        total: Some(100.0),
        percent: Some(42),
        message: Some("indexing".to_string()),
    });
    for (seconds, header) in [
        (
            3.2,
            "⏺ Mcp indexer build(src)  … running 3s · 42% · indexing",
        ),
        (
            3.9,
            "⏺ Mcp indexer build(src)  … running 3s · 42% · indexing",
        ),
        (0.4, "⏺ Mcp indexer build(src)  … running · 42% · indexing"),
    ] {
        let mut opts = options(100);
        opts.elapsed = Some(Duration::from_secs_f64(seconds));
        let lines = tool_lines(&tool, &opts);
        assert_eq!(row(&lines[0]), header);
    }
}

#[test]
fn conversation_tools_put_the_outcome_in_the_gutter() {
    let render = ToolCellLines::new(Box::new(PlainCellLines), options(76)).in_conversation();
    for (status, mark) in [
        (ToolStatus::Running, '…'),
        (ToolStatus::Succeeded, '✓'),
        (ToolStatus::Failed, '✗'),
    ] {
        let tool = Cell::Tool(cell("terminal", status));
        for width in [18, 76] {
            let output = render.lines(&tool, width);
            let header = row(&output[0]);
            assert!(header.starts_with(&format!(" {mark} Shell")), "{header}");
            assert_eq!(header.chars().filter(|ch| *ch == mark).count(), 1);
            assert!(output.iter().all(|line| line.width() <= usize::from(width)));
        }
    }
}

#[test]
fn succeeded_shell_preview_and_more_line_with_and_without_hint() {
    // synthetic: ten numbered lines
    let mut tool = cell("terminal", ToolStatus::Succeeded);
    tool.args = Some(json!({"command": "seq 1 10"}));
    tool.duration_s = Some(0.1);
    tool.result = Some(
        json!({"output": "1\n2\n3\n4\n5\n6\n7\n8\n9\n10", "exit_code": 0, "error": null})
            .to_string(),
    );
    let mut hinted = options(100);
    hinted.expand_hint = Some("Ctrl+O to view".to_string());
    let lines = tool_lines(&tool, &hinted);
    assert_eq!(
        rows(&lines),
        vec![
            "⏺ Shell(seq 1 10)  ✓ · 0.1s".to_string(),
            "  ⎿  1".to_string(),
            "     2".to_string(),
            "     3".to_string(),
            "     … +7 lines (Ctrl+O to view)".to_string(),
        ]
    );
    let plain = tool_lines(&tool, &options(100));
    assert_eq!(row(plain.last().unwrap()), "     … +7 lines");

    tool.result = Some(json!({"output": "", "exit_code": 0, "error": null}).to_string());
    let empty = tool_lines(&tool, &options(100));
    assert_eq!(row(&empty[1]), "  ⎿  (no output)");

    let (outer, kept) = hermes_cut();
    tool.result = Some(outer);
    let cut = tool_lines(&tool, &options(100));
    let hidden = cut_lines(&kept).saturating_sub(3);
    assert_eq!(row(&cut[1]), "  ⎿  1");
    assert_eq!(row(&cut[2]), "     2");
    assert_eq!(row(&cut[3]), "     3");
    assert_eq!(
        row(cut.last().unwrap()),
        format!("     … +{hidden} lines (cut by Hermes at 32,768 characters)")
    );
}

#[test]
fn failed_shell_output_rows() {
    // synthetic: twelve output lines on the terminal failure shape
    let mut tool = cell("terminal", ToolStatus::Failed);
    tool.args = Some(json!({"command": "pytest -q"}));
    tool.duration_s = Some(0.1);
    let output = (1..=12)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    tool.result = Some(json!({"output": output, "exit_code": 1, "error": null}).to_string());
    let lines = tool_lines(&tool, &options(100));
    assert_eq!(row(&lines[0]), "⏺ Shell(pytest -q)  ✗ exit 1 · 0.1s");
    assert!(
        lines[0]
            .spans
            .iter()
            .any(|span| span.style.fg == Some(Color::Red))
    );
    assert_eq!(
        rows(&lines[1..]),
        vec![
            "  ⎿  1".to_string(),
            "     2".to_string(),
            "     3".to_string(),
            "     4".to_string(),
            "     5".to_string(),
            "     6".to_string(),
            "     … +6 lines".to_string(),
        ]
    );

    tool.result = Some(
        json!({"output": "", "exit_code": -1, "error": "Failed to execute command: boom"})
            .to_string(),
    );
    let launch = tool_lines(&tool, &options(100));
    assert_eq!(
        row(&launch[0]),
        "⏺ Shell(pytest -q)  ✗ exit -1: Failed to execute command: boom · 0.1s"
    );
    assert_eq!(row(&launch[1]), "  ⎿  Failed to execute command: boom");
    assert!(
        launch[1]
            .spans
            .iter()
            .any(|span| span.style.fg == Some(Color::Red))
    );
}

#[test]
fn other_tool_failure_shows_detail_rows() {
    // synthetic: an eight-line error
    let mut tool = cell("read_file", ToolStatus::Failed);
    tool.context = Some("notes.txt".to_string());
    tool.result =
        Some(json!({"success": false, "error": "e1\ne2\ne3\ne4\ne5\ne6\ne7\ne8"}).to_string());
    let lines = tool_lines(&tool, &options(100));
    assert_eq!(row(&lines[0]), "⏺ Read(notes.txt)  ✗ e1");
    assert_eq!(
        rows(&lines[1..]),
        [
            "  ⎿  e1",
            "     e2",
            "     e3",
            "     e4",
            "     e5",
            "     e6",
            "     … +2 lines"
        ]
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>()
    );
    assert!(
        lines[1]
            .spans
            .iter()
            .any(|span| span.style.fg == Some(Color::Red))
    );
}

#[test]
fn edit_cell_numbered_coloured_diff() {
    let mut tool = cell("patch", ToolStatus::Succeeded);
    tool.context = Some("notes.txt".to_string());
    tool.duration_s = Some(0.1);
    tool.diff = Some(INLINE.to_string());
    let lines = tool_lines(&tool, &options(100));
    assert_eq!(row(&lines[0]), "⏺ Edit notes.txt  ✓ +1 -1 · 0.1s");
    assert!(rows(&lines).contains(&"    1   alpha".to_string()));
    let removed = lines
        .iter()
        .find(|line| row(line).contains("2 - beta"))
        .expect("removed");
    let added = lines
        .iter()
        .find(|line| row(line).contains("2 + gamma"))
        .expect("added");
    assert_eq!(row(removed), "    2 - beta");
    assert_eq!(row(added), "    2 + gamma");
    assert!(
        removed
            .spans
            .iter()
            .any(|span| span.style.fg == Some(Color::Red))
    );
    assert!(
        added
            .spans
            .iter()
            .any(|span| span.style.fg == Some(Color::Green))
    );
    let context = lines
        .iter()
        .find(|line| row(line) == "    1   alpha")
        .expect("context");
    assert!(context.spans.iter().all(|span| span.style.fg.is_none()));
}

/// source: synthetic, a one-word edit as Hermes's inline diff renders it
const ONE_WORD: &str = "\
a/calc.rs → b/calc.rs
@@ -3,3 +3,3 @@
 let count = items.len();
-let total = count + 1;
+let total = count + 2;
 total
";

/// A patch cell that carries `diff`.
fn edit(diff: &str) -> ToolCell {
    let mut tool = cell("patch", ToolStatus::Succeeded);
    tool.context = Some("calc.rs".to_string());
    tool.diff = Some(diff.to_string());
    tool
}

/// The text of the spans of the row holding `needle` that pass `keep`.
fn spans_of<'a>(
    lines: &'a [Line<'_>],
    needle: &str,
    keep: impl Fn(&ratatui::style::Style) -> bool,
) -> Vec<&'a str> {
    let line = lines
        .iter()
        .find(|line| row(line).contains(needle))
        .unwrap_or_else(|| panic!("no row holds {needle:?}: {:?}", rows(lines)));
    line.spans
        .iter()
        .filter(|span| keep(&span.style))
        .map(|span| span.content.as_ref())
        .collect()
}

fn bold(style: &ratatui::style::Style) -> bool {
    style.add_modifier.contains(Modifier::BOLD)
}

/// Every cell the rows paint, drawn as the terminal module draws them.
fn painted(lines: &[Line<'_>], width: u16) -> ratatui::buffer::Buffer {
    let area = ratatui::layout::Rect::new(0, 0, width, u16::try_from(lines.len()).unwrap());
    let mut buffer = ratatui::buffer::Buffer::empty(area);
    for (y, line) in lines.iter().enumerate() {
        buffer.set_line(0, u16::try_from(y).unwrap(), line, width);
    }
    buffer
}

/// No row, span or painted cell of an inline diff has a background.
fn assert_no_background(lines: &[Line<'_>], width: u16) {
    for line in lines {
        assert_eq!(line.style.bg, None, "{}", row(line));
        for span in &line.spans {
            assert_eq!(span.style.bg, None, "{:?} in {}", span.content, row(line));
        }
    }
    let buffer = painted(lines, width);
    for (index, cell) in buffer.content.iter().enumerate() {
        assert_eq!(cell.bg, Color::Reset, "cell {index} of {:?}", rows(lines));
    }
}

fn written(path: &str, source: &[&str]) -> ToolCell {
    let mut tool = cell("write_file", ToolStatus::Succeeded);
    tool.context = Some(path.into());
    let mut diff = format!("/dev/null → b/{path}\n@@ -0,0 +1,{} @@\n", source.len());
    for line in source {
        diff.push('+');
        diff.push_str(line);
        diff.push('\n');
    }
    tool.diff = Some(diff);
    tool
}

#[test]
fn write_preview_numbers_and_highlights_only_twelve_compact_rows() {
    use crate::view_colours_support as views;
    use talaria_app::theme_file::{ColorValue, StyleFields};

    views::warm_syntax();
    let mut file = views::full_file();
    for (index, token) in [
        "code.text",
        "code.line_number",
        "code.syntax.string",
        "code.syntax.keyword",
    ]
    .into_iter()
    .enumerate()
    {
        file.elements.insert(
            token.into(),
            StyleFields {
                fg: Some(ColorValue::Rgb(192, 184, index as u8)),
                bg: Some(ColorValue::Rgb(7, 8, 9)),
                ..StyleFields::default()
            },
        );
    }
    let resolved = views::resolve(Some(&file));
    let mut opts = options(80);
    opts.theme = resolved.theme.tool;
    assert_eq!(opts.theme.code.text.fg, resolved.elements["code.text"].fg);
    assert_eq!(
        opts.theme.code.line_number.fg,
        resolved.elements["code.line_number"].fg
    );
    opts.expand_hint = Some("Ctrl+O to view".into());
    for (name, source, needle, token) in [
        (
            "plan.json",
            r#"  "name": "platform","#,
            "platform",
            "code.syntax.string",
        ),
        (
            "plan.json.tmp",
            r#"  "name": "platform","#,
            "platform",
            "code.syntax.string",
        ),
        ("main.rs", "fn build() {}", "fn", "code.syntax.keyword"),
        ("file.unknown_ext", "fn build() {}", "fn", "code.text"),
    ] {
        let mut contents = [source; 78];
        if name.contains(".json") {
            contents[0] = "{";
            contents[77] = "}";
        }
        let tool = written(name, &contents);
        let lines = tool_lines(&tool, &opts);
        assert!(row(&lines[0]).contains("+78 -0"));
        assert_eq!(lines.len(), 14, "{name}: {:?}", rows(&lines));
        for (index, line) in lines[1..13].iter().enumerate() {
            assert_eq!(
                row(line),
                format!("    {:>2} {}", index + 1, contents[index])
            );
        }
        assert_eq!(row(&lines[13]), "    … +66 more lines (Ctrl+O to view)");
        assert_no_background(&lines, opts.width);
        let buffer = painted(&lines, opts.width);
        assert_eq!(
            buffer[(5, 1)].fg,
            resolved.elements["code.line_number"].fg.unwrap()
        );
        assert_eq!(
            views::at_text(&buffer, needle).fg,
            resolved.elements[token].fg.unwrap(),
            "{name}"
        );
    }
}

#[test]
fn write_preview_recognizes_source_extensions_and_keeps_multiline_state() {
    use crate::view_colours_support as views;
    views::warm_syntax();
    let resolved = views::resolve(None);
    let mut opts = options(80);
    opts.theme = resolved.theme.tool;
    for (path, source, needle, token) in [
        (
            "app.js",
            "const greeting = 'hello';",
            "hello",
            "code.syntax.string",
        ),
        (
            "file.toml",
            "name = \"hello\"",
            "hello",
            "code.syntax.string",
        ),
        ("notes.md", "# Heading", "Heading", "code.text"),
        ("app.py", "print(123)", "123", "code.syntax.number"),
        ("app.sh", "echo \"hello\"", "hello", "code.syntax.string"),
    ] {
        let lines = tool_lines(&written(path, &[source]), &opts);
        let buffer = painted(&lines, opts.width);
        assert_eq!(
            views::at_text(&buffer, needle).fg,
            resolved.elements[token].fg.unwrap(),
            "{path}"
        );
    }
    let lines = tool_lines(&written("main.rs", &["/* first", "inside */"]), &opts);
    assert_eq!(
        views::at_text(&painted(&lines, opts.width), "inside").fg,
        resolved.elements["code.syntax.comment"].fg.unwrap()
    );
}

#[test]
fn write_preview_wraps_at_words_and_counts_hidden_source_lines() {
    use crate::view_colours_support as views;
    views::warm_syntax();
    let resolved = views::resolve(None);
    let mut opts = options(48);
    opts.theme = resolved.theme.tool;
    opts.expand_hint = Some("Ctrl+O to view".into());
    let mut source = ["next"; 78];
    source[0] = r#"{"text": "these changes serve the platform and its makers"}"#;
    let mut tool = written("plan.json", &source);
    tool.diff
        .as_mut()
        .unwrap()
        .push_str("… omitted 9 diff line(s)\n");
    let lines = tool_lines(&tool, &opts);
    let text = rows(&lines);
    assert!(text[0].contains("+78 -0 partial"));
    assert_eq!(text[1], r#"     1 {"text": "these changes serve the"#);
    assert_eq!(text[2], r#"       platform and its makers"}"#);
    assert_eq!(text[12], "    11 next");
    assert_eq!(text[13], "    … +67 more lines (Ctrl+O to view)");
    assert!(text[14].contains("omitted 9 diff"));
    let buffer = painted(&lines, opts.width);
    assert_eq!(
        views::at_text(&buffer, "platform").fg,
        resolved.elements["code.syntax.string"].fg.unwrap()
    );
    assert_no_background(&lines, opts.width);
}

#[test]
fn write_preview_splits_only_oversized_tokens_at_graphemes() {
    for token in ["a".repeat(64), "e\u{301}界".repeat(24)] {
        let tool = written("data.unknown_ext", &[&token]);
        for width in 8..=24 {
            let mut opts = options(width);
            opts.detail = Detail::Full;
            let lines = tool_lines(&tool, &opts);
            assert!(lines.iter().all(|line| line.width() <= usize::from(width)));
            let text = rows(&lines);
            let first = text
                .iter()
                .position(|line| line.starts_with("    1 "))
                .unwrap();
            let pieces = text[first..]
                .iter()
                .map(|line| &line[6..])
                .collect::<Vec<_>>();
            assert!(
                pieces
                    .iter()
                    .all(|s| !s.is_empty() && !s.starts_with('\u{301}'))
            );
            assert_eq!(pieces.concat(), token);
        }
    }
}

#[test]
fn write_preview_full_shows_all_supplied_lines_and_preserves_blank_lines() {
    let mut source = ["let value = 1;"; 78];
    source[1] = "";
    source[77] = "// finished";
    let mut opts = options(80);
    opts.detail = Detail::Full;
    opts.color = false;
    let lines = tool_lines(&written("out.rs", &source), &opts);
    assert_eq!(lines.len(), 79);
    for (index, line) in lines[1..].iter().enumerate() {
        assert_eq!(
            row(line).trim_end(),
            format!("    {:>2} {}", index + 1, source[index]).trim_end()
        );
        assert!(line.spans.iter().all(|span| span.style.fg.is_none()));
    }
    assert_no_background(&lines, opts.width);
}

#[test]
fn write_preview_full_shows_matching_content_once_when_the_gateway_cut_the_diff() {
    let mut tool = written("out.rs", &["fn main() {", "    run();"]);
    tool.diff = Some("a/out.rs → b/out.rs\n@@ -0,0 +1,3 @@\n+fn main() {\n+    run();\n… omitted 1 diff line(s)\n".into());
    tool.args = Some(json!({"path": "out.rs", "content": "fn main() {\n    run();\n}\n"}));
    let mut opts = options(80);
    opts.detail = Detail::Full;
    let lines = rows(&tool_lines(&tool, &opts));
    assert_eq!(
        lines.iter().filter(|line| line.contains("run();")).count(),
        1
    );
    assert!(lines.contains(&"    3 }".to_string()));
    assert!(lines.iter().any(|line| line.contains("omitted 1 diff")));

    tool.args = Some(json!({"path": "out.rs", "content": "unrelated\nsource\nhere\n"}));
    let lines = rows(&tool_lines(&tool, &opts));
    assert!(lines.contains(&"    2     run();".to_string()));
    assert!(!lines.contains(&"    3 here".to_string()));
}

#[test]
fn write_preview_bounds_a_single_generated_line_and_fits_narrow_widths() {
    let generated = "x".repeat(2_000_000);
    let tool = written("data.json", &[&generated]);
    let mut opts = options(48);
    opts.expand_hint = Some("Ctrl+O to view".into());
    let lines = tool_lines(&tool, &opts);
    assert_eq!(lines.len(), 14);
    assert!(row(&lines[13]).contains("Ctrl+O to view"));
    let cluster = format!("e{}", "\u{301}".repeat(100_000));
    let lines = tool_lines(&written("notes.md", &[&cluster]), &opts);
    assert!(lines.iter().all(|line| row(line).len() < 100));
    assert!(row(lines.last().unwrap()).contains("Ctrl+O to view"));
    for width in 1..=12 {
        let lines = tool_lines(&written("a.md", &["界界", "a word"]), &options(width));
        assert!(lines.iter().all(|line| line.width() <= usize::from(width)));
    }
}

#[test]
fn write_preview_distinguishes_diff_metadata_from_hidden_context() {
    let mut tool = cell("write_file", ToolStatus::Succeeded);
    tool.diff = Some("@@ -0,0 +1 @@\n+only\n\\ No newline at end of file\n".into());
    let lines = rows(&tool_lines(&tool, &options(80)));
    assert_eq!(lines[1], "    1 only");
    tool.diff = Some("@@ -1,2 +1,82 @@\n+first\n+second\n… omitted 81 diff line(s)\n".into());
    let lines = rows(&tool_lines(&tool, &options(80)));
    assert_eq!(lines[1], "    1 + first");
    assert!(lines[0].contains("partial"));
}

#[test]
fn write_preview_reaches_the_terminal_without_background_or_control_bytes() {
    use crate::{support, view_colours_support as views};
    use talaria_tui::terminal::{InlineTerminal, RestoreLink};

    if crate::color::run_with_terminal_colors(
        "tool_cells::write_preview_reaches_the_terminal_without_background_or_control_bytes",
    ) {
        return;
    }
    views::warm_syntax();
    let resolved = views::resolve(None);
    let mut opts = options(80);
    opts.theme = resolved.theme.tool;
    let lines = tool_lines(
        &written("main.rs", &["fn run() {}", "// \x1b[2J\u{202e}"]),
        &opts,
    );
    let sink = support::ByteSink::default();
    let mut term = InlineTerminal::new(
        sink.clone(),
        (80, 24),
        4,
        support::probe(true, false, Some((0, 23))),
        RestoreLink::detached(),
    )
    .unwrap();
    term.commit_lines(lines).unwrap();
    let mut parser = vt100::Parser::new(24, 80, 0);
    parser.process(&sink.take());
    let screen = parser.screen();
    let y = screen
        .rows(0, 80)
        .position(|s| s.contains("1 fn run()"))
        .unwrap();
    let keyword = screen.cell(y as u16, 6).unwrap();
    let Some(Color::Rgb(r, g, b)) = resolved.elements["code.syntax.keyword"].fg else {
        panic!("expected a true-colour keyword");
    };
    assert_eq!(keyword.fgcolor(), vt100::Color::Rgb(r, g, b));
    assert!(screen.contents().contains("␛[2J‹U+202E›"));
    for row in 0..24 {
        for column in 0..80 {
            assert_eq!(
                screen.cell(row, column).unwrap().bgcolor(),
                vt100::Color::Default
            );
        }
    }
}

#[test]
fn write_preview_leaves_edits_overwrites_and_context_in_the_diff_renderer() {
    for detail in [Detail::Compact, Detail::Full] {
        let mut opts = options(80);
        opts.detail = detail;
        let mut overwrite = edit(ONE_WORD);
        overwrite.name = "write_file".into();
        let lines = tool_lines(&overwrite, &opts);
        assert_eq!(spans_of(&lines, "4 - let total", bold), ["1"]);
        assert_eq!(spans_of(&lines, "4 + let total", bold), ["2"]);
        let mut context = edit("@@ -1 +1,2 @@\n unchanged\n+inserted\n");
        context.name = "write_file".into();
        let lines = rows(&tool_lines(&context, &opts));
        assert!(lines.contains(&"    1   unchanged".to_string()));
        assert!(lines.contains(&"    2 + inserted".to_string()));
        let patch = edit("@@ -0,0 +1 @@\n+inserted\n");
        assert!(rows(&tool_lines(&patch, &opts)).contains(&"    1 + inserted".to_string()));
    }
}

#[test]
fn an_inline_diff_marks_exactly_the_changed_word_and_paints_no_background() {
    for detail in [Detail::Compact, Detail::Full] {
        let mut opts = options(100);
        opts.detail = detail;
        let lines = tool_lines(&edit(ONE_WORD), &opts);
        assert!(rows(&lines).contains(&"    4 - let total = count + 1;".to_string()));
        assert!(rows(&lines).contains(&"    4 + let total = count + 2;".to_string()));
        assert_eq!(spans_of(&lines, "count + 1;", bold), ["1"]);
        assert_eq!(spans_of(&lines, "count + 2;", bold), ["2"]);
        // The word keeps the row's colour, and the rest of the row keeps its weight.
        let removed = |style: &ratatui::style::Style| style.fg == Some(Color::Red);
        assert_eq!(
            spans_of(&lines, "count + 1;", removed),
            [" - ", "let total = count + ", "1", ";"]
        );
        let added = |style: &ratatui::style::Style| style.fg == Some(Color::Green);
        assert_eq!(
            spans_of(&lines, "count + 2;", added),
            [" + ", "let total = count + ", "2", ";"]
        );
        // Unchanged rows are never marked.
        assert_eq!(spans_of(&lines, "items.len()", bold), [] as [&str; 0]);
        assert_no_background(&lines, 100);
    }
}

#[test]
fn a_theme_with_row_tints_still_paints_no_background_inline() {
    use talaria_app::theme_file::{Base, Chrome, ColorValue, StyleFields, ThemeFile};
    use talaria_tui::theme::{
        ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource, TerminalColors,
        ThemeInputs, resolve_with_theme_file,
    };
    let filled = |r, g, b| StyleFields {
        bg: Some(ColorValue::Rgb(r, g, b)),
        ..StyleFields::default()
    };
    let file = ThemeFile {
        name: None,
        extends: Base::Dark,
        follow_hermes_skin: false,
        palette: Default::default(),
        roles: Default::default(),
        elements: [
            ("diff.added.line", filled(0, 60, 0)),
            ("diff.removed.line", filled(60, 0, 0)),
            ("diff.added.word", filled(0, 120, 0)),
            ("diff.removed.word", filled(120, 0, 0)),
            ("diff.added", filled(0, 30, 0)),
            ("diff.removed", filled(30, 0, 0)),
        ]
        .map(|(token, fields)| (token.to_string(), fields))
        .into(),
        chrome: Chrome::default(),
    };
    let inputs = ThemeInputs {
        skin: None,
        skipped: &[],
        follow_hermes_skin: true,
        polarity: (Polarity::Dark, PolaritySource::Config),
        depth: (ColorDepth::TrueColor, DepthSource::Config),
        motion: (Motion::Full, MotionSource::Default),
        terminal: TerminalColors::default(),
    };
    let resolved = resolve_with_theme_file(&inputs, Some(&file));
    let tints = resolved.theme.views.diff_tints();
    assert_eq!(
        tints.added,
        Some(Color::Rgb(0, 60, 0)),
        "the theme has tints"
    );
    assert_eq!(tints.removed, Some(Color::Rgb(60, 0, 0)));

    for detail in [Detail::Compact, Detail::Full] {
        let mut opts = options(100);
        opts.theme = resolved.theme.tool.clone();
        opts.detail = detail;
        let lines = resolved.tool_lines(&edit(ONE_WORD), &opts);
        assert_eq!(spans_of(&lines, "count + 2;", bold), ["2"]);
        assert_no_background(&lines, 100);
        // The same holds for the rows the history writes into scrollback.
        let renderer = ToolCellLines::new(Box::new(PlainCellLines), opts).in_conversation();
        let lines = renderer.lines(&Cell::Tool(edit(ONE_WORD)), 100);
        assert_no_background(&lines, 100);
    }
}

#[test]
fn rows_without_a_pair_and_rewritten_rows_keep_their_look() {
    // `beta` became `gamma`: the whole row changed, so neither row is marked.
    let lines = tool_lines(&edit(INLINE), &options(100));
    assert_eq!(spans_of(&lines, "- beta", bold), [] as [&str; 0]);
    assert_eq!(spans_of(&lines, "+ gamma", bold), [] as [&str; 0]);
    assert_eq!(
        spans_of(&lines, "- beta", |style| style.fg == Some(Color::Red)),
        [" - ", "beta"]
    );

    // An added row that replaced nothing has no marks, even beside a removed row.
    let lone = "\
a/calc.rs → b/calc.rs
@@ -1,3 +1,4 @@
-let total = count + 1;
 let kept = 1;
+let total = count + 2;
+let extra = 3;
";
    let lines = tool_lines(&edit(lone), &options(100));
    for needle in ["count + 1;", "count + 2;", "extra = 3;"] {
        assert_eq!(spans_of(&lines, needle, bold), [] as [&str; 0], "{needle}");
    }
}

#[test]
fn a_change_in_spacing_is_not_marked_and_does_not_hide_a_changed_word() {
    let spaced = |old: &str, new: &str| {
        format!("a/calc.rs \u{2192} b/calc.rs\n@@ -1 +1 @@\n-{old}\n+{new}\n")
    };
    // Only the spaces moved: no word is bold on either row.
    let lines = tool_lines(&edit(&spaced("a  b c", "a b  c")), &options(100));
    assert!(
        rows(&lines).contains(&"    1 - a  b c".to_string()),
        "{:?}",
        rows(&lines)
    );
    assert_eq!(spans_of(&lines, "- a  b c", bold), [] as [&str; 0]);
    assert_eq!(spans_of(&lines, "+ a b  c", bold), [] as [&str; 0]);
    // The spaces moved and the last word changed: that word is bold, and nothing else.
    let lines = tool_lines(&edit(&spaced("a  b c", "a b  d")), &options(100));
    assert_eq!(spans_of(&lines, "- a  b c", bold), ["c"]);
    assert_eq!(spans_of(&lines, "+ a b  d", bold), ["d"]);
    assert_no_background(&lines, 100);
}

#[test]
fn word_marks_survive_wrapping_cutting_sanitizing_and_colour_off() {
    // A marked word that wraps is marked on both rows, and no row passes the width.
    let wrapped = "\
a/calc.rs → b/calc.rs
@@ -1 +1 @@
-let total = first_long_operand_name + second;
+let total = other_long_operand_name + second;
";
    for width in [16, 24, 30, 100] {
        let lines = tool_lines(&edit(wrapped), &options(width));
        for line in &lines {
            assert!(
                row(line).width() <= usize::from(width),
                "{width}: {}",
                row(line)
            );
        }
        let marked: String = lines
            .iter()
            .skip(1)
            .flat_map(|line| line.spans.iter())
            .filter(|span| bold(&span.style) && span.style.fg == Some(Color::Green))
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(marked, "other_long_operand_name", "at {width} columns");
        assert_no_background(&lines, width);
    }

    // Marks are placed in the text as drawn: a tab is drawn as four spaces.
    let tabbed = "\
a/calc.rs → b/calc.rs
@@ -1 +1 @@
-\tvalue = old_name;
+\tvalue = new_name;
";
    let lines = tool_lines(&edit(tabbed), &options(100));
    assert!(rows(&lines).contains(&"    1 -     value = old_name;".to_string()));
    assert_eq!(spans_of(&lines, "old_name", bold), ["old_name"]);
    assert_eq!(spans_of(&lines, "new_name", bold), ["new_name"]);

    // With colour off the bold word is what is left of the mark.
    let mut plain = options(100);
    plain.color = false;
    let lines = tool_lines(&edit(ONE_WORD), &plain);
    assert_eq!(spans_of(&lines, "count + 2;", bold), ["2"]);
    assert!(
        lines
            .iter()
            .flat_map(|line| line.spans.iter())
            .all(|span| span.style.fg.is_none() && span.style.bg.is_none())
    );

    // A first row too long for the whole allowance is cut with `…` inside the width, also
    // when the cut lands in a marked word: 4 columns of text a row, and the word starts at 157.
    let lead = "word ".repeat(31);
    let long =
        format!("a/calc.rs → b/calc.rs\n@@ -1 +1 @@\n-{lead}x OLD {lead}\n+{lead}x NEW {lead}\n");
    let lines = tool_lines(&edit(&long), &options(12));
    assert_eq!(lines.len(), 1 + 40 + 1, "{:?}", rows(&lines));
    assert_eq!(row(&lines[40]), "         OL\u{2026}");
    assert_eq!(spans_of(&lines[40..41], "OL", bold), ["OL\u{2026}"]);
    for line in &lines {
        assert!(row(line).width() <= 12, "{}", row(line));
    }
}

#[test]
fn multi_hunk_and_multi_file_structure() {
    let text = "\
a/x.py → b/x.py
@@ -1 +1 @@
-a
+b
a/y.py → b/y.py
@@ -5,2 +5,2 @@
 c
-d
+e
… omitted 3 diff line(s) across 1 additional file(s)/section(s)
";
    let mut tool = cell("patch", ToolStatus::Succeeded);
    tool.diff = Some(text.to_string());
    let lines = tool_lines(&tool, &options(100));
    assert!(lines.iter().any(|line| {
        row(line).contains("y.py")
            && line
                .spans
                .iter()
                .any(|span| span.style.add_modifier.contains(Modifier::BOLD))
    }));
    let two = "\
--- a/q.txt
+++ b/q.txt
@@ -1 +1 @@
-a
+b
@@ -3 +3 @@
-c
+d
";
    tool.diff = Some(two.to_string());
    let lines = tool_lines(&tool, &options(100));
    let hunk = lines
        .iter()
        .find(|line| row(line).contains("@@ -3 +3 @@"))
        .expect("second hunk");
    assert!(
        hunk.spans
            .iter()
            .any(|span| span.style.fg == Some(Color::Cyan))
    );
    let note_tool_lines = {
        let mut noted = tool.clone();
        noted.diff = Some(text.to_owned());
        tool_lines(&noted, &options(100))
    };
    let note = note_tool_lines
        .iter()
        .find(|line| row(line).contains("omitted"))
        .expect("note");
    assert!(
        note.spans
            .iter()
            .any(|span| span.style.add_modifier.contains(Modifier::DIM))
    );
}

#[test]
fn diff_capped_at_40_rows_in_compact_full_in_detail() {
    let mut body = String::from("--- a/n.txt\n+++ b/n.txt\n@@ -1,0 +1,100 @@\n");
    for _ in 0..100 {
        body.push_str("+row\n");
    }
    let mut tool = cell("patch", ToolStatus::Succeeded);
    tool.diff = Some(body);
    let lines = tool_lines(&tool, &options(100));
    let diff_rows: Vec<_> = lines
        .iter()
        .filter(|line| row(line).contains("+ row") || row(line).contains("more diff"))
        .cloned()
        .collect();
    assert_eq!(
        diff_rows
            .iter()
            .filter(|line| row(line).contains("+ row"))
            .count(),
        40
    );
    assert_eq!(row(diff_rows.last().unwrap()), "    … +60 more diff lines");
    let mut full = options(100);
    full.detail = Detail::Full;
    let lines = tool_lines(&tool, &full);
    assert_eq!(
        lines
            .iter()
            .filter(|line| row(line).contains("+ row"))
            .count(),
        100
    );
    assert!(lines.iter().all(|line| !row(line).contains("more diff")));
}

#[test]
fn wrapped_diff_rows_keep_number_column_blank() {
    // synthetic: ninety digits on one added row
    let text = "0123456789".repeat(9);
    let diff = format!("--- a/n.txt\n+++ b/n.txt\n@@ -6,0 +7,1 @@\n+{text}\n");
    let mut tool = cell("patch", ToolStatus::Succeeded);
    tool.diff = Some(diff);
    let mut opts = options(40);
    opts.detail = Detail::Compact;
    let lines = tool_lines(&tool, &opts);
    let wrapped: Vec<_> = lines
        .iter()
        .map(row)
        .filter(|text| {
            text.chars().any(|ch| ch.is_ascii_digit())
                && !text.contains("@@")
                && !text.starts_with('⏺')
        })
        .collect();
    assert_eq!(
        wrapped,
        vec![
            "    7 + 01234567890123456789012345678901".to_string(),
            "        23456789012345678901234567890123".to_string(),
            "        45678901234567890123456789".to_string(),
        ]
    );
}

#[test]
fn rows_fit_every_width() {
    let mut tool = cell("terminal", ToolStatus::Failed);
    tool.context = Some("审".to_string());
    tool.args = Some(json!({"command": "echo 审"}));
    tool.result = Some(json!({"output": "审", "exit_code": 1, "error": "审"}).to_string());
    tool.diff = Some("@@ -1 +1 @@\n-审\n+审\n".to_string());
    for width in [1u16, 2, 5, 8] {
        let lines = tool_lines(&tool, &options(width));
        for line in &lines {
            assert!(
                row(line).width() <= usize::from(width),
                "width {width}: {}",
                row(line)
            );
        }
        if width >= 3 && tool.status != ToolStatus::Unknown {
            let header = row(&lines[0]);
            assert!(
                header.contains('✓')
                    || header.contains('✗')
                    || header.contains('…')
                    || header.contains('◌'),
                "{header}"
            );
        }
        if width == 8 {
            // A failed edit shows no diff rows, so the narrow diff row is checked on a
            // succeeded copy of the same cell.
            let mut succeeded = tool.clone();
            succeeded.status = ToolStatus::Succeeded;
            succeeded.result = Some(json!({"output":"审","exit_code":0,"error":null}).to_string());
            let succeeded_lines = tool_lines(&succeeded, &options(width));
            assert!(
                rows(&succeeded_lines)
                    .iter()
                    .any(|text| text.contains("+审") || text == "+审")
            );
        }
        if width == 5 {
            assert!(rows(&lines).iter().all(|text| !text.contains('⎿')));
        }
    }
    let mut runner =
        proptest::test_runner::TestRunner::new(proptest::test_runner::Config::with_cases(32));
    let strategy = proptest::prelude::any::<(u16, u8, String, String)>();
    runner
        .run(&strategy, |(raw_width, outcome, subject, output)| {
            let width = raw_width % 200 + 1;
            let status = match outcome % 5 {
                0 => ToolStatus::Running,
                1 => ToolStatus::Succeeded,
                2 => ToolStatus::Failed,
                3 => ToolStatus::Unfinished,
                _ => ToolStatus::Unknown,
            };
            let mut tool = cell("terminal", status);
            tool.context = Some(format!("{subject}审"));
            tool.result = Some(output);
            tool.diff = Some(format!("@@ -1 +1 @@\n+{subject}审\n"));
            let lines = tool_lines(&tool, &options(width));
            for line in &lines {
                proptest::prop_assert!(row(line).width() <= usize::from(width));
            }
            if width >= 3 && status != ToolStatus::Unknown {
                let header = row(&lines[0]);
                proptest::prop_assert!(
                    header.contains('✓')
                        || header.contains('✗')
                        || header.contains('…')
                        || header.contains('◌')
                );
            }
            Ok(())
        })
        .unwrap();
}

/// A question row as a resumed snapshot restores it: the stored `args`, the stored result when
/// the gateway sent one, and no outcome.
fn restored_question(result: Option<String>) -> ToolCell {
    // synthetic: two questions, one picked from the choices and one typed
    let mut tool = cell("clarify", ToolStatus::Unknown);
    tool.args = Some(json!({"questions": [
        {"question": "Which parser should the build use first?", "choices": ["The fast one", "The strict one"]},
        {"question": "And what scope?"}
    ]}));
    tool.result = result;
    tool
}

#[test]
fn a_restored_question_shows_what_was_asked_and_the_answer() {
    let result = json!({"responses": [
        {"question": "Which parser should the build use first?",
         "choices_offered": ["The fast one", "The strict one"],
         "status": "answered", "user_response": "The strict one"},
        {"question": "And what scope?", "choices_offered": null,
         "status": "answered", "user_response": "Only the tokenizer and its tests, nothing else in the tree"}
    ], "outcome": "submitted"})
    .to_string();
    let lines = tool_lines(&restored_question(Some(result)), &options(40));
    assert_eq!(
        rows(&lines),
        vec![
            "⏺ Question".to_string(),
            "  ⎿  Which parser should the build use".to_string(),
            "     first?".to_string(),
            "     → The strict one".to_string(),
            "     And what scope?".to_string(),
            "     → Only the tokenizer and its".to_string(),
            "       tests, nothing else in the tree".to_string(),
        ]
    );

    // A question left unanswered and a multi-select answer.
    let result = json!({"responses": [
        {"question": "Which parser should the build use first?", "choices_offered": null,
         "status": "skipped", "user_response": null},
        {"question": "And what scope?", "choices_offered": ["lexer", "parser"],
         "status": "answered", "user_response": ["lexer", "parser"]}
    ], "outcome": "submitted"})
    .to_string();
    let lines = tool_lines(&restored_question(Some(result)), &options(80));
    assert_eq!(
        rows(&lines)[1..],
        [
            "  ⎿  Which parser should the build use first?".to_string(),
            "     → no answer".to_string(),
            "     And what scope?".to_string(),
            "     → lexer, parser".to_string(),
        ]
    );
}

#[test]
fn a_restored_question_without_its_result_shows_the_question_alone() {
    // The pinned gateway sends a clarify row's arguments but not its result; a result that is
    // not the clarify JSON reads the same.
    for result in [None, Some("not json".to_string())] {
        let lines = tool_lines(&restored_question(result.clone()), &options(80));
        assert_eq!(
            rows(&lines),
            vec![
                "⏺ Question".to_string(),
                "  ⎿  Which parser should the build use first?".to_string(),
                "     And what scope?".to_string(),
            ],
            "result: {result:?}"
        );
    }
    // With neither, the row is the bare title it always was.
    let bare = cell("clarify", ToolStatus::Unknown);
    assert_eq!(rows(&tool_lines(&bare, &options(80))), vec!["⏺ Question"]);
}

#[test]
fn a_live_question_draws_no_body() {
    // The prompt cell beside it already shows the question and the answer.
    let mut tool = restored_question(Some(
        json!({"responses": [{"question": "Which parser should the build use first?",
            "status": "answered", "user_response": "The strict one"}], "outcome": "submitted"})
        .to_string(),
    ));
    tool.status = ToolStatus::Succeeded;
    tool.duration_s = Some(4.0);
    let lines = tool_lines(&tool, &options(80));
    assert_eq!(rows(&lines), vec!["⏺ Question  ✓ · 4.0s"]);
}

#[test]
fn no_color_keeps_signs_and_marks() {
    let mut shell = cell("terminal", ToolStatus::Failed);
    shell.args = Some(json!({"command": "pytest -q"}));
    shell.duration_s = Some(0.1);
    shell.result = Some(json!({"output": "nope", "exit_code": 1, "error": null}).to_string());
    let mut edit = cell("patch", ToolStatus::Succeeded);
    edit.context = Some("notes.txt".to_string());
    edit.duration_s = Some(0.1);
    edit.diff = Some(INLINE.to_string());
    for tool in [&shell, &edit] {
        let mut opts = options(100);
        opts.color = false;
        let lines = tool_lines(tool, &opts);
        let text = rows(&lines).join("\n");
        assert!(text.contains('✓') || text.contains('✗'));
        if tool.name == "patch" {
            assert!(text.contains('+') && text.contains('-'));
        }
        for line in &lines {
            for span in &line.spans {
                assert!(span.style.fg.is_none());
                assert!(span.style.bg.is_none());
            }
        }
    }
}

struct WindowTitle {
    title: String,
}

impl vt100::Callbacks for WindowTitle {
    fn set_window_title(&mut self, _screen: &mut vt100::Screen, title: &[u8]) {
        self.title = String::from_utf8_lossy(title).into_owned();
    }
}

#[test]
fn untrusted_text_is_literal() {
    // synthetic: a subject, an output and a diff row that carry a title change, a clear and a
    // right-to-left override. The screen already holds KEEP and a title.
    let mut parser = vt100::Parser::new_with_callbacks(
        24,
        80,
        0,
        WindowTitle {
            title: String::new(),
        },
    );
    parser.process(b"\x1b]0;kept\x07KEEP\r\n");
    assert_eq!(parser.callbacks().title, "kept");
    let mut tool = cell("terminal", ToolStatus::Succeeded);
    tool.context = Some("ls\u{1b}]0;pwned\u{7}".to_string());
    tool.result = Some("a\u{202e}b".to_string());
    tool.diff = Some("@@ -1 +1 @@\n+x\u{1b}[2Jy\n".to_string());
    let lines = tool_lines(&tool, &options(80));
    for line in &lines {
        for span in &line.spans {
            let text = span.content.as_ref();
            assert!(!text.contains('\u{1b}'), "{text}");
            assert!(!text.contains('\u{7}'), "{text}");
            assert!(!text.contains('\u{202e}'), "{text}");
        }
    }
    let mut bytes = Vec::new();
    for line in &lines {
        for span in &line.spans {
            bytes.extend(span.content.as_bytes());
        }
        bytes.extend(b"\r\n");
    }
    parser.process(&bytes);
    assert_eq!(parser.callbacks().title, "kept");
    assert!(parser.screen().contents().contains("KEEP"));
}

#[test]
fn unfinished_unknown_and_failed_edit_cells() {
    let mut sleep = cell("terminal", ToolStatus::Unfinished);
    sleep.args = Some(json!({"command": "sleep 30"}));
    let lines = tool_lines(&sleep, &options(100));
    assert_eq!(row(&lines[0]), "⏺ Shell(sleep 30)  ◌ not finished");

    let mut unknown = cell("patch", ToolStatus::Unknown);
    unknown.context = Some("notes.txt".to_string());
    unknown.diff = Some(INLINE.to_string());
    let lines = tool_lines(&unknown, &options(100));
    assert_eq!(row(&lines[0]), "⏺ Edit notes.txt  +1 -1");
    assert!(
        lines[0]
            .spans
            .iter()
            .any(|span| span.style.add_modifier.contains(Modifier::DIM))
    );
    assert!(!row(&lines[0]).contains('✓') && !row(&lines[0]).contains('✗'));

    let mut failed = cell("patch", ToolStatus::Failed);
    failed.context = Some("notes.txt".to_string());
    failed.diff = Some(INLINE.to_string());
    failed.result = Some(json!({"success": false, "error": "old_string not found"}).to_string());
    let lines = tool_lines(&failed, &options(100));
    assert_eq!(row(&lines[0]), "⏺ Edit notes.txt  ✗ old_string not found");
    assert!(
        lines
            .iter()
            .all(|line| !row(line).contains("+ gamma") && !row(line).contains("- beta"))
    );

    let tasks = tool_lines(&cell("todo_list", ToolStatus::Succeeded), &options(100));
    assert_eq!(row(&tasks[0]), "⏺ Tasks  ✓");

    let mut labeled = cell("terminal", ToolStatus::Succeeded);
    labeled.labels = vec![
        json!({"text": "Linear: create issue"}),
        json!({"text": "other"}),
    ];
    let lines = tool_lines(&labeled, &options(100));
    assert_eq!(row(&lines[0]), "⏺ Linear: create issue +1  ✓");
}

#[test]
fn full_detail_shows_arguments_output_and_whole_diff() {
    let mut tool = cell("terminal", ToolStatus::Succeeded);
    tool.args = Some(json!({"command": "ls"}));
    tool.result = Some(
        json!({"output": "one\ntwo", "exit_code": 0, "error": null, "truncation_note": "head and tail"}).to_string(),
    );
    tool.diff = Some(INLINE.to_string());
    let mut opts = options(100);
    opts.detail = Detail::Full;
    opts.expand_hint = Some("Ctrl+O to view".to_string());
    let lines = tool_lines(&tool, &opts);
    let text = rows(&lines);
    assert!(text.iter().any(|row| row == "  Arguments"));
    assert!(text.iter().any(|row| row == "    {"));
    assert!(text.iter().any(|row| row.contains("\"command\": \"ls\"")));
    assert!(text.iter().any(|row| row == "  Output"));
    assert!(text.iter().any(|row| row.contains("one")));
    assert!(text.iter().any(|row| row.contains("head and tail")));
    assert!(text.iter().any(|row| row.contains("gamma")));
    assert!(text.iter().all(|row| !row.contains("Ctrl+O")));

    tool.args = Some(json!({"code": "if ready:\n    print(\"already here\")", "timeout": 10}));
    let text = rows(&tool_lines(&tool, &opts));
    assert!(text.iter().any(|row| row.trim() == "code:"));
    assert!(text.iter().any(|row| row == "    if ready:"));
    assert!(
        text.iter()
            .any(|row| row == "        print(\"already here\")")
    );
    assert!(text.iter().any(|row| row.trim() == "timeout: 10"));

    let mut failed = cell("patch", ToolStatus::Failed);
    failed.context = Some("notes.txt".to_string());
    failed.diff = Some(INLINE.to_string());
    failed.result = Some(json!({"success": false, "error": "old_string not found"}).to_string());
    let lines = tool_lines(&failed, &opts);
    let text = rows(&lines);
    assert!(text.iter().any(|row| row == "  Error"));
    assert!(text.iter().any(|row| row.contains("old_string not found")));
    assert!(text.iter().any(|row| row.contains("gamma")));
}

#[test]
fn drafting_line_shows_and_hides() {
    let theme = ToolTheme::default();
    let shown = DraftingLine {
        drafted: Some("terminal"),
        theme: &theme,
    };
    assert_eq!(shown.height(80), 1);
    let area = ratatui::layout::Rect::new(0, 0, 40, 1);
    let mut buf = ratatui::buffer::Buffer::empty(area);
    shown.render(area, &mut buf);
    let text: String = (0..40).map(|x| buf[(x, 0)].symbol().to_string()).collect();
    assert!(text.contains("Preparing Shell"));
    assert!(buf[(0, 0)].style().add_modifier.contains(Modifier::DIM) || text.contains('⏺'));
    let hidden = DraftingLine {
        drafted: None,
        theme: &theme,
    };
    assert_eq!(hidden.height(80), 0);
}

#[test]
fn tool_clock_ticks_only_while_running() {
    let start = Instant::now();
    let mut first = cell("terminal", ToolStatus::Running);
    first.id = CellId::new(1);
    let mut clock = ToolClock::new();
    clock.observe(&[Cell::Tool(first.clone())], start);
    assert_eq!(
        clock.next_tick(start + Duration::from_millis(2300)),
        Some(start + Duration::from_secs(3))
    );
    let mut second = cell("read_file", ToolStatus::Running);
    second.id = CellId::new(2);
    clock.observe(
        &[Cell::Tool(first.clone()), Cell::Tool(second.clone())],
        start + Duration::from_millis(500),
    );
    assert_eq!(
        clock.next_tick(start + Duration::from_millis(2600)),
        Some(start + Duration::from_secs(3))
    );
    first.status = ToolStatus::Succeeded;
    second.status = ToolStatus::Succeeded;
    clock.observe(
        &[Cell::Tool(first), Cell::Tool(second)],
        start + Duration::from_secs(4),
    );
    assert_eq!(clock.next_tick(start + Duration::from_secs(4)), None);
}

#[test]
fn a_file_write_header_keeps_the_file_name_when_the_path_is_cut() {
    let path =
        "/work/project/crates/some-long-crate-name/src/deeply/nested/module/writer_of_things.rs";
    let mut tool = cell("write_file", ToolStatus::Succeeded);
    // Hermes's own preview cut the path before its end; the arguments still hold all of it.
    tool.context = Some(path[..30].to_string());
    tool.args = Some(json!({"path": path, "content": "x"}));
    tool.diff = Some(INLINE.to_string());
    let lines = tool_lines(&tool, &options(60));
    let first = row(&lines[0]);
    assert!(UnicodeWidthStr::width(first.as_str()) <= 60, "{first}");
    assert!(first.contains("writer_of_things.rs"), "{first}");
    assert!(first.contains('\u{2026}'), "{first}");
}

#[test]
fn counts_are_marked_partial_when_hermes_omitted_diff_lines() {
    let mut tool = cell("write_file", ToolStatus::Succeeded);
    tool.context = Some("big.txt".to_string());
    tool.diff = Some(format!("{INLINE}\u{2026} omitted 120 diff line(s)\n"));
    let lines = tool_lines(&tool, &options(100));
    assert_eq!(row(&lines[0]), "⏺ Write big.txt  ✓ +1 -1 partial");
    let mut whole = cell("write_file", ToolStatus::Succeeded);
    whole.context = Some("big.txt".to_string());
    whole.diff = Some(INLINE.to_string());
    let lines = tool_lines(&whole, &options(100));
    assert_eq!(row(&lines[0]), "⏺ Write big.txt  ✓ +1 -1");
}

#[test]
fn full_detail_and_no_color_render_provenance_cleanly() {
    let note = "Command was flagged (fixture) and auto-approved by smart approval.";
    let mut tool = cell("terminal", ToolStatus::Succeeded);
    tool.result = Some(json!({"output": "ok", "approval": note}).to_string());

    let mut full = options(60);
    full.detail = Detail::Full;
    let lines = tool_lines(&tool, &full);
    let text = rows(&lines).join("\n");
    assert!(text.contains("Approval"), "{text}");
    assert!(text.contains("Auto-approved by smart approval"), "{text}");
    assert!(
        lines.iter().all(|line| line.width() <= 60),
        "wrapped within 60 columns: {lines:?}"
    );

    let mut plain = options(60);
    plain.color = false;
    let plain_lines = tool_lines(&tool, &plain);
    let plain_text = rows(&plain_lines).join("\n");
    assert!(
        plain_text.contains("Auto-approved by smart approval"),
        "{plain_text}"
    );
    assert!(
        plain_lines
            .iter()
            .flat_map(|line| line.spans.iter())
            .all(|span| span.style.fg.is_none() && span.style.bg.is_none()),
        "NO_COLOR strips all color fields"
    );
}

#[test]
fn a_running_tool_with_an_open_prompt_waits_for_you_and_its_timer_stops() {
    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    let tool = cell("terminal", ToolStatus::Running);
    let shown = Cell::Tool(tool.clone());
    let attention = ratatui::style::Style::new()
        .fg(Color::Yellow)
        .add_modifier(Modifier::BOLD);
    let mut clock = ToolClock::new();
    let mut render = ToolCellLines::new(Box::new(PlainCellLines), options(80)).in_conversation();
    clock.observe(std::slice::from_ref(&shown), start);
    render.set_clock(&clock, at(5));
    assert!(row(&render.lines(&shown, 80)[0]).contains("running 5s"));

    // An approval opens at 5 seconds and waits 20 seconds for an answer.
    clock.set_waiting(&[tool.id], at(5));
    render.set_waiting(&[tool.id], attention);
    render.set_clock(&clock, at(25));
    let lines = render.lines(&shown, 80);
    let header = row(&lines[0]);
    assert!(header.contains("waiting for you"), "{header}");
    assert!(!header.contains("running"), "{header}");
    let label = lines[0]
        .spans
        .iter()
        .find(|span| span.content.contains("waiting for you"))
        .expect("the waiting label is one span");
    assert_eq!(label.style.fg, Some(Color::Yellow), "the attention colour");
    assert_eq!(
        clock.next_tick(at(25)),
        None,
        "a stopped timer wakes nothing"
    );

    // Answered: the timer goes on from where it stopped.
    clock.set_waiting(&[], at(25));
    render.set_waiting(&[], attention);
    render.set_clock(&clock, at(27));
    let header = row(&render.lines(&shown, 80)[0]);
    assert!(header.contains("running 7s"), "{header}");
    assert_eq!(
        clock.next_tick(at(27) + Duration::from_millis(200)),
        Some(at(28))
    );
}

#[test]
fn only_the_named_running_tool_waits() {
    let start = Instant::now();
    let mut first = cell("terminal", ToolStatus::Running);
    first.id = CellId::new(1);
    let mut second = cell("read_file", ToolStatus::Running);
    second.id = CellId::new(2);
    let cells = [Cell::Tool(first.clone()), Cell::Tool(second.clone())];
    let mut clock = ToolClock::new();
    let mut render = ToolCellLines::new(Box::new(PlainCellLines), options(80));
    clock.observe(&cells, start);
    clock.set_waiting(&[first.id], start + Duration::from_secs(1));
    render.set_waiting(&[first.id], ratatui::style::Style::new().fg(Color::Yellow));
    render.set_clock(&clock, start + Duration::from_secs(4));
    assert!(row(&render.lines(&cells[0], 80)[0]).contains("waiting for you"));
    assert!(row(&render.lines(&cells[1], 80)[0]).contains("running 4s"));
    assert_eq!(
        clock.next_tick(start + Duration::from_millis(4_200)),
        Some(start + Duration::from_secs(5)),
        "the other tool still ticks"
    );
}

fn numbered(id: u64, name: &str, status: ToolStatus, args: serde_json::Value) -> ToolCell {
    let mut call = cell(name, status);
    call.id = CellId::new(id);
    call.tool_id = format!("call-{id}");
    call.args = Some(args);
    if status == ToolStatus::Succeeded {
        call.result = Some(json!({"content": "1|alpha", "total_lines": 1}).to_string());
    }
    call
}

fn read(id: u64, path: &str) -> ToolCell {
    numbered(
        id,
        "read_file",
        ToolStatus::Succeeded,
        json!({"path": path}),
    )
}

fn search(id: u64, pattern: &str) -> ToolCell {
    numbered(
        id,
        "search_files",
        ToolStatus::Succeeded,
        json!({"pattern": pattern}),
    )
}

fn conversation(width: u16) -> ToolCellLines {
    ToolCellLines::new(Box::new(PlainCellLines), options(width)).in_conversation()
}

#[test]
fn a_wrapped_diff_line_in_the_chat_keeps_every_letter() {
    let old = "the applicable threshold is registered by a station and displayed on the page of the harbour master";
    let new =
        "一つの駅が強い風を測ると、港のページに警告が表示されます。それは一時間のあいだ残ります。";
    let tool = edit(&format!("@@ -4,1 +4,1 @@\n-{old}\n+{new}"));
    for width in [40, 61, 80] {
        for detail in [Detail::Compact, Detail::Full] {
            let mut options = options(width);
            options.detail = detail;
            let cells = ToolCellLines::new(Box::new(PlainCellLines), options);
            let lines = cells
                .in_conversation()
                .lines(&Cell::Tool(tool.clone()), width);
            assert!(lines.iter().all(|line| line.width() <= usize::from(width)));
            let letters: String = rows(&lines)
                .concat()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            for text in [old, new] {
                let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
                assert!(letters.contains(&text), "{width}: {:#?}", rows(&lines));
            }
        }
    }
}

fn refs(calls: &[ToolCell]) -> Vec<&ToolCell> {
    calls.iter().collect()
}

#[test]
fn an_explored_receipt_names_each_call_when_the_row_has_room() {
    let calls = [
        read(1, "/work/src/lib.rs"),
        read(2, "src/main.rs"),
        search(3, "fn parse"),
    ];
    let lines = conversation(120).explored_lines(&refs(&calls), 120, false);
    assert_eq!(
        rows(&lines),
        [" ✓ Explored · Read lib.rs, main.rs · Search \"fn parse\""]
    );
}

#[test]
fn an_explored_receipt_keeps_every_count_at_eighty_columns() {
    let mut calls: Vec<ToolCell> = (1..=12)
        .map(|n| read(n, &format!("src/a_rather_long_module_name_number_{n}.rs")))
        .collect();
    calls.extend((13..=15).map(|n| search(n, &format!("pattern number {n}"))));
    let lines = conversation(80).explored_lines(&refs(&calls), 80, false);
    assert_eq!(rows(&lines), [" ✓ Explored · 12 files, 3 searches"]);
    assert!(lines.iter().all(|line| line.width() <= 80));
}

#[test]
fn an_explored_receipt_wraps_its_counts_rather_than_cutting_one() {
    let calls = [
        read(1, "a.rs"),
        read(2, "b.rs"),
        search(3, "x"),
        numbered(
            4,
            "web_extract",
            ToolStatus::Succeeded,
            json!({"urls": ["https://example.com/a", "https://example.org/b"]}),
        ),
    ];
    let lines = conversation(26).explored_lines(&refs(&calls), 26, false);
    let text = rows(&lines);
    assert!(lines.len() > 1, "{text:?}");
    assert!(lines.iter().all(|line| line.width() <= 26), "{text:?}");
    let joined = text.join(" ");
    for tally in ["2 files", "1 search", "2 pages"] {
        assert!(joined.contains(tally), "{tally} in {text:?}");
    }
}

#[test]
fn an_open_run_previews_in_one_line_even_for_fifty_reads() {
    let mut calls: Vec<ToolCell> = (1..=49)
        .map(|n| read(n, &format!("src/file_{n}.rs")))
        .collect();
    calls.push(numbered(
        50,
        "search_files",
        ToolStatus::Running,
        json!({"pattern": "todo"}),
    ));
    for width in [12, 20, 40, 80, 200] {
        let lines = conversation(width).explored_lines(&refs(&calls), width, true);
        assert_eq!(lines.len(), 1, "{width}: {:?}", rows(&lines));
        assert!(lines[0].width() <= usize::from(width), "{width}");
    }
    let lines = conversation(80).explored_lines(&refs(&calls), 80, true);
    assert_eq!(rows(&lines), [" … Exploring · 49 files, 1 search"]);
}

#[test]
fn folded_cells_draw_a_run_once_and_leave_every_other_cell_alone() {
    use talaria_tui::tool_cell::{FoldPlan, FoldedCells};
    let shell = numbered(
        3,
        "terminal",
        ToolStatus::Succeeded,
        json!({"command": "ls"}),
    );
    let cells = [
        Cell::Tool(read(1, "a.rs")),
        Cell::Tool(read(2, "b.rs")),
        Cell::Tool(shell),
        Cell::Tool(read(4, "c.rs")),
    ];
    let base = conversation(80);
    let plan = FoldPlan::of(&cells, None);
    let folded = FoldedCells::new(&base, &base, &plan);
    assert_eq!(
        rows(&folded.lines(&cells[0], 80)),
        [" ✓ Explored · Read a.rs, b.rs"]
    );
    assert!(folded.lines(&cells[1], 80).is_empty());
    for single in &cells[2..] {
        assert_eq!(
            rows(&folded.lines(single, 80)),
            rows(&base.lines(single, 80))
        );
    }
}

#[test]
fn an_open_run_in_the_plan_shows_one_preview_and_a_single_call_its_own_receipt() {
    use talaria_tui::tool_cell::{FoldPlan, FoldedCells};
    let cells = [
        Cell::Tool(read(1, "a.rs")),
        Cell::Tool(numbered(
            2,
            "read_file",
            ToolStatus::Running,
            json!({"path": "b.rs"}),
        )),
    ];
    let base = conversation(80);
    let plan = FoldPlan::of(&cells, Some(0..2));
    let folded = FoldedCells::new(&base, &base, &plan);
    assert_eq!(
        rows(&folded.lines(&cells[0], 80)),
        [" … Exploring · 2 files"]
    );
    assert!(folded.lines(&cells[1], 80).is_empty());
    let plan = FoldPlan::of(&cells[..1], Some(0..1));
    let folded = FoldedCells::new(&base, &base, &plan);
    assert_eq!(
        rows(&folded.lines(&cells[0], 80)),
        rows(&base.lines(&cells[0], 80))
    );
}

#[test]
fn a_plan_that_folds_nothing_draws_every_receipt() {
    use talaria_tui::tool_cell::{FoldPlan, FoldedCells};
    let cells = [Cell::Tool(read(1, "a.rs")), Cell::Tool(read(2, "b.rs"))];
    let base = conversation(80);
    let plan = FoldPlan::none();
    let folded = FoldedCells::new(&base, &base, &plan);
    for cell in &cells {
        assert_eq!(rows(&folded.lines(cell, 80)), rows(&base.lines(cell, 80)));
    }
}

#[test]
fn a_colourless_explored_receipt_keeps_its_words_and_drops_colour() {
    let calls = [read(1, "a.rs"), read(2, "b.rs")];
    let mut plain = options(80);
    plain.color = false;
    let render = ToolCellLines::new(Box::new(PlainCellLines), plain).in_conversation();
    let lines = render.explored_lines(&refs(&calls), 80, false);
    assert_eq!(rows(&lines), [" ✓ Explored · Read a.rs, b.rs"]);
    assert!(
        lines
            .iter()
            .flat_map(|line| &line.spans)
            .all(|span| span.style.fg.is_none() || span.style.fg == Some(Color::Reset))
    );
}

#[test]
fn the_transcript_still_draws_every_call_of_a_folded_run() {
    use ratatui::{buffer::Buffer, layout::Rect};
    use talaria_tui::pager::{Details, TranscriptEntry, draw_transcript_body};
    let cells = [
        Cell::Tool(read(1, "src/lib.rs")),
        Cell::Tool(read(2, "src/main.rs")),
    ];
    let mut full = options(80);
    full.detail = Detail::Full;
    let render = ToolCellLines::new(Box::new(PlainCellLines), full);
    let entries: Vec<TranscriptEntry<'_>> = cells.iter().map(TranscriptEntry::Cell).collect();
    let area = Rect::new(0, 0, 80, 30);
    let mut buffer = Buffer::empty(area);
    draw_transcript_body(&entries, Details::Expanded, area, &mut buffer, &render);
    let text: String = buffer.content.iter().map(|cell| cell.symbol()).collect();
    assert!(text.contains("src/lib.rs"), "{text}");
    assert!(text.contains("src/main.rs"), "{text}");
    assert!(!text.contains("Explored"), "{text}");
}

#[test]
fn an_explored_receipt_never_draws_an_escape_from_a_path_or_pattern() {
    let calls = [
        read(1, "src/\u{1b}[31mred\u{7}.rs"),
        read(2, "b.rs"),
        search(3, "\u{1b}]0;title\u{7}x"),
    ];
    for open in [false, true] {
        let lines = conversation(120).explored_lines(&refs(&calls), 120, open);
        let text = rows(&lines).join("\n");
        assert!(
            !text.contains('\u{1b}') && !text.contains('\u{7}'),
            "{text:?}"
        );
    }
}

#[test]
fn an_open_run_across_every_read_only_tool_never_drops_a_count() {
    let tools = [
        "read_file",
        "search_files",
        "web_search",
        "web_extract",
        "skill_view",
        "skills_list",
        "session_search",
    ];
    let calls: Vec<ToolCell> = (0..50u64)
        .map(|n| {
            numbered(
                n + 1,
                tools[n as usize % tools.len()],
                ToolStatus::Succeeded,
                json!({"path": format!("f{n}.rs"), "pattern": "x", "query": "y", "name": "z"}),
            )
        })
        .collect();
    let tallies = [
        "8 files",
        "7 searches",
        "7 web searches",
        "7 pages",
        "7 skills",
        "7 skill lists",
        "7 session searches",
    ];
    for width in [60u16, 80, 120] {
        let lines = conversation(width).explored_lines(&refs(&calls), width, true);
        let text = rows(&lines);
        assert_eq!(lines.len(), 1, "{width}: {text:?}");
        assert!(lines[0].width() <= usize::from(width), "{width}: {text:?}");
        let every = tallies.iter().all(|tally| text[0].contains(tally));
        assert!(
            every || text[0] == " … Exploring · 50 calls",
            "{width}: a count is cut: {text:?}"
        );
        if width == 120 {
            assert!(every, "{text:?}");
        }
    }
}

#[test]
fn every_waiting_run_in_the_plan_previews_once_and_a_finished_one_between_them_folds() {
    use talaria_tui::tool_cell::{FoldPlan, FoldedCells};
    let running =
        |id: u64, path: &str| numbered(id, "read_file", ToolStatus::Running, json!({"path": path}));
    let image = numbered(3, "vision_analyze", ToolStatus::Running, json!({}));
    let cells = [
        Cell::Tool(read(1, "a.rs")),
        Cell::Tool(running(2, "b.rs")),
        Cell::Tool(image),
        Cell::Tool(read(4, "c.rs")),
        Cell::Tool(read(5, "d.rs")),
        Cell::Tool(numbered(
            6,
            "terminal",
            ToolStatus::Running,
            json!({"command": "ls"}),
        )),
        Cell::Tool(read(7, "e.rs")),
        Cell::Tool(running(8, "f.rs")),
    ];
    let base = conversation(80);
    let plan = FoldPlan::of(&cells, vec![0..2, 6..8]);
    let folded = FoldedCells::new(&base, &base, &plan);
    let drawn: Vec<Vec<String>> = cells
        .iter()
        .map(|cell| rows(&folded.lines(cell, 80)))
        .collect();
    assert_eq!(drawn[0], [" … Exploring · 2 files"]);
    assert!(drawn[1].is_empty());
    assert_eq!(drawn[2], rows(&base.lines(&cells[2], 80)));
    assert_eq!(drawn[3], [" ✓ Explored · Read c.rs, d.rs"]);
    assert!(drawn[4].is_empty());
    assert_eq!(drawn[6], [" … Exploring · 2 files"]);
    assert!(drawn[7].is_empty());
}
