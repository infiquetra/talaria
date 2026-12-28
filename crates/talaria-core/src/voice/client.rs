//! Client-side voice state.

#[derive(Default)]
pub struct ClientVoice {
    epoch: u64,
    phase: Phase,
    speaking: bool,
    waiting_quiet: bool,
    record_after_quiet: bool,
    recorded: std::time::Duration,
}

#[cfg(test)]
mod tests {
    use super::{ClientVoice, Cutoff, Effect, Input};

    #[test]
    fn quiet_timeout_kills_output_and_never_starts_capture() {
        let mut voice = ClientVoice::default();
        voice.update(Input::SpeechStarted);
        voice.update(Input::Cutoff(Cutoff::Record));
        let epoch = voice.audio_epoch();
        assert!(matches!(
            voice
                .update(Input::QuietTimeout { audio_epoch: epoch })
                .as_slice(),
            [Effect::KillPlayback { .. }, Effect::Notice(_)]
        ));
        assert!(!voice.recording());
        assert!(voice.update(Input::Quiet { audio_epoch: epoch }).is_empty());
        assert!(!voice.recording());
    }

    #[test]
    fn cancelling_capture_discards_its_late_results() {
        let mut voice = ClientVoice::default();
        voice.update(Input::Start);
        let old_epoch = voice.audio_epoch();
        let effects = voice.update(Input::Cutoff(Cutoff::Stop));
        assert!(effects.contains(&Effect::CancelCapture { epoch: old_epoch }));
        assert!(
            voice
                .update(Input::CaptureFinished { epoch: old_epoch })
                .is_empty()
        );
        assert!(
            voice
                .update(Input::Text {
                    epoch: old_epoch,
                    text: "late".into()
                })
                .is_empty()
        );
        assert!(!voice.recording());
    }

    #[test]
    fn cancelling_transcription_aborts_worker_and_discards_reply() {
        let mut voice = ClientVoice::default();
        voice.update(Input::Start);
        let old_epoch = voice.audio_epoch();
        voice.update(Input::CaptureFinished { epoch: old_epoch });
        let effects = voice.update(Input::Cutoff(Cutoff::Stop));
        assert!(effects.contains(&Effect::CancelCapture { epoch: old_epoch }));
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, Effect::StopPlayback { .. }))
        );
        assert!(
            voice
                .update(Input::Text {
                    epoch: old_epoch,
                    text: "late".into()
                })
                .is_empty()
        );
    }

    #[test]
    fn cancelled_barge_in_cannot_start_on_old_quiet_confirmation() {
        let mut voice = ClientVoice::default();
        voice.update(Input::SpeechStarted);
        voice.update(Input::Cutoff(Cutoff::Record));
        let old_epoch = voice.audio_epoch();
        voice.update(Input::Cutoff(Cutoff::Stop));
        assert!(
            voice
                .update(Input::Quiet {
                    audio_epoch: old_epoch
                })
                .is_empty()
        );
        assert!(
            voice
                .update(Input::Quiet {
                    audio_epoch: voice.audio_epoch()
                })
                .is_empty()
        );
        assert!(!voice.recording());
    }

    #[test]
    fn interruption_stops_the_matching_read_aloud_and_opens_no_microphone() {
        let mut voice = ClientVoice::default();
        voice.update(Input::SpeechStarted);
        let spoken = voice.audio_epoch();
        let effects = voice.update(Input::Interrupted {
            audio_epoch: spoken,
        });
        let stopped = voice.audio_epoch();
        assert_eq!(
            effects,
            [Effect::StopPlayback {
                audio_epoch: stopped
            }]
        );
        assert_eq!(stopped, spoken + 1, "later playback results are stale");
        assert!(!voice.speaking());
        assert!(voice.active(), "it waits for the helper to go quiet");
        assert!(
            voice
                .update(Input::Quiet {
                    audio_epoch: stopped
                })
                .is_empty(),
            "quiet after an interruption starts no capture"
        );
        assert!(!voice.recording());
        assert!(!voice.active());
    }

    #[test]
    fn interruption_for_an_older_read_aloud_leaves_its_replacement_playing() {
        let mut voice = ClientVoice::default();
        voice.update(Input::SpeechStarted);
        let first = voice.audio_epoch();
        voice.update(Input::SpeechFinished { audio_epoch: first });
        voice.update(Input::SpeechStarted);
        let replacement = voice.audio_epoch();
        assert_ne!(first, replacement);
        assert!(
            voice
                .update(Input::Interrupted { audio_epoch: first })
                .is_empty()
        );
        assert!(voice.speaking());
        assert_eq!(voice.audio_epoch(), replacement);
    }

    #[test]
    fn a_second_interruption_does_nothing() {
        let mut voice = ClientVoice::default();
        voice.update(Input::SpeechStarted);
        let spoken = voice.audio_epoch();
        assert_eq!(
            voice
                .update(Input::Interrupted {
                    audio_epoch: spoken
                })
                .len(),
            1
        );
        let after = voice.audio_epoch();
        for audio_epoch in [spoken, after] {
            assert!(
                voice.update(Input::Interrupted { audio_epoch }).is_empty(),
                "epoch {audio_epoch}"
            );
        }
        assert_eq!(voice.audio_epoch(), after);
    }

    #[test]
    fn interruption_never_cancels_a_capture_or_finished_speech() {
        let mut voice = ClientVoice::default();
        voice.update(Input::SpeechStarted);
        let spoken = voice.audio_epoch();
        voice.update(Input::SpeechFinished {
            audio_epoch: spoken,
        });
        assert!(
            voice
                .update(Input::Interrupted {
                    audio_epoch: spoken
                })
                .is_empty(),
            "the read-aloud had already finished"
        );
        voice.update(Input::Start);
        let recording = voice.audio_epoch();
        assert!(
            voice
                .update(Input::Interrupted {
                    audio_epoch: recording
                })
                .is_empty(),
            "a capture is not read-aloud"
        );
        assert!(voice.recording());
        assert_eq!(voice.audio_epoch(), recording);
    }
}

