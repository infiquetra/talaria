//! The providers and keys of a toolset in `/capabilities`.

use serde_json::{Value, json};
use talaria_core::capabilities::*;

fn key(name: &str, is_set: bool) -> Value {
    json!({"key":name,"prompt":name,"url":"https://keys.example","default":null,"is_set":is_set})
}
fn row(name: &str, backend: &str, status: &str, keys: Vec<Value>) -> Value {
    json!({
        "name":name,"badge":"paid","tag":"Billed for each request.","env_vars":keys,
        "post_setup":null,"requires_nous_auth":false,"managed_nous_feature":null,
        "is_active":false,"status":status,"web_backend":backend,
        "capabilities":["search","extract"]
    })
}
/// `web` as Hermes answers it while it goes by itself: nothing is marked.
fn web() -> Value {
    let mut search_only = row(
        "Metasearch",
        "meta",
        "needs_keys",
        vec![key("META_URL", false)],
    );
    search_only["capabilities"] = json!(["search"]);
    json!({
        "name":"web","has_category":true,"active_provider":null,
        "providers":[
            row("Exa · Free", "exa", "ready", vec![]),
            row("Exa · Paid", "exa", "needs_keys", vec![key("EXA_API_KEY", false)]),
            row("Tavily", "tavily", "ready", vec![key("TAVILY_API_KEY", false)]),
            search_only,
        ],
        "active_search_backend":"exa","active_extract_backend":"exa",
        "search_via_nous":false,"extract_via_nous":false
    })
}
fn with(mut value: Value, change: impl FnOnce(&mut Value)) -> Value {
    change(&mut value);
    value
}
/// The state after `web.backend` was set to Tavily.
fn tavily_chosen() -> Value {
    with(web(), |v| {
        v["active_provider"] = "Tavily".into();
        v["providers"][2]["is_active"] = true.into();
        v["active_search_backend"] = "tavily".into();
        v["active_extract_backend"] = "tavily".into();
    })
}
fn setup(value: &Value) -> ToolsetSetup {
    ToolsetSetup::from_json(value).unwrap()
}
fn press(state: &mut CapabilitiesState, key: KeyAction) -> Vec<CapEffect> {
    state.update(CapInput::Key(key), 0)
}
fn detail(name: &str, profile: &str, value: &Value) -> CapabilitiesState {
    let mut state = CapabilitiesState::new(profile.into(), None, CapTab::Toolsets);
    state.update(CapInput::Open(CapTab::Toolsets), 0);
    let rows = CapData::from_json(
        CapTab::Toolsets,
        &json!([{"name":name,"label":format!("The {name}"),"description":"What it does",
            "enabled":true,"configured":false,"tools":["one","two"]}]),
    )
    .unwrap();
    state.update(
        CapInput::Loaded {
            tab: CapTab::Toolsets,
            generation: 1,
            result: Ok(rows),
        },
        0,
    );
    let effects = press(&mut state, KeyAction::Enter);
    assert!(matches!(&effects[..], [CapEffect::FetchDetail { key, .. }] if key == name));
    state.update(
        CapInput::SetupLoaded {
            generation: 1,
            result: Ok(setup(value)),
        },
        0,
    );
    state
}
fn page(state: &CapabilitiesState) -> SetupView {
    *state.view().setup.expect("the page of the toolset")
}
fn info(state: &CapabilitiesState, label: &str) -> String {
    page(state)
        .info
        .into_iter()
        .find(|line| line.label == label)
        .unwrap_or_else(|| panic!("no line {label}"))
        .value
}
fn labels(state: &CapabilitiesState) -> Vec<String> {
    page(state).rows.into_iter().map(|row| row.name).collect()
}
/// Open the page of the provider at this place of the list.
fn provider(state: &mut CapabilitiesState, at: usize) {
    press(state, KeyAction::Home);
    for _ in 0..at {
        press(state, KeyAction::Down);
    }
    press(state, KeyAction::Enter);
    assert!(!page(state).list);
}
fn answered(state: &mut CapabilitiesState, result: Result<WriteReceipt, CapError>) {
    let effects = state.update(CapInput::WriteDone { op_id: 1, result }, 0);
    assert!(
        matches!(effects.last(), Some(CapEffect::ReadSetup { op_id: 1, .. })),
        "{effects:?}"
    );
}
fn read_back(state: &mut CapabilitiesState, value: &Value) -> String {
    let effects = state.update(
        CapInput::SetupReadBack {
            op_id: 1,
            result: Ok(setup(value)),
            rows: None,
        },
        0,
    );
    assert!(!state.is_busy());
    match &effects[..] {
        [CapEffect::Notice(text)] => text.clone(),
        other => panic!("one sentence expected: {other:?}"),
    }
}

