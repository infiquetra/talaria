//! What a person can rely on when they set up a provider: the thing under the cursor is the thing
//! that changes, what the form shows is what is sent, and a change whose answer was lost is
//! looked up and not repeated.

use crate::providers_support as support;

use std::time::{Duration, Instant};

use serde_json::json;
use support::{account, catalogue, endpoint, env, open, provider, screen, step};
use talaria_core::providers::{
    AccountStatus, ApiKeyChange, Endpoint, EndpointCheck, EndpointDraft, EndpointList, Failure,
    KeyCheck, OpenTarget, PollReply, PollStatus, ProvidersAction, ProvidersEffect, ProvidersInput,
    ProvidersKey, ProvidersState, ProvidersTab, SignInStart, browse, update, view,
};

use ProvidersKey as K;

fn press(state: &mut ProvidersState, key: K) -> Vec<ProvidersEffect> {
    step(state, ProvidersInput::Key(key))
}

fn act(state: &mut ProvidersState, action: ProvidersAction) -> Vec<ProvidersEffect> {
    press(state, K::Action(action))
}

fn type_in(state: &mut ProvidersState, text: &str) {
    for c in text.chars() {
        press(state, K::Char(c));
    }
}

fn list(endpoints: Vec<Endpoint>) -> EndpointList {
    EndpointList {
        endpoints,
        ..EndpointList::default()
    }
}

/// `count` providers with a key each, as many accounts and as many endpoints, all read.
fn full(tab: ProvidersTab, count: usize) -> ProvidersState {
    let (mut state, _) = open(OpenTarget::Tab(tab), true);
    let n = |n: usize| format!("{n:02}");
    let rows = (0..count)
        .map(|i| {
            env(
                &format!("KEY_{}", n(i)),
                &format!("p{}", n(i)),
                &format!("Provider {}", n(i)),
                true,
            )
        })
        .collect();
    let accounts = (0..count)
        .map(|i| {
            let id = format!("a{}", n(i));
            account(
                &id,
                &format!("Account {}", n(i)),
                true,
                AccountStatus::NotSignedIn,
            )
        })
        .collect();
    let endpoints = (0..count)
        .map(|i| {
            endpoint(
                &format!("e{}", n(i)),
                &format!("End {}", n(i)),
                "http://h",
                "m",
            )
        })
        .collect();
    step(&mut state, ProvidersInput::EnvLoaded(Ok(rows)));
    step(
        &mut state,
        ProvidersInput::OptionsLoaded(Ok(catalogue(vec![]))),
    );
    step(&mut state, ProvidersInput::OauthLoaded(Ok(accounts)));
    step(
        &mut state,
        ProvidersInput::EndpointsLoaded(Ok(list(endpoints))),
    );
    state
}

fn under_cursor(state: &ProvidersState) -> String {
    let shown = screen(state);
    let selected = shown.selected.expect("a row is selected");
    shown.rows[selected].clone()
}

// --- moving about ---------------------------------------------------------------------------

#[test]
fn the_cursor_moves_the_same_way_in_every_list() {
    for (tab, first) in [
        (ProvidersTab::Keys, "Provider 00"),
        (ProvidersTab::Accounts, "Account 00"),
        (ProvidersTab::Endpoints, "+ Add an endpoint"),
    ] {
        let mut state = full(tab, 25);
        let last = screen(&state).rows.len() - 1;
        assert!(under_cursor(&state).starts_with(first));
        for (key, at) in [
            (K::Up, 0),
            (K::Down, 1),
            (K::Down, 2),
            (K::Up, 1),
            (K::PageDown, 11),
            (K::PageUp, 1),
            (K::PageUp, 0),
            (K::End, last),
            (K::Down, last),
            (K::PageDown, last),
            (K::Up, last - 1),
            (K::Home, 0),
        ] {
            press(&mut state, key.clone());
            assert_eq!(screen(&state).selected, Some(at), "{tab:?} {key:?}");
        }
    }
}

/// The list of everything has headings. The cursor passes over them.
#[test]
fn the_cursor_never_rests_on_a_heading() {
    let mut state = full(ProvidersTab::All, 12);
    let choosable: Vec<usize> = browse::view(&state)
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.key.is_some())
        .map(|(index, _)| index)
        .collect();
    let last = choosable.len() - 1;
    press(&mut state, K::Home);
    for (key, at) in [
        (K::Up, 0),
        (K::Down, 1),
        (K::PageDown, 11),
        (K::PageUp, 1),
        (K::PageUp, 0),
        (K::End, last),
        (K::Down, last),
        (K::Up, last - 1),
        (K::PageDown, last),
        (K::Home, 0),
    ] {
        press(&mut state, key.clone());
        assert_eq!(
            browse::view(&state).selected,
            Some(choosable[at]),
            "{key:?}"
        );
    }
}

#[test]
fn what_is_typed_narrows_the_list_and_can_be_taken_back() {
    for tab in [
        ProvidersTab::Keys,
        ProvidersTab::Accounts,
        ProvidersTab::Endpoints,
        ProvidersTab::All,
    ] {
        let mut state = full(tab, 12);
        let all = screen(&state).rows.len();
        type_in(&mut state, "11");
        assert_eq!(screen(&state).filter, "11");
        assert!(under_cursor(&state).contains("11"), "{tab:?}");
        assert!(screen(&state).rows.len() < all);
        press(&mut state, K::Backspace);
        assert_eq!(screen(&state).filter, "1");
        press(&mut state, K::Clear);
        assert_eq!(screen(&state).rows.len(), all);
        press(&mut state, K::Paste("07".into()));
        assert!(under_cursor(&state).contains("07"), "{tab:?}");
        press(&mut state, K::CtrlU);
        press(&mut state, K::Paste("0\u{1b}7".into()));
        assert_eq!(screen(&state).filter, "", "{tab:?}: not a word");
        type_in(&mut state, "nothing like it");
        let shown = screen(&state);
        assert!(
            shown.selected.is_none() || shown.rows.len() == 1,
            "{shown:?}"
        );
        assert!(press(&mut state, K::Enter).is_empty(), "{tab:?}");
        assert!(act(&mut state, ProvidersAction::Remove).is_empty());
        assert!(screen(&state).card.is_none());
    }
}

#[test]
fn enter_and_remove_act_on_the_row_under_the_cursor() {
    for (tab, enter, remove) in [
        (ProvidersTab::Keys, "Provider 02", "Provider 02"),
        (ProvidersTab::Accounts, "Account 02", "Account 02"),
        (ProvidersTab::Endpoints, "Name: End 01", "End 01"),
    ] {
        let mut state = full(tab, 5);
        press(&mut state, K::Down);
        press(&mut state, K::Down);
        let card = |state: &ProvidersState| {
            let shown = screen(state);
            let card = shown.card.map(|card| card.lines.join("\n"));
            card.unwrap_or_else(|| shown.notice.unwrap_or_default())
        };
        press(&mut state, K::Enter);
        assert!(card(&state).contains(enter), "{tab:?}: {}", card(&state));
        let mut state = full(tab, 5);
        press(&mut state, K::Down);
        press(&mut state, K::Down);
        act(&mut state, ProvidersAction::Remove);
        assert!(card(&state).contains(remove), "{tab:?}: {}", card(&state));
    }
    // There is nothing to delete behind "Add an endpoint".
    let mut state = full(ProvidersTab::Endpoints, 1);
    assert!(act(&mut state, ProvidersAction::Remove).is_empty());
    assert!(screen(&state).card.is_none());
}

/// Each view reads what it shows, once.
#[test]
fn a_view_that_is_opened_for_the_first_time_reads_its_list() {
    use ProvidersEffect::{LoadEndpoints, LoadEnv, LoadOauth, LoadOptions};
    let (mut state, effects) = open(OpenTarget::Tab(ProvidersTab::Accounts), true);
    assert_eq!(effects, [LoadOauth]);
    assert_eq!(press(&mut state, K::Tab), [LoadEndpoints]);
    assert_eq!(press(&mut state, K::Tab), [LoadEnv, LoadOptions]);
    assert_eq!(screen(&state).tab, ProvidersTab::All);
    assert_eq!(press(&mut state, K::Tab), [], "on their way");
    assert_eq!(screen(&state).tab, ProvidersTab::Keys);
    let tabs: Vec<ProvidersTab> = (0..4)
        .map(|_| {
            press(&mut state, K::BackTab);
            screen(&state).tab
        })
        .collect();
    let back = [
        ProvidersTab::All,
        ProvidersTab::Endpoints,
        ProvidersTab::Accounts,
        ProvidersTab::Keys,
    ];
    assert_eq!(tabs, back);

    let (mut state, _) = open(OpenTarget::Tab(ProvidersTab::Endpoints), true);
    act(&mut state, ProvidersAction::PrevTab);
    let effects = act(&mut state, ProvidersAction::PrevTab);
    assert_eq!(effects, [LoadEnv, LoadOptions], "a key without its state");
    step(&mut state, ProvidersInput::EnvLoaded(Ok(vec![])));
    act(&mut state, ProvidersAction::NextTab);
    assert_eq!(
        act(&mut state, ProvidersAction::PrevTab),
        [],
        "read or on its way"
    );
}

#[test]
fn the_details_can_be_read_from_top_to_bottom() {
    let mut state = full(ProvidersTab::Keys, 1);
    act(&mut state, ProvidersAction::Details);
    let at = |state: &ProvidersState| browse::view(state).details_scroll;
    for (key, scroll) in [
        (K::Up, 0),
        (K::Down, 1),
        (K::PageDown, 11),
        (K::Up, 10),
        (K::PageUp, 0),
        (K::End, usize::MAX),
        (K::Home, 0),
    ] {
        press(&mut state, key.clone());
        assert_eq!(at(&state), scroll, "{key:?}");
    }
    assert!(browse::view(&state).details_open);
    press(&mut state, K::Esc);
    assert!(!browse::view(&state).details_open);
    assert!(state.is_open(), "only the details close");
}

