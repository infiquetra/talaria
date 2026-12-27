#![cfg(feature = "fake-gateway")]
//! The person moves a piece to another step of the ladder.
use super::{
    swarm_fallback::{Play, moved, stopped},
    swarm_files::{ends, lands, writes},
    swarm_journal::piece,
    swarm_ladder::{breaks, hands_out, investigates, model, step, with_a_check},
};
use proptest::prelude::*;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use talaria_workflow::{
    journal::AttentionCause,
    swarm::{
        board::Post,
        route::Move,
        shift::{Shift, revision},
        state::Action,
    },
};

/// What a person approves who sees the piece as it is now.
fn shift(play: &Play, id: &str, piece: &str, step: usize) -> Shift {
    let now = play.swarm.on_step(piece).map_or(0, |on| on.step);
    Shift {
        id: id.into(),
        piece: piece.into(),
        step,
        revision: revision(play.swarm.charter(), piece, now, step),
    }
}
/// The person moves a piece, and this is what the board says of it.
fn moves(play: &mut Play, piece: &str, step: usize) -> Option<String> {
    static WISHES: AtomicUsize = AtomicUsize::new(0);
    let id = format!("wish-{}", WISHES.fetch_add(1, Ordering::Relaxed));
    let shift = shift(play, &id, piece, step);
    takes(play, shift)
}
fn takes(play: &mut Play, shift: Shift) -> Option<String> {
    let actions = play.swarm.shifted(shift);
    play.take(actions);
    let said = play.actions.iter().find_map(|action| match action {
        Action::Post {
            by,
            post: Post::Shift { refused, .. },
        } => Some((by.clone(), refused.clone())),
        _ => None,
    });
    let (by, refused) = said.expect("the board has it");
    assert_eq!(by, "you");
    refused
}
fn kinds(play: &Play) -> Vec<(Move, &str)> {
    let kinds = play.actions.iter().filter_map(|action| match action {
        Action::Post {
            by,
            post: Post::Route { kind, .. },
        } => Some((*kind, &**by)),
        _ => None,
    });
    kinds.collect()
}
fn write(id: &str) -> serde_json::Value {
    writes(id, &["src/a"])
}

/// The turn that runs goes on, and the next one is on the new step.
#[test]
fn a_piece_at_work_moves_with_its_next_turn() {
    let mut play = with_a_check();
    hands_out(&mut play, &[write("p")]);
    assert_eq!(moves(&mut play, "p", 3), None);
    let on = play.swarm.on_step("p").unwrap();
    assert_eq!((on.step, on.is_busy), (3, true));
    assert_eq!(play.on(), [("@p p", "one")]);
    breaks(&mut play, "@p p");
    assert_eq!(
        (model(&play, "@p p (try 2)"), step(&play)),
        ("four", [3, 3])
    );
    assert_eq!(play.moved(), [moved("p", "one", "four", "moved")]);
    assert_eq!(kinds(&play), [(Move::Up, "you")]);
    let brief = &play.running("@p p (try 2)").prompt;
    assert!(
        brief.contains("Another model did this piece before"),
        "{brief}"
    );
}

/// Its work passes, so there is no next turn, and nothing was held against anybody.
#[test]
fn a_piece_that_is_done_first_stays_where_it_was() {
    let mut play = with_a_check();
    hands_out(&mut play, &[write("p")]);
    assert_eq!(moves(&mut play, "p", 2), None);
    ends(&mut play, "@p p", &["src/a"]);
    lands(&mut play);
    assert_eq!(play.on(), [("coordinator #2", "lead")]);
    let why = moves(&mut play, "p", 3).unwrap();
    assert!(why.contains("ended already"), "{why}");
}

/// Two failed checks move a piece up by themselves. They count from the move on.
#[test]
fn the_check_counts_anew_on_the_new_step() {
    let mut play = with_a_check();
    hands_out(&mut play, &[write("p")]);
    moves(&mut play, "p", 2);
    for (label, on) in [
        ("@p p", "one"),
        ("@p p (try 2)", "three"),
        ("@p p (try 3)", "three"),
        ("@p p (try 4)", "four"),
    ] {
        assert_eq!(model(&play, label), on, "{label}");
        breaks(&mut play, label);
    }
}

#[test]
fn a_piece_moves_down_as_well() {
    let mut play = with_a_check();
    hands_out(&mut play, &[write("p")]);
    for label in ["@p p", "@p p (try 2)"] {
        breaks(&mut play, label);
    }
    assert_eq!(model(&play, "@p p (try 3)"), "three");
    assert_eq!(moves(&mut play, "p", 1), None);
    breaks(&mut play, "@p p (try 3)");
    assert_eq!(model(&play, "@p p (try 4)"), "one");
    assert_eq!(kinds(&play), [(Move::Down, "you")]);
}

