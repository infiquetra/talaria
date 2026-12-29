//! What an assignment of a Hyper plan starts from when it depends on others.
use super::hyper_joined_work::{Hyper, commit, git, list};
use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use talaria_workflow::join;

/// What the agent of assignment `id` was told, the newest one last.
pub(super) fn told(hyper: &Hyper, id: &str) -> Vec<String> {
    let frames = hyper.h.wire.frames();
    let texts = frames.iter().filter(|f| f.method == "prompt.submit");
    let texts = texts.map(|f| f.params["text"].as_str().unwrap().to_owned());
    texts
        .filter(|text| text.contains(&format!("work on {id}\n")))
        .collect()
}

/// The worktree record of the assignment with this title.
pub(super) fn record(folder: &Path, title: &str) -> Value {
    let records = records(folder);
    let call = records
        .iter()
        .rfind(|r| r["t"] == "call_intent" && r["label"] == title);
    let call = &call.unwrap()["call_id"];
    let name = format!(
        "{}-{}",
        call["digest"].as_str().unwrap(),
        call["occurrence"]
    );
    let file = folder.join("worktrees").join(format!("{name}.json"));
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}
pub(super) fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}
pub(super) fn plan_of(folder: &Path) -> join::JoinPlan {
    join::plan(folder).unwrap()
}
/// The commits of all assignments, by the first line of their messages.
fn commit_of(hyper: &Hyper, subject: &str) -> String {
    let found = git(
        &hyper.repo,
        &[
            "log",
            "--all",
            "--format=%H",
            "--grep",
            &format!("^{subject}$"),
        ],
    );
    assert_eq!(found.lines().count(), 1, "{subject}: {found}");
    found
}
pub(super) fn holds(hyper: &Hyper, commit: &str, inside: &str) -> bool {
    let inside = std::process::Command::new("git")
        .arg("-C")
        .arg(&hyper.repo)
        .args(["merge-base", "--is-ancestor", inside, commit])
        .status();
    inside.unwrap().success()
}

#[test]
fn an_assignment_starts_from_the_joined_work_of_its_prerequisites() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.writes("b", "b.txt", "from b");
    hyper.works("d", |dir| {
        let both = ["a.txt", "b.txt"].map(|file| fs::read_to_string(dir.join(file)).unwrap());
        commit(dir, "d.txt", &both.join(", "));
    });
    let start = git(&hyper.repo, &["rev-parse", "HEAD"]);
    let check = "test -f a.txt && test -f b.txt && test -f d.txt";
    let (code, folder, outcome) = hyper.run(Some(check), &["a", "b", "d<a,b"]);
    assert_eq!(code, 0, "{outcome}");
    let work = &outcome["joined_work"];
    let all = json!(["Title a", "Title b", "Title d"]);
    assert_eq!(work["assignments"], all, "{outcome}");
    assert_eq!(hyper.file(&work["branch"], "d.txt"), "from a, from b");
    // Our own merges are nobody's work, and are not told of.
    assert!(work.get("notes").is_none(), "{outcome}");
    // Every commit is there under its own id, once.
    let branch = text(&work["branch"]);
    for file in ["a.txt", "b.txt", "d.txt"] {
        let made = commit_of(&hyper, &format!("write {file}"));
        assert!(holds(&hyper, branch, &made), "{file}");
    }
    // The agent was told what its folder holds, and so was the journal.
    let told = told(&hyper, "d");
    let words = "The folder starts from the committed work of \"Title a\" and \"Title b\".";
    assert!(told[0].contains(words), "{}", told[0]);
    assert!(!told[0].contains("not have"), "{}", told[0]);
    let logged = fs::read_to_string(folder.join("journal.jsonl")).unwrap();
    assert!(
        logged.contains(&json!(format!("runner: agent Title d: {words}")).to_string()),
        "{logged}"
    );
    // The person's checkout is as it was, and nothing of the join is left in the way.
    assert_eq!(git(&hyper.repo, &["rev-parse", "HEAD"]), start);
    assert_eq!(git(&hyper.repo, &["status", "--porcelain"]), "");
    let trees = git(&hyper.repo, &["worktree", "list", "--porcelain"]);
    assert!(!trees.contains("checkout"), "{trees}");

    // `talaria workflow join` sees one start, and counts what the agents made.
    let plan = plan_of(&folder);
    assert_eq!(plan.starting_commits, [start]);
    assert!(plan.complete, "{plan:?}");
    assert_eq!(plan.commits.to_join, 3, "{plan:?}");
    let commits = plan.agents.iter().map(|agent| {
        let own = agent.sources.iter().flat_map(|source| &source.commits);
        own.map(|commit| commit.subject.as_str())
            .collect::<Vec<_>>()
    });
    assert_eq!(
        commits.collect::<Vec<_>>(),
        [["write a.txt"], ["write b.txt"], ["write d.txt"]]
    );
    let notes = plan.notes.join("\n");
    assert!(
        notes.contains(&format!("agent Title d: {words}")),
        "{notes}"
    );
}

