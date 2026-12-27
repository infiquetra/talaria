#![cfg(feature = "fake-gateway")]
//! One writer per file: who may change what, who waits for whom, in which folder a piece works, and
//! what becomes of a change that nobody was allowed to make.
use super::{
    swarm_fallback::{Play, at, stopped},
    swarm_journal::*,
};
use crate::support::harness::*;
use proptest::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use talaria_workflow::{
    engine::AgentOutcome,
    journal::{AttentionCause, ResolutionSource},
    swarm::{
        Decision,
        board::Post,
        charter::Charter,
        files::Changed,
        land::{Answer, Checked, Checks, End, Failure, Kind, Landed, Landing, Says},
        route::TurnEnd,
        state::Action,
    },
};

/// The swarm may change `src/` but not `src/golden/`, with four agents at a time.
fn charter(files: Value) -> Charter {
    let route = |model: &str| json!({"model": model, "provider": model, "effort": "high"});
    let role = json!({"tools": ["file"], "ladder": [[route("one"), route("two")]]});
    let mut charter = json!({"goal": "Fix it.", "criteria": ["It is fixed."]});
    if !files.is_null() {
        charter["files"] = files;
    }
    Charter::parse(&json!({
        "charter": charter, "roles": {"coordinator": role, "worker": role}, "budget": {"at_once": 4},
    }))
    .unwrap()
}
fn play() -> Play {
    let files = json!({"allowed": ["src/"], "off_limits": ["src/golden/"]});
    Play::with(charter(files), None)
}
pub(super) fn writes(id: &str, files: &[&str]) -> Value {
    let mut piece = piece(id, &format!("@{id}"), &[]);
    piece["files"] = json!(files);
    piece
}
fn hands_out(play: &mut Play, label: &str, pieces: &[Value]) {
    play.says(label, json!({"plan": "Change it.", "pieces": pieces}), 1);
}
/// A worker is done, its folder differs in these files, and what can land has landed.
pub(super) fn changes(play: &mut Play, label: &str, files: &[&str]) {
    ends(play, label, files);
    lands(play);
}
pub(super) fn ends(play: &mut Play, label: &str, files: &[&str]) {
    let end = TurnEnd {
        changed: Some(changed(files)),
        ..at(2)
    };
    let says = json!({"summary": "Changed.", "not_done": []});
    play.end_as(label, &AgentOutcome::Completed(says), end);
}
pub(super) fn changed(files: &[&str]) -> Changed {
    Changed {
        files: files.iter().map(|&file| file.into()).collect(),
        all: Some("work".into()),
        unknown: None,
    }
}
/// The waiting landing ends, and each of its pieces lands as a commit with its name.
pub(super) fn lands(play: &mut Play) {
    if let Some(landing) = play.swarm.landing().cloned() {
        let landed = landed(&landing, |piece| End::Landed {
            commit: format!("commit-{piece}"),
        });
        tells(play, landed);
    }
}
pub(super) fn landed(landing: &Landing, end: impl Fn(&str) -> End) -> Landed {
    let pieces = landing.pieces.iter().map(|work| Answer {
        piece: work.piece.clone(),
        folder: work.folder.clone(),
        all: work.all.clone(),
        end: end(&work.piece),
    });
    Landed {
        nth: landing.nth,
        tip: format!("tip-{}", landing.nth),
        branch: (!landing.pieces.is_empty()).then(|| "joined".into()),
        pieces: pieces.collect(),
        check: None,
    }
}
/// The swarm hears how the landing went. What it said before stays readable.
pub(super) fn tells(play: &mut Play, landed: Landed) {
    let mut actions = std::mem::take(&mut play.actions);
    let new = play.swarm.landed(landed).unwrap();
    play.take(new.clone());
    actions.extend(new);
    play.actions = actions;
}
/// The commit that this turn starts at.
fn start<'a>(play: &'a Play, label: &str) -> &'a str {
    let turn = play.running(label).swarm.as_ref().unwrap();
    turn.start.as_deref().unwrap()
}
fn workers(play: &Play) -> Vec<&str> {
    let on = play.on().into_iter().map(|(label, _)| label);
    on.filter(|label| label.starts_with('@')).collect()
}
pub(super) fn coordinator(play: &Play) -> String {
    let mut turns = play.on().into_iter();
    let turn = turns.find(|(label, _)| label.starts_with("coordinator"));
    turn.expect("the coordinator works").0.to_owned()
}
pub(super) fn told(play: &Play) -> &str {
    &play.running(&coordinator(play)).prompt
}
/// The call whose folder this turn works in. `None` for a turn that changes nothing.
fn folder(play: &Play, label: &str) -> Option<String> {
    let turn = play.running(label);
    let home = turn.swarm.as_ref().unwrap().home.as_ref()?;
    Some(home.call.clone().unwrap_or(turn.call_id.digest.clone()))
}

#[test]
fn disjoint_write_globs_admit_concurrently_while_overlapping_globs_queue_or_reject() {
    let mut play = play();
    let pieces = [
        writes("p", &["src/a.rs"]),
        writes("q", &["src/ui/"]),
        writes("r", &["src/A.rs"]),
        piece("look", "@look", &[]),
    ];
    hands_out(&mut play, "coordinator #1", &pieces);
    // `r` wants the file of `p`. Reading is free.
    assert_eq!(workers(&play), ["@p p", "@q q", "@look look"]);
    assert_eq!(folder(&play, "@look look"), None);
    assert_ne!(folder(&play, "@p p"), folder(&play, "@q q"));
    let theirs = folder(&play, "@p p");
    changes(&mut play, "@p p", &["src/a.rs"]);
    assert_eq!(workers(&play), ["@q q", "@look look", "@r r"]);
    assert_ne!(folder(&play, "@r r"), theirs);
    assert_eq!(start(&play, "@q q"), "start");
    let brief = &play.running("@r r").prompt;
    assert!(brief.contains("`src/A.rs`"), "{brief}");
}

/// Everybody who starts after a landing has it: the next piece, an investigation, the coordinator.
#[test]
fn a_worker_starts_from_work_that_has_landed() {
    let mut play = play();
    let pieces = [
        writes("p", &["src/a.rs"]),
        writes("q", &["src/b.rs"]),
        writes("next", &["src/a.rs"]),
    ];
    hands_out(&mut play, "coordinator #1", &pieces);
    ends(&mut play, "@p p", &["src/a.rs"]);
    // Until it has landed, nobody has its files, and nobody hears that it is done.
    assert_eq!(play.on().len(), 1, "{:?}", play.on());
    ends(&mut play, "@q q", &["src/b.rs"]);
    let first = play.swarm.landing().unwrap().clone();
    assert_eq!((&*first.tip, first.pieces.len()), ("start", 1));
    lands(&mut play);
    let second = play.swarm.landing().unwrap();
    assert_eq!((&*second.tip, &*second.pieces[0].base), ("tip-1", "start"));
    assert_eq!(start(&play, "@next next"), "tip-1");
    lands(&mut play);
    let turn = coordinator(&play);
    assert!(["tip-1", "tip-2"].contains(&start(&play, &turn)));
    // One that has the files of two others is no problem any more.
    let look = piece("look", "@look", &[]);
    hands_out(&mut play, &turn, &[writes("both", &["src/"]), look]);
    assert_eq!(start(&play, "@look look"), "tip-2");
    changes(&mut play, "@next next", &["src/a.rs"]);
    assert_eq!(start(&play, "@both both"), "tip-3");
}

