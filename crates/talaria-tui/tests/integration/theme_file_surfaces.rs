//! Catalogue overrides reach every current inline surface and terminal bytes.
use crate::color;
use crate::support;

use ratatui::style::{Color, Modifier, Style};
use std::collections::BTreeMap;
use talaria_app::theme_file::{
    self, Base, BorderPreset, Chrome, ColorValue, StyleFields, ThemeFile,
};
use talaria_core::session::{Cell, CellId, ReasoningCell, ToolCell, ToolStatus};
use talaria_tui::composer::Composer;
use talaria_tui::history::CellLines;
use talaria_tui::keys::KeyMap;
use talaria_tui::live::{LiveSection, LiveView};
use talaria_tui::markdown::{MarkdownOptions, MarkdownTheme, render_markdown_with_theme};
use talaria_tui::status::{ExternalSegment, StatusInputs, StatusSection, Tone};
use talaria_tui::terminal::{InlineTerminal, RestoreLink};
use talaria_tui::theme::{self, *};
use talaria_tui::tool_cell::{Detail, ToolRenderOptions, ToolTheme, tool_lines};

fn input() -> ThemeInputs<'static> {
    ThemeInputs {
        skin: None,
        skipped: &[],
        follow_hermes_skin: true,
        polarity: (Polarity::Dark, PolaritySource::Config),
        depth: (ColorDepth::TrueColor, DepthSource::Config),
        motion: (Motion::Full, MotionSource::Default),
        terminal: TerminalColors::default(),
    }
}
fn empty() -> ThemeFile {
    ThemeFile {
        name: None,
        extends: Base::Dark,
        follow_hermes_skin: false,
        palette: BTreeMap::new(),
        roles: BTreeMap::new(),
        elements: BTreeMap::new(),
        chrome: Chrome::default(),
    }
}

fn assert_surface(name: &str, buffer: &ratatui::buffer::Buffer, owned: bool) {
    let mut populated = false;
    for (index, cell) in buffer.content.iter().enumerate() {
        let pos = buffer.pos_of(index);
        if !cell.symbol().trim().is_empty() {
            populated = true;
            assert_ne!(cell.fg, Color::Reset, "{name} {pos:?}: {cell:?}");
        }
        assert_eq!(cell.bg != Color::Reset, owned, "{name} {pos:?}: {cell:?}");
    }
    assert!(populated, "empty fixture: {name}");
}

#[test]
fn every_major_tui_surface_uses_resolved_theme_tokens_with_zero_raw_foreground_leaks() {
    use crate::view_colours_support as fixtures;
    fixtures::warm_syntax();
    let file = theme_file::builtin("dracula").unwrap();
    let resolved = fixtures::resolve(Some(&file));
    for fixture in fixtures::fixtures(&resolved)
        .into_iter()
        .chain(crate::theme_scenarios::fixtures(&resolved))
    {
        // Menus paint their own rectangle over a workspace, not the entire buffer.
        if !matches!(fixture.name, "menu" | "menu-dropdown") {
            assert_surface(fixture.name, &fixture.buffer, fixture.owned_screen);
        }
        let (selected, token) = match fixture.name {
            "connectors" => ("Example connector", "list.selected"),
            "cron-list" => ("Daily review", "cron.selected"),
            "model-roles" => ("Example preset", "list.selected"),
            "picker" => ("Example model", "picker.row.selected"),
            "providers" => ("Example provider", "picker.row.selected"),
            "rewind" => ("Inspect the fixture", "rewind.selected"),
            "review" => {
                let file = fixtures::at_text(&fixture.buffer, "example.rs");
                assert!(file.modifier.contains(Modifier::UNDERLINED));
                continue;
            }
            _ => continue,
        };
        let cell = fixtures::at_text(&fixture.buffer, selected);
        assert_eq!(
            Some(cell.bg),
            resolved.elements[token].bg,
            "{}",
            fixture.name
        );
        assert_ne!(Some(cell.bg), resolved.elements["list.background"].bg);
    }
}

#[test]
fn context_and_compaction_share_the_usage_frame_without_losing_narrow_content() {
    use talaria_core::context::{breakdown::Breakdown, compact::CompactResult};
    use talaria_tui::context_view::{compact_block, context_block};
    let mut file = theme_file::builtin("dracula").unwrap();
    file.chrome.border = BorderPreset::Double;
    let resolved = theme::resolve_with_theme_file(&input(), Some(&file));
    let style = resolved.context_style();
    let mut data = Breakdown::from_result(
        &serde_json::from_str(include_str!(
            "../../../talaria-core/tests/data/context/breakdown.json"
        ))
        .unwrap(),
    );
    let filename = "very-long-notes-for-the-operator.md";
    data.files[0].label = filename.into();
    let preview = CompactResult::Preview {
        lines: vec![format!("{filename} ~1,200 tokens")],
    };
    for width in [16, 38, 39, 42, 43, 80] {
        for rows in [
            context_block("/context", &data, width, &style),
            compact_block("/compact", &preview, width, &style),
        ] {
            let mut body = String::new();
            for row in &rows {
                assert!(row.width() <= usize::from(width), "{width}: {row}");
                assert!(row.style.bg.is_none());
                for span in &row.spans {
                    assert!(span.style.bg.is_none());
                    if !span.content.trim().is_empty() {
                        assert!(matches!(span.style.fg, Some(Color::Rgb(..))), "{span:?}");
                    }
                    body.extend(
                        span.content
                            .chars()
                            .filter(|c| !c.is_whitespace() && *c != '║'),
                    );
                }
            }
            assert!(body.contains(filename), "{width}: {body}");
            assert!(body.contains("~1,200tokens"), "{width}: {body}");
            if width >= 43 {
                assert!(rows[1].to_string().starts_with('╔'));
                assert!(rows.last().unwrap().to_string().ends_with('╝'));
            }
        }
    }
}

#[test]
fn side_answer_markdown_uses_the_active_heading_and_inline_code_styles() {
    use talaria_core::side::{Origin, SideCell, SideOutcome};
    let resolved =
        theme::resolve_with_theme_file(&input(), Some(&theme_file::builtin("dracula").unwrap()));
    let lines = theme::cells::ThemedCells {
        theme: &resolved.theme,
        transcript_key: None,
    }
    .lines(
        &Cell::Side(SideCell {
            question: "Example".into(),
            outcome: SideOutcome::Answered {
                text: "# Notes\n\nUse `cargo`".into(),
            },
            origin: Origin::Here,
            late: false,
        }),
        80,
    );
    assert!(lines.iter().all(
        |line| line.style.bg.is_none() && line.spans.iter().all(|span| span.style.bg.is_none())
    ));
    for (needle, token) in [("Notes", "transcript.heading.1"), ("cargo", "code.inline")] {
        let ink = lines
            .iter()
            .flat_map(|line| &line.spans)
            .find(|span| span.content.contains(needle))
            .unwrap();
        assert_eq!(ink.style.fg, resolved.elements[token].fg, "{needle}");
    }
}

