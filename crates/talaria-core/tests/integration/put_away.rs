//! Ending, archiving and taking back: the questions, the sentences, and what the lists show.

use talaria_core::directory::rows::{DirectoryRow, RowKey, RowOrigin};
use talaria_core::directory::state::{
    PickerAction, PickerEffect, PickerInput, PickerState, update as picker_update,
};
use talaria_core::fleet::{
    FleetInput, FleetRegistry, FleetRow, LiveItem, LiveStatus, PolledApproval, ProfileStatus,
    RosterRow, RowState, update as registry_update,
};
use talaria_core::fleet_view::{
    FleetAction, FleetViewEffect, FleetViewInput, FleetViewState, Focus, update as fleet_update,
};
use talaria_core::put_away::{
    Before, Deed, Facts, Input, Numbers, Order, Outcome, Place, PutAway, Work, refusal, sentence,
};

const NOW: f64 = 1_798_502_428.0;
const NUMBERS: Numbers = Numbers {
    revision: 1,
    generation: 1,
};

fn key(id: &str) -> RowKey {
    RowKey {
        profile: "default".into(),
        session_id: id.into(),
    }
}

fn at_rest() -> Facts {
    Facts {
        numbers: NUMBERS,
        ..Facts::default()
    }
}

fn at_work() -> Facts {
    Facts {
        running: true,
        ..at_rest()
    }
}

fn row(id: &str, title: &str, origin: RowOrigin) -> DirectoryRow {
    DirectoryRow {
        key: key(id),
        title: title.into(),
        source: Some("tui".into()),
        started_at: Some(NOW - 60.0),
        details: None,
        message_count: 2,
        running: false,
        model: None,
        origin,
    }
}

struct Picker {
    state: PickerState,
    op: u64,
}

impl Picker {
    fn new() -> Self {
        let mut picker = Self {
            state: PickerState::new(),
            op: 0,
        };
        picker.input(PickerInput::Opened {
            profiles: vec!["default".into()],
            foreground: Some(key("front")),
            scope_note: None,
            cached: vec![],
            generation: 1,
        });
        picker.input(PickerInput::Capabilities {
            generation: 1,
            picker: false,
            cursor: false,
        });
        picker.lists(1);
        picker
    }

    fn lists(&mut self, generation: u64) {
        let live = vec![
            row("parser", "Fix the parser", RowOrigin::Live),
            row("front", "In front", RowOrigin::Live),
        ];
        let stored = vec![row("old", "Yesterday", RowOrigin::Stored)];
        self.listed(generation, RowOrigin::Live, live);
        self.listed(generation, RowOrigin::Stored, stored);
    }

    fn listed(&mut self, generation: u64, origin: RowOrigin, rows: Vec<DirectoryRow>) {
        self.input(PickerInput::Listed {
            generation,
            profile: "default".into(),
            origin,
            rows,
            skipped: 0,
        });
    }

    fn input(&mut self, input: PickerInput) -> Vec<PickerEffect> {
        picker_update(&mut self.state, input, 10)
    }

    fn press(&mut self, action: PickerAction) -> Vec<PickerEffect> {
        self.input(PickerInput::Action(action))
    }

    fn put_away(&mut self, input: Input) -> Vec<PickerEffect> {
        self.input(PickerInput::PutAway(Box::new(input)))
    }

    fn select(&mut self, id: &str) {
        self.input(PickerInput::SelectRow(key(id)));
    }

    /// The order among these effects. The application gives it a number.
    fn order(&mut self, effects: Vec<PickerEffect>) -> Order {
        let [PickerEffect::PutAway(order)] = effects.as_slice() else {
            panic!("no order: {effects:?}");
        };
        let order = (**order).clone();
        self.op += 1;
        let op = self.op;
        self.put_away(Input::Sent(op));
        order
    }

    fn answer(&mut self, outcome: Outcome) -> Vec<PickerEffect> {
        let op = self.op;
        self.put_away(Input::Answered { op, outcome })
    }

    /// Press the key, and let Hermes say how the session stands.
    fn ask(&mut self, action: PickerAction, facts: Facts) {
        let effects = self.press(action);
        let order = self.order(effects);
        assert!(matches!(order.work, Work::Look(_)));
        assert_eq!(self.answer(Outcome::Found(facts)), []);
    }

