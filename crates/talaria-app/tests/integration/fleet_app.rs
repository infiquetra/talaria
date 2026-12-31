//! Configuration notices and the interactive launch's fleet attach.

use crate::directory_drive;
use crate::mock_gateway;

use std::time::{Duration, Instant};

use directory_drive::{Log, Probe, Rig, eventually, locked};
use mock_gateway::StandaloneGateway;
use talaria_app::app::{UserAction, run};
use talaria_app::config::parse;
use talaria_app::fleet::{
    FleetConfig, FleetService, ForegroundReport, attaches_after_first_frame, foreground_reports,
};
use talaria_app::launch::StartMode;
use talaria_core::fleet::{RowKey, SubscribedTurn, SubscribedView};

const RUN: &str = "00000000000000000000000001";
const CALL: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn parked_run(root: &std::path::Path, cause: &str) -> std::path::PathBuf {
    use serde_json::json;
    let path = root.join(RUN);
    std::fs::create_dir_all(path.join("resolutions")).unwrap();
    std::fs::write(
        path.join("manifest.json"),
        include_bytes!("../../../talaria-workflow/tests/data/runner/folders/manifest.json"),
    )
    .unwrap();
    let lines = [
        json!({"t":"run_started","run_id":RUN,"script_sha256":"b".repeat(64)}),
        json!({"t":"call_intent","key":CALL,"attempt":0,"label":"review",
            "call_id":{"digest":"1".repeat(64),"occurrence":0},"phase":null,"workflow_path":[],
            "launch":{"profile":"fixture","model":"model","toolsets":[],"skills":[]},
            "request_id":format!("wf:fixture:{CALL}")}),
        json!({"t":"call_attention","key":CALL,"attempt":0,"episode":0,"cause":cause,
            "turn":null,"admission_id":null,"execution_generation":null,"detail":"needs review"}),
    ];
    let mut journal = Vec::new();
    for (index, mut record) in lines.into_iter().enumerate() {
        record["v"] = json!(1);
        record["seq"] = json!(index + 1);
        record["at_ms"] = json!(1000 + index);
        serde_json::to_writer(&mut journal, &record).unwrap();
        journal.push(b'\n');
    }
    std::fs::write(path.join("journal.jsonl"), journal).unwrap();
    path
}

