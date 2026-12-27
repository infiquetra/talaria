#![cfg(feature = "fake-gateway")]
//! A swarm's board and its resume, on the real journal and an offline gateway.
use crate::support::harness::*;
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    future::pending,
    iter::StepBy,
    ops::{Range, RangeFrom},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use talaria_workflow::{
    engine::{self, AgentRequest, BudgetSnapshot, CallId, EngineEvent, OutcomeKind, RunOutcome},
    journal::{
        AdmissionGate, GateDecision, GatePermit, GateReason, GatewayPort, JournalError,
        JournaledBackend, Record, RecordLine, ResolvedLaunch, RetryPolicy, RunDir, RunJournal,
        fake_gateway::{FakeGateway, FakeOutcome, ScriptRule},
    },
    swarm::board::{self, Post},
};
use tokio_util::sync::CancellationToken;

/// Lets every turn through and reports a token budget, which a swarm needs.
#[derive(Clone)]
pub(super) struct Purse;
impl AdmissionGate for Purse {
    fn acquire(
        &self,
        _: &AgentRequest,
        _: &ResolvedLaunch,
        _: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        Box::pin(async { GateDecision::Proceed(GatePermit::noop()) })
    }
    fn budget(&self) -> BudgetSnapshot {
        BudgetSnapshot {
            tokens_total: Some(1_000_000),
            ..BudgetSnapshot::default()
        }
    }
}

/// A budget that is used up when the agent with this label asks to start.
#[derive(Clone)]
pub(super) struct SmallPurse(pub &'static str, pub Arc<AtomicBool>);
impl AdmissionGate for SmallPurse {
    fn acquire(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        reason: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        if request.label == self.0 {
            self.1.store(true, Ordering::SeqCst);
        }
        Purse.acquire(request, launch, reason)
    }
    fn budget(&self) -> BudgetSnapshot {
        let mut budget = Purse.budget();
        if self.1.load(Ordering::SeqCst) {
            budget.tokens_spent = 1_000_000;
        }
        budget
    }
}

pub(super) const SWARM: &str = "await swarm({
  charter: {goal: 'Find out why the footer is drawn twice.', criteria: ['The cause is named.']},
  roles: {coordinator: {tools: ['file'], ladder: [['strong']]}, worker: {tools: ['file'], ladder: [['cheap']]}},
  budget: {at_once: 3},
})";

pub(super) fn piece(id: &str, worker: &str, needs: &[&str]) -> Value {
    json!({"piece": id, "worker": worker, "title": format!("Look into {id}"), "why": "It may be the cause.",
        "from": "goal", "needs": needs, "brief": format!("Read the code of {id}."), "done_when": "You can name the cause."})
}
pub(super) fn plan(pieces: &[Value]) -> String {
    json!({"plan": "Look first.", "questions": [{"id": "q1", "text": "Who draws it?", "open": true}], "pieces": pieces, "done": false, "answer": ""}).to_string()
}
pub(super) fn done(answer: &str) -> String {
    json!({"plan": "Named.", "questions": [{"id": "q1", "text": "", "open": false}], "pieces": [], "done": true, "answer": answer}).to_string()
}
pub(super) fn found(summary: &str) -> String {
    json!({"summary": summary, "not_done": ["the resize path"]}).to_string()
}
fn failing(label: &str) -> ScriptRule {
    let mut rule = rule(label, "", 0, Some(label));
    rule.outcome = FakeOutcome::Failed;
    rule
}

/// The order in which the scripted turns end. Virtual time cannot fix it, because it runs ahead
/// while the journal writes, so each turn is held until the end of the one before is recorded.
/// `@terminal terminal` starts after `@layout resize` and ends before it.
const ORDER: [&str; 10] = [
    "coordinator #1",
    "@layout layout",
    "@frames frames",
    "coordinator #2",
    "coordinator #3",
    "beside",
    "@terminal terminal",
    "coordinator #4",
    "@layout resize",
    "coordinator #5",
];

/// Three workers, one of which fails, and one piece that waits for another.
fn answers() -> Vec<ScriptRule> {
    let mut rules = vec![
        rule(
            "coordinator #1",
            &plan(&[
                piece("layout", "@layout", &[]),
                piece("frames", "@frames", &[]),
                piece("resize", "@layout", &["layout"]),
            ]),
            0,
            None,
        ),
        rule(
            "@layout layout",
            &found("The layout pass draws it once."),
            0,
            None,
        ),
        failing("@frames frames"),
        rule(
            "coordinator #2",
            &plan(&[piece("terminal", "@terminal", &["frames"])]),
            0,
            None,
        ),
        rule("coordinator #3", &plan(&[]), 0, None),
        rule("beside", "ok", 0, None),
        rule(
            "@layout resize",
            &found("The resize path draws it again."),
            0,
            None,
        ),
        rule("coordinator #4", &plan(&[]), 0, None),
        rule(
            "@terminal terminal",
            &found("The terminal is not the cause."),
            0,
            None,
        ),
        rule("coordinator #5", &done("The resize path."), 0, None),
    ];
    for rule in &mut rules {
        rule.hold.clone_from(&rule.label);
    }
    rules
}

