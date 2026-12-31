//! What a person can rely on in the fleet list: each session is shown once, in the right state,
//! and an alert, a need or a finished turn is neither lost nor told twice.

use talaria_core::attention::{AlertKind, NeedSummary};
use talaria_core::fleet::{
    CallError, ExternalNeed, ExternalOption, ExternalSession, FleetBackend, FleetCounts,
    FleetEffect, FleetInput, FleetRegistry, LiveItem, LiveStatus, NeedDetail, NeedSlot, Outcome,
    PolledApproval, ProfileStatus, RosterRow, RowKey, RowState, SubscribedNeed, SubscribedTurn,
    SubscribedView, update,
};

const P: &str = "main";

fn key(session: &str) -> RowKey {
    key_in(P, session)
}

fn key_in(profile: &str, session: &str) -> RowKey {
    RowKey {
        profile: profile.into(),
        session_id: session.into(),
    }
}

fn row(session: &str) -> RosterRow {
    RosterRow {
        picker: Default::default(),
        session_id: session.into(),
        title: format!("title of {session}"),
        source: None,
        started_at: None,
        message_count: 1,
        running: false,
        model: None,
    }
}

fn item(session: &str, status: LiveStatus) -> LiveItem {
    LiveItem {
        session_id: session.into(),
        status,
        last_active: None,
        turn_started_at: None,
        message_count: 1,
        model: Some("m".into()),
        title: format!("live {session}"),
    }
}

/// A registry with a running clock and request number, so that each reply is newer than the last.
#[derive(Default)]
struct Fleet {
    reg: FleetRegistry,
    n: u64,
}

impl Fleet {
    fn new() -> Fleet {
        Fleet {
            reg: FleetRegistry::new(),
            n: 100,
        }
    }

    fn send(&mut self, input: impl FnOnce(u64, f64) -> FleetInput) -> Vec<FleetEffect> {
        self.n += 1;
        update(&mut self.reg, input(self.n, self.n as f64))
    }

    fn list_in(&mut self, profile: &str, rows: Vec<RosterRow>) -> Vec<FleetEffect> {
        self.send(|request, at| FleetInput::Roster {
            profile: profile.into(),
            request,
            rows,
            malformed: 0,
            at,
        })
    }

    fn list(&mut self, sessions: &[&str]) -> Vec<FleetEffect> {
        self.list_in(P, sessions.iter().map(|session| row(session)).collect())
    }

    fn live_items(&mut self, profile: &str, items: Vec<LiveItem>) -> Vec<FleetEffect> {
        self.send(|request, at| FleetInput::Liveness {
            profile: profile.into(),
            request,
            items,
            malformed: 0,
            at,
        })
    }

    fn live(&mut self, items: &[(&str, LiveStatus)]) -> Vec<FleetEffect> {
        let items = items
            .iter()
            .map(|(session, status)| item(session, status.clone()))
            .collect();
        self.live_items(P, items)
    }

    fn live_failed(&mut self, error: CallError) -> Vec<FleetEffect> {
        self.send(|request, at| FleetInput::LivenessFailed {
            profile: P.into(),
            request,
            error,
            at,
        })
    }

    fn approvals(&mut self, session: &str, ids: &[&str]) -> Vec<FleetEffect> {
        let approvals = ids
            .iter()
            .map(|id| PolledApproval {
                prompt_id: Some((*id).into()),
                command: Some(format!("run {id}")),
                description: None,
                choices: vec!["once".into()],
            })
            .collect();
        self.send(|request, at| FleetInput::Approvals {
            key: key(session),
            request,
            approvals,
            at,
        })
    }

    fn probed(&mut self, session: &str, id: u64, outcome: Outcome) -> Vec<FleetEffect> {
        self.send(|_, at| FleetInput::OutcomeProbed {
            key: key(session),
            probe_id: id,
            outcome,
            found_complete: true,
            at,
        })
    }

    /// A turn that was seen running and has ended.
    fn finish(&mut self, session: &str, outcome: Outcome) -> Vec<FleetEffect> {
        self.live(&[(session, LiveStatus::Working)]);
        let effects = self.live(&[(session, LiveStatus::Idle)]);
        let id = probe(&effects).expect("the end of the turn is looked up");
        self.probed(session, id, outcome)
    }

    fn attach(&mut self, session: &str, turn: SubscribedTurn, needs: &[&str]) -> Vec<FleetEffect> {
        let view = view(turn, needs);
        self.send(|_, at| FleetInput::Subscribed {
            key: key(session),
            view,
            at,
        })
    }

    fn foreground(&mut self, session: Option<&str>) {
        let key = session.map(key);
        self.send(|_, at| FleetInput::Foreground { key, at });
    }

    fn acknowledge(&mut self, session: &str) {
        self.send(|_, at| FleetInput::Acknowledge {
            key: key(session),
            at,
        });
    }

    fn state(&self, session: &str) -> Option<RowState> {
        self.reg.row(&key(session)).map(|row| row.state)
    }

    fn shown(&self) -> Vec<&str> {
        let rows = self.reg.rows();
        rows.iter().map(|row| row.key.session_id.as_str()).collect()
    }

    fn status(&self, profile: &str) -> Option<ProfileStatus> {
        let profiles = self.reg.profiles();
        let found = profiles.iter().find(|(name, _)| *name == profile);
        found.map(|(_, status)| (*status).clone())
    }
}

fn view(turn: SubscribedTurn, needs: &[&str]) -> SubscribedView {
    SubscribedView {
        turn,
        needs: needs
            .iter()
            .map(|id| SubscribedNeed {
                slot: NeedSlot::Prompt((*id).into()),
                summary: NeedSummary::Question(format!("{id}?")),
                choices: vec!["yes".into()],
                execution_generation: Some(4),
                timeout_s: Some(60.0),
            })
            .collect(),
        activity: Some("reading".into()),
        cost_usd: Some(0.5),
        model: None,
        title: None,
    }
}

const RUNNING: SubscribedTurn = SubscribedTurn::Running { started_at: None };

fn probe(effects: &[FleetEffect]) -> Option<u64> {
    effects.iter().find_map(|effect| match effect {
        FleetEffect::ProbeOutcome { probe_id, .. } => Some(*probe_id),
        _ => None,
    })
}

fn alerts(effects: &[FleetEffect]) -> Vec<AlertKind> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            FleetEffect::Attention { kind, .. } => Some(*kind),
            _ => None,
        })
        .collect()
}

fn external(session: &str, state: RowState, needs: &[&str]) -> ExternalSession {
    ExternalSession {
        key: key_in("acp:agent", session),
        backend: FleetBackend::Acp,
        agent: "Agent".into(),
        title: "Task".into(),
        model: None,
        activity: None,
        state,
        outcome: None,
        used: None,
        size: None,
        cost: None,
        needs: needs
            .iter()
            .map(|id| ExternalNeed {
                slot: NeedSlot::External((*id).into()),
                text: format!("{id}?"),
                options: vec![ExternalOption {
                    id: "ok".into(),
                    name: "Allow".into(),
                    kind: "allow_once".into(),
                }],
            })
            .collect(),
        at: 5.0,
    }
}

