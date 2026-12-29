//! The search of `/resume` in the messages: the pause after the last key, the question to Hermes,
//! and the lines that it found. Neither the words nor the lines go into a log.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use hermes_client::remote::{self, RemoteError};
use hermes_client::rest::RestError;
use hermes_client::search_api::{self, LEFT_OUT, LIMIT};
use serde_json::Value;
use talaria_core::directory::words::{
    Answer, Found, FoundLine, Token, Who, WordsEffect, WordsInput,
};
use talaria_core::text::sanitize;

use super::*;
use crate::put_away::archived::Source;

/// So long after the last key the person has stopped typing.
const REST: Duration = Duration::from_millis(350);
/// Follows "Messages not searched: ".
const CANNOT: &str = "this Hermes gateway cannot do it";
const HIDDEN: &str = "[hidden: looked like a credential]";

/// The searches of this program. A newer one ends the questions of the one before.
#[derive(Clone, Default)]
pub(super) struct Searches(Arc<AtomicU64>);

impl Searches {
    fn begin(&self) -> u64 {
        self.0.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[inline(never)]
pub(super) fn spawn(executor: &Executor, state: &AppState, effect: WordsEffect) {
    let sender = executor.sender.clone();
    let send = move |input| {
        let input = PickerInput::Words(Box::new(input));
        let _ = sender.send(AppMessage::Picker(input));
    };
    let searches = executor.searches.clone();
    match effect {
        WordsEffect::Pause(token) => {
            let number = searches.begin();
            executor.spawn(async move {
                tokio::time::sleep(REST).await;
                if searches.now() == number {
                    send(WordsInput::Rested(token));
                }
            });
        }
        WordsEffect::Find {
            token,
            query,
            profiles,
        } => {
            let source = Source::of(state);
            let number = searches.now();
            executor.spawn(find(source, token, query, profiles, send, move || {
                searches.now() == number
            }));
        }
    }
}

/// Ask one profile after the other, so that a search is one question at a time for Hermes.
async fn find(
    source: Source,
    token: Token,
    query: String,
    profiles: Vec<String>,
    send: impl Fn(WordsInput),
    is_wanted: impl Fn() -> bool,
) {
    for profile in profiles {
        if !is_wanted() {
            return;
        }
        let result = ask(&source, &profile, &query).await;
        send(WordsInput::Answered {
            token,
            result: result.and_then(|answer| read(&profile, &query, &answer)),
            profile,
        });
    }
}

/// An error is a phrase.
async fn ask(source: &Source, profile: &str, query: &str) -> Result<Value, String> {
    match source {
        Source::Local(local) => {
            let gateway = local.discover().await.map_err(|error| error.to_string())?;
            let id = gateway
                .endpoint()
                .resolve_profile(profile)
                .map_err(|error| error.to_string())?;
            let rest = gateway.rest(id).map_err(|error| local_text(&error))?;
            search_api::search_sessions(&rest, profile, query)
                .await
                .map_err(|error| local_text(&error))
        }
        Source::Remote { config, store } => remote::search_sessions(config, store, profile, query)
            .await
            .map_err(|error| remote_text(&error)),
        Source::Unbound => Err("reconnect to the remote gateway first".into()),
    }
}

/// The conversations with the words in a message. A hit in a title or an id is not one: Hermes
/// sends the first prompt with it, and the list of titles has it already.
fn read(profile: &str, query: &str, answer: &Value) -> Result<Answer, String> {
    let rows = answer["results"].as_array().ok_or(CANNOT)?;
    let found = rows
        .iter()
        // An older gateway can answer without leaving them out.
        .filter(|row| {
            !row["source"]
                .as_str()
                .is_some_and(|it| LEFT_OUT.contains(&it))
        })
        .filter_map(|row| {
            let who = Who::of_role(row["role"].as_str()?);
            let snippet = row["snippet"].as_str().unwrap_or_default();
            Found::from_row(profile, row, line(who, snippet, query))
        })
        .collect();
    Ok(Answer {
        found,
        has_more: rows.len() >= LIMIT,
    })
}

fn line(who: Option<Who>, snippet: &str, query: &str) -> FoundLine {
    // Without its last line nobody knows where a key ends.
    let mut is_key = false;
    FoundLine::new(who, snippet, query, |text| {
        let hits = hermes_client::scan_for_secrets(text);
        is_key |= hits.iter().any(|hit| hit.rule == "private-key");
        (is_key || !hits.is_empty() || holds_secret_field(text)).then(|| HIDDEN.to_owned())
    })
}

/// Whether a field with the name of a secret has a text. The scan knows these in whole JSON only,
/// and Hermes cuts the arguments and the results of tools anywhere.
fn holds_secret_field(text: &str) -> bool {
    text.match_indices(':').any(|(at, _)| {
        let is_edge = |c: char| matches!(c, '"' | '\\');
        let before = text[..at].trim_end();
        let name = before.trim_end_matches(is_edge);
        let name = name.rsplit(is_edge).next().unwrap_or_default();
        let after = text[at + 1..].trim_start();
        let value = after.trim_start_matches(is_edge);
        before.ends_with('"')
            && value.len() < after.len()
            && !value.is_empty()
            && !after.trim_start_matches('\\').starts_with("\"\"")
            && !value.starts_with(hermes_client::REDACTED)
            && hermes_client::is_suspicious_key(name)
    })
}

fn local_text(error: &RestError) -> String {
    match error {
        RestError::NotFound { .. } => CANNOT.into(),
        RestError::Refused {
            detail: Some(detail),
            ..
        }
        | RestError::Forbidden { detail } => phrase(detail),
        error => phrase(&error.to_string()),
    }
}

fn remote_text(error: &RemoteError) -> String {
    match error {
        RemoteError::Http(404) => CANNOT.into(),
        error => phrase(&error.to_string()),
    }
}

fn phrase(text: &str) -> String {
    let text = crate::cron::hide_secrets(text.trim_end_matches('.'));
    sanitize(&text).into_owned()
}

#[cfg(test)]
mod tests;
