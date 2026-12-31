//! What Hermes learned: the dashboard routes over its skills and memories.
//!
//! The texts are the person's own. No type here shows one in its debug output, and the recording
//! of a request keeps the route alone.

use crate::rest::{Method, RequestOpts, RestClient, RestError};
use serde_json::{Value, json};
use std::fmt;

mod pending;
pub use pending::{PendingOperation, PendingWrite, ReviewReport, pending_memories, review_pending};

const GRAPH: &str = "/api/learning/graph";
const NODE: &str = "/api/learning/node";
/// The most characters of a memory that the list carries. A longer one is cut there.
pub const LIST_TEXT_CHARS: usize = 1_200;

/// The kind of one entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LearnedKind {
    Skill,
    /// An entry of `MEMORY.md`.
    Memory,
    /// An entry of `USER.md`.
    Profile,
}

/// One entry as the list has it.
#[derive(Clone, PartialEq, Eq)]
pub struct LearnedNode {
    pub id: String,
    pub kind: LearnedKind,
    pub label: String,
    /// Seconds since 1970. Hermes adds a second for each entry before a memory in its file.
    pub timestamp: Option<i64>,
    /// The start of a memory, up to [`LIST_TEXT_CHARS`] characters.
    pub body: Option<String>,
    /// What Hermes's curator noted about a skill. It is a flag, and no proof of who wrote it.
    pub created_by: Option<String>,
    pub pinned: bool,
}
impl fmt::Debug for LearnedNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LearnedNode")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// Why a request about learned entries gave no answer to work with. The sentences of Hermes can
/// name a skill or quote a text, so the debug output leaves them out.
#[derive(thiserror::Error)]
pub enum LearningError {
    /// This Hermes has no such route.
    #[error("Hermes has no route for learned entries")]
    NoRoute,
    /// Hermes does not serve this profile here.
    #[error("Hermes does not serve this profile")]
    Profile(String),
    /// The entry is not there any more.
    #[error("the entry is gone")]
    Gone(String),
    /// Hermes understood the change and did not make it.
    #[error("Hermes refused")]
    Refused(String),
    #[error(transparent)]
    Rest(#[from] RestError),
    #[error("invalid reply field: {0}")]
    BadReply(&'static str),
}
impl fmt::Debug for LearningError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRoute => f.write_str("NoRoute"),
            Self::Profile(_) => f.write_str("Profile(<redacted>)"),
            Self::Gone(_) => f.write_str("Gone(<redacted>)"),
            Self::Refused(_) => f.write_str("Refused(<redacted>)"),
            Self::Rest(error) => error.fmt(f),
            Self::BadReply(field) => f.debug_tuple("BadReply").field(field).finish(),
        }
    }
}
impl LearningError {
    /// Whether a change may have been made although no answer says so.
    #[must_use]
    pub fn outcome_unknown(&self) -> bool {
        match self {
            Self::Rest(error) => {
                error.outcome_unknown()
                    || matches!(
                        error,
                        RestError::Server { .. } | RestError::BadBody(_) | RestError::BodyTooLarge
                    )
            }
            Self::BadReply(_) => true,
            _ => false,
        }
    }
}

/// Every skill and memory that Hermes counts as learned, in its own order: skills first, then the
/// entries of `MEMORY.md` and of `USER.md` as they stand in the files.
pub async fn learned(rest: &RestClient, profile: &str) -> Result<Vec<LearnedNode>, LearningError> {
    let path = format!("{GRAPH}?profile={}", encode(profile));
    let reply = read(rest, &path, false).await?;
    parse_learned(&reply)
}

/// The whole text of one entry.
pub async fn learned_text(
    rest: &RestClient,
    profile: &str,
    id: &str,
) -> Result<String, LearningError> {
    let path = format!("{NODE}?id={}&profile={}", encode(id), encode(profile));
    let reply = read(rest, &path, true).await?;
    reply
        .get("content")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(LearningError::BadReply("content"))
}

/// Replace the text of one entry. It is sent once, exactly as given, and never repeated.
pub async fn replace_learned(
    rest: &RestClient,
    profile: &str,
    id: &str,
    text: &str,
) -> Result<String, LearningError> {
    let body = json!({"id": id, "content": text, "profile": profile});
    write(rest, Method::Put, profile, &body).await
}

/// Remove one entry: Hermes archives a skill, and deletes a memory. It is sent once.
pub async fn remove_learned(
    rest: &RestClient,
    profile: &str,
    id: &str,
) -> Result<String, LearningError> {
    let body = json!({"id": id, "profile": profile});
    write(rest, Method::Delete, profile, &body).await
}

