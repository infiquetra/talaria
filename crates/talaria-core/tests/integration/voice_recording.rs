//! A recording is always visible, ends on request, and its words are never lost or sent unasked.

use std::time::Duration;

use talaria_core::voice::client::{ClientVoice, Cutoff, Effect as ClientEffect, Input};
use talaria_core::voice::{
    RecordStatus, VoiceCommand, VoiceEffect, VoiceEventKind, VoiceInput, VoicePhase, VoiceState,
    VoiceView, stop_recording_first,
};

const SESSION: &str = "fixture-session";
const DROPPED: &str = "Recording state unknown: the connection dropped.";
const IN_DRAFT: &str = "Transcript added to your draft. Press Enter to send.";

fn gateway() -> VoiceState {
    let mut voice = VoiceState::new(SESSION, false, 1500);
    voice.update(VoiceInput::ModeRead(Some("voice_only".into())), true);
    voice
}

fn answer(voice: &mut VoiceState, start: bool, status: RecordStatus) -> Vec<VoiceEffect> {
    voice.update(
        VoiceInput::RecordReply {
            start,
            status,
            reason: None,
        },
        true,
    )
}

fn fail(voice: &mut VoiceState, start: bool, code: Option<i64>) -> Vec<VoiceEffect> {
    voice.update(
        VoiceInput::RecordFailed {
            start,
            code,
            message: "refused".into(),
            dropped: code.is_none(),
        },
        true,
    )
}

fn status(voice: &mut VoiceState, state: &str) -> Vec<VoiceEffect> {
    voice.update(
        VoiceInput::Event(VoiceEventKind::Status {
            state: state.into(),
        }),
        true,
    )
}

fn words(voice: &mut VoiceState, text: &str, composer_empty: bool) -> Vec<VoiceEffect> {
    voice.update(
        VoiceInput::Event(VoiceEventKind::Transcript {
            text: text.into(),
            stop_phrase: false,
            typed: false,
            no_speech: false,
            focused: true,
            session_id: SESSION.into(),
        }),
        composer_empty,
    )
}

fn recording() -> VoiceState {
    let mut voice = gateway();
    voice.update(VoiceInput::Press, true);
    answer(&mut voice, true, RecordStatus::Recording);
    assert_eq!(voice.phase(), VoicePhase::Recording);
    voice
}

fn records(effects: &[VoiceEffect]) -> Vec<bool> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            VoiceEffect::Record { start } => Some(*start),
            _ => None,
        })
        .collect()
}

fn says(effects: &[VoiceEffect], text: &str) -> bool {
    effects.contains(&VoiceEffect::Notice(text.into()))
}

fn assert_drafted(effects: &[VoiceEffect], text: &str) {
    assert!(
        effects.contains(&VoiceEffect::AppendToDraft(text.into())),
        "{text:?} goes to the draft: {effects:?}"
    );
    assert!(says(effects, IN_DRAFT), "and one line says so: {effects:?}");
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, VoiceEffect::Submit(_))),
        "it is never sent by itself: {effects:?}"
    );
}

#[test]
fn a_client_recording_counts_its_seconds() {
    let mut voice = ClientVoice::default();
    voice.update(Input::Tick(Duration::from_secs(9)));
    assert_eq!(voice.view(true, false).clock, None);
    voice.update(Input::Start);
    assert_eq!(voice.view(true, false).clock, Some(Duration::ZERO));
    voice.update(Input::Tick(Duration::from_secs(4)));
    voice.update(Input::Tick(Duration::from_secs(61)));
    assert_eq!(voice.view(true, false).clock, Some(Duration::from_secs(65)));
    voice.update(Input::Finish);
    assert_eq!(voice.view(true, false).clock, None, "the microphone is off");
    voice.update(Input::Cutoff(Cutoff::Escape));
    voice.update(Input::Quiet {
        audio_epoch: voice.audio_epoch(),
    });
    voice.update(Input::Start);
    assert_eq!(
        voice.view(true, false).clock,
        Some(Duration::ZERO),
        "the next recording starts from zero"
    );
}

#[test]
fn a_recording_that_waits_for_quiet_counts_as_on() {
    let mut voice = ClientVoice::default();
    voice.update(Input::SpeechStarted);
    voice.update(Input::Cutoff(Cutoff::Record));
    assert!(
        voice.view(true, false).recording(),
        "the microphone opens by itself in a moment"
    );
    assert_eq!(voice.view(true, false).phase, VoicePhase::Starting);
    voice.update(Input::Cutoff(Cutoff::Escape));
    assert!(!voice.view(true, false).recording());
    let epoch = voice.audio_epoch();
    assert!(voice.update(Input::Quiet { audio_epoch: epoch }).is_empty());
}