/// What is done while a landing goes on lands together after it.
#[test]
fn all_work_that_waits_lands_at_once() {
    let mut play = play();
    let ids = ["a", "b", "c"];
    let pieces = ids.map(|id| writes(id, &[&format!("src/{id}")]));
    hands_out(&mut play, "coordinator #1", &pieces);
    for id in ["c", "a", "b"] {
        ends(&mut play, &format!("@{id} {id}"), &[&format!("src/{id}")]);
    }
    lands(&mut play);
    let landing = &play.swarm.landing().unwrap().clone();
    let order: Vec<_> = landing.pieces.iter().map(|work| &*work.piece).collect();
    assert_eq!(order, ["a", "b"]);
    // Another answer than the one that it waits for is refused.
    let mut other = landed(landing, |_| End::NotLanded { why: "x".into() });
    other.pieces.pop();
    assert!(play.swarm.landed(other).is_err());
    let landed = landed(landing, |piece| match piece {
        "a" => End::Landed {
            commit: "commit-a".into(),
        },
        _ => End::NotLanded {
            why: "It clashes.".into(),
        },
    });
    tells(&mut play, landed);
    let (a, b) = (posted(&play, "a").unwrap(), posted(&play, "b").unwrap());
    assert_eq!(
        (&a["landed"], a.get("not_landed")),
        (&json!("commit-a"), None)
    );
    assert_eq!(b["not_landed"], json!("It clashes."));
    assert_eq!(b["work"], json!("work"));
}

/// A swarm with checks. Every landing asks for the quick one, also the first, before anybody works.
fn play_with_checks(quick: Option<&str>, all: Option<&str>) -> Play {
    let mut charter = charter(json!({"allowed": ["src/"]}));
    charter.checks = Some(Checks {
        quick: quick.map(str::to_owned),
        all: all.map(str::to_owned),
    });
    Play::with(charter, None)
}
/// The waiting landing ends with this answer of its check, and with all its work on the tip.
pub(super) fn check_says(play: &mut Play, says: Says) {
    let landing = play.swarm.landing().unwrap().clone();
    let check = landing.check.as_ref().unwrap();
    let commit = |piece: &str| End::Landed {
        commit: format!("commit-{piece}"),
    };
    let landed = Landed {
        check: Some(Checked {
            kind: check.kind,
            runs: 1,
            took_ms: 1_000,
            is_new: true,
            note: None,
            says,
        }),
        ..landed(&landing, commit)
    };
    tells(play, landed);
}
pub(super) fn failure() -> Failure {
    Failure {
        exit: Some(1),
        log: "checks/1.log".into(),
        tail: "it is red".into(),
    }
}
fn asked(play: &Play) -> Option<(Kind, bool, Option<u64>)> {
    let check = play.swarm.landing()?.check.as_ref()?;
    Some((check.kind, check.has_passed, check.usual_ms))
}

#[test]
fn nobody_starts_before_the_first_check_has_run() {
    let mut play = play_with_checks(Some("quick"), None);
    assert!(play.on().is_empty());
    assert_eq!(asked(&play), Some((Kind::Quick, false, None)));
    check_says(&mut play, Says::Failed(failure()));
    assert_eq!(play.on().len(), 1, "a swarm can mend what is broken");
    let brief = told(&play);
    assert!(
        brief.contains("red from the start") && brief.contains("> it is red"),
        "{brief}"
    );
    hands_out(&mut play, "coordinator #1", &[writes("p", &["src/a"])]);
    ends(&mut play, "@p p", &["src/a"]);
    assert_eq!(asked(&play), Some((Kind::Quick, false, Some(1_000))));
    check_says(&mut play, Says::Passed);
    // It has passed on this very work, so it need not run again at the end.
    let turn = coordinator(&play);
    play.says(&turn, json!({"done": true, "answer": "Fixed."}), 4);
    assert_eq!(play.result()["checks"], "passed");
    let why = Says::Nothing {
        why: "could not run".into(),
    };
    let mut play = play_with_checks(Some("quick"), None);
    check_says(&mut play, why);
    assert_eq!(play.result()["status"], "stuck");
}

#[test]
fn an_answer_counts_when_the_last_check_passes() {
    let done = || json!({"done": true, "answer": "Fixed."});
    let mut play = play_with_checks(None, Some("all"));
    // Nobody is paid before it is known that it can run.
    assert!(play.on().is_empty());
    check_says(&mut play, Says::Failed(failure()));
    assert!(told(&play).contains("red from the start"));
    hands_out(&mut play, "coordinator #1", &[writes("p", &["src/a"])]);
    changes(&mut play, "@p p", &["src/a"]);
    let turn = coordinator(&play);
    play.says(&turn, done(), 3);
    assert!(play.on().is_empty());
    assert_eq!(asked(&play), Some((Kind::All, false, Some(1_000))));
    check_says(&mut play, Says::Failed(failure()));
    let told = told(&play).to_owned();
    for part in [
        "the last check failed",
        "> all",
        "> it is red",
        "at the start: p.",
    ] {
        assert!(
            told.contains(&part.replace("at the start", "since the start")),
            "{part}: {told}"
        );
    }
    let turn = coordinator(&play);
    play.says(&turn, done(), 5);
    check_says(&mut play, Says::Passed);
    let result = play.result();
    assert_eq!(
        (&result["status"], &result["checks"]),
        (&json!("done"), &json!("passed"))
    );
}

/// An old build can hide that the check fails, so the swarm is done only when it passes in a new
/// folder. And what it said of one commit says nothing of the next.
#[test]
fn an_answer_is_checked_in_a_new_folder() {
    let mut play = play_with_checks(Some("quick"), None);
    check_says(&mut play, Says::Passed);
    hands_out(&mut play, "coordinator #1", &[writes("p", &["src/a"])]);
    ends(&mut play, "@p p", &["src/a"]);
    let landing = play.swarm.landing().unwrap().clone();
    assert!(landing.check.as_ref().unwrap().has_passed);
    let commit = |_: &str| End::Landed {
        commit: "commit-p".into(),
    };
    let old = Checked {
        kind: Kind::Quick,
        runs: 1,
        took_ms: 5,
        is_new: false,
        note: None,
        says: Says::Passed,
    };
    let landed = Landed {
        check: Some(old),
        ..landed(&landing, commit)
    };
    tells(&mut play, landed);
    let turn = coordinator(&play);
    play.says(&turn, json!({"done": true, "answer": "Fixed."}), 4);
    assert_eq!(asked(&play), Some((Kind::Quick, false, Some(1_000))));
    check_says(&mut play, Says::Passed);
    assert_eq!(play.result()["status"], "done");
}

