//! Command line grammar. Bench flags are listed for help; the binary handles them first.

use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use clap::{ColorChoice, CommandFactory, Parser};

use talaria_app::bg::explicit_slug;
use talaria_app::launch::{Launch, StartMode, UsageError, new_session_options, parse_effort};

// The binary enables capture before dispatch. Library callers and command parsers stay inert.
static CAPTURE_ENABLED: OnceLock<bool> = OnceLock::new();
static INVOCATION: OnceLock<Arc<flight_recorder::FlightWriter>> = OnceLock::new();

pub fn enable_flight_capture(enabled: bool) {
    let _ = CAPTURE_ENABLED.set(enabled);
}

/// Called by each entry point only after its command-line grammar has accepted the invocation.
pub fn start_flight(command: &'static str) {
    if command == "talaria" {
        crate::startup_config::remember_interactive();
    }
    if CAPTURE_ENABLED.get() != Some(&true) || INVOCATION.get().is_some() {
        return;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let settings = crate::flight::load_flight_settings(home.as_deref());
    if settings.mode == flight_recorder::FlightMode::Off {
        return;
    }
    let env_dir = std::env::var_os("TALARIA_FLIGHT_DIR").map(PathBuf::from);
    let Some(root) = crate::flight::resolve_flight_dir(
        None,
        env_dir.as_deref(),
        settings.dir.as_deref(),
        home.as_deref(),
    ) else {
        return;
    };
    let writer = Arc::new(flight_recorder::FlightWriter::open(
        &root,
        flight_recorder::FlightConfig {
            app_name: "talaria".into(),
            app_version: env!("CARGO_PKG_VERSION").into(),
            command: command.into(),
            mode: settings.mode,
            cast: settings.cast,
            terminal: std::io::stdout()
                .is_terminal()
                .then(talaria_tui::terminal::terminal_size)
                .and_then(Result::ok)
                .map(|(cols, rows)| flight_recorder::Geometry { cols, rows })
                .unwrap_or_default(),
            parent_flight_id: std::env::var("TALARIA_PARENT_FLIGHT_ID").ok(),
            seat: std::env::var("HC_TERMINAL_ID").ok(),
            ring: crate::flight::ring_policy(&settings),
            ..Default::default()
        },
    ));
    hermes_client::record::install_flight(Arc::downgrade(&writer));
    writer.enqueue(flight_recorder::FlightRedactor::event(
        flight_recorder::Event::new("invocation.started"),
        writer.mode(),
    ));
    let _ = INVOCATION.set(writer);
}

pub fn finish_flight(exit: std::process::ExitCode) {
    if let Some(writer) = INVOCATION.get() {
        // ExitCode is opaque. Match the byte codes returned by the command entry points.
        let code = (0..=u8::MAX)
            .find(|c| std::process::ExitCode::from(*c) == exit)
            .unwrap_or(1);
        let ring_warning = if matches!(code, 129 | 130 | 143) {
            writer.finish_signal_within(i32::from(code), std::time::Duration::from_millis(250));
            None
        } else {
            writer
                .finish(i32::from(code))
                .ok()
                .and_then(|report| report.warning)
        };
        if let Some(notice) = writer.take_degraded_notice().or(ring_warning) {
            eprintln!("{notice}");
        }
    }
}

pub(crate) fn required_text(value: &str) -> Result<String, String> {
    if value.trim().is_empty() {
        Err("the value is empty".into())
    } else {
        Ok(value.to_string())
    }
}

pub(crate) fn required_path(value: &str) -> Result<PathBuf, String> {
    if value.trim().is_empty() {
        Err("the value is empty".into())
    } else {
        Ok(PathBuf::from(value))
    }
}

fn reject_bench(value: &str) -> Result<String, String> {
    let _ = value;
    Err("see --help".into())
}

#[derive(Debug, Clone, Parser)]
#[command(
    name = "talaria",
    version,
    about = "Talk to a Hermes session from the terminal.",
    color = ColorChoice::Never,
    after_long_help = "Commands:\n  config check [--json]  Check local Talaria settings without writing files\n  setup   Configure local Hermes, adopt an existing home or pair a remote gateway\n  update  Check for a release or update Talaria (see update --help)\n  flight  Inspect, export or purge local flight recordings\n\nPrint mode runs one finite prompt without a screen. -p takes a prompt, not a profile name.\nPass < /dev/null when standard input is an open pipe you do not mean to send.\nWithout --timeout, talaria -p waits as long as the turn runs; set --timeout in automated jobs.\nPrint exits: 0 completed, 1 failed or unknown, 2 usage, 3 input required, 4 not started,\n124 timed out, 129 hangup, 130 interrupted, 143 terminated.\nJSON format: docs/formats/print-result-v1.md\nStreaming JSON format: docs/formats/stream-v1.md (stream-json input and output).\n\n--bg starts a new session in the background and returns once Hermes has accepted the prompt.\nGive the prompt as an argument or on standard input, as for -p.\n--worktree (-w) first creates a git worktree for a new session: a second checkout on a new\nbranch talaria/<name>, under .worktrees/ in the main checkout, cut from a freshly fetched\norigin. Folders listed in .worktreeinclude are shared with the main checkout by a link, so\nedits inside them reach the main checkout. Uncommitted changes in the main checkout are not\ncarried into the tree. --name sets the worktree's name and needs --worktree.\ntalaria -w opens an interactive session in that worktree and takes no prompt; --bg -w starts\nthe session in the background. -w cannot be combined with -c, --resume, -p, --remote or --cwd.\nTalaria never removes a worktree a session opened in: after a quit it prints what the worktree\nholds and the command that removes it, git worktree remove <path>.\ntalaria -w opens the session only once Hermes confirms that it works in the worktree. If Hermes\nreports another folder or none, nothing typed is sent, the empty session is closed, the worktree\nis removed and the exit is 1. A launch that ends before Hermes answers keeps its worktree,\nbecause a session may exist in it.\nBackground exits: 0 launched, 1 unknown (the prompt may have started), 2 usage, 4 not started,\n130 interrupted before the prompt was sent.\nJSON format: docs/formats/bg-result-v1.md\n\nResume a session by its identifier. `talaria -c` reopens the most recent session for this folder."
)]
pub struct Cli {
    /// Skip the local flight recording for this invocation.
    #[arg(long)]
    pub no_flight: bool,
    #[arg(short = 'c', long = "continue", conflicts_with = "resume")]
    pub continue_session: bool,
    /// Resume a session by its identifier. `talaria -c` reopens the most recent session for this folder.
    #[arg(long, num_args = 0..=1, value_name = "ID", value_parser = required_text, verbatim_doc_comment)]
    pub resume: Option<Option<String>>,
    #[arg(long, value_parser = required_text)]
    pub model: Option<String>,
    #[arg(long, value_parser = required_text)]
    pub provider: Option<String>,
    #[arg(long, value_parser = required_text)]
    pub effort: Option<String>,
    #[arg(long, value_parser = required_text, default_value = "default")]
    pub profile: String,
    #[arg(short = 'p', long = "print")]
    pub print: bool,
    #[arg(long, value_name = "PATH", value_parser = required_path)]
    pub record: Option<PathBuf>,
    #[arg(long)]
    pub no_ensure: bool,
    #[arg(long)]
    pub remote: Option<String>,
    /// A folder on the remote gateway's machine: where a new session works, or where `-c`
    /// looks for the newest session. Sent exactly as typed; needs a remote gateway.
    #[arg(
        long,
        value_name = "PATH",
        value_parser = talaria_app::launch::remote_cwd,
        conflicts_with_all = ["worktree", "print", "bg", "name", "resume"],
    )]
    pub cwd: Option<String>,
    /// Start interactive sessions with Hivecode on: plain prompts are handled as workflows.
    // The flag's earlier name still works, unlisted, so an existing launcher keeps starting.
    #[arg(long, global = true, alias = "ultracode")]
    pub hivecode: bool,
    /// Start a session in the background and return.
    #[arg(long)]
    pub bg: bool,
    /// Start the session in a new git worktree; with --bg, in the background.
    #[arg(short = 'w', long)]
    pub worktree: bool,
    /// Name for the worktree. Needs `--worktree`.
    #[arg(long)]
    pub name: Option<String>,
    #[arg(value_name = "PROMPT")]
    pub prompt: Option<String>,
    #[arg(long = "input-format")]
    pub input_format: Option<String>,
    #[arg(long = "output-format")]
    pub output_format: Option<String>,
    #[arg(long = "timeout", allow_hyphen_values = true)]
    pub timeout: Option<String>,
    #[arg(long = "bench-replay", value_name = "FIXTURE", value_parser = reject_bench)]
    pub bench_replay: Option<String>,
    #[arg(long = "bench-speed", value_name = "SPEED", value_parser = reject_bench)]
    pub bench_speed: Option<String>,
    #[arg(long = "bench-report", value_name = "PATH", value_parser = reject_bench)]
    pub bench_report: Option<String>,
}

