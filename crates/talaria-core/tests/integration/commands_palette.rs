//! Palette keystrokes. Issue #223.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use talaria_core::commands::local::builtin;
use talaria_core::commands::{
    CatalogResult, CatalogStatus, CommandCatalog, CommandSource, CompleteResult, LocalCommandTable,
    PaletteContext, PaletteEffect, PaletteInput, PaletteStage, PaletteState, RowKind,
    palette_update as update, state::CommandUsage,
};

fn decode_catalog(value: Value) -> CommandCatalog {
    let result: CatalogResult = serde_json::from_value(value).expect("catalogue");
    CommandCatalog::from_result(&result)
}

fn complete(value: Value) -> CompleteResult {
    serde_json::from_value(value).expect("completion")
}

struct World {
    catalog: Option<CommandCatalog>,
    status: CatalogStatus,
    local: LocalCommandTable,
    refused: BTreeSet<String>,
}

impl World {
    fn bare() -> Self {
        Self {
            catalog: None,
            status: CatalogStatus::NotLoaded,
            local: LocalCommandTable::builtin(),
            refused: BTreeSet::new(),
        }
    }

    fn ready(catalog: CommandCatalog) -> Self {
        Self {
            catalog: Some(catalog),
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
}

fn draft(text: &str, caret: usize) -> PaletteInput {
    PaletteInput::DraftChanged {
        text: text.into(),
        caret,
    }
}

fn search_catalog() -> CommandCatalog {
    decode_catalog(json!({
        "pairs": [
            ["/plan-fast", "A faster plan (usage: /plan-fast <task>)"],
            ["/plan", "Plan a task (usage: /plan <task>)"],
            ["/version", "Show the Hermes version"],
            ["/personality", "Pick a personality (usage: /personality <name>)"],
            ["/fixture-user-1", "Fixture user command 1"],
            ["/fixture-skill-1", "Fixture skill 1"]
        ],
        "categories": [
            {"name": "Info", "pairs": [
                ["/plan-fast", "A faster plan (usage: /plan-fast <task>)"],
                ["/plan", "Plan a task (usage: /plan <task>)"],
                ["/version", "Show the Hermes version"],
                ["/personality", "Pick a personality (usage: /personality <name>)"]
            ]},
            {"name": "User commands", "pairs": [["/fixture-user-1", "Fixture user command 1"]]},
            {"name": "Exit", "pairs": [["/quit", "Leave (usage: /quit)"]]}
        ],
        "commands": {
            "/plan-fast": {"argument_mode": "text"},
            "/plan": {"argument_mode": "text"},
            "/version": {},
            "/personality": {"argument_mode": "options"}
        },
        "skills": {
            "/fixture-skill-1": {"usage": 2, "origin": "local"},
            "/fixture-skill-2": {"usage": 0, "origin": "bundled"},
            "/fixture-skill-3": {"usage": 4, "origin": "hub"}
        }
    }))
}

fn names(state: &PaletteState) -> Vec<String> {
    state
        .rows
        .iter()
        .filter(|row| row.kind == RowKind::Command)
        .map(|row| row.name.clone())
        .collect()
}

#[test]
fn completion_filters_unrelated_results_and_deduplicates_resolved_aliases() {
    let world = World::ready(decode_catalog(json!({
        "pairs": [["/journey", "Journey"], ["/save", "Save"]],
        "canon": {"trip": "/journey", "jaunt": "/journey"}
    })));
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/j", 2));
    let request_id = state.request_id;
    let _ = world.apply(
        &mut state,
        PaletteInput::CompletionArrived {
            request_id,
            result: complete(json!({"items": [
            {"text": "journey"}, {"text": "jaunt"}, {"text": "journey"}, {"text": "save"}
        ], "replace_from": 1})),
        },
    );
    assert_eq!(names(&state), ["/journey"]);
}

#[test]
fn page_and_end_navigation_moves_between_selectable_rows() {
    let world = World::bare();
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/", 1));
    let first = state.selected;
    let _ = world.apply(&mut state, PaletteInput::PageDown(3));
    assert!(state.selected > first);
    let _ = world.apply(&mut state, PaletteInput::PageUp(3));
    assert_eq!(state.selected, first);
    let _ = world.apply(&mut state, PaletteInput::End);
    assert_eq!(
        state.selected,
        state
            .rows
            .iter()
            .rposition(|row| row.kind == RowKind::Command)
            .unwrap()
    );
    let _ = world.apply(&mut state, PaletteInput::Home);
    assert_eq!(state.selected, first);
}

#[test]
fn collision_warning_stays_out_of_the_palette() {
    let world = World::ready(decode_catalog(json!({
        "pairs": [["/plan", "Plan"]],
        "warning": "slash command /plan unavailable — name taken by built-in; use /skill plan"
    })));
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/", 1));
    assert!(state.footer.is_none());
    let _ = world.apply(&mut state, draft("/plan", 5));
    assert!(state.footer.is_none());
}

#[test]
fn discovery_warning_stays_in_the_palette() {
    let world = World::ready(decode_catalog(json!({
        "pairs": [["/plan", "Plan"]],
        "warning": "quick_commands discovery unavailable: fixture error"
    })));
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/", 1));
    assert_eq!(
        state.footer.as_deref(),
        Some("Hermes: quick_commands discovery unavailable: fixture error")
    );
}

#[test]
fn opens_only_for_slash_shape() {
    let world = World::bare();
    let mut state = PaletteState::closed();
    let open_cases = [("/", 1, false), ("/he", 3, false), ("/he x", 5, true)];
    for (text, caret, argument) in open_cases {
        let _ = world.apply(&mut state, draft(text, caret));
        assert!(state.open, "{text}");
        assert_eq!(
            matches!(state.stage, PaletteStage::Argument { .. }),
            argument,
            "{text}"
        );
    }
    for (text, caret) in [
        ("hello /x", 9),
        ("/usr/x", 6),
        ("/goal a\nb", 8),
        ("/ ", 2),
        ("/ words", 7),
    ] {
        let _ = world.apply(&mut state, draft(text, caret));
        assert!(!state.open, "{text}");
    }
    let at_mention = "/plan fix @src";
    let _ = world.apply(&mut state, draft(at_mention, at_mention.len()));
    assert!(!state.open);
    let after_fix = "/plan fix".len();
    let _ = world.apply(&mut state, draft(at_mention, after_fix));
    assert!(state.open);
    assert!(matches!(state.stage, PaletteStage::Argument { .. }));
}

#[test]
fn slash_palette_yields_to_argument_mentions_only_for_eligible_commands() {
    use talaria_core::attachments::MentionState;

    let world = World::bare();
    let mut palette = PaletteState::closed();
    let mut mention = MentionState::new();
    for (text, palette_open, mention_open) in [
        ("/skill ", true, false),
        ("/skill @", false, true),
        ("/skill @src/", false, true),
        ("/skill @file:lib.rs ", true, false),
        ("/theme @a", true, false),
        ("/q @a", false, true),
    ] {
        world.apply(&mut palette, draft(text, text.len()));
        mention.on_edit(text, text.len(), std::time::Instant::now());
        assert_eq!(
            (palette.open, mention.is_open()),
            (palette_open, mention_open),
            "{text}"
        );
    }
}

#[test]
fn browse_order_groups_and_hides_unused_bundled() {
    let world = World::ready(search_catalog());
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/", 1));
    let headers: Vec<_> = state
        .rows
        .iter()
        .filter(|row| row.kind == RowKind::Header)
        .map(|row| row.name.as_str())
        .collect();
    assert_eq!(headers.first().copied(), Some("Talaria"));
    assert!(!headers.contains(&"Exit"));
    assert!(!names(&state).iter().any(|name| name == "/fixture-skill-2"));
    assert!(names(&state).iter().any(|name| name == "/fixture-skill-3"));
    let quit = state
        .rows
        .iter()
        .find(|row| row.name == "/quit")
        .expect("/quit");
    assert_eq!(
        quit.description,
        "Leave Talaria; the session keeps running in Hermes"
    );

    let loading = World {
        status: CatalogStatus::Loading,
        catalog: None,
        ..World::bare()
    };
    let mut state = PaletteState::closed();
    let _ = loading.apply(&mut state, draft("/", 1));
    assert!(
        state
            .rows
            .iter()
            .any(|row| row.name == "Loading Hermes commands…")
    );
    assert!(names(&state).iter().any(|name| name == "/quit"));
}

/// The palette as it opens for `text` after these lines were run in this workspace.
fn opened_after(world: &World, ran: &[&str], text: &str) -> PaletteState {
    let mut state = PaletteState::closed();
    state.usage = Arc::new(CommandUsage::from_lines(ran.iter().copied()));
    let _ = world.apply(&mut state, draft(text, text.len()));
    state
}

fn talaria_names(state: &PaletteState) -> Vec<String> {
    state
        .rows
        .iter()
        .filter(|row| row.source == Some(CommandSource::Talaria))
        .map(|row| row.name.clone())
        .collect()
}

fn position(names: &[String], name: &str) -> usize {
    names
        .iter()
        .position(|listed| listed == name)
        .unwrap_or_else(|| panic!("{name} is not listed in {names:?}"))
}

/// The commands that leave, stop or take work back, in the order the bare list ends with.
const ENDING: [&str; 7] = [
    "/rewind",
    "/rollback",
    "/undo",
    "/retry",
    "/stop",
    "/clear",
    "/quit",
];

#[test]
fn hyper_is_the_only_workflow_mode_in_the_palette_even_when_searching_by_alias() {
    let world = World::bare();
    for query in ["/", "/hyper", "/hivecode"] {
        let listed = talaria_names(&opened_after(&world, &[], query));
        assert!(
            listed.iter().any(|name| name == "/hyper"),
            "{query}: {listed:?}"
        );
        assert!(!listed.iter().any(|name| name == "/hivecode"));
    }
}

#[test]
fn bare_list_puts_common_commands_first_and_ending_ones_last() {
    let world = World::ready(search_catalog());
    let listed = talaria_names(&opened_after(&world, &[], "/"));
    assert_eq!(listed.first().map(String::as_str), Some("/help"));
    assert_eq!(listed.last().map(String::as_str), Some("/quit"));
    assert_eq!(listed[listed.len() - ENDING.len()..], ENDING);
    // The first screen at 120 by 30 holds a heading and thirteen commands.
    assert_eq!(
        listed[..13],
        [
            "/help", "/model", "/effort", "/resume", "/fleet", "/agents", "/context", "/usage",
            "/compact", "/changes", "/diff", "/copy", "/btw",
        ]
    );
    // The order is a different reading of the same table: nothing is added or left out.
    let mut sorted = listed.clone();
    sorted.sort();
    let mut table: Vec<String> = world
        .local
        .iter()
        .map(|command| format!("/{}", command.name))
        .collect();
    table.sort();
    assert_eq!(sorted, table);
}

#[test]
fn bare_list_opens_with_the_commands_used_most() {
    let world = World::ready(search_catalog());
    let ran = [
        "/fleet",
        "/fleet",
        "/Fleet",
        "/usage",
        "/cost",
        "/mark before the refactor",
        "/quit",
        "/quit",
        "/quit",
        "/quit",
        "/exit",
        "/undo 2",
        "a prompt that names /fleet and /quit",
        "!ls /usage",
    ];
    let state = opened_after(&world, &ran, "/");
    let listed = talaria_names(&state);
    // Most used first, an alias counted for its command, then the fixed order.
    assert_eq!(
        listed[..5],
        ["/fleet", "/usage", "/mark", "/help", "/model"]
    );
    // The commands that end something stay last however often they are run.
    assert_eq!(listed[listed.len() - ENDING.len()..], ENDING);
    assert_eq!(
        state.rows[state.selected].name, "/fleet",
        "the list opens with the first row selected"
    );

    // One run is enough to lift a command over the fixed order, and a tie keeps that order.
    let listed = talaria_names(&opened_after(&world, &["/doctor", "/context"], "/"));
    assert_eq!(listed[..3], ["/context", "/doctor", "/help"]);
}

#[test]
fn bare_list_headings_run_talaria_hermes_user_plugin_skills() {
    let world = World::ready(decode_catalog(json!({
        "pairs": [
            ["/new", "Start a new session"],
            ["/version", "Show the Hermes version"],
            ["/fixture-user-1", "Fixture user command 1"],
            ["/fixture-plugin-1", "Fixture plugin 1"]
        ],
        "categories": [
            {"name": "Session", "pairs": [["/new", "Start a new session"]]},
            {"name": "Info", "pairs": [["/version", "Show the Hermes version"]]},
            {"name": "User commands", "pairs": [["/fixture-user-1", "Fixture user command 1"]]},
            {"name": "Plugin commands", "pairs": [["/fixture-plugin-1", "Fixture plugin 1"]]}
        ],
        "commands": {"/new": {}, "/version": {}},
        "plugin_commands": {"fixture-plugin-1": "Fixture plugin 1"},
        "skills": {"/fixture-skill-1": {"usage": 2, "origin": "local"}}
    })));
    for ran in [
        &[][..],
        &["/version", "/fixture-skill-1 tidy", "/fleet"][..],
    ] {
        let state = opened_after(&world, ran, "/");
        let headings: Vec<&str> = state
            .rows
            .iter()
            .filter(|row| row.kind == RowKind::Header)
            .map(|row| row.name.as_str())
            .collect();
        assert_eq!(
            headings,
            [
                "Talaria",
                "Session",
                "Info",
                "User commands",
                "Plugin commands",
                "Skills"
            ],
            "after {ran:?}"
        );
        // Every command row sits under the heading of its own group.
        let mut heading = "";
        for row in &state.rows {
            match row.kind {
                RowKind::Header => heading = &row.name,
                RowKind::Command => assert_eq!(row.group.as_deref(), Some(heading), "{}", row.name),
                _ => {}
            }
        }
        // Use reorders Talaria's group only: Hermes's own order is Hermes's.
        assert_eq!(
            names(&state)
                .iter()
                .filter(|name| !talaria_names(&state).contains(name))
                .collect::<Vec<_>>(),
            [
                "/new",
                "/version",
                "/fixture-user-1",
                "/fixture-plugin-1",
                "/fixture-skill-1"
            ]
        );
    }
}

#[test]
fn typed_query_ranks_by_use_inside_a_match_tier() {
    let world = World::ready(search_catalog());

    // With nothing run, the order is the one the decision table protects.
    assert_eq!(
        names(&opened_after(&world, &[], "/pla")),
        ["/plan", "/plan-fast"]
    );
    assert_eq!(
        names(&opened_after(&world, &[], "/p")),
        [
            "/permissions",
            "/processes",
            "/profiles",
            "/providers",
            "/personality",
            "/plan",
            "/plan-fast",
            "/capabilities",
            "/compact",
            "/copy",
            "/export",
            "/help",
            "/hyper",
            "/mcp",
            "/rewind",
            "/second-opinion",
            "/stop",
        ]
    );

    // A prefix match that was run more comes first among the prefix matches.
    let ran = ["/plan-fast a", "/plan-fast b", "/plan c"];
    assert_eq!(
        names(&opened_after(&world, &ran, "/pla")),
        ["/plan-fast", "/plan"]
    );
    // The exact name still comes before a prefix match that was run more.
    assert_eq!(
        names(&opened_after(&world, &ran, "/plan")),
        ["/plan", "/plan-fast"]
    );

    // A used Hermes command comes before a Talaria command that was not run, in its tier.
    let listed = names(&opened_after(
        &world,
        &["/plan x", "/copy", "/copy", "/copy"],
        "/p",
    ));
    assert_eq!(
        listed[..5],
        [
            "/plan",
            "/permissions",
            "/processes",
            "/profiles",
            "/providers"
        ]
    );
    // A substring match never passes a prefix match, however often it was run.
    assert!(position(&listed, "/plan-fast") < position(&listed, "/copy"));
    assert_eq!(
        listed[7], "/copy",
        "the most used substring match leads the substring matches: {listed:?}"
    );

    // An alias counts for the command it names.
    let listed = names(&opened_after(&world, &["/exit", "/q later"], "/qu"));
    assert_eq!(listed, ["/queue", "/quit"]);
    let listed = names(&opened_after(
        &world,
        &["/exit", "/exit", "/q later"],
        "/qu",
    ));
    assert_eq!(listed, ["/quit", "/queue"]);
}

/// Hermes answers the pending completion with these names, in this order.
fn answer(world: &World, state: &mut PaletteState, hermes: &[&str]) {
    let request_id = state.request_id;
    let items: Vec<Value> = hermes
        .iter()
        .map(|name| json!({"text": name, "display": format!("/{name}"), "meta": ""}))
        .collect();
    let _ = world.apply(
        state,
        PaletteInput::CompletionArrived {
            request_id,
            result: complete(json!({"items": items, "replace_from": 1})),
        },
    );
}

/// 0 for the name itself, 1 for a name that starts with the query, 2 for one that holds it.
fn match_tier(name: &str, query: &str) -> u8 {
    let name = name.trim_start_matches('/');
    if name == query {
        0
    } else if name.starts_with(query) {
        1
    } else {
        2
    }
}

fn assert_tiers_in_order(listed: &[String], query: &str) {
    let tiers: Vec<u8> = listed.iter().map(|name| match_tier(name, query)).collect();
    assert!(
        tiers.windows(2).all(|pair| pair[0] <= pair[1]),
        "exact, then prefix, then substring for {query:?}: {listed:?}"
    );
}

/// Hermes's reply for `/p`, in an order of its own.
const P_REPLY: &[&str] = &["personality", "plan-fast", "plan"];

#[test]
fn a_completion_reply_keeps_the_tiers_from_both_sources() {
    let world = World::ready(search_catalog());

    // Nothing run. Talaria's prefix matches, then Hermes's in Hermes's order, and only then
    // the names that merely hold the letter.
    let mut plain = opened_after(&world, &[], "/p");
    assert_tiers_in_order(&names(&plain), "p");
    answer(&world, &mut plain, P_REPLY);
    let listed = names(&plain);
    assert_tiers_in_order(&listed, "p");
    assert_eq!(
        listed[..7],
        [
            "/permissions",
            "/profiles",
            "/providers",
            "/processes",
            "/personality",
            "/plan-fast",
            "/plan"
        ]
    );
    assert_eq!(listed[7], "/compact");

    // The reply's order stands where nothing was run more: Hermes ranks its own.
    let mut plain = opened_after(&world, &[], "/pla");
    assert_eq!(names(&plain), ["/plan", "/plan-fast"]);
    answer(&world, &mut plain, &["plan-fast", "plan"]);
    assert_eq!(names(&plain), ["/plan-fast", "/plan"]);

    // Talaria's substring match stays ahead of Hermes's, as it was.
    let mut plain = opened_after(&world, &[], "/ers");
    answer(&world, &mut plain, &["personality", "version"]);
    assert_eq!(names(&plain), ["/providers", "/personality", "/version"]);

    // An exact name from the reply is first, before Talaria's prefix matches.
    let mut exact = opened_after(&world, &[], "/plan");
    answer(&world, &mut exact, &["plan-fast", "plan"]);
    assert_eq!(names(&exact), ["/plan", "/plan-fast"]);
}

#[test]
fn a_completion_reply_keeps_the_order_by_use() {
    let world = World::ready(search_catalog());

    // A Hermes command run twice leads the prefix matches before the reply and after it.
    let ran = ["/plan a", "/plan b"];
    let mut used = opened_after(&world, &ran, "/p");
    assert_eq!(names(&used)[0], "/plan");
    answer(&world, &mut used, P_REPLY);
    let listed = names(&used);
    assert_eq!(listed[0], "/plan", "{listed:?}");
    assert_tiers_in_order(&listed, "p");
    assert!(
        position(&listed, "/plan") < position(&listed, "/copy"),
        "a prefix match is never under a substring match: {listed:?}"
    );

    // The more used of two Hermes prefix matches wins, whatever order the reply has.
    let ran = ["/plan-fast a", "/plan-fast b"];
    for reply in [["plan", "plan-fast"], ["plan-fast", "plan"]] {
        let mut used = opened_after(&world, &ran, "/pla");
        assert_eq!(names(&used), ["/plan-fast", "/plan"]);
        answer(&world, &mut used, &reply);
        assert_eq!(names(&used), ["/plan-fast", "/plan"], "reply {reply:?}");
    }
    // Use never beats an exact name.
    let mut used = opened_after(&world, &ran, "/plan");
    answer(&world, &mut used, &["plan-fast", "plan"]);
    assert_eq!(names(&used), ["/plan", "/plan-fast"]);

    // Both sources in one tier: a used Talaria command, a used Hermes one, then the rest.
    let ran = [
        "/providers",
        "/providers",
        "/plan a",
        "/copy",
        "/copy",
        "/copy",
    ];
    let mut used = opened_after(&world, &ran, "/p");
    let before = names(&used);
    assert_eq!(before[..3], ["/providers", "/plan", "/permissions"]);
    answer(&world, &mut used, P_REPLY);
    let after = names(&used);
    assert_eq!(
        after[..7],
        [
            "/providers",
            "/plan",
            "/permissions",
            "/profiles",
            "/processes",
            "/personality",
            "/plan-fast"
        ]
    );
    assert_eq!(
        after[7], "/copy",
        "the most used substring match leads its own tier and no other: {after:?}"
    );
    assert_tiers_in_order(&after, "p");

    // A used Hermes substring match passes Talaria's unused one, in the same tier.
    let mut used = opened_after(&world, &["/version"], "/ers");
    assert_eq!(names(&used)[0], "/version");
    answer(&world, &mut used, &["personality", "version"]);
    assert_eq!(names(&used), ["/version", "/providers", "/personality"]);

    // Use changes the order and never the rows.
    let mut plain = opened_after(&world, &[], "/p");
    answer(&world, &mut plain, P_REPLY);
    let (mut with, mut without) = (after, names(&plain));
    with.sort();
    without.sort();
    assert_eq!(with, without);
}

#[test]
fn a_run_is_counted_by_name_and_outlives_the_list() {
    let usage = CommandUsage::from_lines([
        "/fleet",
        "/FLEET",
        "/fleet  with an argument",
        " /fleet",
        "tell me about /fleet",
        "/usr/local/bin",
        "/",
        "/ fleet",
        "!fleet",
        "",
    ]);
    assert_eq!(usage.runs("fleet"), 3);
    assert_eq!(usage.runs("/Fleet"), 3);
    assert_eq!(usage.runs("usr"), 0);
    assert_eq!(
        usage.iter().collect::<Vec<_>>(),
        [("fleet", 3)],
        "a name is kept and nothing else is"
    );
    assert!(!usage.is_empty());
    assert!(CommandUsage::default().is_empty());

    let world = World::ready(search_catalog());
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/", 1));
    assert_eq!(talaria_names(&state)[0], "/help");
    for line in ["/doctor", "hello", "/doctor"] {
        let effects = world.apply(&mut state, PaletteInput::Ran { line: line.into() });
        assert!(effects.is_empty(), "counting a run asks for nothing");
    }
    assert_eq!(state.usage.runs("doctor"), 2);
    let _ = world.apply(&mut state, PaletteInput::Escape);
    let _ = world.apply(&mut state, draft("", 0));
    let _ = world.apply(&mut state, draft("/", 1));
    assert_eq!(talaria_names(&state)[0], "/doctor");
}

#[test]
fn only_a_lone_slash_is_the_bare_list() {
    let world = World::ready(search_catalog());
    let mut state = PaletteState::closed();
    assert!(!state.browsing());
    for (text, bare) in [("/", true), ("/p", false), ("/plan x", false), ("/", true)] {
        let _ = world.apply(&mut state, draft(text, text.len()));
        assert_eq!(state.browsing(), bare, "{text}");
    }
}

#[test]
fn query_filters_locally_then_requests_completion() {
    let world = World::ready(search_catalog());
    let mut state = PaletteState::closed();
    let effects = world.apply(&mut state, draft("/Plan", 5));
    assert_eq!(names(&state).first().map(String::as_str), Some("/plan"));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        PaletteEffect::RequestCompletion { text, after, .. }
            if text == "/Plan" && *after == Duration::from_millis(60)
    )));
    let request_id = state.request_id;
    let _ = world.apply(
        &mut state,
        PaletteInput::CompletionArrived {
            request_id,
            result: complete(json!({
                "items": [
                    {"text": "plan-fast", "display": "/plan-fast", "meta": "A faster plan"},
                    {"text": "plan", "display": "/plan", "meta": "Plan a task"}
                ],
                "replace_from": 1
            })),
        },
    );
    assert_eq!(names(&state).first().map(String::as_str), Some("/plan"));
    let selected = state.rows[state.selected].name.clone();
    let request_id = state.request_id;
    let _ = world.apply(
        &mut state,
        PaletteInput::CompletionArrived {
            request_id,
            result: complete(json!({
                "items": [
                    {"text": "fixture-skill-1", "display": "/fixture-skill-1", "meta": "Fixture skill 1"},
                    {"text": "plan", "display": "/plan", "meta": "Plan a task"}
                ],
                "replace_from": 1
            })),
        },
    );
    assert_eq!(state.rows[state.selected].name, selected);
}

