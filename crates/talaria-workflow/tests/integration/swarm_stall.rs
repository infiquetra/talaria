#![cfg(feature = "fake-gateway")]
//! A swarm that goes in circles is told so, and then it asks the person. What counts as progress,
//! what each answer does, and that a question is asked once however often the run is killed.
use super::swarm_journal::*;
use crate::support::harness::*;
use proptest::prelude::*;
use serde_json::{Value, json};
use talaria_workflow::{
    engine::{AgentOutcome, AgentRequest, BudgetSnapshot, RunOutcome},
    journal::{
        OpenQuestion, ParkedCall, Record, Resolution, ResolutionSource, RunJournal, replay_parked,
    },
    swarm::{
        Asked, Decision, SwarmOutcome,
        board::Post,
        charter::Charter,
        state::{Action, Closed, Swarm},
    },
};

fn charter(budget: Value) -> Charter {
    let role = json!({"tools": ["file"], "ladder": [["any"]]});
    Charter::parse(&json!({
        "charter": {"goal": "Name every test.", "criteria": ["All are named.", "Each has its file."]},
        "roles": {"coordinator": role, "worker": role},
        "budget": budget,
    }))
    .unwrap()
}
/// A swarm whose turns are ended by their labels.
struct Play {
    swarm: Swarm,
    actions: Vec<Action>,
    running: Vec<AgentRequest>,
    rounds: u32,
}
impl Play {
    fn new(budget: Value) -> Self {
        let (swarm, actions) = Swarm::open(1, vec![], charter(budget));
        let mut play = Self {
            swarm,
            actions: vec![],
            running: vec![],
            rounds: 0,
        };
        play.take(actions);
        play
    }
    fn take(&mut self, actions: Vec<Action>) {
        for action in &actions {
            if let Action::Start(request) = action {
                self.running.push(request.as_ref().clone());
            }
        }
        self.actions = actions;
    }
    fn end(&mut self, label: &str, says: Value) {
        let at = self.running.iter().position(|r| r.label == label);
        let at = at.unwrap_or_else(|| panic!("{label} does not run: {:?}", self.labels()));
        let turn = self.running.remove(at).swarm.unwrap();
        let actions = self
            .swarm
            .update(turn.session, &AgentOutcome::Completed(says));
        self.take(actions);
    }
    /// The coordinator's latest turn ends.
    fn plans(&mut self, says: Value) {
        let label = format!("coordinator #{}", self.rounds + 1);
        self.rounds += 1;
        self.end(&label, says);
    }
    /// The only piece that runs comes back, and then the coordinator hands out one more.
    fn round(&mut self, mut says: Value) {
        let worker = self.running[0].label.clone();
        self.end(&worker, json!({"summary": "Nothing.", "not_done": []}));
        let id = format!("p{}", self.rounds + 1);
        says["pieces"] = json!([piece(&id, "@w", &[])]);
        self.plans(says);
    }
    fn labels(&self) -> Vec<&str> {
        self.running.iter().map(|r| r.label.as_str()).collect()
    }
    fn brief(&self) -> &str {
        &self.running.last().unwrap().prompt
    }
    fn asked(&self) -> Option<&Asked> {
        self.swarm.asking()
    }
    fn answer(&mut self, answer: Decision, source: ResolutionSource) {
        let actions = self.swarm.answered(answer, source);
        self.take(actions);
    }
    fn closed(&self) -> &Closed {
        match self.actions.last() {
            Some(Action::Close(closed)) => closed,
            other => panic!("{other:?}"),
        }
    }
    fn replanned(&self) -> bool {
        matches!(&self.actions[0], Action::Post { post: Post::Planned { replan, .. }, .. } if *replan)
    }
}
const BEGIN: &str =
    r#"{"plan": "Look.", "questions": [{"id": "q", "text": "Which?", "open": true}]}"#;
fn begin(play: &mut Play) {
    let mut says: Value = serde_json::from_str(BEGIN).unwrap();
    says["pieces"] = json!([piece("p0", "@w", &[])]);
    play.plans(says);
}
const NEWS: &str = "## No progress lately";

