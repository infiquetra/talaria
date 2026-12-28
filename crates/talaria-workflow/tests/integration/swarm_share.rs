#![cfg(feature = "fake-gateway")]
//! Only the part of the budget for the final turn is left while others still work: who has to end,
//! what counts of it, and how the swarm goes on.
use super::swarm_fallback::{Play, at, charter, stopped};
use proptest::prelude::*;
use serde_json::{Value, json};
use talaria_workflow::{
    engine::{AgentOutcome, BudgetSnapshot},
    swarm::{board::Post, route::TurnEnd, state::Action, wishes::Stop},
};

fn tokens(total: u64, spent: u64) -> BudgetSnapshot {
    BudgetSnapshot {
        tokens_total: Some(total),
        tokens_spent: spent,
        ..BudgetSnapshot::default()
    }
}
/// 15,000 of 100,000 tokens are kept, and these pieces are at work.
fn at_work(pieces: &[&str]) -> Play {
    let mut play = Play::with(charter(json!({})), Some(tokens(100_000, 0)));
    play.swarm.read_budget(Some(tokens(100_000, 5_000)));
    play.plans("coordinator #1", pieces, 1);
    play
}
fn turns(play: &Play) -> Vec<u32> {
    let turns = play.running.iter();
    turns.map(|r| r.swarm.as_ref().unwrap().session).collect()
}
fn reads(play: &mut Play, left: BudgetSnapshot) {
    let turns = turns(play);
    let actions = play.swarm.only_the_share_is_left(left, &turns);
    play.take(actions);
}
fn is_stopped(play: &mut Play, label: &str, spent: u64) {
    ends_stopped(play, label, tokens(100_000, spent));
}
/// The turn was stopped, and the budget reads this by then.
fn ends_stopped(play: &mut Play, label: &str, left: BudgetSnapshot) {
    let digest = play.running(label).call_id.digest.clone();
    let saved = format!("talaria/wf/r/{digest}-0-saved");
    let reason = format!("stopped (uncommitted work saved to branch {saved})");
    let mut end = at(3);
    end.branch = Some(format!("talaria/wf/r/{digest}-0"));
    play.swarm.read_budget(Some(left));
    play.end_as(label, &AgentOutcome::Failed { reason }, end);
}
fn labels(play: &Play) -> Vec<&str> {
    play.running.iter().map(|r| &*r.label).collect()
}
fn answers(play: &mut Play, label: &str, left: BudgetSnapshot) {
    play.swarm.read_budget(Some(left));
    play.says(label, json!({"plan": "Stop.", "answer": "Half of it."}), 9);
}
fn piece_of<'a>(so_far: &'a Value, id: &str) -> &'a Value {
    let pieces = so_far["pieces"].as_array().unwrap();
    pieces.iter().find(|piece| piece["piece"] == id).unwrap()
}

