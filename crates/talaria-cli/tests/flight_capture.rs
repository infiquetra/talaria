//! Interactive flight capture through the binary and its terminal.

use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use capabilities_fixture::mock_gateway::{
    StandaloneGateway, recorded_resume_snapshot, write_logging_stand_in,
};
use serde_json::{Value, json};

#[path = "../../talaria-app/tests/support/capabilities_fixture.rs"]
mod capabilities_fixture;
mod support;

const WAIT: Duration = Duration::from_secs(10);
const SESSION: &str = "local-5ee5a14000000000000000000000000000000000000000000000000000000000";

fn interactive(args: &[&str]) -> (tempfile::TempDir, StandaloneGateway, support::Terminal) {
    let home = settings_home("[fleet]\nenabled = false\n");
    let gateway = resume_gateway(home.path());
    let mut terminal = launch(home.path(), args).spawn();
    assert!(terminal.wait_for_text("── Resumed:", WAIT));
    (home, gateway, terminal)
}

fn settings_home(text: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().expect("home");
    fs::create_dir(home.path().join(".talaria")).expect("config folder");
    fs::write(home.path().join(".talaria/config.toml"), text).unwrap();
    home
}

fn resume_gateway(home: &Path) -> StandaloneGateway {
    let gateway = StandaloneGateway::start(home);
    let mut snapshot = recorded_resume_snapshot();
    snapshot["session_id"] = json!(SESSION);
    snapshot["stored_session_id"] = json!(SESSION);
    snapshot["prompts"] = json!([]);
    snapshot["running"] = json!(false);
    gateway.set_resume_snapshot(snapshot);
    gateway
}

fn launch(home: &Path, args: &[&str]) -> support::Launch {
    let mut launch_args = vec!["--resume", SESSION, "--profile", "fixture"];
    launch_args.extend_from_slice(args);
    support::Launch::new(home)
        .args(&launch_args)
        .env("TALARIA_FLIGHT_DIR", home.join("flights").to_str().unwrap())
        .answer_queries()
}

fn flight(home: &Path) -> PathBuf {
    let dirs: Vec<_> = fs::read_dir(home.join("flights"))
        .expect("flight root")
        .map(Result::unwrap)
        .filter(|entry| entry.file_type().unwrap().is_dir())
        .map(|entry| entry.path())
        .collect();
    assert_eq!(dirs.len(), 1);
    dirs.into_iter().next().unwrap()
}

fn lines(path: &Path) -> Vec<Value> {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn events(dir: &Path, name: &str) -> Vec<Value> {
    lines(&dir.join("events.jsonl"))
        .into_iter()
        .filter(|row| row["event_name"] == name)
        .collect()
}

fn snapshots(dir: &Path) -> Vec<Value> {
    fs::read_dir(dir.join("snapshots"))
        .unwrap()
        .map(|entry| {
            let file = fs::File::open(entry.unwrap().path()).unwrap();
            serde_json::from_reader(flate2::read::GzDecoder::new(file)).unwrap()
        })
        .collect()
}

fn assert_text_absent(dir: &Path, needle: &str) {
    for name in ["events.jsonl", "terminal.cast"] {
        assert!(!fs::read_to_string(dir.join(name)).unwrap().contains(needle));
    }
    assert!(
        !snapshots(dir)
            .iter()
            .any(|screen| screen.to_string().contains(needle))
    );
    let blobs = dir.join("blobs");
    if blobs.is_dir() {
        for entry in fs::read_dir(blobs).unwrap() {
            let bytes = fs::read(entry.unwrap().path()).unwrap();
            assert!(
                !bytes
                    .windows(needle.len())
                    .any(|part| part == needle.as_bytes())
            );
        }
    }
}

fn end(terminal: support::Terminal) {
    support::signal(terminal.pid(), "-TERM");
    let result = terminal.finish(WAIT);
    assert_eq!(result.exit_code, Some(143));
}

fn submit_without_saving(
    home: &Path,
    gateway: &StandaloneGateway,
    mut terminal: support::Terminal,
) {
    let prompt = "private-prompt-canary";
    terminal.type_line(prompt);
    let submit = gateway
        .wait_request("prompt.submit", 0, WAIT)
        .expect("submitted prompt");
    assert!(submit.params.to_string().contains(prompt));
    end(terminal);
    let dir = flight(home);
    let manifest: Value =
        serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    let history = home.join(".talaria/history.jsonl");
    assert_eq!(
        (manifest["mode"].as_str(), history.try_exists().unwrap()),
        (Some("metadata"), false),
        "recorder mode and prompt history file after submission"
    );
    let events = fs::read_to_string(dir.join("events.jsonl")).unwrap();
    assert!(events.contains("invocation.started") && !events.contains(prompt));
    for name in ["terminal.cast", "snapshots", "blobs"] {
        assert!(!dir.join(name).exists(), "unexpected {name}");
    }
}

#[test]
fn broken_settings_keep_prompts_out_of_recording_and_history() {
    let home = settings_home("[flight]\nmode = 'off'\n[history]\nsave = false\n[broken\n");
    let gateway = resume_gateway(home.path());
    let mut terminal = launch(home.path(), &[]).spawn();
    assert!(terminal.wait_for_text("── Resumed:", WAIT));
    submit_without_saving(home.path(), &gateway, terminal);
    assert!(!home.path().join(".talaria/config.toml.last-good").exists());
}

#[test]
fn explicit_metadata_and_history_off_keep_prompts_private() {
    let home = settings_home(
        "[fleet]\nenabled = false\n[flight]\nmode = 'metadata'\n[history]\nsave = false\n",
    );
    let gateway = resume_gateway(home.path());
    let mut terminal = launch(home.path(), &[]).spawn();
    assert!(terminal.wait_for_text("── Resumed:", WAIT));
    submit_without_saving(home.path(), &gateway, terminal);
}

#[test]
fn simultaneous_starts_replace_the_backup_atomically_and_privately() {
    let text =
        "# preserve exact bytes\r\n[fleet]\r\nenabled = false\r\n[flight]\r\nmode = 'off'\r\n";
    let home = settings_home(text);
    let dir = home.path().join(".talaria");
    let backup = dir.join("config.toml.last-good");
    let old = home.path().join("previous");
    fs::write(&backup, "# previous\n").unwrap();
    // An in-place write would also change this other name for the old file.
    fs::hard_link(&backup, &old).unwrap();
    let other = tempfile::tempdir().unwrap();
    let _first = resume_gateway(home.path());
    let _second = resume_gateway(other.path());
    let mut a = launch(home.path(), &[]).spawn();
    let mut b = launch(home.path(), &[]).hermes_home(other.path()).spawn();
    assert!(a.wait_for_text("── Resumed:", WAIT));
    assert!(b.wait_for_text("── Resumed:", WAIT));
    end(a);
    end(b);
    assert_eq!(fs::read(&backup).unwrap(), text.as_bytes());
    assert_eq!(fs::metadata(&backup).unwrap().mode() & 0o7777, 0o600);
    assert_eq!(fs::read(old).unwrap(), b"# previous\n");
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            assert!(
                matches!(
                    entry.file_name().to_str(),
                    Some(
                        "config.toml"
                            | "config.toml.last-good"
                            | "last-closed.json"
                            | "last-closed.json.lock"
                    )
                ) || entry.file_name().to_str().is_some_and(|name| {
                    // One for each gateway, held while a window is open.
                    name.starts_with("last-closed.json.") && name.ends_with(".open")
                }),
                "unexpected file {:?}",
                entry.path()
            );
        }
    }
}

