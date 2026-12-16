use crate::model_drive as drive;

use drive::{SID, open_loaded, press, selected_key, type_filter};
use hermes_contract::schemas::ModelOptionsResult;
use serde_json::json;
use talaria_core::models::{
    ListScope, ModelMetadata, ModelsEffect, ModelsInput, ModelsState, PickerKey, RowKey,
    SavedModels,
};
use talaria_core::mutation::MutationOutcome;

fn catalog() -> ModelOptionsResult {
    serde_json::from_value(json!({"provider":"a","model":"shared","providers":[
        {"slug":"a","name":"Alpha Provider","authenticated":true,"models":["shared","quiet","blocked"],
         "capabilities":{"quiet":{"reasoning":false,"fast":true}},"unavailable_models":["blocked"],
         "pricing":{"shared":{"input":"$1/M","output":"$2/M","free":false}}},
        {"slug":"b","name":"Beta Provider","authenticated":true,"models":["shared","other"]},
        {"slug":"c","name":"Setup Provider","authenticated":false,"models":["cached-hidden"],"key_env":"EXAMPLE_KEY"}
    ]})).unwrap()
}
fn starred() -> SavedModels {
    let mut saved = SavedModels::empty();
    saved.favourites = vec!["b::other".into(), "a::shared".into(), "a::missing".into()];
    saved
}
fn state() -> ModelsState {
    open_loaded(catalog(), Some("high"), starred())
}
fn provider(slug: &str, expanded: bool) -> RowKey {
    RowKey::Provider {
        provider: slug.into(),
        expanded,
    }
}

#[test]
fn folding_is_local_and_search_and_reload_preserve_the_browsing_state() {
    let mut s = state();
    let mut result = catalog();
    result.providers[1].models.push("shared".into());
    s.update(ModelsInput::OptionsLoaded {
        metadata: Default::default(),
        session_id: SID.into(),
        result: result.clone(),
    });
    let count = |s: &ModelsState| s.view().unwrap().browse.unwrap().counts.models;
    assert_eq!(count(&s), 5);
    assert!(!routes(&s).iter().any(|(p, _)| p == "b"));
    press(&mut s, PickerKey::NextGroup);
    assert_eq!(selected_key(&s), Some(provider("b", false)));
    assert!(press(&mut s, PickerKey::Enter).is_empty());
    assert_eq!(selected_key(&s), Some(provider("b", true)));
    assert_eq!(count(&s), 5);
    press(&mut s, PickerKey::Down);
    assert_eq!(route(&selected_key(&s).unwrap()), ("b", "shared"));
    assert!(press(&mut s, PickerKey::FoldProvider).is_empty());
    assert_eq!(selected_key(&s), Some(provider("b", false)));
    type_filter(&mut s, "beta ");
    assert!(
        s.update(ModelsInput::PasteFilter("other\r\nignored".into()))
            .is_empty()
    );
    assert_eq!(s.view().unwrap().filter, "beta other");
    assert_eq!(route(&selected_key(&s).unwrap()), ("b", "other"));
    press(&mut s, PickerKey::ClearFilter);
    assert_eq!(selected_key(&s), Some(provider("b", false)));
    // A pointer click follows the same local fold path and remains usable while offline.
    s.update(ModelsInput::Connection { connected: false });
    assert!(
        s.update(ModelsInput::SelectRow(provider("b", false)))
            .is_empty()
    );
    assert_eq!(selected_key(&s), Some(provider("b", true)));
    s.update(ModelsInput::OptionsLoaded {
        metadata: Default::default(),
        session_id: SID.into(),
        result,
    });
    assert_eq!(selected_key(&s), Some(provider("b", true)));
    assert!(press(&mut s, PickerKey::Left).is_empty());
    assert_eq!(selected_key(&s), Some(provider("b", false)));
}
fn route(key: &RowKey) -> (&str, &str) {
    match key {
        RowKey::Model { provider, model }
        | RowKey::Favourite { provider, model }
        | RowKey::Recent { provider, model } => (provider, model),
        RowKey::Provider { provider, .. } | RowKey::NotSetUp { provider } => (provider, ""),
    }
}
fn routes(state: &ModelsState) -> Vec<(String, String)> {
    state
        .view()
        .unwrap()
        .rows
        .iter()
        .filter(|row| !row.header)
        .filter_map(|r| r.key.as_ref())
        .map(|key| {
            let (p, m) = route(key);
            (p.into(), m.into())
        })
        .collect()
}
fn details(state: &ModelsState) -> String {
    state
        .view()
        .unwrap()
        .browse
        .expect("browse facts")
        .details
        .join("\n")
}

#[test]
fn catalog_metadata_is_route_specific_sanitized_and_only_in_details() {
    let mut s = state();
    let original = s.view().unwrap().rows.to_vec();
    let metadata = ModelMetadata {
        display_name: Some("Build 1214\u{1b}".into()),
        canonical: Some("vendor/shared\u{202e}".into()),
        release_date: Some("2026-12-14".into()),
        last_updated: Some("2026-12-15".into()),
        provider_created: Some("2026-12-13".into()),
        family: Some("family\u{2066}".into()),
        description: Some("First sentence.\nSecond sentence.\u{7}".into()),
        tool_call: true,
        attachment: true,
        structured_output: true,
        interleaved: true,
    };
    s.update(ModelsInput::OptionsLoaded {
        session_id: SID.into(),
        result: catalog(),
        metadata: [("a".into(), [("shared".into(), metadata)].into())].into(),
    });
    assert_eq!(s.view().unwrap().rows, original);
    let shown = details(&s);
    for fact in [
        "Build: Build 1214\u{1b}",
        "Canonical ID: vendor/shared\u{202e}",
        "Released: 2026-12-14",
        "Last updated: 2026-12-15",
        "Provider created: 2026-12-13",
        "Family: family\u{2066}",
        "Capabilities: tools, attachments, structured output, interleaved thinking",
        "Description: First sentence.\nSecond sentence.\u{7}",
    ] {
        assert!(
            shown.contains(talaria_core::text::sanitize(fact).as_ref()),
            "{shown}"
        );
    }
    assert!(!shown.contains(['\u{1b}', '\u{202e}', '\u{2066}', '\u{7}']));
    type_filter(&mut s, "beta shared");
    assert_eq!(route(&selected_key(&s).unwrap()), ("b", "shared"));
    assert!(!details(&s).contains("1214"));
}

