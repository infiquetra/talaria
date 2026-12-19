//! Authenticated handshake negotiation over the mock gateway's real WebSocket.
use crate::support::{
    AttachMock, ControlReply, Echo, Home, INSTANCE_ID, WsPlan, WsStep, ensure_fixture,
    frame_capabilities, frame_describe, frame_identity, frame_ready, ready_identify, serve,
};
use hermes_client::{
    DiscoverOptions, EnsurePolicy, Handshake, HandshakeError, Purpose, Scope, connect,
    discover_with, handshake, mint_ticket,
};
use serde_json::{Value, json};
use std::time::Duration;

const CAPS_FRAME: &str = r#"{"jsonrpc":"2.0","id":1,"method":"client.capabilities","params":{"desktop_local":false,"server_requests":true}}"#;
const HELLO_FRAME: &str = r#"{"jsonrpc":"2.0","id":1,"method":"client.hello","params":{"capabilities":{"desktop_local":false,"server_requests":true}}}"#;
const DESCRIBE_FRAME: &str = r#"{"jsonrpc":"2.0","id":3,"method":"runtime.describe","params":{}}"#;
const LEG_DELAY: Duration = Duration::from_millis(15);

fn parse(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap()
}

fn hello() -> Value {
    parse(HELLO_FRAME)
}

fn accepted() -> Value {
    json!({"jsonrpc":"2.0","id":1,"result":{"capabilities_result":parse(&frame_capabilities())["result"]}})
}

fn identity(id: u64) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"client.capabilities","params":{
        "desktop_local":false,"server_requests":true,
        "client":{"name":"talaria","version":env!("CARGO_PKG_VERSION"),"kind":"tui"}
    }})
}

fn refused(code: i64) -> Value {
    json!({"jsonrpc":"2.0","id":1,"error":{"code":code,"message":"hello refused"}})
}

