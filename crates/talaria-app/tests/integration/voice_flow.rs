//! Voice through the application service and a loopback gateway.

use crate::directory_drive as drive;
use crate::mock_gateway;
use crate::voice_gateway;

use std::path::PathBuf;
use std::time::Duration;

use hermes_client::replay_source::ReplaySource;
use talaria_app::voice::{DetachStop, MICROPHONE_WARNING, RecordSettlement, VoiceService};
use talaria_core::voice::{RecordStatus, VoiceEffect, VoiceInput};

fn script() -> ReplaySource {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/voice/press_submit.jsonl");
    ReplaySource::open(&path).expect("contract-built script opens")
}

#[test]
fn press_speak_submit_round_trip() {
    let _ = voice_gateway::voice_handlers_registered();
    let source = script();
    assert_eq!(source.header().version, 3);
    assert_eq!(source.header().scenario.as_deref(), Some("contract-built"));
    assert!(
        source.outbound().next().is_none(),
        "the script records gateway replies only"
    );
    assert!(
        source.inbound().next().is_some(),
        "the script has gateway replies"
    );
    let frames = VoiceService::new().submit_from_script(&source);
    let submit = frames
        .iter()
        .find(|frame| frame["method"] == "prompt.submit");
    let Some(submit) = submit else {
        panic!("prompt.submit was not sent");
    };
    let params = submit["params"].as_object().expect("prompt.submit params");
    let mut keys: Vec<_> = params.keys().cloned().collect();
    keys.sort();
    assert_eq!(
        keys,
        vec![
            "session_id".to_owned(),
            "submission_id".to_owned(),
            "text".to_owned()
        ]
    );
    assert_eq!(params["session_id"], "fixture-session");
    assert_eq!(params["text"], "what is two plus two");
    assert!(submit.get("voice_turn").is_none(), "no voice_turn flag");
    assert!(params.get("voice_turn").is_none(), "no voice_turn field");
}

#[tokio::test]
async fn read_aloud_and_voice_stopped() {
    let cells = vec![
        "The answer is four.".to_owned(),
        "```\n1 + 1\n```".to_owned(),
    ];
    let frames = VoiceService::new().read_aloud_frames(&cells);
    assert_eq!(frames.len(), 1, "one voice.tts");
    assert_eq!(frames[0]["method"], "voice.tts");
    assert_eq!(
        frames[0]["params"]["text"],
        "The answer is four. (code omitted)"
    );
    assert!(frames[0].get("voice_turn").is_none());

    assert!(
        !VoiceService::new().read_aloud_after_error(5026),
        "5026 turns read-aloud off"
    );

    let stopped = VoiceService::new().after_voice_stopped("fixture-session");
    assert!(
        stopped.iter().any(|frame| {
            frame["method"] == "config.get"
                && frame["params"]["key"] == "voice"
                && frame["params"]["session_id"] == "fixture-session"
        }),
        "VoiceStopped re-reads that session: {stopped:?}"
    );

    let (gateway, client, _inbound) = mock_gateway::MockGateway::start().await;
    let sessions = talaria_app::sessions::SessionService::with_client("voice-test", client.clone());
    let opened = sessions
        .open(talaria_app::launch::SessionRequest::ById {
            session_id: mock_gateway::SESSION_ID.into(),
        })
        .await
        .expect("resume a recorded session");
    let mut voice = VoiceService::new();
    voice.open(&opened.session_id);
    voice.update(
        &opened.session_id,
        talaria_core::voice::VoiceInput::ModeRead(Some("voice_only".into())),
        true,
    );
    voice.update(
        &opened.session_id,
        talaria_core::voice::VoiceInput::Press,
        true,
    );
    gateway.push_method_result("voice.record", serde_json::json!({"status":"recording"}));
    let started = hermes_client::voice_api::voice_record(&client, &opened.session_id, true)
        .await
        .expect("start recording");
    assert_eq!(
        started.status,
        hermes_contract::schemas::VoiceRecordStatus::Recording
    );
    voice.update(
        &opened.session_id,
        talaria_core::voice::VoiceInput::RecordReply {
            start: true,
            status: talaria_core::voice::RecordStatus::Recording,
            reason: None,
        },
        true,
    );
    gateway.set_silent("voice.record", true);
    let mut err = Vec::new();
    let stop_started = std::time::Instant::now();
    voice
        .stop_before_detach(&client, &opened.session_id, &mut err)
        .await;
    assert!(
        stop_started.elapsed() >= Duration::from_millis(500),
        "the stop budget elapsed"
    );
    sessions.detach(&opened).await;
    let stops = gateway.requests("voice.record");
    let detach = gateway.requests("session.detach");
    assert_eq!(stops.len(), 2, "start and stop reached the gateway");
    assert_eq!(stops[1].params["action"], "stop");
    assert_eq!(stops[1].params["session_id"], opened.session_id);
    assert_eq!(detach.len(), 1);
    assert!(stops[1].index < detach[0].index, "stop precedes detach");
    let frames: Vec<_> = gateway.seen().into_iter().map(|seen| seen.raw).collect();
    let line = String::from_utf8(err).unwrap_or_default();
    assert!(
        line.contains(
            "The gateway microphone may still be recording; it stops on silence or at the recording limit."
        ),
        "missing the open-microphone line: {line:?}"
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        frames
            .iter()
            .any(|frame| frame["method"] == "session.detach"),
        "session.detach was not sent after the budget"
    );
}

