#![cfg(feature = "mock")]
//! A built-in whose agent the budget stops keeps what it has and returns it, so the run ends as
//! budget exhausted with a partial result rather than failing.
use futures::future::BoxFuture;
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use talaria_workflow::{
    builtins::BUILTINS,
    engine::{
        self, AgentBackend, AgentOutcome, AgentRequest, BudgetSnapshot, EngineConfig, EngineEvent,
        MapResolver, RunOutcome,
    },
    mock::MockBackend,
};
use tokio_util::sync::CancellationToken;

/// Stops the first call whose label starts with `label`, as the runner stops a running agent
/// once the budget is reached; from then on the budget reads as spent, so the engine refuses
/// every new call.
struct StopAt {
    inner: Arc<MockBackend>,
    label: &'static str,
    taken: AtomicBool,
    reached: Arc<AtomicBool>,
    labels: Mutex<Vec<String>>,
}
impl AgentBackend for StopAt {
    fn run_agent(&self, request: AgentRequest) -> BoxFuture<'static, AgentOutcome> {
        self.labels.lock().unwrap().push(request.label.clone());
        if request.label.starts_with(self.label) && !self.taken.swap(true, Ordering::SeqCst) {
            let reached = self.reached.clone();
            return Box::pin(async move {
                reached.store(true, Ordering::SeqCst);
                AgentOutcome::Stopped {
                    reason: "token budget exhausted (spent 1200 of 1000)".into(),
                }
            });
        }
        self.inner.run_agent(request)
    }
    fn budget(&self) -> BudgetSnapshot {
        BudgetSnapshot {
            tokens_total: Some(1000),
            tokens_spent: if self.reached.load(Ordering::SeqCst) {
                1200
            } else {
                0
            },
            money_total: None,
            money_spent: 0.0,
        }
    }
}

struct Stopped {
    result: Value,
    labels: Vec<String>,
    refused: usize,
}

async fn stop_at(name: &str, args: Option<Value>, mock: &str, label: &'static str) -> Stopped {
    let source = BUILTINS.iter().find(|b| b.name == name).unwrap().source;
    let review = BUILTINS
        .iter()
        .find(|b| b.name == "review-branch")
        .unwrap()
        .source;
    let inner = Arc::new(MockBackend::from_json(mock).unwrap());
    let backend = Arc::new(StopAt {
        inner,
        label,
        taken: AtomicBool::new(false),
        reached: Arc::new(AtomicBool::new(false)),
        labels: Mutex::new(Vec::new()),
    });
    let mut cfg = EngineConfig::new("fixture", 0, 0);
    cfg.args = args;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let outcome = engine::run(
        engine::parse_script(source).unwrap(),
        cfg,
        backend.clone(),
        Arc::new(MapResolver::new().with_name("review-branch", review)),
        tx,
        CancellationToken::new(),
    )
    .await;
    assert!(
        backend.reached.load(Ordering::SeqCst),
        "{name}: no call labelled {label} ran"
    );
    let mut refused = 0;
    while let Ok(event) = rx.try_recv() {
        if matches!(event, EngineEvent::AgentRefused { .. }) {
            refused += 1;
        }
    }
    let result = match outcome {
        RunOutcome::Completed { result } => result,
        other => panic!("{name}: a budget stop at {label} must return a result: {other:?}"),
    };
    Stopped {
        result,
        labels: backend.labels.lock().unwrap().clone(),
        refused,
    }
}

fn args(text: &str) -> Option<Value> {
    Some(serde_json::from_str(text).unwrap())
}

#[tokio::test(flavor = "current_thread")]
async fn hivecode_returns_what_it_has_when_the_budget_stops_an_agent() {
    let mock = include_str!("../data/builtins/hivecode/happy.mock.json");
    let task = include_str!("../data/builtins/hivecode/happy.args.json");

    let scout = stop_at("hivecode", args(task), mock, "understand").await;
    assert_eq!(scout.result["status"], "budget-exhausted");
    assert_eq!(scout.result["design"], Value::Null);
    assert_eq!(scout.result["proposals"], json!([]));
    assert_eq!(scout.labels, ["understand"]);
    assert_eq!(scout.refused, 0, "no agent may be asked for after the stop");

    let designer = stop_at("hivecode", args(task), mock, "design 2").await;
    assert_eq!(designer.result["status"], "budget-exhausted");
    assert_eq!(designer.result["proposals"], json!(["Plan", "Third"]));
    assert!(
        !designer
            .labels
            .iter()
            .any(|l| l == "choose" || l == "implement")
    );

    let chooser = stop_at("hivecode", args(task), mock, "choose").await;
    assert_eq!(chooser.result["status"], "budget-exhausted");
    assert_eq!(chooser.result["proposals"].as_array().unwrap().len(), 3);
    assert!(!chooser.labels.iter().any(|l| l == "implement"));

    let implementer = stop_at("hivecode", args(task), mock, "implement").await;
    assert_eq!(implementer.result["status"], "budget-exhausted");
    assert!(implementer.result["design"]["plan"].is_array());
    assert_eq!(implementer.result["implementation"], Value::Null);
    assert!(
        implementer.result["next_steps"]
            .as_str()
            .unwrap()
            .contains("budget"),
        "{}",
        implementer.result
    );
    assert!(!implementer.labels.iter().any(|l| l == "collect"));

    // The review child returns its own partial result, and the implementation survives it.
    let review = stop_at("hivecode", args(task), mock, "review: correctness").await;
    assert_eq!(review.result["status"], "implemented");
    assert_eq!(review.result["review"]["status"], "budget-exhausted");
    assert_eq!(review.result["review_error"], Value::Null);
}

