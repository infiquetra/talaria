//! The person raises the limits of a run, from the wish in its folder to the agents that use them.
use super::{swarm_checks::prompts, swarm_landing::waits_for_lines, *};
use talaria_workflow::{
    runner::{Offer, Taken, offer_raise},
    staffing::RosterSource,
    swarm::limits::Limits,
};

const BOUND: Duration = Duration::from_secs(60);

fn tokens(tokens: u64) -> Limits {
    Limits {
        tokens: Some(tokens),
        ..Limits::default()
    }
}
fn turns(turns: u32) -> Limits {
    Limits {
        turns: Some(turns),
        ..Limits::default()
    }
}
/// A run from a charter with one piece, which has this many tokens.
fn charter_run(tokens: u64, brief: &str) -> (Harness, RunRequest) {
    let (h, mut request) = swarm_harness("return 'unused';");
    let mut charter = approved_charter(&h);
    charter.tokens = tokens;
    request.approved_charter = Some(Box::new(charter));
    request.budget_tokens = None;
    h.wire.answer(
        "Coordinator turn 1",
        &swarm_plan(json!([swarm_piece("p1", "@one", brief)]), false, ""),
    );
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    h.wire
        .answer("You are @one", r#"{"summary":"Seen.","not_done":[]}"#);
    (h, request)
}
fn id(folder: &Path) -> String {
    folder.file_name().unwrap().to_str().unwrap().to_owned()
}
fn resumes(h: &Harness, folder: &Path, typed: Option<u64>) -> (i32, Vec<String>) {
    let mut resume = h.resume(&id(folder));
    resume.budget_tokens = typed;
    let (exit, events) = Worker::start(Start::Resume(resume), services(&h.wire, true)).finish();
    (exit.code, diagnostics_of(&events))
}
/// What the board has of the raises: the tokens of each, and why it was refused.
fn raises(folder: &Path) -> Vec<(u64, Option<String>)> {
    let text = fs::read_to_string(folder.join("board.jsonl")).unwrap();
    let lines = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap());
    lines
        .filter(|line| line["type"] == "raise")
        .map(|line| {
            assert_eq!(line["by"], "you");
            let refused = line["refused"].as_str().map(str::to_owned);
            (line["to"]["tokens"].as_u64().unwrap_or_default(), refused)
        })
        .collect()
}
/// The run has used up its one token, and nobody works on it.
fn used_up() -> (Harness, std::path::PathBuf) {
    let (h, request) = charter_run(1, "look");
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    assert_eq!(worker.finish().0.code, 4);
    (h, folder)
}
fn offers(folder: &Path, to: Limits) -> Offer {
    offer_raise(folder, to).unwrap()
}

#[test]
fn a_raise_after_the_end_is_what_the_next_resume_uses() {
    let (h, folder) = used_up();
    let (first, second) = (
        offers(&folder, tokens(400_000)),
        offers(&folder, tokens(500_000)),
    );
    assert_eq!(first.now.tokens, Some(1));
    assert_ne!(first.revision, second.revision);
    // Raising alone starts nothing.
    let begun = sessions(&h);
    let left = first.accept().unwrap();
    assert_eq!(left.wait(BOUND).unwrap(), Taken::NoRunner);
    assert_eq!(
        second.accept().unwrap().wait(BOUND).unwrap(),
        Taken::NoRunner
    );
    assert_eq!(sessions(&h), begun);
    let (code, said) = resumes(&h, &folder, None);
    assert_eq!(code, 0, "{said:?}");
    // Both were made from the same numbers, so one of them counts, and that is the one it names.
    let raises = raises(&folder);
    let taken: Vec<_> = raises
        .iter()
        .filter(|(_, refused)| refused.is_none())
        .collect();
    assert_eq!((raises.len(), taken.len()), (2, 1), "{raises:?}");
    let told = format!("the limit was raised to {} tokens", taken[0].0);
    assert!(said.iter().any(|line| line.contains(&told)), "{said:?}");
}

