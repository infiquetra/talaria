//! Settings recovery and the read-only command must describe the same effective privacy choices.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::time::{Duration, SystemTime};

use flight_recorder::FlightMode;
use serde_json::{Value, json};
use talaria_app::config::{
    Config, FileProblem, SettingsSource, load_user_config, user_config_path,
};
use tempfile::TempDir;

use crate::support;

const CLEAN: &[u8] = b"[flight]\nmode = 'off'\n[history]\nsave = false\n";
const UNKNOWN: &[u8] =
    b"[flight]\nmode = 'off'\nunknown_option = 'private-value'\n[history]\nsave = false\n";
const BAD_MODE: &[u8] = b"[flight]\nmode = 'of'\n[history]\nsave = true\n";
const BAD_HISTORY: &[u8] = b"[flight]\nmode = 'full'\ncast = false\n[history]\nsave = 'private-value'\n[hermes]\ndefault_remote = 'current'\n";
const BROKEN: &[u8] = b"[flight]\nmode = = 'private-value'\n";
const BACKUP: &[u8] = b"[flight]\nmode = 'full'\n[history]\nsave = true\n[hermes]\ndefault_remote = 'older-remote'\nhome = '/home/private-user'\n";

fn settings_home(source: Option<&[u8]>, backup: Option<&[u8]>) -> TempDir {
    let home = tempfile::tempdir().unwrap();
    let path = user_config_path(home.path());
    fs::create_dir(path.parent().unwrap()).unwrap();
    if let Some(bytes) = source {
        fs::write(&path, bytes).unwrap();
    }
    if let Some(bytes) = backup {
        let path = path.with_extension("toml.last-good");
        fs::write(&path, bytes).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        fs::File::open(path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(90))
            .unwrap();
    }
    home
}

fn assert_private(home: &Path, text: &str) {
    for forbidden in [home.to_str().unwrap(), "private-user", "private-value"] {
        assert!(!text.contains(forbidden), "disclosed {forbidden}: {text}");
    }
}

fn check(home: &Path, args: &[&str], exit: i32) -> String {
    let root = home.join("flights");
    let backup = home.join(".talaria/config.toml.last-good");
    let fingerprint = || {
        if !backup.try_exists().unwrap() {
            return None;
        }
        let meta = backup.metadata().unwrap();
        Some((
            meta.ino(),
            meta.modified().unwrap(),
            fs::read(&backup).unwrap(),
        ))
    };
    let before = fingerprint();
    let mut command = support::talaria(args, home);
    command.env("TALARIA_FLIGHT_DIR", &root);
    let output = support::captured(command, Duration::from_secs(10));
    assert_eq!(before, fingerprint(), "check changed the backup");
    assert!(!root.exists(), "check started a recording");
    let out = String::from_utf8(output.stdout).unwrap();
    let err = String::from_utf8(output.stderr).unwrap();
    assert_private(home, &out);
    assert_private(home, &err);
    assert_eq!(output.status.code(), Some(exit), "{out}\n{err}");
    if args.contains(&"--json") {
        out
    } else {
        format!("{out}\n{err}")
    }
}

fn report(home: &Path, status: &str, exit: i32) -> Value {
    let out = check(home, &["config", "check", "--json"], exit);
    let result: Value = serde_json::from_str(&out).expect("one JSON object");
    assert_eq!(result["format"], "talaria.config_check.v1");
    assert_eq!(result["status"], status);
    assert_eq!(result["exit"], exit);
    assert_eq!(result["notices"].as_array().unwrap().is_empty(), exit == 0);
    let backup = home.join(".talaria/config.toml.last-good");
    let last = &result["last_good"];
    assert_eq!(last["present"], backup.exists());
    if backup.exists() {
        assert_eq!(last["usable"], fs::read(&backup).unwrap() == BACKUP);
        let age = backup
            .metadata()
            .unwrap()
            .modified()
            .unwrap()
            .elapsed()
            .unwrap();
        assert!((90..=age.as_secs()).contains(&last["age_seconds"].as_u64().unwrap()));
    } else {
        assert_eq!(last["usable"], false);
    }
    result
}

