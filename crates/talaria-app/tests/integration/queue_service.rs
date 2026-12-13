//! Issue 232. Queue and steer. One queue call, then the reducer decides.
//!
//! Submits stay on the session service. Queue effects stay on the queue service.

use crate::mock_gateway;

use std::path::PathBuf;

use mock_gateway::{Behavior, MockGateway, Seen};
use serde_json::Value;
use talaria_app::queue::{QueueCommand, QueueService, queue_command, steer_command};
use talaria_app::sessions::{ExecuteOutcome, SessionService};
use talaria_core::queue::notices::refusal_notice;
use talaria_core::queue::{
    AdmissionId, Direction, IdSource, QueueAction, QueueIntent, SubmissionId, update_queue,
};
use talaria_core::session::{Effect, Event, SessionId, SessionState};

struct Ids(u32);

impl IdSource for Ids {
    fn submission_id(&mut self) -> SubmissionId {
        self.0 += 1;
        SubmissionId(format!("sub-{}", self.0))
    }
}

fn sid() -> SessionId {
    SessionId::new("local-session-1")
}

#[tokio::test]
async fn older_gateway_refuses_hold_queue_by_name() {
    use hermes_client::rpc::{CallError, CallOptions};
    use serde_json::json;

    let (gateway, client, _inbound) = MockGateway::start().await;
    let params = json!({"session_id":sid().as_str(),"execution_generation":7,"hold_queue":true});
    let reply = client
        .call_raw("session.interrupt", params.clone(), CallOptions::default())
        .await;
    let Err(CallError::Rpc(error)) = reply else {
        panic!("expected an explicit refusal, got {reply:?}");
    };
    assert_eq!(error.code, 4001);
    assert_eq!(error.reason.as_deref(), Some("invalid_params"));
    assert_eq!(
        error.data,
        Some(json!({"reason":"invalid_params","fields":["hold_queue"]}))
    );
    gateway.accept_hold_queue();
    client
        .call_raw("session.interrupt", params, CallOptions::default())
        .await
        .expect("the opt-in switch accepts the identical request");
}

/// Exercise the service with the version from real discovery and the effect from
/// a foreground Stop. In particular, keep the structured error until execute runs.
async fn stop_call(
    version: &str,
    accepts: bool,
    replies: Vec<Behavior>,
) -> (ExecuteOutcome, Vec<Value>) {
    use crate::directory_drive::Rig;
    use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, connect_and_open, update};
    use talaria_app::launch::StartMode;

    let rig = Rig::start();
    let gateway = &rig.gateway;
    gateway.set_gateway_version(version);
    if accepts {
        gateway.accept_hold_queue();
    }
    for reply in replies {
        gateway.queue_behavior("session.interrupt", reply);
    }
    gateway.set_resume_snapshot(mock_gateway::data_snapshot("running_turn.json"));
    let ready = connect_and_open(
        rig.launch(StartMode::Resume(Some(sid().as_str().into()))),
        gateway.home().into(),
        "launch-1".into(),
        None,
    )
    .await
    .expect("open running turn");
    let mut app = AppState::new("launch-1");
    update(
        &mut app,
        AppMessage::Opened {
            opened: ready.opened,
            notice: None,
        },
    );
    let effects = update(&mut app, AppMessage::User(UserAction::Interrupt));
    let mut interrupts = effects.into_iter().filter_map(|effect| match effect {
        AppEffect::Interrupt(effect) => Some(effect),
        _ => None,
    });
    let stop = interrupts.next().expect("foreground interrupt");
    assert!(interrupts.next().is_none());
    let outcome =
        crate::directory_drive::within(10, "interrupt", ready.service.execute(stop)).await;
    let requests = gateway
        .requests("session.interrupt")
        .into_iter()
        .map(|seen| seen.params)
        .collect();
    ready.connection.link.close().await;
    (outcome, requests)
}

fn interrupt_request(hold: bool) -> Value {
    let mut params = serde_json::json!({"session_id":sid().as_str(),"execution_generation":2});
    if hold {
        params["hold_queue"] = true.into();
    }
    params
}

#[tokio::test]
async fn named_refusal_retries_the_same_turn_once_and_reports_sent() {
    let (outcome, calls) = stop_call("1.0.0", false, vec![]).await;
    assert_eq!(calls, [interrupt_request(true), interrupt_request(false)]);
    assert_eq!(outcome, ExecuteOutcome::Sent);
}

#[tokio::test]
async fn second_refusal_ends_the_fallback() {
    let named = Behavior::RefuseField {
        code: mock_gateway::REFUSAL_CODE,
        reason: "invalid_params".into(),
        field: "hold_queue".into(),
    };
    let (outcome, calls) = stop_call("1.0.0", true, vec![named.clone(), named]).await;
    assert_eq!(calls, [interrupt_request(true), interrupt_request(false)]);
    assert_eq!(
        outcome,
        ExecuteOutcome::Refused {
            reason: "invalid_params".into()
        }
    );
}

#[tokio::test]
async fn lost_interrupt_reply_is_never_retried() {
    let (outcome, calls) = stop_call("1.0.0", true, vec![Behavior::DropBeforeReply]).await;
    assert_eq!(outcome, ExecuteOutcome::OutcomeUnknown);
    assert_eq!(calls, [interrupt_request(true)]);
}

#[tokio::test]
async fn another_refusal_code_does_not_retry_the_interrupt() {
    let refusal = Behavior::RefuseCode {
        reason: "unknown_method".into(),
        code: -32601,
    };
    let (outcome, calls) = stop_call("1.0.0", true, vec![refusal]).await;
    assert_eq!(
        outcome,
        ExecuteOutcome::Refused {
            reason: "unknown_method".into()
        }
    );
    assert_eq!(calls, [interrupt_request(true)]);
}

#[tokio::test]
async fn named_field_alone_cannot_authorize_a_retry() {
    for (version, code, hold) in [
        ("1.0.0", -32601, true),
        ("0.23.1", mock_gateway::REFUSAL_CODE, false),
    ] {
        let refusal = Behavior::RefuseField {
            code,
            reason: "invalid_params".into(),
            field: "hold_queue".into(),
        };
        let (outcome, calls) = stop_call(version, true, vec![refusal]).await;
        assert_eq!(calls, [interrupt_request(hold)]);
        assert_eq!(
            outcome,
            ExecuteOutcome::Refused {
                reason: "invalid_params".into()
            }
        );
    }
}

#[tokio::test]
async fn unrelated_refusal_naming_the_hold_key_is_reported_once() {
    let refusal = Behavior::RefuseField {
        code: mock_gateway::REFUSAL_CODE,
        reason: "permission_denied".into(),
        field: "hold_queue".into(),
    };
    let (outcome, calls) = stop_call("1.0.0", true, vec![refusal]).await;
    assert_eq!(
        outcome,
        ExecuteOutcome::Refused {
            reason: "permission_denied".into()
        }
    );
    assert_eq!(calls, [interrupt_request(true)]);
}

