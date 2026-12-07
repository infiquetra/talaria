//! Competing admissions and the notices a shared conversation retains across resume.
#[path = "support/mock_gateway.rs"]
mod mock_gateway;
#[path = "../../talaria-core/tests/support/snapshot_json.rs"]
mod snapshot_json;

use hermes_client::{
    Generation, Inbound, InboundEvent,
    liveness::{LinkEvent, LinkState},
};
use hermes_contract::events::EventFrame;
use serde_json::{Value, json};
use std::collections::HashMap;
use talaria_app::{
    app::{AppEffect, AppMessage, AppState, UserAction, update},
    appearance::AppearanceService,
    sessions::OpenedSession,
};
use talaria_core::{
    appearance::{Polarity, PolaritySource, TerminalColors},
    automation::{
        self, AutomationEffect, AutomationEvent, AutomationState, CommandResult, PLAN_MODE_NOTE,
    },
    queue::{AdmissionId, QueueAction, RowStatus, SubmissionId},
    session::{self, Cell, Event, NoticeKind, SessionId, SessionState},
};

const SESSION: &str = "shared-session";
const QUESTION: &str = "first question";
const REFUSAL: &str = "Hermes could not answer this question.";
const DEFAULT_REFUSAL: &str =
    "This message was refused by the model's safety filter — try a different query.";
const PLAN_NOTE: &str = "Hermes asks the agent to plan without making other changes. The default save location is .hermes/plans/ in the agent's active workspace. A runtime-specified path takes precedence. Normal tool permissions and approvals apply.";

fn frame(name: &str, seq: u64, generation: i64, payload: Value) -> Value {
    json!({"type":name,"session_id":SESSION,"replay_epoch":"epoch-1","seq":seq,
        "authority_epoch":1,"execution_generation":generation,"payload":payload})
}

fn start(seq: u64, generation: i64, admission: &str) -> Value {
    let mut raw = frame("message.start", seq, generation, json!({}));
    raw["admission_id"] = json!(admission);
    raw
}

fn reduce(state: &mut SessionState, raw: Value) {
    let frame = EventFrame::from_params(&raw).unwrap();
    session::update(
        state,
        Event::Session {
            session_id: SessionId::new(SESSION),
            frame,
            raw,
        },
    );
}

fn pending(admission: &str, input: &str, text: &str, status: &str, sequence: u64) -> Value {
    json!({"admission_id":admission,"input_id":input,"text":text,"status":status,
        "authority_epoch":1,"execution_generation":null,"outcome":null,"sequence":sequence,
        "ref":{"profile_id":"fixture","session_id":SESSION},"controls":[],"steering":false})
}