#[tokio::test]
async fn one_shot_counts_parked_calls_before_the_first_connection_closes() {
    // Only the child sees this runs directory. Other tests can use their own fleet concurrently.
    if std::env::var_os("TALARIA_FLEET_TEST_CHILD").is_none() {
        let runs = tempfile::tempdir().unwrap();
        parked_run(runs.path(), "stopped");
        std::fs::create_dir(runs.path().join("broken")).unwrap();
        std::fs::write(runs.path().join("broken/manifest.json"), b"{").unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "fleet_app::one_shot_counts_parked_calls_before_the_first_connection_closes",
                "--nocapture",
            ])
            .env("TALARIA_FLEET_TEST_CHILD", "1")
            .env("TALARIA_RUNS_DIR", runs.path())
            .output()
            .unwrap();
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let _gateway = StandaloneGateway::start(home.path());
    let cfg = FleetConfig {
        only_profile: Some("fixture".into()),
        ..FleetConfig::default()
    };
    let snapshot = talaria_app::fleet::list_once(home.path(), &cfg)
        .await
        .unwrap();
    assert_eq!(
        snapshot.counts.needs_you_items, 1,
        "parked call counts in the first snapshot"
    );
    assert_eq!(snapshot.queue.len(), 1);
    assert_eq!(snapshot.runs.len(), 2);
    let run = snapshot.runs.iter().find(|r| r.run_id == RUN).unwrap();
    assert_eq!(
        (run.status.as_str(), run.parked, run.agents_total_known),
        ("parked", 1, 1)
    );
    assert!(
        snapshot
            .runs
            .iter()
            .any(|r| r.status == "unreadable" && r.run_id == "broken")
    );
    let call = snapshot.queue[0].parked().unwrap().clone();
    assert!(call.stopped);
    assert_eq!(call.label, "review");
    assert_eq!(call.key, CALL);

    use talaria_app::app::{AppEffect, AppMessage, AppState, update};
    use talaria_app::fleet::FleetNotice;
    use talaria_core::fleet_view::FleetViewInput;
    let mut app = AppState::new("triage");
    let key = run.key();
    update(
        &mut app,
        AppMessage::Fleet(FleetNotice::Changed(snapshot.into())),
    );
    assert_eq!(app.view().fleet_counts.needs_you, 1);
    let next = update(&mut app, AppMessage::AttentionNext);
    assert!(
        next.iter()
            .any(|e| matches!(e,AppEffect::OpenFleetViewAt(at) if at == &key))
    );
    update(&mut app, AppMessage::FleetOpenAt(key));
    assert_eq!(app.fleet.as_ref().unwrap().parked_call(), Some(&call));
    let answer = update(
        &mut app,
        AppMessage::User(UserAction::Fleet(FleetViewInput::Text('u'))),
    );
    assert!(answer.iter().any(|effect| matches!(
        effect,
        AppEffect::PublishParked(target, talaria_core::fleet::ParkedAnswer::UseReply)
            if target.as_ref() == &call
    )));
    assert!(app.fleet.as_ref().unwrap().parked_answer_sent());
    update(
        &mut app,
        AppMessage::ParkedPublished {
            call: Box::new(call),
            result: Err("Could not publish the answer.".into()),
        },
    );
    assert!(!app.fleet.as_ref().unwrap().parked_answer_sent());
    update(
        &mut app,
        AppMessage::User(UserAction::Fleet(FleetViewInput::Escape)),
    );
    let open = update(
        &mut app,
        AppMessage::User(UserAction::Fleet(FleetViewInput::Enter)),
    );
    let path = talaria_workflow::runner::runs_dir(None).join(RUN);
    assert!(
        open.iter()
            .any(|e| matches!(e, AppEffect::WorkflowOpen(target) if target == &path))
    );
    assert!(app.fleet.is_none());
}

#[tokio::test]
async fn a_journal_attempt_gap_is_unreadable_and_cannot_receive_an_answer() {
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let _gateway = StandaloneGateway::start(home.path());
    let path = parked_run(root.path(), "stopped");
    let journal = path.join("journal.jsonl");
    let mut records = std::fs::read_to_string(&journal).unwrap();
    let last = records.trim_end().rfind('\n').unwrap() + 1;
    let mut attention: serde_json::Value = serde_json::from_str(&records[last..]).unwrap();
    attention["attempt"] = serde_json::json!(1);
    records.truncate(last);
    std::fs::write(&journal, format!("{records}{attention}\n")).unwrap();
    let handle = FleetService::start_with_runs(
        home.path().into(),
        "fixture".into(),
        FleetConfig::default(),
        root.path().into(),
        |_| {},
    );
    eventually("damaged workflow", || handle.snapshot().runs.len() == 1).await;
    let snapshot = handle.snapshot();
    assert_eq!(snapshot.runs[0].status, "unreadable");
    assert!(snapshot.queue.is_empty());
    assert_eq!(
        std::fs::read_dir(path.join("resolutions")).unwrap().count(),
        0
    );
    handle.close().await;
}

#[tokio::test]
async fn local_fleet_projects_a_live_paused_run_as_one_row() {
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let _gateway = StandaloneGateway::start(home.path());
    let path = parked_run(root.path(), "stopped");
    let journal = path.join("journal.jsonl");
    let records = std::fs::read_to_string(&journal).unwrap();
    let start = records.lines().take(2).collect::<Vec<_>>().join("\n");
    std::fs::write(&journal, format!("{start}\n")).unwrap();
    let lock = std::fs::File::create(path.join("run.lock")).unwrap();
    lock.lock().unwrap();
    talaria_workflow::progress::RunControl::request_pause_in(&path, 2000).unwrap();
    let handle = FleetService::start_with_runs(
        home.path().into(),
        "fixture".into(),
        FleetConfig::scaled_for_tests(),
        root.path().into(),
        |_| {},
    );
    eventually("paused workflow", || handle.snapshot().runs.len() == 1).await;
    let snapshot = handle.snapshot();
    let run = &snapshot.runs[0];
    assert!(run.paused);
    assert_eq!(run.status, "running");
    assert_eq!(run.agents_finished, 0);
    assert_eq!(run.agents_total_known, 1);
    assert!(snapshot.queue.is_empty());
    assert!(!snapshot.rows.iter().any(|row| row.key == run.key()));
    std::fs::write(&journal, records).unwrap();
    eventually("same run needs attention", || {
        handle.snapshot().counts.needs_you_items == 1
    })
    .await;
    assert_eq!(handle.snapshot().runs.len(), 1);
    handle.close().await;
}

