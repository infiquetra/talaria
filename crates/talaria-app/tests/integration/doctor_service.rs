use crate::mock_gateway;

use hermes_client::{DiscoveryError, EnsurePolicy};
use mock_gateway::{INSTANCE_ID, StandaloneGateway};
use serde_json::json;
use std::time::{Duration, Instant};
use talaria_app::doctor::DoctorService;
use talaria_core::doctor::{
    CheckId, GatewayFacts, LocalConfigFacts, McpFacts, ModelFacts, PostResult, ProbeGap,
    ProbeResult, RecordingMode, RestartEffect, RestartInput, RestartOutcome, RestartState,
    Severity, StatusFacts, WorkSummary, diagnose, exit_code, render_json, render_text,
    restart_update,
};
use tempfile::TempDir;

const MODEL: &str = "setup.runtime_check";
const MCP: &str = "mcp.servers.status";

fn service(server: &StandaloneGateway) -> DoctorService {
    DoctorService::new(server.home().to_owned()).with_user_home(server.home().to_owned())
}

fn ready_model() -> serde_json::Value {
    json!({"ok":true, "provider":"example", "model":"small"})
}

fn servers(names: &[&str], status: &str) -> serde_json::Value {
    let rows: Vec<_> = names
        .iter()
        .map(|name| {
            json!({
                "name":name,"status":status,"connected":status == "connected","source":"config",
                "transport":"stdio","tools":1,"disabled":false
            })
        })
        .collect();
    json!({"checked_at":1, "servers":rows})
}

fn gateway() -> (TempDir, StandaloneGateway) {
    let temp = TempDir::new().expect("temporary home");
    let gateway = StandaloneGateway::start(temp.path());
    gateway.doctor_set_revision(hermes_contract::pinned::COMMIT);
    (temp, gateway)
}
fn row(report: &talaria_core::doctor::Report, id: CheckId) -> &talaria_core::doctor::Check {
    report
        .checks
        .iter()
        .find(|row| row.id == id)
        .expect("check present")
}
fn header_count(request: &mock_gateway::DoctorHttpSeen, name: &str) -> usize {
    request
        .headers
        .iter()
        .filter(|(key, _)| key == name)
        .count()
}

#[tokio::test]
async fn gather_ready_gateway() {
    let (_temp, server) = gateway();
    server.push_method_result(MODEL, ready_model());
    server.push_method_result(MCP, servers(&[], "connected"));
    let facts = service(&server).gather("fixture").await;
    let report = diagnose(&facts);
    // A healthy configuration adds no row.
    assert_eq!(report.checks.len(), 11);
    assert!(
        report.checks[..10]
            .iter()
            .all(|row| row.severity == Severity::Ok)
    );
    assert_eq!(report.checks[10].severity, Severity::Info);
    assert!(matches!(facts.status, StatusFacts::Read(_)));
    let control = server.control_requests();
    assert_eq!(control.iter().filter(|r| r.verb == "identify").count(), 1);
    assert_eq!(
        control
            .iter()
            .filter(|r| r.verb == "session-ticket")
            .count(),
        2
    );
    let tickets = server.ticket_records();
    let mut purposes: Vec<_> = tickets.iter().map(|t| t.purpose.as_str()).collect();
    purposes.sort_unstable();
    assert_eq!(
        purposes,
        ["interactive", "native-http"],
        "the attach and the settings read"
    );
    // The settings read is plain HTTP with its own ticket, not a second connection.
    assert_eq!(server.websocket_connections(), 1);
    let config = server.config_requests();
    assert_eq!(config.len(), 1);
    assert_eq!(config[0].method, "GET");
    assert!(config[0].target.starts_with("/api/config"));
    let http = server.doctor_http_requests();
    assert_eq!(http.len(), 1);
    assert_eq!(http[0].method, "GET");
    assert_eq!(http[0].target, "/api/status");
    assert_eq!(header_count(&http[0], "x-hermes-gateway-ticket"), 0);
    assert_eq!(header_count(&http[0], "origin"), 0);
}