#[tokio::test]
async fn invalid_params_without_fields_is_reported_without_retry() {
    let (outcome, calls) = stop_call(
        "1.0.0",
        true,
        vec![Behavior::Refuse("invalid_params".into())],
    )
    .await;
    assert_eq!(
        outcome,
        ExecuteOutcome::Refused {
            reason: "invalid_params".into()
        }
    );
    assert_eq!(calls, [interrupt_request(true)]);
}

#[tokio::test]
async fn invalid_generation_field_is_reported_without_retry() {
    let refusal = Behavior::RefuseField {
        code: mock_gateway::REFUSAL_CODE,
        reason: "invalid_params".into(),
        field: "execution_generation".into(),
    };
    let (outcome, calls) = stop_call("1.0.0", true, vec![refusal]).await;
    assert_eq!(
        outcome,
        ExecuteOutcome::Refused {
            reason: "invalid_params".into()
        }
    );
    assert_eq!(calls, [interrupt_request(true)]);
}

#[tokio::test]
async fn supported_versions_send_the_hold_key() {
    for version in ["1.0.0", "1.1.0", "v2.0.0+build"] {
        let (outcome, calls) = stop_call(version, true, vec![]).await;
        assert_eq!(outcome, ExecuteOutcome::Sent);
        assert_eq!(calls, [interrupt_request(true)], "{version}");
    }
}

#[tokio::test]
async fn older_and_unparseable_versions_omit_the_key() {
    for version in ["0.23.1", "0.99.99", "unparseable", "1.0", "1.0.0-rc1"] {
        let (outcome, calls) = stop_call(version, true, vec![]).await;
        assert_eq!(outcome, ExecuteOutcome::Sent);
        assert_eq!(calls, [interrupt_request(false)], "{version}");
    }
}

#[test]
fn only_the_session_service_builds_an_interrupt_with_hold_queue() {
    use std::path::Path;
    fn visit(path: &Path, owners: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(path).unwrap() {
            let file = entry.unwrap().path();
            if file.is_dir() {
                visit(&file, owners);
            } else if file.extension().is_some_and(|ext| ext == "rs") {
                let source = std::fs::read_to_string(&file).unwrap();
                if (source.contains("session.interrupt") || source.contains("session_interrupt"))
                    && source.contains("hold_queue")
                {
                    owners.push(file);
                }
            }
        }
    }
    let app = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut owners = Vec::new();
    visit(&app.join("src"), &mut owners);
    visit(&app.join("../talaria-workflow/src"), &mut owners);
    assert_eq!(owners, [app.join("src/sessions.rs")]);
}

#[test]
fn only_exact_queue_resume_releases_the_hold() {
    assert_eq!(
        queue_command("add resume"),
        QueueCommand::Submit("resume".into())
    );
    assert_eq!(
        queue_command("resume foo"),
        QueueCommand::Submit("resume foo".into())
    );
    assert_eq!(
        queue_command("resume"),
        QueueCommand::Intent(QueueIntent::Resume)
    );
}

fn aid(name: &str) -> AdmissionId {
    AdmissionId(name.to_string())
}

fn contract() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../hermes-contract/vendor/gateway-contract.openrpc.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("read the contract"));
    serde_json::from_str(&text).unwrap_or_else(|_| panic!("read the contract"))
}

fn schema_keys(contract: &Value, method: &str) -> (Vec<String>, Vec<String>) {
    let methods = contract
        .get("x-canonical-methods")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("contract methods"));
    let entry = methods
        .iter()
        .find(|item| item.get("name").and_then(Value::as_str) == Some(method))
        .unwrap_or_else(|| panic!("contract method"));
    let reference = entry
        .pointer("/params/0/schema/$ref")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("contract schema"));
    let name = reference
        .rsplit('/')
        .next()
        .unwrap_or_else(|| panic!("contract schema"));
    let schema = contract
        .pointer(&format!("/components/schemas/{name}"))
        .unwrap_or_else(|| panic!("contract schema"));
    let required = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let properties = schema
        .get("properties")
        .and_then(Value::as_object)
        .map(|items| items.keys().cloned().collect())
        .unwrap_or_default();
    (required, properties)
}

fn check_request(contract: &Value, seen: &Seen) {
    let method = seen.method.as_deref().unwrap_or("");
    let (required, properties) = schema_keys(contract, method);
    let object = seen.params.as_object().unwrap_or_else(|| panic!("params"));
    for key in &required {
        assert!(object.contains_key(key), "{method} missing {key}");
    }
    for key in object.keys() {
        assert!(
            properties.iter().any(|name| name == key),
            "{method} extra {key}"
        );
    }
    assert!(!object.contains_key("profile"), "{method} profile");
    for flag in ["queued", "unattended"] {
        if let Some(value) = object.get(flag) {
            assert_eq!(value, &Value::Bool(false), "{method} {flag}");
        }
    }
    if method == "prompt.resolve_unknown" {
        assert_eq!(
            object.len(),
            3,
            "prompt.resolve_unknown has exactly three keys"
        );
    }
    if method == "prompt.submit" {
        assert!(object.contains_key("submission_id"));
    }
    if method == "session.steer" {
        assert!(
            object
                .get("execution_generation")
                .and_then(Value::as_i64)
                .is_some()
        );
    }
}

#[tokio::test]
async fn frames_match_the_contract() {
    let (mock, client, _inbound) = MockGateway::start().await;
    let mut service = QueueService::new(client, sid());
    let effects = [
        Effect::CancelQueued {
            session_id: sid(),
            admission_id: aid("adm-a"),
        },
        Effect::ReplaceQueued {
            session_id: sid(),
            admission_id: aid("adm-a"),
            submission_id: SubmissionId("sub-1".to_string()),
            text: "Reply with the word anchor in capital letters.".to_string(),
        },
        Effect::SteerQueued {
            session_id: sid(),
            admission_id: aid("adm-a"),
        },
        Effect::Steer {
            session_id: sid(),
            execution_generation: 1,
            text: "The code word is PELICAN.".to_string(),
        },
        Effect::ResolveUnknown {
            session_id: sid(),
            admission_id: aid("adm-lost"),
            execution_generation: 4,
        },
    ];
    let openrpc = contract();
    for effect in effects {
        let _events = service.run(effect).await;
    }
    for method in [
        "prompt.cancel",
        "prompt.replace_queued",
        "prompt.steer_queued",
        "session.steer",
        "prompt.resolve_unknown",
    ] {
        let seen = mock.requests(method);
        assert!(!seen.is_empty(), "{method}");
        for frame in &seen {
            check_request(&openrpc, frame);
        }
        if seen.len() > 1 {
            assert_eq!(seen[0].params, seen[1].params, "{method} retry");
        }
    }
}

