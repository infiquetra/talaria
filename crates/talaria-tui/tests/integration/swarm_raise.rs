//! The person raises the limits of a swarm: the field, the question, and what the board shows.
use crate::{
    swarm_story::{self as story, Story},
    swarm_view::{Seat, pretty_eq, show},
};
use crossterm::event::KeyCode::{Backspace, Char, Down, Enter, Esc, Tab as TAB, Up};
use talaria_workflow::{
    progress::{
        ControlOutcome, ControlRequest,
        live::{ProgressEffect, ProgressInput, update},
        raise_field::RaiseField,
        swarm_view::Tab,
    },
    swarm::{
        board::Post,
        limits::{Limits, Raise},
    },
};

fn types(seat: &mut Seat, text: &str) {
    text.chars()
        .for_each(|letter| drop(seat.press(Char(letter))));
}
fn field(seat: &Seat) -> &RaiseField {
    seat.state.raise().expect("the field is open")
}
fn at_work() -> Story {
    story::joining().goes_on(20.2)
}
fn opened(told: &Story, (width, height): (u16, u16)) -> Seat {
    let mut seat = Seat::first(told, "now", width, height);
    seat.press(Char('b'));
    seat
}
/// The text on the screen in one line, without borders.
fn said(seat: &Seat) -> String {
    let text = seat.text();
    let words = text
        .split_whitespace()
        .filter(|word| !word.starts_with('│'));
    words.collect::<Vec<_>>().join(" ")
}

#[test]
fn the_field_and_the_question_look_like_this() {
    let told = at_work();
    let sees = |size, asks: bool| {
        let mut seat = opened(&told, size);
        types(&mut seat, "3M");
        seat.keys(&[TAB, TAB]);
        types(&mut seat, "90");
        if asks {
            seat.press(Enter);
        }
        seat.text()
    };
    let picture = include_str!("../snapshots/swarm/raise-120x40.txt");
    pretty_eq(&sees((120, 40), false), picture);
    let picture = include_str!("../snapshots/swarm/raise-asks-80x24.txt");
    pretty_eq(&sees((80, 24), true), picture);
    let picture = include_str!("../snapshots/swarm/raise-asks-40x12.txt");
    pretty_eq(&sees((40, 12), true), picture);
    let picture = include_str!("../snapshots/swarm/raise-40x12.txt");
    pretty_eq(&sees((40, 12), false), picture);
}

/// One key opens the field, one asks, and only a third one raises anything.
#[test]
fn nothing_is_raised_without_an_answer() {
    let told = at_work();
    let mut seat = opened(&told, (120, 40));
    assert!(seat.press(Enter).is_empty());
    assert!(seat.text().contains("Write a new number first."));
    types(&mut seat, "1");
    assert!(seat.press(Enter).is_empty());
    assert!(
        said(&seat).contains("a limit can only go up"),
        "{}",
        seat.text()
    );
    assert!(field(&seat).question.is_none());
    seat.press(Backspace);
    types(&mut seat, "many");
    seat.press(Enter);
    assert!(said(&seat).contains("What stands at tokens is no number."));
    seat.keys(&[Backspace, Backspace, Backspace, Backspace]);
    types(&mut seat, "3M");
    assert!(seat.press(Enter).is_empty());
    let text = said(&seat);
    for part in [
        "from 2,000,000 tokens",
        "to 3,000,000 tokens",
        "is not known, because",
        "Revision",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    // The same key once more is no answer, and Esc leads back to the numbers.
    assert!(seat.press(Enter).is_empty());
    seat.press(Esc);
    assert_eq!(field(&seat).texts[0], "3M");
    seat.press(Enter);
    let effects = seat.press(Char('y'));
    let [ProgressEffect::WriteControl(id, ControlRequest::Raise { to, revision })] = &effects[..]
    else {
        panic!("it is written");
    };
    assert_eq!((to.tokens, to.usd, to.turns), (Some(3_000_000), None, None));
    assert_eq!(revision.len(), 64);
    assert!(seat.press(Char('y')).is_empty(), "it is not sent twice");
    let done = |seat: &mut Seat, id, outcome| {
        update(&mut seat.state, ProgressInput::ControlDone(id, outcome));
    };
    let reason = "The disk is full.".to_owned();
    done(&mut seat, *id, ControlOutcome::Refused { reason });
    assert_eq!(field(&seat).texts[0], "3M");
    assert!(seat.text().contains("The disk is full."));
    seat.press(Enter);
    let [ProgressEffect::WriteControl(id, _)] = seat.press(Char('y'))[..] else {
        panic!("it is written");
    };
    done(&mut seat, id, ControlOutcome::Left { id: "r1".into() });
    assert!(seat.state.raise().is_none());
    assert!(
        seat.text()
            .contains("The swarm goes on with the new limits.")
    );
    // Another terminal was first, and the swarm says so.
    let mut line = told.board.last().unwrap().clone();
    line.n += 1;
    line.by = "you".into();
    line.post = Post::Raise {
        raise: Raise {
            id: "r1".into(),
            to: Limits::default(),
            revision: String::new(),
        },
        was: Limits::default(),
        refused: Some("the limits are not the ones that you saw any more".into()),
    };
    update(&mut seat.state, ProgressInput::Board(Ok((vec![line], 1))));
    assert!(
        seat.text()
            .contains("Nothing is raised, because the limits are not")
    );
}

#[test]
fn the_rows_are_reached_with_tab_and_the_arrows() {
    let told = at_work();
    let mut seat = opened(&told, (80, 24));
    for (key, at) in [(TAB, 1), (Down, 2), (TAB, 0), (Up, 2), (Up, 1)] {
        seat.press(key);
        assert_eq!(field(&seat).at, at);
    }
    // Every key is a letter while the field is open.
    types(&mut seat, "npx");
    assert_eq!(field(&seat).texts[1], "npx");
    seat.press(Esc);
    assert!(seat.state.raise().is_none());
}

/// When little is left, the screen says so and names the key.
#[test]
fn a_person_hears_in_time_that_the_turns_run_out() {
    let mut told = story::few_turns(5);
    told.raises_turns(3.5, 50);
    let more = told.goes_on(4.0);
    let told = story::few_turns(5).goes_on(4.0);
    for (size, part) in [
        (
            (120, 40),
            "turns are left for the work · b raises the limits",
        ),
        (
            (80, 24),
            "turns are left for the work · b raises the limits",
        ),
        ((40, 12), "turns are left for the work · b"),
    ] {
        let seat = Seat::first(&told, "now", size.0, size.1);
        assert!(seat.text().contains(part), "{}", seat.text());
        let seat = Seat::first(&more, "now", size.0, size.1);
        assert!(
            !seat.text().contains("left for the work"),
            "{}",
            seat.text()
        );
    }
    let mut seat = Seat::first(&more, "now", 120, 40);
    show(&mut seat, Tab::Board);
    let text = seat.text();
    assert!(
        text.contains("You          limits    turns from 5 to 50"),
        "{text}"
    );
}
