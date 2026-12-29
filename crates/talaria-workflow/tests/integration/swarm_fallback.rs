#![cfg(feature = "fake-gateway")]
//! A provider that stops, and the swarm goes on with the next model its charter allows: which one,
//! when it goes back, what the next try is told, and that a killed run chooses the same again.
use super::{swarm_budget::Meter, swarm_journal::*};
use crate::support::harness::*;
use futures_util::future::BoxFuture;
use proptest::prelude::*;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use talaria_workflow::{
    engine::{AgentOutcome, AgentRequest, BudgetSnapshot, EngineEvent},
    journal::{
        AdmissionGate, GateDecision, GateReason, Record, ResolutionSource, ResolvedLaunch,
        SettledTurn,
        fake_gateway::{FakeGateway, FakeOutcome, ScriptRule},
    },
    schedule::{Scheduler, SchedulerConfig},
    staffing::{
        FixtureRosterSource, PriceBook, RosterCache, RunBudget, StaffingTable, SystemClock,
        format_timestamp,
    },
    swarm::{
        Decision, SwarmOutcome,
        board::Post,
        charter::Charter,
        route::{TurnEnd, Used},
        state::{Action, Swarm},
    },
};

pub(super) const HOUR: i64 = 3_600_000;
const MINUTE: i64 = 60_000;

pub(super) fn route(model: &str, provider: &str) -> Value {
    json!({"model": model, "provider": provider, "effort": "high"})
}
/// Every role may use `one` of `a`, and after it `two` of `b` and `three` of `c`.
pub(super) fn charter(budget: Value) -> Charter {
    let role = json!({"tools": ["file"], "ladder": [[route("one", "a"), route("two", "b"), route("three", "c")]]});
    Charter::parse(&json!({
        "charter": {"goal": "Find it.", "criteria": ["It is named."]},
        "roles": {"coordinator": role, "worker": role},
        "budget": budget,
    }))
    .unwrap()
}
/// A failure with Hermes' code, at a time in milliseconds.
pub(super) fn stopped(at_ms: i64, failure: &str) -> TurnEnd {
    TurnEnd {
        at_ms,
        failure: Some(failure.into()),
        ..TurnEnd::default()
    }
}
pub(super) fn at(at_ms: i64) -> TurnEnd {
    TurnEnd {
        at_ms,
        ..TurnEnd::default()
    }
}

pub(super) struct Play {
    pub swarm: Swarm,
    pub actions: Vec<Action>,
    pub running: Vec<AgentRequest>,
    /// Who read which notes of the person, in order.
    pub reads: Vec<(String, Vec<String>)>,
}
impl Play {
    pub fn new(budget: Value) -> Self {
        Self::with(charter(budget), None)
    }
    pub fn with(charter: Charter, left: Option<BudgetSnapshot>) -> Self {
        let tip = charter.files.is_some().then(|| "start".to_owned());
        let (swarm, actions) = Swarm::open_at(1, vec![], charter, left, tip);
        let mut play = Self {
            swarm,
            actions: vec![],
            running: vec![],
            reads: vec![],
        };
        play.take(actions);
        play
    }
    pub fn take(&mut self, actions: Vec<Action>) {
        for action in &actions {
            if let Action::Start(request) = action {
                self.running.push(request.as_ref().clone());
            }
            if let Action::Post {
                by,
                post: Post::Read { notes },
            } = action
            {
                self.reads.push((by.clone(), notes.clone()));
            }
        }
        self.actions = actions;
    }
    pub fn end_as(&mut self, label: &str, outcome: &AgentOutcome, end: TurnEnd) {
        let place = self.running.iter().position(|r| r.label == label);
        let place = place.unwrap_or_else(|| panic!("{label} does not run: {:?}", self.on()));
        let turn = self.running.remove(place).swarm.unwrap();
        self.swarm.read_end(Some(end));
        let actions = self.swarm.update(turn.session, outcome);
        self.take(actions);
    }
    pub fn says(&mut self, label: &str, says: Value, at_ms: i64) {
        self.end_as(label, &AgentOutcome::Completed(says), at(at_ms));
    }
    pub fn plans(&mut self, label: &str, pieces: &[&str], at_ms: i64) {
        let pieces: Vec<Value> = pieces
            .iter()
            .map(|id| piece(id, &format!("@{id}"), &[]))
            .collect();
        self.says(label, json!({"plan": "Look.", "pieces": pieces}), at_ms);
    }
    pub fn reports(&mut self, label: &str, at_ms: i64) {
        self.says(
            label,
            json!({"summary": "It is there.", "not_done": []}),
            at_ms,
        );
    }
    pub fn fails(&mut self, label: &str, end: TurnEnd) {
        let reason = "Hermes: the usage limit is reached".into();
        self.end_as(label, &AgentOutcome::Failed { reason }, end);
    }
    /// It is this time by now.
    pub fn passes(&mut self, at_ms: i64) {
        let actions = self.swarm.passed(at_ms);
        self.take(actions);
    }
    /// What runs, and on which model.
    pub fn on(&self) -> Vec<(&str, &str)> {
        self.running
            .iter()
            .map(|r| (&*r.label, r.model.as_deref().unwrap_or_default()))
            .collect()
    }
    pub fn running(&self, label: &str) -> &AgentRequest {
        self.running.iter().find(|r| r.label == label).unwrap()
    }
    /// The lines about a change of model: whose, from, to and why.
    pub fn moved(&self) -> Vec<(String, String, String, String)> {
        let model = |route: &_| json!(route)["model"].as_str().unwrap().to_owned();
        let moved = self.actions.iter().filter_map(|action| match action {
            Action::Post {
                post:
                    Post::Route {
                        piece,
                        role,
                        from,
                        to,
                        reason,
                        ..
                    },
                ..
            } => Some((
                piece.clone().or(role.clone()).unwrap(),
                model(from),
                model(to),
                reason.clone(),
            )),
            _ => None,
        });
        moved.collect()
    }
    pub fn result(&self) -> &Value {
        match self.actions.last() {
            Some(Action::Close(closed)) => &closed.result,
            other => panic!("{other:?}"),
        }
    }
}
pub(super) fn moved(
    whose: &str,
    from: &str,
    to: &str,
    why: &str,
) -> (String, String, String, String) {
    (whose.into(), from.into(), to.into(), why.into())
}

#[test]
fn a_piece_that_was_cut_off_goes_on_with_the_next_model_and_knows_what_was_done() {
    let mut play = Play::new(json!({}));
    play.plans("coordinator #1", &["p"], 1);
    let first = play.running("@p p").call_id.digest.clone();
    let mut end = stopped(2, "rate_limit");
    end.until_ms = Some(HOUR);
    end.branch = Some(format!("talaria/wf/r/{first}-0"));
    let saved = format!("talaria/wf/r/{first}-0-saved");
    let reason = format!("the limit is reached (uncommitted work saved to branch {saved})");
    play.end_as("@p p", &AgentOutcome::Failed { reason }, end);
    assert_eq!(play.on(), [("@p p (try 2)", "two")]);
    assert_eq!(play.moved(), [moved("p", "one", "two", "rate_limit")]);
    assert!(matches!(
        &play.actions[..],
        [Action::Post { by, post: Post::Route { until_ms: Some(HOUR), .. } },
         Action::Post { post: Post::Started { attempt: 2, .. }, .. },
         Action::Start(_)] if by == "runner"
    ));
    let brief = &play.running("@p p (try 2)").prompt;
    assert!(brief.contains("because its usage limit is reached"));
    assert!(brief.contains(&format!("`git log HEAD..talaria/wf/r/{first}-0`")));
    assert!(brief.contains(&format!("`git diff HEAD...{saved}`")));

    // The coordinator sees one piece, and no round has ended in between.
    play.reports("@p p (try 2)", 3);
    let brief = &play.running("coordinator #2").prompt;
    assert_eq!(brief.matches("### p by @p").count(), 1, "{brief}");
    assert!(brief.contains("### p by @p, completed"));
    assert!(brief.contains("Tries on other models that failed before this one: 1. The last ended because its usage limit is reached."));
}

