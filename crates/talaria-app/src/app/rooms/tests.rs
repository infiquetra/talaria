use std::sync::Arc;

use hermes_client::liveness::{LinkEvent, LinkState};
use hermes_contract::schemas::GroupsStateResult;
use serde_json::{Value, json};
use talaria_core::fleet::{FleetBackend, FleetRow, RowKey, RowState};
use talaria_core::fleet_view::FleetViewState;
use talaria_core::rooms::{Failure, Refusal, RoomList, RoomsEffect, RoomsInput, RoomsKey};

use super::super::{AppEffect, AppMessage, AppState, LinkView, UserAction, update};

fn connected() -> AppState {
    let mut state = AppState::new("work");
    state.link_state = LinkView::Connected;
    state
}

fn asked(effects: Vec<AppEffect>) -> Vec<RoomsEffect> {
    let requests = effects.into_iter().filter_map(|effect| match effect {
        AppEffect::Rooms(effect) => Some(effect),
        _ => None,
    });
    requests.collect()
}

fn answer(state: &mut AppState, input: RoomsInput) -> Vec<RoomsEffect> {
    asked(update(state, AppMessage::Rooms(Box::new(input))))
}

fn press(state: &mut AppState, key: RoomsKey) -> Vec<RoomsEffect> {
    let input = Box::new(RoomsInput::Key(key));
    asked(update(state, AppMessage::User(UserAction::Rooms(input))))
}

fn event(name: &str, payload: Value) -> AppMessage {
    let frame = json!({"jsonrpc": "2.0", "method": "event",
        "params": {"type": name, "session_id": "", "payload": payload}})
    .to_string();
    let hermes_client::Decoded::Inbound(item) =
        hermes_client::decode_frame(hermes_client::Generation(1), frame.as_bytes(), &mut |_| {
            panic!("not a server request")
        })
    else {
        panic!("the frame did not decode");
    };
    AppMessage::Link(LinkEvent::Inbound {
        item,
        replayed: false,
    })
}

fn changed(state: &mut AppState, ids: &[&str]) -> Vec<RoomsEffect> {
    let payload = json!({"room_ids": ids, "broadcast_id": "b"});
    asked(update(state, event("groups.changed", payload)))
}

fn room() -> Value {
    json!({"room_id": "r", "name": "Plans", "authority_epoch": 1, "authority_gateway_id": "g",
        "created_at": 1.0, "revision": 1, "updated_at": 2.0, "latest_seq": 0,
        "members": [{"member_id": "m1", "profile": "ada"}]})
}

fn opened() -> AppState {
    let mut state = connected();
    let submit = UserAction::Submit("/rooms".into());
    let requests = asked(update(&mut state, AppMessage::User(submit)));
    let [RoomsEffect::List { serial }] = requests[..] else {
        panic!("{requests:?}");
    };
    let mut list = RoomList::default();
    list.add("two", &[serde_json::from_value(room()).unwrap()]);
    let result = Ok(list);
    assert!(answer(&mut state, RoomsInput::Listed { serial, result }).is_empty());
    assert!(state.view().rooms.is_some());
    state
}

#[test]
fn the_command_opens_the_list_and_a_change_asks_only_while_it_is_open() {
    let mut state = connected();
    assert!(changed(&mut state, &["r"]).is_empty());
    let mut state = opened();
    let requests = changed(&mut state, &["r"]);
    assert!(
        matches!(&requests[..], [RoomsEffect::State { key, .. }] if key.profile == "two"),
        "{requests:?}"
    );
    press(&mut state, RoomsKey::Back);
    assert!(state.view().rooms.is_none());
    for _ in 0..10 {
        assert!(changed(&mut state, &["r"]).is_empty());
    }
}

