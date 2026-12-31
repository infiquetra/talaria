//! Polled row rules, membership, order, and profile status.

use talaria_core::attention::{AlertKind, NeedSummary};
use talaria_core::fleet::{
    CallError, FleetEffect, FleetInput, FleetRegistry, LiveItem, LiveStatus, NeedSlot, Outcome,
    PickerFields, PolledApproval, ProfileStatus, RosterRow, RowKey, RowState, SubagentCounts,
    SubagentRoster, SubscribedNeed, SubscribedTurn, SubscribedView, update,
};

fn key(profile: &str, session: &str) -> RowKey {
    RowKey {
        profile: profile.into(),
        session_id: session.into(),
    }
}

fn fixture(session: &str) -> RowKey {
    key("fixture", session)
}

fn roster(session: &str, running: bool, count: u64) -> RosterRow {
    RosterRow {
        picker: Default::default(),
        session_id: session.into(),
        title: String::new(),
        source: Some("tui".into()),
        started_at: Some(1_700_000_000.0),
        message_count: count,
        running,
        model: None,
    }
}

fn live(session: &str, status: LiveStatus, count: u64) -> LiveItem {
    LiveItem {
        session_id: session.into(),
        status,
        last_active: Some(1_700_000_010.0),
        turn_started_at: None,
        message_count: count,
        model: None,
        title: String::new(),
    }
}

fn names(effects: &[FleetEffect]) -> Vec<&str> {
    effects
        .iter()
        .map(|effect| match effect {
            FleetEffect::FetchApprovals { .. } => "fetch",
            FleetEffect::ProbeOutcome { .. } => "probe",
            FleetEffect::Attention { kind, .. } => match kind {
                AlertKind::NeedsYou => "needs",
                AlertKind::Done => "done",
                AlertKind::Failed => "failed",
            },
            FleetEffect::Diagnostic(_) => "diagnostic",
        })
        .collect()
}

fn probe_id(effects: &[FleetEffect]) -> u64 {
    effects
        .iter()
        .find_map(|effect| match effect {
            FleetEffect::ProbeOutcome { probe_id, .. } => Some(*probe_id),
            _ => None,
        })
        .expect("outcome probe")
}

fn list(reg: &mut FleetRegistry, session: &str) {
    let _ = update(
        reg,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 1,
            rows: vec![roster(session, true, 4)],
            malformed: 0,
            at: 10.0,
        },
    );
}

fn view_running() -> SubscribedView {
    SubscribedView {
        turn: SubscribedTurn::Running {
            started_at: Some(10.0),
        },
        needs: Vec::new(),
        activity: None,
        cost_usd: None,
        model: None,
        title: None,
    }
}

#[test]
fn unsubscribed_state_table() {
    let mut reg = FleetRegistry::new();
    list(&mut reg, "s1");
    let cases = [
        (LiveStatus::Waiting, RowState::Working, true),
        (LiveStatus::Working, RowState::Working, false),
        (LiveStatus::Starting, RowState::Working, false),
        (LiveStatus::Other("paused".into()), RowState::Working, false),
    ];
    for (index, (status, state, fetches)) in cases.into_iter().enumerate() {
        let mut one = FleetRegistry::new();
        list(&mut one, "s1");
        let effects = update(
            &mut one,
            FleetInput::Liveness {
                profile: "fixture".into(),
                request: 2 + index as u64,
                items: vec![live("s1", status, 4)],
                malformed: 0,
                at: 11.0,
            },
        );
        assert_eq!(one.row(&fixture("s1")).expect("row").state, state);
        assert_eq!(names(&effects).contains(&"fetch"), fetches);
    }
    let mut idle_after = FleetRegistry::new();
    list(&mut idle_after, "s1");
    let _ = update(
        &mut idle_after,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: vec![live("s1", LiveStatus::Working, 4)],
            malformed: 0,
            at: 11.0,
        },
    );
    let probed = update(
        &mut idle_after,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 3,
            items: vec![live("s1", LiveStatus::Idle, 4)],
            malformed: 0,
            at: 12.0,
        },
    );
    assert_eq!(names(&probed), vec!["probe"]);
    let _ = reg;
}

#[test]
fn older_outcome_probe_cannot_settle_a_newer_turn() {
    for (old_outcome, new_outcome, new_state) in [
        (Outcome::Failed, Outcome::Completed, RowState::Done),
        (Outcome::Completed, Outcome::Failed, RowState::Failed),
    ] {
        let mut reg = FleetRegistry::new();
        list(&mut reg, "s1");
        let mut probes = Vec::new();
        for (request, status) in [
            (2, LiveStatus::Working),
            (3, LiveStatus::Idle),
            (4, LiveStatus::Working),
            (5, LiveStatus::Idle),
        ] {
            let effects = update(
                &mut reg,
                FleetInput::Liveness {
                    profile: "fixture".into(),
                    request,
                    items: vec![live("s1", status, request)],
                    malformed: 0,
                    at: request as f64,
                },
            );
            if request == 3 || request == 5 {
                assert_eq!(names(&effects), vec!["probe"]);
                probes.push(probe_id(&effects));
            }
        }
        assert_ne!(probes[0], probes[1]);
        update(
            &mut reg,
            FleetInput::OutcomeProbed {
                key: fixture("s1"),
                probe_id: probes[0],
                outcome: old_outcome,
                found_complete: true,
                at: 6.0,
            },
        );
        assert_eq!(reg.row(&fixture("s1")).unwrap().outcome, None);
        update(
            &mut reg,
            FleetInput::OutcomeProbed {
                key: fixture("s1"),
                probe_id: probes[1],
                outcome: new_outcome,
                found_complete: true,
                at: 7.0,
            },
        );
        assert_eq!(reg.row(&fixture("s1")).unwrap().state, new_state);
    }
}

