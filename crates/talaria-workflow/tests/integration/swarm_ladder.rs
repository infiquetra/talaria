#![cfg(feature = "fake-gateway")]
//! The steps of a ladder: what moves work up to a stronger model, and what does not.
use super::{
    swarm_fallback::{HOUR, Play, at, moved, stopped},
    swarm_files::{
        changed, coordinator, ends, failure, landed, lands, posted, tells, told, writes,
    },
    swarm_journal::piece,
};
use serde_json::{Value, json};
use talaria_workflow::{
    engine::AgentOutcome,
    swarm::{
        board::Post,
        charter::Charter,
        land::End,
        route::{Move, TurnEnd},
        state::Action,
    },
};

/// Workers have `one`, or `two`, then `three`, and then `four`. The check is `quick`, if any.
pub(super) fn charter(checks: Value) -> Charter {
    let route = |model: &str| json!({"model": model, "provider": model, "effort": "high"});
    let worker = json!([
        [route("one"), route("two")],
        [route("three")],
        [route("four")]
    ]);
    let mut options = json!({
        "charter": {"goal": "Fix it.", "criteria": ["It is fixed."]},
        "roles": {
            "coordinator": {"tools": ["file"], "ladder": [[route("lead")]]},
            "worker": {"tools": ["file"], "ladder": worker},
        },
        "budget": {"at_once": 4},
    });
    if !checks.is_null() {
        options["charter"]["files"] = json!({"allowed": ["src/"]});
        options["verifier"] = json!({"checks": checks});
    }
    Charter::parse(&options).unwrap()
}
pub(super) fn investigates() -> Play {
    Play::with(charter(Value::Null), None)
}
pub(super) fn with_a_check() -> Play {
    let mut play = Play::with(charter(json!({"quick": "test"})), None);
    lands(&mut play);
    play
}
pub(super) fn hands_out(play: &mut Play, pieces: &[Value]) {
    let turn = coordinator(play);
    play.says(&turn, json!({"plan": "Go on.", "pieces": pieces}), 1);
}
fn stronger(id: &str, from: &str, why: &str) -> Value {
    let mut piece = piece(id, &format!("@{id}"), &[]);
    (piece["from"], piece["stronger"]) = (json!(from), json!(why));
    piece
}
/// The check fails with the work of this turn and passes without it.
pub(super) fn breaks(play: &mut Play, label: &str) {
    ends(play, label, &["src/a"]);
    let landing = play.swarm.landing().unwrap().clone();
    let broke = |_: &str| End::Broke {
        commit: "failed".into(),
        base: "before".into(),
        failure: failure(),
    };
    tells(play, landed(&landing, broke));
}
pub(super) fn model<'a>(play: &'a Play, label: &str) -> &'a str {
    play.running(label).model.as_deref().unwrap()
}
/// The step that the turn which has just started is on.
pub(super) fn step(play: &Play) -> [usize; 2] {
    let mut steps = play.actions.iter().rev().filter_map(|action| match action {
        Action::Post {
            post: Post::Started { step, .. },
            ..
        } => *step,
        _ => None,
    });
    steps.next().unwrap()
}
/// Who wrote the lines that say that work moved up.
fn movers(play: &Play) -> Vec<&str> {
    let by = play.actions.iter().filter_map(|action| match action {
        Action::Post {
            by,
            post: Post::Route { kind: Move::Up, .. },
        } => Some(&**by),
        _ => None,
    });
    by.collect()
}

#[test]
fn a_piece_moves_up_when_the_check_has_failed_twice_with_it() {
    let mut play = with_a_check();
    hands_out(&mut play, &[writes("p", &["src/a"])]);
    let tries = [
        ("@p p", "one", 1, vec![]),
        ("@p p (try 2)", "one", 1, vec![]),
        (
            "@p p (try 3)",
            "three",
            2,
            vec![moved("p", "one", "three", "check_failed")],
        ),
        ("@p p (try 4)", "three", 2, vec![]),
        (
            "@p p (try 5)",
            "four",
            3,
            vec![moved("p", "three", "four", "check_failed")],
        ),
        ("@p p (try 6)", "four", 3, vec![]),
    ];
    for (label, on, at, moves) in tries {
        assert_eq!((model(&play, label), step(&play)), (on, [at, 3]), "{label}");
        assert_eq!(play.moved(), moves, "{label}");
        assert!(movers(&play).iter().all(|by| *by == "runner"));
        let brief = &play.running(label).prompt;
        // It goes on with the work that failed, and knows whose that is.
        assert_eq!(
            brief.contains("Another model did this piece before"),
            !moves.is_empty()
        );
        assert_eq!(brief.contains("> it is red"), label != "@p p", "{brief}");
        breaks(&mut play, label);
    }
    let result = posted(&play, "p").unwrap();
    let why = result["not_landed"].as_str().unwrap();
    assert!(why.contains("after 6 tries"), "{why}");
    let brief = told(&play);
    assert!(brief.contains("### p by @p, completed, step 3"), "{brief}");

    // Handed out again, it does not begin with what has already failed.
    let mut again = writes("again", &["src/a"]);
    again["from"] = json!("p");
    hands_out(&mut play, &[again, writes("other", &["src/b"])]);
    assert_eq!(model(&play, "@again again"), "four");
    assert_eq!(model(&play, "@other other"), "one");
    assert_eq!(play.moved(), []);
}