// --- counts, order and change ---------------------------------------------------------------

#[test]
fn the_counts_cover_every_background_session_once() {
    let mut fleet = Fleet::new();
    fleet.list(&["need", "work", "bad", "good", "rest", "front"]);
    for (session, outcome) in [("bad", Outcome::Failed), ("good", Outcome::Completed)] {
        fleet.finish(session, outcome);
    }
    fleet.live(&[
        ("need", LiveStatus::Waiting),
        ("work", LiveStatus::Working),
        ("bad", LiveStatus::Idle),
        ("good", LiveStatus::Idle),
        ("rest", LiveStatus::Idle),
        ("front", LiveStatus::Waiting),
    ]);
    fleet.approvals("need", &["a", "b"]);
    fleet.approvals("front", &["c"]);
    let counts = FleetCounts {
        needs_you: 2,
        needs_you_items: 3,
        working: 1,
        failed: 1,
        done: 1,
        idle: 1,
    };
    assert_eq!(fleet.reg.counts(), counts);
    // The session in front is not a background session.
    fleet.foreground(Some("front"));
    let background = FleetCounts {
        needs_you: 1,
        needs_you_items: 2,
        ..counts
    };
    assert_eq!(fleet.reg.counts(), background);
    fleet.foreground(None);
    assert_eq!(fleet.reg.counts(), counts);
}

/// A screen draws again only when the number changes, so it must change with everything that can
/// be seen, and with nothing else.
#[test]
fn the_version_follows_what_can_be_seen() {
    let mut fleet = Fleet::new();
    fleet.list(&["a", "b"]);
    fleet.live(&[("a", LiveStatus::Waiting), ("b", LiveStatus::Working)]);
    let mut version = fleet.reg.version();
    let mut changed = |fleet: &Fleet, by: u64, what: &str| {
        assert_eq!(fleet.reg.version(), version + by, "{what}");
        version = fleet.reg.version();
    };
    fleet.approvals("a", &["p"]);
    changed(&fleet, 1, "a need opens");
    fleet.approvals("a", &["p"]);
    changed(&fleet, 0, "the same need again");
    fleet.approvals("a", &["p", "q"]);
    changed(&fleet, 1, "a second need, the row stays as it is");
    fleet.live(&[("a", LiveStatus::Waiting), ("b", LiveStatus::Working)]);
    changed(&fleet, 0, "the same states again");
    fleet.live(&[("a", LiveStatus::Working), ("b", LiveStatus::Working)]);
    changed(&fleet, 1, "the needs are gone");
    fleet.live_failed(CallError::NoReply);
    changed(&fleet, 1, "the rows are old now");
    fleet.live_failed(CallError::NoReply);
    changed(&fleet, 0, "still old");
    fleet.list(&["a", "b"]);
    changed(&fleet, 1, "fresh again");
    fleet.send(|_, at| FleetInput::Profiles {
        served: vec![P.into(), "other".into()],
        parked: vec![],
        in_scope: vec![P.into(), "other".into()],
        at,
    });
    changed(&fleet, 1, "a profile without a row");
    // A session that works but is in no list has no row to show.
    fleet.live(&[
        ("a", LiveStatus::Working),
        ("b", LiveStatus::Working),
        ("hidden", LiveStatus::Working),
    ]);
    changed(&fleet, 0, "nothing that is shown");
    let effects = fleet.live(&[
        ("a", LiveStatus::Working),
        ("b", LiveStatus::Working),
        ("hidden", LiveStatus::Waiting),
    ]);
    assert_eq!(
        effects,
        [FleetEffect::FetchApprovals { key: key("hidden") }]
    );
    version = fleet.reg.version();
    let mut changed = |fleet: &Fleet, by: u64, what: &str| {
        assert_eq!(fleet.reg.version(), version + by, "{what}");
        version = fleet.reg.version();
    };
    let effects = fleet.live(&[
        ("a", LiveStatus::Working),
        ("b", LiveStatus::Working),
        ("hidden", LiveStatus::Idle),
    ]);
    let id = probe(&effects).expect("the end of the turn is looked up");
    changed(&fleet, 0, "its turn ended unseen");
    fleet.probed("hidden", id, Outcome::Completed);
    changed(&fleet, 1, "its result is shown");
    fleet.acknowledge("hidden");
    changed(&fleet, 1, "and goes");
}

#[test]
fn needs_come_in_the_order_in_which_they_were_asked() {
    let mut fleet = Fleet::new();
    fleet.list(&["a", "b", "c"]);
    let waiting = [
        ("a", LiveStatus::Waiting),
        ("b", LiveStatus::Waiting),
        ("c", LiveStatus::Waiting),
    ];
    fleet.live(&waiting);
    fleet.approvals("c", &["first"]);
    fleet.approvals("a", &["second"]);
    fleet.approvals("b", &["third"]);
    fleet.approvals("c", &["first", "fourth"]);
    assert_eq!(fleet.shown(), ["c", "a", "b"]);
    let texts: Vec<_> = fleet
        .reg
        .queue()
        .iter()
        .map(|need| need.id.slot.clone())
        .collect();
    let expected = ["first", "second", "third", "fourth"].map(|id| NeedSlot::Prompt(id.into()));
    assert_eq!(texts, expected);
}

/// Profiles in which something runs are read often. One that is left out is seen late.
#[test]
fn a_profile_is_read_often_while_something_runs_in_it() {
    let hot = |fleet: &Fleet| fleet.reg.hot_profiles();
    let mut fleet = Fleet::new();
    fleet.list_in("z", vec![row("s")]);
    fleet.list(&["s", "t"]);
    assert!(hot(&fleet).is_empty());
    fleet.live(&[("s", LiveStatus::Working), ("t", LiveStatus::Working)]);
    fleet.live_items("z", vec![item("s", LiveStatus::Waiting)]);
    assert_eq!(hot(&fleet), [P, "z"]);
    // The end of a turn is still being looked up.
    let effects = fleet.live(&[("s", LiveStatus::Idle), ("t", LiveStatus::Idle)]);
    assert_eq!(hot(&fleet), [P, "z"]);
    let ids: Vec<u64> = effects
        .iter()
        .filter_map(|effect| probe(std::slice::from_ref(effect)))
        .collect();
    fleet.probed("s", ids[0], Outcome::Completed);
    fleet.probed("t", ids[1], Outcome::Completed);
    assert_eq!(hot(&fleet), ["z"]);
    // An outside agent is not read at all.
    fleet
        .reg
        .observe_external(external("e", RowState::Working, &[]));
    assert_eq!(hot(&fleet), ["z"]);
}

// --- profiles -------------------------------------------------------------------------------