#[test]
fn remote_interactive_start_saves_settings_even_with_capture_disabled() {
    let text = "[hermes]\ndefault_remote = 'work'\n";
    for args in ["--remote work", ""] {
        let home = settings_home(text);
        let dir = home.path().join(".talaria");
        fs::write(
            dir.join("remotes.toml"),
            "[remotes.work]\nurl = 'http://127.0.0.1:1'\n",
        )
        .unwrap();
        let mut terminal = support::Launch::new(home.path())
            .script(&format!(
                "unset HERMES_HOME; exec \"$TEST_TALARIA\" --no-flight {args}"
            ))
            .env("TEST_TALARIA", env!("CARGO_BIN_EXE_talaria"))
            .spawn();
        assert_eq!(terminal.wait_exit(WAIT).code, Some(1));
        terminal.settle();
        assert!(terminal.screen_text().contains("talaria remote login work"));
        assert_eq!(
            fs::read(dir.join("config.toml.last-good")).unwrap(),
            text.as_bytes()
        );
    }
}

#[test]
fn invalid_privacy_does_not_replace_a_previous_backup() {
    let home = settings_home("[history]\nsave = 1\n");
    let backup = home.path().join(".talaria/config.toml.last-good");
    fs::write(&backup, "[flight]\nmode='off'\n").unwrap();
    let before = backup.metadata().unwrap().ino();
    let _gateway = resume_gateway(home.path());
    let mut terminal = launch(home.path(), &[]).spawn();
    assert!(terminal.wait_for_text("── Resumed:", WAIT));
    end(terminal);
    assert_eq!(backup.metadata().unwrap().ino(), before);
    assert_eq!(
        fs::read_to_string(backup).unwrap(),
        "[flight]\nmode='off'\n"
    );
}

#[test]
fn interactive_start_never_writes_through_a_backup_symlink() {
    let home = settings_home("[fleet]\nenabled = false\n");
    let target = home.path().join("unrelated");
    fs::write(&target, "unchanged").unwrap();
    let backup = home.path().join(".talaria/config.toml.last-good");
    symlink(&target, &backup).unwrap();
    let _gateway = resume_gateway(home.path());
    let mut terminal = launch(home.path(), &[]).spawn();
    assert!(terminal.wait_for_text("── Resumed:", WAIT));
    end(terminal);
    assert_eq!(fs::read(target).unwrap(), b"unchanged");
    assert!(backup.is_symlink());
}

