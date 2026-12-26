//! Probes of the review of the checks of a swarm. Not to be merged.
use super::*;

/// More options for the swarm in the script.
fn add(h: &Harness, more: &str) {
    let script = h.root.join("root.js");
    let text = fs::read_to_string(&script).unwrap();
    let at = text.rfind("})").unwrap();
    let text = format!("{}, {more}{}", &text[..at], &text[at..]);
    fs::write(&script, text).unwrap();
}
/// What `runs` gives, whatever the exit is.
fn ends((h, request): (Harness, RunRequest)) -> (i32, PathBuf, Value, Harness, PathBuf) {
    let repo = request.cwd.clone();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    let result = outcome_file(&folder);
    (exit.code, folder, result, h, repo)
}
fn is_alive(ids: &str) -> bool {
    let is_there = |id: &str| Path::new(&format!("/proc/{id}")).exists();
    ids.split_whitespace().any(is_there)
}
fn end_all(ids: &str) {
    for id in ids.split_whitespace() {
        let _ = std::process::Command::new("kill").args(["-9", id]).status();
    }
}
fn held(id: &str, file: &str) -> Value {
    writes(swarm_piece(id, &format!("@{id}"), "hold on"), &[file])
}
fn release(h: &Harness, who: &str) {
    wait_for(|| !prompts(h, who).is_empty());
    for prompt in prompts(h, who) {
        h.wire.release(&prompt);
    }
}
fn at(folder: &Path) -> String {
    talaria_workflow::runner::runs::summarize_run(folder).at()
}
fn waits(seconds: u64, mut is: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < until {
        if is() {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    is()
}

/// A test that starts its server with `start_new_session=True`, `detached: true` or
/// `process_group(0)` and fails before it ends it is ordinary. `setsid -f` does the same here.
#[test]
fn r9_a_process_that_a_check_left_behind_does_not_hold_up_the_swarm() {
    let mark = tempfile::tempdir().unwrap();
    let place = mark.path().display().to_string();
    let quick =
        format!("setsid -f sh -c 'echo $$ >> {place}/ids; exec sleep 300' >/dev/null 2>&1; true");
    let (h, request) = checked(
        json!({"quick": quick}),
        &[json!([one("p", "src/p")])],
        vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
    );
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let is_over = waits(25, || folder.join("outcome.json").exists());
    let (shown, landed) = (at(&folder), landings(&folder).len());
    let summary = talaria_workflow::runner::runs::summarize_run(&folder);
    let parked = summary.parked;
    // The person finds the server and ends it.
    let mut code = None;
    for _ in 0..20 {
        end_all(&fs::read_to_string(mark.path().join("ids")).unwrap_or_default());
        if waits(1, || folder.join("outcome.json").exists()) {
            code = Some(worker.finish().0.code);
            break;
        }
    }
    end_all(&fs::read_to_string(mark.path().join("ids")).unwrap_or_default());
    assert!(
        is_over,
        "after 25 seconds with {landed} landings the run is shown as {shown:?}, needs you: {parked}. When the processes were killed it ended with {code:?}"
    );
}

/// `timeout` makes a process group of its own.
#[test]
fn r9_a_check_with_a_time_limit_of_its_own_ends_with_the_run() {
    let mark = tempfile::tempdir().unwrap();
    let place = mark.path().display().to_string();
    let quick = format!(
        "timeout 120 sh -c 'test -e src/p || exit 0; echo $$ >> {place}/ids; exec sleep 100'"
    );
    let (h, request) = checked(
        json!({"quick": quick}),
        &[json!([one("p", "src/p")])],
        vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
    );
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let ids = || fs::read_to_string(mark.path().join("ids")).unwrap_or_default();
    wait_for(|| ids().ends_with('\n'));
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let stop = request_stop(&h.runs, &id, budget(Duration::from_secs(20)));
    let (exit, _) = worker.finish();
    let outlives = is_alive(&ids());
    // And what does the resume do meanwhile?
    let resumed = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
    let begins = waits(6, || ids().lines().count() > 1);
    let shown = at(&folder);
    end_all(&ids());
    let _ = resumed.kill();
    end_all(&ids());
    assert!(
        !outlives,
        "the run was stopped ({stop:?}, exit {}), and its check is still at work; the check of the resume began within 6 seconds: {begins}, shown: {shown:?}",
        exit.code
    );
}

/// The runner alone was killed, and its check is still at work. The resume waits for it.
#[test]
fn r9_whoever_waits_for_the_check_of_a_killed_runner_is_told() {
    let mark = tempfile::tempdir().unwrap();
    let place = mark.path().display().to_string();
    let quick =
        format!("test -e src/p || exit 0; echo x >> {place}/runs; test -e {place}/go || sleep 100");
    let (h, request) = checked(
        json!({"quick": quick}),
        &[json!([one("p", "src/p")])],
        vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
    );
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| mark.path().join("runs").exists());
    worker.kill();
    // As the check that outlives its runner has it.
    let lock = fs::File::open(folder.join("checks/lock")).unwrap();
    lock.try_lock().unwrap();
    fs::write(mark.path().join("go"), "").unwrap();
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let worker = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
    let is_over = waits(8, || folder.join("outcome.json").exists());
    let shown = at(&folder);
    lock.unlock().unwrap();
    let (exit, _) = worker.finish();
    assert!(!is_over && exit.code == 0, "{:?}", exit.problems);
    assert!(
        shown.contains("check"),
        "it waits for a check of the killed runner, and the list of runs says only {shown:?}"
    );
}

/// `checks` in the result is about the commit in the result.
#[test]
fn r9_the_result_says_nothing_of_a_commit_that_was_never_checked() {
    let (h, request) = swarm_harness(&format!("return await {};", writing_swarm()));
    add_checks(&h, &json!({"all": "test -e src/q"}));
    add(&h, "budget: {turns: 6}");
    h.wire.work("You are @p,", |f| put(f, "src/p"));
    h.wire.work("You are @q,", |f| put(f, "src/q"));
    h.wire
        .answer("You are @", r#"{"summary":"Changed.","not_done":[]}"#);
    for (turn, says) in [
        (1, swarm_plan(json!([one("p", "src/p")]), false, "")),
        (2, swarm_plan(json!([]), true, "Changed.")),
        (3, swarm_plan(json!([one("q", "src/q")]), false, "")),
        (4, swarm_plan(json!([]), false, "So far.")),
    ] {
        h.wire.answer(&format!("Coordinator turn {turn}."), &says);
    }
    let (code, folder, outcome, _h, _) = ends((h, request));
    let result = &outcome["result"];
    let landings = landings(&folder);
    let last = landings.last().unwrap();
    assert_eq!(last["tip"], result["commit"]);
    assert_eq!(last.get("check"), None, "{last}");
    assert_eq!(
        result["checks"], "not checked",
        "exit {code}: no check ever ran on {}, and on it the command passes",
        result["commit"]
    );
}

/// As with `npm test`: the command of the project is in a file that a piece may change, and the piece
/// names a program that is not installed.
#[test]
fn r9_work_with_which_the_check_finds_no_program_goes_back() {
    let quick = "sh -c \"$(cat src/test-command 2>/dev/null || echo true)\"";
    let (h, request) = checked(
        json!({"quick": quick}),
        &[
            json!([one("p", "src/test-command")]),
            json!([one("q", "src/q")]),
        ],
        vec![
            (
                "You are @p,",
                Box::new(|f| {
                    fs::create_dir_all(f.join("src")).unwrap();
                    fs::write(f.join("src/test-command"), "no-such-runner run\n").unwrap();
                }),
            ),
            ("You are @q,", Box::new(|f| put(f, "src/q"))),
        ],
    );
    let (code, folder, outcome, h, _) = ends((h, request));
    let turns = prompts(&h, "You are @p,").len();
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let (again, _) = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true)).finish();
    assert_eq!(
        turns,
        2,
        "exit {code}, {} because {}; the piece landed: {}; a resume: exit {} {:?}",
        outcome["result"]["status"],
        outcome["result"]["reason"],
        outcome["result"]["pieces"][0]["landed"].is_string(),
        again.code,
        again.problems
    );
}

