//! Red-run tests 38 to 46 (#242): the dock, the panel and the block.
//!
//! Expected snapshots are literal strings written from the screen rules
//! before any code; no snapshot file or approval tool is used. Red: the stub
//! renderers return no lines, and every test asserts at least one drawn line
//! or a parsed frame. (The trees below build through the core stubs, so until
//! the tree lands these fail in the core; once it does, they fail in the
//! renderers.)

use crate::support;

use std::path::PathBuf;

use hermes_contract::events::EventFrame;
use ratatui::text::Line;
use serde_json::{Value, json};
use support::{ByteSink, Vt, probe};
use talaria_core::directory::rows::RowKey;
use talaria_core::subagents::{Caps, Clock, FinishedBatch, Spawning, SubagentEvent, SubagentTree};
use talaria_tui::keys::{Action, KeyMap};
use talaria_tui::live::{LiveSection, LiveView};
use talaria_tui::subagents::{
    AgentsPanel, PanelHeader, SubagentDock, SubagentStyle, TailView, batch_block_lines,
    format_elapsed,
};
use talaria_tui::terminal::{InlineTerminal, RestoreLink};
use unicode_width::UnicodeWidthStr;

fn key() -> RowKey {
    RowKey {
        profile: "fixture".to_owned(),
        session_id: "local-test".to_owned(),
    }
}

fn clock_ms(ms: u64) -> Clock {
    Clock {
        mono_ms: ms,
        wall_s: ms as f64 / 1000.0,
    }
}

fn text(line: &Line<'static>) -> String {
    line.spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect()
}

fn texts(lines: &[Line<'static>]) -> Vec<String> {
    lines.iter().map(text).collect()
}

fn payload(id: &str, goal: &str) -> Value {
    json!({
        "subagent_id": id,
        "goal": goal,
        "task_index": 0,
        "task_count": 1,
        "model": "minimax-m3.1-flash",
    })
}

fn with(payload: Value, key: &str, value: Value) -> Value {
    let mut object = payload.as_object().cloned().expect("object");
    object.insert(key.to_owned(), value);
    Value::Object(object)
}

fn apply(tree: &mut SubagentTree, kind: &str, body: Value, ms: u64) {
    let params = json!({
        "type": kind,
        "session_id": "local-test",
        "seq": 1,
        "replay_epoch": "epoch",
        "payload": body,
    });
    let frame = EventFrame::from_params(&params).expect("contract-shaped params");
    let event = SubagentEvent::from_notification(&frame.notification).expect("subagent event");
    tree.apply(&event, clock_ms(ms));
}

fn start(tree: &mut SubagentTree, id: &str, goal: &str, ms: u64) {
    apply(
        &mut *tree,
        "subagent.spawn_requested",
        payload(id, goal),
        ms,
    );
    apply(&mut *tree, "subagent.start", payload(id, goal), ms + 1);
}

/// The three rows of the screen rules' panel sample: two running, one
/// finished. Row one also carries the detail view's fields.
fn sample_tree() -> SubagentTree {
    let mut tree = SubagentTree::new();
    start(
        &mut tree,
        "child-1",
        "list the files in the current directory",
        1_000,
    );
    let tool = with(
        with(
            payload("child-1", "list the files in the current directory"),
            "tool_name",
            json!("Terminal"),
        ),
        "tool_preview",
        json!("ls -la"),
    );
    apply(
        &mut tree,
        "subagent.tool",
        with(tool, "tool_count", json!(3)),
        1_100,
    );
    let mut rich = payload("child-1", "list the files in the current directory");
    rich = with(rich, "toolsets", json!(["shell"]));
    rich = with(rich, "input_tokens", json!(100));
    rich = with(rich, "output_tokens", json!(50));
    rich = with(rich, "reasoning_tokens", json!(10));
    rich = with(rich, "api_calls", json!(7));
    rich = with(
        rich,
        "files_read",
        json!((1..=12).map(|n| format!("file{n}.txt")).collect::<Vec<_>>()),
    );
    rich = with(
        rich,
        "summary",
        json!("Found 4 files in the working directory and stopped there"),
    );
    apply(&mut tree, "subagent.progress", rich, 1_200);
    // Steering acceptance is a list field, not an event payload field.
    tree.reconcile(
        &serde_json::from_value(json!({"subagents": [{
            "subagent_id": "child-1", "status": "running", "accepting_steer": true
        }], "delegations": []}))
        .expect("contract-shaped snapshot"),
        clock_ms(1_200),
    );

    start(&mut tree, "child-2", "read notes.txt", 5_000);
    let tool = with(
        with(
            payload("child-2", "read notes.txt"),
            "tool_name",
            json!("ReadFile"),
        ),
        "tool_preview",
        json!("notes.txt"),
    );
    apply(
        &mut tree,
        "subagent.tool",
        with(tool, "tool_count", json!(1)),
        5_100,
    );

    start(&mut tree, "child-3", "summarise the findings", 6_000);
    let mut done = with(
        payload("child-3", "summarise the findings"),
        "status",
        json!("completed"),
    );
    done = with(done, "tool_count", json!(4));
    done = with(done, "duration_seconds", json!(20.0));
    done = with(done, "summary", json!("Closed 4 issues"));
    apply(&mut tree, "subagent.complete", done, 6_100);
    tree
}

fn live_tree(rows: u32) -> SubagentTree {
    let mut tree = SubagentTree::new();
    for n in 1..=rows {
        start(
            &mut tree,
            &format!("child-{n}"),
            &format!("goal {n}"),
            u64::from(n) * 1_000,
        );
    }
    tree
}

fn header(spawning: Spawning) -> PanelHeader {
    PanelHeader {
        title: "fix the failing test".to_owned(),
        spawning,
        key_label: None,
    }
}

#[test]
fn stored_transcript_is_read_only_and_draws_only_visible_tool_details() {
    use crate::view_colours_support::{at_text, full_file, resolve, text};
    use ratatui::{buffer::Buffer, layout::Rect};
    use talaria_app::subagents::SubagentAction;
    use talaria_core::subagents::transcript::Transcript;

    let mut transcript = Transcript::new("local-test", "worker");
    let _ = transcript.request(1);
    transcript.accept(1, serde_json::from_value(json!({
        "session_id":"local-test", "subagent_id":"worker", "available":true,
        "reset":true, "next_cursor":"before",
        "rows":[
            {"role":"user", "row_kind":"message", "text":"Inspect\u{1b} the files"},
            {"role":"tool", "row_kind":"message", "name":"read_file", "truncated":true,
             "args":{"path":"notes.txt"}, "content":"first result\nsecond\u{7} line\u{202e}"},
            {"role":"system", "row_kind":"compaction","text":"Earlier summary","compacted_messages":12},
            {"role":"assistant", "row_kind":"message", "text":"Ready"}
        ]
    })).unwrap());
    let resolved = resolve(Some(&full_file()));
    let area = Rect::new(0, 0, 80, 16);
    let draw = |panel: &mut AgentsPanel| {
        let mut buf = Buffer::empty(area);
        panel.draw_transcript(&transcript, area, &mut buf, &resolved.theme.views);
        assert_eq!(
            at_text(&buf, "Transcript").fg,
            resolved.elements["agents.header"].fg.unwrap()
        );
        assert_eq!(
            at_text(&buf, "Esc").fg,
            resolved.elements["dialog.key"].fg.unwrap()
        );
        assert_eq!(
            at_text(&buf, "Earlier summary").fg,
            resolved.elements["list.row"].fg.unwrap()
        );
        assert_eq!(
            at_text(&buf, "Compaction").fg,
            resolved.elements["list.divider"].fg.unwrap()
        );
        assert!(
            buf.content
                .iter()
                .all(|cell| cell.bg != ratatui::style::Color::Reset)
        );
        let output = text(&buf).join("\n");
        assert!(
            !output.contains(['\u{1b}', '\u{7}', '\u{202e}']),
            "{output}"
        );
        output
    };
    let mut panel = AgentsPanel::new(key());
    let first = draw(&mut panel);
    assert!(
        first.contains("Inspect") && first.contains("read_file"),
        "{first}"
    );
    assert!(first.contains("truncated") && first.contains("Compaction") && first.contains("12"));
    assert!(first.contains("Earlier summary") && first.contains("Ready"));
    assert!(!first.contains("first result") && !first.contains("notes.txt"));
    for blocked in [
        Action::AgentsPause,
        Action::AgentsStop,
        Action::AgentsStopAll,
        Action::AgentsSteer,
        Action::AgentsOpenInPane,
        Action::AgentsNextSession,
    ] {
        assert_eq!(panel.handle_transcript(blocked, &transcript, area), None);
    }
    assert_eq!(
        panel.handle_transcript(Action::AgentsUp, &transcript, area),
        Some(SubagentAction::OlderTranscript)
    );
    panel.handle_transcript(Action::AgentsDown, &transcript, area);
    panel.handle_transcript(Action::AgentsTail, &transcript, area);
    let expanded = draw(&mut panel);
    assert!(
        expanded.contains("first result")
            && expanded.contains("second")
            && expanded.contains("notes.txt"),
        "{expanded}"
    );
    panel.handle_transcript(Action::AgentsTail, &transcript, area);
    assert!(!draw(&mut panel).contains("first result"));
    assert_eq!(
        panel.handle_transcript(Action::AgentsBack, &transcript, area),
        Some(SubagentAction::CloseTranscript)
    );
}

#[test]
fn stored_transcript_pages_long_entries_and_clears_expansion_on_reset() {
    use crate::view_colours_support::{inputs, text};
    use ratatui::{buffer::Buffer, layout::Rect, style::Color};
    use talaria_core::subagents::transcript::Transcript;
    use talaria_tui::theme::{ColorDepth, DepthSource, resolve_with_theme_file};

    let mut transcript = Transcript::new("local-test", "worker");
    let mut panel = AgentsPanel::new(key());
    let plain = resolve_with_theme_file(&inputs((ColorDepth::None, DepthSource::Config)), None);
    let area = Rect::new(0, 0, 60, 10);
    let draw = |panel: &mut AgentsPanel, transcript: &Transcript| {
        let mut buf = Buffer::empty(area);
        panel.draw_transcript(transcript, area, &mut buf, &plain.theme.views);
        assert!(
            buf.content
                .iter()
                .all(|cell| cell.fg == Color::Reset && cell.bg == Color::Reset)
        );
        text(&buf).join("\n")
    };
    let page = |output: &str| {
        serde_json::from_value(json!({
            "session_id":"local-test", "subagent_id":"worker", "available":true,
            "reset":true, "next_cursor":"cursor",
            "rows":[{"role":"tool","name":"patch","row_kind":"message","content":output}]
        }))
        .unwrap()
    };
    let _ = transcript.request(1);
    let content = (0..20_000)
        .map(|n| format!("line {n:05}\n"))
        .collect::<String>();
    transcript.accept(1, page(&content));
    assert!(!draw(&mut panel, &transcript).contains("line 00000"));
    panel.handle_transcript(Action::AgentsTail, &transcript, area);
    let first = draw(&mut panel, &transcript);
    assert!(first.contains("line 00000") && !first.contains("line 00010"));
    panel.handle_transcript(Action::AgentsPageDown, &transcript, area);
    let next = draw(&mut panel, &transcript);
    assert!(
        !next.contains("line 00000") && next.contains("line 00010"),
        "{next}"
    );
    panel.handle_transcript(Action::AgentsPageUp, &transcript, area);
    assert_eq!(draw(&mut panel, &transcript), first);
    let _ = transcript.request(2);
    transcript.accept(2, page("replacement"));
    let reset = draw(&mut panel, &transcript);
    assert!(!reset.contains("replacement") && !reset.contains("line 00000"));
    panel.handle_transcript(Action::AgentsTail, &transcript, area);
    assert!(draw(&mut panel, &transcript).contains("replacement"));
}

#[test]
fn stored_transcript_walks_older_pages_in_order_and_keeps_the_last_screen() {
    use crate::view_colours_support::{resolve, text};
    use ratatui::{buffer::Buffer, layout::Rect};
    use talaria_app::subagents::SubagentAction;
    use talaria_core::subagents::transcript::Transcript;

    let area = Rect::new(0, 0, 24, 6);
    let theme = resolve(None);
    let draw = |panel: &mut AgentsPanel, transcript: &Transcript| {
        let mut buf = Buffer::empty(area);
        panel.draw_transcript(transcript, area, &mut buf, &theme.theme.views);
        text(&buf).join("\n")
    };
    let page = |rows, cursor: Option<&str>| {
        serde_json::from_value(json!({
            "session_id":"local-test", "subagent_id":"worker", "available":true,
            "reset":false, "next_cursor":cursor, "rows":rows
        }))
        .unwrap()
    };
    let mut panel = AgentsPanel::new(key());
    let mut transcript = Transcript::new("local-test", "worker");
    transcript.request(1).unwrap();
    transcript.accept(
        1,
        page(
            json!([
                {"role":"assistant", "row_kind":"message", "text":format!("{}end", "界".repeat(46))}
            ]),
            Some("older"),
        ),
    );
    let first = draw(&mut panel, &transcript);
    assert!(!first.contains("end"));
    panel.handle_transcript(Action::AgentsPageDown, &transcript, area);
    let last = draw(&mut panel, &transcript);
    assert!(last.contains("end"));
    panel.handle_transcript(Action::AgentsPageDown, &transcript, area);
    assert_eq!(draw(&mut panel, &transcript), last);
    panel.handle_transcript(Action::AgentsPageUp, &transcript, area);
    assert_eq!(draw(&mut panel, &transcript), first);
    assert_eq!(
        panel.handle_transcript(Action::AgentsUp, &transcript, area),
        Some(SubagentAction::OlderTranscript)
    );
    assert_eq!(
        transcript.request(2).unwrap().cursor.as_deref(),
        Some("older")
    );
    assert!(draw(&mut panel, &transcript).contains("Loading"));
    transcript.accept(
        2,
        page(
            json!([
                {"role":"user", "row_kind":"message", "text":"oldest"},
                {"role":"assistant", "row_kind":"message", "text":"middle"}
            ]),
            None,
        ),
    );
    assert!(draw(&mut panel, &transcript).contains("middle"));
    panel.handle_transcript(Action::AgentsUp, &transcript, area);
    let earliest = draw(&mut panel, &transcript);
    assert!(earliest.find("oldest").unwrap() < earliest.find("middle").unwrap());
    assert_eq!(
        panel.handle_transcript(Action::AgentsUp, &transcript, area),
        None
    );
}

#[test]
fn stored_transcript_selects_a_retired_child_without_restoring_controls() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use talaria_app::subagents::SubagentAction;
    use talaria_tui::keys::{Key, KeyContext};

    let mut tree = SubagentTree::new();
    for n in 0..1_000 {
        let id = format!("agent-{n}");
        let done = with(
            payload(&id, &format!("Review {n}")),
            "status",
            json!("completed"),
        );
        apply(&mut tree, "subagent.complete", done, n);
        assert_eq!(tree.take_finished_batches().len(), 1);
        assert!(tree.prune_finished());
    }
    assert!(tree.rows_in_order().is_empty());
    assert_eq!(tree.recent_completion_count(), 32);
    let mut panel = AgentsPanel::new(key());
    let render = |panel: &AgentsPanel| {
        texts(&panel.render(
            &tree,
            &header(Spawning::Unknown),
            None,
            80,
            16,
            clock_ms(1_001),
        ))
        .join("\n")
    };
    assert!(!render(&panel).contains("Review 999"));
    panel.set_transcripts(true);
    let list = render(&panel);
    assert!(
        list.contains("Review 999") && list.contains("transcript"),
        "{list}"
    );
    let t = Key::from(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE));
    let action = KeyMap::defaults()
        .resolve_in(&t, KeyContext::Agents)
        .unwrap();
    assert_eq!(
        panel.handle(action, &tree),
        Some(SubagentAction::OpenTranscript("agent-999".into()))
    );
    assert_eq!(panel.handle(Action::AgentsStop, &tree), None);
    panel.handle(Action::AgentsBottom, &tree);
    assert_eq!(
        panel.handle(action, &tree),
        Some(SubagentAction::OpenTranscript("agent-968".into()))
    );
}

