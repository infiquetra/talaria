use crate::mock_rest;

use hermes_client::recent_api::recent_sessions;
use hermes_client::remote::{self, RemoteConfig, RemoteError, RemoteName, TokenStore};
use hermes_client::rest::{RestClient, RestError, RestOptions};
use mock_rest::{CountingMinter, MockRest};
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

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
async fn one_question_brings_live_and_stored_ones() {
    let (mock, rest) = setup().await;
    mock.set_route("GET", "/api/sessions", |_| {
        (200, json!({"sessions": [], "total": 0}))
    });
    let (answer, date) = recent_sessions(&rest, "work").await.unwrap();
    assert_eq!(answer["total"], 0);
    assert_eq!(date, None, "this gateway sends no date");
    let requests = mock.requests().await;
    assert_eq!(requests.len(), 1);
    let path = &requests[0].path;
    assert!(path.starts_with("/api/sessions?order=recent&limit=100&exclude_sources=cron,"));
    assert!(path.ends_with(",unknown&profile=work"), "{path}");
}

#[tokio::test]
async fn a_gateway_without_the_list_is_an_error() {
    let (_mock, rest) = setup().await;
    let error = recent_sessions(&rest, "work").await.unwrap_err();
    assert!(matches!(error, RestError::NotFound { .. }), "{error:?}");
}

/// A signed-in remote gateway that gives one answer. What it was asked comes back.
async fn ask_remote(
    status: &str,
) -> (
    Result<(serde_json::Value, Option<f64>), RemoteError>,
    String,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let body = r#"{"sessions": [], "total": 0}"#;
    let reply = format!(
        "HTTP/1.1 {status}\r\nDate: Tue, 29 Dec 2026 10:00:00 GMT\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let gateway = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut asked = Vec::new();
        while !asked.windows(4).any(|end| end == b"\r\n\r\n") {
            assert_ne!(stream.read_buf(&mut asked).await.unwrap(), 0);
        }
        stream.write_all(reply.as_bytes()).await.unwrap();
        String::from_utf8(asked).unwrap()
    });
    let home = tempfile::tempdir().unwrap();
    let store = TokenStore::new(home.path(), RemoteName::for_test("work"));
    let path = store.path();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let saved = json!({"version": 1, "access_token": "fixture", "refresh_token": "fixture",
        "expires_at": 9_999_999_999_i64, "provider": "basic", "user_id": "fixture", "saved_at": 1});
    std::fs::write(&path, saved.to_string()).unwrap();
    std::fs::set_permissions(&path, PermissionsExt::from_mode(0o600)).unwrap();
    let config = RemoteConfig {
        name: RemoteName::for_test("work"),
        base_url: base.parse().unwrap(),
        provider: Some("basic".into()),
    };
    let answer = remote::recent_sessions(&config, &store, "work").await;
    (answer, gateway.await.unwrap())
}

#[tokio::test]
async fn a_remote_gateway_is_asked_the_same_and_its_time_is_read() {
    let (answer, asked) = ask_remote("200 OK").await;
    let (answer, date) = answer.unwrap();
    assert_eq!(answer["total"], 0);
    assert_eq!(date, Some(1_798_538_400.0));
    assert!(
        asked.starts_with("GET /api/sessions?order=recent&limit=100&exclude_sources=cron,"),
        "{asked}"
    );
    assert!(asked.lines().next().unwrap().contains("&profile=work "));

    let (answer, _) = ask_remote("404 Not Found").await;
    assert!(matches!(answer, Err(RemoteError::Http(404))), "{answer:?}");
}
