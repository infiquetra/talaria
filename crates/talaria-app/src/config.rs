//! Loader for `~/.talaria/config.toml`.
//!
//! Ordinary mistakes affect one setting. Recording and prompt history fail safe together.
//! The load state keeps the original problem even when startup recovers from a backup.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use flight_recorder::FlightMode;
pub use talaria_core::appearance::{ColorsSetting, ThemeMode};
use talaria_core::attention::AlertKind;
use talaria_core::fleet_attention::FleetScope;
use talaria_core::layout::ToolVerbosity;
use talaria_core::session::tool_runs::Folding;
use toml::{Table, Value};

/// The shared file for favourites and defaults on this machine.
#[must_use]
pub fn models_path() -> Option<PathBuf> {
    models_path_at(std::env::var_os("HOME").as_deref().map(Path::new))
}

pub(crate) fn models_path_at(home: Option<&Path>) -> Option<PathBuf> {
    home.map(|home| home.join(".talaria/models.json"))
}

/// Match Hermes's public label for a served profile home.
#[must_use]
pub fn served_model_profile(profile_id: &str) -> &str {
    let home = Path::new(profile_id);
    if home
        .parent()
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
        == Some("profiles")
        && let Some(name) = home
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|name| !name.starts_with('.'))
    {
        name
    } else {
        "default"
    }
}

/// The local offset is supplied to pure catalogue formatting as data.
#[must_use]
pub fn model_display_zone() -> talaria_core::models::DisplayZone {
    let mut command = std::process::Command::new("date");
    command.arg("+%z");
    talaria_core::models::DisplayZone {
        minutes_east: zone_offset(command).unwrap_or(0),
    }
}

/// The local zone's offset in force at `epoch_seconds`, read from the system's time-zone
/// database, so a time past a daylight-saving change reads in that change's offset. `None` when
/// `date` cannot say.
#[must_use]
pub fn display_zone_at(epoch_seconds: i64) -> Option<talaria_core::models::DisplayZone> {
    zone_at(epoch_seconds, None)
}

/// [`display_zone_at`] in the zone `tz` names, or in the process's own zone.
fn zone_at(epoch_seconds: i64, tz: Option<&str>) -> Option<talaria_core::models::DisplayZone> {
    // GNU `date` reads a time as `-d @seconds`, where its `-r` names a file; the BSD `date` of
    // macOS has no `-d` and reads the time as `-r seconds`.
    [
        ["-d".to_owned(), format!("@{epoch_seconds}")],
        ["-r".to_owned(), epoch_seconds.to_string()],
    ]
    .into_iter()
    .find_map(|args| {
        let mut command = std::process::Command::new("date");
        command.args(args).arg("+%z");
        if let Some(tz) = tz {
            command.env("TZ", tz);
        }
        zone_offset(command)
    })
    .map(|minutes_east| talaria_core::models::DisplayZone { minutes_east })
}

/// The offset `command` prints as `+hhmm` or `-hhmm`, in minutes east of UTC.
fn zone_offset(mut command: std::process::Command) -> Option<i32> {
    command
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .and_then(|value| {
            let value = value.trim();
            let bytes = value.as_bytes();
            if bytes.len() != 5
                || !matches!(bytes[0], b'+' | b'-')
                || !bytes[1..].iter().all(u8::is_ascii_digit)
            {
                return None;
            }
            let hours = value[1..3].parse::<i32>().ok()?;
            let minutes = value[3..5].parse::<i32>().ok()?;
            if hours > 23 || minutes > 59 {
                return None;
            }
            Some((hours * 60 + minutes) * if bytes[0] == b'-' { -1 } else { 1 })
        })
}

/// Read model choices before the application begins handling input.
pub fn load_models() -> Result<talaria_core::models::SavedModels, String> {
    load_models_at(std::env::var_os("HOME").as_deref().map(Path::new))
}

pub(crate) fn load_models_at(
    home: Option<&Path>,
) -> Result<talaria_core::models::SavedModels, String> {
    use crate::models_file::SavedModelsFile;
    match models_path_at(home) {
        Some(path) => talaria_core::models::SavedModels::read(&path),
        None => Err("~/.talaria/models.json could not be read (the home folder is unavailable); favourites and saved defaults are off until it is fixed or removed.".into()),
    }
}

/// Raw settings read from the configuration file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub flight: FlightSettings,
    /// Key table entries, still strings, for the key map to interpret.
    pub keys: BTreeMap<String, Vec<String>>,
    /// Status command settings. The command is not run here.
    pub status: StatusConfig,
    /// Names the status command may see. Filtering happens elsewhere.
    pub environment: EnvironmentConfig,
    /// External editor settings.
    pub editor: EditorConfig,
    /// Prompt history settings.
    pub history: HistoryConfig,
    /// Notification settings.
    pub notifications: NotificationsConfig,
    /// Herdr reporting settings.
    pub herdr: HerdrConfig,
    /// Theme settings from `[theme]`.
    pub theme: ThemeConfig,
    /// Interface settings from `[ui]`.
    pub ui: UiConfig,
    /// When a paste becomes a label.
    pub composer: ComposerConfig,
    /// Fleet poll timings from `[fleet]`.
    pub fleet: crate::fleet::FleetConfig,
    /// Configured external agent executables.
    pub acp: crate::acp::AcpConfig,
    /// How fleet sessions open in another multiplexer pane.
    pub panes: crate::panes::PaneSettings,
    /// Subagent poll and dock settings from `[subagents]`. Issue #242.
    pub subagents: crate::subagents::SubagentsConfig,
    /// Optional provider and model for the configuration assistant.
    pub configure: Option<(String, String)>,
    /// Local speech preferences; microphone and playback remain on the gateway.
    pub voice: VoiceConfig,
    /// Target Hermes binary, home directory, or default remote from `[hermes]`.
    pub hermes: HermesConfig,
    /// Terminal protocol and input settings from `[terminal]`.
    pub terminal: TerminalConfig,
}

/// When the composer applies paste-burst timing heuristics (`[terminal] paste_burst`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PasteBurstSetting {
    #[default]
    Auto,
    Always,
    Off,
}

/// Terminal integration settings from `[terminal]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalConfig {
    /// When to apply the paste-burst heuristic (`"auto"`, `"always"`, or `"off"`).
    pub paste_burst: PasteBurstSetting,
    /// Whether to emit `OSC 133` semantic prompt/output zone markers in inline scrollback.
    pub semantic_prompts: bool,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            paste_burst: PasteBurstSetting::Auto,
            semantic_prompts: true,
        }
    }
}

/// Hermes target settings from `[hermes]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HermesConfig {
    /// Configured `hermes` program path or name; takes precedence over `PATH`.
    pub binary: Option<PathBuf>,
    /// Configured Hermes home directory; `HERMES_HOME` takes precedence over it.
    pub home: Option<PathBuf>,
    /// Configured default remote gateway name from `remotes.toml`.
    pub default_remote: Option<String>,
    /// Validated startup profile, also inherited by remotes without an override.
    pub default_profile: Option<String>,
}

/// Local recorder settings. Byte limits count stored bundle data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlightSettings {
    pub mode: flight_recorder::FlightMode,
    pub dir: Option<PathBuf>,
    pub max_bytes: u64,
    pub max_age_days: u64,
    pub max_pinned_bytes: u64,
    pub cast: bool,
    pub snapshots: bool,
}

impl Default for FlightSettings {
    fn default() -> Self {
        let ring = flight_recorder::RingPolicy::default();
        Self {
            mode: flight_recorder::FlightMode::Full,
            dir: None,
            max_bytes: ring.max_bytes,
            max_age_days: ring.max_age_days,
            max_pinned_bytes: ring.max_pinned_bytes,
            cast: true,
            snapshots: true,
        }
    }
}

/// Voice preferences for newly attached sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceConfig {
    pub backend: String,
    pub read_aloud: bool,
    pub speak_max_chars: usize,
    pub capture_command: Vec<String>,
    pub playback_command: Vec<String>,
    pub remote_audio: bool,
    pub client_submit_mode: String,
    pub render_mode: String,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            backend: "hermes-gateway".into(),
            read_aloud: false,
            speak_max_chars: 1_500,
            capture_command: Vec::new(),
            playback_command: Vec::new(),
            remote_audio: false,
            client_submit_mode: "draft".into(),
            render_mode: "strip".into(),
        }
    }
}

/// Paste collapse thresholds. Zero turns that rule off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposerConfig {
    /// Line count that collapses a paste. The default is 5.
    pub paste_collapse_lines: usize,
    /// Character count that collapses a paste. The default is 2,000.
    pub paste_collapse_chars: usize,
    /// Start the composer with vim editing. The default is off.
    pub vim: bool,
}

/// Status command text and how often it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusConfig {
    /// The command line, still one string. Empty means off.
    pub command: Option<String>,
    /// Seconds between runs. The default is 5.
    pub interval_seconds: u64,
}

/// Environment names forwarded to the status command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentConfig {
    /// Variable names. The default is an empty list.
    pub allowlist: Vec<String>,
}

/// External editor command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorConfig {
    /// The command line, still one string. Blank means the environment, then a fallback.
    pub command: String,
    /// Full command for opening a changed file. Blank uses the regular editor.
    pub open_command: String,
}