    fn yes(&mut self) -> Order {
        let effects = self.put_away(Input::Yes);
        self.order(effects)
    }

    fn titles(&self) -> Vec<(&str, RowOrigin)> {
        self.state
            .visible_rows()
            .iter()
            .map(|row| (row.title.as_str(), row.origin))
            .collect()
    }

    fn notice(&self) -> &str {
        self.state.notice().unwrap_or_default()
    }

    fn question(&self) -> String {
        self.state.put_away().question().unwrap_or_default()
    }
}

#[test]
fn an_end_asks_once_and_names_the_title() {
    let mut picker = Picker::new();
    picker.select("parser");
    picker.ask(PickerAction::End, at_rest());
    assert_eq!(
        picker.question(),
        "End \"Fix the parser\"? It stays in this list and opens again with everything in it."
    );
    let order = picker.yes();
    assert_eq!(order.work, Work::End(at_rest()));
    assert_eq!(order.key, key("parser"));
    assert_eq!(picker.notice(), "Ending \"Fix the parser\"…");
    assert!(!picker.state.put_away().asks(), "one question");
    assert_eq!(picker.answer(Outcome::Ended(Before::default())), []);
    assert_eq!(
        picker.notice(),
        "Ended \"Fix the parser\". It stays in this list and opens again."
    );
    let titles = picker.titles();
    assert!(titles.contains(&("Fix the parser", RowOrigin::Stored)));
    assert!(!titles.contains(&("Fix the parser", RowOrigin::Live)));
}

/// A title that Hermes made from a prompt can end like a sentence.
#[test]
fn a_title_that_ends_with_a_mark_has_no_second_one_behind_it() {
    let title = "Clean the camera.";
    let answers = |deed, outcome| {
        let mut state = PutAway::new(Place::Resume);
        state.start(deed, key("camera"), title, false);
        state.awaits(1);
        let mut said = vec![state.notice().unwrap_or_default().to_owned()];
        state.answer(1, Outcome::Found(at_rest()));
        said.push(state.question().unwrap_or_default());
        state.yes();
        said.push(state.notice().unwrap_or_default().to_owned());
        state.awaits(2);
        state.answer(2, outcome);
        said.push(state.notice().unwrap_or_default().to_owned());
        said
    };
    let ended = answers(Deed::End, Outcome::Ended(Before::default()));
    assert_eq!(ended[0], "Looking at \"Clean the camera\"\u{2026}");
    assert!(ended[1].starts_with("End \"Clean the camera\"? It stays"));
    assert_eq!(ended[2], "Ending \"Clean the camera\"\u{2026}");
    assert!(ended[3].starts_with("Ended \"Clean the camera\". It stays"));
    let archived = answers(Deed::Archive, Outcome::Archived(NUMBERS));
    assert!(archived[1].starts_with("Archive \"Clean the camera\"? It leaves"));
    assert_eq!(archived[3], "Archived \"Clean the camera\".");
    assert_eq!(
        sentence(Place::Resume, Deed::End, "Why?", &Outcome::Missing),
        "Hermes no longer has \"Why\"."
    );
    // In the middle of a sentence, and when it is nothing else, the title stays as it is.
    assert_eq!(
        sentence(Place::Resume, Deed::End, title, &Outcome::Over),
        "\"Clean the camera.\" is over already. It opens again from this list."
    );
    assert_eq!(
        sentence(Place::Resume, Deed::End, "...", &Outcome::Missing),
        "Hermes no longer has \"...\"."
    );
}

#[test]
fn a_no_changes_nothing() {
    let mut picker = Picker::new();
    picker.select("parser");
    picker.ask(PickerAction::End, at_rest());
    assert_eq!(picker.put_away(Input::No), []);
    assert_eq!(
        picker.notice(),
        "Not ended. \"Fix the parser\" goes on as before."
    );
    assert_eq!(picker.titles().len(), 3);
}

