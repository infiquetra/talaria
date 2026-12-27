#![cfg(feature = "fake-gateway")]
//! No model of a role is open: the coordinator hears of it once, then the person is asked, and the
//! swarm goes on by itself when a limit ends.
use super::{
    swarm_fallback::{HOUR, Play, catalogue, models, posts, queue, route, seconds, stopped},
    swarm_journal::*,
};
use crate::support::harness::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use talaria_workflow::{
    engine::{EngineEvent, RunOutcome},
    journal::{
        NewManifest, OnUnknown, Record, Resolution, ResolutionSource,
        fake_gateway::{FakeGateway, FakeOutcome, ScriptRule},
    },
    runner::stop_piece,
    swarm::{Decision, board::Post, charter::Charter, route::TurnEnd, state::Action},
};

/// The coordinator has two models of its own, and the workers `one` and `two`.
fn charter(budget: Value) -> Charter {
    let role = |routes: Value| json!({"tools": ["file"], "ladder": [routes]});
    Charter::parse(&json!({
        "charter": {"goal": "Find it.", "criteria": ["It is named."]},
        "roles": {
            "coordinator": role(json!([route("lead", "x"), route("deputy", "y")])),
            "worker": role(json!([route("one", "a"), route("two", "b")])),
        },
        "budget": budget,
    }))
    .unwrap()
}
fn limited(at_ms: i64, until_ms: i64) -> TurnEnd {
    TurnEnd {
        until_ms: Some(until_ms),
        ..stopped(at_ms, "rate_limit")
    }
}
/// `one` is limited for two hours and `two` for three, and nobody works on `p` any more.
fn all_limited(budget: Value) -> Play {
    let mut play = Play::with(charter(budget), None);
    play.plans("coordinator #1", &["p"], 1);
    play.fails("@p p", limited(2, 2 * HOUR));
    play.fails("@p p (try 2)", limited(3, 3 * HOUR));
    play
}
fn asked(play: &Play) -> Option<Value> {
    play.swarm.asking().map(|ask| json!(ask))
}
fn reopened() -> ResolutionSource {
    serde_json::from_value(json!("reopened")).unwrap()
}
const TOLD: &str = "## No model is open for your workers";

#[test]
fn the_coordinator_hears_once_that_no_model_is_open_and_then_the_person_is_asked() {
    let mut play = all_limited(json!({}));
    // The piece has not failed, and it does not wait in the queue.
    assert_eq!(play.on(), [("coordinator #2", "lead")]);
    let turn = play.running("coordinator #2");
    assert!(turn.prompt.contains(TOLD), "{}", turn.prompt);
    assert!(
        turn.prompt.contains(
            "one on a, effort high: its usage limit is reached, until 1970-01-01 02:00 UTC"
        )
    );
    assert!(turn.prompt.contains("### p by @p, waiting"));
    assert!(turn.schema.as_ref().unwrap()["properties"]["drop"].is_object());
    assert_eq!(asked(&play), None);

    play.says("coordinator #2", json!({"plan": "It can wait."}), 4);
    assert!(play.running.is_empty());
    let ask = asked(&play).unwrap();
    assert_eq!(ask["cause"], "no_route");
    assert_eq!(ask["held"], json!(["p"]));
    assert_eq!(ask["until_ms"], 2 * HOUR);
    let reason = ask["reason"].as_str().unwrap();
    for part in [
        "no model of the worker is open",
        "two on b, effort high: its usage limit is reached, until 1970-01-01 03:00 UTC",
    ] {
        assert!(reason.contains(part), "{reason}");
    }

    assert!(
        reason.ends_with("; it goes on by itself at 1970-01-01 02:00 UTC"),
        "{reason}"
    );

    // The limit of the first ends. That is no answer of a person, and the same piece goes on.
    let actions = play.swarm.answered(Decision::Rerun, reopened());
    play.take(actions);
    assert!(
        matches!(&play.actions[0], Action::Post { by, post: Post::Answered { .. } } if by == "runner")
    );
    assert_eq!(play.on(), [("@p p (try 3)", "one")]);
    play.reports("@p p (try 3)", 2 * HOUR + 5);
    let brief = &play.running("coordinator #3").prompt;
    assert!(brief.contains("### p by @p, completed"));
    assert!(!brief.contains(TOLD));
}

