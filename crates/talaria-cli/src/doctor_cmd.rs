//! Read-only diagnostics and the explicitly confirmed gateway restart command.

use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::time::Instant;

use clap::Parser;
use talaria_app::doctor::DoctorService;
use talaria_core::doctor::{
    PROBE_INTERVAL, RestartInput, RestartOutcome, RestartState, ask_input, confirmation_lines,
    diagnose, exit_code, outcome_fix, outcome_text, render_json, render_text, restart_update,
};

/// Options for the diagnostics command, separate from interactive launch options.
#[derive(Clone, Debug, Default, Parser)]
#[command(
    name = "talaria doctor",
    about = "Check the link to the Hermes gateway"
)]
pub struct DoctorArgs {
    /// Hermes profile to check (default: default).
    #[arg(long, value_name = "NAME", value_parser = crate::args::required_text)]
    pub profile: Option<String>,
    /// Check this saved remote gateway instead of local Hermes.
    #[arg(long, value_name = "NAME", value_parser = crate::args::required_text)]
    pub remote: Option<String>,
    /// Print the report as one JSON object on one line (docs/formats/doctor-v1.md).
    #[arg(long)]
    pub json: bool,
    /// Restart the gateway, after asking for confirmation.
    #[arg(long)]
    pub restart: bool,
    /// Confirm the restart without asking; for scripts.
    #[arg(long, requires = "restart")]
    pub yes: bool,
}

/// Parse the command arguments, including their leading `doctor` word.
pub fn parse(args: &[String]) -> Result<DoctorArgs, clap::Error> {
    DoctorArgs::try_parse_from(
        std::iter::once("talaria doctor".to_owned()).chain(args.iter().skip(1).cloned()),
    )
}

/// Dispatch before the interactive terminal check.
/// Prints the help a command line asks for and returns the exit code. `None` when the line
/// asks for anything else.
pub fn help(args: &[String]) -> Option<std::process::ExitCode> {
    crate::args::is_help(&parse(args)).then(|| run(args).into())
}

pub fn run(args: &[String]) -> u8 {
    let args = match parse(args) {
        Ok(args) => args,
        Err(error) => {
            if error.kind() == clap::error::ErrorKind::DisplayHelp {
                print!("{error}");
                return 0;
            }
            eprintln!("talaria doctor: invalid arguments. Run talaria doctor --help.");
            return 2;
        }
    };
    crate::args::start_flight("doctor");
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => {
            eprintln!("talaria doctor: the async runtime could not start.");
            return 1;
        }
    };
    u8::try_from(runtime.block_on(run_doctor(args))).unwrap_or(1)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DoctorTarget {
    Local,
    Remote(String),
}

/// Resolve the target without reading the environment or contacting a gateway.
pub fn doctor_target(
    args: &DoctorArgs,
    env_home: Option<&str>,
    hermes: &talaria_app::config::HermesConfig,
) -> DoctorTarget {
    if let Some(remote) = &args.remote {
        DoctorTarget::Remote(remote.clone())
    } else if args.profile.is_some() || env_home.is_some_and(|s| !s.trim().is_empty()) {
        DoctorTarget::Local
    } else if let Some(remote) = &hermes.default_remote {
        DoctorTarget::Remote(remote.clone())
    } else {
        DoctorTarget::Local
    }
}

/// Gather local diagnostics without starting a recorder or running the remote or restart flows.
/// An offline gateway is a finding in the report, alongside the local checks.
pub(crate) async fn local_doctor_report(home: &Path, profile: &str) -> serde_json::Value {
    let facts = DoctorService::new(home.to_owned()).gather(profile).await;
    let text = render_json(&diagnose(&facts), None, &facts.pin, &facts.talaria_version);
    // render_json serializes a serde_json::Value and adds one trailing newline.
    serde_json::from_str(&text).expect("the doctor renderer always produces JSON")
}

