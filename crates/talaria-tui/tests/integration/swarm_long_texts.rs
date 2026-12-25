//! What a run with a real model looks like. Its titles, results and answer are long, and what
//! counts still has to be on the screen.

use crate::{
    swarm_story::{self as story, Teller, approvals, approvals_begin},
    swarm_view::{Seat, answered, budget_gone, notice, one_piece, pretty_eq, stuck},
};
use crossterm::event::KeyCode::{Char, Down, End, Enter, Esc};
use serde_json::json;
use talaria_workflow::{
    engine::AgentOutcome,
    journal::{Record, RecordLine},
    progress::swarm_view::Focus,
};

const SIZES: [(u16, u16); 3] = [(120, 40), (80, 24), (60, 20)];

fn piece(id: &str) -> Focus {
    Focus::Piece(id.into())
}

/// The rows of an open page, without its border, one column at a time.
fn page(seat: &Seat) -> Vec<String> {
    let rows = seat.text();
    let rows = rows.lines().filter_map(|row| row.strip_prefix("││ "));
    let rows: Vec<Vec<_>> = rows
        .map(|row| row.trim_end_matches('│').split(" │ ").collect())
        .collect();
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let column = |at: usize| rows.iter().filter_map(move |row| row.get(at));
    let cells = (0..columns).flat_map(column);
    cells.map(|cell| cell.trim_end().to_owned()).collect()
}

/// The rows of the inspector.
fn inspector(seat: &Seat) -> Vec<String> {
    let rows = seat.text();
    let rows = rows.lines().filter_map(|row| row.split_once("│ │ "));
    rows.map(|(_, row)| row.trim_end_matches('│').trim_end().to_owned())
        .collect()
}

fn row(rows: &[String], words: &str) -> usize {
    let at = rows.iter().position(|row| row.contains(words));
    at.unwrap_or_else(|| panic!("{words}\n{}", rows.join("\n")))
}

#[test]
fn a_run_with_a_real_model_looks_like_this() {
    let told = approvals();
    let mut wide = Seat::first(&told, "finished", 120, 40);
    let comb = include_str!("../snapshots/swarm/long-comb-120x40.txt");
    pretty_eq(&wide.text(), comb);
    wide.press(Enter);
    let answer = include_str!("../snapshots/swarm/long-answer-120x40.txt");
    pretty_eq(&wide.text(), answer);
    wide.go(piece("p1-deferred-race"));
    let result = include_str!("../snapshots/swarm/long-piece-120x40.txt");
    pretty_eq(&wide.text(), result);

    let mut small = Seat::first(&told, "finished", 80, 24);
    small.press(Enter);
    let answer = include_str!("../snapshots/swarm/long-answer-80x24.txt");
    pretty_eq(&small.text(), answer);
    small.go(Focus::Coordinator);
    let said = include_str!("../snapshots/swarm/long-coordinator-80x24.txt");
    pretty_eq(&small.text(), said);

    let mut least = Seat::first(&told, "finished", 60, 20);
    least.press(Enter);
    let answer = include_str!("../snapshots/swarm/long-answer-60x20.txt");
    pretty_eq(&least.text(), answer);
}

/// Whoever opens a page because the inspector cut a text finds that text first.
#[test]
fn a_page_starts_with_what_counts_most() {
    let told = approvals();
    for (width, height) in SIZES {
        let mut seat = Seat::first(&told, "finished", width, height);
        seat.press(Enter);
        for (card, heading, text) in [
            (Focus::Goal, "Answer", "Cause: a stale 'deferred' entry"),
            (piece("p1-deferred-race"), "Result", "CONFIRMED, with one"),
            (
                Focus::Coordinator,
                "What it said last",
                "All three pieces are in",
            ),
        ] {
            seat.go(card);
            let rows = page(&seat);
            assert_eq!(rows[1], heading, "{width}\n{}", seat.text());
            assert!(rows[2..5].join("\n").contains(text), "{}", seat.text());
        }
    }
    // What was asked is beside it where there is room.
    let mut seat = Seat::first(&told, "finished", 120, 40);
    seat.press(Enter);
    for part in ["Goal", "This folder is the source", "Done means"] {
        row(&page(&seat), part);
    }
    seat.go(piece("p1-deferred-race"));
    row(&page(&seat), "Assignment");

    // The inspector starts with it too.
    for (width, height) in &SIZES[..2] {
        let seat = Seat::first(&told, "finished", *width, *height);
        let rows = inspector(&seat);
        assert_eq!(row(&rows, "Answer") + 1, row(&rows, "Cause: a stale"));
        assert!(rows.iter().all(|row| !row.contains("This folder is")));
    }
}

