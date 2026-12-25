#![cfg(feature = "fake-gateway")]
//! What a run did before its last swarm opened is fixed, also the order in which the answers came,
//! because the swarm's goal can hold them. What comes after it can be edited.
use super::{swarm_budget::Meter, swarm_journal::*};
use crate::support::harness::*;
use futures_util::future::BoxFuture;
use std::{
    collections::{BTreeMap, BTreeSet},
    future::{pending, ready},
    sync::{Arc, Mutex, atomic::Ordering},
};
use talaria_workflow::{
    engine::{
        self, AgentBackend, AgentOutcome, AgentRequest, BudgetSnapshot, CallId, EngineEvent,
        MapResolver, RunOutcome,
    },
    journal::{
        AdmissionGate, CallOutcome, GateDecision, GateReason, Record, ResolvedLaunch, RunJournal,
        fake_gateway::{FakeOutcome, ScriptRule},
    },
};
use tokio_util::sync::CancellationToken;

/// A goal made of these findings differs when the agents, their answers or their order do.
const LOOK: &str = "const findings = [];
const look = async (what, label) => { findings.push(`${what}: ${await agent(what, {label})}`); };";
const PAIR: &str =
    "await parallel([() => look('look at x1', 'x1'), () => look('look at x2', 'x2')]);";

/// `SWARM` with another goal.
fn asking(goal: &str) -> String {
    SWARM.replace("'Find out why the footer is drawn twice.'", goal)
}
const GOAL: &str = "`Find out why. Suspects: ${findings.join('; ')}`";

/// A script, and the workflow `front` that it can call.
#[derive(Clone, PartialEq)]
struct Script {
    root: String,
    front: String,
}
impl Script {
    fn new(body: &str) -> Self {
        let (root, front) = (source(&format!("{LOOK}\n{body}")), source(""));
        Self { root, front }
    }
    /// All of it in a workflow that the script calls.
    fn in_front(body: &str) -> Self {
        Self {
            root: source("return await workflow('front');"),
            front: Self::new(body).root,
        }
    }
    fn edited(&self, from: &str, to: &str) -> Self {
        let edited = Self {
            root: self.root.replace(from, to),
            front: self.front.replace(from, to),
        };
        assert!(edited != *self, "{from} is not in the script");
        edited
    }
    async fn drive(&self, harness: &mut Harness, until: Until) -> Option<RunOutcome> {
        self.drive_with(harness, until, Purse).await
    }
    async fn drive_with(
        &self,
        harness: &mut Harness,
        until: Until,
        gate: impl AdmissionGate,
    ) -> Option<RunOutcome> {
        harness.children = MapResolver::new().with_name("front", &self.front);
        let port = harness.gateway.clone();
        drive_until(harness, &self.root, until, port, gate).await
    }
}

/// Two turns of the swarm after `agents`.
fn answers(agents: &[&str]) -> Vec<ScriptRule> {
    let mut rules: Vec<ScriptRule> = (agents.iter())
        .map(|label| rule(label, &format!("{label} says so"), 0, None))
        .collect();
    rules.extend([
        rule("coordinator #1", &plan(&[piece("a", "@a", &[])]), 0, None),
        rule("@a a", &found("Once."), 0, None),
        rule("coordinator #2", &done("It is a."), 0, None),
    ]);
    rules
}
const TURNS: [&str; 3] = ["coordinator #1", "@a a", "coordinator #2"];

