//! Hermes compatibility at the supported floor and the v0.23.5 wire boundary.

#[path = "support/snapshot_json.rs"]
mod snapshot_json;

use hermes_contract::events::{EventFrame, Notification};
use hermes_contract::methods::legacy;
use serde_json::{Value, json};
use talaria_core::session::{Cell, Event, NoticeKind, SessionId, SessionState, update};

const SESSION: &str = "card-session";
const TEXT: &str = "[read more](https://example.invalid/card) \x1b[31mliteral\x1b[0m";
const STORED_TEXT: &str = "[example-plugin posted a card hidden-card-id]";

fn params(kind: &str, session: Option<&str>, seq: u64, payload: Value) -> Value {
    json!({"type":kind,"session_id":session,"seq":seq,"replay_epoch":"epoch","payload":payload})
}

fn card(session: &str, seq: u64) -> Value {
    params(
        "plugin.card",
        Some(session),
        seq,
        json!({
            "plugin_id":"example-plugin","card_id":"hidden-card-id","text":TEXT,
            "directive":{"name":"open","attrs":{"url":"https://example.invalid/hidden-action"}}
        }),
    )
}

fn receive(state: &mut SessionState, raw: Value) {
    let frame = EventFrame::from_params(&raw).expect("Hermes event envelope");
    let session_id = SessionId::new(frame.session_id.as_deref().unwrap_or_default());
    assert!(
        update(
            state,
            Event::Session {
                session_id,
                frame,
                raw
            }
        )
        .is_empty()
    );
}

fn stored(metadata: Value) -> SessionState {
    let mut snapshot = snapshot_json::base(SESSION);
    snapshot["display_messages"] = json!([{"role":"user","text":STORED_TEXT,
        "display_kind":"plugin_card","display_metadata":metadata}]);
    snapshot["message_count"] = json!(1);
    SessionState::from_snapshot(snapshot_json::snapshot(snapshot))
}

mod floor_controls {
    use super::*;

    #[test]
    fn approval_request_and_session_usage_without_new_fields() {
        let request = hermes_contract::events::ServerRequestFrame::from_request(&json!({
            "jsonrpc":"2.0","id":17,"method":"approval",
            "params":{"session_id":SESSION,"request_id":"approval-1","command":"echo hello"}
        }))
        .unwrap();
        let hermes_contract::events::ServerRequest::Approval(request) = request.request else {
            panic!("expected the approval server request")
        };
        assert_eq!(request.request_id, "approval-1");
        let approval = params(
            "approval.request",
            Some(SESSION),
            1,
            json!({"prompt_id":"approval-1","command":"echo hello","choices":["once","deny"]}),
        );
        let Notification::ApprovalRequest(prompt) =
            EventFrame::from_params(&approval).unwrap().notification
        else {
            panic!("approval.request must be typed")
        };
        assert_eq!(prompt.prompt_id, "approval-1");
        let usage = params(
            "session.usage",
            Some(SESSION),
            2,
            json!({"input_tokens":15}),
        );
        let Notification::SessionUsage(usage) =
            EventFrame::from_params(&usage).unwrap().notification
        else {
            panic!("session.usage must be typed")
        };
        assert_eq!(usage.input_tokens, Some(15));

        let result: legacy::session_usage::Result =
            serde_json::from_value(json!({"input":15,"output":7,"total":22})).unwrap();
        assert_eq!((result.input, result.output), (15, 7));
    }

    #[test]
    fn context_breakdown_and_profile_creation_without_new_fields() {
        let breakdown: legacy::session_context_breakdown::Result = serde_json::from_value(json!({
            "categories":[],"context_max":100,"context_percent":25,"context_used":25,
            "estimated_total":25,"context_estimated":true,"context_source":"estimate","model":"fixture"
        })).unwrap();
        assert_eq!((breakdown.context_used, breakdown.context_max), (25, 100));
        let create: legacy::profiles_create::Params =
            serde_json::from_value(json!({"name":"sample"})).unwrap();
        let created: legacy::profiles_create::Result = serde_json::from_value(json!({
            "name":"sample","path":"/profiles/sample","mirrored":{}
        }))
        .unwrap();
        assert!(created.ok);
        assert_eq!(created.name, create.name);
    }
}

mod routing_controls {
    use super::*;

    #[test]
    fn foreign_card_leaves_the_active_session_untouched() {
        let mut state = SessionState::empty(SessionId::new(SESSION));
        receive(&mut state, card("another-session", 31));
        assert!(state.cells().is_empty());
        assert_eq!(state.cursor().last_seq, 0);
    }