#[test]
fn a_changelog_that_every_assignment_adds_to_keeps_no_work_out() {
    let hyper = Hyper::new();
    let log = "CHANGELOG.md";
    commit(&hyper.repo, log, "# Changes\n\n- older\n");
    let add = |id: &str| {
        let line = format!("- by {id}\n- older");
        hyper.works(id, move |dir| {
            let text = fs::read_to_string(dir.join(log)).unwrap();
            commit(dir, log, &text.replacen("- older", &line, 1));
        });
    };
    ["a", "b", "c", "d"].into_iter().for_each(add);
    // `d` starts from the work of two, and the end adds that of `c`, which nobody waits for.
    let check = "test $(grep -c '^- by' CHANGELOG.md) -eq 4";
    let (code, folder, outcome) = hyper.run(Some(check), &["a", "b", "c", "d<a,b"]);
    assert_eq!(code, 0, "{outcome}");
    let work = &outcome["joined_work"];
    assert!(work.get("set_aside").is_none(), "{outcome}");
    let joined = hyper.file(&work["branch"], log);
    let mut lines: Vec<&str> = joined.lines().filter(|line| line.contains("by")).collect();
    lines.sort_unstable();
    assert_eq!(lines, ["- by a", "- by b", "- by c", "- by d"], "{joined}");
    let notes = list(&work["notes"]);
    let [first, second] = &notes[..] else {
        panic!("{notes:?}");
    };
    // Which of two that work at the same time is joined first depends on when they are done.
    let words = |name: &str| {
        format!(
            "In CHANGELOG.md, Title {name} added text where other work had added some too. All of it is there, in the order it was joined."
        )
    };
    let at_start = ["a", "b"].map(words);
    let at_start = at_start.iter().find(|words| *words == text(first));
    let at_start = at_start.unwrap_or_else(|| panic!("{notes:?}"));
    assert!(text(second).contains("Title c") || text(second).contains("Title d"));
    // The agent that starts from it knows it, and so does the person at the run.
    let told = told(&hyper, "d");
    assert!(told[0].contains(at_start), "{}", told[0]);
    let logged = fs::read_to_string(folder.join("journal.jsonl")).unwrap();
    assert!(logged.contains(at_start), "{logged}");
}

#[test]
fn a_chain_needs_no_join_and_every_assignment_stands_on_the_one_before() {
    let hyper = Hyper::new();
    hyper.writes("a", "file", "one\n");
    for (id, before, after) in [("b", "one\n", "two\n"), ("c", "two\n", "three\n")] {
        hyper.works(id, move |dir| {
            assert_eq!(fs::read_to_string(dir.join("file")).unwrap(), before);
            commit(dir, "file", after);
        });
    }
    // Both ways to say it: the work of `b` holds that of `a`.
    let (code, folder, outcome) = hyper.run(Some("grep three file"), &["a", "b<a", "c<a,b"]);
    assert_eq!(code, 0, "{outcome}");
    let all = json!(["Title a", "Title b", "Title c"]);
    assert_eq!(outcome["joined_work"]["assignments"], all, "{outcome}");
    let ends = git(&hyper.repo, &["log", "--all", "--merges", "--format=%s"]);
    assert_eq!(ends, "Join Title c", "only the end joins");
    let start = record(&folder, "Title c");
    let of_b = git(
        &hyper.repo,
        &["rev-parse", text(&record(&folder, "Title b")["branch"])],
    );
    assert_eq!(start["base_commit"], of_b);
    assert_eq!(plan_of(&folder).commits.to_join, 3);
}

