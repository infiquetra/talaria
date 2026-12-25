#![cfg(feature = "fake-gateway")]
//! Random scripts and random histories. A script is a random program: agents in a row, beside each
//! other, raced, in loops and pipelines, the same prompt more than once, branches on answers and on
//! the budget, child workflows, and swarms with goals that hold everything that is known by then.
//! Every execution has other answers, failures, speeds, routes, budgets and operators.
//!
//! Every test run has a few histories. `TALARIA_SWARM_SEEDS=0..400` picks others, and
//! `TALARIA_SWARM_TRIGGERS=edits,back,stops,limits,parks` says what may happen in all of them.
//! Without it each seed picks its own.
use super::swarm_journal::{done, found, open, paused, piece, plan, seeds, swarm_run};
use crate::support::harness::*;
use futures_util::future::BoxFuture;
use std::{
    collections::{BTreeMap, BTreeSet},
    future::pending,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};
use talaria_workflow::{
    engine::{self, AgentRequest, BudgetSnapshot, EngineEvent, MapResolver, RunOutcome},
    journal::{
        AdmissionGate, CallOutcome, CreateSession, GateDecision, GatePermit, GateReason,
        GatewayPort, JournaledBackend, PortError, Receipt, Record, Resolution, ResolvedLaunch,
        RetryPolicy, SessionBound, StopSource, StopTurn, SubmitTurn,
        fake_gateway::{FakeGateway, FakeOutcome, ScriptRule},
        replay_parked,
    },
};
use tokio_util::sync::CancellationToken;

/// Half a minute on the real clock, to give up on something that hangs.
async fn long() {
    let started = std::time::Instant::now();
    while started.elapsed().as_secs() < 30 {
        tokio::time::sleep(elapsed(60_000)).await;
    }
}
struct Random(u64);
impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % below
    }
    fn one_in(&mut self, n: u64) -> bool {
        self.next(n) == 0
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Ask {
    who: u64,
    version: u64,
    tier: u64,
}
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Look(Ask),
    Parallel(Vec<Vec<Ask>>),
    Pipeline(Vec<Ask>),
    Beside(Vec<Ask>),
    Join,
    Race(Ask, Ask),
    IfNull(Ask, Ask),
    IfLess(u64, Ask),
    WhileMore(u64, Ask),
    Read(u64),
    Misc(u64),
    Child(Vec<Step>, bool),
    Swarm {
        version: u64,
        fallback: u64,
        beside: Vec<Ask>,
    },
}
fn ask(r: &mut Random) -> Ask {
    Ask {
        who: r.next(8),
        version: r.next(3),
        tier: r.next(3),
    }
}
fn asks(r: &mut Random, most: u64) -> Vec<Ask> {
    (0..=r.next(most)).map(|_| ask(r)).collect()
}
fn step(r: &mut Random, child: bool) -> Step {
    match r.next(if child { 19 } else { 22 }) {
        0 | 1 => Step::Look(ask(r)),
        2 | 3 => Step::Parallel((0..2 + r.next(2)).map(|_| asks(r, 2)).collect()),
        4 => Step::Pipeline(asks(r, 3)),
        5 | 6 => Step::Beside(asks(r, 2)),
        7 => Step::Join,
        8 => Step::Race(ask(r), ask(r)),
        9 => Step::IfNull(ask(r), ask(r)),
        10 => Step::IfLess(500 + r.next(6) * 300, ask(r)),
        11 => Step::WhileMore(500 + r.next(6) * 300, ask(r)),
        12 => Step::Read(r.next(3)),
        13 => Step::Misc(r.next(4)),
        14..=18 => Step::Swarm {
            version: r.next(3),
            fallback: r.next(4),
            beside: if r.one_in(2) { asks(r, 2) } else { vec![] },
        },
        _ => Step::Child(
            (0..1 + r.next(3)).map(|_| step(r, true)).collect(),
            r.one_in(3),
        ),
    }
}
fn program(r: &mut Random) -> Vec<Step> {
    let mut steps: Vec<Step> = (0..3 + r.next(5)).map(|_| step(r, false)).collect();
    if !format!("{steps:?}").contains("Swarm") {
        steps.push(Step::Swarm {
            version: 0,
            fallback: 1,
            beside: vec![],
        });
    }
    steps
}
fn edit(r: &mut Random, steps: &[Step]) -> Vec<Step> {
    let mut steps = steps.to_vec();
    let at = r.next(steps.len() as u64) as usize;
    match r.next(5) {
        0 => {
            steps.insert(at, step(r, false));
        }
        1 if steps.len() > 1 => {
            steps.remove(at);
        }
        2 => steps.push(step(r, false)),
        3 if steps.len() > 1 => {
            let other = r.next(steps.len() as u64) as usize;
            steps.swap(at, other);
        }
        _ => steps[at] = step(r, false),
    }
    steps
}