#[test]
fn progress_ledger_stall_counter_triggers_replan_at_two_and_parks_on_repeat() {
    let mut play = Play::new(json!({}));
    assert!(
        play.running[0]
            .prompt
            .contains("If 4 rounds of work end without any, the person is asked")
    );
    begin(&mut play);
    play.round(json!({}));
    assert!(!play.replanned());
    // The turn that reads the second round is told.
    play.end("@w p2", json!({"summary": "Nothing.", "not_done": []}));
    assert!(play.brief().contains(NEWS), "{}", play.brief());
    assert!(
        play.brief()
            .contains("rounds of work without progress: 2. After 4 the person is asked")
    );
    play.plans(json!({"pieces": [piece("p3", "@w", &[])]}));
    assert!(play.replanned());
    play.round(json!({}));
    assert!(play.replanned(), "and it is told again");
    assert!(play.asked().is_none());
    play.round(json!({}));
    // The piece of the last reply is there, and does not start.
    assert!(play.running.is_empty(), "{:?}", play.labels());
    let asked = play.asked().unwrap().clone();
    assert_eq!(asked.held, ["p5"]);
    assert_eq!(
        asked.reason,
        "the swarm made no progress in 4 rounds: no question was closed and no criterion was met"
    );
    assert!(
        matches!(&play.actions[..], [.., Action::Post { by, post: Post::Asked(a) }] if *a == asked && by == "runner")
    );

    play.answer(Decision::Rerun, ResolutionSource::Operator);
    assert!(
        matches!(&play.actions[0], Action::Post { by, post: Post::Answered { .. } } if by == "you")
    );
    assert_eq!(play.labels(), ["@w p5"]);
    assert!(play.asked().is_none());
    // Four more rounds, and another question under another key.
    for _ in 0..4 {
        assert!(play.asked().is_none());
        play.round(json!({}));
    }
    assert_ne!(play.asked().unwrap().key, asked.key);
}

/// What sets the count back, tried in the fourth round, and what does not.
#[test]
fn only_a_question_or_a_criterion_for_the_first_time_is_progress() {
    let close = |id: &str| json!({"questions": [{"id": id, "text": "", "open": false}]});
    let at_once = json!({"questions": [{"id": "new", "text": "Why?", "open": false}]});
    let open_again = json!({"questions": [{"id": "q", "text": "", "open": true}]});
    for (what, before, now, is_progress) in [
        ("a question closed late", json!({}), close("q"), true),
        ("a criterion met", json!({}), json!({"met": [2]}), true),
        (
            "the second criterion",
            json!({"met": [1]}),
            json!({"met": [1, 2]}),
            true,
        ),
        ("nothing", json!({}), json!({}), false),
        (
            "the same criterion",
            json!({"met": [1]}),
            json!({"met": [1]}),
            false,
        ),
        (
            "no such criterion",
            json!({}),
            json!({"met": [-1, 0, 1.5, "2", 3, 99]}),
            false,
        ),
        ("opened and closed at once", json!({}), at_once, false),
        ("closed again", close("q"), open_again, false),
    ] {
        let mut play = Play::new(json!({"stall": 3}));
        begin(&mut play);
        play.round(before.clone());
        if before != json!({}) {
            // That was progress, and taking it back is none.
            play.round(json!({"met": []}));
        }
        play.round(json!({}));
        assert!(play.asked().is_none(), "{what}");
        play.round(now);
        assert_eq!(play.asked().is_none(), is_progress, "{what}");
    }
    // Opened, and closed again after it was closed before.
    let mut play = Play::new(json!({"stall": 2}));
    begin(&mut play);
    play.round(close("q"));
    play.round(json!({"questions": [{"id": "q", "text": "", "open": true}]}));
    play.round(close("q"));
    assert!(play.asked().is_some());
}