#[test]
fn work_that_does_not_fit_a_start_is_named_to_the_agent_and_at_the_end() {
    let hyper = Hyper::new();
    hyper.writes("a", "tracked", "from a");
    hyper.writes("b", "tracked", "from b");
    hyper.works("d", |dir| {
        let there = fs::read_to_string(dir.join("tracked")).unwrap();
        commit(dir, "d.txt", &there);
    });
    let (code, folder, outcome) = hyper.run(Some("test -f d.txt"), &["a", "b", "d<a,b"]);
    assert_eq!(code, 5, "{outcome}");
    let work = &outcome["joined_work"];
    assert_eq!(work["assignments"], json!(["Title a", "Title d"]));
    assert_eq!(hyper.file(&work["branch"], "d.txt"), "from a");
    assert_eq!(work["set_aside"][0]["assignment"], "Title b");
    let branch = text(&record(&folder, "Title b")["branch"]).to_owned();
    let told = told(&hyper, "d");
    let words = [
        "The folder starts from the committed work of \"Title a\".".to_owned(),
        format!(
            "The folder's history does not have commits of \"Title b\": conflicts in tracked (also changed by Title a), on branch {branch}."
        ),
    ];
    for words in words {
        assert!(told[0].contains(&words), "{}", told[0]);
    }
    let notes = list(&work["notes"]);
    let note = "The start of Title d does not have commits of Title b: conflicts in tracked (also changed by Title a)";
    assert!(notes.iter().any(|n| text(n).starts_with(note)), "{notes:?}");
}

#[test]
fn work_that_others_stand_on_is_joined_with_theirs_before_the_rest() {
    let hyper = Hyper::new();
    hyper.writes("a", "tracked", "from a");
    hyper.writes("b", "tracked", "from b");
    hyper.writes("d", "d.txt", "from d");
    // In the order they finished, `b` would keep out both `a` and what stands on it.
    let (code, _, outcome) = hyper.run(None, &["b", "a", "d<a"]);
    assert_eq!(code, 5, "{outcome}");
    let work = &outcome["joined_work"];
    assert_eq!(
        work["assignments"],
        json!(["Title a", "Title d"]),
        "{outcome}"
    );
    assert_eq!(list(&work["set_aside"]).len(), 1, "{outcome}");
    assert_eq!(work["set_aside"][0]["assignment"], "Title b");
    // What `d` stands on is not its change.
    let why = text(&work["set_aside"][0]["why"]);
    assert_eq!(why, "conflicts in tracked (also changed by Title a)");
}

/// Two change one file and Talaria merges them, a third stands on both, and a fourth is in their
/// way. The third is named only when it changed the file itself.
#[test]
fn a_conflict_names_who_changed_the_file_and_not_who_stands_on_them() {
    let long = |a: &str, b: &str, c: &str| format!("{a}\n2\n3\n4\n{c}\n6\n7\n8\n{b}\n");
    for (writes, named) in [
        (false, "Title a, Title b"),
        (true, "Title a, Title b, Title c"),
    ] {
        let hyper = Hyper::new();
        commit(&hyper.repo, "long", &long("1", "9", "5"));
        for (id, text) in [
            ("a", long("a", "9", "5")),
            ("b", long("1", "b", "5")),
            ("d", long("d", "9", "5")),
        ] {
            hyper.writes(id, "long", &text);
        }
        let both = long("a", "b", "5");
        let its_own = long("a", "b", "c");
        hyper.works("c", move |dir| {
            assert_eq!(fs::read_to_string(dir.join("long")).unwrap(), both);
            commit(dir, "c.txt", "from c");
            if writes {
                commit(dir, "long", &its_own);
            }
        });
        let (code, _, outcome) = hyper.run(None, &["a", "b", "c<a,b", "d"]);
        assert_eq!(code, 5, "{outcome}");
        let work = &outcome["joined_work"];
        assert_eq!(list(&work["set_aside"]).len(), 1, "{outcome}");
        assert_eq!(work["set_aside"][0]["assignment"], "Title d");
        let why = text(&work["set_aside"][0]["why"]);
        // In which order depends on who was done first.
        let names = why.strip_prefix("conflicts in long (also changed by ");
        let names = names.and_then(|names| names.strip_suffix(")"));
        let mut names: Vec<&str> = names.expect(why).split(", ").collect();
        names.sort_unstable();
        assert_eq!(names.join(", "), named);
    }
}

