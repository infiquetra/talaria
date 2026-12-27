//! Exercise the seat reporter against an isolated home, using the prompt cells
//! from which the foreground terminal gets its approval and question choices.

use hermes_client::channel::{Decoded, Generation, Inbound, decode_frame};
use hermes_client::liveness::LinkEvent;
use hermes_client::replay::Cursor;
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
use talaria_app::herdr::SeatSidecar;
use talaria_app::prompts::{MaskedKind, MaskedRequestInfo};
use talaria_app::sessions::{OpenedSession, SessionInfoSummary};
use talaria_core::seat_status::SeatActiveCard;
use talaria_core::session::{
    CellId, PromptCell, PromptKey, PromptKind, PromptState, SessionId, SessionState,
};
use talaria_core::{BlockKind, SeatState};
use talaria_tui::keys::{Key, KeyCode, KeyKind};
use talaria_tui::prompts::{KeyOutcome, PromptIntent, PromptStack};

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
        context: talaria_core::session::ApprovalContext::default(),
        choices: choices.iter().map(|s| (*s).into()).collect(),
        multi_select: false,
        edit: None,
        timeout_s: None,
        state: PromptState::Open,
        jobs: Vec::new(),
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

#[test]
fn older_exiting_writer_does_not_unlink_newer_writers_sidecar() {
    let home = tempfile::tempdir().unwrap();
    let target = path(home.path(), "shared-seat");

    let mut older = open(home.path(), "shared-seat");
    report(&mut older, SeatState::Idle, None, 10);
    assert_eq!(read(&target)["state"], "idle");

    let mut newer = open(home.path(), "shared-seat");
    report(&mut newer, SeatState::Working, None, 20);
    assert_eq!(read(&target)["state"], "working");

    // Older writer exits after replacement: newer writer's record must remain intact.
    drop(older);
    assert!(target.is_file());
    assert_eq!(read(&target)["state"], "working");
    assert_eq!(read(&target)["updated_at_ms"], 20);

    // Newer writer exits cleanly: its own record is removed.
    drop(newer);
    assert!(!target.exists());
}

fn opened_session_from_snapshot(snapshot: Value) -> OpenedSession {
    let decoded: hermes_contract::schemas::CanonicalSnapshot =
        serde_json::from_value(snapshot).expect("valid snapshot json");
    let state = SessionState::from_snapshot(decoded);
    OpenedSession {
        state,
        session_id: SESSION.into(),
        stored_session_id: SESSION.into(),
        subscription_id: "sidecar-sub".into(),
        info: SessionInfoSummary {
            model: None,
            provider: None,
            cwd: None,
            branch: None,
        },
        title: None,
        cursor: Cursor {
            replay_epoch: "epoch-1".into(),
            last_sequence: 1,
        },
        revision: 1,
        execution_generation: 1,
        launch_notices: Vec::new(),
        effort: None,
    }
}

fn snapshot_with_approval(
    prompt_id: &str,
    description: &str,
    choices: &[&str],
    generation: i64,
) -> Value {
    json!({
        "session_id": SESSION,
        "stored_session_id": SESSION,
        "subscription_id": "sidecar-sub",
        "authority_epoch": 1,
        "running": true,
        "revision": 1,
        "replay_epoch": "epoch-1",
        "last_sequence": 1,
        "execution_generation": generation,
        "info": {"desktop_protocol": "1"},
        "message_count": 0,
        "messages": [],
        "pending": [],
        "prompts": [{
            "prompt_id": prompt_id,
            "kind": "approval",
            "command": "rm -rf build",
            "description": description,
            "choices": choices,
            "execution_generation": generation,
        }],
    })
}

fn sidecar_reports(effects: &[AppEffect]) -> Vec<(SeatState, Option<&SeatActiveCard>, bool, u64)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::ReportSeatSidecar {
                state,
                card,
                accepts_keys,
                updated_at_ms,
                ..
            } => Some((*state, card.as_deref(), *accepts_keys, *updated_at_ms)),
            _ => None,
        })
        .collect()
}