#[test]
fn stale_completion_reply_is_dropped() {
    let world = World::ready(search_catalog());
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/p", 2));
    let first = state.request_id;
    let _ = world.apply(&mut state, draft("/pl", 3));
    let second = state.request_id;
    let before = names(&state);
    let _ = world.apply(
        &mut state,
        PaletteInput::CompletionArrived {
            request_id: first,
            result: complete(json!({
                "items": [{"text": "plan-fast", "display": "/plan-fast", "meta": "later"}],
                "replace_from": 1
            })),
        },
    );
    assert_eq!(names(&state), before);
    assert_ne!(first, second);
}

#[test]
fn completion_failure_keeps_local_rows_and_sets_footer() {
    let world = World::ready(search_catalog());
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/plan", 5));
    let kept = names(&state);
    let request_id = state.request_id;
    let reason = format!("{} and more", "x".repeat(70));
    let _ = world.apply(
        &mut state,
        PaletteInput::CompletionFailed {
            request_id,
            reason: reason.clone(),
        },
    );
    assert_eq!(names(&state), kept);
    let footer = state.footer.expect("footer");
    assert!(footer.starts_with("completion unavailable: "));
    assert_eq!(
        footer,
        format!(
            "completion unavailable: {}",
            reason.chars().take(60).collect::<String>()
        )
    );
}

