//! Work stops because only the part of the budget for the final answer is left, and what the screens
//! show of it.
use crate::{
    swarm_story::{self as story, Story, Teller},
    swarm_view::{Seat, pretty_eq, show},
};
use crossterm::event::KeyCode::End;
use talaria_workflow::{engine::AgentOutcome, progress::swarm_view::Tab, swarm::land::Says};

const LOG: &str = "@plover log (try 3)";
const TIMER: &str = "@dunlin timer (try 2)";

/// Two pieces are at work when only the part for the final answer is left.
fn runs_low() -> Teller {
    let mut told = story::joining();
    told.lands(19.0, Says::Passed, &[]);
    told.runs_low(20.0, 1_720_000);
    told
}
fn ends(told: &mut Teller, minute: f64, label: &str) {
    told.changes(&["src/log.rs"]);
    let reason =
        "stopped, because only the part of the budget for the final answer was left".into();
    told.end(minute, label, 9_000, AgentOutcome::Failed { reason });
}
/// What the row of this worker says in the list of the team.
fn row(told: &Story, (width, height): (u16, u16), worker: &str) -> String {
    let mut seat = Seat::first(told, "now", width, height);
    show(&mut seat, Tab::Team);
    let text = seat.text();
    let row = text.lines().find(|line| line.contains(worker));
    row.unwrap_or_else(|| panic!("{worker}\n{text}")).to_owned()
}

#[test]
fn a_piece_that_makes_room_stops_and_waits() {
    for size in [(120, 40), (80, 24), (60, 24)] {
        let stopping = runs_low().goes_on(20.1);
        assert!(
            row(&stopping, size, "@plover").contains("stopping"),
            "{size:?}"
        );
        let mut told = runs_low();
        ends(&mut told, 20.2, LOG);
        ends(&mut told, 20.3, TIMER);
        let waits = told.goes_on(20.4);
        for worker in ["@plover", "@dunlin"] {
            let row = row(&waits, size, worker);
            assert!(row.contains("waiting"), "{size:?} {row}");
        }
    }
}

#[test]
fn the_board_says_who_stopped_and_why() {
    for (size, picture) in [
        (
            (120, 40),
            include_str!("../snapshots/swarm/share-120x40.txt"),
        ),
        ((60, 24), include_str!("../snapshots/swarm/share-60x24.txt")),
    ] {
        let mut seat = Seat::first(&runs_low().goes_on(20.1), "now", size.0, size.1);
        show(&mut seat, Tab::Board);
        seat.press(End);
        pretty_eq(&seat.text(), picture);
    }
}
