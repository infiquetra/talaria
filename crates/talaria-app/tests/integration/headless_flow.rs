//! Headless runs against the in-process mock gateway, in real time.

use crate::mock_gateway;

use std::time::{Duration, Instant};

use mock_gateway::{HeadlessScenario, StandaloneGateway};
use serde_json::{Value, json};
use talaria_app::headless::output::{
    HeadlessResult, RunStatus, render_json, render_stderr, render_text_stdout,
};
use talaria_app::headless::run::{
    CallReply, HeadlessEffect, HeadlessInput, HeadlessRun, StopCause, SubmitReply,
};
use talaria_app::headless::service::{HeadlessTimings, run_headless};
use talaria_app::headless::{OutputFormat, PrintOptions};
use talaria_app::launch::{Launch, RemoteTarget, StartMode};
use talaria_workflow::hermes::{brief, correction_message, validate_output};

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
        budget_tokens: None,
        json_schema: None,
        no_correction: false,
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

fn answer_schema() -> Value {
    json!({"type": "object", "required": ["answer"], "properties": {"answer": {"type": "integer"}}})
}

fn run_schema(options: PrintOptions, replies: &[&str], stop: Option<StopCause>) -> HeadlessResult {
    let home = tempfile::tempdir().unwrap();
    let gateway = StandaloneGateway::start(home.path());
    gateway.configure_headless(HeadlessScenario::StreamManual);
    for (index, text) in replies.iter().enumerate() {
        let admission = format!("adm-{}", index + 1);
        let mut frames = mock_gateway::headless_events();
        let mut complete = frames.pop().unwrap();
        let mut start = frames.remove(0);
        start["params"]["admission_id"] = json!(admission);
        complete["params"]["admission_id"] = json!(admission);
        let payload = &mut complete["params"]["payload"];
        payload["admission_id"] = json!(admission);
        payload["text"] = json!(text);
        payload["content"] = json!(text);
        gateway.queue_replay_after("prompt.submit", vec![start, complete]);
    }
    if stop.is_some() {
        gateway.hold("prompt.receipt");
    }
    let result = gateway.block_on(async {
        let (tx, stops) = tokio::sync::mpsc::channel(1);
        let launch = launch();
        let run = run_headless(
            &launch,
            &options,
            "hello".into(),
            gateway.home(),
            Instant::now(),
            stops,
            HeadlessTimings::scaled_for_tests(),
        );
        let driver = async {
            if let Some(cause) = stop {
                // Stop after the invalid answer arrives but before its receipt settles.
                gateway.wait_for_request("prompt.receipt", 0).await;
                tx.send(cause).await.unwrap();
                gateway.release("prompt.receipt");
            }
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            // The driver goes second in every poll: see `Rig::drive_setup` in session_flow.rs.
            tokio::join!(biased; run, driver).0
        })
        .await
        .expect("the schema run finished")
    });
    let submits = gateway.requests("prompt.submit");
    assert_eq!(submits.len(), replies.len());
    assert_eq!(gateway.requests("session.create").len(), 1);
    let detaches = gateway.requests("session.detach");
    assert_eq!(detaches.len(), 1);
    assert!(submits.last().unwrap().index < detaches[0].index);
    assert!(gateway.violations().is_empty());
    assert_eq!(
        submits[0].params["text"],
        brief("hello", Some(&answer_schema()))
    );
    if let [first, correction] = submits.as_slice() {
        let errors = validate_output(replies[0], &answer_schema()).unwrap_err();
        assert_eq!(correction.params["text"], correction_message(&errors));
        assert_eq!(first.params["session_id"], correction.params["session_id"]);
        assert_ne!(
            first.params["submission_id"],
            correction.params["submission_id"]
        );
    }
    result
}

fn schema_options() -> PrintOptions {
    PrintOptions {
        json_schema: Some(answer_schema()),
        format: OutputFormat::Json,
        ..options()
    }
}

