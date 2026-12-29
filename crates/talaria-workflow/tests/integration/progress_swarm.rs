//! What the board says about a swarm, at any moment of it.
use crate::{
    swarm_rules::{play, says},
    swarm_story::{self as story, Story, Teller, charter, found, plans, shutdown},
};
use proptest::prelude::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use talaria_workflow::{
    engine::AgentOutcome,
    progress::{
        RunProgress,
        swarm::{Board, Boards, Ended, Standing, Tally, at_round},
    },
    swarm::{
        SwarmOutcome,
        board::{Line, Post},
        notes::Reader,
        state::Action,
    },
};

fn boards(told: &Story, what: &str) -> (Boards, RunProgress) {
    let (lines, records, _) = told.at(what);
    (
        Boards::read(lines),
        RunProgress::from_records(&told.manifest, records),
    )
}

fn standings(board: &Board, agents: Option<&RunProgress>) -> BTreeMap<String, Standing> {
    board
        .pieces
        .iter()
        .map(|piece| (piece.id.clone(), board.standing(piece, agents)))
        .collect()
}

/// A line as another version of Talaria may write it.
fn line(value: Value) -> Line {
    serde_json::from_value(value).unwrap()
}

#[test]
fn a_swarm_is_read_from_its_board() {
    let told = shutdown();
    let (all, _) = boards(&told, "coordinator #9");
    let [board] = all.swarms.as_slice() else {
        panic!("{} swarms", all.swarms.len());
    };
    assert_eq!(board.number, 1);
    assert_eq!(
        board.charter.as_ref().unwrap().goal,
        "Find out why the shutdown test sometimes hangs for 90 seconds."
    );
    assert_eq!(board.rounds.len(), 9);
    assert_eq!(
        board.rounds[8].plan,
        "The cause is proved. One last piece puts the three results together."
    );
    let open: Vec<_> = board.rounds[8]
        .questions
        .iter()
        .map(|q| (q.id.as_str(), q.open))
        .collect();
    assert_eq!(open, [("cause", false), ("spread", true)]);
    let rounds: Vec<_> = board
        .pieces
        .iter()
        .map(|p| (p.id.as_str(), p.round))
        .collect();
    assert_eq!(
        rounds,
        [
            ("hang", 1),
            ("pool", 1),
            ("history", 1),
            ("wait", 3),
            ("times", 3),
            ("test", 5),
            ("force", 6),
            ("copies", 6),
            ("timer", 7),
            ("logger", 7),
            ("proof", 9)
        ]
    );
    let test = board.piece("test").unwrap();
    assert_eq!(
        (test.worker.as_str(), test.from.as_str()),
        ("@curlew", "times")
    );
    assert_eq!(test.calls.len(), 1);
    assert_eq!(
        test.report.as_ref().unwrap().not_done,
        ["The last 12 of the 50 runs."]
    );
    assert!(board.piece("proof").unwrap().calls.is_empty());
    assert!(board.piece("nothing").is_none());
    assert_eq!(board.ended, None);
}

#[test]
fn what_a_piece_is_doing_needs_the_board_and_the_journal() {
    use Standing::*;
    let told = shutdown();
    let (all, agents) = boards(&told, "@dunlin timer lost");
    let board = &all.swarms[0];
    let live = standings(board, Some(&agents));
    let expected = [
        ("copies", Done),
        ("force", Working),
        ("hang", Done),
        ("history", Done),
        ("logger", Working),
        ("pool", Done),
        ("test", CutShort),
        ("timer", NeedsYou),
        ("times", Done),
        ("wait", Done),
    ];
    assert_eq!(live, expected.map(|(id, is)| (id.to_owned(), is)).into());
    assert_eq!(
        board.tally(Some(&agents)),
        Tally {
            total: 10,
            done: 7,
            cut_short: 1,
            working: 2,
            needs_you: 1,
            ..Tally::default()
        }
    );
    // The board alone knows that all three were handed out, and no more.
    assert_eq!(standings(board, None)["timer"], Working);
    assert_eq!(board.coordinator(Some(&agents)), Waiting);

    // The last piece needs two that are still out.
    let (all, agents) = boards(&told, "coordinator #9");
    assert_eq!(standings(&all.swarms[0], Some(&agents))["proof"], Waiting);
    let (all, agents) = boards(&told, "@curlew test");
    let board = &all.swarms[0];
    assert_eq!(board.coordinator(Some(&agents)), Working);
    assert_eq!(board.coordinator(None), Waiting);
}

