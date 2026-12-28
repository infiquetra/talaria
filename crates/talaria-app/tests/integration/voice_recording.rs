//! What a recording and a read-aloud do in the application: they are seen, they end, and nothing
//! goes out that nobody would hear.

use std::time::Duration;

use serde_json::{Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
use talaria_app::config::VoiceConfig;
use talaria_app::sessions::OpenedSession;
use talaria_core::session::Effect;
use talaria_core::voice::client::Input;
use talaria_core::voice::{
    RecordStatus, SpeechStopError, TurnOutcome, VoiceEffect, VoiceInput, VoicePhase,
};

const SESSION: &str = "local-session-1";

fn snapshot(session: &str) -> OpenedSession {
    let mut raw: Value = serde_json::from_str(include_str!("../data/running_turn.json")).unwrap();
    raw["session_id"] = json!(session);
    OpenedSession::from_snapshot(serde_json::from_value(raw).unwrap())
}

fn open(state: &mut AppState, session: &str) -> Vec<AppEffect> {
    update(
        state,
        AppMessage::Opened {
            opened: snapshot(session),
            notice: None,
        },
    )
}

fn say(state: &mut AppState, line: &str) -> Vec<AppEffect> {
    update(state, AppMessage::User(UserAction::Submit(line.into())))
}

fn client_config() -> VoiceConfig {
    VoiceConfig {
        backend: "client-bridge".into(),
        capture_command: vec!["recorder".into()],
        playback_command: vec!["player".into()],
        ..Default::default()
    }
}

fn client(config: VoiceConfig) -> AppState {
    let mut state = AppState::new("voice-recording");
    state.configure_voice(config);
    open(&mut state, SESSION);
    say(&mut state, "/voice on");
    state
}

fn gateway_input(state: &mut AppState, generation: u64, input: VoiceInput) -> Vec<AppEffect> {
    update(
        state,
        AppMessage::Voice {
            session_id: SESSION.into(),
            generation,
            input,
        },
    )
}

fn gateway(read_aloud: bool) -> AppState {
    let mut state = AppState::new("voice-recording");
    state.voice.configure(read_aloud, 1_500);
    open(&mut state, SESSION);
    gateway_input(
        &mut state,
        0,
        VoiceInput::ModeRead(Some("voice_only".into())),
    );
    state
}

fn started() -> VoiceInput {
    VoiceInput::RecordReply {
        start: true,
        status: RecordStatus::Recording,
        reason: None,
    }
}

fn stopped() -> VoiceInput {
    VoiceInput::RecordReply {
        start: false,
        status: RecordStatus::Stopped,
        reason: None,
    }
}

fn replied(text: &str) -> VoiceInput {
    VoiceInput::TurnCompleted {
        assistant_markdown: vec![text.to_owned()],
        outcome: TurnOutcome::Completed,
        focused: true,
    }
}

fn record(state: &mut AppState) -> Vec<AppEffect> {
    update(state, AppMessage::User(UserAction::VoiceRecord))
}

fn end(state: &mut AppState) -> Vec<AppEffect> {
    update(
        state,
        AppMessage::User(UserAction::EndRecording { suspend: None }),
    )
}

/// The requests about voice that would go to the gateway, in short.
fn requests(effects: &[AppEffect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::Voice { session_id, effect } => match effect {
                VoiceEffect::Record { start } => Some(format!(
                    "{} {session_id}",
                    if *start { "start" } else { "stop" }
                )),
                VoiceEffect::Speak(text) => Some(format!("speak {text}")),
                VoiceEffect::StopSpeech { .. } => Some("stop speech".into()),
                VoiceEffect::SetMode { .. } => Some("mode".into()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn notices(state: &AppState) -> Vec<String> {
    let opened = state.opened.as_ref().expect("an open session");
    opened
        .state
        .cells()
        .iter()
        .filter_map(|cell| match cell {
            talaria_core::session::Cell::Notice(notice) => Some(notice.text.clone()),
            _ => None,
        })
        .collect()
}

fn last_notice(state: &AppState) -> String {
    notices(state).pop().unwrap_or_default()
}

fn phase(state: &AppState) -> VoicePhase {
    state.view().voice.expect("voice is shown").phase
}

fn finished_reply() -> AppMessage {
    use hermes_client::{Generation, Inbound, InboundEvent};
    use hermes_contract::events::EventFrame;
    let raw = json!({"type": "message.complete", "session_id": SESSION,
        "payload": {"status": "complete", "outcome": "completed"}});
    AppMessage::Link(hermes_client::liveness::LinkEvent::Inbound {
        item: Inbound::Event(InboundEvent {
            generation: Generation(1),
            frame: EventFrame::from_params(&raw).unwrap(),
            raw,
        }),
        replayed: false,
    })
}

fn connect(state: &mut AppState, generation: u64) -> Vec<AppEffect> {
    use hermes_client::liveness::{LinkEvent, LinkState};
    update(
        state,
        AppMessage::Link(LinkEvent::State(LinkState::Connected { generation })),
    )
}

fn drop_connection(state: &mut AppState) -> Vec<AppEffect> {
    use hermes_client::liveness::{LinkEvent, LinkState};
    update(
        state,
        AppMessage::Link(LinkEvent::State(LinkState::Reconnecting {
            attempt: 1,
            retry_in: Duration::from_millis(10),
            reason: "the socket closed".into(),
        })),
    )
}

#[test]
fn esc_throws_a_client_recording_away_and_touches_nothing_else() {
    let mut state = client(client_config());
    state.draft = "half a thought".into();
    record(&mut state);
    assert_eq!(phase(&state), VoicePhase::Recording);
    let effects = end(&mut state);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::ClientVoiceCancelCapture))
    );
    assert!(!effects.iter().any(|effect| matches!(
        effect,
        AppEffect::Send(Effect::SendPrompt { .. } | Effect::Interrupt { .. })
            | AppEffect::ClientVoiceFinish { .. }
    )));
    assert_eq!(phase(&state), VoicePhase::Ready);
    assert_eq!(state.draft, "half a thought");
    assert_eq!(last_notice(&state), "Recording thrown away.");
    assert_eq!(
        state.view().voice_told.map(|(_, text)| text),
        Some("Recording thrown away.")
    );
}

#[test]
fn the_clock_of_a_client_recording_runs_and_an_idle_client_draws_nothing() {
    let mut state = client(client_config());
    let redraws = |effects: &[AppEffect]| {
        effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::Redraw))
    };
    assert!(!redraws(&update(
        &mut state,
        AppMessage::Tick { now_ms: 1_000 }
    )));
    state.now_ms = 5_000;
    record(&mut state);
    let clock = |state: &AppState| state.view().voice.expect("voice is shown").clock;
    assert_eq!(clock(&state), Some(Duration::ZERO), "it starts at zero");
    update(&mut state, AppMessage::Tick { now_ms: 6_000 });
    assert_eq!(clock(&state), Some(Duration::from_secs(1)));
    update(&mut state, AppMessage::Tick { now_ms: 70_000 });
    assert_eq!(clock(&state), Some(Duration::from_secs(65)));
    end(&mut state);
    assert_eq!(clock(&state), None);
    assert!(!redraws(&update(
        &mut state,
        AppMessage::Tick { now_ms: 71_000 }
    )));
}

