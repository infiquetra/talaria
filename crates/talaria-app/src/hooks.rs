//! Reading the shell hooks of a profile, and changing them.

use hermes_client::hooks_api::{self, HooksError, NewHook};
use hermes_client::rest::{RestClient, RestError};
use talaria_core::hooks::{Answer, Basis, Change, Command, Hook, HookList, Outcome, visible};

use crate::cron::hide_secrets;
use crate::local_hermes::LocalHermes;

const NO_ROUTE: &str = "This Hermes can't show or change shell hooks. A newer one can.";
const NO_WEB: &str = "Could not reach the web interface of Hermes. Is the gateway running?";

/// The way to the hooks of one profile.
pub async fn connect(local: &LocalHermes, profile: &str) -> Result<RestClient, String> {
    let gateway = local.discover().await.map_err(|_| NO_WEB.to_owned())?;
    let profile = gateway
        .endpoint()
        .resolve_profile(profile)
        .map_err(|_| "Hermes does not serve this profile now.".to_owned())?;
    gateway.rest(profile).map_err(|_| NO_WEB.to_owned())
}

pub async fn read(rest: &RestClient, profile: &str) -> Result<HookList, String> {
    let wire = hooks_api::list(rest, profile).await.map_err(said)?;
    // Only a word above the list depends on it, so a failure is told there.
    let accepts_all = hooks_api::accepts_all(rest, profile).await.ok().flatten();
    let hooks = wire.hooks.into_iter().map(|hook| Hook {
        summary: Command::new(&visible(&summary(&hook.command)).text),
        command: Command::new(&hook.command),
        event: hook.event,
        matcher: hook.matcher.filter(|matcher| !matcher.is_empty()),
        timeout: hook.timeout,
        is_allowed: hook.allowed,
        has_file: hook.executable,
    });
    Ok(HookList {
        hooks: hooks.collect(),
        events: wire.valid_events,
        accepts_all,
    })
}

/// A command for the list. One that seems to hold a key is told by the name of its program alone.
fn summary(command: &str) -> String {
    let shown = hide_secrets(command);
    if shown == command {
        return shown;
    }
    let program = command.split_whitespace().next().unwrap_or_default();
    // A value can stand before the program, as in `KEY=… program`.
    if program.contains('=') || hide_secrets(program) != program {
        return shown;
    }
    format!("{program} [the rest is hidden: it looks like a key]")
}

/// Do what a question was about, if the list is still the one that it told of, and read the list
/// again whatever Hermes answers.
pub async fn change(rest: &RestClient, profile: &str, change: &Change, basis: &Basis) -> Answer {
    let list = match read(rest, profile).await {
        Ok(list) => list,
        Err(said) => {
            return Answer {
                outcome: Outcome::NotSent(said.clone()),
                list: Err(said),
            };
        }
    };
    if Basis::of(&change.ask(), &list) != *basis {
        return Answer {
            outcome: Outcome::Stale,
            list: Ok(list),
        };
    }
    let sent = match change {
        Change::Add { request, approve } => {
            let hook = NewHook {
                event: &request.event,
                command: request.command.text(),
                matcher: request.matcher.as_deref(),
                timeout: request.timeout,
                approve: *approve,
            };
            hooks_api::add(rest, profile, hook).await
        }
        Change::Remove { event, command } => {
            hooks_api::remove(rest, profile, event, command.text()).await
        }
    };
    let outcome = match sent {
        Ok(()) => Outcome::Done,
        Err(error) => outcome(error),
    };
    Answer {
        outcome,
        list: read(rest, profile).await,
    }
}

fn outcome(error: HooksError) -> Outcome {
    match error {
        HooksError::NoSuchHook => Outcome::NotFound,
        HooksError::Refused(said) => Outcome::Refused(said),
        HooksError::NoRoute => Outcome::NotSent(NO_ROUTE.to_owned()),
        HooksError::Rest(RestError::Server { status }) => Outcome::Unknown {
            status: Some(status),
        },
        HooksError::Rest(error) if was_sent(&error) => Outcome::Unknown { status: None },
        HooksError::Rest(error) => Outcome::NotSent(said(HooksError::Rest(error))),
    }
}

/// Whether Hermes may have acted on it.
fn was_sent(error: &RestError) -> bool {
    error.outcome_unknown() || matches!(error, RestError::BadBody(_) | RestError::BodyTooLarge)
}

fn said(error: HooksError) -> String {
    match error {
        HooksError::NoRoute | HooksError::NoSuchHook => NO_ROUTE.to_owned(),
        HooksError::Refused(said) if said.is_empty() => "Hermes refused to show them.".to_owned(),
        HooksError::Refused(said) => format!("Hermes said: {}", visible(&said).text),
        HooksError::Rest(error) => match error {
            RestError::Unauthorized => "Hermes did not accept the sign-in of Talaria.".to_owned(),
            RestError::Timeout { .. } => "Hermes did not answer in time.".to_owned(),
            RestError::Server { status } => format!("Hermes answered with error {status}."),
            RestError::BadBody(_) | RestError::BodyTooLarge => {
                "Hermes sent an answer that Talaria can't read.".to_owned()
            }
            _ => NO_WEB.to_owned(),
        },
    }
}
