//! Writing into a room, stopping the members, and letting a discussion go on.

use super::*;

const MINUTE: u64 = 60_000;

/// An open room in which two members can answer.
fn writing(count: usize) -> (Hermes, RoomsState) {
    let mut hermes = Hermes::new(500).with("default", "r", count);
    hermes.routing = Some(json!({"routing": "everyone", "purpose": "", "notes": "",
        "lead_member_id": ""}));
    let mut state = RoomsState::default();
    state.at("", "launch", 0);
    let effects = state.open(Some(1), false);
    hermes.settle(&mut state, effects);
    hermes.press(&mut state, RoomsKey::Enter);
    (hermes, state)
}

fn send(hermes: &mut Hermes, state: &mut RoomsState, text: &str) {
    let effects = state.update(RoomsInput::Send(text.to_owned()));
    hermes.settle(state, effects);
}

/// Send a message, and the connection is gone before Hermes has it.
fn send_and_die(hermes: &mut Hermes, state: &mut RoomsState, text: &str) {
    hermes.is_down = true;
    let mut effects = state.update(RoomsInput::Send(text.to_owned()));
    let effect = effects.remove(0);
    let RoomsEffect::Send { serial, .. } = effect else {
        panic!("{effect:?}");
    };
    hermes.asked.push(effect);
    let result = Err(lost());
    state.connection(None);
    assert!(state.update(RoomsInput::Sent { serial, result }).is_empty());
}

fn lost() -> Refusal {
    Refusal {
        failure: Failure::Lost,
        words: String::new(),
        was_not_taken: false,
    }
}

fn texts(state: &RoomsState) -> Vec<String> {
    let entries = state.room().unwrap().log().entries().iter();
    let texts = entries.filter_map(|entry| match &entry.what {
        What::Message { text, .. } => Some(text.clone()),
        What::Note(_) => None,
    });
    texts.collect()
}

/// How often this text is in the room of Hermes.
fn copies(hermes: &mut Hermes, text: &str) -> usize {
    let events = hermes.room("r").events.iter();
    events
        .filter(|event| event["payload"]["text"] == text)
        .count()
}

fn ids(hermes: &Hermes) -> Vec<String> {
    let sent = hermes.asked.iter().filter_map(|effect| match effect {
        RoomsEffect::Send { event_id, .. } => Some(event_id.clone()),
        _ => None,
    });
    sent.collect()
}

fn back(state: &RoomsState) -> Option<(&str, &str)> {
    Some((&*state.back()?.text, state.why_back()?))
}

#[test]
fn a_message_goes_out_once_and_then_stands_in_the_room() {
    let (mut hermes, mut state) = writing(2);
    assert_eq!(
        state.who_answers("hello")[1],
        "2 members answer: Ada and bob."
    );
    assert_eq!(state.who_answers("@bob hi")[1], "1 member answers: bob.");
    let effects = state.update(RoomsInput::Send("hello".to_owned()));
    let [RoomsEffect::Send { key: to, .. }] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert_eq!(*to, key("default", "r"));
    // It is on the screen while Hermes has it, and nothing else can go out meanwhile.
    let outgoing = state.outgoing().expect("it is on its way");
    assert_eq!((outgoing.text, outgoing.is_unknown), ("hello", false));
    assert!(
        state
            .update(RoomsInput::Send("hello".to_owned()))
            .is_empty()
    );
    assert_eq!(
        back(&state),
        Some(("hello", "Not sent. Your last message is still on its way."))
    );
    let number = state.back().unwrap().number;
    state.update(RoomsInput::TookBack(number));
    assert_eq!(state.back(), None);
    hermes.settle(&mut state, effects);
    assert_eq!(texts(&state).last().unwrap(), "hello");
    assert_eq!(state.outgoing(), None);
    // It is not on its way any more.
    assert_eq!(state.why_back(), None);
    assert_eq!(copies(&mut hermes, "hello"), 1);
    // The same words again are another message.
    send(&mut hermes, &mut state, "hello");
    assert_eq!(copies(&mut hermes, "hello"), 2);
    assert_eq!(ids(&hermes).len(), 2);
}

