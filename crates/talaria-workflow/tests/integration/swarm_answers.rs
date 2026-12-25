#![cfg(feature = "fake-gateway")]
//! What a resume hands a run again when its budget, its routes or its script changed in between.
use super::swarm_journal::*;
use crate::support::harness::*;
use futures_util::future::BoxFuture;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use talaria_workflow::{
    engine::{
        self, AgentBackend, AgentOutcome, AgentRequest, BudgetSnapshot, EngineEvent, MapResolver,
        RunOutcome,
    },
    journal::{
        AdmissionGate, GateDecision, GateReason, Record, RecordLine, ResolvedLaunch, RunJournal,
        StopSource, StopTurn,
        fake_gateway::{FakeOutcome, ScriptRule},
    },
};
use tokio_util::sync::CancellationToken;

const WHOLE: Until = Until::Killed(usize::MAX);

fn asking(goal: &str) -> String {
    SWARM.replace("'Find out why the footer is drawn twice.'", goal)
}
/// Two turns of a swarm, and what the agent `x` does.
fn with(x: ScriptRule) -> Vec<ScriptRule> {
    vec![
        x,
        rule("coordinator #1", &plan(&[piece("a", "@a", &[])]), 0, None),
        rule("@a a", &found("Once."), 0, None),
        rule("coordinator #2", &done("It is a."), 0, None),
    ]
}
fn says(text: &str) -> ScriptRule {
    rule("x", text, 0, None)
}
async fn go(harness: &Harness, script: &str, until: Until) -> Option<RunOutcome> {
    drive_until(harness, script, until, harness.gateway.clone(), Purse).await
}
fn completed(run: Option<RunOutcome>, what: &str) -> serde_json::Value {
    match run {
        Some(RunOutcome::Completed { result }) => result,
        other => panic!("{what}: {other:?}"),
    }
}
/// The error the script ended with.
fn error(run: Option<RunOutcome>, what: &str) -> String {
    match run {
        Some(RunOutcome::Failed { error }) => error.name,
        other => panic!("{what}: {other:?}"),
    }
}

/// Nobody edits the script. The person tries another model for a tier and goes back to the first
/// one, so `x` has an answer on each. The swarm opened on the older one, and keeps it.
#[test]
fn a_swarm_keeps_the_answer_of_a_route_that_was_changed_and_changed_back() {
    // The goal has the answer, so another one is refused, or only the script does.
    for goal in ["`Find out why. x says ${x}`", "'Find out why.'"] {
        let script = source(&format!(
            "const x = await agent('look at x', {{label: 'x', tier: 'cheap'}});
            const out = await {};
            return {{status: out.status, x}};",
            asking(goal)
        ));
        paused(async {
            let mut harness = swarm_run(&script, vec![]);
            let route = |harness: &mut Harness, model: &str, answer: &str| {
                harness.resolver.tiers = BTreeMap::from([("cheap".into(), model.into())]);
                harness.gateway.set_rules(with(says(answer)));
            };
            route(&mut harness, "m1", "old");
            assert_eq!(go(&harness, &script, Until::Ended("x", 1)).await, None);
            route(&mut harness, "m2", "new");
            assert_eq!(go(&harness, &script, Until::Ended("x", 2)).await, None);
            route(&mut harness, "m1", "newest");
            let opened = go(&harness, &script, Until::Ended("@a a", 1)).await;
            assert_eq!(opened, None, "{goal}");
            for model in ["m1", "m2", "m3"] {
                route(&mut harness, model, "newest");
                let what = format!("{goal}, resumed on {model}");
                let result = completed(go(&harness, &script, WHOLE).await, &what);
                assert_eq!(result["status"], "done", "{what}");
                assert_eq!(result["x"], "old", "{what}");
            }
            assert_eq!(asked(&harness)["x"], 2, "{goal}");
        });
    }
}

/// A run that was killed while `x` was at work, after the runner had noted that it stops `x`
/// because the budget is used up. Nobody has read yet how `x` ended.
async fn stopped_unread(script: &str) -> Harness {
    let x = ScriptRule {
        outcome: FakeOutcome::Interrupted,
        ..rule("x", "", 0, Some("x"))
    };
    let harness = swarm_run(script, with(x));
    let at_work = || {
        let mut key = None;
        harness.records().into_iter().find_map(|line| {
            match line.record {
                Record::CallIntent { key: k, label, .. } if label == "x" => key = Some(k),
                Record::TurnAdmitted {
                    key: k,
                    attempt,
                    turn,
                    admission_id,
                    ..
                } if Some(&k) == key.as_ref() => {
                    let admission_id = Some(admission_id);
                    let turn = StopTurn {
                        attempt,
                        turn,
                        admission_id,
                    };
                    return Some((k, turn));
                }
                _ => {}
            }
            None
        })
    };
    let admitted = |_: &[EngineEvent]| at_work().is_some();
    harness.crash_with(script, Purse, admitted).await;
    let (key, turn) = at_work().unwrap();
    let noted = harness
        .dir
        .note_stop(&key, StopSource::Budget, Some(&turn), 1);
    noted.unwrap();
    harness.gateway.release("x");
    harness.gateway.set_rules(with(says("it is there")));
    harness
}