#[test]
fn outcome_probe_ids_survive_row_removal_and_reappearance() {
    let mut reg = FleetRegistry::new();
    list(&mut reg, "s1");
    let status = |request, state| FleetInput::Liveness {
        profile: "fixture".into(),
        request,
        items: vec![live("s1", state, request)],
        malformed: 0,
        at: request as f64,
    };
    update(&mut reg, status(2, LiveStatus::Working));
    let old = probe_id(&update(&mut reg, status(3, LiveStatus::Idle)));
    for request in [4, 5] {
        update(
            &mut reg,
            FleetInput::Roster {
                profile: "fixture".into(),
                request,
                rows: vec![],
                malformed: 0,
                at: request as f64,
            },
        );
    }
    assert!(reg.row(&fixture("s1")).is_none());
    update(
        &mut reg,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 6,
            rows: vec![roster("s1", true, 6)],
            malformed: 0,
            at: 6.0,
        },
    );
    update(&mut reg, status(7, LiveStatus::Working));
    let new = probe_id(&update(&mut reg, status(8, LiveStatus::Idle)));
    assert_ne!(old, new);
    update(
        &mut reg,
        FleetInput::OutcomeProbed {
            key: fixture("s1"),
            probe_id: old,
            outcome: Outcome::Failed,
            found_complete: true,
            at: 9.0,
        },
    );
    assert_eq!(reg.row(&fixture("s1")).unwrap().outcome, None);
    update(
        &mut reg,
        FleetInput::OutcomeProbed {
            key: fixture("s1"),
            probe_id: new,
            outcome: Outcome::Completed,
            found_complete: true,
            at: 10.0,
        },
    );
    assert_eq!(reg.row(&fixture("s1")).unwrap().state, RowState::Done);
}

#[test]
fn missed_turn_detected_by_message_count() {
    let mut reg = FleetRegistry::new();
    list(&mut reg, "s1");
    let _ = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: vec![live("s1", LiveStatus::Idle, 4)],
            malformed: 0,
            at: 11.0,
        },
    );
    let before = reg.version();
    let probed = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 3,
            items: vec![live("s1", LiveStatus::Idle, 6)],
            malformed: 0,
            at: 12.0,
        },
    );
    assert_eq!(names(&probed), vec!["probe"]);
    let done = update(
        &mut reg,
        FleetInput::OutcomeProbed {
            key: fixture("s1"),
            probe_id: probe_id(&probed),
            outcome: Outcome::Completed,
            found_complete: true,
            at: 13.0,
        },
    );
    assert_eq!(reg.row(&fixture("s1")).expect("row").state, RowState::Done);
    assert!(names(&done).contains(&"done"));

    let mut silent = FleetRegistry::new();
    list(&mut silent, "s1");
    let _ = update(
        &mut silent,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: vec![live("s1", LiveStatus::Idle, 4)],
            malformed: 0,
            at: 11.0,
        },
    );
    let version = silent.version();
    let pending = update(
        &mut silent,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 3,
            items: vec![live("s1", LiveStatus::Idle, 6)],
            malformed: 0,
            at: 12.0,
        },
    );
    let effects = update(
        &mut silent,
        FleetInput::OutcomeProbed {
            key: fixture("s1"),
            probe_id: probe_id(&pending),
            outcome: Outcome::Unknown,
            found_complete: false,
            at: 13.0,
        },
    );
    assert!(effects.is_empty());
    assert_eq!(
        silent.row(&fixture("s1")).expect("row").state,
        RowState::Idle
    );
    assert_eq!(silent.version(), version);
    let _ = before;
}

#[test]
fn failed_liveness_keeps_state_and_vanished_turn_is_done() {
    let mut reg = FleetRegistry::new();
    list(&mut reg, "s1");
    let _ = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: vec![live("s1", LiveStatus::Waiting, 4)],
            malformed: 0,
            at: 11.0,
        },
    );
    let _ = update(
        &mut reg,
        FleetInput::Approvals {
            key: fixture("s1"),
            request: 3,
            approvals: vec![PolledApproval {
                prompt_id: Some("a1b2".into()),
                command: Some("rm -rf ./talaria-fleet-probe".into()),
                description: None,
                choices: vec!["deny".into()],
            }],
            at: 12.0,
        },
    );
    let failed = update(
        &mut reg,
        FleetInput::LivenessFailed {
            profile: "fixture".into(),
            request: 4,
            error: CallError::NoReply,
            at: 13.0,
        },
    );
    assert_eq!(
        reg.row(&fixture("s1")).expect("row").state,
        RowState::NeedsYou
    );
    assert_eq!(reg.queue().len(), 1);
    assert!(reg.row(&fixture("s1")).expect("row").stale);
    assert!(failed.is_empty() || !names(&failed).contains(&"probe"));

    let mut gone = FleetRegistry::new();
    list(&mut gone, "s1");
    let _ = update(
        &mut gone,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: vec![live("s1", LiveStatus::Working, 4)],
            malformed: 0,
            at: 11.0,
        },
    );
    let effects = update(
        &mut gone,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 3,
            items: Vec::new(),
            malformed: 0,
            at: 12.0,
        },
    );
    let row = gone.row(&fixture("s1")).expect("row");
    assert_eq!(row.state, RowState::Done);
    assert_eq!(row.outcome, Some(Outcome::Unknown));
    assert!(names(&effects).contains(&"done"));
    assert!(!names(&effects).contains(&"probe"));
    assert!(!names(&effects).contains(&"fetch"));
}

#[test]
fn subscribed_view_overrides_polled_status() {
    let mut reg = FleetRegistry::new();
    list(&mut reg, "s1");
    let _ = update(
        &mut reg,
        FleetInput::Subscribed {
            key: fixture("s1"),
            view: SubscribedView {
                turn: SubscribedTurn::Running {
                    started_at: Some(10.0),
                },
                needs: vec![SubscribedNeed {
                    slot: NeedSlot::Prompt("a1b2".into()),
                    summary: NeedSummary::Question("which file".into()),
                    choices: Vec::new(),
                    execution_generation: Some(1),
                    timeout_s: None,
                }],
                activity: Some("reading".into()),
                cost_usd: Some(0.01),
                model: Some("minimax-m3.1-flash".into()),
                title: Some("notes".into()),
            },
            at: 11.0,
        },
    );
    assert_eq!(
        reg.row(&fixture("s1")).expect("row").state,
        RowState::NeedsYou
    );
    let waiting = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: vec![live("s1", LiveStatus::Waiting, 9)],
            malformed: 0,
            at: 12.0,
        },
    );
    assert!(!names(&waiting).contains(&"fetch"));
    assert!(!names(&waiting).contains(&"probe"));
    assert_eq!(reg.queue().len(), 1);
    let idle = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 3,
            items: vec![live("s1", LiveStatus::Idle, 9)],
            malformed: 0,
            at: 13.0,
        },
    );
    assert!(idle.is_empty());
    assert_eq!(
        reg.row(&fixture("s1")).expect("row").state,
        RowState::NeedsYou
    );

    let _ = update(
        &mut reg,
        FleetInput::Foreground {
            key: Some(fixture("s1")),
            at: 14.0,
        },
    );
    let _ = update(
        &mut reg,
        FleetInput::Subscribed {
            key: fixture("s1"),
            view: SubscribedView {
                turn: SubscribedTurn::Finished(Outcome::Completed),
                needs: Vec::new(),
                activity: None,
                cost_usd: None,
                model: None,
                title: None,
            },
            at: 15.0,
        },
    );
    assert_eq!(reg.row(&fixture("s1")).expect("row").state, RowState::Idle);
}

