#![cfg(feature = "fake-gateway")]
//! What a swarm may still spend: what its coordinator is told, the final turn that a part of the
//! budget is kept for, and a resume with a larger budget.
use super::{swarm_budget::Meter, swarm_journal::*};
use crate::support::harness::*;
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};
use talaria_workflow::{
    engine::{AgentOutcome, AgentRequest, BudgetSnapshot, CallId, EngineEvent, RunOutcome},
    journal::{AdmissionGate, GateDecision, GateReason, Record, ResolvedLaunch},
    swarm::{
        SwarmOutcome,
        board::Post,
        charter::Charter,
        state::{Action, Closed, Swarm},
    },
};

fn charter(budget: Value) -> Charter {
    let role = json!({"tools": ["file"], "ladder": [["any"]]});
    Charter::parse(&json!({
        "charter": {"goal": "Find it.", "criteria": ["It is named."]},
        "roles": {"coordinator": role, "worker": role},
        "budget": budget,
    }))
    .unwrap()
}
fn tokens(total: u64, spent: u64) -> BudgetSnapshot {
    BudgetSnapshot {
        tokens_total: Some(total),
        tokens_spent: spent,
        ..BudgetSnapshot::default()
    }
}
fn says(value: Value) -> AgentOutcome {
    AgentOutcome::Completed(value)
}
fn hands_out(ids: &[&str]) -> AgentOutcome {
    let pieces: Vec<Value> = ids
        .iter()
        .map(|id| piece(id, &format!("@{id}"), &[]))
        .collect();
    says(json!({"plan": "Look.", "pieces": pieces}))
}
fn reports() -> AgentOutcome {
    says(json!({"summary": "Nothing here.", "not_done": []}))
}
fn starts(actions: &[Action]) -> Vec<&AgentRequest> {
    let mut requests = Vec::new();
    for action in actions {
        if let Action::Start(request) = action {
            requests.push(request.as_ref());
        }
    }
    requests
}
fn labels(actions: &[Action]) -> Vec<&str> {
    let requests = starts(actions).into_iter();
    requests.map(|request| request.label.as_str()).collect()
}
fn closed(actions: &[Action]) -> Option<&Closed> {
    actions.iter().find_map(|action| match action {
        Action::Close(closed) => Some(closed),
        _ => None,
    })
}
/// A turn ends, and the budget reads this by then.
fn ends(swarm: &mut Swarm, turn: u32, spent: BudgetSnapshot, says: &AgentOutcome) -> Vec<Action> {
    swarm.read_budget(Some(spent));
    swarm.update(turn, says)
}

#[test]
fn the_coordinator_is_told_what_is_left() {
    let left = Some(tokens(2_000_000, 100_000));
    let (mut swarm, first) = Swarm::open_with(1, vec![], charter(json!({"turns": 40})), left);
    let brief = &starts(&first)[0].prompt;
    for line in [
        "Coordinator turn 1. Turns left, yours included: 40 of 40.",
        // 15% of what was left when it opened.
        "Tokens left: 1900000 of 2000000; the last 285000 are for your final turn.",
    ] {
        assert!(brief.lines().any(|l| l == line), "{line}\n{brief}");
    }
    assert!(!brief.contains("At that rate"), "nobody knows a rate yet");
    ends(
        &mut swarm,
        1,
        tokens(2_000_000, 200_000),
        &hands_out(&["a"]),
    );
    let actions = ends(&mut swarm, 2, tokens(2_000_000, 500_000), &reports());
    let brief = &starts(&actions)[0].prompt;
    for line in [
        "Coordinator turn 2. Turns left, yours included: 38 of 40.",
        "Tokens left: 1500000 of 2000000; the last 285000 are for your final turn.",
        "A turn has used about 200000 tokens so far.",
        "At that rate there is room for about 6 more turns before the final one, yours included. Plan the work to fit.",
    ] {
        assert!(brief.lines().any(|l| l == line), "{line}\n{brief}");
    }
}