/// The last check is ended once from outside, by a computer that is short of memory for example.
#[test]
fn r9_one_kill_from_outside_does_not_end_the_swarm_for_good() {
    let mark = tempfile::tempdir().unwrap();
    let place = mark.path().display().to_string();
    let all = format!("test -e {place}/once || {{ touch {place}/once; kill -9 $$; }}");
    let (h, request) = checked(
        json!({"all": all}),
        &[json!([one("p", "src/p")])],
        vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
    );
    let (code, folder, outcome, h, _) = ends((h, request));
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let (again, _) = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true)).finish();
    assert!(
        code == 0 || again.code == 0,
        "exit {code}, {} because {}; a resume: exit {} {:?}",
        outcome["result"]["status"],
        outcome["result"]["reason"],
        again.code,
        again.problems
    );
}

/// The approval says "once at the start, after every join, and up to 8 more times".
#[test]
fn r9_a_landing_runs_the_check_as_often_as_was_approved() {
    let mark = tempfile::tempdir().unwrap();
    let place = mark.path().display().to_string();
    // The first piece is checked until all the others have ended.
    let quick = format!(
        "test -e src/z && {{ touch {place}/began; while ! test -e {place}/go; do sleep 0.1; done; }}; ! ls src 2>/dev/null | grep -q bad"
    );
    let bad = ["bad1", "bad2", "bad3", "bad4", "bad5"];
    let mut pieces = vec![one("z", "src/z")];
    pieces.extend(bad.map(|id| held(id, &format!("src/{id}"))));
    let mut works: Vec<(String, InFolder)> =
        vec![("You are @z,".into(), Box::new(|f: &Path| put(f, "src/z")))];
    for id in bad {
        works.push((
            format!("You are @{id},"),
            Box::new(move |f| put(f, &format!("src/{id}"))),
        ));
    }
    let works = works.iter_mut().map(|(who, work)| {
        let work = std::mem::replace(work, Box::new(|_| {}));
        (who.as_str(), work)
    });
    let (h, request) = checked(json!({"quick": quick}), &[json!(pieces)], works.collect());
    add(&h, "budget: {at_once: 8}");
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| mark.path().join("began").exists());
    for id in bad {
        release(&h, &format!("You are @{id},"));
    }
    thread::sleep(Duration::from_secs(2));
    fs::write(mark.path().join("go"), "").unwrap();
    waits(50, || landings(&folder).iter().any(|one| one["nth"] == 3));
    let landing = landings(&folder)
        .into_iter()
        .find(|one| one["nth"] == 3)
        .unwrap();
    drop(worker);
    let runs = landing["check"]["runs"].as_u64().unwrap();
    assert!(
        runs <= 9,
        "the check ran {runs} times after one join of {} pieces: {landing}",
        landing["pieces"].as_array().unwrap().len()
    );
}

