//! The budget of a swarm runs out while an agent works: the swarm still ends with the coordinator's
//! answer, from the tokens that Hermes streams to the outcome that the run leaves behind.
use super::{swarm_checks::prompts, swarm_landing::InFolder, *};

const FINAL: &str = "## This is your final turn";
const SO_FAR: &str = "It is in the parser. Which line is open.";

/// A swarm that may use 100000 tokens, 15000 of them for the final answer only. Its coordinator
/// hands out `pieces`, says how far it got in its final turn and is done in any other one.
fn swarm_with(pieces: Value, held_back: &str) -> (Harness, RunRequest) {
    let swarm = writing_swarm().replacen("roles:", &format!("budget: {{{held_back}}}, roles:"), 1);
    let (h, request) = swarm_harness(&format!("return await {swarm};"));
    h.wire.answer(FINAL, &swarm_plan(json!([]), false, SO_FAR));
    h.wire
        .answer("Coordinator turn 1", &swarm_plan(pieces, false, ""));
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Line 7."));
    h.wire
        .answer("You are @", r#"{"summary":"Line 7.","not_done":[]}"#);
    let work: InFolder = Box::new(|folder| {
        if !folder.join("src/half").exists() {
            commit_file(folder, "src/half", "half");
            fs::write(folder.join("src/rest"), "begun").unwrap();
        }
    });
    h.wire.work("You are @p,", move |folder| work(folder));
    (h, request)
}
/// The piece of a worker that goes on until somebody stops it, after it used so many tokens.
fn works_on(tokens: u64) -> Value {
    json!([writes(
        swarm_piece("p", "@p", &format!("Please hold usage:{tokens} on to it.")),
        &["src/"]
    )])
}
/// How many final turns Hermes was asked for. One that is sent again after a kill keeps its name, and
/// Hermes takes it once.
fn answers_asked(h: &Harness) -> usize {
    let is_final = |frame: &Frame| {
        let text = frame.params.get("text").and_then(Value::as_str);
        text.is_some_and(|text| text.contains(FINAL))
    };
    let frames = h.wire.frames().into_iter().filter(is_final);
    let names = frames.map(|frame| frame.params["submission_id"].to_string());
    names.collect::<BTreeSet<_>>().len()
}
fn sent(h: &Harness, method: &str) -> usize {
    let frames = h.wire.frames();
    frames.iter().filter(|f| f.method == method).count()
}
fn id_of(folder: &Path) -> String {
    folder.file_name().unwrap().to_str().unwrap().to_owned()
}
fn starts_again(h: &Harness, folder: &Path, tokens: Option<u64>) -> Worker {
    let mut resume = h.resume(&id_of(folder));
    resume.budget_tokens = tokens;
    Worker::start(Start::Resume(resume), services(&h.wire, true))
}
/// The run ended for lack of budget, with the final answer in what it left.
fn has_its_answer(h: &Harness, folder: &Path, exit: &RunExit) {
    let outcome = outcome_file(folder);
    assert_eq!(exit.code, 4, "{:?} {outcome}", exit.problems);
    assert_eq!(outcome["outcome"], "budget_exhausted", "{outcome}");
    let result = &outcome["result"];
    assert_eq!(result["status"], "paused", "{result}");
    assert_eq!(result["answer"], SO_FAR, "{result}");
    assert_eq!(result["pieces"][0]["outcome"], Value::Null, "{result}");
    let asked = prompts(h, FINAL);
    assert_eq!(answers_asked(h), 1, "one final turn");
    assert!(
        asked[0].contains("### p by @p, not finished"),
        "{}",
        asked[0]
    );
}

/// It is stopped before it takes what is kept for the answer. With more budget it goes on in the
/// folder that it had, with what it had committed and what not.
#[test]
fn a_busy_worker_leaves_room_for_the_final_answer() {
    let (h, request) = swarm_with(works_on(90_000), "");
    let repo = request.cwd.clone();
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    has_its_answer(&h, &folder, &exit);
    assert_eq!(sent(&h, "session.interrupt"), 1);
    assert_eq!(sessions(&h), 3, "the worker and two coordinator turns");
    let reason = outcome_file(&folder)["reason"].clone();
    assert!(
        reason
            .as_str()
            .unwrap()
            .contains("kept for the final answer"),
        "{reason}"
    );
    let asked = &prompts(&h, FINAL)[0];
    let branch = asked.split("is on branch ").nth(1).expect("its branch");
    let branch = branch.split([' ', ';', '\n']).next().unwrap();
    let kept = git(&repo, &["show", &format!("{branch}:src/half")]);
    assert_eq!(kept.trim(), "half");

    let again = starts_again(&h, &folder, Some(1_000_000));
    wait_for(|| prompts(&h, "You are @p,").len() == 2);
    let turns = prompts(&h, "You are @p,");
    assert!(turns[1].contains("You go on with a piece"), "{}", turns[1]);
    assert!(!turns[1].contains("nother model"), "{}", turns[1]);
    h.wire.release(&turns[1]);
    let (exit, _) = again.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let result = outcome_file(&folder)["result"].clone();
    assert_eq!(result["answer"], "Line 7.", "{result}");
    assert_eq!(result["pieces"][0]["outcome"], "completed", "{result}");
    assert_eq!(
        result["pieces"][0]["landed"].as_str().map(str::len),
        Some(40)
    );
    let commit = result["commit"].as_str().unwrap();
    let rest = git(&repo, &["show", &format!("{commit}:src/rest")]);
    assert_eq!(rest.trim(), "begun");
    assert_eq!(prompts(&h, FINAL).len(), 1, "nobody asked for another one");
}

/// One request took all that was left, so nobody can be asked any more. The end says so.
#[test]
fn a_request_that_takes_everything_leaves_no_answer() {
    let (h, request) = swarm_with(works_on(120_000), "");
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    let outcome = outcome_file(&folder);
    let reason = outcome["reason"].as_str().unwrap();
    assert_eq!(
        reason,
        "token budget exhausted (spent 120010 of 100000); there is no final answer, because the work used up what was kept for it too"
    );
    let result = outcome["result"]["reason"].as_str().unwrap();
    let why = "; there is no final answer, because the work used up what was kept for it too";
    assert!(result.ends_with(why), "{outcome}");
    assert_eq!(outcome["result"]["answer"], "", "{outcome}");
    assert_eq!(sessions(&h), 2, "nobody is asked past the limit");
}

/// Nothing is kept back, so all of it is for the work, and the end says what it always said.
#[test]
fn a_swarm_that_keeps_nothing_back_works_until_the_limit() {
    let (h, request) = swarm_with(works_on(99_000), "held_back: 0");
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| prompts(&h, "You are @p,").len() == 1);
    thread::sleep(Duration::from_millis(800));
    assert_eq!(sent(&h, "session.interrupt"), 0);
    h.wire.release(&prompts(&h, "You are @p,")[0]);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(outcome_file(&folder)["result"]["answer"], "Line 7.");

    let (h, request) = swarm_with(works_on(100_000), "held_back: 0");
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    assert_eq!(
        outcome_file(&folder)["reason"],
        "token budget exhausted (spent 100010 of 100000)"
    );
}