#[test]
fn catalog_metadata_omits_empty_fields_and_does_not_survive_a_stock_reload() {
    let mut s = state();
    let baseline = details(&s);
    let metadata = ModelMetadata {
        display_name: Some("shared".into()),
        family: Some("  ".into()),
        tool_call: true,
        ..Default::default()
    };
    s.update(ModelsInput::OptionsLoaded {
        session_id: SID.into(),
        result: catalog(),
        metadata: [("a".into(), [("shared".into(), metadata)].into())].into(),
    });
    let shown = details(&s);
    assert!(shown.contains("Capabilities: tools"));
    for label in [
        "Build:",
        "Family:",
        "Released:",
        "Description:",
        "Canonical ID:",
        "Provider created:",
    ] {
        assert!(!shown.contains(label), "{shown}");
    }
    press(&mut s, PickerKey::Refresh);
    s.update(ModelsInput::OptionsLoaded {
        session_id: SID.into(),
        result: catalog(),
        metadata: Default::default(),
    });
    assert_eq!(details(&s), baseline);
}

#[test]
fn all_keeps_stars_in_provider_order_and_current_independent() {
    let mut s = state();
    let current = selected_key(&s).unwrap();
    s.update(ModelsInput::SelectRow(provider("b", false)));
    s.update(ModelsInput::SelectRow(current));
    assert_eq!(
        routes(&s),
        [
            ("a", "shared"),
            ("a", "quiet"),
            ("a", "blocked"),
            ("b", "shared"),
            ("b", "other"),
            ("c", "")
        ]
        .map(|(p, m)| (p.into(), m.into()))
    );
    assert_eq!(route(&selected_key(&s).unwrap()), ("a", "shared"));
    let view = s.view().unwrap();
    let headers: Vec<_> = view
        .rows
        .iter()
        .filter(|r| r.header)
        .map(|r| r.text.as_str())
        .collect();
    assert_eq!(
        headers,
        ["Alpha Provider", "Beta Provider", "Needs setup (1)"]
    );
    assert_eq!(view.rows.iter().filter(|r| r.text.contains('●')).count(), 1);
    press(&mut s, PickerKey::Home);
    assert_eq!(
        s.view()
            .unwrap()
            .rows
            .iter()
            .filter(|r| r.text.contains('●'))
            .count(),
        1
    );
    assert!(!routes(&s).iter().any(|(_, m)| m == "cached-hidden"));
}
#[test]
fn scopes_counts_search_and_reload_keep_identity() {
    let mut s = state();
    let b = s.view().unwrap().browse.unwrap();
    assert_eq!(
        (
            b.counts.models,
            b.counts.providers,
            b.counts.starred,
            b.counts.configured,
            b.counts.setup
        ),
        (5, 3, 3, 2, 1)
    );
    for (key, scope, count) in [
        (PickerKey::ChipsNext, ListScope::Starred, 3),
        (PickerKey::ChipsNext, ListScope::Configured, 3),
        (PickerKey::ChipsNext, ListScope::SetUp, 1),
        (PickerKey::ChipsNext, ListScope::All, 4),
        (PickerKey::ChipsPrev, ListScope::SetUp, 1),
    ] {
        press(&mut s, key);
        assert_eq!(s.view().unwrap().browse.unwrap().scope, scope);
        assert_eq!(routes(&s).len(), count);
        if scope == ListScope::Starred {
            assert_eq!(
                routes(&s),
                [("b", "other"), ("a", "shared"), ("a", "missing")]
                    .map(|(p, m)| (p.into(), m.into()))
            );
        }
    }
    press(&mut s, PickerKey::ChipsNext);
    type_filter(&mut s, "AlPhA SHARED");
    assert_eq!(routes(&s), [("a".into(), "shared".into())]);
    let identity = selected_key(&s);
    press(&mut s, PickerKey::ChipsNext);
    assert_eq!(s.view().unwrap().filter, "AlPhA SHARED");
    press(&mut s, PickerKey::Refresh);
    s.update(ModelsInput::OptionsLoaded {
        metadata: Default::default(),
        session_id: SID.into(),
        result: catalog(),
    });
    assert_eq!(s.view().unwrap().browse.unwrap().scope, ListScope::Starred);
    assert_eq!(
        selected_key(&s).as_ref().map(route),
        identity.as_ref().map(route)
    );
    press(&mut s, PickerKey::ClearFilter);
    type_filter(&mut s, "missing");
    assert_eq!(route(&selected_key(&s).unwrap()), ("a", "missing"));
}
#[test]
fn provider_matches_keep_children_and_headers() {
    let mut s = state();
    type_filter(&mut s, "Beta");
    assert_eq!(
        routes(&s),
        [("b".into(), "shared".into()), ("b".into(), "other".into())]
    );
    press(&mut s, PickerKey::ClearFilter);
    type_filter(&mut s, "quiet");
    assert_eq!(s.view().unwrap().rows[0].text, "Alpha Provider");
    assert_eq!(route(&selected_key(&s).unwrap()), ("a", "quiet"));
    for key in [
        PickerKey::Up,
        PickerKey::Down,
        PickerKey::Home,
        PickerKey::End,
    ] {
        press(&mut s, key);
        assert!(
            s.view().unwrap().rows[s.view().unwrap().selected.unwrap()]
                .key
                .is_some()
        );
    }
    press(&mut s, PickerKey::ClearFilter);
    type_filter(&mut s, "shared");
    assert_eq!(routes(&s).len(), 2);
}
#[test]
fn starring_keeps_exact_selection_and_neighbors_in_both_provider_views() {
    for scope_keys in [0, 2] {
        let mut s = open_loaded(catalog(), Some("high"), SavedModels::empty());
        for _ in 0..scope_keys {
            press(&mut s, PickerKey::ChipsNext);
        }
        press(&mut s, PickerKey::NextGroup);
        press(&mut s, PickerKey::Right);
        press(&mut s, PickerKey::Down);
        let index = s.view().unwrap().selected.unwrap();
        let before = routes(&s);
        let selected = selected_key(&s);
        for starred in [true, false] {
            press(&mut s, PickerKey::ToggleFavourite);
            let view = s.view().unwrap();
            assert_eq!(view.selected, Some(index));
            assert_eq!(view.rows[index].text.contains('★'), starred);
            assert_eq!(routes(&s), before);
            assert_eq!(selected_key(&s), selected);
        }
        press(&mut s, PickerKey::Down);
        assert_eq!(s.view().unwrap().selected, Some(index + 1));
        assert_eq!(route(&selected_key(&s).unwrap()), ("b", "other"));
    }
}