#[test]
fn a_message_that_is_too_long_says_so_until_something_is_sent() {
    let (mut hermes, mut state) = writing(2);
    let text = "é".repeat(32 * 1024 + 1);
    assert!(state.update(RoomsInput::Send(text.clone())).is_empty());
    let why = "Not sent. It is longer than the 64 KiB that Hermes takes.";
    assert_eq!(back(&state), Some((&*text, why)));
    let number = state.back().unwrap().number;
    state.update(RoomsInput::TookBack(number));
    // The words are in the box, and the reason stays beside them.
    state.update(RoomsInput::Typed);
    assert_eq!((state.back(), state.why_back()), (None, Some(why)));
    send(&mut hermes, &mut state, "short");
    assert_eq!(state.why_back(), None);
}

#[test]
fn a_lost_answer_brings_no_second_message() {
    for fault in [Fault::LostAfter, Fault::LostBefore] {
        let was_there = matches!(fault, Fault::LostAfter);
        let (mut hermes, mut state) = writing(2);
        hermes.faults.push_back(fault);
        let mut effects = state.update(RoomsInput::Send("hello".to_owned()));
        let answer = hermes.answer(&effects.remove(0));
        let effects = state.update(answer);
        assert!(
            matches!(effects[..], [RoomsEffect::Pause { .. }]),
            "{effects:?}"
        );
        let outgoing = state.outgoing().expect("it still stands there");
        assert!(outgoing.is_unknown && outgoing.said.contains("not known whether"));
        assert_eq!(
            state.obstacle().unwrap(),
            "It is not known yet whether your last message arrived."
        );
        hermes.settle(&mut state, effects);
        assert_eq!(copies(&mut hermes, "hello"), 1);
        assert_eq!(state.outgoing(), None);
        assert_eq!(texts(&state).last().unwrap(), "hello");
        let ids = ids(&hermes);
        assert_eq!(ids.len(), if was_there { 1 } else { 2 });
        assert!(ids.iter().all(|id| *id == ids[0]), "{ids:?}");
        assert_eq!(state.obstacle(), None);
    }
}

#[test]
fn a_message_is_there_once_after_hermes_was_killed_and_started_again() {
    for arrived in [true, false] {
        let (mut hermes, mut state) = writing(3);
        let mut effects = state.update(RoomsInput::Send("hello".to_owned()));
        let effect = effects.remove(0);
        if arrived {
            hermes.answer(&effect);
        }
        hermes.is_down = true;
        let RoomsEffect::Send { serial, .. } = effect else {
            panic!("{effect:?}");
        };
        let effects = state.update(RoomsInput::Sent {
            serial,
            result: Err(lost()),
        });
        let gone = state.connection(None);
        assert!(gone.is_empty());
        // Nobody asks while there is no connection, and the page can be closed meanwhile.
        hermes.asked.clear();
        hermes.settle(&mut state, effects);
        assert_eq!(hermes.asked.len(), 1, "{:?}", hermes.asked);
        state.close();
        assert!(state.is_busy());
        hermes.is_down = false;
        state.at("", "launch", MINUTE);
        let effects = state.connection(Some(2));
        assert!(!effects.is_empty());
        hermes.settle(&mut state, effects);
        assert_eq!(copies(&mut hermes, "hello"), 1, "arrived: {arrived}");
        assert!(!state.is_busy());
        let effects = state.open(Some(2), false);
        hermes.settle(&mut state, effects);
        hermes.press(&mut state, RoomsKey::Enter);
        assert_eq!(texts(&state).last().unwrap(), "hello");
    }
}

#[test]
fn a_message_that_did_not_arrive_for_minutes_comes_back_and_keeps_its_id() {
    let (mut hermes, mut state) = writing(1);
    send_and_die(&mut hermes, &mut state, "hello");
    assert!(state.outgoing().unwrap().is_unknown);
    hermes.is_down = false;
    state.at("", "launch", 30 * MINUTE);
    let effects = state.connection(Some(2));
    hermes.settle(&mut state, effects);
    assert_eq!(
        copies(&mut hermes, "hello"),
        0,
        "nothing goes out by itself"
    );
    let (text, why) = back(&state).unwrap();
    assert_eq!(text, "hello");
    assert!(why.starts_with("Not sent. It did not arrive"), "{why}");
    let number = state.back().unwrap().number;
    state.update(RoomsInput::TookBack(number));
    send(&mut hermes, &mut state, "hello");
    assert_eq!(copies(&mut hermes, "hello"), 1);
    let ids = ids(&hermes);
    assert!(ids.iter().all(|id| *id == ids[0]), "{ids:?}");
    assert_eq!(state.why_back(), None);
}

