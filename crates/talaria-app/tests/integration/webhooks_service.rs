//! Changing a webhook: what goes out, and what the answer is made of.

use crate::capabilities_fixture::mock_rest::{CountingMinter, MockRest};
use hermes_client::rest::{RestClient, RestOptions};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use talaria_app::webhooks::{change, read};
use talaria_core::connectors::{WebhookAction, WebhookChange, WebhookOutcome};

const LIST: &str = "/api/webhooks?profile=work";
const PLATFORMS: &str = "/api/messaging/platforms?profile=work";
const ALERTS: &str = "/api/webhooks/alerts?profile=work";
const SWITCH: &str = "/api/webhooks/alerts/enabled?profile=work";
const SECRET: &str = "canary-secret-of-a-webhook";

type Held = Arc<Mutex<Vec<Value>>>;

fn row(name: &str, enabled: bool) -> Value {
    json!({"name": name, "url": format!("http://localhost:8644/webhooks/{name}"),
        "deliver": "log", "enabled": enabled, "created_at": "2026-12-01T10:00:00Z",
        "secret_set": true, "secret": SECRET, "prompt": SECRET})
}

fn client(mock: &MockRest) -> RestClient {
    RestClient::new(
        &mock.origin(),
        Arc::new(CountingMinter::default()),
        RestOptions::default(),
    )
    .unwrap()
}

/// A Hermes that keeps two webhooks, `alerts` and `builds`.
async fn hermes() -> (MockRest, RestClient, Held) {
    let mock = MockRest::start().await.allow_own_profile_selector("work");
    let held: Held = Arc::new(Mutex::new(vec![row("alerts", true), row("builds", true)]));
    let list = held.clone();
    mock.set_route("GET", LIST, move |_| {
        let rows = list.lock().unwrap().clone();
        (200, json!({"enabled": true, "subscriptions": rows}))
    });
    mock.set_route("GET", PLATFORMS, |_| {
        (
            200,
            json!({"platforms": [{"id": "webhook", "name": "Webhooks", "enabled": true,
                "state": "connected", "error_message": SECRET, "ingress_url": null,
                "env_vars": [{"key": "WEBHOOK_PORT", "is_set": true}]}]}),
        )
    });
    let list = held.clone();
    mock.set_route("PUT", SWITCH, move |request| {
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        for row in list.lock().unwrap().iter_mut() {
            if row["name"] == "alerts" {
                row["enabled"] = body["enabled"].clone();
            }
        }
        (200, json!({"ok": true}))
    });
    let list = held.clone();
    mock.set_route("DELETE", ALERTS, move |_| {
        list.lock().unwrap().retain(|row| row["name"] != "alerts");
        (200, json!({"ok": true}))
    });
    let rest = client(&mock);
    (mock, rest, held)
}

/// The change of `alerts` as it stands on the screen now.
async fn shown(rest: &RestClient, action: WebhookAction) -> WebhookChange {
    let list = read(rest, "work").await.unwrap();
    let webhook = list.webhooks.into_iter().find(|row| row.name == "alerts");
    WebhookChange {
        webhook: webhook.unwrap(),
        action,
    }
}

/// The changes that went out, as `METHOD path`.
async fn sent(mock: &MockRest) -> Vec<String> {
    let requests = mock.requests().await;
    let changes = requests.iter().filter(|request| request.method != "GET");
    changes
        .map(|request| format!("{} {}", request.method, request.path))
        .collect()
}

#[tokio::test]
async fn the_list_comes_with_what_is_known_of_the_webhook_part() {
    let (mock, rest, _) = hermes().await;
    let list = read(&rest, "work").await.unwrap();
    assert_eq!((list.is_on, list.webhooks.len()), (Some(true), 2));
    let listener = list.listener.clone().unwrap();
    assert!(listener.is_on && listener.has_env_port);
    assert_eq!(listener.state.as_deref(), Some("connected"));
    assert!(!format!("{list:?}").contains(SECRET));
    // Without the platforms the list still comes, and does not guess.
    mock.set_route("GET", PLATFORMS, |_| (500, json!({})));
    let list = read(&rest, "work").await.unwrap();
    assert_eq!((list.webhooks.len(), list.listener), (2, None));
}

