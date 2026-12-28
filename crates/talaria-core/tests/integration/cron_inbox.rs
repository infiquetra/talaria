use crate::cron_support as support;

use std::time::{Duration, Instant};

use talaria_core::cron::{
    CallFailure, CronAction, CronBody, CronEffect, CronInput, CronKey, CronOpen, CronState,
    DeliveryTarget, FormField, FormView, InboxFailure, InboxItem, InboxReply, InboxRowView,
    InboxView, JobFailure, ListReply, RestFailure, update, view,
};

const JOB: &str = "a1b2c3d4e5f6";

struct Screen {
    state: CronState,
    now: Instant,
}

/// What was asked of Hermes about the Inbox: the lists, and the marks.
fn lists(effects: &[CronEffect]) -> Vec<u64> {
    let seq = |effect: &CronEffect| match effect {
        CronEffect::InboxList { seq } => Some(*seq),
        _ => None,
    };
    effects.iter().filter_map(seq).collect()
}

fn marks(effects: &[CronEffect]) -> Vec<(String, bool)> {
    let mark = |effect: &CronEffect| match effect {
        CronEffect::InboxRead { session_id, read } => Some((session_id.clone(), *read)),
        _ => None,
    };
    effects.iter().filter_map(mark).collect()
}

fn run(id: &str, unread: bool) -> InboxItem {
    InboxItem {
        session_id: id.into(),
        job_id: JOB.into(),
        job_name: format!("job {id}"),
        delivered_at: (support::WALL - 300) as f64,
        preview: format!("result of {id}"),
        unread,
        running: false,
    }
}

fn inbox(items: Vec<InboxItem>) -> InboxReply {
    let unread_count = items.iter().filter(|item| item.unread).count() as u64;
    InboxReply {
        items,
        unread_count,
    }
}

fn refused(message: &str) -> InboxFailure {
    InboxFailure::Call(CallFailure::Rpc {
        code: 5000,
        message: message.into(),
    })
}

impl Screen {
    fn send(&mut self, input: CronInput) -> Vec<CronEffect> {
        update(&mut self.state, input, self.now, support::WALL)
    }
    fn key(&mut self, key: CronKey) -> Vec<CronEffect> {
        self.send(CronInput::Key(key))
    }
    fn act(&mut self, action: CronAction) -> Vec<CronEffect> {
        self.key(CronKey::Action(action))
    }
    fn wait(&mut self, millis: u64) -> Vec<CronEffect> {
        self.now += Duration::from_millis(millis);
        self.send(CronInput::Tick)
    }
    fn got(&mut self, seq: u64, reply: InboxReply) -> Vec<CronEffect> {
        self.send(CronInput::InboxListed {
            seq,
            result: Ok(reply),
        })
    }
    fn failed(&mut self, seq: u64, failure: InboxFailure) -> Vec<CronEffect> {
        self.send(CronInput::InboxListed {
            seq,
            result: Err(failure),
        })
    }
    fn marked(&mut self, id: &str, read: bool) -> Vec<CronEffect> {
        self.send(CronInput::InboxMarked {
            session_id: id.into(),
            read,
            result: Ok(()),
        })
    }
    fn not_marked(&mut self, id: &str, read: bool, failure: InboxFailure) -> Vec<CronEffect> {
        self.send(CronInput::InboxMarked {
            session_id: id.into(),
            read,
            result: Err(failure),
        })
    }
    /// The next list, however it is asked for.
    fn reload(&mut self) -> u64 {
        lists(&self.act(CronAction::Reload))[0]
    }
    fn title(&self) -> String {
        view(&self.state, support::WALL).title
    }
    fn hints(&self) -> String {
        view(&self.state, support::WALL).hints
    }
    fn notice(&self) -> Option<String> {
        view(&self.state, support::WALL).notice
    }
    fn body(&self) -> CronBody {
        view(&self.state, support::WALL).body
    }
    fn inbox(&self) -> InboxView {
        match self.body() {
            CronBody::Inbox(inbox) => inbox,
            other => panic!("not the Inbox: {other:?}"),
        }
    }
    fn unread(&self) -> Vec<bool> {
        self.inbox().rows.iter().map(|row| row.unread).collect()
    }
    fn names(&self) -> Vec<String> {
        self.inbox().rows.into_iter().map(|row| row.name).collect()
    }
    fn form(&self) -> FormView {
        match self.body() {
            CronBody::Form(form) => form,
            other => panic!("not a form: {other:?}"),
        }
    }
    fn offers(&self) -> Vec<String> {
        self.form()
            .targets
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }
}

