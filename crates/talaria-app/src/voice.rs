//! Gateway-side voice capture and per-session state.

pub mod fleet;
pub mod playback;
pub mod relay;
pub mod transport;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hermes_client::replay_source::ReplaySource;
use hermes_client::{Client, rpc::CallError};
use hermes_contract::schemas::{VoiceRecordResult, VoiceRecordStatus};
use serde_json::{Value, json};
use talaria_core::voice::{
    RecordStatus, TurnOutcome, VoiceEffect, VoiceEventKind, VoiceInput, VoicePhase, VoiceState,
};
use tokio::sync::watch;

const STOP_BUDGET: Duration = Duration::from_millis(500);
/// How long `Ctrl+Z` waits for the microphone to close before Talaria goes to the background.
pub const SUSPEND_BUDGET: Duration = Duration::from_secs(2);

/// What the application remembers about voice beside the two state machines.
#[derive(Default)]
pub(crate) struct VoiceDesk {
    /// The last line about voice, with its number.
    told: Option<(u64, String)>,
    /// `/voice read on` asked for speech, so replies are read although client voice is off.
    pub(crate) read_asked: bool,
    /// The player could not be started: nothing more goes to the speech service.
    pub(crate) player_failed: bool,
    /// The sessions, with their profile, that were told that no player is set.
    pub(crate) no_player_told: BTreeSet<(String, String)>,
    /// `Ctrl+Z` waits for the microphone until this is dropped.
    pub(crate) suspend: Option<std::sync::mpsc::Sender<()>>,
    /// A change of session threw a recording away, and the new session has not said so yet.
    pub(crate) lost_in_switch: bool,
}

impl VoiceDesk {
    /// Keep a line for the full-screen views, which cover the notices of the chat.
    pub(crate) fn tell(&mut self, text: &str) {
        if !text.contains('\n') {
            let number = self.told.as_ref().map_or(0, |(number, _)| *number);
            self.told = Some((number.wrapping_add(1), text.to_owned()));
        }
    }

    pub(crate) fn told(&self) -> Option<(u64, &str)> {
        self.told
            .as_ref()
            .map(|(number, text)| (*number, text.as_str()))
    }
}

/// Whether a helper command of `[voice]` was left out.
#[must_use]
pub fn helper_unset(command: &[String]) -> bool {
    command
        .first()
        .is_none_or(|program| program.trim().is_empty())
}
pub const MICROPHONE_WARNING: &str =
    "The gateway microphone may still be recording; it stops on silence or at the recording limit.";

/// Settlement of an in-flight recording call, kept apart from the visible phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordSettlement {
    /// A start was answered `recording`: the gateway microphone is open.
    Started,
    /// A start opened no microphone: answered `busy` or `stopped`, or refused outright.
    StartRefused,
    /// A stop was answered `stopped`.
    Stopped,
    /// A stop was answered with any other status: another client owns the microphone.
    Busy,
    /// The gateway answered with an error that does not say the microphone is closed.
    Error { code: i64 },
    /// No reply arrived that says what the microphone does.
    Lost,
}

/// Error codes with which the gateway refuses a start before it opens the microphone:
/// voice mode off, capture busy in another session, unknown action, and no voice methods.
const START_REFUSALS: [i64; 4] = [4015, 4016, 4019, -32601];

impl RecordSettlement {
    /// Read the reply to one `voice.record` call.
    #[must_use]
    pub fn of(start: bool, reply: &Result<VoiceRecordResult, CallError>) -> Self {
        match (start, reply) {
            // The word says nothing about the microphone.
            (_, Ok(reply)) if matches!(reply.status, VoiceRecordStatus::NotInContract(_)) => {
                Self::Lost
            }
            (true, Ok(reply)) if reply.status == VoiceRecordStatus::Recording => Self::Started,
            (true, Ok(_)) => Self::StartRefused,
            (true, Err(CallError::Rpc(error))) if START_REFUSALS.contains(&error.code) => {
                Self::StartRefused
            }
            (false, Ok(reply)) if reply.status == VoiceRecordStatus::Stopped => Self::Stopped,
            (false, Ok(_)) => Self::Busy,
            (_, Err(CallError::Rpc(error))) => Self::Error { code: error.code },
            (_, Err(_)) => Self::Lost,
        }
    }
}

/// What an orderly detach learned about the gateway microphone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetachStop {
    /// No capture was starting, running or stopping.
    NotRecording,
    /// The start in flight was refused, so no microphone opened.
    StartRefused,
    /// The gateway answered the stop with `stopped`.
    Confirmed,
    /// The gateway answered the stop with another status.
    Busy,
    /// The gateway answered with an error.
    Error { code: i64 },
    /// The stop budget ran out first.
    TimedOut,
    /// No readable reply arrived.
    Lost,
}

