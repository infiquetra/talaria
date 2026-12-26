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
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 1_500, ..ProptestConfig::default() })]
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
#[test]
fn a_second_try_puts_back_what_the_first_one_overwrote() {
    let stand = |commit: &str| Stand {
        head: commit.into(),
        all: commit.into(),
        tips: vec![commit.into()],
    };
    for (since, still) in [(vec![], None), (vec!["src/b"], Some(json!(["src/b"])))] {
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
        play.end_as("@q q (try 2)", &done, ends(&since));
        play.end_as("@r r", &done, ends(&[]));
        let turn = coordinator(&play);
        play.says(&turn, json!({"done": true, "answer": "Fixed."}), 5);
        let turn = play.on().first().map(|(label, _)| (*label).to_owned());
        if let Some(turn) = turn {
            play.says(&turn, json!({"done": true, "answer": "Fixed."}), 6);
        }
        let last = &play.result()["pieces"][2];
        assert_eq!(last.get("still_overwritten"), still.as_ref(), "{last}");
    }
}

// ---- review 5 probes ----
fn r5_stand(commit: &str) -> Stand {
    Stand { head: commit.into(), all: commit.into(), tips: vec![commit.into()] }
}
fn r5_end(files: &[&str], since: Option<&[&str]>, commit: Option<&str>, unknown: Option<&str>) -> TurnEnd {
    TurnEnd {
        changed: Some(Changed {
            since: since.map(|s| changed(s).files),
            end: commit.map(r5_stand),
            unknown: unknown.map(str::to_owned),
            ..changed(files)
        }),
        ..at(2)
    }
}
fn r5_results(play: &mut Play) -> Value {
    for n in 0..3 {
        let turn = play.on().first().map(|(label, _)| (*label).to_owned());
        let Some(turn) = turn else { break };
        play.says(&turn, json!({"done": true, "answer": "Fixed."}), 5 + n);
    }
    play.result()["pieces"].clone()
}
/// Nobody could tell what `q` changed of the finished work of `p`. `r` does not have `src/b`.
#[test]
fn r5_state_unknown_find_is_forgotten() {
    let mut play = play();
    let pieces = [writes("p", &["src/a", "src/b"]), writes("q", &["src/a"]), writes("r", &["src/a"])];
    hands_out(&mut play, "coordinator #1", &pieces);
    let done = AgentOutcome::Completed(json!({"summary": "Changed."}));
    let both = ["src/a", "src/b"];
    play.end_as("@p p", &done, r5_end(&both, None, None, Some("not saved")));
    play.end_as("@q q", &done, r5_end(&both, None, Some("c2"), None));
    play.end_as("@r r", &done, r5_end(&both, Some(&["src/a"]), Some("c3"), None));
    let pieces = r5_results(&mut play);
    assert!(pieces[1]["changes_unknown"].is_string(), "{pieces}");
    let last = &pieces[2];
    assert!(last.get("still_overwritten").is_some() || last.get("changes_unknown").is_some(), "{last}");
}
/// `r` was to put `src/b` right and was cut short before it did.
#[test]
fn r5_state_cut_short_counts_as_put_right() {
    let mut play = play();
    let pieces = [writes("p", &["src/a", "src/b"]), writes("q", &["src/a"]), writes("r", &["src/b"]), writes("s", &["src/a"])];
    hands_out(&mut play, "coordinator #1", &pieces);
    let done = AgentOutcome::Completed(json!({"summary": "Changed."}));
    let cut = AgentOutcome::CutShort {
        value: json!({"summary": "Not yet."}),
        cut_short: talaria_workflow::engine::CutShort { steps: Some(60), limit: Some(60), saved_branch: None },
    };
    let both = ["src/a", "src/b"];
    play.end_as("@p p", &done, r5_end(&both, None, Some("c1"), None));
    play.end_as("@q q", &done, r5_end(&both, Some(&["src/b"]), Some("c2"), None));
    play.end_as("@r r", &cut, r5_end(&both, Some(&[]), Some("c2"), None));
    play.end_as("@s s", &done, r5_end(&both, Some(&["src/a"]), Some("c3"), None));
    let pieces = r5_results(&mut play);
    assert_eq!(pieces[2]["outcome"], "cut_short");
    assert!(pieces[3].get("still_overwritten").is_some(), "{}", pieces[3]);
}