#[test]
fn first_run_setup_uses_selected_gateway_and_original_privacy_settings() {
    let original =
        "[fleet]\nenabled = false\n[flight]\nmode = 'metadata'\n[history]\nsave = false\n";
    let home = settings_home(original);
    let selected = home.path().join("selected");
    fs::create_dir(&selected).unwrap();
    let gateway = StandaloneGateway::start(&selected);
    let binary = write_logging_stand_in(
        home.path(),
        "fixture-hermes",
        &home.path().join("calls"),
        "printf '%s\\n' 'Hermes Agent v1.0.0'",
    );
    let mut terminal = support::Launch::new(home.path())
        .size(40, 180)
        .script("unset HERMES_HOME; exec \"$TEST_TALARIA\"")
        .env("TEST_TALARIA", env!("CARGO_BIN_EXE_talaria"))
        .env("PATH", home.path().to_str().unwrap())
        .env(
            "TALARIA_FLIGHT_DIR",
            home.path().join("flights").to_str().unwrap(),
        )
        .answer_queries()
        .spawn();
    assert!(terminal.wait_for_text("Select an option", WAIT));
    // The wizard edits the latest file. The running session keeps its initial privacy choices.
    let path = home.path().join(".talaria/config.toml");
    let changed = "[fleet]\nenabled = false\n[flight]\nmode = 'full'\n[history]\nsave = true\n";
    fs::write(&path, changed).unwrap();
    terminal.type_keys(&format!(
        "2\r{}\r{}\r",
        binary.display(),
        selected.display()
    ));
    assert!(
        terminal.wait_for_text("/providers", Duration::from_secs(60)),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys("\r");
    assert!(gateway.wait_request("session.create", 0, WAIT).is_some());
    let mut saved: toml::Table = fs::read_to_string(path).unwrap().parse().unwrap();
    let hermes = saved.remove("hermes").unwrap();
    assert_eq!(
        hermes["home"].as_str(),
        selected.canonicalize().unwrap().to_str()
    );
    assert_eq!(saved, changed.parse::<toml::Table>().unwrap());
    terminal.settle();
    submit_without_saving(home.path(), &gateway, terminal);
}

#[test]
fn masked_prompt_records_only_masked_char_lengths() {
    let (home, gateway, mut terminal) = interactive(&[]);
    gateway.block_on(gateway.server_request_with(
        "secret",
        json!({
            "session_id": SESSION,
            "env_var": "TALARIA_TEST_MASKED_VALUE",
            "prompt": "Enter the synthetic test value",
        }),
    ));
    assert!(terminal.wait_for_text("stores this value", WAIT));
    // The prompt stack guards against typeahead just after a new card appears.
    std::thread::sleep(Duration::from_millis(300));
    terminal.type_keys("Z");
    assert!(terminal.wait_for_text("•", WAIT));
    terminal.type_keys("\x1b[200~masked-capture-value\x1b[201~");
    assert!(terminal.wait_for_text("••••••", WAIT));
    end(terminal);
    let dir = flight(home.path());
    let masked = events(&dir, "input.masked");
    assert_eq!(masked.len(), 2, "{masked:?}");
    assert_eq!(masked[0]["attrs"]["len_after"], 1);
    assert_eq!(masked[1]["attrs"]["len_after"], 21);
    for row in masked {
        assert_eq!(
            row["attrs"].as_object().unwrap().keys().collect::<Vec<_>>(),
            ["kind", "len_after", "surface"],
        );
        assert_eq!(row["attrs"]["kind"], "masked_char");
    }
    assert_text_absent(&dir, "masked-capture-value");
}

#[test]
fn memory_secret_editor_paste_records_character_count_without_text() {
    let (home, gateway, mut terminal) = interactive(&[]);
    gateway.configure_rest_route("GET", "/api/memory", |_| {
        (
            200,
            json!({
                "active": "",
                "providers": [{
                    "name": "flightdemo", "description": "Flight memory fixture",
                    "available": true, "configured": true,
                }],
            }),
        )
    });
    gateway.configure_rest_route("GET", "/api/curator", |_| {
        (200, json!({"enabled": false, "paused": false}))
    });
    gateway.configure_rest_route(
        "GET",
        "/api/memory/providers/flightdemo/config?surface=declared",
        |_| (200, json!({
            "name": "flightdemo",
            "fields": [{"key": "credential", "label": "Fixture credential", "kind": "secret"}],
        })),
    );
    terminal.type_line("/memory-settings");
    assert!(
        terminal.wait_for_text("Flight memory fixture", WAIT),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys("\x1b[B\r");
    assert!(terminal.wait_for_text("Fixture credential", WAIT));
    terminal.type_keys("\r");
    terminal.type_keys("\x1b[200~pasted-private-µ\x1b[201~");
    assert!(terminal.wait_for_text("••••••", WAIT));
    end(terminal);
    let dir = flight(home.path());
    assert!(events(&dir, "input.paste").is_empty());
    let masked = events(&dir, "input.masked");
    assert_eq!(masked.len(), 1);
    assert_eq!(masked[0]["attrs"]["surface"], "memory");
    assert_eq!(
        masked[0]["attrs"]["len_after"],
        "pasted-private-µ".chars().count()
    );
    assert_text_absent(&dir, "pasted-private-µ");
}

/// Every file below the folder, also those that the recording has packed.
fn files_with(dir: &Path, needle: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            found.extend(files_with(&path, needle));
        } else if entry.file_type().unwrap().is_file() {
            let mut bytes = fs::read(&path).unwrap();
            if path.extension().is_some_and(|kind| kind == "gz") {
                let mut plain = Vec::new();
                std::io::Read::read_to_end(
                    &mut flate2::read::GzDecoder::new(&bytes[..]),
                    &mut plain,
                )
                .unwrap();
                bytes = plain;
            }
            if String::from_utf8_lossy(&bytes).contains(needle) {
                found.push(path);
            }
        }
    }
    found
}

