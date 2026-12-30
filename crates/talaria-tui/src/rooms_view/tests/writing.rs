//! The box of a room, the line about who answers, and the questions and answers around them.

use super::*;

fn row_of(rows: &[String], text: &str) -> usize {
    let found = rows.iter().position(|row| row.contains(text));
    found.unwrap_or_else(|| panic!("{text}: {rows:#?}"))
}

#[test]
fn the_line_says_who_answers_before_a_message_goes_out() {
    for (width, height) in [(120, 30), (60, 24), (60, 12)] {
        let mut screen = Screen::open(&["#1", "#2"], width, height);
        let empty = screen.drawn();
        assert!(!empty.join(" ").contains("answer:"), "{empty:?}");
        screen.write("jk hello");
        let rows = screen.drawn();
        assert_eq!(screen.draft(), "jk hello", "letters belong to the box");
        let line = row_of(&rows, "2 members answer: ada and bob.");
        let text = row_of(&rows, "jk hello");
        assert!(line < text, "{rows:#?}");
        // Nothing jumps when somebody begins to write, and the last row stays free.
        assert_eq!(rows[..line], empty[..line]);
        assert_eq!(rows[usize::from(height) - 1], "");
        screen.write(" @bob");
        row_of(&screen.drawn(), "1 member answers: bob.");
        screen.write("by");
        row_of(
            &screen.drawn(),
            "Nobody here is called @bobby: 2 members answer",
        );
        screen.press(KeyCode::Enter);
        let rows = screen.drawn();
        assert_eq!(screen.draft(), "");
        assert_eq!(screen.log.len(), 3);
        row_of(&rows, "jk hello @bobby");
        // The box knows no earlier message.
        screen.press(KeyCode::Up);
        assert_eq!(screen.draft(), "");
        // Enter in an empty box sends nothing.
        screen.press(KeyCode::Enter);
        assert_eq!(screen.log.len(), 3);
    }
}

#[test]
fn a_draft_waits_for_the_person_and_a_paste_is_one_text() {
    let mut screen = Screen::open(&["#1", "#2"], 60, 24);
    screen.drawn();
    let input = paste(&screen.state, "one\ntwo\nthree", &mut screen.sheet);
    assert_eq!(input, None, "Enter in a paste sends nothing");
    assert_eq!(screen.draft(), "one\ntwo\nthree");
    screen.drawn();
    // The arrows move in the text, and at its edge among the messages.
    screen.press(KeyCode::Up);
    screen.press(KeyCode::Up);
    screen.write("a ");
    assert_eq!(screen.draft(), "onea \ntwo\nthree");
    screen.press(KeyCode::Home);
    screen.write("b ");
    assert_eq!(screen.draft(), "b onea \ntwo\nthree");
    // This key goes to the end of the row while there is a text, and opens the details else.
    screen.ctrl('e');
    screen.write("!");
    assert_eq!(screen.draft(), "b onea !\ntwo\nthree");
    screen.press(KeyCode::Esc);
    assert!(screen.state.room().is_none());
    assert_eq!(paste(&screen.state, "nowhere", &mut screen.sheet), None);
    let effects = screen.state.update(RoomsInput::Key(RoomsKey::Enter));
    screen.settle(effects);
    let rows = screen.drawn();
    assert_eq!(screen.draft(), "b onea !\ntwo\nthree");
    row_of(&rows, "three");
    assert_eq!(screen.log.len(), 2, "nothing goes out by itself");
    // The page can be closed too.
    screen.state.close();
    screen.sheet.reopen(Some(LocalZone::utc()));
    let mut again = listed(&[("work", room("r", "Plans", 0.0))]);
    let effects = again.update(RoomsInput::Key(RoomsKey::Enter));
    screen.state = again;
    screen.settle(effects);
    screen.drawn();
    assert_eq!(screen.draft(), "b onea !\ntwo\nthree");
}

fn refusal(failure: Failure, was_not_taken: bool) -> Refusal {
    Refusal {
        failure,
        words: "The room is full".to_owned(),
        was_not_taken,
    }
}

#[test]
fn a_refused_message_is_in_the_box_with_the_reason() {
    for width in [120, 60] {
        let mut screen = Screen::open(&["#1"], width, 24);
        let said = "invalid_params".to_owned();
        screen.refusal = Some(refusal(Failure::Refused { said }, true));
        screen.write("hello there");
        screen.press(KeyCode::Enter);
        let rows = screen.drawn();
        assert_eq!(screen.draft(), "hello there");
        assert_eq!(screen.state.back(), None, "the page knows that it is there");
        let why = row_of(&rows, "Not sent. Hermes says: The room is full.");
        assert!(why < row_of(&rows, "2 members answer"));
        // What was written meanwhile is not lost either.
        screen.press(KeyCode::Enter);
        assert_eq!(screen.log.len(), 2);
        assert_eq!(screen.draft(), "");
        assert!(!screen.drawn().join(" ").contains("Not sent"));
    }
}

