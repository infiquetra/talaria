use crate::mock_rest;

use hermes_client::{
    mcp_api::{set_server_enabled, set_server_tools},
    rest::{RestClient, RestError, RestOptions},
};
use mock_rest::{CountingMinter, MockRest};
use serde_json::json;
use std::sync::Arc;

#[tokio::test]
async fn enabled_toggle_request_shape() {
    let path = "/api/mcp/servers/a%20b%2Fc/enabled";
    let mock = MockRest::start().await.with_route("PUT", path, |_| {
        (200, json!({"ok":true,"name":"a b/c","enabled":false}))
    });
    let rest = RestClient::new(
        &mock.origin(),
        Arc::new(CountingMinter::default()),
        RestOptions::default(),
    )
    .unwrap();
    let reply = set_server_enabled(&rest, "a b/c", false).await.unwrap();
    assert!(reply.ok);
    assert_eq!(reply.name, "a b/c");
    assert!(!reply.enabled);
    let requests = mock.requests().await;
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "PUT");
    assert_eq!(requests[0].path, path);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&requests[0].body).unwrap(),
        json!({"enabled":false})
    );
    assert!(
        !requests[0]
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("origin"))
    );
    assert!(
        requests[0]
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("x-hermes-gateway-ticket"))
    );
}

#[tokio::test]
async fn enabled_toggle_failures_classified() {
    let path = "/api/mcp/servers/example/enabled";
    let mock = MockRest::start().await;
    let rest = RestClient::new(
        &mock.origin(),
        Arc::new(CountingMinter::default()),
        RestOptions::default(),
    )
    .unwrap();
    for status in [400, 409] {
        mock.fail_status("PUT", path, status, Some("refused")).await;
        assert!(
            matches!(set_server_enabled(&rest, "example", true).await, Err(RestError::Refused { status: actual, .. }) if actual == status)
        );
    }
    mock.fail_status("PUT", path, 404, None).await;
    assert!(matches!(
        set_server_enabled(&rest, "example", true).await,
        Err(RestError::NotFound { .. })
    ));
    mock.fail_status("PUT", path, 500, None).await;
    assert!(matches!(
        set_server_enabled(&rest, "example", true).await,
        Err(RestError::Server { status: 500 })
    ));
}

#[tokio::test]
async fn tools_filter_request_shape() {
    let path = "/api/mcp/servers/a%20b%2Fc/tools";
    let mock = MockRest::start().await.with_route("PUT", path, |_| {
        (200, json!({"ok":true,"name":"a b/c","tools":null}))
    });
    let rest = client(&mock);
    let names = ["delete_*".to_owned(), "add_book".to_owned()];
    for (include, exclude, body) in [
        (None, Some(&names[..]), json!({"exclude":names})),
        (Some(&names[..]), None, json!({"include":names})),
        (Some(&[][..]), None, json!({"include":[]})),
        (None, None, json!({})),
    ] {
        set_server_tools(&rest, "a b/c", include, exclude)
            .await
            .unwrap();
        let requests = mock.requests().await;
        let sent = requests.last().unwrap();
        assert_eq!((sent.method.as_str(), sent.path.as_str()), ("PUT", path));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&sent.body).unwrap(),
            body
        );
    }
    assert_eq!(mock.requests().await.len(), 4);
}

#[tokio::test]
async fn tools_filter_refusals_keep_the_whole_sentence() {
    let path = "/api/mcp/servers/example/tools";
    let mock = MockRest::start().await;
    let rest = client(&mock);
    let sentence = format!("Cannot save: {}", "managed ".repeat(40));
    for status in [400, 404, 405, 409] {
        mock.fail_status("PUT", path, status, Some(&sentence)).await;
        assert!(
            matches!(set_server_tools(&rest, "example", None, None).await, Err(RestError::Refused { status: actual, detail: Some(detail) }) if actual == status && detail == sentence)
        );
        mock.fail_status("PUT", path, status, None).await;
        assert!(
            matches!(set_server_tools(&rest, "example", None, None).await, Err(RestError::Refused { status: actual, detail: None }) if actual == status)
        );
    }
    mock.fail_status("PUT", path, 502, None).await;
    assert!(matches!(
        set_server_tools(&rest, "example", None, None).await,
        Err(RestError::Server { status: 502 })
    ));
    let odd = MockRest::start()
        .await
        .with_route("PUT", path, |_| (200, json!({"name":"example"})));
    assert!(matches!(
        set_server_tools(&client(&odd), "example", None, None).await,
        Err(RestError::BadBody(_))
    ));
}

fn client(mock: &MockRest) -> RestClient {
    RestClient::new(
        &mock.origin(),
        Arc::new(CountingMinter::default()),
        RestOptions::default(),
    )
    .unwrap()
}