#[tokio::test]
async fn a_switch_goes_out_once_for_its_row_and_the_list_is_read_after_it() {
    let (mock, rest, held) = hermes().await;
    let wanted = shown(&rest, WebhookAction::Switch(false)).await;
    let answer = change(&rest, "work", wanted).await;
    assert_eq!(answer.outcome, WebhookOutcome::Done);
    let list = answer.list.unwrap();
    assert_eq!(list.webhooks[0].is_on, Some(false));
    assert_eq!(list.webhooks[1].is_on, Some(true));
    assert_eq!(sent(&mock).await, [format!("PUT {SWITCH}")]);
    assert_eq!(held.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn removing_takes_the_row_that_was_shown_and_no_other() {
    let (mock, rest, held) = hermes().await;
    let wanted = shown(&rest, WebhookAction::Remove).await;
    let answer = change(&rest, "work", wanted).await;
    assert_eq!(answer.outcome, WebhookOutcome::Done);
    assert_eq!(answer.list.unwrap().webhooks[0].name, "builds");
    assert_eq!(sent(&mock).await, [format!("DELETE {ALERTS}")]);
    assert_eq!(held.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn nothing_is_sent_for_a_row_that_is_another_one_now() {
    let (mock, rest, held) = hermes().await;
    let wanted = shown(&rest, WebhookAction::Remove).await;
    // Another program removes it and makes a new one with the same name.
    held.lock().unwrap()[0]["created_at"] = json!("2026-12-02T10:00:00Z");
    let answer = change(&rest, "work", wanted.clone()).await;
    assert_eq!(answer.outcome, WebhookOutcome::Stale);
    assert_eq!(answer.list.unwrap().webhooks.len(), 2);
    held.lock().unwrap().remove(0);
    let answer = change(&rest, "work", wanted).await;
    assert_eq!(answer.outcome, WebhookOutcome::Gone);
    assert_eq!(answer.list.unwrap().webhooks.len(), 1);
    assert!(sent(&mock).await.is_empty());
}

#[tokio::test]
async fn a_row_that_goes_in_the_last_moment_is_gone() {
    let (mock, rest, held) = hermes().await;
    let wanted = shown(&rest, WebhookAction::Switch(false)).await;
    mock.set_route("PUT", SWITCH, move |_| {
        held.lock().unwrap().remove(0);
        (404, json!({"detail": "No subscription named 'alerts'"}))
    });
    let answer = change(&rest, "work", wanted).await;
    assert_eq!(answer.outcome, WebhookOutcome::Gone);
    assert_eq!(answer.list.unwrap().webhooks.len(), 1);
}

#[tokio::test]
async fn a_lost_answer_is_not_known_and_the_list_is_read_again() {
    let (mock, rest, held) = hermes().await;
    let wanted = shown(&rest, WebhookAction::Switch(false)).await;
    mock.drop_after_request("PUT", SWITCH).await;
    let answer = change(&rest, "work", wanted).await;
    assert_eq!(answer.outcome, WebhookOutcome::Unknown { status: None });
    let really = held.lock().unwrap()[0]["enabled"].as_bool();
    assert_eq!(answer.list.unwrap().webhooks[0].is_on, really);
    assert_eq!(sent(&mock).await.len(), 1);
}

#[tokio::test]
async fn a_refusal_that_quotes_a_secret_is_told_without_its_words() {
    let (mock, rest, _) = hermes().await;
    for (status, outcome) in [
        (400, WebhookOutcome::Refused(400)),
        (500, WebhookOutcome::Unknown { status: Some(500) }),
    ] {
        let wanted = shown(&rest, WebhookAction::Switch(false)).await;
        mock.set_route("PUT", SWITCH, move |_| (status, json!({"detail": SECRET})));
        let answer = change(&rest, "work", wanted).await;
        assert_eq!(answer.outcome, outcome);
        assert!(!answer.told().contains(SECRET) && !answer.told().is_empty());
        assert!(!format!("{answer:?}").contains(SECRET));
    }
}

#[tokio::test]
async fn a_name_that_hermes_would_read_as_another_one_is_not_sent() {
    let (mock, rest, held) = hermes().await;
    // `Alerts` stands beside `alerts`, and Hermes would switch the second one.
    held.lock().unwrap().push(row("Alerts", true));
    for name in ["Alerts", "alerts/enabled", "..", " alerts"] {
        let mut wanted = shown(&rest, WebhookAction::Remove).await;
        wanted.webhook.name = name.to_owned();
        let answer = change(&rest, "work", wanted).await;
        assert!(
            matches!(answer.outcome, WebhookOutcome::NotSent(_)),
            "{name}"
        );
    }
    assert!(sent(&mock).await.is_empty());
}

#[tokio::test]
async fn an_older_gateway_gets_one_sentence() {
    let mock = MockRest::start().await.allow_own_profile_selector("work");
    mock.set_route("GET", LIST, |_| (404, json!({"detail": "Not Found"})));
    let said = read(&client(&mock), "work").await.unwrap_err();
    assert_eq!(
        said,
        "This Hermes can't show or change webhooks. A newer one can."
    );
}
