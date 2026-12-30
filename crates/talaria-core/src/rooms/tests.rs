//! The page against a small Hermes with rooms of its own.

use std::collections::{BTreeMap, VecDeque};

use hermes_contract::schemas::{GroupsLogResult, GroupsStateResult};
use serde_json::{Value, json};

use super::*;
use crate::local_zone::LocalZone;

/// 2026-12-29 14:00 UTC.
const NOW: f64 = 1_798_552_800.0;

struct Room {
    name: String,
    epoch: i64,
    created_at: f64,
    updated_at: f64,
    events: Vec<Value>,
    driver: Option<Value>,
    disbanded: bool,
}

#[derive(Default)]
struct Hermes {
    rooms: BTreeMap<(String, String), Room>,
    /// So many events go into one page, whatever was asked for.
    page: usize,
    asked: Vec<RoomsEffect>,
    unread: Vec<String>,
    is_down: bool,
    /// What happens to the next requests that change something.
    faults: VecDeque<Fault>,
    /// The numbers of the messages by the ids they were sent with.
    taken: BTreeMap<String, u64>,
    /// Every id of a stop.
    stops: Vec<String>,
    routing: Option<Value>,
}

/// What goes wrong with a request that changes something.
enum Fault {
    /// Hermes did it, and its answer was lost.
    LostAfter,
    /// It never came to Hermes.
    LostBefore,
    NoWay,
    /// Hermes says no. With `true` it also says that it kept nothing.
    Refused(&'static str, &'static str, bool),
}

fn key(profile: &str, id: &str) -> RoomKey {
    RoomKey {
        profile: profile.to_owned(),
        room_id: id.to_owned(),
    }
}

fn event(seq: usize, kind: &str, actor: Value, payload: Value) -> Value {
    json!({"room_id": "r", "seq": seq, "event_id": format!("e{seq}"), "kind": kind,
        "actor": actor, "authority_epoch": 1, "payload": payload, "created_at": NOW + seq as f64})
}

fn user(seq: usize, text: &str) -> Value {
    let actor = json!({"kind": "user", "id": "desktop"});
    event(
        seq,
        "message.user",
        actor,
        json!({"text": text, "thread_id": "t"}),
    )
}

fn driver(more: Value) -> Value {
    let mut status = json!({"running": true, "working": false, "blocked": false, "counts": {},
        "pending_actions": [], "member_activity": [], "peer_routes": []});
    for (key, value) in more.as_object().unwrap() {
        status[key] = value.clone();
    }
    status
}

fn asks_for(command: &str) -> Value {
    driver(json!({
        "working": true,
        "member_activity": [{"member_id": "m1", "status": "running", "started_at": NOW}],
        "pending_actions": [{"kind": "approval", "member_id": "m1", "task_id": "t1",
            "execution_generation": 1, "session_id": "s", "request_id": "q",
            "approval": {"command": command, "description": "deletes files",
                "choices": ["once", "deny"], "deadline_at": NOW + 300.0}}],
    }))
}

impl Hermes {
    fn new(page: usize) -> Self {
        Self {
            page,
            ..Self::default()
        }
    }

    /// Make a room with `count` messages.
    fn with(mut self, profile: &str, id: &str, count: usize) -> Self {
        let room = Room {
            name: format!("Room {id}"),
            epoch: 1,
            created_at: NOW,
            updated_at: NOW,
            events: Vec::new(),
            driver: Some(driver(json!({}))),
            disbanded: false,
        };
        self.rooms.insert((profile.to_owned(), id.to_owned()), room);
        for _ in 0..count {
            self.say(id);
        }
        self
    }

    fn room(&mut self, id: &str) -> &mut Room {
        let mut rooms = self.rooms.iter_mut();
        rooms.find(|((_, held), _)| held == id).unwrap().1
    }

    fn say(&mut self, id: &str) {
        let room = self.room(id);
        let seq = room.events.len() + 1;
        room.events.push(user(seq, &format!("message {seq}")));
        room.updated_at += 1.0;
    }

    fn add(&mut self, id: &str, kind: &str, payload: Value) {
        let room = self.room(id);
        let seq = room.events.len() + 1;
        let gateway = json!({"kind": "gateway", "id": "g"});
        room.events.push(event(seq, kind, gateway, payload));
    }

    fn wire(room: &Room, id: &str, has_latest: bool) -> Value {
        let mut value = json!({"room_id": id, "name": room.name, "authority_epoch": room.epoch,
            "authority_gateway_id": "g", "created_at": room.created_at, "revision": 1,
            "updated_at": room.updated_at, "members": [
                {"member_id": "m1", "profile": "ada", "handle": "ada", "display_name": "Ada"},
                {"member_id": "m2", "profile": "bob", "handle": "bob"}]});
        if has_latest {
            value["latest_seq"] = json!(room.events.len());
        }
        if room.disbanded {
            value["disbanded_at"] = json!(NOW);
        }
        value
    }