/// A run, in which order its agents end, and an edit of its script.
struct Case {
    name: &'static str,
    script: Script,
    edited: Script,
    /// Held so that they end in this order. The swarms' turns follow.
    order: Vec<&'static str>,
    /// The run was killed after this one had ended, so many times.
    until: &'static str,
    times: usize,
    fails: &'static str,
    /// What the refusal of the edit has to name.
    names: [&'static str; 2],
}
impl Case {
    fn new(name: &'static str, body: &str, edit: [&str; 2], order: &[&'static str]) -> Self {
        let script = Script::new(body);
        // Where nothing else is said, `slow` ends last.
        let slow = (!order.contains(&"slow")).then_some("slow");
        Self {
            name,
            edited: script.edited(edit[0], edit[1]),
            script,
            order: [order, &TURNS, slow.as_slice()].concat(),
            until: "coordinator #1",
            times: 1,
            fails: "",
            names: ["'clock'", "swarm 1"],
        }
    }
    fn agents(&self) -> Vec<&'static str> {
        let agent = |label: &&str| !TURNS.contains(label) && *label != "swarm";
        self.order.iter().copied().filter(agent).collect()
    }
    /// Run a script with the agents and the turns ending in their order.
    async fn go(&self, harness: &mut Harness, script: &Script, until: Until) -> Option<RunOutcome> {
        let (gateway, log) = (harness.gateway.clone(), harness.log.clone());
        let run = script.drive(harness, until);
        releasing(&self.order, &gateway, &log, run).await
    }
    /// The first script, killed after its swarm opened.
    async fn begun(&self) -> Harness {
        let mut rules = answers(&self.agents());
        for rule in &mut rules {
            let label = rule.label.as_deref().unwrap();
            if label == self.fails {
                rule.outcome = FakeOutcome::Failed;
            }
            if self.order.contains(&label) {
                rule.hold.clone_from(&rule.label);
            }
        }
        let mut harness = swarm_run(&self.script.root, rules);
        let until = Until::Ended(self.until, self.times);
        let run = self.go(&mut harness, &self.script, until).await;
        assert!(run.is_none(), "{}: {run:?}", self.name);
        harness
    }
}
const WHOLE: Until = Until::Killed(usize::MAX);

fn finished(outcome: Option<RunOutcome>, what: &str) {
    match outcome {
        Some(RunOutcome::Completed { result }) => assert_eq!(result["status"], "done", "{what}"),
        other => panic!("{what}: {other:?}"),
    }
}
/// The resume was refused, and says why.
fn refused(outcome: &RunOutcome, names: &[&str], what: &str) {
    let RunOutcome::Failed { error } = outcome else {
        panic!("{what}: {outcome:?}")
    };
    assert_eq!(error.name, "SwarmReplayError", "{what}: {error:?}");
    for name in names.iter().chain(&["start a new run"]) {
        assert!(error.message.contains(name), "{what}: {error:?}");
    }
}
/// Everything that costs something: what was asked, and what the gateway was sent.
fn paid(harness: &Harness) -> (BTreeMap<String, u32>, u32, u32) {
    let stats = harness.gateway.stats();
    (asked(harness), stats.sessions, stats.admissions)
}

fn edits_in_front() -> Vec<Case> {
    let swarm = format!("const out = await {};", asking(GOAL));
    let clock = ["at the clock", "at the calendar"];
    let before = format!("await look('look at the clock', 'clock');\n{PAIR}\n{swarm}\nreturn out;");
    let slow = format!(
        "const slow = look('take your time', 'slow');\n{PAIR}\n/* here */\n{swarm}\nawait slow; return out;"
    );
    let one_more = ["/* here */", "await agent('one more', {label: 'clock'});"];
    let own = format!("{PAIR}\n{swarm} return out;");
    let twice = format!(
        "await {};\nconst first = look('look at x1', 'x1');\nawait look('look at the clock', 'clock');\nawait look('look at x2', 'x2');\nawait first;\nreturn await {};",
        asking("'Find out more.'"),
        asking(GOAL)
    );
    vec![
        Case::new(
            "an agent beside the others",
            &format!(
                "const clock = agent('look at the clock', {{label: 'clock'}});\n{PAIR}\n{swarm}\nawait clock; return out;"
            ),
            clock,
            &["clock", "x2", "x1"],
        ),
        Case::new(
            "an agent before the others",
            &before,
            clock,
            &["clock", "x2", "x1"],
        ),
        Case {
            fails: "clock",
            ..Case::new("one that failed", &before, clock, &["clock", "x2", "x1"])
        },
        // `x1` is asked first and ends last, and `x2` is only asked after the edited agent.
        Case::new(
            "an agent that another one waits for",
            &format!(
                "const first = look('look at x1', 'x1');\nawait look('look at the clock', 'clock');\nawait look('look at x2', 'x2');\nawait first;\n{swarm}\nreturn out;"
            ),
            clock,
            &["clock", "x2", "x1"],
        ),
        Case {
            names: ["'step2'", "swarm 1"],
            ..Case::new(
                "a later one of several in a row beside the swarm",
                &format!(
                    "const row = (async () => {{ for (const n of [1, 2, 3]) await agent(`step ${{n}} of the way`, {{label: `step${{n}}`}}); }})();\n{PAIR}\n{swarm}\nawait row; return out;"
                ),
                [
                    "`step ${n} of the way`",
                    "`step ${n} of the ${n > 1 ? 'new ' : ''}way`",
                ],
                &["step1", "step2", "step3", "x2", "x1"],
            )
        },
        // `slow` goes on or starts again after the swarm opened, but not for an edited script.
        Case {
            until: "slow",
            ..Case::new(
                "a new agent, and another was still at work when the swarm opened",
                &slow,
                one_more,
                &["x2", "x1", "swarm", "slow"],
            )
        },
        Case {
            fails: "slow",
            until: "slow",
            ..Case::new(
                "a new agent, and another failed after the swarm opened",
                &slow,
                one_more,
                &["x2", "x1", "swarm", "slow"],
            )
        },
        Case {
            names: ["'slow'", "swarm 1"],
            ..Case::new(
                "the swarm waits for an agent that had no answer when it opened",
                &slow,
                ["/* here */", "await slow;"],
                &["x2", "x1", "swarm"],
            )
        },
        Case {
            script: Script::in_front(&own),
            edited: Script::in_front(&own).edited("look at x2'", "look at x2 well'"),
            names: ["'x2'", "swarm 1"],
            ..Case::new(
                "an agent in a child workflow",
                &own,
                ["x2'", "x2 '"],
                &["x2", "x1"],
            )
        },
        Case {
            order: [&TURNS[..], &["clock", "x2", "x1", "slow"]].concat(),
            until: "swarm",
            times: 2,
            names: ["'clock'", "swarm 2"],
            ..Case::new("an agent between two swarms", &twice, clock, &[])
        },
        Case {
            names: ["the charter", "swarm 1"],
            ..Case::new(
                "the goal",
                &before,
                ["Find out why", "Find out how"],
                &["clock", "x2", "x1"],
            )
        },
    ]
}

