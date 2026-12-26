//! What an agent is told of its start is what Git says of the commit its folder starts with.
use super::hyper_joined_starts::{Dice, before_its_agent, holds, plan_of, record, text, told};
use super::hyper_joined_work::{Hyper, commit, git, list};
use super::*;
use talaria_workflow::worktree::GitWorktrees;

/// What the agent of assignment `id` was told of its start, a line each.
fn start_of(hyper: &Hyper, id: &str) -> Vec<String> {
    let last = told(hyper, id).pop().unwrap();
    let lines = last.lines().filter(|line| line.starts_with("The folder"));
    lines.map(str::to_owned).collect()
}
fn has(names: &str) -> String {
    format!("The folder starts from the committed work of {names}.")
}
fn lacks(id: &str, why: &str) -> String {
    format!("The folder's history does not have commits of \"Title {id}\": {why}.")
}
fn lacks_files(id: &str, why: &str) -> String {
    format!("The folder's history does not have uncommitted files of \"Title {id}\": {why}.")
}
fn branch(folder: &Path, id: &str) -> String {
    text(&record(folder, &format!("Title {id}"))["branch"]).to_owned()
}
fn name_of(record: &Value) -> String {
    format!("{}-{}", text(&record["call_digest"]), record["occurrence"])
}
/// The folder of an agent as Git names it: the one for temporary files can be a link.
fn tree_of(folder: &Path, label: &str) -> String {
    let tree = folder.join("worktrees");
    let tree = tree.join(name_of(&record(folder, label)));
    tree.canonicalize().unwrap().display().to_string()
}
fn notes(outcome: &Value) -> Vec<String> {
    let notes = list(&outcome["joined_work"]["notes"]);
    notes.iter().map(|note| text(note).to_owned()).collect()
}
/// Merge the branches of all agents there are, whatever they changed.
fn merge_all(dir: &Path) {
    let format = "--format=%(refname:short)";
    let all = git(dir, &["for-each-ref", format, "refs/heads/talaria/wf"]);
    for branch in all.lines() {
        git(dir, &["merge", "--no-edit", "-q", "-X", "theirs", branch]);
    }
}
fn resume(hyper: &Hyper, folder: &Path) -> Worker {
    let target = folder.file_name().unwrap().to_str().unwrap();
    let resume = Start::Resume(hyper.h.resume(target));
    Worker::start(resume, services(&hyper.h.wire, true))
}
/// Take the run back to where a kill leaves it before anything is known of the start of `d`.
fn before_the_start_of_d(hyper: &Hyper, folder: &Path) -> Value {
    let whole = record(folder, "Title d");
    before_its_agent(hyper, folder, "Title d", &whole);
    let branch = text(&whole["branch"]);
    git(&hyper.repo, &["branch", "-q", "-D", branch]);
    whole
}
/// The same with `steps` lines of the join for it.
fn in_the_start_of_d(hyper: &Hyper, folder: &Path, steps: usize) -> Value {
    let whole = before_the_start_of_d(hyper, folder);
    let join = folder.join("starts").join(name_of(&whole));
    let join = join.join("1/join.jsonl");
    let all = fs::read_to_string(&join).unwrap();
    let kept: String = all.split_inclusive('\n').take(steps).collect();
    fs::write(&join, kept).unwrap();
    whole
}

#[test]
fn work_that_an_agent_took_in_after_all_is_not_missing_further_on() {
    let hyper = Hyper::new();
    hyper.writes("a", "tracked", "from a");
    hyper.writes("b", "tracked", "from b");
    hyper.works("d", |dir| {
        merge_all(dir);
        commit(dir, "d.txt", "settled");
    });
    let (_, folder, outcome) = hyper.run(None, &["a", "b", "d<a,b", "e<d"]);
    let conflict = "conflicts in tracked (also changed by Title a), on branch ";
    let of_b = branch(&folder, "b");
    let missing = lacks("b", &format!("{conflict}{of_b}"));
    assert_eq!(start_of(&hyper, "d"), [has("\"Title a\""), missing]);
    let base = record(&folder, "Title e")["base_commit"].clone();
    assert!(holds(&hyper, text(&base), &of_b));
    let all = has("\"Title a\", \"Title b\" and \"Title d\"");
    assert_eq!(start_of(&hyper, "e"), [all]);
    let note = format!("The start of Title d does not have commits of Title b: {conflict}{of_b}");
    assert_eq!(notes(&outcome), [note]);
    let plan = plan_of(&folder).notes.join("\n");
    assert_eq!(plan.matches("does not have").count(), 1, "{plan}");
}