#[test]
fn next_prev_wrap_and_tab_accepts() {
    let world = World::ready(search_catalog());
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/", 1));
    let first = names(&state)
        .first()
        .map(String::as_str)
        .unwrap_or("")
        .to_owned();
    for _ in 0..names(&state).len() {
        let _ = world.apply(&mut state, PaletteInput::Next);
        assert_ne!(state.rows[state.selected].kind, RowKind::Header);
    }
    assert_eq!(state.rows[state.selected].name, first);
    let _ = world.apply(&mut state, PaletteInput::Prev);
    assert_eq!(
        state.rows[state.selected].name,
        names(&state).last().map(String::as_str).unwrap_or("")
    );

    let _ = world.apply(&mut state, draft("/version", 8));
    let accepted = world.apply(&mut state, PaletteInput::Accept);
    assert!(accepted.iter().any(|effect| matches!(
        effect,
        PaletteEffect::ReplaceDraft { text } if text == "/version"
    )));
    assert!(!state.explicit_selection);

    let _ = world.apply(&mut state, draft("/plan", 5));
    let accepted = world.apply(&mut state, PaletteInput::Accept);
    assert!(accepted.iter().any(|effect| matches!(
        effect,
        PaletteEffect::ReplaceDraft { text } if text == "/plan "
    )));

    // The bare list opens on Talaria's help, which takes an optional argument.
    let _ = world.apply(&mut state, draft("/", 1));
    let accepted = world.apply(&mut state, PaletteInput::Accept);
    assert!(accepted.iter().any(|effect| matches!(
        effect,
        PaletteEffect::ReplaceDraft { text } if text == "/help "
    )));

    state.rows.clear();
    let accepted = world.apply(&mut state, PaletteInput::Accept);
    assert!(
        accepted
            .iter()
            .all(|effect| !matches!(effect, PaletteEffect::ReplaceDraft { .. }))
    );

    let _ = world.apply(&mut state, draft("/plan", 5));
    let _ = world.apply(&mut state, PaletteInput::Next);
    let selected = state.rows[state.selected].name.clone();
    let _ = world.apply(&mut state, PaletteInput::CatalogChanged);
    assert_eq!(state.rows[state.selected].name, selected);
}