/// The resume ends before it starts or pays for anything, wherever it is killed, and the first
/// script goes on afterwards as if nothing had happened.
#[test]
fn an_edit_in_front_of_an_open_swarm_is_refused_before_anything_is_paid() {
    for (at, case) in edits_in_front().iter().enumerate() {
        for lines in some_lines(2, 6, at) {
            let ended = paused(async {
                let what = format!("{}, killed after {lines} lines", case.name);
                let mut harness = case.begun().await;
                let before = paid(&harness);
                let killed = case
                    .go(&mut harness, &case.edited, Until::Killed(lines))
                    .await;
                let whole = case.go(&mut harness, &case.edited, WHOLE).await;
                refused(&whole.unwrap(), &case.names, &what);
                if let Some(run) = &killed {
                    refused(run, &case.names, &what);
                }
                assert_eq!(paid(&harness), before, "{what}");
                let run = case.go(&mut harness, &case.script, WHOLE).await;
                finished(run, &what);
                let swarms = u32::try_from(opened_last(&harness)).unwrap();
                for (label, times) in asked(&harness) {
                    let turn = TURNS.contains(&label.as_str());
                    let times_due = match label == case.fails && case.until == case.fails {
                        true => 2,
                        false if turn => swarms,
                        false => 1,
                    };
                    assert_eq!(times, times_due, "{what}: {label}");
                }
                killed.is_some()
            });
            if ended {
                break;
            }
        }
    }
}

