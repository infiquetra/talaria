//! Command line grammar. Bench flags are listed for help; the binary handles them first.

use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, OnceLock};

use clap::{ColorChoice, CommandFactory, Parser};

use talaria_app::bg::explicit_slug;
use talaria_app::launch::{Launch, StartMode, UsageError, new_session_options, parse_effort};
use talaria_app::worktree::Base;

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
    after_long_help = "talaria <command> --help shows the options of one command.\n\nPrint mode runs one finite prompt without a screen. -p takes a prompt, not a profile name.\nPass < /dev/null when standard input is an open pipe you do not mean to send.\nWithout --timeout, talaria -p waits as long as the turn runs; set --timeout in automated jobs.\nUse --budget-tokens N to stop when reported token usage exceeds N, excluding cache reads.\nOne budget covers the entire invocation, including streamed turns and schema correction.\nOn exit 5 the turn may have stopped part-way. Check the session before retrying.\nPrint exits: 0 completed, 1 failed or unknown, 2 usage, 3 input required, 4 not started,\n5 token budget exhausted, 124 timed out, 129 hangup, 130 interrupted,\n141 output pipe closed with stream-json, 143 terminated.\nAutomation guide: docs/print-mode-in-scripts.md\nJSON format: docs/formats/print-result-v1.md\nStreaming JSON format: docs/formats/stream-v1.md (stream-json input and output).\n\n--bg starts a new session in the background and returns once Hermes has accepted the prompt.\nGive the prompt as an argument or on standard input, as for -p.\n--worktree (-w) first creates a git worktree for a new session: a second checkout on a new\nbranch talaria/<name>, under .worktrees/ in the main checkout, cut from a freshly fetched\norigin. --base NAME starts from another branch of origin, and --base '#123' or the address of a\npull request from the newest commit of that pull request. That is somebody else's code: its\ninstruction files steer the agent, and nothing from .worktreeinclude is brought into the tree.\nOtherwise folders listed in .worktreeinclude are shared with the main checkout by a link, so\nedits inside them reach the main checkout. Uncommitted changes in the main checkout are not\ncarried into the tree. --name sets the worktree's name and needs --worktree. So does --base.\ntalaria -w opens an interactive session in that worktree and takes no prompt; --bg -w starts\nthe session in the background. -w cannot be combined with -c, --resume, -p, --remote or --cwd.\nTalaria never removes a worktree a session opened in: after a quit it prints what the worktree\nholds and the command that removes it, git worktree remove <path>.\ntalaria -w opens the session only once Hermes confirms that it works in the worktree. If Hermes\nreports another folder or none, nothing typed is sent, the empty session is closed, the worktree\nis removed and the exit is 1. A launch that ends before Hermes answers keeps its worktree,\nbecause a session may exist in it.\nBackground exits: 0 launched, 1 unknown (the prompt may have started), 2 usage, 4 not started,\n130 interrupted before the prompt was sent.\nJSON format: docs/formats/bg-result-v1.md\n\nResume a session by its identifier. `talaria -c` reopens the most recent session for this folder."
)]
pub struct Cli {
    /// Skip the local flight recording for this invocation.
    #[arg(long)]
    pub no_flight: bool,
    /// Reopen the most recent session for this folder.
    #[arg(short = 'c', long = "continue", conflicts_with = "resume")]
    pub continue_session: bool,
    /// Resume a session by its identifier. `talaria -c` reopens the most recent session for this folder.
    #[arg(long, num_args = 0..=1, value_name = "ID", value_parser = required_text, verbatim_doc_comment)]
    pub resume: Option<Option<String>>,
    /// Model for a new session, in place of the saved default.
    #[arg(long, value_parser = required_text)]
    pub model: Option<String>,
    /// Provider of the model for a new session.
    #[arg(long, value_parser = required_text)]
    pub provider: Option<String>,
    /// Reasoning effort for a new session: none, minimal, low, medium, high, xhigh, max or ultra.
    #[arg(long, value_parser = required_text)]
    pub effort: Option<String>,
    /// Use this profile on the selected gateway instead of its startup default.
    #[arg(long, value_parser = required_text)]
    pub profile: Option<String>,
    /// Use local Hermes even when a default remote is configured.
    #[arg(long, conflicts_with = "remote")]
    pub local: bool,
    /// Run one prompt without a screen, print the reply and exit.
    #[arg(short = 'p', long = "print")]
    pub print: bool,
    /// Write the session's gateway frames to this file, with credentials redacted.
    #[arg(long, value_name = "PATH", value_parser = required_path)]
    pub record: Option<PathBuf>,
    /// Do not ask Hermes to start a gateway when none is running.
    #[arg(long)]
    pub no_ensure: bool,
    /// Connect to a saved remote gateway by its name (see talaria remote).
    #[arg(long)]
    pub remote: Option<String>,
    /// A folder on the remote gateway's machine: where a new session works, or where `-c`
    /// looks for the newest session. Sent exactly as typed; needs a remote gateway.
    #[arg(
        long,
        value_name = "PATH",
        value_parser = talaria_app::launch::remote_cwd,
        conflicts_with_all = ["worktree", "name", "base", "resume"],
    )]
    pub cwd: Option<String>,
    /// Start interactive sessions with Hyper on: plain prompts are handled as workflows.
    // Existing launchers can still use either earlier spelling.
    #[arg(long = "hyper", global = true, aliases = ["hivecode", "ultracode"])]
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
    /// Start the worktree from this branch of origin, or from a pull request as '#123' or by its
    /// address, in place of the default branch. Needs `--worktree`.
    #[arg(long, value_name = "BRANCH", allow_hyphen_values = true)]
    pub base: Option<String>,
    /// The prompt for -p or --bg. Without one it is read from standard input.
    #[arg(value_name = "PROMPT")]
    pub prompt: Option<String>,
    /// With -p, how standard input is read: text or stream-json.
    #[arg(long = "input-format")]
    pub input_format: Option<String>,
    /// What -p prints: text, json or stream-json. With --bg, json prints the launch result.
    #[arg(long = "output-format")]
    pub output_format: Option<String>,
    /// With -p and text or json output, validate the answer against this JSON Schema file.
    #[arg(long, value_name = "FILE", value_hint = clap::ValueHint::FilePath, value_parser = required_path)]
    pub json_schema: Option<PathBuf>,
    /// With -p, skip the correction turn if the first answer fails schema validation.
    #[arg(long)]
    pub no_correction: bool,
    /// With -p, give up after this many seconds, from 1 to 86400.
    #[arg(long = "timeout", allow_hyphen_values = true)]
    pub timeout: Option<String>,
    /// With -p, stop after reported token usage exceeds this positive limit (cache reads excluded).
    #[arg(long, value_name = "N", allow_hyphen_values = true)]
    pub budget_tokens: Option<String>,
    /// For the performance harness: replay a recorded session from this fixture.
    #[arg(long = "bench-replay", value_name = "FIXTURE", value_parser = reject_bench)]
    pub bench_replay: Option<String>,
    /// With --bench-replay, the replay speed: instant, recorded or a positive factor.
    #[arg(long = "bench-speed", value_name = "SPEED", value_parser = reject_bench)]
    pub bench_speed: Option<String>,
    /// With --bench-replay, write the measurements to this file.
    #[arg(long = "bench-report", value_name = "PATH", value_parser = reject_bench)]
    pub bench_report: Option<String>,
}

