//! Remote command parsing and interactive sign-in.
use clap::{Parser, Subcommand};
use hermes_client::remote::{RemoteConfig, RemoteError, RemoteName};
use std::path::Path;
pub use talaria_app::remote_store::{
    PairingSlot, RemoteCheckReport, Remotes, SignedOut, check_remote_readonly,
    commit_paired_remote, logout_remote, remove_remote, save_default_profile, talaria_home,
    validate_remote_url, visible,
};
use talaria_app::remote_store::{add_remote, expiry};

/// Run PKCE sign-in without mutating `remotes.toml` or `TokenStore`.
pub async fn sign_in_remote(
    cfg: &RemoteConfig,
    no_browser: bool,
    paste: bool,
) -> Result<hermes_client::remote::TokenSet, String> {
    let opts = hermes_client::remote::SignInOptions {
        no_browser,
        paste,
        cancel: tokio_util::sync::CancellationToken::new(),
    };
    hermes_client::remote::sign_in(cfg, opts)
        .await
        .map_err(|e| e.to_string().replace("<name>", cfg.name.as_str()))
}

#[derive(Parser)]
#[command(
    name = "talaria remote",
    about = "Save, sign in to and remove remote Hermes gateways"
)]
struct Arguments {
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Save a remote gateway under a name.
    Add {
        /// Name for the gateway: lowercase letters, digits and hyphens, at most 32 characters.
        name: String,
        /// The gateway's HTTPS address. A path prefix is kept.
        url: String,
        /// Sign-in provider to ask the gateway for.
        #[arg(long)]
        provider: Option<String>,
        /// Save the gateway without first checking that the address offers sign-in.
        #[arg(long)]
        no_check: bool,
    },
    /// List the saved gateways and their sign-in state, without a network request.
    List,
    /// Sign out of a saved gateway and forget it.
    Remove {
        /// A saved gateway's name.
        name: String,
    },
    /// Sign in to a saved gateway through a browser.
    Login {
        /// A saved gateway's name.
        name: String,
        /// Print the sign-in address instead of opening a browser.
        #[arg(long)]
        no_browser: bool,
        /// Read the address the browser was redirected to from this terminal, for a machine
        /// without a browser.
        #[arg(long)]
        paste: bool,
    },
    /// End the login on a saved gateway and delete its credentials here.
    Logout {
        /// A saved gateway's name.
        name: String,
    },
    /// Show a saved gateway's signed-in user, provider and sign-in expiry.
    Status {
        /// A saved gateway's name.
        name: String,
    },
}
/// What `talaria remote` takes.
pub fn command() -> clap::Command {
    <Arguments as clap::CommandFactory>::command()
}
impl Action {
    fn name(&self) -> Option<&str> {
        match self {
            Self::List => None,
            Self::Add { name, .. }
            | Self::Remove { name }
            | Self::Login { name, .. }
            | Self::Logout { name }
            | Self::Status { name } => Some(name),
        }
    }
}
fn auth_failure(error: RemoteError, name: &str) -> String {
    if let Some(reason) = error.needs_sign_in(name) {
        return format!("{reason}\nNext step: run talaria remote login {name}");
    }
    match error {
        RemoteError::Refresh(hermes_client::remote::RefreshError::ProviderUnreachable) => format!(
            "the sign-in provider for {name} is unreachable (HTTP 503).\nNext step: try again later"
        ),
        _ => format!("{error}\nNext step: check the remote gateway"),
    }
}
/// Say what was done here and, in the same line, what the gateway said.
fn report(done: &str, gateway: Option<&str>) {
    match gateway {
        Some(sentence) => println!("{done} {sentence}"),
        None => println!("{done}"),
    }
}
async fn execute(action: Action, home: &Path) -> Result<(), String> {
    match action {
        Action::Add {
            name,
            url,
            provider,
            no_check,
        } => {
            let config = RemoteConfig {
                name: RemoteName::parse(&name).map_err(|e| e.to_string())?,
                base_url: validate_remote_url(&url)?,
                provider,
            };
            if !no_check {
                hermes_client::remote::probe_status(&config.base_url)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            add_remote(home, config, None)?;
        }
        Action::List => {
            let remotes = Remotes::load(home)?;
            println!("NAME  URL  STATE  EXPIRES");
            for cfg in &remotes.entries {
                let (state, expires) = match remotes.signed_in_store(home, cfg) {
                    Ok(Some(store)) => match store.load().map_err(|e| e.to_string())? {
                        Some(tokens) => ("signed in", expiry(tokens.expires_at)),
                        None => ("signed out", "-".into()),
                    },
                    Ok(None) => ("signed out", "-".into()),
                    Err(_) => ("sign-in invalid", "-".into()),
                };
                println!(
                    "{}  {}  {state}  {expires}",
                    cfg.name.as_str(),
                    cfg.base_url.as_str().trim_end_matches('/')
                );
            }
        }
        Action::Remove { name } => {
            let outcome = remove_remote(home, &name)?;
            report(&format!("Removed {name}."), outcome.sentence());
        }
        Action::Logout { name } => match logout_remote(home, &name)? {
            SignedOut::NotSignedIn => println!("Not signed in to {name}."),
            outcome => report(&format!("Signed out of {name}."), outcome.sentence()),
        },
        Action::Login {
            name,
            no_browser,
            paste,
        } => {
            let remotes = Remotes::load(home)?;
            let cfg = remotes.get(&name)?;
            let tokens = sign_in_remote(&cfg, no_browser, paste).await?;
            let paired = remotes.commit_login(home, &name, &tokens, || false)?;
            println!("Signed in to {name} as {}", visible(&tokens.user_id));
            if let Some(sentence) = paired.previous.sentence_about_the_previous_one() {
                println!("{sentence}");
            }
        }
        Action::Status { name } => {
            let remotes = Remotes::load(home)?;
            let cfg = remotes.get(&name)?;
            let store = match remotes.signed_in_store(home, &cfg)? {
                Some(store) => store,
                None => {
                    return Err(auth_failure(
                        RemoteError::NotSignedIn { name: name.clone() },
                        &name,
                    ));
                }
            };
            let user = hermes_client::remote::native_auth::identity(&cfg, &store)
                .await
                .map_err(|e| auth_failure(e, &name))?;
            println!(
                "user: {}\nname: {}\nprovider: {}\nexpires: {}",
                visible(&user.user_id),
                visible(&user.display_name),
                visible(&user.provider),
                expiry(user.expires_at)
            );
        }
    }
    Ok(())
}
fn parse(args: &[String]) -> Result<Arguments, clap::Error> {
    Arguments::try_parse_from(
        std::iter::once("talaria remote".to_owned()).chain(args.iter().skip(1).cloned()),
    )
}

/// Prints the help a command line asks for and returns the exit code. `None` when the line
/// asks for anything else.
pub fn help(args: &[String]) -> Option<std::process::ExitCode> {
    crate::args::is_help(&parse(args)).then(|| run(args).into())
}

pub fn run(args: &[String]) -> u8 {
    let parsed = match parse(args) {
        Ok(a) => a,
        Err(e) => {
            let code = if e.use_stderr() { 2 } else { 0 };
            let _ = e.print();
            return code;
        }
    };
    if let Some(name) = parsed.command.name()
        && let Err(e) = RemoteName::parse(name)
    {
        eprintln!("talaria: {e}");
        return 2;
    }
    if let Action::Add { url, .. } = &parsed.command {
        let parsed_url = match url::Url::parse(url) {
            Ok(url) => url,
            Err(_) => {
                eprintln!("talaria: invalid remote URL");
                return 2;
            }
        };
        if let Err(e) = hermes_client::remote::validate_base(&parsed_url) {
            let code = if matches!(e, RemoteError::Insecure { .. }) {
                1
            } else {
                2
            };
            eprintln!("talaria: {e}");
            return code;
        }
    }
    crate::args::start_flight("remote");
    let result = talaria_home().and_then(|home| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|_| "could not start the runtime".into())
            .and_then(|rt| rt.block_on(execute(parsed.command, &home)))
    });
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("talaria: {e}");
            1
        }
    }
}
/// Use only a saved sign-in for scripted commands. The dial refreshes it under the token
/// store lock and mints the same single-use ticket as an interactive attachment.
pub(crate) async fn open_headless(
    cli: &crate::args::Cli,
    launch: &talaria_app::launch::Launch,
    recorder: Option<hermes_client::Recorder>,
) -> Result<talaria_app::connection::OpenConnection, talaria_app::failure::LaunchFailure> {
    use talaria_app::connection::ConnectionService;
    use talaria_app::failure::LaunchFailure;
    let Some(name) = cli.remote.as_deref() else {
        return ConnectionService::open(launch, &hermes_client::default_home(), recorder).await;
    };
    let unavailable = |_| LaunchFailure {
        what: "could not load the selected remote gateway.".into(),
        next_step: "Check talaria remote list.".into(),
        exit_code: 4,
    };
    let home = talaria_home().map_err(unavailable)?;
    let remotes = Remotes::load(&home).map_err(unavailable)?;
    let cfg = remotes.get(name).map_err(unavailable)?;
    let login = || LaunchFailure {
        what: format!("not signed in to {name}."),
        next_step: format!("talaria remote login {name}"),
        exit_code: 4,
    };
    let store = remotes
        .signed_in_store(&home, &cfg)
        .map_err(|_| login())?
        .ok_or_else(login)?;
    hermes_client::remote::native_auth::ensure_signed_in(&cfg, &store)
        .await
        .map_err(|error| match error.needs_sign_in(name) {
            Some(what) => LaunchFailure { what, ..login() },
            None => LaunchFailure {
                what: format!("could not check the sign-in for {name}: {error}."),
                next_step: "Try again later.".into(),
                exit_code: 4,
            },
        })?;
    let global = crate::run::user_config().config.hermes.default_profile;
    let mut launch = launch.clone();
    launch.profile = cli
        .startup_profile(remotes.default_profile(name), global.as_deref())
        .to_owned();
    let mut dial = hermes_client::remote::RemoteDial::new(cfg, store, launch.profile.clone());
    if let Some(recorder) = recorder {
        dial = dial.with_recorder(recorder);
    }
    let connection = ConnectionService::open_with_dial(&launch, dial).await?;
    Ok(connection.with_remote(talaria_app::launch::RemoteTarget {
        remote_arg: Some(name.to_owned()),
        cwd: cli.cwd.clone(),
    }))
}