#[tokio::test]
async fn gather_reports_the_two_harmful_settings_as_warnings() {
    let (_temp, server) = gateway();
    server.set_config_reply(serde_json::json!({
        "compression": {"in_place": false},
        "agent": {"max_turns": 60}
    }));
    let facts = service(&server).gather("fixture").await;
    let report = diagnose(&facts);
    assert_eq!(report.checks.len(), 13);
    assert_eq!(report.checks[7].id, CheckId::Compression);
    assert_eq!(report.checks[8].id, CheckId::StepCap);
    assert!(
        report.checks[7..9]
            .iter()
            .all(|row| row.severity == Severity::Warn)
    );
}

#[tokio::test]
async fn gather_shows_an_unreadable_configuration_as_an_info_row() {
    let (_temp, server) = gateway();
    // An answer that is not a configuration cannot be read; nothing else about the report changes.
    server.set_config_reply(serde_json::json!(["not", "an", "object"]));
    let facts = service(&server).gather("fixture").await;
    let report = diagnose(&facts);
    assert_eq!(report.checks.len(), 12);
    assert_eq!(report.checks[7].id, CheckId::Settings);
    assert_eq!(report.checks[7].severity, Severity::Info);
    assert!(
        report.checks[..7]
            .iter()
            .all(|row| row.severity == Severity::Ok)
    );
}

#[tokio::test]
async fn gather_not_ready_gateway() {
    for state in ["starting", "failed"] {
        let (_temp, server) = gateway();
        server.doctor_set_state(state);
        let facts = service(&server).gather("fixture").await;
        assert!(
            matches!(&facts.gateway, GatewayFacts::NotReady { state: got, .. } if got == state)
        );
        let served = &facts
            .identity
            .as_ref()
            .expect("raw identity retained")
            .served;
        assert_eq!(served, &["default", "fixture"]);
        let report = diagnose(&facts);
        assert_eq!(row(&report, CheckId::HermesVersion).severity, Severity::Ok);
        assert_eq!(
            server
                .control_requests()
                .iter()
                .filter(|r| r.verb == "identify")
                .count(),
            1
        );
        assert_eq!(server.tickets_issued(), 0);
        assert_eq!(server.websocket_connections(), 0);
        assert!(server.doctor_http_requests().is_empty());
    }
}

#[tokio::test]
async fn gather_no_gateway() {
    let temp = TempDir::new().expect("temporary home");
    let service = DoctorService::new(temp.path().to_owned()).with_user_home(temp.path().to_owned());
    assert!(matches!(service.options.ensure, EnsurePolicy::Never));
    let facts = service.gather("fixture").await;
    let report = diagnose(&facts);
    let gateway = row(&report, CheckId::Gateway);
    assert_eq!(gateway.severity, Severity::Fail);
    assert_eq!(gateway.summary, DiscoveryError::NoGateway.to_string());
    assert_eq!(
        gateway.fix.as_deref(),
        Some(DiscoveryError::NoGateway.next_step())
    );
    assert_eq!(
        report
            .checks
            .iter()
            .filter(|check| check.severity == Severity::Skip)
            .count(),
        7
    );
}