fn user_texts(state: &SessionState) -> Vec<&str> {
    state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::User(user) => Some(user.text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn started_foreign_prompt_precedes_local_prompt_and_preserves_its_waiting_entry() {
    let mut state = SessionState::empty(SessionId::new(SESSION));
    reduce(&mut state, start(1, 1, "already-running"));
    let local = SubmissionId("input-a".into());
    session::update(
        &mut state,
        Event::Submit {
            text: "A".into(),
            display: "A".into(),
            submission_id: local.0.clone(),
            attachments: vec![],
        },
    );
    session::update(
        &mut state,
        Event::QueueCallResult {
            action: QueueAction::Submit,
            admission_id: None,
            submission_id: Some(local.clone()),
            result: serde_json::from_value(json!({"admission_id":"adm-a","status":"queued",
            "ref":{"profile_id":"fixture","session_id":SESSION},"sequence":1,
            "authority_epoch":1,"execution_generation":null,"outcome":null}))
            .unwrap(),
        },
    );
    let a = pending("adm-a", "input-a", "A", "queued", 1);
    let info = |seq, generation, rows| {
        frame(
            "session.info",
            seq,
            generation,
            json!({
                "pending":rows,"running":true,"execution_generation":generation,
                "authority_epoch":1,"revision":seq,"stored_session_id":"stored-1",
                "desktop_protocol":"hermes-gateway-v1"
            }),
        )
    };
    reduce(&mut state, info(2, 1, vec![a.clone()]));
    assert!(user_texts(&state).is_empty());
    reduce(&mut state, start(3, 2, "adm-b"));
    assert!(
        user_texts(&state).is_empty(),
        "Hermes has not yet supplied B's text"
    );
    reduce(
        &mut state,
        info(
            4,
            2,
            vec![a, pending("adm-b", "input-b", "B", "started", 2)],
        ),
    );
    assert_eq!(user_texts(&state), ["B"]);
    let waiting = &state.queue.ledger[&local];
    assert_eq!(waiting.admission_id, Some(AdmissionId("adm-a".into())));
    assert!(!waiting.cell_drawn);
    assert!(
        state
            .queue
            .rows
            .iter()
            .any(|row| row.input_id == local && row.status == RowStatus::Queued)
    );
    reduce(&mut state, start(3, 2, "adm-b"));
    reduce(
        &mut state,
        frame(
            "message.complete",
            5,
            2,
            json!({"status":"complete","text":"B reply"}),
        ),
    );
    reduce(&mut state, start(6, 3, "adm-a"));
    reduce(&mut state, start(6, 3, "adm-a"));
    assert_eq!(user_texts(&state), ["B", "A"]);
}

fn snapshot(rows: Vec<Value>) -> OpenedSession {
    let mut value = snapshot_json::base(SESSION);
    value["message_count"] = json!(rows.len());
    value["display_messages"] = json!(rows);
    OpenedSession::from_snapshot(snapshot_json::snapshot(value))
}

fn question(text: &str) -> Value {
    json!({"role":"user","text":text})
}

fn refused_row(notice: Option<&str>) -> Value {
    let mut row = question(QUESTION);
    row["display_kind"] = json!("content_refused");
    if let Some(notice) = notice {
        row["display_metadata"] = json!({"content_refused":{"notice":notice}});
    }
    row
}

fn opened(rows: Vec<Value>) -> AppState {
    let mut app = AppState::new("fixture");
    update(
        &mut app,
        AppMessage::Opened {
            opened: snapshot(rows),
            notice: None,
        },
    );
    update(
        &mut app,
        AppMessage::Link(LinkEvent::State(LinkState::Connected { generation: 1 })),
    );
    app
}

fn inbound(app: &mut AppState, raw: Value) -> Vec<AppEffect> {
    let frame = EventFrame::from_params(&raw).unwrap();
    update(
        app,
        AppMessage::Link(LinkEvent::Inbound {
            item: Inbound::Event(InboundEvent {
                generation: Generation(1),
                frame,
                raw,
            }),
            replayed: false,
        }),
    )
}

fn live_complete(app: &mut AppState, payload: Value) -> Vec<AppEffect> {
    inbound(app, frame("message.start", 1, 1, json!({})));
    inbound(app, frame("message.complete", 2, 1, payload))
}

fn assert_no_retry_or_limit(app: &AppState, effects: &[AppEffect]) {
    assert!(app.usage_limit.is_none());
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, AppEffect::Queue(_) | AppEffect::Send(_)))
    );
}

fn errors(state: &SessionState) -> Vec<&str> {
    state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::Notice(n) if n.kind == NoticeKind::Error => Some(n.text.as_str()),
            _ => None,
        })
        .collect()
}

fn refusal_surface() -> Value {
    json!({"layer":"provider","code":"content_policy_blocked","retryable":false})
}

#[test]
fn both_live_refusal_shapes_show_one_explanation_and_never_retry() {
    for payload in [
        json!({"status":"error","text":REFUSAL,"failure_reason":"content_policy_blocked",
               "error_surface":refusal_surface()}),
        json!({"status":"error","text":REFUSAL,"error":"content_policy_blocked: provider detail",
               "error_surface":refusal_surface()}),
    ] {
        let mut app = opened(vec![question(QUESTION)]);
        let effects = live_complete(&mut app, payload);
        assert_no_retry_or_limit(&app, &effects);
        assert_eq!(errors(&app.opened.as_ref().unwrap().state), [REFUSAL]);
    }
}

