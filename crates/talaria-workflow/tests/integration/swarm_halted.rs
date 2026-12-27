//! A piece that the person stops, from the wish in the folder of the run to the saved work.
use super::{
    swarm_checks::prompts,
    swarm_landing::{InFolder, SRC, swarm, waits_for_lines},
    *,
};
use talaria_workflow::runner::{PieceStop, stop_piece};

const BOUND: Duration = Duration::from_secs(60);

/// A swarm with a piece that works until somebody stops it, and has a new file in its folder.
fn held() -> (Harness, RunRequest) {
    let work: InFolder = Box::new(|folder| {
        fs::create_dir_all(folder.join("src")).unwrap();
        fs::write(folder.join("src/half"), "half").unwrap();
    });
    let mut piece = swarm_piece("p", "@p", "Please hold on to it.");
    piece["files"] = json!(["src/half"]);
    swarm(SRC, &[json!([piece])], vec![("You are @p,", work)])
}
fn is_at_work(h: &Harness) -> bool {
    !prompts(h, "You are @p,").is_empty()
}
fn interrupts(h: &Harness) -> usize {
    let frames = h.wire.frames();
    let sent = frames
        .iter()
        .filter(|frame| frame.method == "session.interrupt");
    sent.count()
}
/// The run ended well, with a piece that was stopped once, kept its work and was not parked.
fn is_stopped_once(h: &Harness, folder: &Path) {
    let result = outcome_file(folder)["result"].clone();
    assert_eq!(result["status"], "done", "{result}");
    let piece = &result["pieces"][0];
    assert_eq!(piece["outcome"], "stopped", "{piece}");
    let branch = piece["saved_branch"].as_str().expect("its work is saved");
    assert!(branch.ends_with("-saved"), "{branch}");
    let records = records(folder);
    let is = |kind: &str| records.iter().filter(|record| record["t"] == kind).count();
    assert_eq!(is("call_attention"), 0);
    let told = prompts(h, "stopped by the person");
    assert!(
        !told.is_empty() && told[0].contains("That is no failure"),
        "{told:?}"
    );
    // Its brief went out once: nobody tried again.
    let turns = prompts(h, "You are @p,");
    assert_eq!(turns.len(), 1);
}

#[test]
fn a_piece_is_stopped_and_its_work_is_kept() {
    let (h, request) = held();
    let repo = request.cwd.clone();
    // The first interrupt gets lost.
    h.wire.fail_interrupts(1);
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| is_at_work(&h));
    let nobody = stop_piece(&folder, "q").unwrap_err().to_string();
    assert!(nobody.contains("There are: p."), "{nobody}");
    let left = stop_piece(&folder, "p").unwrap();
    let PieceStop::Ended { saved_branch } = left.wait(BOUND).unwrap() else {
        panic!("it has ended");
    };
    let branch = saved_branch.expect("its work is saved");
    let kept = git(&repo, &["show", &format!("{branch}:src/half")]);
    assert_eq!(kept.trim(), "half");
    let again = stop_piece(&folder, "p").unwrap_err().to_string();
    assert!(
        again.contains("ended already") || again.contains("is over"),
        "{again}"
    );
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(interrupts(&h), 2);
    is_stopped_once(&h, &folder);
}

/// Nobody works on the run when the person stops the piece. The resume ends it.
#[test]
fn a_stop_without_a_runner_waits_for_the_resume() {
    let (h, request) = held();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| is_at_work(&h));
    worker.kill();
    let left = stop_piece(&folder, "p").unwrap();
    let waits = PieceStop::Waits { has_runner: false };
    assert_eq!(left.wait(BOUND).unwrap(), waits);
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let resumed = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
    let (exit, _) = resumed.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let turns = prompts(&h, "You are @p,").len();
    assert!(turns <= 2, "{turns}");
    let result = outcome_file(&folder)["result"].clone();
    assert_eq!(result["pieces"][0]["outcome"], "stopped", "{result}");
}

/// Killed at every line from the stop on, the piece ends as stopped, once.
#[test]
fn a_stop_is_the_same_wherever_the_run_is_killed() {
    for more in 1..12 {
        let (h, request) = held();
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        wait_for(|| {
            let records = records(&folder);
            records.iter().filter(|r| r["t"] == "turn_admitted").count() == 2
        });
        let before = records(&folder).len();
        stop_piece(&folder, "p").unwrap();
        waits_for_lines(&folder, before + more);
        worker.kill();
        let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
        let resume = Start::Resume(h.resume(&id));
        let (exit, _) = Worker::start(resume, services(&h.wire, true)).finish();
        assert_eq!(exit.code, 0, "{more}: {:?}", exit.problems);
        is_stopped_once(&h, &folder);
    }
}