/// A piece that waits for a seat starts on the step that it has by then.
#[test]
fn a_piece_that_waits_starts_on_the_new_step() {
    let mut play = with_a_check();
    hands_out(&mut play, &[write("p"), write("q")]);
    assert_eq!(play.on(), [("@p p", "one")]);
    assert_eq!(moves(&mut play, "q", 2), None);
    assert!(!play.swarm.on_step("q").unwrap().is_busy);
    ends(&mut play, "@p p", &["src/a"]);
    lands(&mut play);
    assert_eq!(model(&play, "@q q"), "three");
    // Nobody had it before, so no other model is said to.
    assert_eq!(kinds(&play), []);
    assert!(!play.running("@q q").prompt.contains("Another model"));
}

/// A limit ends the turn, and the next one is where the person wants it, not on the other model of
/// the old step.
#[test]
fn a_limit_brings_a_moved_piece_to_its_new_step() {
    for to in [2, 3] {
        let mut play = investigates();
        hands_out(&mut play, &[piece("p", "@p", &[])]);
        assert_eq!(moves(&mut play, "p", to), None);
        play.fails("@p p", stopped(2, "rate_limit"));
        let on = ["three", "four"][to - 2];
        assert_eq!(play.on(), [("@p p (try 2)", on)]);
        assert_eq!(play.moved(), [moved("p", "one", on, "moved")]);
    }
}

/// Nobody can use the only model of the next step now. The piece can go there all the same, and the
/// question says it.
#[test]
fn a_step_that_is_closed_can_be_chosen() {
    let mut play = investigates();
    hands_out(&mut play, &[piece("p", "@p", &[]), piece("q", "@q", &[])]);
    moves(&mut play, "p", 2);
    play.fails("@p p", stopped(2, "rate_limit"));
    assert_eq!(play.swarm.is_closed(2), None);
    play.fails("@p p (try 2)", stopped(3, "auth"));
    let why = play.swarm.is_closed(2).unwrap();
    assert!(why.contains("its sign-in does not work"), "{why}");
    assert_eq!(
        (play.swarm.is_closed(3), play.swarm.is_closed(9)),
        (None, None)
    );
    assert_eq!(moves(&mut play, "q", 2), None);
}

const ANOTHER: &str = "Another model did this piece before";

/// A limit ends the first turn on the new step. The model that goes on has not done the work that
/// failed either.
#[test]
fn a_limit_on_the_new_step_does_not_make_the_work_its_own() {
    let mut play = with_a_check();
    hands_out(&mut play, &[write("p")]);
    moves(&mut play, "p", 2);
    breaks(&mut play, "@p p");
    moves(&mut play, "p", 1);
    breaks(&mut play, "@p p (try 2)");
    assert_eq!(model(&play, "@p p (try 3)"), "one");
    assert!(play.running("@p p (try 3)").prompt.contains(ANOTHER));
    play.fails("@p p (try 3)", stopped(5, "rate_limit"));
    assert_eq!(model(&play, "@p p (try 4)"), "two");
    let brief = &play.running("@p p (try 4)").prompt;
    assert!(brief.contains(ANOTHER), "{brief}");
}

/// A piece that was sent back waits for a place. It goes to another step and back before it starts.
#[test]
fn a_piece_that_came_back_to_its_step_has_the_same_model() {
    let mut play = with_a_check();
    let others: Vec<_> = ["a", "b", "c", "d"]
        .map(|id| writes(id, &[&format!("src/{id}2")]))
        .into();
    hands_out(&mut play, &[vec![write("p")], others].concat());
    // The last of the others takes the place of `p`.
    breaks(&mut play, "@p p");
    assert!(!play.swarm.on_step("p").unwrap().is_busy);
    assert_eq!(moves(&mut play, "p", 2), None);
    assert_eq!(moves(&mut play, "p", 1), None);
    ends(&mut play, "@a a", &["src/a2"]);
    lands(&mut play);
    assert_eq!(model(&play, "@p p (try 2)"), "one");
    let brief = &play.running("@p p (try 2)").prompt;
    assert!(brief.contains("You did this piece before"), "{brief}");
    assert_eq!(kinds(&play), []);
}

/// Both models of the first step are closed and the person is asked. Another step is an answer.
#[test]
fn a_move_to_an_open_model_answers_the_question() {
    let mut play = investigates();
    hands_out(&mut play, &[piece("p", "@p", &[])]);
    play.fails("@p p", stopped(2, "auth"));
    play.fails("@p p (try 2)", stopped(3, "auth"));
    let turn = play.on()[0].0.to_owned();
    play.says(&turn, json!({"plan": "Wait.", "pieces": []}), 4);
    assert_eq!(play.swarm.asking().unwrap().cause, AttentionCause::NoRoute);
    assert_eq!(moves(&mut play, "p", 2), None);
    assert!(play.swarm.asking().is_none());
    assert_eq!(play.on(), [("@p p (try 3)", "three")]);
    // If that one is closed as well, the person is asked again.
    play.fails("@p p (try 3)", stopped(5, "auth"));
    for _ in 0..3 {
        if let Some((label, _)) = play.on().first() {
            let label = (*label).to_owned();
            play.says(&label, json!({"plan": "Wait.", "pieces": []}), 6);
        }
    }
}