#[test]
fn ordinary_failed_completion_still_explains_its_own_error() {
    let mut app = opened(vec![question(QUESTION)]);
    let effects = live_complete(
        &mut app,
        json!({"status":"error","error":"connection lost"}),
    );
    assert_eq!(
        errors(&app.opened.as_ref().unwrap().state),
        ["connection lost"]
    );
    assert_no_retry_or_limit(&app, &effects);
}

#[test]
fn partial_refusal_keeps_the_partial_answer_and_explains_the_failure_separately() {
    let mut app = opened(vec![question(QUESTION)]);
    let effects = live_complete(
        &mut app,
        json!({"status":"error","partial":true,
        "text":"partial answer","failure_reason":"content_policy_blocked"}),
    );
    let state = &app.opened.as_ref().unwrap().state;
    assert!(
        state
            .cells()
            .iter()
            .any(|c| matches!(c, Cell::Assistant(a) if a.text == "partial answer"))
    );
    assert_eq!(errors(state), [DEFAULT_REFUSAL]);
    assert_no_retry_or_limit(&app, &effects);
}

#[test]
fn reopened_refused_user_row_keeps_question_and_one_explanation() {
    for (stored, expected) in [
        (Some(REFUSAL), REFUSAL),
        (None, DEFAULT_REFUSAL),
        (Some(" "), DEFAULT_REFUSAL),
    ] {
        let mut app = AppState::new("fixture");
        let effects = update(
            &mut app,
            AppMessage::Opened {
                opened: snapshot(vec![refused_row(stored)]),
                notice: None,
            },
        );
        let state = &app.opened.as_ref().unwrap().state;
        assert_eq!(user_texts(state), [QUESTION]);
        assert_eq!(errors(state), [expected]);
        assert_no_retry_or_limit(&app, &effects);
    }
}

fn local_error(app: &mut AppState, text: &str) {
    update(
        app,
        AppMessage::PromptDone {
            events: vec![Event::Notice {
                kind: NoticeKind::Error,
                text: text.into(),
            }],
            notices: vec![],
            masked: None,
        },
    );
    assert!(errors(&app.opened.as_ref().unwrap().state).contains(&text));
}

fn gap_prints(app: &mut AppState, rows: Vec<Value>) -> Vec<Cell> {
    let effects = update(app, AppMessage::Recovered(Ok(snapshot(rows))));
    assert_no_retry_or_limit(app, &effects);
    let cells = app.opened.as_ref().unwrap().state.cells();
    effects
        .into_iter()
        .flat_map(|effect| match effect {
            AppEffect::CommitCells(range) => cells[range].to_vec(),
            _ => vec![],
        })
        .collect()
}

#[test]
fn gap_after_live_refusal_commits_zero_cells_even_with_an_unrelated_error() {
    let mut app = opened(vec![question(QUESTION)]);
    let effects = live_complete(
        &mut app,
        json!({"status":"error","text":REFUSAL,
        "failure_reason":"content_policy_blocked","error_surface":refusal_surface()}),
    );
    assert_no_retry_or_limit(&app, &effects);
    local_error(&mut app, "unrelated local error");
    let printed = gap_prints(&mut app, vec![refused_row(Some(REFUSAL))]);
    assert!(
        printed.is_empty(),
        "already printed cells were committed again: {printed:?}"
    );
    assert_eq!(errors(&app.opened.as_ref().unwrap().state), [REFUSAL]);
}

#[test]
fn aligned_refusal_before_a_later_matched_question_is_never_reprinted() {
    let mut app = opened(vec![question(QUESTION)]);
    live_complete(
        &mut app,
        json!({"status":"error","text":REFUSAL,
        "failure_reason":"content_policy_blocked","error_surface":refusal_surface()}),
    );
    update(
        &mut app,
        AppMessage::User(UserAction::Submit("second question".into())),
    );
    let state = &app.opened.as_ref().unwrap().state;
    assert_eq!(user_texts(state), [QUESTION, "second question"]);
    assert_eq!(errors(state), [REFUSAL]);
    assert_eq!(app.committed_cells, state.cells().len());
    let rows = vec![refused_row(Some(REFUSAL)), question("second question")];
    assert!(gap_prints(&mut app, rows).is_empty());
    assert_eq!(errors(&app.opened.as_ref().unwrap().state), [REFUSAL]);
}

