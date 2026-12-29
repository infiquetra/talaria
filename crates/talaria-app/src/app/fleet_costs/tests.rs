use std::sync::Arc;

use talaria_core::fleet::FleetRow;
use talaria_core::fleet_view::FleetViewState;

use super::*;

fn row(profile: &str, id: &str, state: RowState, message_count: u64) -> FleetRow {
    FleetRow {
        context: Default::default(),
        terminal_location: None,
        key: RowKey {
            profile: profile.into(),
            session_id: id.into(),
        },
        title: String::new(),
        model: None,
        source: None,
        started_at: None,
        message_count,
        state,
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
    }
}

fn show(state: &mut AppState, rows: Vec<FleetRow>) -> Vec<AppEffect> {
    let mut snapshot = crate::fleet_attention::empty_snapshot();
    snapshot.rows = rows;
    state.fleet_snapshot = Some(Arc::new(snapshot));
    look(state)
}

fn open(state: &mut AppState) {
    state.fleet = Some(FleetViewState::new(None, 1.0));
    restart(state);
}

/// The profiles that one effect asks for, or `None` for the wait before that.
fn asked(effects: &[AppEffect]) -> Vec<Option<Vec<String>>> {
    let asked = effects.iter().map(|effect| match effect {
        AppEffect::FleetCosts(profiles) => profiles
            .as_ref()
            .map(|profiles| profiles.iter().cloned().collect()),
        _ => panic!("another effect"),
    });
    asked.collect()
}

fn answer(profile: &str, has_route: bool) -> ProfileCosts {
    ProfileCosts {
        profile: profile.into(),
        asked_at: 1.0,
        costs: has_route.then(Vec::new),
        has_route,
    }
}

#[test]
fn nothing_is_read_while_the_view_is_closed() {
    let mut state = AppState::new("fixture");
    let effects = show(&mut state, vec![row("a", "1", RowState::Working, 1)]);
    assert_eq!(asked(&effects), []);
    let effects = show(&mut state, vec![row("a", "1", RowState::Done, 2)]);
    assert_eq!(asked(&effects), []);
}

#[test]
fn opening_asks_once_for_each_profile() {
    let mut state = AppState::new("fixture");
    open(&mut state);
    let rows = || {
        vec![
            row("a", "1", RowState::Idle, 1),
            row("a", "2", RowState::Idle, 1),
            row("b", "3", RowState::Idle, 1),
        ]
    };
    let effects = show(&mut state, rows());
    assert_eq!(asked(&effects), [Some(vec!["a".into(), "b".into()])]);
    assert_eq!(asked(&show(&mut state, rows())), []);
    let effects = answered(&mut state, vec![answer("a", true), answer("b", true)]);
    assert_eq!(asked(&effects), []);
    assert_eq!(asked(&show(&mut state, rows())), [], "no timer of its own");
}

#[test]
fn turns_that_end_together_are_one_read() {
    let mut state = AppState::new("fixture");
    open(&mut state);
    let at_work = |id| row("a", id, RowState::Working, 1);
    show(&mut state, vec![at_work("1"), at_work("2")]);
    answered(&mut state, vec![answer("a", true)]);

    let first = show(
        &mut state,
        vec![row("a", "1", RowState::Done, 1), at_work("2")],
    );
    assert_eq!(asked(&first), [None], "it waits for others");
    let second = show(
        &mut state,
        vec![
            row("a", "1", RowState::Done, 3),
            row("a", "2", RowState::Failed, 3),
        ],
    );
    assert_eq!(asked(&second), []);
    assert_eq!(asked(&waited(&mut state)), [Some(vec!["a".into()])]);
    assert_eq!(asked(&answered(&mut state, vec![answer("a", true)])), []);
}

#[test]
fn a_turn_that_was_never_seen_running_shows_in_the_number_of_messages() {
    let mut state = AppState::new("fixture");
    open(&mut state);
    show(&mut state, vec![row("a", "1", RowState::Idle, 1)]);
    answered(&mut state, vec![answer("a", true)]);
    let effects = show(&mut state, vec![row("a", "1", RowState::Idle, 3)]);
    assert_eq!(asked(&effects), [None]);
}

#[test]
fn a_prompt_that_is_stored_before_its_turn_shows_is_no_end() {
    let mut state = AppState::new("fixture");
    open(&mut state);
    show(&mut state, vec![row("a", "1", RowState::Idle, 1)]);
    answered(&mut state, vec![answer("a", true)]);
    let effects = show(&mut state, vec![row("a", "1", RowState::Idle, 2)]);
    assert_eq!(asked(&effects), [], "only the prompt is there");
    let effects = show(&mut state, vec![row("a", "1", RowState::Working, 2)]);
    assert_eq!(asked(&effects), []);
    let effects = show(&mut state, vec![row("a", "1", RowState::Done, 3)]);
    assert_eq!(asked(&effects), [None]);
}

#[test]
fn a_short_turn_that_was_seen_in_two_halves_is_one_end() {
    let mut state = AppState::new("fixture");
    open(&mut state);
    show(&mut state, vec![row("a", "1", RowState::Idle, 1)]);
    answered(&mut state, vec![answer("a", true)]);
    show(&mut state, vec![row("a", "1", RowState::Idle, 2)]);
    let effects = show(&mut state, vec![row("a", "1", RowState::Idle, 3)]);
    assert_eq!(asked(&effects), [None]);
}

#[test]
fn a_gateway_without_the_list_is_not_asked_again_while_the_view_is_open() {
    let mut state = AppState::new("fixture");
    open(&mut state);
    show(&mut state, vec![row("a", "1", RowState::Working, 1)]);
    answered(&mut state, vec![answer("a", false)]);
    let effects = show(&mut state, vec![row("a", "1", RowState::Done, 3)]);
    assert_eq!(asked(&effects), []);
}

#[test]
fn a_view_that_closed_meanwhile_asks_for_nothing_more() {
    let mut state = AppState::new("fixture");
    open(&mut state);
    show(&mut state, vec![row("a", "1", RowState::Working, 1)]);
    answered(&mut state, vec![answer("a", true)]);
    show(&mut state, vec![row("a", "1", RowState::Done, 3)]);
    state.fleet = None;
    restart(&mut state);
    assert_eq!(asked(&waited(&mut state)), []);
}