/// Which saved entries Up and Down step through in the composer (`[history] up_walk`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpWalk {
    /// Every saved entry (`"all"`).
    #[default]
    All,
    /// Prompts only; slash commands are passed over (`"prompts"`). They stay saved.
    Prompts,
}

/// Prompt history file use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryConfig {
    /// Read and write the history file. The default is true.
    pub save: bool,
    /// Which entries the Up and Down walk stops on. The default is every entry.
    pub up_walk: UpWalk,
}

/// Whether an alert also comes while the person looks at the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlertWhen {
    #[default]
    Always,
    /// Only while the terminal does not say that its window is in front.
    Unfocused,
}

/// Bell, desktop, and spoken notification channels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationsConfig {
    /// Kinds that ring the terminal bell.
    pub bell: Vec<AlertKind>,
    /// Kinds that send a desktop notification.
    pub desktop: Vec<AlertKind>,
    /// Kinds that are spoken. Empty means spoken alerts are off.
    pub speech: Vec<AlertKind>,
    /// A finished turn alerts only at or above these seconds.
    pub done_after_seconds: u64,
    /// Which background requests raise an alert. The default is every background row.
    pub fleet_needs_you: FleetScope,
    /// Which background finishes raise an alert. The default is watched rows.
    pub fleet_finished: FleetScope,
    /// Whether alerts also come while the window is in front. The default is always.
    pub when: AlertWhen,
}

/// Herdr seat state reporting and envelope settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HerdrConfig {
    /// Report working, blocked and idle to Herdr when inside Herdr. The default is true.
    pub report_state: bool,
    /// Unwrap leading slash commands from local `<hc from="...">...</hc>` bracketed pastes.
    /// The default is true.
    pub allow_hc_slash_commands: bool,
}

/// Theme settings from `[theme]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeConfig {
    pub file: Option<String>,
    pub profiles: std::collections::BTreeMap<String, String>,
    /// Light or dark preference. The default is auto.
    pub mode: ThemeMode,
    /// Follow the Hermes skin. The default is true.
    pub follow_hermes_skin: bool,
    /// Colour depth preference. The default is auto.
    pub colors: ColorsSetting,
}

/// Density of the startup cockpit on an empty conversation (`[ui] startup_header`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StartupHeader {
    #[default]
    Full,
    Compact,
    Off,
}

/// Interface settings from `[ui]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiConfig {
    /// Start in the optional workspace. Runtime toggles do not save this setting.
    pub work_panel: bool,
    /// Start with the one-row menu. Runtime toggles do not save this setting.
    pub menu_bar: bool,
    /// Let transcript and workflow overlays receive mouse clicks and wheel events.
    pub mouse: bool,
    /// How the main screen draws reasoning. The default is one line per block; `/thinking`
    /// changes the current view without saving this setting.
    pub reasoning: talaria_core::layout::ReasoningDisplay,
    /// How the conversation displays tool receipts. The default is compact.
    pub tool_verbosity: ToolVerbosity,
    /// Reduced motion. The default is false.
    pub reduced_motion: bool,
    /// Density of the startup cockpit on an empty conversation. The default is full.
    pub startup_header: StartupHeader,
    /// Draw each run of consecutive successful read-only tool calls as one `Explored` receipt.
    /// The default is true; false keeps one receipt per call.
    pub fold_read_only: bool,
    /// Draw several consecutive successful calls of one tool of a tool server as one receipt with
    /// their number. The default is true; false keeps one receipt per call.
    pub fold_repeated_calls: bool,
}

impl UiConfig {
    /// Which runs of tool calls draw as one receipt.
    #[must_use]
    pub fn folding(&self) -> Folding {
        Folding {
            read_only: self.fold_read_only,
            repeated: self.fold_repeated_calls,
        }
    }
}