/// Which holes that are known already the play may use.
#[derive(Clone, Copy)]
struct R5Holes { owner_fails: bool, cut_is_done: bool, first_unsaved: bool, unknown: bool }

#[derive(Clone, Default)]
struct R5Folder { cur: [u32; 4], ok: Vec<std::collections::BTreeSet<u32>>, clean: bool, log: Vec<String> }

fn r5_fuzz(steps: Vec<(u8, u8, u8, u16, u8)>, holes: R5Holes) -> Result<usize, TestCaseError> {
    const F: [&str; 4] = ["src/a", "src/b", "src/ui/c", "src/ui/d"];
    const OWN: [&[&str]; 9] = [
        &["src/a"], &["src/b"], &["src/a", "src/b"], &["src/ui/"], &["src/ui/c", "src/a"], &["src/ui/d"],
        &["src/"], &["src/a", "src/ui/"], &["src/b", "src/ui/d"],
    ];
    let has = |own: &[&str], f: &str| own.iter().any(|o| if o.ends_with('/') { f.starts_with(o) } else { *o == f });
    let mut play = play();
    let mut files: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let mut folders: BTreeMap<String, R5Folder> = BTreeMap::new();
    let mut snaps: BTreeMap<String, [u32; 4]> = BTreeMap::new();
    let (mut now, mut fresh, mut joins) = (1, 0u32, 0);
    for (pick, how, own_pick, mods, unknown) in steps {
        if matches!(play.actions.last(), Some(Action::Close(_))) { break; }
        now += 1;
        if play.running.is_empty() {
            let actions = match play.swarm.asking() {
                Some(_) => play.swarm.answered(Decision::Rerun, ResolutionSource::Operator),
                None => match play.swarm.opens_at() { Some(at) => play.swarm.passed(at), None => break },
            };
            play.take(actions);
            continue;
        }
        let turn = play.running[pick as usize % play.running.len()].clone();
        let Some(piece) = turn.swarm.as_ref().unwrap().piece.clone() else {
            let id = format!("p{}", files.len());
            let own = OWN[own_pick as usize % OWN.len()].to_vec();
            files.insert(id.clone(), own.clone());
            play.says(&turn.label, json!({"plan": "x", "pieces": [writes(&id, &own)]}), now);
            continue;
        };
        let own = files[&piece].clone();
        let home = folder(&play, &turn.label).unwrap();
        let from = turn.swarm.as_ref().unwrap().home.as_ref().unwrap().from.clone();
        let place = folders.entry(home).or_insert_with(|| R5Folder { ok: vec![[0].into(); 4], clean: true, ..R5Folder::default() });
        let before = place.cur;
        for n in 0..4 {
            let found = from.as_ref().map_or(0, |s| snaps[&s.all][n]);
            match (mods >> (4 * n)) & 15 {
                0 | 1 => { fresh += 1; place.cur[n] = fresh }
                2 => place.cur[n] = 0,
                3 => place.cur[n] = found,
                4 => place.cur[n] = *place.ok[n].iter().next_back().unwrap(),
                _ if has(&own, F[n]) && mods % 3 != 0 => { fresh += 1; place.cur[n] = fresh }
                _ => {}
            }
            if place.cur[n] != before[n] && !has(&own, F[n]) { place.clean = false }
        }
        let cur = place.cur;
        let differs = |old: [u32; 4]| -> Vec<String> { (0..4).filter(|&n| old[n] != cur[n]).map(|n| F[n].to_owned()).collect() };
        let id = format!("s{}", snaps.len());
        snaps.insert(id.clone(), cur);
        let mut changed = Changed {
            files: differs([0; 4]),
            since: from.as_ref().map(|s| differs(snaps[&s.all])),
            end: Some(r5_stand(&id)),
            ..Changed::default()
        };
        let is_first = from.is_none();
        let is_again = turn.label.contains("(try");
        // One that has the files and is done, although not all is known, is a hole of its own.
        let is_open = holes.unknown;
        let mode = match if is_open { unknown % 12 } else { 11 } {
            0 => { changed.unknown = Some("again".into()); "again" }
            1 if !is_again && (!is_first || holes.first_unsaved) => {
                changed = Changed { files: changed.files, unknown: Some("unsaved".into()), ..Changed::default() }; "unsaved"
            }
            2 if !is_again && (!is_first || holes.first_unsaved) => {
                changed = Changed { unknown: Some("error".into()), ..Changed::default() }; "error"
            }
            _ => "known",
        };
        if mode != "known" { place.clean = false }
        let how = match how % 12 { 0 => "fail", 1..=3 => "limit", 4 if !holes.cut_is_done => "cut", 4 => "done", _ => "done" };
        place.log.push(format!("{} {own:?} {how} {mode} {before:?} -> {cur:?} files {:?} since {:?}", turn.label, changed.files, changed.since));
        for n in 0..4 {
            if !has(&own, F[n]) { continue }
            match how {
                "done" => place.ok[n] = [cur[n]].into(),
                "cut" => { place.ok[n].insert(cur[n]); }
                _ if !holes.owner_fails => { place.ok[n].insert(cur[n]); place.clean = false }
                _ => place.clean = false,
            }
        }
        let place = place.clone();
        let end = TurnEnd { changed: Some(changed.clone()), ..at(now) };
        let value = json!({"summary": "s"});
        match how {
            "fail" => play.fails(&turn.label, TurnEnd { changed: Some(changed), ..stopped(now, "context_overflow") }),
            "limit" => play.fails(&turn.label, TurnEnd { changed: Some(changed), ..stopped(now, "rate_limit") }),
            "cut" => {
                let cut_short = talaria_workflow::engine::CutShort { steps: None, limit: None, saved_branch: None };
                play.end_as(&turn.label, &AgentOutcome::CutShort { value, cut_short }, end)
            }
            _ => play.end_as(&turn.label, &AgentOutcome::Completed(value), end),
        }
        let result = play.actions.iter().find_map(|action| match action {
            Action::Post { post, .. } => Some(json!(post)).filter(|post| post["type"] == "result" && post["piece"] == json!(piece)),
            _ => None,
        });
        if let Some(result) = result.filter(|_| how == "done") {
            let is_joined = ["outside", "still", "unknown"].iter().all(|key| result.get(*key).is_none_or(Value::is_null));
            let bad: Vec<_> = (0..4).filter(|&n| !place.ok[n].contains(&cur[n])).map(|n| F[n]).collect();
            joins += usize::from(is_joined);
            prop_assert!(!is_joined || bad.is_empty(), "joined with a wrong {bad:?}\n{}", place.log.join("\n"));
            prop_assert!(is_joined || !place.clean, "left out: {result}\n{}", place.log.join("\n"));
        }
    }
    Ok(joins)
}
fn r5_steps() -> impl Strategy<Value = Vec<(u8, u8, u8, u16, u8)>> {
    prop::collection::vec((any::<u8>(), any::<u8>(), any::<u8>(), any::<u16>(), any::<u8>()), 60)
}
proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 6_000, max_shrink_iters: 200_000, ..ProptestConfig::default() })]
    #[test]
    fn r5_fuzz_without_the_known_holes(steps in r5_steps()) {
        r5_fuzz(steps, R5Holes { owner_fails: false, cut_is_done: false, first_unsaved: false, unknown: false })?;
    }
    #[test]
    fn r5_fuzz_first_unsaved(steps in r5_steps()) {
        r5_fuzz(steps, R5Holes { owner_fails: false, cut_is_done: false, first_unsaved: true, unknown: true })?;
    }
    #[test]
    fn r5_fuzz_owner_fails(steps in r5_steps()) {
        r5_fuzz(steps, R5Holes { owner_fails: true, cut_is_done: false, first_unsaved: false, unknown: false })?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 6_000, max_shrink_iters: 20_000, ..ProptestConfig::default() })]
    #[test]
    fn r5_fuzz_with_unknown_ones(steps in r5_steps()) {
        r5_fuzz(steps, R5Holes { owner_fails: false, cut_is_done: false, first_unsaved: false, unknown: true })?;
    }
}
/// `q` finished `src/b`, but not all is known of its folder. `r` does not have `src/b` and puts it
/// back to what `p` had made.
#[test]
fn r5_state_finished_work_of_an_unknown_piece_is_taken_back() {
    let mut play = play();
    let pieces = [writes("p", &["src/a", "src/b"]), writes("q", &["src/b"]), writes("r", &["src/a"])];
    hands_out(&mut play, "coordinator #1", &pieces);
    let done = AgentOutcome::Completed(json!({"summary": "Changed."}));
    let both = ["src/a", "src/b"];
    play.end_as("@p p", &done, r5_end(&both, None, Some("c1"), None));
    play.end_as("@q q", &done, r5_end(&both, Some(&["src/b"]), Some("c2"), Some("it deleted its folder")));
    let from = play.running("@r r").swarm.as_ref().unwrap().home.as_ref().unwrap().from.clone();
    assert_eq!(from.unwrap().all, "c1", "compared with what was there before `q`");
    // So `src/b`, which is as `p` left it, is no difference.
    play.end_as("@r r", &done, r5_end(&both, Some(&["src/a"]), Some("c3"), None));
    let pieces = r5_results(&mut play);
    let last = &pieces[2];
    assert!(last.get("outside").is_some() || last.get("still_overwritten").is_some() || last.get("changes_unknown").is_some(), "{last}");
}

