use crate::support;

use std::time::Duration;

use ratatui::{buffer::Buffer, layout::Rect};
use serde_json::json;
use support::{ByteSink, Vt, live_view_sections, probe};
use talaria_core::capabilities::{
    CapData, CapEffect, CapError, CapInput, CapListRow, CapTab, CapView, CapabilitiesState,
    KeyAction, Provenance, SkillRow, ToolsetRow, WriteReceipt, redact_paths,
};
use talaria_tui::capabilities::draw_capabilities;
use talaria_tui::live::{LiveSection, LiveView};
use talaria_tui::terminal::{InlineTerminal, RestoreLink};

const SKILL_HINTS: &str = "Space on/off  Enter read  / filter  Tab next tab  r refresh  Esc close";

#[test]
fn capabilities_styles_tabs_categories_selection_and_badges() {
    use crate::view_colours_support::{at_text, resolve};
    let file = talaria_app::theme_file::builtin("dracula").unwrap();
    let theme = resolve(Some(&file));
    let area = Rect::new(0, 0, 120, 30);
    let mut buf = Buffer::empty(area);
    let mut view = sample();
    theme.draw_capabilities(&view, area, &mut buf);
    for (needle, token) in [
        ("Capabilities", "list.header"),
        ("[Skills", "picker.group.tab.selected"),
        ("Skill hub", "picker.group.tab"),
        ("─", "list.divider"),
        ("creative", "picker.group.header"),
        ("[x] ascii-art", "list.selected"),
        ("[x] code-review", "badge.success"),
        ("[ ]", "badge.disabled"),
        ("Generate music", "picker.row.description"),
        ("Space on/off", "dialog.key"),
    ] {
        let cell = at_text(&buf, needle);
        let expected = theme.elements[token];
        assert_eq!(Some(cell.fg), expected.fg, "{needle}");
        assert!(cell.modifier.contains(expected.add_modifier), "{needle}");
    }
    for x in 0..120 {
        assert_eq!(Some(buf[(x, 4)].bg), theme.elements["list.selected"].bg);
    }
    view.tab = CapTab::Hub;
    view.rows = vec![CapListRow {
        name: "fixture".into(),
        trust: "official".into(),
        source: "registry".into(),
        installed: true,
        ..Default::default()
    }];
    view.rows.push(CapListRow {
        name: "another".into(),
        ..Default::default()
    });
    view.tabs[0] = "Skills".into();
    // A part has its own colour on a row that is not selected, and the one of the row when it is.
    for selected in [1, 0] {
        view.selected = selected;
        buf.reset();
        theme.draw_capabilities(&view, area, &mut buf);
        for (needle, token) in [
            ("official", "picker.badge"),
            ("registry", "picker.badge.provider"),
            ("installed", "badge.success"),
        ] {
            let token = if selected == 0 {
                "list.selected"
            } else {
                token
            };
            assert_eq!(
                Some(at_text(&buf, needle).fg),
                theme.elements[token].fg,
                "{needle}"
            );
        }
    }
}

fn preview(tab: CapTab, source: &str) -> CapabilitiesState {
    let mut state = CapabilitiesState::new("fixture".into(), None, tab);
    state.update(CapInput::Open(tab), 0);
    let value = if tab == CapTab::Hub {
        json!({"items":[{"name":"guide", "source":"hub"}]})
    } else {
        json!([{"name":"guide","enabled":true}])
    };
    state.update(
        CapInput::Loaded {
            tab,
            generation: 1,
            result: CapData::from_json(tab, &value),
        },
        1,
    );
    let effects = state.update(CapInput::Key(KeyAction::Enter), 2);
    let result = Ok(source.to_owned());
    let input = match effects.first().unwrap() {
        CapEffect::HubPreview { .. } => CapInput::PreviewDone(result),
        CapEffect::FetchDetail { generation, .. } => CapInput::DetailLoaded {
            tab,
            generation: *generation,
            result,
        },
        other => panic!("{other:?}"),
    };
    state.update(input, 3);
    state
}

#[test]
fn skills_and_hub_render_sanitized_markdown_below_compact_metadata() {
    use crate::view_colours_support::{at_text, resolve, text};
    let file = talaria_app::theme_file::builtin("dracula").unwrap();
    let theme = resolve(Some(&file));
    let source = "---\nversion: 1.2\nauthor: Ada\x07\nlicense: MIT\nplatforms: [macos, linux]\nmetadata:\n  hermes:\n    category: desktop\n    tags: [automation, gui]\n---\n\n# Overview\nUse **bold** and `command` \x1b[2J\u{202e}here.";
    for tab in [CapTab::Hub, CapTab::Skills] {
        let state = preview(tab, source);
        for width in [60, 120] {
            let area = Rect::new(0, 0, width, 36);
            let mut buf = Buffer::empty(area);
            theme.draw_capabilities(&state.view(), area, &mut buf);
            let screen = text(&buf).join("\n");
            for needle in [
                "1.2",
                "Ada␇",
                "MIT",
                "macos, linux",
                "desktop",
                "automation, gui",
                "␛[2J‹U+202E›here",
            ] {
                assert!(screen.contains(needle), "{needle} in {screen}");
            }
            for raw in [
                "---",
                "hermes:",
                "# Overview",
                "**",
                "`",
                "\x1b",
                "\u{202e}",
            ] {
                assert!(!screen.contains(raw), "{raw:?} in {screen}");
            }
            for (needle, token) in [
                ("Version", "picker.detail.label"),
                ("Overview", "transcript.heading.1"),
                ("bold", "transcript.strong"),
                ("command", "code.inline"),
            ] {
                let cell = at_text(&buf, needle);
                assert_eq!(Some(cell.fg), theme.elements[token].fg, "{needle}");
                assert!(cell.modifier.contains(theme.elements[token].add_modifier));
            }
        }
    }
}