impl Cli {
    /// The launch this command line asks for. New-session options with `-c` or `--resume`, an
    /// unknown `--effort`, and `--cwd` (which a remote launch takes out first) are refused here.
    /// The folder is the current one, made canonical when it can be; the binary refuses one
    /// that cannot be read.
    pub fn into_launch(self) -> Result<Launch, UsageError> {
        if self.cwd.is_some() {
            return Err(UsageError::CwdNeedsRemote);
        }
        let mode = if self.continue_session {
            StartMode::Continue
        } else if let Some(resume) = self.resume {
            StartMode::Resume(resume.map(|id| id.trim().to_string()))
        } else {
            StartMode::New
        };
        let folder = std::env::current_dir()
            .map(|folder| folder.canonicalize().unwrap_or(folder))
            .unwrap_or_default();
        let launch = Launch {
            mode,
            model: self.model,
            provider: self.provider,
            effort: self.effort,
            profile: self.profile.trim().to_string(),
            folder,
            record: self.record,
            bench_replay: self.bench_replay.map(PathBuf::from),
            no_ensure: self.no_ensure,
        };
        let given = new_session_options(&launch);
        if launch.mode != StartMode::New && !given.is_empty() {
            return Err(UsageError::NewSessionOptionsWithResume { given });
        }
        if let Some(effort) = &launch.effort {
            parse_effort(effort)?;
        }
        Ok(launch)
    }
}

