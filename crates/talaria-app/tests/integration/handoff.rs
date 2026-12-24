//! Exercise the local command through the application loop and the mock gateway.

use crate::directory_drive::{Rig, drive_setup, locked};
use crate::mock_gateway::{MockGateway, SESSION_ID};
use hermes_client::liveness::GatewayDial;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use talaria_app::app::{
    AppEffect, AppMessage, AppState, LinkView, Slash, UserAction, slash_line, update,
};
use talaria_app::commands::CommandService;
use talaria_app::connection::ConnectionService;
use talaria_app::launch::{RemoteTarget, StartMode};
use talaria_app::sessions::OpenedSession;
use talaria_core::commands::CommandOutcome;

const SUMMARY: &str = "Hermes runs one summary turn on the destination platform";
const CONTINUED: &str = "Continued on telegram. Reopen here with talaria --resume stored-1.";
const OWNED: &str = "Hermes still owns the handoff";

fn queue(gateway: &MockGateway) {
    gateway.push_matched_result(
        "handoff.request",
        json!({"session_id":SESSION_ID,"platform":"telegram"}),
        json!({"queued":true,"session_key":SESSION_ID,"platform":"telegram","home_name":"Home"}),
    );
}

fn status(gateway: &MockGateway, state: &str) {
    gateway.push_matched_result(
        "handoff.state",
        json!({"session_id":SESSION_ID}),
        json!({"state":state,"platform":"telegram","error":""}),
    );
}

#[tokio::test]
async fn local_dispatch_never_sends_handoff_to_slash_exec() {
    let (gateway, client, _inbound) = MockGateway::start().await;
    let mut service = CommandService::new(client);
    for line in ["/handoff", "/handoff telegram", "/HANDOFF telegram"] {
        assert!(matches!(slash_line(line), Slash::Local(..)), "{line}");
        assert_eq!(
            service.execute(SESSION_ID, line).await,
            CommandOutcome::Nothing
        );
        assert_eq!(
            service.runner(None).dispatch(SESSION_ID, line).await,
            CommandOutcome::Nothing
        );
    }
    assert!(gateway.requests("slash.exec").is_empty());
    assert!(gateway.requests("command.dispatch").is_empty());
}

#[test]
fn bare_handoff_lists_only_ready_destinations_in_one_notice() {
    let rig = Rig::start();
    let gateway = &rig.gateway;
    gateway.configure_rest_route("GET", "/api/messaging/platforms?profile=fixture", |_| {
        (
            200,
            json!({"platforms":[
                {"id":"telegram","enabled":true,"home_channel":{"name":"Home"}},
                {"id":"discord","enabled":true,"home_channel":{"name":"Home"}},
                {"id":"signal","enabled":false,"home_channel":{"name":"Home"}},
                {"id":"matrix","enabled":true}
            ]}),
        )
    });
    let (_, log) = gateway.block_on(rig.drive(StartMode::New, |driver| async move {
        driver.opened().await;
        driver.submit("/handoff");
        driver.line("discord, telegram").await;
        driver.quit();
    }));
    let log = locked(&log);
    let choices: Vec<_> = log
        .lines
        .iter()
        .filter(|line| line.contains("/handoff <platform>"))
        .collect();
    assert_eq!(
        choices,
        ["· Use /handoff <platform> with one of discord, telegram."]
    );
    assert!(gateway.requests("handoff.request").is_empty());
    assert!(gateway.requests("slash.exec").is_empty());
}

