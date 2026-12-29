use crate::mock_rest;

use hermes_client::rest::{RestClient, RestError, RestOptions};
use hermes_client::session_costs_api::session_costs;
use mock_rest::{CountingMinter, MockRest};
use serde_json::json;
use std::sync::Arc;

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
async fn one_request_asks_for_the_newest_sessions_of_the_profile() {
    let (mock, rest) = setup().await;
    mock.set_route("GET", "/api/sessions", |_| {
        (
            200,
            json!({"sessions": [{"id": "s-1", "estimated_cost_usd": 0.5}], "total": 1}),
        )
    });
    let answer = session_costs(&rest, "work").await.unwrap();
    assert_eq!(answer["sessions"][0]["id"], "s-1");
    let requests = mock.requests().await;
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].path,
        "/api/sessions?order=recent&limit=100&profile=work"
    );
}

#[tokio::test]
async fn a_gateway_without_the_list_is_told_from_a_failure() {
    let (_mock, rest) = setup().await;
    let error = session_costs(&rest, "work").await.unwrap_err();
    assert!(matches!(error, RestError::NotFound { .. }), "{error:?}");
}