#[test]
fn what_hermes_refuses_is_in_the_box_again_with_the_reason() {
    let (mut hermes, mut state) = writing(1);
    let cases = [
        (
            Fault::Refused("invalid_params", "text must not be blank", true),
            "Not sent. Hermes says: text must not be blank.",
        ),
        (
            Fault::Refused("runtime_coordination_required", "x", true),
            "Not sent. Hermes is not running this room right now.",
        ),
        (
            Fault::Refused("internal", "The store failed.", false),
            "Not sent. Hermes says: The store failed.",
        ),
        (
            Fault::NoWay,
            "Not sent. There is no way to Hermes: no socket.",
        ),
    ];
    for (fault, why) in cases {
        hermes.faults.push_back(fault);
        send(&mut hermes, &mut state, "hello");
        assert_eq!(back(&state), Some(("hello", why)));
        let number = state.back().unwrap().number;
        state.update(RoomsInput::TookBack(number));
        assert_eq!(state.why_back(), Some(why), "the reason stays");
    }
    assert_eq!(copies(&mut hermes, "hello"), 0);
    let long = "x".repeat(64 * 1024 + 1);
    assert!(state.update(RoomsInput::Send(long.clone())).is_empty());
    assert_eq!(back(&state).unwrap().0, long);
}

/// A failure of Hermes after it took the message looks like a refusal.
#[test]
fn a_refusal_that_does_not_say_that_nothing_was_kept_is_looked_into() {
    let (mut hermes, mut state) = writing(1);
    let mut effects = state.update(RoomsInput::Send("hello".to_owned()));
    let effect = effects.remove(0);
    let RoomsInput::Sent { serial, .. } = hermes.answer(&effect) else {
        panic!("{effect:?}");
    };
    let refusal = Refusal {
        failure: Failure::Refused {
            said: "internal".to_owned(),
        },
        words: "x".to_owned(),
        was_not_taken: false,
    };
    let effects = state.update(RoomsInput::Sent {
        serial,
        result: Err(refusal),
    });
    hermes.settle(&mut state, effects);
    assert_eq!(state.back(), None);
    assert_eq!(copies(&mut hermes, "hello"), 1);
    assert_eq!(texts(&state).last().unwrap(), "hello");
}

#[test]
fn nothing_goes_out_while_hermes_does_not_run_the_room_or_is_not_there() {
    let (mut hermes, mut state) = writing(1);
    hermes.room("r").driver = Some(json!({"running": false, "working": false, "blocked": false,
        "counts": {}, "pending_actions": [], "member_activity": [], "peer_routes": []}));
    hermes.changed(&mut state, &["r"]);
    assert_eq!(
        state.obstacle().unwrap(),
        "Hermes is not running this room right now."
    );
    send(&mut hermes, &mut state, "hello");
    assert_eq!(back(&state).unwrap().0, "hello");
    state.connection(None);
    assert_eq!(
        state.obstacle().unwrap(),
        "There is no connection to Hermes."
    );
    state.update(RoomsInput::WhyNot);
    assert_eq!(state.note(), Some("There is no connection to Hermes."));
    let effects = state.connection(Some(2));
    hermes.settle(&mut state, effects);
    assert_eq!(state.note(), None, "it is not true any more");
    state.connection(None);
    assert!(state.update(RoomsInput::Send("two".to_owned())).is_empty());
    assert_eq!(back(&state).unwrap().0, "hello\n\ntwo", "both are kept");
    assert!(ids(&hermes).is_empty());
}

#[test]
fn a_message_for_one_hermes_never_goes_to_another() {
    let (mut hermes, mut state) = writing(1);
    send_and_die(&mut hermes, &mut state, "hello");
    state.close();
    // Another Hermes has a room with the same profile and the same id.
    let mut other = Hermes::new(500).with("default", "r", 1);
    state.at("other", "launch", MINUTE);
    let effects = state.open(Some(2), true);
    other.settle(&mut state, effects);
    other.press(&mut state, RoomsKey::Enter);
    assert_eq!(state.outgoing(), None);
    assert_eq!(state.obstacle(), None);
    assert_eq!(copies(&mut other, "hello"), 0);
    state.close();
    hermes.is_down = false;
    state.at("", "launch", 2 * MINUTE);
    let effects = state.open(Some(3), false);
    hermes.settle(&mut state, effects);
    assert_eq!(copies(&mut hermes, "hello"), 1);
}

fn answering(turns: Value) -> Value {
    driver(
        json!({"working": true, "counts": turns, "member_activity": [
        {"member_id": "m1", "status": "running", "started_at": NOW}]}),
    )
}

