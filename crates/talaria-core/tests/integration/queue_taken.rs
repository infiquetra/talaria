//! What becomes of a prompt that Hermes took, read from receipts that Hermes v1.1.1 gave.
//!
//! `prompt_receipts.jsonl` was recorded from a gateway with a scripted model: prompts that ran in
//! different ways, one command, and prompts that were lost in the moment of a stop.

use serde_json::{Value, json};
use talaria_core::directory::rows::RowKey;
use talaria_core::queue::AdmissionId;
use talaria_core::queue::taken::{
    MAX_TAKEN, TakenPrompts, TurnEnd, Verdict, is_command, turn_end, verdict,
};

const NOTICE: &str = "⏳ Gateway is shutting down and is not accepting new work right now.";

fn recorded() -> Vec<Value> {
    include_str!("../data/prompt_receipts.jsonl")
        .lines()
        .map(|line| serde_json::from_str(line).expect("a recorded line"))
        .collect()
}

fn read(receipt: &Value) -> Verdict {
    let id = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let session = id(&receipt["ref"]["session_id"]);
    verdict(receipt, &session, &id(&receipt["admission_id"]))
}

fn lost() -> Value {
    let all = recorded();
    let lost = all.iter().find(|line| line["case"] == "lost at a stop");
    lost.expect("a lost prompt")["receipt"].clone()
}

#[test]
fn only_the_recorded_lost_prompts_did_not_run() {
    let mut counts = (0, 0);
    for line in recorded() {
        let case = line["case"].as_str().expect("a name");
        let Some(receipt) = line.get("receipt") else {
            continue;
        };
        if case == "lost at a stop" {
            counts.0 += 1;
            assert_eq!(read(receipt), Verdict::NotRun(NOTICE.to_owned()), "{case}");
        } else if case == "a command of Hermes" {
            // Its receipt has the same form, so a command is never asked about.
            assert!(matches!(read(receipt), Verdict::NotRun(_)));
            assert!(is_command(line["text"].as_str().expect("its text")));
        } else {
            counts.1 += 1;
            assert_eq!(read(receipt), Verdict::Over, "{case}");
        }
    }
    assert!(counts.0 >= 1 && counts.1 >= 7, "{counts:?}");
}

#[test]
fn a_receipt_with_anything_missing_or_unknown_gives_nothing_back() {
    let change = |path: &str, value: Option<Value>| {
        let mut receipt = lost();
        let (parent, key) = path.rsplit_once('/').expect("a path");
        let fields = receipt.pointer_mut(parent).expect("the parent");
        let fields = fields.as_object_mut().expect("an object");
        match value {
            Some(value) => fields.insert(key.to_owned(), value),
            None => fields.remove(key),
        };
        receipt
    };
    let cases = [
        ("/status", None),
        ("/status", Some(json!("unknown"))),
        ("/status", Some(json!("done"))),
        ("/outcome", None),
        ("/outcome", Some(json!(null))),
        ("/outcome", Some(json!("failed"))),
        ("/outcome", Some(json!("interrupted"))),
        ("/outcome", Some(json!("cancelled"))),
        ("/outcome", Some(json!("steered"))),
        ("/result", None),
        ("/result", Some(json!(null))),
        ("/result", Some(json!("text"))),
        ("/result/final_response", None),
        ("/result/final_response", Some(json!(null))),
        // Hermes says nothing when it keeps a message for a turn that runs.
        ("/result/final_response", Some(json!(""))),
        ("/result/final_response", Some(json!(" \n"))),
        ("/result/persisted_turn", Some(json!({"user_row_id": 1}))),
        ("/result/persisted_turn", Some(json!({}))),
        ("/result/persisted_turn", Some(json!(null))),
        ("/result/api_calls", Some(json!(1))),
        ("/result/api_calls", Some(json!(0))),
        ("/result/messages", Some(json!([{"role": "user"}]))),
        ("/usage", Some(json!({"total_tokens": 3}))),
        ("/ref", None),
    ];
    for (path, value) in cases {
        let said = {
            let receipt = change(path, value.clone());
            let id = receipt["admission_id"].as_str().expect("an id").to_owned();
            let session = lost()["ref"]["session_id"]
                .as_str()
                .expect("one")
                .to_owned();
            verdict(&receipt, &session, &id)
        };
        assert_eq!(said, Verdict::Over, "{path} {value:?}");
    }
    let receipt = lost();
    assert_eq!(verdict(&receipt, "another", "another"), Verdict::Over);
    for answer in [json!(null), json!([]), json!("text"), json!({})] {
        assert_eq!(verdict(&answer, "", ""), Verdict::Over);
    }
    for status in ["queued", "started"] {
        let receipt = change("/status", Some(json!(status)));
        assert_eq!(read(&receipt), Verdict::Open);
    }
}

#[test]
fn the_reason_is_what_hermes_said_in_any_language() {
    let reason = "Das Gateway wird beendet.";
    let mut receipt = lost();
    receipt["result"]["final_response"] = json!(reason);
    assert_eq!(read(&receipt), Verdict::NotRun(reason.to_owned()));
}