#[test]
fn work_of_a_cut_short_agent_that_another_one_took_in_is_told_as_there() {
    let hyper = Hyper::new();
    hyper.works("b", |dir| {
        commit(dir, "b.txt", "from b");
        fs::write(dir.join("more.txt"), "more").unwrap();
    });
    hyper.works("f", merge_all);
    let (_, folder, _) = hyper.run(None, &["b:capped", "f<b", "g<b,f"]);
    let of_b = branch(&folder, "b");
    let cut = lacks("b", &format!("cut short, on branch {of_b}"));
    let saved = lacks(
        "b",
        &format!("saved uncommitted work, on branch {of_b}-saved"),
    );
    assert_eq!(start_of(&hyper, "f"), [cut, saved]);
    let base = record(&folder, "Title g")["base_commit"].clone();
    assert!(holds(&hyper, text(&base), &format!("{of_b}-saved")));
    let [all] = &start_of(&hyper, "g")[..] else {
        panic!("{:?}", start_of(&hyper, "g"));
    };
    assert!(all.contains("\"Title b\""), "{all}");
}

#[test]
fn missing_work_is_named_after_who_made_it_and_not_after_who_stands_on_it() {
    for between in ["r<a", "r:capped<a"] {
        let hyper = Hyper::new();
        hyper.writes("a", "tracked", "from a");
        hyper.writes("b", "tracked", "from b");
        // `r` commits nothing.
        let (_, folder, outcome) = hyper.run(None, &["a", "b", between, "d<b,r"]);
        let why = "conflicts in tracked (also changed by Title b), on branch ";
        let why = format!("{why}{}", branch(&folder, "a"));
        let told = start_of(&hyper, "d");
        assert_eq!(told, [has("\"Title b\""), lacks("a", &why)], "{between}");
        let note = format!("The start of Title d does not have commits of Title a: {why}");
        assert_eq!(notes(&outcome), [note], "{between}");
    }
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.run(None, &["a", "r<a", "d<r"]);
    assert_eq!(start_of(&hyper, "d"), [has("\"Title a\"")]);
}

#[test]
fn what_an_agent_did_not_commit_stays_named_until_it_is_there() {
    let hyper = Hyper::new();
    hyper.works("a", |dir| {
        commit(dir, "a.txt", "from a");
        fs::write(dir.join("forgotten.txt"), "more").unwrap();
    });
    hyper.writes("d", "d.txt", "from d");
    let (_, folder, outcome) = hyper.run(None, &["a", "d<a", "e<d"]);
    let tree = tree_of(&folder, "Title a");
    let open = lacks_files("a", &format!("forgotten.txt, in {tree}"));
    assert_eq!(start_of(&hyper, "d"), [has("\"Title a\""), open.clone()]);
    let both = has("\"Title a\" and \"Title d\"");
    assert_eq!(start_of(&hyper, "e"), [both, open]);
    let notes = notes(&outcome).join("\n");
    for id in ["d", "e"] {
        let note = format!("The start of Title {id} does not have uncommitted files of Title a: ");
        assert!(notes.contains(&note), "{notes}");
    }
}

#[test]
fn commits_that_are_on_no_branch_are_named() {
    let hyper = Hyper::new();
    hyper.works("a", |dir| {
        git(dir, &["switch", "-q", "--detach"]);
        commit(dir, "a.txt", "from a");
        fs::write(dir.join("../../lost"), git(dir, &["rev-parse", "HEAD"])).unwrap();
        git(dir, &["switch", "-q", "-"]);
    });
    hyper.works("d", |dir| {
        let lost = fs::read_to_string(dir.join("../../lost")).unwrap();
        // Without `-x` it is the same commit when both are made in one second.
        git(dir, &["cherry-pick", "-x", &lost]);
    });
    let (_, folder, _) = hyper.run(None, &["a", "d<a", "e<d"]);
    let lost = fs::read_to_string(folder.join("lost")).unwrap();
    let why = "1 commit on no branch, as an amend or a reset leaves it: ";
    let why = format!("{why}{}", &lost[..12]);
    assert_eq!(start_of(&hyper, "d"), [lacks("a", &why)]);
    assert_eq!(start_of(&hyper, "e"), [has("\"Title d\"")]);
}

