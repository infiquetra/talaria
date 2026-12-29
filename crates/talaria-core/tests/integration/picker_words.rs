//! The search of the picker in the messages: when it asks, what it lists, and where the cursor is.

use serde_json::json;
use talaria_core::directory::rows::{DirectoryRow, RowKey, RowOrigin};
use talaria_core::directory::state::{
    PickerAction, PickerEffect, PickerInput, PickerState, update,
};
use talaria_core::directory::words::{
    Answer, Found, FoundLine, Token, WordsEffect, WordsInput, WordsNote,
};
use talaria_core::put_away::{self, Numbers, Outcome};

const PAGE: usize = 5;

fn key(profile: &str, id: &str) -> RowKey {
    RowKey {
        profile: profile.to_owned(),
        session_id: id.to_owned(),
    }
}

fn title(profile: &str, id: &str, origin: RowOrigin) -> DirectoryRow {
    DirectoryRow {
        key: key(profile, id),
        title: format!("zebra {id}"),
        source: None,
        started_at: None,
        details: None,
        message_count: 1,
        running: false,
        model: None,
        origin,
    }
}

fn found(profile: &str, id: &str, root: &str, is_archived: bool) -> Found {
    let row = json!({
        "session_id": id, "lineage_root": root, "role": "user", "title": format!("Notes {id}"),
        "archived": is_archived, "message_count": 3,
    });
    let line = FoundLine::new(None, "the >>>zebra<<<", "zebra", |_| None);
    Found::from_row(profile, &row, line).unwrap()
}

/// A picker with the two profiles, whose gateway filters the titles.
fn picker() -> PickerState {
    let mut state = PickerState::new();
    let opened = PickerInput::Opened {
        profiles: vec!["one".into(), "two".into()],
        foreground: None,
        scope_note: None,
        cached: vec![],
        generation: 1,
    };
    update(&mut state, opened, PAGE);
    let capabilities = PickerInput::Capabilities {
        generation: 1,
        picker: true,
        cursor: true,
    };
    update(&mut state, capabilities, PAGE);
    act(&mut state, PickerAction::Search);
    state
}

fn act(state: &mut PickerState, action: PickerAction) -> Vec<PickerEffect> {
    update(state, PickerInput::Action(action), PAGE)
}

fn words(state: &mut PickerState, input: WordsInput) -> Vec<PickerEffect> {
    update(state, PickerInput::Words(Box::new(input)), PAGE)
}

fn pause(effects: &[PickerEffect]) -> Token {
    let mut pauses = effects.iter().filter_map(|effect| match effect {
        PickerEffect::Words(WordsEffect::Pause(token)) => Some(*token),
        _ => None,
    });
    let token = pauses.next().expect("a pause");
    assert!(pauses.next().is_none());
    token
}

fn generation(effects: &[PickerEffect]) -> u64 {
    effects
        .iter()
        .find_map(|effect| match effect {
            PickerEffect::List { generation } => Some(*generation),
            _ => None,
        })
        .expect("a list of titles")
}

/// Type the word and stop: the search is on its way.
fn search(state: &mut PickerState) -> (Token, u64) {
    let typed = update(state, PickerInput::Paste("zebra".into()), PAGE);
    let token = pause(&typed);
    let asked = words(state, WordsInput::Rested(token));
    assert!(matches!(
        asked.as_slice(),
        [PickerEffect::Words(WordsEffect::Find { query, profiles, .. })]
            if query == "zebra" && profiles == &["one", "two"]
    ));
    (token, generation(&typed))
}

fn answer(state: &mut PickerState, token: Token, profile: &str, found: Vec<Found>) {
    let answered = WordsInput::Answered {
        token,
        profile: profile.into(),
        result: Ok(Answer {
            found,
            has_more: false,
        }),
    };
    assert!(words(state, answered).is_empty());
}

fn titles(
    state: &mut PickerState,
    generation: u64,
    profile: &str,
    ids: &[&str],
    next: Option<&str>,
) {
    let page = PickerInput::Page {
        generation,
        profile: profile.into(),
        rows: ids
            .iter()
            .map(|id| title(profile, id, RowOrigin::Stored))
            .collect(),
        skipped: 0,
        next_cursor: next.map(str::to_owned),
    };
    update(state, page, PAGE);
}

fn ids(state: &PickerState) -> Vec<&str> {
    let rows = state.visible_rows().into_iter();
    rows.map(|row| row.key.session_id.as_str()).collect()
}

fn selected(state: &PickerState) -> &str {
    &state.selected().expect("a selected row").key.session_id
}

#[test]
fn only_the_last_key_of_a_word_asks_and_the_titles_do_not_wait() {
    let mut state = picker();
    let mut tokens = Vec::new();
    for (count, letter) in "zebra".chars().enumerate() {
        let effects = update(&mut state, PickerInput::Text(letter), PAGE);
        assert!(matches!(effects[0], PickerEffect::List { .. }));
        assert_eq!(effects.len(), if count < 2 { 1 } else { 2 }, "{effects:?}");
        if count >= 2 {
            tokens.push(pause(&effects));
        }
    }
    let last = tokens.pop().unwrap();
    for old in tokens {
        assert!(words(&mut state, WordsInput::Rested(old)).is_empty());
    }
    assert_eq!(words(&mut state, WordsInput::Rested(last)).len(), 1);
    // The same rest asks once.
    assert!(words(&mut state, WordsInput::Rested(last)).is_empty());
}

