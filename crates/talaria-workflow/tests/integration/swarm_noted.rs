//! Notes that go the whole way: from the folder of a run through its journal to the board and into
//! a brief.
use super::{swarm_checks::prompts, swarm_judged::judged, swarm_landing::waits_for_lines, *};
use talaria_workflow::{
    runner::{NoteError, Taken, leave_note, leave_note_in},
    swarm::board::{self, Line, Post},
};

const BOUND: Duration = Duration::from_secs(60);

/// How often the swarm of this run asked the person so far, and the key of the latest question.
fn asked(worker: &Worker) -> (usize, Option<String>) {
    let events = worker.events();
    let parked = events.iter().filter(|event| event["event"] == "parked");
    let keys: Vec<_> = parked
        .map(|ask| ask["key"].as_str().unwrap().to_owned())
        .collect();
    (keys.len(), keys.last().cloned())
}
/// Wait for a question. It can be there a moment before the turn that led to it is in the journal.
fn waits_for_question(worker: &Worker, nth: usize) -> String {
    wait_for(|| asked(worker).0 >= nth);
    asked(worker).1.unwrap()
}
fn lines(folder: &Path) -> Vec<Line> {
    board::read_from(&folder.join(board::FILE), 0).unwrap().0
}
/// How many turns of the coordinator are on the board.
fn coordinators(folder: &Path) -> usize {
    let is_turn = |line: &&Line| matches!(line.post, Post::Planned { .. });
    lines(folder).iter().filter(is_turn).count()
}
/// The ids of the notes on the board, and who read which.
fn notes(folder: &Path) -> (Vec<String>, Vec<(String, Vec<String>)>) {
    let (mut there, mut read) = (Vec::new(), Vec::new());
    for line in lines(folder) {
        match line.post {
            Post::Note { note, .. } => there.push(note.id),
            Post::Read { notes } => read.push((line.by, notes)),
            _ => {}
        }
    }
    (there, read)
}
fn answers(h: &Harness, folder: &Path, key: &str, answer: Resolution) {
    let id = folder.file_name().unwrap().to_str().unwrap();
    answer_parked(&h.runs, id, key, 0, 0, answer).unwrap();
}
/// How many briefs had this text.
fn told(h: &Harness, text: &str) -> usize {
    let quoted = format!("> {text}");
    let briefs = prompts(h, "From the person").into_iter();
    briefs.filter(|brief| brief.contains(&quoted)).count()
}
fn files(folder: &Path) -> usize {
    fs::read_dir(folder.join("wishes")).map_or(0, Iterator::count)
}

/// While the swarm waits for the person, they tell it something from two terminals at once.
#[test]
fn notes_from_two_terminals_are_both_read_once() {
    let (h, request, _) = judged("not_met");
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let key = waits_for_question(&worker, 1);
    let texts = ["Name it after the ship.", "In capitals."];
    let writers = texts.map(|text| {
        let folder = folder.clone();
        thread::spawn(move || {
            let left = leave_note_in(&folder, "coordinator", text).unwrap();
            assert_eq!(
                left.reading.when,
                "The coordinator reads it in its next turn."
            );
            assert_eq!(left.wait(BOUND).unwrap(), Taken::Yes);
            left.note.id
        })
    });
    let mut ids = writers.map(|writer| writer.join().unwrap());
    let (mut there, read) = notes(&folder);
    there.sort();
    ids.sort();
    assert_eq!(there, ids);
    assert_eq!(read, []);
    assert_eq!(texts.map(|text| told(&h, text)), [0, 0]);
    answers(&h, &folder, &key, Resolution::Rerun);
    // It says done again, and nothing has changed.
    let key = waits_for_question(&worker, 2);
    assert_eq!(texts.map(|text| told(&h, text)), [1, 1]);
    let (_, read) = notes(&folder);
    assert_eq!(read.len(), 1, "{read:?}");
    assert_eq!((&*read[0].0, read[0].1.len()), ("coordinator", 2));
    answers(&h, &folder, &key, Resolution::Accept);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(files(&folder), 0);
    // Now nobody would read one.
    let id = folder.file_name().unwrap().to_str().unwrap();
    let late = leave_note(&h.runs, id, "all", "Too late.").unwrap_err();
    assert!(matches!(late, NoteError::Refused(_)), "{late}");
    assert_eq!(files(&folder), 0);
}