/// The second worker waits for its place while the first one works. It ends with it, and nobody is
/// paid for that.
#[test]
fn a_worker_that_still_waits_is_not_started_any_more() {
    let mut pieces = works_on(90_000);
    let waits = swarm_piece("q", "@q", "Look at it too.");
    pieces.as_array_mut().unwrap().push(waits);
    let (h, request) = swarm_with(pieces, "");
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let (exit, _) = worker.finish();
    has_its_answer(&h, &folder, &exit);
    assert_eq!(prompts(&h, "You are @q,").len(), 0);
    assert_eq!(sessions(&h), 3);
}

/// Hermes went on with the worker while nobody worked on the run. The resume asks how far it got
/// before it decides anything.
#[test]
fn a_resume_asks_what_was_used_in_the_meantime() {
    for (used, sessions_then) in [(90_000, 3), (120_000, 2)] {
        let hold = json!([writes(
            swarm_piece("p", "@p", "Please hold on to it."),
            &["src/"]
        )]);
        let (h, request) = swarm_with(hold, "");
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        wait_for(|| {
            let records = records(&folder);
            records.iter().filter(|r| r["t"] == "turn_admitted").count() == 2
        });
        worker.kill();
        h.wire.reads("You are @p,", used);
        let (exit, _) = starts_again(&h, &folder, None).finish();
        assert_eq!(sessions(&h), sessions_then, "{used}");
        if sessions_then == 3 {
            has_its_answer(&h, &folder, &exit);
        } else {
            let outcome = outcome_file(&folder);
            assert_eq!(exit.code, 4, "{:?}", exit.problems);
            let reason = outcome["reason"].as_str().unwrap();
            assert!(reason.contains("there is no final answer"), "{outcome}");
            assert_eq!(sent(&h, "session.interrupt"), 1, "Hermes must not go on");
            // It is on record as stopped, so the next resume does not wait for it.
            let settled = records(&folder);
            let settled = settled.iter().filter(|r| r["t"] == "turn_settled");
            assert_eq!(settled.count(), 2, "{outcome}");
        }
    }
}