/// A list that is read again keeps the cursor on the same thing, wherever it is now.
#[test]
fn a_new_list_keeps_the_cursor_on_the_same_thing() {
    let mut state = full(ProvidersTab::Accounts, 3);
    press(&mut state, K::End);
    let accounts = ["a02", "a00"].map(|id| {
        let name = format!("Account {}", &id[1..]);
        account(id, &name, true, AccountStatus::NotSignedIn)
    });
    step(
        &mut state,
        ProvidersInput::OauthLoaded(Ok(accounts.to_vec())),
    );
    assert!(under_cursor(&state).starts_with("Account 02"));
    step(
        &mut state,
        ProvidersInput::OauthLoaded(Ok(accounts[1..].to_vec())),
    );
    assert!(under_cursor(&state).starts_with("Account 00"));

    let mut state = full(ProvidersTab::Endpoints, 3);
    press(&mut state, K::End);
    let ends =
        ["02", "00"].map(|id| endpoint(&format!("e{id}"), &format!("End {id}"), "http://h", "m"));
    step(
        &mut state,
        ProvidersInput::EndpointsLoaded(Ok(list(ends.to_vec()))),
    );
    assert!(under_cursor(&state).starts_with("End 02"));
    step(
        &mut state,
        ProvidersInput::EndpointsLoaded(Ok(list(ends[1..].to_vec()))),
    );
    assert!(under_cursor(&state).starts_with("End 00"));
}

// --- the endpoint form ----------------------------------------------------------------------

fn form() -> ProvidersState {
    let mut state = full(ProvidersTab::Endpoints, 0);
    press(&mut state, K::Enter);
    state
}

fn edit_form(endpoint: Endpoint) -> ProvidersState {
    let mut state = full(ProvidersTab::Endpoints, 0);
    step(
        &mut state,
        ProvidersInput::EndpointsLoaded(Ok(list(vec![endpoint]))),
    );
    press(&mut state, K::Down);
    press(&mut state, K::Enter);
    state
}

fn form_lines(state: &ProvidersState) -> Vec<String> {
    screen(state).card.expect("the form is open").lines
}

fn to_field(state: &mut ProvidersState, field: usize) {
    for _ in 0..6 {
        press(state, K::Up);
    }
    for _ in 0..field {
        press(state, K::Down);
    }
}

fn fill(state: &mut ProvidersState, name: &str, url: &str, model: &str) {
    for (field, text) in [(0, name), (1, url), (4, model)] {
        to_field(state, field);
        press(state, K::Paste(text.into()));
    }
}

fn sent(effects: &[ProvidersEffect]) -> &EndpointDraft {
    match effects {
        [ProvidersEffect::SaveEndpoint(draft) | ProvidersEffect::CheckEndpoint(draft)] => draft,
        other => panic!("nothing was sent: {other:?}"),
    }
}

#[test]
fn what_is_typed_goes_into_the_field_that_is_marked() {
    let names = [
        "Name",
        "Base URL",
        "API key",
        "API mode",
        "Model",
        "Context length",
    ];
    let marked = |state: &ProvidersState| {
        let lines = form_lines(state);
        let at = lines.iter().position(|line| line.starts_with("› "));
        at.expect("one field is marked")
    };
    let mut state = form();
    for (key, field) in [
        (K::Up, 0),
        (K::Tab, 1),
        (K::Enter, 2),
        (K::Down, 3),
        (K::Down, 4),
        (K::Down, 5),
        (K::Tab, 5),
        (K::BackTab, 4),
        (K::Up, 3),
    ] {
        press(&mut state, key.clone());
        assert_eq!(marked(&state), field, "{key:?}");
        assert!(form_lines(&state)[field].contains(names[field]));
    }
    for (field, typed, shown) in [
        (0, "Ab c", "Name: Ab "),
        (1, "http://x", "Base URL: http://"),
        (3, "text", "API mode: auto"),
        (4, "m-1", "Model: m-"),
        (5, "a12", "Context length: 1"),
    ] {
        let mut state = form();
        to_field(&mut state, field);
        type_in(&mut state, typed);
        press(&mut state, K::Backspace);
        assert_eq!(form_lines(&state)[field], format!("› {shown}"));
        let others = form().clone();
        for (index, line) in form_lines(&others).iter().enumerate().skip(1) {
            if index != field {
                assert_eq!(&form_lines(&state)[index], line, "{field} changed {index}");
            }
        }
    }
    let mut state = form();
    press(&mut state, K::Paste("a\nb".into()));
    assert_eq!(form_lines(&state)[0], "› Name: ", "one line only");
}

#[test]
fn the_api_mode_is_chosen_from_the_four_that_exist() {
    let mode = |state: &ProvidersState| form_lines(state)[3].clone();
    let order = [
        "chat_completions",
        "codex_responses",
        "anthropic_messages",
        "auto",
    ];
    let mut state = form();
    to_field(&mut state, 3);
    for name in order {
        press(&mut state, K::Right);
        assert_eq!(mode(&state), format!("› API mode: {name}"));
    }
    for name in [
        "anthropic_messages",
        "codex_responses",
        "chat_completions",
        "auto",
    ] {
        press(&mut state, K::Left);
        assert_eq!(mode(&state), format!("› API mode: {name}"));
    }
    // One that this Talaria does not know is kept as it is.
    let mut odd = endpoint("e", "End", "http://h", "m");
    odd.api_mode = Some("future".into());
    let mut state = edit_form(odd);
    to_field(&mut state, 3);
    press(&mut state, K::Right);
    assert_eq!(mode(&state), "› API mode: future (set outside Talaria)");
    let effects = act(&mut state, ProvidersAction::Save);
    assert_eq!(sent(&effects).api_mode, None, "not touched");
}

fn answered(models: &[&str], url: Option<&str>) -> EndpointCheck {
    EndpointCheck {
        ok: true,
        reachable: true,
        message: String::new(),
        models: models.iter().map(|model| (*model).to_owned()).collect(),
        model_details: vec![json!({"id": "one"})],
        resolved_base_url: url.map(str::to_owned),
    }
}

#[test]
fn a_model_can_be_chosen_from_those_the_test_found() {
    let mut state = form();
    fill(&mut state, "End", "http://h", "");
    let effects = act(&mut state, ProvidersAction::Test);
    assert_eq!(sent(&effects).model, "", "a test needs no model");
    let check = answered(&["one", "two", "three"], None);
    step(&mut state, ProvidersInput::EndpointChecked(Ok(check)));
    let model = |state: &ProvidersState| form_lines(state)[4].clone();
    to_field(&mut state, 4);
    assert_eq!(model(&state), "› Model: one", "the first is filled in");
    for (key, name) in [
        (K::Right, "two"),
        (K::Right, "three"),
        (K::Right, "one"),
        (K::Left, "three"),
        (K::Left, "two"),
    ] {
        press(&mut state, key);
        assert_eq!(model(&state), format!("› Model: {name}"));
    }
    let effects = act(&mut state, ProvidersAction::Save);
    let draft = sent(&effects);
    assert_eq!(draft.model, "two");
    assert_eq!(draft.models.as_ref().map(Vec::len), Some(3));
    assert!(draft.model_details.is_some());
}

/// A test says something about the address and the key it was made with, and about no other.
#[test]
fn a_test_counts_only_for_what_was_tested() {
    let tested = || {
        let mut state = form();
        fill(&mut state, "End", "http://h", "m");
        act(&mut state, ProvidersAction::Test);
        let check = answered(&["m"], Some("http://h/v1"));
        step(&mut state, ProvidersInput::EndpointChecked(Ok(check)));
        state
    };
    let mut state = tested();
    let lines = form_lines(&state).join("\n");
    assert!(lines.contains("Reached http://h/v1: 1 model."), "{lines}");
    assert!(lines.contains("Talaria will save http://h/v1"), "{lines}");
    let effects = act(&mut state, ProvidersAction::Save);
    assert_eq!(sent(&effects).base_url, "http://h/v1");

    let change_url = |state: &mut ProvidersState| {
        to_field(state, 1);
        type_in(state, "2");
    };
    let shorten_url = |state: &mut ProvidersState| {
        to_field(state, 1);
        type_in(state, "22");
        press(state, K::Backspace);
    };
    let change_mode = |state: &mut ProvidersState| {
        to_field(state, 3);
        press(state, K::Right);
    };
    let change_key = |state: &mut ProvidersState| {
        to_field(state, 2);
        step(state, ProvidersInput::SecretEdited { empty: false });
    };
    type Change = fn(&mut ProvidersState);
    let changes: [(Change, &str); 4] = [
        (change_url, "http://h2"),
        (shorten_url, "http://h2"),
        (change_mode, "http://h"),
        (change_key, "http://h"),
    ];
    for (change, url) in changes {
        let mut state = tested();
        change(&mut state);
        assert!(!form_lines(&state).join("\n").contains("Reached"));
        let effects = act(&mut state, ProvidersAction::Save);
        assert_eq!(sent(&effects).base_url, url);
        assert_eq!(sent(&effects).models, None);
    }
}

#[test]
fn only_an_address_that_can_be_reached_is_accepted() {
    for (url, good) in [
        ("http://localhost", true),
        ("https://api.example.com/v1?x=1", true),
        ("http://127.0.0.1:8080/v1", true),
        ("http://[::1]", true),
        ("http://[::1]:8080/v1", true),
        ("http://h:65535", true),
        ("http://h:1", true),
        ("h", false),
        ("ftp://h", false),
        ("http://", false),
        ("http:///v1", false),
        ("http://?x", false),
        ("http://:80", false),
        ("http://user@h", false),
        ("http://h h", false),
        ("http://h\\v1", false),
        ("http://h#a", false),
        ("http://h:0", false),
        ("http://h:65536", false),
        ("http://h:", false),
        ("http://h:a", false),
        ("http://h:1:2", false),
        ("http://[]", false),
        ("http://[]:80", false),
        ("http://[::1", false),
        ("http://[::1]80", false),
        ("http://[::1]:0", false),
        ("http://[::1]:", false),
    ] {
        let mut state = form();
        fill(&mut state, "End", url, "m");
        let effects = act(&mut state, ProvidersAction::Save);
        assert_eq!(!effects.is_empty(), good, "{url}");
        let notice = screen(&state).notice.unwrap_or_default();
        assert_eq!(notice.contains("http or https Base URL"), !good, "{url}");
    }
}