/// Python goes by the second and the size of a file, not by what is in it.
#[test]
fn r9_a_piece_is_judged_by_its_own_files() {
    let mut told = Vec::new();
    for _ in 0..8 {
        let quick = "python3 -c \"import sys; sys.path.insert(0, 'src'); import mod; sys.exit(mod.f() != 1)\"";
        let (h, request) = checked(
            json!({"quick": quick}),
            &[json!([writes(
                swarm_piece("p", "@p", "x"),
                &["src/mod.py"]
            )])],
            vec![(
                "You are @p,",
                Box::new(|f| {
                    // An agent works longer than a second.
                    thread::sleep(Duration::from_millis(1500));
                    commit_file(f, "src/mod.py", "def f(): return 2\n");
                }),
            )],
        );
        commit_file(&request.cwd, ".gitignore", "__pycache__/\n");
        commit_file(&request.cwd, "src/mod.py", "def f(): return 1\n");
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        waits(30, || landings(&folder).iter().any(|one| one["nth"] == 2));
        drop(worker);
        let landing = landings(&folder)
            .into_iter()
            .find(|one| one["nth"] == 2)
            .unwrap();
        told.push(format!(
            "{} ({}, {} runs)",
            landing["pieces"][0]["end"], landing["check"]["says"], landing["check"]["runs"]
        ));
    }
    assert!(
        told.iter().all(|one| one.starts_with("\"broke\"")),
        "a piece with which the check fails each time and without which it passes each time: {told:#?}"
    );
}