/// The person resumes with a larger budget and edits nothing. `x` runs again at once, so no swarm
/// opens on what is known without its answer.
#[test]
fn an_agent_the_budget_stopped_runs_again_before_a_swarm_opens() {
    let first = "const [x] = await parallel([() => agent('look at x', {label: 'x'})]);";
    let last = format!("return await {};", asking("`Find out why. x says ${x}`"));
    let beside = asking("'Find out more.'").replace("await ", "");
    for script in [
        format!("{first}\n{last}"),
        format!("const running = {beside};\n{first}\nawait running;\n{last}"),
    ] {
        let script = source(&script);
        paused(async {
            let harness = stopped_unread(&script).await;
            for resume in 0..2 {
                let what = format!("resume {resume} of {script}");
                let result = completed(go(&harness, &script, WHOLE).await, &what);
                assert_eq!(result["status"], "done", "{what}");
            }
            assert_eq!(asked(&harness)["x"], 2, "{script}");
        });
    }
}

/// A budget that keeps the first agent from work and is raised right after that.
#[derive(Clone)]
struct Raised {
    looks: Arc<AtomicUsize>,
    /// The agent is asked for and stopped, or it is refused at once.
    stops: bool,
}
impl AdmissionGate for Raised {
    fn acquire(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        reason: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        if self.stops && request.label == "x" {
            return Box::pin(async { GateDecision::Skip });
        }
        Purse.acquire(request, launch, reason)
    }
    fn budget_stop(&self) -> Option<String> {
        self.stops.then(|| "the token budget is used up".into())
    }
    fn budget(&self) -> BudgetSnapshot {
        let mut budget = Purse.budget();
        if !self.stops && self.looks.fetch_add(1, Ordering::SeqCst) == 0 {
            budget.tokens_spent = 1_000_000;
        }
        budget
    }
}

/// What the budget says when the swarm asks to open is not the question, because it can be raised
/// while a run goes on. The agent that it kept from work runs on a resume.
#[test]
fn no_swarm_opens_after_the_budget_kept_an_agent_from_work() {
    let script = source(&format!(
        "let x; try {{ x = await agent('look at x', {{label: 'x'}}); }} catch (e) {{ x = e.name; }}
        return await {};",
        asking("`Find out why. x says ${x}`")
    ));
    for stops in [false, true] {
        paused(async {
            let harness = swarm_run(&script, with(says("it is there")));
            let gate = Raised {
                looks: Arc::default(),
                stops,
            };
            let what = format!("stops {stops}");
            let port = harness.gateway.clone();
            let run = drive_until(&harness, &script, WHOLE, port, gate).await;
            assert_eq!(error(run, &what), "BudgetExhaustedError", "{what}");
            assert!(!ended(&harness).contains(&"swarm".into()), "{what}");
            let result = completed(go(&harness, &script, WHOLE).await, &what);
            assert_eq!(result["status"], "done", "{what}");
        });
    }
}

/// The edited script starts more agents beside the open swarm, until the run may start no more. The
/// limit is 1,000 in a real run. The turns that the swarm had started before start all the same,
/// and the first script can still go on.
#[test]
fn turns_that_were_started_before_do_not_count_against_the_agent_limit() {
    let hunt = asking("'Find out why.'").replace("await ", "");
    let script = |more: &str| {
        source(&format!(
            "const running = {hunt}; running.catch(() => {{}});\n{more}return await running;"
        ))
    };
    let looks: Vec<String> = ["x", "y", "z"]
        .iter()
        .map(|who| format!("agent('look at {who}', {{label: '{who}'}})"))
        .collect();
    let edited = script(&format!("await Promise.all([{}]);\n", looks.join(", ")));
    let script = script("");
    let pieces = [piece("a", "@a", &[]), piece("b", "@b", &[])];
    let rules = vec![
        rule("coordinator #1", &plan(&pieces), 0, None),
        rule("@a a", &found("a"), 0, Some("@a a")),
        rule("@b b", &found("b"), 0, None),
        rule("coordinator #2", &plan(&[]), 0, None),
        rule("coordinator #3", &done("It is b."), 0, None),
        rule("x", "x", 0, None),
        rule("y", "y", 0, None),
        rule("z", "z", 0, None),
    ];
    // Killed when all but the last turn had ended, or not at all.
    for until in [Until::Ended("coordinator #2", 1), WHOLE] {
        paused(async {
            let mut harness = swarm_run(&script, rules.clone());
            harness.most_agents = 5;
            let order = ["@b b", "coordinator #2", "@a a"];
            released_in(&order, &harness, go(&harness, &script, until)).await;
            harness.gateway.release("@a a");
            let run = go(&harness, &edited, WHOLE).await;
            let what = format!("{until:?}, then {run:?}");
            // Only a turn that was never started can be over the limit.
            if until == WHOLE {
                assert_eq!(completed(run, &what)["status"], "done", "{what}");
            } else {
                assert_eq!(error(run, &what), "AgentLimitError", "{what}");
            }
            let result = completed(go(&harness, &script, WHOLE).await, &what);
            assert_eq!(result["status"], "done", "{what}");
            let turns = ["coordinator #1", "@a a", "@b b", "coordinator #2"];
            let asked = asked(&harness);
            assert!(turns.iter().all(|t| asked[*t] == 1), "{what}: {asked:?}");
        });
    }
}