/// Print the diagnostics and optionally drive the confirmed restart state machine.
pub async fn run_doctor(args: DoctorArgs) -> i32 {
    if args.yes && !args.restart {
        eprintln!("talaria doctor: invalid arguments. Run talaria doctor --help.");
        return 2;
    }
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let hermes = crate::startup_config::hermes(home.as_deref());
    let env_home = std::env::var("HERMES_HOME").ok();
    if let DoctorTarget::Remote(name) = doctor_target(&args, env_home.as_deref(), &hermes) {
        return run_remote_doctor(&name, &args).await;
    }
    let profile = args.profile.as_deref().unwrap_or("default").trim();
    if profile.is_empty() {
        eprintln!("talaria doctor: invalid arguments. Run talaria doctor --help.");
        return 2;
    }
    let home = hermes_client::default_home();
    if args.json && !args.restart {
        let report = local_doctor_report(&home, profile).await;
        println!("{report}");
        return i32::from(report["overall"] == "fail");
    }
    let service = DoctorService::new(home);
    let mut facts = service.gather(profile).await;
    let mut report = diagnose(&facts);
    if !args.json {
        print!("{}", render_text(&report));
    }
    let mut outcome = None;
    if args.restart {
        let result = if !args.yes && (!io::stdin().is_terminal() || !io::stderr().is_terminal()) {
            RestartOutcome::NeedsConfirmation
        } else {
            confirmed_restart(&service, &facts, profile, args.yes).await
        };
        if !args.json {
            println!("Restart: {}", outcome_text(&result));
            if let Some(fix) = outcome_fix(&result) {
                println!("Fix: {fix}");
            }
        }
        if matches!(result, RestartOutcome::Restarted { .. }) {
            facts = service.gather(profile).await;
            report = diagnose(&facts);
            if !args.json {
                let text = render_text(&report);
                let (header, rows) = text.split_once('\n').unwrap_or((&text, ""));
                println!("{header}, after the restart");
                print!("{rows}");
            }
        }
        outcome = Some(result);
    }
    if args.json {
        let text = render_json(
            &report,
            outcome.as_ref(),
            &facts.pin,
            &facts.talaria_version,
        );
        print!("{text}");
        if !text.ends_with('\n') {
            println!();
        }
    }
    exit_code(&report, outcome.as_ref())
}

async fn confirmed_restart(
    service: &DoctorService,
    facts: &talaria_core::doctor::DoctorFacts,
    profile: &str,
    scripted: bool,
) -> RestartOutcome {
    let (mut state, _) = restart_update(RestartState::Idle, ask_input(facts));
    if matches!(state, RestartState::Asking { .. }) {
        (state, _) = restart_update(state, RestartInput::ActiveWork(service.active_work().await));
    }
    if let RestartState::Confirming { profiles, work, .. } = &state {
        for line in confirmation_lines(profiles, work.as_ref()) {
            eprintln!("{line}");
        }
        let accepted = if scripted {
            true
        } else {
            eprint!("Type yes to restart: ");
            let _ = io::stderr().flush();
            let mut answer = String::new();
            io::stdin().read_line(&mut answer).is_ok() && answer.trim().eq_ignore_ascii_case("yes")
        };
        let input = if accepted {
            RestartInput::Confirm
        } else {
            RestartInput::Cancel
        };
        (state, _) = restart_update(state, input);
    }
    if let RestartState::Requesting { old_instance } = &state {
        let posted = service.post_restart(old_instance, profile).await;
        let answered_at = Instant::now();
        (state, _) = restart_update(state, RestartInput::Posted(posted));
        while matches!(state, RestartState::Waiting { .. }) {
            tokio::time::sleep(PROBE_INTERVAL).await;
            let probe = service.probe().await;
            (state, _) = restart_update(state, RestartInput::Tick(answered_at.elapsed()));
            (state, _) = restart_update(state, RestartInput::Probe(probe));
        }
    }
    match state {
        RestartState::Done(outcome) => outcome,
        _ => RestartOutcome::Refused {
            http_status: None,
            detail: "the restart could not be confirmed".into(),
        },
    }
}

async fn run_remote_doctor(remote_name: &str, args: &DoctorArgs) -> i32 {
    if args.restart {
        eprintln!("talaria doctor: --restart is not supported for a remote gateway.");
        return 2;
    }
    let home = match crate::remote::talaria_home() {
        Ok(home) => home,
        Err(err) => {
            eprintln!("talaria doctor: {err}");
            return 1;
        }
    };
    let report = crate::remote::check_remote_readonly(&home, remote_name).await;
    if args.json {
        let payload = serde_json::json!({
            "mode": "remote",
            "remote": report.name,
            "url": report.url,
            "ok": report.ok,
            "status": report.status,
            "token_state": report.token_state,
            "gateway_status": report.gateway_status,
            "provider": report.provider,
            "expires": report.expires,
            "next_step": report.next_step,
        });
        println!("{payload}");
    } else {
        match &report.url {
            Some(url) => println!("Remote gateway: {} ({url})", report.name),
            None => println!("Remote gateway: {}", report.name),
        }
        println!("Status: {}", report.status);
        println!("Credentials: {}", report.token_state);
        if let Some(gateway_status) = &report.gateway_status {
            println!("Gateway: {gateway_status}");
        }
        if let Some(provider) = &report.provider {
            println!("Provider: {provider}");
        }
        if let Some(expires) = &report.expires {
            println!("Expires: {expires}");
        }
        if let Some(next) = &report.next_step {
            println!("Next step: {next}");
        }
    }
    if report.ok { 0 } else { 1 }
}