#[test]
fn what_a_prerequisite_did_not_finish_or_commit_stays_out_and_is_named() {
    let hyper = Hyper::new();
    // It is cut short, with a commit and with edits that Talaria saves.
    hyper.works("a", |dir| {
        commit(dir, "a.txt", "from a");
        fs::write(dir.join("more.txt"), "more").unwrap();
    });
    // It ends well and forgets to commit.
    hyper.works("b", |dir| fs::write(dir.join("b.txt"), "from b").unwrap());
    hyper.works("d", |dir| {
        for file in ["a.txt", "more.txt", "b.txt", "mine.txt"] {
            assert!(!dir.join(file).exists(), "{file}");
        }
        commit(dir, "d.txt", "from d");
    });
    let start = git(&hyper.repo, &["rev-parse", "HEAD"]);
    let repo = hyper.repo.clone();
    // Nothing of the person's gets in while the run is on its way.
    hyper.works("c", move |_| commit(&repo, "mine.txt", "from the person"));
    let (_, folder, outcome) = hyper.run(None, &["a:capped", "b", "c", "d<a,b,c"]);
    let base = record(&folder, "Title d")["base_commit"].clone();
    assert_eq!(base, start, "{outcome}");
    let (a, b) = (record(&folder, "Title a"), record(&folder, "Title b"));
    let folder_of_b = format!("{}-{}", text(&b["call_digest"]), b["occurrence"]);
    let told = told(&hyper, "d").remove(0);
    let branch = text(&a["branch"]);
    let words = [
        format!(
            "The folder's history does not have commits of \"Title a\": cut short, on branch {branch}.\n"
        ),
        format!(
            "The folder's history does not have commits of \"Title a\": saved uncommitted work, on branch {branch}-saved.\n"
        ),
        "The folder's history does not have uncommitted files of \"Title b\": b.txt, in "
            .to_owned(),
        folder_of_b,
    ];
    for words in words {
        assert!(told.contains(&words), "{words}\n\n{told}");
    }
    // `c` has done nothing in its folder, so nothing of it is missing.
    assert!(!told.contains("\"Title c\""), "{told}");
    let notes = outcome["joined_work"]["notes"].to_string();
    assert!(
        notes.contains("The start of Title d does not have commits of Title a: cut short"),
        "{notes}"
    );
}

#[test]
fn uncommitted_work_that_was_saved_stays_out_and_its_branch_is_named() {
    let hyper = Hyper::new();
    hyper.works("a", |dir| {
        commit(dir, "a.txt", "from a");
        fs::write(dir.join("more.txt"), "more").unwrap();
    });
    let worker = hyper.start(None, &["a", "b:hold", "d:hold<a,b"]);
    let folder = run_folder(&worker);
    let done = |event: &Value| event["event"] == "agent_finished" && event["label"] == "Title a";
    wait_for(|| worker.events().iter().any(done) && !told(&hyper, "b").is_empty());
    worker.kill();
    // As a run that stops saves it.
    let a = record(&folder, "Title a");
    let name = format!("{}-{}", text(&a["call_digest"]), a["occurrence"]);
    let tree = folder.join("worktrees").join(name);
    git(&tree, &["add", "-A"]);
    let files = git(&tree, &["write-tree"]);
    let made = git(&tree, &["commit-tree", &files, "-p", "HEAD", "-m", "saved"]);
    git(&tree, &["reset", "-q"]);
    let saved = format!("{}-saved", text(&a["branch"]));
    git(&hyper.repo, &["branch", &saved, &made]);

    let target = folder.file_name().unwrap().to_str().unwrap();
    let resume = Start::Resume(hyper.h.resume(target));
    let worker = Worker::start(resume, services(&hyper.h.wire, true));
    hyper
        .h
        .wire
        .release("work on b\nhold\nExpected result: A commit");
    wait_for(|| !told(&hyper, "d").is_empty());
    let told = told(&hyper, "d").remove(0);
    let words = [
        "The folder starts from the committed work of \"Title a\".".to_owned(),
        format!(
            "The folder's history does not have commits of \"Title a\": saved uncommitted work, on branch {saved}."
        ),
    ];
    for words in words {
        assert!(told.contains(&words), "{words}\n\n{told}");
    }
    let d = record(&folder, "Title d");
    assert_eq!(d["base_commit"], commit_of(&hyper, "write a.txt"));
    worker.kill();
}