#[test]
fn unstarring_selects_the_next_shortlist_row_or_the_previous_at_the_end() {
    let mut saved = starred();
    saved.favourites.push("a::shared".into());
    let mut s = open_loaded(catalog(), Some("high"), saved);
    press(&mut s, PickerKey::ChipsNext);
    assert_eq!(s.view().unwrap().selected, Some(2));
    press(&mut s, PickerKey::ToggleFavourite);
    assert_eq!(s.view().unwrap().selected, Some(2));
    assert_eq!(route(&selected_key(&s).unwrap()), ("a", "missing"));
    press(&mut s, PickerKey::ToggleFavourite);
    assert_eq!(s.view().unwrap().selected, Some(1));
    assert_eq!(route(&selected_key(&s).unwrap()), ("b", "other"));
    press(&mut s, PickerKey::ToggleFavourite);
    assert_eq!(s.view().unwrap().selected, None);
}

#[test]
fn group_jumps_use_visible_sections_and_skip_empty_providers() {
    let mut result = catalog();
    result.providers.insert(
        1,
        serde_json::from_value(json!({
            "slug":"empty","name":"Empty Provider","authenticated":true,"models":[]
        }))
        .unwrap(),
    );
    let mut s = open_loaded(result, Some("high"), SavedModels::empty());
    press(&mut s, PickerKey::Down);
    assert_eq!(route(&selected_key(&s).unwrap()), ("a", "quiet"));
    for (key, expected) in [
        (PickerKey::PreviousGroup, ("a", "quiet")),
        (PickerKey::NextGroup, ("b", "")),
        (PickerKey::NextGroup, ("c", "")),
        (PickerKey::NextGroup, ("c", "")),
        (PickerKey::PreviousGroup, ("b", "")),
        (PickerKey::PreviousGroup, ("a", "")),
    ] {
        press(&mut s, key);
        assert_eq!(route(&selected_key(&s).unwrap()), expected);
    }
    type_filter(&mut s, "provider shared");
    press(&mut s, PickerKey::NextGroup);
    assert_eq!(route(&selected_key(&s).unwrap()), ("b", "shared"));
    press(&mut s, PickerKey::NextGroup);
    assert_eq!(route(&selected_key(&s).unwrap()), ("b", "shared"));
    assert_eq!(s.view().unwrap().filter, "provider shared");
}
#[test]
fn badge_priority() {
    let mut result = catalog();
    result.providers[0].unavailable_models = Some(vec!["quiet".into()]);
    let mut s = open_loaded(result, Some("high"), starred());
    s.update(ModelsInput::SelectRow(provider("b", false)));
    let view = s.view().unwrap();
    for (provider, model, badges) in [
        ("a", "quiet", &["unavailable"][..]),
        ("a", "shared", &["current"][..]),
        ("b", "shared", &[][..]),
    ] {
        let r = view
            .rows
            .iter()
            .find(|r| {
                r.key
                    .as_ref()
                    .is_some_and(|k| route(k) == (provider, model))
            })
            .unwrap();
        assert_eq!(r.badges, badges, "{provider}/{model}");
    }
    assert!(
        !view
            .rows
            .iter()
            .any(|r| r.badges.iter().any(|b| b == "effort ?")),
        "an ordinary row carries no badge"
    );
    s.update(ModelsInput::OptionsLoaded {
        metadata: Default::default(),
        session_id: SID.into(),
        result: catalog(),
    });
    type_filter(&mut s, "quiet");
    assert_eq!(
        s.view().unwrap().rows.last().unwrap().badges,
        ["effort not offered"]
    );
    assert!(details(&s).contains("Reasoning effort: not offered"));
    let mut limited = catalog();
    limited.providers[0].limit = Some(
        serde_json::from_value(
            json!({"scope":"models","models":{"shared":"2026-11-04T20:00:00Z"}}),
        )
        .unwrap(),
    );
    s.update(ModelsInput::OptionsLoaded {
        metadata: Default::default(),
        session_id: SID.into(),
        result: limited,
    });
    press(&mut s, PickerKey::ClearFilter);
    type_filter(&mut s, "alpha shared");
    assert!(s.view().unwrap().rows.last().unwrap().badges[0].starts_with("rate-limited"));
}
#[test]
fn other_routes_hide_unknown_context_and_applied_effort() {
    let mut s = state();
    let d = details(&s);
    for text in [
        "Effort: high requested; Hermes limits it to what this route accepts",
        "Price: $1/M in · $2/M out",
        "Account: configured in Hermes (not checked)",
    ] {
        assert!(d.contains(text), "{d}");
    }
    for text in [
        "unknown",
        "Applied",
        "Context",
        "Support:",
        "Selected:",
        "Requested:",
        "F2/Ctrl+E",
        "credential not verified",
    ] {
        assert!(!d.contains(text), "{text}: {d}");
    }
    type_filter(&mut s, "beta shared");
    let d = details(&s);
    assert!(
        d.contains("Hermes limits it to what this route accepts"),
        "{d}"
    );
    assert!(!d.contains("Context") && !d.contains("unknown"), "{d}");
    press(&mut s, PickerKey::ClearFilter);
    type_filter(&mut s, "quiet");
    let d = details(&s);
    assert!(d.contains("Reasoning effort: not offered"), "{d}");
    assert!(d.contains("Fast tier available"), "{d}");
    assert!(!d.contains("Catalogue: fast"), "{d}");
    assert!(!d.contains("Price:"), "{d}");
    press(&mut s, PickerKey::ClearFilter);
    type_filter(&mut s, "alpha shared");
    s.update(ModelsInput::EffortReadFailed {
        session_id: SID.into(),
        reason: "failed".into(),
        unknown_method: false,
    });
    assert!(details(&s).contains("Effort: could not be read"));
}
#[test]
fn current_route_details_show_sent_effort_and_context() {
    let mut s = state();
    s.update(ModelsInput::SessionEvent {
        session_id: SID.into(),
        type_name: "session.info".into(),
        payload: json!({"model":"shared","provider":"a","reasoning_effort":"high",
            "reasoning_effort_wire":"medium","usage":{"context_max":200000}}),
    });
    let d = details(&s);
    assert!(d.contains("Effort: high requested, sent as medium"), "{d}");
    assert!(d.contains("Context: 200K tokens"), "{d}");
    assert_eq!(
        s.view().unwrap().browse.unwrap().current,
        Some("Alpha Provider / shared · high")
    );
    press(&mut s, PickerKey::Right);
    let d = details(&s);
    assert!(
        d.contains("Effort: xhigh requested; Hermes limits it to what this route accepts"),
        "a new request is not reported as already sent: {d}"
    );
    assert!(d.contains("Context: 200K tokens"), "{d}");
    press(&mut s, PickerKey::Left);
    type_filter(&mut s, "beta shared");
    let d = details(&s);
    assert!(!d.contains("sent as") && !d.contains("Context"), "{d}");
}
/// The picker with `shared` on provider `a` as the route in use and no context size yet.
fn current_route_without_context() -> ModelsState {
    let mut s = state();
    s.update(ModelsInput::SessionEvent {
        session_id: SID.into(),
        type_name: "session.info".into(),
        payload: json!({"model":"shared","provider":"a","reasoning_effort":"high"}),
    });
    assert!(!details(&s).contains("Context"), "{}", details(&s));
    s
}
#[test]
fn context_size_is_read_from_every_event_shape_hermes_sends() {
    // The shapes are the ones in the recorded frames: `session.info` has only a top-level
    // `context_length`, `message.complete` only `usage.context_max`, `session.usage` both.
    for (type_name, payload) in [
        (
            "session.info",
            json!({"model":"shared","provider":"a","reasoning_effort":"high","context_length":200000}),
        ),
        (
            "message.complete",
            json!({"status":"complete","text":"ok","usage":{"context_max":200000}}),
        ),
        (
            "session.usage",
            json!({"context_length":200000,"usage":{"context_max":200000}}),
        ),
    ] {
        let mut s = current_route_without_context();
        s.update(ModelsInput::SessionEvent {
            session_id: SID.into(),
            type_name: type_name.into(),
            payload,
        });
        let d = details(&s);
        assert!(d.contains("Context: 200K tokens"), "{type_name}: {d}");
    }
    // An unrelated event's `context_length` is not taken as the route's context size.
    let mut s = current_route_without_context();
    s.update(ModelsInput::SessionEvent {
        session_id: SID.into(),
        type_name: "tool.complete".into(),
        payload: json!({"context_length":200000,"usage":{"context_max":200000}}),
    });
    assert!(!details(&s).contains("Context"), "{}", details(&s));
}
#[test]
fn a_route_switch_forgets_the_old_routes_context_and_sent_effort() {
    let mut s = state();
    s.update(ModelsInput::SessionEvent {
        session_id: SID.into(),
        type_name: "session.info".into(),
        payload: json!({"model":"shared","provider":"a","reasoning_effort":"high",
            "reasoning_effort_wire":"medium","usage":{"context_max":200000}}),
    });
    s.update(ModelsInput::SessionEvent {
        session_id: SID.into(),
        type_name: "session.updated".into(),
        payload: json!({"operation":"model","model":"shared","provider":"b"}),
    });
    type_filter(&mut s, "beta shared");
    let rows = &s.view().unwrap().rows;
    assert!(
        rows.iter()
            .any(|row| row.text.contains('●') && row.text.contains("shared")),
        "the switched-to route is current"
    );
    let d = details(&s);
    assert!(!d.contains("sent as") && !d.contains("Context"), "{d}");
}
#[test]
fn setup_hints_from_unconfigured_providers_are_not_a_partial_catalogue() {
    let mut result = catalog();
    result.providers[2].warning =
        Some("run `hermes model` to configure (oauth_device_code)".into());
    let mut s = open_loaded(result, Some("high"), starred());
    assert_eq!(s.view().unwrap().banner, None);
    type_filter(&mut s, "setup provider");
    let d = details(&s);
    assert!(
        d.contains("Setup: run `hermes model` to configure (oauth_device_code)"),
        "{d}"
    );
    assert!(d.contains("Status: needs setup"), "{d}");
    assert!(
        !d.contains("Selected:") && !d.contains("Partial catalogue"),
        "{d}"
    );
}
#[test]
fn a_signed_in_provider_warning_shows_only_on_its_own_rows() {
    let mut result = catalog();
    result.providers[0].warning = Some("checking plan".into());
    let mut s = open_loaded(result, Some("high"), starred());
    assert_eq!(s.view().unwrap().banner, None);
    type_filter(&mut s, "alpha shared");
    assert!(
        details(&s).contains("Warning: checking plan"),
        "{}",
        details(&s)
    );
    press(&mut s, PickerKey::ClearFilter);
    type_filter(&mut s, "beta shared");
    assert!(!details(&s).contains("checking plan"), "{}", details(&s));
}
#[test]
fn footer_names_left_right_effort_and_save_scope() {
    let s = state();
    let view = s.view().unwrap();
    for text in [
        "Enter switch",
        "←→ effort",
        "Ctrl+G save",
        "Shift+↑↓ group",
        "F2 details",
        "effort: high",
    ] {
        assert!(view.hints.contains(text), "{text}: {}", view.hints);
    }
    assert_eq!(ListScope::SetUp.label(), "Needs setup");
}
#[test]
fn details_layer_never_confirms() {
    let mut s = state();
    type_filter(&mut s, "shared");
    let selected = selected_key(&s);
    press(&mut s, PickerKey::Details);
    assert!(s.view().unwrap().browse.unwrap().details_open);
    for key in [
        PickerKey::Enter,
        PickerKey::ToggleFavourite,
        PickerKey::ToggleScope,
        PickerKey::ChipsNext,
        PickerKey::Refresh,
        PickerKey::Right,
        PickerKey::Char('x'),
        PickerKey::ClearFilter,
        PickerKey::Down,
        PickerKey::PageDown,
        PickerKey::End,
        PickerKey::Close,
    ] {
        assert!(
            press(&mut s, key).is_empty(),
            "details emitted effects for {key:?}"
        );
        assert_eq!(selected_key(&s), selected);
        assert_eq!(s.view().unwrap().filter, "shared");
    }
    assert!(s.view().unwrap().browse.unwrap().details_scroll > 0);
    assert!(press(&mut s, PickerKey::Escape).is_empty());
    assert!(!s.view().unwrap().browse.unwrap().details_open);
    assert!(press(&mut s, PickerKey::Escape).is_empty());
    assert_eq!(s.view().unwrap().filter, "");
    assert_eq!(
        press(&mut s, PickerKey::Escape),
        [ModelsEffect::CloseOverlay]
    );
}
#[test]
fn loading_has_no_selectable_placeholder_and_failures_keep_rows() {
    let mut s = ModelsState::new("L", Ok(SavedModels::empty()));
    s.update(ModelsInput::OpenPicker {
        session_id: Some(SID.into()),
        profile: "example".into(),
    });
    assert!(s.view().unwrap().rows.is_empty());
    assert!(s.view().unwrap().banner.unwrap().contains("Loading models"));
    s.update(ModelsInput::OptionsLoaded {
        metadata: Default::default(),
        session_id: SID.into(),
        result: catalog(),
    });
    let before = selected_key(&s);
    press(&mut s, PickerKey::Refresh);
    s.update(ModelsInput::OptionsFailed {
        session_id: SID.into(),
        reason: "network".into(),
        unknown_method: false,
    });
    assert_eq!(selected_key(&s), before);
    assert!(!routes(&s).is_empty());
    assert!(s.view().unwrap().banner.unwrap().contains("stale"));
}
#[test]
fn offline_and_unknown_disable_new_changes_without_resending() {
    let mut s = state();
    s.update(ModelsInput::Connection { connected: false });
    let selected = selected_key(&s);
    for key in [
        PickerKey::Enter,
        PickerKey::ToggleFavourite,
        PickerKey::ToggleScope,
        PickerKey::Right,
    ] {
        assert!(press(&mut s, key).is_empty());
    }
    assert_eq!(selected_key(&s), selected);
    assert!(s.view().unwrap().banner.unwrap().contains("Offline"));
    assert!(
        s.update(ModelsInput::Connection { connected: true })
            .is_empty()
    );
    type_filter(&mut s, "quiet");
    let request = drive::one_mutate(&press(&mut s, PickerKey::Enter));
    s.update(ModelsInput::MutationReturned {
        request,
        outcome: MutationOutcome::Unknown,
    });
    s.update(ModelsInput::OpenPicker {
        session_id: Some(SID.into()),
        profile: "example".into(),
    });
    assert!(details(&s).contains("Outcome unknown; reloading"));
    assert!(press(&mut s, PickerKey::Enter).is_empty());
    assert!(
        s.update(ModelsInput::OptionsLoaded {
            metadata: Default::default(),
            session_id: SID.into(),
            result: catalog()
        })
        .is_empty()
    );
    assert!(
        press(&mut s, PickerKey::Enter).is_empty(),
        "effort readback is still pending"
    );
    s.update(ModelsInput::EffortReadFailed {
        session_id: SID.into(),
        reason: "timeout".into(),
        unknown_method: false,
    });
    assert!(details(&s).contains("Outcome unknown; reloading"));
    assert!(press(&mut s, PickerKey::Enter).is_empty());
    assert!(
        press(&mut s, PickerKey::Refresh)
            .iter()
            .any(|effect| matches!(effect, ModelsEffect::ReadEffort { .. }))
    );
    assert!(
        s.update(ModelsInput::EffortRead {
            session_id: SID.into(),
            value: Some("high".into())
        })
        .is_empty()
    );
    assert!(!details(&s).contains("Outcome unknown; reloading"));
    type_filter(&mut s, "quiet");
    assert_eq!(
        drive::mutates(&press(&mut s, PickerKey::Enter)).len(),
        1,
        "an explicit new choice works after readback"
    );
}
#[test]
fn deferred_request_is_marked_pending() {
    let mut s = state();
    type_filter(&mut s, "quiet");
    let request = drive::one_mutate(&press(&mut s, PickerKey::Enter));
    s.update(ModelsInput::MutationReturned {
        request,
        outcome: MutationOutcome::Deferred(json!({"model":"quiet","status":"deferred"})),
    });
    s.update(ModelsInput::OpenPicker {
        session_id: Some(SID.into()),
        profile: "example".into(),
    });
    assert!(details(&s).contains("Switch: pending turn end"));
    s.update(ModelsInput::SessionEvent { session_id: SID.into(), type_name: "session.updated".into(), payload: json!({"operation":"model","model":"quiet","provider":"a","revision":13,"execution_generation":5}) });
    assert!(!details(&s).contains("pending turn end"));
    assert!(
        s.view()
            .unwrap()
            .rows
            .iter()
            .any(|row| row.text.contains('●') && row.text.contains("quiet"))
    );
}

