#![cfg(feature = "mock")]
//! `swarm()` as a script sees it, against a backend with scripted answers.
use crate::common::*;
use serde_json::{Value, json};
use std::sync::Arc;
use talaria_workflow::{
    engine::{EngineEvent, MapResolver, OutcomeKind},
    mock::MockBackend,
};

const ROLES: &str = "roles: {coordinator: {tools: ['file'], ladder: [['strong']]}, worker: {tools: ['file', 'terminal'], ladder: [['cheap']]}}";

fn swarm(budget: &str) -> String {
    format!(
        "swarm({{charter: {{goal: 'Find out why the footer is drawn twice.', criteria: ['The cause is named.']}}, {ROLES}{budget}}})"
    )
}

/// A backend that answers by label and has a token budget.
fn answers(rules: &[(&str, Value, u64)]) -> Arc<MockBackend> {
    let rules: Vec<Value> = rules
        .iter()
        .map(|(label, outcome, delay_ms)| {
            json!({"match": {"label": label}, "outcome": outcome, "delay_ms": delay_ms})
        })
        .collect();
    backend(
        &json!({"default": {"failed": "no answer is scripted"}, "rules": rules, "budget": {"tokens_total": 1_000_000}})
            .to_string(),
    )
}

fn piece(id: &str, worker: &str, needs: &[&str]) -> Value {
    json!({"piece": id, "worker": worker, "title": format!("Look into {id}"), "why": "It may be the cause.",
        "from": "goal", "needs": needs, "brief": format!("Read the code of {id}."), "done_when": "You can name the cause."})
}

fn plan(pieces: &[Value]) -> Value {
    json!({"object": {"plan": "Look first.", "questions": [], "pieces": pieces, "done": false, "answer": ""}})
}

fn done(answer: &str) -> Value {
    json!({"object": {"plan": "Finished.", "questions": [], "pieces": [], "done": true, "answer": answer}})
}

fn found(summary: &str) -> Value {
    json!({"object": {"summary": summary, "not_done": []}})
}

fn labels(backend: &MockBackend) -> Vec<String> {
    backend.requests().into_iter().map(|r| r.label).collect()
}

fn prompt(backend: &MockBackend, label: &str) -> String {
    backend
        .requests()
        .into_iter()
        .find(|r| r.label == label)
        .unwrap_or_else(|| panic!("{label} never started"))
        .prompt
}

