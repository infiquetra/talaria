//! Headless runs against the in-process mock gateway, in real time.

use crate::mock_gateway;

use std::time::{Duration, Instant};

use mock_gateway::{HeadlessScenario, StandaloneGateway};
use serde_json::json;
use talaria_app::headless::run::{
    CallReply, HeadlessEffect, HeadlessInput, HeadlessRun, StopCause, SubmitReply,
};
use talaria_app::headless::service::{HeadlessTimings, run_headless};
use talaria_app::headless::{OutputFormat, PrintOptions};
use talaria_app::launch::{Launch, RemoteTarget, StartMode};

async fn open_remote(
    launch: &Launch,
    home: &std::path::Path,
    folder: Option<&str>,
) -> Result<talaria_app::connection::OpenConnection, talaria_app::failure::LaunchFailure> {
    let dial = hermes_client::liveness::GatewayDial::new(home.to_owned(), launch.profile.clone());
    let connection =
        talaria_app::connection::ConnectionService::open_with_dial(launch, dial).await?;
    Ok(connection.with_remote(RemoteTarget {
        remote_arg: Some("work".into()),
        cwd: folder.map(str::to_owned),
    }))
}

#[test]
fn remote_bg_uses_the_gateway_folder_and_never_retries_a_lost_submission() {
    use talaria_app::bg::{
        CancelToken, LaunchConn, LaunchIds, LaunchOrigin, LaunchOutcome, LaunchRequest, run_launch,
    };
    use talaria_app::worktree::GitRunner;

    for folder in [
        None,
        Some("/srv/remote/"),
        Some("/srv/missing"),
        Some("/srv/cancel"),
    ] {
        let home = tempfile::tempdir().unwrap();
        let gateway = StandaloneGateway::start(home.path());
        gateway.serve_folders(&["/srv/remote/", "/srv/cancel"]);
        if folder.is_none() {
            gateway.queue_behavior("prompt.submit", mock_gateway::Behavior::DropBeforeReply);
        } else if folder == Some("/srv/cancel") {
            gateway.hold("session.create");
        }
        let launch = launch();
        let result = gateway.block_on(async {
            let conn =
                LaunchConn::opened(open_remote(&launch, gateway.home(), folder).await.unwrap());
            let request = LaunchRequest {
                prompt: "ping".into(),
                folder: launch.folder.clone(),
                profile: launch.profile.clone(),
                model: None,
                provider: None,
                effort: None,
                worktree: None,
                origin: LaunchOrigin::CommandLine,
            };
            let ids = LaunchIds {
                request_id: "req-1".into(),
                submission_id: "sub-1".into(),
            };
            let cancel = CancelToken::new();
            let git = GitRunner::from_env();
            let interrupt = async {
                if folder == Some("/srv/cancel") {
                    gateway.wait_for_request("session.create", 0).await;
                    cancel.cancel();
                    gateway.release("session.create");
                }
            };
            let (outcome, ()) = tokio::join!(
                run_launch(&conn, &git, request, ids, None, cancel.clone()),
                interrupt,
            );
            conn.close().await;
            outcome
        });
        let create = &gateway.requests("session.create")[0].params;
        assert_eq!(create.get("cwd"), folder.map(|path| json!(path)).as_ref());
        match (folder, &result) {
            (None, LaunchOutcome::Unknown { .. }) => {}
            (Some("/srv/cancel"), LaunchOutcome::Interrupted { .. }) => {
                assert!(gateway.requests("prompt.submit").is_empty());
                assert_eq!(gateway.requests("session.detach").len(), 1);
                continue;
            }
            (Some("/srv/remote/"), LaunchOutcome::Launched(launched)) => {
                assert_eq!(launched.cwd.to_str(), folder);
            }
            (Some("/srv/missing"), LaunchOutcome::NotStarted { error, .. }) => {
                assert!(error.what.contains("/srv/missing"), "{error:?}");
                assert!(gateway.requests("prompt.submit").is_empty());
                continue;
            }
            _ => panic!("unexpected launch for {folder:?}: {result:?}"),
        }
        assert_eq!(gateway.requests("prompt.submit").len(), 1);
    }
}

