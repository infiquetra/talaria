//! Workstation read-aloud interruption and orderly gateway microphone release.

#[path = "support/mock_gateway.rs"]
mod mock_gateway;

use std::time::Duration;

use hermes_client::liveness::{LinkEvent, LinkState};
use hermes_client::{Generation, Inbound, InboundEvent, InboundStream};
use hermes_contract::events::EventFrame;
use serde_json::{Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
use talaria_app::config::VoiceConfig;
use talaria_app::sessions::OpenedSession;
use talaria_app::voice::{
    DetachStop, MICROPHONE_WARNING, RecordSettlement, VoiceService, voice_event,
};
use talaria_core::voice::client::Input;
use talaria_core::voice::{RecordStatus, VoiceEffect, VoiceInput};
use tokio::time::timeout;

use mock_gateway::{MockGateway, SESSION_ID, WAIT_LIMIT};

const ANSWER: &str = "The first sentence plays. The second sentence follows. The third is queued.";

fn opened(generation: u64) -> AppState {
    opened_with_answer(generation, ANSWER)
}

fn opened_with_answer(generation: u64, answer: &str) -> AppState {
    let mut snapshot: Value = serde_json::from_str(include_str!("data/running_turn.json")).unwrap();
    for key in ["messages", "display_messages"] {
        snapshot[key][1]["text"] = json!(answer);
    }
    let mut state = AppState::new("voice-interrupt");
    state.configure_voice(VoiceConfig {
        backend: "client-bridge".into(),
        read_aloud: true,
        // Without a player no text is sent to be spoken.
        playback_command: vec!["player".into()],
        ..Default::default()
    });
    update(
        &mut state,
        AppMessage::Opened {
            opened: OpenedSession::from_snapshot(serde_json::from_value(snapshot).unwrap()),
            notice: None,
        },
    );
    update(
        &mut state,
        AppMessage::Link(LinkEvent::State(LinkState::Connected { generation })),
    );
    update(
        &mut state,
        AppMessage::User(UserAction::Submit("/voice on".into())),
    );
    state
}

fn inbound(state: &mut AppState, event: InboundEvent, replayed: bool) -> Vec<AppEffect> {
    update(
        state,
        AppMessage::Link(LinkEvent::Inbound {
            item: Inbound::Event(event),
            replayed,
        }),
    )
}

fn start_speech(state: &mut AppState, generation: u64) -> (String, u64) {
    // The resume snapshot already has the answer; the completion only seals it.
    let raw = json!({
        "type": "message.complete",
        "session_id": SESSION_ID,
        "payload": {"status": "complete", "outcome": "completed"},
    });
    let mut speech =
        received(state, generation, raw)
            .into_iter()
            .filter_map(|effect| match effect {
                AppEffect::ClientVoiceSpeak {
                    session_id,
                    text,
                    audio_epoch,
                } => {
                    assert_eq!(session_id, SESSION_ID);
                    Some((text, audio_epoch))
                }
                _ => None,
            });
    let result = speech
        .next()
        .expect("completed answer starts workstation read-aloud");
    assert!(speech.next().is_none(), "read-aloud starts only once");
    assert!(speaking(state));
    result
}

fn received(state: &mut AppState, generation: u64, raw: Value) -> Vec<AppEffect> {
    inbound(
        state,
        InboundEvent {
            generation: Generation(generation),
            frame: EventFrame::from_params(&raw).unwrap(),
            raw,
        },
        false,
    )
}

fn speaking(state: &AppState) -> bool {
    state.view().voice.expect("client voice status").speaking
}

fn client_input(state: &mut AppState, generation: u64, input: Input) -> Vec<AppEffect> {
    update(
        state,
        AppMessage::ClientVoice {
            session_id: SESSION_ID.into(),
            generation,
            input,
            notice: None,
        },
    )
}

async fn wire_interrupt(
    gateway: &MockGateway,
    stream: &mut InboundStream,
    session_id: &str,
) -> InboundEvent {
    // Hermes emits this event without an utterance ID or client audio epoch.
    gateway
        .send_event_params(json!({
            "type": "voice.interrupted", "session_id": session_id, "payload": {}
        }))
        .await;
    next_voice_interrupt(stream).await
}

async fn next_voice_interrupt(stream: &mut InboundStream) -> InboundEvent {
    loop {
        if let Inbound::Event(event) = mock_gateway::next_inbound(stream).await {
            assert_eq!(event.frame.type_name(), Some("voice.interrupted"));
            return event;
        }
    }
}

fn assert_no_interrupt_or_capture(effects: &[AppEffect]) {
    assert!(
        effects.iter().all(|effect| !matches!(
            effect,
            AppEffect::Interrupt(_)
                | AppEffect::Voice { .. }
                | AppEffect::ClientVoiceCapture { .. }
                | AppEffect::ClientVoiceCancelCapture
                | AppEffect::Send(_)
                | AppEffect::Queue(_)
                | AppEffect::Respond { .. }
        )),
        "a playback interrupt must not interrupt the turn, change recording or send a prompt"
    );
}

fn assert_playback_stop(effects: &[AppEffect], old_epoch: u64) -> u64 {
    assert_no_interrupt_or_capture(effects);
    let mut stops = effects.iter().filter_map(|effect| match effect {
        AppEffect::ClientVoiceStop {
            session_id,
            audio_epoch,
        } => {
            assert_eq!(
                session_id, SESSION_ID,
                "only the open session owns playback"
            );
            Some(*audio_epoch)
        }
        _ => None,
    });
    let stop_epoch = stops
        .next()
        .expect("voice.interrupted must stop workstation playback");
    assert_eq!(stop_epoch, old_epoch + 1, "invalidate old audio callbacks");
    assert!(stops.next().is_none(), "one playback stop");
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::Redraw))
    );
    stop_epoch
}