#[tokio::test]
async fn cold_scan_and_publication_refresh_share_the_same_parked_identity() {
    use talaria_core::fleet::ParkedAnswer;
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let _gateway = StandaloneGateway::start(home.path());
    let handle = FleetService::start_with_runs(
        home.path().into(),
        "fixture".into(),
        FleetConfig::scaled_for_tests(),
        root.path().into(),
        |_| {},
    );
    eventually("initial listing", || {
        matches!(
            handle.snapshot().link,
            talaria_app::fleet::FleetLinkState::Connected
        )
    })
    .await;
    assert!(handle.snapshot().runs.is_empty());
    let path = parked_run(root.path(), "unknown");
    eventually("cold scan sees the parked call", || {
        handle.snapshot().queue.iter().any(|n| n.parked().is_some())
    })
    .await;
    let call = handle
        .snapshot()
        .queue
        .iter()
        .find_map(|item| item.parked())
        .unwrap()
        .clone();
    assert!(!call.stopped);
    let answers = path.join("resolutions");
    assert!(
        handle
            .answer_parked(call.clone(), ParkedAnswer::UseReply)
            .await
            .unwrap()
            .is_err()
    );
    assert_eq!(std::fs::read_dir(&answers).unwrap().count(), 0);
    let mut wrong = call.clone();
    wrong.episode += 1;
    assert!(
        handle
            .answer_parked(wrong, ParkedAnswer::Abort)
            .await
            .unwrap()
            .is_err()
    );
    assert_eq!(std::fs::read_dir(&answers).unwrap().count(), 0);
    let receipt = handle
        .answer_parked(call, ParkedAnswer::Fail)
        .await
        .unwrap()
        .unwrap();
    assert!(receipt.contains("published"), "{receipt}");
    let file = answers.join(format!("{CALL}.0.0.json"));
    let data = std::fs::read(file).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&data).unwrap(),
        serde_json::json!({"v":1,"key":CALL,"attempt":0,"episode":0,"resolution":"fail"})
    );
    assert_eq!(handle.snapshot().counts.needs_you_items, 0);
    assert_eq!(
        handle.snapshot().runs[0].parked,
        1,
        "publication alone cannot settle the journal"
    );
    handle.close().await;
}

#[tokio::test]
async fn another_operator_wins_the_parked_call_and_the_fleet_refreshes() {
    use talaria_core::fleet::ParkedAnswer;
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let _gateway = StandaloneGateway::start(home.path());
    let path = parked_run(root.path(), "stopped");
    let handle = FleetService::start_with_runs(
        home.path().into(),
        "fixture".into(),
        FleetConfig::default(),
        root.path().into(),
        |_| {},
    );
    eventually("parked item", || {
        handle.snapshot().counts.needs_you_items == 1
    })
    .await;
    let call = handle.snapshot().queue[0].parked().unwrap().clone();
    talaria_workflow::runner::answer_parked(
        root.path(),
        path.to_str().unwrap(),
        CALL,
        0,
        0,
        talaria_workflow::journal::Resolution::UseReply,
    )
    .unwrap();
    let notice = handle
        .answer_parked(call, ParkedAnswer::Fail)
        .await
        .unwrap()
        .unwrap();
    assert!(notice.contains("already answered"), "{notice}");
    assert_eq!(handle.snapshot().counts.needs_you_items, 0);
    let file = path.join("resolutions").join(format!("{CALL}.0.0.json"));
    let answer: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(answer["resolution"], "use_reply");
    handle.close().await;
}