#[test]
fn only_an_open_microphone_counts_as_a_recording() {
    let shown = |phase| VoiceView {
        phase,
        label: None,
        partial: None,
        clock: None,
        read_aloud: false,
        speaking: false,
        esc_discards: false,
    };
    for phase in [VoicePhase::Starting, VoicePhase::Recording] {
        assert!(shown(phase).recording(), "{phase:?}");
    }
    for phase in [
        VoicePhase::Unknown,
        VoicePhase::Off,
        VoicePhase::Ready,
        VoicePhase::Stopping,
        VoicePhase::Transcribing,
    ] {
        assert!(!shown(phase).recording(), "{phase:?}");
    }
}

#[test]
fn ending_a_client_recording_throws_it_away() {
    let mut voice = ClientVoice::default();
    voice.update(Input::Start);
    assert!(voice.view(true, false).recording());
    assert!(voice.view(true, false).esc_discards);
    let effects = voice.update(Input::Cutoff(Cutoff::Escape));
    assert!(effects.contains(&ClientEffect::CancelCapture { epoch: 1 }));
    assert!(!voice.view(true, false).recording());
}

#[test]
fn ending_a_gateway_recording_stops_it_and_keeps_its_words_unsent() {
    let mut voice = recording();
    assert!(!voice.view().esc_discards);
    let effects = voice.update(VoiceInput::EndRecording, true);
    assert_eq!(records(&effects), [false], "one stop: {effects:?}");
    assert!(!voice.view().recording());
    assert!(
        voice.update(VoiceInput::EndRecording, true).is_empty(),
        "the second Esc is not for the microphone"
    );
    answer(&mut voice, false, RecordStatus::Stopped);
    status(&mut voice, "transcribing");
    // Direct mode and an empty composer would send the words of a finished recording.
    assert_drafted(&words(&mut voice, "half a thought", true), "half a thought");
    status(&mut voice, "idle");
    assert_eq!(voice.phase(), VoicePhase::Ready);

    voice.update(VoiceInput::Press, true);
    answer(&mut voice, true, RecordStatus::Recording);
    voice.update(VoiceInput::Press, true);
    assert!(
        words(&mut voice, "a whole one", true).contains(&VoiceEffect::Submit("a whole one".into())),
        "a recording that is finished the usual way is sent as before"
    );
}

#[test]
fn ending_a_recording_that_is_still_starting_waits_for_the_answer() {
    let mut voice = gateway();
    voice.update(VoiceInput::Press, true);
    let effects = voice.update(VoiceInput::EndRecording, true);
    assert!(
        records(&effects).is_empty(),
        "a stop that overtakes the start would stop nothing: {effects:?}"
    );
    assert!(!voice.view().recording());
    let effects = answer(&mut voice, true, RecordStatus::Recording);
    assert_eq!(records(&effects), [false], "{effects:?}");
    assert_eq!(voice.phase(), VoicePhase::Stopping);
    answer(&mut voice, false, RecordStatus::Stopped);
    assert_eq!(voice.phase(), VoicePhase::Transcribing);
    assert_drafted(&words(&mut voice, "too soon", true), "too soon");

    // Nothing opened, so nothing has to be stopped.
    for refused in [RecordStatus::Busy, RecordStatus::Stopped] {
        let mut voice = gateway();
        voice.update(VoiceInput::Press, true);
        voice.update(VoiceInput::EndRecording, true);
        assert!(records(&answer(&mut voice, true, refused)).is_empty());
        assert_eq!(voice.phase(), VoicePhase::Ready);
    }
    let mut voice = gateway();
    voice.update(VoiceInput::Press, true);
    voice.update(VoiceInput::EndRecording, true);
    assert!(records(&fail(&mut voice, true, Some(4016))).is_empty());
    assert_eq!(voice.phase(), VoicePhase::Ready);
}

#[test]
fn a_reconnect_sends_one_stop_for_a_recording_that_can_still_bring_words() {
    let mut starting = gateway();
    starting.update(VoiceInput::Press, true);
    let mut stopping = recording();
    stopping.update(VoiceInput::Press, true);
    let mut transcribing = recording();
    transcribing.update(VoiceInput::Press, true);
    answer(&mut transcribing, false, RecordStatus::Stopped);
    for mut voice in [starting, recording(), stopping, transcribing] {
        let before = voice.phase();
        let effects = voice.update(VoiceInput::ConnectionOpened, true);
        assert_eq!(records(&effects), [false], "{before:?}: {effects:?}");
        assert!(!says(&effects, DROPPED), "{before:?}: nothing failed yet");
        answer(&mut voice, false, RecordStatus::Stopped);
        assert_drafted(&words(&mut voice, "still here", true), "still here");
        assert!(
            records(&voice.update(VoiceInput::ConnectionOpened, true)).len() <= 1,
            "{before:?}"
        );
    }
}

