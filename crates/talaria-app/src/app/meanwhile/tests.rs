//! The rows have the shape of those that stock Hermes v1.1.1 gave.

use serde_json::json;
use talaria_core::fleet::{FleetBackend, FleetRow};

use super::super::{OpenedSession, PickerState, update};
use super::*;

/// The clock of Hermes. This computer can say anything else.
const NOW: f64 = 5_000.0;

struct Case {
    folder: tempfile::TempDir,
    state: AppState,
}

fn session(id: &str, running: bool) -> OpenedSession {
    let snapshot = json!({"session_id": id, "stored_session_id": id, "messages": [],
        "message_count": 0, "running": running, "authority_epoch": 1,
        "replay_epoch": "epoch-1", "last_sequence": 3, "subscription_id": "sub-1",
        "revision": 1, "execution_generation": 0, "pending": [], "prompts": [],
        "info": {"desktop_protocol": "1", "cwd": "/work/proj", "profile_id": "default"}});
    OpenedSession::from_snapshot(serde_json::from_value(snapshot).expect("a snapshot"))
}

fn case() -> Case {
    let folder = tempfile::tempdir().expect("a folder");
    let mut state = AppState::new("launch");
    state.profile = "default".into();
    state.launch_folder = folder.path().to_owned();
    state.opened = Some(session("front", false));
    Case { folder, state }
}

fn key(id: &str) -> RowKey {
    RowKey {
        profile: "default".into(),
        session_id: id.into(),
    }
}

impl Case {
    fn file(&self) -> LastClosed {
        LastClosed::new(self.folder.path().join("last-closed.json"), "here".into())
    }

    fn row(&self, id: &str, last_active: f64) -> Value {
        let folder = self.folder.path().canonicalize().expect("a folder");
        json!({"id": id, "source": "tui", "created_source": "tui", "message_count": 4,
            "last_active": last_active, "ended_at": null, "end_reason": null, "archived": false,
            "hidden": false, "last_activity_description": "", "cwd": folder,
            "git_repo_root": null, "_lineage_root_id": id, "_lineage_ids": [id]})
    }

    fn closed_at(&self, time: f64) {
        self.file()
            .change(|kept| kept.insert("default".into(), Kept::at(time)))
            .expect("the file");
    }

    fn kept(&self) -> Option<Kept> {
        self.file()
            .change(|kept| kept.get("default").cloned())
            .expect("the file")
    }

    fn answers(&self, rows: Vec<Value>, date: Option<f64>) -> Vec<Answer> {
        let answer = (json!({ "sessions": rows }), date);
        read("default".into(), answer, uptime())
            .into_iter()
            .collect()
    }

    /// The answer of Hermes comes, and what the loop then has to do.
    fn arrive(&mut self, rows: Vec<Value>) -> Vec<AppEffect> {
        let answers = self.answers(rows, Some(NOW));
        let file = self.file();
        let window = Arc::new(file.enter());
        let came = Came::Answers {
            file,
            window,
            answers,
        };
        update(&mut self.state, step(came))
    }

    /// Everything until the line, without waiting for the fleet.
    fn start(&mut self, rows: Vec<Value>) -> Option<String> {
        let effects = self.arrive(rows);
        self.finish(effects)
    }

    fn finish(&mut self, effects: Vec<AppEffect>) -> Option<String> {
        let effects = update(&mut self.state, step(Came::Judged(judge(effects).decide())));
        let lines: Vec<String> = effects
            .into_iter()
            .filter_map(|effect| match effect {
                AppEffect::CommitLines(lines) => Some(lines),
                AppEffect::Alert(_) => panic!("no bell"),
                _ => None,
            })
            .flatten()
            .collect();
        assert!(lines.len() <= 1, "{lines:?}");
        lines.into_iter().next()
    }

    fn marked(&self) -> Vec<&str> {
        let marks = self.state.meanwhile.marks.keys();
        marks.map(|key| key.session_id.as_str()).collect()
    }
}

/// Without what the loop adds to every message.
fn own(effects: &[AppEffect]) -> usize {
    let own = |effect: &&AppEffect| {
        matches!(
            effect,
            AppEffect::Meanwhile(_) | AppEffect::CommitLines(_) | AppEffect::Alert(_)
        )
    };
    effects.iter().filter(own).count()
}

fn judge(effects: Vec<AppEffect>) -> Judge {
    let mut judges = effects.into_iter().filter_map(|effect| match effect {
        AppEffect::Meanwhile(work) => match work.0 {
            Todo::Judge(judge) => Some(*judge),
            Todo::WaitForFleet => None,
        },
        _ => None,
    });
    let judge = judges.next().expect("the answers are judged");
    assert!(judges.next().is_none());
    judge
}