#[tokio::test(flavor = "current_thread")]
async fn research_returns_what_it_has_when_the_budget_stops_an_agent() {
    let mock = include_str!("../data/builtins/research/happy.mock.json");
    let question = include_str!("../data/builtins/research/happy.args.json");
    for label in ["plan", "search: code", "read: 1", "synthesize"] {
        let stopped = stop_at("research", args(question), mock, label).await;
        assert_eq!(stopped.result["status"], "budget-exhausted", "{label}");
        assert_eq!(stopped.result["answer"], Value::Null, "{label}");
        assert_eq!(stopped.labels.last().unwrap(), label);
        assert_eq!(
            stopped.refused, 0,
            "{label}: nothing is asked for after the stop"
        );
    }
    let reader = stop_at("research", args(question), mock, "read: 1").await;
    assert_eq!(reader.result["sources_read"], json!([]));
    // The source it was reading leads the unread list, ahead of the one past maxReads.
    assert_eq!(reader.result["sources_unread"].as_array().unwrap().len(), 2);
    assert_eq!(reader.result["unavailable"], json!([]));
}

#[tokio::test(flavor = "current_thread")]
async fn review_branch_returns_what_it_has_when_the_budget_stops_an_agent() {
    let mock = include_str!("../data/builtins/review-branch/happy.mock.json");
    let collector = stop_at("review-branch", None, mock, "collect").await;
    assert_eq!(collector.result["status"], "budget-exhausted");
    assert_eq!(collector.result["head_commit"], Value::Null);
    assert_eq!(collector.labels, ["collect"]);

    let reviewer = stop_at("review-branch", None, mock, "review: correctness").await;
    assert_eq!(reviewer.result["status"], "budget-exhausted");
    assert_eq!(reviewer.result["reviewers_failed"], json!(["correctness"]));
    assert!(!reviewer.labels.iter().any(|l| l.starts_with("verify")));

    let verifier = stop_at("review-branch", None, mock, "verify: ").await;
    assert_eq!(verifier.result["status"], "budget-exhausted");
    assert_eq!(verifier.result["confirmed"], json!([]));
    assert_eq!(verifier.result["uncertain"], json!([]));
    assert_eq!(
        verifier.result["not_verified"][0]["id"], "correctness-1",
        "{}",
        verifier.result
    );
    assert!(!verifier.labels.iter().any(|l| l == "synthesize"));

    let synthesizer = stop_at("review-branch", None, mock, "synthesize").await;
    assert_eq!(synthesizer.result["status"], "budget-exhausted");
    assert_eq!(synthesizer.result["summary"], Value::Null);
    assert!(!synthesizer.result["ranked"].as_array().unwrap().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn fix_failing_tests_returns_what_it_has_when_the_budget_stops_an_agent() {
    let mock = include_str!("../data/builtins/fix-failing-tests/happy.mock.json");
    let finder = stop_at("fix-failing-tests", None, mock, "find").await;
    assert_eq!(finder.result["status"], "budget-exhausted");
    assert_eq!(finder.result["baseline"], json!([]));
    assert_eq!(finder.labels, ["find"]);

    let fixer = stop_at("fix-failing-tests", None, mock, "fix 1").await;
    assert_eq!(fixer.result["status"], "budget-exhausted");
    assert_eq!(
        fixer.result["attempted"][0]["reason"],
        "stopped by the budget"
    );
    assert!(!fixer.labels.iter().any(|l| l.starts_with("verify")));

    let verifier = stop_at("fix-failing-tests", None, mock, "verify 1").await;
    assert_eq!(verifier.result["status"], "budget-exhausted");
    assert_eq!(verifier.result["attempted"][0]["status"], "unverified");
    assert_eq!(
        verifier.result["attempted"][0]["reason"],
        "stopped by the budget"
    );

    // Wherever the budget stops it, the next steps say the run stopped early.
    for stopped in [&finder, &fixer, &verifier] {
        let next = stopped.result["next_steps"].as_str().unwrap();
        assert!(
            next.starts_with("Nothing was merged or pushed. The run stopped early: "),
            "{next}"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn attempts_keeps_branches_and_verdicts_when_the_budget_stops_an_agent() {
    let mock = include_str!("../data/builtins/attempts/happy.mock.json");
    let task = include_str!("../data/builtins/attempts/happy.args.json");
    let commit = |i: usize| json!(format!("a{i}").repeat(20));
    let entry = |result: &Value, i: usize| result["attempts"][i - 1].clone();

    // An attempter is stopped: the other two had started, so their commits and branches stay.
    let attempter = stop_at("attempts", args(task), mock, "attempt 2").await;
    assert_eq!(attempter.result["status"], "budget-exhausted");
    assert_eq!(entry(&attempter.result, 2)["state"], "failed");
    assert_eq!(
        entry(&attempter.result, 2)["reason"],
        "stopped by the budget"
    );
    for i in [1, 3] {
        let kept = entry(&attempter.result, i);
        assert_eq!(kept["state"], "committed", "{kept}");
        assert_eq!(kept["commit"], commit(i));
        assert_eq!(kept["branch"], json!(format!("talaria/attempt-{i}")));
        assert_eq!(kept["verified"], "unverified");
        assert_eq!(kept["reason"], "stopped by the budget");
    }
    assert!(
        !attempter
            .labels
            .iter()
            .any(|l| l.starts_with("verify") || l == "judge"),
        "{:?}",
        attempter.labels
    );
    assert_eq!(
        attempter.refused, 0,
        "no agent may be asked for after the stop"
    );

    // A verifier is stopped: the verdicts the other verifiers reached are kept.
    let verifier = stop_at("attempts", args(task), mock, "verify 2").await;
    assert_eq!(verifier.result["status"], "budget-exhausted");
    assert_eq!(entry(&verifier.result, 1)["verified"], "pass");
    assert_eq!(
        entry(&verifier.result, 1)["evidence"]["checked_commit"],
        commit(1)
    );
    assert_eq!(entry(&verifier.result, 2)["verified"], "unverified");
    assert_eq!(
        entry(&verifier.result, 2)["reason"],
        "stopped by the budget"
    );
    assert_eq!(entry(&verifier.result, 2)["evidence"], Value::Null);
    for i in 1..=3 {
        assert_eq!(entry(&verifier.result, i)["state"], "committed");
        assert_eq!(entry(&verifier.result, i)["commit"], commit(i));
        assert_eq!(
            entry(&verifier.result, i)["branch"],
            json!(format!("talaria/attempt-{i}"))
        );
    }
    // The three verifiers had started together, so the third finished and its verdict is kept.
    assert_eq!(entry(&verifier.result, 3)["verified"], "pass");
    assert_eq!(
        entry(&verifier.result, 3)["evidence"]["checked_commit"],
        commit(3)
    );
    assert_eq!(
        verifier.labels,
        [
            "attempt 1",
            "attempt 2",
            "attempt 3",
            "verify 1",
            "verify 2",
            "verify 3"
        ]
    );
    // Two attempts passed, and still no judge is asked for once an agent has been stopped.
    assert_eq!(
        verifier.result["ranking"],
        json!(["attempt-1", "attempt-3", "attempt-2"])
    );
    assert_eq!(verifier.refused, 0);

    // The judge is stopped: every verdict is in, and the order is the one they alone give.
    let judge = stop_at("attempts", args(task), mock, "judge").await;
    assert_eq!(judge.result["status"], "budget-exhausted");
    let verdicts: Vec<_> = (1..=3)
        .map(|i| entry(&judge.result, i)["verified"].clone())
        .collect();
    assert_eq!(verdicts, ["pass", "fail", "pass"]);
    assert_eq!(
        judge.result["ranking"],
        json!(["attempt-1", "attempt-3", "attempt-2"])
    );
    assert_eq!(judge.result["judge"], Value::Null);
    assert_eq!(judge.labels.last().unwrap(), "judge");
    assert_eq!(judge.refused, 0);

    // No stopped run names a winner, and each says that it stopped early.
    for stopped in [&attempter, &verifier, &judge] {
        assert_eq!(stopped.result["winner"], Value::Null);
        assert_eq!(stopped.result["selection"], "none");
        assert_eq!(stopped.result["ranking"].as_array().unwrap().len(), 3);
        let next = stopped.result["next_steps"].as_str().unwrap();
        assert!(
            next.starts_with("Nothing was merged or pushed. The run stopped early: "),
            "{next}"
        );
        assert!(next.contains("keeps its branch"), "{next}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn attempts_ends_on_its_budget_when_it_is_spent_between_two_agents_and_resumes() {
    use crate::common::{backend, config, execute, replay};
    let source = BUILTINS
        .iter()
        .find(|b| b.name == "attempts")
        .unwrap()
        .source;
    let task = include_str!("../data/builtins/attempts/happy.args.json");
    let with_budget = |tokens: u64| {
        let mut rules: Value =
            serde_json::from_str(include_str!("../data/builtins/attempts/happy.mock.json"))
                .unwrap();
        rules["budget"] = json!({"tokens_total": tokens, "tokens_per_agent": 1000});
        backend(&rules.to_string())
    };
    let refusals = |events: &[EngineEvent]| -> Vec<String> {
        events
            .iter()
            .filter_map(|event| match event {
                EngineEvent::AgentRefused { label, .. } => Some(label.clone()),
                _ => None,
            })
            .collect()
    };
    let labels = |requests: Vec<AgentRequest>| -> Vec<String> {
        let mut labels: Vec<_> = requests.into_iter().map(|r| r.label).collect();
        labels.sort();
        labels
    };

    // Six agents at 1,000 tokens each spend a budget of 6,000 exactly as the last verifier
    // finishes: nothing is stopped, and two attempts have passed, so the judge is next.
    let first = with_budget(6000);
    let mut cfg = config();
    cfg.args = args(task);
    let (out, events) = execute(
        source,
        cfg.clone(),
        first.clone(),
        Arc::new(MapResolver::new()),
    )
    .await;
    let RunOutcome::Completed { result } = out else {
        panic!("the run must return what it has");
    };
    assert_eq!(result["status"], "budget-exhausted");
    assert_eq!(result["winner"], Value::Null);
    let verdicts: Vec<_> = (0..3)
        .map(|i| result["attempts"][i]["verified"].clone())
        .collect();
    assert_eq!(verdicts, ["pass", "fail", "pass"], "every verdict is kept");
    // The script asks for the judge and the engine refuses it without starting it. The runner
    // ends a run as budget exhausted, and lets a larger budget resume it, only when an agent
    // was refused or stopped; a script that kept quiet here left a finished-looking run.
    assert_eq!(refusals(&events), ["judge"]);
    assert_eq!(
        labels(first.requests()),
        [
            "attempt 1",
            "attempt 2",
            "attempt 3",
            "verify 1",
            "verify 2",
            "verify 3"
        ],
        "no judge agent started"
    );
    assert!(
        result["next_steps"]
            .as_str()
            .unwrap()
            .contains("token budget exhausted (spent 6000 of 6000)"),
        "{result}"
    );

    // Resumed under a larger budget, the six finished agents are reused and only the judge runs.
    let saved = replay(&events, &first);
    assert_eq!(saved.entries.len(), 6);
    let second = with_budget(100_000);
    cfg.replay = Some(saved);
    let (out, events) = execute(source, cfg, second.clone(), Arc::new(MapResolver::new())).await;
    let RunOutcome::Completed { result } = out else {
        panic!("the resumed run must complete");
    };
    assert_eq!(labels(second.requests()), ["judge"]);
    assert_eq!(refusals(&events), [""; 0]);
    assert_eq!(result["status"], "selected");
    assert_eq!(result["selection"], "judge");
    assert_eq!(result["winner"], "attempt-3");

    // The same boundary one step earlier: the budget is spent as the last attempter finishes.
    let early = with_budget(3000);
    let mut cfg = config();
    cfg.args = args(task);
    let (out, events) = execute(source, cfg, early.clone(), Arc::new(MapResolver::new())).await;
    let RunOutcome::Completed { result } = out else {
        panic!("the run must return what it has");
    };
    assert_eq!(result["status"], "budget-exhausted");
    assert!(
        !refusals(&events).is_empty() && refusals(&events).iter().all(|l| l.starts_with("verify")),
        "{:?}",
        refusals(&events)
    );
    assert_eq!(
        labels(early.requests()),
        ["attempt 1", "attempt 2", "attempt 3"],
        "no verifier started"
    );
    for i in 0..3 {
        assert_eq!(result["attempts"][i]["state"], "committed");
        assert_eq!(result["attempts"][i]["reason"], "stopped by the budget");
    }
}