#[test]
fn a_new_connection_makes_an_open_room_look_again() {
    let mut state = opened();
    let requests = press(&mut state, RoomsKey::Enter);
    let [RoomsEffect::State { serial, .. }] = requests[..] else {
        panic!("{requests:?}");
    };
    let driver = json!({"running": true, "working": false, "blocked": false, "counts": {},
        "pending_actions": [], "member_activity": [], "peer_routes": []});
    let result = serde_json::from_value(json!({"room": room(), "driver_status": driver}));
    let result: Box<GroupsStateResult> = result.unwrap();
    let result = Ok(result);
    answer(&mut state, RoomsInput::State { serial, result });
    assert!(
        state
            .view()
            .rooms
            .unwrap()
            .room()
            .unwrap()
            .status()
            .is_some()
    );

    let lost = LinkEvent::State(LinkState::Closed);
    assert!(asked(update(&mut state, AppMessage::Link(lost))).is_empty());
    let page = state.view().rooms.unwrap();
    assert!(!page.is_connected() && page.room().unwrap().status().is_none());
    assert!(changed(&mut state, &["r"]).is_empty());

    state.link_state = LinkView::Connected;
    let requests = asked(update(&mut state, AppMessage::Tick { now_ms: 1 }));
    assert!(
        matches!(requests[..], [RoomsEffect::State { .. }]),
        "{requests:?}"
    );
}

#[test]
fn another_hermes_closes_the_page() {
    let mut state = opened();
    state.profiles_host_epoch += 1;
    let effects = update(&mut state, AppMessage::Tick { now_ms: 1 });
    assert!(state.view().rooms.is_none());
    let is_told = |effect: &AppEffect| match effect {
        AppEffect::CommitLines(lines) => lines.join(" ").contains("group chats was closed"),
        _ => false,
    };
    assert!(effects.iter().any(is_told));
}

#[test]
fn the_fleet_stands_over_the_page_and_the_way_back_reads_what_changed() {
    let mut state = opened();
    state.fleet = Some(FleetViewState::new(None, 1.0));
    assert!(asked(update(&mut state, AppMessage::Tick { now_ms: 1 })).is_empty());
    assert!(state.view().rooms.is_none(), "one view at a time");
    assert!(changed(&mut state, &["r"]).is_empty());
    state.fleet = None;
    let requests = asked(update(&mut state, AppMessage::Tick { now_ms: 2 }));
    assert!(
        matches!(requests[..], [RoomsEffect::List { .. }]),
        "{requests:?}"
    );
    assert!(state.view().rooms.is_some());
}

#[test]
fn a_word_about_requests_stands_on_the_page() {
    let mut state = opened();
    let effects = update(&mut state, AppMessage::User(UserAction::AttentionNext));
    let is_hidden = |effect: &AppEffect| matches!(effect, AppEffect::CommitLines(_));
    assert!(!effects.iter().any(is_hidden));
    let note = state.view().rooms.unwrap().note().map(str::to_owned);
    assert!(note.is_some_and(|note| !note.is_empty()));
}

/// The answer to a message is lost, the page is closed, and the connection comes back.
#[test]
fn a_message_is_looked_for_while_the_page_is_closed() {
    let mut state = opened();
    let requests = press(&mut state, RoomsKey::Enter);
    let [RoomsEffect::State { serial, .. }] = requests[..] else {
        panic!("{requests:?}");
    };
    let read = || {
        let driver = json!({"running": true, "working": false, "blocked": false, "counts": {},
            "pending_actions": [], "member_activity": [], "peer_routes": []});
        let result = serde_json::from_value(json!({"room": room(), "driver_status": driver}));
        let result: Box<GroupsStateResult> = result.unwrap();
        Ok(result)
    };
    let result = read();
    answer(&mut state, RoomsInput::State { serial, result });
    let requests = answer(&mut state, RoomsInput::Send("hello".to_owned()));
    let [
        RoomsEffect::Send {
            serial, event_id, ..
        },
    ] = &requests[..]
    else {
        panic!("{requests:?}");
    };
    assert!(event_id.starts_with("talaria-work-"), "{event_id}");
    let (serial, first) = (*serial, event_id.clone());
    press(&mut state, RoomsKey::Close);
    assert!(state.view().rooms.is_none());

    let lost = LinkEvent::State(LinkState::Closed);
    update(&mut state, AppMessage::Link(lost));
    let refusal = Refusal {
        failure: Failure::Lost,
        words: String::new(),
        was_not_taken: false,
    };
    let result = Err(refusal);
    assert!(answer(&mut state, RoomsInput::Sent { serial, result }).is_empty());
    state.link_state = LinkView::Connected;
    let requests = asked(update(&mut state, AppMessage::Tick { now_ms: 1 }));
    let [RoomsEffect::State { serial, .. }] = requests[..] else {
        panic!("{requests:?}");
    };
    let result = read();
    let requests = answer(&mut state, RoomsInput::State { serial, result });
    let [RoomsEffect::Send { event_id, .. }] = &requests[..] else {
        panic!("{requests:?}");
    };
    assert_eq!(*event_id, first, "the same message");
    assert!(state.view().rooms.is_none());
}

