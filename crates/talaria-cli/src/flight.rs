//! Dispatch local inspection before the session or any runtime recorder is started.
use crate::{
    flight_allowlist::TALARIA_SCRUB_ALLOWLIST,
    flight_diff,
    flight_eval::{self, EvalOptions},
    flight_fork::{self, ForkOptions},
    flight_harness::TalariaFixtureHarness,
};
use clap::{Args, Parser, Subcommand};
use flight_recorder::{
    BundleFiles, EventRecord, FlightError, Manifest, RingPolicy, Severity, fixture, perfetto,
    query::{self, Anchor, Recording, TailOptions, Window},
    scrub,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::HashSet,
    env, fmt, fs,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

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

pub(crate) fn load_flight_settings(home: Option<&Path>) -> talaria_app::config::FlightSettings {
    home.filter(|p| !p.as_os_str().is_empty())
        .map(talaria_app::config::load_user_config)
        .map(|loaded| loaded.config.flight)
        .unwrap_or_default()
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
    notices: Vec<Value>,
    #[serde(default)]
    errors: Vec<Value>,
    #[serde(default)]
    blob_refs: Vec<String>,
    #[serde(default)]
    request_id: Option<String>,
}

impl From<ScrubbedEventRow> for EventRecord {
    fn from(row: ScrubbedEventRow) -> Self {
        Self {
            seq: row.seq,
            ts_ms: row.ts_ms,
            cause_seq: row.cause_seq,
            span_id: row.span_id,
            event_name: row.event_name,
            severity: row.severity,
            attrs: row.attrs,
            effects: row.effects,
            notices: row.notices,
            errors: row.errors,
            blob_refs: row.blob_refs,
            request_id: row.request_id,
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

/// Resolve a recorded wire frame from inline `attrs["frame"]` or a digest-referenced blob in
/// `<recording_dir>/blobs/<digest>`, verifying the SHA-256 digest via `flight_recorder::blobs`.
pub(crate) fn resolve_wire_frame<'a>(
    recording_dir: &Path,
    event: &'a EventRecord,
) -> Result<Option<Cow<'a, Value>>, FlightCmdError> {
    if !matches!(
        event.event_name.as_str(),
        "wire.ws.inbound" | "wire.ws.outbound"
    ) {
        return Ok(None);
    }
    if let Some(frame) = event.attrs.get("frame").filter(|value| value.is_object()) {
        return Ok(Some(Cow::Borrowed(frame)));
    }
    if event.blob_refs.is_empty() {
        return Ok(None);
    }
    let blobs_dir = recording_dir.join("blobs");
    for digest in &event.blob_refs {
        let bytes = flight_recorder::blobs::read(&blobs_dir, digest)?;
        if let Ok(value) = serde_json::from_slice::<Value>(&bytes)
            && value.is_object()
        {
            return Ok(Some(Cow::Owned(value)));
        }
    }
    Ok(None)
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
    let home = env::var_os("HOME").map(PathBuf::from);
    let settings = load_flight_settings(home.as_deref());
    let root = store_root(
        cli.flight_dir.as_deref(),
        settings.dir.as_deref(),
        home.as_deref(),
    )?;
    let policy = ring_policy(&settings);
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
    let mut out = io::stdout().lock();
    let (title, value) = match cli.command {
        Command::Fork { .. } => unreachable!(),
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