#[test]
fn a_piece_that_was_handed_out_waits_for_its_agent() {
    let told = shutdown();
    let (lines, records, _) = told.at("coordinator #1");
    let board = Boards::read(lines).swarms.remove(0);
    // The journal as it was before the first worker's call was written down.
    let started = records
        .iter()
        .position(|r| serde_json::to_string(r).unwrap().contains("@heron hang"))
        .unwrap();
    let agents = RunProgress::from_records(&told.manifest, &records[..started]);
    assert_eq!(standings(&board, Some(&agents))["hang"], Standing::Queued);
    // Nobody works yet. The budget may still refuse them.
    let tally = board.tally(Some(&agents));
    assert_eq!((tally.queued, tally.working), (tally.total, 0));
    // The gateway took its turn, and a journal says no more of it than that.
    let taken = records[started..]
        .iter()
        .position(|record| serde_json::to_value(record).unwrap()["t"] == "turn_admitted");
    let agents = RunProgress::from_records(&told.manifest, &records[..=started + taken.unwrap()]);
    assert_eq!(standings(&board, Some(&agents))["hang"], Standing::Working);
}

#[test]
fn a_piece_without_a_free_place_waits() {
    let mut told = Teller::open("small", charter("Find it.", &["It is known."], 1));
    let piece = |id: &str, worker: &str| {
        json!({"piece": id, "worker": worker, "title": "Look", "from": "goal", "needs": [],
            "why": "Because.", "brief": "Look.", "done_when": "It is seen."})
    };
    let pieces = json!([piece("a", "@heron"), piece("b", "@plover")]);
    told.end(
        1.0,
        "coordinator #1",
        1_000,
        plans("Look.", json!([]), pieces),
    );
    let told = told.stop();
    let (all, agents) = boards(&told, "coordinator #1");
    let standings = standings(&all.swarms[0], Some(&agents));
    assert_eq!(
        (standings["a"], standings["b"]),
        (Standing::Working, Standing::Waiting)
    );
}

/// A limit ends an agent and not its piece. While no model is open the piece waits, and the person
/// must not read that it failed.
#[test]
fn a_piece_waits_while_every_model_is_closed() {
    let mut told = story::workers_with(&[("alder", "nous"), ("birch", "openrouter")]);
    told.cut_off(4.0, "@wren p", "rate_limit", None);
    told.cut_off(5.0, "@wren p (try 2)", "rate_limit", None);
    let told = told.goes_on(6.0);
    let (all, agents) = boards(&told, "now");
    let board = &all.swarms[0];
    assert_eq!(board.piece("p").unwrap().report, None);
    let standings = standings(board, Some(&agents));
    assert_eq!(standings["p"], Standing::Waiting);
    let tally = board.tally(Some(&agents));
    assert_eq!((tally.waiting, tally.failed), (1, 0));
    let reading = board
        .reading(&Reader::Worker("@wren".into()), &agents)
        .unwrap();
    assert_eq!(reading.when, "@wren reads it in its next turn.");

    // With one model the runner says that the piece failed, and that stays.
    let mut told = story::one_model();
    told.cut_off(4.0, "@wren p", "rate_limit", None);
    let (all, agents) = boards(&told.goes_on(5.0), "now");
    let standings = self::standings(&all.swarms[0], Some(&agents));
    assert_eq!(standings["p"], Standing::Failed);
}

#[test]
fn the_end_of_a_swarm_settles_every_piece() {
    let told = shutdown();
    let (all, agents) = boards(&told, "finished");
    let board = &all.swarms[0];
    assert_eq!(board.coordinator(Some(&agents)), Standing::Done);
    assert_eq!(
        board.tally(Some(&agents)),
        Tally {
            total: 11,
            done: 11,
            cut_short: 1,
            ..Tally::default()
        }
    );
    let ended = board.ended.as_ref().unwrap();
    assert_eq!(ended.outcome, SwarmOutcome::Done);
    assert!(ended.answer.starts_with("The queue checks its count"));

    // Stuck after three turns nobody could use, with a piece that never started.
    let mut told = Teller::open("stuck", charter("Find it.", &["It is named."], 1));
    told.end(1.0, "coordinator #1", 10, plans("Go.", json!([]), json!([
        {"piece": "a", "worker": "@a", "title": "A", "why": "w", "from": "goal", "needs": [], "brief": "b", "done_when": "d"},
        {"piece": "b", "worker": "@b", "title": "B", "why": "w", "from": "goal", "needs": [], "brief": "b", "done_when": "d"},
    ])));
    told.end(
        2.0,
        "@a a",
        10,
        AgentOutcome::Failed {
            reason: "the model stopped answering".into(),
        },
    );
    for turn in 2..=4 {
        told.end(
            f64::from(turn) + 1.0,
            &format!("coordinator #{turn}"),
            10,
            AgentOutcome::Skipped,
        );
    }
    let told = told.finish(6.0, "failed");
    let (all, agents) = boards(&told, "finished");
    let board = &all.swarms[0];
    assert_eq!(board.coordinator(Some(&agents)), Standing::Failed);
    let live = standings(board, Some(&agents));
    assert_eq!(live["a"], Standing::Failed);
    assert_eq!(live["b"], Standing::NeverStarted);
    assert!(
        board.rounds[3]
            .refused
            .as_ref()
            .unwrap()
            .contains("skipped")
    );
    assert_eq!(board.rounds[3].plan, "Go.");
    let Some(Ended {
        outcome: SwarmOutcome::Stuck,
        ..
    }) = &board.ended
    else {
        panic!("{:?}", board.ended);
    };
}