fn on_with_caps() -> Spawning {
    Spawning::On(Some(Caps {
        max_spawn_depth: 1,
        max_concurrent_children: 10,
    }))
}

#[test]
fn frames_file_matches_contract() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/subagent_frames.jsonl");
    let text = std::fs::read_to_string(&path).expect("the hand-built frames read");
    let mut kinds = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let params: Value = serde_json::from_str(line).expect("line parses");
        let frame = EventFrame::from_params(&params).expect("line decodes");
        let event = SubagentEvent::from_notification(&frame.notification).expect("subagent event");
        kinds.push(event.kind);
        assert_eq!(index + 1, kinds.len());
    }
    use talaria_core::subagents::SubagentEventKind::*;
    for kind in [SpawnRequested, Start, Progress, Thinking, Tool, Complete] {
        assert!(kinds.contains(&kind), "at least one frame of each kind");
    }
}

#[test]
fn dock_rows_overflow_and_short_terminal() {
    let style = SubagentStyle::default();
    let tree = live_tree(3);
    let dock = SubagentDock::new(
        &tree,
        tree.counts(),
        None,
        on_with_caps(),
        Some("alt+s"),
        &style,
        3,
        48,
    );
    assert_eq!(
        texts(&dock.lines(80)),
        vec![
            "⎇ Subagents · 3 running · alt+s to open".to_owned(),
            "  ◐ working  goal 1 · minimax-m3.1-flash · effort ?".to_owned(),
            "  ◐ working  goal 2 · minimax-m3.1-flash · effort ?".to_owned(),
            "  ◐ working  goal 3 · minimax-m3.1-flash · effort ?".to_owned(),
        ]
    );

    let tree = live_tree(4);
    let dock = SubagentDock::new(
        &tree,
        tree.counts(),
        None,
        on_with_caps(),
        Some("alt+s"),
        &style,
        3,
        48,
    );
    let lines = texts(&dock.lines(80));
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[4], "  … +1 more");

    let tree = live_tree(6);
    let dock = SubagentDock::new(
        &tree,
        tree.counts(),
        None,
        on_with_caps(),
        Some("alt+s"),
        &style,
        3,
        48,
    );
    let lines = texts(&dock.lines(80));
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[4], "  … +3 more");

    let tree = live_tree(2);
    let short = SubagentDock::new(
        &tree,
        tree.counts(),
        None,
        on_with_caps(),
        Some("alt+s"),
        &style,
        3,
        15,
    );
    assert_eq!(
        texts(&short.lines(80)),
        vec!["⎇ Subagents · 2 running · alt+s to open".to_owned()],
        "a terminal under 16 rows shows the header only"
    );
    let tall = SubagentDock::new(
        &tree,
        tree.counts(),
        None,
        on_with_caps(),
        Some("alt+s"),
        &style,
        3,
        16,
    );
    assert_eq!(texts(&tall.lines(80)).len(), 3);

    let hidden = SubagentDock::new(
        &tree,
        tree.counts(),
        None,
        on_with_caps(),
        Some("alt+s"),
        &style,
        0,
        48,
    );
    assert!(hidden.lines(80).is_empty(), "dock_rows 0 draws nothing");

    let mut mixed = SubagentTree::new();
    start(&mut mixed, "child-1", "list the files", 1_000);
    start(&mut mixed, "child-2", "read notes", 2_000);
    apply(
        &mut mixed,
        "subagent.spawn_requested",
        payload("child-3", "summarise"),
        3_000,
    );
    let dock = SubagentDock::new(
        &mixed,
        mixed.counts(),
        None,
        Spawning::Paused(None),
        Some("alt+s"),
        &style,
        3,
        48,
    );
    assert_eq!(
        texts(&dock.lines(80))[0],
        "⎇ Subagents · 2 running · 1 queued · spawning paused · alt+s to open"
    );

    let mut queued_only = SubagentTree::new();
    apply(
        &mut queued_only,
        "subagent.spawn_requested",
        payload("child-1", "list the files"),
        1_000,
    );
    let dock = SubagentDock::new(
        &queued_only,
        queued_only.counts(),
        None,
        on_with_caps(),
        Some("alt+s"),
        &style,
        3,
        48,
    );
    let lines = texts(&dock.lines(80));
    assert_eq!(
        lines[0],
        "⎇ Subagents · 0 running · 1 queued · alt+s to open"
    );
    assert_eq!(
        lines[1],
        "  ○ queued  list the files · minimax-m3.1-flash · effort ?"
    );

    // Narrow: the hint goes first, then the paused part, then the rest is cut.
    // (Hints render lowercase per the rules' own header wording.)
    let full = "⎇ Subagents · 2 running · 1 queued · spawning paused · alt+s to open";
    assert_eq!(full.width(), 68);
    let dock = SubagentDock::new(
        &mixed,
        mixed.counts(),
        None,
        Spawning::Paused(None),
        Some("alt+s"),
        &style,
        3,
        48,
    );
    assert_eq!(texts(&dock.lines(68))[0], full);
    let at60 = texts(&dock.lines(60))[0].clone();
    assert!(!at60.contains("alt+s"), "{at60}");
    assert!(at60.contains("spawning paused"), "{at60}");
    let at40 = texts(&dock.lines(40))[0].clone();
    assert!(!at40.contains("spawning paused"), "{at40}");
    assert!(at40.contains("1 queued"), "{at40}");
    let at20 = texts(&dock.lines(20))[0].clone();
    assert!(at20.width() <= 20, "{at20}");
    assert!(at20.starts_with('⎇'), "{at20}");
}