/// A configuration plus the notices produced while reading it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedConfig {
    /// The settings, with defaults filled in for anything unusable.
    pub config: Config,
    /// Plain sentences. Never a real path or user name.
    pub notices: Vec<String>,
    pub state: LoadState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadState {
    pub source: SettingsSource,
    /// The original file's problem, even if a backup supplied the settings.
    pub problem: Option<FileProblem>,
    pub fail_safe: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSource {
    Missing,
    File,
    LastGood { age_seconds: u64 },
    Defaults,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileProblem {
    Unreadable,
    Syntax {
        line: Option<usize>,
        column: Option<usize>,
    },
    InvalidPrivacyValue {
        flight_mode: bool,
        history_save: bool,
    },
}

impl LoadedConfig {
    fn missing() -> Self {
        Self {
            config: Config::default(),
            notices: Vec::new(),
            state: LoadState {
                source: SettingsSource::Missing,
                problem: None,
                fail_safe: false,
            },
        }
    }

    fn fail_safe(&mut self, problem: FileProblem) {
        self.config.flight.mode = FlightMode::Metadata;
        self.config.history.save = false;
        self.state.problem = Some(problem);
        self.state.fail_safe = true;
    }
}

/// Default seconds between status command runs.
pub const DEFAULT_STATUS_INTERVAL_SECONDS: u64 = 5;

/// Default seconds a finished turn must have run to alert.
pub const DEFAULT_DONE_AFTER_SECONDS: u64 = 20;
/// Default line count for paste collapse.
pub const DEFAULT_PASTE_COLLAPSE_LINES: usize = 5;

/// Default character count for paste collapse.
pub const DEFAULT_PASTE_COLLAPSE_CHARS: usize = 2000;

/// The accepted range of `status.interval_seconds`.
const INTERVAL_RANGE: std::ops::RangeInclusive<i64> = 1..=3600;

/// How the file is named in every notice.
const FILE: &str = "~/.talaria/config.toml";

const BACKUP: &str = "~/.talaria/config.toml.last-good";
const SAFE: &str = "Using metadata recording with history saving off.";

impl Default for Config {
    fn default() -> Self {
        Self {
            flight: FlightSettings::default(),
            keys: BTreeMap::new(),
            status: StatusConfig {
                command: None,
                interval_seconds: DEFAULT_STATUS_INTERVAL_SECONDS,
            },
            environment: EnvironmentConfig {
                allowlist: Vec::new(),
            },
            editor: EditorConfig {
                command: String::new(),
                open_command: String::new(),
            },
            history: HistoryConfig {
                save: true,
                up_walk: UpWalk::All,
            },
            notifications: NotificationsConfig {
                bell: vec![AlertKind::NeedsYou, AlertKind::Failed],
                desktop: vec![AlertKind::NeedsYou, AlertKind::Done, AlertKind::Failed],
                speech: Vec::new(),
                done_after_seconds: DEFAULT_DONE_AFTER_SECONDS,
                fleet_needs_you: FleetScope::All,
                fleet_finished: FleetScope::Watched,
                when: AlertWhen::Always,
            },
            herdr: HerdrConfig {
                report_state: true,
                allow_hc_slash_commands: true,
            },
            theme: ThemeConfig {
                file: None,
                profiles: std::collections::BTreeMap::new(),
                mode: ThemeMode::Auto,
                follow_hermes_skin: true,
                colors: ColorsSetting::Auto,
            },
            ui: UiConfig {
                work_panel: false,
                menu_bar: false,
                mouse: false,
                reasoning: talaria_core::layout::ReasoningDisplay::Collapsed,
                tool_verbosity: ToolVerbosity::default(),
                reduced_motion: false,
                startup_header: StartupHeader::Full,
                fold_read_only: true,
                fold_repeated_calls: true,
            },
            composer: ComposerConfig::default(),
            fleet: crate::fleet::FleetConfig::default(),
            acp: crate::acp::AcpConfig::default(),
            panes: crate::panes::PaneSettings::default(),
            subagents: crate::subagents::SubagentsConfig::default(),
            configure: None,
            voice: VoiceConfig::default(),
            hermes: HermesConfig::default(),
            terminal: TerminalConfig::default(),
        }
    }
}

impl Default for ComposerConfig {
    fn default() -> Self {
        Self {
            paste_collapse_lines: DEFAULT_PASTE_COLLAPSE_LINES,
            paste_collapse_chars: DEFAULT_PASTE_COLLAPSE_CHARS,
            vim: false,
        }
    }
}

/// Parse configuration text without looking for a backup.
#[must_use]
pub fn parse(text: &str) -> LoadedConfig {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    parse_with_home(text, home.as_deref(), false).unwrap_or_else(|problem| recover(problem, None))
}

fn parse_with_home(
    text: &str,
    home: Option<&Path>,
    from_disk: bool,
) -> Result<LoadedConfig, FileProblem> {
    let table = toml::from_str::<Table>(text).map_err(|error| {
        // A parser message can quote private input. Keep just the location.
        let (line, column) = error
            .span()
            .map(|span| line_column(text, span.start))
            .unzip();
        FileProblem::Syntax { line, column }
    })?;
    let mut invalid_mode = false;
    let mut invalid_history = false;
    let mut config = Config::default();
    let mut notices = Vec::new();
    for name in [
        "flight",
        "keys",
        "status",
        "environment",
        "editor",
        "history",
        "notifications",
        "herdr",
        "theme",
        "ui",
        "composer",
        "fleet",
        "acp",
        "panes",
        "subagents",
        "configure",
        "voice",
        "hermes",
        "terminal",
    ] {
        let Some(value) = table.get(name) else {
            continue;
        };
        let Some(section) = value.as_table() else {
            if name == "flight" || name == "history" {
                invalid_mode |= name == "flight";
                invalid_history |= name == "history";
                notices.push(format!("{name} in {FILE} must be a table. {SAFE}"));
                continue;
            }
            notices.push(format!(
                "{name} in {FILE} must be a table; using the defaults for it."
            ));
            continue;
        };
        match name {
            "flight" => config.flight = read_flight(section, home, &mut notices, &mut invalid_mode),
            "history" => {
                for (key, value) in section {
                    match key.as_str() {
                        "save" => {
                            if let Some(save) = value.as_bool() {
                                config.history.save = save;
                            } else {
                                invalid_history = true;
                                notices.push(format!(
                                    "history.save in {FILE} must be true or false. {SAFE}"
                                ));
                            }
                        }
                        // What Up walks is a convenience, not a privacy setting: a bad
                        // value is reported and nothing else changes.
                        "up_walk" => match value.as_str() {
                            Some("all") => config.history.up_walk = UpWalk::All,
                            Some("prompts") => config.history.up_walk = UpWalk::Prompts,
                            _ => notices.push(
                                "[history] up_walk must be \"all\" or \"prompts\"; using \"all\"."
                                    .into(),
                            ),
                        },
                        _ => notices.push(unknown_setting(name, key)),
                    }
                }
            }
            "keys" => config.keys = read_keys(section, &mut notices),
            "status" => config.status = read_status(section, &mut notices),
            "environment" => config.environment = read_environment(section, &mut notices),
            "theme" => config.theme = read_theme(section, &mut notices),
            "ui" => config.ui = read_ui(section, &mut notices),
            "composer" => config.composer = read_composer(section, &mut notices),
            "fleet" => config.fleet = read_fleet(section, &mut notices),
            "acp" => {
                let start = notices.len();
                config.acp = crate::acp::parse_section(section, &mut notices);
                for notice in &mut notices[start..] {
                    if notice.starts_with("Ignoring duplicate acp.agents id ") && from_disk {
                        *notice = "Ignoring a duplicate acp.agents identifier.".into();
                    } else if notice.replace(FILE, "").contains(['/', '\\', '@']) {
                        *notice = format!("Ignoring an unknown acp setting in {FILE}.");
                    }
                }
            }
            "panes" => config.panes = read_panes(section, &mut notices),
            "subagents" => config.subagents = read_subagents(section, &mut notices),
            "configure" => config.configure = read_configure(section, &mut notices),
            "voice" => config.voice = read_voice(section, &mut notices),
            "hermes" => config.hermes = read_hermes(section, home, &mut notices),
            "terminal" => config.terminal = read_terminal(section, &mut notices),
            _ => read_comforts(name, section, &mut config, &mut notices, from_disk),
        }
    }
    for (name, value) in &table {
        if matches!(
            name.as_str(),
            "flight"
                | "keys"
                | "status"
                | "environment"
                | "editor"
                | "history"
                | "notifications"
                | "herdr"
                | "theme"
                | "ui"
                | "composer"
                | "fleet"
                | "acp"
                | "panes"
                | "subagents"
                | "configure"
                | "voice"
                | "hermes"
                | "terminal"
        ) {
            continue;
        }
        let name = notice_key(name);
        let shown = if value.is_table() {
            format!("[{name}]")
        } else {
            name.to_owned()
        };
        notices.push(format!(
            "Ignoring {shown} in {FILE}: Talaria does not read it yet."
        ));
    }
    let mut loaded = LoadedConfig {
        config,
        notices,
        state: LoadState {
            source: SettingsSource::File,
            problem: None,
            fail_safe: false,
        },
    };
    // Apply the pair after both sections. A later valid value cannot undo the override.
    if invalid_mode || invalid_history {
        loaded.fail_safe(FileProblem::InvalidPrivacyValue {
            flight_mode: invalid_mode,
            history_save: invalid_history,
        });
    }
    Ok(loaded)
}

fn read_flight(
    section: &Table,
    home: Option<&Path>,
    notices: &mut Vec<String>,
    invalid_mode: &mut bool,
) -> FlightSettings {
    let mut settings = FlightSettings::default();
    for (key, value) in section {
        let number = value.as_integer().and_then(|n| u64::try_from(n).ok());
        match (key.as_str(), value.as_str(), number, value.as_bool()) {
            ("mode", Some("off"), _, _) => settings.mode = flight_recorder::FlightMode::Off,
            ("mode", Some("metadata"), _, _) => {
                settings.mode = flight_recorder::FlightMode::Metadata
            }
            ("mode", Some("full"), _, _) => settings.mode = flight_recorder::FlightMode::Full,
            ("mode", _, _, _) => {
                *invalid_mode = true;
                notices.push(format!(
                    "flight.mode in {FILE} must be full, metadata or off. {SAFE}"
                ));
            }
            ("dir", Some(path), _, _) => {
                let path = Path::new(path);
                settings.dir = if path.is_absolute() {
                    Some(path.to_owned())
                } else {
                    path.strip_prefix("~").ok().and_then(|suffix| {
                        home.filter(|home| home.is_absolute())
                            .map(|home| home.join(suffix))
                    })
                };
                if settings.dir.is_none() {
                    notices.push(format!(
                        "Ignoring flight.dir in {FILE}: use an absolute path, ~ or ~/path. Using ~/.talaria/flights/."
                    ));
                }
            }
            ("max_bytes", _, Some(n), _) => settings.max_bytes = n,
            ("max_age_days", _, Some(n), _) => settings.max_age_days = n,
            ("max_pinned_bytes", _, Some(n), _) => settings.max_pinned_bytes = n,
            ("cast", _, _, Some(b)) => settings.cast = b,
            ("snapshots", _, _, Some(b)) => settings.snapshots = b,
            _ => notices.push(format!("Ignoring flight.{} in {FILE}.", notice_key(key))),
        }
    }
    settings
}

fn expand_user_path(raw: &str, home: Option<&Path>) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        Some(path.to_owned())
    } else if trimmed == "~" {
        home.filter(|home| home.is_absolute()).map(Path::to_owned)
    } else if let Some(suffix) = trimmed.strip_prefix("~/") {
        home.filter(|home| home.is_absolute())
            .map(|home| home.join(suffix))
    } else {
        None
    }
}

fn expand_program_path(raw: &str, home: Option<&Path>) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    if let Some(path) = expand_user_path(trimmed, home) {
        return (trimmed != "~").then_some(path);
    }
    let bare = !trimmed.contains('/')
        && !trimmed.contains('\\')
        && !trimmed.starts_with('~')
        && trimmed != "."
        && trimmed != "..";
    bare.then(|| PathBuf::from(trimmed))
}

fn read_hermes(section: &Table, home: Option<&Path>, notices: &mut Vec<String>) -> HermesConfig {
    let mut settings = HermesConfig::default();
    for (key, value) in section {
        match key.as_str() {
            "binary" => match value
                .as_str()
                .and_then(|raw| expand_program_path(raw, home))
            {
                Some(path) => settings.binary = Some(path),
                None => notices.push(format!(
                    "Ignoring hermes.binary in {FILE}: use an absolute path, ~/path or a program name."
                )),
            },
            "home" => match value.as_str().and_then(|raw| expand_user_path(raw, home)) {
                Some(path) => settings.home = Some(path),
                None => notices.push(format!(
                    "Ignoring hermes.home in {FILE}: use an absolute path, ~ or ~/path."
                )),
            },
            "default_profile" => match value.as_str().filter(|name| talaria_core::profiles::names::is_profile_slug(name)) {
                Some(name) => settings.default_profile = Some(name.to_owned()),
                None => notices.push(format!(
                    "Ignoring hermes.default_profile in {FILE}: use 1 to 64 lowercase letters, digits, hyphens or underscores starting with a letter or digit."
                )),
            },
            "default_remote" => match value
                .as_str()
                .map(str::trim)
                .filter(|name| hermes_client::remote::RemoteName::parse(name).is_ok())
            {
                Some(name) => settings.default_remote = Some(name.to_owned()),
                None => notices.push(format!(
                    "Ignoring hermes.default_remote in {FILE}: use 1 to 32 lowercase letters, digits or hyphens starting with a letter or digit."
                )),
            },
            _ => notices.push(format!(
                "Ignoring an unknown setting in [hermes] in {FILE}."
            )),
        }
    }
    settings
}