/// Something outside ends the last check again and again, so the person decides.
#[test]
fn a_last_check_without_an_answer_is_a_question_to_the_person() {
    let nothing = || Says::Nothing {
        why: "was ended from outside".into(),
    };
    for answer in [Decision::Accept, Decision::Fail] {
        let mut play = play_with_checks(None, Some("all"));
        check_says(&mut play, Says::Passed);
        let turn = coordinator(&play);
        play.says(&turn, json!({"done": true, "answer": "Fixed."}), 3);
        check_says(&mut play, nothing());
        let ask = play.swarm.asking().unwrap().clone();
        assert_eq!(ask.cause, AttentionCause::NoAnswer);
        assert!(ask.reason.contains("`all` at the end was ended"), "{ask:?}");
        assert!(play.on().is_empty() && play.swarm.landing().is_none());
        let again = (play.swarm).answered(Decision::Rerun, ResolutionSource::Operator);
        play.take(again);
        assert_eq!(asked(&play), Some((Kind::All, false, Some(1_000))));
        check_says(&mut play, nothing());
        let end = play.swarm.answered(answer, ResolutionSource::Operator);
        play.take(end);
        let result = play.result();
        let status = match answer {
            Decision::Accept => "done",
            _ => "stuck",
        };
        assert_eq!(
            (&result["status"], &result["checks"], &result["answer"]),
            (&json!(status), &json!("not checked"), &json!("Fixed."))
        );
        assert!(
            result["reason"].to_string().contains("ended from outside"),
            "{result}"
        );
    }
}

/// Both the first and the second failure count for this piece only, and its files stay its own
/// until it is over.
#[test]
fn a_piece_that_broke_the_check_keeps_its_files_until_it_is_over() {
    let mut play = play_with_checks(Some("quick"), None);
    check_says(&mut play, Says::Passed);
    let pieces = [writes("p", &["src/a"]), writes("next", &["src/a"])];
    hands_out(&mut play, "coordinator #1", &pieces);
    for (label, number) in [("@p p", 1), ("@p p (try 2)", 2)] {
        assert_eq!(workers(&play), [label]);
        ends(&mut play, label, &["src/a"]);
        let landing = play.swarm.landing().unwrap().clone();
        assert_eq!(
            landing.pieces[0].base,
            if number == 1 { "tip-1" } else { "before" }
        );
        let broke = |_: &str| End::Broke {
            commit: "failed".into(),
            base: "before".into(),
            failure: failure(),
        };
        tells(&mut play, landed(&landing, broke));
    }
    assert_eq!(workers(&play), ["@next next"]);
    let result = posted(&play, "p").unwrap();
    assert!(
        result["not_landed"]
            .as_str()
            .unwrap()
            .contains("after 2 tries"),
        "{result}"
    );
}

/// The answer waits for the last landing, and says where the work is and that nothing checked it.
#[test]
fn a_swarm_ends_after_its_last_landing() {
    let mut play = play();
    let pieces = [writes("p", &["src/a.rs"]), writes("q", &["src/b.rs"])];
    hands_out(&mut play, "coordinator #1", &pieces);
    changes(&mut play, "@q q", &["src/b.rs"]);
    ends(&mut play, "@p p", &["src/a.rs"]);
    let done = json!({"done": true, "answer": "Fixed."});
    let turn = coordinator(&play);
    play.says(&turn, done.clone(), 3);
    assert!(!matches!(play.actions.last(), Some(Action::Close(_))));
    lands(&mut play);
    let turn = coordinator(&play);
    play.says(&turn, done, 4);
    let result = play.result();
    assert_eq!(result["commit"], json!("tip-2"));
    assert_eq!(result["branch"], json!("joined"));
    assert_eq!(result["checks"], json!("not checked"));
    assert_eq!(result["pieces"][0]["landed"], json!("commit-p"));
}

/// Only the work shows that it needs a file that nobody thought of, such as a test that calls what
/// it changes. Nobody has that file, so the piece takes it and is whole.
#[test]
fn a_piece_takes_a_file_that_its_work_needs_and_nobody_has() {
    let both = ["src/a", "src/test"];
    let mut play = play();
    let mut after = writes("after", &["src/test"]);
    after["needs"] = json!(["p"]);
    hands_out(
        &mut play,
        "coordinator #1",
        &[writes("p", &["src/a"]), after],
    );
    let brief = &play.running("@p p").prompt;
    assert!(brief.contains("make that change too"), "{brief}");
    assert!(!brief.contains("which others have now"), "{brief}");
    ends(&mut play, "@p p", &both);
    let landing = play.swarm.landing().unwrap();
    assert_eq!(landing.pieces[0].files, both);
    lands(&mut play);
    let result = posted(&play, "p").unwrap();
    assert_eq!(result["landed"], "commit-p");
    assert_eq!(result["taken"], json!(["src/test"]), "{result}");
    assert_eq!(result.get("outside"), None);
    // The coordinator reads which, and whoever was to change it goes on from there.
    let told = told(&play);
    assert!(told.contains("It also changed these"), "{told}");
    assert_eq!(start(&play, "@after after"), "tip-1");
}

