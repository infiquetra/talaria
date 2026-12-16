//! Guided `talaria setup` wizard, read-only `--check`, and atomic `[hermes]` config updates.

use std::fs::{self, OpenOptions};
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use clap::Parser;
use hermes_client::remote::{RemoteConfig, RemoteName, TokenStore};
use hermes_client::rpc::CallOptions;
use hermes_client::{
    Client, DiscoverOptions, Endpoint, EnsurePolicy, Purpose, Scope, connect, discover_with,
    handshake, mint_ticket,
};
use hermes_contract::methods::legacy::model_options;
use hermes_contract::schemas::{ModelOptionProvider, ModelOptionsParams};
use talaria_app::bg::{
    LaunchError, LaunchOutcome, exit_code as bg_exit_code, render_json as render_bg_json,
    render_text as render_bg_text,
};
use talaria_app::config::HermesConfig;
use talaria_app::failure::{self, LaunchFailure};
use talaria_app::headless::input::{MAX_STDIN_BYTES, PromptError, assemble_prompt};

use crate::args::Cli;

const UPSTREAM_INSTALL_CMD: &str =
    "curl -fsSL https://hermes-agent.nousresearch.com/install.sh | bash";

pub(crate) const SETUP_HINT: &str = "Run `talaria setup` in an interactive terminal to configure Hermes or connect a remote gateway.";

/// Options for the guided setup command.
#[derive(Clone, Debug, Parser)]
#[command(
    name = "talaria setup",
    about = "Configure local Hermes, adopt an existing home or pair a remote gateway"
)]
pub struct SetupArgs {
    /// Verify the resolved Hermes target without changing files or prompting.
    #[arg(long)]
    pub check: bool,
    /// Hermes profile to verify or configure providers for.
    #[arg(long)]
    pub profile: Option<String>,
    /// Paste the callback URL during remote sign-in instead of using a local listener.
    #[arg(long)]
    pub paste: bool,
    /// Print the remote sign-in URL instead of opening a browser automatically.
    #[arg(long)]
    pub no_browser: bool,
}

/// Outcome of an interactive setup run, used when bare `talaria` transitions into a live session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupOutcome {
    LocalReady {
        binary: Option<PathBuf>,
        home: Option<PathBuf>,
    },
    RemoteReady {
        name: String,
    },
    Done,
    Aborted(u8),
}

/// Startup target resolution outcome shared by `main.rs` and `setup_cmd`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetResolution {
    Local,
    Remote(String),
    Missing { reason: String },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct HermesSectionUpdate {
    binary: Option<String>,
    home: Option<String>,
    default_remote: Option<String>,
}

/// Parse `talaria setup` arguments, including the leading `setup` word.
pub fn parse(args: &[String]) -> Result<SetupArgs, clap::Error> {
    SetupArgs::try_parse_from(
        std::iter::once("talaria setup".to_owned()).chain(args.iter().skip(1).cloned()),
    )
}

/// True when `HERMES_HOME` is explicitly set to an existing directory that either has no gateway
/// socket markers yet or has a live gateway answering a bounded read-only identify call.
/// Used so non-terminal interactive launches directed at an explicit local home still report the
/// standard terminal-required usage error.
#[must_use]
pub fn has_explicit_existing_hermes_home_clean() -> bool {
    if !has_hermes_home_env() {
        return false;
    }
    let home = hermes_client::default_home();
    let Ok(meta) = fs::symlink_metadata(&home) else {
        return false;
    };
    if !meta.is_dir() {
        return false;
    }
    let has_marker = fs::symlink_metadata(home.join("gateway.sock")).is_ok()
        || fs::symlink_metadata(home.join("gateway.sock.path")).is_ok();
    if has_marker {
        return local_gateway_answers(&home);
    }
    true
}

/// True when `HERMES_HOME` is set to a non-empty value.
#[must_use]
pub fn has_hermes_home_env() -> bool {
    std::env::var_os("HERMES_HOME")
        .and_then(|value| value.into_string().ok())
        .is_some_and(|value| !value.trim().is_empty())
}

/// True when the command line explicitly passes `--profile` before `--`.
#[must_use]
pub fn has_explicit_profile_flag(args: &[String]) -> bool {
    for arg in args {
        if arg == "--" {
            break;
        }
        if arg == "--profile" || arg.starts_with("--profile=") {
            return true;
        }
    }
    false
}

/// An explicit profile selects a persona on the chosen host.
#[must_use]
pub fn has_explicit_local_override(cli: &Cli, home_set: bool) -> bool {
    cli.local || home_set
}

/// Compute the effective local Hermes home using the same precedence as runtime discovery:
/// `HERMES_HOME` > configured `[hermes] home` > default `~/.hermes`.
#[must_use]
pub fn effective_hermes_home(configured_home: Option<&Path>) -> PathBuf {
    if has_hermes_home_env() {
        hermes_client::default_home()
    } else if let Some(configured) = configured_home {
        configured.to_path_buf()
    } else {
        hermes_client::default_home()
    }
}

/// True when the effective local Hermes home directory contains a `gateway.sock` or
/// `gateway.sock.path` entry. Used only so interactive `--no-ensure` launches can draw Frame 1
/// before running `discover_with(..., EnsurePolicy::Never)` inside the live session loop.
#[must_use]
pub fn has_gateway_entry(hermes: &HermesConfig) -> bool {
    let home = effective_hermes_home(hermes.home.as_deref());
    home.is_dir()
        && (fs::symlink_metadata(home.join("gateway.sock")).is_ok()
            || fs::symlink_metadata(home.join("gateway.sock.path")).is_ok())
}

/// Resolve whether startup has a usable local or remote Hermes target.
///
/// Stale configured paths, missing configured binaries, or deleted `default_remote` aliases
/// resolve as [`TargetResolution::Missing`] so first-run recovery or deterministic remediation
/// can run.
#[must_use]
pub fn resolve_startup_target(hermes: &HermesConfig, explicit_local: bool) -> TargetResolution {
    if !explicit_local && let Some(alias) = hermes.default_remote.as_deref() {
        let resolved = crate::remote::talaria_home()
            .ok()
            .and_then(|home| crate::remote::Remotes::load(&home).ok())
            .and_then(|remotes| remotes.get(alias).ok());
        return match resolved {
            Some(_) => TargetResolution::Remote(alias.to_owned()),
            None => TargetResolution::Missing {
                reason: format!(
                    "configured default_remote \"{}\" is not defined in remotes.toml.",
                    crate::remote::visible(alias)
                ),
            },
        };
    }

    let effective_home = effective_hermes_home(hermes.home.as_deref());
    let explicit_home_ok = if has_hermes_home_env() {
        effective_home.is_dir()
    } else {
        hermes.home.as_deref().is_none_or(Path::is_dir)
    };
    let binary_ok = match hermes.binary.as_deref() {
        Some(configured) => resolve_configured_binary(configured).is_some(),
        None => find_executable_on_path("hermes").is_some(),
    };
    if binary_ok && explicit_home_ok {
        return TargetResolution::Local;
    }
    if local_gateway_answers(&effective_home) {
        return TargetResolution::Local;
    }

    let reason = if has_hermes_home_env() {
        "the Hermes home selected by HERMES_HOME is not available and no Hermes executable was found."
            .to_owned()
    } else if hermes.binary.is_some() || hermes.home.is_some() {
        "the configured Hermes target in ~/.talaria/config.toml is not available.".to_owned()
    } else {
        "no local Hermes installation or default remote gateway is configured.".to_owned()
    };
    TargetResolution::Missing { reason }
}

/// Emit a missing-target remediation error through the caller's expected output format (`-p`
/// text/JSON/stream-json, `--bg` text/JSON, or standard two-line stderr), preserving input usage
/// validation errors ahead of exit-4 missing-target results.
pub fn emit_missing_target_error(cli: &Cli, started: Instant, reason: &str) -> u8 {
    let next_step = SETUP_HINT;
    if cli.print {
        return crate::print::run_print_missing_target(cli, started, reason, next_step);
    }
    if cli.bg {
        let launch = match cli.clone().into_launch() {
            Ok(launch) => launch,
            Err(error) => {
                let failure = LaunchFailure::from(error);
                let _ = io::stderr().lock().write_all(failure.render().as_bytes());
                return 2;
            }
        };
        crate::args::start_flight("bg");
        let preflight = if launch.folder.is_dir() {
            launch
                .record
                .as_deref()
                .map(talaria_app::app::check_record_path)
                .transpose()
                .map(|_| ())
        } else {
            Err(failure::folder_unreadable())
        };
        if let Err(failure) = preflight {
            let _ = io::stderr().lock().write_all(failure.render().as_bytes());
            return failure.exit_code;
        }
        let bytes = if io::stdin().is_terminal() {
            None
        } else {
            let mut bytes = Vec::new();
            match io::stdin()
                .lock()
                .take((MAX_STDIN_BYTES + 1) as u64)
                .read_to_end(&mut bytes)
            {
                Ok(_) => Some(bytes),
                Err(_) => {
                    let _ = io::stderr().lock().write_all(
                        b"talaria: talaria --bg: standard input could not be read.\nNext step: Run talaria --help.\n",
                    );
                    return 2;
                }
            }
        };
        if let Err(error) = assemble_prompt(cli.prompt.as_deref(), bytes.as_deref()) {
            let what = match error {
                PromptError::Empty => {
                    "talaria --bg needs a prompt: pass it as an argument or on standard input."
                }
                PromptError::StdinTooLarge | PromptError::PromptTooLarge => {
                    "talaria --bg: the prompt is larger than 1 MiB."
                }
                PromptError::NotUtf8 => "talaria --bg: standard input is not valid UTF-8.",
            };
            let _ = io::stderr()
                .lock()
                .write_all(format!("talaria: {what}\nNext step: Run talaria --help.\n").as_bytes());
            return 2;
        }
        let json = cli.output_format.as_deref() == Some("json");
        let outcome = LaunchOutcome::NotStarted {
            error: LaunchError {
                what: reason.to_owned(),
                next_step: next_step.to_owned(),
            },
            closed_session: None,
            tree_removed: false,
            tree_kept: None,
        };
        let (text, errors) = render_bg_text(&outcome);
        let _ = io::stderr().lock().write_all(errors.as_bytes());
        let out = if json {
            format!("{}\n", render_bg_json(&outcome))
        } else {
            text
        };
        let _ = io::stdout().lock().write_all(out.as_bytes());
        return bg_exit_code(&outcome);
    }
    let failure = LaunchFailure {
        what: reason.to_owned(),
        next_step: next_step.to_owned(),
        exit_code: 1,
    };
    let _ = io::stderr().lock().write_all(failure.render().as_bytes());
    failure.exit_code
}

/// Bounded, read-only local gateway probe: true only when `discover_with(..., EnsurePolicy::Never)`
/// receives an `identify` answer from a live listener.
fn local_gateway_answers(home: &Path) -> bool {
    if !home.is_dir() {
        return false;
    }
    let has_marker = fs::symlink_metadata(home.join("gateway.sock")).is_ok()
        || fs::symlink_metadata(home.join("gateway.sock.path")).is_ok();
    if !has_marker {
        return false;
    }
    let home = home.to_path_buf();
    let probe = move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return false;
        };
        let options = DiscoverOptions {
            ensure: EnsurePolicy::Never,
            control_timeout: Duration::from_millis(500),
        };
        runtime.block_on(discover_with(&home, &options)).is_ok()
    };
    if tokio::runtime::Handle::try_current().is_ok() {
        std::thread::spawn(probe).join().unwrap_or(false)
    } else {
        probe()
    }
}

fn resolve_configured_binary(program: &Path) -> Option<PathBuf> {
    if program.is_absolute() {
        is_executable_file(program).then(|| program.to_path_buf())
    } else {
        find_executable_on_path(&program.to_string_lossy())
    }
}

/// Search `PATH` for an executable program matching `name`.
#[must_use]
pub fn find_executable_on_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let candidate = dir.join(name);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Entry point for `talaria setup [...]`. Never starts flight capture.
/// Prints the help a command line asks for and returns the exit code. `None` when the line
/// asks for anything else.
pub fn help(args: &[String]) -> Option<std::process::ExitCode> {
    crate::args::is_help(&parse(args)).then(|| run(args).into())
}

pub fn run(args: &[String]) -> u8 {
    let parsed = match parse(args) {
        Ok(parsed) => parsed,
        Err(error) => {
            if error.kind() == clap::error::ErrorKind::DisplayHelp {
                print!("{error}");
                return 0;
            }
            eprintln!("talaria setup: invalid arguments. Run talaria setup --help.");
            return 2;
        }
    };
    if parsed.check {
        return run_check(parsed.profile.as_deref());
    }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!(
            "talaria setup: an interactive terminal is required.\nNext step: run talaria setup in a terminal, or use talaria setup --check in scripts."
        );
        return 2;
    }
    match run_interactive(&parsed, false) {
        SetupOutcome::LocalReady { .. } | SetupOutcome::RemoteReady { .. } | SetupOutcome::Done => {
            0
        }
        SetupOutcome::Aborted(code) => code,
    }
}

/// Entry point for bare-TTY auto-entry when neither local Hermes nor `default_remote` resolves.
pub fn run_auto_entry(profile: &str) -> SetupOutcome {
    let args = SetupArgs {
        check: false,
        profile: Some(profile.to_owned()),
        paste: false,
        no_browser: false,
    };
    run_interactive(&args, true)
}

fn user_home_dir() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "could not determine HOME directory".to_owned())
}

fn load_user_hermes_config() -> HermesConfig {
    user_home_dir()
        .map(|home| talaria_app::config::load_user_config(&home).config.hermes)
        .unwrap_or_default()
}

fn build_runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|_| "could not start the async runtime".to_owned())
}

/// Strictly read-only check of the resolved Hermes target. Writes nothing in `~/.hermes` or
/// `~/.talaria` and never reads or suggests environment-variable credentials.
fn run_check(requested_profile: Option<&str>) -> u8 {
    let hermes = load_user_hermes_config();
    let runtime = match build_runtime() {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("talaria setup --check: {err}");
            return 1;
        }
    };
    if !has_hermes_home_env()
        && requested_profile.is_none()
        && let Some(remote_name) = hermes.default_remote.as_deref()
    {
        return runtime.block_on(check_remote_target(remote_name));
    }
    runtime.block_on(check_local_target(&hermes, requested_profile))
}

async fn check_remote_target(remote_name: &str) -> u8 {
    let home = match crate::remote::talaria_home() {
        Ok(home) => home,
        Err(err) => {
            eprintln!("talaria setup --check: {err}");
            return 1;
        }
    };
    let report = crate::remote::check_remote_readonly(&home, remote_name).await;
    match &report.url {
        Some(url) => println!("Remote gateway: {} ({url})", report.name),
        None => println!("Remote gateway: {}", report.name),
    }
    println!("Status: {}", report.status);
    println!("Credentials: {}", report.token_state);
    if let Some(gateway) = &report.gateway_status {
        println!("Gateway: {gateway}");
    }
    if let Some(next) = &report.next_step {
        println!("Next step: {next}");
    }
    if report.ok { 0 } else { 1 }
}

