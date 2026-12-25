//! Failure choices depend on observed events, never on the wording of a notice.

use crate::events::{SESSION, approval_request, ev};
use crate::snapshot_json::{base, snapshot};
use serde_json::{Value, json};
use talaria_core::queue::{QueueAction, SubmissionId};
use talaria_core::session::{
    Cell, ERROR_KINDS, ErrorKind, Event, FailureKey::*, SessionId, SessionState, failure_card,
    update, usage_limit_card,
};

fn running() -> SessionState {
    let mut state = SessionState::empty(SessionId::new(SESSION));
    update(&mut state, ev(1, "message.start", json!({})));
    state
}

fn retryable() -> Value {
    json!({"layer":"provider","code":"busy","retryable":true})
}

fn fail(state: &mut SessionState, surface: Value) {
    let seq = state.cursor().last_seq + 1;
    let result = update(
        state,
        ev(
            seq,
            "message.complete",
            json!({
                "status":"error", "error":"  Keep these words.  ", "error_surface":surface,
                "billing":{"billing_url":"https://example.org/account","provider_label":"Test"},
                "warning":"A later notice"
            }),
        ),
    );
    assert!(result.is_empty());
}

fn notice_kind(state: &SessionState) -> ErrorKind {
    let Cell::Notice(notice) = &state.cells()[0] else {
        panic!("missing notice")
    };
    state.notice_error_kind(notice.id).expect("typed outcome")
}

#[test]
fn layers_and_retry_flags_choose_only_the_documented_keys() {
    for (layer, retryable, code, keys) in [
        (
            "provider",
            true,
            "busy",
            vec![Continue, Resend, SwitchModel],
        ),
        (
            "streaming",
            true,
            "drop",
            vec![Continue, Resend, SwitchModel],
        ),
        ("provider", false, "model_not_found", vec![SwitchModel]),
        ("streaming", false, "drop", vec![SwitchModel]),
        (
            "provider",
            false,
            "context_overflow",
            vec![SwitchModel, Compact],
        ),
        ("streaming", false, "context_overflow", vec![SwitchModel]),
        ("auth", true, "auth", vec![OpenProviders]),
        ("auth", false, "auth", vec![OpenProviders]),
        ("endpoint", true, "offline", vec![OpenProviders]),
        ("endpoint", false, "offline", vec![OpenProviders]),
        ("billing", true, "usage_window", vec![OpenProviders]),
        ("billing", false, "billing", vec![OpenProviders]),
        ("gateway", true, "loop_error", vec![RunDoctor]),
        ("gateway", false, "loop_error", vec![RunDoctor]),
        ("disk", true, "disk_full", vec![RunDoctor]),
        ("disk", false, "disk_full", vec![RunDoctor]),
    ] {
        let mut state = running();
        fail(
            &mut state,
            json!({"layer":layer,"retryable":retryable,"code":code,"provider":"demo"}),
        );
        let card = failure_card(&state).unwrap();
        assert_eq!(card.keys, keys, "{layer} {retryable}");
        assert!(card.title.contains("demo"));
        assert_eq!(card.detail, "  Keep these words.  ");
        let expected = if matches!(layer, "gateway" | "disk") {
            ErrorKind::Unknown
        } else {
            ErrorKind::ProviderUnavailable
        };
        assert_eq!(card.kind, expected);
        assert_eq!(notice_kind(&state), expected);
    }
}

#[test]
fn absent_partial_or_unknown_surface_keeps_the_notice_alone() {
    for surface in [
        Value::Null,
        json!({}),
        json!({"layer":"provider", "retryable":true}),
        json!({"layer":"provider", "code":"busy"}),
        json!({"layer":"provider", "code":"busy", "retryable":"yes"}),
        json!({"layer":"future", "code":"busy", "retryable":true}),
    ] {
        let mut state = running();
        fail(&mut state, surface.clone());
        assert!(failure_card(&state).is_none(), "{surface}");
        assert!(matches!(&state.cells()[0], Cell::Notice(n) if n.text == "  Keep these words.  "));
        if surface["layer"] != "provider" {
            assert_eq!(notice_kind(&state), ErrorKind::Unknown);
        }
    }
}