#[test]
fn dock_shows_then_clears() {
    let style = SubagentStyle::default();
    let mut tree = live_tree(1);
    let dock = SubagentDock::new(
        &tree,
        tree.counts(),
        None,
        on_with_caps(),
        Some("alt+s"),
        &style,
        3,
        24,
    );
    assert!(texts(&dock.lines(80)).len() >= 2);

    let sink = ByteSink::default();
    let mut term = InlineTerminal::new(
        sink.clone(),
        (80, 24),
        8,
        probe(true, false, Some((0, 23))),
        RestoreLink::detached(),
    )
    .expect("new terminal");
    let setup_bytes = sink.take();
    let view = LiveView {
        sections: vec![&dock as &dyn LiveSection],
    };
    let first = term.draw_live(&view).expect("draw_live");
    assert!(first.drew);
    let bytes = sink.take();
    assert_eq!(first.bytes, bytes.len());
    let mut vt = Vt::new(80, 24);
    vt.feed(&setup_bytes);
    vt.feed(&bytes);
    assert!(
        vt.rows().iter().any(|row| row.contains("Subagents")),
        "the header reaches the screen"
    );
    let second = term.draw_live(&view).expect("draw_live");
    assert_eq!(
        second,
        talaria_tui::live::FrameStats {
            drew: false,
            bytes: 0
        },
        "drawing the live view twice with no change draws nothing"
    );

    let done = with(payload("child-1", "goal 1"), "status", json!("completed"));
    apply(&mut tree, "subagent.complete", done, 9_000);
    let dock = SubagentDock::new(
        &tree,
        tree.counts(),
        None,
        on_with_caps(),
        Some("alt+s"),
        &style,
        3,
        24,
    );
    assert!(dock.lines(80).is_empty(), "after complete it draws none");
}

#[test]
fn panel_list_snapshot_160x48() {
    for (seconds, text) in [
        (0.0, "0s"),
        (12.0, "12s"),
        (20.0, "20s"),
        (59.0, "59s"),
        (60.0, "1m 00s"),
        (65.0, "1m 05s"),
        (3599.0, "59m 59s"),
        (3600.0, "1h 00m"),
        (3720.0, "1h 02m"),
    ] {
        assert_eq!(format_elapsed(seconds), text, "{seconds}s");
    }

    let tree = sample_tree();
    let now = clock_ms(13_000);
    let mut panel = AgentsPanel::new(key());
    panel.set_flash(
        "Steer queued for \"list the files in the current directory\". It reaches the subagent at its next step."
            .to_owned(),
    );
    let lines = texts(&panel.render(&tree, &header(on_with_caps()), None, 160, 48, now));
    let left = "Subagents · fix the failing test";
    let right = "2 running · 1 finished";
    let head = |width: usize| {
        format!(
            "{left}{:fill$}{right}",
            "",
            fill = width - left.width() - right.width()
        )
    };
    let status =
        "Spawning on · up to 10 at once · max nesting 1 · model minimax-m3.1-flash · effort ?";
    let goal1 = format!("{:<39}", "list the files in the current directory");
    let goal2 = format!("{:<39}", "read notes.txt");
    let goal3 = format!("{:<39}", "summarise the findings");
    let selected = format!(
        "{:<160}",
        format!(
            "▸ ◐ {goal1}  {:>11}  {:>5}  Terminal(\"ls -la\")",
            "working 12s", "3"
        )
    );
    assert_eq!(
        lines,
        vec![
            head(160),
            status.to_owned(),
            format!("    {:<39}  {:>11}  {:>5}  Activity", "Task", "State", "Tools"),
            selected,
            format!("  ◐ {goal2}  {:>11}  {:>5}  ReadFile(\"notes.txt\")", "working 8s", "1"),
            format!("  ✓ {goal3}  {:>11}  {:>5}  Closed 4 issues", "done 20s", "4"),
            "Steer queued for \"list the files in the current directory\". It reaches the subagent at its next step.".to_owned(),
            // Hints are grouped: view, control, then navigation.
            "Enter tail · d detail · o new pane   e steer · x stop · X stop all · p pause spawns   Tab session · Esc close".to_owned(),
        ]
    );

    // Narrow: no model, tool or activity column; time stays right aligned.
    let lines = texts(&panel.render(&tree, &header(on_with_caps()), None, 99, 48, now));
    let selected = format!("{:<99}", format!("▸ ◐ {goal1}  {:>11}", "working 12s"));
    assert_eq!(
        lines,
        vec![
            head(99),
            status.to_owned(),
            format!("    {:<39}  {:>11}", "Task", "State"),
            selected,
            format!("  ◐ {goal2}  {:>11}", "working 8s"),
            format!("  ✓ {goal3}  {:>11}", "done 20s"),
            "Steer queued for \"list the files in the current directory\". It reaches the subagent at its next st…".to_owned(),
            // Keep the close action when the navigation group cannot fit.
            "Enter tail · d detail · o new pane · e steer · x stop · X stop all · p pause spawns · Esc close".to_owned(),
        ]
    );
}

#[test]
fn panel_detail_tail_and_steer_snapshots() {
    let tree = sample_tree();
    let now = clock_ms(13_000);
    let head = header(on_with_caps());

    let mut panel = AgentsPanel::new(key());
    assert_eq!(panel.handle(Action::AgentsDetail, &tree), None);
    let lines = texts(&panel.render(&tree, &head, None, 120, 30, now));
    assert_eq!(
        lines[0],
        format!(
            "Subagents · fix the failing test{:width$}2 running · 1 finished",
            "",
            width =
                120 - "Subagents · fix the failing test".width() - "2 running · 1 finished".width(),
        )
    );
    assert_eq!(
        lines[1],
        "Spawning on · up to 10 at once · max nesting 1 · model minimax-m3.1-flash · effort ?"
    );
    // Detail labels use the house `Label: value` style.
    for expected in [
        "Goal: list the files in the current directory",
        "Status: running",
        "Id: child-1",
        "Session ID: local-test",
        "Model: minimax-m3.1-flash",
        "Toolsets: shell",
        "Started: 12s ago",
        "Tools: 3, last Terminal",
        "Tokens: in 100 · out 50 · reasoning 10",
        "API calls: 7",
        "Steering: accepted",
    ] {
        assert!(
            lines.iter().any(|line| line == expected),
            "missing {expected:?} in {lines:?}"
        );
    }
    assert!(
        !lines.iter().any(|line| line.starts_with("Parent:")),
        "absent fields are left out"
    );
    assert!(
        !lines.iter().any(|line| line.starts_with("Duration:")),
        "absent fields are left out"
    );
    let joined = lines.join("\n");
    assert!(
        joined.contains("file1.txt"),
        "files read list the first files"
    );
    assert!(
        joined.contains("… +2 more"),
        "twelve files read cut with a count"
    );
    assert!(
        !joined.contains("file12.txt"),
        "the cut files are not shown"
    );
    assert!(
        joined.contains("Found 4 files in the working directory and stopped there"),
        "the summary wraps, it is never cut"
    );
    let first = joined
        .find("Terminal(\"ls -la\")")
        .expect("the tool activity");
    assert!(first < joined.len());

    let narrow = texts(&panel.render(&tree, &head, None, 19, 30, now));
    assert!(narrow.iter().any(|line| line == "Goal: list the"));
    assert!(narrow.iter().any(|line| line == "files in the"));

    let mut panel = AgentsPanel::new(key());
    assert_eq!(panel.handle(Action::AgentsTail, &tree), None);
    let tail = TailView {
        text: Some("line two\nline three\n".to_owned()),
        truncated: true,
        ever_failed: false,
    };
    let lines = texts(&panel.render(&tree, &head, Some(&tail), 120, 30, now));
    assert!(lines.iter().any(|line| line
        == "Live transcript · \"list the files in the current directory\" (latest 16 KB; older lines cut)"),
        "{lines:?}");
    assert!(lines.iter().any(|line| line == "line two"), "{lines:?}");
    assert!(lines.iter().any(|line| line == "line three"), "{lines:?}");

    let tail = TailView {
        text: None,
        truncated: false,
        ever_failed: false,
    };
    let lines = texts(&panel.render(&tree, &head, Some(&tail), 120, 30, now));
    assert!(
        lines.iter().any(|line| line == "No live transcript yet."),
        "{lines:?}"
    );
    let tail = TailView {
        text: None,
        truncated: false,
        ever_failed: true,
    };
    let lines = texts(&panel.render(&tree, &head, Some(&tail), 120, 30, now));
    assert!(
        lines
            .iter()
            .any(|line| line == "Live transcript unavailable."),
        "{lines:?}"
    );

    let mut panel = AgentsPanel::new(key());
    assert_eq!(panel.handle(Action::AgentsSteer, &tree), None);
    panel.type_char('g');
    panel.type_char('o');
    let rendered = panel.render(&tree, &head, None, 120, 30, now);
    let flash = rendered
        .iter()
        .find(|line| {
            text(line).starts_with("Steer \"list the files in the current directory\": go")
        })
        .expect("the steer box shows the draft");
    assert!(
        flash.spans.iter().any(|span| span
            .style
            .add_modifier
            .contains(ratatui::style::Modifier::REVERSED)),
        "the caret is reversed"
    );

    // Steer refusals flash on the flash line.
    let mut tree = sample_tree();
    apply(
        &mut tree,
        "subagent.spawn_requested",
        payload("child-q", "queued goal"),
        20_000,
    );
    let mut panel = AgentsPanel::new(key());
    panel.handle(Action::AgentsDown, &tree);
    panel.handle(Action::AgentsDown, &tree);
    panel.handle(Action::AgentsDown, &tree);
    assert_eq!(panel.handle(Action::AgentsSteer, &tree), None);
    let lines = texts(&panel.render(&tree, &head, None, 120, 30, now));
    assert!(
        lines
            .iter()
            .any(|line| line == "\"queued goal\" has not started yet; stop it once it is running."),
        "a queued child cannot be steered: {lines:?}"
    );
}

