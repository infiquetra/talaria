//! Gateway calls and application wiring for checkpoint rewind. Issue 233.
//!
//! Tests 45 to 49 hit a stub. Tests 50 to 53 fail because the application does not yet send
//! the call or show the text. They drive the rewind calls through the service against the mock.

use crate::mock_gateway;

use std::time::Duration;

use hermes_client::liveness::LinkEvent;
use hermes_client::replay::{GapReason, ReplayGap};
use hermes_client::{
    CallError, CallOptions, Client, Decoded, Generation, Inbound, RpcError, decode_frame,
};
use mock_gateway::{Behavior, MockGateway};
use serde_json::{Value, json};
use talaria_app::app::{
    AppEffect, AppMessage, AppState, ForkPrefill, RebuildMode, SessionOperation, SwitchInstall,
    UserAction, fork_effects, rebuild_foreground, update,
};
use talaria_app::launch::SessionRequest;
use talaria_app::rewind::{RewindService, failure_from};
use talaria_app::sessions::{ExecuteOutcome, OpenedSession, SessionService};
use talaria_app::switch::{BranchOutcome, SwitchOutcome};
use talaria_core::commands::LOCAL_COMMANDS;
use talaria_core::rewind::text::fork_draft_kept;
use talaria_core::rewind::{Call, CallFailure, CallKind};
use talaria_core::session::{Cell, Effect, SessionState};
use talaria_tui::composer::Composer;
use talaria_tui::keys::KeyMap;

const LAUNCH_ID: &str = "rewind-service";

fn keys_of(value: &Value) -> Vec<String> {
    let mut keys: Vec<String> = value
        .as_object()
        .map(|object| object.keys().cloned().collect())
        .unwrap_or_default();
    keys.sort();
    keys
}

