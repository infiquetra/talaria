//! The older part of the open session, loaded page by page while a person goes up in the
//! transcript view: whom it belongs to, and the way of its requests to Hermes.
//!
//! Nothing here starts by itself. A page is asked for when the view says that a person goes up
//! where history is missing, and one at a time.

use std::time::Duration;

use hermes_client::{CallError, CallOptions, Client};
use hermes_contract::methods::canonical::{runtime_describe, session_transcript};
use hermes_contract::schemas::{
    RuntimeDescribeParams, StoredTranscriptParams, StoredTranscriptResult,
};
use talaria_core::session::{OlderFailure, OlderHistory, SessionState};
use tokio::task::AbortHandle;

use super::{
    AppEffect, AppMessage, AppState, Executor, SessionService, TranscriptAction, latest_stored_ms,
};

/// The capability of a Hermes that has the read.
pub(crate) const CAPABILITY: &str = "session-transcript-v1";
/// How long one page may take. It can have two megabytes, and the gateway can be far away.
const LIMIT: Duration = Duration::from_secs(30);

/// The older part of the session in front of the person.
#[derive(Default)]
pub(crate) struct Older {
    history: Option<Box<OlderHistory>>,
    /// The session, by the id of its connection and by the id Hermes stores it under.
    session: (String, Option<String>),
    /// The reading of the session that the history was compared with.
    epoch: Option<u64>,
    /// Names the requests. It never starts again, so an old answer meets no later request.
    serial: u64,
    /// Whether this Hermes has the read, once it was asked.
    is_supported: Option<bool>,
    /// The view was asked for this opening whether Hermes has the read.
    is_asked: bool,
    job: Option<AbortHandle>,
}

/// A request to Hermes.
pub struct OlderRequest {
    serial: u64,
    /// Ask first whether Hermes has the read.
    asks_support: bool,
    page: Option<StoredTranscriptParams>,
}

/// What came of it.
pub struct OlderReply {
    serial: u64,
    is_supported: Option<bool>,
    page: Option<Result<StoredTranscriptResult, OlderFailure>>,
    /// Times after this can't be true.
    latest_ms: i64,
}

impl Older {
    /// The older part, if it belongs to this reading of the session.
    pub(super) fn view(&self, epoch: u64) -> Option<&OlderHistory> {
        self.history
            .as_deref()
            .filter(|_| self.epoch == Some(epoch))
    }

    fn stop(&mut self) {
        if let Some(job) = self.job.take() {
            job.abort();
        }
        if let Some(history) = &mut self.history {
            history.leave();
        }
    }

    fn is_same(&self, session: &SessionState) -> bool {
        self.session.0 == session.session_id().as_str()
            || (self.session.1.is_some()
                && self.session.1.as_deref() == session.stored_session_id())
    }

    /// The session was opened or read again.
    fn compare(&mut self, session: &SessionState) {
        self.stop();
        if self.is_supported == Some(false) {
            // Another connection can lead to a newer Hermes.
            self.is_supported = None;
        }
        self.is_asked = false;
        let is_same = self.is_same(session);
        match &mut self.history {
            Some(history) if is_same => history.reread(session),
            history => {
                *history = OlderHistory::new(session).map(Box::new);
                if let (Some(history), Some(is_supported)) = (history, self.is_supported) {
                    history.set_supported(is_supported);
                }
            }
        }
        self.session = (
            session.session_id().as_str().to_owned(),
            session.stored_session_id().map(str::to_owned),
        );
    }
}

/// Keep the older part with the session in front of the person, after every message.
#[inline(never)]
pub(super) fn follow(state: &mut AppState) -> Vec<AppEffect> {
    let Some(opened) = &state.opened else {
        if state.older.epoch.is_some() {
            state.older.stop();
            state.older.history = None;
            state.older.epoch = None;
        }
        return Vec::new();
    };
    if state.older.epoch != Some(state.source_epoch) {
        state.older.compare(&opened.state);
        state.older.epoch = Some(state.source_epoch);
    }
    if !state.pager_open {
        if state.older.is_asked || state.older.job.is_some() {
            state.older.stop();
            state.older.is_asked = false;
        }
        return Vec::new();
    }
    let older = &mut state.older;
    let Some(history) = &older.history else {
        return Vec::new();
    };
    // Only a session that Hermes cut has something to say before the first step.
    if older.is_asked || older.is_supported.is_some() || !history.is_truncated() {
        return Vec::new();
    }
    older.is_asked = true;
    older.serial += 1;
    vec![AppEffect::Older(OlderRequest {
        serial: older.serial,
        asks_support: true,
        page: None,
    })]
}