struct ApprovalSeat {
    state: AppState,
    stack: PromptStack,
    seat: SeatSidecar,
    home: tempfile::TempDir,
    now: Instant,
}

impl ApprovalSeat {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let mut fixture = Self {
            state: AppState::new("approval-seat"),
            stack: PromptStack::new(),
            seat: open(home.path(), "fixture"),
            home,
            now: Instant::now(),
        };
        fixture.stack.enable_corrections();
        fixture.apply(AppMessage::Opened {
            opened: opened_session_from_snapshot(snapshot_with_approval(
                "choice",
                "Approve this action?",
                &["deny", "once"],
                1,
            )),
            notice: None,
        });
        fixture.sync();
        fixture
    }

    fn apply(&mut self, message: AppMessage) {
        let effects = update(&mut self.state, message);
        for (status, card, keys, at) in sidecar_reports(&effects) {
            self.seat
                .publish_card_with_focus(status, Some(SESSION), None, card, keys, at)
                .unwrap();
        }
    }

    fn sync(&mut self) {
        let opened = self.state.opened.as_ref().unwrap();
        let prompts: Vec<_> = opened.state.open_prompts().collect();
        self.stack
            .sync(Some(SESSION), &prompts, &[], true, self.now);
        let focus = self
            .stack
            .seat_focus(talaria_core::seat_status::CardKeyInputs {
                card_shown: self.stack.has_cards(),
                ..Default::default()
            });
        self.apply(AppMessage::User(UserAction::SeatFocus(focus)));
    }

    fn press(&mut self, code: KeyCode) -> Option<PromptIntent> {
        self.now += Duration::from_secs(1);
        let key = Key {
            code,
            kind: KeyKind::Press,
            mods: Default::default(),
        };
        let KeyOutcome::Consumed { intent, .. } = self.stack.handle_key(key, self.now) else {
            panic!("the prompt should receive the key");
        };
        intent
    }

    fn check_keys(&self, enabled: bool) {
        let record = read(&path(self.home.path(), "fixture"));
        let decision = &record["decision"];
        assert_eq!(decision["options"], json!(["once", "deny"]));
        let expected = if enabled {
            json!(["1", "2", "enter", "esc"])
        } else {
            json!([])
        };
        assert_eq!(decision["keystrokes"], expected);
    }
}

#[test]
fn approval_shortcuts_wait_for_a_visible_card_after_resize() {
    use ratatui::{buffer::Buffer, layout::Rect};
    use talaria_tui::live::LiveSection;

    let mut seat = ApprovalSeat::new();
    seat.check_keys(true);
    // A zero-height frame prepares the card but skips rendering it.
    assert!(seat.stack.section().is_some());
    seat.sync();
    seat.check_keys(false);
    assert!(seat.press(KeyCode::Char('1')).is_none());

    let area = Rect::new(0, 0, 80, 20);
    seat.stack
        .section()
        .unwrap()
        .render(area, &mut Buffer::empty(area));
    seat.sync();
    seat.check_keys(true);
    assert!(matches!(
        seat.press(KeyCode::Char('1')),
        Some(PromptIntent::Approve { choice, .. }) if choice == "once"
    ));
}

#[test]
fn approval_editors_withdraw_shortcuts_without_blocking_local_typing() {
    let mut seat = ApprovalSeat::new();
    seat.check_keys(true);
    assert!(seat.press(KeyCode::Tab).is_none());
    seat.sync();
    seat.check_keys(false);
    assert!(seat.press(KeyCode::Char('2')).is_none());
    assert!(seat.press(KeyCode::Tab).is_none());
    seat.sync();
    seat.check_keys(true);

    // The correction editor also consumes digits as text.
    assert!(seat.press(KeyCode::Char('3')).is_none());
    seat.sync();
    seat.check_keys(false);
    assert!(seat.press(KeyCode::Char('1')).is_none());
    assert!(seat.press(KeyCode::Esc).is_none());
    seat.sync();
    seat.check_keys(true);
    assert!(matches!(
        seat.press(KeyCode::Char('1')),
        Some(PromptIntent::Approve { choice, note: Some(note), .. })
            if choice == "once" && note == "2"
    ));
}

