#![cfg(feature = "fake-gateway")]
//! The person raises the limits of a swarm that works.
use super::swarm_fallback::{Play, stopped};
use proptest::prelude::*;
use serde_json::{Value, json};
use talaria_workflow::{
    engine::BudgetSnapshot,
    swarm::{
        board::Post,
        charter::Charter,
        limits::{Limits, Raise, revision},
        state::Action,
    },
};

fn left(total: u64, spent: u64) -> BudgetSnapshot {
    BudgetSnapshot {
        tokens_total: Some(total),
        tokens_spent: spent,
        ..BudgetSnapshot::default()
    }
}
fn play(turns: u32) -> Play {
    let role = json!({"tools": ["file"], "ladder": [["any"]]});
    let charter = Charter::parse(&json!({
        "charter": {"goal": "Find it.", "criteria": ["It is named."]},
        "roles": {"coordinator": role, "worker": role},
        "budget": {"turns": turns},
    }));
    Play::with(charter.unwrap(), Some(left(1_000, 0)))
}
fn tokens(tokens: u64) -> Limits {
    Limits {
        tokens: Some(tokens),
        ..Limits::default()
    }
}
fn turns(turns: u32) -> Limits {
    Limits {
        turns: Some(turns),
        ..Limits::default()
    }
}
/// What a person approves who sees the limits as they are now.
fn raise(play: &Play, id: &str, to: Limits) -> Raise {
    let now = play.swarm.limits().unwrap();
    Raise {
        id: id.into(),
        to,
        revision: revision(play.swarm.charter(), &now, &to),
    }
}
/// The person raises the limits, and this is what the board says of it.
fn raises(play: &mut Play, raise: Raise) -> Option<String> {
    let actions = play.swarm.raised(raise);
    play.take(actions);
    let said = play.actions.iter().find_map(|action| match action {
        Action::Post {
            by,
            post: Post::Raise { refused, .. },
        } => Some((by.clone(), refused.clone())),
        _ => None,
    });
    let (by, refused) = said.expect("the board has it");
    assert_eq!(by, "you");
    refused
}
fn hands_out(ids: &[&str]) -> Value {
    let piece = |id: &&str| {
        json!({"piece": id, "worker": format!("@{id}"), "title": "Look", "why": "It may be it.",
            "from": "goal", "needs": [], "brief": "Look.", "done_when": "You know it."})
    };
    json!({"plan": "Look.", "pieces": ids.iter().map(piece).collect::<Vec<_>>()})
}
fn report() -> Value {
    json!({"summary": "Nothing here.", "not_done": []})
}
fn labels(play: &Play) -> Vec<&str> {
    play.on().into_iter().map(|(label, _)| label).collect()
}
fn brief(play: &Play) -> &str {
    &play.running.last().unwrap().prompt
}

/// The final turn is no final one any more, and the swarm goes on.
#[test]
fn more_turns_count_also_while_the_last_one_works() {
    let mut play = play(3);
    play.says("coordinator #1", hands_out(&["p"]), 1);
    play.says("@p p", report(), 2);
    assert!(brief(&play).contains("Turns left, yours included: 1 of 3"));
    let more = raise(&play, "one", turns(6));
    assert_eq!(raises(&mut play, more), None);
    play.says(
        "coordinator #2",
        json!({"plan": "x", "answer": "So far."}),
        3,
    );
    assert_eq!(labels(&play), ["coordinator #3"]);
    let told = brief(&play);
    assert!(
        told.contains("Turns left, yours included: 3 of 6"),
        "{told}"
    );
    assert!(told.contains("The person changed the budget"), "{told}");
    play.says("coordinator #3", hands_out(&["q"]), 4);
    assert_eq!(labels(&play), ["@q q"]);
}

/// The budget was used up but for the share of the final turn. With more, work starts again.
#[test]
fn more_tokens_let_a_paused_swarm_go_on() {
    let mut play = play(20);
    play.swarm.read_budget(Some(left(1_000, 900)));
    play.says("coordinator #1", hands_out(&["p"]), 1);
    // Only the part for the final turn is left, so that one comes.
    assert_eq!(labels(&play), ["coordinator #2"]);
    play.swarm.read_budget(Some(left(1_000, 950)));
    play.says(
        "coordinator #2",
        json!({"plan": "x", "answer": "So far."}),
        2,
    );
    assert!(play.swarm.paused().is_some());
    let more = raise(&play, "one", tokens(3_000));
    assert_eq!(raises(&mut play, more), None);
    assert!(play.swarm.paused().is_none());
    assert_eq!(play.swarm.limits().unwrap().tokens, Some(3_000));
    assert!(!labels(&play).is_empty());
    // The run has the same number by then, so nothing has changed for the swarm.
    assert!(!play.swarm.has_other_budget(&left(3_000, 950)));
}

