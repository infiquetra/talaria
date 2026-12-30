//! Words for the running turn of the peeked session.

use std::time::Duration;

use hermes_client::Client;
use hermes_contract::schemas::{
    CanonicalCorrectionAck, CanonicalCorrectionAckStatus, CanonicalCorrectionResult,
};
use talaria_core::fleet_view::{SteerInput, SteerOutcome};
use talaria_core::queue::{QueueAction, hand_over, handed_over};
use talaria_core::session::{Effect, Event, SessionId, SessionState};

use super::PeekService;
use crate::queue::QueueService;

/// One call that waits for its answer. The session's events go on in the meantime.
pub struct SteerCall {
    client: Client,
    session_id: SessionId,
    effect: Effect,
    timeout: Duration,
}

/// The answer to a [`SteerCall`].
pub struct SteerAnswer {
    outcome: SteerOutcome,
    ack: Option<CanonicalCorrectionAck>,
}

impl SteerCall {
    pub(crate) fn new(client: Client, session_id: &str, effect: Effect, timeout: Duration) -> Self {
        Self {
            client,
            session_id: SessionId::new(session_id),
            effect,
            timeout,
        }
    }

    pub async fn run(self) -> SteerAnswer {
        let mut service = QueueService::new(self.client, self.session_id);
        // Without an answer in time the turn may have the words.
        let events = tokio::time::timeout(self.timeout, service.run(self.effect)).await;
        SteerAnswer::from_events(events.unwrap_or_default())
    }
}

impl SteerAnswer {
    pub(crate) fn not_connected() -> Self {
        Self {
            outcome: SteerOutcome::Refused {
                reason: "not_connected".to_owned(),
            },
            ack: None,
        }
    }

    pub(crate) fn outcome(self) -> SteerOutcome {
        self.outcome
    }

    /// Read what the queue service says about the call.
    pub(crate) fn from_events(events: Vec<Event>) -> Self {
        let mut answer = Self {
            outcome: SteerOutcome::Unknown,
            ack: None,
        };
        for event in events {
            match event {
                Event::SteerResult(CanonicalCorrectionResult::VoiceStopped(_)) => {
                    answer.outcome = SteerOutcome::VoiceStopped;
                }
                Event::SteerResult(CanonicalCorrectionResult::CorrectionAck(ack)) => {
                    answer.outcome = match ack.status {
                        CanonicalCorrectionAckStatus::Queued
                        | CanonicalCorrectionAckStatus::Redirected => SteerOutcome::HandedOver,
                        CanonicalCorrectionAckStatus::Rejected if ack.delivered == Some(false) => {
                            SteerOutcome::NotTaken
                        }
                        CanonicalCorrectionAckStatus::Rejected
                        | CanonicalCorrectionAckStatus::NotInContract(_) => SteerOutcome::Unknown,
                    };
                    answer.ack = Some(ack);
                }
                Event::QueueCallRefused {
                    action: QueueAction::SteerText,
                    reason,
                    ..
                } => {
                    answer.outcome = if reason == "unknown_method" {
                        SteerOutcome::Unsupported
                    } else {
                        SteerOutcome::Refused { reason }
                    };
                }
                _ => {}
            }
        }
        answer
    }

    /// Put accepted words into the view of the session, and say what became of them.
    pub(crate) fn settle(self, state: &mut SessionState) -> SteerOutcome {
        if self.outcome == SteerOutcome::HandedOver
            && let Some(ack) = &self.ack
        {
            handed_over(state, ack);
        }
        self.outcome
    }
}

impl PeekService {
    /// The call that hands `text` to the running turn, or why there is none.
    pub fn steer(&self, text: String) -> Result<SteerCall, SteerOutcome> {
        let (Some(session), Some(link)) = (&self.session, &self.link) else {
            return Err(SteerOutcome::NotAttached {
                reason: "no session is open".to_owned(),
            });
        };
        let effect = hand_over(&session.state, text).ok_or(SteerOutcome::NothingRuns)?;
        Ok(SteerCall::new(
            link.client.clone(),
            &session.opened.session_id,
            effect,
            self.timeouts.call,
        ))
    }

    /// Apply the answer to a call of [`PeekService::steer`].
    pub fn steered(&mut self, answer: SteerAnswer) {
        let Some(session) = &mut self.session else {
            return;
        };
        let outcome = answer.settle(&mut session.state);
        if outcome == SteerOutcome::HandedOver {
            self.handed_seen = (true, true);
        }
        // The overlay learns of the words first, then of what the turn did with them.
        self.steers.push(SteerInput::Done {
            key: session.key.clone(),
            outcome,
        });
        self.note_handed();
    }

    /// Tell the overlay about words that made no call.
    pub(crate) fn note_steer(&mut self, input: SteerInput) {
        self.steers.push(input);
    }

    /// Note how the turn went on with the words since the last look.
    pub(super) fn note_handed(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        let key = session.key.clone();
        let handed = &mut session.state.queue.handed;
        let (was_waiting, was_open) = self.handed_seen;
        self.handed_seen = (handed.is_waiting(), handed.is_open());
        if let Some(text) = handed.take_unread() {
            self.steers.push(SteerInput::Returned {
                key,
                text,
                certain: true,
            });
        } else if was_open && !handed.is_open() {
            self.steers.push(SteerInput::Read(key));
        } else if was_waiting && !handed.is_waiting() {
            self.steers.push(SteerInput::Step(key));
        }
    }

    /// The turn of this session is out of sight.
    pub(super) fn lose_handed(&mut self, session_id: &str) {
        let Some(session) = self
            .session
            .as_mut()
            .filter(|session| session.opened.session_id == session_id)
        else {
            return;
        };
        self.handed_seen = (false, false);
        if let Some(text) = session.state.queue.handed.give_up() {
            self.steers.push(SteerInput::Returned {
                key: session.key.clone(),
                text,
                certain: false,
            });
        }
    }

    /// What became of handed over words since the last call.
    pub fn take_steers(&mut self) -> Vec<SteerInput> {
        std::mem::take(&mut self.steers)
    }
}