#[test]
fn live_voice_and_compaction_keep_inline_ink_and_sanitize_before_clipping() {
    use ratatui::{buffer::Buffer, layout::Rect};
    use talaria_core::context::tracker::CompactingLine;
    use talaria_tui::{context_view::CompactingSection, voice_view::PartialSection};

    let file = theme_file::builtin("dracula").unwrap();
    for depth in [ColorDepth::TrueColor, ColorDepth::None] {
        let resolved = theme::resolve_with_theme_file(&input_at(depth), Some(&file));
        let views = &resolved.theme.views;
        let voice = PartialSection::new("abc\u{202e}def").with_theme(views);
        let compacting = CompactingSection {
            line: Some(CompactingLine::Auto { since_ms: 0 }),
            now_ms: 1000,
        }
        .with_theme(views);
        for (section, token, expected) in [
            (
                &voice as &dyn LiveSection,
                "transcript.notice",
                "heard: abc‹U+202E›def",
            ),
            (&compacting, "context.text", "✻ Compacting context · 1s"),
        ] {
            let mut buf = Buffer::empty(Rect::new(0, 0, 32, 1));
            section.render(buf.area, &mut buf);
            let text = buf.content.iter().map(|c| c.symbol()).collect::<String>();
            assert_eq!(text.trim_end(), expected);
            for cell in &buf.content {
                assert_eq!(cell.bg, Color::Reset);
                if !cell.symbol().trim().is_empty() {
                    let fg = resolved.elements[token].fg.unwrap_or(Color::Reset);
                    assert_eq!(cell.fg, fg, "{token}");
                    assert_eq!(cell.fg == Color::Reset, depth == ColorDepth::None);
                }
            }
        }
    }
}

/// Destructuring deliberately rejects newly added fields until they receive a binding.
fn concrete_styles(theme: &Theme) -> BTreeMap<&'static str, Style> {
    let MarkdownTheme {
        heading1,
        heading2,
        heading3,
        strong,
        emphasis,
        strikethrough,
        inline_code,
        link_text,
        link_destination,
        image_alt,
        quote_bar,
        rule,
        code_label,
        table_border,
        table_header,
    } = theme.markdown.clone();
    let ComposerStyle { border, marker } = theme.composer;
    let ToolTheme {
        glyph_running,
        glyph_ok,
        glyph_failed,
        glyph_muted,
        title,
        subject,
        shell_operator: _,
        code: _,
        meta,
        output,
        error,
        provenance,
        diff_added,
        diff_removed,
        diff_added_word,
        diff_removed_word,
        diff_context,
        diff_hunk,
        diff_file,
        diff_note,
        line_number,
    } = theme.tool.clone();
    [
        ("markdown.heading1", heading1),
        ("markdown.heading2", heading2),
        ("markdown.heading3", heading3),
        ("markdown.strong", strong),
        ("markdown.emphasis", emphasis),
        ("markdown.strikethrough", strikethrough),
        ("markdown.inline_code", inline_code),
        ("markdown.link_text", link_text),
        ("markdown.link_destination", link_destination),
        ("markdown.image_alt", image_alt),
        ("markdown.quote_bar", quote_bar),
        ("markdown.rule", rule),
        ("markdown.code_label", code_label),
        ("markdown.table_border", table_border),
        ("markdown.table_header", table_header),
        ("composer.border", border),
        ("composer.marker", marker),
        ("reasoning", theme.reasoning),
        ("status.text", theme.status.style(Tone::Text)),
        ("status.muted", theme.status.style(Tone::Muted)),
        ("status.separator", theme.status.style(Tone::Separator)),
        ("status.success", theme.status.style(Tone::Success)),
        ("status.warning", theme.status.style(Tone::Warning)),
        ("status.error", theme.status.style(Tone::Error)),
        ("status.attention", theme.status.style(Tone::Attention)),
        ("status.accent", theme.status.style(Tone::Accent)),
        ("tool.glyph_running", glyph_running),
        ("tool.glyph_ok", glyph_ok),
        ("tool.glyph_failed", glyph_failed),
        ("tool.glyph_muted", glyph_muted),
        ("tool.title", title),
        ("tool.subject", subject),
        ("tool.meta", meta),
        ("tool.output", output),
        ("tool.error", error),
        ("tool.provenance", provenance),
        ("tool.diff_added", diff_added),
        ("tool.diff_removed", diff_removed),
        ("tool.diff_added_word", diff_added_word),
        ("tool.diff_removed_word", diff_removed_word),
        ("tool.diff_context", diff_context),
        ("tool.diff_hunk", diff_hunk),
        ("tool.diff_file", diff_file),
        ("tool.diff_note", diff_note),
        ("tool.line_number", line_number),
    ]
    .into()
}

#[test]
fn all_42_concrete_fields_have_one_binding_and_obey_their_token() {
    assert_eq!(theme::surfaces::SURFACE_BINDINGS.len(), 45);
    let mut file = empty();
    let mut expected = BTreeMap::new();
    for (index, &(field, token)) in theme::surfaces::SURFACE_BINDINGS.iter().enumerate() {
        let channel = u8::try_from(index).unwrap() + 1;
        assert!(
            expected
                .insert(field, Color::Rgb(channel, 101, 202))
                .is_none()
        );
        assert!(
            file.elements
                .insert(
                    token.into(),
                    StyleFields {
                        fg: Some(ColorValue::Rgb(channel, 101, 202)),
                        bg: Some(ColorValue::Rgb(9, 8, 7)),
                        ..StyleFields::default()
                    }
                )
                .is_none(),
            "duplicate token {token}"
        );
    }
    let result = theme::resolve_with_theme_file(&input(), Some(&file));
    let actual = concrete_styles(&result.theme);
    assert_eq!(actual.len(), 45);
    let inspected: BTreeMap<_, _> = theme::surfaces::bound_styles(&result.theme)
        .into_iter()
        .collect();
    assert_eq!(inspected, actual);
    for (field, style) in actual {
        assert_eq!(style.fg, Some(expected[field]), "{field}");
        assert_eq!(
            style.bg, None,
            "inline field {field} must not paint a background"
        );
    }
    assert!(
        theme::surfaces::SURFACE_BINDINGS.contains(&("composer.border", "composer.border.focused"))
    );
}

fn foreground(parser: &vt100::Parser, needle: &str) -> vt100::Color {
    for (row, text) in parser.screen().rows(0, 100).enumerate() {
        if let Some(column) = text.find(needle) {
            let column = unicode_width::UnicodeWidthStr::width(&text[..column]);
            return parser
                .screen()
                .cell(u16::try_from(row).unwrap(), u16::try_from(column).unwrap())
                .unwrap()
                .fgcolor();
        }
    }
    panic!("missing {needle:?}: {}", parser.screen().contents());
}

fn draw(file: &ThemeFile) -> vt100::Parser {
    let result = theme::resolve_with_theme_file(&input(), Some(file));
    draw_resolved(&result)
}

