//! Issue 230 saved-file and command scenarios.

use crate::catalogue;
use crate::model_drive as drive;

use drive::{PROFILE, SID, move_down_to, one_mutate, open_loaded, press, saved_files, type_filter};
use hermes_contract::schemas::ModelOptionsResult;
use serde_json::json;
use talaria_core::models::{
    Effort, EffortCommand, ModelCommand, ModelsEffect, ModelsInput, ModelsState, PickerKey, RowKey,
    SavedCheck, SavedDefault, SavedModels, StaleReason, check_saved_default, parse_effort_command,
    parse_model_command,
};
use talaria_core::mutation::MutationOutcome;

const USAGE_MODEL: &str =
    "Usage: /model [<model> [--provider <id>] [--effort <level>] [--default]]";
const USAGE_EFFORT: &str =
    "Usage: /effort [none|minimal|low|medium|high|xhigh|max|ultra|default] [--default]";

#[test]
fn commands_parse() {
    let parsed = parse_model_command("glm-5 --provider ollama-cloud --effort high --default")
        .expect("full model command");
    assert_eq!(
        parsed,
        ModelCommand::Switch {
            model: "glm-5".to_owned(),
            provider: Some("ollama-cloud".to_owned()),
            effort: Some(Effort::High),
            save_default: true,
        }
    );
    let reordered = parse_model_command("glm-5 --default --effort high --provider ollama-cloud")
        .expect("flags after the model");
    assert_eq!(reordered, parsed);
    assert_eq!(
        parse_model_command("").expect("open"),
        ModelCommand::OpenPicker
    );

    for arg in [
        "--effort high glm-5",
        "--effort high",
        "glm-5 --provider ollama-cloud --provider other",
        "glm-5 --fast",
        "glm-5 --provider",
        "glm-5 --effort default",
        "glm-5 --effort hgih",
    ] {
        assert_eq!(parse_model_command(arg).expect_err(arg), USAGE_MODEL);
    }

    assert_eq!(
        parse_effort_command("default").expect("profile effort"),
        EffortCommand::Set {
            level: None,
            save_default: false
        }
    );
    assert_eq!(
        parse_effort_command("high --default").expect("save effort"),
        EffortCommand::Set {
            level: Some(Effort::High),
            save_default: true
        }
    );
    assert_eq!(parse_effort_command("").expect("show"), EffortCommand::Show);
    for arg in ["extreme", "--default", "high low"] {
        assert_eq!(parse_effort_command(arg).expect_err(arg), USAGE_EFFORT);
    }
}

#[test]
fn stale_check_rules() {
    let saved = SavedDefault {
        model: Some("glm-5".to_owned()),
        provider: Some("ollama-cloud".to_owned()),
        effort: Some(Effort::High),
    };
    assert_eq!(
        check_saved_default(
            &saved,
            Some(&catalogue::stale_options(true, vec!["glm-5"], Some(1)))
        ),
        SavedCheck::Keep
    );
    assert_eq!(
        check_saved_default(
            &saved,
            Some(&catalogue::parse(json!({
                "model": "",
                "provider": "",
                "providers": [{
                    "slug": "other",
                    "name": "Other",
                    "models": ["glm-5"],
                    "authenticated": true
                }]
            })))
        ),
        SavedCheck::DropModelAndProvider(StaleReason::ProviderNotSetUp)
    );
    assert_eq!(
        check_saved_default(
            &saved,
            Some(&catalogue::stale_options(false, vec!["glm-5"], Some(1)))
        ),
        SavedCheck::DropModelAndProvider(StaleReason::ProviderNotSetUp)
    );
    assert_eq!(
        check_saved_default(
            &saved,
            Some(&catalogue::stale_options(
                true,
                vec!["other-model"],
                Some(1)
            ))
        ),
        SavedCheck::DropModelAndProvider(StaleReason::ModelNotListed)
    );
    assert_eq!(
        check_saved_default(
            &saved,
            Some(&catalogue::stale_options(
                true,
                vec!["other-model"],
                Some(30)
            ))
        ),
        SavedCheck::Keep
    );
    assert_eq!(
        check_saved_default(&saved, None),
        SavedCheck::DropModelAndProvider(StaleReason::ListUnreadable)
    );
}