#[test]
fn a_form_with_something_missing_is_not_sent() {
    let refused = |state: &mut ProvidersState| {
        assert!(act(state, ProvidersAction::Save).is_empty());
        screen(state).notice.expect("the person is told why")
    };
    let mut state = form();
    fill(&mut state, "  ", "http://h", "m");
    assert!(refused(&mut state).contains("Enter a name"));
    let mut state = form();
    fill(&mut state, "End", "http://h", " ");
    assert!(refused(&mut state).contains("Enter a model"));

    for (length, sent_as) in [
        ("", Some(None)),
        ("8192", Some(Some(8192))),
        ("0", None),
        ("99999999999999999999999", None),
    ] {
        let mut state = form();
        fill(&mut state, " End ", " http://h ", " m ");
        to_field(&mut state, 5);
        type_in(&mut state, length);
        match sent_as {
            None => assert!(refused(&mut state).contains("above 0")),
            Some(length) => {
                let effects = act(&mut state, ProvidersAction::Save);
                let draft = sent(&effects);
                assert_eq!(draft.context_length, length);
                let fields = (draft.name.as_str(), draft.base_url.as_str(), &*draft.model);
                assert_eq!(fields, ("End", "http://h", "m"), "without the spaces");
            }
        }
    }

    // A new endpoint must not take the place of another, by its name or by its identifier.
    for (name, taken) in [("END 00", true), ("E00", true), ("End 0", false)] {
        let mut state = full(ProvidersTab::Endpoints, 1);
        press(&mut state, K::Enter);
        fill(&mut state, name, "http://h", "m");
        assert_eq!(
            act(&mut state, ProvidersAction::Save).is_empty(),
            taken,
            "{name}"
        );
    }
    // The one that is edited keeps its own name.
    let mut state = full(ProvidersTab::Endpoints, 1);
    press(&mut state, K::Down);
    press(&mut state, K::Enter);
    assert_eq!(sent(&act(&mut state, ProvidersAction::Save)).id, "e00");
}

#[test]
fn a_saved_key_is_kept_unless_the_person_changes_it() {
    let mut saved = endpoint("e", "End", "http://h", "m");
    saved.has_api_key = true;
    saved.context_length = Some(4096);
    let fresh = || edit_form(saved.clone());
    let text = |state: &ProvidersState| form_lines(state).join("\n");
    let key_sent = |state: &mut ProvidersState| {
        let effects = act(state, ProvidersAction::Save);
        sent(&effects).api_key
    };
    let mut state = fresh();
    assert!(text(&state).contains("saved · type to replace"));
    assert!(text(&state).contains("Testing without the saved key"));
    assert!(text(&state).contains("Context length: 4096"));
    assert!(!text(&state).contains("keeps the old context length"));
    assert_eq!(key_sent(&mut state), ApiKeyChange::Keep);

    let mut state = fresh();
    to_field(&mut state, 2);
    step(&mut state, ProvidersInput::SecretEdited { empty: false });
    assert!(!text(&state).contains("saved ·"));
    assert!(!text(&state).contains("Testing without the saved key"));
    assert_eq!(key_sent(&mut state), ApiKeyChange::Typed);

    let mut state = fresh();
    to_field(&mut state, 2);
    step(&mut state, ProvidersInput::SecretEdited { empty: false });
    let effects = step(&mut state, ProvidersInput::SecretCleared);
    assert_eq!(effects, [ProvidersEffect::ForgetSecret]);
    assert_eq!(key_sent(&mut state), ApiKeyChange::Keep, "typed and undone");

    let mut state = fresh();
    let effects = act(&mut state, ProvidersAction::ClearKey);
    assert_eq!(effects, [ProvidersEffect::ForgetSecret]);
    assert!(text(&state).contains("API key: cleared"));
    assert_eq!(key_sent(&mut state), ApiKeyChange::Clear);

    // Only the key field takes a key.
    let mut state = fresh();
    step(&mut state, ProvidersInput::SecretEdited { empty: false });
    assert_eq!(key_sent(&mut state), ApiKeyChange::Keep);

    let mut state = fresh();
    to_field(&mut state, 5);
    for _ in 0..4 {
        press(&mut state, K::Backspace);
    }
    assert!(text(&state).contains("keeps the old context length"));
}

#[test]
fn changes_in_a_form_are_not_thrown_away_unasked() {
    let title = |state: &ProvidersState| screen(state).card.map(|card| card.lines[0].clone());
    let mut state = form();
    press(&mut state, K::Esc);
    assert_eq!(title(&state), None, "nothing was typed");
    let mut state = form();
    type_in(&mut state, "End");
    press(&mut state, K::Esc);
    assert_eq!(title(&state).as_deref(), Some("Discard your changes?"));
    press(&mut state, K::Char('x'));
    assert_eq!(title(&state).as_deref(), Some("Discard your changes?"));
    press(&mut state, K::Char('n'));
    assert_eq!(title(&state).as_deref(), Some("› Name: End"));
    press(&mut state, K::Esc);
    press(&mut state, K::Char('y'));
    assert_eq!(title(&state), None);
    assert!(state.is_open());
}

#[test]
fn an_endpoint_from_the_model_settings_is_changed_there() {
    let mut direct = endpoint("e", "End", "http://h", "m");
    direct.source = "direct-config".into();
    let mut state = full(ProvidersTab::Endpoints, 0);
    step(
        &mut state,
        ProvidersInput::EndpointsLoaded(Ok(list(vec![direct]))),
    );
    press(&mut state, K::Down);
    for key in [K::Enter, K::Action(ProvidersAction::Remove)] {
        assert!(press(&mut state, key).is_empty());
        let shown = screen(&state);
        assert!(shown.card.is_none());
        assert!(shown.notice.unwrap().contains("Model roles"));
    }
}

#[test]
fn an_endpoint_is_listed_with_what_matters_about_it() {
    let mut one = endpoint("e", "End", "http://h", "m");
    one.is_current = true;
    one.has_api_key = true;
    one.source = "custom_providers".into();
    let two = endpoint("f", "Fin", "http://f", "n");
    let mut state = full(ProvidersTab::Endpoints, 0);
    assert!(screen(&state).footer.starts_with("No custom endpoints"));
    let both = EndpointList {
        endpoints: vec![one, two],
        current_provider: "e".into(),
        current_model: "m".into(),
    };
    step(&mut state, ProvidersInput::EndpointsLoaded(Ok(both)));
    let shown = screen(&state);
    assert_eq!(
        shown.rows[1..],
        [
            "End · http://h · m · default · key saved · older format",
            "Fin · http://f · n",
        ]
    );
    assert!(shown.footer.starts_with("Default: m on e · "));
    let rows = browse::view(&state).rows;
    let status: Vec<_> = rows.iter().map(|row| row.status).collect();
    assert_eq!(status, [None, Some(browse::ProviderStatus::KeySaved), None]);
    assert!(rows[1].details.iter().any(|line| line.contains("default")));
    press(&mut state, K::Down);
    act(&mut state, ProvidersAction::Remove);
    let title = form_lines(&state).remove(0);
    assert!(title.contains("End (http://h) from profile fixture"));
    assert!(title.contains("default provider is cleared"));
}

// --- a change whose answer was lost ---------------------------------------------------------

/// A change under way: its name in the notices, the screen, what answers it with a failure, and
/// the lists that tell what became of it.
type Change = (
    &'static str,
    ProvidersState,
    fn(Failure) -> ProvidersInput,
    Vec<ProvidersEffect>,
);

/// Each kind of change, sent and not answered yet.
fn changes() -> Vec<Change> {
    use ProvidersEffect::{LoadEndpoints, LoadEnv, LoadOauth, LoadOptions};
    let everything = || vec![LoadEnv, LoadOptions, LoadOauth, LoadEndpoints];
    let mut key = full(ProvidersTab::Keys, 2);
    press(&mut key, K::Enter);
    step(&mut key, ProvidersInput::SecretEdited { empty: false });
    press(&mut key, K::Enter);
    let good = KeyCheck {
        ok: true,
        reachable: true,
        message: String::new(),
    };
    let effects = step(&mut key, ProvidersInput::KeyChecked(Ok(good)));
    assert!(matches!(effects[..], [ProvidersEffect::SaveKey { .. }]));

    let mut remove = full(ProvidersTab::Keys, 2);
    act(&mut remove, ProvidersAction::Remove);
    let effects = press(&mut remove, K::Char('y'));
    assert_eq!(
        effects,
        [ProvidersEffect::Disconnect { slug: "p00".into() }]
    );

    let mut sign_out = full(ProvidersTab::Accounts, 0);
    let signed_in = AccountStatus::SignedIn {
        source_label: String::new(),
        expires_in_s: None,
    };
    let nous = account("nous", "Nous", true, signed_in);
    step(&mut sign_out, ProvidersInput::OauthLoaded(Ok(vec![nous])));
    act(&mut sign_out, ProvidersAction::Remove);
    let effects = press(&mut sign_out, K::Enter);
    assert_eq!(effects, [ProvidersEffect::SignOut { id: "nous".into() }]);

    let mut save = form();
    fill(&mut save, "End", "http://h", "m");
    sent(&act(&mut save, ProvidersAction::Save));

    let mut delete = full(ProvidersTab::Endpoints, 2);
    press(&mut delete, K::Down);
    act(&mut delete, ProvidersAction::Remove);
    let effects = press(&mut delete, K::Char('y'));
    assert_eq!(
        effects,
        [ProvidersEffect::DeleteEndpoint { id: "e00".into() }]
    );

    vec![
        (
            "key",
            key,
            |failure| ProvidersInput::KeySaved(Err(failure)),
            vec![LoadEnv, LoadOptions],
        ),
        (
            "removal",
            remove,
            |failure| ProvidersInput::Disconnected(Err(failure)),
            everything(),
        ),
        (
            "sign-out",
            sign_out,
            |failure| ProvidersInput::SignedOut(Err(failure)),
            everything(),
        ),
        (
            "endpoint change",
            save,
            |failure| ProvidersInput::EndpointSaved(Err(failure)),
            vec![LoadEndpoints],
        ),
        (
            "endpoint change",
            delete,
            |failure| ProvidersInput::EndpointDeleted(Err(failure)),
            vec![LoadEndpoints],
        ),
    ]
}

