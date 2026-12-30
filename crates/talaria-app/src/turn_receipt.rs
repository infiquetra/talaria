//! Asks Hermes once what a finished turn cost, for the person's own status command.
//!
//! After a reconnect it also asks what became of prompts whose end is not known.
//!
//! Nothing waits for the answer. A refusal, a gateway that does not know the call and one that
//! never answers all mean that the cost stays unknown, and none of them is told or tried again.

use std::time::Duration;

use hermes_client::rpc::CallError;
use hermes_client::{CallOptions, Client};
use talaria_core::queue::taken::{Verdict, verdict};
use talaria_core::session::{SessionState, TurnReceipt};

use crate::app::{AppEffect, AppMessage};

/// How long an answer can still be about a turn a person looks at.
const LIMIT: Duration = Duration::from_secs(30);

/// The request for the turn of `session` that has just ended, once for each turn.
pub(crate) fn request(session_id: &str, session: &mut SessionState) -> Option<AppEffect> {
    let admission_id = session.turn_costs_mut().take_request()?;
    Some(AppEffect::TurnReceipt {
        session_id: session_id.to_owned(),
        admission_id,
    })
}

/// Ask, and keep of the answer the figures alone: a receipt also repeats the turn's messages.
pub(crate) async fn ask(
    client: Option<Client>,
    session_id: String,
    admission_id: String,
) -> AppMessage {
    let mut receipt = None;
    if let Some(client) = client {
        let params = crate::headless::wire::receipt_params(&session_id, &admission_id);
        let limit = CallOptions {
            timeout: Some(LIMIT),
        };
        receipt = client
            .call_raw("prompt.receipt", params, limit)
            .await
            .ok()
            .and_then(|answer| TurnReceipt::read(&answer, &session_id, &admission_id));
    }
    AppMessage::TurnReceipt {
        session_id,
        admission_id,
        receipt,
    }
}

/// Ask for the receipts of prompts that Hermes took, one after the other. Without an answer the
/// others are not asked for either. A prompt without an answer is asked about on the next connection.
pub(crate) async fn ask_about_prompts(
    client: Option<Client>,
    session_id: String,
    admission_ids: Vec<String>,
) -> AppMessage {
    let mut answers = Vec::new();
    if let Some(client) = client {
        for admission_id in admission_ids {
            let params = crate::headless::wire::receipt_params(&session_id, &admission_id);
            let limit = CallOptions {
                timeout: Some(LIMIT),
            };
            let said = match client.call_raw("prompt.receipt", params, limit).await {
                Ok(receipt) => verdict(&receipt, &session_id, &admission_id),
                // An older Hermes does not know the call.
                Err(CallError::Rpc(error))
                    if error.code == -32601 || error.reason.as_deref() == Some("not_found") =>
                {
                    Verdict::Over
                }
                Err(CallError::Rpc(_)) => continue,
                Err(_) => break,
            };
            answers.push((admission_id, said));
        }
    }
    AppMessage::PromptReceipts { answers }
}