fn read_voice(section: &Table, notices: &mut Vec<String>) -> VoiceConfig {
    let mut voice = VoiceConfig::default();
    for (name, value) in section {
        match name.as_str() {
            "backend" => match value.as_str() {
                Some("hermes-gateway" | "client-bridge") => {
                    if let Some(backend) = value.as_str() {
                        voice.backend = backend.to_owned();
                    }
                }
                _ => notices.push(
                    "[voice] backend must be hermes-gateway or client-bridge; using hermes-gateway."
                        .into(),
                ),
            },
            "capture_command" | "playback_command" => {
                let command = value
                    .as_array()
                    .and_then(|values| {
                        values
                            .iter()
                            .map(|value| value.as_str().map(str::to_owned))
                            .collect::<Option<Vec<_>>>()
                    })
                    .filter(|values| !values.is_empty() && !values[0].is_empty());
                if let Some(command) = command {
                    if name == "capture_command" {
                        voice.capture_command = command;
                    } else {
                        voice.playback_command = command;
                    }
                } else {
                    notices.push(format!(
                        "[voice] {name} must be a nonempty array of strings."
                    ));
                }
            }
            "remote_audio" => match value.as_bool() {
                Some(enabled) => voice.remote_audio = enabled,
                None => {
                    notices.push("[voice] remote_audio must be true or false; using false.".into())
                }
            },
            "client_submit_mode" => match value.as_str() {
                Some(mode @ ("draft" | "direct")) => voice.client_submit_mode = mode.to_owned(),
                _ => notices.push(
                    "[voice] client_submit_mode must be draft or direct; using draft.".into(),
                ),
            },
            "render_mode" => match value.as_str() {
                Some(mode @ ("strip" | "digest")) => voice.render_mode = mode.to_owned(),
                _ => notices.push("[voice] render_mode must be strip or digest; using strip.".into()),
            },
            "read_aloud" => match value.as_bool() {
                Some(enabled) => voice.read_aloud = enabled,
                None => {
                    notices.push("[voice] read_aloud must be true or false; using false.".into())
                }
            },
            "speak_max_chars" => match value.as_integer() {
                Some(count @ 100..=10_000) => {
                    voice.speak_max_chars = usize::try_from(count).unwrap_or(1_500)
                }
                _ => notices.push(
                    "[voice] speak_max_chars must be a whole number from 100 to 10000; using 1500."
                        .into(),
                ),
            },
            _ => notices.push(unknown_setting("voice", name)),
        }
    }
    voice
}

/// One-based line and column, in characters, of a byte offset. An offset at the end of the
/// text reports the last character.
fn line_column(text: &str, byte_offset: usize) -> (usize, usize) {
    if text.is_empty() {
        return (1, 1);
    }
    let mut offset = byte_offset.min(text.len());
    if offset == text.len() {
        offset = text
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index);
    }
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let head = &text[..offset];
    let line = head.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let column = head.chars().rev().take_while(|c| *c != '\n').count() + 1;
    (line, column)
}

fn read_configure(section: &Table, notices: &mut Vec<String>) -> Option<(String, String)> {
    for name in section.keys() {
        if name != "provider" && name != "model" {
            notices.push(unknown_setting("configure", name));
        }
    }
    let provider = section.get("provider");
    let model = section.get("model");
    match (provider, model) {
        (None, None) => None,
        (Some(Value::String(provider)), Some(Value::String(model)))
            if !provider.trim().is_empty() && !model.trim().is_empty() =>
        {
            Some((provider.clone(), model.clone()))
        }
        _ => {
            notices.push("[configure] provider and model must both be non-empty strings; using the next available model.".into());
            None
        }
    }
}

fn read_keys(section: &Table, notices: &mut Vec<String>) -> BTreeMap<String, Vec<String>> {
    let mut keys = BTreeMap::new();
    for (name, value) in section {
        let shown = notice_key(name);
        match value {
            Value::String(chord) => {
                keys.insert(name.clone(), vec![chord.clone()]);
            }
            Value::Array(items) => {
                let mut chords = Vec::new();
                for (index, item) in items.iter().enumerate() {
                    match item.as_str() {
                        Some(chord) => chords.push(chord.to_string()),
                        None => notices.push(format!(
                            "[keys] {shown} in {FILE}: item {} is not a key name; ignoring it.",
                            index + 1
                        )),
                    }
                }
                if items.is_empty() || !chords.is_empty() {
                    keys.insert(name.clone(), chords);
                }
            }
            _ => notices.push(format!(
                "[keys] {shown} in {FILE} must be a key name or a list of key names; using the \
                 default."
            )),
        }
    }
    keys
}

fn read_status(section: &Table, notices: &mut Vec<String>) -> StatusConfig {
    let mut status = Config::default().status;
    for (name, value) in section {
        match name.as_str() {
            "command" => match value.as_str() {
                Some(command) if command.trim().is_empty() => notices.push(format!(
                    "status.command in {FILE} is empty; the status command is off."
                )),
                Some(command) => status.command = Some(command.to_string()),
                None => notices.push(format!(
                    "status.command in {FILE} must be a text string; the status command is off."
                )),
            },
            "interval_seconds" => match value.as_integer() {
                Some(seconds) if INTERVAL_RANGE.contains(&seconds) => {
                    status.interval_seconds = seconds.unsigned_abs();
                }
                _ => notices.push(format!(
                    "status.interval_seconds in {FILE} must be a whole number from 1 to 3600; \
                     using {DEFAULT_STATUS_INTERVAL_SECONDS}."
                )),
            },
            _ => notices.push(unknown_setting("status", name)),
        }
    }
    status
}

fn read_environment(section: &Table, notices: &mut Vec<String>) -> EnvironmentConfig {
    let mut environment = Config::default().environment;
    for (name, value) in section {
        if name != "allowlist" {
            notices.push(unknown_setting("environment", name));
            continue;
        }
        let names: Option<Vec<String>> = value.as_array().and_then(|items| {
            items
                .iter()
                .map(|item| item.as_str().map(str::to_string))
                .collect()
        });
        match names {
            Some(names) => environment.allowlist = names,
            None => notices.push(format!(
                "environment.allowlist in {FILE} must be a list of variable names; using an \
                 empty list."
            )),
        }
    }
    environment
}

fn read_theme(section: &Table, notices: &mut Vec<String>) -> ThemeConfig {
    let mut theme = Config::default().theme;
    for (name, value) in section {
        match name.as_str() {
            "mode" => match value.as_str() {
                Some("auto") => theme.mode = ThemeMode::Auto,
                Some("light") => theme.mode = ThemeMode::Light,
                Some("dark") => theme.mode = ThemeMode::Dark,
                _ => notices.push("[theme] mode must be auto, light or dark; using auto.".into()),
            },
            "follow_hermes_skin" => match value.as_bool() {
                Some(follow) => theme.follow_hermes_skin = follow,
                None => notices
                    .push("[theme] follow_hermes_skin must be true or false; using true.".into()),
            },
            "colors" => match value.as_str() {
                Some("auto") => theme.colors = ColorsSetting::Auto,
                Some("truecolor") => theme.colors = ColorsSetting::TrueColor,
                Some("256") => theme.colors = ColorsSetting::Ansi256,
                Some("16") => theme.colors = ColorsSetting::Ansi16,
                Some("none") => theme.colors = ColorsSetting::None,
                _ => notices.push(
                    "[theme] colors must be auto, truecolor, 256, 16 or none; using auto.".into(),
                ),
            },
            "file" => match value.as_str().filter(|id| crate::theme_file::valid_id(id)) {
                Some(id) => theme.file = Some(id.to_owned()),
                None => notices
                    .push("[theme] file must be a valid theme identifier; ignoring it.".into()),
            },
            "profiles" => match value.as_table() {
                Some(profiles) => {
                    for (profile, value) in profiles {
                        let shown = notice_key(profile);
                        match value.as_table() {
                            Some(settings) => {
                                for (key, value) in settings {
                                    if key != "file" {
                                        notices.push(format!("[theme.profiles.{shown}] unknown setting {}. Ignoring it.", notice_key(key)));
                                    } else if let Some(id) =
                                        value.as_str().filter(|id| crate::theme_file::valid_id(id))
                                    {
                                        theme.profiles.insert(profile.clone(), id.to_owned());
                                    } else {
                                        notices.push(format!("[theme.profiles.{shown}] file must be a valid theme identifier; ignoring it."));
                                    }
                                }
                            }
                            None => notices.push(format!(
                                "[theme.profiles.{shown}] must be a table; ignoring it."
                            )),
                        }
                    }
                }
                None => notices.push("[theme] profiles must be a table; ignoring it.".into()),
            },
            "name" => notices.push(
                "theme.name is no longer used: Talaria follows the Hermes skin (see /skin and \
                 /theme)."
                    .into(),
            ),
            _ => notices.push(unknown_setting("theme", name)),
        }
    }
    theme
}