#[test]
fn approval_shortcuts_wait_for_both_terminal_and_reducer_to_reopen() {
    for report_local_send_first in [false, true] {
        let mut seat = ApprovalSeat::new();
        seat.check_keys(true);
        let Some(PromptIntent::Approve { key, choice, note }) = seat.press(KeyCode::Enter) else {
            panic!("missing local approval");
        };
        if report_local_send_first {
            // The terminal has sent the answer while the reducer still shows Open.
            seat.sync();
            seat.check_keys(false);
        }
        seat.apply(AppMessage::ForegroundKey(UserAction::Approve {
            key: key.clone(),
            choice,
            note,
        }));
        // The reducer must withdraw keys even before a fresh terminal focus report.
        seat.check_keys(false);
        seat.sync();
        seat.check_keys(false);
        assert!(seat.press(KeyCode::Char('2')).is_none());
        seat.apply(AppMessage::PromptDone {
            events: vec![talaria_core::session::Event::AnswerFailed { key }],
            notices: Vec::new(),
            masked: None,
        });
        seat.check_keys(false);
        seat.sync();
        seat.check_keys(true);
        assert!(matches!(
            seat.press(KeyCode::Char('2')),
            Some(PromptIntent::Approve { choice, .. }) if choice == "deny"
        ));
    }
}

fn decode_event(seq: u64, kind: &str, payload: Value) -> Inbound {
    let frame = json!({
        "jsonrpc": "2.0",
        "method": "event",
        "params": {
            "admission_id": "turn-1",
            "authority_epoch": 1,
            "execution_generation": 1,
            "payload": payload,
            "replay_epoch": "epoch-1",
            "seq": seq,
            "session_id": SESSION,
            "type": kind,
        }
    });
    let Decoded::Inbound(item @ Inbound::Event(_)) = decode_frame(
        Generation(1),
        &serde_json::to_vec(&frame).unwrap(),
        &mut |_| panic!("expected event"),
    ) else {
        panic!("expected event frame");
    };
    item
}