#[test]
fn unrelated_local_error_never_counts_as_a_refusal_lost_in_the_gap() {
    // Even identical wording does not make a local error the stored turn's refusal.
    for local_text in ["unrelated local error", REFUSAL] {
        let mut app = opened(vec![question(QUESTION)]);
        local_error(&mut app, local_text);
        let rows = vec![refused_row(Some(REFUSAL))];
        let printed = gap_prints(&mut app, rows.clone());
        assert!(
            matches!(printed.as_slice(), [Cell::Notice(n)] if n.kind == NoticeKind::Error && n.text == REFUSAL),
            "expected just the missing refusal, got {printed:?}"
        );
        assert!(gap_prints(&mut app, rows).is_empty());
    }
}

#[test]
fn later_matched_turn_cannot_hide_an_earlier_missing_refusal() {
    let mut app = opened(vec![question(QUESTION), question("second question")]);
    local_error(&mut app, "unrelated local error");
    let rows = vec![refused_row(Some(REFUSAL)), question("second question")];
    let printed = gap_prints(&mut app, rows.clone());
    assert_eq!(
        printed
            .iter()
            .filter(
                |c| matches!(c, Cell::Notice(n) if n.text == REFUSAL && n.kind == NoticeKind::Error)
            )
            .count(),
        1
    );
    assert!(gap_prints(&mut app, rows).is_empty());
}

async fn refused_skin(data: Value) -> Vec<String> {
    let (gateway, client, _inbound) = mock_gateway::MockGateway::start().await;
    gateway.set_skin_catalog(HashMap::from([("ares".to_owned(), json!({"name":"ares"}))]));
    gateway.set_silent("config.set", true);
    let mut service = AppearanceService::new(
        TerminalColors {
            background: None,
            foreground: None,
        },
        (Polarity::Dark, PolaritySource::Config),
    );
    let refuse = async {
        let request = gateway.wait_for_request("config.set", 0).await;
        let error = json!({"jsonrpc":"2.0","id":request.id,"error":{
            "code":4001,"message":"configuration refused","data":data}});
        gateway.send_raw_text(&error.to_string()).await;
    };
    let (lines, ()) = tokio::join!(
        service.skin_command(
            &client,
            Some("ares"),
            Some(mock_gateway::SESSION_ID),
            "fixture"
        ),
        refuse
    );
    lines
}

#[tokio::test]
async fn managed_setting_uses_only_sanitized_first_lines_of_field_and_detail() {
    let lines = refused_skin(json!({"reason":"permission_denied",
        "field":"display.\u{0007}skin\nsecond-field","detail":"managed by your admin\u{0008}istrator\nsecond-detail"})).await;
    assert_eq!(
        lines,
        [
            "Hermes refused to change the skin (permission_denied).",
            "display.skin is managed by your administrator."
        ]
    );
}

#[tokio::test]
async fn plain_permission_denied_preserves_the_connection_explanation() {
    let lines = refused_skin(json!({"reason":"permission_denied"})).await;
    assert_eq!(
        lines,
        [
            "Hermes refused to change the skin (permission_denied).",
            "This connection may not change settings."
        ]
    );
}

#[test]
fn exact_plan_note_is_printed_only_for_the_first_accepted_plan() {
    let mut state = AutomationState::default();
    automation::update(
        &mut state,
        AutomationEvent::Attached {
            session_id: SESSION.into(),
        },
    );
    let mut finish = |result| {
        automation::update(
            &mut state,
            AutomationEvent::CommandFinished {
                canonical: "plan".into(),
                session_id: SESSION.into(),
                result,
            },
        )
    };
    assert!(finish(CommandResult::NotRun).is_empty());
    assert_eq!(
        finish(CommandResult::Submit),
        [AutomationEffect::Notice {
            text: PLAN_NOTE.into()
        }]
    );
    assert_eq!(PLAN_MODE_NOTE, PLAN_NOTE);
    assert!(finish(CommandResult::Submit).is_empty());
    assert!(finish(CommandResult::NotRun).is_empty());
}