/// `/cron` with one job on the screen, and the number of the first question for the Inbox.
fn opened() -> (Screen, u64) {
    let mut screen = Screen {
        state: CronState::new("fixture".into(), Ok(())),
        now: support::clock(),
    };
    let effects = screen.send(CronInput::Open(CronOpen::List));
    let first = lists(&effects);
    assert_eq!(first.len(), 1, "opening asks for the Inbox once");
    let seq = support::list_seq(&effects);
    screen.send(CronInput::Listed {
        seq,
        result: Ok(ListReply {
            jobs: vec![support::job(JOB, "daily digest", "scheduled")],
            warning: None,
        }),
    });
    (screen, first[0])
}

/// The Inbox on the screen with these runs.
fn showing(items: Vec<InboxItem>) -> Screen {
    let (mut screen, seq) = opened();
    screen.got(seq, inbox(items));
    screen.key(CronKey::Tab);
    screen
}

#[test]
fn tab_switches_between_the_jobs_and_the_inbox() {
    let (mut screen, seq) = opened();
    assert_eq!(screen.title(), "Scheduled jobs · profile fixture");
    screen.got(seq, inbox(vec![run("one", true), run("two", false)]));
    assert_eq!(
        screen.title(),
        "Scheduled jobs · Inbox: 1 unread · profile fixture"
    );
    assert!(screen.hints().starts_with("Tab inbox · "));
    assert!(matches!(screen.body(), CronBody::List(_)));
    screen.key(CronKey::Tab);
    assert_eq!(
        screen.inbox(),
        InboxView {
            status: None,
            rows: vec![
                InboxRowView {
                    unread: true,
                    name: "job one".into(),
                    when: "5m ago".into(),
                    preview: "result of one".into(),
                },
                InboxRowView {
                    unread: false,
                    name: "job two".into(),
                    when: "5m ago".into(),
                    preview: "result of two".into(),
                },
            ],
            selected: Some(0),
        }
    );
    assert!(screen.title().contains("Inbox: 1 unread"));
    assert!(screen.hints().contains("Tab jobs"));
    screen.key(CronKey::BackTab);
    assert!(matches!(screen.body(), CronBody::List(_)));
}

#[test]
fn an_empty_inbox_says_how_runs_get_there() {
    let screen = showing(Vec::new());
    let CronBody::Message(text) = screen.body() else {
        panic!("a message");
    };
    assert!(text.contains("delivery is Inbox"), "{text}");
    assert!(screen.title().contains("Inbox: 0 unread"));
}

#[test]
fn only_a_count_of_200_from_hermes_is_shown_with_a_plus() {
    let (mut screen, seq) = opened();
    let mut reply = inbox(vec![run("one", true)]);
    reply.unread_count = 200;
    screen.got(seq, reply.clone());
    assert!(screen.title().contains("Inbox: 200+ unread"));
    let seq = screen.reload();
    reply.unread_count = 199;
    screen.got(seq, reply.clone());
    assert!(screen.title().contains("Inbox: 199 unread"));
    reply.items.push(run("two", false));
    let seq = screen.reload();
    screen.got(seq, reply);
    screen.key(CronKey::Tab);
    screen.key(CronKey::Down);
    screen.act(CronAction::MarkUnread);
    assert!(
        screen.title().contains("Inbox: 200 unread"),
        "counted here, so there is no more to it: {}",
        screen.title()
    );
}

#[test]
fn a_gateway_without_an_inbox_shows_nothing_of_it() {
    let (mut screen, seq) = opened();
    screen.failed(seq, InboxFailure::NoMethod);
    assert_eq!(screen.title(), "Scheduled jobs · profile fixture");
    assert_eq!(screen.notice(), None);
    assert!(!screen.hints().to_lowercase().contains("inbox"));
    screen.key(CronKey::Tab);
    assert!(matches!(screen.body(), CronBody::List(_)));
    screen.send(CronInput::Changed);
    screen.send(CronInput::SessionsChanged);
    let effects = screen.wait(5_000);
    assert!(lists(&effects).is_empty(), "events do not ask again");
    screen.act(CronAction::New);
    assert!(!screen.offers().iter().any(|name| name == "Inbox"));
}

#[test]
fn a_gateway_that_loses_its_inbox_brings_the_jobs_back() {
    let mut screen = showing(vec![run("one", true)]);
    let effects = screen.send(CronInput::Connection { up: true });
    screen.failed(lists(&effects)[0], InboxFailure::NoMethod);
    assert!(matches!(screen.body(), CronBody::List(_)));
    assert_eq!(screen.title(), "Scheduled jobs · profile fixture");
}