#[test]
fn a_lost_commit_is_named_when_its_agent_went_on_with_other_files() {
    fn lose(dir: &Path) {
        fs::write(dir.join("lost.txt"), "the fix").unwrap();
        git(dir, &["add", "--all"]);
        git(dir, &["commit", "-q", "-m", "the fix"]);
        fs::write(dir.join("../../lost"), git(dir, &["rev-parse", "HEAD"])).unwrap();
    }
    let ways: [fn(&Path); 4] = [
        |dir| {
            git(dir, &["switch", "-q", "--detach"]);
            lose(dir);
            git(dir, &["switch", "-q", "-"]);
            commit(dir, "a.txt", "from a");
        },
        |dir| {
            git(dir, &["switch", "-q", "-c", "side"]);
            lose(dir);
            git(dir, &["switch", "-q", "-"]);
            commit(dir, "a.txt", "from a");
            git(dir, &["branch", "-q", "-D", "side"]);
        },
        |dir| {
            lose(dir);
            git(dir, &["reset", "-q", "--hard", "HEAD~1"]);
            commit(dir, "a.txt", "from a");
        },
        |dir| {
            git(dir, &["switch", "-q", "-c", "up"]);
            commit(dir, "tracked", "up");
            git(dir, &["switch", "-q", "-"]);
            fs::write(dir.join("tracked"), "mine").unwrap();
            lose(dir);
            commit(dir, "a.txt", "from a");
            // It stops at a conflict.
            for step in ["up", "--skip"] {
                let mut rebase = std::process::Command::new("git");
                let rebase = rebase.arg("-C").arg(dir).args(["rebase", step]);
                rebase.output().unwrap();
            }
        },
    ];
    for (at, way) in ways.into_iter().enumerate() {
        let hyper = Hyper::new();
        // What others did with the same file is not the agent's work.
        hyper.writes("z", "lost.txt", "from z");
        hyper.works("a", way);
        let (_, folder, _) = hyper.run(None, &["z", "a<z", "d<a"]);
        let lost = fs::read_to_string(folder.join("lost")).unwrap();
        let why = "1 commit on no branch, as an amend or a reset leaves it: ";
        let lost = lacks("a", &format!("{why}{}", &lost[..12]));
        let there = has("\"Title z\" and \"Title a\"");
        assert_eq!(start_of(&hyper, "d"), [there, lost], "{at}");
    }
}

#[test]
fn an_uncommitted_change_of_what_a_file_is_stays_named() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    fn executable(file: &Path) {
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    }
    for (modes, changed) in [("true", "link, run.sh"), ("false", "link")] {
        let hyper = Hyper::new();
        git(&hyper.repo, &["config", "core.fileMode", modes]);
        hyper.works("a", |dir| {
            commit(dir, "link", "from a");
            commit(dir, "run.sh", "from a");
            executable(&dir.join("run.sh"));
            fs::remove_file(dir.join("link")).unwrap();
            symlink("from a", dir.join("link")).unwrap();
            fs::write(dir.join("new.sh"), "new").unwrap();
            executable(&dir.join("new.sh"));
        });
        hyper.works("d", |dir| {
            fs::write(dir.join("new.sh"), "").unwrap();
            executable(&dir.join("new.sh"));
            commit(dir, "new.sh", "new");
        });
        let (_, folder, _) = hyper.run(None, &["a", "d<a", "e<d"]);
        let tree = tree_of(&folder, "Title a");
        let open = lacks_files("a", &format!("{changed}, in {tree}"));
        let there = has("\"Title a\" and \"Title d\"");
        assert_eq!(start_of(&hyper, "e"), [there, open], "{modes}");
    }
}

