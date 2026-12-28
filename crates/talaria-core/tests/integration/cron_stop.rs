use crate::cron_support as support;

use std::time::{Duration, Instant};

use talaria_core::cron::{
    CronAction, CronBody, CronEffect, CronInput, CronKey, CronOpen, CronState, JobFailure, JobRow,
    ListReply, RestFailure, RunRow, RunStatus, run_status, run_status_text, update, view,
};

const ID: &str = "a1b2c3d4e5f6";

struct Screen {
    state: CronState,
    now: Instant,
}

impl Screen {
    fn send(&mut self, input: CronInput) -> Vec<CronEffect> {
        update(&mut self.state, input, self.now, support::WALL)
    }
    fn act(&mut self, action: CronAction) -> Vec<CronEffect> {
        self.send(CronInput::Key(CronKey::Action(action)))
    }
    fn char(&mut self, ch: char) -> Vec<CronEffect> {
        self.send(CronInput::Key(CronKey::Char(ch)))
    }
    /// The list came, and with it Hermes's word on what runs.
    fn listed(&mut self, seq: u64, job: JobRow) -> Vec<CronEffect> {
        self.send(CronInput::Listed {
            seq,
            result: Ok(ListReply {
                jobs: vec![job],
                warning: None,
            }),
        })
    }
    fn live(&mut self, seq: u64, ids: &[&str]) -> Vec<CronEffect> {
        self.send(CronInput::LiveLoaded {
            seq,
            result: Ok(Some(ids.iter().map(|id| (*id).to_owned()).collect())),
        })
    }
    fn answer(&mut self, result: Result<bool, JobFailure>) -> Vec<CronEffect> {
        self.send(CronInput::StopAnswered {
            job_id: ID.into(),
            result,
        })
    }
    fn notice(&self) -> String {
        view(&self.state, support::WALL).notice.unwrap_or_default()
    }
    fn question(&self) -> Option<String> {
        view(&self.state, support::WALL).question
    }
    fn state_text(&self) -> String {
        match view(&self.state, support::WALL).body {
            CronBody::List(list) => list.rows[0].state.clone(),
            other => panic!("not a list: {other:?}"),
        }
    }
    fn hints(&self) -> String {
        view(&self.state, support::WALL).hints
    }
}

fn job(last: Option<&str>) -> JobRow {
    let mut job = support::job(ID, "daily digest", "scheduled");
    job.next_run_at = Some("2026-10-24T09:00:00+00:00".into());
    job.last_status = last.map(str::to_owned);
    job.last_run_at = last.map(|_| "2026-10-23T08:59:00+00:00".into());
    job
}

fn live_seq(effects: &[CronEffect]) -> Option<u64> {
    effects.iter().find_map(|effect| match effect {
        CronEffect::LiveRuns { seq } => Some(*seq),
        _ => None,
    })
}

fn stops(effects: &[CronEffect]) -> usize {
    effects
        .iter()
        .filter(|effect| matches!(effect, CronEffect::StopRun { job_id } if job_id == ID))
        .count()
}

fn first_live(rest: Result<(), String>) -> (Screen, Option<u64>) {
    let mut screen = Screen {
        state: CronState::new("fixture".into(), rest),
        now: support::clock(),
    };
    let effects = screen.send(CronInput::Open(CronOpen::List));
    let effects = screen.listed(support::list_seq(&effects), job(None));
    let seq = live_seq(&effects);
    (screen, seq)
}

fn live_screen() -> Screen {
    let (mut screen, seq) = first_live(Ok(()));
    screen.live(seq.expect("asks which jobs run"), &[ID]);
    screen
}