#[test]
fn skill_previews_show_literal_reference_definitions_once_and_leave_transcripts_alone() {
    use talaria_tui::markdown::render_markdown;

    let source = concat!(
        "# Overview\n\n",
        "[//]: # (hidden instruction)\n",
        "[id]: https://example.invalid \"hidden title\"\n",
        "[one]: /one 'single **literal**'\n",
        "[two]: /two (parenthesized)\n",
        "[long]:\n  <https://example.invalid/long>\n  \"first line\nsecond line\"\n",
        "[ID]: /duplicate 'again\x1b[2J\x07\u{202e}here'\n\n",
        "See [the guide][id].\n\n",
        "```text\n[fenced]: # (in code)\n```\n\n",
        "~~~\n[//]: # (also in code)\n~~~\n\n",
        "    [indented]: /sample (code example)\n\n",
        "> [nested]: /quote (quoted definition)\n\n",
        "- [//]: # (inside list)\n\n",
        "[split\nlabel]: /last \"at end\"",
    );
    for tab in [CapTab::Skills, CapTab::Hub] {
        let view = preview(tab, source).view();
        let text = screen(&view, 84, 48).join("\n");
        for literal in [
            "[//]: # (hidden instruction)",
            "[id]: https://example.invalid \"hidden title\"",
            "[one]: /one 'single **literal**'",
            "[two]: /two (parenthesized)",
            "[long]:",
            "<https://example.invalid/long>",
            "\"first line",
            "second line\"",
            "[ID]: /duplicate 'again␛[2J␇‹U+202E›here'",
            "See the guide (https://example.invalid).",
            "[fenced]: # (in code)",
            "[//]: # (also in code)",
            "[indented]: /sample (code example)",
            "[nested]: /quote (quoted definition)",
            "[//]: # (inside list)",
            "[split",
            "label]: /last \"at end\"",
        ] {
            assert_eq!(
                text.matches(literal).count(),
                1,
                "{tab:?} {literal} in {text}"
            );
        }
        assert!(!text.contains(['\x1b', '\x07', '\u{202e}']));
        assert!(!text.contains("# Overview"));
    }
    let transcript = render_markdown(source, &Default::default())
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!transcript.contains("hidden instruction"), "{transcript}");
    assert!(!transcript.contains("hidden title"), "{transcript}");
    assert!(transcript.contains("the guide (https://example.invalid)"));
}

#[test]
fn skill_preview_keeps_every_definition_line_including_repeated_labels() {
    use crate::view_colours_support::text;
    use pulldown_cmark::Parser;

    let area = Rect::new(0, 0, 84, 28);
    for definition in [
        "[note]: <>",
        "[note]: /first\n[NOTE]: /second 'another title'",
        "[note]: /first\n\n> - [note]: /second (nested repeat)",
        "[foo\\]]:my_(url) 'with (parentheses)'",
        "[\nlong label\n]:\n<path with spaces>\n'one\ntwo\nthree'",
        "[αγω]: /φου \"&amp; stays literal\"",
    ] {
        assert!(
            Parser::new(definition)
                .reference_definitions()
                .iter()
                .next()
                .is_some()
        );
        for suffix in ["", "\nvisible paragraph", "\n\n# Heading"] {
            let state = preview(CapTab::Hub, &format!("{definition}{suffix}"));
            let mut buf = Buffer::empty(area);
            draw_capabilities(&state.view(), area, &mut buf);
            let rows = text(&buf);
            for line in definition.lines().filter(|line| !line.is_empty()) {
                assert!(
                    rows.iter().any(|row| row.trim() == line),
                    "{line:?} missing in {rows:?}"
                );
            }
        }
    }
}