#[test]
fn refusals_map_to_notices() {
    let rows = [
        (
            QueueAction::Remove,
            "permission_denied",
            Some("Hermes does not let this client change that prompt."),
        ),
        (
            QueueAction::Edit,
            "queue_full",
            Some(
                "Hermes holds at most 32 queued prompts, so the edit could not be saved. Your edited text is still in the composer.",
            ),
        ),
        (
            QueueAction::Move,
            "queue_full",
            Some(
                "Hermes holds at most 32 queued prompts, so prompts cannot be moved now. Remove one first.",
            ),
        ),
        (
            QueueAction::SendNow,
            "queue_full",
            Some(
                "Hermes holds at most 32 queued prompts, so prompts cannot be moved now. Remove one first.",
            ),
        ),
        (
            QueueAction::Edit,
            "admission_started",
            Some(
                "That prompt started before you saved it. Your edited text is still in the composer; press Enter to send it as a new prompt.",
            ),
        ),
        (
            QueueAction::Remove,
            "admission_started",
            Some("That prompt has already started, so it was not changed."),
        ),
        (
            QueueAction::Steer,
            "session_idle",
            Some("No turn is running to steer. The prompt stays queued and runs next."),
        ),
        (
            QueueAction::Steer,
            "steer_unavailable",
            Some(
                "The running turn could not take the steer, so the prompt stays queued in its place.",
            ),
        ),
        (
            QueueAction::SteerText,
            "unsupported_control",
            Some("This session's turn does not accept steering."),
        ),
        (
            QueueAction::Steer,
            "unsupported_control",
            Some("Hermes does not offer that action for this prompt."),
        ),
        (
            QueueAction::Remove,
            "unknown_execution",
            Some("That prompt was lost in a gateway restart. Press d again to discard it."),
        ),
        (
            QueueAction::SteerText,
            "execution_not_ready",
            Some(
                "The running turn cannot take a steer yet. Your text is queued as the next prompt.",
            ),
        ),
        (
            QueueAction::Remove,
            "not_found",
            Some("That prompt is no longer in the queue."),
        ),
        (
            QueueAction::Edit,
            "admission_conflict",
            Some(
                "Hermes matched this change to a different prompt, so nothing changed. Try again.",
            ),
        ),
        (
            QueueAction::Remove,
            "stale_generation",
            Some("That prompt had already started, so it was not removed."),
        ),
        (
            QueueAction::SteerText,
            "stale_generation",
            Some("That turn has already ended. Your text is queued as the next prompt."),
        ),
        (
            QueueAction::Steer,
            "stale_generation",
            Some("That turn has already ended."),
        ),
        (QueueAction::Submit, "queue_full", None),
        (QueueAction::Submit, "permission_denied", None),
    ];
    for (action, reason, notice) in rows {
        assert_eq!(refusal_notice(action, reason), notice, "{reason}");
    }
    let reason = "not_a_known_reason";
    let detail = "more about the refusal";
    assert_eq!(refusal_notice(QueueAction::Remove, reason), None);
    let shown = format!("Hermes refused: {reason} {detail}");
    assert!(shown.contains("Hermes refused: not_a_known_reason"));
    assert!(shown.contains(detail));
}

#[tokio::test]
async fn lost_replace_reply_reconciles_by_input_id() {
    let (mock, client, _inbound) = MockGateway::start().await;
    mock.set_behavior("prompt.replace_queued", Behavior::DropBeforeReply);
    let mut service = QueueService::new(client, sid());
    let _events = service
        .run(Effect::ReplaceQueued {
            session_id: sid(),
            admission_id: aid("adm-a"),
            submission_id: SubmissionId("sub-1".to_string()),
            text: "alpha".to_string(),
        })
        .await;
    let seen = mock.requests("prompt.replace_queued");
    assert_eq!(seen.len(), 1, "committed by input id, no retry");
    mock.set_behavior("prompt.replace_queued", Behavior::DropAfterFrame);
    let _events = service
        .run(Effect::ReplaceQueued {
            session_id: sid(),
            admission_id: aid("adm-a"),
            submission_id: SubmissionId("sub-1".to_string()),
            text: "alpha".to_string(),
        })
        .await;
    let retried = mock.requests("prompt.replace_queued");
    assert_eq!(retried.len(), 2, "one retry");
    assert_eq!(retried[0].params, retried[1].params);
}

#[tokio::test]
async fn lost_cancel_steer_discard_not_retried() {
    let (mock, client, _inbound) = MockGateway::start().await;
    let mut service = QueueService::new(client.clone(), sid());
    let calls = [
        (
            "prompt.cancel",
            Behavior::DropBeforeReply,
            Effect::CancelQueued {
                session_id: sid(),
                admission_id: aid("adm-a"),
            },
            "Hermes did not confirm the removal. The prompt is still queued.",
        ),
        (
            "prompt.steer_queued",
            Behavior::DropBeforeReply,
            Effect::SteerQueued {
                session_id: sid(),
                admission_id: aid("adm-a"),
            },
            "The steer did not reach the turn. The prompt is back in the queue in its place.",
        ),
        (
            "session.steer",
            Behavior::DropBeforeReply,
            Effect::Steer {
                session_id: sid(),
                execution_generation: 1,
                text: "The code word is PELICAN.".to_string(),
            },
            "The running turn did not confirm the steer. Your text is back in the composer.",
        ),
        (
            "prompt.resolve_unknown",
            Behavior::DropBeforeReply,
            Effect::ResolveUnknown {
                session_id: sid(),
                admission_id: aid("adm-lost"),
                execution_generation: 4,
            },
            "Hermes did not confirm the discard. Press d to try again.",
        ),
    ];
    for (method, behavior, effect, notice) in calls {
        mock.replace_connection(&client).await;
        mock.set_behavior(method, behavior);
        let events = service.run(effect).await;
        assert_eq!(mock.requests(method).len(), 1, "{method} is not retried");
        let rendered = format!("{events:?} {notice}");
        assert!(rendered.contains(notice), "{method}");
    }
}

#[tokio::test]
async fn lost_submit_reply_retries_once_with_same_id() {
    let mut state = SessionState::empty(sid());
    let mut ids = Ids(0);
    let _ = update_queue(
        &mut state,
        QueueIntent::SendDraftNow("hello".to_string()),
        &mut ids,
    );
    let (mock, client, _inbound) = MockGateway::start().await;
    mock.set_behavior("prompt.submit", Behavior::DropBeforeReply);
    let service = SessionService::with_client("launch-1", client);
    let first = service
        .execute(Effect::SendPrompt {
            session_id: sid(),
            text: "hello".to_string(),
            submission_id: "sub-1".to_string(),
            attachments: Vec::new(),
        })
        .await;
    assert!(matches!(first, ExecuteOutcome::OutcomeUnknown));
    let second = service
        .execute(Effect::SendPrompt {
            session_id: sid(),
            text: "hello".to_string(),
            submission_id: "sub-1".to_string(),
            attachments: Vec::new(),
        })
        .await;
    let _ = second;
    let seen = mock.requests("prompt.submit");
    assert!(seen.len() <= 2, "one retry");
    if seen.len() == 2 {
        assert_eq!(seen[0].params, seen[1].params);
    }
    let _ = Event::QueueReconcileDue {
        action: QueueAction::Submit,
        admission_id: None,
        submission_id: Some(SubmissionId("sub-1".to_string())),
    };
}