#[derive(Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Ready,
    Recording,
    Finishing,
    Transcribing,
    Detached,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cutoff {
    /// Push-to-talk while speech or synthesis is still outstanding.
    Record,
    Stop,
    ReadOff,
    Escape,
    TargetChanged,
    /// Talaria goes to the background, where nobody would see that it records.
    Background,
    Quit,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Input {
    Start,
    Finish,
    CaptureFinished {
        epoch: u64,
    },
    Text {
        epoch: u64,
        text: String,
    },
    Failed {
        epoch: u64,
    },
    Reopen,
    Detach,
    /// Playback or synthesis is outstanding.
    SpeechStarted,
    /// Playback completed for this epoch.
    SpeechFinished {
        audio_epoch: u64,
    },
    /// Stop speech before any new recording.
    Cutoff(Cutoff),
    /// The playback helper reported that output is quiet.
    Quiet {
        audio_epoch: u64,
    },
    /// The quiet confirmation deadline expired.
    QuietTimeout {
        audio_epoch: u64,
    },
    /// The gateway reported an interruption for the read-aloud that began at this epoch.
    Interrupted {
        audio_epoch: u64,
    },
    /// Time that passed. Only a recording counts it.
    Tick(std::time::Duration),
    /// A synthesis result that may belong to an older audio epoch.
    LateSynthesis {
        audio_epoch: u64,
        text: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    Capture { epoch: u64 },
    FinishCapture { epoch: u64 },
    CancelCapture { epoch: u64 },
    Transcribe { epoch: u64 },
    Draft(String),
    StopPlayback { audio_epoch: u64 },
    KillPlayback { audio_epoch: u64 },
    Notice(String),
}

impl ClientVoice {
    #[must_use]
    pub fn active(&self) -> bool {
        self.speaking || self.waiting_quiet || !matches!(self.phase, Phase::Ready | Phase::Detached)
    }

    #[must_use]
    pub fn speaking(&self) -> bool {
        self.speaking
    }

    #[must_use]
    pub fn recording(&self) -> bool {
        self.phase == Phase::Recording
    }

    /// A press of the record key would open the microphone, now or once speech is quiet.
    #[must_use]
    pub fn idle_or_speaking(&self) -> bool {
        !self.active() || self.speaking
    }

    /// A recording is on, or its words are not here yet.
    #[must_use]
    pub fn listening(&self) -> bool {
        self.record_after_quiet || !matches!(self.phase, Phase::Ready | Phase::Detached)
    }

    #[must_use]
    pub fn view(&self, enabled: bool, read_aloud: bool) -> super::VoiceView {
        let phase = if !enabled {
            super::VoicePhase::Off
        } else {
            match self.phase {
                // The microphone opens by itself as soon as the speaker is quiet.
                Phase::Ready if self.record_after_quiet => super::VoicePhase::Starting,
                Phase::Ready | Phase::Detached => super::VoicePhase::Ready,
                Phase::Recording => super::VoicePhase::Recording,
                Phase::Finishing => super::VoicePhase::Stopping,
                Phase::Transcribing => super::VoicePhase::Transcribing,
            }
        };
        super::VoiceView {
            phase,
            label: None,
            partial: None,
            clock: match phase {
                super::VoicePhase::Starting => Some(std::time::Duration::ZERO),
                super::VoicePhase::Recording => Some(self.recorded),
                _ => None,
            },
            read_aloud,
            speaking: self.speaking,
            esc_discards: true,
        }
    }

    /// The counter that invalidates late playback and capture results.
    #[must_use]
    pub fn audio_epoch(&self) -> u64 {
        self.epoch
    }

    fn open_microphone(&mut self) -> Vec<Effect> {
        self.phase = Phase::Recording;
        self.recorded = std::time::Duration::ZERO;
        vec![Effect::Capture { epoch: self.epoch }]
    }

    pub fn update(&mut self, input: Input) -> Vec<Effect> {
        match input {
            Input::Start if self.phase == Phase::Ready && !self.speaking && !self.waiting_quiet => {
                self.epoch = self.epoch.saturating_add(1);
                self.open_microphone()
            }
            Input::Tick(delta) if self.phase == Phase::Recording => {
                self.recorded = self.recorded.saturating_add(delta);
                Vec::new()
            }
            Input::CaptureFinished { epoch }
                if epoch == self.epoch
                    && matches!(self.phase, Phase::Recording | Phase::Finishing) =>
            {
                self.phase = Phase::Transcribing;
                vec![Effect::Transcribe { epoch }]
            }
            Input::Finish if self.phase == Phase::Recording => {
                self.phase = Phase::Finishing;
                vec![Effect::FinishCapture { epoch: self.epoch }]
            }
            Input::Text { epoch, text }
                if epoch == self.epoch && self.phase == Phase::Transcribing =>
            {
                self.phase = Phase::Ready;
                let text = super::clean_transcript(&text);
                if text.is_empty() {
                    Vec::new()
                } else {
                    vec![Effect::Draft(text)]
                }
            }
            Input::Detach => {
                self.phase = Phase::Detached;
                self.speaking = false;
                self.record_after_quiet = false;
                Vec::new()
            }
            Input::Failed { epoch } if epoch == self.epoch && self.phase != Phase::Detached => {
                self.phase = Phase::Ready;
                Vec::new()
            }
            Input::Reopen if self.phase == Phase::Detached => {
                self.phase = Phase::Ready;
                Vec::new()
            }
            Input::SpeechStarted
                if self.phase == Phase::Ready && !self.waiting_quiet && !self.speaking =>
            {
                self.epoch = self.epoch.saturating_add(1);
                self.speaking = true;
                Vec::new()
            }
            Input::SpeechFinished { audio_epoch } if audio_epoch == self.epoch => {
                self.speaking = false;
                Vec::new()
            }
            Input::Cutoff(Cutoff::Record) if self.phase == Phase::Recording => {
                self.phase = Phase::Finishing;
                vec![Effect::FinishCapture { epoch: self.epoch }]
            }
            Input::Cutoff(Cutoff::Record)
                if matches!(self.phase, Phase::Finishing | Phase::Transcribing)
                    || self.waiting_quiet =>
            {
                vec![Effect::Notice("Voice is busy.".into())]
            }
            Input::Cutoff(Cutoff::Record) if self.phase == Phase::Ready && !self.speaking => {
                self.update(Input::Start)
            }
            Input::Cutoff(reason) => {
                let previous_epoch = self.epoch;
                let stop_output = self.speaking || self.waiting_quiet;
                let cancel_capture = matches!(
                    self.phase,
                    Phase::Recording | Phase::Finishing | Phase::Transcribing
                );
                self.epoch = self.epoch.saturating_add(1);
                self.speaking = false;
                self.waiting_quiet = stop_output;
                self.record_after_quiet = reason == Cutoff::Record && stop_output;
                if self.phase != Phase::Detached {
                    self.phase = Phase::Ready;
                }
                let mut effects = Vec::new();
                if cancel_capture {
                    let text = if reason == Cutoff::Background {
                        "Recording thrown away: Talaria went to the background."
                    } else {
                        "Recording thrown away."
                    };
                    effects.push(Effect::Notice(text.into()));
                    effects.push(Effect::CancelCapture {
                        epoch: previous_epoch,
                    });
                }
                effects.push(Effect::StopPlayback {
                    audio_epoch: self.epoch,
                });
                if reason == Cutoff::ReadOff {
                    effects.push(Effect::Notice("Read-aloud stopped.".into()));
                }
                effects
            }
            Input::Quiet { audio_epoch } if self.waiting_quiet && audio_epoch == self.epoch => {
                self.waiting_quiet = false;
                if std::mem::take(&mut self.record_after_quiet) && self.phase == Phase::Ready {
                    self.open_microphone()
                } else {
                    Vec::new()
                }
            }
            Input::QuietTimeout { audio_epoch }
                if self.waiting_quiet && audio_epoch == self.epoch =>
            {
                self.record_after_quiet = false;
                vec![
                    Effect::KillPlayback { audio_epoch },
                    Effect::Notice(
                        "Voice playback did not become quiet; recording was not started.".into(),
                    ),
                ]
            }
            // Unlike a cutoff, this never cancels a capture and never records afterwards.
            Input::Interrupted { audio_epoch } if self.speaking && audio_epoch == self.epoch => {
                self.epoch = self.epoch.saturating_add(1);
                self.speaking = false;
                self.waiting_quiet = true;
                self.record_after_quiet = false;
                vec![Effect::StopPlayback {
                    audio_epoch: self.epoch,
                }]
            }
            Input::LateSynthesis { .. } => Vec::new(),
            _ => Vec::new(),
        }
    }
}
