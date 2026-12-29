//! The conversations of a profile that were active last, live and stored in one answer, and the
//! time at which the gateway gave it. No answer has that time in its text, so it is read from
//! the `Date` header.

use http::HeaderMap;
use http::header::DATE;
use serde_json::Value;
use time::{Date, Month, Time};

use crate::archived_api::{DEADLINE, PAGE};
use crate::cron_api::encode_component;
use crate::rest::{Method, RequestOpts, RestClient, RestError};
use crate::search_api::LEFT_OUT;

pub(crate) fn path() -> String {
    format!(
        "/api/sessions?order=recent&limit={PAGE}&exclude_sources={}",
        LEFT_OUT.join(",")
    )
}

/// The newest conversations of a profile, and seconds since 1970 by the clock of the gateway.
/// One request.
pub async fn recent_sessions(
    rest: &RestClient,
    profile: &str,
) -> Result<(Value, Option<f64>), RestError> {
    let path = format!("{}&profile={}", path(), encode_component(profile));
    let options = RequestOpts {
        deadline: Some(DEADLINE),
        ..RequestOpts::default()
    };
    rest.request_dated(Method::Get, &path, options).await
}

/// The `Date` header, such as `Sun, 06 Nov 1994 08:49:37 GMT`, in seconds since 1970. It has no
/// part of a second, so it is never ahead of the clock it was read from.
pub(crate) fn answered_at(headers: &HeaderMap) -> Option<f64> {
    let text = headers.get(DATE)?.to_str().ok()?;
    let mut words = text.split_whitespace().skip(1);
    let day = words.next()?.parse().ok()?;
    let month = month(words.next()?)?;
    let year = words.next()?.parse().ok()?;
    let mut clock = words.next()?.split(':').map(str::parse::<u8>);
    let mut part = || clock.next()?.ok();
    let time = Time::from_hms(part()?, part()?, part()?.min(59)).ok()?;
    if words.next() != Some("GMT") {
        return None;
    }
    let date = Date::from_calendar_date(year, month, day).ok()?;
    Some(date.with_time(time).assume_utc().unix_timestamp() as f64)
}

fn month(word: &str) -> Option<Month> {
    let mut month = Month::January;
    for _ in 0..12 {
        if month.to_string().get(..3) == Some(word) {
            return Some(month);
        }
        month = month.next();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::HeaderValue;

    fn read(text: &'static str) -> Option<f64> {
        let mut headers = HeaderMap::new();
        headers.insert(DATE, HeaderValue::from_static(text));
        answered_at(&headers)
    }

    #[test]
    fn the_time_of_an_answer_is_read_from_its_header() {
        assert_eq!(read("Sun, 06 Nov 1994 08:49:37 GMT"), Some(784_111_777.0));
        assert_eq!(read("Tue, 29 Dec 2026 00:00:00 GMT"), Some(1_798_502_400.0));
        assert_eq!(read("Sun, 06 Nov 1994 08:49:37 CET"), None);
        assert_eq!(read("yesterday"), None);
        assert_eq!(answered_at(&HeaderMap::new()), None);
    }

    #[test]
    fn the_question_leaves_out_jobs_and_other_agents() {
        let path = path();
        assert!(path.starts_with("/api/sessions?order=recent&limit=100&exclude_sources=cron,"));
        assert!(path.contains(",oneshot,"), "{path}");
    }
}
