//! Roster and liveness rows, decoded from raw JSON.

use hermes_contract::schemas::SubagentRosterEntry;
use serde_json::Value;

use super::RowKey;

/// A local workflow occupies one fleet row, independently of its agent sessions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRow {
    pub run_id: String,
    pub name: String,
    pub profile: String,
    pub status: String,
    pub paused: bool,
    pub agents_finished: u32,
    pub agents_total_known: u32,
    pub parked: u32,
    pub tokens_spent: Option<u64>,
}

impl RunRow {
    pub fn key(&self) -> RowKey {
        workflow_key(&self.run_id)
    }
}

// As with external owners, a colon puts the cursor outside the Hermes profile namespace.
pub(super) fn workflow_key(run_id: &str) -> RowKey {
    RowKey {
        profile: "workflow:".into(),
        session_id: run_id.into(),
    }
}

/// The most characters of a last reply a row keeps.
const REPLY_CHARS: usize = 240;
/// A run of this many letters, digits, `_` or `-` in a reply is hidden, as a key or token would be.
const TOKEN_CHARS: usize = 40;
/// What stands in for text that is withheld: a hidden run of a reply, or a whole reply that
/// holds a credential.
pub const REDACTED: &str = "<redacted>";

/// What `session.list` adds to a row when it is asked with `picker: true`.
///
/// A gateway that refuses the parameter sends none of these, and every field stays absent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PickerFields {
    /// Working folder, as sent.
    pub cwd: Option<String>,
    /// Branch of the working folder, as sent.
    pub git_branch: Option<String>,
    /// Seconds since 1970 of the newest activity.
    pub last_active_at: Option<f64>,
    /// The newest reply as one cleaned line. See [`reply_excerpt`].
    pub last_reply: Option<String>,
}

/// One `session.list` row. Malformed rows are `None`.
#[derive(Clone, Debug, PartialEq)]
pub struct RosterRow {
    /// Session id.
    pub session_id: String,
    /// Title as sent. An empty string stays empty.
    pub title: String,
    /// Source, when the row carried one.
    pub source: Option<String>,
    /// Seconds since 1970.
    pub started_at: Option<f64>,
    /// Message count.
    pub message_count: u64,
    /// Whether the row said it was running.
    pub running: bool,
    /// Model. An empty string and JSON null are both absent.
    pub model: Option<String>,
    /// Folder, branch, last activity and last reply. Missing and null fields are absent.
    pub picker: PickerFields,
}

impl RosterRow {
    /// Read one list row. `None` when a required field is missing or any field is the wrong type.
    pub fn from_value(row: &Value) -> Option<RosterRow> {
        let session_id = row.get("session_id")?.as_str()?.to_string();
        Some(RosterRow {
            session_id,
            title: text_field(row, "title")?,
            source: optional_text(row, "source")?,
            started_at: optional_number(row, "started_at")?,
            message_count: count_field(row, "message_count")?,
            running: match row.get("running") {
                None | Some(Value::Null) => false,
                Some(value) => value.as_bool()?,
            },
            model: optional_text(row, "model")?,
            picker: PickerFields {
                cwd: optional_text(row, "cwd")?,
                git_branch: optional_text(row, "git_branch")?,
                last_active_at: optional_number(row, "last_active_at")?,
                last_reply: optional_text(row, "last_reply")?
                    .as_deref()
                    .and_then(reply_excerpt),
            },
        })
    }
}

/// One `subagent.roster` entry: what a conversation still has running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubagentCounts {
    /// Session id.
    pub session_id: String,
    /// Running sub-agents.
    pub subagents: u64,
    /// Running background processes.
    pub background: u64,
}