/// The same for a budget in money, and the smaller of the two decides.
#[test]
fn a_budget_in_money_is_told_and_held_back_too() {
    let budget = |money_spent| BudgetSnapshot {
        money_total: Some(10.0),
        money_spent,
        ..tokens(1_000_000, 1000)
    };
    let (mut swarm, _) = Swarm::open_with(1, vec![], charter(json!({})), Some(budget(0.0)));
    ends(&mut swarm, 1, budget(2.0), &hands_out(&["a", "b"]));
    let actions = ends(&mut swarm, 2, budget(6.0), &reports());
    let brief = &starts(&actions)[0].prompt;
    assert!(brief.contains("Money left: $4.00 of $10.00; the last $1.50 are for your final turn."));
    assert!(brief.contains("room for about 1 more turns"), "{brief}");
    let actions = ends(&mut swarm, 3, budget(8.6), &reports());
    assert!(starts(&actions).is_empty(), "the coordinator still works");
    let actions = ends(&mut swarm, 4, budget(8.7), &hands_out(&["c"]));
    assert_eq!(labels(&actions), ["coordinator #3"]);
    ends(
        &mut swarm,
        5,
        budget(9.0),
        &says(json!({"answer": "Half of it."})),
    );
    let reason = swarm.paused().unwrap();
    assert!(
        reason.starts_with("money budget exhausted (spent 9 of 10;"),
        "{reason}"
    );
}

/// Once only the held-back part is left, nothing new starts. What runs is waited for, and then the
/// coordinator gets its final turn.
#[test]
fn the_held_back_share_is_left_for_the_final_turn() {
    let left = |spent| tokens(1000, spent);
    let (mut swarm, _) = Swarm::open_with(1, vec![], charter(json!({})), Some(left(0)));
    ends(
        &mut swarm,
        1,
        left(100),
        &hands_out(&["a", "b", "c", "d", "e"]),
    );
    let actions = ends(&mut swarm, 2, left(849), &reports());
    assert_eq!(labels(&actions), ["coordinator #2"], "one below the mark");
    for turn in [3, 4] {
        let actions = ends(&mut swarm, turn, left(850), &reports());
        assert!(
            labels(&actions).is_empty(),
            "{turn}: {:?}",
            labels(&actions)
        );
    }
    let actions = ends(&mut swarm, 6, left(860), &hands_out(&["f"]));
    assert!(labels(&actions).is_empty());
    let actions = ends(&mut swarm, 5, left(870), &reports());
    assert_eq!(labels(&actions), ["coordinator #3"]);
    let brief = &starts(&actions)[0].prompt;
    assert!(brief.contains("## This is your final turn\nIt is the final one because what is left of the budget was kept for it."), "{brief}");
    assert!(swarm.paused().is_none());

    // A reply that would be refused in any other turn: a piece, an open question and no `done`.
    let reply = json!({"plan": "Out of budget.", "answer": "It is a or f.", "pieces": [piece("g", "@g", &[])],
        "questions": [{"id": "q1", "text": "Is it f?", "open": true}]});
    let actions = ends(&mut swarm, 7, left(900), &says(reply));
    assert!(starts(&actions).is_empty() && closed(&actions).is_none());
    assert!(
        matches!(&actions[0], Action::Post { post: Post::Planned { answer: Some(a), refused: None, .. }, .. } if a == "It is a or f."),
        "{actions:?}"
    );
    let reason = swarm.paused().unwrap().to_owned();
    assert_eq!(
        reason,
        "token budget exhausted (spent 900 of 1000; the rest is kept for the final answer)"
    );
    let so_far = swarm.so_far(&reason);
    assert_eq!(so_far["status"], "paused");
    assert_eq!(so_far["answer"], "It is a or f.");
    assert_eq!(so_far["questions"][0]["open"], true);

    // Any budget above what was spent leaves room for work.
    assert!(swarm.has_other_budget(&tokens(1100, 900)));
    let actions = swarm.change_budget(tokens(1100, 900));
    assert_eq!(labels(&actions), ["coordinator #4", "@e e", "@f f"]);
    assert!(swarm.paused().is_none());
    let brief = &starts(&actions)[0].prompt;
    for part in [
        "Tokens left: 200 of 1100; the last 30 are for your final turn.",
        "The person changed the budget to these numbers.",
        "## Your answer when the budget was used up\n> It is a or f.",
    ] {
        assert!(brief.contains(part), "{part}\n{brief}");
    }
    assert!(!brief.contains("final turn\nIt is the final one"));
}