/// The question comes a moment after its key. An Enter pressed right behind that key is no yes, and
/// it must not open the session either.
#[test]
fn an_enter_before_the_question_opens_nothing() {
    for action in [PickerAction::End, PickerAction::Archive] {
        let mut picker = Picker::new();
        picker.select("parser");
        let effects = picker.press(action);
        picker.order(effects);
        assert_eq!(picker.input(PickerInput::Enter), []);
        assert_eq!(picker.press(PickerAction::Open), []);
        assert_eq!(picker.answer(Outcome::Found(at_rest())), []);
        assert!(!picker.question().is_empty(), "the question still comes");
    }

    let mut state = fleet(vec![fleet_row("parser", "Fix the parser", RowState::Idle)]);
    let effects = fleet_update(&mut state, FleetViewInput::Action(FleetAction::End), 10);
    assert_eq!(fleet_order(&effects).work, Work::Look(Deed::End));
    assert_eq!(fleet_update(&mut state, FleetViewInput::Enter, 10), []);
    assert!(state.put_away().looks());
}

#[test]
fn only_yes_and_no_reach_a_question() {
    let mut picker = Picker::new();
    picker.select("parser");
    picker.ask(PickerAction::End, at_rest());
    for input in [
        PickerInput::Enter,
        PickerInput::Escape,
        PickerInput::Text('y'),
        PickerInput::Action(PickerAction::End),
        PickerInput::Action(PickerAction::Down),
        PickerInput::Action(PickerAction::Close),
    ] {
        assert_eq!(picker.input(input.clone()), [], "{input:?}");
        assert!(picker.state.put_away().asks(), "{input:?}");
    }
}

#[test]
fn the_question_says_what_stops_and_what_is_dropped() {
    let mut picker = Picker::new();
    picker.select("parser");
    picker.ask(PickerAction::End, at_work());
    assert!(
        picker
            .question()
            .contains("It works: its turn and its subagents are stopped")
    );

    let mut picker = Picker::new();
    picker.select("parser");
    let facts = Facts {
        waiting: true,
        queued: vec!["a".into(), "b".into()],
        ..at_work()
    };
    picker.ask(PickerAction::End, facts.clone());
    let question = picker.question();
    assert!(question.contains("its question is dropped"), "{question}");
    assert!(
        question.contains("Its 2 queued prompts are dropped and never run."),
        "{question}"
    );
    assert_eq!(picker.yes().work, Work::End(facts));
}

#[test]
fn the_session_in_front_is_refused_with_the_way_out() {
    for action in [PickerAction::End, PickerAction::Archive] {
        let mut picker = Picker::new();
        picker.select("front");
        assert_eq!(picker.press(action), []);
        assert!(picker.notice().contains("the session you are in"));
        assert!(picker.notice().contains("/new"));
    }
}

#[test]
fn a_session_that_is_over_says_so() {
    let mut picker = Picker::new();
    picker.select("old");
    let effects = picker.press(PickerAction::End);
    picker.order(effects);
    assert_eq!(picker.answer(Outcome::Over), []);
    assert_eq!(
        picker.notice(),
        "\"Yesterday\" is over already. It opens again from this list."
    );
    assert!(!picker.state.put_away().asks());
}

#[test]
fn a_session_that_hermes_keeps_is_not_called_ended() {
    let mut picker = Picker::new();
    picker.select("parser");
    picker.ask(PickerAction::End, at_rest());
    picker.yes();
    picker.answer(Outcome::KeptOpen(Before::default()));
    assert!(
        picker
            .notice()
            .starts_with("Hermes keeps \"Fix the parser\" open")
    );
    assert!(picker.notice().contains("Another client may have it open"));
    assert!(
        picker
            .titles()
            .contains(&("Fix the parser", RowOrigin::Live))
    );
}

