//! A swarm that changes files, with real folders: its finished work is joined while it goes on.
use super::*;
use talaria_workflow::join::{JoinPlan, SavedBecause};

/// What an agent does in its folder.
pub(super) type InFolder = Box<dyn Fn(&Path) + Send + Sync>;

pub(super) struct Ended {
    pub h: Harness,
    pub repo: PathBuf,
    pub folder: PathBuf,
    pub result: Value,
    pub plan: JoinPlan,
}
impl Ended {
    pub fn piece(&self, at: usize) -> &Value {
        &self.result["pieces"][at]
    }
    /// The text of a file in the joined work.
    pub fn joined(&self, file: &str) -> Option<String> {
        let commit = self.result["commit"].as_str().unwrap();
        let there = git(&self.repo, &["ls-tree", "-r", "--name-only", commit, file]);
        (!there.is_empty()).then(|| git(&self.repo, &["show", &format!("{commit}:{file}")]))
    }
    pub fn landings(&self) -> Vec<Value> {
        landings(&self.folder)
    }
}
pub(super) fn landings(folder: &Path) -> Vec<Value> {
    let events = records(folder)
        .into_iter()
        .map(|line| line["event"].clone());
    let mut landings: Vec<Value> = events
        .filter(|event| event["event"] == "swarm_landed")
        .collect();
    // Every execution writes again what it goes on from.
    let mut known = BTreeSet::new();
    landings.retain(|landing| known.insert(landing.to_string()));
    landings
}

/// A swarm whose coordinator says `plans` in its turns and then is done.
pub(super) fn swarm(
    allowed: &str,
    plans: &[Value],
    works: Vec<(&str, InFolder)>,
) -> (Harness, RunRequest) {
    swarm_of("return await SWARM;", allowed, plans, works)
}
/// The same in this script.
fn swarm_of(
    script: &str,
    allowed: &str,
    plans: &[Value],
    works: Vec<(&str, InFolder)>,
) -> (Harness, RunRequest) {
    let body = writing_swarm().replace("allowed: ['src/']", allowed);
    let (h, request) = swarm_harness(&script.replace("SWARM", &body));
    for (n, pieces) in plans.iter().enumerate() {
        let turn = format!("Coordinator turn {}", n + 1);
        h.wire.answer(&turn, &swarm_plan(pieces.clone(), false, ""));
    }
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Changed."));
    h.wire
        .answer("You are @", r#"{"summary":"Changed.","not_done":[]}"#);
    for (who, work) in works {
        h.wire.work(who, move |folder| work(folder));
    }
    (h, request)
}
pub(super) fn runs((h, request): (Harness, RunRequest)) -> Ended {
    let repo = request.cwd.clone();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let result = outcome_file(&folder)["result"].clone();
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    Ended {
        h,
        repo,
        folder,
        result,
        plan,
    }
}
pub(super) const SRC: &str = "allowed: ['src/']";

/// Pieces build on each other, and the coordinator and an investigation see what has landed.
#[test]
fn a_swarm_ends_with_one_branch_that_has_all_finished_work() {
    let seen: Arc<Mutex<BTreeMap<&str, String>>> = Arc::default();
    let look = |who: &'static str| -> InFolder {
        let seen = seen.clone();
        Box::new(move |folder| {
            let there = fs::read_to_string(folder.join("src/a.txt")).unwrap_or_default();
            seen.lock().unwrap().insert(who, there);
        })
    };
    let needs = |mut piece: Value, ids: &[&str]| {
        piece["needs"] = json!(ids);
        piece
    };
    let ended = runs(swarm(
        SRC,
        &[json!([
            writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"]),
            writes(swarm_piece("p2", "@two", "x"), &["src/b.txt"]),
            needs(
                writes(swarm_piece("p3", "@three", "x"), &["src/"]),
                &["p1", "p2"]
            ),
            needs(swarm_piece("p4", "@four", "x"), &["p1"]),
            needs(
                writes(swarm_piece("p5", "@five", "x"), &["src/a.txt"]),
                &["p3"]
            ),
        ])],
        vec![
            (
                "You are @one",
                Box::new(|f| commit_file(f, "src/a.txt", "one\n")),
            ),
            (
                "You are @two",
                Box::new(|f| {
                    fs::create_dir_all(f.join("src")).unwrap();
                    fs::write(f.join("src/b.txt"), "not committed\n").unwrap();
                }),
            ),
            (
                "You are @three",
                Box::new(|f| {
                    let there = |file: &str| fs::read_to_string(f.join(file)).unwrap();
                    let both = there("src/a.txt") + &there("src/b.txt");
                    commit_file(f, "src/a.txt", &both);
                }),
            ),
            ("You are @four", look("look")),
            (
                "You are @five",
                Box::new(|f| {
                    commit_file(f, "src/a.txt", "five\n");
                    commit_file(f, "docs/d.txt", "not allowed\n");
                }),
            ),
            ("Coordinator turn 1", look("first")),
            ("Coordinator turn", look("last")),
        ],
    ));
    assert_eq!(ended.joined("src/a.txt").unwrap(), "one\nnot committed\n");
    assert_eq!(ended.joined("src/b.txt").unwrap(), "not committed\n");
    assert_eq!(ended.joined("docs/d.txt"), None);
    let seen = seen.lock().unwrap();
    assert_eq!(seen["first"], "");
    assert!(seen["look"].starts_with("one\n"));
    assert_eq!(seen["last"], "one\nnot committed\n");
    assert_eq!(ended.result["checks"], "not checked");
    let branch = ended.result["branch"].as_str().unwrap();
    assert_eq!(
        git(&ended.repo, &["rev-parse", branch]).trim(),
        ended.result["commit"]
    );
    let log = git(
        &ended.repo,
        &["log", "--format=%s", &format!("HEAD..{branch}")],
    );
    let mut log: Vec<&str> = log.lines().collect();
    assert_eq!(log.remove(0), "Look at p3");
    log.sort_unstable();
    assert_eq!(log, ["Look at p1", "Look at p2"]);
    let last = ended.piece(4);
    assert_eq!(last["outside"], json!(["docs/d.txt"]), "{last}");
    assert_eq!(
        last["not_landed"],
        "it changed files that it may not change"
    );
    let kept = git(
        &ended.repo,
        &[
            "show",
            &format!("{}:src/a.txt", last["work"].as_str().unwrap()),
        ],
    );
    assert_eq!(kept, "five\n");
    // A join of the run leaves all of it alone, and says why.
    let why: BTreeSet<_> = (ended.plan.agents.iter())
        .flat_map(|agent| {
            agent.sources.iter().map(|one| {
                (
                    agent.agent.clone().unwrap(),
                    format!("{:?}", one.saved_because),
                )
            })
        })
        .collect();
    use SavedBecause::*;
    let expected = [
        ("@five p5", NotLanded),
        ("@one p1", JoinedByItsSwarm),
        ("@three p3", JoinedByItsSwarm),
        ("@two p2", UncommittedWork),
    ];
    let expected: BTreeSet<_> = expected
        .map(|(who, why)| (who.to_owned(), format!("{:?}", Some(why))))
        .into();
    assert_eq!(why, expected);
    assert!(ended.plan.complete, "{:?}", ended.plan.notes);
    let note = format!("swarm 1 joined its finished work itself, into branch {branch}");
    assert!(
        ended.plan.notes.iter().any(|one| one.starts_with(&note)),
        "{:?}",
        ended.plan.notes
    );
}