#[test]
fn active_card_priority_matches_terminal_stack_and_refreshed_snapshot_rewrites_sidecar() {
    let mut state = AppState::new("sidecar-priority-test");
    state.seat_reporting = true;

    // 1. Open session with an approval prompt -> sidecar reports Permission + approval card.
    let effects = update(
        &mut state,
        AppMessage::Opened {
            opened: opened_session_from_snapshot(snapshot_with_approval(
                "approve-1",
                "Initial approval",
                &["deny", "once"],
                1,
            )),
            notice: None,
        },
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert_eq!(
        reports[0].0,
        SeatState::Blocked(Some(BlockKind::Permission))
    );
    let initial_decision = reports[0].1.expect("approval card").decision();
    assert_eq!(initial_decision.prompt_id, "approve-1");
    assert_eq!(initial_decision.options, ["once", "deny"]);

    // 2. Refresh snapshot for SAME session + prompt_id with revised options & summary ->
    //    sidecar MUST rewrite immediately with updated options and summary.
    let effects = update(
        &mut state,
        AppMessage::Recovered(Ok(opened_session_from_snapshot(snapshot_with_approval(
            "approve-1",
            "Revised approval summary",
            &["deny", "always", "once"],
            1,
        )))),
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    let revised_decision = reports[0].1.expect("revised approval card").decision();
    assert_eq!(revised_decision.prompt_id, "approve-1");
    assert!(
        revised_decision
            .summary
            .contains("Revised approval summary")
    );
    assert_eq!(revised_decision.options, ["once", "always", "deny"]);

    // 3. Refresh snapshot with same options/summary but higher execution_generation ->
    //    sidecar MUST rewrite.
    let effects = update(
        &mut state,
        AppMessage::Recovered(Ok(opened_session_from_snapshot(snapshot_with_approval(
            "approve-1",
            "Revised approval summary",
            &["deny", "always", "once"],
            2,
        )))),
    );
    assert_eq!(sidecar_reports(&effects).len(), 1);

    // 4. Live masked auth request arrives while approval is STILL open ->
    //    PromptStack puts masked ahead of session prompts, so sidecar MUST switch to Auth!
    let effects = update(
        &mut state,
        AppMessage::PromptDone {
            events: Vec::new(),
            notices: Vec::new(),
            masked: Some(vec![MaskedRequestInfo {
                id: "sudo-req-1".into(),
                token: "tok-1".into(),
                generation: 1,
                instance_id: 1,
                service_id: 1,
                session_id: Some(SESSION.into()),
                kind: MaskedKind::Sudo,
                fields: vec![("prompt", "secret-prompt".into())],
            }]),
        },
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].0, SeatState::Blocked(Some(BlockKind::Auth)));
    let auth_decision = reports[0].1.expect("masked auth card").decision();
    assert_eq!(auth_decision.prompt_id, "sudo-req-1");
    assert_eq!(auth_decision.masked, Some(true));
    assert_eq!(auth_decision.value_redacted, Some(true));
    assert_eq!(auth_decision.keystrokes, ["enter", "esc"]);

    // 5. Connection card arrives while masked auth + approval are BOTH open ->
    //    PromptStack puts connection cards first, so sidecar MUST switch to Connection!
    let conn_event = decode_event(
        2,
        "connection.request",
        json!({
            "op_id": "conn-op-99",
            "seq": 1,
            "deadline_at": 1_700_000_090.0,
            "timeout_seconds": 600,
            "targets": [{
                "action": "connect",
                "kind": "connector",
                "name": "github",
                "state": "pending",
            }],
        }),
    );
    let effects = update(
        &mut state,
        AppMessage::Link(LinkEvent::Inbound {
            item: conn_event,
            replayed: false,
        }),
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert_eq!(
        reports[0].0,
        SeatState::Blocked(Some(BlockKind::Permission))
    );
    let conn_decision = reports[0].1.expect("connection card").decision();
    assert_eq!(conn_decision.prompt_id, "conn-op-99");
    assert_eq!(conn_decision.options, ["approve", "skip", "continue"]);
    assert_eq!(conn_decision.keystrokes, ["1", "2", "3", "enter", "esc"]);

    // 6. Lone connection card (no prompts, no masked auth) -> non-null populated decision!
    let mut lone = AppState::new("lone-connection-test");
    lone.seat_reporting = true;
    let _ = update(
        &mut lone,
        AppMessage::Opened {
            opened: OpenedSession {
                state: SessionState::empty(SessionId::new(SESSION)),
                session_id: SESSION.into(),
                stored_session_id: SESSION.into(),
                subscription_id: "lone-sub".into(),
                info: SessionInfoSummary {
                    model: None,
                    provider: None,
                    cwd: None,
                    branch: None,
                },
                title: None,
                cursor: Cursor {
                    replay_epoch: "epoch-1".into(),
                    last_sequence: 0,
                },
                revision: 1,
                execution_generation: 1,
                launch_notices: Vec::new(),
                effort: None,
            },
            notice: None,
        },
    );
    let lone_event = decode_event(
        1,
        "connection.request",
        json!({
            "op_id": "conn-lone",
            "seq": 1,
            "deadline_at": 1_700_000_090.0,
            "timeout_seconds": 600,
            "targets": [{
                "action": "connect",
                "kind": "connector",
                "name": "linear",
                "state": "pending",
            }],
        }),
    );
    let effects = update(
        &mut lone,
        AppMessage::Link(LinkEvent::Inbound {
            item: lone_event,
            replayed: false,
        }),
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert_eq!(
        reports[0].0,
        SeatState::Blocked(Some(BlockKind::Permission))
    );
    let lone_decision = reports[0].1.expect("lone connection card").decision();
    assert_eq!(lone_decision.prompt_id, "conn-lone");
    assert_eq!(lone_decision.options, ["approve", "skip", "continue"]);
}

#[test]
fn locally_dismissed_approval_stops_advertising_hidden_card_and_promotes_next() {
    use talaria_app::app::UserAction;
    use talaria_core::seat_status::{SeatCardId, SeatFocus};

    let mut state = AppState::new("sidecar-dismiss-test");
    state.seat_reporting = true;

    let two_prompts = json!({
        "session_id": SESSION,
        "stored_session_id": SESSION,
        "subscription_id": "sidecar-sub",
        "authority_epoch": 1,
        "running": true,
        "revision": 1,
        "replay_epoch": "epoch-1",
        "last_sequence": 1,
        "execution_generation": 1,
        "info": {"desktop_protocol": "1"},
        "message_count": 0,
        "messages": [],
        "pending": [],
        "prompts": [
            {
                "prompt_id": "approve-no-deny",
                "kind": "approval",
                "command": "echo first",
                "description": "First approval without deny",
                "choices": ["once"],
                "execution_generation": 1,
            },
            {
                "prompt_id": "approve-second",
                "kind": "approval",
                "command": "echo second",
                "description": "Second approval behind first",
                "choices": ["deny", "once"],
                "execution_generation": 1,
            }
        ],
    });

    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: opened_session_from_snapshot(two_prompts),
            notice: None,
        },
    );
    let first_key = PromptKey {
        session_id: SESSION.into(),
        prompt_id: "approve-no-deny".into(),
        execution_generation: 1,
    };
    let second_key = PromptKey {
        session_id: SESSION.into(),
        prompt_id: "approve-second".into(),
        execution_generation: 1,
    };

    // Terminal draws first approval on top with focus -> sidecar advertises first approval keys.
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::SeatFocus(SeatFocus {
            top: Some(SeatCardId::Prompt(first_key)),
            owns_keys: true,
        })),
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert!(reports[0].2, "visible card with focus accepts keys");
    let first_decision = reports[0]
        .1
        .expect("first approval")
        .decision_with_focus(reports[0].2);
    assert_eq!(first_decision.prompt_id, "approve-no-deny");
    assert_eq!(first_decision.keystrokes, ["1", "enter", "esc"]);

    // Escape hides approve-no-deny locally -> terminal reports approve-second on top.
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::SeatFocus(SeatFocus {
            top: Some(SeatCardId::Prompt(second_key)),
            owns_keys: true,
        })),
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert!(reports[0].2);
    let promoted = reports[0]
        .1
        .expect("second approval promoted after dismissal")
        .decision_with_focus(reports[0].2);
    assert_eq!(promoted.prompt_id, "approve-second");
    assert_eq!(promoted.options, ["once", "deny"]);
    assert_eq!(promoted.keystrokes, ["1", "2", "enter", "esc"]);

    // Dismissing the lone remaining card leaves PromptStack empty -> terminal reports top: None.
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::SeatFocus(SeatFocus {
            top: None,
            owns_keys: false,
        })),
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert!(
        reports[0].1.is_none(),
        "no card should be active once all open cards are locally dismissed"
    );
    assert!(!reports[0].2);

    let home = tempfile::tempdir().unwrap();
    let target = path(home.path(), "dismissed-seat");
    let mut seat = open(home.path(), "dismissed-seat");
    seat.publish_card_with_focus(
        reports[0].0,
        Some(SESSION),
        Some(FLIGHT),
        reports[0].1,
        reports[0].2,
        100,
    )
    .unwrap();
    let written = read(&target);
    assert_eq!(written["state"], "blocked");
    assert!(
        written["decision"].is_null(),
        "dismissed approval must not advertise decision keystrokes: {written}"
    );
}