fn draw_resolved(result: &ThemeFileResolution) -> vt100::Parser {
    let theme = &result.theme;
    let sink = support::ByteSink::default();
    let mut term = InlineTerminal::new(
        sink.clone(),
        (100, 24),
        4,
        support::probe(true, false, Some((0, 23))),
        RestoreLink::detached(),
    )
    .unwrap();
    let mut lines = render_markdown_with_theme(
        "# Heading\n\nBody prose",
        &MarkdownOptions {
            width: 100,
            theme: theme.markdown.clone(),
            color: true,
            base_style: Style::default(),
        },
        &theme.views,
    );
    lines.extend(
        theme::cells::ThemedCells {
            theme,
            transcript_key: None,
        }
        .lines(
            &Cell::Reasoning(ReasoningCell {
                id: CellId::new(1),
                text: "Reasoning prose".into(),
                sealed: true,
                latest_step: false,
                no_reply: false,
            }),
            100,
        ),
    );
    let tools = tool_lines(
        &ToolCell {
            id: CellId::new(2),
            tool_id: "fixture".into(),
            name: "terminal".into(),
            context: None,
            args: Some(serde_json::json!({"command": "printf hello && echo world"})),
            labels: vec![],
            status: ToolStatus::Succeeded,
            progress: None,
            summary: None,
            result: Some(r#"{"output":"hello world","exit_code":0}"#.into()),
            diff: None,
            duration_s: None,
            folder: None,
            approval_origin: None,
        },
        &ToolRenderOptions {
            width: 100,
            theme: theme.tool.clone(),
            color: true,
            detail: Detail::Compact,
            expand_hint: None,
            elapsed: None,
        },
    );
    for line in &tools {
        assert_eq!(line.style.bg, None);
        assert!(line.spans.iter().all(|span| span.style.bg.is_none()));
    }
    lines.extend(tools);
    let diff = talaria_core::diff::parse_diff(
        "--- a/fixture\n+++ b/fixture\n@@ -1 +1 @@\n-old\n+added fixture\n",
    );
    lines.extend(
        talaria_tui::diff_view::diff_lines(
            &diff,
            &talaria_tui::diff_view::DiffRenderOptions {
                width: 100,
                indent: 0,
                max_rows: None,
                theme: theme.tool.clone(),
                color: true,
            },
        )
        .0,
    );
    term.commit_lines(lines).unwrap();
    let mut composer = Composer::with_history(KeyMap::defaults(), vec![]);
    composer.set_style(theme.composer);
    let section = composer.section(100, 5).with_border_preset(result.border);
    let status_input = StatusInputs::default();
    let external = ExternalSegment {
        text: "Status fixture".into(),
        tone: Tone::Text,
    };
    let status = StatusSection::new(&status_input, Some(&external), &theme.status);
    term.draw_live(&LiveView {
        sections: vec![&section as &dyn LiveSection, &status as &dyn LiveSection],
    })
    .unwrap();
    let mut parser = vt100::Parser::new(24, 100, 0);
    parser.process(&sink.take());
    for row in 0..24 {
        for column in 0..100 {
            assert_eq!(
                parser.screen().cell(row, column).unwrap().bgcolor(),
                vt100::Color::Default,
                "background byte at {row},{column}"
            );
        }
    }
    parser
}

// Dracula colours on the same keys as the Hermes skin fixtures.
fn dracula_skin() -> Skin {
    Skin {
        name: "dracula".into(),
        colors: [
            ("status_bar_bg", "#282a36"),
            ("completion_menu_bg", "#343746"),
            ("banner_text", "#f8f8f2"),
            ("banner_dim", "#a9b4d3"),
            ("status_bar_dim", "#98a5ca"),
            ("input_rule", "#7886b1"),
            ("banner_title", "#bd93f9"),
            ("ui_accent", "#ff79c6"),
            ("ui_ok", "#50fa7b"),
            ("ui_warn", "#f1fa8c"),
            ("ui_error", "#ff8080"),
            ("status_bar_strong", "#ffb86c"),
        ]
        .map(|(key, value)| (key.into(), value.into()))
        .into(),
        light_colors: Default::default(),
        dark_colors: Default::default(),
    }
}

fn unprobed(skin: Option<&Skin>) -> ThemeInputs<'_> {
    ThemeInputs {
        skin,
        polarity: (Polarity::Dark, PolaritySource::Default),
        ..input()
    }
}

fn assert_inline_ink(result: &ThemeFileResolution, title: vt100::Color, text: vt100::Color) {
    let parser = draw_resolved(result);
    assert_eq!(foreground(&parser, "Shell"), title, "Shell");
    for needle in ["Body prose", "printf", "&&", "hello world"] {
        assert_eq!(foreground(&parser, needle), text, "{needle}");
    }
    let tool = &result.theme.tool;
    assert!(tool.title.add_modifier.contains(Modifier::BOLD));
    for style in [
        tool.title,
        tool.subject,
        tool.shell_operator.unwrap_or(tool.subject),
        tool.output,
    ] {
        assert_eq!(style.bg, None);
    }
}

#[test]
fn automatic_skin_and_theme_file_style_shell_and_prose_on_a_green_terminal() {
    if color::run_with_terminal_colors(
        "theme_file_surfaces::automatic_skin_and_theme_file_style_shell_and_prose_on_a_green_terminal",
    ) {
        return;
    }
    let skin = dracula_skin();
    let background = Rgb(16, 16, 20);
    let inputs = ThemeInputs {
        skin: Some(&skin),
        terminal: TerminalColors {
            foreground: Some(Rgb(0, 255, 0)),
            background: Some(background),
        },
        polarity: (
            Polarity::Dark,
            PolaritySource::TerminalBackground(background),
        ),
        ..input()
    };
    let dracula = theme_file::builtin("dracula").unwrap();
    for (file, title) in [(None, 0xbd), (Some(&dracula), 0xc4)] {
        let result = theme::resolve_with_theme_file(&inputs, file);
        assert_inline_ink(
            &result,
            vt100::Color::Rgb(title, 0x93, 0xf9),
            vt100::Color::Rgb(0xf8, 0xf8, 0xf2),
        );
        assert_eq!(
            result.theme.tool.shell_operator,
            Some(result.theme.tool.subject)
        );
    }
}

#[test]
fn a_file_can_override_individual_skin_slots_roles_and_elements() {
    let skin = dracula_skin();
    let file = theme_file::parse(
        r##"schema = 1
        follow_hermes_skin = true
        [palette]
        primary = "#112233"
        [roles.warning]
        fg = "#445566"
        [elements."list.warning"]
        fg = "#667788"
        [elements."dialog.text"]
        bg = "#ffffff"
        [elements."tool.subject"]
        fg = "$palette.accent"
        "##,
    )
    .unwrap();
    let resolved = theme::resolve_with_theme_file(&unprobed(Some(&skin)), Some(&file));
    let elements = &resolved.elements;
    assert_eq!(elements["list.header"].fg, Some(Color::Rgb(17, 34, 51)));
    assert_eq!(resolved.theme.tool.title.fg, elements["list.header"].fg);
    assert_eq!(elements["dialog.warning"].fg, Some(Color::Rgb(68, 85, 102)));
    assert_eq!(elements["list.warning"].fg, Some(Color::Rgb(102, 119, 136)));
    let dialog = elements["dialog.text"];
    assert_eq!(dialog.bg, Some(Color::Rgb(255, 255, 255)));
    assert!(contrast_ratio(dialog.fg.and_then(rgb_of).unwrap(), Rgb(255, 255, 255)) >= 4.5);
    assert_eq!(
        resolved.theme.tool.subject.fg,
        Some(Color::Rgb(255, 121, 198))
    );
    assert_eq!(
        resolved.theme.tool.shell_operator,
        Some(resolved.theme.tool.subject)
    );
    assert_eq!(resolved.report.unwrap().sources["list.row"]["fg"], "skin");
}