/// The coordinator and its members call pieces and questions by their ids.
#[test]
fn the_ids_that_the_texts_use_are_on_the_screen() {
    let told = approvals();
    for (width, height) in SIZES {
        let mut seat = Seat::first(&told, "finished", width, height);
        seat.go(piece("p3-registry-timing"));
        if width >= 80 {
            row(&inspector(&seat), "piece p3-registry-timing");
        }
        seat.press(Enter);
        let state = &page(&seat)[0];
        assert!(
            state.contains("p3-registry-timing · @chronicler"),
            "{state}"
        );
    }
    let mut seat = Seat::first(&told, "coordinator #3", 120, 40);
    for card in [Focus::Coordinator, Focus::Goal] {
        seat.go(card);
        seat.press(Enter);
        for question in ["? q1  What is the exact event order", "? q2  Does the"] {
            row(&page(&seat), question);
        }
        seat.press(Esc);
    }
}

#[test]
fn a_short_value_is_not_cut_in_the_middle_of_its_parts() {
    let told = approvals();
    for (width, height) in &SIZES[..2] {
        let mut seat = Seat::first(&told, "finished", *width, *height);
        for id in ["p1-deferred-race", "p3-registry-timing"] {
            seat.go(piece(id));
            let rows = inspector(&seat);
            let spend = row(&rows, "Spend");
            assert!(rows[spend].ends_with(" tokens"), "{}", rows[spend]);
            assert_eq!(rows[spend + 1].trim(), "cost unknown");
        }
    }
}

/// The start of a text that goes on is there with its heading, or neither is.
#[test]
fn the_inspector_ends_with_no_empty_heading() {
    let told = approvals();
    for height in 24..40 {
        let mut seat = Seat::first(&told, "finished", 80, height);
        for card in [
            "p1-deferred-race",
            "p2-schedule-again",
            "p3-registry-timing",
        ] {
            seat.go(piece(card));
            let rows = inspector(&seat);
            let end = row(&rows, "… Enter shows all");
            let heading = ["Result", "Why it was added"].contains(&rows[end - 1].as_str());
            assert!(!heading, "{}", rows.join("\n"));
        }
    }
}

/// The end of a round, when every piece is back, belongs to the coordinator in every place.
#[test]
fn a_coordinator_whose_turn_comes_next_does_not_wait() {
    let told = approvals();
    let mut seat = Seat::first(&told, "finished", 120, 40);
    seat.go(Focus::Coordinator);
    seat.press(Char('['));
    let screen = seat.text();
    assert!(screen.contains("the coordinator plans what comes next"));
    row(&inspector(&seat), "◐ planning");
    // One of the pieces of the round before is still out.
    seat.press(Char('['));
    row(&inspector(&seat), "○ waiting");
}

/// The gateway says only that it took a turn. The header counts that as work, and so do the cells.
#[test]
fn the_cells_and_the_header_agree_on_who_works() {
    let told = approvals_begin().stop();
    for (width, height) in SIZES {
        let mut seat = Seat::first(&told, "coordinator #1", width, height);
        let screen = seat.text();
        assert!(!screen.contains("queued"), "{screen}");
        if width > 60 {
            // The fourth is the one in focus, which the inspector tells about too.
            assert_eq!(screen.matches("◐ working").count(), 4, "{screen}");
        }
        // Its use is not known before its turn ends.
        seat.go(piece("p1-deferred-race"));
        seat.press(Enter);
        let start = seat.text();
        seat.press(End);
        let screens = start + &seat.text();
        assert!(screens.contains("not reported"), "{screens}");
    }
}