#[test]
fn clean_and_missing_keep_their_own_defaults() {
    for backup in [None, Some(BACKUP)] {
        for (source, status, origin, mode, save) in [
            (Some(CLEAN), "clean", "file", "off", false),
            (None, "missing", "missing", "full", true),
        ] {
            let home = settings_home(source, backup);
            let loaded = load_user_config(home.path());
            assert!(loaded.notices.is_empty());
            if source.is_none() {
                assert_eq!(loaded.config, Config::default());
                assert_eq!(loaded.state.source, SettingsSource::Missing);
            } else {
                assert_eq!(loaded.state.source, SettingsSource::File);
            }
            assert_eq!(loaded.state.problem, None);
            assert!(!loaded.state.fail_safe);
            let result = report(home.path(), status, 0);
            check(home.path(), &["config", "check"], 0);
            assert_eq!(result.get("problem"), Some(&Value::Null));
            assert_eq!(
                result["effective"],
                json!({
                    "source": origin, "flight_mode": mode, "history_save": save, "fail_safe": false
                })
            );
        }
    }
}

#[test]
fn unknown_key_is_a_notice_without_a_privacy_override() {
    for backup in [None, Some(BACKUP)] {
        let home = settings_home(Some(UNKNOWN), backup);
        let text = check(home.path(), &["config", "check"], 1);
        assert!(text.contains("unknown_option"), "{text}");
        let result = report(home.path(), "notices", 1);
        assert_eq!(result.get("problem"), Some(&Value::Null));
        assert!(result["notices"].to_string().contains("unknown_option"));
        assert_eq!(
            result["effective"],
            json!({
                "source": "file", "flight_mode": "off", "history_save": false, "fail_safe": false
            })
        );
    }
}

#[test]
fn invalid_privacy_values_keep_other_file_settings_even_beside_a_backup() {
    for backup in [Some(BACKUP), None] {
        for (source, key) in [(BAD_HISTORY, "history.save"), (BAD_MODE, "flight.mode")] {
            let home = settings_home(Some(source), backup);
            let loaded = load_user_config(home.path());
            if source == BAD_HISTORY {
                assert_eq!(
                    loaded.config.hermes.default_remote.as_deref(),
                    Some("current")
                );
                assert!(!loaded.config.flight.cast);
            }
            assert!(loaded.config.herdr.report_state);
            assert_eq!(loaded.state.source, SettingsSource::File);
            assert!(loaded.state.fail_safe);
            assert_eq!(
                loaded.state.problem,
                Some(FileProblem::InvalidPrivacyValue {
                    flight_mode: source == BAD_MODE,
                    history_save: source == BAD_HISTORY,
                })
            );
            assert_eq!(loaded.config.flight.mode, FlightMode::Metadata, "{key}");
            assert!(!loaded.config.history.save);
            let notice = loaded.notices.join(" ");
            assert_private(home.path(), &notice);
            assert!(notice.contains(key));
            let result = report(home.path(), "notices", 1);
            assert_eq!(result["problem"]["kind"], "invalid_privacy_value");
            assert_eq!(
                result["effective"],
                json!({
                    "source": "file", "flight_mode": "metadata", "history_save": false, "fail_safe": true
                })
            );
        }
    }
}

