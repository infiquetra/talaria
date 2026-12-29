//! Read the final cells after overlays, inlined styles and selection fills have been applied.
use crate::view_colours_support as support;
use ratatui::{
    buffer::{Buffer, Cell},
    style::{Color, Modifier, Style},
};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use talaria_app::theme_file::{BUILTIN_THEMES, Base, builtin};
use talaria_tui::theme::{self, ColorDepth, DepthSource, Polarity, PolaritySource, Rgb, color};

#[test]
fn homebrew_uses_the_reference_greens_for_the_draft_and_distinct_inks_for_focus() {
    let resolved = support::resolve(Some(&builtin("homebrew").unwrap()));
    let frames = support::fixtures(&resolved);
    for (frame, text, expected) in [
        ("composer", "Inspect the fixture", Color::Rgb(0, 255, 0)),
        ("composer", "╭", Color::Rgb(0, 153, 0)),
        ("tool", "Shell", Color::Rgb(125, 211, 252)),
        ("picker", "> Example model", Color::Rgb(74, 222, 128)),
    ] {
        let frame = frames.iter().find(|f| f.name == frame).unwrap();
        assert_eq!(support::at_text(&frame.buffer, text).fg, expected);
    }
}

#[test]
fn homebrew_distinguishes_the_planning_roles_and_fills_the_focused_card() {
    let resolved = support::resolve(Some(&builtin("homebrew").unwrap()));
    for (token, ink) in [
        ("workflow.plan.assignment", Color::Rgb(125, 211, 252)),
        ("workflow.plan.join", Color::Rgb(214, 214, 0)),
        ("workflow.plan.reference", Color::Rgb(214, 92, 255)),
    ] {
        assert_eq!(resolved.elements[token].fg, Some(ink));
    }
    let focus = resolved.elements["workflow.plan.focused"];
    assert!(
        focus
            .add_modifier
            .contains(ratatui::style::Modifier::REVERSED)
    );
    assert_eq!(focus.fg, Some(Color::Rgb(57, 255, 20)));
    assert_eq!(focus.bg, Some(Color::Rgb(30, 30, 30)));
}