#[tokio::test]
async fn prelude_validates_swarm_charter_roles_budget_and_verifier_options() {
    let good = format!("charter: {{goal: 'g', criteria: ['c']}}, {ROLES}");
    let role = |coordinator: &str| {
        format!(
            "charter: {{goal: 'g', criteria: ['c']}}, roles: {{coordinator: {coordinator}, worker: {{tools: ['file'], ladder: [['cheap']]}}}}"
        )
    };
    let cases: Vec<(String, &str)> = vec![
        ("null".into(), "expected an options object"),
        ("{}".into(), "`charter` is missing"),
        ("{charter: 'x'}".into(), "`charter` must be an object"),
        (format!("{{charter: {{criteria: ['c']}}, {ROLES}}}"), "`charter.goal` must be a non-blank string"),
        (format!("{{charter: {{goal: ' ', criteria: ['c']}}, {ROLES}}}"), "`charter.goal` must be a non-blank string"),
        (format!("{{charter: {{goal: 'g', criteria: []}}, {ROLES}}}"), "`charter.criteria` must be a non-empty array"),
        (
            format!("{{charter: {{goal: 'g', criteria: ['c'], files: {{allowed: ['src/*.rs']}}}}, {ROLES}}}"),
            "`charter.files.allowed`: \"src/*.rs\" is a pattern",
        ),
        (
            format!("{{charter: {{goal: 'g', criteria: ['c'], files: {{off_limits: ['a']}}}}, {ROLES}}}"),
            "`charter.files.allowed` must be a non-empty array",
        ),
        (
            format!("{{charter: {{goal: 'g', criteria: ['c'], files: ['src/']}}, {ROLES}}}"),
            "`charter.files` must be an object",
        ),
        ("{charter: {goal: 'g', criteria: ['c']}}".into(), "`roles` is missing"),
        ("{charter: {goal: 'g', criteria: ['c']}, roles: {coordinator: {tools: ['file'], ladder: [['a']]}}}".into(), "`roles.worker` is missing"),
        (format!("{{{}}}", role("{ladder: [['a']]}")), "`roles.coordinator.tools` must be a non-empty array"),
        (format!("{{{}}}", role("{tools: ['file', 'file'], ladder: [['a']]}")), "`roles.coordinator.tools` must be a non-empty array of distinct"),
        (format!("{{{}}}", role("{tools: ['file']}")), "`roles.coordinator.ladder` must be an array of steps"),
        (format!("{{{}}}", role("{tools: ['file'], ladder: ['a']}")), "`roles.coordinator.ladder` must be an array of steps"),
        (format!("{{{}}}", role("{tools: ['file'], ladder: [['a'], ['b']]}")), "`roles.coordinator.ladder` has more than one step, and only the work of a worker can move up"),
        (format!("{{{}}}", role("{tools: ['file'], ladder: [['a', 'b', 'a']]}")), "`roles.coordinator.ladder` names tier a after the same model"),
        (format!("{{{}}}", role("{tools: ['file'], ladder: [[{model: 'm', provider: 'p'}]]}")), "`roles.coordinator.ladder.effort` must be one of"),
        (format!("{{{}}}", role("{tools: ['file'], ladder: [[{model: 'm', effort: 'low'}]]}")), "`roles.coordinator.ladder.provider` must be a name"),
        (format!("{{{}}}", role("{tools: ['file'], ladder: [[{model: 'm', provider: 'p', effort: 'low', tier: 't'}]]}")), "unknown option `roles.coordinator.ladder.tier`"),
        (format!("{{{}}}", role("{tools: ['file'], ladder: [['a']], model: 'm'}")), "unknown option `roles.coordinator.model`"),
        (
            "{charter: {goal: 'g', criteria: ['c']}, roles: {coordinator: {tools: ['file'], ladder: [['a']]}, worker: {tools: ['file'], ladder: [['a']]}, verifier: {tools: ['file'], ladder: [['a'], ['b']]}}}".into(),
            "`roles.verifier.ladder` has more than one step",
        ),
        (format!("{{{good}, verifier: {{checks: {{all: 'cargo test'}}}}}}"), "`verifier.checks` needs `charter.files`"),
        (format!("{{{good}, budget: {{tokens: 5}}}}"), "`budget.tokens` is the run's budget: start the run with --budget-tokens"),
        (format!("{{{good}, budget: {{usd: 5}}}}"), "`budget.usd` is not supported yet"),
        (format!("{{{good}, budget: {{held_back: 0.6}}}}"), "`budget.held_back` must be a number from 0 to 0.5"),
        (format!("{{{good}, budget: {{held_back: '15%'}}}}"), "`budget.held_back` must be a number from 0 to 0.5"),
        (format!("{{{good}, budget: {{turns: 1}}}}"), "`budget.turns` must be a whole number from 2 to 500"),
        (format!("{{{good}, budget: {{turns: 501}}}}"), "`budget.turns` must be a whole number from 2 to 500"),
        (format!("{{{good}, budget: {{agents: 5}}}}"), "unknown option `budget.agents`; allowed: at_once, turns, held_back, stall"),
        (format!("{{{good}, budget: {{stall: 0}}}}"), "`budget.stall` must be a whole number from 1 to 50"),
        (format!("{{{good}, budget: {{wait_minutes: 2}}}}"), "unknown option `budget.wait_minutes`"),
        (format!("{{{good}, budget: {{at_once: 0}}}}"), "`budget.at_once` must be a whole number from 1 to 20"),
        (format!("{{{good}, budget: {{at_once: 1.5}}}}"), "`budget.at_once` must be a whole number from 1 to 20"),
        (format!("{{{good}, budgets: {{}}}}"), "unknown option `budgets`"),
        (format!("{{{good}, budget: {{at_once: () => 1}}}}"), "function or symbol"),
    ];
    for (options, message) in cases {
        let backend = answers(&[]);
        let (outcome, _) = run(&format!("return await swarm({options});"), backend.clone()).await;
        let error = failure(outcome);
        assert_eq!(error.name, "WorkflowOptionError", "{options}: {error:?}");
        assert!(
            error.message.starts_with("swarm(): "),
            "{options}: {}",
            error.message
        );
        assert!(
            error.message.contains(message),
            "{options}: {}",
            error.message
        );
        assert!(backend.requests().is_empty(), "{options} started a session");
    }
}