fn check_failure(home: &Path, syntax: bool, recovered: bool) {
    let loaded = load_user_config(home);
    assert_eq!(
        loaded.state.problem,
        Some(if syntax {
            FileProblem::Syntax {
                line: Some(2),
                column: Some(8),
            }
        } else {
            FileProblem::Unreadable
        })
    );
    assert_eq!(loaded.state.fail_safe, !recovered);
    let notice = loaded.notices.join(" ");
    assert_private(home, &notice);
    assert!(notice.contains("~/.talaria/config.toml"));
    if recovered {
        let SettingsSource::LastGood { age_seconds } = loaded.state.source else {
            panic!("expected the backup");
        };
        assert!(age_seconds >= 90);
        assert_eq!(
            loaded.config.hermes.default_remote.as_deref(),
            Some("older-remote")
        );
        assert_eq!(loaded.config.flight.mode, FlightMode::Full);
        assert!(loaded.config.history.save);
        let lower = notice.to_lowercase();
        for term in [
            "~/.talaria/config.toml.last-good",
            "older-remote",
            "full",
            "history",
        ] {
            assert!(lower.contains(term), "{notice}");
        }
        assert!(
            lower.contains("delete") || lower.contains("remove"),
            "{notice}"
        );
        assert!(
            lower.contains("true") || lower.contains(" on") || lower.contains("enabled"),
            "{notice}"
        );
        assert!(
            lower.contains(&age_seconds.to_string())
                || lower.contains("1m")
                || lower.contains("1 min"),
            "{notice}"
        );
    } else {
        assert_eq!(loaded.state.source, SettingsSource::Defaults);
        assert_eq!(loaded.config.flight.mode, FlightMode::Metadata);
        assert!(!loaded.config.history.save);
    }
    if syntax {
        let text = check(home, &["config", "check"], 2);
        for message in [notice, text] {
            assert!(
                message.contains("line 2") && message.contains("column 8"),
                "{message}"
            );
        }
    }
    let result = report(home, if syntax { "syntax_error" } else { "unreadable" }, 2);
    if syntax {
        assert_eq!(result["problem"]["kind"], "syntax");
        assert_eq!(result["problem"]["line"], 2);
        assert_eq!(result["problem"]["column"], 8);
    } else {
        assert_eq!(result["problem"]["kind"], "unreadable");
    }
    assert_eq!(
        result["effective"],
        json!({
            "source": if recovered { "last_good" } else { "defaults" },
            "flight_mode": if recovered { "full" } else { "metadata" },
            "history_save": recovered, "fail_safe": !recovered
        })
    );
}

#[test]
fn valid_backup_cannot_override_both_invalid_privacy_keys() {
    let home = settings_home(
        Some(b"[flight]\nmode = 5\n[history]\nsave = 1\n"),
        Some(BACKUP),
    );
    let loaded = load_user_config(home.path());
    assert_eq!(
        loaded.state.problem,
        Some(FileProblem::InvalidPrivacyValue {
            flight_mode: true,
            history_save: true,
        })
    );
    assert!(loaded.state.fail_safe);
    assert_eq!(loaded.state.source, SettingsSource::File);
    assert_eq!(loaded.config.flight.mode, FlightMode::Metadata);
    assert!(!loaded.config.history.save);
}

#[test]
fn syntax_error_discloses_permissive_backup_and_still_exits_two() {
    let home = settings_home(Some(BROKEN), Some(BACKUP));
    check_failure(home.path(), true, true);
}

#[test]
fn syntax_error_without_backup_fails_safe() {
    let home = settings_home(Some(BROKEN), None);
    check_failure(home.path(), true, false);
}

#[test]
fn corrupt_backup_cannot_restore_full_recording() {
    for corrupt in [BROKEN, BAD_MODE, BAD_HISTORY, b"\xff"] {
        let home = settings_home(Some(BROKEN), Some(corrupt));
        check_failure(home.path(), true, false);
    }
}

#[test]
fn invalid_utf8_recovers_from_backup() {
    let home = settings_home(Some(b"\xff"), Some(BACKUP));
    check_failure(home.path(), false, true);
}

#[test]
fn invalid_utf8_without_backup_fails_safe() {
    let home = settings_home(Some(b"\xff"), None);
    check_failure(home.path(), false, false);
}

fn check_permission_denied(backup: Option<&[u8]>) {
    let home = settings_home(Some(CLEAN), backup);
    let path = user_config_path(home.path());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    // A privileged test runner can still read mode 000 files.
    match fs::read(path) {
        Ok(_) => return,
        Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied),
    }
    check_failure(home.path(), false, backup.is_some());
}

#[test]
fn permission_denied_recovers_from_backup() {
    check_permission_denied(Some(BACKUP));
}

#[test]
fn permission_denied_without_backup_fails_safe() {
    check_permission_denied(None);
}

#[test]
fn help_distinguishes_local_settings_from_gateway_proposals() {
    let home = settings_home(Some(CLEAN), None);
    let help = check(home.path(), &["config", "check", "--help"], 0);
    assert!(help.contains("--json") && help.contains("talaria configure"));
    for args in [&["--help"][..], &["configure", "--help"]] {
        let help = check(home.path(), args, 0);
        assert!(help.contains("config check"), "{help}");
    }
}

#[test]
fn notices_do_not_echo_quoted_paths_or_notification_values() {
    let home = settings_home(
        Some(b"'/home/private-user' = 1\n[notifications]\nbell=['private-value']\n"),
        None,
    );
    report(home.path(), "notices", 1);
    check(home.path(), &["config", "check"], 1);
}

