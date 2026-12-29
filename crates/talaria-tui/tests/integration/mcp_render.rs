use crate::support;

use ratatui::{buffer::Buffer, layout::Rect};
use talaria_core::mcp::{CardView, FieldView, McpTab, McpView, SecretSlot};
use talaria_tui::mcp::draw_mcp;

fn blank_view() -> McpView {
    McpView {
        title: "MCP servers · profile fixture".into(),
        tab: McpTab::Servers,
        catalogue: true,
        banner: None,
        filter: String::new(),
        placeholder: None,
        rows: vec![],
        selected: None,
        status_line: None,
        card: None,
        pending_line: None,
        notice: None,
        footer: "Enter tools · Esc close".into(),
        secret_focus: None,
        page: None,
    }
}

fn screen(view: &McpView, width: u16, height: u16) -> Vec<String> {
    use support::{ByteSink, Vt, probe};
    use talaria_tui::terminal::{InlineTerminal, RestoreLink};
    let sink = ByteSink::default();
    let mut terminal = InlineTerminal::new(
        sink.clone(),
        (width, height),
        2,
        probe(false, false, Some((0, height - 1))),
        RestoreLink::detached(),
    )
    .unwrap();
    let mut vt = Vt::new(width, height);
    vt.absorb(&sink);
    terminal.open_overlay().unwrap();
    vt.absorb(&sink);
    terminal
        .draw_overlay(|area, buf| draw_mcp(view, &|_| 0, area, buf))
        .unwrap();
    vt.absorb(&sink);
    vt.rows()
}

#[test]
fn servers_footer_keeps_escape_when_other_actions_do_not_fit() {
    let state = talaria_core::mcp::McpState::default();
    let view = talaria_core::mcp::view(&state, std::time::Instant::now());
    for (width, height) in [(100, 36), (80, 24), (40, 16)] {
        let rows = screen(&view, width, height);
        let footer = &rows[usize::from(height - 1)];
        assert!(footer.ends_with("Esc close"), "{width}: {footer}");
        assert!(footer.starts_with("Enter tools"), "{width}: {footer}");
    }
}

#[test]
fn tabs_snapshots() {
    for (width, height) in [(120, 40), (80, 24)] {
        for placeholder in [
            "Loading…",
            "No MCP servers in profile fixture yet. Ctrl+N adds one; Tab opens Hermes's catalogue.",
            "Could not load servers.",
        ] {
            let mut view = blank_view();
            view.placeholder = Some(placeholder.into());
            let rows = screen(&view, width, height);
            assert!(rows[0].starts_with("MCP servers · profile fixture"));
            assert!(rows[0].contains("[Servers]"));
            assert!(
                rows[3].contains(placeholder)
                    || (width == 80
                        && rows[3].starts_with(&placeholder[..placeholder.len().min(20)]))
            );
            view.tab = McpTab::Catalogue;
            view.placeholder = Some("Loading…".into());
            assert!(screen(&view, width, height)[0].contains("[Catalogue]"));
        }
    }
}

#[test]
fn cards_snapshots() {
    for (title, footer) in [
        ("example", "c copy command · Esc back"),
        (
            "Add an MCP server",
            "Tab next field · ←→ choose · Ctrl+S save · Esc discard",
        ),
        ("Install example?", "Enter install · Esc cancel"),
        ("Remove example?", "y remove · n cancel"),
        ("Apply changes?", "y apply · n cancel"),
        ("API key for example", "Enter save · Esc cancel"),
        (
            "Sign in to example",
            "o open link · c copy link · p paste the browser's address · Esc cancel",
        ),
        ("Paste the browser's address", "Enter send · Esc back"),
    ] {
        let mut view = blank_view();
        view.card = Some(CardView {
            title: title.into(),
            lines: vec!["Example text".into()],
            fields: vec![],
            footer: footer.into(),
        });
        let rows = screen(&view, 50, 24).join("\n");
        assert!(rows.contains(title));
        assert!(rows.contains("Example text"));
        assert!(rows.contains(footer.split_whitespace().next().unwrap()));
    }
}