    fn answer(&mut self, effect: &RoomsEffect) -> RoomsInput {
        self.asked.push(effect.clone());
        let refused = |said: &str| Failure::Refused {
            said: said.to_owned(),
        };
        match effect.clone() {
            RoomsEffect::Pause { serial, .. } => RoomsInput::Again { serial },
            RoomsEffect::List { serial } => {
                let mut list = RoomList::default();
                for ((profile, id), room) in &self.rooms {
                    let room = serde_json::from_value(Self::wire(room, id, false)).unwrap();
                    list.add(profile, &[room]);
                }
                list.unread.clone_from(&self.unread);
                let result = if self.is_down {
                    Err(Failure::Lost)
                } else {
                    Ok(list)
                };
                RoomsInput::Listed { serial, result }
            }
            RoomsEffect::State {
                serial,
                key,
                with_disbanded,
            } => {
                let room = self.rooms.get(&(key.profile, key.room_id.clone()));
                let result = match room {
                    _ if self.is_down => Err(Failure::Lost),
                    None => Err(refused("permission_denied")),
                    Some(room) if room.disbanded && !with_disbanded => {
                        Err(refused("invalid_params"))
                    }
                    Some(room) => {
                        let mut value = json!({"room": Self::wire(room, &key.room_id, true)});
                        if let Some(context) = &self.routing {
                            value["context"] = context.clone();
                        }
                        if let Some(driver) = room.driver.as_ref().filter(|_| !room.disbanded) {
                            value["driver_status"] = driver.clone();
                        }
                        let answer: GroupsStateResult = serde_json::from_value(value).unwrap();
                        Ok(Box::new(answer))
                    }
                };
                RoomsInput::State { serial, result }
            }
            RoomsEffect::Log {
                serial,
                key,
                since,
                limit,
            } => {
                let result = match self.rooms.get(&(key.profile, key.room_id)) {
                    _ if self.is_down => Err(Failure::Lost),
                    None => Err(refused("permission_denied")),
                    Some(room) if room.disbanded || since > room.events.len() as u64 => {
                        Err(refused("invalid_params"))
                    }
                    Some(room) => {
                        let limit = self.page.min(limit as usize);
                        let since = since as usize;
                        let end = (since + limit).min(room.events.len());
                        let events = &room.events[since..end];
                        let answer: GroupsLogResult = serde_json::from_value(json!({
                            "events": events, "cursor": end, "latest_seq": room.events.len(),
                            "has_more": end < room.events.len(),
                            "authority": {"epoch": room.epoch, "gateway_id": "g"}}))
                        .unwrap();
                        Ok(Box::new(answer))
                    }
                };
                RoomsInput::Log { serial, result }
            }
            RoomsEffect::Send {
                serial,
                key,
                event_id,
                text,
            } => {
                let result = self.change(|hermes| hermes.take_in(&key.room_id, &event_id, &text));
                let result = result.map(|seq| Sent { seq });
                RoomsInput::Sent { serial, result }
            }
            RoomsEffect::Stop {
                serial,
                key,
                cancel_id,
            } => {
                let result = self.change(|hermes| {
                    if !hermes.stops.contains(&cancel_id) {
                        hermes.stops.push(cancel_id.clone());
                        hermes.add(
                            &key.room_id,
                            "room.stop_requested",
                            json!({"cancel_id": cancel_id}),
                        );
                        hermes.room(&key.room_id).driver = Some(driver(json!({})));
                    }
                    2
                });
                RoomsInput::Stopped { serial, result }
            }
            RoomsEffect::Continue {
                serial,
                key,
                discussion,
            } => {
                let result = self.change(|hermes| {
                    let events = &hermes.room(&key.room_id).events;
                    let is_grant = |event: &&Value| event["kind"] == "room.continued";
                    let grant = events.iter().filter(is_grant).count() + 1;
                    let payload = json!({"discussion_event_id": discussion, "thread_id": "t",
                        "grant": grant});
                    hermes.add(&key.room_id, "room.continued", payload);
                });
                RoomsInput::Continued { serial, result }
            }
            RoomsEffect::Tell(text) => panic!("nobody asks Hermes this: {text}"),
        }
    }

    /// Do something, unless the next fault is about it.
    fn change<T>(&mut self, act: impl FnOnce(&mut Self) -> T) -> Result<T, Refusal> {
        let refused = |failure, words: &str, was_not_taken| {
            Err(Refusal {
                failure,
                words: words.to_owned(),
                was_not_taken,
            })
        };
        if self.is_down {
            return refused(Failure::NotConnected("no socket".to_owned()), "", false);
        }
        match self.faults.pop_front() {
            None => Ok(act(self)),
            Some(Fault::LostAfter) => {
                act(self);
                refused(Failure::Lost, "", false)
            }
            Some(Fault::LostBefore) => refused(Failure::Lost, "", false),
            Some(Fault::NoWay) => refused(Failure::NotConnected("no socket".to_owned()), "", false),
            Some(Fault::Refused(said, words, was_not_taken)) => {
                let said = said.to_owned();
                refused(Failure::Refused { said }, words, was_not_taken)
            }
        }
    }

