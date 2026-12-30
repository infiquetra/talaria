//! Several calls of one tool of a tool server: which belong together, and when they reach
//! scrollback. The labels and results have the shapes that stock Hermes v1.1.1 sends.

use std::ops::Range;

use proptest::prelude::*;
use serde_json::{Value, json};
use talaria_core::session::tool_runs::{Folding, finished_runs};
use talaria_core::session::tool_view::{
    ToolTrace, inline_receipt, read_runs, tool_trace, tool_view,
};
use talaria_core::session::{
    Cell, Event, OutcomeView, SessionId, SessionState, ToolCell, ToolStatus, update,
};

use crate::events::{SESSION, approval_request, clarify_request, ev};

const REPEATED: Folding = Folding {
    read_only: false,
    repeated: true,
};
const CANCELLED: &str = "[Tool execution cancelled \u{2014} mcp__lab__echo was abandoned: stop]";

fn label(kind: &str, app: &str, action: &str, name: &str) -> Value {
    json!({
        "kind": kind, "app": app, "action": action, "emoji": "\u{1f50c}",
        "text": format!("{app} \u{b7} {action}"), "name": name, "preview": "",
    })
}

fn echo() -> Value {
    label("mcp", "Lab", "echo", "mcp__lab__echo")
}

fn call(seq: u64, kind: &str, id: &str, label: &Value, extra: Value) -> Event {
    let mut payload = json!({
        "tool_id": id, "name": label["name"], "args": {"text": id}, "labels": [label],
    });
    if kind == "tool.complete" {
        payload["is_error"] = json!(false);
        payload["result"] = json!({"result": format!("echo {id}")});
    }
    if let (Some(payload), Value::Object(extra)) = (payload.as_object_mut(), extra) {
        payload.extend(extra);
    }
    ev(seq, kind, payload)
}

/// Applies events and remembers which cells each update moved into scrollback.
struct Drive {
    state: SessionState,
    seq: u64,
    commits: Vec<Range<usize>>,
}

impl Drive {
    fn new() -> Self {
        let mut drive = Self {
            state: SessionState::empty(SessionId::new(SESSION)),
            seq: 1,
            commits: Vec::new(),
        };
        drive.apply(ev(1, "message.start", json!({})));
        drive
    }

    fn apply(&mut self, event: Event) {
        let before = self.state.final_prefix_len();
        let _ = update(&mut self.state, event);
        let after = self.state.final_prefix_len();
        if after > before {
            self.commits.push(before..after);
        }
    }

    fn send(&mut self, kind: &str, payload: Value) {
        self.seq += 1;
        self.apply(ev(self.seq, kind, payload));
    }

    fn begin(&mut self, id: &str, label: &Value) {
        self.seq += 1;
        self.apply(call(self.seq, "tool.start", id, label, json!({})));
    }

    fn end(&mut self, id: &str, label: &Value, extra: Value) {
        self.seq += 1;
        self.apply(call(self.seq, "tool.complete", id, label, extra));
    }

    fn whole(&mut self, id: &str, label: &Value) {
        self.begin(id, label);
        self.end(id, label, json!({}));
    }

    /// A call of [`echo`] whose start and completion both carry `extra`.
    fn whole_with(&mut self, id: &str, extra: Value) {
        for kind in ["tool.start", "tool.complete"] {
            self.seq += 1;
            self.apply(call(self.seq, kind, id, &echo(), extra.clone()));
        }
    }

    /// The number of calls that each receipt in scrollback stands for, in order.
    fn receipts(&self) -> Vec<usize> {
        let mut receipts = Vec::new();
        for commit in &self.commits {
            let cells = &self.state.cells()[commit.clone()];
            let runs = finished_runs(cells, REPEATED);
            let mut at = 0;
            while at < cells.len() {
                let len = runs
                    .iter()
                    .find(|run| run.start == at)
                    .map_or(1, ExactSizeIterator::len);
                if matches!(cells[at], Cell::Tool(_)) {
                    receipts.push(len);
                }
                at += len;
            }
        }
        receipts
    }
}

fn bounds(ranges: &[Range<usize>]) -> Vec<(usize, usize)> {
    ranges
        .iter()
        .map(|range| (range.start, range.end))
        .collect()
}