    #[test]
    fn genuinely_unknown_active_event_is_diagnosed_only_once() {
        let mut state = SessionState::empty(SessionId::new(SESSION));
        for seq in [1, 2] {
            receive(
                &mut state,
                params("future.unlisted", Some(SESSION), seq, json!({})),
            );
        }
        let [Cell::Notice(notice)] = state.cells() else {
            panic!("expected one diagnostic")
        };
        assert_eq!(notice.kind, NoticeKind::Diagnostic);
        assert!(notice.text.contains("future.unlisted"));
    }
}

#[test]
fn global_groups_changed_is_typed_and_leaves_the_active_session_untouched() {
    let raw = params(
        "groups.changed",
        None,
        8,
        json!({"room_ids":["room"],"broadcast_id":"change"}),
    );
    let frame = EventFrame::from_params(&raw).unwrap();
    assert!(!matches!(frame.notification, Notification::Unknown(_)));
    assert_eq!(frame.type_name(), Some("groups.changed"));
    let mut state = SessionState::empty(SessionId::new(SESSION));
    receive(&mut state, raw);
    assert!(state.cells().is_empty());
    assert_eq!(state.cursor().last_seq, 0);
}

fn assert_literal_card(state: &SessionState) {
    let [Cell::Notice(notice)] = state.cells() else {
        panic!("expected exactly one card")
    };
    assert_eq!(notice.kind, NoticeKind::Automation);
    assert_eq!(notice.text, TEXT);
    assert_eq!(notice.body.as_deref(), Some(TEXT));
    assert_eq!(notice.detail, None);
    // The terminal's line renderer uses this same sanitizer for plain notice text.
    let visible = talaria_core::text::sanitize(&notice.text);
    assert!(!visible.contains('\x1b'));
    assert!(visible.contains("[read more](https://example.invalid/card)"));
}

#[test]
fn active_plugin_card_is_typed_inert_and_replay_draws_it_once() {
    let raw = card(SESSION, 1);
    let frame = EventFrame::from_params(&raw).unwrap();
    assert!(!matches!(frame.notification, Notification::Unknown(_)));
    assert_eq!(frame.type_name(), Some("plugin.card"));
    let mut state = SessionState::empty(SessionId::new(SESSION));
    receive(&mut state, raw.clone());
    receive(&mut state, raw);
    assert_literal_card(&state);
}

#[test]
fn stored_plugin_card_has_the_same_literal_text_and_body() {
    assert_literal_card(&stored(json!({"display_text":TEXT})));
}

#[test]
fn stored_card_with_blank_or_missing_display_text_draws_nothing() {
    for metadata in [json!({}), json!({"display_text":" \t "})] {
        assert!(stored(metadata.clone()).cells().is_empty(), "{metadata}");
    }
}

#[test]
fn bot_relay_deliver_decodes_v0235_receipt_without_a_reply() {
    let receipt = json!({"status":"queued","delivery_id":"d1","profile_home":"/profiles/sample",
        "session_id":SESSION,"admission_id":"admitted-1","message":"queued"});
    let decoded: legacy::bot_relay_deliver::Result =
        serde_json::from_value(receipt.clone()).unwrap();
    let value = serde_json::to_value(decoded).unwrap();
    for (field, expected) in receipt.as_object().unwrap() {
        assert_eq!(&value[field], expected, "{field}");
    }
}

#[test]
fn account_usage_decodes_the_v0235_plan_and_topup_bars() {
    use hermes_contract::methods::canonical::session_account_usage;

    let result: session_account_usage::Result = serde_json::from_value(json!({
        "lines":["Plan limits"],"nous_route":true,"nous_usage":{"available":true,
            "plan_bar":{"kind":"plan","remaining_usd":4.0,"total_usd":10.0},
            "topup_bar":{"kind":"topup","remaining_usd":2.0,"total_usd":3.0}}
    }))
    .unwrap();
    assert!(result.nous_route);
    let usage = result.nous_usage.unwrap();
    let plan = usage.plan_bar.unwrap();
    let topup = usage.topup_bar.unwrap();
    assert_eq!(serde_json::to_value(plan.kind).unwrap(), "plan");
    assert_eq!(serde_json::to_value(topup.kind).unwrap(), "topup");
    assert_eq!((plan.remaining_usd, topup.remaining_usd), (4.0, 2.0));
}