#[test]
fn who_works_ends_at_the_mark_and_not_a_token_before() {
    let mut play = at_work(&["a", "b"]);
    assert_eq!(play.swarm.stops_at(), Some(85_000));
    reads(&mut play, tokens(100_000, 84_999));
    assert!(play.actions.is_empty());
    reads(&mut play, tokens(100_000, 85_000));
    let [Action::Post { by, post }] = &play.actions[..] else {
        panic!("{:?}", play.actions);
    };
    assert_eq!(by, "runner");
    assert_eq!(
        serde_json::to_value(post).unwrap(),
        json!({"type": "share", "spent": 85_000, "total": 100_000, "kept": 15_000, "pieces": ["a", "b"]})
    );
    // They are told once, and nobody else works.
    assert_eq!(play.swarm.stops_at(), None);
    reads(&mut play, tokens(100_000, 86_000));
    assert!(play.actions.is_empty());

    // One was done before the stop reached it, and that counts.
    play.swarm.read_budget(Some(tokens(100_000, 86_000)));
    play.reports("@a a", 2);
    assert!(labels(&play) == ["@b b"], "{:?}", play.on());
    // What Hermes only streamed may be missing from the record. It was used all the same.
    is_stopped(&mut play, "@b b", 80_000);
    assert_eq!(labels(&play), ["coordinator #2"]);
    let brief = &play.running[0].prompt;
    for part in [
        "## This is your final turn\nIt is the final one because what is left of the budget was kept for it.",
        "Not finished, because their workers were stopped for this turn: b.",
        "### b by @b, not finished: it was stopped so that something is left of the budget for this turn",
        "What it committed is on branch talaria/wf/r/",
        "What it had not committed is on branch talaria/wf/r/",
    ] {
        assert!(brief.contains(part), "{part}\n{brief}");
    }
    answers(&mut play, "coordinator #2", tokens(100_000, 90_000));
    let reason = play.swarm.paused().unwrap().to_owned();
    assert_eq!(
        reason,
        "token budget exhausted (spent 90000 of 100000; the rest is kept for the final answer)"
    );
    assert_eq!(play.swarm.why_no_answer(), None);
    let so_far = play.swarm.so_far(&reason);
    assert_eq!(so_far["answer"], "Half of it.");
    assert_eq!(piece_of(&so_far, "a")["outcome"], "completed");
    let open = piece_of(&so_far, "b");
    assert_eq!(open["outcome"], Value::Null);
    assert!(open["saved_branch"].as_str().unwrap().ends_with("-saved"));
    assert!(open["branch"].as_str().unwrap().ends_with("-0"));
    let why = open["not_finished"].as_str().unwrap();
    assert!(why.starts_with("its worker was stopped"), "{why}");
    assert_eq!(piece_of(&so_far, "a")["not_finished"], Value::Null);

    // With more, it goes on where it was, on the same model.
    let actions = play.swarm.change_budget(tokens(1_000_000, 90_000));
    play.take(actions);
    assert_eq!(
        play.on(),
        [("coordinator #3", "one"), ("@b b (try 2)", "one")]
    );
    assert!(play.moved().is_empty());
    let brief = &play.running("@b b (try 2)").prompt;
    let begun = "- Try 1 was stopped, because only the part of the budget for the final answer was left. What it committed is on branch talaria/wf/r/";
    assert!(brief.contains(begun), "{brief}");
    assert!(!brief.contains("nother model"), "{brief}");
}

/// The person gives more while the worker is being stopped. Its turn ends, and the piece goes on
/// without a final answer in between. The next edge is that of the new budget.
#[test]
fn a_raise_while_they_are_stopped_counts_at_once() {
    let mut play = at_work(&["a"]);
    reads(&mut play, tokens(100_000, 90_000));
    let actions = play.swarm.change_budget(tokens(200_000, 90_000));
    play.take(actions);
    ends_stopped(&mut play, "@a a", tokens(200_000, 90_000));
    let on = labels(&play);
    assert!(on.contains(&"@a a (try 2)"), "{on:?}");
    let finals = play.running.iter().map(|r| &r.prompt);
    let mut finals = finals.filter(|prompt| prompt.contains("## This is your final turn"));
    assert_eq!(finals.next(), None);
    assert_eq!(play.swarm.stops_at(), Some(200_000 - 16_500));
}

/// A turn that only plans makes room too. What it was to read is read in full by the final one.
#[test]
fn a_plan_makes_room_for_the_answer() {
    let mut play = at_work(&["a"]);
    play.swarm.read_budget(Some(tokens(100_000, 50_000)));
    play.reports("@a a", 2);
    assert_eq!(labels(&play), ["coordinator #2"]);
    assert_eq!(play.swarm.stops_at(), Some(85_000));
    reads(&mut play, tokens(100_000, 87_000));
    assert!(
        matches!(&play.actions[..], [Action::Post { post: Post::Share { pieces, coordinator: true, .. }, .. }] if pieces.is_empty()),
        "{:?}",
        play.actions
    );
    is_stopped(&mut play, "coordinator #2", 87_000);
    assert_eq!(labels(&play), ["coordinator #2 (try 2)"]);
    let brief = &play.running[0].prompt;
    for part in ["## This is your final turn", "> It is there."] {
        assert!(brief.contains(part), "{part}\n{brief}");
    }
    assert_eq!(play.swarm.stops_at(), None, "nothing takes its share away");
    reads(&mut play, tokens(100_000, 99_000));
    assert!(play.actions.is_empty());
    answers(&mut play, "coordinator #2 (try 2)", tokens(100_000, 99_000));
    assert!(play.swarm.paused().is_some());
}