/// Run something while the turns end in their order.
async fn in_order<T>(harness: &Harness, script: &str, run: impl Future<Output = T>) -> T {
    let order: Vec<&str> = ORDER
        .into_iter()
        .filter(|label| *label != "beside" || script.contains("beside"))
        .collect();
    released_in(&order, harness, run).await
}
/// Run something while the held turns end in this order.
pub(super) async fn released_in<T>(
    order: &[&str],
    harness: &Harness,
    run: impl Future<Output = T>,
) -> T {
    releasing(order, &harness.gateway, &harness.log, run).await
}
pub(super) async fn releasing<T>(
    order: &[&str],
    gateway: &FakeGateway,
    log: &Log,
    run: impl Future<Output = T>,
) -> T {
    let release = async {
        let mut ends = Ends::of(log);
        for label in order {
            gateway.release(label);
            ends.until(label).await;
        }
    };
    beside(release, run).await
}
/// Run something while something else goes on beside it.
pub(super) async fn beside<T>(other: impl Future<Output = ()>, run: impl Future<Output = T>) -> T {
    let other = async {
        other.await;
        std::future::pending::<()>().await;
    };
    tokio::select! {
        biased;
        out = run => out,
        () = other => unreachable!(),
    }
}
/// A minute on the real clock, to give up on something that hangs. The paused clock cannot tell,
/// because it runs ahead while the journal writes.
pub(super) async fn a_minute() {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(60) {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}
/// Wait until this holds for what the journal has.
pub(super) async fn until_recorded(dir: &RunDir, holds: impl Fn() -> bool) {
    let mut read = 0;
    loop {
        // The board is written after the journal, so a look at the journal alone can miss it.
        let files = [records_path(dir), dir.path().join("board.jsonl")];
        let lengths = files.map(|file| std::fs::metadata(file).map_or(0, |m| m.len()));
        let length = lengths.iter().sum::<u64>();
        if std::mem::replace(&mut read, length) != length && holds() {
            return;
        }
        tokio::time::sleep(A_LOOK).await;
    }
}
async fn run_whole(harness: &Harness, script: &str) -> RunData {
    in_order(harness, script, harness.run_with(script, Purse)).await
}

/// The gateway looks this often whether a held turn may end, so to look at the journal more often
/// shows nothing new. Every look costs, because the paused clock never waits for it.
const A_LOOK: Duration = Duration::from_millis(100);

/// The labels of every call whose end some execution handed out, and `swarm` where one opened.
/// What the budget stopped has not ended.
pub(super) fn ended(harness: &Harness) -> Vec<String> {
    Ends::of(&harness.log).read().to_vec()
}
/// Those labels of a journal that still grows.
pub(super) struct Ends {
    log: Log,
    length: u64,
    lines: usize,
    labels: BTreeMap<CallId, String>,
    ended: Vec<String>,
}
impl Ends {
    pub fn of(log: &Log) -> Self {
        Self {
            log: log.clone(),
            length: 0,
            lines: 0,
            labels: BTreeMap::new(),
            ended: Vec::new(),
        }
    }
    pub fn read(&mut self) -> &[String] {
        let length = std::fs::metadata(&self.log.path).map_or(0, |m| m.len());
        if std::mem::replace(&mut self.length, length) == length {
            return &self.ended;
        }
        self.log.read(|records| {
            for line in &records[self.lines..] {
                let Record::Engine {
                    event: Some(event), ..
                } = &line.record
                else {
                    continue;
                };
                match event {
                    EngineEvent::AgentStarted { request, .. } => {
                        let label = request.label.clone();
                        self.labels.insert(request.call_id.clone(), label);
                    }
                    EngineEvent::AgentFinished {
                        call_id,
                        completion_seq: Some(_),
                        outcome,
                        ..
                    } if !matches!(outcome, OutcomeKind::Stopped { .. }) => {
                        self.ended.push(self.labels[call_id].clone());
                    }
                    EngineEvent::SwarmOpened { .. } => self.ended.push("swarm".into()),
                    _ => {}
                }
            }
            self.lines = records.len();
        });
        &self.ended
    }
    /// Wait until a call with this label has ended, in any execution.
    pub async fn until(&mut self, label: &str) {
        while !self.read().iter().any(|e| e == label) {
            tokio::time::sleep(A_LOOK).await;
        }
    }
}

pub(super) fn swarm_run(script: &str, rules: Vec<ScriptRule>) -> Harness {
    let mut harness = Harness::new(script);
    harness.gateway = FakeGateway::new().with_script(rules);
    harness
}

fn board_path(harness: &Harness) -> PathBuf {
    harness.path().join("board.jsonl")
}
pub(super) fn board(harness: &Harness) -> Vec<u8> {
    std::fs::read(board_path(harness)).unwrap_or_default()
}

/// The turns whose end reached the coordinator or the rules, over the longest execution: the
/// label and how the turn ended.
pub(super) fn deliveries(harness: &Harness) -> Vec<(String, String)> {
    let mut labels: BTreeMap<CallId, String> = BTreeMap::new();
    let (mut longest, mut current) = (Vec::new(), Vec::new());
    for line in harness.records() {
        match line.record {
            Record::RunResumed { .. } => {
                assert!(
                    longest.iter().zip(&current).all(|(a, b)| a == b),
                    "an execution saw another order: {longest:?} and {current:?}"
                );
                if current.len() > longest.len() {
                    longest = std::mem::take(&mut current);
                }
                current.clear();
            }
            Record::Engine {
                event: Some(event), ..
            } => match event {
                EngineEvent::AgentStarted { request, .. } if request.swarm.is_some() => {
                    labels.insert(request.call_id, request.label);
                }
                EngineEvent::AgentFinished {
                    call_id,
                    completion_seq: Some(_),
                    outcome,
                    ..
                } if !matches!(
                    outcome,
                    OutcomeKind::Stopped { .. } | OutcomeKind::NotStarted { .. }
                ) =>
                {
                    if let Some(label) = labels.get(&call_id) {
                        let how = match outcome {
                            OutcomeKind::Completed => "completed".into(),
                            OutcomeKind::Failed { reason } => format!("failed: {reason}"),
                            other => format!("{other:?}"),
                        };
                        current.push((label.clone(), how));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    assert!(
        longest.iter().zip(&current).all(|(a, b)| a == b),
        "{longest:?} and {current:?}"
    );
    if current.len() > longest.len() {
        current
    } else {
        longest
    }
}

/// Run until `lines` journal lines were appended in this execution, then drop everything where it
/// stands. Returns the outcome when the run ended first.
async fn killed_after(harness: &Harness, script: &str, lines: usize) -> Option<RunOutcome> {
    in_order(harness, script, drive(harness, script, lines)).await
}
pub(super) async fn drive(harness: &Harness, script: &str, lines: usize) -> Option<RunOutcome> {
    drive_with(harness, script, lines, harness.gateway.clone(), Purse).await
}
pub(super) async fn drive_with(
    harness: &Harness,
    script: &str,
    lines: usize,
    port: impl GatewayPort,
    gate: impl AdmissionGate,
) -> Option<RunOutcome> {
    drive_until(harness, script, Until::Killed(lines), port, gate).await
}
/// Open the journal for an execution. A write that was under way when the one before was dropped
/// keeps the lock for a moment.
pub(super) async fn open(harness: &Harness, script: &str) -> RunJournal {
    let started = Instant::now();
    loop {
        match RunJournal::open(harness.dir.clone(), script).await {
            Err(JournalError::Locked { .. }) if started.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            opened => return opened.unwrap().0,
        }
    }
}
/// How far an execution gets, and what happens to it then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Until {
    /// It is killed after so many journal lines.
    Killed(usize),
    /// It is killed once calls with this label have ended so many times.
    Ended(&'static str, usize),
    /// The person stops the run after so many journal lines.
    Stopped(usize),
}
pub(super) async fn drive_until(
    harness: &Harness,
    script: &str,
    until: Until,
    port: impl GatewayPort,
    gate: impl AdmissionGate,
) -> Option<RunOutcome> {
    let killed = !matches!(until, Until::Stopped(_));
    let ends = Mutex::new(Ends::of(&harness.log));
    let journal = Arc::new(open(harness, script).await);
    let mut config = journal.engine_config(&harness.resolver).unwrap();
    config.max_agents = harness.most_agents;
    let reached = Arc::new(tokio::sync::Notify::new());
    let (signal, appended) = (reached.clone(), AtomicUsize::new(0));
    // The observer runs after the line is on disk and before anything acts on it.
    journal.observe_appends(move |_| {
        let lines = appended.fetch_add(1, Ordering::SeqCst) + 1;
        let hit = match until {
            Until::Killed(most) | Until::Stopped(most) => lines >= most,
            Until::Ended(label, times) => {
                let mut ends = ends.lock().unwrap();
                ends.read().iter().filter(|e| *e == label).count() >= times
            }
        };
        let signal = signal.clone();
        Box::pin(async move {
            if hit {
                signal.notify_one();
            }
            if hit && killed {
                pending::<()>().await;
            }
        })
    });
    let backend = Arc::new(JournaledBackend::new(
        journal.clone(),
        port,
        TestPolicy,
        harness.resolver.clone(),
        gate,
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
    let mut outcome = tokio::select! {
        biased;
        () = reached.notified() => {
            if killed {
                None
            } else {
                stop.cancel();
                Some((&mut execution).await)
            }
        }
        outcome = &mut execution => Some(outcome),
        () = a_minute() => panic!("neither {until:?} nor an end"),
    };
    drop(execution);
    drop(backend);
    // The engine is ahead of the journal: its last events may still be on their way to the disk.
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

#[tokio::test(start_paused = true)]
async fn a_failed_worker_is_replayed_as_failed() {
    let script = source(&format!("return {SWARM};"));
    let harness = swarm_run(&script, answers());
    let failed = |events: &[EngineEvent]| {
        events.iter().any(|e| {
            matches!(
                e,
                EngineEvent::AgentFinished {
                    outcome: OutcomeKind::Failed { .. },
                    ..
                }
            )
        })
    };
    let events = in_order(
        &harness,
        &script,
        harness.crash_with(&script, Purse, failed),
    )
    .await;
    assert!(!events.is_empty());
    let sessions = harness.gateway.stats().sessions;
    // Asked again, this worker would now answer: the failure must stand all the same.
    let mut rules = answers();
    rules[2] = rule("@frames frames", &found("too late"), 1, None);
    harness.gateway.set_rules(rules);
    let resumed = run_whole(&harness, &script).await;
    let result = result(resumed.outcome);
    assert_eq!(result["status"], "done", "{result}");
    assert_eq!(result["pieces"][1]["outcome"], "failed", "{result}");
    let failed: Vec<_> = resumed
        .events
        .iter()
        .filter(|e| matches!(e, EngineEvent::AgentStarted { request, replayed: true } if request.label == "@frames frames"))
        .collect();
    assert_eq!(failed.len(), 1);
    assert!(
        harness.gateway.stats().sessions > sessions,
        "nothing ran after the resume"
    );
    let started = harness.records().iter().filter(|line| matches!(&line.record, Record::CallIntent { label, .. } if label == "@frames frames")).count();
    assert_eq!(started, 1, "the failed worker ran again");
}

/// How often each call was started, by its label.
pub(super) fn asked(harness: &Harness) -> BTreeMap<String, u32> {
    let mut asked = BTreeMap::new();
    for line in harness.records() {
        if let Record::CallIntent { label, .. } = line.record {
            *asked.entry(label).or_default() += 1;
        }
    }
    asked
}

/// The budget ends a turn that is under way. The swarm is not told, so a resume with a larger
/// budget starts that turn again, and only that one.
#[tokio::test(start_paused = true)]
async fn a_swarm_that_the_budget_stopped_goes_on_with_a_larger_one() {
    let script = source(&format!("return {SWARM};"));
    // One turn after the other, so nothing here depends on an order.
    let rules = vec![
        rule(
            "coordinator #1",
            &plan(&[piece("layout", "@layout", &[])]),
            0,
            None,
        ),
        rule("@layout layout", &found("Once."), 0, None),
        rule(
            "coordinator #2",
            &plan(&[piece("terminal", "@terminal", &[])]),
            0,
            None,
        ),
        rule("@terminal terminal", &found("Twice."), 0, None),
        rule("coordinator #3", &done("The terminal."), 0, None),
    ];
    let whole = swarm_run(&script, rules.clone());
    let expected = result(whole.run_with(&script, Purse).await.outcome);
    assert_eq!(expected["status"], "done", "{expected}");

    let harness = swarm_run(&script, rules);
    let purse = SmallPurse("@terminal terminal", Arc::default());
    let stopped = harness.run_with(&script, purse).await;
    let RunOutcome::Failed { error } = stopped.outcome else {
        panic!("{:?}", stopped.outcome)
    };
    assert_eq!(error.name, "BudgetExhaustedError", "{error:?}");
    let stop = |e: &&EngineEvent| {
        matches!(
            e,
            EngineEvent::AgentFinished {
                outcome: OutcomeKind::Stopped { .. },
                ..
            }
        )
    };
    assert_eq!(stopped.events.iter().filter(stop).count(), 1);

    let resumed = harness.run_with(&script, Purse).await;
    assert_eq!(result(resumed.outcome), expected);
    assert_eq!(deliveries(&harness), deliveries(&whole));
    assert_eq!(board(&harness), board(&whole));
    for (label, times) in asked(&harness) {
        let stopped = label == "@terminal terminal";
        assert_eq!(times, 1 + u32::from(stopped), "{label}");
    }
}

/// Every kill costs two executions or more, so the tests share the journal lines after which a run
/// is killed. `TALARIA_SWARM_EVERY_LINE=1` makes each of them take every line, and takes minutes.
pub(super) fn every_line() -> bool {
    std::env::var_os("TALARIA_SWARM_EVERY_LINE").is_some()
}
/// The seeds of random histories. `TALARIA_SWARM_SEEDS=0..400` runs others than the few that every
/// test run has, and `TALARIA_SWARM_EVERY_LINE=1` runs `more` of them too.
pub(super) fn seeds(few: &[u64], more: Range<u64>) -> Vec<u64> {
    let Ok(range) = std::env::var("TALARIA_SWARM_SEEDS") else {
        let more = more.filter(|_| every_line());
        return few.iter().copied().chain(more).collect();
    };
    let (from, to) = range.split_once("..").unwrap();
    (from.parse().unwrap()..to.parse().unwrap()).collect()
}
/// One line in `step`, from `lowest` on. Another `shift` gives other lines.
pub(super) fn some_lines(lowest: usize, step: usize, shift: usize) -> StepBy<RangeFrom<usize>> {
    let (step, shift) = if every_line() {
        (1, 0)
    } else {
        (step, shift % step)
    };
    (lowest + shift..).step_by(step)
}
/// The kills right before and right after a line of the agent beside the swarm, by the number of
/// lines that are written then.
fn around_beside(records: &[RecordLine]) -> BTreeSet<usize> {
    let ids = records.iter().find_map(|line| match &line.record {
        Record::CallIntent {
            key,
            call_id,
            label,
            ..
        } if label == "beside" => Some([key.clone(), call_id.digest.clone()]),
        _ => None,
    });
    let its = |line: &RecordLine| {
        let text = serde_json::to_string(line).unwrap();
        ids.iter().flatten().any(|id| text.contains(id))
    };
    let its = (0..records.len()).filter(|at| its(&records[*at]));
    its.flat_map(|at| [at, at + 1]).collect()
}

/// Kill a run after its journal lines, one after the other, resume it once, and compare it with a
/// run nobody touched: the same deliveries in the same order, the same board and not one session
/// more. It takes the lines around those of an agent beside the swarm and `share` of the others:
/// one in so many, and which.
fn killed_after_its_lines(body: &str, beside_fails: bool, share: (usize, usize)) {
    let script = source(body);
    let mut rules = answers();
    if beside_fails {
        rules[5] = failing("beside");
    }
    let (expected, expected_board, order, stats, records) = paused(async {
        let whole = swarm_run(&script, rules.clone());
        let outcome = result(run_whole(&whole, &script).await.outcome);
        (
            outcome,
            board(&whole),
            deliveries(&whole),
            whole.gateway.stats(),
            whole.records(),
        )
    });
    assert!(records.len() > 60 && order.len() == 9 && expected_board.ends_with(b"\n"));
    let around = around_beside(&records);
    assert_eq!(around.len() > 10, body.contains("beside"), "{around:?}");
    let takes = |cut: &usize| every_line() || around.contains(cut) || cut % share.0 == share.1;
    for cut in (1..records.len()).filter(takes) {
        paused(async {
            let harness = swarm_run(&script, rules.clone());
            let ended = killed_after(&harness, &script, cut).await;
            let kept = board(&harness);
            assert!(
                expected_board.starts_with(&kept),
                "line {cut}: the board ran ahead"
            );
            let outcome = match ended {
                Some(outcome) => outcome,
                None => run_whole(&harness, &script).await.outcome,
            };
            assert_eq!(result(outcome), expected, "killed after line {cut}");
            assert_eq!(deliveries(&harness), order, "killed after line {cut}");
            assert_eq!(
                String::from_utf8(board(&harness)).unwrap(),
                String::from_utf8(expected_board.clone()).unwrap(),
                "killed after line {cut}"
            );
            let mut asked = asked(&harness);
            asked.remove("beside");
            assert_eq!(asked.len(), 9, "killed after line {cut}");
            assert!(
                asked.values().all(|n| *n == 1),
                "killed after line {cut}: {asked:?}"
            );
            // Only the ordinary agent that failed may cost another session.
            let after = harness.gateway.stats();
            let again = u32::from(beside_fails && after.sessions > stats.sessions);
            assert_eq!(
                after.sessions,
                stats.sessions + again,
                "killed after line {cut}"
            );
            assert_eq!(
                after.admissions,
                stats.admissions + again,
                "killed after line {cut}"
            );
        });
    }
}

#[test]
fn a_kill_between_any_two_journal_lines_pays_for_nothing_twice() {
    killed_after_its_lines(&format!("return {SWARM};"), false, (2, 0));
}
/// The other half of the lines.
#[test]
fn a_kill_between_any_other_two_journal_lines_pays_for_nothing_twice() {
    killed_after_its_lines(&format!("return {SWARM};"), false, (2, 1));
}

fn with_a_clock() -> String {
    format!(
        "const beside = agent('look at the clock', {{label:'beside'}}); const found = {SWARM}; return [found, await beside];"
    )
}

#[test]
fn a_kill_between_any_two_lines_is_harmless_beside_an_ordinary_agent() {
    killed_after_its_lines(&with_a_clock(), false, (4, 0));
}

/// An ordinary agent that failed runs again on a resume. That must not move the swarm.
#[test]
fn a_kill_between_any_two_lines_is_harmless_beside_an_agent_that_fails() {
    killed_after_its_lines(&with_a_clock(), true, (4, 2));
}

/// An edited agent that is asked right after the swarm opened makes the script's replay leave its
/// recorded order. The swarm still gets its own turns in the recorded order.
#[tokio::test(start_paused = true)]
async fn an_edited_agent_beside_the_swarm_does_not_move_it() {
    let swarm = SWARM.strip_prefix("await ").unwrap();
    let script = source(&format!(
        "const found = {swarm}; const beside = agent('look at the clock', {{label:'beside'}}); return [await found, await beside];"
    ));
    let harness = swarm_run(&script, answers());
    let expected = result(run_whole(&harness, &script).await.outcome);
    let (order, lines) = (deliveries(&harness), board(&harness));

    let edited = script.replace("look at the clock", "look at the calendar");
    let resumed = tokio::select! {
        resumed = harness.run_with(&edited, Purse) => resumed,
        () = a_minute() => panic!("the swarm never got its next turn"),
    };
    assert!(
        resumed
            .events
            .iter()
            .any(|e| matches!(e, EngineEvent::ReplayDiverged { .. }))
    );
    assert_eq!(result(resumed.outcome), expected);
    assert_eq!(deliveries(&harness), order);
    assert_eq!(board(&harness), lines);
    for (label, times) in asked(&harness) {
        assert_eq!(times, 1 + u32::from(label == "beside"), "{label}");
    }
}

/// A run that is killed over and over still ends the same way.
#[test]
fn a_run_that_is_killed_again_and_again_ends_the_same() {
    let script = source(&format!("return {SWARM};"));
    paused(async {
        let whole = swarm_run(&script, answers());
        let expected = result(run_whole(&whole, &script).await.outcome);
        let order = deliveries(&whole);
        let harness = swarm_run(&script, answers());
        let mut kills = 0;
        let outcome = loop {
            // A resume writes the lines of the replayed turns again, so each try goes further.
            match killed_after(&harness, &script, 3 + 4 * kills).await {
                Some(outcome) => break outcome,
                None => kills += 1,
            }
        };
        assert!(kills > 5, "killed only {kills} times");
        assert_eq!(result(outcome), expected);
        assert_eq!(deliveries(&harness), order);
        assert_eq!(board(&harness), board(&whole));
        assert_eq!(
            harness.gateway.stats().sessions,
            whole.gateway.stats().sessions
        );
    });
}

pub(super) fn paused<T>(future: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap();
    runtime.block_on(future)
}

#[test]
fn a_deleted_or_torn_board_is_rebuilt_byte_for_byte() {
    let script = source(&format!("return {SWARM};"));
    let whole = paused(async {
        let whole = swarm_run(&script, answers());
        run_whole(&whole, &script).await;
        board(&whole)
    });
    type Damage = fn(&PathBuf, &[u8]);
    let damages: [(&str, Damage); 5] = [
        ("deleted", |path, _| std::fs::remove_file(path).unwrap()),
        ("emptied", |path, _| std::fs::write(path, b"").unwrap()),
        ("last line torn", |path, bytes| {
            std::fs::write(path, &bytes[..bytes.len() - 9]).unwrap()
        }),
        ("half a line of rubbish", |path, bytes| {
            std::fs::write(path, [bytes, b"{\"v\":1,\"n\""].concat()).unwrap();
        }),
        ("two lines missing", |path, bytes| {
            let keep: Vec<&[u8]> = bytes.split_inclusive(|b| *b == b'\n').collect();
            std::fs::write(path, keep[..keep.len() - 2].concat()).unwrap();
        }),
    ];
    for (name, damage) in damages {
        paused(async {
            let harness = swarm_run(&script, answers());
            assert!(killed_after(&harness, &script, 60).await.is_none());
            let before = board(&harness);
            assert!(before.iter().filter(|b| **b == b'\n').count() > 4);
            damage(&board_path(&harness), &before);
            run_whole(&harness, &script).await;
            assert_eq!(
                String::from_utf8(board(&harness)).unwrap(),
                String::from_utf8(whole.clone()).unwrap(),
                "{name}"
            );
        });
    }
}

#[test]
fn a_board_line_that_differs_stops_the_resume_before_anything_is_written_or_paid() {
    let script = source(&format!("return {SWARM};"));
    for extra in [false, true] {
        paused(async {
            let harness = swarm_run(&script, answers());
            assert!(killed_after(&harness, &script, 60).await.is_none());
            let mut text = String::from_utf8(board(&harness)).unwrap();
            let line = if extra {
                text.push_str("{\"v\":1}\n");
                text.lines().count()
            } else {
                text = text.replacen("Look first.", "Look later.", 1);
                2
            };
            std::fs::write(board_path(&harness), &text).unwrap();
            let (journal, stats) = (
                std::fs::read(records_path(&harness.dir)).unwrap(),
                harness.gateway.stats(),
            );
            let error = RunJournal::open(harness.dir.clone(), &script)
                .await
                .err()
                .unwrap()
                .to_string();
            assert!(
                error.contains(&format!("board.jsonl line {line}")),
                "{error}"
            );
            assert_eq!(std::fs::read(records_path(&harness.dir)).unwrap(), journal);
            assert_eq!(std::fs::read_to_string(board_path(&harness)).unwrap(), text);
            assert_eq!(harness.gateway.stats().sessions, stats.sessions);
        });
    }
}

#[test]
fn a_turn_or_charter_that_no_longer_matches_stops_the_resume() {
    let script = source(&format!("return {SWARM};"));
    for (name, changed) in [
        (
            "charter",
            script.replace("drawn twice", "drawn three times"),
        ),
        ("roles", script.replace("['cheap']", "['cheaper']")),
        ("rules", script.clone()),
    ] {
        paused(async {
            let harness = swarm_run(&script, answers());
            assert!(killed_after(&harness, &script, 60).await.is_none());
            if name == "rules" {
                // What a Talaria that starts this turn at another point would have recorded.
                let path = records_path(&harness.dir);
                let old = harness
                    .records()
                    .iter()
                    .find_map(|line| match &line.record {
                        Record::Engine {
                            event: Some(EngineEvent::AgentStarted { request, .. }),
                            ..
                        } if request.label == "@layout layout" => {
                            Some(request.call_id.digest.clone())
                        }
                        _ => None,
                    })
                    .unwrap();
                let text = std::fs::read_to_string(&path)
                    .unwrap()
                    .replace(&old, &"e".repeat(64));
                std::fs::write(&path, text).unwrap();
                std::fs::remove_file(board_path(&harness)).unwrap();
            }
            let sessions = harness.gateway.stats().sessions;
            if name == "rules" {
                // Every start follows from the journal, so this is found while it is opened.
                let before = std::fs::read(records_path(&harness.dir)).unwrap();
                let error = RunJournal::open(harness.dir.clone(), &changed)
                    .await
                    .err()
                    .unwrap()
                    .to_string();
                assert!(error.contains("no longer matches"), "{error}");
                assert_eq!(std::fs::read(records_path(&harness.dir)).unwrap(), before);
                assert_eq!(harness.gateway.stats().sessions, sessions);
                return;
            }
            let run = run_whole(&harness, &changed).await;
            let RunOutcome::Failed { error } = run.outcome else {
                panic!("{name}: {:?}", run.outcome);
            };
            assert_eq!(error.name, "SwarmReplayError", "{name}: {error:?}");
            assert!(
                error.message.contains("no longer matches"),
                "{name}: {error:?}"
            );
            assert_eq!(
                harness.gateway.stats().sessions,
                sessions,
                "{name}: something was paid for"
            );
        });
    }
}

/// A resume does not hold the recorded words of a brief against those of today. That they are no
/// part of what identifies a turn is shown with the rules.
#[test]
fn a_run_with_other_words_in_its_briefs_is_resumed() {
    let script = source(&format!("return {SWARM};"));
    let (whole, sessions, whole_board) = paused(async {
        let harness = swarm_run(&script, answers());
        let whole = result(run_whole(&harness, &script).await.outcome);
        (whole, harness.gateway.stats().sessions, board(&harness))
    });
    for cut in [12, 33, 60] {
        paused(async {
            let harness = swarm_run(&script, answers());
            assert!(killed_after(&harness, &script, cut).await.is_none());
            let path = records_path(&harness.dir);
            let text = std::fs::read_to_string(&path).unwrap();
            let other = text
                .replace("You coordinate a swarm of agents.", "You lead some agents.")
                .replace("a worker in a swarm of agents", "one of some agents");
            assert_ne!(text, other);
            std::fs::write(&path, other).unwrap();
            let run = run_whole(&harness, &script).await;
            assert_eq!(result(run.outcome), whole, "killed after line {cut}");
            assert_eq!(harness.gateway.stats().sessions, sessions);
            assert_eq!(board(&harness), whole_board);
        });
    }
}

/// A tier that now names another model must not send a finished or running turn again.
#[test]
fn an_edited_route_does_not_pay_for_a_started_turn_again() {
    let script = source(&format!("return {SWARM};"));
    let whole = paused(async {
        let whole = swarm_run(&script, answers());
        run_whole(&whole, &script).await;
        (whole.gateway.stats().sessions, board(&whole))
    });
    for cut in [12, 20, 33, 47, 60] {
        paused(async {
            let mut harness = swarm_run(&script, answers());
            assert!(killed_after(&harness, &script, cut).await.is_none());
            harness.resolver.tiers = BTreeMap::from([
                ("cheap".into(), "another".into()),
                ("strong".into(), "other".into()),
            ]);
            run_whole(&harness, &script).await;
            assert_eq!(
                (harness.gateway.stats().sessions, board(&harness)),
                whole,
                "killed after {cut} lines"
            );
        });
    }
}

#[tokio::test(start_paused = true)]
async fn the_board_reader_continues_from_a_byte_offset() {
    let script = source(&format!("return {SWARM};"));
    let harness = swarm_run(&script, answers());
    run_whole(&harness, &script).await;
    let path = board_path(&harness);
    let bytes = board(&harness);
    let (all, end) = board::read_from(&path, 0).unwrap();
    assert_eq!(end, bytes.len() as u64);
    assert_eq!(all.len(), bytes.iter().filter(|b| **b == b'\n').count());
    assert!(
        all.iter()
            .enumerate()
            .all(|(i, line)| line.n == i as u64 + 1 && line.v == 1)
    );
    assert!(matches!(all[0].post, Post::Opened { .. }) && all[0].after.is_none());
    assert!(matches!(all.last().unwrap().post, Post::Closed { .. }));

    // A file that grows byte by byte: nothing is lost, nothing is read twice, and half a line
    // is left for the next read.
    let growing = harness.temp.path().join("growing.jsonl");
    assert_eq!(
        board::read_from(&growing, 0).unwrap(),
        (vec![], 0),
        "no board yet"
    );
    let (mut seen, mut offset) = (Vec::new(), 0);
    for end in (0..bytes.len()).step_by(97).chain([bytes.len()]) {
        std::fs::write(&growing, &bytes[..end]).unwrap();
        let (lines, next) = board::read_from(&growing, offset).unwrap();
        assert!(next >= offset && next <= end as u64);
        seen.extend(lines);
        offset = next;
    }
    assert_eq!((seen, offset), (all, bytes.len() as u64));
    // While a resume writes a deleted board again the file is shorter than what was read.
    std::fs::write(&growing, &bytes[..50]).unwrap();
    assert_eq!(
        board::read_from(&growing, offset).unwrap(),
        (vec![], offset)
    );
    // A complete line that is no board line is an error, not a gap.
    std::fs::write(&growing, b"{\"v\":1}\n").unwrap();
    assert!(board::read_from(&growing, 0).is_err());
}

#[test]
fn a_line_of_a_later_version_does_not_stop_the_reader() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(board::FILE);
    let known = json!({"v": 1, "n": 1, "swarm": 1, "after": "a", "by": "runner", "type": "started",
        "piece": "p1", "worker": "@one", "try": 1, "call": "c"});
    let later = json!({"v": 1, "n": 2, "swarm": 1, "after": "a", "by": "@verifier", "type": "checked",
        "piece": "p1", "runs": [{"exit": 0}]});
    std::fs::write(&path, format!("{known}\n{later}\n{known}\n")).unwrap();
    let (lines, _) = board::read_from(&path, 0).unwrap();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0], lines[2]);
    assert_eq!((lines[1].n, lines[1].by.as_str()), (2, "@verifier"));
    assert_eq!(lines[1].post, Post::Unknown);
}

#[tokio::test(start_paused = true)]
async fn a_run_without_a_swarm_has_no_board() {
    let script = source("return await agent('hello', {label:'one'});");
    let harness = swarm_run(&script, vec![rule("one", "ok", 1, None)]);
    run_whole(&harness, &script).await;
    assert!(!board_path(&harness).exists());
}

/// The workflow view and `talaria workflow list` know nothing of swarms: every turn is an agent.
#[test]
fn the_view_and_the_list_show_the_turns_as_ordinary_agents() {
    use talaria_workflow::{
        progress::{AgentState, RunProgress, RunState},
        runner::runs::{discover_runs, summarize_run},
    };
    let script = source(&format!("phase('Hunt'); return {SWARM};"));
    for killed in [true, false] {
        paused(async {
            let harness = swarm_run(&script, answers());
            if killed {
                assert!(killed_after(&harness, &script, 60).await.is_none());
            } else {
                run_whole(&harness, &script).await;
            }
            let view = RunProgress::from_records(harness.dir.manifest(), &harness.records());
            let agents: Vec<_> = view
                .agents()
                .iter()
                .map(|a| (a.label.as_str(), a.phase.as_deref()))
                .collect();
            assert_eq!(agents[0], ("coordinator #1", Some("Hunt")));
            assert_eq!(agents[1], ("@layout layout", Some("Hunt")));
            let frames = view
                .agents()
                .iter()
                .find(|a| a.label == "@frames frames")
                .unwrap();
            assert_eq!(frames.state, AgentState::Failed);
            let state = if killed {
                RunState::Running
            } else {
                RunState::Completed
            };
            assert_eq!(view.run().state, state);
            assert_eq!(view.phases.len(), 1);

            let listed = summarize_run(harness.path());
            assert_eq!(
                listed.agents_total_known as usize,
                agents.len(),
                "{listed:?}"
            );
            assert_eq!(listed.warning, None, "{listed:?}");
            let runs = discover_runs(harness.path().parent().unwrap());
            assert_eq!(runs.len(), 1, "{runs:?}");
            if !killed {
                assert_eq!(
                    (
                        agents.len(),
                        view.run().counts.done,
                        view.run().counts.failed
                    ),
                    (9, 8, 1)
                );
                assert_eq!(listed.status.as_str(), "completed", "{listed:?}");
            }
        });
    }
}