#[test]
fn a_failure_that_no_other_model_helps_with_goes_to_the_coordinator() {
    for failure in ["context_overflow", "content_policy_blocked", "made_up", ""] {
        let mut play = Play::new(json!({}));
        play.plans("coordinator #1", &["p"], 1);
        play.fails("@p p", stopped(2, failure));
        assert_eq!(play.on(), [("coordinator #2", "one")], "{failure}");
    }
    // The words of a failure decide nothing.
    let mut play = Play::new(json!({}));
    play.plans("coordinator #1", &["p"], 1);
    play.fails("@p p", at(2));
    assert_eq!(play.on(), [("coordinator #2", "one")]);
}

#[test]
fn a_limit_closes_the_model_for_everybody_until_it_ends() {
    let mut play = Play::new(json!({"at_once": 2}));
    play.plans("coordinator #1", &["p", "q", "r", "s"], 1);
    assert_eq!(play.on(), [("@p p", "one"), ("@q q", "one")]);
    let mut end = stopped(2, "rate_limit");
    end.until_ms = Some(HOUR);
    play.fails("@p p", end);
    play.reports("@q q", 3);
    assert_eq!(
        play.on(),
        [("@p p (try 2)", "two"), ("coordinator #2", "two")]
    );
    assert_eq!(
        play.moved(),
        [moved("coordinator", "one", "two", "rate_limit")]
    );
    play.says("coordinator #2", json!({"plan": "wait"}), 4);
    assert_eq!(play.on(), [("@p p (try 2)", "two"), ("@r r", "two")]);
    assert_eq!(play.moved(), [moved("worker", "one", "two", "rate_limit")]);
    // The limit is over, by the time recorded with a turn.
    play.reports("@r r", HOUR);
    play.says("coordinator #3", json!({"plan": "wait"}), HOUR + 1);
    assert_eq!(play.on(), [("@p p (try 2)", "two"), ("@s s", "one")]);
    assert_eq!(play.moved(), [moved("worker", "two", "one", "open_again")]);
}

#[test]
fn an_overload_moves_only_the_piece_it_hit() {
    let mut play = Play::new(json!({"at_once": 2}));
    play.plans("coordinator #1", &["p", "q", "r"], 1);
    play.fails("@p p", stopped(2, "overloaded"));
    play.says("@q q", json!({"summary": "x"}), 3);
    play.says("coordinator #2", json!({"plan": "wait"}), 4);
    assert_eq!(play.on(), [("@p p (try 2)", "two"), ("@r r", "one")]);
}

#[test]
fn a_provider_without_credit_or_sign_in_stays_closed_for_all_its_models() {
    let ladder = json!([[route("one", "a"), route("four", "a"), route("two", "b")]]);
    let role = json!({"tools": ["file"], "ladder": ladder});
    let charter = Charter::parse(&json!({
        "charter": {"goal": "g", "criteria": ["c"]}, "roles": {"coordinator": role, "worker": role},
    }))
    .unwrap();
    for (failure, next) in [
        ("billing", "two"),
        ("auth", "two"),
        ("rate_limit", "four"),
        ("model_not_found", "four"),
    ] {
        let mut play = Play::with(charter.clone(), None);
        play.fails("coordinator #1", stopped(1, failure));
        assert_eq!(play.on(), [("coordinator #1 (try 2)", next)], "{failure}");
        // However much time goes by.
        play.plans("coordinator #1 (try 2)", &["p"], 100 * HOUR);
        assert_eq!(play.on(), [("@p p", next)], "{failure}");
        // A resume is what tries it again.
        play.swarm.resumed();
        play.reports("@p p", 100 * HOUR + 1);
        assert_eq!(play.on(), [("coordinator #2", "one")], "{failure}");
    }
}

#[test]
fn the_coordinator_falls_back_in_the_same_round_and_reads_everything_again() {
    let mut play = Play::new(json!({"stall": 1}));
    play.plans("coordinator #1", &["p"], 1);
    play.reports("@p p", 2);
    for (label, next) in [
        ("coordinator #2", "coordinator #2 (try 2)"),
        ("coordinator #2 (try 2)", "coordinator #2 (try 3)"),
    ] {
        play.fails(label, stopped(3, "server_error"));
        let brief = &play.running(next).prompt;
        let new = brief.split("## New results").nth(1).expect(brief);
        assert!(new.contains("### p by @p, completed"));
        // It is no turn that could not be used, and no round without progress.
        assert!(!brief.contains("## About your last turn"));
        assert!(play.swarm.asking().is_none());
    }
    assert_eq!(play.on(), [("coordinator #2 (try 3)", "three")]);
    // Nothing is left to try, so it goes as it does without a fallback.
    play.fails("coordinator #2 (try 3)", stopped(4, "server_error"));
    let brief = &play.running("coordinator #3").prompt;
    assert!(brief.contains("## About your last turn"), "{brief}");
    assert_eq!(play.on(), [("coordinator #3", "one")]);
}

#[test]
fn a_piece_that_failed_on_every_model_has_failed() {
    let mut play = Play::new(json!({}));
    play.plans("coordinator #1", &["p"], 1);
    for label in ["@p p", "@p p (try 2)", "@p p (try 3)"] {
        play.fails(label, stopped(2, "timeout"));
    }
    assert_eq!(play.on(), [("coordinator #2", "one")]);
    let brief = &play.running("coordinator #2").prompt;
    assert!(brief.contains("### p by @p, failed"));
    assert!(brief.contains("failed before this one: 2."));
}

#[test]
fn a_try_that_no_model_worked_on_costs_no_turn() {
    // One worker turn, and the final one.
    let mut play = Play::new(json!({"turns": 3}));
    play.plans("coordinator #1", &["p"], 1);
    let free = |failure| TurnEnd {
        unpaid: true,
        ..stopped(2, failure)
    };
    play.fails("@p p", free("rate_limit"));
    play.fails("@p p (try 2)", free("auth"));
    assert_eq!(play.on(), [("@p p (try 3)", "three")]);
    play.reports("@p p (try 3)", 3);
    let brief = &play.running("coordinator #2").prompt;
    assert!(
        brief.contains("Turns left, yours included: 1 of 3."),
        "{brief}"
    );
    assert!(brief.contains("## This is your final turn"));
    // The final turn falls back too, and is still the final one.
    play.fails("coordinator #2", free("overloaded"));
    let next = play.running("coordinator #2 (try 2)");
    assert!(next.prompt.contains("## This is your final turn"));
    // Nobody knows when its limit ends, so it may be over. The sign-in of the other is not.
    assert_eq!(next.model.as_deref(), Some("one"));
}

