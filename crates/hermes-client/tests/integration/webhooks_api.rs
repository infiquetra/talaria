//! The webhook routes: what goes out, and what is kept of an answer.

use crate::mock_rest;

use hermes_client::rest::{RestClient, RestError, RestOptions};
use hermes_client::webhooks_api::{self, WebhooksError};
use mock_rest::{CountingMinter, MockRest};
use serde_json::{Value, json};
use std::sync::Arc;

const LIST: &str = "/api/webhooks?profile=work";
const ALERTS: &str = "/api/webhooks/alerts?profile=work";
const SWITCH: &str = "/api/webhooks/alerts/enabled?profile=work";
const SECRET: &str = "canary-secret-of-a-webhook";

async fn setup() -> (MockRest, RestClient) {
    let mock = MockRest::start().await.allow_own_profile_selector("work");
    let rest = RestClient::new(
        &mock.origin(),
        Arc::new(CountingMinter::default()),
        RestOptions::default(),
    )
    .unwrap();
    (mock, rest)
}

#[tokio::test]
async fn the_list_keeps_no_secret_and_nothing_that_can_hold_one() {
    let (mock, rest) = setup().await;
    mock.set_route("GET", LIST, |_| {
        (
            200,
            json!({"enabled": false, "base_url": "http://localhost:8644", "subscriptions": [
                {"name": "alerts", "url": "http://localhost:8644/webhooks/alerts",
                 "deliver": "telegram", "enabled": false, "created_at": "2026-12-01T10:00:00Z",
                 "secret": SECRET, "secret_set": true, "description": SECRET, "prompt": SECRET,
                 "script": SECRET, "events": [SECRET], "profile": "work"},
                {"name": "builds", "url": null, "deliver": ["log"], "enabled": true},
            ]}),
        )
    });
    let list = webhooks_api::list(&rest, "work").await.unwrap();
    assert_eq!(list.enabled, Some(false));
    let [alerts, builds] = &list.webhooks[..] else {
        panic!("two webhooks");
    };
    assert_eq!(
        (&*alerts.name, &*alerts.url, &*alerts.deliver),
        (
            "alerts",
            "http://localhost:8644/webhooks/alerts",
            "telegram"
        )
    );
    assert_eq!(
        (alerts.enabled, alerts.secret_set),
        (Some(false), Some(true))
    );
    assert_eq!(alerts.profile.as_deref(), Some("work"));
    // An entry that somebody wrote by hand does not take the others with it.
    assert_eq!((&*builds.name, &*builds.deliver), ("builds", ""));
    assert_eq!((builds.enabled, builds.secret_set), (Some(true), None));
    assert_eq!(builds.url, "");
    for webhook in &list.webhooks {
        let kept = [&webhook.name, &webhook.url, &webhook.deliver];
        assert!(!kept.iter().any(|text| text.contains(SECRET)));
    }
    let printed = format!("{list:?}");
    assert!(!printed.contains(SECRET) && !printed.contains("alerts"));
}

#[tokio::test]
async fn a_change_names_its_webhook_and_its_profile_and_goes_out_once() {
    let (mock, rest) = setup().await;
    mock.set_route("PUT", SWITCH, |_| (200, json!({"ok": true})));
    mock.set_route("DELETE", ALERTS, |_| (500, json!({"detail": SECRET})));
    webhooks_api::switch(&rest, "work", "alerts", false)
        .await
        .unwrap();
    let error = webhooks_api::remove(&rest, "work", "alerts")
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        WebhooksError::Rest(RestError::Server { status: 500 })
    ));
    let sent = mock.requests().await;
    assert_eq!(sent.len(), 2);
    let body: Value = serde_json::from_slice(&sent[0].body).unwrap();
    assert_eq!(
        (&*sent[0].method, &*sent[0].path, body),
        ("PUT", SWITCH, json!({"enabled": false}))
    );
    assert_eq!(
        (&*sent[1].method, &*sent[1].path, sent[1].body.len()),
        ("DELETE", ALERTS, 0)
    );
}

#[tokio::test]
async fn a_refusal_is_told_apart_and_its_words_are_dropped() {
    let (mock, rest) = setup().await;
    for (status, detail) in [
        (404, "No subscription named 'alerts'"),
        (404, "Not Found"),
        (405, "Method Not Allowed"),
        (404, "Profile 'work' does not exist."),
        (400, SECRET),
        (403, SECRET),
    ] {
        mock.set_route("PUT", SWITCH, move |_| (status, json!({"detail": detail})));
        let error = webhooks_api::switch(&rest, "work", "alerts", true)
            .await
            .unwrap_err();
        let is_right = match (status, detail) {
            (404, "Not Found") | (405, _) => matches!(error, WebhooksError::NoRoute),
            (404, text) if text.starts_with("No subscription") => {
                matches!(error, WebhooksError::NoSuchWebhook)
            }
            (404, _) => matches!(error, WebhooksError::NoSuchProfile),
            (code, _) => matches!(error, WebhooksError::Refused(told) if told == code),
        };
        assert!(is_right, "{status} {detail}: {error:?}");
        assert!(!format!("{error:?}").contains(SECRET));
    }
    mock.set_route("GET", LIST, |_| (200, json!({"subscriptions": SECRET})));
    let error = webhooks_api::list(&rest, "work").await.unwrap_err();
    assert!(matches!(error, WebhooksError::Rest(RestError::BadBody(_))));
    assert!(!format!("{error:?}").contains(SECRET));
}
