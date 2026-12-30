use super::*;
use crate::composer::Composer;
use hermes_contract::schemas::{GroupsLogResult, GroupsStateResult, Room};
use serde_json::{Value, json};
use talaria_core::rooms::{Anchor, Failure, Refusal, RoomList, RoomsEffect, Sent};

/// 2026-12-29 14:00 UTC.
const NOW: f64 = 1_798_552_800.0;

fn member(id: &str, name: &str) -> Value {
    json!({"member_id": id, "profile": name, "handle": name})
}

fn room(id: &str, name: &str, age: f64) -> Room {
    serde_json::from_value(json!({"room_id": id, "name": name, "authority_epoch": 1,
        "authority_gateway_id": "g", "created_at": NOW, "revision": 1, "updated_at": NOW - age,
        "members": [member("m1", "ada"), member("m2", "bob")]}))
    .unwrap()
}

fn driver(more: &Value) -> Value {
    let mut status = json!({"running": true, "working": false, "blocked": false, "counts": {},
        "pending_actions": [], "member_activity": [], "peer_routes": []});
    for (key, value) in more.as_object().unwrap() {
        status[key] = value.clone();
    }
    status
}

fn approval(command: &str) -> Value {
    driver(
        &json!({"pending_actions": [{"kind": "approval", "member_id": "m1",
        "approval": {"command": command, "description": "it deletes files", "deadline_at": NOW + 300.0}}]}),
    )
}

fn state_of(room: &Room, latest: usize, driver: &Value) -> Box<GroupsStateResult> {
    let mut room = serde_json::to_value(room).unwrap();
    room["latest_seq"] = json!(latest);
    let mut value = json!({"room": room, "context": {"routing": "everyone", "purpose": "",
        "notes": "", "lead_member_id": ""}});
    if !driver.is_null() {
        value["driver_status"] = driver.clone();
    }
    serde_json::from_value(value).unwrap()
}

/// The page with these rooms, and the effects that wait.
fn listed(rooms: &[(&str, Room)]) -> RoomsState {
    let mut state = RoomsState::default();
    let effects = state.open(Some(1), false);
    let [RoomsEffect::List { serial }] = effects[..] else {
        panic!("{effects:?}");
    };
    let mut list = RoomList::default();
    for (profile, room) in rooms {
        list.add(profile, std::slice::from_ref(room));
    }
    let result = Ok(list);
    state.update(RoomsInput::Listed { serial, result });
    state
}

struct Screen {
    state: RoomsState,
    sheet: Sheet,
    width: u16,
    height: u16,
    driver: Value,
    /// The texts of the messages of the open room.
    log: Vec<Value>,
    /// The next message is not taken, with this reason.
    refusal: Option<Refusal>,
}

/// The prompt box, whose settings the box of a room takes.
fn prompt_box() -> Composer {
    let mut like = Composer::new(KeyMap::defaults());
    like.set_bracketed_paste(true);
    like
}

impl Screen {
    fn new(state: RoomsState, width: u16, height: u16) -> Self {
        Self {
            state,
            sheet: Sheet::new(Some(LocalZone::utc())),
            width,
            height,
            driver: driver(&json!({})),
            log: Vec::new(),
            refusal: None,
        }
    }

    /// An open room with these messages.
    fn open(texts: &[&str], width: u16, height: u16) -> Self {
        let state = listed(&[("work", room("r", "Plans", 0.0))]);
        let mut screen = Self::new(state, width, height);
        for text in texts {
            screen.say(text);
        }
        let effects = screen.state.update(RoomsInput::Key(RoomsKey::Enter));
        screen.settle(effects);
        screen
    }

