//! What can go wrong around the checks of a swarm: what they leave behind, what they find there and
//! whom they blame for it.
use super::{
    swarm_checks::{add_checks, checked, one, prompts},
    swarm_landing::{SRC, landings, put, runs, swarm},
    *,
};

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
#[cfg(target_os = "linux")]
fn is_alive(ids: &str) -> bool {
    let is_there = |id: &str| Path::new(&format!("/proc/{id}")).exists();
    ids.split_whitespace().any(is_there)
}
#[cfg(target_os = "linux")]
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
#[cfg(target_os = "linux")]
fn what_a_check_leaves_running_does_not_hold_up_the_swarm() {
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
#[cfg(target_os = "linux")]
fn a_check_with_a_group_of_its_own_ends_with_the_run() {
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

/// Something holds the folder that nobody can find, so another one is taken.
#[test]
fn a_folder_that_is_still_in_use_is_left_and_another_is_named() {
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
    let lock = fs::File::open(folder.join("checks/quick.lock")).unwrap();
    wait_for(|| lock.try_lock().is_ok());
    fs::write(mark.path().join("go"), "").unwrap();
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let (exit, _) = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let landing = landings(&folder)
        .into_iter()
        .find(|landing| landing["nth"] == 2)
        .unwrap();
    let note = landing["check"]["note"].as_str().unwrap_or_default();
    assert!(
        note.contains("checks/quick-2, because") && note.contains("is still at work in"),
        "{landing}"
    );
}

/// `checks` in the result is about the commit in the result.
#[test]
fn the_result_says_nothing_of_a_commit_that_was_never_checked() {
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
fn work_that_names_a_missing_program_goes_back() {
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
fn one_kill_from_outside_does_not_end_the_swarm_for_good() {
    let mark = tempfile::tempdir().unwrap();
    let place = mark.path().display().to_string();
    let all = format!(
        "test -e src/p || exit 0; test -e {place}/once || {{ touch {place}/once; kill -9 $$; }}"
    );
    let (h, request) = checked(
        json!({"all": all}),
        &[json!([one("p", "src/p")])],
        vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
    );
    let (code, folder, outcome, _h, _) = ends((h, request));
    let result = &outcome["result"];
    assert_eq!((code, &result["checks"]), (0, &json!("passed")), "{result}");
    let last = landings(&folder).pop().unwrap();
    assert_eq!(last["check"]["runs"], 2, "{last}");
}

/// It is ended every time. The work is there, so the person decides, and nobody else.
#[test]
fn a_last_check_that_never_ends_by_itself_waits_for_the_person() {
    let (h, request) = checked(
        json!({"all": "test -e src/p || exit 0; kill -9 $$"}),
        &[json!([one("p", "src/p")])],
        vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
    );
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let parked = || {
        let events = worker.events().into_iter();
        let mut parked = events.filter(|event| event["event"] == "parked");
        parked.next()
    };
    wait_for(|| parked().is_some());
    let parked = parked().unwrap();
    assert_eq!(
        (&parked["cause"], &parked["choices"]),
        (
            &json!("no_answer"),
            &json!(["fail", "rerun", "accept", "abort"])
        )
    );
    let id = folder.file_name().unwrap().to_str().unwrap();
    let key = parked["key"].as_str().unwrap();
    answer_parked(&h.runs, id, key, 0, 0, Resolution::Accept).unwrap();
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let result = outcome_file(&folder)["result"].clone();
    assert_eq!(
        (&result["status"], &result["checks"]),
        (&json!("done"), &json!("not checked"))
    );
    assert!(
        result["reason"].to_string().contains("ended from outside"),
        "{result}"
    );
}

/// What a check puts there cannot always be removed: a container leaves files of root, Go a cache
/// that nobody may write to.
#[test]
fn a_folder_that_cannot_be_removed_does_not_end_the_swarm() {
    let (h, request) = swarm_harness(&format!("return await {};", writing_swarm()));
    add_checks(
        &h,
        &json!({"all": "mkdir -p out/cache && touch out/cache/file && chmod 500 out/cache && test -e src/q"}),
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
    // Or the folder of the test stays.
    let mut open = std::process::Command::new("chmod");
    let _ = open.args(["-R", "u+w"]).arg(folder.join("checks")).status();
    assert_eq!(
        exit.code, 0,
        "{} {:?} {}",
        outcome["reason"], exit.problems, outcome["error"]
    );
}

/// The turns are used up before its worker gets the piece back.
#[test]
fn the_result_names_the_work_of_a_piece_that_never_went_back() {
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
fn a_piece_that_came_back_lands_when_its_worker_merges_the_joined_branch() {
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
fn the_swarm_is_done_only_if_the_check_passes_on_its_commit() {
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
fn the_check_gets_all_files_and_goes_on_from_the_last_build() {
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
fn a_link_in_the_place_of_the_folder_leaves_the_project_alone() {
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
fn a_last_check_that_cannot_run_is_found_before_anybody_is_paid() {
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
fn good_work_is_not_blamed_for_what_an_earlier_build_left() {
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

/// The check is the script that the project also runs before a commit. It puts away what is not
/// staged, tests, and takes it back. In a clean folder there is nothing to put away, so it takes the
/// newest stash of the person. The next landing clears the folder.
#[test]
fn what_the_person_has_put_away_is_still_there() {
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
fn whoever_reads_of_a_mended_piece_is_not_told_to_give_it_out_again() {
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

fn id_of(folder: &Path) -> String {
    folder.file_name().unwrap().to_str().unwrap().to_owned()
}
fn nth(folder: &Path, nth: u64) -> Value {
    let mut landings = landings(folder).into_iter();
    landings
        .find(|landing| landing["nth"] == nth)
        .unwrap_or_default()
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
fn a_swarm_that_ends_stuck_does_not_say_that_its_work_passed() {
    let mut told = Vec::new();
    for (turns, tokens) in [
        (7, 100_000),
        (8, 100_000),
        (60, 40),
        (60, 50),
        (60, 60),
        (60, 70),
    ] {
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
            ask = events
                .iter()
                .find(|event| event["event"] == "parked")
                .cloned();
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
        assert!(!commit.is_empty(), "{outcome}");
        let line = format!(
            "turns {turns}, tokens {tokens}, asked {}: exit {} {} because {}; checks {}; passes in a new folder: {is_good}; {each:?}",
            ask.map_or(Value::Null, |ask| ask["cause"].clone()),
            exit.code,
            result["status"],
            result["reason"],
            result["checks"]
        );
        if result["checks"] == "passed" && !is_good {
            told.push(line);
        }
    }
    assert!(told.is_empty(), "{told:#?}");
}

/// The last check fails and the one after the last join had passed. What is the coordinator told?
#[test]
fn the_coordinator_hears_what_is_true_when_the_last_check_fails() {
    let (h, request) = compiled();
    add(&h, "budget: {turns: 9}");
    let (code, folder, _, h, _) = ends((h, request));
    let checks: Vec<String> = (landings(&folder).iter())
        .map(|one| {
            format!(
                "{} {} pieces {}",
                one["nth"],
                one["check"]["says"],
                one["pieces"].as_array().unwrap().len()
            )
        })
        .collect();
    let told = prompts(&h, "the last check failed")
        .into_iter()
        .next()
        .unwrap();
    let at = told.find("The check after the last join");
    assert!(
        !told.contains("it failed before that too"),
        "exit {code}; the checks were {checks:?}; the coordinator is told: {:?}",
        at.map(|at| &told[at..(at + 130).min(told.len())])
    );
}

/// Nobody has said done, and the first check is the only one that ran.
#[test]
fn the_coordinator_hears_what_is_true_when_only_the_first_check_ran() {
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
    assert_eq!(landings[1]["pieces"][0]["end"], "not_landed", "the setup");
    assert!(
        !told.contains("when you said done failed"),
        "nobody had said done yet; the landings before that turn: {} {}; the coordinator is told: {:?}",
        landings[0],
        landings[1],
        told[at..]
            .lines()
            .find(|line| line.contains("when you said done"))
    );
}

/// A piece waits to go back to its worker, and meanwhile the person cleans up Git's store, or Git
/// does that by itself after two weeks. The folder of the worker had the work, and that is held.
#[test]
fn a_piece_that_waits_for_its_worker_survives_a_clean_up_of_git() {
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
    let commit = nth(&folder, 2)["pieces"][0]["commit"]
        .as_str()
        .unwrap()
        .to_owned();
    git(&repo, &["gc", "-q", "--prune=now"]);
    release(&h, "You are @q,");
    let resume = Start::Resume(h.resume(&id_of(&folder)));
    let (exit, _) = Worker::start(resume, services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{commit}: {:?}", exit.problems);
    // Its folder had it next, so nothing else holds it any more. What is joined stays held, because
    // anybody can delete its branch.
    let joined = outcome_file(&folder)["result"]["commit"].clone();
    let refs = ["for-each-ref", "--format=%(objectname)", "refs/talaria/"];
    assert_eq!(git(&repo, &refs).trim(), joined);
}

/// The branch with the joined work is there for people, and they can delete it while the swarm works.
#[test]
fn joined_work_outlives_its_branch_and_the_run_leaves_nothing_behind() {
    #[derive(PartialEq)]
    enum Then {
        GoesOn,
        IsKilled,
        /// The version that began it held joined work by the branch alone.
        IsOlder,
    }
    for then in [Then::GoesOn, Then::IsKilled, Then::IsOlder] {
        let (h, request) = swarm(
            SRC,
            &[json!([one("p", "src/p"), held("q", "src/q")])],
            vec![
                ("You are @p,", Box::new(|f| put(f, "src/p"))),
                ("You are @q,", Box::new(|f| put(f, "src/q"))),
            ],
        );
        let repo = request.cwd.clone();
        let mut worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        wait_for(|| nth(&folder, 1)["pieces"][0]["end"] == "landed");
        let first = nth(&folder, 1);
        let branch = first["branch"].as_str().unwrap();
        let held = || {
            git(
                &repo,
                &["for-each-ref", "--format=%(refname)", "refs/talaria/"],
            )
        };
        let clean_up = || {
            git(&repo, &["branch", "-q", "-D", branch]);
            // While Git makes a folder for the next agent, that folder has no commit yet, and "gc"
            // refuses to run.
            wait_for(|| {
                let mut gc = std::process::Command::new("git");
                gc.arg("-C").arg(&repo).args(["gc", "-q", "--prune=now"]);
                gc.output().unwrap().status.success()
            });
        };
        if then == Then::IsOlder {
            git(&repo, &["update-ref", "-d", held().trim()]);
        } else {
            clean_up();
        }
        if then != Then::GoesOn {
            worker.kill();
            let resume = Start::Resume(h.resume(&id_of(&folder)));
            worker = Worker::start(resume, services(&h.wire, true));
        }
        if then == Then::IsOlder {
            wait_for(|| !held().is_empty());
            clean_up();
        }
        release(&h, "You are @q,");
        let (exit, _) = worker.finish();
        assert_eq!(exit.code, 0, "{:?}", exit.problems);
        let result = outcome_file(&folder)["result"].clone();
        let commit = result["commit"].as_str().unwrap();
        let at = result["branch"].as_str().unwrap();
        assert_eq!(git(&repo, &["rev-parse", at]).trim(), commit);
        let files = ["ls-tree", "-r", "--name-only", commit, "src/"];
        assert_eq!(git(&repo, &files), "src/p\nsrc/q\n");

        // Merged, the folders go although nothing in them is committed, and all else with them.
        git(&repo, &["merge", "-q", "--ff-only", at]);
        let removed = talaria_workflow::runner::worktrees::clean_up(&folder, false, false);
        for entry in removed.unwrap().entries {
            let action = talaria_workflow::worktree::CleanupAction::Removed;
            assert_eq!(entry.action, action, "{entry:?}");
        }
        let left = [
            "for-each-ref",
            "--format=%(refname)",
            "refs/talaria",
            "refs/heads/talaria",
        ];
        let left = git(&repo, &left);
        assert!(left.lines().all(|name| name.ends_with("-saved")), "{left}");
    }
}

/// The script goes on after the swarm could not join its work. What does a list of the runs say?
#[test]
fn a_check_that_ended_is_not_shown_as_running() {
    let (h, request) = swarm_harness(&format!(
        "try {{ return await {}; }} catch (e) {{ return await agent('hold on after', {{label: 'after'}}); }}",
        writing_swarm()
    ));
    let quick = "test -e src/p || exit 0; cd ../.. && mv checks old && ln -s old checks; exit 1";
    add_checks(&h, &json!({"quick": quick}));
    h.wire.answer(
        "Coordinator turn",
        &swarm_plan(json!([one("p", "src/p")]), false, ""),
    );
    h.wire
        .answer("You are @", r#"{"summary":"Changed.","not_done":[]}"#);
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
    fs::write(
        copy.join("journal.jsonl"),
        text.lines().map(old).collect::<String>(),
    )
    .unwrap();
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

/// The worker has no idea what to do about it, and says so. Who has the commit that the result names?
#[test]
fn a_branch_holds_the_work_that_the_result_names() {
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
    let holders = git(
        &repo,
        &["for-each-ref", "--format=%(refname)", "--contains", &work],
    );
    git(&repo, &["gc", "-q", "--prune=now"]);
    let mut show = std::process::Command::new("git");
    let show = show.arg("-C").arg(&repo).args(["cat-file", "-e", &work]);
    let is_there = show.status().unwrap().success();
    assert!(
        !holders.is_empty() && is_there,
        "the result says {piece}; branches that hold {work}: {holders:?}; there after a clean up: {is_there}"
    );
}

/// A Git command was killed together with the runner while it looked at the folder.
#[test]
fn a_build_goes_on_from_the_last_one_also_after_a_kill() {
    let mark = tempfile::tempdir().unwrap();
    let place = mark.path().display().to_string();
    let quick =
        format!("test -e src/p || exit 0; echo x >> {place}/runs; test -e {place}/go || sleep 100");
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
    assert_eq!(
        new,
        [true, false, false, false],
        "exit {}: whether each check after the kill built from nothing",
        exit.code
    );
}

/// The check spoiled what Git needs there. The next one is right all the same, and says why it took
/// so long.
#[test]
fn a_build_that_begins_from_nothing_again_says_why() {
    let ended = runs(checked(
        json!({"quick": "rm .git/index"}),
        &[json!([one("p", "src/p")])],
        vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
    ));
    let check = nth(&ended.folder, 2)["check"].clone();
    let note = check["note"].as_str().unwrap_or_default();
    assert!(
        note.starts_with("it builds from nothing, because its index cannot be used again"),
        "{check}"
    );
    assert_eq!(
        (&check["says"], &check["is_new"]),
        (&json!("passed"), &json!(true))
    );
}