#[test]
fn the_recent_list_keeps_five_newest_first_for_each_profile() {
    let mut saved = SavedModels::empty();
    for model in ["a", "b", "c", "d", "e", "f"] {
        assert!(saved.record_recent("work", "p", model));
    }
    assert_eq!(
        saved.recent("work"),
        ["p::f", "p::e", "p::d", "p::c", "p::b"]
    );

    // Switching back to a listed route moves it to the front without a second entry.
    assert!(saved.record_recent("work", "p", "d"));
    assert_eq!(
        saved.recent("work"),
        ["p::d", "p::f", "p::e", "p::c", "p::b"]
    );
    assert!(
        !saved.record_recent("work", "p", "d"),
        "the newest route is already first"
    );
    assert!(!saved.record_recent("work", "", "d") && !saved.record_recent("work", "p", " "));

    // The same model on another provider is another route, and each profile has its own list.
    assert!(saved.record_recent("home", "q", "d"));
    assert_eq!(saved.recent("home"), ["q::d"]);
    assert_eq!(saved.recent("work").len(), 5);
    assert!(saved.recent("nobody").is_empty());
}

#[test]
fn the_recent_list_survives_a_round_trip_beside_favourites_and_defaults() {
    let mut saved = SavedModels::from_json(
        r#"{"version":1,"favourites":["p::m"],"defaults":{"work":{"model":"m","provider":"p","effort":"high"}}}"#,
    )
    .expect("a file written before the recent list existed");
    assert_eq!(saved.favourites, ["p::m"]);
    assert_eq!(saved.defaults["work"].effort, Some(Effort::High));
    assert!(saved.recent("work").is_empty());
    assert!(
        !saved.to_json().expect("encode").contains("recent"),
        "an empty recent list leaves the file as it was"
    );

    saved.record_recent("work", "p", "m");
    saved.record_recent("work", "q", "n");
    saved.record_recent("home", "p", "m");
    let text = saved.to_json().expect("encode");
    let again = SavedModels::from_json(&text).expect("decode");
    assert_eq!(again, saved);
    assert_eq!(again.recent("work"), ["q::n", "p::m"]);
    assert_eq!(again.recent("home"), ["p::m"]);
    assert_eq!(again.favourites, ["p::m"]);
    assert_eq!(again.defaults["work"].model.as_deref(), Some("m"));
}

