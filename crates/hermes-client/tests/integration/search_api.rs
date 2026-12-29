use crate::mock_rest;

use hermes_client::rest::{RestClient, RestError, RestOptions};
use hermes_client::search_api::search_sessions;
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
async fn the_words_and_the_kinds_that_no_list_has_go_to_hermes() {
    let (mock, rest) = setup().await;
    mock.set_route("GET", "/api/sessions/search", |_| {
        (200, json!({"results": []}))
    });
    let answer = search_sessions(&rest, "work", "zebra & \"deploy\"")
        .await
        .unwrap();
    assert_eq!(answer["results"], json!([]));
    assert_eq!(
        mock.requests().await[0].path,
        "/api/sessions/search?q=zebra%20%26%20%22deploy%22&limit=100&exclude_sources=cron,\
         subagent,tool,oneshot,kanban,api_server,acp,a2a,bot_room,bot_peer_dm,\
         curator,batch,webui,recovered,import,unknown&profile=work"
    );
}

#[tokio::test]
async fn a_gateway_without_the_search_is_told_from_a_failure_and_keeps_the_words() {
    let (_mock, rest) = setup().await;
    let error = search_sessions(&rest, "work", "zebra").await.unwrap_err();
    assert!(matches!(error, RestError::NotFound { .. }), "{error:?}");
    assert!(!format!("{error:?} {error}").contains("zebra"));
}
