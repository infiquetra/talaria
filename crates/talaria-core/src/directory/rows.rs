//! Directory rows: reading, merging, ordering and matching (#231).

use crate::put_away::Numbers;

/// A row's key: its profile and session id.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RowKey {
    pub profile: String,
    pub session_id: String,
}

/// Which scope a row came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RowOrigin {
    Live,
    Stored,
    /// Hidden from both lists until a person takes it back.
    Archived,
}

/// Extra fields returned by gateways that support rich session listings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PickerDetails {
    pub preview: Option<String>,
    pub last_reply: Option<String>,
    pub cwd: Option<String>,
    pub git_branch: Option<String>,
    pub workspace: Option<String>,
    pub last_active_at: Option<f64>,
    pub pinned: Option<bool>,
}

/// One session row of the directory.
#[derive(Clone, Debug, PartialEq)]
pub struct DirectoryRow {
    pub key: RowKey,
    /// As Hermes sent it; `""` means untitled.
    pub title: String,
    pub source: Option<String>,
    /// Seconds since 1970.
    pub started_at: Option<f64>,
    /// Keep rows compact for callers that do not request picker details.
    pub details: Option<Box<PickerDetails>>,
    pub message_count: u64,
    pub running: bool,
    pub model: Option<String>,
    pub origin: RowOrigin,
}

impl DirectoryRow {
    /// Read one list row. None when a required field is missing or wrong-typed.
    pub fn from_list_row(
        profile: &str,
        origin: RowOrigin,
        row: &serde_json::Value,
    ) -> Option<DirectoryRow> {
        let session_id = row.get("session_id")?.as_str()?.to_owned();
        let title = row.get("title")?.as_str()?.to_owned();
        let source = match row.get("source") {
            None | Some(serde_json::Value::Null) => None,
            Some(value) => Some(value.as_str()?.to_owned()),
        };
        let started_at = match row.get("started_at") {
            None | Some(serde_json::Value::Null) => None,
            Some(value) => Some(value.as_f64()?),
        };
        let message_count = match row.get("message_count") {
            Some(value) => value.as_u64()?,
            None => 0,
        };
        let running = match row.get("running") {
            None => false,
            Some(value) => value.as_bool()?,
        };
        let model = match row.get("model") {
            None | Some(serde_json::Value::Null) => None,
            Some(value) => Some(value.as_str()?.to_owned()),
        };
        let text = |name: &str| row.get(name)?.as_str().map(str::to_owned);
        let details = PickerDetails {
            preview: text("preview"),
            last_reply: text("last_reply"),
            cwd: text("cwd"),
            git_branch: text("git_branch"),
            workspace: text("workspace"),
            last_active_at: row
                .get("last_active_at")
                .and_then(serde_json::Value::as_f64),
            pinned: row.get("pinned").and_then(serde_json::Value::as_bool),
        };
        Some(DirectoryRow {
            key: RowKey {
                profile: profile.to_owned(),
                session_id,
            },
            title,
            source,
            started_at,
            details: (details != PickerDetails::default()).then(|| Box::new(details)),
            message_count,
            running,
            model,
            origin,
        })
    }

    /// Read one row of `GET /api/sessions`, with the numbers that a change of it needs.
    pub fn from_archived_row(
        profile: &str,
        row: &serde_json::Value,
    ) -> Option<(DirectoryRow, Numbers)> {
        if row.get("archived").and_then(serde_json::Value::as_bool) != Some(true) {
            return None;
        }
        let number = |name: &str| row.get(name)?.as_i64();
        let text = |name: &str| row.get(name)?.as_str().map(str::to_owned);
        let numbers = Numbers {
            revision: number("runtime_revision")?,
            generation: number("runtime_generation")?,
        };
        let details = PickerDetails {
            preview: text("preview"),
            cwd: text("cwd"),
            git_branch: text("git_branch"),
            last_active_at: row.get("last_active").and_then(serde_json::Value::as_f64),
            pinned: row.get("pinned").and_then(serde_json::Value::as_bool),
            ..PickerDetails::default()
        };
        let row = DirectoryRow {
            key: RowKey {
                profile: profile.to_owned(),
                session_id: text("id")?,
            },
            title: text("title").unwrap_or_default(),
            source: text("created_source").or_else(|| text("source")),
            started_at: row.get("started_at").and_then(serde_json::Value::as_f64),
            details: Some(Box::new(details)),
            message_count: row
                .get("message_count")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0),
            running: false,
            model: text("model"),
            origin: RowOrigin::Archived,
        };
        Some((row, numbers))
    }

    /// Older gateways only provide the start time.
    pub fn activity(&self) -> Option<f64> {
        self.details
            .as_ref()
            .and_then(|details| details.last_active_at)
            .or(self.started_at)
    }
}