impl DetachStop {
    /// Whether the gateway microphone is known to be closed.
    #[must_use]
    pub fn released(self) -> bool {
        matches!(
            self,
            Self::NotRecording | Self::StartRefused | Self::Confirmed
        )
    }

    /// The outcome of a stop that settled as `settlement`.
    fn of_stop(settlement: RecordSettlement) -> Self {
        match settlement {
            RecordSettlement::Stopped => Self::Confirmed,
            RecordSettlement::Busy => Self::Busy,
            RecordSettlement::Error { code } => Self::Error { code },
            // The first two settle a start, never a stop.
            RecordSettlement::Started | RecordSettlement::StartRefused | RecordSettlement::Lost => {
                Self::Lost
            }
        }
    }
}

/// Voice capture is owned by the gateway; Talaria owns only one reducer per session.
#[derive(Clone, Debug)]
pub struct VoiceService {
    sessions: BTreeMap<String, VoiceState>,
    warnings: Arc<Mutex<Vec<String>>>,
    pending: BTreeMap<String, watch::Receiver<Option<RecordSettlement>>>,
    read_aloud: bool,
    speak_max_chars: usize,
    unavailable: bool,
    /// This Talaria asked the gateway to speak, in whichever session, and has not stopped it.
    asked_to_speak: bool,
}

impl Default for VoiceService {
    fn default() -> Self {
        Self {
            sessions: BTreeMap::new(),
            warnings: Arc::default(),
            pending: BTreeMap::new(),
            read_aloud: false,
            speak_max_chars: 1500,
            unavailable: false,
            asked_to_speak: false,
        }
    }
}

impl VoiceService {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn configure(&mut self, read_aloud: bool, speak_max_chars: usize) {
        self.read_aloud = read_aloud;
        self.speak_max_chars = speak_max_chars;
    }

    /// Hermes has one voice for the whole gateway, so the request outlives the session and the
    /// connection it was made on. Another gateway starts with a new service.
    pub(crate) fn set_asked_to_speak(&mut self, asked: bool) {
        self.asked_to_speak = asked;
    }

    pub(crate) fn asked_to_speak(&self) -> bool {
        self.asked_to_speak
    }

    pub fn open(&mut self, session_id: &str) -> bool {
        if self.sessions.contains_key(session_id) {
            return false;
        }
        let mut state = VoiceState::new(session_id, self.read_aloud, self.speak_max_chars);
        if self.unavailable {
            let _ = state.update(VoiceInput::Unavailable, true);
        }
        self.sessions.insert(session_id.to_owned(), state);
        true
    }

    #[must_use]
    pub fn get(&self, session_id: &str) -> Option<&VoiceState> {
        self.sessions.get(session_id)
    }

    pub fn update(
        &mut self,
        session_id: &str,
        input: VoiceInput,
        composer_empty: bool,
    ) -> Vec<VoiceEffect> {
        if !self.sessions.contains_key(session_id) {
            return Vec::new();
        }
        if matches!(input, VoiceInput::ConnectionOpened) {
            self.unavailable = false;
        }
        let unavailable = matches!(
            &input,
            VoiceInput::Unavailable
                | VoiceInput::RecordFailed {
                    code: Some(-32601),
                    ..
                }
                | VoiceInput::SpeakFailed {
                    code: Some(-32601),
                    ..
                }
        );
        let first = !self.unavailable;
        if unavailable {
            self.unavailable = true;
        }
        let mut effects = self
            .sessions
            .get_mut(session_id)
            .map_or_else(Vec::new, |state| state.update(input, composer_empty));
        if unavailable {
            if !first {
                effects.retain(|effect| !matches!(effect, VoiceEffect::Notice(text) if text == "Voice is not available on this gateway."));
            }
            for (id, state) in &mut self.sessions {
                if id != session_id {
                    let _ = state.update(VoiceInput::Unavailable, true);
                }
            }
        }
        effects
    }

    pub fn session_ids(&self) -> Vec<String> {
        self.sessions.keys().cloned().collect()
    }

    /// Preserve switch-time warnings for the application's injected error output.
    pub fn keep_warning(&self, warning: String) {
        if let Ok(mut warnings) = self.warnings.lock() {
            warnings.push(warning);
        }
    }

    pub fn take_warnings(&self) -> Vec<String> {
        self.warnings
            .lock()
            .map(|mut warnings| std::mem::take(&mut *warnings))
            .unwrap_or_default()
    }

    /// Track the reply independently from the reducer so quit can await an in-flight request.
    pub fn track_record(&mut self, session_id: &str) -> watch::Sender<Option<RecordSettlement>> {
        let (sender, receiver) = watch::channel(None);
        self.pending.insert(session_id.to_owned(), receiver);
        sender
    }