#[test]
fn details_scroll_clamps_to_the_reported_physical_viewport() {
    let mut s = state();
    s.set_details_scroll_limit(Some(3));
    press(&mut s, PickerKey::Details);
    for _ in 0..100 {
        press(&mut s, PickerKey::Down);
    }
    assert_eq!(s.view().unwrap().browse.unwrap().details_scroll, 3);
    press(&mut s, PickerKey::Up);
    assert_eq!(s.view().unwrap().browse.unwrap().details_scroll, 2);
    press(&mut s, PickerKey::End);
    press(&mut s, PickerKey::Up);
    assert_eq!(s.view().unwrap().browse.unwrap().details_scroll, 2);
    s.set_details_scroll_limit(Some(1));
    assert_eq!(s.view().unwrap().browse.unwrap().details_scroll, 1);
}
#[test]
fn large_catalogue_windows_and_counts() {
    let providers:Vec<_>=(0..20).map(|p|json!({"slug":format!("p{p}"),"name":format!("Provider {p}"),"authenticated":true,"models":(0..30).map(|m|format!("model-{m:02}")).collect::<Vec<_>>()})).collect();
    let catalog =
        serde_json::from_value(json!({"provider":"p10","model":"model-15","providers":providers}))
            .unwrap();
    let mut s = open_loaded(catalog, Some("high"), SavedModels::empty());
    assert_eq!(s.view().unwrap().browse.unwrap().counts.models, 600);
    assert_eq!(s.view().unwrap().browse.unwrap().counts.providers, 20);
    for height in [9, 32] {
        s.set_list_height(height);
        press(&mut s, PickerKey::Home);
        assert_eq!(selected_key(&s), Some(provider("p0", false)));
        for _ in 0..100 {
            press(&mut s, PickerKey::PageDown);
        }
        assert_eq!(selected_key(&s), Some(provider("p19", false)));
        for _ in 0..100 {
            press(&mut s, PickerKey::PageUp);
        }
        assert_eq!(selected_key(&s), Some(provider("p0", false)));
        press(&mut s, PickerKey::End);
        assert_eq!(selected_key(&s), Some(provider("p19", false)));
    }
    type_filter(&mut s, "p19 model-29");
    assert_eq!(routes(&s).len(), 1);
}
use crate::catalogue;