/// An edit after the swarm costs what it asks for and nothing else, also after a kill, and the
/// first script still goes on.
#[test]
fn an_edit_after_the_last_swarm_pays_only_for_itself() {
    let body = format!(
        "const more = [];\nconst slow = look('take your time', 'slow');\n{PAIR}\nconst out = await {};\nawait slow;\nconst after = await agent('write it down', {{label: 'after'}});\n/* here */\nawait Promise.all(more);\nreturn out;",
        asking(GOAL)
    );
    let another = format!("await {};", asking("'Find out more.'"));
    let edits: [(&str, [&str; 2], &[&str]); 6] = [
        (
            "an agent",
            ["write it down", "write it down well"],
            &["after"],
        ),
        (
            "a new agent",
            ["/* here */", "await agent('one more', {label: 'clock'});"],
            &["clock"],
        ),
        (
            "a new agent that runs beside the kept ones",
            [
                "await slow;",
                "more.push(agent('one more', {label: 'clock'})); await slow;",
            ],
            &["clock"],
        ),
        ("another swarm", ["/* here */", &another], &TURNS),
        (
            "the use of the answer",
            ["return out;", "return {...out, text: out.answer + after};"],
            &[],
        ),
        ("a remark", ["/* here */", "/* there */"], &[]),
    ];
    for (at, (name, edit, pays)) in edits.into_iter().enumerate() {
        let order = ["x2", "x1", "swarm", "slow"];
        let case = Case::new(name, &body, edit, &order);
        let mut not_killed = 0;
        for (nth, lines) in some_lines(3, 9, 2 * at).enumerate() {
            // Either script goes on after the edit, but not after each kill.
            let first = (at + nth) % 2 == 0;
            for back in &[first, !first][..1 + usize::from(every_line())] {
                let whole = paused(async {
                    let what = format!("{name}, killed after {lines} lines, back {back}");
                    let mut harness = case.begun().await;
                    harness.gateway.set_rules(
                        [
                            answers(&["slow", "x1", "x2"]),
                            vec![rule("after", "ok", 0, None), rule("clock", "ok", 0, None)],
                        ]
                        .concat(),
                    );
                    finished(case.go(&mut harness, &case.script, WHOLE).await, &what);
                    assert!(asked(&harness).values().all(|times| *times == 1), "{what}");
                    let until = Until::Killed(lines);
                    let run = case.go(&mut harness, &case.edited, until).await;
                    let whole = run.is_some();
                    if whole {
                        finished(run, &what);
                    }
                    let script = if *back { &case.script } else { &case.edited };
                    finished(case.go(&mut harness, script, WHOLE).await, &what);
                    for (label, times) in asked(&harness) {
                        let most =
                            1 + u32::from(pays.contains(&label.as_str()) && label != "clock");
                        let least = if *back { 1 } else { most };
                        assert!((least..=most).contains(&times), "{what}: {label} {times}");
                    }
                    if name.contains("beside") && !back {
                        let last = ended(&harness).pop();
                        assert_eq!(last.as_deref(), Some("clock"), "{what}");
                    }
                    whole
                });
                not_killed += usize::from(whole);
            }
            // Each script has gone on after an edit that nothing killed.
            if not_killed == 2 {
                break;
            }
        }
    }
}

/// An agent can be taken out in front of the swarm when the goal stays the same without it. The
/// others keep their order, and for the first script it keeps its place among them.
#[test]
fn an_agent_that_is_taken_out_leaves_the_others_in_their_order() {
    let body = format!(
        "let last;
const ask = async (what, label) => {{ last = await agent(what, {{label}}); }};
await parallel([() => ask('look at the clock', 'clock'), () => ask('look at x1', 'x1'), () => ask('look at x2', 'x2')]);
const out = await {}; return out;",
        asking("`Find out why. The last one said: ${last}`")
    );
    let without = ["() => ask('look at the clock', 'clock'), ", ""];
    let case = Case::new("taken out", &body, without, &["clock", "x2", "x1"]);
    for lines in some_lines(2, 5, 0) {
        let ended = paused(async {
            let what = format!("killed after {lines} lines");
            let mut harness = case.begun().await;
            let until = Until::Killed(lines);
            let killed = case.go(&mut harness, &case.edited, until).await;
            for script in [&case.edited, &case.script, &case.edited] {
                finished(case.go(&mut harness, script, WHOLE).await, &what);
            }
            assert!(asked(&harness).values().all(|times| *times == 1), "{what}");
            killed.is_some()
        });
        if ended {
            break;
        }
    }
}

/// Without the last swarm nothing new is asked, so nothing is refused. A new agent in its place is.
#[test]
fn a_script_that_lost_its_swarm_starts_nothing_new() {
    let first = format!(
        "const out = await {};\nreturn out;",
        asking("'Find out more.'")
    );
    for (edit, new) in [
        ("{status: 'done'}", false),
        ("await agent('one more')", true),
    ] {
        let swarm = asking("'Find out more.'");
        let edit = [&*format!("await {swarm}"), edit];
        let case = Case::new("no swarm", &first, edit, &[]);
        paused(async {
            let mut harness = case.begun().await;
            let before = paid(&harness);
            let run = case.go(&mut harness, &case.edited, WHOLE).await;
            if new {
                refused(&run.unwrap(), &["'one more'", "swarm 1"], "no swarm");
            } else {
                finished(run, "no swarm");
            }
            assert_eq!(paid(&harness), before);
            finished(case.go(&mut harness, &case.script, WHOLE).await, "again");
        });
    }
}