#[test]
fn what_an_agent_left_behind_when_it_tidied_up_is_not_missing() {
    let ways: [fn(&Path); 3] = [
        |dir| {
            fs::write(dir.join("a.txt"), "better").unwrap();
            git(dir, &["commit", "-q", "-a", "--amend", "--no-edit"]);
        },
        |dir| {
            commit(dir, "more.txt", "more");
            git(dir, &["reset", "-q", "--soft", "HEAD~2"]);
            git(dir, &["commit", "-q", "-m", "all of it"]);
        },
        |dir| {
            fs::write(dir.join("a.txt"), "better").unwrap();
            git(dir, &["commit", "-q", "-a", "--fixup", "HEAD"]);
            let rebase = ["-c", "sequence.editor=:", "rebase", "-q", "-i"];
            git(dir, &[&rebase[..], &["--autosquash", "HEAD~2"]].concat());
        },
    ];
    for tidy_up in ways {
        let hyper = Hyper::new();
        hyper.works("a", move |dir| {
            commit(dir, "a.txt", "from a");
            tidy_up(dir);
        });
        let (_, folder, outcome) = hyper.run(None, &["a", "d<a", "e<d"]);
        for id in ["d", "e"] {
            assert_eq!(start_of(&hyper, id), [has("\"Title a\"")]);
        }
        // The plan of the join goes on naming it.
        assert!(plan_of(&folder).commits.on_no_branch > 0);
        let [note] = &notes(&outcome)[..] else {
            panic!("{outcome}");
        };
        assert!(note.starts_with("Not in it: "), "{note}");
    }
}

#[test]
fn work_that_an_agent_committed_as_its_own_is_not_missing_further_on() {
    for how in ["squash", "cherry-pick", "changed"] {
        let hyper = Hyper::new();
        hyper.works("a", |dir| {
            commit(dir, "a.txt", "from a");
            fs::remove_file(dir.join("tracked")).unwrap();
            fs::create_dir(dir.join("new")).unwrap();
            for file in ["copied", "left", "new/file"] {
                fs::write(dir.join(file), "not committed").unwrap();
            }
        });
        hyper.works("b", |dir| {
            commit(dir, "b.txt", "from b");
            fs::write(dir.join("saved"), "from b").unwrap();
        });
        hyper.works("d", move |dir| {
            let search = ["log", "--all", "--format=%H", "--grep", "^write b.txt$"];
            let of_b = git(dir, &search);
            match how {
                "cherry-pick" => git(dir, &["cherry-pick", "-n", &of_b]),
                _ => git(dir, &["merge", "-q", "--squash", &of_b]),
            };
            let search = [
                "for-each-ref",
                "--format=%(refname)",
                "refs/heads/talaria/wf",
            ];
            let all = git(dir, &search);
            let saved = all.lines().find(|name| name.ends_with("-saved")).unwrap();
            git(dir, &["checkout", "-q", saved, "--", "saved"]);
            let trees = fs::read_dir(dir.parent().unwrap()).unwrap();
            let mut trees = trees.map(|entry| entry.unwrap().path());
            let of_a = trees.find(|tree| tree.join("left").exists()).unwrap();
            fs::create_dir(dir.join("new")).unwrap();
            for file in ["copied", "new/file"] {
                fs::copy(of_a.join(file), dir.join(file)).unwrap();
            }
            fs::remove_file(dir.join("tracked")).unwrap();
            if how == "changed" {
                fs::write(dir.join("b.txt"), "changed").unwrap();
                fs::write(dir.join("new/file"), "changed").unwrap();
            }
            git(dir, &["add", "--all"]);
            git(dir, &["commit", "-q", "-m", "what was missing"]);
        });
        let (_, folder, _) = hyper.run(None, &["a", "b:capped", "d<a,b", "e<d"]);
        let tree = tree_of(&folder, "Title a");
        let open = |files| lacks_files("a", &format!("{files}, in {tree}"));
        let of_b = branch(&folder, "b");
        let cut = lacks("b", &format!("cut short, on branch {of_b}"));
        let saved = format!("saved uncommitted work, on branch {of_b}-saved");
        let all = open("tracked, copied, left, new/");
        assert_eq!(
            start_of(&hyper, "d"),
            [has("\"Title a\""), all, cut.clone(), lacks("b", &saved)],
            "{how}"
        );
        let mut told = vec![has("\"Title a\" and \"Title d\"")];
        if how == "changed" {
            told.extend([open("left, new/"), cut]);
        } else {
            told.push(open("left"));
        }
        assert_eq!(start_of(&hyper, "e"), told, "{how}");
    }
}