fn run_line(effects: &[PaletteEffect]) -> Option<&str> {
    effects.iter().find_map(|effect| match effect {
        PaletteEffect::Run { line } => Some(line.as_str()),
        _ => None,
    })
}

fn replaced(effects: &[PaletteEffect]) -> Option<&str> {
    effects.iter().find_map(|effect| match effect {
        PaletteEffect::ReplaceDraft { text } => Some(text.as_str()),
        _ => None,
    })
}

#[test]
fn enter_decision_table() {
    let world = World::ready(search_catalog());
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/", 1));
    let bare = world.apply(&mut state, PaletteInput::Enter);
    assert!(run_line(&bare).is_none());
    assert!(state.open);

    let _ = world.apply(&mut state, PaletteInput::Next);
    let chosen = world.apply(&mut state, PaletteInput::Enter);
    assert!(run_line(&chosen).is_some() || replaced(&chosen).is_some());

    let _ = world.apply(&mut state, draft("/plan", 5));
    let exact = world.apply(&mut state, PaletteInput::Enter);
    assert_eq!(run_line(&exact), Some("/plan"));

    let _ = world.apply(&mut state, draft("/vers", 5));
    let prefix = world.apply(&mut state, PaletteInput::Enter);
    assert_eq!(replaced(&prefix), Some("/version"));
    assert_eq!(run_line(&prefix), Some("/version"));

    let _ = world.apply(&mut state, draft("/pla", 4));
    let argument = world.apply(&mut state, PaletteInput::Enter);
    assert_eq!(replaced(&argument), Some("/plan "));
    assert!(run_line(&argument).is_none());

    let _ = world.apply(&mut state, draft("/fixture-user", 13));
    let user = world.apply(&mut state, PaletteInput::Enter);
    assert_eq!(replaced(&user), Some("/fixture-user-1"));
    assert_eq!(run_line(&user), Some("/fixture-user-1"));

    let _ = world.apply(&mut state, draft("/ers", 4));
    let substring = world.apply(&mut state, PaletteInput::Enter);
    assert_eq!(run_line(&substring), Some("/ers"));
    let _ = world.apply(&mut state, draft("/ers", 4));
    // The local providers command also matches this substring, before catalogue rows.
    let _ = world.apply(&mut state, PaletteInput::Next);
    let _ = world.apply(&mut state, PaletteInput::Next);
    let moved = world.apply(&mut state, PaletteInput::Enter);
    assert_eq!(replaced(&moved), Some("/version"));
    assert_eq!(run_line(&moved), Some("/version"));

    let _ = world.apply(&mut state, draft("/plan", 5));
    let pending = state.request_id;
    let _ = world.apply(&mut state, PaletteInput::Enter);
    let before = names(&state);
    let _ = world.apply(
        &mut state,
        PaletteInput::CompletionArrived {
            request_id: pending,
            result: complete(json!({"items": [{"text": "plan-fast", "display": "/plan-fast"}]})),
        },
    );
    assert_eq!(names(&state), before);

    let _ = world.apply(
        &mut state,
        draft("/personality al", "/personality al".len()),
    );
    let _ = world.apply(&mut state, PaletteInput::Next);
    let argued = world.apply(&mut state, PaletteInput::Enter);
    assert!(replaced(&argued).is_some());
    assert!(run_line(&argued).is_some());
    let _ = world.apply(&mut state, draft("/plan write", "/plan write".len()));
    state.explicit_selection = false;
    let typed = world.apply(&mut state, PaletteInput::Enter);
    assert_eq!(run_line(&typed), Some("/plan write"));
}