#[test]
fn a_recording_without_a_recorder_names_the_setting_and_starts_nothing() {
    let mut state = client(VoiceConfig {
        capture_command: Vec::new(),
        playback_command: Vec::new(),
        ..client_config()
    });
    let effects = record(&mut state);
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::ClientVoiceCapture { .. }))
    );
    assert_eq!(phase(&state), VoicePhase::Ready);
    assert!(last_notice(&state).contains("[voice] capture_command"));
    say(&mut state, "/voice status");
    let status = last_notice(&state);
    assert!(status.contains("Capture helper: not set."), "{status}");
    assert!(status.contains("Playback helper: not set."), "{status}");

    let mut state = client(client_config());
    for (source, ok) in [("capture", false), ("playback", false)] {
        update(
            &mut state,
            AppMessage::ClientVoiceHealth {
                session_id: SESSION.into(),
                generation: 0,
                source,
                ok,
            },
        );
    }
    say(&mut state, "/voice status");
    let status = last_notice(&state);
    assert!(status.contains("Capture helper: failed."), "{status}");
    assert!(status.contains("Playback helper: failed."), "{status}");
}

fn speaks(effects: &[AppEffect]) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, AppEffect::ClientVoiceSpeak { .. }))
}

fn reading(playback_command: Vec<String>) -> AppState {
    let mut state = client(VoiceConfig {
        read_aloud: true,
        playback_command,
        ..client_config()
    });
    connect(&mut state, 1);
    state
}