#[test]
fn a_prerequisite_without_a_record_is_told_as_it_is() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.writes("b", "b.txt", "from b");
    let worker = hyper.start(None, &["a", "b", "c", "d:hold<a,b,c"]);
    let folder = run_folder(&worker);
    wait_for(|| !told(&hyper, "d").is_empty());
    worker.kill();
    before_the_start_of_d(&hyper, &folder);
    let trees = folder.join("worktrees");
    let remove = |id: &str| {
        let gone = record(&folder, &format!("Title {id}"));
        fs::remove_file(trees.join(format!("{}.json", name_of(&gone)))).unwrap();
        text(&gone["branch"]).to_owned()
    };
    let (of_a, of_c) = (remove("a"), remove("c"));
    // Nothing of `c` can be missing: its branch has no commit.
    let worker = resume(&hyper, &folder);
    wait_for(|| told(&hyper, "d").len() == 2);
    worker.kill();
    let gone = format!("the record of its worktree is gone, on branch {of_a}");
    assert_eq!(
        start_of(&hyper, "d"),
        [has("\"Title b\""), lacks("a", &gone)]
    );

    before_the_start_of_d(&hyper, &folder);
    for branch in [of_a, of_c] {
        let tree = trees.join(branch.rsplit('/').next().unwrap());
        let tree = tree.to_str().unwrap();
        git(&hyper.repo, &["worktree", "remove", "--force", tree]);
        git(&hyper.repo, &["branch", "-q", "-D", &branch]);
    }
    let worker = resume(&hyper, &folder);
    wait_for(|| told(&hyper, "d").len() == 3);
    worker.kill();
    let gone = ["a", "c"].map(|id| {
        format!(
            "The folder's history may lack work of \"Title {id}\": its worktree and its branch are gone."
        )
    });
    let there = [has("\"Title b\"")];
    assert_eq!(start_of(&hyper, "d"), [&there[..], &gone[..]].concat());
}

/// Run a script whose agents work in worktrees, with the options `o` of each.
fn run_script(
    script: &str,
    works: impl FnOnce(&CountingWireFactory),
) -> (Harness, Worker, PathBuf) {
    let options = "const o = {provider:'scripted',model:'scripted-model',toolsets:['terminal'],isolation:'worktree'};";
    let h = Harness::new(&format!("{options}\n{script}"));
    works(&h.wire);
    let repo = h.root.join("source-repo");
    init_repository(&repo);
    let mut request = h.request();
    request.cwd = repo.canonicalize().unwrap();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    (h, worker, folder)
}

#[test]
fn an_agent_that_failed_before_it_had_a_folder_is_told_so() {
    let (h, worker, _) = run_script(
        "const {model, ...no_model} = o;
        await agent('work on b', {...no_model, label:'b'});
        return await agent('work on d', {...o, label:'d', startFrom:['b']});",
        |_| {},
    );
    assert_eq!(worker.finish().0.code, 5);
    let frames = h.wire.frames();
    let sent = frames.iter().find(|frame| frame.method == "prompt.submit");
    let told = sent.unwrap().params["text"].as_str().unwrap();
    let words = "The folder's history has nothing of \"b\": failed before it had a folder.\n";
    assert!(told.contains(words), "{told}");
}

#[test]
fn an_agent_starts_again_when_one_before_it_failed_and_then_completed() {
    // The gateway takes no agent after the first one.
    let gateway = Arc::new(Mutex::new(None::<CountingWireFactory>));
    let (h, worker, folder) = run_script(
        "const a = await agent('work on a', {...o, label:'a'});
        const b = await agent('work on b', {...o, label:'b'});
        const d = await agent('work on d', {...o, label:'d', startFrom:['a', 'b']});
        if (!b || !d) throw new Error('not done');",
        |wire| {
            *gateway.lock().unwrap() = Some(wire.clone());
            let gateway = gateway.clone();
            wire.work("work on a", move |dir| {
                commit(dir, "a.txt", "from a");
                let gateway = gateway.lock().unwrap().take().unwrap();
                thread::spawn(move || gateway.refuse_creates(true));
            });
            wire.work("work on b", |dir| commit(dir, "b.txt", "from b"));
        },
    );
    assert_eq!(worker.finish().0.code, 1);
    let start = |folder: &Path| record(folder, "d")["start"]["from"].clone();
    assert_eq!(start(&folder), json!(["a"]));
    h.wire.refuse_creates(false);
    let target = folder.file_name().unwrap().to_str().unwrap();
    let resume = Start::Resume(h.resume(target));
    let worker = Worker::start(resume, services(&h.wire, true));
    assert_eq!(worker.finish().0.code, 0);
    assert_eq!(start(&folder), json!(["a", "b"]));
}