#[test]
fn usage_limits_and_safety_refusals_keep_their_own_paths() {
    let mut state = running();
    let mut surface = retryable();
    surface["usage_limit"] = json!({"message":"Limit reached"});
    fail(&mut state, surface);
    assert!(failure_card(&state).is_none());
    assert!(
        matches!(&state.cells()[0], Cell::Notice(n) if n.detail.as_ref().and_then(usage_limit_card).is_some())
    );
    let mut state = running();
    update(
        &mut state,
        ev(
            2,
            "message.complete",
            json!({
                "status":"error", "failure_reason":"content_policy_blocked","error_surface":retryable()
            }),
        ),
    );
    assert!(failure_card(&state).is_none());
    assert!(matches!(&state.cells()[0], Cell::Notice(n) if n.refusal));
}

#[test]
fn billing_prefers_the_surface_then_uses_the_sibling_and_never_resends() {
    for url in [None, Some("https://example.org/surface")] {
        let mut state = running();
        fail(
            &mut state,
            json!({"layer":"billing","code":"usage_window","retryable":true,
            "billing_url":url, "resets_at":50700.5}),
        );
        let card = failure_card(&state).unwrap();
        assert_eq!(
            card.billing_url.as_deref(),
            url.or(Some("https://example.org/account"))
        );
        assert_eq!(card.keys, [OpenProviders]);
        assert_eq!(card.resets_at.as_deref(), Some("14:05 UTC"));
    }
}

#[test]
fn every_tool_event_including_completion_without_start_rules_out_resend() {
    for event in [
        "tool.start",
        "tool.progress",
        "tool.complete",
        "tool.generating",
        "tool.output_risk",
    ] {
        let mut state = running();
        update(
            &mut state,
            ev(2, event, json!({"name":"read_file","tool_id":"t"})),
        );
        fail(&mut state, retryable());
        assert_eq!(state.failed_turn().unwrap().tool_events, 1, "{event}");
        assert_eq!(
            failure_card(&state).unwrap().keys,
            [Continue, SwitchModel],
            "{event}"
        );
    }
}

#[test]
fn attaching_mid_turn_or_receiving_only_a_delta_is_not_proof_of_a_clean_turn() {
    let mut raw = base(SESSION);
    raw["running"] = json!(true);
    for messages in [json!([]), json!([{"role":"user","text":"do it"}])] {
        raw["messages"] = messages;
        let mut state = SessionState::from_snapshot(snapshot(raw.clone()));
        fail(&mut state, retryable());
        assert!(!state.failed_turn().unwrap().observed_from_start);
        assert!(!failure_card(&state).unwrap().keys.contains(&Resend));
    }
    let mut state = SessionState::empty(SessionId::new(SESSION));
    update(
        &mut state,
        ev(1, "message.delta", json!({"text":"partial"})),
    );
    fail(&mut state, retryable());
    assert!(!failure_card(&state).unwrap().keys.contains(&Resend));
}

#[test]
fn pruning_settled_prompts_cannot_erase_tool_evidence() {
    let mut state = running();
    update(
        &mut state,
        ev(
            2,
            "tool.complete",
            json!({"name":"read_file","tool_id":"t"}),
        ),
    );
    for n in 0..260 {
        let id = format!("p{n}");
        update(
            &mut state,
            ev(
                n * 2 + 3,
                "approval.request",
                approval_request(&id, 1, &["once", "deny"]),
            ),
        );
        update(
            &mut state,
            ev(
                n * 2 + 4,
                "approval.settled",
                json!({"prompt_id":id,"execution_generation":1}),
            ),
        );
    }
    assert_eq!(
        state
            .cells()
            .iter()
            .filter(|c| matches!(c, Cell::Prompt(_)))
            .count(),
        256
    );
    fail(&mut state, retryable());
    assert_eq!(state.failed_turn().unwrap().tool_events, 1);
    assert!(!failure_card(&state).unwrap().keys.contains(&Resend));
}

fn submit() -> Event {
    Event::Submit {
        text: "next".into(),
        display: "next".into(),
        submission_id: "s".into(),
        attachments: vec![],
    }
}