/// What Hermes says of a provider that is down: a session, and no token of it.
#[test]
fn a_failure_without_tokens_is_not_tried_again_on_the_same_model() {
    let codes = [
        "server_error",
        "overloaded",
        "timeout",
        "rate_limit",
        "auth",
    ];
    for (failure, until_ms) in codes
        .into_iter()
        .flat_map(|code| [(code, None), (code, Some(HOUR))])
    {
        let mut play = Play::new(json!({"turns": 5}));
        play.plans("coordinator #1", &["p"], 1);
        let mut on = Vec::new();
        while let Some(turn) = play.running.iter().find(|r| r.label.starts_with("@p")) {
            on.push(turn.model.clone().unwrap());
            let label = turn.label.clone();
            let end = TurnEnd {
                unpaid: true,
                until_ms,
                ..stopped(2, failure)
            };
            play.fails(&label, end);
        }
        assert_eq!(on, ["one", "two", "three"], "{failure}");
        // The coordinator has the same models. If they are closed, nobody can go on.
        // A limit without a known end may be over, so that is tried once more.
        let is_closed = failure == "auth" || failure == "rate_limit" && until_ms.is_some();
        assert_eq!(play.running.is_empty(), is_closed, "{failure}");
        assert_eq!(play.swarm.asking().is_some(), is_closed, "{failure}");
    }
}

/// The roles have lists of their own, so a worker with one model is as it was.
#[test]
fn a_role_with_one_model_does_not_fall_back() {
    let role = |routes: Value| json!({"tools": ["file"], "ladder": [routes]});
    let charter = Charter::parse(&json!({
        "charter": {"goal": "g", "criteria": ["c"]},
        "roles": {
            "coordinator": role(json!([route("one", "a"), route("two", "b")])),
            "worker": role(json!([route("one", "a")])),
        },
    }))
    .unwrap();
    for failure in ["rate_limit", "server_error", "auth", "billing"] {
        let mut play = Play::with(charter.clone(), None);
        play.plans("coordinator #1", &["p"], 1);
        assert!(!play.running[0].swarm.as_ref().unwrap().others);
        let end = TurnEnd {
            unpaid: true,
            ..stopped(2, failure)
        };
        play.fails("@p p", end);
        assert!(play.on()[0].0.starts_with("coordinator #2"), "{failure}");
    }
}

#[test]
fn a_piece_waits_for_a_limited_model_that_it_has_not_tried() {
    let mut play = Play::new(json!({"at_once": 4}));
    play.plans("coordinator #1", &["p", "q"], 1);
    let limited = |at_ms, until| TurnEnd {
        until_ms: Some(until),
        ..stopped(at_ms, "rate_limit")
    };
    play.fails("@p p", limited(2, 4 * MINUTE + 1));
    play.fails("@p p (try 2)", limited(3, 4 * MINUTE));
    play.fails("@p p (try 3)", limited(4, 3 * MINUTE));
    play.fails("@q q", limited(5, 4 * MINUTE + 1));
    assert_eq!(play.on(), []);
    assert_eq!(play.swarm.opens_at(), Some(3 * MINUTE));
    play.passes(3 * MINUTE);
    assert!(play.on().contains(&("@q q (try 2)", "three")));
}

#[test]
fn work_that_failed_everywhere_leads_to_what_was_committed() {
    let mut play = Play::new(json!({}));
    play.plans("coordinator #1", &["p"], 1);
    for (label, branch) in [
        ("@p p", "b1"),
        ("@p p (try 2)", "b2"),
        ("@p p (try 3)", "b3"),
    ] {
        let end = TurnEnd {
            branch: Some(branch.into()),
            ..stopped(2, "timeout")
        };
        play.fails(label, end);
    }
    let brief = &play.running("coordinator #2").prompt;
    for branch in ["b1", "b2"] {
        assert!(brief.contains(&format!("committed is on branch {branch}.")));
    }
}

/// What a swarm goes on by.
enum Told {
    Ended(u32, AgentOutcome, Box<TurnEnd>),
    Answer(Decision, ResolutionSource),
    Time(i64),
}
proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 2_000, ..ProptestConfig::default() })]

    /// Whatever fails and whenever: the swarm goes on or ends, and keeps to what was approved.
    #[test]
    fn a_swarm_with_fallbacks_keeps_its_limits_and_can_be_played_again(
        turns in 2u32..14, at_once in 1usize..5, stall in 1u32..5,
        lists in (1usize..4, 1usize..4),
        steps in prop::collection::vec((any::<u8>(), 0usize..14, any::<bool>(), 0i64..40, 0u8..4), 300),
    ) {
        const CODES: [&str; 8] = ["rate_limit", "billing", "auth", "model_not_found", "server_error", "overloaded", "timeout", "context_overflow"];
        let routes = [route("one", "a"), route("two", "b"), route("four", "a")];
        let role = |n: usize| json!({"tools": ["file"], "ladder": [routes[..n]]});
        let charter = Charter::parse(&json!({
            "charter": {"goal": "g", "criteria": ["c"]},
            "roles": {"coordinator": role(lists.0), "worker": role(lists.1)},
            "budget": {"turns": turns, "at_once": at_once, "stall": stall},
        })).unwrap();
        let mut play = Play::with(charter.clone(), None);
        let (mut paid, mut now, mut named, mut asks) = (0, 0, 0, 0);
        let (mut all, mut deliveries) = (vec![play.actions.clone()], Vec::new());
        let mut steps = steps.into_iter();
        loop {
            if matches!(play.actions.last(), Some(Action::Close(_))) {
                prop_assert!(play.running.is_empty());
                break;
            }
            if let Some(at_ms) = play.swarm.opens_at()
                && (play.running.is_empty() || steps.as_slice().first().is_some_and(|s| s.0 % 4 == 0))
            {
                now = now.max(at_ms);
                deliveries.push(Told::Time(now));
                play.passes(now);
                all.push(play.actions.clone());
                prop_assert!(play.swarm.opens_at().is_none_or(|at| at > now));
                continue;
            }
            if play.running.is_empty() {
                let Some(ask) = play.swarm.asking().cloned() else {
                    prop_assert!(false, "nothing runs");
                    break;
                };
                // Goes on twice, and then the person has enough.
                asks += 1;
                let answer = match (asks, ask.until_ms) {
                    (3.., _) => (Decision::Fail, ResolutionSource::Operator),
                    (_, Some(_)) if asks == 1 => (Decision::Rerun, ResolutionSource::Reopened),
                    _ => (Decision::Rerun, ResolutionSource::Operator),
                };
                deliveries.push(Told::Answer(answer.0, answer.1));
                let actions = play.swarm.answered(answer.0, answer.1);
                play.take(actions);
                all.push(play.actions.clone());
                continue;
            }
            prop_assert!(play.running.len() <= at_once);
            prop_assert!(paid + play.running.len() as u32 <= turns);
            let members: std::collections::BTreeSet<_> = play.running.iter().map(|r| &r.swarm.as_ref().unwrap().member).collect();
            prop_assert_eq!(members.len(), play.running.len());
            let Some((pick, code, flag, wait, new)) = steps.next() else {
                prop_assert!(false, "it does not end");
                break;
            };
            // Now and then the clock is put right.
            now = if new == 3 { wait } else { now + wait };
            let turn = play.running[pick as usize % play.running.len()].clone();
            let place = turn.swarm.clone().unwrap();
            let (outcome, end) = match CODES.get(code) {
                Some(code) => {
                    let given_back = flag && place.others && matches!(*code, "rate_limit" | "billing");
                    let end = TurnEnd { until_ms: (new % 2 == 0).then_some(now + wait), given_back, unpaid: flag, ..stopped(now, code) };
                    (AgentOutcome::Failed { reason: "x".into() }, end)
                }
                None if place.piece.is_some() => (AgentOutcome::Completed(json!({"summary": "s"})), at(now)),
                None if new == 0 => (AgentOutcome::Completed(json!({"done": true, "answer": "yes"})), at(now)),
                None => {
                    let pieces: Vec<_> = (0..new).map(|n| { named += 1; piece(&format!("p{named}"), &format!("@w{n}"), &[]) }).collect();
                    (AgentOutcome::Completed(json!({"pieces": pieces})), at(now))
                }
            };
            paid += u32::from(!end.unpaid);
            deliveries.push(Told::Ended(place.session, outcome.clone(), Box::new(end.clone())));
            play.end_as(&turn.label, &outcome, end);
            all.push(play.actions.clone());
        }
        let (mut again, first) = Swarm::open(1, vec![], charter);
        let mut replayed = vec![first];
        for delivery in deliveries {
            let (session, outcome, end) = match delivery {
                Told::Ended(session, outcome, end) => (session, outcome, end),
                Told::Answer(answer, source) => {
                    replayed.push(again.answered(answer, source));
                    continue;
                }
                Told::Time(at_ms) => {
                    replayed.push(again.passed(at_ms));
                    continue;
                }
            };
            // As a journal line gives it back.
            again.read_end(serde_json::from_value(json!(end)).unwrap());
            replayed.push(again.update(session, &outcome));
        }
        prop_assert_eq!(all, replayed);
    }
}