/// Another script opened the second swarm, on answers that came in another order. That order is the
/// recorded one from then on: this script always goes on, and the first one is refused.
#[tokio::test(start_paused = true)]
async fn the_script_that_opened_another_swarm_fixes_what_came_before_it() {
    let swarms = format!(
        "const out = await {};\nawait {};\nreturn out;",
        asking(GOAL),
        asking("'Find out more.'")
    );
    let order = ["x2", "x1"];
    let mut case = Case::new(
        "first",
        &format!("{PAIR}\n{swarms}"),
        ["x1'", "x1 '"],
        &order,
    );
    // The findings are in the same order in the end, so the goal is the same.
    case.edited = Script::new(&format!(
        "await look('look at x1', 'x1');\nawait look('look at x2', 'x2');\nfindings.reverse();\n{swarms}"
    ));
    let mut harness = case.begun().await;
    let mut lines = 20;
    while opened_last(&harness) < 2 {
        let until = Until::Killed(lines);
        let run = case.go(&mut harness, &case.edited, until).await;
        assert!(run.is_none(), "{run:?}");
        lines += 2;
    }
    finished(case.go(&mut harness, &case.edited, WHOLE).await, "other");
    let before = paid(&harness);
    let run = case.go(&mut harness, &case.script, WHOLE).await;
    refused(&run.unwrap(), &["swarm 1"], "first");
    assert_eq!(paid(&harness), before);
    finished(case.go(&mut harness, &case.edited, WHOLE).await, "again");
}

/// The budget is used up while two workers wait to start, so neither of them starts.
#[derive(Clone)]
struct BothTooLate(SmallPurse);
impl AdmissionGate for BothTooLate {
    fn acquire(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        reason: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        let decided = self.0.acquire(request, launch, reason);
        if !request.label.starts_with('@') {
            return decided;
        }
        let used_up = self.0.1.clone();
        Box::pin(async move {
            while !used_up.load(Ordering::SeqCst) {
                tokio::time::sleep(elapsed(1)).await;
            }
            GateDecision::Skip
        })
    }
    fn budget(&self) -> BudgetSnapshot {
        self.0.budget()
    }
}
/// The budget stopped one turn before the other. The next execution ran both and they ended in some
/// order, and that order counts.
#[test]
fn a_turn_that_the_budget_stopped_has_no_place_in_the_order() {
    let script = source(&format!(
        "const out = await {SWARM}; await agent('look', {{label: 'own'}}); return out;"
    ));
    let edited = script.replace("agent('look'", "agent('look again'");
    let mut rules = answers(&["own"]);
    rules[1].final_text = plan(&[piece("a", "@a", &[]), piece("b", "@b", &[])]);
    rules.push(rule("@b b", &found("Twice."), 0, None));
    rules.push(rule("coordinator #3", &done("It is b."), 0, None));
    for rule in &mut rules {
        let label = rule.label.as_ref().unwrap();
        rule.hold = label.starts_with('@').then(|| label.clone());
    }
    for order in [["@a a", "@b b"], ["@b b", "@a a"]] {
        paused(async {
            let harness = swarm_run(&script, rules.clone());
            let purse = BothTooLate(SmallPurse("@b b", Arc::default()));
            let stopped = harness.run_with(&script, purse).await.outcome;
            assert!(
                matches!(&stopped, RunOutcome::Failed { error } if error.name == "BudgetExhaustedError"),
                "{stopped:?}"
            );
            for script in [&edited, &script] {
                let run = harness.run_with(script, Purse);
                let run = released_in(&order, &harness, run).await;
                finished(Some(run.outcome), "resumed");
            }
            // The budget stopped both workers, and each ran once more.
            for (label, times) in asked(&harness) {
                let twice = label.starts_with('@') || label == "own";
                assert_eq!(times, 1 + u32::from(twice), "{label}");
            }
        });
    }
}

/// An agent beside the swarm ended after it had opened, or has not ended yet. It runs again or goes
/// on, with the same route or another, and nothing is refused.
#[test]
fn an_unedited_script_goes_on_whatever_became_of_the_agent_beside_the_swarm() {
    let body = format!(
        "const slow = agent('take your time', {{label: 'slow', tier: 'cheap'}});\n{PAIR}\nconst out = await {};\nawait slow; return out;",
        asking(GOAL)
    );
    for (name, fails, until, route, times) in [
        ("at work", "", "coordinator #1", "", 1),
        ("at work on another route", "", "coordinator #1", "new", 2),
        ("answered", "", "slow", "", 1),
        ("answered on another route", "", "slow", "new", 2),
        ("failed", "slow", "slow", "", 2),
        ("failed on another route", "slow", "slow", "new", 2),
    ] {
        let order = ["x2", "x1", "swarm", "slow"];
        let order = &order[..if until == "slow" { 4 } else { 3 }];
        let case = Case {
            fails,
            until,
            ..Case::new(name, &body, ["'cheap'", "'other'"], order)
        };
        paused(async {
            let mut harness = case.begun().await;
            if !route.is_empty() {
                let tiers = [("cheap", route), ("strong", route)];
                harness.resolver.tiers = tiers.map(|(t, m)| (t.into(), m.into())).into();
            }
            for until in [Until::Killed(12), Until::Killed(25), WHOLE] {
                if let Some(run) = case.go(&mut harness, &case.script, until).await {
                    finished(Some(run), name);
                }
            }
            assert!(asked(&harness)["slow"] >= times, "{name}");
            assert!(
                asked(&harness)
                    .iter()
                    .all(|(label, times)| label == "slow" || *times == 1),
                "{name}: {:?}",
                asked(&harness)
            );
        });
    }
}

