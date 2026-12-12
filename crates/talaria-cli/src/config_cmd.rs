//! Read-only validation of Talaria's settings before flight capture starts.

use std::path::Path;

use serde_json::{Value, json};
use talaria_app::config::{FileProblem, LoadedConfig, SettingsSource};

use crate::startup_config;

const USAGE: &str = "Usage: talaria config check [--json]";

pub fn run(args: &[String], home: Option<&Path>) -> u8 {
    let json = match args {
        [cmd] if cmd == "check" => false,
        [cmd, flag] if cmd == "check" && flag == "--json" => true,
        [flag] | [_, flag]
            if matches!(flag.as_str(), "-h" | "--help")
                && (args.len() == 1 || args[0] == "check") =>
        {
            println!(
                "Check Talaria's local settings without writing files or contacting Hermes.\nUse talaria configure to propose Hermes gateway changes.\n\n{USAGE}\n\n  --json  Print one JSON object\n  -h, --help  Show this help"
            );
            return 0;
        }
        _ => {
            eprintln!("{USAGE}");
            return 2;
        }
    };

    let loaded = startup_config::get_or_load(home);
    let (status, exit, problem) = classify(&loaded);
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
            "notices": loaded.notices,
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
        for notice in &loaded.notices {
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

fn classify(loaded: &LoadedConfig) -> (&'static str, u8, Value) {
    match &loaded.state.problem {
        Some(FileProblem::Unreadable) => ("unreadable", 2, json!({"kind": "unreadable"})),
        Some(FileProblem::Syntax { line, column }) => (
            "syntax_error",
            2,
            json!({"kind": "syntax", "line": line, "column": column}),
        ),
        Some(FileProblem::InvalidPrivacyValue { .. }) => {
            ("notices", 1, json!({"kind": "invalid_privacy_value"}))
        }
        None if loaded.state.source == SettingsSource::Missing => ("missing", 0, Value::Null),
        None if !loaded.notices.is_empty() => ("notices", 1, Value::Null),
        None => ("clean", 0, Value::Null),
    }
}