#[test]
fn a_try_that_a_model_worked_on_counts_and_the_last_turn_stays_with_the_coordinator() {
    let mut play = Play::new(json!({"turns": 3}));
    play.plans("coordinator #1", &["p"], 1);
    play.fails("@p p", stopped(2, "rate_limit"));
    // A second try would take the turn that the answer needs.
    assert_eq!(play.on(), [("coordinator #2", "two")]);
    assert!(
        play.running("coordinator #2")
            .prompt
            .contains("## This is your final turn")
    );
    // Also when two pieces compete for the one turn that is left.
    let mut play = Play::new(json!({"turns": 5, "at_once": 3}));
    play.plans("coordinator #1", &["p", "q"], 1);
    play.fails("@p p", stopped(2, "rate_limit"));
    play.fails("@q q", stopped(3, "rate_limit"));
    assert_eq!(play.on()[0], ("@p p (try 2)", "two"));
    play.reports("@p p (try 2)", 4);
    let (label, _) = play.on()[0];
    assert!(label.starts_with("coordinator"), "{label}");
    let label = label.to_owned();
    play.says(&label, json!({"answer": "As far as it got."}), 5);
    assert_eq!(play.result()["answer"], "As far as it got.");
    assert_eq!(play.result()["status"], json!(SwarmOutcome::Stuck));
}

#[test]
fn work_that_was_only_given_back_waits_for_the_first_model_that_opens() {
    let mut play = Play::new(json!({}));
    let given_back = |failure, until| TurnEnd {
        unpaid: true,
        given_back: true,
        until_ms: until,
        ..stopped(1, failure)
    };
    play.fails("coordinator #1", given_back("rate_limit", Some(3 * MINUTE)));
    play.fails(
        "coordinator #1 (try 2)",
        given_back("rate_limit", Some(2 * MINUTE)),
    );
    assert_eq!(play.on(), [("coordinator #1 (try 3)", "three")]);
    play.fails(
        "coordinator #1 (try 3)",
        given_back("rate_limit", Some(4 * MINUTE)),
    );
    // Now it is known which one opens first, and it waits for that.
    assert_eq!(play.on(), []);
    assert_eq!(play.swarm.opens_at(), Some(2 * MINUTE));
    play.passes(2 * MINUTE);
    assert_eq!(play.on(), [("coordinator #1 (try 4)", "two")]);
    let brief = &play.running[0].prompt;
    assert!(!brief.contains("## What was begun before"), "{brief}");
}

#[test]
fn a_model_that_the_charter_does_not_list_is_shown() {
    let mut play = Play::new(json!({}));
    let used = Used {
        model: "nine".into(),
        provider: "z".into(),
    };
    let end = TurnEnd {
        outside: Some(used.clone()),
        ..at(1)
    };
    let says = json!({"plan": "Look.", "pieces": [piece("p", "@p", &[])]});
    play.end_as("coordinator #1", &AgentOutcome::Completed(says), end);
    let Action::Post { by, post } = &play.actions[0] else {
        panic!("{:?}", play.actions);
    };
    assert_eq!(by, "runner");
    assert_eq!(
        json!(post),
        json!({"type": "outside", "role": "coordinator", "model": "nine", "provider": "z"})
    );
}

/// A later version can move work in a way that this one does not know.
#[test]
fn a_move_of_a_later_version_can_be_read() {
    let line = json!({"type": "route", "kind": "down", "piece": "p", "from": route("one", "a"), "to": "strong", "reason": "failed"});
    let post: Post = serde_json::from_value(line).unwrap();
    assert!(matches!(post, Post::Route { piece: Some(piece), .. } if piece == "p"));
}

// The same on the real journal.

