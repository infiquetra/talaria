//! The second key of the fleet reply line: words for the turn that runs. They leave the line only
//! when Hermes took them, come back when no agent read them, and never become a prompt without an
//! Enter.

use talaria_core::directory::rows::RowKey;
use talaria_core::fleet::{FleetBackend, FleetRow, ProfileStatus, RowState};
use talaria_core::fleet_view::{
    FleetAction, FleetViewEffect, FleetViewInput, FleetViewState, Focus, Held, PeekStatus,
    SteerInput, SteerOutcome, update,
};

const NOW: f64 = 1_792_700_000.0;
const WORDS: &str = "use the other branch";

fn key(id: &str) -> RowKey {
    RowKey {
        profile: "fixture".to_owned(),
        session_id: id.to_owned(),
    }
}

fn row(id: &str, state: RowState, backend: FleetBackend) -> FleetRow {
    FleetRow {
        context: Default::default(),
        terminal_location: None,
        key: key(id),
        title: id.to_owned(),
        model: None,
        source: None,
        started_at: Some(NOW - 60.0),
        message_count: 2,
        state,
        state_since: NOW - 20.0,
        outcome: None,
        foreground: false,
        subscribed: false,
        stale: false,
        gone: false,
        unlisted: false,
        activity: None,
        cost_usd: None,
        backend,
        agent: None,
        occupancy: None,
        cost: None,
    }
}

struct Desk {
    view: FleetViewState,
    version: u64,
}

impl Desk {
    fn new(state: RowState) -> Desk {
        Desk::with(state, FleetBackend::Hermes)
    }

    fn with(state: RowState, backend: FleetBackend) -> Desk {
        let mut desk = Desk {
            view: FleetViewState::new(None, NOW),
            version: 0,
        };
        desk.turns(state, backend);
        desk.input(FleetViewInput::Action(FleetAction::Reply));
        desk
    }

    fn turns(&mut self, state: RowState, backend: FleetBackend) {
        self.version += 1;
        let snapshot = FleetViewInput::Snapshot {
            version: self.version,
            rows: vec![row("build", state, backend)],
            queue: Vec::new(),
            profiles: vec![("fixture".into(), ProfileStatus::Listed { truncated: false })],
            scope_note: None,
            link_note: None,
        };
        self.input(snapshot);
    }

    fn input(&mut self, input: FleetViewInput) -> Vec<FleetViewEffect> {
        update(&mut self.view, input, 4)
    }

    fn types(&mut self, text: &str) {
        for c in text.chars() {
            self.input(FleetViewInput::Text(c));
        }
    }

    fn steer(&mut self) -> Vec<FleetViewEffect> {
        self.input(FleetViewInput::Action(FleetAction::Steer))
    }

    fn news(&mut self, input: SteerInput) {
        let effects = self.input(FleetViewInput::Steer(Box::new(input)));
        assert!(effects.is_empty(), "nothing is sent by itself: {effects:?}");
    }

    fn done(&mut self, outcome: SteerOutcome) {
        self.news(SteerInput::Done {
            key: key("build"),
            outcome,
        });
    }

    fn line(&self) -> &str {
        self.view.reply_line().map_or("", |(_, text)| text)
    }

    fn says(&self) -> &str {
        self.view.reply_says().unwrap_or_default()
    }
}

fn sent(text: &str) -> Vec<FleetViewEffect> {
    vec![FleetViewEffect::SendSteer {
        key: key("build"),
        text: text.to_owned(),
    }]
}

fn prompt(text: &str) -> Vec<FleetViewEffect> {
    vec![FleetViewEffect::SendReply {
        key: key("build"),
        text: text.to_owned(),
    }]
}