fn profiles(fleet: &mut Fleet, served: &[&str], parked: &[&str], in_scope: &[&str]) {
    let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
    let (served, in_scope) = (names(served), names(in_scope));
    let parked = parked
        .iter()
        .map(|name| ((*name).to_owned(), "draining".to_owned()))
        .collect();
    fleet.send(|_, at| FleetInput::Profiles {
        served,
        parked,
        in_scope,
        at,
    });
}

#[test]
fn every_profile_is_named_once_with_what_is_known_of_it() {
    let mut fleet = Fleet::new();
    profiles(&mut fleet, &[P, "b", P], &[P, "c"], &[P]);
    let parked = ProfileStatus::Parked {
        reason: "draining".into(),
    };
    let known: Vec<_> = fleet.reg.profiles();
    assert_eq!(
        known,
        [
            (P, &ProfileStatus::Loading),
            ("b", &ProfileStatus::OutOfScope),
            ("c", &parked),
        ]
    );
    // A list that was read stays read when the profiles are looked up again.
    fleet.list(&["s"]);
    let listed = Some(ProfileStatus::Listed { truncated: false });
    assert_eq!(fleet.status(P), listed);
    profiles(&mut fleet, &[P, "b", "c"], &[], &[P, "b", "c"]);
    assert_eq!(fleet.status(P), listed);
    // What was not readable before is read now.
    assert_eq!(fleet.status("b"), Some(ProfileStatus::Loading));
    assert_eq!(fleet.status("c"), Some(ProfileStatus::Loading));
}

#[test]
fn a_profile_that_is_no_longer_readable_takes_its_rows_along() {
    let mut fleet = Fleet::new();
    profiles(&mut fleet, &[P, "b"], &[], &[P, "b"]);
    fleet.list(&["idle", "attached", "front"]);
    fleet.list_in("b", vec![row("kept")]);
    fleet.attach("attached", RUNNING, &[]);
    fleet.foreground(Some("front"));
    fleet
        .reg
        .observe_external(external("agent", RowState::Working, &[]));
    profiles(&mut fleet, &["b"], &[], &["b"]);
    let mut shown = fleet.shown();
    shown.sort_unstable();
    // A session that is open here, and an outside agent, do not depend on the profile.
    assert_eq!(shown, ["agent", "attached", "front", "kept"]);
    // A late answer about the profile brings nothing back.
    fleet.list(&["idle"]);
    fleet.live(&[("idle", LiveStatus::Waiting)]);
    fleet.live_failed(CallError::NoReply);
    assert_eq!(fleet.state("idle"), None);
    assert_eq!(fleet.status(P), None);
}

#[test]
fn a_full_page_says_that_there_may_be_more() {
    for (count, truncated) in [(199, false), (200, true)] {
        let mut fleet = Fleet::new();
        let rows = (0..count).map(|n| row(&format!("s{n}"))).collect();
        fleet.list_in(P, rows);
        assert_eq!(
            fleet.status(P),
            Some(ProfileStatus::Listed { truncated }),
            "{count}"
        );
    }
}

#[test]
fn an_answer_that_was_overtaken_changes_nothing() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    fleet.live(&[("s", LiveStatus::Waiting)]);
    fleet.approvals("s", &["p"]);
    let version = fleet.reg.version();
    let request = 3;
    let at = 999.0;
    for late in [
        FleetInput::Roster {
            profile: P.into(),
            request,
            rows: vec![],
            malformed: 0,
            at,
        },
        FleetInput::RosterFailed {
            profile: P.into(),
            request,
            error: CallError::NoReply,
            at,
        },
        FleetInput::Liveness {
            profile: P.into(),
            request,
            items: vec![item("s", LiveStatus::Idle)],
            malformed: 0,
            at,
        },
        FleetInput::LivenessFailed {
            profile: P.into(),
            request,
            error: CallError::NoReply,
            at,
        },
        FleetInput::Approvals {
            key: key("s"),
            request,
            approvals: vec![],
            at,
        },
        FleetInput::ApprovalsFailed {
            key: key("s"),
            request,
            error: CallError::NoReply,
            at,
        },
    ] {
        assert!(update(&mut fleet.reg, late).is_empty());
        assert_eq!(fleet.reg.version(), version);
    }
}

// --- what is reported once ------------------------------------------------------------------

fn diagnostics(effects: &[FleetEffect]) -> Vec<&str> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            FleetEffect::Diagnostic(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn rows_that_cannot_be_read_are_reported_once_for_each_list() {
    let mut fleet = Fleet::new();
    let mut said = Vec::new();
    for malformed in [0, 2, 3] {
        for effects in [
            fleet.send(|request, at| FleetInput::Roster {
                profile: P.into(),
                request,
                rows: vec![],
                malformed,
                at,
            }),
            fleet.send(|request, at| FleetInput::Liveness {
                profile: P.into(),
                request,
                items: vec![],
                malformed,
                at,
            }),
        ] {
            said.extend(diagnostics(&effects).into_iter().map(str::to_owned));
        }
    }
    assert_eq!(
        said,
        [
            "2 list rows in profile main could not be read",
            "2 live items in profile main could not be read",
        ]
    );
}

#[test]
fn live_sessions_missing_from_the_list_are_reported_once() {
    let mut fleet = Fleet::new();
    let missing = [("x", LiveStatus::Working), ("y", LiveStatus::Idle)];
    // Without a list nothing can be missing from it.
    assert!(diagnostics(&fleet.live(&missing)).is_empty());
    fleet.list(&["s"]);
    assert!(diagnostics(&fleet.live(&[("s", LiveStatus::Idle)])).is_empty());
    assert_eq!(
        diagnostics(&fleet.live(&missing)),
        ["2 live sessions in main are not in its list"]
    );
    assert!(diagnostics(&fleet.live(&missing)).is_empty());
}

#[test]
fn the_twenty_newest_problems_are_kept() {
    let mut fleet = Fleet::new();
    for n in 0..25 {
        fleet.live_failed(CallError::Refused(format!("r{n}")));
    }
    let kept = fleet.reg.diagnostics();
    assert_eq!(kept.len(), 20);
    assert!(kept[0].ends_with(": r5"), "{kept:?}");
    assert!(kept[19].ends_with(": r24"), "{kept:?}");
}

// --- rows that leave ------------------------------------------------------------------------

#[test]
fn a_session_leaves_when_two_lists_in_a_row_do_not_name_it() {
    let mut fleet = Fleet::new();
    fleet.list(&["s", "t"]);
    fleet.list(&["t"]);
    assert_eq!(fleet.shown(), ["s", "t"], "one list can be wrong");
    fleet.list(&["s", "t"]);
    fleet.list(&["t"]);
    assert_eq!(fleet.shown(), ["s", "t"], "counted anew");
    fleet.list(&["t"]);
    assert_eq!(fleet.shown(), ["t"]);
}

#[test]
fn a_session_that_is_open_here_stays_without_a_list() {
    let mut fleet = Fleet::new();
    fleet.list(&["front", "attached"]);
    fleet.foreground(Some("front"));
    fleet.attach("attached", RUNNING, &[]);
    for _ in 0..3 {
        fleet.list(&[]);
    }
    let mut shown = fleet.shown();
    shown.sort_unstable();
    assert_eq!(shown, ["attached", "front"]);
}

#[test]
fn a_result_nobody_has_seen_stays_after_its_session_is_gone() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    fleet.finish("s", Outcome::Failed);
    fleet.list(&[]);
    assert!(!fleet.reg.row(&key("s")).unwrap().gone);
    fleet.list(&[]);
    let row = fleet.reg.row(&key("s")).expect("kept");
    assert!(row.gone);
    assert_eq!(row.state, RowState::Failed);
    fleet.acknowledge("s");
    assert_eq!(fleet.state("s"), None, "seen, so it goes");
}

