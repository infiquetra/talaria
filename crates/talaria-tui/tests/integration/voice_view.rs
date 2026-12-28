//! Microphone segment and the heard line, at several widths.

use std::time::Duration;

use talaria_tui::status::{Connection, Segment, StatusInputs, Tone, plan};
use talaria_tui::voice_view::{
    label_segment, partial_line, read_only_segment, ready_segment, recording_segment,
    transcribing_segment,
};

fn row(text: &str, cols: u16) -> String {
    let mut parser = vt100::Parser::new(1, cols, 0);
    parser.process(text.as_bytes());
    parser
        .screen()
        .rows(0, cols)
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_string()
}

#[test]
fn segment_and_partial_snapshots() {
    let bare = StatusInputs {
        connection: Connection::Connected,
        model: Some("alpha-model".to_owned()),
        needs_you: 2,
        ..StatusInputs::default()
    };
    let mut hidden = bare.clone();
    hidden.voice = None;
    assert_eq!(
        plan(&bare, None, 100).text(),
        plan(&hidden, None, 100).text(),
        "an empty voice value leaves the status line unchanged"
    );

    let recording = recording_segment(Duration::ZERO, false).expect("starting shows REC 0:00");
    assert_eq!(recording.text, "REC 0:00");
    assert_eq!(recording.tone, Tone::Warning);
    let long = recording_segment(Duration::from_secs(61 * 60 + 5), true).expect("REC 61:05");
    assert_eq!(long.text, "REC 61:05 +read");
    assert_eq!(long.tone, Tone::Warning);

    let ready = ready_segment(false).expect("ready shows voice");
    assert_eq!(ready.text, "voice");
    assert_eq!(ready.tone, Tone::Muted);
    assert_eq!(ready_segment(true).expect("ready read").text, "voice +read");
    let transcribing = transcribing_segment(false).expect("transcribing");
    assert_eq!(transcribing.text, "transcribing…");
    assert_eq!(transcribing.tone, Tone::Muted);
    assert_eq!(
        label_segment("warming", false).expect("label").text,
        "warming"
    );
    assert_eq!(read_only_segment().expect("read").text, "read");
    assert_eq!(read_only_segment().expect("read").tone, Tone::Muted);

    let heard = partial_line("what is\nnext", 40).expect("heard line");
    assert_eq!(heard, "heard: what is next");
    let cut = partial_line(&"word ".repeat(30), 20).expect("cut heard line");
    assert!(cut.starts_with("heard: "), "{cut}");
    assert!(cut.ends_with('…'), "{cut}");

    let mut inputs = bare.clone();
    inputs.model = Some("alpha-model-with-a-very-long-provider-name".to_owned());
    inputs.voice = Some(recording.clone());
    for cols in [40_u16, 60, 100, 160] {
        let text = plan(&inputs, None, cols).text();
        let screen = row(&text, cols);
        assert!(
            screen.contains("REC 0:00"),
            "{cols} columns lost the microphone: {screen:?}"
        );
        let heard_row = row(&heard, cols);
        assert!(
            heard_row.contains("heard:"),
            "{cols} columns lost the heard line: {heard_row:?}"
        );
    }
    let narrow = row(&plan(&inputs, None, 40).text(), 40);
    assert!(
        narrow.contains("REC 0:00"),
        "a narrow line keeps the microphone: {narrow:?}"
    );
    assert!(
        !narrow.contains("very-long-provider-name"),
        "a narrow line drops the model before the microphone: {narrow:?}"
    );

    assert!(
        Segment::Voice.priority() > Segment::NeedsYou.priority()
            && Segment::Voice.priority() < Segment::Approvals.priority(),
        "the microphone ranks immediately after prompts that need you"
    );
    assert_eq!(
        Segment::Voice.position() + 1,
        Segment::External.position(),
        "the microphone sits immediately before the external command"
    );
}

#[test]
fn phase_projection_hides_unknown_and_marks_a_pending_stop() {
    use talaria_core::voice::{RecordStatus, VoiceInput, VoiceState};
    use talaria_tui::voice_view::segment_for;

    let mut state = VoiceState::new("fixture-session", true, 1500);
    assert!(segment_for(&state.view()).is_none());
    state.update(VoiceInput::ModeRead(Some("voice_only".into())), true);
    state.update(VoiceInput::Press, true);
    state.update(
        VoiceInput::RecordReply {
            start: true,
            status: RecordStatus::Recording,
            reason: None,
        },
        true,
    );
    state.update(VoiceInput::Press, true);
    assert_eq!(
        segment_for(&state.view()).expect("stopping segment").text,
        "transcribing… +read"
    );
}