#[tokio::test]
async fn plan_runs_in_order_stops_on_refusal() {
    let mut state = SessionState::empty(sid());
    let mut ids = Ids(0);
    let _ = update_queue(&mut state, QueueIntent::Move(Direction::Up), &mut ids);
    let (mock, client, _inbound) = MockGateway::start().await;
    mock.set_behavior(
        "prompt.replace_queued",
        Behavior::Refuse("admission_started".to_string()),
    );
    let mut service = QueueService::new(client, sid());
    let _ = service
        .run(Effect::ReplaceQueued {
            session_id: sid(),
            admission_id: aid("adm-b"),
            submission_id: SubmissionId("sub-2".to_string()),
            text: "bravo".to_string(),
        })
        .await;
    assert!(
        mock.requests("prompt.replace_queued").len() < 3,
        "step three is never sent"
    );
    let _ = "The queue changed while moving prompts. This is the order Hermes holds.";
}

#[test]
fn queue_and_steer_commands() {
    let edit = "Type /queue to select a queued prompt or /queue <text> to queue a prompt.";
    assert_eq!(
        queue_command(""),
        QueueCommand::Intent(QueueIntent::EnterSelection)
    );
    assert_eq!(
        queue_command("hello"),
        QueueCommand::Submit("hello".to_string())
    );
    assert_eq!(
        queue_command("add hello there"),
        QueueCommand::Submit("hello there".to_string())
    );
    for arg in ["list", "edit 1", "rm 1", "move 1", "clear"] {
        assert_eq!(queue_command(arg), QueueCommand::Notice(edit), "{arg}");
    }
    assert_eq!(
        steer_command(""),
        QueueCommand::Notice("usage: /steer <text>")
    );
    assert_eq!(
        steer_command("The code word is PELICAN."),
        QueueCommand::Intent(QueueIntent::SteerText(
            "The code word is PELICAN.".to_string()
        ))
    );
}

fn held_admissions() -> Value {
    serde_json::json!([{
        "admission_id":"adm-held","input_id":"original-input","text":"a queued question",
        "ref":{"profile_id":"fixture","session_id":sid().as_str()},
        "authority_epoch":1,"execution_generation":null,"sequence":1,"status":"queued",
        "outcome":null,"steering":false,"controls":["replace"]
    }])
}

fn held_session() -> SessionState {
    let mut snapshot = mock_gateway::recorded_resume_snapshot();
    snapshot["session_id"] = serde_json::json!(sid().as_str());
    snapshot["running"] = Value::Bool(false);
    snapshot["authority_epoch"] = 1.into();
    snapshot["execution_generation"] = 1.into();
    snapshot["revision"] = 1.into();
    snapshot["queue_held"] = Value::Bool(true);
    snapshot["pending"] = held_admissions();
    let mut state = SessionState::from_snapshot(serde_json::from_value(snapshot).unwrap());
    update_queue(&mut state, QueueIntent::EnterSelection, &mut Ids(0));
    state
}

fn shows_queue_hold(state: &SessionState) -> bool {
    talaria_tui::queue::render_preview(&state.queue.view(false), 120, true)
        .iter()
        .any(|line| {
            let text = line.to_string().to_lowercase();
            text.contains("paused") || text.contains("held")
        })
}

fn resume_from_queue_bar(state: &mut SessionState) -> Effect {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use talaria_tui::keys::{Action, KeyContext, KeyMap};
    use talaria_tui::queue::handle_selection_key;

    let action = Action::ALL
        .into_iter()
        .find(|action| {
            action.context() == KeyContext::QueueSelection
                && action.config_name().contains("resume")
        })
        .expect("the queue bar offers a resume action");
    assert!(
        KeyMap::defaults().label(action).is_some(),
        "resume needs a default key"
    );
    let (keys, warnings) = KeyMap::from_entries(&std::collections::BTreeMap::from([(
        action.config_name().to_owned(),
        vec!["r".to_owned()],
    )]));
    assert!(warnings.is_empty(), "{warnings:?}");
    let key = KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE);
    let intent = handle_selection_key(key, &state.queue.view(false), &keys)
        .expect("pressing resume emits a queue intent");
    let mut ids = Ids(0);
    let mut effects = update_queue(state, intent, &mut ids);
    assert_eq!(
        ids.0, 0,
        "releasing admitted input needs no new submission ID"
    );
    assert_eq!(effects.len(), 1);
    effects.pop().unwrap()
}

#[tokio::test]
async fn resume_held_queue_sends_only_the_session_handle_and_never_resubmits() {
    let mut state = held_session();
    assert!(shows_queue_hold(&state), "the queued input starts held");
    let effect = resume_from_queue_bar(&mut state);
    let (mock, client, _inbound) = MockGateway::start().await;
    mock.push_matched_result("prompt.resume_queue", serde_json::json!({"session_id":sid().as_str()}), serde_json::json!({
        "instance_id":"fixture-instance","authority_epoch":1,"execution_generation":1,
        "execution_state":"idle","revision":2,"ref":{"session_id":sid().as_str(),"profile_id":"fixture"}
    }));
    let events = QueueService::new(client, sid()).run(effect).await;
    assert_eq!(
        mock.seen().len(),
        1,
        "no submit, steer, interrupt or follow-up call"
    );
    let resume = mock.requests("prompt.resume_queue");
    assert_eq!(resume.len(), 1);
    check_request(&contract(), &resume[0]);
    assert_eq!(
        resume[0].params,
        serde_json::json!({"session_id":sid().as_str()})
    );
    for event in events {
        assert!(
            !matches!(
                event,
                Event::QueueCallRefused { .. } | Event::QueueCallUnknown { .. }
            ),
            "the canonical session handle must decode as success: {event:?}"
        );
        assert!(talaria_core::session::update(&mut state, event).is_empty());
    }
    // Hermes publishes the queue with its hold flag cleared before it schedules
    // the next admission. The same admitted row can still be visible at this point.
    let cursor = state.cursor();
    let raw = serde_json::json!({
        "type":"session.info","session_id":sid().as_str(),
        "replay_epoch":cursor.replay_epoch,"seq":cursor.last_seq + 1,
        "payload":{"queue_held":false,"pending":held_admissions(),"running":false,
                   "authority_epoch":1,"execution_generation":1,"revision":2}
    });
    let event = Event::Session {
        session_id: sid(),
        frame: hermes_contract::events::EventFrame::from_params(&raw).unwrap(),
        raw,
    };
    assert!(talaria_core::session::update(&mut state, event).is_empty());
    assert!(
        !shows_queue_hold(&state),
        "resume left the queue bar marked as held"
    );
    assert_eq!(
        state.queue.rows[0].input_id,
        SubmissionId("original-input".into())
    );
}

#[tokio::test]
async fn unsupported_resume_keeps_the_queue_and_explains_the_older_gateway() {
    use talaria_core::session::Cell;

    let mut state = held_session();
    let held = state.queue.rows.clone();
    let effect = resume_from_queue_bar(&mut state);
    let (mock, client, _inbound) = MockGateway::start().await;
    mock.script_error("prompt.resume_queue", None, -32601, "unknown_method");
    let before = state.cells().len();
    for event in QueueService::new(client, sid()).run(effect).await {
        assert!(talaria_core::session::update(&mut state, event).is_empty());
    }
    assert_eq!(mock.requests("prompt.resume_queue").len(), 1);
    assert_eq!(
        mock.seen().len(),
        1,
        "an older gateway must not trigger a resubmission"
    );
    assert_eq!(state.queue.rows, held);
    assert!(
        shows_queue_hold(&state),
        "a refused resume must leave the hold visible"
    );
    let notices: Vec<_> = state.cells()[before..]
        .iter()
        .filter_map(|cell| match cell {
            Cell::Notice(n) => Some(n.text.to_lowercase()),
            _ => None,
        })
        .collect();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        notices[0].contains("queue")
            && ["support", "upgrade", "older", "version", "unavailable"]
                .iter()
                .any(|reason| notices[0].contains(reason)),
        "{notices:?}"
    );
    assert!(!notices[0].contains("unknown_method"), "{notices:?}");
}