#[test]
fn a_damaged_recent_list_never_costs_the_favourites() {
    for recent in [
        r#"7"#,
        r#"["p::m"]"#,
        r#"{"work":"p::m"}"#,
        r#"{"work":[1,null,"no-separator","p::m","p::m","a::1","a::2","a::3","a::4","a::5"]}"#,
    ] {
        let text = format!(r#"{{"version":1,"favourites":["p::m"],"recent":{recent}}}"#);
        let saved = SavedModels::from_json(&text).expect("the file still loads");
        assert_eq!(saved.favourites, ["p::m"], "{recent}");
        assert!(saved.recent("work").len() <= 5, "{recent}");
    }
    let kept = SavedModels::from_json(
        r#"{"version":1,"recent":{"work":[1,"no-separator","p::m","p::m","a::1","a::2","a::3","a::4","a::5"]}}"#,
    )
    .expect("decode");
    assert_eq!(
        kept.recent("work"),
        ["p::m", "a::1", "a::2", "a::3", "a::4"]
    );
}

fn two_providers() -> ModelOptionsResult {
    catalogue::parse(json!({
        "model": "alpha",
        "provider": "one",
        "providers": [
            {
                "slug": "one",
                "name": "One",
                "models": ["alpha", "beta"],
                "is_current": true,
                "authenticated": true
            },
            {
                "slug": "two",
                "name": "Two",
                "models": ["gamma"],
                "authenticated": true
            }
        ]
    }))
}

fn key(provider: &str, model: &str) -> RowKey {
    RowKey::Model {
        provider: provider.into(),
        model: model.into(),
    }
}

fn group_rows(state: &ModelsState, heading: &str) -> Vec<String> {
    let view = state.view().expect("the picker is open");
    view.rows
        .iter()
        .skip_while(|row| !(row.header && row.text == heading))
        .skip(1)
        .take_while(|row| !row.header)
        .map(|row| row.text.clone())
        .collect()
}

/// Choose a model row, press Enter, and let Hermes accept the switch.
fn switch_to(state: &mut ModelsState, provider: &str, model: &str) -> Vec<ModelsEffect> {
    if state.view().is_none() {
        let _ = state.update(ModelsInput::OpenPicker {
            session_id: Some(SID.into()),
            profile: PROFILE.into(),
        });
    }
    let _ = press(state, PickerKey::Home);
    let wanted = key(provider, model);
    if drive::selected_key(state).as_ref() != Some(&wanted) {
        let _ = state.update(ModelsInput::SelectRow(RowKey::Provider {
            provider: provider.into(),
            expanded: false,
        }));
        move_down_to(state, &wanted);
    }
    let request = one_mutate(&press(state, PickerKey::Enter));
    state.update(ModelsInput::MutationReturned {
        request,
        outcome: MutationOutcome::Committed(json!({
            "session_id": SID,
            "operation": "model",
            "model": model,
            "provider": provider,
        })),
    })
}

#[test]
fn an_accepted_switch_is_saved_and_listed_under_recent() {
    let mut state = open_loaded(two_providers(), Some("high"), SavedModels::empty());
    assert!(
        group_rows(&state, "Recent").is_empty(),
        "the group is hidden while the list is empty"
    );

    let effects = switch_to(&mut state, "one", "beta");
    let saved = saved_files(&effects);
    assert_eq!(saved.len(), 1, "one write for one switch");
    assert_eq!(saved[0].recent(PROFILE), ["one::beta"]);
    assert!(saved[0].defaults.is_empty(), "a switch saves no default");

    let effects = switch_to(&mut state, "two", "gamma");
    assert_eq!(
        saved_files(&effects)[0].recent(PROFILE),
        ["two::gamma", "one::beta"]
    );

    let _ = state.update(ModelsInput::OpenPicker {
        session_id: Some(SID.into()),
        profile: PROFILE.into(),
    });
    assert_eq!(
        group_rows(&state, "Recent"),
        [" ● Two / gamma", "   One / beta"],
        "newest first, at the top of the list"
    );
    assert_eq!(
        state.view().expect("open").rows[0].text,
        "Recent",
        "the group leads the list"
    );
    assert_eq!(
        drive::selected_key(&state),
        Some(key("two", "gamma")),
        "the picker still opens on the current model under its provider"
    );

    let _ = type_filter(&mut state, "gam");
    assert!(
        group_rows(&state, "Recent").is_empty(),
        "the group is hidden while searching"
    );
}

#[test]
fn a_recent_row_switches_and_a_route_hermes_no_longer_lists_is_left_out() {
    let mut saved = SavedModels::empty();
    saved.record_recent(PROFILE, "one", "beta");
    saved.record_recent(PROFILE, "gone", "retired");
    saved.record_recent("another-profile", "two", "gamma");
    let mut state = open_loaded(two_providers(), Some("high"), saved);
    assert_eq!(group_rows(&state, "Recent"), ["   One / beta"]);

    let _ = press(&mut state, PickerKey::Home);
    assert_eq!(
        drive::selected_key(&state),
        Some(RowKey::Recent {
            provider: "one".into(),
            model: "beta".into()
        })
    );
    let request = one_mutate(&press(&mut state, PickerKey::Enter));
    assert_eq!(request.payload["model"], "beta");
    assert_eq!(request.payload["provider"], "one");
}