#[tokio::test]
async fn app_wiring_and_config() {
    let loaded = parse(
        "[fleet]\nenabled = \"yes\"\nhot_poll_ms = 50\ncold_poll_ms = 999999\nbackstop_s = 1\n",
    );
    let notices = loaded.notices.join("\n");
    assert!(
        notices.contains("[fleet] enabled must be true or false; using true."),
        "{notices}"
    );
    assert!(
        notices
            .contains("[fleet] hot_poll_ms must be a whole number from 1000 to 10000; using 1000."),
        "{notices}"
    );
    assert!(
        notices.contains(
            "[fleet] cold_poll_ms must be a whole number from 2000 to 30000; using 30000."
        ),
        "{notices}"
    );
    assert!(
        notices.contains("[fleet] backstop_s must be a whole number from 10 to 300; using 10."),
        "{notices}"
    );
    assert!(loaded.config.fleet.enabled);
    assert_eq!(loaded.config.fleet.hot_poll, Duration::from_millis(1000));
    assert_eq!(loaded.config.fleet.cold_poll, Duration::from_millis(30_000));
    assert_eq!(loaded.config.fleet.backstop, Duration::from_secs(10));

    let chosen = parse("[fleet]\nenabled = false\nhot_poll_ms = 1500\n");
    assert!(chosen.notices.is_empty(), "{:?}", chosen.notices);
    assert!(!chosen.config.fleet.enabled);
    assert_eq!(chosen.config.fleet.hot_poll, Duration::from_millis(1500));

    let defaults = FleetConfig::default();
    assert!(defaults.enabled);
    assert_eq!(defaults.hot_poll, Duration::from_secs(2));
    assert_eq!(defaults.cold_poll, Duration::from_secs(4));
    assert_eq!(defaults.backstop, Duration::from_secs(30));
    assert_eq!(defaults.roster_gap, Duration::from_secs(3));
    assert_eq!(defaults.liveness_gap, Duration::from_secs(1));
    assert_eq!(defaults.coalesce, Duration::from_millis(250));
    assert_eq!(defaults.call_timeout, Duration::from_secs(10));
    assert_eq!(defaults.max_in_flight, 8);
    assert_eq!(defaults.suspect_in_flight, 2);
    let scaled = FleetConfig::scaled_for_tests();
    assert_eq!(scaled.hot_poll, Duration::from_millis(100));
    assert_eq!(scaled.cold_poll, Duration::from_millis(200));
    assert_eq!(scaled.backstop, Duration::from_millis(1500));
    assert_eq!(scaled.coalesce, Duration::from_micros(12_500));
    assert_eq!(scaled.max_in_flight, 8);

    let home = tempfile::tempdir().expect("a temporary home");
    let gateway = StandaloneGateway::start(home.path());
    assert_eq!(
        gateway.websocket_connections(),
        0,
        "no fleet connection before the first frame"
    );
    assert!(
        !attaches_after_first_frame(true, true),
        "print mode does not attach"
    );
    assert!(
        !attaches_after_first_frame(false, false),
        "a disabled setting does not attach"
    );
    let handle = FleetService::start_with_runs(
        home.path().to_path_buf(),
        "fixture".into(),
        FleetConfig::default(),
        home.path().join("runs"),
        |_| {},
    );
    let started = Instant::now();
    handle.close().await;
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "close returns within 200 ms when the mock never answers"
    );
    assert_eq!(
        gateway
            .ticket_records()
            .iter()
            .filter(|ticket| ticket.scope == "host")
            .count(),
        0,
        "print mode mints no host ticket"
    );
    assert!(
        attaches_after_first_frame(false, true),
        "an interactive launch with the fleet enabled attaches after the first frame"
    );
}

fn view(turn: SubscribedTurn) -> SubscribedView {
    SubscribedView {
        turn,
        needs: Vec::new(),
        activity: None,
        cost_usd: None,
        model: None,
        title: None,
    }
}

fn row(session: &str) -> RowKey {
    RowKey {
        profile: "fixture".into(),
        session_id: session.into(),
    }
}