/// Workers that end one after the other make one round, however often the coordinator looks.
#[test]
fn a_round_is_over_when_all_its_results_are_read() {
    let mut play = Play::new(json!({"stall": 1, "at_once": 5}));
    let ids = ["a", "b", "c", "d"];
    let pieces: Vec<Value> = ids
        .iter()
        .map(|id| piece(id, &format!("@{id}"), &[]))
        .collect();
    play.plans(json!({"pieces": pieces}));
    for id in &ids[..3] {
        play.end(
            &format!("@{id} {id}"),
            json!({"summary": "Nothing.", "not_done": []}),
        );
        assert!(!play.brief().contains(NEWS));
        play.plans(json!({"plan": "Wait."}));
        assert!(play.asked().is_none(), "{id}");
    }
    play.end("@d d", json!({"summary": "Nothing.", "not_done": []}));
    assert!(play.brief().contains(NEWS));
    // A reply that cannot be used is no round.
    play.plans(json!("hm"));
    assert!(play.asked().is_none());
    assert!(play.brief().contains(NEWS));
    play.plans(json!({"pieces": [piece("e", "@e", &[])]}));
    assert!(play.asked().is_some());
}

#[test]
fn a_swarm_that_asks_lets_its_workers_end_and_fail_closes_it() {
    for source in [ResolutionSource::Operator, ResolutionSource::Policy] {
        let mut play = Play::new(json!({"stall": 1}));
        play.plans(json!({"pieces": [piece("a", "@a", &[])]}));
        play.end("@a a", json!({"summary": "Nothing.", "not_done": []}));
        // It is woken for `a`; `slow` and `more` come with this reply, and the question too.
        play.plans(json!({"pieces": [piece("slow", "@slow", &[])]}));
        play.answer(Decision::Rerun, ResolutionSource::Operator);
        play.end("@slow slow", json!({"summary": "Nothing.", "not_done": []}));
        play.plans(json!({"plan": "Out of ideas.", "pieces": [piece("more", "@m", &[])]}));
        assert!(play.asked().is_some());
        play.answer(Decision::Fail, source);
        let closed = play.closed();
        assert_eq!(closed.outcome, SwarmOutcome::Stuck);
        let who = match source {
            ResolutionSource::Operator => ", and you ended it",
            ResolutionSource::Policy => ", and the run was started with --on-unknown fail",
        };
        assert!(closed.reason.ends_with(who), "{}", closed.reason);
        assert_eq!(closed.result["plan"], "Out of ideas.");
        assert_eq!(closed.result["pieces"][2]["outcome"], Value::Null);
    }
}

/// A worker of the next round is still at work when the swarm asks. It ends, nothing starts, and its
/// result is new to the coordinator once the person has answered.
#[test]
fn a_worker_that_ends_while_the_swarm_asks_is_read_afterwards() {
    let nothing = || json!({"summary": "Nothing.", "not_done": []});
    let mut play = Play::new(json!({"stall": 1}));
    play.plans(json!({"pieces": [piece("a", "@a", &[]), piece("b", "@b", &[])]}));
    play.end("@a a", nothing());
    play.plans(json!({"pieces": [piece("slow", "@slow", &[])]}));
    assert!(play.asked().is_none(), "b is still out");
    play.end("@b b", nothing());
    play.plans(json!({"pieces": [piece("more", "@m", &[])]}));
    assert_eq!(play.asked().unwrap().held, ["more"]);
    assert_eq!(play.labels(), ["@slow slow"]);
    play.end(
        "@slow slow",
        json!({"summary": "It is slow.", "not_done": []}),
    );
    assert!(play.labels().is_empty() && play.asked().is_some());
    play.answer(Decision::Rerun, ResolutionSource::Operator);
    assert_eq!(play.labels(), ["coordinator #4", "@m more"]);
    let news = play.running[0]
        .prompt
        .split("## New results")
        .nth(1)
        .unwrap();
    assert!(news.contains("It is slow."), "{news}");
}

