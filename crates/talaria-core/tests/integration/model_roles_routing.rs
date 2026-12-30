//! What a save of the named routes sends, what it keeps, and what it refuses to send.

use serde_json::{Map, Value, json};
use talaria_core::model_roles::{
    ApplyReply, ApplyStep, DiffLine, Loaded, ModelRolesState, RawRoles, RolesEffect, RolesError,
    RolesInput, RolesKey, RouteCatalog, RouteInFile, RouteList, RouteProvider, RoutingPart,
    RoutingSave, RoutingView, Section, StoredRoute, WayView, review_lines,
};

const PREVIEW: &str = "\u{ab}redacted:zq...11\u{bb}";

fn route(value: &Value) -> StoredRoute {
    StoredRoute(value.as_object().cloned().unwrap())
}

fn view(routes: &[Value], default: &str) -> RoutingView {
    let way = |name: &str| WayView {
        name: name.to_owned(),
        available: true,
        ..WayView::default()
    };
    RoutingView {
        way: "model_map".to_owned(),
        ways: vec![way("default"), way("model_map"), way("profile_routes")],
        named: RouteList {
            routes: routes.iter().map(route).collect(),
            default: default.to_owned(),
        },
        known_profiles: vec!["work".to_owned()],
        ..RoutingView::default()
    }
}

fn routes() -> [Value; 2] {
    [
        json!({"name": "fast", "description": "Quick.", "provider": "alpha", "model": "a-1",
               "api_key": PREVIEW, "base_url": "https://alpha.invalid"}),
        json!({"name": "deep", "description": "Hard.", "provider": "beta", "model": "b-1"}),
    ]
}

fn raw() -> Loaded {
    Loaded::Raw(RawRoles {
        fallback_providers: Vec::new(),
        fallback_model: Vec::new(),
        delegation: Map::new(),
        model_context_length: 0,
        agent_reasoning_effort: Value::Null,
        has_moa_presets: false,
    })
}

fn open(routing: &RoutingView) -> ModelRolesState {
    let (mut state, _) = ModelRolesState::new("fixture".to_owned());
    state.update(RolesInput::Key(RolesKey::Section(Section::Subagents)));
    state.update(RolesInput::Loaded(raw()));
    state.update(RolesInput::Loaded(Loaded::Routing(Box::new(
        routing.clone(),
    ))));
    state
}

fn key(state: &mut ModelRolesState, key: RolesKey) -> Vec<RolesEffect> {
    state.update(RolesInput::Key(key))
}

fn select(state: &mut ModelRolesState, label: &str) {
    key(state, RolesKey::Home);
    for _ in 0..40 {
        let rows = state.view().rows;
        if rows
            .iter()
            .any(|row| row.selected && row.text.contains(label))
        {
            return;
        }
        key(state, RolesKey::Down);
    }
    panic!("no {label} in {:?}", state.view().rows);
}

fn effort(state: &mut ModelRolesState, label: &str) {
    select(state, label);
    key(state, RolesKey::Effort);
    key(state, RolesKey::End);
    key(state, RolesKey::Enter);
}

fn rename(state: &mut ModelRolesState, label: &str, name: &str) {
    select(state, label);
    key(state, RolesKey::Enter);
    key(state, RolesKey::Enter);
    for _ in 0..70 {
        key(state, RolesKey::Backspace);
    }
    for letter in name.chars() {
        key(state, RolesKey::Char(letter));
    }
    key(state, RolesKey::Enter);
}

fn fresh(routing: &RoutingView) -> RolesInput {
    RolesInput::Fresh {
        section: Section::Subagents,
        reads: vec![raw(), Loaded::Routing(Box::new(routing.clone()))],
    }
}

fn read_back(routing: &RoutingView) -> RolesInput {
    RolesInput::ReadBack {
        section: Section::Subagents,
        reads: vec![raw(), Loaded::Routing(Box::new(routing.clone()))],
    }
}

