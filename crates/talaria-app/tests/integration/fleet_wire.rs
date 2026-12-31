//! Fleet link against the mock gateway. Real time; the clock is never paused.

use crate::mock_gateway;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use mock_gateway::{MockGateway, Seen, StandaloneGateway};
use serde_json::json;
use talaria_app::fleet::{
    FleetConfig, FleetHandle, FleetLinkState, FleetNotice, FleetService, FleetSnapshot,
};
use talaria_app::side_connection::SideScope;
use talaria_core::fleet::{ProfileStatus, RowState};

fn home() -> tempfile::TempDir {
    tempfile::tempdir().expect("a temporary home")
}

fn names_30() -> Vec<String> {
    (1..=30)
        .map(|index| format!("fixture-{index:02}"))
        .collect()
}

fn start(home: &std::path::Path, cfg: FleetConfig) -> (StandaloneGateway, FleetHandle) {
    let gateway = StandaloneGateway::start(home);
    let handle = FleetService::start_with_runs(
        home.to_path_buf(),
        "fixture".into(),
        cfg,
        home.join("runs"),
        |_| {},
    );
    (gateway, handle)
}

async fn wait_connected(handle: &FleetHandle) -> Arc<FleetSnapshot> {
    let started = Instant::now();
    loop {
        let snapshot = handle.snapshot();
        if matches!(snapshot.link, FleetLinkState::Connected) {
            return snapshot;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the fleet never connected: {:?}",
            snapshot.link
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn methods(gateway: &StandaloneGateway) -> Vec<String> {
    gateway
        .seen()
        .into_iter()
        .filter_map(|seen| seen.method)
        .collect()
}

/// Poll the snapshot until `check` holds or `budget` passes.
async fn wait_for(
    handle: &FleetHandle,
    budget: Duration,
    check: impl Fn(&FleetSnapshot) -> bool,
) -> Arc<FleetSnapshot> {
    let started = Instant::now();
    loop {
        let snapshot = handle.snapshot();
        if check(&snapshot) || started.elapsed() >= budget {
            return snapshot;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// One session row for the mock's fleet tables.
fn session(id: &str, status: &str, count: u64) -> serde_json::Value {
    json!({
        "id": id, "title": "", "source": "tui", "status": status,
        "message_count": count, "model": "minimax-m3.1-flash", "started_at": 1_792_690_000.0
    })
}

fn approval(id: &str) -> serde_json::Value {
    json!({
        "request_id": id, "command": "rm -rf ./talaria-fleet-probe",
        "description": "recursive delete", "choices": ["once", "deny"], "allow_permanent": true
    })
}

fn params_keys(seen: &Seen) -> BTreeSet<String> {
    seen.params
        .as_object()
        .map(|object| object.keys().cloned().collect())
        .unwrap_or_default()
}

#[tokio::test]
async fn lists_every_served_profile_with_exact_params() {
    let home = home();
    let names = names_30();
    let (gateway, handle) = start(home.path(), FleetConfig::default());
    gateway.set_fleet_profiles(names.clone());
    let snapshot = wait_connected(&handle).await;
    assert!(
        matches!(snapshot.link, FleetLinkState::Connected),
        "the link is connected"
    );
    assert_eq!(
        snapshot.profiles.len(),
        names.len() + 2,
        "every served profile is listed"
    );
    for name in &names {
        assert!(
            snapshot.profiles.iter().any(|(profile, status)| {
                profile == name && matches!(status, ProfileStatus::Listed { truncated: false })
            }),
            "{name} is listed"
        );
        let lists = gateway.requests("session.list");
        let matched = lists
            .iter()
            .find(|seen| seen.params["profile"] == name.as_str());
        let Some(seen) = matched else {
            panic!("session.list named {name}");
        };
        assert_eq!(
            params_keys(seen),
            BTreeSet::from([
                "profile".into(),
                "scope".into(),
                "limit".into(),
                "picker".into()
            ])
        );
        assert_eq!(seen.params["scope"], "live");
        assert_eq!(seen.params["limit"], 200);
        assert_eq!(seen.params["picker"], true);
        let rosters: Vec<Seen> = gateway
            .requests("subagent.roster")
            .into_iter()
            .filter(|seen| seen.params["profile"] == name.as_str())
            .collect();
        assert_eq!(rosters.len(), 1, "one roster call for {name} in the round");
        assert_eq!(params_keys(&rosters[0]), BTreeSet::from(["profile".into()]));
        let live = gateway
            .requests("session.active_list")
            .into_iter()
            .find(|seen| seen.params["profile"] == name.as_str());
        let Some(seen) = live else {
            panic!("session.active_list named {name}");
        };
        assert_eq!(params_keys(&seen), BTreeSet::from(["profile".into()]));
    }
}

#[tokio::test]
async fn host_scope_refused_falls_back_to_one_profile() {
    let home = home();
    let (gateway, handle) = start(home.path(), FleetConfig::scaled_for_tests());
    gateway.set_refuse_host_scope(true);
    let snapshot = wait_connected(&handle).await;
    match &snapshot.scope {
        SideScope::ProfileOnly { profile, why } => {
            assert_eq!(profile, "fixture");
            assert_eq!(why, "the gateway refused a host-scoped ticket");
        }
        other => panic!("expected one profile, saw {other:?}"),
    }
    for seen in gateway.seen() {
        if seen.params["profile"].is_string() {
            assert_eq!(
                seen.params["profile"], "fixture",
                "no call names another profile"
            );
        }
    }
    gateway.set_refuse_host_scope(false);
    handle.refresh_now();
    let again = wait_connected(&handle).await;
    assert!(
        matches!(again.scope, SideScope::Host { .. }),
        "a later dial retries host scope"
    );
    assert!(
        gateway
            .ticket_records()
            .iter()
            .any(|ticket| ticket.scope == "host"),
        "a host-scoped ticket was minted on the retry"
    );
}

/// Wait until `method` was called `count` times since `before`, and a little longer, so that a
/// call too many is seen as well.
async fn calls_reach(gateway: &StandaloneGateway, method: &str, before: usize, count: usize) {
    let started = Instant::now();
    while gateway.requests(method).len() < before + count {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "{method} was not called {count} times"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
}

#[tokio::test]
async fn sessions_changed_coalesces_and_respects_gaps() {
    let home = home();
    // Polls slowed so the only reads after the connect round are the ones the events cause.
    // Events further apart than `coalesce` rightly cause a round each, and a busy machine
    // delivers five events slowly, so that wait is long here. The roster gap is longer still.
    let cfg = FleetConfig {
        hot_poll: Duration::from_secs(300),
        cold_poll: Duration::from_secs(300),
        backstop: Duration::from_secs(300),
        coalesce: Duration::from_secs(1),
        roster_gap: Duration::from_secs(2),
        call_timeout: Duration::from_secs(20),
        connect_timeout: Duration::from_secs(20),
        ..FleetConfig::scaled_for_tests()
    };
    let (gateway, handle) = start(home.path(), cfg.clone());
    let snapshot = wait_connected(&handle).await;
    let per_round = snapshot.profiles.len();
    assert!(
        per_round >= 1,
        "the connect round listed the served profiles"
    );
    let live_before = gateway.requests("session.active_list").len();
    let list_before = gateway.requests("session.list").len();
    let mock = MockGateway::clone(&gateway);
    // Spaced, so that without the wait they could not fall into one round by chance.
    for _ in 0..5 {
        mock.send_event("sessions.changed", json!({})).await;
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    calls_reach(&gateway, "session.active_list", live_before, per_round).await;
    calls_reach(&gateway, "session.list", list_before, per_round).await;
    assert_eq!(
        gateway.requests("session.active_list").len() - live_before,
        per_round,
        "one liveness round"
    );
    assert_eq!(
        gateway.requests("session.list").len() - list_before,
        per_round,
        "one roster round"
    );
    mock.send_event("sessions.changed", json!({})).await;
    calls_reach(&gateway, "session.active_list", live_before, 2 * per_round).await;
    calls_reach(&gateway, "session.list", list_before, 2 * per_round).await;
    assert_eq!(
        gateway.requests("session.active_list").len() - live_before,
        2 * per_round,
        "one more liveness round"
    );
    let lists = gateway.requests("session.list");
    assert_eq!(
        lists.len() - list_before,
        2 * per_round,
        "one trailing roster"
    );
    // A call seen late makes one wait look shorter, so the limit leaves room. Without the gap
    // the second wait would be little more than `coalesce`.
    let profile = &lists[list_before].params["profile"];
    let reads: Vec<Instant> = lists
        .iter()
        .filter(|seen| seen.params["profile"] == *profile)
        .map(|seen| seen.at)
        .collect();
    for pair in reads.windows(2) {
        assert!(
            pair[1].saturating_duration_since(pair[0]) >= cfg.roster_gap * 3 / 4,
            "the roster is read again too soon: {reads:?}"
        );
    }
}

/// Check that the polls keep to their interval. A busy machine makes a poll late, so one poll
/// says little: the shortest wait shows that the interval is not longer than it should be, and
/// the average shows that the polls do not come more often.
fn follows_interval(name: &str, polls: &[mock_gateway::Seen], interval: Duration) {
    let waits: Vec<Duration> = polls
        .windows(2)
        .map(|pair| pair[1].at.saturating_duration_since(pair[0].at))
        .collect();
    let shortest = waits.iter().min().expect("two polls at least");
    assert!(
        *shortest <= interval + interval / 2,
        "{name} polls come too rarely: {waits:?}"
    );
    let average = waits.iter().sum::<Duration>() / u32::try_from(waits.len()).expect("few polls");
    assert!(
        average >= interval * 3 / 4,
        "{name} polls come too often: {waits:?}"
    );
}

#[tokio::test]
async fn hot_and_cold_polls_follow_their_intervals() {
    let home = home();
    let cfg = FleetConfig {
        // This test is about when a call is made, not about giving up on one.
        call_timeout: Duration::from_secs(20),
        connect_timeout: Duration::from_secs(20),
        ..FleetConfig::scaled_for_tests()
    };
    let gateway = StandaloneGateway::start(home.path());
    let (sender, mut notices) = tokio::sync::mpsc::unbounded_channel();
    let handle = FleetService::start_with_runs(
        home.path().to_path_buf(),
        "fixture".into(),
        cfg.clone(),
        home.path().join("runs"),
        move |notice| {
            let _ = sender.send(notice);
        },
    );
    gateway.set_fleet_profiles(vec![
        "fixture".into(),
        "fixture-1".into(),
        "fixture-2".into(),
    ]);
    gateway.set_fleet_session("fixture", session("hot-1", "waiting", 1));
    gateway.set_fleet_approvals("fixture", "hot-1", vec![approval("a1b2")]);
    gateway.set_fleet_profile_empty("fixture-1");
    let snapshot = wait_connected(&handle).await;
    assert!(
        snapshot
            .queue
            .iter()
            .any(|item| item.id.key.session_id == "hot-1"),
        "a waiting session's approval is in the first snapshot"
    );
    // Long enough for several waits of either kind.
    tokio::time::sleep(cfg.hot_poll * 12).await;
    let hot = gateway
        .requests("session.active_list")
        .into_iter()
        .filter(|seen| seen.params["profile"] == "fixture")
        .collect::<Vec<_>>();
    assert!(hot.len() >= 3, "the hot profile is polled on its interval");
    follows_interval("hot", &hot[1..], cfg.hot_poll);
    let cold = gateway
        .requests("session.active_list")
        .into_iter()
        .filter(|seen| seen.params["profile"] == "fixture-1")
        .collect::<Vec<_>>();
    assert!(cold.len() >= 2, "a cold profile is polled");
    follows_interval("cold", &cold, cfg.cold_poll);
    while notices.try_recv().is_ok() {}
    tokio::time::sleep(cfg.cold_poll * 2).await;
    assert!(
        notices.try_recv().is_err(),
        "an unchanged poll sends no changed notice"
    );
    let opened = Instant::now();
    gateway.set_fleet_session("fixture-1", session("cold-1", "waiting", 1));
    gateway.set_fleet_approvals("fixture-1", "cold-1", vec![approval("c1")]);
    let seen = wait_for(&handle, Duration::from_secs(2), |snapshot| {
        snapshot
            .queue
            .iter()
            .any(|item| item.id.key.session_id == "cold-1")
    })
    .await;
    assert!(
        seen.queue
            .iter()
            .any(|item| item.id.key.session_id == "cold-1"),
        "a cold profile's approval is queued"
    );
    let read = gateway
        .requests("approval.pending")
        .into_iter()
        .find(|seen| seen.params["session_id"] == "cold-1")
        .expect("the approval was read");
    let polls = gateway
        .requests("session.active_list")
        .into_iter()
        .filter(|seen| seen.params["profile"] == "fixture-1")
        .filter(|seen| seen.at > opened && seen.at < read.at)
        .count();
    // One poll can be on its way when the session changes.
    assert!(
        (1..=2).contains(&polls),
        "the next cold poll finds the session, not poll number {polls}"
    );
}

#[tokio::test]
async fn backstop_rediscovers_profiles() {
    let home = home();
    let (gateway, handle) = start(home.path(), FleetConfig::scaled_for_tests());
    gateway.set_fleet_profiles(vec!["fixture".into()]);
    let _ = wait_connected(&handle).await;
    gateway.set_fleet_profiles(vec!["fixture".into(), "fixture-1".into()]);
    tokio::time::sleep(FleetConfig::scaled_for_tests().backstop + Duration::from_millis(400)).await;
    let snapshot = handle.snapshot();
    assert!(
        snapshot.profiles.iter().any(|(name, status)| {
            name == "fixture-1" && matches!(status, ProfileStatus::Listed { .. })
        }),
        "a profile found by the backstop is listed"
    );
}

#[tokio::test]
async fn waiting_session_reads_pending_approvals() {
    let home = home();
    // Far longer than a busy machine delays a call, so that a gap seen here is the gap kept.
    let gap = Duration::from_secs(1);
    let cfg = FleetConfig {
        approvals_gap: gap,
        call_timeout: Duration::from_secs(20),
        connect_timeout: Duration::from_secs(20),
        ..FleetConfig::scaled_for_tests()
    };
    let (gateway, handle) = start(home.path(), cfg);
    gateway.set_live_session_ids(["local-3f2a"]);
    gateway.set_fleet_session("fixture", session("local-3f2a", "waiting", 4));
    gateway.set_fleet_approvals("fixture", "local-3f2a", vec![approval("a1b2")]);
    let snapshot = wait_connected(&handle).await;
    let reads = gateway.requests("approval.pending");
    assert!(
        !reads.is_empty(),
        "a waiting session reads approval.pending"
    );
    let seen = &reads[0];
    assert_eq!(seen.params["session_id"], "local-3f2a");
    assert_eq!(seen.params["profile"], "fixture");
    assert_eq!(
        params_keys(seen),
        BTreeSet::from(["session_id".into(), "profile".into()])
    );
    assert!(
        snapshot
            .queue
            .iter()
            .any(|item| item.id.key.session_id == "local-3f2a"),
        "the approval is queued"
    );
    let _ = wait_for(&handle, Duration::from_secs(20), |_| {
        gateway.requests("approval.pending").len() >= 3
    })
    .await;
    let reads = gateway.requests("approval.pending");
    assert!(reads.len() >= 3, "the waiting session is read again");
    for pair in reads.windows(2) {
        assert!(
            pair[1].at.saturating_duration_since(pair[0].at) >= gap / 2,
            "approval reads keep their gap"
        );
    }
}

#[tokio::test]
async fn never_reads_a_session_that_is_not_live() {
    let home = home();
    let (gateway, handle) = start(home.path(), FleetConfig::scaled_for_tests());
    gateway.set_live_session_ids(["local-live"]);
    gateway.set_fleet_session("fixture", session("local-live", "waiting", 1));
    gateway.set_fleet_approvals("fixture", "local-live", vec![approval("a1b2")]);
    let _ = wait_connected(&handle).await;
    gateway.set_fleet_approvals("fixture", "local-live", Vec::new());
    gateway.set_fleet_session("fixture", session("local-live", "idle", 3));
    let started = Instant::now();
    while gateway.requests("session.events.since").is_empty()
        && started.elapsed() < Duration::from_secs(2)
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let approvals = gateway.requests("approval.pending");
    let events = gateway.requests("session.events.since");
    assert!(
        approvals
            .iter()
            .any(|seen| seen.params["session_id"] == "local-live"),
        "approval.pending was sent for a live id"
    );
    assert!(
        events
            .iter()
            .any(|seen| seen.params["session_id"] == "local-live"),
        "session.events.since was sent for a live id"
    );
    gateway.set_fleet_session("fixture", session("local-live", "working", 4));
    tokio::time::sleep(Duration::from_millis(150)).await;
    gateway.remove_fleet_session("fixture", "local-live");
    gateway.set_live_session_ids(["local-other"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        gateway.fleet_non_live_reads(),
        0,
        "a session that left the live list is not read"
    );
    let _ = handle;
}

fn completion(seq: u64, status: &str) -> serde_json::Value {
    json!({"type": "message.complete", "session_id": "local-3f2a", "seq": seq,
           "replay_epoch": "e1", "payload": {"text": "done", "status": status}})
}

fn delta(seq: u64) -> serde_json::Value {
    json!({"type": "message.delta", "session_id": "local-3f2a", "seq": seq,
           "replay_epoch": "e1", "payload": {"text": "x"}})
}

#[tokio::test]
async fn outcome_probe_uses_epoch_and_tail() {
    let home = home();
    let (gateway, handle) = start(home.path(), FleetConfig::scaled_for_tests());
    gateway.set_live_session_ids(["local-3f2a"]);
    gateway.set_fleet_session("fixture", session("local-3f2a", "working", 4));
    let mut ring: Vec<serde_json::Value> = (50..=120).map(delta).collect();
    ring[118 - 50] = completion(118, "error");
    gateway.set_fleet_ring("fixture", "local-3f2a", "e1", ring, 50);
    let _ = wait_connected(&handle).await;
    gateway.set_fleet_session("fixture", session("local-3f2a", "idle", 6));
    let snapshot = wait_for(&handle, Duration::from_secs(2), |snapshot| {
        snapshot
            .rows
            .iter()
            .any(|row| row.key.session_id == "local-3f2a" && row.state == RowState::Failed)
    })
    .await;
    let probes = gateway.requests("session.events.since");
    assert!(probes.len() >= 2, "the probe makes two calls");
    assert_eq!(probes[0].params["last_sequence"], 0);
    assert!(probes[0].params.get("replay_epoch").is_none());
    assert_eq!(probes[1].params["last_sequence"], 56);
    assert_eq!(probes[1].params["replay_epoch"], "e1");
    assert!(
        snapshot
            .rows
            .iter()
            .any(|row| { row.key.session_id == "local-3f2a" && row.state == RowState::Failed }),
        "an error completion is failed"
    );
}

#[tokio::test]
async fn delayed_probe_head_does_not_advance_a_newer_probe() {
    let home = home();
    let mut cfg = FleetConfig::scaled_for_tests();
    cfg.probe_deadline = Duration::from_secs(6);
    cfg.call_timeout = Duration::from_secs(6);
    let (gateway, handle) = start(home.path(), cfg);
    gateway.set_live_session_ids(["local-3f2a"]);
    gateway.set_fleet_session("fixture", session("local-3f2a", "working", 4));
    gateway.set_fleet_ring(
        "fixture",
        "local-3f2a",
        "e1",
        vec![completion(1, "complete")],
        1,
    );
    let snapshot = wait_connected(&handle).await;
    assert!(matches!(snapshot.link, FleetLinkState::Connected));
    gateway.push_method_result_after(
        "session.events.since",
        Duration::from_millis(1500),
        json!({"latest_seq": 1, "replay_epoch": "e1"}),
    );
    gateway.push_method_result_after(
        "session.events.since",
        Duration::from_millis(3000),
        json!({"latest_seq": 1, "replay_epoch": "e1"}),
    );
    gateway.set_fleet_session("fixture", session("local-3f2a", "idle", 5));
    tokio::time::timeout(Duration::from_secs(2), async {
        while gateway.requests("session.events.since").is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let live_before = gateway.requests("session.active_list").len();
    gateway.set_fleet_session("fixture", session("local-3f2a", "working", 6));
    tokio::time::timeout(Duration::from_secs(2), async {
        while gateway.requests("session.active_list").len() == live_before {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    gateway.set_fleet_session("fixture", session("local-3f2a", "idle", 7));
    tokio::time::timeout(Duration::from_secs(2), async {
        while gateway.requests("session.events.since").len() < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(1700)).await;
    assert_eq!(
        gateway.requests("session.events.since").len(),
        2,
        "the old head must not start a tail for the newer probe"
    );
    let snapshot = handle.snapshot();
    assert!(
        snapshot
            .rows
            .iter()
            .any(|row| row.key.session_id == "local-3f2a" && row.outcome.is_none())
    );
    let snapshot = wait_for(&handle, Duration::from_secs(3), |snapshot| {
        snapshot
            .rows
            .iter()
            .any(|row| row.key.session_id == "local-3f2a" && row.state == RowState::Done)
    })
    .await;
    assert!(
        snapshot
            .rows
            .iter()
            .any(|row| row.key.session_id == "local-3f2a" && row.state == RowState::Done)
    );
}

#[tokio::test]
async fn outcome_probe_unknown_cases() {
    let home = home();
    let (gateway, handle) = start(home.path(), FleetConfig::scaled_for_tests());
    gateway.set_fleet_profiles(vec![
        "fixture".into(),
        "fixture-1".into(),
        "fixture-2".into(),
    ]);
    // Evicted: the tail starts below the oldest frame held.
    gateway.set_fleet_session("fixture", session("s-evicted", "working", 1));
    let ring: Vec<serde_json::Value> = (110..=120).map(delta).collect();
    gateway.set_fleet_ring("fixture", "s-evicted", "e1", ring, 110);
    // No events at all: the latest sequence is 0.
    gateway.set_fleet_session("fixture", session("s-empty", "working", 1));
    // Events but no completion.
    gateway.set_fleet_session("fixture", session("s-open", "working", 1));
    gateway.set_fleet_ring("fixture", "s-open", "e1", (1..=5).map(delta).collect(), 1);
    // A refused read.
    gateway.set_fleet_session("fixture-1", session("s-refused", "working", 1));
    gateway.set_fleet_ring(
        "fixture-1",
        "s-refused",
        "e1",
        vec![completion(1, "complete")],
        1,
    );
    for reason in ["not_found", "storage_unavailable"] {
        gateway.script_error("session.events.since", Some("fixture-1"), 4001, reason);
    }
    // No reply before the probe deadline.
    gateway.set_fleet_session("fixture-2", session("s-silent", "working", 1));
    gateway.set_fleet_ring(
        "fixture-2",
        "s-silent",
        "e1",
        vec![completion(1, "complete")],
        1,
    );
    gateway.set_silent_profile("fixture-2", "session.events.since", true);
    let _ = wait_connected(&handle).await;
    for (profile, id) in [
        ("fixture", "s-evicted"),
        ("fixture", "s-empty"),
        ("fixture", "s-open"),
        ("fixture-1", "s-refused"),
        ("fixture-2", "s-silent"),
    ] {
        gateway.set_fleet_session(profile, session(id, "idle", 1));
    }
    let ids = ["s-evicted", "s-empty", "s-open", "s-refused", "s-silent"];
    let snapshot = wait_for(&handle, Duration::from_secs(3), |snapshot| {
        ids.iter().all(|id| {
            snapshot
                .rows
                .iter()
                .any(|row| row.key.session_id == *id && row.outcome.is_some())
        })
    })
    .await;
    for id in ids {
        assert!(
            snapshot.rows.iter().any(|row| {
                row.key.session_id == id
                    && row.state == RowState::Done
                    && row.outcome == Some(talaria_core::fleet::Outcome::Unknown)
            }),
            "a probe that cannot see the completion stays unknown: {id}"
        );
    }
}

#[tokio::test]
async fn one_failing_profile_keeps_the_others() {
    let home = home();
    let (gateway, handle) = start(home.path(), FleetConfig::scaled_for_tests());
    gateway.set_fleet_profiles(vec![
        "fixture".into(),
        "fixture-1".into(),
        "fixture-2".into(),
        "fixture-3".into(),
        "fixture-4".into(),
    ]);
    for reason in [
        "permission_denied",
        "runtime_retired",
        "profile_mismatch",
        "not_found",
    ] {
        gateway.script_error("session.list", Some("fixture-1"), 4001, reason);
    }
    gateway.script_error(
        "session.list",
        Some("fixture-1"),
        5001,
        "storage_unavailable",
    );
    gateway.script_error("session.list", Some("fixture-1"), -32601, "unknown_method");
    for profile in ["fixture-2", "fixture-3", "fixture-4"] {
        gateway.set_silent_profile(profile, "session.list", true);
        gateway.set_silent_profile(profile, "session.active_list", true);
    }
    let snapshot = wait_connected(&handle).await;
    assert!(
        snapshot.profiles.iter().any(|(name, status)| {
            name == "fixture" && matches!(status, ProfileStatus::Listed { .. })
        }),
        "a healthy profile stays listed"
    );
    assert!(
        snapshot.profiles.iter().any(|(name, status)| {
            name == "fixture-1"
                && matches!(status, ProfileStatus::Failed { reason } if reason == "permission_denied")
        }),
        "a refused profile is failed and the others continue"
    );
    let healthy = gateway
        .requests("session.active_list")
        .into_iter()
        .filter(|seen| seen.params["profile"] == "fixture")
        .count();
    assert!(healthy >= 1, "the healthy profile still gets liveness");
    let cold = FleetConfig::scaled_for_tests().cold_poll;
    tokio::time::sleep(cold * 5).await;
    let later = gateway
        .requests("session.active_list")
        .into_iter()
        .filter(|seen| seen.params["profile"] == "fixture")
        .count();
    assert!(
        later >= healthy + 3,
        "profiles that never answer do not starve the healthy one: {healthy} then {later}"
    );
}

#[tokio::test]
async fn reconnect_marks_stale_then_refreshes() {
    let home = home();
    let (gateway, handle) = start(home.path(), FleetConfig::scaled_for_tests());
    gateway.set_fleet_session("fixture", session("local-3f2a", "idle", 1));
    let snapshot = wait_connected(&handle).await;
    assert!(
        matches!(snapshot.link, FleetLinkState::Connected),
        "the link connected before the drop"
    );
    assert!(!snapshot.rows.is_empty(), "a row is listed");
    let mock = MockGateway::clone(&gateway);
    mock.kill_connection().await;
    let dropped = wait_for(&handle, Duration::from_secs(2), |snapshot| {
        matches!(snapshot.link, FleetLinkState::Reconnecting { .. })
    })
    .await;
    assert!(
        dropped.rows.iter().all(|row| row.stale),
        "a dropped link marks every row stale"
    );
    let refreshed = wait_connected(&handle).await;
    assert!(
        matches!(refreshed.link, FleetLinkState::Connected),
        "the link is connected again"
    );
    assert!(
        refreshed.rows.iter().all(|row| !row.stale),
        "the new generation's roster clears stale"
    );
}

#[tokio::test]
async fn server_requests_are_ignored() {
    let home = home();
    let (gateway, handle) = start(home.path(), FleetConfig::scaled_for_tests());
    let _ = wait_connected(&handle).await;
    let mock = MockGateway::clone(&gateway);
    let id = mock.server_request("approval").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let answers = gateway.answers_for(&id);
    assert!(
        answers.is_empty(),
        "the fleet link wrote an answer: {answers:?}"
    );
    assert!(
        handle.snapshot().diagnostics.is_empty(),
        "ignoring a server request is silent: {:?}",
        handle.snapshot().diagnostics
    );
    handle.close().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let answers = gateway.answers_for(&id);
    assert!(
        answers.is_empty(),
        "closing the fleet link wrote an answer: {answers:?}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn start_returns_at_once() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    let frames = gateway.frame_count();
    let (sender, mut notices) = tokio::sync::mpsc::unbounded_channel();
    let handle = FleetService::start_with_runs(
        home.path().to_path_buf(),
        "fixture".into(),
        FleetConfig::scaled_for_tests(),
        home.path().join("runs"),
        move |notice| {
            let _ = sender.send(notice);
        },
    );
    assert_eq!(
        gateway.frame_count(),
        frames,
        "start returns before the mock sees a frame"
    );
    let started = Instant::now();
    let mut connected = false;
    while started.elapsed() < Duration::from_secs(2) {
        let snapshot = handle.snapshot();
        if matches!(snapshot.link, FleetLinkState::Connected)
            && snapshot
                .profiles
                .iter()
                .any(|(_, status)| matches!(status, ProfileStatus::Listed { .. }))
        {
            connected = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(connected, "the link is connected and the profile is listed");
    assert!(notices.try_recv().is_ok(), "a changed notice was published");
}

#[tokio::test]
async fn fleet_link_sends_only_allowed_methods() {
    let home = home();
    let allowed = [
        "client.capabilities",
        "runtime.describe",
        "gateway.ping",
        "session.list",
        "session.active_list",
        "subagent.roster",
        "approval.pending",
        "session.events.since",
    ];
    let (gateway, handle) = start(home.path(), FleetConfig::scaled_for_tests());
    gateway.set_live_session_ids(["local-3f2a"]);
    gateway.set_fleet_session("fixture", session("local-3f2a", "waiting", 1));
    gateway.set_fleet_approvals("fixture", "local-3f2a", vec![approval("a1b2")]);
    let _ = wait_connected(&handle).await;
    gateway.set_fleet_session("fixture", session("local-3f2a", "idle", 2));
    let started = Instant::now();
    while gateway.requests("session.events.since").is_empty()
        && started.elapsed() < Duration::from_secs(2)
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let seen = methods(&gateway);
    for method in [
        "session.list",
        "session.active_list",
        "subagent.roster",
        "approval.pending",
        "session.events.since",
    ] {
        assert!(seen.iter().any(|name| name == method), "{method} was sent");
    }
    for method in &seen {
        assert!(
            allowed.contains(&method.as_str()),
            "{method} is not on the fleet allow-list"
        );
    }
    for method in [
        "session.resume",
        "session.create",
        "session.detach",
        "prompt.submit",
        "approval.respond",
        "session.interrupt",
        "config.set",
    ] {
        assert!(!seen.iter().any(|name| name == method), "{method} was sent");
    }
}

/// One resting session whose last turn completed before any listing attached.
fn finished_earlier(gateway: &StandaloneGateway) {
    gateway.set_live_session_ids(["local-3f2a"]);
    gateway.set_fleet_session("fixture", session("local-3f2a", "idle", 6));
    gateway.set_fleet_ring(
        "fixture",
        "local-3f2a",
        "e1",
        vec![delta(1), completion(2, "complete")],
        1,
    );
}

fn one_shot(cfg: FleetConfig) -> FleetConfig {
    FleetConfig {
        only_profile: Some("fixture".into()),
        ..cfg
    }
}

#[tokio::test]
async fn one_shot_reports_the_outcome_of_a_session_that_finished_earlier() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    finished_earlier(&gateway);
    let snapshot = talaria_app::fleet::list_once(home.path(), &one_shot(FleetConfig::default()))
        .await
        .expect("a snapshot");
    let row = snapshot
        .rows
        .iter()
        .find(|row| row.key.session_id == "local-3f2a")
        .expect("the finished session is listed");
    assert_eq!(row.state, RowState::Done, "{row:?}");
    assert_eq!(
        row.outcome,
        Some(talaria_core::fleet::Outcome::Completed),
        "{row:?}"
    );
    assert_eq!(
        gateway.requests("session.events.since").len(),
        2,
        "one probe: the head, then the tail"
    );
    assert_eq!(gateway.fleet_non_live_reads(), 0);
}

#[tokio::test]
async fn one_shot_does_not_wait_past_the_probe_deadline() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    finished_earlier(&gateway);
    gateway.set_silent_profile("fixture", "session.events.since", true);
    let mut cfg = one_shot(FleetConfig::scaled_for_tests());
    cfg.connect_timeout = Duration::from_secs(20);
    // A listing that waited for the call and not for the probe's deadline would take a minute.
    cfg.call_timeout = Duration::from_secs(60);
    cfg.probe_deadline = Duration::from_millis(150);
    let bound = Duration::from_secs(30);
    let started = Instant::now();
    let snapshot = talaria_app::fleet::list_once(home.path(), &cfg)
        .await
        .expect("a probe with no reply still lists");
    let elapsed = started.elapsed();
    assert!(
        !gateway.requests("session.events.since").is_empty(),
        "the resting session was probed"
    );
    let row = snapshot
        .rows
        .iter()
        .find(|row| row.key.session_id == "local-3f2a")
        .expect("the session is listed");
    assert_eq!((row.state, row.outcome), (RowState::Idle, None), "{row:?}");
    assert!(
        elapsed < bound,
        "the listing waited {elapsed:?}, past {bound:?} (probe_deadline {:?}, call_timeout {:?})",
        cfg.probe_deadline,
        cfg.call_timeout
    );
}

#[tokio::test]
async fn one_shot_silent_probes_on_one_profile_do_not_starve_another_profile() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_fleet_profiles(vec!["slow".into(), "healthy".into()]);
    for i in 0..10 {
        gateway.set_fleet_session("slow", session(&format!("slow-{i}"), "idle", 2));
    }
    gateway.set_fleet_session("healthy", session("healthy-work", "running", 1));
    gateway.set_silent_profile("slow", "session.events.since", true);

    let mut cfg = FleetConfig::scaled_for_tests();
    cfg.call_timeout = Duration::from_secs(2);
    cfg.probe_deadline = Duration::from_millis(150);
    let snapshot = talaria_app::fleet::list_once(home.path(), &cfg)
        .await
        .expect("multi-profile one-shot list succeeds");
    assert!(
        snapshot
            .profiles
            .iter()
            .any(|(name, status)| name == "healthy"
                && matches!(status, ProfileStatus::Listed { .. })),
        "healthy profile must be listed, not starved in loading: {:?}",
        snapshot.profiles
    );
    let row = snapshot
        .rows
        .iter()
        .find(|row| row.key.profile == "healthy" && row.key.session_id == "healthy-work")
        .expect("healthy profile's running session must appear");
    assert_eq!(row.state, RowState::Working, "{row:?}");
}

#[tokio::test]
async fn long_lived_service_does_not_probe_a_session_first_seen_at_rest() {
    assert!(
        !FleetConfig::default().first_sight_outcomes,
        "only a one-shot list asks for first-sight outcomes"
    );
    let home = home();
    let (gateway, handle) = start(home.path(), FleetConfig::scaled_for_tests());
    finished_earlier(&gateway);
    let _ = wait_for(&handle, Duration::from_secs(2), |snapshot| {
        snapshot
            .rows
            .iter()
            .any(|row| row.key.session_id == "local-3f2a")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let snapshot = handle.snapshot();
    assert!(
        gateway.requests("session.events.since").is_empty(),
        "a long-lived service never probes a resting session it first sees"
    );
    let row = snapshot
        .rows
        .iter()
        .find(|row| row.key.session_id == "local-3f2a")
        .expect("the session is listed");
    assert_eq!((row.state, row.outcome), (RowState::Idle, None), "{row:?}");
}

/// One session with the fields a `picker` listing adds, and what it still has running.
fn placed_session(id: &str, subagents: u64, background: u64) -> serde_json::Value {
    let mut fields = session(id, "working", 3);
    fields["cwd"] = json!("/home/fixture/work/talaria");
    fields["git_branch"] = json!("feat/rows");
    fields["last_active_at"] = json!(1_792_690_120.0);
    fields["last_reply"] = json!("ran\u{1b}[2J the\ntests");
    fields["subagents"] = json!(subagents);
    fields["background"] = json!(background);
    fields
}

/// The live `session.list` calls for one profile, as whether each carried `picker`.
fn picker_calls(gateway: &StandaloneGateway, profile: &str) -> Vec<bool> {
    gateway
        .requests("session.list")
        .into_iter()
        .filter(|seen| seen.params["profile"] == profile && seen.params["scope"] == "live")
        .map(|seen| seen.params.get("picker").is_some())
        .collect()
}

fn roster_calls(gateway: &StandaloneGateway, profile: &str) -> usize {
    gateway
        .requests("subagent.roster")
        .into_iter()
        .filter(|seen| seen.params["profile"] == profile)
        .count()
}

fn status_of<'a>(snapshot: &'a FleetSnapshot, profile: &str) -> Option<&'a ProfileStatus> {
    snapshot
        .profiles
        .iter()
        .find(|(name, _)| name == profile)
        .map(|(_, status)| status)
}

/// A fleet that reads one profile, so the order of its calls is fixed. The flag turns true
/// when any published snapshot shows that profile as failed.
fn start_one_profile(home: &std::path::Path) -> (StandaloneGateway, FleetHandle, Arc<AtomicBool>) {
    let gateway = StandaloneGateway::start(home);
    gateway.set_refuse_host_scope(true);
    let cfg = FleetConfig {
        user_home: Some("/home/fixture".into()),
        ..FleetConfig::scaled_for_tests()
    };
    let failed = Arc::new(AtomicBool::new(false));
    let seen = failed.clone();
    let handle = FleetService::start_with_runs(
        home.to_path_buf(),
        "fixture".into(),
        cfg,
        home.join("runs"),
        move |notice| {
            if let FleetNotice::Changed(snapshot) = notice
                && matches!(
                    status_of(&snapshot, "fixture"),
                    Some(ProfileStatus::Failed { .. })
                )
            {
                seen.store(true, Ordering::SeqCst);
            }
        },
    );
    (gateway, handle, failed)
}

/// Cause one more listing round on the same connection, and wait until it was asked.
async fn next_round(gateway: &StandaloneGateway, handle: &FleetHandle, profile: &str) {
    let before = picker_calls(gateway, profile).len();
    // A round that follows another too closely is held back, so give the gap time to pass.
    tokio::time::sleep(FleetConfig::scaled_for_tests().roster_gap * 2).await;
    MockGateway::clone(gateway)
        .send_event("sessions.changed", json!({}))
        .await;
    let _ = wait_for(handle, Duration::from_secs(3), |_| {
        picker_calls(gateway, profile).len() > before
    })
    .await;
    assert!(
        picker_calls(gateway, profile).len() > before,
        "a later round listed {profile} again"
    );
}

#[tokio::test]
async fn picker_fields_and_roster_counts_reach_the_rows() {
    let home = home();
    let (gateway, handle, _) = start_one_profile(home.path());
    gateway.set_fleet_session("fixture", placed_session("local-3f2a", 2, 1));
    gateway.set_fleet_session("fixture", session("local-9c1d", "idle", 1));
    let snapshot = wait_connected(&handle).await;
    assert!(matches!(snapshot.link, FleetLinkState::Connected));
    let placed = snapshot
        .rows
        .iter()
        .find(|row| row.key.session_id == "local-3f2a")
        .expect("the placed row");
    assert_eq!(
        placed.context.cwd.as_deref(),
        Some("/home/fixture/work/talaria")
    );
    assert_eq!(placed.context.folder.as_deref(), Some("~/work/talaria"));
    assert_eq!(placed.context.git_branch.as_deref(), Some("feat/rows"));
    assert_eq!(placed.context.last_active_at, Some(1_792_690_120.0));
    assert_eq!(
        placed.context.last_reply.as_deref(),
        Some("ran\u{241b}[2J the tests"),
        "the reply is cleaned where it is read"
    );
    assert_eq!(
        placed.context.quiet_at,
        Some(1_792_690_120.0 + 600.0),
        "the quiet wait is the configured ten minutes"
    );
    assert_eq!(
        (placed.context.subagents, placed.context.background),
        (Some(2), Some(1)),
        "the first snapshot of a connection already carries the counts"
    );
    let bare = snapshot
        .rows
        .iter()
        .find(|row| row.key.session_id == "local-9c1d")
        .expect("the bare row");
    assert_eq!(bare.context.cwd, None);
    assert_eq!(bare.context.last_reply, None);
    assert_eq!(
        (bare.context.subagents, bare.context.background),
        (Some(0), Some(0)),
        "the roster answered and left this session out"
    );
    assert!(
        snapshot.diagnostics.is_empty(),
        "{:?}",
        snapshot.diagnostics
    );

    // A later round drops the children: the counts clear.
    gateway.set_fleet_session("fixture", placed_session("local-3f2a", 0, 0));
    next_round(&gateway, &handle, "fixture").await;
    let cleared = wait_for(&handle, Duration::from_secs(2), |snapshot| {
        snapshot
            .rows
            .iter()
            .any(|row| row.key.session_id == "local-3f2a" && row.context.subagents == Some(0))
    })
    .await;
    let placed = cleared
        .rows
        .iter()
        .find(|row| row.key.session_id == "local-3f2a")
        .expect("the placed row");
    assert_eq!(
        (placed.context.subagents, placed.context.background),
        (Some(0), Some(0))
    );
    assert!(
        roster_calls(&gateway, "fixture") <= picker_calls(&gateway, "fixture").len(),
        "a roster call rides a listing, never more often: {} rosters, {} listings",
        roster_calls(&gateway, "fixture"),
        picker_calls(&gateway, "fixture").len()
    );
}

async fn refused_picker_keeps_the_profile(code: i64, reason: &str) {
    let home = home();
    let (gateway, handle, failed) = start_one_profile(home.path());
    gateway.set_fleet_session("fixture", placed_session("local-3f2a", 0, 0));
    gateway.script_error_for_flag("session.list", "picker", true, code, reason);
    let snapshot = wait_connected(&handle).await;
    assert!(matches!(snapshot.link, FleetLinkState::Connected));
    assert_eq!(
        status_of(&snapshot, "fixture"),
        Some(&ProfileStatus::Listed { truncated: false }),
        "the profile stays listed after code {code} {reason}"
    );
    assert_eq!(
        picker_calls(&gateway, "fixture"),
        [true, false],
        "one call with picker, then one call without it"
    );
    let row = snapshot
        .rows
        .iter()
        .find(|row| row.key.session_id == "local-3f2a")
        .expect("the session is listed");
    assert_eq!(row.context.cwd, None, "no folder");
    assert_eq!(row.context.folder, None);
    assert_eq!(row.context.git_branch, None, "no branch");
    assert_eq!(row.context.last_active_at, None);
    assert_eq!(row.context.last_reply, None);
    assert!(
        snapshot.diagnostics.is_empty(),
        "nothing warns: {:?}",
        snapshot.diagnostics
    );

    // The connection remembers: later rounds do not send `picker` again.
    next_round(&gateway, &handle, "fixture").await;
    let calls = picker_calls(&gateway, "fixture");
    assert!(
        calls[1..].iter().all(|with| !with),
        "no later call carries picker: {calls:?}"
    );
    let later = handle.snapshot();
    assert_eq!(
        status_of(&later, "fixture"),
        Some(&ProfileStatus::Listed { truncated: false })
    );
    assert!(later.diagnostics.is_empty(), "{:?}", later.diagnostics);
    assert!(
        !failed.load(Ordering::SeqCst),
        "no published snapshot marked the profile failed"
    );
}

#[tokio::test]
async fn a_listing_refused_for_picker_is_asked_once_more_without_it() {
    // What Hermes v0.23.0 answers for an unknown key of `session.list`.
    refused_picker_keeps_the_profile(4001, "invalid_params").await;
}

#[tokio::test]
async fn a_listing_refused_with_code_4000_is_asked_once_more_without_picker() {
    // What a method outside the canonical set answers for an unknown key.
    refused_picker_keeps_the_profile(4000, "unknown parameter: picker").await;
}

#[tokio::test]
async fn every_profile_refused_for_picker_stays_listed() {
    let home = home();
    let (gateway, handle) = start(home.path(), FleetConfig::scaled_for_tests());
    let names = ["fixture", "fixture-1", "fixture-2", "fixture-3"];
    gateway.set_fleet_profiles(names.iter().map(|name| (*name).to_owned()).collect());
    for name in names {
        gateway.set_fleet_session(name, placed_session("local-3f2a", 0, 0));
    }
    // Their first listings are in flight together, so each is refused on its own. One more
    // than the profiles named here, because the gateway serves its `default` profile too.
    for _ in 0..=names.len() {
        gateway.script_error_for_flag("session.list", "picker", true, 4001, "invalid_params");
    }
    let snapshot = wait_connected(&handle).await;
    assert!(matches!(snapshot.link, FleetLinkState::Connected));
    for name in names {
        assert_eq!(
            status_of(&snapshot, name),
            Some(&ProfileStatus::Listed { truncated: false }),
            "{name} stays listed"
        );
        let calls = picker_calls(&gateway, name);
        assert_eq!(
            calls.last(),
            Some(&false),
            "{name} was listed without picker: {calls:?}"
        );
        assert!(
            calls.iter().filter(|with| **with).count() <= 1,
            "{name} was asked with picker at most once: {calls:?}"
        );
    }
    assert_eq!(snapshot.rows.len(), names.len(), "every session is listed");
    assert!(snapshot.rows.iter().all(|row| row.context.cwd.is_none()));
    assert!(
        snapshot.diagnostics.is_empty(),
        "{:?}",
        snapshot.diagnostics
    );
}

#[tokio::test]
async fn a_listing_that_fails_for_another_reason_is_not_repeated_without_picker() {
    let home = home();
    let (gateway, handle, _) = start_one_profile(home.path());
    gateway.set_fleet_session("fixture", placed_session("local-3f2a", 0, 0));
    gateway.script_error("session.list", Some("fixture"), 4001, "permission_denied");
    let snapshot = wait_connected(&handle).await;
    assert!(
        matches!(
            status_of(&snapshot, "fixture"),
            Some(ProfileStatus::Failed { reason }) if reason == "permission_denied"
        ),
        "a refusal that is not about a parameter fails the profile: {:?}",
        status_of(&snapshot, "fixture")
    );
    assert_eq!(picker_calls(&gateway, "fixture"), [true]);

    // The next round asks with picker again, and the profile recovers with its fields.
    next_round(&gateway, &handle, "fixture").await;
    let listed = wait_for(&handle, Duration::from_secs(2), |snapshot| {
        matches!(
            status_of(snapshot, "fixture"),
            Some(ProfileStatus::Listed { .. })
        ) && snapshot.rows.iter().any(|row| row.context.cwd.is_some())
    })
    .await;
    assert!(
        listed.rows.iter().any(|row| row.context.cwd.is_some()),
        "the folder arrives once the listing answers"
    );
    assert!(picker_calls(&gateway, "fixture").iter().all(|with| *with));
}

#[tokio::test]
async fn a_repeat_without_picker_that_also_fails_is_reported_and_picker_is_tried_again() {
    let home = home();
    let (gateway, handle, _) = start_one_profile(home.path());
    gateway.set_fleet_session("fixture", placed_session("local-3f2a", 0, 0));
    // Scripted refusals are used in order: the first call, which carries picker, takes the
    // first, and its repeat without picker takes the second.
    gateway.script_error_for_flag("session.list", "picker", true, 4001, "invalid_params");
    gateway.script_error("session.list", Some("fixture"), 4001, "permission_denied");
    let snapshot = wait_connected(&handle).await;
    assert!(
        matches!(
            status_of(&snapshot, "fixture"),
            Some(ProfileStatus::Failed { reason }) if reason == "permission_denied"
        ),
        "the second refusal is reported as it stands: {:?}",
        status_of(&snapshot, "fixture")
    );
    assert_eq!(picker_calls(&gateway, "fixture"), [true, false]);

    // Nothing proved that picker was the reason, so the next round asks with it again.
    next_round(&gateway, &handle, "fixture").await;
    let listed = wait_for(&handle, Duration::from_secs(2), |snapshot| {
        snapshot.rows.iter().any(|row| row.context.cwd.is_some())
    })
    .await;
    assert_eq!(
        status_of(&listed, "fixture"),
        Some(&ProfileStatus::Listed { truncated: false })
    );
    assert!(
        picker_calls(&gateway, "fixture")[2],
        "the third call carries picker: {:?}",
        picker_calls(&gateway, "fixture")
    );
}

#[tokio::test]
async fn a_gateway_without_subagent_roster_leaves_counts_absent_and_is_not_asked_again() {
    let home = home();
    let (gateway, handle, _) = start_one_profile(home.path());
    gateway.set_fleet_session("fixture", placed_session("local-3f2a", 2, 1));
    gateway.script_error("subagent.roster", None, -32601, "Method not found");
    let snapshot = wait_connected(&handle).await;
    assert!(matches!(snapshot.link, FleetLinkState::Connected));
    let row = snapshot
        .rows
        .iter()
        .find(|row| row.key.session_id == "local-3f2a")
        .expect("the session is listed");
    assert_eq!(
        (row.context.subagents, row.context.background),
        (None, None),
        "counts are absent, not zero"
    );
    assert_eq!(
        row.context.cwd.as_deref(),
        Some("/home/fixture/work/talaria"),
        "the listing itself is unaffected"
    );
    assert_eq!(
        status_of(&snapshot, "fixture"),
        Some(&ProfileStatus::Listed { truncated: false })
    );
    assert!(
        snapshot.diagnostics.is_empty(),
        "nothing warns: {:?}",
        snapshot.diagnostics
    );
    assert_eq!(roster_calls(&gateway, "fixture"), 1);

    next_round(&gateway, &handle, "fixture").await;
    next_round(&gateway, &handle, "fixture").await;
    assert_eq!(
        roster_calls(&gateway, "fixture"),
        1,
        "a gateway without the method is not asked again on this connection"
    );
    let later = handle.snapshot();
    let row = later
        .rows
        .iter()
        .find(|row| row.key.session_id == "local-3f2a")
        .expect("the session is listed");
    assert_eq!(
        (row.context.subagents, row.context.background),
        (None, None)
    );
    assert!(later.diagnostics.is_empty(), "{:?}", later.diagnostics);
}

#[tokio::test]
async fn a_refused_subagent_roster_leaves_counts_absent_and_is_asked_again_next_round() {
    let home = home();
    let (gateway, handle, _) = start_one_profile(home.path());
    gateway.set_fleet_session("fixture", placed_session("local-3f2a", 2, 1));
    gateway.script_error("subagent.roster", None, 4001, "permission_denied");
    let snapshot = wait_connected(&handle).await;
    let row = snapshot
        .rows
        .iter()
        .find(|row| row.key.session_id == "local-3f2a")
        .expect("the session is listed");
    assert_eq!(
        (row.context.subagents, row.context.background),
        (None, None)
    );
    assert_eq!(
        status_of(&snapshot, "fixture"),
        Some(&ProfileStatus::Listed { truncated: false }),
        "a refused roster does not fail the profile"
    );
    assert!(
        snapshot.diagnostics.is_empty(),
        "nothing warns: {:?}",
        snapshot.diagnostics
    );

    // The method exists, so the next round asks again and the counts arrive.
    next_round(&gateway, &handle, "fixture").await;
    let counted = wait_for(&handle, Duration::from_secs(2), |snapshot| {
        snapshot
            .rows
            .iter()
            .any(|row| row.context.subagents == Some(2))
    })
    .await;
    let row = counted
        .rows
        .iter()
        .find(|row| row.key.session_id == "local-3f2a")
        .expect("the session is listed");
    assert_eq!(
        (row.context.subagents, row.context.background),
        (Some(2), Some(1))
    );
    assert!(counted.diagnostics.is_empty(), "{:?}", counted.diagnostics);
}

#[tokio::test]
async fn a_new_connection_asks_for_picker_and_the_roster_again() {
    let home = home();
    let (gateway, handle, _) = start_one_profile(home.path());
    gateway.set_fleet_session("fixture", placed_session("local-3f2a", 2, 1));
    gateway.script_error_for_flag("session.list", "picker", true, 4001, "invalid_params");
    gateway.script_error("subagent.roster", None, -32601, "Method not found");
    let first = wait_connected(&handle).await;
    assert!(matches!(first.link, FleetLinkState::Connected));
    assert!(first.rows.iter().all(|row| row.context.cwd.is_none()));
    assert!(first.rows.iter().all(|row| row.context.subagents.is_none()));

    // The gateway is restarted on a newer version: what the old one refused is asked again.
    let mock = MockGateway::clone(&gateway);
    mock.kill_connection().await;
    let _ = wait_for(&handle, Duration::from_secs(2), |snapshot| {
        matches!(snapshot.link, FleetLinkState::Reconnecting { .. })
    })
    .await;
    let again = wait_for(&handle, Duration::from_secs(5), |snapshot| {
        matches!(snapshot.link, FleetLinkState::Connected)
            && snapshot
                .rows
                .iter()
                .any(|row| row.context.cwd.is_some() && row.context.subagents == Some(2))
    })
    .await;
    let row = again
        .rows
        .iter()
        .find(|row| row.key.session_id == "local-3f2a")
        .expect("the session is listed");
    assert_eq!(row.context.folder.as_deref(), Some("~/work/talaria"));
    assert_eq!(
        (row.context.subagents, row.context.background),
        (Some(2), Some(1))
    );
}

#[tokio::test]
async fn a_roster_entry_that_cannot_be_read_leaves_that_session_without_counts() {
    let home = home();
    let (gateway, handle, _) = start_one_profile(home.path());
    for id in ["local-bad", "local-good", "local-left-out"] {
        gateway.set_fleet_session("fixture", placed_session(id, 0, 0));
    }
    gateway.push_matched_result(
        "subagent.roster",
        json!({"profile": "fixture"}),
        json!({"sessions": [
            {"session_id": "local-bad", "subagents": "bad", "background": 3},
            {"session_id": "local-good", "subagents": 1, "background": 2}
        ]}),
    );
    let snapshot = wait_connected(&handle).await;
    let counts = |id: &str| {
        let row = snapshot
            .rows
            .iter()
            .find(|row| row.key.session_id == id)
            .unwrap_or_else(|| panic!("the row of {id}"));
        (row.context.subagents, row.context.background)
    };
    assert_eq!(
        counts("local-bad"),
        (None, None),
        "a named session whose counts could not be read is unknown, not zero"
    );
    assert_eq!(counts("local-good"), (Some(1), Some(2)));
    assert_eq!(
        counts("local-left-out"),
        (Some(0), Some(0)),
        "zero is kept for a session a sound reply leaves out"
    );
    assert_eq!(
        status_of(&snapshot, "fixture"),
        Some(&ProfileStatus::Listed { truncated: false })
    );
}

#[tokio::test]
async fn an_unreadable_roster_entry_that_names_no_session_makes_every_omission_unknown() {
    let home = home();
    let (gateway, handle, _) = start_one_profile(home.path());
    for id in ["local-good", "local-left-out"] {
        gateway.set_fleet_session("fixture", placed_session(id, 0, 0));
    }
    // One entry has no session id: it may be about the session the reply seems to leave out.
    gateway.push_matched_result(
        "subagent.roster",
        json!({"profile": "fixture"}),
        json!({"sessions": [
            {"subagents": 4, "background": 1},
            {"session_id": "local-good", "subagents": 1, "background": 2}
        ]}),
    );
    let snapshot = wait_connected(&handle).await;
    let counts = |id: &str| {
        let row = snapshot
            .rows
            .iter()
            .find(|row| row.key.session_id == id)
            .unwrap_or_else(|| panic!("the row of {id}"));
        (row.context.subagents, row.context.background)
    };
    assert_eq!(counts("local-good"), (Some(1), Some(2)));
    assert_eq!(
        counts("local-left-out"),
        (None, None),
        "the reply cannot vouch for a session it leaves out"
    );
}

#[tokio::test]
async fn a_reply_holding_a_credential_is_withheld_before_the_row_is_kept() {
    let home = home();
    let (gateway, handle, _) = start_one_profile(home.path());
    let replies = [
        (
            "local-bearer",
            "curl -H 'Authorization: Bearer ab12.cd-34' ok",
            "ab12.cd-34",
        ),
        ("local-pass", "password = \"p@ss!w0rd\"", "p@ss!w0rd"),
        ("local-key", "export API_KEY='k-1.2x'", "k-1.2x"),
    ];
    for (id, reply, _) in replies {
        let mut session = placed_session(id, 0, 0);
        session["last_reply"] = json!(reply);
        gateway.set_fleet_session("fixture", session);
    }
    gateway.set_fleet_session("fixture", placed_session("local-plain", 0, 0));
    let snapshot = wait_connected(&handle).await;
    for (id, _, credential) in replies {
        let row = snapshot
            .rows
            .iter()
            .find(|row| row.key.session_id == id)
            .unwrap_or_else(|| panic!("the row of {id}"));
        assert_eq!(
            row.context.last_reply.as_deref(),
            Some("<redacted>"),
            "{id}"
        );
        assert!(
            !format!("{row:?}").contains(credential),
            "no field of {id} keeps the credential"
        );
    }
    let plain = snapshot
        .rows
        .iter()
        .find(|row| row.key.session_id == "local-plain")
        .expect("the plain row");
    assert_eq!(
        plain.context.last_reply.as_deref(),
        Some("ran\u{241b}[2J the tests"),
        "a reply without a credential is kept as before"
    );
}