    fn say(&mut self, text: &str) {
        let seq = self.log.len() + 1;
        let (kind, actor) = if seq % 2 == 1 {
            ("message.user", json!({"kind": "user", "id": "desktop"}))
        } else {
            let actor = json!({"kind": "member", "id": "m1", "display_name": "ada"});
            ("message.member", actor)
        };
        // Ten minutes between two messages.
        let at = NOW + 600.0 * seq as f64;
        self.log.push(
            json!({"room_id": "r", "seq": seq, "event_id": format!("e{seq}"),
            "kind": kind, "actor": actor, "payload": {"text": text}, "created_at": at}),
        );
    }

    fn settle(&mut self, effects: Vec<RoomsEffect>) {
        let mut waiting = effects;
        while let Some(effect) = waiting.pop() {
            let input = match effect {
                RoomsEffect::State { serial, .. } => {
                    let room = room("r", "Plans", 0.0);
                    let result = Ok(state_of(&room, self.log.len(), &self.driver));
                    RoomsInput::State { serial, result }
                }
                RoomsEffect::Log {
                    serial,
                    since,
                    limit,
                    ..
                } => {
                    let since = usize::try_from(since).unwrap();
                    let end = (since + usize::try_from(limit).unwrap()).min(self.log.len());
                    let result: GroupsLogResult = serde_json::from_value(json!({
                        "events": self.log[since..end], "cursor": end,
                        "latest_seq": self.log.len(), "has_more": end < self.log.len(),
                        "authority": {"epoch": 1, "gateway_id": "g"}}))
                    .unwrap();
                    let result = Ok(Box::new(result));
                    RoomsInput::Log { serial, result }
                }
                RoomsEffect::Send { serial, text, .. } => {
                    let result = match self.refusal.take() {
                        Some(refusal) => Err(refusal),
                        None => {
                            self.say(&text);
                            let seq = self.log.len() as u64;
                            Ok(Sent { seq })
                        }
                    };
                    RoomsInput::Sent { serial, result }
                }
                // Nobody waits for it here.
                RoomsEffect::Pause { .. } | RoomsEffect::List { .. } => continue,
                effect => panic!("{effect:?}"),
            };
            waiting.extend(self.state.update(input));
        }
    }

    fn changed(&mut self) {
        let effects = self.state.changed(None);
        self.settle(effects);
    }

    fn frame(&mut self) -> Buffer {
        let area = Rect::new(0, 0, self.width, self.height);
        let mut buf = Buffer::empty(area);
        let views = ViewStyles::default();
        let keymap = KeyMap::defaults();
        self.sheet.ready(&self.state, &keymap, &prompt_box());
        render(
            &self.state,
            area,
            &mut buf,
            &views,
            &keymap,
            &mut self.sheet,
        );
        buf
    }

    /// What is on the screen after everything that it wishes for has come.
    fn drawn(&mut self) -> Vec<String> {
        for _ in 0..100 {
            let buf = self.frame();
            let Some(wish) = wish(&self.state, &mut self.sheet) else {
                let row = |y| (0..self.width).map(move |x| (x, y));
                let text = |y| row(y).map(|at| buf[at].symbol()).collect::<String>();
                return (0..self.height)
                    .map(|y| text(y).trim_end().to_owned())
                    .collect();
            };
            let effects = self.state.update(wish);
            self.settle(effects);
        }
        panic!("it wishes for ever");
    }

    fn press(&mut self, code: KeyCode) {
        self.key(code, Mods::default());
    }

    fn ctrl(&mut self, letter: char) {
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        self.key(KeyCode::Char(letter), ctrl);
    }

    fn key(&mut self, code: KeyCode, mods: Mods) {
        let kind = KeyKind::Press;
        let key = Key { code, mods, kind };
        let keymap = KeyMap::defaults();
        self.sheet.ready(&self.state, &keymap, &prompt_box());
        let input = handle_key(&self.state, key, &keymap, &mut self.sheet);
        if let Some(input) = input {
            let effects = self.state.update(input);
            self.settle(effects);
        }
    }

    fn write(&mut self, text: &str) {
        for sign in text.chars() {
            self.press(KeyCode::Char(sign));
        }
    }

