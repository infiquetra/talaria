//! Cells, replay and screen rows for the transcript tests. Issue 222.
#![allow(dead_code)]

#[path = "../../talaria-core/tests/support/drive.rs"]
pub mod drive;
#[path = "../../talaria-core/tests/support/frames.rs"]
pub mod frames;
#[path = "../../talaria-core/tests/support/snapshot_json.rs"]
pub mod snapshot_json;

use std::path::PathBuf;

use ratatui::buffer::Buffer;
use serde_json::Value;
use talaria_core::session::{
    AssistantCell, Cell, CellId, Event, NoticeCell, NoticeKind, PromptCell, PromptKey, PromptKind,
    PromptState, ReasoningCell, SessionId, SessionState, ToolCell, ToolStatus, UserCell,
};
use talaria_tui::history::PlainCellLines;
use talaria_tui::markdown::MarkdownOptions;
use talaria_tui::pager::{ConnectionBanner, Details, PagerCellLines, PagerContext, PagerTheme};

pub const FIXTURES: &[&str] = &[
    "approval.jsonl",
    "clarification.jsonl",
    "interrupted.jsonl",
    "plain-answer.jsonl",
    "queued-prompt.jsonl",
    "subagent-batch.jsonl",
    "tool-diff.jsonl",
];

pub fn user(id: u64, text: &str) -> Cell {
    Cell::User(UserCell {
        id: CellId::new(id),
        text: text.to_string(),
        expanded_paste: None,
    })
}

pub fn assistant(id: u64, text: &str, sealed: bool) -> Cell {
    Cell::Assistant(AssistantCell {
        id: CellId::new(id),
        text: text.to_string(),
        sealed,
        interim: false,
        transformed: false,
    })
}

pub fn interim(id: u64, text: &str) -> Cell {
    Cell::Assistant(AssistantCell {
        id: CellId::new(id),
        text: text.to_string(),
        sealed: false,
        interim: true,
        transformed: false,
    })
}

pub fn reasoning(id: u64, text: &str) -> Cell {
    Cell::Reasoning(ReasoningCell {
        id: CellId::new(id),
        text: text.to_string(),
        sealed: true,
        latest_step: false,
        no_reply: false,
    })
}

pub fn notice(id: u64, text: &str) -> Cell {
    Cell::Notice(NoticeCell {
        id: CellId::new(id),
        kind: NoticeKind::Error,
        text: text.to_string(),
        detail: None,
        body: None,
        refusal: false,
    })
}

pub fn tool(id: u64, name: &str, status: ToolStatus) -> ToolCell {
    ToolCell {
        id: CellId::new(id),
        tool_id: format!("tool-{id}"),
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

pub fn prompt(id: u64, kind: PromptKind, state: PromptState) -> PromptCell {
    PromptCell {
        id: CellId::new(id),
        key: PromptKey {
            session_id: SessionId::new("sess-pager"),
            prompt_id: format!("prompt-{id}"),
            execution_generation: 1,
        },
        kind,
        command: None,
        description: None,
        question: None,
        context: talaria_core::session::ApprovalContext::default(),
        choices: Vec::new(),
        multi_select: false,
        edit: None,
        timeout_s: None,
        state,
        jobs: Vec::new(),
        sealed: false,
    }
}

pub fn context(cells: &[Cell]) -> PagerContext<'_> {
    PagerContext {
        cells,
        source_epoch: 1,
        title: "notes",
        running: false,
        needs_answer: false,
        connection: ConnectionBanner::Connected,
        history_truncated: false,
        times: None,
        older: None,
    }
}

pub fn lines_for(details: Details, width: u16, other: &PlainCellLines) -> PagerCellLines<'_> {
    PagerCellLines {
        details,
        markdown: MarkdownOptions {
            width: width.saturating_sub(2),
            ..MarkdownOptions::default()
        },
        theme: PagerTheme::default(),
        other,
    }
}

pub fn row_text(buf: &Buffer, y: u16) -> String {
    (0..buf.area.width)
        .map(|x| buf[(x, y)].symbol())
        .collect::<String>()
        .trim_end()
        .to_string()
}

pub fn assert_shared_body_matches_pager(cells: &[Cell], width: u16, details: Details) {
    use ratatui::layout::Rect;
    use talaria_tui::pager::{Pager, PagerAction, SearchIndex, TranscriptEntry};
    let context = context(cells);
    let mut index = SearchIndex::new();
    let mut pager = Pager::open(&context, width, 26, &mut index);
    if details == Details::Compact {
        pager.handle_action(PagerAction::ToggleDetails, &context, &mut index);
    }
    let mut full = Buffer::empty(Rect::new(0, 0, width, 26));
    pager.draw(full.area, &mut full, &context, &PlainCellLines);
    let entries = cells.iter().map(TranscriptEntry::Cell).collect::<Vec<_>>();
    for paint in [
        talaria_tui::pager::draw_transcript_body,
        talaria_tui::workspace::draw_body,
    ] {
        let mut body = Buffer::empty(Rect::new(0, 0, width, 24));
        paint(&entries, details, body.area, &mut body, &PlainCellLines);
        for y in 0..24 {
            assert_eq!(
                row_text(&body, y),
                row_text(&full, y + 1),
                "body row {y}, width {width}, {details:?}"
            );
        }
    }
}

/// A session as Hermes stored it: role, text and time in seconds.
pub fn stored_session(rows: &[(&str, &str, Option<f64>)]) -> SessionState {
    let mut value = snapshot_json::base("stored");
    value["display_messages"] = rows
        .iter()
        .map(|(role, text, at)| serde_json::json!({"role": role, "text": text, "timestamp": at}))
        .collect();
    SessionState::from_snapshot(snapshot_json::snapshot(value))
}

pub fn replay_fixture(file: &str) -> SessionState {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/frames")
        .join(file);
    let log = frames::read_path(&path).unwrap_or_else(|error| panic!("{file}: {error}"));
    let session = session_id(&log);
    if let Some(snapshot) = log.initial_snapshot.clone() {
        drive::reduce_snapshot(snapshot, log.events).0
    } else {
        drive::reduce(&session, log.events).0
    }
}

fn session_id(log: &frames::FrameLog) -> String {
    for event in &log.events {
        if let Event::Session { session_id, .. } = event
            && !session_id.as_str().is_empty()
        {
            return session_id.as_str().to_string();
        }
    }
    for outbound in &log.outbound {
        if let Some(id) = outbound.params.get("session_id").and_then(Value::as_str)
            && !id.is_empty()
        {
            return id.to_string();
        }
    }
    "local-session-1".to_string()
}
