#![cfg(feature = "fake-gateway")]
//! What a script read of its budget before its last swarm opened is fixed too. A script that asks
//! for something else when less is left would not find its own swarm again otherwise.
use super::swarm_journal::*;
use crate::support::harness::*;
use futures_util::future::BoxFuture;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use talaria_workflow::{
    engine::{
        self, AgentBackend, AgentOutcome, AgentRequest, BudgetSnapshot, EngineEvent, MapResolver,
        RunOutcome,
    },
    journal::{AdmissionGate, GateDecision, GateReason, Record, ResolvedLaunch, RunJournal},
};
use tokio_util::sync::CancellationToken;

/// Every session costs 100 tokens and some money, over all executions of the run.
#[derive(Clone)]
pub(super) struct Meter {
    total: u64,
    spent: Arc<AtomicU64>,
}
impl Meter {
    pub fn new(total: u64) -> Self {
        let spent = Arc::default();
        Self { total, spent }
    }
    pub fn raised_to(&self, total: u64) -> Self {
        let spent = self.spent.clone();
        Self { total, spent }
    }
}
impl AdmissionGate for Meter {
    fn acquire(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        reason: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        self.spent.fetch_add(100, Ordering::SeqCst);
        Purse.acquire(request, launch, reason)
    }
    fn budget(&self) -> BudgetSnapshot {
        let tokens_spent = self.spent.load(Ordering::SeqCst);
        BudgetSnapshot {
            tokens_total: Some(self.total),
            tokens_spent,
            money_total: None,
            // A sum that no decimal number has exactly.
            money_spent: (0..tokens_spent / 100).map(|_| 0.1).sum(),
        }
    }
}

/// `SWARM` with a goal that names what the script knows by then.
fn swarm(knows: &str) -> String {
    let goal = format!("`Find out why. Known: ${{{knows}}}`");
    SWARM.replace("'Find out why the footer is drawn twice.'", &goal)
}
/// One agent more when less than 850 tokens are left, which is so once the swarm works.
fn when_less_is_left() -> String {
    format!(
        "let x = await agent('look at x1', {{label: 'x1'}});
if (budget.remaining() < 850) x = await agent('look at x2', {{label: 'x2'}});
const out = {}; return out;",
        swarm("[x, budget.money.spent()]")
    )
}
/// Agents for as long as more than 650 tokens are left.
fn while_enough_is_left() -> String {
    format!(
        "const all = [];
while (budget.remaining() > 650) all.push(await agent(`step ${{all.length}}`, {{label: 'step'}}));
const out = {}; return out;",
        swarm("all.length")
    )
}
/// A swarm, an agent that is asked for when less than 650 tokens are left, and another swarm.
fn between_two_swarms() -> String {
    format!(
        "{};
const x = budget.remaining() < 650 ? await agent('look at x1', {{label: 'x1'}}) : 'nothing';
const out = {}; return out;",
        swarm("'nothing'"),
        swarm("[x, budget.money.spent()]")
    )
}
fn harness(script: &str) -> Harness {
    let mut rules: Vec<_> = (["x1", "x2", "step", "after"].iter())
        .map(|label| rule(label, &format!("{label} says so"), 0, None))
        .collect();
    rules.extend([
        rule("coordinator #1", &plan(&[piece("a", "@a", &[])]), 0, None),
        rule("@a a", &found("Once."), 0, None),
        rule("coordinator #2", &done("It is a."), 0, None),
    ]);
    swarm_run(script, rules)
}
/// The script itself, or in a workflow that another one calls.
fn script(harness: &mut Harness, body: &str, in_child: bool) -> String {
    harness.children = MapResolver::new().with_name("front", &source(body));
    source(if in_child {
        "return await workflow('front');"
    } else {
        body
    })
}
async fn run(harness: &Harness, script: &str, until: Until, gate: &Meter) -> Option<RunOutcome> {
    let port = harness.gateway.clone();
    drive_until(harness, script, until, port, gate.clone()).await
}
const WHOLE: Until = Until::Killed(usize::MAX);
/// Once the swarm works, the budget reads differently.
const AT_WORK: Until = Until::Ended("@a a", 1);

fn refused(outcome: Option<RunOutcome>, swarm: &str, what: &str) {
    let Some(RunOutcome::Failed { error }) = outcome else {
        panic!("{what}: {outcome:?}")
    };
    assert_eq!(error.name, "SwarmReplayError", "{what}: {error:?}");
    for name in ["the budget", swarm, "start a new run"] {
        assert!(error.message.contains(name), "{what}: {error:?}");
    }
}
/// The lines that say that a swarm opened, and their length.
fn openings(harness: &Harness) -> Vec<usize> {
    let opened = |record: &Record| {
        matches!(
            record,
            Record::Engine {
                event: Some(EngineEvent::SwarmOpened { .. }),
                ..
            }
        )
    };
    let lines = harness.records().into_iter();
    lines
        .filter(|line| opened(&line.record))
        .map(|line| serde_json::to_string(&line).unwrap().len())
        .collect()
}

