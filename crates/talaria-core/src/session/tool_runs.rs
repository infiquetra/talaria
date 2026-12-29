//! Which consecutive tool calls draw as one receipt.
//!
//! Two kinds of runs exist: calls of Hermes's own read-only tools, which may differ from each
//! other, and calls of one and the same tool of a tool server or connector. A tool of a server
//! can change things outside, so its receipt only ever names the tool and counts the calls, and
//! a call that failed, was stopped or carries a note never joins.

use serde_json::Value;
use std::ops::Range;

use super::tool_view::{READ_ONLY_TOOLS, ToolTrace, tool_trace};
use super::{Cell, ToolCell, ToolStatus};

/// Which kinds of runs draw as one receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Folding {
    /// Runs of Hermes's read-only tools.
    pub read_only: bool,
    /// Runs of one tool of a tool server or connector.
    pub repeated: bool,
}

/// Every kind of run, or none.
impl From<bool> for Folding {
    fn from(on: bool) -> Self {
        Self {
            read_only: on,
            repeated: on,
        }
    }
}

impl Folding {
    fn folds(self, kind: RunKind<'_>) -> bool {
        match kind {
            RunKind::ReadOnly => self.read_only,
            RunKind::Repeated(_) => self.repeated,
        }
    }
}

/// What the calls of a run have in common.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunKind<'a> {
    /// Tools of Hermes that only read.
    ReadOnly,
    /// One tool of a tool server or connector.
    Repeated(ServerTool<'a>),
}

/// One tool of a tool server or connector, as the label of a call names it.
///
/// The name alone does not tell two accounts of a connector apart, and the words on the screen
/// alone do not tell `lab_two` from `lab-two`, so all three have to agree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerTool<'a> {
    name: &'a str,
    app: Option<&'a str>,
    action: Option<&'a str>,
}

/// The tool a call used, when it belongs to a tool server or connector.
///
/// Hermes says so in the call's one label. The name of the call itself can be that of the bridge
/// (`tool_call`), and a call with several labels stands for several tools.
#[must_use]
pub fn server_tool(cell: &ToolCell) -> Option<ServerTool<'_>> {
    let [label] = cell.labels.as_slice() else {
        return None;
    };
    let field = |key: &str| label.get(key).and_then(Value::as_str);
    if !matches!(field("kind"), Some("mcp" | "connector")) {
        return None;
    }
    Some(ServerTool {
        name: field("name").filter(|name| !name.trim().is_empty())?,
        app: field("app"),
        action: field("action"),
    })
}

/// The kind of run a call belongs to by its tool, whatever became of the call.
#[must_use]
pub fn run_kind(cell: &ToolCell) -> Option<RunKind<'_>> {
    if cell.labels.is_empty() {
        return READ_ONLY_TOOLS
            .contains(&cell.name.as_str())
            .then_some(RunKind::ReadOnly);
    }
    server_tool(cell).map(RunKind::Repeated)
}

/// The kind of run a finished call joins: Hermes reported that it succeeded, and nothing about it
/// needs a line of its own.
fn joins(cell: &ToolCell) -> Option<RunKind<'_>> {
    run_kind(cell).filter(|_| tool_trace(cell) == ToolTrace::Routine)
}

/// The kind of run a call is in or can still join: it is running, or it [`joins`].
fn may_join(cell: &ToolCell) -> Option<RunKind<'_>> {
    if cell.status == ToolStatus::Running {
        run_kind(cell)
    } else {
        joins(cell)
    }
}

/// How many calls at the start of `cells` are one run by `kind_of`, and nothing when the first
/// cell is in no run.
fn run_len<'a>(cells: &'a [Cell], kind_of: impl Fn(&'a ToolCell) -> Option<RunKind<'a>>) -> usize {
    let kind = |cell: &'a Cell| match cell {
        Cell::Tool(tool) => kind_of(tool),
        _ => None,
    };
    let Some(first) = cells.first().and_then(&kind) else {
        return 0;
    };
    1 + cells[1..]
        .iter()
        .take_while(|cell| kind(cell) == Some(first))
        .count()
}

/// How many calls at the start of `cells` are in one run that can still grow. Only the kinds in
/// `folding` count, and a call before `floor` belongs to a run that has ended.
pub(super) fn open_len(cells: &[Cell], folding: Folding, floor: u64) -> usize {
    run_len(cells, |tool| {
        if tool.id.get() < floor {
            return None;
        }
        may_join(tool).filter(|kind| folding.folds(*kind))
    })
}

/// Every run of two or more consecutive finished calls among `cells` that draws as one receipt,
/// in order, as ranges of `cells`. One call alone is no run.
#[must_use]
pub fn finished_runs(cells: &[Cell], folding: Folding) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let mut at = 0;
    while at < cells.len() {
        let len = run_len(&cells[at..], |tool| {
            joins(tool).filter(|kind| folding.folds(*kind))
        });
        if len >= 2 {
            runs.push(at..at + len);
        }
        at += len.max(1);
    }
    runs
}

/// Whether the run that starts with `cell` draws as one receipt.
#[must_use]
pub fn draws_as_one(cell: &Cell, folding: Folding) -> bool {
    matches!(cell, Cell::Tool(tool) if run_kind(tool).is_some_and(|kind| folding.folds(kind)))
}

/// What Hermes writes in place of a result when a call was stopped before it came back. It sends
/// such a call as finished without an error.
const STOPPED: [&str; 3] = [
    "[Tool execution cancelled",
    "[Tool execution skipped",
    "[Tool execution interrupted",
];
/// The same in the `error` of a result, for a call that was cut off while it ran. The second is what
/// the connection to a tool server writes, and Hermes reports that one as a failure.
const STOPPED_ERROR: [&str; 2] = ["Tool execution cancelled", "MCP call interrupted"];

/// Whether a call of a tool server or connector was stopped, by this window or by another one.
/// Only its result tells.
pub(super) fn was_stopped(cell: &ToolCell) -> bool {
    if server_tool(cell).is_none() {
        return false;
    }
    let Some(result) = cell.result.as_deref().map(str::trim_start) else {
        return false;
    };
    if STOPPED.iter().any(|start| result.starts_with(start)) {
        return true;
    }
    if !result.starts_with('{') || !STOPPED_ERROR.iter().any(|error| result.contains(error)) {
        return false;
    }
    // Hermes can append a remark behind the object.
    let first = serde_json::Deserializer::from_str(result)
        .into_iter::<Value>()
        .next();
    let Some(Ok(value)) = first else {
        return false;
    };
    value["error"]
        .as_str()
        .is_some_and(|error| STOPPED_ERROR.iter().any(|start| error.starts_with(start)))
}
