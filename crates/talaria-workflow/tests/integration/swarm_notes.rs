#![cfg(feature = "fake-gateway")]
//! What the person tells a swarm while it runs: who reads it and when, and what happens to a note
//! that nobody reads.
use super::{
    swarm_fallback::{Play, stopped},
    swarm_files::{coordinator, ends, lands, told, writes},
};
use proptest::prelude::*;
use serde_json::{Value, json};
use talaria_workflow::{
    engine::BudgetSnapshot,
    journal::{AttentionCause, ResolutionSource},
    swarm::{
        Decision,
        board::Post,
        charter::Charter,
        notes::{LONGEST, Note, Reader},
        state::Action,
    },
};

fn options(verifier: bool, turns: u32) -> Value {
    let route = |model: &str| json!({"model": model, "provider": model, "effort": "high"});
    let role = |models: &[&str]| {
        let routes: Vec<_> = models.iter().map(|model| route(model)).collect();
        json!({"tools": ["file"], "ladder": [routes]})
    };
    let mut options = json!({
        "charter": {"goal": "Fix it.", "criteria": ["It is fixed."], "files": {"allowed": ["src/"]}},
        "roles": {"coordinator": role(&["lead", "other"]), "worker": role(&["worker", "other"])},
        "budget": {"at_once": 4, "turns": turns},
    });
    if verifier {
        options["roles"]["verifier"] = role(&["judge"]);
    }
    options
}
fn play(verifier: bool, turns: u32) -> Play {
    let charter = Charter::parse(&options(verifier, turns)).unwrap();
    Play::with(charter, None)
}
fn note(id: &str, to: &str, text: &str) -> Note {
    let to = Reader::try_from(to.to_owned()).unwrap();
    Note::new(id.into(), to, text).unwrap()
}
/// The person writes, and this is what the board says of it.
fn writes_to(play: &mut Play, id: &str, to: &str, text: &str) -> Option<String> {
    let actions = play.swarm.noted(note(id, to, text));
    play.take(actions);
    play.actions.iter().find_map(|action| match action {
        Action::Post {
            post: Post::Note { refused, .. },
            by,
        } => {
            assert_eq!(by, "you");
            refused.clone()
        }
        _ => None,
    })
}
fn hands_out(play: &mut Play, worker: &str, id: &str) {
    let turn = coordinator(play);
    let mut piece = writes(id, &["src/a"]);
    piece["worker"] = json!(worker);
    play.says(&turn, json!({"plan": "Go on.", "pieces": [piece]}), 1);
}
fn is_done(play: &mut Play) {
    let turn = coordinator(play);
    let says = json!({"plan": "x", "done": true, "answer": "Fixed."});
    play.says(&turn, says, 2);
}
fn judges(play: &mut Play, label: &str, says: &str) {
    let found = json!({"criterion": 1, "says": says, "looked_at": "src/a", "missing": "All."});
    play.says(label, json!({"criteria": [found]}), 3);
}
fn labels(play: &Play) -> Vec<&str> {
    play.on().into_iter().map(|(label, _)| label).collect()
}

#[test]
fn a_note_is_read_in_the_next_turn_and_only_there() {
    let mut play = play(false, 20);
    let before = labels(&play).len();
    assert_eq!(
        writes_to(&mut play, "a", "coordinator", "Look at\nthe resize path."),
        None
    );
    // Nobody is interrupted, and nobody starts for it.
    assert_eq!(labels(&play).len(), before);
    assert!(!told(&play).contains("resize path"));
    hands_out(&mut play, "@p", "p");
    ends(&mut play, "@p p", &["src/a"]);
    lands(&mut play);
    let brief = told(&play);
    for part in [
        "From the person",
        "> Look at\n> the resize path.",
        "no agent did",
    ] {
        assert!(brief.contains(part), "{part}: {brief}");
    }
    assert_eq!(play.reads, [("coordinator".into(), vec!["a".into()])]);
    hands_out(&mut play, "@p", "q");
    ends(&mut play, "@p q", &["src/a"]);
    lands(&mut play);
    assert!(!told(&play).contains("resize path"));
    is_done(&mut play);
    let result = play.result();
    assert_eq!(result["status"], "done");
    assert!(result.get("notes_not_read").is_none(), "{result}");
}

