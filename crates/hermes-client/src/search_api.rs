//! The search of the dashboard: conversations with these words in their messages, titles or ids.

use std::time::Duration;

use serde_json::Value;

use crate::cron_api::encode_component;
use crate::rest::{Method, RequestOpts, RestClient, RestError};

/// How many conversations Hermes gives at most.
pub const LIMIT: usize = 100;
/// Conversations that no list of sessions has: the runs of jobs and of other agents, single
/// questions, what programs asked, and what only a repair left behind. Hermes leaves them out before it counts to the limit.
pub const LEFT_OUT: [&str; 16] = [
    "cron",
    "subagent",
    "tool",
    "oneshot",
    "kanban",
    "api_server",
    "acp",
    "a2a",
    "bot_room",
    "bot_peer_dm",
    "curator",
    "batch",
    "webui",
    "recovered",
    "import",
    "unknown",
];
pub(crate) const MAX_BODY: usize = 8 * 1024 * 1024;
/// Hermes reads through every message of a profile when its index does not know the words.
pub(crate) const DEADLINE: Duration = Duration::from_secs(30);

pub(crate) fn path(words: &str) -> String {
    format!(
        "/api/sessions/search?q={}&limit={LIMIT}&exclude_sources={}",
        encode_component(words),
        LEFT_OUT.join(","),
    )
}

/// The conversations of a profile that Hermes finds, the best first.
pub async fn search_sessions(
    rest: &RestClient,
    profile: &str,
    words: &str,
) -> Result<Value, RestError> {
    let path = format!("{}&profile={}", path(words), encode_component(profile));
    let options = RequestOpts {
        deadline: Some(DEADLINE),
        ..RequestOpts::default()
    };
    rest.request(Method::Get, &path, None, options).await
}