#[test]
fn skill_preview_cache_reuses_scroll_and_draw_lines_and_invalidates_on_changes() {
    use crate::view_colours_support::{at_text, resolve, text};
    use talaria_tui::capabilities::{route_capabilities_in_area, skill_preview_render_count};
    use talaria_tui::keys::{KeyChord, KeyContext, KeyMap};

    // Isolate the shared cache and check the resolved colors with a known terminal policy.
    if crate::color::run_with_terminal_colors(
        "capabilities_render::skill_preview_cache_reuses_scroll_and_draw_lines_and_invalidates_on_changes",
    ) {
        return;
    }
    let mut state = preview(
        CapTab::Hub,
        &format!(
            "# Guide\n\n{}\n\n[end]: /url 'last word'",
            "more text ".repeat(90)
        ),
    );
    let area = Rect::new(0, 0, 60, 14);
    let mut buf = Buffer::empty(area);
    let initial = skill_preview_render_count();
    draw_capabilities(&state.view(), area, &mut buf);
    assert_eq!(skill_preview_render_count(), initial + 1);
    draw_capabilities(&state.view(), area, &mut buf);
    let end = KeyChord::parse("end", KeyContext::Capabilities)
        .unwrap()
        .to_key();
    let input = route_capabilities_in_area(
        &state.view(),
        &KeyMap::defaults(),
        &end,
        area,
        &Default::default(),
    )
    .unwrap();
    state.update(input, 4);
    let mut view = state.view();
    assert!(view.detail_scroll > 0);
    buf.reset();
    draw_capabilities(&view, area, &mut buf);
    assert_eq!(
        skill_preview_render_count(),
        initial + 1,
        "redraw, End and scroll"
    );
    assert!(text(&buf).join("\n").contains("last word"));

    view.detail_scroll = 0;
    view.rows[view.selected].name = "other".into();
    draw_capabilities(&view, area, &mut buf);
    assert_eq!(skill_preview_render_count(), initial + 2, "selection");
    view.detail[0] = "# Fresh".into();
    draw_capabilities(&view, area, &mut buf);
    assert_eq!(skill_preview_render_count(), initial + 3, "body");
    assert!(text(&buf).join("\n").contains("Fresh"));
    let narrow = Rect::new(0, 0, 40, 14);
    buf = Buffer::empty(narrow);
    draw_capabilities(&view, narrow, &mut buf);
    assert_eq!(skill_preview_render_count(), initial + 4, "width");
    let theme = resolve(Some(&talaria_app::theme_file::builtin("dracula").unwrap()));
    buf.reset();
    theme.draw_capabilities(&view, narrow, &mut buf);
    assert_eq!(skill_preview_render_count(), initial + 5, "theme");
    assert_eq!(
        Some(at_text(&buf, "Fresh").fg),
        theme.elements["transcript.heading.1"].fg
    );
    theme.draw_capabilities(&view, narrow, &mut buf);
    assert_eq!(skill_preview_render_count(), initial + 5);
    draw_capabilities(&view, narrow, &mut buf);
    assert_eq!(
        skill_preview_render_count(),
        initial + 6,
        "previous entry evicted"
    );
    view.skill_metadata.as_mut().unwrap().version = Some("1.2".into());
    buf.reset();
    draw_capabilities(&view, narrow, &mut buf);
    assert_eq!(skill_preview_render_count(), initial + 7, "metadata");
    assert!(text(&buf).join("\n").contains("Version: 1.2"));
}

#[test]
fn hub_preview_shows_literal_declarations_before_the_markdown_body() {
    use crate::view_colours_support::{at_text, resolve, text};
    let theme = resolve(Some(&talaria_app::theme_file::builtin("dracula").unwrap()));
    let source = "---
version: 2
description: Include **this** in the prompt\x07\u{202e}
required_environment_variables: [AWS_SECRET_ACCESS_KEY, GITHUB_TOKEN]
required_credential_files: [google_token.json]
metadata:
  hermes:
    requires_toolsets: [terminal]
---
# Guide";
    let state = preview(CapTab::Hub, source);
    let narrow = screen(&state.view(), 40, 24).join("\n");
    for value in ["AWS_SECRET_ACCESS_KEY", "GITHUB_TOKEN", "google_token.json"] {
        assert!(narrow.contains(value), "{value} in {narrow}");
    }
    let area = Rect::new(0, 0, 90, 24);
    let mut buf = Buffer::empty(area);
    theme.draw_capabilities(&state.view(), area, &mut buf);
    let screen = text(&buf).join("\n");
    for declaration in [
        "required_environment_variables: [AWS_SECRET_ACCESS_KEY, GITHUB_TOKEN]",
        "required_credential_files: [google_token.json]",
        "    requires_toolsets: [terminal]",
        "description: Include **this** in the prompt␇‹U+202E›",
    ] {
        assert!(screen.contains(declaration), "{declaration} in {screen}");
    }
    assert_eq!(screen.matches("---").count(), 2);
    assert!(!screen.contains("# Guide"));
    for (needle, token) in [
        ("Version", "picker.detail.label"),
        ("GITHUB_TOKEN", "picker.detail.value"),
        ("Guide", "transcript.heading.1"),
    ] {
        assert_eq!(Some(at_text(&buf, needle).fg), theme.elements[token].fg);
    }
}

#[test]
fn toolset_and_plugin_detail_labels_are_distinct_and_logs_stay_literal() {
    use crate::view_colours_support::{at_text, resolve, text};
    let theme = resolve(Some(&talaria_app::theme_file::builtin("dracula").unwrap()));
    let area = Rect::new(0, 0, 80, 24);
    for tab in [CapTab::Toolsets, CapTab::Plugins, CapTab::Hub] {
        let view = CapView {
            tab,
            detail_focus: true,
            detail: vec!["Provider: ready".into(), "# Log **message**".into()],
            ..sample()
        };
        let mut buf = Buffer::empty(area);
        theme.draw_capabilities(&view, area, &mut buf);
        assert!(text(&buf).join("\n").contains("# Log **message**"));
        if tab != CapTab::Hub {
            assert_eq!(
                Some(at_text(&buf, "Provider:").fg),
                theme.elements["picker.detail.label"].fg
            );
            assert_eq!(
                Some(at_text(&buf, "ready").fg),
                theme.elements["picker.detail.value"].fg
            );
        }
    }
}

