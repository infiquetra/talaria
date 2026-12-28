//! The slash list in two more places: skills for a word inside a prompt, and the settings of
//! `/config` below the commands.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::json;
use talaria_core::commands::{
    CatalogResult, CatalogStatus, CommandCatalog, LocalCommandTable, PaletteContext, PaletteEffect,
    PaletteInput, PaletteState, RowKind, palette_update as update,
};
use talaria_core::settings::{ConfigSchemaView, FieldKind, FieldView, SettingsIndex};

struct World {
    catalog: Option<CommandCatalog>,
    status: CatalogStatus,
    local: LocalCommandTable,
    refused: BTreeSet<String>,
}

impl World {
    fn new() -> Self {
        let catalog: CatalogResult = serde_json::from_value(json!({
            "pairs": [
                ["/revoke", "Take a key back"],
                ["/review-code", "Reviews code"],
                ["/review", "Reviews a change"],
                ["/code-review", "Another review"],
                ["/prev", "Goes back"],
                ["/gif-search", "Finds pictures"]
            ],
            "categories": [{"name": "Info", "pairs": [["/revoke", "Take a key back"]]}],
            "commands": {"/revoke": {"slash_exec": true}},
            "skills": {
                "/review-code": {"usage": 5, "origin": "local"},
                "/review": {"usage": 0, "origin": "bundled"},
                "/code-review": {"usage": 0, "origin": "local"},
                "/prev": {"usage": 9, "origin": "local"},
                "/gif-search": {"usage": 0, "origin": "hub"}
            }
        }))
        .expect("catalogue");
        Self {
            catalog: Some(CommandCatalog::from_result(&catalog)),
            status: CatalogStatus::Ready,
            local: LocalCommandTable::builtin(),
            refused: BTreeSet::new(),
        }
    }

    fn apply(&self, state: &mut PaletteState, input: PaletteInput) -> Vec<PaletteEffect> {
        let ctx = PaletteContext {
            catalog: self.catalog.as_ref(),
            catalog_status: &self.status,
            local: &self.local,
            refused: &self.refused,
        };
        update(state, input, &ctx)
    }

    /// Type `text` one character at a time, and return every effect but a redraw.
    fn type_text(&self, state: &mut PaletteState, text: &str) -> Vec<PaletteEffect> {
        let mut effects = Vec::new();
        for ch in text.chars() {
            let text = format!("{}{ch}", state.draft);
            effects.extend(self.apply(state, typed(&text)));
        }
        effects.retain(|effect| *effect != PaletteEffect::Redraw);
        effects
    }
}

fn typed(text: &str) -> PaletteInput {
    PaletteInput::Typed {
        text: text.into(),
        caret: text.len(),
    }
}

fn changed(text: &str) -> PaletteInput {
    PaletteInput::DraftChanged {
        text: text.into(),
        caret: text.len(),
    }
}

fn names(state: &PaletteState, kind: RowKind) -> Vec<&str> {
    state
        .rows
        .iter()
        .filter(|row| row.kind == kind)
        .map(|row| row.name.as_str())
        .collect()
}

#[test]
fn a_word_in_a_prompt_lists_the_matching_skills_and_asks_hermes_nothing() {
    let world = World::new();
    let mut state = PaletteState::closed();
    let effects = world.type_text(&mut state, "look at this with /rev");
    assert_eq!(effects, []);
    assert!(state.in_prompt());
    // Exact, then prefix, then substring; use decides inside a tier. No command is in it.
    assert_eq!(
        names(&state, RowKind::Command),
        ["/review-code", "/review", "/code-review", "/prev"]
    );
    assert_eq!(state.total, 5);
    assert_eq!(state.selected, 0);
    let _ = world.type_text(&mut state, "iew");
    assert_eq!(names(&state, RowKind::Command)[0], "/review");
    let _ = world.type_text(&mut state, " now");
    assert!(!state.open);
}

