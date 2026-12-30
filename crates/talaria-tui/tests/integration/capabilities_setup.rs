//! How the providers and keys of a toolset look in a narrow and in a wide window.

use ratatui::{buffer::Buffer, layout::Rect};
use serde_json::{Value, json};
use talaria_core::capabilities::*;
use talaria_tui::capabilities::{draw_capabilities_with_secret, route_capabilities};
use talaria_tui::keys::{Key, KeyCode, KeyKind, KeyMap};
use talaria_tui::theme::surfaces::ViewStyles;

fn provider(at: usize) -> Value {
    json!({"name":format!("Provider number {at}"),"badge":"paid","tag":"Billed by the month.",
        "status":if at == 2 { "ready" } else { "needs_keys" },"is_active":at == 2,
        "web_backend":format!("p{at}"),"capabilities":["search","extract"],
        "env_vars":[{"key":format!("P{at}_API_KEY"),"is_set":at == 2}]})
}
fn state() -> CapabilitiesState {
    let mut state = CapabilitiesState::new("work".into(), None, CapTab::Toolsets);
    state.update(CapInput::Open(CapTab::Toolsets), 0);
    let rows = CapData::from_json(
        CapTab::Toolsets,
        &json!([{"name":"web","label":"Web Search","description":"Search the web",
            "enabled":true,"configured":true,"tools":["web_search","web_extract"]}]),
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
    state.update(CapInput::Key(KeyAction::Enter), 0);
    let providers: Vec<_> = (0..16).map(provider).collect();
    let setup = ToolsetSetup::from_json(&json!({"name":"web","has_category":true,
        "active_provider":"Provider number 2","providers":providers,
        "active_search_backend":"p2","active_extract_backend":"p2"}))
    .unwrap();
    state.update(
        CapInput::SetupLoaded {
            generation: 1,
            result: Ok(setup),
        },
        0,
    );
    state
}
fn press(state: &mut CapabilitiesState, key: KeyAction) {
    state.update(CapInput::Key(key), 0);
}
fn screen(state: &CapabilitiesState, typed: &str, width: u16, height: u16) -> Vec<String> {
    let area = Rect::new(0, 0, width, height);
    let mut buffer = Buffer::empty(area);
    draw_capabilities_with_secret(
        &state.view(),
        typed,
        area,
        &mut buffer,
        &ViewStyles::default(),
    );
    (0..height)
        .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
        .collect()
}

#[test]
fn every_provider_can_be_reached_at_every_size() {
    for (width, height) in [(40, 10), (60, 20), (120, 40)] {
        let mut state = state();
        press(&mut state, KeyAction::Home);
        for at in 0..16 {
            let rows = screen(&state, "", width, height);
            let chosen = rows
                .iter()
                .find(|row| row.starts_with(" > "))
                .unwrap_or_else(|| panic!("a selected row at {width}x{height}: {rows:#?}"));
            assert!(
                chosen.contains(&format!("Provider number {at} ")),
                "{chosen}"
            );
            press(&mut state, KeyAction::Down);
        }
    }
}

#[test]
fn a_row_says_its_state_and_which_one_is_in_use() {
    for width in [60, 120] {
        let rows = screen(&state(), "", width, 30);
        // The lines above the list name the provider in use too.
        let row = |name: &str| rows.iter().rfind(|row| row.contains(name)).unwrap();
        assert!(row("number 1 ").contains("key missing"));
        assert!(row("number 2 ").contains("ready"));
        assert!(row("number 2 ").contains("in use"));
        assert!(row("number 1 ").contains("search, read pages"));
        assert!(
            rows.iter()
                .any(|row| row.contains("In use for search: Provider number 2"))
        );
    }
}

#[test]
fn a_long_name_does_not_hide_that_it_is_in_use() {
    let name = "A provider with a very long name (over the account of another service)";
    let setup = json!({"name":"web","has_category":true,"active_provider":name,"providers":[
        {"name":name,"status":"needs_setup","is_active":true,"web_backend":"long",
         "capabilities":["search"]}],
        "active_search_backend":"long","active_extract_backend":"long"});
    let mut state = state();
    state.update(
        CapInput::SetupLoaded {
            generation: 1,
            result: Ok(ToolsetSetup::from_json(&setup).unwrap()),
        },
        0,
    );
    for width in [60, 120] {
        let rows = screen(&state, "", width, 24);
        let row = rows.iter().find(|row| row.starts_with(" > ")).unwrap();
        assert!(
            row.contains("A provider") && row.contains("in use"),
            "{row}"
        );
    }
}

/// The names that Hermes gives them, in a window that is not wide.
#[test]
fn names_are_whole_and_columns_stand_in_line_at_84() {
    let names = [
        "Firecrawl Self-Hosted",
        "Brave Search (Free)",
        "OpenAI Native Web Search (Codex Responses)",
        "Perplexity",
        "xAI Web Search (Grok)",
    ];
    let rows: Vec<_> = names
        .iter()
        .map(|name| {
            json!({"name":name,"status":"needs_keys","badge":"free",
                "is_active":*name == "Perplexity","web_backend":name,
                "capabilities":["search","extract"]})
        })
        .collect();
    let setup = json!({"name":"web","has_category":true,"active_provider":"Perplexity",
        "providers":rows,"active_search_backend":"Brave Search (Free)",
        "active_extract_backend":"Perplexity"});
    let mut state = state();
    state.update(
        CapInput::SetupLoaded {
            generation: 1,
            result: Ok(ToolsetSetup::from_json(&setup).unwrap()),
        },
        0,
    );
    let rows = screen(&state, "", 84, 24);
    let row = |name: &str| {
        rows.iter()
            .rfind(|row| row.contains(name))
            .unwrap()
            .trim_end()
    };
    for name in names {
        assert!(!row(name).contains("\u{2026}"), "{}", row(name));
        assert!(row(name).contains("key missing"), "{}", row(name));
    }
    assert!(row("Perplexity").contains("in use for reading pages"));
    let state_at = |name: &str| row(name).find("key missing");
    assert_eq!(state_at(names[0]), state_at(names[1]));
    assert_eq!(state_at(names[0]), state_at(names[4]));
}

#[test]
fn a_wide_window_shows_a_long_name_whole() {
    let name = "OpenAI Native Web Search (Codex Responses)";
    let setup = json!({"name":"web","has_category":true,"active_provider":name,"providers":[
        {"name":name,"status":"needs_auth","badge":"paid","is_active":true,"web_backend":"long",
         "capabilities":["search"]},
        {"name":"Short","status":"needs_setup","badge":"free","capabilities":["search","extract"]}],
        "active_search_backend":"long"});
    let mut state = state();
    state.update(
        CapInput::SetupLoaded {
            generation: 1,
            result: Ok(ToolsetSetup::from_json(&setup).unwrap()),
        },
        0,
    );
    let rows = screen(&state, "", 120, 24);
    let row = |start: &str| rows.iter().find(|row| row.starts_with(start)).unwrap();
    for part in [name, "sign-in missing", "search", "in use", "paid"] {
        assert!(row(" > ").contains(part), "{part}: {}", row(" > "));
    }
    // The columns stand below each other.
    let column = |row: &str, word: &str| row[..row.find(word).unwrap()].chars().count();
    assert_eq!(
        column(row(" > "), "sign-in missing"),
        column(row("   Short"), "needs an install")
    );
}

#[test]
fn costs_stand_above_the_choice_also_in_a_small_window() {
    for (width, height) in [(60, 18), (120, 30)] {
        let mut state = state();
        press(&mut state, KeyAction::Enter);
        let rows = screen(&state, "", width, height);
        let at = |text: &str| {
            rows.iter()
                .position(|row| row.contains(text))
                .unwrap_or_else(|| panic!("{text} in {rows:#?}"))
        };
        assert!(at("paid · Billed by the month.") < at("> Use it for search and reading pages"));
        assert!(at("P2_API_KEY: set") < at("Enter another P2_API_KEY"));
    }
}

#[test]
fn the_field_shows_what_it_is_given_and_its_keys_are_no_input() {
    let mut state = state();
    press(&mut state, KeyAction::Enter);
    press(&mut state, KeyAction::End);
    press(&mut state, KeyAction::Enter);
    let view = state.view();
    let rows = screen(&state, "••••", 60, 24);
    assert!(rows.iter().any(|row| row.contains("P2_API_KEY: ••••▏")));
    let long = format!("http://{}.example", "a".repeat(200));
    assert!(
        screen(&state, &long, 60, 24)
            .iter()
            .any(|row| row.contains("aaa.example▏"))
    );
    let map = KeyMap::defaults();
    let key = |code| Key {
        code,
        mods: Default::default(),
        kind: KeyKind::Press,
    };
    for code in [KeyCode::Char('t'), KeyCode::Backspace, KeyCode::Enter] {
        assert_eq!(route_capabilities(&view, &map, &key(code)), None);
    }
    assert_eq!(
        route_capabilities(&view, &map, &key(KeyCode::Esc)),
        Some(CapInput::Key(KeyAction::Cancel))
    );
}