#[test]
fn argument_stage_uses_replace_from_in_code_points() {
    let world = World::ready(search_catalog());
    let mut state = PaletteState::closed();
    let draft_text = "/personality al";
    let _ = world.apply(&mut state, draft(draft_text, draft_text.len()));
    assert!(state.rows.iter().any(|row| row.kind == RowKind::Hint));
    let request_id = state.request_id;
    let _ = world.apply(
        &mut state,
        PaletteInput::CompletionArrived {
            request_id,
            result: complete(json!({
                "items": [{"text": "alice", "display": "alice", "meta": "a friendly assistant"}],
                "replace_from": 13
            })),
        },
    );
    let accepted = world.apply(&mut state, PaletteInput::Accept);
    assert_eq!(replaced(&accepted), Some("/personality alice"));

    let naive = "/naïve al";
    let bytes: usize = naive.chars().take(7).map(char::len_utf8).sum();
    let _ = world.apply(&mut state, draft(naive, naive.len()));
    let request_id = state.request_id;
    let _ = world.apply(
        &mut state,
        PaletteInput::CompletionArrived {
            request_id,
            result: complete(json!({
                "items": [{"text": "alice", "display": "alice", "meta": ""}],
                "replace_from": 7
            })),
        },
    );
    let accepted = world.apply(&mut state, PaletteInput::Accept);
    let expected = format!("{}alice", &naive[..bytes]);
    assert_eq!(replaced(&accepted), Some(expected.as_str()));

    let _ = world.apply(&mut state, draft("/plan x", 7));
    let request_id = state.request_id;
    let _ = world.apply(
        &mut state,
        PaletteInput::CompletionArrived {
            request_id,
            result: complete(json!({
                "items": [{"text": "nope", "display": "nope"}],
                "replace_from": 80
            })),
        },
    );
    assert!(state.rows.iter().any(|row| row.kind == RowKind::Hint));

    let _ = world.apply(&mut state, draft("/plan write a haiku", 19));
    let request_id = state.request_id;
    let _ = world.apply(
        &mut state,
        PaletteInput::CompletionArrived {
            request_id,
            result: complete(json!({"items": []})),
        },
    );
    assert!(state.rows.iter().any(|row| row.kind == RowKind::Hint));
    assert!(names(&state).is_empty());

    let _ = world.apply(&mut state, draft("/zzz extra", 10));
    let request_id = state.request_id;
    let _ = world.apply(
        &mut state,
        PaletteInput::CompletionArrived {
            request_id,
            result: complete(json!({"items": []})),
        },
    );
    assert!(state.rows.is_empty());
    assert!(matches!(state.stage, PaletteStage::Argument { .. }));

    let request_id = state.request_id;
    let prose = world.apply(
        &mut state,
        PaletteInput::CompletionArrived {
            request_id,
            result: complete(json!({"items": [{"text": "hello", "display": "hello"}]})),
        },
    );
    assert!(names(&state).is_empty() || prose.is_empty());
}