/// The name of the run is in the wide header only, so a smaller screen has it in its border.
#[test]
fn the_name_of_the_run_is_on_every_screen() {
    let told = approvals();
    for (width, height) in SIZES {
        let screen = Seat::first(&told, "finished", width, height).text();
        assert_eq!(screen.matches("approvals-twice").count(), 1, "{screen}");
    }
}

/// A run that the budget ended can go on, and the view says how, with the whole command.
#[test]
fn a_run_without_its_answer_says_why_and_how_it_goes_on() {
    let mut told = one_piece();
    told.end(2.0, "@heron p1", 1_000, budget_gone());
    told.breaks_off(2.0, "budget_exhausted");
    let told = told.stop();
    let id = told.manifest.run_id.as_str();
    for (width, height) in SIZES {
        let mut seat = Seat::first(&told, "broken off", width, height);
        seat.focus("p1");
        assert!(
            notice(&seat).starts_with("Budget used up · "),
            "{}",
            notice(&seat)
        );
        seat.press(Enter);
        let rows = page(&seat);
        let why = row(&rows, "Why it stopped");
        assert!(rows[why + 1].contains("The budget of the run was used up."));
        seat.go(Focus::Goal);
        let rows = page(&seat);
        assert_eq!(rows[..2], ["! no answer", "Why it has no answer"]);
        let said = rows[2..9].join(" ");
        let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
        let way = format!("talaria workflow resume {id} --budget-tokens N ");
        assert!(said.contains(&way), "{said}");
    }
    // One that a person stopped goes on without a larger budget.
    let mut told = one_piece();
    told.breaks_off(2.0, "aborted");
    let mut seat = Seat::first(&told.stop(), "broken off", 80, 24);
    seat.go(Focus::Goal);
    seat.press(Enter);
    let said = page(&seat)[2..5].join(" ");
    assert!(said.contains("talaria workflow resume 01"), "{said}");
    assert!(!said.contains("--budget-tokens"), "{said}");
}

/// The final turn could not finish the work, but what it found is worth reading.
#[test]
fn the_goal_shows_how_far_a_swarm_got() {
    let mut charter = story::charter("Find it.", &["It is known."], 2);
    charter.turns = Some(3);
    let mut told = Teller::open("short", charter);
    let pieces = json!([{"piece": "p1", "worker": "@heron", "title": "Look", "from": "goal",
        "needs": [], "why": "Because.", "brief": "Look.", "done_when": "It is seen."}]);
    let first = story::plans("Look.", json!([]), pieces);
    told.end(1.0, "coordinator #1", 1_000, first);
    told.end(2.0, "@heron p1", 1_000, story::found("Not here."));
    let half = json!({"plan": "Out of turns.", "answer": "Not in the layout."});
    told.end(3.0, "coordinator #2", 1_000, story::done(half));
    let told = told.finish(3.0, "completed_with_failures");
    for (width, height) in SIZES {
        let mut seat = Seat::first(&told, "finished", width, height);
        seat.go(Focus::Goal);
        seat.press(Enter);
        let rows = page(&seat);
        assert_eq!(rows[..2], ["✗ unfinished", "Why it was not finished"]);
        let at = row(&rows, "The answer so far");
        assert_eq!(rows[at + 1], "Not in the layout.");
    }
}