/// The coordinator may hand out that work together with what needs it, so it decides before
/// anybody begins without it.
#[test]
fn whoever_needs_work_that_is_not_joined_waits_for_the_coordinator() {
    let needs = |mut piece: Value, need: &str| {
        piece["needs"] = json!([need]);
        piece
    };
    let both = writes("both", &["src/a", "src/b"]);
    for gives_up in [true, false] {
        let mut play = play();
        hands_out(
            &mut play,
            "coordinator #1",
            &[
                writes("p", &["src/a"]),
                needs(writes("q", &["src/b"]), "p"),
                needs(writes("r", &["src/ui/c"]), "q"),
                needs(piece("look", "@look", &[]), "p"),
                writes("s", &["src/ui/d"]),
            ],
        );
        // The coordinator reads another result while the work turns out not to land.
        changes(&mut play, "@s s", &["src/ui/d"]);
        changes(&mut play, "@p p", &["src/a", "docs/x"]);
        assert!(workers(&play).is_empty(), "{:?}", play.on());
        assert!(!told(&play).contains("`drop`"), "{}", told(&play));
        hands_out(&mut play, "coordinator #2", &[]);
        assert!(workers(&play).is_empty(), "{:?}", play.on());
        let told = told(&play);
        assert!(
            told.contains("q needs p; r needs q; look needs p."),
            "{told}"
        );
        let mut says = json!({"plan": "Both in one.", "pieces": [both]});
        if gives_up {
            says["drop"] = json!(["q", "r"]);
        }
        play.says("coordinator #3", says, 4);
        if gives_up {
            assert_eq!(workers(&play), ["@look look", "@both both"]);
            for id in ["q", "r"] {
                let result = posted(&play, id).unwrap();
                assert_eq!(result["outcome"], "skipped");
                let why = result["summary"].as_str().unwrap();
                assert!(why.contains("was not joined"), "{why}");
            }
        } else {
            assert_eq!(workers(&play), ["@q q", "@look look"]);
            let brief = &play.running("@q q").prompt;
            assert!(brief.contains("run `git merge work`"), "{brief}");
            assert!(!brief.contains("hand out"), "{brief}");
        }
        let brief = &play.running("@look look").prompt;
        assert!(brief.contains("`git diff HEAD...work` shows it"), "{brief}");
    }
}