fn read(effect: &ProvidersEffect) -> ProvidersInput {
    match effect {
        ProvidersEffect::LoadEnv => {
            ProvidersInput::EnvLoaded(Ok(vec![env("KEY", "p", "Provider", true)]))
        }
        ProvidersEffect::LoadOptions => ProvidersInput::OptionsLoaded(Ok(catalogue(vec![]))),
        ProvidersEffect::LoadOauth => ProvidersInput::OauthLoaded(Ok(vec![])),
        ProvidersEffect::LoadEndpoints => ProvidersInput::EndpointsLoaded(Ok(list(vec![]))),
        other => panic!("not a read: {other:?}"),
    }
}

fn reads(effects: &[ProvidersEffect]) -> Vec<ProvidersEffect> {
    let mut reads: Vec<_> = effects
        .iter()
        .filter(|effect| {
            matches!(
                effect,
                ProvidersEffect::LoadEnv
                    | ProvidersEffect::LoadOptions
                    | ProvidersEffect::LoadOauth
                    | ProvidersEffect::LoadEndpoints
            )
        })
        .cloned()
        .collect();
    reads.sort_by_key(|effect| match effect {
        ProvidersEffect::LoadEnv => 0,
        ProvidersEffect::LoadOptions => 1,
        ProvidersEffect::LoadOauth => 2,
        _ => 3,
    });
    reads
}

fn unknown(state: &ProvidersState) -> bool {
    screen(state)
        .banner
        .is_some_and(|banner| banner.starts_with("Outcome unknown"))
}

#[test]
fn a_change_without_an_answer_is_looked_up_before_the_next_one() {
    for failure in [Failure::Unknown, Failure::BadReply] {
        for (what, mut state, answer, lists) in changes() {
            let effects = step(&mut state, answer(failure.clone()));
            assert_eq!(reads(&effects), lists, "{what}: each list once");
            assert_eq!(
                effects.len() - lists.len(),
                effects
                    .iter()
                    .filter(|effect| **effect == ProvidersEffect::ForgetSecret)
                    .count(),
                "{what}: nothing is written again: {effects:?}"
            );
            let notice = screen(&state).notice.expect("the person is told");
            assert!(
                notice.contains(&format!("The {what} may or may not")),
                "{notice}"
            );
            // Until it is known what happened, nothing else is changed.
            act(&mut state, ProvidersAction::Remove);
            assert!(screen(&state).card.is_none(), "{what}");
            for effect in &lists {
                assert!(unknown(&state), "{what}: {effect:?} is not read yet");
                step(&mut state, read(effect));
            }
            assert!(!unknown(&state), "{what}: everything was read");
        }
    }
}

/// The list that would tell cannot be read either. Reload asks for it again, from any view.
#[test]
fn a_change_stays_in_doubt_until_its_list_was_read() {
    for (what, mut state, answer, lists) in changes() {
        step(&mut state, answer(Failure::Unknown));
        for effect in &lists {
            let failed = || Failure::Unknown;
            let input = match effect {
                ProvidersEffect::LoadEnv => ProvidersInput::EnvLoaded(Err(failed())),
                ProvidersEffect::LoadOptions => ProvidersInput::OptionsLoaded(Err(failed())),
                ProvidersEffect::LoadOauth => ProvidersInput::OauthLoaded(Err(failed())),
                _ => ProvidersInput::EndpointsLoaded(Err(failed())),
            };
            step(&mut state, input);
            assert!(unknown(&state), "{what}: {effect:?} failed");
        }
        // Another view, which has been read.
        let away = match screen(&state).tab {
            ProvidersTab::Endpoints => K::BackTab,
            _ => K::Tab,
        };
        assert!(press(&mut state, away).is_empty(), "{what}");
        let again = reads(&act(&mut state, ProvidersAction::Reload));
        for effect in &lists {
            assert!(again.contains(effect), "{what}: {again:?}");
        }
        for effect in &again {
            step(&mut state, read(effect));
        }
        assert!(!unknown(&state), "{what}");
    }
}

#[test]
fn a_change_that_hermes_refuses_leaves_no_doubt() {
    let refusal = || Failure::Refused {
        code: 1,
        message: "no".into(),
    };
    for (what, mut state, answer, _) in changes() {
        let effects = step(&mut state, answer(refusal()));
        assert!(!unknown(&state), "{what}");
        assert!(
            effects.len() == reads(&effects).len(),
            "{what}: only reads: {effects:?}"
        );
        let shown = screen(&state);
        let card = shown.card.map(|card| card.lines.join("\n"));
        let told = format!("{:?} {card:?}", shown.notice);
        assert!(told.contains("no."), "{what}: {told}");
    }
}

/// An answer that comes when nothing was asked must not be told as news.
#[test]
fn an_answer_nobody_waits_for_changes_nothing() {
    for (what, _, answer, _) in changes() {
        let mut state = full(ProvidersTab::Keys, 2);
        let before = screen(&state);
        for failure in [
            Failure::Unknown,
            Failure::Refused {
                code: 1,
                message: "no".into(),
            },
        ] {
            assert!(step(&mut state, answer(failure)).is_empty(), "{what}");
            assert_eq!(screen(&state), before, "{what}");
        }
    }
}

#[test]
fn a_change_that_worked_is_named() {
    for (mut state, answer, said) in [
        (
            changes().remove(1).1,
            ProvidersInput::Disconnected(Ok(())),
            "Removed the credentials for Provider 00.",
        ),
        (
            changes().remove(2).1,
            ProvidersInput::SignedOut(Ok(())),
            "Signed out of Nous.",
        ),
        (
            changes().remove(3).1,
            ProvidersInput::EndpointSaved(Ok(list(vec![]))),
            "Saved End.",
        ),
        (
            changes().remove(4).1,
            ProvidersInput::EndpointDeleted(Ok(list(vec![]))),
            "Deleted End 00.",
        ),
    ] {
        step(&mut state, answer);
        let shown = screen(&state);
        assert_eq!(shown.notice.as_deref(), Some(said));
        assert!(shown.card.is_none());
    }
}

// --- questions before a change --------------------------------------------------------------

#[test]
fn a_no_changes_nothing_and_a_yes_changes_it_once() {
    for (tab, footer) in [
        (ProvidersTab::Keys, "y remove · n keep"),
        (ProvidersTab::Endpoints, "y delete · n keep"),
    ] {
        let asked = || {
            let mut state = full(tab, 2);
            press(&mut state, K::Down);
            act(&mut state, ProvidersAction::Remove);
            assert_eq!(screen(&state).card.expect("a question").footer, footer);
            state
        };
        let mut state = asked();
        assert_eq!(
            press(&mut state, K::Char('n')),
            [ProvidersEffect::ForgetSecret]
        );
        assert!(screen(&state).card.is_none());
        let mut state = asked();
        assert!(press(&mut state, K::Char('x')).is_empty());
        assert_eq!(press(&mut state, K::Char('y')).len(), 1);
        assert!(press(&mut state, K::Char('y')).is_empty(), "once");
    }
    // Asked while Hermes is still there, answered when it is not.
    let mut state = full(ProvidersTab::Keys, 1);
    act(&mut state, ProvidersAction::Remove);
    step(&mut state, ProvidersInput::Connection { connected: false });
    assert!(press(&mut state, K::Char('y')).is_empty());
}

/// While Hermes checks a key, the person cannot change it under the check.
#[test]
fn a_key_does_not_change_while_it_is_checked() {
    let mut state = full(ProvidersTab::Keys, 1);
    press(&mut state, K::Enter);
    assert!(screen(&state).secret_focus);
    step(&mut state, ProvidersInput::SecretEdited { empty: false });
    let effects = press(&mut state, K::Enter);
    assert!(matches!(effects[..], [ProvidersEffect::CheckKey { .. }]));
    let before = screen(&state);
    assert!(!before.secret_focus);
    assert!(step(&mut state, ProvidersInput::SecretCleared).is_empty());
    assert!(step(&mut state, ProvidersInput::SecretEdited { empty: true }).is_empty());
    assert_eq!(screen(&state), before);
    let bad = KeyCheck {
        ok: false,
        reachable: true,
        message: "Wrong key.".into(),
    };
    step(&mut state, ProvidersInput::KeyChecked(Ok(bad)));
    assert!(form_lines(&state).join(" ").contains("Wrong key."));
    // Typing again takes the old verdict away.
    step(&mut state, ProvidersInput::SecretEdited { empty: false });
    assert!(!form_lines(&state).join(" ").contains("Wrong key."));
}

// --- signing in -----------------------------------------------------------------------------