fn committed_lines(effects: &[AppEffect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::CommitLines(lines) => Some(lines.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

fn cell_text(cell: &Cell) -> String {
    match cell {
        Cell::User(cell) => cell.text.clone(),
        Cell::Assistant(cell) => cell.text.clone(),
        Cell::Reasoning(cell) => cell.text.clone(),
        Cell::Tool(cell) => cell.name.clone(),
        Cell::Notice(cell) => cell.text.clone(),
        Cell::Prompt(cell) => cell.command.clone().unwrap_or_default(),
        Cell::Shell(cell) => cell.command.clone(),
        Cell::Side(cell) => cell.question.clone(),
        // A command reply is not part of a rewind's history. Issue #236.
        Cell::HermesCommand(cell) => cell.typed.clone(),
        Cell::Background(cell) => cell.task_id.clone(),
        Cell::Council(cell) => cell.receipt(),
    }
}

async fn opened_app(snapshot: Value) -> (MockGateway, AppState) {
    let (mock, client, _inbound) = MockGateway::start().await;
    let session_id = snapshot["session_id"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    mock.set_resume_snapshot(snapshot);
    let opened = SessionService::with_client(LAUNCH_ID, client)
        .open(SessionRequest::ById { session_id })
        .await
        .expect("the snapshot opens");
    let mut app = AppState::new(LAUNCH_ID);
    update(
        &mut app,
        AppMessage::Opened {
            opened,
            notice: None,
        },
    );
    (mock, app)
}

fn resume_snapshot() -> Value {
    let mut snapshot = mock_gateway::recorded_resume_snapshot();
    snapshot["prompts"] = json!([]);
    snapshot["execution_generation"] = json!(4);
    snapshot
}

/// Two eligible prompts and their replies, at revision 7 and execution generation 4. Rows
/// carry only the keys a rewind reads.
fn prompts_snapshot() -> Value {
    let mut snapshot = resume_snapshot();
    snapshot["revision"] = json!(7);
    let rows = json!([
        {"role": "user", "row_id": 11, "content": "first prompt", "timestamp": 1_792_674_000.0},
        {"role": "assistant", "row_id": 12, "content": "first reply", "timestamp": 1_792_674_005.0},
        {"role": "user", "row_id": 13, "content": "second\nline two", "timestamp": 1_792_674_100.0},
        {"role": "assistant", "row_id": 14, "content": "second reply", "timestamp": 1_792_674_105.0}
    ]);
    snapshot["messages"] = rows.clone();
    snapshot["display_messages"] = rows;
    snapshot["message_count"] = json!(4);
    snapshot
}

/// [`opened_app`] plus a rewind service and the client of the same connection.
async fn opened_app_with_service(
    snapshot: Value,
) -> (MockGateway, AppState, RewindService, Client) {
    let (mock, client, _inbound) = MockGateway::start().await;
    let session_id = snapshot["session_id"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    mock.set_resume_snapshot(snapshot);
    let service = RewindService::new(client.clone(), session_id.clone());
    let opened = SessionService::with_client(LAUNCH_ID, client.clone())
        .open(SessionRequest::ById { session_id })
        .await
        .expect("the snapshot opens");
    let mut app = AppState::new(LAUNCH_ID);
    update(
        &mut app,
        AppMessage::Opened {
            opened,
            notice: None,
        },
    );
    (mock, app, service, client)
}

#[tokio::test]
async fn rewind_read_rejects_a_snapshot_for_another_session() {
    let mut snapshot = prompts_snapshot();
    snapshot["running"] = json!(false);
    let (mock, mut app, service, _) = opened_app_with_service(snapshot).await;
    let foreground = app
        .opened
        .as_ref()
        .expect("the foreground session is open")
        .session_id
        .clone();
    let cells = app.opened.as_ref().expect("opened").state.cells().len();
    let mut other = prompts_snapshot();
    other["session_id"] = json!("session-b");
    other["stored_session_id"] = json!("session-b");
    other["messages"] = json!([{
        "role": "user",
        "row_id": 99,
        "content": "substituted prompt",
        "timestamp": 1.0
    }]);
    mock.queue_resume_snapshot(other);
    let opened = update(
        &mut app,
        AppMessage::Rewind(talaria_core::rewind::RewindInput::Open {
            turn_running: false,
        }),
    );
    let effects = drive(&mut app, &service, opened).await;
    assert_eq!(
        app.opened.as_ref().map(|opened| opened.session_id.as_str()),
        Some(foreground.as_str()),
        "a mismatched rewind snapshot leaves the foreground session"
    );
    assert_eq!(
        app.opened.as_ref().expect("opened").state.cells().len(),
        cells,
        "a mismatched rewind snapshot does not replace the transcript"
    );
    assert!(
        !effects.iter().any(|effect| {
            matches!(effect, AppEffect::Resync { session_id, .. } if session_id == "session-b")
        }),
        "a mismatched rewind snapshot does not rebuild"
    );
    let notice = committed_lines(&effects).join("\n");
    assert!(
        notice.contains("session_mismatch"),
        "the refusal names the mismatch: {notice}"
    );
}

/// Run each rewind call the app asks for through the service against the mock, feeding every
/// reply back into `update`, until no call is left. Returns every effect, in order.
async fn drive(
    app: &mut AppState,
    service: &RewindService,
    first: Vec<AppEffect>,
) -> Vec<AppEffect> {
    let mut seen = Vec::new();
    let mut pending = first;
    loop {
        let next = pending.iter().find_map(|effect| match effect {
            AppEffect::Rewind { ticket, call, .. } => Some((*ticket, call.clone())),
            _ => None,
        });
        seen.append(&mut pending);
        let Some((ticket, call)) = next else {
            return seen;
        };
        let reply = service.execute(ticket, call).await;
        pending = update(app, AppMessage::Rewind(reply));
    }
}

fn rewind_event(session_id: &str, epoch: &str, seq: u64, operation: &str, count: u64) -> LinkEvent {
    let frame = json!({
        "jsonrpc": "2.0",
        "method": "event",
        "params": {
            "type": "session.updated",
            "session_id": session_id,
            "replay_epoch": epoch,
            "seq": seq,
            "payload": {
                "operation": operation,
                "revision": 9,
                "rewound_count": count,
                "session_id": session_id
            }
        }
    });
    let bytes = serde_json::to_vec(&frame).expect("event frame");
    let decoded = decode_frame(Generation(1), &bytes, &mut |_id| unreachable!("event"));
    let Decoded::Inbound(item) = decoded else {
        panic!("session.updated decodes as an event");
    };
    assert!(matches!(item, Inbound::Event(_)));
    LinkEvent::Inbound {
        item,
        replayed: false,
    }
}

#[tokio::test]
async fn read_session_and_list_send_exact_params() {
    let (mock, client, _inbound) = MockGateway::start().await;
    let service = RewindService::new(client, "local-session");
    let _read = service.execute(1, Call::ReadSession).await;
    let resume = mock.requests("session.resume");
    assert_eq!(resume.len(), 1);
    assert_eq!(
        keys_of(&resume[0].params),
        ["display_projection", "session_id"]
    );
    assert_eq!(resume[0].params["display_projection"], true);
    assert!(resume[0].params.get("profile").is_none());

    let _list = service.execute(2, Call::ListCheckpoints).await;
    let listed = mock.requests("rollback.list");
    assert_eq!(listed.len(), 1);
    assert_eq!(keys_of(&listed[0].params), ["session_id"]);
    let _ = CallOptions {
        timeout: Some(Duration::from_secs(120)),
    };
}

#[tokio::test]
async fn mutate_sends_exact_params() {
    let (mock, client, _inbound) = MockGateway::start().await;
    let service = RewindService::new(client, "local-session");
    let _first = service
        .execute(
            1,
            Call::Mutate {
                row_id: 11,
                expected_revision: 7,
                expected_generation: 4,
            },
        )
        .await;
    let _second = service
        .execute(
            2,
            Call::Mutate {
                row_id: 11,
                expected_revision: 7,
                expected_generation: 4,
            },
        )
        .await;
    let frames = mock.requests("session.mutate");
    assert_eq!(frames.len(), 2);
    for frame in &frames {
        assert_eq!(
            keys_of(&frame.params),
            [
                "expected_generation",
                "expected_revision",
                "operation",
                "payload",
                "request_id",
                "session_id"
            ]
        );
        assert_eq!(frame.params["operation"], "rewind");
        assert_eq!(keys_of(&frame.params["payload"]), ["target_message_id"]);
        assert_eq!(frame.params["payload"]["target_message_id"], 11);
        let request_id = frame.params["request_id"].as_str().unwrap_or_default();
        assert_eq!(request_id.len(), 32);
        assert!(
            request_id
                .chars()
                .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
        );
        assert!(frame.params.get("profile").is_none());
        assert!(frame.params.get("unattended").is_none());
    }
    assert_ne!(
        frames[0].params["request_id"],
        frames[1].params["request_id"]
    );
}

#[tokio::test]
async fn rollback_calls_send_exact_params() {
    let (mock, client, _inbound) = MockGateway::start().await;
    let service = RewindService::new(client, "local-session");
    let _diff = service
        .execute(
            1,
            Call::CheckpointDiff {
                hash: "abcdef01".to_string(),
            },
        )
        .await;
    let diff = mock.requests("rollback.diff");
    assert_eq!(keys_of(&diff[0].params), ["hash", "session_id"]);
    assert!(diff[0].params.get("rendered").is_none());

    let _whole = service
        .execute(
            2,
            Call::Restore {
                hash: "abcdef0123456789".to_string(),
                file_path: None,
                all: true,
            },
        )
        .await;
    let whole = &mock.requests("rollback.restore")[0];
    assert_eq!(keys_of(&whole.params), ["all", "hash", "session_id"]);
    assert_eq!(whole.params["all"], true);

    let _file = service
        .execute(
            3,
            Call::Restore {
                hash: "abcdef0123456789".to_string(),
                file_path: Some("src/a  b.rs".to_string()),
                all: false,
            },
        )
        .await;
    let file = &mock.requests("rollback.restore")[1];
    assert_eq!(keys_of(&file.params), ["file_path", "hash", "session_id"]);
    assert_eq!(file.params["file_path"], "src/a  b.rs");
    assert!(file.params.get("all").is_none());

    let _session = service.execute(4, Call::SessionDiff).await;
    let session = mock.requests("rollback.session_diff");
    assert_eq!(keys_of(&session[0].params), ["session_id"]);
    let _ = CallKind::SessionDiff;
}

#[test]
fn wire_refusals_map_to_reasons() {
    let refused = CallError::Rpc(RpcError {
        code: 4001,
        message: "refused".to_string(),
        reason: Some("revision_conflict".to_string()),
        data: Some(json!({
            "reason": "revision_conflict",
            "field": "expected_revision",
            "detail": "stale",
            "revision": 9,
            "execution_generation": 4
        })),
    });
    let failure = failure_from(&refused);
    match failure {
        CallFailure::Refused {
            reason,
            field,
            detail,
            revision,
            execution_generation,
        } => {
            assert_eq!(reason, "revision_conflict");
            assert_eq!(field.as_deref(), Some("expected_revision"));
            assert_eq!(detail.as_deref(), Some("stale"));
            assert_eq!(revision, Some(9));
            assert_eq!(execution_generation, Some(4));
        }
        other => panic!("4001 with a reason is Refused, got {other:?}"),
    }

    let fields = failure_from(&CallError::Rpc(RpcError {
        code: 4001,
        message: "refused".to_string(),
        reason: Some("invalid_params".to_string()),
        data: Some(json!({
            "reason": "invalid_params",
            "fields": ["expected_revision", "operation"]
        })),
    }));
    match fields {
        CallFailure::Refused { detail, .. } => {
            let detail = detail.unwrap_or_default();
            assert!(detail.contains("expected_revision"));
            assert!(detail.contains("operation"));
        }
        other => panic!("a fields list joins into detail, got {other:?}"),
    }

    let unknown_method = failure_from(&CallError::Rpc(RpcError {
        code: -32601,
        message: "method not found".to_string(),
        reason: None,
        data: None,
    }));
    assert!(matches!(
        unknown_method,
        CallFailure::Refused { reason, .. } if reason == "unknown_method"
    ));

    let storage = failure_from(&CallError::Rpc(RpcError {
        code: 5001,
        message: "storage".to_string(),
        reason: None,
        data: None,
    }));
    assert!(matches!(
        storage,
        CallFailure::Refused { reason, .. } if reason == "storage_unavailable"
    ));

    for error in [
        CallError::NotConnected,
        CallError::Encode,
        CallError::InvalidTimeout,
    ] {
        assert!(matches!(failure_from(&error), CallFailure::NotSent(_)));
    }
    assert!(matches!(
        failure_from(&CallError::TimedOut {
            method: "session.resume".to_string(),
            after: Duration::from_secs(120),
        }),
        CallFailure::Unknown
    ));
    assert!(matches!(
        failure_from(&CallError::Unknown {
            method: "session.mutate".to_string(),
        }),
        CallFailure::Unknown
    ));
    assert!(matches!(
        failure_from(&CallError::BadResult {
            method: "rollback.diff".to_string(),
            reason: "result did not decode",
        }),
        CallFailure::Unreadable
    ));
}

#[tokio::test]
async fn rewind_rebuild_preserves_pending_side_work_and_request_ids() {
    let snapshot = resume_snapshot();
    let (_mock, mut app) = opened_app(snapshot.clone()).await;
    update(
        &mut app,
        AppMessage::User(UserAction::Submit("!echo retained".to_owned())),
    );
    let before = app.opened.as_ref().expect("open").state.side().clone();
    assert_eq!(before.pending.len(), 1);
    rebuild_foreground(
        &mut app,
        snapshot,
        RebuildMode::AfterRewind { notice: Vec::new() },
    );
    assert_eq!(app.opened.as_ref().expect("open").state.side(), &before);
}

#[tokio::test]
async fn rewind_rebuild_marks_cells_without_reprint() {
    let snapshot = resume_snapshot();
    let (_mock, mut app) = opened_app(snapshot.clone()).await;
    let before: Vec<String> = app
        .opened
        .as_ref()
        .expect("open")
        .state
        .cells()
        .iter()
        .map(cell_text)
        .collect();
    let subscription = app.opened.as_ref().expect("open").subscription_id.clone();
    let notice = vec![
        "── Rewound to before prompt #2 (\"second\"). Hermes removed 4 messages. The lines above from that prompt on are no longer part of the conversation. Files were not changed. ──"
            .to_string(),
    ];
    let effects = rebuild_foreground(
        &mut app,
        snapshot.clone(),
        RebuildMode::AfterRewind {
            notice: notice.clone(),
        },
    );
    let lines = committed_lines(&effects);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Rewound to before prompt #2")),
        "{lines:?}"
    );
    let reprinted = effects.iter().fold(Vec::new(), |mut found, effect| {
        if let AppEffect::CommitCells(range) = effect
            && let Some(opened) = app.opened.as_ref()
        {
            found.extend(opened.state.cells()[range.clone()].iter().map(cell_text));
        }
        found
    });
    for earlier in &before {
        assert_eq!(
            reprinted.iter().filter(|text| *text == earlier).count(),
            0,
            "{earlier} was printed again"
        );
    }
    let state: &SessionState = &app.opened.as_ref().expect("rebuilt").state;
    assert_eq!(state.execution_generation(), Some(4));
    assert_eq!(
        app.opened.as_ref().expect("rebuilt").subscription_id,
        subscription
    );
    assert_eq!(
        effects
            .iter()
            .filter(|effect| matches!(effect, AppEffect::Resync { .. }))
            .count(),
        1
    );

    let session_id = app.opened.as_ref().expect("rebuilt").session_id.clone();
    let gap = update(
        &mut app,
        AppMessage::Link(LinkEvent::Gap(ReplayGap {
            session_id,
            reason: GapReason::SeqJump,
            latest_seq: Some(1),
            replay_epoch: None,
        })),
    );
    assert!(committed_lines(&gap).is_empty());
}

#[tokio::test]
async fn rewind_rebuild_sends_the_whole_workflow_skill_again() {
    use talaria_app::hivecode::Action;
    let snapshot = resume_snapshot();
    let (_mock, mut app) = opened_app(snapshot.clone()).await;
    let session = talaria_core::session::SessionId::new(
        app.opened.as_ref().expect("open").session_id.clone(),
    );
    let catalog: talaria_core::commands::CatalogResult = serde_json::from_value(
        json!({"skills": {"/talaria-workflows": {"usage": 0, "origin": "local"}}, "pairs": []}),
    )
    .expect("catalog");
    let _ = app.hivecode.on_catalog_reply(
        &session,
        "fixture",
        talaria_core::hivecode::HivecodeCommand::On,
        Ok(talaria_core::commands::CommandCatalog::from_result(
            &catalog,
        )),
    );
    let loads_skill = |effects: &[AppEffect]| {
        effects.iter().any(|effect| {
            matches!(
                effect,
                AppEffect::Hivecode {
                    action: Action::RunCommand { .. },
                    ..
                }
            )
        })
    };
    let routed = |app: &mut AppState, typed: &str| {
        update(app, AppMessage::User(UserAction::Submit(typed.into())))
    };
    assert!(loads_skill(&routed(&mut app, "fix the parser")));
    let expanded = "[IMPORTANT: The user has invoked the \"talaria-workflows\" skill, indicating they want you to follow its instructions. The full skill content is loaded below.]\n\n# Fixture workflow guide\n\nThe user has provided the following instruction alongside the skill invocation: fix the parser";
    let _ = update(
        &mut app,
        AppMessage::HivecodeDone {
            session: session.clone(),
            original_text: "fix the parser".into(),
            restore_text: None,
            outcome: Ok(json!({"type": "skill", "name": "talaria-workflows",
                "message": expanded, "display": "/talaria-workflows fix the parser"})),
        },
    );
    assert!(
        !loads_skill(&routed(&mut app, "fix the tokenizer")),
        "the conversation holds the skill"
    );
    // The rewind cut the prompt that carried it; Hermes kept the stored id and compactions.
    rebuild_foreground(
        &mut app,
        snapshot,
        RebuildMode::AfterRewind { notice: Vec::new() },
    );
    assert!(loads_skill(&routed(&mut app, "fix the lexer")));
}

#[tokio::test]
async fn session_updated_is_observed_and_still_reduced() {
    // The other window's rewind is already in the snapshot the re-read returns.
    let mut snapshot = prompts_snapshot();
    snapshot["revision"] = json!(9);
    let (_mock, mut app, service, _client) = opened_app_with_service(snapshot).await;
    let opened = app.opened.as_ref().expect("open");
    let session_id = opened.session_id.clone();
    let epoch = opened
        .state
        .cursor()
        .replay_epoch
        .clone()
        .unwrap_or_else(|| opened.cursor.replay_epoch.clone());
    let seq = opened
        .state
        .cursor()
        .last_seq
        .max(opened.cursor.last_sequence)
        + 1;
    let effects = update(
        &mut app,
        AppMessage::Link(rewind_event(&session_id, &epoch, seq, "rewind", 4)),
    );
    assert_eq!(
        app.opened.as_ref().expect("open").state.cursor().last_seq,
        seq,
        "the frame still reaches the session reducer"
    );
    let effects = drive(&mut app, &service, effects).await;
    let lines = committed_lines(&effects);
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.contains("rewound in another window"))
            .count(),
        1,
        "no such text: {lines:?}"
    );

    let again = update(
        &mut app,
        AppMessage::Link(rewind_event(&session_id, &epoch, seq, "rewind", 4)),
    );
    let again = drive(&mut app, &service, again).await;
    assert!(
        !committed_lines(&again)
            .iter()
            .any(|line| line.contains("rewound in another window")),
        "the same revision rebuilds once"
    );
    let rename = update(
        &mut app,
        AppMessage::Link(rewind_event(&session_id, &epoch, seq + 1, "rename", 4)),
    );
    let rename = drive(&mut app, &service, rename).await;
    assert!(
        !committed_lines(&rename)
            .iter()
            .any(|line| line.contains("rewound")),
        "a rename does not rebuild"
    );
}

#[tokio::test]
async fn dropped_connection_is_unknown_and_never_resent() {
    let (mock, mut app, service, client) = opened_app_with_service(prompts_snapshot()).await;
    // Hermes does the rewind, then the socket closes before the reply.
    mock.set_behavior("session.mutate", Behavior::DropBeforeReply);
    let mut pending = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/undo".to_string())),
    );
    let mut seen = Vec::new();
    while let Some((ticket, call)) = pending.iter().find_map(|effect| match effect {
        AppEffect::Rewind { ticket, call, .. } => Some((*ticket, call.clone())),
        _ => None,
    }) {
        seen.append(&mut pending);
        let mutate = matches!(call, Call::Mutate { .. });
        let reply = service.execute(ticket, call).await;
        if mutate {
            // The link reconnects before the verifying read, as the application's does.
            mock.set_behavior("session.mutate", Behavior::Normal);
            mock.replace_connection(&client).await;
        }
        pending = update(&mut app, AppMessage::Rewind(reply));
    }
    seen.append(&mut pending);
    assert_eq!(mock.requests("session.mutate").len(), 1, "no such request");
    // The opening read, the read before the rewind, then one verifying read.
    assert_eq!(mock.requests("session.resume").len(), 3, "no such request");
    let lines = committed_lines(&seen);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Talaria lost Hermes's reply, but the rewind went through.")),
        "no such text: {lines:?}"
    );
}

