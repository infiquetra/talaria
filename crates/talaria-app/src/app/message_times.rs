//! The wall clock for the messages of a session.

use super::AppState;

/// How far a stored time may lie ahead of this computer's clock, because two computers never
/// agree to the second.
const AHEAD_MS: i64 = 60 * 60 * 1000;

impl AppState {
    /// Match a snapshot's wall-clock start to the same app clock used for live events.
    pub(crate) fn anchor_turn(&self, session: &mut talaria_core::session::SessionState) {
        session.anchor_turn(self.now_ms, self.wall_s);
    }

    /// The wall clock when something arrived at `at_ms` on the application's own clock, in
    /// milliseconds since 1970. An event may wait here while a session is opened.
    pub(super) fn wall_at(&self, at_ms: u64) -> Option<i64> {
        if self.wall_s <= 0.0 {
            return None;
        }
        let waited = i64::try_from(self.now_ms.saturating_sub(at_ms)).ok()?;
        Some((self.wall_s * 1000.0) as i64 - waited)
    }
}

/// The latest time that a stored message can have.
pub(crate) fn latest_stored_ms() -> i64 {
    i64::try_from(crate::automation::wall_clock_ms())
        .unwrap_or(i64::MAX)
        .saturating_add(AHEAD_MS)
}

#[cfg(test)]
mod tests {
    use super::super::{AppState, Event, link_event_at, opened_session, reduce};
    use crate::rebuild::{RebuildMode, rebuild_foreground, recover_retained};
    use crate::sessions::OpenedSession;
    use hermes_client::liveness::LinkEvent;
    use serde_json::{Value, json};
    use talaria_core::session::{Cell, SessionState};

    /// A recent time in seconds: stored times that have not come yet are left out. The clock is
    /// read once, because a second can pass between two uses in one test.
    fn base() -> i64 {
        static BASE: std::sync::LazyLock<i64> = std::sync::LazyLock::new(|| {
            (super::latest_stored_ms() - super::AHEAD_MS) / 1000 - 100_000
        });
        *BASE
    }

    fn snapshot(id: &str, rows: Value, sequence: u64) -> Value {
        json!({
            "session_id": id, "stored_session_id": format!("stored-{id}"),
            "messages": rows, "message_count": 0, "running": false, "authority_epoch": 1,
            "replay_epoch": "epoch-1", "last_sequence": sequence, "subscription_id": "sub",
            "revision": 1, "execution_generation": 1, "pending": [], "prompts": [],
            "info": {"desktop_protocol": "1"}
        })
    }

    fn session(id: &str, rows: Value, sequence: u64) -> OpenedSession {
        OpenedSession::from_snapshot(
            serde_json::from_value(snapshot(id, rows, sequence)).expect("a snapshot"),
        )
    }

    /// The clocks when `seconds` have passed.
    fn tick(app: &mut AppState, seconds: i64) {
        app.now_ms = 5_000 + u64::try_from(seconds).expect("later") * 1000;
        app.wall_s = (base() + seconds) as f64;
    }

    fn event(app: &mut AppState, id: &str, seq: u64, name: &str, payload: Value, replayed: bool) {
        let frame = json!({"jsonrpc": "2.0", "method": "event", "params": {
            "type": name, "session_id": id, "seq": seq, "replay_epoch": "epoch-1",
            "authority_epoch": 1, "execution_generation": 2, "payload": payload,
        }})
        .to_string();
        let hermes_client::Decoded::Inbound(item) = hermes_client::decode_frame(
            hermes_client::Generation(1),
            frame.as_bytes(),
            &mut |_| panic!("not a server request"),
        ) else {
            panic!("the frame did not decode");
        };
        let arrived = app.now_ms;
        let _ = link_event_at(app, LinkEvent::Inbound { item, replayed }, arrived);
    }

    fn submit(app: &mut AppState, text: &str) {
        let _ = reduce(
            app,
            Event::Submit {
                text: text.to_owned(),
                display: text.to_owned(),
                submission_id: format!("submit-{text}"),
                attachments: Vec::new(),
            },
        );
    }

    /// Each prompt and reply with the seconds since the base.
    fn said(state: &SessionState) -> Vec<(String, Option<i64>)> {
        let after = |at: Option<i64>| at.map(|at| at.div_euclid(1000) - base());
        state
            .cells()
            .iter()
            .filter_map(|cell| match cell {
                Cell::User(cell) => Some((cell.text.clone(), after(state.times().at(cell.id)))),
                Cell::Assistant(cell) => {
                    Some((cell.text.clone(), after(state.times().at(cell.id))))
                }
                _ => None,
            })
            .collect()
    }