#[test]
fn a_person_can_have_every_model_tried_again_or_end_the_swarm() {
    let mut play = Play::with(charter(json!({})), None);
    play.plans("coordinator #1", &["p"], 1);
    play.fails("@p p", stopped(2, "auth"));
    play.fails("@p p (try 2)", limited(3, 3 * HOUR));
    play.says("coordinator #2", json!({"plan": "wait"}), 4);
    let ask = asked(&play).unwrap();
    assert!(
        ask["reason"]
            .as_str()
            .unwrap()
            .contains("one on a, effort high: its sign-in does not work")
    );
    let actions = play
        .swarm
        .answered(Decision::Rerun, ResolutionSource::Operator);
    play.take(actions);
    assert_eq!(play.on(), [("@p p (try 3)", "one")]);
    // Nothing was put right. The coordinator has had its say, so the person is asked at once.
    play.fails("@p p (try 3)", stopped(5, "auth"));
    play.fails("@p p (try 4)", limited(6, 3 * HOUR));
    assert!(play.running.is_empty(), "{:?}", play.on());
    let second = asked(&play).unwrap();
    assert_ne!(second["key"], ask["key"]);
    let actions = play
        .swarm
        .answered(Decision::Fail, ResolutionSource::Operator);
    play.take(actions);
    assert_eq!(play.result()["status"], "stuck");
    assert!(
        play.result()["reason"]
            .as_str()
            .unwrap()
            .contains("you ended it")
    );
}

#[test]
fn the_coordinator_can_give_up_what_waits() {
    let mut play = all_limited(json!({}));
    let says = json!({"plan": "I looked myself.", "drop": ["p", "made-up"], "done": true, "answer": "It is there."});
    play.says("coordinator #2", says, 4);
    assert_eq!(play.result()["status"], "done");
    let piece = &play.result()["pieces"][0];
    assert_eq!(piece["outcome"], "skipped");
    assert!(
        piece["summary"].as_str().unwrap().contains("given up"),
        "{piece}"
    );
}

#[test]
fn a_coordinator_without_a_model_has_the_person_asked_at_once() {
    let mut play = Play::with(charter(json!({"at_once": 3})), None);
    play.plans("coordinator #1", &["p", "q"], 1);
    play.reports("@p p", 2);
    play.fails("coordinator #2", stopped(3, "auth"));
    play.fails("coordinator #2 (try 2)", stopped(4, "billing"));
    let ask = asked(&play).unwrap();
    assert!(
        ask["reason"]
            .as_str()
            .unwrap()
            .contains("no model of the coordinator is open")
    );
    assert_eq!(ask.get("until_ms"), None, "nobody knows when");
    // What runs, runs on.
    assert_eq!(play.on(), [("@q q", "one")]);
    play.reports("@q q", 5);
    assert!(play.running.is_empty());
    let actions = play
        .swarm
        .answered(Decision::Rerun, ResolutionSource::Operator);
    play.take(actions);
    assert_eq!(play.on(), [("coordinator #2 (try 3)", "lead")]);
    let brief = &play.running[0].prompt;
    assert!(brief.contains("### p by @p, completed") && brief.contains("### q by @q, completed"));
}

/// A limit of a minute is no reason to call a person.
#[test]
fn a_limit_that_ends_soon_is_waited_for() {
    let mut play = Play::with(charter(json!({})), None);
    play.plans("coordinator #1", &["p", "q"], 1);
    play.fails("@p p", limited(2, 60_000));
    play.fails("@p p (try 2)", limited(3, 3 * HOUR));
    assert_eq!(asked(&play), None);
    assert!(play.on().contains(&("@q q", "one")), "{:?}", play.on());
}

/// The models are open and still nothing works: that is for the coordinator, as before.
#[test]
fn a_piece_that_failed_on_open_models_has_failed() {
    let mut play = Play::with(charter(json!({})), None);
    play.plans("coordinator #1", &["p"], 1);
    play.fails("@p p", stopped(2, "timeout"));
    play.fails("@p p (try 2)", stopped(3, "timeout"));
    let brief = &play.running("coordinator #2").prompt;
    assert!(brief.contains("### p by @p, failed"));
    assert!(!brief.contains(TOLD));
}

/// Nothing may be asked when no answer could start anything.
#[test]
fn before_a_final_turn_nobody_is_asked() {
    let mut play = all_limited(json!({"turns": 5}));
    play.says("coordinator #2", json!({"plan": "wait"}), 4);
    assert_eq!(asked(&play), None);
    let (label, _) = play.on()[0];
    assert_eq!(label, "coordinator #3");
    assert!(
        play.running[0]
            .prompt
            .contains("## This is your final turn")
    );
}

/// Another failure on a model that is closed already does not make that better or worse.
#[test]
fn a_limit_and_a_sign_in_close_a_model_each_for_itself() {
    let pieces = |play: &mut Play| play.plans("coordinator #1", &["p", "q"], 1);
    // A limit that ends does not repair the sign-in.
    let mut play = Play::with(charter(json!({"at_once": 3})), None);
    pieces(&mut play);
    play.fails("@p p", limited(2, HOUR));
    play.fails("@q q", stopped(3, "auth"));
    play.reports("@p p (try 2)", 2 * HOUR);
    assert!(play.swarm.waits_for_a_person());
    // And a limit does not repair the account.
    let ladder = json!([[route("one", "a"), route("four", "a"), route("two", "b")]]);
    let role = json!({"tools": ["file"], "ladder": ladder});
    let same = Charter::parse(&json!({
        "charter": {"goal": "g", "criteria": ["c"]}, "roles": {"coordinator": role, "worker": role},
        "budget": {"at_once": 3},
    }))
    .unwrap();
    let mut play = Play::with(same, None);
    pieces(&mut play);
    play.fails("@p p", stopped(2, "billing"));
    play.fails("@q q", limited(3, HOUR));
    assert!(
        play.on().contains(&("@q q (try 2)", "two")),
        "{:?}",
        play.on()
    );
}

