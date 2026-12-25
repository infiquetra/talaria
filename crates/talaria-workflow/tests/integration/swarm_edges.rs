#![cfg(feature = "fake-gateway")]
//! The edges of a swarm's run: an agent that ended before it, a turn that never started, and a
//! restart asked for from the workflow view.
use super::swarm_journal::*;
use crate::support::harness::*;
use futures_util::future::BoxFuture;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use talaria_workflow::{
    engine::{AgentRequest, BudgetSnapshot, EngineEvent, RunOutcome},
    journal::{
        AdmissionGate, CreateSession, GateDecision, GatePermit, GateReason, GatewayPort, OnUnknown,
        PortError, Receipt, Record, RecordLine, Resolution, ResolvedLaunch, SessionBound,
        SubmitTurn,
        fake_gateway::{FakeGateway, FakeOutcome, ScriptRule},
    },
    progress::{
        AgentState, ControlOutcome, ControlRequest, ProgressEffect, RunControl, RunProgress,
        live::{ProgressInput, ProgressKey, ProgressState, update},
    },
};

/// A script whose swarm gets the answer of an ordinary agent in its goal.
fn built_on(before: &str) -> String {
    source(&format!(
        "{before}
const ctx = await agent('collect', {{label: 'ctx', tier: 'cheap'}});
const out = await swarm({{
  charter: {{goal: `Find out why the footer is drawn twice. ${{ctx}}`, criteria: ['The cause is named.']}},
  roles: {{coordinator: {{tools: ['file'], ladder: [['strong']]}}, worker: {{tools: ['file'], ladder: [['cheap']]}}}},
}});"
    ))
}
/// One turn after the other, so nothing here depends on an order.
fn in_turn(ctx: ScriptRule) -> Vec<ScriptRule> {
    vec![
        ctx,
        rule("beside", "ok", 0, None),
        rule("coordinator #1", &plan(&[piece("a", "@a", &[])]), 0, None),
        rule("@a a", &found("Once."), 0, None),
        rule("coordinator #2", &plan(&[piece("b", "@b", &[])]), 0, None),
        rule("@b b", &found("Twice."), 0, None),
        rule("coordinator #3", &done("It is b."), 0, None),
    ]
}
fn failed_ctx() -> ScriptRule {
    let mut rule = rule("ctx", "", 0, None);
    rule.outcome = FakeOutcome::Failed;
    rule
}
fn swarm_opened(harness: &Harness) -> bool {
    harness.records().iter().any(|line| {
        matches!(
            &line.record,
            Record::Engine {
                event: Some(EngineEvent::SwarmOpened { .. }),
                ..
            }
        )
    })
}
fn key_of(harness: &Harness, wanted: &str) -> String {
    let key = harness
        .records()
        .iter()
        .find_map(|line| match &line.record {
            Record::CallIntent { key, label, .. } if label == wanted => Some(key.clone()),
            _ => None,
        });
    key.unwrap_or_else(|| panic!("{wanted} never started"))
}