#[test]
fn every_provider_is_listed_with_its_state_in_plain_words() {
    let mut value = web();
    value["providers"].as_array_mut().unwrap().extend([
        row("Signed", "s", "needs_auth", vec![]),
        row("Installed", "i", "needs_setup", vec![]),
        row("Newer", "n", "needs_\u{1b}[31mluck", vec![]),
    ]);
    let state = detail("web", "work", &value);
    let rows = page(&state).rows;
    let states: Vec<_> = rows.iter().map(|row| row.state.as_str()).collect();
    assert_eq!(
        states[..6],
        [
            "ready",
            "key missing",
            "ready",
            "key missing",
            "sign-in missing",
            "needs an install"
        ]
    );
    assert!(!states[6].contains('\u{1b}'));
    assert_eq!(rows[0].uses, "search, read pages");
    assert_eq!(rows[3].uses, "search");
    assert_eq!(rows[2].cost, "paid");
}

#[test]
fn a_backend_that_two_rows_share_is_named_and_marks_neither() {
    let state = detail("web", "work", &web());
    assert!(page(&state).rows.iter().all(|row| row.mark.is_empty()));
    for label in ["In use for search", "In use for reading pages"] {
        assert!(info(&state, label).starts_with("exa ("), "{label}");
    }
}

#[test]
fn a_row_is_marked_only_as_hermes_marks_it_and_for_what_it_serves() {
    let state = detail("web", "work", &tavily_chosen());
    let marks: Vec<_> = page(&state).rows.into_iter().map(|row| row.mark).collect();
    assert_eq!(marks, ["", "", "in use", ""]);
    assert_eq!(info(&state, "In use for search"), "Tavily");

    let split = with(tavily_chosen(), |v| {
        v["providers"][3]["is_active"] = true.into();
        v["active_search_backend"] = "meta".into();
    });
    let state = detail("web", "work", &split);
    let marks: Vec<_> = page(&state).rows.into_iter().map(|row| row.mark).collect();
    assert_eq!(marks, ["", "", "in use for reading pages", "in use"]);

    // A backend that can't read pages can still be the one that Hermes would ask.
    let alone = with(web(), |v| {
        v["providers"][3]["is_active"] = true.into();
        v["active_search_backend"] = "meta".into();
        v["active_extract_backend"] = "meta".into();
    });
    let state = detail("web", "work", &alone);
    assert_eq!(
        info(&state, "In use for reading pages"),
        "Metasearch, which can't do that"
    );
    let none = with(web(), |v| v["active_search_backend"] = Value::Null);
    let state = detail("web", "work", &none);
    assert_eq!(info(&state, "In use for search"), "Hermes does not say");
}

#[test]
fn costs_and_keys_are_shown_before_a_choice() {
    let mut state = detail("web", "work", &web());
    provider(&mut state, 1);
    assert_eq!(
        info(&state, "Hermes says"),
        "paid · Billed for each request."
    );
    assert_eq!(info(&state, "State"), "key missing");
    assert_eq!(
        info(&state, "EXA_API_KEY"),
        "not set · get one at https://keys.example"
    );
    assert_eq!(
        labels(&state),
        [
            "Use it for search and reading pages",
            "Use it only for search",
            "Use it only for reading pages",
            "Enter EXA_API_KEY"
        ]
    );
    // Nothing was asked for so far, and the way back leads to the same row.
    assert!(press(&mut state, KeyAction::Cancel).is_empty());
    assert_eq!(page(&state).selected, 1);
}

