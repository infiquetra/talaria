//! The ways that give a sub-agent its model, as they travel.

use crate::mock_rest;

use std::sync::Arc;

use hermes_client::{
    RestClient, RestError, RestOptions, RouteEntry, config_without_routes, delegation_routing,
    save_named_routes, select_delegation_way,
};
use mock_rest::{CountingMinter, MockRest};
use serde_json::json;

const KEY: &str = "zqkey-4711-never-shown";

fn client(mock: &MockRest) -> RestClient {
    let minter = Arc::new(CountingMinter::default());
    RestClient::new(&mock.origin(), minter, RestOptions::default()).expect("loopback client")
}

#[tokio::test]
async fn the_routes_leave_the_configuration_before_anybody_sees_them() {
    let mock = MockRest::start().await;
    mock.script(
        "GET",
        "/api/config",
        200,
        json!({"model": "m", "delegation": {"provider": "p", "backends": {
            "model_map": {"options": [{"name": "fast", "api_key": KEY}, 3], "note": 1}
        }}}),
    );
    let (config, file) = config_without_routes(&client(&mock)).await.unwrap();
    assert_eq!(
        config,
        json!({"model": "m", "delegation": {"provider": "p"}})
    );
    assert_eq!((file.routes.len(), file.strangers), (1, 1));
    assert_eq!(file.extra, ["note"]);
    assert!(!format!("{file:?}").contains("4711"));
}

#[tokio::test]
async fn an_answer_without_the_way_in_force_is_no_answer() {
    let mock = MockRest::start().await;
    let rest = client(&mock);
    mock.script(
        "GET",
        "/api/delegation/routing",
        200,
        json!({"backends": []}),
    );
    let error = delegation_routing(&rest).await.unwrap_err();
    assert!(matches!(error, RestError::BadBody(_)), "{error:?}");
    mock.script(
        "GET",
        "/api/delegation/routing",
        404,
        json!({"detail": "Not Found"}),
    );
    let error = delegation_routing(&rest).await.unwrap_err();
    assert!(matches!(error, RestError::NotFound { .. }), "{error:?}");
}

/// A second try could replace a list that somebody saved in between.
#[tokio::test]
async fn a_save_leaves_once_even_when_its_answer_is_lost() {
    let mock = MockRest::start().await;
    let path = "/api/delegation/backends/model_map";
    mock.script("PUT", path, 200, json!({"ok": true}));
    let rest = client(&mock);
    let entry = json!({"name": "fast", "newer": [1, null]});
    let routes = [RouteEntry(entry.as_object().cloned().unwrap())];
    save_named_routes(&rest, &routes, Some("fast"))
        .await
        .unwrap();
    save_named_routes(&rest, &[], None).await.unwrap();
    mock.drop_after_request("PUT", path).await;
    let error = save_named_routes(&rest, &routes, None).await.unwrap_err();
    assert!(error.outcome_unknown(), "{error:?}");
    let bodies: Vec<serde_json::Value> = mock
        .requests()
        .await
        .iter()
        .filter(|request| request.path == path)
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect();
    assert_eq!(
        bodies,
        [
            json!({"options": [entry], "default": "fast"}),
            json!({"options": [], "default": null}),
            json!({"options": [entry], "default": null}),
        ]
    );
}

#[tokio::test]
async fn a_refused_way_brings_the_words_of_hermes() {
    let mock = MockRest::start().await;
    mock.script(
        "PUT",
        "/api/delegation/backend",
        400,
        json!({"detail": "It can't run here."}),
    );
    let error = select_delegation_way(&client(&mock), "model_map")
        .await
        .unwrap_err();
    assert!(
        matches!(&error, RestError::Refused { status: 400, detail: Some(detail) } if detail == "It can't run here."),
        "{error:?}"
    );
}