/// Two terminals show the same numbers, and both raise them.
#[test]
fn only_the_first_of_two_raises_counts() {
    let mut play = play(20);
    let first = raise(&play, "one", tokens(2_000));
    let second = raise(&play, "two", tokens(5_000));
    assert_eq!(raises(&mut play, first.clone()), None);
    // The same wish once more is on record already.
    assert!(play.swarm.raised(first).is_empty());
    let why = raises(&mut play, second).unwrap();
    assert!(why.contains("2,000 tokens and 20 turns now"), "{why}");
    assert_eq!(play.swarm.limits().unwrap().tokens, Some(2_000));
}

#[test]
fn a_raise_that_cannot_be_taken_changes_nothing_and_says_why() {
    let mut play = play(20);
    play.swarm.read_budget(Some(left(1_000, 100)));
    for (at, (to, part)) in [
        (tokens(1_000), "only go up"),
        (turns(9), "only go up"),
        (turns(501), "at most 500"),
        (
            Limits {
                usd: Some(5.0),
                ..Limits::default()
            },
            "no limit on money",
        ),
        (Limits::default(), "no limit is named"),
    ]
    .into_iter()
    .enumerate()
    {
        let before = play.swarm.limits();
        let raise = raise(&play, &format!("r{at}"), to);
        let why = raises(&mut play, raise).unwrap();
        assert!(why.contains(part), "{why}");
        assert_eq!(play.swarm.limits(), before);
    }
    play.says(
        "coordinator #1",
        json!({"plan": "x", "done": true, "answer": "It."}),
        1,
    );
    let late = raise(&play, "late", turns(30));
    assert!(play.swarm.why_no_raise(&late).unwrap().contains("is over"));
    assert!(play.swarm.raised(late).is_empty());
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 1_000, ..ProptestConfig::default() })]
    /// Limits go up at any moment. The swarm never has more turns than the person allowed by then,
    /// and it never stands still while it may work.
    #[test]
    fn a_swarm_keeps_to_the_limits_that_it_has(
        most in 2u32..6,
        steps in prop::collection::vec((0u8..10, 1u32..4, any::<bool>()), 60),
    ) {
        let mut play = play(most);
        let (mut most, mut total, mut spent, mut taken) = (most, 1_000, 0, 0u32);
        for (at, (how, by, is_piece)) in steps.into_iter().enumerate() {
            if matches!(play.actions.last(), Some(Action::Close(_))) {
                break;
            }
            if how < 3 {
                let to = Limits {
                    tokens: (how > 0).then(|| total + u64::from(by) * 300),
                    turns: (how < 2).then_some(most + by),
                    usd: None,
                };
                let can = to.tokens.is_none_or(|to| to > spent);
                let raise = raise(&play, &format!("r{at}"), to);
                prop_assert_eq!(raises(&mut play, raise).is_none(), can);
                if can {
                    most = to.turns.unwrap_or(most);
                    total = to.tokens.unwrap_or(total);
                }
            } else if let Some(turn) = play.running.first().cloned() {
                spent += u64::from(how) * 20;
                taken += 1;
                play.swarm.read_budget(Some(left(total, spent)));
                let label = &turn.label;
                match &turn.swarm.as_ref().unwrap().piece {
                    Some(_) if how == 9 => play.fails(label, stopped(at as i64, "timeout")),
                    Some(_) => play.says(label, report(), at as i64),
                    None if is_piece => play.says(label, hands_out(&[&format!("p{at}")]), at as i64),
                    None => play.says(label, json!({"plan": "x"}), at as i64),
                }
            } else {
                let waits = play.swarm.paused().is_some()
                    || play.swarm.asking().is_some()
                    || play.swarm.opens_at().is_some();
                prop_assert!(waits, "it stands still");
                break;
            }
            prop_assert!(taken + play.running.len() as u32 <= most, "{taken} of {most}");
        }
    }
}