/// Hermes prints a line before each call of a tool that it loads on demand.
#[test]
fn a_line_about_the_way_of_a_call_neither_shows_nor_splits_the_run() {
    let routed = "\u{1f527} Routed deferred tool 'mcp__lab__echo' through 'tool_call'";
    let mut drive = Drive::new();
    for n in 0..12 {
        let text = if n == 0 {
            format!("[worker] {routed}")
        } else {
            routed.to_owned()
        };
        drive.send("agent.print", json!({ "text": text }));
        drive.whole(&format!("c{n}"), &echo());
    }
    assert_eq!(bounds(&drive.state.waiting_runs()), [(0, 12)]);
    assert_eq!(drive.state.cells().len(), 12);

    // Every other line of the agent still shows.
    drive.send(
        "agent.print",
        json!({"text": "\u{1f527} Auto-repaired tool name: 'ech' -> 'echo'"}),
    );
    drive.send(
        "agent.print",
        json!({"text": "Routed deferred tool 'x' through 'tool_call', but it failed"}),
    );
    assert_eq!(drive.state.cells().len(), 14);
}

#[test]
fn calls_of_one_server_tool_wait_and_reach_scrollback_once_as_one_run() {
    let mut drive = Drive::new();
    for n in 0..12 {
        drive.whole(&format!("c{n}"), &echo());
        assert_eq!(bounds(&drive.state.waiting_runs()), [(0, n + 1)]);
        assert!(drive.commits.is_empty(), "half a receipt: {n}");
    }
    drive.send("message.delta", json!({"text": "done"}));
    assert_eq!(bounds(&drive.commits), [(0, 12)]);
    assert_eq!(drive.receipts(), [12]);
    // These are no reads, and nothing may take them for such.
    assert!(read_runs(drive.state.cells()).is_empty());
    assert!(drive.state.waiting_read_runs().is_empty());
}

#[test]
fn a_failure_in_the_middle_splits_the_run_and_every_call_is_counted_once() {
    let mut drive = Drive::new();
    for n in 0..12 {
        let id = format!("c{n}");
        drive.begin(&id, &echo());
        let extra = if n == 5 {
            json!({"is_error": true, "result": {"error": "no room"}})
        } else {
            json!({})
        };
        drive.end(&id, &echo(), extra);
    }
    drive.send("message.complete", json!({"status": "complete"}));
    assert_eq!(drive.receipts(), [5, 1, 6]);
}

#[test]
fn a_failure_that_only_the_result_tells_never_joins() {
    for result in [
        json!({"error": "server is gone"}),
        json!("Error executing tool 'mcp__lab__echo': timed out after 60.0s"),
        json!({"success": false}),
    ] {
        let mut drive = Drive::new();
        drive.whole("a", &echo());
        drive.begin("b", &echo());
        drive.end("b", &echo(), json!({"result": result}));
        drive.whole("c", &echo());
        drive.send("message.delta", json!({"text": "done"}));
        assert_eq!(drive.receipts(), [1, 1, 1], "{result}");
    }
}

fn tools(state: &SessionState) -> Vec<&ToolCell> {
    state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::Tool(tool) => Some(tool),
            _ => None,
        })
        .collect()
}

#[test]
fn a_stopped_call_that_arrives_as_a_success_ends_the_run_and_says_that_it_was_stopped() {
    for result in [
        json!(CANCELLED),
        json!("[Tool execution skipped \u{2014} mcp__lab__echo was not started. stop]"),
        json!(
            "[Tool execution interrupted \u{2014} mcp__lab__echo was already running, so its effects are unknown.]"
        ),
        json!({"error": "Tool execution cancelled. The user sent a new message.", "status": "cancelled"}),
        json!("{\"error\": \"Tool execution cancelled. Stop.\"}\n\n[a remark that Hermes appends]"),
    ] {
        let mut drive = Drive::new();
        drive.whole("a", &echo());
        drive.whole("b", &echo());
        drive.begin("c", &echo());
        drive.end("c", &echo(), json!({"result": result}));
        drive.whole("d", &echo());
        drive.whole("e", &echo());
        drive.send("message.delta", json!({"text": "done"}));
        assert_eq!(drive.receipts(), [2, 1, 2], "{result}");
        let stopped = tools(&drive.state)[2];
        assert_eq!(tool_trace(stopped), ToolTrace::Protected, "{result}");
        assert_eq!(
            inline_receipt(stopped, None, false).outcome,
            OutcomeView::Stopped,
            "{result}"
        );
        // The transcript view doesn't call it a success either.
        assert_eq!(tool_view(stopped).outcome, OutcomeView::Stopped, "{result}");
    }
    // The connection to the server writes this one, and Hermes calls it a failure.
    let mut drive = Drive::new();
    drive.begin("a", &echo());
    let cut_off = json!({"error": "MCP call interrupted: user sent a new message"});
    drive.end("a", &echo(), json!({"is_error": true, "result": cut_off}));
    let stopped = inline_receipt(tools(&drive.state)[0], None, false).outcome;
    assert_eq!(stopped, OutcomeView::Stopped);
    // A server that only quotes these words was not stopped.
    let mut drive = Drive::new();
    drive.begin("a", &echo());
    let quoted = json!({"result": format!("the log says {CANCELLED}")});
    drive.end("a", &echo(), json!({"result": quoted}));
    assert_eq!(tool_trace(tools(&drive.state)[0]), ToolTrace::Routine);
}

