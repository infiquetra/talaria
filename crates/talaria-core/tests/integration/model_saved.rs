//! Issue 230 saved-file and command scenarios.

use crate::catalogue;
use crate::model_drive as drive;

use drive::{PROFILE, SID, move_down_to, one_mutate, open_loaded, press, saved_files, type_filter};
use hermes_contract::schemas::ModelOptionsResult;
use serde_json::json;
use talaria_core::models::{
    Effort, EffortCommand, ModelCommand, ModelCommandOrEffort, ModelsEffect, ModelsInput,
    ModelsState, PickerKey, RowKey, SavedChange, SavedCheck, SavedDefault, SavedModels,
    StaleReason, check_saved_default, parse_effort_command, parse_model_command,
};
use talaria_core::mutation::{MutationOutcome, MutationRequest};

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

#[test]
fn searching_from_a_recent_row_keeps_the_same_model_selected() {
    let mut saved = SavedModels::empty();
    saved.record_recent(PROFILE, "one", "beta");
    let mut state = open_loaded(two_providers(), Some("high"), saved);
    let _ = press(&mut state, PickerKey::Home);
    assert_eq!(
        drive::selected_key(&state),
        Some(RowKey::Recent {
            provider: "one".into(),
            model: "beta".into()
        })
    );

    // The search hides the Recent group and still lists both alpha and beta.
    let _ = type_filter(&mut state, "a");
    let listed = state.view().expect("open").rows.len();
    assert!(group_rows(&state, "Recent").is_empty());
    assert!(listed >= 2, "alpha and beta both match");
    assert_eq!(
        drive::selected_key(&state),
        Some(key("one", "beta")),
        "the selection follows the model to its provider"
    );
    let request = one_mutate(&press(&mut state, PickerKey::Enter));
    assert_eq!(request.payload["model"], "beta");
    assert_eq!(request.payload["provider"], "one");
}

#[test]
fn a_model_row_keeps_the_selection_when_the_recent_group_returns() {
    let mut saved = SavedModels::empty();
    saved.record_recent(PROFILE, "one", "beta");
    let mut state = open_loaded(two_providers(), Some("high"), saved);
    move_down_to(&mut state, &key("one", "beta"));
    let _ = type_filter(&mut state, "b");
    assert_eq!(drive::selected_key(&state), Some(key("one", "beta")));
    let _ = press(&mut state, PickerKey::Backspace);
    assert_eq!(
        drive::selected_key(&state),
        Some(key("one", "beta")),
        "the same row, not its copy under Recent"
    );
}

/// Ask for a model the way the picker does and return the request Hermes gets.
fn ask_for(state: &mut ModelsState, provider: &str, model: &str) -> MutationRequest {
    if state.view().is_none() {
        let _ = state.update(ModelsInput::OpenPicker {
            session_id: Some(SID.into()),
            profile: PROFILE.into(),
        });
    }
    let _ = state.update(ModelsInput::SelectRow(RowKey::Provider {
        provider: provider.into(),
        expanded: false,
    }));
    let _ = press(state, PickerKey::Home);
    move_down_to(state, &key(provider, model));
    one_mutate(&press(state, PickerKey::Enter))
}

fn held(state: &mut ModelsState, request: MutationRequest, model: &str) -> Vec<ModelsEffect> {
    state.update(ModelsInput::MutationReturned {
        request,
        outcome: MutationOutcome::Deferred(json!({
            "session_id": SID,
            "operation": "model",
            "status": "deferred",
            "model": model,
        })),
    })
}

fn updated(state: &mut ModelsState, payload: serde_json::Value) -> Vec<ModelsEffect> {
    state.update(ModelsInput::SessionEvent {
        session_id: SID.into(),
        type_name: "session.updated".into(),
        payload,
    })
}

fn recent_rows(state: &mut ModelsState) -> Vec<String> {
    let _ = state.update(ModelsInput::OpenPicker {
        session_id: Some(SID.into()),
        profile: PROFILE.into(),
    });
    let rows = group_rows(state, "Recent");
    let _ = press(state, PickerKey::Close);
    rows
}