pub(super) const LADDER: &str = "[[{model: 'one', provider: 'a', effort: 'high'}, {model: 'two', provider: 'b', effort: 'low'}]]";
pub(super) fn script() -> String {
    source(&format!(
        "return await swarm({{charter: {{goal: 'Find it.', criteria: ['It is named.']}},
          roles: {{coordinator: {{tools: ['file'], ladder: {LADDER}}}, worker: {{tools: ['file'], ladder: {LADDER}}}}}}})"
    ))
}
/// `one` stops in the middle of the piece, and everything after it is done by `two`.
pub(super) fn answers() -> Vec<ScriptRule> {
    let on = |model: &str, mut rule: ScriptRule| {
        rule.model = Some(model.into());
        rule.meta = json!({"model": model, "provider": if model == "one" { "a" } else { "b" }});
        rule
    };
    let mut limited = on("one", rule("@p p", "the limit is reached", 0, None));
    limited.outcome = FakeOutcome::Failed;
    limited.meta["failure_reason"] = json!("rate_limit");
    limited.meta["failure_resets_at"] = json!(4_000_000_000.5);
    vec![
        on(
            "one",
            rule("coordinator #1", &plan(&[piece("p", "@p", &[])]), 0, None),
        ),
        limited,
        on("two", rule("@p p (try 2)", &found("There."), 0, None)),
        on(
            "two",
            rule("coordinator #2", &done("It is there."), 0, None),
        ),
    ]
}
pub(super) fn posts(harness: &Harness) -> Vec<Value> {
    let lines = board(harness);
    let lines = lines.split(|b| *b == b'\n').filter(|line| !line.is_empty());
    lines
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_limit_moves_the_piece_and_then_the_coordinator() {
    let script = script();
    let harness = swarm_run(&script, answers());
    let ran = harness.run_with(&script, Purse).await;
    assert_eq!(result(ran.outcome)["status"], "done");
    let moves = posts(&harness);
    let moves: Vec<_> = moves.iter().filter(|l| l["type"] == "route").collect();
    assert_eq!(moves.len(), 2, "{moves:?}");
    assert_eq!(moves[0]["piece"], "p");
    assert_eq!(moves[0]["kind"], "sideways");
    assert_eq!(moves[0]["until_ms"], 4_000_000_000_500_i64);
    assert_eq!(moves[1]["role"], "coordinator");
    assert!(posts(&harness).iter().all(|l| l["type"] != "outside"));
}

/// Only the verifier has a second route, and its first one is at its limit.
#[tokio::test(start_paused = true)]
async fn a_limit_moves_the_verdict_when_only_the_verifier_has_another_route() {
    let one = "[[{model: 'one', provider: 'a', effort: 'high'}]]";
    let script = script().replace(LADDER, one).replace(
        "worker:",
        &format!("verifier: {{tools: ['file'], ladder: {LADDER}}}, worker:"),
    );
    let on = |model: &str, mut rule: ScriptRule| {
        rule.model = Some(model.into());
        rule
    };
    let mut limited = on("one", rule("verifier #1", "the limit is reached", 0, None));
    limited.outcome = FakeOutcome::Failed;
    limited.meta = json!({"failure_reason": "rate_limit", "failure_resets_at": 4_000_000_000.5});
    let found = json!({"plan": "x", "done": true, "answer": "It is there."});
    let met = json!({"criteria": [
        {"criterion": 1, "says": "met", "looked_at": "it", "missing": ""}
    ]});
    let harness = swarm_run(
        &script,
        vec![
            on("one", rule("coordinator #1", &found.to_string(), 0, None)),
            limited,
            on(
                "two",
                rule("verifier #1 (try 2)", &met.to_string(), 0, None),
            ),
        ],
    );
    let ran = harness.run_with(&script, Purse).await;
    let result = result(ran.outcome);
    assert_eq!(result["status"], "done", "{result}");
    let posts = posts(&harness);
    let moves: Vec<_> = posts.iter().filter(|l| l["type"] == "route").collect();
    assert_eq!(moves.len(), 1, "{moves:?}");
    assert_eq!(moves[0]["role"], "verifier");
    let verdicts = posts.iter().filter(|l| l["type"] == "verdict");
    assert_eq!(verdicts.count(), 1);
}

/// Kill the run after every single line of its journal. Whatever it had chosen, it goes on with.
#[tokio::test(start_paused = true)]
async fn a_resume_uses_the_recorded_route_without_reading_the_catalogue() {
    let script = script();
    let whole = swarm_run(&script, answers());
    whole.run_with(&script, Purse).await;
    let lines = whole.records().len();
    let wanted = posts(&whole);
    assert!(lines > 20);
    for kill in 1..lines {
        let harness = swarm_run(&script, answers());
        if drive(&harness, &script, kill).await.is_some() {
            continue;
        }
        let resumed = harness.run_with(&script, Purse).await;
        assert_eq!(result(resumed.outcome)["status"], "done", "{kill}");
        assert_eq!(posts(&harness), wanted, "{kill}");
        let twice: BTreeMap<_, _> = asked(&harness)
            .into_iter()
            .filter(|(_, n)| *n > 1)
            .collect();
        assert_eq!(twice, BTreeMap::new(), "{kill}");
    }
}

/// The board of a run whose sign-in failed, was put right, and is resumed twice.
#[tokio::test(start_paused = true)]
async fn a_resume_tries_again_what_a_person_may_have_put_right() {
    let script = script();
    let mut rules = answers();
    rules[1].meta = json!({"failure_reason": "auth"});
    rules[3].hold = Some("later".into());
    let mut last = rules[3].clone();
    rules[3].final_text = plan(&[piece("q", "@q", &[])]);
    last.model = Some("one".into());
    last.hold = None;
    last.label = Some("coordinator #3".into());
    let mut second = rule("@q q", &found("Also."), 0, None);
    second.model = Some("one".into());
    rules.extend([second, last]);
    let harness = swarm_run(&script, rules);
    // Killed while the coordinator works on the fallback.
    let ended = Until::Ended("@p p (try 2)", 1);
    let gateway = harness.gateway.clone();
    assert!(
        drive_until(&harness, &script, ended, gateway, Purse)
            .await
            .is_none()
    );
    harness.gateway.release("later");
    let killed = Until::Ended("@q q", 1);
    let gateway = harness.gateway.clone();
    assert!(
        drive_until(&harness, &script, killed, gateway, Purse)
            .await
            .is_none()
    );
    let resumed = harness.run_with(&script, Purse).await;
    assert_eq!(result(resumed.outcome)["status"], "done");
    let models: Vec<_> = harness
        .records()
        .into_iter()
        .filter_map(|line| match line.record {
            Record::CallIntent { label, launch, .. } => Some((label, launch.model)),
            _ => None,
        })
        .collect();
    let on = |label: &str| {
        let on = models.iter().filter(|(l, _)| l == label);
        on.map(|(_, model)| model.as_str()).collect::<Vec<_>>()
    };
    assert_eq!(on("coordinator #2"), ["two"], "{models:?}");
    assert_eq!(on("@q q"), ["one"], "{models:?}");
}

/// The clock was ahead for one turn. A limit that ends before that time is a limit all the same.
#[test]
fn a_clock_that_was_wrong_for_a_while_closes_no_model_for_good() {
    let mut play = Play::new(json!({"at_once": 1}));
    play.plans("coordinator #1", &["p", "q"], 10 * HOUR);
    let limited = TurnEnd {
        until_ms: Some(2 * HOUR),
        ..stopped(HOUR, "rate_limit")
    };
    play.fails("@p p", limited);
    assert_eq!(play.on(), [("@p p (try 2)", "two")]);
    play.reports("@p p (try 2)", HOUR + 1);
    assert_eq!(play.on(), [("coordinator #2", "two")]);
    play.says("coordinator #2", json!({"plan": "wait"}), 3 * HOUR);
    assert_eq!(play.on(), [("@q q", "one")]);
}

/// Refuses to start anything on `one`, as a scheduler does whose provider is limited.
#[derive(Clone)]
struct Limited;
impl AdmissionGate for Limited {
    fn acquire(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        reason: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        if launch.model == "one" && request.swarm.as_ref().is_some_and(|turn| turn.others) {
            let until_ms = Some(4_000_000_000_000);
            return Box::pin(async move {
                GateDecision::GiveBack {
                    failure: "rate_limit",
                    until_ms,
                }
            });
        }
        Purse.acquire(request, launch, reason)
    }
    fn budget(&self) -> BudgetSnapshot {
        Purse.budget()
    }
}

#[tokio::test(start_paused = true)]
async fn a_queued_turn_is_given_back_when_its_provider_is_limited() {
    let script = script();
    let mut rules = answers();
    rules.remove(1);
    for rule in &mut rules {
        rule.model = Some("two".into());
        let label = rule.label.as_mut().unwrap();
        *label = label.replace(" (try 2)", "");
    }
    rules[0].label = Some("coordinator #1 (try 2)".into());
    let whole = swarm_run(&script, rules.clone());
    let ran = whole.run_with(&script, Limited).await;
    assert_eq!(result(ran.outcome)["status"], "done");
    let wanted = posts(&whole);
    let moves = wanted.iter().filter(|l| l["type"] == "route").count();
    assert_eq!(moves, 2, "{wanted:#?}");
    // Nothing was sent for the turn that was given back.
    assert_eq!(whole.gateway.stats().sessions, 3);
    for kill in 1..whole.records().len() {
        let harness = swarm_run(&script, rules.clone());
        let gateway: FakeGateway = harness.gateway.clone();
        if drive_with(&harness, &script, kill, gateway, Limited)
            .await
            .is_some()
        {
            continue;
        }
        let resumed = harness.run_with(&script, Limited).await;
        assert_eq!(result(resumed.outcome)["status"], "done", "{kill}");
        assert_eq!(posts(&harness), wanted, "{kill}");
    }
}

/// Hermes went on with a model of its own, and the answer came from that.
#[tokio::test(start_paused = true)]
async fn a_model_that_hermes_took_by_itself_is_on_the_board() {
    let script = script();
    let mut rules = answers();
    rules[0].meta = json!({"model": "vendor/nine", "provider": "z"});
    // Another way to write a model that is on the list.
    rules[2].meta = json!({"model": "vendor/Two", "provider": "b"});
    let harness = swarm_run(&script, rules);
    harness.run_with(&script, Purse).await;
    let lines = posts(&harness);
    let outside: Vec<_> = lines.iter().filter(|l| l["type"] == "outside").collect();
    assert_eq!(outside.len(), 1, "{outside:?}");
    assert_eq!(outside[0]["model"], "vendor/nine");
    assert_eq!(outside[0]["role"], "coordinator");
}

pub(super) fn models(harness: &Harness) -> Vec<(String, String)> {
    let records = harness.records().into_iter();
    let calls = records.filter_map(|line| match line.record {
        Record::CallIntent { label, launch, .. } => Some((label, launch.model)),
        _ => None,
    });
    calls.collect()
}

/// A provider that is down answers with an error and no tokens. The receipt has to count as a
/// failure there, and not as a turn that only waited.
#[tokio::test(start_paused = true)]
async fn a_provider_that_is_down_is_left_after_one_session() {
    for failure in ["server_error", "timeout", "auth"] {
        let script = script();
        let mut rules = answers();
        rules[1].meta = json!({"failure_reason": failure});
        rules[1].usage = json!({"input_tokens": 0, "output_tokens": 0, "total_tokens": 0});
        for rule in &mut rules[2..] {
            rule.model = None;
        }
        let harness = swarm_run(&script, rules);
        let ran = harness.run_with(&script, Purse).await;
        assert_eq!(result(ran.outcome)["status"], "done", "{failure}");
        assert_eq!(harness.gateway.stats().sessions, 4, "{failure}");
        let models = models(&harness);
        assert_eq!(
            models[2],
            ("@p p (try 2)".into(), "two".into()),
            "{failure}"
        );
    }
}

/// The first of two swarms closed a route, a resume opened it again, and the second swarm was
/// open when the run was killed once more.
#[tokio::test(start_paused = true)]
async fn what_a_resume_opened_in_an_earlier_swarm_is_replayed() {
    let script = script();
    let swarm = script.split("return await ").nth(1).unwrap();
    let script = source(&format!(
        "const first = await {swarm}; const second = await {swarm}; return [first, second];"
    ));
    let mut signed_out = rule("@p p", "no sign-in", 0, None);
    signed_out.model = Some("one".into());
    signed_out.outcome = FakeOutcome::Failed;
    signed_out.meta = json!({"failure_reason": "auth"});
    let rules = vec![
        rule("coordinator #1", &plan(&[piece("p", "@p", &[])]), 0, None),
        signed_out,
        rule("@p p (try 2)", &found("There."), 0, None),
        rule("coordinator #2", &plan(&[piece("q", "@q", &[])]), 0, None),
        rule("@q q", &found("Also."), 0, None),
        rule("coordinator #3", &done("It is there."), 0, None),
    ];
    let mut replayed = 0;
    for first in (24..90).step_by(3) {
        for second in [45, 60, 80] {
            let harness = swarm_run(&script, rules.clone());
            if drive(&harness, &script, first).await.is_some()
                || drive(&harness, &script, second).await.is_some()
            {
                continue;
            }
            let lines = std::fs::read_to_string(&harness.log.path).unwrap();
            replayed += usize::from(
                lines.contains("swarm_resumed") && lines.matches("\"swarm_opened\"").count() > 2,
            );
            let ran = harness.run_with(&script, Purse).await;
            assert_eq!(result(ran.outcome)[1]["status"], "done", "{first} {second}");
        }
    }
    assert!(replayed > 3, "{replayed}");
}

/// The only open model cannot be used at all. The one whose limit ends is waited for.
#[tokio::test(start_paused = true)]
async fn a_model_that_cannot_be_used_does_not_keep_a_run_from_one_that_opens_again() {
    let ladder = "[['good', 'bad']]";
    let script = source(&format!(
        "return await swarm({{charter: {{goal: 'g', criteria: ['c']}}, roles: {{coordinator: {{tools: ['file'], ladder: {ladder}}}, worker: {{tools: ['file'], ladder: {ladder}}}}}}})"
    ));
    let mut limited = rule("@p p", "the limit is reached", 0, None);
    limited.outcome = FakeOutcome::Failed;
    limited.meta = json!({"failure_reason": "rate_limit", "failure_resets_at": seconds() + 200.0});
    let rules = vec![
        rule("coordinator #1", &plan(&[piece("p", "@p", &[])]), 0, None),
        limited,
        rule("coordinator #2", &plan(&[]), 0, None),
        rule("@p p (try 3)", &found("There."), 0, None),
        rule("coordinator #3", &done("It is there."), 0, None),
    ];
    let mut harness = swarm_run(&script, rules);
    harness.resolver.tiers.insert("good".into(), "one".into());
    harness.resolver.broken.insert("bad".into());
    let ran = harness.run_with(&script, Purse).await;
    let result = result(ran.outcome);
    assert_eq!(result["status"], "done", "{result}");
    assert_eq!(result["pieces"][0]["outcome"], "completed", "{result}");
}

/// Lets a turn start once and gives its restart back.
#[derive(Clone, Default)]
struct OnlyOnce(Arc<std::sync::atomic::AtomicUsize>);
impl AdmissionGate for OnlyOnce {
    fn acquire(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        reason: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        let before = || self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if request.label == "@p p" && before() > 0 {
            return Box::pin(async {
                GateDecision::GiveBack {
                    failure: "rate_limit",
                    until_ms: None,
                }
            });
        }
        Purse.acquire(request, launch, reason)
    }
    fn budget(&self) -> BudgetSnapshot {
        Purse.budget()
    }
    fn authorise_restart(
        &self,
        _: &AgentRequest,
        _: &ResolvedLaunch,
        _: &SettledTurn,
        _: u32,
        _: u32,
        _: u32,
    ) -> bool {
        true
    }
}

#[tokio::test(start_paused = true)]
async fn a_paid_attempt_whose_restart_is_given_back_was_a_turn() {
    let script = script();
    let mut rules = answers();
    rules[1].meta = json!({"failure_reason": "context_overflow"});
    let harness = swarm_run(&script, rules);
    harness.run_with(&script, OnlyOnce::default()).await;
    let ends: Vec<_> = harness
        .records()
        .into_iter()
        .filter_map(|line| match line.record {
            Record::Engine {
                event: Some(EngineEvent::AgentFinished { end: Some(end), .. }),
                ..
            } if end.given_back => Some(*end),
            _ => None,
        })
        .collect();
    assert_eq!(ends.len(), 1);
    assert!(!ends[0].unpaid);
    assert!(ends[0].branch.is_some());
}

/// The sign-in failed, and then the budget ran low while a piece was still at work. Whoever puts
/// both right and resumes the run wants the first model back, so the turn that the new budget
/// starts at once is on that one already. A run that is killed after that does the same again.
#[tokio::test(start_paused = true)]
async fn a_new_budget_starts_work_on_a_model_that_the_resume_opened() {
    let script = script();
    let mut signed_out = rule("@p p", "no sign-in", 0, None);
    signed_out.outcome = FakeOutcome::Failed;
    signed_out.meta = json!({"failure_reason": "auth"});
    let pieces = [piece("p", "@p", &[]), piece("q", "@q", &[])];
    let rules = vec![
        rule("coordinator #1", &plan(&pieces), 0, None),
        signed_out,
        rule("@p p (try 2)", &found("There."), 0, Some("slow")),
        rule("@q q", &found("Also."), 0, Some("quick")),
        rule("coordinator #2", &plan(&[]), 0, None),
        rule("coordinator #3", &done("It is there."), 0, None),
    ];
    let gateway = |harness: &Harness| harness.gateway.clone();
    let killed = async || {
        let harness = swarm_run(&script, rules.clone());
        // Every start costs 100. After four of them only the final turn may start.
        let purse = Meter::new(420);
        let release = async {
            Ends::of(&harness.log).until("@p p").await;
            until_recorded(&harness.dir, || {
                asked(&harness).contains_key("@p p (try 2)")
            })
            .await;
            harness.gateway.release("quick");
        };
        let until = Until::Ended("@q q", 1);
        let run = drive_until(&harness, &script, until, gateway(&harness), purse.clone());
        assert!(beside(release, run).await.is_none());
        (harness, purse.raised_to(5_000))
    };
    let resumed = async |harness: &Harness, purse: Meter| {
        let release = async {
            Ends::of(&harness.log).until("coordinator #2").await;
            harness.gateway.release("slow");
        };
        beside(release, harness.run_with(&script, purse)).await
    };
    let (harness, purse) = killed().await;
    let before = harness.records().len();
    let ran = resumed(&harness, purse).await;
    assert_eq!(result(ran.outcome)["status"], "done");
    let models = models(&harness);
    let on = |label: &str| models.iter().find(|(l, _)| l == label).unwrap().1.clone();
    assert_eq!(
        (on("@p p (try 2)"), on("coordinator #2")),
        ("two".into(), "one".into())
    );
    let wanted = posts(&harness);
    for kill in 1..harness.records().len() - before {
        let (harness, purse) = killed().await;
        let release = async {
            Ends::of(&harness.log).until("coordinator #2").await;
            harness.gateway.release("slow");
        };
        let run = drive_with(&harness, &script, kill, gateway(&harness), purse.clone());
        if beside(release, run).await.is_none() {
            let ran = resumed(&harness, purse).await;
            assert_eq!(result(ran.outcome)["status"], "done", "{kill}");
        }
        assert_eq!(posts(&harness), wanted, "{kill}");
    }
}

pub(super) fn seconds() -> f64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.unwrap().as_secs_f64()
}
fn without_tokens() -> Value {
    json!({"input_tokens": 0, "output_tokens": 0, "total_tokens": 0})
}