#[test]
fn nothing_opens_without_a_match_or_without_typing() {
    let world = World::new();
    let mut state = PaletteState::closed();
    let _ = world.type_text(&mut state, "in /usr/bin and `cd /rev` 1/2 /zzz");
    assert!(!state.open);
    // A paste, a prompt from the history, and a caret that moves.
    let text = "look at /rev";
    let _ = world.apply(&mut state, changed(text));
    assert!(!state.open, "a paste");
    let _ = world.apply(&mut state, PaletteInput::Recalled { text: text.into() });
    assert!(!state.open, "a recalled prompt");
    let _ = world.apply(&mut state, typed(text));
    assert!(!state.open, "the same text");
    let _ = world.apply(
        &mut state,
        PaletteInput::Typed {
            text: "a\nb /rev".into(),
            caret: 8,
        },
    );
    assert!(!state.open, "lines that came at once");
    let _ = world.type_text(&mut state, "i");
    assert!(state.in_prompt(), "typing goes on in the word");
}

#[test]
fn a_draft_that_starts_with_a_command_belongs_to_the_command() {
    let world = World::new();
    let mut state = PaletteState::closed();
    let _ = world.type_text(&mut state, "/btw look\nat /rev");
    assert!(!state.open);
}

#[test]
fn a_path_opens_at_its_first_letter_and_closes_again() {
    let world = World::new();
    let mut state = PaletteState::closed();
    let _ = world.type_text(&mut state, "in /r");
    assert!(state.in_prompt());
    let _ = world.type_text(&mut state, "oot");
    assert!(!state.open);
}

#[test]
fn tab_puts_the_chosen_name_in_the_place_of_the_word() {
    let world = World::new();
    let mut state = PaletteState::closed();
    let _ = world.type_text(&mut state, "看 with /rev");
    let _ = world.apply(&mut state, PaletteInput::Next);
    let effects = world.apply(&mut state, PaletteInput::Accept);
    assert_eq!(
        effects,
        [PaletteEffect::PutSkill {
            range: 9..13,
            name: "/review".into(),
            text: "/review ".into(),
        }]
    );
    assert!(!state.open);
    // Text behind the word needs no further space.
    let _ = world.apply(
        &mut state,
        PaletteInput::Typed {
            text: "a /re, b".into(),
            caret: 5,
        },
    );
    let effects = world.apply(&mut state, PaletteInput::Accept);
    assert!(
        matches!(&effects[..], [PaletteEffect::PutSkill { range, text, .. }]
        if *range == (2..5) && text == "/review-code")
    );
}

#[test]
fn enter_takes_nothing_from_the_list_also_after_a_choice() {
    let world = World::new();
    let mut state = PaletteState::closed();
    let _ = world.type_text(&mut state, "with /rev");
    assert_eq!(world.apply(&mut state, PaletteInput::Enter), []);
    let _ = world.apply(&mut state, PaletteInput::Next);
    assert_eq!(world.apply(&mut state, PaletteInput::Enter), []);
}

#[test]
fn a_closed_list_stays_closed_for_its_word() {
    let world = World::new();
    let mut state = PaletteState::closed();
    let _ = world.type_text(&mut state, "with /re");
    assert_eq!(
        world.apply(&mut state, PaletteInput::Escape),
        [PaletteEffect::Redraw],
        "the text stays"
    );
    assert!(!state.open);
    let _ = world.type_text(&mut state, "v");
    assert!(!state.open, "the same word");
    let _ = world.type_text(&mut state, " and /re");
    assert!(state.in_prompt(), "the next word");
}

#[test]
fn the_list_at_the_start_of_the_line_is_unchanged() {
    let world = World::new();
    let mut state = PaletteState::closed();
    let _ = world.type_text(&mut state, "/rev");
    assert!(state.open && !state.in_prompt());
    assert!(names(&state, RowKind::Command).contains(&"/revoke"));
}

fn field(key: &str, description: &str) -> FieldView {
    FieldView {
        key: key.into(),
        kind: FieldKind::String,
        description: description.into(),
        category: key.split('.').next().unwrap_or_default().into(),
        options: None,
        searchable: false,
        clearable: false,
    }
}

fn index() -> Arc<SettingsIndex> {
    Arc::new(SettingsIndex::new(ConfigSchemaView {
        fields: vec![
            field("display.skin", "The theme of the command line"),
            field("display.bell_on_complete", "Ring when a reply is done"),
            field("dashboard.theme", "dashboard.theme"),
            field("display.themes_folder", "Where they are"),
            field("tts.sounds", "Doorbell sounds"),
            field("ui.x", "Nothing"),
        ],
        category_order: vec!["display".into(), "dashboard".into()],
    }))
}