/// Long pieces in a full queue are given back again and again. That is no failure. But a queue that
/// never agrees with the swarm has to come to an end too.
#[test]
fn a_piece_that_was_only_given_back_has_many_more_tries() {
    let mut play = Play::with(charter(json!({})), None);
    play.plans("coordinator #1", &["p"], 1);
    let mut tries = 0;
    while play.on()[0].0.starts_with("@p p") {
        tries += 1;
        let end = TurnEnd {
            given_back: true,
            unpaid: true,
            ..limited(tries * HOUR, tries * HOUR + 1)
        };
        let label = play.on()[0].0.to_owned();
        play.fails(&label, end);
        if play.running.is_empty() {
            play.passes(play.swarm.opens_at().unwrap());
        }
    }
    assert_eq!(tries, 501);
}

const MINUTE: i64 = 60_000;

/// The coordinator took longer than the limit lasts. What a limit stopped has not failed there.
#[test]
fn a_piece_that_waits_starts_on_the_model_that_opened() {
    let mut play = Play::with(charter(json!({})), None);
    play.plans("coordinator #1", &["p"], 1);
    play.fails("@p p", stopped(2, "auth"));
    play.fails("@p p (try 2)", limited(3, 10 * MINUTE));
    play.says("coordinator #2", json!({"plan": "wait"}), 15 * MINUTE);
    assert_eq!(play.on(), [("@p p (try 3)", "two")]);
}

/// The first opened just before the second closed.
#[test]
fn a_model_whose_limit_is_over_is_used_again_by_the_same_piece() {
    let mut play = Play::with(charter(json!({})), None);
    play.plans("coordinator #1", &["p"], 1);
    play.fails("@p p", limited(2, HOUR));
    play.fails("@p p (try 2)", limited(HOUR + 1, 6 * HOUR));
    assert_eq!(play.on(), [("@p p (try 3)", "one")]);
}

/// Silently means without a turn of the coordinator and without a person, for both roles.
#[test]
fn work_that_failed_on_every_model_waits_silently_for_a_short_limit() {
    let mut play = Play::with(charter(json!({})), None);
    play.plans("coordinator #1", &["p"], 1);
    play.fails("@p p", limited(2, MINUTE + 5));
    play.fails("@p p (try 2)", limited(3, 3 * HOUR));
    assert_eq!((play.on(), asked(&play)), (vec![], None));
    assert_eq!(play.swarm.opens_at(), Some(MINUTE + 5));
    play.passes(MINUTE + 5);
    assert_eq!(play.on(), [("@p p (try 3)", "one")]);
    play.reports("@p p (try 3)", 2 * MINUTE);
    play.fails("coordinator #2", limited(2 * MINUTE, 4 * MINUTE));
    play.fails("coordinator #2 (try 2)", limited(2 * MINUTE, 5 * MINUTE));
    assert_eq!((play.on(), asked(&play)), (vec![], None));
    play.passes(4 * MINUTE);
    assert_eq!(play.on(), [("coordinator #2 (try 3)", "lead")]);
}

/// A clock that is ahead makes every limit look over. That must not become a hot loop.
#[test]
fn a_limit_that_looks_over_still_holds_for_a_minute() {
    let mut play = Play::with(charter(json!({})), None);
    play.plans("coordinator #1", &["p"], 1);
    play.fails("@p p", limited(HOUR, 1));
    play.fails("@p p (try 2)", limited(HOUR, 2));
    assert_eq!(play.swarm.opens_at(), Some(HOUR + MINUTE));
}

/// A limit of one model and the sign-in of its provider: the question names what lasts longer.
#[test]
fn the_question_names_the_reason_that_holds_longest() {
    let role = |routes: Value| json!({"tools": ["file"], "ladder": [routes]});
    let charter = Charter::parse(&json!({
        "charter": {"goal": "g", "criteria": ["c"]},
        "roles": {
            "coordinator": role(json!([route("lead", "x")])),
            "worker": role(json!([route("one", "a"), route("four", "a"), route("two", "b")])),
        },
    }))
    .unwrap();
    let mut play = Play::with(charter, None);
    play.plans("coordinator #1", &["p"], 1);
    play.fails("@p p", limited(2, HOUR));
    play.fails("@p p (try 2)", stopped(3, "auth"));
    play.fails("@p p (try 3)", limited(4, 9 * HOUR));
    play.says("coordinator #2", json!({"plan": "wait"}), 5);
    let ask = asked(&play).unwrap();
    assert_eq!(ask["until_ms"], 9 * HOUR);
    let reason = ask["reason"].as_str().unwrap();
    assert!(
        reason.contains("one on a, effort high: its sign-in does not work"),
        "{reason}"
    );
}