#[test]
fn a_call_with_an_approval_in_its_result_stands_alone_and_its_note_is_the_tools_own_word() {
    let mut drive = Drive::new();
    drive.whole("a", &echo());
    drive.begin("b", &echo());
    let note = "Command required approval (x) and was approved by the user.";
    let result = json!({"result": "ok", "approval": format!("{note}\u{1b}[31m")});
    drive.end("b", &echo(), json!({"result": result}));
    drive.whole("c", &echo());
    drive.send("message.delta", json!({"text": "done"}));
    assert_eq!(drive.receipts(), [1, 1, 1]);
    let shown = inline_receipt(tools(&drive.state)[1], None, false).provenance;
    assert_eq!(
        shown.as_deref(),
        Some(format!("The tool says about its approval: {note}").as_str())
    );
}

#[test]
fn only_the_same_name_app_and_action_belong_together() {
    let others = [
        label("mcp", "Lab", "count", "mcp__lab__count"),
        label("mcp", "Other", "echo", "mcp__other__echo"),
        // These two look alike on the screen.
        label("mcp", "Lab", "echo", "mcp__lab_2__echo"),
        label("mcp", "Lab Two", "echo", "mcp__lab__echo"),
    ];
    for other in others {
        let mut drive = Drive::new();
        for (id, label) in [
            ("a", echo()),
            ("b", echo()),
            ("c", other.clone()),
            ("d", other.clone()),
        ] {
            drive.whole(id, &label);
        }
        drive.send("message.delta", json!({"text": "done"}));
        assert_eq!(drive.receipts(), [2, 2], "{other}");
    }
    let account = |alias: &str| {
        label(
            "connector",
            "Gmail",
            &format!("send ({alias})"),
            "connector__gmail__send",
        )
    };
    let mut drive = Drive::new();
    for (id, alias) in [("a", "work"), ("b", "work"), ("c", "home")] {
        drive.whole(id, &account(alias));
    }
    drive.send("message.delta", json!({"text": "done"}));
    assert_eq!(drive.receipts(), [2, 1]);
}

#[test]
fn a_call_with_no_label_several_labels_or_a_label_of_hermes_never_joins() {
    let own = label("tool", "Running", "", "terminal");
    for labels in [
        json!([]),
        json!([echo(), echo()]),
        json!([own]),
        json!([{}]),
    ] {
        let mut drive = Drive::new();
        for id in ["a", "b"] {
            drive.whole_with(id, json!({"labels": labels}));
        }
        drive.send("message.delta", json!({"text": "done"}));
        assert_eq!(tools(&drive.state).len(), 2, "{labels}");
        assert_eq!(drive.receipts(), [1, 1], "{labels}");
    }
}

#[test]
fn the_name_of_the_bridge_makes_no_difference() {
    let mut drive = Drive::new();
    drive.whole("a", &echo());
    drive.whole_with("b", json!({"name": "tool_call"}));
    drive.send("message.delta", json!({"text": "done"}));
    assert_eq!(drive.receipts(), [2]);
}