    /// Hermes keeps one message for one id.
    fn take_in(&mut self, room: &str, id: &str, text: &str) -> u64 {
        if let Some(seq) = self.taken.get(id) {
            return *seq;
        }
        let place = self.room(room);
        let seq = place.events.len() + 1;
        let mut said = user(seq, text);
        let digest = <sha2::Sha256 as sha2::Digest>::digest(id.as_bytes());
        let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        said["event_id"] = json!(format!("user:{hex}"));
        said["payload"]["thread_id"] = json!(id);
        place.events.push(said);
        self.taken.insert(id.to_owned(), seq as u64);
        seq as u64
    }

    /// Answer everything until nothing is asked any more.
    fn settle(&mut self, state: &mut RoomsState, effects: Vec<RoomsEffect>) {
        let mut waiting = VecDeque::from(effects);
        let mut left = 10_000;
        while let Some(effect) = waiting.pop_front() {
            if matches!(effect, RoomsEffect::Tell(_)) {
                self.asked.push(effect);
                continue;
            }
            left -= 1;
            assert!(left > 0, "it asks for ever: {effect:?}");
            let answer = self.answer(&effect);
            waiting.extend(state.update(answer));
        }
    }

    fn press(&mut self, state: &mut RoomsState, key: RoomsKey) {
        let effects = state.update(RoomsInput::Key(key));
        self.settle(state, effects);
    }

    fn changed(&mut self, state: &mut RoomsState, ids: &[&str]) {
        let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
        let effects = state.changed(Some(&ids));
        self.settle(state, effects);
    }

    fn opened(&mut self) -> RoomsState {
        let mut state = RoomsState::default();
        let effects = state.open(Some(1), false);
        self.settle(&mut state, effects);
        state
    }

    /// The first room of the list, open.
    fn in_room(&mut self) -> RoomsState {
        let mut state = self.opened();
        self.press(&mut state, RoomsKey::Enter);
        state
    }
}

mod posting;

/// The messages that are here, as the numbers in their texts.
fn numbers(state: &RoomsState) -> Vec<usize> {
    let entries = state.room().unwrap().log().entries().iter();
    let texts = entries.filter_map(|entry| match &entry.what {
        What::Message { text, .. } => text.strip_prefix("message ")?.parse().ok(),
        What::Note(_) => None,
    });
    texts.collect()
}

fn notes(state: &RoomsState) -> Vec<String> {
    let entries = state.room().unwrap().log().entries().iter();
    let texts = entries.filter_map(|entry| match &entry.what {
        What::Note(text) => Some(text.clone()),
        What::Message { .. } => None,
    });
    texts.collect()
}

fn names(state: &RoomsState) -> Vec<&str> {
    let rows = state.index().rows().iter();
    rows.map(|row| &*row.about.name).collect()
}

fn mark(state: &RoomsState, id: &str) -> Option<String> {
    let mut rows = state.index().rows().iter();
    let row = rows.find(|row| row.about.key.room_id == id).unwrap();
    row.mark().map(|said| said.text.clone())
}

fn lines(state: &RoomsState, in_full: bool) -> String {
    let keys = KeyNames {
        attention: "Alt+A".to_owned(),
        details: "F2".to_owned(),
        reload: "Ctrl+R".to_owned(),
    };
    let status = state.room().unwrap().status().expect("a status");
    let lines = status.lines(Some(&LocalZone::utc()), &keys, false, in_full);
    let texts: Vec<String> = lines.into_iter().map(|line| line.text).collect();
    texts.join("\n")
}

#[test]
fn the_list_has_the_rooms_of_all_profiles_with_the_newest_change_first() {
    let mut hermes = Hermes::new(500)
        .with("default", "a", 1)
        .with("two", "b", 5)
        .with("three", "c", 3);
    hermes.unread = vec!["four".to_owned()];
    let state = hermes.opened();
    assert_eq!(names(&state), ["Room b", "Room c", "Room a"]);
    assert_eq!(state.index().rows()[0].about.key.profile, "two");
    assert_eq!(state.index().rows()[0].about.members[0].name, "Ada");
    assert_eq!(state.index().unread(), ["four"]);
}

#[test]
fn marks_are_read_only_for_the_rows_on_the_screen_and_a_few_at_a_time() {
    let mut hermes = Hermes::new(500);
    for n in 0..60 {
        hermes = hermes.with("default", &format!("r{n:02}"), n);
    }
    hermes.room("r58").driver = Some(asks_for("rm -rf x"));
    let mut state = hermes.opened();
    assert_eq!(hermes.asked.len(), 1, "{:?}", hermes.asked);

    let on_screen = |from: usize| -> Vec<RoomKey> {
        let rows = state_keys(&state);
        rows[from..from + 10].to_vec()
    };
    let shown = on_screen(0);
    let mut effects = state.update(RoomsInput::Shown(shown.clone()));
    assert_eq!(effects.len(), 3, "a few at a time");
    let mut waiting = VecDeque::from(std::mem::take(&mut effects));
    let mut asked = Vec::new();
    while let Some(effect) = waiting.pop_front() {
        let RoomsEffect::State { key, .. } = &effect else {
            panic!("{effect:?}");
        };
        asked.push(key.clone());
        let answer = hermes.answer(&effect);
        waiting.extend(state.update(answer));
        assert!(waiting.len() <= 3);
    }
    asked.sort();
    let mut wanted = shown.clone();
    wanted.sort();
    assert_eq!(asked, wanted, "each row once, and no other");
    assert_eq!(
        mark(&state, "r58").as_deref(),
        Some("Ada needs your approval")
    );
    assert_eq!(mark(&state, "r59").as_deref(), Some("quiet"));
    assert_eq!(mark(&state, "r00"), None);
    assert!(state.update(RoomsInput::Shown(shown)).is_empty());
}

