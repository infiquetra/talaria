#![cfg(feature = "fake-gateway")]
//! The person stops one piece: what it has done is kept, and nothing is held against it.
use super::{
    swarm_fallback::{Play, stopped},
    swarm_files::{check_says, coordinator, ends, landed, lands, tells, told, writes},
};
use proptest::prelude::*;
use serde_json::{Value, json};
use talaria_workflow::{
    engine::AgentOutcome,
    journal::{AttentionCause, ResolutionSource},
    swarm::{
        Decision,
        board::Post,
        charter::Charter,
        files::Changed,
        land::{End, Failure, Says},
        route::TurnEnd,
        state::{Action, PieceOutcome},
        wishes::Stop,
    },
};

/// Workers have two steps, and two models on each. The check decides what is joined.
fn options(verifier: bool, turns: u32) -> Value {
    let route = |model: &str| json!({"model": model, "provider": model, "effort": "high"});
    let role = |steps: &[&[&str]]| {
        let step = |models: &&[&str]| models.iter().map(|model| route(model)).collect::<Vec<_>>();
        json!({"tools": ["file"], "ladder": steps.iter().map(step).collect::<Vec<_>>()})
    };
    let mut options = json!({
        "charter": {"goal": "Fix it.", "criteria": ["It is fixed."], "files": {"allowed": ["src/"]}},
        "roles": {
            "coordinator": role(&[&["lead"]]),
            "worker": role(&[&["weak", "other"], &["strong"]]),
        },
        "budget": {"at_once": 3, "turns": turns, "stall": 1},
        "verifier": {"checks": {"quick": "test"}},
    });
    if verifier {
        options["roles"]["verifier"] = role(&[&["judge"]]);
    }
    options
}
fn play(verifier: bool, turns: u32) -> Play {
    let mut play = Play::with(Charter::parse(&options(verifier, turns)).unwrap(), None);
    lands(&mut play);
    play
}
fn piece(id: &str, file: &str, needs: &[&str]) -> Value {
    let mut piece = writes(id, &[file]);
    piece["needs"] = json!(needs);
    piece
}
fn hands_out(play: &mut Play, pieces: &[Value]) {
    let turn = coordinator(play);
    play.says(&turn, json!({"plan": "Go on.", "pieces": pieces}), 1);
}
/// The person stops a piece, and this is what the board says of it.
fn stops(play: &mut Play, piece: &str) -> Option<String> {
    let stop = Stop {
        id: format!("{piece}-{}", play.actions.len()),
        piece: piece.into(),
    };
    let actions = play.swarm.stopped(stop);
    play.take(actions);
    play.actions.iter().find_map(|action| match action {
        Action::Post {
            post: Post::Stop { refused, .. },
            by,
        } => {
            assert_eq!(by, "you");
            refused.clone()
        }
        _ => None,
    })
}
/// The turn is cut off, and its work is on a branch.
fn is_cut_off(play: &mut Play, label: &str) {
    let end = TurnEnd {
        changed: Some(Changed {
            files: vec!["src/p".into()],
            all: Some("half".into()),
            unknown: None,
        }),
        failure: Some("rate_limit".into()),
        ..stopped(2, "rate_limit")
    };
    let reason = "the person stopped this piece".into();
    play.end_as(label, &AgentOutcome::Failed { reason }, end);
}
fn results(play: &Play) -> Vec<(String, PieceOutcome)> {
    let results = play.actions.iter().filter_map(|action| match action {
        Action::Post {
            post: Post::Result { piece, outcome, .. },
            ..
        } => Some((piece.clone(), *outcome)),
        _ => None,
    });
    results.collect()
}
fn labels(play: &Play) -> Vec<&str> {
    play.on().into_iter().map(|(label, _)| label).collect()
}

/// It ends as stopped, though its end looks like a limit: no other model goes on with it.
#[test]
fn a_piece_at_work_ends_and_no_other_model_goes_on() {
    let mut play = play(false, 20);
    hands_out(&mut play, &[piece("p", "src/p", &[])]);
    let call = play.running("@p p").call_id.clone();
    assert_eq!(play.swarm.call_to_stop("p"), None);
    assert_eq!(stops(&mut play, "p"), None);
    assert_eq!(play.swarm.call_to_stop("p"), Some(&call));
    // Until its turn has ended, its files are not free and nobody hears of it.
    assert_eq!(labels(&play), ["@p p"]);
    is_cut_off(&mut play, "@p p");
    assert_eq!(play.swarm.call_to_stop("p"), None);
    assert_eq!(results(&play), [("p".into(), PieceOutcome::Stopped)]);
    let brief = told(&play);
    for part in [
        "p by @p, stopped by the person",
        "Do not hand out the same work again",
        "half",
    ] {
        assert!(brief.contains(part), "{part}: {brief}");
    }
    // The same work once more is a new piece, on the first step and the first model.
    hands_out(&mut play, &[piece("again", "src/p", &[])]);
    assert_eq!(play.on(), [("@again again", "weak")]);
    assert_eq!(stops(&mut play, "again"), None);
}