#[test]
fn esc_closes_until_draft_changes() {
    let world = World::ready(search_catalog());
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/he", 3));
    let _ = world.apply(&mut state, PaletteInput::Escape);
    assert!(!state.open);
    assert_eq!(state.closed_for.as_deref(), Some("/he"));
    let _ = world.apply(&mut state, draft("/he", 3));
    assert!(!state.open);
    let _ = world.apply(&mut state, draft("/hex", 4));
    assert!(state.open);
}

#[test]
fn escape_requests_clearing_the_bare_slash() {
    let world = World::bare();
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/", 1));
    assert_eq!(
        world.apply(&mut state, PaletteInput::Escape),
        [
            PaletteEffect::Redraw,
            PaletteEffect::ReplaceDraft {
                text: String::new(),
            },
        ]
    );
    assert!(!state.open);
}

#[test]
fn recalled_draft_keeps_the_palette_closed_until_edited() {
    let world = World::ready(search_catalog());
    let mut state = PaletteState::closed();
    let _ = world.apply(
        &mut state,
        PaletteInput::Recalled {
            text: "/plan".into(),
        },
    );
    assert!(!state.open, "a recalled slash entry does not open the list");
    let _ = world.apply(&mut state, draft("/plan", 2));
    assert!(!state.open, "moving the caret is not an edit");
    let _ = world.apply(&mut state, draft("/plan x", 7));
    assert!(state.open, "an edit opens the list again");

    let _ = world.apply(
        &mut state,
        PaletteInput::Recalled {
            text: "/version".into(),
        },
    );
    assert!(!state.open, "recalling over an open list closes it");
    assert_eq!(state.draft, "/version");
}

fn folders(texts: &[&str]) -> talaria_core::commands::folders::FolderListing {
    use talaria_core::commands::folders::{FolderListing, Offer};
    let offers = texts.iter().map(|text| Offer::Text((*text).to_owned()));
    FolderListing::new(offers.collect(), false)
}

/// The request for folders among these effects.
fn folder_request(effects: &[PaletteEffect]) -> Option<(u64, String)> {
    effects.iter().find_map(|effect| match effect {
        PaletteEffect::RequestFolders {
            request_id, typed, ..
        } => Some((*request_id, typed.clone())),
        _ => None,
    })
}