pub fn render_usage(error: &clap::Error) -> (String, u8) {
    use clap::error::ErrorKind;
    match error.kind() {
        ErrorKind::DisplayVersion => {
            let current = &hermes_contract::compat::CURRENT;
            let newest = if current.newest_tested == current.pinned_tag {
                String::new()
            } else {
                format!(", newest tested {}", current.newest_tested)
            };
            (
                format!(
                    "talaria {}\nhermes: tested against {} ({}){newest}\n",
                    env!("CARGO_PKG_VERSION"),
                    current.pinned_tag,
                    current.pinned_commit[..8].to_ascii_lowercase(),
                ),
                0,
            )
        }
        ErrorKind::DisplayHelp => {
            let mut command = Cli::command();
            let mut text = Vec::new();
            command.write_long_help(&mut text).expect("help");
            if !text.ends_with(b"\n") {
                text.push(b'\n');
            }
            (String::from_utf8_lossy(&text).into_owned(), 0)
        }
        _ => (
            neutralise(&escape_invalid_value(
                error,
                error.render().ansi().to_string(),
            )),
            2,
        ),
    }
}

/// The rendered error with the refused value's control characters written as escapes, so a
/// newline or tab in it cannot break or pad the message. [`neutralise`] keeps both for layout.
fn escape_invalid_value(error: &clap::Error, rendered: String) -> String {
    use clap::error::{ContextKind, ContextValue};
    match error.get(ContextKind::InvalidValue) {
        Some(ContextValue::String(value)) if value.chars().any(char::is_control) => {
            let escaped: String = value
                .chars()
                .map(|c| {
                    if c.is_control() {
                        c.escape_default().to_string()
                    } else {
                        c.to_string()
                    }
                })
                .collect();
            rendered.replace(value.as_str(), &escaped)
        }
        _ => rendered,
    }
}

/// True when the first argument is the fleet command.
pub fn is_fleet_command(args: &[String]) -> bool {
    args.first().is_some_and(|arg| arg == "fleet")
}

/// True when the first argument is the attach command.
pub fn is_attach_command(args: &[String]) -> bool {
    args.first().is_some_and(|arg| arg == "attach")
}

/// True when the first argument is the diagnostics command.
pub fn is_doctor_command(args: &[String]) -> bool {
    args.first().is_some_and(|arg| arg == "doctor")
}

/// True when the first argument is the guided setup command.
pub fn is_setup_command(args: &[String]) -> bool {
    args.first().is_some_and(|arg| arg == "setup")
}

/// True when the first argument is the profiles command.
pub fn is_profiles_command(args: &[String]) -> bool {
    args.first().is_some_and(|arg| arg == "profiles")
}

pub fn is_workflow_command(args: &[String]) -> bool {
    args.first().is_some_and(|arg| arg == "workflow")
}

pub fn write_usage(error: &clap::Error) -> u8 {
    let (text, code) = render_usage(error);
    match code {
        0 => print!("{text}"),
        _ => eprint!("{text}"),
    }
    code
}

pub fn neutralise(raw: &str) -> String {
    let clean = talaria_core::text::sanitize_with_options(
        raw,
        talaria_core::text::SanitizeOptions::LAYOUT,
        talaria_core::text::Replacement::Char('?'),
    );
    let mut line = cut_quoted(&clean);
    while line.ends_with(' ') {
        line.pop();
    }
    if !line.ends_with('\n') {
        line.push('\n');
    }
    line
}

fn cut_quoted(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '`' || character == '\'' {
            let mut inner = String::new();
            for next in chars.by_ref() {
                if next == character {
                    break;
                }
                inner.push(next);
            }
            if inner.chars().count() > 64 {
                inner = truncate_quote(&inner);
            }
            out.push(character);
            out.push_str(&inner);
            out.push(character);
        } else {
            out.push(character);
        }
    }
    out
}