#[test]
fn an_archive_leaves_the_list_and_one_key_brings_it_back() {
    let mut picker = Picker::new();
    picker.select("parser");
    picker.ask(PickerAction::Archive, at_rest());
    assert!(picker.question().contains("Nothing is deleted"));
    assert_eq!(picker.yes().work, Work::Archive(at_rest()));
    let numbers = Numbers {
        revision: 2,
        generation: 1,
    };
    picker.answer(Outcome::Archived(numbers));
    assert_eq!(picker.notice(), "Archived \"Fix the parser\".");
    assert!(picker.state.put_away().can_undo());
    assert_eq!(picker.titles().len(), 2);

    // A move is no other action, so the offer stays.
    picker.press(PickerAction::Down);
    assert!(picker.state.put_away().can_undo());
    let effects = picker.press(PickerAction::Undo);
    let order = picker.order(effects);
    assert_eq!(order.work, Work::TakeBack(numbers));
    assert_eq!(order.key, key("parser"));
    assert_eq!(picker.answer(Outcome::TakenBack), []);
    assert_eq!(picker.notice(), "\"Fix the parser\" is back in the lists.");
    assert_eq!(
        picker.state.selected().map(|row| row.key.clone()),
        Some(key("parser"))
    );
}

#[test]
fn the_next_action_ends_the_offer_to_undo() {
    let mut picker = Picker::new();
    picker.select("parser");
    picker.ask(PickerAction::Archive, at_rest());
    picker.yes();
    picker.answer(Outcome::Archived(NUMBERS));
    picker.press(PickerAction::Search);
    picker.input(PickerInput::Escape);
    assert!(!picker.state.put_away().can_undo());
    assert_eq!(picker.press(PickerAction::Undo), []);
    assert_eq!(picker.notice(), "Nothing to take back here.");
}

#[test]
fn an_archived_session_stays_out_while_a_list_still_has_it() {
    let mut picker = Picker::new();
    picker.select("parser");
    picker.ask(PickerAction::Archive, at_rest());
    picker.yes();
    picker.answer(Outcome::Archived(NUMBERS));
    let [PickerEffect::List { generation }] = picker.press(PickerAction::Refresh)[..] else {
        panic!("no list");
    };
    picker.lists(generation);
    assert_eq!(picker.titles().len(), 2);

    // Another client took it back: a list came without it, and the one after has it again.
    let [PickerEffect::List { generation }] = picker.press(PickerAction::Refresh)[..] else {
        panic!("no list");
    };
    picker.listed(generation, RowOrigin::Live, vec![]);
    let [PickerEffect::List { generation }] = picker.press(PickerAction::Refresh)[..] else {
        panic!("no list");
    };
    picker.lists(generation);
    assert_eq!(picker.titles().len(), 3);
}

#[test]
fn a_session_that_works_or_waits_is_not_archived() {
    for (facts, state) in [
        (at_work(), "works"),
        (
            Facts {
                waiting: true,
                ..at_work()
            },
            "waits for an answer",
        ),
        (
            Facts {
                queued: vec!["a".into()],
                ..at_rest()
            },
            "has queued prompts",
        ),
    ] {
        let mut picker = Picker::new();
        picker.select("parser");
        picker.ask(PickerAction::Archive, facts);
        assert!(!picker.state.put_away().asks());
        let notice = picker.notice();
        assert!(notice.contains(state), "{notice}");
        assert!(notice.contains("go on working and spending"), "{notice}");
    }
}

#[test]
fn a_running_job_is_refused_with_the_way_to_it() {
    let facts = Facts {
        scheduled: true,
        ..at_work()
    };
    for deed in [Deed::End, Deed::Archive] {
        let outcome = refusal(deed, &facts).expect("a refusal");
        assert_eq!(outcome, Outcome::Scheduled);
        assert!(sentence(Place::Fleet, deed, "Nightly", &outcome).contains("/cron"));
    }
}

fn archived_page(picker: &mut Picker) -> u64 {
    let [PickerEffect::ListArchived { generation }] = picker.press(PickerAction::Archived)[..]
    else {
        panic!("no list of the archived ones");
    };
    assert!(picker.state.shows_archived());
    assert!(picker.titles().is_empty(), "no open session among them");
    picker.input(PickerInput::ListedArchived {
        generation,
        profile: "default".into(),
        rows: vec![
            (
                row("away", "Last week", RowOrigin::Archived),
                Numbers {
                    revision: 7,
                    generation: 3,
                },
            ),
            (row("other", "Older", RowOrigin::Archived), NUMBERS),
        ],
        skipped: 0,
        has_more: false,
    });
    generation
}