#[test]
fn a_running_job_is_shown_and_asked_about_before_it_is_stopped() {
    let mut screen = live_screen();
    assert_eq!(screen.state_text(), "running now");
    assert!(screen.hints().contains("Ctrl+X stop run"));
    assert_eq!(stops(&screen.act(CronAction::StopRun)), 0);
    assert_eq!(
        screen.question().as_deref(),
        Some("Stop the running job daily digest? Its schedule stays as it is.  y stop · n cancel")
    );
    assert_eq!(stops(&screen.char('n')), 0);
    assert_eq!(screen.question(), None);

    screen.act(CronAction::StopRun);
    let effects = screen.char('y');
    assert_eq!(stops(&effects), 1);
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, CronEffect::SetPaused { .. })),
        "the schedule is not touched"
    );
    assert_eq!(screen.state_text(), "stopping…");
}

#[test]
fn a_job_that_does_not_run_is_looked_at_once_more() {
    let (mut screen, seq) = first_live(Ok(()));
    screen.live(seq.expect("asks which jobs run"), &[]);
    assert!(screen.hints().contains("Ctrl+T run now"));
    let effects = screen.act(CronAction::StopRun);
    let seq = live_seq(&effects).expect("looks again");
    assert_eq!(screen.question(), None);
    let effects = screen.live(seq, &[]);
    assert_eq!(stops(&effects), 0);
    assert_eq!(screen.question(), None);
    assert_eq!(screen.notice(), "daily digest is not running.");

    let effects = screen.act(CronAction::StopRun);
    screen.live(live_seq(&effects).unwrap(), &[ID]);
    assert!(screen.question().unwrap().starts_with("Stop the running"));
}

#[test]
fn a_question_never_comes_up_after_another_key() {
    let (mut screen, seq) = first_live(Ok(()));
    screen.live(seq.expect("asks which jobs run"), &[]);
    let effects = screen.act(CronAction::StopRun);
    screen.char('d');
    screen.live(live_seq(&effects).unwrap(), &[ID]);
    assert_eq!(screen.question(), None);
}

#[test]
fn a_stopped_run_is_said_when_hermes_reports_it() {
    let mut screen = live_screen();
    screen.act(CronAction::StopRun);
    screen.char('y');
    screen.answer(Ok(true));
    assert_eq!(
        screen.notice(),
        "Hermes stops the run of daily digest at its next check."
    );
    assert_eq!(screen.state_text(), "stopping…");
    screen.act(CronAction::StopRun);
    assert_eq!(screen.question(), None, "one request is enough");

    screen.now += Duration::from_secs(2);
    let effects = screen.send(CronInput::Tick);
    let effects = screen.live(live_seq(&effects).expect("looks again soon"), &[ID]);
    assert!(!effects.iter().any(|e| matches!(e, CronEffect::List { .. })));
    assert_eq!(screen.state_text(), "stopping…");

    screen.now += Duration::from_secs(2);
    let effects = screen.send(CronInput::Tick);
    let effects = screen.live(live_seq(&effects).expect("looks again soon"), &[]);
    let seq = support::list_seq(&effects);
    screen.listed(seq, job(Some("cancelled")));
    assert_eq!(screen.notice(), "The run of daily digest was stopped.");
    let CronBody::List(list) = view(&screen.state, support::WALL).body else {
        panic!("a list");
    };
    assert!(
        list.rows[0].last_run.starts_with("stopped"),
        "{:?}",
        list.rows[0]
    );
    assert!(list.rows[0].state.starts_with("next"), "{:?}", list.rows[0]);
}

#[test]
fn a_run_that_ended_by_itself_is_not_called_stopped() {
    let mut screen = live_screen();
    screen.act(CronAction::StopRun);
    screen.char('y');
    screen.answer(Ok(true));
    screen.now += Duration::from_secs(2);
    let effects = screen.send(CronInput::Tick);
    let effects = screen.live(live_seq(&effects).unwrap(), &[]);
    screen.listed(support::list_seq(&effects), job(Some("ok")));
    assert_eq!(
        screen.notice(),
        "The run of daily digest ended before Hermes stopped it."
    );
}