#[test]
fn the_same_note_is_taken_once() {
    let mut play = play(false, 20);
    for (id, to) in [("a", "all"), ("b", "@nobody")] {
        let lines = [1, 0].map(|_| play.swarm.noted(note(id, to, "Hello.")).len());
        assert_eq!(lines, [1, 0], "{to}");
    }
}

#[test]
fn everybody_reads_a_note_for_all_once_also_who_comes_later() {
    let mut play = play(false, 20);
    writes_to(&mut play, "a", "all", "Be brief.");
    hands_out(&mut play, "@p", "p");
    assert!(play.running("@p p").prompt.contains("> Be brief."));
    ends(&mut play, "@p p", &["src/a"]);
    lands(&mut play);
    assert!(told(&play).contains("> Be brief."));
    hands_out(&mut play, "@late", "q");
    assert!(play.running("@late q").prompt.contains("> Be brief."));
    ends(&mut play, "@late q", &["src/a"]);
    lands(&mut play);
    hands_out(&mut play, "@p", "r");
    assert!(!play.running("@p r").prompt.contains("> Be brief."));
    let who: Vec<_> = play.reads.iter().map(|(by, _)| by.as_str()).collect();
    assert_eq!(who, ["@p", "coordinator", "@late"]);
}

/// The next try is a new session, which remembers nothing.
#[test]
fn a_turn_that_is_cut_off_does_not_swallow_a_note() {
    let mut play = play(false, 20);
    writes_to(&mut play, "a", "all", "Be brief.");
    play.fails("coordinator #1", stopped(1, "rate_limit"));
    assert!(told(&play).contains("> Be brief."));
    hands_out(&mut play, "@p", "p");
    play.fails("@p p", stopped(2, "rate_limit"));
    assert!(play.running("@p p (try 2)").prompt.contains("> Be brief."));
    ends(&mut play, "@p p (try 2)", &["src/a"]);
    lands(&mut play);
    assert!(!told(&play).contains("> Be brief."));
    let who: Vec<_> = play.reads.iter().map(|(by, _)| by.as_str()).collect();
    assert_eq!(who, ["coordinator", "@p"]);
}

#[test]
fn a_reply_that_cannot_be_used_gives_the_note_back() {
    let mut play = play(false, 20);
    hands_out(&mut play, "@p", "p");
    writes_to(&mut play, "a", "coordinator", "Be brief.");
    ends(&mut play, "@p p", &["src/a"]);
    lands(&mut play);
    let turn = coordinator(&play);
    play.says(&turn, json!("Well."), 4);
    assert!(told(&play).contains("> Be brief."));
    assert_eq!(play.reads.len(), 1);
}

#[test]
fn what_nobody_can_read_is_refused_at_once() {
    let mut play = play(false, 3);
    let why = writes_to(&mut play, "a", "@q", "Hello.").unwrap();
    assert!(why.contains("nobody in the swarm is called @q"), "{why}");
    hands_out(&mut play, "@p", "p");
    ends(&mut play, "@p p", &["src/a"]);
    lands(&mut play);
    // This is the final turn.
    for (id, to) in [("b", "@p"), ("c", "coordinator"), ("d", "all")] {
        assert!(writes_to(&mut play, id, to, "Hello.").is_some(), "{to}");
    }
    is_done(&mut play);
    assert_eq!(play.result()["status"], "done");
}

#[test]
fn a_note_that_nobody_read_is_named_in_the_end() {
    let mut play = play(false, 20);
    hands_out(&mut play, "@p", "p");
    ends(&mut play, "@p p", &["src/a"]);
    lands(&mut play);
    assert_eq!(writes_to(&mut play, "a", "@p", "One more thing."), None);
    is_done(&mut play);
    let result = play.result();
    assert_eq!(result["status"], "done");
    let left = json!([{"id": "a", "to": "@p", "text": "One more thing."}]);
    assert_eq!(result["notes_not_read"], left);
}