fn assert_no_playback_stop(effects: &[AppEffect]) {
    assert_no_interrupt_or_capture(effects);
    assert!(
        effects
            .iter()
            .all(|effect| !matches!(effect, AppEffect::ClientVoiceStop { .. })),
        "unmatched input must leave workstation playback alone"
    );
}

fn assert_no_gateway_capture_or_turn_interrupt(gateway: &MockGateway) {
    assert!(gateway.requests("session.interrupt").is_empty());
    assert!(gateway.requests("voice.record").is_empty());
}

#[cfg(unix)]
mod worker {
    use super::*;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;

    use hermes_client::audio_api::AudioRelay;
    use hermes_client::{RestClient, RestOptions, Ticket, TicketError, TicketMinter};
    use talaria_app::voice::relay::{ClientAudio, SpeechRequest};
    use talaria_core::voice::speakable::sentence_chunks;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{TcpListener, TcpStream};

    struct Minter;

    impl TicketMinter for Minter {
        fn mint(&self) -> Pin<Box<dyn Future<Output = Result<Ticket, TicketError>> + Send + '_>> {
            Box::pin(async { Ticket::parse("fixture-ticket".into()) })
        }
    }

    async fn synthesis(listener: &TcpListener, profile: &str, sentence: &str) -> TcpStream {
        timeout(WAIT_LIMIT, async {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(stream);
            let mut line = String::new();
            stream.read_line(&mut line).await.unwrap();
            assert_eq!(
                line.trim_end(),
                format!("POST /api/audio/speak?profile={profile} HTTP/1.1")
            );
            let mut length = None;
            loop {
                line.clear();
                assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    length = Some(value.trim().parse::<usize>().unwrap());
                }
            }
            let mut body = vec![0; length.expect("synthesis request body size")];
            stream.read_exact(&mut body).await.unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap(),
                json!({"text": sentence})
            );
            stream.into_inner()
        })
        .await
        .expect("the worker requested synthesis")
    }

    async fn synthesized(mut stream: TcpStream) {
        let body = r#"{"ok":true,"data_url":"data:audio/wav;base64,YXVkaW8="}"#;
        stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
    }

    #[derive(Clone, Copy)]
    enum Phase {
        Synthesis,
        Playback,
        Prefetch,
    }

    async fn interrupt_at(phase: Phase) {
        let (gateway, _client, mut stream) = MockGateway::start().await;
        let answer = if matches!(phase, Phase::Playback) {
            "A single sentence plays."
        } else {
            ANSWER
        };
        let mut state = opened_with_answer(1, answer);
        let (text, audio_epoch) = start_speech(&mut state, 1);
        let dir = tempfile::tempdir().unwrap();
        let player = dir.path().join("player-pid");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay = RestClient::new(
            &format!("http://{}", listener.local_addr().unwrap()),
            Arc::new(Minter),
            RestOptions::default(),
        )
        .unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let worker = ClientAudio::new(
            dir.path().into(),
            Some(AudioRelay::Local(Arc::new(relay))),
            true,
            true,
            tx,
        );
        let command = vec![
            "/bin/sh".into(),
            "-c".into(),
            r#"echo "$$" > "$1"; exec /bin/sleep 30"#.into(),
            "fake-player".into(),
            player.to_string_lossy().into_owned(),
        ];
        let sentences: Vec<_> = sentence_chunks(&text, audio_epoch)
            .into_iter()
            .map(|chunk| chunk.text)
            .collect();
        assert_eq!(
            sentences.len(),
            if matches!(phase, Phase::Playback) {
                1
            } else {
                3
            }
        );
        worker.speak_sentences(SpeechRequest {
            command,
            profile: state.profile.clone(),
            session_id: SESSION_ID.into(),
            generation: 1,
            audio_epoch: Some(audio_epoch),
            sentences: sentences.clone(),
        });
        let first = synthesis(&listener, &state.profile, &sentences[0]).await;
        let (held, pid) = if matches!(phase, Phase::Synthesis) {
            (Some(first), None)
        } else {
            synthesized(first).await;
            let held = if matches!(phase, Phase::Prefetch) {
                Some(synthesis(&listener, &state.profile, &sentences[1]).await)
            } else {
                None
            };
            let pid = timeout(WAIT_LIMIT, async {
                loop {
                    if let Ok(pid) = std::fs::read_to_string(&player)
                        && !pid.trim().is_empty()
                    {
                        break pid.trim().to_owned();
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("audio reached the fake player");
            (held, Some(pid))
        };

        if matches!(phase, Phase::Playback) {
            // Another viewer can start a turn while Talaria is still reading aloud.
            received(
                &mut state,
                1,
                json!({
                    "type": "message.start", "session_id": SESSION_ID,
                    "execution_generation": 3, "admission_id": "later-turn", "payload": {}
                }),
            );
            assert!(state.view().turn_running());
            assert!(speaking(&state));
        }
        let frame = wire_interrupt(&gateway, &mut stream, SESSION_ID).await;
        let effects = inbound(&mut state, frame.clone(), false);
        if !effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::ClientVoiceStop { .. }))
        {
            worker.close().await;
        }
        let stop_epoch = assert_playback_stop(&effects, audio_epoch);
        assert!(!speaking(&state));
        if matches!(phase, Phase::Playback) {
            assert!(
                state.view().turn_running(),
                "the other viewer's turn was not interrupted"
            );
        }
        assert_no_playback_stop(&inbound(&mut state, frame, false));

        // The effect executor uses this same stop handle and sends Quiet after it resolves.
        assert!(worker.stop_playback().await, "the worker became quiet");
        if let Some(mut held) = held {
            let mut byte = [0];
            assert_eq!(
                timeout(WAIT_LIMIT, held.read(&mut byte))
                    .await
                    .unwrap()
                    .unwrap(),
                0,
                "the outstanding synthesis request was cancelled"
            );
        }
        if let Some(pid) = pid {
            assert!(
                !std::process::Command::new("ps")
                    .args(["-p", &pid])
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "the fake player was reaped"
            );
        } else {
            assert!(
                !player.exists(),
                "cancelled synthesis never started the player"
            );
        }
        while let Ok(message) = rx.try_recv() {
            assert_no_playback_stop(&update(&mut state, message));
        }
        assert_no_playback_stop(&client_input(
            &mut state,
            1,
            Input::Quiet {
                audio_epoch: stop_epoch,
            },
        ));
        assert!(
            timeout(Duration::from_millis(50), listener.accept())
                .await
                .is_err(),
            "no queued sentence requested synthesis after the worker stopped"
        );
        assert_no_gateway_capture_or_turn_interrupt(&gateway);
    }

    #[tokio::test]
    async fn fresh_wire_interrupt_cancels_synthesis() {
        interrupt_at(Phase::Synthesis).await;
    }

    #[tokio::test]
    async fn fresh_wire_interrupt_reaps_active_playback() {
        interrupt_at(Phase::Playback).await;
    }

    #[tokio::test]
    async fn fresh_wire_interrupt_cancels_prefetch_and_drops_the_queue() {
        interrupt_at(Phase::Prefetch).await;
    }
}

fn replacement_speech(state: &mut AppState) -> (u64, u64) {
    let (_, original) = start_speech(state, 1);
    client_input(
        state,
        1,
        Input::SpeechFinished {
            audio_epoch: original,
        },
    );
    let (_, replacement) = start_speech(state, 1);
    assert!(replacement > original);
    (original, replacement)
}

#[tokio::test]
async fn recognized_replay_leaves_replacement_speech_active() {
    let (gateway, _client, mut stream) = MockGateway::start().await;
    let mut state = opened(1);
    replacement_speech(&mut state);
    let matching = wire_interrupt(&gateway, &mut stream, SESSION_ID).await;
    assert_no_playback_stop(&inbound(&mut state, matching, true));
    assert!(speaking(&state));
    assert_no_gateway_capture_or_turn_interrupt(&gateway);
}

#[tokio::test]
async fn foreign_session_leaves_replacement_speech_active() {
    let (gateway, _client, mut stream) = MockGateway::start().await;
    let mut state = opened(1);
    replacement_speech(&mut state);
    let foreign = wire_interrupt(&gateway, &mut stream, "other-session").await;
    assert_no_playback_stop(&inbound(&mut state, foreign, false));
    assert!(speaking(&state));
    assert_no_gateway_capture_or_turn_interrupt(&gateway);
}

#[tokio::test]
async fn switching_leaves_replacement_speech_active() {
    let (gateway, _client, mut stream) = MockGateway::start().await;
    let mut state = opened(1);
    replacement_speech(&mut state);
    state.switching = true;
    let switching = wire_interrupt(&gateway, &mut stream, SESSION_ID).await;
    assert_no_playback_stop(&inbound(&mut state, switching, false));
    assert!(speaking(&state));
    assert_no_gateway_capture_or_turn_interrupt(&gateway);
}

#[tokio::test]
async fn fresh_untagged_wire_interrupt_stops_replacement_speech() {
    let (gateway, _client, mut stream) = MockGateway::start().await;
    let mut state = opened(1);
    let (_, replacement) = replacement_speech(&mut state);
    let fresh = wire_interrupt(&gateway, &mut stream, SESSION_ID).await;
    assert_playback_stop(&inbound(&mut state, fresh, false), replacement);
    assert!(
        !speaking(&state),
        "fresh untagged wire input stopped the replacement"
    );
    assert_no_gateway_capture_or_turn_interrupt(&gateway);
}

#[tokio::test]
async fn old_connection_frame_leaves_replacement_speech_active() {
    let (gateway, client, mut stream) = MockGateway::start().await;
    let mut state = opened(1);
    let (_, original) = start_speech(&mut state, 1);
    let delayed = wire_interrupt(&gateway, &mut stream, SESSION_ID).await;
    assert_eq!(delayed.generation, Generation(1));
    client_input(
        &mut state,
        1,
        Input::SpeechFinished {
            audio_epoch: original,
        },
    );

    let current = gateway.replace_connection(&client).await;
    assert_eq!(current, Generation(2));
    update(
        &mut state,
        AppMessage::Link(LinkEvent::State(LinkState::Connected {
            generation: current.0,
        })),
    );
    let (_, replacement) = start_speech(&mut state, current.0);
    assert!(replacement > original);
    assert_no_playback_stop(&inbound(&mut state, delayed, false));
    assert!(
        speaking(&state),
        "old connection did not stop replacement speech"
    );
    assert_no_gateway_capture_or_turn_interrupt(&gateway);
}

#[tokio::test]
async fn repeated_wire_sequence_does_not_stop_a_later_read_aloud() {
    let (gateway, _client, mut stream) = MockGateway::start().await;
    let mut state = opened(1);
    let (_, original) = start_speech(&mut state, 1);
    // A real duplicate has the same stream position. With no sequence or replay
    // evidence, Talaria cannot tell an old notification from a fresh interrupt.
    gateway
        .send_event_params(json!({
            "type": "voice.interrupted", "session_id": SESSION_ID, "payload": {},
            "replay_epoch": "epoch-1", "seq": 7
        }))
        .await;
    let frame = next_voice_interrupt(&mut stream).await;
    let quiet_epoch = assert_playback_stop(&inbound(&mut state, frame.clone(), false), original);
    assert_no_playback_stop(&client_input(
        &mut state,
        1,
        Input::Quiet {
            audio_epoch: quiet_epoch,
        },
    ));
    let (_, replacement) = start_speech(&mut state, 1);
    assert!(replacement > quiet_epoch);
    assert_no_playback_stop(&inbound(&mut state, frame, false));
    assert!(speaking(&state));
    assert_no_gateway_capture_or_turn_interrupt(&gateway);
}

#[test]
fn stale_local_interrupt_leaves_the_replacement_epoch_speaking() {
    let mut state = opened(1);
    let (original, replacement) = replacement_speech(&mut state);

    assert_no_playback_stop(&client_input(
        &mut state,
        1,
        Input::Interrupted {
            audio_epoch: original,
        },
    ));
    assert!(speaking(&state));
    assert_playback_stop(
        &client_input(
            &mut state,
            1,
            Input::Interrupted {
                audio_epoch: replacement,
            },
        ),
        replacement,
    );
    assert!(!speaking(&state));
}

fn gateway_voice() -> VoiceService {
    let mut voice = VoiceService::new();
    assert!(voice.open(SESSION_ID));
    voice.update(
        SESSION_ID,
        VoiceInput::ModeRead(Some("voice_only".into())),
        true,
    );
    voice
}

fn start_gateway_capture(voice: &mut VoiceService) {
    let effects = voice.update(SESSION_ID, VoiceInput::Press, true);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, VoiceEffect::Record { start: true }))
    );
}