    fn front(app: &AppState) -> Vec<(String, Option<i64>)> {
        said(&app.opened.as_ref().expect("a session").state)
    }

    fn list(items: &[(&str, Option<i64>)]) -> Vec<(String, Option<i64>)> {
        items
            .iter()
            .map(|(text, at)| ((*text).to_owned(), *at))
            .collect()
    }

    /// A prompt at 10 and its reply from 13 to 80, in the session in front.
    fn after_a_turn(id: &str) -> AppState {
        let mut app = AppState::new("times");
        app.opened = Some(session(id, json!([]), 0));
        tick(&mut app, 10);
        submit(&mut app, "ask");
        tick(&mut app, 12);
        event(&mut app, id, 1, "message.start", json!({}), false);
        tick(&mut app, 13);
        event(
            &mut app,
            id,
            2,
            "message.delta",
            json!({"text": "ans"}),
            false,
        );
        tick(&mut app, 80);
        let done = json!({"text": "answer", "status": "complete"});
        event(
            &mut app,
            id,
            3,
            "message.delta",
            json!({"text": "wer"}),
            false,
        );
        event(&mut app, id, 4, "message.complete", done, false);
        app
    }

    fn stored() -> Value {
        json!([
            {"role": "user", "text": "ask", "timestamp": base() + 12},
            {"role": "assistant", "text": "answer", "timestamp": base() + 80},
        ])
    }

    const LIVE: [(&str, Option<i64>); 2] = [("ask", Some(10)), ("answer", Some(13))];

    fn running(start: Value) -> Value {
        let mut value = snapshot("one", json!([]), 1);
        value["running"] = json!(true);
        value["execution_generation"] = json!(2);
        value["turn_started_at"] = start;
        value
    }

    fn open_turn(app: &mut AppState, value: Value) {
        let open = OpenedSession::from_snapshot(crate::sessions::decode_snapshot(value).unwrap());
        let _ = opened_session(app, open, None);
    }

    fn receipt(app: &AppState) -> &str {
        app.view()
            .state
            .unwrap()
            .cells()
            .iter()
            .find_map(|cell| match cell {
                Cell::Notice(n) if n.kind == talaria_core::session::NoticeKind::TurnReceipt => {
                    Some(n.text.as_str())
                }
                _ => None,
            })
            .expect("turn receipt")
    }

    #[test]
    fn opening_fleet_advances_the_time_of_a_cached_snapshot() {
        let mut app = AppState::new("times");
        let mut snapshot = crate::fleet_attention::empty_snapshot();
        snapshot.as_of = base() as f64;
        let _ = super::super::update(
            &mut app,
            super::super::AppMessage::Fleet(crate::fleet::FleetNotice::Changed(snapshot.into())),
        );
        app.now_ms = 65_000;
        let _ = super::super::open_fleet_view(&mut app);
        assert_eq!(app.fleet.as_ref().unwrap().now(), base() as f64 + 65.0);
    }

    #[test]
    fn a_running_turn_can_learn_its_start_from_session_info() {
        let mut app = AppState::new("times");
        tick(&mut app, 65);
        open_turn(&mut app, running(Value::Null));
        tick(&mut app, 70);
        event(
            &mut app,
            "one",
            2,
            "session.info",
            json!({
                "running":true, "turn_started_at":base() + 5
            }),
            false,
        );
        tick(&mut app, 76);
        event(&mut app, "one", 3, "message.complete", json!({}), false);
        assert_eq!(receipt(&app), "✓ 1m 11s");
    }

    #[test]
    fn a_running_turn_keeps_its_full_time_across_a_gap() {
        let mut app = AppState::new("times");
        tick(&mut app, 65);
        let mut value = running(json!(base() as f64 + 0.25));
        open_turn(&mut app, value.clone());
        tick(&mut app, 70);
        app.wall_s += 60.0;
        value["last_sequence"] = json!(3);
        let _ = rebuild_foreground(&mut app, value, RebuildMode::AfterGap);
        tick(&mut app, 76);
        event(&mut app, "one", 4, "message.complete", json!({}), false);
        assert_eq!(receipt(&app), "✓ 1m 15s");
    }

    #[test]
    fn a_bad_turn_start_leaves_the_session_open_without_a_duration() {
        let mut app = AppState::new("times");
        tick(&mut app, 65);
        for start in [
            json!(base() + 70),
            json!(0),
            json!(-1),
            json!(1),
            json!(1e40),
            json!("broken"),
        ] {
            open_turn(&mut app, running(start));
            assert_eq!(app.view().state.unwrap().turn_elapsed_ms(app.now_ms), None);
        }
    }