#[test]
fn stale_replies_are_dropped() {
    let mut reg = FleetRegistry::new();
    let first = update(
        &mut reg,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 5,
            rows: vec![roster("s1", true, 1)],
            malformed: 0,
            at: 10.0,
        },
    );
    assert_eq!(reg.rows().len(), 1);
    let version = reg.version();
    let stale = update(
        &mut reg,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 4,
            rows: vec![roster("s2", true, 1)],
            malformed: 0,
            at: 11.0,
        },
    );
    assert!(stale.is_empty());
    assert_eq!(reg.version(), version);
    assert!(reg.row(&fixture("s2")).is_none());
    let _ = first;
}

#[test]
fn liveness_before_roster_is_kept() {
    let mut reg = FleetRegistry::new();
    let _ = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 1,
            items: vec![live("s1", LiveStatus::Waiting, 4)],
            malformed: 0,
            at: 10.0,
        },
    );
    assert!(reg.rows().is_empty());
    let effects = update(
        &mut reg,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 2,
            rows: vec![roster("s1", true, 4)],
            malformed: 0,
            at: 11.0,
        },
    );
    let row = reg.row(&fixture("s1")).expect("row");
    assert_eq!(row.state, RowState::Working);
    assert!(reg.queue().is_empty());
    assert!(names(&effects).contains(&"fetch"));
    let _ = update(
        &mut reg,
        FleetInput::Approvals {
            key: fixture("s1"),
            request: 3,
            approvals: vec![PolledApproval {
                prompt_id: Some("a1b2".into()),
                command: Some("rm -rf ./talaria-fleet-probe".into()),
                description: None,
                choices: vec!["deny".into()],
            }],
            at: 12.0,
        },
    );
    assert_eq!(
        reg.row(&fixture("s1")).expect("row").state,
        RowState::NeedsYou
    );
}

#[test]
fn waiting_session_outside_the_list_gets_a_row() {
    let mut reg = FleetRegistry::new();
    let _ = update(
        &mut reg,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 1,
            rows: vec![roster("listed", true, 1)],
            malformed: 0,
            at: 10.0,
        },
    );
    let effects = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: vec![
                live("listed", LiveStatus::Idle, 1),
                live("hidden", LiveStatus::Waiting, 2),
            ],
            malformed: 0,
            at: 11.0,
        },
    );
    let hidden = reg.row(&fixture("hidden")).expect("unlisted");
    assert!(hidden.unlisted);
    assert!(names(&effects).contains(&"fetch"));
    let opened = update(
        &mut reg,
        FleetInput::Approvals {
            key: fixture("hidden"),
            request: 3,
            approvals: vec![PolledApproval {
                prompt_id: Some("a1b2".into()),
                command: Some("rm -rf ./talaria-fleet-probe".into()),
                description: None,
                choices: vec!["deny".into()],
            }],
            at: 12.0,
        },
    );
    assert!(names(&opened).contains(&"needs"));
    let probed = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 4,
            items: vec![live("hidden", LiveStatus::Idle, 3)],
            malformed: 0,
            at: 13.0,
        },
    );
    assert!(reg.queue().is_empty());
    assert!(names(&probed).contains(&"probe"));
    let done = update(
        &mut reg,
        FleetInput::OutcomeProbed {
            key: fixture("hidden"),
            probe_id: probe_id(&probed),
            outcome: Outcome::Completed,
            found_complete: true,
            at: 14.0,
        },
    );
    let row = reg
        .row(&fixture("hidden"))
        .expect("still listed until acknowledged");
    assert_eq!(row.state, RowState::Done);
    assert!(row.unlisted);
    assert!(names(&done).contains(&"done"));
    let _ = update(
        &mut reg,
        FleetInput::Acknowledge {
            key: fixture("hidden"),
            at: 15.0,
        },
    );
    assert!(reg.row(&fixture("hidden")).is_none());

    let mut working = FleetRegistry::new();
    let _ = update(
        &mut working,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 1,
            items: vec![live("past", LiveStatus::Waiting, 1)],
            malformed: 0,
            at: 10.0,
        },
    );
    let _ = update(
        &mut working,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: vec![live("past", LiveStatus::Working, 2)],
            malformed: 0,
            at: 11.0,
        },
    );
    assert_eq!(
        working.row(&fixture("past")).expect("row").state,
        RowState::Working
    );
}

#[test]
fn rows_leave_after_two_rosters_and_gone_rows_wait() {
    let mut reg = FleetRegistry::new();
    let _ = update(
        &mut reg,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 1,
            rows: vec![roster("s1", true, 1), roster("s2", false, 1)],
            malformed: 0,
            at: 10.0,
        },
    );
    let _ = update(
        &mut reg,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 2,
            rows: vec![roster("s2", false, 1)],
            malformed: 0,
            at: 11.0,
        },
    );
    assert!(reg.row(&fixture("s1")).is_some());
    let _ = update(
        &mut reg,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 3,
            rows: vec![roster("s2", false, 1)],
            malformed: 0,
            at: 12.0,
        },
    );
    assert!(reg.row(&fixture("s1")).is_none());

    let mut held = FleetRegistry::new();
    list(&mut held, "s1");
    let _ = update(
        &mut held,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: vec![live("s1", LiveStatus::Working, 1)],
            malformed: 0,
            at: 11.0,
        },
    );
    let _ = update(
        &mut held,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 3,
            items: Vec::new(),
            malformed: 0,
            at: 12.0,
        },
    );
    let _ = update(
        &mut held,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 4,
            rows: Vec::new(),
            malformed: 0,
            at: 13.0,
        },
    );
    let _ = update(
        &mut held,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 5,
            rows: Vec::new(),
            malformed: 0,
            at: 14.0,
        },
    );
    let row = held.row(&fixture("s1")).expect("gone row stays");
    assert!(row.gone);
    assert_eq!(row.state, RowState::Done);

    let mut cap = FleetRegistry::new();
    let many: Vec<RosterRow> = (0..51)
        .map(|index| roster(&format!("g{index}"), true, 1))
        .collect();
    let _ = update(
        &mut cap,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 1,
            rows: many,
            malformed: 0,
            at: 10.0,
        },
    );
    for index in 0..51 {
        let _ = update(
            &mut cap,
            FleetInput::Liveness {
                profile: "fixture".into(),
                request: 2 + index,
                items: vec![live(&format!("g{index}"), LiveStatus::Working, 1)],
                malformed: 0,
                at: 11.0,
            },
        );
        let _ = update(
            &mut cap,
            FleetInput::Liveness {
                profile: "fixture".into(),
                request: 100 + index,
                items: Vec::new(),
                malformed: 0,
                at: 12.0,
            },
        );
    }
    let _ = update(
        &mut cap,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 200,
            rows: Vec::new(),
            malformed: 0,
            at: 13.0,
        },
    );
    let _ = update(
        &mut cap,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 201,
            rows: Vec::new(),
            malformed: 0,
            at: 14.0,
        },
    );
    let gone = cap.rows().iter().filter(|row| row.gone).count();
    assert!(gone <= 50);
}