fn read_ui(section: &Table, notices: &mut Vec<String>) -> UiConfig {
    let mut ui = Config::default().ui;
    for (name, value) in section {
        match name.as_str() {
            "work_panel" => match value.as_bool() {
                Some(enabled) => ui.work_panel = enabled,
                None => notices.push("[ui] work_panel must be true or false; using false.".into()),
            },
            "menu_bar" => match value.as_bool() {
                Some(enabled) => ui.menu_bar = enabled,
                None => notices.push("[ui] menu_bar must be true or false; using false.".into()),
            },
            "mouse" => match value.as_bool() {
                Some(enabled) => ui.mouse = enabled,
                None => notices.push("[ui] mouse must be true or false; using false.".into()),
            },
            "reasoning" => match value.as_str() {
                Some("collapsed") => {
                    ui.reasoning = talaria_core::layout::ReasoningDisplay::Collapsed;
                }
                Some("full") => ui.reasoning = talaria_core::layout::ReasoningDisplay::Full,
                _ => notices.push(
                    "[ui] reasoning must be \"collapsed\" or \"full\"; using \"collapsed\".".into(),
                ),
            },
            "tool_verbosity" => match value.as_str().and_then(ToolVerbosity::parse) {
                Some(verbosity) => ui.tool_verbosity = verbosity,
                None => notices.push(
                    "[ui] tool_verbosity must be \"full\", \"compact\", \"quiet\" or \"off\"; using \"compact\"."
                        .into(),
                ),
            },
            "reduced_motion" => match value.as_bool() {
                Some(reduced) => ui.reduced_motion = reduced,
                None => {
                    notices.push("[ui] reduced_motion must be true or false; using false.".into());
                }
            },
            "startup_header" => match value.as_str() {
                Some("full") => ui.startup_header = StartupHeader::Full,
                Some("compact") => ui.startup_header = StartupHeader::Compact,
                Some("off") => ui.startup_header = StartupHeader::Off,
                _ => notices.push(
                    "[ui] startup_header must be \"full\", \"compact\" or \"off\"; using \"full\"."
                        .into(),
                ),
            },
            "fold_read_only" => match value.as_bool() {
                Some(fold) => ui.fold_read_only = fold,
                None => {
                    notices.push("[ui] fold_read_only must be true or false; using true.".into());
                }
            },
            "fold_repeated_calls" => match value.as_bool() {
                Some(fold) => ui.fold_repeated_calls = fold,
                None => notices.push(
                    "[ui] fold_repeated_calls must be true or false; using true.".into(),
                ),
            },
            _ => notices.push(unknown_setting("ui", name)),
        }
    }
    ui
}

fn read_terminal(section: &Table, notices: &mut Vec<String>) -> TerminalConfig {
    let mut terminal = Config::default().terminal;
    for (name, value) in section {
        match name.as_str() {
            "paste_burst" => match value.as_str() {
                Some("auto") => terminal.paste_burst = PasteBurstSetting::Auto,
                Some("always") => terminal.paste_burst = PasteBurstSetting::Always,
                Some("off") => terminal.paste_burst = PasteBurstSetting::Off,
                _ => notices.push(
                    "[terminal] paste_burst must be \"auto\", \"always\" or \"off\"; using \"auto\"."
                        .into(),
                ),
            },
            "semantic_prompts" => match value.as_bool() {
                Some(enabled) => terminal.semantic_prompts = enabled,
                None => notices.push(
                    "[terminal] semantic_prompts must be true or false; using true.".into(),
                ),
            },
            _ => notices.push(unknown_setting("terminal", name)),
        }
    }
    terminal
}

fn read_composer(section: &Table, notices: &mut Vec<String>) -> ComposerConfig {
    let mut composer = ComposerConfig::default();
    for (name, value) in section {
        if name == "vim" {
            if let Some(enabled) = value.as_bool() {
                composer.vim = enabled;
            } else {
                notices.push(
                    "composer.vim in ~/.talaria/config.toml must be true or false; using false."
                        .into(),
                );
            }
            continue;
        }
        let fallback = match name.as_str() {
            "paste_collapse_lines" => DEFAULT_PASTE_COLLAPSE_LINES,
            "paste_collapse_chars" => DEFAULT_PASTE_COLLAPSE_CHARS,
            _ => {
                notices.push(unknown_setting("composer", name));
                continue;
            }
        };
        match value.as_integer() {
            Some(number) if number >= 0 => {
                let count = usize::try_from(number).unwrap_or(fallback);
                if name == "paste_collapse_lines" {
                    composer.paste_collapse_lines = count;
                } else {
                    composer.paste_collapse_chars = count;
                }
            }
            _ => notices.push(format!(
                "composer.{name} in {FILE} must be a non-negative whole number; using {fallback}."
            )),
        }
    }
    composer
}

/// Whether startup should open the composer with vim on.
#[must_use]
pub fn composer_starts_with_vim(config: &Config) -> bool {
    config.composer.vim
}

/// Whether a history-search key is redo for a focused vim composer.
///
#[must_use]
pub fn vim_redo_claim(
    history_search: bool,
    composer_focused: bool,
    vim_normal_or_visual: bool,
) -> bool {
    history_search && composer_focused && vim_normal_or_visual
}

fn read_subagents(section: &Table, notices: &mut Vec<String>) -> crate::subagents::SubagentsConfig {
    let mut config = crate::subagents::SubagentsConfig::default();
    for key in ["poll_s", "tail_poll_ms", "dock_rows"] {
        let Some(value) = section.get(key) else {
            continue;
        };
        let (min, max, fallback) = match key {
            "poll_s" => (2, 60, 5),
            "tail_poll_ms" => (1000, 10000, 2000),
            _ => (0, 10, 3),
        };
        let number = match value.as_integer() {
            Some(number) if (min..=max).contains(&number) => number as u64,
            _ => {
                notices.push(format!(
                    "[subagents] {key} must be an integer from {min} to {max}; using {fallback}."
                ));
                fallback as u64
            }
        };
        match key {
            "poll_s" => config.poll_s = number,
            "tail_poll_ms" => config.tail_poll_ms = number,
            _ => config.dock_rows = number as u16,
        }
    }
    for key in section
        .keys()
        .filter(|key| !matches!(key.as_str(), "poll_s" | "tail_poll_ms" | "dock_rows"))
    {
        notices.push(unknown_setting("subagents", key));
    }
    config
}

fn read_panes(section: &Table, notices: &mut Vec<String>) -> crate::panes::PaneSettings {
    use crate::panes::{DirectionSetting, MultiplexerSetting, PaneSettings};
    let mut settings = PaneSettings::default();
    for (name, value) in section {
        match name.as_str() {
            "multiplexer" => {
                settings.multiplexer = match value.as_str() {
                    Some("auto") => MultiplexerSetting::Auto,
                    Some("herdr") => MultiplexerSetting::Herdr,
                    Some("tmux") => MultiplexerSetting::Tmux,
                    Some("zellij") => MultiplexerSetting::Zellij,
                    Some("off") => MultiplexerSetting::Off,
                    _ => {
                        notices.push(
                            "[panes] multiplexer must be auto, herdr, tmux, zellij or off; using auto."
                                .into(),
                        );
                        MultiplexerSetting::Auto
                    }
                }
            }
            "direction" => {
                settings.direction = match value.as_str() {
                    Some("auto") => DirectionSetting::Auto,
                    Some("right") => DirectionSetting::Right,
                    Some("down") => DirectionSetting::Down,
                    _ => {
                        notices.push(
                            "[panes] direction must be auto, right or down; using auto.".into(),
                        );
                        DirectionSetting::Auto
                    }
                }
            }
            "focus" => match value.as_bool() {
                Some(focus) => settings.focus = focus,
                None => notices.push("[panes] focus must be true or false; using false.".into()),
            },
            _ => notices.push(unknown_setting("panes", name)),
        }
    }
    settings
}

fn read_fleet(section: &Table, notices: &mut Vec<String>) -> crate::fleet::FleetConfig {
    let mut fleet = crate::fleet::FleetConfig::default();
    for (name, value) in section {
        match name.as_str() {
            "enabled" => match value.as_bool() {
                Some(enabled) => fleet.enabled = enabled,
                None => {
                    notices.push("[fleet] enabled must be true or false; using true.".into());
                }
            },
            "hot_poll_ms" => {
                fleet.hot_poll = std::time::Duration::from_millis(
                    u64::try_from(read_fleet_whole(
                        value,
                        1000,
                        10_000,
                        2000,
                        "hot_poll_ms",
                        notices,
                    ))
                    .unwrap_or(2000),
                );
            }
            "cold_poll_ms" => {
                fleet.cold_poll = std::time::Duration::from_millis(
                    u64::try_from(read_fleet_whole(
                        value,
                        2000,
                        30_000,
                        4000,
                        "cold_poll_ms",
                        notices,
                    ))
                    .unwrap_or(4000),
                );
            }
            "backstop_s" => {
                fleet.backstop = std::time::Duration::from_secs(
                    u64::try_from(read_fleet_whole(value, 10, 300, 30, "backstop_s", notices))
                        .unwrap_or(30),
                );
            }
            "quiet_after_s" => {
                fleet.quiet_after = std::time::Duration::from_secs(
                    u64::try_from(read_fleet_whole(
                        value,
                        0,
                        86_400,
                        600,
                        "quiet_after_s",
                        notices,
                    ))
                    .unwrap_or(600),
                );
            }
            _ => notices.push(unknown_setting("fleet", name)),
        }
    }
    fleet
}

/// A whole number in `min..=max`. Out of range is clamped. Anything else uses `fallback`.
fn read_fleet_whole(
    value: &Value,
    min: i64,
    max: i64,
    fallback: i64,
    key: &str,
    notices: &mut Vec<String>,
) -> i64 {
    match value.as_integer() {
        Some(number) if (min..=max).contains(&number) => number,
        Some(number) => {
            let clamped = number.clamp(min, max);
            notices.push(format!(
                "[fleet] {key} must be a whole number from {min} to {max}; using {clamped}."
            ));
            clamped
        }
        None => {
            notices.push(format!(
                "[fleet] {key} must be a whole number from {min} to {max}; using {fallback}."
            ));
            fallback
        }
    }
}

// Quoted TOML keys can contain paths and terminal controls.
fn notice_key(key: &str) -> &str {
    if key.len() <= 80
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        key
    } else {
        "<unknown>"
    }
}