/// Someone answered `abort` for `slow` while the run was down.
#[derive(Default)]
struct Aborts(Mutex<Vec<String>>);
impl AgentBackend for Aborts {
    fn run_agent(&self, request: AgentRequest) -> BoxFuture<'static, AgentOutcome> {
        self.0.lock().unwrap().push(request.label.clone());
        if request.label == "slow" {
            let reason = "the operator aborted the run".into();
            Box::pin(ready(AgentOutcome::Abort { reason }))
        } else {
            Box::pin(pending())
        }
    }
    fn budget(&self) -> BudgetSnapshot {
        Purse.budget()
    }
}
/// The kept answers wait to be handed out, and each would lead on. The end of the run does not wait
/// for them.
#[tokio::test(start_paused = true)]
async fn an_abort_comes_before_the_kept_answers() {
    let body = format!(
        "const slow = agent('take your time', {{label: 'slow'}});\n{PAIR}\nconst out = await {};\nfor (const n of [1, 2, 3]) await agent(`step ${{n}}`, {{label: 'step' + n}});\nawait agent('write it down');\nawait slow; return out;",
        asking(GOAL)
    );
    let mut case = Case::new(
        "abort",
        &body,
        ["write it down", "write it down well"],
        &["x2", "x1"],
    );
    case.order.splice(5..5, ["step1", "step2", "step3"]);
    case.until = "step3";
    let harness = {
        let mut harness = case.begun().await;
        harness.children = MapResolver::new();
        harness
    };
    let script = &case.edited.root;
    let (journal, _, _) = RunJournal::open(harness.dir.clone(), script).await.unwrap();
    let config = journal.engine_config(&harness.resolver).unwrap();
    let (tx, mut events) = tokio::sync::mpsc::unbounded_channel();
    let backend = Arc::new(Aborts::default());
    let run = engine::run(
        engine::parse_script(script).unwrap(),
        config,
        backend.clone(),
        Arc::new(MapResolver::new()),
        tx,
        CancellationToken::new(),
    );
    let outcome = tokio::select! {
        outcome = run => outcome,
        () = a_minute() => panic!("the kept answers hold up the end of the run"),
    };
    assert!(matches!(outcome, RunOutcome::Aborted { .. }), "{outcome:?}");
    assert_eq!(*backend.0.lock().unwrap(), ["slow"]);
    let mut handed = Vec::new();
    while let Ok(event) = events.try_recv() {
        match event {
            EngineEvent::SwarmOpened { .. } => handed.clear(),
            EngineEvent::AgentFinished {
                call_id,
                completion_seq: Some(_),
                ..
            } => handed.push(call_id),
            _ => {}
        }
    }
    assert!(
        handed.is_empty(),
        "handed out after the swarm opened: {handed:?}"
    );
}

struct Random(u64);
impl Random {
    /// SplitMix64, so a seed names the same history everywhere.
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % below
    }
}