/// Reviews and saves over an unchanged gateway, and returns the list that is sent.
fn sent(state: &mut ModelRolesState, routing: &RoutingView) -> RouteList {
    let effects = key(state, RolesKey::Review);
    assert_eq!(
        effects,
        [RolesEffect::FetchFresh {
            section: Section::Subagents
        }],
        "{:?}",
        state.view().notice
    );
    assert!(state.update(fresh(routing)).is_empty());
    assert_eq!(
        key(state, RolesKey::Enter),
        [RolesEffect::FetchFresh {
            section: Section::Subagents
        }],
        "the list is read once more right before it is replaced"
    );
    match state.update(fresh(routing)).as_slice() {
        [RolesEffect::SaveRouting(save)] => match &**save {
            RoutingSave::Named(list) => list.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?} {:?}", state.view().notice),
    }
}

fn words(lines: &[DiffLine]) -> String {
    let lines: Vec<&str> = lines.iter().map(|line| line.key.as_str()).collect();
    lines.join("\n")
}

fn notice(state: &ModelRolesState) -> String {
    state.view().notice.join("\n")
}

/// Hermes looks for a variable under the name of the route, so a renamed one brings it along.
#[test]
fn a_renamed_route_sends_the_variable_and_not_its_value() {
    let mut routing = view(&routes(), "");
    let references = json!({"api_key": "${FAST_KEY}", "base_url": "${FAST_URL}"});
    routing.file.routes = vec![
        RouteInFile {
            name: Some("fast".to_owned()),
            references: references.as_object().cloned().unwrap(),
            ..RouteInFile::default()
        },
        RouteInFile {
            name: Some("deep".to_owned()),
            ..RouteInFile::default()
        },
    ];
    let mut state = open(&routing);
    rename(&mut state, "fast", "quick");
    let list = sent(&mut state, &routing);
    let first = &list.routes[0].0;
    assert_eq!(first["name"], "quick");
    assert_eq!(first["original_name"], "fast");
    assert_eq!(first["api_key"], "${FAST_KEY}");
    assert_eq!(first["base_url"], "${FAST_URL}");

    let mut state = open(&routing);
    effort(&mut state, "fast");
    let list = sent(&mut state, &routing);
    assert_eq!(list.routes[0].0["api_key"], PREVIEW, "found by its name");
}

#[test]
fn an_untouched_route_goes_back_exactly_as_it_was_read() {
    let odd = json!({"name": " deep ", "description": "Hard.", "provider": "beta",
                     "model": "b-1", "newer": [1, null, {"x": 2.5}], "empty": ""});
    let routing = view(&[routes()[0].clone(), odd.clone()], "deep");
    let mut state = open(&routing);
    effort(&mut state, "fast");
    let list = sent(&mut state, &routing);
    let mut wanted = odd;
    wanted["original_name"] = json!("deep");
    assert_eq!(list.routes[1], route(&wanted));
    assert_eq!(list.default, "deep");
}

/// Hermes keeps one route for each name, the last, so the first would get another one's key.
#[test]
fn two_routes_of_one_name_are_named_before_anything_is_sent() {
    let mut twin = routes()[0].clone();
    twin["description"] = json!("The other one.");
    let routing = view(&[routes()[0].clone(), twin], "");
    let mut state = open(&routing);
    effort(&mut state, "fast");
    assert!(key(&mut state, RolesKey::Review).is_empty());
    assert!(notice(&state).contains("Two routes are called fast"));
    rename(&mut state, "fast", "quick");
    assert!(key(&mut state, RolesKey::Review).is_empty());
    assert!(notice(&state).contains("the key of the last one"));
    select(&mut state, "quick");
    key(&mut state, RolesKey::Remove);
    effort(&mut state, "fast");
    let list = sent(&mut state, &routing);
    assert_eq!(list.routes.len(), 1);
    assert_eq!(list.routes[0].0["description"], "The other one.");
}

#[test]
fn the_review_says_what_hermes_itself_will_drop() {
    let mut routing = view(&routes(), "");
    routing.named.routes[1]
        .0
        .insert("service_tier".to_owned(), json!(true));
    routing.file.strangers = 1;
    routing.file.extra = vec!["note".to_owned()];
    routing.file.routes = vec![
        RouteInFile {
            name: Some("fast".to_owned()),
            has_odd_key: true,
            ..RouteInFile::default()
        },
        RouteInFile {
            name: Some("deep".to_owned()),
            ..RouteInFile::default()
        },
    ];
    let mut state = open(&routing);
    effort(&mut state, "fast");
    let text = words(&review_lines(&state));
    for part in [
        "Hermes does not keep this of fast: its key",
        "Hermes does not keep this of deep: its speed",
        "Hermes drops 1 entry of the list",
        "Hermes drops \"note\" beside the list",
    ] {
        assert!(text.contains(part), "no {part} in {text}");
    }
}