#[tokio::test]
async fn local_commands_registered_and_shadow_hermes() {
    let (mock, mut app) = opened_app(resume_snapshot()).await;
    for command in ["/undo", "/retry", "/rollback", "/diff", "/diff staged"] {
        let effects = update(
            &mut app,
            AppMessage::User(UserAction::Submit(command.to_string())),
        );
        let lines = committed_lines(&effects);
        assert!(
            !lines.iter().any(|line| line.contains("Only /quit works")),
            "no such text"
        );
        if command == "/diff staged" {
            assert!(
                lines
                    .iter()
                    .any(|line| line.contains("oldest kept checkpoint")),
                "no such text"
            );
        }
    }
    assert!(mock.requests("slash.exec").is_empty(), "no such request");
    let names: Vec<&str> = LOCAL_COMMANDS.iter().map(|command| command.name).collect();
    assert_eq!(
        names,
        ["rewind", "undo", "retry", "rollback", "diff", "fleet"]
    );
}

#[tokio::test]
async fn rewound_prompt_loads_only_into_empty_composer() {
    let loaded = |effects: &[AppEffect]| {
        effects.iter().any(
            |effect| matches!(effect, AppEffect::LoadDraft(text) if text == "second\nline two"),
        )
    };

    // An empty composer gets the rewound prompt back, exactly.
    let (_mock, mut app, service, _client) = opened_app_with_service(prompts_snapshot()).await;
    let first = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/undo".to_string())),
    );
    let effects = drive(&mut app, &service, first).await;
    assert!(loaded(&effects), "no such text");

    // A draft typed while the rewind ran is kept, and the prompt is shown instead.
    let (_mock, mut app, service, _client) = opened_app_with_service(prompts_snapshot()).await;
    let first = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/undo".to_string())),
    );
    app.draft = "keep me".to_string();
    let effects = drive(&mut app, &service, first).await;
    assert!(!loaded(&effects), "a draft is never overwritten");
    assert!(
        committed_lines(&effects)
            .iter()
            .any(|line| line.contains("Your draft was kept")),
        "no such text"
    );

    // /retry sends the prompt again; a refused send says so and returns the prompt.
    let (_mock, mut app, service, _client) = opened_app_with_service(prompts_snapshot()).await;
    let first = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/retry".to_string())),
    );
    let effects = drive(&mut app, &service, first).await;
    let submission_id = effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Send(Effect::SendPrompt {
                submission_id,
                text,
                ..
            }) if text == "second\nline two" => Some(submission_id.clone()),
            _ => None,
        })
        .expect("no such request");
    let refused = update(
        &mut app,
        AppMessage::SubmitDone {
            submission_id,
            outcome: ExecuteOutcome::Refused {
                reason: "session_busy".to_string(),
            },
        },
    );
    assert!(
        committed_lines(&refused)
            .iter()
            .any(|line| line.contains("sending it again failed")),
        "no such text"
    );
    assert!(loaded(&refused), "no such text");

    // A send whose outcome is unknown may have gone through: no T35, but the text comes back.
    let (_mock, mut app, service, _client) = opened_app_with_service(prompts_snapshot()).await;
    let first = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/retry".to_string())),
    );
    let effects = drive(&mut app, &service, first).await;
    let sends: Vec<String> = effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::Send(Effect::SendPrompt { submission_id, .. }) => {
                Some(submission_id.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(sends.len(), 1, "no such request");
    let unknown = update(
        &mut app,
        AppMessage::SubmitDone {
            submission_id: sends[0].clone(),
            outcome: ExecuteOutcome::OutcomeUnknown,
        },
    );
    assert!(
        !committed_lines(&unknown)
            .iter()
            .any(|line| line.contains("sending it again failed")),
        "an unknown send is not called a failure"
    );
    assert!(loaded(&unknown), "no such text");

    // An image prompt returns its text only, and says the attachment was not restored.
    let mut snapshot = prompts_snapshot();
    let image = json!([
        {"type": "input_text", "text": "second\nline two"},
        {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}}
    ]);
    snapshot["messages"][2]["content"] = image.clone();
    snapshot["display_messages"][2]["content"] = image;
    let (_mock, mut app, service, _client) = opened_app_with_service(snapshot).await;
    let first = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/undo".to_string())),
    );
    let effects = drive(&mut app, &service, first).await;
    assert!(loaded(&effects), "no such text");
    assert!(
        committed_lines(&effects)
            .iter()
            .any(|line| line.contains("attachments were not restored")),
        "no such text"
    );

    let mut composer = Composer::new(KeyMap::defaults());
    composer.load("a\u{1b}]0;x\u{7}b\nline two".to_string());
    assert_eq!(composer.text(), "a]0;xb\nline two");
    assert!(!composer.text().contains('\u{1b}'));
}