/// Which version of each part a script has. Of a part in `MAY_BE_MISSING`, 0 says that it is not
/// there.
type Edits = [u64; 13];
const PARTS: [&str; 13] = [
    "late", "warm", "x1", "x2", "x3", "x4", "added", "swarm 1", "between", "swarm 2", "after",
    "extra", "swarm 3",
];
const MAY_BE_MISSING: [usize; 3] = [6, 11, 12];
/// The parts that decide how the first, the second and the third swarm are asked. `late` is awaited
/// between the second and the third.
const ASKED_BEFORE: [&[usize]; 4] = [
    &[],
    &[1, 2, 3, 4, 5, 6, 7],
    &[1, 2, 3, 4, 5, 6, 7, 8, 9],
    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12],
];
fn look(edits: &Edits, part: usize) -> String {
    let (label, version) = (PARTS[part], edits[part]);
    if version == 0 && MAY_BE_MISSING.contains(&part) {
        return "null".into();
    }
    format!("look('{}', '{label}')", prompt(edits, part))
}
fn prompt(edits: &Edits, part: usize) -> String {
    format!("look at {}, take {}", PARTS[part], edits[part])
}
/// `in_child`: everything up to the second swarm is in a workflow that the script calls.
fn random_script(edits: &Edits, in_child: bool) -> Script {
    let swarm = |part: usize| match edits[part] {
        0 if MAY_BE_MISSING.contains(&part) => "{status: 'done'}".into(),
        version => format!(
            "await {}",
            asking(&GOAL.replace("why", &format!("why, {} {version}", PARTS[part])))
        ),
    };
    let look = |part: usize| look(edits, part);
    let front = format!(
        "const late = {};
await {};
await parallel([() => {}, async () => {{ await {}; await {}; }}, () => {}]);
await {};
const first = {};
await {};
const second = {};
await late;",
        look(0),
        look(1),
        look(2),
        look(3),
        look(4),
        look(5),
        look(6),
        swarm(7),
        look(8),
        swarm(9),
    );
    let back = format!(
        "await parallel([() => {}, () => {}]);
const third = {};
return {{status: [first, second, third].map(s => s.status).join(' ')}};",
        look(10),
        look(11),
        swarm(12),
    );
    // What is read of the budget is part of what the swarms are asked. `late` comes at any time.
    let look = LOOK.replace(
        "{label})}",
        "{label})}, ${label === 'late' ? '' : budget.spent()}",
    );
    if in_child {
        Script {
            root: source(&format!(
                "{look}\nconst {{first, second, found}} = await workflow('front');\nfindings.push(...found);\n{back}"
            )),
            front: source(&format!(
                "{look}\n{front}\nreturn {{first, second, found: findings}};"
            )),
        }
    } else {
        Script {
            root: source(&format!("{look}\n{front}\n{back}")),
            front: source(""),
        }
    }
}
/// Every session costs something, and the budget is used up when the agent of the purse starts.
#[derive(Clone)]
struct Costly(Meter, SmallPurse);
impl AdmissionGate for Costly {
    fn acquire(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        reason: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        drop(self.0.acquire(request, launch, reason));
        self.1.acquire(request, launch, reason)
    }
    fn budget(&self) -> BudgetSnapshot {
        let mut budget = self.0.budget();
        budget.tokens_spent += self.1.budget().tokens_spent;
        budget
    }
}
/// The prompts of the agents that the journal has.
fn known(harness: &Harness) -> BTreeSet<String> {
    let started = |record| match record {
        Record::Engine {
            event: Some(EngineEvent::AgentStarted { request, .. }),
            ..
        } => Some(request.prompt),
        _ => None,
    };
    let records = harness.records().into_iter();
    records.filter_map(|line| started(line.record)).collect()
}

