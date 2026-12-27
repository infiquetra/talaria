#![cfg(feature = "fake-gateway")]
//! The verifier: when it is asked, what its verdict decides, and when the person is asked instead.
use super::{
    swarm_fallback::{HOUR, Play, stopped},
    swarm_files::{changes, coordinator, ends, lands, told, writes},
};
use proptest::prelude::*;
use serde_json::{Value, json};
use talaria_workflow::{
    engine::{AgentOutcome, BudgetSnapshot},
    journal::{AttentionCause, ResolutionSource},
    swarm::{Decision, charter::Charter, land::Kind, state::Action},
};

/// A swarm with two criteria, in which `two` can judge when `one` cannot.
fn options(files: bool, turns: u32) -> Value {
    let route = |model: &str| json!({"model": model, "provider": model, "effort": "high"});
    let role = |models: &[&str]| {
        let routes: Vec<_> = models.iter().map(|model| route(model)).collect();
        json!({"tools": ["file"], "ladder": [routes]})
    };
    let mut options = json!({
        "charter": {"goal": "Fix it.", "criteria": ["It is fixed.", "It is tested."]},
        "roles": {
            "coordinator": role(&["lead"]),
            "worker": role(&["worker"]),
            "verifier": role(&["one", "two"]),
        },
        "budget": {"at_once": 4, "turns": turns},
    });
    if files {
        options["charter"]["files"] = json!({"allowed": ["src/"]});
    }
    options
}
fn play(files: bool, turns: u32) -> Play {
    Play::with(Charter::parse(&options(files, turns)).unwrap(), None)
}
fn hands_out(play: &mut Play, id: &str) {
    let turn = coordinator(play);
    let piece = writes(id, &["src/a"]);
    play.says(&turn, json!({"plan": "Go on.", "pieces": [piece]}), 1);
}
/// A piece changes a file, and that lands.
fn works(play: &mut Play, id: &str) {
    hands_out(play, id);
    ends(play, &format!("@{id} {id}"), &["src/a"]);
    lands(play);
}
fn is_done(play: &mut Play, answer: &str) {
    let turn = coordinator(play);
    play.says(
        &turn,
        json!({"plan": "x", "done": true, "answer": answer}),
        2,
    );
}
fn verdict(first: &str, second: &str) -> Value {
    json!({"criteria": [
        {"criterion": 1, "says": first, "looked_at": "src/a", "missing": ""},
        {"criterion": 2, "says": second, "looked_at": "cargo test", "missing": "There is no test."},
    ]})
}
fn judges(play: &mut Play, label: &str, second: &str) {
    play.says(label, verdict("met", second), 3);
}
fn answers(play: &mut Play, answer: Decision) {
    let actions = play.swarm.answered(answer, ResolutionSource::Operator);
    play.take(actions);
}
fn labels(play: &Play) -> Vec<&str> {
    play.on().into_iter().map(|(label, _)| label).collect()
}
fn asks(play: &Play) -> &str {
    let ask = play.swarm.asking().expect("a question");
    assert_eq!(ask.cause, AttentionCause::NotMet);
    assert!(play.running.is_empty());
    &ask.reason
}

#[test]
fn the_work_is_done_when_the_verifier_sees_every_criterion_as_met() {
    let mut play = play(true, 20);
    works(&mut play, "p");
    is_done(&mut play, "I think so.");
    assert_eq!(play.on(), [("verifier #1", "one")]);
    let turn = play.running("verifier #1");
    let place = turn.swarm.as_ref().unwrap();
    assert_eq!((&*place.member, &place.piece), ("verifier", &None));
    assert_eq!(place.start.as_deref(), Some("tip-1"));
    for part in ["> It is tested.", "git diff start tip-1"] {
        assert!(turn.prompt.contains(part), "{part}: {}", turn.prompt);
    }
    // What the others think of it would lead its look.
    for part in ["I think so", "Go on.", "@p"] {
        assert!(!turn.prompt.contains(part), "{part}: {}", turn.prompt);
    }
    judges(&mut play, "verifier #1", "met");
    let result = play.result();
    assert_eq!(result["status"], "done");
    let verdict = &result["verdict"];
    assert_eq!(verdict["criteria"][1]["says"], "met");
    assert_eq!(verdict["accepted_by_you"], false);
}