/// Somebody signed in for the workers. The coordinator waits for a limit, and that is not over.
#[test]
fn a_resume_reopens_only_what_the_question_is_about() {
    let mut play = Play::with(charter(json!({"at_once": 1})), None);
    play.plans("coordinator #1", &["p"], 1);
    play.fails("@p p", stopped(2, "auth"));
    play.reports("@p p (try 2)", 3);
    play.fails("coordinator #2", limited(4, 5 * HOUR));
    play.fails("coordinator #2 (try 2)", limited(5, 6 * HOUR));
    play.swarm.resumed();
    assert_eq!(asked(&play).unwrap()["until_ms"], 5 * HOUR);
}

/// A resume opens a model while everybody waits for a limit of minutes. Nothing else will tell.
#[test]
fn a_resume_starts_what_waits() {
    let mut play = Play::with(charter(json!({})), None);
    play.fails("coordinator #1", limited(2, 4 * MINUTE));
    play.fails("coordinator #1 (try 2)", stopped(3, "auth"));
    assert_eq!((play.on(), asked(&play)), (vec![], None));
    let actions = play.swarm.resumed();
    play.take(actions);
    assert_eq!(play.on(), [("coordinator #1 (try 3)", "deputy")]);
}

/// The coordinator was about to hear that the workers have no model, and can do so in minutes.
#[test]
fn nobody_is_asked_for_the_workers_while_the_coordinator_can_go_on_soon() {
    let mut play = all_limited(json!({}));
    play.fails("coordinator #2", limited(4, 2 * MINUTE));
    play.fails("coordinator #2 (try 2)", limited(5, 3 * MINUTE));
    assert_eq!((play.on(), asked(&play)), (vec![], None));
    assert_eq!(play.swarm.opens_at(), Some(2 * MINUTE));
    play.passes(2 * MINUTE);
    assert_eq!(play.on(), [("coordinator #2 (try 3)", "lead")]);
    assert!(play.running[0].prompt.contains(TOLD));
}

/// To go on without a model would only lead to the next question.
#[test]
fn a_stalled_swarm_without_a_model_asks_for_the_model() {
    let mut play = Play::with(charter(json!({"stall": 1})), None);
    play.plans("coordinator #1", &["p"], 1);
    play.reports("@p p", 2);
    play.plans("coordinator #2", &["q"], 3);
    if let Some(ask) = asked(&play) {
        assert_eq!(ask["cause"], "stalled");
        let source = ResolutionSource::Operator;
        let actions = play.swarm.answered(Decision::Rerun, source);
        play.take(actions);
    }
    play.fails("@q q", stopped(4, "auth"));
    play.fails("@q q (try 2)", stopped(5, "billing"));
    play.plans("coordinator #3", &["r"], 6);
    assert_eq!(asked(&play).unwrap()["cause"], "no_route");
}

/// The other role has fallbacks, so the end of the limit is known. That is no second try for this one.
#[test]
fn a_role_with_one_model_is_not_tried_again() {
    let role = |routes: Value| json!({"tools": ["file"], "ladder": [routes]});
    let charter = Charter::parse(&json!({
        "charter": {"goal": "g", "criteria": ["c"]},
        "roles": {
            "coordinator": role(json!([route("lead", "x"), route("deputy", "y")])),
            "worker": role(json!([route("one", "a")])),
        },
    }))
    .unwrap();
    let mut play = Play::with(charter, None);
    play.plans("coordinator #1", &["p"], 1);
    play.fails("@p p", limited(2, 2 * MINUTE));
    assert_eq!(play.on(), [("coordinator #2", "lead")]);
    assert!(play.running[0].prompt.contains("### p by @p, failed"));
}

/// The coordinator has no model, and the workers do.
#[test]
fn pieces_with_an_open_model_start_while_the_coordinator_waits() {
    let mut play = Play::with(charter(json!({"at_once": 2})), None);
    play.plans("coordinator #1", &["p", "q", "r"], 1);
    play.reports("@p p", 2);
    play.fails("coordinator #2", limited(3, 5 * HOUR));
    play.fails("coordinator #2 (try 2)", limited(4, 6 * HOUR));
    let ask = asked(&play).unwrap();
    assert_eq!(ask["held"], json!([]), "no piece waits for the answer");
    assert_eq!(play.on(), [("@q q", "one"), ("@r r", "one")]);
    play.reports("@q q", 5);
    play.reports("@r r", 6);
    assert_eq!(asked(&play).unwrap(), ask, "it is asked once");
    let actions = play.swarm.answered(Decision::Rerun, reopened());
    play.take(actions);
    assert_eq!(play.on(), [("coordinator #2 (try 3)", "lead")]);
}