    fn draft(&self) -> &str {
        self.sheet.draft(&self.state).unwrap()
    }
}

mod writing;

/// The numbered messages on the screen, from top to bottom.
fn told(rows: &[String]) -> Vec<usize> {
    let words = rows.iter().flat_map(|row| row.split_whitespace());
    words
        .filter_map(|word| word.strip_prefix('#')?.parse().ok())
        .collect()
}

#[test]
fn the_list_says_who_needs_somebody() {
    let long = "A very long name of a room that does not fit";
    let rooms = [
        ("work", room("a", "Plans", 60.0)),
        ("default", room("b", long, 86_400.0)),
        ("default", room("c", "Old", 86_400.0 * 400.0)),
    ];
    for width in [120, 60] {
        let mut screen = Screen::new(listed(&rooms), width, 20);
        let area = Rect::new(0, 0, width, 20);
        let mut buf = Buffer::empty(area);
        let (views, keymap) = (ViewStyles::default(), KeyMap::defaults());
        render(
            &screen.state,
            area,
            &mut buf,
            &views,
            &keymap,
            &mut screen.sheet,
        );
        let Some(RoomsInput::Shown(shown)) = wish(&screen.state, &mut screen.sheet) else {
            panic!("the screen tells its rows");
        };
        assert_eq!(shown.len(), 3);
        assert_eq!(wish(&screen.state, &mut screen.sheet), None, "only once");
        for effect in screen.state.update(RoomsInput::Shown(shown)) {
            let RoomsEffect::State { serial, key, .. } = effect else {
                panic!("{effect:?}");
            };
            let driver = match key.room_id.as_str() {
                "a" => approval("rm -rf x"),
                "b" => {
                    driver(&json!({"member_activity": [{"member_id": "m2", "status": "running"}]}))
                }
                _ => Value::Null,
            };
            let room = &rooms
                .iter()
                .find(|(_, room)| room.room_id == key.room_id)
                .unwrap()
                .1;
            let result = Ok(state_of(room, 1, &driver));
            screen.state.update(RoomsInput::State { serial, result });
        }
        let rows = screen.drawn();
        let text = rows.join("\n");
        for words in [
            "ada needs your approval",
            "bob is answering",
            "not running right now",
            "29 Dec 13:59",
            "28 Dec 14:00",
            "24 Nov 2025",
            "ada, bob",
            "work",
        ] {
            assert!(text.contains(words), "{width}, {words}: {text}");
        }
        let first = rows.iter().position(|row| row.contains("Plans")).unwrap();
        assert!(rows[first].starts_with("> Plans"), "{text}");
        assert!(rows[18].contains("Enter open"), "{text}");
        assert_eq!(rows[19], "", "the voice row is free");
        if width == 120 {
            assert!(rows[first].contains("ada needs your approval"), "{text}");
        } else {
            assert!(
                rows[first + 1].starts_with("    ada needs your approval"),
                "{text}"
            );
        }
    }
}

#[test]
fn no_rooms_an_old_hermes_and_a_lost_connection_are_each_said_in_words() {
    let mut screen = Screen::new(listed(&[]), 60, 14);
    let text = screen.drawn().join(" ");
    assert!(
        text.contains("no group chats yet") && text.contains("Hermes Desktop"),
        "{text}"
    );

    let mut state = RoomsState::default();
    let effects = state.open(Some(1), false);
    let [RoomsEffect::List { serial }] = effects[..] else {
        panic!("{effects:?}");
    };
    let result = Err(Failure::NoMethod);
    state.update(RoomsInput::Listed { serial, result });
    let text = Screen::new(state, 60, 14).drawn().join(" ");
    assert!(text.contains("too old to show its group chats"), "{text}");

    let mut screen = Screen::open(&["#1"], 60, 20);
    screen.state.connection(None);
    let rows = screen.drawn();
    assert!(
        rows.join(" ").contains("No connection to Hermes"),
        "{rows:?}"
    );
    assert_eq!(told(&rows), [1]);
}