fn test_read(snapshot: Value) -> talaria_core::rewind::Reply {
    talaria_core::rewind::Reply::SessionRead(talaria_core::rewind::SessionRead {
        revision: snapshot["revision"].as_i64().unwrap_or(0),
        execution_generation: snapshot["execution_generation"].as_i64().unwrap_or(0),
        running: false,
        pending: 0,
        messages: snapshot["messages"].as_array().cloned().unwrap_or_default(),
        raw: snapshot,
    })
}

fn rewind_ticket(effects: &[AppEffect]) -> u64 {
    effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Rewind { ticket, .. } => Some(*ticket),
            _ => None,
        })
        .expect("rewind call")
}

fn install_other(app: &mut AppState, id: &str) {
    let mut snapshot = prompts_snapshot();
    snapshot["session_id"] = json!(id);
    let opened = talaria_app::sessions::OpenedSession::from_snapshot(
        serde_json::from_value(snapshot).unwrap(),
    );
    update(
        app,
        AppMessage::Opened {
            opened,
            notice: None,
        },
    );
}

#[tokio::test]
async fn stale_rewind_read_cannot_mutate_the_new_foreground_session() {
    let snapshot = prompts_snapshot();
    let (_mock, mut app) = opened_app(snapshot.clone()).await;
    let effects = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/retry".into())),
    );
    let old_ticket = rewind_ticket(&effects);
    install_other(&mut app, "other-session");
    let late = update(
        &mut app,
        AppMessage::Rewind(talaria_core::rewind::RewindInput::Reply {
            ticket: old_ticket,
            reply: test_read(snapshot),
        }),
    );
    assert!(
        !late
            .iter()
            .any(|effect| matches!(effect, AppEffect::Rewind { .. } | AppEffect::Send(_))),
        "old read produced work for new session"
    );
}