async fn check_local_target(hermes: &HermesConfig, requested_profile: Option<&str>) -> u8 {
    let home = effective_hermes_home(hermes.home.as_deref());
    let program_found = match hermes.binary.as_deref() {
        Some(path) => resolve_configured_binary(path).is_some(),
        None => find_executable_on_path("hermes").is_some(),
    };
    let options = DiscoverOptions {
        ensure: EnsurePolicy::Never,
        ..DiscoverOptions::default()
    };
    match discover_with(&home, &options).await {
        Ok(endpoint) => {
            if let Some(profile_name) = requested_profile.map(str::trim).filter(|p| !p.is_empty())
                && let Err(err) = endpoint.resolve_profile(profile_name)
            {
                eprintln!("talaria setup --check: {err}");
                return 1;
            }
            let profiles: Vec<&str> = endpoint
                .profiles()
                .iter()
                .map(|p| p.name.as_str())
                .collect();
            println!(
                "Local Hermes gateway: ready (profiles: {})",
                if profiles.is_empty() {
                    "default".to_owned()
                } else {
                    profiles.join(", ")
                }
            );
            if !program_found {
                println!(
                    "Note: the Hermes program was not found on PATH; gateway was already running."
                );
            }
            0
        }
        Err(err) => {
            eprintln!("talaria setup --check: {err}");
            if program_found {
                eprintln!("Next step: {}", err.next_step());
            } else {
                eprintln!(
                    "Next step: run `talaria setup` to install Hermes, record a custom path, or pair a remote gateway."
                );
            }
            1
        }
    }
}

fn run_interactive(args: &SetupArgs, will_enter_session: bool) -> SetupOutcome {
    let requested_profile = args
        .profile
        .as_deref()
        .map(str::trim)
        .filter(|profile| !profile.is_empty())
        .unwrap_or("default");
    loop {
        println!();
        println!("Talaria setup");
        println!("Choose how to connect Talaria to Hermes:");
        println!("  1. Install local Hermes (runs the official upstream installer)");
        println!("  2. Use an existing local Hermes binary and home path");
        println!("  3. Connect a remote Hermes gateway");
        println!();
        let Some(choice) = prompt_line("Select an option [1-3]: ") else {
            return SetupOutcome::Aborted(1);
        };
        match choice.trim() {
            "1" => match flow_install_local(will_enter_session, requested_profile) {
                InstallStep::Completed(outcome) => return outcome,
                InstallStep::Cancelled => continue,
            },
            "2" => return flow_custom_local(will_enter_session, requested_profile),
            "3" => return flow_remote(args, requested_profile),
            "" => continue,
            _ => {
                println!("Please enter 1, 2, or 3.");
            }
        }
    }
}

enum InstallStep {
    Completed(SetupOutcome),
    Cancelled,
}

fn flow_install_local(will_enter_session: bool, requested_profile: &str) -> InstallStep {
    println!();
    println!("Talaria will run the upstream Hermes installer:");
    println!("  {UPSTREAM_INSTALL_CMD}");
    println!("This downloads and executes the official Hermes installer script.");
    let Some(answer) =
        prompt_line("Type \"yes\" to run the installer, or anything else to cancel: ")
    else {
        return InstallStep::Completed(SetupOutcome::Aborted(1));
    };
    if !answer.trim().eq_ignore_ascii_case("yes") {
        println!("Installer cancelled.");
        return InstallStep::Cancelled;
    }

    let status = Command::new("bash")
        .arg("-c")
        .arg(UPSTREAM_INSTALL_CMD)
        .status();
    match status {
        Ok(exit) if exit.success() => {}
        Ok(exit) => {
            eprintln!(
                "talaria setup: the upstream Hermes installer exited with status {}.",
                exit.code().unwrap_or(1)
            );
            return InstallStep::Completed(SetupOutcome::Aborted(1));
        }
        Err(err) => {
            eprintln!("talaria setup: could not start the upstream Hermes installer ({err}).");
            return InstallStep::Completed(SetupOutcome::Aborted(1));
        }
    }

    let user_home = match user_home_dir() {
        Ok(home) => home,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return InstallStep::Completed(SetupOutcome::Aborted(1));
        }
    };
    let installed_binary = locate_installed_hermes(&user_home);
    let Some(binary) = installed_binary else {
        eprintln!(
            "talaria setup: installer finished, but the `hermes` program was not found on PATH or in ~/.local/bin."
        );
        return InstallStep::Completed(SetupOutcome::Aborted(1));
    };

    let configured_binary = if find_executable_on_path("hermes").is_some() {
        None
    } else {
        Some(binary.clone())
    };
    let existing = load_user_hermes_config();
    let preserved_home = existing.home.clone();
    let effective_home = effective_hermes_home(preserved_home.as_deref());
    if configured_binary.is_some() || existing.default_remote.is_some() || existing.binary.is_some()
    {
        let update = HermesSectionUpdate {
            binary: configured_binary
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            home: preserved_home
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            default_remote: None,
        };
        if let Err(err) =
            ProtectedHomes::for_setup(&user_home, &existing, None, Some(&effective_home)).and_then(
                |protected| save_hermes_config(&user_home, HermesEdit::Setup(&update), &protected),
            )
        {
            eprintln!("talaria setup: {err}");
            return InstallStep::Completed(SetupOutcome::Aborted(1));
        }
    }

    let runtime = match build_runtime() {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return InstallStep::Completed(SetupOutcome::Aborted(1));
        }
    };
    let options = DiscoverOptions {
        ensure: EnsurePolicy::Run {
            program: binary.clone(),
            timeout: Duration::from_secs(90),
        },
        ..DiscoverOptions::default()
    };
    match runtime.block_on(discover_with(&effective_home, &options)) {
        Ok(endpoint) => {
            println!("Hermes gateway is ready.");
            let readiness = runtime.block_on(check_provider_readiness(
                &effective_home,
                &endpoint,
                requested_profile,
            ));
            handle_provider_readiness(
                readiness,
                Some((&binary, &effective_home)),
                requested_profile,
                &runtime,
                &endpoint,
                will_enter_session,
            );
            InstallStep::Completed(SetupOutcome::LocalReady {
                binary: configured_binary,
                home: preserved_home,
            })
        }
        Err(err) => {
            eprintln!("talaria setup: Hermes installed, but gateway check failed: {err}");
            eprintln!("Next step: {}", err.next_step());
            InstallStep::Completed(SetupOutcome::Aborted(1))
        }
    }
}

fn locate_installed_hermes(user_home: &Path) -> Option<PathBuf> {
    if let Some(found) = find_executable_on_path("hermes") {
        return Some(found);
    }
    [
        user_home.join(".local/bin/hermes"),
        user_home.join("bin/hermes"),
        user_home.join(".hermes/hermes-agent/venv/bin/hermes"),
    ]
    .into_iter()
    .find(|candidate| is_executable_file(candidate))
}

fn flow_custom_local(will_enter_session: bool, requested_profile: &str) -> SetupOutcome {
    let user_home = match user_home_dir() {
        Ok(home) => home,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };
    let existing = load_user_hermes_config();
    let Some(raw_binary) = prompt_line("Path to the hermes binary (or press Enter to use PATH): ")
    else {
        return SetupOutcome::Aborted(1);
    };
    let Some(raw_home) =
        prompt_line("Path to the Hermes home directory (or press Enter for ~/.hermes): ")
    else {
        return SetupOutcome::Aborted(1);
    };

    let binary_trimmed = raw_binary.trim();
    let (configured_binary, effective_binary) = if binary_trimmed.is_empty() {
        let Some(found) = find_executable_on_path("hermes") else {
            eprintln!("talaria setup: `hermes` was not found on PATH.");
            return SetupOutcome::Aborted(1);
        };
        (None, found)
    } else {
        let resolved = match resolve_input_binary_path(binary_trimmed, &user_home) {
            Ok(path) => path,
            Err(err) => {
                eprintln!("talaria setup: {err}");
                return SetupOutcome::Aborted(1);
            }
        };
        (Some(resolved.clone()), resolved)
    };

    let home_trimmed = raw_home.trim();
    let configured_home = if home_trimmed.is_empty() {
        None
    } else {
        match resolve_input_home_path(home_trimmed, &user_home) {
            Ok(path) => Some(path),
            Err(err) => {
                eprintln!("talaria setup: {err}");
                return SetupOutcome::Aborted(1);
            }
        }
    };

    let effective_home = effective_hermes_home(configured_home.as_deref());
    let update = HermesSectionUpdate {
        binary: configured_binary
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned()),
        home: configured_home
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned()),
        default_remote: None,
    };
    if let Err(err) = ProtectedHomes::for_setup(
        &user_home,
        &existing,
        configured_home.as_deref(),
        Some(&effective_home),
    )
    .and_then(|protected| save_hermes_config(&user_home, HermesEdit::Setup(&update), &protected))
    {
        eprintln!("talaria setup: {err}");
        return SetupOutcome::Aborted(1);
    }

    if has_hermes_home_env() && configured_home.is_some() {
        println!(
            "Note: HERMES_HOME is set in this shell and takes precedence over [hermes] home in ~/.talaria/config.toml."
        );
    }

    let runtime = match build_runtime() {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };
    // Strictly read-only on the Hermes home directory: never start or modify anything inside it.
    let options = DiscoverOptions {
        ensure: EnsurePolicy::Never,
        ..DiscoverOptions::default()
    };
    match runtime.block_on(discover_with(&effective_home, &options)) {
        Ok(endpoint) => {
            println!("Adopted existing Hermes gateway.");
            let readiness = runtime.block_on(check_provider_readiness(
                &effective_home,
                &endpoint,
                requested_profile,
            ));
            handle_provider_readiness(
                readiness,
                Some((&effective_binary, &effective_home)),
                requested_profile,
                &runtime,
                &endpoint,
                will_enter_session,
            );
        }
        Err(err) => {
            println!("Saved Hermes settings in ~/.talaria/config.toml.");
            println!("Gateway check: {err}");
            println!(
                "You can start the gateway with `hermes gateway ensure --json` and configure providers with /providers."
            );
            let _ = prompt_line("Press Enter to continue: ");
        }
    }
    SetupOutcome::LocalReady {
        binary: configured_binary,
        home: configured_home,
    }
}

