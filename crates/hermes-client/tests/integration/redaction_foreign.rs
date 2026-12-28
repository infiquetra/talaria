//! Conversations of other programs stay out of every recording.
//!
//! A list, a preview, an import and the copy that continues it carry text that another program
//! wrote on this computer. The frame log and the flight recording share one redactor, so both
//! are proved here. Every rule holds without the request, because a full queue can drop it.

use hermes_client::{REDACTED, Redacted, Redactor};
use serde_json::{Value, json};

const MARKER: &str = "synthetic words of an earlier conversation";

fn redactor() -> Redactor {
    Redactor::new(Vec::new()).expect("a redactor with no substitutions builds")
}

fn text(redacted: &Redacted) -> String {
    redacted
        .frame
        .as_ref()
        .expect("the text was valid JSON")
        .to_string()
}

fn has_reason(redacted: &Redacted, reason: &str) -> bool {
    redacted
        .redactions
        .iter()
        .any(|entry| entry.reason == reason)
}

/// The replies as Hermes sends them, each with the method that asks for it.
fn replies() -> Vec<(&'static str, Value)> {
    vec![
        (
            "session.foreign.list",
            json!({"sessions": [{"id": "ab".repeat(32), "source": "claude", "label": "Claude Code",
                "title": MARKER, "cwd": format!("/home/person/{MARKER}"), "mtime": 1.0,
                "turn_count": 4, "excerpt": MARKER}],
                "next_offset": null, "host": "workstation", "unreadable": 0}),
        ),
        (
            "session.foreign.preview",
            json!({"messages": [{"role": "user", "content": MARKER}], "total": 1,
                "truncated": false, "already_imported": null, "cwd": format!("/{MARKER}")}),
        ),
        (
            "session.history",
            json!({"count": 1, "messages": [{"role": "user", "text": MARKER}]}),
        ),
        (
            "session.export",
            json!({"format": "json", "filename": "session.json",
                "content": format!("{{\"messages\":[{{\"content\":\"{MARKER}\"}}]}}")}),
        ),
    ]
}

#[test]
fn a_reply_with_another_programs_text_is_withheld() {
    for (method, result) in replies() {
        let mut redactor = redactor();
        let request = json!({"jsonrpc": "2.0", "id": 9, "method": method,
            "params": {"source": "claude", "offset": 0, "limit": 10}});
        let sent = redactor.redact_outbound(&request.to_string());
        assert_eq!(sent.frame, Some(request), "the request itself is kept");
        let reply = json!({"jsonrpc": "2.0", "id": 9, "result": result});
        let redacted = redactor.redact_inbound(&reply.to_string());
        assert!(!text(&redacted).contains(MARKER), "{method} kept the text");
        assert_eq!(redacted.frame.as_ref().unwrap()["result"], json!(REDACTED));
        assert!(has_reason(&redacted, "other-program"), "{method}");
    }
}

#[test]
fn the_reply_is_withheld_when_its_request_was_never_seen() {
    for (method, result) in replies() {
        let reply = json!({"jsonrpc": "2.0", "id": 9, "result": result});
        let redacted = redactor().redact_inbound(&reply.to_string());
        assert!(!text(&redacted).contains(MARKER), "{method} kept the text");
    }
}

#[test]
fn a_refusal_of_these_calls_keeps_its_code_and_not_its_words() {
    let mut redactor = redactor();
    for method in [
        "session.foreign.list",
        "session.foreign.preview",
        "session.foreign.import",
        "session.history",
        "session.export",
    ] {
        let request = json!({"jsonrpc": "2.0", "id": 4, "method": method, "params": {}});
        redactor.redact_outbound(&request.to_string());
        let reply = json!({"jsonrpc": "2.0", "id": 4,
            "error": {"code": -32602, "message": MARKER, "data": {"title": MARKER}}});
        let redacted = redactor.redact_inbound(&reply.to_string());
        assert!(!text(&redacted).contains(MARKER), "{method}");
        assert_eq!(
            redacted.frame.as_ref().unwrap()["error"]["code"],
            json!(-32602)
        );
    }
}

#[test]
fn the_copy_leaves_no_word_and_keeps_its_ids() {
    let request = json!({"jsonrpc": "2.0", "id": 5, "method": "session.mutate", "params": {
        "session_id": "20261228_101500_abcdef123456-c1", "request_id": "one",
        "expected_revision": 0, "operation": "import",
        "payload": {"sessions": [{"id": "20261228_101500_abcdef123456-c1", "source": "cli",
            "title": MARKER, "cwd": format!("/{MARKER}"),
            "messages": [{"role": "user", "content": MARKER}]}]}}});
    let redacted = redactor().redact_outbound(&request.to_string());
    assert!(!text(&redacted).contains(MARKER));
    let params = &redacted.frame.as_ref().unwrap()["params"];
    assert_eq!(params["request_id"], json!("one"));
    assert_eq!(params["operation"], json!("import"));
    assert_eq!(params["payload"], json!(REDACTED));
}

#[test]
fn other_mutations_are_recorded_as_before() {
    let request = json!({"jsonrpc": "2.0", "id": 5, "method": "session.mutate", "params": {
        "session_id": "s", "request_id": "one", "expected_revision": 3, "operation": "title",
        "payload": {"title": "A name"}}});
    let redacted = redactor().redact_outbound(&request.to_string());
    assert_eq!(redacted.frame, Some(request));
}

#[test]
fn a_listed_import_keeps_its_id_and_loses_its_words() {
    for source in ["claude-code", "codex-cli"] {
        let reply = json!({"jsonrpc": "2.0", "id": 6, "result": {"sessions": [
            {"session_id": "a", "id": "a", "source": source, "title": MARKER, "preview": MARKER,
             "last_reply": MARKER, "cwd": format!("/{MARKER}"), "workspace": MARKER,
             "root_title": MARKER, "message_count": 2},
            {"session_id": "b", "id": "b", "source": "cli", "title": "Ordinary",
             "preview": "Ordinary words", "message_count": 2},
        ]}});
        let redacted = redactor().redact_inbound(&reply.to_string());
        assert!(!text(&redacted).contains(MARKER), "{source}");
        let rows = &redacted.frame.as_ref().unwrap()["result"]["sessions"];
        assert_eq!(rows[0]["session_id"], json!("a"));
        assert_eq!(rows[0]["message_count"], json!(2));
        assert_eq!(rows[1]["preview"], json!("Ordinary words"));
    }
}

#[test]
fn an_id_that_is_used_again_for_another_call_keeps_its_reply() {
    let mut redactor = redactor();
    let private = json!({"jsonrpc": "2.0", "id": 1, "method": "session.history", "params": {}});
    let ordinary = json!({"jsonrpc": "2.0", "id": 1, "method": "session.resume",
        "params": {"session_id": "b"}});
    redactor.redact_outbound(&private.to_string());
    redactor.redact_outbound(&ordinary.to_string());
    let reply = json!({"jsonrpc": "2.0", "id": 1,
        "result": {"session_id": "b", "messages": [{"role": "user", "text": "Ordinary words"}]}});
    let redacted = redactor.redact_inbound(&reply.to_string());
    assert_eq!(redacted.frame, Some(reply));
}