#[test]
fn work_that_two_prerequisites_lack_is_named_once() {
    let hyper = Hyper::new();
    hyper.writes("a", "tracked", "from a");
    hyper.writes("b", "tracked", "from b");
    hyper.writes("c", "c.txt", "from c");
    hyper.writes("d", "d.txt", "from d");
    let (code, _, outcome) = hyper.run(None, &["a", "b", "c<a,b", "d<a,b", "e<c,d"]);
    assert_eq!(code, 5, "{outcome}");
    let told = told(&hyper, "e").remove(0);
    let has = "work of \"Title a\", \"Title c\" and \"Title d\".";
    assert!(told.contains(has), "{told}");
    assert_eq!(told.matches("does not have").count(), 1, "{told}");
}

#[test]
fn an_assignment_without_a_folder_passes_on_what_it_depends_on() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.works("d", |dir| {
        let there = fs::read_to_string(dir.join("a.txt")).unwrap();
        commit(dir, "d.txt", &there);
    });
    let worker = hyper.start_with(None, &["a", "r<a", "d<r", "w"], |request| {
        let plan = request.approved_plan.as_mut().unwrap();
        for at in [1, 3] {
            plan.nodes[at].toolsets = vec!["web".into()];
        }
    });
    let (code, folder, outcome) = hyper.end(worker);
    assert_eq!(code, 0, "{outcome}");
    assert_eq!(
        hyper.file(&outcome["joined_work"]["branch"], "d.txt"),
        "from a"
    );
    // Nothing is said to agents without a folder of their own, and nothing of them.
    assert!(!told(&hyper, "r")[0].contains("starts from"));
    assert!(told(&hyper, "d")[0].contains("committed work of \"Title a\"."));
    assert_eq!(plan_of(&folder).commits.to_join, 2);
}

/// Take the run back to where a kill would have left it before the agent `title` got to work:
/// the journal ends before its call, and its folder, record and branch are gone.
pub(super) fn before_its_agent(hyper: &Hyper, folder: &Path, title: &str, record: &Value) {
    let journal = folder.join("journal.jsonl");
    let lines = fs::read_to_string(&journal).unwrap();
    let call = format!("\"{}\"", text(&record["call_digest"]));
    let started = |line: &&str| line.contains("\"call_intent\"") && line.contains(&call);
    let end = lines.lines().position(|line| started(&line)).unwrap();
    assert!(lines.contains(title));
    let kept: String = lines.split_inclusive('\n').take(end).collect();
    fs::write(&journal, kept).unwrap();
    let name = format!("{}-{}", text(&record["call_digest"]), record["occurrence"]);
    let tree = folder.join("worktrees").join(&name);
    git(
        &hyper.repo,
        &["worktree", "remove", "--force", tree.to_str().unwrap()],
    );
    fs::remove_file(folder.join("worktrees").join(format!("{name}.json"))).unwrap();
}