/// A session whose capture is starting: the start is in flight and unanswered.
fn starting_capture() -> VoiceService {
    let mut voice = VoiceService::new();
    voice.open(mock_gateway::SESSION_ID);
    voice.update(
        mock_gateway::SESSION_ID,
        VoiceInput::ModeRead(Some("voice_only".into())),
        true,
    );
    let effects = voice.update(mock_gateway::SESSION_ID, VoiceInput::Press, true);
    assert_eq!(effects, [VoiceEffect::Record { start: true }]);
    voice
}

/// A session whose capture is stopping: the stop is in flight and unanswered.
fn stopping_capture() -> VoiceService {
    let mut voice = starting_capture();
    voice.update(
        mock_gateway::SESSION_ID,
        VoiceInput::RecordReply {
            start: true,
            status: RecordStatus::Recording,
            reason: None,
        },
        true,
    );
    let effects = voice.update(mock_gateway::SESSION_ID, VoiceInput::Press, true);
    assert_eq!(effects, [VoiceEffect::Record { start: false }]);
    voice
}

fn warning_text(released: bool) -> String {
    if released {
        String::new()
    } else {
        format!("{MICROPHONE_WARNING}\n")
    }
}

#[tokio::test]
async fn detach_reads_a_stop_already_in_flight_and_sends_no_second_one() {
    for (settlement, expected) in [
        (RecordSettlement::Stopped, DetachStop::Confirmed),
        (RecordSettlement::Busy, DetachStop::Busy),
        (
            RecordSettlement::Error { code: 5025 },
            DetachStop::Error { code: 5025 },
        ),
        (RecordSettlement::Lost, DetachStop::Lost),
    ] {
        let (gateway, client, _inbound) = mock_gateway::MockGateway::start().await;
        let mut voice = stopping_capture();
        let in_flight = voice.track_record(mock_gateway::SESSION_ID);
        let mut err = Vec::new();
        let settle = async {
            tokio::task::yield_now().await;
            in_flight.send(Some(settlement)).expect("the detach waits");
        };
        let (outcome, ()) = tokio::join!(
            voice.stop_before_detach(&client, mock_gateway::SESSION_ID, &mut err),
            settle
        );
        assert_eq!(outcome, expected, "{settlement:?}");
        assert_eq!(
            String::from_utf8(err).unwrap(),
            warning_text(outcome.released()),
            "{settlement:?}"
        );
        assert!(
            gateway.requests("voice.record").is_empty(),
            "{settlement:?}: the stop in flight is the only one"
        );
    }
}