#[test]
fn a_piece_takes_nothing_that_somebody_has_and_nothing_that_no_piece_may_have() {
    let many: Vec<String> = (0..11).map(|n| format!("src/{n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    for (also, takes) in [
        (&["src/b"][..], false),
        (&["src/free", "src/B"], false),
        (&["src/golden/x"], false),
        (&["docs/b"], false),
        (&many, false),
        (&many[1..], true),
    ] {
        let mut play = play();
        let pieces = [writes("p", &["src/a"]), writes("q", &["src/b"])];
        hands_out(&mut play, "coordinator #1", &pieces);
        let brief = &play.running("@q q").prompt;
        let held = "which others have now:\n> `src/a`";
        assert!(brief.contains(held), "{brief}");
        ends(&mut play, "@p p", &[&["src/a"], also].concat());
        assert_eq!(play.swarm.landing().is_some(), takes, "{also:?}");
        if !takes {
            let result = posted(&play, "p").unwrap();
            assert_eq!(result["outside"], json!(also));
            assert_eq!(result.get("taken"), None);
        }
    }
}

/// What a piece took is its own until its work is joined.
#[test]
fn a_file_that_was_taken_waits_like_any_other() {
    let mut play = play_with_checks(Some("quick"), None);
    check_says(&mut play, Says::Passed);
    let pieces = [writes("p", &["src/a"]), writes("q", &["src/b"])];
    hands_out(&mut play, "coordinator #1", &pieces);
    ends(&mut play, "@p p", &["src/a", "src/test"]);
    let landing = play.swarm.landing().unwrap().clone();
    let broke = |_: &str| End::Broke {
        commit: "failed".into(),
        base: "before".into(),
        failure: failure(),
    };
    tells(&mut play, landed(&landing, broke));
    let again = &play.running("@p p (try 2)").prompt;
    assert!(again.contains("`src/a`, `src/test`"), "{again}");
    ends(&mut play, "@q q", &["src/b", "src/test"]);
    let result = posted(&play, "q").unwrap();
    assert_eq!(result["outside"], json!(["src/test"]), "{result}");
}

/// Work that is not finished stays out, is named, and holds no files.
#[test]
fn only_finished_work_of_its_own_lands() {
    let done = AgentOutcome::Completed(json!({"summary": "Changed."}));
    let failed = AgentOutcome::Failed {
        reason: "It broke.".into(),
    };
    let unknown = Changed {
        unknown: Some("Git failed".into()),
        ..changed(&["src/a"])
    };
    for (outcome, changed, why) in [
        (
            &done,
            changed(&["src/a", "docs/b"]),
            "it changed files that it may not change",
        ),
        (
            &done,
            changed(&["src/a", "src/golden/x"]),
            "it changed files that it may not change",
        ),
        (
            &done,
            unknown,
            "nobody knows all that it changed: Git failed",
        ),
        (&cut_short(), changed(&["src/a"]), "it is not finished"),
        (&failed, changed(&["src/a"]), "it is not finished"),
    ] {
        let mut play = play();
        hands_out(&mut play, "coordinator #1", &[writes("p", &["src/a"])]);
        let end = TurnEnd {
            changed: Some(changed),
            ..at(2)
        };
        play.end_as("@p p", outcome, end);
        assert_eq!(play.swarm.landing(), None);
        let result = posted(&play, "p").unwrap();
        assert_eq!(result["not_landed"], json!(why));
        assert_eq!(result["work"], json!("work"));
        let told = told(&play);
        assert!(
            told.contains(why) && told.contains("git merge work"),
            "{told}"
        );
        let turn = coordinator(&play);
        hands_out(&mut play, &turn, &[writes("q", &["src/a"])]);
        assert_eq!(start(&play, "@q q"), "start");
    }
}

/// It is done, and there is nothing that could land.
#[test]
fn a_piece_that_changed_nothing_is_done_at_once() {
    let mut play = play();
    hands_out(&mut play, "coordinator #1", &[writes("p", &["src/a"])]);
    let end = TurnEnd {
        changed: Some(changed(&[])),
        branch: Some("talaria/wf/r/x-0".into()),
        ..at(2)
    };
    let says = AgentOutcome::Completed(json!({"summary": "Changed."}));
    play.end_as("@p p", &says, end);
    assert_eq!(play.swarm.landing(), None);
    let told = told(&play);
    for part in [
        "held no change when it ended",
        "on another branch, in the stash of its folder or in a file that Git ignores",
        "is talaria/wf/r/x-0.",
    ] {
        assert!(told.contains(part), "{part}: {told}");
    }
}

#[test]
fn a_reply_that_hands_out_other_files_is_refused_with_the_reason() {
    for (files, why) in [
        (json!(["docs/a.md"]), "is not in the files"),
        (json!(["src/golden/a"]), "is off limits"),
        (json!(["src/*.rs"]), "is a pattern"),
        (json!(["../b"]), "is no path inside the project"),
        (json!(["/etc/hosts"]), "is no path inside the project"),
        (json!(["src/.git/hooks"]), "belongs to Git"),
    ] {
        let mut play = play();
        let mut order = writes("p", &[]);
        order["files"] = files;
        hands_out(&mut play, "coordinator #1", &[order]);
        assert!(workers(&play).is_empty());
        assert!(told(&play).contains(why), "{why}: {}", told(&play));
    }
}

#[test]
fn a_failed_worker_frees_its_files() {
    let mut play = play();
    let pieces = [writes("p", &["src/a.rs"]), writes("q", &["src/a.rs"])];
    hands_out(&mut play, "coordinator #1", &pieces);
    let theirs = folder(&play, "@p p");
    assert_eq!(workers(&play), ["@p p"]);
    let end = TurnEnd {
        changed: Some(changed(&["src/a.rs"])),
        ..stopped(2, "context_overflow")
    };
    play.fails("@p p", end);
    assert!(workers(&play).contains(&"@q q"));
    assert_ne!(folder(&play, "@q q"), theirs, "it starts afresh");
}

#[test]
fn a_second_try_finds_the_first_ones_files() {
    let mut play = play();
    hands_out(&mut play, "coordinator #1", &[writes("p", &["src/a.rs"])]);
    let first = folder(&play, "@p p");
    let end = TurnEnd {
        branch: Some("talaria/wf/r/x-0".into()),
        changed: Some(changed(&["src/a.rs"])),
        ..stopped(2, "rate_limit")
    };
    play.fails("@p p", end);
    assert_eq!(play.on(), [("@p p (try 2)", "two")]);
    assert_eq!(folder(&play, "@p p (try 2)"), first);
    let brief = &play.running("@p p (try 2)").prompt;
    assert!(brief.contains("as the try before left it"), "{brief}");
    assert_eq!(start(&play, "@p p (try 2)"), "start");
    assert!(!brief.contains("Your folder is a new copy"), "{brief}");
}

#[test]
fn post_turn_diff_outside_awarded_lease_creates_git_rescue_branch_and_rejects_merge() {
    let mut play = play();
    hands_out(&mut play, "coordinator #1", &[writes("p", &["src/a.rs"])]);
    changes(&mut play, "@p p", &["src/a.rs", "src/b.rs", "Cargo.toml"]);
    let result = play.actions.iter().find_map(|action| match action {
        Action::Post { post, .. } => Some(json!(post)).filter(|post| post["type"] == "result"),
        _ => None,
    });
    let result = result.unwrap();
    assert_eq!(result["outside"], json!(["src/b.rs", "Cargo.toml"]));
    let told = told(&play);
    assert!(told.contains("`src/b.rs`, `Cargo.toml`"), "{told}");
    assert!(told.contains("is not joined"), "{told}");
    // A piece that may have the other file takes the work over.
    let turn = coordinator(&play);
    hands_out(&mut play, &turn, &[writes("q", &["src/a.rs", "src/b.rs"])]);
    changes(&mut play, "@q q", &["src/a.rs", "src/b.rs"]);
    let turn = coordinator(&play);
    play.says(&turn, json!({"done": true, "answer": "Fixed."}), 5);
    let pieces = &play.result()["pieces"];
    assert_eq!(pieces[1].get("outside"), None, "{pieces}");
}

/// A list that could not be made or was cut is no proof that all is well.
#[test]
fn an_unknown_change_is_not_taken_for_none() {
    let mut play = play();
    let pieces = [writes("p", &["src/a.rs"]), writes("q", &["src/a.rs"])];
    hands_out(&mut play, "coordinator #1", &pieces);
    let theirs = folder(&play, "@p p");
    let end = TurnEnd {
        changed: Some(Changed {
            files: vec![],
            unknown: Some("git is missing".into()),
            ..Changed::default()
        }),
        ..at(2)
    };
    let says = json!({"summary": "Changed."});
    play.end_as("@p p", &AgentOutcome::Completed(says), end);
    assert!(told(&play).contains("git is missing"));
    assert_ne!(folder(&play, "@q q"), theirs);
}

#[test]
fn a_swarm_without_files_is_told_and_does_what_it_always_did() {
    let mut play = Play::with(charter(Value::Null), None);
    let schema = |play: &Play, label: &str| json!(play.running(label).schema);
    assert!(
        !schema(&play, "coordinator #1")
            .to_string()
            .contains("\"files\"")
    );
    assert!(told(&play).contains("This swarm investigates."));
    // It was not asked for, so it is no reason to lose a turn.
    hands_out(&mut play, "coordinator #1", &[writes("p", &["src/a.rs"])]);
    assert_eq!(workers(&play), ["@p p"]);
    assert_eq!(folder(&play, "@p p"), None);
}

/// Whether a change of one can be a change of the other.
fn overlap(one: &str, other: &str) -> bool {
    one.starts_with(other) || other.starts_with(one)
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 2_000, ..ProptestConfig::default() })]

    /// Whatever is handed out and however it ends: no file and no folder has two writers at once,
    /// and nothing stands still.
    #[test]
    fn a_file_has_one_writer(
        steps in prop::collection::vec((any::<u8>(), 0u8..10, prop::collection::vec(0usize..7, 0..3), any::<bool>()), 200),
    ) {
        const PATHS: [&str; 7] = ["src/a", "src/b", "src/ui/", "src/ui/c", "src/ui/d", "src/e", "src/"];
        let mut play = play();
        let mut files: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        let mut steps = steps.into_iter();
        let mut now = 1;
        while !matches!(play.actions.last(), Some(Action::Close(_))) {
            let Some((pick, how, some, flag)) = steps.next() else { break };
            now += 1;
            while play.swarm.landing().is_some() && (pick % 3 == 0 || play.running.is_empty()) {
                lands(&mut play);
            }
            if matches!(play.actions.last(), Some(Action::Close(_))) {
                break;
            }
            prop_assert!(!play.running.is_empty() || play.swarm.asking().is_some());
            if play.running.is_empty() {
                let actions = play.swarm.answered(Decision::Rerun, ResolutionSource::Operator);
                play.take(actions);
                continue;
            }
            let writers: Vec<_> = play.running.iter().filter_map(|turn| {
                let home = folder(&play, &turn.label)?;
                let piece = turn.swarm.as_ref()?.piece.clone()?;
                Some((home, files[&piece].clone()))
            }).collect();
            for (at, (home, own)) in writers.iter().enumerate() {
                for (other, theirs) in &writers[..at] {
                    prop_assert_ne!(home, other);
                    prop_assert!(!own.iter().any(|a| theirs.iter().any(|b| overlap(a, b))));
                }
            }
            let turn = play.running[pick as usize % play.running.len()].clone();
            let piece = turn.swarm.as_ref().unwrap().piece.clone();
            let Some(piece) = piece else {
                if how < 2 { play.fails(&turn.label, stopped(now, "timeout")); continue; }
                let orders: Vec<_> = (0..how % 4).map(|n| {
                    let id = format!("p{}", files.len());
                    let own: Vec<_> = some.iter().map(|at| PATHS[(at + n as usize) % PATHS.len()]).collect();
                    files.insert(id.clone(), own.clone());
                    writes(&id, &own)
                }).collect();
                play.says(&turn.label, json!({"plan": "x", "pieces": orders}), now);
                continue;
            };
            let own = files[&piece].clone();
            let done = json!({"summary": "s"});
            let end = TurnEnd { changed: Some(changed(if flag { &own } else { &[] })), ..at(now) };
            match how {
                0 => play.fails(&turn.label, TurnEnd { changed: end.changed, ..stopped(now, "context_overflow") }),
                1..4 => play.fails(&turn.label, TurnEnd { changed: end.changed, ..stopped(now, "rate_limit") }),
                _ => {
                    play.end_as(&turn.label, &AgentOutcome::Completed(done), end);
                }
            }
        }
    }
}