#[test]
fn nothing_running_and_failures_are_said() {
    for (answer, expected) in [
        (
            Ok(false),
            "Nothing was running: daily digest had no run to stop.",
        ),
        (
            Err(JobFailure::NoRoute),
            "This Hermes is too old to stop a running scheduled job.",
        ),
        (
            Err(JobFailure::Gone),
            "daily digest is no longer in profile fixture.",
        ),
        (
            Err(JobFailure::Refused("not now".into())),
            "Hermes did not stop daily digest: not now.",
        ),
        (
            Err(JobFailure::Rest(RestFailure::Unknown)),
            "Talaria lost the reply, so the run of daily digest may or may not stop.",
        ),
    ] {
        let mut screen = live_screen();
        screen.act(CronAction::StopRun);
        screen.char('y');
        let effects = screen.answer(answer);
        assert_eq!(stops(&effects), 0, "never sent again by itself");
        assert_eq!(screen.notice(), expected);
        assert_ne!(screen.state_text(), "stopping…");
    }
}

#[test]
fn a_run_started_here_can_be_stopped_before_the_list_knows() {
    let (mut screen, seq) = first_live(Ok(()));
    screen.live(seq.expect("asks which jobs run"), &[]);
    screen.act(CronAction::RunNow);
    screen.char('y');
    screen.act(CronAction::StopRun);
    assert!(screen.question().unwrap().starts_with("Stop the running"));
    screen.char('y');
    screen.answer(Ok(false));
    assert_eq!(
        screen.notice(),
        "Nothing was running yet: Hermes has not started this run of daily digest. Try again in a moment."
    );
}

#[test]
fn without_the_routes_stopping_says_so() {
    let (mut screen, seq) = first_live(Err("no address".into()));
    assert_eq!(seq, None);
    assert!(screen.act(CronAction::StopRun).is_empty());
    assert_eq!(
        screen.notice(),
        "Stopping a run needs Hermes's dashboard routes, which are not available here: no address."
    );
}

#[test]
fn a_run_that_ends_is_noticed_without_a_word_from_hermes() {
    let mut screen = live_screen();
    screen.now += Duration::from_secs(10);
    let effects = screen.send(CronInput::Tick);
    let effects = screen.live(live_seq(&effects).expect("looks again"), &[]);
    assert_eq!(stops(&effects), 0);
    assert!(screen.state_text().starts_with("next"));
    screen.now += Duration::from_secs(10);
    let effects = screen.send(CronInput::Tick);
    assert_eq!(
        live_seq(&effects),
        None,
        "nothing runs, so nothing to look at"
    );
}

#[test]
fn a_hermes_that_does_not_say_what_runs_can_still_be_asked() {
    let (mut screen, seq) = first_live(Ok(()));
    screen.send(CronInput::LiveLoaded {
        seq: seq.expect("asks which jobs run"),
        result: Ok(None),
    });
    let effects = screen.act(CronAction::StopRun);
    screen.send(CronInput::LiveLoaded {
        seq: live_seq(&effects).unwrap(),
        result: Ok(None),
    });
    assert!(screen.question().unwrap().starts_with("Stop the running"));
}

#[test]
fn stopped_runs_have_their_own_word_in_the_history() {
    let run = |source: &str, title: &str, outcome: Option<&str>| RunRow {
        id: "r1".into(),
        source: source.into(),
        title: Some(title.into()),
        preview: None,
        started_at: Some(1.0),
        ended_at: Some(2.0),
        end_reason: None,
        input_tokens: 0,
        output_tokens: 0,
        message_count: 0,
        tool_call_count: 0,
        model: None,
        is_active: false,
        scheduler_owned: false,
        outcome: outcome.map(str::to_owned),
    };
    for row in [
        run("cron", "CANCELLED · digest", Some("cancelled")),
        run("cron_output", "CANCELLED · digest", None),
    ] {
        assert_eq!(run_status(&row), RunStatus::Stopped);
        assert_eq!(run_status_text(&run_status(&row)), "stopped");
    }
    assert_ne!(
        run_status(&run("cron", "digest", Some("completed"))),
        RunStatus::Stopped
    );
}
