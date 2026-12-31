//! Profile-scoped memory review. These dashboard routes are independent of the gateway contract.

use super::{LearningError, Method, RestClient, encode, read, refusal};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;

const PENDING: &str = "/api/memory/pending";

/// A single proposed write may contain a batch of operations. Keep the text out of debug output.
#[derive(Deserialize)]
pub struct PendingWrite {
    pub id: String,
    pub summary: String,
    pub stale: bool,
    pub unpinned: bool,
    pub operations: Vec<PendingOperation>,
}

#[derive(Deserialize)]
pub struct PendingOperation {
    pub target: String,
    pub action: String,
    pub before: Option<String>,
    pub after: Option<String>,
    pub stale: bool,
    pub pinned: bool,
}

#[derive(Deserialize)]
struct Queue {
    items: Vec<PendingWrite>,
}

pub async fn pending_memories(
    rest: &RestClient,
    profile: &str,
) -> Result<Vec<PendingWrite>, LearningError> {
    let path = format!("{PENDING}?profile={}", encode(profile));
    let reply = read(rest, &path, false).await?;
    let queue: Queue =
        serde_json::from_value(reply).map_err(|_| LearningError::BadReply("items"))?;
    validate_ids(queue.items.iter().map(|item| item.id.as_str()))?;
    Ok(queue.items)
}

// The path segment "all" has a special meaning even when it comes from a list reply.
fn validate_ids<'a>(ids: impl Iterator<Item = &'a str>) -> Result<(), LearningError> {
    let mut seen = HashSet::new();
    for id in ids {
        if id.len() != 8
            || !id
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            || !seen.insert(id)
        {
            return Err(LearningError::BadReply("pending id"));
        }
    }
    Ok(())
}

/// Counts only. Errors and warnings can quote a private entry.
#[derive(Debug)]
pub struct ReviewReport {
    pub done: usize,
    pub failed: usize,
    pub gone: usize,
    pub warned: bool,
}

/// A named write, or all the writes in the list the person confirmed, sent once.
pub async fn review_pending(
    rest: &RestClient,
    profile: &str,
    ids: &[String],
    all: bool,
    approve: bool,
) -> Result<ReviewReport, LearningError> {
    validate_ids(ids.iter().map(String::as_str))?;
    let (target, body) = match ids {
        [] => return Err(LearningError::BadReply("pending selection")),
        _ if all => {
            // Without this body Hermes would also act on writes that arrived during review.
            let body = serde_json::to_vec(&json!({"ids":ids}))
                .map_err(|_| LearningError::BadReply("ids"))?;
            ("all", Some(body))
        }
        [id] => (id.as_str(), None),
        _ => return Err(LearningError::BadReply("pending selection")),
    };
    let action = if approve { "approve" } else { "discard" };
    let path = format!("{PENDING}/{target}/{action}?profile={}", encode(profile));
    let (status, bytes, ticket) = rest.exchange_once(Method::Post, &path, body).await?;
    if !(200..=299).contains(&status) {
        let ticket = ticket.as_ref().map(crate::ticket::Ticket::expose);
        return Err(refusal(status, &bytes, ticket, !all));
    }
    #[derive(Deserialize)]
    struct Reply {
        ok: bool,
        applied: Option<usize>,
        discarded: Option<usize>,
        failed: Vec<Failure>,
        #[serde(default)]
        warnings: Vec<String>,
    }
    #[derive(Deserialize)]
    struct Failure {
        id: String,
    }
    let reply: Reply =
        serde_json::from_slice(&bytes).map_err(|_| LearningError::BadReply("review"))?;
    let done = if approve {
        reply.applied
    } else {
        reply.discarded
    }
    .ok_or(LearningError::BadReply("review count"))?;
    let failed = reply.failed.len();
    validate_ids(reply.failed.iter().map(|item| item.id.as_str()))?;
    if reply.ok != (failed == 0) || reply.failed.iter().any(|item| !ids.contains(&item.id)) {
        return Err(LearningError::BadReply("failed"));
    }
    // Hermes skips a missing id in a bulk request. Its remaining count also includes late arrivals.
    let gone = ids
        .len()
        .checked_sub(failed)
        .and_then(|n| n.checked_sub(done))
        .filter(|gone| all || *gone == 0)
        .ok_or(LearningError::BadReply("review count"))?;
    Ok(ReviewReport {
        done,
        failed,
        gone,
        warned: !reply.warnings.is_empty(),
    })
}