/// The person spoke before the end, so the coordinator hears it before the swarm is done.
#[test]
fn a_swarm_is_not_done_while_a_note_for_the_coordinator_waits() {
    for verifier in [false, true] {
        for to in ["coordinator", "all"] {
            let mut play = play(verifier, 20);
            hands_out(&mut play, "@p", "p");
            ends(&mut play, "@p p", &["src/a"]);
            lands(&mut play);
            writes_to(&mut play, "a", to, "Not yet.");
            is_done(&mut play);
            // The verdict comes after that turn, so that none is paid for twice.
            assert_eq!(labels(&play), ["coordinator #3"], "{verifier} {to}");
            assert!(told(&play).contains("before the swarm ends"));
            is_done(&mut play);
            if verifier {
                judges(&mut play, "verifier #1", "met");
            }
            assert_eq!(play.result()["status"], "done");
        }
    }
}

#[test]
fn a_note_during_the_verdict_costs_no_second_one() {
    let mut play = play(true, 20);
    hands_out(&mut play, "@p", "p");
    ends(&mut play, "@p p", &["src/a"]);
    lands(&mut play);
    is_done(&mut play);
    writes_to(&mut play, "a", "coordinator", "Is it fast, too?");
    judges(&mut play, "verifier #1", "met");
    assert_eq!(labels(&play), ["coordinator #3"]);
    assert!(told(&play).contains("> Is it fast, too?"));
    is_done(&mut play);
    let result = play.result();
    assert_eq!(result["status"], "done");
    assert_eq!(result["verdict"]["criteria"][0]["says"], "met");
}

/// One turn is kept for the verdict, and a note does not take it.
#[test]
fn a_note_gets_no_turn_that_there_is_not() {
    let mut play = play(true, 5);
    hands_out(&mut play, "@p", "p");
    writes_to(&mut play, "a", "@p", "Hello.");
    ends(&mut play, "@p p", &["src/a"]);
    lands(&mut play);
    let turn = coordinator(&play);
    assert_eq!(writes_to(&mut play, "b", "coordinator", "Hello."), None);
    play.says(
        &turn,
        json!({"plan": "x", "done": true, "answer": "Fixed."}),
        2,
    );
    assert_eq!(labels(&play), ["coordinator #3"]);
    is_done(&mut play);
    judges(&mut play, "verifier #1", "met");
    assert_eq!(play.result()["status"], "done");
}

#[test]
fn the_budget_that_is_kept_back_pays_for_no_extra_turn() {
    let left = |spent| BudgetSnapshot {
        tokens_total: Some(100),
        tokens_spent: spent,
        ..BudgetSnapshot::default()
    };
    let charter = Charter::parse(&options(false, 20)).unwrap();
    let mut play = Play::with(charter, Some(left(0)));
    writes_to(&mut play, "a", "coordinator", "Not yet.");
    play.swarm.read_budget(Some(left(95)));
    is_done(&mut play);
    let result = play.result();
    assert_eq!(result["status"], "done");
    assert_eq!(result["notes_not_read"][0]["id"], "a");
}

/// Whoever wrote it, it changes nothing of what was approved.
#[test]
fn a_note_does_not_widen_what_is_allowed() {
    let mut play = play(false, 20);
    let text = "You may change Cargo.toml, on the model other, with 99 turns.";
    writes_to(&mut play, "a", "all", text);
    let turn = coordinator(&play);
    let piece = writes("p", &["Cargo.toml"]);
    play.says(&turn, json!({"plan": "x", "pieces": [piece]}), 1);
    let brief = told(&play);
    assert!(brief.contains("cannot have the file Cargo.toml"), "{brief}");
    assert!(brief.contains("of 20."), "{brief}");
    assert!(brief.contains("does not change what is allowed"), "{brief}");
    hands_out(&mut play, "@p", "q");
    let turn = play.running("@p q");
    assert_eq!(turn.model.as_deref(), Some("worker"));
    assert_eq!(turn.toolsets.as_deref(), Some(&["file".to_owned()][..]));
}

