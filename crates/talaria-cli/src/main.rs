use std::process::ExitCode;

use clap::Parser;

mod bench_replay;

fn main() -> ExitCode {
    let started = std::time::Instant::now();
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
    if args.first().is_some_and(|arg| arg == "flight") {
        return talaria_cli::flight::run(&args);
    }
    talaria_cli::args::enable_flight_capture(capture);
    let exit = dispatch(args, started);
    talaria_cli::args::finish_flight(exit);
    exit
}

fn dispatch(args: Vec<String>, started: std::time::Instant) -> ExitCode {
    if args.first().is_some_and(|arg| arg == "remote") {
        return ExitCode::from(talaria_cli::remote::run(&args));
    }
    if args.first().is_some_and(|arg| arg == "acp") {
        return ExitCode::from(talaria_cli::acp_cmd::run(&args));
    }
    if talaria_cli::args::is_workflow_command(&args) {
        return ExitCode::from(talaria_cli::workflow::entry(&args));
    }
    if talaria_cli::args::is_doctor_command(&args) {
        return ExitCode::from(talaria_cli::doctor_cmd::run(&args));
    }
    if args.first().is_some_and(|arg| arg == "capabilities") {
        let parsed = match talaria_cli::capabilities_cmd::parse(&args) {
            Ok(parsed) => parsed,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(2);
            }
        };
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
    if talaria_cli::configure_cmd::is_command(&args) {
        return talaria_cli::configure_cmd::run(&args);
    }
    if talaria_cli::args::is_attach_command(&args) {
        return talaria_cli::attach_cmd::run(&args);
    }
    if talaria_cli::args::is_profiles_command(&args) {
        return talaria_cli::profiles_cmd::run(&args);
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
    if args.first().is_some_and(|arg| arg == "herdr") {
        return ExitCode::from(talaria_cli::herdr_cmd::run(&args));
    }
    if talaria_cli::args::is_fleet_command(&args) {
        return ExitCode::from(talaria_cli::fleet_cmd::run(&args));
    }
    match talaria_cli::args::Cli::try_parse_from(std::iter::once("talaria".to_string()).chain(args))
    {
        Ok(cli) => {
            if cli.remote.is_some() {
                return talaria_cli::remote::attach(cli);
            }
            if cli.bg || cli.worktree || cli.name.is_some() {
                return ExitCode::from(talaria_cli::bg::run_bg(&cli, started));
            }
            if let Err(error) = talaria_cli::args::validate_print_options(&cli) {
                eprint!("talaria: {}\nNext step: {}\n", error.what, error.next_step);
                return ExitCode::from(2);
            }
            if cli.print {
                return ExitCode::from(talaria_cli::print::run_print(&cli, started));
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