#[test]
fn automatic_tonal_bases_bind_tools_even_without_a_skin() {
    for polarity in [Polarity::Dark, Polarity::Light] {
        let inputs = ThemeInputs {
            polarity: (polarity, PolaritySource::Config),
            ..input()
        };
        let result = theme::resolve_with_theme_file(&inputs, None);
        let tool = &result.theme.tool;
        assert_eq!(tool.title.fg, result.elements["tool.title"].fg);
        for style in [tool.subject, tool.shell_operator.unwrap(), tool.output] {
            assert_eq!(style.fg, result.elements["transcript.text"].fg);
            assert_eq!(style.bg, None);
        }
    }
}

#[test]
fn no_skin_and_no_theme_file_without_probe_preserves_base_terminal_native_palette() {
    if color::run_with_terminal_colors(
        "theme_file_surfaces::no_skin_and_no_theme_file_without_probe_preserves_base_terminal_native_palette",
    ) {
        return;
    }
    let result = theme::resolve_with_theme_file(&unprobed(None), None);
    assert_eq!(result.elements["list.background"].bg, Some(Color::Reset));
    assert_eq!(result.elements["list.header"].fg, Some(Color::Yellow));
    assert_eq!(result.theme.tool, ToolTheme::default());
    assert_inline_ink(&result, vt100::Color::Default, vt100::Color::Default);
}

#[test]
fn hermes_skin_populates_all_twelve_palette_slots_and_overlay_tokens_without_osc11_probe() {
    use ratatui::{buffer::Buffer, layout::Rect};
    use surfaces::tokens;

    let skin = dracula_skin();
    let result = theme::resolve_with_theme_file(&unprobed(Some(&skin)), None);
    let slots = [
        ("background", "transcript.background", "status_bar_bg"),
        ("surface", "list.background", "completion_menu_bg"),
        ("foreground", "list.row", "banner_text"),
        ("muted", "list.muted", "banner_dim"),
        ("disabled", "list.disabled", "status_bar_dim"),
        ("border", "list.divider", "input_rule"),
        ("primary", "list.header", "banner_title"),
        ("accent", "list.running", "ui_accent"),
        ("success", "list.success", "ui_ok"),
        ("warning", "list.warning", "ui_warn"),
        ("error", "list.error", "ui_error"),
        ("attention", "list.attention", "status_bar_strong"),
    ];
    assert_eq!(slots.map(|(slot, ..)| slot), theme_file::PALETTE_SLOTS);
    for (slot, token, key) in slots {
        let style = result.elements[token];
        let actual = if matches!(slot, "background" | "surface") {
            style.bg
        } else {
            style.fg
        };
        assert_eq!(
            actual.and_then(rgb_of),
            parse_color(&skin.colors[key]),
            "{slot}"
        );
    }
    let views = &result.theme.views;
    let mut buffer = Buffer::empty(Rect::new(0, 0, 2, 1));
    buffer[(0, 0)].set_style(views.style(tokens::LIST_HEADER, Style::default()));
    views.finish(buffer.area, &mut buffer, tokens::LIST_BACKGROUND, true);
    assert_eq!(buffer[(0, 0)].fg, Color::Rgb(0xbd, 0x93, 0xf9));
    assert_eq!(buffer[(1, 0)].fg, Color::Rgb(0xf8, 0xf8, 0xf2));
    assert_eq!(buffer[(1, 0)].bg, Color::Rgb(0x34, 0x37, 0x46));
}

#[test]
fn contrast_floor_holds_across_skin_derived_overlay_surfaces() {
    let mut light = dracula_skin();
    light
        .colors
        .insert("status_bar_bg".into(), "#fafafa".into());
    light
        .colors
        .insert("completion_menu_bg".into(), "#eeeeee".into());
    light
        .light_colors
        .insert("banner_text".into(), "#161616".into());
    let resolved = theme::resolve_with_theme_file(&unprobed(Some(&light)), None);
    assert_eq!(
        resolved.elements["list.row"].fg,
        Some(Color::Rgb(22, 22, 22))
    );
    let mut faint = dracula_skin();
    faint.colors.insert("ui_accent".into(), "#303030".into());
    faint.colors.insert("banner_dim".into(), "#343746".into());
    faint.colors.insert("ui_surface".into(), "#888888".into());
    for skin in [dracula_skin(), light, faint] {
        for depth in [ColorDepth::TrueColor, ColorDepth::Ansi256] {
            let mut inputs = unprobed(Some(&skin));
            inputs.depth.0 = depth;
            let result = theme::resolve_with_theme_file(&inputs, None);
            assert_eq!(result.elements.len(), theme_file::catalogue().len());
            for entry in theme_file::catalogue() {
                let style = result.elements[entry.token];
                assert!(
                    matches!(
                        (depth, style.fg),
                        (ColorDepth::TrueColor, Some(Color::Rgb(..)))
                            | (ColorDepth::Ansi256, Some(Color::Indexed(16..=255)))
                    ),
                    "{} {style:?}",
                    entry.token
                );
                // These two tokens only supply an optional fill for the actual diff text.
                if matches!(entry.token, "diff.added.line" | "diff.removed.line") {
                    continue;
                }
                let ink = style.fg.and_then(rgb_of).unwrap();
                let fill = style.bg.and_then(rgb_of).unwrap();
                let floor = if entry.role == "border" { 3.0 } else { 4.5 };
                let ratio = contrast_ratio(ink, fill);
                assert!(ratio >= floor, "{} {style:?} {ratio:.2}:1", entry.token);
            }
        }
    }
}

#[test]
fn missing_skin_surfaces_use_text_luminance_unless_polarity_is_known() {
    let mut skin = dracula_skin();
    skin.colors.clear();
    skin.colors.insert("banner_text".into(), "#161616".into());
    skin.colors
        .insert("completion_menu_bg".into(), "invalid".into());
    let mut inputs = unprobed(Some(&skin));
    let light = theme::resolve_with_theme_file(&inputs, None);
    assert_eq!(light.theme.report.ignored, ["completion_menu_bg"]);
    assert_eq!(
        light.elements["list.background"].bg,
        Some(Color::Rgb(240, 240, 240))
    );
    inputs.polarity = (Polarity::Dark, PolaritySource::Config);
    let dark = theme::resolve_with_theme_file(&inputs, None);
    assert_eq!(
        dark.elements["list.background"].bg,
        Some(Color::Rgb(32, 32, 36))
    );
    assert_ne!(light.elements["list.row"].fg, dark.elements["list.row"].fg);
}

