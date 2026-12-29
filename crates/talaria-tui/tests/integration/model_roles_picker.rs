//! The provider and model picker of the model roles page, driven by its state.

use std::collections::BTreeMap;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use talaria_core::model_roles::{
    Loaded, ModelRolesState, RolesError, RolesInfo, RolesInput, RolesKey, RouteCatalog,
    RouteProvider,
};
use talaria_tui::keys::KeyMap;
use talaria_tui::model_roles::draw_model_roles;

const SIZES: [(u16, u16); 3] = [(60, 20), (80, 24), (120, 40)];

fn provider(slug: &str, name: &str, models: Vec<String>, authenticated: bool) -> RouteProvider {
    RouteProvider {
        slug: slug.to_owned(),
        name: name.to_owned(),
        models,
        authenticated,
        is_user_defined: false,
        api_url: String::new(),
    }
}

fn catalog() -> RouteCatalog {
    let models = (0..40).map(|index| format!("vendor/model-{index:02}"));
    RouteCatalog {
        providers: vec![
            provider("public", "Public Models", models.collect(), true),
            provider("second", "Second", vec!["gamma".to_owned()], true),
            provider("keyless", "Keyless", Vec::new(), false),
        ],
    }
}

/// The picker of the main model, which is stored but not in the list.
fn open(catalog: Option<RouteCatalog>) -> ModelRolesState {
    let (mut state, _) = ModelRolesState::new("fixture".to_owned());
    state.update(RolesInput::Loaded(Loaded::Info(RolesInfo {
        model: "retired-model-with-a-name-that-is-longer-than-the-list-is-wide".to_owned(),
        provider: "public".to_owned(),
        auto_context_length: 0,
        config_context_length: 0,
        capabilities: serde_json::Map::new(),
    })));
    if let Some(catalog) = catalog {
        state.update(RolesInput::CatalogLoaded(catalog));
    }
    press(&mut state, RolesKey::Enter);
    state
}

fn press(state: &mut ModelRolesState, key: RolesKey) {
    let effects = state.update(RolesInput::Key(key));
    assert_eq!(effects, Vec::new(), "a key of the picker asks for nothing");
}

fn screen(state: &ModelRolesState, (width, height): (u16, u16)) -> Vec<String> {
    let area = Rect::new(0, 0, width, height);
    let mut buffer = Buffer::empty(area);
    draw_model_roles(&state.view(), area, &mut buffer);
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

fn assert_shows(screen: &[String], texts: &[&str]) {
    let all = screen.join("\n");
    for text in texts {
        assert!(all.contains(text), "{text:?} is missing:\n{all}");
    }
    for text in ["this session", "effort", "Tab view", "F2", "Ctrl+U"] {
        assert!(!all.contains(text), "{text:?} is there:\n{all}");
    }
}

#[test]
fn the_picker_has_the_parts_of_the_shared_frame_at_every_size() {
    for size in SIZES {
        let mut state = open(Some(catalog()));
        let first = screen(&state, size);
        assert_shows(
            &first,
            &[
                "Model roles - profile fixture",
                "Choose a provider",
                "> type to filter",
                "Step   [Provider]   Model",
                "3 providers · 1 not set up",
                "> Public Models",
                "The next step lists the models",
                "↑↓ move · Enter choose · Esc close",
                "Type to filter · Ctrl+R refresh",
            ],
        );
        press(&mut state, RolesKey::Enter);
        for _ in 0..20 {
            press(&mut state, RolesKey::Down);
        }
        let second = screen(&state, size);
        assert_shows(
            &second,
            &[
                "Choose a model - Public Models",
                "Step   Provider   [Model]",
                "40 models",
                "> vendor/model-19",
                " of 41 · More",
                "Provider: Public Models",
                "Choosing it changes the form.",
                "↑↓ move · Enter choose · Esc back",
                "Type to filter · Backspace back · Ctrl+R refresh",
            ],
        );
    }
}

#[test]
fn a_provider_that_is_not_set_up_is_marked_and_says_why() {
    for size in [(40, 12), (60, 20), (120, 40)] {
        let mut state = open(Some(catalog()));
        press(&mut state, RolesKey::End);
        let shown = screen(&state, size);
        let row = shown
            .iter()
            .find(|line| line.contains("> Keyless"))
            .unwrap();
        assert!(row.contains("not set up"), "{row}");
        assert_shows(&shown, &["add it under Providers"]);
        press(&mut state, RolesKey::Enter);
        assert_shows(&screen(&state, size), &["Choose a provider"]);
    }
}

#[test]
fn a_stored_model_that_is_not_listed_keeps_its_mark_at_60_columns() {
    let mut state = open(Some(catalog()));
    press(&mut state, RolesKey::Enter);
    for size in SIZES {
        let shown = screen(&state, size);
        let row = shown
            .iter()
            .find(|line| line.contains("> ! retired"))
            .unwrap();
        assert!(row.contains("(not in the model list)"), "{row}");
        assert_shows(&shown, &["Hermes does not list this model"]);
    }
}

#[test]
fn loading_a_refusal_and_no_match_are_said_in_the_frame() {
    for size in SIZES {
        let mut state = open(None);
        assert_shows(
            &screen(&state, size),
            &["loading models...", "(current)", "This route is set now."],
        );
        state.update(RolesInput::CatalogFailed {
            error: RolesError::Refused {
                status: 409,
                detail: Some("profile busy".to_owned()),
            },
        });
        let refused = screen(&state, size).join(" ").replace(['│', '\n'], " ");
        let words = refused.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.contains("Hermes refused the model list"), "{words}");
        assert!(words.contains("Ctrl+R to retry"), "{words}");

        let mut state = open(Some(catalog()));
        for letter in "zzz".chars() {
            press(&mut state, RolesKey::Char(letter));
        }
        assert_shows(
            &screen(&state, size),
            &["> zzz", "No provider matches \"zzz\"."],
        );
    }
}

#[test]
fn the_two_lines_name_the_configured_keys() {
    let (keys, _) = KeyMap::from_entries(&BTreeMap::new());
    assert_eq!(
        keys.route_picker_hints(false),
        [
            "↑↓ move · Enter choose · Esc close",
            "Type to filter · Ctrl+R refresh"
        ]
    );
    let entries = [
        ("route_picker_choose", "ctrl+y"),
        ("route_picker_cancel", "ctrl+g"),
        ("route_picker_down", "ctrl+n"),
    ]
    .map(|(name, key)| (name.to_owned(), vec![key.to_owned()]));
    let (keys, notices) = KeyMap::from_entries(&entries.into());
    assert_eq!(notices, Vec::<String>::new());
    assert_eq!(
        keys.route_picker_hints(true),
        [
            "↑/Ctrl+N move · Ctrl+Y choose · Ctrl+G back",
            "Type to filter · Backspace back · Ctrl+R refresh"
        ]
    );
}
