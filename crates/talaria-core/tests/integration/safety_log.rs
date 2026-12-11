//! Observe the same session receipts and log that feed the two user-facing views.

use crate::events::{SESSION, approval_request, ev, key};
use serde_json::{Value, json};
use talaria_core::permissions::{ApprovalMode, Reading};
use talaria_core::session::{Cell, Event, SessionId, SessionState, tool_view, update};

fn session() -> SessionState {
    SessionState::empty(SessionId::new(SESSION))
}

fn complete(
    state: &mut SessionState,
    seq: u64,
    name: &str,
    approval: Option<&str>,
) -> Option<String> {
    let mut result = json!({"output": "ok", "exit_code": 0});
    if let Some(note) = approval {
        result["approval"] = Value::from(note);
    }
    update(
        state,
        ev(
            seq,
            "tool.complete",
            json!({
                "tool_id": name, "name": "terminal", "context": name, "args": {"command": name},
                "result": result.to_string()
            }),
        ),
    );
    state
        .cells()
        .iter()
        .find_map(|cell| match cell {
            Cell::Tool(tool) if tool.tool_id == name => Some(tool_view(tool).provenance),
            _ => None,
        })
        .expect("completed tool receipt")
}

#[test]
fn absent_wire_reason_depends_on_confirmed_approval_state() {
    use ApprovalMode::{Manual, Off, Smart};
    use Reading::{Known, NotRead};
    for (profile, bypass, is_off) in [
        (NotRead, NotRead, false),
        (Known(Manual), Known(false), false),
        (Known(Smart), Known(false), false),
        (Known(Manual), Known(true), true),
        (Known(Off), Known(false), true),
    ] {
        let mut state = session();
        state.set_approval_mode(profile, bypass);
        let before = state.permissions_log();
        let header = before
            .lines()
            .next()
            .expect("disclosure header")
            .to_lowercase();
        assert!(
            header.contains("--yolo") && header.contains("gateway"),
            "{header}"
        );
        assert!(
            header.contains("hermes") && header.contains("client"),
            "{header}"
        );
        let line = complete(&mut state, 1, "example-tool", None);
        let after = state.permissions_log();
        if is_off {
            let line = line
                .expect("receipt explains confirmed approvals-off mode")
                .to_lowercase();
            assert!(line.contains("approval") && line.contains("off"), "{line}");
            assert!(
                after
                    .lines()
                    .any(|entry| entry.contains("example-tool")
                        && entry.to_lowercase().contains("off")),
                "{after}"
            );
        } else {
            assert_eq!(line, None);
            assert_eq!(after, before);
        }
    }
}

fn request(seq: u64, id: &str) -> Event {
    let mut payload = approval_request(id, 1, &["once"]);
    payload["command"] = json!(id);
    ev(seq, "approval.request", payload)
}

#[test]
fn permissions_log_distinguishes_card_outcomes_and_commands_in_observed_order() {
    let mut state = session();
    for event in [
        request(1, "local-demo"),
        Event::AnswerApproval {
            key: key("local-demo", 1),
            choice: "once".into(),
        },
        Event::AnswerAccepted {
            key: key("local-demo", 1),
        },
        request(2, "remote-demo"),
        ev(
            3,
            "approval.settled",
            json!({"prompt_id": "remote-demo", "execution_generation": 1}),
        ),
        request(4, "third-demo"),
        ev(
            5,
            "approval.cancelled",
            json!({"cancelled_count": 1, "request_ids": ["third-demo"], "reason": "superseded", "session_id": SESSION, "stored_session_id": SESSION}),
        ),
    ] {
        update(&mut state, event);
    }
    let note = "Command was flagged (fixture) and auto-approved by the command_allowlist entry `example-policy` in config.yaml.";
    complete(&mut state, 6, "rule-demo", Some(note));
    state.set_approval_mode(Reading::Known(ApprovalMode::Off), Reading::Known(false));
    complete(&mut state, 7, "bypass-demo", None);
    let rendered = state.permissions_log().to_lowercase();
    let mut entries = rendered
        .lines()
        .skip(1)
        .filter(|line| !line.trim().is_empty());
    for (id, reasons) in [
        ("local-demo", &["once", "locally", "this client"][..]),
        (
            "remote-demo",
            &["elsewhere", "another", "remote client", "other client"][..],
        ),
        ("third-demo", &["withdraw", "cancel"][..]),
        ("rule-demo", &["example-policy"][..]),
        ("", &["off"][..]),
        ("bypass-demo", &["off"][..]),
    ] {
        let entry = entries.next().expect(&rendered);
        assert!(
            entry.contains(id) && reasons.iter().any(|reason| entry.contains(reason)),
            "{entry}"
        );
    }
    assert_eq!(entries.next(), None);
    assert!(!session().permissions_log().contains("local-demo"));
}

