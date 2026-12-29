//! The mark on the model that Talaria starts new sessions with.

use crate::model_drive as drive;

use drive::{PROFILE, SID, committed, one_mutate, open_loaded, press, saved_files, selected_key};
use hermes_contract::schemas::ModelOptionsResult;
use serde_json::json;
use talaria_core::models::{
    Effort, ModelsInput, ModelsState, PickerKey, PickerRow, RowKey, SavedChange, SavedDefault,
    SavedModels,
};
use talaria_core::mutation::MutationOutcome;

const LINE: &str = "New sessions start with this model.";

fn catalog() -> ModelOptionsResult {
    serde_json::from_value(json!({"provider":"a","model":"one","providers":[
        {"slug":"a","name":"Alpha","authenticated":true,"models":["one","two","quiet"],
         "capabilities":{"quiet":{"reasoning":false,"fast":true}}},
        {"slug":"b","name":"Beta","authenticated":true,"models":["two","part"]},
        {"slug":"c","name":"Gamma","authenticated":false,"models":[]}
    ]}))
    .unwrap()
}

fn chosen(provider: Option<&str>, model: Option<&str>) -> SavedDefault {
    SavedDefault {
        model: model.map(str::to_owned),
        provider: provider.map(str::to_owned),
        effort: None,
    }
}

fn saved(default: SavedDefault) -> SavedModels {
    let mut saved = SavedModels::empty();
    saved.favourites = vec!["a::two".into(), "b::two".into()];
    saved.apply(&SavedChange::Recent {
        profile: PROFILE.into(),
        provider: "a".into(),
        model: "two".into(),
    });
    saved.defaults.insert(PROFILE.into(), default);
    saved
}

fn is_marked(row: &PickerRow) -> bool {
    row.badges
        .iter()
        .chain(&row.tags)
        .any(|text| text == "default")
}

fn marked(state: &ModelsState) -> Vec<RowKey> {
    let view = state.view().expect("the picker is open");
    let rows = view.rows.iter().filter(|row| is_marked(row));
    rows.map(|row| row.key.clone().expect("a model row"))
        .collect()
}

fn row<'a>(state: &'a ModelsState, provider: &str, model: &str) -> &'a PickerRow {
    let key = RowKey::Model {
        provider: provider.into(),
        model: model.into(),
    };
    let view = state.view().expect("the picker is open");
    let index = view
        .rows
        .iter()
        .position(|row| row.key.as_ref() == Some(&key));
    &view.rows[index.expect("the row")]
}

fn select(state: &mut ModelsState, provider: &str, model: &str) {
    press(state, PickerKey::Home);
    for _ in 0..40 {
        if let Some(RowKey::Model {
            provider: p,
            model: m,
        }) = selected_key(state)
            && p == provider
            && m == model
        {
            return;
        }
        press(state, PickerKey::Down);
    }
    panic!("{provider}/{model} is not in the list");
}

fn details(state: &ModelsState) -> Vec<String> {
    state.view().unwrap().browse.unwrap().details.to_vec()
}

#[test]
fn every_row_of_the_saved_model_is_marked_and_its_details_say_why() {
    let mut state = open_loaded(
        catalog(),
        Some("high"),
        saved(chosen(Some("a"), Some("two"))),
    );
    let [recent, listed] = &marked(&state)[..] else {
        panic!("{:?}", marked(&state));
    };
    assert!(
        matches!(recent, RowKey::Recent { provider, model } if provider == "a" && model == "two")
    );
    assert!(
        matches!(listed, RowKey::Model { provider, model } if provider == "a" && model == "two")
    );
    assert_eq!(row(&state, "a", "one").badges, ["current"]);
    assert_eq!(row(&state, "a", "two").badges, ["default"]);
    assert!(!details(&state).iter().any(|line| line == LINE));
    select(&mut state, "a", "two");
    assert_eq!(details(&state)[0], LINE);
    assert!(!details(&state).iter().any(|line| line == "default"));

    // The star of the same model on another provider is another model.
    press(&mut state, PickerKey::ChipsNext);
    let [starred] = &marked(&state)[..] else {
        panic!("{:?}", marked(&state));
    };
    assert!(matches!(starred, RowKey::Favourite { provider, .. } if provider == "a"));
}

#[test]
fn the_mark_comes_after_a_badge_that_matters_more() {
    let state = open_loaded(
        catalog(),
        Some("high"),
        saved(chosen(Some("a"), Some("one"))),
    );
    let current = row(&state, "a", "one");
    assert_eq!(current.badges, ["current"]);
    assert_eq!(current.tags, ["default"]);
    let state = open_loaded(
        catalog(),
        Some("high"),
        saved(chosen(Some("a"), Some("quiet"))),
    );
    let quiet = row(&state, "a", "quiet");
    assert_eq!(quiet.badges, ["effort not offered"]);
    assert_eq!(quiet.tags, ["default", "fast"]);
}

#[test]
fn nothing_is_marked_without_a_saved_model_of_this_profile() {
    let effort = SavedDefault {
        effort: Some(Effort::High),
        ..SavedDefault::default()
    };
    let mut elsewhere = saved(chosen(Some("a"), Some("two")));
    elsewhere.defaults = [("elsewhere".to_owned(), chosen(Some("a"), Some("two")))].into();
    for saved in [
        SavedModels::empty(),
        saved(effort),
        saved(chosen(Some("a"), None)),
        saved(chosen(None, Some("two"))),
        elsewhere,
    ] {
        let state = open_loaded(catalog(), Some("high"), saved);
        assert_eq!(marked(&state), []);
        assert_eq!(state.view().unwrap().banner, None);
    }
}