#[test]
fn a_join_that_is_refused_leaves_the_first_work_that_is_one_commit() {
    let hyper = Hyper::new();
    // A join does not run the programs that a repository names for its merges.
    commit(&hyper.repo, ".gitattributes", "*.lock merge=mine\n");
    git(&hyper.repo, &["config", "merge.mine.driver", "true"]);
    for id in ["a", "b", "n"] {
        hyper.writes(id, &format!("{id}.txt"), id);
    }
    let (_, folder, _) = hyper.run(None, &["a", "b", "n<a", "d<n,a,b"]);
    let base = record(&folder, "Title d")["base_commit"].clone();
    let of_n = git(&hyper.repo, &["rev-parse", &branch(&folder, "n")]);
    assert_eq!(base, of_n);
    let told = start_of(&hyper, "d");
    assert_eq!(told[0], has("\"Title a\" and \"Title n\""));
    let why = lacks("b", "it could not be joined: ");
    assert!(told[1].starts_with(why.trim_end_matches('.')), "{told:?}");
    let on = format!(", on branch {}.", branch(&folder, "b"));
    assert!(told[1].ends_with(&on), "{told:?}");
    assert_eq!(told.len(), 2, "{told:?}");
}

#[test]
fn a_run_killed_in_a_start_does_not_go_on_with_an_outdated_join() {
    let steps = [(1, false), (2, false), (3, true), (4, true), (5, true)];
    for (steps, forgotten) in steps {
        let hyper = Hyper::new();
        hyper.writes("a", "a.txt", "from a");
        hyper.writes("b", "b.txt", "from b");
        let worker = hyper.start(None, &["a", "b", "d:hold<a,b"]);
        let folder = run_folder(&worker);
        wait_for(|| !told(&hyper, "d").is_empty());
        worker.kill();
        let mut whole = in_the_start_of_d(&hyper, &folder, steps);
        if steps > 3 {
            // The start is recorded, but Git has not made the folder.
            whole["making"] = json!(true);
            let file = format!("{}.json", name_of(&whole));
            fs::write(folder.join("worktrees").join(file), whole.to_string()).unwrap();
        }
        let of_b = name_of(&record(&folder, "Title b"));
        if forgotten {
            // After some weeks Git removes the merges, which nothing holds.
            git(&hyper.repo, &["prune", "--expire=now"]);
            if steps > 4 {
                // It looked for what is held before Git made the branch.
                let branches = hyper
                    .repo
                    .join(".git/refs/heads")
                    .join(text(&whole["branch"]));
                fs::write(branches, format!("{}\n", text(&whole["base_commit"]))).unwrap();
            }
        } else {
            commit(
                &folder.join("worktrees").join(of_b),
                "more.txt",
                "from the person",
            );
        }
        let worker = resume(&hyper, &folder);
        wait_for(|| told(&hyper, "d").len() == 2);
        worker.kill();
        assert_eq!(
            start_of(&hyper, "d"),
            [has("\"Title a\" and \"Title b\"")],
            "{steps}"
        );
        let base = record(&folder, "Title d")["base_commit"].clone();
        let files = git(&hyper.repo, &["ls-tree", "--name-only", text(&base)]);
        let all = if forgotten { "" } else { "\nmore.txt" };
        assert!(files.contains(&format!("a.txt\nb.txt{all}")), "{files}");
    }
}