#[test]
fn a_held_switch_is_recorded_once_hermes_applies_it() {
    let mut state = open_loaded(two_providers(), Some("high"), SavedModels::empty());
    let request = ask_for(&mut state, "one", "beta");
    let effects = held(&mut state, request, "beta");
    assert!(
        saved_files(&effects).is_empty(),
        "nothing is written while Hermes holds the switch"
    );
    assert!(recent_rows(&mut state).is_empty());

    let effects = updated(
        &mut state,
        json!({"operation": "model", "model": "beta", "provider": "one"}),
    );
    assert_eq!(
        effects
            .iter()
            .filter_map(|effect| match effect {
                ModelsEffect::SaveFile(_, changes) => Some(changes.clone()),
                _ => None,
            })
            .collect::<Vec<_>>(),
        [vec![SavedChange::Recent {
            profile: PROFILE.into(),
            provider: "one".into(),
            model: "beta".into(),
        }]],
        "the applied route is recorded, once"
    );
    assert_eq!(saved_files(&effects)[0].recent(PROFILE), ["one::beta"]);

    // The choice is settled, so a later report of the same route records nothing more.
    let again = updated(
        &mut state,
        json!({"operation": "model", "model": "beta", "provider": "one"}),
    );
    assert!(saved_files(&again).is_empty());
}

#[test]
fn a_held_switch_hermes_refuses_is_never_recorded() {
    let mut state = open_loaded(two_providers(), Some("high"), SavedModels::empty());
    let request = ask_for(&mut state, "one", "beta");
    let _ = held(&mut state, request, "beta");
    let refused = updated(
        &mut state,
        json!({
            "operation": "model",
            "status": "refused",
            "target_model": "beta",
            "reason": "model_resolution_failed",
            "model": "alpha",
        }),
    );
    assert!(saved_files(&refused).is_empty());

    // A later change to the session by someone else is not this person's choice either.
    let other = updated(
        &mut state,
        json!({"operation": "model", "model": "beta", "provider": "one"}),
    );
    assert!(saved_files(&other).is_empty());
    assert!(recent_rows(&mut state).is_empty());
}

#[test]
fn a_held_switch_a_newer_choice_replaces_is_never_recorded() {
    let mut state = open_loaded(two_providers(), Some("high"), SavedModels::empty());
    let request = ask_for(&mut state, "one", "beta");
    let _ = held(&mut state, request, "beta");

    let request = ask_for(&mut state, "two", "gamma");
    let effects = state.update(ModelsInput::MutationReturned {
        request,
        outcome: MutationOutcome::Committed(json!({
            "session_id": SID,
            "operation": "model",
            "model": "gamma",
            "provider": "two",
        })),
    });
    assert_eq!(saved_files(&effects)[0].recent(PROFILE), ["two::gamma"]);
    let late = updated(
        &mut state,
        json!({"operation": "model", "model": "gamma", "provider": "two"}),
    );
    assert!(saved_files(&late).is_empty());
    assert_eq!(recent_rows(&mut state), [" ● Two / gamma"]);
}

#[test]
fn a_switch_with_no_named_provider_is_recorded_when_hermes_names_it() {
    for held_first in [false, true] {
        let mut state = open_loaded(two_providers(), Some("high"), SavedModels::empty());
        let _ = press(&mut state, PickerKey::Close);
        let request = one_mutate(&state.update(ModelsInput::Command {
            session_id: Some(SID.into()),
            profile: PROFILE.into(),
            command: Ok(ModelCommandOrEffort::Model(ModelCommand::Switch {
                model: "beta".into(),
                provider: None,
                effort: None,
                save_default: false,
            })),
        }));
        let receipt = json!({"session_id": SID, "operation": "model", "model": "beta"});
        let effects = state.update(ModelsInput::MutationReturned {
            request,
            outcome: if held_first {
                MutationOutcome::Deferred(receipt)
            } else {
                MutationOutcome::Committed(receipt)
            },
        });
        assert!(
            saved_files(&effects).is_empty(),
            "{held_first}: no provider is known yet"
        );

        let effects = updated(
            &mut state,
            json!({"operation": "model", "model": "beta", "provider": "one"}),
        );
        assert_eq!(
            saved_files(&effects)[0].recent(PROFILE),
            ["one::beta"],
            "{held_first}: the route Hermes resolved"
        );
    }
}