#[test]
fn wire_cannot_spoof_internal_approvals_off_marker_or_trigger_non_shell_provenance() {
    let mut state = session();
    state.set_approval_mode(Reading::Known(ApprovalMode::Manual), Reading::Known(false));
    let before = state.permissions_log();
    update(
        &mut state,
        ev(
            1,
            "tool.complete",
            json!({
                "tool_id": "spoof-tool",
                "name": "terminal",
                "context": "spoof-tool",
                "args": {"command": "echo hi"},
                "result": json!({
                    "output": "hi",
                    "exit_code": 0,
                    "__talaria_approval_mode": "session"
                }).to_string()
            }),
        ),
    );
    let spoofed = state
        .cells()
        .iter()
        .find_map(|cell| match cell {
            Cell::Tool(tool) if tool.tool_id == "spoof-tool" => Some(tool_view(tool).provenance),
            _ => None,
        })
        .expect("completed tool");
    assert_eq!(spoofed, None);
    assert_eq!(state.permissions_log(), before);

    // Non-shell tool under confirmed approvals-off with no wire approval stays quiet.
    state.set_approval_mode(Reading::Known(ApprovalMode::Off), Reading::Known(false));
    let after_mode = state.permissions_log();
    update(
        &mut state,
        ev(
            2,
            "tool.complete",
            json!({
                "tool_id": "read-1",
                "name": "read_file",
                "context": "README.md",
                "args": {"path": "README.md"},
                "result": json!({"content": "hello"}).to_string()
            }),
        ),
    );
    let read_prov = state
        .cells()
        .iter()
        .find_map(|cell| match cell {
            Cell::Tool(tool) if tool.tool_id == "read-1" => Some(tool_view(tool).provenance),
            _ => None,
        })
        .expect("read tool");
    assert_eq!(read_prov, None);
    assert_eq!(state.permissions_log(), after_mode);
}

#[test]
fn running_turn_settled_then_accepted_or_already_resolved_records_once() {
    let mut state = session();
    update(&mut state, ev(1, "message.start", json!({})));
    update(&mut state, request(2, "race-local"));
    update(
        &mut state,
        Event::AnswerApproval {
            key: key("race-local", 1),
            choice: "once".into(),
        },
    );
    update(
        &mut state,
        ev(
            3,
            "approval.settled",
            json!({"prompt_id": "race-local", "execution_generation": 1}),
        ),
    );
    update(
        &mut state,
        Event::AnswerAccepted {
            key: key("race-local", 1),
        },
    );

    update(&mut state, request(4, "race-other"));
    update(
        &mut state,
        Event::AnswerApproval {
            key: key("race-other", 1),
            choice: "once".into(),
        },
    );
    update(
        &mut state,
        ev(
            5,
            "approval.settled",
            json!({"prompt_id": "race-other", "execution_generation": 1}),
        ),
    );
    update(
        &mut state,
        Event::AnswerAlreadyResolved {
            key: key("race-other", 1),
        },
    );

    let rendered = state.permissions_log().to_lowercase();
    let entries: Vec<&str> = rendered
        .lines()
        .skip(1)
        .filter(|line| !line.trim().is_empty())
        .collect();
    assert_eq!(entries.len(), 2, "{rendered}");
    assert!(entries[0].contains("race-local") && entries[0].contains("once"));
    assert!(entries[1].contains("race-other") && entries[1].contains("elsewhere"));
}