#[test]
fn events_in_a_row_become_one_request() {
    let mut screen = showing(vec![run("one", true)]);
    let mut asked = 0;
    for event in [
        CronInput::Changed,
        CronInput::SessionsChanged,
        CronInput::Changed,
        CronInput::SessionsChanged,
        CronInput::Changed,
    ] {
        asked += lists(&screen.send(event)).len();
        asked += lists(&screen.wait(100)).len();
    }
    assert_eq!(asked, 0);
    assert_eq!(lists(&screen.wait(3_000)).len(), 1);

    // As Hermes 1.1.1 sends them for one run.
    let mut screen = showing(vec![run("one", true)]);
    screen.send(CronInput::Changed);
    let mut asked = lists(&screen.wait(1_000)).len();
    for event in [CronInput::Changed, CronInput::SessionsChanged] {
        screen.send(event);
        asked += lists(&screen.wait(900)).len();
    }
    assert_eq!(asked, 0);
    assert_eq!(lists(&screen.wait(1_200)).len(), 1);
}

#[test]
fn events_without_a_pause_do_not_hold_the_inbox_back_for_ever() {
    let mut screen = showing(vec![run("one", true)]);
    let mut asked = 0;
    for _ in 0..100 {
        screen.send(CronInput::SessionsChanged);
        asked += lists(&screen.wait(100)).len();
    }
    assert!(asked >= 1);
    // Ten seconds of events, and the first list is never answered.
    assert_eq!(asked, 1, "one question at a time");
}

#[test]
fn a_request_during_a_request_is_sent_after_it() {
    let mut screen = showing(vec![run("one", true)]);
    let seq = screen.reload();
    assert!(lists(&screen.act(CronAction::Reload)).is_empty());
    assert!(lists(&screen.act(CronAction::Reload)).is_empty());
    let effects = screen.got(seq, inbox(vec![run("one", true)]));
    let next = lists(&effects);
    assert_eq!(next.len(), 1);
    assert!(lists(&screen.got(next[0], inbox(vec![run("one", true)]))).is_empty());
}

#[test]
fn no_timer_asks_for_the_inbox() {
    let mut screen = showing(vec![run("one", true)]);
    for _ in 0..200 {
        assert!(lists(&screen.wait(3_000)).is_empty());
    }
}

#[test]
fn nothing_is_asked_while_the_screen_is_closed() {
    let mut screen = showing(vec![run("one", true)]);
    screen.key(CronKey::Esc);
    screen.send(CronInput::Changed);
    screen.send(CronInput::SessionsChanged);
    assert!(lists(&screen.wait(3_000)).is_empty());
    assert!(lists(&screen.send(CronInput::Connection { up: true })).is_empty());
    assert_eq!(
        lists(&screen.send(CronInput::Open(CronOpen::List))).len(),
        1
    );
}

#[test]
fn a_reconnect_asks_again() {
    let mut screen = showing(vec![run("one", true)]);
    screen.send(CronInput::Connection { up: false });
    assert!(lists(&screen.act(CronAction::Reload)).is_empty());
    assert!(matches!(screen.body(), CronBody::Message(text) if text.contains("Not connected")));
    let effects = screen.send(CronInput::Connection { up: true });
    assert_eq!(lists(&effects).len(), 1);
}

#[test]
fn the_selection_stays_on_its_run() {
    let mut screen = showing(vec![run("one", true), run("two", true), run("three", true)]);
    screen.key(CronKey::Down);
    let seq = screen.reload();
    screen.got(
        seq,
        inbox(vec![
            run("new", true),
            run("one", true),
            run("two", true),
            run("three", true),
        ]),
    );
    assert_eq!(screen.inbox().selected, Some(2));
    let seq = screen.reload();
    screen.got(
        seq,
        inbox(vec![run("new", true), run("one", true), run("three", true)]),
    );
    assert_eq!(
        screen.inbox().selected,
        Some(2),
        "its neighbour, once it is gone"
    );
}

#[test]
fn a_failed_refresh_keeps_the_runs_and_says_so() {
    let mut screen = showing(vec![run("one", true)]);
    let seq = screen.reload();
    screen.failed(seq, refused("the store is locked"));
    let shown = screen.inbox();
    assert_eq!(shown.rows.len(), 1);
    let status = shown.status.expect("it says so");
    assert!(status.contains("the store is locked"), "{status}");
    assert!(screen.title().contains("Inbox: 1 unread"));
    let seq = screen.reload();
    screen.got(seq, inbox(vec![run("one", false)]));
    assert_eq!(screen.inbox().status, None);
}