fn state_keys(state: &RoomsState) -> Vec<RoomKey> {
    let rows = state.index().rows().iter();
    rows.map(|row| row.about.key.clone()).collect()
}

#[test]
fn a_change_costs_the_list_one_small_read() {
    let mut hermes = Hermes::new(500);
    for n in 0..30 {
        hermes = hermes.with("default", &format!("r{n:02}"), n);
    }
    let mut state = hermes.opened();
    let shown = state_keys(&state)[..10].to_vec();
    let effects = state.update(RoomsInput::Shown(shown));
    hermes.settle(&mut state, effects);

    // One that waits changes about once a second.
    hermes.room("r25").driver = Some(asks_for("make"));
    hermes.asked.clear();
    for _ in 0..20 {
        hermes.changed(&mut state, &["r25"]);
    }
    assert_eq!(hermes.asked.len(), 20, "{:?}", hermes.asked);
    assert_eq!(
        mark(&state, "r25").as_deref(),
        Some("Ada needs your approval")
    );

    // Several changes while one read is on its way are read once more.
    let ids = ["r25".to_owned()];
    let first = state.changed(Some(&ids));
    assert_eq!(first.len(), 1);
    for _ in 0..5 {
        assert_eq!(state.changed(Some(&ids)), []);
    }
    hermes.asked.clear();
    hermes.settle(&mut state, first);
    assert_eq!(hermes.asked.len(), 2);

    // A room below the screen comes up when it changes.
    hermes.say("r03");
    hermes.room("r03").updated_at = NOW + 500.0;
    hermes.changed(&mut state, &["r03"]);
    assert_eq!(names(&state)[0], "Room r03");
}

#[test]
fn a_new_room_comes_into_the_list_and_one_that_cannot_be_read_costs_nothing_more() {
    let mut hermes = Hermes::new(500).with("default", "a", 1);
    let mut state = hermes.opened();
    hermes = hermes.with("two", "b", 4);
    hermes.changed(&mut state, &["b"]);
    assert_eq!(names(&state), ["Room b", "Room a"]);

    hermes.asked.clear();
    for _ in 0..10 {
        hermes.changed(&mut state, &["of-another-person"]);
    }
    assert_eq!(hermes.asked.len(), 1, "{:?}", hermes.asked);
}

#[test]
fn a_room_that_was_made_while_the_list_is_read_is_not_missed() {
    let mut hermes = Hermes::new(500).with("default", "a", 1);
    let mut state = RoomsState::default();
    let effects = state.open(Some(1), false);
    let old = hermes.answer(&effects[0]);
    hermes = hermes.with("default", "b", 1);
    assert_eq!(state.changed(Some(&["b".to_owned()])), []);
    let effects = state.update(old);
    hermes.settle(&mut state, effects);
    assert_eq!(names(&state).len(), 2);
}

#[test]
fn the_selection_stays_on_its_room_when_the_order_changes() {
    let mut hermes = Hermes::new(500)
        .with("default", "a", 1)
        .with("default", "b", 2)
        .with("default", "c", 3);
    let mut state = hermes.opened();
    hermes.press(&mut state, RoomsKey::Down);
    assert_eq!(state.index().selected().unwrap().about.name, "Room b");
    hermes.room("a").updated_at = NOW + 100.0;
    hermes.changed(&mut state, &["a"]);
    assert_eq!(names(&state), ["Room a", "Room c", "Room b"]);
    assert_eq!(state.index().selected().unwrap().about.name, "Room b");
    hermes.press(&mut state, RoomsKey::Enter);
    assert_eq!(state.room().unwrap().about().name, "Room b");
}

#[test]
fn a_room_opens_at_its_newest_messages_and_older_ones_load_without_a_gap() {
    for page in [1, 3, 7, 100, 500] {
        let mut hermes = Hermes::new(page).with("default", "r", 257);
        let mut state = hermes.in_room();
        assert_eq!(
            numbers(&state),
            (158..=257).collect::<Vec<_>>(),
            "page {page}"
        );
        assert_eq!(state.room().unwrap().anchor(), Anchor::Bottom);
        assert_eq!(state.room().unwrap().top(), Top::More);
        let mut rounds = 0;
        while state.room().unwrap().top() == Top::More {
            let effects = state.update(RoomsInput::Older);
            assert_eq!(effects.len(), 1);
            assert_eq!(state.update(RoomsInput::Older), [], "one page at a time");
            hermes.settle(&mut state, effects);
            rounds += 1;
        }
        assert_eq!(rounds, 2);
        assert_eq!(
            numbers(&state),
            (1..=257).collect::<Vec<_>>(),
            "page {page}"
        );
        assert_eq!(state.room().unwrap().top(), Top::Start);
    }
}

