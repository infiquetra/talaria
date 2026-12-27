//! What a person can rely on in the saved rules view: the rule under the cursor is the one that
//! goes, and the view says what became of the removal.

use serde_json::json;
use talaria_core::permissions::permission_rules::{
    Lists, Phase, RulesEffect, RulesKey, RulesReply, RulesState, Scope, Unavailable, WriteOutcome,
};

fn lists(allowed: &[&str]) -> Lists {
    Lists::parse(&json!({"command_allowlist": allowed, "approvals": {"deny": ["never"]}})).unwrap()
}

/// A view that shows these allowed rules.
fn listed(allowed: &[&str]) -> RulesState {
    let mut state = RulesState::default();
    let Some(RulesEffect::Read(scope)) = state.open("main", Some("s-1"), false) else {
        panic!("the list is read")
    };
    state.reply(RulesReply::Read(scope, Ok(lists(allowed))));
    state
}

fn phase(state: &RulesState) -> &Phase {
    &state.view().expect("the view is open").phase
}

fn under_cursor(state: &RulesState) -> &str {
    let view = state.view().expect("the view is open");
    view.selected_rule().expect("a rule is selected").raw()
}

/// Confirm the removal of the rule under the cursor; the unchanged list lets it be sent.
fn send_removal(state: &mut RulesState) -> (Scope, Vec<String>) {
    let shown = state.view().unwrap().lists.clone();
    state.key(RulesKey::Remove);
    let Some(RulesEffect::Read(scope)) = state.key(RulesKey::Enter) else {
        panic!("the list is compared first")
    };
    let Some(RulesEffect::Write(scope, kept)) = state.reply(RulesReply::Read(scope, Ok(shown)))
    else {
        panic!("the removal is sent")
    };
    (
        scope,
        kept.iter().map(|rule| rule.raw().to_owned()).collect(),
    )
}

#[test]
fn the_cursor_reaches_every_rule_and_stops_at_both_ends() {
    let mut state = listed(&["a", "b", "c"]);
    let mut seen = Vec::new();
    for key in [
        RulesKey::Up,
        RulesKey::Down,
        RulesKey::Down,
        RulesKey::Down,
        RulesKey::Up,
        RulesKey::Up,
        RulesKey::Up,
    ] {
        assert_eq!(state.key(key), None);
        seen.push(under_cursor(&state).to_owned());
    }
    assert_eq!(seen, ["a", "b", "c", "c", "b", "a", "a"]);
}

#[test]
fn only_the_rule_under_the_cursor_is_removed() {
    let mut state = listed(&["a", "b", "c", "d", "e"]);
    for _ in 0..3 {
        state.key(RulesKey::Down);
    }
    let (_, kept) = send_removal(&mut state);
    assert_eq!(kept, ["a", "b", "c", "e"]);
}

#[test]
fn a_review_counts_every_copy_of_the_rule_that_goes() {
    let mut state = listed(&["twice", "once", "twice"]);
    state.key(RulesKey::Remove);
    assert_eq!(state.view().unwrap().removal_count(), 2);
    state.key(RulesKey::Escape);
    state.key(RulesKey::Down);
    state.key(RulesKey::Remove);
    assert_eq!(state.view().unwrap().removal_count(), 1);
}

#[test]
fn an_empty_list_has_nothing_to_remove() {
    let mut state = listed(&[]);
    for key in [RulesKey::Down, RulesKey::Up, RulesKey::Remove] {
        assert_eq!(state.key(key), None);
        assert_eq!(phase(&state), &Phase::List, "{key:?}");
    }
}