#[test]
fn a_run_killed_at_any_point_of_a_start_gives_the_agent_the_same_folder() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.writes("b", "b.txt", "from b");
    hyper.writes("c", "a.txt", "from c");
    let worker = hyper.start(None, &["a", "b", "c", "d:hold<a,b,c"]);
    let folder = run_folder(&worker);
    // A runner asks for it once its journal has the turn, and is done with the folder by then.
    let follows = |from: usize| {
        let frames = hyper.h.wire.frames();
        let mut asked = frames[from..]
            .iter()
            .filter(|f| f.method == "prompt.receipt");
        asked.any(|f| f.params["session_id"] == "session-4")
    };
    wait_for(|| follows(0));
    worker.kill();
    let unbroken = record(&folder, "Title d");
    let base = text(&unbroken["base_commit"]).to_owned();
    let branch = text(&unbroken["branch"]).to_owned();
    let words = told(&hyper, "d").remove(0);
    assert!(words.contains("\"Title a\" and \"Title b\"."), "{words}");
    assert!(words.contains("\"Title c\": conflicts in a.txt"), "{words}");
    let name = branch.rsplit('/').next().unwrap();
    let starts = folder.join("starts").join(name);
    let steps_file = starts.join("1/join.jsonl");
    let steps = fs::read_to_string(&steps_file).unwrap();
    let all = steps.lines().count();
    assert_eq!(all, 4, "{steps}");
    // It has no check, and never looks for work that fails one.
    let asked: Value = serde_json::from_str(steps.lines().next().unwrap()).unwrap();
    let asked = &asked["request"];
    assert_eq!(asked["check"], Value::Null, "{steps}");
    assert_eq!(asked["find_failing"], false, "{steps}");

    // At work: the same folder, as the agent left it, and no second join.
    let half = folder.join("worktrees").join(name).join("half.txt");
    fs::write(&half, "half done").unwrap();
    let resume = |hyper: &Hyper| {
        let sent = told(hyper, "d").len();
        let target = folder.file_name().unwrap().to_str().unwrap();
        let resume = Start::Resume(hyper.h.resume(target));
        let worker = Worker::start(resume, services(&hyper.h.wire, true));
        (worker, sent)
    };
    let before = hyper.h.wire.frames().len();
    let (worker, sent) = resume(&hyper);
    wait_for(|| follows(before));
    worker.kill();
    assert_eq!(told(&hyper, "d").len(), sent, "the turn goes on");
    assert_eq!(fs::read_to_string(&half).unwrap(), "half done");
    assert_eq!(fs::read_to_string(&steps_file).unwrap(), steps);

    for (kept, has_branch) in [
        (1, false),
        (2, false),
        (3, false),
        (4, false),
        (4, true),
        (0, false),
    ] {
        before_its_agent(&hyper, &folder, "Title d", &unbroken);
        if !has_branch {
            git(&hyper.repo, &["branch", "-q", "-D", &branch]);
        }
        let kept_steps: String = steps.split_inclusive('\n').take(kept).collect();
        fs::write(&steps_file, kept_steps).unwrap();
        let (worker, sent) = resume(&hyper);
        wait_for(|| told(&hyper, "d").len() > sent);
        worker.kill();
        let now = record(&folder, "Title d");
        let place = format!("{kept} steps, branch {has_branch}");
        assert_eq!(told(&hyper, "d").pop().unwrap(), words, "{place}");
        if kept > 0 {
            assert_eq!(now, unbroken, "{place}");
            assert!(!starts.join("2").exists(), "{place}");
        } else {
            let tree =
                |commit: &str| git(&hyper.repo, &["rev-parse", &format!("{commit}^{{tree}}")]);
            assert_eq!(tree(text(&now["base_commit"])), tree(&base));
        }
        assert_eq!(
            git(&hyper.repo, &["rev-parse", &branch]),
            text(&now["base_commit"])
        );
        let tree = folder.join("worktrees").join(name);
        assert_eq!(git(&tree, &["status", "--porcelain"]), "", "{place}");
        fs::write(&half, "half done").unwrap();
    }
    for id in ["a", "b", "c"] {
        assert_eq!(told(&hyper, id).len(), 1, "no finished agent runs again");
    }

    // Killed while Git made the folder: it is as new, and nothing is joined.
    before_its_agent(&hyper, &folder, "Title d", &unbroken);
    let mut making = unbroken.clone();
    making["making"] = json!(true);
    let file = folder.join("worktrees").join(format!("{name}.json"));
    fs::write(&file, making.to_string()).unwrap();
    fs::remove_dir_all(&starts).unwrap();
    hyper.h.wire.release("Expected result: A commit\nResults from prerequisite assignments (reference material):\n{\"a\":\"READY\",\"b\":\"READY\",\"c\":\"READY\"}");
    let (worker, sent) = resume(&hyper);
    let (code, _, outcome) = hyper.end(worker);
    assert_eq!(told(&hyper, "d").len(), sent + 1);
    assert_eq!(told(&hyper, "d").pop().unwrap(), words);
    assert_eq!(record(&folder, "Title d"), unbroken);
    assert!(!starts.exists());
    assert_eq!(code, 5, "{outcome}");
}