#[test]
fn budget_counts_only_new_non_cache_tokens_and_stops_before_schema_correction() {
    for (mode, spent) in [
        (StartMode::Resume(Some("local-session-1".into())), 10),
        (StartMode::Resume(Some("local-session-1".into())), 11),
        (StartMode::Continue, 10),
        (StartMode::New, 11),
    ] {
        let home = tempfile::tempdir().unwrap();
        let gateway = StandaloneGateway::start(home.path());
        gateway.configure_headless(HeadlessScenario::StreamManual);
        let mut launch = launch();
        launch.mode = mode;
        let (total, cache) = if matches!(launch.mode, StartMode::Resume(Some(_))) {
            let mut snapshot = mock_gateway::recorded_resume_snapshot();
            snapshot["prompts"] = json!([]);
            snapshot["info"]["cwd"] = json!("/work/proj");
            snapshot["info"]["usage"] = json!({
                "total":1000, "cache_read":700, "prompt":900, "completion":100,
                "input":200, "output":100, "reasoning":0, "calls":1, "model":"fixture",
            });
            gateway.set_resume_snapshot(snapshot);
            (1000, 700)
        } else if launch.mode == StartMode::Continue {
            // The default resume snapshot has no counters. Use the mock's session.stats.
            (30620, 18000)
        } else {
            (0, 0)
        };
        let mut options = if spent > 10 {
            schema_options()
        } else {
            options()
        };
        options.budget_tokens = Some(10);
        let result = gateway.block_on(async {
            let (_tx, stops) = tokio::sync::mpsc::channel(1);
            let run = run_headless(&launch, &options, "hello".into(), gateway.home(),
                Instant::now(), stops, HeadlessTimings::scaled_for_tests());
            let drive = async {
                gateway.wait_for_request("prompt.submit", 0).await;
                gateway.send_stream_event("message.start", "adm-1", 1, json!({})).await;
                let usage = json!({"total_tokens":total + spent + 6, "cache_read_tokens":cache + 6});
                for _ in 0..2 {
                    gateway.send_stream_event("session.usage", "adm-1", 1, usage.clone()).await;
                }
                if spent == 10 {
                    gateway.send_stream_event("message.complete", "adm-1", 1,
                        json!({"admission_id":"adm-1", "outcome":"completed", "status":"complete", "text":"ok"})).await;
                }
            };
            tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(biased; run, drive).0 })
                .await.expect("budgeted turn settled")
        });
        let line: Value = serde_json::from_str(&render_json(&result)).unwrap();
        assert_eq!(line["spent_tokens"], spent, "{line}");
        assert_eq!(
            gateway.requests("session.stats").len(),
            usize::from(launch.mode == StartMode::Continue)
        );
        assert_eq!(gateway.requests("prompt.submit").len(), 1);
        assert!(gateway.violations().is_empty());
        let interrupts = gateway.requests("session.interrupt");
        if spent == 10 {
            assert_eq!(result.status, RunStatus::Completed);
            assert!(interrupts.is_empty());
            assert!(result.warnings.is_empty());
        } else {
            assert_eq!(interrupts.len(), 1);
            assert_eq!(interrupts[0].params["execution_generation"], 1);
            assert_eq!(result.status, RunStatus::BudgetExhausted);
            assert_eq!(line["status"], "budget_exhausted");
            assert_eq!(result.exit_code, 5);
            let diagnostic = String::from_utf8(render_stderr(&result)).unwrap();
            assert!(diagnostic.contains("11") && diagnostic.contains("part-way"));
        }
    }
}

