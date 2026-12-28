//! Guided `talaria setup` wizard, read-only `--check`, and atomic `[hermes]` config updates.

use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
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
pub use talaria_app::remote_store::has_hermes_home_env;
use talaria_app::remote_store::{
    HermesEdit, HermesSectionUpdate, ProtectedHomes, resolve_as_filesystem, save_hermes_config,
    validate_talaria_write_dir,
};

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

/// An explicit workflow profile overrides the configured profile on the selected host.
#[must_use]
pub(crate) fn has_explicit_profile_flag(args: &[String]) -> bool {
    args.iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--profile" || arg.starts_with("--profile="))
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
    let paired = match crate::remote::commit_paired_remote(
        &verified_talaria_home,
        config.clone(),
        &tokens,
        crate::remote::PairingSlot::CreateOrSameUrl,
    ) {
        Ok(paired) => paired,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };
    println!("Signed in to remote \"{}\".", name.as_str());
    if let Some(sentence) = paired.previous.sentence_about_the_previous_one() {
        println!("{sentence}");
    }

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
        &paired.store,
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
                picker_usage: false,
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
                picker_usage: false,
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

pub(crate) fn save_default_profile(profile: Option<&str>) -> Result<(), String> {
    let home = user_home_dir()?;
    let configured = load_user_hermes_config();
    let protected = ProtectedHomes::for_setup(&home, &configured, None, None)?;
    save_hermes_config(&home, HermesEdit::DefaultProfile(profile), &protected)
}

#[cfg(test)]
mod tests {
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
        RemoteReadiness, check_remote_provider_readiness, classify_provider_auth,
        local_gateway_answers, resolve_input_binary_path,
    };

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
        .expect("commit")
        .store;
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
        .expect("commit")
        .store;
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
        .expect("commit")
        .store;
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
        .expect("commit")
        .store;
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