#[test]
fn nonempty_composer_draft_clears_sidecar_keystrokes_until_draft_cleared() {
    use talaria_app::app::UserAction;
    use talaria_core::seat_status::{SeatCardId, SeatFocus};

    let home = tempfile::tempdir().unwrap();
    let target = path(home.path(), "draft-focus-seat");
    let mut seat = open(home.path(), "draft-focus-seat");

    let mut state = AppState::new("sidecar-draft-focus-test");
    state.seat_reporting = true;

    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: opened_session_from_snapshot(snapshot_with_approval(
                "approve-focus",
                "Confirm command",
                &["deny", "once"],
                1,
            )),
            notice: None,
        },
    );
    let prompt_key = PromptKey {
        session_id: SESSION.into(),
        prompt_id: "approve-focus".into(),
        execution_generation: 1,
    };
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::SeatFocus(SeatFocus {
            top: Some(SeatCardId::Prompt(prompt_key.clone())),
            owns_keys: true,
        })),
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert!(reports[0].2, "empty draft leaves focus on the card");
    seat.publish_card_with_focus(
        reports[0].0,
        Some(SESSION),
        Some(FLIGHT),
        reports[0].1,
        reports[0].2,
        200,
    )
    .unwrap();
    assert_eq!(
        read(&target)["decision"]["keystrokes"],
        json!(["1", "2", "enter", "esc"])
    );

    // Nonempty draft takes keyboard focus from PromptStack -> terminal reports owns_keys: false.
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::SeatFocus(SeatFocus {
            top: Some(SeatCardId::Prompt(prompt_key.clone())),
            owns_keys: false,
        })),
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert!(!reports[0].2, "nonempty draft takes focus away from card");
    seat.publish_card_with_focus(
        reports[0].0,
        Some(SESSION),
        Some(FLIGHT),
        reports[0].1,
        reports[0].2,
        210,
    )
    .unwrap();
    let unfocused = read(&target);
    assert_eq!(unfocused["state"], "blocked");
    assert_eq!(unfocused["decision"]["prompt_id"], "approve-focus");
    assert_eq!(unfocused["decision"]["keystrokes"], json!([]));

    // Clearing the draft returns focus to the card -> terminal reports owns_keys: true.
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::SeatFocus(SeatFocus {
            top: Some(SeatCardId::Prompt(prompt_key)),
            owns_keys: true,
        })),
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert!(reports[0].2, "clearing draft returns focus to the card");
    seat.publish_card_with_focus(
        reports[0].0,
        Some(SESSION),
        Some(FLIGHT),
        reports[0].1,
        reports[0].2,
        220,
    )
    .unwrap();
    assert_eq!(
        read(&target)["decision"]["keystrokes"],
        json!(["1", "2", "enter", "esc"])
    );
}