#[test]
fn a_first_list_that_fails_says_so_in_its_tab() {
    let (mut screen, seq) = opened();
    screen.failed(seq, refused("the store is locked"));
    assert_eq!(screen.notice(), None);
    screen.key(CronKey::Tab);
    assert!(
        matches!(screen.body(), CronBody::Message(text) if text.contains("the store is locked"))
    );
    assert!(!screen.title().contains("unread"), "{}", screen.title());
}

#[test]
fn a_run_is_read_only_once_it_is_open() {
    let mut screen = showing(vec![run("one", true), run("two", true)]);
    screen.key(CronKey::Down);
    let effects = screen.key(CronKey::Enter);
    assert!(effects.contains(&CronEffect::OpenSession {
        session_id: "two".into()
    }));
    assert!(marks(&effects).is_empty());
    screen.send(CronInput::Close);
    let effects = screen.send(CronInput::RunOpened {
        session_id: "two".into(),
    });
    assert_eq!(marks(&effects), [("two".to_owned(), true)]);
    assert!(
        !screen
            .marked("two", true)
            .iter()
            .any(|effect| matches!(effect, CronEffect::Notice(_)))
    );
    screen.send(CronInput::Open(CronOpen::List));
    screen.key(CronKey::Tab);
    assert_eq!(screen.unread(), [true, false]);
    assert!(screen.title().contains("Inbox: 1 unread"));
}

#[test]
fn a_run_that_does_not_open_stays_unread() {
    let mut screen = showing(vec![run("one", true)]);
    screen.key(CronKey::Enter);
    screen.send(CronInput::Close);
    let effects = screen.send(CronInput::Open(CronOpen::List));
    assert!(marks(&effects).is_empty());
    screen.key(CronKey::Tab);
    assert_eq!(screen.unread(), [true]);
    // Another session in front is not this run.
    let effects = screen.send(CronInput::RunOpened {
        session_id: "other".into(),
    });
    assert!(marks(&effects).is_empty());
    assert_eq!(screen.unread(), [true]);
}

#[test]
fn a_run_that_goes_on_is_not_opened() {
    let mut going = run("one", true);
    going.running = true;
    let mut screen = showing(vec![going]);
    let effects = screen.key(CronKey::Enter);
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, CronEffect::OpenSession { .. }))
    );
    let notice = screen.notice().expect("it says why");
    assert!(
        notice.contains("job one") && notice.contains("still"),
        "{notice}"
    );
}

#[test]
fn a_lost_mark_of_an_opened_run_is_told() {
    let mut screen = showing(vec![run("one", true)]);
    screen.key(CronKey::Enter);
    screen.send(CronInput::Close);
    screen.send(CronInput::RunOpened {
        session_id: "one".into(),
    });
    let effects = screen.not_marked("one", true, refused("the store is locked"));
    assert!(effects.iter().any(
        |effect| matches!(effect, CronEffect::Notice(text) if text.contains("job one") && text.contains("the store is locked"))
    ));
}

#[test]
fn marking_unread_shows_at_once() {
    let mut screen = showing(vec![run("one", false)]);
    let effects = screen.act(CronAction::MarkUnread);
    assert_eq!(marks(&effects), [("one".to_owned(), false)]);
    assert_eq!(screen.unread(), [true]);
    assert!(screen.title().contains("Inbox: 1 unread"));
    assert!(
        lists(&screen.marked("one", false)).is_empty(),
        "Hermes tells of the change"
    );
    assert_eq!(screen.unread(), [true]);
}

#[test]
fn a_late_list_does_not_undo_a_mark() {
    let mut screen = showing(vec![run("one", false)]);
    // Hermes read this list before the mark, and it comes at any of three moments.
    let early = screen.reload();
    screen.act(CronAction::MarkUnread);
    screen.got(early, inbox(vec![run("one", false)]));
    assert_eq!(screen.unread(), [true], "while the mark is on its way");
    let late = screen.reload();
    screen.marked("one", false);
    assert_eq!(screen.unread(), [true]);
    screen.got(late, inbox(vec![run("one", false)]));
    assert_eq!(screen.unread(), [true], "after the mark was answered");
    assert!(screen.title().contains("Inbox: 1 unread"));
}