/// One random history: agents at random speeds, up to three swarms with goals in the order of
/// arrival, and executions with random edits that are killed or stopped at random lines or run out
/// of budget. Before each it is decided whether it has to be refused or has to go on.
async fn history(seed: u64) {
    let mut random = Random(seed * 7919 + 13);
    let mut rules: Vec<ScriptRule> = (PARTS.iter().filter(|part| !part.starts_with("swarm")))
        .map(|label| {
            let mut one = rule(label, &format!("{label} says so"), random.next(3000), None);
            if random.next(5) == 0 {
                one.outcome = FakeOutcome::Failed;
            }
            one
        })
        .collect();
    rules.extend([
        rule(
            "coordinator #1",
            &plan(&[piece("a", "@a", &[]), piece("b", "@b", &[])]),
            300,
            None,
        ),
        rule("@a a", &found("Once."), random.next(2000), None),
        rule("@b b", &found("Twice."), random.next(2000), None),
        rule("coordinator #2", &plan(&[]), 100, None),
        rule("coordinator #3", &done("It is b."), 100, None),
        rule("coordinator #4", &done("It is b."), 100, None),
    ]);
    let in_child = random.next(2) == 0;
    let mut edits: Edits = [0; 13];
    let mut harness = swarm_run(&random_script(&edits, in_child).root, rules);
    // How many swarms were opened, and the script that opened the last of them.
    let (mut most, mut fixed) = (0, edits);
    let meter = Meter::new(1_000_000);
    let mut steps = vec![format!("seed {seed}, in a child: {in_child}")];
    for round in 0..11 {
        match random.next(4) {
            // Go back to the script that got furthest, or edit something after its last swarm.
            0 => edits = fixed,
            1 => {
                edits = fixed;
                edits[8 + random.next(5) as usize] = random.next(3);
            }
            _ => edits[random.next(13) as usize] = random.next(3),
        }
        if most == 3 && edits[12] == 0 {
            // What a script without its last swarm may do has its own test.
            edits[12] = 1;
        }
        let lines = 5 + random.next(130) as usize;
        let until = match random.next(6) {
            0 => Until::Stopped(lines),
            1 => WHOLE,
            _ => Until::Killed(lines),
        };
        // One time in four the budget is used up when some agent asks to start.
        let broke = ["x3", "between", "after", "@a a", "@b b", "coordinator #2"];
        let broke = broke.get(random.next(24) as usize).copied().unwrap_or("");
        // It goes on if it asks all recorded swarms the same as the script that opened them, and if
        // the agent beside them is no new one.
        let same = ASKED_BEFORE[most]
            .iter()
            .all(|part| edits[*part] == fixed[*part]);
        let goes_on = same && (most == 0 || known(&harness).contains(&prompt(&edits, 0)));
        let before = paid(&harness);
        steps.push(format!(
            "{edits:?} {until:?}, budget ends at '{broke}', {most} swarms open, goes on: {goes_on}"
        ));
        let what = steps.join("\n");
        let run = random_script(&edits, in_child);
        let ended = run
            .drive_with(
                &mut harness,
                until,
                Costly(meter.clone(), SmallPurse(broke, Arc::default())),
            )
            .await;
        if goes_on {
            match ended {
                None => {}
                Some(RunOutcome::Completed { result }) => {
                    assert_eq!(result["status"], "done done done", "{what}");
                }
                Some(RunOutcome::Aborted { .. }) if matches!(until, Until::Stopped(_)) => {}
                Some(RunOutcome::Failed { error })
                    if error.name == "BudgetExhaustedError" && !broke.is_empty() => {}
                Some(other) => panic!("{other:?}\n{what}"),
            }
        } else {
            match ended {
                None => {}
                Some(RunOutcome::Aborted { .. }) if matches!(until, Until::Stopped(_)) => {}
                Some(outcome) => refused(&outcome, &[], &what),
            }
            assert_eq!(paid(&harness), before, "{what}");
        }
        let opened = opened_last(&harness);
        if round == 0 || opened > most {
            (most, fixed) = (opened, edits);
        }
        if goes_on && until == WHOLE {
            let all = 2 + usize::from(edits[12] > 0);
            assert!(opened == all || !broke.is_empty(), "{what}");
        }
    }
    let what = steps.join("\n");
    let last = random_script(&fixed, in_child);
    match last.drive_with(&mut harness, WHOLE, meter).await {
        Some(RunOutcome::Completed { result }) => {
            assert_eq!(result["status"], "done done done", "{what}");
        }
        other => panic!("at the end: {other:?}\n{what}"),
    }
    paid_once(&harness, &what);
}
/// How many swarms the last execution opened.
fn opened_last(harness: &Harness) -> usize {
    let records = harness.records();
    let last = records
        .iter()
        .rposition(|line| matches!(line.record, Record::RunResumed { .. }))
        .unwrap_or(0);
    let opened = |record: &Record| {
        matches!(
            record,
            Record::Engine {
                event: Some(EngineEvent::SwarmOpened { .. }),
                ..
            }
        )
    };
    records[last..]
        .iter()
        .filter(|line| opened(&line.record))
        .count()
}
fn paid_once(harness: &Harness, what: &str) {
    let mut calls: BTreeMap<String, CallId> = BTreeMap::new();
    let mut done = Vec::new();
    for line in harness.records() {
        match line.record {
            Record::CallIntent {
                key,
                call_id,
                label,
                ..
            } => {
                assert!(!done.contains(&call_id), "{label} ran again\n{what}");
                calls.insert(key, call_id);
            }
            Record::CallFinished {
                key,
                outcome: CallOutcome::Completed { .. },
                ..
            } => {
                done.push(calls[&key].clone());
            }
            _ => {}
        }
    }
}

#[test]
fn random_edits_are_refused_or_go_on_as_expected() {
    for seed in seeds(&[1, 3, 6, 11], 0..12) {
        paused(history(seed));
    }
}