/// What a check puts there cannot always be removed: a container leaves files of root, Go a cache
/// that nobody may write to. Here it is a mount, because root may remove all the rest.
#[test]
fn r9_a_folder_that_cannot_be_removed_does_not_end_the_swarm() {
    let (h, request) = swarm_harness(&format!("return await {};", writing_swarm()));
    add_checks(
        &h,
        &json!({"all": "mkdir -p out && mount -t tmpfs none out && test -e src/q"}),
    );
    h.wire.work("You are @p,", |f| put(f, "src/p"));
    h.wire.work("You are @q,", |f| put(f, "src/q"));
    h.wire
        .answer("You are @", r#"{"summary":"Changed.","not_done":[]}"#);
    let done = swarm_plan(json!([]), true, "Changed.");
    for (turn, says) in [
        (1, swarm_plan(json!([one("p", "src/p")]), false, "")),
        (2, done.clone()),
        (3, swarm_plan(json!([one("q", "src/q")]), false, "")),
        (4, done),
    ] {
        h.wire.answer(&format!("Coordinator turn {turn}."), &says);
    }
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    let outcome = outcome_file(&folder);
    assert_eq!(
        exit.code, 0,
        "{} {:?} {}",
        outcome["reason"], exit.problems, outcome["error"]
    );
}

/// The turns are used up before its worker gets the piece back.
#[test]
fn r9_the_result_names_the_work_of_a_piece_that_never_went_back() {
    let (h, request) = checked(
        json!({"quick": "! test -e src/bad"}),
        &[json!([one("p", "src/bad")])],
        vec![("You are @p,", Box::new(|f| put(f, "src/bad")))],
    );
    add(&h, "budget: {turns: 3}");
    let (code, folder, outcome, h, _) = ends((h, request));
    let piece = &outcome["result"]["pieces"][0];
    let landing = landings(&folder).pop().unwrap();
    let last = prompts(&h, "Coordinator turn").pop().unwrap();
    let at = last.find("### p by").unwrap_or(0);
    assert!(
        piece["work"].is_string(),
        "exit {code}, {}, checks {}, landing {landing}; the result says {piece}; the coordinator was told {:?}",
        outcome["result"]["status"],
        outcome["result"]["checks"],
        last[at..].chars().take(300).collect::<String>()
    );
}

/// Its worker looks for what is missing, and takes the joined work of the others in.
#[test]
fn r9_a_piece_that_came_back_lands_when_its_worker_merges_the_joined_branch() {
    let mark = tempfile::tempdir().unwrap();
    let place = mark.path().display().to_string();
    let quick = format!(
        "test -e src/z && {{ touch {place}/began; while ! test -e {place}/go; do sleep 0.1; done; }}; ! test -e src/bad"
    );
    let (h, request) = checked(
        json!({"quick": quick}),
        &[json!([
            one("z", "src/z"),
            writes(swarm_piece("p", "@p", "hold on"), &["src/p", "src/bad"]),
            held("q", "src/q"),
        ])],
        vec![
            ("You are @z,", Box::new(|f| put(f, "src/z"))),
            (
                "You are @p,",
                Box::new(|f| {
                    if f.join("src/bad").exists() {
                        git(f, &["rm", "-q", "src/bad"]);
                        git(f, &["commit", "-q", "-m", "mended"]);
                        let format = "--format=%(refname)";
                        let all = git(f, &["for-each-ref", format, "refs/heads/talaria/swarm/"]);
                        let branch = all.lines().next().unwrap().to_owned();
                        assert!(!git(f, &["ls-tree", &branch, "src/q"]).is_empty());
                        assert!(!f.join("src/q").exists());
                        git(f, &["merge", "-q", "--no-edit", &branch]);
                    } else {
                        put(f, "src/p");
                        put(f, "src/bad");
                    }
                }),
            ),
            ("You are @q,", Box::new(|f| put(f, "src/q"))),
        ],
    );
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| mark.path().join("began").exists());
    release(&h, "You are @p,");
    thread::sleep(Duration::from_secs(1));
    release(&h, "You are @q,");
    thread::sleep(Duration::from_secs(1));
    fs::write(mark.path().join("go"), "").unwrap();
    waits(20, || prompts(&h, "You are @p,").len() > 1);
    release(&h, "You are @p,");
    let (exit, _) = worker.finish();
    let result = outcome_file(&folder)["result"].clone();
    let piece = &result["pieces"][1];
    assert!(piece["landed"].is_string(), "exit {}: {piece}", exit.code);
}