#[test]
fn what_is_not_met_goes_back_to_the_coordinator_once() {
    let mut play = play(true, 20);
    works(&mut play, "p");
    is_done(&mut play, "Fixed.");
    judges(&mut play, "verifier #1", "not_met");
    let brief = told(&play);
    for part in [
        "Criterion 2: not met.",
        "> There is no test.",
        "> cargo test",
    ] {
        assert!(brief.contains(part), "{part}: {brief}");
    }
    assert!(!brief.contains("Criterion 1: "), "{brief}");
    works(&mut play, "q");
    is_done(&mut play, "Fixed.");
    // Other work, so another verdict. After the second no the person decides.
    judges(&mut play, "verifier #2", "cannot_tell");
    let reason = asks(&play).to_owned();
    assert!(
        reason.contains("2 (It is tested.): cannot tell"),
        "{reason}"
    );
    assert!(!reason.contains("1 (It is fixed.)"), "{reason}");
    // It goes on, with two more verdicts before the next question.
    answers(&mut play, Decision::Rerun);
    for number in [3, 4] {
        works(&mut play, &format!("r{number}"));
        is_done(&mut play, "Fixed.");
        assert!(play.swarm.asking().is_none());
        judges(&mut play, &format!("verifier #{number}"), "not_met");
    }
    asks(&play);
}

#[test]
fn the_same_work_is_not_judged_twice() {
    for files in [true, false] {
        let mut play = play(files, 20);
        if files {
            works(&mut play, "p");
        }
        is_done(&mut play, "Fixed.");
        judges(&mut play, "verifier #1", "not_met");
        is_done(&mut play, "Fixed.");
        asks(&play);
        // For a swarm that only investigates, the answer is the work.
        answers(&mut play, Decision::Rerun);
        is_done(&mut play, "Fixed, and here is why.");
        match files {
            true => drop(asks(&play)),
            false => assert_eq!(labels(&play), ["verifier #2"]),
        }
    }
}

#[test]
fn an_investigation_is_judged_by_its_answer() {
    let mut play = play(false, 20);
    is_done(&mut play, "It is in src/a.");
    let brief = &play.running("verifier #1").prompt;
    assert!(brief.contains("> It is in src/a."), "{brief}");
    assert!(brief.contains("check it against the project"), "{brief}");
}

#[test]
fn the_person_can_take_the_work_as_it_is_or_end_it() {
    for (answer, status, accepted) in [
        (Decision::Accept, "done", true),
        (Decision::Fail, "stuck", false),
    ] {
        let mut play = play(true, 20);
        works(&mut play, "p");
        is_done(&mut play, "Fixed.");
        judges(&mut play, "verifier #1", "not_met");
        is_done(&mut play, "Fixed.");
        asks(&play);
        answers(&mut play, answer);
        let result = play.result();
        assert_eq!(result["status"], status);
        let verdict = &result["verdict"];
        assert_eq!(verdict["accepted_by_you"], accepted);
        assert_eq!(verdict["criteria"][1]["says"], "not_met");
        assert_eq!(verdict["criteria"][1]["missing"], "There is no test.");
        assert!(result["reason"].to_string().contains("It is tested."));
    }
}

/// A verdict is about one commit. After other work nobody has judged the criteria.
#[test]
fn an_old_verdict_says_nothing_of_later_work() {
    let mut play = play(true, 8);
    works(&mut play, "p");
    is_done(&mut play, "Fixed.");
    judges(&mut play, "verifier #1", "not_met");
    works(&mut play, "q");
    let turn = coordinator(&play);
    play.says(&turn, json!({"plan": "x", "answer": "Not yet."}), 4);
    let result = play.result();
    assert_eq!(result["status"], "stuck");
    assert_eq!(result["verdict"]["criteria"][0]["says"], "not_judged");
}

/// Finished work must not end without a verdict only because the workers had all the turns.
#[test]
fn one_turn_is_kept_for_the_verdict() {
    let mut play = play(true, 4);
    works(&mut play, "p");
    let turn = coordinator(&play);
    let brief = told(&play);
    assert!(brief.contains("This is your final turn"), "{brief}");
    assert!(brief.contains("yours included: 1 of 3"), "{brief}");
    play.says(
        &turn,
        json!({"plan": "x", "done": true, "answer": "Fixed."}),
        2,
    );
    assert_eq!(labels(&play), ["verifier #1"]);
    // Nobody could mend it any more.
    judges(&mut play, "verifier #1", "not_met");
    asks(&play);
    let few = Charter::parse(&options(true, 2)).unwrap_err();
    assert!(few.contains("kept for its verdict"), "{few}");
}