fn unknown_setting(table: &str, key: &str) -> String {
    let key = notice_key(key);
    format!("Ignoring {table}.{key} in {FILE}: it is not a known setting.")
}

fn read_comforts(
    table: &str,
    section: &Table,
    config: &mut Config,
    notices: &mut Vec<String>,
    from_disk: bool,
) {
    for (key, value) in section {
        match (table,key.as_str()) {
            ("editor","command") => match value.as_str() {
                Some(text) => config.editor.command=text.into(),
                None => notices.push(format!("editor.command in {FILE} must be a text string; using the default.")),
            },
            ("editor","open_command") => match value.as_str() {
                Some(text) => config.editor.open_command=text.into(),
                None => notices.push(format!("editor.open_command in {FILE} must be a text string; using the default.")),
            },
            ("herdr","report_state") => match value.as_bool() {
                Some(enabled) => config.herdr.report_state=enabled,
                None => notices.push(format!("{table}.{key} in {FILE} must be true or false; using true.")),
            },
            ("herdr", "allow_hc_slash_commands") => match value.as_bool() {
                Some(allow) => config.herdr.allow_hc_slash_commands = allow,
                None => notices.push(format!(
                    "herdr.allow_hc_slash_commands in {FILE} must be true or false; using true."
                )),
            },
            ("herdr", "enabled" | "binary" | "poll_interval_ms" | "workspace_filter") => {
                notices.push(format!(
                    "Ignoring herdr.{key} in {FILE}: legacy Herdr polling was retired; use hc ls --json."
                ));
            }
            ("notifications","done_after_seconds") => match value.as_integer() {
                Some(n) if (0..=86400).contains(&n) => config.notifications.done_after_seconds=n as u64,
                _ => notices.push("[notifications] done_after_seconds must be a whole number from 0 to 86400; using 20.".into()),
            },
            ("notifications", "bell" | "desktop" | "speech") => {
                let Some(items)=value.as_array().filter(|items| items.iter().all(|v|v.as_str().is_some())) else {
                    notices.push(format!("[notifications] {key} must be a list of notification kinds; using the default.")); continue;
                };
                let mut kinds=Vec::new();
                for item in items {
                    let text=item.as_str().unwrap_or_default();
                    let kind = match text {
                        "needs_you" => AlertKind::NeedsYou,
                        "done" => AlertKind::Done,
                        "failed" => AlertKind::Failed,
                        _ => {
                            let detail = if from_disk { String::new() } else { format!(" \"{}\"", notice_key(text)) };
                            notices.push(format!("Unknown notification kind{detail} in [notifications] {key}; it is ignored."));
                            continue;
                        }
                    };
                    if !kinds.contains(&kind) { kinds.push(kind); }
                }
                match key.as_str() { "bell" => config.notifications.bell=kinds, "desktop" => config.notifications.desktop=kinds, _ => config.notifications.speech=kinds }
            }
            ("notifications", "when") => match value.as_str() {
                Some("always") => config.notifications.when = AlertWhen::Always,
                Some("unfocused") => config.notifications.when = AlertWhen::Unfocused,
                _ => notices.push(
                    "[notifications] when must be \"always\" or \"unfocused\"; using \"always\"."
                        .into(),
                ),
            },
            ("notifications", "fleet_needs_you" | "fleet_finished") => {
                let scope = match value.as_str() {
                    Some("all") => Some(FleetScope::All),
                    Some("watched") => Some(FleetScope::Watched),
                    Some("off") => Some(FleetScope::Off),
                    _ => None,
                };
                match (key.as_str(), scope) {
                    ("fleet_needs_you", Some(scope)) => config.notifications.fleet_needs_you = scope,
                    ("fleet_needs_you", None) => notices.push(
                        "[notifications] fleet_needs_you must be \"all\", \"watched\" or \"off\"; using \"all\"."
                            .into(),
                    ),
                    ("fleet_finished", Some(scope)) => config.notifications.fleet_finished = scope,
                    ("fleet_finished", None) => notices.push(
                        "[notifications] fleet_finished must be \"all\", \"watched\" or \"off\"; using \"watched\"."
                            .into(),
                    ),
                    _ => {}
                }
            }
            _ => notices.push(unknown_setting(table,key)),
        }
    }
}

/// Read a configuration file, using a sibling backup for config.toml.
#[must_use]
pub fn load_file(path: &Path) -> LoadedConfig {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    load_file_with_home(path, home.as_deref()).0
}

fn read_regular(path: &Path) -> io::Result<(String, fs::Metadata)> {
    // Opening a named pipe at startup must not wait for another process.
    let mut flags = rustix::fs::OFlags::NONBLOCK;
    if path.extension().is_some_and(|ext| ext == "last-good") {
        flags |= rustix::fs::OFlags::NOFOLLOW;
    }
    let mut file = fs::File::options()
        .read(true)
        .custom_flags(flags.bits() as i32)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok((text, metadata))
}

fn load_file_with_home(path: &Path, home: Option<&Path>) -> (LoadedConfig, Option<Vec<u8>>) {
    let problem = match read_regular(path) {
        Ok((text, _)) => match parse_with_home(&text, home, true) {
            Ok(loaded) => {
                let bytes = loaded.state.problem.is_none().then(|| text.into_bytes());
                return (loaded, bytes);
            }
            Err(problem) => problem,
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
            return (LoadedConfig::missing(), None);
        }
        Err(_) => FileProblem::Unreadable,
    };
    // Never follow a chain of backups or treat an invalid privacy setting as recoverable.
    let backup = if path.file_name().is_some_and(|name| name == "config.toml") {
        read_backup(&path.with_added_extension("last-good"), home)
    } else {
        None
    };
    (recover(problem, backup), None)
}

fn read_backup(path: &Path, home: Option<&Path>) -> Option<(LoadedConfig, u64)> {
    let (text, metadata) = read_regular(path).ok()?;
    let loaded = parse_with_home(&text, home, true).ok()?;
    let age = metadata
        .modified()
        .ok()?
        .elapsed()
        .unwrap_or_default()
        .as_secs();
    loaded.state.problem.is_none().then_some((loaded, age))
}

fn recover(problem: FileProblem, backup: Option<(LoadedConfig, u64)>) -> LoadedConfig {
    let reason = match problem {
        FileProblem::Syntax {
            line: Some(line),
            column: Some(column),
        } => format!("Syntax error in {FILE} at line {line}, column {column}."),
        FileProblem::Syntax { .. } => format!("Syntax error in {FILE}."),
        FileProblem::Unreadable => format!("Talaria could not read {FILE}."),
        FileProblem::InvalidPrivacyValue { .. } => {
            unreachable!("only read and parse errors recover")
        }
    };
    let Some((mut loaded, age_seconds)) = backup else {
        let mut loaded = LoadedConfig::missing();
        loaded.state.source = SettingsSource::Defaults;
        loaded.fail_safe(problem);
        loaded.notices.push(format!("{reason} {SAFE}"));
        return loaded;
    };
    let mode = match loaded.config.flight.mode {
        FlightMode::Off => "off",
        FlightMode::Metadata => "metadata",
        FlightMode::Full => "full",
    };
    let history = if loaded.config.history.save {
        "on"
    } else {
        "off"
    };
    let hermes = &loaded.config.hermes;
    let target = if let Some(remote) = &hermes.default_remote {
        format!(" The backup selects remote gateway {remote} by default.")
    } else if hermes.home.is_some() || hermes.binary.is_some() {
        " The local gateway settings come from the backup.".to_owned()
    } else {
        String::new()
    };
    loaded.state = LoadState {
        source: SettingsSource::LastGood { age_seconds },
        problem: Some(problem),
        fail_safe: false,
    };
    loaded.notices.insert(0, format!(
        "{reason} Using {BACKUP} ({age_seconds} seconds old). Recording mode is {mode} and history saving is {history}.{target} Delete {BACKUP} to reset."
    ));
    loaded
}

/// Path of the user configuration file under `home`.
#[must_use]
pub fn user_config_path(home: &Path) -> PathBuf {
    home.join(".talaria").join("config.toml")
}

/// Read `<home>/.talaria/config.toml`.
#[must_use]
pub fn load_user_config(home: &Path) -> LoadedConfig {
    load_user_config_with_bytes(Some(home)).0
}