#[test]
fn a_key_of_a_toolset_reaches_hermes_and_no_file_or_screen() {
    const KEY: &str = "tvly-invented-0123456789abcdef";
    let (home, gateway, mut terminal) = interactive(&[]);
    gateway.configure_rest_route("GET", "/api/tools/toolsets?profile=fixture", |_| {
        (
            200,
            json!([{"name":"web","label":"Web Search","description":"Search the web",
                "platform":"cli","platform_label":"Terminal","enabled":true,"configured":false,"tools":["web_search"]}]),
        )
    });
    gateway.configure_rest_route(
        "GET",
        "/api/tools/toolsets/web/config?profile=fixture",
        |_| {
            (
                200,
                json!({"name":"web","has_category":true,"active_provider":"Fixture search",
                    "active_search_backend":"fixture","active_extract_backend":"fixture",
                    "providers":[{"name":"Fixture search","badge":"paid","tag":"Billed.",
                        "status":"needs_keys","is_active":true,"web_backend":"fixture",
                        "capabilities":["search","extract"],
                        "env_vars":[{"key":"FIXTURE_API_KEY","is_set":false}]}]}),
            )
        },
    );
    let bodies = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    let seen = bodies.clone();
    gateway.configure_rest_route("PUT", "/api/tools/toolsets/web/env", move |request| {
        seen.lock()
            .unwrap()
            .push(serde_json::from_slice(&request.body).unwrap());
        (
            409,
            json!({"detail":format!("Cannot set FIXTURE_API_KEY to {KEY}: it is managed.")}),
        )
    });
    terminal.type_line("/capabilities toolsets");
    assert!(
        terminal.wait_for_text("Search the web", WAIT),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys("\r");
    assert!(
        terminal.wait_for_text("key missing", WAIT),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys("\r");
    assert!(terminal.wait_for_text("Enter FIXTURE_API_KEY", WAIT));
    terminal.type_keys("\x1b[F\r");
    assert!(
        terminal.wait_for_text("FIXTURE_API_KEY: ▏", WAIT),
        "{}",
        terminal.screen_text()
    );
    for ch in KEY.chars() {
        terminal.type_keys(&ch.to_string());
    }
    let dots = "•".repeat(KEY.len());
    assert!(terminal.wait_for_text(&dots, WAIT));
    assert!(!terminal.screen_text().contains("tvly"));
    terminal.type_keys("\r");
    assert!(
        terminal.wait_for_text("it is managed", WAIT),
        "{}",
        terminal.screen_text()
    );
    assert!(!terminal.screen_text().contains("tvly"));
    assert_eq!(
        *bodies.lock().unwrap(),
        [json!({"env":{"FIXTURE_API_KEY":KEY},"profile":"fixture"})]
    );
    // Talaria ends while the field still has a key.
    terminal.type_keys("\r");
    assert!(terminal.wait_for_text("FIXTURE_API_KEY: ▏", WAIT));
    terminal.type_keys(&format!("\x1b[200~{KEY}\x1b[201~"));
    assert!(terminal.wait_for_text(&dots, WAIT));
    end(terminal);
    let dir = flight(home.path());
    let masked = events(&dir, "input.masked");
    // Each character, the Enter that sent them, and the paste.
    assert_eq!(masked.len(), KEY.len() + 2);
    assert!(
        masked
            .iter()
            .all(|row| row["attrs"]["surface"] == "capabilities")
    );
    assert!(events(&dir, "input.paste").is_empty());
    assert_eq!(files_with(home.path(), "tvly"), Vec::<PathBuf>::new());
}

#[test]
fn leading_space_composer_draft_suppresses_keystroke_and_keyframe_text() {
    let (home, _gateway, mut terminal) = interactive(&[]);
    terminal.type_keys(" ");
    terminal.type_keys("private-first-draft");
    assert!(terminal.wait_for_text("private-first-draft", WAIT));
    terminal.type_keys("\x1bm");
    terminal.type_keys("\x15");
    terminal.type_keys("\x1b[200~ private-pasted-draft\x1b[201~");
    assert!(terminal.wait_for_text("private-pasted-draft", WAIT));
    terminal.type_keys("\x1bm");
    terminal.type_keys("\x15");
    terminal.type_keys("ordinary draft");
    assert!(terminal.wait_for_text("ordinary draft", WAIT));
    end(terminal);
    let dir = flight(home.path());
    assert_eq!(events(&dir, "user.mark").len(), 2);
    assert_eq!(
        snapshots(&dir)
            .iter()
            .filter(|screen| screen["reason"] == "mark")
            .count(),
        2,
    );
    let paste = events(&dir, "input.paste");
    assert_eq!(paste.len(), 1);
    assert_eq!(paste[0]["attrs"]["incognito"], true);
    assert!(paste[0]["attrs"].get("text").is_none());
    assert_text_absent(&dir, "private-first-draft");
    assert_text_absent(&dir, "private-pasted-draft");
}

#[test]
fn mark_command_emits_bookmark_keyframe_and_pins_flight() {
    let (home, _gateway, mut terminal) = interactive(&[]);
    terminal.type_line("/mark record this point");
    let dir = flight(home.path());
    let deadline = std::time::Instant::now() + WAIT;
    while events(&dir, "user.mark").is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    terminal.type_line("/quit");
    assert_eq!(terminal.finish(WAIT).exit_code, Some(0));
    let marked = events(&dir, "user.mark");
    assert_eq!(marked.len(), 1);
    assert_eq!(marked[0]["attrs"]["note"], "record this point");
    let keyframes = events(&dir, "screen.keyframe");
    assert!(keyframes.iter().any(|row| row["attrs"]["reason"] == "mark"));
    assert!(
        snapshots(&dir)
            .iter()
            .any(|screen| screen["reason"] == "mark")
    );
    assert!(
        lines(&dir.join("terminal.cast"))
            .iter()
            .any(|row| row[1] == "m" && row[2] == "record this point")
    );
    let manifest: Value =
        serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["pinned"], true);
    assert_eq!(manifest["pin_reasons"], json!(["user_mark"]));
}

#[tokio::test(start_paused = true)]
async fn idle_session_preserves_zero_extra_frames_and_coexists_with_record_flag() {
    use talaria_app::app::{AppMessage, AppState, update};
    use talaria_tui::live::{LiveView, PlainTextSection};
    use talaria_tui::terminal::{InlineTerminal, ProbeReply, RestoreLink};

    let mut inline = InlineTerminal::new(
        Vec::<u8>::new(),
        (80, 24),
        4,
        ProbeReply::default(),
        RestoreLink::detached(),
    )
    .unwrap();
    let text = PlainTextSection::new("idle");
    let view = LiveView {
        sections: vec![&text],
    };
    assert!(inline.draw_live(&view).unwrap().drew);
    let start = tokio::time::Instant::now();
    let revision = inline.frame_revision();
    tokio::time::advance(Duration::from_secs(60)).await;
    let mut state = AppState::new("idle-flight-test");
    let now_ms = start.elapsed().as_millis() as u64;
    assert!(update(&mut state, AppMessage::Tick { now_ms }).is_empty());
    assert!(!inline.draw_live(&view).unwrap().drew);
    assert_eq!(inline.frame_revision(), revision);

    let frame_log = tempfile::tempdir().unwrap();
    let path = frame_log.path().join("frames.jsonl");
    let (home, _gateway, mut terminal) = interactive(&["--record", path.to_str().unwrap()]);
    terminal.settle();
    let dir = flight(home.path());
    // Start-up can still have something to draw after a short pause, so look for a whole second
    // in which nothing is written. A session that keeps drawing never has one.
    let written = || {
        (
            terminal.raw_output().len(),
            lines(&dir.join("terminal.cast")).len(),
            snapshots(&dir).len(),
        )
    };
    let deadline = std::time::Instant::now() + WAIT;
    loop {
        let before = written();
        std::thread::sleep(Duration::from_secs(1));
        let after = written();
        if after == before {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the idle session kept writing: {before:?}, then {after:?}"
        );
    }
    terminal.type_line("/quit");
    assert_eq!(terminal.finish(WAIT).exit_code, Some(0));
    assert!(lines(&path).iter().any(|row| row["kind"] == "frame"));
    assert!(
        lines(&dir.join("terminal.cast"))
            .iter()
            .any(|row| row[1] == "x")
    );
}

#[test]
fn panic_hook_restores_terminal_before_flushing_pinned_flight_within_250ms() {
    const CHILD: &str = "TALARIA_FLIGHT_PANIC_TEST_DIR";
    const LIMIT: Duration = Duration::from_millis(250);
    const IN_TIME: &str = "the report was in time";
    if let Some(root) = std::env::var_os(CHILD) {
        use std::sync::Arc;
        use std::time::Instant;

        use flight_recorder::{FlightConfig, FlightWriter};
        use talaria_tui::terminal::{InlineTerminal, ProbeReply, TerminalGuard};

        std::panic::set_hook(Box::new(|_| {
            assert!(!crossterm::terminal::is_raw_mode_enabled().unwrap());
            eprintln!("previous hook observed cooked mode");
        }));
        let writer = Arc::new(FlightWriter::open(
            Path::new(&root),
            FlightConfig::for_app("talaria", env!("CARGO_PKG_VERSION")),
        ));
        let guard = TerminalGuard::acquire_with_flight(Some(&writer)).unwrap();
        let mut terminal = InlineTerminal::new(
            std::io::stdout(),
            (80, 24),
            4,
            ProbeReply::default(),
            guard.link(),
        )
        .unwrap();
        terminal.open_overlay().unwrap();
        assert!(crossterm::terminal::is_raw_mode_enabled().unwrap());
        let before = Instant::now();
        let result = std::panic::catch_unwind(|| panic!("synthetic terminal panic"));
        assert!(result.is_err());
        // The hook waits for the disk until the limit and not longer, so a report can be missing.
        if before.elapsed() >= LIMIT {
            return;
        }
        let dir = writer.path().unwrap();
        assert_eq!(events(dir, "runtime.panic").len(), 1);
        let manifest: Value =
            serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["pin_reasons"], json!(["panic"]));
        eprintln!("{IN_TIME}");
        return;
    }

    // A busy disk can hold up any one report. One that is too slow by itself is late every time.
    let exe = std::env::current_exe().unwrap();
    let in_time = (0..10).any(|_| {
        let home = tempfile::tempdir().unwrap();
        let terminal = support::Launch::new(home.path())
            .script(
                "exec \"$TALARIA_FLIGHT_TEST_EXE\" --exact \
                 panic_hook_restores_terminal_before_flushing_pinned_flight_within_250ms --nocapture",
            )
            .env("TALARIA_FLIGHT_TEST_EXE", exe.to_str().unwrap())
            .env(CHILD, home.path().to_str().unwrap())
            .spawn();
        let result = terminal.finish(WAIT);
        assert_eq!(result.exit_code, Some(0), "{}", result.text);
        assert!(support::cooked_mode(&result.termios));
        assert!(result.text.contains("previous hook observed cooked mode"));
        let in_time = result.text.contains(IN_TIME);
        assert!(!in_time || result.text.contains("talaria flight summary"));
        in_time
    });
    assert!(in_time, "no report of ten was written within {LIMIT:?}");
}