/// Says where a swarm begins, and makes no folders.
struct NoFolders;
impl talaria_workflow::hermes::WorktreeProvider for NoFolders {
    fn worktree_for(
        &self,
        _: &talaria_workflow::engine::AgentRequest,
    ) -> Result<std::path::PathBuf, String> {
        Ok("nowhere".into())
    }
    fn base(&self) -> Result<String, String> {
        Ok("start".into())
    }
}

/// On the journal: a run with files comes to the same after a kill at any line.
#[tokio::test(start_paused = true)]
async fn a_run_with_files_can_be_killed_at_any_line() {
    let role = "{tools: ['file'], ladder: [['strong']]}";
    let script = source(&format!(
        "return await swarm({{charter: {{goal: 'Fix it.', criteria: ['It is fixed.'], files: {{allowed: ['src/']}}}},
          roles: {{coordinator: {role}, worker: {role}}}}})"
    ));
    let rules = || {
        let pieces = [writes("p", &["src/a"]), writes("q", &["src/a"])];
        vec![
            rule("coordinator #1", &plan(&pieces), 0, None),
            rule("@p p", &found("There."), 0, None),
            rule("coordinator #2", &plan(&[]), 0, None),
            rule("@q q", &found("There."), 0, None),
            rule("coordinator #3", &done("Fixed."), 0, None),
        ]
    };
    let started = || {
        let mut harness = swarm_run(&script, rules());
        harness.resolver.worktrees = Some(std::sync::Arc::new(NoFolders));
        harness
    };
    let whole = started();
    let end = result(whole.run_with(&script, Purse).await.outcome);
    assert_eq!(end["status"], "done");
    // This fake makes no folders, so nobody can tell what was changed.
    let why = "nobody knows all that it changed: ";
    let told = end["pieces"][1]["not_landed"].as_str().unwrap();
    assert!(told.starts_with(why), "{end}");
    let board = |harness: &Harness| {
        let board = std::fs::read_to_string(harness.path().join("board.jsonl"));
        board.unwrap().lines().count()
    };
    for kill in 1..whole.records().len() {
        let harness = started();
        let outcome = match drive(&harness, &script, kill).await {
            Some(outcome) => outcome,
            None => harness.run_with(&script, Purse).await.outcome,
        };
        assert_eq!(result(outcome), end, "{kill}");
        assert_eq!(board(&harness), board(&whole), "{kill}");
    }
}

#[test]
fn a_worker_and_the_coordinator_are_told_every_file() {
    let all: Vec<String> = (0..25).map(|n| format!("src/f{n:02}.rs")).collect();
    let mut play = Play::with(
        charter(
            json!({"allowed": all, "off_limits": all[1..].iter().map(|f| format!("{f}/x")).collect::<Vec<_>>()}),
        ),
        None,
    );
    let first = told(&play).to_owned();
    let names: Vec<&str> = all.iter().map(String::as_str).collect();
    hands_out(&mut play, "coordinator #1", &[writes("p", &names)]);
    let brief = &play.running("@p p").prompt;
    assert!(brief.contains("src/f24.rs`"), "worker: {brief}");
    assert!(first.contains("src/f24.rs`"), "coordinator: {first}");
}

/// `x` waits for `p`. `y` was handed out later, takes one of its files, and `x` can never start.
#[test]
fn a_later_piece_does_not_take_the_files_from_one_that_waits() {
    let mut play = play();
    let pieces = [
        writes("p", &["src/a"]),
        writes("x", &["src/a", "src/b"]),
        writes("y", &["src/b"]),
    ];
    hands_out(&mut play, "coordinator #1", &pieces);
    if workers(&play).contains(&"@y y") {
        changes(&mut play, "@y y", &["src/b"]);
    }
    changes(&mut play, "@p p", &["src/a"]);
    assert!(workers(&play).contains(&"@x x"), "{:?}", workers(&play));
}

#[test]
fn an_off_limits_folder_is_off_limits_as_one_path_too() {
    let mut play = play();
    hands_out(&mut play, "coordinator #1", &[writes("p", &["src/golden"])]);
    assert!(workers(&play).is_empty());
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 1_000, ..ProptestConfig::default() })]
    /// With needs, workers that have several pieces, a turn limit, and pieces that are given up.
    #[test]
    fn nothing_stands_still(
        steps in prop::collection::vec((any::<u8>(), 0u8..12, prop::collection::vec(0usize..7, 0..3), any::<bool>(), any::<u8>()), 160),
    ) {
        const PATHS: [&str; 7] = ["src/a", "src/b", "src/ui/", "src/ui/c", "src/ui/d", "src/e", "src/"];
        let mut play = play();
        let mut files: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        let mut now = 1;
        let (mut turns, mut lost) = (0u32, 0);
        for (pick, how, some, flag, extra) in steps {
            if let Some(Action::Close(closed)) = play.actions.last() {
                if closed.reason.contains("used all") {
                    prop_assert!(turns + 1 >= 60 || turns > 20, "{turns} {}", closed.reason);
                }
                break;
            }
            now += 1;
            while play.swarm.landing().is_some() && (pick % 3 == 0 || play.running.is_empty()) {
                lands(&mut play);
            }
            if matches!(play.actions.last(), Some(Action::Close(_))) {
                break;
            }
            prop_assert!(!play.running.is_empty() || play.swarm.asking().is_some() || play.swarm.opens_at().is_some());
            if play.running.is_empty() {
                let actions = match play.swarm.asking() {
                    Some(_) => play.swarm.answered(Decision::Rerun, ResolutionSource::Operator),
                    None => { let at = play.swarm.opens_at().unwrap(); play.swarm.passed(at) }
                };
                play.take(actions);
                continue;
            }
            let writers: Vec<_> = play.running.iter().filter_map(|turn| {
                let home = folder(&play, &turn.label)?;
                let piece = turn.swarm.as_ref()?.piece.clone()?;
                Some((home, files[&piece].clone()))
            }).collect();
            for (at, (home, own)) in writers.iter().enumerate() {
                for (other, theirs) in &writers[..at] {
                    prop_assert_ne!(home, other);
                    prop_assert!(!own.iter().any(|a| theirs.iter().any(|b| overlap(a, b))));
                }
            }
            turns += 1;
            let turn = play.running[pick as usize % play.running.len()].clone();
            let Some(piece) = turn.swarm.as_ref().unwrap().piece.clone() else {
                if how < 1 && lost < 2 { lost += 1; play.fails(&turn.label, stopped(now, "timeout")); continue; }
                let known: Vec<String> = files.keys().cloned().collect();
                let orders: Vec<_> = (0..how % 4).map(|n| {
                    let id = format!("p{}", files.len());
                    let own: Vec<_> = some.iter().map(|at| PATHS[(at + n as usize) % PATHS.len()]).collect();
                    files.insert(id.clone(), own.clone());
                    let mut order = writes(&id, &own);
                    order["worker"] = json!(format!("@w{}", (extra as usize + n as usize) % 3));
                    if flag && !known.is_empty() { order["needs"] = json!([known[extra as usize % known.len()]]); }
                    order
                }).collect();
                let drop: Vec<&String> = if extra % 2 == 0 { known.iter().collect() } else { vec![] };
                play.says(&turn.label, json!({"plan": "x", "pieces": orders, "drop": drop}), now);
                continue;
            };
            let own = files[&piece].clone();
            let end = TurnEnd { changed: Some(changed(if flag { &own } else { &[] })), ..at(now) };
            match how {
                0 => play.fails(&turn.label, TurnEnd { changed: end.changed, ..stopped(now, "context_overflow") }),
                1..6 => play.fails(&turn.label, TurnEnd { changed: end.changed, ..stopped(now, if extra % 2 == 0 {"rate_limit"} else {"billing"}) }),
                _ => play.end_as(&turn.label, &AgentOutcome::Completed(json!({"summary": "s"})), end),
            }
        }
    }
}