/// Nothing is edited. The agent whose answer is in the goal would answer otherwise when it is
/// asked again, so once the swarm is open it must not be asked again: neither when it failed, nor
/// when its tier names another model now.
#[test]
fn a_swarm_keeps_the_answer_it_was_built_on() {
    let script = built_on("") + "return out;";
    let answered = rule("ctx", "It is new.", 0, None);
    for (at, (name, first, route_edited)) in [
        ("it failed", failed_ctx(), false),
        ("it answered", answered, true),
    ]
    .into_iter()
    .enumerate()
    {
        let (expected, whole_board, lines) = paused(async {
            let whole = swarm_run(&script, in_turn(first.clone()));
            let expected = result(whole.run_with(&script, Purse).await.outcome);
            (expected, board(&whole), whole.records().len())
        });
        assert_eq!(expected["status"], "done", "{expected}");
        let mut kept = 0;
        for cut in some_lines(2, 4, 2 * at).take_while(|cut| *cut < lines) {
            paused(async {
                let mut harness = swarm_run(&script, in_turn(first.clone()));
                if drive(&harness, &script, cut - 1).await.is_some() {
                    return;
                }
                let opened = swarm_opened(&harness);
                let other = rule("ctx", "The code is in live.rs.", 0, None);
                harness.gateway.set_rules(in_turn(other));
                if route_edited {
                    harness.resolver.tiers = BTreeMap::from([("cheap".into(), "other".into())]);
                }
                // Killed once more on the way, because every resume has to find the same again.
                let outcome = match drive(&harness, &script, 9).await {
                    Some(outcome) => outcome,
                    None => harness.run_with(&script, Purse).await.outcome,
                };
                let RunOutcome::Completed { result } = outcome else {
                    panic!("{name}, killed after line {cut}: {outcome:?}")
                };
                assert_eq!(result["status"], "done", "{name}, killed after line {cut}");
                if opened {
                    kept += 1;
                    assert_eq!(asked(&harness)["ctx"], 1, "{name}, killed after line {cut}");
                    assert_eq!(board(&harness), whole_board, "{name}, after line {cut}");
                }
            });
        }
        assert!(kept > 6, "{name}: only {kept} kills hit the swarm");
    }
}

/// Another agent is edited and the resume is refused, or killed before that. The answer the swarm was
/// built on must not go with it, although the agent would give another one by now.
#[test]
fn a_swarm_keeps_the_answer_it_was_built_on_after_a_refused_edit() {
    let before = "const beside = agent('look at the clock', {label: 'beside'});";
    let script = built_on(before) + "return [out, await beside];";
    let edited = script.replace("look at the clock", "look at the calendar");
    for cut in 1..14 {
        paused(async {
            let harness = swarm_run(&script, in_turn(failed_ctx()));
            assert!(drive(&harness, &script, 40).await.is_none());
            assert!(swarm_opened(&harness));
            let other = rule("ctx", "The code is in live.rs.", 0, None);
            harness.gateway.set_rules(in_turn(other));
            let refused = drive(&harness, &edited, cut).await;
            assert!(
                !matches!(refused, Some(RunOutcome::Completed { .. })),
                "{refused:?}"
            );
            let run = harness.run_with(&script, Purse).await;
            let RunOutcome::Completed { result } = run.outcome else {
                panic!("killed after {cut} lines: {:?}", run.outcome)
            };
            assert_eq!(result[0]["status"], "done", "killed after {cut} lines");
            assert!(asked(&harness).values().all(|times| *times == 1));
        });
    }
}

/// Two scripts ask another agent before the swarm and get the same answer, so the swarm has the same
/// goal. Each keeps its answer from then on, also when its tier names another model.
#[tokio::test(start_paused = true)]
async fn a_swarm_keeps_the_answer_it_was_opened_again_with() {
    let script = built_on("") + "return out;";
    let edited = script.replace("'collect'", "'collect more'");
    let ctx = || rule("ctx", "The code is in live.rs.", 0, None);
    let mut harness = swarm_run(&script, in_turn(ctx()));
    let answered = Until::Ended("ctx", 1);
    let (port, gate) = (harness.gateway.clone(), Purse);
    let first = drive_until(&harness, &script, answered, port.clone(), gate).await;
    assert!(first.is_none() && !swarm_opened(&harness));
    for (script, swarms) in [(&edited, 1), (&script, 2)] {
        let opened = Until::Ended("swarm", swarms);
        let run = drive_until(&harness, script, opened, port.clone(), Purse).await;
        assert!(run.is_none(), "{run:?}");
    }
    harness.resolver.tiers = BTreeMap::from([("cheap".into(), "other".into())]);
    for script in [&script, &edited] {
        let run = harness.run_with(script, Purse).await;
        assert_eq!(result(run.outcome)["status"], "done");
    }
    assert_eq!(asked(&harness)["ctx"], 2);
}