#[test]
fn every_field_that_can_let_a_request_in_stays_with_the_old_provider() {
    let mut full = routes()[0].clone();
    full["key_env"] = json!("ALPHA_KEY");
    full["api_mode"] = json!("chat");
    full["request_overrides"] = json!({"extra": {"x-api-key": "zq"}});
    full["mirror"] = json!("https://alpha.invalid/two");
    full["max_tokens"] = json!(5);
    full["instructions"] = json!("See https://notes.invalid first.");
    let routing = view(&[full], "");
    let mut state = open(&routing);
    let catalog = RouteCatalog {
        providers: vec![RouteProvider {
            slug: "beta".to_owned(),
            name: "Beta".to_owned(),
            models: vec!["b-1".to_owned()],
            authenticated: true,
            is_user_defined: false,
            api_url: String::new(),
        }],
    };
    state.update(RolesInput::CatalogLoaded(catalog));
    select(&mut state, "fast");
    key(&mut state, RolesKey::Enter);
    key(&mut state, RolesKey::Down);
    for _ in 0..3 {
        key(&mut state, RolesKey::Enter);
    }
    let text = words(&review_lines(&state));
    assert!(text.contains("Also not kept"), "{text}");
    let list = sent(&mut state, &routing);
    let mut fields: Vec<&String> = list.routes[0].0.keys().collect();
    fields.sort();
    assert_eq!(
        fields,
        [
            "description",
            "instructions",
            "max_tokens",
            "model",
            "name",
            "original_name",
            "provider"
        ]
    );
}

/// The list calls a provider of the person `mine`, and a route can call it `custom:mine`. A
/// provider that Hermes brings can have the same name, and is another one.
#[test]
fn a_provider_under_its_long_name_is_the_same_one_only_when_the_person_made_it() {
    for (is_own, is_kept) in [(true, true), (false, false)] {
        let mut stored = routes()[0].clone();
        stored["provider"] = json!("custom:mine");
        let routing = view(&[stored], "");
        let mut state = open(&routing);
        state.update(RolesInput::CatalogLoaded(RouteCatalog {
            providers: vec![RouteProvider {
                slug: "mine".to_owned(),
                name: "Mine".to_owned(),
                models: vec!["m-2".to_owned()],
                authenticated: true,
                is_user_defined: is_own,
                api_url: String::new(),
            }],
        }));
        select(&mut state, "fast");
        key(&mut state, RolesKey::Enter);
        key(&mut state, RolesKey::Down);
        key(&mut state, RolesKey::Enter);
        for letter in "mine".chars() {
            key(&mut state, RolesKey::Char(letter));
        }
        key(&mut state, RolesKey::Enter);
        for letter in "m-2".chars() {
            key(&mut state, RolesKey::Char(letter));
        }
        key(&mut state, RolesKey::Enter);
        let list = sent(&mut state, &routing);
        let route = &list.routes[0].0;
        assert_eq!(route["model"], "m-2");
        let provider = if is_own { "custom:mine" } else { "mine" };
        assert_eq!(route["provider"], provider);
        assert_eq!(route.contains_key("api_key"), is_kept);
        assert_eq!(route.contains_key("base_url"), is_kept);
    }
}

#[test]
fn a_change_to_a_route_that_is_gone_is_said_and_dropped() {
    let routing = view(&routes(), "");
    let mut state = open(&routing);
    effort(&mut state, "fast");
    effort(&mut state, "deep");
    key(&mut state, RolesKey::Review);
    let other = view(&routes()[1..], "");
    assert!(state.update(fresh(&other)).is_empty());
    let text = notice(&state);
    assert!(text.contains("Nothing was saved"), "{text}");
    assert!(text.contains("Hermes no longer has fast"), "{text}");
    let list = sent(&mut state, &other);
    assert_eq!(list.routes.len(), 1);
    assert_eq!(list.routes[0].0["reasoning_effort"], "ultra");
}

