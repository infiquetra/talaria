use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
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

/// One generated request: the label it travels under and the values that must not be recorded.
struct Case {
    label: String,
    forbidden: [String; 3],
}

/// The finished recording: every event row as written, the same rows as typed events, and every
/// blob by its name. The typed events drop fields the reader does not know, so redaction is
/// checked on the rows as written and the pairs on the typed events.
struct Bundle {
    rows: Vec<String>,
    events: Vec<EventRecord>,
    blobs: BTreeMap<String, String>,
}

impl Bundle {
    fn read(folder: &Path) -> Self {
        let text = fs::read_to_string(folder.join("events.jsonl")).expect("events");
        let rows: Vec<String> = text.lines().map(str::to_owned).collect();
        let events = rows
            .iter()
            .map(|row| serde_json::from_str(row).expect("event"))
            .collect();
        let blobs = fs::read_dir(folder.join("blobs"))
            .expect("blob directory")
            .map(|entry| {
                let path = entry.expect("entry").path();
                let name = path
                    .file_name()
                    .expect("blob name")
                    .to_string_lossy()
                    .into_owned();
                (name, fs::read_to_string(&path).expect("blob"))
            })
            .collect();
        Self {
            rows,
            events,
            blobs,
        }
    }
}

/// Why the recording does not hold a case's request and reply, for each case where it does not.
fn missing_pairs(bundle: &Bundle, cases: &[Case]) -> Vec<String> {
    let mut missing = Vec::new();
    for case in cases {
        let requests: Vec<&EventRecord> = bundle
            .events
            .iter()
            .filter(|event| {
                event.event_name == "wire.ws.outbound"
                    && event.attrs["method"] == "secret.respond"
                    && event.attrs["frame_type"] == "request"
                    && event.blob_refs.iter().any(|name| {
                        bundle
                            .blobs
                            .get(name)
                            .and_then(|blob| serde_json::from_str::<Value>(blob).ok())
                            .is_some_and(|frame| frame["params"]["case"] == case.label.as_str())
                    })
            })
            .collect();
        let [request] = requests.as_slice() else {
            missing.push(format!(
                "{}: {} recorded requests, expected 1",
                case.label,
                requests.len()
            ));
            continue;
        };
        let body = request
            .blob_refs
            .iter()
            .filter_map(|name| bundle.blobs.get(name))
            .fold(String::new(), |all, blob| all + blob);
        for visible in ["plain wire text", "wss://example.invalid/%5Bredacted%5D"] {
            if !body.contains(visible) {
                missing.push(format!("{}: request without {visible:?}", case.label));
            }
        }
        let replies = bundle
            .events
            .iter()
            .filter(|event| {
                event.event_name == "wire.ws.inbound"
                    && event.request_id.is_some()
                    && event.request_id == request.request_id
                    && event.attrs["conn_id"] == request.attrs["conn_id"]
                    && event.attrs["method"] == "secret.respond"
                    && event.attrs["frame_type"] == "reply"
                    && event.attrs["frame"]["result"] == "[redacted]"
            })
            .count();
        if replies != 1 {
            missing.push(format!(
                "{}: {replies} recorded replies, expected 1",
                case.label
            ));
        }
    }
    missing
}

/// Every place a forbidden value appears: an event row as written, by its line number, or a
/// blob, by its name.
fn leaked_values(bundle: &Bundle, forbidden: &[&str]) -> Vec<String> {
    let mut leaks = Vec::new();
    for (index, row) in bundle.rows.iter().enumerate() {
        for value in forbidden {
            if row.contains(value) {
                leaks.push(format!("event row {} holds {value}", index + 1));
            }
        }
    }
    for (name, blob) in &bundle.blobs {
        for value in forbidden {
            if blob.contains(value) {
                leaks.push(format!("blob {name} holds {value}"));
            }
        }
    }
    leaks
}

/// Copies a finished recording into `to`, passing its first event row through `edit`.
fn copy_recording(from: &Path, to: &Path, edit: impl FnOnce(&str) -> String) {
    let text = fs::read_to_string(from.join("events.jsonl")).expect("events");
    let mut rows: Vec<String> = text.lines().map(str::to_owned).collect();
    rows[0] = edit(&rows[0]);
    fs::write(to.join("events.jsonl"), rows.join("\n") + "\n").expect("copied events");
    fs::create_dir(to.join("blobs")).expect("copied blob directory");
    for entry in fs::read_dir(from.join("blobs")).expect("blob directory") {
        let path = entry.expect("entry").path();
        fs::copy(
            &path,
            to.join("blobs").join(path.file_name().expect("blob name")),
        )
        .expect("copied blob");
    }
}