#[test]
fn a_room_shows_who_wrote_when_and_the_text_as_markdown() {
    for (width, height) in [(120, 24), (60, 24)] {
        let mut screen = Screen::open(
            &["#1 hello", "It is **bold**\n\n- one\n- two"],
            width,
            height,
        );
        let rows = screen.drawn();
        let text = rows.join("\n");
        assert_eq!(rows[0], "Plans · ada, bob · profile work", "{text}");
        assert!(text.contains("Nobody is answering now."), "{text}");
        assert!(
            text.contains("── Tue 29 Dec 2026 · this is the start of the room ─"),
            "{text}"
        );
        assert!(
            text.contains("You  14:10\n  #1 hello\n\nada  14:20\n  It is bold"),
            "{text}"
        );
        assert!(!text.contains("**"), "{text}");
        assert!(rows[22].contains("Esc back"), "{text}");
        assert_eq!(rows[23], "", "the voice row is free");
    }
}

#[test]
fn a_waiting_approval_stands_above_the_messages_and_is_whole_in_the_details() {
    let command = format!("rm -rf {}/end", "x".repeat(300));
    for width in [120, 60] {
        let mut screen = Screen::open(&["#1", "#2"], width, 24);
        screen.driver = approval(&command);
        screen.changed();
        let rows = screen.drawn();
        let text = rows.join(" ");
        assert!(
            text.contains("ada needs your approval to run this. It waits until 14:05."),
            "{text}"
        );
        assert!(
            text.contains("rm -rf xxx") && !text.contains("/end"),
            "{text}"
        );
        assert!(
            text.contains("Alt+A goes to it") && text.contains("/fleet"),
            "{text}"
        );
        assert!(text.contains("F2 shows it in full"), "{text}");
        assert_eq!(told(&rows), [1, 2]);

        screen.press(KeyCode::F(2));
        let rows = screen.drawn();
        let whole: String = rows.iter().map(|row| row.trim()).collect();
        assert!(whole.contains(&command), "{rows:?}");
        assert!(
            rows.join(" ").contains("Why Hermes asks: it deletes files"),
            "{rows:?}"
        );
        screen.press(KeyCode::Esc);
        assert_eq!(told(&screen.drawn()), [1, 2]);
    }
}

#[test]
fn going_up_shows_every_message_once_and_loads_the_older_ones() {
    let texts: Vec<String> = (1..=260)
        .map(|n| format!("#{n} {}", "word ".repeat(n % 40)))
        .collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    for (width, height, code) in [
        (60, 20, KeyCode::PageUp),
        (120, 30, KeyCode::PageUp),
        (60, 12, KeyCode::Up),
    ] {
        let mut screen = Screen::open(&texts, width, height);
        let mut seen = std::collections::BTreeSet::new();
        let mut before = usize::MAX;
        for _ in 0..5_000 {
            let rows = screen.drawn();
            let numbers = told(&rows);
            assert!(
                numbers.windows(2).all(|two| two[1] == two[0] + 1),
                "{numbers:?}"
            );
            if let Some(first) = numbers.first() {
                assert!(*first <= before, "it only goes up");
                before = *first;
            }
            seen.extend(numbers);
            if rows.iter().any(|row| row.contains("this is the start")) {
                break;
            }
            screen.press(code);
        }
        assert_eq!(
            seen.into_iter().collect::<Vec<_>>(),
            (1..=260).collect::<Vec<_>>()
        );
        screen.press(KeyCode::End);
        assert_eq!(told(&screen.drawn()).last(), Some(&260));
        assert_eq!(screen.state.room().unwrap().anchor(), Anchor::Bottom);
    }
}