#[test]
fn a_move_that_changes_nothing_says_why() {
    let mut play = with_a_check();
    hands_out(&mut play, &[write("p"), write("q")]);
    for (piece, step, part) in [
        ("nobody", 2, "no piece"),
        ("p", 1, "on step 1 already"),
        ("p", 4, "the steps 1 to 3"),
        ("p", 0, "the steps 1 to 3"),
    ] {
        let why = moves(&mut play, piece, step).unwrap();
        assert!(why.contains(part), "{why}");
    }
    // From the last step no move leads to a stronger model, and the reason says what does.
    moves(&mut play, "p", 3);
    for step in [3, 4] {
        let why = moves(&mut play, "p", step).unwrap();
        assert!(why.contains("start a new run"), "{why}");
    }
    // Two terminals show step 1, and both move it. The first one counts.
    let (first, second) = (shift(&play, "one", "q", 2), shift(&play, "two", "q", 3));
    assert_eq!(takes(&mut play, first.clone()), None);
    assert!(play.swarm.shifted(first).is_empty());
    let why = takes(&mut play, second).unwrap();
    assert!(why.contains("but on step 2"), "{why}");
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 1_000, ..ProptestConfig::default() })]
    /// Pieces are moved at any moment. Every turn starts on the step that the piece has by then, no
    /// piece ends twice, and the swarm never stands still.
    #[test]
    fn a_swarm_goes_on_whatever_is_moved(
        has_check in any::<bool>(),
        steps in prop::collection::vec((0u8..10, 1usize..4, any::<bool>()), 70),
    ) {
        let mut play = if has_check { with_a_check() } else { investigates() };
        let mut ids = Vec::<String>::new();
        for (at, (how, to, flag)) in steps.into_iter().enumerate() {
            if matches!(play.actions.last(), Some(Action::Close(_))) {
                break;
            }
            if how < 3 && !ids.is_empty() {
                let id = ids[at % ids.len()].clone();
                let before = play.swarm.on_step(&id);
                let shift = shift(&play, &format!("m{at}"), &id, to);
                let refused = takes(&mut play, shift);
                let can = before.is_ok_and(|on| on.step != to);
                prop_assert_eq!(refused.is_none(), can);
            } else if play.swarm.landing().is_some() {
                lands(&mut play);
            } else if let Some(turn) = play.running.first().cloned() {
                let label = &turn.label;
                match &turn.swarm.as_ref().unwrap().piece {
                    Some(_) if how == 3 => {
                        let code = if flag { "rate_limit" } else { "auth" };
                        play.fails(label, stopped(at as i64, code));
                    }
                    Some(_) if has_check && flag => breaks(&mut play, label),
                    Some(_) if has_check => ends(&mut play, label, &["src/a"]),
                    Some(_) => play.says(label, json!({"summary": "x", "not_done": []}), at as i64),
                    None => {
                        let id = format!("p{at}");
                        let new = if has_check { write(&id) } else { piece(&id, &format!("@{id}"), &[]) };
                        play.says(label, json!({"plan": "x", "pieces": [new]}), at as i64);
                        ids.push(id);
                    }
                }
            } else if let Some(ask) = play.swarm.asking().cloned() {
                if ask.cause == AttentionCause::NoRoute && !ask.held.is_empty() && flag {
                    let shift = shift(&play, &format!("m{at}"), &ask.held[0], to);
                    takes(&mut play, shift);
                } else {
                    let actions = play.swarm.answered(
                        talaria_workflow::swarm::Decision::Rerun,
                        talaria_workflow::journal::ResolutionSource::Operator,
                    );
                    play.take(actions);
                }
            } else {
                let opens = play.swarm.opens_at();
                prop_assert!(opens.is_some(), "it stands still");
                play.passes(opens.unwrap());
            }
            // Whoever starts is on a step of the charter, with a model of it.
            for action in &play.actions {
                let Action::Post { post: Post::Started { piece, step, .. }, .. } = action else {
                    continue;
                };
                let label = play.running.iter().rev().find(|turn| turn.label.contains(&format!(" {piece}")));
                let on = label.and_then(|turn| turn.model.clone()).unwrap();
                let models: &[&str] = [&["one", "two"][..], &["three"], &["four"]][step.unwrap()[0] - 1];
                prop_assert!(models.contains(&&*on), "{on} on {step:?}");
            }
        }
    }
}