#[test]
fn an_enter_before_the_first_look_waits_for_it() {
    let routing = view(&routes(), "");
    let mut state = open(&routing);
    effort(&mut state, "fast");
    key(&mut state, RolesKey::Review);
    assert!(key(&mut state, RolesKey::Enter).is_empty());
    let effects = state.update(fresh(&routing));
    assert!(matches!(effects.as_slice(), [RolesEffect::SaveRouting(_)]));
}

#[test]
fn a_refusal_stops_the_rest_and_says_what_was_saved() {
    let mut routing = view(&routes(), "");
    routing.way = "default".to_owned();
    let mut state = open(&routing);
    effort(&mut state, "deep");
    select(&mut state, "Way:");
    key(&mut state, RolesKey::Enter);
    key(&mut state, RolesKey::Down);
    key(&mut state, RolesKey::Enter);
    let list = sent(&mut state, &routing);
    let effects = state.update(RolesInput::Applied {
        step: ApplyStep::Routing(RoutingPart::Named),
        reply: ApplyReply::Saved,
    });
    let [RolesEffect::SaveRouting(save)] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert_eq!(**save, RoutingSave::Way("model_map".to_owned()));
    let effects = state.update(RolesInput::ApplyFailed {
        step: ApplyStep::Routing(RoutingPart::Way),
        error: RolesError::Refused {
            status: 400,
            detail: Some("It can't run here.".to_owned()),
        },
    });
    assert_eq!(
        effects,
        [RolesEffect::ReadBack {
            section: Section::Subagents
        }]
    );
    let mut now = routing.clone();
    now.named = list;
    state.update(read_back(&now));
    let text = notice(&state);
    for part in ["Saved: the named routes.", "It can't run here."] {
        assert!(text.contains(part), "no {part} in {text}");
    }
    let rows = format!("{:?}", state.view().rows);
    assert!(rows.contains("Way: named routes (changed)"), "{rows}");
    assert!(rows.contains("One route for all is in force"), "{rows}");
}

#[test]
fn nobody_knows_which_way_holds_when_no_look_is_answered() {
    let routing = view(&routes(), "");
    let mut state = open(&routing);
    effort(&mut state, "deep");
    sent(&mut state, &routing);
    state.update(RolesInput::ApplyFailed {
        step: ApplyStep::Routing(RoutingPart::Named),
        error: RolesError::OutcomeUnknown,
    });
    assert!(
        !notice(&state).contains("unknown"),
        "nothing is said before Hermes was asked again"
    );
    state.update(RolesInput::ReadBackFailed {
        section: Section::Subagents,
        error: RolesError::Server { status: 502 },
    });
    assert!(notice(&state).contains("it isn't known what it holds now"));
    let first = &state.view().rows[0].text;
    assert!(first.starts_with("It isn't known which way"), "{first}");
}

/// The one route for all is in the configuration, so it can be saved without the ways.
#[test]
fn a_failed_look_at_the_ways_stops_only_what_needs_them() {
    let routing = view(&routes(), "");
    let without = || vec![raw(), Loaded::NoRouting(RolesError::Server { status: 502 })];
    let section = Section::Subagents;
    let mut state = open(&routing);
    effort(&mut state, "deep");
    key(&mut state, RolesKey::Review);
    let reads = without();
    state.update(RolesInput::Fresh { section, reads });
    assert!(state.view().modal.is_none());
    assert!(
        notice(&state).contains("could not check"),
        "{}",
        notice(&state)
    );

    let mut state = open(&routing);
    effort(&mut state, "Effort:");
    key(&mut state, RolesKey::Review);
    let reads = without();
    state.update(RolesInput::Fresh { section, reads });
    assert!(state.view().modal.is_some());
    assert!(
        state.view().rows[0]
            .text
            .starts_with("It isn't known which way")
    );
}