#[test]
fn done_acknowledge_and_new_turn() {
    let mut reg = FleetRegistry::new();
    list(&mut reg, "s1");
    let _ = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: vec![live("s1", LiveStatus::Working, 1)],
            malformed: 0,
            at: 11.0,
        },
    );
    let _ = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 3,
            items: Vec::new(),
            malformed: 0,
            at: 12.0,
        },
    );
    let _ = update(
        &mut reg,
        FleetInput::Acknowledge {
            key: fixture("s1"),
            at: 13.0,
        },
    );
    assert_eq!(reg.row(&fixture("s1")).expect("row").state, RowState::Idle);
    let _ = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 4,
            items: vec![live("s1", LiveStatus::Working, 2)],
            malformed: 0,
            at: 14.0,
        },
    );
    assert_eq!(
        reg.row(&fixture("s1")).expect("row").state,
        RowState::Working
    );
}

#[test]
fn attention_once_per_episode() {
    let mut reg = FleetRegistry::new();
    list(&mut reg, "s1");
    let first = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: vec![live("s1", LiveStatus::Waiting, 1)],
            malformed: 0,
            at: 11.0,
        },
    );
    assert!(!names(&first).contains(&"needs"));
    let opened = update(
        &mut reg,
        FleetInput::Approvals {
            key: fixture("s1"),
            request: 3,
            approvals: vec![PolledApproval {
                prompt_id: Some("a1b2".into()),
                command: Some("ls".into()),
                description: None,
                choices: vec!["once".into()],
            }],
            at: 12.0,
        },
    );
    assert_eq!(
        names(&opened)
            .iter()
            .filter(|name| **name == "needs")
            .count(),
        1
    );
    let again = update(
        &mut reg,
        FleetInput::Approvals {
            key: fixture("s1"),
            request: 4,
            approvals: vec![PolledApproval {
                prompt_id: Some("a1b2".into()),
                command: Some("ls -l".into()),
                description: None,
                choices: vec!["once".into()],
            }],
            at: 13.0,
        },
    );
    assert!(!names(&again).contains(&"needs"));
    let _ = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 5,
            items: vec![live("s1", LiveStatus::Idle, 1)],
            malformed: 0,
            at: 14.0,
        },
    );
    let second = update(
        &mut reg,
        FleetInput::Approvals {
            key: fixture("s1"),
            request: 6,
            approvals: vec![PolledApproval {
                prompt_id: Some("b2".into()),
                command: Some("pwd".into()),
                description: None,
                choices: vec!["once".into()],
            }],
            at: 16.0,
        },
    );
    let _ = second;
}

#[test]
fn identical_poll_changes_nothing() {
    let mut reg = FleetRegistry::new();
    list(&mut reg, "s1");
    let input = FleetInput::Liveness {
        profile: "fixture".into(),
        request: 2,
        items: vec![live("s1", LiveStatus::Idle, 4)],
        malformed: 0,
        at: 11.0,
    };
    let _ = update(&mut reg, input.clone());
    let version = reg.version();
    let effects = update(&mut reg, input);
    assert!(effects.is_empty());
    assert_eq!(reg.version(), version);
}

#[test]
fn profile_status_transitions() {
    let errors = [
        (CallError::NoReply, "no reply"),
        (
            CallError::ProfileMismatch,
            "no longer served by the gateway",
        ),
        (CallError::StorageUnavailable, "Hermes storage busy"),
        (CallError::UnknownMethod, "unknown method"),
        (CallError::NotFound, "not_found"),
        (
            CallError::Refused("permission_denied".into()),
            "permission_denied",
        ),
        (
            CallError::Refused("runtime_retired".into()),
            "runtime_retired",
        ),
    ];
    for (index, (error, reason)) in errors.into_iter().enumerate() {
        let mut reg = FleetRegistry::new();
        list(&mut reg, "s1");
        let _ = update(
            &mut reg,
            FleetInput::RosterFailed {
                profile: "fixture".into(),
                request: 2 + index as u64,
                error,
                at: 11.0,
            },
        );
        match reg.profiles().iter().find(|(name, _)| *name == "fixture") {
            Some((_, ProfileStatus::Failed { reason: got })) => assert_eq!(got, reason),
            other => panic!("profile status {other:?}"),
        }
        assert!(reg.row(&fixture("s1")).expect("kept").stale);
    }
    let mut parked = FleetRegistry::new();
    let _ = update(
        &mut parked,
        FleetInput::Profiles {
            served: vec!["fixture".into()],
            parked: vec![("fixture-1".into(), "draining".into())],
            in_scope: vec!["fixture".into()],
            at: 10.0,
        },
    );
    assert!(matches!(
        parked.profiles().iter().find(|(name, _)| *name == "fixture-1"),
        Some((_, ProfileStatus::Parked { reason })) if reason == "draining"
    ));
    let mut truncated = FleetRegistry::new();
    let rows: Vec<RosterRow> = (0..200)
        .map(|index| roster(&format!("n{index}"), false, 1))
        .collect();
    let _ = update(
        &mut truncated,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 1,
            rows,
            malformed: 0,
            at: 10.0,
        },
    );
    assert!(matches!(
        truncated
            .profiles()
            .iter()
            .find(|(name, _)| *name == "fixture"),
        Some((_, ProfileStatus::Listed { truncated: true }))
    ));
}