#[tokio::test]
async fn stale_retry_mutation_cannot_rebuild_or_submit_into_the_new_session() {
    let snapshot = prompts_snapshot();
    let (_mock, mut app) = opened_app(snapshot.clone()).await;
    let effects = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/retry".into())),
    );
    let ticket = rewind_ticket(&effects);
    let mutation = update(
        &mut app,
        AppMessage::Rewind(talaria_core::rewind::RewindInput::Reply {
            ticket,
            reply: test_read(snapshot),
        }),
    );
    let mutation_ticket = rewind_ticket(&mutation);
    install_other(&mut app, "other-session");
    let late = update(
        &mut app,
        AppMessage::Rewind(talaria_core::rewind::RewindInput::Reply {
            ticket: mutation_ticket,
            reply: talaria_core::rewind::Reply::Mutated(talaria_core::rewind::MutateOutcome {
                revision: Some(8),
                rewound_count: 1,
                target_content: Some(json!("second\nline two")),
            }),
        }),
    );
    assert!(
        !late
            .iter()
            .any(|effect| matches!(effect, AppEffect::Rewind { .. } | AppEffect::Send(_))),
        "old mutation produced work for new session"
    );
}

#[tokio::test]
async fn rewind_revision_from_one_session_does_not_hide_another_sessions_update() {
    let mut snapshot = prompts_snapshot();
    snapshot["revision"] = json!(100);
    let (_mock, mut app) = opened_app(snapshot.clone()).await;
    let first = update(
        &mut app,
        AppMessage::Rewind(talaria_core::rewind::RewindInput::SessionUpdated {
            operation: "rewind".into(),
            revision: Some(100),
            rewound_count: Some(1),
        }),
    );
    let ticket = rewind_ticket(&first);
    update(
        &mut app,
        AppMessage::Rewind(talaria_core::rewind::RewindInput::Reply {
            ticket,
            reply: test_read(snapshot),
        }),
    );
    install_other(&mut app, "other-session");
    let second = update(
        &mut app,
        AppMessage::Rewind(talaria_core::rewind::RewindInput::SessionUpdated {
            operation: "rewind".into(),
            revision: Some(8),
            rewound_count: Some(1),
        }),
    );
    assert!(second.iter().any(|effect| matches!(
        effect,
        AppEffect::Rewind {
            call: Call::ReadSession,
            ..
        }
    )));
}