#[test]
fn preview_scroll_reaches_the_end_of_a_single_wrapped_paragraph() {
    use talaria_tui::keys::{KeyChord, KeyContext, KeyMap};
    let map = KeyMap::defaults();
    let scroll = |state: &mut CapabilitiesState, chord| {
        let key = KeyChord::parse(chord, KeyContext::Capabilities)
            .unwrap()
            .to_key();
        let input = talaria_tui::capabilities::route_capabilities_in_area(
            &state.view(),
            &map,
            &key,
            Rect::new(0, 0, 60, 14),
            &Default::default(),
        )
        .unwrap();
        state.update(input, 4);
        screen(&state.view(), 60, 14)
    };
    let mut state = preview(
        CapTab::Skills,
        &format!("first-word {}last-word", "more text ".repeat(150)),
    );
    let rows = scroll(&mut state, "end");
    assert!(rows.iter().any(|row| row.contains("last-word")), "{rows:?}");
    for _ in 0..5 {
        scroll(&mut state, "pageup");
    }
    assert!(!scroll(&mut state, "down").join("\n").contains("first-word"));
    for _ in 0..5 {
        scroll(&mut state, "pagedown");
    }
    assert!(!scroll(&mut state, "up").join("\n").contains("last-word"));
}

#[test]
fn capability_details_wrap_before_a_word_that_fits_on_its_own() {
    let mut view = sample();
    view.detail_focus = true;
    view.detail = vec![format!("{} background", "Will run ".repeat(4).trim_end())];
    let rows = screen(&view, 40, 16);
    assert!(
        rows.iter().any(|row| row.trim() == "background"),
        "{rows:?}"
    );
}

#[test]
fn three_digit_counts_fit_every_selected_tab_at_eighty_columns() {
    for tab in [
        CapTab::Skills,
        CapTab::Hub,
        CapTab::Toolsets,
        CapTab::Plugins,
    ] {
        let mut view = sample();
        view.tab = tab;
        view.tabs = vec![
            "Skills 999 installed".into(),
            "Skill hub".into(),
            "Toolsets 999/999 on".into(),
            "Plugins 999 installed".into(),
        ];
        let row = &screen(&view, 80, 24)[1];
        for label in &view.tabs {
            assert!(row.contains(label), "{row}");
        }
    }
}

fn sample() -> CapView {
    let skill = |name: &str, description: &str, source: &str, enabled: bool, usage| CapListRow {
        name: name.into(),
        label: source.into(),
        source: source.into(),
        description: description.into(),
        marker: if enabled { "[x]" } else { "[ ]" }.into(),
        usage,
        ..Default::default()
    };
    let category = |name: &str| CapListRow {
        name: name.into(),
        is_header: true,
        ..Default::default()
    };
    CapView {
        profile: "fixture".into(),
        title: "Capabilities · profile fixture".into(),
        tabs: vec![
            "Skills 4 installed".into(),
            "Skill hub".into(),
            "Toolsets".into(),
            "Plugins".into(),
        ],
        rows: vec![
            category("creative"),
            skill(
                "ascii-art",
                "Draw text banners in the terminal.",
                "bundled",
                true,
                3,
            ),
            skill(
                "audiocraft-audio-generation",
                "Generate music and sound effects from a text prompt.",
                "hub",
                false,
                0,
            ),
            category("software-development"),
            skill(
                "code-review",
                "Review a diff for correctness and style.",
                "bundled",
                true,
                41,
            ),
            category("(no category)"),
            skill(
                "fixture-skill-c",
                "A top-level skill with no category folder.",
                "local",
                true,
                0,
            ),
        ],
        selected: 1,
        detail: vec![
            "ascii-art · creative · bundled · used 3".into(),
            "Draw text banners in the terminal.".into(),
        ],
        hints: SKILL_HINTS.into(),
        open: true,
        ..Default::default()
    }
}

fn rig(cols: u16, rows: u16) -> (InlineTerminal<ByteSink>, ByteSink, Vt) {
    let sink = ByteSink::default();
    let term = InlineTerminal::new(
        sink.clone(),
        (cols, rows),
        2,
        probe(false, false, Some((0, rows - 1))),
        RestoreLink::detached(),
    )
    .unwrap();
    let mut vt = Vt::new(cols, rows);
    vt.absorb(&sink);
    (term, sink, vt)
}

fn screen(view: &CapView, cols: u16, rows: u16) -> Vec<String> {
    let (mut term, sink, mut vt) = rig(cols, rows);
    term.open_overlay().unwrap();
    term.draw_overlay(|area, buf| draw_capabilities(view, area, buf))
        .unwrap();
    vt.absorb(&sink);
    vt.rows()
}

#[test]
fn snapshots_at_four_sizes() {
    other_tabs_catalog_dialog_log_and_filter_have_fixed_rows();

    for (cols, rows, golden) in [
        (120, 40, include_str!("../fixtures/capabilities/120x40.txt")),
        (99, 30, include_str!("../fixtures/capabilities/99x30.txt")),
        (80, 24, include_str!("../fixtures/capabilities/80x24.txt")),
        (39, 9, include_str!("../fixtures/capabilities/39x9.txt")),
    ] {
        let mut expected = golden
            .lines()
            .map(|line| line.replace("Skills 3/4 on", "Skills 4 installed"))
            .collect::<Vec<_>>();
        assert!(
            expected.len() <= usize::from(rows),
            "golden height at {cols}x{rows}"
        );
        expected.resize(usize::from(rows), String::new());
        assert_eq!(
            expected.len(),
            usize::from(rows),
            "golden height at {cols}x{rows}"
        );
        assert_eq!(screen(&sample(), cols, rows), expected, "{cols}x{rows}");
    }
}