#[tokio::test]
async fn detach_with_an_unanswered_stop_in_flight_times_out_or_is_lost() {
    // The reply never comes while the call is still open.
    let (gateway, client, _inbound) = mock_gateway::MockGateway::start().await;
    let mut voice = stopping_capture();
    let in_flight = voice.track_record(mock_gateway::SESSION_ID);
    let mut err = Vec::new();
    let outcome = voice
        .stop_before_detach(&client, mock_gateway::SESSION_ID, &mut err)
        .await;
    assert_eq!(outcome, DetachStop::TimedOut);
    assert_eq!(String::from_utf8(err).unwrap(), warning_text(false));
    assert!(gateway.requests("voice.record").is_empty());
    drop(in_flight);

    // The call ended without settling.
    let mut voice = stopping_capture();
    drop(voice.track_record(mock_gateway::SESSION_ID));
    let mut err = Vec::new();
    let outcome = voice
        .stop_before_detach(&client, mock_gateway::SESSION_ID, &mut err)
        .await;
    assert_eq!(outcome, DetachStop::Lost);
    assert_eq!(String::from_utf8(err).unwrap(), warning_text(false));
    assert!(gateway.requests("voice.record").is_empty());
}

#[tokio::test]
async fn detach_stops_once_after_a_start_that_opened_the_microphone() {
    let (gateway, client, _inbound) = mock_gateway::MockGateway::start().await;
    let mut voice = starting_capture();
    let in_flight = voice.track_record(mock_gateway::SESSION_ID);
    gateway.push_method_result("voice.record", serde_json::json!({"status": "stopped"}));
    let mut err = Vec::new();
    let settle = async {
        tokio::task::yield_now().await;
        in_flight
            .send(Some(RecordSettlement::Started))
            .expect("the detach waits");
    };
    let (outcome, ()) = tokio::join!(
        voice.stop_before_detach(&client, mock_gateway::SESSION_ID, &mut err),
        settle
    );
    assert_eq!(outcome, DetachStop::Confirmed);
    assert_eq!(String::from_utf8(err).unwrap(), "");
    let records = gateway.requests("voice.record");
    assert_eq!(records.len(), 1, "one stop and no start");
    assert_eq!(
        records[0].params,
        serde_json::json!({"session_id": mock_gateway::SESSION_ID, "action": "stop"})
    );
}

/// What a loop test does while `run` is going: send actions and read the screen log.
struct Loop {
    actions: tokio::sync::mpsc::UnboundedSender<talaria_app::app::UserAction>,
    log: drive::Log,
}

impl Loop {
    /// How many committed lines and cells contain `text`.
    fn lines_with(&self, text: &str) -> usize {
        drive::locked(&self.log)
            .order
            .iter()
            .filter(|line| line.contains(text))
            .count()
    }

    fn send(&self, action: talaria_app::app::UserAction) {
        self.actions.send(action).expect("the loop is running");
    }

    /// Start a gateway capture. A press before the voice mode is read draws a notice and
    /// records nothing, so the press is repeated until the start reaches the gateway.
    async fn record(&self, gateway: &mock_gateway::MockGateway) {
        const NOT_READY: &str = "Checking voice mode";
        loop {
            let refused = self.lines_with(NOT_READY);
            self.send(talaria_app::app::UserAction::VoiceRecord);
            drive::eventually("the press to start a capture or be refused", || {
                !gateway.requests("voice.record").is_empty() || self.lines_with(NOT_READY) > refused
            })
            .await;
            if !gateway.requests("voice.record").is_empty() {
                return;
            }
        }
    }
}