#[test]
fn skin_exclusions_preserve_native_colours_and_reverse_selection() {
    let skin = dracula_skin();
    for (depth, reason) in [
        (ColorDepth::Ansi16, NotAppliedReason::SixteenColours),
        (ColorDepth::None, NotAppliedReason::ColoursOff),
        (ColorDepth::TrueColor, NotAppliedReason::FollowOff),
    ] {
        let mut inputs = unprobed(Some(&skin));
        inputs.depth.0 = depth;
        inputs.follow_hermes_skin = reason != NotAppliedReason::FollowOff;
        let resolved = theme::resolve_with_theme_file(&inputs, None);
        assert_eq!(resolved.theme.report.not_applied, Some(reason));
        inputs.skin = None;
        let native = theme::resolve_with_theme_file(&inputs, None);
        assert_eq!(resolved.elements, native.elements);
        assert_eq!(resolved.theme.tool, native.theme.tool);
        if depth != ColorDepth::TrueColor {
            for token in ["list.selected", "dialog.button.focused"] {
                assert!(
                    resolved.elements[token]
                        .add_modifier
                        .contains(Modifier::REVERSED)
                );
            }
        }
    }
}

#[test]
fn study_minimal_and_full_examples_reach_real_draw_paths() {
    if color::run_with_terminal_colors(
        "theme_file_surfaces::study_minimal_and_full_examples_reach_real_draw_paths",
    ) {
        return;
    }
    let minimal = theme_file::parse(include_str!(
        "../../../talaria-app/tests/data/themes/minimal.toml"
    ))
    .unwrap();
    let parser = draw(&minimal);
    assert_eq!(foreground(&parser, "╭"), vt100::Color::Rgb(255, 184, 107));
    assert_eq!(foreground(&parser, ">"), vt100::Color::Rgb(255, 184, 107));
    let full = theme_file::parse(include_str!(
        "../../../talaria-app/tests/data/themes/ember.toml"
    ))
    .unwrap();
    let parser = draw(&full);
    for (needle, expected) in [
        ("Heading", vt100::Color::Rgb(255, 192, 120)),
        ("Status fixture", vt100::Color::Rgb(245, 234, 219)),
        ("╭", vt100::Color::Rgb(255, 184, 107)),
        (">", vt100::Color::Rgb(255, 184, 107)),
        ("Reasoning prose", vt100::Color::Rgb(196, 181, 162)),
        ("✓", vt100::Color::Rgb(168, 208, 141)),
        ("added fixture", vt100::Color::Rgb(168, 208, 141)),
    ] {
        assert_eq!(foreground(&parser, needle), expected, "{needle}");
    }
}

#[test]
fn all_border_presets_change_corners_sides_and_vim_segment_without_resizing() {
    use ratatui::{buffer::Buffer, layout::Rect};
    for vim in [false, true] {
        for (preset, corners, horizontal, vertical) in [
            (BorderPreset::Rounded, ['╭', '╮', '╰', '╯'], '─', '│'),
            (BorderPreset::Single, ['┌', '┐', '└', '┘'], '─', '│'),
            (BorderPreset::Double, ['╔', '╗', '╚', '╝'], '═', '║'),
            (BorderPreset::Ascii, ['+', '+', '+', '+'], '-', '|'),
            (BorderPreset::None, [' ', ' ', ' ', ' '], ' ', ' '),
        ] {
            let mut composer = Composer::from_startup(KeyMap::defaults(), vec![], vim);
            let section = composer.section(80, 5).with_border_preset(preset);
            let height = section.height(80);
            assert_eq!(height, 3);
            let mut buffer = Buffer::empty(Rect::new(0, 0, 80, height));
            section.render(buffer.area, &mut buffer);
            for ((x, y), expected) in [
                ((0, 0), corners[0]),
                ((79, 0), corners[1]),
                ((0, 2), corners[2]),
                ((79, 2), corners[3]),
            ] {
                assert_eq!(
                    buffer[(x, y)].symbol(),
                    expected.to_string(),
                    "{preset:?} vim={vim}"
                );
            }
            assert_eq!(buffer[(70, 0)].symbol(), horizontal.to_string());
            assert_eq!(buffer[(70, 2)].symbol(), horizontal.to_string());
            assert_eq!(buffer[(0, 1)].symbol(), vertical.to_string());
            assert_eq!(buffer[(79, 1)].symbol(), vertical.to_string());
            assert_eq!(buffer[(2, 1)].symbol(), ">");
        }
    }
}

/// `input()` at another colour depth.
fn input_at(depth: ColorDepth) -> ThemeInputs<'static> {
    ThemeInputs {
        depth: (depth, DepthSource::Config),
        ..input()
    }
}

/// `empty()` with these fields on one element.
fn with_element(mut file: ThemeFile, token: &str, fields: StyleFields) -> ThemeFile {
    file.elements.insert(token.into(), fields);
    file
}

fn background(value: ColorValue) -> StyleFields {
    StyleFields {
        bg: Some(value),
        ..StyleFields::default()
    }
}

#[test]
fn the_row_tint_tokens_resolve_and_default_turns_them_off() {
    use talaria_tui::diff_view::DiffTints;

    // Unset, each tint is the surface leaned toward the row's own colour, at true colour.
    let result = theme::resolve_with_theme_file(&input(), Some(&empty()));
    let surface = result.elements["dialog.background"].bg;
    assert_eq!(surface, Some(Color::Rgb(32, 32, 36)));
    let tints = result.theme.views.diff_tints();
    assert_eq!(
        tints,
        DiffTints {
            added: Some(Color::Rgb(4, 43, 8)),
            removed: Some(Color::Rgb(60, 24, 28)),
        }
    );
    assert_eq!(result.elements["diff.added.line"].bg, tints.added);
    assert_eq!(result.elements["diff.removed.line"].bg, tints.removed);
    let report = result.report.unwrap();
    assert_eq!(report.sources["diff.added.line"]["bg"], "base");
    // The automatic appearance, with no file selected, has the same tints.
    let automatic = theme::resolve_with_theme_file(&input(), None);
    assert_eq!(automatic.theme.views.diff_tints(), tints);

    // A colour the file sets is used as written, and leaves the other tint alone.
    let file = with_element(
        empty(),
        "diff.added.line",
        background(ColorValue::Rgb(20, 80, 20)),
    );
    let result = theme::resolve_with_theme_file(&input(), Some(&file));
    assert_eq!(
        result.theme.views.diff_tints(),
        DiffTints {
            added: Some(Color::Rgb(20, 80, 20)),
            removed: tints.removed,
        }
    );
    assert_eq!(
        result.report.unwrap().sources["diff.added.line"]["bg"],
        "elements.diff.added.line.bg"
    );

    // `"default"` turns a tint off. This is the file a user would write.
    let file = theme_file::parse(
        "schema = 1\nextends = \"dark\"\nfollow_hermes_skin = false\n\
         [elements.\"diff.added.line\"]\nbg = \"default\"\n\
         [elements.\"diff.removed.line\"]\nbg = \"default\"\n",
    )
    .unwrap();
    let result = theme::resolve_with_theme_file(&input(), Some(&file));
    assert_eq!(result.theme.views.diff_tints(), DiffTints::default());
    let one = with_element(
        empty(),
        "diff.removed.line",
        background(ColorValue::Default),
    );
    let result = theme::resolve_with_theme_file(&input(), Some(&one));
    assert_eq!(
        result.theme.views.diff_tints(),
        DiffTints {
            added: tints.added,
            removed: None,
        }
    );

    // A grey added colour has no hue to lean toward, so that row has no tint of its own.
    let mut grey = empty();
    grey.palette
        .insert("success".into(), ColorValue::Rgb(200, 200, 200));
    let result = theme::resolve_with_theme_file(&input(), Some(&grey));
    assert_eq!(
        result.theme.views.diff_tints(),
        DiffTints {
            added: None,
            removed: tints.removed,
        }
    );

    // The terminal's own colours cannot be measured, so nothing is worked out from them.
    let mut terminal = empty();
    terminal.extends = Base::Terminal;
    let result = theme::resolve_with_theme_file(&input(), Some(&terminal));
    assert_eq!(result.theme.views.diff_tints(), DiffTints::default());
}

