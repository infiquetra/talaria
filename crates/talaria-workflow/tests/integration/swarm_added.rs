#![cfg(feature = "fake-gateway")]
//! The person lets a role of the swarm use one more model, by the rules of the swarm.
use super::{
    swarm_fallback::{HOUR, Play, moved, stopped},
    swarm_journal::piece,
    swarm_ladder::{hands_out, investigates, model},
};
use proptest::prelude::*;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use talaria_workflow::{
    engine::{BudgetSnapshot, Effort},
    journal::AttentionCause,
    swarm::{
        added::{Addition, ListedPrice, NewModel, revision},
        board::Post,
        charter::{Charter, Who},
        limits::{Limits, Raise, revision as raise_revision},
        state::Action,
    },
};

fn route(model: &str, provider: &str) -> Value {
    json!({"model": model, "provider": provider, "effort": "high"})
}
/// The coordinator has `lead`, and the workers have only `one` of `a`.
fn one_model(budget: Value) -> Charter {
    let role = |route: Value| json!({"tools": ["file"], "ladder": [[route]]});
    Charter::parse(&json!({
        "charter": {"goal": "Find it.", "criteria": ["It is named."]},
        "roles": {"coordinator": role(route("lead", "l")), "worker": role(route("one", "a"))},
        "budget": budget,
    }))
    .unwrap()
}
fn new(role: Who, step: Option<usize>, model: &str, provider: &str) -> NewModel {
    NewModel {
        role,
        step,
        model: model.into(),
        provider: provider.into(),
        effort: Effort::High,
    }
}
/// What a person approves who sees the swarm as it is now.
fn approved(play: &Play, new: &NewModel) -> Addition {
    static WISHES: AtomicUsize = AtomicUsize::new(0);
    let charter = play.swarm.charter();
    let addition = new.for_charter(charter, None, None).unwrap();
    let limits = play.swarm.limits();
    Addition {
        id: format!("model-{}", WISHES.fetch_add(1, Ordering::Relaxed)),
        at_ms: 7,
        revision: revision(charter, limits.as_ref(), &addition),
        ..addition
    }
}
/// The swarm hears of it, and this is why it is not taken.
fn takes(play: &mut Play, addition: Addition) -> Option<String> {
    let actions = play.swarm.added(addition);
    play.take(actions);
    let said = play.actions.iter().find_map(|action| match action {
        Action::Post {
            by,
            post: Post::Addition { refused, .. },
        } => Some((by.clone(), refused.clone())),
        _ => None,
    });
    let (by, refused) = said.expect("the board has it");
    assert_eq!(by, "you");
    refused
}
fn adds(play: &mut Play, role: Who, model: &str, provider: &str) -> Option<String> {
    let addition = approved(play, &new(role, None, model, provider));
    takes(play, addition)
}
fn withdrawn(play: &Play) -> bool {
    let is_it = |action: &Action| {
        matches!(
            action,
            Action::Post {
                post: Post::Withdrawn { .. },
                ..
            }
        )
    };
    play.actions.iter().any(is_it)
}

/// The next limit is an open door: the piece goes on with the model that was added, and what it was
/// told of the first try is there.
#[test]
fn a_role_with_one_model_goes_on_with_the_added_one() {
    let mut play = Play::with(one_model(json!({})), None);
    play.plans("coordinator #1", &["p"], 1);
    assert_eq!(play.on(), [("@p p", "one")]);
    assert_eq!(adds(&mut play, Who::Worker, "two", "b"), None);
    // The turn that works is not touched.
    assert_eq!(play.on(), [("@p p", "one")]);
    let mut end = stopped(2, "rate_limit");
    end.until_ms = Some(HOUR);
    play.fails("@p p", end);
    assert_eq!(play.on(), [("@p p (try 2)", "two")]);
    assert_eq!(play.moved(), [moved("p", "one", "two", "rate_limit")]);
    play.reports("@p p (try 2)", 3);
    // The first model is taken again as soon as it opens, like in any charter with two.
    play.plans("coordinator #2", &["q"], HOUR + 1);
    assert_eq!(play.on(), [("@q q", "one")]);
}