#[test]
fn a_reply_without_a_player_is_not_sent_and_the_setting_is_named_once_in_a_session() {
    let mut state = reading(Vec::new());
    let named = |state: &AppState| {
        notices(state)
            .iter()
            .filter(|text| text.contains("[voice] playback_command"))
            .count()
    };
    for _ in 0..3 {
        let effects = update(&mut state, finished_reply());
        assert!(!speaks(&effects), "nothing could play it");
    }
    assert_eq!(named(&state), 1);

    let mut state = reading(vec!["player".into()]);
    assert!(speaks(&update(&mut state, finished_reply())));
}

#[test]
fn a_failed_player_silences_read_aloud_until_it_is_asked_for_again() {
    let mut state = reading(vec!["player".into()]);
    let effects = update(&mut state, finished_reply());
    let epoch = effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::ClientVoiceSpeak { audio_epoch, .. } => Some(*audio_epoch),
            _ => None,
        })
        .expect("the first reply is spoken");
    let generation = 1;
    let fail = |state: &mut AppState, epoch| {
        update(
            state,
            AppMessage::ClientVoiceHealth {
                session_id: SESSION.into(),
                generation,
                source: "playback",
                ok: false,
            },
        );
        update(
            state,
            AppMessage::ClientVoice {
                session_id: SESSION.into(),
                generation,
                input: Input::SpeechFinished { audio_epoch: epoch },
                notice: None,
            },
        );
    };
    fail(&mut state, epoch);
    assert!(!speaks(&update(&mut state, finished_reply())));
    say(&mut state, "/voice read on");
    assert!(speaks(&update(&mut state, finished_reply())));
}

#[test]
fn read_aloud_without_a_player_says_at_once_that_nothing_will_be_heard() {
    let mut state = client(VoiceConfig {
        playback_command: Vec::new(),
        ..client_config()
    });
    say(&mut state, "/voice read on");
    let text = last_notice(&state);
    assert!(text.contains("you will hear nothing"), "{text}");
    assert!(text.contains("[voice] playback_command"), "{text}");

    let mut state = client(client_config());
    say(&mut state, "/voice read on");
    assert_eq!(last_notice(&state), "Read-aloud on.");
}

#[test]
fn voice_off_also_turns_read_aloud_off() {
    let mut state = reading(vec!["player".into()]);
    say(&mut state, "/voice off");
    assert_eq!(last_notice(&state), "Client voice off. Read-aloud off.");
    say(&mut state, "/voice on");
    assert!(!speaks(&update(&mut state, finished_reply())));
    say(&mut state, "/voice read on");
    assert!(speaks(&update(&mut state, finished_reply())));

    let mut state = gateway(true);
    gateway_input(&mut state, 0, replied("One."));
    let effects = say(&mut state, "/voice off");
    assert_eq!(requests(&effects), ["mode", "stop speech"]);
    assert_eq!(last_notice(&state), "Read-aloud off.");
    assert!(requests(&gateway_input(&mut state, 0, replied("Two."))).is_empty());
}

#[test]
fn the_view_tells_whether_client_voice_may_send_sound_to_a_remote_gateway() {
    for remote_audio in [false, true] {
        let state = client(VoiceConfig {
            remote_audio,
            ..client_config()
        });
        assert_eq!(state.view().client_voice, Some(remote_audio));
    }
    assert_eq!(gateway(false).view().client_voice, None);
}

#[test]
fn a_reply_the_gateway_reads_is_stopped_and_read_aloud_stays_on() {
    let mut state = gateway(true);
    let spoken = gateway_input(&mut state, 0, replied("A long story."));
    assert_eq!(requests(&spoken), ["speak A long story."]);
    assert_eq!(requests(&say(&mut state, "/voice stop")), ["stop speech"]);
    gateway_input(&mut state, 0, VoiceInput::SpeechStopped(Ok(())));
    assert_eq!(last_notice(&state), "Read-aloud stopped.");
    assert_eq!(
        requests(&gateway_input(&mut state, 0, replied("The next."))),
        ["speak The next."],
        "only this reply was ended"
    );
    assert_eq!(
        requests(&say(&mut state, "/voice read off")),
        ["stop speech"]
    );
    assert!(
        !notices(&state)
            .iter()
            .any(|text| text.contains("will finish"))
    );
}