#[test]
fn foreground_reports_follow_the_view_and_the_switch() {
    let running = view(SubscribedTurn::Running { started_at: None });
    let idle = view(SubscribedTurn::Idle);
    let first = (row("s1"), running.clone());
    assert_eq!(
        foreground_reports(None, Some(&first)),
        vec![
            ForegroundReport::Foreground(Some(row("s1"))),
            ForegroundReport::Subscribed(row("s1"), running.clone()),
        ],
        "the first foreground session is named and reported"
    );
    assert!(
        foreground_reports(Some(&first), Some(&first)).is_empty(),
        "an unchanged view sends nothing"
    );
    let changed = (row("s1"), idle.clone());
    assert_eq!(
        foreground_reports(Some(&first), Some(&changed)),
        vec![ForegroundReport::Subscribed(row("s1"), idle.clone())],
        "a changed view is sent once"
    );
    let switched = (row("s2"), running.clone());
    assert_eq!(
        foreground_reports(Some(&changed), Some(&switched)),
        vec![
            ForegroundReport::Foreground(Some(row("s2"))),
            ForegroundReport::Unsubscribed(row("s1")),
            ForegroundReport::Subscribed(row("s2"), running),
        ],
        "a switch names the new foreground and lets the old one go"
    );
}

/// Run one interactive launch with these fleet settings until the session opens and `hold`
/// returns, then quit. Returns the screen log and how long the loop took to finish after quit.
async fn launch_once(
    rig: &Rig,
    fleet: Option<FleetConfig>,
    hold: impl Fn(&StandaloneGateway) -> bool,
) -> (Log, Duration) {
    let log = Log::default();
    let mut screen = Probe { log: log.clone() };
    let mut setup = rig.setup();
    setup.fleet = fleet;
    let (inputs, receiver) = tokio::sync::mpsc::unbounded_channel();
    let mut quit_at = None;
    let script = async {
        let opened = log.clone();
        eventually("the session to open", move || {
            locked(&opened).session.is_some()
        })
        .await;
        eventually("the fleet condition", || hold(&rig.gateway)).await;
        quit_at = Some(Instant::now());
        inputs.send(UserAction::Quit).expect("the loop is running");
    };
    let _ = tokio::join!(
        run(rig.launch(StartMode::New), setup, &mut screen, receiver),
        script
    );
    let after = quit_at.map(|at| at.elapsed()).unwrap_or_default();
    (log, after)
}

fn host_tickets(gateway: &StandaloneGateway) -> Vec<Instant> {
    gateway
        .ticket_records()
        .into_iter()
        .filter(|ticket| ticket.scope == "host")
        .map(|ticket| ticket.at)
        .collect()
}

#[tokio::test]
async fn the_interactive_launch_runs_the_fleet_after_its_first_frame() {
    let rig = Rig::start();
    // The fleet reads never answer, so a close that waited for them would take 10 s.
    for profile in ["default", "fixture"] {
        rig.gateway
            .set_silent_profile(profile, "session.active_list", true);
    }
    let (log, after_quit) = launch_once(&rig, Some(FleetConfig::default()), |gateway| {
        !host_tickets(gateway).is_empty()
            && gateway
                .requests("session.active_list")
                .iter()
                .any(|seen| seen.params["profile"] == "fixture")
    })
    .await;
    let first_frame = locked(&log).draw_at[0];
    let tickets = host_tickets(&rig.gateway);
    assert_eq!(tickets.len(), 1, "one host-scoped fleet ticket");
    assert!(
        tickets.iter().all(|at| *at >= first_frame),
        "no fleet ticket before the first frame"
    );
    assert!(locked(&log).restored, "the loop finished");
    assert!(
        after_quit < Duration::from_secs(3),
        "quitting does not wait for the fleet reads: {after_quit:?}"
    );

    let quiet = Rig::start();
    let (log, _) = launch_once(&quiet, None, |_| true).await;
    assert!(locked(&log).restored, "the loop finished");
    assert!(
        host_tickets(&quiet.gateway).is_empty(),
        "a launch without the fleet mints no host ticket"
    );
    assert!(
        !attaches_after_first_frame(true, true),
        "print mode does not run the fleet"
    );
}