#[test]
fn a_turn_the_budget_stopped_is_not_working() {
    let mut told = Teller::open("stopped", charter("Find it.", &["It is named."], 2));
    told.end(1.0, "coordinator #1", 10, plans("Go.", json!([]), json!([
        {"piece": "a", "worker": "@a", "title": "A", "why": "w", "from": "goal", "needs": [], "brief": "b", "done_when": "d"},
    ])));
    told.end(
        2.0,
        "@a a",
        10,
        AgentOutcome::Stopped {
            reason: "the budget is used up".into(),
        },
    );
    let told = told.finish(2.1, "budget_exhausted");
    let (all, agents) = boards(&told, "finished");
    assert_eq!(
        standings(&all.swarms[0], Some(&agents))["a"],
        Standing::Stopped
    );
}

/// The swarm does not hear of a turn that no agent got, and a resume starts it again. So it is not
/// a failed piece, whatever the journal calls its call.
#[test]
fn a_turn_that_no_agent_got_is_stopped_until_a_resume() {
    let look = |id: &str, worker: &str| {
        json!({"piece": id, "worker": worker, "title": "Look", "from": "goal", "needs": [],
            "why": "Because.", "brief": "Look.", "done_when": "It is seen."})
    };
    let begun = |held_up: &str| {
        let mut told = Teller::open("held up", charter("Find it.", &["It is known."], 2));
        told.holds_up(held_up);
        let two = json!([look("a", "@heron"), look("b", "@plover")]);
        told.end(1.0, "coordinator #1", 1_000, plans("Look.", json!([]), two));
        told
    };
    let mut told = begun("@heron a");
    told.gives_up(2.0, "the gateway's queue is full");
    told.breaks_off(3.0, "failed");
    let told = told.resumes(10.0, "@heron a");
    // The other one is at work still, so the run goes on for a while.
    let (all, agents) = boards(&told, "@heron a given up");
    let states = standings(&all.swarms[0], Some(&agents));
    assert_eq!(states["a"], Standing::Stopped);
    assert_eq!(states["b"], Standing::Working);
    assert_eq!(
        agents.not_started(1, Some("a")),
        Some("the gateway's queue is full")
    );
    assert_eq!(agents.not_started(1, Some("b")), None);
    assert_eq!(agents.not_started(1, None), None);
    let (all, agents) = boards(&told, "resumed");
    assert_eq!(
        standings(&all.swarms[0], Some(&agents))["a"],
        Standing::Working
    );
    assert_eq!(agents.not_started(1, Some("a")), None);

    let mut told = begun("coordinator #2");
    told.end(2.0, "@heron a", 500, found("Seen."));
    told.gives_up(3.0, "the gateway refused the session");
    let (all, agents) = boards(&told.stop(), "coordinator #2 given up");
    let board = &all.swarms[0];
    assert_eq!(board.coordinator(Some(&agents)), Standing::Stopped);
    assert_eq!(
        agents.not_started(1, None),
        Some("the gateway refused the session")
    );
}

#[test]
fn an_earlier_round_is_the_board_as_it_was_then() {
    let told = shutdown();
    let all = &told.board;
    assert_eq!(at_round(all, 1, 0).len(), 1);
    assert!(
        Boards::read(at_round(all, 1, 0)).swarms[0]
            .rounds
            .is_empty()
    );
    for round in 1..=12 {
        let board = Boards::read(at_round(all, 1, round)).swarms.remove(0);
        assert_eq!(board.rounds.len(), round);
        assert!(board.pieces.iter().all(|piece| piece.round <= round));
        assert_eq!(board.ended.is_some(), round == 12);
    }
    assert_eq!(at_round(all, 1, 12).len(), all.len());
    assert_eq!(at_round(all, 1, 99).len(), all.len());
    assert_eq!(at_round(all, 7, 0).len(), all.len());
}

