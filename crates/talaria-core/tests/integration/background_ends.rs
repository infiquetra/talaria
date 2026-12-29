//! Which ends of background work are news, what an alert says about them, and how one end gives
//! one alert.

use std::time::Duration;

use talaria_core::attention::{Alert, AlertKind, AttentionConfig, AttentionTracker};
use talaria_core::background::{
    BackgroundEffect, BackgroundEvent, BackgroundWork, EndAlerts, ListedProcess, ProcessId,
    WorkEnd, carry_over, program_of, reported_ends, update,
};
use talaria_core::side::RequestId;

const WALL: f64 = 1_792_700_000.0;

fn process(id: &str, status: &str) -> ListedProcess {
    ListedProcess {
        id: ProcessId(id.into()),
        command: "cargo test --workspace".into(),
        status_raw: status.into(),
        exit_code: None,
        started_epoch_s: Some(WALL - 40.0),
        exited_at_s: None,
        completion_reason: None,
        output_tail: None,
    }
}

fn ended(id: &str, code: i64, reason: &str, exited_at_s: f64) -> ListedProcess {
    ListedProcess {
        exit_code: Some(code),
        exited_at_s: Some(exited_at_s),
        completion_reason: Some(reason.into()),
        ..process(id, "exited")
    }
}

fn request(effects: &[BackgroundEffect]) -> RequestId {
    let request = effects.iter().find_map(|effect| match effect {
        BackgroundEffect::ListProcesses { request } => Some(*request),
        _ => None,
    });
    request.expect("a list was asked for")
}

/// A session in front, with a clock that starts at `WALL`.
fn front() -> BackgroundWork {
    let mut work = BackgroundWork::default();
    let clock = BackgroundEvent::Clock {
        now_ms: 0,
        wall_s: WALL,
    };
    let _ = update(&mut work, clock);
    work
}

/// One list, asked for and answered at this time.
fn list(work: &mut BackgroundWork, now_ms: u64, processes: Vec<ListedProcess>) -> Vec<WorkEnd> {
    let _ = update(
        work,
        BackgroundEvent::ForegroundChanged {
            foreground: false,
            now_ms,
        },
    );
    let clock = BackgroundEvent::Clock {
        now_ms,
        wall_s: WALL + now_ms as f64 / 1_000.0,
    };
    let _ = update(work, clock);
    let effects = update(
        work,
        BackgroundEvent::ForegroundChanged {
            foreground: true,
            now_ms,
        },
    );
    let request = request(&effects);
    let _ = update(
        work,
        BackgroundEvent::Listed {
            request,
            processes,
            now_ms,
        },
    );
    work.take_ends()
}

fn texts(ends: &[WorkEnd]) -> Vec<(&str, bool)> {
    ends.iter()
        .map(|end| (end.text.as_str(), end.failed))
        .collect()
}

#[test]
fn an_end_with_0_is_done_and_an_end_with_1_is_failed() {
    let mut work = front();
    let running = || vec![process("a", "running"), process("b", "running")];
    assert_eq!(list(&mut work, 1_000, running()), []);
    let over = vec![
        ended("a", 0, "exited", WALL + 5.0),
        ended("b", 1, "exited", WALL + 5.0),
    ];
    let ends = list(&mut work, 6_000, over.clone());
    assert_eq!(
        texts(&ends),
        [
            ("cargo test ended with 0", false),
            ("cargo test ended with 1", true)
        ]
    );
    assert_eq!(ends[0].ran, Some(Duration::from_secs(45)));
    assert_eq!(list(&mut work, 11_000, over), [], "told once");
}

