//! Dashboard routes for a scheduled job: read, change, run, stop, and its history.

use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::Ticket;
use crate::rest::{Method, RequestOpts, RestClient, RestError};

pub const TRIGGER_DEADLINE: Duration = Duration::from_secs(24 * 60 * 60);

pub fn trigger_opts() -> RequestOpts {
    RequestOpts {
        ticket: true,
        deadline: Some(TRIGGER_DEADLINE),
    }
}

pub fn encode_component(text: &str) -> String {
    use std::fmt::Write;
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

pub async fn trigger_job(
    rest: &RestClient,
    profile: &str,
    job_id: &str,
    opts: RequestOpts,
) -> Result<(), RestError> {
    let path = format!(
        "/api/cron/jobs/{}/trigger?profile={}",
        encode_component(job_id),
        encode_component(profile)
    );
    rest.request(Method::Post, &path, None, opts)
        .await
        .map(|_| ())
}

pub async fn job_runs(
    rest: &RestClient,
    profile: &str,
    job_id: &str,
    limit: u32,
) -> Result<Value, RestError> {
    let path = format!(
        "/api/cron/jobs/{}/runs?profile={}&limit={limit}",
        encode_component(job_id),
        encode_component(profile)
    );
    rest.request(Method::Get, &path, None, RequestOpts::default())
        .await
}

/// Why a request about one job failed.
#[derive(Debug)]
pub enum JobError {
    /// Hermes no longer has the job.
    Gone,
    /// This gateway does not have the route.
    NoRoute,
    /// Hermes refused the request, in its own words.
    Refused {
        status: u16,
        detail: String,
    },
    Rest(RestError),
}

/// Hermes explains a bad schedule in several lines, so more than the usual 200 characters stay.
const REFUSAL_CHARS: usize = 2000;

/// The whole stored job. The list of the gateway has only a preview of the prompt.
pub async fn job(rest: &RestClient, profile: &str, job_id: &str) -> Result<Value, JobError> {
    let bytes = job_request(rest, Method::Get, profile, job_id, "", None).await?;
    serde_json::from_slice(&bytes)
        .map_err(|_| JobError::Rest(RestError::BadBody("invalid JSON".into())))
}

/// Change the given fields of a job and nothing else. A saved change whose answer is not JSON is
/// `Value::Null`, because the change is made all the same.
pub async fn update_job(
    rest: &RestClient,
    profile: &str,
    job_id: &str,
    updates: &Map<String, Value>,
) -> Result<Value, JobError> {
    let body = json!({ "updates": updates });
    let bytes = job_request(rest, Method::Put, profile, job_id, "", Some(&body)).await?;
    Ok(serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// Ask Hermes to stop the running attempt of a job. The schedule is not touched.
pub async fn cancel_run(rest: &RestClient, profile: &str, job_id: &str) -> Result<Value, JobError> {
    let bytes = job_request(rest, Method::Post, profile, job_id, "/cancel", None).await?;
    serde_json::from_slice(&bytes)
        .map_err(|_| JobError::Rest(RestError::BadBody("invalid JSON".into())))
}

/// The stored jobs of a profile. Unlike the socket's list, each one says whether it runs now.
pub async fn jobs(rest: &RestClient, profile: &str) -> Result<Value, RestError> {
    let path = format!("/api/cron/jobs?profile={}", encode_component(profile));
    rest.request(Method::Get, &path, None, RequestOpts::default())
        .await
}

async fn job_request(
    rest: &RestClient,
    method: Method,
    profile: &str,
    job_id: &str,
    action: &str,
    body: Option<&Value>,
) -> Result<Vec<u8>, JobError> {
    let path = format!(
        "/api/cron/jobs/{}{action}?profile={}",
        encode_component(job_id),
        encode_component(profile)
    );
    let body = body
        .map(serde_json::to_vec)
        .transpose()
        .map_err(|_| JobError::Rest(RestError::BadBody("invalid request JSON".into())))?;
    let (status, bytes, ticket) = rest
        .exchange(method, &path, body, RequestOpts::default())
        .await
        .map_err(JobError::Rest)?;
    if (200..=299).contains(&status) {
        return Ok(bytes);
    }
    let detail = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|reply| {
            reply
                .get("detail")
                .and_then(Value::as_str)
                .map(String::from)
        })
        .map(|text| {
            let text = ticket
                .as_ref()
                .map(Ticket::expose)
                .map_or_else(|| text.clone(), |ticket| text.replace(ticket, "<redacted>"));
            text.chars().take(REFUSAL_CHARS).collect::<String>()
        })
        .unwrap_or_default();
    Err(match status {
        401 => JobError::Rest(RestError::Unauthorized),
        403 => JobError::Rest(RestError::Forbidden { detail }),
        404 if detail == "Job not found" => JobError::Gone,
        404 if detail.starts_with("Profile ") => JobError::Refused { status, detail },
        404 | 405 => JobError::NoRoute,
        400..=499 => JobError::Refused { status, detail },
        500..=599 => JobError::Rest(RestError::Server { status }),
        _ => JobError::Rest(RestError::BadBody("unexpected HTTP status".into())),
    })
}

pub async fn delivery_targets(rest: &RestClient) -> Result<Value, RestError> {
    rest.request(
        Method::Get,
        "/api/cron/delivery-targets",
        None,
        RequestOpts::default(),
    )
    .await
}
