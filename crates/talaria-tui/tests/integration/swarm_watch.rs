//! A swarm that changes files, as the person sees it: what is joined, what the check sent back, who
//! works with a stronger model, what the check says, and how to take the work in the end.
use crate::{
    swarm_story::{self as story, Story},
    swarm_view::{Seat, pretty_eq, show},
};
use crossterm::event::KeyCode::Enter;
use talaria_workflow::progress::swarm_view::{Focus, Tab};

fn page(told: &Story, what: &str, card: Focus, (width, height): (u16, u16)) -> String {
    let mut seat = Seat::first(told, what, width, height);
    seat.go(card);
    seat.press(Enter);
    seat.text()
}

#[test]
fn a_swarm_that_changes_files_looks_like_this() {
    let told = story::joining().goes_on(20.2);
    let comb = |width, height| Seat::first(&told, "now", width, height).text();
    let picture = include_str!("../snapshots/swarm/watch-120x40.txt");
    pretty_eq(&comb(120, 40), picture);
    let picture = include_str!("../snapshots/swarm/watch-80x24.txt");
    pretty_eq(&comb(80, 24), picture);
    // One mark has to say it all here.
    let picture = include_str!("../snapshots/swarm/watch-40x12.txt");
    pretty_eq(&comb(40, 12), picture);
    let mut team = Seat::first(&told, "now", 40, 12);
    show(&mut team, Tab::Team);
    let picture = include_str!("../snapshots/swarm/watch-team-40x12.txt");
    pretty_eq(&team.text(), picture);
    let log = Focus::Piece("log".into());
    let picture = include_str!("../snapshots/swarm/watch-page-120x40.txt");
    pretty_eq(&page(&told, "now", log, (120, 40)), picture);
    let mut told = story::joining();
    told.finishes(true);
    let told = told.finish(30.0, "completed");
    let picture = include_str!("../snapshots/swarm/watch-end-120x40.txt");
    pretty_eq(&page(&told, "finished", Focus::Goal, (120, 40)), picture);
}

/// Whoever copies the command has read first that the work is not good.
#[test]
fn the_command_to_merge_comes_at_the_end_and_after_a_warning() {
    let goal = |told: &Story, what: &str| page(told, what, Focus::Goal, (120, 60));
    let working = goal(&story::joining().goes_on(20.2), "now");
    assert!(working.contains("1 piece on branch"), "{working}");
    assert!(!working.contains("git merge"), "{working}");
    for is_mended in [true, false] {
        let mut told = story::joining();
        told.finishes(is_mended);
        let outcome = if is_mended { "completed" } else { "aborted" };
        let text = goal(&told.finish(30.0, outcome), "finished");
        let rows: Vec<&str> = text.lines().collect();
        let command = rows
            .iter()
            .position(|row| row.contains("git merge talaria/swarm/"));
        let above = rows[command.expect("there is a command") - 1];
        let warning = "Look first: the last check failed.";
        assert_eq!(above.contains(warning), !is_mended, "{text}");
    }
}

/// What an earlier try broke is mended. The list of tries still says that it happened.
#[test]
fn a_piece_that_is_joined_shows_no_failure_any_more() {
    let log = || Focus::Piece("log".into());
    let printed = "What the check printed";
    let working = page(&story::joining().goes_on(20.2), "now", log(), (120, 60));
    assert!(working.contains(printed), "{working}");
    let mut told = story::joining();
    told.finishes(true);
    let text = page(
        &told.finish(30.0, "completed"),
        "finished",
        log(),
        (120, 60),
    );
    assert!(text.contains("the check failed with its work"), "{text}");
    assert!(text.contains("joined") && !text.contains(printed), "{text}");
}

/// An old build can hide that the check fails, and nobody asks in a new folder any more.
#[test]
fn a_swarm_that_stops_early_does_not_say_that_its_work_is_good() {
    let mut told = story::joining();
    told.lands(21.0, talaria_workflow::swarm::land::Says::Passed, &[]);
    let told = told.finish(22.0, "aborted");
    let text = page(&told, "finished", Focus::Goal, (120, 60));
    let warning = "Look first: the quick check passed, not in a new";
    assert!(text.contains(warning), "{text}");
    assert!(text.contains("! passed, not in a new folder"), "{text}");
}

/// Nothing ends a check that hangs, so the person has to see it.
#[test]
fn a_check_that_may_hang_needs_the_person() {
    let line = |minute: f64, width: u16| {
        let told = story::joining().goes_on(minute);
        let text = Seat::first(&told, "now", width, 40).text();
        let row = text.lines().find(|row| row.contains("Check  "));
        row.unwrap().to_owned()
    };
    assert!(line(28.0, 120).contains("◐ running for 9m54s, usually 1m05s · cargo test -p queue"));
    assert!(
        line(30.0, 120).contains("● needs you · running for 11m54s, usually 1m05s, it may hang")
    );
    // The command goes first where there is no room, and never by halves.
    assert!(line(30.0, 80).contains("it may hang"));
    assert!(!line(28.0, 50).contains("cargo"));
}