#[test]
fn a_stopped_process_is_no_news() {
    let mut work = front();
    list(&mut work, 1_000, vec![process("a", "running")]);
    let ends = list(
        &mut work,
        6_000,
        vec![ended("a", -15, "killed", WALL + 5.0)],
    );
    assert_eq!(ends, [], "Hermes says that it was stopped");

    // It ended by the stop, and Hermes gives only a code.
    let mut work = front();
    list(&mut work, 1_000, vec![process("a", "running")]);
    let stop = BackgroundEvent::KillRequested {
        id: ProcessId("a".into()),
        now_ms: 2_000,
    };
    let _ = update(&mut work, stop);
    let ends = list(
        &mut work,
        6_000,
        vec![ended("a", 143, "exited", WALL + 5.0)],
    );
    assert_eq!(ends, []);

    let mut work = front();
    list(&mut work, 1_000, vec![process("a", "running")]);
    let _ = update(
        &mut work,
        BackgroundEvent::StopAllRequested { now_ms: 2_000 },
    );
    let ends = list(
        &mut work,
        6_000,
        vec![ended("a", 143, "exited", WALL + 5.0)],
    );
    assert_eq!(ends, []);
}

#[test]
fn what_was_over_when_the_session_was_opened_is_no_news() {
    let mut work = front();
    let over = || ended("a", 1, "exited", WALL - 5.0);
    assert_eq!(list(&mut work, 1_000, vec![over()]), []);
    assert_eq!(list(&mut work, 6_000, vec![over()]), []);
    // One that began and ended between two lists was never seen running.
    let ends = list(
        &mut work,
        11_000,
        vec![over(), ended("b", 2, "exited", WALL + 9.0)],
    );
    assert_eq!(texts(&ends), [("cargo test ended with 2", true)]);
}

#[test]
fn after_a_gap_only_an_end_of_the_last_minute_is_news() {
    for (exited, is_news) in [(WALL + 260.0, true), (WALL + 200.0, false)] {
        let mut before = front();
        list(&mut before, 1_000, vec![process("a", "running")]);
        let mut work = BackgroundWork::default();
        carry_over(&before, &mut work);
        let ends = list(&mut work, 300_000, vec![ended("a", 1, "exited", exited)]);
        assert_eq!(!ends.is_empty(), is_news, "{exited}");
    }
    // Without a time of its end nobody can say that it is new.
    let mut work = front();
    list(&mut work, 1_000, vec![process("a", "running")]);
    let untimed = ListedProcess {
        exited_at_s: None,
        ..ended("a", 1, "exited", 0.0)
    };
    assert_eq!(list(&mut work, 300_000, vec![untimed]), []);
}

#[test]
fn a_task_ends_or_fails_and_its_prompt_is_not_told() {
    for (answer, expected) in [
        ("It is done.", ("a background task ended", false)),
        ("error: no route", ("a background task failed", true)),
    ] {
        let mut work = front();
        let effects = update(
            &mut work,
            BackgroundEvent::BgCommand {
                text: "look at the secret plan".into(),
                now_ms: 1_000,
            },
        );
        let request = effects.iter().find_map(|effect| match effect {
            BackgroundEffect::StartBackground { request, .. } => Some(*request),
            _ => None,
        });
        let _ = update(
            &mut work,
            BackgroundEvent::BgAccepted {
                request: request.expect("a start"),
                task_id: "bg-1".into(),
                now_ms: 1_100,
            },
        );
        let completed = BackgroundEvent::BgCompleted {
            task_id: "bg-1".into(),
            text: answer.into(),
            now_ms: 31_000,
        };
        let _ = update(&mut work, completed.clone());
        let ends = work.take_ends();
        assert_eq!(texts(&ends), [expected]);
        assert_eq!(ends[0].ran, Some(Duration::from_secs(30)));
        let _ = update(&mut work, completed);
        assert_eq!(work.take_ends(), [], "told once");
    }
}

#[test]
fn an_alert_names_the_program_and_nothing_private() {
    for (command, expected) in [
        ("cargo test --workspace", "cargo test"),
        ("make", "make"),
        ("/home/person/bin/deploy --token abc", "deploy"),
        ("cd /home/person/secret && npm run build", "npm run"),
        ("API_KEY=abc cargo build", "cargo build"),
        ("API_KEY=\"a b; c\" cargo build", "cargo build"),
        ("sudo -u person rm x", "a background process"),
        ("python3 /home/person/train.py", "python3"),
        ("sleep 30; exit 1", "sleep"),
        ("ssh secret-host", "ssh"),
        ("curl https://example.org/?key=abc", "curl"),
        ("git push https://user:abc@example.org", "git push"),
        ("mail person@example.org", "mail"),
        ("bash -c 'curl example.org'", "bash"),
        ("\"/home/person/my program\" run", "a background process"),
        ("$HOME/run it", "a background process"),
        ("(cd secret; make)", "a background process"),
        ("tool \u{1b}]0;x\u{7}", "tool"),
        ("t\u{1b}[31mool run", "a background process"),
        ("tool a\u{202e}b", "tool"),
        ("", "a background process"),
    ] {
        assert_eq!(program_of(command), expected, "{command:?}");
    }
}

