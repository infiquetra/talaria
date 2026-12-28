//! A stored job as Hermes answers it, turned into what the form needs.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use hermes_client::scan_for_secrets;
use hermes_contract::overrides::CronJobRow;
use serde_json::{Map, Value, json};
use talaria_core::cron::{
    AddForm, FORM_PARTS, FormField, JobChanges, JobFailure, JobRecord, JobRow, OTHER_PARTS,
    PAUSED_PART, RestFailure,
};

pub(super) fn decode(value: &Value) -> Result<JobRecord, JobFailure> {
    let job = value.as_object();
    let bad = || JobFailure::Rest(RestFailure::BadBody("the job did not decode".into()));
    let job = job
        .filter(|job| job.get("id").is_some_and(Value::is_string))
        .ok_or_else(bad)?;
    let mut hidden = Vec::new();
    let mut shown = |field, text: String| {
        if scan_for_secrets(&text).is_empty() {
            text
        } else {
            hidden.push(field);
            String::new()
        }
    };
    let form = AddForm {
        name: shown(FormField::Name, string(job, "name")),
        schedule: shown(FormField::Schedule, schedule(job)),
        // Compared with the text of the form, which knows one kind of line break.
        prompt: shown(
            FormField::Prompt,
            string(job, "prompt")
                .replace("\r\n", "\n")
                .replace('\r', "\n"),
        ),
        repeat: repeat(job, "times").map_or_else(String::new, |times| times.to_string()),
        deliver: shown(FormField::Deliver, deliver(job)),
    };
    let mut prints: BTreeMap<String, u64> = FORM_PARTS
        .iter()
        .chain(&OTHER_PARTS)
        .map(|(key, _)| {
            let value = match *key {
                "repeat" => json!(repeat(job, "times")),
                "deliver" => json!(deliver(job)),
                key => job.get(key).cloned().unwrap_or_default(),
            };
            ((*key).to_owned(), fingerprint(&value))
        })
        .collect();
    let paused = state(job) == "paused";
    prints.insert(PAUSED_PART.0.into(), fingerprint(&json!(paused)));
    Ok(JobRecord {
        row: row(job).ok_or_else(bad)?,
        form,
        hidden,
        runs_done: repeat(job, "completed").unwrap_or(0),
        also_set: OTHER_PARTS
            .iter()
            .filter(|(key, _)| is_set(key, job.get(*key)))
            .map(|(_, word)| (*word).to_owned())
            .collect(),
        prints,
    })
}

/// The changed fields by Hermes's names. Nothing else of the job is in here.
pub(super) fn updates(changes: &JobChanges) -> Map<String, Value> {
    let mut updates = Map::new();
    for (key, value) in [
        ("name", &changes.name),
        ("schedule", &changes.schedule),
        ("prompt", &changes.prompt),
        ("deliver", &changes.deliver),
    ] {
        if let Some(value) = value {
            updates.insert(key.into(), json!(value));
        }
    }
    if let Some(repeat) = changes.repeat {
        updates.insert("repeat".into(), json!(repeat));
    }
    updates
}

fn string(job: &Map<String, Value>, key: &str) -> String {
    job.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// The schedule in words that Hermes reads back as the same schedule. What it shows for a job
/// that runs once ("once at …") is not one of them.
fn schedule(job: &Map<String, Value>) -> String {
    let stored = job.get("schedule");
    let part = |key: &str| stored.and_then(|s| s.get(key));
    let words = match part("kind").and_then(Value::as_str) {
        Some("once") => part("run_at").and_then(Value::as_str).map(whole_seconds),
        Some("interval") => part("minutes")
            .and_then(Value::as_u64)
            .map(|minutes| format!("every {minutes}m")),
        Some("cron") => part("display")
            .or_else(|| part("expr"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        _ => stored.and_then(Value::as_str).map(str::to_owned),
    };
    words.unwrap_or_else(|| string(job, "schedule_display"))
}

/// "in 40m" gives a time with a millionth of a second, which nobody wants to read or to edit.
fn whole_seconds(time: &str) -> String {
    let Some((seconds, rest)) = time.split_once('.') else {
        return time.to_owned();
    };
    format!(
        "{seconds}{}",
        rest.trim_start_matches(|c: char| c.is_ascii_digit())
    )
}

fn deliver(job: &Map<String, Value>) -> String {
    let text = match job.get("deliver") {
        Some(Value::Array(targets)) => targets
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(","),
        _ => string(job, "deliver"),
    };
    if text.is_empty() {
        "local".into()
    } else {
        text
    }
}

fn repeat(job: &Map<String, Value>, key: &str) -> Option<u64> {
    job.get("repeat")?.get(key)?.as_u64()
}

/// The state that Hermes shows: a job that is off and not at its end is paused.
fn state(job: &Map<String, Value>) -> String {
    let stored = string(job, "state");
    let enabled = job.get("enabled").and_then(Value::as_bool).unwrap_or(true);
    match stored.as_str() {
        "completed" | "error" => stored,
        "" | "paused" if enabled => "scheduled".into(),
        "" => "paused".into(),
        _ => stored,
    }
}

/// The same row as the gateway's list makes of this job.
fn row(job: &Map<String, Value>) -> Option<JobRow> {
    let mut row = job.clone();
    let mut set = |key: &str, value: Value| {
        row.insert(key.into(), value);
    };
    let prompt = string(job, "prompt");
    let mut preview: String = prompt.chars().take(100).collect();
    if preview.len() < prompt.len() {
        preview.push_str("...");
    }
    let done = repeat(job, "completed").unwrap_or(0);
    set("job_id", json!(string(job, "id")));
    set("prompt_preview", json!(preview));
    set("schedule", json!(string(job, "schedule_display")));
    set(
        "repeat",
        json!(match (repeat(job, "times"), done) {
            (None, _) => "forever".to_owned(),
            (Some(1), 0) => "once".into(),
            (Some(1), _) => "1/1".into(),
            (Some(times), 0) => format!("{times} times"),
            (Some(times), done) => format!("{done}/{times}"),
        }),
    );
    set("deliver", json!(deliver(job)));
    set("state", json!(state(job)));
    set("pinned", json!(!string(job, "model").trim().is_empty()));
    let id = string(job, "id");
    let is_self = |reference: &Value| {
        reference
            .as_str()
            .is_some_and(|name| name == id || name.trim().eq_ignore_ascii_case("self"))
    };
    set(
        "continuity",
        json!(match job.get("context_from") {
            Some(Value::Array(references)) => references.iter().any(is_self),
            Some(reference) => is_self(reference),
            None => false,
        }),
    );
    serde_json::from_value::<CronJobRow>(Value::Object(row))
        .ok()
        .map(super::job_row)
}

fn is_set(key: &str, value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        // "No" is a choice of its own only where the job can also follow Hermes's setting.
        Some(Value::Bool(on)) => {
            *on || matches!(key, "catch_up" | "wrap_response" | "attach_to_session")
        }
        Some(Value::Number(n)) => key == "grace_minutes" || n.as_f64() != Some(0.0),
        Some(value) => !is_empty(value),
    }
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        _ => false,
    }
}

/// A missing and an empty setting are the same to Hermes.
fn fingerprint(value: &Value) -> u64 {
    let mut hasher = DefaultHasher::new();
    if !is_empty(value) {
        value.to_string().hash(&mut hasher);
    }
    hasher.finish()
}