/// The only check is the quick one, and it decides that the work is done.
#[test]
fn r9_the_swarm_is_done_only_if_the_check_passes_on_its_commit() {
    // As a compiler with a folder for its output, and tests that load from there.
    let quick = "mkdir -p dist; for f in src/*.ts; do test -e $f && cp $f dist/$(basename $f .ts).js; done; test -e src/main || exit 0; test -e dist/lib.js";
    let (h, request) = checked(
        json!({"quick": quick}),
        &[
            json!([one("p", "src/lib.ts"), one("m", "src/main")]),
            json!([one("q", "src/")]),
        ],
        vec![
            ("You are @p,", Box::new(|f| put(f, "src/lib.ts"))),
            ("You are @m,", Box::new(|f| put(f, "src/main"))),
            (
                "You are @q,",
                Box::new(|f| {
                    git(f, &["mv", "src/lib.ts", "src/library.ts"]);
                }),
            ),
        ],
    );
    commit_file(&request.cwd, ".gitignore", "dist/\n");
    let (code, _, outcome, _h, repo) = ends((h, request));
    let result = &outcome["result"];
    let other = tempfile::tempdir().unwrap();
    let fresh = other.path().join("fresh");
    let commit = result["commit"].as_str().unwrap();
    let place = fresh.display().to_string();
    git(
        &repo,
        &["worktree", "add", "-q", "--detach", &place, commit],
    );
    let check = std::process::Command::new("sh")
        .args(["-c", quick])
        .current_dir(&fresh)
        .status()
        .unwrap();
    assert!(
        check.success() || result["status"] != "done",
        "exit {code}: the swarm is {} and its checks {}, and in a new folder with commit {commit} the check ends with {check}",
        result["status"],
        result["checks"]
    );
}

/// A person who has only a part of a big project checked out.
#[test]
fn r9_the_check_gets_all_files_and_goes_on_from_the_last_build() {
    let quick = "ls -A | tr '\\n' ' '; mkdir -p cache; echo built >> cache/build; true";
    let (h, request) = checked(
        json!({"quick": quick}),
        &[json!([one("p", "src/p")])],
        vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
    );
    let repo = request.cwd.clone();
    commit_file(&repo, ".gitignore", "cache/\n");
    commit_file(&repo, "docs/big", "big\n");
    commit_file(&repo, "src/a", "a\n");
    git(&repo, &["sparse-checkout", "set", "src"]);
    let (code, folder, _, _h, _) = ends((h, request));
    let log = |nth: u32| fs::read_to_string(folder.join(format!("checks/1-{nth}-1.log"))).unwrap();
    assert!(
        log(2).contains("cache") && log(2).contains("docs"),
        "exit {code}: the first check found {:?}, the second {:?}",
        log(1),
        log(2)
    );
}

/// A check puts a link to the project of the person in the place of the folder it runs in, or of the
/// one above.
#[test]
fn r9_a_link_in_the_place_of_the_folder_leaves_the_project_alone() {
    for which in ["quick", "checks"] {
        let (h, request) = swarm(
            SRC,
            &[json!([one("p", "src/p")]), json!([one("q", "src/q")])],
            vec![
                ("You are @p,", Box::new(|f| put(f, "src/p"))),
                ("You are @q,", Box::new(|f| put(f, "src/q"))),
            ],
        );
        let repo = request.cwd.clone();
        let place = repo.display();
        let quick = match which {
            "quick" => {
                format!("test -e src/p || exit 0; cd .. && mv quick old && ln -s '{place}' quick")
            }
            _ => format!(
                "test -e src/p || exit 0; cd ../.. && mv checks old && ln -s '{place}' checks"
            ),
        };
        add_checks(&h, &json!({"quick": quick}));
        fs::write(repo.join("mine"), "not committed\n").unwrap();
        fs::write(repo.join("README.md"), "changed, not committed\n").unwrap();
        let before = git(&repo, &["status", "--short", "--branch"]);
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        let (exit, _) = worker.finish();
        let after = git(&repo, &["status", "--short", "--branch"]);
        assert_eq!(
            (before, "changed, not committed\n".to_owned()),
            (after, fs::read_to_string(repo.join("README.md")).unwrap()),
            "{which}: exit {} {:?} {}",
            exit.code,
            exit.problems,
            outcome_file(&folder)["reason"]
        );
    }
}