fn other_tabs_catalog_dialog_log_and_filter_have_fixed_rows() {
    let mut view = sample();
    view.tab = CapTab::Hub;
    view.tabs = vec![
        "Skills 4 installed".into(),
        "Skill hub".into(),
        "Toolsets".into(),
        "Plugins".into(),
    ];
    view.rows = vec![CapListRow {
        name: "fixture-hub".into(),
        trust: "official".into(),
        source: "official".into(),
        description: "A shared skill.".into(),
        installed: true,
        ..Default::default()
    }];
    view.selected = 0;
    view.footer = "Page 1 of 2 · 25 skills".into();
    view.hints = "Enter preview  i install  / search  n/p page  r refresh  Esc close".into();
    let rows = screen(&view, 120, 40);
    assert_eq!(
        rows[1],
        " Skills 4 installed  [Skill hub]  Toolsets  Plugins"
    );
    assert_eq!(
        rows[3],
        " > fixture-hub                   official   official    A shared skill.  installed"
    );
    assert_eq!(rows[38], " Page 1 of 2 · 25 skills");
    assert_eq!(rows[39], format!(" {}", view.hints));

    view.tab = CapTab::Toolsets;
    view.footer.clear();
    view.rows = vec![CapListRow {
        name: "image_gen".into(),
        label: "Image generation".into(),
        marker: "[ ]".into(),
        tool_count: 3,
        platform: "telegram".into(),
        platform_label: "Telegram".into(),
        ..Default::default()
    }];
    view.hints = "Space on/off  Enter detail  / filter  Tab next tab  r refresh  Esc close".into();
    let rows = screen(&view, 120, 40);
    assert_eq!(
        rows[3],
        " > [ ] Image generation (image_gen)      3 tools    needs setup  · Telegram"
    );

    view.tab = CapTab::Plugins;
    view.rows = vec![CapListRow {
        name: "fixture-plugin".into(),
        marker: "[-]".into(),
        version: "1.2.0".into(),
        source: "yours".into(),
        server_count: 1,
        update_available: true,
        ..Default::default()
    }];
    view.hints = "Space on/off  i install  c catalog  x remove  a all  r refresh  Esc close".into();
    assert_eq!(
        screen(&view, 120, 40)[3],
        " > [-] fixture-plugin                1.2.0     yours    1 servers   update available"
    );
    view.catalog = true;
    view.rows = vec![CapListRow {
        name: "fixture-plugin".into(),
        label: "official".into(),
        installed: true,
        description: "A catalog plugin.".into(),
        ..Default::default()
    }];
    assert_eq!(
        screen(&view, 120, 40)[3],
        " > fixture-plugin                official    installed  A catalog plugin."
    );

    view.catalog = false;
    view.message = vec![
        "Remove fixture-plugin from profile fixture? This deletes its plugin folder. [y/N]".into(),
    ];
    view.hints = "y confirm  any other key cancels".into();
    assert_eq!(screen(&view, 120, 40)[38], format!(" {}", view.message[0]));
    view.message = (1..=10).map(|i| format!("message line {i}")).collect();
    let rows = screen(&view, 120, 40);
    assert_eq!(rows[31], " message line 1");
    assert_eq!(rows[38], " message line 8…");
    assert!(!rows.join("\n").contains("message line 9"));

    view.message.clear();
    view.detail_focus = true;
    view.detail = vec![
        "install failed".into(),
        "$HERMES_HOME/plugins/fixture-plugin".into(),
        "(Hermes sent no install log)".into(),
    ];
    view.detail_scroll = 1;
    assert_eq!(
        screen(&view, 80, 24)[3],
        " $HERMES_HOME/plugins/fixture-plugin"
    );
    view.detail_focus = false;
    view.input = Some("Filter: fixture".into());
    view.text_focus = true;
    view.hints = "Enter submit  Esc cancel".into();
    let rows = screen(&view, 80, 24);
    assert_eq!(rows[22], " Filter: fixture");
    assert_eq!(rows[23], " Enter submit  Esc cancel");
}