/// The agent keeps its failure, so a request to restart it is refused and says what to do.
#[test]
fn an_agent_a_swarm_may_be_built_on_is_not_restarted() {
    let script = built_on("") + "return out;";
    for (lines, opened) in [(9, false), (30, true)] {
        paused(async {
            let harness = swarm_run(&script, in_turn(failed_ctx()));
            assert!(drive(&harness, &script, lines).await.is_none());
            assert_eq!(swarm_opened(&harness), opened);
            let key = key_of(&harness, "ctx");
            let asked = RunControl::request_restart(&harness.dir, &key, 1).unwrap();
            if !opened {
                assert_eq!(asked, ControlOutcome::Published);
                return;
            }
            let ControlOutcome::Kept { reason } = asked else {
                panic!("{asked:?}")
            };
            assert!(reason.contains("start a new run"), "{reason}");
            assert!(RunControl::pending(&harness.dir).restarts.is_empty());
        });
    }
}

/// An agent the budget stopped runs again on a resume with a larger one. A swarm that opened on
/// what the script made of the error could not go on then, so it does not open.
#[test]
fn no_swarm_opens_once_the_budget_is_used_up() {
    let script = built_on("").replace(
        "const ctx = await agent('collect', {label: 'ctx', tier: 'cheap'});",
        "let ctx; try { ctx = await agent('collect', {label: 'ctx', tier: 'cheap'}); } catch (e) { ctx = e.name; }",
    ) + "return out;";
    paused(async {
        let harness = swarm_run(&script, in_turn(rule("ctx", "It is new.", 0, None)));
        let run = harness
            .run_with(&script, SmallPurse("ctx", Arc::default()))
            .await;
        let RunOutcome::Failed { error } = run.outcome else {
            panic!("{:?}", run.outcome)
        };
        assert_eq!(error.name, "BudgetExhaustedError", "{error:?}");
        assert!(!swarm_opened(&harness));
        let refused = |e: &EngineEvent| matches!(e, EngineEvent::AgentRefused { label, .. } if label == "coordinator #1");
        assert!(run.events.iter().any(refused), "{:?}", run.events);

        let run = harness.run_with(&script, Purse).await;
        assert_eq!(result(run.outcome)["status"], "done");
    });
}

/// A script that asks for another swarm when the first is refused looks like it falls back. The run
/// would keep the second as its first swarm, and could not go on once the tier is back.
#[test]
fn no_other_swarm_opens_after_one_was_refused_for_its_route() {
    let other = SWARM.replace("'strong'", "'cheap'");
    let script = source(&format!(
        "let out; try {{ out = {SWARM}; }} catch (e) {{ log(e.message); out = {other}; }} return out;"
    ));
    paused(async {
        let mut harness = swarm_run(&script, in_turn(rule("ctx", "", 0, None)));
        harness.resolver.broken = BTreeSet::from(["strong".to_owned()]);
        for _ in 0..2 {
            let run = harness.run_with(&script, Purse).await;
            let RunOutcome::Failed { error } = run.outcome else {
                panic!("{:?}", run.outcome)
            };
            assert_eq!(error.name, "WorkflowOptionError", "{error:?}");
            for part in [
                "tier 'strong' is not in the staffing table",
                "no other swarm opens",
                "resume the run",
            ] {
                assert!(error.message.contains(part), "{error:?}");
            }
            assert!(!swarm_opened(&harness));
            assert_eq!(harness.gateway.stats().sessions, 0);
        }
        harness.resolver.broken.clear();
        let run = harness.run_with(&script, Purse).await;
        assert_eq!(result(run.outcome)["status"], "done");
        // The first swarm has opened after all, and not the other one.
        for line in harness.records() {
            if let Record::Engine {
                event: Some(EngineEvent::AgentStarted { request, .. }),
                ..
            } = line.record
            {
                let strong = request.label.starts_with("coordinator");
                assert_eq!(request.tier.as_deref() == Some("strong"), strong);
            }
        }
        assert_eq!(asked(&harness)["coordinator #1"], 1);
    });
}