#[test]
fn a_result_that_was_seen_leaves_the_session_at_rest() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    fleet.finish("s", Outcome::Completed);
    let since = fleet.reg.row(&key("s")).unwrap().state_since;
    fleet.acknowledge("s");
    let row = fleet.reg.row(&key("s")).unwrap();
    assert_eq!((row.state, row.outcome), (RowState::Idle, None));
    assert!(row.state_since > since);
    // Acknowledging a session that works does not touch it.
    fleet.live(&[("s", LiveStatus::Working)]);
    fleet.acknowledge("s");
    assert_eq!(fleet.state("s"), Some(RowState::Working));
}

#[test]
fn fifty_results_of_sessions_that_are_gone_are_kept() {
    let mut fleet = Fleet::new();
    let names: Vec<String> = (0..52).map(|n| format!("s{n:02}")).collect();
    let sessions: Vec<&str> = names.iter().map(String::as_str).collect();
    fleet.list(&sessions);
    // One after the other, so that the first is the oldest.
    for session in &sessions {
        fleet.finish(session, Outcome::Completed);
    }
    assert_eq!(fleet.shown().len(), 52, "all of them while they exist");
    fleet.list(&[]);
    fleet.list(&[]);
    assert_eq!(fleet.shown().len(), 50);
    assert_eq!(fleet.state("s00"), None);
    assert_eq!(fleet.state("s01"), None);
    assert_eq!(fleet.state("s02"), Some(RowState::Done));
}

// --- a turn that ends -----------------------------------------------------------------------

#[test]
fn a_finished_turn_is_announced_once_with_how_it_ended() {
    for (outcome, state, kind) in [
        (Outcome::Completed, RowState::Done, AlertKind::Done),
        (Outcome::Interrupted, RowState::Done, AlertKind::Done),
        (Outcome::Failed, RowState::Failed, AlertKind::Failed),
    ] {
        let mut fleet = Fleet::new();
        fleet.list(&["s"]);
        assert_eq!(alerts(&fleet.finish("s", outcome)), [kind]);
        assert_eq!(fleet.state("s"), Some(state));
        for _ in 0..2 {
            assert!(fleet.live(&[("s", LiveStatus::Idle)]).is_empty());
            assert_eq!(fleet.state("s"), Some(state), "until it is seen");
        }
        // The next turn takes the old result away.
        fleet.live(&[("s", LiveStatus::Working)]);
        let row = fleet.reg.row(&key("s")).unwrap();
        assert_eq!((row.state, row.outcome), (RowState::Working, None));
    }
}

#[test]
fn an_answer_about_an_older_turn_or_another_session_is_ignored() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    fleet.live(&[("s", LiveStatus::Working)]);
    let id = probe(&fleet.live(&[("s", LiveStatus::Idle)])).unwrap();
    assert!(fleet.probed("s", id + 1, Outcome::Failed).is_empty());
    assert!(fleet.probed("other", id, Outcome::Failed).is_empty());
    assert_eq!(
        alerts(&fleet.probed("s", id, Outcome::Completed)),
        [AlertKind::Done]
    );
    assert!(fleet.probed("s", id, Outcome::Failed).is_empty(), "twice");
}

/// The connection drops while Talaria asks how a turn ended. The answer never comes, so it asks
/// again, and the end of the turn is not lost.
#[test]
fn the_end_of_a_turn_survives_a_lost_connection() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    fleet.live(&[("s", LiveStatus::Working)]);
    let old = probe(&fleet.live(&[("s", LiveStatus::Idle)])).unwrap();
    fleet.send(|_, at| FleetInput::ConnectionLost { at });
    assert_eq!(fleet.status(P), Some(ProfileStatus::Loading));
    assert!(fleet.probed("s", old, Outcome::Failed).is_empty());
    let new = probe(&fleet.live(&[("s", LiveStatus::Idle)])).expect("asked again");
    assert_eq!(
        alerts(&fleet.probed("s", new, Outcome::Completed)),
        [AlertKind::Done]
    );

    // The same for a turn that was only noticed by its messages.
    let grown = |count| {
        let mut item = item("s", LiveStatus::Idle);
        item.message_count = count;
        vec![item]
    };
    assert!(probe(&fleet.live_items(P, grown(1))).is_none());
    let asked = fleet.live_items(P, grown(9));
    assert!(probe(&asked).is_some(), "new messages mean a turn");
    fleet.send(|_, at| FleetInput::ConnectionLost { at });
    assert!(probe(&fleet.live_items(P, grown(9))).is_some());
}

#[test]
fn a_lost_connection_does_not_age_what_does_not_depend_on_it() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    fleet.list_in("b", vec![]);
    fleet.send(|request, at| FleetInput::RosterFailed {
        profile: "b".into(),
        request,
        error: CallError::StorageUnavailable,
        at,
    });
    fleet
        .reg
        .observe_external(external("agent", RowState::Working, &[]));
    fleet.send(|_, at| FleetInput::ConnectionLost { at });
    let stale: Vec<_> = fleet
        .reg
        .rows()
        .iter()
        .map(|row| (row.key.session_id.clone(), row.stale))
        .collect();
    assert_eq!(stale, [("agent".into(), false), ("s".into(), true)]);
    // Why a list failed is still worth knowing.
    assert!(matches!(
        fleet.status("b"),
        Some(ProfileStatus::Failed { .. })
    ));
}

// --- needs ----------------------------------------------------------------------------------

#[test]
fn a_session_that_waits_needs_the_person_until_it_goes_on() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    let effects = fleet.live(&[("s", LiveStatus::Waiting)]);
    assert_eq!(effects, [FleetEffect::FetchApprovals { key: key("s") }]);
    assert_eq!(fleet.state("s"), Some(RowState::Working), "not known yet");
    assert_eq!(alerts(&fleet.approvals("s", &["p"])), [AlertKind::NeedsYou]);
    assert_eq!(fleet.state("s"), Some(RowState::NeedsYou));
    assert!(alerts(&fleet.approvals("s", &["p"])).is_empty());
    // Answered: one goes, another comes.
    assert_eq!(alerts(&fleet.approvals("s", &["q"])), [AlertKind::NeedsYou]);
    assert_eq!(fleet.reg.queue().len(), 1);
    fleet.live(&[("s", LiveStatus::Working)]);
    assert_eq!(fleet.state("s"), Some(RowState::Working));
    assert!(fleet.reg.queue().is_empty());
}