/// A swarm that can work stays as it is: nobody changes the model because of an addition.
#[test]
fn an_addition_changes_nothing_while_the_first_model_is_open() {
    let mut play = Play::with(one_model(json!({})), None);
    play.plans("coordinator #1", &["p"], 1);
    assert_eq!(adds(&mut play, Who::Worker, "two", "b"), None);
    assert!(!play.actions.iter().any(|a| matches!(a, Action::Start(_))));
    play.reports("@p p", 2);
    play.plans("coordinator #2", &["q"], 3);
    assert_eq!(play.on(), [("@q q", "one")]);
    assert_eq!(play.moved(), []);
}

/// Every model of the first step has reached its limit, and the swarm asks. The addition is the
/// answer, and nobody has to type rerun.
#[test]
fn an_added_model_answers_the_question_of_its_step() {
    let mut play = investigates();
    hands_out(&mut play, &[piece("p", "@p", &[])]);
    play.fails("@p p", stopped(2, "billing"));
    play.fails("@p p (try 2)", stopped(3, "auth"));
    let turn = play.on()[0].0.to_owned();
    play.says(&turn, json!({"plan": "Wait.", "pieces": []}), 4);
    assert_eq!(play.swarm.asking().unwrap().cause, AttentionCause::NoRoute);

    // One for somebody else does not answer it.
    assert_eq!(adds(&mut play, Who::Coordinator, "chief", "c"), None);
    assert!(play.swarm.asking().is_some() && !withdrawn(&play));
    let other = approved(&play, &new(Who::Worker, Some(3), "five", "e"));
    assert_eq!(takes(&mut play, other), None);
    assert!(play.swarm.asking().is_some() && !withdrawn(&play));

    let addition = approved(&play, &new(Who::Worker, Some(1), "six", "f"));
    assert_eq!(takes(&mut play, addition), None);
    assert!(play.swarm.asking().is_none() && withdrawn(&play));
    assert_eq!(play.on(), [("@p p (try 3)", "six")]);
}

/// The coordinator has no model either. With another one it plans on by itself.
#[test]
fn the_coordinator_goes_on_with_an_added_model() {
    let mut charter = one_model(json!({}));
    let more = serde_json::from_value(route("second", "m")).unwrap();
    charter.roles.coordinator.ladder[0].push(more);
    let mut play = Play::with(charter, None);
    play.fails("coordinator #1", stopped(1, "billing"));
    play.fails("coordinator #1 (try 2)", stopped(2, "auth"));
    assert_eq!(play.swarm.asking().unwrap().cause, AttentionCause::NoRoute);
    assert_eq!(play.on(), []);
    assert_eq!(adds(&mut play, Who::Coordinator, "third", "n"), None);
    assert!(play.swarm.asking().is_none());
    assert_eq!(play.on(), [("coordinator #1 (try 3)", "third")]);
}

/// Another question of the swarm is not about models, so it stays.
#[test]
fn another_question_stays_when_a_model_is_added() {
    let mut play = Play::with(one_model(json!({"stall": 1})), None);
    for round in 1..9 {
        let piece = format!("p{round}");
        play.plans(&format!("coordinator #{round}"), &[piece.as_str()], round);
        if play.swarm.asking().is_some() {
            break;
        }
        play.reports(&format!("@{piece} {piece}"), round);
    }
    assert_eq!(play.swarm.asking().unwrap().cause, AttentionCause::Stalled);
    assert_eq!(adds(&mut play, Who::Worker, "two", "b"), None);
    assert!(play.swarm.asking().is_some() && !withdrawn(&play));
}

#[test]
fn what_the_charter_cannot_take_is_refused_with_the_reason() {
    let mut play = investigates();
    hands_out(&mut play, &[piece("p", "@p", &[])]);
    let charter = play.swarm.charter().clone();
    for (role, step, model, provider, part) in [
        (Who::Worker, 1, "one", "one", "can use one on one"),
        (Who::Worker, 1, "vendor/One", "one", "can use one on one"),
        (Who::Worker, 2, "one", "one", "is on step 1 already"),
        (Who::Worker, 4, "new", "new", "the steps 1 to 3"),
        (Who::Coordinator, 2, "new", "new", "only one step"),
        (Who::Verifier, 1, "new", "new", "no verifier"),
        (Who::Worker, 1, "", "new", "no name"),
        (Who::Worker, 1, "new\u{1b}[2J", "new", "no name"),
    ] {
        let addition = approved(&play, &new(role, Some(step), model, provider));
        let why = takes(&mut play, addition).unwrap();
        assert!(why.contains(part), "{part}: {why}");
        assert_eq!(play.swarm.charter(), &charter);
    }
    // With several steps the person says which one.
    let new = new(Who::Worker, None, "new", "new");
    let why = new.for_charter(&charter, None, None).unwrap_err();
    assert!(why.contains("steps 1 to 3"), "{why}");
    assert_eq!(play.swarm.additions().count(), 0);
}

