//! Scripted agent protocol and fleet integration.

use crate::acp_harness as harness;
use crate::mock_gateway;

use harness::*;
use serde_json::{Value, json};
use std::time::Duration;
use talaria_app::acp::{PermissionResponder, replay_recording};
use talaria_app::fleet::FleetConfig;
use talaria_core::fleet::acp::AcpCell;
use talaria_core::fleet::{FleetBackend, Outcome, RowKey, RowState};

fn script_with_finish(mut steps: Vec<Value>) -> Vec<Value> {
    steps.extend(finish());
    steps
}
fn responder(key: talaria_core::fleet::acp::AcpSessionKey, id: &str) -> PermissionResponder {
    PermissionResponder {
        generation: 1,
        request_id: id.into(),
        key,
        tool_call_id: "tool-1".into(),
    }
}
fn error_reply() -> Value {
    json!({"kind":"reply_error","error":{"code":-32000,"message":"Authentication required"}})
}

async fn wait_until(description: &str, mut ready: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {description}"));
}

#[tokio::test]
async fn handshake_speaks_the_configured_protocol_version() {
    let name = "acp_wire::handshake_speaks_the_configured_protocol_version";
    if !in_child(name) {
        run_case(name, "", |_| script_with_finish(standard_hello()));
        return;
    }
    let mut h = Harness::new(agent());
    h.service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect("session");
    h.service.close().await;
    let init = messages("initialize");
    assert_eq!(init.len(), 1);
    assert_eq!(init[0]["params"]["protocolVersion"], 1);
    assert_eq!(init[0]["params"]["clientInfo"]["name"], "talaria");
    assert_eq!(
        init[0]["params"]["clientInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(
        init[0]["params"]["clientCapabilities"],
        json!({"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false})
    );
    let events = seen();
    let answered = events
        .iter()
        .position(|event| event.pointer("/sent/result/protocolVersion") == Some(&json!(1)))
        .expect("matching initialize reply");
    let new = events
        .iter()
        .position(|event| event.pointer("/seen/method") == Some(&json!("session/new")))
        .expect("session request");
    assert!(answered < new);
}

#[tokio::test]
async fn handshake_accepts_missing_optional_fields() {
    let name = "acp_wire::handshake_accepts_missing_optional_fields";
    if !in_child(name) {
        for (variant, reply_value) in [
            ("absent", json!({"protocolVersion":1})),
            ("null", json!({"protocolVersion":1,"agentInfo":null})),
        ] {
            run_case(name, variant, |_| script_with_finish(hello(reply_value)));
        }
        return;
    }
    let mut h = Harness::new(agent());
    let key = h
        .service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect("session");
    let snapshot = h.service.fleet_snapshot();
    let row = snapshot
        .rows
        .iter()
        .find(|row| row.key.session_id == key.session_id)
        .expect("row");
    assert_eq!(row.agent(), Some("Fixture Agent"));
    h.service.close().await;
}

#[tokio::test]
async fn version_mismatch_refuses_and_kills_the_process() {
    let name = "acp_wire::version_mismatch_refuses_and_kills_the_process";
    if !in_child(name) {
        run_case(name, "", |_| {
            vec![
                expect("initialize"),
                reply(json!({"protocolVersion":99})),
                expect("session/new"),
            ]
        });
        return;
    }
    let mut h = Harness::new(agent());
    let error = h
        .service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect_err("version refused")
        .to_string();
    assert!(error.contains('1') && error.contains("99"));
    wait_until("version-mismatched agent to exit", || !process_alive()).await;
    assert!(!process_alive());
    assert!(h.service.fleet_snapshot().rows.is_empty());
    assert!(messages("session/new").is_empty());
}

#[tokio::test]
async fn auth_success_retries_session_new_once() {
    let name = "acp_wire::auth_success_retries_session_new_once";
    if !in_child(name) {
        run_case(name, "", |_| {
            script_with_finish(vec![
                expect("initialize"),
                reply(json!({"protocolVersion":1,"authMethods":[{"id":"login","name":"Login"}]})),
                expect("session/new"),
                error_reply(),
                expect("authenticate"),
                reply(json!({})),
                expect("session/new"),
                reply(json!({"sessionId":"session-1"})),
            ])
        });
        return;
    }
    let mut entry = agent();
    entry.auth_method = Some("login".into());
    let mut h = Harness::new(entry);
    h.service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect("authenticated session");
    h.service.close().await;
    let sessions = messages("session/new");
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0]["params"], sessions[1]["params"]);
    let auth = messages("authenticate");
    assert_eq!(auth.len(), 1);
    assert_eq!(auth[0]["params"], json!({"methodId":"login"}));
}

#[tokio::test]
async fn auth_missing_or_unadvertised_fails_plainly() {
    let name = "acp_wire::auth_missing_or_unadvertised_fails_plainly";
    if !in_child(name) {
        for variant in ["missing", "unadvertised", "terminal"] {
            run_case(name, variant, |_| {
                let advertised = if variant == "terminal" {
                    json!({"id":"login","name":"Login","_meta":{"terminal-auth":{"type":"terminal","command":"login"}}})
                } else {
                    json!({"id":"login","name":"Login"})
                };
                vec![
                    expect("initialize"),
                    reply(json!({"protocolVersion":1,"authMethods":[advertised]})),
                    expect("session/new"),
                    error_reply(),
                    expect("authenticate"),
                ]
            });
        }
        return;
    }
    let mut entry = agent();
    entry.auth_method = match variant().as_str() {
        "missing" => None,
        "unadvertised" => Some("other".into()),
        _ => Some("login".into()),
    };
    let mut h = Harness::new(entry);
    let error = h
        .service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect_err("no automatic authentication")
        .to_string();
    assert!(!error.trim().is_empty());
    wait_until("unauthenticated agent to exit", || !process_alive()).await;
    assert!(messages("authenticate").is_empty());
    assert_eq!(messages("session/new").len(), 1);
    assert!(h.service.fleet_snapshot().rows.is_empty());
    assert!(!process_alive());
}

#[tokio::test]
async fn new_session_creates_one_namespaced_row() {
    let name = "acp_wire::new_session_creates_one_namespaced_row";
    if !in_child(name) {
        run_case(name, "", |_| script_with_finish(standard_hello()));
        return;
    }
    let mut h = Harness::new(agent());
    let cwd = root()
        .join("work")
        .canonicalize()
        .expect("working directory");
    let key = h
        .service
        .new_session("fixture", &cwd, "")
        .await
        .expect("new session");
    assert_eq!(key.agent_id, "fixture");
    let snapshot = h.service.fleet_snapshot();
    let rows = snapshot
        .rows
        .iter()
        .filter(|r| r.key.session_id == key.session_id)
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].key.profile, "acp:fixture");
    assert_eq!(rows[0].backend(), FleetBackend::Acp);
    assert_eq!(rows[0].agent(), Some("Fixture Agent"));
    assert_ne!(
        rows[0].key,
        RowKey {
            profile: "fixture".into(),
            session_id: key.session_id.clone()
        }
    );
    let request = messages("session/new");
    assert_eq!(request[0]["params"], json!({"cwd":cwd,"mcpServers":[]}));
    h.service.close().await;
}