fn launch() -> Launch {
    Launch {
        mode: StartMode::New,
        model: None,
        provider: None,
        effort: None,
        profile: "fixture".to_string(),
        folder: std::path::PathBuf::from("/work/proj"),
        record: None,
        bench_replay: None,
        no_ensure: true,
    }
}

fn options() -> PrintOptions {
    PrintOptions {
        prompt_arg: Some("hello".to_string()),
        format: OutputFormat::Text,
        timeout: None,
    }
}

async fn run_once(
    scenario: HeadlessScenario,
    mode: StartMode,
) -> talaria_app::headless::output::HeadlessResult {
    tokio::task::spawn_blocking(move || {
        let home = tempfile::tempdir().expect("home");
        let gateway = StandaloneGateway::start(home.path());
        gateway.configure_headless(scenario);
        let mut launch = launch();
        launch.mode = mode;
        let timings = HeadlessTimings::scaled_for_tests();
        gateway.block_on(async {
            let (tx, stops) = tokio::sync::mpsc::channel(8);
            let mock = (*gateway).clone();
            let driver = tokio::spawn(async move {
                tokio::time::timeout(Duration::from_secs(2), async {
                    while mock.requests("prompt.submit").is_empty() {
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    match scenario {
                        HeadlessScenario::StartedStop => {
                            let _ = tx.send(StopCause::Signal(15)).await;
                        }
                        HeadlessScenario::QueuedStop => {
                            let _ = tx.send(StopCause::Timeout).await;
                        }
                        HeadlessScenario::ServerRequest => {
                            let _foreign = mock.server_request("sudo").await;
                            tokio::time::sleep(Duration::from_millis(20)).await;
                            mock.send_event("message.start", serde_json::json!({}))
                                .await;
                            tokio::time::sleep(Duration::from_millis(10)).await;
                            let id = mock.server_request("sudo").await;
                            while mock.answers_for(&id).is_empty() {
                                tokio::time::sleep(Duration::from_millis(1)).await;
                            }
                            let frame = mock_gateway::headless_events().pop().expect("completion");
                            mock.send_event("message.complete", frame["params"]["payload"].clone())
                                .await;
                        }
                        _ => {}
                    }
                })
                .await
                .expect("the scenario reached its trigger");
            });
            let done = tokio::time::timeout(
                Duration::from_secs(5),
                run_headless(
                    &launch,
                    &options(),
                    "hello".to_string(),
                    gateway.home(),
                    Instant::now(),
                    stops,
                    timings,
                ),
            )
            .await
            .expect("the headless run finished");
            driver.await.expect("the scenario driver finished");
            done
        })
    })
    .await
    .expect("the mock gateway thread finished")
}

#[tokio::test]
async fn new_session_one_turn_completed() {
    // A new headless session runs one turn, detaches without ending the
    // session, and exits zero with the answer.
    let done = run_once(HeadlessScenario::Complete, StartMode::New).await;
    assert_eq!(done.exit_code, 0);
    assert_eq!(done.text, "5555");
}

#[test]
fn remote_print_and_stream_submit_one_finite_turn_and_detach() {
    use talaria_app::headless::service::run_headless_with;
    use talaria_app::headless::stream_service::{StreamSource, run_stream_with};

    for (stream, folder) in [(false, None), (true, Some("/srv/remote/"))] {
        let home = tempfile::tempdir().unwrap();
        let gateway = StandaloneGateway::start(home.path());
        gateway.configure_headless(HeadlessScenario::Complete);
        gateway.serve_folders(&["/srv/remote/"]);
        let launch = launch();
        gateway.block_on(async {
            let (_tx, stops) = tokio::sync::mpsc::channel(1);
            let timings = HeadlessTimings::scaled_for_tests();
            let mut options = options();
            let connect = async |_| open_remote(&launch, gateway.home(), folder).await;
            if stream {
                options.format = OutputFormat::StreamJson;
                let mut output = Vec::new();
                let code = run_stream_with(
                    &launch,
                    &options,
                    StreamSource::Prompt("hello".into()),
                    connect,
                    Instant::now(),
                    stops,
                    timings,
                    &mut output,
                    None,
                )
                .await;
                assert_eq!(code, 0);
                let text = String::from_utf8(output).unwrap();
                let result: serde_json::Value =
                    serde_json::from_str(text.lines().last().unwrap()).unwrap();
                assert_eq!(result["version"], 1);
                assert_eq!(result["text"], "5555");
            } else {
                let result = run_headless_with(
                    &launch,
                    &options,
                    "hello".into(),
                    connect,
                    Instant::now(),
                    stops,
                    timings,
                )
                .await;
                assert_eq!(result.exit_code, 0, "{:?}", result.error);
                assert_eq!(result.text, "5555");
            }
        });
        let create = &gateway.requests("session.create")[0].params;
        assert_eq!(create["source"], "oneshot");
        assert_eq!(create.get("cwd"), folder.map(|path| json!(path)).as_ref());
        let submits = gateway.requests("prompt.submit");
        assert_eq!(submits.len(), 1);
        assert_eq!(submits[0].params["finite"], true);
        assert_eq!(gateway.requests("session.detach").len(), 1);
    }
}

#[tokio::test]
async fn continue_and_resume_reuse_p1_12_frames() {
    // Continue and resume send the same frames as an interactive open and
    // never create a session.
    for mode in [
        StartMode::Continue,
        StartMode::Resume(Some("local-session-1".to_string())),
    ] {
        let done = run_once(HeadlessScenario::Complete, mode).await;
        assert_eq!(done.exit_code, 0);
    }
}

#[test]
fn remote_print_reports_a_refused_folder_before_submitting() {
    let home = tempfile::tempdir().unwrap();
    let gateway = StandaloneGateway::start(home.path());
    gateway.configure_headless(HeadlessScenario::Complete);
    gateway.serve_folders(&["/srv/available"]);
    let launch = launch();
    let result = gateway.block_on(async {
        let (_tx, stops) = tokio::sync::mpsc::channel(1);
        talaria_app::headless::service::run_headless_with(
            &launch,
            &options(),
            "ping".into(),
            async |_| open_remote(&launch, gateway.home(), Some("/srv/missing")).await,
            Instant::now(),
            stops,
            HeadlessTimings::scaled_for_tests(),
        )
        .await
    });
    assert_eq!(result.exit_code, 4);
    let error = result.error.unwrap();
    assert!(error.what.contains("/srv/missing"), "{error:?}");
    assert!(error.next_step.contains("--cwd"));
    assert!(gateway.requests("prompt.submit").is_empty());
}

#[tokio::test]
async fn completion_before_submit_reply() {
    // The owner may publish before the submit reply lands; the run still
    // settles from its own completion.
    let done = run_once(HeadlessScenario::BeforeReply, StartMode::New).await;
    assert_eq!(done.exit_code, 0);
}

#[tokio::test]
async fn receipt_failure_still_reports_the_answer() {
    // A failed receipt read keeps the live answer, nulls the usage figures,
    // warns once, and still exits zero.
    let done = run_once(HeadlessScenario::ReceiptFailure, StartMode::New).await;
    assert_eq!(done.exit_code, 0);
    assert_eq!(done.text, "5555");
}

#[tokio::test]
async fn sigterm_interrupts_own_turn_only() {
    // A stop on a started turn interrupts with our own generation, never
    // cancels, and exits with the signal code.
    let done = run_once(HeadlessScenario::StartedStop, StartMode::New).await;
    assert_eq!(done.exit_code, 143);
}

#[tokio::test]
async fn timeout_while_queued_cancels_without_interrupt() {
    // A stop on a queued prompt cancels it, waits for the settlement first,
    // never interrupts, and exits 124.
    let done = run_once(HeadlessScenario::QueuedStop, StartMode::New).await;
    assert_eq!(done.exit_code, 124);
}

#[tokio::test]
async fn server_request_of_own_turn_refused_at_once() {
    // A server request on our running turn is refused within a second;
    // another viewer's request stays unanswered.
    let done = run_once(HeadlessScenario::ServerRequest, StartMode::New).await;
    assert_eq!(done.exit_code, 0);
}

#[test]
fn mock_completion_matches_recorded_shape() {
    // Guard: the committed recording and the recorded Hermes frames agree on
    // the completion shape, so the mock builds what Hermes sends.
    use std::collections::BTreeSet;

    let text = std::fs::read_to_string("tests/data/headless/finite_turn.frames.jsonl")
        .expect("the committed recording");
    assert!(!text.contains("/Users/"));
    assert!(!text.contains("/home/"));
    let frames: Vec<serde_json::Value> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("one JSON frame per line"))
        .collect();
    let ours = frames
        .iter()
        .find(|frame| frame["params"]["type"] == "message.complete")
        .expect("a completion frame");
    let keys: BTreeSet<&str> = ours["params"]["payload"]
        .as_object()
        .expect("a payload")
        .keys()
        .map(String::as_str)
        .collect();
    for key in ["text", "content", "admission_id", "outcome", "status"] {
        assert!(keys.contains(key), "the recording lacks {key}");
    }
    let recorded =
        mock_gateway::fixture_event(mock_gateway::Fixture::PlainAnswer, "message.complete");
    let recorded_keys: BTreeSet<&str> = recorded["params"]["payload"]
        .as_object()
        .expect("a payload")
        .keys()
        .map(String::as_str)
        .collect();
    for key in ["text", "content", "admission_id", "outcome", "status"] {
        assert!(
            recorded_keys.contains(key),
            "the recorded frames lack {key}"
        );
    }
}

