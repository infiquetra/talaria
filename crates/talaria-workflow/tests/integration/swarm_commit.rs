//! A swarm whose charter was approved works on one commit, whatever is committed meanwhile.
use super::*;

fn head(folder: &Path) -> String {
    git(folder, &["rev-parse", "HEAD"]).trim().to_owned()
}
fn commit(repo: &Path, name: &str) -> String {
    fs::write(repo.join(name), name).unwrap();
    git(repo, &["add", name]);
    git(repo, &["commit", "-q", "-m", name]);
    head(repo)
}
fn commit_in(folder: &Path) -> Value {
    let manifest = RunDir::open(folder).unwrap().manifest().clone();
    manifest.approval_policy["charter"]["commit"].clone()
}
/// Keep another commit in the run's record, or none, as in a run of an older version.
fn record(folder: &Path, commit: Option<&str>) {
    let path = folder.join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let charter = manifest["approval_policy"]["charter"]
        .as_object_mut()
        .unwrap();
    charter.remove("commit").unwrap();
    if let Some(commit) = commit {
        charter.insert("commit".into(), commit.into());
    }
    fs::write(&path, manifest.to_string()).unwrap();
}

/// What each agent has checked out when it begins, in order. Somebody commits in the checkout
/// while the first turn and the first worker are at work.
fn begins(h: &Harness, repo: &Path) -> Arc<Mutex<Vec<(&'static str, String)>>> {
    let begun = Arc::new(Mutex::new(Vec::new()));
    for (who, commits) in [
        ("Coordinator turn 1", true),
        ("Coordinator turn 2", false),
        ("Coordinator turn 3", false),
        ("You are @one", true),
        ("You are @two", false),
    ] {
        let (begun, repo) = (begun.clone(), repo.to_owned());
        h.wire.work(who, move |folder| {
            let mut begun = begun.lock().unwrap();
            // A resume can send the prompt once more that was on its way when the run was killed.
            if begun.iter().any(|(other, _)| *other == who) {
                return;
            }
            begun.push((who, head(folder)));
            if commits {
                commit(&repo, &who[who.len() - 3..]);
            }
        });
    }
    begun
}

#[test]
fn a_commit_after_the_approval_starts_nothing() {
    let (h, mut request) = swarm_harness("return 'unused';");
    let repo = request.cwd.clone();
    let approved = head(&repo);
    let now = commit(&repo, "after");
    request.approved_charter = Some(Box::new(approved_charter(&h)));
    request.approved_commit = Some(approved.clone());
    let (exit, _) = Worker::start(Start::New(request), services(&h.wire, true)).finish();
    assert_eq!(exit.code, 2);
    let told = format!(
        "the charter was approved for commit {}, and {} is at {} now. Nothing was started. Look at the charter again to approve the commit that is there now, or go back to the approved one",
        &approved[..12],
        repo.display(),
        &now[..12]
    );
    assert_eq!(exit.problems.last(), Some(&told));
    assert!(h.wire.frames().is_empty());
    assert!(!h.runs.exists());
}

#[test]
fn a_folder_without_a_commit_starts_nothing() {
    let (h, _) = swarm_harness("return 'unused';");
    let folder = h.root.canonicalize().unwrap().join("no-commit");
    fs::create_dir(&folder).unwrap();
    for (init, why) in [
        (false, " fatal: not a git repository"),
        (true, " Make one first"),
    ] {
        if init {
            git(&folder, &["init", "-q"]);
        }
        let request = RunRequest {
            cwd: folder.clone(),
            approved_charter: Some(Box::new(approved_charter(&h))),
            ..h.request()
        };
        let (exit, _) = Worker::start(Start::New(request), services(&h.wire, true)).finish();
        assert_eq!(exit.code, 2);
        let told = exit.problems.last().unwrap();
        let start = format!(
            "a swarm works on a commit, and {} has none. Nothing was started.{why}",
            folder.display()
        );
        assert!(told.starts_with(&start), "{told}");
        assert!(h.wire.frames().is_empty());
        assert!(!h.runs.exists());
    }
}

/// Somebody commits in this checkout while the gateway answers.
struct SlowGateway(PathBuf);
impl ConfigSource for SlowGateway {
    fn effective(&self, _profile: &str) -> BoxFuture<'static, Result<Value, String>> {
        commit(&self.0, "meanwhile");
        Box::pin(async { Ok(json!({})) })
    }
}

#[test]
fn a_commit_while_the_gateway_is_asked_changes_nothing() {
    let (h, mut request) = swarm_harness("return 'unused';");
    let repo = request.cwd.clone();
    let start = head(&repo);
    let begun = begins(&h, &repo);
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    request.approved_charter = Some(Box::new(approved_charter(&h)));
    request.approved_commit = Some(start.clone());
    request.budget_tokens = None;
    let services = services(&h.wire, true).with_config(Arc::new(SlowGateway(repo.clone())));
    let (exit, _) = Worker::start(Start::New(request), services).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(*begun.lock().unwrap(), [("Coordinator turn 1", start)]);
    assert!(repo.join("meanwhile").exists());
}