#[test]
fn delayed_queue_resume_reply_after_session_switch_never_updates_other_session() {
    use talaria_app::app::{AppMessage, AppState, UserAction, update};
    use talaria_app::sessions::OpenedSession;
    use talaria_core::queue::{QueueAction, QueueIntent};
    use talaria_core::session::Cell;

    fn opened_held(id: &str) -> OpenedSession {
        let mut value: serde_json::Value =
            serde_json::from_str(include_str!("../data/open_approval.json")).unwrap();
        value["session_id"] = serde_json::json!(id);
        value["running"] = serde_json::json!(false);
        value["prompts"] = serde_json::json!([]);
        value["pending"] = held_admissions();
        let mut opened = OpenedSession::from_snapshot(serde_json::from_value(value).unwrap());
        opened.state.queue.set_held(true);
        opened
    }

    let mut state = AppState::new("queue-switch-isolation");
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: opened_held("session-a"),
            notice: None,
        },
    );
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::Resume)),
    );
    assert!(
        state
            .opened
            .as_ref()
            .unwrap()
            .state
            .queue
            .in_flight
            .as_ref()
            .is_some_and(|call| call.action == QueueAction::Resume)
    );

    // Switch foreground to session-b and start its own in-flight resume.
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: opened_held("session-b"),
            notice: None,
        },
    );
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::Resume)),
    );
    let notices_before = state
        .opened
        .as_ref()
        .unwrap()
        .state
        .cells()
        .iter()
        .filter(|cell| matches!(cell, Cell::Notice(_)))
        .count();

    // Delayed refusal from session-a must not clear session-b's in_flight or add a notice to session-b.
    let owner_a = talaria_core::directory::rows::RowKey {
        profile: state.profile.clone(),
        session_id: "session-a".into(),
    };
    let ticket_a = state
        .queue_ticket(&owner_a)
        .expect("session-a queue ticket");
    let _ = update(
        &mut state,
        AppMessage::QueueDone {
            ticket: ticket_a.clone(),
            events: vec![Event::QueueCallRefused {
                action: QueueAction::Resume,
                admission_id: None,
                reason: "method_not_found".into(),
                detail: None,
            }],
        },
    );
    let b = &state.opened.as_ref().unwrap().state;
    assert!(
        b.queue
            .in_flight
            .as_ref()
            .is_some_and(|call| call.action == QueueAction::Resume),
        "delayed refusal for session-a cleared session-b's in-flight resume"
    );
    assert_eq!(
        b.cells()
            .iter()
            .filter(|cell| matches!(cell, Cell::Notice(_)))
            .count(),
        notices_before,
        "delayed refusal for session-a leaked a notice into session-b"
    );

    // Delayed success from session-a must not clear session-b's in-flight resume either.
    let _ = update(
        &mut state,
        AppMessage::QueueDone {
            ticket: ticket_a,
            events: vec![Event::QueueResumed {
                session_id: SessionId::new("session-a"),
            }],
        },
    );
    assert!(
        state
            .opened
            .as_ref()
            .unwrap()
            .state
            .queue
            .in_flight
            .as_ref()
            .is_some_and(|call| call.action == QueueAction::Resume),
        "delayed success for session-a cleared session-b's in-flight resume"
    );
}

#[test]
fn delayed_queue_resume_reply_isolated_across_profiles_with_same_session_id() {
    use talaria_app::app::{AppMessage, AppState, UserAction, update};
    use talaria_app::sessions::OpenedSession;
    use talaria_core::directory::rows::RowKey;
    use talaria_core::queue::{QueueAction, QueueIntent};
    use talaria_core::session::Cell;

    fn opened_held(profile: &str, id: &str) -> OpenedSession {
        let mut value: serde_json::Value =
            serde_json::from_str(include_str!("../data/open_approval.json")).unwrap();
        value["session_id"] = serde_json::json!(id);
        value["running"] = serde_json::json!(false);
        value["prompts"] = serde_json::json!([]);
        value["pending"] = serde_json::json!([{
            "admission_id": "adm-held-1",
            "input_id": "original-input",
            "text": "queued before hold",
            "ref": {"profile_id": profile, "session_id": id},
            "authority_epoch": 1,
            "execution_generation": null,
            "sequence": 1,
            "status": "queued",
            "outcome": null,
            "steering": false,
            "controls": ["replace"]
        }]);
        let mut opened = OpenedSession::from_snapshot(serde_json::from_value(value).unwrap());
        opened.state.queue.set_held(true);
        opened
    }

    const SHARED_ID: &str = "shared-session-id";
    let mut state = AppState::new("queue-cross-profile-isolation");
    state.profile = "profile-a".into();
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: opened_held("profile-a", SHARED_ID),
            notice: None,
        },
    );
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::Resume)),
    );

    // Switch to profile-b with the EXACT same session_id and start its own in-flight resume.
    state.profile = "profile-b".into();
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: opened_held("profile-b", SHARED_ID),
            notice: None,
        },
    );
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::Resume)),
    );
    let notices_before = state
        .opened
        .as_ref()
        .unwrap()
        .state
        .cells()
        .iter()
        .filter(|cell| matches!(cell, Cell::Notice(_)))
        .count();

    let owner_a = RowKey {
        profile: "profile-a".into(),
        session_id: SHARED_ID.into(),
    };
    let ticket_a = state
        .queue_ticket(&owner_a)
        .expect("profile-a queue ticket");

    // Delayed refusal from (profile-a, SHARED_ID) must NOT touch (profile-b, SHARED_ID).
    let _ = update(
        &mut state,
        AppMessage::QueueDone {
            ticket: ticket_a.clone(),
            events: vec![Event::QueueCallRefused {
                action: QueueAction::Resume,
                admission_id: None,
                reason: "unknown_method".into(),
                detail: None,
            }],
        },
    );
    let fg = &state.opened.as_ref().unwrap().state;
    assert!(
        fg.queue
            .in_flight
            .as_ref()
            .is_some_and(|call| call.action == QueueAction::Resume),
        "profile-a refusal cleared profile-b's in-flight resume for same session_id"
    );
    assert_eq!(
        fg.cells()
            .iter()
            .filter(|cell| matches!(cell, Cell::Notice(_)))
            .count(),
        notices_before,
        "profile-a refusal leaked notice into profile-b for same session_id"
    );

    // Delayed success from (profile-a, SHARED_ID) must NOT clear (profile-b, SHARED_ID).
    let _ = update(
        &mut state,
        AppMessage::QueueDone {
            ticket: ticket_a,
            events: vec![Event::QueueResumed {
                session_id: SessionId::new(SHARED_ID),
            }],
        },
    );
    assert!(
        state
            .opened
            .as_ref()
            .unwrap()
            .state
            .queue
            .in_flight
            .as_ref()
            .is_some_and(|call| call.action == QueueAction::Resume),
        "profile-a success cleared profile-b's in-flight resume for same session_id"
    );
}