/// It was done before the stop reached it.
#[test]
fn a_piece_that_ends_by_itself_first_counts() {
    let mut play = play(false, 20);
    hands_out(&mut play, &[piece("p", "src/p", &[])]);
    assert_eq!(stops(&mut play, "p"), None);
    ends(&mut play, "@p p", &["src/p"]);
    assert_eq!(play.swarm.call_to_stop("p"), None);
    lands(&mut play);
    assert_eq!(results(&play), [("p".into(), PieceOutcome::Completed)]);
    assert!(told(&play).contains("p by @p, completed"));
    // The other way round, the stop says that it came too late.
    let why = stops(&mut play, "p").unwrap();
    assert!(why.contains("ended already"), "{why}");
}

/// If the check then fails with that work, nobody tries it again, and it moves up no step.
#[test]
fn a_stopped_piece_is_not_sent_back_by_the_check() {
    let mut play = play(false, 20);
    hands_out(&mut play, &[piece("p", "src/p", &[])]);
    stops(&mut play, "p");
    ends(&mut play, "@p p", &["src/p"]);
    let landing = play.swarm.landing().cloned().unwrap();
    let failure = Failure {
        exit: Some(1),
        log: "checks/1.log".into(),
        tail: "red".into(),
    };
    let broke = landed(&landing, |_| End::Broke {
        commit: "bad".into(),
        base: "good".into(),
        failure: failure.clone(),
    });
    tells(&mut play, broke);
    assert_eq!(labels(&play), ["coordinator #2"]);
    assert_eq!(results(&play), [("p".into(), PieceOutcome::Completed)]);
    assert!(told(&play).contains("the check passes without it and fails with it"));
}

/// A piece that waits ends at once, and so does one that waits for another try.
#[test]
fn a_piece_that_waits_is_stopped_without_a_turn() {
    let mut play = play(false, 20);
    let pieces = [piece("p", "src/p", &[]), piece("q", "src/p", &[])];
    hands_out(&mut play, &pieces);
    assert_eq!(labels(&play), ["@p p"]);
    assert_eq!(stops(&mut play, "q"), None);
    assert_eq!(play.swarm.call_to_stop("q"), None);
    assert_eq!(results(&play), [("q".into(), PieceOutcome::Stopped)]);
    assert!(labels(&play).contains(&"coordinator #2"));
    assert!(told(&play).contains("q by @q, stopped by the person"));
}

/// Whoever needs its work starts only when the coordinator has heard that it is missing.
#[test]
fn a_piece_that_needs_a_stopped_one_waits_for_the_coordinator() {
    let mut play = play(false, 20);
    let pieces = [piece("p", "src/p", &[]), piece("q", "src/q", &["p"])];
    hands_out(&mut play, &pieces);
    stops(&mut play, "p");
    is_cut_off(&mut play, "@p p");
    assert_eq!(labels(&play), ["coordinator #2"]);
    let brief = told(&play);
    assert!(brief.contains("q needs p"), "{brief}");
    let turn = coordinator(&play);
    let drops = json!({"plan": "x", "pieces": [], "drop": ["q"]});
    play.says(&turn, drops, 3);
    assert_eq!(results(&play), []);
    assert_eq!(labels(&play), ["coordinator #3"]);
}

/// A stop is no round without progress, and it makes nothing done.
#[test]
fn a_stop_neither_stalls_the_swarm_nor_ends_it() {
    for verifier in [false, true] {
        let mut play = play(verifier, 20);
        hands_out(&mut play, &[piece("p", "src/p", &[])]);
        stops(&mut play, "p");
        is_cut_off(&mut play, "@p p");
        assert_eq!(labels(&play), ["coordinator #2"]);
        let next = piece("q", "src/q", &[]);
        hands_out(&mut play, &[next]);
        assert!(play.swarm.asking().is_none(), "{verifier}");
        ends(&mut play, "@q q", &["src/q"]);
        lands(&mut play);
        let turn = coordinator(&play);
        play.says(
            &turn,
            json!({"plan": "x", "done": true, "answer": "Fixed."}),
            4,
        );
        check_says(&mut play, Says::Passed);
        if verifier {
            assert_eq!(labels(&play), ["verifier #1"]);
            let found = json!({"criterion": 1, "says": "met", "looked_at": "src/q", "missing": ""});
            play.says("verifier #1", json!({"criteria": [found]}), 5);
        }
        let result = play.result();
        assert_eq!(result["status"], "done");
        assert_eq!(result["pieces"][0]["outcome"], "stopped");
        assert_eq!(result["pieces"][0]["work"], "half");
    }
}