#[test]
fn connection_lost_marks_stale() {
    let mut reg = FleetRegistry::new();
    list(&mut reg, "s1");
    let _ = update(&mut reg, FleetInput::ConnectionLost { at: 11.0 });
    assert!(reg.row(&fixture("s1")).expect("kept").stale);
    let _ = update(
        &mut reg,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 2,
            rows: vec![roster("s1", true, 1)],
            malformed: 0,
            at: 12.0,
        },
    );
    assert!(!reg.row(&fixture("s1")).expect("refreshed").stale);
}

#[test]
fn foreground_items_flagged_and_not_counted() {
    let mut reg = FleetRegistry::new();
    list(&mut reg, "s1");
    let _ = update(
        &mut reg,
        FleetInput::Foreground {
            key: Some(fixture("s1")),
            at: 11.0,
        },
    );
    let _ = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: vec![live("s1", LiveStatus::Working, 1)],
            malformed: 0,
            at: 12.0,
        },
    );
    let effects = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 3,
            items: vec![live("s1", LiveStatus::Idle, 1)],
            malformed: 0,
            at: 13.0,
        },
    );
    assert_eq!(reg.row(&fixture("s1")).expect("row").state, RowState::Idle);
    assert!(!names(&effects).contains(&"probe"));
    assert!(
        !names(&effects)
            .iter()
            .any(|name| matches!(*name, "done" | "failed"))
    );
    let _ = update(
        &mut reg,
        FleetInput::Subscribed {
            key: fixture("s1"),
            view: view_running(),
            at: 14.0,
        },
    );
    let after = update(
        &mut reg,
        FleetInput::Subscribed {
            key: fixture("s1"),
            view: SubscribedView {
                turn: SubscribedTurn::Finished(Outcome::Failed),
                needs: Vec::new(),
                activity: None,
                cost_usd: None,
                model: None,
                title: None,
            },
            at: 15.0,
        },
    );
    assert_eq!(reg.row(&fixture("s1")).expect("row").state, RowState::Idle);
    assert!(!names(&after).contains(&"failed"));
    let mut done = FleetRegistry::new();
    list(&mut done, "s1");
    let _ = update(
        &mut done,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: Vec::new(),
            malformed: 0,
            at: 11.0,
        },
    );
    let _ = update(
        &mut done,
        FleetInput::Foreground {
            key: Some(fixture("s1")),
            at: 12.0,
        },
    );
    assert_eq!(done.row(&fixture("s1")).expect("row").state, RowState::Idle);
    assert_eq!(done.counts().needs_you, 0);
    assert!(done.row(&fixture("s1")).expect("row").foreground);
}

#[test]
fn canonical_row_order() {
    let mut reg = FleetRegistry::new();
    let _ = update(
        &mut reg,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 1,
            rows: vec![roster("b", false, 1), roster("a", true, 1)],
            malformed: 0,
            at: 10.0,
        },
    );
    let _ = update(
        &mut reg,
        FleetInput::Roster {
            profile: "fixture-1".into(),
            request: 2,
            rows: vec![roster("a", false, 1)],
            malformed: 0,
            at: 10.0,
        },
    );
    let _ = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 3,
            items: vec![
                live("a", LiveStatus::Working, 1),
                live("b", LiveStatus::Idle, 1),
            ],
            malformed: 0,
            at: 11.0,
        },
    );
    let ids: Vec<String> = reg
        .rows()
        .iter()
        .map(|row| format!("{}:{}", row.key.profile, row.key.session_id))
        .collect();
    assert_eq!(
        ids.first().map(String::as_str),
        Some("fixture:a"),
        "{ids:?}"
    );
    let states: Vec<RowState> = reg.rows().iter().map(|row| row.state).collect();
    let mut rank = 0;
    for state in states {
        let next = match state {
            RowState::NeedsYou => 0,
            RowState::Working => 1,
            RowState::Failed => 2,
            RowState::Done => 3,
            RowState::Idle => 4,
        };
        assert!(next >= rank);
        rank = next;
    }
}

/// Seconds since 1970, after the `last_active` that [`live`] reports.
const RESTING_AT: f64 = 1_700_000_100.0;

/// List one resting session, then read it idle: the reply a one-shot list sees first.
fn rest(reg: &mut FleetRegistry, session: &str, count: u64) -> Vec<FleetEffect> {
    let _ = update(
        reg,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 1,
            rows: vec![roster(session, false, count)],
            malformed: 0,
            at: RESTING_AT,
        },
    );
    update(
        reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: vec![live(session, LiveStatus::Idle, count)],
            malformed: 0,
            at: RESTING_AT,
        },
    )
}

#[test]
fn first_sight_idle_is_probed_only_when_asked() {
    let mut long_lived = FleetRegistry::new();
    let effects = rest(&mut long_lived, "s1", 4);
    assert!(
        !names(&effects).contains(&"probe"),
        "a long-lived registry does not probe a session first seen at rest"
    );
    let row = long_lived.row(&fixture("s1")).expect("row");
    assert_eq!((row.state, row.outcome), (RowState::Idle, None));

    let mut one_shot = FleetRegistry::new().with_first_sight_outcomes();
    let effects = rest(&mut one_shot, "s1", 4);
    assert_eq!(names(&effects), vec!["probe"]);
    let row = one_shot.row(&fixture("s1")).expect("row");
    assert_eq!((row.state, row.outcome), (RowState::Idle, None));
    let again = update(
        &mut one_shot,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 3,
            items: vec![live("s1", LiveStatus::Idle, 4)],
            malformed: 0,
            at: RESTING_AT + 1.0,
        },
    );
    assert!(
        !names(&again).contains(&"probe"),
        "one session is probed once on first sight"
    );

    let mut empty = FleetRegistry::new().with_first_sight_outcomes();
    assert!(
        !names(&rest(&mut empty, "s1", 0)).contains(&"probe"),
        "a session with no messages has no turn to probe"
    );

    let mut working = FleetRegistry::new().with_first_sight_outcomes();
    let _ = update(
        &mut working,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 1,
            rows: vec![roster("s1", true, 4)],
            malformed: 0,
            at: RESTING_AT,
        },
    );
    let effects = update(
        &mut working,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 2,
            items: vec![live("s1", LiveStatus::Working, 4)],
            malformed: 0,
            at: RESTING_AT,
        },
    );
    assert!(
        !names(&effects).contains(&"probe"),
        "a working session first seen is not probed"
    );
}