#[test]
fn layout_matches_specification() {
    let mut view = blank_view();
    view.rows = vec![talaria_core::mcp::RowView {
        name: "deepwiki".into(),
        kind: "remote".into(),
        label: "connected · 3 tools · test ok, 3 tools".into(),
    }];
    view.selected = Some(0);
    view.pending_line = Some("Saved for new sessions. This one uses it after Ctrl+Y.".into());
    view.notice = Some("deepwiki works: 3 tools, 0 prompts, 0 resources.".into());
    let rows = screen(&view, 120, 40);
    let title = "MCP servers · profile fixture";
    let tabs = "[Servers]  Catalogue";
    assert_eq!(
        rows[0],
        format!(
            "{title}{}{tabs}",
            " ".repeat(120 - title.chars().count() - tabs.chars().count())
        )
    );
    assert_eq!(rows[1], "─".repeat(120));
    assert_eq!(rows[2], "Keyboard only · type to filter");
    assert!(rows[3].starts_with("› deepwiki"));
    assert!(rows[3].contains("remote"));
    assert_eq!(rows[37], view.pending_line.unwrap());
    assert_eq!(rows[38], view.notice.unwrap());
    assert_eq!(rows[39], view.footer);
    let mut catalogue = blank_view();
    catalogue.tab = McpTab::Catalogue;
    catalogue.filter = "deep".into();
    catalogue.status_line = Some("66 servers in Hermes's catalogue".into());
    catalogue.footer = "Enter install · Tab servers · Ctrl+R reload · Esc close".into();
    let rows = screen(&catalogue, 120, 40);
    let tabs = "Servers  [Catalogue]";
    assert_eq!(
        rows[0],
        format!(
            "{title}{}{tabs}",
            " ".repeat(120 - title.chars().count() - tabs.chars().count())
        )
    );
    assert_eq!(rows[1], "─".repeat(120));
    assert_eq!(rows[2], "Keyboard only · filter: deep");
    assert_eq!(rows[36], "66 servers in Hermes's catalogue");
    assert_eq!(rows[37], "");
    assert_eq!(rows[38], "");
    assert_eq!(rows[39], catalogue.footer);
}

#[test]
fn opens_without_waiting_and_idles() {
    use std::time::{Duration, Instant};
    use talaria_core::mcp::{McpInput, McpOpen, McpState, next_deadline, update, view};
    let now = Instant::now();
    let mut state = McpState::default();
    update(
        &mut state,
        McpInput::Open {
            open: McpOpen::Tab(McpTab::Servers),
            profile_name: "fixture".into(),
            connected: true,
            over_ssh: false,
            foreground: None,
        },
        now,
    );
    let current = view(&state, now);
    assert!(
        current
            .text_lines()
            .iter()
            .any(|line| line.contains("Loading…"))
    );
    assert!(next_deadline(&state).is_none());
    let area = Rect::new(0, 0, 120, 40);
    let mut buffer = Buffer::empty(area);
    draw_mcp(&current, &|_| 0, area, &mut buffer);
    let mut draws = crate::stopwatch::Samples::default();
    for _ in 0..20 {
        draws.time(|| draw_mcp(&current, &|_| 0, area, &mut buffer));
    }
    assert!(draws.work_at(10) < Duration::from_millis(50));
    assert!(draws.fastest() < Duration::from_millis(50));
}