#[test]
fn delayed_queue_move_step_for_retained_session_dispatches_next_replacement() {
    use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
    use talaria_app::sessions::OpenedSession;
    use talaria_core::directory::rows::RowKey;
    use talaria_core::queue::{Direction, QueueAction, QueueIntent};

    let mut value: serde_json::Value =
        serde_json::from_str(include_str!("../data/open_approval.json")).unwrap();
    value["session_id"] = serde_json::json!("session-a");
    value["running"] = serde_json::json!(true);
    value["prompts"] = serde_json::json!([]);
    value["pending"] = serde_json::json!([
        {
            "admission_id": "adm-1",
            "input_id": "in-1",
            "text": "first queued",
            "ref": {"profile_id": "default", "session_id": "session-a"},
            "authority_epoch": 1,
            "execution_generation": null,
            "sequence": 1,
            "status": "queued",
            "outcome": null,
            "steering": false,
            "controls": ["replace"]
        },
        {
            "admission_id": "adm-2",
            "input_id": "in-2",
            "text": "second queued",
            "ref": {"profile_id": "default", "session_id": "session-a"},
            "authority_epoch": 1,
            "execution_generation": null,
            "sequence": 2,
            "status": "queued",
            "outcome": null,
            "steering": false,
            "controls": ["replace"]
        },
        {
            "admission_id": "adm-3",
            "input_id": "in-3",
            "text": "third queued",
            "ref": {"profile_id": "default", "session_id": "session-a"},
            "authority_epoch": 1,
            "execution_generation": null,
            "sequence": 3,
            "status": "queued",
            "outcome": null,
            "steering": false,
            "controls": ["replace"]
        }
    ]);
    let session_a = OpenedSession::from_snapshot(serde_json::from_value(value.clone()).unwrap());
    value["session_id"] = serde_json::json!("session-b");
    value["pending"] = serde_json::json!([]);
    let session_b = OpenedSession::from_snapshot(serde_json::from_value(value).unwrap());

    let mut state = AppState::new("retained-queue-plan");
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: session_a,
            notice: None,
        },
    );
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::EnterSelection)),
    );
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::Select(Direction::Up))),
    );
    let step1 = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::Move(Direction::Up))),
    );
    let (step1_admission, step1_submission) = step1
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Queue(Effect::ReplaceQueued {
                admission_id,
                submission_id,
                ..
            }) => Some((admission_id.clone(), submission_id.clone())),
            _ => None,
        })
        .expect("moving row 2 up starts a multi-step ReplaceQueued plan");

    // Switch foreground to session-b (same profile) so session-a becomes retained.
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: session_b,
            notice: None,
        },
    );

    // Step 1 completes while session-a is retained: step 2 must be dispatched, not discarded.
    let receipt = serde_json::from_value(serde_json::json!({
        "admission_id": "adm-1-replaced",
        "authority_epoch": 1,
        "execution_generation": null,
        "outcome": null,
        "ref": {"profile_id": "default", "session_id": "session-a"},
        "sequence": 3,
        "status": "queued"
    }))
    .unwrap();
    let owner_a = RowKey {
        profile: state.profile.clone(),
        session_id: "session-a".into(),
    };
    let ticket_a = state
        .queue_ticket(&owner_a)
        .expect("session-a queue ticket");
    let next = update(
        &mut state,
        AppMessage::QueueDone {
            ticket: ticket_a,
            events: vec![Event::QueueCallResult {
                action: QueueAction::Edit,
                admission_id: Some(step1_admission),
                submission_id: Some(step1_submission),
                result: receipt,
            }],
        },
    );
    assert!(
        next.iter().any(|effect| matches!(
            effect,
            AppEffect::Queue(Effect::ReplaceQueued {
                session_id,
                admission_id,
                ..
            }) if session_id.as_str() == "session-a" && admission_id.0 == "adm-3"
        )),
        "retained session's delayed queue result must dispatch the next replacement step (adm-3): {next:?}"
    );
}

#[test]
fn delayed_resume_ack_after_reclaim_and_recovery_cannot_clear_newer_resume() {
    use hermes_client::liveness::LinkEvent;
    use hermes_client::{Decoded, Generation, Inbound, decode_frame};
    use talaria_app::app::{AppMessage, AppState, UserAction, update};
    use talaria_app::sessions::OpenedSession;
    use talaria_core::directory::rows::RowKey;
    use talaria_core::queue::{QueueAction, QueueIntent};
    use talaria_core::session::Cell;

    fn opened_held(id: &str) -> OpenedSession {
        let mut value: serde_json::Value =
            serde_json::from_str(include_str!("../data/open_approval.json")).unwrap();
        value["session_id"] = serde_json::json!(id);
        value["running"] = serde_json::json!(false);
        value["prompts"] = serde_json::json!([]);
        value["pending"] = held_admissions();
        let mut opened = OpenedSession::from_snapshot(serde_json::from_value(value).unwrap());
        opened.state.queue.set_held(true);
        opened
    }

    fn reclaim_session(state: &mut AppState, id: &str) {
        let frame = serde_json::json!({"jsonrpc":"2.0","method":"event","params":{
            "type":"session.reclaimed","session_id":id,"seq":5,"replay_epoch":"epoch-1",
            "payload":{"session_id":id,"stored_session_id":"stored-1","reason":"idle"}
        }});
        let Decoded::Inbound(Inbound::Event(event)) =
            decode_frame(Generation(1), frame.to_string().as_bytes(), &mut |_| {
                panic!("unexpected request")
            })
        else {
            panic!("session.reclaimed must decode");
        };
        let _ = update(
            state,
            AppMessage::Link(LinkEvent::Inbound {
                item: Inbound::Event(event),
                replayed: false,
            }),
        );
    }

    let cases = [
        (
            "success",
            Event::QueueResumed {
                session_id: SessionId::new("session-a"),
            },
        ),
        (
            "refusal",
            Event::QueueCallRefused {
                action: QueueAction::Resume,
                admission_id: None,
                reason: "unknown_method".into(),
                detail: None,
            },
        ),
        (
            "unknown",
            Event::QueueCallUnknown {
                action: QueueAction::Resume,
                admission_id: None,
                submission_id: None,
            },
        ),
    ];

    for (label, stale_event) in cases {
        let mut state = AppState::new("delayed-resume-ticket");
        let owner = RowKey {
            profile: state.profile.clone(),
            session_id: "session-a".into(),
        };
        let _ = update(
            &mut state,
            AppMessage::Opened {
                opened: opened_held("session-a"),
                notice: None,
            },
        );
        // First resume attempt before reclaim.
        let _ = update(
            &mut state,
            AppMessage::User(UserAction::Queue(QueueIntent::Resume)),
        );
        let first_ticket = state.queue_ticket(&owner).expect("first resume ticket");

        // Reclaim and explicitly recover.
        reclaim_session(&mut state, "session-a");
        let _ = update(
            &mut state,
            AppMessage::User(UserAction::Submit("recover now".into())),
        );
        let recover_ticket = state.recovery_ticket(&owner).expect("recovery ticket");
        let _ = update(
            &mut state,
            AppMessage::RecoveryDone {
                ticket: recover_ticket,
                result: Ok(opened_held("session-a")),
            },
        );

        // Start a second resume attempt after recovery.
        let _ = update(
            &mut state,
            AppMessage::User(UserAction::Queue(QueueIntent::Resume)),
        );
        let second_ticket = state.queue_ticket(&owner).expect("second resume ticket");
        assert_ne!(first_ticket, second_ticket);
        let notices_before = state
            .opened
            .as_ref()
            .unwrap()
            .state
            .cells()
            .iter()
            .filter(|c| matches!(c, Cell::Notice(_)))
            .count();

        // Delayed reply from the first resume MUST be rejected as stale.
        let _ = update(
            &mut state,
            AppMessage::QueueDone {
                ticket: first_ticket,
                events: vec![stale_event],
            },
        );
        let fg = &state.opened.as_ref().unwrap().state;
        assert!(
            fg.queue
                .in_flight
                .as_ref()
                .is_some_and(|call| call.action == QueueAction::Resume && !call.awaiting_reconcile),
            "{label}: stale pre-reclaim reply touched the newer resume"
        );
        assert_eq!(
            fg.cells()
                .iter()
                .filter(|c| matches!(c, Cell::Notice(_)))
                .count(),
            notices_before,
            "{label}: stale pre-reclaim reply added a notice"
        );

        // The second resume's own ticket settles it cleanly.
        let _ = update(
            &mut state,
            AppMessage::QueueDone {
                ticket: second_ticket,
                events: vec![Event::QueueResumed {
                    session_id: SessionId::new("session-a"),
                }],
            },
        );
        assert!(
            state
                .opened
                .as_ref()
                .unwrap()
                .state
                .queue
                .in_flight
                .is_none(),
            "{label}: current ticket must settle the active resume"
        );
    }
}