/// The events of the first execution.
fn events(harness: &Harness) -> Vec<EngineEvent> {
    let event = |line: RecordLine| match line.record {
        Record::Engine { event, .. } => event,
        _ => None,
    };
    harness.records().into_iter().filter_map(event).collect()
}

/// A journal with another order of turns could not be opened again, so a line that would make one
/// is refused before it is written, and so is a turn in another's place.
#[test]
fn a_line_that_does_not_follow_from_the_recorded_swarm_is_not_written() {
    let script = source(&format!("return {SWARM};"));
    paused(async {
        let harness = swarm_run(&script, with(says("")));
        completed(go(&harness, &script, WHOLE).await, "the first execution");
        let first = events(&harness);
        let opened = first
            .iter()
            .position(|e| matches!(e, EngineEvent::SwarmOpened { .. }));
        let (mut another, mut moved) = (first[opened.unwrap()].clone(), None);
        let mut ends = Vec::new();
        if let EngineEvent::SwarmOpened { charter, .. } = &mut another {
            charter.goal = "Find out how.".into();
        }
        for event in &first {
            match event {
                EngineEvent::AgentStarted { request, .. } if moved.is_none() => {
                    let mut request = request.clone();
                    request.call_id.digest = "another".into();
                    let replayed = true;
                    moved = Some(EngineEvent::AgentStarted { request, replayed });
                }
                EngineEvent::AgentFinished { .. } => ends.push(event.clone()),
                _ => {}
            }
        }
        // The first turn has its place in the order, so the second cannot end there.
        let mut early = ends[1].clone();
        if let EngineEvent::AgentFinished { completion_seq, .. } = &mut early {
            *completion_seq = Some(0);
        }
        for (before, event) in [(0, another), (1, moved.unwrap()), (1, early)] {
            let (journal, ..) = RunJournal::open(harness.dir.clone(), &script)
                .await
                .unwrap();
            for known in &first[opened.unwrap()..][..before] {
                journal.record_engine_event(known).await.unwrap();
            }
            let lines = harness.records().len();
            let refused = journal.record_engine_event(&event).await.unwrap_err();
            assert!(
                refused.to_string().contains("no longer matches"),
                "{refused}"
            );
            assert_eq!(harness.records().len(), lines, "{event:?}");
        }
        let resumed = completed(go(&harness, &script, WHOLE).await, "the resume");
        assert_eq!(resumed["status"], "done");
    });
}

/// The same for the engine: it says nothing of a turn that ended in another's place.
#[test]
fn the_engine_checks_the_order_of_turns_before_it_reports_one() {
    let script = source(&format!("return {SWARM};"));
    paused(async {
        let harness = swarm_run(&script, with(says("")));
        completed(go(&harness, &script, WHOLE).await, "the first execution");
        let (journal, ..) = RunJournal::open(harness.dir.clone(), &script)
            .await
            .unwrap();
        let mut config = journal.engine_config(&harness.resolver).unwrap();
        config.swarm_replay.delivered.swap(1, 2);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let run = engine::run(
            engine::parse_script(&script).unwrap(),
            config,
            Arc::new(NoAgents),
            Arc::new(MapResolver::new()),
            tx,
            CancellationToken::new(),
        );
        assert_eq!(error(Some(run.await), "swapped"), "SwarmReplayError");
        let mut reported = Vec::new();
        while let Some(event) = rx.recv().await {
            if let EngineEvent::AgentFinished { completion_seq, .. } = event {
                reported.push(completion_seq);
            }
        }
        // The turn that is out of place ends with the run and was not handed out.
        assert_eq!(reported, [Some(0), None]);
    });
}
/// A backend for a run that has all its answers.
struct NoAgents;
impl AgentBackend for NoAgents {
    fn run_agent(&self, request: AgentRequest) -> BoxFuture<'static, AgentOutcome> {
        panic!("{} was started", request.label)
    }
    fn budget(&self) -> BudgetSnapshot {
        Purse.budget()
    }
}
