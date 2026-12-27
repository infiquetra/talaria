//! The person stops one piece of a swarm, and what the screens show of it.
use crate::{
    swarm_story::{self as story, Story},
    swarm_view::{Seat, bound, keys_shown, notice, pretty_eq, show},
};
use crossterm::event::KeyCode::{Char, Enter, Esc, Tab as TAB};
use talaria_workflow::{
    engine::AgentOutcome,
    journal::AttentionCause,
    progress::{
        ControlOutcome, ControlRequest,
        live::{ProgressEffect, ProgressInput, update},
        swarm_view::{Focus, Tab},
    },
    swarm::{Asked, board::Post, land::Says},
};

/// Two pieces are at work. The person stops one, and its turn ends unless it is still to end.
fn halted(has_ended: bool) -> Story {
    let mut told = story::joining();
    told.lands(19.0, Says::Passed, &[]);
    told.stops_piece(20.0, "log");
    if has_ended {
        told.changes(&["src/log.rs"]);
        let reason = "the person stopped this piece".into();
        let label = "@plover log (try 3)";
        told.end(20.5, label, 9_000, AgentOutcome::Failed { reason });
    }
    told.goes_on(21.0)
}
fn asks(seat: &mut Seat) -> String {
    assert!(seat.press(Char('x')).is_empty());
    notice(seat)
}

#[test]
fn a_stopped_piece_looks_like_this() {
    let sees = |told: &Story, (width, height): (u16, u16), tab: Tab, page: bool| {
        let mut seat = Seat::first(told, "now", width, height);
        show(&mut seat, tab);
        seat.focus("log");
        if page {
            seat.press(Enter);
        }
        seat.text()
    };
    let told = halted(true);
    let picture = include_str!("../snapshots/swarm/stopped-120x40.txt");
    pretty_eq(&sees(&told, (120, 40), Tab::Map, false), picture);
    let picture = include_str!("../snapshots/swarm/stopped-80x24.txt");
    pretty_eq(&sees(&told, (80, 24), Tab::Swarm, true), picture);
    let picture = include_str!("../snapshots/swarm/stopping-80x24.txt");
    pretty_eq(&sees(&halted(false), (80, 24), Tab::Team, false), picture);
}

/// The question comes first, in every size, with the keys that are bound.
#[test]
fn the_question_comes_before_the_stop() {
    let told = story::joining().goes_on(20.0);
    for (width, asked) in [
        (
            120,
            "Stop piece log? Its work is kept · x or y confirms · Esc cancels",
        ),
        (
            80,
            "Stop piece log? Its work is kept · x or y confirms · Esc cancels",
        ),
        (40, "Stop piece log? x or y · Esc cancels"),
    ] {
        for tab in [Tab::Swarm, Tab::Map, Tab::Team, Tab::Board] {
            let mut seat = Seat::first(&told, "now", width, 24);
            show(&mut seat, tab);
            seat.focus("log");
            assert_eq!(asks(&mut seat), asked, "{tab:?}");
            assert!(seat.press(Esc).is_empty());
            assert!(seat.state.confirmation_text().is_none());
            asks(&mut seat);
            for yes in ['x', 'y'] {
                let effects = seat.press(Char(yes));
                let [ProgressEffect::WriteControl(_, ControlRequest::StopPiece { piece })] =
                    &effects[..]
                else {
                    panic!("the piece is stopped");
                };
                assert_eq!(piece, "log");
                asks(&mut seat);
            }
        }
    }
    let mut seat = Seat::first(&told, "now", 80, 24);
    seat.keys = bound(&[("workflow_stop_agent", &["f8"])]);
    seat.focus("log");
    assert!(keys_shown(&seat).contains("F8 Stop piece"));
}

/// The board tells of a stop, and the key is offered only where it does something.
#[test]
fn whoever_comes_too_late_is_told_why() {
    let told = halted(true);
    let mut seat = Seat::first(&told, "now", 120, 40);
    seat.focus("log");
    assert!(!keys_shown(&seat).contains("Stop piece"));
    assert_eq!(asks(&mut seat), "The piece log has ended already.");
    // The coordinator is no piece.
    seat.go(Focus::Coordinator);
    assert!(!keys_shown(&seat).contains("Stop piece"));

    let open = story::joining().goes_on(20.0);
    let mut seat = Seat::first(&open, "now", 120, 40);
    seat.focus("log");
    asks(&mut seat);
    // It ends while the person thinks about it. What the run then says is shown.
    let effects = seat.press(TAB);
    assert!(effects.is_empty() && seat.state.confirmation_text().is_none());
    asks(&mut seat);
    let [ProgressEffect::WriteControl(id, _)] = seat.press(Char('y'))[..] else {
        panic!("it is written");
    };
    let reason = "The piece log has ended already.".to_owned();
    let refused = ControlOutcome::Refused { reason };
    update(&mut seat.state, ProgressInput::ControlDone(id, refused));
    assert_eq!(notice(&seat), "The piece log has ended already.");
}

#[test]
fn the_board_has_every_stop() {
    let told = halted(true);
    let mut late = told.board.last().unwrap().clone();
    let stops = told.board.iter().find_map(|line| match &line.post {
        Post::Stop { stop, .. } => Some((line.by.clone(), stop.clone())),
        _ => None,
    });
    let (by, stop) = stops.unwrap();
    late.n += 1;
    late.by = by;
    late.post = Post::Stop {
        stop,
        refused: Some("it has ended already".into()),
    };
    let mut seat = Seat::first(&told, "now", 120, 40);
    update(&mut seat.state, ProgressInput::Board(Ok((vec![late], 1))));
    show(&mut seat, Tab::Board);
    let text = seat.text();
    for part in [
        "You          stop",
        "stopped",
        "nothing to stop, because it has ended alr",
        "it has ended already",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
}

/// Whoever stops the only piece that waits for an answer needs to give none.
#[test]
fn a_question_that_went_away_needs_nobody() {
    let told = story::judged().goes_on(3.0);
    let mut seat = Seat::first(&told, "now", 120, 40);
    show(&mut seat, Tab::Board);
    let mut line = told.board.last().unwrap().clone();
    let mut says = |seat: &mut Seat, post: Post| {
        line.n += 1;
        line.by = "runner".into();
        line.post = post;
        update(
            &mut seat.state,
            ProgressInput::Board(Ok((vec![line.clone()], 1))),
        );
        seat.text()
    };
    let key = "question".to_owned();
    let ask = Asked {
        key: key.clone(),
        cause: AttentionCause::NoRoute,
        reason: "no model of the worker is open".into(),
        until_ms: None,
        held: vec!["p".into()],
    };
    let text = says(&mut seat, Post::Asked(ask));
    assert!(text.contains("no model of the worker is open"), "{text}");
    assert!(seat.state.swarm.board_now().unwrap().asked.is_some());
    let text = says(&mut seat, Post::Withdrawn { key });
    assert!(text.contains("Nobody has to answer any more"), "{text}");
    assert!(seat.state.swarm.board_now().unwrap().asked.is_none());
}