#[test]
fn nothing_is_stopped_without_a_share_or_when_it_is_too_late() {
    let money = BudgetSnapshot {
        money_total: Some(10.0),
        ..BudgetSnapshot::default()
    };
    for (budget, left) in [
        (json!({"held_back": 0}), Some(tokens(100_000, 0))),
        (json!({}), None),
        (json!({}), Some(money)),
    ] {
        let mut play = Play::with(charter(budget.clone()), left);
        play.plans("coordinator #1", &["a"], 1);
        assert_eq!(play.swarm.stops_at(), None, "{budget} {left:?}");
        reads(&mut play, tokens(100_000, 99_000));
        assert!(play.actions.is_empty(), "{budget} {left:?}");
    }
    // The request under way took everything. The budget itself stops the turn then.
    let mut play = at_work(&["a"]);
    reads(&mut play, tokens(100_000, 100_000));
    assert!(play.actions.is_empty());
    assert_eq!(play.swarm.stops_at(), Some(85_000));
    let gone = "there is no final answer, because the work used up what was kept for it too";
    play.swarm.read_budget(Some(tokens(100_000, 100_000)));
    play.reports("@a a", 2);
    assert!(play.running.is_empty() && play.swarm.paused().is_some());
    assert_eq!(play.swarm.why_no_answer().as_deref(), Some(gone));
}

/// The final turn itself needed more than what was kept.
#[test]
fn a_final_turn_that_takes_too_much_says_so() {
    let mut play = at_work(&["a"]);
    reads(&mut play, tokens(100_000, 90_000));
    is_stopped(&mut play, "@a a", 90_000);
    play.swarm.read_budget(Some(tokens(100_000, 101_000)));
    play.fails("coordinator #2", TurnEnd::default());
    let why = "there is no final answer, because its turn used up the rest of the budget";
    assert_eq!(play.swarm.why_no_answer().as_deref(), Some(why));
    // An answer from before is still there, and it is no answer to this budget.
    let mut play = at_work(&["a"]);
    reads(&mut play, tokens(100_000, 90_000));
    is_stopped(&mut play, "@a a", 90_000);
    answers(&mut play, "coordinator #2", tokens(100_000, 91_000));
    let actions = play.swarm.change_budget(tokens(200_000, 91_000));
    play.take(actions);
    let why = play.swarm.why_no_answer().unwrap();
    assert!(why.starts_with("there is no new final answer"), "{why}");
}

/// What a person decides about a piece comes before what the budget does with it.
#[test]
fn a_stop_by_the_person_counts_first() {
    let mut play = at_work(&["a", "b"]);
    let stop = |id: &str| Stop {
        id: format!("stop-{id}"),
        piece: id.into(),
    };
    let actions = play.swarm.stopped(stop("a"));
    play.take(actions);
    reads(&mut play, tokens(100_000, 90_000));
    assert!(
        matches!(&play.actions[..], [Action::Post { post: Post::Share { pieces, .. }, .. }] if pieces == &["b"]),
        "{:?}",
        play.actions
    );
    // Now also the other one, which is stopping already.
    let actions = play.swarm.stopped(stop("b"));
    play.take(actions);
    is_stopped(&mut play, "@a a", 90_000);
    is_stopped(&mut play, "@b b", 90_000);
    let so_far = play.swarm.so_far("");
    for id in ["a", "b"] {
        assert_eq!(piece_of(&so_far, id)["outcome"], "stopped", "{id}");
    }
    assert_eq!(labels(&play), ["coordinator #2"]);
}

