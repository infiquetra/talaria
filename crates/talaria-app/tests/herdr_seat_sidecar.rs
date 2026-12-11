//! Exercise the seat reporter against an isolated home, using the prompt cells
//! from which the foreground terminal gets its approval and question choices.

use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use talaria_app::herdr::SeatSidecar;
use talaria_core::session::{CellId, PromptCell, PromptKey, PromptKind, PromptState, SessionId};
use talaria_core::{BlockKind, SeatState};

const SESSION: &str = "session-fixture";
const FLIGHT: &str = "flight-fixture";

fn path(home: &Path, name: &str) -> PathBuf {
    home.join(".talaria/seats").join(format!("{name}.json"))
}

fn open(home: &Path, id: &str) -> SeatSidecar {
    SeatSidecar::open(home, Some(id), true)
        .unwrap()
        .expect("enabled seat")
}

fn report(seat: &mut SeatSidecar, state: SeatState, prompt: Option<&PromptCell>, at: u64) {
    seat.publish(state, Some(SESSION), Some(FLIGHT), prompt, at)
        .unwrap();
}

fn read(path: &Path) -> Value {
    serde_json::from_reader(File::open(path).unwrap()).unwrap()
}

fn prompt(kind: PromptKind, id: &str, choices: &[&str]) -> PromptCell {
    PromptCell {
        id: CellId::new(1),
        key: PromptKey {
            session_id: SessionId::new(SESSION),
            prompt_id: id.into(),
            execution_generation: 1,
        },
        kind,
        command: Some("list fixture entries".into()),
        description: Some("Inspect the fixture".into()),
        question: Some("Which folder?".into()),
        choices: choices.iter().map(|s| (*s).into()).collect(),
        multi_select: false,
        edit: None,
        timeout_s: None,
        state: PromptState::Open,
        sealed: false,
    }
}

#[test]
fn enabled_seat_publishes_v1_private_records_and_removes_only_its_own_on_exit() {
    let home = tempfile::tempdir().unwrap();
    let mut first = open(home.path(), "example.TEST_1-2");
    let mut second = open(home.path(), "build/one");
    report(&mut second, SeatState::Working, None, 1234);
    let target = path(home.path(), "example.TEST_1-2");
    let other = path(home.path(), "build__one");
    assert_eq!(read(&other)["state"], "working");
    for (stamp, state, label) in [
        (20, SeatState::Idle, "idle"),
        (21, SeatState::Working, "working"),
        (22, SeatState::Error, "error"),
        (23, SeatState::Done, "done"),
    ] {
        report(&mut first, state, None, stamp);
        let record = read(&target);
        assert_eq!(record["schema_version"], 1);
        assert_eq!(record["terminal_id"], "example.TEST_1-2");
        assert_eq!(record["pid"], std::process::id());
        assert_eq!(record["session_id"], SESSION);
        assert_eq!(record["flight_id"], FLIGHT);
        assert_eq!(record["state"], label);
        assert_eq!(record["updated_at_ms"], stamp);
        assert!(record["block_kind"].is_null() && record["decision"].is_null());
        assert_eq!(target.metadata().unwrap().mode() & 0o777, 0o600);
        assert_eq!(
            target.parent().unwrap().metadata().unwrap().mode() & 0o777,
            0o700
        );
    }
    drop(first);
    assert!(!target.exists());
    assert!(other.is_file());
    drop(second);
    assert_eq!(fs::read_dir(other.parent().unwrap()).unwrap().count(), 0);
}

