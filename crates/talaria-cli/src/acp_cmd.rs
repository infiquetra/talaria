//! ACP agent diagnostics and stdio editor bridge (`talaria acp`).

use std::path::{Path, PathBuf};

use clap::{Arg, ArgAction, ColorChoice, Command};
use hermes_client::remote::{RemoteDial, RemoteError, RemoteName, TokenStore};
use talaria_app::acp::{AcpConfig, ServeOptions, ServeOutcome, probe_agent, serve_stdio};
use talaria_app::connection::ConnectionService;
use talaria_app::launch::{Launch, StartMode};

const ACP_USAGE: &str = "Usage: talaria acp <agents [--probe] | serve [--profile <name> | --remote <name>] [--session <id>]>";
const SERVE_USAGE: &str =
    "Usage: talaria acp serve [--profile <name> | --remote <name>] [--session <id>]";

/// What `talaria acp` takes, as help, the shell completions and the manual page show it.
/// [`parse_args`] reads the command line and keeps its own messages.
pub fn command() -> Command {
    Command::new("talaria acp")
        .about("Check external ACP agents or bridge an editor to a Hermes gateway")
        .color(ColorChoice::Never)
        .disable_help_subcommand(true)
        .subcommand_required(true)
        .subcommand(
            Command::new("agents")
                .about("Check that the configured external ACP agents can be started")
                .arg(
                    Arg::new("probe")
                        .long("probe")
                        .action(ArgAction::SetTrue)
                        .help("Also check each agent's version handshake, without a session"),
                ),
        )
        .subcommand(
            Command::new("serve")
                .about("Bridge an editor over stdio to a local or remote Hermes gateway")
                .arg(
                    Arg::new("profile")
                        .long("profile")
                        .value_name("name")
                        .conflicts_with("remote")
                        .help("Local Hermes profile (default: default)"),
                )
                .arg(
                    Arg::new("remote")
                        .long("remote")
                        .value_name("name")
                        .help("Configured remote Hermes gateway"),
                )
                .arg(
                    Arg::new("session")
                        .long("session")
                        .value_name("id")
                        .help("Resume an existing Hermes session on first session/new"),
                ),
        )
}

#[derive(Debug, PartialEq, Eq)]
enum AcpCommand {
    Help,
    AgentsHelp,
    ServeHelp,
    Agents { probe: bool },
    Serve(ServeArgs),
}

/// The usage error `talaria acp` answers this command line with, if it refuses it.
pub fn usage_error(args: &[String]) -> Option<String> {
    parse_args(args).err()
}

#[derive(Debug, PartialEq, Eq)]
struct ServeArgs {
    profile: Option<String>,
    remote: Option<String>,
    session: Option<String>,
}

fn parse_args(args: &[String]) -> Result<AcpCommand, String> {
    match args {
        [command] if command == "acp" => Err(ACP_USAGE.into()),
        [command, flag] if command == "acp" && matches!(flag.as_str(), "--help" | "-h") => {
            Ok(AcpCommand::Help)
        }
        [command, subcommand, rest @ ..] if command == "acp" && subcommand == "agents" => {
            parse_agents_args(rest)
        }
        [command, subcommand, rest @ ..] if command == "acp" && subcommand == "serve" => {
            parse_serve_args(rest)
        }
        _ => Err(ACP_USAGE.into()),
    }
}

fn parse_agents_args(rest: &[String]) -> Result<AcpCommand, String> {
    let mut probe = false;
    for flag in rest {
        match flag.as_str() {
            "--help" | "-h" => return Ok(AcpCommand::AgentsHelp),
            "--probe" if !probe => probe = true,
            _ => return Err(ACP_USAGE.into()),
        }
    }
    Ok(AcpCommand::Agents { probe })
}

fn parse_serve_args(rest: &[String]) -> Result<AcpCommand, String> {
    let mut profile: Option<String> = None;
    let mut remote: Option<String> = None;
    let mut session: Option<String> = None;
    let mut index = 0;

    while index < rest.len() {
        let arg = rest[index].as_str();
        if matches!(arg, "--help" | "-h") {
            return Ok(AcpCommand::ServeHelp);
        }
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (arg, None),
        };
        let target = match flag {
            "--profile" => &mut profile,
            "--remote" => &mut remote,
            "--session" => &mut session,
            _ => return Err(format!("talaria acp serve: unknown option.\n{SERVE_USAGE}")),
        };
        if target.is_some() {
            return Err(format!(
                "talaria acp serve: {flag} was given more than once.\n{SERVE_USAGE}"
            ));
        }
        let raw = match inline {
            Some(value) => value,
            None => {
                index += 1;
                match rest.get(index) {
                    Some(value) => value.as_str(),
                    None => {
                        return Err(format!(
                            "talaria acp serve: {flag} requires a value.\n{SERVE_USAGE}"
                        ));
                    }
                }
            }
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(format!(
                "talaria acp serve: {flag} requires a non-empty value.\n{SERVE_USAGE}"
            ));
        }
        *target = Some(trimmed.to_owned());
        index += 1;
    }

    if profile.is_some() && remote.is_some() {
        return Err(format!(
            "talaria acp serve: cannot combine --profile and --remote.\n{SERVE_USAGE}"
        ));
    }
    if let Some(name) = remote.as_deref()
        && let Err(error) = RemoteName::parse(name)
    {
        return Err(format!("talaria acp serve: {error}"));
    }

    Ok(AcpCommand::Serve(ServeArgs {
        profile,
        remote,
        session,
    }))
}

