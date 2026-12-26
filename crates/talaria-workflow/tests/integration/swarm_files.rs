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
    journal::ResolutionSource,
    swarm::{
        Decision,
        charter::Charter,
        files::{Changed, Stand},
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
fn writes(id: &str, files: &[&str]) -> Value {
    let mut piece = piece(id, &format!("@{id}"), &[]);
    piece["files"] = json!(files);
    piece
}
fn hands_out(play: &mut Play, label: &str, pieces: &[Value]) {
    play.says(label, json!({"plan": "Change it.", "pieces": pieces}), 1);
}
/// A worker is done, and its folder differs in these files.
fn changes(play: &mut Play, label: &str, files: &[&str]) {
    let end = TurnEnd {
        changed: Some(changed(files)),
        ..at(2)
    };
    let says = json!({"summary": "Changed.", "not_done": []});
    play.end_as(label, &AgentOutcome::Completed(says), end);
}
fn changed(files: &[&str]) -> Changed {
    Changed {
        files: files.iter().map(|&file| file.into()).collect(),
        ..Changed::default()
    }
}
fn workers(play: &Play) -> Vec<&str> {
    let on = play.on().into_iter().map(|(label, _)| label);
    on.filter(|label| label.starts_with('@')).collect()
}
fn coordinator(play: &Play) -> String {
    let mut turns = play.on().into_iter();
    let turn = turns.find(|(label, _)| label.starts_with("coordinator"));
    turn.expect("the coordinator works").0.to_owned()
}
fn told(play: &Play) -> &str {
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
    // The work of `p` is not joined with anything yet, so `r` goes on where it is.
    assert_eq!(folder(&play, "@r r"), theirs);
    let brief = &play.running("@r r").prompt;
    assert!(brief.contains("`src/A.rs`"), "{brief}");
    assert!(brief.contains("piece p by @p"), "{brief}");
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

/// Without a join there is no code that has the work of both.
#[test]
fn a_piece_for_the_files_of_two_others_is_refused_with_a_way_out() {
    let mut play = play();
    let pieces = [writes("p", &["src/a.rs"]), writes("q", &["src/b.rs"])];
    hands_out(&mut play, "coordinator #1", &pieces);
    changes(&mut play, "@p p", &["src/a.rs"]);
    let turn = coordinator(&play);
    hands_out(&mut play, &turn, &[writes("both", &["src/"])]);
    let told = told(&play);
    for part in ["p and q", "the files of only one of them"] {
        assert!(told.contains(part), "{part}: {told}");
    }
    // One that failed has no work to go on with.
    play.fails("@q q", stopped(3, "context_overflow"));
    let turn = coordinator(&play);
    hands_out(&mut play, &turn, &[writes("both", &["src/"])]);
    assert_eq!(workers(&play), ["@both both"]);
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

/// The same for one that is done and has changed nothing.
#[test]
fn a_worker_that_changed_nothing_leaves_nothing_to_go_on_with() {
    let mut play = play();
    let pieces = [
        writes("p", &["src/a.rs"]),
        writes("q", &["src/b.rs"]),
        writes("r", &["src/c.rs"]),
    ];
    hands_out(&mut play, "coordinator #1", &pieces);
    changes(&mut play, "@p p", &[]);
    changes(&mut play, "@q q", &["src/b.rs"]);
    let turn = coordinator(&play);
    let theirs = folder(&play, "@r r");
    changes(&mut play, "@r r", &[]);
    hands_out(&mut play, &turn, &[writes("s", &["src/a.rs", "src/c.rs"])]);
    assert!(workers(&play).contains(&"@s s"));
    assert_ne!(folder(&play, "@s s"), theirs);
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
    assert!(!brief.contains("Your folder is a new copy"), "{brief}");
}

#[test]
fn post_turn_diff_outside_awarded_lease_creates_git_rescue_branch_and_rejects_merge() {
    let mut play = play();
    hands_out(&mut play, "coordinator #1", &[writes("p", &["src/a.rs"])]);
    let theirs = folder(&play, "@p p");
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
    // A piece that may have the other file goes on there and puts it right.
    let turn = coordinator(&play);
    hands_out(&mut play, &turn, &[writes("q", &["src/a.rs", "src/b.rs"])]);
    assert_eq!(folder(&play, "@q q"), theirs);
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
    assert_eq!(folder(&play, "@q q"), theirs);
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
    /// finished work is never left behind in another folder, and nothing stands still.
    #[test]
    fn a_file_has_one_writer(
        steps in prop::collection::vec((any::<u8>(), 0u8..10, prop::collection::vec(0usize..7, 0..3), any::<bool>()), 200),
    ) {
        const PATHS: [&str; 7] = ["src/a", "src/b", "src/ui/", "src/ui/c", "src/ui/d", "src/e", "src/"];
        let mut play = play();
        let mut files: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        // Which folder has finished work on which files.
        let mut left: Vec<(String, Vec<&str>)> = Vec::new();
        let mut steps = steps.into_iter();
        let mut now = 1;
        while !matches!(play.actions.last(), Some(Action::Close(_))) {
            let Some((pick, how, some, flag)) = steps.next() else { break };
            now += 1;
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
                for (other, theirs) in &left {
                    let shares = own.iter().any(|a| theirs.iter().any(|b| overlap(a, b)));
                    prop_assert!(!shares || home == other, "{own:?} leaves {theirs:?} behind");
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
                    if let (true, Some(home)) = (flag && !own.is_empty(), folder(&play, &turn.label)) {
                        left.push((home, own));
                    }
                    play.end_as(&turn.label, &AgentOutcome::Completed(done), end);
                }
            }
        }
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
    let whole = swarm_run(&script, rules());
    let end = result(whole.run_with(&script, Purse).await.outcome);
    assert_eq!(end["status"], "done");
    // This fake makes no folders, so nobody can tell what was changed.
    assert!(end["pieces"][1]["changes_unknown"].is_string(), "{end}");
    let board = |harness: &Harness| {
        let board = std::fs::read_to_string(harness.path().join("board.jsonl"));
        board.unwrap().lines().count()
    };
    for kill in 1..whole.records().len() {
        let harness = swarm_run(&script, rules());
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

/// It went on on finished work, left a commit there and was given up. Who goes on there has to know.
#[test]
fn a_piece_given_up_on_finished_work_says_so() {
    let route = |model: &str| json!({"model": model, "provider": model, "effort": "high"});
    let role = |ladder: Value| json!({"tools": ["file"], "ladder": [ladder]});
    let charter = Charter::parse(&json!({
        "charter": {"goal": "Fix it.", "criteria": ["It is fixed."], "files": {"allowed": ["src/"]}},
        "roles": {"coordinator": role(json!([route("lead")])), "worker": role(json!([route("one"), route("two")]))},
        "budget": {"at_once": 4},
    }))
    .unwrap();
    let mut play = Play::with(charter, None);
    let pieces = [writes("p", &["src/a"]), writes("q", &["src/a"])];
    hands_out(&mut play, "coordinator #1", &pieces);
    let ends = |files: &[&str], since: Option<&[&str]>, commit: &str| Changed {
        since: since.map(|s| s.iter().map(|&f| f.into()).collect()),
        end: Some(Stand {
            head: commit.into(),
            all: commit.into(),
        }),
        ..changed(files)
    };
    let end = TurnEnd {
        changed: Some(ends(&["src/a"], None, "c1")),
        ..at(2)
    };
    play.end_as(
        "@p p",
        &AgentOutcome::Completed(json!({"summary": "s"})),
        end,
    );
    let half = |now| TurnEnd {
        changed: Some(ends(&["src/a"], Some(&["src/a"]), "c2")),
        ..stopped(now, "billing")
    };
    play.fails("@q q", half(3));
    if let Some(label) = workers(&play).first().map(|l| l.to_string()) {
        play.fails(&label, half(4));
    }
    let turn = coordinator(&play);
    play.says(&turn, json!({"plan": "x"}), 5);
    let turn = coordinator(&play);
    play.says(
        &turn,
        json!({"plan": "x", "done": true, "answer": "All done.", "drop": ["q"]}),
        6,
    );
    let given_up = posted(&play, "q").unwrap();
    assert_eq!(given_up["in_doubt"], json!(["src/a"]), "{given_up}");
}

/// Its folder is gone, so the second try works in a new one and must not be told of the old.
#[test]
fn a_second_try_in_a_new_folder_is_told_so() {
    let mut play = play();
    hands_out(&mut play, "coordinator #1", &[writes("p", &["src/a"])]);
    let first = folder(&play, "@p p");
    let end = TurnEnd {
        branch: Some("talaria/wf/r/x-0".into()),
        changed: Some(Changed {
            unknown: Some("the folder is gone".into()),
            gone: true,
            ..Changed::default()
        }),
        ..stopped(2, "rate_limit")
    };
    play.fails("@p p", end);
    assert_ne!(folder(&play, "@p p (try 2)"), first);
    let brief = &play.running("@p p (try 2)").prompt;
    assert!(!brief.contains("as the try before left it"), "{brief}");
}

/// A second try is compared with what its piece found, so it can put back what the first one did.
/// If nobody knows what it did, the overwrite is still there.
#[test]
fn a_second_try_puts_back_what_the_first_one_overwrote() {
    let stand = |commit: &str| Stand {
        head: commit.into(),
        all: commit.into(),
    };
    let overwritten = || Some(json!(["src/b"]));
    for (since, still) in [
        (Some(vec![]), None),
        (Some(vec!["src/b"]), overwritten()),
        (None, overwritten()),
    ] {
        let mut play = play();
        let pieces = [
            writes("p", &["src/a", "src/b"]),
            writes("q", &["src/a"]),
            writes("r", &["src/a"]),
        ];
        hands_out(&mut play, "coordinator #1", &pieces);
        let there = |since: &[&str]| Changed {
            since: Some(changed(since).files),
            end: Some(stand("c")),
            ..changed(&["src/a", "src/b"])
        };
        let done = AgentOutcome::Completed(json!({"summary": "Changed."}));
        let ends = |since: &[&str]| TurnEnd {
            changed: Some(there(since)),
            ..at(2)
        };
        play.end_as("@p p", &done, ends(&[]));
        let limit = TurnEnd {
            changed: Some(there(&["src/b"])),
            ..stopped(3, "rate_limit")
        };
        play.fails("@q q", limit);
        let second = match since {
            Some(since) => ends(&since),
            None => TurnEnd {
                changed: Some(Changed {
                    unknown: Some("Git failed".into()),
                    ..Changed::default()
                }),
                ..at(2)
            },
        };
        play.end_as("@q q (try 2)", &done, second);
        play.end_as("@r r", &done, ends(&[]));
        let turn = coordinator(&play);
        play.says(&turn, json!({"done": true, "answer": "Fixed."}), 5);
        let turn = play.on().first().map(|(label, _)| (*label).to_owned());
        if let Some(turn) = turn {
            play.says(&turn, json!({"done": true, "answer": "Fixed."}), 6);
        }
        let last = &play.result()["pieces"][2];
        assert_eq!(last.get("in_doubt"), still.as_ref(), "{last}");
    }
}

/// How a turn ends whose folder has these `files` changed, and these `since` its piece began. `at`
/// is what is there then, and `unknown` why not all is known.
fn looked(files: &[&str], since: &[&str], at: Option<&str>, unknown: bool) -> TurnEnd {
    let stand = |commit: &str| Stand {
        head: commit.into(),
        all: commit.into(),
    };
    TurnEnd {
        changed: Some(Changed {
            since: at.map(|_| changed(since).files),
            end: at.map(stand),
            unknown: unknown.then(|| "Git failed".into()),
            ..changed(files)
        }),
        ..super::swarm_fallback::at(2)
    }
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

/// `next` never has `src/b` and does not touch it. `last` has it and finishes.
#[test]
fn a_doubt_stays_until_somebody_who_has_the_file_is_done() {
    let done = || AgentOutcome::Completed(json!({"summary": "Changed."}));
    let failed = || AgentOutcome::Failed {
        reason: "It broke.".into(),
    };
    let (a, b, both) = (&["src/a"][..], &["src/b"][..], &["src/a", "src/b"][..]);
    let known = |since| looked(both, since, Some("c"), false);
    let first = || (both, done(), looked(both, &[], Some("c"), false));
    let cases = [
        ("cut short", vec![(both, cut_short(), known(&[]))]),
        ("failed", vec![first(), (both, failed(), known(b))]),
        ("overwritten", vec![first(), (a, done(), known(b))]),
        (
            "not put right",
            vec![first(), (a, done(), known(b)), (b, cut_short(), known(&[]))],
        ),
        (
            "unknown",
            vec![first(), (b, done(), looked(both, b, Some("c"), true))],
        ),
        (
            "unknown, and not saved",
            vec![first(), (a, done(), looked(both, &[], None, true))],
        ),
        (
            "nobody had it, then its owner was cut short",
            vec![(a, done(), known(&[])), (both, cut_short(), known(&[]))],
        ),
    ];
    for (name, turns) in cases {
        let mut play = play();
        let ids = ["p", "q", "r"];
        let mut pieces: Vec<Value> = ids
            .iter()
            .zip(&turns)
            .map(|(id, t)| writes(id, t.0))
            .collect();
        pieces.extend([writes("next", a), writes("last", both)]);
        hands_out(&mut play, "coordinator #1", &pieces);
        for (id, (_, outcome, mut end)) in ids.iter().zip(turns) {
            if *id == "p" {
                // Nobody was there before.
                end.changed.as_mut().unwrap().since = None;
            }
            play.end_as(&format!("@{id} {id}"), &outcome, end);
        }
        play.end_as("@next next", &done(), known(a));
        let next = posted(&play, "next").unwrap();
        play.end_as("@last last", &done(), known(&[]));
        let last = posted(&play, "last").unwrap();
        assert_eq!(next["in_doubt"], json!(["src/b"]), "{name}: {next}");
        assert_eq!(next.get("outside"), None, "{name}: {next}");
        for key in ["outside", "in_doubt", "unknown"] {
            assert_eq!(last.get(key), None, "{name}: {last}");
        }
    }
}
/// Nobody knows what a piece with a whole folder did, and it failed. Then only the files that differ
/// are in doubt, because nobody may be able to have the folder any more.
#[test]
fn a_folder_in_doubt_becomes_the_files_that_differ() {
    let mut play = play();
    let pieces = [
        writes("p", &["src/a"]),
        writes("q", &["src/"]),
        writes("r", &["src/a"]),
    ];
    hands_out(&mut play, "coordinator #1", &pieces);
    let done = || AgentOutcome::Completed(json!({"summary": "Changed."}));
    let mut end = looked(&["src/a"], &[], Some("c"), false);
    end.changed.as_mut().unwrap().since = None;
    play.end_as("@p p", &done(), end);
    let broke = AgentOutcome::Failed {
        reason: "It broke.".into(),
    };
    play.end_as("@q q", &broke, looked(&[], &[], None, true));
    play.end_as("@r r", &done(), looked(&["src/a"], &[], Some("c"), false));
    let result = posted(&play, "r").unwrap();
    assert_eq!(result.get("in_doubt"), None, "{result}");
}

/// The coordinator is told only of a way out that it can take, and the worker that it may take it.
#[test]
fn a_file_that_no_piece_can_have_is_to_be_put_back() {
    for (file, can_have) in [("src/b", true), ("src/golden/x", false), ("docs/x", false)] {
        let mut play = play();
        hands_out(&mut play, "coordinator #1", &[writes("p", &["src/a"])]);
        let done = AgentOutcome::Completed(json!({"summary": "Changed."}));
        let mut end = looked(&["src/a", file], &[], Some("b"), false);
        end.changed.as_mut().unwrap().since = None;
        play.end_as("@p p", &done, end);
        let (hand_out, put_back) = ("Hand out a piece that has these", "No piece can have these");
        assert_eq!(told(&play).contains(hand_out), can_have, "{file}");
        assert_eq!(told(&play).contains(put_back), !can_have, "{file}");
        let turn = coordinator(&play);
        hands_out(&mut play, &turn, &[writes("q", &["src/a"])]);
        let brief = &play.running("@q q").prompt;
        assert!(brief.contains("may be put back as it was when the swarm began"));
        play.end_as("@q q", &done, looked(&["src/a"], &[file], Some("c"), false));
        let result = posted(&play, "q").unwrap();
        for key in ["outside", "in_doubt", "unknown"] {
            assert_eq!(result.get(key), None, "{result}");
        }
    }
}

/// What was said of this piece when it ended just now.
fn posted(play: &Play, id: &str) -> Option<Value> {
    let posts = play.actions.iter().filter_map(|action| match action {
        Action::Post { post, .. } => Some(json!(post)),
        _ => None,
    });
    let mut results = posts.filter(|post| post["type"] == "result" && post["piece"] == id);
    results.next()
}

/// A folder in the random plays: the version of each file there and in its commit, those that
/// somebody stands for, and whether nobody has done anything wrong there.
#[derive(Clone)]
struct Work {
    now: [u32; 4],
    head: [u32; 4],
    finished: [BTreeSet<u32>; 4],
    is_clean: bool,
    log: Vec<String>,
}

/// Pieces end in every way and do anything to four files. If a join would take the work of one, each
/// file is as somebody who has it finished it. If nobody did anything wrong, a join takes it.
fn plays_with_files(steps: Vec<(u8, u8, u8, u16, u8, u8)>) -> Result<(), TestCaseError> {
    const FILES: [&str; 4] = ["src/a", "src/b", "src/ui/c", "src/ui/d"];
    const OWNED: [&[&str]; 9] = [
        &["src/a"],
        &["src/b"],
        &["src/a", "src/b"],
        &["src/ui/"],
        &["src/ui/c", "src/a"],
        &["src/ui/d"],
        &["src/"],
        &["src/a", "src/ui/"],
        &["src/b", "src/ui/d"],
    ];
    let has = |own: &[&str], file: &str| {
        let covers = |path: &&str| *path == file || path.ends_with('/') && file.starts_with(path);
        own.iter().any(covers)
    };
    let mut play = play();
    let mut pieces: BTreeMap<String, &[&str]> = BTreeMap::new();
    let mut folders: BTreeMap<String, Work> = BTreeMap::new();
    let mut seen: Vec<[[u32; 4]; 2]> = Vec::new();
    let (mut now, mut fresh) = (1, 0);
    for (pick, end, own, acts, look, commits) in steps {
        if matches!(play.actions.last(), Some(Action::Close(_))) {
            break;
        }
        now += 1;
        if play.running.is_empty() {
            let actions = match (play.swarm.asking(), play.swarm.opens_at()) {
                (Some(_), _) => (play.swarm).answered(Decision::Rerun, ResolutionSource::Operator),
                (None, Some(at)) => play.swarm.passed(at),
                (None, None) => break,
            };
            play.take(actions);
            continue;
        }
        let turn = play.running[pick as usize % play.running.len()].clone();
        let Some(piece) = turn.swarm.as_ref().unwrap().piece.clone() else {
            let id = format!("p{}", pieces.len());
            let own = OWNED[own as usize % OWNED.len()];
            pieces.insert(id.clone(), own);
            let plan = json!({"plan": "x", "pieces": [writes(&id, own)]});
            play.says(&turn.label, plan, now);
            continue;
        };
        let own = pieces[&piece];
        let home = folder(&play, &turn.label).unwrap();
        let from = turn.swarm.as_ref().unwrap().home.as_ref();
        let from = from.unwrap().from.as_ref();
        let found = from.map(|stand| seen[stand.all.parse::<usize>().unwrap()]);
        let work = folders.entry(home).or_insert_with(|| Work {
            now: [0; 4],
            head: [0; 4],
            finished: std::array::from_fn(|_| [0].into()),
            is_clean: true,
            log: Vec::new(),
        });
        let head_before = work.head;
        for (n, file) in FILES.iter().enumerate() {
            let before = work.now[n];
            let new = |fresh: &mut u32| {
                *fresh += 1;
                *fresh
            };
            work.now[n] = match (acts >> (4 * n)) & 15 {
                0 | 1 => new(&mut fresh),
                2 => 0,
                3 => found.map_or(0, |[_, all]| all[n]),
                4 => *work.finished[n].last().unwrap(),
                _ if has(own, file) && acts % 3 != 0 => new(&mut fresh),
                _ => before,
            };
            work.is_clean &= work.now[n] == before || has(own, file);
            // Most of it is committed, and now and then something that is not in the folder.
            if commits >> n & 1 == 1 || commits & 0xf0 != 0 {
                work.head[n] = work.now[n];
            }
            if commits == 0x20 + n as u8 {
                work.head[n] = new(&mut fresh);
                work.is_clean &= has(own, file);
            }
        }
        let names = |differs: &dyn Fn(usize) -> bool| {
            let differs = (0..4).filter(|&n| differs(n));
            differs.map(|n| FILES[n].to_owned()).collect::<Vec<_>>()
        };
        let (head, all) = (work.head, work.now);
        let since = |[found_head, found]: [[u32; 4]; 2]| {
            let is_new = |n: usize| found_head[n] != head[n] && found[n] != head[n];
            names(&|n| found[n] != all[n] || is_new(n))
        };
        let at = seen.len().to_string();
        seen.push([head, all]);
        let mut looked = Changed {
            files: names(&|n| all[n] != 0 || head[n] != 0),
            since: found.map(since),
            left: names(&|n| all[n] != head[n]),
            end: Some(Stand {
                head: at.clone(),
                all: at.clone(),
            }),
            ..Changed::default()
        };
        let is_first_try = !turn.label.contains("(try");
        match look % 12 {
            0 => looked.unknown = Some("the folder was made again".into()),
            1 if is_first_try => {
                looked = Changed {
                    files: looked.files,
                    unknown: Some("not saved".into()),
                    ..Changed::default()
                };
            }
            2 if is_first_try => {
                looked = Changed {
                    unknown: Some("Git failed".into()),
                    ..Changed::default()
                };
            }
            _ => {}
        }
        let how = ["fails", "waits", "waits", "is cut short"];
        let how = how.get(usize::from(end) % 12).copied();
        work.log.push(format!(
            "{} {own:?} {} {:?} {looked:?}",
            turn.label,
            how.unwrap_or("is done"),
            (work.head, work.now)
        ));
        work.is_clean &= how.is_none() && looked.unknown.is_none();
        if how.is_none() {
            for n in (0..4).filter(|&n| has(own, FILES[n])) {
                // It stands for what it committed, and for what is there.
                if work.head[n] == work.now[n] || work.head[n] != head_before[n] {
                    work.finished[n] = [work.head[n]].into();
                }
                work.finished[n].insert(work.now[n]);
            }
        }
        let work = work.clone();
        let changed = Some(looked);
        let stops = |why| TurnEnd {
            changed: changed.clone(),
            ..stopped(now, why)
        };
        let end = TurnEnd {
            changed: changed.clone(),
            ..super::swarm_fallback::at(now)
        };
        match how {
            Some("fails") => play.fails(&turn.label, stops("context_overflow")),
            Some("waits") => play.fails(&turn.label, stops("rate_limit")),
            Some(_) => play.end_as(&turn.label, &cut_short(), end),
            None => {
                let says = AgentOutcome::Completed(json!({"summary": "s"}));
                play.end_as(&turn.label, &says, end);
            }
        }
        let Some(result) = posted(&play, &piece).filter(|_| how.is_none()) else {
            continue;
        };
        let is_joined = ["outside", "in_doubt", "unknown"]
            .iter()
            .all(|key| result.get(*key).is_none());
        let log = work.log.join("\n");
        prop_assert!(
            !is_joined || (0..4).all(|n| work.finished[n].contains(&work.head[n])),
            "taken: {result}\n{log}"
        );
        prop_assert!(is_joined || !work.is_clean, "left out: {result}\n{log}");
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 1_000, ..ProptestConfig::default() })]
    #[test]
    fn a_join_takes_only_what_somebody_who_has_it_finished(
        steps in prop::collection::vec(any::<(u8, u8, u8, u16, u8, u8)>(), 60),
    ) {
        plays_with_files(steps)?;
    }
}