#[test]
fn a_message_that_may_have_arrived_stands_there_and_a_second_one_waits() {
    for width in [120, 60] {
        let mut screen = Screen::open(&["#1"], width, 24);
        screen.refusal = Some(refusal(Failure::Lost, false));
        screen.write("first");
        screen.press(KeyCode::Enter);
        let rows = screen.drawn();
        let text = rows.join(" ");
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            words.contains("You first It is not known whether this arrived."),
            "{words}"
        );
        assert!(
            words.contains("sends it again only if it is not there."),
            "{words}"
        );
        screen.write("second");
        let rows = screen.drawn();
        let words = rows.join(" ");
        assert!(words.contains("Enter sends nothing now."), "{rows:#?}");
        // The key makes Talaria look for the first one once more, and that answer is lost too.
        screen.refusal = Some(refusal(Failure::Lost, false));
        screen.press(KeyCode::Enter);
        assert_eq!(screen.draft(), "second");
        assert_eq!(screen.log.len(), 1);
        let rows = screen.drawn();
        let words = rows.join(" ");
        assert!(words.contains("It is not known yet whether your last message arrived."));
        assert!(
            words.contains("It is not known whether this arrived."),
            "{rows:#?}"
        );
    }
}

#[test]
fn a_room_that_hermes_does_not_run_takes_nothing() {
    let mut screen = Screen::open(&["#1"], 60, 24);
    screen.write("hello");
    screen.driver = driver(&json!({"running": false}));
    screen.changed();
    let text = screen.drawn().join(" ");
    assert!(
        text.contains("Enter sends nothing now. Hermes is not running"),
        "{text}"
    );
    screen.press(KeyCode::Enter);
    assert_eq!(screen.draft(), "hello");
    let text = screen.drawn().join(" ");
    assert!(text.contains("Hermes is not running this room right now."));
    screen.driver = driver(&json!({}));
    screen.changed();
    screen.state.connection(None);
    screen.press(KeyCode::Enter);
    assert_eq!((screen.draft(), screen.log.len()), ("hello", 1));
    let text = screen.drawn().join(" ");
    assert!(text.contains("There is no connection to Hermes."), "{text}");
}

#[test]
fn the_question_before_a_stop_is_there_whole() {
    for (width, height) in [(120, 24), (60, 14)] {
        let mut screen = Screen::open(&["#1"], width, height);
        assert!(!screen.drawn().join(" ").contains("Ctrl+X stop"));
        screen.driver = driver(
            &json!({"working": true, "counts": {"running": 1, "queued": 1},
            "member_activity": [{"member_id": "m1", "status": "running", "started_at": NOW}]}),
        );
        screen.changed();
        assert!(screen.drawn().join(" ").contains("Ctrl+X stop"));
        screen.write("draft");
        screen.ctrl('x');
        let rows = screen.drawn();
        let words = rows.join(" ");
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            words.contains("Stop 2 turns? Messages that wait for an answer are dropped too. Enter stops them, Esc does not."),
            "{rows:#?}"
        );
        assert!(
            screen
                .sheet
                .question()
                .answer(
                    None,
                    Instant::now() + std::time::Duration::from_secs(9),
                    std::time::Duration::from_millis(250),
                    std::time::Duration::from_millis(750),
                )
                .is_ok()
        );
        // Other keys go nowhere while it stands there.
        screen.write("abc");
        screen.press(KeyCode::Esc);
        assert_eq!(screen.state.question(), None);
        assert_eq!(screen.draft(), "draft");
    }
}

#[test]
fn a_paused_discussion_offers_to_go_on() {
    let mut screen = Screen::open(&["#1"], 60, 24);
    screen.driver = driver(&json!({"max_continues": 5}));
    screen.log.push(
        json!({"room_id": "r", "seq": 2, "event_id": "e2", "kind": "room.activity",
        "actor": {"kind": "gateway", "id": "g"}, "created_at": NOW, "payload": {
            "status": "bounded", "reason_code": "max_rounds", "discussion_event_id": "e1",
            "thread_id": "t"}}),
    );
    screen.changed();
    let rows = screen.drawn();
    let words = rows.join(" ");
    assert!(
        words.contains("The discussion is paused. Ctrl+T lets it go on (5"),
        "{rows:#?}"
    );
    assert!(words.contains("Ctrl+T go on"), "{rows:#?}");
}

#[test]
fn a_long_text_leaves_the_messages_and_the_cursor_on_the_screen() {
    let text: Vec<String> = (1..=40).map(|n| format!("line {n}")).collect();
    for (width, height) in [
        (120, 40),
        (60, 24),
        (60, 12),
        (40, 8),
        (24, 6),
        (10, 3),
        (1, 1),
    ] {
        let mut screen = Screen::open(&["#1", "#2"], width, height);
        screen.drawn();
        let _ = paste(&screen.state, &text.join("\n"), &mut screen.sheet);
        let rows = screen.drawn();
        if height >= 12 {
            row_of(&rows, "line 40");
            assert!(!told(&rows).is_empty(), "{rows:#?}");
            row_of(&rows, "members answer");
        }
        if height > 1 {
            assert_eq!(rows[usize::from(height) - 1], "", "{rows:#?}");
        }
        screen.press(KeyCode::Enter);
        screen.drawn();
    }
}