#[test]
fn remote_handoff_skips_local_metadata_and_reports_a_failure_after_queueing() {
    let rig = Rig::start();
    let gateway = &rig.gateway;
    let failure = "The destination is offline.";
    queue(gateway);
    // Other start-up work may still be asking this machine's gateway for tickets, so count
    // only reads of the platform list.
    let read = Arc::new(AtomicUsize::new(0));
    let reads = Arc::clone(&read);
    gateway.configure_rest_route(
        "GET",
        "/api/messaging/platforms?profile=fixture",
        move |_| {
            reads.fetch_add(1, Ordering::SeqCst);
            (200, json!({"platforms":[]}))
        },
    );
    gateway.push_matched_result(
        "handoff.state",
        json!({"session_id":SESSION_ID}),
        json!({"state":"failed","platform":"telegram","error":failure}),
    );
    gateway.block_on(async {
        let launch = rig.launch(StartMode::New);
        let mut setup = rig.setup();
        let dial = GatewayDial::new(setup.home.clone(), launch.profile.clone());
        let connection = ConnectionService::open_with_dial(&launch, dial)
            .await
            .unwrap();
        setup.preopened = Some(connection.with_remote(RemoteTarget {
            remote_arg: Some("work".into()),
            cwd: None,
        }));
        setup.remote_gateway = true;
        drive_setup(launch, setup, |driver| async move {
            driver.opened().await;
            driver.submit("/handoff");
            driver.line("Try /handoff <platform> directly").await;
            driver.submit("/handoff telegram");
            driver.line(failure).await;
            driver.quit();
        })
        .await;
    });
    assert_eq!(read.load(Ordering::SeqCst), 0, "local platforms were read");
    assert_eq!(gateway.requests("handoff.request").len(), 1);
    assert!(gateway.requests("slash.exec").is_empty());
    assert!(gateway.violations().is_empty());
}

#[test]
fn summary_is_upfront_and_completion_keeps_the_session_attached() {
    let rig = Rig::start();
    let gateway = &rig.gateway;
    queue(gateway);
    for state in ["pending", "running", "completed"] {
        status(gateway, state);
    }
    let mut launch = rig.launch(StartMode::New);
    launch.profile = "default".into();
    let (_, log) = gateway.block_on(rig.drive_launch(launch, |driver| async move {
        driver.opened().await;
        gateway.hold("handoff.request");
        driver.submit("/handoff telegram");
        driver.line(SUMMARY).await;
        gateway.release("handoff.request");
        driver.line(CONTINUED).await;
        assert!(gateway.requests("session.detach").is_empty());
        driver.quit();
    }));
    let log = locked(&log);
    let notices: Vec<_> = log
        .lines
        .iter()
        .filter(|line| line.contains("handoff") || line.contains(SUMMARY))
        .collect();
    assert!(notices[0].contains(SUMMARY) && notices[0].contains("tokens"));
    assert_eq!(gateway.requests("handoff.request").len(), 1);
    assert_eq!(gateway.requests("handoff.state").len(), 3);
    assert!(gateway.requests("handoff.fail").is_empty());
    assert!(gateway.requests("slash.exec").is_empty());
    assert!(gateway.requests("prompt.submit").is_empty());
    assert!(gateway.violations().is_empty());
}

#[test]
fn completion_quotes_the_stored_id_and_keeps_the_selected_profile() {
    let rig = Rig::start();
    let gateway = &rig.gateway;
    let mut snapshot = crate::mock_gateway::recorded_create_snapshot();
    snapshot["stored_session_id"] = json!("stored 1;demo");
    gateway.set_create_template(snapshot);
    queue(gateway);
    status(gateway, "completed");
    let (_, log) = gateway.block_on(rig.drive(StartMode::New, |driver| async move {
        driver.opened().await;
        driver.submit("/handoff telegram");
        driver.line("Continued on telegram").await;
        driver.quit();
    }));
    assert!(locked(&log).lines.iter().any(|line| {
        line.ends_with("Reopen here with talaria --resume 'stored 1;demo' --profile fixture.")
    }));
}

#[test]
fn refusal_is_verbatim_and_method_not_found_is_actionable() {
    let missing = "no home channel configured for telegram; set one with /sethome on the destination chat first";
    for (code, reason, expected) in [
        (4001, missing, missing),
        (
            -32601,
            "unknown method",
            "This Hermes gateway does not offer hand-off to a messaging platform (Hermes v0.23.2 or newer does).",
        ),
    ] {
        let rig = Rig::start();
        let gateway = &rig.gateway;
        gateway.script_error("handoff.request", None, code, reason);
        let (_, log) = gateway.block_on(rig.drive(StartMode::New, |driver| async move {
            driver.opened().await;
            driver.submit("/handoff telegram");
            driver.line(expected).await;
            driver.quit();
        }));
        assert!(locked(&log).lines.contains(&format!("· {expected}")));
        assert!(gateway.requests("handoff.state").is_empty());
        assert!(gateway.requests("slash.exec").is_empty());
    }
}

