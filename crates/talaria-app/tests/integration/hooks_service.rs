//! Changing the shell hooks of a profile: what goes out, and what the answer is made of.

use crate::capabilities_fixture::mock_rest::{CountingMinter, MockRest};
use hermes_client::rest::{RestClient, RestOptions};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use talaria_app::hooks::{change, read};
use talaria_core::hooks::{Ask, Basis, Change, Command, HookRequest, Outcome};

const HOOKS: &str = "/api/ops/hooks?profile=work";
const CONFIG: &str = "/api/config?profile=work";
const KEY: &str = "sk-ant-api03-0123456789abcdefghijklmnopqrstuvwxyz";

type Held = Arc<Mutex<Vec<Value>>>;

fn row(event: &str, command: &str, allowed: bool) -> Value {
    json!({"event": event, "matcher": null, "command": command, "timeout": 60,
        "allowed": allowed, "approved_at": null, "executable": true})
}

/// A Hermes that keeps its hooks and says `status` to each change.
async fn hermes(rows: Vec<Value>, status: u16) -> (MockRest, RestClient, Held) {
    let mock = MockRest::start().await.allow_own_profile_selector("work");
    let held: Held = Arc::new(Mutex::new(rows));
    let list = held.clone();
    mock.set_route("GET", HOOKS, move |_| {
        let hooks = list.lock().unwrap().clone();
        (
            200,
            json!({"hooks": hooks, "valid_events": ["post_tool_call"]}),
        )
    });
    mock.set_route("GET", CONFIG, |_| (200, json!({"model": {}})));
    let list = held.clone();
    mock.set_route("POST", HOOKS, move |request| {
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        let text = |key: &str| body[key].as_str().unwrap();
        let allowed = body["approve"].as_bool().unwrap();
        let hook = row(text("event"), text("command"), allowed);
        list.lock().unwrap().push(hook);
        (status, json!({"ok": true}))
    });
    let list = held.clone();
    mock.set_route("DELETE", HOOKS, move |request| {
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        let mut rows = list.lock().unwrap();
        for row in rows
            .iter_mut()
            .filter(|row| row["command"] == body["command"])
        {
            row["allowed"] = json!(false);
        }
        if status == 200 {
            rows.retain(|row| row["event"] != body["event"] || row["command"] != body["command"]);
        }
        (status, json!({"detail": "No matching hook found"}))
    });
    let rest = RestClient::new(
        &mock.origin(),
        Arc::new(CountingMinter::default()),
        RestOptions::default(),
    )
    .unwrap();
    (mock, rest, held)
}

fn add() -> Change {
    Change::Add {
        request: HookRequest {
            event: "post_tool_call".to_owned(),
            command: Command::new("a"),
            matcher: None,
            timeout: 60,
        },
        approve: false,
    }
}

fn remove() -> Change {
    Change::Remove {
        event: "post_tool_call".to_owned(),
        command: Command::new("a"),
    }
}

async fn asked(rest: &RestClient, wanted: &Change) -> Basis {
    let ask: Ask = wanted.ask();
    Basis::of(&ask, &read(rest, "work").await.unwrap())
}

async fn methods(mock: &MockRest) -> Vec<String> {
    let requests = mock.requests().await;
    let hooks = requests.iter().filter(|request| request.path == HOOKS);
    hooks.map(|request| request.method.clone()).collect()
}

#[tokio::test]
async fn the_list_hides_a_key_and_keeps_the_exact_command() {
    let command = format!("curl -H 'x-api-key: {KEY}' http://localhost");
    let at_front = format!("API_KEY={KEY} notify");
    let rows = [&command, &at_front, KEY, "notify --quiet"];
    let rows = rows.map(|command| row("post_tool_call", command, true));
    let (_mock, rest, _) = hermes(rows.to_vec(), 200).await;
    let list = read(&rest, "work").await.unwrap();
    assert_eq!(list.accepts_all, Some(false));
    assert_eq!(list.hooks[0].command.text(), command);
    let summaries: Vec<_> = list.hooks.iter().map(|hook| hook.summary.text()).collect();
    assert_eq!(
        summaries,
        [
            "curl [the rest is hidden: it looks like a key]",
            "[hidden: looked like a credential]",
            "[hidden: looked like a credential]",
            "notify --quiet",
        ]
    );
}

#[tokio::test]
async fn a_change_is_sent_between_two_reads() {
    let (mock, rest, _) = hermes(Vec::new(), 200).await;
    let basis = asked(&rest, &add()).await;
    let answer = change(&rest, "work", &add(), &basis).await;
    assert_eq!(answer.outcome, Outcome::Done);
    let list = answer.list.unwrap();
    assert_eq!((list.hooks.len(), list.hooks[0].is_allowed), (1, false));
    assert_eq!(methods(&mock).await, ["GET", "GET", "POST", "GET"]);
}

#[tokio::test]
async fn nothing_is_sent_when_the_question_told_of_another_list() {
    let (mock, rest, held) = hermes(vec![row("post_tool_call", "a", true)], 200).await;
    let basis = asked(&rest, &remove()).await;
    // Another program allows the same command at another event meanwhile.
    held.lock().unwrap().push(row("pre_tool_call", "a", true));
    let answer = change(&rest, "work", &remove(), &basis).await;
    assert_eq!(answer.outcome, Outcome::Stale);
    assert_eq!(answer.list.unwrap().hooks.len(), 2);
    assert!(!methods(&mock).await.contains(&"DELETE".to_owned()));
}

#[tokio::test]
async fn a_404_brings_the_list_with_the_permission_gone() {
    let (_mock, rest, _) = hermes(vec![row("post_tool_call", "a", true)], 404).await;
    let basis = asked(&rest, &remove()).await;
    let answer = change(&rest, "work", &remove(), &basis).await;
    assert_eq!(answer.outcome, Outcome::NotFound);
    let list = answer.list.unwrap();
    assert!(!list.hooks[0].is_allowed);
}

#[tokio::test]
async fn a_lost_answer_is_not_known_and_nothing_is_sent_twice() {
    let (mock, rest, held) = hermes(Vec::new(), 200).await;
    let basis = asked(&rest, &add()).await;
    mock.drop_after_request("POST", HOOKS).await;
    let answer = change(&rest, "work", &add(), &basis).await;
    assert_eq!(answer.outcome, Outcome::Unknown { status: None });
    assert_eq!(answer.list.unwrap().hooks.len(), held.lock().unwrap().len());
    let posts = methods(&mock).await;
    assert_eq!(posts.iter().filter(|method| *method == "POST").count(), 1);

    let (_mock, rest, _) = hermes(Vec::new(), 500).await;
    let basis = asked(&rest, &add()).await;
    let answer = change(&rest, "work", &add(), &basis).await;
    assert_eq!(answer.outcome, Outcome::Unknown { status: Some(500) });
}

#[tokio::test]
async fn an_older_hermes_gets_one_plain_sentence() {
    let mock = MockRest::start().await.allow_own_profile_selector("work");
    let minter = Arc::new(CountingMinter::default());
    let rest = RestClient::new(&mock.origin(), minter, RestOptions::default()).unwrap();
    let said = read(&rest, "work").await.unwrap_err();
    assert_eq!(
        said,
        "This Hermes can't show or change shell hooks. A newer one can."
    );
}