/// Where a turn is held up before the gateway takes its prompt.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Block {
    /// `session.create` is refused.
    Create(&'static str),
    /// `prompt.submit` is refused.
    Submit(&'static str),
    /// The staffing table has lost its tier.
    Route,
    /// `session.create` is refused for this model.
    Model(&'static str),
    /// The scheduler skips it, as it does when its provider is out of credit.
    Gate,
}
/// A gateway and a gate that hold up one member's turns until told otherwise.
#[derive(Clone)]
struct Blocks {
    inner: FakeGateway,
    block: Block,
    label: &'static str,
    on: Arc<AtomicBool>,
    hits: Arc<AtomicUsize>,
    sessions: Arc<Mutex<BTreeSet<String>>>,
}
impl Blocks {
    fn hit(&self, reason: &str) -> PortError {
        self.hits.fetch_add(1, Ordering::SeqCst);
        PortError::Refused {
            reason: reason.into(),
            field: None,
            detail: None,
        }
    }
    fn on(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }
}
impl GatewayPort for Blocks {
    fn create_session(
        &self,
        req: CreateSession,
    ) -> BoxFuture<'static, Result<SessionBound, PortError>> {
        let mine = req.label == self.label;
        let blocked = match self.block {
            Block::Create(reason) => mine.then_some(reason),
            Block::Model(model) => (req.launch.model == model).then_some("model_not_found"),
            _ => None,
        };
        if let Some(reason) = blocked
            && self.on()
        {
            let refused = self.hit(reason);
            return Box::pin(async move { Err(refused) });
        }
        let (created, sessions) = (self.inner.create_session(req), self.sessions.clone());
        Box::pin(async move {
            let bound = created.await?;
            if mine {
                sessions.lock().unwrap().insert(bound.session_id.clone());
            }
            Ok(bound)
        })
    }
    fn attach(&self, p: String, s: String) -> BoxFuture<'static, Result<(), PortError>> {
        self.inner.attach(p, s)
    }
    fn submit(&self, req: SubmitTurn) -> BoxFuture<'static, Result<Receipt, PortError>> {
        if let Block::Submit(reason) = self.block
            && self.on()
            && self.sessions.lock().unwrap().contains(&req.session_id)
        {
            let refused = self.hit(reason);
            return Box::pin(async move { Err(refused) });
        }
        self.inner.submit(req)
    }
    fn receipt(
        &self,
        p: String,
        s: String,
        a: String,
    ) -> BoxFuture<'static, Result<Receipt, PortError>> {
        self.inner.receipt(p, s, a)
    }
    fn wait_settled(
        &self,
        p: String,
        s: String,
        a: String,
    ) -> BoxFuture<'static, Result<Receipt, PortError>> {
        self.inner.wait_settled(p, s, a)
    }
    fn resolve_unknown(
        &self,
        p: String,
        s: String,
        a: String,
        g: i64,
    ) -> BoxFuture<'static, Result<Receipt, PortError>> {
        self.inner.resolve_unknown(p, s, a, g)
    }
}
impl AdmissionGate for Blocks {
    fn acquire(
        &self,
        request: &AgentRequest,
        _: &ResolvedLaunch,
        reason: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        let skip = self.block == Block::Gate
            && self.on()
            && reason == GateReason::Fresh
            && request.label == self.label;
        if skip {
            self.hits.fetch_add(1, Ordering::SeqCst);
        }
        Box::pin(async move {
            if skip {
                GateDecision::Skip
            } else {
                GateDecision::Proceed(GatePermit::noop())
            }
        })
    }
    fn budget(&self) -> BudgetSnapshot {
        Purse.budget()
    }
}