#[test]
fn budget_without_live_usage_warns_and_checks_receipts_across_corrections() {
    for (limit, replies, expected) in [
        (15, &["{}"][..], RunStatus::BudgetExhausted),
        (
            31,
            &["{}", r#"{"answer":42}"#][..],
            RunStatus::BudgetExhausted,
        ),
        (32, &["{}", r#"{"answer":42}"#][..], RunStatus::Completed),
    ] {
        let result = run_schema(
            PrintOptions {
                budget_tokens: Some(limit),
                ..schema_options()
            },
            replies,
            None,
        );
        assert_eq!(result.status, expected, "{result:?}");
        assert_eq!(result.spent_tokens, Some(16 * replies.len() as u64));
        assert!(
            result
                .warnings
                .iter()
                .any(|warning| warning.contains("budget could not be enforced mid-turn"))
        );
    }
}

#[test]
fn schema_valid_first_reply_prints_compact_json_in_text_mode() {
    let mut options = schema_options();
    options.format = OutputFormat::Text;
    let result = run_schema(options, &["```json\n{\n  \"answer\": 42\n}\n```"], None);
    assert_eq!(result.exit_code, 0);
    assert_eq!(result.structured, Some(json!({"answer": 42})));
    assert!(result.schema_errors.is_empty());
    assert_eq!(render_text_stdout(&result, false), b"{\"answer\":42}\n");
}

#[test]
fn schema_correction_returns_the_second_answer_on_the_same_session() {
    let result = run_schema(schema_options(), &["{}", r#"{"answer":42}"#], None);
    assert_eq!(result.exit_code, 0);
    let line: Value = serde_json::from_str(&render_json(&result)).unwrap();
    assert_eq!(line["version"], 1);
    assert_eq!(line["status"], "completed");
    assert_eq!(line["admission_id"], "adm-2");
    assert_eq!(line["structured"], json!({"answer": 42}));
    assert_eq!(line["schema_errors"], json!([]));
}

#[test]
fn schema_failure_reports_only_the_final_errors_and_respects_no_correction() {
    let invalid = r#"{"answer":"wrong"}"#;
    for replies in [&["not JSON", invalid][..], &[invalid][..]] {
        let mut options = schema_options();
        options.no_correction = replies.len() == 1;
        let result = run_schema(options, replies, None);
        assert_eq!(result.exit_code, 1);
        let line: Value = serde_json::from_str(&render_json(&result)).unwrap();
        assert_eq!(line["status"], "failed");
        assert_eq!(line.get("structured"), Some(&Value::Null));
        let errors = validate_output(invalid, &answer_schema()).unwrap_err();
        assert_eq!(line["schema_errors"], json!(errors));
        assert!(render_text_stdout(&result, false).is_empty());
    }
}

#[test]
fn schema_stop_during_first_receipt_prevents_correction() {
    for (cause, code) in [
        (StopCause::Signal(2), 130),
        (StopCause::Signal(15), 143),
        (StopCause::Timeout, 124),
    ] {
        let result = run_schema(schema_options(), &["{}"], Some(cause));
        assert_eq!(result.exit_code, code);
        assert!(result.structured.is_none());
    }
}

#[test]
fn schema_expired_deadline_prevents_correction_even_if_timer_delivery_lags() {
    let mut options = schema_options();
    options.timeout = Some(Duration::ZERO);
    let result = run_schema(options, &["{}"], None);
    assert_eq!(result.exit_code, 124);
    assert!(result.structured.is_none());
}

#[test]
fn schema_refused_remote_correction_does_not_claim_that_nothing_ran() {
    let home = tempfile::tempdir().unwrap();
    let gateway = StandaloneGateway::start(home.path());
    gateway.configure_headless(HeadlessScenario::Complete);
    gateway.queue_behavior("prompt.submit", mock_gateway::Behavior::Normal);
    gateway.queue_behavior(
        "prompt.submit",
        mock_gateway::Behavior::Refuse("busy".into()),
    );
    let launch = launch();
    let result = gateway.block_on(async {
        let (_tx, stops) = tokio::sync::mpsc::channel(1);
        talaria_app::headless::service::run_headless_with(
            &launch,
            &schema_options(),
            "hello".into(),
            async |_| open_remote(&launch, gateway.home(), None).await,
            Instant::now(),
            stops,
            HeadlessTimings::scaled_for_tests(),
        )
        .await
    });
    assert_eq!(gateway.requests("prompt.submit").len(), 2);
    assert_eq!(gateway.requests("session.detach").len(), 1);
    assert_eq!(result.exit_code, 1);
    assert_eq!(result.admission_id.as_deref(), Some("adm-1"));
    assert_eq!(
        result.schema_errors,
        validate_output("5555", &answer_schema()).unwrap_err()
    );
    assert!(
        result
            .warnings
            .iter()
            .any(|warning| warning.contains("correction"))
    );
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

/// A run in a stored session, and what it asked the gateway.
fn run_stored(
    scenario: HeadlessScenario,
    mode: StartMode,
    is_large: bool,
    waits: bool,
) -> (HeadlessResult, Vec<Value>) {
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    gateway.configure_headless(scenario);
    let mut session = mock_gateway::data_snapshot("open_approval.json");
    session["session_id"] = json!("local-session-1");
    if !waits {
        session["running"] = json!(false);
        session["prompts"] = json!([]);
        session["pending"] = json!([]);
    }
    let lost = json!([{
        "admission_id": "adm-lost", "input_id": "lost", "text": "before",
        "ref": {"profile_id": "fixture", "session_id": "local-session-1"},
        "authority_epoch": 1, "execution_generation": null, "sequence": 1, "status": "unknown",
        "outcome": null, "steering": false, "controls": [],
    }]);
    if waits {
        session["pending"] = lost;
    }
    session["info"]["cwd"] = json!("/work/proj");
    if is_large {
        let text = "a long answer ".repeat(80_000);
        session["messages"] = (0..9)
            .map(|_| json!({"role": "assistant", "text": text}))
            .collect();
    }
    gateway.set_resume_snapshot(session);
    let mut launch = launch();
    launch.mode = mode;
    let mut result = gateway.block_on(async {
        let (_tx, stops) = tokio::sync::mpsc::channel(8);
        let options = options();
        let run = run_headless(
            &launch,
            &options,
            "hello".to_string(),
            gateway.home(),
            Instant::now(),
            stops,
            HeadlessTimings::scaled_for_tests(),
        );
        tokio::time::timeout(Duration::from_secs(60), run)
            .await
            .expect("the headless run finished")
    });
    result.duration_ms = 0;
    let resumes = gateway.requests("session.resume");
    (
        result,
        resumes.into_iter().map(|seen| seen.params).collect(),
    )
}

#[test]
fn a_session_too_large_for_one_message_runs_like_any_other() {
    let omits = |asked: &[Value]| -> Vec<bool> {
        let is_left_out = |params: &Value| params.get("omit_messages") == Some(&json!(true));
        asked.iter().map(is_left_out).collect()
    };
    for mode in [
        StartMode::Continue,
        StartMode::Resume(Some("local-session-1".to_string())),
    ] {
        for waits in [false, true] {
            let run =
                |is_large| run_stored(HeadlessScenario::Complete, mode.clone(), is_large, waits);
            let (small, asked) = run(false);
            assert_eq!(
                omits(&asked),
                [false, true],
                "only the second read leaves it out: {mode:?} {waits} {small:?}"
            );
            assert_eq!(small.exit_code == 0, !waits, "{small:?}");
            let (large, asked) = run(true);
            assert_eq!(
                omits(&asked),
                [false, true, true],
                "{mode:?} {waits} {large:?}"
            );
            assert_eq!(large, small);
        }
    }
}