/// A swarm that goes in circles waits for the person, and the view says so everywhere.
#[test]
fn a_swarm_that_asks_is_named_like_an_agent_that_does() {
    let mut charter = story::charter("Find it.", &["It is known."], 2);
    charter.stall = Some(1);
    let mut told = Teller::open("circles", charter);
    let hands_out = |id: &str| {
        let piece = json!([{"piece": id, "worker": "@heron", "title": "Look", "from": "goal",
            "needs": [], "why": "Because.", "brief": "Look.", "done_when": "It is seen."}]);
        story::plans("Look.", json!([]), piece)
    };
    told.end(1.0, "coordinator #1", 1_000, hands_out("p1"));
    told.end(2.0, "@heron p1", 1_000, story::found("Not here."));
    told.end(3.0, "coordinator #2", 1_000, hands_out("p2"));
    let told = told.stop();
    for (width, height) in SIZES {
        let mut seat = Seat::first(&told, "coordinator #2", width, height);
        assert!(notice(&seat).contains("The coordinator needs you"));
        seat.go(Focus::Coordinator);
        seat.press(Enter);
        seat.state.runs_flag = " --runs-dir /else".into();
        let rows = page(&seat);
        let at = row(&rows, "Needs you");
        let said = rows[at + 1..].join(" ");
        assert!(
            said.contains("The swarm made no progress in 1 round"),
            "{said}"
        );
        assert!(said.contains("Answer it in the fleet view"), "{said}");
        assert!(said.contains("--runs-dir /else"), "{said}");
    }
    // The board has the question also when the swarm could not go on anyway and nobody was asked.
    let mut told = told;
    let asked = |line: &RecordLine| matches!(line.record, Record::HostStarted { .. });
    let at = told.journal.iter().position(asked).unwrap();
    told.journal.remove(at);
    for line in &mut told.journal[at..] {
        line.seq -= 1;
    }
    for moment in &mut told.moments {
        moment.journal -= usize::from(moment.journal > at);
    }
    let seat = Seat::first(&told, "coordinator #2", 120, 40);
    assert!(!seat.text().contains("needs you"), "{}", seat.text());
}

/// The footer has one row. An id that is cut there is no use to anybody.
#[test]
fn a_command_that_does_not_fit_is_not_cut() {
    let told = approvals_begin().stop();
    for (width, height) in SIZES {
        let mut seat = Seat::first(&told, "coordinator #1", width, height);
        seat.state.no_live_runner = true;
        let line = notice(&seat);
        assert!(line.starts_with("Runner stopped · "), "{line}");
        let has_command = line.contains(&format!("resume {}", told.manifest.run_id.as_str()));
        assert_eq!(has_command, width >= 80, "{line}");
        assert!(has_command || line.ends_with("the page of the goal says how it goes on"));
        assert!(!line.contains('…'), "{line}");
    }
}

/// A run that is kept in another folder than usual is found only with that folder.
#[test]
fn a_command_names_the_folder_of_the_runs_when_that_is_not_the_usual_one() {
    let told = approvals_begin().stop();
    let id = told.manifest.run_id.as_str();
    let command = format!("talaria workflow resume --runs-dir /srv/runs {id}");
    for (width, height) in SIZES {
        let mut seat = Seat::first(&told, "coordinator #1", width, height);
        seat.state.no_live_runner = true;
        seat.state.runs_flag = " --runs-dir /srv/runs".into();
        let (line, page) = way_on(&mut seat);
        assert!(page.contains(&command), "{page}");
        assert_eq!(line.contains(&command), width >= 120, "{line}");
        assert_eq!(line.contains("resume"), width >= 120, "{line}");
    }
}

#[test]
fn an_earlier_round_does_not_say_that_work_cost_nothing() {
    let told = approvals();
    let mut seat = Seat::first(&told, "finished", 120, 40);
    for _ in 0..3 {
        seat.press(Char('['));
    }
    assert_eq!(seat.state.swarm.round(), (1, 4));
    seat.go(piece("p2-schedule-again"));
    let rows = inspector(&seat);
    row(&rows, "◐ working");
    assert!(rows[row(&rows, "Spend")].contains("not reported"));
}