/// `@a a` and `@b b` work at the same time, and `@b b` ends after `coordinator #2`: see
/// `one_by_one`.
fn side_by_side() -> Vec<ScriptRule> {
    let held = |label: &str, text: &str| {
        let mut rule = rule(label, text, 0, None);
        rule.hold = Some(label.into());
        rule
    };
    vec![
        rule(
            "coordinator #1",
            &plan(&[piece("a", "@a", &[]), piece("b", "@b", &[])]),
            0,
            None,
        ),
        held("@a a", &found("Once.")),
        held("coordinator #2", &plan(&[])),
        held("@b b", &found("Twice.")),
        rule("coordinator #3", &done("It is b."), 0, None),
    ]
}
/// Run something while the held turns end one after the other, the first once `first` has ended.
async fn one_by_one<T>(harness: &Harness, first: &str, run: impl Future<Output = T>) -> T {
    let release = async {
        let mut ends = Ends::of(&harness.log);
        for (after, label) in [
            (first, "@a a"),
            ("@a a", "coordinator #2"),
            ("coordinator #2", "@b b"),
        ] {
            ends.until(after).await;
            harness.gateway.release(label);
        }
    };
    beside(release, run).await
}

/// A turn whose prompt no agent ever got is not an answer. It ends the swarm, whatever held it
/// up; what runs beside it ends and is kept; and the next resume runs that turn.
#[test]
fn a_turn_that_never_started_ends_the_swarm_and_runs_on_the_next_resume() {
    let script = source(&format!("return {SWARM};"));
    let (expected, whole_board, order, admissions) = paused(async {
        let whole = swarm_run(&script, side_by_side());
        let run = whole.run_with(&script, Purse);
        let expected = result(one_by_one(&whole, "coordinator #1", run).await.outcome);
        let admissions = whole.gateway.stats().admissions;
        (expected, board(&whole), deliveries(&whole), admissions)
    });
    assert_eq!(expected["status"], "done", "{expected}");
    let blocks = [
        Block::Create("session_limit"),
        Block::Create("permission_denied"),
        Block::Submit("queue_full"),
        Block::Submit("rpc_error_-32000"),
        // The gateway lost the session. This run does not wait for an operator.
        Block::Submit("not_found"),
        Block::Submit("admission_conflict"),
        Block::Route,
        Block::Gate,
    ];
    for (nth, block) in blocks.into_iter().enumerate() {
        let turns = [
            ("coordinator #1", "strong", 0),
            // `@a a` was started with it, and ends.
            ("@b b", "cheap", 2),
            // `@b b` was running, and ends.
            ("coordinator #2", "strong", 3),
            ("coordinator #3", "strong", 4),
        ];
        for (at, (label, tier, ended_before)) in turns.into_iter().enumerate() {
            // Two of the turns for each cause, and other two for the next.
            if (nth + at) % 2 == 1 && block != Block::Route && !every_line() {
                continue;
            }
            let what = format!("{block:?} of {label}");
            // The tier cannot go missing for one turn alone, only from some turn on.
            if block == Block::Route && !matches!(label, "coordinator #1" | "@b b") {
                continue;
            }
            paused(async {
                let mut data = manifest();
                data.on_unknown = OnUnknown::Fail;
                let mut harness = Harness::new_with(&script, data);
                harness.gateway = FakeGateway::new().with_script(side_by_side());
                let port = Blocks {
                    inner: harness.gateway.clone(),
                    block,
                    label,
                    on: Arc::new(AtomicBool::new(true)),
                    hits: Arc::default(),
                    sessions: Arc::default(),
                };
                if block == Block::Route {
                    if label == "@b b" {
                        // The swarm is opened with a whole table and resumed with this one.
                        assert!(drive(&harness, &script, 6).await.is_none());
                    }
                    harness.resolver.broken = BTreeSet::from([tier.to_owned()]);
                }
                // A swarm that is not open yet does not open at all without its routes.
                let refused_at_once = block == Block::Route && label == "coordinator #1";
                // `@a a` ends once the turn that is held up has given up.
                let first = if label == "@b b" {
                    label
                } else {
                    "coordinator #1"
                };
                let run = harness.run_port(&script, port.clone(), port.clone());
                let run = one_by_one(&harness, first, run).await;
                let RunOutcome::Failed { error } = run.outcome else {
                    panic!("{what}: {:?}", run.outcome)
                };
                if refused_at_once {
                    assert_eq!(error.name, "WorkflowOptionError", "{what}: {error:?}");
                } else {
                    assert_eq!(error.name, "AgentNotStartedError", "{what}: {error:?}");
                    // Both workers have lost their tier, and `@a a` would have started first.
                    let named = if block == Block::Route { "@a a" } else { label };
                    assert!(error.message.contains(named), "{what}: {error:?}");
                }
                if !matches!(block, Block::Route) {
                    // Refused once more after a reattach when permission is denied, else once.
                    let hits = port.hits.load(Ordering::SeqCst);
                    let twice = matches!(block, Block::Create("permission_denied"));
                    assert!(hits == 1 || twice && hits == 2, "{what}: {hits} tries");
                }
                let before = deliveries(&harness);
                if block != Block::Route {
                    assert_eq!(before.len(), ended_before, "{what}: {before:?}");
                }
                assert!(
                    before.iter().all(|(_, how)| how == "completed"),
                    "{what}: {before:?}"
                );
                let written = board(&harness);

                port.on.store(false, Ordering::SeqCst);
                harness.resolver.broken.clear();
                let run = harness.run_port(&script, port.clone(), port.clone());
                let run = one_by_one(&harness, "coordinator #1", run).await;
                assert_eq!(result(run.outcome), expected, "{what}");
                assert_eq!(deliveries(&harness).len(), order.len(), "{what}");
                let whole = board(&harness);
                assert!(whole.starts_with(&written), "{what}");
                // Only the turn that runs last can end where it did in an untouched run.
                if label != "coordinator #2" {
                    assert_eq!(whole, whole_board, "{what}");
                }
                assert_eq!(
                    harness.gateway.stats().admissions,
                    admissions,
                    "{what}: a prompt was paid for twice"
                );
                for (asked, times) in asked(&harness) {
                    let again = asked == label && block != Block::Route;
                    assert_eq!(times, 1 + u32::from(again), "{what}: {asked}");
                }
            });
        }
    }
}