#[test]
fn a_run_stopped_while_a_start_is_put_together_makes_the_whole_start_when_it_goes_on() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.writes("b", "b.txt", "from b");
    let worker = hyper.start(None, &["a", "b", "d:hold<a,b"]);
    let folder = run_folder(&worker);
    wait_for(|| !told(&hyper, "d").is_empty());
    worker.kill();
    let whole = record(&folder, "Title d");
    before_its_agent(&hyper, &folder, "Title d", &whole);
    let branch = text(&whole["branch"]);
    git(&hyper.repo, &["branch", "-q", "-D", branch]);
    let name = branch.rsplit('/').next().unwrap();
    let starts = folder.join("starts").join(name);
    let steps = fs::read_to_string(starts.join("1/join.jsonl")).unwrap();
    let first = steps.split_inclusive('\n').next().unwrap();
    fs::write(starts.join("1/join.jsonl"), first).unwrap();

    // The Git of a killed runner is still at work there, so the join has to wait.
    let lock = fs::File::open(starts.join("1/join.lock")).unwrap();
    lock.lock().unwrap();
    let target = folder.file_name().unwrap().to_str().unwrap();
    let resume = || {
        let resume = Start::Resume(hyper.h.resume(target));
        Worker::start(resume, services(&hyper.h.wire, true))
    };
    let worker = resume();
    let journal = folder.join("journal.jsonl");
    wait_for(|| {
        let journal = fs::read_to_string(&journal).unwrap();
        journal.contains("run_resumed")
    });
    std::thread::sleep(Duration::from_millis(500));
    request_stop(&hyper.h.runs, target, budget(Duration::from_secs(10)));
    assert_eq!(worker.finish().0.code, 3);
    let tree = folder.join("worktrees").join(format!("{name}.json"));
    assert!(!tree.exists(), "{:?}", fs::read_to_string(&tree));

    drop(lock);
    let worker = resume();
    wait_for(|| told(&hyper, "d").len() == 2);
    worker.kill();
    let now = record(&folder, "Title d");
    assert_eq!(now["start"]["from"], whole["start"]["from"], "{now}");
}

#[test]
fn a_plan_says_of_each_assignment_whose_work_it_starts_from() {
    let mut plan = Hyper::plan(None, &["a", "b", "r<a", "c<a", "d<a,b", "e<r", "f<r,b"]);
    // It has no folder, and passes on the work of `a`.
    plan["nodes"][2]["toolsets"] = json!(["todo"]);
    let plan: talaria_workflow::hivecode_plan::HivecodePlan = serde_json::from_value(plan).unwrap();
    let said = plan.nodes.iter().map(|node| plan.dependencies(node));
    let said: Vec<String> = said.collect();
    let words = [
        "",
        "",
        "a",
        "a · starts from its work",
        "a, b · starts from their work",
        "r · starts from the work of a",
        "r, b · starts from the work of a, b",
    ];
    assert_eq!(said, words);
}