fn flow_remote(args: &SetupArgs, requested_profile: &str) -> SetupOutcome {
    let user_home = match user_home_dir() {
        Ok(home) => home,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };
    let existing_hermes = load_user_hermes_config();
    let effective_home = effective_hermes_home(existing_hermes.home.as_deref());
    let protected = match ProtectedHomes::for_setup(
        &user_home,
        &existing_hermes,
        None,
        Some(&effective_home),
    ) {
        Ok(protected) => protected,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };

    let raw_talaria_home = match crate::remote::talaria_home() {
        Ok(home) => home,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };
    // Validate both the remote write directory and ~/.talaria BEFORE any directory creation,
    // remotes.toml write, or sign-in.
    let verified_talaria_home = match validate_talaria_write_dir(&raw_talaria_home, &protected) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };
    if let Some(user_cfg_dir) = talaria_app::config::user_config_path(&user_home).parent()
        && let Err(err) = validate_talaria_write_dir(user_cfg_dir, &protected)
    {
        eprintln!("talaria setup: {err}");
        return SetupOutcome::Aborted(1);
    }

    let Some(raw_name) = prompt_line("Remote name (lowercase letters, digits, hyphens): ") else {
        return SetupOutcome::Aborted(1);
    };
    let name = match RemoteName::parse(raw_name.trim()) {
        Ok(name) => name,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };

    let Some(raw_url) = prompt_line("Remote gateway URL: ") else {
        return SetupOutcome::Aborted(1);
    };
    let base_url = match crate::remote::validate_remote_url(raw_url.trim()) {
        Ok(url) => url,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };

    // Never overwrite an existing remote name with a different URL (which could leave old tokens
    // paired to a new destination if sign-in fails or is cancelled).
    match crate::remote::Remotes::load(&verified_talaria_home) {
        Ok(remotes) => {
            if let Ok(existing) = remotes.get(name.as_str()) {
                let existing_norm = existing.base_url.as_str().trim_end_matches('/');
                let requested_norm = base_url.as_str().trim_end_matches('/');
                if existing_norm != requested_norm {
                    eprintln!(
                        "talaria setup: remote \"{}\" already exists with a different URL; remove it first with `talaria remote remove {}` before pairing a new address.",
                        name.as_str(),
                        name.as_str()
                    );
                    return SetupOutcome::Aborted(1);
                }
            }
        }
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    }

    let config = RemoteConfig {
        name: name.clone(),
        base_url,
        provider: None,
    };

    let runtime = match build_runtime() {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };

    // Complete PKCE sign-in BEFORE persisting remotes.toml, tokens, or config.toml.
    let tokens = match runtime.block_on(crate::remote::sign_in_remote(
        &config,
        args.no_browser,
        args.paste,
    )) {
        Ok(tokens) => tokens,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };

    // Re-verify write destination immediately before writing credentials or remotes.toml, and
    // commit the remote definition, tokens, and destination binding atomically under a lock.
    let verified_talaria_home = match validate_talaria_write_dir(&raw_talaria_home, &protected) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };
    let store = match crate::remote::commit_paired_remote(
        &verified_talaria_home,
        config.clone(),
        &tokens,
        crate::remote::PairingSlot::CreateOrSameUrl,
    ) {
        Ok(store) => store,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };
    println!("Signed in to remote \"{}\".", name.as_str());

    let update = HermesSectionUpdate {
        binary: None,
        home: None,
        default_remote: Some(name.as_str().to_owned()),
    };
    if let Err(err) = save_hermes_config(&user_home, HermesEdit::Setup(&update), &protected) {
        eprintln!("talaria setup: {err}");
        return SetupOutcome::Aborted(1);
    }
    println!(
        "Saved default_remote = \"{}\" in ~/.talaria/config.toml.",
        name.as_str()
    );

    match runtime.block_on(check_remote_provider_readiness(
        &config,
        &store,
        requested_profile,
    )) {
        RemoteReadiness::Ready {
            profiles,
            providers: 0,
        } => {
            println!(
                "Remote gateway ready (profiles: {}). No authenticated model provider yet; run /providers inside Talaria to configure one.",
                profiles.join(", ")
            );
        }
        RemoteReadiness::Ready {
            profiles,
            providers,
        } => {
            println!(
                "Remote gateway ready (profiles: {}; {providers} authenticated model provider(s)).",
                profiles.join(", ")
            );
        }
        RemoteReadiness::Unavailable(reason) => {
            println!(
                "Remote provider readiness was not verified during setup ({reason}). Check /providers once attached."
            );
        }
    }

    SetupOutcome::RemoteReady {
        name: name.as_str().to_owned(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ProviderReadiness {
    Ready(usize),
    NoneAuthenticated { profile: String },
    Unavailable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RemoteReadiness {
    Ready {
        profiles: Vec<String>,
        providers: usize,
    },
    Unavailable(String),
}

/// Count providers explicitly reported as authenticated (`Some(true)`). When zero providers are
/// confirmed authenticated and at least one omits `authenticated` (`None`), report readiness as
/// unknown rather than counting omitted entries as authenticated or claiming confirmed zero.
fn classify_provider_auth(providers: &[ModelOptionProvider]) -> Result<usize, String> {
    let authenticated = providers
        .iter()
        .filter(|provider| provider.authenticated == Some(true))
        .count();
    if authenticated > 0 {
        return Ok(authenticated);
    }
    if providers
        .iter()
        .any(|provider| provider.authenticated.is_none())
    {
        return Err("gateway did not report provider authentication status".to_owned());
    }
    Ok(0)
}

struct RemoteListProfiles;
impl hermes_contract::method::Method for RemoteListProfiles {
    const NAME: &'static str = "profiles.list";
    type Params = serde_json::Value;
    type Result = serde_json::Value;
}
impl hermes_contract::native::NativeMethod for RemoteListProfiles {}

async fn check_remote_provider_readiness(
    cfg: &RemoteConfig,
    store: &TokenStore,
    requested_profile: &str,
) -> RemoteReadiness {
    let ticket = match hermes_client::remote::ws_ticket::mint_ws_ticket(cfg, store).await {
        Ok(ticket) => ticket,
        Err(err) => return RemoteReadiness::Unavailable(err.to_string()),
    };
    let mut connection = match hermes_client::remote::connect::connect_remote(cfg, ticket).await {
        Ok(connection) => connection,
        Err(err) => return RemoteReadiness::Unavailable(err.to_string()),
    };
    if let Err(err) = handshake(&mut connection).await {
        return RemoteReadiness::Unavailable(err.to_string());
    }
    let (client, _inbound) = Client::start(connection.into_parts());
    let roster_result = client
        .call_with::<RemoteListProfiles>(
            serde_json::json!({}),
            CallOptions {
                timeout: Some(Duration::from_secs(5)),
            },
        )
        .await;
    let profiles: Vec<String> = match roster_result {
        Ok(value) => match value.get("profiles").and_then(serde_json::Value::as_array) {
            Some(items) => {
                let parsed: Vec<String> = items
                    .iter()
                    .filter_map(|item| {
                        item.get("name")
                            .or_else(|| item.get("id"))
                            .and_then(serde_json::Value::as_str)
                            .map(crate::remote::visible)
                            .filter(|name| !name.is_empty())
                    })
                    .collect();
                if parsed.is_empty() {
                    client.close().await;
                    return RemoteReadiness::Unavailable(
                        "the remote gateway reported no served profiles".to_owned(),
                    );
                }
                parsed
            }
            None => {
                client.close().await;
                return RemoteReadiness::Unavailable(
                    "the remote gateway returned an invalid profile roster".to_owned(),
                );
            }
        },
        Err(err) => {
            client.close().await;
            return RemoteReadiness::Unavailable(format!("could not list served profiles ({err})"));
        }
    };
    let wanted = requested_profile.trim();
    let Some(probe_profile) = profiles
        .iter()
        .find(|name| name.eq_ignore_ascii_case(wanted))
        .cloned()
    else {
        client.close().await;
        return RemoteReadiness::Unavailable(format!(
            "profile \"{}\" is not served by the remote gateway",
            crate::remote::visible(wanted)
        ));
    };
    let response = client
        .call_with::<model_options::Marker>(
            ModelOptionsParams {
                include_unconfigured: false,
                explicit_only: false,
                refresh: false,
                profile: Some(probe_profile),
                session_id: None,
            },
            CallOptions {
                timeout: Some(Duration::from_secs(5)),
            },
        )
        .await;
    client.close().await;
    match response {
        Ok(catalogue) => match classify_provider_auth(&catalogue.providers) {
            Ok(count) => RemoteReadiness::Ready {
                profiles,
                providers: count,
            },
            Err(reason) => RemoteReadiness::Unavailable(reason),
        },
        Err(err) => RemoteReadiness::Unavailable(err.to_string()),
    }
}

async fn check_provider_readiness(
    home: &Path,
    endpoint: &Endpoint,
    requested_profile: &str,
) -> ProviderReadiness {
    let resolved_profile = {
        let wanted = requested_profile.trim().to_lowercase();
        endpoint
            .profiles()
            .iter()
            .find(|profile| profile.name == wanted)
            .map(|profile| profile.name.clone())
            .unwrap_or_else(|| {
                if wanted.is_empty() {
                    "default".to_owned()
                } else {
                    wanted
                }
            })
    };
    let profile = match endpoint.resolve_profile(requested_profile) {
        Ok(profile) => profile,
        Err(err) => return ProviderReadiness::Unavailable(err.to_string()),
    };
    let ticket = match mint_ticket(
        home,
        endpoint,
        &profile,
        Purpose::Interactive,
        Scope::profile(),
    )
    .await
    {
        Ok(ticket) => ticket,
        Err(err) => return ProviderReadiness::Unavailable(err.to_string()),
    };
    let mut connection = match connect(endpoint, ticket).await {
        Ok(connection) => connection,
        Err(err) => return ProviderReadiness::Unavailable(err.to_string()),
    };
    if let Err(err) = handshake(&mut connection).await {
        return ProviderReadiness::Unavailable(err.to_string());
    }
    let (client, _inbound) = Client::start(connection.into_parts());
    // The local WebSocket ticket is already bound to `endpoint.resolve_profile(requested_profile)`.
    let response = client
        .call_with::<model_options::Marker>(
            ModelOptionsParams {
                include_unconfigured: false,
                explicit_only: false,
                refresh: false,
                profile: None,
                session_id: None,
            },
            CallOptions {
                timeout: Some(Duration::from_secs(10)),
            },
        )
        .await;
    client.close().await;
    match response {
        Ok(catalogue) => match classify_provider_auth(&catalogue.providers) {
            Ok(0) => ProviderReadiness::NoneAuthenticated {
                profile: resolved_profile,
            },
            Ok(count) => ProviderReadiness::Ready(count),
            Err(reason) => ProviderReadiness::Unavailable(reason),
        },
        Err(err) => ProviderReadiness::Unavailable(err.to_string()),
    }
}

fn handle_provider_readiness(
    readiness: ProviderReadiness,
    local_target: Option<(&Path, &Path)>,
    requested_profile: &str,
    runtime: &tokio::runtime::Runtime,
    endpoint: &Endpoint,
    will_enter_session: bool,
) {
    let _ = requested_profile;
    match readiness {
        ProviderReadiness::Ready(count) => {
            println!("Model providers ready ({count} authenticated).");
        }
        ProviderReadiness::NoneAuthenticated { profile } => {
            println!("No model provider is authenticated yet.");
            if let Some((program, hermes_home)) = local_target {
                let continue_action = if will_enter_session {
                    "continue into Talaria and run /providers"
                } else {
                    "finish setup and run /providers inside Talaria"
                };
                let display_cmd = format!(
                    "hermes --profile {} model",
                    crate::remote::visible(&profile)
                );
                let prompt = format!(
                    "Launch Hermes provider setup (`{display_cmd}`) now? [y/N] (press Enter to {continue_action}): "
                );
                if let Some(answer) = prompt_line(&prompt)
                    && matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
                {
                    let status = Command::new(program)
                        .args(["--profile", &profile, "model"])
                        .env("HERMES_HOME", hermes_home)
                        .status();
                    match status {
                        Ok(exit) if exit.success() => {
                            if let ProviderReadiness::Ready(count) = runtime
                                .block_on(check_provider_readiness(hermes_home, endpoint, &profile))
                            {
                                println!("Model providers ready ({count} authenticated).");
                            }
                        }
                        Ok(exit) => {
                            eprintln!(
                                "talaria setup: Hermes provider setup exited with status {}. You can also configure providers inside Talaria with /providers.",
                                exit.code().unwrap_or(1)
                            );
                        }
                        Err(err) => {
                            eprintln!(
                                "talaria setup: could not start Hermes provider setup ({err}). You can configure providers inside Talaria with /providers."
                            );
                        }
                    }
                }
            } else {
                println!("You can configure a provider inside Talaria with /providers.");
                let _ = prompt_line("Press Enter to continue: ");
            }
        }
        ProviderReadiness::Unavailable(reason) => {
            println!(
                "Could not verify model provider readiness ({reason}). Check /providers inside Talaria."
            );
            let prompt = if will_enter_session {
                "Press Enter to continue into Talaria: "
            } else {
                "Press Enter to finish setup: "
            };
            let _ = prompt_line(prompt);
        }
    }
}

/// Read one line from stdin without userspace read-ahead buffering, so subsequent readers
/// (such as remote `/dev/tty` paste or the live terminal event loop) never lose input bytes.
fn prompt_line(prompt: &str) -> Option<String> {
    print!("{prompt}");
    let _ = io::stdout().flush();
    read_unbuffered_line()
}

fn read_unbuffered_line() -> Option<String> {
    let stdin = io::stdin();
    let mut bytes = Vec::new();
    let mut saw_any = false;
    loop {
        let mut buf = [0u8; 1];
        match rustix::io::read(&stdin, &mut buf) {
            Ok(0) => {
                if !saw_any {
                    return None;
                }
                break;
            }
            Ok(_) => {
                saw_any = true;
                if buf[0] == b'\n' {
                    break;
                }
                if buf[0] != b'\r' {
                    bytes.push(buf[0]);
                }
            }
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return None,
        }
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn expand_input_path(raw: &str, user_home: &Path) -> Result<PathBuf, String> {
    if raw.chars().any(char::is_control) {
        return Err("path must not contain control characters".to_owned());
    }
    if raw == "~" {
        return Ok(user_home.to_path_buf());
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return Ok(user_home.join(rest));
    }
    if raw.starts_with('~') {
        return Err(
            "use an absolute path or ~/path (other users' ~name paths are not supported)"
                .to_owned(),
        );
    }
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        return Ok(path);
    }
    let cwd = std::env::current_dir()
        .map_err(|_| "could not resolve relative path against the current directory".to_owned())?;
    resolve_as_filesystem(&cwd.join(path))
}

fn resolve_input_binary_path(raw: &str, user_home: &Path) -> Result<PathBuf, String> {
    let bare = !raw.contains('/')
        && !raw.contains('\\')
        && !raw.starts_with('~')
        && raw != "."
        && raw != "..";
    if bare {
        return find_executable_on_path(raw).ok_or_else(|| {
            format!(
                "program \"{}\" was not found on PATH",
                crate::remote::visible(raw)
            )
        });
    }
    let expanded = expand_input_path(raw, user_home)?;
    let resolved = fs::canonicalize(&expanded).unwrap_or(expanded);
    if !resolved.is_absolute() || !is_executable_file(&resolved) {
        return Err("the specified Hermes binary does not exist or is not executable.".to_owned());
    }
    Ok(resolved)
}

fn resolve_input_home_path(raw: &str, user_home: &Path) -> Result<PathBuf, String> {
    let expanded = expand_input_path(raw, user_home)?;
    let resolved = fs::canonicalize(&expanded).unwrap_or(expanded);
    match fs::metadata(&resolved) {
        Ok(meta) if resolved.is_absolute() && meta.is_dir() => Ok(resolved),
        _ => Err("the specified Hermes home directory does not exist.".to_owned()),
    }
}

/// Resolve `path` as the filesystem resolves it from its original spelling: canonicalize the
/// longest existing prefix first (so symlinks resolve before `..`), then append the remaining
/// missing tail while rejecting any `..` or broken symbolic link in that tail.
fn resolve_as_filesystem(path: &Path) -> Result<PathBuf, String> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|_| "could not determine current working directory".to_owned())?
            .join(path)
    };
    let comps: Vec<Component<'_>> = abs.components().collect();
    for prefix_len in (1..=comps.len()).rev() {
        let mut prefix = PathBuf::new();
        for comp in &comps[..prefix_len] {
            prefix.push(comp.as_os_str());
        }
        let mut resolved = match fs::canonicalize(&prefix) {
            Ok(path) => path,
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return Err("could not resolve path against the filesystem.".to_owned()),
        };
        for comp in &comps[prefix_len..] {
            match comp {
                Component::ParentDir => {
                    return Err(
                        "path contains '..' after a non-existent component; refusing ambiguous path."
                            .to_owned(),
                    );
                }
                Component::CurDir => {}
                Component::Normal(part) => {
                    resolved.push(part);
                    match fs::symlink_metadata(&resolved) {
                        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                        _ => return Err("unresolved path component or broken symbolic link; refusing ambiguous path.".to_owned()),
                    }
                }
                Component::RootDir | Component::Prefix(_) => {
                    return Err("unexpected root component in path tail.".to_owned());
                }
            }
        }
        return Ok(resolved);
    }
    Err("could not resolve path against the filesystem.".to_owned())
}

fn profile_parent_root(path: &Path) -> Option<PathBuf> {
    let parent = path.parent()?;
    if parent.file_name().and_then(|name| name.to_str()) == Some("profiles") {
        parent.parent().map(Path::to_path_buf)
    } else {
        None
    }
}

/// Pure candidate list of every Hermes home directory that setup must never mutate:
/// `~/.hermes`, the `HERMES_HOME` home, the old configured home, the newly selected home,
/// the effective home, and the root above any `profiles/<name>` home.
fn protected_candidates(
    user_home: &Path,
    env_home: Option<&Path>,
    old_configured: Option<&Path>,
    selected_home: Option<&Path>,
    effective_home: Option<&Path>,
) -> Vec<PathBuf> {
    let mut raw = vec![user_home.join(".hermes")];
    if let Some(home) = env_home {
        raw.push(home.to_path_buf());
    }
    if let Some(home) = old_configured {
        raw.push(home.to_path_buf());
    }
    if let Some(home) = selected_home {
        raw.push(home.to_path_buf());
    }
    if let Some(home) = effective_home {
        raw.push(home.to_path_buf());
    }
    let mut out = Vec::new();
    for candidate in raw {
        let trimmed = strip_trailing_slashes(&candidate);
        if !out.contains(&trimmed) {
            out.push(trimmed.clone());
        }
        if let Some(root) = profile_parent_root(&trimmed) {
            let root = strip_trailing_slashes(&root);
            if !out.contains(&root) {
                out.push(root);
            }
        }
    }
    out
}

#[cfg(unix)]
fn existing_dev_ino(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|meta| (meta.dev(), meta.ino()))
}

#[derive(Debug, Clone)]
struct ProtectedEntry {
    resolved: PathBuf,
    #[cfg(unix)]
    dev_ino: Option<(u64, u64)>,
}

/// Resolved set of protected Hermes homes, matching by filesystem device/inode when directories
/// exist and falling back to resolved path prefixes.
#[derive(Debug, Clone)]
struct ProtectedHomes {
    entries: Vec<ProtectedEntry>,
}