/// Forgetting the `/` in `allowed` only refuses work. Here it opens what was to be shut.
#[test]
fn an_off_limits_folder_without_a_slash_is_still_off_limits() {
    let files = json!({"allowed": ["src/"], "off_limits": ["src/golden"]});
    let mut play = Play::with(charter(files), None);
    hands_out(
        &mut play,
        "coordinator #1",
        &[writes("p", &["src/golden/x"])],
    );
    assert!(workers(&play).is_empty());
}

fn cut_short() -> AgentOutcome {
    AgentOutcome::CutShort {
        value: json!({"summary": "Not yet."}),
        cut_short: talaria_workflow::engine::CutShort {
            steps: Some(60),
            limit: Some(60),
            saved_branch: None,
        },
    }
}

/// What was said of this piece when it ended just now.
pub(super) fn posted(play: &Play, id: &str) -> Option<Value> {
    let posts = play.actions.iter().filter_map(|action| match action {
        Action::Post { post, .. } => Some(json!(post)),
        _ => None,
    });
    let mut results = posts.filter(|post| post["type"] == "result" && post["piece"] == id);
    results.next()
}

/// The version of each file in a commit. Zero is how it was at the start of the swarm.
type Files = [u32; 5];
const FILES: [&str; 5] = ["src/a", "src/b", "src/ui/c", "src/ui/d", "src/golden/x"];