#[test]
fn row_tints_follow_the_colour_depth() {
    use talaria_tui::diff_view::DiffTints;

    let set = with_element(
        with_element(
            empty(),
            "diff.added.line",
            background(ColorValue::Rgb(20, 70, 20)),
        ),
        "diff.removed.line",
        background(ColorValue::Rgb(70, 20, 20)),
    );
    // At 256 colours only a tint the file sets is drawn, in the nearest palette colour.
    let result = theme::resolve_with_theme_file(&input_at(ColorDepth::Ansi256), Some(&empty()));
    assert_eq!(result.theme.views.diff_tints(), DiffTints::default());
    assert_eq!(
        result.report.unwrap().sources["diff.added.line"]["bg"],
        "constraints"
    );
    let result = theme::resolve_with_theme_file(&input_at(ColorDepth::Ansi256), Some(&set));
    assert_eq!(
        result.theme.views.diff_tints(),
        DiffTints {
            added: Some(Color::Indexed(22)),
            removed: Some(Color::Indexed(52)),
        }
    );
    // At 16 colours and with colour off there is no tint, whatever the file says.
    for depth in [ColorDepth::Ansi16, ColorDepth::None] {
        for file in [empty(), set.clone()] {
            let result = theme::resolve_with_theme_file(&input_at(depth), Some(&file));
            assert_eq!(
                result.theme.views.diff_tints(),
                DiffTints::default(),
                "{depth:?}"
            );
            assert_eq!(
                result.report.unwrap().sources["diff.removed.line"]["bg"],
                "constraints"
            );
        }
    }
    // A view with no resolved theme has none either.
    assert_eq!(
        theme::surfaces::ViewStyles::default().diff_tints(),
        DiffTints::default()
    );
}

#[test]
fn every_builtin_theme_keeps_its_diff_rows_readable_on_their_tints() {
    for id in theme_file::BUILTIN_THEMES {
        let file = theme_file::builtin(id).unwrap();
        let result = theme::resolve_with_theme_file(&input(), Some(&file));
        let tints = result.theme.views.diff_tints();
        if id == "terminal" {
            assert_eq!(tints, Default::default(), "{id}");
            continue;
        }
        let surface = result.elements["dialog.background"].bg.unwrap();
        for (tint, inks) in [
            (tints.added, ["diff.added", "diff.added.word"]),
            (tints.removed, ["diff.removed", "diff.removed.word"]),
        ] {
            let tint = tint.unwrap_or_else(|| panic!("{id} has no tint"));
            assert_ne!(tint, surface, "{id}");
            for ink in inks.into_iter().chain(["diff.line_number"]) {
                let ratio = contrast_ratio(
                    rgb_of(result.elements[ink].fg.unwrap()).unwrap(),
                    rgb_of(tint).unwrap(),
                );
                assert!(ratio >= 4.5, "{id}: {ink} on its tint is {ratio:.2}:1");
            }
        }
        let report = result.report.unwrap();
        assert!(
            !report
                .warnings
                .iter()
                .chain(&report.unknown_contrast)
                .any(|entry| entry.contains(" on diff.")),
            "{id}: {:?} {:?}",
            report.warnings,
            report.unknown_contrast
        );
    }
}

#[test]
fn a_tint_weakens_or_goes_when_it_would_cost_the_row_its_contrast() {
    use talaria_tui::diff_view::DiffTints;

    // The surface is (32, 32, 36). The line number is a grey that only just reads on it, so
    // the strongest tint would take it under 4.5:1.
    let tints = |grey: u8| {
        let fields = StyleFields {
            fg: Some(ColorValue::Rgb(grey, grey, grey)),
            ..StyleFields::default()
        };
        let file = with_element(empty(), "diff.line_number", fields);
        let result = theme::resolve_with_theme_file(&input(), Some(&file));
        let tints = result.theme.views.diff_tints();
        let number = rgb_of(Color::Rgb(grey, grey, grey)).unwrap();
        for tint in [tints.added, tints.removed].into_iter().flatten() {
            let ratio = contrast_ratio(number, rgb_of(tint).unwrap());
            assert!(grey < 135 || ratio >= 4.5, "{grey} on {tint:?}: {ratio:.2}");
        }
        (tints.added, tints.removed)
    };
    let strongest = (Some(Color::Rgb(4, 43, 8)), Some(Color::Rgb(60, 24, 28)));
    assert_eq!(tints(196), strongest);
    assert_eq!(tints(139), strongest);
    // Each row weakens on its own.
    assert_eq!(
        tints(138),
        (Some(Color::Rgb(12, 40, 16)), Some(Color::Rgb(60, 24, 28)))
    );
    assert_eq!(
        tints(137),
        (Some(Color::Rgb(12, 40, 16)), Some(Color::Rgb(52, 27, 31)))
    );
    assert_eq!(
        tints(136),
        (Some(Color::Rgb(20, 37, 24)), Some(Color::Rgb(44, 29, 33)))
    );
    // No tint keeps this grey readable, so there is none.
    assert_eq!(tints(135), (None, None));
    // A grey that does not read on the plain surface either is not the tint's to protect.
    assert_eq!(tints(134), strongest);
    assert_eq!(DiffTints::default().added, None);
}

#[test]
fn the_contrast_report_measures_the_row_text_against_a_tint_the_file_sets() {
    // The dark base draws added text in a light green: on this tint it cannot be read.
    let file = with_element(
        empty(),
        "diff.added.line",
        background(ColorValue::Rgb(150, 210, 150)),
    );
    let report = theme::resolve_with_theme_file(&input(), Some(&file))
        .report
        .unwrap();
    for label in [
        "diff.added on diff.added.line",
        "diff.added.word on diff.added.line",
        "diff.line_number on diff.added.line",
    ] {
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.starts_with(&format!("{label} contrast "))),
            "missing {label}: {:?}",
            report.warnings
        );
    }
    // The tint it worked out itself, and a tint that is off, are never reported.
    for warning in &report.warnings {
        assert!(!warning.contains("diff.removed.line"), "{warning}");
    }
    let off = with_element(empty(), "diff.added.line", background(ColorValue::Default));
    let report = theme::resolve_with_theme_file(&input(), Some(&off))
        .report
        .unwrap();
    assert!(
        report
            .warnings
            .iter()
            .chain(&report.unknown_contrast)
            .all(|entry| !entry.contains(" on diff.")),
        "{:?} {:?}",
        report.warnings,
        report.unknown_contrast
    );
}