#[test]
fn menu_focus_withdraws_and_restores_keys() {
    use talaria_app::app::UserAction;
    use talaria_core::seat_status::{CardKeyInputs, SeatCardId, SeatFocus, card_owns_keys};

    let mut state = AppState::new("sidecar-menu-focus-test");
    state.seat_reporting = true;
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: opened_session_from_snapshot(snapshot_with_approval(
                "approve-menu",
                "Confirm while menu toggles",
                &["deny", "once"],
                1,
            )),
            notice: None,
        },
    );
    let _ = update(
        &mut state,
        AppMessage::PromptDone {
            events: Vec::new(),
            notices: Vec::new(),
            masked: Some(vec![MaskedRequestInfo {
                id: "sudo-menu".into(),
                token: "tok-menu".into(),
                generation: 1,
                instance_id: 1,
                service_id: 1,
                session_id: Some(SESSION.into()),
                kind: MaskedKind::Sudo,
                fields: vec![("prompt", "secret".into())],
            }]),
        },
    );

    let top = Some(SeatCardId::Masked("sudo-menu".into()));
    let focused_inputs = CardKeyInputs {
        card_shown: true,
        ..CardKeyInputs::default()
    };
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::SeatFocus(SeatFocus {
            top: top.clone(),
            owns_keys: card_owns_keys(focused_inputs),
        })),
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert!(reports[0].2);
    assert_eq!(
        reports[0]
            .1
            .expect("masked card")
            .decision_with_focus(reports[0].2)
            .keystrokes,
        ["enter", "esc"]
    );

    // Focusing the menu withdraws keys from the sidecar immediately.
    let menu_inputs = CardKeyInputs {
        menu_focused: true,
        ..focused_inputs
    };
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::SeatFocus(SeatFocus {
            top: top.clone(),
            owns_keys: card_owns_keys(menu_inputs),
        })),
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert!(!reports[0].2);
    assert!(
        reports[0]
            .1
            .expect("masked card")
            .decision_with_focus(reports[0].2)
            .keystrokes
            .is_empty()
    );

    // Leaving the menu restores the masked card's keys.
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::SeatFocus(SeatFocus {
            top,
            owns_keys: card_owns_keys(focused_inputs),
        })),
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert!(reports[0].2);
    assert_eq!(
        reports[0]
            .1
            .expect("masked card")
            .decision_with_focus(reports[0].2)
            .keystrokes,
        ["enter", "esc"]
    );
}