impl Cli {
    /// Where the worktree starts. The check of the options has refused a text that is no base.
    pub(crate) fn worktree_base(&self) -> Option<Base> {
        self.base.as_deref().and_then(|base| Base::parse(base).ok())
    }

    pub(crate) fn token_budget(&self) -> Option<u64> {
        let value = self.budget_tokens.as_deref()?;
        if !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        value.parse().ok().filter(|&tokens| tokens > 0)
    }

    /// A remote folder belongs to the gateway target, never to local launch validation.
    pub(crate) fn headless_launch(&self) -> Result<Launch, UsageError> {
        let mut cli = self.clone();
        if cli.remote.is_some() {
            cli.cwd = None;
        }
        cli.into_launch()
    }

    /// A host preference overrides the global one, including an explicit "default".
    pub fn startup_profile<'a>(
        &'a self,
        remote: Option<&'a str>,
        global: Option<&'a str>,
    ) -> &'a str {
        self.profile
            .as_deref()
            .map(str::trim)
            .or(remote)
            .or(global)
            .unwrap_or("default")
    }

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
            profile: self
                .profile
                .as_deref()
                .unwrap_or("default")
                .trim()
                .to_owned(),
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
            let mut command = command_tree();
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

/// Help for a group that reads its command line by hand: the text clap renders for `command`,
/// or for the subcommand under it that `path` names. Empty when `path` names none.
pub(crate) fn rendered_help(mut command: clap::Command, path: &[&str]) -> String {
    command.build();
    path.iter()
        .try_fold(&command, |command, word| command.find_subcommand(word))
        .map(|command| command.clone().render_help().to_string())
        .unwrap_or_default()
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

/// One command group: the word that runs it, what it takes, and how it answers a request for
/// help.
pub struct CommandGroup {
    /// The word that runs the group.
    pub name: &'static str,
    /// The launch options, each with a value, that may stand in front of the group's word.
    /// Empty for a group that only the first word of a command line runs.
    pub behind: &'static [&'static str],
    grammar: fn() -> clap::Command,
    help: fn(&[String]) -> Option<ExitCode>,
}