#[test]
fn secret_fields_draw_bullets_only() {
    let view = McpView {
        title: "MCP servers · profile fixture".into(),
        tab: McpTab::Servers,
        catalogue: true,
        banner: None,
        filter: String::new(),
        placeholder: None,
        rows: vec![],
        selected: None,
        status_line: None,
        card: Some(CardView {
            title: "API key".into(),
            lines: vec![],
            fields: vec![FieldView {
                label: "Key".into(),
                text: String::new(),
                secret: Some(SecretSlot::KeyValue),
                error: None,
                warning: None,
                focused: true,
            }],
            footer: String::new(),
        }),
        pending_line: None,
        notice: None,
        footer: String::new(),
        secret_focus: Some(SecretSlot::KeyValue),
        page: None,
    };
    let area = Rect::new(0, 0, 120, 40);
    let mut buffer = Buffer::empty(area);
    draw_mcp(&view, &|_| 45, area, &mut buffer);
    let rendered: String = buffer.content().iter().map(|cell| cell.symbol()).collect();
    assert!(rendered.contains(&"•".repeat(40)));
    assert!(rendered.contains('…'));
    assert!(!rendered.contains(&"•".repeat(41)));
}

#[test]
fn the_labels_of_mcp_follow_the_key_map() {
    use std::collections::BTreeMap;
    use talaria_core::mcp::KeyLabels;
    use talaria_tui::{keys::KeyMap, mcp::key_labels};
    assert_eq!(key_labels(&KeyMap::defaults()), KeyLabels::default());
    let entries: BTreeMap<String, Vec<String>> = [
        ("mcp_save", vec!["f8"]),
        ("mcp_reload", vec!["alt+r", "f5"]),
        ("mcp_add", vec![]),
        ("mcp_copy", vec!["y"]),
    ]
    .into_iter()
    .map(|(name, keys)| (name.into(), keys.into_iter().map(str::to_owned).collect()))
    .collect();
    let (map, notices) = KeyMap::from_entries(&entries);
    assert!(notices.is_empty(), "{notices:?}");
    let expected = KeyLabels {
        save: Some("F8".into()),
        reload: Some("Alt+R".into()),
        add: None,
        copy: Some("y".into()),
        ..KeyLabels::default()
    };
    assert_eq!(key_labels(&map), expected);
}

#[test]
fn keymap_defaults_for_mcp() {
    use std::collections::BTreeMap;
    use talaria_tui::keys::{Action, KeyMap};
    let (map, _) = KeyMap::from_entries(&BTreeMap::new());
    for (name, chord) in [
        ("mcp_next_tab", "Tab"),
        ("mcp_prev_tab", "Shift+Tab"),
        ("mcp_reload", "Ctrl+R"),
        ("mcp_add", "Ctrl+N"),
        ("mcp_test", "Ctrl+T"),
        ("mcp_toggle", "Ctrl+E"),
        ("mcp_tools_all", "Ctrl+A"),
        ("mcp_set_key", "Ctrl+K"),
        ("mcp_sign_in", "Ctrl+O"),
        ("mcp_remove", "Ctrl+D"),
        ("mcp_apply", "Ctrl+Y"),
        ("mcp_save", "Ctrl+S"),
        ("mcp_open_link", "o"),
        ("mcp_copy", "c"),
        ("mcp_paste_redirect", "p"),
    ] {
        let action =
            Action::from_config_name(name).unwrap_or_else(|| panic!("missing action {name}"));
        assert!(
            map.chords(action)
                .iter()
                .any(|key| key.label().eq_ignore_ascii_case(chord)),
            "{name}"
        );
    }
}

fn page_view(state: &talaria_core::mcp::McpState) -> McpView {
    talaria_core::mcp::view(state, std::time::Instant::now())
}

