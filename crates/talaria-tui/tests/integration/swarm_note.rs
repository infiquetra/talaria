//! The field in which a person writes a note to a swarm, and what the board shows of it.
use crate::{
    swarm_story::{self as story, Story},
    swarm_view::{Seat, pretty_eq, show},
};
use crossterm::event::KeyCode::{
    self, Backspace, Char, Delete, End, Enter, Esc, Home, Left, Tab as TAB,
};
use talaria_workflow::{
    progress::{
        ControlOutcome, ControlRequest,
        live::{ProgressEffect, ProgressInput, ProgressKey, update},
        note_field::TypeKey,
        swarm_view::{Focus, Tab},
    },
    swarm::notes::{LONGEST, Note, Reader},
};

fn types(seat: &mut Seat, text: &str) {
    text.chars()
        .for_each(|letter| drop(seat.press(Char(letter))));
}
fn field(seat: &Seat) -> &talaria_workflow::progress::note_field::NoteField {
    seat.state.note().expect("the field is open")
}
fn at_work() -> Story {
    story::joining().goes_on(20.2)
}

#[test]
fn the_field_for_a_note_looks_like_this() {
    let told = at_work();
    let opens = |(width, height): (u16, u16)| {
        let mut seat = Seat::first(&told, "now", width, height);
        seat.focus("log");
        seat.press(Char('n'));
        types(
            &mut seat,
            "Look at the resize path, too. It is drawn twice there when the window gets smaller.",
        );
        seat.text()
    };
    let picture = include_str!("../snapshots/swarm/note-120x40.txt");
    pretty_eq(&opens((120, 40)), picture);
    let picture = include_str!("../snapshots/swarm/note-80x24.txt");
    pretty_eq(&opens((80, 24)), picture);
    let picture = include_str!("../snapshots/swarm/note-40x12.txt");
    pretty_eq(&opens((40, 12)), picture);
}

/// Every key is a letter while a person writes, and on every tab and page there is a field.
#[test]
fn a_note_is_written_from_everywhere() {
    let told = at_work();
    for (tab, page) in [
        (Tab::Swarm, false),
        (Tab::Map, false),
        (Tab::Team, false),
        (Tab::Board, false),
        (Tab::Swarm, true),
    ] {
        let mut seat = Seat::first(&told, "now", 80, 24);
        show(&mut seat, tab);
        seat.go(Focus::Coordinator);
        if page {
            seat.press(Enter);
        }
        assert!(
            seat.text().contains("n Note"),
            "{tab:?} {page}: {}",
            seat.text()
        );
        seat.press(Char('n'));
        types(&mut seat, "npxs [r");
        assert_eq!(field(&seat).text, "npxs [r", "{tab:?} {page}");
        assert_eq!(field(&seat).to, Reader::Coordinator);
        assert_eq!(seat.state.swarm.tab(), Some(tab));
        let text = seat.text();
        assert!(
            text.contains("The coordinator reads it in its next turn."),
            "{text}"
        );
    }
}

#[test]
fn the_text_can_be_changed_and_is_kept() {
    let told = at_work();
    let mut seat = Seat::first(&told, "now", 120, 40);
    seat.press(Char('n'));
    types(&mut seat, "ab");
    seat.keys(&[Left, Char('x'), Home, Delete, End, Char('c'), Backspace]);
    assert_eq!((&*field(&seat).text, field(&seat).caret), ("xb", 2));
    // A text that was pasted keeps its rows, and only as much as a note can have.
    let paste = |seat: &mut Seat, text: &str| {
        let key = ProgressKey::Type(TypeKey::Text(text.into()));
        update(&mut seat.state, ProgressInput::Key(key))
    };
    paste(&mut seat, "\r\nnext\u{1b}");
    assert_eq!(field(&seat).text, "xb\nnext");
    seat.press(Esc);
    assert!(seat.state.note().is_none());
    seat.press(Char('n'));
    assert_eq!(field(&seat).text, "xb\nnext");
    paste(&mut seat, &"é".repeat(LONGEST));
    assert_eq!(field(&seat).text.chars().count(), LONGEST);
    // It is never drawn over the border.
    assert!(seat.text().lines().all(|row| row.chars().count() == 120));
}