/// Run the application loop on `rig` while `script` drives it.
async fn drive_loop<F, Fut>(rig: &drive::Rig, script: F) -> talaria_app::app::Outcome
where
    F: FnOnce(Loop) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let log = drive::Log::default();
    let mut screen = drive::Probe { log: log.clone() };
    let (actions, receiver) = tokio::sync::mpsc::unbounded_channel();
    let running = talaria_app::app::run(
        rig.launch(talaria_app::launch::StartMode::New),
        rig.setup(),
        &mut screen,
        receiver,
    );
    // The script goes second in every poll: see `Rig::drive_setup` in session_flow.rs.
    tokio::join!(biased; running, script(Loop { actions, log })).0
}

/// Script the gateway for one capture: voice mode on, the start answered `recording`, and
/// the stop answered with `stop_reply`.
fn script_capture(gateway: &mock_gateway::MockGateway, stop_reply: serde_json::Value) {
    gateway.push_matched_result(
        "config.get",
        serde_json::json!({"key": "voice", "session_id": mock_gateway::SESSION_ID}),
        serde_json::json!({"key": "voice", "value": "voice_only", "scope": "session"}),
    );
    gateway.push_method_result("voice.record", serde_json::json!({"status": "recording"}));
    gateway.push_method_result("voice.record", stop_reply);
}

fn assert_one_start_then_one_stop(gateway: &mock_gateway::MockGateway) {
    let actions: Vec<_> = gateway
        .requests("voice.record")
        .into_iter()
        .map(|request| {
            assert_eq!(request.params["session_id"], mock_gateway::SESSION_ID);
            request.params["action"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    assert_eq!(
        actions,
        ["start", "stop"],
        "the detach never starts a capture"
    );
}

fn stop_replies() -> [(serde_json::Value, bool); 2] {
    [
        (
            serde_json::json!({"status": "busy", "reason": "wake_owned"}),
            false,
        ),
        (serde_json::json!({"status": "stopped"}), true),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quitting_warns_on_stderr_only_when_the_microphone_is_not_released() {
    for (stop_reply, released) in stop_replies() {
        let rig = drive::Rig::start();
        script_capture(&rig.gateway, stop_reply);
        let gateway = &rig.gateway;
        let outcome = drive_loop(&rig, |app| async move {
            drive::eventually("the session to open", || {
                drive::locked(&app.log).session.is_some()
            })
            .await;
            app.record(gateway).await;
            app.send(talaria_app::app::UserAction::Quit);
        })
        .await;
        assert_eq!(outcome.stderr, warning_text(released));
        assert_one_start_then_one_stop(&rig.gateway);
        assert!(rig.gateway.requests("session.interrupt").is_empty());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn switching_away_warns_once_when_the_old_microphone_is_not_released() {
    for (stop_reply, released) in stop_replies() {
        let rig = drive::Rig::start();
        let mut other = drive::resume_snapshot(&rig.folder.to_string_lossy());
        other["session_id"] = serde_json::json!("s-two");
        other["revision"] = serde_json::json!(11);
        other["execution_generation"] = serde_json::json!(3);
        other["info"]["title"] = serde_json::json!("Second work");
        rig.gateway.queue_resume_snapshot(other);
        rig.gateway
            .set_mutation_state("s-two", 11, 3, "Second work", false, 2);
        script_capture(&rig.gateway, stop_reply);
        let gateway = &rig.gateway;
        let outcome = drive_loop(&rig, |app| async move {
            drive::eventually("the session to open", || {
                drive::locked(&app.log).session.is_some()
            })
            .await;
            app.record(gateway).await;
            app.send(talaria_app::app::UserAction::Submit("/resume s-two".into()));
            drive::eventually("the switch to finish", || app.lines_with("Now showing") > 0).await;
            // The stop went to the session that was left, before the switch finished.
            assert_one_start_then_one_stop(gateway);
            app.send(talaria_app::app::UserAction::Quit);
        })
        .await;
        // One warning for the old session's microphone. Quitting from the new session,
        // which never recorded, adds nothing.
        assert_eq!(outcome.stderr, warning_text(released));
        assert_one_start_then_one_stop(&rig.gateway);
        assert!(rig.gateway.requests("session.interrupt").is_empty());
    }
}