#[test]
fn card_above_focus_withholds_keys() {
    use talaria_app::app::UserAction;
    use talaria_core::seat_status::{SeatCardId, SeatFocus};

    let mut state = AppState::new("sidecar-card-above-focus-test");
    state.seat_reporting = true;
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: opened_session_from_snapshot(snapshot_with_approval(
                "approve-below",
                "Lower-priority approval",
                &["deny", "once"],
                1,
            )),
            notice: None,
        },
    );
    let approve_key = PromptKey {
        session_id: SESSION.into(),
        prompt_id: "approve-below".into(),
        execution_generation: 1,
    };
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::SeatFocus(SeatFocus {
            top: Some(SeatCardId::Prompt(approve_key)),
            owns_keys: true,
        })),
    );
    assert!(sidecar_reports(&effects)[0].2);

    // A masked request arrives above the focused approval before the terminal sends a new focus report.
    let effects = update(
        &mut state,
        AppMessage::PromptDone {
            events: Vec::new(),
            notices: Vec::new(),
            masked: Some(vec![MaskedRequestInfo {
                id: "sudo-above".into(),
                token: "tok-above".into(),
                generation: 1,
                instance_id: 1,
                service_id: 1,
                session_id: Some(SESSION.into()),
                kind: MaskedKind::Sudo,
                fields: vec![("prompt", "secret".into())],
            }]),
        },
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert!(
        !reports[0].2,
        "stale terminal focus on a lower card must withhold keys for the new higher card"
    );
    let decision = reports[0]
        .1
        .expect("higher masked card")
        .decision_with_focus(reports[0].2);
    assert_eq!(decision.prompt_id, "sudo-above");
    assert!(decision.keystrokes.is_empty());

    // Once the terminal confirms sudo-above on top with focus, keys are advertised.
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::SeatFocus(SeatFocus {
            top: Some(SeatCardId::Masked("sudo-above".into())),
            owns_keys: true,
        })),
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert!(reports[0].2);
    assert_eq!(
        reports[0]
            .1
            .expect("focused masked card")
            .decision_with_focus(reports[0].2)
            .keystrokes,
        ["enter", "esc"]
    );
}