    #[test]
    fn an_old_gateway_keeps_a_locally_observed_start_across_a_reconnect() {
        let mut app = AppState::new("times");
        app.opened = Some(session("one", json!([]), 0));
        tick(&mut app, 12);
        event(&mut app, "one", 1, "message.start", json!({}), false);
        let mut value = running(Value::Null);
        tick(&mut app, 65);
        let _ = rebuild_foreground(&mut app, value.clone(), RebuildMode::AfterGap);
        assert_eq!(
            app.view().state.unwrap().turn_elapsed_ms(app.now_ms),
            Some(53_000)
        );
        value["turn_started_at"] = json!(base() + 800);
        let _ = rebuild_foreground(&mut app, value.clone(), RebuildMode::AfterGap);
        assert_eq!(
            app.view().state.unwrap().turn_elapsed_ms(app.now_ms),
            Some(53_000)
        );
        value["execution_generation"] = json!(3);
        let _ = rebuild_foreground(&mut app, value, RebuildMode::AfterGap);
        assert_eq!(app.view().state.unwrap().turn_elapsed_ms(app.now_ms), None);
    }

    #[test]
    fn a_live_turn_shows_when_it_began_and_a_new_opening_what_hermes_stored() {
        assert_eq!(front(&after_a_turn("one")), list(&LIVE));
        assert_eq!(
            said(&session("one", stored(), 4).state),
            list(&[("ask", Some(12)), ("answer", Some(80))])
        );
    }

    #[test]
    fn a_gap_a_rewind_and_a_return_keep_the_live_times() {
        for case in ["gap", "rewind", "opened again"] {
            let mut app = after_a_turn("one");
            tick(&mut app, 5_000);
            let _ = match case {
                "gap" => rebuild_foreground(
                    &mut app,
                    snapshot("one", stored(), 9),
                    RebuildMode::AfterGap,
                ),
                "rewind" => rebuild_foreground(
                    &mut app,
                    snapshot("one", stored(), 9),
                    RebuildMode::AfterRewind { notice: Vec::new() },
                ),
                _ => opened_session(&mut app, session("one", stored(), 9), None),
            };
            assert_eq!(front(&app), list(&LIVE), "{case}");
        }
    }

    #[test]
    fn a_session_in_the_background_keeps_its_live_times() {
        let mut app = after_a_turn("one");
        let _ = opened_session(&mut app, session("two", json!([]), 0), None);
        assert_eq!(front(&app), []);
        tick(&mut app, 5_000);
        let _ = recover_retained(&mut app, "one", Ok(session("one", stored(), 9)));
        let _ = opened_session(&mut app, session("one", stored(), 9), None);
        assert_eq!(front(&app), list(&LIVE));
    }

    #[test]
    fn a_reconnect_under_another_id_keeps_the_live_times() {
        let mut app = after_a_turn("one");
        let mut value = snapshot("other", stored(), 0);
        value["stored_session_id"] = "stored-one".into();
        let again = OpenedSession::from_snapshot(serde_json::from_value(value).expect("snapshot"));
        let _ = opened_session(&mut app, again, None);
        assert_eq!(front(&app), list(&LIVE));
    }

    #[test]
    fn what_is_replayed_has_no_time_of_its_own() {
        let mut app = after_a_turn("one");
        tick(&mut app, 500);
        event(&mut app, "one", 5, "message.start", json!({}), true);
        event(
            &mut app,
            "one",
            6,
            "message.delta",
            json!({"text": "missed"}),
            true,
        );
        let mut expected = list(&LIVE);
        expected.push(("missed".to_owned(), None));
        assert_eq!(front(&app), expected);
    }

    #[test]
    fn an_event_that_waited_shows_when_it_arrived() {
        let mut app = after_a_turn("one");
        tick(&mut app, 200);
        assert_eq!(
            app.wall_at(app.now_ms - 20_000),
            Some((base() + 180) * 1000)
        );
    }

    #[test]
    fn a_stored_time_that_has_not_come_yet_is_not_shown() {
        let rows = json!([
            {"role": "user", "text": "ask", "timestamp": base() + 200_000},
            {"role": "assistant", "text": "answer", "timestamp": base()},
        ]);
        assert_eq!(
            said(&session("one", rows, 1).state),
            list(&[("ask", None), ("answer", Some(0))])
        );
    }
}