#[test]
fn panel_keys_drive_modes() {
    use crossterm::event::{KeyCode as TermCode, KeyEvent, KeyModifiers};
    use talaria_app::subagents::SubagentAction;
    use talaria_tui::keys::{Key, KeyContext};

    let tree = sample_tree();
    let now = clock_ms(13_000);
    let head = header(on_with_caps());
    let mut panel = AgentsPanel::new(key());

    let lines = texts(&panel.render(&tree, &head, None, 160, 48, now));
    assert!(lines[3].starts_with("▸ "), "the first row starts selected");
    assert_eq!(panel.handle(Action::AgentsDown, &tree), None);
    let lines = texts(&panel.render(&tree, &head, None, 160, 48, now));
    assert!(lines[4].starts_with("▸ "), "down moves the selection");
    assert_eq!(panel.handle(Action::AgentsUp, &tree), None);
    let lines = texts(&panel.render(&tree, &head, None, 160, 48, now));
    assert!(lines[3].starts_with("▸ "), "up moves it back");
    assert_eq!(panel.handle(Action::AgentsBottom, &tree), None);
    let lines = texts(&panel.render(&tree, &head, None, 160, 48, now));
    assert!(lines[5].starts_with("▸ "), "bottom jumps to the last row");
    assert_eq!(panel.handle(Action::AgentsTop, &tree), None);
    let lines = texts(&panel.render(&tree, &head, None, 160, 48, now));
    assert!(lines[3].starts_with("▸ "), "top jumps to the first row");

    assert_eq!(
        panel.handle(Action::AgentsStop, &tree),
        Some(SubagentAction::Stop("child-1".to_owned()))
    );
    assert_eq!(
        panel.handle(Action::AgentsStopAll, &tree),
        Some(SubagentAction::StopAll)
    );
    let lines = texts(&panel.render(&tree, &head, None, 160, 48, now));
    assert!(
        lines
            .last()
            .is_some_and(|footer| footer.contains("X again to stop all")),
        "with X armed the hint reads X again: {lines:?}"
    );
    // The second press confirms: ConfirmStopAll is only producible here.
    assert_eq!(
        panel.handle(Action::AgentsStopAll, &tree),
        Some(SubagentAction::ConfirmStopAll)
    );

    assert_eq!(panel.handle(Action::AgentsTail, &tree), None);
    let tail = TailView {
        text: Some("line two\n".to_owned()),
        truncated: false,
        ever_failed: false,
    };
    let lines = texts(&panel.render(&tree, &head, Some(&tail), 160, 48, now));
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("Live transcript · ")),
        "{lines:?}"
    );
    assert_eq!(
        panel.handle(Action::AgentsStop, &tree),
        Some(SubagentAction::Stop("child-1".to_owned())),
        "in Tail, x stops the shown row"
    );
    assert_eq!(panel.handle(Action::AgentsBack, &tree), None);
    let lines = texts(&panel.render(&tree, &head, None, 160, 48, now));
    assert!(
        lines[3].starts_with("▸ ◐ "),
        "esc goes back to List: {lines:?}"
    );

    // p switches to the confirmation; y and n answer it.
    assert_eq!(
        panel.handle(Action::AgentsPause, &tree),
        Some(SubagentAction::RequestPause)
    );
    let lines = texts(&panel.render(&tree, &head, None, 160, 48, now));
    assert!(
        lines.iter().any(|line| line
            == "Pause new subagents for every session on this Hermes gateway? 2 running now will continue. y/n"),
        "the pause confirmation names the running count: {lines:?}"
    );
    // y, n and esc answer through typed characters and return to List. The
    // delivery of ConfirmPause(true) to the hub needs a channel the panel
    // signatures do not name yet; the mode half is pinned here.
    panel.type_char('n');
    let lines = texts(&panel.render(&tree, &head, None, 160, 48, now));
    assert!(
        lines[3].starts_with("▸ ◐ "),
        "n cancels back to List: {lines:?}"
    );

    // The panel never sees tab: moving across sessions belongs to the run loop,
    // which owns every attached key. With one key tab does nothing anywhere.
    assert_eq!(panel.handle(Action::AgentsNextSession, &tree), None);
    // Close keys return nothing: with no Close control, the run loop owns
    // closing too.
    assert_eq!(panel.handle(Action::AgentsClose, &tree), None);
    assert_eq!(panel.handle(Action::AgentsBack, &tree), None);

    // No other action may hold alt+s.
    let map = KeyMap::defaults();
    let pressed = Key::from(KeyEvent::new(TermCode::Char('s'), KeyModifiers::ALT));
    let holders: Vec<Action> = Action::ALL
        .iter()
        .filter(|action| {
            map.chords(**action)
                .iter()
                .any(|chord| chord.matches(&pressed))
        })
        .copied()
        .collect();
    assert_eq!(holders, vec![Action::AgentsPanel]);
    assert_eq!(
        map.resolve(&pressed, KeyContext::Composer),
        Some(Action::AgentsPanel)
    );
}

const EVIL_GOAL: &str = "evil \u{1b} goal \u{202e} end";
const EVIL_SHOWN: &str = "evil ␛ goal ‹U+202E› end";

#[test]
fn untrusted_text_is_literal() {
    let style = SubagentStyle::default();
    let mut tree = SubagentTree::new();
    start(&mut tree, "child-1", EVIL_GOAL, 1_000);
    let tool = with(
        with(
            payload("child-1", EVIL_GOAL),
            "tool_name",
            json!("Terminal"),
        ),
        "tool_preview",
        json!(EVIL_GOAL),
    );
    apply(&mut tree, "subagent.tool", tool, 1_100);

    let dock = SubagentDock::new(
        &tree,
        tree.counts(),
        None,
        on_with_caps(),
        Some("alt+s"),
        &style,
        3,
        48,
    );
    let lines = texts(&dock.lines(100));
    assert!(
        lines.iter().any(|line| line.contains(EVIL_SHOWN)),
        "dock: {lines:?}"
    );
    assert!(
        !lines.join("\n").contains('\u{1b}'),
        "no raw escape survives"
    );

    let panel = AgentsPanel::new(key());
    let lines = texts(&panel.render(
        &tree,
        &header(on_with_caps()),
        None,
        160,
        48,
        clock_ms(2_000),
    ));
    assert!(
        lines.iter().any(|line| line.contains(EVIL_SHOWN)),
        "panel: {lines:?}"
    );

    let mut panel = AgentsPanel::new(key());
    panel.handle(Action::AgentsDetail, &tree);
    let lines = texts(&panel.render(
        &tree,
        &header(on_with_caps()),
        None,
        120,
        30,
        clock_ms(2_000),
    ));
    assert!(
        lines
            .iter()
            .any(|line| line == &format!("Goal: {EVIL_SHOWN}")),
        "detail: {lines:?}"
    );

    let done = with(payload("child-1", EVIL_GOAL), "status", json!("completed"));
    apply(
        &mut tree,
        "subagent.complete",
        with(done, "summary", json!(EVIL_GOAL)),
        3_000,
    );
    let batches = tree.take_finished_batches();
    assert_eq!(batches.len(), 1);
    let lines = texts(&batch_block_lines(&batches[0], 100, &style));
    assert!(
        lines.iter().any(|line| line.contains(EVIL_SHOWN)),
        "block: {lines:?}"
    );
}

fn finished_batch() -> FinishedBatch {
    let mut tree = SubagentTree::new();
    let mut a = payload("child-a", "list the files in the current directory");
    a = with(a, "delegation_id", json!("deleg-1"));
    apply(&mut tree, "subagent.spawn_requested", a.clone(), 1_000);
    apply(&mut tree, "subagent.start", a, 1_001);
    let mut done_a = with(
        payload("child-a", "list the files in the current directory"),
        "status",
        json!("completed"),
    );
    done_a = with(done_a, "delegation_id", json!("deleg-1"));
    done_a = with(done_a, "duration_seconds", json!(6.0));
    done_a = with(done_a, "tool_count", json!(3));
    done_a = with(done_a, "summary", json!("Found 4 files\nplus more"));
    apply(&mut tree, "subagent.complete", done_a, 2_000);

    let mut b = payload("child-b", "read notes.txt");
    b = with(b, "delegation_id", json!("deleg-1"));
    apply(&mut tree, "subagent.spawn_requested", b.clone(), 3_000);
    apply(&mut tree, "subagent.start", b, 3_001);
    let mut done_b = with(
        payload("child-b", "read notes.txt"),
        "status",
        json!("completed"),
    );
    done_b = with(done_b, "delegation_id", json!("deleg-1"));
    done_b = with(done_b, "duration_seconds", json!(5.0));
    done_b = with(done_b, "tool_count", json!(2));
    done_b = with(done_b, "summary", json!("Read it twice"));
    apply(&mut tree, "subagent.complete", done_b, 4_000);

    let mut c = payload("child-c", "summarise the findings");
    c = with(c, "delegation_id", json!("deleg-1"));
    apply(&mut tree, "subagent.spawn_requested", c.clone(), 5_000);
    apply(&mut tree, "subagent.start", c, 5_001);
    let mut done_c = with(
        payload("child-c", "summarise the findings"),
        "status",
        json!("failed"),
    );
    done_c = with(done_c, "delegation_id", json!("deleg-1"));
    done_c = with(done_c, "duration_seconds", json!(8.0));
    done_c = with(done_c, "tool_count", json!(1));
    done_c = with(done_c, "summary", json!("notes.txt not found"));
    apply(&mut tree, "subagent.complete", done_c, 6_000);

    let mut batches = tree.take_finished_batches();
    assert_eq!(batches.len(), 1);
    batches.pop().expect("one batch")
}

/// A card row: the left text, then the right text ending at the last column.
fn split_row(left: &str, right: &str, width: usize) -> String {
    let gap = width - left.width() - right.width();
    format!("{left}{}{right}", " ".repeat(gap))
}

#[test]
fn batch_block_exact_lines() {
    let style = SubagentStyle::default();
    let batch = finished_batch();
    assert_eq!(
        texts(&batch_block_lines(&batch, 100, &style)),
        vec![
            "⎇ Subagents · 3 finished · 2 done · 1 failed · longest 8s".to_owned(),
            split_row(
                "  ✓ list the files in the current directory",
                "minimax-m3.1-flash · 6s",
                100
            ),
            "    Found 4 files plus more".to_owned(),
            split_row("  ✓ read notes.txt", "minimax-m3.1-flash · 5s", 100),
            "    Read it twice".to_owned(),
            split_row("  ✗ summarise the findings", "minimax-m3.1-flash · 8s", 100),
            "    failed: notes.txt not found".to_owned(),
        ]
    );

    let mut mixed = batch.clone();
    mixed.rows[0].0.state = talaria_core::subagents::RowState::Interrupted;
    mixed.rows[1].0.state = talaria_core::subagents::RowState::Gone;
    assert_eq!(
        texts(&batch_block_lines(&mixed, 100, &style))[0],
        "⎇ Subagents · 3 finished · 2 failed · 1 stopped · longest 8s",
        "finished counts every terminal child; done, failed and stopped are subsets shown when nonzero"
    );

    let mut tree = SubagentTree::new();
    for n in 0..25 {
        let id = format!("child-{n:02}");
        let mut body = payload(&id, &format!("goal {n:02}"));
        body = with(body, "delegation_id", json!("deleg-25"));
        apply(
            &mut tree,
            "subagent.spawn_requested",
            body.clone(),
            1_000 + n * 10,
        );
        apply(&mut tree, "subagent.start", body, 1_001 + n * 10);
        let mut done = with(
            payload(&id, &format!("goal {n:02}")),
            "status",
            json!("completed"),
        );
        done = with(done, "delegation_id", json!("deleg-25"));
        apply(&mut tree, "subagent.complete", done, 2_000 + n * 10);
    }
    let batches = tree.take_finished_batches();
    assert_eq!(batches.len(), 1);
    let lines = texts(&batch_block_lines(&batches[0], 100, &style));
    assert_eq!(lines.len(), 12, "the header, 10 children, the more line");
    assert_eq!(lines[11], "  … +15 more");

    // Nested batches indent two spaces per level past the root.
    let mut tree = SubagentTree::new();
    let mut root = payload("root", "root goal");
    root = with(root, "delegation_id", json!("deleg-nest"));
    apply(&mut tree, "subagent.spawn_requested", root.clone(), 1_000);
    apply(&mut tree, "subagent.start", root, 1_001);
    let mut child = with(payload("child", "child goal"), "parent_id", json!("root"));
    child = with(child, "delegation_id", json!("deleg-nest"));
    apply(&mut tree, "subagent.spawn_requested", child.clone(), 2_000);
    apply(&mut tree, "subagent.start", child, 2_001);
    let mut done_child = with(payload("child", "child goal"), "status", json!("completed"));
    done_child = with(done_child, "delegation_id", json!("deleg-nest"));
    apply(&mut tree, "subagent.complete", done_child, 3_000);
    let mut done_root = with(payload("root", "root goal"), "status", json!("completed"));
    done_root = with(done_root, "delegation_id", json!("deleg-nest"));
    apply(&mut tree, "subagent.complete", done_root, 4_000);
    let batches = tree.take_finished_batches();
    assert_eq!(batches.len(), 1);
    let lines = texts(&batch_block_lines(&batches[0], 100, &style));
    assert_eq!(lines.len(), 3);
    assert!(lines[1].starts_with("  ✓ root goal"), "{}", lines[1]);
    assert!(lines[2].starts_with("    ✓ child goal"), "{}", lines[2]);
}