#[test]
fn the_key_is_offered_while_hermes_runs_a_turn() {
    use FleetBackend::{Acp, Hermes};
    for (state, backend, offered) in [
        (RowState::Working, Hermes, true),
        (RowState::NeedsYou, Hermes, true),
        (RowState::Idle, Hermes, false),
        (RowState::Done, Hermes, false),
        (RowState::Idle, Acp, false),
    ] {
        let desk = Desk::with(state, backend);
        assert_eq!(desk.view.focus(), &Focus::Reply);
        assert_eq!(desk.view.offers_steer(), offered, "{state:?} {backend:?}");
    }
    // The peek knows of a turn before the list does.
    let mut desk = Desk::new(RowState::Idle);
    desk.input(FleetViewInput::Peek {
        key: key("build"),
        status: PeekStatus::Open {
            has_open_prompt: false,
            running: true,
        },
    });
    assert!(desk.view.offers_steer());
    // The session in front says itself when its turn ends.
    desk.view.front_runs(&key("other"), false);
    assert!(desk.view.offers_steer());
    desk.view.front_runs(&key("build"), false);
    assert!(!desk.view.offers_steer());
}

#[test]
fn accepted_words_leave_the_line_until_the_turn_goes_on() {
    let mut desk = Desk::new(RowState::Working);
    desk.types("/help me");
    assert_eq!(desk.steer(), sent("/help me"), "a command is text here");
    assert_eq!(desk.line(), "");
    assert!(desk.steer().is_empty(), "the line is empty");
    desk.done(SteerOutcome::HandedOver);
    assert!(desk.view.waits_for_step());
    assert!(desk.says().starts_with("Handed over."), "{}", desk.says());
    assert_eq!(
        desk.view.focus(),
        &Focus::Reply,
        "the line stays open for the words"
    );
    desk.types("a");
    assert_eq!(desk.says(), "");
    assert!(
        desk.view.waits_for_step(),
        "a key does not change what is known"
    );
    desk.news(SteerInput::Step(key("build")));
    assert!(!desk.view.waits_for_step());
    assert_eq!(
        desk.view.unsettled_words(),
        [("build".to_owned(), "/help me".to_owned(), Held::HandedOver)]
    );
    desk.news(SteerInput::Read(key("build")));
    assert!(desk.view.unsettled_words().is_empty());
    assert_eq!(desk.line(), "a");
}

#[test]
fn unread_words_come_back_in_front_of_what_is_typed_and_enter_sends_them() {
    let mut desk = Desk::new(RowState::Working);
    desk.types(WORDS);
    desk.steer();
    desk.done(SteerOutcome::HandedOver);
    desk.types("next");
    desk.turns(RowState::Done, FleetBackend::Hermes);
    desk.news(SteerInput::Returned {
        key: key("build"),
        text: WORDS.to_owned(),
        certain: true,
    });
    assert_eq!(desk.line(), format!("{WORDS}\nnext"));
    assert!(
        desk.says().contains("Enter sends this as a new prompt"),
        "{}",
        desk.says()
    );
    assert_eq!(desk.view.unsettled_words()[0].2, Held::Back);
    desk.types("!");
    assert_eq!(
        desk.line(),
        format!("{WORDS}\nnext!"),
        "the caret stays at its place"
    );
    assert_eq!(
        desk.input(FleetViewInput::Enter),
        prompt(&format!("{WORDS}\nnext!"))
    );
    assert!(desk.view.unsettled_words().is_empty());
}

#[test]
fn unread_words_wait_in_the_line_of_a_row_that_was_left() {
    let mut desk = Desk::new(RowState::Working);
    desk.types(WORDS);
    desk.steer();
    desk.done(SteerOutcome::HandedOver);
    desk.input(FleetViewInput::Escape);
    assert_eq!(desk.view.focus(), &Focus::List);
    desk.news(SteerInput::Returned {
        key: key("build"),
        text: WORDS.to_owned(),
        certain: true,
    });
    assert_eq!(
        desk.view.focus(),
        &Focus::List,
        "no key changes its meaning"
    );
    let notice = desk.view.notice().unwrap_or_default().to_owned();
    assert!(
        notice.contains("ended before the agent read them"),
        "{notice}"
    );
    desk.input(FleetViewInput::Action(FleetAction::Reply));
    assert_eq!(desk.line(), WORDS);
    assert!(desk.says().contains("Enter sends this as a new prompt"));
    assert_eq!(desk.input(FleetViewInput::Enter), prompt(WORDS));
}