/// The settings of [`CLEAN`] with a `[keys]` table that holds `entries`.
fn settings_with_keys(entries: &str) -> Vec<u8> {
    [CLEAN, b"[keys]\n", entries.as_bytes()].concat()
}

/// The sentences about `[keys]` in both forms of the report, which must agree.
fn key_notices(home: &Path) -> Vec<String> {
    let result = report(home, "notices", 1);
    assert_eq!(result.get("problem"), Some(&Value::Null));
    let fields: Vec<&str> = result
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut expected = [
        "format",
        "status",
        "exit",
        "notices",
        "problem",
        "last_good",
        "effective",
    ];
    expected.sort_unstable();
    let mut sorted = fields.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, expected, "the v1 fields stay as they are");
    let notices: Vec<String> = result["notices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|notice| notice.as_str().unwrap().to_owned())
        .collect();
    let text = check(home, &["config", "check"], 1);
    assert!(text.starts_with("Talaria settings: notices\n"), "{text}");
    for notice in &notices {
        assert!(text.contains(notice.as_str()), "{notice}\n{text}");
    }
    notices
}

#[test]
fn unknown_key_actions_are_notices_that_do_not_repeat_a_quoted_name() {
    let settings = settings_with_keys("bogus_action = ['x']\n'/home/private-user' = ['x']\n");
    let home = settings_home(Some(&settings), None);
    let notices = key_notices(home.path());
    assert_eq!(notices.len(), 2, "{notices:?}");
    for name in ["bogus_action", "<unknown>"] {
        let start = format!(
            "Ignoring [keys] {name} in ~/.talaria/config.toml: it is not a known action. Known \
             actions: "
        );
        assert!(
            notices.iter().any(|notice| notice.starts_with(&start)),
            "{name}: {notices:?}"
        );
    }
    for name in ["submit", "model_picker", "settings_page_up"] {
        assert!(notices[0].contains(name), "{name}: {}", notices[0]);
    }
}

#[test]
fn unusable_key_chords_are_notices_that_do_not_repeat_the_value() {
    let settings = settings_with_keys("submit = ['private-value', 'private-value+a']\n");
    let home = settings_home(Some(&settings), None);
    assert_eq!(
        key_notices(home.path()),
        [
            "[keys] submit in ~/.talaria/config.toml: key 1 is not a key Talaria understands; \
             ignoring it.",
            "[keys] submit in ~/.talaria/config.toml: key 2 is not a key Talaria understands; \
             ignoring it.",
            "[keys] submit in ~/.talaria/config.toml has no usable key; using the default (Enter).",
        ]
    );
}

#[test]
fn valid_key_bindings_stay_clean() {
    let settings = settings_with_keys("attention_next = ['f12']\nmodel_details = ['f2']\n");
    let home = settings_home(Some(&settings), None);
    report(home.path(), "clean", 0);
    let text = check(home.path(), &["config", "check"], 0);
    assert!(text.starts_with("Talaria settings: clean\n"), "{text}");
}

#[test]
fn key_notices_from_a_backup_do_not_hide_a_syntax_error() {
    let backup = settings_with_keys("bogus_action = ['x']\n");
    let home = settings_home(Some(BROKEN), Some(&backup));
    let out = check(home.path(), &["config", "check", "--json"], 2);
    let result: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(result["status"], "syntax_error");
    assert_eq!(result["exit"], 2);
    assert_eq!(result["effective"]["source"], "last_good");
    assert!(
        result["notices"]
            .to_string()
            .contains("[keys] bogus_action")
    );
}

#[test]
fn symbolic_link_is_not_a_recovery_source() {
    let home = settings_home(Some(BROKEN), None);
    let other = home.path().join("other");
    fs::write(&other, BACKUP).unwrap();
    std::os::unix::fs::symlink(other, home.path().join(".talaria/config.toml.last-good")).unwrap();
    let out = check(home.path(), &["config", "check", "--json"], 2);
    let result: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(result["last_good"]["usable"], false);
    assert_eq!(result["effective"]["fail_safe"], true);
}

#[test]
fn invalid_usage_exits_two_without_writes() {
    let home = settings_home(Some(CLEAN), Some(BACKUP));
    let message = check(home.path(), &["config", "check", "--bad-flag"], 2);
    assert!(message.contains("config check"), "{message}");
}
