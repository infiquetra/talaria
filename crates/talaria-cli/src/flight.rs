//! Dispatch local inspection before the session or any runtime recorder is started.
use crate::{
    flight_allowlist::{
        TALARIA_SCRUB_ALLOWLIST, known_event_name, scrubbed_effect_allowed, scrubbed_value_allowed,
    },
    flight_diff,
    flight_eval::{self, EvalOptions},
    flight_fork::{self, ForkOptions},
    flight_harness::TalariaFixtureHarness,
};
use clap::{Args, CommandFactory, Parser, Subcommand};
use flight_recorder::{
    BundleFiles, EventRecord, FlightError, Manifest, RingPolicy, Severity, fixture, perfetto,
    query::{self, Anchor, Recording, TailOptions, Window},
    scrub,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    env, fmt, fs,
    io::{self, BufRead, BufReader, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[path = "flight_clip.rs"]
mod clip;
#[path = "flight_replay.rs"]
mod replay;
#[path = "flight_report.rs"]
mod report;

#[derive(Debug)]
pub(crate) enum FlightCmdError {
    Flight(FlightError),
    Message(String),
}

impl FlightCmdError {
    pub(crate) fn msg(text: impl Into<String>) -> Self {
        Self::Message(text.into())
    }
}

impl fmt::Display for FlightCmdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Flight(err) => write!(f, "{err}"),
            Self::Message(msg) => f.write_str(msg),
        }
    }
}

impl From<FlightError> for FlightCmdError {
    fn from(err: FlightError) -> Self {
        Self::Flight(err)
    }
}

impl From<io::Error> for FlightCmdError {
    fn from(err: io::Error) -> Self {
        Self::Flight(FlightError::Io(err))
    }
}

impl From<serde_json::Error> for FlightCmdError {
    fn from(err: serde_json::Error) -> Self {
        Self::Flight(FlightError::Json(err))
    }
}

#[derive(Parser)]
#[command(
    name = "talaria flight",
    bin_name = "talaria flight",
    about = "Inspect local flight recordings"
)]
struct Flight {
    /// Root of the flight store (precedence: --flight-dir, TALARIA_FLIGHT_DIR, [flight] dir, ~/.talaria/flights).
    #[arg(long, global = true, value_parser = crate::args::required_path)]
    flight_dir: Option<PathBuf>,
    /// Write compact machine-readable JSON. Tail writes one JSON value per line.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

/// What `talaria flight` takes.
pub fn command() -> clap::Command {
    Flight::command()
}

#[derive(Args)]
struct Select {
    /// Flight identifier. Defaults to the most recent flight.
    flight_id: Option<String>,
    /// Select the most recent flight.
    #[arg(long, conflicts_with = "flight_id")]
    last: bool,
}

#[derive(Args)]
struct Focus {
    /// Start at the first recorded error.
    #[arg(long, conflicts_with = "at_mark")]
    around_error: bool,
    /// Start at the latest bookmark, a sequence number, or a one-based bookmark index.
    #[arg(long,visible_alias="around-mark",num_args=0..=1,default_missing_value="latest",value_name="MARK")]
    at_mark: Option<String>,
}

impl Focus {
    fn anchor(&self) -> Result<Option<Anchor>, FlightError> {
        if self.around_error {
            return Ok(Some(Anchor::Error));
        }
        self.at_mark
            .as_deref()
            .map(|s| match s {
                "latest" => Ok(Anchor::Mark(None)),
                n => n
                    .parse()
                    .map(|n| Anchor::Mark(Some(n)))
                    .map_err(|_| FlightError::Invalid("mark must be latest or a positive number")),
            })
            .transpose()
    }
}

#[derive(Args)]
struct Range {
    /// First sequence number to include.
    #[arg(long)]
    from_seq: Option<u64>,
    /// Last sequence number to include.
    #[arg(long)]
    to_seq: Option<u64>,
    /// Earliest event timestamp, in Unix milliseconds.
    #[arg(long)]
    from_ms: Option<u64>,
    /// Latest event timestamp, in Unix milliseconds.
    #[arg(long)]
    to_ms: Option<u64>,
    /// Select a turn by its recorded identifier.
    #[arg(long)]
    turn: Option<String>,
}

impl Range {
    fn window(&self) -> Window<'_> {
        Window {
            from_seq: self.from_seq,
            to_seq: self.to_seq,
            from_ms: self.from_ms,
            to_ms: self.to_ms,
            turn: self.turn.as_deref(),
        }
    }
}

#[derive(Args)]
struct Budget {
    /// Maximum estimated tokens (four UTF-8 bytes each, including formatting).
    #[arg(long,default_value="6000",value_parser=parse_budget)]
    max_tokens: usize,
}

fn parse_budget(s: &str) -> Result<usize, &'static str> {
    s.parse::<usize>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or("token budget must be positive")
}