mod independent {
    use super::{catalogue, drive};

    use serde_json::{Value, json};
    use talaria_core::models::ListScope;
    use talaria_core::models::{
        ModelsEffect, ModelsInput, ModelsState, PickerKey, RowKey, SavedModels,
    };

    fn fixture() -> hermes_contract::schemas::ModelOptionsResult {
        catalogue::parse(
            json!({"model":"reasoner-large","provider":"example-00","providers":[
                {"slug":"example-00","name":"Example provider 00","authenticated":true,"models":["reasoner-large","chat-wide"],"capabilities":{"reasoner-large":{"fast":true,"reasoning":true},"chat-wide":{"fast":false,"reasoning":false}}},
                {"slug":"example-01","name":"Example provider 01","authenticated":true,"models":["reasoner-large"]},
                {"slug":"example-02","name":"Example provider 02","authenticated":false,"models":["cached-not-selectable"]}
            ]}),
        )
    }
    fn saved() -> SavedModels {
        let mut saved = SavedModels::empty();
        saved.favourites = vec![
            "example-01::reasoner-large".into(),
            "example-00::reasoner-large".into(),
        ];
        saved
    }
    fn open() -> ModelsState {
        drive::open_loaded(fixture(), Some("high"), saved())
    }
    fn route(key: &RowKey) -> (String, String) {
        match key {
            RowKey::Favourite { provider, model }
            | RowKey::Recent { provider, model }
            | RowKey::Model { provider, model } => (provider.clone(), model.clone()),
            RowKey::Provider { provider, .. } | RowKey::NotSetUp { provider } => {
                (provider.clone(), String::new())
            }
        }
    }
    fn routes(state: &ModelsState) -> Vec<(String, String)> {
        state
            .view()
            .unwrap()
            .rows
            .iter()
            .filter(|row| !row.header)
            .filter_map(|row| row.key.as_ref().map(route))
            .collect()
    }