#[test]
fn ready_is_said_to_be_the_word_of_hermes_and_each_key_has_its_own_state() {
    let mut state = detail("web", "work", &web());
    provider(&mut state, 2);
    assert!(info(&state, "State").starts_with("ready (Hermes's word"));
    assert!(info(&state, "TAVILY_API_KEY").starts_with("not set"));
}

#[test]
fn a_choice_is_read_back_and_says_what_hermes_holds() {
    let mut state = detail("web", "work", &web());
    provider(&mut state, 2);
    assert_eq!(
        press(&mut state, KeyAction::Enter),
        vec![CapEffect::ChooseProvider {
            profile: "work".into(),
            op_id: 1,
            toolset: "web".into(),
            provider: "Tavily".into(),
            only: None,
        }]
    );
    assert!(state.is_busy());
    answered(&mut state, Ok(WriteReceipt::default()));
    let text = read_back(&mut state, &tavily_chosen());
    assert!(
        text.starts_with("Hermes now uses Tavily for search and reading pages."),
        "{text}"
    );
    assert!(info(&state, "Provider").ends_with("in use"));
}

#[test]
fn one_use_of_web_can_have_a_provider_of_its_own() {
    let mut state = detail("web", "work", &web());
    provider(&mut state, 2);
    press(&mut state, KeyAction::End);
    press(&mut state, KeyAction::Up);
    let effects = press(&mut state, KeyAction::Enter);
    assert!(matches!(
        &effects[..],
        [CapEffect::ChooseProvider {
            only: Some(WebUse::Read),
            ..
        }]
    ));
    // A provider that only searches is chosen for that and leaves the rest as it is.
    let mut state = detail("web", "work", &web());
    provider(&mut state, 3);
    assert_eq!(labels(&state), ["Use it for search", "Enter META_URL"]);
    let effects = press(&mut state, KeyAction::Enter);
    assert!(matches!(
        &effects[..],
        [CapEffect::ChooseProvider {
            only: Some(WebUse::Search),
            ..
        }]
    ));
}

/// Hermes asks the provider of the search for pages too, although it only searches.
fn meta_for_all() -> Value {
    with(web(), |v| {
        v["providers"][3]["is_active"] = true.into();
        v["active_search_backend"] = "meta".into();
        v["active_extract_backend"] = "meta".into();
    })
}
const IN_VAIN: &str = "Hermes now takes Metasearch for reading pages too, which it can't do. Choose another provider with \"Use it only for reading pages\".";

#[test]
fn a_choice_for_search_says_that_reading_pages_went_to_the_same_provider() {
    let mut state = detail("web", "work", &web());
    provider(&mut state, 3);
    press(&mut state, KeyAction::Enter);
    answered(&mut state, Ok(WriteReceipt::default()));
    let text = read_back(&mut state, &meta_for_all());
    assert!(
        text.starts_with("Hermes now uses Metasearch for search."),
        "{text}"
    );
    assert!(text.ends_with(IN_VAIN), "{text}");

    // Another provider reads the pages: nothing is missing.
    let mut state = detail("web", "work", &web());
    provider(&mut state, 3);
    press(&mut state, KeyAction::Enter);
    answered(&mut state, Ok(WriteReceipt::default()));
    let apart = with(meta_for_all(), |v| {
        v["active_extract_backend"] = "tavily".into()
    });
    let text = read_back(&mut state, &apart);
    assert!(!text.contains("too"), "{text}");
}

#[test]
fn a_saved_key_says_that_reading_pages_went_to_a_provider_that_only_searches() {
    let mut state = detail("web", "work", &web());
    provider(&mut state, 3);
    press(&mut state, KeyAction::End);
    press(&mut state, KeyAction::Enter);
    state.update(CapInput::SecretSubmitted { empty: false }, 0);
    answered(&mut state, Ok(WriteReceipt::default()));
    let ready = with(meta_for_all(), |v| {
        v["providers"][3]["env_vars"][0]["is_set"] = true.into();
        v["providers"][3]["status"] = "ready".into();
    });
    let text = read_back(&mut state, &ready);
    assert!(text.starts_with("Hermes saved META_URL"), "{text}");
    assert!(text.ends_with(IN_VAIN), "{text}");
}