fn invoke(home: &Path, root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_talaria"))
        .args(args)
        .env("HOME", home)
        .env("HERMES_HOME", home)
        .env("TALARIA_FLIGHT_DIR", root)
        .env_remove("TALARIA_PARENT_FLIGHT_ID")
        .output()
        .unwrap()
}

#[test]
fn background_invocation_records_its_parent_and_respects_cast_configuration() {
    let temp = tempfile::tempdir().unwrap();
    let config_dir = temp.path().join(".talaria");
    let root = temp.path().join("flights");
    fs::create_dir(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.toml"),
        "[flight]\ncast=false\nsnapshots=false",
    )
    .unwrap();
    let parent = "1234567890abcdef1234567890abcdef";
    let output = Command::new(env!("CARGO_BIN_EXE_talaria"))
        .args(["--bg", "--no-ensure", "background test"])
        .env("HOME", temp.path())
        .env("HERMES_HOME", temp.path().join("hermes"))
        .env("TALARIA_FLIGHT_DIR", &root)
        .env("TALARIA_PARENT_FLIGHT_ID", parent)
        .env("HC_TERMINAL_ID", "seat-test")
        .output()
        .unwrap();
    let dir = fs::read_dir(root)
        .unwrap()
        .map(Result::unwrap)
        .find(|e| e.path().is_dir())
        .unwrap()
        .path();
    let manifest = flight_recorder::Manifest::read(&dir).unwrap();
    assert_eq!(manifest.command, "bg");
    assert_eq!(manifest.app_name, "talaria");
    assert_eq!(manifest.app_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(manifest.parent_flight_id.as_deref(), Some(parent));
    assert_eq!(manifest.seat.as_deref(), Some("seat-test"));
    assert_eq!(manifest.exit_code, output.status.code());
    assert!(!dir.join("terminal.cast").exists());
}

#[test]
fn unwritable_or_full_flight_dir_degrades_gracefully_with_one_notice() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("occupied");
    fs::write(&root, b"file").unwrap();
    let output = invoke(home.path(), &root, &["acp", "agents"]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr)
            .matches("Flight recording stopped")
            .count(),
        1
    );
}