/// The three scripts are killed again and again. Each goes on and pays for nothing twice.
#[test]
fn a_script_that_goes_by_its_budget_finds_its_swarm_again() {
    let bodies = [
        when_less_is_left(),
        while_enough_is_left(),
        between_two_swarms(),
    ];
    for (at, body) in bodies.iter().enumerate() {
        for child in [false, true] {
            for lines in some_lines(2, 9, 3 * at + usize::from(child)) {
                let what = format!("in a child: {child}, killed after {lines} lines: {body}");
                let ended = paused(async {
                    let mut harness = harness(&source(body));
                    let script = script(&mut harness, body, child);
                    let gate = Meter::new(1000);
                    let killed = run(&harness, &script, Until::Killed(lines), &gate).await;
                    let again = run(&harness, &script, WHOLE, &gate).await;
                    let Some(RunOutcome::Completed { result }) = again else {
                        panic!("{what}: {again:?}")
                    };
                    assert_eq!(result["status"], "done", "{what}");
                    for (label, times) in asked(&harness) {
                        let most = match label.as_str() {
                            "step" => 4,
                            "x1" => 1,
                            _ => 1 + u32::from(at == 2),
                        };
                        assert!(times <= most, "{what}: {label} was asked {times} times");
                    }
                    killed.is_some()
                });
                if ended {
                    break;
                }
            }
        }
    }
}

/// A script that reads the budget in a loop writes a line that stays short, because only a reading
/// that differs from the one before it is kept.
#[test]
fn many_readings_take_no_room_in_the_journal() {
    let read = "for (let i = 0; i < 5000; i++) sum += budget.spent();";
    let body = format!(
        "let sum = 0; {read}\nawait agent('look at x1', {{label: 'x1'}}); {read}
const out = {}; return out;",
        swarm("sum")
    );
    paused(async {
        let script = source(&body);
        let harness = harness(&script);
        let gate = Meter::new(1000);
        assert!(run(&harness, &script, AT_WORK, &gate).await.is_none());
        let once_more = script.replacen("await agent", "budget.spent(); await agent", 1);
        let killed = run(&harness, &once_more, WHOLE, &gate).await;
        refused(killed, "swarm 1", "one reading more");
        let again = run(&harness, &script, WHOLE, &gate).await;
        assert!(
            matches!(&again, Some(RunOutcome::Completed { result }) if result["status"] == "done"),
            "{again:?}"
        );
        let openings = openings(&harness);
        assert_eq!(openings.len(), 2);
        assert!(openings.iter().all(|size| *size < 2000), "{openings:?}");
    });
}

/// The budget stopped the run, and the person resumes it with a larger one. What the script read
/// before the swarm stays, and from then on it reads the budget that the person gave.
#[test]
fn after_the_last_swarm_the_script_reads_the_budget_of_the_resume() {
    let body = format!(
        "const before = budget.total;
await agent('look at x1', {{label: 'x1'}});
const running = {};
const beside = [budget.total, budget.spent()];
const out = await running;
return {{status: out.status, before, beside, after: budget.total, spent: budget.spent()}};",
        swarm("`${budget.remaining()} of ${budget.total}`")
            .strip_prefix("await ")
            .unwrap()
    );
    for child in [false, true] {
        paused(async {
            let mut harness = harness(&source(&body));
            let script = script(&mut harness, &body, child);
            let gate = Meter::new(300);
            for (total, raised) in [(300, false), (300, false), (5000, true), (7000, true)] {
                let before = harness.gateway.stats().admissions;
                let run = run(&harness, &script, WHOLE, &gate.raised_to(total)).await;
                match run {
                    // The real budget stops the run although the script reads that some is left.
                    Some(RunOutcome::Failed { error }) if !raised => {
                        assert_eq!(error.name, "BudgetExhaustedError", "{error:?}");
                        assert!(before == 0 || harness.gateway.stats().admissions == before);
                    }
                    Some(RunOutcome::Completed { result }) if raised => {
                        let spent = gate.spent.load(Ordering::SeqCst);
                        let read = serde_json::json!({"status": "done", "before": 300, "beside": [300, 100],
                            "after": total, "spent": spent});
                        assert_eq!(result, read, "in a child: {child}");
                    }
                    other => panic!("in a child: {child}, {total}: {other:?}"),
                }
            }
            // The worker that the budget stopped ran once more.
            for (label, times) in asked(&harness) {
                assert_eq!(times, 1 + u32::from(label == "@a a"), "{label}");
            }
        });
    }
}