#[test]
fn without_a_turn_nothing_is_sent_and_enter_makes_a_prompt() {
    let mut desk = Desk::new(RowState::Idle);
    desk.types(WORDS);
    assert!(desk.steer().is_empty());
    assert_eq!(
        desk.says(),
        "Nothing is running. Enter sends this as a new prompt."
    );
    assert_eq!(desk.line(), WORDS);
    // The list can be behind: the turn ended just before the press.
    let mut desk = Desk::new(RowState::Working);
    desk.types(WORDS);
    desk.steer();
    desk.done(SteerOutcome::NothingRuns);
    assert_eq!(desk.line(), WORDS);
    assert_eq!(
        desk.says(),
        "Nothing is running. Enter sends this as a new prompt."
    );
    assert_eq!(desk.input(FleetViewInput::Enter), prompt(WORDS));
}

#[test]
fn refused_words_stay_with_what_is_known() {
    let refused = |reason: &str| SteerOutcome::Refused {
        reason: reason.to_owned(),
    };
    for (outcome, says) in [
        (refused("stale_generation"), "The turn ended first."),
        (refused("unsupported_control"), "This turn takes no steer."),
        (
            refused("execution_not_ready"),
            "The turn cannot take it yet.",
        ),
        (
            refused("permission_denied"),
            "Hermes refused it (permission_denied).",
        ),
        (SteerOutcome::NotTaken, "The turn did not take it."),
        (SteerOutcome::Unknown, "The agent may have this already."),
        (
            SteerOutcome::NotAttached {
                reason: "not_found".to_owned(),
            },
            "Nothing was sent",
        ),
    ] {
        let mut desk = Desk::new(RowState::Working);
        desk.types(WORDS);
        desk.steer();
        desk.done(outcome.clone());
        assert_eq!(desk.line(), WORDS, "{outcome:?}");
        assert!(
            desk.says().starts_with(says),
            "{outcome:?}: {}",
            desk.says()
        );
        assert_eq!(desk.view.unsettled_words().len(), 1);
        // The same words go to the turn once more only when they did not arrive for certain.
        let again = desk.steer();
        assert_eq!(
            again.is_empty(),
            outcome == SteerOutcome::Unknown,
            "{outcome:?}"
        );
    }
}

#[test]
fn an_older_hermes_is_asked_once() {
    let mut desk = Desk::new(RowState::Working);
    desk.types(WORDS);
    desk.steer();
    desk.done(SteerOutcome::Unsupported);
    assert_eq!(desk.line(), WORDS);
    assert!(desk.says().starts_with("This Hermes cannot steer."));
    assert!(!desk.view.offers_steer());
    assert!(desk.steer().is_empty());
    let learned = desk.view.without_steer().clone();
    let mut next = Desk::new(RowState::Working);
    assert!(next.view.offers_steer());
    next.view.set_without_steer(learned);
    assert!(!next.view.offers_steer(), "the next opening knows it too");
}

/// Every sentence fits a narrow window whole.
#[test]
fn the_sentences_fit_sixty_columns() {
    let reasons = [
        "stale_generation",
        "unsupported_control",
        "execution_not_ready",
    ];
    let mut outcomes: Vec<_> = reasons
        .map(|reason| SteerOutcome::Refused {
            reason: reason.to_owned(),
        })
        .into();
    outcomes.extend([
        SteerOutcome::HandedOver,
        SteerOutcome::NothingRuns,
        SteerOutcome::NotTaken,
        SteerOutcome::Unknown,
        SteerOutcome::Unsupported,
    ]);
    for outcome in outcomes {
        let mut desk = Desk::new(RowState::Working);
        desk.types(WORDS);
        desk.steer();
        desk.done(outcome);
        assert!(
            (1..=60).contains(&desk.says().chars().count()),
            "{}",
            desk.says()
        );
    }
}