#[test]
fn messages_that_come_while_older_ones_load_go_to_their_place() {
    let mut hermes = Hermes::new(4).with("default", "r", 150);
    let mut state = hermes.in_room();
    let mut older = VecDeque::from(state.update(RoomsInput::Older));
    // Between two parts of the older page a new message comes, and its answer is read first.
    while let Some(effect) = older.pop_front() {
        let answer = hermes.answer(&effect);
        hermes.say("r");
        hermes.changed(&mut state, &["r"]);
        older.extend(state.update(answer));
    }
    let count = hermes.room("r").events.len();
    assert_eq!(numbers(&state), (1..=count).collect::<Vec<_>>());
}

#[test]
fn a_reader_further_up_is_not_moved_and_is_told_how_much_is_new() {
    let mut hermes = Hermes::new(500).with("default", "r", 40);
    let mut state = hermes.in_room();
    let place = Anchor::At { seq: 12, row: 3 };
    state.update(RoomsInput::Scrolled {
        to: place,
        seen: 20,
    });
    for _ in 0..3 {
        hermes.say("r");
        hermes.changed(&mut state, &["r"]);
    }
    hermes.add(
        "r",
        "turn.failed",
        json!({"member_id": "m1", "error": "no"}),
    );
    hermes.changed(&mut state, &["r"]);
    let room = state.room().unwrap();
    assert_eq!(room.anchor(), place);
    assert_eq!(room.new_below(), 3);
    state.update(RoomsInput::Scrolled {
        to: place,
        seen: 42,
    });
    assert_eq!(state.room().unwrap().new_below(), 1);
    let to = Anchor::Bottom;
    state.update(RoomsInput::Scrolled { to, seen: 0 });
    assert_eq!(state.room().unwrap().new_below(), 0);
}

#[test]
fn a_change_of_the_open_room_costs_one_read_and_a_page_only_for_something_new() {
    let mut hermes = Hermes::new(500).with("default", "r", 5).with("two", "x", 1);
    let mut state = hermes.in_room();
    hermes.room("r").driver = Some(asks_for("make"));
    hermes.asked.clear();
    for _ in 0..10 {
        hermes.changed(&mut state, &["r"]);
        hermes.changed(&mut state, &["x"]);
    }
    assert_eq!(hermes.asked.len(), 10);
    let is_state = |effect: &RoomsEffect| matches!(effect, RoomsEffect::State { .. });
    assert!(hermes.asked.iter().all(is_state), "{:?}", hermes.asked);
    hermes.say("r");
    hermes.changed(&mut state, &["r"]);
    assert_eq!(hermes.asked.len(), 12);
    // Without names any room can have changed.
    hermes.say("r");
    let effects = state.changed(None);
    hermes.settle(&mut state, effects);
    assert_eq!(numbers(&state), (1..=7).collect::<Vec<_>>());
}

#[test]
fn a_change_during_a_read_is_read_after_it() {
    let mut hermes = Hermes::new(500).with("default", "r", 5);
    let mut state = hermes.in_room();
    let effects = state.changed(None);
    let answer = hermes.answer(&effects[0]);
    hermes.say("r");
    assert_eq!(state.changed(None), []);
    let effects = state.update(answer);
    hermes.settle(&mut state, effects);
    assert_eq!(numbers(&state), (1..=6).collect::<Vec<_>>());
}

#[test]
fn what_goes_on_is_said_in_words() {
    let mut hermes = Hermes::new(500).with("default", "r", 1);
    let mut state = hermes.in_room();
    assert_eq!(lines(&state, false), "Nobody is answering now.");

    let mut look = |driver: Option<Value>, in_full: bool| {
        hermes.room("r").driver = driver;
        hermes.changed(&mut state, &["r"]);
        lines(&state, in_full)
    };
    let text = look(
        Some(driver(json!({"working": true, "member_activity": [
            {"member_id": "m1", "status": "running", "started_at": NOW, "tool": "terminal"},
            {"member_id": "m2", "status": "queued"}]}))),
        false,
    );
    let clock = LocalZone::utc().clock((NOW * 1000.0) as i64);
    let wanted = format!(
        "Ada is answering since {clock}, with the tool terminal.\nbob is waiting. The turn has not begun."
    );
    assert_eq!(text, wanted);
    assert!(
        !text.contains("tuck"),
        "a turn that has not begun is not stuck"
    );

    let text = look(Some(asks_for("rm -rf ./a\necho \u{202e}done")), false);
    assert!(
        text.contains("Ada needs your approval to run this. It waits until "),
        "{text}"
    );
    assert!(text.contains("rm -rf ./a …"), "{text}");
    assert!(
        text.contains("Alt+A goes to it") && text.contains("/fleet"),
        "{text}"
    );
    assert!(!text.contains("Desktop"), "{text}");
    assert!(
        !text.contains("is answering"),
        "it does not go on by itself: {text}"
    );
    let text = look(Some(asks_for("rm -rf ./a\necho \u{202e}done")), true);
    assert!(text.contains("deletes files"), "{text}");
    assert!(
        text.contains("rm -rf ./a\necho \u{2039}U+202E\u{203a}done"),
        "{text}"
    );

    let lost = json!({"blocked": true, "counts": {"indeterminate": 1}, "pending_actions": [
        {"kind": "discard", "member_id": "m1", "task_id": "t", "execution_generation": 1}]});
    let text = look(Some(driver(lost)), false);
    assert!(
        text.starts_with("Stuck: ") && text.contains("Ada"),
        "{text}"
    );
    assert!(text.contains("Hermes Desktop"), "{text}");

    let aside = json!({"counts": {"deferred": 1}, "pending_actions": [
        {"kind": "retry", "member_id": "m1", "task_id": "t", "execution_generation": 1}]});
    let text = look(Some(driver(aside)), false);
    assert!(
        text.contains("was put aside") && !text.contains("tuck"),
        "{text}"
    );

    let text = look(None, false);
    assert!(
        text.starts_with("Hermes is not running this room right now"),
        "{text}"
    );
}

