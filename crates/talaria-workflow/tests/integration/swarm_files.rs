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
use std::collections::BTreeMap;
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

/// It went on on finished work, left a commit there and was given up: the finished work is not
/// joined as it is, and somebody has to hear of it.
#[test]
fn a_piece_given_up_on_finished_work_says_so() {
    use talaria_workflow::swarm::board::Post;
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
            tips: vec![commit.into()],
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
    let said = play.actions.iter().any(|action| {
        matches!(
            action,
            Action::Post {
                post: Post::Result { spoils: true, .. },
                ..
            }
        )
    });
    assert!(said, "{:?}", play.actions);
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
        tips: vec![commit.into()],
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
        tips: vec![commit.into()],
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
/// What was said of this piece when it ended just now.
fn posted(play: &Play, id: &str) -> Option<Value> {
    let posts = play.actions.iter().filter_map(|action| match action {
        Action::Post { post, .. } => Some(json!(post)),
        _ => None,
    });
    let mut results = posts.filter(|post| post["type"] == "result" && post["piece"] == id);
    results.next()
}

/// A folder in the random plays: the version of each file, the one that a piece finished, and
/// whether nobody has done anything wrong there.
#[derive(Clone, Default)]
struct Work {
    now: [u32; 4],
    finished: [u32; 4],
    is_clean: bool,
    log: Vec<String>,
}

/// Pieces end in every way and do anything to four files. If a join would take the work of one, each
/// file is as somebody who has it finished it. If nobody did anything wrong, a join takes it.
fn plays_with_files(steps: Vec<(u8, u8, u8, u16, u8)>) -> Result<(), TestCaseError> {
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
    let mut seen: Vec<[u32; 4]> = Vec::new();
    let (mut now, mut fresh) = (1, 0);
    for (pick, end, own, acts, look) in steps {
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
            is_clean: true,
            ..Work::default()
        });
        for (n, file) in FILES.iter().enumerate() {
            let before = work.now[n];
            let new = |fresh: &mut u32| {
                *fresh += 1;
                *fresh
            };
            work.now[n] = match (acts >> (4 * n)) & 15 {
                0 | 1 => new(&mut fresh),
                2 => 0,
                3 => found.map_or(0, |found| found[n]),
                4 => work.finished[n],
                _ if has(own, file) && acts % 3 != 0 => new(&mut fresh),
                _ => before,
            };
            work.is_clean &= work.now[n] == before || has(own, file);
        }
        let differs = |old: [u32; 4]| {
            let differs = (0..4).filter(|&n| old[n] != work.now[n]);
            differs.map(|n| FILES[n].to_owned()).collect::<Vec<_>>()
        };
        let at = seen.len().to_string();
        seen.push(work.now);
        let mut looked = Changed {
            files: differs([0; 4]),
            since: found.map(differs),
            end: Some(Stand {
                head: at.clone(),
                all: at.clone(),
                tips: vec![at],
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
            work.now
        ));
        work.is_clean &= how.is_none() && looked.unknown.is_none();
        if how.is_none() {
            for n in (0..4).filter(|&n| has(own, FILES[n])) {
                work.finished[n] = work.now[n];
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
            !is_joined || work.now == work.finished,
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
        steps in prop::collection::vec(any::<(u8, u8, u8, u16, u8)>(), 60),
    ) {
        plays_with_files(steps)?;
    }
}

// ---- round 2 ----
/// Anything happens to four files that pieces have and one that nobody may have. Then a piece gets all
/// files that others have in a folder, puts back the rest, and finishes. Is its work joined?
fn r6_way_out(steps: Vec<(u8, u8, u8, u32, u8)>) -> Result<usize, TestCaseError> {
    const FILES: [&str; 5] = ["src/a", "src/b", "src/ui/c", "src/ui/d", "docs/x"];
    const OWNED: [&[&str]; 9] = [
        &["src/a"], &["src/b"], &["src/a", "src/b"], &["src/ui/"], &["src/ui/c", "src/a"], &["src/ui/d"],
        &["src/"], &["src/a", "src/ui/"], &["src/b", "src/ui/d"],
    ];
    let has = |own: &[String], file: &str| own.iter().any(|path| path == file || path.ends_with('/') && file.starts_with(path.as_str()));
    let mut play = play();
    let mut pieces: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // now, files of those with work there, log
    let mut folders: BTreeMap<String, ([u32; 5], std::collections::BTreeSet<String>, Vec<String>)> = BTreeMap::new();
    let mut seen: Vec<[u32; 5]> = Vec::new();
    let (mut now, mut fresh, mut checked) = (1, 0, 0);
    let total = steps.len();
    let calm = (0..60).map(|_| (0u8, 11u8, 0u8, u32::MAX, 9u8));
    for (step, (pick, end, own, acts, look)) in steps.into_iter().chain(calm).enumerate() {
        let is_calm = step >= total;
        if matches!(play.actions.last(), Some(Action::Close(_))) { break; }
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
            let own: Vec<String> = if is_calm {
                let Some((home, (_, files, _))) = folders.iter().find(|(home, f)| !f.1.is_empty() && !f.2.last().unwrap().contains("CHECKED") && !home.is_empty()) else { return Ok(checked) };
                let _ = home;
                files.iter().cloned().collect()
            } else {
                OWNED[own as usize % OWNED.len()].iter().map(|f| (*f).to_owned()).collect()
            };
            let id = format!("{}{}", if is_calm { "z" } else { "p" }, pieces.len());
            pieces.insert(id.clone(), own.clone());
            let own: Vec<&str> = own.iter().map(String::as_str).collect();
            play.says(&turn.label, json!({"plan": "x", "pieces": [writes(&id, &own)]}), now);
            continue;
        };
        let own = pieces[&piece].clone();
        let home = folder(&play, &turn.label).unwrap();
        let from = turn.swarm.as_ref().unwrap().home.as_ref().unwrap().from.as_ref();
        let found = from.map(|stand| seen[stand.all.parse::<usize>().unwrap()]);
        let is_last = piece.starts_with('z');
        let work = folders.entry(home).or_default();
        for (n, file) in FILES.iter().enumerate() {
            work.0[n] = match (acts >> (4 * n)) & 15 {
                _ if is_calm => if has(&own, file) { work.0[n] } else { 0 },
                0 | 1 => { fresh += 1; fresh }
                2 => 0,
                3 => found.map_or(0, |found| found[n]),
                _ if has(&own, file) && acts % 3 != 0 => { fresh += 1; fresh }
                _ => work.0[n],
            };
        }
        let cur = work.0;
        let differs = |old: [u32; 5]| (0..5).filter(|&n| old[n] != cur[n]).map(|n| FILES[n].to_owned()).collect::<Vec<_>>();
        let at = seen.len().to_string();
        seen.push(cur);
        let mut looked = Changed {
            files: differs([0; 5]), since: found.map(differs),
            end: Some(Stand { head: at.clone(), all: at.clone(), tips: vec![at] }), ..Changed::default()
        };
        match look % 10 {
            0 => looked.unknown = Some("the folder was made again".into()),
            1 => looked = Changed { files: looked.files, unknown: Some("not saved".into()), ..Changed::default() },
            2 => looked = Changed { unknown: Some("Git failed".into()), ..Changed::default() },
            _ => {}
        }
        let how = ["fails", "waits", "waits", "is cut short"].get(usize::from(end) % 12).copied();
        let how = if is_calm { None } else { how };
        if matches!(how, None | Some("is cut short")) && (looked.unknown.is_some() || !looked.files.is_empty()) {
            work.1.extend(own.iter().cloned());
        }
        let is_check = is_last && found.is_some() && work.1.iter().all(|file| own.contains(file));
        work.2.push(format!("{} {own:?} {} {cur:?} {looked:?}{}", turn.label, how.unwrap_or("is done"), if is_check { " CHECKED" } else { "" }));
        let log = work.2.join("\n");
        let changed = Some(looked);
        let stops = |why| TurnEnd { changed: changed.clone(), ..stopped(now, why) };
        let end = TurnEnd { changed: changed.clone(), ..super::swarm_fallback::at(now) };
        match how {
            Some("fails") => play.fails(&turn.label, stops("context_overflow")),
            Some("waits") => play.fails(&turn.label, stops("rate_limit")),
            Some(_) => play.end_as(&turn.label, &cut_short(), end),
            None => play.end_as(&turn.label, &AgentOutcome::Completed(json!({"summary": "s"})), end),
        }
        if !is_check { continue }
        let result = posted(&play, &piece).unwrap();
        checked += 1;
        let is_joined = ["outside", "in_doubt", "unknown"].iter().all(|key| result.get(*key).is_none());
        // Found already: a doubt that is written as a folder which nobody there has.
        let is_folder = result.get("outside").is_none() && result.get("unknown").is_none()
            && result["in_doubt"].as_array().is_some_and(|all| all.iter().all(|one| one.as_str().unwrap().ends_with('/') && !own.contains(&one.as_str().unwrap().to_owned())));
        if is_folder { R6_FOLDERS.fetch_add(1, std::sync::atomic::Ordering::SeqCst); continue }
        prop_assert!(is_joined, "no way out: {result}\n{log}");
    }
    Ok(checked)
}
static R6_FOLDERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static R6_CHECKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 4_000, max_shrink_iters: 100_000, ..ProptestConfig::default() })]
    #[test]
    fn r6_state_there_is_a_way_out(steps in prop::collection::vec(any::<(u8, u8, u8, u32, u8)>(), 25)) {
        let n = r6_way_out(steps)?;
        let all = R6_CHECKED.fetch_add(n, std::sync::atomic::Ordering::SeqCst) + n;
        if all % 500 < n { eprintln!("CHECKED {all} folders {}", R6_FOLDERS.load(std::sync::atomic::Ordering::SeqCst)); }
    }
    #[test]
    fn r6_state_authors_play_longer(steps in prop::collection::vec(any::<(u8, u8, u8, u16, u8)>(), 60)) {
        plays_with_files(steps)?;
    }
}
/// `q` never starts: its launch cannot be made. Nobody touched the finished work of `p`.
#[test]
fn r6_state_a_turn_that_never_ran_puts_nothing_in_doubt() {
    let mut play = play();
    let pieces = [writes("p", &["src/a", "src/b"]), writes("q", &["src/a"]), writes("r", &["src/a"])];
    hands_out(&mut play, "coordinator #1", &pieces);
    let done = || AgentOutcome::Completed(json!({"summary": "Changed."}));
    let both = &["src/a", "src/b"][..];
    let mut first = looked(both, &[], Some("c1"), false);
    first.changed.as_mut().unwrap().since = None;
    play.end_as("@p p", &done(), first);
    play.end_as("@q q", &AgentOutcome::Failed { reason: "its folder cannot be used".into() }, TurnEnd { changed: None, ..super::swarm_fallback::at(3) });
    let q = posted(&play, "q");
    play.end_as("@r r", &done(), looked(both, &["src/a"], Some("c3"), false));
    let r = posted(&play, "r").unwrap();
    assert_eq!(r.get("in_doubt"), None, "{r} {q:?}");
}