#[tokio::test]
async fn prompt_streams_updates_then_completes() {
    let name = "acp_wire::prompt_streams_updates_then_completes";
    if !in_child(name) {
        run_case(name, "", |_| {
            let mut s = standard_hello();
            s.extend(vec![expect("session/prompt"), update(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hello "}})), update(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"world"}})), update(json!({"sessionUpdate":"tool_call","toolCallId":"tool-1","title":"Run"})), update(json!({"sessionUpdate":"tool_call_update","toolCallId":"tool-1","content":[{"type":"content","content":{"type":"text","text":"output"}}]})), update(json!({"sessionUpdate":"usage_update","used":25,"size":100})), reply(json!({"stopReason":"end_turn"}))]);
            script_with_finish(s)
        });
        return;
    }
    let mut h = Harness::new(agent());
    let key = h
        .service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect("session");
    h.service.prompt(&key, "hello").await.expect("prompt");
    wait_until("prompt completion", || {
        h.service
            .fleet_snapshot()
            .rows
            .iter()
            .any(|row| row.key.session_id == key.session_id && row.state == RowState::Done)
    })
    .await;
    let prompt = messages("session/prompt");
    assert_eq!(
        prompt[0]["params"],
        json!({"sessionId":"session-1","prompt":[{"type":"text","text":"hello"}]})
    );
    let snapshots = h.snapshots.lock().expect("snapshots").clone();
    assert!(
        snapshots
            .iter()
            .any(|s| s.rows.iter().any(|r| r.state == RowState::Working))
    );
    let row = h.service.fleet_snapshot();
    let row = row
        .rows
        .iter()
        .find(|r| r.key.session_id == key.session_id)
        .expect("row");
    assert_eq!(row.state, RowState::Done);
    assert_eq!(row.outcome, Some(Outcome::Completed));
    assert_eq!(row.occupancy(), Some((25, 100)));
    let cells = h.service.transcript(&key);
    assert!(cells.contains(&AcpCell::Text("Hello world".into())));
    assert_eq!(
        cells
            .iter()
            .filter(|c| matches!(c, AcpCell::Tool { .. }))
            .count(),
        1
    );
    h.service.close().await;
}

#[tokio::test]
async fn failed_tool_then_recovery_stays_working_until_end() {
    let name = "acp_wire::failed_tool_then_recovery_stays_working_until_end";
    if !in_child(name) {
        for (variant, delay_ms) in [("", 150), ("delayed", 650)] {
            run_case(name, variant, |_| {
                let mut s = standard_hello();
                s.extend(vec![expect("session/prompt"), update(json!({"sessionUpdate":"tool_call","toolCallId":"tool-1","title":"Run"})), update(json!({"sessionUpdate":"tool_call_update","toolCallId":"tool-1","status":"failed"})), json!({"kind":"sleep_ms","ms":delay_ms}), update(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Recovered"}})), reply(json!({"stopReason":"end_turn"}))]);
                script_with_finish(s)
            });
        }
        return;
    }
    let _trace_guard = talaria_app::acp::trace_fixture_guard(false);
    let mut h = Harness::new(agent());
    let key = h
        .service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect("session");
    h.service.prompt(&key, "go").await.expect("prompt");
    talaria_app::acp::trace_fixture_event(false, "prompt_returned");
    wait_until("recovered turn completion", || {
        h.service
            .fleet_snapshot()
            .rows
            .iter()
            .any(|row| row.key.session_id == key.session_id && row.state == RowState::Done)
    })
    .await;
    let checkpoint = h.service.fleet_snapshot();
    let state = checkpoint
        .rows
        .iter()
        .find(|row| row.key.session_id == key.session_id)
        .expect("row")
        .state;
    talaria_app::acp::trace_fixture_event(
        false,
        match state {
            RowState::Working => "checkpoint_working",
            RowState::Done => "checkpoint_done",
            _ => "checkpoint_other",
        },
    );
    let snapshots = h.snapshots.lock().expect("snapshots").clone();
    assert!(
        !snapshots
            .iter()
            .flat_map(|s| &s.rows)
            .any(|row| row.key.session_id == key.session_id && row.state == RowState::Failed)
    );
    assert!(
        snapshots
            .iter()
            .flat_map(|s| &s.rows)
            .any(|row| row.key.session_id == key.session_id && row.state == RowState::Working)
    );
    let final_snapshot = h.service.fleet_snapshot();
    assert_eq!(
        final_snapshot
            .rows
            .iter()
            .find(|r| r.key.session_id == key.session_id)
            .expect("row")
            .state,
        RowState::Done
    );
    let states = snapshots
        .iter()
        .flat_map(|snapshot| &snapshot.rows)
        .filter(|row| row.key.session_id == key.session_id)
        .map(|row| row.state)
        .collect::<Vec<_>>();
    let working = states
        .iter()
        .position(|state| *state == RowState::Working)
        .expect("working snapshot");
    let done = states
        .iter()
        .position(|state| *state == RowState::Done)
        .expect("completed snapshot");
    assert!(working < done, "the turn must work before completing");
    assert!(
        h.service
            .transcript(&key)
            .contains(&AcpCell::Text("Recovered".into()))
    );
    h.service.close().await;
}

#[tokio::test]
async fn cancel_stops_the_turn() {
    let name = "acp_wire::cancel_stops_the_turn";
    if !in_child(name) {
        run_case(name, "", |_| {
            let mut s = standard_hello();
            s.extend(vec![
                expect("session/prompt"),
                expect("session/cancel"),
                reply(json!({"stopReason":"cancelled"})),
            ]);
            script_with_finish(s)
        });
        return;
    }
    let mut h = Harness::new(agent());
    let key = h
        .service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect("session");
    h.service.prompt(&key, "go").await.expect("prompt");
    h.service.cancel(&key).await.expect("cancel");
    wait_until("cancelled turn completion", || {
        !messages("session/cancel").is_empty()
            && h.service.fleet_snapshot().rows.iter().any(|row| {
                row.key.session_id == key.session_id
                    && row.state == RowState::Done
                    && row.outcome == Some(Outcome::Interrupted)
            })
    })
    .await;
    let cancel = messages("session/cancel");
    assert_eq!(cancel.len(), 1);
    assert!(cancel[0].get("id").is_none());
    assert_eq!(cancel[0]["params"], json!({"sessionId":"session-1"}));
    let snap = h.service.fleet_snapshot();
    let row = snap
        .rows
        .iter()
        .find(|r| r.key.session_id == key.session_id)
        .expect("row");
    assert_eq!(row.state, RowState::Done);
    assert_eq!(row.outcome, Some(Outcome::Interrupted));
    h.service.close().await;
}

#[tokio::test]
async fn cancel_with_open_permission_settles_it_cancelled() {
    let name = "acp_wire::cancel_with_open_permission_settles_it_cancelled";
    if !in_child(name) {
        run_case(name, "", |_| {
            let mut s = standard_hello();
            s.extend(vec![
                expect("session/prompt"),
                permission(7),
                response(7),
                expect("session/cancel"),
                reply(json!({"stopReason":"cancelled"})),
            ]);
            script_with_finish(s)
        });
        return;
    }
    let mut h = Harness::new(agent());
    let key = h
        .service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect("session");
    h.service.prompt(&key, "go").await.expect("prompt");
    wait_until("permission request", || {
        h.service.fleet_snapshot().queue.len() == 1
    })
    .await;
    assert_eq!(h.service.fleet_snapshot().queue.len(), 1);
    h.service.cancel(&key).await.expect("cancel");
    wait_until("permission cancellation", || {
        !responses(7).is_empty() && h.service.fleet_snapshot().queue.is_empty()
    })
    .await;
    assert_eq!(responses(7).len(), 1);
    assert_eq!(
        responses(7)[0]["result"],
        json!({"outcome":{"outcome":"cancelled"}})
    );
    let snap = h.service.fleet_snapshot();
    assert!(snap.queue.is_empty());
    assert_eq!(
        snap.rows
            .iter()
            .find(|r| r.key.session_id == key.session_id)
            .expect("row")
            .outcome,
        Some(Outcome::Interrupted)
    );
    h.service.close().await;
}

#[tokio::test]
async fn permission_answer_sends_the_chosen_option() {
    let name = "acp_wire::permission_answer_sends_the_chosen_option";
    if !in_child(name) {
        run_case(name, "", |_| {
            let mut s = standard_hello();
            s.extend(vec![
                expect("session/prompt"),
                permission(7),
                permission(8),
                response(7),
                response(8),
                reply(json!({"stopReason":"end_turn"})),
            ]);
            script_with_finish(s)
        });
        return;
    }
    let mut h = Harness::new(agent());
    let key = h
        .service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect("session");
    h.service.prompt(&key, "go").await.expect("prompt");
    wait_until("both permission requests", || {
        h.service.fleet_snapshot().queue.len() == 2
    })
    .await;
    assert_eq!(h.service.fleet_snapshot().queue.len(), 2);
    let first = responder(key.clone(), "7");
    h.service
        .answer_permission(&first, "reject")
        .await
        .expect("answer");
    h.service
        .answer_permission(&responder(key.clone(), "8"), "allow")
        .await
        .expect("second request");
    let _ = h.service.answer_permission(&first, "reject").await;
    wait_until("both permission responses", || {
        !responses(7).is_empty()
            && !responses(8).is_empty()
            && h.service.fleet_snapshot().queue.is_empty()
    })
    .await;
    assert_eq!(responses(7).len(), 1);
    assert_eq!(
        responses(7)[0]["result"],
        json!({"outcome":{"outcome":"selected","optionId":"reject"}})
    );
    assert_eq!(responses(8).len(), 1);
    assert!(h.service.fleet_snapshot().queue.is_empty());
    assert!(
        h.service
            .fleet_snapshot()
            .diagnostics
            .iter()
            .any(|line| line.contains("already settled"))
    );
    h.service.close().await;
}

#[tokio::test]
async fn mixed_backend_actions_send_no_hermes_requests() {
    let name = "acp_wire::mixed_backend_actions_send_no_hermes_requests";
    if !in_child(name) {
        run_case(name, "", |_| {
            let mut s = standard_hello();
            s.extend(vec![
                expect("session/prompt"),
                permission(7),
                response(7),
                expect("session/cancel"),
                reply(json!({"stopReason":"cancelled"})),
            ]);
            script_with_finish(s)
        });
        return;
    }
    let gateway = mock_gateway::StandaloneGateway::start(&root());
    gateway.set_fleet_profiles(vec!["fixture".into()]);
    gateway.set_fleet_session(
        "fixture",
        json!({"id":"session-1","title":"Hermes","status":"idle","message_count":0}),
    );
    // The periodic reads never come due, so nothing but the actions below could send a frame
    // once the first round of reads is over.
    let never = Duration::from_secs(24 * 60 * 60);
    let mut h = Harness::with_fleet(
        agent(),
        FleetConfig {
            hot_poll: never,
            cold_poll: never,
            backstop: never,
            ..FleetConfig::default()
        },
    );
    let key = h
        .service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect("session");
    h.service.prompt(&key, "go").await.expect("prompt");
    // The first round reads three things for each of the two served profiles, and the last of
    // the three goes out only after the first is answered. Wait for all six requests before
    // measuring traffic caused by the external agent actions.
    let round_done = |method: &str| {
        let read = gateway.requests(method);
        ["default", "fixture"]
            .iter()
            .all(|profile| read.iter().any(|seen| seen.params["profile"] == *profile))
    };
    wait_until(
        "both backends, the roster and the permission request",
        || {
            let snap = h.service.fleet_snapshot();
            snap.rows
                .iter()
                .any(|r| r.key.profile == "fixture" && r.key.session_id == "session-1")
                && snap
                    .rows
                    .iter()
                    .any(|r| r.key.profile == "acp:fixture" && r.key.session_id == "session-1")
                && snap.queue.len() == 1
                && ["session.list", "session.active_list", "subagent.roster"]
                    .iter()
                    .all(|method| round_done(method))
        },
    )
    .await;
    let before = gateway.frame_count();
    h.service
        .answer_permission(&responder(key.clone(), "7"), "reject")
        .await
        .expect("answer");
    h.service.cancel(&key).await.expect("cancel");
    wait_until("agent rejection and cancellation", || {
        let snap = h.service.fleet_snapshot();
        snap.queue.is_empty()
            && snap.rows.iter().any(|row| {
                row.key.profile == "acp:fixture"
                    && row.key.session_id == key.session_id
                    && row.outcome == Some(Outcome::Interrupted)
            })
    })
    .await;
    assert_eq!(responses(7)[0]["result"]["outcome"]["optionId"], "reject");
    assert_eq!(messages("session/cancel").len(), 1);
    assert_eq!(
        gateway.frame_count(),
        before,
        "external actions send no gateway frames"
    );
    assert!(gateway.requests("approval.respond").is_empty());
    assert!(gateway.requests("session.interrupt").is_empty());
    let snap = h.service.fleet_snapshot();
    assert!(
        snap.rows
            .iter()
            .any(|r| r.key.profile == "fixture" && r.key.session_id == "session-1")
    );
    assert!(
        snap.rows
            .iter()
            .any(|r| r.key.profile == "acp:fixture" && r.key.session_id == "session-1")
    );
    h.service.close().await;
}

#[test]
#[ignore = "gate: recorded ACP fixture (specification R5)"]
fn recorded_acp_fixture_replays() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/acp/mock-agent-session.jsonl");
    let Ok(recording) = std::fs::read_to_string(path) else {
        eprintln!(
            "RECORDED_ACP_RESULT: BLOCKED (operator-selected real-agent recording is missing)"
        );
        return;
    };
    let frames: Vec<Value> = recording
        .lines()
        .map(|line| serde_json::from_str(line).expect("recorded JSON line"))
        .collect();
    let expected = frames
        .last()
        .and_then(|value| value.get("expected"))
        .expect("recorded expected outcome");
    let mapped = replay_recording(&recording).expect("recording replay");
    assert_eq!(
        format!("{:?}", mapped.state).to_lowercase(),
        expected["row"]["state"].as_str().expect("state")
    );
    assert_eq!(mapped.title.as_deref(), expected["row"]["title"].as_str());
    let cells: Vec<Value> = mapped
        .transcript
        .iter()
        .map(|cell| match cell {
            AcpCell::Text(text) => json!({"type":"text","text":text}),
            AcpCell::Thought(text) => json!({"type":"thought","text":text}),
            AcpCell::Tool {
                id,
                title,
                body,
                status,
            } => json!({"type":"tool","id":id,"title":title,"body":body,"status":status}),
            AcpCell::Plan(text) => json!({"type":"plan","text":text}),
            AcpCell::Notice(text) => json!({"type":"notice","text":text}),
        })
        .collect();
    assert_eq!(json!(cells), expected["transcript"]);
    let usage = mapped.usage.expect("usage");
    assert_eq!(
        json!({"used":usage.used,"size":usage.size,"cost_amount":usage.cost_amount,"cost_currency":usage.cost_currency}),
        expected["usage"]
    );
}

#[tokio::test]
async fn client_powers_refused_by_default() {
    let name = "acp_wire::client_powers_refused_by_default";
    if !in_child(name) {
        run_case(name, "", |root| {
            let mut s = standard_hello();
            s.push(expect("session/prompt"));
            for (id, method, params) in [
                (
                    11,
                    "fs/read_text_file",
                    json!({"sessionId":"session-1","path":root.join("work/input.txt")}),
                ),
                (
                    12,
                    "fs/write_text_file",
                    json!({"sessionId":"session-1","path":root.join("work/created.txt"),"content":"changed"}),
                ),
                (
                    13,
                    "terminal/create",
                    json!({"sessionId":"session-1","command":"env","args":[]}),
                ),
            ] {
                s.push(emit(
                    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
                ));
                s.push(response(id));
            }
            s.push(reply(json!({"stopReason":"end_turn"})));
            script_with_finish(s)
        });
        return;
    }
    let mut h = Harness::new(agent());
    let key = h
        .service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect("session");
    h.service.prompt(&key, "go").await.expect("prompt");
    wait_until("refused client powers", || {
        [11, 12, 13].iter().all(|id| !responses(*id).is_empty())
            && h.service
                .fleet_snapshot()
                .diagnostics
                .iter()
                .filter(|line| line.contains("not enabled"))
                .count()
                == 3
    })
    .await;
    for id in [11, 12, 13] {
        let responses = responses(id);
        assert_eq!(responses.len(), 1);
        assert_eq!(responses[0]["error"]["code"], -32601);
        assert!(
            responses[0]["error"]["message"]
                .as_str()
                .expect("error")
                .contains("not enabled")
        );
    }
    assert_eq!(
        std::fs::read_to_string(root().join("work/input.txt")).expect("file"),
        "inside"
    );
    assert!(!root().join("work/created.txt").exists());
    assert_eq!(
        h.service
            .fleet_snapshot()
            .diagnostics
            .iter()
            .filter(|line| line.contains("not enabled"))
            .count(),
        3
    );
    h.service.close().await;
}

#[tokio::test]
async fn enabled_file_power_stays_inside_the_working_directory() {
    let name = "acp_wire::enabled_file_power_stays_inside_the_working_directory";
    if !in_child(name) {
        for variant in ["enabled", "disabled"] {
            run_case(name, variant, |root| {
                let mut s = standard_hello();
                s.push(expect("session/prompt"));
                let work = root.join("work");
                let outside = root.join("outside");
                for (id, method, path, content) in [
                    (21, "fs/read_text_file", work.join("input.txt"), None),
                    (
                        22,
                        "fs/write_text_file",
                        work.join("input.txt"),
                        Some("updated"),
                    ),
                    (
                        23,
                        "fs/write_text_file",
                        work.join("new.txt"),
                        Some("created"),
                    ),
                    (
                        24,
                        "fs/write_text_file",
                        work.join("link/escape.txt"),
                        Some("escape"),
                    ),
                    (25, "fs/read_text_file", outside.join("secret.txt"), None),
                    (
                        26,
                        "fs/write_text_file",
                        outside.join("secret.txt"),
                        Some("escape"),
                    ),
                ] {
                    let mut params = json!({"sessionId":"session-1","path":path});
                    if let Some(content) = content {
                        params["content"] = json!(content);
                    }
                    s.push(emit(
                        json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
                    ));
                    s.push(response(id));
                }
                s.push(reply(json!({"stopReason":"end_turn"})));
                script_with_finish(s)
            });
        }
        return;
    }
    let mut entry = agent();
    entry.allow_fs = variant() == "enabled";
    let mut h = Harness::new(entry);
    let key = h
        .service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect("session");
    h.service.prompt(&key, "go").await.expect("prompt");
    wait_until("file power responses", || !responses(26).is_empty()).await;
    if variant() == "enabled" {
        for id in [21, 22, 23] {
            assert!(
                responses(id)[0].get("result").is_some(),
                "in-tree request {id}"
            );
        }
        for id in [24, 25, 26] {
            assert_eq!(responses(id)[0]["error"]["code"], -32601);
            assert!(
                responses(id)[0]["error"]["message"]
                    .as_str()
                    .expect("error")
                    .contains("outside")
            );
        }
        assert_eq!(
            std::fs::read_to_string(root().join("work/input.txt")).expect("file"),
            "updated"
        );
        assert_eq!(
            std::fs::read_to_string(root().join("work/new.txt")).expect("new file"),
            "created"
        );
        assert!(
            h.service
                .transcript(&key)
                .iter()
                .any(|c| matches!(c, AcpCell::Tool { body, .. } if body.contains("new.txt")))
        );
    } else {
        for id in [21, 22, 23, 24, 25, 26] {
            assert_eq!(responses(id)[0]["error"]["code"], -32601);
        }
        assert_eq!(
            std::fs::read_to_string(root().join("work/input.txt")).expect("file"),
            "inside"
        );
        assert!(!root().join("work/new.txt").exists());
    }
    assert_eq!(
        std::fs::read_to_string(root().join("outside/secret.txt")).expect("outside file"),
        "outside"
    );
    assert!(!root().join("outside/escape.txt").exists());
    h.service.close().await;
}

#[tokio::test]
async fn enabled_terminal_uses_allowlisted_environment() {
    let name = "acp_wire::enabled_terminal_uses_allowlisted_environment";
    if !in_child(name) {
        for variant in ["enabled", "disabled"] {
            run_case(name, variant, |root| {
                let mut s = standard_hello();
                s.push(expect("session/prompt"));
                s.push(emit(json!({"jsonrpc":"2.0","id":31,"method":"terminal/create","params":{"sessionId":"session-1","command":"env","args":[],"cwd":root.join("work")}})));
                if variant == "enabled" {
                    s.push(json!({"kind":"expect","response_id":31,"save":{"terminal":"/result/terminalId"}}));
                    s.push(emit(json!({"jsonrpc":"2.0","id":32,"method":"terminal/wait_for_exit","params":{"sessionId":"session-1","terminalId":"$terminal"}})));
                    s.push(response(32));
                    s.push(emit(json!({"jsonrpc":"2.0","id":33,"method":"terminal/output","params":{"sessionId":"session-1","terminalId":"$terminal"}})));
                    s.push(response(33));
                    s.push(emit(json!({"jsonrpc":"2.0","id":34,"method":"terminal/release","params":{"sessionId":"session-1","terminalId":"$terminal"}})));
                    s.push(response(34));
                } else {
                    s.push(response(31));
                }
                s.push(reply(json!({"stopReason":"end_turn"})));
                script_with_finish(s)
            });
        }
        return;
    }
    let mut entry = agent();
    entry.allow_terminal = variant() == "enabled";
    let mut h = Harness::new(entry);
    let key = h
        .service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect("session");
    h.service.prompt(&key, "go").await.expect("prompt");
    let last_response = if variant() == "enabled" { 34 } else { 31 };
    wait_until("terminal power response", || {
        !responses(last_response).is_empty()
    })
    .await;
    if variant() == "enabled" {
        let result = responses(33);
        let output = result[0]["result"]["output"]
            .as_str()
            .expect("terminal output");
        let mut names = output
            .lines()
            .filter_map(|line| line.split_once('=').map(|(name, _)| name.to_owned()))
            .collect::<Vec<_>>();
        names.sort();
        let mut allowed = ["PATH", "HOME", "TERM", "LANG", "LC_ALL", "TMPDIR"]
            .into_iter()
            .filter(|name| std::env::var_os(name).is_some())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        allowed.sort();
        assert_eq!(names, allowed);
        assert!(!output.contains("profile-leak-sentinel"));
    } else {
        assert_eq!(responses(31)[0]["error"]["code"], -32601);
    }
    h.service.close().await;
}

#[tokio::test]
async fn process_exit_fails_working_rows() {
    let name = "acp_wire::process_exit_fails_working_rows";
    if !in_child(name) {
        run_case(name, "", |_| {
            let mut s = standard_hello();
            s.extend(vec![
                expect("session/prompt"),
                permission(7),
                json!({"kind":"sleep_ms","ms":100}),
                json!({"kind":"exit","code":23}),
            ]);
            s
        });
        return;
    }
    let mut h = Harness::new(agent());
    let key = h
        .service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect("session");
    let _ = h.service.prompt(&key, "go").await;
    wait_until("exited agent to fail its working row", || {
        let snapshot = h.service.fleet_snapshot();
        snapshot
            .rows
            .iter()
            .any(|row| row.key.session_id == key.session_id && row.state == RowState::Failed)
            && !process_alive()
    })
    .await;
    let snap = h.service.fleet_snapshot();
    let row = snap
        .rows
        .iter()
        .find(|r| r.key.session_id == key.session_id)
        .expect("row");
    assert_eq!(row.state, RowState::Failed);
    assert!(snap.queue.is_empty());
    assert!(
        snap.diagnostics
            .iter()
            .any(|line| line.contains("agent process exited (code 23)"))
    );
    assert!(responses(7).is_empty());
    assert!(!process_alive());
    h.service.close().await;
}

#[tokio::test]
async fn stderr_is_never_protocol() {
    let name = "acp_wire::stderr_is_never_protocol";
    if !in_child(name) {
        run_case(name, "", |_| {
            let mut s = standard_hello();
            s.extend(vec![expect("session/prompt"), json!({"kind":"stderr","protocol":{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"session-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"fake"}}}}}), update(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"real"}})), reply(json!({"stopReason":"end_turn"}))]);
            script_with_finish(s)
        });
        return;
    }
    let mut h = Harness::new(agent());
    let key = h
        .service
        .new_session("fixture", &root().join("work"), "")
        .await
        .expect("session");
    h.service.prompt(&key, "go").await.expect("prompt");
    wait_until("protocol text and stderr diagnostic", || {
        h.service
            .transcript(&key)
            .contains(&AcpCell::Text("real".into()))
            && h.service
                .fleet_snapshot()
                .diagnostics
                .iter()
                .any(|line| line.contains("diagnostic line"))
    })
    .await;
    let cells = h.service.transcript(&key);
    assert!(cells.contains(&AcpCell::Text("real".into())));
    assert!(!cells.contains(&AcpCell::Text("fake".into())));
    assert!(
        h.service
            .fleet_snapshot()
            .diagnostics
            .iter()
            .any(|line| line.contains("diagnostic line"))
    );
    h.service.close().await;
}

/// The scripted agent on its own, tracing as it does inside the recovery test.
#[cfg(unix)]
struct TracedAgent {
    root: tempfile::TempDir,
    child: std::process::Child,
    input: Option<std::process::ChildStdin>,
    output: std::io::BufReader<std::process::ChildStdout>,
}

#[cfg(unix)]
impl TracedAgent {
    fn start(script: Vec<Value>) -> Self {
        use std::os::unix::fs::PermissionsExt;
        use std::process::{Command, Stdio};
        let root = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .expect("trace directory");
        let lines: Vec<String> = script.iter().map(Value::to_string).collect();
        std::fs::write(root.path().join("script.jsonl"), lines.join("\n")).expect("script");
        let mut child = Command::new(env!("CARGO_BIN_EXE_mock-acp-agent"))
            .env(
                "TALARIA_ACP_TEST_CASE",
                "failed_tool_then_recovery_stays_working_until_end",
            )
            .env("TALARIA_ACP_TEST_ROOT", root.path())
            .env("TALARIA_MOCK_ACP_SCRIPT", root.path().join("script.jsonl"))
            .env_remove("TALARIA_MOCK_ACP_LOG")
            .env_remove("TALARIA_MOCK_ACP_PID_FILE")
            .env_remove("TALARIA_MOCK_ACP_MODE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("scripted agent");
        let input = child.stdin.take();
        let output = std::io::BufReader::new(child.stdout.take().expect("agent output"));
        Self {
            root,
            child,
            input,
            output,
        }
    }

    fn send(&mut self, message: Value) {
        use std::io::Write;
        let input = self.input.as_mut().expect("agent input");
        writeln!(input, "{message}").expect("write to the agent");
        input.flush().expect("flush to the agent");
    }

    fn receive(&mut self) -> Value {
        use std::io::BufRead;
        let mut line = String::new();
        self.output.read_line(&mut line).expect("agent line");
        serde_json::from_str(&line).expect("agent message")
    }

    /// Every trace file the agent has put in its directory so far.
    fn trace_files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.root.path())
            .expect("trace directory")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .filter(|name| name.starts_with("acp-trace-"))
            .collect();
        names.sort();
        names
    }

    // Only the tests that need the trace writer close the agent this way.
    #[cfg(debug_assertions)]
    fn end_input_and_wait(&mut self) -> std::process::ExitStatus {
        self.input = None;
        self.child.wait().expect("agent exit")
    }
}

#[cfg(unix)]
impl Drop for TracedAgent {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(unix)]
fn initialize() -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}})
}

// Release builds compile the trace writer out, so this needs debug assertions.
#[cfg(all(unix, debug_assertions))]
#[test]
fn agent_trace_stays_in_memory_until_the_agent_ends() {
    let mut agent = TracedAgent::start(vec![
        expect("initialize"),
        reply(json!({"protocolVersion":1})),
        update(json!({"sessionUpdate":"agent_message_chunk"})),
        expect("session/new"),
    ]);
    agent.send(initialize());
    assert_eq!(agent.receive()["result"]["protocolVersion"], 1);
    assert_eq!(agent.receive()["method"], "session/update");
    // The agent has written two messages and is waiting for the next request.
    assert_eq!(
        agent.trace_files(),
        Vec::<String>::new(),
        "nothing reaches the disk while the exchange is under way"
    );

    assert!(agent.end_input_and_wait().success());
    assert_eq!(agent.trace_files(), ["acp-trace-mock-status"]);
    let trace = read_role_trace(agent.root.path(), "mock");
    assert!(trace.complete, "{:?}", trace.lines);
    assert_eq!(
        trace.events,
        [
            "mock_write_begin",
            "mock_write_flushed",
            "mock_write_begin",
            "mock_write_flushed"
        ]
    );
    assert_eq!(
        trace.lines.last().map(String::as_str),
        Some("ACP_TRACE_ROLE mock complete")
    );
}

#[cfg(unix)]
#[test]
fn a_killed_agent_is_reported_as_an_incomplete_trace() {
    let mut agent = TracedAgent::start(vec![
        expect("initialize"),
        reply(json!({"protocolVersion":1})),
        expect("session/new"),
    ]);
    agent.send(initialize());
    assert_eq!(agent.receive()["result"]["protocolVersion"], 1);
    agent.child.kill().expect("kill the agent");
    agent.child.wait().expect("reap the agent");

    assert_eq!(agent.trace_files(), Vec::<String>::new());
    let trace = read_role_trace(agent.root.path(), "mock");
    assert!(!trace.complete);
    assert!(trace.events.is_empty());
    assert_eq!(
        trace.lines,
        [
            "ACP_TRACE_INCOMPLETE mock",
            "ACP_TRACE_ROLE mock incomplete"
        ]
    );
}

// Release builds compile the trace writer out, so this needs debug assertions.
#[cfg(all(unix, debug_assertions))]
#[test]
fn an_agent_that_exits_with_a_status_still_publishes_its_trace() {
    let mut agent = TracedAgent::start(vec![
        expect("initialize"),
        reply(json!({"protocolVersion":1})),
        json!({"kind":"exit","code":3}),
    ]);
    agent.send(initialize());
    assert_eq!(agent.receive()["result"]["protocolVersion"], 1);
    assert_eq!(agent.child.wait().expect("agent exit").code(), Some(3));
    let trace = read_role_trace(agent.root.path(), "mock");
    assert!(trace.complete, "{:?}", trace.lines);
    assert_eq!(trace.events, ["mock_write_begin", "mock_write_flushed"]);
}

// Release builds compile the trace writer out, so this needs debug assertions.
#[cfg(all(unix, debug_assertions))]
#[test]
fn a_trace_past_its_bound_is_published_as_incomplete() {
    let mut script = vec![expect("initialize")];
    // Each message is two events; seventeen messages are two more than the bound of 32.
    script.extend((0..17).map(|_| reply(json!({"protocolVersion":1}))));
    let mut agent = TracedAgent::start(script);
    agent.send(initialize());
    for _ in 0..17 {
        assert_eq!(agent.receive()["result"]["protocolVersion"], 1);
    }
    assert!(agent.end_input_and_wait().success());
    assert_eq!(agent.trace_files(), ["acp-trace-mock-status"]);
    let text = std::fs::read_to_string(agent.root.path().join("acp-trace-mock-status"))
        .expect("published trace");
    assert_eq!(text.lines().count(), 33, "32 events and the closing line");
    assert_eq!(text.lines().last(), Some("mock\t32\tincomplete"));
    let trace = read_role_trace(agent.root.path(), "mock");
    assert!(!trace.complete);
    assert!(
        trace
            .lines
            .contains(&"ACP_TRACE_INCOMPLETE mock".to_owned())
    );
}

#[cfg(unix)]
#[test]
fn a_trace_with_a_missing_or_altered_event_is_incomplete() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .expect("trace directory");
    let status = root.path().join("acp-trace-app-status");
    let write = |text: &str| {
        let _ = std::fs::remove_file(&status);
        std::fs::write(&status, text).expect("trace file");
    };
    write("app\t0\t5\tprompt_ack\napp\t1\t9\tfleet_done\napp\t2\tcomplete\n");
    let whole = read_role_trace(root.path(), "app");
    assert!(whole.complete, "{:?}", whole.lines);
    assert_eq!(whole.events, ["prompt_ack", "fleet_done"]);
    for (why, text) in [
        (
            "count does not match",
            "app\t0\t5\tprompt_ack\napp\t2\tcomplete\n",
        ),
        (
            "sequence gap",
            "app\t0\t5\tprompt_ack\napp\t2\t9\tfleet_done\napp\t2\tcomplete\n",
        ),
        (
            "time runs backwards",
            "app\t0\t9\tprompt_ack\napp\t1\t5\tfleet_done\napp\t2\tcomplete\n",
        ),
        (
            "event outside the list",
            "app\t0\t5\tsecret_text\napp\t1\tcomplete\n",
        ),
        ("another role", "mock\t0\t5\tprompt_ack\napp\t1\tcomplete\n"),
        (
            "marked incomplete",
            "app\t0\t5\tprompt_ack\napp\t1\tincomplete\n",
        ),
        ("no closing line", "app\t0\t5\tprompt_ack\n"),
        ("cut short", "app\t0\t5\tprompt_ack\napp\t1\tcomplete"),
        ("empty", ""),
    ] {
        write(text);
        let trace = read_role_trace(root.path(), "app");
        assert!(!trace.complete, "{why}");
        assert!(
            trace.lines.contains(&"ACP_TRACE_INCOMPLETE app".to_owned()),
            "{why}"
        );
    }
    write("app\t0\t5\tprompt_ack\napp\t1\tcomplete\n");
    std::fs::write(root.path().join("acp-trace-app-incomplete"), "incomplete\n").expect("marker");
    assert!(
        !read_role_trace(root.path(), "app").complete,
        "marker left behind"
    );
}
