//! Domain transitions for the active session's handoff to a messaging platform.

use hermes_contract::schemas::{HandoffFailResult, HandoffStateResult};
use serde_json::json;
use talaria_core::connectors::PlatformRow;
use talaria_core::handoff::{Handoff, HandoffEffect, HandoffPhase, StartError, eligible_platforms};

fn state(state: &str, error: &str) -> HandoffStateResult {
    HandoffStateResult {
        platform: "signal".into(),
        state: state.into(),
        error: error.into(),
    }
}

fn fail_result(failed: bool, state: &str) -> HandoffFailResult {
    HandoffFailResult {
        failed,
        state: state.into(),
    }
}

fn pending() -> Handoff {
    let mut handoff = Handoff::start("signal", false).unwrap();
    assert_eq!(
        handoff.phase(),
        HandoffPhase::Requesting {
            cancel_on_queue: false
        }
    );
    assert_eq!(handoff.queued(), None);
    assert_eq!(handoff.phase(), HandoffPhase::Pending);
    handoff
}

#[test]
fn start_refuses_a_foreground_turn_and_normalizes_an_unlisted_destination() {
    assert_eq!(
        Handoff::start("signal", true).unwrap_err(),
        StartError::Busy
    );
    assert_eq!(
        Handoff::start("  CUSTOM-CHAT  ", false).unwrap().platform(),
        "custom-chat"
    );
    for invalid in ["", "signal matrix", "signal\nmatrix"] {
        assert_eq!(
            Handoff::start(invalid, false).unwrap_err(),
            StartError::InvalidPlatform
        );
    }
}

#[test]
fn eligible_platforms_are_enabled_and_have_home_channels() {
    let platforms: Vec<PlatformRow> = serde_json::from_value(json!([
        {"id": "signal", "name": "Signal", "enabled": true, "home_channel": {"name": "Home"}},
        {"id": "discord", "name": "Discord", "enabled": true, "home_channel": {}},
        {"id": "signal", "name": "Signal", "enabled": true, "home_channel": {}},
        {"id": "matrix", "name": "Matrix", "enabled": false, "home_channel": {}},
        {"id": "slack", "name": "Slack", "enabled": true}
    ]))
    .unwrap();
    assert_eq!(eligible_platforms(&platforms), ["discord", "signal"]);
}

#[test]
fn pending_and_running_can_repeat_until_hermes_completes() {
    let mut handoff = pending();
    for _ in 0..1_000 {
        assert_eq!(handoff.update(&state("pending", "")), None);
    }
    assert_eq!(
        handoff.update(&state("running", "")),
        Some(HandoffEffect::Running)
    );
    assert_eq!(handoff.phase(), HandoffPhase::Running);
    for _ in 0..1_000 {
        assert_eq!(handoff.update(&state("running", "")), None);
    }
    assert_eq!(
        handoff.update(&state("completed", "")),
        Some(HandoffEffect::Completed)
    );
    assert_eq!(handoff.phase(), HandoffPhase::Finished);
    assert_eq!(handoff.update(&state("completed", "")), None);
    assert_eq!(handoff.escape(), None);
}

#[test]
fn failure_before_claim_carries_the_gateway_reason() {
    let mut handoff = pending();
    let reason = "No home channel. Run /sethome in Signal.";
    assert_eq!(
        handoff.update(&state("failed", reason)),
        Some(HandoffEffect::Failed {
            reason: reason.into()
        })
    );
    assert_eq!(handoff.escape(), None);
}

#[test]
fn escape_cancels_pending_only_once_and_waits_for_the_gateway() {
    let mut handoff = pending();
    assert_eq!(
        handoff.escape(),
        Some(HandoffEffect::Cancel {
            reason: "cancelled in Talaria"
        })
    );
    assert_eq!(handoff.escape(), None);
    assert_eq!(handoff.update(&state("pending", "")), None);
    assert_eq!(
        handoff.cancelled(&fail_result(true, "failed")),
        Some(HandoffEffect::Cancelled)
    );
    assert_eq!(
        handoff.update(&state("failed", "cancelled in Talaria")),
        None
    );
}

#[test]
fn escape_awaits_confirmation_of_an_in_flight_request() {
    let mut handoff = Handoff::start("signal", false).unwrap();
    assert_eq!(handoff.escape(), None);
    assert_eq!(handoff.escape(), None);
    assert_eq!(
        handoff.phase(),
        HandoffPhase::Requesting {
            cancel_on_queue: true
        }
    );
    assert_eq!(
        handoff.queued(),
        Some(HandoffEffect::Cancel {
            reason: "cancelled in Talaria"
        })
    );
    assert_eq!(handoff.queued(), None);
    assert_eq!(handoff.escape(), None);
    assert_eq!(handoff.phase(), HandoffPhase::Cancelling);
}

#[test]
fn escape_while_running_leaves_the_handoff_with_the_gateway() {
    let mut handoff = pending();
    assert_eq!(
        handoff.update(&state("running", "")),
        Some(HandoffEffect::Running)
    );
    assert_eq!(handoff.update(&state("pending", "")), None);
    assert_eq!(handoff.escape(), Some(HandoffEffect::StopWatching));
    assert_eq!(handoff.update(&state("completed", "")), None);
}

#[test]
fn cancellation_race_uses_the_gateway_state() {
    for (state, effect) in [
        ("running", HandoffEffect::StopWatching),
        ("completed", HandoffEffect::Completed),
    ] {
        let mut handoff = pending();
        assert!(matches!(
            handoff.escape(),
            Some(HandoffEffect::Cancel { .. })
        ));
        assert_eq!(handoff.cancelled(&fail_result(false, state)), Some(effect));
        assert_eq!(handoff.escape(), None);
    }
}

#[test]
fn cancellation_race_checks_the_reason_when_hermes_already_failed() {
    let mut handoff = pending();
    assert!(matches!(
        handoff.escape(),
        Some(HandoffEffect::Cancel { .. })
    ));
    assert_eq!(
        handoff.cancelled(&fail_result(false, "failed")),
        Some(HandoffEffect::CheckState)
    );
    assert_eq!(
        handoff.update(&state("failed", "Bridge offline")),
        Some(HandoffEffect::Failed {
            reason: "Bridge offline".into()
        })
    );
}