    /// Stop a capture before detaching and report what the gateway said.
    ///
    /// Writes [`MICROPHONE_WARNING`] to `err` exactly when the microphone is not known to be
    /// closed. It sends at most one `voice.record`, always a stop, and never starts a capture.
    pub async fn stop_before_detach(
        &mut self,
        client: &Client,
        session_id: &str,
        err: &mut (dyn Write + Send),
    ) -> DetachStop {
        let Some(state) = self.sessions.get_mut(session_id) else {
            return DetachStop::NotRecording;
        };
        let phase = state.phase();
        let pending = state.pending_record();
        state.update(VoiceInput::DetachBegins, true);
        let receiver = self.pending.get_mut(session_id);
        let stopping = phase == VoicePhase::Stopping;
        let should_wait = stopping || matches!(phase, VoicePhase::Starting | VoicePhase::Recording);
        if !should_wait {
            return DetachStop::NotRecording;
        }
        let operation = async {
            if let Some(pending_start) = pending {
                let Some(receiver) = receiver else {
                    return DetachStop::Lost;
                };
                while receiver.borrow().is_none() {
                    if receiver.changed().await.is_err() {
                        return DetachStop::Lost;
                    }
                }
                let Some(settled) = *receiver.borrow() else {
                    return DetachStop::Lost;
                };
                if !pending_start {
                    // A stop is already in flight; its reply is the answer.
                    return DetachStop::of_stop(settled);
                }
                match settled {
                    RecordSettlement::Started => {}
                    RecordSettlement::StartRefused => return DetachStop::StartRefused,
                    RecordSettlement::Error { code } => return DetachStop::Error { code },
                    RecordSettlement::Stopped | RecordSettlement::Busy | RecordSettlement::Lost => {
                        return DetachStop::Lost;
                    }
                }
            } else if stopping {
                return DetachStop::Lost;
            }
            let reply = hermes_client::voice_api::voice_record(client, session_id, false).await;
            DetachStop::of_stop(RecordSettlement::of(false, &reply))
        };
        let outcome = tokio::time::timeout(STOP_BUDGET, operation)
            .await
            .unwrap_or(DetachStop::TimedOut);
        if !outcome.released() {
            let _ = writeln!(err, "{MICROPHONE_WARNING}");
        }
        self.pending.remove(session_id);
        outcome
    }

    /// Feed a contract frame log through the same reducer used for live notifications.
    #[must_use]
    pub fn submit_from_script(&self, source: &ReplaySource) -> Vec<Value> {
        let mut sessions = BTreeMap::<String, VoiceState>::new();
        let mut frames = Vec::new();
        for record in source.inbound() {
            let Some((session, event)) = voice_event(&record.frame["params"], true) else {
                continue;
            };
            let state = sessions.entry(session.clone()).or_insert_with(|| {
                let mut voice = VoiceState::new(&session, false, 1500);
                voice.update(VoiceInput::ModeRead(Some("voice_only".into())), true);
                voice.update(VoiceInput::Press, true);
                voice.update(
                    VoiceInput::RecordReply {
                        start: true,
                        status: RecordStatus::Recording,
                        reason: None,
                    },
                    true,
                );
                voice
            });
            for effect in state.update(VoiceInput::Event(event), true) {
                if let VoiceEffect::Submit(text) = effect {
                    frames.push(json!({"method":"prompt.submit", "params":crate::sessions::submit_params(&session, &text, "voice-replay-1")}));
                }
            }
        }
        frames
    }

    #[must_use]
    pub fn read_aloud_frames(&self, cells: &[String]) -> Vec<Value> {
        let mut state = VoiceState::new("", true, 1500);
        state
            .update(
                VoiceInput::TurnCompleted {
                    assistant_markdown: cells.to_vec(),
                    outcome: TurnOutcome::Completed,
                    focused: true,
                },
                true,
            )
            .into_iter()
            .filter_map(|effect| match effect {
                VoiceEffect::Speak(text) => {
                    Some(json!({"method":"voice.tts", "params":{"text":text}}))
                }
                _ => None,
            })
            .collect()
    }

    #[must_use]
    pub fn read_aloud_after_error(&self, code: i64) -> bool {
        let mut state = VoiceState::new("", true, 1500);
        state.update(
            VoiceInput::SpeakFailed {
                code: Some(code),
                message: String::new(),
                dropped: false,
            },
            true,
        );
        state.read_aloud()
    }

    #[must_use]
    pub fn after_voice_stopped(&self, session_id: &str) -> Vec<Value> {
        let mut state = VoiceState::new(session_id, false, 1500);
        state.update(VoiceInput::VoiceStopped, true).into_iter().filter_map(|effect| match effect {
            VoiceEffect::ReadMode => Some(json!({"method":"config.get", "params":{"key":"voice", "session_id":session_id}})),
            _ => None,
        }).collect()
    }
}

