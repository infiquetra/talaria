//! The checks of a swarm, as commands that really run on its joined work.
use super::{
    swarm_landing::{Ended, InFolder, SRC, landings, put, runs, submitted, swarm, waits_for_lines},
    *,
};

/// The swarm of [`swarm`] with these checks.
pub(super) fn checked(
    checks: Value,
    plans: &[Value],
    works: Vec<(&str, InFolder)>,
) -> (Harness, RunRequest) {
    let (h, request) = swarm(SRC, plans, works);
    add_checks(&h, &checks);
    (h, request)
}
pub(super) fn add_checks(h: &Harness, checks: &Value) {
    let body = writing_swarm();
    let at = body.rfind("})").expect("the options end like that");
    let body = format!(
        "{}, verifier: {{checks: {checks}}}{}",
        &body[..at],
        &body[at..]
    );
    let script = h.root.join("root.js");
    let text = fs::read_to_string(&script).unwrap();
    assert!(text.contains(&writing_swarm()));
    fs::write(&script, text.replace(&writing_swarm(), &body)).unwrap();
}
pub(super) fn one(id: &str, file: &str) -> Value {
    writes(swarm_piece(id, &format!("@{id}"), "x"), &[file])
}
/// What the check of each landing said, with how often it ran.
fn said(ended: &Ended) -> Vec<(String, u64)> {
    let landings = ended.landings().into_iter();
    let checks = landings.filter_map(|landing| landing.get("check").cloned());
    checks
        .map(|check| {
            (
                check["says"].as_str().unwrap().into(),
                check["runs"].as_u64().unwrap(),
            )
        })
        .collect()
}
pub(super) fn prompts(h: &Harness, who: &str) -> Vec<String> {
    let frames = h.wire.frames().into_iter();
    let texts = frames.filter_map(|frame| Some(frame.params.get("text")?.as_str()?.to_owned()));
    texts.filter(|text| text.contains(who)).collect()
}

/// A person approves these commands. One that cannot run stops the swarm before anybody is paid.
#[test]
fn a_check_that_cannot_run_starts_no_agent() {
    let (h, request) = checked(json!({"quick": "no-such-program --all"}), &[], vec![]);
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 5, "{:?}", exit.problems);
    assert_eq!(sessions(&h), 0);
    let reason = outcome_file(&folder)["result"]["reason"].to_string();
    assert!(
        reason.contains("could not find or run a command (exit code 127)"),
        "{reason}"
    );
    assert!(reason.contains("No agent was started"), "{reason}");
}

/// The work with which the check fails goes back to its worker, with the joined project, its own
/// work and the words of the check. What it mends lands as one commit.
#[test]
fn work_that_breaks_the_check_goes_back_to_its_worker_once() {
    let quick = "if test -e src/bad; then echo 'src/bad is there'; exit 3; fi";
    let ended = runs(checked(
        json!({"quick": quick}),
        &[json!([
            one("good", "src/good"),
            writes(swarm_piece("p", "@p", "x"), &["src/p", "src/bad"])
        ])],
        vec![
            ("You are @good", Box::new(|f| put(f, "src/good"))),
            (
                "You are @p,",
                Box::new(|f| {
                    if f.join("src/bad").exists() {
                        assert_eq!(fs::read_to_string(f.join("src/p")).unwrap(), "new\n");
                        fs::remove_file(f.join("src/bad")).unwrap();
                    } else {
                        put(f, "src/p");
                        put(f, "src/bad");
                    }
                }),
            ),
        ],
    ));
    assert_eq!(ended.result["checks"], "passed");
    assert_eq!(ended.joined("src/bad"), None);
    assert_eq!(ended.joined("src/p").unwrap(), "new\n");
    assert_eq!(ended.joined("src/good").unwrap(), "new\n");
    assert!(ended.piece(1)["landed"].is_string(), "{}", ended.result);
    let range = format!("HEAD..{}", ended.result["branch"].as_str().unwrap());
    let log = git(&ended.repo, &["log", "--format=%s", &range]);
    assert_eq!(log.lines().count(), 2, "{log}");
    let coordinator = prompts(&ended.h, "Coordinator turn 1.").remove(0);
    let rule = "put a change and what it breaks elsewhere, such as the tests that use what it changes, in one piece";
    assert!(coordinator.contains(rule), "{coordinator}");
    let briefs = prompts(&ended.h, "You are @p,");
    assert_eq!(briefs.len(), 2);
    for part in [
        quick,
        "exit code 3",
        "> src/bad is there",
        "You did this piece before",
    ] {
        assert!(
            !briefs[0].contains(part) && briefs[1].contains(part),
            "{part}: {}",
            briefs[1]
        );
    }
    let started = records(&ended.folder)
        .into_iter()
        .filter(|line| line["event"]["event"] == "agent_started");
    let labels: Vec<_> = started
        .map(|line| line["event"]["request"]["label"].to_string())
        .collect();
    assert!(
        labels.contains(&"\"@p p (try 2)\"".to_owned()),
        "{labels:?}"
    );
}