    #[test]
    fn all_lists_starred_routes_in_provider_order_and_setup_last() {
        let mut state = open();
        let current = drive::selected_key(&state).unwrap();
        state.update(ModelsInput::SelectRow(super::provider("example-01", false)));
        state.update(ModelsInput::SelectRow(current));
        let routes = routes(&state);
        assert_eq!(
            routes,
            vec![
                ("example-00".into(), "reasoner-large".into()),
                ("example-00".into(), "chat-wide".into()),
                ("example-01".into(), "reasoner-large".into()),
                ("example-02".into(), String::new())
            ]
        );
        let view = state.view().unwrap();
        assert!(
            view.rows
                .iter()
                .any(|r| r.header && r.text == "Needs setup (1)")
        );
        assert!(
            !view
                .rows
                .iter()
                .any(|r| r.text.contains("cached-not-selectable"))
        );
        assert_eq!(
            route(&drive::selected_key(&state).unwrap()),
            ("example-00".into(), "reasoner-large".into())
        );
        assert_eq!(view.rows.iter().filter(|r| r.text.contains('●')).count(), 1);
        assert_eq!(view.rows.iter().filter(|r| r.text.contains('★')).count(), 2);
        assert_eq!(
            (
                view.browse.unwrap().counts.models,
                view.browse.unwrap().counts.providers
            ),
            (3, 3)
        );
    }

