//! The archived conversations of a profile. No answer of `session.list` has them, so they are
//! read from the list of the dashboard, here or on the remote gateway.

use hermes_client::archived_api::{self, PAGE};
use hermes_client::remote::{self, RemoteConfig, RemoteError, TokenStore};
use hermes_client::rest::RestError;
use serde_json::Value;
use talaria_core::directory::rows::DirectoryRow;
use talaria_core::put_away::Numbers;
use talaria_core::text::sanitize;

use crate::app::AppState;
use crate::connection::HostTarget;
use crate::local_hermes::LocalHermes;

/// The most that are read. A person looks for one by its title.
const MOST: usize = 1_000;
const TOO_OLD: &str = "this Hermes gateway has no list of archived conversations";

pub(crate) enum Source {
    Local(LocalHermes),
    Remote {
        config: RemoteConfig,
        store: TokenStore,
    },
    /// The remote gateway that the person chose has no sign-in yet.
    Unbound,
}

impl Source {
    /// The gateway of this program.
    pub(crate) fn of(state: &AppState) -> Self {
        match &state.host_target {
            HostTarget::Local => Self::Local(state.local_hermes()),
            HostTarget::Remote { config, store } => Self::Remote {
                config: config.clone(),
                store: store.as_ref().clone(),
            },
            HostTarget::UnboundRemote => Self::Unbound,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Archived {
    pub(crate) rows: Vec<(DirectoryRow, Numbers)>,
    /// How many rows could not be read.
    pub(crate) skipped: usize,
    pub(crate) has_more: bool,
}

impl Archived {
    /// Add one page. True when another one follows.
    fn add(&mut self, profile: &str, answer: &Value) -> Result<bool, String> {
        let rows = answer["sessions"].as_array().ok_or(TOO_OLD)?;
        for row in rows {
            // A gateway that does not know the filter answers with every conversation.
            if row["archived"].as_bool() != Some(true) {
                return Err(TOO_OLD.into());
            }
            match DirectoryRow::from_archived_row(profile, row) {
                Some(row) => self.rows.push(row),
                None => self.skipped += 1,
            }
        }
        self.has_more = match answer["total"].as_u64() {
            Some(total) => ((self.rows.len() + self.skipped) as u64) < total && !rows.is_empty(),
            None => rows.len() >= PAGE,
        };
        Ok(self.has_more)
    }
}

/// The archived conversations of one profile, the newest first. An error is a phrase.
pub(crate) async fn list(source: &Source, profile: &str) -> Result<Archived, String> {
    let mut archived = Archived::default();
    let local = match source {
        Source::Local(local) => {
            let gateway = local.discover().await.map_err(|error| error.to_string())?;
            let id = gateway
                .endpoint()
                .resolve_profile(profile)
                .map_err(|error| error.to_string())?;
            Some(gateway.rest(id).map_err(|error| local_text(&error))?)
        }
        Source::Remote { .. } => None,
        Source::Unbound => return Err("reconnect to the remote gateway first".into()),
    };
    for offset in (0..MOST).step_by(PAGE) {
        let answer = match (source, &local) {
            (Source::Remote { config, store }, _) => {
                remote::archived_sessions(config, store, profile, offset)
                    .await
                    .map_err(|error| remote_text(&error))?
            }
            (_, Some(rest)) => archived_api::archived_sessions(rest, profile, offset)
                .await
                .map_err(|error| local_text(&error))?,
            _ => return Ok(archived),
        };
        if !archived.add(profile, &answer)? {
            break;
        }
    }
    Ok(archived)
}

fn local_text(error: &RestError) -> String {
    match error {
        RestError::NotFound { .. } => TOO_OLD.into(),
        RestError::Refused {
            detail: Some(detail),
            ..
        }
        | RestError::Forbidden { detail } => sanitize(detail).into_owned(),
        error => error.to_string(),
    }
}

fn remote_text(error: &RemoteError) -> String {
    match error {
        RemoteError::Http(404) => TOO_OLD.into(),
        error => sanitize(error.to_string().trim_end_matches('.')).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Archived, TOO_OLD};

    /// One row of stock Hermes v1.1.1, without the fields that nothing here reads.
    fn row(id: &str) -> Value {
        json!({
            "id": id, "runtime_revision": 2, "runtime_generation": 1, "source": "local",
            "created_source": "tui", "model": "fake", "started_at": 1_798_502_428.7,
            "ended_at": 1_798_502_430.5, "end_reason": "user_exit", "message_count": 2,
            "cwd": "/work/parser", "git_branch": null, "title": "Fix the parser",
            "last_active": 1_798_502_429.1, "preview": "hello", "archived": true, "pinned": false,
            "profile": "default",
        })
    }

    #[test]
    fn a_row_keeps_the_numbers_that_its_way_back_needs() {
        let mut archived = Archived::default();
        let answer = json!({"sessions": [row("one")], "total": 1, "limit": 100, "offset": 0});
        assert_eq!(archived.add("default", &answer), Ok(false));
        let (row, numbers) = &archived.rows[0];
        assert_eq!((numbers.revision, numbers.generation), (2, 1));
        assert_eq!(row.title, "Fix the parser");
        assert_eq!(row.key.session_id, "one");
        assert_eq!(row.source.as_deref(), Some("tui"));
        assert_eq!(row.activity(), Some(1_798_502_429.1));
    }

    #[test]
    fn pages_follow_until_the_total_is_there() {
        let mut archived = Archived::default();
        let page = |id: &str| json!({"sessions": [row(id)], "total": 2});
        assert_eq!(archived.add("default", &page("one")), Ok(true));
        assert_eq!(archived.add("default", &page("two")), Ok(false));
        assert_eq!(archived.rows.len(), 2);
    }

    #[test]
    fn a_row_without_its_numbers_is_counted_and_left_out() {
        let mut archived = Archived::default();
        let mut bare = row("one");
        bare["runtime_revision"] = Value::Null;
        let answer = json!({"sessions": [bare], "total": 1});
        assert_eq!(archived.add("default", &answer), Ok(false));
        assert_eq!((archived.rows.len(), archived.skipped), (0, 1));
    }

    #[test]
    fn a_gateway_that_does_not_know_the_filter_is_too_old() {
        let mut open = row("one");
        open["archived"] = json!(false);
        let answer = json!({"sessions": [open], "total": 1});
        assert_eq!(
            Archived::default().add("default", &answer),
            Err(TOO_OLD.into())
        );
    }
}