/// Prints the help a command line asks for and returns the exit code. `None` when the line
/// asks for anything else.
pub fn help(args: &[String]) -> Option<std::process::ExitCode> {
    matches!(
        parse_args(args),
        Ok(AcpCommand::Help | AcpCommand::AgentsHelp | AcpCommand::ServeHelp)
    )
    .then(|| run(args).into())
}

pub fn run(args: &[String]) -> u8 {
    match parse_args(args) {
        Ok(AcpCommand::Help) => {
            print!("{}", crate::args::rendered_help(command(), &[]));
            0
        }
        Ok(AcpCommand::AgentsHelp) => {
            print!("{}", crate::args::rendered_help(command(), &["agents"]));
            0
        }
        Ok(AcpCommand::ServeHelp) => {
            print!("{}", crate::args::rendered_help(command(), &["serve"]));
            0
        }
        Ok(AcpCommand::Agents { probe }) => run_agents(probe),
        Ok(AcpCommand::Serve(serve_args)) => run_serve(serve_args),
        Err(message) => {
            eprintln!("{}", crate::terminal_text(&message));
            2
        }
    }
}

fn run_serve(serve_args: ServeArgs) -> u8 {
    // Check remote credentials before opening any flight writer, socket, or stdio loop.
    let remote_target = if let Some(remote_name) = serve_args.remote {
        let loaded = crate::remote::talaria_home().and_then(|home| {
            let cfg = crate::remote::Remotes::load(&home)?.get(&remote_name)?;
            let store = TokenStore::new(&home, cfg.name.clone());
            match store.load() {
                Ok(Some(_)) => Ok((cfg, store)),
                Ok(None) => Err(format!(
                    "not signed in to {remote_name}. Run `talaria remote login {remote_name}` first."
                )),
                Err(error) => Err(error.to_string()),
            }
        });
        match loaded {
            Ok(pair) => Some(pair),
            Err(error) => {
                eprintln!(
                    "{}",
                    crate::terminal_text(&format!("talaria acp serve: {error}"))
                );
                return 1;
            }
        }
    } else {
        None
    };

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => {
            eprintln!("talaria acp serve: could not start the async runtime.");
            return 1;
        }
    };

    if let Some((cfg, store)) = &remote_target
        && let Err(error) = runtime.block_on(hermes_client::remote::native_auth::ensure_signed_in(
            cfg, store,
        ))
    {
        let message = remote_auth_message(error, cfg.name.as_str());
        eprintln!(
            "{}",
            crate::terminal_text(&format!("talaria acp serve: {message}"))
        );
        return 1;
    }

    crate::args::start_flight("acp");

    let profile = serve_args.profile.unwrap_or_else(|| "default".to_owned());
    let launch = Launch {
        mode: StartMode::New,
        model: None,
        provider: None,
        effort: None,
        profile: profile.clone(),
        folder: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        record: None,
        bench_replay: None,
        no_ensure: true,
    };

    let opened = runtime.block_on(async {
        if let Some((cfg, store)) = remote_target {
            let dial = RemoteDial::new(cfg, store, profile);
            ConnectionService::open_with_dial(&launch, dial).await
        } else {
            let hermes_home = hermes_client::default_home();
            ConnectionService::open(&launch, &hermes_home, None).await
        }
    });

    let connection = match opened {
        Ok(connection) => connection,
        Err(failure) => {
            eprintln!(
                "{}",
                crate::terminal_text(&format!(
                    "talaria acp serve: {} ({})",
                    failure.what, failure.next_step
                ))
            );
            return failure.exit_code.max(1);
        }
    };

    let flight_id =
        hermes_client::record::flight().and_then(|writer| writer.id().map(str::to_owned));
    let outcome = runtime.block_on(serve_stdio(
        connection,
        ServeOptions {
            default_session: serve_args.session,
            flight_id,
            ..ServeOptions::default()
        },
    ));

    match outcome {
        ServeOutcome::EditorClosed => 0,
        ServeOutcome::OutputClosed => 1,
        ServeOutcome::GatewayClosed(reason) => {
            eprintln!(
                "{}",
                crate::terminal_text(&format!("talaria acp serve: {reason}"))
            );
            1
        }
    }
}

fn remote_auth_message(error: RemoteError, name: &str) -> String {
    match error {
        RemoteError::NotSignedIn { .. }
        | RemoteError::RefusedAfterRefresh { .. }
        | RemoteError::Refresh(hermes_client::remote::RefreshError::SessionExpired { .. }) => {
            format!("not signed in to {name}. Run `talaria remote login {name}` first.")
        }
        other => other.to_string(),
    }
}