#[test]
fn a_session_that_could_not_be_left_gets_the_stop_of_its_recording() {
    let connected = VoiceInput::LeaveFailed { connected: true };
    let mut voice = recording();
    voice.update(VoiceInput::DetachBegins, true);
    assert_eq!(records(&voice.update(connected, true)), [false]);
    answer(&mut voice, false, RecordStatus::Stopped);
    assert_drafted(&words(&mut voice, "still here", true), "still here");

    // The link is down: the next connection sends it, once.
    let mut voice = recording();
    voice.update(VoiceInput::DetachBegins, true);
    let down = VoiceInput::LeaveFailed { connected: false };
    assert_eq!(voice.update(down, true), []);
    assert!(voice.view().recording(), "it is on the screen again");
    assert_eq!(
        records(&voice.update(VoiceInput::ConnectionOpened, true)),
        [false]
    );

    // The new connection was there before the answer that leaving failed.
    let mut voice = recording();
    voice.update(VoiceInput::DetachBegins, true);
    assert!(records(&voice.update(VoiceInput::ConnectionOpened, true)).is_empty());
    let connected = VoiceInput::LeaveFailed { connected: true };
    assert_eq!(records(&voice.update(connected, true)), [false]);

    let mut voice = gateway();
    voice.update(VoiceInput::DetachBegins, true);
    let connected = VoiceInput::LeaveFailed { connected: true };
    assert_eq!(voice.update(connected, true), [], "nothing was recorded");
    assert_eq!(
        records(&voice.update(VoiceInput::Press, true)),
        [true],
        "the record key works again"
    );
}

#[test]
fn a_reconnect_with_nothing_recorded_sends_no_record_request() {
    let mut never = gateway();
    let mut done = recording();
    done.update(VoiceInput::Press, true);
    answer(&mut done, false, RecordStatus::Stopped);
    words(&mut done, "sent", true);
    status(&mut done, "idle");
    let mut refused = gateway();
    refused.update(VoiceInput::Press, true);
    fail(&mut refused, true, Some(4016));
    let mut left = recording();
    left.update(VoiceInput::DetachBegins, true);
    for voice in [&mut never, &mut done, &mut refused, &mut left] {
        let effects = voice.update(VoiceInput::ConnectionOpened, true);
        assert!(records(&effects).is_empty(), "{effects:?}");
        assert!(!says(&effects, DROPPED), "{effects:?}");
        assert_eq!(voice.phase(), VoicePhase::Unknown);
    }
}

#[test]
fn a_lost_answer_waits_for_the_connection_and_then_stops() {
    let mut voice = gateway();
    voice.update(VoiceInput::Press, true);
    let effects = fail(&mut voice, true, None);
    assert!(records(&effects).is_empty(), "nobody is there to hear it");
    assert!(!says(&effects, DROPPED), "{effects:?}");
    assert_eq!(
        voice.view().label.as_deref(),
        Some("REC? stops on reconnect")
    );
    let effects = voice.update(VoiceInput::ConnectionOpened, true);
    assert_eq!(records(&effects), [false], "{effects:?}");
    assert_eq!(voice.view().label, None);
    assert_drafted(&words(&mut voice, "it did record", true), "it did record");

    // The person ended it while the connection was down.
    let mut voice = recording();
    voice.update(VoiceInput::EndRecording, true);
    assert!(records(&fail(&mut voice, false, None)).is_empty());
    let effects = voice.update(VoiceInput::ConnectionOpened, true);
    assert_eq!(records(&effects), [false], "{effects:?}");
}

#[test]
fn an_unanswered_start_on_a_standing_connection_is_stopped_at_once() {
    let mut voice = gateway();
    voice.update(VoiceInput::Press, true);
    let effects = voice.update(VoiceInput::RecordUnanswered { start: true }, true);
    assert_eq!(records(&effects), [false], "{effects:?}");
    assert_drafted(&words(&mut voice, "heard anyway", true), "heard anyway");

    let mut voice = recording();
    voice.update(VoiceInput::Press, true);
    let effects = voice.update(VoiceInput::RecordUnanswered { start: false }, true);
    assert!(records(&effects).is_empty(), "no second try: {effects:?}");
    assert!(
        says(
            &effects,
            "Recording state unknown: the gateway did not answer the stop."
        ),
        "{effects:?}"
    );
    assert!(effects.contains(&VoiceEffect::ReadMode));
}

#[test]
fn a_refused_stop_after_a_reconnect_warns_once_and_is_not_repeated() {
    for code in [4016, 5025] {
        let mut voice = recording();
        voice.update(VoiceInput::ConnectionOpened, true);
        let effects = fail(&mut voice, false, Some(code));
        assert!(says(&effects, DROPPED), "{code}: {effects:?}");
        assert!(records(&effects).is_empty(), "{code}: no retry");
        assert!(effects.contains(&VoiceEffect::ReadMode), "{code}");
        let effects = voice.update(VoiceInput::ConnectionOpened, true);
        assert!(records(&effects).is_empty(), "{code}: nor on the next one");
        assert!(!says(&effects, DROPPED), "{code}");
    }
    let mut voice = recording();
    voice.update(VoiceInput::ConnectionOpened, true);
    let effects = answer(&mut voice, false, RecordStatus::Busy);
    assert!(says(&effects, DROPPED), "{effects:?}");
}