#[test]
fn escape_cancels_only_pending_work_and_respects_a_concurrent_claim() {
    for (state, claimed, expected) in [
        ("pending", false, "Handoff cancelled"),
        ("pending", true, OWNED),
        ("running", true, OWNED),
    ] {
        let rig = Rig::start();
        let gateway = &rig.gateway;
        queue(gateway);
        if state == "running" {
            status(gateway, state);
        } else {
            gateway.set_silent("handoff.state", true);
            gateway.push_matched_result(
                "handoff.fail",
                json!({"session_id":SESSION_ID,"error":"cancelled in Talaria"}),
                json!({"failed":!claimed,"state":if claimed {"running"} else {"failed"}}),
            );
        }
        gateway.block_on(rig.drive(StartMode::New, |driver| async move {
            driver.opened().await;
            driver.submit("/handoff telegram");
            driver
                .line(if state == "running" {
                    "Handoff running"
                } else {
                    "Handoff pending"
                })
                .await;
            gateway.wait_for_request("handoff.state", 0).await;
            // Normal-mode Vim Esc is ineligible for rewind but still controls the handoff.
            driver.send(UserAction::Escape { eligible: !claimed });
            driver.line(expected).await;
            driver.quit();
        }));
        assert_eq!(
            gateway.requests("handoff.fail").len(),
            usize::from(state == "pending")
        );
        assert!(gateway.requests("session.interrupt").is_empty());
        assert!(gateway.violations().is_empty());
    }
}

#[test]
fn a_late_completion_after_switching_sessions_stays_off_screen() {
    let rig = Rig::start();
    let gateway = &rig.gateway;
    queue(gateway);
    // Holding a method also blocks later reads on that socket. Leave only the poll unanswered.
    gateway.set_silent("handoff.state", true);
    let (_, log) = gateway.block_on(rig.drive(StartMode::New, |driver| async move {
        driver.opened().await;
        driver.submit("/handoff telegram");
        let poll = gateway.wait_for_request("handoff.state", 0).await;
        driver.submit("/clear");
        driver.session("local-session-2").await;
        gateway
            .send_raw_text(
                &json!({
                    "jsonrpc":"2.0", "id":poll.id,
                    "result":{"state":"completed","platform":"telegram","error":""}
                })
                .to_string(),
            )
            .await;
        gateway.script_error("handoff.request", None, 4001, "second session refused");
        driver.submit("/handoff telegram");
        driver.line("second session refused").await;
        driver.quit();
    }));
    assert!(
        !locked(&log)
            .lines
            .iter()
            .any(|line| line.contains("Continued on"))
    );
    assert!(gateway.requests("handoff.fail").is_empty());
    assert_eq!(gateway.requests("handoff.request").len(), 2);
}

#[test]
fn an_active_foreground_turn_refuses_handoff_locally() {
    for command in ["/handoff", "/handoff telegram"] {
        let rig = Rig::start();
        rig.gateway
            .set_resume_snapshot(crate::mock_gateway::data_snapshot("running_turn.json"));
        let gateway = &rig.gateway;
        gateway.block_on(rig.drive(
            StartMode::Resume(Some(SESSION_ID.into())),
            |driver| async move {
                driver.opened().await;
                driver.submit(command);
                driver.line("Finish the current turn before /handoff").await;
                driver.quit();
            },
        ));
        assert!(gateway.requests("handoff.request").is_empty());
        assert!(gateway.requests("slash.exec").is_empty());
    }
}

#[test]
fn the_same_session_id_on_a_different_host_or_profile_starts_a_fresh_watch() {
    for host in [true, false] {
        let mut state = AppState::new("launch-1");
        let mut snapshot = crate::mock_gateway::recorded_resume_snapshot();
        snapshot["prompts"] = json!([]);
        state.opened = Some(OpenedSession::from_snapshot(
            serde_json::from_value(snapshot).unwrap(),
        ));
        state.link_state = LinkView::Connected;
        let submit = |state: &mut AppState| {
            update(
                state,
                AppMessage::User(UserAction::Submit("/handoff telegram".into())),
            )
        };
        let announced = |effects: &[AppEffect]| {
            effects.iter().any(|effect| matches!(effect, AppEffect::CommitLines(lines) if lines.iter().any(|line| line.contains(SUMMARY))))
        };
        assert!(announced(&submit(&mut state)));
        assert!(!announced(&submit(&mut state)));
        if host {
            state
                .link_epoch
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        } else {
            state.profile = "other".into();
        }
        assert!(announced(&submit(&mut state)));
    }
}