const PRELUDE: &str = r"
const findings = []; const beside = []; let last = '';
const note = x => { findings.push(String(x)); };
const look = async (what, opts) => {
  let got;
  try { got = await agent(what, opts); } catch (e) { note(`${what}!${e.name}`); if (STRICT) throw e; return null; }
  last = got; note(`${what}=${got}`); return got;
};
const snaps = [];
const hunt = async (version) => {
  const before = findings.join('; ');
  const out = await swarm({
    charter: {goal: `v${version}: ${FULL ? before : ''}`.slice(0, 19000), criteria: ['The cause is named.']},
    roles: {coordinator: {tools: ['file'], ladder: [['strong']]}, worker: {tools: ['file'], ladder: [['cheap']]}},
    budget: {at_once: 3},
  });
  snaps.push(before);
  note(`${out.status} ${out.answer} ${out.pieces.map(p => p.outcome + p.summary).join()}`);
};
const settle = async () => { while (beside.length) { try { await beside.shift(); } catch (e) { note(e.name); } } };
";
fn js(ask: &Ask) -> String {
    let tier = ["", ", tier: 'cheap'", ", tier: 'mid'"][ask.tier as usize];
    format!(
        "look('look at x{} v{}', {{label: 'x{}'{tier}}})",
        ask.who, ask.version, ask.who
    )
}
fn body(steps: &[Step], children: &mut Vec<String>, strict: Style) -> String {
    let mut out = String::new();
    let row = |asks: &[Ask]| {
        let looks: Vec<String> = asks.iter().map(|a| format!("await {};", js(a))).collect();
        format!("async () => {{ {} }}", looks.join(" "))
    };
    for step in steps {
        out += &match step {
            Step::Look(a) => format!("await {};", js(a)),
            Step::Parallel(rows) => format!(
                "await parallel([{}]);",
                rows.iter().map(|r| row(r)).collect::<Vec<_>>().join(", ")
            ),
            Step::Pipeline(asks) => format!(
                "await pipeline([{}], f => f(), (got, _, i) => look(`go on with ${{i}} after ${{got}}`, {{label: 'x0'}}));",
                asks.iter()
                    .map(|a| format!("() => {}", js(a)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Step::Beside(asks) => asks
                .iter()
                .map(|a| format!("beside.push({}); beside.at(-1).catch(() => {{}});", js(a)))
                .collect(),
            Step::Join => "await settle();".into(),
            Step::Race(a, b) => format!("await Promise.race([{}, {}]);", js(a), js(b)),
            Step::IfNull(a, b) => format!("if (await {} === null) await {};", js(a), js(b)),
            Step::IfLess(n, a) => format!("if (budget.remaining() < {n}) await {};", js(a)),
            Step::WhileMore(n, a) => format!(
                "for (let i = 0; i < 4 && budget.remaining() > {n}; i++) await {};",
                js(a)
            ),
            Step::Read(0) => "note(budget.spent());".into(),
            Step::Read(1) => "note(budget.total); note(budget.money.spent());".into(),
            Step::Read(_) => "for (let i = 0; i < 5; i++) note(budget.remaining());".into(),
            Step::Misc(0) => "note(random('k'));".into(),
            Step::Misc(1) => "note(now()); log(last);".into(),
            Step::Misc(2) => "note(cutShort().length); phase('next');".into(),
            Step::Misc(_) => "await null; await null; note(findings.length);".into(),
            Step::Child(steps, wait) => {
                let inside = body(steps, &mut Vec::new(), strict);
                let name = format!("child{}", children.len());
                children.push(source(&format!(
                    "{}{inside}\nawait settle(); return findings.join('; ');",
                    prelude(strict)
                )));
                let call = format!(
                    "(async () => {{ try {{ note(await workflow('{name}', {{known: findings.length}})); }} catch (e) {{ note(e.name); if (STRICT) throw e; }} }})()"
                );
                if *wait {
                    format!("await {call};")
                } else {
                    format!("beside.push({call}); beside.at(-1).catch(() => {{}});")
                }
            }
            Step::Swarm {
                version,
                fallback,
                beside,
            } => {
                let beside: String = beside
                    .iter()
                    .map(|a| format!("beside.push({}); beside.at(-1).catch(() => {{}});", js(a)))
                    .collect();
                let caught = match fallback {
                    0 => "throw e;".to_owned(),
                    1 => "note(e.name);".to_owned(),
                    2 => "note(e.name); await look('fall back', {label: 'x1'});".to_owned(),
                    _ => format!(
                        "note(e.name); try {{ await hunt({version} + 10); }} catch (e) {{ note(e.name); }}"
                    ),
                };
                format!(
                    "{{ const h = hunt({version}); h.catch(() => {{}}); {beside} try {{ await h; }} catch (e) {{ {caught} }} }}"
                )
            }
        };
        out.push('\n');
    }
    out
}
/// Whether an error ends the script, and whether a goal holds all that is known by then.
type Style = (bool, bool);
fn prelude(strict: Style) -> String {
    PRELUDE
        .replace("STRICT", if strict.0 { "true" } else { "false" })
        .replace("FULL", if strict.1 { "true" } else { "false" })
}
#[derive(Clone, PartialEq)]
struct Program {
    root: String,
    children: Vec<String>,
}
impl Program {
    fn new(steps: &[Step], strict: Style) -> Self {
        let mut children = Vec::new();
        let inside = body(steps, &mut children, strict);
        Self {
            root: source(&format!(
                "{}{}\nawait settle(); return {{status: 'end', snaps, findings}};",
                prelude(strict),
                inside.replace("STRICT", if strict.0 { "true" } else { "false" })
            )),
            children,
        }
    }
    fn resolver(&self) -> MapResolver {
        let mut all = MapResolver::new();
        for (n, source) in self.children.iter().enumerate() {
            all = all.with_name(&format!("child{n}"), source);
        }
        all
    }
}

/// 100 tokens a session, over all executions, and one more each time somebody looks.
#[derive(Clone)]
struct Purse {
    total: u64,
    spent: Arc<AtomicU64>,
    skips: bool,
    /// The provider of the middle tier has no credit left.
    dry: bool,
}
impl AdmissionGate for Purse {
    fn acquire(
        &self,
        request: &AgentRequest,
        _: &ResolvedLaunch,
        _: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        if self.dry && request.tier.as_deref() == Some("mid") {
            return Box::pin(async { GateDecision::Skip });
        }
        if self.skips && self.spent.load(Ordering::SeqCst) >= self.total {
            return Box::pin(async { GateDecision::Skip });
        }
        self.spent.fetch_add(100, Ordering::SeqCst);
        Box::pin(async { GateDecision::Proceed(GatePermit::noop()) })
    }
    fn budget(&self) -> BudgetSnapshot {
        let spent = self.spent.fetch_add(1, Ordering::SeqCst);
        BudgetSnapshot {
            tokens_total: Some(self.total),
            tokens_spent: spent,
            money_total: None,
            money_spent: (0..spent / 7).map(|n| 0.0123 + n as f64 / 7e5).sum(),
        }
    }
}

/// A gateway on which turns can be stopped from outside.
#[derive(Clone)]
struct Port(FakeGateway, Arc<Mutex<BTreeSet<String>>>);
impl Port {
    fn stopped(&self, r: Receipt) -> Receipt {
        if !self.1.lock().unwrap().contains(&r.admission_id) {
            return r;
        }
        Receipt {
            status: talaria_workflow::journal::AdmissionState::Terminal,
            outcome: Some("interrupted".into()),
            result: Some(serde_json::json!({"final_response": "", "interrupted": true})),
            usage: Some(serde_json::json!({})),
            ..r
        }
    }
}
impl GatewayPort for Port {
    fn create_session(
        &self,
        r: CreateSession,
    ) -> BoxFuture<'static, Result<SessionBound, PortError>> {
        self.0.create_session(r)
    }
    fn attach(&self, p: String, s: String) -> BoxFuture<'static, Result<(), PortError>> {
        self.0.attach(p, s)
    }
    fn submit(&self, r: SubmitTurn) -> BoxFuture<'static, Result<Receipt, PortError>> {
        self.0.submit(r)
    }
    fn receipt(
        &self,
        p: String,
        s: String,
        a: String,
    ) -> BoxFuture<'static, Result<Receipt, PortError>> {
        let this = self.clone();
        Box::pin(async move { this.0.receipt(p, s, a).await.map(|r| this.stopped(r)) })
    }
    fn wait_settled(
        &self,
        p: String,
        s: String,
        a: String,
    ) -> BoxFuture<'static, Result<Receipt, PortError>> {
        self.0.wait_settled(p, s, a)
    }
    fn resolve_unknown(
        &self,
        p: String,
        s: String,
        a: String,
        g: i64,
    ) -> BoxFuture<'static, Result<Receipt, PortError>> {
        self.0.resolve_unknown(p, s, a, g)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Killed(usize),
    Stopped(usize),
    Whole,
}
struct Execution<'a> {
    program: &'a Program,
    end: End,
    port: Port,
    purse: Purse,
    restarts: bool,
    /// Answers for the turns that wait for one.
    operator: Option<u64>,
}
fn last_records(harness: &Harness) -> BTreeMap<String, Record> {
    let mut last = BTreeMap::new();
    for line in harness.records() {
        if let Some((key, _)) = line.record.identity() {
            last.insert(key.to_owned(), line.record.clone());
        }
    }
    last
}
async fn execute(
    harness: &mut Harness,
    run: Execution<'_>,
    random: &mut Random,
) -> Option<RunOutcome> {
    harness.children = run.program.resolver();
    let script = &run.program.root;
    let journal = open(harness, script).await;
    let journal = Arc::new(journal);
    if run.restarts {
        let keys: Vec<String> = last_records(harness)
            .into_iter()
            .filter(|(_, r)| {
                matches!(
                    r,
                    Record::CallFinished { .. } | Record::CallAttention { .. }
                )
            })
            .map(|(key, _)| key)
            .filter(|_| random.one_in(2))
            .collect();
        journal.request_restart_keys(&keys).await.unwrap();
    }
    let mut config = journal.engine_config(&harness.resolver).unwrap();
    config.max_agents = harness.most_agents;
    let reached = Arc::new(tokio::sync::Notify::new());
    let (signal, appended) = (reached.clone(), AtomicUsize::new(0));
    let end = run.end;
    journal.observe_appends(move |_| {
        let lines = appended.fetch_add(1, Ordering::SeqCst) + 1;
        let hit = matches!(end, End::Killed(most) | End::Stopped(most) if lines >= most);
        let signal = signal.clone();
        Box::pin(async move {
            if hit {
                signal.notify_one();
            }
            if hit && matches!(end, End::Killed(_)) {
                pending::<()>().await;
            }
        })
    });
    let backend = Arc::new(JournaledBackend::new(
        journal.clone(),
        run.port.clone(),
        TestPolicy,
        harness.resolver.clone(),
        run.purse.clone(),
        RetryPolicy::default(),
    ));
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut forward = journal.forward_events(rx);
    let stop = CancellationToken::new();
    let mut execution = Box::pin(engine::run(
        engine::parse_script(script).unwrap(),
        config,
        backend.clone(),
        Arc::new(harness.children.clone()),
        tx,
        stop.clone(),
    ));
    let dir = harness.dir.clone();
    let answers = run.operator;
    let operator = async move {
        let Some(answers) = answers else {
            return pending::<()>().await;
        };
        let mut answers = Random(answers);
        loop {
            for (_, call) in replay_parked(&dir).unwrap_or_default() {
                let answer = match answers.next(5) {
                    0 | 1 => Resolution::Fail,
                    2 | 3 => Resolution::Rerun,
                    _ => Resolution::Abort,
                };
                let _ = dir.request_resolution(&call.key, call.attempt, call.episode, answer);
            }
            tokio::time::sleep(elapsed(500)).await;
        }
    };
    let killed = matches!(end, End::Killed(_));
    let mut outcome = tokio::select! {
        biased;
        () = reached.notified() => {
            if killed { None } else { stop.cancel(); Some((&mut execution).await) }
        }
        outcome = &mut execution => Some(outcome),
        () = operator => unreachable!(),
        () = long() => panic!("HANG: neither {end:?} nor an end"),
    };
    drop(execution);
    drop(backend);
    if outcome.is_some() {
        tokio::select! {
            biased;
            () = reached.notified(), if killed => outcome = None,
            ended = &mut forward => {
                ended.unwrap().unwrap();
                return outcome;
            }
        }
    }
    journal.stop_resolution_poller();
    forward.abort();
    let _ = forward.await;
    drop(journal);
    outcome
}