/// The same for an agent of a script. It passed the limit while nobody worked on the run, and it is
/// stopped instead of being left to go on in Hermes.
#[test]
fn an_agent_that_passed_the_limit_in_the_meantime_is_stopped() {
    let h = Harness::new("return await agent('Please hold on to it.', {label: 'one'});");
    let mut request = h.request();
    request.budget_tokens = Some(500);
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| records(&folder).iter().any(|r| r["t"] == "turn_admitted"));
    worker.kill();
    h.wire.reads("Please hold on to it.", 1_000);
    let (exit, _) = starts_again(&h, &folder, None).finish();
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    assert_eq!(sent(&h, "session.interrupt"), 1);
    assert_eq!(sessions(&h), 1);
    assert!(records(&folder).iter().any(|r| r["t"] == "turn_settled"));
}

/// The run is killed after each line from the edge to its end, and goes on with this budget.
fn is_killed_at_each_line(tokens: Option<u64>, goes_on: impl Fn(&Harness, &Path, Worker, usize)) {
    for more in 1.. {
        let (h, request) = swarm_with(works_on(90_000), "");
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        wait_for(|| {
            let records = records(&folder);
            records.iter().filter(|r| r["t"] == "turn_admitted").count() == 2
        });
        let edge = records(&folder).len();
        let has_ended = || outcome_file_of(&folder).is_some();
        wait_for(|| records(&folder).len() >= edge + more || has_ended());
        let is_last = has_ended();
        worker.kill();
        // What is on record as sent may be with Hermes, so it is waited for.
        let is_final = |r: &Value| {
            let text = r["text"].as_str().unwrap_or_default();
            r["t"] == "turn_intent" && text.contains(FINAL)
        };
        let asked = records(&folder).iter().filter(|r| is_final(r)).count();
        goes_on(&h, &folder, starts_again(&h, &folder, tokens), asked);
        if is_last {
            assert!(more > 10, "it was killed at {more} lines only");
            return;
        }
    }
}

/// Wherever it was killed, the run comes to the same: one turn of the worker, one final answer.
#[test]
fn a_run_that_is_killed_at_the_edge_decides_the_same() {
    is_killed_at_each_line(None, |h, folder, again, _| {
        let (exit, _) = again.finish();
        has_its_answer(h, folder, &exit);
        assert_eq!(prompts(h, "You are @p,").len(), 1);
        assert_eq!(sessions(h), 3);
    });
}

/// With more budget the work goes on, and no final answer is owed first.
#[test]
fn a_run_that_is_killed_at_the_edge_goes_on_with_more_budget() {
    is_killed_at_each_line(Some(1_000_000), |h, folder, again, asked| {
        wait_for(|| {
            let turns = prompts(h, "You are @p,");
            turns.iter().for_each(|turn| h.wire.release(turn));
            outcome_file_of(folder).is_some_and(|outcome| outcome["result"]["status"] == "done")
        });
        let (exit, _) = again.finish();
        assert_eq!(exit.code, 0, "{:?}", exit.problems);
        assert_eq!(outcome_file(folder)["result"]["answer"], "Line 7.");
        assert_eq!(answers_asked(h), asked, "it owed no answer");
        assert!(prompts(h, "You are @p,").len() <= 2);
    });
}
fn outcome_file_of(folder: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(folder.join("outcome.json")).ok()?).ok()
}
