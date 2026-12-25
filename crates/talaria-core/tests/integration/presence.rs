use std::time::Duration;

use hermes_contract::schemas::{Basis, ClientActivityParams};
use talaria_core::presence::PresenceTracker;

fn sessions(report: &ClientActivityParams) -> Vec<&str> {
    report.sessions.iter().map(|id| id.as_str()).collect()
}

#[test]
fn viewed_sessions_keep_foreground_first_and_cap_unique_valid_ids() {
    let mut tracker = PresenceTracker::default();
    tracker.bind(true);
    let too_long = "x".repeat(257);
    let others: Vec<_> = (0..20).map(|index| format!("session-{index}")).collect();
    let report = tracker
        .view(
            Duration::ZERO,
            Some("foreground"),
            ["", "foreground", "session-0", too_long.as_str()]
                .into_iter()
                .chain(others.iter().map(String::as_str)),
            false,
        )
        .expect("the first view is reported immediately");

    let expected: Vec<_> = std::iter::once("foreground")
        .chain(others.iter().take(15).map(String::as_str))
        .collect();
    assert_eq!(sessions(&report), expected);
    assert_eq!(report.basis, Basis::Page);
    assert_eq!(report.can_alert, Some(false));
    assert!(!report.away);
    assert_eq!(report.idle_seconds, 0.0);

    assert!(
        tracker
            .view(
                Duration::from_secs(1),
                Some("foreground"),
                others.iter().take(15).map(String::as_str),
                false,
            )
            .is_none(),
        "changes beyond the reportable set are silent"
    );
}

#[test]
fn view_changes_and_clearing_bypass_the_key_interval() {
    let mut tracker = PresenceTracker::default();
    tracker.bind(true);
    assert!(tracker.view(Duration::ZERO, None, [], true).is_none());
    assert!(tracker.key(Duration::from_secs(1), true).is_none());

    let viewed = tracker
        .view(Duration::from_secs(2), Some("first"), ["second"], true)
        .unwrap();
    assert_eq!(sessions(&viewed), ["first", "second"]);
    assert_eq!(viewed.can_alert, Some(true));

    let changed = tracker
        .view(Duration::from_secs(3), Some("second"), ["first"], false)
        .unwrap();
    assert_eq!(sessions(&changed), ["second", "first"]);
    assert_eq!(changed.can_alert, Some(false));
    assert!(
        tracker
            .view(Duration::from_secs(4), Some("second"), ["first"], false)
            .is_none()
    );

    let cleared = tracker
        .view(Duration::from_secs(5), None, [], true)
        .expect("Hermes must learn that the terminal stopped viewing both sessions");
    assert!(cleared.sessions.is_empty());
    assert_eq!(
        cleared.can_alert, None,
        "an empty report with this field would claim that the person is here"
    );
    assert!(
        tracker
            .view(Duration::from_secs(6), None, [], true)
            .is_none()
    );
}

#[test]
fn keys_are_throttled_but_still_refresh_idle_time() {
    let mut tracker = PresenceTracker::default();
    tracker.bind(true);
    tracker
        .view(Duration::ZERO, Some("first"), [], true)
        .unwrap();

    assert!(tracker.key(Duration::from_millis(29_999), true).is_none());
    let key = tracker.key(Duration::from_secs(30), true).unwrap();
    assert_eq!(sessions(&key), ["first"]);
    assert_eq!(key.idle_seconds, 0.0);
    assert!(tracker.key(Duration::from_secs(34), true).is_none());

    let turned = tracker
        .view(Duration::from_millis(35_500), Some("second"), [], true)
        .unwrap();
    assert_eq!(turned.idle_seconds, 1.5);
    let earlier = tracker
        .view(Duration::from_secs(33), Some("third"), [], true)
        .unwrap();
    assert_eq!(earlier.idle_seconds, 0.0);
}

#[test]
fn suspend_and_resume_report_immediately() {
    let mut tracker = PresenceTracker::default();
    tracker.bind(true);
    tracker
        .view(Duration::ZERO, Some("viewed"), [], true)
        .unwrap();
    assert!(tracker.key(Duration::from_secs(1), true).is_none());

    let away = tracker
        .set_away(Duration::from_secs(2), true, false)
        .unwrap();
    assert!(away.away);
    assert_eq!(away.can_alert, Some(false));
    assert_eq!(sessions(&away), ["viewed"]);
    assert_eq!(away.idle_seconds, 1.0);
    assert!(
        tracker
            .set_away(Duration::from_secs(3), true, true)
            .is_none()
    );
    assert!(tracker.key(Duration::from_secs(35), true).is_none());
    let changed = tracker
        .view(Duration::from_secs(36), Some("another"), [], true)
        .unwrap();
    assert!(changed.away);
    assert_eq!(changed.idle_seconds, 35.0);

    let awake = tracker
        .set_away(Duration::from_secs(37), false, true)
        .unwrap();
    assert!(!awake.away);
    assert_eq!(awake.can_alert, Some(true));
    assert_eq!(awake.idle_seconds, 0.0);
    assert_eq!(sessions(&awake), ["another"]);
    assert!(tracker.key(Duration::from_secs(38), true).is_none());
    let continued = tracker
        .set_away(Duration::from_secs(40), false, true)
        .unwrap();
    assert!(!continued.away);
    assert_eq!(continued.idle_seconds, 0.0);
}

#[test]
fn new_binding_clears_previous_support_views_away_and_throttle() {
    let mut tracker = PresenceTracker::default();
    assert!(
        tracker
            .view(Duration::ZERO, Some("old"), [], true)
            .is_none()
    );
    tracker.bind(true);
    tracker.view(Duration::ZERO, Some("old"), [], true).unwrap();
    tracker
        .set_away(Duration::from_secs(1), true, true)
        .unwrap();

    tracker.bind(true);
    assert!(
        tracker
            .view(Duration::from_secs(2), None, [], true)
            .is_none()
    );
    let first = tracker
        .view(Duration::from_secs(3), Some("old"), [], true)
        .expect("the new connection may use the same session ID");
    assert!(!first.away);
    assert_eq!(first.idle_seconds, 0.0);
    assert_eq!(sessions(&first), ["old"]);

    tracker.bind(false);
    assert!(
        tracker
            .view(Duration::from_secs(4), Some("unsupported"), [], true)
            .is_none()
    );
    assert!(tracker.key(Duration::from_secs(50), true).is_none());
    assert!(
        tracker
            .set_away(Duration::from_secs(51), true, true)
            .is_none()
    );
    assert!(
        tracker
            .set_away(Duration::from_secs(52), false, true)
            .is_none()
    );

    tracker.bind(true);
    assert!(tracker.key(Duration::from_secs(53), true).is_none());
    let new = tracker
        .view(Duration::from_secs(54), Some("new"), [], true)
        .unwrap();
    assert_eq!(sessions(&new), ["new"]);
    assert_eq!(new.idle_seconds, 1.0);
}