#[test]
fn members_keep_the_order_in_which_they_joined() {
    let told = shutdown();
    let members = |board: &Board| -> Vec<(String, Vec<String>)> {
        let ids = |pieces: Vec<usize>| {
            let ids = pieces.into_iter().map(|at| board.pieces[at].id.clone());
            ids.collect()
        };
        let members = board.members().into_iter();
        members
            .map(|member| (member.name.to_owned(), ids(member.pieces)))
            .collect()
    };
    let (all, _) = boards(&told, "finished");
    let all = members(all.swarms.last().unwrap());
    let pieces = |ids: &[&str]| -> Vec<String> { ids.iter().map(|&id| id.into()).collect() };
    assert_eq!(
        all,
        [
            ("@heron".into(), pieces(&["hang", "wait", "proof"])),
            ("@plover".into(), pieces(&["pool", "force"])),
            ("@kestrel".into(), pieces(&["history", "copies", "logger"])),
            ("@curlew".into(), pieces(&["times", "test"])),
            ("@dunlin".into(), pieces(&["timer"])),
        ]
    );
    for round in 0..=12 {
        let then = Boards::read(at_round(&told.board, 1, round));
        let then = members(then.swarms.last().unwrap());
        for (seat, (name, pieces)) in then.iter().enumerate() {
            assert_eq!(*name, all[seat].0, "round {round}");
            assert!(all[seat].1.starts_with(pieces), "round {round}");
        }
    }
}

#[test]
fn a_result_belongs_to_the_round_in_which_it_came() {
    let (boards, _) = boards(&shutdown(), "finished");
    let board = boards.swarms.last().unwrap();
    let round = |id: &str| board.piece(id).unwrap().report.as_ref().unwrap().round;
    // The first came while the first round was the latest, and the other two after the second.
    assert_eq!(["history", "hang", "pool"].map(round), [1, 2, 2]);
}

#[test]
fn swarms_of_one_run_stay_apart() {
    let mut told = Teller::open("two", charter("First.", &["Named."], 2));
    let piece = json!([{"piece": "a", "worker": "@a", "title": "A", "why": "w", "from": "goal", "needs": [], "brief": "b", "done_when": "d"}]);
    let answer = story::done(json!({"plan": "Done.", "done": true, "answer": "It."}));
    told.end(
        1.0,
        "coordinator #1",
        10,
        plans("One.", json!([]), piece.clone()),
    );
    told.end(2.0, "@a a", 10, found("Seen."));
    told.end(3.0, "coordinator #2", 10, answer);
    told.open_next(4.0, charter("Second.", &["Named."], 2));
    told.end(5.0, "coordinator #1", 10, plans("Two.", json!([]), piece));
    let told = told.stop();
    let all = Boards::read(&told.board);
    let goals: Vec<_> = all
        .swarms
        .iter()
        .map(|b| (b.number, b.charter.as_ref().unwrap().goal.as_str()))
        .collect();
    assert_eq!(goals, [(1, "First."), (2, "Second.")]);
    // Both have a piece with the same name, and one of them is still at work.
    let agents = RunProgress::from_records(&told.manifest, &told.journal);
    let first = all.swarm(1).unwrap();
    let second = all.swarm(2).unwrap();
    assert_eq!(standings(first, Some(&agents))["a"], Standing::Done);
    assert_eq!(standings(second, Some(&agents))["a"], Standing::Working);
    assert_eq!(first.coordinator(Some(&agents)), Standing::Done);
    assert_eq!(second.coordinator(Some(&agents)), Standing::Waiting);
    assert_eq!(first.rounds.len(), 2);
    // Looking back in the second one leaves the first as it ended.
    assert_eq!(
        Boards::read(at_round(&told.board, 2, 0)).swarm(1),
        Some(first)
    );
}

#[test]
fn a_line_of_an_unknown_type_is_kept_out() {
    let told = shutdown();
    let (lines, _, _) = told.at("coordinator #9");
    let known = Boards::read(lines);
    let mut mixed: Vec<Line> = Vec::new();
    for known in lines {
        mixed.push(line(
            json!({"v": 2, "n": known.n * 2 - 1, "swarm": 1, "after": null, "by": "@heron",
            "type": "mention", "text": "Hello", "to": ["everyone"], "piece": {"nested": true}}),
        ));
        mixed.push(Line {
            n: known.n * 2,
            ..known.clone()
        });
    }
    let read = Boards::read(&mixed);
    assert_eq!(read.swarms, known.swarms);
    // It says nothing about a swarm that nothing else speaks of either.
    let note =
        line(json!({"v": 2, "n": 1, "swarm": 3, "after": null, "by": "x", "type": "mention"}));
    assert_eq!(note.post, Post::Unknown);
    assert!(Boards::read([&note]).swarms.is_empty());
}