#[derive(Subcommand)]
enum Command {
    /// List flights newest first (up to 20 compact rows by default).
    Ls {
        /// Show full index details for up to this many flights.
        #[arg(long, conflicts_with = "all")]
        limit: Option<usize>,
        /// List every flight with full index details.
        #[arg(long)]
        all: bool,
    },
    /// Show a short summary with error and bookmark highlights.
    Summary(Select),
    /// Walk causes, spans and transport request identifiers from an anchor event.
    Causal {
        #[command(flatten)]
        select: Select,
        #[command(flatten)]
        focus: Focus,
        #[command(flatten)]
        budget: Budget,
    },
    /// Read events within inclusive sequence, timestamp or turn bounds.
    Slice {
        #[command(flatten)]
        select: Select,
        #[command(flatten)]
        range: Range,
        #[command(flatten)]
        focus: Focus,
        #[command(flatten)]
        budget: Budget,
    },
    /// Package a recording as gzip-compressed JSON.
    Bundle {
        #[command(flatten)]
        select: Select,
        /// Share only allowlisted structural fields.
        #[arg(long)]
        scrub_content: bool,
        /// New archive path outside the store (defaults to <flight-id>.json.gz).
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Preview and save a scrubbed bug report locally. Nothing is uploaded.
    Report {
        #[command(flatten)]
        select: Select,
        /// New file outside the store (defaults to <flight-id>.report.json.gz).
        #[arg(long, value_name = "PATH", value_parser = crate::args::required_path)]
        output: Option<PathBuf>,
        /// Write after showing the preview without asking for confirmation.
        #[arg(long)]
        yes: bool,
    },
    /// Stream committed lines from disk until the writer closes or the limit is reached.
    Tail {
        #[command(flatten)]
        select: Select,
        /// Stop at the current end of file.
        #[arg(long)]
        once: bool,
        /// Maximum number of records to print.
        #[arg(long)]
        limit: Option<usize>,
        /// Maximum time to wait for more records, in milliseconds.
        #[arg(long)]
        follow_ms: Option<u64>,
        /// Include the terminal cast header and records.
        #[arg(long)]
        cast: bool,
    },
    /// Export a Chrome Trace timeline.
    Export {
        #[command(flatten)]
        select: Select,
        /// Write the Chrome Trace format, which Perfetto opens. Always needed.
        #[arg(long, required = true)]
        perfetto: bool,
        /// Write a new file outside the flight store. Defaults to stdout.
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Compile a selected window into replay fixtures and a Rust screen test.
    ToFixture {
        #[command(flatten)]
        select: Select,
        #[command(flatten)]
        focus: Focus,
        #[command(flatten)]
        range: Range,
        /// New or empty fixture directory outside the flight store.
        #[arg(long)]
        output: PathBuf,
    },
    /// Branch a live Hermes session from a recorded flight anchor.
    Fork {
        #[command(flatten)]
        select: Select,
        /// Anchor at a recorded turn identifier.
        #[arg(long, conflicts_with_all = ["at_seq", "at_mark"])]
        at_turn: Option<String>,
        /// Anchor at an exact event sequence number.
        #[arg(long, conflicts_with_all = ["at_turn", "at_mark"])]
        at_seq: Option<u64>,
        /// Anchor at a bookmark label, sequence number, 1-based index, or "latest".
        #[arg(long, conflicts_with_all = ["at_turn", "at_seq"], value_name = "MARK")]
        at_mark: Option<String>,
        /// Apply a model switch to the forked child session.
        #[arg(long, value_parser = crate::args::required_text)]
        model: Option<String>,
        /// Attach the interactive terminal client to the forked child session (TTY only).
        #[arg(long)]
        open: bool,
        /// Hermes profile for the live session (defaults to "default").
        #[arg(long, value_parser = crate::args::required_text)]
        profile: Option<String>,
    },
    /// Compare two flight recordings structurally and report latency, token, and cost deltas.
    Diff {
        /// Baseline flight identifier.
        flight_a: String,
        /// Candidate flight identifier.
        flight_b: String,
        /// Include redacted prompt and tool text snippets in divergence details.
        #[arg(long)]
        include_content: bool,
    },
    /// Export redacted evaluation cases as JSON Lines outside the flight store.
    ToEval {
        #[command(flatten)]
        select: Select,
        /// Anchor at the first recorded error.
        #[arg(long, conflicts_with = "at_mark")]
        around_error: bool,
        /// Anchor at the latest bookmark, a sequence number, a 1-based bookmark index, or a bookmark label.
        #[arg(
            long,
            visible_alias = "around-mark",
            num_args = 0..=1,
            default_missing_value = "latest",
            value_name = "MARK"
        )]
        at_mark: Option<String>,
        #[command(flatten)]
        range: Range,
        /// Strip conversation, tool arguments, tool results, and provider names, keeping structural fields only.
        #[arg(long)]
        scrub_content: bool,
        /// New JSONL output file outside the flight store.
        #[arg(long)]
        output: PathBuf,
    },
    /// Watch the recorded screens of a session in this terminal.
    ///
    /// Space pauses, Left and Right step, + and - change the speed, e, a and m jump to the next
    /// error, approval and mark, q ends. A pause longer than two seconds is shortened.
    Replay {
        #[command(flatten)]
        source: replay::Source,
        #[command(flatten)]
        place: replay::Place,
    },
    /// Cut a part of a recorded session into a file that plays by itself. Nothing is uploaded.
    ///
    /// Shows everything the part contains and writes it after you type yes. The file is an
    /// asciicast, version 2; "talaria flight replay FILE" plays it. Without a selection it holds
    /// the whole recording.
    Clip {
        #[command(flatten)]
        source: replay::Source,
        #[command(flatten)]
        place: replay::Place,
        #[command(flatten)]
        part: clip::Part,
        #[command(flatten)]
        range: Range,
        /// New file outside the flight store.
        #[arg(
            long,
            visible_alias = "output",
            value_name = "FILE",
            value_parser = crate::args::required_path
        )]
        out: PathBuf,
        /// Write after showing what the part contains, without asking.
        #[arg(long)]
        yes: bool,
    },
    /// Report flight counts, disk usage and configured retention thresholds.
    Status,
    /// Delete inactive flights after checking their locks and pins.
    Purge {
        /// Select all inactive flights regardless of age.
        #[arg(
            long,
            required_unless_present = "older_than",
            conflicts_with = "older_than"
        )]
        all: bool,
        /// Select flights older than a duration such as 7d, 12h or 30m (bare numbers are days).
        #[arg(long,value_parser=parse_age)]
        older_than: Option<u64>,
        /// Report what would be removed.
        #[arg(long)]
        dry_run: bool,
        /// Also select inactive pinned flights.
        #[arg(long)]
        include_pinned: bool,
    },
}

fn parse_age(s: &str) -> Result<u64, &'static str> {
    let (number, scale) = if let Some(n) = s.strip_suffix('h') {
        (n, 3_600_000)
    } else if let Some(n) = s.strip_suffix('m') {
        (n, 60_000)
    } else if let Some(n) = s.strip_suffix('s') {
        (n, 1000)
    } else {
        (s.strip_suffix('d').unwrap_or(s), 86_400_000)
    };
    number
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(scale))
        .ok_or("expected a duration such as 7d or 12h")
}

/// Resolve the flight store folder in precedence order:
/// `--flight-dir`, then `TALARIA_FLIGHT_DIR`, then `[flight] dir`,
/// then `<home>/.talaria/flights`.
pub fn resolve_flight_dir(
    flag: Option<&Path>,
    env: Option<&Path>,
    config_dir: Option<&Path>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    flag.filter(|p| !p.as_os_str().is_empty())
        .or_else(|| env.filter(|p| !p.as_os_str().is_empty()))
        .or_else(|| config_dir.filter(|p| !p.as_os_str().is_empty()))
        .map(Path::to_path_buf)
        .or_else(|| {
            home.filter(|p| !p.as_os_str().is_empty())
                .map(|p| p.join(".talaria").join("flights"))
        })
}

/// Build a ring retention policy from loaded `[flight]` configuration.
pub fn ring_policy(settings: &talaria_app::config::FlightSettings) -> RingPolicy {
    RingPolicy {
        max_bytes: settings.max_bytes,
        max_age_days: settings.max_age_days,
        max_pinned_bytes: settings.max_pinned_bytes,
    }
}

pub fn load_flight_settings(home: Option<&Path>) -> talaria_app::config::FlightSettings {
    crate::startup_config::get_or_load(home).config.flight
}