/// A person goes up where history is missing.
pub(super) fn step(state: &mut AppState) -> Vec<AppEffect> {
    if !state.pager_open {
        return Vec::new();
    }
    let older = &mut state.older;
    let Some(history) = &mut older.history else {
        return Vec::new();
    };
    let serial = older.serial + 1;
    let Some(page) = history.step(serial) else {
        return Vec::new();
    };
    older.serial = serial;
    older.is_asked = true;
    let request = OlderRequest {
        serial,
        asks_support: older.is_supported.is_none(),
        page: Some(page),
    };
    vec![AppEffect::Older(request), changed()]
}

fn changed() -> AppEffect {
    AppEffect::Transcript(TranscriptAction::Changed)
}

pub(super) fn answered(state: &mut AppState, reply: OlderReply) -> Vec<AppEffect> {
    let older = &mut state.older;
    let (Some(history), Some(opened)) = (&mut older.history, &state.opened) else {
        return Vec::new();
    };
    if reply.serial > older.serial || older.epoch != Some(state.source_epoch) {
        return Vec::new();
    }
    if let Some(is_supported) = reply.is_supported {
        older.is_supported = Some(is_supported);
        history.set_supported(is_supported);
    }
    let mut effects = vec![changed()];
    match reply.page {
        None => {}
        Some(Err(why)) => history.failed(reply.serial, why),
        Some(Ok(page)) => {
            let next = older.serial + 1;
            let more = history.page(reply.serial, page, &opened.state, reply.latest_ms, next);
            if let Some(page) = more {
                older.serial = next;
                effects.push(AppEffect::Older(OlderRequest {
                    serial: next,
                    asks_support: false,
                    page: Some(page),
                }));
            }
        }
    }
    effects
}

pub(super) fn run(request: OlderRequest, state: &mut AppState, executor: &Executor) {
    let service = state.service.as_ref();
    let client = service.and_then(SessionService::client).cloned();
    let sender = executor.sender.clone();
    let task = tokio::spawn(async move {
        let reply = match client {
            Some(client) => ask(&client, request).await,
            None => OlderReply {
                serial: request.serial,
                is_supported: None,
                page: request.page.map(|_| Err(OlderFailure::Lost)),
                latest_ms: 0,
            },
        };
        let _ = sender.send(AppMessage::Older(Box::new(reply)));
    });
    state.older.job = Some(task.abort_handle());
}

async fn ask(client: &Client, request: OlderRequest) -> OlderReply {
    let mut reply = OlderReply {
        serial: request.serial,
        is_supported: None,
        page: None,
        latest_ms: 0,
    };
    if request.asks_support {
        let options = CallOptions {
            timeout: Some(LIMIT),
        };
        let described = client
            .call_with::<runtime_describe::Marker>(
                RuntimeDescribeParams(Default::default()),
                options,
            )
            .await;
        match described {
            Ok(info) => {
                let is_supported = info.capabilities.iter().any(|name| name == CAPABILITY);
                reply.is_supported = Some(is_supported);
                if !is_supported {
                    return reply;
                }
            }
            Err(error) => {
                // Without the page nobody waits for this.
                reply.page = request.page.map(|_| Err(failure(&error)));
                return reply;
            }
        }
    }
    let Some(page) = request.page else {
        return reply;
    };
    match read_page(client, page).await {
        Ok(page) => reply.page = Some(Ok(page)),
        Err(None) => reply.is_supported = Some(false),
        Err(Some(why)) => reply.page = Some(Err(why)),
    }
    reply.latest_ms = latest_stored_ms();
    reply
}

/// One page of a stored transcript. `Err(None)` on a Hermes that has no such read.
pub(crate) async fn read_page(
    client: &Client,
    params: StoredTranscriptParams,
) -> Result<StoredTranscriptResult, Option<OlderFailure>> {
    let options = CallOptions {
        timeout: Some(LIMIT),
    };
    client
        .call_with::<session_transcript::Marker>(params, options)
        .await
        .map_err(|error| match &error {
            CallError::Rpc(refusal) if refusal.code == -32601 => None,
            _ => Some(failure(&error)),
        })
}