/// The coordinator says that it is done while a worker is still out. It ends at its next turn, so
/// there is nothing to ask.
#[test]
fn a_swarm_that_says_done_is_not_asked_about() {
    let nothing = || json!({"summary": "Nothing.", "not_done": []});
    let mut play = Play::new(json!({"stall": 1}));
    play.plans(json!({"pieces": [piece("a", "@a", &[]), piece("b", "@b", &[])]}));
    play.end("@a a", nothing());
    play.plans(json!({"pieces": [piece("slow", "@slow", &[])]}));
    play.end("@b b", nothing());
    play.plans(json!({"done": true, "answer": "It is a."}));
    assert!(play.asked().is_none());
    play.end("@slow slow", nothing());
    play.plans(json!({"done": true, "answer": "It is a."}));
    assert_eq!(play.closed().outcome, SwarmOutcome::Done);
}

/// It says done, and then goes on after all. The question was only put off.
#[test]
fn saying_done_does_not_avoid_the_question() {
    let nothing = || json!({"summary": "Nothing.", "not_done": []});
    let mut play = Play::new(json!({"stall": 1}));
    play.plans(json!({"pieces": [piece("a", "@a", &[]), piece("b", "@b", &[])]}));
    play.end("@a a", nothing());
    play.plans(json!({"pieces": [piece("c", "@c", &[]), piece("d", "@d", &[])]}));
    play.end("@b b", nothing());
    play.plans(json!({"done": true, "answer": "It is a."}));
    assert!(play.asked().is_none());
    play.end("@c c", nothing());
    play.plans(json!({"pieces": [piece("e", "@e", &[])]}));
    assert_eq!(play.asked().unwrap().held, ["e"], "d is still out");
}

/// Another budget is a wish to go on, so the count begins again.
#[test]
fn a_larger_budget_begins_the_count_again() {
    let left = |tokens_total, tokens_spent| BudgetSnapshot {
        tokens_total: Some(tokens_total),
        tokens_spent,
        ..BudgetSnapshot::default()
    };
    let charter = charter(json!({"stall": 1}));
    let (mut swarm, _) = Swarm::open_with(1, vec![], charter, Some(left(1000, 0)));
    let mut ends = |turn, spent, says| {
        swarm.read_budget(Some(spent));
        swarm.update(turn, &AgentOutcome::Completed(says));
        assert!(swarm.asking().is_none(), "{turn}");
    };
    ends(
        1,
        left(1000, 100),
        json!({"pieces": [piece("a", "@a", &[])]}),
    );
    ends(2, left(1000, 800), json!({"summary": "Nothing."}));
    // A round without progress, and the last work there is money for.
    ends(
        3,
        left(1000, 900),
        json!({"pieces": [piece("b", "@b", &[])]}),
    );
    ends(4, left(1000, 950), json!({"answer": "Half."}));
    let actions = swarm.change_budget(left(10_000, 950));
    let Some(Action::Start(request)) = actions.iter().find(|a| matches!(a, Action::Start(_)))
    else {
        panic!("{actions:?}")
    };
    assert!(!request.prompt.contains(NEWS));
    swarm.read_budget(Some(left(10_000, 1000)));
    swarm.update(5, &AgentOutcome::Completed(json!({"plan": "Wait for b."})));
    assert!(swarm.asking().is_none(), "b is still at work");
}