impl CommandGroup {
    /// The group as a subcommand of `talaria`: its options, arguments and subcommands, each
    /// with its description. The `about` line is the group's description wherever one shows.
    pub fn command(&self) -> clap::Command {
        let mut command = (self.grammar)()
            .name(self.name)
            .bin_name(format!("talaria {}", self.name));
        // Built on its own, as its parser builds it, so that it holds the `help` command clap
        // gives a group with subcommands. Under `talaria` none would be added, because
        // `talaria help` is a prompt and the tree lists no help command at its root.
        command.build();
        command
    }

    /// Prints the help this command line asks the group for, and returns the exit code.
    /// `None` when the group's own parser reads the line as anything else.
    ///
    /// Only the parser runs: no settings file, recording or gateway is read to answer.
    pub fn answer_help(&self, args: &[String]) -> Option<ExitCode> {
        (self.help)(args)
    }

    /// True when `args` runs this group: its word comes first, or follows nothing but the
    /// options in [`Self::behind`], each with its value.
    fn runs(&self, args: &[String]) -> bool {
        let mut words = args.iter();
        while let Some(word) = words.next() {
            if word == self.name {
                return true;
            }
            if self.behind.contains(&word.as_str()) {
                // The next word is this option's value, whatever it says.
                if words.next().is_none() {
                    return false;
                }
            } else if !self.behind.iter().any(|option| {
                word.strip_prefix(option)
                    .is_some_and(|value| value.starts_with('='))
            }) {
                return false;
            }
        }
        false
    }
}

/// True when a parser answered a command line with its help.
pub(crate) fn is_help<T>(parsed: &Result<T, clap::Error>) -> bool {
    matches!(parsed, Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp)
}

/// Every command group, in the order help lists them.
///
/// `talaria --help`, the shell completions and the manual page are all built from this table,
/// and the binary runs a group only when [`command_group`] finds its word here. A group
/// therefore cannot be reachable and missing from help, or listed and unreachable without a
/// test failing.
pub static COMMAND_GROUPS: [CommandGroup; 16] = [
    CommandGroup {
        name: "acp",
        behind: &[],
        grammar: crate::acp_cmd::command,
        help: crate::acp_cmd::help,
    },
    CommandGroup {
        name: "attach",
        behind: &[],
        grammar: crate::attach_cmd::command,
        help: crate::attach_cmd::help,
    },
    CommandGroup {
        name: "capabilities",
        behind: &[],
        grammar: crate::capabilities_cmd::command,
        help: crate::capabilities_cmd::help,
    },
    CommandGroup {
        name: "completions",
        behind: &[],
        grammar: crate::completions_cmd::command,
        help: crate::completions_cmd::help,
    },
    CommandGroup {
        name: "config",
        behind: &[],
        grammar: crate::config_cmd::command,
        help: crate::config_cmd::help,
    },
    CommandGroup {
        name: "configure",
        behind: &["--profile", "--provider", "--model"],
        grammar: crate::configure_cmd::command,
        help: crate::configure_cmd::help,
    },
    CommandGroup {
        name: "doctor",
        behind: &[],
        grammar: <crate::doctor_cmd::DoctorArgs as CommandFactory>::command,
        help: crate::doctor_cmd::help,
    },
    CommandGroup {
        name: "fleet",
        behind: &[],
        grammar: crate::fleet_cmd::command,
        help: crate::fleet_cmd::help,
    },
    CommandGroup {
        name: "flight",
        behind: &[],
        grammar: crate::flight::command,
        help: crate::flight::help,
    },
    CommandGroup {
        name: "herdr",
        behind: &[],
        grammar: crate::herdr_cmd::command,
        help: crate::herdr_cmd::help,
    },
    CommandGroup {
        name: "profiles",
        behind: &[],
        grammar: crate::profiles_cmd::command,
        help: crate::profiles_cmd::help,
    },
    CommandGroup {
        name: "remote",
        behind: &[],
        grammar: crate::remote::command,
        help: crate::remote::help,
    },
    CommandGroup {
        name: "setup",
        behind: &[],
        grammar: <crate::setup_cmd::SetupArgs as CommandFactory>::command,
        help: crate::setup_cmd::help,
    },
    CommandGroup {
        name: "update",
        behind: &[],
        grammar: crate::update_cmd::command,
        help: crate::update_cmd::help,
    },
    CommandGroup {
        name: "usage",
        behind: &[],
        grammar: <crate::usage_cmd::UsageArgs as CommandFactory>::command,
        help: crate::usage_cmd::help,
    },
    CommandGroup {
        name: "workflow",
        behind: &[],
        grammar: crate::workflow::command,
        help: crate::workflow::help,
    },
];

/// The command group a command line runs, if it runs one. The table decides: a group is run by
/// its word as the first word, or behind the launch options its row lists.
pub fn command_group(args: &[String]) -> Option<&'static CommandGroup> {
    COMMAND_GROUPS.iter().find(|group| group.runs(args))
}