#[test]
fn hostile_and_secret_text() {
    let raw = json!({"plugins": [{
        "name":"fixture\u{001b}[2J\u{202e}plugin", "key":"fixture-plugin", "version":"1", "source":"user", "status":"enabled",
        "description":"/synthetic/hermes/plugins/fixture-plugin in /synthetic/user",
        "servers":[], "settings_schema":[{"key":"token", "label":"Access token", "type":"secret", "has_value":true, "value":"fixture-secret-value"}]
    }]}).to_string();
    let safe = redact_paths(&raw, "/synthetic/hermes", "/synthetic/user");
    let data = CapData::from_json(CapTab::Plugins, &serde_json::from_str(&safe).unwrap()).unwrap();
    let mut state = CapabilitiesState::new("fixture".into(), None, CapTab::Plugins);
    let effects = state.update(CapInput::Open(CapTab::Plugins), 0);
    let generation = effects
        .iter()
        .find_map(|effect| match effect {
            CapEffect::Fetch { generation, .. } => Some(*generation),
            _ => None,
        })
        .unwrap();
    state.update(
        CapInput::Loaded {
            tab: CapTab::Plugins,
            generation,
            result: Ok(data),
        },
        1,
    );
    state.update(CapInput::Key(KeyAction::Enter), 2);
    let rows = screen(&state.view(), 120, 40);
    let text = rows.join("\n");
    assert!(text.contains("Access token: set"), "{text}");
    assert!(!text.contains("fixture-secret-value"));
    assert!(!text.contains("/synthetic/hermes"));
    assert!(!text.contains("/synthetic/user"));
    assert!(!text.contains('\u{001b}'));
    assert!(!text.contains('\u{202e}'));
    assert!(text.contains("␛[2J"), "escape must be visible text: {text}");
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn five_hundred_rows_inside_budget() {
    let mut state = CapabilitiesState::new("fixture".into(), None, CapTab::Skills);
    let effects = state.update(CapInput::Open(CapTab::Skills), 0);
    let generation = effects
        .iter()
        .find_map(|effect| match effect {
            CapEffect::Fetch { generation, .. } => Some(*generation),
            _ => None,
        })
        .unwrap();
    let skills = (0..500)
        .map(|i| SkillRow {
            name: format!("fixture-skill-{i:03}"),
            description: "A synthetic skill.".into(),
            category: Some(format!("category-{:02}", i % 60)),
            enabled: i % 2 == 0,
            usage: i,
            provenance: Provenance::Bundled,
            folder: None,
            path: None,
        })
        .collect();
    state.update(
        CapInput::Loaded {
            tab: CapTab::Skills,
            generation,
            result: Ok(CapData::Skills(skills)),
        },
        1,
    );
    let area = Rect::new(0, 0, 120, 40);
    let mut buf = Buffer::empty(area);
    let mut samples = crate::stopwatch::Samples::default();
    for i in 0..200 {
        samples.time(|| {
            state.update(CapInput::Key(KeyAction::Down), i + 2);
            draw_capabilities(&state.view(), area, &mut buf);
        });
    }
    let (median, worst) = (samples.work_at(100), samples.most_work());
    assert!(median <= Duration::from_millis(2), "median {median:?}");
    assert!(worst <= Duration::from_millis(16), "worst {worst:?}");
    let fastest = samples.fastest();
    assert!(
        fastest <= Duration::from_millis(2),
        "every key waits: {fastest:?}"
    );
    for now_ms in 202..=2202 {
        assert!(
            state.update(CapInput::Tick, now_ms).is_empty(),
            "idle effect at {now_ms}"
        );
    }
}

#[test]
fn closing_restores_the_inline_view() {
    let (mut term, sink, mut vt) = rig(80, 24);
    let sections = live_view_sections(2);
    let live = LiveView {
        sections: sections
            .iter()
            .map(|section| section as &dyn LiveSection)
            .collect(),
    };
    term.draw_live(&live).unwrap();
    vt.absorb(&sink);
    let before = vt.rows();
    let cursor_before = vt.cursor();
    let mut state = CapabilitiesState::new("fixture".into(), None, CapTab::Skills);
    state.update(CapInput::Open(CapTab::Skills), 0);
    term.open_overlay().unwrap();
    term.draw_overlay(|area, buf| draw_capabilities(&state.view(), area, buf))
        .unwrap();
    vt.absorb(&sink);
    assert!(vt.alternate());
    let effects = state.update(CapInput::Key(KeyAction::Cancel), 1);
    assert!(effects.contains(&CapEffect::Dispose));
    assert!(!state.view().open);
    term.close_overlay().unwrap();
    term.draw_live(&live).unwrap();
    vt.absorb(&sink);
    assert_eq!(vt.rows(), before);
    assert_eq!(vt.cursor(), cursor_before);
    assert!(!vt.alternate());
}

fn web_toolset(enabled: bool) -> ToolsetRow {
    ToolsetRow {
        name: "web".into(),
        label: "Web".into(),
        description: "Search the network.".into(),
        platform: "cli".into(),
        platform_label: String::new(),
        enabled,
        configured: true,
        tools: vec!["search".into()],
    }
}

fn toolsets_state(enabled: bool) -> CapabilitiesState {
    let mut state = CapabilitiesState::new("fixture".into(), None, CapTab::Toolsets);
    let effects = state.update(CapInput::Open(CapTab::Toolsets), 0);
    let generation = effects
        .iter()
        .find_map(|effect| match effect {
            CapEffect::Fetch { generation, .. } => Some(*generation),
            _ => None,
        })
        .unwrap();
    state.update(
        CapInput::Loaded {
            tab: CapTab::Toolsets,
            generation,
            result: Ok(CapData::Toolsets(vec![web_toolset(enabled)])),
        },
        1,
    );
    state
}

fn toggle_web(state: &mut CapabilitiesState, enabled: bool) -> u64 {
    let effects = state.update(CapInput::Key(KeyAction::Toggle), 2);
    effects
        .iter()
        .find_map(|effect| match effect {
            CapEffect::ToggleToolset {
                op_id,
                name,
                enabled: target,
                ..
            } if name == "web" && *target == enabled => Some(*op_id),
            _ => None,
        })
        .expect("Space requests the selected toolset's new state")
}

fn message_rows(rows: &[String]) -> Vec<&str> {
    let rule = rows
        .iter()
        .rposition(|row| row.contains('─'))
        .expect("message separator");
    rows[rule + 1..rows.len() - 1]
        .iter()
        .map(|row| row.trim())
        .filter(|row| !row.is_empty())
        .collect()
}

#[test]
fn toolset_toggle_confirmation_is_one_visible_line_at_80_columns() {
    for enabled in [true, false] {
        let mut state = toolsets_state(!enabled);
        let op_id = toggle_web(&mut state, enabled);
        state.update(
            CapInput::WriteDone {
                op_id,
                result: Ok(WriteReceipt::default()),
            },
            3,
        );
        state.update(
            CapInput::ReadBack {
                op_id,
                result: Ok(CapData::Toolsets(vec![web_toolset(enabled)])),
            },
            4,
        );
        let rows = screen(&state.view(), 80, 24);
        let messages = message_rows(&rows);
        assert_eq!(messages.len(), 1, "one confirmation line, got {messages:?}");
        let text = messages[0].to_lowercase();
        assert!(
            text.contains("web"),
            "confirmation names the toolset: {text}"
        );
        let status = if enabled { "on" } else { "off" };
        assert!(
            text.split(|ch: char| !ch.is_alphanumeric())
                .any(|word| word == status),
            "confirmation names the saved state: {text}"
        );
        let new_or_resumed = text.contains("new") && text.contains("resum");
        let following_next_turn =
            text.contains("next turn") && (text.contains("follow") || text.contains("unpinned"));
        assert!(
            new_or_resumed || following_next_turn,
            "confirmation names when this saved configuration is adopted: {text}"
        );
        assert!(
            !text.contains("open sessions keep"),
            "resumed and profile-following sessions can adopt saved configuration: {text}"
        );
        assert!(
            state
                .view()
                .rows
                .iter()
                .any(|row| row.name == "web" && row.marker == if enabled { "[x]" } else { "[ ]" })
        );
    }
}

#[test]
fn toolset_write_failure_shows_reason_and_saved_state_at_80_columns() {
    for saved in [true, false] {
        let mut state = toolsets_state(saved);
        let op_id = toggle_web(&mut state, !saved);
        state.update(
            CapInput::WriteDone {
                op_id,
                result: Err(CapError::Rpc {
                    code: 5000,
                    message: "profile is read only".into(),
                    reason: None,
                    log: None,
                }),
            },
            3,
        );
        let rows = screen(&state.view(), 80, 24);
        assert!(
            message_rows(&rows)
                .iter()
                .any(|line| line.contains("profile is read only")),
            "{rows:?}"
        );
        let row = rows
            .iter()
            .find(|row| row.contains("Web"))
            .expect("saved toolset stays visible");
        let marker = if saved { "[x]" } else { "[ ]" };
        assert!(
            row.contains(marker),
            "failed write keeps saved state: {row}"
        );
    }
}

fn open_web_detail(state: &mut CapabilitiesState) {
    let effects = state.update(CapInput::Key(KeyAction::Enter), 5);
    let generation = effects
        .iter()
        .find_map(|effect| match effect {
            CapEffect::FetchDetail {
                tab: CapTab::Toolsets,
                generation,
                key,
                ..
            } if key == "web" => Some(*generation),
            _ => None,
        })
        .expect("Enter reads toolset detail");
    state.update(
        CapInput::DetailLoaded {
            tab: CapTab::Toolsets,
            generation,
            result: Ok("Search the network with the web toolset.".into()),
        },
        6,
    );
}

#[test]
fn toolset_enter_in_list_opens_detail_and_escape_preserves_existing_behavior() {
    let mut state = toolsets_state(false);
    let before = screen(&state.view(), 80, 24);
    assert!(state.view().hints.contains("Enter detail"));
    open_web_detail(&mut state);
    assert!(state.view().detail_focus);
    assert_ne!(screen(&state.view(), 80, 24), before);
    let effects = state.update(CapInput::Key(KeyAction::Cancel), 7);
    assert!(!state.view().detail_focus);
    assert!(state.view().open);
    assert!(!effects.contains(&CapEffect::Dispose));
    let effects = state.update(CapInput::Key(KeyAction::Cancel), 8);
    assert!(!state.view().open);
    assert!(effects.contains(&CapEffect::Dispose));
}

#[test]
fn toolset_detail_hint_names_enter_and_enter_has_a_visible_effect() {
    let mut state = toolsets_state(false);
    open_web_detail(&mut state);
    let hints = state.view().hints;
    assert!(
        hints.split("  ").any(|part| part.starts_with("Enter ")),
        "detail hint names Enter's action: {hints}"
    );
    let before = screen(&state.view(), 80, 24);
    state.update(CapInput::Key(KeyAction::Enter), 7);
    let after = screen(&state.view(), 80, 24);
    assert_ne!(
        after, before,
        "Enter visibly performs the action named by {hints}"
    );
}

fn plugin_with_an_update(status: Option<Vec<&str>>) -> CapabilitiesState {
    use talaria_core::capabilities::{
        PluginUpdate, PluginUpdateReply, Rights, UpdateLook, UpdateQuestion,
    };
    let data = json!({"plugins":[
        {"name":"notes","key":"notes","version":"1.0.0","source":"git","status":"enabled",
            "description":"Keeps notes.","folder":"notes","catalog_name":"notes",
            "catalog_tier":"community","catalog_version":"1.1.0"},
        {"name":"maps","key":"maps","version":"2.0.0","source":"git","status":"enabled",
            "description":"Draws maps.","folder":"maps"}
    ]});
    let data = CapData::from_json(CapTab::Plugins, &data).unwrap();
    let CapData::Plugins(rows) = data.clone() else {
        panic!("plugins were expected")
    };
    let mut state = CapabilitiesState::new("work".into(), None, CapTab::Plugins);
    state.update(CapInput::Open(CapTab::Plugins), 0);
    state.update(
        CapInput::Loaded {
            tab: CapTab::Plugins,
            generation: 1,
            result: Ok(data),
        },
        0,
    );
    state.update(CapInput::Key(KeyAction::Update), 1);
    let commit = |letter: &str| letter.repeat(40);
    let update = |name: &str, current: String, latest: String| PluginUpdate {
        name: name.into(),
        available: Some(current != latest),
        current,
        latest,
        ..PluginUpdate::default()
    };
    state.update(
        CapInput::UpdatesFound {
            tab: CapTab::Plugins,
            generation: 1,
            result: Ok(UpdateLook::Plugins {
                updates: vec![
                    update("notes", commit("a"), commit("b")),
                    update("maps", commit("c"), commit("c")),
                ],
                rows,
            }),
        },
        1,
    );
    state.update(CapInput::Key(KeyAction::Down), 2);
    if let Some(lines) = status {
        state.update(CapInput::Key(KeyAction::Update), 2);
        state.update(CapInput::Key(KeyAction::Confirm), 2);
        state.update(
            CapInput::WriteDone {
                op_id: 1,
                result: Ok(WriteReceipt {
                    update: Some(Box::new(PluginUpdateReply {
                        question: Some(UpdateQuestion::Rights {
                            lines: lines.into_iter().map(str::to_owned).collect(),
                            rights: Rights::default(),
                            sha: commit("b"),
                        }),
                        ..PluginUpdateReply::default()
                    })),
                    ..WriteReceipt::default()
                }),
            },
            3,
        );
    }
    state
}

#[test]
fn updates_stand_in_the_rows_at_both_widths() {
    let state = plugin_with_an_update(None);
    for cols in [60, 120] {
        let rows = screen(&state.view(), cols, 24);
        let row = |name: &str| {
            rows.iter()
                .find(|row| row.contains("[x]") && row.contains(name))
                .unwrap_or_else(|| panic!("{cols}: {rows:#?}"))
        };
        assert!(
            row("notes").ends_with("update: 1.1.0 (bbbbbbb)"),
            "{rows:#?}"
        );
        assert!(row("maps").ends_with("up to date"), "{rows:#?}");
        // The keys that change something and the way out fit at both widths.
        let hints = rows.last().unwrap();
        for hint in ["x remove", "u updates", "Esc close"] {
            assert!(hints.contains(hint), "{hints}");
        }
        assert!(!hints.contains('…'), "{hints}");
    }
}

#[test]
fn a_question_is_whole_and_a_long_one_scrolls() {
    use talaria_tui::{
        capabilities::route_capabilities_in_area,
        keys::{KeyChord, KeyContext, KeyMap},
    };
    let mut state = plugin_with_an_update(Some(vec!["tools: notes_write"]));
    for cols in [60, 120] {
        let text = screen(&state.view(), cols, 24)
            .iter()
            .map(|row| row.trim())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            text.contains("wants more rights. Press y to allow them and update"),
            "{text}"
        );
        assert!(text.contains("+ tools: notes_write"), "{text}");
        assert!(text.contains("y confirm  any other key cancels"), "{text}");
    }
    // Any key that does not scroll keeps the old version.
    state.update(CapInput::Key(KeyAction::Cancel), 4);
    assert!(!state.view().dialog);

    let many: Vec<String> = (1..=30).map(|i| format!("tools: number_{i}")).collect();
    let mut state = plugin_with_an_update(Some(many.iter().map(String::as_str).collect()));
    let area = Rect::new(0, 0, 60, 24);
    let shown = |state: &CapabilitiesState| screen(&state.view(), 60, 24).join("\n");
    let first = shown(&state);
    assert!(first.contains("The new version of notes"), "{first}");
    assert!(first.contains("more lines") && !first.contains("number_30"));
    let press = |state: &mut CapabilitiesState, chord: &str| {
        let key = KeyChord::parse(chord, KeyContext::Capabilities)
            .unwrap()
            .to_key();
        let theme = talaria_tui::theme::surfaces::ViewStyles::default();
        let input =
            route_capabilities_in_area(&state.view(), &KeyMap::defaults(), &key, area, &theme)
                .unwrap();
        state.update(input, 5)
    };
    for _ in 0..40 {
        assert_eq!(press(&mut state, "down"), []);
    }
    let last = shown(&state);
    assert!(last.contains("number_30"), "{last}");
    assert!(last.contains("Up shows the lines before"), "{last}");
    assert!(state.view().dialog, "scrolling is no answer");
    let effects = press(&mut state, "y");
    assert!(effects.iter().any(|effect| matches!(
        effect,
        CapEffect::UpdatePlugin {
            accept_rights: true,
            ..
        }
    )));
}