/// With `all` alone nothing is tried before the agents are paid. A new folder has no `node_modules`,
/// so `npm test` ends like this in many projects.
#[test]
fn r9_a_last_check_that_cannot_run_is_found_before_anybody_is_paid() {
    let (h, request) = checked(
        json!({"all": "no-such-program --all"}),
        &[json!([one("p", "src/p")])],
        vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
    );
    let (code, folder, outcome, h, _) = ends((h, request));
    let paid = sessions(&h);
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let (again, _) = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true)).finish();
    assert_eq!(
        paid, 0,
        "exit {code} after {paid} turns, {} because {}; a resume: exit {} {:?}",
        outcome["result"]["status"], outcome["result"]["reason"], again.code, again.problems
    );
}

/// A compiler writes to a folder that Git ignores, and the tests run from there. The piece removes a
/// function with its test, or replaces them. In a new folder, such as the one of its worker, the
/// check passes with it.
#[test]
fn r9_good_work_is_not_blamed_for_what_an_earlier_build_left() {
    let quick = "mkdir -p dist; for f in src/*.ts; do cp $f dist/$(basename $f .ts).js; done; for t in dist/*.test.js; do sh $t || { echo $t failed; exit 1; }; done";
    let mut told = Vec::new();
    for has_new in [false, true] {
        let in_worker = Arc::new(Mutex::new(Vec::new()));
        let seen = in_worker.clone();
        let (h, request) = checked(
            json!({"quick": quick}),
            &[json!([one("p", "src/")])],
            vec![(
                "You are @p,",
                Box::new(move |f| {
                    fs::write(f.join("src/a.ts"), "new\n").unwrap();
                    let _ = fs::remove_file(f.join("src/old.test.ts"));
                    if has_new {
                        fs::write(f.join("src/new.test.ts"), "grep -q new dist/a.js\n").unwrap();
                    }
                    git(f, &["add", "-A"]);
                    git(f, &["commit", "-q", "--allow-empty", "-m", "new"]);
                    let mut check = std::process::Command::new("sh");
                    let status = check.args(["-c", quick]).current_dir(f).status().unwrap();
                    seen.lock().unwrap().push(status.success());
                }),
            )],
        );
        add(&h, "budget: {turns: 12}");
        commit_file(&request.cwd, ".gitignore", "dist/\n");
        commit_file(&request.cwd, "src/a.ts", "old\n");
        commit_file(&request.cwd, "src/old.test.ts", "grep -q old dist/a.js\n");
        commit_file(&request.cwd, "src/other.test.ts", "true\n");
        let (code, _, outcome, _h, _) = ends((h, request));
        let result = &outcome["result"];
        let piece = &result["pieces"][0];
        if code != 0 || !piece["landed"].is_string() {
            told.push(format!(
                "new test {has_new}: exit {code}, {} because {}, checks {}; the check passed in the folder of the worker: {:?}; landed: {}, not landed: {}",
                result["status"], result["reason"], result["checks"], in_worker.lock().unwrap(),
                piece["landed"].is_string(), piece["not_landed"]
            ));
        }
    }
    assert!(told.is_empty(), "{told:#?}");
}