#[test]
fn found_ones_are_last_and_nothing_is_listed_twice() {
    let mut state = picker();
    let (token, generation) = search(&mut state);
    titles(&mut state, generation, "one", &["a", "root"], None);
    assert_eq!(state.found_notes(), [WordsNote::Searching]);
    answer(
        &mut state,
        token,
        "one",
        vec![
            found("one", "b", "b", false),
            found("one", "a", "a", false),
            found("one", "tip", "root", false),
        ],
    );
    answer(&mut state, token, "two", vec![found("two", "a", "a", true)]);
    assert_eq!(ids(&state), ["a", "root", "b", "a"]);
    assert_eq!(state.found().len(), 2);
    assert!(state.found_notes().is_empty());
    assert_eq!(selected(&state), "a");
    act(&mut state, PickerAction::Bottom);
    assert!(state.is_on_found());
    assert_eq!(state.selected().unwrap().key, key("two", "a"));
    // The first Enter keeps the search, the second one opens.
    update(&mut state, PickerInput::Enter, PAGE);
    assert_eq!(
        act(&mut state, PickerAction::Open),
        [PickerEffect::Open(key("two", "a"))]
    );
}

#[test]
fn when_all_found_ones_are_titles_it_says_that_there_is_no_other() {
    let mut state = picker();
    let (token, generation) = search(&mut state);
    titles(&mut state, generation, "one", &["a"], None);
    answer(
        &mut state,
        token,
        "one",
        vec![found("one", "a", "a", false)],
    );
    answer(&mut state, token, "two", vec![]);
    assert_eq!(state.found_notes(), [WordsNote::NoOther]);
}

#[test]
fn a_late_answer_to_an_older_search_changes_nothing() {
    let mut state = picker();
    let (old, _) = search(&mut state);
    let typed = update(&mut state, PickerInput::Text('s'), PAGE);
    answer(&mut state, old, "one", vec![found("one", "b", "b", false)]);
    assert!(ids(&state).is_empty());
    let new = pause(&typed);
    let _ = words(&mut state, WordsInput::Rested(new));
    answer(&mut state, old, "one", vec![found("one", "b", "b", false)]);
    assert!(ids(&state).is_empty());
    answer(&mut state, new, "one", vec![found("one", "c", "c", false)]);
    assert_eq!(ids(&state), ["c"]);
    // Fewer letters than a search needs, and the rows are gone.
    update(&mut state, PickerInput::Escape, PAGE);
    assert!(ids(&state).is_empty() && state.found_notes().is_empty());
    answer(&mut state, new, "two", vec![found("two", "d", "d", false)]);
    assert!(ids(&state).is_empty());
}

#[test]
fn an_answer_for_a_picker_that_closed_is_none_for_the_next_one() {
    let mut first = picker();
    let (old, _) = search(&mut first);
    let mut next = PickerState::new();
    let opened = PickerInput::Opened {
        profiles: vec!["one".into(), "two".into()],
        foreground: None,
        scope_note: None,
        cached: vec![],
        generation: 7,
    };
    update(&mut next, opened, PAGE);
    let capabilities = PickerInput::Capabilities {
        generation: 7,
        picker: true,
        cursor: true,
    };
    update(&mut next, capabilities, PAGE);
    act(&mut next, PickerAction::Search);
    search(&mut next);
    answer(&mut next, old, "one", vec![found("one", "b", "b", false)]);
    assert!(ids(&next).is_empty());
}

#[test]
fn the_selected_row_stays_selected_wherever_rows_come_in() {
    let mut state = picker();
    let (token, generation) = search(&mut state);
    answer(
        &mut state,
        token,
        "one",
        vec![
            found("one", "b", "b", false),
            found("one", "tip", "root", false),
        ],
    );
    act(&mut state, PickerAction::Down);
    assert_eq!(selected(&state), "tip");
    titles(&mut state, generation, "two", &["x", "y", "z"], None);
    assert_eq!(selected(&state), "tip");
    let live = PickerInput::Listed {
        generation,
        profile: "one".into(),
        origin: RowOrigin::Live,
        rows: vec![title("one", "w", RowOrigin::Live)],
        skipped: 0,
    };
    update(&mut state, live, PAGE);
    assert_eq!(selected(&state), "tip");
    // The list of titles names the conversation by its first part.
    titles(&mut state, generation, "one", &["q", "root"], None);
    assert_eq!(selected(&state), "root");
    assert_eq!(ids(&state).last(), Some(&"b"));
    answer(
        &mut state,
        token,
        "two",
        vec![found("two", "e", "e", false)],
    );
    assert_eq!(selected(&state), "root");
}