/// Whoever says that the piece does not allow to mend it needs another piece, and no stronger model.
#[test]
fn work_that_its_worker_cannot_mend_goes_to_the_coordinator() {
    for (first, second, tries) in [(false, true, 2), (true, true, 2), (true, false, 3)] {
        let mut play = with_a_check();
        hands_out(&mut play, &[writes("p", &["src/a"])]);
        for (label, is_stuck) in [("@p p", first), ("@p p (try 2)", second)] {
            let left = is_stuck.then_some("It needs docs/b.");
            let says = json!({"summary": "Changed.", "not_done": Vec::from_iter(left)});
            let end = TurnEnd {
                changed: Some(changed(&["src/a"])),
                ..at(2)
            };
            play.end_as(label, &AgentOutcome::Completed(says), end);
            let landing = play.swarm.landing().unwrap().clone();
            let broke = |_: &str| End::Broke {
                commit: "failed".into(),
                base: "before".into(),
                failure: failure(),
            };
            tells(&mut play, landed(&landing, broke));
        }
        let result = posted(&play, "p");
        assert_eq!(result.is_some(), tries == 2);
        match result {
            None => assert_eq!(model(&play, "@p p (try 3)"), "three"),
            Some(result) => {
                let why = result["not_landed"].as_str().unwrap();
                assert!(why.contains("after 2 tries"), "{why}");
                assert_eq!(result["not_done"], json!(["It needs docs/b."]));
                assert!(told(&play).contains("It needs docs/b."));
                assert_eq!(play.moved(), []);
            }
        }
    }
}

/// A limit says nothing about the work, so it goes on beside and not above.
#[test]
fn a_limit_moves_nothing_up() {
    let mut play = with_a_check();
    hands_out(
        &mut play,
        &[writes("p", &["src/a"]), writes("q", &["src/b"])],
    );
    play.fails(
        "@p p",
        TurnEnd {
            until_ms: Some(HOUR),
            ..stopped(2, "rate_limit")
        },
    );
    assert_eq!(model(&play, "@p p (try 2)"), "two");
    assert_eq!(step(&play), [1, 3]);
    play.fails(
        "@p p (try 2)",
        TurnEnd {
            until_ms: Some(2 * HOUR),
            ..stopped(3, "rate_limit")
        },
    );
    assert!(play.on().iter().all(|(label, _)| !label.starts_with("@p")));
    play.passes(HOUR);
    assert_eq!(model(&play, "@p p (try 3)"), "one");
    // After a move up the models of the lower step do not count any more, nor what failed there.
    breaks(&mut play, "@p p (try 3)");
    play.passes(3 * HOUR);
    breaks(&mut play, "@p p (try 2)");
    let (label, on) = play
        .on()
        .into_iter()
        .find(|(label, _)| label.starts_with("@p"))
        .unwrap();
    assert_eq!((on, step(&play)), ("three", [2, 3]), "{label}");
}

#[test]
fn the_coordinator_moves_work_up_with_a_reason() {
    let mut play = investigates();
    assert!(told(&play).contains("Workers have 3 steps of models, the weakest first: step 1 is one on one, effort high, or two on two, effort high; step 2 is"));
    hands_out(&mut play, &[piece("p", "@p", &[])]);
    play.reports("@p p", 2);
    for (from, id, on) in [("p", "p2", "three"), ("p2", "p3", "four")] {
        hands_out(&mut play, &[stronger(id, from, "It only guessed.")]);
        let label = format!("@{id} {id}");
        assert_eq!(model(&play, &label), on);
        let before = if from == "p" { "one" } else { "three" };
        assert_eq!(play.moved(), [moved(id, before, on, "It only guessed.")]);
        assert_eq!(movers(&play), ["coordinator"]);
        play.reports(&label, 3);
    }
    // Without the word a piece that follows starts at the first step.
    let mut plain = piece("plain", "@plain", &[]);
    plain["from"] = json!("p3");
    hands_out(&mut play, &[plain]);
    assert_eq!(model(&play, "@plain plain"), "one");
}