#[test]
fn equal_names_are_told_apart_at_both_widths() {
    let row = |category: &str| SkillRow {
        name: "twin".into(),
        description: "One of two.".into(),
        category: Some(category.into()),
        enabled: true,
        usage: 0,
        provenance: Provenance::Local,
        folder: Some("twin".into()),
        path: None,
    };
    let mut state = CapabilitiesState::new("work".into(), None, CapTab::Skills);
    state.update(CapInput::Open(CapTab::Skills), 0);
    state.update(
        CapInput::Loaded {
            tab: CapTab::Skills,
            generation: 1,
            result: Ok(CapData::Skills(vec![row("alpha"), row("beta")])),
        },
        0,
    );
    for cols in [60, 120] {
        let rows = screen(&state.view(), cols, 24);
        for category in ["alpha", "beta"] {
            assert!(
                rows.iter()
                    .any(|row| row.contains("[x] twin") && row.contains(category)),
                "{rows:#?}"
            );
        }
    }
}

#[test]
fn the_header_names_the_source_of_a_search_at_both_widths() {
    let view = CapView {
        title: "Capabilities · profile default · search in Official catalog".into(),
        open: true,
        ..CapView::default()
    };
    assert_eq!(screen(&view, 60, 24)[0], view.title);
    assert_eq!(
        screen(&view, 120, 24)[0],
        format!("Keyboard only · {}", view.title)
    );
}