#[test]
fn the_archived_conversations_come_back_with_the_same_key() {
    let mut picker = Picker::new();
    archived_page(&mut picker);
    assert_eq!(picker.titles().len(), 2);
    picker.select("away");
    let effects = picker.press(PickerAction::Archive);
    let order = picker.order(effects);
    assert_eq!(order.key, key("away"));
    assert_eq!(
        order.work,
        Work::TakeBack(Numbers {
            revision: 7,
            generation: 3
        })
    );
    picker.answer(Outcome::TakenBack);
    assert_eq!(picker.titles(), [("Older", RowOrigin::Archived)]);

    let effects = picker.press(PickerAction::Archived);
    assert!(matches!(effects[..], [PickerEffect::List { .. }]));
    assert!(!picker.state.shows_archived());
}

#[test]
fn an_archived_conversation_opens() {
    let mut picker = Picker::new();
    archived_page(&mut picker);
    picker.select("away");
    assert_eq!(
        picker.press(PickerAction::Open),
        [PickerEffect::Open(key("away"))]
    );
}

#[test]
fn a_late_list_of_the_sessions_does_not_reach_the_archived_ones() {
    let mut picker = Picker::new();
    let generation = archived_page(&mut picker);
    picker.lists(1);
    picker.lists(generation);
    assert_eq!(picker.titles().len(), 2);
}

fn fleet_row(id: &str, title: &str, state: RowState) -> FleetRow {
    FleetRow {
        context: Default::default(),
        terminal_location: None,
        key: key(id),
        title: title.into(),
        model: None,
        source: Some("tui".into()),
        started_at: Some(NOW - 60.0),
        message_count: 2,
        state,
        state_since: NOW - 20.0,
        outcome: None,
        foreground: id == "front",
        subscribed: false,
        stale: false,
        gone: false,
        unlisted: false,
        activity: None,
        cost_usd: None,
        backend: talaria_core::fleet::FleetBackend::Hermes,
        agent: None,
        occupancy: None,
        cost: None,
    }
}

fn fleet(rows: Vec<FleetRow>) -> FleetViewState {
    let mut state = FleetViewState::new(Some(key("front")), NOW);
    fleet_update(
        &mut state,
        FleetViewInput::Snapshot {
            version: 1,
            rows,
            queue: vec![],
            profiles: vec![("default".into(), ProfileStatus::Listed { truncated: false })],
            scope_note: None,
            link_note: None,
        },
        10,
    );
    state
}

fn fleet_order(effects: &[FleetViewEffect]) -> &Order {
    let orders: Vec<&Order> = effects
        .iter()
        .filter_map(|effect| match effect {
            FleetViewEffect::PutAway(order) => Some(&**order),
            _ => None,
        })
        .collect();
    assert_eq!(orders.len(), 1, "{effects:?}");
    orders[0]
}

#[test]
fn the_fleet_asks_before_an_end_too() {
    let mut state = fleet(vec![fleet_row(
        "parser",
        "Fix the parser",
        RowState::Working,
    )]);
    let press = |state: &mut FleetViewState, action| {
        fleet_update(state, FleetViewInput::Action(action), 10)
    };
    let tell = |state: &mut FleetViewState, input| {
        fleet_update(state, FleetViewInput::PutAway(Box::new(input)), 10)
    };
    let effects = press(&mut state, FleetAction::End);
    assert_eq!(fleet_order(&effects).work, Work::Look(Deed::End));
    tell(&mut state, Input::Sent(5));
    // An answer to an earlier order is none.
    tell(
        &mut state,
        Input::Answered {
            op: 4,
            outcome: Outcome::Over,
        },
    );
    assert_eq!(state.focus(), &Focus::List);
    tell(
        &mut state,
        Input::Answered {
            op: 5,
            outcome: Outcome::Found(at_work()),
        },
    );
    assert_eq!(state.focus(), &Focus::PutAway);
    let (_, question) = state.question().expect("a question");
    assert!(question.contains("It leaves this view and stays in /resume"));
    assert_eq!(fleet_update(&mut state, FleetViewInput::Enter, 10), []);
    assert_eq!(state.focus(), &Focus::PutAway);
    let effects = tell(&mut state, Input::Yes);
    assert_eq!(fleet_order(&effects).work, Work::End(at_work()));
    assert_eq!(state.focus(), &Focus::List);
}

