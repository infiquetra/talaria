//! The person moves a piece to another step of the ladder: the field, the question and the board.
use crate::{
    swarm_story as story,
    swarm_view::{Seat, keys_shown, notice, pretty_eq, show},
};
use crossterm::event::KeyCode::{Char, Down, Enter, Esc, Up};
use talaria_workflow::{
    progress::{
        ControlOutcome, ControlRequest,
        live::{ProgressEffect, ProgressInput, update},
        step_field::StepField,
        swarm_view::{Focus, Tab},
    },
    runner::ShiftOffer,
};

fn field(seat: &Seat) -> &StepField {
    seat.state.step_field().expect("the field is open")
}
fn at_work((width, height): (u16, u16)) -> Seat {
    let told = story::joining().goes_on(20.2);
    let mut seat = Seat::first(&told, "now", width, height);
    seat.focus("log");
    seat.press(Char('m'));
    seat
}
fn offer() -> ShiftOffer {
    ShiftOffer {
        piece: "log".into(),
        now: 2,
        step: 1,
        is_busy: true,
        question: "Move piece log from step 2, gpt-6-sol on openai-codex, effort high ($1.50 in and $9.00 out for a million tokens), to step 1, minimax-m3.1-flash on ollama-cloud, effort low (no price is listed)? It has a turn now, and that goes on as it is. The step counts only if the piece gets another turn. The limits of the swarm stay as they are.".into(),
        revision: "0123456789abcdef".repeat(4),
    }
}
fn done(seat: &mut Seat, effects: &[ProgressEffect], outcome: ControlOutcome) {
    let [ProgressEffect::WriteControl(id, _)] = effects else {
        panic!("one request is written");
    };
    update(&mut seat.state, ProgressInput::ControlDone(*id, outcome));
}

#[test]
fn the_field_and_the_question_look_like_this() {
    let picture = include_str!("../snapshots/swarm/step-120x40.txt");
    pretty_eq(&at_work((120, 40)).text(), picture);
    let asks = |size| {
        let mut seat = at_work(size);
        let effects = seat.press(Enter);
        let offered = ControlOutcome::Offered(Box::new(offer()));
        done(&mut seat, &effects, offered);
        seat.text()
    };
    let picture = include_str!("../snapshots/swarm/step-asks-80x24.txt");
    pretty_eq(&asks((80, 24)), picture);
    let picture = include_str!("../snapshots/swarm/step-asks-40x12.txt");
    pretty_eq(&asks((40, 12)), picture);
    let picture = include_str!("../snapshots/swarm/step-40x12.txt");
    pretty_eq(&at_work((40, 12)).text(), picture);
}

#[test]
fn a_piece_is_moved_only_after_the_question() {
    let mut seat = at_work((120, 40));
    // It is on the second of two steps, so the first one is offered.
    assert_eq!((field(&seat).last, field(&seat).at), (Some(1), 0));
    for (key, at) in [(Down, 1), (Down, 0), (Up, 1), (Up, 0)] {
        seat.press(key);
        assert_eq!(field(&seat).at, at);
    }
    let effects = seat.press(Enter);
    assert!(matches!(
        &effects[..],
        [ProgressEffect::WriteControl(_, ControlRequest::OfferShift { piece, step: 1 })] if piece == "log"
    ));
    assert!(seat.press(Enter).is_empty(), "it is asked once");
    done(
        &mut seat,
        &effects,
        ControlOutcome::Offered(Box::new(offer())),
    );
    assert!(seat.press(Enter).is_empty(), "that is no answer");
    seat.press(Esc);
    assert!(field(&seat).question.is_none());
    let effects = seat.press(Enter);
    done(
        &mut seat,
        &effects,
        ControlOutcome::Offered(Box::new(offer())),
    );
    let effects = seat.press(Char('y'));
    let [
        ProgressEffect::WriteControl(
            _,
            ControlRequest::Shift {
                piece,
                step,
                revision,
            },
        ),
    ] = &effects[..]
    else {
        panic!("it is moved");
    };
    assert_eq!((&**piece, *step, revision.len()), ("log", 1, 64));
    done(
        &mut seat,
        &effects,
        ControlOutcome::Left { id: "s1".into() },
    );
    assert!(seat.state.step_field().is_none());
    assert_eq!(
        notice(&seat),
        "The next turn of the piece log is on step 1."
    );
}

#[test]
fn whoever_cannot_move_a_piece_is_told_why() {
    let mut seat = at_work((120, 40));
    let effects = seat.press(Enter);
    let reason = "The piece log is not moved: it is on step 1 already.".to_owned();
    done(&mut seat, &effects, ControlOutcome::Refused { reason });
    assert!(seat.text().contains("it is on step 1 already"));
    seat.press(Esc);
    assert!(seat.state.step_field().is_none());
    assert!(keys_shown(&seat).contains("m Step"));
    // One that has ended, and the coordinator, have no next turn on a step.
    seat.focus("drain");
    assert!(!keys_shown(&seat).contains("m Step"));
    seat.press(Char('m'));
    assert!(seat.text().contains("This piece has ended"));
    seat.go(Focus::Coordinator);
    seat.press(Char('m'));
    assert!(seat.text().contains("Select a piece first."));
    // With one step there is nothing to choose.
    let told = story::few_turns(20).goes_on(4.0);
    let mut seat = Seat::first(&told, "now", 120, 40);
    seat.focus("p");
    assert!(!keys_shown(&seat).contains("m Step"));
    seat.press(Char('m'));
    assert!(seat.text().contains("only one step"));
}

/// The card says where the piece goes next, and the board who wanted that.
#[test]
fn a_moved_piece_says_where_it_goes() {
    let mut told = story::joining();
    told.moves_piece(20.0, "timer", 2);
    let told = told.goes_on(20.2);
    let mut seat = Seat::first(&told, "now", 120, 40);
    show(&mut seat, Tab::Map);
    seat.focus("timer");
    assert!(seat.text().contains("→ step 2 next"), "{}", seat.text());
    show(&mut seat, Tab::Board);
    assert!(seat.text().contains("You          step"), "{}", seat.text());
}