#[tokio::test]
async fn stale_tickets_cannot_collide_after_switching_away_and_back() {
    let snapshot = prompts_snapshot();
    let (_mock, mut app) = opened_app(snapshot.clone()).await;
    let first = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/retry".into())),
    );
    let old_ticket = rewind_ticket(&first);
    let old_id = app.opened.as_ref().unwrap().session_id.clone();
    install_other(&mut app, "other-session");
    install_other(&mut app, &old_id);
    let current = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/retry".into())),
    );
    let current_ticket = rewind_ticket(&current);
    assert_ne!(old_ticket, current_ticket);
    assert!(
        current
            .iter()
            .any(|effect| matches!(effect, AppEffect::Rewind { owner, .. }
        if owner.profile == app.profile && owner.session_id == old_id))
    );
    let late = update(
        &mut app,
        AppMessage::Rewind(talaria_core::rewind::RewindInput::Reply {
            ticket: old_ticket,
            reply: test_read(snapshot.clone()),
        }),
    );
    assert!(
        !late
            .iter()
            .any(|effect| matches!(effect, AppEffect::Rewind { .. }))
    );
    let current_reply = update(
        &mut app,
        AppMessage::Rewind(talaria_core::rewind::RewindInput::Reply {
            ticket: current_ticket,
            reply: test_read(snapshot),
        }),
    );
    assert!(current_reply.iter().any(
        |effect| matches!(effect, AppEffect::Rewind { owner, call: Call::Mutate { .. }, .. }
        if owner.profile == app.profile && owner.session_id == old_id)
    ));
}

#[tokio::test]
async fn failed_retry_after_switch_returns_to_its_original_session() {
    let (_mock, mut app, service, _client) = opened_app_with_service(prompts_snapshot()).await;
    let original_id = app.opened.as_ref().unwrap().session_id.clone();
    let first = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/retry".into())),
    );
    let effects = drive(&mut app, &service, first).await;
    let submission_id = effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Send(Effect::SendPrompt { submission_id, .. }) => {
                Some(submission_id.clone())
            }
            _ => None,
        })
        .expect("retry submission");
    install_other(&mut app, "other-session");
    let late = update(
        &mut app,
        AppMessage::SubmitDone {
            submission_id,
            outcome: ExecuteOutcome::Refused {
                reason: "session_busy".into(),
            },
        },
    );
    assert!(
        !late
            .iter()
            .any(|effect| matches!(effect, AppEffect::LoadDraft(_)))
    );
    assert!(
        app.draft.is_empty(),
        "another session must not inherit the retry"
    );
    let mut snapshot = prompts_snapshot();
    snapshot["session_id"] = json!(original_id);
    let opened = talaria_app::sessions::OpenedSession::from_snapshot(
        serde_json::from_value(snapshot).unwrap(),
    );
    let restored = update(
        &mut app,
        AppMessage::Opened {
            opened,
            notice: None,
        },
    );
    assert!(
        restored.iter().any(
            |effect| matches!(effect, AppEffect::LoadDraft(text) if text == "second\nline two")
        )
    );
}

#[tokio::test]
async fn rewind_reply_checks_its_profile_and_session_even_with_a_current_ticket() {
    let snapshot = prompts_snapshot();
    let (_mock, mut app) = opened_app(snapshot.clone()).await;
    let old = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/retry".into())),
    );
    let old_owner = old
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Rewind { owner, .. } => Some(owner.clone()),
            _ => None,
        })
        .expect("original owner");
    install_other(&mut app, "other-session");
    let current = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/retry".into())),
    );
    let ticket = rewind_ticket(&current);
    let current_owner = current
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Rewind { owner, .. } => Some(owner.clone()),
            _ => None,
        })
        .expect("current owner");
    let wrong = update(
        &mut app,
        AppMessage::RewindReply {
            owner: old_owner,
            input: talaria_core::rewind::RewindInput::Reply {
                ticket,
                reply: test_read(snapshot.clone()),
            },
        },
    );
    assert!(
        !wrong
            .iter()
            .any(|effect| matches!(effect, AppEffect::Rewind { .. }))
    );
    let right = update(
        &mut app,
        AppMessage::RewindReply {
            owner: current_owner.clone(),
            input: talaria_core::rewind::RewindInput::Reply {
                ticket,
                reply: test_read(snapshot),
            },
        },
    );
    assert!(right.iter().any(|effect| matches!(effect, AppEffect::Rewind { owner, call: Call::Mutate { .. }, .. } if *owner == current_owner)));
}