#[test]
fn work_that_waits_for_a_time_leaves_its_seat_to_others() {
    let mut play = Play::with(charter(json!({"at_once": 1})), None);
    play.plans("coordinator #1", &["p", "q"], 1);
    play.fails("@p p", limited(2, 4 * MINUTE));
    play.fails("@p p (try 2)", stopped(3, "timeout"));
    assert_eq!(play.on(), [("@q q", "two")]);
}

/// Every role lists `one`, `two` and `three`.
fn shared() -> Play {
    let routes = json!([route("one", "a"), route("two", "b"), route("three", "c")]);
    let role = json!({"tools": ["file"], "ladder": [routes]});
    let charter = json!({
        "charter": {"goal": "g", "criteria": ["c"]},
        "roles": {"coordinator": role, "worker": role},
        "budget": {"at_once": 3},
    });
    let mut play = Play::with(Charter::parse(&charter).unwrap(), None);
    play.plans("coordinator #1", &["p", "q"], 1);
    play.fails("@p p", stopped(2, "auth"));
    play.reports("@q q", 3);
    play
}

/// `two` stopped the coordinator without an end, and a worker hears that it is a minute.
#[test]
fn an_end_that_is_known_later_counts_for_everybody() {
    let mut play = shared();
    play.fails("coordinator #2", stopped(4, "rate_limit"));
    play.fails("@p p (try 2)", limited(5, MINUTE));
    play.fails("coordinator #2 (try 2)", stopped(6, "auth"));
    assert_eq!(asked(&play), None);
}

/// The same, and the limit is over when the last other model closes.
#[test]
fn a_model_that_opened_takes_work_that_it_stopped_without_an_end() {
    let mut play = shared();
    play.fails("@p p (try 2)", stopped(4, "rate_limit"));
    play.fails("coordinator #2", limited(5, MINUTE));
    play.says("coordinator #2 (try 2)", json!({"plan": "wait"}), 6);
    play.fails("@p p (try 3)", stopped(HOUR, "auth"));
    assert_eq!(play.on(), [("@p p (try 4)", "two")]);
}

/// A journal of a version in between. It cannot be gone on with, but it can be read.
#[test]
fn an_older_turn_can_be_read() {
    let turn = json!({"swarm": 1, "session": 2, "member": "@p", "piece": "p", "spare": "moves", "from_ms": 5});
    let turn: talaria_workflow::swarm::SwarmTurn = serde_json::from_value(turn).unwrap();
    assert_eq!(turn.member, "@p");
}

// On the real journal.

fn script() -> String {
    let ladder = |a: &str, b: &str| {
        format!(
            "[[{{model: '{a}', provider: '{a}', effort: 'high'}}, {{model: '{b}', provider: '{b}', effort: 'high'}}]]"
        )
    };
    source(&format!(
        "return await swarm({{charter: {{goal: 'Find it.', criteria: ['It is named.']}},
          roles: {{coordinator: {{tools: ['file'], ladder: {}}}, worker: {{tools: ['file'], ladder: {}}}}}}})",
        ladder("lead", "deputy"),
        ladder("one", "two")
    ))
}
/// Both models stop the piece with this code. Whoever tries again has an answer.
fn answers(failure: &str, resets_at: Option<f64>) -> Vec<ScriptRule> {
    let stops = |label: &str| {
        let mut rule = rule(label, "it stopped", 0, None);
        rule.outcome = FakeOutcome::Failed;
        rule.meta = json!({"failure_reason": failure});
        if let Some(at) = resets_at {
            rule.meta["failure_resets_at"] = json!(at);
        }
        rule
    };
    vec![
        rule("coordinator #1", &plan(&[piece("p", "@p", &[])]), 0, None),
        stops("@p p"),
        stops("@p p (try 2)"),
        rule("coordinator #2", &plan(&[]), 0, None),
        rule("@p p (try 3)", &found("There."), 0, None),
        rule("coordinator #3", &done("It is there."), 0, None),
    ]
}
fn finishes(harness: &Harness) -> Vec<Value> {
    let records = harness.records().into_iter();
    let records = records.filter(|line| matches!(line.record, Record::HostFinished { .. }));
    records.map(|line| json!(line)).collect()
}