pub fn attach(mut cli: crate::args::Cli) -> std::process::ExitCode {
    let name = cli.remote.as_deref().unwrap_or_default();
    if let Err(e) = RemoteName::parse(name) {
        eprintln!("talaria: {e}");
        return std::process::ExitCode::from(2);
    }
    let hivecode = cli.hivecode;
    let name = name.to_owned();
    // A folder on the gateway's machine; the launch itself keeps this machine's folder.
    let cwd = cli.cwd.take();
    let mut launch = match cli.clone().into_launch() {
        Ok(launch) => launch,
        Err(error) => {
            let failure = talaria_app::failure::LaunchFailure::from(error);
            eprint!("{}", failure.render());
            return std::process::ExitCode::from(failure.exit_code);
        }
    };
    crate::startup_config::remember_interactive();
    crate::args::start_flight("attach");
    let loaded = talaria_home().and_then(|home| {
        let remotes = Remotes::load(&home)?;
        for notice in &remotes.notices {
            eprintln!("talaria: {notice}");
        }
        let cfg = remotes.get(&name)?;
        let remote_default = remotes.default_profile(&name).map(str::to_owned);
        let store = match remotes.signed_in_store(&home, &cfg)? {
            Some(store) if store.load().map_err(|e| e.to_string())?.is_some() => store,
            _ => {
                return Err(auth_failure(
                    RemoteError::NotSignedIn { name: name.clone() },
                    &name,
                ));
            }
        };
        Ok((cfg, store, remote_default))
    });
    let (cfg, store, remote_default) = match loaded {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("talaria: {e}");
            return std::process::ExitCode::from(1);
        }
    };
    let checked = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|_| "could not start the runtime".to_owned())
        .and_then(|runtime| {
            runtime
                .block_on(hermes_client::remote::native_auth::ensure_signed_in(
                    &cfg, &store,
                ))
                .map_err(|error| auth_failure(error, cfg.name.as_str()))
        });
    if let Err(error) = checked {
        eprintln!("talaria: {error}");
        return std::process::ExitCode::from(1);
    }
    let global = crate::run::user_config().config.hermes.default_profile;
    launch.profile = cli
        .startup_profile(remote_default.as_deref(), global.as_deref())
        .to_owned();
    crate::run::run_remote(
        launch,
        hivecode,
        cwd,
        cfg,
        store,
        remote_default,
        cli.profile.is_none(),
    )
}