/// The coordinator had no final turn yet, and after the verdict there is none left for it.
#[test]
fn finished_work_without_a_turn_to_mend_it_is_the_persons_to_decide() {
    for (answer, status) in [
        (Decision::Accept, "done"),
        (Decision::Fail, "stuck"),
        (Decision::Rerun, "stuck"),
    ] {
        let mut play = play(true, 5);
        works(&mut play, "p");
        is_done(&mut play, "Fixed.");
        judges(&mut play, "verifier #1", "not_met");
        let hint = ". No turn is left to mend it, so accept or fail.";
        assert!(asks(&play).ends_with(hint), "{}", asks(&play));
        answers(&mut play, answer);
        let result = play.result();
        assert_eq!(result["status"], status);
        let reason = result["reason"].as_str().unwrap();
        assert!(!reason.contains("accept or fail"), "{reason}");
        if answer == Decision::Rerun {
            let all = "used all of the turns that it had for the work, 4 of its 5, before";
            assert!(reason.contains(all), "{reason}");
        }
    }
}

#[test]
fn without_a_turn_for_the_verdict_the_question_says_so() {
    let mut play = play(true, 4);
    works(&mut play, "p");
    is_done(&mut play, "Fixed.");
    play.says("verifier #1", json!("All is well."), 3);
    let hint = ". No turn is left for a verdict, so accept or fail.";
    assert!(asks(&play).ends_with(hint), "{}", asks(&play));
    answers(&mut play, Decision::Rerun);
    assert!(asks(&play).ends_with(hint), "{}", asks(&play));
}

#[test]
fn a_verifier_without_a_verdict_gets_one_more_turn() {
    let mut play = play(true, 20);
    works(&mut play, "p");
    is_done(&mut play, "Fixed.");
    play.says("verifier #1", json!("All is well."), 3);
    let reason = "It crashed.".into();
    play.end_as(
        "verifier #2",
        &AgentOutcome::Failed { reason },
        Default::default(),
    );
    assert!(asks(&play).contains("came to no verdict: its turn failed"));
    answers(&mut play, Decision::Rerun);
    judges(&mut play, "verifier #3", "met");
    assert_eq!(play.result()["status"], "done");
}

#[test]
fn a_limit_moves_the_verdict_to_the_next_model() {
    let mut play = play(true, 20);
    works(&mut play, "p");
    is_done(&mut play, "Fixed.");
    play.fails("verifier #1", stopped(3, "rate_limit"));
    assert_eq!(play.on(), [("verifier #1 (try 2)", "two")]);
    play.fails("verifier #1 (try 2)", stopped(4, "auth"));
    // One of them opens again by itself.
    let ask = play.swarm.asking().map(|ask| (ask.cause, ask.until_ms));
    match ask {
        Some((cause, _)) => {
            assert_eq!(cause, AttentionCause::NoRoute);
            answers(&mut play, Decision::Rerun);
        }
        None => play.passes(play.swarm.opens_at().unwrap_or(HOUR)),
    }
    let label = labels(&play)[0].to_owned();
    judges(&mut play, &label, "met");
    assert_eq!(play.result()["status"], "done");
}

/// The part of the budget that is kept back is also for the verdict.
#[test]
fn a_low_budget_still_pays_for_the_verdict() {
    let left = |spent| BudgetSnapshot {
        tokens_total: Some(100),
        tokens_spent: spent,
        ..BudgetSnapshot::default()
    };
    let charter = Charter::parse(&options(false, 20)).unwrap();
    let mut play = Play::with(charter, Some(left(0)));
    play.swarm.read_budget(Some(left(90)));
    is_done(&mut play, "It is in src/a.");
    assert_eq!(labels(&play), ["verifier #1"]);
    play.swarm.read_budget(Some(left(100)));
    judges(&mut play, "verifier #1", "not_met");
    assert!(play.swarm.paused().is_some() && play.running.is_empty());
}