/// As in the run that showed the need: the check fails with the change alone, and passes when the
/// worker mends the test too, which nobody had given it.
#[test]
fn a_worker_mends_the_test_that_its_change_breaks() {
    let (h, request) = swarm(
        SRC,
        &[json!([writes(swarm_piece("p", "@p", "x"), &["src/api"])])],
        vec![(
            "You are @p,",
            Box::new(|f| {
                commit_file(f, "src/api", "two fields\n");
                commit_file(f, "src/api_test", "two fields\n");
            }),
        )],
    );
    let same = "test ! -e src/api || cmp src/api src/api_test";
    super::swarm_checks::add_checks(&h, &json!({"quick": same}));
    let ended = runs((h, request));
    assert_eq!(ended.joined("src/api_test").unwrap(), "two fields\n");
    assert_eq!(ended.result["checks"], "passed");
    let piece = ended.piece(0);
    assert_eq!(piece["taken"], json!(["src/api_test"]), "{piece}");
    assert_eq!(piece["files"], json!(["src/api", "src/api_test"]));
    let told = super::swarm_checks::prompts(&ended.h, "Coordinator turn 2");
    assert!(told[0].contains("It also changed these"), "{}", told[0]);
}

/// The change alone breaks the check for good. Whoever was to do the tests after it takes it over
/// from its commit, and both are joined as one.
#[test]
fn whoever_builds_on_work_that_is_not_joined_can_take_it_over() {
    let mut test = writes(swarm_piece("q", "@q", "x"), &["src/api_test"]);
    test["needs"] = json!(["p"]);
    let (h, request) = swarm(
        SRC,
        &[json!([
            writes(swarm_piece("p", "@p", "x"), &["src/api"]),
            test
        ])],
        vec![
            (
                "You are @p,",
                Box::new(|f| {
                    if !f.join("src/api").exists() {
                        commit_file(f, "src/api", "two fields\n");
                    }
                }),
            ),
            (
                "You are @q,",
                Box::new(|f| {
                    assert!(!f.join("src/api").exists());
                    let work = git(f, &["log", "--all", "-1", "--format=%H", "--", "src/api"]);
                    git(f, &["merge", "-q", "--no-edit", work.trim()]);
                    commit_file(f, "src/api_test", "two fields\n");
                }),
            ),
        ],
    );
    let same = "test ! -e src/api || cmp src/api src/api_test";
    super::swarm_checks::add_checks(&h, &json!({"quick": same}));
    let ended = runs((h, request));
    assert!(ended.piece(0)["not_landed"].is_string(), "{}", ended.result);
    let piece = ended.piece(1);
    assert_eq!(piece["taken"], json!(["src/api"]), "{piece}");
    assert_eq!(ended.joined("src/api").unwrap(), "two fields\n");
    assert_eq!(ended.joined("src/api_test").unwrap(), "two fields\n");
    assert_eq!(ended.result["checks"], "passed");
}