/// Merge live over stored by key; live wins.
pub fn merge(live: Vec<DirectoryRow>, stored: Vec<DirectoryRow>) -> Vec<DirectoryRow> {
    let mut merged = live;
    for row in stored {
        if !merged.iter().any(|kept| kept.key == row.key) {
            merged.push(row);
        }
    }
    merged
}

/// Order in place: live group then stored; newest first; missing last; then key.
// The unit document pins the parameter as a `Vec`; a slice would read the
// same, so the lint is silenced rather than the shape changed.
#[allow(clippy::ptr_arg)]
pub fn order(rows: &mut Vec<DirectoryRow>) {
    rows.sort_by(|left, right| {
        let group = |row: &DirectoryRow| match row.origin {
            RowOrigin::Live => 0,
            RowOrigin::Stored => 1,
            RowOrigin::Archived => 2,
        };
        group(left)
            .cmp(&group(right))
            .then_with(|| match (left.activity(), right.activity()) {
                (Some(one), Some(other)) => {
                    other.partial_cmp(&one).unwrap_or(std::cmp::Ordering::Equal)
                }
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            })
            .then_with(|| left.key.cmp(&right.key))
    });
}

/// The age text for a start time: now, minutes, hours, days, weeks, else a date.
pub fn format_age(started_at: Option<f64>, now: f64) -> String {
    let Some(started_at) = started_at else {
        return "—".to_owned();
    };
    let ago = now - started_at;
    if ago < 60.0 {
        return "now".to_owned();
    }
    match age_unit(ago) {
        Some((seconds, unit)) => format!("{}{unit}", (ago / seconds).floor() as i64),
        None => utc_date(started_at),
    }
}

/// The date at eight weeks is fixed. The units before it change on multiples of their length.
fn age_unit(ago: f64) -> Option<(f64, &'static str)> {
    if ago < 3_600.0 {
        Some((60.0, "m"))
    } else if ago < 86_400.0 {
        Some((3_600.0, "h"))
    } else if ago < 604_800.0 {
        Some((86_400.0, "d"))
    } else if ago < 4_838_400.0 {
        Some((604_800.0, "w"))
    } else {
        None
    }
}

pub(crate) fn next_age_change(started_at: f64, now: f64) -> Option<f64> {
    let ago = (now - started_at).max(0.0);
    let (seconds, _) = age_unit(ago)?;
    Some(started_at + ((ago / seconds).floor() + 1.0) * seconds)
}

/// The UTC date of a timestamp, as `YYYY-MM-DD`.
fn utc_date(seconds: f64) -> String {
    let days = (seconds / 86_400.0).floor() as i64;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The civil date of a day count since 1970-01-01.
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// The text after the last `/`; `—` when missing or empty.
pub fn short_model(model: Option<&str>) -> String {
    short_model_text(model).to_owned()
}

/// The text after the last `/`; `—` when missing or empty. The text is
/// borrowed from the model, so no copy is made.
pub fn short_model_text(model: Option<&str>) -> &str {
    let Some(model) = model else {
        return "—";
    };
    let short = model.rsplit('/').next().unwrap_or(model);
    if short.is_empty() { "—" } else { short }
}

/// Whether the row matches a search query, case-insensitively.
pub fn matches(row: &DirectoryRow, query: &str) -> bool {
    let query = query.to_lowercase();
    if query.is_empty() {
        return true;
    }
    let mut buffer = String::new();
    matches_folded(row, &query, &mut buffer)
}

/// Whether the row matches a query that is already lower-cased. The buffer
/// holds the folded field and is written over for each field.
pub(crate) fn matches_folded(row: &DirectoryRow, query: &str, buffer: &mut String) -> bool {
    for field in row_fields(row) {
        buffer.clear();
        push_folded(buffer, field);
        if buffer.contains(query) {
            return true;
        }
    }
    false
}

/// The fields a query is matched against.
fn row_fields(row: &DirectoryRow) -> [&str; 5] {
    [
        row.title.as_str(),
        short_model_text(row.model.as_deref()),
        row.key.profile.as_str(),
        row.key.session_id.as_str(),
        row.source.as_deref().unwrap_or_default(),
    ]
}

/// Appends the lower-cased form of `text` to `out`, the way
/// `str::to_lowercase` writes it.
fn push_folded(out: &mut String, text: &str) {
    out.reserve(text.len());
    for character in text.chars() {
        if character.is_ascii() {
            out.push(char::from((character as u8).to_ascii_lowercase()));
            continue;
        }
        if character == 'Σ' {
            // `str::to_lowercase` writes ς where a sigma ends a word, and
            // that rule is not worth reproducing here. The field is rare
            // enough to hand over to it whole.
            out.clear();
            out.push_str(&text.to_lowercase());
            return;
        }
        for lower in character.to_lowercase() {
            out.push(lower);
        }
    }
}