/// With only a final turn left there is nothing to decide.
#[test]
fn nobody_is_asked_before_a_final_turn() {
    let mut play = Play::new(json!({"stall": 1, "turns": 4}));
    play.plans(json!({"pieces": [piece("a", "@a", &[])]}));
    play.end("@a a", json!({"summary": "Nothing.", "not_done": []}));
    play.plans(json!({"questions": [{"id": "q", "text": "Why?", "open": true}], "plan": "Wait."}));
    // That reply could not be used: it hands out nothing. The next turn is the final one.
    assert!(play.asked().is_none());
    assert_eq!(play.labels(), ["coordinator #3"]);
    let left = |tokens_spent| BudgetSnapshot {
        tokens_total: Some(1000),
        tokens_spent,
        ..BudgetSnapshot::default()
    };
    let (mut swarm, _) = Swarm::open_with(1, vec![], charter(json!({"stall": 1})), Some(left(0)));
    let mut says = |turn, spent, says| {
        swarm.read_budget(Some(left(spent)));
        let actions = swarm.update(turn, &AgentOutcome::Completed(says));
        assert!(swarm.asking().is_none());
        actions
    };
    says(1, 100, json!({"pieces": [piece("a", "@a", &[])]}));
    says(2, 800, json!({"summary": "Nothing."}));
    let actions = says(3, 900, json!({"pieces": [piece("b", "@b", &[])]}));
    let Some(Action::Start(request)) = actions.last() else {
        panic!("{actions:?}")
    };
    assert!(request.prompt.contains("## This is your final turn"));
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    /// Something runs, or the swarm asks, or it is closed. And the same deliveries give the same
    /// actions, the answers among them.
    #[test]
    fn a_swarm_that_asks_never_hangs(
        stall in 1u32..5,
        turns in 4u32..40,
        script in prop::collection::vec((any::<u8>(), 0u8..12), 0..80),
    ) {
        let play = |script: &[(u8, u8)]| {
            let (mut swarm, first) = Swarm::open(1, vec![], charter(json!({"stall": stall, "turns": turns})));
            let (mut all, mut running) = (vec![first], Vec::new());
            for step in 0.. {
                for action in all.last().unwrap() {
                    if let Action::Start(request) = action {
                        running.push(*request.swarm.clone().unwrap());
                    }
                }
                if let Some(Action::Close(_)) = all.last().unwrap().last() {
                    assert!(running.is_empty());
                    return all;
                }
                assert!(step < 200);
                let (pick, what) = script.get(step).copied().unwrap_or((0, 1));
                if swarm.asking().is_some() && (running.is_empty() || what % 2 == 0) {
                    let answer = if what < 3 { Decision::Fail } else { Decision::Rerun };
                    all.push(swarm.answered(answer, ResolutionSource::Operator));
                    continue;
                }
                assert!(!running.is_empty(), "nothing runs and nobody is asked");
                let turn = running.remove(pick as usize % running.len());
                let says = if turn.piece.is_some() {
                    json!({"summary": "Seen."})
                } else {
                    let id = format!("p{step}");
                    let mut says = json!({"questions": [], "met": [], "pieces": [piece(&id, &format!("@w{}", what % 3), &[])]});
                    match what {
                        0 => says = json!({"done": true, "answer": "It is so."}),
                        1 => says = json!({"plan": "Wait."}),
                        2 => says["met"] = json!([1]),
                        3 => says["questions"] = json!([{"id": "q", "text": "Why?", "open": true}]),
                        4 => says["questions"] = json!([{"id": "q", "text": "Why?", "open": false}]),
                        5 => says = json!("hm"),
                        _ => {}
                    }
                    says
                };
                all.push(swarm.update(turn.session, &AgentOutcome::Completed(says)));
            }
            unreachable!()
        };
        prop_assert_eq!(play(&script), play(&script));
    }
}