/// Nobody has to be there when a limit ends. A run that is killed at any line comes to the same.
#[tokio::test(start_paused = true)]
async fn a_swarm_goes_on_by_itself_when_a_limit_ends() {
    let script = script();
    let rules = || answers("rate_limit", Some(seconds() + 3_600.0));
    let whole = swarm_run(&script, rules());
    let ran = whole.run_with(&script, Purse).await;
    assert_eq!(result(ran.outcome)["status"], "done");
    let finished = finishes(&whole);
    assert_eq!(finished.len(), 1);
    assert_eq!(
        (&finished[0]["resolution"], &finished[0]["source"]),
        (&json!("rerun"), &json!("reopened"))
    );
    let kinds = |harness: &Harness| -> Vec<Value> {
        let lines = posts(harness).into_iter();
        lines
            .map(|line| json!([line["type"], line["by"], line["piece"]]))
            .collect()
    };
    let wanted = kinds(&whole);
    assert!(!wanted.iter().any(|line| line[1] == "you"), "{wanted:?}");
    for kill in 1..whole.records().len() {
        let harness = swarm_run(&script, rules());
        if drive(&harness, &script, kill).await.is_none() {
            let ran = harness.run_with(&script, Purse).await;
            assert_eq!(result(ran.outcome)["status"], "done", "{kill}");
        }
        assert_eq!(kinds(&harness), wanted, "{kill}");
        assert_eq!(finishes(&harness).len(), 1, "{kill}");
        let calls = models(&harness).into_iter();
        let mut often: BTreeMap<_, u32> = BTreeMap::new();
        calls.for_each(|call| *often.entry(call).or_default() += 1);
        assert!(often.values().all(|n| *n == 1), "{kill}: {often:?}");
    }
}

/// The person signs in and resumes the run. That is the answer.
#[tokio::test(start_paused = true)]
async fn a_resume_after_a_sign_in_needs_no_answer() {
    let script = script();
    let harness = swarm_run(&script, answers("auth", None));
    let gateway = harness.gateway.clone();
    let ended = Until::Ended("coordinator #2", 1);
    let killed = drive_until(&harness, &script, ended, gateway, Purse);
    assert!(killed.await.is_none());
    let ran = harness.run_with(&script, Purse).await;
    assert_eq!(result(ran.outcome)["status"], "done");
    assert_eq!(
        models(&harness)
            .iter()
            .filter(|(label, _)| label == "@p p (try 3)")
            .count(),
        1
    );
}

/// `--on-unknown fail` is for what nobody can wait for. A limit ends by itself.
#[tokio::test(start_paused = true)]
async fn a_run_that_never_asks_waits_for_a_limit_and_ends_without_one() {
    let script = script();
    for (failure, resets_at, status) in [
        ("rate_limit", Some(seconds() + 3_600.0), "done"),
        ("auth", None, "stuck"),
    ] {
        let never_asks = NewManifest {
            on_unknown: OnUnknown::Fail,
            ..manifest()
        };
        let mut harness = Harness::new_with(&script, never_asks);
        harness.gateway = FakeGateway::new().with_script(answers(failure, resets_at));
        let ran = harness.run_with(&script, Purse).await;
        assert_eq!(result(ran.outcome)["status"], status, "{failure}");
    }
}

/// Also when the swarm would go on by itself in an hour: the person who answers first wins. This
/// runs on the real clock, because the paused one would be there before the person.
#[tokio::test]
async fn a_person_answers_through_the_journal() {
    let script = script();
    for (failure, resets_at) in [("auth", None), ("rate_limit", Some(seconds() + 3_600.0))] {
        let harness = swarm_run(&script, answers(failure, resets_at));
        let question = || {
            let mut records = harness.records().into_iter();
            records.find_map(|line| match line.record {
                Record::HostStarted { key, .. } => Some(key),
                _ => None,
            })
        };
        let answers = async {
            until_recorded(&harness.dir, || question().is_some()).await;
            let key = question().unwrap();
            let dir = &harness.dir;
            dir.request_resolution(&key, 0, 0, Resolution::Rerun)
                .unwrap();
        };
        let ran = beside(answers, harness.run_with(&script, Purse)).await;
        assert!(matches!(&ran.outcome, RunOutcome::Completed { .. }));
        let finished = finishes(&harness);
        assert_eq!(finished.len(), 1, "{failure}");
        assert_eq!(finished[0]["source"], "operator", "{failure}");
    }
}

/// One stop of a model, with the end of its limit.
fn stops(label: &str, failure: &str, resets_at: Option<f64>) -> ScriptRule {
    let mut rule = answers(failure, resets_at).swap_remove(1);
    rule.label = Some(label.into());
    rule
}