#[test]
fn a_list_asked_for_after_the_mark_wins() {
    let mut screen = showing(vec![run("one", false)]);
    screen.act(CronAction::MarkUnread);
    screen.marked("one", false);
    let seq = screen.reload();
    // Another client read it in the meantime.
    screen.got(seq, inbox(vec![run("one", false)]));
    assert_eq!(screen.unread(), [false]);
    assert!(screen.title().contains("Inbox: 0 unread"));
}

#[test]
fn a_queued_list_knows_the_mark_that_was_answered_before_it_left() {
    let mut screen = showing(vec![run("one", false)]);
    let first = screen.reload();
    assert!(lists(&screen.act(CronAction::Reload)).is_empty());
    screen.act(CronAction::MarkUnread);
    screen.marked("one", false);
    let next = lists(&screen.got(first, inbox(vec![run("one", false)])));
    assert_eq!(screen.unread(), [true]);
    screen.got(next[0], inbox(vec![run("one", false)]));
    assert_eq!(screen.unread(), [false]);
}

#[test]
fn two_marks_of_one_run_are_sent_one_after_the_other() {
    let mut screen = showing(vec![run("one", true)]);
    screen.key(CronKey::Enter);
    screen.send(CronInput::Close);
    screen.send(CronInput::RunOpened {
        session_id: "one".into(),
    });
    screen.send(CronInput::Open(CronOpen::List));
    screen.key(CronKey::Tab);
    assert!(marks(&screen.act(CronAction::MarkUnread)).is_empty());
    assert_eq!(screen.unread(), [true]);
    assert_eq!(
        marks(&screen.marked("one", true)),
        [("one".to_owned(), false)]
    );
    assert_eq!(screen.unread(), [true]);
    assert!(marks(&screen.marked("one", false)).is_empty());
    assert_eq!(screen.unread(), [true]);
}

#[test]
fn a_run_that_is_gone_leaves_with_one_line() {
    let mut screen = showing(vec![run("one", true), run("two", true)]);
    let late = screen.reload();
    screen.act(CronAction::MarkUnread);
    screen.not_marked("one", false, InboxFailure::NotFound);
    assert_eq!(screen.names(), ["job two"]);
    assert_eq!(screen.inbox().selected, Some(0));
    assert!(screen.title().contains("Inbox: 1 unread"));
    let notice = screen.notice().expect("one line");
    assert_eq!(notice, "job one is no longer in the Inbox.");
    screen.got(late, inbox(vec![run("one", true), run("two", true)]));
    assert_eq!(
        screen.names(),
        ["job two"],
        "a late list does not bring it back"
    );
    assert!(screen.title().contains("Inbox: 1 unread"));
}

#[test]
fn a_refused_mark_is_taken_back() {
    let mut screen = showing(vec![run("one", false)]);
    screen.act(CronAction::MarkUnread);
    screen.not_marked("one", false, refused("the store is locked"));
    assert_eq!(screen.unread(), [false]);
    assert!(screen.title().contains("Inbox: 0 unread"));
    let notice = screen.notice().expect("it says so");
    assert!(
        notice.contains("job one") && notice.contains("the store is locked"),
        "{notice}"
    );
}

#[test]
fn after_a_lost_answer_the_list_says_what_is_true() {
    let mut screen = showing(vec![run("one", false)]);
    screen.act(CronAction::MarkUnread);
    let effects = screen.not_marked("one", false, InboxFailure::Call(CallFailure::Unknown));
    screen.got(lists(&effects)[0], inbox(vec![run("one", true)]));
    assert_eq!(screen.unread(), [true]);
}

#[test]
fn the_keys_of_the_jobs_do_nothing_in_the_inbox() {
    for action in [
        CronAction::New,
        CronAction::Edit,
        CronAction::RunNow,
        CronAction::StopRun,
        CronAction::TogglePause,
        CronAction::Remove,
    ] {
        let mut screen = showing(vec![run("one", true)]);
        assert!(screen.act(action).is_empty(), "{action:?}");
        assert_eq!(view(&screen.state, support::WALL).question, None);
        assert_eq!(screen.names().len(), 1);
    }
    let mut screen = showing(vec![run("one", true)]);
    screen.key(CronKey::Tab);
    assert!(marks(&screen.act(CronAction::MarkUnread)).is_empty());
}