/// A step has as many models as a charter may have, and no more.
#[test]
fn a_step_does_not_get_more_models_than_a_charter_can_have() {
    let mut play = Play::with(one_model(json!({})), None);
    let mut why = None;
    for at in 0..40 {
        why = adds(&mut play, Who::Worker, &format!("m{at}"), "b");
        if why.is_some() {
            break;
        }
    }
    let why = why.expect("there is a limit");
    assert!(why.contains("that is the most"), "{why}");
    // What it has can be read back as a charter, so a resume can.
    let value = serde_json::to_value(play.swarm.charter()).unwrap();
    let read: Charter = serde_json::from_value(value).unwrap();
    assert_eq!(&read, play.swarm.charter());
}

/// Two windows show the same question, and both say yes. One counts, and the same wish read twice
/// counts once.
#[test]
fn two_answers_add_one_model() {
    let mut play = Play::with(one_model(json!({})), None);
    play.plans("coordinator #1", &["p"], 1);
    let two = new(Who::Worker, None, "two", "b");
    let (first, same) = (approved(&play, &two), approved(&play, &two));
    let other = approved(&play, &new(Who::Worker, None, "three", "c"));
    assert_eq!(takes(&mut play, first.clone()), None);
    assert!(play.swarm.added(first).is_empty());
    let why = takes(&mut play, same).unwrap();
    assert!(why.contains("can use two on b"), "{why}");
    // The person who sees the old charter did not approve a third model beside the second.
    let why = takes(&mut play, other).unwrap();
    assert!(why.contains("not the one that you saw"), "{why}");
    assert_eq!(play.swarm.charter().roles.worker.ladder[0].len(), 2);
    assert_eq!(play.swarm.additions().count(), 1);
}

/// A larger limit makes the approval of a model old, and the other way round.
#[test]
fn a_raise_and_an_addition_do_not_hide_each_other() {
    let raise = |play: &Play, id: &str, turns| {
        let to = Limits {
            turns: Some(turns),
            ..Limits::default()
        };
        let now = play.swarm.limits().unwrap();
        Raise {
            id: id.into(),
            to,
            revision: raise_revision(play.swarm.charter(), &now, &to),
        }
    };
    let funds = BudgetSnapshot {
        tokens_total: Some(1_000_000),
        ..BudgetSnapshot::default()
    };
    let mut play = Play::with(one_model(json!({})), Some(funds));
    play.plans("coordinator #1", &["p"], 1);
    let old = approved(&play, &new(Who::Worker, None, "two", "b"));
    let first = raise(&play, "r1", 500);
    let actions = play.swarm.raised(first);
    play.take(actions);
    let why = takes(&mut play, old).unwrap();
    assert!(why.contains("not the one that you saw"), "{why}");
    assert!(why.contains("500 turns"), "{why}");

    let old = raise(&play, "r2", 600);
    assert_eq!(adds(&mut play, Who::Worker, "two", "b"), None);
    assert!(play.swarm.why_no_raise(&old).is_some());
    // No limit has changed by the way.
    assert_eq!(play.swarm.limits().unwrap().turns, Some(500));
}