#[test]
fn word_marks_take_the_skin_colour_of_their_row_and_stay_bold() {
    use ratatui::style::Modifier;

    let skin = Skin {
        name: "fixture".into(),
        colors: [
            ("diff_added_word".into(), "#33dd77".into()),
            ("diff_removed_word".into(), "#ee5566".into()),
        ]
        .into(),
        light_colors: Default::default(),
        dark_colors: Default::default(),
    };
    let inputs = ThemeInputs {
        skin: Some(&skin),
        ..input()
    };
    let mut file = empty();
    file.follow_hermes_skin = true;
    for (what, tool) in [
        ("no file", theme::resolve(&inputs).tool),
        (
            "automatic",
            theme::resolve_with_theme_file(&inputs, None).theme.tool,
        ),
        (
            "file",
            theme::resolve_with_theme_file(&inputs, Some(&file))
                .theme
                .tool,
        ),
    ] {
        for (row, word) in [
            (tool.diff_added, tool.diff_added_word),
            (tool.diff_removed, tool.diff_removed_word),
        ] {
            assert!(matches!(row.fg, Some(Color::Rgb(..))), "{what}: {row:?}");
            assert_eq!(word.fg, row.fg, "{what}");
            assert_eq!(word.bg, None, "{what}");
            assert!(word.add_modifier.contains(Modifier::BOLD), "{what}");
            assert!(!row.add_modifier.contains(Modifier::BOLD), "{what}");
        }
    }
    // With no skin the word is the row's colour in bold as well.
    let tool = ToolTheme::default();
    assert_eq!(tool.diff_added_word.fg, tool.diff_added.fg);
    assert!(tool.diff_removed_word.add_modifier.contains(Modifier::BOLD));
}

fn row_containing(buffer: &ratatui::buffer::Buffer, text: &str) -> u16 {
    let area = buffer.area;
    (area.top()..area.bottom())
        .find(|&y| {
            (area.left()..area.right())
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .contains(text)
        })
        .unwrap_or_else(|| panic!("missing row containing {text:?}"))
}

#[test]
fn dracula_styles_the_subagent_panel_and_its_selected_row() {
    use hermes_contract::schemas::SubagentEventPayload;
    use ratatui::{buffer::Buffer, layout::Rect};
    use talaria_core::{
        directory::rows::RowKey,
        subagents::{Clock, Spawning, SubagentEvent, SubagentEventKind, SubagentTree},
    };
    use talaria_tui::subagents::{AgentsPanel, PanelHeader};

    let file = theme_file::builtin("dracula").unwrap();
    let resolved = theme::resolve_with_theme_file(&input(), Some(&file));
    let mut tree = SubagentTree::new();
    let now = Clock {
        mono_ms: 1000,
        wall_s: 1.0,
    };
    let goals = ["Inspect the changes", "Review the tests"];
    for (index, goal) in goals.into_iter().enumerate() {
        let payload: SubagentEventPayload = serde_json::from_value(serde_json::json!({
            "subagent_id": format!("child-{index}"),
            "goal": goal,
            "model": "example-model",
            "task_index": index,
            "task_count": 2,
        }))
        .unwrap();
        tree.apply(
            &SubagentEvent {
                kind: SubagentEventKind::Start,
                payload,
            },
            now,
        );
    }
    let mut panel = AgentsPanel::new(RowKey {
        profile: "fixture".into(),
        session_id: "fixture".into(),
    });
    panel.set_style(resolved.subagent_style());
    let header = PanelHeader {
        title: "Review the changes".into(),
        spawning: Spawning::Unknown,
        key_label: None,
    };
    let area = Rect::new(0, 0, 100, 24);
    let mut buffer = Buffer::empty(area);
    panel.draw_with_theme(
        &tree,
        &header,
        None,
        area,
        &mut buffer,
        now,
        &resolved.theme.views,
    );
    assert_surface("subagent panel", &buffer, true);
    let selected = row_containing(&buffer, goals[0]);
    let ordinary = row_containing(&buffer, goals[1]);
    assert_ne!(buffer[(99, selected)].bg, buffer[(99, ordinary)].bg);
}

#[test]
fn dracula_styles_workflow_results_and_the_selected_branch() {
    use ratatui::{buffer::Buffer, layout::Rect};
    use std::path::PathBuf;
    use talaria_app::app::{ResultsOutcome, ResultsRow, WorkflowResults};
    use talaria_tui::theme::surfaces::tokens::LIST_BACKGROUND;
    use talaria_tui::workflow_results::ResultsView;
    use talaria_workflow::worktree::BranchWork;

    let file = theme_file::builtin("dracula").unwrap();
    let resolved = theme::resolve_with_theme_file(&input(), Some(&file));
    let run_dir = PathBuf::from("/runs/fixture");
    let mut results = WorkflowResults::open(run_dir.clone());
    let rows = ["reviewer", "builder"]
        .into_iter()
        .map(|agent| ResultsRow {
            saved: false,
            agent: Some(agent.into()),
            call: agent.into(),
            branch: format!("work/{agent}"),
            tip: Some("a".repeat(40)),
            work: Some(BranchWork {
                commits: 2,
                files: 1,
                lines_added: 10,
                lines_removed: 1,
            }),
            folder: run_dir.join(agent),
            folder_exists: true,
            changed_files: 0,
            folder_branch: None,
            folder_head: None,
            problem: None,
        })
        .collect();
    assert!(
        results
            .settle(ResultsOutcome::Loaded {
                run_dir,
                result: Ok((PathBuf::from("/checkout/fixture"), rows)),
                joined: Vec::new(),
            })
            .is_empty()
    );
    let area = Rect::new(0, 0, 100, 24);
    let mut buffer = Buffer::empty(area);
    ResultsView::render_themed(
        area,
        &mut buffer,
        &results,
        &resolved.workflow_theme(),
        &resolved.theme.tool,
        &resolved.theme.views,
    );
    resolved
        .theme
        .views
        .finish(area, &mut buffer, LIST_BACKGROUND, true);
    assert_surface("workflow results", &buffer, true);
    let selected = row_containing(&buffer, "reviewer");
    let ordinary = row_containing(&buffer, "builder");
    assert_ne!(buffer[(98, selected)].bg, buffer[(98, ordinary)].bg);
}