#[tokio::test]
async fn both_probes_share_one_interactive_profile_ticket_and_overlap() {
    let (_temp, server) = gateway();
    let delay = Duration::from_millis(300);
    server.push_method_result_after(MODEL, delay, ready_model());
    server.push_method_result_after(MCP, delay, servers(&["a", "b", "c"], "connected"));
    let service = service(&server);
    let facts = tokio::time::timeout(service.options.control_timeout, service.gather("fixture"))
        .await
        .expect("one batched status request should cover all three servers");
    assert_eq!(
        facts.model,
        ModelFacts::Ready {
            provider: "example".into(),
            model: "small".into()
        }
    );
    assert!(matches!(facts.mcp, McpFacts::Servers(ref rows) if rows.len() == 3));
    let tickets: Vec<_> = server
        .ticket_records()
        .into_iter()
        .filter(|t| t.purpose == "interactive")
        .collect();
    assert_eq!(tickets.len(), 1);
    assert_eq!(tickets[0].scope, "profile");
    assert_eq!(
        tickets[0].profile_id,
        server.home().join("profiles/fixture").to_string_lossy()
    );
    assert_eq!(server.websocket_connections(), 1);
    let model = server.requests(MODEL);
    let mcp = server.requests(MCP);
    assert_eq!((model.len(), mcp.len()), (1, 1));
    assert_eq!(model[0].connection, mcp[0].connection);
    assert_eq!(model[0].params, json!({"profile":"fixture"}));
    assert_eq!(mcp[0].params, model[0].params);
    let replies: Vec<_> = server
        .written()
        .into_iter()
        .filter(|frame| matches!(frame.method.as_str(), MODEL | MCP))
        .collect();
    assert_eq!(replies.len(), 2);
    assert!(
        replies
            .iter()
            .all(|reply| model[0].at < reply.at && mcp[0].at < reply.at)
    );
    let methods: Vec<_> = server
        .seen()
        .into_iter()
        .filter_map(|frame| frame.method)
        .collect();
    assert!(
        methods.iter().all(|m| matches!(
            m.as_str(),
            MODEL | MCP | "runtime.describe" | "client.capabilities" | "client.hello"
        )),
        "{methods:?}"
    );
}

#[tokio::test]
async fn an_unserved_profile_skips_both_probes() {
    let (_temp, server) = gateway();
    let facts = service(&server).gather("not-served").await;
    let report = diagnose(&facts);
    for id in [CheckId::Model, CheckId::McpServers] {
        assert_eq!(row(&report, id).severity, Severity::Skip);
    }
    assert_eq!(server.websocket_connections(), 0);
    assert!(server.requests(MODEL).is_empty() && server.requests(MCP).is_empty());
}

#[tokio::test]
async fn malformed_replies_cannot_claim_readiness_or_failure() {
    let (_temp, server) = gateway();
    server.push_method_result(MODEL, json!({"error":"unverified"}));
    server.push_method_result(MCP, json!({"checked_at":1, "servers":[{}]}));
    let facts = service(&server).gather("fixture").await;
    assert_eq!(facts.model, ModelFacts::Unavailable(ProbeGap::Other));
    assert_eq!(facts.mcp, McpFacts::Unavailable(ProbeGap::Other));
    assert_eq!(exit_code(&diagnose(&facts), None), 0);
}

#[tokio::test]
async fn viewer_grant_denial_and_missing_methods_are_information() {
    for (code, reason, gap) in [
        (4001, "permission_denied", ProbeGap::Denied),
        (-32601, "unknown_method", ProbeGap::MethodMissing),
        (-32603, "internal_error", ProbeGap::Other),
    ] {
        let (_temp, server) = gateway();
        // A viewer cannot create a session, so the gateway refuses the readiness call.
        for method in [MODEL, MCP] {
            server.script_error(method, Some("fixture"), code, reason);
        }
        let facts = service(&server).gather("fixture").await;
        assert_eq!(facts.model, ModelFacts::Unavailable(gap));
        assert_eq!(facts.mcp, McpFacts::Unavailable(gap));
        let report = diagnose(&facts);
        for id in [CheckId::Model, CheckId::McpServers] {
            let check = row(&report, id);
            assert_eq!(check.severity, Severity::Info);
            assert!(check.summary.contains("this gateway does not report it"));
        }
        assert_eq!(exit_code(&report, None), 0);
    }
}

#[tokio::test]
async fn stalled_probes_are_bounded_and_do_not_fail_the_attachment() {
    let (_temp, server) = gateway();
    for method in [MODEL, MCP] {
        server.set_silent(method, true);
    }
    let mut service = service(&server);
    service.options.control_timeout = Duration::from_millis(500);
    let started = Instant::now();
    let facts = tokio::time::timeout(Duration::from_secs(3), service.gather("fixture"))
        .await
        .unwrap();
    assert_eq!(facts.model, ModelFacts::Unavailable(ProbeGap::TimedOut));
    assert_eq!(facts.mcp, McpFacts::Unavailable(ProbeGap::TimedOut));
    assert!(started.elapsed() >= service.options.control_timeout);
    let report = diagnose(&facts);
    assert_eq!(row(&report, CheckId::Attach).severity, Severity::Ok);
    assert_eq!(row(&report, CheckId::Model).severity, Severity::Info);
    assert_eq!(exit_code(&report, None), 0);
}

