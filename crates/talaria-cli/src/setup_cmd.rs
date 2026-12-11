//! Guided `talaria setup` wizard, read-only `--check`, and atomic `[hermes]` config updates.

use std::fs::{self, OpenOptions};
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use clap::Parser;
use hermes_client::remote::{RemoteConfig, RemoteName};
use hermes_client::rpc::CallOptions;
use hermes_client::{
    Client, DiscoverOptions, Endpoint, EnsurePolicy, Purpose, Scope, connect, discover_with,
    handshake, mint_ticket,
};
use hermes_contract::methods::legacy::model_options;
use hermes_contract::schemas::ModelOptionsParams;
use talaria_app::config::HermesConfig;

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

/// True when a local Hermes binary, configured home, `HERMES_HOME`, or running default socket
/// resolves without needing first-time setup.
#[must_use]
pub fn local_target_resolves(hermes: &HermesConfig) -> bool {
    if has_hermes_home_env() || hermes.binary.is_some() || hermes.home.is_some() {
        return true;
    }
    if find_executable_on_path("hermes").is_some() {
        return true;
    }
    let home = hermes_client::default_home();
    gateway_marker_present(&home)
}

fn gateway_marker_present(home: &Path) -> bool {
    fs::symlink_metadata(home.join("gateway.sock")).is_ok()
        || fs::symlink_metadata(home.join("gateway.sock.path")).is_ok()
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
        return run_check();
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
pub fn run_auto_entry() -> SetupOutcome {
    let args = SetupArgs {
        check: false,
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
fn run_check() -> u8 {
    let hermes = load_user_hermes_config();
    let runtime = match build_runtime() {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("talaria setup --check: {err}");
            return 1;
        }
    };
    if !has_hermes_home_env()
        && let Some(remote_name) = hermes.default_remote.as_deref()
    {
        return runtime.block_on(check_remote_target(remote_name));
    }
    runtime.block_on(check_local_target(&hermes))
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
    if let Some(next) = &report.next_step {
        println!("Next step: {next}");
    }
    if report.ok { 0 } else { 1 }
}

async fn check_local_target(hermes: &HermesConfig) -> u8 {
    let home = if has_hermes_home_env() {
        hermes_client::default_home()
    } else if let Some(configured) = &hermes.home {
        configured.clone()
    } else {
        hermes_client::default_home()
    };
    let program_found = match &hermes.binary {
        Some(path) if path.is_absolute() => is_executable_file(path),
        Some(name) => find_executable_on_path(&name.to_string_lossy()).is_some(),
        None => find_executable_on_path("hermes").is_some(),
    };
    let options = DiscoverOptions {
        ensure: EnsurePolicy::Never,
        ..DiscoverOptions::default()
    };
    match discover_with(&home, &options).await {
        Ok(endpoint) => {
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
            "1" => match flow_install_local(will_enter_session) {
                InstallStep::Completed(outcome) => return outcome,
                InstallStep::Cancelled => continue,
            },
            "2" => return flow_custom_local(will_enter_session),
            "3" => return flow_remote(args),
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

fn flow_install_local(will_enter_session: bool) -> InstallStep {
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
    if configured_binary.is_some() || existing.default_remote.is_some() || existing.binary.is_some()
    {
        let update = HermesSectionUpdate {
            binary: configured_binary
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            home: existing.home.map(|p| p.to_string_lossy().into_owned()),
            default_remote: None,
        };
        if let Err(err) = save_hermes_config(&user_home, &update) {
            eprintln!("talaria setup: {err}");
            return InstallStep::Completed(SetupOutcome::Aborted(1));
        }
    }

    let hermes_home = hermes_client::default_home();
    let runtime = match build_runtime() {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return InstallStep::Completed(SetupOutcome::Aborted(1));
        }
    };
    let options = DiscoverOptions {
        ensure: EnsurePolicy::Run {
            program: binary,
            timeout: Duration::from_secs(90),
        },
        ..DiscoverOptions::default()
    };
    match runtime.block_on(discover_with(&hermes_home, &options)) {
        Ok(endpoint) => {
            println!("Hermes gateway is ready.");
            let readiness = runtime.block_on(check_provider_readiness(&hermes_home, &endpoint));
            handle_provider_readiness(readiness, will_enter_session);
            InstallStep::Completed(SetupOutcome::LocalReady {
                binary: configured_binary,
                home: None,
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

fn flow_custom_local(will_enter_session: bool) -> SetupOutcome {
    let user_home = match user_home_dir() {
        Ok(home) => home,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };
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
    let configured_binary = if binary_trimmed.is_empty() {
        if find_executable_on_path("hermes").is_none() {
            eprintln!("talaria setup: `hermes` was not found on PATH.");
            return SetupOutcome::Aborted(1);
        }
        None
    } else {
        let expanded = expand_input_path(binary_trimmed, &user_home);
        if !is_executable_file(&expanded) {
            eprintln!(
                "talaria setup: the specified Hermes binary does not exist or is not executable."
            );
            return SetupOutcome::Aborted(1);
        }
        Some(expanded)
    };

    let home_trimmed = raw_home.trim();
    let configured_home = if home_trimmed.is_empty() {
        None
    } else {
        let expanded = expand_input_path(home_trimmed, &user_home);
        match fs::metadata(&expanded) {
            Ok(meta) if meta.is_dir() => Some(expanded),
            _ => {
                eprintln!("talaria setup: the specified Hermes home directory does not exist.");
                return SetupOutcome::Aborted(1);
            }
        }
    };

    let update = HermesSectionUpdate {
        binary: configured_binary
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned()),
        home: configured_home
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned()),
        default_remote: None,
    };
    if let Err(err) = save_hermes_config(&user_home, &update) {
        eprintln!("talaria setup: {err}");
        return SetupOutcome::Aborted(1);
    }

    let resolved_home = configured_home
        .clone()
        .unwrap_or_else(hermes_client::default_home);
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
    match runtime.block_on(discover_with(&resolved_home, &options)) {
        Ok(endpoint) => {
            println!("Adopted existing Hermes gateway.");
            let readiness = runtime.block_on(check_provider_readiness(&resolved_home, &endpoint));
            handle_provider_readiness(readiness, will_enter_session);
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

fn flow_remote(args: &SetupArgs) -> SetupOutcome {
    let user_home = match user_home_dir() {
        Ok(home) => home,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };
    let talaria_home = match crate::remote::talaria_home() {
        Ok(home) => home,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };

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

    let config = RemoteConfig {
        name: name.clone(),
        base_url,
        provider: None,
    };
    if let Err(err) = crate::remote::upsert_remote(&talaria_home, config.clone()) {
        eprintln!("talaria setup: {err}");
        return SetupOutcome::Aborted(1);
    }

    let runtime = match build_runtime() {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("talaria setup: {err}");
            return SetupOutcome::Aborted(1);
        }
    };
    let tokens = match runtime.block_on(crate::remote::login_remote(
        &talaria_home,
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
    println!(
        "Signed in to {} as {}.",
        name.as_str(),
        crate::remote::visible(&tokens.user_id)
    );

    let update = HermesSectionUpdate {
        binary: None,
        home: None,
        default_remote: Some(name.as_str().to_owned()),
    };
    if let Err(err) = save_hermes_config(&user_home, &update) {
        eprintln!("talaria setup: {err}");
        return SetupOutcome::Aborted(1);
    }
    println!(
        "Saved default_remote = \"{}\" in ~/.talaria/config.toml.",
        name.as_str()
    );
    SetupOutcome::RemoteReady {
        name: name.as_str().to_owned(),
    }
}

enum ProviderReadiness {
    Ready(usize),
    NoneAuthenticated,
    Unknown,
}

async fn check_provider_readiness(home: &Path, endpoint: &Endpoint) -> ProviderReadiness {
    let profile = match endpoint.resolve_profile("default") {
        Ok(profile) => profile,
        Err(_) => match endpoint.profiles().first() {
            Some(first) => first.id.clone(),
            None => return ProviderReadiness::Unknown,
        },
    };
    let Ok(ticket) = mint_ticket(
        home,
        endpoint,
        &profile,
        Purpose::Interactive,
        Scope::profile(),
    )
    .await
    else {
        return ProviderReadiness::Unknown;
    };
    let Ok(mut connection) = connect(endpoint, ticket).await else {
        return ProviderReadiness::Unknown;
    };
    if handshake(&mut connection).await.is_err() {
        return ProviderReadiness::Unknown;
    }
    let (client, _inbound) = Client::start(connection.into_parts());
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
        Ok(catalogue) => {
            let count = catalogue
                .providers
                .iter()
                .filter(|provider| provider.authenticated != Some(false))
                .count();
            if count == 0 {
                ProviderReadiness::NoneAuthenticated
            } else {
                ProviderReadiness::Ready(count)
            }
        }
        Err(_) => ProviderReadiness::Unknown,
    }
}

fn handle_provider_readiness(readiness: ProviderReadiness, will_enter_session: bool) {
    match readiness {
        ProviderReadiness::Ready(count) => {
            println!("Model providers ready ({count} authenticated).");
        }
        ProviderReadiness::NoneAuthenticated | ProviderReadiness::Unknown => {
            println!(
                "No model provider is authenticated yet. You can configure a provider inside Talaria with /providers."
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

fn expand_input_path(raw: &str, user_home: &Path) -> PathBuf {
    if raw == "~" {
        user_home.to_path_buf()
    } else if let Some(rest) = raw.strip_prefix("~/") {
        user_home.join(rest)
    } else {
        PathBuf::from(raw)
    }
}

/// Atomically replace or append only the `[hermes]` table in `<user_home>/.talaria/config.toml`.
///
/// Refuses symlinks, creates files with mode `0o600`, preserves all bytes outside `[hermes]`,
/// and writes via a temporary file in the same directory followed by `sync_all` and rename.
fn save_hermes_config(user_home: &Path, update: &HermesSectionUpdate) -> Result<(), String> {
    let config_path = talaria_app::config::user_config_path(user_home);
    let Some(dir) = config_path.parent() else {
        return Err("could not determine ~/.talaria configuration directory".to_owned());
    };
    ensure_safe_config_dir(dir)?;
    let existing = read_existing_config_nofollow(&config_path)?;
    let updated = replace_hermes_section(&existing, update);
    toml::from_str::<toml::Table>(&updated)
        .map_err(|_| "generated ~/.talaria/config.toml was not valid TOML".to_owned())?;

    // Re-check symlink right before rename so an operator symlink is never replaced.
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
            .map_err(|_| "could not set 0600 permissions on ~/.talaria/config.toml".to_owned())?;
    }
    temp.write_all(updated.as_bytes())
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|_| "could not write ~/.talaria/config.toml".to_owned())?;
    temp.persist(&config_path)
        .map_err(|_| "could not atomically replace ~/.talaria/config.toml".to_owned())?;
    Ok(())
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

fn replace_hermes_section(existing: &str, update: &HermesSectionUpdate) -> String {
    let nl = if existing.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let section = render_hermes_section(update, nl);
    if let Some((start, end)) = find_hermes_section_bounds(existing) {
        let mut out = String::with_capacity(existing.len() + section.len());
        out.push_str(&existing[..start]);
        out.push_str(&section);
        out.push_str(&existing[end..]);
        return out;
    }
    if existing.is_empty() {
        return section;
    }
    let mut out = String::with_capacity(existing.len() + section.len() + 4);
    out.push_str(existing);
    if !existing.ends_with('\n') {
        out.push_str(nl);
    }
    if !existing.ends_with("\n\n") && !existing.ends_with("\r\n\r\n") {
        out.push_str(nl);
    }
    out.push_str(&section);
    out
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

fn find_hermes_section_bounds(text: &str) -> Option<(usize, usize)> {
    let mut offset = 0usize;
    let mut hermes_start: Option<usize> = None;
    for chunk in text.split_inclusive('\n') {
        let line = chunk.trim_end_matches(['\r', '\n']);
        if let Some(header) = parse_table_header(line) {
            if let Some(start) = hermes_start {
                return Some((start, offset));
            }
            if header == "hermes" {
                hermes_start = Some(offset);
            }
        }
        offset += chunk.len();
    }
    hermes_start.map(|start| (start, text.len()))
}

fn parse_table_header(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    if !trimmed.starts_with('[') {
        return None;
    }
    if trimmed.starts_with("[[") {
        let after = trimmed.strip_prefix("[[")?;
        let close = after.find("]]")?;
        let rest = after[close + 2..].trim();
        if rest.is_empty() || rest.starts_with('#') {
            return Some(after[..close].trim());
        }
        return None;
    }
    let after = trimmed.strip_prefix('[')?;
    let close = after.find(']')?;
    let rest = after[close + 1..].trim();
    if rest.is_empty() || rest.starts_with('#') {
        Some(after[..close].trim())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{HermesSectionUpdate, replace_hermes_section, save_hermes_config};

    #[test]
    fn replaces_only_hermes_section_and_preserves_crlf_and_comments() {
        let prefix = "# top comment\r\n[ui]\r\n# keep\r\n\r\n";
        let suffix = "[theme]\r\n# tail\r\ncolors = 'none'\r\n";
        let old = format!("{prefix}[hermes]\r\nbinary = '/old'\r\n{suffix}");
        let new = replace_hermes_section(
            &old,
            &HermesSectionUpdate {
                binary: Some("/new/hermes".into()),
                home: Some("/new/home".into()),
                default_remote: None,
            },
        );
        assert!(new.starts_with(prefix), "{new:?}");
        assert!(new.ends_with(suffix), "{new:?}");
        let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
        assert_eq!(parsed["hermes"]["binary"].as_str(), Some("/new/hermes"));
        assert_eq!(parsed["hermes"]["home"].as_str(), Some("/new/home"));
        assert_eq!(parsed["theme"]["colors"].as_str(), Some("none"));
    }

    #[test]
    fn appends_hermes_section_when_missing() {
        let old = "# comment\n[ui]\nmouse = true\n";
        let new = replace_hermes_section(
            old,
            &HermesSectionUpdate {
                binary: None,
                home: None,
                default_remote: Some("work".into()),
            },
        );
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
        )
        .expect("save");
        let path = dir.path().join(".talaria/config.toml");
        let mode = std::fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}