/// How many swarms the last execution opened. Nothing is started or paid for before that are `most`.
fn swarms_opened(harness: &Harness, from: usize, most: usize) -> usize {
    let mut swarms = 0;
    for line in &harness.records()[from..] {
        match &line.record {
            Record::Engine {
                event: Some(EngineEvent::SwarmOpened { .. }),
                ..
            } => swarms += 1,
            // A restart that was asked for ends an attempt, but that starts nothing.
            Record::CallIntent { .. }
            | Record::SessionBound { .. }
            | Record::TurnIntent { .. }
            | Record::TurnAdmitted { .. } => {
                assert!(swarms >= most, "paid too early: {:?}", line.record);
            }
            _ => {}
        }
    }
    swarms
}
/// No turn of a swarm, and nothing that was handed out before one opened, is started again once it
/// has an answer.
fn paid_once(harness: &Harness) {
    let mut calls = BTreeMap::new();
    let (mut done, mut turns, mut kept, mut handed) = (
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeSet::new(),
    );
    for line in harness.records() {
        match line.record {
            Record::RunResumed { .. } => handed.clear(),
            Record::CallIntent {
                key,
                call_id,
                label,
                ..
            } => {
                assert!(
                    !(turns.contains(&call_id) && done.contains(&call_id)),
                    "turn {label} ran again"
                );
                assert!(!kept.contains(&call_id), "kept {label} ran again");
                calls.insert(key, call_id);
            }
            Record::CallFinished {
                key,
                outcome: CallOutcome::Completed { .. },
                ..
            } => {
                if let Some(call) = calls.get(&key) {
                    done.insert(call.clone());
                }
            }
            Record::Engine {
                event: Some(event), ..
            } => match event {
                EngineEvent::AgentStarted { request, .. } if request.swarm.is_some() => {
                    turns.insert(request.call_id);
                }
                EngineEvent::AgentFinished {
                    call_id,
                    completion_seq: Some(_),
                    outcome,
                    ..
                } if !matches!(
                    outcome,
                    engine::OutcomeKind::Stopped { .. } | engine::OutcomeKind::NotStarted { .. }
                ) =>
                {
                    handed.insert(call_id);
                }
                EngineEvent::SwarmOpened { .. } => kept.extend(handed.iter().cloned()),
                _ => {}
            },
            _ => {}
        }
    }
}