/// A gateway that cannot say what a session waits for: the person is told that it waits, once.
#[test]
fn a_session_that_waits_for_something_unknown_is_shown_all_the_same() {
    for (error, noted) in [
        (CallError::UnknownMethod, "is unknown in profile main"),
        (CallError::NoReply, "failed in profile main: no reply"),
    ] {
        let mut fleet = Fleet::new();
        fleet.list(&["s"]);
        fleet.live(&[("s", LiveStatus::Waiting)]);
        let known = error == CallError::NoReply;
        let effects = fleet.send(|request, at| FleetInput::ApprovalsFailed {
            key: key("s"),
            request,
            error,
            at,
        });
        assert_eq!(alerts(&effects), [AlertKind::NeedsYou]);
        assert!(diagnostics(&effects)[0].contains(noted), "{effects:?}");
        assert_eq!(fleet.state("s"), Some(RowState::NeedsYou));
        assert_eq!(fleet.reg.queue()[0].detail, NeedDetail::Waiting);
        // It is asked again only where that can help.
        let effects = fleet.live(&[("s", LiveStatus::Waiting)]);
        assert_eq!(!effects.is_empty(), known, "{effects:?}");
        assert!(alerts(&effects).is_empty());
    }
    // The session was gone before the question came.
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    fleet.live(&[("s", LiveStatus::Waiting)]);
    let effects = fleet.send(|request, at| FleetInput::ApprovalsFailed {
        key: key("s"),
        request,
        error: CallError::NotFound,
        at,
    });
    assert!(effects.is_empty());
    assert!(fleet.reg.queue().is_empty());
}

#[test]
fn a_late_list_of_approvals_opens_nothing_in_a_session_that_goes_on() {
    for status in [LiveStatus::Working, LiveStatus::Idle] {
        let mut fleet = Fleet::new();
        fleet.list(&["s"]);
        fleet.live(&[("s", LiveStatus::Waiting)]);
        fleet.live(&[("s", status.clone())]);
        assert!(fleet.approvals("s", &["p"]).is_empty(), "{status:?}");
        assert!(fleet.reg.queue().is_empty());
    }
}

/// An older gateway has no list of live sessions. Its rows follow the session list, and a turn
/// that ends there is still announced.
#[test]
fn a_gateway_without_a_live_list_is_followed_by_its_sessions() {
    let mut fleet = Fleet::new();
    let with = |running: bool| {
        let mut row = row("s");
        row.running = running;
        vec![row]
    };
    fleet.list_in(P, with(true));
    assert_eq!(fleet.state("s"), Some(RowState::Idle), "not known yet");
    let effects = fleet.live_failed(CallError::UnknownMethod);
    assert!(diagnostics(&effects)[0].contains("follow the list"));
    assert_eq!(fleet.state("s"), Some(RowState::Working));
    assert!(!fleet.reg.row(&key("s")).unwrap().stale);
    let effects = fleet.list_in(P, with(false));
    let id = probe(&effects).expect("the end of the turn is looked up");
    assert_eq!(
        alerts(&fleet.probed("s", id, Outcome::Completed)),
        [AlertKind::Done]
    );
    fleet.list_in(P, with(true));
    assert_eq!(fleet.state("s"), Some(RowState::Working));
}

/// A session can wait for a person and be in no list. It must be shown, and only then.
#[test]
fn a_waiting_session_outside_every_list_is_shown_while_it_waits() {
    let mut fleet = Fleet::new();
    fleet.list(&[]);
    fleet.live(&[("x", LiveStatus::Waiting)]);
    assert!(fleet.shown().is_empty(), "what it needs is not known yet");
    fleet.approvals("x", &["p"]);
    assert_eq!(fleet.shown(), ["x"]);
    let row = fleet.reg.row(&key("x")).unwrap();
    assert_eq!(
        (row.title.as_str(), row.model.as_deref()),
        ("live x", Some("m"))
    );
    assert_eq!(fleet.reg.counts().needs_you, 1);
    fleet.list(&[]);
    fleet.list(&[]);
    assert_eq!(fleet.shown(), ["x"], "no list ever named it");
    fleet.live(&[("x", LiveStatus::Working)]);
    assert!(fleet.shown().is_empty());
    let id = probe(&fleet.live(&[("x", LiveStatus::Idle)])).unwrap();
    fleet.probed("x", id, Outcome::Completed);
    assert_eq!(fleet.shown(), ["x"], "a result to see");
    fleet.acknowledge("x");
    assert_eq!(fleet.state("x"), None);
}

// --- sessions that are open here ------------------------------------------------------------

#[test]
fn an_attached_session_is_shown_as_its_owner_sees_it() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    let effects = fleet.attach("s", RUNNING, &["p"]);
    assert_eq!(alerts(&effects), [AlertKind::NeedsYou]);
    let row = fleet.reg.row(&key("s")).unwrap();
    assert!(row.subscribed);
    assert_eq!(row.state, RowState::NeedsYou);
    assert_eq!(
        (row.activity.as_deref(), row.cost_usd),
        (Some("reading"), Some(0.5))
    );
    let need = fleet.reg.queue()[0].clone();
    assert!(need.exact);
    assert_eq!(
        (need.execution_generation, need.timeout_s),
        (Some(4), Some(60.0))
    );
    assert_eq!(need.choices, ["yes"]);
    // The polled state is older than what the owner knows.
    fleet.live(&[("s", LiveStatus::Idle)]);
    assert_eq!(fleet.state("s"), Some(RowState::NeedsYou));

    fleet.attach("s", RUNNING, &[]);
    assert_eq!(fleet.state("s"), Some(RowState::Working));
    let finished = SubscribedTurn::Finished(Outcome::Failed);
    let effects = fleet.attach("s", finished, &[]);
    assert_eq!(alerts(&effects), [AlertKind::Failed]);
    assert_eq!(fleet.state("s"), Some(RowState::Failed));
    fleet.attach("s", SubscribedTurn::Idle, &[]);
    assert_eq!(fleet.state("s"), Some(RowState::Failed), "until it is seen");
}

#[test]
fn a_session_found_at_rest_does_not_announce_an_old_turn() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    let effects = fleet.attach("s", SubscribedTurn::Finished(Outcome::Failed), &[]);
    assert!(effects.is_empty());
    assert_eq!(fleet.state("s"), Some(RowState::Idle));
}