/// The swarm asks after its first round, when `b` was handed out.
fn asking() -> (Harness, String) {
    let swarm = SWARM.replace("{at_once: 3}", "{at_once: 3, stall: 1}");
    let script = source(&format!("return {swarm};"));
    let rules = vec![
        rule("coordinator #1", &plan(&[piece("a", "@a", &[])]), 0, None),
        rule("@a a", &found("Not a."), 0, None),
        rule("coordinator #2", &plan(&[piece("b", "@b", &[])]), 0, None),
        rule("@b b", &found("It is b."), 0, None),
        rule("coordinator #3", &done("It is b."), 0, None),
    ];
    (swarm_run(&script, rules), script)
}
fn open_question(harness: &Harness) -> Option<ParkedCall> {
    let mut parked = replay_parked(&harness.dir).ok()?;
    assert!(parked.len() <= 1);
    parked.pop().map(|(_, call)| call)
}
fn answer(harness: &Harness, answer: Resolution) {
    let asked = open_question(harness).unwrap();
    let dir = &harness.dir;
    dir.request_resolution(&asked.key, asked.attempt, asked.episode, answer)
        .unwrap();
}
/// Run until the end, until it was killed after so many lines, or until it waits for the person.
async fn go(harness: &Harness, script: &str, lines: usize) -> Option<RunOutcome> {
    let waits = until_recorded(&harness.dir, || {
        open_question(harness).is_some_and(|asked| {
            let file = format!("resolutions/{}.0.{}.json", asked.key, asked.episode);
            !harness.dir.path().join(file).exists()
        })
    });
    tokio::select! {
        biased;
        ended = drive(harness, script, lines) => ended,
        () = async { waits.await; tokio::time::sleep(std::time::Duration::from_secs(5)).await } => None,
    }
}
fn questions(harness: &Harness) -> (usize, usize) {
    let lines = harness.records();
    let count = |is: fn(&Record) -> bool| lines.iter().filter(|line| is(&line.record)).count();
    (
        count(|r| matches!(r, Record::HostStarted { .. })),
        count(|r| matches!(r, Record::HostFinished { .. })),
    )
}
const WHOLE: usize = usize::MAX;