#[test]
fn a_saved_model_that_is_gone_is_named_and_marks_nothing() {
    let mut state = open_loaded(
        catalog(),
        Some("high"),
        saved(chosen(Some("a"), Some("gone"))),
    );
    assert_eq!(marked(&state), []);
    let banner = state.view().unwrap().banner.unwrap().to_owned();
    assert_eq!(
        banner,
        "Saved for new sessions, but not in the list: gone on Alpha"
    );
    // A key does not take the line away.
    press(&mut state, PickerKey::Down);
    assert_eq!(state.view().unwrap().banner, Some(banner.as_str()));

    let state = open_loaded(
        catalog(),
        Some("high"),
        saved(chosen(Some("c"), Some("two"))),
    );
    assert_eq!(marked(&state), []);
    assert_eq!(
        state.view().unwrap().banner,
        Some("Saved for new sessions, but not in the list: two on Gamma (not set up)")
    );

    // A provider that lists only a part of its models: a new session still asks for this one.
    let mut part = catalog();
    part.providers[0].total_models = Some(40);
    let state = open_loaded(part, Some("high"), saved(chosen(Some("a"), Some("gone"))));
    assert_eq!(marked(&state), []);
    assert_eq!(
        state.view().unwrap().banner,
        Some("New sessions start with gone on Alpha, which this list leaves out")
    );
}

#[test]
fn the_mark_moves_when_hermes_took_the_change_and_not_before() {
    let mut state = open_loaded(
        catalog(),
        Some("high"),
        saved(chosen(Some("a"), Some("one"))),
    );
    let open = |state: &mut ModelsState| {
        state.update(ModelsInput::OpenPicker {
            session_id: Some(SID.into()),
            profile: PROFILE.into(),
        });
    };
    select(&mut state, "a", "two");
    press(&mut state, PickerKey::ToggleScope);
    let request = one_mutate(&press(&mut state, PickerKey::Enter));
    open(&mut state);
    assert!(is_marked(row(&state, "a", "one")) && !is_marked(row(&state, "a", "two")));

    let mut refused = open_loaded(
        catalog(),
        Some("high"),
        saved(chosen(Some("a"), Some("one"))),
    );
    select(&mut refused, "a", "two");
    press(&mut refused, PickerKey::ToggleScope);
    let other = one_mutate(&press(&mut refused, PickerKey::Enter));
    let effects = refused.update(ModelsInput::MutationReturned {
        request: other,
        outcome: MutationOutcome::Refused {
            reason: "model_resolution_failed".to_owned(),
            field: None,
            detail: None,
            rpc_code: -1,
        },
    });
    assert!(saved_files(&effects).is_empty());
    open(&mut refused);
    assert!(is_marked(row(&refused, "a", "one")) && !is_marked(row(&refused, "a", "two")));

    let effects = state.update(ModelsInput::MutationReturned {
        request,
        outcome: committed(json!({"model": "two", "provider": "a", "revision": 13})),
    });
    assert_eq!(saved_files(&effects).len(), 1);
    assert!(is_marked(row(&state, "a", "two")) && !is_marked(row(&state, "a", "one")));
}

#[test]
fn the_picker_says_what_stands_in_the_file_when_it_opens() {
    let mut state = open_loaded(
        catalog(),
        Some("high"),
        saved(chosen(Some("a"), Some("one"))),
    );
    let version = state.take_saved_read().expect("the file is read");
    assert_eq!(state.take_saved_read(), None, "once for each opening");
    // Another window saved another model.
    state.adopt_saved(version, Ok(saved(chosen(Some("a"), Some("two")))));
    assert!(is_marked(row(&state, "a", "two")) && !is_marked(row(&state, "a", "one")));

    // A change of this window is newer than a copy that was read before it.
    press(&mut state, PickerKey::Refresh);
    select(&mut state, "a", "quiet");
    press(&mut state, PickerKey::ToggleFavourite);
    state.adopt_saved(version, Ok(SavedModels::empty()));
    assert!(is_marked(row(&state, "a", "two")));
    assert_eq!(state.take_saved_read(), None, "the write is under way");
    state.update(ModelsInput::FileSaved);
    let version = state.take_saved_read().expect("read again after the write");

    // A file that cannot be read gives a new session no model.
    state.adopt_saved(version, Err("not JSON".into()));
    assert_eq!(marked(&state), []);
}

#[test]
fn a_write_that_failed_does_not_leave_the_mark_on_the_new_model() {
    let mut state = open_loaded(
        catalog(),
        Some("high"),
        saved(chosen(Some("a"), Some("one"))),
    );
    state.take_saved_read();
    select(&mut state, "a", "two");
    press(&mut state, PickerKey::ToggleScope);
    let request = one_mutate(&press(&mut state, PickerKey::Enter));
    state.update(ModelsInput::MutationReturned {
        request,
        outcome: committed(json!({"model": "two", "provider": "a", "revision": 13})),
    });
    state.update(ModelsInput::FileFailed {
        reason: "disk full".into(),
    });
    let version = state.take_saved_read().expect("the file is read");
    state.adopt_saved(version, Ok(saved(chosen(Some("a"), Some("one")))));
    state.update(ModelsInput::OpenPicker {
        session_id: Some(SID.into()),
        profile: PROFILE.into(),
    });
    assert!(is_marked(row(&state, "a", "one")) && !is_marked(row(&state, "a", "two")));
}

#[test]
fn a_hermes_that_takes_no_model_for_a_new_session_marks_nothing() {
    let mut state = open_loaded(
        catalog(),
        Some("high"),
        saved(chosen(Some("a"), Some("two"))),
    );
    state.set_model_for_new_sessions(false);
    press(&mut state, PickerKey::Refresh);
    assert_eq!(marked(&state), []);
    assert_eq!(state.view().unwrap().banner, None);
}