fn failure(error: &CallError) -> OlderFailure {
    match error {
        CallError::NotConnected | CallError::Unknown { .. } => OlderFailure::Lost,
        CallError::TimedOut { .. } => OlderFailure::Late,
        CallError::Rpc(refusal) => {
            let field = refusal.data.as_ref().and_then(|data| data.get("field"));
            if refusal.reason.as_deref() == Some("invalid_params")
                && field.and_then(serde_json::Value::as_str) == Some("cursor")
            {
                OlderFailure::Moved
            } else {
                OlderFailure::Refused
            }
        }
        _ => OlderFailure::Refused,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use talaria_core::session::{Cell, OlderBanner};

    use super::super::{InputCode, InputKey, UserAction, opened_session, update};
    use super::*;
    use crate::sessions::OpenedSession;

    const NOON: i64 = 1_798_545_600;

    fn rows(range: std::ops::RangeInclusive<i64>) -> Vec<Value> {
        range
            .map(|n| {
                json!({"row_kind": "message", "role": "user", "text": format!("prompt {n}"),
                    "timestamp": NOON + n * 60})
            })
            .collect()
    }

    fn session(id: &str, range: std::ops::RangeInclusive<i64>, is_cut: bool) -> OpenedSession {
        let mut messages = rows(range);
        for row in &mut messages {
            row.as_object_mut().expect("a row").remove("row_kind");
        }
        let shown = messages.clone();
        messages[0]["archived_truncated"] = json!(is_cut);
        let snapshot = json!({
            "authority_epoch": 1, "execution_generation": 1,
            "info": {"desktop_protocol": "hermes-gateway-v1"}, "last_sequence": 1,
            "message_count": 2, "messages": messages, "display_messages": shown,
            "pending": [], "prompts": [], "replay_epoch": "epoch", "revision": 1,
            "running": false, "session_id": id, "stored_session_id": format!("stored-{id}"),
            "subscription_id": "sub",
        });
        OpenedSession::from_snapshot(serde_json::from_value(snapshot).expect("a snapshot"))
    }

    /// An application with one session of forty prompts, of which Hermes gave the last ten.
    fn app() -> AppState {
        let mut state = AppState::new("fixture");
        let _ = opened_session(&mut state, session("one", 31..=40, true), None);
        assert!(requests(act(&mut state, UserAction::OlderHistory)).is_empty());
        state
    }

    fn act(state: &mut AppState, action: UserAction) -> Vec<AppEffect> {
        update(state, AppMessage::User(action))
    }

    fn requests(effects: Vec<AppEffect>) -> Vec<OlderRequest> {
        effects
            .into_iter()
            .filter_map(|effect| match effect {
                AppEffect::Older(request) => Some(request),
                _ => None,
            })
            .collect()
    }

    fn one(effects: Vec<AppEffect>) -> OlderRequest {
        let mut requests = requests(effects);
        assert_eq!(requests.len(), 1);
        requests.remove(0)
    }

    fn toggle(state: &mut AppState) -> Vec<AppEffect> {
        let key = InputKey {
            code: InputCode::Char('o'),
            ctrl: true,
            alt: false,
            shift: false,
            super_key: false,
            other: false,
        };
        act(state, UserAction::Input(key))
    }

    fn reply(
        state: &mut AppState,
        request: &OlderRequest,
        page: Result<StoredTranscriptResult, OlderFailure>,
    ) -> Vec<AppEffect> {
        let reply = OlderReply {
            serial: request.serial,
            is_supported: request.asks_support.then_some(true),
            page: request.page.as_ref().map(|_| page),
            latest_ms: i64::MAX,
        };
        update(state, AppMessage::Older(Box::new(reply)))
    }

    fn page(session: &str, range: std::ops::RangeInclusive<i64>) -> StoredTranscriptResult {
        let start = *range.start();
        serde_json::from_value(json!({
            "session_id": session, "rows": rows(range), "reset": start > 20,
            "next_cursor": (start > 1).then(|| start.to_string()),
        }))
        .expect("a page")
    }

    fn older(state: &AppState) -> usize {
        let view = state.view();
        let own = view.state.expect("a session").cells();
        let history = view.older.expect("an older part");
        let prompts = history.cells(own).iter();
        prompts.filter(|cell| matches!(cell, Cell::User(_))).count() - 10
    }

    fn banner(state: &AppState) -> Option<OlderBanner> {
        state.view().older.and_then(OlderHistory::banner)
    }

    #[test]
    fn nothing_is_loaded_before_a_person_goes_up() {
        let mut state = app();
        let effects = toggle(&mut state);
        let ask = one(effects);
        assert!(
            ask.page.is_none() && ask.asks_support,
            "only whether it can"
        );
        assert_eq!(banner(&state), None);
        let _ = reply(&mut state, &ask, Err(OlderFailure::Lost));
        assert_eq!(banner(&state), Some(OlderBanner::Offer));
        for now_ms in 1..50 {
            let effects = update(
                &mut state,
                AppMessage::Tick {
                    now_ms: now_ms * 1000,
                },
            );
            assert!(requests(effects).is_empty());
        }

        let step = one(act(&mut state, UserAction::OlderHistory));
        let params = step.page.as_ref().expect("a page");
        assert_eq!(
            (params.session_id.as_str(), params.cursor.as_deref()),
            ("one", None)
        );
        assert_eq!(banner(&state), Some(OlderBanner::Loading));
        assert!(requests(act(&mut state, UserAction::OlderHistory)).is_empty());
        // This page has only what is shown, so the step goes on.
        let next = one(reply(&mut state, &step, Ok(page("one", 31..=40))));
        assert_eq!(
            next.page.as_ref().and_then(|page| page.cursor.as_deref()),
            Some("31")
        );
        assert!(requests(reply(&mut state, &next, Ok(page("one", 11..=30)))).is_empty());
        assert_eq!(older(&state), 20);
        let last = one(act(&mut state, UserAction::OlderHistory));
        let _ = reply(&mut state, &last, Ok(page("one", 1..=10)));
        assert_eq!((older(&state), banner(&state)), (30, None));
    }

    #[test]
    fn leaving_the_view_stops_the_request() {
        let mut state = app();
        let _ = toggle(&mut state);
        let step = one(act(&mut state, UserAction::OlderHistory));
        assert!(step.asks_support, "nobody has answered yet");
        let _ = toggle(&mut state);
        assert!(!state.pager_open);
        assert!(requests(reply(&mut state, &step, Ok(page("one", 31..=40)))).is_empty());
        assert_eq!(older(&state), 0);
        let _ = toggle(&mut state);
        assert_eq!(banner(&state), Some(OlderBanner::Offer));
        let again = one(act(&mut state, UserAction::OlderHistory));
        assert_eq!(again.page.expect("a page").cursor, None);
    }

    #[test]
    fn a_gateway_without_the_read_is_asked_no_more() {
        let mut state = app();
        let ask = one(toggle(&mut state));
        let reply = OlderReply {
            serial: ask.serial,
            is_supported: Some(false),
            page: None,
            latest_ms: 0,
        };
        let _ = update(&mut state, AppMessage::Older(Box::new(reply)));
        assert_eq!(banner(&state), None);
        for _ in 0..3 {
            assert!(requests(act(&mut state, UserAction::OlderHistory)).is_empty());
            assert!(requests(toggle(&mut state)).is_empty());
            assert!(requests(toggle(&mut state)).is_empty());
        }
    }

    #[test]
    fn a_session_that_hermes_gave_whole_asks_nothing_at_its_opening() {
        let mut state = AppState::new("fixture");
        let _ = opened_session(&mut state, session("one", 31..=40, false), None);
        assert!(requests(toggle(&mut state)).is_empty());
        let step = one(act(&mut state, UserAction::OlderHistory));
        assert!(step.asks_support && step.page.is_some());
    }

    #[test]
    fn another_session_frees_the_older_part_and_its_late_page() {
        let mut state = app();
        let _ = toggle(&mut state);
        let step = one(act(&mut state, UserAction::OlderHistory));
        let next = one(reply(&mut state, &step, Ok(page("one", 31..=40))));
        let _ = opened_session(&mut state, session("two", 31..=40, true), None);
        assert!(requests(reply(&mut state, &next, Ok(page("one", 11..=30)))).is_empty());
        assert_eq!(older(&state), 0);
        state.opened = None;
        let _ = update(&mut state, AppMessage::Tick { now_ms: 1 });
        assert!(state.older.history.is_none());
    }

    #[test]
    fn a_broken_connection_between_two_pages_keeps_what_is_there() {
        let mut state = app();
        let _ = toggle(&mut state);
        let step = one(act(&mut state, UserAction::OlderHistory));
        let _ = reply(&mut state, &step, Ok(page("one", 21..=40)));
        let next = one(act(&mut state, UserAction::OlderHistory));
        let _ = reply(&mut state, &next, Err(OlderFailure::Lost));
        assert_eq!(
            banner(&state),
            Some(OlderBanner::Failed(OlderFailure::Lost))
        );
        // The session comes back with two more prompts, and begins later.
        let _ = opened_session(&mut state, session("one", 33..=42, true), None);
        let _ = update(&mut state, AppMessage::Tick { now_ms: 1 });
        assert_eq!(older(&state), 12);
        let again = one(act(&mut state, UserAction::OlderHistory));
        assert_eq!(
            again.page.as_ref().and_then(|page| page.cursor.as_deref()),
            Some("21")
        );
        let _ = reply(&mut state, &again, Ok(page("one", 1..=20)));
        assert_eq!((older(&state), banner(&state)), (32, None));
    }

    #[test]
    fn a_refused_place_is_told_from_other_refusals() {
        let refusal = |data: Value| {
            CallError::Rpc(hermes_client::RpcError::from_value(
                &json!({"code": 4001, "message": "no", "data": data}),
            ))
        };
        let moved = refusal(json!({"reason": "invalid_params", "field": "cursor"}));
        assert_eq!(failure(&moved), OlderFailure::Moved);
        for data in [
            json!({"reason": "invalid_params", "field": "limit"}),
            json!({"reason": "busy", "field": "cursor"}),
        ] {
            assert_eq!(failure(&refusal(data)), OlderFailure::Refused);
        }
        assert_eq!(failure(&CallError::NotConnected), OlderFailure::Lost);
    }
}
