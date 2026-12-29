use crate::mock_rest;

use hermes_client::archived_api::{PAGE, archived_sessions};
use hermes_client::rest::{RestClient, RestError, RestOptions};
use mock_rest::{CountingMinter, MockRest};
use serde_json::json;
use std::sync::Arc;

const ROUTE: &str = "/api/sessions";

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
async fn only_the_archived_ones_of_the_profile_are_asked_for() {
    let (mock, rest) = setup().await;
    mock.set_route("GET", ROUTE, |_| {
        (
            200,
            json!({"sessions": [], "total": 0, "limit": 100, "offset": 100, "storage": null}),
        )
    });
    let answer = archived_sessions(&rest, "work", PAGE).await.unwrap();
    assert_eq!(answer["total"], 0);
    assert_eq!(
        mock.requests().await[0].path,
        "/api/sessions?archived=only&order=recent&limit=100&offset=100&profile=work"
    );
}

#[tokio::test]
async fn a_gateway_without_the_list_is_told_from_a_failure() {
    let (_mock, rest) = setup().await;
    let error = archived_sessions(&rest, "work", 0).await.unwrap_err();
    assert!(matches!(error, RestError::NotFound { .. }), "{error:?}");
}
