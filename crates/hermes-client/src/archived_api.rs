//! The archived conversations of a profile. `session.list` leaves them out, so they are read from
//! the list of the dashboard.

use std::time::Duration;

use serde_json::Value;

use crate::cron_api::encode_component;
use crate::rest::{Method, RequestOpts, RestClient, RestError};

/// How many conversations one answer holds at most.
pub const PAGE: usize = 100;
pub(crate) const MAX_BODY: usize = 8 * 1024 * 1024;
pub(crate) const DEADLINE: Duration = Duration::from_secs(15);

pub(crate) fn path(offset: usize) -> String {
    format!("/api/sessions?archived=only&order=recent&limit={PAGE}&offset={offset}")
}

/// One page of the archived conversations, the newest first.
pub async fn archived_sessions(
    rest: &RestClient,
    profile: &str,
    offset: usize,
) -> Result<Value, RestError> {
    let path = format!("{}&profile={}", path(offset), encode_component(profile));
    let options = RequestOpts {
        deadline: Some(DEADLINE),
        ..RequestOpts::default()
    };
    rest.request(Method::Get, &path, None, options).await
}