#[test]
fn a_stop_asks_first_and_says_what_it_drops() {
    let (mut hermes, mut state) = writing(1);
    hermes.press(&mut state, RoomsKey::Stop);
    assert_eq!(state.question(), None);
    assert_eq!(
        state.note(),
        Some("Nobody is answering now, so there is nothing to stop.")
    );
    hermes.room("r").driver = Some(answering(json!({"running": 1, "queued": 1, "stopping": 1})));
    hermes.changed(&mut state, &["r"]);
    hermes.press(&mut state, RoomsKey::Stop);
    let text = state.question_text().unwrap();
    assert!(
        text.starts_with("Stop 2 turns? Messages that wait for an answer are dropped too."),
        "{text}"
    );
    // The number is that of now.
    hermes.room("r").driver = Some(answering(json!({"running": 1})));
    hermes.changed(&mut state, &["r"]);
    assert!(state.question_text().unwrap().starts_with("Stop 1 turn?"));
    assert!(state.update(RoomsInput::Answer(false)).is_empty());
    assert!(state.question().is_none() && hermes.stops.is_empty());

    hermes.press(&mut state, RoomsKey::Stop);
    let effects = state.update(RoomsInput::Answer(true));
    assert!(matches!(effects[..], [RoomsEffect::Stop { .. }]));
    hermes.settle(&mut state, effects);
    assert_eq!(state.note(), Some("Hermes stopped 2 turns."));
    assert_eq!(lines(&state, false), "Nobody is answering now.");
    assert_eq!(notes(&state), ["The members were told to stop."]);
}

#[test]
fn a_question_goes_away_when_there_is_nothing_left_to_stop() {
    let (mut hermes, mut state) = writing(1);
    hermes.room("r").driver = Some(answering(json!({"running": 1})));
    hermes.changed(&mut state, &["r"]);
    hermes.press(&mut state, RoomsKey::Stop);
    assert!(state.question().is_some());
    hermes.room("r").driver = Some(driver(json!({})));
    hermes.changed(&mut state, &["r"]);
    assert_eq!(state.question(), None);
    assert!(state.note().unwrap().contains("nothing to stop"));
}

#[test]
fn a_stop_whose_answer_was_lost_is_asked_for_again_as_the_same_one() {
    let (mut hermes, mut state) = writing(1);
    hermes.room("r").driver = Some(answering(json!({"running": 1})));
    hermes.changed(&mut state, &["r"]);
    hermes.press(&mut state, RoomsKey::Stop);
    hermes.faults.extend([Fault::LostAfter, Fault::LostBefore]);
    let effects = state.update(RoomsInput::Answer(true));
    assert_eq!(
        state.obstacle().unwrap(),
        "Hermes has not said yet whether it stopped the members."
    );
    hermes.settle(&mut state, effects);
    assert_eq!(hermes.stops.len(), 1, "{:?}", hermes.stops);
    assert_eq!(
        state.note(),
        Some("Hermes was told to stop them, and has done it.")
    );
    assert_eq!(state.obstacle(), None);
}

/// Somebody sends a message, the answer is lost, and then the person stops the members.
#[test]
fn a_message_that_did_not_arrive_before_a_stop_is_not_sent_again() {
    let (mut hermes, mut state) = writing(1);
    hermes.room("r").driver = Some(answering(json!({"running": 1})));
    hermes.changed(&mut state, &["r"]);
    hermes.faults.push_back(Fault::LostBefore);
    let mut effects = state.update(RoomsInput::Send("hello".to_owned()));
    let answer = hermes.answer(&effects.remove(0));
    let waiting = state.update(answer);
    hermes.press(&mut state, RoomsKey::Stop);
    let stop = state.update(RoomsInput::Answer(true));
    hermes.settle(&mut state, stop);
    hermes.settle(&mut state, waiting);
    assert_eq!(copies(&mut hermes, "hello"), 0);
    assert_eq!(
        back(&state),
        Some((
            "hello",
            "Not sent. It had not arrived when the members were told to stop."
        ))
    );
}

/// A discussion about the first message that came to its limit.
fn paused() -> (Hermes, RoomsState) {
    let (mut hermes, mut state) = writing(1);
    bound(&mut hermes);
    hermes.room("r").driver = Some(driver(json!({"max_continues": 2})));
    hermes.changed(&mut state, &["r"]);
    (hermes, state)
}

