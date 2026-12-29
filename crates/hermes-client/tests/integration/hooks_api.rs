use crate::mock_rest;

use hermes_client::hooks_api::{self, HooksError, NewHook};
use hermes_client::rest::{RestClient, RestError, RestOptions};
use mock_rest::{CountingMinter, MockRest};
use serde_json::{Value, json};
use std::sync::Arc;

const PATH: &str = "/api/ops/hooks?profile=work";
const HOOK: NewHook<'static> = NewHook {
    event: "post_tool_call",
    command: "touch /tmp/a b",
    matcher: Some("terminal"),
    timeout: 5,
    approve: false,
};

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
async fn a_hook_goes_out_with_its_permission_always_named() {
    let (mock, rest) = setup().await;
    mock.set_route("POST", PATH, |_| (200, json!({"ok": true})));
    hooks_api::add(&rest, "work", HOOK).await.unwrap();
    let bare = NewHook {
        matcher: None,
        approve: true,
        ..HOOK
    };
    hooks_api::add(&rest, "work", bare).await.unwrap();
    let sent = mock.requests().await;
    let body = |index: usize| serde_json::from_slice::<Value>(&sent[index].body).unwrap();
    assert_eq!(
        body(0),
        json!({"event": "post_tool_call", "command": "touch /tmp/a b", "matcher": "terminal",
            "timeout": 5, "approve": false})
    );
    assert_eq!(
        body(1),
        json!({"event": "post_tool_call", "command": "touch /tmp/a b", "timeout": 5,
            "approve": true})
    );
}

#[tokio::test]
async fn a_change_is_sent_once_whatever_comes_back() {
    let (mock, rest) = setup().await;
    mock.set_route("POST", PATH, |_| (401, json!({"detail": "no"})));
    let error = hooks_api::add(&rest, "work", HOOK).await.unwrap_err();
    assert!(matches!(error, HooksError::Rest(RestError::Unauthorized)));
    assert_eq!(mock.requests().await.len(), 1);
}

#[tokio::test]
async fn a_missing_hook_a_missing_profile_and_a_missing_route_are_told_apart() {
    let (mock, rest) = setup().await;
    let error = hooks_api::list(&rest, "work").await.unwrap_err();
    assert!(matches!(error, HooksError::NoRoute), "{error:?}");
    let answers = [
        (404, "No matching hook found", "gone"),
        (404, "Profile 'work' does not exist.", "refused"),
        (405, "Method Not Allowed", "no route"),
        (400, "event and command are required", "refused"),
        (409, "managed", "refused"),
        (500, "boom", "server"),
    ];
    for (status, detail, wanted) in answers {
        mock.set_route("DELETE", PATH, move |_| (status, json!({"detail": detail})));
        let error = hooks_api::remove(&rest, "work", "post_tool_call", "a")
            .await
            .unwrap_err();
        let got = match &error {
            HooksError::NoSuchHook => "gone",
            HooksError::Refused(said) => {
                assert_eq!(said, detail);
                "refused"
            }
            HooksError::NoRoute => "no route",
            HooksError::Rest(_) => "server",
        };
        assert_eq!(got, wanted, "{status} {detail}");
    }
}

#[tokio::test]
async fn the_setting_that_allows_every_hook_is_read_as_hermes_reads_it() {
    let (mock, rest) = setup().await;
    for (held, wanted) in [
        (json!({}), Some(false)),
        (json!({"hooks_auto_accept": true}), Some(true)),
        (json!({"hooks_auto_accept": " Yes "}), Some(true)),
        (json!({"hooks_auto_accept": "off"}), Some(false)),
        (json!({"hooks_auto_accept": 1}), Some(false)),
        (json!([]), None),
    ] {
        let answer = held.clone();
        mock.set_route("GET", "/api/config?profile=work", move |_| {
            (200, answer.clone())
        });
        let got = hooks_api::accepts_all(&rest, "work").await.unwrap();
        assert_eq!(got, wanted, "{held}");
    }
}