fn store_root(
    explicit: Option<&Path>,
    config_dir: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf, FlightError> {
    let env_dir = env::var_os("TALARIA_FLIGHT_DIR").map(PathBuf::from);
    resolve_flight_dir(explicit, env_dir.as_deref(), config_dir, home).ok_or(FlightError::Invalid(
        "set --flight-dir, TALARIA_FLIGHT_DIR, [flight] dir, or HOME",
    ))
}

fn recording(root: &Path, select: Select) -> Result<Recording, FlightError> {
    let (dir, m) = query::select(root, select.flight_id.as_deref())?;
    Recording::open(dir, m)
}

const SCRUBBED_NUMERIC_KEYS: &[&str] = &[
    "cols",
    "rows",
    "col",
    "row",
    "len_after",
    "duration_ms",
    "span_ms",
    "chunk_count",
    "byte_count",
    "bytes",
    "count",
    "dropped_count",
    "snapshot_seq",
    "exit_code",
    "http_status",
    "stdout_bytes",
    "stderr_bytes",
    "stdout_total_bytes",
    "stderr_total_bytes",
    "generation",
];

const SCRUBBED_BOOL_KEYS: &[&str] = &[
    "incognito",
    "unexpected",
    "stdout_truncated",
    "stderr_truncated",
    "has_backtrace",
];

const SCRUBBED_STRING_KEYS: &[&str] = &[
    "action",
    "message_kind",
    "overlay",
    "error_kind",
    "role",
    "kind",
    "outcome",
    "level",
    "signal",
    "reason",
];

/// Structural projection written by `flight_recorder::scrub::write_bundle(..., true, ...)`.
/// Never carries `notices`, `blob_refs`, or arbitrary un-allowlisted attributes.
#[derive(Deserialize)]
struct ScrubbedEventRow {
    seq: u64,
    ts_ms: u64,
    #[serde(default)]
    cause_seq: Option<u64>,
    #[serde(default)]
    span_id: Option<u64>,
    event_name: String,
    severity: Severity,
    #[serde(default)]
    attrs: Value,
    #[serde(default)]
    effects: Vec<Value>,
    #[serde(default)]
    errors: Vec<Value>,
    #[serde(default)]
    request_id: Option<String>,
}

fn project_scrubbed_attrs(event_name: &str, raw: &Value) -> Value {
    let mut out = serde_json::Map::new();
    let Some(obj) = raw.as_object() else {
        return Value::Object(out);
    };
    for &key in SCRUBBED_NUMERIC_KEYS {
        if let Some(val) = obj.get(key).filter(|v| v.is_u64() || v.is_i64()) {
            out.insert(key.to_owned(), val.clone());
        }
    }
    if event_name == "wire.http.response"
        && let Some(status) = obj.get("status").filter(|v| v.is_u64())
    {
        out.insert("status".to_owned(), status.clone());
    }
    for &key in SCRUBBED_BOOL_KEYS {
        if let Some(val) = obj.get(key).and_then(Value::as_bool) {
            out.insert(key.to_owned(), Value::Bool(val));
        }
    }
    for &key in SCRUBBED_STRING_KEYS {
        if let Some(val) = obj.get(key).and_then(Value::as_str)
            && scrubbed_value_allowed(event_name, key, val)
        {
            out.insert(key.to_owned(), Value::String(val.to_owned()));
        }
    }
    if event_name == "runtime.panic"
        && let Some(loc) = obj.get("location").and_then(Value::as_object)
        && let (Some(line), Some(column)) = (
            loc.get("line").and_then(Value::as_u64),
            loc.get("column").and_then(Value::as_u64),
        )
    {
        out.insert(
            "location".to_owned(),
            json!({"line": line, "column": column}),
        );
    }
    Value::Object(out)
}

fn project_scrubbed_error(event_name: &str, raw: &Value) -> Option<Value> {
    let obj = raw.as_object()?;
    let mut out = serde_json::Map::new();
    for key in ["code", "status", "line", "column", "span_id"] {
        if let Some(val) = obj.get(key).filter(|v| v.is_u64() || v.is_i64()) {
            out.insert(key.to_owned(), val.clone());
        }
    }
    if let Some(kind) = obj
        .get("kind")
        .and_then(Value::as_str)
        .filter(|kind| scrubbed_value_allowed(event_name, "error_kind", kind))
    {
        out.insert("kind".to_owned(), Value::String(kind.to_owned()));
    }
    if let Some(stack) = obj.get("stack").and_then(Value::as_array) {
        let frames: Vec<Value> = stack
            .iter()
            .filter_map(|frame| {
                let mut f = serde_json::Map::new();
                for key in ["line", "column"] {
                    if let Some(val) = frame.get(key).filter(|v| v.is_u64() || v.is_i64()) {
                        f.insert(key.to_owned(), val.clone());
                    }
                }
                (!f.is_empty()).then_some(Value::Object(f))
            })
            .collect();
        out.insert("stack".to_owned(), Value::Array(frames));
    }
    Some(Value::Object(out))
}

impl From<ScrubbedEventRow> for EventRecord {
    fn from(row: ScrubbedEventRow) -> Self {
        let event_name = if known_event_name(&row.event_name) {
            row.event_name
        } else {
            "unknown".to_owned()
        };
        let attrs = project_scrubbed_attrs(&event_name, &row.attrs);
        let effects = row
            .effects
            .into_iter()
            .filter(|v| v.as_str().is_some_and(scrubbed_effect_allowed))
            .collect();
        let errors = row
            .errors
            .iter()
            .filter_map(|err| project_scrubbed_error(&event_name, err))
            .collect();
        let request_id = row.request_id.filter(|id| {
            id.len() == 64 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        });
        Self {
            seq: row.seq,
            ts_ms: row.ts_ms,
            cause_seq: row.cause_seq,
            span_id: row.span_id,
            event_name,
            severity: row.severity,
            attrs,
            effects,
            notices: Vec::new(),
            errors,
            blob_refs: Vec::new(),
            request_id,
        }
    }
}

/// Open a flight recording for structural commands (`diff`, `to-eval`), accepting both full
/// `EventRecord` streams and content-scrubbed event projections (`bundle --scrub-content`).
///
/// Returns `(recording, is_scrubbed)` where `is_scrubbed` is true when any row used the
/// content-scrubbed projection (omitting `notices` / `blob_refs`).
pub(crate) fn open_structural_recording(
    dir: PathBuf,
    manifest: Manifest,
) -> Result<(Recording, bool), FlightError> {
    let file = dir.as_path().open_file(Path::new("events.jsonl"))?;
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    let mut events = Vec::new();
    let mut truncated_tail = false;
    let mut is_scrubbed = false;

    loop {
        buf.clear();
        if reader.read_until(b'\n', &mut buf)? == 0 {
            break;
        }
        if !buf.ends_with(b"\n") {
            truncated_tail = true;
            break;
        }
        match serde_json::from_slice::<EventRecord>(&buf) {
            Ok(row) => events.push(row),
            Err(full_err) => match serde_json::from_slice::<ScrubbedEventRow>(&buf) {
                Ok(scrubbed) => {
                    is_scrubbed = true;
                    events.push(EventRecord::from(scrubbed));
                }
                Err(_) if reader.fill_buf()?.is_empty() => {
                    truncated_tail = true;
                    break;
                }
                Err(_) => return Err(full_err.into()),
            },
        }
    }

    Ok((
        Recording {
            dir,
            manifest,
            events,
            truncated_tail,
        },
        is_scrubbed,
    ))
}

pub(crate) fn jsonrpc_id_key(id: Option<&Value>) -> Option<String> {
    match id? {
        Value::String(text) if !text.is_empty() => Some(format!("s:{text}")),
        Value::Number(num) => Some(format!("n:{num}")),
        _ => None,
    }
}

pub(crate) fn wire_conn_key(event: &EventRecord) -> String {
    let conn = event
        .attrs
        .get("conn_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let role = event
        .attrs
        .get("role")
        .and_then(Value::as_str)
        .unwrap_or("");
    format!("{conn}\0{role}")
}

fn push_unpacked_frames(raw: Value, out: &mut Vec<Value>) {
    match raw {
        Value::Object(map) => out.push(Value::Object(map)),
        Value::Array(items) => {
            for item in items {
                if item.is_object() {
                    out.push(item);
                }
            }
        }
        _ => {}
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct StreamKey {
    pub session_id: String,
    pub replay_epoch: String,
    pub seq: u64,
}

pub(crate) fn stream_key(frame: &Value) -> Option<StreamKey> {
    if frame.get("method").and_then(Value::as_str) != Some("event") {
        return None;
    }
    let params = frame.get("params")?;
    let session_id = params
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            params
                .pointer("/payload/session_id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        })?;
    let replay_epoch = params
        .get("replay_epoch")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?;
    let seq = params.get("seq").and_then(Value::as_u64)?;
    Some(StreamKey {
        session_id: session_id.to_owned(),
        replay_epoch: replay_epoch.to_owned(),
        seq,
    })
}

/// Per-command replay deduplicator applied only after anchor and scope admission.
#[derive(Debug, Default)]
pub(crate) struct ReplayFilter(HashSet<StreamKey>);

impl ReplayFilter {
    pub(crate) fn admit(&mut self, frame: &Value) -> bool {
        match stream_key(frame) {
            Some(key) => self.0.insert(key),
            None => true,
        }
    }
}

/// Whether a single decoded wire frame carries an error status of its own.
pub(crate) fn frame_is_error(frame: &Value) -> bool {
    if frame.get("error").is_some_and(|v| !v.is_null()) {
        return true;
    }
    if frame.get("method").and_then(Value::as_str) != Some("event") {
        return false;
    }
    let Some(params) = frame.get("params") else {
        return false;
    };
    let kind = params.get("type").and_then(Value::as_str);
    let payload = params.get("payload").unwrap_or(&Value::Null);
    match kind {
        Some("tool.complete") => payload.get("is_error").and_then(Value::as_bool) == Some(true),
        Some("message.complete") => {
            payload.get("status").and_then(Value::as_str) == Some("error")
                || payload.get("outcome").and_then(Value::as_str) == Some("failed")
        }
        Some("error") => true,
        _ => false,
    }
}

pub(crate) fn row_has_error(event: &EventRecord) -> bool {
    matches!(event.severity, Severity::Error | Severity::Fatal)
        || !event.errors.is_empty()
        || event.attrs.get("error_kind").is_some()
}

/// True when a recorded row carries a row-level error that no individual frame accounts for.
pub(crate) fn unattributed_row_error(event: &EventRecord, frames: &[Value]) -> bool {
    row_has_error(event) && !frames.iter().any(frame_is_error)
}

pub(crate) struct RecordingFrames {
    pub rows: Vec<Vec<Value>>,
    /// Row and frame indices where only the earlier replay request identified the session.
    inherited_sessions: HashSet<(usize, usize)>,
}

impl RecordingFrames {
    /// A fork anchor must identify its session on the recorded wire row itself.
    pub(crate) fn explicit_frames(&self, row: usize) -> impl Iterator<Item = &Value> {
        self.rows[row]
            .iter()
            .enumerate()
            .filter_map(move |(index, frame)| {
                (!self.inherited_sessions.contains(&(row, index))).then_some(frame)
            })
    }
}

/// Resolve every recorded wire frame across `recording.events` in arrival order without deleting
/// any frame:
/// - reads inline objects and JSON-RPC batch arrays from `attrs["frame"]`;
/// - verifies SHA-256 digests via `flight_recorder::blobs::read` for blob-backed objects and
///   batch arrays;
/// - unpacks nested gateway events inside `session.events.since` replies (when not truncated or
///   requiring a snapshot).
///
/// Commands apply [`ReplayFilter`] only after anchor and scope selection.
pub(crate) fn resolve_recording_frames(
    recording: &Recording,
) -> Result<RecordingFrames, FlightCmdError> {
    let blobs_dir = recording.dir.join("blobs");
    let mut since_req_sessions: HashMap<(String, String), String> = HashMap::new();
    let mut resolved = Vec::with_capacity(recording.events.len());
    let mut inherited_sessions = HashSet::new();

    for event in &recording.events {
        if !matches!(
            event.event_name.as_str(),
            "wire.ws.inbound" | "wire.ws.outbound"
        ) {
            resolved.push(Vec::new());
            continue;
        }

        let mut raw_frames = Vec::new();
        if let Some(frame) = event
            .attrs
            .get("frame")
            .filter(|v| v.is_object() || v.is_array())
        {
            push_unpacked_frames(frame.clone(), &mut raw_frames);
        } else if !event.blob_refs.is_empty() {
            for digest in &event.blob_refs {
                let bytes = flight_recorder::blobs::read(&blobs_dir, digest)?;
                if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
                    push_unpacked_frames(value, &mut raw_frames);
                }
            }
        }

        let conn_key = wire_conn_key(event);
        if event.event_name == "wire.ws.outbound" {
            for frame in &raw_frames {
                if let Some(id_key) = jsonrpc_id_key(frame.get("id")) {
                    let key = (conn_key.clone(), id_key);
                    if frame.get("method").and_then(Value::as_str) == Some("session.events.since")
                        && let Some(sid) = frame
                            .pointer("/params/session_id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                    {
                        since_req_sessions.insert(key, sid.to_owned());
                    } else {
                        since_req_sessions.remove(&key);
                    }
                }
            }
            resolved.push(raw_frames);
            continue;
        }

        let is_since_attr =
            event.attrs.get("method").and_then(Value::as_str) == Some("session.events.since");
        let mut unpacked = Vec::with_capacity(raw_frames.len());
        for frame in raw_frames {
            let req_sid = jsonrpc_id_key(frame.get("id"))
                .and_then(|id_key| since_req_sessions.remove(&(conn_key.clone(), id_key)));
            if let Some(result) = frame.get("result").filter(|v| v.is_object())
                && let Some(events_arr) = result.get("events").and_then(Value::as_array)
                && (is_since_attr
                    || req_sid.is_some()
                    || events_arr
                        .iter()
                        .any(|item| item.get("type").and_then(Value::as_str).is_some()))
            {
                let truncated = result.get("truncated").and_then(Value::as_bool) == Some(true);
                let snapshot_required =
                    result.get("snapshot_required").and_then(Value::as_bool) == Some(true);
                if truncated || snapshot_required || events_arr.is_empty() {
                    unpacked.push(frame);
                    continue;
                }
                let result_epoch = result
                    .get("replay_epoch")
                    .or_else(|| result.get("epoch"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty());
                let result_sid = result
                    .get("session_id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty());
                for item in events_arr {
                    let Some(mut obj) = item.as_object().cloned() else {
                        continue;
                    };
                    if obj.get("type").and_then(Value::as_str).is_none() {
                        continue;
                    }
                    if obj
                        .get("replay_epoch")
                        .and_then(Value::as_str)
                        .is_none_or(str::is_empty)
                        && let Some(epoch) = result_epoch
                    {
                        obj.insert("replay_epoch".into(), Value::String(epoch.to_owned()));
                    }
                    if obj
                        .get("session_id")
                        .and_then(Value::as_str)
                        .is_none_or(str::is_empty)
                        && item
                            .pointer("/payload/session_id")
                            .and_then(Value::as_str)
                            .is_none_or(str::is_empty)
                        && let Some(sid) = result_sid.or(req_sid.as_deref())
                    {
                        if result_sid.is_none() {
                            inherited_sessions.insert((resolved.len(), unpacked.len()));
                        }
                        obj.insert("session_id".into(), Value::String(sid.to_owned()));
                    }
                    let wrapped = json!({
                        "jsonrpc": "2.0",
                        "method": "event",
                        "params": Value::Object(obj),
                    });
                    unpacked.push(wrapped);
                }
                continue;
            }

            unpacked.push(frame);
        }
        resolved.push(unpacked);
    }

    Ok(RecordingFrames {
        rows: resolved,
        inherited_sessions,
    })
}

fn output_path(root: &Path, path: &Path) -> Result<PathBuf, FlightError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    let name = path
        .file_name()
        .ok_or(FlightError::Invalid("expected a new output path"))?;
    let dest = parent.join(name);
    if dest.starts_with(root.canonicalize()?) {
        return Err(FlightError::Invalid(
            "choose an output path outside the flight store",
        ));
    }
    Ok(dest)
}

fn write_new(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> Result<(), FlightError>,
) -> Result<(), FlightError> {
    if path.try_exists()? {
        return Err(FlightError::Invalid("output file already exists"));
    }
    let mut temp = tempfile::NamedTempFile::new_in(
        path.parent()
            .ok_or(FlightError::Invalid("missing output parent"))?,
    )?;
    write(temp.as_file_mut())?;
    temp.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

fn show(
    out: &mut impl Write,
    title: &str,
    value: &Value,
    json_mode: bool,
) -> Result<(), FlightError> {
    if json_mode {
        serde_json::to_writer(&mut *out, value)?;
        writeln!(out)?;
    } else {
        writeln!(out, "## {title}\n")?;
        if let Some(fields) = value.as_object() {
            for (name, field) in fields {
                writeln!(
                    out,
                    "    {}: {}",
                    name.replace('_', " "),
                    crate::terminal_text(&field.to_string())
                )?;
            }
        }
    }
    Ok(())
}

fn show_list(
    out: &mut impl Write,
    root: &Path,
    limit: Option<usize>,
    all: bool,
    json_mode: bool,
) -> Result<(), FlightError> {
    let (total, mut rows) = query::list(root, limit.unwrap_or(if all { usize::MAX } else { 20 }))?;
    if limit.is_none() && !all {
        // 20 rows of at most 384 bytes leave room for counts and separators within 1,999 tokens.
        for row in &mut rows {
            if row.to_string().len() > 384 {
                *row = json!({
                    "flight_id":row["flight_id"], "started_at_ms":row["started_at_ms"],
                    "event_count":row["event_count"], "first_error_seq":row["first_error_seq"],
                    "pinned":row["pinned"], "active":row["active"], "details_omitted":true
                });
            }
        }
    }
    let omitted = total - rows.len();
    if json_mode {
        serde_json::to_writer(
            &mut *out,
            &json!({"flights":rows,"total":total,"omitted":omitted}),
        )?;
        writeln!(out)?;
    } else {
        writeln!(out, "{} of {total} flights ({omitted} omitted)", rows.len())?;
        for row in rows {
            let state = if row["active"] == true {
                "active"
            } else if row["pinned"] == true {
                "pinned"
            } else {
                "inactive"
            };
            let command = row
                .get("command")
                .map(Value::to_string)
                .unwrap_or_else(|| "(details omitted)".into());
            writeln!(
                out,
                "    {}  {}  {} events  {}",
                row["flight_id"].as_str().unwrap_or_default(),
                command,
                row["event_count"],
                state
            )?;
        }
    }
    Ok(())
}

fn execute(cli: Flight) -> Result<ExitCode, FlightCmdError> {
    if matches!(cli.command, Command::Report { yes: false, .. })
        && (!io::stdin().is_terminal() || !io::stdout().is_terminal())
    {
        eprintln!("talaria flight report needs a terminal to confirm. Use --yes in a script.");
        return Ok(ExitCode::from(2));
    }
    if matches!(cli.command, Command::Clip { yes: false, .. })
        && (!io::stdin().is_terminal() || !io::stdout().is_terminal())
    {
        eprintln!("talaria flight clip needs a terminal to confirm. Use --yes in a script.");
        return Ok(ExitCode::from(2));
    }
    let home = env::var_os("HOME").map(PathBuf::from);
    let loaded = crate::startup_config::get_or_load(home.as_deref());
    let settings = &loaded.config.flight;
    let root = store_root(
        cli.flight_dir.as_deref(),
        settings.dir.as_deref(),
        home.as_deref(),
    )?;
    let policy = ring_policy(settings);
    if let Command::Fork {
        select,
        at_turn,
        at_seq,
        at_mark,
        model,
        open,
        profile,
    } = cli.command
    {
        let (dir, manifest) = query::select(&root, select.flight_id.as_deref())?;
        let options = ForkOptions {
            at_turn,
            at_seq,
            at_mark,
            model,
            open,
            profile,
        };
        let outcome = flight_fork::run_fork(&dir, manifest, &options)?;
        if open {
            let launch = flight_fork::open_child_launch(&outcome)?;
            return Ok(crate::run::run(launch));
        }
        let mut out = io::stdout().lock();
        show(&mut out, "Flight fork", &outcome.to_json(), cli.json)?;
        return Ok(ExitCode::SUCCESS);
    }
    if let Command::Replay { source, place } = &cli.command {
        return replay::run(&root, source, place, settings);
    }
    let mut out = io::stdout().lock();
    let (title, value) = match cli.command {
        Command::Fork { .. } | Command::Replay { .. } => unreachable!(),
        Command::Clip {
            source,
            place,
            part,
            range,
            out: path,
            yes,
        } => {
            let part = clip::Wanted { place, part, range };
            return clip::run(&mut out, &root, &source, &part, &path, yes, settings);
        }
        Command::Report {
            select,
            output,
            yes,
        } => {
            return report::run(&mut out, &root, select, output, yes, &loaded);
        }
        Command::Ls { limit, all } => {
            show_list(&mut out, &root, limit, all, cli.json)?;
            return Ok(ExitCode::SUCCESS);
        }
        Command::Status => ("Flight store", query::status(&root, policy)?),
        Command::Summary(select) => {
            let (dir, m) = query::select(&root, select.flight_id.as_deref())?;
            ("Flight summary", query::summary(&dir, &m)?)
        }
        Command::Causal {
            select,
            focus,
            budget,
        } => {
            let r = recording(&root, select)?;
            let anchor = r.anchor(focus.anchor()?.unwrap_or(Anchor::Last))?;
            let text = query::report(&r, &r.causal(anchor), budget.max_tokens, cli.json)?;
            out.write_all(text.as_bytes())?;
            return Ok(ExitCode::SUCCESS);
        }
        Command::Slice {
            select,
            range,
            focus,
            budget,
        } => {
            let r = recording(&root, select)?;
            let indices = r.focused_window(&range.window(), focus.anchor()?)?;
            let text = query::report(&r, &indices, budget.max_tokens, cli.json)?;
            out.write_all(text.as_bytes())?;
            return Ok(ExitCode::SUCCESS);
        }
        Command::Tail {
            select,
            once,
            limit,
            follow_ms,
            cast,
        } => {
            let (dir, _) = query::select(&root, select.flight_id.as_deref())?;
            query::tail(
                &dir,
                TailOptions {
                    once,
                    limit,
                    follow: follow_ms.map(Duration::from_millis),
                    cast,
                },
                |row| {
                    if !cli.json {
                        write!(out, "    ")?;
                    }
                    serde_json::to_writer(&mut out, &row)?;
                    writeln!(out)?;
                    Ok(out.flush()?)
                },
            )?;
            return Ok(ExitCode::SUCCESS);
        }
        Command::Purge {
            older_than,
            dry_run,
            include_pinned,
            ..
        } => {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            (
                "Flight purge",
                query::purge(
                    &root,
                    older_than.map(|age| now.saturating_sub(age)),
                    include_pinned,
                    dry_run,
                )?,
            )
        }
        Command::Export { select, output, .. } => {
            let r = recording(&root, select)?;
            let trace = perfetto::trace(&r.manifest, &r.events, &TALARIA_SCRUB_ALLOWLIST);
            if let Some(path) = output {
                let dest = output_path(&root, &path)?;
                write_new(&dest, |file| Ok(serde_json::to_writer(file, &trace)?))?;
                ("Trace export", json!({"output":dest}))
            } else {
                show(&mut out, "Trace", &trace, true)?;
                return Ok(ExitCode::SUCCESS);
            }
        }
        Command::Bundle {
            select,
            scrub_content,
            output,
        } => {
            let r = recording(&root, select)?;
            let path = output
                .unwrap_or_else(|| PathBuf::from(format!("{}.json.gz", r.manifest.flight_id)));
            let dest = output_path(&root, &path)?;
            write_new(&dest, |file| {
                scrub::write_bundle(
                    &r.dir,
                    &r.manifest,
                    &r.events,
                    r.truncated_tail,
                    scrub_content,
                    &TALARIA_SCRUB_ALLOWLIST,
                    file,
                )
            })?;
            (
                "Flight archive",
                json!({"output":dest,"scrub_content":scrub_content,"truncated_tail":r.truncated_tail}),
            )
        }
        Command::ToFixture {
            select,
            focus,
            range,
            output,
        } => {
            let r = recording(&root, select)?;
            let window = r.focused_window(&range.window(), focus.anchor()?)?;
            let selected: HashSet<_> = window.into_iter().collect();
            let events = r
                .events
                .into_iter()
                .enumerate()
                .filter_map(|(i, e)| selected.contains(&i).then_some(e))
                .collect::<Vec<_>>();
            let dest = output_path(&root, &output)?;
            if let Ok(meta) = dest.symlink_metadata()
                && (!meta.is_dir() || dest.read_dir()?.next().is_some())
            {
                return Err(FlightError::Invalid("fixture directory must be new or empty").into());
            }
            let report = fixture::compile(
                &r.dir,
                &r.manifest,
                &events,
                &dest,
                &TALARIA_SCRUB_ALLOWLIST,
                &TalariaFixtureHarness,
            )?;
            (
                "Regression fixture",
                json!({"output":dest,"fixture":report,"truncated_tail":r.truncated_tail}),
            )
        }
        Command::Diff {
            flight_a,
            flight_b,
            include_content,
        } => {
            let (dir_a, manifest_a) = query::select(&root, Some(&flight_a))?;
            let (dir_b, manifest_b) = query::select(&root, Some(&flight_b))?;
            let (rec_a, scrubbed_a) = open_structural_recording(dir_a, manifest_a)?;
            let (rec_b, scrubbed_b) = open_structural_recording(dir_b, manifest_b)?;
            let allow_content = include_content && !scrubbed_a && !scrubbed_b;
            let report = flight_diff::compare(&rec_a, &rec_b, allow_content)?;
            if cli.json {
                serde_json::to_writer(&mut out, &report.json)?;
                writeln!(out)?;
            } else {
                out.write_all(report.markdown.as_bytes())?;
            }
            return Ok(ExitCode::SUCCESS);
        }
        Command::ToEval {
            select,
            around_error,
            at_mark,
            range,
            scrub_content,
            output,
        } => {
            let (dir, manifest) = query::select(&root, select.flight_id.as_deref())?;
            let (r, is_scrubbed) = open_structural_recording(dir, manifest)?;
            let effective_scrub = scrub_content || is_scrubbed;
            let dest = output_path(&root, &output)?;
            let cases = flight_eval::build_cases(
                &r,
                &EvalOptions {
                    around_error,
                    at_mark: at_mark.as_deref(),
                    from_seq: range.from_seq,
                    to_seq: range.to_seq,
                    from_ms: range.from_ms,
                    to_ms: range.to_ms,
                    turn: range.turn.as_deref(),
                    scrub_content: effective_scrub,
                },
            )?;
            write_new(&dest, |file| flight_eval::write_jsonl(file, &cases))?;
            (
                "Evaluation export",
                json!({
                    "output": dest,
                    "cases": cases.len(),
                    "scrub_content": effective_scrub,
                    "truncated_tail": r.truncated_tail,
                }),
            )
        }
    };
    show(&mut out, title, &value, cli.json)?;
    Ok(ExitCode::SUCCESS)
}

/// Prints the help a command line asks for and returns the exit code. `None` when the line
/// asks for anything else.
pub fn help(args: &[String]) -> Option<ExitCode> {
    crate::args::is_help(&Flight::try_parse_from(args)).then(|| run(args))
}

pub fn run(args: &[String]) -> ExitCode {
    let cli = match Flight::try_parse_from(args) {
        Ok(cli) => cli,
        Err(error) => {
            let code = error.exit_code();
            let _ = error.print();
            return ExitCode::from(code as u8);
        }
    };
    match execute(cli) {
        Ok(code) => code,
        Err(FlightCmdError::Flight(FlightError::Io(e)))
            if e.kind() == io::ErrorKind::BrokenPipe =>
        {
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("talaria flight: {}", crate::terminal_text(&e.to_string()));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flight_allowlist::vocabulary_audit;
    use flate2::read::GzDecoder;
    use flight_recorder::{FlightMode, Geometry};

    fn test_manifest(event_count: u64) -> Manifest {
        Manifest {
            schema_version: 1,
            flight_id: "00000000000000000000000000000001".into(),
            parent_flight_id: None,
            seat: None,
            command: "talaria".into(),
            mode: FlightMode::Full,
            started_at_ms: 1_000,
            ended_at_ms: Some(2_000),
            app_name: "talaria".into(),
            app_version: "0.9.5".into(),
            git_commit: None,
            terminal: Geometry::default(),
            exit_code: Some(0),
            pinned: false,
            pin_reasons: vec![],
            dropped_events: 0,
            event_count,
            first_error_seq: None,
            marks: vec![],
        }
    }

    #[tokio::test(start_paused = true)]
    async fn report_short_bound_replaces_only_the_doctor_section() {
        use std::os::unix::{fs::PermissionsExt, net::UnixListener};

        let home = tempfile::tempdir().unwrap();
        fs::set_permissions(home.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let path = home.path().join("gateway.sock");
        let _silent = UnixListener::bind(&path).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
        let recording = Recording {
            dir: home.path().to_owned(),
            manifest: test_manifest(0),
            events: vec![],
            truncated_tail: false,
        };
        let settings = talaria_app::config::parse("[flight]\nunknown = true");
        let doc = report::gather(
            recording,
            &settings,
            Some(home.path()),
            Duration::from_millis(1),
        )
        .await
        .unwrap();
        assert_eq!(doc["doctor"], json!({"unavailable": "timeout"}));
        assert_eq!(doc["format"], "talaria.flight-report.v1");
        assert!(doc["summary"].as_str().unwrap().contains("no error"));
        assert_eq!(
            doc["generated_by"]["build_commit"],
            env!("TALARIA_BUILD_COMMIT")
        );
        assert_eq!(doc["system"]["os"], env::consts::OS);
        assert!(doc["terminal"].get("columns").is_some());
        assert_eq!(doc["config"]["notices"].as_array().unwrap().len(), 1);
        assert_eq!(doc["flight"]["recorded_by"]["talaria_version"], "0.9.5");
        assert_eq!(doc["flight"]["mode"], "full");
        assert_eq!(doc["flight"]["error_kinds"], json!([]));
        assert_eq!(doc["flight"]["bundle"]["scrub_content"], true);
        let sizes = doc["sizes"].as_object().unwrap();
        assert_eq!(sizes.len(), 6);
        for (section, bytes) in sizes {
            assert_eq!(*bytes, serde_json::to_vec(&doc[section]).unwrap().len());
        }
    }

    fn record(
        seq: u64,
        event_name: &str,
        attrs: Value,
        effects: Vec<Value>,
        errors: Vec<Value>,
    ) -> EventRecord {
        EventRecord {
            seq,
            ts_ms: 1_000 + seq,
            cause_seq: None,
            span_id: None,
            event_name: event_name.into(),
            severity: Severity::Info,
            attrs,
            effects,
            notices: vec![],
            errors,
            blob_refs: vec![],
            request_id: None,
        }
    }

    #[test]
    fn failure_card_kind_survives_recording_and_scrubbing() {
        use flight_recorder::{FlightConfig, FlightWriter};
        use hermes_client::{Generation, Inbound, InboundEvent, liveness::LinkEvent};
        use hermes_contract::events::EventFrame;
        use talaria_app::app::{AppMessage, AppState, apply_without_screen};
        use talaria_app::sessions::OpenedSession;
        use talaria_core::session::{ErrorKind, failure_card};

        // The transport installs a single process-wide writer. Give each mode its own process.
        const MODE: &str = "TALARIA_TEST_FAILURE_CARD_MODE";
        let mode = match env::var(MODE).as_deref() {
            Ok("full") => FlightMode::Full,
            Ok("metadata") => FlightMode::Metadata,
            _ => {
                for mode in ["full", "metadata"] {
                    let child = std::process::Command::new(env::current_exe().unwrap())
                        .args([
                            "--exact",
                            "flight::tests::failure_card_kind_survives_recording_and_scrubbing",
                            "--nocapture",
                        ])
                        .env(MODE, mode)
                        .output()
                        .unwrap();
                    assert!(
                        child.status.success()
                            && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
                        "{mode}: {child:?}"
                    );
                }
                return;
            }
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _guard = runtime.enter();
        let dir = tempfile::tempdir().unwrap();
        let writer = std::sync::Arc::new(FlightWriter::open(
            dir.path(),
            FlightConfig {
                mode,
                ..FlightConfig::for_app("talaria", "test")
            },
        ));
        hermes_client::record::install_flight(std::sync::Arc::downgrade(&writer));
        let mut expected = Vec::new();
        for layer in ["provider", "private-peer-value"] {
            let mut state = AppState::new("fixture");
            let opened = OpenedSession::from_snapshot(
                serde_json::from_str(include_str!(
                    "../../talaria-app/tests/data/running_turn.json"
                ))
                .unwrap(),
            );
            let raw = json!({"session_id":opened.session_id,"replay_epoch":"epoch-1","seq":7,
                "authority_epoch":1,"execution_generation":opened.execution_generation,
                "type":"message.complete","payload":{"status":"error","error":"private-notice-marker",
                "error_surface":{"layer":layer,"code":"busy","retryable":true}}});
            state.opened = Some(opened);
            apply_without_screen(
                &mut state,
                AppMessage::Link(LinkEvent::Inbound {
                    item: Inbound::Event(InboundEvent {
                        generation: Generation(1),
                        frame: EventFrame::from_params(&raw).unwrap(),
                        raw,
                    }),
                    replayed: false,
                }),
            );
            let session = &state.opened.as_ref().unwrap().state;
            if layer == "provider" {
                let card = failure_card(session).unwrap();
                assert_eq!(card.detail, "private-notice-marker");
                assert_eq!(card.kind, ErrorKind::ProviderUnavailable);
                expected.push(card.kind.as_str());
            } else {
                assert!(failure_card(session).is_none());
                expected.push(ErrorKind::from_wire(layer).as_str());
            }
        }
        writer.finish(0).unwrap();
        let (path, manifest) = query::select(dir.path(), writer.id()).unwrap();
        let recording = Recording::open(path, manifest).unwrap();
        let notices: Vec<_> = recording
            .events
            .iter()
            .filter(|e| e.event_name == "app.notice")
            .collect();
        assert_eq!(
            notices
                .iter()
                .map(|e| e.attrs["error_kind"].as_str().unwrap())
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(
            notices[0]
                .attrs
                .to_string()
                .contains("private-notice-marker"),
            mode == FlightMode::Full
        );
        let mut gz = Vec::new();
        scrub::write_bundle(
            &recording.dir,
            &recording.manifest,
            &recording.events,
            false,
            true,
            &TALARIA_SCRUB_ALLOWLIST,
            &mut gz,
        )
        .unwrap();
        let bundle: Value = serde_json::from_reader(GzDecoder::new(gz.as_slice())).unwrap();
        let kinds: Vec<_> = bundle["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["event_name"] == "app.notice")
            .map(|e| e["attrs"]["error_kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, expected);
        assert!(!bundle.to_string().contains("private-notice-marker"));
        assert!(!bundle.to_string().contains("private-peer-value"));
    }

    #[test]
    fn scrubbed_vocabulary_is_subset_of_recorder_scrub() {
        let audit = vocabulary_audit();
        // Each literal is also exercised through the real export below.
        for kind in [
            "submit_not_sent",
            "submit_outcome_unknown",
            "provider_unavailable",
            "session_gone",
            "unknown",
        ] {
            assert!(audit.error_kinds.contains(&kind), "reader missing {kind}");
        }
        assert!(audit.effect_kinds.contains(&"failure_notice"));
        let mut events = Vec::new();
        let mut seq = 0u64;
        let mut push = |name: &str, attrs: Value, effects: Vec<Value>, errors: Vec<Value>| {
            seq += 1;
            events.push(record(seq, name, attrs, effects, errors));
        };

        for &name in &audit.event_names {
            push(name, json!({}), vec![], vec![]);
        }
        for (key, values) in [
            ("action", &audit.actions),
            ("message_kind", &audit.message_kinds),
            ("overlay", &audit.overlays),
            ("error_kind", &audit.error_kinds),
            ("role", &audit.roles),
            ("kind", &audit.kinds),
            ("outcome", &audit.outcomes),
            ("level", &audit.levels),
            ("signal", &audit.signals),
        ] {
            for &value in values {
                push("app.message", json!({ key: value }), vec![], vec![]);
            }
        }
        for (event_name, values) in [
            ("screen.keyframe", &audit.screen_reasons),
            ("wire.ws.disconnect", &audit.disconnect_reasons),
            ("proc.stop", &audit.stop_reasons),
        ] {
            for &reason in values {
                push(event_name, json!({ "reason": reason }), vec![], vec![]);
            }
        }
        for &effect in &audit.effect_kinds {
            push("app.message", json!({}), vec![json!(effect)], vec![]);
        }
        for &err_kind in &audit.error_kinds {
            push(
                "app.message",
                json!({}),
                vec![],
                vec![json!({ "kind": err_kind })],
            );
        }

        let dir = tempfile::TempDir::new().unwrap();
        let manifest = test_manifest(events.len() as u64);
        let mut gz = Vec::new();
        scrub::write_bundle(
            dir.path(),
            &manifest,
            &events,
            false,
            true,
            &TALARIA_SCRUB_ALLOWLIST,
            &mut gz,
        )
        .expect("write scrubbed bundle");

        let bundle: Value = serde_json::from_reader(GzDecoder::new(gz.as_slice())).unwrap();
        let scrubbed_events = bundle["events"].as_array().unwrap();
        assert_eq!(scrubbed_events.len(), events.len());

        for (orig, scrubbed) in events.iter().zip(scrubbed_events.iter()) {
            assert_eq!(
                scrubbed["event_name"].as_str(),
                Some(orig.event_name.as_str()),
                "event_name {} was not accepted by flight-recorder scrub",
                orig.event_name
            );
            if let Some(orig_attrs) = orig.attrs.as_object() {
                for (k, v) in orig_attrs {
                    assert_eq!(
                        scrubbed["attrs"].get(k),
                        Some(v),
                        "attr {k}={v} on {} was not accepted by flight-recorder scrub",
                        orig.event_name
                    );
                }
            }
            if !orig.effects.is_empty() {
                assert_eq!(
                    scrubbed["effects"].as_array().map(Vec::as_slice),
                    Some(orig.effects.as_slice()),
                    "effect {:?} was not accepted by flight-recorder scrub",
                    orig.effects
                );
            }
            if !orig.errors.is_empty() {
                assert_eq!(
                    scrubbed["errors"].as_array().map(Vec::as_slice),
                    Some(orig.errors.as_slice()),
                    "error {:?} was not accepted by flight-recorder scrub",
                    orig.errors
                );
            }
        }

        // Verify unknown / mismatched vocabulary entries are rejected by ScrubbedEventRow projection.
        let crafted: ScrubbedEventRow = serde_json::from_value(json!({
            "seq": 1,
            "ts_ms": 1001,
            "event_name": "freeform.custom.event",
            "severity": "info",
            "attrs": {
                "message_kind": "freeform-secret-kind",
                "action": "freeform-action",
                "reason": "startup",
                "overlay": "not-an-overlay",
                "role": "not-a-role",
                "kind": "not-a-kind",
                "outcome": "not-an-outcome",
                "level": "trace",
                "signal": "SIGFOO",
                "error_kind": "made_up_error"
            },
            "effects": ["not_an_effect", "submit"],
            "errors": [{"kind": "made_up_error", "code": 42}],
            "request_id": "raw-unhashed-secret-id"
        }))
        .unwrap();
        let projected = EventRecord::from(crafted);
        assert_eq!(projected.event_name, "unknown");
        assert_eq!(projected.attrs, json!({}));
        assert_eq!(projected.effects, vec![json!("submit")]);
        assert_eq!(projected.errors, vec![json!({"code": 42})]);
        assert!(projected.request_id.is_none());

        // Event-specific reason gating: "heartbeat_timeout" is valid on wire.ws.disconnect,
        // never on screen.keyframe or app.message.
        assert!(scrubbed_value_allowed(
            "wire.ws.disconnect",
            "reason",
            "heartbeat_timeout"
        ));
        assert!(!scrubbed_value_allowed(
            "screen.keyframe",
            "reason",
            "heartbeat_timeout"
        ));
        assert!(!scrubbed_value_allowed("app.message", "reason", "startup"));
        assert!(scrubbed_value_allowed(
            "screen.keyframe",
            "reason",
            "startup"
        ));
        assert!(scrubbed_value_allowed("proc.stop", "reason", "timeout"));
        assert!(!scrubbed_value_allowed(
            "wire.ws.disconnect",
            "reason",
            "timeout"
        ));
    }
}