#[test]
fn speaking_indicator_appears_and_clears() {
    use talaria_core::voice::client::{ClientVoice, Cutoff, Input};
    use talaria_tui::voice_view::segment_for;

    let mut voice = ClientVoice::default();
    voice.update(Input::SpeechStarted);
    let shown = segment_for(&voice.view(true, false)).expect("speaking is on the status line");
    assert!(
        shown.text.contains("speaking"),
        "speech playing is visible: {}",
        shown.text
    );
    voice.update(Input::Cutoff(Cutoff::Stop));
    let after = segment_for(&voice.view(true, false))
        .map(|segment| segment.text)
        .unwrap_or_default();
    assert!(
        !after.contains("speaking"),
        "the speaking indicator clears when speech stops: {after}"
    );
}

#[test]
fn an_open_microphone_outlasts_everything_else_on_the_status_line() {
    use talaria_tui::status::NoticeLine;

    let crowded = StatusInputs {
        notice: Some(NoticeLine {
            text: "A notice that is far too long for the line it is shown on, whatever it says"
                .into(),
            tone: Tone::Error,
        }),
        warning_count: 12,
        connection: Connection::Reconnecting,
        model: Some("alpha-model-with-a-very-long-provider-name".into()),
        needs_you: 12,
        voice: recording_segment(Duration::from_secs(65), true),
        ..StatusInputs::default()
    };
    for cols in [30_u16, 40, 60, 80, 120] {
        let text = plan(&crowded, None, cols).text();
        assert!(
            text.contains("REC 1:05 +read"),
            "{cols} columns lost the microphone: {text:?}"
        );
        assert!(row(&text, cols).contains("REC 1:05 +read"), "{cols}");
    }
    let mut ready = crowded.clone();
    ready.voice = ready_segment(true);
    assert!(
        !plan(&ready, None, 40).text().contains("voice"),
        "a closed microphone gives way as before"
    );
}

#[test]
fn the_standing_line_names_the_recording_and_its_keys() {
    use talaria_core::voice::{VoicePhase, VoiceView};
    use talaria_tui::voice_view::standing_line;

    let shown = |phase, esc_discards| VoiceView {
        phase,
        label: None,
        partial: None,
        clock: Some(Duration::from_secs(65)),
        read_aloud: true,
        speaking: false,
        esc_discards,
    };
    let line = |phase, discards, key, columns| {
        standing_line(Some(&shown(phase, discards)), None, key, columns).map(|(text, _)| text)
    };
    let recording = VoicePhase::Recording;
    let key = Some("Alt+R");
    assert_eq!(
        line(recording, true, key, 60).as_deref(),
        Some(" REC 1:05 · Alt+R to finish · Esc to throw it away")
    );
    assert_eq!(
        line(recording, false, key, 60).as_deref(),
        Some(" REC 1:05 · Alt+R or Esc to stop")
    );
    assert_eq!(
        line(recording, true, None, 60).as_deref(),
        Some(" REC 1:05 · Esc to throw it away")
    );
    assert_eq!(
        line(recording, false, None, 60).as_deref(),
        Some(" REC 1:05 · Esc to stop")
    );
    assert_eq!(
        line(recording, true, key, 30).as_deref(),
        Some(" REC 1:05 · Alt+R to finish"),
        "a hint that does not fit goes whole"
    );
    assert_eq!(line(recording, true, key, 12).as_deref(), Some(" REC 1:05"));
    assert_eq!(
        line(VoicePhase::Starting, true, key, 60),
        line(recording, true, key, 60)
    );
    assert_eq!(
        line(VoicePhase::Transcribing, true, key, 60).as_deref(),
        Some(" transcribing…")
    );
    let waiting = VoiceView {
        label: Some("REC? stops on reconnect".into()),
        ..shown(VoicePhase::Stopping, false)
    };
    assert_eq!(
        standing_line(Some(&waiting), None, key, 60)
            .map(|(text, _)| text)
            .as_deref(),
        Some(" REC? stops on reconnect")
    );
    let told = |view: Option<&VoiceView>| {
        standing_line(view, Some("Recording thrown away."), key, 60).map(|(text, _)| text)
    };
    assert_eq!(told(None).as_deref(), Some(" Recording thrown away."));
    assert_eq!(
        told(Some(&shown(VoicePhase::Ready, true))).as_deref(),
        Some(" Recording thrown away.")
    );
    assert_eq!(
        told(Some(&shown(recording, true))).as_deref(),
        Some(" REC 1:05 · Recording thrown away."),
        "a line never hides the recording"
    );
    assert_eq!(
        told(Some(&shown(VoicePhase::Transcribing, true))).as_deref(),
        Some(" transcribing… · Recording thrown away.")
    );
    assert_eq!(standing_line(None, None, key, 60), None);
    for phase in [VoicePhase::Ready, VoicePhase::Off, VoicePhase::Unknown] {
        assert_eq!(line(phase, true, key, 60), None, "{phase:?}");
    }
}