fn waiting(now: Instant) -> ProvidersState {
    let mut state = full(ProvidersTab::Accounts, 1);
    let effects = update(&mut state, ProvidersInput::Key(K::Enter), now);
    let attempt = effects
        .iter()
        .find_map(|effect| match effect {
            ProvidersEffect::StartSignIn { attempt, .. } => Some(*attempt),
            _ => None,
        })
        .expect("the sign-in starts");
    let start = SignInStart {
        session_id: "s".into(),
        user_code: "ABCD".into(),
        verification_url: "https://example.com/device".into(),
        expires_in: Some(600),
        poll_interval: Some(5),
    };
    let input = ProvidersInput::SignInStarted {
        attempt,
        result: Ok(start),
    };
    let effects = update(&mut state, input, now);
    assert!(
        matches!(&effects[..], [ProvidersEffect::Poll { after, .. }] if *after == Duration::from_secs(5))
    );
    state
}

fn reply(status: PollStatus) -> PollReply {
    PollReply {
        status,
        error_message: None,
        account_email: None,
        model: None,
        retryable: None,
        retry_after: None,
    }
}

#[test]
fn a_sign_in_is_given_up_after_three_failures_in_a_row() {
    let now = Instant::now();
    let failed = || Err(Failure::Unknown);
    let busy = || {
        Err(Failure::Http {
            status: 429,
            detail: None,
        })
    };
    let odd = || Ok(reply(PollStatus::Other("later".into())));
    let pending = || Ok(reply(PollStatus::Pending));
    let mut state = waiting(now);
    let mut poll = |result| {
        let input = ProvidersInput::SignInPolled {
            session_id: "s".into(),
            result,
        };
        !update(&mut state, input, now).is_empty()
    };
    for result in [failed(), busy(), pending(), odd(), failed(), pending()] {
        assert!(poll(result), "it goes on");
    }
    assert!(poll(failed()) && poll(busy()));
    assert!(!poll(odd()), "the third in a row");
    let text = form_lines(&state).join(" ");
    assert!(text.contains("Lost contact with Hermes"), "{text}");
}

#[test]
fn a_sign_in_that_hermes_ends_is_over_at_once() {
    let now = Instant::now();
    for (status, words) in [
        (404, "no longer has this sign-in"),
        (401, "Sign-in stopped"),
        (403, "Sign-in stopped"),
    ] {
        let mut state = waiting(now);
        let input = ProvidersInput::SignInPolled {
            session_id: "s".into(),
            result: Err(Failure::Http {
                status,
                detail: None,
            }),
        };
        assert!(update(&mut state, input, now).is_empty(), "{status}");
        assert!(form_lines(&state).join(" ").contains(words), "{status}");
    }
    // Hermes can ask for a pause before the next try.
    let mut state = waiting(now);
    let input = ProvidersInput::SignInPolled {
        session_id: "s".into(),
        result: Ok(PollReply {
            retry_after: Some(30),
            ..reply(PollStatus::Denied)
        }),
    };
    update(&mut state, input, now);
    assert!(form_lines(&state).join(" ").contains("Try again in 30 s."));
    let mut enter = |seconds| {
        let at = now + Duration::from_secs(seconds);
        !update(&mut state, ProvidersInput::Key(K::Enter), at).is_empty()
    };
    assert!(!enter(29));
    assert!(enter(30));
}

#[test]
fn a_link_is_opened_only_if_it_is_a_safe_one() {
    let now = Instant::now();
    let mut state = waiting(now);
    let url = "https://example.com/device".to_owned();
    assert_eq!(
        press(&mut state, K::Char('o')),
        [ProvidersEffect::OpenUrl(url)]
    );
    assert_eq!(
        press(&mut state, K::Char('c')),
        [ProvidersEffect::CopyText("ABCD".into())]
    );
    assert!(press(&mut state, K::Char('x')).is_empty());
    let shown = view(&state, now).card.unwrap().lines.join(" ");
    assert!(shown.contains("expires in 10:00"), "{shown}");
}

// --- what is known of a provider ------------------------------------------------------------

#[test]
fn an_account_says_how_long_it_lasts() {
    for (seconds, words) in [
        (None, "signed in"),
        (Some(-1), "signed in · expires expired"),
        (Some(0), "signed in · expires in 1 min"),
        (Some(119), "signed in · expires in 1 min"),
        (Some(3_599), "signed in · expires in 59 min"),
        (Some(3_600), "signed in · expires in 1 h"),
        (Some(172_799), "signed in · expires in 47 h"),
        (Some(172_800), "signed in · expires in 2 d"),
    ] {
        let status = AccountStatus::SignedIn {
            source_label: String::new(),
            expires_in_s: seconds,
        };
        let mut state = full(ProvidersTab::Accounts, 0);
        let nous = account("nous", "Nous", true, status);
        step(&mut state, ProvidersInput::OauthLoaded(Ok(vec![nous])));
        assert_eq!(
            screen(&state).rows,
            [format!("Nous · {words} · sign in here")]
        );
    }
}

#[test]
fn what_was_known_before_the_connection_dropped_stays_visible() {
    use browse::ProviderStatus::{KeySaved, ListedReady, NeedsSetup};
    let (mut state, _) = open(OpenTarget::Tab(ProvidersTab::All), true);
    let rows = vec![
        env("A", "a", "Ay", true),
        env("B", "b", "Bee", true),
        env("C", "c", "Cee", false),
    ];
    step(&mut state, ProvidersInput::EnvLoaded(Ok(rows)));
    let options = catalogue(vec![provider("a", "Ay", true, 3)]);
    step(&mut state, ProvidersInput::OptionsLoaded(Ok(options)));
    step(&mut state, ProvidersInput::OauthLoaded(Ok(vec![])));
    step(
        &mut state,
        ProvidersInput::EndpointsLoaded(Ok(list(vec![]))),
    );
    let status = |state: &ProvidersState| -> Vec<_> {
        let rows = browse::view(state).rows;
        let known = rows.into_iter().filter(|row| row.status.is_some());
        known.map(|row| (row.label, row.status.unwrap())).collect()
    };
    let known = [
        ("Ay".to_owned(), ListedReady),
        ("Bee".to_owned(), KeySaved),
        ("Cee".to_owned(), NeedsSetup),
    ];
    assert_eq!(status(&state), known);
    type_in(&mut state, "bee");
    step(&mut state, ProvidersInput::Connection { connected: false });
    press(&mut state, K::Clear);
    // The lists are asked for again and cannot be read.
    act(&mut state, ProvidersAction::Reload);
    step(&mut state, ProvidersInput::EnvLoaded(Err(Failure::Unknown)));
    step(
        &mut state,
        ProvidersInput::OptionsLoaded(Err(Failure::Unknown)),
    );
    assert_eq!(status(&state), known);
    let banner = screen(&state).banner.unwrap();
    assert!(banner.starts_with("Offline"), "{banner}");
}

#[test]
fn a_shortened_list_of_models_says_so() {
    for (total, said) in [(3, true), (1, false), (0, false)] {
        let mut row = provider("a", "Ay", true, total);
        row["models"] = json!(["m"]);
        let mut state = full(ProvidersTab::All, 0);
        step(
            &mut state,
            ProvidersInput::OptionsLoaded(Ok(catalogue(vec![row]))),
        );
        let rows = browse::view(&state).rows;
        let details = rows
            .iter()
            .find(|row| row.label == "Ay")
            .expect("the provider")
            .details
            .join("\n");
        assert_eq!(
            details.contains(&format!("showing 1 of {total}")),
            said,
            "{details}"
        );
    }
}

/// A provider that is only in the catalogue can still be given a key, under its own name.
#[test]
fn a_provider_without_a_saved_setting_can_be_set_up() {
    let (mut state, _) = open(OpenTarget::Tab(ProvidersTab::All), true);
    let mut row = provider("a", "Ay", false, 0);
    row["key_env"] = json!("AY_KEY");
    let mut without = provider("b", "", false, 0);
    without["key_env"] = json!("");
    step(&mut state, ProvidersInput::EnvLoaded(Ok(vec![])));
    let options = catalogue(vec![row, without]);
    step(&mut state, ProvidersInput::OptionsLoaded(Ok(options)));
    press(&mut state, K::Home);
    press(&mut state, K::Enter);
    let said = screen(&state).notice;
    assert!(said.is_none(), "{said:?}");
    let card = form_lines(&state).join("\n");
    assert!(card.contains("API key for Ay"), "{card}");
    assert!(card.contains("profile fixture · AY_KEY"), "{card}");
    press(&mut state, K::Esc);

    // For the other one it is not known yet whether there is an account to sign in to.
    press(&mut state, K::Down);
    press(&mut state, K::Enter);
    let said = screen(&state).notice.unwrap();
    assert!(said.contains("Setup methods are unknown"), "{said}");
    step(&mut state, ProvidersInput::OauthLoaded(Ok(vec![])));
    press(&mut state, K::Enter);
    let said = screen(&state).notice.unwrap();
    assert_eq!(said, "b is set up outside Talaria.");
}

// --- words ----------------------------------------------------------------------------------

#[test]
fn a_list_that_cannot_be_read_says_why() {
    let http = |status, detail: Option<&str>| Failure::Http {
        status,
        detail: detail.map(str::to_owned),
    };
    for (failure, words) in [
        (
            Failure::NotSent("busy".into()),
            "could not send the request: busy.",
        ),
        (Failure::Unknown, "did not return a readable answer."),
        (http(401, None), "did not accept Talaria's ticket."),
        (http(403, None), "for another profile."),
        (http(404, None), "has no /api/env."),
        (http(400, Some("bad\tname")), "bad    name"),
        (http(409, None), "refused the request (409)."),
        (http(422, Some("name")), "refused the form: name."),
        (http(422, None), "refused the form."),
        (http(429, None), "Wait a moment and try again."),
        (http(500, None), "an internal error (500)."),
        (http(599, None), "an internal error (599)."),
        (http(418, None), "refused the request (418)."),
    ] {
        let mut state = full(ProvidersTab::Keys, 1);
        step(&mut state, ProvidersInput::EnvLoaded(Err(failure.clone())));
        let rows = screen(&state).rows;
        assert_eq!(rows.len(), 1);
        assert!(rows[0].contains(words), "{failure:?}: {}", rows[0]);
        assert!(rows[0].ends_with("ctrl+r tries again."));
        assert_eq!(screen(&state).selected, None);
    }
}