/// The number that is typed for a resume wins for that resume. The raise is on record all the same.
#[test]
fn a_typed_budget_wins_over_a_raise() {
    let (h, folder) = used_up();
    offers(&folder, tokens(400_000)).accept().unwrap();
    let (code, said) = resumes(&h, &folder, Some(2));
    assert_eq!(code, 4, "{said:?}");
    let told = "raised to 400000 tokens; this resume uses the 2 tokens";
    assert!(said.iter().any(|line| line.contains(told)), "{said:?}");
    assert_eq!(raises(&folder), [(400_000, None)]);
    let (code, said) = resumes(&h, &folder, None);
    assert_eq!(code, 0, "{said:?}");
    assert_eq!(raises(&folder), [(400_000, None)]);
}

/// One that the rules refuse has a line with the reason, and a resume goes on without it.
#[test]
fn a_refused_raise_does_not_count_on_a_resume() {
    let (h, folder) = used_up();
    let old = offers(&folder, tokens(400_000));
    // The numbers change before the raise is taken.
    let (code, _) = resumes(&h, &folder, Some(3));
    assert_eq!(code, 4);
    old.accept().unwrap();
    let (code, said) = resumes(&h, &folder, None);
    assert_eq!(code, 4, "{said:?}");
    assert!(!said.iter().any(|line| line.contains("raised")), "{said:?}");
}

/// The turns are used up and the swarm is over. Nothing opens it again, and the person hears how
/// the work goes on.
#[test]
fn a_swarm_without_turns_says_what_to_do_instead() {
    let (h, mut request) = swarm_harness("return 'unused';");
    let mut charter = approved_charter(&h);
    charter.charter.turns = Some(2);
    request.budget_tokens = None;
    request.approved_charter = Some(Box::new(charter));
    h.wire.answer(
        "Coordinator turn",
        &swarm_plan(json!([]), false, "Not yet."),
    );
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    worker.finish();
    let result = outcome_file(&folder)["result"].clone();
    assert_eq!(result["status"], "stuck", "{result}");
    let why = offer_raise(&folder, turns(9)).unwrap_err().to_string();
    for part in ["does not open again", "start a new run", "more turns"] {
        assert!(why.contains(part), "{why}");
    }
}

/// Killed at every line from the raise on, it counts once, and the run goes on with it.
#[test]
fn a_raise_counts_once_wherever_the_run_is_killed() {
    for more in 1..8 {
        let (h, request) = charter_run(100_000, "Please hold on to it.");
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        wait_for(|| {
            let records = records(&folder);
            records.iter().filter(|r| r["t"] == "turn_admitted").count() == 2
        });
        let before = records(&folder).len();
        let to = Limits {
            turns: Some(77),
            ..tokens(300_000)
        };
        let left = offers(&folder, to).accept().unwrap();
        assert_eq!(left.wait(BOUND).unwrap(), Taken::Yes);
        waits_for_lines(&folder, before + 1);
        let held = prompts(&h, "You are @one").pop().unwrap();
        h.wire.release(&held);
        wait_for(|| records(&folder).len() >= before + more || outcome_is_there(&folder));
        worker.kill();
        let (code, said) = resumes(&h, &folder, None);
        assert_eq!(code, 0, "{more}: {said:?}");
        assert_eq!(raises(&folder), [(300_000, None)], "{more}");
        let told = prompts(&h, "Coordinator turn 2").pop().unwrap();
        for part in ["of 300000", "of 77"] {
            assert!(told.contains(part), "{more}: {told}");
        }
    }
}
fn outcome_is_there(folder: &Path) -> bool {
    folder.join("outcome.json").is_file()
}