fn assert_late_transcript_ignored(voice: &mut VoiceService) {
    let (session, event) = voice_event(
        &json!({"type": "voice.transcript", "session_id": SESSION_ID, "payload": {"text": "late transcript"}}),
        true,
    )
    .unwrap();
    assert!(
        voice
            .update(&session, VoiceInput::Event(event), true)
            .is_empty()
    );
    assert!(voice.update(&session, VoiceInput::Press, true).is_empty());
}

fn assert_warning(warning: Vec<u8>, released: bool) {
    let expected = if released {
        String::new()
    } else {
        format!("{MICROPHONE_WARNING}\n")
    };
    assert_eq!(String::from_utf8(warning).unwrap(), expected);
}

#[derive(Clone, Copy, Debug)]
enum StopReply {
    Stopped,
    Busy,
    Error(i64),
    Silence,
    Disconnect,
    Malformed,
}

async fn detach_recording(reply: StopReply) {
    let (gateway, client, _stream) = MockGateway::start().await;
    let mut voice = gateway_voice();
    start_gateway_capture(&mut voice);
    gateway.push_method_result("voice.record", json!({"status": "recording"}));
    let started = hermes_client::voice_api::voice_record(&client, SESSION_ID, true)
        .await
        .expect("start capture before detaching");
    assert_eq!(
        started.status,
        hermes_contract::schemas::VoiceRecordStatus::Recording
    );
    voice.update(
        SESSION_ID,
        VoiceInput::RecordReply {
            start: true,
            status: RecordStatus::Recording,
            reason: None,
        },
        true,
    );
    assert_eq!(gateway.requests("voice.record").len(), 1);
    match reply {
        StopReply::Stopped => {
            gateway.push_method_result("voice.record", json!({"status": "stopped"}))
        }
        StopReply::Busy => gateway.push_method_result(
            "voice.record",
            json!({"status": "busy", "reason": "wake_owned"}),
        ),
        StopReply::Error(code) => {
            gateway.script_error("voice.record", None, code, "capture stop refused")
        }
        StopReply::Silence | StopReply::Disconnect => gateway.set_silent("voice.record", true),
        StopReply::Malformed => gateway.push_method_result("voice.record", json!({})),
    }

    let mut warning = Vec::new();
    let detach = voice.stop_before_detach(&client, SESSION_ID, &mut warning);
    let disconnect = async {
        if matches!(reply, StopReply::Disconnect) {
            gateway.wait_for_request("voice.record", 1).await;
            gateway.close_connection(1000).await;
        }
    };
    let (outcome, ()) = timeout(Duration::from_secs(2), async {
        tokio::join!(detach, disconnect)
    })
    .await
    .expect("detaching is bounded even when the gateway never replies");
    let expected = match reply {
        StopReply::Stopped => DetachStop::Confirmed,
        StopReply::Busy => DetachStop::Busy,
        StopReply::Error(code) => DetachStop::Error { code },
        StopReply::Silence => DetachStop::TimedOut,
        StopReply::Disconnect | StopReply::Malformed => DetachStop::Lost,
    };
    assert_eq!(outcome, expected);
    let released = outcome.released();
    assert_eq!(released, matches!(reply, StopReply::Stopped));
    assert_late_transcript_ignored(&mut voice);
    let requests = gateway.requests("voice.record");
    assert_eq!(requests.len(), 2, "{reply:?}: detach sent exactly one stop");
    assert_eq!(
        requests[0].params,
        json!({"session_id": SESSION_ID, "action": "start"})
    );
    assert_eq!(
        requests[1].params,
        json!({"session_id": SESSION_ID, "action": "stop"})
    );
    assert!(gateway.requests("session.interrupt").is_empty());
    assert_warning(warning, released);
}