impl ProtectedHomes {
    fn from_candidates(candidates: Vec<PathBuf>) -> Result<Self, String> {
        let mut entries = Vec::new();
        let mut add = |resolved: PathBuf| {
            #[cfg(unix)]
            let dev_ino = existing_dev_ino(&resolved);
            if !entries
                .iter()
                .any(|existing: &ProtectedEntry| existing.resolved == resolved)
            {
                entries.push(ProtectedEntry {
                    resolved,
                    #[cfg(unix)]
                    dev_ino,
                });
            }
        };
        for candidate in candidates {
            let resolved = resolve_as_filesystem(&candidate)
                .map_err(|err| format!("could not resolve the Hermes home safely. {err}"))?;
            if let Some(root) = profile_parent_root(&resolved) {
                add(root);
            }
            add(resolved);
        }
        Ok(Self { entries })
    }

    fn for_setup(
        user_home: &Path,
        configured: &HermesConfig,
        selected_home: Option<&Path>,
        effective_home: Option<&Path>,
    ) -> Result<Self, String> {
        let env_home = has_hermes_home_env().then(hermes_client::default_home);
        Self::from_candidates(protected_candidates(
            user_home,
            env_home.as_deref(),
            configured.home.as_deref(),
            selected_home,
            effective_home,
        ))
    }

    /// True if `destination` resolves at or inside any protected Hermes home.
    fn contains_destination(&self, destination: &Path) -> Result<bool, String> {
        let resolved_dest = resolve_as_filesystem(destination)?;
        #[cfg(unix)]
        {
            let mut ancestor: Option<&Path> = Some(resolved_dest.as_path());
            while let Some(dir) = ancestor {
                if let Some(id) = existing_dev_ino(dir)
                    && self.entries.iter().any(|entry| entry.dev_ino == Some(id))
                {
                    return Ok(true);
                }
                ancestor = dir.parent();
            }
        }
        Ok(self
            .entries
            .iter()
            .any(|entry| resolved_dest.starts_with(&entry.resolved)))
    }

    /// True if any protected Hermes home resolves at or inside `managed_dir` (so Talaria's
    /// credential directory cleanup or writes can never mutate an inner Hermes home).
    fn overlaps_managed_dir(&self, managed_dir: &Path) -> Result<bool, String> {
        if self.contains_destination(managed_dir)? {
            return Ok(true);
        }
        let resolved_dir = resolve_as_filesystem(managed_dir)?;
        #[cfg(unix)]
        if let Some(dir_id) = existing_dev_ino(&resolved_dir) {
            for entry in &self.entries {
                let mut ancestor: Option<&Path> = Some(entry.resolved.as_path());
                while let Some(cur) = ancestor {
                    if existing_dev_ino(cur) == Some(dir_id) {
                        return Ok(true);
                    }
                    ancestor = cur.parent();
                }
            }
        }
        Ok(self
            .entries
            .iter()
            .any(|entry| entry.resolved.starts_with(&resolved_dir)))
    }
}

fn strip_trailing_slashes(path: &Path) -> PathBuf {
    let raw = path.as_os_str().to_string_lossy();
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() && raw.starts_with('/') {
        PathBuf::from("/")
    } else if trimmed.is_empty() {
        path.to_path_buf()
    } else {
        PathBuf::from(trimmed)
    }
}

/// Validate a Talaria configuration/remotes directory AND every actual write destination inside
/// it (`config.toml`, `config.lock`, `remotes.toml`, `remotes.lock`, `remote-tokens`,
/// `remote-credentials`) before creating or writing any file or changing directory permissions.
///
/// Refuses symlinks on every target, refuses `..` in non-existent path tails, and refuses any
/// write destination resolving inside (or containing, for credential dirs) a protected Hermes home.
fn validate_talaria_write_dir(dir: &Path, protected: &ProtectedHomes) -> Result<PathBuf, String> {
    let trimmed = strip_trailing_slashes(dir);
    if let Ok(meta) = fs::symlink_metadata(&trimmed) {
        if meta.file_type().is_symlink() {
            return Err(
                "the Talaria configuration folder is a symbolic link; refusing to write through a link."
                    .to_owned(),
            );
        }
        if !meta.is_dir() {
            return Err("the Talaria configuration path is not a directory.".to_owned());
        }
    }
    for leaf in ["config.toml", "config.lock", "remotes.toml", "remotes.lock"] {
        if let Ok(meta) = fs::symlink_metadata(trimmed.join(leaf)) {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "{leaf} is a symbolic link; refusing to modify or replace a link."
                ));
            }
            if !meta.is_file() {
                return Err(format!("{leaf} is not a regular file."));
            }
        }
    }
    for subdir in ["remote-tokens", "remote-credentials"] {
        let path = trimmed.join(subdir);
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "{subdir} is a symbolic link; refusing to modify or replace a link."
                ));
            }
            if !meta.is_dir() {
                return Err(format!("{subdir} is not a directory."));
            }
        }
    }
    let resolved_dir = resolve_as_filesystem(&trimmed)?;
    let file_destinations = [
        trimmed.clone(),
        trimmed.join("config.toml"),
        trimmed.join("config.lock"),
        trimmed.join("remotes.toml"),
        trimmed.join("remotes.lock"),
    ];
    for destination in &file_destinations {
        if protected.contains_destination(destination)? {
            return Err(
                "refusing to write Talaria configuration or credentials inside the Hermes home directory."
                    .to_owned(),
            );
        }
    }
    for subdir in ["remote-tokens", "remote-credentials"] {
        if protected.overlaps_managed_dir(&trimmed.join(subdir))? {
            return Err(
                "refusing to write Talaria configuration or credentials inside the Hermes home directory."
                    .to_owned(),
            );
        }
    }
    Ok(resolved_dir)
}

enum HermesEdit<'a> {
    Setup(&'a HermesSectionUpdate),
    DefaultProfile(Option<&'a str>),
}

pub(crate) fn save_default_profile(profile: Option<&str>) -> Result<(), String> {
    let home = user_home_dir()?;
    let configured = load_user_hermes_config();
    let protected = ProtectedHomes::for_setup(&home, &configured, None, None)?;
    save_hermes_config(&home, HermesEdit::DefaultProfile(profile), &protected)
}

/// Atomically replace or append only the `[hermes]` table in `<user_home>/.talaria/config.toml`.
///
/// Refuses symlinks, refuses destinations inside Hermes home, creates files with mode `0o600`,
/// preserves all bytes outside `[hermes]`, verifies the parsed TOML before rename, and retries
/// if an intervening edit changed the file between read and persist.
fn save_hermes_config(
    user_home: &Path,
    edit: HermesEdit<'_>,
    protected_homes: &ProtectedHomes,
) -> Result<(), String> {
    let config_path = talaria_app::config::user_config_path(user_home);
    let Some(dir) = config_path.parent() else {
        return Err("could not determine ~/.talaria configuration directory".to_owned());
    };
    let _ = validate_talaria_write_dir(dir, protected_homes)?;
    ensure_safe_config_dir(dir)?;
    let _lock = acquire_config_lock(dir)?;

    for _attempt in 0..3 {
        let existing = read_existing_config_nofollow(&config_path)?;
        let updated = match edit {
            HermesEdit::Setup(update) => {
                let probe = talaria_app::config::parse(&render_hermes_section(update, "\n"));
                if !probe.notices.is_empty() {
                    return Err(
                        "generated [hermes] settings did not pass configuration validation."
                            .to_owned(),
                    );
                }
                replace_hermes_section_checked(&existing, update)?
            }
            HermesEdit::DefaultProfile(profile) => edit_default_profile(&existing, profile)?,
        };

        // Re-check symlink right before creating the temp file and replacing.
        if let Ok(meta) = fs::symlink_metadata(&config_path) {
            if meta.file_type().is_symlink() {
                return Err(
                    "~/.talaria/config.toml is a symbolic link; refusing to modify or replace it."
                        .to_owned(),
                );
            }
            if !meta.is_file() {
                return Err("~/.talaria/config.toml is not a regular file.".to_owned());
            }
        }

        let mut temp = tempfile::NamedTempFile::new_in(dir)
            .map_err(|_| "could not create temporary file in ~/.talaria".to_owned())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            temp.as_file()
                .set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|_| {
                    "could not set 0600 permissions on ~/.talaria/config.toml".to_owned()
                })?;
        }
        temp.write_all(updated.as_bytes())
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|_| "could not write ~/.talaria/config.toml".to_owned())?;

        // Detect an intervening edit before replacing so concurrent changes are never lost.
        let latest = read_existing_config_nofollow(&config_path)?;
        if latest != existing {
            continue;
        }

        temp.persist(&config_path)
            .map_err(|_| "could not atomically replace ~/.talaria/config.toml".to_owned())?;
        return Ok(());
    }
    Err(
        "~/.talaria/config.toml changed while saving; aborting to preserve concurrent edits."
            .to_owned(),
    )
}

fn acquire_config_lock(dir: &Path) -> Result<fs::File, String> {
    let lock_path = dir.join("config.lock");
    if let Ok(meta) = fs::symlink_metadata(&lock_path) {
        if meta.file_type().is_symlink() {
            return Err(
                "~/.talaria/config.lock is a symbolic link; refusing to modify or replace a link."
                    .to_owned(),
            );
        }
        if !meta.is_file() {
            return Err("~/.talaria/config.lock is not a regular file.".to_owned());
        }
    }
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let file = opts
        .open(&lock_path)
        .map_err(|_| "could not open ~/.talaria/config.lock".to_owned())?;
    let meta = file
        .metadata()
        .map_err(|_| "could not inspect ~/.talaria/config.lock".to_owned())?;
    if !meta.is_file() {
        return Err("~/.talaria/config.lock is not a regular file.".to_owned());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != rustix::process::geteuid().as_raw() {
            return Err("~/.talaria/config.lock is not owned by the current user.".to_owned());
        }
    }
    file.lock()
        .map_err(|_| "could not lock ~/.talaria/config.toml for update".to_owned())?;
    Ok(file)
}

fn ensure_safe_config_dir(dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => Err(
            "~/.talaria is a symbolic link; refusing to write configuration through a link."
                .to_owned(),
        ),
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err("~/.talaria is not a directory.".to_owned()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(dir)
                    .map_err(|_| "could not create ~/.talaria".to_owned())
            }
            #[cfg(not(unix))]
            {
                fs::create_dir_all(dir).map_err(|_| "could not create ~/.talaria".to_owned())
            }
        }
        Err(_) => Err("could not inspect ~/.talaria".to_owned()),
    }
}

fn read_existing_config_nofollow(path: &Path) -> Result<String, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(
                "~/.talaria/config.toml is a symbolic link; refusing to modify or replace it."
                    .to_owned(),
            );
        }
        Ok(meta) if !meta.is_file() => {
            return Err("~/.talaria/config.toml is not a regular file.".to_owned());
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(_) => return Err("could not inspect ~/.talaria/config.toml".to_owned()),
        Ok(_) => {}
    }

    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(_) => {
            return Err(
                "could not open ~/.talaria/config.toml (refusing symbolic links)".to_owned(),
            );
        }
    };
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|_| "could not read ~/.talaria/config.toml".to_owned())?;
    Ok(text)
}

fn extend_de_value_bounds(
    value: &toml::de::DeValue<'_>,
    min_start: &mut usize,
    max_end: &mut usize,
) {
    match value {
        toml::de::DeValue::Table(table) => {
            for (key, val) in table {
                let ks = key.span();
                let vs = val.span();
                *min_start = (*min_start).min(ks.start).min(vs.start);
                *max_end = (*max_end).max(ks.end).max(vs.end);
                extend_de_value_bounds(val.get_ref(), min_start, max_end);
            }
        }
        toml::de::DeValue::Array(items) => {
            for item in items {
                let s = item.span();
                *min_start = (*min_start).min(s.start);
                *max_end = (*max_end).max(s.end);
                extend_de_value_bounds(item.get_ref(), min_start, max_end);
            }
        }
        toml::de::DeValue::String(_)
        | toml::de::DeValue::Integer(_)
        | toml::de::DeValue::Float(_)
        | toml::de::DeValue::Boolean(_)
        | toml::de::DeValue::Datetime(_) => {}
    }
}

fn collect_dotted_entry_line_ranges(
    existing: &str,
    value: &toml::de::DeValue<'_>,
    ranges: &mut Vec<(usize, usize)>,
) {
    if let toml::de::DeValue::Table(table) = value {
        for (subkey, subval) in table {
            let is_inline = existing
                .get(subval.span().start..)
                .is_some_and(|rest| rest.starts_with('{'));
            if matches!(subval.get_ref(), toml::de::DeValue::Table(_)) && !is_inline {
                collect_dotted_entry_line_ranges(existing, subval.get_ref(), ranges);
            } else {
                let mut min_start = subkey.span().start.min(subval.span().start);
                let mut max_end = subkey.span().end.max(subval.span().end);
                extend_de_value_bounds(subval.get_ref(), &mut min_start, &mut max_end);
                ranges.push((line_start(existing, min_start), line_end(existing, max_end)));
            }
        }
    }
}

fn remove_disjoint_ranges(existing: &str, mut ranges: Vec<(usize, usize)>) -> String {
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in ranges {
        if let Some((_, last_end)) = merged.last_mut()
            && start <= *last_end
        {
            *last_end = (*last_end).max(end);
        } else {
            merged.push((start, end));
        }
    }
    let mut out = String::with_capacity(existing.len());
    let mut cursor = 0;
    for (start, end) in merged {
        if start > cursor {
            out.push_str(&existing[cursor..start]);
        }
        cursor = end;
    }
    if cursor < existing.len() {
        out.push_str(&existing[cursor..]);
    }
    out
}