/// The first check can take minutes, and until it has run nobody plans anything.
#[test]
fn before_the_first_check_has_run_the_coordinator_waits() {
    let told = story::joining().goes_on(20.2);
    let first = told.moments.iter().find(|m| m.what.starts_with("check"));
    let first = first.expect("a check runs first").what.clone();
    let mut seat = Seat::first(&told, &first, 120, 40);
    let text = seat.text();
    assert!(text.contains("○ waiting"), "{text}");
    assert!(text.contains("when the check has run"), "{text}");
    assert!(!text.contains("◐ planning"), "{text}");
    show(&mut seat, Tab::Team);
    assert!(
        seat.text().contains("Waits for the check"),
        "{}",
        seat.text()
    );
}

/// Looking back, nobody knows how long ago that was.
#[test]
fn an_earlier_round_has_the_check_of_its_time() {
    let mut told = story::joining();
    told.finishes(true);
    let told = told.finish(30.0, "completed");
    let mut seat = Seat::first(&told, "finished", 120, 40);
    seat.keys(&[crossterm::event::KeyCode::Char('['); 2]);
    let text = seat.text();
    assert!(
        text.contains("Check        ✓ passed · cargo test"),
        "{text}"
    );
}

/// The smallest cells have only a mark, and the row of the keys says what that of the selected one
/// means.
#[test]
fn a_mark_alone_is_explained() {
    let told = story::joining().goes_on(20.2);
    let mut seat = Seat::first(&told, "now", 40, 12);
    for (id, words) in [("timer", "↺ sent back"), ("log", "↑ step 2")] {
        seat.focus(id);
        let text = seat.text();
        let keys = text.lines().rev().nth(1).unwrap();
        assert!(
            keys.contains(words) && keys.contains("Enter Open"),
            "{text}"
        );
    }
    seat.focus("drain");
    assert!(!seat.text().contains("sent back"));
}

/// The time belongs to the failure.
#[test]
fn a_red_check_without_anybody_to_blame_says_since_when() {
    let mut told = story::joining();
    let red = talaria_workflow::swarm::land::Failure {
        exit: Some(1),
        log: "checks/6.log".into(),
        tail: "red".into(),
    };
    told.lands(20.0, talaria_workflow::swarm::land::Says::Failed(red), &[]);
    let told = told.goes_on(24.5);
    let text = Seat::first(&told, "now", 120, 40).text();
    assert!(
        text.contains("✗ failed 4m30s ago, and no piece is to blame"),
        "{text}"
    );
    assert!(text.contains("✓ joined"), "{text}");
}

/// What a verifier says stands at each criterion, and what is not met directly above the command.
#[test]
fn the_page_of_the_goal_says_what_the_verifier_saw() {
    let goal = |told: &Story, what: &str| page(told, what, Focus::Goal, (120, 60));
    let working = goal(&story::judged().goes_on(4.5), "now");
    for part in ["The verifier is looking at the work.", "· A test shows it."] {
        assert!(working.contains(part), "{part}: {working}");
    }
    let mut told = story::judged();
    told.misses_a_test();
    let asked = goal(&told.goes_on(6.5), "now");
    for part in [
        "✓ met",
        "✗ not met",
        "A test that fails with two calls.",
        "accept takes the work as it is",
    ] {
        assert!(asked.contains(part), "{part}: {asked}");
    }
    let mut told = story::judged();
    told.misses_a_test();
    let over = goal(&told.finish(7.0, "aborted"), "finished");
    let rows: Vec<&str> = over.lines().collect();
    let command = rows.iter().position(|row| row.contains("git merge "));
    let above = rows[command.expect("there is a command") - 1];
    assert!(above.contains("did not see criterion 2 as met."), "{over}");
}

/// The verifier can be opened like every other member: what it ran on, what each of its turns used
/// and came to, and what it said.
#[test]
fn the_verifier_has_a_seat_of_its_own() {
    let mut told = story::judged();
    told.misses_a_test();
    let told = told.goes_on(6.5);
    let seat = |tab: Tab, (width, height): (u16, u16)| {
        let mut seat = Seat::first(&told, "now", width, height);
        show(&mut seat, tab);
        seat.go(Focus::Verifier);
        seat
    };
    let picture = include_str!("../snapshots/swarm/verifier-120x40.txt");
    pretty_eq(&seat(Tab::Swarm, (120, 40)).text(), picture);
    let picture = include_str!("../snapshots/swarm/verifier-team-120x40.txt");
    pretty_eq(&seat(Tab::Team, (120, 40)).text(), picture);
    let picture = include_str!("../snapshots/swarm/verifier-page-120x40.txt");
    pretty_eq(&page(&told, "now", Focus::Verifier, (120, 40)), picture);
    // One mark has to say it all here.
    let small = seat(Tab::Swarm, (40, 12)).text();
    assert!(small.contains('✗'), "{small}");
}