/// What held a turn up can be its route, and then an edited staffing table puts it right: a turn
/// that no agent got is not tied to the model it was first tried with.
#[tokio::test(start_paused = true)]
async fn a_turn_that_never_started_takes_an_edited_route() {
    let script = source(&format!("return {SWARM};"));
    let mut harness = swarm_run(&script, side_by_side());
    harness.resolver.tiers = BTreeMap::from([("cheap".into(), "gone".into())]);
    let port = Blocks {
        inner: harness.gateway.clone(),
        block: Block::Model("gone"),
        label: "",
        on: Arc::new(AtomicBool::new(true)),
        hits: Arc::default(),
        sessions: Arc::default(),
    };
    let run = harness.run_port(&script, port.clone(), Purse).await;
    assert!(
        matches!(&run.outcome, RunOutcome::Failed { error } if error.name == "AgentNotStartedError"),
        "{:?}",
        run.outcome
    );
    harness.resolver.tiers = BTreeMap::from([("cheap".into(), "there".into())]);
    let run = harness.run_port(&script, port, Purse);
    let run = one_by_one(&harness, "coordinator #1", run).await;
    assert_eq!(result(run.outcome)["status"], "done");
}

/// A turn that did reach the gateway and then failed is an answer, also when it is the
/// correction of an earlier reply that could not be sent.
#[tokio::test(start_paused = true)]
async fn a_turn_that_failed_after_its_prompt_was_taken_still_counts() {
    let script = source(&format!("return {SWARM};"));
    let mut rules = side_by_side();
    rules[3].final_text = "not the JSON that was asked for".into();
    let harness = swarm_run(&script, rules);
    let port = Blocks {
        inner: harness.gateway.clone(),
        block: Block::Submit("queue_full"),
        label: "@b b",
        on: Arc::new(AtomicBool::new(false)),
        hits: Arc::default(),
        sessions: Arc::default(),
    };
    // The gateway has taken the first prompt of `@b b` and has no room for the second.
    let full = async {
        until_recorded(&harness.dir, || admitted(&harness) == 3).await;
        let mut ends = Ends::of(&harness.log);
        for label in ["@a a", "coordinator #2"] {
            harness.gateway.release(label);
            ends.until(label).await;
        }
        port.on.store(true, Ordering::SeqCst);
        harness.gateway.release("@b b");
    };
    let run = beside(full, harness.run_port(&script, port.clone(), Purse)).await;
    let result = result(run.outcome);
    assert_eq!(port.hits.load(Ordering::SeqCst), 1);
    assert_eq!(result["status"], "done", "{result}");
    assert_eq!(result["pieces"][1]["outcome"], "failed", "{result}");
}