/// Both models of the workers refuse the sign-in, and the person is asked about these pieces.
fn asks(pieces: &[&str]) -> Play {
    let mut play = play(false, 20);
    let all: Vec<_> = pieces
        .iter()
        .map(|id| piece(id, &format!("src/{id}"), &[]))
        .collect();
    hands_out(&mut play, &all);
    let refused = || TurnEnd {
        unpaid: true,
        ..stopped(2, "auth")
    };
    while let Some(label) = labels(&play).iter().find(|label| label.starts_with('@')) {
        let label = (*label).to_owned();
        play.fails(&label, refused());
    }
    let turn = coordinator(&play);
    play.says(&turn, json!({"plan": "Wait.", "pieces": []}), 3);
    let ask = play.swarm.asking().expect("the person is asked");
    assert_eq!(ask.cause, AttentionCause::NoRoute);
    assert_eq!(ask.held, pieces);
    assert!(labels(&play).is_empty());
    play
}
fn is_withdrawn(play: &Play) -> bool {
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

/// Nobody has to say how work goes on that nobody wants any more.
#[test]
fn a_question_about_a_stopped_piece_goes_away() {
    let mut play = asks(&["p"]);
    assert_eq!(stops(&mut play, "p"), None);
    assert!(play.swarm.asking().is_none() && is_withdrawn(&play));
    assert_eq!(labels(&play), ["coordinator #3"]);
    assert!(told(&play).contains("p by @p, stopped by the person"));
    // The models are as closed as before. Whoever gives out more work is asked again.
    hands_out(&mut play, &[piece("q", "src/q", &[])]);
    assert_eq!(play.swarm.asking().unwrap().held, ["q"]);
}

#[test]
fn a_question_about_two_pieces_stays_for_the_other_one() {
    let mut play = asks(&["p", "q"]);
    assert_eq!(stops(&mut play, "p"), None);
    assert_eq!(play.swarm.asking().unwrap().held, ["q"]);
    assert!(!is_withdrawn(&play) && labels(&play).is_empty());
    assert_eq!(stops(&mut play, "q"), None);
    assert!(play.swarm.asking().is_none() && is_withdrawn(&play));
    assert_eq!(labels(&play), ["coordinator #3"]);
}

/// A piece that needs the stopped one cannot start either, whatever the person would answer.
#[test]
fn a_question_does_not_stay_for_work_that_needs_the_stopped_one() {
    let mut play = play(false, 20);
    let pieces = [piece("p", "src/p", &[]), piece("q", "src/q", &["p"])];
    hands_out(&mut play, &pieces);
    for label in ["@p p", "@p p (try 2)"] {
        play.fails(label, stopped(2, "auth"));
    }
    let turn = coordinator(&play);
    play.says(&turn, json!({"plan": "Wait.", "pieces": []}), 3);
    assert!(play.swarm.asking().is_some());
    stops(&mut play, "p");
    assert!(play.swarm.asking().is_none());
    assert_eq!(labels(&play), ["coordinator #3"]);
}

/// A question about the progress is for the person, whatever they stop meanwhile.
#[test]
fn other_questions_stay() {
    let mut play = play(false, 20);
    let pieces = [piece("p", "src/p", &[]), piece("q", "src/p", &[])];
    hands_out(&mut play, &pieces);
    for round in 0..9 {
        if play.swarm.asking().is_some() {
            break;
        }
        let label = labels(&play)[0].to_owned();
        if label.starts_with('@') {
            ends(&mut play, &label, &["src/p"]);
            lands(&mut play);
        } else {
            hands_out(&mut play, &[piece(&format!("n{round}"), "src/p", &[])]);
        }
    }
    let ask = play.swarm.asking().expect("it stalls").clone();
    assert_eq!(ask.cause, AttentionCause::Stalled);
    let waiting = ask.held[0].clone();
    assert_eq!(stops(&mut play, &waiting), None);
    assert_eq!(play.swarm.asking().unwrap().key, ask.key);
}

#[test]
fn a_stop_that_changes_nothing_says_why() {
    let mut play = play(false, 20);
    hands_out(&mut play, &[piece("p", "src/p", &[])]);
    assert!(stops(&mut play, "nobody").unwrap().contains("no piece"));
    let stop = Stop {
        id: "one".into(),
        piece: "p".into(),
    };
    assert_eq!(play.swarm.stopped(stop.clone()).len(), 1);
    // The same wish is taken once, and another one is told that there was one.
    assert!(play.swarm.stopped(stop).is_empty());
    assert!(stops(&mut play, "p").unwrap().contains("being stopped"));
    ends(&mut play, "@p p", &["src/p"]);
    assert!(play.swarm.landing().is_some());
    let why = stops(&mut play, "p").unwrap();
    assert!(why.contains("is being joined"), "{why}");
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 1_000, ..ProptestConfig::default() })]
    /// Pieces are stopped at any moment. The swarm never stands still for that, every piece ends
    /// once, and a stopped one is never started again.
    #[test]
    fn a_swarm_goes_on_whatever_is_stopped(
        verifier in any::<bool>(),
        turns in 4u32..14,
        steps in prop::collection::vec((0u8..10, 0u8..4, any::<bool>()), 90),
    ) {
        let mut play = play(verifier, turns);
        let (mut ids, mut ended, mut halted) = (Vec::<String>::new(), Vec::new(), Vec::new());
        for (at, (how, stops_now, flag)) in steps.into_iter().enumerate() {
            ended.extend(results(&play).into_iter().map(|(piece, _)| piece));
            for turn in play.actions.iter().filter_map(|action| match action {
                Action::Start(turn) => turn.swarm.as_ref()?.piece.clone(),
                _ => None,
            }) {
                prop_assert!(!halted.contains(&turn), "{turn} was started again");
            }
            let mut once = ended.clone();
            once.sort();
            once.dedup();
            prop_assert_eq!(once.len(), ended.len(), "{:?}", ended);
            if let Some(Action::Close(_)) = play.actions.last() {
                break;
            }
            // A landing adds to what was there before.
            play.actions.clear();
            if stops_now == 0 && !ids.is_empty() {
                let id = ids[usize::from(how) % ids.len()].clone();
                if stops(&mut play, &id).is_none() {
                    halted.push(id);
                }
                continue;
            }
            if let Some(landing) = play.swarm.landing() {
                match landing.check {
                    Some(_) if flag => check_says(&mut play, Says::Passed),
                    _ => lands(&mut play),
                }
                continue;
            }
            let Some(turn) = play.running.first().cloned() else {
                // A question that is only about pieces goes with the last of them, so stopping
                // is a way on as well.
                let held = play.swarm.asking().filter(|ask| {
                    ask.cause == AttentionCause::NoRoute && !ask.held.is_empty()
                });
                if let Some(id) = held.filter(|_| flag).map(|ask| ask.held[0].clone()) {
                    prop_assert_eq!(stops(&mut play, &id), None);
                    halted.push(id.clone());
                    let gone = |ask: &talaria_workflow::swarm::Asked| !ask.held.contains(&id);
                    prop_assert!(play.swarm.asking().is_none_or(gone));
                    let goes_on = !play.running.is_empty()
                        || play.swarm.asking().is_some()
                        || play.swarm.landing().is_some()
                        || play.swarm.opens_at().is_some()
                        || matches!(play.actions.last(), Some(Action::Close(_)));
                    prop_assert!(goes_on, "it stands still after {id}");
                    continue;
                }
                match (play.swarm.asking().is_some(), play.swarm.opens_at()) {
                    (true, _) => {
                        let actions = play.swarm.answered(Decision::Rerun, ResolutionSource::Operator);
                        play.take(actions);
                    }
                    (_, Some(at)) => play.passes(at),
                    (false, None) => return Err(TestCaseError::fail("it stands still")),
                }
                continue;
            };
            let place = turn.swarm.as_ref().unwrap();
            match (how, &place.piece) {
                (0, _) => {
                    let code = if flag { "rate_limit" } else { "auth" };
                    play.fails(&turn.label, stopped(at as i64 + 1, code));
                }
                (1..=5, Some(piece)) if play.swarm.call_to_stop(piece).is_some() => {
                    is_cut_off(&mut play, &turn.label);
                }
                (_, Some(_)) => ends(&mut play, &turn.label, &["src/p"]),
                (_, None) if place.member == "verifier" => {
                    let found = json!({"criterion": 1, "says": if flag { "met" } else { "not_met" }, "looked_at": "x", "missing": "y"});
                    play.says(&turn.label, json!({"criteria": [found]}), at as i64);
                }
                (1..=6, None) => {
                    let id = format!("p{at}");
                    let file = if flag { "src/p" } else { "src/q" };
                    hands_out(&mut play, &[piece(&id, file, &[])]);
                    ids.push(id);
                }
                (_, None) => {
                    let label = turn.label.clone();
                    play.says(&label, json!({"plan": "x", "done": true, "answer": "Fixed."}), at as i64);
                }
            }
        }
    }
}