/// Two pieces pass together and a third breaks the check. One of the two is blamed for that.
#[test]
fn r9_work_that_passes_together_is_not_blamed_for_that_of_another() {
    let mark = tempfile::tempdir().unwrap();
    let place = mark.path().display().to_string();
    // `user` needs `lib`, as a line `mod lib;` needs its file.
    let quick = format!(
        "test -e src/z && {{ touch {place}/began; while ! test -e {place}/go; do sleep 0.1; done; }}; ! test -e src/bad && {{ ! test -e src/user || test -e src/lib; }}"
    );
    let ids = ["user", "lib", "bad"];
    let (h, request) = checked(
        json!({"quick": quick}),
        &[json!([
            one("z", "src/z"),
            held("user", "src/user"),
            held("lib", "src/lib"),
            held("bad", "src/bad"),
        ])],
        vec![
            ("You are @z,", Box::new(|f| put(f, "src/z"))),
            ("You are @user,", Box::new(|f| put(f, "src/user"))),
            ("You are @lib,", Box::new(|f| put(f, "src/lib"))),
            ("You are @bad,", Box::new(|f| put(f, "src/bad"))),
        ],
    );
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| mark.path().join("began").exists());
    for id in ids {
        release(&h, &format!("You are @{id},"));
        thread::sleep(Duration::from_millis(700));
    }
    fs::write(mark.path().join("go"), "").unwrap();
    waits(20, || landings(&folder).iter().any(|one| one["nth"] == 3));
    let landing = landings(&folder)
        .into_iter()
        .find(|one| one["nth"] == 3)
        .unwrap();
    drop(worker);
    let ends: Vec<String> = (landing["pieces"].as_array().unwrap().iter())
        .map(|one| format!("{} {}", one["piece"], one["end"]))
        .collect();
    assert_eq!(
        ends,
        [
            "\"user\" \"landed\"",
            "\"lib\" \"landed\"",
            "\"bad\" \"broke\""
        ]
    );
}

/// The check is the script that the project also runs before a commit. It puts away what is not
/// staged, tests, and takes it back. In a clean folder there is nothing to put away, so it takes the
/// newest stash of the person. The next landing clears the folder.
#[test]
fn r9_what_the_person_has_put_away_is_still_there() {
    let quick =
        "git stash -q --keep-index; ls >/dev/null; is=$?; git stash pop -q 2>/dev/null; exit $is";
    let (h, request) = checked(
        json!({"quick": quick}),
        &[json!([one("p", "src/p")])],
        vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
    );
    let repo = request.cwd.clone();
    commit_file(&repo, "notes", "start\n");
    fs::write(repo.join("notes"), "the work of a day\n").unwrap();
    git(&repo, &["stash", "push", "-q", "-m", "mine"]);
    let before = git(&repo, &["stash", "list", "--format=%gs"]);
    let (code, folder, outcome, _h, _) = ends((h, request));
    let after = git(&repo, &["stash", "list", "--format=%gs"]);
    let kept = [
        repo.join("notes"),
        folder.join("checks/quick/notes"),
        folder.join("checks/all/notes"),
    ];
    let kept: Vec<String> = kept
        .iter()
        .map(|at| fs::read_to_string(at).unwrap_or_default())
        .collect();
    assert!(before.contains("mine"));
    assert_eq!(
        before, after,
        "exit {code}, {}, checks {}; the file is now {kept:?} in the project, in checks/quick and in checks/all",
        outcome["result"]["status"], outcome["result"]["checks"]
    );
}

/// Its worker has mended the piece and it is joined, so nobody is told to do it again.
#[test]
fn r9_whoever_reads_of_a_mended_piece_is_not_told_to_give_it_out_again() {
    let mut later = one("q", "src/q");
    later["needs"] = json!(["p"]);
    let ended = runs(checked(
        json!({"quick": "! test -e src/bad"}),
        &[json!([
            writes(swarm_piece("p", "@p", "x"), &["src/p", "src/bad"]),
            later
        ])],
        vec![
            (
                "You are @p,",
                Box::new(|f| match f.join("src/bad").exists() {
                    true => fs::remove_file(f.join("src/bad")).unwrap(),
                    false => {
                        put(f, "src/p");
                        put(f, "src/bad");
                    }
                }),
            ),
            ("You are @q,", Box::new(|f| put(f, "src/q"))),
        ],
    ));
    assert!(ended.piece(0)["landed"].is_string(), "{}", ended.result);
    let mut told = Vec::new();
    for who in ["Coordinator turn", "You are @q,"] {
        let brief = prompts(&ended.h, who).pop().unwrap();
        if let Some(at) = brief.find("Cut the work in another way") {
            let from = brief.find("Its work is joined").unwrap();
            told.push(format!("{who}: {}", &brief[from..at + 75]));
        }
    }
    assert!(told.is_empty(), "{told:#?}");
}