/// Prints the launch's help when the command line asks for it, and returns the exit code.
/// `None` when the launch parser reads the line as anything else. Nothing but the parser runs.
pub fn answer_launch_help(args: &[String]) -> Option<ExitCode> {
    answer_launch(args, clap::error::ErrorKind::DisplayHelp)
}

/// Prints the version when the launch parser reads the command line as asking for it, and
/// returns the exit code. A version flag that is a prompt or an option's value is not a request.
pub fn answer_launch_version(args: &[String]) -> Option<ExitCode> {
    answer_launch(args, clap::error::ErrorKind::DisplayVersion)
}

fn answer_launch(args: &[String], wanted: clap::error::ErrorKind) -> Option<ExitCode> {
    Cli::try_parse_from(std::iter::once("talaria").chain(args.iter().map(String::as_str)))
        .err()
        .filter(|error| error.kind() == wanted)
        .map(|error| ExitCode::from(write_usage(&error)))
}

/// The whole command line as one tree: the launch options and every command group under them.
///
/// Help, the shell completions and the manual page read this tree. Nothing is parsed with it:
/// the launch keeps [`Cli`], and each group keeps its own parser, errors and exit codes.
pub fn command_tree() -> clap::Command {
    let mut tree = Cli::command()
        // `talaria help` is a prompt, so no help command is listed.
        .disable_help_subcommand(true)
        .args_conflicts_with_subcommands(true)
        // The launch options stay with the launch: no group takes `--hyper`.
        .mut_arg("hivecode", |arg| arg.global(false));
    for group in &COMMAND_GROUPS {
        tree = tree.subcommand(group.command());
    }
    tree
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

/// What `--base` takes, said after a refusal of something else.
const BASE_FORMS: &str = "Give a branch of origin by its name, or a pull request as '#123' or by its address; \
     nothing was started.";

pub fn validate_print_options(cli: &Cli) -> Result<(), PrintUsageError> {
    let error = |what: String, next_step: String| PrintUsageError { what, next_step };
    let help = |what: &str| error(what.into(), "Run talaria --help.".into());
    if cli.bg && cli.json_schema.is_some() {
        return Err(help("--json-schema cannot be combined with --bg."));
    }
    if !cli.print && (cli.json_schema.is_some() || cli.no_correction) {
        let option = if cli.json_schema.is_some() {
            "--json-schema"
        } else {
            "--no-correction"
        };
        return Err(error(
            format!("{option} only works with -p."),
            format!("Add -p, or drop {option}."),
        ));
    }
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
    if let Some(base) = &cli.base {
        if !cli.worktree {
            return Err(help("talaria --base needs --worktree."));
        }
        Base::parse(base).map_err(|what| error(what, BASE_FORMS.into()))?;
    }
    if cli.bg && cli.timeout.is_some() {
        return Err(help("--timeout only works with -p."));
    }
    if cli.bg && cli.budget_tokens.is_some() {
        return Err(help("--budget-tokens only works with -p."));
    }
    if !cli.print && !cli.bg {
        let option = if cli.prompt.is_some() {
            Some("a prompt on the command line")
        } else if cli.output_format.is_some() {
            Some("--output-format")
        } else if cli.timeout.is_some() {
            Some("--timeout")
        } else if cli.budget_tokens.is_some() {
            Some("--budget-tokens")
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
            "stream-json" if cli.json_schema.is_some() => {
                return Err(error(
                    "--json-schema cannot be combined with --output-format stream-json.".into(),
                    "Use --output-format text or json, or drop --json-schema.".into(),
                ));
            }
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
    if cli.budget_tokens.is_some() && cli.token_budget().is_none() {
        return Err(error(
            "--budget-tokens must be a positive whole number of tokens.".into(),
            "Pass a value from 1 to 18446744073709551615.".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod startup_profile_tests {
    use super::*;

    #[test]
    fn startup_profile_precedence_resolves_cli_then_remote_then_global_then_default() {
        let bare = Cli::try_parse_from(["talaria"]).unwrap();
        assert_eq!(bare.profile, None);
        for (remote, global, expected) in [
            (None, None, "default"),
            (None, Some("global"), "global"),
            (Some("host"), Some("global"), "host"),
            (Some("default"), Some("global"), "default"),
        ] {
            assert_eq!(bare.startup_profile(remote, global), expected);
            for explicit in ["default", "engineer"] {
                let cli = Cli::try_parse_from(["talaria", "--profile", explicit]).unwrap();
                assert_eq!(cli.startup_profile(remote, global), explicit);
            }
        }
        assert!(Cli::try_parse_from(["talaria", "--local", "--remote", "work"]).is_err());
    }
}