/// The page of a server with sixty tools, two of them off, in a pretended conversation with Hermes.
fn page() -> talaria_core::mcp::McpState {
    use serde_json::json;
    use talaria_core::mcp::{McpEffect, McpInput, McpKey, McpOpen, McpState, update};
    let now = std::time::Instant::now();
    let row = json!({"name":"books","transport":"stdio","command":"python3","args":["server.py"],
        "env":[],"enabled":true,"source":"config","tools":{"exclude":["tool_01","old_*"]}});
    let servers = || vec![serde_json::from_value(row.clone()).unwrap()];
    let tools: Vec<_> = (0..60)
        .map(|n| json!({"name":format!("tool_{n:02}"),"description":format!("Does the thing number {n} for a shelf of books.")}))
        .collect();
    let mut state = McpState::default();
    let mut send = |input| update(&mut state, input, now);
    send(McpInput::Open {
        open: McpOpen::Tab(McpTab::Servers),
        profile_name: "fixture".into(),
        connected: true,
        over_ssh: false,
        foreground: None,
    });
    send(McpInput::CatalogLoaded(Ok(vec![])));
    send(McpInput::ListLoaded(Ok(servers())));
    send(McpInput::Key(McpKey::Enter));
    let effects = send(McpInput::Tested {
        name: "books".into(),
        result: Ok(
            serde_json::from_value(json!({"ok":true,"tools":tools,"oauth_needed":false})).unwrap(),
        ),
    });
    let [McpEffect::ReadTools { turn, .. }] = effects.as_slice() else {
        panic!("a test is followed by a read: {effects:?}");
    };
    send(McpInput::ToolsRead {
        name: "books".into(),
        turn: *turn,
        own: None,
        result: Ok(servers()),
    });
    state
}

fn press(state: &mut talaria_core::mcp::McpState, key: talaria_core::mcp::McpKey) {
    use talaria_core::mcp::{McpInput, update};
    update(state, McpInput::Key(key), std::time::Instant::now());
}

#[test]
fn a_page_shows_the_marks_and_reaches_the_last_tool_at_every_width() {
    use talaria_core::mcp::McpKey;
    for (width, height) in [(120, 40), (60, 24), (60, 12)] {
        let mut state = page();
        press(&mut state, McpKey::Char(' '));
        let rows = screen(&page_view(&state), width, height);
        assert!(rows[0].starts_with("books"), "{}", rows[0]);
        assert!(rows[0].ends_with("59 → 58 of 60 tools on · 1 change waits"));
        assert!(!rows.join("\n").to_lowercase().contains("catalogue"));
        let first = rows
            .iter()
            .find(|row| row.starts_with("› "))
            .expect("the cursor is on the screen");
        assert!(first.starts_with("› ● on → off tool_00"), "{first}");
        assert!(first.contains("Does the thing"), "{first}");
        let footer = rows.last().unwrap();
        assert!(footer.starts_with("Space on/off · Ctrl+S save"), "{footer}");
        assert!(footer.ends_with("Esc back"), "{footer}");
        if height > 12 {
            assert!(
                rows.iter()
                    .any(|row| row.starts_with("  ○ off      tool_01"))
            );
            assert!(
                rows.iter()
                    .any(|row| row.contains("all except: tool_01, old_*"))
            );
        }
        press(&mut state, McpKey::End);
        press(&mut state, McpKey::Up);
        let rows = screen(&page_view(&state), width, height);
        assert!(
            rows.iter()
                .any(|row| row.starts_with("› ● on       tool_59")),
            "{rows:#?}"
        );
        press(&mut state, McpKey::Down);
        let rows = screen(&page_view(&state), width, height);
        assert!(rows.iter().any(|row| row.starts_with("› · kept     old_*")));
    }
}

#[test]
fn a_mark_has_its_own_colour() {
    use ratatui::style::{Color, Modifier};
    let mut state = page();
    press(&mut state, talaria_core::mcp::McpKey::Char(' '));
    let area = Rect::new(0, 0, 120, 40);
    let mut buffer = Buffer::empty(area);
    draw_mcp(&page_view(&state), &|_| 0, area, &mut buffer);
    let style = |name: &str| {
        let row = (0..area.height)
            .find(|y| {
                let text: String = (13..26).map(|x| buffer[(x, *y)].symbol()).collect();
                text.trim() == name
            })
            .unwrap();
        buffer[(2, row)].style()
    };
    assert_eq!(style("tool_00").fg, Some(Color::Yellow));
    assert_eq!(style("tool_02").fg, Some(Color::Green));
    assert!(style("tool_01").add_modifier.contains(Modifier::DIM));
}