    #[test]
    fn each_scope_keeps_the_filter_and_separates_save_scope() {
        let mut state = open();
        drive::type_filter(&mut state, "reasoner");
        for (key, scope, expected) in [
            (PickerKey::ChipsNext, ListScope::Starred, 2),
            (PickerKey::ChipsNext, ListScope::Configured, 2),
            (PickerKey::ChipsNext, ListScope::SetUp, 0),
            (PickerKey::ChipsPrev, ListScope::Configured, 2),
        ] {
            drive::press(&mut state, key);
            let view = state.view().unwrap();
            assert_eq!(view.browse.unwrap().scope, scope);
            assert_eq!(view.filter, "reasoner");
            assert_eq!(routes(&state).len(), expected);
            assert_eq!(
                view.title, "Switch model · this session",
                "view chips never change the save destination"
            );
        }
        drive::press(&mut state, PickerKey::ToggleScope);
        assert_eq!(
            state.view().unwrap().browse.unwrap().scope,
            ListScope::Configured
        );
    }

    #[test]
    fn search_terms_match_name_slug_and_model_and_keep_headers() {
        let mut state = open();
        drive::type_filter(&mut state, "ExAmPlE 01 ReAsOnEr");
        assert_eq!(
            routes(&state),
            [("example-01".into(), "reasoner-large".into())]
        );
        assert!(state.view().unwrap().rows.iter().any(|r| r.header));
        drive::press(&mut state, PickerKey::ClearFilter);
        drive::type_filter(&mut state, "Example provider 00");
        assert_eq!(
            routes(&state).len(),
            2,
            "provider name retains every child, without a duplicate star"
        );
        let before = route(&drive::selected_key(&state).unwrap());
        drive::press(&mut state, PickerKey::Refresh);
        state.update(ModelsInput::OptionsLoaded {
            metadata: Default::default(),
            session_id: drive::SID.into(),
            result: fixture(),
        });
        assert_eq!(state.view().unwrap().filter, "Example provider 00");
        assert_eq!(route(&drive::selected_key(&state).unwrap()), before);
    }

    #[test]
    fn selection_follows_route_identity_and_current_marker_does_not_follow_selection() {
        let mut state = open();
        drive::press(&mut state, PickerKey::End);
        let selected = drive::selected_key(&state).unwrap();
        assert!(matches!(selected, RowKey::NotSetUp { .. }));
        let current = state
            .view()
            .unwrap()
            .rows
            .iter()
            .find(|r| r.text.contains('●'))
            .and_then(|r| r.key.clone())
            .expect("current route has its own marker");
        drive::type_filter(&mut state, "chat-wide");
        assert_eq!(
            route(&drive::selected_key(&state).unwrap()),
            ("example-00".into(), "chat-wide".into())
        );
        drive::press(&mut state, PickerKey::ClearFilter);
        assert_eq!(
            state
                .view()
                .unwrap()
                .rows
                .iter()
                .filter(|r| r.text.contains('●'))
                .count(),
            1
        );
        assert_eq!(
            route(&current),
            ("example-00".into(), "reasoner-large".into())
        );
        for key in [
            PickerKey::Home,
            PickerKey::Down,
            PickerKey::PageDown,
            PickerKey::End,
            PickerKey::PageUp,
            PickerKey::Up,
        ] {
            drive::press(&mut state, key);
            let view = state.view().unwrap();
            assert!(view.rows[view.selected.unwrap()].key.is_some());
        }
    }

    #[test]
    fn large_catalogue_windows_and_counts() {
        let providers=(0..20).map(|p|json!({"slug":format!("example-{p:02}"),"name":format!("Example provider {p:02}"),"authenticated":true,"models":(0..30).map(|m|format!("model-{m:02}")).collect::<Vec<_>>()})).collect::<Vec<Value>>();
        let catalog = catalogue::parse(
            json!({"provider":"example-00","model":"model-00","providers":providers}),
        );
        for visible in [9, 31] {
            let mut state = drive::open_loaded(catalog.clone(), Some("high"), SavedModels::empty());
            state.set_list_height(visible);
            let view = state.view().unwrap();
            assert_eq!(
                (
                    view.browse.unwrap().counts.models,
                    view.browse.unwrap().counts.providers
                ),
                (600, 20)
            );
            assert_eq!(routes(&state).len(), 30);
            drive::press(&mut state, PickerKey::Home);
            let first = drive::selected_key(&state);
            drive::press(&mut state, PickerKey::PageDown);
            assert_ne!(drive::selected_key(&state), first);
            drive::press(&mut state, PickerKey::End);
            assert_eq!(
                drive::selected_key(&state),
                Some(super::provider("example-19", false))
            );
            drive::press(&mut state, PickerKey::Home);
            assert_eq!(drive::selected_key(&state), first);
        }
    }

