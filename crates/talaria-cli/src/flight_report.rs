//! Build a local support report from a structural flight and the current diagnostics.

use super::{FlightCmdError, Recording, Select, output_path, recording, write_new};
use crate::{
    doctor_cmd::{DoctorArgs, DoctorTarget, doctor_target, local_doctor_report},
    flight_allowlist::TALARIA_SCRUB_ALLOWLIST,
};
use flate2::{Compression, GzBuilder, read::GzDecoder};
use flight_recorder::{FlightMode, redact::redact_text, scrub};
use hermes_client::discovery::{ConfiguredHermes, configure_hermes};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    env,
    io::{self, BufReader, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use talaria_app::config::{LoadedConfig, SettingsSource};
use talaria_core::{doctor::scrub_text, session::ErrorKind};

// Leave time for the doctor's own control and health probes to report their findings.
const DOCTOR_LIMIT: Duration = Duration::from_secs(30);
const SECTIONS: [&str; 6] = [
    "generated_by",
    "system",
    "terminal",
    "doctor",
    "config",
    "flight",
];

pub(super) fn run(
    out: &mut impl Write,
    root: &Path,
    select: Select,
    output: Option<PathBuf>,
    yes: bool,
    settings: &LoadedConfig,
) -> Result<ExitCode, FlightCmdError> {
    // Flight inspection returns before the main dispatcher installs the configured home.
    let hermes = &settings.config.hermes;
    let env_home = env::var("HERMES_HOME").ok();
    let home = match doctor_target(&DoctorArgs::default(), env_home.as_deref(), hermes) {
        DoctorTarget::Remote(_) => None,
        DoctorTarget::Local => {
            configure_hermes(ConfiguredHermes {
                home: hermes.home.clone(),
                binary: hermes.binary.clone(),
            });
            Some(hermes_client::default_home())
        }
    };
    let recording = recording(root, select)?;
    let path = output.unwrap_or_else(|| {
        PathBuf::from(format!("{}.report.json.gz", recording.manifest.flight_id))
    });
    let dest = output_path(root, &path)?;
    if dest.try_exists()? {
        return Err(FlightCmdError::msg("output file already exists"));
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let document = runtime.block_on(gather(recording, settings, home.as_deref(), DOCTOR_LIMIT))?;
    let bytes = compress(document)?;
    preview(out, &bytes)?;
    if !yes {
        write!(out, "Type yes to write this report: ")?;
        out.flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        if !answer.trim().eq_ignore_ascii_case("yes") {
            writeln!(out, "No report written.")?;
            return Ok(ExitCode::FAILURE);
        }
    }
    // The destination may have changed while the user was reading the preview.
    if output_path(root, &path)? != dest {
        return Err(FlightCmdError::msg(
            "output folder changed during confirmation",
        ));
    }
    write_new(&dest, |file| {
        rustix::fs::fchmod(&*file, rustix::fs::Mode::from_raw_mode(0o600))
            .map_err(io::Error::from)?;
        file.write_all(&bytes)?;
        Ok(())
    })?;
    writeln!(
        out,
        "Wrote {}",
        crate::terminal_text(&dest.to_string_lossy())
    )?;
    writeln!(
        out,
        "Attach it manually at https://github.com/infiquetra/talaria/issues/new"
    )?;
    Ok(ExitCode::SUCCESS)
}

pub(super) async fn gather(
    recording: Recording,
    settings: &LoadedConfig,
    home: Option<&Path>,
    bound: Duration,
) -> Result<Value, FlightCmdError> {
    let doctor = match home {
        Some(home) => match tokio::time::timeout(bound, local_doctor_report(home, "default")).await
        {
            Ok(report) => scrub_doctor(report),
            Err(_) => json!({"unavailable":"timeout"}),
        },
        None => json!({"unavailable":"remote_gateway"}),
    };
    let manifest = &recording.manifest;
    let metadata = manifest.mode == FlightMode::Metadata;
    let mut flight = json!({
        "id": manifest.flight_id,
        "mode": manifest.mode,
        "recorded_by": {
            "talaria_version": recording_version(&manifest.app_version),
            "build_commit": manifest.git_commit.as_deref().filter(|s| {
                (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
            }),
        }
    });
    let bundle = scrubbed_bundle(recording)?;
    let events = bundle["events"]
        .as_array()
        .ok_or_else(|| FlightCmdError::msg("missing scrubbed events"))?;
    let mut kinds = BTreeSet::new();
    let mut has_error = false;
    for event in events {
        let error = matches!(event["severity"].as_str(), Some("error" | "fatal"))
            || event["attrs"]["level"] == "error"
            || event["errors"]
                .as_array()
                .is_some_and(|errors| !errors.is_empty());
        has_error |= error;
        if error && event["event_name"] == "app.notice" {
            let kind = event["attrs"]["error_kind"].as_str().unwrap_or_default();
            kinds.insert(ErrorKind::from_wire(kind).as_str());
        }
    }
    let summary = match (metadata, has_error) {
        (true, false) => "This metadata-only recording contains no errors.",
        (true, true) => "This metadata-only recording contains errors.",
        (false, false) => "This recording contains no errors.",
        (false, true) => "This recording contains errors.",
    };
    let mut document = json!({
        "format": "talaria.flight-report.v1",
        "summary": summary,
        "generated_by": {
            "talaria_version": env!("CARGO_PKG_VERSION"),
            "build_commit": env!("TALARIA_BUILD_COMMIT"),
            "hermes_tested": hermes_contract::pinned::TAG,
        },
        "system": {"os": env::consts::OS, "arch": env::consts::ARCH},
        "terminal": terminal(),
        "doctor": doctor,
        "config": config(settings),
    });
    flight["error_kinds"] = json!(kinds);
    flight["bundle"] = bundle;
    document["flight"] = flight;
    for section in SECTIONS {
        document["sizes"][section] = json!(serde_json::to_vec(&document[section])?.len());
    }
    Ok(document)
}

// Use the same structural projection as bundle --scrub-content. The recorder exposes
// it only as a gzip writer. Decode it in memory so the report contains one JSON tree.
fn scrubbed_bundle(recording: Recording) -> Result<Value, FlightCmdError> {
    let mut bytes = Vec::new();
    scrub::write_bundle(
        &recording.dir,
        &recording.manifest,
        &recording.events,
        recording.truncated_tail,
        true,
        &TALARIA_SCRUB_ALLOWLIST,
        &mut bytes,
    )?;
    drop(recording);
    Ok(serde_json::from_reader(BufReader::new(GzDecoder::new(
        bytes.as_slice(),
    )))?)
}

fn recording_version(version: &str) -> &str {
    let mut parts = version.split('.');
    if (0..3).all(|_| parts.next().is_some_and(|part| part.parse::<u32>().is_ok()))
        && parts.next().is_none()
    {
        version
    } else {
        "unknown"
    }
}

fn scrub(text: &str) -> String {
    crate::terminal_text(&scrub_text(&redact_text(text), None))
}

fn terminal() -> Value {
    // Unlike size(), window_size() never falls back to spawning tput.
    let size = crossterm::terminal::window_size().ok();
    let program = env::var("TERM_PROGRAM").ok().map(|name| {
        if name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" ._-".contains(&b))
        {
            scrub(&name)
        } else {
            "<redacted>".into()
        }
    });
    json!({
        "program": program,
        "columns": size.as_ref().map(|s| s.columns),
        "rows": size.map(|s| s.rows),
    })
}

fn config(settings: &LoadedConfig) -> Value {
    let source = match settings.state.source {
        SettingsSource::File => "file",
        SettingsSource::LastGood { .. } => "last_good",
        SettingsSource::Missing => "missing",
        SettingsSource::Defaults => "defaults",
    };
    // Even a short, syntactically valid key or remote alias can identify a user.
    let notices: Vec<_> = settings
        .notices
        .iter()
        .map(|notice| {
            let text = if notice.starts_with("Ignoring ") {
                "Ignoring an invalid or unknown setting."
            } else if notice.starts_with("[keys]") {
                "Ignoring an invalid key binding."
            } else if notice.starts_with("[theme.profiles.") {
                "Ignoring an invalid profile theme setting."
            } else {
                notice
                    .split(" The backup selects remote gateway ")
                    .next()
                    .unwrap_or_default()
            };
            scrub(text)
        })
        .collect();
    json!({"source":source, "fail_safe":settings.state.fail_safe, "notices":notices})
}

fn scrub_doctor(mut report: Value) -> Value {
    if let Some(profile) = report["profile"].as_str() {
        report["profile"] = json!(scrub(profile));
    }
    for row in report["checks"].as_array_mut().into_iter().flatten() {
        let profiles = row["id"] == "profiles";
        for field in ["summary", "fix"] {
            if let Some(text) = row[field].as_str() {
                let text = if profiles && text.starts_with("default is parked:") {
                    "default is parked"
                } else {
                    text
                };
                row[field] = json!(scrub(text));
            }
        }
        for detail in row["details"].as_array_mut().into_iter().flatten() {
            if let Some(text) = detail.as_str() {
                let text = if profiles {
                    match text {
                        "served: default" => text,
                        _ if text.starts_with("parked:") => "parked: <redacted>",
                        _ if text.starts_with("served:") => "served: <redacted>",
                        _ => "<redacted>",
                    }
                } else {
                    text
                };
                *detail = json!(scrub(text));
            }
        }
    }
    report
}

fn compress(document: Value) -> Result<Vec<u8>, FlightCmdError> {
    let mut gzip = GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), Compression::default());
    serde_json::to_writer(&mut gzip, &document)?;
    Ok(gzip.finish()?)
}

