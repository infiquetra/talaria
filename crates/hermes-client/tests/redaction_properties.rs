use std::fs;
use std::sync::Arc;
use std::time::Duration;

use flight_recorder::redact::TICKET_PREFIX;
use flight_recorder::{EventRecord, FlightConfig, FlightWriter, Severity};
use futures_util::{SinkExt, StreamExt};
use hermes_client::connect::ExpectedIdentity;
use hermes_client::record::{FlightRole, install_flight};
use hermes_client::rest::{Method, RequestOpts, RestClient, RestError, RestOptions};
use hermes_client::{CallOptions, Client, Connection};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

#[test]
fn secrets_tickets_and_url_bearer_paths_never_reach_flight_sink() {
    let root = tempfile::tempdir().expect("flight root");
    let writer = Arc::new(FlightWriter::open(root.path(), FlightConfig::default()));
    let folder = writer.path().expect("flight directory").to_owned();
    install_flight(Arc::downgrade(&writer));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let (client, _inbound) = runtime.block_on(websocket());
    let strategy = (
        "secret-[a-z0-9]{12}",
        "ticket-[a-z0-9]{12}",
        "bearer-[a-z0-9]{12}",
    );
    let mut runner = TestRunner::new(Config {
        cases: 32,
        failure_persistence: None,
        ..Config::default()
    });
    runner
        .run(&strategy, |(secret, ticket, bearer)| {
            let params = json!({
                "value": secret,
                "protocol": format!("{TICKET_PREFIX}{ticket}"),
                "url": format!("wss://example.invalid/{bearer}"),
                "nested": json!({"cookie": ticket}).to_string(),
                "visible": "plain wire text",
                "padding": "x".repeat(5_000),
            });
            let reply = runtime.block_on(call(&client, "secret.respond", params.clone()));
            prop_assert_eq!(
                reply,
                params,
                "the wire still carries the original request and reply"
            );
            assert!(writer.flush_within(Duration::from_secs(2)));
            let blob_files = fs::read_dir(folder.join("blobs")).expect("blob directory");
            let mut text = fs::read_to_string(folder.join("events.jsonl")).expect("events");
            for path in blob_files {
                text.push_str(&fs::read_to_string(path.expect("entry").path()).expect("blob"));
            }
            prop_assert!(text.contains("plain wire text"));
            prop_assert!(text.contains("wss://example.invalid/%5Bredacted%5D"));
            for forbidden in [&secret, &ticket, &bearer] {
                prop_assert!(!text.contains(forbidden));
            }
            Ok(())
        })
        .expect("wire capture redaction");

    runtime.block_on(async {
        let protected = json!({"value":"unlabelled-config-value"});
        assert_eq!(
            rest("/api/config?other=unlabelled-query-value", 200, &protected)
                .await
                .expect("config reply"),
            protected
        );
        let model = json!({"model":"visible model"});
        assert_eq!(
            rest("/api/model/info", 200, &model)
                .await
                .expect("model reply"),
            model
        );
        assert!(matches!(
            rest(
                "/api/model/info",
                400,
                &json!({"detail":"opaque-error-detail"})
            )
            .await,
            Err(RestError::Refused { status: 400, .. })
        ));
        let before_private = call(&client, "runtime.describe", json!({})).await;
        assert_eq!(before_private, json!({}));

        let private = json!({"text": format!(" private-prompt-sentinel{}", "x".repeat(5_000))});
        assert_eq!(
            call(&client, "prompt.submit", private.clone()).await,
            private
        );
        assert_eq!(
            rest("/api/model/info", 200, &private)
                .await
                .expect("private echo"),
            private
        );
        client.close().await;
    });
    Arc::try_unwrap(writer)
        .ok()
        .expect("sole writer")
        .finish(0)
        .expect("finish");

    let text = fs::read_to_string(folder.join("events.jsonl")).expect("events");
    for forbidden in [
        "unlabelled-config-value",
        "unlabelled-query-value",
        "private-prompt-sentinel",
        "unlabelled-cookie",
        "opaque-error-detail",
    ] {
        assert!(!text.contains(forbidden));
    }
    let events: Vec<EventRecord> = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("event"))
        .collect();
    let ws_reply = events
        .iter()
        .find(|event| {
            event.event_name == "wire.ws.inbound" && event.attrs["method"] == "secret.respond"
        })
        .expect("correlated reply");
    assert_eq!(ws_reply.attrs["role"], "peek");
    assert_eq!(ws_reply.attrs["frame"]["result"], "[redacted]");
    let request = events
        .iter()
        .find(|event| {
            event.event_name == "wire.ws.outbound" && event.request_id == ws_reply.request_id
        })
        .expect("correlated request");
    assert_eq!(request.attrs["conn_id"], ws_reply.attrs["conn_id"]);
    assert_eq!(request.blob_refs.len(), 1);
    assert!(
        events
            .iter()
            .any(|event| event.event_name == "wire.ws.disconnect")
    );

    let response = events
        .iter()
        .find(|event| {
            event.event_name == "wire.http.response"
                && event.attrs["body"]["model"] == "visible model"
        })
        .expect("recorded model response");
    assert_eq!(response.attrs["headers"]["set-cookie"], "[redacted]");
    assert_eq!(response.attrs["status"], 200);
    assert!(events.iter().any(|event| {
        event.event_name == "wire.http.request" && event.request_id == response.request_id
    }));
    assert!(events.iter().any(|event| {
        event.event_name == "wire.http.response" && event.attrs["path"] == "/api/config"
    }));
    assert!(events.iter().any(|event| {
        event.event_name == "wire.http.response"
            && event.attrs["status"] == 400
            && event.severity == Severity::Error
            && event.attrs.get("body").is_none()
    }));
    for path in fs::read_dir(folder.join("blobs")).expect("blobs") {
        let blob = fs::read_to_string(path.expect("entry").path()).expect("blob");
        assert!(!blob.contains("private-prompt-sentinel"));
    }
    let private_response = events
        .iter()
        .find(|event| {
            event.event_name == "wire.ws.inbound" && event.attrs["method"] == "prompt.submit"
        })
        .expect("private response envelope");
    assert!(private_response.attrs.get("frame").is_none());
    assert!(private_response.blob_refs.is_empty());
}