const NAMES: [&str; 10] = [
    "riemann",
    "p-vs-np",
    "navier-stokes",
    "collatz",
    "goldbach",
    "abc",
    "bsd",
    "erdos-straus",
    "twin-primes",
    "perfect",
];

fn shared_goal(name: &str) -> String {
    format!("Run and test the `{name}` demonstration of the calc CLI, then report the result.")
}

const SHORT_GOAL: &str = "Run the `riemann` demonstration and report back.";

const SHARED_CAPTION: &str =
    "Task: Run and test the … demonstration of the calc CLI, then report the result.";

/// Ten live children whose goals differ in one word, like a fan-out run.
fn shared_goal_tree() -> SubagentTree {
    let mut tree = SubagentTree::new();
    for (n, name) in NAMES.iter().enumerate() {
        start(
            &mut tree,
            &format!("child-{n}"),
            &shared_goal(name),
            1_000 + n as u64 * 10,
        );
    }
    tree
}

#[test]
fn panel_list_shows_the_differing_part_of_shared_goals() {
    let tree = shared_goal_tree();
    let panel = AgentsPanel::new(key());
    let lines = texts(&panel.render(
        &tree,
        &header(on_with_caps()),
        None,
        148,
        48,
        clock_ms(17_000),
    ));
    assert_eq!(
        lines.iter().filter(|line| line.contains("Task: ")).count(),
        1,
        "the shared words appear once: {lines:?}"
    );
    assert!(lines.contains(&SHARED_CAPTION.to_owned()), "{lines:?}");
    for name in NAMES {
        let rows: Vec<_> = lines
            .iter()
            .filter(|line| line.contains(&format!("`{name}`")))
            .collect();
        assert_eq!(rows.len(), 1, "one row for {name}: {lines:?}");
        assert!(!rows[0].contains("Run and test"), "{}", rows[0]);
        assert!(!rows[0].contains("…"), "no cut hides the name: {}", rows[0]);
    }
}

#[test]
fn panel_goals_that_share_nothing_keep_their_full_text() {
    // A single row has no shared text to drop.
    let mut tree = SubagentTree::new();
    start(&mut tree, "only", SHORT_GOAL, 1_000);
    let panel = AgentsPanel::new(key());
    let lines = texts(&panel.render(
        &tree,
        &header(on_with_caps()),
        None,
        148,
        48,
        clock_ms(2_000),
    ));
    assert!(
        lines.iter().any(|line| line.contains(SHORT_GOAL)),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|line| line.contains("Task: ")),
        "{lines:?}"
    );

    // Rows with identical goals stay whole too.
    let mut tree = SubagentTree::new();
    for n in 0..3 {
        start(&mut tree, &format!("c{n}"), SHORT_GOAL, 1_000 + n);
    }
    let lines = texts(&panel.render(
        &tree,
        &header(on_with_caps()),
        None,
        148,
        48,
        clock_ms(2_000),
    ));
    let whole = lines
        .iter()
        .filter(|line| line.contains(SHORT_GOAL))
        .count();
    assert_eq!(whole, 3, "{lines:?}");
    assert!(
        !lines.iter().any(|line| line.contains("Task: ")),
        "{lines:?}"
    );
}

#[test]
fn panel_nested_rows_keep_indent_and_columns_aligned() {
    let mut tree = SubagentTree::new();
    start(
        &mut tree,
        "root",
        "Plan the demonstration run for all of the demo tools",
        1_000,
    );
    for (n, name) in ["alpha", "beta"].into_iter().enumerate() {
        let body = with(
            payload(&format!("kid-{n}"), &format!("Check `{name}` sample")),
            "parent_id",
            json!("root"),
        );
        apply(
            &mut tree,
            "subagent.spawn_requested",
            body.clone(),
            2_000 + n as u64,
        );
        apply(&mut tree, "subagent.start", body, 2_100 + n as u64);
    }
    let panel = AgentsPanel::new(key());
    let lines = texts(&panel.render(
        &tree,
        &header(on_with_caps()),
        None,
        148,
        48,
        clock_ms(9_000),
    ));
    let row = |needle: &str| {
        lines
            .iter()
            .find(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("no row with {needle}: {lines:?}"))
            .clone()
    };
    let root = row("Plan the demonstration");
    let alpha = row("`alpha`");
    let beta = row("`beta`");
    assert!(root.starts_with("▸ ◐ Plan"), "{root}");
    assert!(alpha.starts_with("    ◐ Check `alpha` sample"), "{alpha}");
    assert!(beta.starts_with("    ◐ Check `beta` sample"), "{beta}");
    // The activity column starts at the same place on every row.
    let column = |line: &str| line.find("starting").map(|at| line[..at].width());
    assert!(column(&root).is_some());
    assert_eq!(column(&root), column(&alpha), "{root} / {alpha}");
    assert_eq!(column(&alpha), column(&beta));
    assert!(
        lines.iter().all(|line| !line.contains("Task: ")),
        "the root goal shares no text with its children, so no caption: {lines:?}"
    );
}

#[test]
fn panel_activity_skips_batched_progress() {
    let mut tree = SubagentTree::new();
    start(&mut tree, "a", "list the files", 1_000);
    let tool = with(
        with(
            payload("a", "list the files"),
            "tool_name",
            json!("terminal"),
        ),
        "tool_preview",
        json!("./calc run riemann"),
    );
    apply(&mut tree, "subagent.tool", tool, 1_100);
    let batch = with(
        payload("a", "list the files"),
        "text",
        json!("🔀 [set 1 · 3/10] terminal, read_file"),
    );
    apply(&mut tree, "subagent.progress", batch, 1_200);
    // A second child has only the batched line so far.
    start(&mut tree, "b", "read the notes", 2_000);
    let batch = with(
        payload("b", "read the notes"),
        "text",
        json!("🔀 [set 1 · 4/10] terminal, read_file"),
    );
    apply(&mut tree, "subagent.progress", batch, 2_100);

    let panel = AgentsPanel::new(key());
    let lines = texts(&panel.render(
        &tree,
        &header(on_with_caps()),
        None,
        148,
        48,
        clock_ms(5_000),
    ));
    let first = lines
        .iter()
        .find(|l| l.contains("list the files"))
        .expect("row a");
    assert!(
        first
            .trim_end()
            .ends_with("terminal(\"./calc run riemann\")"),
        "{first}"
    );
    let second = lines
        .iter()
        .find(|l| l.contains("read the notes"))
        .expect("row b");
    assert!(
        second.trim_end().ends_with("terminal, read_file"),
        "{second}"
    );
    for line in [first, second] {
        assert!(!line.contains("[set"), "{line}");
        assert!(!line.contains('🔀'), "{line}");
    }

    let mut panel = AgentsPanel::new(key());
    panel.handle(Action::AgentsDetail, &tree);
    let lines = texts(&panel.render(
        &tree,
        &header(on_with_caps()),
        None,
        120,
        40,
        clock_ms(5_000),
    ));
    assert!(
        lines.iter().any(|l| l == "terminal, read_file"),
        "{lines:?}"
    );
    assert!(lines.iter().all(|l| !l.contains("[set")), "{lines:?}");

    // The dock shows the same readable line.
    let style = SubagentStyle::default();
    let dock = SubagentDock::new(
        &tree,
        tree.counts(),
        None,
        on_with_caps(),
        None,
        &style,
        3,
        48,
    );
    let lines = texts(&dock.lines(100));
    assert!(
        lines
            .iter()
            .all(|l| !l.contains("[set") && !l.contains('🔀')),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.ends_with("terminal(\"./calc run riemann\")")),
        "{lines:?}"
    );
}

#[test]
fn panel_selected_row_keeps_glyph_colour() {
    use ratatui::style::Modifier;
    let tree = sample_tree();
    let style = SubagentStyle::default();
    let panel = AgentsPanel::new(key());
    let lines = panel.render(
        &tree,
        &header(on_with_caps()),
        None,
        160,
        48,
        clock_ms(13_000),
    );
    let selected = lines
        .iter()
        .find(|line| text(line).starts_with("▸ "))
        .expect("selected row");
    let glyph = selected
        .spans
        .iter()
        .position(|span| span.content == "◐")
        .expect("the glyph has a span of its own");
    assert_eq!(selected.spans[glyph].style.fg, style.running.fg);
    assert!(
        !selected.spans[glyph]
            .style
            .add_modifier
            .contains(Modifier::REVERSED)
    );
    for span in &selected.spans[..glyph] {
        assert!(
            !span.style.add_modifier.contains(Modifier::REVERSED),
            "{span:?}"
        );
    }
    assert!(glyph + 1 < selected.spans.len());
    for span in &selected.spans[glyph + 1..] {
        assert!(
            span.style.add_modifier.contains(Modifier::REVERSED),
            "{span:?}"
        );
    }
    assert_eq!(selected.width(), 160, "the bar runs to the edge");
    for line in lines.iter().filter(|l| text(l).starts_with("  ◐ ")) {
        assert!(
            line.spans
                .iter()
                .all(|s| !s.style.add_modifier.contains(Modifier::REVERSED)),
            "only the selected row is a bar"
        );
    }
}