#[test]
fn a_branch_with_the_name_of_a_start_is_never_moved() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.writes("b", "b.txt", "from b");
    let worker = hyper.start(None, &["a", "b", "d:hold<a,b"]);
    let folder = run_folder(&worker);
    wait_for(|| !told(&hyper, "d").is_empty());
    worker.kill();
    let whole = in_the_start_of_d(&hyper, &folder, 1);
    let name = text(&whole["branch"]);
    git(&hyper.repo, &["branch", name]);
    let of_the_person = git(&hyper.repo, &["rev-parse", name]);
    let (code, _, outcome) = hyper.end(resume(&hyper, &folder));
    assert_eq!(code, 1, "{outcome}");
    let why = outcome["failed_agents"].to_string();
    let words = format!("branch {name} exists already, and not at ");
    assert!(why.contains(&words), "{why}");
    assert_eq!(git(&hyper.repo, &["rev-parse", name]), of_the_person);
    assert_eq!(told(&hyper, "d").len(), 1);
}

#[test]
fn a_start_begins_at_the_newest_commit_that_those_before_it_began_at() {
    for merged in [false, true] {
        let hyper = Hyper::new();
        hyper.writes("a", "a.txt", "from a");
        let repo = hyper.repo.clone();
        // The person commits, or takes in what is there, while the run goes on.
        hyper.works("w", move |_| {
            commit(&repo, "newer.txt", "from the person");
            if merged {
                merge_all(&repo);
            }
        });
        // `r` begins after that and commits nothing.
        let worker = hyper.start_with(None, &["a", "w", "r<w", "d<a,r"], |request| {
            request.approved_plan.as_mut().unwrap().nodes[1].toolsets = vec!["web".into()];
        });
        let (_, folder, outcome) = hyper.end(worker);
        let start = record(&folder, "Title d");
        let head = git(&hyper.repo, &["rev-parse", "HEAD"]);
        assert_eq!(start["start"]["original"], head, "{outcome}");
        assert_eq!(start["base_commit"] == head, merged, "{start}");
        assert!(holds(&hyper, text(&start["base_commit"]), &head));
        assert_eq!(start_of(&hyper, "d"), [has("\"Title a\"")], "{merged}");
    }
}

#[test]
fn an_agent_is_told_the_first_ten_of_many_files() {
    let hyper = Hyper::new();
    for id in ["a", "b"] {
        hyper.works(id, move |dir| {
            for number in 10..22 {
                fs::write(dir.join(format!("both-{number}")), id).unwrap();
            }
            git(dir, &["add", "."]);
            commit(dir, &format!("{id}.txt"), id);
            for number in 10..22 {
                fs::write(dir.join(format!("open-{number}")), id).unwrap();
            }
        });
    }
    hyper.run(None, &["a", "b", "d<a,b"]);
    let told = start_of(&hyper, "d");
    let [_, open_of_a, clash, open_of_b] = &told[..] else {
        panic!("{told:?}");
    };
    for line in [open_of_a, clash, open_of_b] {
        assert!(line.contains("-19") && !line.contains("-20"), "{line}");
        assert!(line.contains(" and 2 more, "), "{line}");
    }
}

#[test]
fn work_that_others_stand_on_goes_into_a_start_first() {
    let hyper = Hyper::new();
    hyper.writes("a", "tracked", "from a");
    hyper.writes("b", "tracked", "from b");
    hyper.writes("c", "c.txt", "from c");
    let (_, folder, _) = hyper.run(None, &["b", "a", "c<a", "d<b,a,c"]);
    let why = "conflicts in tracked (also changed by Title a), on branch ";
    let missing = lacks("b", &format!("{why}{}", branch(&folder, "b")));
    let both = has("\"Title a\" and \"Title c\"");
    assert_eq!(start_of(&hyper, "d"), [both, missing]);
}

#[test]
fn a_merge_made_for_an_earlier_start_counts_as_nobodys_work() {
    let hyper = Hyper::new();
    for id in ["a", "b", "d", "e"] {
        hyper.writes(id, &format!("{id}.txt"), id);
    }
    let (_, folder, _) = hyper.run(None, &["a", "b", "d<a,b", "e<d"]);
    let name = name_of(&record(&folder, "Title e"));
    let all = GitWorktrees::of_run(&folder).unwrap().inspect().unwrap();
    let e = all.iter().find(|one| one.call == name).unwrap();
    assert_eq!(e.unmerged_commits, 4);
}