#[test]
fn hostile_text_of_a_run_is_shown_with_stand_ins() {
    let mut hostile = run("one", true);
    hostile.job_name = "nightly\u{1b}[31m".into();
    hostile.preview = "first\nsecond \u{1b}]0;title\u{7}\u{202e}".into();
    let screen = showing(vec![hostile]);
    let row = &screen.inbox().rows[0];
    for text in [&row.name, &row.preview] {
        assert!(
            !text.chars().any(|ch| ch.is_control() || ch == '\u{202e}'),
            "{text:?}"
        );
    }
    assert!(row.preview.starts_with("first second"), "{}", row.preview);
}

#[test]
fn a_run_without_a_job_name_shows_the_job() {
    let mut nameless = run("one", true);
    nameless.job_name = String::new();
    assert_eq!(showing(vec![nameless]).names(), [JOB]);
}

#[test]
fn a_new_job_can_deliver_to_the_inbox() {
    let mut screen = showing(Vec::new());
    screen.key(CronKey::Tab);
    screen.act(CronAction::New);
    screen.send(CronInput::TargetsLoaded(Err(RestFailure::Unknown)));
    assert_eq!(screen.offers(), ["Local (save only) (local)", "Inbox"]);
    assert_eq!(
        screen.form().status,
        ["Could not load delivery targets; only local and Inbox are offered."]
    );
    screen.send(CronInput::TargetsLoaded(Ok(vec![DeliveryTarget {
        id: "telegram".into(),
        name: "telegram".into(),
        home_target_set: true,
    }])));
    assert_eq!(
        screen.offers(),
        ["Local (save only) (local)", "Inbox", "telegram"]
    );
    for text in ["every 2h", "say hello"] {
        screen.key(CronKey::Tab);
        screen.key(CronKey::Paste(text.into()));
    }
    screen.key(CronKey::Tab);
    screen.key(CronKey::Tab);
    assert_eq!(screen.form().focus, FormField::Deliver);
    screen.key(CronKey::Right);
    let effects = screen.act(CronAction::Save);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, CronEffect::Add(add) if add.deliver == "inbox")),
        "{effects:?}"
    );
}

#[test]
fn a_form_that_is_open_already_gets_the_inbox_when_it_is_known() {
    let (mut screen, seq) = opened();
    screen.act(CronAction::New);
    screen.send(CronInput::TargetsLoaded(Err(RestFailure::Unknown)));
    assert_eq!(screen.offers(), ["Local (save only) (local)"]);
    screen.got(seq, inbox(Vec::new()));
    assert_eq!(screen.offers(), ["Local (save only) (local)", "Inbox"]);
    assert_eq!(
        screen.form().status,
        ["Could not load delivery targets; only local and Inbox are offered."]
    );
}

#[test]
fn a_job_that_delivers_to_the_inbox_shows_it_by_name() {
    for worked in [true, false] {
        let (mut screen, seq) = opened();
        if worked {
            screen.got(seq, inbox(Vec::new()));
        }
        let look = screen
            .act(CronAction::Edit)
            .iter()
            .find_map(|effect| match effect {
                CronEffect::LoadJob { seq, .. } => Some(*seq),
                _ => None,
            })
            .expect("the whole job");
        let mut record = support::record(JOB, "daily digest");
        record.form.deliver = "inbox".into();
        screen.send(CronInput::JobLoaded {
            seq: look,
            result: Ok::<_, JobFailure>(Box::new(record)),
        });
        screen.send(CronInput::TargetsLoaded(Err(RestFailure::Unknown)));
        assert_eq!(
            screen.offers(),
            ["Local (save only) (local)", "Inbox · as it is now"]
        );
        assert_eq!(screen.form().deliver_index, 1);
    }
}

#[test]
fn the_details_name_the_inbox() {
    for (deliver, shown) in [
        ("inbox", "Inbox"),
        ("local", "local"),
        ("telegram:42,inbox", "telegram:42,Inbox"),
        ("telegram:inbox", "telegram:inbox"),
    ] {
        let (mut screen, _) = opened();
        let seq = support::list_seq(&screen.act(CronAction::Reload));
        let mut job = support::job(JOB, "daily digest", "scheduled");
        job.deliver = deliver.into();
        screen.send(CronInput::Listed {
            seq,
            result: Ok(ListReply {
                jobs: vec![job],
                warning: None,
            }),
        });
        screen.key(CronKey::Enter);
        let CronBody::Detail(detail) = screen.body() else {
            panic!("the details of the job");
        };
        let line = detail
            .fields
            .iter()
            .find(|(label, _)| label == "Deliver")
            .map(|(_, lines)| lines.join(" "));
        assert_eq!(line.as_deref(), Some(shown));
    }
}