#[test]
fn the_rest_of_the_titles_comes_before_the_found_ones() {
    let mut state = picker();
    let (token, generation) = search(&mut state);
    titles(&mut state, generation, "one", &["a"], Some("more"));
    answer(
        &mut state,
        token,
        "one",
        vec![found("one", "b", "b", false)],
    );
    let effects = act(&mut state, PickerAction::Down);
    assert!(matches!(effects.as_slice(), [PickerEffect::List { .. }]));
    assert_eq!(selected(&state), "a");
    // It is on its way, and the person goes on.
    assert!(act(&mut state, PickerAction::Down).is_empty());
    assert_eq!(selected(&state), "b");
    let next = self::generation(&effects);
    titles(&mut state, next, "one", &["c"], None);
    assert_eq!((selected(&state), ids(&state)), ("b", vec!["a", "c", "b"]));
}

#[test]
fn a_profile_that_comes_into_view_is_asked_once() {
    let mut state = picker();
    update(&mut state, PickerInput::Paste("zebra".into()), PAGE);
    update(&mut state, PickerInput::Enter, PAGE);
    act(&mut state, PickerAction::ProfileNext);
    let refreshed = act(&mut state, PickerAction::Refresh);
    let asked = words(&mut state, WordsInput::Rested(pause(&refreshed)));
    let of = |effects: &[PickerEffect]| match effects {
        [PickerEffect::Words(WordsEffect::Find { profiles, .. })] => profiles.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(of(&asked), ["one"]);
    assert_eq!(of(&act(&mut state, PickerAction::ProfileNext)), ["two"]);
    assert!(act(&mut state, PickerAction::ProfileNext).is_empty());
}

#[test]
fn a_refresh_keeps_the_found_ones_until_the_new_answer() {
    let mut state = picker();
    let (token, _) = search(&mut state);
    answer(
        &mut state,
        token,
        "one",
        vec![found("one", "b", "b", false)],
    );
    answer(&mut state, token, "two", vec![]);
    update(&mut state, PickerInput::Enter, PAGE);
    let again = pause(&act(&mut state, PickerAction::Refresh));
    assert_eq!(ids(&state), ["b"]);
    let _ = words(&mut state, WordsInput::Rested(again));
    answer(
        &mut state,
        again,
        "one",
        vec![found("one", "c", "c", false)],
    );
    assert_eq!(ids(&state), ["c"]);
}

#[test]
fn the_archived_ones_are_not_searched_by_their_messages() {
    let mut state = picker();
    let (token, _) = search(&mut state);
    answer(
        &mut state,
        token,
        "one",
        vec![found("one", "b", "b", false)],
    );
    update(&mut state, PickerInput::Enter, PAGE);
    let effects = act(&mut state, PickerAction::Archived);
    assert!(matches!(
        effects.as_slice(),
        [PickerEffect::ListArchived { .. }]
    ));
    assert!(ids(&state).is_empty() && !state.searches_messages());
    pause(&act(&mut state, PickerAction::Archived));
}

#[test]
fn an_archived_one_is_not_archived_again() {
    let mut state = picker();
    let (token, _) = search(&mut state);
    answer(&mut state, token, "one", vec![found("one", "b", "b", true)]);
    update(&mut state, PickerInput::Enter, PAGE);
    assert_eq!(state.selected().unwrap().origin, RowOrigin::Archived);
    assert!(act(&mut state, PickerAction::Archive).is_empty());
    assert!(state.notice().unwrap().contains("archived already"));
}

#[test]
fn a_new_title_and_an_archive_reach_a_found_one() {
    let mut state = picker();
    let (token, generation) = search(&mut state);
    titles(&mut state, generation, "one", &["a", "c"], None);
    let both = vec![found("one", "b", "b", false), found("one", "a", "a", false)];
    answer(&mut state, token, "one", both);
    update(&mut state, PickerInput::Enter, PAGE);
    act(&mut state, PickerAction::Bottom);
    act(&mut state, PickerAction::Rename);
    update(&mut state, PickerInput::Text('!'), PAGE);
    let renamed = update(&mut state, PickerInput::Enter, PAGE);
    assert_eq!(
        renamed,
        [PickerEffect::Rename {
            key: key("one", "b"),
            title: "Notes b!".into()
        }]
    );
    let renamed = PickerInput::Renamed {
        key: key("one", "b"),
        title: "Notes b!".into(),
    };
    update(&mut state, renamed, PAGE);
    assert_eq!(state.selected().unwrap().title, "Notes b!");

    // The next title is the next one to do, not the same conversation further down.
    act(&mut state, PickerAction::Top);
    let archive = act(&mut state, PickerAction::Archive);
    assert!(matches!(archive.as_slice(), [PickerEffect::PutAway(_)]));
    for input in [
        put_away::Input::Sent(1),
        put_away::Input::Answered {
            op: 1,
            outcome: Outcome::Archived(Numbers {
                revision: 1,
                generation: 1,
            }),
        },
    ] {
        update(&mut state, PickerInput::PutAway(Box::new(input)), PAGE);
    }
    assert_eq!(selected(&state), "c");
}