/// A final turn that can say done ends the swarm like any other.
#[test]
fn a_final_turn_can_finish_the_work() {
    for (budget, last) in [(json!({"turns": 3}), 100), (json!({}), 900)] {
        let left = |spent| tokens(1000, spent);
        let (mut swarm, _) = Swarm::open_with(1, vec![], charter(budget), Some(left(0)));
        ends(&mut swarm, 1, left(50), &hands_out(&["a"]));
        let actions = ends(&mut swarm, 2, left(last), &reports());
        assert!(
            starts(&actions)[0]
                .prompt
                .contains("## This is your final turn")
        );
        let done = says(json!({"done": true, "answer": "It is a."}));
        let actions = ends(&mut swarm, 3, left(last), &done);
        let closed = closed(&actions).unwrap();
        assert_eq!(closed.outcome, SwarmOutcome::Done);
        assert_eq!(closed.result["answer"], "It is a.");
    }
}

/// Out of turns: the swarm is stuck, and what it found is in the result all the same.
#[test]
fn a_swarm_without_turns_still_gives_its_answer_so_far() {
    for (reply, answer, reason) in [
        (
            says(
                json!({"answer": "Not in a.", "questions": [{"id": "q", "text": "Where?", "open": true}]}),
            ),
            "Not in a.",
            "the swarm used all of its 3 turns before the work was done; the answer says how far it got",
        ),
        (
            says(
                json!({"done": true, "answer": "Not in a.", "questions": [{"id": "?!", "text": "Where?", "open": true}]}),
            ),
            "Not in a.",
            "the swarm used all of its 3 turns before the work was done; the answer says how far it got",
        ),
        (
            says(json!("hm")),
            "",
            "the swarm used all of its 3 turns without an answer",
        ),
        (
            AgentOutcome::Skipped,
            "",
            "the swarm used all of its 3 turns without an answer",
        ),
    ] {
        let (mut swarm, _) = Swarm::open(1, vec![], charter(json!({"turns": 3})));
        swarm.update(1, &hands_out(&["a"]));
        swarm.update(2, &reports());
        let actions = swarm.update(3, &reply);
        let closed = closed(&actions).unwrap();
        assert_eq!(closed.outcome, SwarmOutcome::Stuck, "{reply:?}");
        assert_eq!(closed.reason, reason, "{reply:?}");
        assert_eq!(closed.result["answer"], answer, "{reply:?}");
    }
}

/// No part held back: work goes on until the budget itself stops it, and nothing more is started
/// for an answer.
#[test]
fn a_budget_that_is_gone_starts_no_final_turn() {
    for share in [0.0, 0.15] {
        let left = |spent| tokens(1000, spent);
        let charter = charter(json!({"held_back": share}));
        let (mut swarm, _) = Swarm::open_with(1, vec![], charter, Some(left(0)));
        ends(&mut swarm, 1, left(100), &hands_out(&["a"]));
        let actions = ends(&mut swarm, 2, left(1001), &reports());
        assert!(starts(&actions).is_empty(), "{share}");
        assert_eq!(
            swarm.paused(),
            Some("token budget exhausted (spent 1001 of 1000)")
        );
        // Not enough still.
        assert!(starts(&swarm.change_budget(tokens(1001, 1001))).is_empty());
        assert!(swarm.paused().is_some());
        assert_eq!(
            labels(&swarm.change_budget(tokens(1002, 1001))),
            ["coordinator #2"]
        );
    }
}