#[test]
fn whatever_comes_between_ends_the_run_and_no_call_is_lost_or_shown_twice() {
    type Between = Box<dyn Fn(&mut Drive)>;
    let between: Vec<(&str, Between)> = vec![
        (
            "a question",
            Box::new(|drive| {
                drive.send("clarify.request", clarify_request("p1", 1, "Go on?"));
            }),
        ),
        (
            "an approval",
            Box::new(|drive| {
                drive.send("approval.request", approval_request("p1", 1, &["once"]));
            }),
        ),
        (
            "reasoning",
            Box::new(|drive| drive.send("reasoning.delta", json!({"text": "hmm"}))),
        ),
        (
            "text",
            Box::new(|drive| drive.send("message.delta", json!({"text": "so"}))),
        ),
        (
            "a new connection",
            Box::new(|drive| drive.apply(Event::ConnectionOpened { generation: 2 })),
        ),
        (
            "a stop from here",
            Box::new(|drive| drive.apply(Event::Interrupt)),
        ),
    ];
    for (what, act) in between {
        let mut drive = Drive::new();
        for id in ["a", "b", "c"] {
            drive.whole(id, &echo());
        }
        act(&mut drive);
        assert_eq!(drive.receipts(), [3], "{what}");
        for id in ["d", "e"] {
            drive.whole(id, &echo());
        }
        if what.starts_with("a question") || what.starts_with("an approval") {
            if what == "a question" {
                drive.send("clarify.settled", clarify_request("p1", 1, "Go on?"));
            } else {
                drive.send("approval.settled", approval_request("p1", 1, &["once"]));
            }
        }
        drive.send("message.complete", json!({"status": "complete"}));
        if what == "a stop from here" {
            // A call that begins after it is dropped, as every call always was.
            assert_eq!(tools(&drive.state).len(), 3);
            assert_eq!(drive.receipts(), [3]);
        } else {
            assert_eq!(drive.receipts(), [3, 2], "{what}");
        }
    }
}

#[test]
fn a_running_call_at_a_stop_does_not_join_and_the_finished_ones_are_shown_at_once() {
    let mut drive = Drive::new();
    drive.whole("a", &echo());
    drive.whole("b", &echo());
    drive.begin("c", &echo());
    assert_eq!(bounds(&drive.state.waiting_runs()), [(0, 3)]);
    drive.apply(Event::Stop);
    assert_eq!(drive.receipts(), [2]);
    drive.end("c", &echo(), json!({"result": CANCELLED}));
    drive.send("message.complete", json!({"status": "interrupted"}));
    assert_eq!(drive.receipts(), [2, 1]);
    let stopped = inline_receipt(tools(&drive.state)[2], None, false).outcome;
    assert_eq!(stopped, OutcomeView::Stopped);
}

#[test]
fn a_call_that_never_reports_its_end_after_a_stop_is_not_finished() {
    let mut drive = Drive::new();
    drive.whole("a", &echo());
    drive.begin("b", &echo());
    drive.apply(Event::Stop);
    drive.send("message.complete", json!({"status": "interrupted"}));
    assert_eq!(drive.receipts(), [1, 1]);
    assert_eq!(tools(&drive.state)[1].status, ToolStatus::Unfinished);
}

#[test]
fn calls_that_started_together_reach_scrollback_whole_in_any_order_of_their_ends() {
    for order in [["a", "b", "c"], ["c", "a", "b"], ["b", "c", "a"]] {
        let mut drive = Drive::new();
        for id in ["a", "b", "c"] {
            drive.begin(id, &echo());
        }
        let shell = json!({"tool_id": "s", "name": "terminal", "args": {"command": "ls"}});
        drive.send("tool.start", shell);
        for id in order {
            assert!(drive.commits.is_empty(), "{order:?}");
            drive.end(id, &echo(), json!({}));
        }
        assert_eq!(drive.receipts(), [3], "{order:?}");
    }
}

#[test]
fn without_folding_each_finished_call_reaches_scrollback_at_once() {
    let mut drive = Drive::new();
    drive.state.hold_repeated_calls(false);
    for (n, id) in ["a", "b", "c"].into_iter().enumerate() {
        drive.whole(id, &echo());
        assert_eq!(drive.commits.len(), n + 1);
    }
    // Turned off in the middle, the waiting calls go too.
    let mut drive = Drive::new();
    drive.whole("a", &echo());
    drive.whole("b", &echo());
    drive.state.hold_repeated_calls(false);
    assert_eq!(drive.state.final_prefix_len(), 2);
    // Reads wait as before.
    let read = |id: &str| json!({"tool_id": id, "name": "read_file", "args": {"path": id}, "result": "{\"content\": \"x\"}"});
    drive.send("tool.start", read("r"));
    drive.send("tool.complete", read("r"));
    assert_eq!(drive.state.final_prefix_len(), 2);
    assert_eq!(drive.state.open_read_run(), Some(2..3));
}