/// An edited script reads the budget once more than the recorded run did before its last swarm. It
/// is refused before anything is paid, also when it reads in a loop that would never end.
#[test]
fn a_new_reading_in_front_of_an_open_swarm_is_refused() {
    let read = "log(`${budget.money.spent()} spent`);";
    let forever = "while (budget.spent() < 1e9);";
    let one = when_less_is_left();
    let two = between_two_swarms();
    for (body, at, edit, swarm) in [
        (&one, "const out", read, "swarm 1"),
        (&one, "const out", forever, "swarm 1"),
        (&one, "let x", read, "swarm 1"),
        (&two, "await swarm", read, "swarm 1"),
        (&two, "const out", read, "swarm 2"),
        (&two, "const out", forever, "swarm 2"),
    ] {
        for child in [false, true] {
            let what = format!("in a child: {child}, {edit} before {at} in {body}");
            paused(async {
                let mut harness = harness(&source(body));
                let edited = body.replacen(at, &format!("{edit} {at}"), 1);
                let gate = Meter::new(1000);
                // Killed once all its swarms were open.
                let swarms = body.matches("swarm(").count();
                let until = Until::Ended("coordinator #1", swarms);
                let first = script(&mut harness, body, child);
                let begun = run(&harness, &first, until, &gate).await;
                assert!(begun.is_none(), "{what}: {begun:?}");
                let before = (asked(&harness), harness.gateway.stats().sessions);
                let edited = script(&mut harness, &edited, child);
                refused(run(&harness, &edited, WHOLE, &gate).await, swarm, &what);
                let after = (asked(&harness), harness.gateway.stats().sessions);
                assert_eq!(after, before, "{what}");
                let first = script(&mut harness, body, child);
                let again = run(&harness, &first, WHOLE, &gate).await;
                assert!(
                    matches!(&again, Some(RunOutcome::Completed { result }) if result["status"] == "done"),
                    "{what}: {again:?}"
                );
            });
        }
    }
}

/// An edited script that reads the budget once less asks its swarms the same, so it goes on, and
/// the first script does too.
#[test]
fn a_reading_less_changes_nothing() {
    let read = "log(`${budget.spent()} spent`);";
    let edited = between_two_swarms();
    let first = edited.replacen("const out", &format!("{read} const out"), 1);
    let (first, edited) = (source(&first), source(&edited));
    paused(async {
        let harness = harness(&first);
        let gate = Meter::new(1000);
        let both = Until::Ended("coordinator #1", 2);
        assert!(run(&harness, &first, both, &gate).await.is_none());
        for script in [&edited, &first] {
            let run = run(&harness, script, WHOLE, &gate).await;
            assert!(
                matches!(&run, Some(RunOutcome::Completed { result }) if result["status"] == "done"),
                "{run:?}"
            );
        }
    });
}

/// Where nothing may be asked any more.
struct NoAgents(Meter);
impl AgentBackend for NoAgents {
    fn run_agent(&self, request: AgentRequest) -> BoxFuture<'static, AgentOutcome> {
        panic!("{} was asked", request.label)
    }
    fn budget(&self) -> BudgetSnapshot {
        self.0.budget()
    }
}
/// The refusal comes at once, and not only when the script has run for too long without waiting.
#[tokio::test(start_paused = true)]
async fn a_refused_reading_interrupts_a_script_that_never_waits() {
    let body = when_less_is_left();
    let harness = harness(&source(&body));
    let gate = Meter::new(1000);
    let begun = run(&harness, &source(&body), AT_WORK, &gate).await;
    assert!(begun.is_none(), "{begun:?}");
    let edited = body.replacen("const out", "while (budget.spent() < 1e9); const out", 1);
    let edited = source(&edited);
    let (journal, _, _) = RunJournal::open(harness.dir.clone(), &edited)
        .await
        .unwrap();
    let mut config = journal.engine_config(&harness.resolver).unwrap();
    config.max_sync_slice = Duration::from_secs(60);
    let started = Instant::now();
    let outcome = engine::run(
        engine::parse_script(&edited).unwrap(),
        config,
        Arc::new(NoAgents(gate)),
        Arc::new(MapResolver::new()),
        tokio::sync::mpsc::unbounded_channel().0,
        CancellationToken::new(),
    )
    .await;
    refused(Some(outcome), "swarm 1", "a loop that never waits");
    assert!(started.elapsed() < Duration::from_secs(30));
}