fn run_agents(probe: bool) -> u8 {
    crate::args::start_flight("acp");
    let Some(home) = std::env::var_os("HOME") else {
        eprintln!("Talaria could not read ~/.talaria/config.toml (home is unavailable).");
        return 2;
    };
    let path = talaria_app::config::user_config_path(Path::new(&home));
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return 0,
        Err(error) => {
            eprintln!(
                "{}",
                crate::terminal_text(&format!(
                    "Talaria could not read ~/.talaria/config.toml ({}). Using the default settings.",
                    error.kind()
                ))
            );
            return 2;
        }
    };
    let config = match AcpConfig::parse(&text) {
        Ok(config) => config,
        Err(_) => {
            for notice in talaria_app::config::parse(&text).notices {
                eprintln!("{}", crate::terminal_text(&notice));
            }
            return 2;
        }
    };
    let runtime = if probe {
        match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => Some(runtime),
            Err(_) => {
                eprintln!("Could not start the agent probe.");
                return 1;
            }
        }
    } else {
        None
    };
    let mut status = 0;
    for entry in &config.agents {
        let id = talaria_core::text::sanitize(&entry.id);
        let name = talaria_core::text::sanitize(&entry.display_name);
        if !command_exists(&entry.command) {
            let command = talaria_core::text::sanitize(&entry.command);
            println!(
                "{}",
                crate::terminal_text(&format!(
                    "{id}: {name} - missing: command \"{command}\" not found"
                ))
            );
            status = 1;
            continue;
        }
        if let Some(runtime) = &runtime {
            match runtime.block_on(probe_agent(entry)) {
                Ok(report) => println!(
                    "{}",
                    crate::terminal_text(&format!(
                        "{id}: {name} - ok - {}, protocol {}",
                        report.agent_name, report.protocol_version
                    ))
                ),
                Err(error) => {
                    eprintln!(
                        "{}",
                        crate::terminal_text(&format!("{id}: probe failed: {error}"))
                    );
                    status = 1;
                }
            }
        } else {
            println!("{}", crate::terminal_text(&format!("{id}: {name} - ok")));
        }
    }
    status
}

fn command_exists(command: &str) -> bool {
    if command.contains('/') {
        return executable(Path::new(command));
    }
    std::env::var_os("PATH")
        .map(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join(command))
                .any(|candidate| executable(&candidate))
        })
        .unwrap_or(false)
}

fn executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vec_args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn parse_args_handles_help_agents_and_serve_flags() {
        assert_eq!(
            parse_args(&vec_args(&["acp", "--help"])),
            Ok(AcpCommand::Help)
        );
        assert_eq!(
            parse_args(&vec_args(&["acp", "serve", "-h"])),
            Ok(AcpCommand::ServeHelp)
        );
        assert_eq!(
            parse_args(&vec_args(&["acp", "agents"])),
            Ok(AcpCommand::Agents { probe: false })
        );
        assert_eq!(
            parse_args(&vec_args(&["acp", "agents", "--probe"])),
            Ok(AcpCommand::Agents { probe: true })
        );
        assert_eq!(
            parse_args(&vec_args(&[
                "acp",
                "serve",
                "--profile=dev",
                "--session",
                "sess-42"
            ])),
            Ok(AcpCommand::Serve(ServeArgs {
                profile: Some("dev".into()),
                remote: None,
                session: Some("sess-42".into()),
            }))
        );
        assert_eq!(
            parse_args(&vec_args(&["acp", "serve", "--remote", "work"])),
            Ok(AcpCommand::Serve(ServeArgs {
                profile: None,
                remote: Some("work".into()),
                session: None,
            }))
        );
    }

    #[test]
    fn parse_args_rejects_conflicting_duplicate_and_malformed_flags() {
        let both = parse_args(&vec_args(&[
            "acp",
            "serve",
            "--profile",
            "dev",
            "--remote",
            "work",
        ]))
        .expect_err("combining profile and remote must fail");
        assert!(both.contains("--profile") && both.contains("--remote"));

        assert!(parse_args(&vec_args(&["acp"])).is_err());
        assert!(parse_args(&vec_args(&["acp", "serve", "--unknown"])).is_err());
        assert!(parse_args(&vec_args(&["acp", "serve", "--profile"])).is_err());
        assert!(parse_args(&vec_args(&["acp", "serve", "--profile", "   "])).is_err());
        assert!(
            parse_args(&vec_args(&[
                "acp",
                "serve",
                "--profile",
                "a",
                "--profile",
                "b"
            ]))
            .is_err()
        );
        assert!(parse_args(&vec_args(&["acp", "serve", "--remote", "BAD NAME"])).is_err());
    }

    #[test]
    fn remote_auth_message_names_login_command() {
        let not_signed_in = remote_auth_message(
            RemoteError::NotSignedIn {
                name: "work".into(),
            },
            "work",
        );
        assert!(not_signed_in.contains("talaria remote login work"));

        let expired = remote_auth_message(
            RemoteError::Refresh(hermes_client::remote::RefreshError::SessionExpired {
                endpoint: "https://gateway.example.com".into(),
            }),
            "work",
        );
        assert!(expired.contains("talaria remote login work"));
    }
}
