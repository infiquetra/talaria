//! What the sessions of a profile have cost. `session.list` leaves it out, so it is read from the
//! list of the dashboard.

use std::time::Duration;

use serde_json::Value;

use crate::cron_api::encode_component;
use crate::rest::{Method, RequestOpts, RestClient, RestError};

/// The most that Hermes gives in one answer.
const NEWEST: usize = 100;
const DEADLINE: Duration = Duration::from_secs(15);

/// The sessions of a profile that were active last, with their costs. One request.
pub async fn session_costs(rest: &RestClient, profile: &str) -> Result<Value, RestError> {
    let path = format!(
        "/api/sessions?order=recent&limit={NEWEST}&profile={}",
        encode_component(profile)
    );
    let options = RequestOpts {
        deadline: Some(DEADLINE),
        ..RequestOpts::default()
    };
    rest.request(Method::Get, &path, None, options).await
}