/// The end of the swarm says who added what and when, and it takes no more after that.
#[test]
fn the_end_has_the_additions_and_takes_no_more() {
    let mut play = Play::with(one_model(json!({})), None);
    play.plans("coordinator #1", &["p"], 1);
    assert_eq!(adds(&mut play, Who::Worker, "two", "b"), None);
    play.reports("@p p", 2);
    let late = approved(&play, &new(Who::Worker, None, "three", "c"));
    play.says(
        "coordinator #2",
        json!({"plan": "", "pieces": [], "done": true, "answer": "There."}),
        3,
    );
    assert_eq!(
        play.result()["added_models"],
        json!([{"by": "you", "at_ms": 7, "role": "worker", "step": 1, "model": "two", "provider": "b", "effort": "high"}])
    );
    assert!(play.swarm.why_no_addition(&late).unwrap().contains("over"));
    assert!(play.swarm.added(late).is_empty());
    // A swarm to which nobody added anything ends as it always did.
    let mut play = Play::with(one_model(json!({})), None);
    play.says(
        "coordinator #1",
        json!({"plan": "", "pieces": [], "done": true, "answer": "There."}),
        1,
    );
    assert_eq!(play.result().get("added_models"), None);
}

/// What the person sees of the price is part of what they approve.
#[test]
fn another_price_needs_another_approval() {
    let play = Play::with(one_model(json!({})), None);
    let charter = play.swarm.charter();
    let two = new(Who::Worker, None, "two", "b");
    let price = |input: &str| {
        Some(ListedPrice {
            input: input.into(),
            output: "2".into(),
        })
    };
    let revisions = [
        (price("1"), None),
        (price("3"), None),
        (None, None),
        (None, Some(1)),
    ]
    .map(|(price, most)| {
        let addition = two.for_charter(charter, price, most).unwrap();
        revision(charter, None, &addition)
    });
    for (at, one) in revisions.iter().enumerate() {
        assert!(!revisions[at + 1..].contains(one));
    }
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 600, ..ProptestConfig::default() })]
    /// Models are added at any moment. Nothing runs on a model that nobody approved, no more turns
    /// run than before, no piece ends twice, and the swarm never stands still.
    #[test]
    fn a_swarm_goes_on_whatever_is_added(
        steps in prop::collection::vec((0u8..10, 0usize..4, any::<bool>()), 60),
    ) {
        let mut play = Play::with(one_model(json!({"at_once": 2})), None);
        let mut can = vec!["lead".to_owned(), "one".to_owned()];
        for (at, (how, to, flag)) in steps.into_iter().enumerate() {
            if matches!(play.actions.last(), Some(Action::Close(_))) {
                break;
            }
            let time = at as i64 + 1;
            if how < 2 {
                let role = if flag { Who::Worker } else { Who::Coordinator };
                let name = format!("m{to}");
                let addition = approved(&play, &new(role, None, &name, &format!("p{to}")));
                let expected = play.swarm.why_no_addition(&addition);
                let refused = takes(&mut play, addition);
                prop_assert_eq!(refused.is_some(), expected.is_some());
                if refused.is_none() {
                    can.push(name);
                }
            } else if let Some(turn) = play.running.first().cloned() {
                let label = &turn.label;
                match &turn.swarm.as_ref().unwrap().piece {
                    _ if how == 3 => {
                        let code = if flag { "rate_limit" } else { "auth" };
                        play.fails(label, stopped(time, code));
                    }
                    Some(_) => play.reports(label, time),
                    None => play.plans(label, &[&format!("p{at}")], time),
                }
            } else if play.swarm.asking().is_some() {
                let actions = play.swarm.answered(
                    talaria_workflow::swarm::Decision::Rerun,
                    talaria_workflow::journal::ResolutionSource::Operator,
                );
                play.take(actions);
            } else {
                let opens = play.swarm.opens_at();
                prop_assert!(opens.is_some(), "it stands still");
                play.passes(opens.unwrap());
            }
            prop_assert!(play.running.len() <= 2);
            for (_, model) in play.on() {
                prop_assert!(can.iter().any(|known| known == model), "{}", model);
            }
        }
    }
}

/// The model of a turn is the one that the ladder says, also with an addition of another step.
#[test]
fn a_model_for_another_step_is_not_used_on_this_one() {
    let mut play = investigates();
    hands_out(&mut play, &[piece("p", "@p", &[])]);
    let addition = approved(&play, &new(Who::Worker, Some(2), "five", "e"));
    assert_eq!(takes(&mut play, addition), None);
    play.fails("@p p", stopped(2, "rate_limit"));
    assert_eq!(model(&play, "@p p (try 2)"), "two");
}