fn opened_run() -> HeadlessRun {
    let mut run = HeadlessRun::new("hello".to_string());
    let _ = run.step(HeadlessInput::Opened {
        session_id: "local-session-1".to_string(),
        stored_session_id: "local-session-1".to_string(),
        profile: "fixture".to_string(),
        model: Some("minimax-m3.1-flash".to_string()),
        provider: Some("ollama-cloud".to_string()),
        open_prompts: Vec::new(),
        unknown_admissions: 0,
    });
    let _ = run.step(HeadlessInput::SubmitReplied(SubmitReply::Admitted {
        admission_id: "adm-1".to_string(),
        status: "queued".to_string(),
        execution_generation: None,
    }));
    run
}

#[test]
fn queued_stop_cancel_started_receipt_settles_without_a_second_interrupt() {
    let mut run = opened_run();
    let _ = run.step(HeadlessInput::Stop(StopCause::Timeout));

    let effects = run.step(HeadlessInput::CancelReplied(CallReply::Ok(json!({
        "status": "started",
        "execution_generation": 7,
    }))));
    assert_eq!(effects, vec![HeadlessEffect::StartSettleTimer]);
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, HeadlessEffect::Interrupt { .. })),
        "started cancel reply during stop must not emit Interrupt"
    );
}

#[test]
fn foreign_prompt_cancel_started_receipt_does_not_interrupt() {
    let mut run = opened_run();
    let cancel_effects = run.step(HeadlessInput::Event {
        admission_id: Some("adm-9".to_string()),
        execution_generation: Some(7),
        event_type: "approval.request".to_string(),
        payload: json!({
            "prompt_id": "p-9",
            "execution_generation": 3,
        }),
    });
    assert_eq!(cancel_effects, vec![HeadlessEffect::Cancel]);

    let effects = run.step(HeadlessInput::CancelReplied(CallReply::Ok(json!({
        "status": "started",
    }))));
    assert_eq!(effects, Vec::<HeadlessEffect>::new());
}