/// After the second failure the coordinator hears of it, and the rest is joined all the same.
#[test]
fn a_piece_that_breaks_the_check_twice_is_handed_to_the_coordinator() {
    let ended = runs(checked(
        json!({"quick": "! test -e src/bad"}),
        &[json!([one("p", "src/bad"), one("q", "src/q")])],
        vec![
            ("You are @p,", Box::new(|f| put(f, "src/bad"))),
            ("You are @q,", Box::new(|f| put(f, "src/q"))),
        ],
    ));
    let piece = ended.piece(0);
    let why = "the check passes without it and fails with it, after 2 tries";
    assert_eq!(piece["not_landed"], why, "{piece}");
    assert_eq!(
        git(
            &ended.repo,
            &[
                "show",
                &format!("{}:src/bad", piece["work"].as_str().unwrap())
            ]
        ),
        "new\n"
    );
    assert_eq!(ended.joined("src/bad"), None);
    assert_eq!(ended.joined("src/q").unwrap(), "new\n");
    assert_eq!(ended.result["checks"], "passed");
    let told = prompts(&ended.h, "Coordinator turn").pop().unwrap();
    assert!(
        told.contains(why) && told.contains("Cut the work in another way"),
        "{told}"
    );
}

/// Nobody is to blame for what failed before, and the swarm can mend it.
#[test]
fn a_check_that_fails_from_the_start_blames_nobody() {
    let (h, request) = checked(
        json!({"quick": "test -e src/mended"}),
        &[json!([one("p", "src/p")]), json!([one("q", "src/mended")])],
        vec![
            ("You are @p,", Box::new(|f| put(f, "src/p"))),
            ("You are @q,", Box::new(|f| put(f, "src/mended"))),
        ],
    );
    let repo = request.cwd.clone();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, events) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    // The person hears of it before anybody is paid.
    let place = |part: &str| {
        let found = events
            .iter()
            .position(|event| event.to_string().contains(part));
        found.unwrap_or_else(|| panic!("{part}: {events:#?}"))
    };
    assert!(place("fails already on the commit") < place("coordinator #1"));
    assert!(prompts(&h, "Coordinator turn 1.")[0].contains("red from the start"));
    let result = outcome_file(&folder)["result"].clone();
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    let ended = Ended {
        h,
        repo,
        folder,
        result,
        plan,
    };
    assert!(ended.piece(0)["landed"].is_string() && ended.piece(1)["landed"].is_string());
    // On its own, with and without `p`, and with `q`. The answer then needs no other run.
    let expected = [("failed", 1), ("failed", 2), ("passed", 1)];
    assert_eq!(
        said(&ended),
        expected.map(|(says, runs)| (says.to_owned(), runs))
    );
    assert_eq!(ended.result["checks"], "passed");
}