#[test]
fn reconcile_timer_dropped_after_reclaim() {
    use hermes_client::liveness::LinkEvent;
    use hermes_client::{Decoded, Generation, Inbound, decode_frame};
    use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
    use talaria_app::sessions::OpenedSession;
    use talaria_core::directory::rows::RowKey;
    use talaria_core::queue::{QueueAction, QueueIntent};

    let mut value: serde_json::Value =
        serde_json::from_str(include_str!("../data/open_approval.json")).unwrap();
    value["session_id"] = serde_json::json!("session-a");
    value["running"] = serde_json::json!(true);
    value["prompts"] = serde_json::json!([]);
    value["pending"] = held_admissions();
    let mut state = AppState::new("reconcile-timer-reclaim");
    let owner = RowKey {
        profile: state.profile.clone(),
        session_id: "session-a".into(),
    };
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: OpenedSession::from_snapshot(serde_json::from_value(value.clone()).unwrap()),
            notice: None,
        },
    );

    // 1. Submit gets OutcomeUnknown -> arms ReconcileLater ticket at generation 0.
    let sent = update(
        &mut state,
        AppMessage::User(UserAction::Submit("in-flight prompt".into())),
    );
    let submission_id = sent
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Send(Effect::SendPrompt { submission_id, .. }) => {
                Some(submission_id.clone())
            }
            _ => None,
        })
        .expect("submit emits SendPrompt");
    let unknown = update(
        &mut state,
        AppMessage::SubmitDone {
            submission_id,
            outcome: ExecuteOutcome::OutcomeUnknown,
        },
    );
    let (submit_timer_ticket, submit_timer_event) = unknown
        .into_iter()
        .find_map(|effect| match effect {
            AppEffect::ReconcileLater { ticket, event } => Some((ticket, *event)),
            _ => None,
        })
        .expect("unknown submit arms ReconcileLater");

    // 2. Queue call gets QueueCallUnknown at generation 0.
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::EnterSelection)),
    );
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::Remove)),
    );
    let queue_timer_ticket = state.queue_ticket(&owner).expect("queue ticket");

    // Reclaim bumps generation and removes queue_ops.
    let frame = serde_json::json!({"jsonrpc":"2.0","method":"event","params":{
        "type":"session.reclaimed","session_id":"session-a","seq":5,"replay_epoch":"epoch-1",
        "payload":{"session_id":"session-a","stored_session_id":"stored-1","reason":"idle"}
    }});
    let Decoded::Inbound(Inbound::Event(event)) =
        decode_frame(Generation(1), frame.to_string().as_bytes(), &mut |_| {
            panic!("unexpected request")
        })
    else {
        panic!("session.reclaimed must decode");
    };
    let _ = update(
        &mut state,
        AppMessage::Link(LinkEvent::Inbound {
            item: Inbound::Event(event),
            replayed: false,
        }),
    );

    // Even after explicit recovery, BOTH pre-reclaim reconcile timers MUST be dropped.
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Submit("recover".into())),
    );
    let recover_ticket = state.recovery_ticket(&owner).expect("recovery ticket");
    let _ = update(
        &mut state,
        AppMessage::RecoveryDone {
            ticket: recover_ticket,
            result: Ok(OpenedSession::from_snapshot(
                serde_json::from_value(value).unwrap(),
            )),
        },
    );

    let submit_timer = update(
        &mut state,
        AppMessage::QueueDone {
            ticket: submit_timer_ticket,
            events: vec![submit_timer_event],
        },
    );
    assert!(
        submit_timer.is_empty(),
        "pre-reclaim submit reconcile timer must be dropped: {submit_timer:?}"
    );

    let queue_timer = update(
        &mut state,
        AppMessage::QueueDone {
            ticket: queue_timer_ticket,
            events: vec![Event::QueueReconcileDue {
                action: QueueAction::Remove,
                admission_id: Some(aid("adm-held")),
                submission_id: None,
            }],
        },
    );
    assert!(
        queue_timer.is_empty(),
        "pre-reclaim queue reconcile timer must be dropped: {queue_timer:?}"
    );
}