#[test]
fn a_running_turn_uses_the_gateway_start_even_when_the_row_was_already_working() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    fleet.live(&[("s", LiveStatus::Working)]);
    let live = |at| {
        LiveItem::from_value(&serde_json::json!({
            "id":"s", "status":"working", "title":"live s", "message_count":1,
            "turn_started_at":at
        }))
        .unwrap()
    };
    fleet.live_items(P, vec![live(42.25)]);
    assert_eq!(fleet.reg.row(&key("s")).unwrap().state_since, 42.25);
    fleet.attach("s", RUNNING, &[]);
    assert_eq!(fleet.reg.row(&key("s")).unwrap().state_since, 42.25);
    fleet.attach(
        "s",
        SubscribedTurn::Running {
            started_at: Some(98.5),
        },
        &[],
    );
    assert_eq!(fleet.reg.row(&key("s")).unwrap().state_since, 98.5);
    fleet.attach(
        "s",
        SubscribedTurn::Running {
            started_at: Some(98.5),
        },
        &["p"],
    );
    assert_eq!(
        fleet.reg.row(&key("s")).unwrap().state_since,
        fleet.n as f64
    );
    fleet.attach(
        "s",
        SubscribedTurn::Running {
            started_at: Some(98.5),
        },
        &[],
    );
    assert_eq!(fleet.reg.row(&key("s")).unwrap().state_since, 98.5);
    fleet.live_items(P, vec![live(12.0)]);
    assert_eq!(fleet.reg.row(&key("s")).unwrap().state_since, 98.5);
    fleet.send(|_, at| FleetInput::Unsubscribed { key: key("s"), at });
    fleet.live_items(P, vec![live(103.0)]);
    assert_eq!(fleet.reg.row(&key("s")).unwrap().state_since, 103.0);
}

#[test]
fn a_poll_before_the_roster_or_after_an_attach_can_supply_a_start() {
    let live = || {
        LiveItem::from_value(&serde_json::json!({
            "id":"s", "status":"working", "title":"live s", "message_count":1,
            "turn_started_at":42.25
        }))
        .unwrap()
    };
    let mut fleet = Fleet::new();
    fleet.live_items(P, vec![live()]);
    fleet.list(&["s"]);
    assert_eq!(fleet.reg.row(&key("s")).unwrap().state_since, 42.25);
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    fleet.attach("s", RUNNING, &[]);
    fleet.live_items(P, vec![live()]);
    assert_eq!(fleet.reg.row(&key("s")).unwrap().state_since, 42.25);
}

#[test]
fn a_bad_turn_start_never_hides_or_ages_a_working_row() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    for start in [
        serde_json::json!(-1),
        serde_json::json!(0),
        serde_json::json!(1e30),
        serde_json::json!("bad"),
    ] {
        let row = LiveItem::from_value(&serde_json::json!({
            "id":"s", "status":"working", "title":"live s", "message_count":1,
            "turn_started_at":start
        }))
        .unwrap();
        fleet.live_items(P, vec![row]);
        assert_eq!(fleet.reg.row(&key("s")).unwrap().state_since, 102.0);
    }
}

#[test]
fn a_running_turn_is_timed_from_its_own_start() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    let turn = SubscribedTurn::Running {
        started_at: Some(42.0),
    };
    fleet.attach("s", turn, &[]);
    assert_eq!(fleet.reg.row(&key("s")).unwrap().state_since, 42.0);
}

/// The owner lets go while a turn runs or a need is open. The polled state takes over, and what
/// ends after that is still announced.
#[test]
fn letting_go_of_a_session_loses_no_turn() {
    for (turn, needs, asks) in [
        (RUNNING, &[][..], true),
        (SubscribedTurn::Idle, &["p"][..], true),
        (SubscribedTurn::Idle, &[][..], false),
    ] {
        let mut fleet = Fleet::new();
        fleet.list(&["s"]);
        fleet.attach("s", turn, needs);
        fleet.send(|_, at| FleetInput::Unsubscribed { key: key("s"), at });
        let row = fleet.reg.row(&key("s")).unwrap();
        assert!(!row.subscribed);
        assert_eq!(row.activity, None);
        for need in fleet.reg.queue() {
            assert!(!need.exact);
            assert_eq!(need.execution_generation, None);
        }
        let effects = fleet.live(&[("s", LiveStatus::Idle)]);
        assert_eq!(probe(&effects).is_some(), asks, "{needs:?}");
        assert!(fleet.reg.queue().is_empty());
    }
}

// --- the session in front -------------------------------------------------------------------

#[test]
fn the_session_in_front_has_a_row_and_no_result_to_acknowledge() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    fleet.finish("s", Outcome::Failed);
    fleet.foreground(Some("s"));
    let row = fleet.reg.row(&key("s")).unwrap();
    assert!(row.foreground);
    assert_eq!((row.state, row.outcome), (RowState::Idle, None));
    // One that no list has named yet.
    fleet.foreground(Some("new"));
    assert!(!fleet.reg.row(&key("s")).unwrap().foreground);
    assert!(fleet.reg.row(&key("new")).unwrap().foreground);
    // Its turns are announced elsewhere.
    fleet.live(&[("new", LiveStatus::Working)]);
    let effects = fleet.live(&[("new", LiveStatus::Idle)]);
    assert!(effects.is_empty(), "{effects:?}");
    assert_eq!(fleet.state("new"), Some(RowState::Idle));
}

/// A session can be found by its question before any list names it. While it is in front it stays
/// in the fleet list, whatever it does; once left, it is again shown only while it needs somebody.
#[test]
fn the_session_in_front_stays_in_the_list_before_any_list_names_it() {
    let front = || {
        let mut fleet = Fleet::new();
        fleet.live(&[("x", LiveStatus::Waiting)]);
        fleet.foreground(Some("x"));
        assert_eq!(fleet.shown(), ["x"]);
        fleet
    };
    let mut fleet = front();
    fleet.live(&[("x", LiveStatus::Working)]);
    assert_eq!(fleet.shown(), ["x"], "it works");
    fleet.live(&[("x", LiveStatus::Idle)]);
    fleet.live(&[]);
    assert_eq!(fleet.shown(), ["x"], "it is at rest");
    assert_eq!(fleet.state("x"), Some(RowState::Idle));

    fleet.foreground(None);
    fleet.live(&[("x", LiveStatus::Idle)]);
    assert!(fleet.shown().is_empty(), "nothing keeps it");

    let mut fleet = front();
    fleet.live(&[("x", LiveStatus::Working)]);
    fleet.foreground(None);
    assert!(
        fleet.shown().is_empty(),
        "it works behind, and no list names it"
    );

    // Opened just after its turn ended, before it is known how.
    let mut fleet = Fleet::new();
    fleet.live(&[("x", LiveStatus::Waiting)]);
    let id = probe(&fleet.live(&[("x", LiveStatus::Idle)])).unwrap();
    fleet.foreground(Some("x"));
    assert_eq!(fleet.shown(), ["x"]);
    fleet.probed("x", id, Outcome::Completed);
    assert_eq!(fleet.shown(), ["x"], "its end is known");
}