/// The account's address is private. It is shown on the screen and nowhere else.
#[test]
fn an_address_is_not_written_to_a_log() {
    let answer = PollReply {
        account_email: Some("person@example.com".into()),
        ..reply(PollStatus::Approved)
    };
    let logged = format!("{answer:?}");
    assert!(!logged.contains("person@"), "{logged}");
    assert!(logged.contains("Approved"), "{logged}");
}

// --- the right one of several ---------------------------------------------------------------

fn signed_out(id: &str, name: &str) -> talaria_core::providers::Account {
    account(id, name, true, AccountStatus::NotSignedIn)
}

/// Three providers. The one in the middle can be set up with a key or by signing in.
fn three(target: OpenTarget) -> ProvidersState {
    let (mut state, _) = open(target, true);
    let rows = ["a", "b", "c"].map(|slug| env(&format!("{slug}_KEY"), slug, slug, false));
    let options = ["a", "b", "c"].map(|slug| provider(slug, &format!("The {slug}"), false, 0));
    step(&mut state, ProvidersInput::EnvLoaded(Ok(rows.to_vec())));
    let options = catalogue(options.to_vec());
    step(&mut state, ProvidersInput::OptionsLoaded(Ok(options)));
    let accounts = vec![signed_out("b", "Bee")];
    step(&mut state, ProvidersInput::OauthLoaded(Ok(accounts)));
    state
}

fn card_text(state: &ProvidersState) -> String {
    screen(state)
        .card
        .map(|card| card.lines.join("\n"))
        .unwrap_or_default()
}

#[test]
fn a_provider_with_two_ways_in_lets_the_person_choose() {
    let all = || three(OpenTarget::Tab(ProvidersTab::All));
    let choose = || {
        let mut state = all();
        press(&mut state, K::Home);
        press(&mut state, K::Down);
        press(&mut state, K::Enter);
        assert_eq!(
            card_text(&state),
            "Set up The b\n› API key\n  Account sign-in"
        );
        state
    };
    let mut state = choose();
    press(&mut state, K::Enter);
    assert!(card_text(&state).contains("API key for b"));
    assert!(card_text(&state).contains("b_KEY"));

    let mut state = choose();
    for (key, second) in [
        (K::Down, true),
        (K::Down, true),
        (K::Up, false),
        (K::Up, false),
        (K::Tab, true),
    ] {
        press(&mut state, key);
        assert_eq!(card_text(&state).contains("› Account sign-in"), second);
    }
    let effects = press(&mut state, K::Enter);
    assert!(
        matches!(&effects[..], [ProvidersEffect::StartSignIn { id, .. }, ..] if id == "b"),
        "{effects:?}"
    );
}

/// Another screen can send a person here for one provider. Its card opens once it is known how
/// the provider can be set up, and it is that provider's card.
#[test]
fn a_provider_that_was_asked_for_opens_by_itself() {
    for (slug, expected) in [
        ("a", "API key for a"),
        ("b", "Set up The b"),
        ("c", "API key for c"),
    ] {
        let target = || OpenTarget::Provider { slug: slug.into() };
        let state = three(target());
        assert!(card_text(&state).starts_with(expected), "{slug}");

        let (mut state, _) = open(target(), true);
        let row = env(&format!("{slug}_KEY"), slug, slug, false);
        step(&mut state, ProvidersInput::EnvLoaded(Ok(vec![row])));
        assert_eq!(card_text(&state), "", "an account may still turn up");
    }
}

#[test]
fn a_key_is_saved_for_the_provider_on_the_card_and_no_other() {
    let mut state = three(OpenTarget::Tab(ProvidersTab::Keys));
    let mut options = ["a", "b", "c"].map(|slug| provider(slug, slug, false, 0));
    options[0] = provider("a", "a", true, 3);
    let options = catalogue(options.to_vec());
    step(&mut state, ProvidersInput::OptionsLoaded(Ok(options)));
    press(&mut state, K::Down);
    press(&mut state, K::Enter);
    step(&mut state, ProvidersInput::SecretEdited { empty: false });
    let check = ProvidersEffect::CheckKey {
        env_var: "b_KEY".into(),
    };
    assert_eq!(press(&mut state, K::Enter), [check]);
    assert!(card_text(&state).contains("Checking the key…"));
    let good = KeyCheck {
        ok: true,
        reachable: true,
        message: String::new(),
    };
    let save = ProvidersEffect::SaveKey { slug: "b".into() };
    assert_eq!(
        step(&mut state, ProvidersInput::KeyChecked(Ok(good))),
        [save]
    );
    let card = screen(&state).card.unwrap();
    assert!(card.lines.join(" ").contains("Saving the key…"));
    assert_eq!(card.footer, "Esc back");
    let ready = catalogue(vec![provider("b", "The b", true, 7)]);
    let ready = ready.providers[0].clone();
    step(&mut state, ProvidersInput::KeySaved(Ok(Some(ready))));
    let rows = screen(&state).rows.join("\n");
    assert!(rows.contains("a · a_KEY · ready · "), "{rows}");
    assert!(
        rows.contains("b · b_KEY · ready · 7 models · key saved"),
        "{rows}"
    );
    assert!(rows.contains("c · c_KEY · no key"), "{rows}");
    // It can be removed at once, and the others still have none.
    act(&mut state, ProvidersAction::Remove);
    assert!(card_text(&state).contains("(including b_KEY)"));
    press(&mut state, K::Esc);
    press(&mut state, K::End);
    act(&mut state, ProvidersAction::Remove);
    assert_eq!(card_text(&state), "", "c has no key to remove");
}

/// The new key belongs to a provider that is only in the catalogue.
#[test]
fn a_first_key_goes_to_the_provider_it_was_typed_for() {
    let (mut state, _) = open(OpenTarget::Tab(ProvidersTab::All), true);
    let mut row = provider("a", "Ay", false, 0);
    row["key_env"] = json!("AY_KEY");
    step(&mut state, ProvidersInput::EnvLoaded(Ok(vec![])));
    let options = catalogue(vec![row]);
    step(&mut state, ProvidersInput::OptionsLoaded(Ok(options)));
    press(&mut state, K::Home);
    press(&mut state, K::Enter);
    step(&mut state, ProvidersInput::SecretEdited { empty: false });
    press(&mut state, K::Enter);
    let good = KeyCheck {
        ok: true,
        reachable: true,
        message: String::new(),
    };
    let effects = step(&mut state, ProvidersInput::KeyChecked(Ok(good)));
    assert_eq!(effects, [ProvidersEffect::SaveKey { slug: "a".into() }]);
}

/// Removing a key can take it from another provider too. The person is told which, before.
#[test]
fn a_removal_names_every_provider_that_loses_the_key() {
    let mut shared = env("SHARED", "a", "Ay", true);
    shared.shared_with = vec![("d".into(), "Dee".into()), ("d".into(), "Dee".into())];
    let rows = vec![
        shared,
        env("SHARED", "b", "Bee", true),
        env("OTHER", "c", "Cee", true),
    ];
    let mut state = full(ProvidersTab::Keys, 0);
    step(&mut state, ProvidersInput::EnvLoaded(Ok(rows)));
    act(&mut state, ProvidersAction::Remove);
    let title = card_text(&state);
    assert!(title.contains("(including SHARED)"), "{title}");
    assert!(title.contains(" Bee uses SHARED too"), "{title}");
    let dee = title.matches(" Dee uses SHARED too").count();
    assert_eq!(dee, 1, "once is enough: {title}");
    assert!(
        !title.contains("Cee") && !title.contains("Ay uses"),
        "{title}"
    );
}

#[test]
fn nothing_is_removed_while_it_is_not_known_what_is_there() {
    let (mut state, _) = open(OpenTarget::Tab(ProvidersTab::Keys), true);
    let row = env("KEY", "a", "Ay", false);
    step(&mut state, ProvidersInput::EnvLoaded(Ok(vec![row])));
    let mut said = |input: Option<ProvidersInput>| {
        if let Some(input) = input {
            step(&mut state, input);
        }
        assert!(act(&mut state, ProvidersAction::Remove).is_empty());
        screen(&state).notice.unwrap_or_default()
    };
    assert!(said(None).contains("Still checking Ay"));
    let failed = ProvidersInput::OptionsLoaded(Err(Failure::Unknown));
    assert!(said(Some(failed)).contains("Could not check Ay"));
    let options = ProvidersInput::OptionsLoaded(Ok(catalogue(vec![])));
    assert!(said(Some(options)).contains("Nothing to remove for Ay"));
    act(&mut state, ProvidersAction::Reload);
    let options = ProvidersInput::Key(K::Action(ProvidersAction::Remove));
    step(&mut state, options);
    assert!(screen(&state).notice.unwrap().contains("Still checking Ay"));
}

#[test]
fn only_settings_that_hold_a_providers_key_are_listed() {
    let mut base = env("BASE_URL", "b", "Bee", true);
    base.is_password = false;
    let mut second = env("SECOND", "c", "Cee", true);
    second.primary = false;
    for tab in [ProvidersTab::Keys, ProvidersTab::All] {
        let mut state = full(tab, 0);
        let rows = vec![env("KEY", "a", "Ay", true), base.clone(), second.clone()];
        step(&mut state, ProvidersInput::EnvLoaded(Ok(rows)));
        let shown = screen(&state).rows.join("\n");
        assert!(shown.contains("Ay"), "{shown}");
        assert!(!shown.contains("Bee") && !shown.contains("Cee"), "{shown}");
    }
}