/// Type `text` and answer its look with `texts`.
fn list_folders(world: &World, state: &mut PaletteState, text: &str, texts: &[&str]) {
    let effects = world.apply(state, draft(text, text.len()));
    let (request_id, _) = folder_request(&effects).expect("a look for folders");
    let listing = folders(texts);
    let _ = world.apply(
        state,
        PaletteInput::FoldersArrived {
            request_id,
            listing,
        },
    );
}

fn folder_rows(state: &PaletteState) -> Vec<&str> {
    let rows = state.rows.iter();
    rows.filter(|row| row.kind == RowKind::Folder)
        .map(|row| row.name.as_str())
        .collect()
}

#[test]
fn cd_asks_for_folders_and_no_other_command_does() {
    let world = World::bare();
    let mut state = PaletteState::closed();
    for (text, typed) in [("/cd ", ""), ("/cd  my fo", "my fo"), ("/CD ~/", "~/")] {
        let effects = world.apply(&mut state, draft(text, text.len()));
        assert_eq!(folder_request(&effects).unwrap().1, typed);
        let sent =
            |effect: &PaletteEffect| matches!(effect, PaletteEffect::RequestCompletion { .. });
        assert!(
            !effects.iter().any(sent),
            "Hermes is not asked: {effects:?}"
        );
    }
    for text in ["/cd", "/copy ", "/plan docs", "cd docs", "/cd a\nb"] {
        let effects = world.apply(&mut state, draft(text, text.len()));
        assert_eq!(folder_request(&effects), None, "{text:?}");
        assert_eq!(state.folders, None);
    }
}

#[test]
fn no_folder_is_marked_by_itself_and_enter_moves_to_what_is_typed() {
    let world = World::bare();
    let mut state = PaletteState::closed();
    list_folders(&world, &mut state, "/cd do", &["docs/", "downloads/"]);
    assert_eq!(folder_rows(&state), ["docs/", "downloads/"]);
    assert!(state.selected_row().is_none());
    let effects = world.apply(&mut state, PaletteInput::Enter);
    assert!(effects.contains(&PaletteEffect::Run {
        line: "/cd do".into()
    }));
}

#[test]
fn a_chosen_folder_fills_the_line_and_the_next_enter_moves() {
    let world = World::bare();
    let mut state = PaletteState::closed();
    list_folders(&world, &mut state, "/cd ", &["docs/", "my folder/"]);
    let _ = world.apply(&mut state, PaletteInput::Prev);
    let filled = "/cd my folder/";
    assert_eq!(
        world.apply(&mut state, PaletteInput::Enter),
        [PaletteEffect::ReplaceDraft {
            text: filled.into()
        }]
    );
    list_folders(&world, &mut state, filled, &["my folder/deep/"]);
    let effects = world.apply(&mut state, PaletteInput::Enter);
    assert!(effects.contains(&PaletteEffect::Run {
        line: filled.into()
    }));
}

#[test]
fn tab_takes_one_match_whole_and_of_several_what_they_share() {
    let world = World::bare();
    let mut state = PaletteState::closed();
    list_folders(&world, &mut state, "/cd d", &["docs/", "documents/"]);
    let tab = |state: &mut PaletteState| world.apply(state, PaletteInput::Accept);
    assert_eq!(
        tab(&mut state),
        [PaletteEffect::ReplaceDraft {
            text: "/cd doc".into()
        }]
    );
    list_folders(&world, &mut state, "/cd doc", &["docs/", "documents/"]);
    assert_eq!(tab(&mut state), []);
    list_folders(&world, &mut state, "/cd docs", &["docs/"]);
    assert_eq!(
        tab(&mut state),
        [PaletteEffect::ReplaceDraft {
            text: "/cd docs/".into()
        }]
    );
}

#[test]
fn a_tab_before_the_answer_counts_when_the_answer_comes_for_the_same_line() {
    let world = World::bare();
    let mut state = PaletteState::closed();
    let arrive = |state: &mut PaletteState, request_id| {
        let listing = folders(&["docs/"]);
        world.apply(
            state,
            PaletteInput::FoldersArrived {
                request_id,
                listing,
            },
        )
    };
    let effects = world.apply(&mut state, draft("/cd d", 5));
    let (first, _) = folder_request(&effects).unwrap();
    assert_eq!(world.apply(&mut state, PaletteInput::Accept), []);
    assert_eq!(
        arrive(&mut state, first),
        [PaletteEffect::ReplaceDraft {
            text: "/cd docs/".into()
        }]
    );

    let effects = world.apply(&mut state, draft("/cd do", 6));
    let (second, _) = folder_request(&effects).unwrap();
    let _ = world.apply(&mut state, PaletteInput::Accept);
    let effects = world.apply(&mut state, draft("/cd dow", 7));
    let (third, _) = folder_request(&effects).unwrap();
    assert_eq!(arrive(&mut state, second), [], "an answer that is too late");
    assert_eq!(folder_rows(&state), Vec::<&str>::new());
    assert_eq!(arrive(&mut state, third), [PaletteEffect::Redraw]);
}

#[test]
fn a_late_answer_opens_no_list_again() {
    let world = World::bare();
    let mut state = PaletteState::closed();
    let effects = world.apply(&mut state, draft("/cd d", 5));
    let (request_id, _) = folder_request(&effects).unwrap();
    let _ = world.apply(&mut state, PaletteInput::Escape);
    let late = PaletteInput::FoldersArrived {
        request_id,
        listing: folders(&["docs/"]),
    };
    assert_eq!(world.apply(&mut state, late), []);
    assert!(!state.open && state.rows.is_empty());
}

