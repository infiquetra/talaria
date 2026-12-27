//! Whole runs whose work a verifier judges.
use super::{
    swarm_checks::{one, prompts},
    swarm_landing::{InFolder, SRC, put, runs, swarm, waits_for_lines},
    *,
};

pub(super) const JUDGES: &str = "You judge the finished work of others.";

/// The swarm of [`swarm`] with a verifier that always says this, and what it found in its folder.
pub(super) fn judged(says: &str) -> (Harness, RunRequest, Arc<Mutex<Vec<String>>>) {
    let work: InFolder = Box::new(|f| put(f, "src/p"));
    let (h, request) = swarm(
        SRC,
        &[json!([one("p", "src/p")])],
        vec![("You are @p,", work)],
    );
    let script = h.root.join("root.js");
    let text = fs::read_to_string(&script).unwrap();
    let with = "verifier: {tools: ['file', 'terminal'], ladder: [['first']]}, worker:";
    let changed = text.replacen("worker:", with, 1);
    assert_ne!(changed, text);
    fs::write(&script, changed).unwrap();
    let verdict = json!({"criteria": [
        {"criterion": 1, "says": says, "looked_at": "src/p", "missing": "It has no name."}
    ]});
    h.wire.answer(JUDGES, &verdict.to_string());
    let found = Arc::new(Mutex::new(Vec::new()));
    let seen = found.clone();
    h.wire.work(JUDGES, move |f| {
        seen.lock()
            .unwrap()
            .push(git(f, &["ls-tree", "--name-only", "HEAD", "src/"]));
        // It may try something out, and nobody gets that.
        put(f, "src/tried");
    });
    (h, request, found)
}

#[test]
fn the_verifier_has_the_joined_work_and_what_it_changes_stays_with_it() {
    let (h, request, found) = judged("met");
    let repo = request.cwd.clone();
    let ended = runs((h, request));
    assert_eq!(ended.result["status"], "done", "{}", ended.result);
    let verdict = &ended.result["verdict"]["criteria"][0];
    assert_eq!(
        (&verdict["criterion"], &verdict["says"]),
        (&json!("It is named."), &json!("met"))
    );
    assert_eq!(*found.lock().unwrap(), ["src/p\n"]);
    let commit = ended.result["commit"].as_str().unwrap();
    assert_eq!(
        git(&repo, &["ls-tree", "--name-only", commit, "src/"]),
        "src/p\n"
    );
    let board = fs::read_to_string(ended.folder.join("board.jsonl")).unwrap();
    assert_eq!(board.matches("\"type\":\"verdict\"").count(), 1);
    // The change stays on a branch, and nobody takes it for work that is missing.
    let outcome = outcome_file(&ended.folder);
    let left = outcome["leftover_edits"].as_array().unwrap();
    let mut left = left.iter().filter(|left| left["tried_out"] == true);
    let (Some(left), None) = (left.next(), left.next()) else {
        panic!("{outcome}");
    };
    let saved = left["saved_branch"].as_str().unwrap();
    let files = git(&repo, &["ls-tree", "--name-only", saved, "src/"]);
    assert!(files.contains("src/tried"), "{files}");
}

#[test]
fn a_person_takes_work_that_the_verifier_did_not_see_as_met() {
    let (h, request, _) = judged("not_met");
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let parked = || {
        let events = worker.events().into_iter();
        let mut parked = events.filter(|event| event["event"] == "parked");
        parked.next()
    };
    wait_for(|| parked().is_some());
    let ask = parked().unwrap();
    assert_eq!(ask["cause"], "not_met");
    assert!(
        ask["reason"]
            .to_string()
            .contains("1 (It is named.): not met"),
        "{ask}"
    );
    let id = folder.file_name().unwrap().to_str().unwrap();
    let key = ask["key"].as_str().unwrap();
    answer_parked(&h.runs, id, key, 0, 0, Resolution::Accept).unwrap();
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    // Nothing had changed when the coordinator said done again, so one verdict was enough.
    assert_eq!(prompts(&h, JUDGES).len(), 1);
    let result = outcome_file(&folder)["result"].clone();
    assert_eq!(result["verdict"]["accepted_by_you"], true, "{result}");
    assert_eq!(result["verdict"]["criteria"][0]["says"], "not_met");
}

/// Killed at every line around the verdict, the run comes to the same.
#[test]
fn a_run_with_a_verdict_can_be_killed_anywhere() {
    let (h, request, _) = judged("met");
    let whole = runs((h, request));
    let lines = records(&whole.folder).len();
    let mut bad = Vec::new();
    for line in (3..lines).step_by(5) {
        let (h, request, _) = judged("met");
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        waits_for_lines(&folder, line);
        worker.kill();
        let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
        let resume = Start::Resume(h.resume(&id));
        let (exit, _) = Worker::start(resume, services(&h.wire, true)).finish();
        let result = outcome_file(&folder)["result"].clone();
        let is_met = result["verdict"]["criteria"][0]["says"] == "met";
        if exit.code != 0 || !is_met || result["status"] != "done" {
            bad.push(format!(
                "{line}: {} {result} {:?}",
                exit.code, exit.problems
            ));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