async fn websocket() -> (Client, hermes_client::InboundStream) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("websocket listener");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("server stream");
        let mut socket = tokio_tungstenite::accept_async(stream)
            .await
            .expect("server socket");
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let request: Value = serde_json::from_str(&text).expect("request");
            let reply = json!({"jsonrpc":"2.0","id": request["id"], "result": request["params"]});
            socket
                .send(Message::Text(reply.to_string().into()))
                .await
                .expect("reply");
        }
    });
    let (socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/"))
        .await
        .expect("client socket");
    let mut connection = Connection::from_websocket(socket, ExpectedIdentity::Unknown);
    connection.set_flight_role(FlightRole::Peek);
    Client::start(connection.into_parts())
}

async fn call(client: &Client, method: &str, params: Value) -> Value {
    let options = CallOptions {
        timeout: Some(Duration::from_secs(3)),
    };
    client
        .call_raw(method, params, options)
        .await
        .expect("websocket call")
}

async fn rest(path: &str, status: u16, payload: &Value) -> Result<Value, RestError> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("HTTP listener");
    let origin = format!("http://{}", listener.local_addr().expect("address"));
    let body = payload.to_string();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("HTTP peer");
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        loop {
            line.clear();
            assert!(stream.read_line(&mut line).await.expect("header") > 0);
            if line == "\r\n" {
                break;
            }
        }
        let text = format!(
            "HTTP/1.1 {status} test\r\nContent-Type: application/json\r\nSet-Cookie: unlabelled-cookie\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream
            .get_mut()
            .write_all(text.as_bytes())
            .await
            .expect("HTTP reply");
    });
    let rest = RestClient::new(&origin, Arc::new(UnusedMinter), RestOptions::default())
        .expect("HTTP client");
    let reply = rest
        .request(
            Method::Get,
            path,
            None,
            RequestOpts {
                ticket: false,
                ..RequestOpts::default()
            },
        )
        .await;
    server.await.expect("HTTP server");
    reply
}

struct UnusedMinter;

impl hermes_client::rest::TicketMinter for UnusedMinter {
    fn mint(
        &self,
    ) -> std::pin::Pin<
        Box<
            dyn Future<Output = Result<hermes_client::Ticket, hermes_client::TicketError>>
                + Send
                + '_,
        >,
    > {
        panic!("the stub HTTP server does not use tickets")
    }
}