/// A swarm that an older Talaria recorded has neither setting, and comes out as it did then.
#[test]
fn a_swarm_that_was_recorded_without_limits_keeps_its_rules() {
    let mut old = serde_json::to_value(charter(json!({}))).unwrap();
    for setting in ["turns", "held_back", "stall"] {
        old.as_object_mut().unwrap().remove(setting).unwrap();
    }
    let charter: Charter = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(
        serde_json::to_value(&charter).unwrap(),
        old,
        "the board shows it as it was"
    );
    let (mut swarm, _) = Swarm::open_with(1, vec![], charter, Some(tokens(1000, 0)));
    let mut worker = 1;
    let reason = loop {
        let actions = swarm.update(worker, &hands_out(&[&format!("p{worker}")]));
        if let Some(closed) = closed(&actions) {
            break closed.reason.clone();
        }
        let next = starts(&actions)
            .first()
            .map(|r| r.swarm.as_ref().unwrap().session);
        assert!(
            !starts(&actions)
                .iter()
                .any(|r| r.prompt.contains("final turn\nIt"))
        );
        worker = next.unwrap();
        if starts(&actions)[0].label.starts_with('@') {
            let actions = swarm.update(worker, &reports());
            worker = starts(&actions)[0].swarm.as_ref().unwrap().session;
        }
    };
    assert_eq!(
        reason,
        "the swarm used all of its 60 sessions without an answer"
    );
}

/// Two pieces in turn, so 400 tokens are spent when only the held-back 224 of 560 are left.
fn harness_in_turn(script: &str) -> Harness {
    let so_far =
        json!({"plan": "Out of budget.", "answer": "Not a, perhaps b.", "done": false}).to_string();
    let rules = vec![
        rule("coordinator #1", &plan(&[piece("a", "@a", &[])]), 0, None),
        rule("@a a", &found("Not a."), 0, None),
        rule("coordinator #2", &plan(&[piece("b", "@b", &[])]), 0, None),
        rule("@b b", &found("Perhaps b."), 0, None),
        rule("coordinator #3", &so_far, 0, None),
        rule("coordinator #4", &plan(&[piece("c", "@c", &[])]), 0, None),
        rule("@c c", &found("It is b."), 0, None),
        rule("coordinator #5", &done("It is b."), 0, None),
    ];
    swarm_run(script, rules)
}
/// A turn that was asked for costs once, also when a kill has it asked for again.
#[derive(Clone)]
struct Once(Meter, Arc<Mutex<HashSet<CallId>>>);
impl AdmissionGate for Once {
    fn acquire(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        reason: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        if self.1.lock().unwrap().insert(request.call_id.clone()) {
            return self.0.acquire(request, launch, reason);
        }
        Purse.acquire(request, launch, reason)
    }
    fn budget(&self) -> BudgetSnapshot {
        self.0.budget()
    }
}
async fn go(harness: &Harness, script: &str, until: Until, gate: &Once) -> Option<RunOutcome> {
    drive_until(
        harness,
        script,
        until,
        harness.gateway.clone(),
        gate.clone(),
    )
    .await
}
const WHOLE: Until = Until::Killed(usize::MAX);