#[tokio::test]
async fn branch_in_flight_keeps_a_title_that_fits_a_wide_terminal() {
    let title = format!("{} project", "a".repeat(80));
    let mut parent = prompts_snapshot();
    parent["info"]["title"] = json!(title);
    let (_mock, mut app) = opened_app(parent).await;
    let _ = update(
        &mut app,
        AppMessage::ForegroundKey(UserAction::Submit("/branch".into())),
    );
    assert_eq!(app.view().operation, Some(&SessionOperation::Branch(title)));
}

#[tokio::test]
async fn branch_block_fork_uses_only_the_child_before_the_selected_prompt() {
    let mut parent = prompts_snapshot();
    parent["info"]["title"] = json!("Parent");
    let (_mock, mut app) = opened_app(parent).await;
    fork_effects(
        &mut app,
        &Call::Branch {
            through_message_id: Some(12),
            text: "second\nline two".into(),
            attachments_omitted: false,
        },
    );
    let mut child = prompts_snapshot();
    child["messages"].as_array_mut().unwrap().truncate(2);
    child["display_messages"] = child["messages"].clone();
    child["message_count"] = json!(2);
    let effects = update(
        &mut app,
        AppMessage::Branched {
            outcome: BranchOutcome::Branched {
                copied_messages: 2,
                named: false,
            },
            install: Some(child_install(child)),
        },
    );
    let lines = committed_lines(&effects);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Branched \"Parent\" into \"Child\" · 2 messages copied")),
        "{lines:?}"
    );
    assert!(!lines.iter().any(|line| line.contains("Resumed:")));
    assert!(
        effects.iter().any(
            |effect| matches!(effect, AppEffect::LoadDraft(text) if text == "second\nline two")
        )
    );
    assert_eq!(app.view().title, Some("Child"));
    assert!(app.view().operation.is_none());
    let child = app.view().state.unwrap();
    assert_eq!(
        committed_context(child, &effects),
        ["first prompt", "first reply"]
    );
    assert_eq!(child.commit_cursor(), 2);
    assert_eq!(app.committed_cells, 2);
}

fn child_install(child: Value) -> SwitchInstall {
    session_install(child, "child", Some("Child"))
}

fn session_install(mut snapshot: Value, id: &str, title: Option<&str>) -> SwitchInstall {
    snapshot["session_id"] = json!(id);
    snapshot["stored_session_id"] = json!(id);
    snapshot["info"]["title"] = json!(title);
    SwitchInstall {
        opened: OpenedSession::from_snapshot(serde_json::from_value(snapshot).unwrap()),
        service: SessionService::new(LAUNCH_ID),
        link: None,
        profile_id: None,
    }
}

#[tokio::test]
async fn branch_block_keeps_the_full_workspace_and_advances_both_cursors() {
    for (workspace, pager) in [(false, Some("F8")), (true, None)] {
        let (_mock, mut app) = opened_app(prompts_snapshot()).await;
        app.layout.preferences.menu_bar = workspace;
        app.transcript_key_label = pager.map(str::to_owned);
        let _ = update(
            &mut app,
            AppMessage::ForegroundKey(UserAction::Submit("/branch".into())),
        );
        assert!(app.view().operation.is_some());
        let mut snapshot = prompts_snapshot();
        let rows = json!([
            {"role": "user", "row_id":1, "content":"earlier"},
            {"role": "assistant", "row_id":2, "content":"old answer"},
            {"role": "user", "row_id":3, "content":"latest"},
            {"role": "assistant", "row_id":4, "content":"intermediate answer"},
            {"role": "assistant", "row_id":5, "content":"final answer"}
        ]);
        snapshot["messages"] = rows.clone();
        snapshot["display_messages"] = rows;
        snapshot["message_count"] = json!(5);
        let effects = update(
            &mut app,
            AppMessage::Branched {
                outcome: BranchOutcome::Branched {
                    copied_messages: 7,
                    named: false,
                },
                install: Some(child_install(snapshot)),
            },
        );
        assert!(app.view().operation.is_none());
        let session = app.view().state.unwrap();
        let lines = committed_lines(&effects);
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.contains("7 messages copied"))
                .count(),
            1,
            "{lines:?}"
        );
        assert!(
            !lines
                .iter()
                .any(|line| line.contains("Resumed:") || line.contains("Ctrl+O"))
        );
        let footer = lines
            .iter()
            .find(|line| line.contains("/resume to return"))
            .unwrap();
        assert_eq!(footer.contains("F8 for full history"), pager.is_some());
        assert_eq!(
            committed_context(session, &effects),
            ["latest", "final answer"]
        );
        let retained: Vec<_> = effects
            .iter()
            .filter_map(|effect| match effect {
                AppEffect::WorkspaceCells(range) | AppEffect::CommitCells(range) => {
                    Some(range.clone())
                }
                _ => None,
            })
            .flatten()
            .collect();
        assert_eq!(retained, [0, 1, 2, 3, 4]);
        assert_eq!(session.cells().len(), 5);
        assert_eq!(session.commit_cursor(), 5);
        assert_eq!(app.committed_cells, 5);
    }
}

fn committed_context(session: &SessionState, effects: &[AppEffect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::CommitCells(range) => Some(&session.cells()[range.clone()]),
            _ => None,
        })
        .flatten()
        .map(cell_text)
        .collect()
}

#[tokio::test]
async fn switch_replays_an_untitled_session_without_the_previous_branch_title() {
    let (_mock, mut app) = opened_app(prompts_snapshot()).await;
    update(
        &mut app,
        AppMessage::ForegroundKey(UserAction::Submit("/branch".into())),
    );
    update(
        &mut app,
        AppMessage::Branched {
            outcome: BranchOutcome::Branched {
                copied_messages: 4,
                named: false,
            },
            install: Some(session_install(prompts_snapshot(), "child", None)),
        },
    );
    assert_eq!(app.view().title, Some("first prompt"));

    update(
        &mut app,
        AppMessage::ForegroundKey(UserAction::Submit("/resume other".into())),
    );
    let mut other = prompts_snapshot();
    other["messages"][0]["content"] = json!("different prompt");
    other["display_messages"] = other["messages"].clone();
    let effects = update(
        &mut app,
        AppMessage::Switched {
            outcome: SwitchOutcome::Switched {
                notice: "Now showing the other session.".into(),
            },
            install: Some(session_install(other, "other", None)),
            reason: None,
        },
    );
    assert_eq!(
        committed_lines(&effects)[0],
        "── Resumed: different prompt ──"
    );
    assert_eq!(app.view().title, None);
}

