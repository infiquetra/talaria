//! Test 38. The five hand-written events cite their source and keep unknown fields.

use hermes_contract::{
    ApprovalRequest, ApprovalSettled, ClarifyRequest, ClarifySettled, SessionReplayGap,
};

#[test]
fn five_events_tolerate_unknown_fields_and_cite_their_source() {
    let source = include_str!("../../src/canonical_events.rs");
    assert!(
        source.contains("apps/shared/src/gateway-events.ts"),
        "each hand-written event cites the TypeScript source"
    );

    let with_prompt = serde_json::json!({"prompt_id": "p", "not_a_field": true});
    let _approval: ApprovalRequest = serde_json::from_value(with_prompt.clone())
        .expect("ApprovalRequest keeps an unknown field");
    let _settled: ApprovalSettled = serde_json::from_value(with_prompt.clone())
        .expect("ApprovalSettled keeps an unknown field");
    let _clarify: ClarifyRequest =
        serde_json::from_value(with_prompt.clone()).expect("ClarifyRequest keeps an unknown field");
    let _clarify_settled: ClarifySettled =
        serde_json::from_value(with_prompt).expect("ClarifySettled keeps an unknown field");
    let _gap: SessionReplayGap = serde_json::from_value(serde_json::json!({"not_a_field": true}))
        .expect("SessionReplayGap keeps an unknown field and has no prompt_id");
}

#[test]
fn error_payload_decodes_legacy_and_v1_surface_fields() {
    use hermes_contract::events::{EventFrame, Notification};
    use hermes_contract::schemas::ErrorPayload;
    use serde_json::json;

    // Legacy v0.23.x error payload with only `message`.
    let legacy: ErrorPayload =
        serde_json::from_value(json!({"message": "request failed"})).expect("legacy error decodes");
    assert_eq!(legacy.message, "request failed");
    assert_eq!(legacy.code, None);
    assert_eq!(legacy.error_surface, None);

    // Hermes v1.0.0 error payload carrying `code` and `error_surface`.
    let frame = EventFrame::from_params(&json!({
        "type": "error",
        "session_id": "s-1",
        "seq": 4,
        "replay_epoch": "ep-1",
        "payload": {
            "message": "rate limit reached",
            "code": "rate_limited",
            "error_surface": {
                "code": "rate_limited",
                "layer": "provider",
                "retryable": true,
                "provider": "openai",
                "model": "gpt-5",
                "resets_at": 1_761_177_900.0
            }
        }
    }))
    .expect("v1.0.0 error event decodes");
    let Notification::Error(payload) = frame.notification else {
        panic!("expected Notification::Error, got {:?}", frame.notification);
    };
    assert_eq!(payload.message, "rate limit reached");
    assert_eq!(payload.code.as_deref(), Some("rate_limited"));
    let surface = payload
        .error_surface
        .expect("error_surface should be populated");
    assert_eq!(surface.code, "rate_limited");
    assert_eq!(surface.layer, "provider");
    assert!(surface.retryable);
    assert_eq!(surface.provider.as_deref(), Some("openai"));
    assert_eq!(surface.model.as_deref(), Some("gpt-5"));
    assert_eq!(surface.resets_at, Some(1_761_177_900.0));
}