/// The approved commit and the one that is there at the start are kept alike.
#[test]
fn every_agent_works_on_the_commit_of_the_start_also_after_a_kill() {
    for is_approved in [true, false] {
        let (h, mut request) = swarm_harness("return 'unused';");
        let repo = request.cwd.clone();
        let start = head(&repo);
        request.approved_commit = is_approved.then(|| start.clone());
        let begun = begins(&h, &repo);
        let (folder, run) = killed_charter_run(&h, request);
        assert_eq!(commit_in(&folder), json!(start));
        let resume = Worker::start(Start::Resume(h.resume(&run)), services(&h.wire, true));
        let (exit, _) = resume.finish();
        assert_eq!(exit.code, 0, "{:?}", exit.problems);
        let order = [
            "Coordinator turn 1",
            "You are @one",
            "Coordinator turn 2",
            "You are @two",
            "Coordinator turn 3",
        ];
        let begun = begun.lock().unwrap();
        assert_eq!(*begun, order.map(|who| (who, start.clone())));
        assert_ne!(head(&repo), start);
    }
}

/// A run of an older version has no commit in its record. It goes on as it began.
#[test]
fn a_run_without_a_recorded_commit_takes_the_one_that_is_there() {
    let (h, request) = swarm_harness("return 'unused';");
    let repo = request.cwd.clone();
    let begun = begins(&h, &repo);
    let (folder, run) = killed_charter_run(&h, request);
    record(&folder, None);
    let resume = Worker::start(Start::Resume(h.resume(&run)), services(&h.wire, true));
    let (exit, _) = resume.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let now = head(&repo);
    let begun = begun.lock().unwrap();
    let later = [
        ("Coordinator turn 2", now.clone()),
        ("You are @two", now.clone()),
        ("Coordinator turn 3", now),
    ];
    assert_eq!(begun[2..], later);
}

#[test]
fn no_agent_starts_from_another_commit_when_the_recorded_one_is_gone() {
    let (h, request) = swarm_harness("return 'unused';");
    let repo = request.cwd.clone();
    let begun = begins(&h, &repo);
    let (folder, run) = killed_charter_run(&h, request);
    let gone = "e".repeat(40);
    record(&folder, Some(&gone));
    let resume = Worker::start(Start::Resume(h.resume(&run)), services(&h.wire, true));
    let (exit, _) = resume.finish();
    assert_ne!(exit.code, 0);
    assert_eq!(begun.lock().unwrap().len(), 2, "nobody began after that");
    let told = format!("this run works on commit {gone}, and {}", repo.display());
    let outcome = outcome_file(&folder);
    assert!(outcome.to_string().contains(&told), "{outcome:#}");
}

/// The first piece starts from the approved commit, and the others from that with the joined work of
/// the first. What somebody commits meanwhile counts as the change of neither.
#[test]
fn a_swarm_that_changes_files_stays_on_the_commit_of_the_start() {
    let (h, mut request) = swarm_harness("return 'unused';");
    let repo = request.cwd.clone();
    let start = head(&repo);
    let mut charter = approved_charter(&h);
    charter.charter.files = Some(talaria_workflow::swarm::files::Files {
        allowed: vec!["src/".into()],
        off_limits: Vec::new(),
    });
    request.approved_charter = Some(Box::new(charter));
    request.approved_commit = Some(start.clone());
    request.budget_tokens = None;
    let later = json!([
        writes(swarm_piece("p2", "@two", "elsewhere"), &["src/b.txt"]),
        writes(swarm_piece("p3", "@three", "go on"), &["src/a.txt"]),
    ]);
    let first = json!([writes(swarm_piece("p1", "@one", "begin"), &["src/a.txt"])]);
    for (turn, plan) in [
        ("Coordinator turn 1", swarm_plan(first, false, "")),
        ("Coordinator turn 2", swarm_plan(later, false, "")),
        ("Coordinator turn", swarm_plan(json!([]), true, "Changed.")),
    ] {
        h.wire.answer(turn, &plan);
    }
    h.wire
        .answer("You are @", r#"{"summary":"Changed.","not_done":[]}"#);
    let begun = Arc::new(Mutex::new(BTreeMap::new()));
    for (who, file) in [
        ("You are @one", "src/a.txt"),
        ("You are @two", "src/b.txt"),
        ("You are @three", "src/a.txt"),
    ] {
        let (begun, repo) = (begun.clone(), repo.clone());
        h.wire.work(who, move |folder| {
            let from = head(folder);
            commit_file(folder, file, who);
            begun.lock().unwrap().insert(who, (from, head(folder)));
            if who == "You are @one" {
                commit(&repo, "meanwhile");
            }
        });
    }
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let begun = begun.lock().unwrap();
    assert_eq!(begun["You are @one"].0, start);
    let result = outcome_file(&folder)["result"].clone();
    let joined = result["pieces"][0]["landed"].as_str().unwrap();
    for who in ["You are @two", "You are @three"] {
        let from = &begun[who].0;
        git(&repo, &["merge-base", "--is-ancestor", joined, from]);
    }
    assert_eq!(
        git(&repo, &["rev-parse", &format!("{joined}^")]).trim(),
        start
    );
    assert_ne!(head(&repo), start);
    let pieces = outcome_file(&folder)["result"]["pieces"].clone();
    for piece in pieces.as_array().unwrap() {
        assert_eq!(piece.get("outside"), None, "{pieces}");
    }
    assert_eq!(pieces.as_array().unwrap().len(), 3);
}