/// Two pieces are held at work. Every turn uses 10 tokens, and the run has 20, so it has none left
/// when the first of the pieces ends.
fn two_at_work() -> (Harness, Worker, std::path::PathBuf) {
    let (h, mut request) = swarm_harness("return 'unused';");
    let staffing = fs::read_to_string(&h.staffing).unwrap();
    let staffing = staffing.replace("max_in_flight = 1", "max_in_flight = 2");
    fs::write(&h.staffing, staffing).unwrap();
    let mut charter = approved_charter(&h);
    charter.tokens = 20;
    request.approved_charter = Some(Box::new(charter));
    request.budget_tokens = None;
    let pieces = json!([
        swarm_piece("p1", "@one", "Please hold on to it."),
        swarm_piece("p2", "@two", "Please hold on to it."),
    ]);
    h.wire
        .answer("Coordinator turn 1", &swarm_plan(pieces, false, ""));
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    h.wire
        .answer("You are @", r#"{"summary":"Seen.","not_done":[]}"#);
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    wait_for(|| prompts(&h, "You are @").len() == 2);
    (h, worker, folder)
}
fn releases(h: &Harness, member: &str) {
    let held = prompts(h, &format!("You are {member},")).pop().unwrap();
    h.wire.release(&held);
}
fn stops_sent(h: &Harness) -> usize {
    let frames = h.wire.frames();
    let sent = frames
        .iter()
        .filter(|frame| frame.method == "session.interrupt");
    sent.count()
}

/// With more tokens in time, nobody is stopped and the same run comes to its end.
#[test]
fn a_raise_in_time_keeps_the_run_going() {
    let (h, worker, folder) = two_at_work();
    let left = offers(&folder, tokens(100_000)).accept().unwrap();
    assert_eq!(left.wait(BOUND).unwrap(), Taken::Yes);
    releases(&h, "@one");
    releases(&h, "@two");
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(
        (stops_sent(&h), raises(&folder)),
        (0, vec![(100_000, None)])
    );
}

/// The tokens have run out and an agent is being stopped. A raise that comes now changes nothing
/// about that, and counts from the next resume.
#[test]
fn a_raise_while_the_budget_stops_the_agents_waits_for_the_resume() {
    let (h, worker, folder) = two_at_work();
    // The stop does not reach the agent for now.
    h.wire.fail_interrupts(1_000);
    releases(&h, "@one");
    wait_for(|| stops_sent(&h) > 0);
    let left = offers(&folder, tokens(100_000)).accept().unwrap();
    assert_eq!(left.wait(Duration::from_secs(3)).unwrap(), Taken::NotYet);
    assert_eq!(raises(&folder), []);
    h.wire.fail_interrupts(0);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 4, "{:?}", exit.problems);
    assert_eq!(left.wait(BOUND).unwrap(), Taken::NoRunner);
    releases(&h, "@two");
    let (code, said) = resumes(&h, &folder, None);
    assert_eq!(code, 0, "{said:?}");
    assert_eq!(raises(&folder), [(100_000, None)]);
}

/// Hermes is asked for its models, and meanwhile the person does something.
struct Meanwhile(Box<dyn Fn() + Send + Sync>);
impl RosterSource for Meanwhile {
    fn fetch(
        &self,
        _profile: &str,
    ) -> BoxFuture<'static, Result<Value, talaria_workflow::staffing::RosterError>> {
        (self.0)();
        Box::pin(async { Ok(roster(true)) })
    }
}

/// The person resumes the run and raises its limits at once, while the resume still gets ready. That
/// raise counts for this execution like any other.
#[test]
fn a_raise_while_a_resume_gets_ready_counts() {
    let (h, worker, folder) = two_at_work();
    worker.kill();
    // A resume asks what they have used by now, and that is within the 20 of the charter.
    h.wire.reads("You are @", 1);
    let place = folder.clone();
    let source = Meanwhile(Box::new(move || {
        if raises(&place).is_empty() {
            offers(&place, tokens(100_000)).accept().unwrap();
        }
    }));
    let services = RunnerServices::new(
        Arc::new(h.wire.clone()),
        Arc::new(source),
        Arc::new(SystemClock),
        services(&h.wire, true).port_config,
    );
    let resumed = Worker::start(Start::Resume(h.resume(&id(&folder))), services);
    wait_for(|| raises(&folder).iter().any(|(_, refused)| refused.is_none()));
    releases(&h, "@one");
    releases(&h, "@two");
    let (exit, _) = resumed.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(raises(&folder), [(100_000, None)]);
}
