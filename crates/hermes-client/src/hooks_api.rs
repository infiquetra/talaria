//! Dashboard routes for the shell hooks of a profile: list, add, remove.
//!
//! A command can hold a key, so neither a request nor an answer is logged or formatted here.

use std::fmt;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::Ticket;
use crate::cron_api::encode_component;
use crate::rest::{Method, RequestOpts, RestClient, RestError};

const HOOKS: &str = "/api/ops/hooks";
/// How much of Hermes's own sentence is kept.
const REFUSAL_CHARS: usize = 2000;

/// One hook as Hermes lists it.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct HookWire {
    pub event: String,
    #[serde(default)]
    pub matcher: Option<String>,
    pub command: String,
    pub timeout: u64,
    #[serde(default)]
    pub allowed: bool,
    #[serde(default)]
    pub approved_at: Option<String>,
    #[serde(default)]
    pub executable: bool,
}

impl fmt::Debug for HookWire {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HookWire")
            .field("event", &self.event)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct HooksWire {
    pub hooks: Vec<HookWire>,
    #[serde(default)]
    pub valid_events: Vec<String>,
}

/// A hook to add. Hermes allows it when `approve` is left out, so there is no way to leave it out.
#[derive(Clone, Copy)]
pub struct NewHook<'a> {
    pub event: &'a str,
    pub command: &'a str,
    pub matcher: Option<&'a str>,
    pub timeout: u32,
    pub approve: bool,
}

/// Why a request about hooks failed.
#[derive(Debug)]
pub enum HooksError {
    /// This gateway does not have the route.
    NoRoute,
    /// Hermes found no hook to remove. It has taken the permission of the command back.
    NoSuchHook,
    /// Hermes refused the request, in its own words.
    Refused(String),
    Rest(RestError),
}

pub async fn list(rest: &RestClient, profile: &str) -> Result<HooksWire, HooksError> {
    let (status, bytes, ticket) = rest
        .exchange(Method::Get, &path(profile), None, RequestOpts::default())
        .await
        .map_err(HooksError::Rest)?;
    let bytes = checked(status, bytes, ticket.as_ref())?;
    serde_json::from_slice(&bytes)
        .map_err(|_| HooksError::Rest(RestError::BadBody("invalid list of hooks".into())))
}

/// Add a hook. A second request would add it twice, so nothing is sent again.
pub async fn add(rest: &RestClient, profile: &str, hook: NewHook<'_>) -> Result<(), HooksError> {
    let mut body = json!({
        "event": hook.event,
        "command": hook.command,
        "timeout": hook.timeout,
        "approve": hook.approve,
    });
    if let Some(matcher) = hook.matcher {
        body["matcher"] = json!(matcher);
    }
    change(rest, Method::Post, profile, &body).await
}

/// Remove every hook with this command at this event, and the permission of the command at all
/// events.
pub async fn remove(
    rest: &RestClient,
    profile: &str,
    event: &str,
    command: &str,
) -> Result<(), HooksError> {
    let body = json!({"event": event, "command": command});
    change(rest, Method::Delete, profile, &body).await
}

fn path(profile: &str) -> String {
    format!("{HOOKS}?profile={}", encode_component(profile))
}

async fn change(
    rest: &RestClient,
    method: Method,
    profile: &str,
    body: &Value,
) -> Result<(), HooksError> {
    let body = serde_json::to_vec(body)
        .map_err(|_| HooksError::Rest(RestError::BadBody("invalid request JSON".into())))?;
    let (status, bytes, ticket) = rest
        .exchange_once(method, &path(profile), Some(body))
        .await
        .map_err(HooksError::Rest)?;
    checked(status, bytes, ticket.as_ref()).map(|_| ())
}

fn checked(status: u16, bytes: Vec<u8>, ticket: Option<&Ticket>) -> Result<Vec<u8>, HooksError> {
    if (200..=299).contains(&status) {
        return Ok(bytes);
    }
    let detail = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|reply| Some(reply.get("detail")?.as_str()?.to_owned()))
        .map(|text| match ticket.map(Ticket::expose) {
            Some(ticket) => text.replace(ticket, "<redacted>"),
            None => text,
        })
        .map(|text| text.chars().take(REFUSAL_CHARS).collect::<String>())
        .unwrap_or_default();
    Err(match status {
        401 => HooksError::Rest(RestError::Unauthorized),
        404 if detail == "No matching hook found" => HooksError::NoSuchHook,
        404 if detail.starts_with("Profile ") => HooksError::Refused(detail),
        404 | 405 => HooksError::NoRoute,
        400..=499 => HooksError::Refused(detail),
        _ => HooksError::Rest(RestError::Server { status }),
    })
}

/// Whether Hermes allows every hook by its settings. Nothing when the answer does not say.
pub async fn accepts_all(rest: &RestClient, profile: &str) -> Result<Option<bool>, RestError> {
    let path = format!("/api/config?profile={}", encode_component(profile));
    let config = rest
        .request(Method::Get, &path, None, RequestOpts::default())
        .await?;
    // As Hermes reads it: a missing one is no, and some words are a yes.
    Ok(config
        .as_object()
        .map(|config| match config.get("hooks_auto_accept") {
            Some(Value::Bool(held)) => *held,
            Some(Value::String(word)) => {
                let word = word.trim().to_lowercase();
                matches!(word.as_str(), "1" | "true" | "yes" | "on")
            }
            _ => false,
        }))
}