/// The entries of a list reply.
pub fn parse_learned(reply: &Value) -> Result<Vec<LearnedNode>, LearningError> {
    let nodes = reply
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or(LearningError::BadReply("nodes"))?;
    let cards = reply.get("memory").and_then(Value::as_array);
    let mut memories = 0;
    let mut entries = Vec::with_capacity(nodes.len());
    for node in nodes {
        let id = text(node, "id").ok_or(LearningError::BadReply("nodes.id"))?;
        let kind = match text(node, "kind").as_deref() {
            Some("skill") => LearnedKind::Skill,
            Some("memory") => match text(node, "memorySource").as_deref() {
                Some("profile") => LearnedKind::Profile,
                _ => LearnedKind::Memory,
            },
            // A kind that this version does not know has no page here.
            Some(_) => continue,
            None => return Err(LearningError::BadReply("nodes.kind")),
        };
        // The cards of the memories stand beside the nodes, in the same order.
        let body = (kind != LearnedKind::Skill)
            .then(|| {
                let card = cards.and_then(|cards| cards.get(memories));
                memories += 1;
                card.filter(|card| {
                    text(card, "fingerprint").is_none_or(|print| id.ends_with(&print))
                })
                .and_then(|card| text(card, "body"))
            })
            .flatten();
        entries.push(LearnedNode {
            label: text(node, "label").unwrap_or_else(|| id.clone()),
            timestamp: node.get("timestamp").and_then(Value::as_i64),
            created_by: (kind == LearnedKind::Skill)
                .then(|| text(node, "createdBy"))
                .flatten()
                .filter(|by| !by.trim().is_empty()),
            pinned: node.get("pinned").and_then(Value::as_bool) == Some(true),
            id,
            kind,
            body,
        });
    }
    Ok(entries)
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn encode(text: &str) -> String {
    crate::providers_api::percent_encode(text)
}

async fn read(rest: &RestClient, path: &str, one: bool) -> Result<Value, LearningError> {
    let (status, bytes, ticket) = rest
        .exchange(Method::Get, path, None, RequestOpts::default())
        .await?;
    let ticket = ticket.as_ref().map(crate::ticket::Ticket::expose);
    match status {
        200..=299 => serde_json::from_slice(&bytes).map_err(|_| LearningError::BadReply("reply")),
        _ => Err(refusal(status, &bytes, ticket, one)),
    }
}

async fn write(
    rest: &RestClient,
    method: Method,
    profile: &str,
    body: &Value,
) -> Result<String, LearningError> {
    let path = format!("{NODE}?profile={}", encode(profile));
    let body = serde_json::to_vec(body).map_err(|_| LearningError::BadReply("request"))?;
    let (status, bytes, ticket) = rest.exchange_once(method, &path, Some(body)).await?;
    let ticket = ticket.as_ref().map(crate::ticket::Ticket::expose);
    if !(200..=299).contains(&status) {
        return Err(refusal(status, &bytes, ticket, true));
    }
    let reply: Value =
        serde_json::from_slice(&bytes).map_err(|_| LearningError::BadReply("reply"))?;
    if reply.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(LearningError::BadReply("ok"));
    }
    Ok(text(&reply, "message").unwrap_or_default())
}

/// What a status other than success means. `one` is true for a route about one entry, where a
/// 404 with a sentence of its own says that this entry is gone.
fn refusal(status: u16, bytes: &[u8], ticket: Option<&str>, one: bool) -> LearningError {
    let detail = serde_json::from_slice::<Value>(bytes)
        .ok()
        .and_then(|reply| text(&reply, "detail"))
        .map(|detail| match ticket {
            Some(ticket) => detail.replace(ticket, "<redacted>"),
            None => detail,
        });
    let sentence = detail.clone().unwrap_or_default();
    match status {
        401 => RestError::Unauthorized.into(),
        403 => LearningError::Profile(sentence),
        405 => LearningError::NoRoute,
        404 if sentence.starts_with("Profile '") => LearningError::Profile(sentence),
        404 if one && !missing_route(&sentence) => LearningError::Gone(sentence),
        404 => LearningError::NoRoute,
        400 if !sentence.is_empty() => LearningError::Refused(sentence),
        400..=499 => RestError::Refused { status, detail }.into(),
        500..=599 => RestError::Server { status }.into(),
        _ => RestError::BadBody("unexpected HTTP status".into()).into(),
    }
}

/// A gateway answers a path that it does not have with one of these, and never about an entry.
fn missing_route(sentence: &str) -> bool {
    sentence.is_empty() || sentence == "Not Found" || sentence.starts_with("No such API endpoint")
}
