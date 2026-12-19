//! Client state for watching a Hermes-owned messaging handoff.

use hermes_contract::schemas::{HandoffFailResult, HandoffStateResult};

use crate::connectors::PlatformRow;

const CANCEL_REASON: &str = "cancelled in Talaria";

/// Why a typed destination cannot start a handoff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartError {
    Busy,
    InvalidPlatform,
}

/// The local phase of a handoff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandoffPhase {
    Requesting { cancel_on_queue: bool },
    Pending,
    Running,
    Cancelling,
    Finished,
}

/// A request for the application or a change to report to the user.
#[derive(Debug, PartialEq, Eq)]
pub enum HandoffEffect {
    Cancel { reason: &'static str },
    CheckState,
    Running,
    Completed,
    Failed { reason: String },
    Cancelled,
    StopWatching,
}

/// One handoff request and its watch state. Only replies and Escape can change its phase.
#[derive(Debug)]
pub struct Handoff {
    platform: String,
    phase: HandoffPhase,
}

impl Handoff {
    /// Validate the typed destination and prepare to send a request.
    ///
    /// # Errors
    ///
    /// Refuses an active foreground turn or an argument that is empty or has internal whitespace
    /// or control characters. Hermes checks whether the requested platform can accept the session.
    pub fn start(platform: &str, busy: bool) -> Result<Self, StartError> {
        if busy {
            return Err(StartError::Busy);
        }
        let platform = platform.trim();
        if platform.is_empty()
            || platform
                .chars()
                .any(|ch| ch.is_whitespace() || ch.is_control())
        {
            return Err(StartError::InvalidPlatform);
        }
        Ok(Self {
            platform: platform.to_ascii_lowercase(),
            phase: HandoffPhase::Requesting {
                cancel_on_queue: false,
            },
        })
    }

    /// The typed destination after normalization.
    #[must_use]
    pub fn platform(&self) -> &str {
        &self.platform
    }

    /// The current local phase.
    #[must_use]
    pub fn phase(&self) -> HandoffPhase {
        self.phase
    }

    /// Confirm that `handoff.request` queued the request.
    pub fn queued(&mut self) -> Option<HandoffEffect> {
        let HandoffPhase::Requesting { cancel_on_queue } = self.phase else {
            return None;
        };
        self.phase = HandoffPhase::Pending;
        if cancel_on_queue { self.escape() } else { None }
    }

    /// Apply a `handoff.state` result for the watched session and destination.
    pub fn update(&mut self, result: &HandoffStateResult) -> Option<HandoffEffect> {
        if matches!(
            self.phase,
            HandoffPhase::Requesting { .. } | HandoffPhase::Finished
        ) {
            return None;
        }
        let effect = match result.state.as_str() {
            "running" if self.phase == HandoffPhase::Pending => {
                self.phase = HandoffPhase::Running;
                return Some(HandoffEffect::Running);
            }
            "running" if self.phase == HandoffPhase::Cancelling => HandoffEffect::StopWatching,
            "completed" => HandoffEffect::Completed,
            "failed" => HandoffEffect::Failed {
                reason: result.error.clone(),
            },
            _ => return None,
        };
        self.phase = HandoffPhase::Finished;
        Some(effect)
    }

    /// Request cancellation before the gateway claims the handoff, or stop watching after claim.
    pub fn escape(&mut self) -> Option<HandoffEffect> {
        match self.phase {
            HandoffPhase::Requesting { .. } => {
                self.phase = HandoffPhase::Requesting {
                    cancel_on_queue: true,
                };
                None
            }
            HandoffPhase::Pending => {
                self.phase = HandoffPhase::Cancelling;
                Some(HandoffEffect::Cancel {
                    reason: CANCEL_REASON,
                })
            }
            HandoffPhase::Running => {
                self.phase = HandoffPhase::Finished;
                Some(HandoffEffect::StopWatching)
            }
            HandoffPhase::Cancelling | HandoffPhase::Finished => None,
        }
    }

    /// Apply a `handoff.fail` result. The gateway tells us if the destination claimed the handoff.
    pub fn cancelled(&mut self, result: &HandoffFailResult) -> Option<HandoffEffect> {
        if self.phase != HandoffPhase::Cancelling {
            return None;
        }
        let effect = match (result.failed, result.state.as_str()) {
            (true, _) => HandoffEffect::Cancelled,
            (false, "running") => HandoffEffect::StopWatching,
            (false, "completed") => HandoffEffect::Completed,
            (false, _) => return Some(HandoffEffect::CheckState),
        };
        self.phase = HandoffPhase::Finished;
        Some(effect)
    }
}

/// Alphabetical platform identifiers with an enabled connector and a home channel.
#[must_use]
pub fn eligible_platforms(platforms: &[PlatformRow]) -> Vec<&str> {
    let mut ids: Vec<_> = platforms
        .iter()
        .filter(|platform| platform.enabled && platform.home_channel.is_some())
        .map(|platform| platform.id.as_str())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}