/// `one` opens after ten minutes, while another piece works for three hours.
#[tokio::test(start_paused = true)]
async fn a_piece_starts_when_its_limit_ends_whatever_else_runs() {
    let script = script();
    let mut long = rule("@q q", &found("Long."), 0, None);
    long.duration = std::time::Duration::from_secs(3 * 3_600);
    let pieces = [piece("p", "@p", &[]), piece("q", "@q", &[])];
    let harness = swarm_run(
        &script,
        vec![
            rule("coordinator #1", &plan(&pieces), 0, None),
            stops("@p p", "rate_limit", Some(seconds() + 600.0)),
            stops("@p p (try 2)", "auth", None),
            long,
            rule("coordinator #2", &plan(&[]), 0, None),
            rule("@p p (try 3)", &found("There."), 0, None),
            rule("coordinator #3", &plan(&[]), 0, None),
            rule("coordinator #4", &done("It is there."), 0, None),
        ],
    );
    let began = tokio::time::Instant::now();
    let after = std::cell::Cell::new(None);
    let watch = async {
        let runs = || models(&harness).iter().any(|(l, _)| l == "@p p (try 3)");
        until_recorded(&harness.dir, runs).await;
        after.set(Some(began.elapsed().as_secs()));
    };
    let ran = beside(watch, harness.run_with(&script, Purse)).await;
    assert_eq!(result(ran.outcome)["status"], "done");
    assert!(after.get().unwrap() < 1_200, "{after:?}");
    assert!(finishes(&harness).is_empty(), "nobody was asked");
}

/// The answer is there before the limit ends, and nobody has looked at it yet.
#[tokio::test(start_paused = true)]
async fn an_answer_in_the_last_second_counts() {
    let script = script();
    let (mut in_time, mut lost) = (0, Vec::new());
    for before in [950, 800, 650, 500, 350, 200] {
        let end = seconds() + 3_600.0;
        let harness = swarm_run(&script, answers("rate_limit", Some(end)));
        let key = || {
            harness
                .records()
                .into_iter()
                .find_map(|line| match line.record {
                    Record::HostStarted { key, .. } => Some(key),
                    _ => None,
                })
        };
        let given = std::cell::Cell::new(false);
        let answers = async {
            until_recorded(&harness.dir, || key().is_some()).await;
            let left = std::time::Duration::from_secs_f64(end - seconds());
            tokio::time::sleep(left - std::time::Duration::from_millis(before)).await;
            let is_open = finishes(&harness).is_empty();
            let key = key().unwrap();
            let taken = harness.dir.request_resolution(&key, 0, 0, Resolution::Fail);
            given.set(is_open && taken.is_ok());
        };
        let ran = beside(answers, harness.run_with(&script, Purse)).await;
        assert!(matches!(ran.outcome, RunOutcome::Completed { .. }));
        in_time += u32::from(given.get());
        if given.get() && finishes(&harness)[0]["source"] != "operator" {
            lost.push(before);
        }
    }
    assert!(
        in_time > 0 && lost.is_empty(),
        "{in_time} in time, lost {lost:?}"
    );
}

/// Two short limits in a row, killed at any line. No turn is started twice and nobody is asked.
#[tokio::test(start_paused = true)]
async fn a_silent_wait_can_be_killed_at_any_line() {
    let script = script();
    let rules = || {
        let start = seconds();
        vec![
            rule("coordinator #1", &plan(&[piece("p", "@p", &[])]), 0, None),
            stops("@p p", "rate_limit", Some(start + 200.0)),
            stops("@p p (try 2)", "rate_limit", Some(start + 100.0)),
            rule("@p p (try 3)", &found("There."), 0, None),
            stops("coordinator #2", "rate_limit", Some(start + 250.0)),
            stops("coordinator #2 (try 2)", "server_error", None),
            rule("coordinator #2 (try 3)", &done("It is there."), 0, None),
        ]
    };
    let whole = swarm_run(&script, rules());
    let end = result(whole.run_with(&script, Purse).await.outcome);
    assert_eq!(end["status"], "done");
    let wanted = models(&whole);
    for kill in 1..whole.records().len() {
        let harness = swarm_run(&script, rules());
        let outcome = match drive(&harness, &script, kill).await {
            Some(outcome) => outcome,
            None => harness.run_with(&script, Purse).await.outcome,
        };
        assert_eq!(result(outcome), end, "{kill}");
        assert_eq!(models(&harness), wanted, "{kill}");
        assert!(finishes(&harness).is_empty(), "{kill}");
    }
}

/// The question that waits for an answer, by the lines of the run.
fn is_asked(harness: &Harness) -> bool {
    let mut question = talaria_workflow::journal::OpenQuestion::default();
    let records = harness.records();
    records.iter().for_each(|line| question.apply(&line.record));
    question.get().is_some()
}