impl SubagentCounts {
    /// Read one roster entry as the contract defines it. `None` when the entry does not follow
    /// the contract or a count is negative.
    pub fn from_value(entry: &Value) -> Option<SubagentCounts> {
        // Only the counts are read. The task list is left out first, so a task shape that a
        // newer gateway adds cannot hide counts that are sound.
        let counted = entry
            .as_object()?
            .iter()
            .filter(|(name, _)| name.as_str() != "tasks")
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        let entry: SubagentRosterEntry = serde_json::from_value(Value::Object(counted)).ok()?;
        Some(SubagentCounts {
            session_id: entry.session_id,
            subagents: u64::try_from(entry.subagents).ok()?,
            background: u64::try_from(entry.background).ok()?,
        })
    }
}

/// A `subagent.roster` reply, read entry by entry.
///
/// The reply names only sessions with something running, so a session it leaves out has
/// nothing running. That holds only for what could be read: an entry that cannot be read never
/// turns into a zero.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubagentRoster {
    /// Entries that follow the contract.
    pub counts: Vec<SubagentCounts>,
    /// Sessions named by an entry whose counts could not be read. Their counts are unknown.
    pub unreadable: Vec<String>,
    /// An entry could not be read and names no session. A session the reply seems to leave out
    /// may be that one, so no omission of this reply means zero.
    pub unnamed: bool,
}

impl SubagentRoster {
    /// Read the `sessions` of a reply.
    pub fn from_entries(entries: &[Value]) -> SubagentRoster {
        let mut roster = SubagentRoster::default();
        for entry in entries {
            match SubagentCounts::from_value(entry) {
                Some(counts) if !counts.session_id.is_empty() => roster.counts.push(counts),
                _ => match entry.get("session_id").and_then(Value::as_str) {
                    Some(id) if !id.is_empty() => roster.unreadable.push(id.to_owned()),
                    _ => roster.unnamed = true,
                },
            }
        }
        roster
    }
}

/// One line of a reply that is safe to keep and to print.
///
/// The reply is model text, so nothing in it is trusted. Line breaks and runs of blank space
/// become one space, a run of 40 or more letters, digits, `_` or `-` becomes `<redacted>`, the
/// text is cut to 240 characters with an ellipsis, and every control or direction-override
/// character becomes a visible stand-in. `None` when nothing printable is left.
pub fn reply_excerpt(reply: &str) -> Option<String> {
    let line = reply.split_whitespace().collect::<Vec<_>>().join(" ");
    let masked = hide_long_runs(&line);
    let mut chars = masked.chars();
    let mut kept: String = chars.by_ref().take(REPLY_CHARS).collect();
    if chars.next().is_some() {
        kept.push('\u{2026}');
    }
    let clean = crate::text::sanitize(&kept).into_owned();
    (!clean.is_empty()).then_some(clean)
}

/// Replace each run of [`TOKEN_CHARS`] or more letters, digits, `_` or `-` with [`REDACTED`].
fn hide_long_runs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
            run.push(c);
            continue;
        }
        push_run(&mut out, &mut run);
        out.push(c);
    }
    push_run(&mut out, &mut run);
    out
}

fn push_run(out: &mut String, run: &mut String) {
    if run.len() >= TOKEN_CHARS {
        out.push_str(REDACTED);
    } else {
        out.push_str(run);
    }
    run.clear();
}

/// The folder with a leading home folder shown as `~`, by whole path components.
pub fn home_relative(cwd: &str, home: Option<&str>) -> String {
    let home = home
        .map(|home| home.trim().trim_end_matches('/'))
        .filter(|home| !home.is_empty());
    match home {
        Some(home) if cwd == home => "~".to_owned(),
        Some(home) => match cwd.strip_prefix(home) {
            Some(rest) if rest.starts_with('/') => format!("~{rest}"),
            _ => cwd.to_owned(),
        },
        None => cwd.to_owned(),
    }
}

/// Liveness status. `streaming` and `resuming` are working.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveStatus {
    /// Idle.
    Idle,
    /// Starting.
    Starting,
    /// Working. `streaming` and `resuming` parse as this.
    Working,
    /// Waiting on a person.
    Waiting,
    /// A word that is not one of the four, and is not `streaming` or `resuming`.
    /// The row still shows as working; the word is kept so the caller can count it.
    Other(String),
}

