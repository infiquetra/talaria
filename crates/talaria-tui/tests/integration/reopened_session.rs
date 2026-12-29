//! A session that is reopened looks like the live one.
//!
//! `fixtures/frames/edit-and-resume.jsonl` is a recording of stock Hermes: one turn that edits a
//! file, and then the answer to `session.resume`. What differs between the two views is named
//! here one by one, so a new difference fails.
//!
//! A running Talaria also writes a receipt below each turn that it saw end. It measures the turn
//! itself, so neither the recording nor a reopened session has one.

use crate::pager_support as support;
use crate::pager_times::full_theme;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use serde_json::Value;
use std::path::PathBuf;
use talaria_core::session::tool_view::{OutcomeView, tool_view};
use talaria_core::session::{Cell, SessionState, ToolCell, ToolStatus};
use talaria_tui::history::PlainCellLines;
use talaria_tui::pager::{Details, Pager, SearchIndex};
use talaria_tui::tool_cell::{Detail, ToolCellLines, ToolRenderOptions};

const RECORDING: &str = "edit-and-resume.jsonl";
const WIDTH: u16 = 120;
const HEIGHT: u16 = 60;
static PLAIN_CELLS: PlainCellLines = PlainCellLines;

/// The session as the recorded answer to `session.resume` gives it.
fn reopened() -> SessionState {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/frames")
        .join(RECORDING);
    let text = std::fs::read_to_string(path).expect("the recording");
    let frames: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("a record")["frame"].take())
        .collect();
    let asked = frames
        .iter()
        .find(|frame| frame["method"] == "session.resume")
        .expect("a resume");
    let mut answer = frames
        .iter()
        .find(|frame| frame["id"] == asked["id"] && frame.get("result").is_some())
        .expect("its answer")["result"]
        .clone();
    // The recorder redacts this map to a string, which the contract's type refuses.
    answer["info"]
        .as_object_mut()
        .expect("info")
        .remove("launch_request");
    SessionState::from_snapshot(serde_json::from_value(answer).expect("a snapshot"))
}

/// Every row of the transcript view between its top row and its last one, drawn as Talaria does.
fn rows(state: &SessionState) -> Vec<String> {
    let theme = full_theme();
    let tools = ToolCellLines::new(
        Box::new(
            support::lines_for(Details::Expanded, WIDTH, &PLAIN_CELLS).with_theme(&theme.views),
        ),
        ToolRenderOptions {
            width: WIDTH,
            theme: theme.tool.clone(),
            color: theme.color,
            detail: Detail::Full,
            expand_hint: None,
            elapsed: None,
        },
    )
    .in_conversation();
    let ctx = support::context(state.cells());
    let area = Rect::new(0, 0, WIDTH, HEIGHT);
    let mut buf = Buffer::empty(area);
    let mut pager = Pager::open(&ctx, WIDTH, HEIGHT, &mut SearchIndex::new());
    pager.draw_with_theme(area, &mut buf, &ctx, &tools, &theme.views);
    (1..HEIGHT - 1)
        .map(|row| support::row_text(&buf, row))
        .filter(|row| !row.is_empty())
        .collect()
}

/// The rows that only the first and only the second list has, in their order.
fn differences(live: &[String], reopened: &[String]) -> (Vec<String>, Vec<String>) {
    let only = |these: &[String], those: &[String]| {
        let mut left = those.to_vec();
        these
            .iter()
            .filter(|row| match left.iter().position(|other| other == *row) {
                Some(at) => {
                    left.remove(at);
                    false
                }
                None => true,
            })
            .cloned()
            .collect()
    };
    (only(live, reopened), only(reopened, live))
}

fn edit(state: &SessionState) -> ToolCell {
    let edits: Vec<_> = state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::Tool(cell) => Some(cell.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(edits.len(), 1, "one edit");
    edits[0].clone()
}

#[test]
fn a_reopened_session_looks_like_the_live_one_except_for_these_differences() {
    let live = support::replay_fixture(RECORDING);
    let reopened = reopened();

    let (only_live, only_reopened) = differences(&rows(&live), &rows(&reopened));
    assert_eq!(
        only_live,
        [
            // Whether the call went well, and how long it took: Hermes stores neither.
            " \u{2713} Edit notes.txt  +1 -1 \u{b7} 0.2s",
            // Live, Hermes sends the change by itself too. Reopened, the change that is drawn
            // comes from this line, so the line is not shown a second time.
            "       \"diff\": \"--- a/<tmp>/notes.txt\\n+++ b/<tmp>/notes.txt\\n@@ -1,2 +1,2 @@\\n alpha\\n-beta\\n+gamma\\n\",",
        ]
    );
    assert_eq!(only_reopened, [" \u{b7} Edit notes.txt  +1 -1"]);

    // The edit: the same call, the same words and the same change of the file.
    let (before, after) = (edit(&live), edit(&reopened));
    assert_eq!(before.name, after.name);
    assert_eq!(before.tool_id, after.tool_id);
    assert_eq!(before.args, after.args);
    assert_eq!(before.context, after.context);
    let (before_view, after_view) = (tool_view(&before), tool_view(&after));
    let diff = before_view.diff.clone().expect("the live change");
    assert_eq!(Some(diff), after_view.diff);
    assert_eq!(before_view.title, after_view.title);
    assert_eq!(before_view.subject, after_view.subject);
    assert!(matches!(before_view.outcome, OutcomeView::Succeeded { .. }));
    assert_eq!(after.status, ToolStatus::Unknown);
    assert!(before_view.duration.is_some());
    assert_eq!(after_view.duration, None);
}

#[test]
fn a_reopened_session_shows_the_times_that_hermes_stored() {
    let reopened = reopened();
    let times: Vec<_> = reopened
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::User(cell) => Some(reopened.times().at(cell.id)),
            Cell::Assistant(cell) => Some(reopened.times().at(cell.id)),
            _ => None,
        })
        .collect();
    assert_eq!(times, [Some(1_798_541_109_299), Some(1_798_541_109_953)]);
}