#[test]
fn a_reader_further_up_keeps_the_same_rows_while_messages_come() {
    let texts: Vec<String> = (1..=150).map(|n| format!("#{n}")).collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let mut screen = Screen::open(&texts, 60, 20);
    screen.drawn();
    screen.press(KeyCode::PageUp);
    let before = screen.drawn();
    screen.say("#151 new");
    screen.say("#152 new");
    screen.changed();
    let after = screen.drawn();
    // Below that are the box, the keys and the free row.
    assert_eq!(before[..14], after[..14]);
    assert_eq!(after[14], "2 new messages below. End goes to the last one.");
    // Older ones above do not move it either.
    let effects = screen.state.update(RoomsInput::Older);
    screen.settle(effects);
    assert_eq!(screen.drawn()[..14], before[..14]);
    screen.press(KeyCode::End);
    let rows = screen.drawn();
    assert_eq!(told(&rows).last(), Some(&152));
    assert_eq!(rows[14], "");
    // At the end new ones come into view by themselves.
    screen.say("#153 new");
    screen.changed();
    assert_eq!(told(&screen.drawn()).last(), Some(&153));
}

#[test]
fn a_long_message_is_read_row_by_row_and_another_width_keeps_the_place() {
    let long: Vec<String> = (0..200).map(|n| format!("row{n}")).collect();
    let long = format!("```\n{}\n```", long.join("\n"));
    let mut screen = Screen::open(&["#1", &long, "#3"], 60, 20);
    screen.drawn();
    for _ in 0..5 {
        screen.press(KeyCode::PageUp);
    }
    let rows = screen.drawn().join("\n");
    assert!(rows.contains("row"), "{rows}");
    screen.width = 120;
    let wide = screen.drawn().join("\n");
    let first = |text: &str| {
        text.split_whitespace()
            .find(|word| word.starts_with("row"))
            .map(str::to_owned)
    };
    assert_eq!(first(&rows), first(&wide));
}

#[test]
fn text_of_a_member_does_nothing_to_the_screen() {
    let escape = char::from(27);
    let text =
        format!("a{escape}[31mb{escape}]0;title\u{7}c\r\u{8}d \u{202e}back\u{2066} \u{9b}2J");
    for width in [120, 60] {
        let mut screen = Screen::open(&[&text, &text], width, 24);
        let buf = screen.frame();
        let cells = buf.content().iter().map(ratatui::buffer::Cell::symbol);
        let hidden = |c: char| c.is_control() || talaria_core::text::is_neutralized(c);
        let bad: Vec<&str> = cells.filter(|cell| cell.contains(hidden)).collect();
        assert!(bad.is_empty(), "{bad:?}");
    }
}

#[test]
fn a_small_terminal_does_not_hurt() {
    for (width, height) in [(1, 1), (10, 3), (24, 6), (40, 10)] {
        let mut screen = Screen::open(&["#1", "#2", "#3"], width, height);
        screen.driver = approval("make");
        screen.changed();
        screen.drawn();
        screen.press(KeyCode::Up);
        screen.drawn();
        screen.press(KeyCode::F(2));
        screen.drawn();
        screen.press(KeyCode::Down);
        screen.drawn();
    }
}

#[test]
fn a_room_that_is_gone_says_the_way_back() {
    let mut screen = Screen::open(&["#1"], 60, 20);
    screen.drawn();
    let effects = screen.state.changed(None);
    let [RoomsEffect::State { serial, .. }] = effects[..] else {
        panic!("{effects:?}");
    };
    let mut room = room("r", "Plans", 0.0);
    room.disbanded_at = Some(NOW);
    let result = Ok(state_of(&room, 1, &Value::Null));
    screen.state.update(RoomsInput::State { serial, result });
    let rows = screen.drawn();
    let text = rows.join(" ");
    assert!(
        text.contains("This room was disbanded. Esc goes back to the list."),
        "{text}"
    );
    assert_eq!(told(&rows), [1]);
}