/// Hermes can say by itself that a model has reached its limit while the turn is being stopped.
/// The piece is not held against that, and the next try takes a model that is open.
#[test]
fn a_model_that_closed_meanwhile_stays_closed() {
    let mut play = at_work(&["a"]);
    reads(&mut play, tokens(100_000, 90_000));
    play.swarm.read_budget(Some(tokens(100_000, 90_000)));
    let mut end = stopped(3, "rate_limit");
    end.until_ms = Some(3_600_000);
    play.fails("@a a", end);
    assert_eq!(play.on(), [("coordinator #2", "two")]);
    let actions = play.swarm.change_budget(tokens(1_000_000, 90_000));
    play.take(actions);
    assert_eq!(
        play.on(),
        [("coordinator #2", "two")],
        "nobody starts beside it"
    );
    answers(&mut play, "coordinator #2", tokens(1_000_000, 91_000));
    let on = play.on();
    assert!(on.contains(&("@a a (try 2)", "two")), "{on:?}");
}

/// However often a piece makes room, that is no failure: it goes on, and a limit of its model still
/// moves it to the next one.
#[test]
fn making_room_is_no_failure() {
    let mut play = at_work(&["a"]);
    for round in 1..=8 {
        let (total, spent) = (100_000 * round, 100_000 * round - 1);
        reads(&mut play, tokens(total, spent));
        play.swarm.read_budget(Some(tokens(total, spent)));
        for label in labels(&play)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
        {
            let reason = "stopped".into();
            play.end_as(&label, &AgentOutcome::Failed { reason }, at(3));
        }
        let [last] = &labels(&play)[..] else {
            panic!("{round}: {:?}", play.on());
        };
        let last = (*last).to_owned();
        play.says(&last, json!({"answer": "Not yet."}), 4);
        let actions = play.swarm.change_budget(tokens(total + 100_000, spent));
        play.take(actions);
        let next = format!("@a a (try {})", round + 1);
        assert!(play.on().contains(&(&*next, "one")), "{:?}", play.on());
    }
    play.fails("@a a (try 9)", stopped(5, "rate_limit"));
    let on = play.on();
    assert!(on.contains(&("@a a (try 10)", "two")), "{on:?}");
}

proptest! {
    /// Whatever ends in whatever order: a swarm that kept a share and did not use it up gives its
    /// final answer, once, after everybody else has ended.
    #[test]
    fn a_share_that_is_left_is_always_used_for_the_answer(
        spent in 85_000_u64..100_000,
        first in any::<bool>(),
        done in proptest::collection::vec(any::<bool>(), 3),
    ) {
        let names = ["a", "b", "c"];
        let mut play = at_work(&names);
        reads(&mut play, tokens(100_000, spent));
        prop_assert_eq!(play.actions.len(), 1);
        let mut order: Vec<usize> = (0..3).collect();
        if first {
            order.reverse();
        }
        for at in order {
            let label = format!("@{0} {0}", names[at]);
            prop_assert!(!labels(&play).iter().any(|label| label.starts_with("coordinator")));
            if done[at] {
                play.swarm.read_budget(Some(tokens(100_000, spent)));
                play.reports(&label, 3);
            } else {
                is_stopped(&mut play, &label, spent);
            }
        }
        prop_assert_eq!(labels(&play), ["coordinator #2"]);
        answers(&mut play, "coordinator #2", tokens(100_000, spent));
        prop_assert!(play.running.is_empty());
        let so_far = play.swarm.so_far("");
        for (name, done) in names.iter().zip(done) {
            let outcome = &piece_of(&so_far, name)["outcome"];
            prop_assert_eq!(outcome.is_null(), !done);
        }
    }
}