#[test]
fn first_sight_probe_sets_the_outcome_without_an_alert() {
    for (outcome, state) in [
        (Outcome::Completed, RowState::Done),
        (Outcome::Failed, RowState::Failed),
    ] {
        let mut reg = FleetRegistry::new().with_first_sight_outcomes();
        let probe = probe_id(&rest(&mut reg, "s1", 4));
        let since = reg.row(&fixture("s1")).expect("row").state_since;
        assert_eq!(since, 1_700_000_010.0, "idle since Hermes's last activity");
        let effects = update(
            &mut reg,
            FleetInput::OutcomeProbed {
                key: fixture("s1"),
                probe_id: probe,
                outcome,
                found_complete: true,
                at: RESTING_AT + 5.0,
            },
        );
        assert!(
            names(&effects).is_empty(),
            "a turn that finished before the listing raises no alert: {:?}",
            names(&effects)
        );
        let row = reg.row(&fixture("s1")).expect("row");
        assert_eq!((row.state, row.outcome), (state, Some(outcome)));
        assert_eq!(row.state_since, since, "the finish time stays Hermes's own");
    }

    let mut reg = FleetRegistry::new().with_first_sight_outcomes();
    let probe = probe_id(&rest(&mut reg, "s1", 4));
    let effects = update(
        &mut reg,
        FleetInput::OutcomeProbed {
            key: fixture("s1"),
            probe_id: probe,
            outcome: Outcome::Unknown,
            found_complete: false,
            at: RESTING_AT + 5.0,
        },
    );
    assert!(names(&effects).is_empty());
    let row = reg.row(&fixture("s1")).expect("row");
    assert_eq!(
        (row.state, row.outcome),
        (RowState::Idle, None),
        "a probe that finds no completion leaves the row idle and unknown"
    );
}

#[test]
fn first_sight_probe_follows_a_kept_liveness_item() {
    for (asked, probes) in [(false, false), (true, true)] {
        let mut reg = if asked {
            FleetRegistry::new().with_first_sight_outcomes()
        } else {
            FleetRegistry::new()
        };
        let _ = update(
            &mut reg,
            FleetInput::Liveness {
                profile: "fixture".into(),
                request: 1,
                items: vec![live("s1", LiveStatus::Idle, 4)],
                malformed: 0,
                at: RESTING_AT,
            },
        );
        assert!(reg.rows().is_empty());
        let effects = update(
            &mut reg,
            FleetInput::Roster {
                profile: "fixture".into(),
                request: 2,
                rows: vec![roster("s1", false, 4)],
                malformed: 0,
                at: RESTING_AT,
            },
        );
        assert_eq!(names(&effects).contains(&"probe"), probes);
        if probes {
            let _ = update(
                &mut reg,
                FleetInput::OutcomeProbed {
                    key: fixture("s1"),
                    probe_id: probe_id(&effects),
                    outcome: Outcome::Completed,
                    found_complete: true,
                    at: RESTING_AT + 5.0,
                },
            );
            let row = reg.row(&fixture("s1")).expect("row");
            assert_eq!(
                (row.state, row.outcome),
                (RowState::Done, Some(Outcome::Completed))
            );
        }
    }
}

#[test]
fn first_sight_probe_is_asked_again_after_the_connection_drops() {
    let mut reg = FleetRegistry::new().with_first_sight_outcomes();
    let old = probe_id(&rest(&mut reg, "s1", 4));
    let _ = update(
        &mut reg,
        FleetInput::ConnectionLost {
            at: RESTING_AT + 1.0,
        },
    );
    let _ = update(
        &mut reg,
        FleetInput::Roster {
            profile: "fixture".into(),
            request: 3,
            rows: vec![roster("s1", false, 4)],
            malformed: 0,
            at: RESTING_AT + 2.0,
        },
    );
    let effects = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 4,
            items: vec![live("s1", LiveStatus::Idle, 4)],
            malformed: 0,
            at: RESTING_AT + 2.0,
        },
    );
    assert_eq!(
        names(&effects),
        vec!["probe"],
        "the new connection asks again"
    );
    let new = probe_id(&effects);
    assert_ne!(old, new);
    let _ = update(
        &mut reg,
        FleetInput::OutcomeProbed {
            key: fixture("s1"),
            probe_id: old,
            outcome: Outcome::Completed,
            found_complete: true,
            at: RESTING_AT + 3.0,
        },
    );
    assert_eq!(
        reg.row(&fixture("s1")).expect("row").outcome,
        None,
        "the old connection's answer is ignored"
    );
    let _ = update(
        &mut reg,
        FleetInput::OutcomeProbed {
            key: fixture("s1"),
            probe_id: new,
            outcome: Outcome::Completed,
            found_complete: true,
            at: RESTING_AT + 3.0,
        },
    );
    let row = reg.row(&fixture("s1")).expect("row");
    assert_eq!(
        (row.state, row.outcome),
        (RowState::Done, Some(Outcome::Completed))
    );
}

fn placed(session: &str, cwd: &str, active: f64) -> RosterRow {
    RosterRow {
        picker: PickerFields {
            cwd: Some(cwd.into()),
            git_branch: Some("main".into()),
            last_active_at: Some(active),
            last_reply: Some("Tests pass.".into()),
        },
        ..roster(session, true, 4)
    }
}

fn list_rows(reg: &mut FleetRegistry, request: u64, rows: Vec<RosterRow>) -> Vec<FleetEffect> {
    update(
        reg,
        FleetInput::Roster {
            profile: "fixture".into(),
            request,
            rows,
            malformed: 0,
            at: 10.0,
        },
    )
}

fn counts(session: &str, subagents: u64, background: u64) -> SubagentCounts {
    SubagentCounts {
        session_id: session.into(),
        subagents,
        background,
    }
}

fn running(reg: &mut FleetRegistry, request: u64, counts: Vec<SubagentCounts>) -> Vec<FleetEffect> {
    heard(
        reg,
        request,
        SubagentRoster {
            counts,
            ..SubagentRoster::default()
        },
    )
}

