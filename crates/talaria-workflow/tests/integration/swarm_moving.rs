//! The person moves a piece of a run to another step, from the wish in its folder to the agent that
//! works on that step.
use super::{swarm_checks::prompts, swarm_landing::waits_for_lines, *};
use talaria_workflow::runner::{Taken, offer_shift, shift_piece};

const BOUND: Duration = Duration::from_secs(60);

/// `p` is held at work, and `q` waits for its place. The workers have two steps.
fn one_waits() -> (Harness, Worker, std::path::PathBuf) {
    let (h, mut request) = swarm_harness("return 'unused';");
    let mut charter = approved_charter(&h);
    let route = |model: &str| {
        serde_json::from_value(json!({"model": model, "provider": "scripted", "effort": "low"}))
            .unwrap()
    };
    charter.charter.at_once = 1;
    charter.charter.roles.worker.ladder = vec![
        vec![route("alternate-model")],
        vec![route("scripted-model")],
    ];
    request.approved_charter = Some(Box::new(charter));
    request.budget_tokens = None;
    let pieces = json!([
        swarm_piece("p", "@one", "Please hold on to it."),
        swarm_piece("q", "@two", "look"),
    ]);
    h.wire
        .answer("Coordinator turn 1", &swarm_plan(pieces, false, ""));
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    h.wire
        .answer("You are @", r#"{"summary":"Seen.","not_done":[]}"#);
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| prompts(&h, "You are @one").len() == 1);
    (h, worker, folder)
}
fn moves(folder: &Path) -> Vec<Value> {
    let text = fs::read_to_string(folder.join("board.jsonl")).unwrap();
    let lines = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap());
    lines.filter(|line| line["type"] == "shift").collect()
}

/// Killed at every line from the move on, the piece is moved once and works on its new step.
#[test]
fn a_piece_is_moved_once_wherever_the_run_is_killed() {
    for more in 1..9 {
        let (h, worker, folder) = one_waits();
        let offer = offer_shift(&folder, "q", 2).unwrap();
        assert_eq!((offer.now, offer.is_busy), (1, false));
        for part in [
            "alternate-model on scripted",
            "scripted-model on scripted",
            "next turn",
        ] {
            assert!(offer.question.contains(part), "{}", offer.question);
        }
        let before = records(&folder).len();
        let left = shift_piece(&folder, "q", 2, &offer.revision).unwrap();
        assert_eq!(left.wait(BOUND).unwrap(), Taken::Yes);
        // Whoever saw the old step is told, before anything is written.
        let late = shift_piece(&folder, "q", 2, &offer.revision).unwrap_err();
        assert!(late.to_string().contains("on step 2 already"), "{late}");
        let held = prompts(&h, "You are @one").pop().unwrap();
        h.wire.release(&held);
        waits_for_lines(&folder, before + more);
        worker.kill();
        let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
        let resume = Start::Resume(h.resume(&id));
        let (exit, _) = Worker::start(resume, services(&h.wire, true)).finish();
        assert_eq!(exit.code, 0, "{more}: {:?}", exit.problems);
        let result = outcome_file(&folder)["result"].clone();
        let steps = [&result["pieces"][0]["step"], &result["pieces"][1]["step"]];
        assert_eq!(steps, [&json!(1), &json!(2)], "{more}: {result}");
        assert_eq!(moves(&folder).len(), 1, "{more}");
    }
}

/// Nobody works on the run when the piece is moved. The resume does it.
#[test]
fn a_move_without_a_runner_waits_for_the_resume() {
    let (h, worker, folder) = one_waits();
    worker.kill();
    let offer = offer_shift(&folder, "q", 2).unwrap();
    let left = shift_piece(&folder, "q", 2, &offer.revision).unwrap();
    assert_eq!(left.wait(BOUND).unwrap(), Taken::NoRunner);
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let resumed = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
    wait_for(|| moves(&folder).len() == 1);
    let held = prompts(&h, "You are @one").pop().unwrap();
    h.wire.release(&held);
    let (exit, _) = resumed.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(outcome_file(&folder)["result"]["pieces"][1]["step"], 2);
}