#[tokio::test]
async fn a_script_can_write_a_route_in_full() {
    let turn = [("coordinator #1", done("It is known."), 0)];
    let written = |effort: &str| {
        swarm("").replace(
            "[['strong']]",
            &format!("[[{{model: 'm-1', provider: 'p', effort: '{effort}'}}]]"),
        )
    };
    let mut calls = Vec::new();
    for script in [written("high"), written("low"), written("high"), swarm("")] {
        let backend = answers(&turn);
        let (outcome, _) = run(&format!("return await {script};"), backend.clone()).await;
        assert_eq!(result(outcome)["status"], "done");
        calls.push(backend.requests().remove(0));
    }
    assert_eq!(calls[0].tier, None);
    assert_eq!(calls[0].model.as_deref(), Some("m-1"));
    assert_eq!(calls[0].provider.as_deref(), Some("p"));
    assert_eq!(json!(calls[0].effort), "high");
    // A turn on another route is another turn, and the same route is found again.
    assert_ne!(calls[0].call_id, calls[1].call_id);
    assert_eq!(calls[0].call_id, calls[2].call_id);
    assert_eq!(calls[3].tier.as_deref(), Some("strong"));
}

#[tokio::test(start_paused = true)]
async fn a_coordinator_hands_work_to_named_workers_and_returns_the_answer() {
    let backend = answers(&[
        (
            "coordinator #1",
            json!({"object": {"plan": "Two places can draw it.",
                "questions": [{"id": "q1", "text": "Who draws it twice?", "open": true}],
                "pieces": [piece("layout", "@layout", &[]), piece("frames", "frames", &["layout"])],
                "done": false, "answer": ""}}),
            0,
        ),
        (
            "@layout layout",
            found("The layout pass draws it once."),
            10,
        ),
        ("coordinator #2", plan(&[]), 10),
        (
            "@frames frames",
            found("The resize path draws it again."),
            50,
        ),
        (
            "coordinator #3",
            json!({"object": {"plan": "Named.", "questions": [{"id": "q1", "text": "", "open": false}],
                "pieces": [], "done": true, "answer": "The resize path."}}),
            0,
        ),
    ]);
    let (outcome, events) = run(
        &format!("phase('Hunt'); return await {};", swarm("")),
        backend.clone(),
    )
    .await;
    let result = result(outcome);
    assert_eq!(result["status"], "done", "{result}");
    assert_eq!(result["answer"], "The resize path.");
    assert_eq!(
        result["questions"],
        json!([{"id": "q1", "text": "Who draws it twice?", "open": false}])
    );
    assert_eq!(result["pieces"][1]["worker"], "@frames");
    assert_eq!(result["pieces"][1]["outcome"], "completed");
    assert_eq!(
        result["pieces"][1]["summary"],
        "The resize path draws it again."
    );
    assert_eq!(
        labels(&backend),
        [
            "coordinator #1",
            "@layout layout",
            "coordinator #2",
            "@frames frames",
            "coordinator #3"
        ]
    );
    let brief = prompt(&backend, "@frames frames");
    for part in [
        "You are @frames",
        "Find out why the footer is drawn twice.",
        "Read the code of frames.",
        "You can name the cause.",
        "It may be the cause.",
        "The layout pass draws it once.",
    ] {
        assert!(brief.contains(part), "missing {part:?} in:\n{brief}");
    }
    let last = prompt(&backend, "coordinator #3");
    for part in [
        "The cause is named.",
        "Who draws it twice?",
        "The resize path draws it again.",
    ] {
        assert!(last.contains(part), "missing {part:?} in:\n{last}");
    }
    for request in backend.requests() {
        assert_eq!(request.phase.as_deref(), Some("Hunt"));
        assert!(
            request.isolation.is_some(),
            "{} runs in the user's folder",
            request.label
        );
        let tier = if request.label.starts_with('@') {
            "cheap"
        } else {
            "strong"
        };
        assert_eq!(request.tier.as_deref(), Some(tier));
    }
    assert!(matches!(
        &events[2],
        EngineEvent::SwarmOpened { swarm: 1, .. }
    ));
}