fn heard(reg: &mut FleetRegistry, request: u64, roster: SubagentRoster) -> Vec<FleetEffect> {
    update(
        reg,
        FleetInput::Subagents {
            profile: "fixture".into(),
            request,
            roster,
            at: 11.0,
        },
    )
}

fn children(reg: &FleetRegistry, session: &str) -> (Option<u64>, Option<u64>) {
    let row = reg.row(&fixture(session)).expect("the row");
    (row.context.subagents, row.context.background)
}

#[test]
fn listed_folder_branch_activity_and_reply_reach_the_row() {
    let mut reg = FleetRegistry::new()
        .with_quiet_after(Some(600.0))
        .with_user_home(Some("/home/fixture".into()));
    list_rows(
        &mut reg,
        1,
        vec![
            placed("s1", "/home/fixture/work/talaria", 1_000.0),
            roster("s2", true, 1),
        ],
    );
    let row = reg.row(&fixture("s1")).expect("the placed row");
    assert_eq!(
        row.context.cwd.as_deref(),
        Some("/home/fixture/work/talaria")
    );
    assert_eq!(row.context.folder.as_deref(), Some("~/work/talaria"));
    assert_eq!(row.context.git_branch.as_deref(), Some("main"));
    assert_eq!(row.context.last_active_at, Some(1_000.0));
    assert_eq!(row.context.last_reply.as_deref(), Some("Tests pass."));
    assert_eq!(row.context.quiet_at, Some(1_600.0));
    assert_eq!(
        row.quiet_since(1_600.0),
        None,
        "a listed row is not working yet"
    );
    assert_eq!(children(&reg, "s1"), (None, None), "no roster has answered");

    // Once the liveness list says the session is working, the wait applies to it.
    let _ = update(
        &mut reg,
        FleetInput::Liveness {
            profile: "fixture".into(),
            request: 1,
            items: vec![live("s1", LiveStatus::Working, 4)],
            malformed: 0,
            at: 11.0,
        },
    );
    let row = reg.row(&fixture("s1")).expect("the working row");
    assert_eq!(row.state, RowState::Working);
    assert_eq!(row.quiet_since(1_599.0), None);
    assert_eq!(row.quiet_since(1_600.0), Some(1_000.0));
    assert_eq!(row.context.folder.as_deref(), Some("~/work/talaria"));

    let bare = reg
        .row(&fixture("s2"))
        .expect("the row without picker fields");
    assert_eq!(bare.context, Default::default());

    // A later list without the fields, as an older gateway sends, clears them.
    list_rows(&mut reg, 2, vec![roster("s1", true, 4)]);
    let row = reg.row(&fixture("s1")).expect("the row");
    assert_eq!(row.context, Default::default());
}

#[test]
fn quiet_wait_of_zero_or_none_turns_the_mark_off() {
    for wait in [
        None,
        Some(0.0),
        Some(-5.0),
        Some(f64::NAN),
        Some(f64::INFINITY),
    ] {
        let mut reg = FleetRegistry::new().with_quiet_after(wait);
        list_rows(&mut reg, 1, vec![placed("s1", "/srv/work", 1_000.0)]);
        let row = reg.row(&fixture("s1")).expect("the row");
        assert_eq!(row.context.quiet_at, None, "wait {wait:?}");
        assert_eq!(row.quiet_since(1.0e12), None, "wait {wait:?}");
        assert_eq!(row.context.folder.as_deref(), Some("/srv/work"));
    }
}

#[test]
fn roster_counts_attach_to_the_matching_row_and_clear_when_a_later_round_omits_it() {
    let mut reg = FleetRegistry::new();
    list_rows(
        &mut reg,
        1,
        vec![roster("s1", true, 4), roster("s2", true, 4)],
    );
    let effects = running(&mut reg, 1, vec![counts("s1", 2, 1), counts("ghost", 9, 9)]);
    assert!(
        effects.is_empty(),
        "counts raise nothing: {:?}",
        names(&effects)
    );
    assert_eq!(children(&reg, "s1"), (Some(2), Some(1)));
    assert_eq!(
        children(&reg, "s2"),
        (Some(0), Some(0)),
        "a roster that answered and left a session out says it has nothing running"
    );
    assert!(reg.row(&fixture("ghost")).is_none(), "counts add no row");

    // A session listed after the roster answered takes its counts from that answer.
    list_rows(
        &mut reg,
        2,
        vec![
            roster("s1", true, 4),
            roster("s2", true, 4),
            roster("s3", true, 1),
        ],
    );
    assert_eq!(children(&reg, "s1"), (Some(2), Some(1)));
    assert_eq!(children(&reg, "s3"), (Some(0), Some(0)));

    // The next round omits s1: its counts clear to zero, and s2 gains one.
    running(&mut reg, 2, vec![counts("s2", 0, 3)]);
    assert_eq!(children(&reg, "s1"), (Some(0), Some(0)));
    assert_eq!(children(&reg, "s2"), (Some(0), Some(3)));

    // An answer older than the newest one is ignored.
    running(&mut reg, 1, vec![counts("s1", 7, 7)]);
    assert_eq!(children(&reg, "s1"), (Some(0), Some(0)));
    assert!(reg.diagnostics().is_empty());
}

#[test]
fn an_unanswered_roster_leaves_counts_absent_and_adds_no_diagnostic() {
    let mut reg = FleetRegistry::new();
    list_rows(&mut reg, 1, vec![roster("s1", true, 4)]);
    running(&mut reg, 1, vec![counts("s1", 2, 1)]);
    assert_eq!(children(&reg, "s1"), (Some(2), Some(1)));

    let effects = update(
        &mut reg,
        FleetInput::SubagentsUnavailable {
            profile: "fixture".into(),
            request: 2,
            at: 12.0,
        },
    );
    assert!(effects.is_empty(), "nothing warns: {:?}", names(&effects));
    assert_eq!(
        children(&reg, "s1"),
        (None, None),
        "counts that can no longer be read are absent, never zero"
    );
    assert!(reg.diagnostics().is_empty(), "{:?}", reg.diagnostics());
    assert_eq!(
        reg.profiles(),
        [("fixture", &ProfileStatus::Listed { truncated: false })],
        "the profile stays listed"
    );

    // A session listed while the roster is unavailable has no counts either.
    list_rows(
        &mut reg,
        2,
        vec![roster("s1", true, 4), roster("s2", true, 1)],
    );
    assert_eq!(children(&reg, "s2"), (None, None));

    // When the roster answers again the counts come back.
    running(&mut reg, 3, vec![counts("s2", 1, 0)]);
    assert_eq!(children(&reg, "s1"), (Some(0), Some(0)));
    assert_eq!(children(&reg, "s2"), (Some(1), Some(0)));
}