/// Before its first turn nothing on the honeycomb stands for it, and the team says that it waits.
#[test]
fn a_verifier_that_has_not_worked_has_a_row_and_no_cell() {
    let told = story::judged().goes_on(4.5);
    let mut seat = Seat::first(&told, "@heron draw", 120, 40);
    assert!(!seat.text().contains("Verifier"), "{}", seat.text());
    show(&mut seat, Tab::Team);
    let text = seat.text();
    assert!(text.contains("Verifier"), "{text}");
    assert!(text.contains("Waits for finished work"), "{text}");
    // The cell comes with the turn, and the model that looks is named with the goal.
    let mut seat = Seat::first(&told, "now", 120, 40);
    let text = seat.text();
    assert!(
        text.contains("Verifier") && text.contains("◐ judging"),
        "{text}"
    );
    seat.go(Focus::Goal);
    seat.press(Enter);
    assert!(
        seat.text().contains("With gpt-6-sol on "),
        "{}",
        seat.text()
    );
}

#[test]
fn the_page_of_the_goal_names_the_model_that_judged() {
    let mut told = story::judged();
    told.misses_a_test();
    let text = page(&told.goes_on(6.5), "now", Focus::Goal, (120, 60));
    assert!(text.contains("Judged by "), "{text}");
}

/// Who joins later sits down behind it.
#[test]
fn the_cell_of_the_verifier_stays_where_it_is() {
    let mut told = story::judged();
    told.says_no();
    let piece = serde_json::json!({"piece": "test", "worker": "@wren", "title": "Test the footer", "why": "Nothing tests it.",
        "from": "goal", "needs": [], "brief": "Write a test.", "done_when": "It fails with two calls.", "files": ["src/footer_test.rs"]});
    let none = || serde_json::json!([]);
    let plan = story::plans("One test.", none(), serde_json::json!([piece]));
    told.end(6.0, "coordinator #3", 9_000, plan);
    let told = told.goes_on(8.5);
    let place = |what: &str| {
        let mut seat = Seat::first(&told, what, 160, 50);
        seat.go(Focus::Coordinator);
        let text = seat.text();
        let rows = text.lines().enumerate();
        let mut found = rows.filter_map(|(y, row)| Some((y, row.find("Verifier")?)));
        (found.next().expect("it has a cell").0, text)
    };
    let (before, text) = place("verifier #1");
    assert!(!text.contains("@wren"), "{text}");
    let (after, text) = place("now");
    assert!(text.contains("@wren"), "{text}");
    assert_eq!(before, after, "{text}");
}

/// A turn that another route went on with is on the page twice, with why the first one ended.
#[test]
fn the_page_of_the_verifier_has_every_turn() {
    let mut told = story::judged_on(&["strong", "cheap"]);
    told.cut_off(4.4, "verifier #1", "rate_limit", None);
    let text = page(&told.goes_on(4.6), "now", Focus::Verifier, (120, 40));
    for part in [
        "1 gpt-6-sol",
        "  → ",
        "2 gpt-6-sol",
        "◐ judging",
        "is looking at the work.",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
}

/// Whoever has the next step is named in the head, and the row of the coordinator fits to it.
#[test]
fn the_head_and_the_team_say_who_has_the_next_step() {
    let at = |told: story::Teller, minute: f64| {
        let told = told.goes_on(minute);
        let mut seat = Seat::first(&told, "now", 120, 40);
        show(&mut seat, Tab::Team);
        let text = seat.text();
        let row = text
            .lines()
            .find(|row| row.contains("  Coordinator  ") || row.contains("> Coordinator  "));
        (text.clone(), row.expect("it has a row").to_owned())
    };
    let looks = story::judged();
    let mut plans = story::judged();
    plans.says_no();
    let mut asks = story::judged();
    asks.misses_a_test();
    // Every question of the swarm counts, and not only the one about a verdict.
    let mut has_no_model = story::judged_on(&["strong", "cheap"]);
    has_no_model.cut_off(4.4, "verifier #1", "auth", None);
    has_no_model.cut_off(4.5, "verifier #1 (try 2)", "auth", None);
    for (told, minute, next, state, about) in [
        (
            looks,
            4.5,
            "the verifier judges the work",
            "○ waiting",
            "Waits for the verdict",
        ),
        (
            plans,
            5.5,
            "the coordinator plans what comes next",
            "◐ planning",
            "Plans round 3",
        ),
        (
            asks,
            6.5,
            "it waits for your answer",
            "● needs you",
            "Waits for your answer",
        ),
        (
            has_no_model,
            4.6,
            "it waits for your answer",
            "● needs you",
            "Waits for your answer",
        ),
    ] {
        let (text, row) = at(told, minute);
        assert!(text.contains(next), "{next}: {text}");
        assert!(row.contains(state) && row.contains(about), "{about}: {row}");
    }
}