#[test]
fn terminal_top_names_described_card() {
    use talaria_app::app::UserAction;
    use talaria_core::seat_status::{SeatCardId, SeatFocus};

    let mut state = AppState::new("sidecar-terminal-top-test");
    state.seat_reporting = true;
    let two_prompts = json!({
        "session_id": SESSION,
        "stored_session_id": SESSION,
        "subscription_id": "sidecar-sub",
        "authority_epoch": 1,
        "running": true,
        "revision": 1,
        "replay_epoch": "epoch-1",
        "last_sequence": 1,
        "execution_generation": 1,
        "info": {"desktop_protocol": "1"},
        "message_count": 0,
        "messages": [],
        "pending": [],
        "prompts": [
            {
                "prompt_id": "approve-first",
                "kind": "approval",
                "command": "echo first",
                "description": "First approval",
                "choices": ["once"],
                "execution_generation": 1,
            },
            {
                "prompt_id": "approve-second",
                "kind": "approval",
                "command": "echo second",
                "description": "Second approval",
                "choices": ["deny", "once"],
                "execution_generation": 1,
            }
        ],
    });
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: opened_session_from_snapshot(two_prompts),
            notice: None,
        },
    );

    let second_key = PromptKey {
        session_id: SESSION.into(),
        prompt_id: "approve-second".into(),
        execution_generation: 1,
    };
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::SeatFocus(SeatFocus {
            top: Some(SeatCardId::Prompt(second_key)),
            owns_keys: true,
        })),
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert!(reports[0].2);
    let decision = reports[0]
        .1
        .expect("described card matches terminal top")
        .decision_with_focus(reports[0].2);
    assert_eq!(decision.prompt_id, "approve-second");
    assert_eq!(decision.options, ["once", "deny"]);
    assert_eq!(decision.keystrokes, ["1", "2", "enter", "esc"]);
}

#[test]
fn no_focus_report_means_no_keys() {
    let home = tempfile::tempdir().unwrap();
    let target = path(home.path(), "no-focus-seat");
    let mut seat = open(home.path(), "no-focus-seat");

    let mut state = AppState::new("sidecar-no-focus-test");
    state.seat_reporting = true;
    let effects = update(
        &mut state,
        AppMessage::Opened {
            opened: opened_session_from_snapshot(snapshot_with_approval(
                "approve-unreported",
                "Opened without terminal focus report",
                &["deny", "once"],
                1,
            )),
            notice: None,
        },
    );
    let reports = sidecar_reports(&effects);
    assert_eq!(reports.len(), 1);
    assert!(
        !reports[0].2,
        "without a terminal SeatFocus report, accepts_keys must be false"
    );
    seat.publish_card_with_focus(
        reports[0].0,
        Some(SESSION),
        Some(FLIGHT),
        reports[0].1,
        reports[0].2,
        300,
    )
    .unwrap();
    let record = read(&target);
    assert_eq!(record["state"], "blocked");
    assert_eq!(record["decision"]["prompt_id"], "approve-unreported");
    assert_eq!(record["decision"]["keystrokes"], json!([]));
}

#[test]
fn concurrent_publish_and_older_remove_never_loses_newer_sidecar() {
    use std::sync::{Arc, Barrier};

    let home = tempfile::tempdir().unwrap();
    let target = path(home.path(), "raced-seat");

    for round in 0..60u64 {
        let mut older = open(home.path(), "raced-seat");
        report(&mut older, SeatState::Idle, None, round * 10 + 1);

        let mut newer = open(home.path(), "raced-seat");
        let barrier = Arc::new(Barrier::new(2));
        let newer_barrier = Arc::clone(&barrier);
        let newer_ts = round * 10 + 2;

        let handle = std::thread::spawn(move || {
            newer_barrier.wait();
            newer
                .publish(
                    SeatState::Working,
                    Some(SESSION),
                    Some(FLIGHT),
                    None,
                    newer_ts,
                )
                .expect("concurrent publish succeeds");
            newer
        });

        barrier.wait();
        older.remove();

        let newer = handle.join().expect("publisher thread finished");
        assert!(
            target.is_file(),
            "round {round}: concurrent older remove must never leave newer sidecar missing"
        );
        let parsed = read(&target);
        assert_eq!(parsed["state"], "working");
        assert_eq!(parsed["updated_at_ms"], newer_ts);
        // No auxiliary lockfiles remain in ~/.talaria/seats/.
        assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);

        drop(newer);
        assert!(!target.exists());
    }
}