#[test]
fn an_open_question_is_asked_once_across_a_resume() {
    for answered in [false, true] {
        for lines in 1..45 {
            paused(async {
                let what = format!("killed after {lines} lines, with an answer: {answered}");
                let (harness, script) = asking();
                if !answered {
                    assert!(go(&harness, &script, lines).await.is_none(), "{what}");
                }
                assert!(go(&harness, &script, WHOLE).await.is_none(), "{what}");
                assert_eq!(questions(&harness), (1, 0), "{what}");
                let asked = open_question(&harness).unwrap();
                assert_eq!((asked.label.as_str(), asked.episode), ("swarm 1", 0));
                assert_eq!(asked.cause.as_str(), "stalled");
                answer(&harness, Resolution::Rerun);
                if answered {
                    go(&harness, &script, lines).await;
                }
                let ended = go(&harness, &script, WHOLE).await;
                assert!(
                    matches!(&ended, Some(RunOutcome::Completed { result }) if result["answer"] == "It is b."),
                    "{what}: {ended:?}"
                );
                assert_eq!(questions(&harness), (1, 1), "{what}");
                assert_eq!(super::swarm_journal::asked(&harness).len(), 5, "{what}");
                assert!(
                    super::swarm_journal::asked(&harness)
                        .values()
                        .all(|times| *times == 1),
                    "{what}"
                );
                let path = harness.dir.path().join("board.jsonl");
                let board = std::fs::read_to_string(&path).unwrap();
                assert_eq!(board.matches(r#""type":"asked""#).count(), 1, "{what}");
                std::fs::remove_file(&path).unwrap();
                drop(open(&harness, &script).await);
                assert_eq!(std::fs::read_to_string(&path).unwrap(), board, "{what}");
            });
        }
    }
}

/// To end the run is no answer, so the next resume asks again. To end the swarm is one.
#[test]
fn abort_asks_again_on_a_resume_and_fail_does_not() {
    paused(async {
        let (harness, script) = asking();
        assert!(go(&harness, &script, WHOLE).await.is_none());
        answer(&harness, Resolution::Abort);
        let ended = go(&harness, &script, WHOLE).await;
        assert!(
            matches!(&ended, Some(RunOutcome::Aborted { reason }) if reason.contains("operator")),
            "{ended:?}"
        );
        assert!(go(&harness, &script, WHOLE).await.is_none());
        assert_eq!(open_question(&harness).unwrap().episode, 1);
        // An answer to the question that was dropped does nothing.
        let asked = open_question(&harness).unwrap();
        harness
            .dir
            .request_resolution(&asked.key, 0, 0, Resolution::Rerun)
            .unwrap();
        assert!(go(&harness, &script, WHOLE).await.is_none());
        answer(&harness, Resolution::Fail);
        for _ in 0..2 {
            let ended = go(&harness, &script, WHOLE).await;
            let Some(RunOutcome::Completed { result }) = ended else {
                panic!("{ended:?}")
            };
            assert_eq!(result["status"], "stuck");
        }
        assert_eq!(questions(&harness), (2, 2));
    });
}

/// The answers cannot be read any more. The run ends, as it does for a parked agent, and does not
/// wait for good. The harness stops at the error of the journal, which is what ended the run.
#[test]
#[should_panic(expected = "No such file or directory")]
fn a_question_ends_with_the_journal() {
    paused(async {
        let (harness, script) = asking();
        let breaks = async {
            until_recorded(&harness.dir, || open_question(&harness).is_some()).await;
            std::fs::remove_dir_all(harness.dir.path().join("resolutions")).unwrap();
        };
        let ended = beside(breaks, async {
            tokio::select! {
                ended = drive(&harness, &script, WHOLE) => panic!("{ended:?}"),
                () = a_minute() => panic!("it still waits"),
            }
        });
        ended.await;
    });
}

/// A kill came between the line of the answer and the end of its file. The answer counts, and
/// nobody is told that it does not.
#[test]
fn an_answer_that_was_taken_is_not_called_late() {
    paused(async {
        let (harness, script) = asking();
        assert!(go(&harness, &script, WHOLE).await.is_none());
        let asked = open_question(&harness).unwrap();
        answer(&harness, Resolution::Rerun);
        assert!(go(&harness, &script, WHOLE).await.is_some());
        harness
            .dir
            .request_resolution(&asked.key, 0, 0, Resolution::Rerun)
            .unwrap();
        let opened = RunJournal::open(harness.dir.clone(), &script).await;
        let (_, _, warnings) = opened.unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
    });
}

/// Nobody waits for an answer once the run or the swarm has ended, and a resume waits again.
#[test]
fn a_question_is_open_only_while_somebody_waits_for_the_answer() {
    let (harness, script) = asking();
    paused(async {
        assert!(go(&harness, &script, WHOLE).await.is_none());
    });
    let records: Vec<Record> = harness.records().into_iter().map(|l| l.record).collect();
    let ended = |kind: Value, budget: Value| -> Record {
        serde_json::from_value(json!({"t": "engine", "event": {"event": "agent_finished",
            "call_id": {"digest": "d", "occurrence": 0}, "completion_seq": 9, "outcome": kind, "budget": budget}}))
        .unwrap()
    };
    let budget = serde_json::to_value(BudgetSnapshot::default()).unwrap();
    let finished = || -> Record {
        serde_json::from_value(json!({"t": "run_finished", "outcome": "completed",
            "summary": {"completed": 0, "failed": 0, "skipped": 0, "parked": 0, "unfinished": 0}}))
        .unwrap()
    };
    for (what, record, is_open) in [
        ("the run ended", finished(), false),
        (
            "a turn could not start",
            ended(
                json!({"kind": "not_started", "reason": "r"}),
                budget.clone(),
            ),
            false,
        ),
        (
            "the budget stopped a turn",
            ended(json!({"kind": "stopped", "reason": "r"}), budget.clone()),
            false,
        ),
        (
            "a worker ended",
            ended(json!({"kind": "completed"}), budget),
            true,
        ),
        (
            "an agent beside it was stopped",
            ended(json!({"kind": "stopped", "reason": "r"}), Value::Null),
            true,
        ),
    ] {
        let mut question = OpenQuestion::default();
        for record in records.iter().chain([&record]) {
            question.apply(record);
        }
        assert_eq!(question.get().is_some(), is_open, "{what}");
        question.apply(&Record::RunResumed {
            script_sha256: String::new(),
            resume_count: 1,
            budget_tokens: None,
        });
        assert!(question.get().is_some(), "{what}, and then resumed");
    }
}
