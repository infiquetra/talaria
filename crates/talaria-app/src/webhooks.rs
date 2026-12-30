//! Reading the webhooks of a profile, and changing one of them.

use hermes_client::messaging_api::{self, PlatformWire};
use hermes_client::rest::{RestClient, RestError};
use hermes_client::webhooks_api::{self, WebhookWire, WebhooksError};
use talaria_core::connectors::{
    Listener, Webhook, WebhookAction, WebhookAnswer, WebhookChange, WebhookList, WebhookOutcome,
};

use crate::cron::hide_secrets;

pub(crate) const NOT_CONNECTED: &str = "Talaria is not connected to Hermes.";
const NO_ROUTE: &str = "This Hermes can't show or change webhooks. A newer one can.";
const STRANGE_NAME: &str = "Hermes would take its name for the one of another webhook.";

pub async fn read(rest: &RestClient, profile: &str) -> Result<WebhookList, String> {
    let wire = webhooks_api::list(rest, profile).await.map_err(said)?;
    // Only the words above the list depend on it, so a failure is told there.
    let platforms = messaging_api::list_platforms(rest, profile).await;
    let part = platforms.ok().and_then(|reply| {
        let mut rows = reply.platforms.into_iter();
        rows.find(|row| row.id == "webhook")
    });
    Ok(WebhookList {
        is_on: wire.enabled,
        webhooks: wire.webhooks.into_iter().map(webhook).collect(),
        listener: part.and_then(listener),
    })
}

fn webhook(wire: WebhookWire) -> Webhook {
    Webhook {
        name: wire.name,
        url: wire.url,
        target: hide_secrets(&wire.deliver),
        is_on: wire.enabled,
        profile: wire.profile,
        made_at: wire.created_at,
        has_secret: wire.secret_set,
    }
}

fn listener(row: PlatformWire) -> Option<Listener> {
    Some(Listener {
        is_on: row.enabled?,
        state: row.state,
        served_at: row.ingress_url.filter(|address| !address.is_empty()),
        has_env_port: row
            .env_vars
            .iter()
            .any(|field| field.key == "WEBHOOK_PORT" && field.is_set),
    })
}

/// Change the webhook that was on the screen, if Hermes still has exactly this one, and read the
/// list again whatever it answers.
pub async fn change(rest: &RestClient, profile: &str, change: WebhookChange) -> WebhookAnswer {
    let list = match read(rest, profile).await {
        Ok(list) => list,
        Err(said) => {
            return WebhookAnswer {
                change,
                outcome: WebhookOutcome::NotSent(said.clone()),
                list: Err(said),
            };
        }
    };
    let shown = &change.webhook;
    let unsent = if !shown.is_addressable() {
        Some(WebhookOutcome::NotSent(STRANGE_NAME.to_owned()))
    } else {
        match list.find(&shown.name) {
            None => Some(WebhookOutcome::Gone),
            Some(now) if now != shown => Some(WebhookOutcome::Stale),
            Some(_) => None,
        }
    };
    if let Some(outcome) = unsent {
        return WebhookAnswer {
            change,
            outcome,
            list: Ok(list),
        };
    }
    let sent = match change.action {
        WebhookAction::Switch(on) => webhooks_api::switch(rest, profile, &shown.name, on).await,
        WebhookAction::Remove => webhooks_api::remove(rest, profile, &shown.name).await,
    };
    let outcome = match sent {
        Ok(()) => WebhookOutcome::Done,
        Err(error) => outcome(error),
    };
    WebhookAnswer {
        change,
        outcome,
        list: read(rest, profile).await,
    }
}

pub(crate) fn not_connected(change: WebhookChange) -> WebhookAnswer {
    WebhookAnswer {
        change,
        outcome: WebhookOutcome::NotSent(NOT_CONNECTED.to_owned()),
        list: Err(NOT_CONNECTED.to_owned()),
    }
}

fn outcome(error: WebhooksError) -> WebhookOutcome {
    match error {
        WebhooksError::NoSuchWebhook => WebhookOutcome::Gone,
        WebhooksError::Refused(status) => WebhookOutcome::Refused(status),
        WebhooksError::Rest(RestError::Server { status }) => WebhookOutcome::Unknown {
            status: Some(status),
        },
        WebhooksError::Rest(error)
            if error.outcome_unknown()
                || matches!(error, RestError::BadBody(_) | RestError::BodyTooLarge) =>
        {
            WebhookOutcome::Unknown { status: None }
        }
        error => WebhookOutcome::NotSent(said(error)),
    }
}

/// Without the words of Hermes: they could quote what it was asked to keep.
fn said(error: WebhooksError) -> String {
    match error {
        WebhooksError::NoRoute | WebhooksError::NoSuchWebhook => NO_ROUTE.to_owned(),
        WebhooksError::NoSuchProfile => "Hermes does not have this profile now.".to_owned(),
        WebhooksError::Refused(status) => {
            format!("Hermes refused to show the webhooks (error {status}).")
        }
        WebhooksError::Rest(error) => match error {
            RestError::Unauthorized => "Hermes did not accept the sign-in of Talaria.".to_owned(),
            RestError::Timeout { .. } => "Hermes did not answer in time.".to_owned(),
            RestError::Server { status } => format!("Hermes answered with error {status}."),
            RestError::BadBody(_) | RestError::BodyTooLarge => {
                "Hermes sent an answer that Talaria can't read.".to_owned()
            }
            _ => "Could not reach the web interface of Hermes. Is the gateway running?".to_owned(),
        },
    }
}