#[tokio::test]
async fn failed_model_and_server_names_are_scrubbed_before_output() {
    let (_temp, server) = gateway();
    let private = format!("{}/private {}", server.home().display(), "z".repeat(48));
    server.push_method_result(
        MODEL,
        json!({"ok":false, "error":format!("credentials missing {private}")}),
    );
    server.push_method_result(MCP, servers(&["notes", &private], "failed"));
    let facts = service(&server).gather("fixture").await;
    let report = diagnose(&facts);
    assert_eq!(exit_code(&report, None), 1);
    assert_eq!(row(&report, CheckId::Model).severity, Severity::Fail);
    assert_eq!(row(&report, CheckId::McpServers).severity, Severity::Warn);
    for output in [
        render_text(&report),
        render_json(&report, None, &facts.pin, &facts.talaria_version),
    ] {
        assert!(output.contains("credentials missing"));
        assert!(output.contains("notes"));
        assert!(!output.contains("private"));
        assert!(!output.contains(&"z".repeat(40)));
    }
}

#[tokio::test]
async fn offline_local_rows_use_the_user_home_and_effective_recovery_mode() {
    use std::fs;
    let hermes = TempDir::new().unwrap();
    let user = TempDir::new().unwrap();
    let service =
        DoctorService::new(hermes.path().to_owned()).with_user_home(user.path().to_owned());
    let path = user.path().join(".talaria/config.toml");
    fs::create_dir(path.parent().unwrap()).unwrap();
    let missing = service.gather("fixture").await;
    assert_eq!(missing.local_config, LocalConfigFacts::Missing);
    assert_eq!(missing.flight.mode, RecordingMode::Full);
    assert_eq!(missing.model, ModelFacts::NotTried);
    assert_eq!(missing.mcp, McpFacts::NotTried);
    fs::write(&path, "[flight]\nmode = 'off'").unwrap();
    let clean = service.gather("fixture").await;
    assert_eq!(clean.local_config, LocalConfigFacts::Clean);
    assert_eq!(clean.flight.mode, RecordingMode::Off);
    fs::write(&path, "unknown = 1").unwrap();
    let ordinary = service.gather("fixture").await;
    assert_eq!(
        ordinary.local_config,
        LocalConfigFacts::Notices {
            count: 1,
            fail_safe: false
        }
    );
    fs::write(&path, "[history]\nsave = 'yes'").unwrap();
    let invalid = service.gather("fixture").await;
    assert_eq!(
        invalid.local_config,
        LocalConfigFacts::Notices {
            count: 1,
            fail_safe: true
        }
    );
    assert_eq!(invalid.flight.mode, RecordingMode::Metadata);
    assert!(invalid.flight.fail_safe);
    fs::write(&path, "[broken").unwrap();
    let broken = service.gather("fixture").await;
    assert!(matches!(
        broken.local_config,
        LocalConfigFacts::Syntax {
            line: Some(1),
            column: Some(_),
            backup_age_seconds: None
        }
    ));
    assert!(broken.flight.fail_safe);
    fs::write(
        path.with_added_extension("last-good"),
        "[flight]\nmode = 'off'",
    )
    .unwrap();
    fs::write(&path, [0xff]).unwrap();
    let recovered = service.gather("fixture").await;
    assert!(matches!(
        recovered.local_config,
        LocalConfigFacts::Unreadable {
            backup_age_seconds: Some(_)
        }
    ));
    assert_eq!(recovered.flight.mode, RecordingMode::Off);
    assert!(!recovered.flight.fail_safe);
    let report = diagnose(&recovered);
    assert_eq!(
        row(&report, CheckId::TalariaConfig).severity,
        Severity::Fail
    );
    assert!(
        row(&report, CheckId::FlightRecorder)
            .summary
            .contains("off")
    );
}