#[test]
fn a_stop_is_sent_only_when_this_talaria_asked_the_gateway_to_speak() {
    let mut state = gateway(true);
    assert!(requests(&say(&mut state, "/voice stop")).is_empty());
    assert!(!last_notice(&state).is_empty(), "the person gets an answer");
    gateway_input(&mut state, 0, replied("One."));
    // The gateway speaks for the whole computer, so the next session can end it as well.
    open(&mut state, "local-session-2");
    assert_eq!(requests(&say(&mut state, "/voice stop")), ["stop speech"]);
    assert!(
        requests(&say(&mut state, "/voice stop")).is_empty(),
        "once is enough"
    );
}

#[test]
fn a_gateway_that_cannot_stop_speech_gets_one_plain_sentence() {
    for (code, message) in [(4020, "text required"), (-32601, "Method not found")] {
        let mut state = gateway(true);
        gateway_input(&mut state, 0, replied("One."));
        say(&mut state, "/voice stop");
        let before = notices(&state).len();
        gateway_input(
            &mut state,
            0,
            VoiceInput::SpeechStopped(Err(SpeechStopError {
                code: Some(code),
                message: message.into(),
                dropped: false,
            })),
        );
        assert_eq!(
            notices(&state)[before..],
            ["Gateway speech cannot be stopped once it has started."],
            "{code}"
        );
        assert_eq!(
            requests(&say(&mut state, "/voice stop")),
            ["stop speech"],
            "it still speaks, so the person may try again"
        );
    }
}

#[test]
fn one_stop_goes_out_after_a_reconnect_and_only_for_a_recording() {
    let mut state = gateway(false);
    connect(&mut state, 1);
    let mode = VoiceInput::ModeRead(Some("voice_only".into()));
    gateway_input(&mut state, 1, mode);
    drop_connection(&mut state);
    assert!(
        requests(&connect(&mut state, 2)).is_empty(),
        "nothing was recorded"
    );
    gateway_input(
        &mut state,
        2,
        VoiceInput::ModeRead(Some("voice_only".into())),
    );
    assert_eq!(requests(&record(&mut state)), [format!("start {SESSION}")]);
    gateway_input(&mut state, 2, started());
    drop_connection(&mut state);
    let effects = connect(&mut state, 3);
    assert_eq!(requests(&effects), [format!("stop {SESSION}")]);
    gateway_input(&mut state, 3, stopped());
    let idle = json!({"state": "idle"});
    update(&mut state, voice_event("voice.status", idle, 3));
    drop_connection(&mut state);
    assert!(requests(&connect(&mut state, 4)).is_empty());
    assert!(
        !notices(&state)
            .iter()
            .any(|text| text.contains("Recording state unknown"))
    );
}

#[test]
fn words_that_come_after_a_reconnect_go_behind_the_draft_and_are_not_sent() {
    for typed in ["", "typed"] {
        let mut state = gateway(false);
        connect(&mut state, 1);
        for generation in [1, 2] {
            if generation == 2 {
                gateway_input(&mut state, 1, started());
                drop_connection(&mut state);
                connect(&mut state, 2);
                gateway_input(&mut state, 2, stopped());
            }
            gateway_input(
                &mut state,
                generation,
                VoiceInput::ModeRead(Some("voice_only".into())),
            );
            gateway_input(
                &mut state,
                generation,
                VoiceInput::SubmitModeRead(Some("direct".into())),
            );
            if generation == 1 {
                record(&mut state);
            }
        }
        state.draft = typed.into();
        let effects = update(&mut state, transcript("late words", 2));
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, AppEffect::Send(Effect::SendPrompt { .. }))),
            "late words are the person's to send"
        );
        assert_eq!(state.draft, format!("{typed} late words").trim_start());
        assert_eq!(
            state.view().voice_told.map(|(_, text)| text.to_owned()),
            Some("Added to your draft: late words".into())
        );
    }
}