async fn exchange(
    home: &Home,
    advertised: Option<bool>,
    replies: &[Value],
) -> (Result<Handshake, HandshakeError>, AttachMock) {
    ensure_fixture(home.path());
    let canonical = home.canonical();
    let profile_id = format!("{canonical}/profiles/fixture");
    let mut ready = parse(&frame_ready());
    if let Some(advertised) = advertised {
        ready["params"]["payload"]["resumed_handshake"] = json!(advertised);
    }
    let mut steps = vec![WsStep::Send(ready.to_string())];
    let [negotiation @ .., identity, describe] = replies else {
        panic!("expected replies for identity and describe");
    };
    for reply in negotiation {
        steps.extend([
            WsStep::Take,
            WsStep::Wait(LEG_DELAY),
            WsStep::Send(reply.to_string()),
        ]);
    }
    // Wait also reads inbound frames. Take both pipelined requests first so
    // the simulated network delay cannot consume the next expected request.
    steps.extend([
        WsStep::Take,
        WsStep::Take,
        WsStep::Wait(LEG_DELAY),
        WsStep::Send(identity.to_string()),
        WsStep::Send(describe.to_string()),
    ]);
    let mock = serve(
        &home.path().join("gateway.sock"),
        |origin| {
            vec![
                ControlReply::Line(
                    json!({"ok":true,"protocol":1,"id":1,
                "result":ready_identify(&canonical, origin)})
                    .to_string(),
                ),
                ControlReply::Issue {
                    profile_id,
                    instance_id: INSTANCE_ID.into(),
                    expired: false,
                },
            ]
        },
        WsPlan::Talk {
            echo: Echo::Version1,
            steps,
            guard: true,
        },
    )
    .await;
    let endpoint = discover_with(
        home.path(),
        &DiscoverOptions {
            ensure: EnsurePolicy::Never,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let profile = endpoint.resolve_profile("fixture").unwrap();
    let ticket = mint_ticket(
        home.path(),
        &endpoint,
        &profile,
        Purpose::Interactive,
        Scope::profile(),
    )
    .await
    .unwrap();
    let mut connection = connect(&endpoint, ticket).await.unwrap();
    (handshake(&mut connection).await, mock)
}

fn describe(home: &Home) -> Value {
    parse(&frame_describe(&format!(
        "{}/profiles/fixture",
        home.canonical()
    )))
}

fn trace(mock: &AttachMock) -> Vec<Value> {
    mock.frames().iter().map(|frame| parse(frame)).collect()
}

#[tokio::test]
async fn advertised_hello_negotiates_requests_then_verifies_identity() {
    let home = Home::new();
    let (result, mock) = exchange(
        &home,
        Some(true),
        &[accepted(), parse(&frame_identity()), describe(&home)],
    )
    .await;
    assert_eq!(trace(&mock), [hello(), identity(2), parse(DESCRIBE_FRAME)]);
    assert_eq!(mock.frames()[0], HELLO_FRAME);
    let done = result.unwrap();
    assert_eq!(done.describe.instance_id, INSTANCE_ID);
    let negotiated = done.server_requests.unwrap();
    assert_eq!(negotiated.server_requests, ["approval.request"]);
    assert!(negotiated.declines_not_shown);
    assert!(done.timings.capabilities >= LEG_DELAY);
    assert!(done.timings.describe >= LEG_DELAY);
}

#[tokio::test]
async fn absent_or_false_advertisement_keeps_legacy_negotiation_before_identity() {
    for advertised in [None, Some(false)] {
        let home = Home::new();
        let (result, mock) = exchange(
            &home,
            advertised,
            &[
                parse(&frame_capabilities()),
                parse(&frame_identity()),
                describe(&home),
            ],
        )
        .await;
        assert_eq!(
            trace(&mock),
            [parse(CAPS_FRAME), identity(2), parse(DESCRIBE_FRAME)]
        );
        assert_eq!(mock.frames()[0], CAPS_FRAME);
        assert_eq!(
            result.unwrap().server_requests.unwrap().server_requests,
            ["approval.request"]
        );
    }
}

#[tokio::test]
async fn method_not_found_retries_with_legacy_capabilities_once() {
    let home = Home::new();
    let mut caps_reply = parse(&frame_capabilities());
    caps_reply["id"] = json!(2);
    let mut identity_reply = parse(&frame_identity());
    identity_reply["id"] = json!(3);
    let mut describe_reply = describe(&home);
    describe_reply["id"] = json!(4);
    let (result, mock) = exchange(
        &home,
        Some(true),
        &[refused(-32601), caps_reply, identity_reply, describe_reply],
    )
    .await;
    let mut caps_request = parse(CAPS_FRAME);
    caps_request["id"] = json!(2);
    let mut describe_request = parse(DESCRIBE_FRAME);
    describe_request["id"] = json!(4);
    assert_eq!(
        trace(&mock),
        [hello(), caps_request, identity(3), describe_request]
    );
    assert_eq!(
        result.unwrap().server_requests.unwrap().server_requests,
        ["approval.request"]
    );
}

#[tokio::test]
async fn other_hello_errors_stop_without_fallback_or_describe() {
    let home = Home::new();
    // Keep the peer responsive so a fallback request would be observed.
    let mut caps_reply = parse(&frame_capabilities());
    caps_reply["id"] = json!(2);
    let mut identity_reply = parse(&frame_identity());
    identity_reply["id"] = json!(3);
    let mut describe_reply = describe(&home);
    describe_reply["id"] = json!(4);
    let (result, mock) = exchange(
        &home,
        Some(true),
        &[refused(-32602), caps_reply, identity_reply, describe_reply],
    )
    .await;
    assert_eq!(trace(&mock), [hello()]);
    assert!(result.is_err());
}

#[tokio::test]
async fn successful_hello_cannot_override_either_discovered_identity() {
    for field in ["instance_id", "profile_id"] {
        let home = Home::new();
        let mut description = describe(&home);
        description["result"][field] = json!("different");
        let (result, mock) = exchange(
            &home,
            Some(true),
            &[accepted(), parse(&frame_identity()), description],
        )
        .await;
        assert_eq!(
            trace(&mock),
            [hello(), identity(2), parse(DESCRIBE_FRAME)],
            "{field}"
        );
        assert!(
            matches!(result, Err(HandshakeError::IdentityChanged)),
            "{field}: {result:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reconnect_does_not_auto_resume_a_reclaimed_session() {
    use crate::replay_mock::{MockDial, MockGateway, serial};
    use hermes_client::Inbound;
    use hermes_client::liveness::{Link, LinkConfig, LinkEvent, LinkState};
    use hermes_client::replay::Cursor;
    use hermes_contract::methods::canonical::session_resume;
    use hermes_contract::schemas::CanonicalResumeParams;

    let _guard = serial().await;
    let gw = MockGateway::start().await;
    let sid = gw.add_session();
    let (link, mut rx) = Link::start(MockDial::new(&gw), LinkConfig::scaled_for_tests())
        .await
        .expect("link starts");

    // Wait for initial connection.
    while let Some(event) = rx.recv().await {
        if matches!(
            event,
            LinkEvent::State(LinkState::Connected { generation: 1 })
        ) {
            break;
        }
    }

    // Attach and track the session once initially (subscribes on the mock gateway).
    let params: CanonicalResumeParams =
        serde_json::from_value(json!({ "session_id": sid })).expect("resume params");
    let snapshot = link
        .client()
        .call::<session_resume::Marker>(params)
        .await
        .expect("initial resume attaches session");
    link.track(
        &sid,
        Cursor {
            replay_epoch: snapshot.replay_epoch,
            last_sequence: snapshot.last_sequence as u64,
        },
    );
    let resumes_before = gw
        .requests()
        .into_iter()
        .filter(|req| req.method == "session.resume")
        .count();
    assert_eq!(resumes_before, 1);
    // Give the link loop a moment to process Track before pushing session.reclaimed.
    tokio::time::sleep(Duration::from_millis(20)).await;

    gw.publish(
        &sid,
        "session.reclaimed",
        json!({
            "session_id": sid,
            "stored_session_id": "stored-1",
            "reason": "idle"
        }),
    );

    // Wait until the client observes the session.reclaimed notification.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let event = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .expect("timed out waiting for session.reclaimed")
            .expect("link stream open");
        if matches!(
            event,
            LinkEvent::Inbound {
                item: Inbound::Event(ref ev),
                ..
            } if ev.raw["type"] == "session.reclaimed"
        ) {
            break;
        }
    }

    // Drop the socket and wait for generation 2 reconnect.
    gw.kill();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let event = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .expect("timed out waiting for reconnect")
            .expect("link stream open");
        if matches!(
            event,
            LinkEvent::State(LinkState::Connected { generation: 2 })
        ) {
            break;
        }
    }
    tokio::time::sleep(Duration::from_millis(50)).await;

    let resumes_after = gw
        .requests()
        .into_iter()
        .filter(|req| req.method == "session.resume")
        .count();
    assert_eq!(
        resumes_after, resumes_before,
        "reconnect must never call session.resume for a reclaimed session"
    );
    link.close().await;
}

/// Real Hermes v1.0.0 reclaim broadcasts use `_broadcast_global_event("session.reclaimed", ...)`
/// which writes an empty envelope `session_id: ""` and puts the affected session id inside
/// `payload.session_id`. The link must untrack the payload session id immediately before
/// publishing the notification so a concurrent drop/reconnect never fires `session.resume`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reconnect_does_not_auto_resume_after_hermes_v1_empty_envelope_reclaim_broadcast() {
    use futures_util::{SinkExt, StreamExt};
    use hermes_client::liveness::{
        Dial, DialFailure, Dialed, Link, LinkConfig, LinkEvent, LinkState,
    };
    use hermes_client::replay::Cursor;
    use hermes_client::{
        ConnectOptions, Endpoint, HandshakeOptions, Ticket, connect_with, handshake_with,
    };
    use hermes_contract::methods::canonical::session_resume;
    use hermes_contract::schemas::CanonicalResumeParams;
    use std::future::Future;
    use std::sync::{Arc, Mutex};
    use tokio::net::TcpListener;
    use tokio::sync::Notify;
    use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
    use tokio_tungstenite::tungstenite::{Message, Utf8Bytes};

    const SID: &str = "live-reclaimed-v1";
    const STORED: &str = "stored-reclaimed-v1";
    const INST: &str = "inst-reclaim-v1";
    const PROF: &str = "prof-reclaim-v1";

    struct BroadcastState {
        resumes: Vec<(u64, Value)>,
        reclaim_now: Arc<Notify>,
    }

    let state = Arc::new(BroadcastState {
        resumes: Vec::new(),
        reclaim_now: Arc::new(Notify::new()),
    });
    let resumes = Arc::new(Mutex::new(Vec::<(u64, Value)>::new()));
    let reclaim_now = Arc::clone(&state.reclaim_now);

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let server_resumes = Arc::clone(&resumes);
    let server_reclaim = Arc::clone(&reclaim_now);

    tokio::spawn(async move {
        let mut conn_no = 0u64;
        while let Ok((stream, _)) = listener.accept().await {
            conn_no += 1;
            let conn = conn_no;
            let resumes = Arc::clone(&server_resumes);
            let reclaim_now = Arc::clone(&server_reclaim);
            tokio::spawn(async move {
                #[allow(clippy::result_large_err)]
                let callback =
                    |req: &Request, mut resp: Response| -> Result<Response, ErrorResponse> {
                        let proto = req
                            .headers()
                            .get("Sec-WebSocket-Protocol")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if let Some(version) = proto.split(',').map(str::trim).next()
                            && !version.is_empty()
                        {
                            resp.headers_mut()
                                .insert("Sec-WebSocket-Protocol", version.parse().unwrap());
                        }
                        Ok(resp)
                    };
                let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(stream, callback).await else {
                    return;
                };

                let ready = json!({
                    "jsonrpc": "2.0",
                    "method": "event",
                    "params": {
                        "type": "gateway.ready",
                        "payload": {
                            "skin": {"name": "mock"},
                            "change_events": true,
                            "replay_epoch": "proc-v1",
                            "session_authority": true,
                            "heartbeat": true
                        }
                    }
                })
                .to_string();
                let _ = ws.send(Message::Text(Utf8Bytes::from(ready))).await;

                loop {
                    tokio::select! {
                        _ = reclaim_now.notified(), if conn == 1 => {
                            // Exact Hermes v1.0.0 `_broadcast_global_event("session.reclaimed", ...)`
                            // frame: empty envelope `session_id`, no `seq` or `replay_epoch`,
                            // affected live session id inside `payload.session_id`.
                            let broadcast = json!({
                                "jsonrpc": "2.0",
                                "method": "event",
                                "params": {
                                    "type": "session.reclaimed",
                                    "session_id": "",
                                    "payload": {
                                        "session_id": SID,
                                        "stored_session_id": STORED,
                                        "reason": "idle_timeout"
                                    }
                                }
                            })
                            .to_string();
                            let _ = ws.send(Message::Text(Utf8Bytes::from(broadcast))).await;
                            // Drop connection 1 right after flushing the broadcast so the
                            // reconnect races ahead of any app-side `link.untrack(...)`.
                            let _ = ws.flush().await;
                            tokio::time::sleep(Duration::from_millis(15)).await;
                            drop(ws);
                            return;
                        }
                        incoming = ws.next() => {
                            let Some(Ok(Message::Text(text))) = incoming else {
                                return;
                            };
                            let Ok(req) = serde_json::from_str::<Value>(&text) else {
                                continue;
                            };
                            let id = req.get("id").cloned().unwrap_or(Value::Null);
                            let method = req["method"].as_str().unwrap_or("");
                            let params = req.get("params").cloned().unwrap_or(Value::Null);
                            let reply = match method {
                                "gateway.ping" => json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {"ok": true}
                                }),
                                "client.capabilities" => json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "server_requests": [],
                                        "declines_not_shown": true
                                    }
                                }),
                                "runtime.describe" => json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "instance_id": INST,
                                        "profile_id": PROF,
                                        "authority_epoch": 7,
                                        "capabilities": ["event-replay-v1", "session-authority-v1"],
                                        "session_create": {"sources": ["local"], "parameters": ["text"]}
                                    }
                                }),
                                "session.resume" => {
                                    resumes.lock().expect("resumes").push((conn, params));
                                    json!({
                                        "jsonrpc": "2.0",
                                        "id": id,
                                        "result": {
                                            "session_id": SID,
                                            "stored_session_id": STORED,
                                            "messages": [],
                                            "message_count": 0,
                                            "running": false,
                                            "authority_epoch": 7,
                                            "replay_epoch": "epoch-v1",
                                            "last_sequence": 1,
                                            "subscription_id": format!("sub-{conn}"),
                                            "revision": 1,
                                            "execution_generation": 1,
                                            "pending": [],
                                            "prompts": [],
                                            "info": {"desktop_protocol": "1"}
                                        }
                                    })
                                }
                                "session.events.since" => json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "sessions": {},
                                        "open_requests": []
                                    }
                                }),
                                _ => json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {}
                                }),
                            };
                            let _ = ws.send(Message::Text(Utf8Bytes::from(reply.to_string()))).await;
                        }
                    }
                }
            });
        }
    });

    struct BroadcastDial {
        port: u16,
        home: tempfile::TempDir,
        ticket_seq: u64,
    }

    impl Dial for BroadcastDial {
        fn dial(
            &mut self,
            _generation: u64,
        ) -> impl Future<Output = Result<Dialed, DialFailure>> + Send {
            self.ticket_seq += 1;
            let seq = self.ticket_seq;
            let port = self.port;
            let home = self.home.path().to_path_buf();
            async move {
                let canonical = home.canonicalize().unwrap_or(home.clone());
                let identify = json!({
                    "runtime_protocol": 1,
                    "state": "ready",
                    "capabilities": ["session-authority-v1"],
                    "authority_epoch": 7,
                    "instance_id": INST,
                    "api_origin": format!("http://127.0.0.1:{port}"),
                    "supervisor": "none",
                    "served_profiles": [{"home": canonical, "profile_id": PROF}]
                });
                let endpoint =
                    Endpoint::from_identify(&identify, &home).map_err(|e| DialFailure::Retry {
                        reason: e.to_string(),
                        next_step: "retry".into(),
                    })?;
                let secret = format!("ticket_{seq:036}");
                let ticket = Ticket::parse(secret).map_err(|e| DialFailure::Retry {
                    reason: e.to_string(),
                    next_step: "retry".into(),
                })?;
                let mut conn = connect_with(
                    &endpoint,
                    ticket,
                    &ConnectOptions {
                        timeout: Duration::from_secs(5),
                    },
                )
                .await
                .map_err(|e| DialFailure::Retry {
                    reason: e.to_string(),
                    next_step: "retry".into(),
                })?;
                let hs = handshake_with(
                    &mut conn,
                    &HandshakeOptions {
                        ready_timeout: Duration::from_secs(5),
                        call_timeout: Duration::from_secs(5),
                    },
                )
                .await
                .map_err(|e| DialFailure::Retry {
                    reason: e.to_string(),
                    next_step: "retry".into(),
                })?;
                Ok(Dialed {
                    process_epoch: hs.ready.replay_epoch,
                    heartbeat: hs.ready.heartbeat == Some(true),
                    capabilities: hs.describe.capabilities,
                    parts: conn.into_parts(),
                })
            }
        }
    }

    let dial = BroadcastDial {
        port,
        home: tempfile::TempDir::new().expect("home"),
        ticket_seq: 0,
    };
    let (link, mut rx) = Link::start(dial, LinkConfig::scaled_for_tests())
        .await
        .expect("link starts");

    while let Some(event) = rx.recv().await {
        if matches!(
            event,
            LinkEvent::State(LinkState::Connected { generation: 1 })
        ) {
            break;
        }
    }

    let params: CanonicalResumeParams =
        serde_json::from_value(json!({ "session_id": SID })).expect("resume params");
    let snapshot = link
        .client()
        .call::<session_resume::Marker>(params)
        .await
        .expect("initial resume");
    link.track(
        SID,
        Cursor {
            replay_epoch: snapshot.replay_epoch,
            last_sequence: snapshot.last_sequence as u64,
        },
    );
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(resumes.lock().expect("resumes").len(), 1);

    // Trigger the empty-envelope global broadcast + immediate disconnect WITHOUT ever calling
    // `link.untrack(SID)` from the application.
    reclaim_now.notify_one();

    let mut saw_reclaimed = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let event = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .expect("timed out waiting for reconnect after empty-envelope reclaim")
            .expect("link stream open");
        if matches!(
            event,
            LinkEvent::Inbound {
                item: hermes_client::Inbound::Event(ref ev),
                ..
            } if ev.raw["type"] == "session.reclaimed"
                && ev.raw["session_id"].as_str() == Some("")
                && ev.raw["payload"]["session_id"].as_str() == Some(SID)
        ) {
            saw_reclaimed = true;
        }
        if matches!(
            event,
            LinkEvent::State(LinkState::Connected { generation: 2 })
        ) {
            break;
        }
    }
    assert!(
        saw_reclaimed,
        "link must deliver the empty-envelope Hermes v1.0.0 session.reclaimed broadcast"
    );
    tokio::time::sleep(Duration::from_millis(50)).await;

    let gen2_resumes: Vec<_> = resumes
        .lock()
        .expect("resumes")
        .iter()
        .filter(|(conn, _)| *conn >= 2)
        .cloned()
        .collect();
    assert!(
        gen2_resumes.is_empty(),
        "reconnect must not call session.resume after empty-envelope session.reclaimed broadcast: {gen2_resumes:?}"
    );
    let _ = state.resumes.len();
    link.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn link_fences_reclaimed_session_before_publishing() {
    use crate::replay_mock::{MockDial, MockGateway, serial};
    use futures_util::{SinkExt, StreamExt};
    use hermes_client::Inbound;
    use hermes_client::liveness::{
        Dial, DialFailure, Dialed, Link, LinkConfig, LinkEvent, LinkState,
    };
    use hermes_client::replay::Cursor;
    use hermes_client::{
        ConnectOptions, Endpoint, HandshakeOptions, Ticket, connect_with, handshake_with,
    };
    use hermes_contract::methods::canonical::session_resume;
    use hermes_contract::schemas::CanonicalResumeParams;
    use std::future::Future;
    use tokio::net::TcpListener;
    use tokio::sync::Notify;
    use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
    use tokio_tungstenite::tungstenite::{Message, Utf8Bytes};

    let _guard = serial().await;

    // Shape 1: session-scoped envelope `session_id` + `payload.session_id`.
    {
        let gw = MockGateway::start().await;
        let sid = gw.add_session();
        let (link, mut rx) = Link::start(MockDial::new(&gw), LinkConfig::scaled_for_tests())
            .await
            .expect("link starts");
        let fence = link.reclaim_fence();
        while let Some(event) = rx.recv().await {
            if matches!(
                event,
                LinkEvent::State(LinkState::Connected { generation: 1 })
            ) {
                break;
            }
        }
        let params: CanonicalResumeParams =
            serde_json::from_value(json!({ "session_id": sid })).expect("resume params");
        let snapshot = link
            .client()
            .call::<session_resume::Marker>(params)
            .await
            .expect("initial resume");
        link.track(
            &sid,
            Cursor {
                replay_epoch: snapshot.replay_epoch,
                last_sequence: snapshot.last_sequence as u64,
            },
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!fence.is_fenced(&sid));

        gw.publish(
            &sid,
            "session.reclaimed",
            json!({
                "session_id": sid,
                "stored_session_id": "stored-scoped",
                "reason": "idle"
            }),
        );

        // Wait for the fence to trip BEFORE reading from `rx` to prove link fenced pre-publish.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while !fence.is_fenced(&sid) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "link must fence scoped session.reclaimed before publishing"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let event = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .expect("timed out waiting for scoped session.reclaimed")
            .expect("link stream open");
        assert!(matches!(
            event,
            LinkEvent::Inbound {
                item: Inbound::Event(ref ev),
                ..
            } if ev.raw["type"] == "session.reclaimed"
        ));
        assert!(fence.is_fenced(&sid));
        link.close().await;
    }

    // Shape 2: Hermes v1.0.0 global broadcast with empty envelope `session_id: ""`.
    {
        const SID: &str = "live-broadcast-fence";
        const INST: &str = "inst-fence-bcast";
        const PROF: &str = "prof-fence-bcast";
        let trigger = std::sync::Arc::new(Notify::new());
        let server_trigger = std::sync::Arc::clone(&trigger);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            #[allow(clippy::result_large_err)]
            let callback = |req: &Request, mut resp: Response| -> Result<Response, ErrorResponse> {
                let proto = req
                    .headers()
                    .get("Sec-WebSocket-Protocol")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if let Some(version) = proto.split(',').map(str::trim).next()
                    && !version.is_empty()
                {
                    resp.headers_mut()
                        .insert("Sec-WebSocket-Protocol", version.parse().unwrap());
                }
                Ok(resp)
            };
            let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(stream, callback).await else {
                return;
            };
            let ready = json!({
                "jsonrpc": "2.0",
                "method": "event",
                "params": {
                    "type": "gateway.ready",
                    "payload": {
                        "skin": {"name": "mock"},
                        "change_events": true,
                        "replay_epoch": "proc-bcast",
                        "session_authority": true,
                        "heartbeat": true
                    }
                }
            })
            .to_string();
            let _ = ws.send(Message::Text(Utf8Bytes::from(ready))).await;
            loop {
                tokio::select! {
                    _ = server_trigger.notified() => {
                        let broadcast = json!({
                            "jsonrpc": "2.0",
                            "method": "event",
                            "params": {
                                "type": "session.reclaimed",
                                "session_id": "",
                                "payload": {
                                    "session_id": SID,
                                    "stored_session_id": "stored-bcast",
                                    "reason": "idle_timeout"
                                }
                            }
                        })
                        .to_string();
                        let _ = ws.send(Message::Text(Utf8Bytes::from(broadcast))).await;
                    }
                    incoming = ws.next() => {
                        let Some(Ok(Message::Text(text))) = incoming else {
                            return;
                        };
                        let Ok(req) = serde_json::from_str::<Value>(&text) else {
                            continue;
                        };
                        let id = req.get("id").cloned().unwrap_or(Value::Null);
                        let reply = match req["method"].as_str().unwrap_or("") {
                            "client.capabilities" => json!({
                                "jsonrpc": "2.0", "id": id,
                                "result": {"server_requests": [], "declines_not_shown": true}
                            }),
                            "runtime.describe" => json!({
                                "jsonrpc": "2.0", "id": id,
                                "result": {
                                    "instance_id": INST,
                                    "profile_id": PROF,
                                    "authority_epoch": 1,
                                    "capabilities": ["event-replay-v1", "session-authority-v1"],
                                    "session_create": {"sources": ["local"], "parameters": ["text"]}
                                }
                            }),
                            _ => json!({"jsonrpc": "2.0", "id": id, "result": {"ok": true}}),
                        };
                        let _ = ws.send(Message::Text(Utf8Bytes::from(reply.to_string()))).await;
                    }
                }
            }
        });

        struct SingleDial {
            port: u16,
            home: tempfile::TempDir,
        }
        impl Dial for SingleDial {
            fn dial(
                &mut self,
                _generation: u64,
            ) -> impl Future<Output = Result<Dialed, DialFailure>> + Send {
                let port = self.port;
                let home = self.home.path().to_path_buf();
                async move {
                    let canonical = home.canonicalize().unwrap_or(home.clone());
                    let identify = json!({
                        "runtime_protocol": 1,
                        "state": "ready",
                        "capabilities": ["session-authority-v1"],
                        "authority_epoch": 1,
                        "instance_id": INST,
                        "api_origin": format!("http://127.0.0.1:{port}"),
                        "supervisor": "none",
                        "served_profiles": [{"home": canonical, "profile_id": PROF}]
                    });
                    let endpoint = Endpoint::from_identify(&identify, &home).unwrap();
                    let ticket =
                        Ticket::parse("ticket_000000000000000000000000000000000001".to_owned())
                            .unwrap();
                    let mut conn = connect_with(
                        &endpoint,
                        ticket,
                        &ConnectOptions {
                            timeout: Duration::from_secs(5),
                        },
                    )
                    .await
                    .unwrap();
                    let hs = handshake_with(
                        &mut conn,
                        &HandshakeOptions {
                            ready_timeout: Duration::from_secs(5),
                            call_timeout: Duration::from_secs(5),
                        },
                    )
                    .await
                    .unwrap();
                    Ok(Dialed {
                        process_epoch: hs.ready.replay_epoch,
                        heartbeat: hs.ready.heartbeat == Some(true),
                        capabilities: hs.describe.capabilities,
                        parts: conn.into_parts(),
                    })
                }
            }
        }

        let dial = SingleDial {
            port,
            home: tempfile::TempDir::new().expect("home"),
        };
        let (link, mut rx) = Link::start(dial, LinkConfig::scaled_for_tests())
            .await
            .expect("link starts");
        let fence = link.reclaim_fence();
        while let Some(event) = rx.recv().await {
            if matches!(
                event,
                LinkEvent::State(LinkState::Connected { generation: 1 })
            ) {
                break;
            }
        }
        assert!(!fence.is_fenced(SID));
        trigger.notify_one();

        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while !fence.is_fenced(SID) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "link must fence empty-envelope session.reclaimed before publishing"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let event = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .expect("timed out waiting for broadcast session.reclaimed")
            .expect("link stream open");
        assert!(matches!(
            event,
            LinkEvent::Inbound {
                item: Inbound::Event(ref ev),
                ..
            } if ev.raw["type"] == "session.reclaimed"
                && ev.raw["session_id"].as_str() == Some("")
                && ev.raw["payload"]["session_id"].as_str() == Some(SID)
        ));
        link.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replayed_reclaim_fences() {
    use crate::replay_mock::{MockDial, MockGateway, serial};
    use hermes_client::Inbound;
    use hermes_client::liveness::{Link, LinkConfig, LinkEvent, LinkState};
    use hermes_client::replay::Cursor;
    use hermes_contract::methods::canonical::session_resume;
    use hermes_contract::schemas::CanonicalResumeParams;

    let _guard = serial().await;
    let gw = MockGateway::start().await;
    let sid = gw.add_session();
    let (link, mut rx) = Link::start(MockDial::new(&gw), LinkConfig::scaled_for_tests())
        .await
        .expect("link starts");
    let fence = link.reclaim_fence();

    while let Some(event) = rx.recv().await {
        if matches!(
            event,
            LinkEvent::State(LinkState::Connected { generation: 1 })
        ) {
            break;
        }
    }

    let params: CanonicalResumeParams =
        serde_json::from_value(json!({ "session_id": sid })).expect("resume params");
    let snapshot = link
        .client()
        .call::<session_resume::Marker>(params)
        .await
        .expect("initial resume");
    link.track(
        &sid,
        Cursor {
            replay_epoch: snapshot.replay_epoch,
            last_sequence: snapshot.last_sequence as u64,
        },
    );
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(!fence.is_fenced(&sid));

    // Drop the connection, then publish session.reclaimed while disconnected so it arrives via
    // the replay window (`Out::Deliver { replayed: true }`) on reconnect.
    gw.hang_upgrades();
    gw.kill();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let event = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .expect("timed out waiting for reconnecting")
            .expect("link stream open");
        if matches!(event, LinkEvent::State(LinkState::Reconnecting { .. })) {
            break;
        }
    }

    gw.publish(
        &sid,
        "session.reclaimed",
        json!({
            "session_id": sid,
            "stored_session_id": "stored-replayed",
            "reason": "idle"
        }),
    );
    gw.allow_upgrades();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let event = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .expect("timed out waiting for replayed session.reclaimed")
            .expect("link stream open");
        if matches!(
            event,
            LinkEvent::Inbound {
                item: Inbound::Event(ref ev),
                replayed: true,
            } if ev.raw["type"] == "session.reclaimed"
        ) {
            assert!(
                fence.is_fenced(&sid),
                "replayed session.reclaimed must fence the session before publishing"
            );
            break;
        }
    }
    link.close().await;
}

#[test]
fn resume_issued_before_second_reclaim_does_not_lift_it() {
    use hermes_client::liveness::ReclaimFence;

    let fence = ReclaimFence::default();
    assert!(!fence.is_fenced("s1"));

    // First reclaim trips the fence.
    fence.note_reclaimed("s1");
    assert!(fence.is_fenced("s1"));

    // Caller captures `mark` immediately before issuing `session.resume`.
    let mark_before_second = fence.mark();

    // Second reclaim arrives while that `session.resume` is in flight.
    fence.note_reclaimed("s1");
    assert!(fence.is_fenced("s1"));

    // The earlier resume completing MUST NOT lift the newer reclaim.
    fence.lift("s1", mark_before_second);
    assert!(
        fence.is_fenced("s1"),
        "a resume issued before the second reclaim must not lift it"
    );

    // A later resume capturing `mark` after the second reclaim DOES lift it.
    let mark_after_second = fence.mark();
    fence.lift("s1", mark_after_second);
    assert!(!fence.is_fenced("s1"));
}
