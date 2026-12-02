//! Shared completion keys. Issue #223, scenario "completion actions parse and coexist".

use std::collections::BTreeMap;

use talaria_tui::keys::{Action, KeyChord, KeyMap};

fn labels(map: &KeyMap, action: Action) -> Vec<String> {
    map.chords(action).iter().map(KeyChord::label).collect()
}

#[test]
fn completion_actions_parse_and_coexist() {
    let (map, notices) = KeyMap::from_entries(&BTreeMap::new());
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(Action::ALL.len(), 218);
    for name in [
        "completion_next",
        "completion_prev",
        "completion_accept",
        "completion_close",
    ] {
        assert!(Action::from_config_name(name).is_some(), "{name}");
    }
    assert_eq!(labels(&map, Action::CompletionNext), ["Down", "Ctrl+N"]);
    assert_eq!(labels(&map, Action::CompletionPrev), ["Up", "Ctrl+P"]);
    assert_eq!(labels(&map, Action::CompletionAccept), ["Tab"]);
    assert_eq!(labels(&map, Action::CompletionClose), ["Esc"]);

    let mut entries = BTreeMap::new();
    entries.insert("completion_close".into(), vec!["ctrl+g".into()]);
    let (map, notices) = KeyMap::from_entries(&entries);
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(labels(&map, Action::CompletionClose), ["Ctrl+G"]);

    let mut entries = BTreeMap::new();
    entries.insert("completion_next".into(), vec!["ctrl+g".into()]);
    entries.insert("completion_prev".into(), vec!["ctrl+g".into()]);
    let (map, notices) = KeyMap::from_entries(&entries);
    let lost = notices.iter().any(|notice| {
        notice.contains("completion_prev")
            && notice.contains("Ctrl+G")
            && notice.contains("completion_next")
    });
    assert!(lost, "{notices:?}");
    assert_eq!(labels(&map, Action::CompletionNext), ["Ctrl+G"]);
    assert!(
        !labels(&map, Action::CompletionPrev)
            .iter()
            .any(|label| label == "Ctrl+G")
    );

    let mut entries = BTreeMap::new();
    entries.insert("completion_close".into(), vec!["esc".into()]);
    let (_map, notices) = KeyMap::from_entries(&entries);
    assert!(
        notices.is_empty(),
        "a chord shared with the composer is not a conflict: {notices:?}"
    );
}

#[test]
fn slash_argument_completion_edits_the_composer_at_its_byte_caret() {
    use hermes_contract::schemas::CompletionItem;
    use talaria_core::attachments::{Accept, accept, mention_at};
    use talaria_tui::composer::Composer;

    let mut composer = Composer::new(KeyMap::defaults());
    composer.load("/skill déjà @".into());
    for (how, text, expected) in [
        (Accept::Complete, "@folder:src/", "/skill déjà @src/"),
        (
            Accept::Insert,
            "@file:path with spaces.rs",
            "/skill déjà @file:\"path with spaces.rs\" ",
        ),
    ] {
        let item = CompletionItem {
            text: text.into(),
            display: String::new(),
            meta: String::new(),
            kind: None,
        };
        let query = mention_at(composer.text(), composer.caret()).expect("active slash argument");
        let edit = accept(composer.text(), &query, &item, how);
        composer.replace_range(
            query.start..composer.caret(),
            &edit.draft[query.start..edit.caret],
        );
        assert_eq!(composer.text(), expected);
        assert_eq!(composer.caret(), expected.len());
    }
}