/// Some providers report no usage. Their answers count, or the turns of the charter mean nothing.
#[tokio::test(start_paused = true)]
async fn an_answer_without_tokens_is_a_turn() {
    let script = script().replace("}}})", "}}, budget: {turns: 4, stall: 50}})");
    assert!(script.contains("turns: 4"));
    let mut rules = Vec::new();
    for turn in 1..=9 {
        let id = format!("p{turn}");
        let next = plan(&[piece(&id, "@w", &[])]);
        rules.push(rule(&format!("coordinator #{turn}"), &next, 0, None));
        rules.push(rule(&format!("@w {id}"), &found("There."), 0, None));
    }
    for rule in &mut rules {
        rule.usage = without_tokens();
    }
    let harness = swarm_run(&script, rules);
    let ran = harness.run_with(&script, Purse).await;
    assert_eq!(result(ran.outcome)["status"], "stuck");
    assert_eq!(harness.gateway.stats().sessions, 4);
}

/// Killed after a failure was recorded and before the swarm heard of it. By the time of the resume
/// the limit is over, or the person has signed in again.
#[tokio::test(start_paused = true)]
async fn a_failure_that_is_heard_of_after_the_resume_does_not_keep_the_model_closed() {
    // Long enough that a busy machine records the failure before the limit is over. One that comes
    // later has a wrong clock to the swarm, and closes the model for a minute.
    for (failure, resets_in) in [("rate_limit", Some(3.0)), ("auth", None)] {
        let script = script();
        let mut stops = rule("@p p", "it stopped", 0, None);
        stops.model = Some("one".into());
        stops.outcome = FakeOutcome::Failed;
        stops.usage = without_tokens();
        let rules = [
            rule("coordinator #1", &plan(&[piece("p", "@p", &[])]), 0, None),
            rule("@p p (try 2)", &found("There."), 0, None),
            rule("coordinator #2", &plan(&[piece("q", "@q", &[])]), 0, None),
            rule("@q q", &found("Also."), 0, None),
            rule("coordinator #3", &done("It is there."), 0, None),
        ];
        let mut met = 0;
        for kill in 10..25 {
            stops.meta = json!({"failure_reason": failure});
            let resets_at = resets_in.map(|after| seconds() + after);
            if let Some(at) = resets_at {
                stops.meta["failure_resets_at"] = json!(at);
            }
            let rules = rules.iter().chain([&stops]).cloned().collect();
            let harness = swarm_run(&script, rules);
            assert!(drive(&harness, &script, kill).await.is_none());
            let records = harness.records();
            let count = |is: fn(&Record) -> bool| records.iter().filter(|l| is(&l.record)).count();
            let finished = count(|r| matches!(r, Record::CallFinished { .. }));
            let heard = ended(&harness)
                .iter()
                .filter(|label| *label != "swarm")
                .count();
            if (finished, heard) != (2, 1) {
                continue;
            }
            met += 1;
            if let Some(at) = resets_at {
                std::thread::sleep(Duration::from_secs_f64((at - seconds()).max(0.0) + 0.01));
            }
            harness.run_with(&script, Purse).await;
            let models = models(&harness);
            let on = |label: &str| models.iter().find(|(l, _)| l == label).unwrap().1.clone();
            assert_eq!(
                (on("@p p (try 2)"), on("@q q")),
                ("two".into(), "one".into()),
                "{failure}"
            );
        }
        assert!(met > 0, "{failure}");
    }
}

