//! Dashboard routes for the webhooks of a profile: list, switch, remove.
//!
//! Hermes keeps a secret with each webhook. Nothing of an answer is kept or told but the fields
//! named here, and the words of a refusal are only compared with the ones that are known.

use std::fmt;

use serde_json::{Value, json};

use crate::cron_api::encode_component;
use crate::rest::{Method, RequestOpts, RestClient, RestError};

const WEBHOOKS: &str = "/api/webhooks";

/// One webhook as Hermes lists it, without its description, its prompt and all else that a
/// person can have written a key into.
#[derive(Clone, PartialEq, Eq)]
pub struct WebhookWire {
    pub name: String,
    pub url: String,
    pub deliver: String,
    pub enabled: Option<bool>,
    /// Hermes keeps it, and does not tell it before a later version.
    pub profile: Option<String>,
    pub created_at: Option<String>,
    pub secret_set: Option<bool>,
}

impl fmt::Debug for WebhookWire {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebhookWire")
            .field("enabled", &self.enabled)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebhooksWire {
    /// Whether config.yaml switches the webhook part on.
    pub enabled: Option<bool>,
    pub webhooks: Vec<WebhookWire>,
}

/// Why a request about webhooks failed, without a word of the answer.
#[derive(Debug)]
pub enum WebhooksError {
    /// This gateway does not have the route.
    NoRoute,
    NoSuchWebhook,
    NoSuchProfile,
    Refused(u16),
    Rest(RestError),
}

pub async fn list(rest: &RestClient, profile: &str) -> Result<WebhooksWire, WebhooksError> {
    let (status, bytes, _) = rest
        .exchange(
            Method::Get,
            &path("", profile),
            None,
            RequestOpts::default(),
        )
        .await
        .map_err(WebhooksError::Rest)?;
    checked(status, &bytes)?;
    parse(&bytes).ok_or_else(|| {
        WebhooksError::Rest(RestError::BadBody("invalid list of webhooks".to_owned()))
    })
}

/// Switch one webhook. The request goes out once.
pub async fn switch(
    rest: &RestClient,
    profile: &str,
    name: &str,
    enabled: bool,
) -> Result<(), WebhooksError> {
    let path = path(&format!("/{}/enabled", encode_component(name)), profile);
    let body = json!({"enabled": enabled}).to_string().into_bytes();
    change(rest, Method::Put, &path, Some(body)).await
}

/// Remove one webhook. The request goes out once.
pub async fn remove(rest: &RestClient, profile: &str, name: &str) -> Result<(), WebhooksError> {
    let path = path(&format!("/{}", encode_component(name)), profile);
    change(rest, Method::Delete, &path, None).await
}

fn path(rest: &str, profile: &str) -> String {
    format!("{WEBHOOKS}{rest}?profile={}", encode_component(profile))
}

async fn change(
    rest: &RestClient,
    method: Method,
    path: &str,
    body: Option<Vec<u8>>,
) -> Result<(), WebhooksError> {
    let (status, bytes, _) = rest
        .exchange_once(method, path, body)
        .await
        .map_err(WebhooksError::Rest)?;
    checked(status, &bytes)
}

/// An entry that somebody wrote by hand can have anything in its fields.
fn parse(bytes: &[u8]) -> Option<WebhooksWire> {
    let reply: Value = serde_json::from_slice(bytes).ok()?;
    let rows = reply.get("subscriptions")?.as_array()?.iter();
    let webhooks = rows.map(|row| {
        let text = |key: &str| row.get(key).and_then(Value::as_str).map(str::to_owned);
        let flag = |key: &str| row.get(key).and_then(Value::as_bool);
        Some(WebhookWire {
            name: text("name")?,
            url: text("url").unwrap_or_default(),
            deliver: text("deliver").unwrap_or_default(),
            enabled: flag("enabled"),
            profile: text("profile").filter(|profile| !profile.is_empty()),
            created_at: text("created_at"),
            secret_set: flag("secret_set"),
        })
    });
    Some(WebhooksWire {
        enabled: reply.get("enabled").and_then(Value::as_bool),
        webhooks: webhooks.collect::<Option<_>>()?,
    })
}

fn checked(status: u16, bytes: &[u8]) -> Result<(), WebhooksError> {
    if (200..=299).contains(&status) {
        return Ok(());
    }
    let reply: Value = serde_json::from_slice(bytes).unwrap_or_default();
    let detail = reply.get("detail").and_then(Value::as_str);
    let starts = |known: &str| detail.is_some_and(|detail| detail.starts_with(known));
    Err(match status {
        401 => WebhooksError::Rest(RestError::Unauthorized),
        404 if starts("No subscription named") => WebhooksError::NoSuchWebhook,
        404 if starts("Profile ") => WebhooksError::NoSuchProfile,
        404 | 405 => WebhooksError::NoRoute,
        300..=499 => WebhooksError::Refused(status),
        _ => WebhooksError::Rest(RestError::Server { status }),
    })
}