#[test]
fn panel_hides_model_column_when_shared() {
    let mut tree = SubagentTree::new();
    start(&mut tree, "a", "list the files", 1_000);
    start(&mut tree, "b", "read the notes", 1_100);
    let panel = AgentsPanel::new(key());
    let lines = texts(&panel.render(
        &tree,
        &header(on_with_caps()),
        None,
        148,
        48,
        clock_ms(5_000),
    ));
    assert!(lines.iter().all(|l| !l.contains("Model")), "{lines:?}");
    assert_eq!(
        lines
            .iter()
            .filter(|l| l.contains("minimax-m3.1-flash"))
            .count(),
        1,
        "the shared model is named once, in the header: {lines:?}"
    );
    assert!(
        lines[1].ends_with("model minimax-m3.1-flash · effort ?"),
        "{}",
        lines[1]
    );

    // Once the rows differ the column is back and the header stops naming one.
    let other = with(
        payload("c", "scan the logs"),
        "model",
        json!("other-model-2"),
    );
    apply(&mut tree, "subagent.spawn_requested", other.clone(), 2_000);
    apply(&mut tree, "subagent.start", other, 2_001);
    let lines = texts(&panel.render(
        &tree,
        &header(on_with_caps()),
        None,
        148,
        48,
        clock_ms(5_000),
    ));
    assert!(!lines[1].contains("model "), "{}", lines[1]);
    assert!(lines[2].contains("Model"), "{}", lines[2]);
    assert!(
        lines
            .iter()
            .any(|l| l.contains("scan the logs") && l.contains("other-model-2"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("list the files") && l.contains("minimax-m3.1-flash"))
    );
}

#[test]
fn panel_header_counts_only_what_is_nonzero() {
    let tree = sample_tree();
    let panel = AgentsPanel::new(key());
    let lines = texts(&panel.render(
        &tree,
        &header(Spawning::Unknown),
        None,
        120,
        48,
        clock_ms(5_000),
    ));
    assert!(lines[0].ends_with("2 running · 1 finished"), "{}", lines[0]);
    assert_eq!(
        lines[1],
        "Spawning state unknown · model minimax-m3.1-flash · effort ?"
    );
    let lines = texts(&panel.render(
        &tree,
        &header(Spawning::Paused(None)),
        None,
        120,
        48,
        clock_ms(5_000),
    ));
    assert!(
        lines[1].starts_with("Spawning paused for all sessions"),
        "{}",
        lines[1]
    );
}

fn batch_of(rows: &[(&str, &str, &str)]) -> FinishedBatch {
    let mut tree = SubagentTree::new();
    for (n, (goal, status, summary)) in rows.iter().enumerate() {
        let id = format!("child-{n}");
        let mut body = with(payload(&id, goal), "delegation_id", json!("deleg-x"));
        apply(
            &mut tree,
            "subagent.spawn_requested",
            body.clone(),
            1_000 + n as u64 * 10,
        );
        apply(
            &mut tree,
            "subagent.start",
            body.clone(),
            1_001 + n as u64 * 10,
        );
        body = with(body, "status", json!(status));
        body = with(body, "duration_seconds", json!(6.0));
        body = with(body, "tool_count", json!(3));
        body = with(body, "summary", json!(summary));
        apply(&mut tree, "subagent.complete", body, 2_000 + n as u64 * 10);
    }
    let mut batches = tree.take_finished_batches();
    assert_eq!(batches.len(), 1);
    batches.pop().expect("one batch")
}

#[test]
fn batch_block_shows_verdict_not_raw_json() {
    let style = SubagentStyle::default();
    let batch = batch_of(&[
        (
            "list the files",
            "completed",
            "{\n  \"item\": \"alpha\",\n  \"verdict\": \"pass\",\n  \"evidence\": [\"cut mid",
        ),
        (
            "read the notes",
            "completed",
            "{\n  \"problem_id\": \"p\",\n  \"notes\": \"cut",
        ),
        (
            "scan the logs",
            "failed",
            "{\"verdict\": \"fail\", \"why\": \"cut",
        ),
        (
            "write a poem",
            "completed",
            "Wrote the poem. Then checked the rhyme.\nMore",
        ),
    ]);
    let lines = texts(&batch_block_lines(&batch, 100, &style));
    let meta = "minimax-m3.1-flash · 6s";
    assert_eq!(
        lines[1..],
        [
            split_row("  ✓ list the files", meta, 100),
            "    verdict: pass".to_owned(),
            split_row("  ✓ read the notes", meta, 100),
            "    JSON result".to_owned(),
            split_row("  ✗ scan the logs", meta, 100),
            "    failed: verdict: fail".to_owned(),
            split_row("  ✓ write a poem", meta, 100),
            "    Wrote the poem. Then checked the rhyme. More".to_owned(),
        ]
    );
    assert!(lines.iter().all(|l| !l.contains('{')), "{lines:?}");
}

#[test]
fn batch_block_drops_shared_goal_words() {
    let style = SubagentStyle::default();
    let goals: Vec<String> = ["alpha", "beta", "gamma"]
        .iter()
        .map(|n| shared_goal(n))
        .collect();
    let batch = batch_of(&[
        (&goals[0], "completed", "Passed"),
        (&goals[1], "completed", "Passed"),
        (&goals[2], "failed", "Broke"),
    ]);
    let lines = texts(&batch_block_lines(&batch, 100, &style));
    let meta = "minimax-m3.1-flash · 6s";
    assert_eq!(
        lines,
        [
            "⎇ Subagents · 3 finished · 2 done · 1 failed · longest 6s".to_owned(),
            format!("  {SHARED_CAPTION}"),
            split_row("  ✓ `alpha`", meta, 100),
            "    Passed".to_owned(),
            split_row("  ✓ `beta`", meta, 100),
            "    Passed".to_owned(),
            split_row("  ✗ `gamma`", meta, 100),
            "    failed: Broke".to_owned(),
        ]
    );
}

#[test]
fn dock_shows_short_labels_and_one_caption() {
    let style = SubagentStyle::default();
    let tree = shared_goal_tree();
    let dock = SubagentDock::new(
        &tree,
        tree.counts(),
        None,
        on_with_caps(),
        None,
        &style,
        3,
        48,
    );
    let lines = texts(&dock.lines(100));
    assert_eq!(lines[0], "⎇ Subagents · 10 running");
    assert_eq!(lines[1], format!("  {SHARED_CAPTION}"));
    assert_eq!(
        lines[2],
        "  ◐ working  `riemann` · minimax-m3.1-flash · effort ?"
    );
    assert_eq!(
        lines[3],
        "  ◐ working  `p-vs-np` · minimax-m3.1-flash · effort ?"
    );
    assert_eq!(
        lines[4],
        "  ◐ working  `navier-stokes` · minimax-m3.1-flash · effort ?"
    );
    assert_eq!(lines[5], "  … +7 more");
}

#[test]
fn a_quiet_child_keeps_its_route_and_resumes_animation_on_activity() {
    use talaria_tui::{subagents::AgentClock, theme::Motion};
    let mut tree = SubagentTree::new();
    let goal = "Execute the guide at /tmp/example/assignments/layout-review/prompt.txt and return the result.";
    apply(
        &mut tree,
        "subagent.start",
        with(payload("a", goal), "child_session_id", json!("child-a")),
        0,
    );
    assert!(tree.set_child_route(
        "a",
        "child-a",
        "muse-spark-1.3-contributor".into(),
        "max".into()
    ));
    apply(
        &mut tree,
        "subagent.spawn_requested",
        with(
            payload("b", "Count bookmarks."),
            "delegation_id",
            json!("next-batch"),
        ),
        0,
    );
    let style = SubagentStyle::default();
    let draw = |tree: &SubagentTree, ms, motion, width| {
        let dock = SubagentDock::new(
            tree,
            tree.counts(),
            None,
            Spawning::Unknown,
            None,
            &style,
            3,
            24,
        )
        .with_clock(AgentClock { now_ms: ms, motion });
        assert_eq!(
            dock.wake_after_ms(width, 1),
            None,
            "the header alone stays still"
        );
        (texts(&dock.lines(width)), dock.wake_after_ms(width, 6))
    };
    let (first, _) = draw(&tree, 0, Motion::Full, 100);
    let (next, _) = draw(&tree, 240, Motion::Full, 100);
    let row = |lines: &[String], label: &str| {
        lines
            .iter()
            .position(|s| s.contains(label))
            .unwrap_or_else(|| panic!("missing {label}: {lines:?}"))
    };
    let job = row(&first, "layout-review");
    let queued = row(&first, "Count bookmarks");
    assert!(
        first[job].contains("◐ working  layout-review") && next[job].contains("◓ working"),
        "{first:?} / {next:?}"
    );
    assert_eq!(first[queued], next[queued], "queued children stay still");
    assert!(first[job].contains("muse-spark-1.3-contributor · effort max"));
    assert!(!first[job].contains("/tmp"));
    let (quiet, wake) = draw(&tree, 33_000, Motion::Full, 100);
    assert!(quiet[job].contains("◌ quiet 33s  layout-review"));
    assert_eq!(wake, Some(1000));
    let (compact, _) = draw(&tree, 33_000, Motion::Reduced, 40);
    let narrow_job = row(&compact, "layout-review");
    assert!(compact[narrow_job].contains("quiet 33s"));
    assert!(
        compact[narrow_job + 1].contains("muse-spark")
            && compact[narrow_job + 1].ends_with("effort max")
    );
    apply(
        &mut tree,
        "subagent.tool",
        with(payload("a", goal), "tool_name", json!("read_file")),
        34_000,
    );
    let (resumed, wake) = draw(&tree, 34_000, Motion::Reduced, 100);
    assert!(resumed[job].contains("◐ working") && resumed[job].contains("read_file"));
    assert_eq!(
        wake,
        Some(30_000),
        "reduced motion waits for the next state change"
    );
    let mut panel = AgentsPanel::new(key());
    if panel.selected_id(&tree).as_deref() != Some("a") {
        panel.handle(Action::AgentsDown, &tree);
    }
    panel.handle(Action::AgentsDetail, &tree);
    let detail = texts(&panel.render(
        &tree,
        &header(on_with_caps()),
        None,
        125,
        30,
        clock_ms(34_000),
    ));
    assert!(detail.iter().any(|l| l.contains(goal)));
    assert!(detail.iter().any(|l| l == "Reasoning effort: max"));
    apply(
        &mut tree,
        "subagent.complete",
        with(payload("a", goal), "status", json!("completed")),
        35_000,
    );
    assert_eq!(draw(&tree, 36_000, Motion::Full, 100).1, None);
    let batch = tree.take_finished_batches().pop().expect("finished agent");
    let card = texts(&batch_block_lines(&batch, 100, &style));
    assert!(
        card[1].starts_with("  ✓ layout-review")
            && card[1].ends_with("muse-spark-1.3-contributor · effort max"),
        "{card:?}"
    );
}

const PARSER_SUMMARY: &str = "Wrote the parser in src/parse.rs and added three unit tests. All of them pass, and the existing suite still passes after the change, so nothing else needed touching. The lexer was left alone because its tests already cover the new tokens.";

/// One delegation's three children: a JSON reply, a long reply that wrote files, and a failure.
fn card_batch() -> FinishedBatch {
    type Child<'a> = (
        &'a str,
        &'a str,
        &'a str,
        f64,
        &'a str,
        Option<(i64, i64)>,
        &'a [&'a str],
    );
    let children: [Child<'_>; 3] = [
        (
            "child-a",
            "read the notes",
            "completed",
            5.0,
            "{\n  \"item\": \"notes\",\n  \"verdict\": \"pass\",\n  \"evidence\": [\"cut mid",
            Some((1_200, 300)),
            &[],
        ),
        (
            "child-b",
            "write the parser",
            "completed",
            72.0,
            PARSER_SUMMARY,
            Some((5_000, 2_000)),
            &["src/parse.rs", "src/lib.rs"],
        ),
        (
            "child-c",
            "summarise the findings",
            "failed",
            8.0,
            "notes.txt not found in the working directory",
            None,
            &[],
        ),
    ];
    let mut tree = SubagentTree::new();
    for (n, (id, goal, status, seconds, summary, tokens, written)) in
        children.into_iter().enumerate()
    {
        let ms = 1_000 * (n as u64 + 1);
        let body = with(payload(id, goal), "delegation_id", json!("deleg-card"));
        apply(&mut tree, "subagent.spawn_requested", body.clone(), ms);
        apply(&mut tree, "subagent.start", body.clone(), ms + 1);
        let mut done = with(body, "status", json!(status));
        done = with(done, "duration_seconds", json!(seconds));
        done = with(done, "tool_count", json!(3));
        done = with(done, "summary", json!(summary));
        if let Some((input, output)) = tokens {
            done = with(done, "input_tokens", json!(input));
            done = with(done, "output_tokens", json!(output));
        }
        if !written.is_empty() {
            done = with(done, "files_written", json!(written));
        }
        apply(&mut tree, "subagent.complete", done, 10_000 + ms);
    }
    let mut batches = tree.take_finished_batches();
    assert_eq!(batches.len(), 1);
    batches.pop().expect("one finished delegation")
}