#[test]
fn a_setting_that_overrides_the_choice_is_not_called_a_success() {
    let mut state = detail("web", "work", &web());
    provider(&mut state, 2);
    press(&mut state, KeyAction::Enter);
    answered(&mut state, Ok(WriteReceipt::default()));
    let text = read_back(&mut state, &web());
    assert!(
        text.starts_with("Hermes still uses exa for search and reading pages."),
        "{text}"
    );
    assert!(text.contains("something else fixes this"), "{text}");
    assert!(!text.contains("now uses"), "{text}");

    // Only one of the two uses is fixed elsewhere.
    let mut state = detail("web", "work", &web());
    provider(&mut state, 2);
    press(&mut state, KeyAction::Enter);
    answered(&mut state, Ok(WriteReceipt::default()));
    let half = with(tavily_chosen(), |v| {
        v["active_extract_backend"] = "exa".into()
    });
    let text = read_back(&mut state, &half);
    assert!(
        text.starts_with("Hermes now uses Tavily for search."),
        "{text}"
    );
    assert!(text.contains("still uses exa for reading pages"), "{text}");
}

#[test]
fn rows_that_share_a_backend_are_told_apart_only_by_the_mark() {
    let mut state = detail("web", "work", &web());
    provider(&mut state, 1);
    press(&mut state, KeyAction::Enter);
    answered(&mut state, Ok(WriteReceipt::default()));
    let text = read_back(&mut state, &web());
    assert!(text.starts_with("Hermes now uses exa for search"), "{text}");
    assert!(text.contains("does not say which"), "{text}");
    // The next step stands ready: the key that is missing.
    let page = page(&state);
    assert_eq!(page.rows[page.selected].name, "Enter EXA_API_KEY");

    let mut state = detail("web", "work", &web());
    provider(&mut state, 1);
    press(&mut state, KeyAction::Enter);
    answered(&mut state, Ok(WriteReceipt::default()));
    let other = with(web(), |v| {
        v["active_provider"] = "Exa · Free".into();
        v["providers"][0]["is_active"] = true.into();
    });
    let text = read_back(&mut state, &other);
    assert!(text.starts_with("Hermes still uses Exa · Free"), "{text}");
}

#[test]
fn a_choice_that_the_account_can_not_use_says_so_in_plain_words() {
    let nous = with(web(), |v| {
        let mut row = row("Nous Subscription", "firecrawl", "needs_auth", vec![]);
        row["managed_nous_feature"] = "web".into();
        row["requires_nous_auth"] = true.into();
        row["badge"] = "subscription".into();
        row["tag"] = "Billed to your subscription.".into();
        v["providers"] = json!([row]);
        v["search_via_nous"] = true.into();
        v["extract_via_nous"] = true.into();
        v["active_search_backend"] = "perplexity".into();
        v["active_extract_backend"] = "firecrawl".into();
    });
    let mut state = detail("web", "work", &nous);
    provider(&mut state, 0);
    assert_eq!(
        info(&state, "Hermes says"),
        "subscription · Billed to your subscription."
    );
    assert!(info(&state, "To sign in").contains("`hermes -p work auth add nous`"));
    press(&mut state, KeyAction::Enter);
    answered(
        &mut state,
        Ok(WriteReceipt {
            needs_account: true,
            ..WriteReceipt::default()
        }),
    );
    let text = read_back(&mut state, &nous);
    assert!(
        text.starts_with("Hermes now uses Nous Subscription"),
        "{text}"
    );
    assert!(text.contains("It will not work yet"), "{text}");

    let plan = with(nous, |v| {
        v["providers"][0]["auth_detail"] = "not_entitled".into();
    });
    let state = detail("web", "work", &plan);
    assert_eq!(page(&state).rows[0].state, "not in your plan");
}

