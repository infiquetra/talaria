//! The rows have the shape of those that stock Hermes v1.1.1 gave.

use serde_json::{Value, json};
use talaria_core::directory::rows::RowOrigin;
use talaria_core::directory::words::FoundLine;

use super::{HIDDEN, line, read};

fn row(id: &str, role: Value, snippet: &str) -> Value {
    json!({
        "snippet": snippet, "role": role, "source": "local", "model": "fake",
        "session_started": 1_798_502_428.7, "last_active": 1_798_502_429.1, "session_id": id,
        "lineage_root": id, "profile": "work", "is_default_profile": true, "id": id,
        "title": "Notes", "started_at": 1_798_502_428.7, "ended_at": null, "is_active": false,
        "message_count": 4, "preview": "hello", "parent_session_id": null, "archived": false,
    })
}

fn text(line: &FoundLine) -> String {
    line.parts.iter().map(|part| part.text.as_str()).collect()
}

fn words(line: &FoundLine) -> Vec<&str> {
    let parts = line.parts.iter().filter(|part| part.word.is_some());
    parts.map(|part| part.text.as_str()).collect()
}

fn shown(snippet: &str, query: &str) -> String {
    text(&line(None, snippet, query))
}

#[test]
fn only_a_message_is_a_hit_in_the_messages() {
    let answer = json!({"results": [
        row("by-title", Value::Null, "the first prompt"),
        row("by-words", json!("user"), "the >>>zebra<<< again"),
    ]});
    let answer = read("work", "zebra", &answer).unwrap();
    assert_eq!(answer.found.len(), 1);
    let found = &answer.found[0];
    assert_eq!(found.row.key.session_id, "by-words");
    assert_eq!(found.row.key.profile, "work");
    assert_eq!(found.row.message_count, 4);
    assert_eq!(found.row.activity(), Some(1_798_502_429.1));
    assert_eq!(text(&found.line), "the zebra again");
    assert_eq!(words(&found.line), ["zebra"]);
    assert!(!answer.has_more);
}

#[test]
fn an_archived_one_is_known_as_such_and_a_job_is_left_out() {
    let mut archived = row("old", json!("assistant"), ">>>zebra<<<");
    archived["archived"] = json!(true);
    let mut job = row("job", json!("assistant"), ">>>zebra<<<");
    job["source"] = json!("cron");
    let answer = read("work", "zebra", &json!({"results": [job, archived]})).unwrap();
    assert_eq!(answer.found.len(), 1);
    assert!(answer.found[0].row.origin == RowOrigin::Archived);
}

#[test]
fn an_answer_as_long_as_the_limit_says_that_there_can_be_more() {
    let rows: Vec<Value> = (0..100)
        .map(|n| row(&n.to_string(), json!("user"), ">>>zebra<<<"))
        .collect();
    assert!(
        read("work", "zebra", &json!({"results": rows}))
            .unwrap()
            .has_more
    );
}

#[test]
fn an_answer_that_is_none_is_a_phrase() {
    let error = read("work", "zebra", &json!({"detail": "no"})).err();
    assert_eq!(error.as_deref(), Some("this Hermes gateway cannot do it"));
}

#[test]
fn a_credential_with_marks_in_it_is_hidden() {
    let token = format!("ghp_>>>{}<<<", "abcdefghij0123456789abcdefghij0123456789");
    let line = shown(
        &format!("first line\nthe key {token} is\nlast line"),
        "abcdefghij",
    );
    assert_eq!(line, format!("first line {HIDDEN} last line"));
}

#[test]
fn nothing_after_the_first_line_of_a_private_key_is_shown() {
    let key = ["-----BEGIN RSA PRIVATE", " KEY-----"].concat();
    let line = shown(&format!("my >>>zebra<<<\n{key}\nabc\ndef"), "zebra");
    assert_eq!(line, format!("my zebra {HIDDEN} {HIDDEN} {HIDDEN}"));
}

#[test]
fn a_field_with_the_name_of_a_secret_is_hidden_in_cut_json() {
    for text in [
        r#"...>>>zebra<<<", "api_key": "hunter2hunter2", "x"#,
        r#"...>>>zebra<<<\", \"password\": \"hunter2hunter2\", \"x"#,
    ] {
        assert_eq!(shown(text, "zebra"), HIDDEN, "{text}");
    }
    for text in [
        r#">>>zebra<<<: "tokens": 12, "api_key": "", "note": "x""#,
        ">>>zebra<<<: the password is in the safe",
    ] {
        assert!(shown(text, "zebra").starts_with("zebra"), "{text}");
    }
}