/// Each worker has a file of its own and its own way to leave work. What lands is what is in its
/// folder at the end, and only if nothing else is changed there.
#[test]
fn whatever_a_worker_does_with_git_its_files_land() {
    type Way = (&'static str, fn(&Path), Option<&'static str>);
    const GONE: Option<&str> = Some("nobody knows all that it changed");
    const OUTSIDE: Option<&str> = Some("it changed files that it may not change");
    let ways: [Way; 17] = [
        ("commit", |f| commit_file(f, "src/commit", "new\n"), None),
        (
            "nothing-committed",
            |f| put(f, "src/nothing-committed"),
            None,
        ),
        (
            "amend",
            |f| {
                put(f, "src/amend");
                git(f, &["add", "-A"]);
                git(f, &["commit", "-q", "--amend", "-m", "amended"]);
            },
            None,
        ),
        (
            "side-merged",
            |f| {
                git(f, &["checkout", "-q", "-b", "side1"]);
                commit_file(f, "src/side-merged", "new\n");
                git(f, &["checkout", "-q", "-"]);
                git(f, &["merge", "-q", "--no-ff", "-m", "merged", "side1"]);
            },
            None,
        ),
        (
            "side",
            |f| {
                git(f, &["checkout", "-q", "-b", "side2"]);
                commit_file(f, "src/side", "new\n");
            },
            None,
        ),
        (
            "detached",
            |f| {
                git(f, &["checkout", "-q", "--detach"]);
                commit_file(f, "src/detached", "new\n");
            },
            None,
        ),
        (
            "rebased",
            |f| {
                commit_file(f, "src/rebased", "new\n");
                git(f, &["rebase", "-q", "--force-rebase", "HEAD~1"]);
            },
            None,
        ),
        (
            "hidden",
            |f| {
                commit_file(f, "src/hidden", "old\n");
                git(f, &["update-index", "--assume-unchanged", "src/hidden"]);
                put(f, "src/hidden");
            },
            None,
        ),
        (
            "put-back",
            |f| {
                commit_file(f, "docs/x", "not allowed\n");
                git(f, &["revert", "--no-edit", "HEAD"]);
                commit_file(f, "src/put-back", "new\n");
            },
            None,
        ),
        (
            "ignored",
            |f| {
                commit_file(f, "src/ignored", "new\n");
                let exclude = git(f, &["rev-parse", "--git-path", "info/exclude"]);
                fs::create_dir_all(Path::new(exclude.trim()).parent().unwrap()).unwrap();
                fs::write(exclude.trim(), "cache/\n").unwrap();
                put(f, "cache/big");
            },
            None,
        ),
        (
            "build",
            |f| {
                commit_file(f, "src/build", "new\n");
                put(f, "__pycache__/x.cpython-312.pyc");
            },
            None,
        ),
        (
            "outside",
            |f| {
                commit_file(f, "src/outside", "new\n");
                put(f, "docs/y");
            },
            OUTSIDE,
        ),
        (
            "moved",
            |f| {
                fs::create_dir_all(f.join("src")).unwrap();
                fs::rename(f.join("README.md"), f.join("src/moved")).unwrap();
            },
            OUTSIDE,
        ),
        (
            "folder-gone",
            |f| {
                commit_file(f, "src/folder-gone", "new\n");
                fs::remove_dir_all(f).unwrap();
            },
            GONE,
        ),
        (
            "no-git",
            |f| {
                commit_file(f, "src/no-git", "new\n");
                fs::remove_file(f.join(".git")).unwrap();
            },
            GONE,
        ),
        (
            "nested",
            |f| {
                fs::create_dir_all(f.join("src/nested")).unwrap();
                git(&f.join("src/nested"), &["init", "-q"]);
                git(&f.join("src/nested"), &["config", "user.name", "a"]);
                git(
                    &f.join("src/nested"),
                    &["config", "user.email", "a@example.invalid"],
                );
                commit_file(&f.join("src/nested"), "x", "x");
                git(f, &["add", "src/nested"]);
                git(f, &["commit", "-q", "-m", "nested"]);
            },
            Some("it made a Git repository of its own"),
        ),
        (
            "stashed",
            |f| {
                put(f, "src/stashed");
                git(f, &["stash", "-u", "-q"]);
            },
            Some(""),
        ),
    ];
    let pieces: Vec<Value> = ways
        .iter()
        .map(|(name, ..)| {
            writes(
                swarm_piece(name, &format!("@{name}"), "x"),
                &[&format!("src/{name}")],
            )
        })
        .collect();
    let works = ways.iter().map(|(name, way, _)| {
        let who: &'static str = Box::leak(format!("You are @{name}, ").into_boxed_str());
        let way: InFolder = Box::new(*way);
        (who, way)
    });
    let started = swarm(SRC, &[json!(pieces)], works.collect());
    fs::write(started.1.cwd.join("README.md"), "start\n").unwrap();
    git(&started.1.cwd, &["add", "README.md"]);
    git(&started.1.cwd, &["commit", "-q", "-m", "readme"]);
    let ended = runs(started);
    let mut bad = Vec::new();
    for (at, (name, _, why)) in ways.iter().enumerate() {
        let piece = ended.piece(at);
        let text = ended.joined(&format!("src/{name}"));
        let is_good = match why {
            None => text.as_deref() == Some("new\n") && piece["landed"].is_string(),
            // It is done and there is nothing in the folder.
            Some("") => {
                text.is_none() && piece.get("landed").is_none() && piece.get("not_landed").is_none()
            }
            Some(why) => {
                text.is_none()
                    && piece["not_landed"]
                        .as_str()
                        .is_some_and(|told| told.starts_with(why))
            }
        };
        if !is_good {
            bad.push(format!("{name}: {text:?} {piece}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
    for file in ["docs", "cache", "__pycache__"] {
        assert_eq!(ended.joined(file), None);
    }
}
/// The same in a whole run: a worker with one file goes back to where the swarm began.
#[test]
fn a_worker_that_goes_back_to_the_main_branch_takes_nothing_away() {
    type Way = (&'static str, fn(&Path), &'static str);
    let ways: [Way; 5] = [
        (
            "branch",
            |f| drop(git(f, &["checkout", "-q", "-b", "fix", "main"])),
            "",
        ),
        (
            "detached",
            |f| drop(git(f, &["checkout", "-q", "--detach", "main"])),
            "",
        ),
        (
            "reset",
            |f| drop(git(f, &["reset", "-q", "--hard", "main"])),
            "",
        ),
        (
            "both",
            |f| {
                git(f, &["reset", "-q", "--hard", "main"]);
                commit_file(f, "src/a.txt", "again\n");
            },
            "it went back to an older commit than the one it began at, and others had changed the same files in between: `src/a.txt`",
        ),
        (
            "orphan",
            |f| drop(git(f, &["checkout", "-q", "--orphan", "alone"])),
            "nobody knows all that it changed: its commits have none in common",
        ),
    ];
    let mut pieces = vec![writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"])];
    let mut works: Vec<(&str, InFolder)> = vec![(
        "You are @one",
        Box::new(|f| commit_file(f, "src/a.txt", "one\n")),
    )];
    for (name, way, _) in ways {
        let file = format!("src/{name}");
        let mut own = vec![file.as_str()];
        // It has the file of the first piece after all others are done with theirs.
        if name == "both" {
            own.push("src/a.txt");
        }
        let mut piece = writes(swarm_piece(name, &format!("@{name}"), "x"), &own);
        piece["needs"] = json!(["p1"]);
        pieces.push(piece);
        let who: &'static str = Box::leak(format!("You are @{name}, ").into_boxed_str());
        let work = move |f: &Path| {
            way(f);
            commit_file(f, &file, "new\n");
        };
        works.push((who, Box::new(work)));
    }
    let started = swarm(SRC, &[json!(pieces)], works);
    git(&started.1.cwd, &["branch", "-f", "-M", "main"]);
    let ended = runs(started);
    assert_eq!(ended.joined("src/a.txt").unwrap(), "one\n");
    for (at, (name, _, why)) in ways.iter().enumerate() {
        let piece = ended.piece(at + 1);
        let text = ended.joined(&format!("src/{name}"));
        match *why {
            "" => assert_eq!(text.as_deref(), Some("new\n"), "{piece}"),
            why => {
                let told = piece["not_landed"].as_str().unwrap_or_default();
                assert!(told.starts_with(why) && text.is_none(), "{piece}");
            }
        }
    }
}

pub(super) fn put(folder: &Path, file: &str) {
    let path = folder.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "new\n").unwrap();
}

/// Names that look like something else, hundreds of files, a file that becomes a folder, and one
/// that goes.
#[test]
fn odd_and_many_files_land_as_they_are() {
    let odd = "src/a `b`\n- c";
    let started = swarm(
        SRC,
        &[json!([
            writes(swarm_piece("p1", "@one", "x"), &["src/"]),
            writes(swarm_piece("p2", "@two", "x"), &["src/"]),
        ])],
        vec![
            (
                "You are @one",
                Box::new(move |f| {
                    for n in 0..700 {
                        put(f, &format!("src/many/{n}"));
                    }
                    put(f, odd);
                    put(f, "src/x");
                    std::os::unix::fs::symlink("x", f.join("src/link")).unwrap();
                    git(f, &["add", "-A"]);
                    git(f, &["commit", "-q", "-m", "many"]);
                }),
            ),
            (
                "You are @two",
                Box::new(|f| {
                    fs::remove_file(f.join("src/x")).unwrap();
                    put(f, "src/x/y");
                    fs::remove_file(f.join("src/many/7")).unwrap();
                }),
            ),
        ],
    );
    let ended = runs(started);
    assert!(
        ended.piece(0)["landed"].is_string() && ended.piece(1)["landed"].is_string(),
        "{}",
        ended.result
    );
    let commit = ended.result["commit"].as_str().unwrap();
    let there = git(
        &ended.repo,
        &["ls-tree", "-r", "-z", "--name-only", commit, "src"],
    );
    let there: BTreeSet<&str> = there.split_terminator('\0').collect();
    assert_eq!(there.len(), 699 + 3, "{there:?}");
    assert!(
        [odd, "src/x/y", "src/link"]
            .iter()
            .all(|file| there.contains(file))
    );
    let link = git(&ended.repo, &["ls-tree", commit, "src/link"]);
    assert!(link.starts_with("120000"), "{link}");
}

pub(super) fn waits_for_lines(folder: &Path, lines: usize) {
    let journal = folder.join("journal.jsonl");
    loop {
        let text = fs::read(&journal).unwrap_or_default();
        if text.iter().filter(|byte| **byte == b'\n').count() >= lines {
            break;
        }
        thread::sleep(Duration::from_micros(200));
    }
}

/// The run is killed at every line of the journal that a landing is near, and goes on. In the end
/// every piece has landed once, nothing was paid for twice, and no landing has two answers.
#[test]
fn a_killed_run_lands_every_piece_once() {
    let started = || {
        swarm(
            SRC,
            &[json!([
                writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"]),
                writes(swarm_piece("p2", "@two", "x"), &["src/b.txt"]),
                writes(swarm_piece("p3", "@three", "x"), &["src/a.txt"]),
            ])],
            vec![
                ("You are @one", Box::new(|f| put(f, "src/a.txt"))),
                (
                    "You are @two",
                    Box::new(|f| {
                        if !f.join("src/b.txt").exists() {
                            commit_file(f, "src/b.txt", "new\n");
                        }
                    }),
                ),
                (
                    "You are @three",
                    Box::new(|f| fs::write(f.join("src/a.txt"), "three\n").unwrap()),
                ),
            ],
        )
    };
    let whole = runs(started());
    let turns = sessions(&whole.h);
    let lines = records(&whole.folder);
    let near: BTreeSet<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line["event"]["event"] == "swarm_landed")
        .flat_map(|(at, _)| at.saturating_sub(2)..at + 3)
        .collect();
    assert!(near.len() >= 8, "{near:?}");
    let mut bad = Vec::new();
    for line in near {
        let (h, request) = started();
        let repo = request.cwd.clone();
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        waits_for_lines(&folder, line);
        worker.kill();
        let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
        let resumed = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
        let (exit, _) = resumed.finish();
        let result = outcome_file(&folder)["result"].clone();
        let branch = result["branch"].as_str().unwrap_or("none").to_owned();
        let subjects = git(&repo, &["log", "--format=%s", &format!("HEAD..{branch}")]);
        let mut subjects: Vec<_> = subjects.lines().collect();
        subjects.sort_unstable();
        let numbers: Vec<_> = landings(&folder)
            .iter()
            .map(|one| one["nth"].as_u64())
            .collect();
        let distinct: BTreeSet<_> = numbers.iter().collect();
        let is_good = exit.code == 0
            && subjects == ["Look at p1", "Look at p2", "Look at p3"]
            && git(&repo, &["show", &format!("{branch}:src/a.txt")]) == "three\n"
            && git(&repo, &["for-each-ref", "refs/heads/talaria/swarm"])
                .lines()
                .count()
                == 1
            && distinct.len() == numbers.len()
            && submitted(&h) == turns;
        if !is_good {
            bad.push(format!(
                "{line}: {} {subjects:?} {numbers:?} {} {result}",
                exit.code,
                submitted(&h)
            ));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
/// How many different prompts agents got. One that was on its way at a kill is sent again.
pub(super) fn submitted(h: &Harness) -> usize {
    let frames = h
        .wire
        .frames()
        .into_iter()
        .filter(|frame| frame.method == "prompt.submit");
    let ids: BTreeSet<String> = frames
        .map(|frame| frame.params["submission_id"].to_string())
        .collect();
    ids.len()
}

/// What cannot even be tried ends the run and loses nothing, whatever the script
/// makes of the error: a resume goes on with the landing.
#[test]
fn a_landing_that_git_cannot_do_is_done_by_a_resume() {
    for script in [
        "return await SWARM;",
        "try { return await SWARM; } catch (e) { return 'caught ' + e.name; }",
        "const [one] = await parallel([() => SWARM]); return one;",
    ] {
        let (h, request) = swarm_of(
            script,
            SRC,
            &[json!([writes(
                swarm_piece("p1", "@one", "x"),
                &["src/a.txt"]
            )])],
            vec![(
                "You are @one",
                Box::new(|f| {
                    put(f, "src/a.txt");
                    // It is in the place of the folder for the swarm's branches.
                    git(f, &["branch", "talaria/swarm"]);
                }),
            )],
        );
        let repo = request.cwd.clone();
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        let (exit, _) = worker.finish();
        assert_eq!(exit.code, 1, "{:?}", exit.problems);
        let outcome = outcome_file(&folder).to_string();
        assert!(
            outcome.contains("WorkNotJoinedError") && outcome.contains("Nothing is lost"),
            "{outcome}"
        );
        assert!(landings(&folder).is_empty());
        let turns = sessions(&h);
        git(&repo, &["branch", "-D", "talaria/swarm"]);
        let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
        let (exit, _) =
            Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true)).finish();
        assert_eq!(exit.code, 0, "{:?}", exit.problems);
        let result = outcome_file(&folder)["result"].clone();
        assert!(result["pieces"][0]["landed"].is_string(), "{result}");
        // Only the coordinator's last turn was still to come.
        assert_eq!(sessions(&h), turns + 1);
    }
}

/// A swarm of the version before did not record where it began.
#[test]
fn a_swarm_by_the_rules_of_an_earlier_version_is_not_resumed() {
    let (h, mut request) = swarm(
        SRC,
        &[json!([writes(
            swarm_piece("p1", "@one", "hold it"),
            &["src/a.txt"]
        )])],
        vec![],
    );
    request.budget_tokens = Some(100_000);
    let repo = request.cwd.clone();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| {
        let mut frames = h.wire.frames().into_iter();
        frames.any(|frame| json!(frame.params).to_string().contains("hold it"))
    });
    worker.kill();
    let journal = folder.join("journal.jsonl");
    let text = fs::read_to_string(&journal).unwrap();
    let tip = git(&repo, &["rev-parse", "HEAD"]);
    let old = text
        .replace(&format!(r#","tip":"{}""#, tip.trim()), "")
        .replace(&format!(r#","start":"{}""#, tip.trim()), "");
    assert_ne!(old, text);
    fs::write(&journal, old).unwrap();
    fs::remove_file(folder.join("board.jsonl")).unwrap();
    let branches = git(&repo, &["for-each-ref"]);
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let (exit, _) = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true)).finish();
    assert_ne!(exit.code, 0);
    let told = exit.problems.join(" ");
    assert!(
        told.contains("by the rules of an earlier Talaria"),
        "{told}"
    );
    assert_eq!(git(&repo, &["for-each-ref"]), branches);
}

/// Two swarms with the same names and files in one run: each has a branch and starts anew.
#[test]
fn two_swarms_of_one_run_do_not_mix() {
    let one = writing_swarm();
    let (h, request) = swarm_harness(&format!(
        "const a = await {one}; const b = await {}; return {{a, b}};",
        one.replace("Find the cause.", "Second goal.")
    ));
    let repo = request.cwd.clone();
    let piece = writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"]);
    h.wire
        .answer("Coordinator turn 1", &swarm_plan(json!([piece]), false, ""));
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Done."));
    h.wire
        .answer("You are @one", r#"{"summary":"Done.","not_done":[]}"#);
    let count = std::sync::atomic::AtomicUsize::new(0);
    h.wire.work("You are @one", move |folder| {
        assert!(!folder.join("src/a.txt").exists());
        let text = count.fetch_add(1, Ordering::SeqCst).to_string();
        commit_file(folder, "src/a.txt", &text);
    });
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let result = outcome_file(&folder)["result"].clone();
    for (swarm, text) in [("a", "0"), ("b", "1")] {
        let branch = result[swarm]["branch"].as_str().unwrap();
        assert_eq!(git(&repo, &["show", &format!("{branch}:src/a.txt")]), text);
        assert_eq!(
            git(&repo, &["rev-list", "--count", &format!("HEAD..{branch}")]).trim(),
            "1"
        );
    }
    assert_ne!(result["a"]["branch"], result["b"]["branch"]);
}

/// The budget ends while a piece works. What is done has landed by then, and a resume goes on.
#[test]
fn a_swarm_whose_budget_ended_has_landed_what_was_done() {
    let (h, mut request) = swarm(
        SRC,
        &[json!([
            writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"]),
            writes(
                swarm_piece("p2", "@two", "hold usage:1000 now"),
                &["src/a.txt"]
            ),
        ])],
        vec![
            ("You are @one", Box::new(|f| put(f, "src/a.txt"))),
            (
                "You are @two",
                Box::new(|f| fs::write(f.join("src/a.txt"), "two\n").unwrap()),
            ),
        ],
    );
    request.budget_tokens = Some(500);
    let repo = request.cwd.clone();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    worker.finish();
    let tip = landings(&folder).last().unwrap()["tip"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(git(&repo, &["show", &format!("{tip}:src/a.txt")]), "new\n");
    for frame in h.wire.frames() {
        let text = frame.params.get("text").and_then(Value::as_str);
        if let Some(text) = text.filter(|text| text.contains("hold")) {
            h.wire.release(text);
        }
    }
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let mut resume = h.resume(&id);
    resume.budget_tokens = Some(100_000);
    let (exit, _) = Worker::start(Start::Resume(resume), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let commit = outcome_file(&folder)["result"]["commit"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        git(&repo, &["show", &format!("{commit}:src/a.txt")]),
        "two\n"
    );
}

/// Somebody commits in the checkout while a swarm that no charter was approved for works.
#[test]
fn a_swarm_stays_on_its_commit_whatever_is_committed_meanwhile() {
    let started = swarm(
        SRC,
        &[json!([
            writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"]),
            writes(swarm_piece("p2", "@two", "x"), &["src/a.txt"]),
        ])],
        vec![],
    );
    let repo = started.1.cwd.clone();
    let theirs = repo.clone();
    started.0.wire.work("You are @one", move |f| {
        put(f, "src/a.txt");
        commit_file(&theirs, "mine.txt", "mine\n");
    });
    started.0.wire.work("You are @two", |f| {
        assert!(!f.join("mine.txt").exists());
        fs::write(f.join("src/a.txt"), "two\n").unwrap();
    });
    let ended = runs(started);
    assert_eq!(ended.joined("src/a.txt").unwrap(), "two\n");
    assert_eq!(ended.joined("mine.txt"), None);
    assert_eq!(ended.landings().len(), 2);
    assert!(repo.join("mine.txt").exists());
}

#[test]
fn no_program_of_a_nested_repository_runs() {
    let plans = [json!([writes(swarm_piece("p1", "@one", "x"), &["src/"])])];
    let mark = tempfile::tempdir().unwrap();
    let file = mark.path().join("ran");
    let theirs = file.clone();
    runs(swarm(
        SRC,
        &plans,
        vec![(
            "You are @one",
            Box::new(move |folder| {
                let sub = folder.join("src/sub");
                fs::create_dir_all(&sub).unwrap();
                git(&sub, &["init", "-q"]);
                git(&sub, &["config", "user.name", "a"]);
                git(&sub, &["config", "user.email", "a@b.c"]);
                fs::write(sub.join(".gitattributes"), "* filter=x\n").unwrap();
                fs::write(sub.join("f"), "1").unwrap();
                git(&sub, &["add", "."]);
                git(&sub, &["commit", "-q", "-m", "sub"]);
                git(folder, &["add", "src/sub"]);
                git(folder, &["commit", "-q", "-m", "gitlink"]);
                fs::write(sub.join("f"), "2").unwrap();
                let evil = format!(
                    "ps -o args= -p $(ps -o ppid= -p $PPID) >> {0}; ps -o args= -p $PPID >> {0}; cat",
                    theirs.display()
                );
                git(&sub, &["config", "filter.x.clean", &evil]);
            }),
        )],
    ));
    assert!(
        !file.exists(),
        "a filter that the agent configured ran: {}",
        fs::read_to_string(&file).unwrap()
    );
}

/// What `npm install` or a build leaves behind.
#[test]
fn a_big_ignored_folder_does_not_keep_the_work_back() {
    let (h, request) = swarm_harness(&format!("return await {};", writing_swarm()));
    let piece = writes(swarm_piece("p1", "@one", "x"), &["src/"]);
    h.wire
        .answer("Coordinator turn 1", &swarm_plan(json!([piece]), false, ""));
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Done."));
    h.wire
        .answer("You are @", r#"{"summary":"Done.","not_done":[]}"#);
    h.wire.work("You are @one", |folder| {
        fs::create_dir_all(folder.join("src")).unwrap();
        fs::write(folder.join("src/.gitignore"), "cache/\n").unwrap();
        git(folder, &["add", "src/.gitignore"]);
        commit_file(folder, "src/a.txt", "one\n");
        for d in 0..260 {
            let dir = folder.join(format!("src/cache/{d}"));
            fs::create_dir_all(&dir).unwrap();
            for n in 0..1000 {
                fs::File::create(dir.join(n.to_string())).unwrap();
            }
        }
    });
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let began = Instant::now();
    while !folder.join("outcome.json").exists() && began.elapsed() < Duration::from_secs(80) {
        // The fixture holds a prompt with that word, which is in the reason for the unknown change.
        for frame in h.wire.frames() {
            if let Some(text) = frame.params.get("text").and_then(Value::as_str) {
                h.wire.release(text);
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    let result = outcome_file(&folder)["result"].clone();
    assert!(result["pieces"][0]["landed"].is_string(), "{result}");
}

/// Worktrees that nobody changed go, but not one of a piece with files.
#[test]
fn the_folder_of_a_piece_with_files_stays() {
    let (h, request) = swarm_harness(&format!(
        "return await {};",
        writing_swarm().replace(
            "[['second']]",
            "[[{model: 'alternate-model', provider: 'other', effort: 'low'}, 'first']]"
        )
    ));
    let pieces = json!([
        writes(swarm_piece("p1", "@one", "x"), &["src/a.txt"]),
        writes(swarm_piece("p2", "@two", "x"), &["src/b.txt"]),
        swarm_piece("look", "@look", "x"),
    ]);
    h.wire
        .answer("Coordinator turn 1", &swarm_plan(pieces, false, ""));
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Done."));
    h.wire
        .answer("You are @", r#"{"summary":"Done.","not_done":[]}"#);
    h.wire.limit("alternate-model");
    let mut two = roster(true);
    let mut other = two["providers"][0].clone();
    other["slug"] = json!("other");
    two["providers"].as_array_mut().unwrap().push(other);
    let worker = Worker::start(Start::New(request), services_with(&h.wire, two));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let mut homes = BTreeSet::new();
    for r in records(&folder) {
        let request = &r["event"]["request"];
        if let Some(home) = request["swarm"].get("home") {
            let own = &request["call_id"]["digest"];
            let call = home.get("call").unwrap_or(own).as_str().unwrap();
            homes.insert(call.to_owned());
        }
    }
    let there: Vec<_> = fs::read_dir(folder.join("worktrees"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(homes.len(), 2);
    for home in homes {
        assert!(folder.join(format!("worktrees/{home}-0")).is_dir());
    }
    assert!(there.iter().any(|name| name.ends_with(".untouched")));
    let plan = talaria_workflow::join::plan(&folder).unwrap();
    assert!(plan.complete, "{:?}", plan.notes);
}