/// A note that no runner has taken waits for the next one, and one that nobody could read is not
/// left at all.
#[test]
fn a_note_for_a_run_that_was_killed_waits_for_the_resume() {
    let (h, request, _) = judged("not_met");
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    waits_for_question(&worker, 1);
    worker.kill();
    for (to, text) in [("verifier", "Hello."), ("you", "Hello."), ("all", " \n ")] {
        let error = leave_note_in(&folder, to, text).unwrap_err();
        assert!(matches!(error, NoteError::Unusable(_)), "{to}: {error}");
    }
    let nobody = leave_note_in(&folder, "@nobody", "Hello.").unwrap_err();
    assert!(nobody.to_string().contains("called @nobody"), "{nobody}");
    let left = leave_note_in(&folder, "all", "Name it after the ship.").unwrap();
    assert!(left.reading.when.contains("The verifier does not get it"));
    assert_eq!(left.wait(BOUND).unwrap(), Taken::NoRunner);
    assert_eq!(files(&folder), 1);
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let resumed = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
    // Until it is at work, nobody is.
    wait_for(|| left.wait(Duration::ZERO).unwrap() == Taken::Yes);
    let key = waits_for_question(&resumed, 1);
    answers(&h, &folder, &key, Resolution::Rerun);
    let key = waits_for_question(&resumed, 2);
    assert_eq!(told(&h, "Name it after the ship."), 1);
    answers(&h, &folder, &key, Resolution::Accept);
    let (exit, _) = resumed.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(files(&folder), 0);
}

/// Killed at every line from the note on, the run has it once on the board, and its reader has it in
/// one turn, however often that turn is sent.
#[test]
fn a_note_is_delivered_once_wherever_the_run_is_killed() {
    let text = "Name it after the ship.";
    for more in 1..14 {
        let (h, request, _) = judged("not_met");
        let worker = Worker::start(Start::New(request), services(&h.wire, true));
        let folder = run_folder(&worker);
        let key = waits_for_question(&worker, 1);
        wait_for(|| coordinators(&folder) == 3);
        let before = records(&folder).len();
        leave_note_in(&folder, "coordinator", text).unwrap();
        waits_for_lines(&folder, before + 1);
        // The note is taken by now, so it is there before the answer.
        answers(&h, &folder, &key, Resolution::Rerun);
        waits_for_lines(&folder, before + more);
        worker.kill();
        let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
        let resumed = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
        let opened = |worker: &Worker| {
            let asked = asked(worker).1;
            asked.filter(|again| *again != key)
        };
        wait_for(|| opened(&resumed).is_some());
        let last = opened(&resumed).unwrap();
        answers(&h, &folder, &last, Resolution::Accept);
        let (exit, _) = resumed.finish();
        assert_eq!(exit.code, 0, "{more}: {:?}", exit.problems);
        assert_eq!(files(&folder), 0, "{more}");
        let (there, read) = notes(&folder);
        assert_eq!((there.len(), read.len()), (1, 1), "{more}: {read:?}");
        assert_eq!(coordinators(&folder), 4, "{more}");
    }
}

/// A question is in the journal a moment before the end of the turn that led to it now and then. A
/// run that is killed between the two asks the same question again, and that turn counts once.
#[test]
fn a_run_killed_between_a_question_and_the_turn_before_it_asks_again() {
    let (h, request, _) = judged("not_met");
    let worker = Worker::start(Start::New(request), services(&h.wire, true));
    let folder = run_folder(&worker);
    let key = waits_for_question(&worker, 1);
    wait_for(|| coordinators(&folder) == 3);
    worker.kill();
    let journal = folder.join("journal.jsonl");
    let mut written = records(&folder);
    let at = |kind: &str| {
        let is_it = |line: &Value| line["t"] == kind || line["event"]["event"] == kind;
        written.iter().rposition(is_it).unwrap()
    };
    let (ended, asked) = (at("agent_finished"), at("host_started"));
    let last = ended.min(asked);
    let mut question = written.swap_remove(asked);
    question["seq"] = json!(last + 1);
    written.truncate(last);
    written.push(question);
    let text: String = written.iter().map(|line| format!("{line}\n")).collect();
    fs::write(&journal, text).unwrap();
    // The board has what follows from the journal: the turn is not on it yet.
    let there = fs::read_to_string(folder.join(board::FILE)).unwrap();
    let before = lines(&folder)
        .iter()
        .rposition(|line| matches!(line.post, Post::Planned { .. }))
        .unwrap();
    let kept: String = there.split_inclusive('\n').take(before).collect();
    fs::write(folder.join(board::FILE), kept).unwrap();
    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let resumed = Worker::start(Start::Resume(h.resume(&id)), services(&h.wire, true));
    assert_eq!(waits_for_question(&resumed, 1), key);
    answers(&h, &folder, &key, Resolution::Accept);
    let (exit, _) = resumed.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(coordinators(&folder), 3);
}
