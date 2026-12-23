//! Read-only validation of Talaria's settings before flight capture starts.

use std::path::Path;

use clap::{Arg, ArgAction, ColorChoice, Command};
use serde_json::{Value, json};
use talaria_app::config::{FileProblem, LoadState, SettingsSource};
use talaria_tui::keys::KeyMap;

use crate::startup_config;

const USAGE: &str = "Usage: talaria config check [--json]";

/// What `talaria config` takes, as help, the shell completions and the manual page show it.
/// [`run`] reads the command line and keeps its own usage message.
pub fn command() -> Command {
    const SEE_ALSO: &str = "Use talaria configure to propose Hermes gateway changes.";
    Command::new("talaria config")
        .about("Check local Talaria settings: talaria config check [--json]")
        .after_help(SEE_ALSO)
        .color(ColorChoice::Never)
        .disable_help_subcommand(true)
        .subcommand_required(true)
        .subcommand(
            Command::new("check")
                .about("Check Talaria's local settings without writing files or contacting Hermes")
                .after_help(SEE_ALSO)
                .arg(
                    Arg::new("json")
                        .long("json")
                        .action(ArgAction::SetTrue)
                        .help("Print one JSON object in the talaria.config_check.v1 format"),
                ),
        )
}

/// What a command line after the `config` word asks for.
enum Request {
    Check { json: bool },
    Help { of_check: bool },
}

fn parse(args: &[String]) -> Option<Request> {
    match args {
        [flag] if matches!(flag.as_str(), "-h" | "--help") => {
            Some(Request::Help { of_check: false })
        }
        [cmd, flags @ ..] if cmd == "check" => {
            let mut json = false;
            for flag in flags {
                match flag.as_str() {
                    "-h" | "--help" => return Some(Request::Help { of_check: true }),
                    "--json" if !json => json = true,
                    _ => return None,
                }
            }
            Some(Request::Check { json })
        }
        _ => None,
    }
}

/// The usage error `talaria config` answers the words after `config` with, if it refuses them.
pub fn usage_error(args: &[String]) -> Option<String> {
    parse(args).is_none().then(|| USAGE.to_owned())
}

/// Prints the help a command line asks for and returns the exit code. `None` when the line
/// asks for anything else. `args` begins with the word `config`.
pub fn help(args: &[String]) -> Option<std::process::ExitCode> {
    let words = args.get(1..).unwrap_or_default();
    // Help returns before the settings are looked for, so it needs no home folder.
    matches!(parse(words), Some(Request::Help { .. })).then(|| run(words, None).into())
}

pub fn run(args: &[String], home: Option<&Path>) -> u8 {
    let json = match parse(args) {
        Some(Request::Check { json }) => json,
        Some(Request::Help { of_check }) => {
            let path: &[&str] = if of_check { &["check"] } else { &[] };
            print!("{}", crate::args::rendered_help(command(), path));
            return 0;
        }
        None => {
            eprintln!("{USAGE}");
            return 2;
        }
    };

    let loaded = startup_config::get_or_load(home);
    // The application crate keeps `[keys]` as text, because only the key map knows the actions.
    let mut notices = loaded.notices.clone();
    notices.extend(KeyMap::check_entries(&loaded.config.keys));
    let (status, exit, problem) = classify(&loaded.state, &notices);
    let source = match loaded.state.source {
        SettingsSource::Missing => "missing",
        SettingsSource::File => "file",
        SettingsSource::LastGood { .. } => "last_good",
        SettingsSource::Defaults => "defaults",
    };
    let (present, usable, age_seconds) = startup_config::backup_status(home);
    let mode = loaded.config.flight.mode;
    let save = loaded.config.history.save;
    if json {
        let report = json!({
            "format": "talaria.config_check.v1",
            "status": status,
            "exit": exit,
            "notices": notices,
            "problem": problem,
            "last_good": { "present": present, "usable": usable, "age_seconds": age_seconds },
            "effective": {
                "source": source,
                "flight_mode": mode,
                "history_save": save,
                "fail_safe": loaded.state.fail_safe,
            },
        });
        println!("{report}");
    } else {
        println!("Talaria settings: {status}");
        for notice in &notices {
            println!("{}", crate::terminal_text(notice));
        }
        let backup = if usable {
            "usable"
        } else if present {
            "unusable"
        } else {
            "missing"
        };
        let age = age_seconds
            .map(|s| format!(" ({s} seconds old)"))
            .unwrap_or_default();
        println!("Last-good backup: {backup}{age}");
        println!(
            "Effective settings ({source}): flight.mode = {}, history.save = {save}",
            json!(mode)
        );
    }
    exit
}

fn classify(state: &LoadState, notices: &[String]) -> (&'static str, u8, Value) {
    match &state.problem {
        Some(FileProblem::Unreadable) => ("unreadable", 2, json!({"kind": "unreadable"})),
        Some(FileProblem::Syntax { line, column }) => (
            "syntax_error",
            2,
            json!({"kind": "syntax", "line": line, "column": column}),
        ),
        Some(FileProblem::InvalidPrivacyValue { .. }) => {
            ("notices", 1, json!({"kind": "invalid_privacy_value"}))
        }
        None if state.source == SettingsSource::Missing => ("missing", 0, Value::Null),
        None if !notices.is_empty() => ("notices", 1, Value::Null),
        None => ("clean", 0, Value::Null),
    }
}
