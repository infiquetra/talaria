//! Catalogue overrides reach every current inline surface and terminal bytes.
use crate::color;
use crate::support;

use ratatui::style::{Color, Style};
use std::collections::BTreeMap;
use talaria_app::theme_file::{
    self, Base, BorderPreset, Chrome, ColorValue, StyleFields, ThemeFile,
};
use talaria_core::session::{Cell, CellId, ReasoningCell, ToolCell, ToolStatus};
use talaria_tui::composer::Composer;
use talaria_tui::history::CellLines;
use talaria_tui::keys::KeyMap;
use talaria_tui::live::{LiveSection, LiveView};
use talaria_tui::markdown::{MarkdownOptions, MarkdownTheme, render_markdown};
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
    let theme = result.theme;
    let sink = support::ByteSink::default();
    let mut term = InlineTerminal::new(
        sink.clone(),
        (100, 24),
        4,
        support::probe(true, false, Some((0, 23))),
        RestoreLink::detached(),
    )
    .unwrap();
    let mut lines = render_markdown(
        "# Heading",
        &MarkdownOptions {
            width: 100,
            theme: theme.markdown.clone(),
            color: true,
            base_style: Style::default(),
        },
    );
    lines.extend(
        theme::cells::ThemedCells {
            theme: &theme,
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
    lines.extend(tool_lines(
        &ToolCell {
            id: CellId::new(2),
            tool_id: "fixture".into(),
            name: "terminal".into(),
            context: None,
            args: None,
            labels: vec![],
            status: ToolStatus::Succeeded,
            progress: None,
            summary: None,
            result: None,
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
    ));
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