#[test]
fn an_install_or_a_sign_in_shows_a_command_and_sends_nothing() {
    for (post_setup, status, profile, wanted) in [
        (
            "ddgs",
            "needs_setup",
            "default",
            "`hermes tools post-setup ddgs`",
        ),
        (
            "ddgs",
            "needs_setup",
            "work",
            "`hermes -p work tools post-setup ddgs`",
        ),
        ("x; rm -r .", "needs_setup", "default", "`hermes tools`"),
        (
            "xai_grok",
            "needs_auth",
            "default",
            "`hermes auth add xai-oauth`",
        ),
        (
            "openai_codex",
            "needs_auth",
            "default",
            "`hermes auth add openai-codex`",
        ),
        ("other", "needs_auth", "default", "`hermes tools`"),
    ] {
        let value = json!({"name":"speech","has_category":true,"providers":[
            {"name":"One","status":status,"post_setup":post_setup,"env_vars":[],
             "alt_env_vars":[key("OTHER_API_KEY", false)]}]});
        let mut state = detail("speech", profile, &value);
        provider(&mut state, 0);
        let label = if status == "needs_setup" {
            "To install it"
        } else {
            "To sign in"
        };
        let line = info(&state, label);
        assert!(line.contains(wanted), "{line}");
        assert!(line.contains("Talaria does not run it"));
        assert!(info(&state, "OTHER_API_KEY").contains("/providers"));
        // A key that Hermes takes only elsewhere is not offered here.
        assert_eq!(labels(&state), ["Use it for The speech"]);
    }
}

#[test]
fn a_toolset_with_one_use_names_its_provider_or_that_hermes_marks_none() {
    let mut value = json!({"name":"speech","has_category":true,"active_provider":null,"providers":[
        {"name":"One","status":"ready"},{"name":"Two","status":"ready"}]});
    let state = detail("speech", "work", &value);
    assert_eq!(info(&state, "In use"), "Hermes marks no provider as in use");
    value["stt_auto_provider"] = "local".into();
    let mut state = detail("speech", "work", &value);
    assert_eq!(
        info(&state, "In use"),
        "nothing is chosen; Hermes takes local"
    );
    provider(&mut state, 1);
    press(&mut state, KeyAction::Enter);
    answered(&mut state, Ok(WriteReceipt::default()));
    let text = read_back(&mut state, &value);
    assert!(
        text.contains("does not say what it uses for The speech now"),
        "{text}"
    );
}

fn at_the_field(state: &mut CapabilitiesState, at: usize) {
    provider(state, at);
    press(state, KeyAction::End);
    assert!(press(state, KeyAction::Enter).is_empty());
    assert!(state.view().secret.is_some());
}

#[test]
fn a_key_is_asked_for_in_a_field_whose_value_never_gets_here() {
    let mut state = detail("web", "work", &web());
    at_the_field(&mut state, 1);
    let view = state.view();
    assert_eq!(
        view.secret,
        Some(SecretPrompt {
            label: "EXA_API_KEY".into(),
            open: false
        })
    );
    assert!(view.text_focus);
    // A character that got lost on its way does not become part of the state.
    state.update(CapInput::Char('q'), 0);
    assert!(state.view().input.is_none());
    assert!(state.update(CapInput::SecretEdited, 0).is_empty());
    assert!(
        state
            .update(CapInput::SecretSubmitted { empty: true }, 0)
            .is_empty()
    );
    assert!(state.view().message.join(" ").contains("nothing was sent"));
    assert_eq!(
        state.update(CapInput::SecretSubmitted { empty: false }, 0),
        vec![CapEffect::SaveKey {
            profile: "work".into(),
            op_id: 1,
            toolset: "web".into(),
            key: "EXA_API_KEY".into(),
        }]
    );
    assert!(state.view().secret.is_none());
    answered(&mut state, Ok(WriteReceipt::default()));
    let after = with(web(), |v| {
        v["providers"][1]["env_vars"][0]["is_set"] = true.into();
        v["providers"][1]["status"] = "ready".into();
    });
    let text = read_back(&mut state, &after);
    assert!(
        text.starts_with("Hermes saved EXA_API_KEY and shows it as set."),
        "{text}"
    );
    assert_eq!(info(&state, "EXA_API_KEY"), "set");
    assert_eq!(
        labels(&state)[3],
        "Enter another EXA_API_KEY, which replaces the old one"
    );
    press(&mut state, KeyAction::End);
    press(&mut state, KeyAction::Enter);
    assert!(
        state
            .view()
            .message
            .join(" ")
            .contains("It replaces the one")
    );
}