/// The row above the keys, and all that the page of the goal says, from its first row to its last.
fn way_on(seat: &mut Seat) -> (String, String) {
    let line = notice(seat);
    seat.go(Focus::Goal);
    if seat.state.swarm.page.is_none() {
        seat.press(Enter);
    }
    let mut all: Vec<String> = Vec::new();
    loop {
        // The first row says how the goal stands, and it stays.
        let rows = page(seat).split_off(1);
        // A screen may repeat rows of the one before it.
        let known = (0..=rows.len()).rev().find(|n| all.ends_with(&rows[..*n]));
        all.extend_from_slice(&rows[known.unwrap_or(0)..]);
        let before = seat.state.swarm.page;
        seat.press(Down);
        if seat.state.swarm.page == before {
            break;
        }
    }
    let all = all.join(" ");
    (line, all.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn out_of(budget: &str) -> AgentOutcome {
    AgentOutcome::Stopped {
        reason: format!("{budget} budget exhausted (spent 6 of 5)"),
    }
}

/// More tokens do not help a run without money. The reason in the journal says what ran out, and
/// what the round on the screen had used does not.
#[test]
fn the_command_names_the_budget_that_was_used_up() {
    let flags = ["--budget-tokens N", "--budget-usd N"];
    for (budget, flag) in ["token", "money"].into_iter().zip(flags) {
        let stopped = || {
            let mut told = one_piece();
            told.end(2.0, "@heron p1", 1_000, out_of(budget));
            told.breaks_off(2.0, "budget_exhausted");
            told
        };
        // This one was resumed with too little.
        let mut again = stopped();
        again.resumed(3.0);
        again.starts_again(3.0, "@heron p1");
        again.end(4.0, "@heron p1", 1_000, out_of(budget));
        let (told, again) = (stopped().stop(), again.finish(4.0, "budget_exhausted"));
        let looks = [(&told, 0), (&told, 1), (&again, 0), (&again, 1)];
        for (told, back) in looks {
            let end = &told.moments.last().unwrap().what;
            for (width, height) in SIZES {
                let mut seat = Seat::first(told, end, width, height);
                for _ in 0..back {
                    seat.press(Char('['));
                }
                let (line, page) = way_on(&mut seat);
                for said in [&line, &page] {
                    let others = flags.iter().filter(|other| **other != flag);
                    for other in others {
                        assert!(!said.contains(other), "{budget} {back}: {said}");
                    }
                }
                assert!(page.contains(flag), "{budget} {back}: {page}");
            }
        }
    }
    // A journal that does not say which one it was.
    let mut told = one_piece();
    told.end(2.0, "@heron p1", 1_000, out_of("money"));
    told.opened_again(3.0);
    let told = told.finish(3.0, "budget_exhausted");
    let mut seat = Seat::first(&told, "finished", 200, 40);
    let (line, page) = way_on(&mut seat);
    assert_eq!(
        line,
        "Budget used up · the page of the goal says how it goes on"
    );
    for flag in flags {
        assert!(page.contains(flag), "{page}");
    }
}

/// `resume` wants the id of the run, and after a budget a new one. Where the line has no room for
/// that, it says where the whole command is, and there it is.
#[test]
fn a_run_that_can_go_on_never_names_half_a_command() {
    let mut stopped = one_piece();
    stopped.end(2.0, "@heron p1", 1_000, budget_gone());
    stopped.breaks_off(2.0, "budget_exhausted");
    // The swarm had its answer, and the script went on with it.
    let mut after = answered();
    after.beside(4.0, "writer");
    after.end(5.0, "writer", 1_000, budget_gone());
    after.breaks_off(5.0, "budget_exhausted");
    for (told, spent) in [(stopped.stop(), "2000"), (after.stop(), "4000")] {
        let whole = format!(
            "talaria workflow resume {} --budget-tokens N",
            told.manifest.run_id.as_str()
        );
        let rounds = Seat::first(&told, "broken off", 80, 24);
        for back in 0..=rounds.state.swarm.round().1 {
            for width in 60..=200 {
                let mut seat = Seat::first(&told, "broken off", width, 24);
                for _ in 0..back {
                    seat.press(Char('['));
                }
                let line = notice(&seat);
                assert!(line.starts_with("Budget used up · "), "{line}");
                let is_there = line.contains(&whole);
                let is_elsewhere = line.ends_with("· the page of the goal says how it goes on");
                assert!(is_there != is_elsewhere, "{back} {width}: {line}");
                assert!(!line.contains('…'), "{line}");
                let room = usize::from(width) - "││".chars().count();
                let has_room = "Budget used up · ".chars().count() + whole.len() <= room;
                assert_eq!(is_there, has_room, "{line}");
                if width % 20 > 0 {
                    continue;
                }
                let (_, page) = way_on(&mut seat);
                let meaning =
                    format!("{whole} N is for the whole run, so it has to be above {spent}, ");
                assert!(page.contains(&meaning), "{back} {width}: {page}");
            }
        }
    }
}

/// A resume gives the script the end of its swarm again, so it does not help one that gave up.
#[test]
fn a_run_whose_swarm_gave_up_names_no_command() {
    let told = stuck().finish(6.0, "failed");
    for back in 0..=4 {
        let mut seat = Seat::first(&told, "finished", 200, 40);
        for _ in 0..back {
            seat.press(Char('['));
        }
        let (line, page) = way_on(&mut seat);
        assert!(line.starts_with("✗ "), "{back}: {line}");
        assert!(!page.contains("workflow resume"), "{back}: {page}");
    }
}

/// The runner stopped while three pieces were out, and the resume failed before it came to them.
#[test]
fn nobody_works_for_a_run_that_is_over() {
    let mut plans = Teller::open("over", story::charter("Find it.", &["It is known."], 2));
    plans.opened_again(1.0);
    let mut works = approvals_begin();
    works.opened_again(60.0);
    for mut told in [plans, works] {
        told.breaks_off(61.0, "failed");
        let told = told.stop();
        for (width, height) in SIZES {
            let mut seat = Seat::first(&told, "broken off", width, height);
            let pieces = &seat.state.swarm.board().unwrap().pieces;
            let mut cards: Vec<_> = pieces.iter().map(|card| piece(&card.id)).collect();
            cards.extend([Focus::Goal, Focus::Coordinator]);
            for card in cards {
                seat.go(card);
                for key in [Enter, Esc] {
                    seat.press(key);
                    let screen = seat.text();
                    for promise in ["◐", "working", "planning", "queued"] {
                        assert!(!screen.contains(promise), "{promise}\n{screen}");
                    }
                }
            }
        }
    }
}

/// The texts of a run call a piece by its id, and an id may have 40 characters.
#[test]
fn a_long_id_goes_on_in_the_next_row_of_its_page() {
    for id in [
        "p3-registry-timing",
        "confirm-fetch-approvals-sources-timing-x",
    ] {
        let look = json!([{"piece": id, "worker": "@auditor", "title": "Look", "from": "goal",
            "needs": [], "why": "Because.", "brief": "Look around.", "done_when": "It is seen."}]);
        let mut told = Teller::open("ids", story::charter("Find it.", &["It is known."], 4));
        let first = story::plans("Look.", json!([]), look);
        told.end(1.0, "coordinator #1", 1_000, first);
        let told = told.stop();
        for width in 30..=130 {
            let mut seat = Seat::first(&told, "coordinator #1", width, 24);
            seat.focus(id);
            seat.press(Enter);
            let rows = page(&seat);
            let from = row(&rows, "piece");
            let whole = rows.iter().any(|row| row.contains(id));
            assert_eq!(whole, width as usize >= id.len() + 6, "{}", seat.text());
            let all = rows[from..from + 4].concat().replace([' ', '·'], "");
            assert!(all.contains(&format!("piece{id}@auditorround1")), "{all}");
            // What it does is still there, down to the last row.
            row(&rows, "Look around.");
            seat.press(End);
            row(&page(&seat), "not reported");
        }
        // One that fits stays in the row of the state.
        let mut seat = Seat::first(&told, "coordinator #1", 120, 40);
        seat.focus(id);
        seat.press(Enter);
        let first = format!("◐ working  piece {id} · @auditor · round 1");
        assert!(page(&seat)[0].starts_with(&first), "{}", seat.text());
    }
}