#[test]
fn homebrew_uses_the_reference_purples_in_inline_and_workspace_cells() {
    use ratatui::{
        buffer::Buffer,
        layout::Rect,
        widgets::{Paragraph, Widget},
    };
    use serde_json::json;
    use talaria_core::{
        layout::PanelVisibility,
        session::{AssistantCell, Cell, CellId, ToolCell, ToolStatus},
    };
    use talaria_tui::{
        history::{CellLines, PlainCellLines},
        live::LiveView,
        pager::{Details, TranscriptEntry},
        status::{Connection, StatusInputs, StatusSection},
        theme::cells::ThemedCells,
        tool_cell::{Detail, ToolCellLines, ToolRenderOptions},
        workspace::{self, WorkspaceView},
    };

    let file = builtin("homebrew").unwrap();
    let resolved = support::resolve(Some(&file));
    let theme = &resolved.theme;
    let status_inputs = StatusInputs {
        connection: Connection::Connected,
        model: Some("provider/example-model".into()),
        reasoning_effort: Some("medium".into()),
        hivecode: true,
        ..StatusInputs::default()
    };
    let status = StatusSection::new(&status_inputs, None, &theme.status).in_conversation();
    let footer = LiveView {
        sections: vec![&status],
    };
    let assistant = Cell::Assistant(AssistantCell {
        id: CellId::new(1),
        text: "Ordinary **strong** and *emphasis* beside `code`.".into(),
        sealed: true,
        interim: false,
        transformed: false,
    });
    let shell = Cell::Tool(ToolCell {
        id: CellId::new(2),
        tool_id: "fixture".into(),
        name: "terminal".into(),
        context: None,
        args: Some(json!({"command": r"printf 'left|right' | head && echo \; > out # |comment"})),
        labels: vec![],
        status: ToolStatus::Succeeded,
        progress: None,
        summary: None,
        result: None,
        diff: None,
        duration_s: None,
        folder: None,
        approval_origin: None,
    });
    let tool_renderer = |detail| {
        ToolCellLines::new(
            Box::new(PlainCellLines),
            ToolRenderOptions {
                width: 120,
                theme: theme.tool.clone(),
                color: theme.color,
                detail,
                expand_hint: None,
                elapsed: None,
            },
        )
        .in_conversation()
    };
    let area = Rect::new(0, 0, 120, 24);
    let mut inline = Buffer::empty(area);
    let cells = ThemedCells {
        theme,
        transcript_key: None,
    };
    let mut lines = cells.lines(&assistant, area.width);
    lines.extend(tool_renderer(Detail::Compact).lines(&shell, area.width));
    Paragraph::new(lines).render(area, &mut inline);
    status.render_into(Rect::new(0, 23, area.width, 1), &mut inline);

    let mut workspace_buffer = Buffer::empty(area);
    workspace::draw_with_theme(
        &WorkspaceView {
            entries: &[
                TranscriptEntry::Cell(&assistant),
                TranscriptEntry::Cell(&shell),
            ],
            details: Details::Expanded,
            panel: PanelVisibility::Hidden,
            checklist: None,
            checklist_expanded: false,
            menu: workspace::menu::MenuState::hidden(),
            footer: &footer,
            work: None,
        },
        area,
        &mut workspace_buffer,
        &tool_renderer(Detail::Full),
        &theme.views,
    );
    let goal_purple = Color::Rgb(178, 0, 178);
    let text_purple = Color::Rgb(214, 92, 255);
    let black = Color::Rgb(0, 0, 0);
    for (buffer, background) in [(&inline, Color::Reset), (&workspace_buffer, black)] {
        for text in ["example-model", "medium"] {
            let cell = support::at_text(buffer, text);
            assert_eq!((cell.fg, cell.bg), (goal_purple, background), "{text}");
            assert!(cell.modifier.contains(ratatui::style::Modifier::BOLD));
        }
        for text in ["strong", "emphasis", "| head", "&&", "> out"] {
            assert_eq!(support::at_text(buffer, text).fg, text_purple, "{text}");
        }
        for text in ["|right", "; >", "|comment"] {
            assert_ne!(support::at_text(buffer, text).fg, text_purple, "{text}");
        }
        assert_eq!(
            support::at_text(buffer, "hyper").fg,
            Color::Rgb(125, 211, 252)
        );
    }
    // The sampled status ink is intentionally darker than the transcript's purple on black.
    assert!(color::contrast_ratio(Rgb(178, 0, 178), Rgb(0, 0, 0)) >= 3.5);
}

#[test]
fn homebrew_status_purple_respects_terminal_color_depth() {
    use ratatui::{buffer::Buffer, layout::Rect};
    use talaria_tui::status::{Connection, StatusInputs, StatusSection};

    let file = builtin("homebrew").unwrap();
    let inputs = StatusInputs {
        connection: Connection::Connected,
        model: Some("example-model".into()),
        reasoning_effort: Some("medium".into()),
        ..StatusInputs::default()
    };
    for depth in [ColorDepth::Ansi256, ColorDepth::Ansi16, ColorDepth::None] {
        let resolved = theme::resolve_with_theme_file(
            &support::inputs((depth, DepthSource::Config)),
            Some(&file),
        );
        let area = Rect::new(0, 0, 80, 1);
        let mut buffer = Buffer::empty(area);
        StatusSection::new(&inputs, None, &resolved.theme.status)
            .in_conversation()
            .render_into(area, &mut buffer);
        let expected = resolved.elements["status.model"].fg.unwrap_or(Color::Reset);
        assert_eq!(support::at_text(&buffer, "example-model").fg, expected);
        assert_eq!(support::at_text(&buffer, "medium").fg, expected);
    }
}

/// One built-in theme on one kind of terminal.
struct Look {
    id: &'static str,
    depth: ColorDepth,
    polarity: Polarity,
    default_fg: Rgb,
    default_bg: Rgb,
    /// The style of a selected row.
    selected: Style,
}