/// The picker marks the same endpoint as the list, whichever it is.
#[test]
fn the_picker_and_the_list_mark_the_same_endpoint() {
    let mut state = full(ProvidersTab::Endpoints, 3);
    for expected in ["+ Add an endpoint", "End 00", "End 01", "End 02"] {
        let picker = browse::view(&state);
        assert_eq!(picker.rows[picker.selected.unwrap()].label, expected);
        assert!(under_cursor(&state).starts_with(expected));
        press(&mut state, K::Down);
    }
    let details = |state: &ProvidersState| browse::view(state).rows[1].details.join("\n");
    assert!(!details(&state).contains("Offline"));
    step(&mut state, ProvidersInput::Connection { connected: false });
    assert!(details(&state).contains("Offline; changes disabled"));
}

// --- answers that cross -----------------------------------------------------------------------

/// The lists were being read while the change was made. What they say may be from before it, so
/// they are read once more.
#[test]
fn a_list_read_during_a_change_does_not_tell_what_became_of_it() {
    for (what, mut state, answer, lists) in changes() {
        let old = reads(&act(&mut state, ProvidersAction::Reload));
        let effects = step(&mut state, answer(Failure::Unknown));
        let mut asked = reads(&effects);
        assert_eq!(asked, lists, "{what}: a fresh read of each");
        for effect in old.iter().filter(|effect| lists.contains(effect)) {
            let more = reads(&step(&mut state, read(effect)));
            assert!(more.is_empty(), "{what}: the fresh read is on its way");
        }
        assert!(unknown(&state), "{what}: only the old answers are here");
        // Each answer can ask for one more read, but not for ever.
        for _ in 0..3 {
            let mut next = Vec::new();
            for effect in &asked {
                next.extend(reads(&step(&mut state, read(effect))));
            }
            asked = next;
        }
        assert!(!unknown(&state), "{what}");
        assert!(asked.is_empty(), "{what}: {asked:?}");
    }
}

/// The screen was closed and opened again while a change was in doubt.
#[test]
fn a_change_in_doubt_is_still_looked_up_after_the_screen_was_closed() {
    for (what, mut state, answer, lists) in changes() {
        step(&mut state, answer(Failure::Unknown));
        for effect in &lists {
            let failed = match effect {
                ProvidersEffect::LoadEnv => ProvidersInput::EnvLoaded(Err(Failure::Unknown)),
                ProvidersEffect::LoadOptions => {
                    ProvidersInput::OptionsLoaded(Err(Failure::Unknown))
                }
                ProvidersEffect::LoadOauth => ProvidersInput::OauthLoaded(Err(Failure::Unknown)),
                _ => ProvidersInput::EndpointsLoaded(Err(Failure::Unknown)),
            };
            step(&mut state, failed);
        }
        step(&mut state, ProvidersInput::Close);
        assert!(!state.is_open());
        let input = ProvidersInput::Open {
            target: OpenTarget::Tab(ProvidersTab::Accounts),
            profile_name: "fixture".into(),
            connected: true,
        };
        let asked = reads(&step(&mut state, input));
        for effect in &lists {
            assert!(asked.contains(effect), "{what}: {asked:?}");
            assert!(unknown(&state), "{what}");
            step(&mut state, read(effect));
        }
        assert!(!unknown(&state), "{what}");
    }
}

/// The answer to one kind of change does not end another.
#[test]
fn an_answer_to_a_save_does_not_end_a_deletion() {
    let mut deleting = changes().remove(4).1;
    let saved = ProvidersInput::EndpointSaved(Ok(list(vec![])));
    assert!(step(&mut deleting, saved).is_empty());
    step(
        &mut deleting,
        ProvidersInput::EndpointDeleted(Ok(list(vec![]))),
    );
    let said = screen(&deleting).notice;
    assert_eq!(said.as_deref(), Some("Deleted End 00."));

    let gone = || Failure::Http {
        status: 404,
        detail: None,
    };
    let mut saving = changes().remove(3).1;
    let deleted = ProvidersInput::EndpointDeleted(Ok(list(vec![])));
    assert!(step(&mut saving, deleted).is_empty());
    step(&mut saving, ProvidersInput::EndpointSaved(Err(gone())));
    let said = screen(&saving).notice.unwrap();
    assert!(said.contains("This Hermes has no"), "{said}");
    let mut deleting = changes().remove(4).1;
    step(&mut deleting, ProvidersInput::EndpointDeleted(Err(gone())));
    let said = screen(&deleting).notice.unwrap();
    assert_eq!(said, "Hermes no longer has End 00.");
}

#[test]
fn a_sign_in_that_was_cancelled_at_once_can_be_started_again() {
    let mut state = full(ProvidersTab::Accounts, 1);
    let first = press(&mut state, K::Enter);
    press(&mut state, K::Esc);
    let shown = screen(&state);
    assert!(shown.card.is_none());
    assert_eq!(shown.notice.as_deref(), Some("Sign-in cancelled."));
    let second = press(&mut state, K::Enter);
    assert_eq!(second.len(), first.len());
    assert_ne!(first, second, "each try has its own number");
}

#[test]
fn a_connection_that_comes_back_reads_every_list_once() {
    let mut state = full(ProvidersTab::Keys, 1);
    let mut connected =
        |connected| reads(&step(&mut state, ProvidersInput::Connection { connected }));
    assert!(connected(true).is_empty(), "it was there");
    assert!(connected(false).is_empty());
    assert!(connected(false).is_empty());
    assert_eq!(connected(true).len(), 4);
}

// --- what the screen says while it waits ------------------------------------------------------

#[test]
fn the_banner_says_why_there_is_nothing_to_choose() {
    let banner = |state: &ProvidersState| screen(state).banner.unwrap_or_default();
    let (state, _) = open(OpenTarget::Tab(ProvidersTab::Keys), true);
    assert_eq!(banner(&state), "Loading…");
    let (mut state, _) = open(OpenTarget::Tab(ProvidersTab::All), true);
    assert_eq!(banner(&state), "Loading providers…");
    step(&mut state, read(&ProvidersEffect::LoadEnv));
    assert_eq!(banner(&state), "Refreshing…");

    let mut state = full(ProvidersTab::All, 0);
    assert!(banner(&state).starts_with("No providers listed."));
    type_in(&mut state, "add");
    assert_eq!(banner(&state), "", "the endpoint is there");
    type_in(&mut state, "zz");
    assert!(banner(&state).starts_with("No providers match \"addzz\"."));
    assert_eq!(banner(&full(ProvidersTab::All, 1)), "");
    assert_eq!(banner(&full(ProvidersTab::Endpoints, 0)), "");
}

#[test]
fn a_card_shows_what_is_under_way() {
    let mut save = changes().remove(3).1;
    assert!(form_lines(&save).join("\n").ends_with("Saving…"));
    let refused = Failure::Http {
        status: 500,
        detail: None,
    };
    step(&mut save, ProvidersInput::EndpointSaved(Err(refused)));
    assert!(!form_lines(&save).join("\n").contains("Saving…"));
    act(&mut save, ProvidersAction::Test);
    assert!(form_lines(&save).join("\n").ends_with("Testing…"));

    let mut state = full(ProvidersTab::Keys, 1);
    press(&mut state, K::Enter);
    let footer = |state: &ProvidersState| screen(state).card.unwrap().footer;
    assert!(!footer(&state).contains("Enter save"), "nothing was typed");
    step(&mut state, ProvidersInput::SecretEdited { empty: false });
    assert!(footer(&state).contains("Enter save"));

    let signed_in = AccountStatus::SignedIn {
        source_label: "file".into(),
        expires_in_s: None,
    };
    let mut state = full(ProvidersTab::Accounts, 0);
    let nous = account("nous", "Nous", true, signed_in);
    step(&mut state, ProvidersInput::OauthLoaded(Ok(vec![nous])));
    act(&mut state, ProvidersAction::Remove);
    assert_eq!(footer(&state), "y sign out · n keep");
}

#[test]
fn a_command_to_run_elsewhere_can_be_copied_and_is_not_opened() {
    let mut state = full(ProvidersTab::Accounts, 0);
    let mut outside = account("x", "Ex", false, AccountStatus::NotSignedIn);
    outside.cli_command = Some("ex login".into());
    step(&mut state, ProvidersInput::OauthLoaded(Ok(vec![outside])));
    press(&mut state, K::Enter);
    assert!(card_text(&state).contains("run ex login in a terminal"));
    assert!(press(&mut state, K::Char('o')).is_empty());
    let said = screen(&state).notice;
    assert!(press(&mut state, K::Char('x')).is_empty());
    assert_eq!(screen(&state).notice, said, "no other key does it");
    let copied = ProvidersEffect::CopyText("ex login".into());
    assert_eq!(press(&mut state, K::Char('c')), [copied]);
}

#[test]
fn the_list_of_everything_says_how_far_each_provider_is() {
    let mut state = full(ProvidersTab::All, 0);
    let rows = vec![
        env("A", "a", "a", true),
        env("B", "b", "b", true),
        env("C", "c", "c", false),
    ];
    let options = catalogue(vec![provider("a", "Ay", true, 1)]);
    step(&mut state, ProvidersInput::EnvLoaded(Ok(rows)));
    step(&mut state, ProvidersInput::OptionsLoaded(Ok(options)));
    let shown = screen(&state).rows;
    for row in ["Ay · listed ready", "b · key saved", "c · needs setup"] {
        assert!(shown.iter().any(|shown| shown == row), "{row}: {shown:?}");
    }
    act(&mut state, ProvidersAction::Reload);
    step(&mut state, ProvidersInput::EnvLoaded(Err(Failure::Unknown)));
    let shown = screen(&state).rows;
    assert!(shown.iter().any(|row| row == "b · checking"), "{shown:?}");
    step(
        &mut state,
        ProvidersInput::OptionsLoaded(Err(Failure::Unknown)),
    );
    let shown = screen(&state).rows;
    assert!(shown.iter().any(|row| row == "b · unknown"), "{shown:?}");
}