fn bound(hermes: &mut Hermes) {
    let payload = json!({"status": "bounded", "reason_code": "max_rounds",
        "discussion_event_id": "e1", "thread_id": "t"});
    hermes.add("r", "room.activity", payload);
}

fn further(state: &RoomsState) -> Option<Further> {
    state.room().unwrap().paused().map(|paused| paused.further)
}

#[test]
fn a_paused_discussion_goes_on_as_often_as_the_room_allows() {
    let (mut hermes, mut state) = paused();
    let paused = state.room().unwrap().paused().unwrap();
    assert_eq!(
        paused.text("Ctrl+T"),
        "The discussion is paused. Ctrl+T lets it go on (2 more times)."
    );
    hermes.press(&mut state, RoomsKey::Continue);
    assert_eq!(further(&state), None, "it goes on");
    assert_eq!(state.note(), None, "and the room says so itself");
    hermes.press(&mut state, RoomsKey::Continue);
    assert_eq!(state.note(), Some("No discussion is paused here."));
    for left in [Some(1), None] {
        bound(&mut hermes);
        hermes.changed(&mut state, &["r"]);
        match left {
            Some(_) => {
                assert_eq!(further(&state), Some(Further::Yes(left)));
                hermes.press(&mut state, RoomsKey::Continue);
            }
            None => assert_eq!(further(&state), Some(Further::UsedUp(2))),
        }
    }
    let asked = hermes.asked.len();
    hermes.press(&mut state, RoomsKey::Continue);
    assert_eq!(hermes.asked.len(), asked, "nothing is asked for in vain");
    assert!(
        state
            .note()
            .unwrap()
            .contains("as often as this room allows")
    );
    // A new message is what is talked about from now on.
    hermes.say("r");
    hermes.changed(&mut state, &["r"]);
    assert_eq!(further(&state), None);
}

#[test]
fn a_paused_discussion_ends_with_a_stop_or_other_members_and_not_with_another_thread() {
    for (kind, expected) in [
        ("room.stop_requested", Further::Stopped),
        ("room.members_changed", Further::Reseated),
    ] {
        let (mut hermes, mut state) = paused();
        hermes.add("r", kind, json!({}));
        hermes.changed(&mut state, &["r"]);
        assert_eq!(further(&state), Some(expected));
        hermes.press(&mut state, RoomsKey::Continue);
        assert!(state.note().unwrap().contains("can't go on any more"));
    }
    let (mut hermes, mut state) = paused();
    send(&mut hermes, &mut state, "something else");
    assert_eq!(further(&state), Some(Further::Yes(Some(2))));
}

#[test]
fn a_lost_answer_never_lets_a_discussion_go_on_twice() {
    let (mut hermes, mut state) = paused();
    hermes.faults.push_back(Fault::LostAfter);
    hermes.press(&mut state, RoomsKey::Continue);
    let is_grant = |effect: &&RoomsEffect| matches!(effect, RoomsEffect::Continue { .. });
    assert_eq!(hermes.asked.iter().filter(is_grant).count(), 1);
    assert!(state.note().unwrap().contains("The answer was lost"));
    assert_eq!(further(&state), None, "the room says that it goes on");
    hermes.faults.push_back(Fault::Refused(
        "invalid_params",
        "this discussion is not paused",
        true,
    ));
    bound(&mut hermes);
    hermes.changed(&mut state, &["r"]);
    hermes.press(&mut state, RoomsKey::Continue);
    assert_eq!(
        state.note(),
        Some("The discussion does not go on. Hermes says: this discussion is not paused.")
    );
}

#[test]
fn a_person_who_left_is_told_that_a_message_came_back() {
    let (mut hermes, mut state) = writing(1);
    let mut effects = state.update(RoomsInput::Send("hello".to_owned()));
    state.close();
    hermes
        .faults
        .push_back(Fault::Refused("invalid_params", "no", true));
    let answer = hermes.answer(&effects.remove(0));
    let effects = state.update(answer);
    let [RoomsEffect::Tell(text)] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert_eq!(
        text,
        "Your message to the group chat Room r is in the box of that room again. Not sent. Hermes says: no."
    );
    let effects = state.open(Some(1), false);
    hermes.settle(&mut state, effects);
    assert_eq!(state.back(), None, "no room is open");
    hermes.press(&mut state, RoomsKey::Enter);
    assert_eq!(state.back().unwrap().text, "hello");
}