#[test]
fn a_command_is_what_hermes_reads_as_one() {
    for text in [
        "/help",
        "  /help me",
        "/Title The harbor",
        "/",
        "/help@hermes",
        "/help@some/where",
        "@file:a.txt\n/help",
        "@IMAGE:/a/b.png\n@url:https://example.invalid/\n  /undo 2",
        "/undo\nand more",
    ] {
        assert!(is_command(text), "{text:?}");
    }
    for text in [
        "",
        "hello",
        "run /help",
        "/home/me/file is broken",
        "/usr/bin",
        "@file:a.txt say /help",
        "@file:a.txt\nsay hello",
        "@someone\n/help",
        "ä/help",
    ] {
        assert!(!is_command(text), "{text:?}");
    }
}

#[test]
fn the_end_of_a_turn_that_ran_has_what_a_notice_lacks() {
    let event = |payload: Value| json!({"type": "message.complete", "admission_id": "a", "payload": payload});
    for payload in [
        json!({"status": "complete", "outcome": "completed", "persisted_turn": {"row_ids": [1]}}),
        json!({"status": "complete", "usage": {"total": 1}}),
        json!({"status": "error"}),
        json!({"status": "interrupted", "outcome": "interrupted"}),
        json!({"status": "complete", "outcome": "failed"}),
    ] {
        let said = event(payload.clone());
        assert_eq!(turn_end(&said), Some(("a", TurnEnd::Ran)), "{payload}");
    }
    for payload in [
        json!({"status": "complete", "outcome": "completed", "text": NOTICE}),
        json!({"status": "complete", "text": "an answer", "usage": {}, "persisted_turn": null}),
    ] {
        let said = event(payload.clone());
        assert_eq!(turn_end(&said), Some(("a", TurnEnd::OnlyText)), "{payload}");
    }
    let mut start = event(json!({"usage": {"total": 1}}));
    start["type"] = json!("message.start");
    assert_eq!(turn_end(&start), None);
    assert_eq!(turn_end(&json!({"type": "message.complete"})), None);

    let ends: Vec<_> = recorded()
        .iter()
        .filter_map(|line| turn_end(line.get("event")?).map(|(_, end)| end))
        .collect();
    assert_eq!(ends, [TurnEnd::Ran, TurnEnd::OnlyText]);
}

fn owner(session: &str) -> RowKey {
    RowKey {
        profile: "default".to_owned(),
        session_id: session.to_owned(),
    }
}

fn admission(id: &str) -> AdmissionId {
    AdmissionId(id.to_owned())
}

#[test]
fn a_prompt_is_asked_for_on_a_new_connection_until_there_is_an_answer() {
    let mut taken = TakenPrompts::default();
    taken.add(admission("a"), owner("one"), "first", 1);
    taken.add(admission("b"), owner("two"), "second", 1);
    taken.add(admission("c"), owner("one"), "third", 1);
    taken.attached(&owner("one"), 1);
    assert!(!taken.has_due(), "the same connection");
    taken.attached(&owner("one"), 2);
    assert_eq!(taken.take_due(|_| false), []);
    let due = [(owner("one"), vec!["a".to_owned(), "c".to_owned()])];
    assert_eq!(taken.take_due(|_| true), due);
    taken.attached(&owner("one"), 2);
    assert!(!taken.has_due(), "asked already");
    assert_eq!(taken.remove(&admission("a")), Some("first"));
    assert_eq!(taken.remove(&admission("a")), None);
    // There was no answer for the other one.
    taken.attached(&owner("one"), 3);
    assert_eq!(taken.take_due(|_| true)[0].1, ["c"]);
    taken.still_open(&admission("c"));
    taken.attached(&owner("one"), 4);
    assert!(!taken.has_due(), "one answer is enough");
    // Its end came after that, with only a text.
    taken.ended(&admission("c"), &owner("one"), TurnEnd::OnlyText, 4);
    taken.attached(&owner("one"), 5);
    assert_eq!(taken.take_due(|_| true)[0].1, ["c"]);
    taken.forget(&owner("two"));
    taken.attached(&owner("two"), 3);
    assert!(!taken.has_due());
}

#[test]
fn the_list_stays_short_and_keeps_the_newest() {
    let mut taken = TakenPrompts::default();
    for at in 0..MAX_TAKEN + 3 {
        taken.add(admission(&at.to_string()), owner("one"), at, 1);
    }
    assert_eq!(taken.remove(&admission("2")), None);
    assert_eq!(taken.remove(&admission("3")), Some(3));
}

#[test]
fn a_notice_is_settled_when_a_later_turn_of_its_session_runs_on_the_same_connection() {
    let notice = |ran_in: &str, ran_on: u64| {
        let mut taken = TakenPrompts::default();
        taken.add(admission("a"), owner("one"), "first", 1);
        taken.add(admission("b"), owner("one"), "second", 1);
        taken.ended(&admission("a"), &owner("one"), TurnEnd::OnlyText, 1);
        taken.ended(&admission("other"), &owner(ran_in), TurnEnd::Ran, ran_on);
        (
            taken.remove(&admission("a")).is_some(),
            taken.remove(&admission("b")).is_some(),
        )
    };
    assert_eq!(notice("one", 1), (false, true));
    assert_eq!(notice("two", 1), (true, true), "another session");
    // After a stop the next process runs what waited, and that says nothing about the notice.
    assert_eq!(notice("one", 2), (true, true), "after a reconnect");
}