/// A check that goes both ways on the same files says nothing about anybody's work.
#[test]
fn a_check_that_changes_its_mind_moves_nothing_back() {
    let count = tempfile::tempdir().unwrap();
    let place = count.path().join("count").display().to_string();
    // It passes at the start and fails in the folder that stays. In a new one it goes both ways.
    let quick = format!(
        "echo x >> '{place}'; case $(wc -l < '{place}' | tr -d ' ') in 2|3|5|7) false;; esac"
    );
    let (h, request) = checked(
        json!({"quick": quick}),
        &[json!([one("p", "src/p")])],
        vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
    );
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let _ = worker.finish();
    let landing = landings(&folder)
        .into_iter()
        .find(|landing| landing["nth"] == 2)
        .unwrap();
    assert_eq!(landing["pieces"][0]["end"], "landed", "{landing}");
    assert_eq!(landing["check"]["says"], "nothing", "{landing}");
    let turns = prompts(&h, "You are @p,").len();
    assert_eq!(turns, 1);
}

/// The coordinator says done, the last check fails, and the swarm goes on until it passes.
#[test]
fn the_swarm_is_done_only_when_the_last_check_passes() {
    let (h, request) = swarm_harness(&format!("return await {};", writing_swarm()));
    add_checks(&h, &json!({"all": "cat src/a; grep -q right src/a"}));
    h.wire.work("You are @wrong,", |f| put(f, "src/a"));
    h.wire.work("You are @right,", |f| {
        fs::write(f.join("src/a"), "right\n").unwrap()
    });
    h.wire
        .answer("You are @", r#"{"summary":"Changed.","not_done":[]}"#);
    let done = swarm_plan(json!([]), true, "Changed.");
    for (turn, says) in [
        (1, swarm_plan(json!([one("wrong", "src/a")]), false, "")),
        (2, done.clone()),
        (3, swarm_plan(json!([one("right", "src/a")]), false, "")),
        (4, done),
    ] {
        h.wire.answer(&format!("Coordinator turn {turn}."), &says);
    }
    let ended = runs((h, request));
    assert_eq!(ended.result["status"], "done", "{}", ended.result);
    assert_eq!(ended.result["checks"], "passed");
    let told = prompts(&ended.h, "Coordinator turn 3.").pop().unwrap();
    for part in [
        "the last check failed",
        "grep -q right src/a",
        "> new",
        "Joined since it passed last, or since the start: wrong.",
    ] {
        assert!(told.contains(part), "{part}: {told}");
    }
    assert_eq!(
        said(&ended),
        // The first one ran before anybody was paid.
        ["failed", "failed", "passed"].map(|says| (says.to_owned(), 1))
    );
}

/// The quick check keeps its folder, with what Git ignores. Everything else there is as committed,
/// whatever the check does to it.
#[test]
fn a_build_goes_on_from_the_last_one_and_nothing_else_stays() {
    // Each run says what it found, spoils that, and leaves a build.
    let quick = "ls -A . src cache 2>/dev/null | sort | tr '\\n' ' '; cat src/a 2>/dev/null; \
        mkdir -p cache src; echo built >> cache/build; echo spoiled > src/a; echo new > src/new; \
        git update-index --assume-unchanged src/a 2>/dev/null; git checkout -q -b mine 2>/dev/null; true";
    let (h, request) = checked(
        json!({"quick": quick}),
        &[json!([one("p", "src/a")]), json!([one("q", "src/b")])],
        vec![
            ("You are @p,", Box::new(|f| put(f, "src/a"))),
            ("You are @q,", Box::new(|f| put(f, "src/b"))),
        ],
    );
    let repo = request.cwd.clone();
    commit_file(&repo, ".gitignore", "cache/\n");
    let ended = runs((h, request));
    let log =
        |nth: u32| fs::read_to_string(ended.folder.join(format!("checks/1-{nth}-1.log"))).unwrap();
    assert!(!log(1).contains("build"), "{}", log(1));
    for nth in [2, 3] {
        assert!(
            log(nth).contains("build") && log(nth).ends_with("new\n"),
            "{nth}: {}",
            log(nth)
        );
        assert!(!log(nth).contains("spoiled"), "{nth}: {}", log(nth));
        assert!(
            !log(nth).split_whitespace().any(|name| name == "new")
                || log(nth).matches("new").count() == 1,
            "{}",
            log(nth)
        );
    }
    // The check has a repository of its own, so its branch is not among those of the project.
    assert_eq!(git(&repo, &["branch", "--list", "mine"]), "");
}

/// Whoever stops the run stops the check with all that it started.
#[test]
fn a_killed_run_leaves_no_check_and_a_resume_checks_again() {
    let mark = tempfile::tempdir().unwrap();
    let place = mark.path().display().to_string();
    // It hangs the first time that it sees the work of `p`.
    let quick = format!(
        "test -e src/p || exit 0; echo $$ >> '{place}/runs'; test -e '{place}/go' || sleep 600"
    );
    let (h, request) = checked(
        json!({"quick": quick}),
        &[json!([one("p", "src/p")])],
        vec![("You are @p,", Box::new(|f| put(f, "src/p")))],
    );
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let begun = || fs::read_to_string(mark.path().join("runs")).unwrap_or_default();
    wait_for(|| begun().ends_with('\n'));
    let at_work = |text: &str| {
        let is_there = |id: &str| Path::new(&format!("/proc/{id}")).exists();
        text.split_whitespace().any(is_there)
    };
    // What a list of the runs says of it.
    let summary = talaria_workflow::runner::runs::summarize_run(&folder);
    assert!(
        summary.at().starts_with("running the check `test -e src/p"),
        "{}",
        summary.at()
    );
    worker.kill();
    assert!(!cfg!(target_os = "linux") || !at_work(&begun()));
    fs::write(mark.path().join("go"), "").unwrap();
    let turns = submitted(&h);
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let (exit, _) = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let result = outcome_file(&folder)["result"].clone();
    assert!(
        result["pieces"][0]["landed"].is_string() && result["checks"] == "passed",
        "{result}"
    );
    assert_eq!(begun().lines().count(), 2);
    assert_eq!(submitted(&h), turns + 1);
}

/// Killed at every line around the checks, the run comes to the same: the first piece breaks the
/// check with both tries of the weaker model, and the stronger one mends it.
#[test]
fn a_run_with_checks_can_be_killed_anywhere() {
    let started = || {
        let (h, request) = checked(
            json!({"quick": "! test -e src/bad", "all": "test -e src/p"}),
            &[json!([
                writes(
                    swarm_piece("p", "@p", "x"),
                    &["src/p", "src/bad", "src/again"]
                ),
                one("q", "src/q")
            ])],
            vec![
                (
                    "You are @p,",
                    Box::new(|f| {
                        // Its earlier work is part of the commit that a try begins at. A prompt can
                        // be sent again after a kill, so what it did does not tell.
                        let begun = git(f, &["ls-tree", "--name-only", "HEAD", "src/"]);
                        put(f, "src/p");
                        if begun.contains("src/again") {
                            fs::remove_file(f.join("src/bad")).unwrap_or_default();
                            fs::remove_file(f.join("src/again")).unwrap_or_default();
                        } else if begun.contains("src/bad") {
                            put(f, "src/again");
                        } else {
                            put(f, "src/bad");
                        }
                    }),
                ),
                ("You are @q,", Box::new(|f| put(f, "src/q"))),
            ],
        );
        let script = h.root.join("root.js");
        let text = fs::read_to_string(&script).unwrap();
        let steps = text.replace("ladder: [['second']]", "ladder: [['second'], ['first']]");
        assert_ne!(steps, text);
        fs::write(&script, steps).unwrap();
        (h, request)
    };
    let whole = runs(started());
    assert_eq!(whole.piece(0)["step"], 2, "{}", whole.result);
    let lines = records(&whole.folder).len();
    let mut bad = Vec::new();
    for line in (3..lines).step_by(6) {
        let (h, request) = started();
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        waits_for_lines(&folder, line);
        worker.kill();
        let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
        let (exit, _) =
            Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true)).finish();
        let result = outcome_file(&folder)["result"].clone();
        let is_good = exit.code == 0 && result["checks"] == "passed" && result["status"] == "done";
        let is_good = is_good && result["pieces"][0]["step"] == 2;
        if !is_good {
            bad.push(format!(
                "{line}: {} {result} {:?}",
                exit.code, exit.problems
            ));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