#[test]
fn a_run_of_an_older_version_goes_on_as_it_was_approved() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    let worker = hyper.start(None, &["a", "d:hold<a"]);
    let folder = run_folder(&worker);
    wait_for(|| !told(&hyper, "d").is_empty());
    worker.kill();
    // Older versions wrote the same script without the start.
    let new = record(&folder, "Title d");
    before_its_agent(&hyper, &folder, "Title d", &new);
    let scripts = fs::read_dir(folder.join("scripts")).unwrap();
    let script = scripts.map(|file| file.unwrap().path()).next().unwrap();
    let source = fs::read_to_string(&script).unwrap();
    let older = source.replace(",\"startFrom\":[\"Title a\"]", "");
    assert_ne!(older, source);
    let hash = |source: &str| hex::encode(Sha256::digest(source.as_bytes()));
    fs::remove_file(&script).unwrap();
    fs::write(
        script.with_file_name(format!("{}.js", hash(&older))),
        &older,
    )
    .unwrap();
    for file in ["manifest.json", "journal.jsonl"] {
        let file = folder.join(file);
        let text = fs::read_to_string(&file).unwrap();
        fs::write(&file, text.replace(&hash(&source), &hash(&older))).unwrap();
    }

    let sent = told(&hyper, "d").len();
    let target = folder.file_name().unwrap().to_str().unwrap();
    let resume = Start::Resume(hyper.h.resume(target));
    let worker = Worker::start(resume, services(&hyper.h.wire, true));
    wait_for(|| told(&hyper, "d").len() > sent);
    let last = told(&hyper, "d").pop().unwrap();
    assert!(!last.contains("starts from"), "{last}");
    let old = record(&folder, "Title d");
    assert_eq!(old["base_commit"], git(&hyper.repo, &["rev-parse", "HEAD"]));
    assert!(old.get("start").is_none(), "{old}");
    assert_eq!(told(&hyper, "a").len(), 1);
    // Another run can take its answers over, as of a run of this version.
    hyper.h.wire.release(&last);
    assert_eq!(hyper.end(worker).0, 0);
    let mut ends = records(&folder);
    ends.retain(|record| record["t"] == "call_finished");
    assert_eq!(ends.last().unwrap()["node_id"], "d");
}

/// A small generator, so that a failure can be repeated.
pub(super) struct Dice(pub(super) u64);
impl Dice {
    pub(super) fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % sides
    }
}

#[test]
fn every_commit_of_a_random_plan_is_in_exactly_one_place() {
    for seed in 1..=8 {
        let hyper = Hyper::new();
        let mut dice = Dice(seed);
        let ids = ["a", "b", "c", "d", "e", "f"];
        let mut nodes = Vec::new();
        let mut made = BTreeMap::new();
        for (at, id) in ids.iter().enumerate() {
            let after: BTreeSet<&str> = (0..dice.roll(3))
                .filter(|_| at > 0)
                .map(|_| ids[dice.roll(at.max(1))])
                .collect();
            nodes.push(format!("{id}<{}", Vec::from_iter(after).join(",")));
            // Few files, so that some clash, and some assignments that commit nothing.
            let file = format!("file-{}", dice.roll(4));
            if dice.roll(6) > 0 {
                let (name, subject) = (id.to_string(), format!("work of {id}"));
                made.insert(format!("Title {id}"), subject.clone());
                hyper.works(id, move |dir| {
                    fs::write(dir.join(&file), &name).unwrap();
                    git(dir, &["add", &file]);
                    git(dir, &["commit", "-q", "--allow-empty", "-m", &subject]);
                });
            }
        }
        // They finish in another order than they are written down in.
        nodes.rotate_left(dice.roll(ids.len()));
        let nodes: Vec<&str> = nodes.iter().map(String::as_str).collect();
        let (_, folder, outcome) = hyper.run(Some("true"), &nodes);
        let place = format!("seed {seed}: {nodes:?}: {outcome}");
        let work = &outcome["joined_work"];
        let joined: Vec<Value> = list(&work["assignments"]);
        let aside = list(&work["set_aside"]);
        for (title, subject) in &made {
            let commit = commit_of(&hyper, subject);
            let inside = holds(&hyper, text(&work["branch"]), &commit);
            assert_eq!(inside, joined.contains(&json!(title)), "{title}: {place}");
            let named = aside.iter().filter(|one| one["assignment"] == **title);
            assert_eq!(named.count(), usize::from(!inside), "{title}: {place}");
        }
        assert!(!work.to_string().contains("no assignment made"), "{place}");
        assert!(work.get("incomplete").is_none(), "{place}");
        let plan = plan_of(&folder);
        let commits = plan.agents.iter().flat_map(|agent| {
            let own = agent.sources.iter().flat_map(|source| &source.commits);
            own.map(|commit| (agent.agent.clone().unwrap(), commit.subject.clone()))
        });
        let commits: Vec<(String, String)> = commits.collect();
        assert_eq!(commits.len(), made.len(), "{place}: {commits:?}");
        assert_eq!(BTreeMap::from_iter(commits), made, "{place}");
        assert_eq!(plan.starting_commits.len(), 1, "{place}");
    }
}