#[test]
fn events_that_are_no_message_are_one_short_line_or_nothing() {
    let mut hermes = Hermes::new(500).with("default", "r", 1);
    let at = |more: Value| {
        let mut payload = json!({"member_id": "m1", "task_id": "t", "turn_id": "u"});
        for (key, value) in more.as_object().unwrap() {
            payload[key] = value.clone();
        }
        payload
    };
    hermes.add("r", "turn.settled", at(json!({"passed": true})));
    hermes.add(
        "r",
        "turn.settled",
        at(json!({"passed": false, "message_event_id": "e"})),
    );
    hermes.add("r", "turn.failed", at(json!({"error": "runtime_draining"})));
    hermes.add("r", "turn.cancelled", at(json!({"reason": "stopped"})));
    hermes.add(
        "r",
        "turn.deferred",
        at(json!({"reason": "member_unavailable"})),
    );
    hermes.add("r", "turn.started", at(json!({})));
    hermes.add("r", "turn.tools", at(json!({"tools": ["terminal"]})));
    hermes.add(
        "r",
        "room.activity",
        json!({"status": "settled", "reason_code": "x"}),
    );
    hermes.add(
        "r",
        "room.activity",
        json!({"status": "bounded", "reason_code": "max_rounds"}),
    );
    hermes.add("r", "something.new", json!({"deep": {"er": 1}}));
    let state = hermes.in_room();
    assert_eq!(
        notes(&state),
        [
            "Ada had nothing to add.",
            "The answer of Ada failed: runtime_draining.",
            "The answer of Ada was stopped: stopped.",
            "The turn of Ada was put aside: member_unavailable.",
            "The members paused: they talked for as many rounds as this room allows.",
        ]
    );
    assert_eq!(state.room().unwrap().log().last(), 11);
}

#[test]
fn older_events_with_nothing_to_show_are_passed_over() {
    let mut hermes = Hermes::new(500).with("default", "r", 5);
    for _ in 0..350 {
        hermes.add("r", "turn.started", json!({"member_id": "m1"}));
    }
    let mut state = hermes.in_room();
    assert!(numbers(&state).is_empty());
    let effects = state.update(RoomsInput::Fill);
    hermes.settle(&mut state, effects);
    assert_eq!(numbers(&state), [1, 2, 3, 4, 5]);
    assert_eq!(state.room().unwrap().top(), Top::Start);
}

#[test]
fn a_message_has_its_writer() {
    let mut hermes = Hermes::new(500).with("default", "r", 1);
    let push = |hermes: &mut Hermes, kind: &str, actor: Value, payload: Value| {
        let room = hermes.room("r");
        let seq = room.events.len() + 1;
        room.events.push(event(seq, kind, actor, payload));
    };
    let ada = json!({"kind": "member", "id": "m1", "display_name": "Ada", "profile": "ada"});
    push(
        &mut hermes,
        "message.member",
        ada,
        json!({"text": "**hi**", "member_id": "m1"}),
    );
    let bob = json!({"kind": "member", "id": "m2", "profile": "bobs-profile"});
    push(
        &mut hermes,
        "message.member",
        bob,
        json!({"text": "hi", "member_id": "m2"}),
    );
    let gone = json!({"kind": "member", "id": "m9", "profile": "cleo"});
    push(
        &mut hermes,
        "message.member",
        gone,
        json!({"text": "hi", "member_id": "m9"}),
    );
    let job = json!({"kind": "user", "id": "cron:7", "display_name": "Morning news"});
    let files = json!([{"name": "a.pdf"}]);
    push(
        &mut hermes,
        "message.user",
        job,
        json!({"text": "news", "attachments": files}),
    );
    let state = hermes.in_room();
    let entries = state.room().unwrap().log().entries();
    let writers: Vec<&Writer> = entries
        .iter()
        .filter_map(|entry| match &entry.what {
            What::Message { from, .. } => Some(from),
            What::Note(_) => None,
        })
        .collect();
    let member = Writer::Member("Ada".to_owned());
    let job = Writer::Job("Morning news".to_owned());
    let bob = Writer::Member("bob".to_owned());
    let gone = Writer::Member("cleo".to_owned());
    assert_eq!(writers, [&Writer::You, &member, &bob, &gone, &job]);
    assert!(matches!(&entries[4].what, What::Message { files, .. } if *files == ["a.pdf"]));
    assert_eq!(entries[0].at_ms, ((NOW + 1.0) * 1000.0) as i64);
}