/// `q` may change `src/b`, does half of it, runs out of models and is given up. `r` has only `src/a`.
#[test]
fn r5_state_given_up_owner_is_laundered() {
    let route = |model: &str| json!({"model": model, "provider": model, "effort": "high"});
    let role = |ladder: Value| json!({"tools": ["file"], "ladder": [ladder]});
    let charter = Charter::parse(&json!({
        "charter": {"goal": "Fix it.", "criteria": ["It is fixed."], "files": {"allowed": ["src/"]}},
        "roles": {"coordinator": role(json!([route("lead")])), "worker": role(json!([route("one"), route("two")]))},
        "budget": {"at_once": 4},
    }))
    .unwrap();
    let mut play = Play::with(charter, None);
    let pieces = [writes("p", &["src/a", "src/b"]), writes("q", &["src/a", "src/b"]), writes("r", &["src/a"])];
    hands_out(&mut play, "coordinator #1", &pieces);
    let done = AgentOutcome::Completed(json!({"summary": "s"}));
    let both = ["src/a", "src/b"];
    play.end_as("@p p", &done, r5_end(&both, None, Some("c1"), None));
    let half = |now| TurnEnd { changed: r5_end(&both, Some(&["src/b"]), Some("c2"), None).changed, ..stopped(now, "billing") };
    play.fails("@q q", half(3));
    if let Some(label) = workers(&play).first().map(|l| l.to_string()) { play.fails(&label, half(4)); }
    let turn = coordinator(&play);
    play.says(&turn, json!({"plan": "x"}), 5);
    let turn = coordinator(&play);
    play.says(&turn, json!({"plan": "x", "drop": ["q"]}), 6);
    for _ in 0..4 {
        if workers(&play).contains(&"@r r") { break; }
        let actions = play.swarm.answered(Decision::Rerun, ResolutionSource::Operator);
        play.take(actions);
    }
    play.end_as("@r r", &done, r5_end(&both, Some(&["src/a"]), Some("c3"), None));
    let post = play.actions.iter().find_map(|action| match action {
        Action::Post { post, .. } => Some(json!(post)).filter(|p| p["type"] == "result" && p["piece"] == "r"),
        _ => None,
    }).unwrap();
    assert!(post.get("still").is_some() || post.get("outside").is_some() || post.get("unknown").is_some(), "{post}");
}
/// `q` has `src/b` and is done, but not all is known. `r` does not touch it.
#[test]
fn r5_state_the_next_one_is_blamed_for_an_unknown_piece() {
    let mut play = play();
    let pieces = [writes("p", &["src/a", "src/b"]), writes("q", &["src/b"]), writes("r", &["src/a"])];
    hands_out(&mut play, "coordinator #1", &pieces);
    let done = AgentOutcome::Completed(json!({"summary": "Changed."}));
    let both = ["src/a", "src/b"];
    play.end_as("@p p", &done, r5_end(&both, None, Some("c1"), None));
    play.end_as("@q q", &done, r5_end(&both, Some(&["src/b"]), Some("c2"), Some("it deleted its folder")));
    // Compared with `c1`, the change of `q` is in it.
    play.end_as("@r r", &done, r5_end(&both, Some(&both), Some("c3"), None));
    let pieces = r5_results(&mut play);
    assert_eq!(pieces[2].get("outside"), None, "{}", pieces[2]);
}