/// Return the exact input alongside its settings only when it is safe to back up.
#[must_use]
pub fn load_user_config_with_bytes(home: Option<&Path>) -> (LoadedConfig, Option<Vec<u8>>) {
    match home.filter(|path| !path.as_os_str().is_empty()) {
        Some(home) => load_file_with_home(&user_config_path(home), Some(home)),
        None => (LoadedConfig::missing(), None),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_valid_hermes_default_profile_and_warns_on_invalid_slug() {
        for name in ["default", "engineer-1_a", &"a".repeat(64)] {
            let loaded = super::parse(&format!("[hermes]\ndefault_profile = '{name}'"));
            assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
            assert_eq!(loaded.config.hermes.default_profile.as_deref(), Some(name));
        }
        for value in [
            "'../other'",
            "' work'",
            "'UPPER'",
            "'-bad'",
            "''",
            "42",
            r#""a\nb""#,
            &format!("'{}'", "a".repeat(65)),
        ] {
            let loaded = super::parse(&format!(
                "[hermes]\ndefault_profile = {value}\ndefault_remote = 'work'"
            ));
            assert_eq!(loaded.config.hermes.default_profile, None);
            assert_eq!(loaded.config.hermes.default_remote.as_deref(), Some("work"));
            assert!(
                loaded
                    .notices
                    .iter()
                    .any(|s| s.contains("hermes.default_profile") && !s.contains("../other"))
            );
        }
    }

    #[test]
    fn the_zone_offset_is_the_one_in_force_at_the_time_asked_for() {
        // New York moves its clocks forward at 07:00 UTC on Sunday 14 March 2027.
        let offset = |seconds| {
            super::zone_at(seconds, Some("America/New_York")).map(|zone| zone.minutes_east)
        };
        assert_eq!(
            offset(1_804_939_200),
            Some(-300),
            "Saturday 13 March, 12:00 UTC"
        );
        assert_eq!(
            offset(1_805_133_900),
            Some(-240),
            "Monday 15 March, 18:05 UTC"
        );
    }

    use super::{
        ColorsSetting, Config, DEFAULT_STATUS_INTERVAL_SECONDS, ThemeMode, load_file,
        load_user_config, parse, user_config_path,
    };

    #[test]
    fn configure_model_requires_a_valid_pair() {
        let loaded = parse("[configure]\nprovider = 'example'\nmodel = 'model'\n");
        assert!(loaded.notices.is_empty());
        assert_eq!(
            loaded.config.configure,
            Some(("example".into(), "model".into()))
        );
        for text in [
            "[configure]\nprovider = 'example'\n",
            "[configure]\nprovider = 4\nmodel = 'model'\n",
            "[configure]\nprovider = 'example'\nmodel = '  '\n",
        ] {
            let loaded = parse(text);
            assert!(loaded.config.configure.is_none());
            assert_eq!(loaded.notices.len(), 1);
        }
        assert!(parse("[configure]\n").notices.is_empty());
    }

    #[test]
    fn missing_file_gives_defaults() {
        let home = tempfile::tempdir().unwrap();
        let loaded = load_user_config(home.path());
        assert!(loaded.notices.is_empty());
        assert_eq!(loaded.config, Config::default());
        assert!(loaded.config.keys.is_empty());
        assert!(loaded.config.status.command.is_none());
        assert_eq!(
            loaded.config.status.interval_seconds,
            DEFAULT_STATUS_INTERVAL_SECONDS
        );
        assert!(loaded.config.environment.allowlist.is_empty());

        let path = user_config_path(home.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "[keys]\nsubmit = \"enter\"\n[status]\ninterval_seconds = 5\n[environment]\nallowlist = []\n",
        )
        .unwrap();
        let loaded = load_file(&path);
        assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
        assert_eq!(
            loaded.config.keys.get("submit").map(Vec::as_slice),
            Some(["enter".to_string()].as_slice())
        );
        assert_eq!(loaded.config.status.interval_seconds, 5);
        assert!(loaded.config.environment.allowlist.is_empty());
    }

    #[test]
    fn bad_file_fails_safe_with_one_notice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut safe = Config::default();
        safe.flight.mode = flight_recorder::FlightMode::Metadata;
        safe.history.save = false;
        for text in [b"x = 1\ny = = 2\n".as_slice(), b"\xff"] {
            std::fs::write(&path, text).unwrap();
            let loaded = load_file(&path);
            assert_eq!(loaded.config, safe);
            assert_eq!(loaded.notices.len(), 1);
            let notice = &loaded.notices[0];
            assert!(
                notice.contains("~/.talaria/config.toml")
                    && !notice.contains(path.to_str().unwrap())
            );
            assert!(notice.contains("metadata") && notice.contains("history"));
            if text.is_ascii() {
                assert!(notice.contains("line 2, column 5"), "{notice}");
            }
        }
        let loaded = load_file(dir.path());
        assert_eq!(loaded.config, safe);
        assert_eq!(loaded.notices.len(), 1);
    }

    #[test]
    fn privacy_errors_apply_after_both_sections_and_preserve_other_keys() {
        for text in [
            "[history]\nsave=true\n[flight]\nmode=123\ncast=false\n",
            "[flight]\nmode='full'\ncast=false\n[history]\nsave=1\n",
            "[flight]\nmode='typo'\ncast=false\n[history]\nsave='yes'\n",
        ] {
            let loaded = parse(text);
            assert_eq!(
                loaded.config.flight.mode,
                flight_recorder::FlightMode::Metadata
            );
            assert!(!loaded.config.history.save);
            assert!(!loaded.config.flight.cast);
            assert!(loaded.config.herdr.report_state);
        }
    }

    #[test]
    fn recovery_describes_local_target_without_its_path() {
        let home = tempfile::tempdir().unwrap();
        let path = user_config_path(home.path());
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "[broken\n").unwrap();
        std::fs::write(
            path.with_added_extension("last-good"),
            "[hermes]\nhome='/private-user'\n[flight]\nmode='off'\n",
        )
        .unwrap();
        let loaded = load_user_config(home.path());
        assert_eq!(loaded.config.flight.mode, flight_recorder::FlightMode::Off);
        let notice = loaded.notices.join(" ");
        assert!(notice.contains("local") && notice.contains("gateway"));
        assert!(!notice.contains("private-user"));
    }

    #[test]
    fn unknown_names_reported_once() {
        // #227: [theme] and [ui] are known tables now, so two typo tables stand in.
        let loaded =
            parse("[theme_typo]\n\n[ui_typo]\n\n[status]\ncolour = 1\n\n[environment]\nx = 1\n");
        assert_eq!(
            loaded.notices,
            vec![
                "Ignoring status.colour in ~/.talaria/config.toml: it is not a known setting."
                    .to_string(),
                "Ignoring environment.x in ~/.talaria/config.toml: it is not a known setting."
                    .to_string(),
                "Ignoring [theme_typo] in ~/.talaria/config.toml: Talaria does not read it yet."
                    .to_string(),
                "Ignoring [ui_typo] in ~/.talaria/config.toml: Talaria does not read it yet."
                    .to_string(),
            ]
        );
        assert_eq!(loaded.config.status.interval_seconds, 5);
        assert!(loaded.config.environment.allowlist.is_empty());
    }

    #[test]
    fn composer_bad_value_uses_the_default() {
        let lines = "composer.paste_collapse_lines in ~/.talaria/config.toml must be a \
                     non-negative whole number; using 5.";
        let chars = "composer.paste_collapse_chars in ~/.talaria/config.toml must be a \
                     non-negative whole number; using 2000.";
        for text in [
            "[composer]\npaste_collapse_lines = -1\n",
            "[composer]\npaste_collapse_lines = 1.5\n",
            "[composer]\npaste_collapse_lines = \"x\"\n",
        ] {
            let loaded = parse(text);
            assert_eq!(loaded.notices, vec![lines.to_string()], "{text}");
            assert_eq!(loaded.config.composer.paste_collapse_lines, 5);
        }
        let loaded = parse("[composer]\npaste_collapse_chars = -1\ncolour = 1\n");
        assert_eq!(
            loaded.notices,
            vec![
                "Ignoring composer.colour in ~/.talaria/config.toml: it is not a known setting."
                    .to_string(),
                chars.to_string(),
            ]
        );
        assert_eq!(loaded.config.composer.paste_collapse_chars, 2000);
        let loaded = parse("[composer]\npaste_collapse_lines = 0\npaste_collapse_chars = 0\n");
        assert!(loaded.notices.is_empty());
        assert_eq!(loaded.config.composer.paste_collapse_lines, 0);
        assert_eq!(loaded.config.composer.paste_collapse_chars, 0);
    }

    #[test]
    fn wrong_values_fall_back_with_a_notice() {
        let interval = "status.interval_seconds in ~/.talaria/config.toml must be a whole number \
                        from 1 to 3600; using 5.";
        for text in [
            "[status]\ninterval_seconds = \"x\"\n",
            "[status]\ninterval_seconds = 0\n",
            "[status]\ninterval_seconds = 3601\n",
        ] {
            let loaded = parse(text);
            assert_eq!(loaded.notices, vec![interval.to_string()], "{text}");
            assert_eq!(loaded.config.status.interval_seconds, 5);
        }

        let loaded = parse("[status]\ncommand = 5\n");
        assert_eq!(
            loaded.notices,
            vec![
                "status.command in ~/.talaria/config.toml must be a text string; the status \
                 command is off."
                    .to_string()
            ]
        );
        assert!(loaded.config.status.command.is_none());

        let loaded = parse("[status]\ncommand = \"   \"\n");
        assert_eq!(
            loaded.notices,
            vec![
                "status.command in ~/.talaria/config.toml is empty; the status command is off."
                    .to_string()
            ]
        );
        assert!(loaded.config.status.command.is_none());

        let loaded = parse("[environment]\nallowlist = \"EDITOR\"\n");
        assert_eq!(
            loaded.notices,
            vec![
                "environment.allowlist in ~/.talaria/config.toml must be a list of variable \
                 names; using an empty list."
                    .to_string()
            ]
        );
        assert!(loaded.config.environment.allowlist.is_empty());

        let loaded = parse("status = 5\n");
        assert_eq!(
            loaded.notices,
            vec![
                "status in ~/.talaria/config.toml must be a table; using the defaults for it."
                    .to_string()
            ]
        );
        assert_eq!(loaded.config.status.interval_seconds, 5);

        let loaded = parse("[keys]\nsubmit = 3\n");
        assert_eq!(
            loaded.notices,
            vec![
                "[keys] submit in ~/.talaria/config.toml must be a key name or a list of key \
                 names; using the default."
                    .to_string()
            ]
        );
        assert!(!loaded.config.keys.contains_key("submit"));

        let loaded = parse("[keys]\nyank = [\"ctrl+y\", 3]\n");
        assert_eq!(
            loaded.notices,
            vec![
                "[keys] yank in ~/.talaria/config.toml: item 2 is not a key name; ignoring it."
                    .to_string()
            ]
        );
        assert_eq!(
            loaded.config.keys.get("yank").map(Vec::as_slice),
            Some(["ctrl+y".to_string()].as_slice())
        );
    }

    #[test]
    fn theme_and_ui_tables() {
        let loaded = parse("");
        assert!(loaded.notices.is_empty());
        assert_eq!(loaded.config.theme.mode, ThemeMode::Auto);
        assert!(loaded.config.theme.follow_hermes_skin);
        assert_eq!(loaded.config.theme.colors, ColorsSetting::Auto);
        assert!(!loaded.config.ui.reduced_motion);

        let loaded = parse(
            "[theme]\nmode = \"dark\"\nfollow_hermes_skin = false\ncolors = \"256\"\n\n\
             [ui]\nreduced_motion = true\n",
        );
        assert!(loaded.notices.is_empty());
        assert_eq!(loaded.config.theme.mode, ThemeMode::Dark);
        assert!(!loaded.config.theme.follow_hermes_skin);
        assert_eq!(loaded.config.theme.colors, ColorsSetting::Ansi256);
        assert!(loaded.config.ui.reduced_motion);

        let loaded = parse("[theme]\nmode = \"purple\"\n");
        assert_eq!(
            loaded.notices,
            vec!["[theme] mode must be auto, light or dark; using auto.".to_string()]
        );
        assert_eq!(loaded.config.theme.mode, ThemeMode::Auto);

        let loaded = parse("[theme]\nfollow_hermes_skin = 7\n");
        assert_eq!(
            loaded.notices,
            vec!["[theme] follow_hermes_skin must be true or false; using true.".to_string()]
        );
        assert!(loaded.config.theme.follow_hermes_skin);

        let loaded = parse("[theme]\ncolors = \"rainbow\"\n");
        assert_eq!(
            loaded.notices,
            vec![
                "[theme] colors must be auto, truecolor, 256, 16 or none; using auto.".to_string()
            ]
        );
        assert_eq!(loaded.config.theme.colors, ColorsSetting::Auto);

        let loaded = parse("[ui]\nreduced_motion = \"sometimes\"\n");
        assert_eq!(
            loaded.notices,
            vec!["[ui] reduced_motion must be true or false; using false.".to_string()]
        );
        assert!(!loaded.config.ui.reduced_motion);

        let loaded = parse("[theme]\nname = \"ares\"\n");
        assert_eq!(
            loaded.notices,
            vec![
                "theme.name is no longer used: Talaria follows the Hermes skin (see /skin and /theme)."
                    .to_string()
            ]
        );

        let loaded = parse("[theme]\nunknown_key = 1\n");
        assert_eq!(
            loaded.notices,
            vec![
                "Ignoring theme.unknown_key in ~/.talaria/config.toml: it is not a known setting."
                    .to_string()
            ]
        );
    }

    #[test]
    fn hermes_table_parses_valid_targets_and_expands_tilde() {
        let home = std::path::Path::new("/example-user");
        let loaded = super::parse_with_home(
            "[hermes]\nbinary = \"~/.local/bin/hermes\"\nhome = \"~/custom-hermes\"\ndefault_remote = \"work-1\"\n",
            Some(home),
            true,
        ).unwrap();
        assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
        assert_eq!(
            loaded.config.hermes.binary,
            Some(std::path::PathBuf::from("/example-user/.local/bin/hermes"))
        );
        assert_eq!(
            loaded.config.hermes.home,
            Some(std::path::PathBuf::from("/example-user/custom-hermes"))
        );
        assert_eq!(
            loaded.config.hermes.default_remote.as_deref(),
            Some("work-1")
        );

        let bare = super::parse_with_home(
            "[hermes]\nbinary = \"hermes\"\nhome = \"/opt/hermes\"\n",
            Some(home),
            true,
        )
        .unwrap();
        assert!(bare.notices.is_empty(), "{:?}", bare.notices);
        assert_eq!(
            bare.config.hermes.binary,
            Some(std::path::PathBuf::from("hermes"))
        );
        assert_eq!(
            bare.config.hermes.home,
            Some(std::path::PathBuf::from("/opt/hermes"))
        );
    }

    #[test]
    fn hermes_table_rejects_invalid_values_without_leaking_paths() {
        let home = std::path::Path::new("/secret-operator-home");
        let loaded = super::parse_with_home(
            "[hermes]\nbinary = \"./secret-dir/hermes\"\nhome = \"~alice/secret\"\ndefault_remote = \"BAD_REMOTE\"\n\"/home/alice/private-key\" = true\n",
            Some(home),
            true,
        ).unwrap();
        assert!(loaded.config.hermes.binary.is_none());
        assert!(loaded.config.hermes.home.is_none());
        assert!(loaded.config.hermes.default_remote.is_none());
        assert_eq!(loaded.notices.len(), 4, "{:?}", loaded.notices);
        for notice in &loaded.notices {
            assert!(!notice.contains("secret-operator-home"), "{notice}");
            assert!(!notice.contains("secret-dir"), "{notice}");
            assert!(!notice.contains("alice"), "{notice}");
            assert!(!notice.contains("private-key"), "{notice}");
            assert!(!notice.contains("BAD_REMOTE"), "{notice}");
        }
    }

    #[test]
    fn startup_header_parses_all_values_and_defaults_to_full() {
        let default = super::parse("");
        assert_eq!(default.config.ui.startup_header, super::StartupHeader::Full);
        assert!(default.notices.is_empty());

        for (raw, expected) in [
            ("full", super::StartupHeader::Full),
            ("compact", super::StartupHeader::Compact),
            ("off", super::StartupHeader::Off),
        ] {
            let loaded = super::parse(&format!("[ui]\nstartup_header = \"{raw}\"\n"));
            assert!(loaded.notices.is_empty(), "{raw}: {:?}", loaded.notices);
            assert_eq!(loaded.config.ui.startup_header, expected);
        }
    }

    #[test]
    fn startup_header_invalid_value_falls_back_to_full_with_plain_notice() {
        for input in [
            "[ui]\nstartup_header = \"minimal\"\n",
            "[ui]\nstartup_header = 42\n",
            "[ui]\nstartup_header = true\n",
        ] {
            let loaded = super::parse(input);
            assert_eq!(loaded.config.ui.startup_header, super::StartupHeader::Full);
            assert_eq!(
                loaded.notices,
                vec![
                    "[ui] startup_header must be \"full\", \"compact\" or \"off\"; using \"full\"."
                        .to_string()
                ]
            );
            assert!(!loaded.notices[0].contains("minimal"));
        }
    }

    #[test]
    fn terminal_settings_parse_all_values_and_defaults() {
        let default = super::parse("");
        assert_eq!(default.config.terminal, super::TerminalConfig::default());
        assert_eq!(
            default.config.terminal.paste_burst,
            super::PasteBurstSetting::Auto
        );
        assert!(default.config.terminal.semantic_prompts);
        assert!(default.notices.is_empty());

        for (raw, expected) in [
            ("auto", super::PasteBurstSetting::Auto),
            ("always", super::PasteBurstSetting::Always),
            ("off", super::PasteBurstSetting::Off),
        ] {
            let loaded = super::parse(&format!(
                "[terminal]\npaste_burst = \"{raw}\"\nsemantic_prompts = false\n"
            ));
            assert!(loaded.notices.is_empty(), "{raw}: {:?}", loaded.notices);
            assert_eq!(loaded.config.terminal.paste_burst, expected);
            assert!(!loaded.config.terminal.semantic_prompts);
        }
    }

    #[test]
    fn terminal_invalid_values_and_unknown_keys_fall_back_with_plain_notices() {
        let loaded = super::parse(
            "[terminal]\npaste_burst = \"fast\"\nsemantic_prompts = \"yes\"\nextra = true\n",
        );
        assert_eq!(loaded.config.terminal, super::TerminalConfig::default());
        assert_eq!(loaded.notices.len(), 3, "{:?}", loaded.notices);
        assert!(
            loaded
                .notices
                .iter()
                .any(|notice| notice.contains("[terminal] paste_burst"))
        );
        assert!(
            loaded
                .notices
                .iter()
                .any(|notice| notice.contains("[terminal] semantic_prompts"))
        );
        assert!(
            loaded
                .notices
                .iter()
                .any(|notice| notice.contains("terminal.extra"))
        );

        let non_table = super::parse("terminal = false\n");
        assert_eq!(non_table.config.terminal, super::TerminalConfig::default());
        assert_eq!(
            non_table.notices,
            vec!["terminal in ~/.talaria/config.toml must be a table; using the defaults for it."]
        );
    }
}