/// Draw every screen in every built-in theme, at every colour depth.
fn every_look(mut check: impl FnMut(&Look, Vec<support::Fixture>)) {
    support::warm_syntax();
    for id in BUILTIN_THEMES {
        let file = builtin(id).unwrap();
        let dark = file.extends != Base::Light;
        for (depth, dark) in [
            ColorDepth::TrueColor,
            ColorDepth::Ansi256,
            ColorDepth::Ansi16,
            ColorDepth::None,
        ]
        .into_iter()
        .map(|depth| (depth, dark))
        .chain((file.extends == Base::Terminal).then_some((ColorDepth::TrueColor, false)))
        {
            let mut inputs = support::inputs((depth, DepthSource::Config));
            let polarity = if dark {
                Polarity::Dark
            } else {
                Polarity::Light
            };
            inputs.polarity = (polarity, PolaritySource::Config);
            let resolved = theme::resolve_with_theme_file(&inputs, Some(&file));
            let canvas = resolved.elements["transcript.background"];
            // Terminal delegates its named colours to the emulator. The other themes own
            // their canvas. Inline frames here run on a terminal matching that canvas.
            let default_fg = canvas.fg.and_then(color::rgb_of).unwrap_or(if dark {
                Rgb(229, 229, 229)
            } else {
                Rgb(0, 0, 0)
            });
            let default_bg = canvas.bg.and_then(color::rgb_of).unwrap_or(if dark {
                Rgb(0, 0, 0)
            } else {
                Rgb(255, 255, 255)
            });
            let mut fixtures = support::fixtures(&resolved);
            fixtures.extend(crate::theme_scenarios::fixtures(&resolved));
            fixtures.extend(crate::theme_tabs::fixtures(&resolved));
            let look = Look {
                id,
                depth,
                polarity,
                default_fg,
                default_bg,
                selected: resolved.elements["list.selected"],
            };
            check(&look, fixtures);
        }
    }
}

#[test]
fn builtins_keep_visible_text_and_structure_legible() {
    let mut failures = BTreeSet::new();
    let mut original_text = BTreeMap::new();
    every_look(|look, fixtures| {
        let Look { id, depth, .. } = *look;
        let mut lowest = [f64::INFINITY; 2];
        for frame in fixtures {
            assert!(
                frame
                    .buffer
                    .content
                    .iter()
                    .any(|cell| !cell.symbol().trim().is_empty()),
                "{} blank",
                frame.name
            );
            if depth == ColorDepth::TrueColor {
                let visible = support::text(&frame.buffer);
                let original = original_text
                    .entry(frame.name)
                    .or_insert_with(|| visible.clone());
                assert_eq!(
                    original, &visible,
                    "{id}: {} changed screen content",
                    frame.name
                );
            }
            let mut checked = HashSet::new();
            for cell in &frame.buffer.content {
                let glyph = cell.symbol();
                if glyph.trim().is_empty() {
                    continue;
                }
                let structural = support::is_chrome(glyph) || glyph == "▎";
                if !checked.insert((cell.fg, cell.bg, cell.underline_color, structural)) {
                    continue;
                }
                let fg = color::rgb_of(cell.fg).unwrap_or(look.default_fg);
                let bg = color::rgb_of(cell.bg).unwrap_or(look.default_bg);
                let ratio = color::contrast_ratio(fg, bg);
                let minimum = &mut lowest[usize::from(structural)];
                *minimum = minimum.min(ratio);
                if depth == ColorDepth::None {
                    assert_eq!(
                        (cell.fg, cell.bg, cell.underline_color),
                        (Color::Reset, Color::Reset, Color::Reset),
                        "{id} {} {glyph}",
                        frame.name
                    );
                } else if ratio < if structural { 3.0 } else { 4.5 } {
                    failures.insert(format!(
                        "{id} {depth:?} {} {glyph:?} {} on {} {ratio:.2}",
                        frame.name,
                        fg.hex(),
                        bg.hex()
                    ));
                }
            }
        }
        if depth != ColorDepth::None {
            println!(
                "{id} {depth:?} {:?}: text {:.2}:1, structure {:.2}:1",
                look.polarity, lowest[0], lowest[1]
            );
        }
    });
    assert!(
        failures.is_empty(),
        "{}",
        failures.into_iter().collect::<Vec<_>>().join("\n")
    );
}