/// Some commands as Hermes v1.1.1 lists them: `slash_exec` says whether its gateway runs one.
/// `/older` stands for a gateway that says nothing about it.
fn gateway_catalog() -> CommandCatalog {
    decode_catalog(json!({
        "pairs": [],
        "canon": {"/new": "/new", "/reset": "/new", "/sb": "/statusbar"},
        "categories": [
            {"name": "Session", "pairs": [
                ["/new", "Start a new session (fresh session ID + history) (usage: /new [name])"],
                ["/history", "Show conversation history"],
                ["/save", "Export the current conversation (bare /save shows usage)"],
                ["/undo", "Back up N user turns and re-prompt (default 1) (usage: /undo [N])"],
                ["/title", "Set a title for the current session (usage: /title [name])"]
            ]},
            {"name": "Configuration", "pairs": [
                ["/statusbar", "Toggle the context/model status bar (alias: /sb)"],
                ["/older", "Without a word from Hermes"],
                ["/personality", "Set a predefined personality"]
            ]},
            {"name": "Tools & Skills", "pairs": [
                ["/pet", "Toggle or adopt a petdex mascot"],
                ["/toolsets", "List available toolsets"],
                ["/tools", "Manage tools"]
            ]}
        ],
        "commands": {
            "/new": {"slash_exec": false}, "/reset": {"slash_exec": false},
            "/history": {"slash_exec": false}, "/save": {"slash_exec": false},
            "/undo": {"slash_exec": false}, "/title": {"slash_exec": true},
            "/statusbar": {"slash_exec": false}, "/sb": {"slash_exec": false},
            "/older": {"slash_exec": null}, "/personality": {"slash_exec": true},
            "/pet": {"slash_exec": false}, "/toolsets": {"slash_exec": true},
            "/tools": {"slash_exec": false}
        },
        "skills": {"/pet-names": {"usage": 1, "origin": "local"}}
    }))
}

fn listed(state: &PaletteState) -> Vec<(&str, bool)> {
    let commands = state.rows.iter().filter(|row| row.kind == RowKind::Command);
    commands
        .map(|row| (row.name.as_str(), row.refused))
        .collect()
}

#[test]
fn what_the_gateway_does_not_run_stands_last_in_its_group_from_the_start() {
    let world = World::ready(gateway_catalog());
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/", 1));
    let rows = listed(&state);
    let from = rows
        .iter()
        .position(|(name, _)| *name == "/title")
        .expect("Hermes's first command");
    assert_eq!(
        rows[from..],
        [
            ("/title", false),
            ("/history", true),
            ("/save", true),
            ("/older", false),
            ("/personality", false),
            ("/statusbar", true),
            ("/toolsets", false),
            ("/pet", true),
            ("/pet-names", false),
        ]
    );
    // What Talaria runs itself is Talaria's, whatever Hermes says of the name.
    assert!(rows[..from].iter().all(|(_, refused)| !refused));
    assert!(rows[..from].contains(&("/undo", false)));
    assert!(rows[..from].contains(&("/clear", false)));
    assert!(!rows.iter().any(|(name, _)| *name == "/new"));
}

#[test]
fn what_the_gateway_does_not_run_stands_last_in_the_results_too() {
    let world = World::ready(gateway_catalog());
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/pet", 4));
    let wanted = [("/pet-names", false), ("/pet", true)];
    assert_eq!(listed(&state), wanted);
    // Enter sends the name as typed, and the mark says so.
    assert_eq!(state.selected_row().expect("a row").name, "/pet");
    answer(&world, &mut state, &["pet", "pet-names"]);
    assert_eq!(listed(&state), wanted);
    let effects = world.apply(&mut state, PaletteInput::Enter);
    assert_eq!(run_line(&effects), Some("/pet"));

    // An alias is like its command.
    let mut state = PaletteState::closed();
    let _ = world.apply(&mut state, draft("/sb", 3));
    assert_eq!(listed(&state), [("/statusbar", true)]);
}

#[test]
fn a_new_session_is_offered_as_what_it_is_called_here() {
    let world = World::ready(gateway_catalog());
    for typed in ["/new", "/reset"] {
        let mut state = PaletteState::closed();
        let _ = world.apply(&mut state, draft(typed, typed.len()));
        assert_eq!(listed(&state)[0], ("/clear", false), "{typed}");
        let effects = world.apply(&mut state, PaletteInput::Enter);
        assert_eq!(run_line(&effects), Some(typed));
        assert_eq!(gateway_catalog().done_here(typed), Some("clear"));
    }
    assert_eq!(gateway_catalog().done_here("/history"), None);
    // A gateway that runs `/new`, or says nothing, keeps it.
    let older = decode_catalog(json!({
        "pairs": [["/new", "Start a new session"]],
        "commands": {"/new": {}}
    }));
    assert_eq!(older.done_here("/new"), None);
}

/// Every alias of the recorded catalogue, with a gateway that says it runs none of the commands.
/// When Talaria has the command of an alias, the alias is another name for it.
#[test]
fn an_alias_of_what_talaria_runs_itself_leads_to_talarias_command() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/frames/slash-palette.jsonl"
    );
    let text = std::fs::read_to_string(path).expect("the recorded frames");
    let mut recorded = text
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|frame| catalogue_in(&frame))
        .expect("a catalogue");
    let canon: Vec<(String, String)> = serde_json::from_value::<
        std::collections::BTreeMap<String, String>,
    >(recorded["canon"].clone())
    .expect("the aliases")
    .into_iter()
    .filter(|(alias, target)| alias != target)
    .collect();
    let names = canon.iter().flat_map(|(alias, target)| [alias, target]);
    for name in names {
        recorded["commands"][name.as_str()]["slash_exec"] = json!(false);
    }
    let world = World::ready(decode_catalog(recorded));
    let catalog = world.catalog.as_ref().expect("a catalogue");
    let mut led = Vec::new();
    for (alias, target) in &canon {
        let own = builtin(alias).or_else(|| builtin(target));
        let mut state = PaletteState::closed();
        let _ = world.apply(&mut state, draft(alias, alias.len()));
        let rows = listed(&state);
        let Some(own) = own else {
            if catalog.done_here(alias).is_none() {
                assert!(rows.contains(&(target.as_str(), true)), "{alias}: {rows:?}");
            }
            continue;
        };
        let wanted = format!("/{}", own.name);
        assert_eq!(rows[0], (wanted.as_str(), false), "{alias}");
        assert!(
            !rows.contains(&(target.as_str(), true)),
            "{alias}: {rows:?}"
        );
        if builtin(alias).is_none() {
            assert_eq!(catalog.done_here(alias), Some(own.name), "{alias}");
            led.push(alias.as_str());
        }
    }
    assert!(led.contains(&"/fork"), "{led:?}");
}

fn catalogue_in(value: &Value) -> Option<Value> {
    if value.get("canon").is_some() && value.get("commands").is_some() {
        return Some(value.clone());
    }
    match value {
        Value::Object(fields) => fields.values().find_map(catalogue_in),
        Value::Array(items) => items.iter().find_map(catalogue_in),
        _ => None,
    }
}
