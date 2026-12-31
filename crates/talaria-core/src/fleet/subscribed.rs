//! What an attached session's owner reports.

use super::{NeedSlot, NeedSummary, Outcome};
use crate::session::{PromptKind, TurnOutcome, TurnState, Usage, is_answerable};

/// One need taken from attached session state.
#[derive(Clone, Debug, PartialEq)]
pub struct SubscribedNeed {
    /// Prompt, masked request, or a waiting placeholder.
    pub slot: NeedSlot,
    /// What the need asks for.
    pub summary: NeedSummary,
    /// Offered choices.
    pub choices: Vec<String>,
    /// Generation of the prompt, when the state has one.
    pub execution_generation: Option<i64>,
    /// Timeout hint.
    pub timeout_s: Option<f64>,
}

/// Turn of an attached session.
#[derive(Clone, Debug, PartialEq)]
pub enum SubscribedTurn {
    /// No turn is open.
    Idle,
    /// A turn is running.
    Running {
        /// Seconds since 1970, when the state has a start.
        started_at: Option<f64>,
    },
    /// The turn has finished.
    Finished(Outcome),
}

/// The view an owner sends while it holds the session.
#[derive(Clone, Debug, PartialEq)]
pub struct SubscribedView {
    /// Turn.
    pub turn: SubscribedTurn,
    /// Open needs.
    pub needs: Vec<SubscribedNeed>,
    /// Activity text.
    pub activity: Option<String>,
    /// Usage cost. List calls do not provide this.
    pub cost_usd: Option<f64>,
    /// Model.
    pub model: Option<String>,
    /// Title.
    pub title: Option<String>,
}

impl SubscribedView {
    /// Read attached state. `masked` is `(request id, summary)` pairs the caller already
    /// converted. This crate does not name the caller's request type.
    pub fn from_state(
        state: &crate::session::SessionState,
        masked: &[(String, NeedSummary)],
    ) -> SubscribedView {
        let turn = match state.turn() {
            TurnState::Idle => SubscribedTurn::Idle,
            TurnState::Running => SubscribedTurn::Running {
                started_at: state.turn_clock.started_at,
            },
            TurnState::Finished(outcome) => SubscribedTurn::Finished(match outcome {
                TurnOutcome::Completed => Outcome::Completed,
                TurnOutcome::Failed => Outcome::Failed,
                TurnOutcome::Interrupted => Outcome::Interrupted,
                TurnOutcome::Unknown => Outcome::Unknown,
            }),
        };
        let mut needs: Vec<SubscribedNeed> = state
            .open_prompts()
            .filter(|prompt| {
                prompt.kind != PromptKind::ServerRequest
                    || is_answerable(prompt.command.as_deref().unwrap_or_default())
            })
            .map(|prompt| SubscribedNeed {
                slot: NeedSlot::Prompt(prompt.key.prompt_id.clone()),
                summary: match prompt.kind {
                    PromptKind::Approval => NeedSummary::Approval {
                        command: prompt.command.clone().unwrap_or_default(),
                        description: prompt.description.clone().unwrap_or_default(),
                    },
                    PromptKind::Clarify => {
                        NeedSummary::Question(prompt.question.clone().unwrap_or_default())
                    }
                    PromptKind::ServerRequest => match prompt.command.as_deref() {
                        Some("sudo") => NeedSummary::Sudo,
                        Some("secret") => NeedSummary::Secret,
                        Some("vault.code") => NeedSummary::VaultCode,
                        Some("vault.unlock_prompt") => NeedSummary::VaultUnlock,
                        method => NeedSummary::Question(method.unwrap_or_default().to_owned()),
                    },
                },
                choices: prompt.choices.clone(),
                execution_generation: Some(prompt.key.execution_generation),
                timeout_s: prompt.timeout_s,
            })
            .collect();
        needs.extend(masked.iter().map(|(request_id, summary)| SubscribedNeed {
            slot: NeedSlot::Masked(request_id.clone()),
            summary: summary.clone(),
            choices: Vec::new(),
            execution_generation: None,
            timeout_s: None,
        }));
        if let Some(card) = state.connection_card() {
            needs.push(SubscribedNeed {
                slot: NeedSlot::Connection(card.op_id.clone()),
                summary: NeedSummary::Connection,
                choices: Vec::new(),
                execution_generation: None,
                timeout_s: None,
            });
        }
        SubscribedView {
            turn,
            needs,
            activity: state.activity().map(str::to_string),
            cost_usd: reported_cost(state.usage()),
            model: state.usage().model.clone(),
            title: None,
        }
    }
}

/// The number that a session reports itself. Without a status a zero only means that Hermes has
/// no price.
fn reported_cost(usage: &Usage) -> Option<f64> {
    let usd = usage
        .cost_usd
        .filter(|usd| usd.is_finite() && *usd >= 0.0)?;
    let known = match usage.cost_status.as_deref().map(str::trim) {
        Some("actual" | "estimated") => true,
        None | Some("") => usd > 0.0,
        Some(_) => false,
    };
    known.then_some(usd)
}