#[test]
fn a_recovered_recording_that_brings_nothing_frees_the_key_again() {
    let mut voice = recording();
    voice.update(VoiceInput::ConnectionOpened, true);
    answer(&mut voice, false, RecordStatus::Stopped);
    assert_eq!(voice.phase(), VoicePhase::Transcribing);
    voice.update(VoiceInput::Tick(Duration::from_secs(29)), true);
    assert_eq!(voice.phase(), VoicePhase::Transcribing);
    let effects = voice.update(VoiceInput::Tick(Duration::from_secs(1)), true);
    assert!(
        says(&effects, "No words came back from the recording."),
        "{effects:?}"
    );
    assert_eq!(voice.phase(), VoicePhase::Ready);
    // Its words may come later still: they don't pass for the words of the next recording.
    voice.update(VoiceInput::Press, true);
    answer(&mut voice, true, RecordStatus::Recording);
    assert_drafted(&words(&mut voice, "very late", true), "very late");
}

#[test]
fn voice_stop_read_off_and_off_ask_the_gateway_for_silence() {
    let command =
        |voice: &mut VoiceState, command| voice.update(VoiceInput::Command(command), true);
    let mut voice = VoiceState::new(SESSION, true, 1500);
    voice.update(VoiceInput::ModeRead(Some("all".into())), true);
    assert_eq!(
        command(&mut voice, VoiceCommand::Stop),
        [VoiceEffect::StopSpeech { asked: true }]
    );
    assert!(voice.read_aloud(), "the next reply is read again");

    let effects = command(&mut voice, VoiceCommand::Read(Some(false)));
    assert!(says(&effects, "Read-aloud off."), "{effects:?}");
    assert!(effects.contains(&VoiceEffect::StopSpeech { asked: false }));
    assert!(!voice.read_aloud());

    command(&mut voice, VoiceCommand::Read(Some(true)));
    let effects = command(&mut voice, VoiceCommand::Off);
    assert!(effects.contains(&VoiceEffect::SetMode { on: false }));
    assert!(effects.contains(&VoiceEffect::StopSpeech { asked: false }));
    assert!(says(&effects, "Read-aloud off."), "{effects:?}");
    assert!(!voice.read_aloud(), "off means silence");
}

#[test]
fn voice_stop_ends_a_gateway_recording_too() {
    let mut voice = recording();
    let effects = voice.update(VoiceInput::Command(VoiceCommand::Stop), true);
    assert_eq!(records(&effects), [false], "{effects:?}");
    assert!(effects.contains(&VoiceEffect::StopSpeech { asked: false }));
}

#[test]
fn another_program_waits_for_the_end_of_the_recording() {
    assert_eq!(
        stop_recording_first(true, Some("Alt+R")),
        "Stop the recording first: Alt+R keeps the words, Esc throws them away."
    );
    assert_eq!(
        stop_recording_first(true, None),
        "Stop the recording first: Esc throws it away."
    );
    assert_eq!(
        stop_recording_first(false, Some("F5")),
        "Stop the recording first: press F5 or Esc."
    );
    assert_eq!(
        stop_recording_first(false, None),
        "Stop the recording first: press Esc."
    );
}

#[test]
fn the_answer_to_a_speech_stop_is_one_plain_sentence() {
    use talaria_core::voice::SpeechStopError;
    let told = |answer| -> Vec<String> {
        let mut state = gateway();
        state
            .update(VoiceInput::SpeechStopped(answer), true)
            .into_iter()
            .map(|effect| match effect {
                VoiceEffect::Notice(text) => text,
                other => panic!("only a sentence: {other:?}"),
            })
            .collect()
    };
    let refused = |code, message: &str, dropped| {
        told(Err(SpeechStopError {
            code,
            message: message.into(),
            dropped,
        }))
    };
    let once = ["Gateway speech cannot be stopped once it has started."];
    assert_eq!(told(Ok(())), ["Read-aloud stopped."]);
    assert_eq!(refused(Some(4020), "text required", false), once);
    assert_eq!(refused(Some(-32601), "Method not found", false), once);
    for (code, message, dropped) in [(None, "", true), (Some(5026), "no provider", false)] {
        let text = refused(code, message, dropped);
        assert_eq!(text.len(), 1);
        assert!(!text[0].contains("Please report"), "{text:?}");
        assert!(!text[0].contains("Read-aloud stopped"), "{text:?}");
    }
}