#[tokio::test(start_paused = true)]
async fn an_idle_worker_starts_no_session() {
    // @late waits for the first piece, and @early has nothing to do after it.
    let backend = answers(&[
        (
            "coordinator #1",
            plan(&[piece("one", "@early", &[]), piece("two", "@late", &["one"])]),
            0,
        ),
        ("@early one", found("first"), 100),
        ("coordinator #2", plan(&[]), 100),
        ("@late two", found("second"), 100),
        ("coordinator #3", done("both"), 0),
    ]);
    let (outcome, _) = run(&format!("return await {};", swarm("")), backend.clone()).await;
    assert_eq!(result(outcome)["status"], "done");
    assert_eq!(
        labels(&backend),
        [
            "coordinator #1",
            "@early one",
            "coordinator #2",
            "@late two",
            "coordinator #3"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn at_once_counts_every_working_agent_and_a_worker_has_one_piece_at_a_time() {
    let pieces: Vec<Value> = (0..5)
        .map(|i| {
            piece(
                &format!("p{i}"),
                if i < 2 { "@same" } else { "@other" },
                &[],
            )
        })
        .chain([piece("p5", "@third", &[]), piece("p6", "@fourth", &[])])
        .collect();
    let mut rules = vec![("coordinator #1", plan(&pieces), 5)];
    let names: Vec<(String, u64)> = [
        ("@same p0", 50),
        ("@same p1", 50),
        ("@other p2", 50),
        ("@other p3", 50),
        ("@other p4", 50),
        ("@third p5", 50),
        ("@fourth p6", 50),
    ]
    .map(|(label, delay)| (label.to_owned(), delay))
    .into();
    for (label, delay) in &names {
        rules.push((label, found("ok"), *delay));
    }
    let turns: Vec<String> = (2..=8).map(|n| format!("coordinator #{n}")).collect();
    for (index, turn) in turns.iter().enumerate() {
        rules.push((turn, if index == 6 { done("all") } else { plan(&[]) }, 1));
    }
    let backend = answers(&rules);
    let (outcome, events) = run(
        &format!("return await {};", swarm(", budget: {at_once: 2}")),
        backend.clone(),
    )
    .await;
    assert_eq!(result(outcome)["status"], "done");
    assert!(backend.max_in_flight() <= 2, "{}", backend.max_in_flight());
    let mut busy: Vec<(talaria_workflow::engine::CallId, String)> = Vec::new();
    let mut most_workers = 0;
    for event in &events {
        match event {
            EngineEvent::AgentStarted { request, .. } => {
                let member = request.swarm.as_ref().unwrap().member.clone();
                assert!(
                    !busy.iter().any(|(_, m)| *m == member),
                    "{member} has two sessions"
                );
                busy.push((request.call_id.clone(), member));
                let workers = busy.iter().filter(|(_, m)| m != "coordinator").count();
                most_workers = most_workers.max(workers);
            }
            EngineEvent::AgentFinished { call_id, .. } => busy.retain(|(id, _)| id != call_id),
            _ => {}
        }
    }
    // The coordinator has no place of its own while it waits for them.
    assert_eq!(most_workers, 2);
}

/// Every reply that cannot be used is told to the coordinator, and three in a row end the swarm.
#[tokio::test(start_paused = true)]
async fn a_reply_that_cannot_be_used_is_corrected_and_never_hangs_the_swarm() {
    let open = json!([{"id": "q1", "text": "Why?", "open": true}]);
    let with = |pieces: Vec<Value>| plan(&pieces);
    let cases: Vec<(Value, &str)> = vec![
        (json!({"text": "I will look into it."}), "not a JSON object"),
        (json!({"object": {"pieces": "all"}}), "pieces"),
        (
            json!({"object": {"plan": "p", "questions": open, "pieces": [], "done": false, "answer": ""}}),
            "handed out nothing",
        ),
        (
            json!({"object": {"plan": "p", "questions": open, "pieces": [], "done": true, "answer": "x"}}),
            "q1 is still open",
        ),
        (done(" "), "no answer"),
        (with(vec![piece("a", "@coordinator", &[])]), "@coordinator"),
        (with(vec![piece("a", "Bob Smith!", &[])]), "Bob Smith!"),
        (with(vec![piece("a", "@x", &["zzz"])]), "zzz"),
        (
            with(vec![piece("a", "@x", &["b"]), piece("b", "@y", &[])]),
            "needs b",
        ),
        (
            with(vec![piece("a", "@x", &[]), piece("a", "@y", &[])]),
            "a is already",
        ),
        (with(vec![piece("goal", "@x", &[])]), "goal"),
        (
            with(
                (0..80)
                    .map(|i| piece(&format!("p{i}"), "@x", &[]))
                    .collect(),
            ),
            "worker turns are left of 60",
        ),
    ];
    for (reply, told) in cases {
        let backend = answers(&[
            ("coordinator #1", reply.clone(), 1),
            ("coordinator #2", reply.clone(), 1),
            ("coordinator #3", reply.clone(), 1),
        ]);
        let (outcome, _) = run(&format!("return await {};", swarm("")), backend.clone()).await;
        let result = result(outcome);
        assert_eq!(result["status"], "stuck", "{reply}: {result}");
        assert!(
            result["reason"].as_str().unwrap().contains(told),
            "{reply}: {result}"
        );
        assert_eq!(labels(&backend).len(), 3, "{reply}");
        let second = prompt(&backend, "coordinator #2");
        assert!(
            second.contains(told),
            "{reply}: the coordinator was not told:\n{second}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn one_good_reply_after_a_bad_one_starts_the_count_again() {
    let bad = json!({"text": "hm"});
    let backend = answers(&[
        ("coordinator #1", bad.clone(), 0),
        (
            "coordinator #2",
            json!({"failed": "the provider hung up"}),
            0,
        ),
        ("coordinator #3", plan(&[piece("a", "@x", &[])]), 0),
        ("@x a", json!({"failed": "out of steps"}), 0),
        ("coordinator #4", bad.clone(), 0),
        ("coordinator #5", bad, 0),
        ("coordinator #6", done("found without @x"), 0),
    ]);
    let (outcome, _) = run(&format!("return await {};", swarm("")), backend.clone()).await;
    assert_eq!(result(outcome)["status"], "done");
    assert!(prompt(&backend, "coordinator #3").contains("the provider hung up"));
    assert!(prompt(&backend, "coordinator #4").contains("out of steps"));
}

#[tokio::test(start_paused = true)]
async fn a_coordinator_that_never_finishes_ends_at_the_turn_limit() {
    let rules: Vec<(String, Value)> = (1..=60)
        .flat_map(|n| {
            let id = format!("p{n}");
            [
                (format!("coordinator #{n}"), plan(&[piece(&id, "@x", &[])])),
                (format!("@x {id}"), found("nothing yet")),
            ]
        })
        .collect();
    let rules: Vec<(&str, Value, u64)> = rules
        .iter()
        .map(|(l, v)| (l.as_str(), v.clone(), 1))
        .collect();
    let backend = answers(&rules);
    let (outcome, _) = run(
        &format!("return await {};", swarm(", budget: {stall: 50}")),
        backend.clone(),
    )
    .await;
    let result = result(outcome);
    assert_eq!(result["status"], "stuck", "{result}");
    assert!(
        result["reason"].as_str().unwrap().contains("60 turns"),
        "{result}"
    );
    assert!(labels(&backend).len() <= 60);
}

#[tokio::test(start_paused = true)]
async fn a_swarm_needs_a_token_budget_and_the_budget_still_stops_it() {
    let rules = r#"{"default":{"text":"ok"},"rules":[]}"#;
    let without = backend(rules);
    let (outcome, _) = run(&format!("return await {};", swarm("")), without.clone()).await;
    let error = failure(outcome);
    assert!(error.message.contains("token budget"), "{}", error.message);
    assert!(without.requests().is_empty());

    let small = backend(
        &json!({"rules": [
            {"match": {"label": "coordinator #1"}, "outcome": plan(&[piece("a", "@x", &[]), piece("b", "@y", &[])])},
            {"match": {"label": "@x a"}, "outcome": found("half"), "delay_ms": 5},
            {"match": {"label": "@y b"}, "outcome": found("other half"), "delay_ms": 9}
        ], "budget": {"tokens_total": 20, "tokens_per_agent": 10}})
        .to_string(),
    );
    let (outcome, events) = run(&format!("return await {};", swarm("")), small.clone()).await;
    let error = failure(outcome);
    assert_eq!(error.name, "BudgetExhaustedError", "{error:?}");
    // Nothing new starts, and the turn that was already running is still delivered.
    assert_eq!(labels(&small), ["coordinator #1", "@x a", "@y b"]);
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(
                e,
                EngineEvent::AgentFinished {
                    outcome: OutcomeKind::Completed,
                    completion_seq: Some(_),
                    ..
                }
            ))
            .count(),
        3
    );
    // What the workers found is there, although no turn was left to make an answer of it.
    let so_far = events.iter().find_map(|event| match event {
        EngineEvent::SwarmPaused { result, .. } => Some(result),
        _ => None,
    });
    let so_far = so_far.unwrap();
    assert_eq!(so_far["status"], "paused");
    assert_eq!(so_far["pieces"][1]["summary"], "other half");
}

#[tokio::test(start_paused = true)]
async fn swarms_run_one_after_another_and_never_together() {
    let backend = answers(&[("coordinator #1", done("yes"), 5)]);
    let one = swarm("");
    let (outcome, _) = run(
        &format!(
            "const first = {one}; let refused; try {{ await {one}; }} catch (e) {{ refused = e.message; }}
             return {{first: (await first).answer, refused, second: (await {one}).answer}};"
        ),
        backend.clone(),
    )
    .await;
    let result = result(outcome);
    assert_eq!(
        (result["first"].as_str(), result["second"].as_str()),
        (Some("yes"), Some("yes"))
    );
    assert!(
        result["refused"]
            .as_str()
            .unwrap()
            .contains("one swarm at a time"),
        "{result}"
    );
    let calls: Vec<_> = backend.requests().into_iter().map(|r| r.call_id).collect();
    assert_eq!(calls.len(), 2);
    assert_ne!(calls[0], calls[1], "two swarms share a call");
}

#[tokio::test(start_paused = true)]
async fn a_child_workflow_can_run_a_swarm_and_an_old_one_may_use_the_name() {
    let with = source(&format!("return (await {}).answer;", swarm("")));
    let old = source("const swarm = 'mine'; return swarm + ' ' + args.x;");
    let resolver = MapResolver::new()
        .with_name("with", &with)
        .with_name("old", &old);
    let backend = answers(&[("coordinator #1", done("from the child"), 0)]);
    let (outcome, _) = execute(
        &source("return [await workflow('with'), await workflow('old', {x: 1})];"),
        config(),
        backend.clone(),
        Arc::new(resolver),
    )
    .await;
    assert_eq!(result(outcome), json!(["from the child", "mine 1"]));
    assert_eq!(backend.requests()[0].workflow_path.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn done_waits_for_work_that_still_runs() {
    let backend = answers(&[
        (
            "coordinator #1",
            plan(&[piece("a", "@x", &[]), piece("b", "@y", &[])]),
            0,
        ),
        ("@x a", found("it is a"), 10),
        ("coordinator #2", done("a"), 10),
        ("@y b", found("it is b after all"), 500),
        ("coordinator #3", done("b"), 0),
    ]);
    let (outcome, _) = run(&format!("return await {};", swarm("")), backend.clone()).await;
    let result = result(outcome);
    assert_eq!(
        (&result["status"], &result["answer"]),
        (&json!("done"), &json!("b"))
    );
    let last = prompt(&backend, "coordinator #3");
    assert!(
        last.contains("You said done while work was still running"),
        "{last}"
    );
    assert!(last.contains("it is b after all"), "{last}");
}

/// Long answers are cut with a visible mark, and old ones give way, so a brief has a greatest size
/// however long a swarm runs.
#[tokio::test(start_paused = true)]
async fn a_brief_stays_bounded() {
    let long = "x".repeat(200_000);
    let rules: Vec<(String, Value)> = (1..=29)
        .flat_map(|n| {
            let id = format!("p{n}");
            let mut piece = piece(&id, &format!("@w{}", n % 3), &[]);
            piece["why"] = json!(long);
            piece["brief"] = json!(long);
            [
                (format!("coordinator #{n}"), plan(&[piece])),
                (format!("@w{} {id}", n % 3), found(&long)),
            ]
        })
        .chain([("coordinator #30".to_owned(), done("enough"))])
        .collect();
    let rules: Vec<(&str, Value, u64)> = rules
        .iter()
        .map(|(l, v)| (l.as_str(), v.clone(), 1))
        .collect();
    let backend = answers(&rules);
    let (outcome, _) = run(
        &format!("return await {};", swarm(", budget: {stall: 50}")),
        backend.clone(),
    )
    .await;
    assert_eq!(result(outcome)["status"], "done");
    for request in backend.requests() {
        let size = request.prompt.chars().count();
        assert!(size < 150_000, "{} reads {size} characters", request.label);
        assert!(!request.prompt.contains(&"x".repeat(9_000)));
    }
    assert!(prompt(&backend, "coordinator #2").contains("\nTalaria cut this text at "));
}

#[tokio::test(start_paused = true)]
async fn a_dry_run_prints_a_swarm_and_its_turns() {
    use talaria_workflow::dry_run::{DryRunOptions, run};
    let temp = tempfile::tempdir().unwrap();
    let (script, mock) = (temp.path().join("swarm.js"), temp.path().join("mock.json"));
    std::fs::write(&script, source(&format!("return await {};", swarm("")))).unwrap();
    let rules = json!({"rules": [
        {"match": {"label": "coordinator #1"}, "outcome": plan(&[piece("a", "@x", &[])])},
        {"match": {"label": "@x a"}, "outcome": found("it is a")},
        {"match": {"label": "coordinator #2"}, "outcome": done("a")}
    ], "budget": {"tokens_total": 1000}});
    std::fs::write(&mock, rules.to_string()).unwrap();
    let options = DryRunOptions {
        script,
        mock,
        args: None,
        max_sync_ms: None,
        seed: 0,
    };
    let mut out = Vec::new();
    let code = run(
        &options,
        &mut out,
        tokio_util::sync::CancellationToken::new(),
    )
    .await;
    let text = String::from_utf8(out).unwrap();
    assert_eq!(code, 0, "{text}");
    let lines: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines[1]["event"], "swarm_opened");
    assert_eq!(lines[1]["charter"]["at_once"], 4);
    let started: Vec<_> = lines
        .iter()
        .filter(|l| l["event"] == "agent_started")
        .map(|l| &l["request"]["swarm"]["member"])
        .collect();
    assert_eq!(started, ["coordinator", "@x", "coordinator"]);
    assert!(
        lines
            .iter()
            .any(|l| l["event"] == "swarm_closed" && l["outcome"] == "done"),
        "{text}"
    );
    assert_eq!(lines.last().unwrap()["result"]["answer"], "a");
}