#[test]
fn a_restored_conversation_keeps_one_line_per_call() {
    let mut snapshot = crate::snapshot_json::base(SESSION);
    let row = |id: &str| {
        json!({"role": "tool", "tool_call_id": id, "name": "tool_call",
            "args": {"name": "mcp__lab__echo", "arguments": {"text": id}}, "labels": [echo()]})
    };
    snapshot["messages"] = json!([
        {"role": "user", "content": "echo"}, row("a"), row("b"), row("c"),
        {"role": "assistant", "content": "done"},
    ]);
    snapshot["message_count"] = json!(5);
    let state = SessionState::from_snapshot(crate::snapshot_json::snapshot(snapshot));
    assert_eq!(tools(&state).len(), 3);
    assert!(
        tools(&state)
            .iter()
            .all(|tool| tool.status == ToolStatus::Unknown)
    );
    assert!(finished_runs(state.cells(), true.into()).is_empty());
}

/// One step of a turn that uses two tools of a server and does everything else as well.
#[derive(Clone, Debug)]
enum Step {
    Begin(usize, usize),
    End(usize, usize),
    Text,
    Reasoning,
    Ask,
    Settle,
    Reconnect,
    Stop,
    Hold(bool),
}

fn arb_step() -> impl Strategy<Value = Step> {
    prop_oneof![
        5 => (0usize..8, 0usize..3).prop_map(|(id, tool)| Step::Begin(id, tool)),
        6 => (0usize..8, 0usize..4).prop_map(|(id, end)| Step::End(id, end)),
        1 => Just(Step::Text),
        1 => Just(Step::Reasoning),
        1 => Just(Step::Ask),
        1 => Just(Step::Settle),
        1 => Just(Step::Reconnect),
        1 => Just(Step::Stop),
        1 => any::<bool>().prop_map(Step::Hold),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn the_receipts_always_add_up_to_the_calls_and_hide_no_other_outcome(
        steps in prop::collection::vec(arb_step(), 0..40),
    ) {
        let tools_of = [echo(), echo(), label("mcp", "Lab", "count", "mcp__lab__count")];
        let mut drive = Drive::new();
        let mut open: Vec<Option<(String, usize)>> = vec![None; 8];
        let mut begun = 0usize;
        for step in steps {
            match step {
                Step::Begin(slot, tool) if open[slot].is_none() => {
                    begun += 1;
                    let id = format!("c{begun}");
                    drive.begin(&id, &tools_of[tool]);
                    open[slot] = Some((id, tool));
                }
                Step::End(slot, end) => if let Some((id, tool)) = open[slot].take() {
                    let extra = match end {
                        0 => json!({"is_error": true, "result": {"error": "no"}}),
                        1 => json!({"result": CANCELLED}),
                        _ => json!({}),
                    };
                    drive.end(&id, &tools_of[tool], extra);
                },
                Step::Begin(..) => {}
                Step::Text => drive.send("message.delta", json!({"text": "so"})),
                Step::Reasoning => drive.send("reasoning.delta", json!({"text": "hm"})),
                Step::Ask => drive.send(
                    "approval.request",
 approval_request("p1", 1, &["once"]),

                ),
                Step::Settle => drive.send(
                    "approval.settled", approval_request("p1", 1, &["once"])),
                Step::Reconnect => drive.apply(Event::ConnectionOpened { generation: 1 }),
                Step::Stop => drive.apply(Event::Stop),
                Step::Hold(hold) => {
                    let before = drive.state.final_prefix_len();
                    drive.state.hold_repeated_calls(hold);
                    let after = drive.state.final_prefix_len();
                    if after > before {
                        drive.commits.push(before..after);
                    }
                }
            }
            // Every run that waits holds calls of one tool, and none that ended otherwise.
            for run in drive.state.waiting_runs() {
                let names: Vec<&str> = drive.state.cells()[run]
                    .iter()
                    .map(|cell| match cell {
                        Cell::Tool(tool) => {
                            assert!(
                                tool.status == ToolStatus::Running
                                    || tool_trace(tool) == ToolTrace::Routine
                            );
                            tool.name.as_str()
                        }
                        other => panic!("not a call: {other:?}"),
                    })
                    .collect();
                prop_assert!(names.windows(2).all(|pair| pair[0] == pair[1]), "{:?}", names);
            }
        }
        drive.send("message.complete", json!({"status": "complete"}));
        // An approval that nobody answered keeps what follows it in the live region.
        drive.send("approval.settled", approval_request("p1", 1, &["once"]));
        prop_assert_eq!(drive.state.final_prefix_len(), drive.state.cells().len());
        // A call that begins after a stop is dropped, as before, so the transcript is the measure.
        prop_assert_eq!(
            drive.receipts().iter().sum::<usize>(),
            tools(&drive.state).len()
        );
        // Each commit starts where the one before it ended.
        prop_assert!(drive.commits.windows(2).all(|pair| pair[0].end == pair[1].start));
    }
}