#[test]
fn reload_reads_again_from_the_top_where_reading_can_help() {
    let mut state = listed(&["a", "b"]);
    state.key(RulesKey::Down);
    let Some(RulesEffect::Read(scope)) = state.key(RulesKey::Reload) else {
        panic!("a reload reads the list")
    };
    let view = state.view().unwrap();
    assert_eq!(view.phase, Phase::Loading);
    assert_eq!(view.lists, Lists::default(), "no old rule stays on screen");
    // The read fails, and the person tries once more.
    state.reply(RulesReply::Read(scope, Err(Unavailable::Read)));
    assert_eq!(phase(&state), &Phase::Unavailable(Unavailable::Read));
    let Some(RulesEffect::Read(scope)) = state.key(RulesKey::Reload) else {
        panic!("a failed read can be repeated")
    };
    state.reply(RulesReply::Read(scope, Ok(lists(&["new", "b"]))));
    assert_eq!(under_cursor(&state), "new");

    // Nothing can be read from a remote gateway or without a session, however often one asks.
    for (session, remote, why) in [
        (Some("s-1"), true, Unavailable::Remote),
        (None, false, Unavailable::NoSession),
    ] {
        let mut state = RulesState::default();
        assert_eq!(state.open("main", session, remote), None);
        assert_eq!(state.key(RulesKey::Reload), None);
        assert_eq!(phase(&state), &Phase::Unavailable(why));
    }
}

#[test]
fn a_view_that_cannot_show_rules_says_why() {
    for (why, word) in [
        (Unavailable::Remote, "remote gateway"),
        (Unavailable::NoSession, "Open a session"),
        (Unavailable::Routes, "does not offer"),
        (Unavailable::Malformed, "not lists of text"),
        (Unavailable::Read, "could not read this profile"),
        (Unavailable::ReadBack, "Removal sent"),
    ] {
        assert!(why.text().contains(word), "{why:?}: {}", why.text());
    }
}

#[test]
fn the_result_says_what_became_of_the_removal() {
    let after = |outcome, now: &[&str]| {
        let mut state = listed(&["a", "b"]);
        let (scope, _) = send_removal(&mut state);
        state.reply(RulesReply::Written(scope, outcome, Some(lists(now))));
        let Phase::Result(text) = phase(&state).clone() else {
            panic!("a result is shown")
        };
        assert_eq!(state.view().unwrap().lists, lists(now), "{text}");
        text
    };
    assert_eq!(after(WriteOutcome::Accepted, &["b"]), "Rule removed.");
    let still = after(WriteOutcome::Accepted, &["a", "b"]);
    assert!(still.contains("still in the list"), "{still}");
    let changed = after(WriteOutcome::Accepted, &["b", "c"]);
    assert!(changed.contains("changed again"), "{changed}");
    let refused = after(WriteOutcome::Refused("managed"), &["a", "b"]);
    assert!(refused.contains("refused (managed)"), "{refused}");
    let unconfirmed = after(WriteOutcome::Unconfirmed, &["b"]);
    assert!(unconfirmed.contains("not confirmed"), "{unconfirmed}");
    let unsent = after(WriteOutcome::NotSent, &["a", "b"]);
    assert!(unsent.contains("not sent"), "{unsent}");
}

#[test]
fn a_removal_without_a_list_to_check_it_by_is_never_called_done() {
    for (outcome, why) in [
        (WriteOutcome::Accepted, Unavailable::ReadBack),
        (WriteOutcome::Unconfirmed, Unavailable::ReadBack),
        // Nothing was sent, so only the list is missing.
        (WriteOutcome::NotSent, Unavailable::Read),
    ] {
        let mut state = listed(&["a", "b"]);
        let (scope, _) = send_removal(&mut state);
        state.reply(RulesReply::Written(scope, outcome, None));
        assert_eq!(phase(&state), &Phase::Unavailable(why), "{outcome:?}");
        assert_eq!(state.view().unwrap().lists, Lists::default());
    }
}