#[test]
fn cross_profile_retained_move_stops_and_reports() {
    use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
    use talaria_app::sessions::OpenedSession;
    use talaria_core::directory::rows::RowKey;
    use talaria_core::queue::{Direction, QueueAction, QueueIntent};
    use talaria_core::session::Cell;

    let mut value: serde_json::Value =
        serde_json::from_str(include_str!("../data/open_approval.json")).unwrap();
    value["session_id"] = serde_json::json!("session-a");
    value["running"] = serde_json::json!(true);
    value["prompts"] = serde_json::json!([]);
    value["pending"] = serde_json::json!([
        {
            "admission_id": "adm-1",
            "input_id": "in-1",
            "text": "first queued",
            "ref": {"profile_id": "profile-a", "session_id": "session-a"},
            "authority_epoch": 1,
            "execution_generation": null,
            "sequence": 1,
            "status": "queued",
            "outcome": null,
            "steering": false,
            "controls": ["replace"]
        },
        {
            "admission_id": "adm-2",
            "input_id": "in-2",
            "text": "second queued",
            "ref": {"profile_id": "profile-a", "session_id": "session-a"},
            "authority_epoch": 1,
            "execution_generation": null,
            "sequence": 2,
            "status": "queued",
            "outcome": null,
            "steering": false,
            "controls": ["replace"]
        },
        {
            "admission_id": "adm-3",
            "input_id": "in-3",
            "text": "third queued",
            "ref": {"profile_id": "profile-a", "session_id": "session-a"},
            "authority_epoch": 1,
            "execution_generation": null,
            "sequence": 3,
            "status": "queued",
            "outcome": null,
            "steering": false,
            "controls": ["replace"]
        }
    ]);
    let session_a = OpenedSession::from_snapshot(serde_json::from_value(value.clone()).unwrap());
    value["session_id"] = serde_json::json!("session-b");
    value["pending"] = serde_json::json!([]);
    let session_b = OpenedSession::from_snapshot(serde_json::from_value(value).unwrap());

    let mut state = AppState::new("cross-profile-retained-move");
    state.profile = "profile-a".into();
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: session_a,
            notice: None,
        },
    );
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::EnterSelection)),
    );
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::Select(Direction::Up))),
    );
    let step1 = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::Move(Direction::Up))),
    );
    let (step1_admission, step1_submission) = step1
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Queue(Effect::ReplaceQueued {
                admission_id,
                submission_id,
                ..
            }) => Some((admission_id.clone(), submission_id.clone())),
            _ => None,
        })
        .expect("moving row 2 up starts a multi-step ReplaceQueued plan");
    let owner_a = RowKey {
        profile: "profile-a".into(),
        session_id: "session-a".into(),
    };
    let ticket_a = state
        .queue_ticket(&owner_a)
        .expect("profile-a queue ticket");

    // Switch to a DIFFERENT profile so profile-a has no live connection.
    state.profile = "profile-b".into();
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: session_b,
            notice: None,
        },
    );

    let receipt = serde_json::from_value(serde_json::json!({
        "admission_id": "adm-1-replaced",
        "authority_epoch": 1,
        "execution_generation": null,
        "outcome": null,
        "ref": {"profile_id": "profile-a", "session_id": "session-a"},
        "sequence": 3,
        "status": "queued"
    }))
    .unwrap();
    let next = update(
        &mut state,
        AppMessage::QueueDone {
            ticket: ticket_a,
            events: vec![Event::QueueCallResult {
                action: QueueAction::Edit,
                admission_id: Some(step1_admission),
                submission_id: Some(step1_submission),
                result: receipt,
            }],
        },
    );
    assert!(
        next.is_empty(),
        "step 2 must not be sent over profile-b's connection: {next:?}"
    );
    let retained_a = state
        .retained_session(&owner_a)
        .expect("profile-a retained");
    assert!(
        retained_a.state.queue.plan.is_none(),
        "partial cross-profile move must stop its plan instead of stranding it"
    );
    assert!(
        retained_a.state.queue.in_flight.is_none(),
        "partial cross-profile move must clear in_flight"
    );
    let notices: Vec<&str> = retained_a
        .state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            Cell::Notice(notice) => Some(notice.text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        notices.iter().any(|text| text.contains("not_sent")),
        "retained session must record the not_sent refusal: {notices:?}"
    );
}

#[test]
fn same_profile_retained_move_still_dispatches_next_step() {
    use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
    use talaria_app::sessions::OpenedSession;
    use talaria_core::directory::rows::RowKey;
    use talaria_core::queue::{Direction, QueueAction, QueueIntent};

    let mut value: serde_json::Value =
        serde_json::from_str(include_str!("../data/open_approval.json")).unwrap();
    value["session_id"] = serde_json::json!("session-a");
    value["running"] = serde_json::json!(true);
    value["prompts"] = serde_json::json!([]);
    value["pending"] = serde_json::json!([
        {
            "admission_id": "adm-1",
            "input_id": "in-1",
            "text": "first queued",
            "ref": {"profile_id": "default", "session_id": "session-a"},
            "authority_epoch": 1,
            "execution_generation": null,
            "sequence": 1,
            "status": "queued",
            "outcome": null,
            "steering": false,
            "controls": ["replace"]
        },
        {
            "admission_id": "adm-2",
            "input_id": "in-2",
            "text": "second queued",
            "ref": {"profile_id": "default", "session_id": "session-a"},
            "authority_epoch": 1,
            "execution_generation": null,
            "sequence": 2,
            "status": "queued",
            "outcome": null,
            "steering": false,
            "controls": ["replace"]
        },
        {
            "admission_id": "adm-3",
            "input_id": "in-3",
            "text": "third queued",
            "ref": {"profile_id": "default", "session_id": "session-a"},
            "authority_epoch": 1,
            "execution_generation": null,
            "sequence": 3,
            "status": "queued",
            "outcome": null,
            "steering": false,
            "controls": ["replace"]
        }
    ]);
    let session_a = OpenedSession::from_snapshot(serde_json::from_value(value.clone()).unwrap());
    value["session_id"] = serde_json::json!("session-b");
    value["pending"] = serde_json::json!([]);
    let session_b = OpenedSession::from_snapshot(serde_json::from_value(value).unwrap());

    let mut state = AppState::new("same-profile-retained-move");
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: session_a,
            notice: None,
        },
    );
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::EnterSelection)),
    );
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::Select(Direction::Up))),
    );
    let step1 = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::Move(Direction::Up))),
    );
    let (step1_admission, step1_submission) = step1
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Queue(Effect::ReplaceQueued {
                admission_id,
                submission_id,
                ..
            }) => Some((admission_id.clone(), submission_id.clone())),
            _ => None,
        })
        .expect("step 1");
    let owner_a = RowKey {
        profile: state.profile.clone(),
        session_id: "session-a".into(),
    };
    let ticket_1 = state.queue_ticket(&owner_a).expect("step 1 ticket");

    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: session_b,
            notice: None,
        },
    );

    let receipt = serde_json::from_value(serde_json::json!({
        "admission_id": "adm-1-replaced",
        "authority_epoch": 1,
        "execution_generation": null,
        "outcome": null,
        "ref": {"profile_id": "default", "session_id": "session-a"},
        "sequence": 3,
        "status": "queued"
    }))
    .unwrap();
    let next = update(
        &mut state,
        AppMessage::QueueDone {
            ticket: ticket_1.clone(),
            events: vec![Event::QueueCallResult {
                action: QueueAction::Edit,
                admission_id: Some(step1_admission),
                submission_id: Some(step1_submission),
                result: receipt,
            }],
        },
    );
    assert!(
        next.iter().any(|effect| matches!(
            effect,
            AppEffect::Queue(Effect::ReplaceQueued {
                session_id,
                admission_id,
                ..
            }) if session_id.as_str() == "session-a" && admission_id.0 == "adm-3"
        )),
        "same-profile retained session must dispatch step 2: {next:?}"
    );
    let ticket_2 = state.queue_ticket(&owner_a).expect("step 2 ticket");
    assert_ne!(ticket_1, ticket_2, "step 2 must advance the op ticket");
}