fn transcript(text: &str, generation: u64) -> AppMessage {
    voice_event("voice.transcript", json!({"text": text}), generation)
}

fn voice_event(kind: &str, payload: Value, generation: u64) -> AppMessage {
    use hermes_client::{Generation, Inbound, InboundEvent};
    use hermes_contract::events::EventFrame;
    let raw = json!({"type": kind, "session_id": SESSION, "payload": payload});
    AppMessage::Link(hermes_client::liveness::LinkEvent::Inbound {
        item: Inbound::Event(InboundEvent {
            generation: Generation(generation),
            frame: EventFrame::from_params(&raw).unwrap(),
            raw,
        }),
        replayed: false,
    })
}

#[test]
fn going_to_the_background_waits_for_the_stop_and_for_nothing_else() {
    let mut state = gateway(false);
    let (suspend, waiting) = std::sync::mpsc::channel();
    let send = |state: &mut AppState, suspend| {
        update(
            state,
            AppMessage::User(UserAction::EndRecording {
                suspend: Some(suspend),
            }),
        )
    };
    send(&mut state, suspend);
    assert_eq!(
        waiting.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Disconnected),
        "nothing records"
    );
    record(&mut state);
    gateway_input(&mut state, 0, started());
    let (suspend, waiting) = std::sync::mpsc::channel();
    let effects = send(&mut state, suspend);
    assert_eq!(requests(&effects), [format!("stop {SESSION}")]);
    assert_eq!(
        waiting.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty),
        "the stop has no answer yet"
    );
    gateway_input(&mut state, 0, stopped());
    assert_eq!(
        waiting.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Disconnected)
    );
    assert!(last_notice(&state).contains("went to the background"));

    let mut state = client(client_config());
    record(&mut state);
    let (suspend, _waiting) = std::sync::mpsc::channel();
    send(&mut state, suspend);
    assert_eq!(phase(&state), VoicePhase::Ready);
    let told = notices(&state);
    assert_eq!(
        told.iter()
            .filter(|text| text.contains("thrown away"))
            .count(),
        1,
        "one line says it: {told:?}"
    );
    assert!(last_notice(&state).contains("went to the background"));
}

#[test]
fn another_program_is_refused_with_the_key_that_ends_the_recording() {
    let mut state = client(client_config());
    state
        .key_bindings
        .insert("voice_record".into(), vec!["ctrl+t".into()]);
    record(&mut state);
    update(&mut state, AppMessage::User(UserAction::StopRecordingFirst));
    let text = last_notice(&state);
    assert!(text.contains("Ctrl+T"), "{text}");
    assert!(text.contains("Esc"), "{text}");
    assert_eq!(phase(&state), VoicePhase::Recording, "it goes on");
}

#[test]
fn a_recording_is_not_forgotten_when_its_session_could_not_be_left() {
    use talaria_app::app::SessionCleared;
    let mut state = gateway(false);
    connect(&mut state, 1);
    gateway_input(
        &mut state,
        1,
        VoiceInput::ModeRead(Some("voice_only".into())),
    );
    record(&mut state);
    gateway_input(&mut state, 1, started());
    drop_connection(&mut state);
    gateway_input(&mut state, 1, VoiceInput::DetachBegins);
    let failed = SessionCleared::DetachFailed {
        reason: "not connected".into(),
    };
    let effects = update(&mut state, AppMessage::SessionCleared(failed));
    assert!(requests(&effects).is_empty(), "nobody would hear it now");
    assert_eq!(
        phase(&state),
        VoicePhase::Recording,
        "it stays on the screen"
    );
    let effects = connect(&mut state, 2);
    assert_eq!(requests(&effects), [format!("stop {SESSION}")]);
}

#[test]
fn client_voice_stop_always_says_what_it_did() {
    let mut state = client(client_config());
    say(&mut state, "/voice read on");
    say(&mut state, "/voice stop");
    assert_eq!(last_notice(&state), "Nothing is being read aloud.");
    update(&mut state, finished_reply());
    say(&mut state, "/voice stop");
    assert_eq!(last_notice(&state), "Read-aloud stopped.");
}