#[test]
fn rows_that_hermes_does_not_run_keep_their_own_way() {
    let mut row = fleet_row("agent", "Agent", RowState::Working);
    row.backend = talaria_core::fleet::FleetBackend::Acp;
    let mut state = fleet(vec![row]);
    for action in [FleetAction::End, FleetAction::Archive] {
        assert_eq!(
            fleet_update(&mut state, FleetViewInput::Action(action), 10),
            []
        );
        let notice = state.notice().unwrap_or_default();
        assert!(notice.contains("Hermes does not run"), "{notice}");
    }
}

fn roster(ids: &[&str], request: u64) -> FleetInput {
    FleetInput::Roster {
        profile: "default".into(),
        request,
        rows: ids
            .iter()
            .map(|id| RosterRow {
                picker: Default::default(),
                session_id: (*id).into(),
                title: String::new(),
                source: Some("tui".into()),
                started_at: Some(NOW),
                message_count: 2,
                running: false,
                model: None,
            })
            .collect(),
        malformed: 0,
        at: NOW,
    }
}

fn has_row(registry: &FleetRegistry, id: &str) -> bool {
    registry.rows().iter().any(|row| row.key == key(id))
}

#[test]
fn a_session_that_was_ended_here_leaves_the_fleet_at_once() {
    let mut registry = FleetRegistry::new();
    registry_update(&mut registry, roster(&["one", "two"], 1));
    registry_update(
        &mut registry,
        FleetInput::PutAway {
            key: key("one"),
            archived: false,
        },
    );
    assert!(!has_row(&registry, "one"), "no row that says ended");
    // This list was on its way when the session ended.
    registry_update(&mut registry, roster(&["one", "two"], 2));
    assert!(!has_row(&registry, "one"));
    assert!(has_row(&registry, "two"));
    // Somebody opened it again.
    registry_update(&mut registry, roster(&["one", "two"], 3));
    assert!(has_row(&registry, "one"));
}

#[test]
fn an_archived_session_that_stays_open_is_in_no_row_until_it_works() {
    let mut registry = FleetRegistry::new();
    registry_update(&mut registry, roster(&["one"], 1));
    registry_update(
        &mut registry,
        FleetInput::PutAway {
            key: key("one"),
            archived: true,
        },
    );
    let liveness = |request, status| FleetInput::Liveness {
        profile: "default".into(),
        request,
        items: vec![LiveItem {
            session_id: "one".into(),
            status,
            last_active: Some(NOW),
            turn_started_at: None,
            message_count: 2,
            model: None,
            title: String::new(),
        }],
        malformed: 0,
        at: NOW,
    };
    for request in 2..5 {
        registry_update(&mut registry, roster(&["one"], request));
        registry_update(&mut registry, liveness(request, LiveStatus::Idle));
        assert!(!has_row(&registry, "one"), "request {request}");
    }
    registry_update(&mut registry, liveness(6, LiveStatus::Waiting));
    registry_update(
        &mut registry,
        FleetInput::Approvals {
            key: key("one"),
            request: 1,
            approvals: vec![PolledApproval {
                prompt_id: Some("p1".into()),
                command: Some("rm -rf ./lab-throwaway-dir".into()),
                description: None,
                choices: vec!["once".into(), "deny".into()],
            }],
            at: NOW,
        },
    );
    assert!(has_row(&registry, "one"), "a question is never hidden");
}

#[test]
fn an_archived_session_that_works_again_has_its_row() {
    let mut registry = FleetRegistry::new();
    registry_update(&mut registry, roster(&["one"], 1));
    registry_update(
        &mut registry,
        FleetInput::PutAway {
            key: key("one"),
            archived: true,
        },
    );
    let FleetInput::Roster { mut rows, .. } = roster(&["one"], 2) else {
        unreachable!()
    };
    rows[0].running = true;
    registry_update(
        &mut registry,
        FleetInput::Roster {
            profile: "default".into(),
            request: 2,
            rows,
            malformed: 0,
            at: NOW,
        },
    );
    assert!(has_row(&registry, "one"), "it spends");
}
