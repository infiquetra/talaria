use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use talaria_cli::setup_cmd::{SetupOutcome, TargetResolution};
use talaria_cli::startup_config;

mod bench_replay;

fn main() -> ExitCode {
    let started = std::time::Instant::now();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let mut options = true;
    let mut capture = true;
    args.retain(|arg| {
        if arg == "--" {
            options = false;
        }
        if options
            && matches!(
                arg.as_str(),
                "--help" | "-h" | "--version" | "-V" | "--bench-replay" | "--no-flight"
            )
        {
            capture = false;
            return arg != "--no-flight";
        }
        true
    });
    // A command group runs only by the name the command table gives it.
    let group = talaria_cli::args::command_group(&args);
    // Completions and the manual page come from the command table alone: no settings file,
    // no recording and no gateway.
    if group == Some("completions") {
        return ExitCode::from(talaria_cli::completions_cmd::run(&args));
    }
    if group == Some("update") {
        return ExitCode::from(talaria_cli::update_cmd::run(&args[1..]));
    }
    startup_config::load_and_install(home.as_deref());
    if group == Some("flight") {
        return talaria_cli::flight::run(&args);
    }
    if group == Some("config") {
        return ExitCode::from(talaria_cli::config_cmd::run(&args[1..], home.as_deref()));
    }
    if group == Some("setup") {
        return ExitCode::from(talaria_cli::setup_cmd::run(&args));
    }
    talaria_cli::args::enable_flight_capture(capture);
    let exit = dispatch(
        args,
        group,
        started,
        startup_config::hermes(home.as_deref()),
    );
    talaria_cli::args::finish_flight(exit);
    exit
}

fn apply_hermes(hermes: &talaria_app::config::HermesConfig) {
    hermes_client::discovery::configure_hermes(hermes_client::discovery::ConfiguredHermes {
        binary: hermes.binary.clone(),
        home: hermes.home.clone(),
    });
}