/// Decode the event payload without retaining gateway text in logs.
#[must_use]
pub fn voice_event(params: &Value, focused: bool) -> Option<(String, VoiceEventKind)> {
    let session_id = params.get("session_id")?.as_str()?.to_owned();
    let payload = &params["payload"];
    let event = match params.get("type")?.as_str()? {
        "voice.status" => VoiceEventKind::Status {
            state: payload.get("state")?.as_str()?.to_owned(),
        },
        "voice.partial" => VoiceEventKind::Partial {
            text: payload.get("text")?.as_str()?.to_owned(),
        },
        "voice.transcript" => VoiceEventKind::Transcript {
            text: payload
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            stop_phrase: payload
                .get("stop_phrase")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            typed: payload
                .get("typed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            no_speech: payload
                .get("no_speech_limit")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            focused,
            session_id: session_id.clone(),
        },
        "voice.interrupted" => VoiceEventKind::Interrupted,
        _ => return None,
    };
    Some((session_id, event))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hermes_client::rpc::{CallError, RpcError};
    use hermes_contract::schemas::VoiceRecordResult;
    use serde_json::json;

    use super::{DetachStop, RecordSettlement};

    fn answered(status: &str) -> Result<VoiceRecordResult, CallError> {
        Ok(serde_json::from_value(json!({ "status": status })).expect("a contract status"))
    }

    fn refused(code: i64) -> Result<VoiceRecordResult, CallError> {
        Err(CallError::Rpc(RpcError::from_value(
            &json!({"code": code, "message": "refused"}),
        )))
    }

    /// Neither a recording nor a free microphone is claimed.
    #[test]
    fn a_status_that_is_not_known_says_nothing_about_the_microphone() {
        for start in [true, false] {
            assert_eq!(
                RecordSettlement::of(start, &answered("warming_up")),
                RecordSettlement::Lost
            );
        }
    }

    fn unanswered() -> Result<VoiceRecordResult, CallError> {
        Err(CallError::TimedOut {
            method: "voice.record".into(),
            after: Duration::from_secs(1),
        })
    }

    fn undecoded() -> Result<VoiceRecordResult, CallError> {
        Err(CallError::BadResult {
            method: "voice.record".into(),
            reason: "result did not decode",
        })
    }

    #[test]
    fn a_start_reply_settles_by_whether_the_microphone_opened() {
        use RecordSettlement as S;
        assert_eq!(S::of(true, &answered("recording")), S::Started);
        for status in ["busy", "stopped"] {
            assert_eq!(S::of(true, &answered(status)), S::StartRefused, "{status}");
        }
        // Voice mode off, capture busy elsewhere, unknown action, no voice methods.
        for code in [4015, 4016, 4019, -32601] {
            assert_eq!(S::of(true, &refused(code)), S::StartRefused, "{code}");
        }
        // The capture may have opened before the gateway failed.
        assert_eq!(S::of(true, &refused(5025)), S::Error { code: 5025 });
        assert_eq!(S::of(true, &unanswered()), S::Lost);
        assert_eq!(S::of(true, &undecoded()), S::Lost);
    }

    #[test]
    fn a_stop_reply_confirms_only_when_the_gateway_says_stopped() {
        use RecordSettlement as S;
        assert_eq!(S::of(false, &answered("stopped")), S::Stopped);
        for status in ["busy", "recording"] {
            assert_eq!(S::of(false, &answered(status)), S::Busy, "{status}");
        }
        // A code that refuses a start says nothing about a stop.
        for code in [4015, 4016, 4019, 5025, -32601] {
            assert_eq!(S::of(false, &refused(code)), S::Error { code }, "{code}");
        }
        assert_eq!(S::of(false, &unanswered()), S::Lost);
        assert_eq!(S::of(false, &undecoded()), S::Lost);
    }

    #[test]
    fn only_three_detach_outcomes_release_the_microphone() {
        use DetachStop as D;
        for outcome in [D::NotRecording, D::StartRefused, D::Confirmed] {
            assert!(outcome.released(), "{outcome:?}");
        }
        for outcome in [D::Busy, D::Error { code: 5025 }, D::TimedOut, D::Lost] {
            assert!(!outcome.released(), "{outcome:?}");
        }
    }

    #[test]
    fn a_settled_stop_maps_onto_its_detach_outcome() {
        use DetachStop as D;
        use RecordSettlement as S;
        assert_eq!(D::of_stop(S::Stopped), D::Confirmed);
        assert_eq!(D::of_stop(S::Busy), D::Busy);
        assert_eq!(D::of_stop(S::Error { code: 4016 }), D::Error { code: 4016 });
        // A start's settlement is no evidence that a stop was answered.
        for settlement in [S::Started, S::StartRefused, S::Lost] {
            assert_eq!(D::of_stop(settlement), D::Lost, "{settlement:?}");
        }
    }
}