#[test]
fn another_agent_works_while_a_start_is_put_together() {
    let hyper = Hyper::new();
    hyper.writes("a", "a.txt", "from a");
    hyper.writes("b", "b.txt", "from b");
    let places = |count: u32| {
        let table = format!("version = 1\n[limits]\nmax_in_flight = {count}\n");
        fs::write(&hyper.h.staffing, table).unwrap();
    };
    places(2);
    let worker = hyper.start_with(None, &["a", "b", "d:hold<a,b", "w:hold<a,b"], |request| {
        request.approved_plan.as_mut().unwrap().nodes[3].toolsets = vec!["web".into()];
    });
    let folder = run_folder(&worker);
    wait_for(|| ["d", "w"].iter().all(|id| !told(&hyper, id).is_empty()));
    worker.kill();
    let whole = in_the_start_of_d(&hyper, &folder, 1);
    // The Git of the killed runner is still at work, so the join has to wait.
    let lock = folder.join("starts").join(name_of(&whole));
    let lock = fs::File::open(lock.join("1/join.lock")).unwrap();
    lock.lock().unwrap();
    places(1);
    hyper.h.wire.release(&told(&hyper, "w")[0]);
    let worker = resume(&hyper, &folder);
    let done = |event: &Value| event["event"] == "agent_finished" && event["label"] == "Title w";
    wait_for(|| worker.events().iter().any(done));
    assert_eq!(told(&hyper, "d").len(), 1);
    drop(lock);
    wait_for(|| told(&hyper, "d").len() == 2);
    worker.kill();
}

/// Random plans, with agents that are cut short, that commit nothing, and that merge what others
/// left. Everybody an assignment stands on is told as there or as missing, as Git has it.
#[test]
fn what_agents_are_told_of_a_random_plan_is_what_git_says() {
    for seed in [2, 7, 14] {
        let hyper = Hyper::new();
        let mut dice = Dice(seed * 7919);
        let ids = ["a", "b", "c", "d", "e", "f", "g"];
        let (mut nodes, mut before) = (Vec::new(), BTreeMap::new());
        let (mut commits, mut only_merged) = (BTreeSet::new(), BTreeSet::new());
        for (at, id) in ids.iter().enumerate() {
            let after = (0..dice.roll(4)).filter(|_| at > 0);
            let after: BTreeSet<&str> = after.map(|_| ids[dice.roll(at.max(1))]).collect();
            let capped = if dice.roll(4) == 0 { ":capped" } else { "" };
            let named = Vec::from_iter(after.iter().copied()).join(",");
            nodes.push(format!("{id}{capped}<{named}"));
            let mut all = after.clone();
            for one in &after {
                all.extend(before.get(one).into_iter().flatten());
            }
            before.insert(*id, all);
            let file = format!("file-{}", dice.roll(4));
            let (merges, works) = (dice.roll(3) == 0, dice.roll(5) > 0);
            if works {
                commits.insert(*id);
            } else if merges {
                only_merged.insert(*id);
            }
            let subject = format!("work of {id}");
            hyper.works(id, move |dir| {
                if merges {
                    merge_all(dir);
                }
                if works {
                    fs::write(dir.join(&file), &subject).unwrap();
                    git(dir, &["add", &file]);
                    git(dir, &["commit", "-q", "--allow-empty", "-m", &subject]);
                }
            });
        }
        let nodes: Vec<&str> = nodes.iter().map(String::as_str).collect();
        let (_, folder, _) = hyper.run(None, &nodes);
        for (id, before) in before {
            let base = record(&folder, &format!("Title {id}"))["base_commit"].clone();
            let told = start_of(&hyper, id);
            let place = format!("seed {seed} {nodes:?}: {id} is told {told:#?}");
            for other in ids.iter().filter(|id| !only_merged.contains(*id)) {
                let there = commits.contains(other) && before.contains(other) && {
                    let subject = format!("^work of {other}$");
                    let made = ["log", "--all", "--format=%H", "--grep", &subject];
                    holds(&hyper, text(&base), &git(&hyper.repo, &made))
                };
                let missing = commits.contains(other) && before.contains(other) && !there;
                let name = format!("\"Title {other}\"");
                let named = |words: &str| {
                    let mut lines = told.iter().filter(|line| line.starts_with(words));
                    lines.any(|line| line.contains(&name))
                };
                assert_eq!(named("The folder starts"), there, "{other}: {place}");
                assert_eq!(named("The folder's history"), missing, "{other}: {place}");
            }
        }
    }
}