/// Killed after any line, on the small budget or on the larger one, the run goes on with the same
/// turns and pays for none of them twice.
#[test]
fn a_larger_budget_goes_on_after_the_final_turn_and_pays_nothing_twice() {
    let swarm = SWARM.replace("{at_once: 3}", "{at_once: 3, held_back: 0.4}");
    let script = source(&format!("return {swarm};"));
    for small in [true, false] {
        for lines in 1.. {
            let was_killed = paused(async {
                let what = format!("killed after {lines} lines, on the small budget: {small}");
                let harness = harness_in_turn(&script);
                let gate = Once(Meter::new(560), Arc::default());
                let mut killed = false;
                if small {
                    killed = go(&harness, &script, Until::Killed(lines), &gate)
                        .await
                        .is_none();
                }
                let ended = go(&harness, &script, WHOLE, &gate).await;
                let Some(RunOutcome::Failed { error }) = ended else {
                    panic!("{what}: {ended:?}")
                };
                assert_eq!(error.name, "BudgetExhaustedError", "{what}");
                let so_far =
                    harness
                        .records()
                        .into_iter()
                        .rev()
                        .find_map(|line| match line.record {
                            Record::Engine {
                                event: Some(EngineEvent::SwarmPaused { result, .. }),
                                ..
                            } => Some(result),
                            _ => None,
                        });
                assert_eq!(so_far.unwrap()["answer"], "Not a, perhaps b.", "{what}");
                assert_eq!(asked(&harness).len(), 5, "{what}");
                let raised = Once(gate.0.raised_to(3000), gate.1.clone());
                if !small {
                    killed = go(&harness, &script, Until::Killed(lines), &raised)
                        .await
                        .is_none();
                }
                let ended = go(&harness, &script, WHOLE, &raised).await;
                let Some(RunOutcome::Completed { result }) = ended else {
                    panic!("{what}: {ended:?}")
                };
                assert_eq!(
                    (&result["status"], &result["answer"]),
                    (&json!("done"), &json!("It is b.")),
                    "{what}"
                );
                assert!(
                    asked(&harness).values().all(|times| *times == 1),
                    "{what}: {:?}",
                    asked(&harness)
                );
                let board = std::fs::read(harness.dir.path().join("board.jsonl")).unwrap();
                std::fs::remove_file(harness.dir.path().join("board.jsonl")).unwrap();
                drop(open(&harness, &script).await);
                assert_eq!(
                    std::fs::read(harness.dir.path().join("board.jsonl")).unwrap(),
                    board,
                    "{what}"
                );
                killed
            });
            if !was_killed {
                assert!(lines > 20, "{lines}");
                break;
            }
        }
    }
}

fn changes(harness: &Harness) -> Vec<Option<u64>> {
    let changed = |record| match record {
        Record::Engine {
            event: Some(EngineEvent::SwarmBudget { left, .. }),
            ..
        } => Some(left.tokens_total),
        _ => None,
    };
    let lines = harness.records().into_iter();
    lines.filter_map(|line| changed(line.record)).collect()
}

/// A resume whose budget is still too small, or that was killed at once, and then another one. Each
/// change counts once, so the final turn still comes, and the first answer is not lost.
#[test]
fn budgets_changed_one_after_another_count_once_each() {
    let swarm = SWARM.replace("{at_once: 3}", "{at_once: 3, held_back: 0.4}");
    let script = source(&format!("return {swarm};"));
    for (first, kill) in [(500, false), (2000, true), (900, true)] {
        paused(async {
            let harness = harness_in_turn(&script);
            // Nothing is ever found, so only the budget ends it.
            let small = Once(Meter::new(560), Arc::default());
            assert!(go(&harness, &script, WHOLE, &small).await.is_some());
            let lines = harness.records().len();
            let meter = Once(small.0.raised_to(first), small.1.clone());
            if kill {
                // Until the change is on disk, and no turn after it has ended.
                for more in 1.. {
                    assert!(more < 60, "the change was never written");
                    if !changes(&harness).is_empty() {
                        break;
                    }
                    let until = Until::Killed(harness.records().len() - lines + more);
                    assert!(go(&harness, &script, until, &meter).await.is_none());
                }
            } else {
                let ended = go(&harness, &script, WHOLE, &meter).await;
                assert!(
                    matches!(ended, Some(RunOutcome::Failed { .. })),
                    "{ended:?}"
                );
            }
            // 800 are left of 1300, so 320 are kept, and work ends at 980.
            let raised = Once(small.0.raised_to(1300), small.1.clone());
            let ended = go(&harness, &script, WHOLE, &raised).await;
            let what = format!("{first}, killed: {kill}");
            assert!(
                matches!(&ended, Some(RunOutcome::Completed { result }) if result["answer"] == "It is b."),
                "{what}: {ended:?}"
            );
            let mut told = changes(&harness);
            told.dedup();
            assert_eq!(told, [Some(first), Some(1300)], "{what}");
            assert!(asked(&harness).values().all(|times| *times == 1), "{what}");
            // And once more from the journal alone.
            let again = go(&harness, &script, WHOLE, &raised).await;
            assert_eq!(again, ended, "{what}");
        });
    }
}