/// `q` needs work that is not joined, and only the coordinator can say what becomes of it. That the
/// verifier has a turn changes nothing.
#[test]
fn a_piece_that_waits_goes_on_waiting_while_the_verifier_works() {
    let left = |spent, total| BudgetSnapshot {
        tokens_total: Some(total),
        tokens_spent: spent,
        ..BudgetSnapshot::default()
    };
    let charter = Charter::parse(&options(true, 20)).unwrap();
    let mut play = Play::with(charter, Some(left(0, 100)));
    let mut later = writes("q", &["src/b"]);
    later["needs"] = json!(["p"]);
    let turn = coordinator(&play);
    let pieces = json!([writes("p", &["src/a"]), later]);
    play.says(&turn, json!({"plan": "x", "pieces": pieces}), 1);
    play.swarm.read_budget(Some(left(90, 100)));
    // A file that the charter does not allow, so nothing of it is joined.
    changes(&mut play, "@p p", &["README.md"]);
    assert_eq!(labels(&play), ["coordinator #2"]);
    is_done(&mut play, "As good as it gets.");
    assert_eq!(labels(&play), ["verifier #1"]);
    judges(&mut play, "verifier #1", "not_met");
    assert!(play.swarm.paused().is_some());
    // With more to spend the coordinator has the word first.
    let actions = play.swarm.change_budget(left(90, 1_000));
    play.take(actions);
    assert!(
        labels(&play).contains(&"coordinator #3"),
        "{:?}",
        labels(&play)
    );
    assert!(told(&play).contains("Criterion 2: not met."));
}

/// The check comes first. A verdict on work that fails it would be paid for nothing.
#[test]
fn work_that_fails_the_last_check_is_not_judged() {
    let mut options = options(true, 20);
    options["verifier"] = json!({"checks": {"all": "test"}});
    let mut play = Play::with(Charter::parse(&options).unwrap(), None);
    lands(&mut play);
    is_done(&mut play, "Fixed.");
    let check = play.swarm.landing().unwrap().check.as_ref().unwrap();
    assert_eq!(check.kind, Kind::All);
    assert!(play.running.is_empty());
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 1_000, ..ProptestConfig::default() })]
    /// Turns end in every way, and the person gives every answer. Something always runs, lands, opens
    /// or asks until the swarm is closed, no more turns are paid for than the charter allows, and only
    /// a verdict that everything is met or the person makes it done.
    #[test]
    fn a_judged_swarm_never_stands_still(
        files in any::<bool>(),
        turns in 3u32..12,
        steps in prop::collection::vec((0u8..10, 0u8..4, any::<bool>()), 80),
    ) {
        let mut play = play(files, turns);
        let (mut paid, mut met, mut now) = (0, false, 1);
        // The coordinator said done, the verdict was no, and nobody has said anything since.
        let mut finished = false;
        for (at, (how, answer, flag)) in steps.into_iter().enumerate() {
            now += 1;
            if let Some(Action::Close(closed)) = play.actions.last() {
                let result = &closed.result;
                let accepted = result["verdict"]["accepted_by_you"] == true;
                prop_assert_eq!(result["status"] == "done", met || accepted, "{}", result);
                prop_assert!(paid <= turns, "{paid} of {turns}");
                prop_assert!(!finished, "nobody was asked: {}", result);
                break;
            }
            if play.swarm.landing().is_some() {
                lands(&mut play);
                continue;
            }
            let Some(turn) = play.running.first().cloned() else {
                finished = false;
                let answer = match answer {
                    0 => Decision::Fail,
                    1 => Decision::Accept,
                    _ => Decision::Rerun,
                };
                let ask = play.swarm.asking().map(|ask| ask.cause);
                match (ask, play.swarm.opens_at()) {
                    (Some(AttentionCause::NotMet), _) => answers(&mut play, answer),
                    (Some(_), _) => answers(&mut play, Decision::Rerun),
                    (None, Some(at)) => play.passes(at),
                    (None, None) => return Err(TestCaseError::fail("it stands still")),
                }
                continue;
            };
            paid += 1;
            finished = false;
            let place = turn.swarm.as_ref().unwrap();
            match (how, &place.piece) {
                (0, _) => {
                    paid -= u32::from(flag);
                    play.fails(&turn.label, talaria_workflow::swarm::route::TurnEnd {
                        unpaid: flag,
                        ..stopped(now, "rate_limit")
                    });
                }
                (1, _) => play.says(&turn.label, json!("Well."), now),
                (_, Some(_)) => ends(&mut play, &turn.label, if files { &["src/a"] } else { &[] }),
                (_, None) if place.member == "verifier" => {
                    met = how > 6;
                    finished = !met;
                    play.says(&turn.label, verdict("met", if met { "met" } else { "not_met" }), now);
                }
                (2..=5, None) => {
                    let piece = writes(&format!("p{at}"), if files { &["src/a"] } else { &[] });
                    play.says(&turn.label, json!({"plan": "x", "pieces": [piece]}), now);
                }
                (_, None) => {
                    let says = json!({"plan": "x", "done": true, "answer": format!("It is {flag}.")});
                    play.says(&turn.label, says, now);
                }
            }
        }
    }
}