#[test]
fn an_address_may_be_seen() {
    let mut state = detail("web", "work", &web());
    at_the_field(&mut state, 3);
    assert!(state.view().secret.unwrap().open);
}

#[test]
fn leaving_the_field_in_any_way_erases_what_was_typed() {
    type Way<'a> = &'a dyn Fn(&mut CapabilitiesState) -> Vec<CapEffect>;
    let ways: [Way; 4] = [
        &|state| press(state, KeyAction::Cancel),
        &|state| state.update(CapInput::Close, 0),
        &|state| state.update(CapInput::Open(CapTab::Skills), 0),
        &|state| {
            let gone = json!({"name":"web","has_category":true,"providers":[
                row("Other", "other", "ready", vec![])]});
            state.update(
                CapInput::SetupLoaded {
                    generation: 1,
                    result: Ok(setup(&gone)),
                },
                0,
            )
        },
    ];
    for leave in ways {
        let mut state = detail("web", "work", &web());
        at_the_field(&mut state, 1);
        assert_eq!(leave(&mut state).first(), Some(&CapEffect::ForgetKey));
    }
}

#[test]
fn a_lost_answer_is_not_known_and_is_read_again() {
    for error in [
        CapError::Timeout { sent: true },
        CapError::Dropped { sent: true },
        CapError::BadBody,
        CapError::Server { status: 502 },
    ] {
        let mut state = detail("web", "work", &web());
        provider(&mut state, 2);
        press(&mut state, KeyAction::Enter);
        let effects = state.update(
            CapInput::WriteDone {
                op_id: 1,
                result: Err(error),
            },
            0,
        );
        assert!(matches!(
            &effects[..],
            [CapEffect::Notice(text), CapEffect::ReadSetup { .. }]
                if text.contains("not known whether the choice of Tavily was saved")
        ));
        let text = read_back(&mut state, &web());
        assert!(text.contains("was not saved, or something else"), "{text}");
    }
    // A key that was set before looks the same afterwards.
    let set = with(web(), |v| {
        v["providers"][1]["env_vars"][0]["is_set"] = true.into();
    });
    for (before, after, wanted) in [
        (&set, &set, "does not say if that is the new one"),
        (&web(), &set, "shows EXA_API_KEY as set now"),
        (&web(), &web(), "as not set. Enter it again."),
    ] {
        let mut state = detail("web", "work", before);
        at_the_field(&mut state, 1);
        state.update(CapInput::SecretSubmitted { empty: false }, 0);
        state.update(
            CapInput::WriteDone {
                op_id: 1,
                result: Err(CapError::Dropped { sent: true }),
            },
            0,
        );
        let text = read_back(&mut state, after);
        assert!(text.contains(wanted), "{text}");
    }
    // Nor can the state be read.
    let mut state = detail("web", "work", &web());
    provider(&mut state, 2);
    press(&mut state, KeyAction::Enter);
    state.update(
        CapInput::WriteDone {
            op_id: 1,
            result: Err(CapError::TimedOut),
        },
        0,
    );
    let effects = state.update(
        CapInput::SetupReadBack {
            op_id: 1,
            result: Err(CapError::Connect),
            rows: None,
        },
        0,
    );
    assert!(matches!(&effects[..], [CapEffect::Notice(text)]
        if text.starts_with("It is not known whether the choice of Tavily was saved")));
    assert!(!state.is_busy());
}