/// The first swarm uses its last turn just as the budget runs out, and the budget is changed then.
/// That is no news for the second one.
#[test]
fn a_change_for_one_swarm_is_not_told_to_the_next() {
    let swarm = SWARM.replace("{at_once: 3}", "{at_once: 3, held_back: 0.4, turns: 5}");
    let script = source(&format!("await {swarm}; return {swarm};"));
    paused(async {
        let harness = harness_in_turn(&script);
        let small = Once(Meter::new(560), Arc::default());
        assert!(go(&harness, &script, WHOLE, &small).await.is_some());
        for (total, completes) in [(500, false), (3000, true), (3000, true), (4000, true)] {
            let gate = Once(small.0.raised_to(total), small.1.clone());
            let ended = go(&harness, &script, WHOLE, &gate).await;
            let completed = matches!(ended, Some(RunOutcome::Completed { .. }));
            assert_eq!(completed, completes, "{total}: {ended:?}");
        }
    });
}

/// The answer of a final turn stays until a newer one takes its place.
#[test]
fn an_answer_survives_a_larger_budget_that_is_used_up_too() {
    let left = |total, spent| tokens(total, spent);
    let (mut swarm, _) = Swarm::open_with(1, vec![], charter(json!({})), Some(left(1000, 0)));
    ends(&mut swarm, 1, left(1000, 900), &hands_out(&["a"]));
    ends(
        &mut swarm,
        2,
        left(1000, 950),
        &says(json!({"answer": "Half."})),
    );
    assert!(swarm.paused().is_some());
    swarm.change_budget(left(2000, 950));
    ends(&mut swarm, 3, left(2000, 960), &says(json!("hm")));
    ends(&mut swarm, 4, left(2000, 2001), &reports());
    ends(&mut swarm, 5, left(2000, 2001), &hands_out(&["b"]));
    assert!(swarm.paused().is_some());
    assert_eq!(swarm.so_far("")["answer"], "Half.");
}

/// The last of the turns and the held-back share at once: no larger budget would help.
#[test]
fn the_last_of_the_turns_is_named_before_the_budget() {
    let left = |spent| tokens(1000, spent);
    let charter = charter(json!({"turns": 3}));
    let (mut swarm, _) = Swarm::open_with(1, vec![], charter, Some(left(0)));
    ends(&mut swarm, 1, left(100), &hands_out(&["a"]));
    let actions = ends(&mut swarm, 2, left(900), &reports());
    let brief = &starts(&actions)[0].prompt;
    assert!(
        brief.contains("because no turns are left after it"),
        "{brief}"
    );
    // It has nothing to plan any more.
    assert!(!brief.contains("Plan the work to fit"), "{brief}");
    let actions = ends(&mut swarm, 3, left(950), &says(json!({"answer": "Half."})));
    assert_eq!(closed(&actions).unwrap().outcome, SwarmOutcome::Stuck);
    assert!(swarm.paused().is_none());
}

/// The budget is raised while the final turn works: nothing starts beside it, so no result comes
/// that nobody reads.
#[test]
fn nothing_starts_beside_a_final_turn() {
    let left = |total, spent| tokens(total, spent);
    let (mut swarm, _) = Swarm::open_with(1, vec![], charter(json!({})), Some(left(1000, 0)));
    let actions = ends(&mut swarm, 1, left(1000, 900), &hands_out(&["a"]));
    assert_eq!(labels(&actions), ["coordinator #2"]);
    assert!(starts(&swarm.change_budget(left(1200, 900))).is_empty());
    let half = says(json!({"answer": "Half."}));
    let actions = ends(&mut swarm, 2, left(1200, 1000), &half);
    assert_eq!(labels(&actions), ["coordinator #3", "@a a"]);
    let brief = &starts(&actions)[0].prompt;
    assert!(brief.contains("The person changed the budget"), "{brief}");
    assert!(brief.contains("> Half."), "{brief}");
}