/// An operator who answers `fail` to a parked turn has decided it, also when no agent ever got its
/// prompt. The coordinator is told that the turn failed, and a resume keeps that, wherever the
/// run was killed.
#[test]
fn a_parked_turn_that_the_operator_fails_is_an_answer() {
    let script = source(&format!("return {SWARM};"));
    let mut whole: Option<(Value, Vec<u8>)> = None;
    for lines in some_lines(1, 2, 0) {
        let ended = paused(async {
            let harness = swarm_run(&script, side_by_side());
            let port = Blocks {
                inner: harness.gateway.clone(),
                // The gateway lost the session, and this run waits for an operator.
                block: Block::Submit("not_found"),
                label: "@b b",
                on: Arc::new(AtomicBool::new(true)),
                hits: Arc::default(),
                sessions: Arc::default(),
            };
            let first = drive_with(&harness, &script, lines, port.clone(), Purse);
            let first = with_operator(&harness, first);
            let ended = one_by_one(&harness, "coordinator #1", first).await;
            let ended = ended.is_some();
            let run = with_operator(&harness, harness.run_port(&script, port, Purse));
            let run = one_by_one(&harness, "coordinator #1", run).await;
            let result = result(run.outcome);
            assert_eq!(result["status"], "done", "{lines}: {result}");
            assert_eq!(
                result["pieces"][1]["outcome"], "failed",
                "{lines}: {result}"
            );
            assert_eq!(asked(&harness)["@b b"], 1, "{lines}");
            let now = (result, board(&harness));
            assert_eq!(whole.get_or_insert_with(|| now.clone()), &now, "{lines}");
            ended
        });
        if ended {
            assert!(lines > 30, "the run ended after {lines} lines");
            break;
        }
    }
}
/// Run something while an operator answers `fail` whenever a call is parked, but not before
/// `coordinator #2` has ended.
async fn with_operator<T>(harness: &Harness, run: impl Future<Output = T>) -> T {
    let operator = async {
        Ends::of(&harness.log).until("coordinator #2").await;
        loop {
            tokio::time::sleep(elapsed(1_000)).await;
            let mut parked = None;
            for line in harness.records() {
                match line.record {
                    Record::CallAttention {
                        key,
                        attempt,
                        episode,
                        ..
                    } => parked = Some((key, attempt, episode)),
                    Record::CallResolved { .. } => parked = None,
                    _ => {}
                }
            }
            if let Some((key, attempt, episode)) = parked {
                // The runner may not have read the last answer yet.
                let _ = (harness.dir).request_resolution(&key, attempt, episode, Resolution::Fail);
            }
        }
    };
    beside(operator, run).await
}
/// How many prompts the gateway has taken.
fn admitted(harness: &Harness) -> usize {
    let admitted = |line: &&RecordLine| matches!(line.record, Record::TurnAdmitted { .. });
    harness.records().iter().filter(admitted).count()
}