#[test]
fn a_search_shows_settings_below_the_commands_and_asks_for_them_once() {
    let world = World::new();
    let mut state = PaletteState::closed();
    let effects = world.type_text(&mut state, "/theme");
    let asked = |effects: &[PaletteEffect]| {
        effects
            .iter()
            .filter(|effect| **effect == PaletteEffect::ReadSettings)
            .count()
    };
    assert_eq!(asked(&effects), 1);
    let before = state.clone();
    let _ = world.apply(&mut state, PaletteInput::Settings(Some(index())));
    assert_eq!(names(&state, RowKind::Command)[0], "/theme");
    assert_eq!(
        state.selected, before.selected,
        "the first result is the same"
    );
    assert_eq!(
        names(&state, RowKind::Setting),
        ["dashboard.theme", "display.themes_folder", "display.skin"],
        "a whole word of the key, the start of one, then the description"
    );
    let heading = state
        .rows
        .iter()
        .position(|row| row.kind == RowKind::Header)
        .expect("a heading");
    assert!(state.rows[heading].name.contains("Hermes settings"));
    assert!(
        state.rows[..heading]
            .iter()
            .all(|row| row.kind == RowKind::Command)
    );
    let row = &state.rows[heading + 1];
    assert_eq!(
        row.description, "",
        "a key is not repeated as its description"
    );
    let _ = world.apply(&mut state, changed(""));
    assert_eq!(asked(&world.type_text(&mut state, "/bell")), 0);
    assert_eq!(
        names(&state, RowKind::Setting),
        ["display.bell_on_complete", "tts.sounds"]
    );
}

#[test]
fn a_setting_opens_only_after_the_person_went_to_it() {
    let world = World::new();
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, PaletteInput::Settings(Some(index())));
    let _ = world.type_text(&mut state, "/theme");
    assert!(
        world
            .apply(&mut state, PaletteInput::Enter)
            .contains(&PaletteEffect::Run {
                line: "/theme".into()
            })
    );
    // No command matches: Enter still sends the line as typed.
    let _ = world.apply(&mut state, changed(""));
    let _ = world.type_text(&mut state, "/doorbell");
    assert!(names(&state, RowKind::Command).is_empty());
    assert!(
        world
            .apply(&mut state, PaletteInput::Enter)
            .contains(&PaletteEffect::Run {
                line: "/doorbell".into()
            })
    );
    let _ = world.apply(&mut state, PaletteInput::Next);
    assert_eq!(
        world.apply(&mut state, PaletteInput::Accept),
        [PaletteEffect::ReplaceDraft {
            text: "/config tts.sounds".into()
        }]
    );
    let _ = world.apply(&mut state, PaletteInput::Next);
    assert_eq!(
        world.apply(&mut state, PaletteInput::Enter),
        [PaletteEffect::OpenSetting {
            key: "tts.sounds".into()
        }]
    );
}

#[test]
fn a_short_search_finds_only_a_whole_part_of_a_key() {
    let index = index();
    let keys = |query: &str| -> Vec<String> {
        index
            .search(query)
            .iter()
            .map(|setting| setting.key.clone())
            .collect()
    };
    assert_eq!(keys("u"), Vec::<String>::new());
    assert_eq!(keys("ui"), ["ui.x"]);
    assert_eq!(keys("re"), Vec::<String>::new());
    assert_eq!(keys("Display.Skin"), ["display.skin"]);
}

#[test]
fn settings_that_cannot_be_read_leave_the_commands_as_they_are() {
    let world = World::new();
    let mut state = PaletteState::closed();
    let _ = world.type_text(&mut state, "/theme");
    let before = state.rows.clone();
    let _ = world.apply(&mut state, PaletteInput::Settings(None));
    assert_eq!(state.rows, before);
    let _ = world.apply(&mut state, changed(""));
    // The next search asks again, and with no command to show the list says what is missing.
    let effects = world.type_text(&mut state, "/doorbell");
    assert!(effects.contains(&PaletteEffect::ReadSettings));
    let _ = world.apply(&mut state, PaletteInput::Settings(None));
    let last = state.rows.last().expect("a row");
    assert_eq!(last.kind, RowKind::Status);
    assert!(last.name.contains("settings are missing"), "{}", last.name);
}