#[test]
fn an_answer_to_another_removal_changes_nothing() {
    // An answer that comes after the view was opened anew.
    let mut state = listed(&["a", "b"]);
    let (old, _) = send_removal(&mut state);
    state.context_lost();
    let Some(RulesEffect::Read(scope)) = state.open("main", Some("s-1"), false) else {
        panic!("the list is read")
    };
    state.reply(RulesReply::Read(scope, Ok(lists(&["a", "b"]))));
    let late = RulesReply::Written(old.clone(), WriteOutcome::Accepted, Some(lists(&["b"])));
    state.reply(late.clone());
    assert_eq!(phase(&state), &Phase::List);
    assert_eq!(state.view().unwrap().lists, lists(&["a", "b"]));
    // The same while a new removal is on its way.
    let (new, _) = send_removal(&mut state);
    assert_ne!(new, old);
    state.reply(late);
    assert_eq!(phase(&state), &Phase::Writing { sent: true });

    // An answer that comes twice.
    state.reply(RulesReply::Written(
        new.clone(),
        WriteOutcome::Accepted,
        Some(lists(&["b"])),
    ));
    state.key(RulesKey::Enter);
    state.reply(RulesReply::Written(
        new,
        WriteOutcome::Accepted,
        Some(lists(&["other"])),
    ));
    assert_eq!(phase(&state), &Phase::List);
    assert_eq!(state.view().unwrap().lists, lists(&["b"]));
}

#[test]
fn a_view_belongs_to_one_profile_and_one_session() {
    let state = listed(&["a"]);
    let view = state.view().unwrap();
    assert_eq!(view.profile(), "main");
    assert!(view.belongs_to("main", Some("s-1")));
    assert!(!view.belongs_to("main", Some("s-2")));
    assert!(!view.belongs_to("main", None));
    assert!(!view.belongs_to("work", Some("s-1")));
}

#[test]
fn a_view_that_loses_its_session_says_whether_a_removal_was_under_way() {
    let mut state = listed(&["a"]);
    let text = state.context_lost().expect("the person is told");
    assert!(text.contains("closed"), "{text}");
    assert!(state.view().is_none());
    assert_eq!(state.context_lost(), None, "nothing is open any more");

    // Being compared is not yet being sent.
    let mut state = listed(&["a"]);
    state.key(RulesKey::Remove);
    state.key(RulesKey::Enter);
    let text = state.context_lost().unwrap();
    assert!(text.contains("closed"), "{text}");

    let mut state = listed(&["a"]);
    send_removal(&mut state);
    let text = state.context_lost().unwrap();
    assert!(text.contains("could not be confirmed"), "{text}");
}

#[test]
fn a_removal_can_be_left_before_it_is_sent() {
    for (keys, open) in [
        (vec![RulesKey::Escape], false),
        (vec![RulesKey::Quit], false),
        (vec![RulesKey::Interrupt], false),
        (vec![RulesKey::Remove, RulesKey::Escape], true),
        (vec![RulesKey::Remove, RulesKey::Interrupt], false),
    ] {
        let mut state = listed(&["a"]);
        for key in &keys {
            assert_eq!(state.key(*key), None, "{keys:?} sends nothing");
        }
        assert_eq!(state.view().is_some(), open, "{keys:?}");
    }
}

#[test]
fn a_second_open_does_not_disturb_the_first() {
    let mut state = listed(&["a", "b"]);
    state.key(RulesKey::Down);
    assert_eq!(state.open("work", Some("s-2"), false), None);
    assert_eq!(state.view().unwrap().profile(), "main");
    assert_eq!(under_cursor(&state), "b");
}

/// An answer of another shape must not be shown as "no rules".
#[test]
fn an_answer_of_another_shape_is_not_an_empty_list() {
    for odd in [
        json!([]),
        json!(null),
        json!({"approvals": []}),
        json!({"approvals": "off"}),
        json!({"command_allowlist": "ls"}),
        json!({"approvals": {"deny": {"ls": true}}}),
    ] {
        assert_eq!(Lists::parse(&odd), Err(Unavailable::Malformed), "{odd}");
    }
    assert_eq!(
        Lists::parse(&json!({"approvals": {}})),
        Ok(Lists::default())
    );
}