/// What may happen in a history.
#[derive(Clone, Copy, Debug)]
struct Triggers {
    edits: bool,
    /// Routes may come back to a model they had before.
    back: bool,
    /// The next execution reads how the turns ended that the budget stopped.
    stops: bool,
    /// Turns wait for the operator, who gives any answer.
    parks: bool,
    /// The run may start few agents.
    limits: bool,
}
impl Triggers {
    fn new(r: &mut Random) -> Self {
        let named = std::env::var("TALARIA_SWARM_TRIGGERS").ok();
        let mut on = |name: &str| {
            let picked = r.one_in(2);
            named.as_ref().map_or(picked, |named| named.contains(name))
        };
        Self {
            edits: on("edits"),
            back: on("back"),
            stops: on("stops"),
            parks: on("parks"),
            limits: on("limits"),
        }
    }
}

/// What the agents and the turns answer in this execution, how fast, and whether they fail.
fn rules(r: &mut Random, round: u64, good: bool, parks: bool) -> Vec<ScriptRule> {
    let mut all = Vec::new();
    for who in 0..8 {
        let label = format!("x{who}");
        let mut one = rule(&label, &format!("{label}@{round}"), r.next(3000), None);
        if !good {
            match r.next(8) {
                0 | 1 => one.outcome = FakeOutcome::Failed,
                2 if parks => one.outcome = FakeOutcome::Interrupted,
                3 if parks => one.settlement_lost = true,
                _ => {}
            }
        }
        all.push(one);
    }
    let mut pieces = vec![piece("a", "@a", &[]), piece("b", "@b", &[])];
    if r.one_in(2) {
        pieces.push(piece("c", "@a", &["a"]));
    }
    let mut turn = |label: &str, text: String| {
        let mut one = rule(label, &text, r.next(1500), None);
        if !good {
            match r.next(12) {
                0 => one.outcome = FakeOutcome::Failed,
                1 => one.final_text = "no JSON".into(),
                2 if parks => one.settlement_lost = true,
                _ => {}
            }
        }
        all.push(one);
    };
    turn("coordinator #1", plan(&pieces));
    turn("coordinator #2", plan(&[]));
    for n in 3..12 {
        turn(
            &format!("coordinator #{n}"),
            done(&format!("It is b, {round}.")),
        );
    }
    for label in ["@a a", "@b b", "@a c"] {
        turn(label, found(&format!("{label} in {round}")));
    }
    all
}

