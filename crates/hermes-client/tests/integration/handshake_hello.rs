//! Authenticated handshake negotiation over the mock gateway's real WebSocket.
use crate::support::{
    AttachMock, ControlReply, Echo, Home, INSTANCE_ID, WsPlan, WsStep, ensure_fixture,
    frame_capabilities, frame_describe, frame_ready, ready_identify, serve,
};
use hermes_client::{
    DiscoverOptions, EnsurePolicy, Handshake, HandshakeError, Purpose, Scope, connect,
    discover_with, handshake, mint_ticket,
};
use serde_json::{Value, json};
use std::time::Duration;

const CAPS_FRAME: &str = r#"{"jsonrpc":"2.0","id":1,"method":"client.capabilities","params":{"desktop_local":false,"server_requests":true}}"#;
const DESCRIBE_FRAME: &str = r#"{"jsonrpc":"2.0","id":2,"method":"runtime.describe","params":{}}"#;
const LEG_DELAY: Duration = Duration::from_millis(15);

fn parse(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap()
}

fn hello() -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"client.hello","params":{
        "capabilities":{"desktop_local":false,"server_requests":true}
    }})
}

fn accepted() -> Value {
    json!({"jsonrpc":"2.0","id":1,"result":{"capabilities_result":parse(&frame_capabilities())["result"]}})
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
    for reply in replies {
        steps.extend([
            WsStep::Take,
            WsStep::Wait(LEG_DELAY),
            WsStep::Send(reply.to_string()),
        ]);
    }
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
    let (result, mock) = exchange(&home, Some(true), &[accepted(), describe(&home)]).await;
    assert_eq!(trace(&mock), [hello(), parse(DESCRIBE_FRAME)]);
    let done = result.unwrap();
    assert_eq!(done.describe.instance_id, INSTANCE_ID);
    let negotiated = done.server_requests.unwrap();
    assert_eq!(negotiated.server_requests, ["approval.request"]);
    assert!(negotiated.declines_not_shown);
    assert!(done.timings.capabilities >= LEG_DELAY);
    assert!(done.timings.describe >= LEG_DELAY);
}

#[tokio::test]
async fn absent_or_false_advertisement_preserves_both_legacy_frames_byte_for_byte() {
    for advertised in [None, Some(false)] {
        let home = Home::new();
        let (result, mock) = exchange(
            &home,
            advertised,
            &[parse(&frame_capabilities()), describe(&home)],
        )
        .await;
        assert_eq!(mock.frames(), [CAPS_FRAME, DESCRIBE_FRAME]);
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
    let mut identity_reply = describe(&home);
    identity_reply["id"] = json!(3);
    let (result, mock) = exchange(
        &home,
        Some(true),
        &[refused(-32601), caps_reply, identity_reply],
    )
    .await;
    let mut caps_request = parse(CAPS_FRAME);
    caps_request["id"] = json!(2);
    let mut describe_request = parse(DESCRIBE_FRAME);
    describe_request["id"] = json!(3);
    assert_eq!(trace(&mock), [hello(), caps_request, describe_request]);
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
    let mut identity_reply = describe(&home);
    identity_reply["id"] = json!(3);
    let (result, mock) = exchange(
        &home,
        Some(true),
        &[refused(-32602), caps_reply, identity_reply],
    )
    .await;
    assert_eq!(trace(&mock), [hello()]);
    assert!(result.is_err());
}

#[tokio::test]
async fn successful_hello_cannot_override_either_discovered_identity() {
    for field in ["instance_id", "profile_id"] {
        let home = Home::new();
        let mut identity = describe(&home);
        identity["result"][field] = json!("different");
        let (result, mock) = exchange(&home, Some(true), &[accepted(), identity]).await;
        assert_eq!(trace(&mock), [hello(), parse(DESCRIBE_FRAME)], "{field}");
        assert!(
            matches!(result, Err(HandshakeError::IdentityChanged)),
            "{field}: {result:?}"
        );
    }
}