#[test]
fn a_need_follows_its_session_to_the_front_and_back() {
    let mut fleet = Fleet::new();
    fleet.list(&["s", "t"]);
    fleet.live(&[("s", LiveStatus::Waiting), ("t", LiveStatus::Waiting)]);
    fleet.approvals("s", &["p"]);
    fleet.approvals("t", &["q"]);
    let front = |fleet: &Fleet| -> Vec<bool> {
        fleet
            .reg
            .queue()
            .iter()
            .map(|need| need.foreground)
            .collect()
    };
    assert_eq!(front(&fleet), [false, false]);
    fleet.foreground(Some("s"));
    assert_eq!(front(&fleet), [true, false]);
    fleet.foreground(Some("t"));
    assert_eq!(front(&fleet), [false, true]);
    fleet.foreground(None);
    assert_eq!(front(&fleet), [false, false]);
}

// --- outside agents -------------------------------------------------------------------------

#[test]
fn an_outside_agent_that_finishes_is_announced_once() {
    for (outcome, kind) in [
        (Some(Outcome::Completed), AlertKind::Done),
        (Some(Outcome::Failed), AlertKind::Failed),
        (None, AlertKind::Done),
    ] {
        let mut fleet = Fleet::new();
        let state = if kind == AlertKind::Failed {
            RowState::Failed
        } else {
            RowState::Done
        };
        let ended = ExternalSession {
            outcome,
            ..external("e", state, &[])
        };
        let reg = &mut fleet.reg;
        assert!(reg.observe_external(ended.clone()).is_empty(), "never ran");
        reg.observe_external(external("e", RowState::Working, &[]));
        assert_eq!(alerts(&reg.observe_external(ended.clone())), [kind]);
        assert!(reg.observe_external(ended).is_empty(), "once");
    }
}

#[test]
fn an_outside_agent_needs_the_person_while_it_asks() {
    let mut fleet = Fleet::new();
    let reg = &mut fleet.reg;
    let asked = external("e", RowState::Working, &["1", "2"]);
    let effects = reg.observe_external(asked.clone());
    assert_eq!(alerts(&effects), [AlertKind::NeedsYou; 2]);
    assert!(reg.observe_external(asked).is_empty());
    let need = reg.queue()[0].clone();
    assert_eq!(need.choices, ["Allow"]);
    assert_eq!(
        need.detail,
        NeedDetail::Known(NeedSummary::Question("1?".into()))
    );
    reg.observe_external(external("e", RowState::Working, &["2"]));
    let left: Vec<_> = reg
        .queue()
        .iter()
        .map(|need| need.id.slot.clone())
        .collect();
    assert_eq!(left, [NeedSlot::External("2".into())]);
    assert_eq!(
        reg.row(&key_in("acp:agent", "e")).unwrap().state,
        RowState::NeedsYou
    );
    reg.observe_external(external("e", RowState::Working, &[]));
    assert_eq!(
        reg.row(&key_in("acp:agent", "e")).unwrap().state,
        RowState::Working
    );
}

#[test]
fn only_its_owner_can_take_an_outside_agent_away() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    let agent = key_in("acp:agent", "e");
    fleet
        .reg
        .observe_external(external("e", RowState::Working, &[]));
    for key in [key("s"), agent.clone()] {
        update(&mut fleet.reg, FleetInput::ExternalExited { key });
    }
    assert!(!fleet.reg.row(&key("s")).unwrap().gone);
    assert!(fleet.reg.row(&agent).unwrap().gone);
    for key in [key("s"), agent.clone()] {
        update(&mut fleet.reg, FleetInput::RemoveExternal { key });
    }
    assert!(fleet.reg.row(&key("s")).is_some());
    assert!(fleet.reg.row(&agent).is_none());
}

#[test]
fn text_from_an_outside_agent_cannot_reach_the_terminal() {
    let mut fleet = Fleet::new();
    let bad = "a\u{1b}[2J";
    let mut session = external("e", RowState::Working, &["1"]);
    session.agent = bad.into();
    session.title = bad.into();
    session.model = Some(bad.into());
    session.activity = Some(bad.into());
    session.cost = Some((1.0, bad.into()));
    session.needs[0].text = bad.into();
    session.needs[0].options[0].name = bad.into();
    session.needs[0].options[0].kind = bad.into();
    fleet.reg.observe_external(session);
    let shown = format!("{:?} {:?}", fleet.reg.rows(), fleet.reg.queue());
    assert!(!shown.contains("\\u{1b}"), "{shown}");
}

// --- times ----------------------------------------------------------------------------------

#[test]
fn a_session_at_rest_shows_since_when() {
    for (last_active, since) in [
        (Some(50.0), 50.0),
        // A time in the future or none at all: since it was first seen.
        (Some(9_999.0), 102.0),
        (None, 102.0),
    ] {
        let mut fleet = Fleet::new();
        fleet.live(&[]);
        fleet.list(&["s"]);
        let mut at_rest = item("s", LiveStatus::Idle);
        at_rest.last_active = last_active;
        fleet.live_items(P, vec![at_rest.clone()]);
        assert_eq!(fleet.reg.row(&key("s")).unwrap().state_since, since);
        // Later reads do not move it.
        at_rest.last_active = Some(60.0);
        fleet.live_items(P, vec![at_rest]);
        assert_eq!(fleet.reg.row(&key("s")).unwrap().state_since, since);
    }
}

#[test]
fn a_wait_that_is_no_number_of_seconds_marks_nothing_as_quiet() {
    for (wait, quiet_at) in [
        (Some(30.0), Some(80.0)),
        (Some(0.0), None),
        (Some(-1.0), None),
        (Some(f64::NAN), None),
        (Some(f64::INFINITY), None),
        (None, None),
    ] {
        let mut fleet = Fleet::new();
        fleet.reg = FleetRegistry::new().with_quiet_after(wait);
        let mut row = row("s");
        row.picker.last_active_at = Some(50.0);
        fleet.list_in(P, vec![row]);
        let row = fleet.reg.row(&key("s")).unwrap();
        assert_eq!(row.context.quiet_at, quiet_at, "{wait:?}");
    }
}

// --- a list that is asked for once ----------------------------------------------------------