#[test]
fn a_change_that_never_left_is_not_looked_up() {
    let routing = view(&routes(), "");
    let mut state = open(&routing);
    effort(&mut state, "deep");
    sent(&mut state, &routing);
    let effects = state.update(RolesInput::ApplyFailed {
        step: ApplyStep::Routing(RoutingPart::Named),
        error: RolesError::NotSent {
            reason: "no gateway".to_owned(),
        },
    });
    assert!(effects.is_empty());
    assert!(notice(&state).contains("The change was not sent: no gateway."));
}

#[test]
fn what_hermes_did_not_keep_is_named_after_the_save() {
    let mut full = routes()[1].clone();
    full["newer"] = json!(1);
    let routing = view(&[full], "");
    let mut state = open(&routing);
    effort(&mut state, "deep");
    let mut now = routing.clone();
    now.named = sent(&mut state, &routing);
    now.named.routes[0].0.remove("newer");
    now.named.routes[0].0.remove("original_name");
    state.update(RolesInput::Applied {
        step: ApplyStep::Routing(RoutingPart::Named),
        reply: ApplyReply::Saved,
    });
    state.update(read_back(&now));
    let text = notice(&state);
    assert!(
        text.contains("Hermes did not keep \"newer\" of deep."),
        "{text}"
    );
}

#[test]
fn the_first_line_waits_until_the_ways_are_known() {
    let (mut state, _) = ModelRolesState::new("fixture".to_owned());
    state.update(RolesInput::Key(RolesKey::Section(Section::Subagents)));
    state.update(RolesInput::Loaded(raw()));
    assert!(state.view().rows[0].text.starts_with("Checking which way"));
}

#[test]
fn the_cursor_stays_on_its_row_when_an_answer_brings_more_rows() {
    let open = || {
        let (mut state, _) = ModelRolesState::new("fixture".to_owned());
        key(&mut state, RolesKey::Section(Section::Subagents));
        state.update(RolesInput::Loaded(raw()));
        state
    };
    let (mut state, mut moved) = (open(), open());
    let selected = |state: &ModelRolesState| {
        let rows = state.view().rows;
        rows.into_iter().find(|row| row.selected).unwrap().text
    };
    assert!(selected(&state).starts_with("Route:"));
    let ways = || RolesInput::Loaded(Loaded::Routing(Box::new(view(&routes(), ""))));
    state.update(ways());
    assert!(selected(&state).starts_with("Way:"), "nobody moved it");
    key(&mut moved, RolesKey::Down);
    moved.update(ways());
    assert!(selected(&moved).starts_with("Effort:"));
}

#[test]
fn the_keys_of_the_one_route_work_at_once_while_it_is_in_force() {
    let open = || {
        let (mut state, _) = ModelRolesState::new("fixture".to_owned());
        key(&mut state, RolesKey::Section(Section::Subagents));
        let one = RoutingView {
            way: "default".to_owned(),
            ..view(&[], "")
        };
        state.update(RolesInput::Loaded(Loaded::Routing(Box::new(one))));
        state.update(RolesInput::Loaded(raw()));
        state
    };
    let selected = |state: &ModelRolesState| {
        let rows = state.view().rows;
        rows.into_iter().find(|row| row.selected).unwrap().text
    };
    let mut state = open();
    assert!(selected(&state).starts_with("Route:"));
    key(&mut state, RolesKey::Effort);
    assert!(matches!(
        state.view().modal,
        Some(talaria_core::model_roles::ModalView::Choice { .. })
    ));
    let mut moved = open();
    key(&mut moved, RolesKey::Up);
    assert!(selected(&moved).starts_with("Way:"));
    moved.update(RolesInput::Loaded(raw()));
    assert!(
        selected(&moved).starts_with("Way:"),
        "it stays where the person went"
    );
}

#[test]
fn no_value_of_a_route_is_printed() {
    let secret = "zq-4711";
    let mut routing = view(&routes(), "");
    routing.named.routes[0]
        .0
        .insert("api_key".to_owned(), json!(secret));
    let patch = json!({"delegation": {"api_key": secret, "provider": "p"}});
    let printed = format!(
        "{routing:?} {:?} {:?}",
        RoutingSave::Named(routing.named.clone()),
        RolesEffect::PutConfig {
            step: ApplyStep::Subagents,
            patch
        }
    );
    assert!(!printed.contains("4711"), "{printed}");
    assert!(printed.contains("api_key"));
}