/// Change just the preference. Parsed spans keep quoted keys, comments, and
/// unrelated values intact, even when the table uses dotted or inline syntax.
fn edit_default_profile(existing: &str, profile: Option<&str>) -> Result<String, String> {
    if profile.is_some_and(|name| !talaria_core::profiles::names::is_profile_slug(name)) {
        return Err("Invalid startup profile name.".into());
    }
    let invalid = "Could not safely edit hermes.default_profile in config.toml.";
    let mut expected: toml::Table = toml::from_str(existing).map_err(|_| invalid)?;
    let doc = toml::de::DeTable::parse(existing).map_err(|_| invalid)?;
    let nl = if existing.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut updated = existing.to_owned();
    let value = profile.map(|name| toml::Value::String(name.to_owned()));
    let assignment = value.as_ref().map(|v| format!("default_profile = {v}"));
    if let Some((key, table)) = doc
        .get_ref()
        .iter()
        .find(|(k, _)| k.get_ref().as_ref() == "hermes")
    {
        let toml::de::DeValue::Table(fields) = table.get_ref() else {
            return Err(invalid.into());
        };
        let inline = existing[table.span().start..].starts_with('{');
        if let Some((field, old)) = fields
            .iter()
            .find(|(k, _)| k.get_ref().as_ref() == "default_profile")
        {
            if let Some(value) = &value {
                updated.replace_range(old.span(), &value.to_string());
            } else if inline {
                let mut range = field.span().start..old.span().end;
                let rest = &existing[range.end..];
                if let Some(tail) = rest.trim_start().strip_prefix(',') {
                    range.end += rest.len() - tail.len();
                } else if let Some(prefix) = existing[..range.start].trim_end().strip_suffix(',') {
                    range.start = prefix.len();
                }
                updated.replace_range(range, "");
            } else {
                // Retain any trailing comment as a standalone line.
                let start = line_start(existing, field.span().start);
                let end = line_end(existing, old.span().end);
                let keep_comment = existing[old.span().end..end].trim_start().starts_with('#');
                updated.replace_range(start..if keep_comment { old.span().end } else { end }, "");
            }
        } else if let Some(assignment) = &assignment {
            if inline {
                let comma = if fields.is_empty() { "" } else { ", " };
                updated.insert_str(table.span().start + 1, &format!("{assignment}{comma}"));
            } else {
                let start = line_start(existing, key.span().start);
                if existing[start..].trim_start().starts_with('[') {
                    let end = line_end(existing, key.span().end);
                    let prefix = if existing[..end].ends_with('\n') {
                        ""
                    } else {
                        nl
                    };
                    updated.insert_str(end, &format!("{prefix}{assignment}{nl}"));
                } else {
                    updated.insert_str(start, &format!("hermes.{assignment}{nl}"));
                }
            }
        }
    } else if let Some(assignment) = &assignment {
        updated = append_section(existing, &format!("[hermes]{nl}{assignment}{nl}"), nl);
    } else {
        return Ok(updated);
    }
    let hermes = expected
        .entry("hermes")
        .or_insert_with(|| toml::Value::Table(toml::Table::new()))
        .as_table_mut()
        .ok_or(invalid)?;
    if let Some(value) = value {
        hermes.insert("default_profile".into(), value);
    } else {
        hermes.remove("default_profile");
    }
    let actual = toml::from_str::<toml::Table>(&updated).map_err(|_| invalid)?;
    // Removing the last dotted key also removes its implicit parent table.
    if hermes.is_empty() && !actual.contains_key("hermes") {
        expected.remove("hermes");
    }
    if actual != expected {
        return Err(invalid.into());
    }
    Ok(updated)
}

/// Replace or append `[hermes]` using parsed TOML spans (never fooled by multiline strings or
/// quoted headers), preserving comments and whitespace outside `[hermes]`, then verify post-edit
/// semantic equivalence of every unrelated setting.
fn replace_hermes_section_checked(
    existing: &str,
    update: &HermesSectionUpdate,
) -> Result<String, String> {
    let mut before_table = if existing.trim().is_empty() {
        toml::Table::new()
    } else {
        toml::from_str::<toml::Table>(existing).map_err(|_| {
            "existing ~/.talaria/config.toml is not valid TOML; refusing to edit it.".to_owned()
        })?
    };
    let parsed_doc = if existing.trim().is_empty() {
        None
    } else {
        Some(
            toml::de::DeTable::parse(existing)
                .map_err(|_| "could not locate spans in ~/.talaria/config.toml.".to_owned())?,
        )
    };

    let nl = if existing.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut section = render_hermes_section(update, nl);
    let mut expected_hermes = expected_hermes_table(update);
    // Setup changes the target. Carry the preference from the locked read.
    if let Some(profile) = before_table
        .get("hermes")
        .and_then(|h| h.get("default_profile"))
    {
        expected_hermes.insert("default_profile".into(), profile.clone());
        section.push_str(&format!("default_profile = {profile}{nl}"));
    }

    let updated = if let Some((key, val)) = parsed_doc.as_ref().and_then(|doc| {
        doc.get_ref()
            .iter()
            .find(|(k, _)| k.get_ref().as_ref() == "hermes")
    }) {
        let mut min_start = key.span().start.min(val.span().start);
        let mut max_end = key.span().end.max(val.span().end);
        extend_de_value_bounds(val.get_ref(), &mut min_start, &mut max_end);
        let start = line_start(existing, min_start);
        let end = line_end(existing, max_end);
        let is_table_header = existing[start..end].trim_start().starts_with('[');
        if is_table_header {
            let mut out = String::with_capacity(existing.len() + section.len());
            out.push_str(&existing[..start]);
            out.push_str(&section);
            out.push_str(&existing[end..]);
            out
        } else {
            // Root-level `hermes = { ... }` or dotted `hermes.* = ...`: remove only the exact
            // Hermes assignment lines so standalone comments and unrelated root keys between
            // dotted keys stay untouched, then append `[hermes]` at the end.
            let is_inline = existing
                .get(val.span().start..)
                .is_some_and(|rest| rest.starts_with('{'));
            let stripped = if is_inline {
                remove_disjoint_ranges(existing, vec![(start, end)])
            } else {
                let mut ranges = Vec::new();
                collect_dotted_entry_line_ranges(existing, val.get_ref(), &mut ranges);
                if ranges.is_empty() {
                    remove_disjoint_ranges(existing, vec![(start, end)])
                } else {
                    remove_disjoint_ranges(existing, ranges)
                }
            };
            append_section(&stripped, &section, nl)
        }
    } else if existing.is_empty() {
        section
    } else {
        append_section(existing, &section, nl)
    };

    // Post-edit semantic verification: every table/key outside `[hermes]` must remain identical
    // and `[hermes]` must match the exact values we intended to save.
    let mut after_table = toml::from_str::<toml::Table>(&updated).map_err(|_| {
        "updated ~/.talaria/config.toml was not valid TOML; refusing to save.".to_owned()
    })?;
    let actual_hermes = after_table.remove("hermes").and_then(|value| match value {
        toml::Value::Table(table) => Some(table),
        _ => None,
    });
    if actual_hermes.as_ref() != Some(&expected_hermes) {
        return Err(
            "could not cleanly update [hermes] in ~/.talaria/config.toml without ambiguity; refusing to save."
                .to_owned(),
        );
    }
    before_table.remove("hermes");
    if before_table != after_table {
        return Err(
            "refusing to save ~/.talaria/config.toml because unrelated settings would have changed."
                .to_owned(),
        );
    }
    Ok(updated)
}

fn append_section(existing: &str, section: &str, nl: &str) -> String {
    if existing.is_empty() {
        return section.to_owned();
    }
    let mut out = String::with_capacity(existing.len() + section.len() + 4);
    out.push_str(existing);
    if !existing.ends_with('\n') {
        out.push_str(nl);
    }
    if !existing.ends_with("\n\n") && !existing.ends_with("\r\n\r\n") && !existing.trim().is_empty()
    {
        out.push_str(nl);
    }
    out.push_str(section);
    out
}

fn line_start(text: &str, offset: usize) -> usize {
    let clamped = offset.min(text.len());
    match text[..clamped].rfind('\n') {
        Some(pos) => pos + 1,
        None => 0,
    }
}

fn line_end(text: &str, offset: usize) -> usize {
    let clamped = offset.min(text.len());
    if clamped == 0 {
        return 0;
    }
    // If `offset` already lands at the start of a new line right after `\n`, keep it there.
    if text.as_bytes().get(clamped - 1) == Some(&b'\n') {
        return clamped;
    }
    match text[clamped..].find('\n') {
        Some(rel) => clamped + rel + 1,
        None => text.len(),
    }
}

fn expected_hermes_table(update: &HermesSectionUpdate) -> toml::Table {
    let mut table = toml::Table::new();
    if let Some(binary) = &update.binary {
        table.insert("binary".to_owned(), toml::Value::String(binary.clone()));
    }
    if let Some(home) = &update.home {
        table.insert("home".to_owned(), toml::Value::String(home.clone()));
    }
    if let Some(remote) = &update.default_remote {
        table.insert(
            "default_remote".to_owned(),
            toml::Value::String(remote.clone()),
        );
    }
    table
}