#[test]
fn after_a_lost_connection_it_goes_on_where_it_was() {
    let mut hermes = Hermes::new(7).with("default", "r", 120);
    hermes.room("r").driver = Some(asks_for("make"));
    let mut state = hermes.in_room();
    let place = Anchor::At { seq: 50, row: 1 };
    state.update(RoomsInput::Scrolled {
        to: place,
        seen: 60,
    });
    // A page of older messages and a new look are on their way when it is lost.
    let older = state.update(RoomsInput::Older);
    let look = state.changed(None);
    assert_eq!((older.len(), look.len()), (1, 1));
    let late = [hermes.answer(&older[0]), hermes.answer(&look[0])];
    assert_eq!(state.connection(None), []);
    assert!(
        state.room().unwrap().status().is_none(),
        "nothing old is left standing"
    );
    assert_eq!(
        state.changed(None),
        [],
        "nothing is asked without a connection"
    );
    for answer in late {
        assert_eq!(state.update(answer), []);
    }
    for _ in 0..30 {
        hermes.say("r");
    }
    hermes.room("r").driver = Some(driver(json!({})));
    let effects = state.connection(Some(2));
    hermes.settle(&mut state, effects);
    let room = state.room().unwrap();
    assert_eq!(numbers(&state), (1..=150).collect::<Vec<_>>());
    assert_eq!(room.anchor(), place);
    assert_eq!(lines(&state, false), "Nobody is answering now.");
}

#[test]
fn a_new_connection_reads_the_list_again() {
    let mut hermes = Hermes::new(500).with("default", "a", 1);
    hermes.room("a").driver = Some(asks_for("make"));
    let mut state = hermes.opened();
    let effects = state.update(RoomsInput::Shown(vec![key("default", "a")]));
    hermes.settle(&mut state, effects);
    assert!(mark(&state, "a").is_some());
    state.connection(None);
    assert_eq!(mark(&state, "a"), None);
    hermes.room("a").driver = Some(driver(json!({})));
    let effects = state.connection(Some(2));
    hermes.settle(&mut state, effects);
    assert_eq!(mark(&state, "a").as_deref(), Some("quiet"));
}

#[test]
fn a_room_that_was_made_anew_is_read_from_the_beginning() {
    for is_new_epoch in [true, false] {
        let mut hermes = Hermes::new(500).with("default", "r", 30);
        let mut state = hermes.in_room();
        let version = state.room().unwrap().version();
        let room = hermes.room("r");
        room.events.clear();
        if is_new_epoch {
            room.epoch = 2;
            // It has more events than the old one had.
            for seq in 1..=40 {
                room.events
                    .push(user(seq, &format!("message {}", 1000 + seq)));
            }
        } else {
            room.events.push(user(1, "message 1001"));
        }
        let count = room.events.len();
        let effects = state.changed(None);
        hermes.settle(&mut state, effects);
        let wanted: Vec<usize> = (1..=count).map(|seq| 1000 + seq).collect();
        assert_eq!(numbers(&state), wanted);
        let room = state.room().unwrap();
        assert!(room.was_remade() && room.version() != version);
    }
}

#[test]
fn a_room_that_is_gone_says_so_and_asks_nothing_more() {
    for is_deleted in [true, false] {
        let mut hermes = Hermes::new(500).with("default", "r", 3);
        let mut state = hermes.in_room();
        if is_deleted {
            hermes.rooms.clear();
        } else {
            hermes.room("r").disbanded = true;
        }
        let effects = state.changed(None);
        hermes.settle(&mut state, effects);
        let room = state.room().unwrap();
        let gone = room.gone().expect("it is gone");
        let word = if is_deleted {
            "permission_denied"
        } else {
            "disbanded"
        };
        assert!(gone.contains(word), "{gone}");
        assert_eq!(numbers(&state), [1, 2, 3], "what was read stays");
        assert!(room.status().is_none());
        assert_eq!(state.changed(None), []);
        assert_eq!(state.update(RoomsInput::Older), []);
        assert_eq!(state.connection(None), []);
        assert_eq!(state.connection(Some(2)), []);
        hermes.press(&mut state, RoomsKey::Back);
        assert!(state.room().is_none() && state.is_open());
    }
}

#[test]
fn a_refusal_that_is_about_something_else_does_not_end_the_room() {
    let mut hermes = Hermes::new(500).with("default", "r", 3);
    let mut state = hermes.in_room();
    let refused = |said: &str| Failure::Refused {
        said: said.to_owned(),
    };
    let effects = state.changed(None);
    let [RoomsEffect::State { serial, .. }] = effects[..] else {
        panic!("{effects:?}");
    };
    let result = Err(refused("permission_denied"));
    let effects = state.update(RoomsInput::State { serial, result });
    assert!(matches!(
        effects[..],
        [RoomsEffect::State {
            with_disbanded: true,
            ..
        }]
    ));
    hermes.say("r");
    hermes.settle(&mut state, effects);
    assert!(state.room().unwrap().gone().is_none());
    assert_eq!(numbers(&state), [1, 2, 3, 4]);

    let effects = state.changed(None);
    let [RoomsEffect::State { serial, .. }] = effects[..] else {
        panic!("{effects:?}");
    };
    let result = Err(refused("storage\u{1b}[2J_unavailable"));
    assert_eq!(state.update(RoomsInput::State { serial, result }), []);
    let trouble = state.room().unwrap().trouble().unwrap();
    assert!(
        trouble.contains("storage\u{241b}[2J_unavailable"),
        "{trouble}"
    );
}