/// Everybody was signed out. That is for a person to put right, and nothing is lost until then.
#[tokio::test(start_paused = true)]
async fn a_swarm_without_a_usable_model_goes_on_when_that_is_put_right() {
    let role = "{tools: ['file'], ladder: [['bad', 'worse']]}";
    let script = source(&format!(
        "return await swarm({{charter: {{goal: 'g', criteria: ['c']}}, roles: {{coordinator: {role}, worker: {role}}}}})"
    ));
    for repaired in ["bad", "worse"] {
        let label = match repaired {
            "bad" => "coordinator #1",
            _ => "coordinator #1 (try 2)",
        };
        // Killed before the first turn. A line that was under way can still be written after that,
        // and a turn whose start is recorded keeps its model.
        let mut harness = loop {
            let harness = swarm_run(&script, vec![rule(label, &over(), 0, None)]);
            assert!(drive(&harness, &script, 3).await.is_none());
            if asked(&harness).is_empty() {
                break harness;
            }
        };
        let broken = &mut harness.resolver.broken;
        broken.extend(["bad".into(), "worse".into()]);
        let ran = harness.run_with(&script, Purse).await;
        let told = format!("{:?}", ran.outcome);
        assert!(told.contains("AgentNotStartedError"), "{told}");
        harness.resolver.broken.remove(repaired);
        let ran = harness.run_with(&script, Purse).await;
        assert_eq!(result(ran.outcome)["status"], "done", "{repaired}");
    }
}
fn over() -> String {
    json!({"plan": "Named.", "done": true, "answer": "It is there."}).to_string()
}

// With the real queue, which waits in real time.