fn preview(out: &mut impl Write, bytes: &[u8]) -> Result<(), FlightCmdError> {
    let doc: Value = serde_json::from_reader(BufReader::new(GzDecoder::new(bytes)))?;
    writeln!(out, "{}", doc["summary"].as_str().unwrap_or_default())?;
    for name in SECTIONS {
        writeln!(out, "\n{name} ({} bytes)", doc["sizes"][name])?;
        for (field, value) in doc[name].as_object().into_iter().flatten() {
            match (name, field.as_str()) {
                ("flight", "bundle") => writeln!(out, "  bundle = scrubbed recording")?,
                ("doctor", "checks") => {
                    for row in value.as_array().into_iter().flatten() {
                        writeln!(
                            out,
                            "  {:4} {:16} {}",
                            row["severity"].as_str().unwrap_or_default(),
                            row["id"].as_str().unwrap_or_default(),
                            row["summary"].as_str().unwrap_or_default()
                        )?;
                        for detail in row["details"].as_array().into_iter().flatten() {
                            writeln!(out, "       {}", detail.as_str().unwrap_or_default())?;
                        }
                        if let Some(fix) = row["fix"].as_str() {
                            writeln!(out, "       {fix}")?;
                        }
                    }
                }
                _ => show_field(out, field, value, 2)?,
            }
        }
    }
    writeln!(
        out,
        "Compressed total (gzip) {} bytes. Nothing is uploaded.",
        bytes.len()
    )?;
    out.flush()?;
    Ok(())
}

// Display the scrubbed strings themselves, including any quotes in notices.
fn show_field(out: &mut impl Write, name: &str, value: &Value, indent: usize) -> io::Result<()> {
    write!(out, "{:indent$}{name}", "")?;
    match value {
        Value::String(text) => writeln!(out, " = {text}"),
        Value::Object(fields) => {
            writeln!(out)?;
            for (key, child) in fields {
                show_field(out, key, child, indent + 2)?;
            }
            Ok(())
        }
        Value::Array(items) if !items.is_empty() => {
            writeln!(out)?;
            for item in items {
                writeln!(out, "    - {}", item.as_str().unwrap_or_default())?;
            }
            Ok(())
        }
        _ => writeln!(out, " = {value}"),
    }
}