#[test]
fn the_first_start_marks_nothing_and_writes_the_time() {
    let mut case = case();
    assert_eq!(case.start(vec![case.row("a", 4_000.0)]), None);
    assert!(case.marked().is_empty());
    assert_eq!(case.kept(), Some(Kept::at(NOW)));
}

#[test]
fn one_line_says_what_finished_and_the_next_start_does_not_say_it_again() {
    let mut case = case();
    case.closed_at(3_000.0);
    let mut elsewhere = case.row("b", 4_100.0);
    elsewhere["cwd"] = json!("/somewhere/else");
    let rows = vec![case.row("a", 4_000.0), elsewhere, case.row("old", 2_999.0)];
    assert_eq!(
        case.start(rows.clone()).as_deref(),
        Some("\u{b7} 2 sessions finished while Talaria was closed, 1 of them in this folder")
    );
    assert_eq!(case.marked(), ["a", "b"]);
    assert_eq!(case.kept(), Some(Kept::at(NOW)), "also when it is killed");

    *case.state.meanwhile = Meanwhile::default();
    assert_eq!(case.start(rows), None);
    assert!(case.marked().is_empty());
}

#[test]
fn what_cannot_be_written_is_not_said() {
    use std::os::unix::fs::PermissionsExt;
    let mut case = case();
    case.closed_at(3_000.0);
    let path = case.folder.path().join("last-closed.json");
    std::fs::set_permissions(&path, PermissionsExt::from_mode(0o444)).expect("read-only");
    assert_eq!(case.start(vec![case.row("a", 4_000.0)]), None);
    assert!(case.marked().is_empty());
}

#[test]
fn a_time_after_the_clock_of_hermes_is_replaced() {
    let mut case = case();
    case.closed_at(NOW + 500.0);
    assert_eq!(case.start(vec![case.row("a", 4_000.0)]), None);
    assert_eq!(case.kept(), Some(Kept::at(NOW)));
}

#[test]
fn while_another_window_is_open_talaria_was_not_closed() {
    let mut case = case();
    case.closed_at(3_000.0);
    let other = case.file().enter();
    assert_eq!(case.start(vec![case.row("a", 4_000.0)]), None);
    assert!(case.marked().is_empty());
    drop(other);
    assert_eq!(case.kept(), Some(Kept::at(NOW)));
}

#[test]
fn the_mark_goes_when_the_session_is_opened() {
    let mut case = case();
    case.closed_at(3_000.0);
    let mut moved = case.row("b2", 4_100.0);
    moved["_lineage_root_id"] = json!("b");
    let line = case.start(vec![case.row("a", 4_000.0), moved]);
    assert!(line.is_some_and(|line| line.starts_with("\u{b7} 2 sessions ")));
    assert_eq!(case.marked(), ["a", "b", "b2"]);
    case.state.picker = Some(PickerState::new());
    show_in_picker(&mut case.state);

    case.state.opened = Some(session("b", false));
    opened(&mut case.state);
    assert_eq!(case.marked(), ["a"], "every id of it");
    forget(&mut case.state, &key("a"));
    assert!(case.marked().is_empty());
}

#[test]
fn a_session_opened_before_the_answer_has_no_mark() {
    let mut case = case();
    case.closed_at(3_000.0);
    let effects = case.arrive(vec![case.row("a", 4_000.0), case.row("b", 4_100.0)]);
    case.state.opened = Some(session("a", false));
    assert!(case.finish(effects).is_some());
    assert_eq!(case.marked(), ["b"]);
}

fn snapshot(link: FleetLinkState, works: &[&str]) -> FleetSnapshot {
    let mut snapshot = crate::fleet_attention::empty_snapshot();
    snapshot.link = link;
    let listed = ProfileStatus::Listed { truncated: false };
    snapshot.profiles = vec![("default".into(), listed)];
    snapshot.rows = works
        .iter()
        .map(|id| FleetRow {
            context: Default::default(),
            terminal_location: None,
            key: key(id),
            title: String::new(),
            model: None,
            source: None,
            started_at: None,
            message_count: 4,
            state: RowState::Working,
            state_since: 0.0,
            outcome: None,
            foreground: false,
            subscribed: false,
            stale: false,
            gone: false,
            unlisted: false,
            activity: None,
            cost_usd: None,
            backend: FleetBackend::Hermes,
            agent: None,
            occupancy: None,
            cost: None,
        })
        .collect();
    snapshot
}

fn with_fleet(case: &mut Case) {
    let home = case.folder.path().join("no-hermes");
    let config = crate::fleet::FleetConfig::default();
    let fleet = crate::fleet::FleetService::start_with_runs(
        home,
        "default".into(),
        config,
        case.folder.path().join("runs"),
        |_| {},
    );
    case.state.fleet_service = Some(fleet);
}