/// The turns can be the smaller limit.
#[test]
fn no_more_turns_are_promised_than_the_charter_allows() {
    let left = |spent| tokens(1_000_000, spent);
    let charter = charter(json!({"turns": 6}));
    let (mut swarm, _) = Swarm::open_with(1, vec![], charter, Some(left(0)));
    ends(&mut swarm, 1, left(100), &hands_out(&["a"]));
    let actions = ends(&mut swarm, 2, left(200), &reports());
    let brief = &starts(&actions)[0].prompt;
    assert!(
        brief.contains("Turns left, yours included: 4 of 6."),
        "{brief}"
    );
    assert!(brief.contains("room for about 3 more turns"), "{brief}");
}

/// A killed turn had streamed tokens that never settled, so the resume reads that less was spent.
#[test]
fn a_budget_that_has_room_again_goes_on_without_a_larger_one() {
    let left = |spent| tokens(1000, spent);
    let (mut swarm, _) = Swarm::open_with(1, vec![], charter(json!({})), Some(left(0)));
    ends(&mut swarm, 1, left(100), &hands_out(&["a"]));
    ends(&mut swarm, 2, left(1000), &reports());
    assert!(swarm.paused().is_some());
    assert!(!swarm.has_other_budget(&left(1000)));
    assert!(swarm.has_other_budget(&left(800)));
    assert_eq!(labels(&swarm.change_budget(left(800))), ["coordinator #2"]);
    // What was kept for the final turn alone is no such room.
    ends(&mut swarm, 3, left(990), &hands_out(&["b"]));
    ends(&mut swarm, 4, left(995), &says(json!({"answer": "Half."})));
    assert!(swarm.paused().is_some());
    assert!(!swarm.has_other_budget(&left(900)));
}

/// The turn that works was told of one change when another one comes. The next turn hears of that.
#[test]
fn every_change_of_the_budget_is_told() {
    let news = "The person changed the budget to these numbers.";
    let limits = json!({"turns": 5});
    let (mut swarm, _) = Swarm::open_with(1, vec![], charter(limits), Some(tokens(1000, 0)));
    ends(&mut swarm, 1, tokens(1000, 900), &hands_out(&["a"]));
    ends(
        &mut swarm,
        2,
        tokens(1000, 950),
        &says(json!({"answer": "Half."})),
    );
    let actions = swarm.change_budget(tokens(2000, 950));
    assert!(starts(&actions)[0].prompt.contains(news));
    assert!(swarm.change_budget(tokens(5000, 960)).is_empty());
    ends(
        &mut swarm,
        3,
        tokens(5000, 970),
        &says(json!({"plan": "Wait."})),
    );
    let actions = ends(&mut swarm, 4, tokens(5000, 980), &reports());
    let brief = &starts(&actions)[0].prompt;
    assert!(brief.contains(news) && brief.contains("> Half."), "{brief}");
    // It is the last of the turns, so it is not told to go on.
    assert!(brief.contains("## This is your final turn"), "{brief}");
    assert!(!brief.contains("Go on with what is open"), "{brief}");
}

/// Without `float_roundtrip` this number comes back from JSON one step off. A resume would take the
/// charter for an edited one, and the budget for another.
#[test]
fn numbers_come_back_from_the_journal_as_they_were() {
    let awkward = 0.119_351_547_271_483_45;
    let left = BudgetSnapshot {
        money_spent: awkward,
        ..tokens(1000, 0)
    };
    let charter = charter(json!({"held_back": awkward}));
    let opened = Record::Engine {
        event: Some(EngineEvent::SwarmOpened {
            swarm: 1,
            workflow_path: vec![],
            charter,
            budget: Default::default(),
            answers: vec![],
            left: Some(left),
            tip: None,
        }),
        event_ref: None,
    };
    let line = serde_json::to_string(&opened).unwrap();
    assert_eq!(serde_json::from_str::<Record>(&line).unwrap(), opened);
}