fn assert_dracula_overlay_selection(
    name: &str,
    selected: &str,
    unselected: &str,
    draw: impl FnOnce(ratatui::layout::Rect, &mut ratatui::buffer::Buffer, &surfaces::ViewStyles),
) {
    use crate::view_colours_support::{at_text, text};
    use ratatui::{buffer::Buffer, layout::Rect};

    let file = theme_file::builtin("dracula").unwrap();
    let resolved = theme::resolve_with_theme_file(&input(), Some(&file));
    let area = Rect::new(0, 0, 80, 24);
    let mut buffer = Buffer::empty(area);
    draw(area, &mut buffer, &resolved.theme.views);
    assert_surface(name, &buffer, true);

    let selected_bg = at_text(&buffer, selected).bg;
    assert_ne!(selected_bg, at_text(&buffer, unselected).bg, "{name}");
    let selected_y = text(&buffer)
        .iter()
        .position(|row| row.contains(selected))
        .unwrap();
    let y = u16::try_from(selected_y).unwrap();
    assert_eq!(
        buffer[(area.right() - 4, y)].bg,
        selected_bg,
        "{name} selection must reach the right side of the row"
    );
}

#[test]
fn dracula_mcp_highlights_the_selected_server_and_wrapped_form_field() {
    use ratatui::{buffer::Buffer, layout::Rect};
    use talaria_core::mcp::{CardView, FieldView, McpTab, McpView, RowView};
    use talaria_tui::mcp::draw_mcp_with_theme;

    let mut view = McpView {
        title: "MCP servers".into(),
        tab: McpTab::Servers,
        catalogue: true,
        banner: None,
        filter: String::new(),
        placeholder: None,
        rows: ["Files", "Calendar"]
            .map(|name| RowView {
                name: name.into(),
                kind: "stdio".into(),
                label: "connected".into(),
            })
            .into(),
        selected: Some(1),
        status_line: None,
        card: None,
        pending_line: None,
        notice: None,
        footer: "Esc close".into(),
        secret_focus: None,
        page: None,
    };
    assert_dracula_overlay_selection("/mcp", "Calendar", "Files", |area, buffer, views| {
        draw_mcp_with_theme(&view, &|_| 0, area, buffer, views);
    });
    view.card = Some(CardView {
        title: "Server details".into(),
        lines: vec!["Working directory".into()],
        fields: vec![FieldView {
            label: "Folder".into(),
            text: "A directory name with several words".into(),
            secret: None,
            error: None,
            warning: None,
            focused: true,
        }],
        footer: "Esc back".into(),
    });
    let file = theme_file::builtin("dracula").unwrap();
    let resolved = theme::resolve_with_theme_file(&input(), Some(&file));
    let mut buf = Buffer::empty(Rect::new(0, 0, 32, 16));
    draw_mcp_with_theme(&view, &|_| 0, buf.area, &mut buf, &resolved.theme.views);
    assert_surface("/mcp form", &buf, true);
    let first = row_containing(&buf, "Folder");
    let last = row_containing(&buf, "several words");
    assert!(last > first);
    let selection = resolved.elements["dialog.selection"].bg.unwrap();
    for y in first..=last {
        for x in 1..31 {
            assert_eq!(buf[(x, y)].bg, selection, "field at {x}, {y}");
        }
        assert_ne!(buf[(31, y)].bg, selection, "right border");
    }
}

#[test]
fn dracula_session_picker_highlights_the_selected_session_row() {
    use talaria_core::directory::rows::{DirectoryRow, RowKey, RowOrigin};
    use talaria_core::directory::state::{PickerInput, PickerState, update};
    use talaria_tui::session_picker::SessionPickerView;

    let rows = [
        ("first", "Review the parser"),
        ("second", "Read the results"),
    ]
    .map(|(session_id, title)| DirectoryRow {
        key: RowKey {
            profile: "fixture".into(),
            session_id: session_id.into(),
        },
        title: title.into(),
        source: None,
        started_at: Some(1_792_699_900.0),
        details: None,
        message_count: 12,
        running: false,
        model: None,
        origin: RowOrigin::Live,
    });
    let selected = rows[0].key.clone();
    let mut state = PickerState::new();
    update(
        &mut state,
        PickerInput::Opened {
            profiles: vec!["fixture".into()],
            foreground: None,
            scope_note: None,
            cached: vec![],
            generation: 1,
        },
        20,
    );
    update(
        &mut state,
        PickerInput::Listed {
            generation: 1,
            profile: "fixture".into(),
            origin: RowOrigin::Live,
            rows: rows.into(),
            skipped: 0,
        },
        20,
    );
    update(&mut state, PickerInput::SelectRow(selected), 20);

    assert_dracula_overlay_selection(
        "/resume",
        "Review the parser",
        "Read the results",
        |area, buffer, views| {
            SessionPickerView::draw_with_theme(&state, area, buffer, 1_792_700_000.0, views);
        },
    );
}

#[test]
fn dracula_doctor_highlights_the_selected_check_row() {
    use talaria_core::doctor::{Check, CheckId, DoctorView, Report, RestartState, Severity};
    use talaria_tui::doctor_view::draw_doctor_with_theme;

    let mut view = DoctorView::new();
    view.running = false;
    view.report = Some(Report {
        profile: "fixture".into(),
        checks: [
            (CheckId::Talaria, "Client ready"),
            (CheckId::Gateway, "Gateway ready"),
        ]
        .into_iter()
        .map(|(id, summary)| Check {
            id,
            severity: Severity::Ok,
            summary: summary.into(),
            details: vec![],
            fix: None,
        })
        .collect(),
    });

    assert_dracula_overlay_selection(
        "/doctor",
        "Client ready",
        "Gateway ready",
        |area, buffer, views| {
            draw_doctor_with_theme(&view, &RestartState::Idle, area, buffer, views);
        },
    );
}

#[test]
fn dracula_settings_highlights_the_selected_field_row() {
    use talaria_core::settings::{Screen, SettingsRow, SettingsView};
    use talaria_tui::settings::draw_settings_with_theme;

    let view = SettingsView {
        screen: Screen::Browsing,
        profile: "fixture".into(),
        category: "display".into(),
        rows: ["display.compact", "display.timestamps"]
            .into_iter()
            .map(|key| SettingsRow {
                key: key.into(),
                value: "true".into(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };

    assert_dracula_overlay_selection(
        "/settings",
        "Compact",
        "Timestamps",
        |area, buffer, views| draw_settings_with_theme(&view, area, buffer, views),
    );
}

#[test]
fn dracula_permissions_themes_the_rules_and_highlights_the_selected_row() {
    use talaria_core::permissions::permission_rules::{Lists, RulesEffect, RulesReply, RulesState};
    use talaria_tui::permission_rules_view::render_themed;

    let mut state = RulesState::default();
    let Some(RulesEffect::Read(scope)) = state.open("fixture", Some("session"), false) else {
        panic!("the fixture must open the local rules list");
    };
    let lists = Lists::parse(&serde_json::json!({
        "command_allowlist": ["read fixture", "print fixture"],
        "approvals": {"deny": ["remove fixture"]},
    }));
    state.reply(RulesReply::Read(scope, lists));

    assert_dracula_overlay_selection(
        "/permissions rules",
        "read fixture",
        "print fixture",
        |area, buffer, views| render_themed(state.view().unwrap(), area, buffer, views),
    );
}