fn changed(state: &mut AppState, snapshot: FleetSnapshot) -> Vec<AppEffect> {
    state.fleet_snapshot = Some(Arc::new(snapshot));
    fleet_changed(state)
}

#[tokio::test]
async fn the_answer_waits_for_the_fleet_and_leaves_out_what_works() {
    let mut case = case();
    with_fleet(&mut case);
    case.closed_at(3_000.0);
    let effects = case.arrive(vec![case.row("a", 4_000.0), case.row("b", 4_100.0)]);
    assert!(effects.iter().any(|effect| matches!(
        effect,
        AppEffect::Meanwhile(work) if matches!(work.0, Todo::WaitForFleet)
    )));
    let connecting = snapshot(FleetLinkState::Connecting, &[]);
    assert!(changed(&mut case.state, connecting).is_empty());
    let connected = snapshot(FleetLinkState::Connected, &["b"]);
    let effects = changed(&mut case.state, connected.clone());
    let line = case.finish(effects);
    assert_eq!(
        line.as_deref(),
        Some("\u{b7} 1 session finished while Talaria was closed")
    );
    assert_eq!(case.marked(), ["a"]);
    assert!(changed(&mut case.state, connected).is_empty(), "only once");
    assert!(arrived(&mut case.state, Step(Came::Enough)).is_empty());
}

#[tokio::test]
async fn a_fleet_that_never_answers_does_not_keep_the_line_back() {
    let mut case = case();
    with_fleet(&mut case);
    case.closed_at(3_000.0);
    let effects = case.arrive(vec![case.row("a", 4_000.0)]);
    assert_eq!(own(&effects), 1);
    let effects = arrived(&mut case.state, Step(Came::Enough));
    assert!(case.finish(effects).is_some());
}

#[tokio::test]
async fn another_gateway_has_none_of_these_marks() {
    let mut case = case();
    case.closed_at(3_000.0);
    assert!(case.start(vec![case.row("a", 4_000.0)]).is_some());
    leave_host(&mut case.state);
    assert!(case.marked().is_empty());
    let effects = case.arrive(vec![case.row("a", 4_000.0)]);
    assert_eq!(own(&effects), 0, "an answer of the gateway that was left");
}

#[tokio::test]
async fn the_end_writes_the_time_and_what_was_seen() {
    let mut case = case();
    case.closed_at(3_000.0);
    case.start(vec![case.row("a", 4_000.0)]);
    close(&mut case.state).await;
    let kept = case.kept().expect("a time");
    assert!(kept.at >= NOW, "{kept:?}");
    let until = kept.seen["front"];
    assert!(until >= kept.at + WHOLE_SECOND, "{kept:?}");
    assert!(kept.busy.is_empty());

    // The clock of Hermes is only known to the second, so the end of the last turn can look later
    // than the end of Talaria.
    *case.state.meanwhile = Meanwhile::default();
    case.state.opened = Some(session("another", false));
    let mut answers = case.answers(vec![case.row("front", until), case.row("b", until)], None);
    answers[0].clock.at = until + 60.0;
    let came = Came::Answers {
        window: Arc::new(case.file().enter()),
        file: case.file(),
        answers,
    };
    let effects = update(&mut case.state, step(came));
    assert!(case.finish(effects).is_some());
    assert_eq!(case.marked(), ["b"]);
}

#[tokio::test]
async fn a_session_that_works_at_the_end_was_not_seen_at_rest() {
    let mut case = case();
    case.state.opened = Some(session("front", true));
    case.start(vec![case.row("a", 4_000.0)]);
    assert!(turn_running(&case.state));
    close(&mut case.state).await;
    let kept = case.kept().expect("a time");
    assert!(kept.seen.is_empty(), "{kept:?}");
}

#[tokio::test]
async fn an_end_before_the_answer_writes_nothing() {
    let mut case = case();
    close(&mut case.state).await;
    assert!(!case.folder.path().join("last-closed.json").exists());
}

#[test]
fn the_clock_of_hermes_is_never_ahead_and_knows_how_far_it_can_be_behind() {
    let clock = Clock::of_answer(Some(100.0), 99.0, 7.0, 7.5);
    assert_eq!((clock.at, clock.slack), (100.0, 1.5));
    assert_eq!(clock.now(10.0), 102.5);
    assert_eq!(clock.now(0.0), 100.0);
    let busy = Clock::of_answer(Some(100.0), 100.75, 7.0, 7.5);
    assert_eq!((busy.at, busy.slack), (100.75, 0.75));
    let silent = Clock::of_answer(None, 90.0, 7.0, 7.5);
    assert!(silent.at == 90.0 && silent.slack > 1e9);
}