#[tokio::test]
async fn detach_warns_when_gateway_reports_busy() {
    detach_recording(StopReply::Busy).await;
}

#[tokio::test]
async fn detach_warns_when_gateway_refuses_the_stop() {
    detach_recording(StopReply::Error(4016)).await;
    detach_recording(StopReply::Error(5025)).await;
}

#[tokio::test]
async fn detach_distinguishes_stop_confirmation_timeout_and_lost_reply() {
    for reply in [
        StopReply::Stopped,
        StopReply::Silence,
        StopReply::Disconnect,
        StopReply::Malformed,
    ] {
        detach_recording(reply).await;
    }
}

#[tokio::test]
async fn detach_without_a_capture_needs_no_gateway_stop() {
    let (gateway, client, _stream) = MockGateway::start().await;
    let mut voice = gateway_voice();
    let mut warning = Vec::new();
    let outcome = voice
        .stop_before_detach(&client, SESSION_ID, &mut warning)
        .await;
    assert_eq!(outcome, DetachStop::NotRecording);
    let released = outcome.released();
    assert!(released);
    assert_warning(warning, released);
    assert_late_transcript_ignored(&mut voice);
    assert_no_gateway_capture_or_turn_interrupt(&gateway);
}

#[tokio::test]
async fn detach_distinguishes_a_refused_start_from_an_uncertain_start() {
    for (settlement, expected, released) in [
        (
            RecordSettlement::StartRefused,
            DetachStop::StartRefused,
            true,
        ),
        (
            RecordSettlement::Error { code: 5025 },
            DetachStop::Error { code: 5025 },
            false,
        ),
    ] {
        let (gateway, client, _stream) = MockGateway::start().await;
        let mut voice = gateway_voice();
        start_gateway_capture(&mut voice);
        let pending_start = voice.track_record(SESSION_ID);
        let mut warning = Vec::new();
        let settle = async {
            tokio::task::yield_now().await;
            pending_start.send(Some(settlement)).unwrap();
        };
        let (outcome, ()) = tokio::join!(
            voice.stop_before_detach(&client, SESSION_ID, &mut warning),
            settle
        );
        assert_eq!(outcome, expected);
        let actual_release = outcome.released();
        assert_eq!(actual_release, released);
        assert_warning(warning, actual_release);
        assert_late_transcript_ignored(&mut voice);
        assert_no_gateway_capture_or_turn_interrupt(&gateway);
    }
}