#[test]
fn metadata_mode_records_structure_without_prompt_text_or_blobs() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let root = temp.path().join("flights");
    for args in [
        vec!["--help"],
        vec!["--version"],
        vec!["flight", "ls"],
        vec!["--bad-flag"],
        vec!["doctor", "--bad-flag"],
        vec!["--bench-replay"],
    ] {
        invoke(&home, &root, &args);
        assert!(!home.exists() && !root.exists(), "{args:?}");
    }
    fs::create_dir_all(home.join(".talaria")).unwrap();
    for args in [
        vec!["--no-flight", "acp", "agents"],
        vec!["acp", "agents", "--no-flight"],
    ] {
        assert!(invoke(&home, &root, &args).status.success());
        assert!(!root.exists());
    }
    let config = home.join(".talaria/config.toml");
    fs::write(&config, "[flight]\nmode='off'").unwrap();
    assert!(invoke(&home, &root, &["acp", "agents"]).status.success());
    assert!(!root.exists());
    fs::write(config, "[flight]\nmode='metadata'").unwrap();
    let output = invoke(
        &home,
        &root,
        &["-p", "--no-ensure", "private_prompt_canary"],
    );
    let flight = fs::read_dir(root)
        .unwrap()
        .map(Result::unwrap)
        .find(|entry| entry.path().is_dir())
        .unwrap()
        .path();
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(flight.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["mode"], "metadata");
    assert_eq!(manifest["exit_code"], output.status.code().unwrap());
    let events = fs::read_to_string(flight.join("events.jsonl")).unwrap();
    assert!(events.contains("invocation.started") && !events.contains("private_prompt_canary"));
    for name in ["blobs", "snapshots", "terminal.cast"] {
        assert!(!flight.join(name).exists());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn child_process_streams_cap_at_256kib_with_truncation_metadata() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    use std::time::Duration;

    const CAP: usize = 256 * 1024;
    let scratch = tempfile::tempdir().unwrap();
    let helper = scratch.path().join("fake-git");
    std::fs::write(
        &helper,
        "#!/bin/sh\n\
         printf 'visible diagnostic\\n'\n\
         i=0\n\
         while [ \"$i\" -lt 1100 ]; do\n\
             printf '%0255d\\n' 0\n\
             i=$((i + 1))\n\
         done\n\
         printf 'password=synthetic-child-secret\\n' >&2\n\
         printf '%0300001d\\n' 0 >&2\n",
    )
    .unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();

    let writer = Arc::new(flight_recorder::FlightWriter::open(
        &scratch.path().join("flights"),
        flight_recorder::FlightConfig::for_app("talaria", env!("CARGO_PKG_VERSION")),
    ));
    hermes_client::record::install_flight(Arc::downgrade(&writer));
    let result = talaria_app::worktree::GitRunner::with_program(helper)
        .run(scratch.path(), &["status"], Duration::from_secs(5))
        .await
        .expect("git callers still receive the entire stream");
    assert_eq!(result.status, 0);
    writer.finish(0).unwrap();

    let flight = writer.path().unwrap();
    let events = std::fs::read_to_string(flight.join("events.jsonl")).unwrap();
    let mut events = events
        .lines()
        .map(|line| serde_json::from_str::<flight_recorder::EventRecord>(line).unwrap());
    let spawn = events
        .find(|event| event.event_name == "proc.spawn")
        .expect("git spawn record");
    let exit = events
        .find(|event| event.event_name == "proc.exit")
        .expect("git exit record");
    assert_eq!(exit.attrs["role"], "git");
    assert_eq!(exit.attrs["proc_id"], spawn.attrs["proc_id"]);
    for (name, total) in [
        ("stdout", result.stdout.len()),
        ("stderr", result.stderr.len()),
    ] {
        assert_eq!(exit.attrs[format!("{name}_bytes")], CAP);
        assert_eq!(exit.attrs[format!("{name}_total_bytes")], total);
        assert_eq!(exit.attrs[format!("{name}_truncated")], true);
    }
    let attachments = exit
        .blob_refs
        .iter()
        .map(|digest| std::fs::read_to_string(flight.join("blobs").join(digest)).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(attachments.len(), 2);
    assert!(attachments[0].contains("visible diagnostic"));
    assert!(attachments[0].len() > 250 * 1024);
    assert_eq!(attachments[1].trim_end(), "[redacted]");
    assert!(attachments.iter().all(|text| text.len() <= CAP));
    assert!(
        attachments
            .iter()
            .all(|text| !text.contains("synthetic-child-secret"))
    );
}

/// The records of a flight that may still go on, without a last one that is only half written.
fn cast_so_far(dir: &Path) -> Vec<Value> {
    let text = fs::read_to_string(dir.join("terminal.cast")).unwrap();
    let written = text.rfind('\n').map_or(0, |end| end + 1);
    text[..written]
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// Set a mark. Its words leave the screen with the draft, so the recording tells when it is set.
fn set_mark(terminal: &mut support::Terminal, dir: &Path, note: &str) {
    terminal.type_line(&format!("/mark {note}"));
    let deadline = std::time::Instant::now() + WAIT;
    while !cast_so_far(dir)
        .iter()
        .any(|row| row[1] == "m" && row[2] == note)
    {
        assert!(std::time::Instant::now() < deadline, "no mark {note:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// What a terminal shows after every record up to `at_ms`, by an emulator of its own.
fn recorded_screen(dir: &Path, at_ms: u64) -> Vec<String> {
    let rows = cast_so_far(dir);
    let side = |name: &str| u16::try_from(rows[0]["term"][name].as_u64().unwrap()).unwrap();
    let mut emulator = vt100::Parser::new(side("rows"), side("cols"), 0);
    let mut at = 0.0;
    for row in &rows[1..] {
        at += row[0].as_f64().unwrap() * 1000.0;
        if at.round() > at_ms as f64 {
            break;
        }
        let data = row[2].as_str().unwrap();
        match row[1].as_str().unwrap() {
            "o" => emulator.process(data.as_bytes()),
            "r" => {
                let (cols, rows) = data.split_once('x').unwrap();
                emulator
                    .screen_mut()
                    .set_size(rows.parse().unwrap(), cols.parse().unwrap());
            }
            _ => {}
        }
    }
    screen_rows(emulator.screen())
}

fn screen_rows(screen: &vt100::Screen) -> Vec<String> {
    let (_, cols) = screen.size();
    screen
        .rows(0, cols)
        .map(|row| row.trim_end().to_owned())
        .collect()
}

/// The screen as it stands, with a time since the flight began at which it stood.
///
/// Talaria draws a screen first and records it afterwards, and a busy computer can stop it in
/// between, or stop this test between the terminal and the clock. So this looks again until the
/// recording has the screen. A recording that never gets it fails the comparison later.
fn live_screen(terminal: &support::Terminal, dir: &Path, started: u64) -> (u64, Vec<String>) {
    terminal.settle();
    let deadline = std::time::Instant::now() + WAIT;
    loop {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        let at = u64::try_from(now.as_millis()).unwrap() - started;
        let rows = screen_rows(&terminal.screen());
        // Records from before this time can still be on their way, and what comes next must not
        // carry the same time.
        terminal.settle();
        if recorded_screen(dir, at) == rows || std::time::Instant::now() > deadline {
            return (at, rows);
        }
    }
}

#[test]
fn recorded_screens_equal_the_live_ones_with_finished_rows_and_a_new_size() {
    let (home, _gateway, mut terminal) = interactive(&[]);
    let dir = flight(home.path());
    let manifest: Value =
        serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    let started = manifest["started_at_ms"].as_u64().unwrap();
    let mut live = vec![live_screen(&terminal, &dir, started)];
    for (line, answer) in [
        ("/no-such-command", "· /no-such-command"),
        ("/theme no-such-theme", "· Usage: /theme"),
        ("/another-unknown one two", "· /another-unknown"),
    ] {
        terminal.type_line(line);
        assert!(terminal.wait_for_text(answer, WAIT));
        live.push(live_screen(&terminal, &dir, started));
    }
    set_mark(&mut terminal, &dir, "first");
    live.push(live_screen(&terminal, &dir, started));
    // Enough finished rows to push the first ones off the screen.
    for turn in 0..12 {
        terminal.type_line(&format!("/unknown-{turn}"));
        live.push(live_screen(&terminal, &dir, started));
    }
    terminal.resize(24, 100);
    std::thread::sleep(Duration::from_millis(400));
    terminal.type_line("/unknown-after-the-new-size");
    live.push(live_screen(&terminal, &dir, started));
    end(terminal);

    assert!(
        live.iter()
            .all(|(_, rows)| rows.iter().any(|row| !row.is_empty()))
    );
    for (at, rows) in live {
        let recorded = recorded_screen(&dir, at);
        assert_eq!(
            recorded,
            rows,
            "at {at} ms the recording shows\n{}\nand the terminal showed\n{}",
            recorded.join("\n"),
            rows.join("\n"),
        );
    }
}

/// How long a screen stays that a player is compared with.
const STILL: Duration = Duration::from_millis(1_900);

/// The player on a recording of `home`, halted at once.
fn played(home: &Path, args: &[&str], rows: u16, cols: u16) -> support::Terminal {
    let mut all = vec!["flight", "replay"];
    all.extend_from_slice(args);
    let mut terminal = support::Launch::new(home)
        .args(&all)
        .env("TALARIA_FLIGHT_DIR", home.join("flights").to_str().unwrap())
        .size(rows, cols)
        .spawn();
    assert!(
        terminal.wait_for_text("q quit", WAIT),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys(" ");
    assert!(terminal.wait_for_text("paused", WAIT));
    terminal.settle();
    terminal
}

/// The recorded part of a played screen, as tall as the recorded window was.
fn played_rows(terminal: &support::Terminal, rows: usize) -> Vec<String> {
    let mut shown = screen_rows(&terminal.screen());
    shown.pop();
    shown.truncate(rows);
    shown
}

fn quit(mut terminal: support::Terminal) {
    terminal.type_keys("q");
    let result = terminal.finish(WAIT);
    assert_eq!(result.exit_code, Some(0), "{}", result.text);
    assert!(support::cooked_mode(&result.termios));
}

#[test]
fn a_played_session_and_its_clip_show_what_the_terminal_showed_live() {
    let (home, _gateway, mut terminal) = interactive(&[]);
    let dir = flight(home.path());
    let manifest: Value =
        serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    let started = manifest["started_at_ms"].as_u64().unwrap();
    // Each screen stays for a while, so that a player started there still shows it when it is
    // paused.
    let look = |terminal: &support::Terminal| {
        let seen = live_screen(terminal, &dir, started);
        std::thread::sleep(STILL);
        seen
    };
    let mut live = vec![look(&terminal)];
    for turn in 0..9 {
        terminal.type_line(&format!("/unknown-{turn}"));
        if turn % 4 == 0 {
            live.push(look(&terminal));
        }
    }
    set_mark(&mut terminal, &dir, "the wrong file");
    let marked = look(&terminal);
    live.push(marked.clone());
    // Not narrower: terminals differ in whether they wrap the rows they hold anew.
    terminal.resize(26, 110);
    std::thread::sleep(Duration::from_millis(400));
    terminal.type_line("/unknown-in-a-smaller-window");
    live.push(look(&terminal));
    end(terminal);

    let at_time = |file: &[&str], at: u64, rows: &[String]| {
        let time = format!("{at}ms");
        let mut args = file.to_vec();
        args.extend_from_slice(&["--at", &time]);
        let player = played(home.path(), &args, 40, 120);
        assert_eq!(played_rows(&player, rows.len()), rows, "at {at} ms");
        quit(player);
    };
    for (at, rows) in &live {
        at_time(&[], *at, rows);
    }
    let player = played(home.path(), &["--mark", "the wrong file"], 40, 120);
    assert_eq!(played_rows(&player, marked.1.len()), marked.1);
    quit(player);

    // A part from the middle shows the same, also when the flight is gone.
    let (from, _) = live[2];
    let clip = home.path().join("part.cast");
    let written = invoke(
        home.path(),
        &home.path().join("flights"),
        &[
            "flight",
            "clip",
            "--yes",
            "--from",
            &format!("{from}ms"),
            "--out",
            clip.to_str().unwrap(),
        ],
    );
    assert!(written.status.success(), "{written:?}");
    let preview = String::from_utf8(written.stdout).unwrap();
    assert!(preview.contains("the wrong file"), "{preview}");
    fs::remove_dir_all(&dir).unwrap();
    for (at, rows) in &live[2..] {
        for row in rows.iter().filter(|row| !row.trim().is_empty()) {
            assert!(preview.contains(row.trim_end()), "{row:?} is missing");
        }
        at_time(&[clip.to_str().unwrap()], at - from, rows);
    }
}

#[test]
fn a_panic_while_a_recording_plays_gives_the_screen_back() {
    const CHILD: &str = "TALARIA_REPLAY_PANIC_TEST";
    if std::env::var_os(CHILD).is_some() {
        use talaria_tui::terminal::{FullScreen, TerminalGuard};

        std::panic::set_hook(Box::new(|_| eprintln!("the message of the panic")));
        let guard = TerminalGuard::acquire().unwrap();
        let mut screen = FullScreen::open(std::io::stdout(), (80, 24), guard.link()).unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            screen
                .draw(|_, buf| {
                    buf.cell_mut((0, 0)).unwrap().set_symbol("X");
                })
                .unwrap();
            screen.draw(|_, _| panic!("while it draws")).unwrap();
        }));
        assert!(result.is_err());
        drop(guard);
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let terminal = support::Launch::new(home.path())
        .script(
            "echo before; exec \"$TALARIA_FLIGHT_TEST_EXE\" --exact \
             a_panic_while_a_recording_plays_gives_the_screen_back --nocapture",
        )
        .env(
            "TALARIA_FLIGHT_TEST_EXE",
            std::env::current_exe().unwrap().to_str().unwrap(),
        )
        .env(CHILD, "1")
        .spawn();
    let result = terminal.finish(WAIT);
    assert_eq!(result.exit_code, Some(0), "{}", result.text);
    assert!(support::cooked_mode(&result.termios));
    assert!(result.text.contains("before"), "{}", result.text);
    assert!(result.text.contains("the message of the panic"));
}