#[test]
fn a_long_answer_is_readable_at_sixty_columns() {
    let mut view = blank_view();
    view.catalogue = false;
    view.notice = Some("Not saved. Your changes are still here. Hermes says: Cannot save tools: this Hermes installation is managed by NixOS.\nUse your package manager to upgrade or reinstall Hermes.".into());
    let rows = screen(&view, 60, 24);
    assert_eq!(rows[0], "MCP servers · profile fixture");
    let text = rows[19..23].join(" ");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(text.starts_with("Not saved."), "{rows:#?}");
    assert!(
        text.ends_with("Use your package manager to upgrade or reinstall Hermes."),
        "{rows:#?}"
    );
}

/// The page after a tool was switched and saved.
fn saved_page() -> talaria_core::mcp::McpState {
    use serde_json::json;
    use talaria_core::mcp::{McpAction, McpEffect, McpInput, McpKey, update};
    let now = std::time::Instant::now();
    let mut state = page();
    press(&mut state, McpKey::Char(' '));
    let mut tools = json!({"exclude":["tool_01","old_*"]});
    let mut effects = update(
        &mut state,
        McpInput::Key(McpKey::Action(McpAction::Save)),
        now,
    );
    // Read the filter, write it, and read it again.
    while let Some(effect) = effects.pop() {
        let answer = match effect {
            McpEffect::ReadTools { name, turn, .. } => McpInput::ToolsRead {
                result: Ok(vec![
                    serde_json::from_value(json!({"name":name,"transport":"stdio",
                        "command":"python3","args":["server.py"],"env":[],"enabled":true,
                        "source":"config","tools":tools}))
                    .unwrap(),
                ]),
                name,
                turn,
                own: None,
            },
            McpEffect::SaveTools { name, .. } => {
                tools = json!({"exclude":["tool_00","tool_01","old_*"]});
                McpInput::ToolsSaved {
                    name,
                    result: Ok(()),
                }
            }
            other => panic!("{other:?}"),
        };
        effects = update(&mut state, answer, now);
    }
    assert!(state.pending_changes());
    state
}

#[test]
fn a_save_is_told_once_and_whole_at_sixty_columns() {
    let state = saved_page();
    for width in [60, 84, 120] {
        let rows = screen(&page_view(&state), width, 24);
        assert!(rows[0].ends_with("58 of 60 tools on"), "{}", rows[0]);
        let told: Vec<_> = rows
            .iter()
            .filter(|row| row.contains("Saved") || row.contains("session"))
            .collect();
        assert_eq!(
            told,
            ["Saved for new sessions. This one uses it after Ctrl+Y."],
            "{rows:#?}"
        );
    }
}

/// The question is narrower than the page. What is left of the rows beside it reads as a part of it.
#[test]
fn nothing_of_the_page_stands_beside_a_question() {
    use talaria_core::mcp::{McpAction, McpInput, McpKey, update};
    let mut state = saved_page();
    let now = std::time::Instant::now();
    update(
        &mut state,
        McpInput::Key(McpKey::Action(McpAction::Apply)),
        now,
    );
    let reply = serde_json::json!({"status": "confirm_required", "message": "Reload?"});
    update(
        &mut state,
        McpInput::Reloaded(Ok(serde_json::from_value(reply).unwrap())),
        now,
    );
    for (width, height) in [(60, 24), (84, 26), (120, 40)] {
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);
        draw_mcp(&page_view(&state), &|_| 0, area, &mut buffer);
        let row = |y: u16| -> String { (0..width).map(|x| buffer[(x, y)].symbol()).collect() };
        let find = |corner: &str| (0..height).find(|y| row(*y).contains(corner)).unwrap();
        for y in find("┌")..=find("└") {
            let row = row(y);
            assert!(row.trim().starts_with(['┌', '│', '└']), "{width}: {row}");
            assert!(row.trim().ends_with(['┐', '│', '┘']), "{width}: {row}");
        }
        // The rest of the page is still there.
        assert!(row(0).starts_with("books"));
        assert!((0..height).any(|y| row(y).contains("tool_")), "{width}");
    }
}