#[test]
fn a_session_named_by_an_unreadable_entry_has_no_counts_while_its_sibling_keeps_them() {
    let mut reg = FleetRegistry::new();
    list_rows(
        &mut reg,
        1,
        vec![
            roster("bad", true, 4),
            roster("good", true, 4),
            roster("left-out", true, 4),
        ],
    );
    let effects = heard(
        &mut reg,
        1,
        SubagentRoster {
            counts: vec![counts("good", 1, 2)],
            unreadable: vec!["bad".into()],
            unnamed: false,
        },
    );
    assert!(effects.is_empty(), "{:?}", names(&effects));
    assert_eq!(
        children(&reg, "bad"),
        (None, None),
        "unreadable counts are unknown, never zero"
    );
    assert_eq!(children(&reg, "good"), (Some(1), Some(2)));
    assert_eq!(
        children(&reg, "left-out"),
        (Some(0), Some(0)),
        "every entry named its session, so the omission is sound"
    );

    // A session listed later is judged by the same reply.
    list_rows(
        &mut reg,
        2,
        vec![
            roster("bad", true, 4),
            roster("good", true, 4),
            roster("left-out", true, 4),
            roster("late", true, 1),
        ],
    );
    assert_eq!(children(&reg, "bad"), (None, None));
    assert_eq!(children(&reg, "late"), (Some(0), Some(0)));

    // The same session read and unreadable in one reply is in doubt.
    heard(
        &mut reg,
        2,
        SubagentRoster {
            counts: vec![counts("good", 5, 5)],
            unreadable: vec!["good".into()],
            unnamed: false,
        },
    );
    assert_eq!(children(&reg, "good"), (None, None));

    // A sound reply restores every count.
    running(&mut reg, 3, vec![counts("bad", 0, 3)]);
    assert_eq!(children(&reg, "bad"), (Some(0), Some(3)));
    assert_eq!(children(&reg, "good"), (Some(0), Some(0)));
}

#[test]
fn an_unreadable_entry_that_names_no_session_leaves_every_omitted_session_unknown() {
    let mut reg = FleetRegistry::new();
    list_rows(
        &mut reg,
        1,
        vec![roster("good", true, 4), roster("left-out", true, 4)],
    );
    heard(
        &mut reg,
        1,
        SubagentRoster {
            counts: vec![counts("good", 1, 2)],
            unreadable: Vec::new(),
            unnamed: true,
        },
    );
    assert_eq!(children(&reg, "good"), (Some(1), Some(2)));
    assert_eq!(
        children(&reg, "left-out"),
        (None, None),
        "the unnamed entry may be about this session"
    );
    list_rows(
        &mut reg,
        2,
        vec![
            roster("good", true, 4),
            roster("left-out", true, 4),
            roster("late", true, 1),
        ],
    );
    assert_eq!(children(&reg, "late"), (None, None));
    assert!(reg.diagnostics().is_empty());
}

const FINISHED_AT: f64 = RESTING_AT - 40.0;

fn meanwhile(reg: &mut FleetRegistry, session: &str) -> Vec<FleetEffect> {
    update(
        reg,
        FleetInput::FinishedMeanwhile {
            rows: vec![(fixture(session), FINISHED_AT)],
            at: RESTING_AT + 1.0,
        },
    )
}

#[test]
fn what_finished_while_talaria_was_closed_is_done_without_an_alert() {
    for (outcome, found_complete, state) in [
        (Outcome::Completed, true, RowState::Done),
        (Outcome::Failed, true, RowState::Failed),
        (Outcome::Unknown, false, RowState::Done),
    ] {
        let mut reg = FleetRegistry::new();
        let _ = rest(&mut reg, "s1", 4);
        let asked = meanwhile(&mut reg, "s1");
        assert_eq!(names(&asked), vec!["probe"], "one question, no alert");
        let row = reg.row(&fixture("s1")).expect("row");
        assert_eq!((row.state, row.state_since), (RowState::Done, FINISHED_AT));
        let effects = update(
            &mut reg,
            FleetInput::OutcomeProbed {
                key: fixture("s1"),
                probe_id: probe_id(&asked),
                outcome,
                found_complete,
                at: RESTING_AT + 5.0,
            },
        );
        assert!(names(&effects).is_empty(), "{:?}", names(&effects));
        let row = reg.row(&fixture("s1")).expect("row");
        assert_eq!((row.state, row.outcome), (state, Some(outcome)));
        assert_eq!(row.state_since, FINISHED_AT, "the time stays Hermes's own");
        let _ = update(
            &mut reg,
            FleetInput::Foreground {
                key: Some(fixture("s1")),
                at: RESTING_AT + 6.0,
            },
        );
        let row = reg.row(&fixture("s1")).expect("row");
        assert_eq!((row.state, row.outcome), (RowState::Idle, None), "opened");
    }
}

#[test]
fn only_a_background_row_at_rest_can_have_finished_meanwhile() {
    let mut reg = FleetRegistry::new();
    assert!(meanwhile(&mut reg, "nobody").is_empty());
    assert!(reg.row(&fixture("nobody")).is_none());

    let _ = rest(&mut reg, "s1", 4);
    let works = FleetInput::Liveness {
        profile: "fixture".into(),
        request: 3,
        items: vec![live("s1", LiveStatus::Working, 5)],
        malformed: 0,
        at: RESTING_AT,
    };
    let _ = update(&mut reg, works);
    assert!(meanwhile(&mut reg, "s1").is_empty());
    let row = reg.row(&fixture("s1")).expect("row");
    assert_eq!(row.state, RowState::Working);

    let mut reg = FleetRegistry::new();
    let _ = rest(&mut reg, "s1", 4);
    let front = FleetInput::Foreground {
        key: Some(fixture("s1")),
        at: RESTING_AT,
    };
    let _ = update(&mut reg, front);
    assert!(meanwhile(&mut reg, "s1").is_empty());
    let row = reg.row(&fixture("s1")).expect("row");
    assert_eq!(row.state, RowState::Idle);
}