/// `q` overwrote `src/b`. `r` has it, and says itself that it did not put it right.
#[test]
fn r6_state_one_that_says_it_is_not_done_settles() {
    let mut play = play();
    let pieces = [writes("p", &["src/a", "src/b"]), writes("q", &["src/a"]), writes("r", &["src/a", "src/b"])];
    hands_out(&mut play, "coordinator #1", &pieces);
    let done = || AgentOutcome::Completed(json!({"summary": "Changed."}));
    let both = &["src/a", "src/b"][..];
    let mut first = looked(both, &[], Some("c1"), false);
    first.changed.as_mut().unwrap().since = None;
    play.end_as("@p p", &done(), first);
    play.end_as("@q q", &done(), looked(both, &["src/b"], Some("c2"), false));
    let says = AgentOutcome::Completed(json!({"summary": "Only src/a.", "not_done": ["src/b is still overwritten"]}));
    play.end_as("@r r", &says, looked(both, &["src/a"], Some("c3"), false));
    let r = posted(&play, "r").unwrap();
    assert!(r.get("in_doubt").is_some(), "{r}");
}
/// One piece after the other changes 500 more files of the finished work of `p`.
#[test]
fn r6_state_many_doubts_fit() {
    let mut play = play();
    let mut pieces = vec![writes("p", &["src/"])];
    pieces.extend((0..12).map(|n| writes(&format!("q{n}"), &["src/a"])));
    hands_out(&mut play, "coordinator #1", &pieces);
    let done = || AgentOutcome::Completed(json!({"summary": "Changed."}));
    let mut first = looked(&["src/"], &[], Some("c"), false);
    first.changed.as_mut().unwrap().since = None;
    play.end_as("@p p", &done(), first);
    let mut sizes = Vec::new();
    for n in 0..12 {
        let names: Vec<String> = (0..500).map(|i| format!("src/{n}/{i:04}{}", "x".repeat(40))).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        play.end_as(&format!("@q{n} q{n}"), &done(), looked(&["src/"], &names, Some("c"), false));
        sizes.push(posted(&play, &format!("q{n}")).unwrap().to_string().len());
    }
    eprintln!("SIZES {sizes:?}");
    assert!(sizes.iter().all(|&size| size < 1_000_000), "{sizes:?}");
}