#[test]
fn secrets_tickets_and_url_bearer_paths_never_reach_flight_sink() {
    const CASES: usize = 32;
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
        cases: CASES as u32,
        failure_persistence: None,
        ..Config::default()
    });
    // The recording is checked once, after the writer has finished. Nothing in the loop waits
    // for the disk, so a slow disk cannot fail a case before its output is read.
    let cases = RefCell::new(Vec::new());
    runner
        .run(&strategy, |(secret, ticket, bearer)| {
            let label = format!("case-{:02}", cases.borrow().len());
            let params = json!({
                "case": label,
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
            cases.borrow_mut().push(Case {
                label,
                forbidden: [secret, ticket, bearer],
            });
            Ok(())
        })
        .expect("wire capture redaction");
    let cases = cases.into_inner();
    assert_eq!(cases.len(), CASES);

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
    // The one completion of the writer. Its error carries the cause: storage, format, or a
    // writer thread that stopped.
    let writer = Arc::try_unwrap(writer).ok().expect("sole writer");
    if let Err(error) = writer.finish(0) {
        panic!("the flight writer did not finish: {error} ({error:?})");
    }

    let bundle = Bundle::read(&folder);
    assert_eq!(
        missing_pairs(&bundle, &cases),
        Vec::<String>::new(),
        "every generated request and its reply are recorded"
    );
    let generated: Vec<&str> = cases
        .iter()
        .flat_map(|case| case.forbidden.iter().map(String::as_str))
        .collect();
    assert_eq!(generated.len(), CASES * 3);
    assert_eq!(
        leaked_values(&bundle, &generated),
        Vec::<String>::new(),
        "no generated secret, ticket or bearer path is recorded"
    );
    assert_eq!(
        leaked_values(
            &bundle,
            &[
                "unlabelled-config-value",
                "unlabelled-query-value",
                "private-prompt-sentinel",
                "unlabelled-cookie",
                "opaque-error-detail",
            ]
        ),
        Vec::<String>::new()
    );

    // The two checks above can each fail, and each for its own reason.
    let first = &cases[0];
    let mut without_reply = Bundle::read(&folder);
    let dropped = without_reply
        .events
        .iter()
        .position(|event| {
            event.event_name == "wire.ws.inbound" && event.attrs["method"] == "secret.respond"
        })
        .expect("a recorded reply");
    without_reply.events.remove(dropped);
    assert_eq!(
        missing_pairs(&without_reply, &cases),
        [format!("{}: 0 recorded replies, expected 1", first.label)]
    );
    assert_eq!(
        leaked_values(&without_reply, &generated),
        Vec::<String>::new()
    );

    let mut without_request = Bundle::read(&folder);
    without_request.events.retain(|event| {
        !(event.event_name == "wire.ws.outbound" && event.request_id.as_deref() == Some("1"))
    });
    assert_eq!(
        missing_pairs(&without_request, &cases),
        [format!("{}: 0 recorded requests, expected 1", first.label)]
    );

    let mut leaking_blob = Bundle::read(&folder);
    let (name, blob) = leaking_blob.blobs.iter_mut().next().expect("a blob");
    let mut frame: Value = serde_json::from_str(blob).expect("blob frame");
    frame["params"]["leak"] = json!(first.forbidden[1]);
    *blob = frame.to_string();
    let name = name.clone();
    assert_eq!(
        leaked_values(&leaking_blob, &generated),
        [format!("blob {name} holds {}", first.forbidden[1])]
    );
    assert_eq!(missing_pairs(&leaking_blob, &cases), Vec::<String>::new());

    let mut leaking_event = Bundle::read(&folder);
    let mut row: Value = serde_json::from_str(&leaking_event.rows[0]).expect("event row");
    row["attrs"]["note"] = json!(first.forbidden[0]);
    leaking_event.rows[0] = row.to_string();
    assert_eq!(
        leaked_values(&leaking_event, &generated),
        [format!("event row 1 holds {}", first.forbidden[0])]
    );
    assert_eq!(missing_pairs(&leaking_event, &cases), Vec::<String>::new());

    // A value in a top-level field that the typed reader does not know is still in the file,
    // so the scan reads the rows as written rather than the typed events.
    let altered = tempfile::tempdir().expect("altered recording");
    copy_recording(&folder, altered.path(), |row| {
        let mut row: Value = serde_json::from_str(row).expect("event row");
        row["unlisted_field"] = json!(first.forbidden[2]);
        row.to_string()
    });
    let extra_field = Bundle::read(altered.path());
    assert_eq!(
        leaked_values(&extra_field, &generated),
        [format!("event row 1 holds {}", first.forbidden[2])]
    );
    assert_eq!(missing_pairs(&extra_field, &cases), Vec::<String>::new());

    let events = bundle.events;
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