#[test]
fn successive_blocked_cards_replace_the_record_and_keep_keys_in_display_order() {
    let home = tempfile::tempdir().unwrap();
    let mut seat = open(home.path(), "fixture");
    let target = path(home.path(), "fixture");
    let approval = prompt(
        PromptKind::Approval,
        "approve",
        &["deny", "always", "once", "session"],
    );
    report(
        &mut seat,
        SeatState::Blocked(Some(BlockKind::Permission)),
        Some(&approval),
        51,
    );
    let choice = read(&target);
    assert_eq!(choice["state"], "blocked");
    assert_eq!(choice["block_kind"], "permission");
    assert_eq!(choice["decision"]["prompt_id"], "approve");
    assert!(
        choice["decision"]["summary"]
            .as_str()
            .unwrap()
            .contains("Inspect the fixture")
    );
    assert_eq!(
        choice["decision"]["options"],
        json!(["once", "session", "always", "deny"])
    );
    let keys = choice["decision"]["keystrokes"]
        .as_array()
        .expect("available keys");
    for key in ["1", "2", "3", "4", "enter", "esc"] {
        assert!(keys.contains(&json!(key)), "{keys:?}");
    }

    // A reader that opened the previous generation must see its complete old record.
    let mut old = File::open(&target).unwrap();
    let question = prompt(PromptKind::Clarify, "which", &["alpha", "beta"]);
    report(
        &mut seat,
        SeatState::Blocked(Some(BlockKind::Question)),
        Some(&question),
        52,
    );
    let next = read(&target);
    assert_eq!(next["state"], "blocked");
    assert_eq!(next["block_kind"], "question");
    assert_eq!(next["updated_at_ms"], 52);
    assert_eq!(next["decision"]["prompt_id"], "which");
    assert!(
        next["decision"]["summary"]
            .as_str()
            .unwrap()
            .contains("Which folder?")
    );
    assert_eq!(next["decision"]["options"], json!(["alpha", "beta"]));
    let keys = next["decision"]["keystrokes"]
        .as_array()
        .expect("question keys");
    for key in ["1", "2", "enter", "esc"] {
        assert!(keys.contains(&json!(key)));
    }
    assert_ne!(
        old.metadata().unwrap().ino(),
        target.metadata().unwrap().ino()
    );
    let mut previous_bytes = Vec::new();
    old.read_to_end(&mut previous_bytes).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&previous_bytes).unwrap(),
        choice
    );
    assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn a_reader_can_open_a_complete_record_throughout_replacement() {
    use std::sync::Barrier;

    let home = tempfile::tempdir().unwrap();
    let mut seat = open(home.path(), "fixture");
    let target = path(home.path(), "fixture");
    report(&mut seat, SeatState::Idle, None, 0);
    let ready = Barrier::new(2);
    std::thread::scope(|threads| {
        threads.spawn(|| {
            ready.wait();
            for _ in 0..256 {
                let record = read(&target);
                let stamp = record["updated_at_ms"].as_u64().unwrap();
                let expected = if stamp.is_multiple_of(2) {
                    "idle"
                } else {
                    "working"
                };
                assert_eq!(record["state"], expected);
            }
        });
        ready.wait();
        for stamp in 1u64..=32 {
            let state = if stamp.is_multiple_of(2) {
                SeatState::Idle
            } else {
                SeatState::Working
            };
            report(&mut seat, state, None, stamp);
        }
    });
}

#[test]
fn auth_writes_only_redacted_decision_data() {
    let home = tempfile::tempdir().unwrap();
    let mut seat = open(home.path(), "fixture");
    let target = path(home.path(), "fixture");
    for (i, method) in ["sudo", "secret", "vault.code", "vault.unlock_prompt"]
        .iter()
        .enumerate()
    {
        let mut card = prompt(PromptKind::ServerRequest, method, &[]);
        let value = format!("private-test-input-{i}");
        card.edit = Some(json!({"value": value}));
        card.state = PromptState::Answering(value.clone());
        report(
            &mut seat,
            SeatState::Blocked(Some(BlockKind::Auth)),
            Some(&card),
            60 + i as u64,
        );
        let bytes = fs::read_to_string(&target).unwrap();
        assert!(!bytes.contains(&value));
        let record: Value = serde_json::from_str(&bytes).unwrap();
        assert_eq!(record["block_kind"], "auth");
        assert_eq!(record["decision"]["prompt_id"], *method);
        for flag in ["value_redacted", "masked"] {
            assert!(
                record[flag] == true || record["decision"][flag] == true,
                "{flag}: {record}"
            );
        }
    }
}

#[test]
fn disabled_absent_and_invalid_identifiers_write_no_record() {
    let long = "x".repeat(4096);
    for (id, enabled) in [(None, true), (Some("fixture"), false)].into_iter().chain(
        [
            "",
            ".",
            "..",
            "/name",
            "name/",
            "machine/a/b",
            "../name",
            "machine/..",
            "bad id",
            "bad\\id",
            "bad\0id",
            long.as_str(),
        ]
        .into_iter()
        .map(|id| (Some(id), true)),
    ) {
        let home = tempfile::tempdir().unwrap();
        assert!(
            SeatSidecar::open(home.path(), id, enabled)
                .unwrap()
                .is_none(),
            "{id:?}"
        );
        let seats = home.path().join(".talaria/seats");
        assert!(!seats.exists() || fs::read_dir(seats).unwrap().count() == 0);
        assert!(!home.path().join(".talaria/name.json").exists());
    }
}

#[test]
fn refuses_a_link_at_the_seats_directory_or_the_record() {
    for directory_link in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let sentinel = outside.path().join("fixture.json");
        fs::write(&sentinel, b"untouched").unwrap();
        let target = path(home.path(), "fixture");
        let seats = target.parent().unwrap();
        fs::create_dir_all(seats.parent().unwrap()).unwrap();
        let link = if directory_link {
            symlink(outside.path(), seats).unwrap();
            seats
        } else {
            fs::create_dir(seats).unwrap();
            symlink(&sentinel, &target).unwrap();
            &target
        };
        if let Ok(Some(mut seat)) = SeatSidecar::open(home.path(), Some("fixture"), true) {
            assert!(
                seat.publish(SeatState::Idle, Some(SESSION), Some(FLIGHT), None, 81)
                    .is_err()
            );
        }
        assert!(link.is_symlink());
        assert_eq!(fs::read(sentinel).unwrap(), b"untouched");
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1);
    }
}