/// Keep the first 64 characters, and every newline and tab after that.
fn truncate_quote(text: &str) -> String {
    let mut kept = String::new();
    for (index, character) in text.chars().enumerate() {
        if index < 64 || character == '\n' || character == '\t' {
            kept.push(character);
        }
    }
    kept
}

/// Why the print options are unusable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintUsageError {
    pub what: String,
    pub next_step: String,
}

/// Check the print and background options by hand after clap, with or without `-p`.
/// Why `--worktree` without `--bg` cannot go through `--remote`: the tree is made on this
/// machine, and a remote gateway's session works on its own.
pub const WORKTREE_WITH_REMOTE: &str =
    "talaria --worktree makes its worktree on this machine; it cannot be combined with --remote.";

pub fn validate_print_options(cli: &Cli) -> Result<(), PrintUsageError> {
    let error = |what: String, next_step: String| PrintUsageError { what, next_step };
    let help = |what: &str| error(what.into(), "Run talaria --help.".into());
    if cli.bg && cli.print {
        return Err(help("talaria --bg cannot be combined with -p."));
    }
    if cli.bg && (cli.continue_session || cli.resume.is_some()) {
        return Err(help(
            "talaria --bg starts a new session; it cannot be combined with -c or --resume.",
        ));
    }
    // Without `--bg` a worktree launch opens the screen on a new session in the new tree.
    if cli.worktree && !cli.bg {
        if cli.print {
            return Err(help("talaria --worktree cannot be combined with -p."));
        }
        if cli.continue_session || cli.resume.is_some() {
            return Err(help(
                "talaria --worktree starts a new session; it cannot be combined with -c or --resume.",
            ));
        }
    }
    if let Some(name) = &cli.name {
        if !cli.worktree {
            return Err(help("talaria --name needs --worktree."));
        }
        if explicit_slug(name).is_err() {
            return Err(help(
                "talaria --name needs at least one ASCII letter or digit.",
            ));
        }
    }
    if cli.bg && cli.timeout.is_some() {
        return Err(help("--timeout only works with -p."));
    }
    if !cli.print && !cli.bg {
        let option = if cli.prompt.is_some() {
            Some("a prompt on the command line")
        } else if cli.output_format.is_some() {
            Some("--output-format")
        } else if cli.timeout.is_some() {
            Some("--timeout")
        } else {
            None
        };
        if let Some(option) = option {
            return Err(error(
                format!("{option} only works with -p."),
                format!("Add -p, or drop {option}."),
            ));
        }
        if cli.input_format.is_some() {
            return Err(error(
                "--input-format only works with -p.".into(),
                "add -p, or remove --input-format.".into(),
            ));
        }
        return Ok(());
    }
    if let Some(format) = &cli.output_format {
        match format.as_str() {
            "text" | "json" | "stream-json" => {}
            _ => {
                return Err(error(
                    "--output-format takes text, json or stream-json.".into(),
                    "Pick one of those values.".into(),
                ));
            }
        }
    }
    if let Some(timeout) = &cli.timeout {
        let valid = !timeout.is_empty()
            && timeout.bytes().all(|b| b.is_ascii_digit())
            && timeout
                .parse::<u64>()
                .is_ok_and(|value| (1..=86400).contains(&value));
        if !valid {
            return Err(error(
                format!(
                    "--timeout must be a whole number of seconds from 1 to 86400 (got {}).",
                    talaria_app::headless::output::neutralise_line(timeout)
                ),
                "Pick a value in that range.".into(),
            ));
        }
    }
    if matches!(cli.resume, Some(None)) {
        return Err(error(
            "talaria -p needs a session id after --resume.".into(),
            "Find one with talaria --resume, then pass it.".into(),
        ));
    }
    if cli.input_format.is_some() && !cli.print {
        return Err(error(
            "--input-format only works with -p.".into(),
            "add -p, or remove --input-format.".into(),
        ));
    }
    if let Some(format) = &cli.input_format {
        match format.as_str() {
            "text" => {}
            "stream-json" => {
                if cli.output_format.as_deref() != Some("stream-json") {
                    return Err(error(
                        "--input-format stream-json needs --output-format stream-json.".into(),
                        "add --output-format stream-json.".into(),
                    ));
                }
                if cli.prompt.is_some() {
                    return Err(error(
                        "with --input-format stream-json, prompts come only from standard input."
                            .into(),
                        "send {\"type\":\"user\",\"text\":\"...\"} lines on standard input.".into(),
                    ));
                }
            }
            _ => {
                return Err(error(
                    "--input-format takes text or stream-json.".into(),
                    "use --input-format text or --input-format stream-json.".into(),
                ));
            }
        }
    }
    Ok(())
}