#[test]
fn the_started_prompt_is_not_itself_a_waiting_prompt() {
    let mut state = SessionState::empty(SessionId::new(SESSION));
    update(&mut state, submit());
    update(&mut state, ev(1, "message.start", json!({})));
    fail(&mut state, retryable());
    assert!(failure_card(&state).unwrap().keys.contains(&Resend));
}

#[test]
fn a_prompt_waiting_at_failure_or_arriving_later_blocks_resend() {
    let mut state = running();
    update(&mut state, submit());
    fail(&mut state, retryable());
    assert!(state.failed_turn().unwrap().queued_behind);
    assert!(!failure_card(&state).unwrap().keys.contains(&Resend));
    let mut state = running();
    fail(&mut state, retryable());
    assert!(failure_card(&state).unwrap().keys.contains(&Resend));
    update(&mut state, submit());
    assert!(!failure_card(&state).is_some_and(|c| c.keys.contains(&Resend)));
}

#[test]
fn a_gateway_queue_row_blocks_resend_even_after_it_leaves() {
    use talaria_core::queue::{AdmissionId, Controls, QueuedRow, RowStatus};
    let mut state = running();
    state.queue.rows.push(QueuedRow {
        display_kind: None,
        admission_id: AdmissionId("a".into()),
        input_id: SubmissionId("i".into()),
        text: "next".into(),
        status: RowStatus::Queued,
        outcome: None,
        controls: Controls {
            steer: true,
            replace: true,
        },
        steering: false,
        sequence: 1,
        execution_generation: Some(1),
    });
    fail(&mut state, retryable());
    state.queue.rows.clear();
    assert!(!failure_card(&state).unwrap().keys.contains(&Resend));
}

#[test]
fn a_replay_gap_or_second_start_does_not_reestablish_observation() {
    for event in ["session.replay_gap", "message.start"] {
        let mut state = running();
        update(
            &mut state,
            ev(2, "tool.start", json!({"name":"read_file","tool_id":"t"})),
        );
        update(&mut state, ev(3, event, json!({})));
        fail(&mut state, retryable());
        assert!(!failure_card(&state).unwrap().keys.contains(&Resend));
    }
}

#[test]
fn a_new_turn_resets_evidence_and_dismissal_retires_the_card() {
    let mut state = running();
    update(
        &mut state,
        ev(2, "tool.start", json!({"name":"read_file","tool_id":"t"})),
    );
    fail(&mut state, retryable());
    update(&mut state, ev(4, "message.start", json!({})));
    assert!(state.failed_turn().is_none());
    fail(&mut state, retryable());
    assert!(failure_card(&state).unwrap().keys.contains(&Resend));
    state.dismiss_failure();
    assert!(failure_card(&state).is_none());
}

#[test]
fn uncertain_submit_is_distinct_from_unsent_even_when_the_draft_returns() {
    let mut state = running();
    update(&mut state, submit());
    for _ in 0..2 {
        let id = Some(SubmissionId("s".into()));
        update(
            &mut state,
            Event::QueueCallUnknown {
                action: QueueAction::Submit,
                admission_id: None,
                submission_id: id.clone(),
            },
        );
        update(
            &mut state,
            Event::QueueReconcileDue {
                action: QueueAction::Submit,
                admission_id: None,
                submission_id: id,
            },
        );
    }
    assert_eq!(notice_kind(&state), ErrorKind::SubmitOutcomeUnknown);
    assert_ne!(notice_kind(&state), ErrorKind::SubmitNotSent);
    assert_eq!(state.queue.take_returned(), ["next"]);
}

#[test]
fn only_five_error_kinds_can_cross_the_wire() {
    assert_eq!(
        ERROR_KINDS,
        [
            "submit_not_sent",
            "submit_outcome_unknown",
            "provider_unavailable",
            "session_gone",
            "unknown"
        ]
    );
    assert_eq!(ErrorKind::ALL.map(ErrorKind::as_str), ERROR_KINDS);
    assert_eq!(ERROR_KINDS.map(ErrorKind::from_wire), ErrorKind::ALL);
    assert_eq!(
        ErrorKind::from_wire("provider_unavailable: private"),
        ErrorKind::Unknown
    );
}