#[test]
fn a_finished_delegation_is_one_card_with_each_result_on_its_own_lines() {
    let style = SubagentStyle::default();
    let batch = card_batch();
    let wide_header =
        "⎇ Subagents · 3 finished · 2 done · 1 failed · longest 1m 12s · 8.5k+ tokens";
    let row = |left: &str, right: &str, width: usize| split_row(left, right, width);
    assert_eq!(
        texts(&batch_block_lines(&batch, 120, &style)),
        vec![
            wide_header.to_owned(),
            row("  ✓ read the notes", "minimax-m3.1-flash · 5s", 120),
            "    verdict: pass".to_owned(),
            row("  ✓ write the parser", "minimax-m3.1-flash · 1m 12s", 120),
            "    Wrote the parser in src/parse.rs and added three unit tests. All of them pass, and the existing suite still passes".to_owned(),
            "    after the change, so nothing else needed touching. The lexer was left alone because its tests already cover the new".to_owned(),
            "    tokens.".to_owned(),
            "    files written: 2".to_owned(),
            row("  ✗ summarise the findings", "minimax-m3.1-flash · 8s", 120),
            "    failed: notes.txt not found in the working directory".to_owned(),
        ]
    );
    assert_eq!(
        texts(&batch_block_lines(&batch, 80, &style)),
        vec![
            wide_header.to_owned(),
            row("  ✓ read the notes", "minimax-m3.1-flash · 5s", 80),
            "    verdict: pass".to_owned(),
            row("  ✓ write the parser", "minimax-m3.1-flash · 1m 12s", 80),
            "    Wrote the parser in src/parse.rs and added three unit tests. All of them"
                .to_owned(),
            "    pass, and the existing suite still passes after the change, so nothing else"
                .to_owned(),
            "    needed touching. The lexer was left alone because its tests already cover…"
                .to_owned(),
            "    files written: 2".to_owned(),
            row("  ✗ summarise the findings", "minimax-m3.1-flash · 8s", 80),
            "    failed: notes.txt not found in the working directory".to_owned(),
        ]
    );
    assert_eq!(
        texts(&batch_block_lines(&batch, 60, &style)),
        vec![
            "⎇ Subagents · 3 finished · 2 done · 1 failed".to_owned(),
            "  longest 1m 12s · 8.5k+ tokens".to_owned(),
            row("  ✓ read the notes", "minimax-m3.1-flash · 5s", 60),
            "    verdict: pass".to_owned(),
            row("  ✓ write the parser", "minimax-m3.1-flash · 1m 12s", 60),
            "    Wrote the parser in src/parse.rs and added three unit".to_owned(),
            "    tests. All of them pass, and the existing suite still".to_owned(),
            "    passes after the change, so nothing else needed…".to_owned(),
            "    files written: 2".to_owned(),
            row("  ✗ summarise the findings", "minimax-m3.1-flash · 8s", 60),
            "    failed: notes.txt not found in the working directory".to_owned(),
        ],
        "the duration and tokens move to a second header line"
    );
    // Under 60 columns the model and duration stack under the goal; the summary still wraps.
    assert_eq!(
        texts(&batch_block_lines(&batch, 48, &style)),
        vec![
            "⎇ Subagents · 3 finished · 2 done · 1 failed",
            "  longest 1m 12s · 8.5k+ tokens",
            "  ✓ read the notes",
            "    minimax-m3.1-flash · 5s",
            "    verdict: pass",
            "  ✓ write the parser",
            "    minimax-m3.1-flash · 1m 12s",
            "    Wrote the parser in src/parse.rs and added",
            "    three unit tests. All of them pass, and the",
            "    existing suite still passes after the…",
            "    files written: 2",
            "  ✗ summarise the findings",
            "    minimax-m3.1-flash · 8s",
            "    failed: notes.txt not found in the working",
            "    directory",
        ]
    );
    // The model and duration are dimmed, inline and stacked alike.
    for (width, at) in [(80, 1), (48, 3)] {
        let lines = batch_block_lines(&batch, width, &style);
        let meta = lines[at].spans.last().expect("a dimmed span");
        assert_eq!(meta.content, "minimax-m3.1-flash · 5s", "at {width}");
        assert_eq!(meta.style, style.hint, "at {width}");
    }
}

#[test]
fn a_card_of_twelve_children_shows_ten_and_counts_the_rest() {
    let style = SubagentStyle::default();
    let goals: Vec<String> = (1..=12).map(|n| format!("check item {n:02}")).collect();
    let rows: Vec<(&str, &str, &str)> = goals
        .iter()
        .map(|goal| (goal.as_str(), "completed", "Passed"))
        .collect();
    let batch = batch_of(&rows);
    let lines = texts(&batch_block_lines(&batch, 80, &style));
    assert_eq!(
        lines.len(),
        1 + 10 * 2 + 1,
        "the header, ten children of two lines each, the more line: {lines:?}"
    );
    assert_eq!(lines[0], "⎇ Subagents · 12 finished · 12 done · longest 6s");
    assert_eq!(
        lines[19],
        split_row("  ✓ check item 10", "minimax-m3.1-flash · 6s", 80)
    );
    assert_eq!(lines[21], "  … +2 more");
}

/// Two delegations in flight: `deleg-a` with two children, `deleg-b` with one, started
/// between them.
fn two_delegations_tree(goal_a: &str, goal_a2: &str) -> SubagentTree {
    let mut tree = SubagentTree::new();
    for (n, (id, goal, deleg)) in [
        ("a-1", goal_a, "deleg-a"),
        ("b-1", "write the parser", "deleg-b"),
        ("a-2", goal_a2, "deleg-a"),
    ]
    .into_iter()
    .enumerate()
    {
        let ms = 1_000 * (n as u64 + 1);
        let body = with(payload(id, goal), "delegation_id", json!(deleg));
        apply(&mut tree, "subagent.spawn_requested", body.clone(), ms);
        apply(&mut tree, "subagent.start", body, ms + 1);
    }
    tree
}

#[test]
fn a_dock_with_two_delegations_running_draws_one_heading_per_delegation() {
    use talaria_tui::{subagents::AgentClock, theme::Motion};
    let style = SubagentStyle::default();
    let mut tree = two_delegations_tree("list the files", "read notes");
    fn dock<'a>(tree: &'a SubagentTree, style: &'a SubagentStyle, rows: u16) -> SubagentDock<'a> {
        SubagentDock::new(
            tree,
            tree.counts(),
            None,
            on_with_caps(),
            Some("alt+s"),
            style,
            rows,
            48,
        )
        .with_clock(AgentClock {
            now_ms: 0,
            motion: Motion::Full,
        })
    }
    let route = "minimax-m3.1-flash · effort ?";
    let grouped = dock(&tree, &style, 5);
    assert_eq!(
        texts(&grouped.lines(80)),
        vec![
            "⎇ Subagents · 3 running · alt+s to open".to_owned(),
            "  call 1".to_owned(),
            format!("    ◐ working  list the files · {route}"),
            format!("    ◐ working  read notes · {route}"),
            "  call 2".to_owned(),
            format!("    ◐ working  write the parser · {route}"),
        ]
    );
    assert_eq!(grouped.height(80), 6);
    assert_eq!(
        grouped.lines(80)[1].style,
        style.hint,
        "the heading is dimmed"
    );
    assert_eq!(
        texts(&grouped.lines(50)),
        vec![
            "⎇ Subagents · 3 running · alt+s to open".to_owned(),
            "  call 1".to_owned(),
            "    ◐ working  list the files".to_owned(),
            format!("      {route}"),
            "    ◐ working  read notes".to_owned(),
            format!("      {route}"),
            "  call 2".to_owned(),
            "    ◐ working  write the parser".to_owned(),
            format!("      {route}"),
        ],
        "narrow widths stack each route under its child, inside the heading"
    );
    assert_eq!(grouped.height(50), 9);
    assert!(grouped.wake_after_ms(80, 3).is_some(), "one child fits");
    assert_eq!(
        grouped.wake_after_ms(80, 2),
        None,
        "the heading takes the only row under the header"
    );

    // A heading whose children are all past the row limit is not drawn.
    let capped = dock(&tree, &style, 2);
    assert_eq!(
        texts(&capped.lines(80)),
        vec![
            "⎇ Subagents · 3 running · alt+s to open".to_owned(),
            "  call 1".to_owned(),
            format!("    ◐ working  list the files · {route}"),
            format!("    ◐ working  read notes · {route}"),
            "  … +1 more".to_owned(),
        ]
    );
    assert_eq!(capped.height(80), 5);

    // Goals that share their wording head their group with that wording.
    let shared = two_delegations_tree(&shared_goal("alpha"), &shared_goal("beta"));
    assert_eq!(
        texts(&dock(&shared, &style, 5).lines(100)),
        vec![
            "⎇ Subagents · 3 running · alt+s to open".to_owned(),
            format!("  {SHARED_CAPTION}"),
            format!("    ◐ working  `alpha` · {route}"),
            format!("    ◐ working  `beta` · {route}"),
            "  call 2".to_owned(),
            format!("    ◐ working  write the parser · {route}"),
        ]
    );

    // One delegation left in flight draws the plain dock again.
    let done = with(
        with(
            payload("b-1", "write the parser"),
            "status",
            json!("completed"),
        ),
        "delegation_id",
        json!("deleg-b"),
    );
    apply(&mut tree, "subagent.complete", done, 9_000);
    assert_eq!(
        texts(&dock(&tree, &style, 5).lines(80)),
        vec![
            "⎇ Subagents · 2 running · alt+s to open".to_owned(),
            format!("  ◐ working  list the files · {route}"),
            format!("  ◐ working  read notes · {route}"),
        ]
    );
}

/// Goals with wide characters and a batched progress line.
fn wide_progress_tree() -> SubagentTree {
    let mut tree = SubagentTree::new();
    for (n, name) in ["甲乙", "👨\u{200d}👩\u{200d}👧", "gamma"]
        .into_iter()
        .enumerate()
    {
        let goal = format!("检查 the `{name}` sample of the demo tool, then 汇报 back");
        let id = format!("w{n}");
        start(&mut tree, &id, &goal, 1_000 + n as u64);
        let batch = with(
            payload(&id, &goal),
            "text",
            json!("🔀 [set 1 · 3/10] terminal, read_file"),
        );
        apply(&mut tree, "subagent.progress", batch, 1_500 + n as u64);
    }
    tree
}

mod widths {
    use proptest::prelude::*;
    use unicode_width::UnicodeWidthStr;