#[derive(Default, Debug)]
struct Tally {
    histories: usize,
    executions: usize,
    killed: usize,
    completed: usize,
    failed: BTreeMap<String, usize>,
    aborted: usize,
    swarms: BTreeMap<usize, usize>,
    edits: usize,
    refused: usize,
}

/// One history. `log` says what has happened so far.
async fn history(seed: u64, log: &Mutex<Vec<String>>, tally: &mut Tally) {
    let mut r = Random(seed * 104_729 + 17);
    let r = &mut r;
    let triggers = Triggers::new(r);
    let mut steps = program(r);
    let style = (r.one_in(3), r.one_in(2));
    let mut program = Program::new(&steps, style);
    let mut harness = swarm_run(&program.root, vec![]);
    if triggers.limits {
        harness.most_agents = 4 + u32::try_from(r.next(25)).unwrap();
    }
    let port = Port(harness.gateway.clone(), Arc::default());
    let spent = Arc::<AtomicU64>::default();
    let say = |line: String| log.lock().unwrap().push(line);
    say(format!(
        "seed {seed}, {triggers:?}, {} agents\n{}\n{}",
        harness.most_agents,
        program.root,
        program.children.join("\n-- child\n")
    ));
    // The most swarms that any execution has opened, and what the script knew when they opened.
    let mut most = 0;
    let mut known: Vec<serde_json::Value> = Vec::new();
    let mut model = 0;
    let rounds = 4 + r.next(8);
    tally.histories += 1;
    for round in 0..=rounds + 3 {
        // Nothing goes wrong in the last three.
        let good = round > rounds;
        let parks = triggers.parks;
        harness.gateway.set_rules(rules(r, round, good, parks));
        if r.one_in(3) {
            for tier in ["cheap", "mid", "strong"] {
                model += 1;
                let name = if triggers.back { r.next(2) } else { model };
                let model = format!("m{name}");
                harness.resolver.tiers.insert(tier.into(), model);
            }
        }
        harness.resolver.broken = ["cheap", "mid", "strong"]
            .iter()
            .filter(|_| !good && r.one_in(10))
            .map(|t| (*t).to_owned())
            .collect();
        let total = match r.next(4) {
            _ if good => 100_000_000,
            0 => spent.load(Ordering::SeqCst).saturating_sub(r.next(500)),
            1 => spent.load(Ordering::SeqCst) + r.next(1500),
            2 => 2000,
            _ => 1_000_000,
        };
        let most_lines = [12, 40, 90, 160][r.next(4) as usize];
        let lines = 1 + r.next(most_lines) as usize;
        let end = match r.next(6) {
            _ if good => End::Whole,
            0 => End::Stopped(lines),
            1 | 2 => End::Whole,
            _ => End::Killed(lines),
        };
        let edited = triggers.edits && !good && round > 0 && r.one_in(2);
        let other = edited.then(|| edit(r, &steps));
        let run = other.as_ref().map(|steps| Program::new(steps, style));
        let restarts = !good && r.one_in(4);
        let skips = r.one_in(2);
        let dry = !good && r.one_in(6);
        let operator = r.next(1 << 40);
        let from = harness.records().len();
        let sessions = harness.gateway.stats().sessions;
        let edit = run.as_ref().map(|p| {
            let body = p.root.split("shift(); }").last().unwrap();
            format!(", EDITED\n{body}\n{}", p.children.join("\n-- child\n"))
        });
        say(format!(
            "round {round}: {end:?}, total {total} of which spent {}, skips {skips}, dry {dry}, tiers {:?}, broken {:?}, restarts {restarts}, {most} swarms{}",
            spent.load(Ordering::SeqCst),
            harness.resolver.tiers,
            harness.resolver.broken,
            edit.unwrap_or_default()
        ));
        let execution = Execution {
            program: run.as_ref().unwrap_or(&program),
            end,
            port: port.clone(),
            purse: Purse {
                total,
                spent: spent.clone(),
                skips,
                dry,
            },
            restarts,
            operator: parks.then_some(operator),
        };
        let ended = execute(&mut harness, execution, r).await;
        let swarms = swarms_opened(&harness, from, most);
        let how = ended.as_ref().map_or("killed".into(), |e| format!("{e:?}"));
        let how: String = how.chars().take(600).collect();
        say(format!("  -> {swarms} swarms, {how}"));
        tally.executions += 1;
        let mut refused = false;
        match &ended {
            None => tally.killed += 1,
            Some(RunOutcome::Completed { .. }) => tally.completed += 1,
            Some(RunOutcome::Aborted { .. }) => tally.aborted += 1,
            Some(RunOutcome::Failed { error }) => {
                *tally.failed.entry(error.name.clone()).or_default() += 1;
                refused = error.name == "SwarmReplayError";
                let known = [
                    "SwarmReplayError",
                    "BudgetExhaustedError",
                    "AgentNotStartedError",
                    "WorkflowOptionError",
                    "AgentLimitError",
                ];
                assert!(known.contains(&error.name.as_str()), "{error:?}");
            }
        }
        if edited {
            tally.edits += 1;
            tally.refused += usize::from(refused);
        }
        assert!(edited || !refused, "refused, and nobody edited the script");
        assert!(
            !refused || harness.gateway.stats().sessions == sessions,
            "a refused resume started something"
        );
        if swarms > most {
            most = swarms;
            if let (Some(other), Some(run)) = (other, run) {
                steps = other;
                program = run;
                known.clear();
            }
        }
        if let (false, Some(RunOutcome::Completed { result })) = (edited, &ended) {
            let snaps = result["snaps"].as_array().cloned().unwrap_or_default();
            let same = snaps.iter().zip(&known).all(|(a, b)| a == b);
            assert!(same, "other answers than before: {known:?} and {snaps:?}");
            if snaps.len() > known.len() {
                known = snaps;
            }
        }
        if round == rounds + 3 && !triggers.limits {
            let fine = match &ended {
                Some(RunOutcome::Completed { .. }) => true,
                Some(RunOutcome::Aborted { .. }) => parks,
                // The script itself starts two swarms at once.
                Some(RunOutcome::Failed { error }) => error.message.contains("one swarm at a time"),
                None => false,
            };
            assert!(fine, "the run did not end");
        }
        if triggers.stops && total <= spent.load(Ordering::SeqCst) {
            stop_admitted(&harness, &port);
        }
    }
    *tally.swarms.entry(most).or_default() += 1;
    paid_once(&harness);
}
/// What the runner does when the budget is used up: it notes each running turn and stops it. The
/// next execution reads how it ended.
fn stop_admitted(harness: &Harness, port: &Port) {
    for (key, last) in last_records(harness) {
        if let Record::TurnAdmitted {
            attempt,
            turn,
            admission_id,
            ..
        } = last
        {
            let at = StopTurn {
                attempt,
                turn,
                admission_id: Some(admission_id.clone()),
            };
            let noted = harness
                .dir
                .note_stop(&key, StopSource::Budget, Some(&at), 1);
            noted.unwrap();
            port.1.lock().unwrap().insert(admission_id);
        }
    }
}

/// No resume without an edit is refused or sees other answers than before, none starts or pays for
/// anything before all recorded swarms are open again, and no answered turn runs twice.
#[test]
fn random_scripts_go_on_after_random_histories() {
    let mut tally = Tally::default();
    let mut failed = Vec::new();
    // Each of these once found a fault: an agent that the budget stopped (194, 249), one with an
    // answer on two routes (669), a full agent limit (292), and other answers without a word (312).
    for seed in seeds(&[194, 249, 292, 312, 669], 0..100) {
        let log = Mutex::new(Vec::new());
        let run = || paused(history(seed, &log, &mut tally));
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).is_err() {
            println!("{}\n", log.lock().unwrap().join("\n"));
            failed.push(seed);
        }
    }
    println!("{tally:?}");
    assert!(failed.is_empty(), "failed: {failed:?}");
}