/// In the key view a provider has the name that its key setting gives it.
#[test]
fn the_key_view_uses_the_names_of_the_settings() {
    let state = three(OpenTarget::Tab(ProvidersTab::Keys));
    let labels: Vec<_> = browse::view(&state)
        .rows
        .into_iter()
        .map(|row| row.label)
        .collect();
    assert_eq!(labels, ["a", "b", "c"]);
    let state = three(OpenTarget::Tab(ProvidersTab::All));
    let rows = browse::view(&state).rows;
    assert!(rows.iter().any(|row| row.label == "The a"));
}

#[test]
fn a_provider_that_cannot_be_set_up_here_says_what_is_wrong_with_it() {
    let mut state = full(ProvidersTab::All, 0);
    let mut row = provider("x", "Ex", false, 0);
    row["auth_type"] = json!("external");
    for (warning, said) in [
        (
            "run the tool",
            "Ex is set up outside Talaria: run the tool.",
        ),
        ("", "Ex is set up outside Talaria."),
    ] {
        row["warning"] = json!(warning);
        let options = catalogue(vec![row.clone()]);
        step(&mut state, ProvidersInput::OptionsLoaded(Ok(options)));
        press(&mut state, K::Home);
        press(&mut state, K::Enter);
        assert_eq!(screen(&state).notice.as_deref(), Some(said));
    }
    // A list that is missing could hold a way in.
    act(&mut state, ProvidersAction::Reload);
    step(&mut state, ProvidersInput::EnvLoaded(Err(Failure::Unknown)));
    press(&mut state, K::Enter);
    let said = screen(&state).notice.unwrap();
    assert!(said.contains("Setup methods are unknown"), "{said}");
}

#[test]
fn a_new_endpoint_starts_empty_and_a_change_of_its_name_keeps_the_test() {
    let mut state = form();
    assert_eq!(form_lines(&state)[2], "API key: ");
    fill(&mut state, "End", "http://h", "m");
    act(&mut state, ProvidersAction::Test);
    let check = answered(&["m"], None);
    step(&mut state, ProvidersInput::EndpointChecked(Ok(check)));
    to_field(&mut state, 0);
    press(&mut state, K::Backspace);
    assert!(form_lines(&state).join("\n").contains("Reached http://h"));
    let effects = act(&mut state, ProvidersAction::Save);
    let draft = sent(&effects);
    assert_eq!(draft.name, "En");
    assert_eq!(draft.api_mode.as_deref(), Some(""), "Hermes chooses");
    assert!(draft.discover_models);
}

#[test]
fn a_finished_sign_in_is_shown_but_not_logged() {
    let now = Instant::now();
    let mut state = waiting(now);
    let input = ProvidersInput::SignInPolled {
        session_id: "s".into(),
        result: Ok(PollReply {
            account_email: Some("person@example.com".into()),
            ..reply(PollStatus::Approved)
        }),
    };
    update(&mut state, input, now);
    let card = view(&state, now).card.unwrap();
    assert!(card.lines.join(" ").contains("person@example.com"));
    let logged = format!("{card:?}");
    assert!(!logged.contains("person@"), "{logged}");
    assert!(logged.contains("Ended"), "{logged}");
}

#[test]
fn a_name_with_control_characters_is_made_visible() {
    let mut state = full(ProvidersTab::Endpoints, 0);
    let odd = endpoint("e", "a\u{7f}b\u{1b}c\td\u{202e}", "http://h", "m");
    step(
        &mut state,
        ProvidersInput::EndpointsLoaded(Ok(list(vec![odd]))),
    );
    let row = screen(&state).rows[1].clone();
    assert!(row.starts_with("a␡b␛c    d‹U+202E› · "), "{row}");
}

// --- the same thing seen from another side ---------------------------------------------------

#[test]
fn a_key_list_that_is_read_again_keeps_the_cursor_and_says_it_is_checking() {
    let mut state = three(OpenTarget::Tab(ProvidersTab::Keys));
    press(&mut state, K::Down);
    let rows = [("a", false), ("b", false), ("c", true)]
        .map(|(slug, is_set)| env(&format!("{slug}_KEY"), slug, slug, is_set));
    step(&mut state, ProvidersInput::EnvLoaded(Ok(rows.to_vec())));
    let shown = screen(&state).rows;
    assert!(shown[0].starts_with("c · "), "saved keys come first");
    assert!(under_cursor(&state).starts_with("b · "), "{shown:?}");
    act(&mut state, ProvidersAction::Reload);
    step(&mut state, ProvidersInput::EnvLoaded(Ok(rows.to_vec())));
    assert_eq!(under_cursor(&state), "b · b_KEY · no key · checking…");
}

#[test]
fn the_right_endpoint_opens_from_the_list_of_everything() {
    let mut state = full(ProvidersTab::Endpoints, 3);
    press(&mut state, K::BackTab);
    press(&mut state, K::BackTab);
    press(&mut state, K::BackTab);
    type_in(&mut state, "End 01");
    press(&mut state, K::Char('\u{7}'));
    assert_eq!(screen(&state).filter, "End 01", "a bell is no letter");
    assert!(under_cursor(&state).starts_with("End 01"));
    press(&mut state, K::Enter);
    assert_eq!(form_lines(&state)[0], "› Name: End 01");
}

#[test]
fn a_test_uses_the_saved_way_to_talk_to_the_endpoint() {
    for (saved, asked) in [
        (Some("chat_completions"), Some("chat_completions")),
        (Some("auto"), Some("")),
        (Some("made_up"), None),
    ] {
        let mut end = endpoint("e", "End", "http://h", "m");
        end.api_mode = saved.map(str::to_owned);
        let mut state = edit_form(end);
        let effects = act(&mut state, ProvidersAction::Test);
        assert_eq!(sent(&effects).api_mode.as_deref(), asked, "{saved:?}");
    }
}

/// The line about endpoints belongs to their own view, and only once they were read.
#[test]
fn only_the_endpoint_view_names_the_default_endpoint() {
    let footer = |state: &ProvidersState| screen(state).footer;
    let mut state = full(ProvidersTab::Endpoints, 1);
    let mut ends = list(vec![endpoint("e", "End", "http://h", "m")]);
    ends.current_provider = "custom:end".into();
    ends.current_model = "m1".into();
    step(&mut state, ProvidersInput::EndpointsLoaded(Ok(ends)));
    assert!(footer(&state).starts_with("Default: m1 on custom:end · "));
    press(&mut state, K::BackTab);
    assert!(!footer(&state).contains("Default:"));
    press(&mut state, K::Tab);
    act(&mut state, ProvidersAction::Reload);
    let failed = ProvidersInput::EndpointsLoaded(Err(Failure::Unknown));
    step(&mut state, failed);
    assert!(!footer(&state).contains("Default:"), "it may be old");
}

#[test]
fn a_provider_has_the_name_that_is_known_for_it() {
    let details = |state: &ProvidersState, id: &str| {
        let rows = browse::view(state).rows;
        let row = rows.into_iter().find(|row| row.label == id);
        row.unwrap_or_else(|| panic!("no {id}")).details.join("\n")
    };
    // The account is called otherwise than the provider.
    let state = three(OpenTarget::Tab(ProvidersTab::Accounts));
    details(&state, "Bee");
    // Only the accounts know this one.
    let state = full(ProvidersTab::All, 2);
    let rows = browse::view(&state).rows;
    let key = Some(browse::BrowseKey::Provider("a00".into()));
    let row = rows.into_iter().find(|row| row.key == key).unwrap();
    assert_eq!(row.label, "Account 00");

    let mut state = full(ProvidersTab::All, 0);
    let options = vec![provider("a", "Ay", true, 1), provider("b", "Bee", false, 0)];
    let options = ProvidersInput::OptionsLoaded(Ok(catalogue(options)));
    step(&mut state, options);
    let hint = "reachability unknown";
    assert!(details(&state, "Ay").contains(hint));
    assert!(!details(&state, "Bee").contains(hint));
}

#[test]
fn a_provider_that_only_the_catalogue_knows_gets_the_key_typed_for_it() {
    let target = OpenTarget::Provider { slug: "a".into() };
    let (mut state, _) = open(target, true);
    let mut row = provider("a", "Ay", false, 0);
    row["auth_type"] = json!("api_key");
    row["key_env"] = json!("AY_KEY");
    let other = env("B_KEY", "b", "b", false);
    step(&mut state, ProvidersInput::EnvLoaded(Ok(vec![other])));
    step(&mut state, ProvidersInput::OauthLoaded(Ok(vec![])));
    let options = ProvidersInput::OptionsLoaded(Ok(catalogue(vec![row])));
    step(&mut state, options);
    assert!(card_text(&state).contains("API key for Ay"));
    step(&mut state, ProvidersInput::SecretEdited { empty: false });
    press(&mut state, K::Enter);
    let good = KeyCheck {
        ok: true,
        reachable: true,
        message: String::new(),
    };
    let effects = step(&mut state, ProvidersInput::KeyChecked(Ok(good)));
    assert_eq!(effects, [ProvidersEffect::SaveKey { slug: "a".into() }]);
    // Saving it says nothing about the key of another provider.
    step(&mut state, ProvidersInput::KeySaved(Ok(None)));
    act(&mut state, ProvidersAction::NextTab);
    let rows = screen(&state).rows.join("\n");
    assert!(rows.contains("b · B_KEY · no key"), "{rows}");
}

#[test]
fn a_closed_screen_takes_no_keys() {
    let mut state = full(ProvidersTab::Endpoints, 1);
    step(&mut state, ProvidersInput::Close);
    assert!(press(&mut state, K::Enter).is_empty());
    assert!(act(&mut state, ProvidersAction::Reload).is_empty());
    assert!(screen(&state).card.is_none());
}