pub(super) fn catalogue(limits: [Option<f64>; 2]) -> Value {
    let provider = |slug: &str, model: &str, limit: Option<f64>| {
        let mut provider =
            json!({"slug": slug, "name": slug, "authenticated": true, "models": [model]});
        if let Some(at) = limit {
            let at = time::OffsetDateTime::from_unix_timestamp_nanos((at * 1e9) as i128).unwrap();
            provider["limit"] = json!({"scope": "account", "resets_at": format_timestamp(at)});
        }
        provider
    };
    json!({"model": "one", "provider": "a",
        "providers": [provider("a", "one", limits[0]), provider("b", "two", limits[1])]})
}
pub(super) async fn queue(harness: &Harness, catalogue: Value, cooldown: u64) -> Scheduler {
    queue_with(harness, catalogue, cooldown, "").await
}
pub(super) async fn queue_with(
    harness: &Harness,
    catalogue: Value,
    cooldown: u64,
    limits: &str,
) -> Scheduler {
    std::fs::write(records_path(&harness.dir), "").unwrap();
    let clock = Arc::new(SystemClock);
    let source = Arc::new(FixtureRosterSource::with_clock(clock.clone()));
    for _ in 0..200 {
        source.push("fixture", Ok(catalogue.clone()));
    }
    let often = Duration::from_millis(200);
    let rosters = RosterCache::new(source, clock.clone(), often);
    let roster = rosters.load("fixture").await.unwrap();
    let table = StaffingTable::parse(&format!("[limits]\nmax_in_flight = 4\n{limits}")).unwrap();
    let prices = PriceBook::from_snapshot(&roster.snapshot_with(&table, &table.budget));
    let budget = RunBudget {
        tokens: Some(1_000_000),
        money_usd: None,
    };
    let mut config = SchedulerConfig::from_table(&table, budget, "fixture", prices);
    config.cooldown = Duration::from_secs(cooldown);
    config.roster_min_interval = often;
    let journal = records_path(&harness.dir);
    let (queue, _) = Scheduler::start(config, rosters, journal, clock)
        .await
        .unwrap();
    queue
}

#[tokio::test]
async fn a_turn_waits_for_the_model_that_opens_first() {
    let script = script();
    let rules = ["", " (try 2)", " (try 3)"];
    let rules = rules.map(|try_| rule(&format!("coordinator #1{try_}"), &over(), 0, None));
    let harness = swarm_run(&script, rules.to_vec());
    let limits = [Some(seconds() + 1.5), Some(seconds() + 60.0)];
    let queue = queue(&harness, catalogue(limits), 60).await;
    let ran = tokio::time::timeout(Duration::from_secs(20), harness.run_with(&script, queue));
    assert_eq!(result(ran.await.unwrap().outcome)["status"], "done");
    assert_eq!(models(&harness).pop().unwrap().1, "one");
}

/// Only the queue knows that the second model is out of credit.
#[tokio::test]
async fn a_model_out_of_credit_does_not_end_a_run_while_another_opens_soon() {
    let script = script().replace(
        "return await",
        "await agent('x', {label: 'alone', model: 'two', provider: 'b'}); return await",
    );
    let mut alone = rule("alone", "no credit", 0, None);
    alone.outcome = FakeOutcome::Failed;
    alone.meta = json!({"failure_reason": "billing"});
    let mut rules = vec![alone];
    for try_ in ["", " (try 2)", " (try 3)"] {
        rules.push(rule(&format!("coordinator #1{try_}"), &over(), 0, None));
    }
    let harness = swarm_run(&script, rules);
    let queue = queue(&harness, catalogue([Some(seconds() + 2.0), None]), 60).await;
    let ran = harness.run_with(&script, queue).await;
    assert_eq!(result(ran.outcome)["status"], "done");
    assert_eq!(models(&harness).pop().unwrap().1, "one");
}

/// Hermes says that the limit ends in a second, and the queue waits longer than that.
#[tokio::test]
async fn a_short_limit_closes_a_model_only_until_the_queue_opens_it() {
    let script = script().replace("}}})", "}}, budget: {at_once: 1, stall: 50}})");
    let mut rules = Vec::new();
    for round in 1..=9 {
        for try_ in ["", " (try 2)", " (try 3)"] {
            let id = format!("p{round}");
            let next = match round {
                9 => done("It is there."),
                _ => plan(&[piece(&id, "@w", &[])]),
            };
            let label = format!("coordinator #{round}{try_}");
            rules.push(rule(&label, &next, 300, None));
            rules.push(rule(&format!("@w {id}{try_}"), &found("There."), 300, None));
        }
    }
    let mut limited = rule("@w p1", "the limit is reached", 0, None);
    limited.model = Some("one".into());
    limited.outcome = FakeOutcome::Failed;
    limited.meta = json!({"failure_reason": "rate_limit", "failure_resets_at": seconds() + 1.2});
    rules.insert(0, limited);
    let harness = swarm_run(&script, rules);
    let queue = queue(&harness, catalogue([None, None]), 2).await;
    let ran = harness.run_with(&script, queue).await;
    assert_eq!(result(ran.outcome)["status"], "done");
    let models = models(&harness);
    assert!(models.iter().any(|(_, model)| model == "two"));
    assert_eq!(models.last().unwrap().1, "one", "{models:?}");
}

/// The catalogue does not say when the limit of the first ends. That is no reason to stand there.
#[tokio::test]
async fn a_limit_without_an_end_in_the_catalogue_is_not_waited_for() {
    let script = script();
    let rules = ["", " (try 2)", " (try 3)"];
    let rules = rules.map(|try_| rule(&format!("coordinator #1{try_}"), &over(), 0, None));
    let harness = swarm_run(&script, rules.to_vec());
    let mut catalogue = catalogue([None, Some(seconds() + 1.5)]);
    catalogue["providers"][0]["limit"] = json!({"scope": "account"});
    let queue = queue(&harness, catalogue, 1).await;
    let ran = tokio::time::timeout(Duration::from_secs(15), harness.run_with(&script, queue));
    assert_eq!(result(ran.await.unwrap().outcome)["status"], "done");
    assert_eq!(models(&harness).pop().unwrap().1, "two");
}

/// One piece finds the account empty while another waits for its place there.
#[tokio::test]
async fn a_piece_that_waits_for_an_empty_account_does_not_end_the_run() {
    let script = script();
    let stops = |label: &str, model: &str, failure: &str, takes| {
        let mut rule = rule(label, "it stopped", takes, None);
        rule.model = Some(model.into());
        rule.outcome = FakeOutcome::Failed;
        rule.meta = json!({"failure_reason": failure});
        rule
    };
    let pieces = [piece("p", "@p", &[]), piece("q", "@q", &[])];
    let mut rules = vec![
        rule("coordinator #1", &plan(&pieces), 0, None),
        stops("@p p", "one", "server_error", 50),
        stops("@q q", "one", "server_error", 50),
        stops("@p p (try 2)", "two", "billing", 500),
        stops("@q q (try 2)", "two", "billing", 500),
    ];
    for round in 2..=4 {
        rules.push(rule(
            &format!("coordinator #{round}"),
            &done("Both failed."),
            0,
            None,
        ));
    }
    let harness = swarm_run(&script, rules);
    let narrow = "[providers.b]\nmax_in_flight = 1";
    let queue = queue_with(&harness, catalogue([None, None]), 1, narrow).await;
    let ran = harness.run_with(&script, queue).await;
    let result = result(ran.outcome);
    assert_eq!(result["status"], "done", "{result} {:?}", models(&harness));
}