impl LiveStatus {
    /// Map a status word. `streaming` and `resuming` are working. Any other unknown word is
    /// [`LiveStatus::Other`].
    pub fn parse(status: &str) -> LiveStatus {
        match status {
            "idle" => LiveStatus::Idle,
            "starting" => LiveStatus::Starting,
            "working" | "streaming" | "resuming" => LiveStatus::Working,
            "waiting" => LiveStatus::Waiting,
            other => LiveStatus::Other(other.to_string()),
        }
    }
}

/// One `session.active_list` item. Malformed items are `None`.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveItem {
    /// Session id.
    pub session_id: String,
    /// Status word after [`LiveStatus::parse`].
    pub status: LiveStatus,
    /// Seconds since 1970.
    pub last_active: Option<f64>,
    /// When the running turn began, in seconds since 1970.
    pub turn_started_at: Option<f64>,
    /// Message count.
    pub message_count: u64,
    /// Model. An empty string and JSON null are both absent.
    pub model: Option<String>,
    /// Title as sent. An empty string stays empty.
    pub title: String,
}

impl LiveItem {
    /// Read one liveness item. `None` when a required field is missing or the wrong type.
    pub fn from_value(item: &Value) -> Option<LiveItem> {
        let session_id = match item.get("id") {
            Some(id) => id.as_str()?,
            None => item.get("session_key")?.as_str()?,
        };
        Some(LiveItem {
            session_id: session_id.to_string(),
            status: LiveStatus::parse(item.get("status")?.as_str()?),
            last_active: optional_number(item, "last_active")?,
            turn_started_at: item["turn_started_at"].as_f64(),
            message_count: count_field(item, "message_count")?,
            model: optional_text(item, "model")?,
            title: text_field(item, "title")?,
        })
    }
}

/// Display group, in the order a listing prints them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    /// A queue item is open.
    NeedsYou,
    /// A turn is running, or a waiting row has not read its first item yet.
    Working,
    /// A finished turn failed.
    Failed,
    /// A finished turn is done.
    Done,
    /// Nothing is running and nothing is held.
    Idle,
}

/// How a probed turn ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Status `complete`.
    Completed,
    /// Status `interrupted`.
    Interrupted,
    /// Status `error`.
    Failed,
    /// Any other status, or no completion.
    Unknown,
}

impl Outcome {
    /// Map `message.complete` `status`. `None` and any other word are unknown.
    pub fn from_turn_status(status: Option<&str>) -> Outcome {
        match status {
            Some("complete") => Outcome::Completed,
            Some("interrupted") => Outcome::Interrupted,
            Some("error") => Outcome::Failed,
            _ => Outcome::Unknown,
        }
    }
}

/// One fleet row.
#[derive(Clone, Debug, PartialEq)]
pub struct FleetRow {
    /// Profile and session id.
    pub key: RowKey,
    /// Title as sent.
    pub title: String,
    /// Model, when known.
    pub model: Option<String>,
    /// Source, when the roster carried one.
    pub source: Option<String>,
    /// Seconds since 1970.
    pub started_at: Option<f64>,
    /// Message count from the latest roster, or from the liveness item of an unlisted row.
    /// A liveness reply records its count for the missed-turn rule without showing it here,
    /// so a count rise that turns out to be no finished turn changes nothing visible.
    pub message_count: u64,
    /// Display group.
    pub state: RowState,
    /// Seconds since 1970 when `state` last changed.
    pub state_since: f64,
    /// Held outcome, when the row is done or failed.
    pub outcome: Option<Outcome>,
    /// The foreground session.
    pub foreground: bool,
    /// An owner is reporting this session.
    pub subscribed: bool,
    /// The last roster or liveness call for this profile failed, or the link dropped.
    pub stale: bool,
    /// Missing from the roster while an unacknowledged done or failed outcome is held.
    pub gone: bool,
    /// Created from a waiting liveness item the roster did not list.
    pub unlisted: bool,
    /// Activity text from an owner.
    pub activity: Option<String>,
    /// What the session has cost, when Hermes knows it: from an owner or from the list of the
    /// dashboard.
    pub cost_usd: Option<f64>,
    /// The backend that owns this row.
    pub backend: super::FleetBackend,
    /// The display name of an external agent.
    pub agent: Option<String>,
    /// Context occupancy reported by an external agent.
    pub occupancy: Option<(u64, u64)>,
    /// External-agent cost with its original currency.
    pub cost: Option<(f64, String)>,
    /// Display location of a terminal agent.
    pub terminal_location: Option<String>,
    /// Where the session works, what it last said and what it still has running.
    pub context: RowContext,
}