fn dispatch(
    args: Vec<String>,
    group: Option<&'static str>,
    started: std::time::Instant,
    hermes: talaria_app::config::HermesConfig,
) -> ExitCode {
    if group == Some("remote") {
        return ExitCode::from(talaria_cli::remote::run(&args));
    }
    if group == Some("acp") {
        return ExitCode::from(talaria_cli::acp_cmd::run(&args));
    }
    if args.iter().any(|arg| arg == "--bench-replay") {
        match bench_replay::parse_args(&args) {
            Ok(Some(parsed)) => return bench_replay::run(parsed),
            Ok(None) => {}
            Err(error) => {
                eprintln!("talaria: {error}");
                return ExitCode::from(2);
            }
        }
    }
    if group == Some("workflow") {
        if !talaria_cli::setup_cmd::has_explicit_local_override(&args)
            && let Some(remote_name) = hermes.default_remote.as_deref()
        {
            eprintln!(
                "talaria: [hermes] default_remote is set to \"{remote_name}\", and workflow commands require a local Hermes gateway.\nNext step: pass --profile <name> or set HERMES_HOME to use a local gateway, or change default_remote with talaria setup."
            );
            return ExitCode::from(2);
        }
        apply_hermes(&hermes);
        return ExitCode::from(talaria_cli::workflow::entry(&args));
    }
    if group == Some("doctor") {
        apply_hermes(&hermes);
        return ExitCode::from(talaria_cli::doctor_cmd::run(&args));
    }
    if group == Some("capabilities") {
        if talaria_cli::capabilities_cmd::asks_for_help(&args) {
            print!("{}", talaria_cli::capabilities_cmd::help());
            return ExitCode::SUCCESS;
        }
        let parsed = match talaria_cli::capabilities_cmd::parse(&args) {
            Ok(parsed) => parsed,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(2);
            }
        };
        apply_hermes(&hermes);
        talaria_cli::args::start_flight("capabilities");
        return match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime.block_on(talaria_cli::capabilities_cmd::run(parsed)),
            Err(_) => {
                eprintln!("talaria capabilities: could not start the runtime");
                ExitCode::from(1)
            }
        };
    }
    if group == Some("usage") {
        apply_hermes(&hermes);
        return ExitCode::from(talaria_cli::usage_cmd::run(&args));
    }
    if group == Some("configure") {
        apply_hermes(&hermes);
        return talaria_cli::configure_cmd::run(&args);
    }
    if group == Some("attach") {
        apply_hermes(&hermes);
        return talaria_cli::attach_cmd::run(&args);
    }
    if group == Some("profiles") {
        apply_hermes(&hermes);
        return talaria_cli::profiles_cmd::run(&args);
    }
    if group == Some("herdr") {
        return ExitCode::from(talaria_cli::herdr_cmd::run(&args));
    }
    if group == Some("fleet") {
        apply_hermes(&hermes);
        return ExitCode::from(talaria_cli::fleet_cmd::run(&args));
    }
    let explicit_local = talaria_cli::setup_cmd::has_explicit_local_override(&args);
    match talaria_cli::args::Cli::try_parse_from(std::iter::once("talaria".to_string()).chain(args))
    {
        Ok(mut cli) => {
            if cli.remote.is_some() {
                // An interactive worktree launch is refused by name; with `--bg` or `-p` the
                // remote launch's own refusal of print and background commands answers.
                if cli.worktree && !cli.bg && !cli.print {
                    eprint!(
                        "talaria: {}\nNext step: Run talaria --help.\n",
                        talaria_cli::args::WORKTREE_WITH_REMOTE
                    );
                    return ExitCode::from(2);
                }
                return talaria_cli::remote::attach(cli);
            }
            if let Err(error) = talaria_cli::args::validate_print_options(&cli) {
                eprint!("talaria: {}\nNext step: {}\n", error.what, error.next_step);
                return ExitCode::from(2);
            }
            if cli.print
                && cli.input_format.as_deref() == Some("stream-json")
                && std::io::stdin().is_terminal()
            {
                eprint!(
                    "talaria: --input-format stream-json reads standard input, which is a terminal.\nNext step: pipe JSON lines into talaria, or use --input-format text.\n"
                );
                return ExitCode::from(2);
            }
            // `--cwd` waits for the target: a remote launch takes it, a local one refuses it.
            let mut checked = cli.clone();
            checked.cwd = None;
            let validated_launch = match checked.into_launch() {
                Ok(launch) => launch,
                Err(error) => {
                    let failure = talaria_app::failure::LaunchFailure::from(error);
                    eprint!("{}", failure.render());
                    return ExitCode::from(failure.exit_code);
                }
            };
            let interactive_mode = !cli.print && !cli.bg && !cli.worktree && cli.name.is_none();
            let interactive_tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
            let target = if interactive_mode
                && interactive_tty
                && cli.no_ensure
                && (explicit_local || hermes.default_remote.is_none())
                && talaria_cli::setup_cmd::has_gateway_entry(&hermes)
            {
                // Interactive `--no-ensure` draws Frame 1 before contacting the gateway via
                // `discover_with(..., EnsurePolicy::Never)` in the live session loop.
                TargetResolution::Local
            } else {
                talaria_cli::setup_cmd::resolve_startup_target(&hermes, explicit_local)
            };
            match target {
                TargetResolution::Remote(remote_name) => {
                    if cli.print || cli.bg || cli.worktree || cli.name.is_some() {
                        eprintln!(
                            "talaria: [hermes] default_remote is set to \"{remote_name}\", and print, background and worktree commands require a local Hermes gateway.\nNext step: pass --profile <name> or set HERMES_HOME to use a local gateway, or change default_remote with talaria setup."
                        );
                        return ExitCode::from(2);
                    }
                    cli.remote = Some(remote_name);
                    return talaria_cli::remote::attach(cli);
                }
                TargetResolution::Local => {
                    apply_hermes(&hermes);
                }
                TargetResolution::Missing { reason } => {
                    if interactive_mode {
                        if !validated_launch.folder.is_dir() {
                            let failure = talaria_app::failure::folder_unreadable();
                            eprint!("{}", failure.render());
                            return ExitCode::from(failure.exit_code);
                        }
                        if let Some(record) = validated_launch.record.as_deref()
                            && let Err(failure) = talaria_app::app::check_record_path(record)
                        {
                            eprint!("{}", failure.render());
                            return ExitCode::from(failure.exit_code);
                        }
                    }
                    let managed_seat = std::env::var_os("HC_TERMINAL_ID").is_some();
                    let bare_launch = interactive_mode
                        && !cli.no_ensure
                        && !cli.continue_session
                        && cli.resume.is_none()
                        && cli.prompt.is_none();
                    if interactive_mode
                        && !interactive_tty
                        && talaria_cli::setup_cmd::has_explicit_existing_hermes_home_clean()
                    {
                        apply_hermes(&hermes);
                    } else if bare_launch && interactive_tty && !managed_seat {
                        match talaria_cli::setup_cmd::run_auto_entry(&cli.profile) {
                            SetupOutcome::LocalReady { binary, home } => {
                                hermes_client::discovery::configure_hermes(
                                    hermes_client::discovery::ConfiguredHermes { binary, home },
                                );
                            }
                            SetupOutcome::RemoteReady { name } => {
                                cli.remote = Some(name);
                                return talaria_cli::remote::attach(cli);
                            }
                            SetupOutcome::Done => return ExitCode::SUCCESS,
                            SetupOutcome::Aborted(code) => return ExitCode::from(code),
                        }
                    } else {
                        return ExitCode::from(talaria_cli::setup_cmd::emit_missing_target_error(
                            &cli, started, &reason,
                        ));
                    }
                }
            }
            if cli.bg {
                return ExitCode::from(talaria_cli::bg::run_bg(&cli, started));
            }
            if cli.print {
                return ExitCode::from(talaria_cli::print::run_print(&cli, started));
            }
            // The options check above leaves `--worktree` without `--bg` or `-p` as an
            // interactive launch, and `--name` only beside `--worktree`.
            if cli.worktree {
                return talaria_cli::bg::run_in_worktree(cli);
            }
            let hivecode = cli.hivecode;
            match cli.into_launch() {
                Ok(launch) => {
                    talaria_cli::args::start_flight("talaria");
                    talaria_cli::run::run_with_hivecode(launch, hivecode)
                }
                Err(error) => {
                    let failure = talaria_app::failure::LaunchFailure::from(error);
                    eprint!("{}", failure.render());
                    ExitCode::from(failure.exit_code)
                }
            }
        }
        Err(error) => ExitCode::from(talaria_cli::args::write_usage(&error)),
    }
}