#[tokio::test]
async fn restart_against_mock() {
    let (_temp, server) = gateway();
    let service = service(&server);
    assert_eq!(
        service.active_work().await,
        Ok(WorkSummary { chat: 2, other: 1 })
    );
    assert_eq!(
        service.post_restart(INSTANCE_ID, "fixture").await,
        PostResult::Accepted
    );
    let controls = server.control_requests();
    assert_eq!(controls.iter().filter(|r| r.verb == "identify").count(), 1);
    let tickets = server.ticket_records();
    assert_eq!(tickets.len(), 1);
    assert_eq!(tickets[0].purpose, "native-http");
    assert_eq!(tickets[0].profile_id, server.home().to_string_lossy());
    let http = server.doctor_http_requests();
    assert_eq!(http.len(), 1);
    assert_eq!(
        (&*http[0].method, &*http[0].target, &*http[0].body),
        ("POST", "/api/gateway/restart", "")
    );
    assert_eq!(header_count(&http[0], "x-hermes-gateway-ticket"), 1);
    assert_eq!(header_count(&http[0], "origin"), 0);
    server.doctor_new_after(2);
    let old = INSTANCE_ID.to_owned();
    let (mut state, _) = restart_update(
        RestartState::Requesting {
            old_instance: old.clone(),
        },
        RestartInput::Posted(PostResult::Accepted),
    );
    for second in 1..=2 {
        (state, _) = restart_update(state, RestartInput::Tick(Duration::from_secs(second)));
        let probe = service.probe().await;
        let (next, effects) = restart_update(state, RestartInput::Probe(probe));
        state = next;
        if second == 2 {
            assert!(effects.contains(&RestartEffect::RerunChecks));
        }
    }
    assert!(matches!(
        state,
        RestartState::Done(RestartOutcome::Restarted { .. })
    ));
    let facts = service.gather("fixture").await;
    let output = format!("{} {state:?}", render_text(&diagnose(&facts)));
    assert!(!output.contains("private goal marker"));
    assert!(!output.contains("agent:main:x"));
    assert!(!output.contains("agent:main:y"));

    let (_temp, changed) = gateway();
    changed.doctor_set_instance("33333333333333333333333333333333");
    let result = DoctorService::new(changed.home().to_owned())
        .post_restart(INSTANCE_ID, "fixture")
        .await;
    assert_eq!(result, PostResult::Changed);
    assert!(changed.doctor_http_requests().is_empty());
}

#[tokio::test]
async fn restart_refusals() {
    for status in [401, 503, 500] {
        let (_temp, server) = gateway();
        server.doctor_restart_status(status);
        let result = DoctorService::new(server.home().to_owned())
            .post_restart(INSTANCE_ID, "fixture")
            .await;
        match result {
            PostResult::Refused {
                http_status,
                detail,
            } => {
                assert_eq!(http_status, Some(status));
                assert!(!detail.contains(server.home().to_string_lossy().as_ref()));
            }
            other => panic!("expected refusal, got {other:?}"),
        }
        assert_eq!(
            server.doctor_http_requests().len(),
            if status == 401 { 2 } else { 1 }
        );
    }
    let (_temp, server) = gateway();
    server.doctor_drop_restart(true);
    let result = DoctorService::new(server.home().to_owned())
        .post_restart(INSTANCE_ID, "fixture")
        .await;
    assert_eq!(result, PostResult::Unknown);
    let (state, effects) = restart_update(
        RestartState::Requesting {
            old_instance: INSTANCE_ID.into(),
        },
        RestartInput::Posted(result),
    );
    assert!(matches!(
        state,
        RestartState::Waiting {
            unknown_request: true,
            ..
        }
    ));
    assert!(effects.contains(&RestartEffect::ProbeAfter(Duration::from_secs(1))));
    assert_ne!(
        DoctorService::new(server.home().to_owned()).probe().await,
        ProbeResult::NotAnswering
    );
}
