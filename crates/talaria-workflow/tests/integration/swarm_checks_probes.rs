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

// ---- r10 ----

/// Without those that have ended and wait for their parent.
fn at_work(ids: &str) -> Vec<String> {
    let state = |id: &&str| {
        let stat = fs::read_to_string(format!("/proc/{id}/stat")).unwrap_or_default();
        stat.rsplit(')').next().unwrap_or_default().trim().starts_with(['S', 'R', 'D', 'T'])
    };
    ids.split_whitespace().filter(state).map(str::to_owned).collect()
}

fn id_of(folder: &Path) -> String {
    folder.file_name().unwrap().to_str().unwrap().to_owned()
}
fn nth(folder: &Path, nth: u64) -> Value {
    let mut landings = landings(folder).into_iter();
    landings
        .find(|landing| landing["nth"] == nth)
        .unwrap_or_default()
}

/// The number of a device is given out anew when a computer starts or a disk is mounted (btrfs,
/// overlayfs, NFS, APFS), and a copied folder has other inodes. The run was stopped while the check
/// ran, the computer was started again, and the run is resumed.
#[test]
fn r10_a_run_goes_on_after_the_computer_was_started_again() {
    let mut told = Vec::new();
    for is_power_cut in [false, true] {
        let mark = tempfile::tempdir().unwrap();
        let place = mark.path().display().to_string();
        let quick = format!(
            "test -e src/p || exit 0; echo x >> {place}/runs; test -e {place}/go || sleep 100"
        );
        let (h, request) = checked(
            json!({"quick": quick}),
            &[json!([one("p", "src/p")])],
            vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
        );
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        wait_for(|| mark.path().join("runs").exists());
        worker.kill();
        fs::write(mark.path().join("go"), "").unwrap();
        let made = folder.join("checks/quick.made");
        let text = fs::read_to_string(&made).unwrap();
        let (device, inode) = text.split_once(' ').unwrap();
        let device: u64 = device.parse().unwrap();
        let text = match is_power_cut {
            false => format!("{} {inode}", device + 1),
            true => String::new(),
        };
        fs::write(&made, text).unwrap();
        for is_moved in [false, false, true] {
            if is_moved {
                fs::rename(folder.join("checks/quick"), folder.join("away")).unwrap();
            }
            let resume = Start::Resume(h.resume(&id_of(&folder)));
            let (exit, _) = Worker::start(resume, services(&h.wire, true)).finish();
            told.push(format!(
                "power cut {is_power_cut}, moved by hand {is_moved}: exit {} {:?}",
                exit.code,
                exit.problems.last()
            ));
        }
    }
    assert!(
        told.iter().all(|told| told.contains("exit 0")),
        "{told:#?}"
    );
}

/// The compiler of `the_swarm_is_done_only_if_the_check_passes_on_its_commit`.
const COMPILE: &str = "mkdir -p dist; for f in src/*.ts; do test -e $f && cp $f dist/$(basename $f .ts).js; done; test -e src/main || exit 0; test -e dist/lib.js";
fn compiled() -> (Harness, RunRequest) {
    let made = checked(
        json!({"quick": COMPILE}),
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
                    if f.join("src/lib.ts").exists() {
                        git(f, &["mv", "src/lib.ts", "src/library.ts"]);
                    }
                }),
            ),
        ],
    );
    commit_file(&made.1.cwd, ".gitignore", "dist/\n");
    made
}
fn passes_in_a_new_folder(repo: &Path, commit: &str, check: &str) -> bool {
    let other = tempfile::tempdir().unwrap();
    let fresh = other.path().join("fresh");
    let place = fresh.display().to_string();
    git(repo, &["worktree", "add", "-q", "--detach", &place, commit]);
    let mut sh = std::process::Command::new("sh");
    let sh = sh.args(["-c", check]).current_dir(&fresh);
    sh.status().unwrap().success()
}