fn session(title: &str, profile: &str) -> FleetRow {
    FleetRow {
        context: Default::default(),
        terminal_location: None,
        key: RowKey {
            profile: profile.into(),
            session_id: title.into(),
        },
        title: title.into(),
        model: None,
        source: None,
        started_at: None,
        message_count: 1,
        state: RowState::NeedsYou,
        state_since: 0.0,
        outcome: None,
        foreground: false,
        subscribed: false,
        stale: false,
        gone: false,
        unlisted: false,
        activity: None,
        cost_usd: None,
        backend: FleetBackend::Hermes,
        agent: None,
        occupancy: None,
        cost: None,
    }
}

fn sessions(state: &mut AppState, version: u64) -> Vec<RoomsEffect> {
    let mut snapshot = crate::fleet_attention::empty_snapshot();
    snapshot.version = version;
    let titles = [
        ("Group: r", "ada"),
        ("Group: other", "ada"),
        ("Mine", "ada"),
    ];
    snapshot.rows = titles
        .iter()
        .map(|(title, profile)| session(title, profile))
        .collect();
    let notice = crate::fleet::FleetNotice::Changed(Arc::new(snapshot));
    asked(update(state, AppMessage::Fleet(notice)))
}

fn titles(state: &AppState) -> Vec<&str> {
    let rows = state.fleet_snapshot.as_ref().unwrap().rows.iter();
    rows.map(|row| row.title.as_str()).collect()
}

/// Hermes calls the session of a member by the id of its room.
#[test]
fn the_fleet_calls_the_session_of_a_member_by_the_name_of_its_room() {
    let mut state = connected();
    // No page is open, and an alert can come at any time.
    let requests = sessions(&mut state, 1);
    state.fleet = Some(FleetViewState::new(None, 1.0));
    assert_eq!(sessions(&mut state, 2), []);
    let [RoomsEffect::List { serial }] = requests[..] else {
        panic!("{requests:?}");
    };
    // One question is enough for all that is shown, whatever else changes.
    assert_eq!(sessions(&mut state, 3), []);
    assert_eq!(titles(&state), ["Group: r", "Group: other", "Mine"]);
    let mut list = RoomList::default();
    list.add("two", &[serde_json::from_value(room()).unwrap()]);
    let result = Ok(list);
    assert!(answer(&mut state, RoomsInput::Listed { serial, result }).is_empty());
    let named = ["Group: Plans · ada", "Group: other", "Mine"];
    assert_eq!(titles(&state), named);
    let view = state.fleet.as_ref().unwrap();
    let shown = view.visible();
    let mut shown = shown.iter().flat_map(|group| &group.rows);
    assert!(shown.any(|(row, _)| row.title == named[0]));
    assert_eq!(sessions(&mut state, 4), []);
    assert_eq!(titles(&state), named);
    assert!(state.view().rooms.is_none(), "the page stays closed");
}