#[test]
fn lines_that_do_not_fit_change_nothing() {
    let told = shutdown();
    let (lines, _, _) = told.at("coordinator #3");
    let known = Boards::read(lines);
    let next = lines.len() as u64 + 1;
    let mut read = known.clone();
    // Seen before.
    read.apply(&lines[2]);
    assert_eq!(read, known);
    let at = |n, post: Value| {
        let mut value = json!({"v": 1, "n": n, "swarm": 1, "after": null, "by": "x"});
        value
            .as_object_mut()
            .unwrap()
            .extend(post.as_object().unwrap().clone());
        line(value)
    };
    // About a piece nobody handed out, or one that already has its name.
    read.apply(&at(
        next,
        json!({"type": "started", "piece": "ghost", "worker": "@x", "try": 1, "call": "c"}),
    ));
    read.apply(&at(next + 1, json!({"type": "result", "piece": "ghost", "outcome": "failed", "summary": "", "not_done": []})));
    read.apply(&at(next + 2, json!({"type": "piece", "piece": "hang", "worker": "@x", "title": "Other", "why": "", "from": "goal", "needs": [], "brief": "", "done_when": ""})));
    assert_eq!(read.swarms[0].pieces, known.swarms[0].pieces);
    // A board that lost its first line still shows what came after it.
    let headless = Boards::read(&lines[1..]);
    assert_eq!(headless.swarms[0].charter, None);
    assert_eq!(headless.swarms[0].pieces, known.swarms[0].pieces);
}

/// The lines a run would have written for these actions.
fn written(actions: &[Vec<Action>]) -> Vec<Line> {
    let mut lines = Vec::new();
    for (step, actions) in actions.iter().enumerate() {
        for action in actions {
            if let Action::Post { by, post } = action {
                lines.push(Line {
                    v: 1,
                    n: lines.len() as u64 + 1,
                    swarm: 1,
                    after: (step > 0).then(|| format!("call-{step}")),
                    by: by.clone(),
                    post: post.clone(),
                });
            }
        }
    }
    lines
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 64, ..ProptestConfig::default() })]

    /// However the lines arrive, the state is the same, and it is what a slow reader of the first
    /// lines finds.
    #[test]
    fn the_first_lines_give_the_state_at_that_moment(
        at_once in 1u32..=6,
        script in prop::collection::vec((any::<u8>(), says()), 0..40),
        cuts in prop::collection::vec(1usize..5, 0..200),
    ) {
        let lines = written(&play(at_once, &script).0);
        let mut single = Boards::default();
        let mut pieces: Vec<(String, usize)> = Vec::new();
        let (mut rounds, mut started, mut ended) = (0, BTreeMap::new(), BTreeMap::new());
        for (n, line) in lines.iter().enumerate() {
            single.apply(line);
            match &line.post {
                Post::Planned { .. } => rounds += 1,
                Post::Piece { piece, .. } => pieces.push((piece.clone(), rounds)),
                Post::Started { piece, call, .. } => { started.insert(piece.clone(), call.clone()); }
                Post::Result { piece, outcome, .. } => { ended.insert(piece.clone(), *outcome); }
                _ => {}
            }
            prop_assert_eq!(&single, &Boards::read(&lines[..=n]));
            let board = &single.swarms[0];
            prop_assert_eq!(board.rounds.len(), rounds);
            prop_assert_eq!(&board.pieces.iter().map(|p| (p.id.clone(), p.round)).collect::<Vec<_>>(), &pieces);
            for piece in &board.pieces {
                prop_assert_eq!(piece.calls.last(), started.get(&piece.id));
                prop_assert_eq!(piece.report.as_ref().map(|r| r.outcome), ended.get(&piece.id).copied());
            }
            let tally = board.tally(None);
            prop_assert_eq!(tally.total, pieces.len());
            prop_assert_eq!(tally.done + tally.failed + tally.skipped, ended.len());
            if board.ended.is_none() {
                prop_assert_eq!(tally.working, started.len() - ended.len());
            }
            prop_assert_eq!(&board.after, &line.after);
        }
        let mut batches = Boards::default();
        let mut rest = lines.as_slice();
        for cut in cuts.into_iter().chain([usize::MAX]) {
            let (now, later) = rest.split_at(cut.min(rest.len()));
            for line in now {
                batches.apply(line);
            }
            rest = later;
        }
        prop_assert_eq!(&batches, &single);
    }
}