    #[test]
    fn badge_priority() {
        for (listed, available, limited, reasoning, expected) in [
            (false, false, true, Some(false), "not listed"),
            (true, false, true, Some(false), "unavailable"),
            (true, true, true, Some(false), "rate-limited"),
            (true, true, false, Some(false), "effort not offered"),
            (true, true, false, Some(true), "current"),
            (true, true, false, None, "current"),
        ] {
            let mut provider = json!({
                "slug": "example-00", "name": "Example provider 00", "authenticated": true,
                "models": if listed { vec!["reasoner-large"] } else { Vec::<&str>::new() },
                "unavailable_models": if available { Vec::<&str>::new() } else { vec!["reasoner-large"] },
            });
            if let Some(reasoning) = reasoning {
                provider["capabilities"] =
                    json!({"reasoner-large": {"fast": false, "reasoning": reasoning}});
            }
            if limited {
                provider["limit"] = json!({"scope": "models", "models": {"reasoner-large": "2026-10-22T18:00:00+00:00"}});
            }
            let options = catalogue::parse(
                json!({"provider": "example-00", "model": "reasoner-large", "providers": [provider]}),
            );
            let mut saved = SavedModels::empty();
            saved.favourites = vec!["example-00::reasoner-large".into()];
            let mut state = drive::open_loaded(options, Some("high"), saved);
            if !listed {
                drive::press(&mut state, PickerKey::ChipsNext);
            }
            let view = state.view().unwrap();
            let row = view
                .rows
                .iter()
                .find(|row| {
                    row.key.as_ref().is_some_and(|key| {
                        route(key) == ("example-00".into(), "reasoner-large".into())
                    })
                })
                .unwrap();
            assert_eq!(row.badges.len(), 1, "only the priority badge is rendered");
            if expected == "rate-limited" {
                assert!(row.badges[0].starts_with(expected), "{:?}", row.badges);
            } else {
                assert_eq!(
                    row.badges,
                    [expected],
                    "listed={listed} available={available} limited={limited} reasoning={reasoning:?}"
                );
            }
        }
    }

    #[test]
    fn details_keep_requested_support_and_applied_distinct() {
        let mut state = open();
        let detail = state.view().unwrap().browse.unwrap().details.join("\n");
        assert!(
            detail.contains("Effort: high requested; Hermes limits it to what this route accepts"),
            "{detail}"
        );
        assert!(!detail.contains("unknown"), "{detail}");
        assert!(!detail.contains("supports high"));
        drive::type_filter(&mut state, "chat-wide");
        let view = state.view().unwrap();
        assert_eq!(
            view.rows[view.selected.unwrap()].badges,
            ["effort not offered"]
        );
        assert!(
            view.browse
                .unwrap()
                .details
                .join("\n")
                .contains("Reasoning effort: not offered")
        );
        drive::press(&mut state, PickerKey::ClearFilter);
        drive::press(&mut state, PickerKey::Home);
        drive::press(&mut state, PickerKey::Down);
        state.update(ModelsInput::EffortReadFailed {
            session_id: drive::SID.into(),
            reason: "unavailable".into(),
            unknown_method: false,
        });
        assert!(
            state
                .view()
                .unwrap()
                .browse
                .unwrap()
                .details
                .join("\n")
                .contains("Effort: could not be read")
        );
    }

    #[test]
    fn details_layer_never_confirms() {
        for key in [
            PickerKey::Enter,
            PickerKey::ToggleFavourite,
            PickerKey::ToggleScope,
            PickerKey::Left,
            PickerKey::Right,
            PickerKey::Char('o'),
            PickerKey::Char('c'),
            PickerKey::Char('1'),
            PickerKey::ChipsNext,
            PickerKey::Refresh,
        ] {
            let mut state = open();
            let before = drive::selected_key(&state);
            drive::press(&mut state, PickerKey::Details);
            assert!(state.view().unwrap().browse.unwrap().details_open);
            let effects = drive::press(&mut state, key);
            assert!(!effects.iter().any(|e| matches!(
                e,
                ModelsEffect::Mutate(_)
                    | ModelsEffect::SetEffort { .. }
                    | ModelsEffect::SaveFile(..)
                    | ModelsEffect::OpenProviders { .. }
            )));
            assert_eq!(drive::selected_key(&state), before);
            assert!(state.view().unwrap().filter.is_empty());
        }
    }

    #[test]
    fn escape_closes_details_then_clears_filter_then_closes_picker() {
        let mut state = open();
        drive::type_filter(&mut state, "reasoner");
        drive::press(&mut state, PickerKey::Details);
        assert!(state.view().unwrap().browse.unwrap().details_open);
        assert!(!drive::has_close(&drive::press(
            &mut state,
            PickerKey::Escape
        )));
        assert!(!state.view().unwrap().browse.unwrap().details_open);
        assert_eq!(state.view().unwrap().filter, "reasoner");
        drive::press(&mut state, PickerKey::Escape);
        assert!(state.view().unwrap().filter.is_empty());
        assert!(drive::has_close(&drive::press(
            &mut state,
            PickerKey::Escape
        )));
    }
}