fn render_hermes_section(update: &HermesSectionUpdate, nl: &str) -> String {
    let mut out = format!("[hermes]{nl}");
    if let Some(binary) = &update.binary {
        out.push_str(&format!(
            "binary = {}{nl}",
            toml::Value::String(binary.clone())
        ));
    }
    if let Some(home) = &update.home {
        out.push_str(&format!("home = {}{nl}", toml::Value::String(home.clone())));
    }
    if let Some(remote) = &update.default_remote {
        out.push_str(&format!(
            "default_remote = {}{nl}",
            toml::Value::String(remote.clone())
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn startup_profile_can_be_the_only_setting_in_a_new_or_dotted_file() {
        let fresh = super::edit_default_profile("", Some("fixture")).unwrap();
        let dotted = "hermes.default_profile = 'fixture' # keep\n";
        for original in [fresh.as_str(), dotted] {
            let cleared = super::edit_default_profile(original, None).unwrap();
            assert!(!cleared.contains("default_profile"));
            assert_eq!(cleared.contains("# keep"), original == dotted);
        }
    }

    #[test]
    fn startup_profile_edits_preserve_comments_paths_and_other_tables() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(".talaria/config.toml");
        std::fs::create_dir(file.parent().unwrap()).unwrap();
        let protected = ProtectedHomes::from_candidates(vec![dir.path().join(".hermes")]).unwrap();
        for original in [
            "[hermes] # mine\r\n# installed\r\nbinary = 'custom' # keep\r\n[ui]\r\nmenu_bar = true\r\n",
            "hermes.home = '~/custom' # keep\n[ui]\nmenu_bar = true\n",
            "# keep\n[ui]\nmenu_bar = true\n",
            "hermes = { binary = 'custom', default_remote = 'lab' } # keep\n",
        ] {
            std::fs::write(&file, original).unwrap();
            for name in [Some("engineer"), Some("default"), None] {
                super::save_hermes_config(
                    dir.path(),
                    super::HermesEdit::DefaultProfile(name),
                    &protected,
                )
                .unwrap();
                let text = std::fs::read_to_string(&file).unwrap();
                let mut parsed: toml::Table = toml::from_str(&text).unwrap();
                let table = parsed.get_mut("hermes").unwrap().as_table_mut().unwrap();
                assert_eq!(
                    table
                        .remove("default_profile")
                        .as_ref()
                        .and_then(toml::Value::as_str),
                    name
                );
                assert!(text.contains("# keep"));
                for line in original
                    .lines()
                    .filter(|line| !line.starts_with("hermes ="))
                {
                    assert!(text.contains(line), "{text}");
                }
            }
        }
    }

    #[test]
    fn explicit_profile_flag_keeps_default_remote_unless_local_flag_or_hermes_home_is_set() {
        use clap::Parser;
        let local = |args: &[&str], home_set| {
            let cli = super::Cli::try_parse_from(args).unwrap();
            super::has_explicit_local_override(&cli, home_set)
        };
        let args = ["talaria", "--profile", "mimir-engineer"];
        assert!(!local(&args, false));
        assert!(local(&args, true));
        assert!(local(&["talaria", "--local", "--profile=fixture"], false));
        assert!(!local(&["talaria", "--", "--local"], false));
    }

    use super::{
        HermesSectionUpdate, ProtectedHomes, RemoteReadiness, check_remote_provider_readiness,
        classify_provider_auth, local_gateway_answers, protected_candidates,
        replace_hermes_section_checked, resolve_as_filesystem, resolve_input_binary_path,
        save_hermes_config, validate_talaria_write_dir,
    };

    #[test]
    fn replaces_only_hermes_section_and_preserves_crlf_and_comments() {
        let prefix = "# top comment\r\n[ui]\r\n# keep\r\n\r\n";
        let suffix = "[theme]\r\n# tail\r\ncolors = 'none'\r\n";
        let old = format!(
            "{prefix}[hermes]\r\nbinary = '/old'\r\ndefault_profile = 'fixture'\r\n{suffix}"
        );
        let new = replace_hermes_section_checked(
            &old,
            &HermesSectionUpdate {
                binary: Some("/new/hermes".into()),
                home: Some("/new/home".into()),
                default_remote: None,
            },
        )
        .expect("update");
        assert!(new.starts_with(prefix), "{new:?}");
        assert!(new.ends_with(suffix), "{new:?}");
        let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
        assert_eq!(parsed["hermes"]["binary"].as_str(), Some("/new/hermes"));
        assert_eq!(
            parsed["hermes"]["default_profile"].as_str(),
            Some("fixture")
        );
        assert_eq!(parsed["hermes"]["home"].as_str(), Some("/new/home"));
        assert_eq!(parsed["theme"]["colors"].as_str(), Some("none"));
    }

    #[test]
    fn multiline_string_containing_hermes_header_is_never_modified() {
        let old = "[editor]\ncommand = \"\"\"\n[hermes]\nbinary = \"/fake\"\n\"\"\"\n\n[ui]\nmouse = true\n";
        let new = replace_hermes_section_checked(
            old,
            &HermesSectionUpdate {
                binary: Some("/real/hermes".into()),
                home: None,
                default_remote: None,
            },
        )
        .expect("update");
        assert!(new.starts_with(old), "{new:?}");
        let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
        assert_eq!(
            parsed["editor"]["command"].as_str(),
            Some("[hermes]\nbinary = \"/fake\"\n")
        );
        assert_eq!(parsed["hermes"]["binary"].as_str(), Some("/real/hermes"));
        assert_eq!(parsed["ui"]["mouse"].as_bool(), Some(true));
    }

    #[test]
    fn quoted_hermes_table_header_is_replaced_cleanly() {
        for old in [
            "[ui]\nmouse = true\n[\"hermes\"]\nbinary = '/old'\n[theme]\ncolors = 'none'\n",
            "[ui]\nmouse = true\n['hermes']\nbinary = '/old'\n[theme]\ncolors = 'none'\n",
            "[ui]\nmouse = true\n[hermes]\n[theme]\ncolors = 'none'\n",
        ] {
            let new = replace_hermes_section_checked(
                old,
                &HermesSectionUpdate {
                    binary: Some("/new/hermes".into()),
                    home: None,
                    default_remote: None,
                },
            )
            .expect("update");
            let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
            assert_eq!(parsed["hermes"]["binary"].as_str(), Some("/new/hermes"));
            assert_eq!(parsed["ui"]["mouse"].as_bool(), Some(true));
            assert_eq!(parsed["theme"]["colors"].as_str(), Some("none"));
        }
    }

    #[test]
    fn inline_and_dotted_hermes_preserve_following_root_keys() {
        for old in [
            "hermes = { binary = '/old' }\nother = 'keep'\n[ui]\nmouse = true\n",
            "hermes.binary = '/old'\nother = 'keep'\n[ui]\nmouse = true\n",
        ] {
            let new = replace_hermes_section_checked(
                old,
                &HermesSectionUpdate {
                    binary: Some("/new/hermes".into()),
                    home: None,
                    default_remote: None,
                },
            )
            .expect("update");
            let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
            assert_eq!(parsed["hermes"]["binary"].as_str(), Some("/new/hermes"));
            assert_eq!(parsed["other"].as_str(), Some("keep"));
            assert_eq!(parsed["ui"]["mouse"].as_bool(), Some(true));
        }
    }

    #[test]
    fn split_hermes_across_other_table_is_refused_without_corrupting_other_table() {
        let old = "[hermes]\nbinary = '/old'\n[ui]\nmouse = true\n[hermes.extra]\nx = 1\n";
        let err = replace_hermes_section_checked(
            old,
            &HermesSectionUpdate {
                binary: Some("/new/hermes".into()),
                home: None,
                default_remote: None,
            },
        )
        .expect_err("split hermes must be refused");
        assert!(err.contains("refusing to save"), "{err}");
    }

    #[test]
    fn appends_hermes_section_when_missing() {
        let old = "# comment\n[ui]\nmouse = true\n";
        let new = replace_hermes_section_checked(
            old,
            &HermesSectionUpdate {
                binary: None,
                home: None,
                default_remote: Some("work".into()),
            },
        )
        .expect("update");
        assert!(new.starts_with(old), "{new:?}");
        let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
        assert_eq!(parsed["hermes"]["default_remote"].as_str(), Some("work"));
        assert_eq!(parsed["ui"]["mouse"].as_bool(), Some(true));
    }

    #[cfg(unix)]
    #[test]
    fn save_refuses_symlink_without_touching_target() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().expect("tempdir");
        let cfg_dir = dir.path().join(".talaria");
        std::fs::create_dir(&cfg_dir).expect("mkdir");
        let outside = dir.path().join("outside.toml");
        std::fs::write(&outside, "# untouched\n").expect("write");
        symlink(&outside, cfg_dir.join("config.toml")).expect("symlink");

        let protected = ProtectedHomes::from_candidates(vec![dir.path().join(".hermes")]).unwrap();
        let err = save_hermes_config(
            dir.path(),
            super::HermesEdit::Setup(&HermesSectionUpdate {
                binary: Some("/bin/true".into()),
                home: None,
                default_remote: None,
            }),
            &protected,
        )
        .expect_err("must refuse symlink");
        assert!(err.to_lowercase().contains("link"), "{err}");
        assert_eq!(
            std::fs::read_to_string(&outside).expect("read"),
            "# untouched\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn validate_write_dir_refuses_hermes_home_and_symlinks() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().expect("tempdir");
        let hermes = dir.path().join(".hermes");
        std::fs::create_dir(&hermes).expect("mkdir");
        let protected = ProtectedHomes::from_candidates(vec![hermes.clone()]).unwrap();
        let inside = hermes.join("nested-talaria");
        let err = validate_talaria_write_dir(&inside, &protected)
            .expect_err("must refuse dir inside hermes home");
        assert!(err.contains("Hermes home"), "{err}");

        let linked = dir.path().join("linked-talaria");
        symlink(&hermes, &linked).expect("symlink");
        let err = validate_talaria_write_dir(&linked, &protected)
            .expect_err("must refuse symlinked config dir");
        assert!(err.to_lowercase().contains("link"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn save_creates_config_with_0600_mode_atomically() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let protected = ProtectedHomes::from_candidates(vec![dir.path().join(".hermes")]).unwrap();
        save_hermes_config(
            dir.path(),
            super::HermesEdit::Setup(&HermesSectionUpdate {
                binary: Some("/opt/hermes".into()),
                home: Some("/opt/home".into()),
                default_remote: None,
            }),
            &protected,
        )
        .expect("save");
        let path = dir.path().join(".talaria/config.toml");
        let mode = std::fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn relative_binary_path_resolves_to_absolute_so_config_reader_accepts_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join("rel-hermes");
        std::fs::write(&bin, "#!/bin/sh\n").expect("write");
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).expect("chmod");
        let cwd = std::env::current_dir().expect("cwd");
        // Compute a relative path from cwd to `bin` if possible, or verify absolute canonicalization.
        let resolved =
            resolve_input_binary_path(bin.to_str().expect("utf8"), &cwd).expect("resolve");
        assert!(resolved.is_absolute());
        let toml_text = format!("[hermes]\nbinary = {:?}\n", resolved.to_str().unwrap());
        let loaded = talaria_app::config::parse(&toml_text);
        assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
        assert_eq!(loaded.config.hermes.binary, Some(resolved));
    }

    #[test]
    fn dotted_hermes_keys_preserve_interleaved_standalone_comments_and_other_keys() {
        let old = "hermes.binary = '/old'\n# standalone comment between dotted keys\nother = 'keep'\nhermes.home = '/old-home'\n[ui]\nmouse = true\n";
        let new = replace_hermes_section_checked(
            old,
            &HermesSectionUpdate {
                binary: Some("/new/hermes".into()),
                home: Some("/new/home".into()),
                default_remote: None,
            },
        )
        .expect("update");
        assert!(
            new.contains("# standalone comment between dotted keys\n"),
            "standalone comment was lost: {new:?}"
        );
        let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
        assert_eq!(parsed["other"].as_str(), Some("keep"));
        assert_eq!(parsed["ui"]["mouse"].as_bool(), Some(true));
        assert_eq!(parsed["hermes"]["binary"].as_str(), Some("/new/hermes"));
        assert_eq!(parsed["hermes"]["home"].as_str(), Some("/new/home"));
    }

    #[test]
    fn whitespace_only_config_file_preserves_prefix() {
        for old in ["   \n\n", "   ", "\t\r\n"] {
            let new = replace_hermes_section_checked(
                old,
                &HermesSectionUpdate {
                    binary: Some("/new/hermes".into()),
                    home: None,
                    default_remote: None,
                },
            )
            .expect("update");
            assert!(
                new.starts_with(old),
                "prefix {old:?} was discarded in {new:?}"
            );
            let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
            assert_eq!(parsed["hermes"]["binary"].as_str(), Some("/new/hermes"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn validate_write_dir_refuses_remote_tokens_equal_to_hermes_home() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let talaria_dir = dir.path().join("talaria");
        let hermes_home = talaria_dir.join("remote-tokens");
        std::fs::create_dir_all(&hermes_home).expect("mkdir");
        std::fs::set_permissions(&hermes_home, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");
        std::fs::write(hermes_home.join("sentinel"), b"keep").expect("sentinel");

        let protected = ProtectedHomes::from_candidates(vec![hermes_home.clone()]).unwrap();
        let err = validate_talaria_write_dir(&talaria_dir, &protected)
            .expect_err("must refuse when remote-tokens itself is the Hermes home");
        assert!(err.contains("Hermes home"), "{err}");
        assert_eq!(
            std::fs::metadata(&hermes_home)
                .expect("meta")
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
        assert_eq!(
            std::fs::read(hermes_home.join("sentinel")).expect("read"),
            b"keep"
        );
    }

    #[cfg(unix)]
    fn make_test_tokens(access: &str, user_id: &str) -> hermes_client::remote::TokenSet {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let token_dir = dir.path().join("remote-tokens");
        std::fs::create_dir_all(&token_dir).expect("mkdir");
        std::fs::set_permissions(&token_dir, std::fs::Permissions::from_mode(0o700))
            .expect("chmod");
        let file = token_dir.join("seed.json");
        let json = serde_json::json!({
            "version": 1,
            "access_token": access,
            "refresh_token": format!("refresh-{access}"),
            "expires_at": 4_102_444_800_i64,
            "provider": "basic",
            "user_id": user_id,
            "saved_at": 1_i64
        });
        std::fs::write(&file, json.to_string()).expect("write");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        hermes_client::remote::TokenStore::new(
            dir.path(),
            hermes_client::remote::RemoteName::parse("seed").expect("name"),
        )
        .load()
        .expect("load")
        .expect("tokens")
    }

    #[cfg(unix)]
    #[test]
    fn overlapping_pairing_commits_never_associate_wrong_gateway_credentials() {
        use hermes_client::remote::{RemoteConfig, RemoteName};
        use std::sync::{Arc, Barrier};

        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().to_path_buf();
        let barrier = Arc::new(Barrier::new(2));

        let make_task = |port: u16, access: &'static str, user: &'static str| {
            let home = home.clone();
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                let cfg = RemoteConfig {
                    name: RemoteName::parse("work").expect("name"),
                    base_url: url::Url::parse(&format!("http://127.0.0.1:{port}")).expect("url"),
                    provider: None,
                };
                let tokens = make_test_tokens(access, user);
                barrier.wait();
                crate::remote::commit_paired_remote(
                    &home,
                    cfg,
                    &tokens,
                    crate::remote::PairingSlot::CreateOrSameUrl,
                )
            })
        };

        let h1 = make_task(41001, "token-gw1", "user-gw1");
        let h2 = make_task(41002, "token-gw2", "user-gw2");
        let r1 = h1.join().expect("t1");
        let r2 = h2.join().expect("t2");

        let ok_count = usize::from(r1.is_ok()) + usize::from(r2.is_ok());
        assert_eq!(ok_count, 1, "r1={r1:?} r2={r2:?}");
        let err = r1.err().or_else(|| r2.err()).expect("one loser");
        assert!(err.contains("already exists with a different URL"), "{err}");

        let remotes = crate::remote::Remotes::load(&home).expect("load remotes");
        let saved = remotes.get("work").expect("work exists");
        let store = remotes
            .signed_in_store(&home, &saved)
            .expect("signed_in_store")
            .expect("signed in");
        let saved_tokens = store.load().expect("load tokens").expect("tokens present");
        let raw_json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(store.path()).expect("read token file"))
                .expect("valid token json");
        let (expected_token, expected_user) = if saved.base_url.port() == Some(41001) {
            ("token-gw1", "user-gw1")
        } else {
            assert_eq!(saved.base_url.port(), Some(41002));
            ("token-gw2", "user-gw2")
        };
        assert_eq!(saved_tokens.user_id, expected_user);
        assert_eq!(raw_json["access_token"].as_str(), Some(expected_token));

        // Checking the stored sign-in against the other URL must fail destination verification.
        let other_port = if saved.base_url.port() == Some(41001) {
            41002
        } else {
            41001
        };
        let mismatched = RemoteConfig {
            name: saved.name.clone(),
            base_url: url::Url::parse(&format!("http://127.0.0.1:{other_port}")).expect("url"),
            provider: None,
        };
        let verify_err = remotes
            .signed_in_store(&home, &mismatched)
            .expect_err("mismatched destination must be refused");
        assert!(
            verify_err.contains("different gateway address"),
            "{verify_err}"
        );
    }

    #[test]
    fn classify_provider_auth_requires_explicit_true_and_rejects_omitted_only() {
        let make = |authenticated: Option<bool>| -> hermes_contract::schemas::ModelOptionProvider {
            serde_json::from_value(serde_json::json!({
                "slug": "p",
                "name": "Provider",
                "authenticated": authenticated,
                "models": []
            }))
            .expect("provider")
        };
        assert_eq!(classify_provider_auth(&[]), Ok(0));
        assert_eq!(classify_provider_auth(&[make(Some(false))]), Ok(0));
        assert_eq!(
            classify_provider_auth(&[make(Some(true)), make(None)]),
            Ok(1)
        );
        let err = classify_provider_auth(&[make(None)]).expect_err("absent auth must be unknown");
        assert!(err.contains("authentication status"), "{err}");
        let err = classify_provider_auth(&[make(Some(false)), make(None)])
            .expect_err("false + absent auth must be unknown");
        assert!(err.contains("authentication status"), "{err}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn remote_provider_readiness_rejects_failed_roster_unserved_profile_and_absent_authenticated()
     {
        use futures_util::{SinkExt, StreamExt};
        use hermes_client::remote::{RemoteConfig, RemoteName};
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio_tungstenite::tungstenite::Message;
        use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
        use tokio_tungstenite::tungstenite::protocol::Role;

        #[derive(Clone)]
        enum MockCase {
            RosterError,
            ProfilesOnlyDefault,
            AbsentAuthenticated,
            ConfirmedOne,
        }

        async fn spawn_mock(
            case: MockCase,
            seen_profiles: Arc<Mutex<Vec<Option<String>>>>,
        ) -> (url::Url, tokio::task::JoinHandle<()>) {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let addr = listener.local_addr().expect("addr");
            let url = url::Url::parse(&format!("http://127.0.0.1:{}", addr.port())).expect("url");
            let handle = tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    let case = case.clone();
                    let seen_profiles = Arc::clone(&seen_profiles);
                    tokio::spawn(async move {
                        let mut head = Vec::new();
                        while !head.ends_with(b"\r\n\r\n") && head.len() < 16384 {
                            let mut byte = [0u8; 1];
                            if stream.read_exact(&mut byte).await.is_err() {
                                return;
                            }
                            head.push(byte[0]);
                        }
                        let text = String::from_utf8_lossy(&head);
                        let mut lines = text.lines();
                        let first = lines.next().unwrap_or("");
                        let mut parts = first.split_whitespace();
                        let method = parts.next().unwrap_or("");
                        let target = parts.next().unwrap_or("/");
                        let mut ws_key = None;
                        let mut content_len = 0usize;
                        for line in lines {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.eq_ignore_ascii_case("sec-websocket-key") {
                                    ws_key = Some(v.trim().to_owned());
                                } else if k.eq_ignore_ascii_case("content-length") {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                        if content_len > 0 {
                            let mut body = vec![0u8; content_len.min(65536)];
                            let _ = stream.read_exact(&mut body).await;
                        }
                        if method == "POST" && target.starts_with("/api/auth/ws-ticket") {
                            let body = r#"{"ticket":"mock-ws-ticket"}"#;
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            );
                            let _ = stream.write_all(resp.as_bytes()).await;
                            return;
                        }
                        if target.starts_with("/api/ws")
                            && let Some(key) = ws_key
                        {
                            let accept = derive_accept_key(key.as_bytes());
                            let resp = format!(
                                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\nSec-WebSocket-Protocol: hermes-gateway-v1\r\n\r\n"
                            );
                            if stream.write_all(resp.as_bytes()).await.is_err() {
                                return;
                            }
                            let mut ws = tokio_tungstenite::WebSocketStream::from_raw_socket(
                                stream,
                                Role::Server,
                                None,
                            )
                            .await;
                            let fixture_lines =
                                include_str!("../../../fixtures/frames/plain-answer.jsonl");
                            let fixture_frame = |predicate: fn(&serde_json::Value) -> bool| {
                                fixture_lines
                                    .lines()
                                    .filter_map(|line| {
                                        serde_json::from_str::<serde_json::Value>(line).ok()
                                    })
                                    .find(predicate)
                                    .expect("fixture frame")["frame"]
                                    .clone()
                            };
                            let ready = fixture_frame(|row| {
                                row["frame"]["params"]["type"] == "gateway.ready"
                            });
                            let _ = ws.send(Message::text(ready.to_string())).await;
                            while let Some(Ok(Message::Text(raw))) = ws.next().await {
                                let Ok(req) = serde_json::from_str::<serde_json::Value>(&raw)
                                else {
                                    continue;
                                };
                                let id = req["id"].clone();
                                let reply = match req["method"].as_str().unwrap_or("") {
                                    "client.capabilities" => {
                                        let mut frame = fixture_frame(|row| {
                                            row["dir"] == "in" && row["frame"]["id"] == 1
                                        });
                                        frame["id"] = id;
                                        frame
                                    }
                                    "runtime.describe" => {
                                        let mut frame = fixture_frame(|row| {
                                            row["dir"] == "in" && row["frame"]["id"] == 2
                                        });
                                        frame["id"] = id;
                                        frame
                                    }
                                    "profiles.list" => match case {
                                        MockCase::RosterError => serde_json::json!({
                                            "jsonrpc": "2.0",
                                            "id": id,
                                            "error": {"code": -32603, "message": "roster failed"}
                                        }),
                                        MockCase::ProfilesOnlyDefault => serde_json::json!({
                                            "jsonrpc": "2.0",
                                            "id": id,
                                            "result": {"profiles": [{"name": "default"}]}
                                        }),
                                        MockCase::AbsentAuthenticated | MockCase::ConfirmedOne => {
                                            serde_json::json!({
                                                "jsonrpc": "2.0",
                                                "id": id,
                                                "result": {"profiles": [{"name": "default"}, {"name": "work"}]}
                                            })
                                        }
                                    },
                                    "model.options" => {
                                        seen_profiles.lock().expect("lock").push(
                                            req["params"]["profile"].as_str().map(str::to_owned),
                                        );
                                        let providers = match case {
                                            MockCase::AbsentAuthenticated => serde_json::json!([{
                                                "slug": "anthropic",
                                                "name": "Anthropic",
                                                "models": []
                                            }]),
                                            MockCase::ConfirmedOne => serde_json::json!([{
                                                "slug": "anthropic",
                                                "name": "Anthropic",
                                                "authenticated": true,
                                                "models": []
                                            }]),
                                            _ => serde_json::json!([]),
                                        };
                                        serde_json::json!({
                                            "jsonrpc": "2.0",
                                            "id": id,
                                            "result": {
                                                "model": "",
                                                "provider": "",
                                                "providers": providers
                                            }
                                        })
                                    }
                                    _ => {
                                        serde_json::json!({"jsonrpc": "2.0", "id": id, "result": {}})
                                    }
                                };
                                if ws.send(Message::text(reply.to_string())).await.is_err() {
                                    break;
                                }
                            }
                        }
                    });
                }
            });
            (url, handle)
        }

        let dir = tempfile::tempdir().expect("tempdir");
        let name = RemoteName::parse("work").expect("name");
        let tokens = make_test_tokens("access", "u");

        // 1. Failed profiles.list must NOT fall back and claim readiness.
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (url, h) = spawn_mock(MockCase::RosterError, Arc::clone(&seen)).await;
        let cfg = RemoteConfig {
            name: name.clone(),
            base_url: url,
            provider: None,
        };
        let home1 = dir.path().join("c1");
        let store1 = crate::remote::commit_paired_remote(
            &home1,
            cfg.clone(),
            &tokens,
            crate::remote::PairingSlot::CreateOrSameUrl,
        )
        .expect("commit");
        let res = check_remote_provider_readiness(&cfg, &store1, "default").await;
        assert!(
            matches!(res, RemoteReadiness::Unavailable(ref msg) if msg.contains("served profiles")),
            "{res:?}"
        );
        assert!(seen.lock().expect("lock").is_empty());
        h.abort();

        // 2. Requested profile not served by gateway must NOT fall back to default.
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (url, h) = spawn_mock(MockCase::ProfilesOnlyDefault, Arc::clone(&seen)).await;
        let cfg = RemoteConfig {
            name: name.clone(),
            base_url: url,
            provider: None,
        };
        let home2 = dir.path().join("c2");
        let store2 = crate::remote::commit_paired_remote(
            &home2,
            cfg.clone(),
            &tokens,
            crate::remote::PairingSlot::CreateOrSameUrl,
        )
        .expect("commit");
        let res = check_remote_provider_readiness(&cfg, &store2, "work").await;
        assert!(
            matches!(res, RemoteReadiness::Unavailable(ref msg) if msg.contains("not served")),
            "{res:?}"
        );
        assert!(seen.lock().expect("lock").is_empty());
        h.abort();

        // 3. Omitted `authenticated` field must report Unavailable (never counted as authenticated).
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (url, h) = spawn_mock(MockCase::AbsentAuthenticated, Arc::clone(&seen)).await;
        let cfg = RemoteConfig {
            name: name.clone(),
            base_url: url,
            provider: None,
        };
        let home3 = dir.path().join("c3");
        let store3 = crate::remote::commit_paired_remote(
            &home3,
            cfg.clone(),
            &tokens,
            crate::remote::PairingSlot::CreateOrSameUrl,
        )
        .expect("commit");
        let res = check_remote_provider_readiness(&cfg, &store3, "work").await;
        assert!(
            matches!(res, RemoteReadiness::Unavailable(ref msg) if msg.contains("authentication status")),
            "{res:?}"
        );
        assert_eq!(*seen.lock().expect("lock"), vec![Some("work".to_owned())]);
        h.abort();

        // 4. Confirmed `authenticated: true` for requested profile reports Ready with count 1.
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (url, h) = spawn_mock(MockCase::ConfirmedOne, Arc::clone(&seen)).await;
        let cfg = RemoteConfig {
            name: name.clone(),
            base_url: url,
            provider: None,
        };
        let home4 = dir.path().join("c4");
        let store4 = crate::remote::commit_paired_remote(
            &home4,
            cfg.clone(),
            &tokens,
            crate::remote::PairingSlot::CreateOrSameUrl,
        )
        .expect("commit");
        let res = check_remote_provider_readiness(&cfg, &store4, "work").await;
        assert_eq!(
            res,
            RemoteReadiness::Ready {
                profiles: vec!["default".to_owned(), "work".to_owned()],
                providers: 1,
            }
        );
        assert_eq!(*seen.lock().expect("lock"), vec![Some("work".to_owned())]);
        h.abort();
    }

    #[cfg(unix)]
    mod sign_in_tests {
        use super::make_test_tokens;
        use crate::remote::{
            PairingSlot, Remotes, commit_paired_remote, logout_remote, remove_remote,
        };
        use hermes_client::remote::{RemoteConfig, RemoteName, TokenStore};
        use std::fs;
        use std::os::unix::fs::{PermissionsExt, symlink};
        use std::path::Path;

        fn config() -> RemoteConfig {
            RemoteConfig {
                name: RemoteName::parse("work").unwrap(),
                base_url: url::Url::parse("https://example.invalid/root").unwrap(),
                provider: None,
            }
        }

        fn pair(home: &Path) -> TokenStore {
            commit_paired_remote(
                home,
                config(),
                &make_test_tokens("initial", "first"),
                PairingSlot::CreateOrSameUrl,
            )
            .unwrap()
        }

        #[test]
        fn pairing_preserves_the_current_startup_profile() {
            let dir = tempfile::tempdir().unwrap();
            pair(dir.path());
            crate::remote::save_default_profile(dir.path(), &config(), Some("engineer")).unwrap();
            replace(dir.path()).unwrap();
            let latest = Remotes::load(dir.path()).unwrap();
            assert_eq!(latest.default_profile("work"), Some("engineer"));
            let binding = latest.sign_in_id("work").unwrap();
            crate::remote::save_default_profile(dir.path(), &config(), None).unwrap();
            let cleared = Remotes::load(dir.path()).unwrap();
            assert_eq!(cleared.sign_in_id("work"), Some(binding));
            assert_eq!(cleared.default_profile("work"), None);
        }

        fn replace(home: &Path) -> Result<TokenStore, String> {
            commit_paired_remote(
                home,
                config(),
                &make_test_tokens("replacement", "second"),
                PairingSlot::MustExist,
            )
        }

        #[test]
        fn malformed_or_foreign_records_never_select_a_cleanup_target() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            let root = home.join("remote-credentials");
            for id in [
                "../outside",
                "other.0123456789abcdef0123456789abcdef",
                "work.backup",
                "work.0123456789abcdef0123456789abcdeg",
                "work.0123456789abcdef0123456789abcdef/child",
                "work.0123456789abcdef0123456789abcdef0",
            ] {
                let folder = root.join(id);
                fs::create_dir_all(&folder).unwrap();
                fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
                let marker = folder.join("gateway");
                fs::write(&marker, b"keep").unwrap();
                let record = format!(
                    "[remotes.work]\nurl = 'https://example.invalid/root'\nsign_in = '{id}'\n"
                );
                fs::write(home.join("remotes.toml"), &record).unwrap();
                assert!(replace(home).is_err(), "{id}");
                assert!(logout_remote(home, "work").is_err(), "{id}");
                assert!(remove_remote(home, "work").is_err(), "{id}");
                assert_eq!(fs::read(&marker).unwrap(), b"keep");
                assert_eq!(
                    fs::read_to_string(home.join("remotes.toml")).unwrap(),
                    record
                );
            }
        }

        #[test]
        fn retirement_and_sweep_preserve_unrelated_files_and_siblings() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            let old = pair(home);
            let token_dir = old.path().parent().unwrap().to_owned();
            let sibling = home.join("remote-credentials/work.backup");
            let foreign = home.join("remote-credentials/other.0123456789abcdef0123456789abcdef");
            for folder in [&sibling, &foreign] {
                fs::create_dir(folder).unwrap();
                fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();
                fs::write(folder.join("gateway"), b"keep").unwrap();
            }
            let other = token_dir.join("other.json");
            fs::write(&other, b"keep").unwrap();
            // Simulate interruption just before publishing a new sign-in.
            let orphan = home.join("remote-credentials/work.0123456789abcdef0123456789abcdef");
            fs::create_dir(&orphan).unwrap();
            fs::set_permissions(&orphan, fs::Permissions::from_mode(0o700)).unwrap();
            fs::copy(
                token_dir.parent().unwrap().join("gateway"),
                orphan.join("gateway"),
            )
            .unwrap();
            let store = TokenStore::new(&orphan, config().name);
            store.save(&make_test_tokens("orphan", "unused")).unwrap();
            fs::write(orphan.join("keep"), b"keep").unwrap();
            replace(home).unwrap();
            assert!(!store.path().exists());
            assert_eq!(fs::read(orphan.join("keep")).unwrap(), b"keep");
            logout_remote(home, "work").unwrap();
            remove_remote(home, "work").unwrap();
            assert!(!old.path().exists());
            for file in [other, sibling.join("gateway"), foreign.join("gateway")] {
                assert_eq!(fs::read(&file).unwrap(), b"keep", "{file:?}");
            }
        }

        #[test]
        fn replacement_retries_retirement_until_old_tokens_are_gone() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            let old = pair(home);
            let before = Remotes::load(home).unwrap();
            let token_dir = old.path().parent().unwrap().to_owned();
            fs::set_permissions(&token_dir, fs::Permissions::from_mode(0o500)).unwrap();
            for _ in 0..2 {
                assert!(replace(home).unwrap_err().contains("pending"));
                let saved: toml::Table =
                    toml::from_str(&fs::read_to_string(home.join("remotes.toml")).unwrap())
                        .unwrap();
                assert_eq!(
                    saved["remotes"]["work"]["pending_retirement"].as_str(),
                    before.sign_in_id("work")
                );
                assert!(old.load().unwrap().is_some());
            }
            assert!(logout_remote(home, "work").is_err());
            fs::set_permissions(&token_dir, fs::Permissions::from_mode(0o700)).unwrap();
            let current = replace(home).unwrap();
            assert_eq!(current.load().unwrap().unwrap().user_id, "second");
            assert!(old.load().unwrap().is_none());
            assert!(
                !fs::read_to_string(home.join("remotes.toml"))
                    .unwrap()
                    .contains("pending_retirement")
            );
        }

        #[test]
        fn logout_and_removal_keep_failed_retirements_retryable() {
            for remove in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let home = dir.path();
                let old = pair(home);
                let token_dir = old.path().parent().unwrap().to_owned();
                fs::set_permissions(&token_dir, fs::Permissions::from_mode(0o500)).unwrap();
                let retire = if remove { remove_remote } else { logout_remote };
                for _ in 0..2 {
                    assert!(retire(home, "work").is_err());
                    assert!(old.load().unwrap().is_some());
                }
                fs::set_permissions(&token_dir, fs::Permissions::from_mode(0o700)).unwrap();
                retire(home, "work").unwrap();
                assert!(old.load().unwrap().is_none());
                let remotes = Remotes::load(home).unwrap();
                assert!(remotes.sign_in_id("work").is_none());
                assert_eq!(remotes.get("work").is_err(), remove);
            }
        }

        #[test]
        fn binding_rejects_linked_or_nonprivate_token_directory() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            let old = pair(home);
            let remotes = Remotes::load(home).unwrap();
            let token_dir = old.path().parent().unwrap().to_owned();
            let moved = home.join("unrelated");
            fs::rename(&token_dir, &moved).unwrap();
            symlink(&moved, &token_dir).unwrap();
            assert!(remotes.signed_in_store(home, &config()).is_err());
            assert!(logout_remote(home, "work").is_err());
            assert!(moved.join("work.json").is_file());
            fs::remove_file(&token_dir).unwrap();
            fs::rename(&moved, &token_dir).unwrap();
            for mode in [0o755, 0o500] {
                fs::set_permissions(&token_dir, fs::Permissions::from_mode(mode)).unwrap();
                assert!(remotes.signed_in_store(home, &config()).is_err());
            }
            fs::set_permissions(&token_dir, fs::Permissions::from_mode(0o700)).unwrap();
        }

        #[test]
        fn gateway_limit_applies_to_the_whole_binding_before_publication() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            let mut cfg = config();
            let prefix = "https://example.invalid/";
            let address = format!("{prefix}{}", "a".repeat(4096 - prefix.len()));
            cfg.base_url = url::Url::parse(&address).unwrap();
            let tokens = make_test_tokens("tok", "user");
            let store =
                commit_paired_remote(home, cfg.clone(), &tokens, PairingSlot::CreateOrSameUrl)
                    .unwrap();
            let remotes = Remotes::load(home).unwrap();
            assert!(remotes.signed_in_store(home, &cfg).unwrap().is_some());
            let binding = store
                .path()
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join("gateway");
            let longer = format!("{address}b");
            fs::write(&binding, &longer).unwrap();
            assert!(remotes.signed_in_store(home, &cfg).is_err());
            let empty_home = home.join("other");
            cfg.base_url = url::Url::parse(&longer).unwrap();
            assert!(
                commit_paired_remote(&empty_home, cfg, &tokens, PairingSlot::CreateOrSameUrl)
                    .is_err()
            );
            assert!(!empty_home.join("remotes.toml").exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn replacement_pairing_never_reaches_an_open_store() {
        use hermes_client::remote::{RemoteConfig, RemoteName};
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path();
        let name = RemoteName::parse("work").expect("name");
        let cfg1 = RemoteConfig {
            name: name.clone(),
            base_url: url::Url::parse("http://127.0.0.1:41101").expect("url"),
            provider: None,
        };
        let cfg2 = RemoteConfig {
            name: name.clone(),
            base_url: url::Url::parse("http://127.0.0.1:41102").expect("url"),
            provider: None,
        };
        let open_store = crate::remote::commit_paired_remote(
            home,
            cfg1,
            &make_test_tokens("tok-gw1", "user-gw1"),
            crate::remote::PairingSlot::CreateOrSameUrl,
        )
        .expect("pair gw1");
        assert_eq!(
            open_store.load().expect("load").expect("tokens").user_id,
            "user-gw1"
        );

        // Remove `work` and re-pair the same alias to a different gateway while `open_store`
        // remains held by an already-attached client.
        crate::remote::remove_remote(home, "work").expect("remove");
        let new_store = crate::remote::commit_paired_remote(
            home,
            cfg2,
            &make_test_tokens("tok-gw2", "user-gw2"),
            crate::remote::PairingSlot::CreateOrSameUrl,
        )
        .expect("pair gw2");
        assert_eq!(
            open_store.load().expect("load old"),
            None,
            "an already-open store must never observe replacement credentials"
        );
        assert_eq!(
            new_store.load().expect("load new").expect("tokens").user_id,
            "user-gw2"
        );
    }

    #[cfg(unix)]
    #[test]
    fn every_new_sign_in_retires_the_previous_store() {
        use hermes_client::remote::{RemoteConfig, RemoteName};
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path();
        let cfg = RemoteConfig {
            name: RemoteName::parse("work").expect("name"),
            base_url: url::Url::parse("http://127.0.0.1:41103").expect("url"),
            provider: None,
        };
        let store1 = crate::remote::commit_paired_remote(
            home,
            cfg.clone(),
            &make_test_tokens("tok-1", "user-1"),
            crate::remote::PairingSlot::CreateOrSameUrl,
        )
        .expect("first sign-in");
        let id1 = crate::remote::Remotes::load(home)
            .expect("load")
            .sign_in_id("work")
            .expect("id1")
            .to_owned();

        let store2 = crate::remote::commit_paired_remote(
            home,
            cfg,
            &make_test_tokens("tok-2", "user-2"),
            crate::remote::PairingSlot::MustExist,
        )
        .expect("second sign-in");
        let id2 = crate::remote::Remotes::load(home)
            .expect("load")
            .sign_in_id("work")
            .expect("id2")
            .to_owned();

        assert_ne!(id1, id2, "sign-in folder IDs must never be reused");
        assert!(
            !store1.path().exists(),
            "previous token file must be deleted"
        );
        assert_eq!(store1.load().expect("load old"), None);
        assert_eq!(
            store2.load().expect("load new").expect("tokens").user_id,
            "user-2"
        );
        let remaining: Vec<_> = std::fs::read_dir(home.join("remote-credentials"))
            .expect("read_dir")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(remaining, vec![id2]);
    }

    #[cfg(unix)]
    #[test]
    fn retire_waits_for_the_refresh_lock() {
        use hermes_client::remote::{RemoteConfig, RemoteName};
        use std::os::unix::fs::OpenOptionsExt;
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        use std::time::Duration;

        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().to_path_buf();
        let cfg = RemoteConfig {
            name: RemoteName::parse("work").expect("name"),
            base_url: url::Url::parse("http://127.0.0.1:41104").expect("url"),
            provider: None,
        };
        let store = crate::remote::commit_paired_remote(
            &home,
            cfg,
            &make_test_tokens("tok-initial", "user-1"),
            crate::remote::PairingSlot::CreateOrSameUrl,
        )
        .expect("pair");

        // Hold the exact refresh lock file that `refresh_cached` uses.
        let lock_file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(store.lock_path())
            .expect("open lock");
        lock_file.lock().expect("acquire refresh lock");

        let finished = Arc::new(AtomicBool::new(false));
        let finished_bg = Arc::clone(&finished);
        let home_bg = home.clone();
        let handle = std::thread::spawn(move || {
            crate::remote::logout_remote(&home_bg, "work").expect("logout");
            finished_bg.store(true, Ordering::SeqCst);
        });

        std::thread::sleep(Duration::from_millis(60));
        assert!(
            !finished.load(Ordering::SeqCst),
            "retire must wait while the refresh lock is held"
        );
        assert!(
            store.path().exists(),
            "token file must not be deleted before the refresh lock is acquired"
        );

        // Simulate the in-flight refresh writing refreshed tokens right before releasing the lock.
        store
            .save(&make_test_tokens("tok-refreshed", "user-1"))
            .expect("refresh save");
        drop(lock_file);

        handle.join().expect("join logout");
        assert!(finished.load(Ordering::SeqCst));
        assert!(
            !store.path().exists(),
            "token file (including refreshed write) must be deleted once lock is acquired"
        );
        assert_eq!(store.load().expect("load"), None);
    }

    #[cfg(unix)]
    #[test]
    fn unbound_tokens_are_never_returned() {
        use hermes_client::remote::{RemoteConfig, RemoteName};
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path();
        let cfg = RemoteConfig {
            name: RemoteName::parse("work").expect("name"),
            base_url: url::Url::parse("http://127.0.0.1:41105").expect("url"),
            provider: None,
        };
        std::fs::write(
            home.join("remotes.toml"),
            "[remotes.work]\nurl = \"http://127.0.0.1:41105\"\n",
        )
        .expect("write remotes");

        // Legacy unbound token file at `<home>/remote-tokens/work.json`.
        let legacy_dir = home.join("remote-tokens");
        std::fs::create_dir_all(&legacy_dir).expect("mkdir");
        std::fs::set_permissions(&legacy_dir, std::fs::Permissions::from_mode(0o700))
            .expect("chmod");
        let legacy_file = legacy_dir.join("work.json");
        std::fs::write(
            &legacy_file,
            r#"{"version":1,"access_token":"legacy","refresh_token":"legacy-r","expires_at":4102444800,"provider":"basic","user_id":"legacy-u","saved_at":1}"#,
        )
        .expect("write legacy");
        std::fs::set_permissions(&legacy_file, std::fs::Permissions::from_mode(0o600))
            .expect("chmod");

        let remotes = crate::remote::Remotes::load(home).expect("load");
        assert!(
            remotes
                .signed_in_store(home, &cfg)
                .expect("unbound returns Ok(None)")
                .is_none(),
            "legacy tokens with no sign_in record must never be returned"
        );

        // A sign_in record whose `gateway` file is missing must return Err.
        let cred_dir = home.join("remote-credentials/work.0123456789abcdef0123456789abcdef");
        std::fs::create_dir_all(&cred_dir).expect("mkdir");
        std::fs::set_permissions(
            home.join("remote-credentials"),
            std::fs::Permissions::from_mode(0o700),
        )
        .expect("chmod");
        std::fs::set_permissions(&cred_dir, std::fs::Permissions::from_mode(0o700)).expect("chmod");
        std::fs::write(
            home.join("remotes.toml"),
            "[remotes.work]\nurl = \"http://127.0.0.1:41105\"\nsign_in = \"work.0123456789abcdef0123456789abcdef\"\n",
        )
        .expect("write remotes with sign_in");
        let remotes = crate::remote::Remotes::load(home).expect("load");
        assert!(
            remotes.signed_in_store(home, &cfg).is_err(),
            "missing gateway binding file must fail closed"
        );
    }

    #[cfg(unix)]
    #[test]
    fn failed_publish_leaves_tokens_unreachable() {
        use hermes_client::remote::{RemoteConfig, RemoteName};
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("readonly-root");
        std::fs::create_dir_all(home.join("remote-credentials")).expect("mkdir");
        std::fs::set_permissions(
            home.join("remote-credentials"),
            std::fs::Permissions::from_mode(0o700),
        )
        .expect("chmod creds");
        std::fs::write(home.join("remotes.lock"), b"").expect("lock file");
        std::fs::set_permissions(
            home.join("remotes.lock"),
            std::fs::Permissions::from_mode(0o600),
        )
        .expect("chmod lock");
        // Make `home` read-only so `Remotes::save` cannot create its temp file in `home`.
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o500))
            .expect("chmod readonly");

        let cfg = RemoteConfig {
            name: RemoteName::parse("work").expect("name"),
            base_url: url::Url::parse("http://127.0.0.1:41106").expect("url"),
            provider: None,
        };
        let res = crate::remote::commit_paired_remote(
            &home,
            cfg.clone(),
            &make_test_tokens("tok-unpublished", "u"),
            crate::remote::PairingSlot::CreateOrSameUrl,
        );
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700))
            .expect("restore perms");
        assert!(res.is_err(), "publish into read-only root must fail");

        let remotes = crate::remote::Remotes::load(&home).expect("load");
        assert!(remotes.entries.is_empty());
        assert!(remotes.signed_in_store(&home, &cfg).expect("ok").is_none());
        let leftover: Vec<_> = std::fs::read_dir(home.join("remote-credentials"))
            .expect("read_dir")
            .filter_map(Result::ok)
            .collect();
        assert!(
            leftover.is_empty(),
            "failed publish must clean up staged credential folder: {leftover:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn login_commit_refuses_a_removed_alias() {
        use hermes_client::remote::{RemoteConfig, RemoteName};
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path();
        let cfg = RemoteConfig {
            name: RemoteName::parse("work").expect("name"),
            base_url: url::Url::parse("http://127.0.0.1:41107").expect("url"),
            provider: None,
        };
        let mut remotes = crate::remote::Remotes::load(home).expect("load");
        remotes.add(cfg.clone()).expect("add");
        remotes.save(home).expect("save");
        crate::remote::remove_remote(home, "work").expect("remove");

        let err = crate::remote::commit_paired_remote(
            home,
            cfg,
            &make_test_tokens("tok-late", "u"),
            crate::remote::PairingSlot::MustExist,
        )
        .expect_err("login commit must refuse a removed alias");
        assert!(err.contains("removed while signing in"), "{err}");
        assert!(
            crate::remote::Remotes::load(home)
                .expect("load")
                .entries
                .is_empty()
        );
    }

    #[cfg(unix)]
    #[test]
    fn write_check_resolves_links_before_parent_components() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().expect("tempdir");
        let real_hermes = dir.path().join("real_parent/hermes");
        let real_sub = real_hermes.join("sub");
        std::fs::create_dir_all(&real_sub).expect("mkdir hermes/sub");
        let other = dir.path().join("other");
        std::fs::create_dir_all(&other).expect("mkdir other");
        let link = other.join("link");
        symlink(&real_sub, &link).expect("symlink");

        // `other/link/../new_talaria` resolves `link` first (`real_parent/hermes/sub`), then `..`
        // (`real_parent/hermes`), then `new_talaria` (inside Hermes home!).
        let tricky = link.join("..").join("new_talaria");
        let resolved = resolve_as_filesystem(&tricky).expect("resolve");
        assert_eq!(
            resolved,
            std::fs::canonicalize(&real_hermes)
                .expect("canon")
                .join("new_talaria")
        );
        let protected = ProtectedHomes::from_candidates(vec![real_hermes]).unwrap();
        let err = validate_talaria_write_dir(&tricky, &protected)
            .expect_err("symlink followed by .. into Hermes home must be refused");
        assert!(err.contains("Hermes home"), "{err}");

        // A `..` inside the non-existent tail must be rejected outright.
        let missing_dotdot = other.join("does-not-exist").join("..").join("safe");
        assert!(
            resolve_as_filesystem(&missing_dotdot).is_err(),
            ".. in missing tail must be refused"
        );
        assert!(validate_talaria_write_dir(&missing_dotdot, &protected).is_err());
    }

    #[test]
    fn protected_candidates_include_selected_effective_and_profile_root() {
        let user_home = std::path::Path::new("/home/alice");
        let env_home = std::path::Path::new("/env/hermes");
        let old_cfg = std::path::Path::new("/old/hermes");
        let selected = std::path::Path::new("/custom/root/profiles/work");
        let effective = std::path::Path::new("/effective/root/profiles/dev");
        let list = protected_candidates(
            user_home,
            Some(env_home),
            Some(old_cfg),
            Some(selected),
            Some(effective),
        );
        for expected in [
            "/home/alice/.hermes",
            "/env/hermes",
            "/old/hermes",
            "/custom/root/profiles/work",
            "/custom/root",
            "/effective/root/profiles/dev",
            "/effective/root",
        ] {
            assert!(
                list.contains(&std::path::PathBuf::from(expected)),
                "missing protected candidate {expected} in {list:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn credential_dirs_refuse_an_inner_hermes_home() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let talaria_dir = dir.path().join("talaria");

        for inner in [
            talaria_dir.join("remote-credentials"),
            talaria_dir.join("remote-credentials/work.inner"),
            talaria_dir.join("remote-tokens/inner-home"),
        ] {
            std::fs::create_dir_all(&inner).expect("mkdir");
            std::fs::set_permissions(&inner, std::fs::Permissions::from_mode(0o755))
                .expect("chmod");
            std::fs::write(inner.join("sentinel"), b"keep").expect("sentinel");
            let protected = ProtectedHomes::from_candidates(vec![inner.clone()]).unwrap();
            let err = validate_talaria_write_dir(&talaria_dir, &protected)
                .expect_err("credential dirs must refuse overlapping or inner Hermes home");
            assert!(err.contains("Hermes home"), "{inner:?}: {err}");
            assert_eq!(
                std::fs::metadata(&inner)
                    .expect("meta")
                    .permissions()
                    .mode()
                    & 0o777,
                0o755
            );
            assert_eq!(
                std::fs::read(inner.join("sentinel")).expect("read"),
                b"keep"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn stale_socket_is_not_an_available_gateway() {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("stale-home");
        std::fs::create_dir_all(&home).expect("mkdir");

        // Direct stale Unix socket (listener closed without unlinking socket file).
        let sock = home.join("gateway.sock");
        let listener = UnixListener::bind(&sock).expect("bind stale socket");
        std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        drop(listener);
        assert!(
            !local_gateway_answers(&home),
            "stale gateway.sock with no listener must not count as available"
        );

        // Pointer file targeting a stale Unix socket.
        std::fs::remove_file(&sock).expect("rm direct");
        let pointed = dir.path().join("pointed.sock");
        let listener2 = UnixListener::bind(&pointed).expect("bind pointed stale socket");
        std::fs::set_permissions(&pointed, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        drop(listener2);
        std::fs::write(
            home.join("gateway.sock.path"),
            format!("{}\n", pointed.display()),
        )
        .expect("write pointer");
        assert!(
            !local_gateway_answers(&home),
            "stale gateway.sock.path target must not count as available"
        );
    }
}