#[test]
fn a_report_of_hermes_names_its_processes() {
    let one = "[IMPORTANT: Background process proc_1 completed normally (exit code 0).\nCommand: x\nOutput:\n]";
    assert_eq!(reported_ends(one), ["proc_1"]);
    let two = format!(
        "[IMPORTANT: 2 background processes completed. Treat these results as one batch.]\n\n{one}\n\n[IMPORTANT: Background process proc_2 exited (exit code 1).\nCommand: y\nOutput:\n]"
    );
    assert_eq!(reported_ends(&two), ["proc_1", "proc_2"]);
    let watched = "[IMPORTANT: Background process proc_1 matched watch pattern \"x\".\nCommand: x]";
    assert_eq!(reported_ends(watched), Vec::<String>::new());
    assert_eq!(reported_ends("Hello"), Vec::<String>::new());
}

fn alert(text: &str) -> Alert {
    Alert {
        kind: AlertKind::Done,
        bell: true,
        desktop: true,
        speech: false,
        text: text.into(),
    }
}

#[test]
fn one_end_gives_one_alert_in_either_order() {
    let ids = || vec!["proc_1".to_owned()];
    // The list had the end first.
    let mut alerts = EndAlerts::default();
    alerts.told("proc_1");
    assert_eq!(alerts.turn_ended(ids(), |_| false, alert("turn")), None);
    // Another turn later still alerts.
    let later = alerts.turn_ended(Vec::new(), |_| false, alert("turn"));
    assert_eq!(later, Some(alert("turn")));

    // The turn was over first: the work alerts for both.
    let mut alerts = EndAlerts::default();
    assert_eq!(alerts.turn_ended(ids(), |_| true, alert("turn")), None);
    alerts.told("proc_1");
    assert_eq!(alerts.overdue(|_| false), None);

    // The work earns no alert, or its session is left, so the turn has its own again.
    let mut alerts = EndAlerts::default();
    assert_eq!(alerts.turn_ended(ids(), |_| true, alert("turn")), None);
    assert_eq!(alerts.overdue(|_| true), None, "it still runs");
    assert_eq!(alerts.overdue(|_| false), Some(alert("turn")));
    assert_eq!(alerts.overdue(|_| false), None);

    // No list will say how it went.
    let mut alerts = EndAlerts::default();
    let turn = alerts.turn_ended(ids(), |_| false, alert("turn"));
    assert_eq!(turn, Some(alert("turn")));
}

#[test]
fn the_lists_and_the_shortest_time_count_as_for_a_turn() {
    let tracker = AttentionTracker::new(AttentionConfig {
        bell: vec![AlertKind::Failed],
        desktop: vec![AlertKind::Done, AlertKind::Failed],
        speech: Vec::new(),
        done_after: Duration::from_secs(20),
    });
    let end = |failed, seconds: Option<u64>| WorkEnd {
        id: "a".into(),
        failed,
        text: "make ended".into(),
        ran: seconds.map(Duration::from_secs),
    };
    let done = tracker.work_ended(&end(false, Some(20))).expect("an alert");
    assert_eq!(
        (done.kind, done.bell, done.desktop, done.speech),
        (AlertKind::Done, false, true, false)
    );
    assert_eq!(tracker.work_ended(&end(false, Some(19))), None);
    assert_eq!(tracker.work_ended(&end(false, None)), None);
    let failed = tracker.work_ended(&end(true, Some(1))).expect("an alert");
    assert!(failed.bell && failed.desktop);
    assert_eq!(failed.kind, AlertKind::Failed);
}