/// The turns or the tokens are used up. The folder that stays may only say that the swarm goes on.
#[test]
fn r10_a_swarm_that_ends_stuck_does_not_say_that_its_work_passed() {
    let mut told = Vec::new();
    for (turns, tokens) in [(7, 100_000), (8, 100_000), (60, 40), (60, 50), (60, 60), (60, 70)] {
        let (h, mut request) = checked(
            json!({"quick": COMPILE}),
            &[
                json!([one("p", "src/lib.ts"), one("m", "src/main")]),
                json!([one("q", "src/")]),
                json!([]),
                json!([]),
                json!([]),
                json!([]),
                json!([]),
                json!([]),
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
        request.budget_tokens = Some(tokens);
        add(&h, &format!("budget: {{turns: {turns}, at_once: 1}}"));
        let repo = request.cwd.clone();
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        let id = id_of(&folder);
        let mut ask = None;
        waits(20, || {
            let events = worker.events();
            ask = events.iter().find(|event| event["event"] == "parked").cloned();
            ask.is_some() || events.iter().any(|event| event["event"] == "run_finished")
        });
        if let Some(ask) = &ask {
            let key = ask["key"].as_str().unwrap();
            answer_parked(&h.runs, &id, key, 0, 0, Resolution::Fail).unwrap();
        }
        let (exit, _) = worker.finish();
        let outcome = outcome_file(&folder);
        let result = match outcome["result"].is_null() {
            true => outcome["so_far"].clone(),
            false => outcome["result"].clone(),
        };
        let each: Vec<String> = (landings(&folder).iter())
            .map(|one| format!("{}/{}", one["check"]["is_new"], one["check"]["says"]))
            .collect();
        let commit = result["commit"].as_str().unwrap_or_default();
        let is_good = !commit.is_empty() && passes_in_a_new_folder(&repo, commit, COMPILE);
        let line = format!(
            "turns {turns}, tokens {tokens}, asked {}: exit {} {} because {}; checks {}; passes in a new folder: {is_good}; {each:?}",
            ask.map_or(Value::Null, |ask| ask["cause"].clone()),
            exit.code, result["status"], result["reason"], result["checks"]
        );
        println!("{line}\n{}", if commit.is_empty() { outcome.to_string() } else { String::new() });
        if result["checks"] == "passed" && !is_good {
            told.push(line);
        }
    }
    assert!(told.is_empty(), "{told:#?}");
}

/// The last check fails and the one after the last join had passed. What is the coordinator told?
#[test]
fn r10_the_coordinator_hears_what_is_true_when_the_last_check_fails() {
    let (h, request) = compiled();
    add(&h, "budget: {turns: 9}");
    let (code, folder, _, h, _) = ends((h, request));
    let checks: Vec<String> = (landings(&folder).iter())
        .map(|one| format!("{} {} pieces {}", one["nth"], one["check"]["says"], one["pieces"].as_array().unwrap().len()))
        .collect();
    let told = prompts(&h, "the last check failed").into_iter().next().unwrap();
    let at = told.find("The check after the last join");
    assert!(
        !told.contains("it failed before that too"),
        "exit {code}; the checks were {checks:?}; the coordinator is told: {:?}",
        at.map(|at| &told[at..(at + 130).min(told.len())])
    );
}

/// Nobody has said done, and the first check is the only one that ran.
#[test]
fn r10_the_coordinator_hears_what_is_true_when_only_the_first_check_ran() {
    let (h, request) = checked(
        json!({"all": "false"}),
        &[json!([one("p", "src/")]), json!([one("q", "src/q")])],
        vec![
            (
                "You are @p,",
                Box::new(|f| {
                    let sub = f.join("src/sub");
                    fs::create_dir_all(&sub).unwrap();
                    git(&sub, &["init", "-q"]);
                    put(&sub, "x");
                    git(&sub, &["add", "x"]);
                    let me = ["-c", "user.name=T", "-c", "user.email=t@example.invalid"];
                    git(&sub, &[&me[..], &["commit", "-q", "-m", "x"]].concat());
                    git(f, &["add", "src/sub"]);
                    git(f, &["commit", "-q", "-m", "sub"]);
                }),
            ),
            ("You are @q,", Box::new(|f| put(f, "src/q"))),
        ],
    );
    add(&h, "budget: {turns: 6}");
    let (_, folder, _, h, _) = ends((h, request));
    let told = prompts(&h, "Coordinator turn 2").pop().unwrap();
    let landings = landings(&folder);
    let at = told.find("## Where the swarm stands").unwrap();
    println!("{:#?}\n{}", landings, &told[at..]);
    assert_eq!(landings[1]["pieces"][0]["end"], "not_landed", "the setup");
    assert!(
        !told.contains("when you said done failed"),
        "nobody had said done yet; the landings before that turn: {} {}; the coordinator is told: {:?}",
        landings[0],
        landings[1],
        told[at..].lines().find(|line| line.contains("when you said done"))
    );
}

/// A piece waits to go back to its worker, and meanwhile the person cleans up Git's store, or Git
/// does that by itself after two weeks. The folder of the worker had the work, and that is held.
#[test]
fn r10_a_piece_that_waits_for_its_worker_survives_a_clean_up_of_git() {
    let (h, request) = checked(
        json!({"quick": "! test -e src/bad"}),
        &[json!([
            writes(swarm_piece("p", "@p", "x"), &["src/p", "src/bad"]),
            held("q", "src/q")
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
    );
    add(&h, "budget: {at_once: 1, turns: 20}");
    let repo = request.cwd.clone();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| nth(&folder, 2)["pieces"][0]["end"] == "broke");
    worker.kill();
    let commit = nth(&folder, 2)["pieces"][0]["commit"].as_str().unwrap().to_owned();
    git(&repo, &["gc", "-q", "--prune=now"]);
    release(&h, "You are @q,");
    let mut told = Vec::new();
    for _ in 0..2 {
        let resume = Start::Resume(h.resume(&id_of(&folder)));
        let (exit, _) = Worker::start(resume, services(&h.wire, true)).finish();
        told.push((exit.code, exit.problems));
    }
    assert_eq!(told[0].0, 0, "commit {commit} is gone; the resumes: {told:#?}");
}

/// Many people have another name and address for the folders of their work.
#[test]
fn r10_the_check_reads_the_settings_that_git_has_for_the_folder_of_the_project() {
    let mark = tempfile::tempdir().unwrap();
    let place = mark.path().display().to_string();
    let quick = format!("HOME={place} XDG_CONFIG_HOME={place} git config user.email");
    let (h, request) = checked(json!({"quick": quick}), &[], vec![]);
    let repo = request.cwd.clone();
    let global = format!(
        "[includeIf \"gitdir:{}/\"]\n\tpath = {place}/work\n",
        repo.display()
    );
    fs::write(mark.path().join(".gitconfig"), global).unwrap();
    fs::write(mark.path().join("work"), "[user]\n\temail = me@work.invalid\n").unwrap();
    // As in the folders of the workers, or of a check before this version.
    git(&repo, &["config", "--unset-all", "user.email"]);
    let start = git(&repo, &["rev-parse", "HEAD"]);
    let is_good = passes_in_a_new_folder(
        &repo,
        start.trim(),
        &format!("unset GIT_CONFIG_GLOBAL; {quick}"),
    );
    let (_, folder, _, _h, _) = ends((h, request));
    let first = nth(&folder, 1);
    assert!(is_good);
    assert_eq!(first["check"]["says"], "passed", "in a worktree of the project the same command passes; the check: {}", first["check"]);
}

/// A server that a test started shows its state as its title, as redis, nginx, postgres and
/// everything with `setproctitle` do. On Linux that is written over its environment.
#[test]
fn r10_a_server_with_a_title_of_its_own_ends_with_the_check() {
    let mut told = Vec::new();
    for (name, server) in [
        ("perl", "setsid -f perl -e '$0 = \"my server\"; open(F, \">>PLACE/ids\"); print F \"$$\\n\"; close(F); sleep 60' >/dev/null 2>&1 </dev/null; while ! test -s PLACE/ids; do sleep 0.05; done"),
        ("redis", "cd PLACE && redis-server --port 0 --unixsocket PLACE/s --daemonize yes --pidfile PLACE/pid --save '' >/dev/null; while ! test -s PLACE/pid; do sleep 0.05; done; cat PLACE/pid >> PLACE/ids"),
    ] {
        let mark = tempfile::tempdir().unwrap();
        let place = mark.path().display().to_string();
        let quick = server.replace("PLACE", &place);
        let (h, request) = checked(json!({"quick": quick}), &[], vec![]);
        let (code, _, outcome, _h, _) = ends((h, request));
        let ids = fs::read_to_string(mark.path().join("ids")).unwrap();
        thread::sleep(Duration::from_millis(300));
        if !at_work(&ids).is_empty() {
            told.push(format!(
                "{name}: the run has ended with {code}, {}, and process {} still runs: {:?}",
                outcome["result"]["checks"],
                ids.trim(),
                fs::read_to_string(format!("/proc/{}/cmdline", ids.trim())).map(|line| line.replace('\0', " "))
            ));
        }
        end_all(&ids);
    }
    assert!(told.is_empty(), "{told:#?}");
}

/// The script goes on after the swarm could not join its work. What does a list of the runs say?
#[test]
fn r10_a_check_that_ended_is_not_shown_as_running() {
    let (h, request) = swarm_harness(&format!(
        "try {{ return await {}; }} catch (e) {{ return await agent('hold on after', {{label: 'after'}}); }}",
        writing_swarm()
    ));
    let quick = "test -e src/p || exit 0; cd ../.. && mv checks old && ln -s old checks; exit 1";
    add_checks(&h, &json!({"quick": quick}));
    h.wire.answer("Coordinator turn", &swarm_plan(json!([one("p", "src/p")]), false, ""));
    h.wire.answer("You are @", r#"{"summary":"Changed.","not_done":[]}"#);
    h.wire.work("You are @p,", |f| put(f, "src/p"));
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| !prompts(&h, "hold on after").is_empty());
    let events: Vec<String> = records(&folder)
        .iter()
        .filter_map(|line| line["event"]["event"].as_str().map(str::to_owned))
        .filter(|name| name.starts_with("swarm_"))
        .collect();
    let shown = at(&folder);
    // The same a quarter of an hour later.
    let journal = folder.join("journal.jsonl");
    let text = fs::read_to_string(&journal).unwrap();
    let old = |line: &str| {
        let mut line: Value = serde_json::from_str(line).unwrap();
        if line["event"]["event"] == "swarm_checking" {
            line["at_ms"] = json!(line["at_ms"].as_i64().unwrap() - 15 * 60_000);
        }
        format!("{line}\n")
    };
    let copy = folder.with_file_name("copy");
    fs::create_dir(&copy).unwrap();
    for file in fs::read_dir(&folder).unwrap() {
        let file = file.unwrap();
        if file.file_type().unwrap().is_file() {
            fs::copy(file.path(), copy.join(file.file_name())).unwrap();
        }
    }
    fs::write(copy.join("journal.jsonl"), text.lines().map(old).collect::<String>()).unwrap();
    let lock = fs::File::open(copy.join("run.lock")).unwrap();
    lock.try_lock().unwrap();
    let later = talaria_workflow::runner::runs::summarize_run(&copy);
    drop(worker);
    assert!(
        !shown.contains("running the check"),
        "the swarm is over ({events:?}) and the run is shown as {shown:?}; a quarter of an hour later as {:?} with {} parked: {:?} {:?}",
        later.status,
        later.parked,
        later.at(),
        later.warning
    );
}

/// A Git command was killed together with the runner while it looked at the folder.
#[test]
fn r10_a_build_goes_on_from_the_last_one_also_after_a_kill() {
    let mark = tempfile::tempdir().unwrap();
    let place = mark.path().display().to_string();
    let quick = format!(
        "test -e src/p || exit 0; echo x >> {place}/runs; test -e {place}/go || sleep 100"
    );
    let pieces = ["p", "q", "r", "s"];
    let plans: Vec<Value> = (pieces.iter())
        .map(|id| json!([one(id, &format!("src/{id}"))]))
        .collect();
    let (h, request) = checked(
        json!({"quick": quick}),
        &plans,
        vec![
            ("You are @p,", Box::new(|f| put(f, "src/p"))),
            ("You are @q,", Box::new(|f| put(f, "src/q"))),
            ("You are @r,", Box::new(|f| put(f, "src/r"))),
            ("You are @s,", Box::new(|f| put(f, "src/s"))),
        ],
    );
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| mark.path().join("runs").exists());
    worker.kill();
    fs::write(mark.path().join("go"), "").unwrap();
    // What `git read-tree` leaves when it is killed.
    fs::write(folder.join("checks/quick.index.lock"), "").unwrap();
    let resume = Start::Resume(h.resume(&id_of(&folder)));
    let (exit, _) = Worker::start(resume, services(&h.wire, true)).finish();
    let new: Vec<bool> = (2..=5)
        .map(|at| nth(&folder, at)["check"]["is_new"] == true)
        .collect();
    assert_eq!(new, [true, false, false, false], "exit {}: whether each check after the kill built from nothing", exit.code);
}

/// The worker has no idea what to do about it, and says so. Who has the commit that the result names?
#[test]
fn r10_a_branch_holds_the_work_that_the_result_names() {
    let (h, request) = checked(
        json!({"quick": "! test -e src/bad"}),
        &[json!([one("p", "src/bad")])],
        vec![(
            "You are @p,",
            Box::new(|f| {
                if !f.join("src/bad").exists() {
                    commit_file(f, "src/bad", "new\n");
                }
            }),
        )],
    );
    let (_, _, outcome, _h, repo) = ends((h, request));
    let piece = &outcome["result"]["pieces"][0];
    let work = piece["work"].as_str().unwrap().to_owned();
    let holders = git(&repo, &["for-each-ref", "--format=%(refname)", "--contains", &work]);
    git(&repo, &["gc", "-q", "--prune=now"]);
    let mut show = std::process::Command::new("git");
    let show = show.arg("-C").arg(&repo).args(["cat-file", "-e", &work]);
    let is_there = show.status().unwrap().success();
    assert!(
        !holders.is_empty() && is_there,
        "the result says {piece}; branches that hold {work}: {holders:?}; there after a clean up: {is_there}"
    );
}

/// The same as with `--prune=now`, but nobody asks for anything special: the run was paused for three
/// weeks, and `git gc` ran, which Git also does by itself.
#[test]
fn r10_a_piece_that_waits_for_its_worker_survives_three_weeks() {
    let (h, request) = checked(
        json!({"quick": "! test -e src/bad"}),
        &[json!([
            writes(swarm_piece("p", "@p", "x"), &["src/p", "src/bad"]),
            held("q", "src/q")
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
    );
    add(&h, "budget: {at_once: 1, turns: 20}");
    let repo = request.cwd.clone();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| nth(&folder, 2)["pieces"][0]["end"] == "broke");
    worker.kill();
    let old = std::process::Command::new("find")
        .arg(repo.join(".git/objects"))
        .args(["-exec", "touch", "-h", "-d", "3 weeks ago", "{}", "+"])
        .status()
        .unwrap();
    assert!(old.success());
    git(&repo, &["gc", "-q"]);
    release(&h, "You are @q,");
    let resume = Start::Resume(h.resume(&id_of(&folder)));
    let (exit, _) = Worker::start(resume, services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems.last());
}

/// The check starts a server on a port, as a test of a web application does. The server has a title of
/// its own and a session of its own. The work of the piece is good.
#[test]
fn r10_a_server_that_stays_does_not_make_good_work_fail() {
    let mut told = Vec::new();
    for title in ["", "$0 = \"my server\";"] {
        let mark = tempfile::tempdir().unwrap();
        let place = mark.path().display().to_string();
        let server = "use IO::Socket::INET; TITLE my $s = IO::Socket::INET->new(LocalAddr => \"127.0.0.1\", LocalPort => 38417, Listen => 1, ReuseAddr => 1); open(I, \">>PLACE/ids\"); print I \"$$\\n\"; close(I); open(F, \">PLACE/said.new\"); print F ($s ? \"up\" : \"the port 38417 is taken\"); close(F); rename(\"PLACE/said.new\", \"PLACE/said\"); sleep 60 if $s;";
        let quick = format!(
            "rm -f PLACE/said; setsid -f perl -e '{server}' >/dev/null 2>&1 </dev/null; while ! test -s PLACE/said; do sleep 0.05; done; cat PLACE/said; grep -q up PLACE/said"
        )
        .replace("TITLE", title)
        .replace("PLACE", &place);
        let (h, request) = checked(
            json!({"quick": quick}),
            &[json!([one("p", "src/p")])],
            vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
        );
        add(&h, "budget: {turns: 6}");
        let (code, folder, outcome, _h, _) = ends((h, request));
        let ids = fs::read_to_string(mark.path().join("ids")).unwrap();
        end_all(&ids);
        let checks: Vec<String> = (landings(&folder).iter())
            .map(|one| format!("{}: {} {}", one["nth"], one["check"]["says"], one["check"]["tail"]))
            .collect();
        println!("title {title:?}: exit {code} {} {checks:?}", outcome["result"]["status"]);
        if code != 0 || outcome["result"]["checks"] != "passed" {
            told.push(format!(
                "title {title:?}: exit {code}, {}, checks {}; {checks:?}",
                outcome["result"]["status"], outcome["result"]["checks"]
            ));
        }
    }
    assert!(told.is_empty(), "{told:#?}");
}

/// Ordinary projects: does the folder stay for them, or is every check a build from nothing?
#[test]
fn r10_the_folder_stays_for_ordinary_projects() {
    let mut new = Vec::new();
    for (what, attributes, config) in [
        ("plain", "", vec![]),
        ("crlf", "* text=auto\n*.txt text eol=crlf\n", vec![]),
        ("ident", "*.txt ident\n", vec![]),
        ("autocrlf", "", vec!["core.autocrlf", "true"]),
        ("split index", "", vec!["core.splitIndex", "true"]),
        ("untracked cache", "", vec!["core.untrackedCache", "true"]),
        ("file monitor", "", vec!["core.fsmonitor", "true"]),
        ("filter", "*.txt filter=up\n", vec!["filter.up.smudge", "tr a-z A-Z"]),
        ("encoding", "*.txt working-tree-encoding=UTF-16LE\n", vec![]),
    ] {
        let (h, request) = checked(
            json!({"quick": "true"}),
            &[json!([one("p", "src/p")]), json!([one("q", "src/q")])],
            vec![
                ("You are @p,", Box::new(|f| put(f, "src/p"))),
                ("You are @q,", Box::new(|f| put(f, "src/q"))),
            ],
        );
        let repo = request.cwd.clone();
        commit_file(&repo, "a.txt", "one $Id$\ntwo\n");
        std::os::unix::fs::symlink("a.txt", repo.join("link")).unwrap();
        git(&repo, &["add", "link"]);
        if let [name, value] = config[..] {
            git(&repo, &["config", name, value]);
        }
        commit_file(&repo, ".gitattributes", attributes);
        let (code, folder, outcome, _h, _) = ends((h, request));
        let each: Vec<String> = (landings(&folder).iter())
            .map(|one| format!("{}/{}", one["check"]["is_new"], one["check"]["says"]))
            .collect();
        println!("{what}: exit {code} {} {each:?}", outcome["result"]["checks"]);
        if nth(&folder, 3)["check"]["is_new"] == true {
            new.push(format!("{what}: exit {code} {each:?}"));
        }
    }
    assert!(new.is_empty(), "{new:#?}");
}

/// Killed twice while a check runs, and the check has started something with a group of its own.
#[test]
fn r10_two_kills_leave_nothing_behind() {
    let mark = tempfile::tempdir().unwrap();
    let place = mark.path().display().to_string();
    let quick = format!(
        "test -e src/p || exit 0; setsid -f sh -c 'echo $$ >> {place}/ids; exec sleep 90'; sleep 0.3; echo x >> {place}/runs; test -e {place}/go || sleep 100"
    );
    let (h, request) = checked(
        json!({"quick": quick}),
        &[json!([one("p", "src/p")])],
        vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
    );
    let runs = || fs::read_to_string(mark.path().join("runs")).map_or(0, |text| text.lines().count());
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| runs() == 1);
    worker.kill();
    let resume = || Start::Resume(h.resume(&id_of(&folder)));
    let worker = Worker::start(resume(), services(&h.wire, true));
    wait_for(|| runs() == 2);
    worker.kill();
    fs::write(mark.path().join("go"), "").unwrap();
    let (exit, _) = Worker::start(resume(), services(&h.wire, true)).finish();
    let ids = fs::read_to_string(mark.path().join("ids")).unwrap();
    let left = at_work(&ids);
    end_all(&ids);
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert!(left.is_empty(), "{left:?} of {ids:?}");
    assert_eq!(outcome_file(&folder)["result"]["checks"], "passed");
}

/// Projects that are not one plain folder: the files are those of the commit, and Git says so.
#[test]
fn r10_the_check_works_for_unusual_projects() {
    let quick = "git status --porcelain > status; grep -v status status && exit 3; rm status; git fsck --connectivity-only >&2 || exit 4; git log --oneline main >&2 || exit 5; test -e a.txt || exit 6; git stash list | grep . && exit 7; echo x > made && git add made && git -c user.name=T -c user.email=t@example.invalid commit -qm x || exit 8; git diff --quiet main HEAD -- a.txt || exit 9";
    let mut wrong = Vec::new();
    for what in ["plain", "bare with a linked worktree", "worktree settings", "shared, relative", "shallow", "in a folder below", "odd names"] {
        let (h, mut request) = checked(
            json!({"quick": quick}),
            &[json!([one("p", "src/p")]), json!([one("q", "src/q")])],
            vec![
                ("You are @p,", Box::new(|f| put(f, "src/p"))),
                ("You are @q,", Box::new(|f| put(f, "src/q"))),
            ],
        );
        let repo = request.cwd.clone();
        commit_file(&repo, "a.txt", "one\n");
        commit_file(&repo, "b.txt", "two\n");
        git(&repo, &["branch", "-M", "main"]);
        let root = repo.parent().unwrap().to_owned();
        let text = |path: &Path| path.display().to_string();
        let me = |at: &Path| {
            git(at, &["config", "user.name", "T"]);
            git(at, &["config", "user.email", "t@example.invalid"]);
        };
        match what {
            "bare with a linked worktree" => {
                let (bare, work) = (root.join("bare.git"), root.join("work"));
                git(&root, &["clone", "-q", "--bare", &text(&repo), &text(&bare)]);
                me(&bare);
                git(&bare, &["worktree", "add", "-q", "-b", "work", &text(&work), "main"]);
                request.cwd = work;
            }
            "worktree settings" => {
                git(&repo, &["config", "extensions.worktreeConfig", "true"]);
                let work = root.join("work");
                git(&repo, &["worktree", "add", "-q", "-b", "work", &text(&work), "main"]);
                git(&work, &["sparse-checkout", "set", "src"]);
                request.cwd = work;
            }
            "shared, relative" => {
                let work = root.join("work");
                git(&root, &["clone", "-q", "--shared", &text(&repo), &text(&work)]);
                fs::write(work.join(".git/objects/info/alternates"), "../../../source-repo/.git/objects\n").unwrap();
                me(&work);
                request.cwd = work;
            }
            "shallow" => {
                let work = root.join("work");
                git(&root, &["clone", "-q", "--depth", "1", &format!("file://{}", text(&repo)), &text(&work)]);
                me(&work);
                request.cwd = work;
            }
            "in a folder below" => {
                commit_file(&repo, "below/x", "x\n");
                request.cwd = repo.join("below");
            }
            "odd names" => {
                commit_file(&repo, "o\"dd \\ [x]\n\u{e9}/-f", "x\n");
            }
            _ => {}
        }
        request.cwd = request.cwd.canonicalize().unwrap();
        let (code, folder, outcome, _h, _) = ends((h, request));
        let each: Vec<String> = (landings(&folder).iter())
            .map(|one| format!("{}/{}/{}/{}", one["check"]["is_new"], one["check"]["says"], one["check"]["exit"], one["check"]["tail"]))
            .collect();
        println!("{what}: exit {code} {} {each:?}", outcome["result"]["checks"]);
        if code != 0 || outcome["result"]["checks"] != "passed" || nth(&folder, 3)["check"]["is_new"] == true {
            wrong.push(format!("{what}: exit {code} {each:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The last check has no answer. The person says to run it again, or ends it, also after the runner
/// was killed while it waited.
#[test]
fn r10_the_answers_to_a_last_check_without_an_answer() {
    let mut wrong = Vec::new();
    for (answer, is_killed) in [
        (Resolution::Rerun, false),
        (Resolution::Rerun, true),
        (Resolution::Fail, false),
        (Resolution::Fail, true),
        (Resolution::Accept, true),
    ] {
        let mark = tempfile::tempdir().unwrap();
        let place = mark.path().display().to_string();
        let (h, request) = checked(
            json!({"quick": "true", "all": format!("test -e src/p || exit 0; test -e {place}/go || kill -9 $$")}),
            &[json!([one("p", "src/p")])],
            vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
        );
        let mut worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        let id = id_of(&folder);
        let parked = |worker: &Worker| {
            let mut events = worker.events().into_iter();
            events.find(|event| event["event"] == "parked")
        };
        wait_for(|| parked(&worker).is_some());
        if is_killed {
            worker.kill();
            worker = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
            wait_for(|| parked(&worker).is_some());
        }
        fs::write(mark.path().join("go"), "").unwrap();
        let ask = parked(&worker).unwrap();
        let key = ask["key"].as_str().unwrap();
        let name = format!("{answer:?}");
        answer_parked(&h.runs, &id, key, 0, 0, answer).unwrap();
        let (exit, _) = worker.finish();
        let result = outcome_file(&folder)["result"].clone();
        let is = format!("{} {} {}", exit.code, result["status"], result["checks"]);
        let want = match name.as_str() {
            "Rerun" => "0 \"done\" \"passed\"",
            "Fail" => "5 \"stuck\" \"not checked\"",
            _ => "0 \"done\" \"not checked\"",
        };
        println!("{name}, killed {is_killed}: {is} because {}", result["reason"]);
        if is != want {
            wrong.push(format!("{name}, killed {is_killed}: {is} because {}, and not {want}", result["reason"]));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Stopped at any moment, also twice, and then resumed: the run ends each time, and at the end all
/// good work is there and the piece that breaks the check is not.
#[test]
fn r10_a_run_with_checks_can_be_stopped_anywhere() {
    let mut wrong = Vec::new();
    for round in 0..36_u64 {
        let (h, request) = checked(
            json!({"quick": "sleep 0.05; ! test -e src/bad", "all": "sleep 0.05; ! test -e src/bad"}),
            &[json!([one("p", "src/p"), one("b", "src/bad"), one("q", "src/q")])],
            vec![
                ("You are @p,", Box::new(|f| put(f, "src/p"))),
                ("You are @b,", Box::new(|f| put(f, "src/bad"))),
                ("You are @q,", Box::new(|f| put(f, "src/q"))),
            ],
        );
        add(&h, "budget: {turns: 20, at_once: 3}");
        let repo = request.cwd.clone();
        let mut worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        let id = id_of(&folder);
        for time in 0..2 {
            thread::sleep(Duration::from_millis(40 + (round * 53 + time * 211) % 900));
            if round % 3 == 0 {
                let _ = request_pause(&h.runs, &id, 1);
                thread::sleep(Duration::from_millis(60));
                let _ = request_unpause(&h.runs, &id);
            }
            let stop = request_stop(&h.runs, &id, Duration::from_secs(20));
            let began = Instant::now();
            let (exit, _) = worker.finish();
            if began.elapsed() > Duration::from_secs(12) || ![0, 3].contains(&exit.code) {
                wrong.push(format!("round {round}.{time}: {:?} exit {} {:?}, stop {:?}", began.elapsed(), exit.code, exit.problems, stop));
            }
            if exit.code == 0 {
                worker = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
                break;
            }
            worker = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
        }
        let (exit, _) = worker.finish();
        let result = outcome_file(&folder)["result"].clone();
        let commit = result["commit"].as_str().unwrap_or("HEAD").to_owned();
        let files = git(&repo, &["ls-tree", "-r", "--name-only", &commit, "src"]);
        let is_good = files.contains("src/p") && files.contains("src/q") && !files.contains("src/bad");
        if exit.code != 0 || result["checks"] != "passed" || !is_good {
            wrong.push(format!("round {round}: exit {} {:?} {} {files:?}", exit.code, exit.problems, result["checks"]));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