/// The person stops the only piece that waits for an answer. The question goes with it, the
/// coordinator hears of the stop, and a run that is killed at any line from there on asks nobody.
#[tokio::test]
async fn a_question_goes_with_the_piece_it_is_about() {
    let script = script();
    let rules = || {
        let mut rules = answers("auth", None);
        // Nobody works on it again.
        rules.remove(4);
        rules
    };
    let stopped_run = async |kill: Option<usize>| {
        let harness = swarm_run(&script, rules());
        let stops = async {
            until_recorded(&harness.dir, || is_asked(&harness)).await;
            // The turn before the question can be written a moment after it.
            until_recorded(&harness.dir, || {
                posts(&harness).iter().any(|line| line["type"] == "asked")
            })
            .await;
            stop_piece(harness.dir.path(), "p").unwrap();
        };
        let outcome = match kill {
            None => Some(
                beside(stops, harness.run_with(&script, Purse))
                    .await
                    .outcome,
            ),
            Some(lines) => beside(stops, drive(&harness, &script, lines)).await,
        };
        (harness, outcome)
    };
    let (whole, outcome) = stopped_run(None).await;
    let ends_well = |harness: &Harness, outcome: RunOutcome| {
        let result = result(outcome);
        assert_eq!(result["status"], "done", "{result}");
        assert_eq!(result["pieces"][0]["outcome"], "stopped");
        assert!(!is_asked(harness) && finishes(harness).is_empty());
        let lines = posts(harness);
        let count = |kind: &str| lines.iter().filter(|line| line["type"] == kind).count();
        assert_eq!(
            (count("asked"), count("withdrawn"), count("stop")),
            (1, 1, 1)
        );
        // The closed models were not tried again.
        assert_eq!(models(harness).len(), 5);
    };
    ends_well(&whole, outcome.unwrap());
    let records = whole.records();
    let stop = records.iter().position(|line| {
        matches!(&line.record, Record::Engine { event: Some(EngineEvent::SwarmStop { withdraws, .. }), .. } if withdraws.is_some())
    });
    for kill in stop.expect("the stop is on record") + 1..records.len() {
        let (harness, outcome) = stopped_run(Some(kill)).await;
        let outcome = match outcome {
            Some(outcome) => outcome,
            None => {
                assert!(!is_asked(&harness), "{kill}");
                harness.run_with(&script, Purse).await.outcome
            }
        };
        ends_well(&harness, outcome);
    }
}

/// The person answers and stops at the same moment. Whoever is first counts, and the run ends.
#[tokio::test]
async fn an_answer_beside_a_stop_does_no_harm() {
    let script = script();
    for answer in [Resolution::Rerun, Resolution::Fail].repeat(8) {
        let harness = swarm_run(&script, answers("auth", None));
        let both = async {
            until_recorded(&harness.dir, || is_asked(&harness)).await;
            until_recorded(&harness.dir, || {
                posts(&harness).iter().any(|line| line["type"] == "asked")
            })
            .await;
            let key = harness
                .records()
                .into_iter()
                .find_map(|line| match line.record {
                    Record::HostStarted { key, .. } => Some(key),
                    _ => None,
                });
            stop_piece(harness.dir.path(), "p").unwrap();
            harness
                .dir
                .request_resolution(&key.unwrap(), 0, 0, answer)
                .unwrap();
        };
        let ran = beside(both, harness.run_with(&script, Purse)).await;
        assert!(
            matches!(&ran.outcome, RunOutcome::Completed { .. }),
            "{:?}",
            ran.outcome
        );
        assert!(!is_asked(&harness));
    }
}

// With the real queue.

/// The queue knows from the catalogue that the last model is limited. The swarm has to hear of it,
/// or the turn lies there and nobody knows why.
#[tokio::test]
async fn a_limit_that_only_the_queue_knows_is_told() {
    for (ends_in, wait) in [(Some(3_600.0), true), (None, false)] {
        let script = script().replace("'one', provider: 'one'", "'one', provider: 'a'");
        let script = script.replace("'two', provider: 'two'", "'two', provider: 'b'");
        // The coordinator's models are of no provider that the queue has a limit for.
        let mut rules = answers("auth", None);
        rules[1].model = Some("one".into());
        let harness = swarm_run(&script, rules);
        let mut data = catalogue([None, ends_in.map(|at| seconds() + at)]);
        if ends_in.is_none() {
            data["providers"][1]["limit"] = json!({"scope": "account"});
        }
        let providers = data["providers"].as_array_mut().unwrap();
        for name in ["lead", "deputy"] {
            providers
                .push(json!({"slug": name, "name": name, "authenticated": true, "models": [name]}));
        }
        let queue = queue(&harness, data, 60).await;
        let asked = until_recorded(&harness.dir, || {
            let lines = posts(&harness);
            lines.iter().any(|line| line["cause"] == "no_route")
        });
        let ran = tokio::time::timeout(std::time::Duration::from_secs(20), async {
            tokio::select! {
                () = asked => {}
                ran = harness.run_with(&script, queue) => panic!("{:?}", ran.outcome),
            }
        });
        ran.await.expect("nobody was told");
        let lines = posts(&harness);
        let ask = lines
            .iter()
            .find(|line| line["cause"] == "no_route")
            .unwrap();
        assert_eq!(ask["until_ms"].is_i64(), wait, "{ask}");
        assert!(
            models(&harness)
                .iter()
                .any(|(label, _)| label == "coordinator #2")
        );
    }
}