#[test]
fn a_write_carries_the_change_and_not_only_a_copy_of_the_file() {
    let mut state = open_loaded(two_providers(), Some("high"), SavedModels::empty());
    move_down_to(&mut state, &key("one", "beta"));
    let starred = press(&mut state, PickerKey::ToggleFavourite);
    let favourite = SavedChange::Favourite {
        route: "one::beta".into(),
        starred: true,
    };
    assert_eq!(
        starred,
        [ModelsEffect::SaveFile(
            saved_files(&starred)[0].clone(),
            vec![favourite.clone()]
        )]
    );

    // A switch that also saves the default writes once, with both changes.
    let _ = press(&mut state, PickerKey::ToggleScope);
    let request = one_mutate(&press(&mut state, PickerKey::Enter));
    let effects = state.update(ModelsInput::MutationReturned {
        request,
        outcome: MutationOutcome::Committed(json!({
            "session_id": SID,
            "operation": "model",
            "model": "beta",
            "provider": "one",
        })),
    });
    let default = SavedChange::Default {
        profile: PROFILE.into(),
        route: Some(("beta".into(), "one".into())),
        effort: None,
    };
    let recent = SavedChange::Recent {
        profile: PROFILE.into(),
        provider: "one".into(),
        model: "beta".into(),
    };
    let writes: Vec<_> = effects
        .iter()
        .filter_map(|effect| match effect {
            ModelsEffect::SaveFile(_, changes) => Some(changes.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(writes, [vec![default.clone(), recent.clone()]]);

    // Replayed onto a file another client has changed since, the changes keep its contents.
    let mut theirs = SavedModels::from_json(
        r#"{"version":1,"favourites":["two::gamma"],"defaults":{"fixture":{"effort":"low"},"other":{"model":"m","provider":"p"}},"recent":{"fixture":["two::gamma"]}}"#,
    )
    .expect("the other client's file");
    for change in [&favourite, &default, &recent] {
        assert!(theirs.apply(change));
    }
    assert_eq!(theirs.favourites, ["two::gamma", "one::beta"]);
    assert_eq!(theirs.defaults[PROFILE].model.as_deref(), Some("beta"));
    assert_eq!(theirs.defaults[PROFILE].provider.as_deref(), Some("one"));
    assert_eq!(
        theirs.defaults[PROFILE].effort,
        Some(Effort::Low),
        "an effort this client did not set stays"
    );
    assert_eq!(theirs.defaults["other"].model.as_deref(), Some("m"));
    assert_eq!(theirs.recent(PROFILE), ["one::beta", "two::gamma"]);
    assert!(!theirs.apply(&favourite) && !theirs.apply(&default) && !theirs.apply(&recent));

    let unstar = SavedChange::Favourite {
        route: "two::gamma".into(),
        starred: false,
    };
    assert!(theirs.apply(&unstar) && !theirs.apply(&unstar));
    assert_eq!(theirs.favourites, ["one::beta"]);
    let clear = SavedChange::Default {
        profile: PROFILE.into(),
        route: None,
        effort: Some(None),
    };
    assert!(theirs.apply(&clear));
    assert_eq!(theirs.defaults[PROFILE].effort, None);
    assert_eq!(theirs.defaults[PROFILE].model.as_deref(), Some("beta"));
}

#[test]
fn switching_back_to_the_newest_route_still_sends_the_change() {
    let mut state = open_loaded(two_providers(), Some("high"), SavedModels::empty());
    let _ = switch_to(&mut state, "one", "beta");
    // Another client moves the session away; this client's list still starts with beta.
    let _ = state.update(ModelsInput::SessionEvent {
        session_id: SID.into(),
        type_name: "session.info".into(),
        payload: json!({"model": "gamma", "provider": "two"}),
    });
    let effects = switch_to(&mut state, "one", "beta");
    assert!(
        matches!(
            &effects[..],
            [.., ModelsEffect::SaveFile(_, changes)] | [ModelsEffect::SaveFile(_, changes), ..]
                if changes.len() == 1
        ),
        "the file may hold another client's newer route: {effects:?}"
    );
}