#[test]
fn a_log_that_is_always_refused_ends_in_a_word_and_not_in_a_loop() {
    let mut hermes = Hermes::new(500).with("default", "r", 3);
    let mut state = hermes.in_room();
    hermes.say("r");
    let mut waiting = VecDeque::from(state.changed(None));
    let mut count = 0;
    while let Some(effect) = waiting.pop_front() {
        count += 1;
        assert!(count < 20);
        let answer = match hermes.answer(&effect) {
            RoomsInput::Log { serial, .. } => RoomsInput::Log {
                serial,
                result: Err(Failure::Refused {
                    said: "invalid_params".to_owned(),
                }),
            },
            other => other,
        };
        waiting.extend(state.update(answer));
    }
    let trouble = state.room().unwrap().trouble().unwrap();
    assert!(trouble.contains("invalid_params"), "{trouble}");
    let effects = state.changed(None);
    hermes.settle(&mut state, effects);
    assert_eq!(numbers(&state), [1, 2, 3, 4]);
    assert!(state.room().unwrap().trouble().is_none());
}

#[test]
fn a_lost_answer_is_asked_for_again_and_then_told() {
    let mut hermes = Hermes::new(500).with("default", "r", 3);
    let mut state = hermes.in_room();
    hermes.is_down = true;
    hermes.asked.clear();
    let effects = state.changed(None);
    hermes.settle(&mut state, effects);
    assert!(hermes.asked.len() < 20, "it ends");
    assert!(state.room().unwrap().trouble().is_some());
    assert!(state.room().unwrap().status().is_none());
    hermes.is_down = false;
    hermes.say("r");
    hermes.press(&mut state, RoomsKey::Reload);
    assert_eq!(numbers(&state), [1, 2, 3, 4]);
    assert!(state.room().unwrap().trouble().is_none());
}

#[test]
fn a_closed_or_covered_page_asks_for_nothing() {
    let mut hermes = Hermes::new(500).with("default", "r", 3);
    let mut state = RoomsState::default();
    assert_eq!(state.changed(None), []);
    state = hermes.in_room();
    assert_eq!(state.cover(true), []);
    for _ in 0..5 {
        assert_eq!(state.changed(None), []);
    }
    hermes.say("r");
    let effects = state.cover(false);
    assert_eq!(effects.len(), 1);
    hermes.settle(&mut state, effects);
    assert_eq!(numbers(&state), [1, 2, 3, 4]);

    let pending = state.changed(None);
    hermes.press(&mut state, RoomsKey::Back);
    hermes.press(&mut state, RoomsKey::Back);
    assert!(!state.is_open());
    assert_eq!(state.changed(None), []);
    assert_eq!(state.connection(Some(9)), []);
    let late = hermes.answer(&pending[0]);
    assert_eq!(state.update(late), []);
}

#[test]
fn an_older_hermes_gets_one_sentence() {
    let mut state = RoomsState::default();
    let effects = state.open(Some(1), false);
    let [RoomsEffect::List { serial }] = effects[..] else {
        panic!("{effects:?}");
    };
    let result = Err(Failure::NoMethod);
    assert_eq!(state.update(RoomsInput::Listed { serial, result }), []);
    assert_eq!(state.index().trouble().unwrap().text(), NO_ROOMS_HERE);
}

#[test]
fn names_do_nothing_to_the_screen() {
    let mut hermes = Hermes::new(500).with("default", "r", 1);
    hermes.room("r").name = "a\u{1b}[31m\n\u{202e}b".to_owned();
    let state = hermes.opened();
    let name = names(&state)[0];
    assert_eq!(name, "a\u{241b}[31m \u{2039}U+202E\u{203a}b");
}

#[test]
fn a_hole_in_the_log_is_said() {
    let mut hermes = Hermes::new(500).with("default", "r", 8);
    hermes.room("r").events[3] = Value::Null;
    let mut state = RoomsState::default();
    let effects = state.open(Some(1), false);
    hermes.settle(&mut state, effects);
    let effects = state.update(RoomsInput::Key(RoomsKey::Enter));
    let answer = hermes.answer(&effects[0]);
    let effects = state.update(answer);
    let [RoomsEffect::Log { serial, .. }] = effects[..] else {
        panic!("{effects:?}");
    };
    hermes.room("r").events.remove(3);
    let events = hermes.room("r").events.clone();
    let answer: GroupsLogResult = serde_json::from_value(json!({"events": events, "cursor": 8,
        "latest_seq": 8, "has_more": false, "authority": {"epoch": 1, "gateway_id": "g"}}))
    .unwrap();
    let result = Ok(Box::new(answer));
    assert_eq!(state.update(RoomsInput::Log { serial, result }), []);
    assert_eq!(numbers(&state), [1, 2, 3, 5, 6, 7, 8]);
    assert_eq!(notes(&state).len(), 1);
}