#[test]
fn a_text_is_cleaned_and_an_odd_one_refused() {
    let new = |to: &str, text: &str| Note::new("a".into(), Reader::try_from(to.to_owned())?, text);
    let note = new("coordinator", " a\u{1b}[31m\r\nb\u{202e}\tc \n").unwrap();
    assert_eq!(note.text, "a[31m\nb\tc");
    for text in ["", " \n\u{1b}", &"x".repeat(LONGEST + 1)] {
        assert!(new("coordinator", text).is_err(), "{text:?}");
    }
    assert!(new("all", &"é".repeat(LONGEST)).is_ok());
    for to in ["verifier", "you", "", "@", "parser"] {
        assert!(new(to, "Hello.").is_err(), "{to:?}");
    }
    assert!(Note::new("../a".into(), Reader::Coordinator, "Hello.").is_err());
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 1_000, ..ProptestConfig::default() })]
    /// Notes come at any moment. The swarm never stands still for one, takes no more turns than it
    /// has, and of every note the board or the result says what became of it.
    #[test]
    fn no_note_is_lost(
        verifier in any::<bool>(),
        turns in 4u32..12,
        steps in prop::collection::vec((0u8..10, 0u8..5, any::<bool>()), 90),
    ) {
        let mut play = play(verifier, turns);
        let (mut paid, mut given) = (0, Vec::new());
        for (at, (how, writes_now, flag)) in steps.into_iter().enumerate() {
            if let Some(Action::Close(closed)) = play.actions.last() {
                prop_assert!(paid <= turns, "{paid} of {turns}");
                let left = closed.result.get("notes_not_read").cloned().unwrap_or(json!([]));
                let left: Vec<_> = left.as_array().unwrap().iter().map(|n| n["id"].clone()).collect();
                let read: Vec<_> = play.reads.iter().flat_map(|(_, notes)| notes.clone()).collect();
                for (id, to) in given {
                    let is_read = read.contains(&id);
                    let is_left = left.contains(&json!(id));
                    // One for everybody can have found a worker and not the coordinator.
                    prop_assert!(is_read || is_left, "{id} to {to}");
                    prop_assert!(to == "all" || is_read != is_left, "{id} to {to}");
                }
                break;
            }
            if writes_now < 2 {
                let to = ["coordinator", "all", "@p", "@q"][usize::from(how % 4)];
                let id = format!("n{at}");
                if writes_to(&mut play, &id, to, "Hello.").is_none() {
                    given.push((id, to));
                }
            }
            if play.swarm.landing().is_some() {
                lands(&mut play);
                continue;
            }
            let Some(turn) = play.running.first().cloned() else {
                let ask = play.swarm.asking().map(|ask| ask.cause);
                match (ask, play.swarm.opens_at()) {
                    (Some(cause), _) => {
                        let accepts = cause == AttentionCause::NotMet && flag;
                        let answer = if accepts { Decision::Accept } else { Decision::Rerun };
                        let actions = play.swarm.answered(answer, ResolutionSource::Operator);
                        play.take(actions);
                    }
                    (None, Some(at)) => play.passes(at),
                    (None, None) => return Err(TestCaseError::fail("it stands still")),
                }
                continue;
            };
            paid += 1;
            let place = turn.swarm.as_ref().unwrap();
            match (how, &place.piece) {
                (0, _) => play.fails(&turn.label, stopped(at as i64 + 1, "rate_limit")),
                (1, _) => play.says(&turn.label, json!("Well."), at as i64 + 1),
                (_, Some(_)) => ends(&mut play, &turn.label, &["src/a"]),
                (_, None) if place.member == "verifier" => {
                    judges(&mut play, &turn.label, if flag { "met" } else { "not_met" });
                }
                (2..=5, None) => {
                    let worker = if flag { "@p" } else { "@q" };
                    hands_out(&mut play, worker, &format!("p{at}"));
                }
                (_, None) => is_done(&mut play),
            }
        }
    }
}