/// What a person writes goes to whom they choose, and what cannot go stays in the field.
#[test]
fn a_note_is_sent_and_a_refused_one_comes_back() {
    let told = at_work();
    let mut seat = Seat::first(&told, "now", 120, 40);
    seat.focus("log");
    seat.press(Char('n'));
    let Reader::Worker(name) = field(&seat).to.clone() else {
        panic!("a worker is selected");
    };
    assert!(seat.text().contains(&format!("Note for {name}")));
    seat.press(TAB);
    assert_eq!(field(&seat).to, Reader::Coordinator);
    seat.press(TAB);
    assert_eq!(field(&seat).to, Reader::Everybody);
    seat.press(TAB);
    assert_eq!(field(&seat).to, Reader::Worker(name));
    seat.press(TAB);
    // Nothing is sent without a text.
    assert!(seat.press(Enter).is_empty());
    assert!(seat.text().contains("Write something first."));
    types(&mut seat, "Hello.");
    let sends = |seat: &mut Seat| {
        let effects = seat.press(KeyCode::Enter);
        let [ProgressEffect::WriteControl(id, ControlRequest::Note { to, text })] = &effects[..]
        else {
            panic!("one note is written");
        };
        assert_eq!((to, &**text), (&Reader::Coordinator, "Hello."));
        *id
    };
    let done = |seat: &mut Seat, id, outcome| {
        update(&mut seat.state, ProgressInput::ControlDone(id, outcome));
    };
    let id = sends(&mut seat);
    // The same key once more does not send it twice.
    assert!(seat.press(Enter).is_empty());
    let reason = "The disk is full.".to_owned();
    done(&mut seat, id, ControlOutcome::Refused { reason });
    assert_eq!(field(&seat).text, "Hello.");
    assert!(seat.text().contains("The disk is full."));
    let id = sends(&mut seat);
    done(&mut seat, id, ControlOutcome::Left { id: "n1".into() });
    assert!(seat.state.note().is_none());
    assert!(
        seat.text()
            .contains("The coordinator reads it in its next turn.")
    );
    // It came too late, and the swarm says so.
    let mut lines = told.board.clone();
    let last = lines.last_mut().unwrap();
    last.n += 1;
    last.by = "you".into();
    last.post = talaria_workflow::swarm::board::Post::Note {
        note: Note::new("n1".into(), Reader::Coordinator, "Hello.").unwrap(),
        refused: Some("the swarm is ending".into()),
    };
    update(
        &mut seat.state,
        ProgressInput::Board(Ok((vec![last.clone()], 1))),
    );
    let text = seat.text();
    assert!(
        text.contains("Nobody reads your note, because the swarm is ending."),
        "{text}"
    );
    seat.press(Char('n'));
    assert_eq!(field(&seat).text, "Hello.");
}

/// The swarm ends while the person is still typing.
#[test]
fn whoever_still_types_when_the_swarm_ends_is_told() {
    let mut told = story::judged();
    told.misses_a_test();
    let open = told.goes_on(6.5);
    let mut seat = Seat::first(&open, "now", 120, 40);
    seat.press(Char('n'));
    types(&mut seat, "Hello.");
    let mut last = open.board.last().unwrap().clone();
    last.n += 1;
    last.post = talaria_workflow::swarm::board::Post::Closed {
        outcome: talaria_workflow::swarm::SwarmOutcome::Stuck,
        reason: "you ended it".into(),
        answer: String::new(),
    };
    update(&mut seat.state, ProgressInput::Board(Ok((vec![last], 1))));
    assert_eq!(field(&seat).text, "Hello.");
    let over = "The swarm is over, so nobody reads a note any more.";
    assert!(seat.text().contains(over), "{}", seat.text());
    assert!(seat.press(Enter).is_empty());
    assert_eq!(field(&seat).text, "Hello.");
    seat.press(Esc);
    assert!(!seat.text().contains("n Note"), "{}", seat.text());
    seat.press(Char('n'));
    assert!(seat.state.note().is_none() && seat.text().contains(over));
}

/// The board has the note, who read it, and whom nobody reads.
#[test]
fn the_board_shows_a_note_and_who_has_read_it() {
    let mut told = story::judged();
    told.says(4.2, "all", "Name it after the ship.");
    told.says(4.3, "@nobody", "Hello.");
    told.says_no();
    let told = told.goes_on(5.5);
    let mut seat = Seat::first(&told, "now", 120, 40);
    show(&mut seat, Tab::Board);
    let text = seat.text();
    for part in [
        "for everybody: Name it after the ship.",
        "4m00s  You          note      nobody reads it, because nobody",
        "read you",
        "Read by the coordinator.",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
}