/// The restart key of the workflow view first notes the stop, then stops the turn, and only then
/// asks for the restart. A swarm's turn is never restarted, so nothing may be stopped for it.
#[tokio::test(start_paused = true)]
async fn the_restart_key_leaves_a_running_swarm_turn_alone() {
    let script = source(&format!(
        "const own = agent('look', {{label: 'own'}}); return [await {SWARM}, await own];"
    ));
    let mut rules = side_by_side();
    rules.push(rule("own", "ok", 0, None));
    rules[5].hold = Some("own".into());
    let harness = swarm_run(&script, rules);
    // Both workers and `own` are at work, and nothing lets them end.
    let at_work = |_: &[EngineEvent]| admitted(&harness) == 4;
    harness.crash_with(&script, Purse, at_work).await;
    let records = harness.records();
    let control = harness.path().join("control");
    for (label, in_swarm, writable) in [
        ("@b b", true, true),
        ("own", false, true),
        // The note only says who stopped the agent, so the stop goes out without it too.
        ("own", false, false),
    ] {
        if !writable {
            std::fs::remove_dir_all(&control).unwrap();
            std::fs::write(&control, "in the way").unwrap();
        }
        let key = key_of(&harness, label);
        let mut view =
            ProgressState::new(RunProgress::from_records(harness.dir.manifest(), &records));
        update(&mut view, ProgressInput::Connected(true));
        view.select_agent(&key);
        assert!(update(&mut view, ProgressInput::Key(ProgressKey::RestartAgent)).is_empty());
        let confirmed = update(&mut view, ProgressInput::Key(ProgressKey::Confirm));
        let [ProgressEffect::WriteControl(id, request)] = confirmed.as_slice() else {
            panic!("{label}: {confirmed:?}")
        };
        assert_eq!(
            *request,
            ControlRequest::AgentStop {
                key: key.clone(),
                restart: true
            }
        );
        // The app hands an error on as a refusal.
        let noted = RunControl::note_agent_stop(&harness.dir, &key, true, 1);
        let noted = noted.unwrap_or_else(|error| ControlOutcome::Refused {
            reason: error.to_string(),
        });
        let sent = update(&mut view, ProgressInput::ControlDone(*id, noted.clone()));
        let state = view.progress().agent(&key).unwrap().state;
        if !in_swarm {
            assert_eq!(noted == ControlOutcome::Published, writable);
            assert!(
                matches!(sent.as_slice(), [ProgressEffect::Interrupt { .. }]),
                "{sent:?}"
            );
            assert_eq!(state, AgentState::Stopping);
            continue;
        }
        assert!(sent.is_empty(), "the turn was stopped: {sent:?}");
        assert_eq!(state, AgentState::Running);
        let told = view.footer.clone().unwrap_or_default();
        assert!(told.contains("swarm"), "{told}");
        assert!(matches!(noted, ControlOutcome::Kept { .. }), "{noted:?}");
        assert!(!control.exists());
        // Nothing is left half done: the view can still stop the turn, which is allowed.
        update(&mut view, ProgressInput::Key(ProgressKey::StopAgent));
        let stop = update(&mut view, ProgressInput::Key(ProgressKey::Confirm));
        assert!(
            matches!(
                stop.as_slice(),
                [ProgressEffect::WriteControl(
                    _,
                    ControlRequest::AgentStop { restart: false, .. }
                )]
            ),
            "{stop:?}"
        );
        let noted = RunControl::note_agent_stop(&harness.dir, &key, false, 1).unwrap();
        assert_eq!(noted, ControlOutcome::Published);
        std::fs::remove_dir_all(&control).unwrap();
    }
}
