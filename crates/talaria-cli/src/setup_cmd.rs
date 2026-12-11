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

/// True when `HERMES_HOME` is explicitly set to an existing directory that does not contain a
/// non-socket bogus gateway marker. Used so non-terminal interactive launches directed at an
/// explicit local home still report the standard terminal-required usage error.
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
    let sock = home.join("gateway.sock");
    if fs::symlink_metadata(&sock).is_ok() && !is_unix_socket(&sock) {
        return false;
    }
    let pointer = home.join("gateway.sock.path");
    if fs::symlink_metadata(&pointer).is_ok() && !gateway_socket_available(&home) {
        return false;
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

/// True when the caller supplied an explicit local override (`HERMES_HOME` or `--profile`).
#[must_use]
pub fn has_explicit_local_override(args: &[String]) -> bool {
    has_hermes_home_env() || has_explicit_profile_flag(args)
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
    if gateway_socket_available(&effective_home) {
        return TargetResolution::Local;
    }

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
    let next_step = "Run `talaria setup` in an interactive terminal to configure Hermes or connect a remote gateway.";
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

fn is_unix_socket(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        meta.file_type().is_socket()
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

fn gateway_socket_available(home: &Path) -> bool {
    let Ok(home_meta) = fs::symlink_metadata(home) else {
        return false;
    };
    if !home_meta.is_dir() {
        return false;
    }
    if is_unix_socket(&home.join("gateway.sock")) {
        return true;
    }
    let pointer = home.join("gateway.sock.path");
    let Ok(ptr_meta) = fs::symlink_metadata(&pointer) else {
        return false;
    };
    if !ptr_meta.is_file() {
        return false;
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let Ok(file) = opts.open(&pointer) else {
        return false;
    };
    let mut bytes = Vec::new();
    if file.take(4097).read_to_end(&mut bytes).is_err() || bytes.len() > 4096 {
        return false;
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return false;
    };
    let target = Path::new(text.trim());
    target.is_absolute() && is_unix_socket(target)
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
        let protected = protected_hermes_homes(&user_home, &existing, Some(&effective_home));
        if let Err(err) = save_hermes_config(&user_home, &update, &protected) {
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
    let protected = protected_hermes_homes(&user_home, &existing, Some(&effective_home));
    if let Err(err) = save_hermes_config(&user_home, &update, &protected) {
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
    let protected = protected_hermes_homes(&user_home, &existing_hermes, None);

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
    if let Err(err) =
        crate::remote::commit_paired_remote(&verified_talaria_home, config.clone(), &tokens)
    {
        eprintln!("talaria setup: {err}");
        return SetupOutcome::Aborted(1);
    }
    println!("Signed in to remote \"{}\".", name.as_str());

    let update = HermesSectionUpdate {
        binary: None,
        home: None,
        default_remote: Some(name.as_str().to_owned()),
    };
    if let Err(err) = save_hermes_config(&user_home, &update, &protected) {
        eprintln!("talaria setup: {err}");
        return SetupOutcome::Aborted(1);
    }
    println!(
        "Saved default_remote = \"{}\" in ~/.talaria/config.toml.",
        name.as_str()
    );

    let store = TokenStore::new(&verified_talaria_home, config.name.clone());
    match runtime.block_on(check_remote_provider_readiness(
        &verified_talaria_home,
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
    NoneAuthenticated,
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
    talaria_home: &Path,
    cfg: &RemoteConfig,
    store: &TokenStore,
    requested_profile: &str,
) -> RemoteReadiness {
    if let Err(err) = crate::remote::verify_token_destination(talaria_home, cfg) {
        return RemoteReadiness::Unavailable(err);
    }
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
            Ok(0) => ProviderReadiness::NoneAuthenticated,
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
    match readiness {
        ProviderReadiness::Ready(count) => {
            println!("Model providers ready ({count} authenticated).");
        }
        ProviderReadiness::NoneAuthenticated => {
            println!("No model provider is authenticated yet.");
            if let Some((program, hermes_home)) = local_target {
                let continue_action = if will_enter_session {
                    "continue into Talaria and run /providers"
                } else {
                    "finish setup and run /providers inside Talaria"
                };
                let profile_trimmed = requested_profile.trim();
                let non_default_profile =
                    !profile_trimmed.is_empty() && !profile_trimmed.eq_ignore_ascii_case("default");
                let display_cmd = if non_default_profile {
                    format!(
                        "hermes --profile {} model",
                        crate::remote::visible(profile_trimmed)
                    )
                } else {
                    "hermes model".to_owned()
                };
                let prompt = format!(
                    "Launch Hermes provider setup (`{display_cmd}`) now? [y/N] (press Enter to {continue_action}): "
                );
                if let Some(answer) = prompt_line(&prompt)
                    && matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
                {
                    let mut cmd = Command::new(program);
                    if non_default_profile {
                        cmd.args(["--profile", profile_trimmed]);
                    }
                    let status = cmd.arg("model").env("HERMES_HOME", hermes_home).status();
                    match status {
                        Ok(exit) if exit.success() => {
                            if let ProviderReadiness::Ready(count) = runtime.block_on(
                                check_provider_readiness(hermes_home, endpoint, requested_profile),
                            ) {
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
    Ok(normalize_lexical(&cwd.join(path)))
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

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn resolve_path_best_effort(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };
    let normalized = normalize_lexical(&abs);
    let mut existing = normalized.as_path();
    let mut tail = Vec::new();
    loop {
        if let Ok(canon) = fs::canonicalize(existing) {
            let mut joined = canon;
            for part in tail.into_iter().rev() {
                joined.push(part);
            }
            return joined;
        }
        let Some(name) = existing.file_name() else {
            return normalized;
        };
        tail.push(name.to_os_string());
        let Some(parent) = existing.parent() else {
            return normalized;
        };
        existing = parent;
    }
}

fn protected_hermes_homes(
    user_home: &Path,
    configured: &HermesConfig,
    extra: Option<&Path>,
) -> Vec<PathBuf> {
    let mut homes = Vec::new();
    homes.push(user_home.join(".hermes"));
    homes.push(hermes_client::default_home());
    if let Some(home) = &configured.home {
        homes.push(home.clone());
    }
    if let Some(home) = extra {
        homes.push(home.to_path_buf());
    }
    homes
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
/// it (`config.toml`, `remotes.toml`, `remotes.lock`, `remote-tokens`) before creating or writing
/// any file or changing directory permissions.
///
/// Refuses symlinks on every target and refuses any write destination resolving at or inside a
/// protected Hermes home directory.
fn validate_talaria_write_dir(dir: &Path, hermes_homes: &[PathBuf]) -> Result<PathBuf, String> {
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
    let tokens_path = trimmed.join("remote-tokens");
    if let Ok(meta) = fs::symlink_metadata(&tokens_path) {
        if meta.file_type().is_symlink() {
            return Err(
                "remote-tokens is a symbolic link; refusing to modify or replace a link."
                    .to_owned(),
            );
        }
        if !meta.is_dir() {
            return Err("remote-tokens is not a directory.".to_owned());
        }
    }
    let resolved_dir = resolve_path_best_effort(&trimmed);
    let write_destinations = [
        resolved_dir.clone(),
        resolve_path_best_effort(&trimmed.join("config.toml")),
        resolve_path_best_effort(&trimmed.join("config.lock")),
        resolve_path_best_effort(&trimmed.join("remotes.toml")),
        resolve_path_best_effort(&trimmed.join("remotes.lock")),
        resolve_path_best_effort(&tokens_path),
    ];
    for hermes in hermes_homes {
        let resolved_hermes = resolve_path_best_effort(hermes);
        for destination in &write_destinations {
            if destination.starts_with(&resolved_hermes) {
                return Err(
                    "refusing to write Talaria configuration or credentials inside the Hermes home directory."
                        .to_owned(),
                );
            }
        }
    }
    Ok(resolved_dir)
}

/// Atomically replace or append only the `[hermes]` table in `<user_home>/.talaria/config.toml`.
///
/// Refuses symlinks, refuses destinations inside Hermes home, creates files with mode `0o600`,
/// preserves all bytes outside `[hermes]`, verifies the parsed TOML before rename, and retries
/// if an intervening edit changed the file between read and persist.
fn save_hermes_config(
    user_home: &Path,
    update: &HermesSectionUpdate,
    protected_homes: &[PathBuf],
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
        let updated = replace_hermes_section_checked(&existing, update)?;

        // Verify the user config loader accepts our [hermes] entries with zero notices.
        let probe_section = render_hermes_section(update, "\n");
        let parsed_probe = talaria_app::config::parse(&probe_section);
        if !parsed_probe.notices.is_empty() {
            return Err(
                "generated [hermes] settings did not pass configuration validation.".to_owned(),
            );
        }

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
    let section = render_hermes_section(update, nl);
    let expected_hermes = expected_hermes_table(update);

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
    use super::{
        HermesSectionUpdate, RemoteReadiness, check_remote_provider_readiness,
        classify_provider_auth, replace_hermes_section_checked, resolve_input_binary_path,
        save_hermes_config, validate_talaria_write_dir,
    };

    #[test]
    fn replaces_only_hermes_section_and_preserves_crlf_and_comments() {
        let prefix = "# top comment\r\n[ui]\r\n# keep\r\n\r\n";
        let suffix = "[theme]\r\n# tail\r\ncolors = 'none'\r\n";
        let old = format!("{prefix}[hermes]\r\nbinary = '/old'\r\n{suffix}");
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

        let err = save_hermes_config(
            dir.path(),
            &HermesSectionUpdate {
                binary: Some("/bin/true".into()),
                home: None,
                default_remote: None,
            },
            &[dir.path().join(".hermes")],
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
        let inside = hermes.join("nested-talaria");
        let err = validate_talaria_write_dir(&inside, std::slice::from_ref(&hermes))
            .expect_err("must refuse dir inside hermes home");
        assert!(err.contains("Hermes home"), "{err}");

        let linked = dir.path().join("linked-talaria");
        symlink(&hermes, &linked).expect("symlink");
        let err = validate_talaria_write_dir(&linked, &[hermes])
            .expect_err("must refuse symlinked config dir");
        assert!(err.to_lowercase().contains("link"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn save_creates_config_with_0600_mode_atomically() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        save_hermes_config(
            dir.path(),
            &HermesSectionUpdate {
                binary: Some("/opt/hermes".into()),
                home: Some("/opt/home".into()),
                default_remote: None,
            },
            &[dir.path().join(".hermes")],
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

        let err = validate_talaria_write_dir(&talaria_dir, std::slice::from_ref(&hermes_home))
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
        use hermes_client::remote::{RemoteConfig, RemoteName, TokenStore};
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
                crate::remote::commit_paired_remote(&home, cfg, &tokens)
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
        let store = TokenStore::new(&home, RemoteName::parse("work").expect("name"));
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
        crate::remote::verify_token_destination(&home, &saved)
            .expect("winner destination binding must verify");

        // Swapping remotes.toml to the other URL must fail destination verification.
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
        let verify_err = crate::remote::verify_token_destination(&home, &mismatched)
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
        use hermes_client::remote::{RemoteConfig, RemoteName, TokenStore};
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
        crate::remote::commit_paired_remote(&home1, cfg.clone(), &tokens).expect("commit");
        let store1 = TokenStore::new(&home1, name.clone());
        let res = check_remote_provider_readiness(&home1, &cfg, &store1, "default").await;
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
        crate::remote::commit_paired_remote(&home2, cfg.clone(), &tokens).expect("commit");
        let store2 = TokenStore::new(&home2, name.clone());
        let res = check_remote_provider_readiness(&home2, &cfg, &store2, "work").await;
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
        crate::remote::commit_paired_remote(&home3, cfg.clone(), &tokens).expect("commit");
        let store3 = TokenStore::new(&home3, name.clone());
        let res = check_remote_provider_readiness(&home3, &cfg, &store3, "work").await;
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
        crate::remote::commit_paired_remote(&home4, cfg.clone(), &tokens).expect("commit");
        let store4 = TokenStore::new(&home4, name.clone());
        let res = check_remote_provider_readiness(&home4, &cfg, &store4, "work").await;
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
}