/// The colour that a cell is filled with on the screen, and the one of its text.
fn painted(cell: &Cell, look: &Look) -> (Rgb, Rgb) {
    let fg = color::rgb_of(cell.fg).unwrap_or(look.default_fg);
    let bg = color::rgb_of(cell.bg).unwrap_or(look.default_bg);
    if cell.modifier.contains(Modifier::REVERSED) {
        (fg, bg)
    } else {
        (bg, fg)
    }
}

/// The columns of a selected row: from its mark to the last cell with the fill of the mark. A row
/// without a mark is known by the fill of a selected row. `None` for every other row.
fn selection(buffer: &Buffer, y: u16, width: u16, look: &Look) -> Option<(bool, u16, u16)> {
    let fill = |x: u16| painted(&buffer[(x, y)], look).0;
    let first = (0..width).find(|x| {
        let symbol = buffer[(*x, y)].symbol();
        !symbol.trim().is_empty() && !support::is_chrome(symbol)
    })?;
    let marked = matches!(buffer[(first, y)].symbol(), ">" | "›" | "▸" | "▶" | "→");
    let start = if marked {
        first
    } else {
        let mut selected = Cell::default();
        selected.set_style(look.selected);
        let selected = painted(&selected, look).0;
        // With 16 colours the fill of a selected row can be the one of the screen.
        (0..width).find(|x| fill(*x) == selected && selected != look.default_bg)?
    };
    let end = (start..width).rev().find(|x| fill(*x) == fill(start))?;
    Some((marked, start, end))
}

/// A row with parts in colours of their own is easy to spoil when it is selected: such a part keeps
/// a background, which reads as a hole, or an ink made for another background.
#[test]
fn a_selected_row_has_one_background_and_readable_text_in_every_theme() {
    /// The pages whose rows have such parts. Here the fill reaches the end of the row.
    const FILLED: [&str; 2] = ["mcp-page-", "capabilities-row-"];
    let mut failures = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut unmarked = BTreeSet::new();
    every_look(|look, fixtures| {
        let place = format!("{} {:?}", look.id, look.depth);
        for frame in fixtures {
            let page = FILLED.iter().any(|start| frame.name.starts_with(start));
            let narrow = frame.name.ends_with("-narrow");
            let width = if narrow { 60 } else { frame.buffer.area.width };
            let (mut rows, mut filled_rows) = (0, 0);
            for y in 0..frame.buffer.area.height {
                let Some((marked, start, end)) = selection(&frame.buffer, y, width, look) else {
                    continue;
                };
                let filled = page && marked;
                let fill = painted(&frame.buffer[(start, y)], look).0;
                // Elsewhere a row with a mark alone may have parts with a background.
                let above = (y > 0).then(|| painted(&frame.buffer[(start, y - 1)], look).0);
                if !filled && above == Some(fill) {
                    continue;
                }
                rows += 1;
                filled_rows += usize::from(filled);
                seen.insert(frame.name);
                for x in start..=end {
                    let cell = &frame.buffer[(x, y)];
                    let (background, text) = painted(cell, look);
                    let ratio = color::contrast_ratio(text, background);
                    let fault = if background != fill {
                        "a hole"
                    } else if ratio < 4.5 && !cell.symbol().trim().is_empty() {
                        "weak text"
                    } else {
                        continue;
                    };
                    let from: String = (x..=end)
                        .map(|x| frame.buffer[(x, y)].symbol())
                        .take(12)
                        .collect();
                    failures.insert(format!("{} {fault} at {from:?}: {place}", frame.name));
                    break;
                }
                if filled && end + 1 != width {
                    failures.insert(format!("{} ends at column {end}: {place}", frame.name));
                }
            }
            assert_eq!(filled_rows, usize::from(page), "{place} {}", frame.name);
            if rows == 0 {
                unmarked.insert(frame.name);
            }
        }
    });
    println!("{} screens with a selected row: {seen:?}", seen.len());
    println!("without one: {:?}", unmarked.difference(&seen));
    assert!(
        failures.is_empty(),
        "{}",
        failures.into_iter().collect::<Vec<_>>().join("\n")
    );
}