    use super::{clock_ms, header, live_tree, on_with_caps, sample_tree, texts};
    use talaria_tui::live::LiveSection;
    use talaria_tui::subagents::{AgentsPanel, SubagentDock, SubagentStyle, batch_block_lines};

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn no_row_wider_than_terminal(width in 0..200u16, height in 1..60u16) {
            let style = SubagentStyle::default();
            let tree = sample_tree();
            let live = live_tree(4);
            let key = super::key();

            let dock = SubagentDock::new(
                &live,
                live.counts(),
                None,
                on_with_caps(),
                Some("alt+s"),
                &style,
                3,
                height,
            );
            for line in dock.lines(width) {
                assert!(text_width(&line) <= width, "dock overflows at {width}");
            }
            if width >= 20 && height >= 3 {
                assert!(!dock.lines(width).is_empty(), "the dock draws at {width}x{height}");
            }

            let panel = AgentsPanel::new(key);
            let rendered = panel.render(&tree, &header(on_with_caps()), None, width, height, clock_ms(13_000));
            for line in &rendered {
                assert!(text_width(line) <= width, "panel overflows at {width}");
            }
            if width >= 20 && height >= 3 {
                assert!(!rendered.is_empty(), "the panel draws at {width}x{height}");
            }

            let batch = super::finished_batch();
            let block = batch_block_lines(&batch, width, &style);
            for line in &block {
                assert!(text_width(line) <= width, "block overflows at {width}");
            }
            if width >= 20 {
                assert!(!block.is_empty(), "the block draws at {width}");
            }
            let shared = super::shared_goal_tree();
            let wide = super::wide_progress_tree();
            for tree in [&shared, &wide] {
                let dock = SubagentDock::new(
                    tree,
                    tree.counts(),
                    None,
                    on_with_caps(),
                    Some("alt+s"),
                    &style,
                    3,
                    height,
                );
                for line in dock.lines(width) {
                    assert!(text_width(&line) <= width, "shared dock overflows at {width}");
                }
                let panel = AgentsPanel::new(super::key());
                for line in panel.render(tree, &header(on_with_caps()), None, width, height, clock_ms(13_000)) {
                    assert!(text_width(&line) <= width, "shared panel overflows at {width}");
                }
            }
            let batch = super::batch_of(&[
                ("Check 👨‍👩‍👧 sample 一 of the demo tool, then report back", "completed", "{\"verdict\": \"pass\"}"),
                ("Check 👨‍👦 sample 二 of the demo tool, then report back", "failed", "{\"x\": 1"),
            ]);
            for line in batch_block_lines(&batch, width, &style) {
                assert!(text_width(&line) <= width, "shared block overflows at {width}");
            }
            let _ = dock.height(width);
            let _ = texts(&block);
        }
    }

    fn text_width(line: &ratatui::text::Line<'static>) -> u16 {
        let text: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        u16::try_from(text.width()).unwrap_or(u16::MAX)
    }
}

/// One child of [`reported_batch`]: its id, status, summary and input and output tokens.
type Reported<'a> = (&'a str, &'a str, &'a str, Option<i64>, Option<i64>);

/// A finished delegation whose children report a status, a summary and their input and output
/// tokens, each only when given.
fn reported_batch(children: &[Reported<'_>]) -> FinishedBatch {
    let mut tree = SubagentTree::new();
    for (n, (id, status, summary, input, output)) in children.iter().enumerate() {
        let ms = 1_000 * (n as u64 + 1);
        let body = with(
            payload(id, &format!("check {id}")),
            "delegation_id",
            json!("deleg-reported"),
        );
        apply(&mut tree, "subagent.spawn_requested", body.clone(), ms);
        apply(&mut tree, "subagent.start", body.clone(), ms + 1);
        let mut done = with(body, "status", json!(status));
        done = with(done, "duration_seconds", json!(4.0));
        if !summary.is_empty() {
            done = with(done, "summary", json!(summary));
        }
        if let Some(input) = input {
            done = with(done, "input_tokens", json!(input));
        }
        if let Some(output) = output {
            done = with(done, "output_tokens", json!(output));
        }
        apply(&mut tree, "subagent.complete", done, 10_000 + ms);
    }
    tree.take_finished_batches()
        .pop()
        .expect("one finished delegation")
}

#[test]
fn a_failed_child_that_replied_in_json_keeps_its_reason() {
    let style = SubagentStyle::default();
    let batch = reported_batch(&[(
        "a",
        "failed",
        "{\"status\": \"failed\", \"error\": \"notes.txt is\\u001b[31m missing\u{202e}\"}",
        None,
        None,
    )]);
    let lines = texts(&batch_block_lines(&batch, 80, &style));
    assert_eq!(lines[2], "    status: failed", "{lines:#?}");
    assert!(
        lines[3].starts_with("    failed: notes.txt is") && lines[3].contains(" missing"),
        "the reason has its own line: {lines:#?}"
    );
    assert!(
        lines
            .iter()
            .all(|line| !line.chars().any(|c| c.is_control() || c == '\u{202e}')),
        "the reason is sanitized: {lines:#?}"
    );
    // Without a reason the verdict says what is known.
    let bare = reported_batch(&[("a", "failed", "{\"status\": \"failed\"}", None, None)]);
    assert_eq!(
        texts(&batch_block_lines(&bare, 80, &style))[2],
        "    failed: status: failed"
    );
}

#[test]
fn a_card_counts_only_the_tokens_its_children_reported() {
    let style = SubagentStyle::default();
    let header = |batch: &FinishedBatch| texts(&batch_block_lines(batch, 120, &style)).remove(0);
    let full = reported_batch(&[
        ("a", "completed", "done", Some(1_200), Some(300)),
        ("b", "completed", "done", Some(5_000), Some(2_000)),
    ]);
    assert_eq!(
        header(&full),
        "⎇ Subagents · 2 finished · 2 done · longest 4s · 8.5k tokens"
    );
    let partial = reported_batch(&[
        ("a", "completed", "done", Some(1_200), Some(300)),
        ("b", "failed", "it broke", None, None),
    ]);
    assert_eq!(
        header(&partial),
        "⎇ Subagents · 2 finished · 1 done · 1 failed · longest 4s · 1.5k+ tokens",
        "a child that reported nothing makes the total a lower bound"
    );
    // A sum past the largest count is left out rather than wrapped or panicking.
    let huge = reported_batch(&[
        ("a", "completed", "done", Some(i64::MAX), Some(1)),
        ("b", "completed", "done", Some(i64::MAX), Some(1)),
    ]);
    assert_eq!(
        header(&huge),
        "⎇ Subagents · 2 finished · 2 done · longest 4s"
    );
    // A negative count is not a count.
    let negative = reported_batch(&[("a", "completed", "done", Some(-5), None)]);
    assert_eq!(
        header(&negative),
        "⎇ Subagents · 1 finished · 1 done · longest 4s"
    );
    let mixed = reported_batch(&[("a", "completed", "done", Some(-5), Some(40))]);
    assert_eq!(
        header(&mixed),
        "⎇ Subagents · 1 finished · 1 done · longest 4s · 40+ tokens"
    );
}

#[test]
fn a_narrow_card_header_stacks_instead_of_dropping_facts() {
    let style = SubagentStyle::default();
    let batch = card_batch();
    let header = |width| texts(&batch_block_lines(&batch, width, &style))[..2].to_vec();
    assert_eq!(
        header(60),
        [
            "⎇ Subagents · 3 finished · 2 done · 1 failed",
            "  longest 1m 12s · 8.5k+ tokens"
        ]
    );
    assert_eq!(
        header(40),
        [
            "⎇ 3 finished · 2 done · 1 failed",
            "  longest 1m 12s · 8.5k+ tokens"
        ],
        "every label stays whole"
    );
    for width in [24u16, 40, 60] {
        for line in batch_block_lines(&batch, width, &style) {
            assert!(line.width() <= usize::from(width), "{line:?} at {width}");
        }
    }
}

#[test]
fn a_short_returned_results_notice_stays_one_row() {
    use talaria_core::session::{Cell, CellId, NoticeCell, NoticeKind, RESULTS_RETURNED};
    use talaria_tui::history::{CellLines, PlainCellLines};
    use talaria_tui::theme::cells::ThemedCells;
    use talaria_tui::theme::{
        ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource, TerminalColors,
        ThemeInputs, resolve,
    };
    let notice = Cell::Notice(NoticeCell {
        id: CellId::new(1),
        kind: NoticeKind::Automation,
        text: RESULTS_RETURNED.to_owned(),
        detail: None,
        body: Some(
            "[ASYNC DELEGATION BATCH COMPLETE — deleg_0001]\nTask 1: write the parser\nResult: ok"
                .to_owned(),
        ),
        refusal: false,
    });
    let theme = resolve(&ThemeInputs {
        skin: None,
        skipped: &[],
        follow_hermes_skin: false,
        polarity: (Polarity::Dark, PolaritySource::Config),
        depth: (ColorDepth::TrueColor, DepthSource::Config),
        motion: (Motion::Full, MotionSource::Default),
        terminal: TerminalColors::default(),
    });
    for (key, width, want) in [
        (
            Some("Ctrl+O"),
            80,
            "· Results returned to the agent (+3 lines, Ctrl+O to view)",
        ),
        (
            Some("Ctrl+O"),
            48,
            "· Results returned to the agent · Ctrl+O to view",
        ),
        (Some("Ctrl+O"), 40, "· Results returned · Ctrl+O to view"),
        (
            Some("Ctrl+Shift+T"),
            40,
            "· Results returned · Ctrl+Shift+T",
        ),
        (None, 48, "· Results returned · in transcript view"),
    ] {
        let cells = ThemedCells {
            theme: &theme,
            transcript_key: key,
        };
        assert_eq!(
            texts(&cells.lines(&notice, width)),
            [want],
            "{key:?} at {width}"
        );
    }
    assert_eq!(
        texts(&PlainCellLines.lines(&notice, 40)),
        ["· Results returned · in transcript view"]
    );
}

#[test]
fn a_refused_pane_shows_the_whole_command_in_a_narrow_panel() {
    use talaria_core::command_notice::CommandNotice;
    let tree = sample_tree();
    let mut panel = AgentsPanel::new(key());
    panel.set_command_flash(&CommandNotice {
        text: "Zellij could not open a pane: No room for a new pane. Run this in another terminal:"
            .to_owned(),
        command: "'/usr/local/bin/talaria' attach '20261229_154200_ab12cd' --profile 'fixture'"
            .to_owned(),
    });
    let paint = |height| {
        texts(&panel.render(
            &tree,
            &header(on_with_caps()),
            None,
            60,
            height,
            clock_ms(9_000),
        ))
    };
    let rows = paint(20);
    let at = rows
        .iter()
        .position(|row| row.starts_with("Zellij could not"))
        .expect("the notice");
    assert_eq!(
        rows[at..at + 4],
        [
            "Zellij could not open a pane: No room for a new pane. Run",
            "this in another terminal:",
            "'/usr/local/bin/talaria' attach '20261229_154200_ab12cd' \\",
            "--profile 'fixture'",
        ]
    );
    assert_eq!(rows.len(), at + 5, "the footer follows: {rows:#?}");
    // A low window keeps the command and the footer.
    let rows = paint(8);
    assert_eq!(rows.len(), 8);
    assert_eq!(rows[6], "--profile 'fixture'", "{rows:#?}");
    panel.clear_flash();
    let rows = texts(&panel.render(
        &tree,
        &header(on_with_caps()),
        None,
        60,
        20,
        clock_ms(9_000),
    ));
    assert!(!rows.join("\n").contains("Zellij"));
}