#[test]
fn a_refusal_shows_the_sentence_of_hermes_and_an_older_one_a_way_out() {
    for (error, wanted) in [
        (
            CapError::Refused {
                status: 409,
                detail: Some("Cannot set EXA_API_KEY: it is managed.".into()),
            },
            "Hermes refused this request: Cannot set EXA_API_KEY: it is managed.\nNothing was saved.",
        ),
        (
            CapError::Connect,
            "Talaria could not reach the gateway.\nNothing was saved.",
        ),
        (
            CapError::NotFound {
                route: "PUT /api/tools/toolsets/web/env".into(),
            },
            "This Hermes can't change that from here. Nothing was saved. Update Hermes, or run `hermes -p work tools` on its computer.",
        ),
    ] {
        let mut state = detail("web", "work", &web());
        at_the_field(&mut state, 1);
        state.update(CapInput::SecretSubmitted { empty: false }, 0);
        let effects = state.update(
            CapInput::WriteDone {
                op_id: 1,
                result: Err(error),
            },
            0,
        );
        assert_eq!(effects, vec![CapEffect::Notice(wanted.into())]);
        assert!(!state.is_busy());
        assert!(!page(&state).list, "the page stays");
    }
}

#[test]
fn a_change_goes_on_while_the_page_is_closed_and_its_end_is_told() {
    let mut state = detail("web", "work", &web());
    provider(&mut state, 2);
    press(&mut state, KeyAction::Enter);
    assert!(state.update(CapInput::Close, 0).is_empty());
    answered(&mut state, Ok(WriteReceipt::default()));
    let effects = state.update(
        CapInput::SetupReadBack {
            op_id: 1,
            result: Ok(setup(&tavily_chosen())),
            rows: None,
        },
        0,
    );
    assert!(
        matches!(&effects[..], [CapEffect::Notice(text), CapEffect::Dispose]
        if text.starts_with("Hermes now uses Tavily"))
    );
}

#[test]
fn a_second_change_waits_for_the_first() {
    let mut state = detail("web", "work", &web());
    provider(&mut state, 2);
    press(&mut state, KeyAction::Enter);
    let effects = press(&mut state, KeyAction::Enter);
    assert_eq!(
        effects,
        vec![CapEffect::Notice(
            "Wait for the current change to finish.".into()
        )]
    );
}

#[test]
fn a_toolset_without_a_choice_and_a_failed_read_say_so() {
    let state = detail(
        "clock",
        "work",
        &json!({"name":"clock","has_category":false,"providers":[]}),
    );
    let view = state.view();
    assert!(view.setup.is_none());
    assert!(
        view.detail
            .join(" ")
            .contains("offers no provider to choose")
    );

    let mut state = detail("web", "work", &web());
    let effects = press(&mut state, KeyAction::Refresh);
    assert!(matches!(
        &effects[..],
        [CapEffect::FetchDetail { generation: 2, .. }]
    ));
    state.update(
        CapInput::SetupLoaded {
            generation: 2,
            result: Err(CapError::NotFound {
                route: "GET /api/tools/toolsets/web/config".into(),
            }),
        },
        0,
    );
    let view = state.view();
    assert!(view.setup.is_none());
    assert_eq!(
        view.detail,
        [
            "This gateway does not answer GET /api/tools/toolsets/web/config on Talaria's connection."
        ]
    );
}

#[test]
fn a_page_keeps_its_place_when_it_is_read_again() {
    let mut state = detail("web", "work", &web());
    provider(&mut state, 2);
    press(&mut state, KeyAction::Refresh);
    let moved = with(web(), |v| {
        v["providers"].as_array_mut().unwrap().remove(0);
    });
    state.update(
        CapInput::SetupLoaded {
            generation: 2,
            result: Ok(setup(&moved)),
        },
        0,
    );
    assert_eq!(info(&state, "Provider"), "Tavily");
    press(&mut state, KeyAction::Cancel);
    assert_eq!(page(&state).selected, 1);
}