#[test]
fn nobody_moves_up_without_a_result_that_shows_the_need() {
    let mut play = investigates();
    let pieces = ["done", "limited", "broken"].map(|id| piece(id, &format!("@{id}"), &[]));
    hands_out(&mut play, &pieces);
    play.reports("@done done", 2);
    // It failed on both models of its step because of these.
    play.fails("@limited limited", stopped(3, "overloaded"));
    play.fails("@limited limited (try 2)", stopped(4, "overloaded"));
    let reason = "its context is full".into();
    play.end_as("@broken broken", &AgentOutcome::Failed { reason }, at(5));
    for (from, why) in [
        ("limited", "limited has no result of its own"),
        // It is new itself, so nobody has worked on it.
        ("works", "`from` names no piece"),
    ] {
        let next = stronger("next", from, "Better.");
        let works = piece("works", "@works", &[]);
        hands_out(&mut play, &[works, next]);
        let brief = told(&play);
        assert!(brief.contains("nothing in it counts"), "{from}: {brief}");
        assert!(brief.contains(why), "{from}: {brief}");
    }
    hands_out(&mut play, &[stronger("top", "broken", "It lost its way.")]);
    assert_eq!(model(&play, "@top top"), "three");
    play.reports("@top top", 7);
    hands_out(&mut play, &[stronger("next", "goal", "It is hard.")]);
    assert!(told(&play).contains("`from` names no piece"));
    hands_out(&mut play, &[stronger("top2", "top", "It lost its way.")]);
    play.reports("@top2 top2", 8);
    hands_out(&mut play, &[stronger("top3", "top2", "It lost its way.")]);
    assert!(told(&play).contains("top2 already had the strongest ones"));
}

/// One step has nothing above it, so the coordinator is not asked, and what it says all the same
/// costs no turn.
#[test]
fn a_swarm_with_one_step_knows_no_stronger_model() {
    let mut one = charter(Value::Null);
    one.roles.worker.ladder.truncate(1);
    for (charter, is_offered) in [(one, false), (charter(Value::Null), true)] {
        let play = Play::with(charter, None);
        let turn = play.running("coordinator #1");
        let schema = turn.schema.as_ref().unwrap().to_string();
        assert_eq!(schema.contains("stronger"), is_offered);
        assert_eq!(turn.prompt.contains("steps of models"), is_offered);
        if !is_offered {
            let mut play = play;
            hands_out(&mut play, &[stronger("p", "goal", "Hard.")]);
            assert_eq!(model(&play, "@p p"), "one");
            assert!(posted_steps(&play).is_empty());
        }
    }
}
fn posted_steps(play: &Play) -> Vec<Value> {
    let posts = play.actions.iter().filter_map(|action| match action {
        Action::Post { post, .. } => Some(json!(post)["step"].clone()),
        _ => None,
    });
    posts.filter(|step| !step.is_null()).collect()
}

#[test]
fn a_ladder_that_leads_nowhere_is_refused() {
    let told = |role: &str, ladder: Value| {
        let mut options = json!({
            "charter": {"goal": "g", "criteria": ["c"]},
            "roles": {
                "coordinator": {"tools": ["file"], "ladder": [["a"]]},
                "worker": {"tools": ["file"], "ladder": [["a"]]},
            },
        });
        options["roles"][role]["ladder"] = ladder;
        Charter::parse(&options).err().unwrap_or_default()
    };
    let route = |effort: &str| json!({"model": "m", "provider": "p", "effort": effort});
    assert_eq!(told("worker", json!([["a"], ["b"], ["c"], ["d"]])), "");
    // More effort is a step as well.
    assert_eq!(told("worker", json!([[route("low")], [route("high")]])), "");
    for (role, ladder, why) in [
        (
            "worker",
            json!([["a"], ["b"], ["c"], ["d"], ["e"]]),
            "at most 4 steps",
        ),
        (
            "worker",
            json!([["a"], ["b", "a"]]),
            "names tier a on two steps",
        ),
        (
            "coordinator",
            json!([["a"], ["b"]]),
            "only the work of a worker can move up",
        ),
    ] {
        let told = told(role, ladder);
        assert!(told.contains(why), "{told}");
    }
}