/// Where a Hermes session works, what it last said and what it still has running.
///
/// Every field is absent until the gateway reports it. A new field here does not change how a
/// row is built elsewhere, because the whole value has a default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowContext {
    /// Working folder, as Hermes sent it.
    pub cwd: Option<String>,
    /// The working folder with the home folder shown as `~`. Not sanitized and not cut.
    pub folder: Option<String>,
    /// Branch of the working folder, as Hermes sent it.
    pub git_branch: Option<String>,
    /// Seconds since 1970 of the newest activity the session list reported.
    pub last_active_at: Option<f64>,
    /// The newest reply as one cleaned line.
    pub last_reply: Option<String>,
    /// Running sub-agents. `None` when the gateway has no `subagent.roster` or refused it;
    /// zero only when the roster answered and left this session out.
    pub subagents: Option<u64>,
    /// Running background processes, under the same rule as [`Self::subagents`].
    pub background: Option<u64>,
    /// Seconds since 1970 after which the row counts as quiet while it is still working: the
    /// last activity plus the configured wait. `None` when the last activity is unknown or the
    /// quiet mark is turned off.
    pub quiet_at: Option<f64>,
    /// A plan pays for the session, so it has no number in `cost_usd`.
    pub cost_included: bool,
}

/// A string field. Missing or null is empty; another type is malformed.
fn text_field(value: &Value, name: &str) -> Option<String> {
    match value.get(name) {
        None | Some(Value::Null) => Some(String::new()),
        Some(field) => field.as_str().map(str::to_string),
    }
}

/// An optional string field. Missing, null and empty are all absent.
fn optional_text(value: &Value, name: &str) -> Option<Option<String>> {
    match value.get(name) {
        None | Some(Value::Null) => Some(None),
        Some(field) => {
            let text = field.as_str()?;
            Some((!text.is_empty()).then(|| text.to_string()))
        }
    }
}

/// An optional number field.
fn optional_number(value: &Value, name: &str) -> Option<Option<f64>> {
    match value.get(name) {
        None | Some(Value::Null) => Some(None),
        Some(field) => field.as_f64().map(Some),
    }
}

/// A count. Missing or null is zero; a negative or fractional number is malformed.
fn count_field(value: &Value, name: &str) -> Option<u64> {
    match value.get(name) {
        None | Some(Value::Null) => Some(0),
        Some(field) => field.as_u64(),
    }
}

impl FleetRow {
    pub fn backend(&self) -> super::FleetBackend {
        self.backend
    }
    pub fn agent(&self) -> Option<&str> {
        self.agent.as_deref()
    }
    pub fn occupancy(&self) -> Option<(u64, u64)> {
        self.occupancy
    }
    pub fn cost(&self) -> Option<(f64, &str)> {
        self.cost
            .as_ref()
            .map(|(amount, currency)| (*amount, currency.as_str()))
    }
}

impl FleetRow {
    pub fn terminal_location(&self) -> Option<&str> {
        self.terminal_location.as_deref()
    }

    /// When the row's last activity was, if the row is working and has been quiet for longer
    /// than the configured wait at `now`. Display only: nothing stops, limits or alerts on it.
    #[must_use]
    pub fn quiet_since(&self, now: f64) -> Option<f64> {
        if self.state != RowState::Working {
            return None;
        }
        let quiet_at = self.context.quiet_at?;
        (now >= quiet_at)
            .then_some(self.context.last_active_at)
            .flatten()
    }
}