#[tokio::test]
async fn switch_replays_separator_and_only_the_last_fifty_cells() {
    let (_mock, mut app) = opened_app(prompts_snapshot()).await;
    update(
        &mut app,
        AppMessage::ForegroundKey(UserAction::Submit("/resume child".into())),
    );
    assert_eq!(
        app.view().operation,
        Some(&SessionOperation::Open(Some("child".into())))
    );
    let mut child = prompts_snapshot();
    let rows: Vec<_> = (1..=54)
        .map(|row| {
            json!({
                "role": if row%2==0 {"assistant"} else {"user"},
                "content": format!("message {row}"), "row_id": row,
            })
        })
        .collect();
    child["messages"] = json!(rows);
    child["display_messages"] = json!(rows);
    child["message_count"] = json!(54);
    let effects = update(
        &mut app,
        AppMessage::Switched {
            outcome: SwitchOutcome::Switched {
                notice: "Now showing Child.".into(),
            },
            install: Some(child_install(child)),
            reason: None,
        },
    );
    let lines = committed_lines(&effects);
    assert_eq!(
        lines,
        [
            "── Resumed: Child ──",
            "(4 earlier messages not shown)",
            "· Now showing Child."
        ]
    );
    let session = app.view().state.unwrap();
    assert_eq!(
        committed_context(session, &effects),
        (5..=54)
            .map(|row| format!("message {row}"))
            .collect::<Vec<_>>()
    );
    assert_eq!(session.commit_cursor(), 54);
    assert!(app.view().operation.is_none());
}

#[tokio::test]
async fn branch_in_flight_fork_sends_branch_with_through_message_id() {
    let mut parent = prompts_snapshot();
    parent["info"]["title"] = json!("Before the fork");
    let (_mock, mut app) = opened_app(parent).await;
    let effects = fork_effects(
        &mut app,
        &Call::Branch {
            through_message_id: Some(4),
            text: "second".into(),
            attachments_omitted: false,
        },
    );
    let [AppEffect::BranchSession { request }] = effects.as_slice() else {
        panic!("expected only a branch request, got {effects:?}");
    };
    assert_eq!(request.operation, "branch");
    assert_ne!(request.operation, "rewind");
    assert_eq!(request.payload["through_message_id"], json!(4));
    assert_eq!(
        app.view().operation,
        Some(&SessionOperation::Fork("Before the fork".into()))
    );
    assert_eq!(
        app.fork_prefill,
        Some(ForkPrefill {
            text: "second".into(),
            attachments_omitted: false,
        })
    );

    update(
        &mut app,
        AppMessage::Branched {
            outcome: BranchOutcome::Refused { text: "no".into() },
            install: None,
        },
    );
    assert_eq!(app.fork_prefill, None);
    assert!(app.view().operation.is_none());
}

#[tokio::test]
async fn branch_in_flight_oldest_prompt_starts_a_session_and_prefills() {
    let mut parent = prompts_snapshot();
    parent["info"]["title"] = json!("Beginning");
    let (_mock, mut app) = opened_app(parent).await;
    let effects = fork_effects(
        &mut app,
        &Call::Branch {
            through_message_id: None,
            text: "hello".into(),
            attachments_omitted: false,
        },
    );
    let [AppEffect::ClearSession { skip_detach, .. }] = effects.as_slice() else {
        panic!("expected only a new-session effect, got {effects:?}");
    };
    assert!(!skip_detach);
    assert_eq!(
        app.view().operation,
        Some(&SessionOperation::FromFirstPrompt("Beginning".into()))
    );
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::BranchSession { .. }))
    );
    assert_eq!(
        app.fork_prefill
            .as_ref()
            .map(|prefill| prefill.text.as_str()),
        Some("hello")
    );
    assert_eq!(
        fork_draft_kept("second"),
        "Your draft was kept. The forked prompt was: second"
    );
}

#[tokio::test]
async fn oldest_prompt_fork_blocks_overlapping_clear_and_strips_hivecode_text() {
    let (_mock, mut app) = opened_app(prompts_snapshot()).await;
    let routed = "[IMPORTANT: The user has invoked the \"talaria-workflows\" skill, indicating they want you to follow its instructions. The full skill content is loaded below.]\n\n# Fixture workflow guide\n\nThe user has provided the following instruction alongside the skill invocation: fix the parser";
    let effects = fork_effects(
        &mut app,
        &Call::Branch {
            through_message_id: None,
            text: routed.into(),
            attachments_omitted: false,
        },
    );
    assert!(matches!(
        effects.as_slice(),
        [AppEffect::ClearSession {
            skip_detach: false,
            ..
        }]
    ));
    assert_eq!(
        app.fork_prefill
            .as_ref()
            .map(|prefill| prefill.text.as_str()),
        Some("fix the parser")
    );
    assert!(app.switching);
    assert!(app.session_action);

    let overlap = update(
        &mut app,
        AppMessage::User(UserAction::Submit("/clear".into())),
    );
    assert!(
        !overlap
            .iter()
            .any(|effect| matches!(effect, AppEffect::ClearSession { .. })),
        "an overlapping /clear must be refused while oldest-prompt fork is in flight"
    );
    assert_eq!(
        app.fork_prefill
            .as_ref()
            .map(|prefill| prefill.text.as_str()),
        Some("fix the parser"),
        "the refused /clear must not clear fork_prefill"
    );

    let _ = update(
        &mut app,
        AppMessage::SessionCleared(talaria_app::app::SessionCleared::Skipped),
    );
    assert!(!app.switching);
    assert!(!app.session_action);
    assert_eq!(app.fork_prefill, None);
}