/// Pieces end in every way and do anything to five files, and landings take their time. Everybody
/// starts at the tip, and what lands is all that a finished piece did: to its own files, and to
/// those that nobody else had when it ended. Only one of the latter can have been changed by
/// somebody else since the piece began, and then nothing of it lands.
fn plays_with_files(steps: Vec<(u8, u8, u8, u16, u8)>) -> Result<(), TestCaseError> {
    const OWNED: [&[&str]; 9] = [
        &["src/a"],
        &["src/b"],
        &["src/a", "src/b"],
        &["src/ui/"],
        &["src/ui/c", "src/a"],
        &["src/ui/d"],
        &["src/a", "src/b", "src/ui/"],
        &["src/a", "src/ui/"],
        &["src/b", "src/ui/d"],
    ];
    let has = |own: &[&str], file: &str| {
        let covers = |path: &&str| *path == file || path.ends_with('/') && file.starts_with(path);
        own.iter().any(covers)
    };
    let mut play = play();
    let mut pieces: BTreeMap<String, &[&str]> = BTreeMap::new();
    // Every commit, by its number.
    let mut commits: Vec<Files> = vec![[0; 5]];
    let state = |commits: &[Files], name: &str| match name {
        "start" => commits[0],
        name => commits[name.parse::<usize>().unwrap()],
    };
    let mut folders: BTreeMap<String, Files> = BTreeMap::new();
    let mut tip = "start".to_owned();
    // The pieces that ended well and stayed within what they may have.
    let mut good: BTreeSet<String> = BTreeSet::new();
    // Those that have begun and are not over, and what each piece took besides its own files.
    let mut open: BTreeSet<String> = BTreeSet::new();
    let mut taken: BTreeSet<(String, &str)> = BTreeSet::new();
    let (mut now, mut fresh) = (1, 0);
    for (pick, end, own, acts, land) in steps {
        if matches!(play.actions.last(), Some(Action::Close(_))) {
            break;
        }
        now += 1;
        if let Some(landing) =
            (play.swarm.landing().cloned()).filter(|_| land % 3 == 0 || play.running.is_empty())
        {
            prop_assert_eq!(&landing.tip, &tip);
            let mut answers = Vec::new();
            for work in &landing.pieces {
                let base = state(&commits, &work.base);
                let all = state(&commits, &work.all);
                let mut new = state(&commits, &tip);
                let mut is_late = false;
                for n in (0..5).filter(|&n| all[n] != base[n]) {
                    let is_taken = taken.contains(&(work.piece.clone(), FILES[n]));
                    let is_own = has(pieces[&work.piece], FILES[n]);
                    prop_assert!(is_own || is_taken, "{} of {}", FILES[n], work.piece);
                    let is_changed = new[n] != base[n];
                    prop_assert!(is_taken || !is_changed, "{} was changed", FILES[n]);
                    is_late |= is_changed;
                    new[n] = all[n];
                }
                prop_assert!(good.remove(&work.piece), "{} landed", work.piece);
                let end = if is_late {
                    let why = "others changed the same files since it began".into();
                    End::NotLanded { why }
                } else {
                    commits.push(new);
                    tip = (commits.len() - 1).to_string();
                    let commit = tip.clone();
                    End::Landed { commit }
                };
                answers.push(Answer {
                    piece: work.piece.clone(),
                    folder: work.folder.clone(),
                    all: work.all.clone(),
                    end,
                });
            }
            let landed = Landed {
                nth: landing.nth,
                tip: tip.clone(),
                branch: Some("joined".into()),
                pieces: answers,
                check: None,
            };
            play.actions.clear();
            tells(&mut play, landed);
        } else if play.running.is_empty() {
            let actions = match (play.swarm.asking(), play.swarm.opens_at()) {
                (Some(_), _) => (play.swarm).answered(Decision::Rerun, ResolutionSource::Operator),
                (None, Some(at)) => play.swarm.passed(at),
                (None, None) => return Err(TestCaseError::fail("it stands still")),
            };
            play.take(actions);
        } else {
            let turn = play.running[pick as usize % play.running.len()].clone();
            let place = turn.swarm.as_ref().unwrap();
            let Some(piece) = place.piece.clone() else {
                let id = format!("p{}", pieces.len());
                let own = OWNED[own as usize % OWNED.len()];
                pieces.insert(id.clone(), own);
                let plan = json!({"plan": "x", "pieces": [writes(&id, own)]});
                play.says(&turn.label, plan, now);
                check_starts(&play, &tip)?;
                note(&play, &mut open);
                continue;
            };
            let own = pieces[&piece];
            let home = folder(&play, &turn.label).unwrap();
            let base = state(&commits, place.start.as_ref().unwrap());
            let files = folders.entry(home).or_insert(base);
            for (n, file) in FILES.iter().enumerate() {
                files[n] = match (acts >> (3 * n)) & 7 {
                    0 => base[n],
                    1 | 2 if has(own, file) => {
                        fresh += 1;
                        fresh
                    }
                    3 if acts >> 15 == 1 => {
                        fresh += 1;
                        fresh
                    }
                    _ => files[n],
                };
            }
            commits.push(*files);
            let differs = (0..5).filter(|&n| files[n] != base[n]);
            let differs: Vec<&str> = differs.map(|n| FILES[n]).collect();
            let is_unknown = end % 16 == 15;
            let changed = Changed {
                all: Some((commits.len() - 1).to_string()),
                unknown: is_unknown.then(|| "Git failed".into()),
                ..changed(&differs)
            };
            let stops = |why| TurnEnd {
                changed: Some(changed.clone()),
                ..stopped(now, why)
            };
            let is_done = !matches!(end % 16, 0..=3);
            let more = (differs.iter().copied())
                .filter(|file| !has(own, file) && !taken.contains(&(piece.clone(), file)));
            let more: Vec<&str> = more.collect();
            let is_free = |file: &&str| {
                let holds = |other: &String| {
                    has(pieces[other], file) || taken.contains(&(other.clone(), file))
                };
                *file != "src/golden/x" && !open.iter().any(|other| *other != piece && holds(other))
            };
            let is_good = is_done && !is_unknown && more.iter().all(is_free);
            if is_good && !differs.is_empty() {
                good.insert(piece.clone());
                taken.extend(more.into_iter().map(|file| (piece.clone(), file)));
            }
            match end % 16 {
                0 => play.fails(&turn.label, stops("context_overflow")),
                1 | 2 => play.fails(&turn.label, stops("rate_limit")),
                how => {
                    let says = AgentOutcome::Completed(json!({"summary": "s"}));
                    let says = if how == 3 { cut_short() } else { says };
                    let end = TurnEnd {
                        changed: Some(changed),
                        ..at(now)
                    };
                    play.end_as(&turn.label, &says, end);
                }
            }
        }
        check_starts(&play, &tip)?;
        note(&play, &mut open);
        let waits = play
            .swarm
            .landing()
            .map_or(0, |landing| landing.pieces.len());
        prop_assert!(
            good.len() >= waits && (good.is_empty() || waits > 0),
            "{good:?}"
        );
    }
    Ok(())
}
/// Which pieces have begun, and are not over.
fn note(play: &Play, open: &mut BTreeSet<String>) {
    for action in &play.actions {
        match action {
            Action::Start(turn) => {
                open.extend(turn.swarm.as_ref().and_then(|one| one.piece.clone()))
            }
            Action::Post {
                post: Post::Result { piece, .. },
                ..
            } => drop(open.remove(piece)),
            _ => {}
        }
    }
}
/// What starts now starts at the tip, unless it takes over a try.
fn check_starts(play: &Play, tip: &str) -> Result<(), TestCaseError> {
    let new = play.actions.iter().filter_map(|action| match action {
        Action::Start(turn) => turn.swarm.as_ref(),
        _ => None,
    });
    for turn in new {
        let takes_over = turn.home.as_ref().is_some_and(|home| home.call.is_some());
        prop_assert!(
            takes_over || turn.start.as_deref() == Some(tip),
            "{turn:?} {tip}"
        );
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 1_000, ..ProptestConfig::default() })]
    #[test]
    fn only_finished_work_lands_and_everybody_starts_from_it(
        steps in prop::collection::vec(any::<(u8, u8, u8, u16, u8)>(), 120),
    ) {
        plays_with_files(steps)?;
    }
}

/// A piece came back from the check, and then no model is open for its worker. The coordinator gives
/// it up and hears where the work is, and the piece ends once.
#[test]
fn a_piece_that_came_back_and_is_given_up_names_its_work() {
    let route = |model: &str| json!({"model": model, "provider": model, "effort": "high"});
    let role = |models: &[&str]| {
        let routes: Vec<Value> = models.iter().map(|model| route(model)).collect();
        json!({"tools": ["file"], "ladder": [routes]})
    };
    let charter = Charter::parse(&json!({
        "charter": {"goal": "Fix it.", "criteria": ["It is fixed."], "files": {"allowed": ["src/"]}},
        "roles": {"coordinator": role(&["boss"]), "worker": role(&["one", "two"])},
        "budget": {"at_once": 4},
        "verifier": {"checks": {"quick": "quick"}},
    }))
    .unwrap();
    let mut play = Play::with(charter, None);
    check_says(&mut play, Says::Passed);
    hands_out(&mut play, "coordinator #1", &[writes("p", &["src/a"])]);
    ends(&mut play, "@p p", &["src/a"]);
    let landing = play.swarm.landing().unwrap().clone();
    let broke = |_: &str| End::Broke {
        commit: "failed".into(),
        base: "before".into(),
        failure: failure(),
    };
    tells(&mut play, landed(&landing, broke));
    while let Some(label) = workers(&play).first().map(|label| (*label).to_owned()) {
        play.fails(&label, stopped(3, "auth"));
    }
    let turn = coordinator(&play);
    let says = json!({"plan": "I do without.", "drop": ["p"], "done": true, "answer": "x"});
    play.says(&turn, says, 4);
    let given_up = posted(&play, "p").unwrap();
    assert_eq!(
        (&given_up["outcome"], &given_up["work"]),
        (&json!("skipped"), &json!("work")),
        "{given_up}"
    );
    check_says(&mut play, Says::Failed(failure()));
    let turn = coordinator(&play);
    assert!(told(&play).contains("What it did is commit work."));
    play.actions.clear();
    play.says(&turn, json!({"plan": "y", "done": true, "answer": "x"}), 5);
    check_says(&mut play, Says::Passed);
    assert_eq!(play.result()["status"], "done");
    assert_eq!(posted(&play, "p"), None, "it ended before");
}