/// `talaria` can print the list once. It then asks how the last turn of each session at rest
/// ended, and only where there can be an answer that is not known yet.
#[test]
fn only_sessions_at_rest_with_messages_are_asked_how_they_ended() {
    let mut fleet = Fleet::new();
    fleet.reg = FleetRegistry::new().with_first_sight_outcomes();
    fleet.list(&["rest", "empty", "works", "front", "attached", "done"]);
    fleet.foreground(Some("front"));
    fleet.attach("attached", RUNNING, &[]);
    let mut empty = item("empty", LiveStatus::Idle);
    empty.message_count = 0;
    let effects = fleet.live_items(
        P,
        vec![
            item("rest", LiveStatus::Idle),
            empty,
            item("works", LiveStatus::Working),
            item("front", LiveStatus::Idle),
            item("attached", LiveStatus::Idle),
        ],
    );
    let asked: Vec<_> = effects
        .iter()
        .filter_map(|effect| match effect {
            FleetEffect::ProbeOutcome { key, .. } => Some(key.session_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(asked, ["rest"]);
}

/// Two turns that were only noticed by their messages: the answer about the first one must not
/// be taken for the second.
#[test]
fn each_question_about_a_turn_has_its_own_number() {
    let mut fleet = Fleet::new();
    fleet.list(&["s", "t"]);
    let grown = |count| {
        ["s", "t"]
            .map(|session| {
                let mut item = item(session, LiveStatus::Idle);
                item.message_count = count;
                item
            })
            .to_vec()
    };
    let mut numbers = Vec::new();
    for count in [1, 2] {
        for effect in fleet.live_items(P, grown(count)) {
            numbers.extend(probe(&[effect]));
        }
    }
    for (session, id) in ["s", "t"].into_iter().zip(numbers.clone()) {
        fleet.probed(session, id, Outcome::Completed);
    }
    for effect in fleet.live_items(P, grown(3)) {
        numbers.extend(probe(&[effect]));
    }
    assert_eq!(numbers.len(), 4);
    numbers.dedup();
    assert_eq!(numbers.len(), 4, "{numbers:?}");
}

/// Hermes names an approval without its identifier. It cannot be answered here, but the person
/// must see that the session waits, also when another session waits as well.
#[test]
fn an_approval_without_an_identifier_still_shows_that_the_session_waits() {
    let mut fleet = Fleet::new();
    fleet.list(&["s", "t"]);
    fleet.live(&[("s", LiveStatus::Waiting), ("t", LiveStatus::Waiting)]);
    fleet.approvals("t", &["p"]);
    let nameless = PolledApproval {
        prompt_id: None,
        command: Some("ls".into()),
        description: None,
        choices: vec![],
    };
    let effects = fleet.send(|request, at| FleetInput::Approvals {
        key: key("s"),
        request,
        approvals: vec![nameless],
        at,
    });
    assert_eq!(alerts(&effects), [AlertKind::NeedsYou]);
    assert!(diagnostics(&effects)[0].contains("no request id"));
    assert_eq!(fleet.state("s"), Some(RowState::NeedsYou));
    // Once it is named, it takes the same place and does not alert again.
    assert!(alerts(&fleet.approvals("s", &["q"])).is_empty());
    let needs: Vec<_> = fleet
        .reg
        .queue()
        .iter()
        .map(|need| need.id.slot.clone())
        .collect();
    assert_eq!(needs, ["p", "q"].map(|id| NeedSlot::Prompt(id.into())));
}

/// A workflow that waits offers exactly the answers that the runner understands.
#[test]
fn a_parked_call_offers_the_answers_it_can_take() {
    use talaria_core::fleet::{Accept, ParkedAnswer, ParkedCall};
    let offered = |stopped, accept| {
        let call = ParkedCall {
            run_id: "run".into(),
            key: "k".into(),
            attempt: 1,
            episode: 1,
            label: "l".into(),
            detail: "why".into(),
            stopped,
            accept,
            swarm: false,
        };
        let need = call.need(7, 1.0);
        assert_eq!(need.parked(), Some(&call));
        assert_eq!((need.seq, need.since), (7, 1.0));
        need.choices
    };
    let labels = |answers: &[ParkedAnswer]| -> Vec<&str> {
        answers.iter().map(|answer| answer.label()).collect()
    };
    use ParkedAnswer::{Abort, Accept as Take, Fail, Rerun, UseReply};
    assert_eq!(offered(false, None), labels(&[Fail, Rerun, Abort]));
    assert_eq!(offered(true, None), labels(&[Fail, Rerun, Abort, UseReply]));
    assert_eq!(
        offered(false, Some(Accept::NotMet)),
        labels(&[Fail, Rerun, Abort, Take])
    );
    let all = labels(&[Fail, Rerun, Abort, UseReply, Take]);
    assert_eq!(all, ["fail", "rerun", "abort", "use-reply", "accept"]);
}

/// The list and the live states are read separately. A session that waited before any list named
/// it is asked again only if nobody knows yet what it needs.
#[test]
fn a_waiting_session_that_a_list_names_is_not_asked_twice() {
    let mut fleet = Fleet::new();
    fleet.list(&[]);
    let ask = [FleetEffect::FetchApprovals { key: key("s") }];
    assert_eq!(fleet.live(&[("s", LiveStatus::Waiting)]), ask);
    assert_eq!(fleet.list(&["s"]), ask, "nothing is known yet");
    assert!(fleet.list(&["s"]).is_empty(), "it was asked");

    let mut fleet = Fleet::new();
    fleet.list(&[]);
    fleet.live(&[("s", LiveStatus::Waiting)]);
    fleet.approvals("s", &["p"]);
    assert!(fleet.list(&["s"]).is_empty(), "it is known");
}

#[test]
fn a_need_that_changes_is_shown_as_it_is_now() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    fleet.live(&[("s", LiveStatus::Waiting)]);
    fleet.approvals("s", &["p"]);
    let changed = PolledApproval {
        prompt_id: Some("p".into()),
        command: Some("ls".into()),
        description: Some("list".into()),
        choices: vec!["deny".into()],
    };
    let effects = fleet.send(|request, at| FleetInput::Approvals {
        key: key("s"),
        request,
        approvals: vec![changed],
        at,
    });
    assert!(effects.is_empty(), "the same need");
    let need = fleet.reg.queue()[0].clone();
    assert_eq!(need.choices, ["deny"]);
    let summary = NeedSummary::Approval {
        command: "ls".into(),
        description: "list".into(),
    };
    assert_eq!(need.detail, NeedDetail::Known(summary));
}

/// A person opens a session just after its turn ended, before it is known how. It must not go on
/// looking as if it worked.
#[test]
fn a_session_opened_while_its_end_is_looked_up_comes_to_rest() {
    let mut fleet = Fleet::new();
    fleet.list(&["s"]);
    fleet.live(&[("s", LiveStatus::Working)]);
    let id = probe(&fleet.live(&[("s", LiveStatus::Idle)])).unwrap();
    assert_eq!(fleet.state("s"), Some(RowState::Working));
    fleet.foreground(Some("s"));
    assert!(fleet.probed("s", id, Outcome::Failed).is_empty());
    let row = fleet.reg.row(&key("s")).unwrap();
    assert_eq!((row.state, row.outcome), (RowState::Idle, None));
}

/// It was only shown because it waited. Once it rests it goes, but not because another profile
/// was read.
#[test]
fn a_session_outside_every_list_goes_when_it_rests() {
    let mut fleet = Fleet::new();
    fleet.list(&[]);
    fleet.live(&[("x", LiveStatus::Waiting)]);
    fleet.attach("x", SubscribedTurn::Idle, &[]);
    fleet.send(|_, at| FleetInput::Unsubscribed { key: key("x"), at });
    fleet.live_items("b", vec![]);
    assert_eq!(fleet.state("x"), Some(RowState::Idle));
    fleet.live(&[]);
    assert_eq!(fleet.state("x"), None);
}
