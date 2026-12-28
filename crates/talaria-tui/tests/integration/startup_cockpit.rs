//! Buffer, theme, workspace, and inline-terminal tests for the Adaptive Startup Cockpit.

use crate::pager_support::row_text;
use crate::support::{ByteSink, probe};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use std::collections::BTreeMap;
use std::time::Instant;
use talaria_app::theme_file::{Base, BorderPreset, Chrome, ColorValue, StyleFields, ThemeFile};
use talaria_core::layout::PanelVisibility;
use talaria_tui::composer::{Composer, ComposerContext};
use talaria_tui::history::PlainCellLines;
use talaria_tui::keys::{Key, KeyCode, KeyKind, KeyMap, Mods};
use talaria_tui::live::{
    CockpitLink, CockpitTarget, ConversationStart, LiveSection, LiveView, PlainTextSection,
    StartupCockpit, StartupDensity,
};
use talaria_tui::pager::Details;
use talaria_tui::terminal::{InlineTerminal, RestoreLink};
use talaria_tui::theme::{
    self, ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource, TerminalColors,
    ThemeInputs,
};
use talaria_tui::workspace::{Workspace, WorkspaceView, menu::MenuState};

fn theme_views(preset: BorderPreset, depth: ColorDepth) -> theme::surfaces::ViewStyles {
    let mut elements = BTreeMap::new();
    elements.insert(
        "status.accent".to_owned(),
        StyleFields {
            fg: Some(ColorValue::Rgb(0xff, 0x99, 0x44)),
            bold: Some(true),
            ..StyleFields::default()
        },
    );
    elements.insert(
        "status.model".to_owned(),
        StyleFields {
            fg: Some(ColorValue::Rgb(0x55, 0xcc, 0xff)),
            bold: Some(true),
            ..StyleFields::default()
        },
    );
    elements.insert(
        "status.warning".to_owned(),
        StyleFields {
            fg: Some(ColorValue::Rgb(0xff, 0xaa, 0x00)),
            bold: Some(true),
            ..StyleFields::default()
        },
    );
    elements.insert(
        "status.attention".to_owned(),
        StyleFields {
            fg: Some(ColorValue::Rgb(0xff, 0x55, 0x88)),
            bold: Some(true),
            ..StyleFields::default()
        },
    );
    let file = ThemeFile {
        name: Some("cockpit-fixture".to_owned()),
        extends: Base::Dark,
        follow_hermes_skin: false,
        palette: BTreeMap::new(),
        roles: BTreeMap::new(),
        elements,
        chrome: Chrome {
            border: preset,
            ..Chrome::default()
        },
    };
    let inputs = ThemeInputs {
        skin: None,
        skipped: &[],
        follow_hermes_skin: false,
        polarity: (Polarity::Dark, PolaritySource::Config),
        depth: (depth, DepthSource::Config),
        motion: (Motion::Full, MotionSource::Default),
        terminal: TerminalColors::default(),
    };
    theme::resolve_with_theme_file(&inputs, Some(&file))
        .theme
        .views
}

fn render_rows(section: &dyn LiveSection, width: u16, height: u16) -> (Buffer, Vec<String>) {
    let area = Rect::new(0, 0, width, height);
    let mut buf = Buffer::empty(area);
    section.render(area, &mut buf);
    let rows = (0..height).map(|y| row_text(&buf, y)).collect::<Vec<_>>();
    (buf, rows)
}

fn find_fg(buf: &Buffer, needle: &str) -> Option<Color> {
    for y in 0..buf.area.height {
        let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
        if let Some(byte_idx) = row.find(needle) {
            let x = row[..byte_idx].chars().count() as u16;
            return Some(buf[(x, y)].fg);
        }
    }
    None
}

fn sample_local_cockpit() -> StartupCockpit {
    StartupCockpit {
        talaria_version: Some("0.9.5".to_owned()),
        link: CockpitLink::Connected,
        target: CockpitTarget::Local,
        profile: Some("default".to_owned()),
        hermes_version: Some("v1.0.0".to_owned()),
        model: Some("claude-sonnet".to_owned()),
        effort: Some("medium".to_owned()),
        working_dir: Some("/home/example/workspace/talaria".to_owned()),
        home_dir: Some("/home/example".to_owned()),
        branch: Some("main".to_owned()),
        authenticated_providers: Some(2),
        fleet_waiting: 0,
        fleet_working: 0,
    }
}

#[test]
fn adaptive_breakpoints_and_config_capping_across_all_three_sizes() {
    let views = theme_views(BorderPreset::Rounded, ColorDepth::TrueColor);
    let cockpit = sample_local_cockpit();

    // Full: rows >= 22 and width >= 64 -> 7 rows.
    for (rows, cols) in [(22, 64), (30, 100), (48, 160)] {
        let start = ConversationStart::from_views(&views)
            .with_density(StartupDensity::Full)
            .with_terminal_rows(rows)
            .with_cockpit(cockpit.clone());
        assert_eq!(start.effective_density(cols), StartupDensity::Full);
        assert_eq!(start.height(cols), 7, "{rows}x{cols}");
    }

    // Compact: rows 16..=21 OR cols 20..=63 -> 3 rows.
    for (rows, cols) in [(16, 80), (21, 100), (30, 63), (24, 20)] {
        let start = ConversationStart::from_views(&views)
            .with_density(StartupDensity::Full)
            .with_terminal_rows(rows)
            .with_cockpit(cockpit.clone());
        assert_eq!(start.effective_density(cols), StartupDensity::Compact);
        assert_eq!(start.height(cols), 3, "{rows}x{cols}");
    }

    // Off: rows < 16 OR cols < 20 -> 0 rows.
    for (rows, cols) in [(15, 100), (14, 80), (30, 19), (10, 15)] {
        let start = ConversationStart::from_views(&views)
            .with_density(StartupDensity::Full)
            .with_terminal_rows(rows)
            .with_cockpit(cockpit.clone());
        assert_eq!(start.effective_density(cols), StartupDensity::Off);
        assert_eq!(start.height(cols), 0, "{rows}x{cols}");
    }

    // Config `compact` caps a wide/tall terminal to compact (never upgrades to full),
    // and config `off` always renders 0 rows.
    let compact_cfg = ConversationStart::from_views(&views)
        .with_density(StartupDensity::Compact)
        .with_terminal_rows(40)
        .with_cockpit(cockpit.clone());
    assert_eq!(compact_cfg.effective_density(120), StartupDensity::Compact);
    assert_eq!(compact_cfg.height(120), 3);

    let off_cfg = ConversationStart::from_views(&views)
        .with_density(StartupDensity::Off)
        .with_terminal_rows(40)
        .with_cockpit(cockpit);
    assert_eq!(off_cfg.effective_density(120), StartupDensity::Off);
    assert_eq!(off_cfg.height(120), 0);
}

#[test]
fn constant_height_from_connecting_to_connected_in_full_and_compact() {
    let views = theme_views(BorderPreset::Rounded, ColorDepth::TrueColor);
    let connecting_cockpit = StartupCockpit {
        talaria_version: Some("0.9.5".to_owned()),
        link: CockpitLink::Connecting,
        target: CockpitTarget::Local,
        working_dir: Some("/home/example/workspace/talaria".to_owned()),
        home_dir: Some("/home/example".to_owned()),
        ..StartupCockpit::default()
    };
    let connected_cockpit = sample_local_cockpit();

    for (rows, cols, expected_height) in [(30, 100, 7), (18, 80, 3), (30, 50, 3)] {
        let frame1 = ConversationStart::from_views(&views)
            .with_terminal_rows(rows)
            .with_cockpit(connecting_cockpit.clone());
        let frame2 = ConversationStart::from_views(&views)
            .with_terminal_rows(rows)
            .with_cockpit(connected_cockpit.clone());

        assert_eq!(frame1.height(cols), expected_height, "{rows}x{cols} frame1");
        assert_eq!(frame2.height(cols), expected_height, "{rows}x{cols} frame2");

        let (_, rows1) = render_rows(&frame1, cols, expected_height);
        let (_, rows2) = render_rows(&frame2, cols, expected_height);
        let text1 = rows1.join("\n");
        let text2 = rows2.join("\n");
        assert!(
            text1.contains("Connecting"),
            "Frame 1 missing connecting placeholder at {rows}x{cols}:\n{text1}"
        );
        assert!(
            text2.contains("local:default"),
            "Frame 2 missing populated local target at {rows}x{cols}:\n{text2}"
        );
        assert!(
            !text2.contains("Connecting"),
            "Frame 2 still shows Connecting at {rows}x{cols}:\n{text2}"
        );
    }
}

#[test]
fn two_zone_content_covers_local_remote_zero_providers_fleet_and_sanitization() {
    let views = theme_views(BorderPreset::Rounded, ColorDepth::TrueColor);

    // 1. Local connected posture + default actions.
    let local = ConversationStart::from_views(&views)
        .with_terminal_rows(30)
        .with_cockpit(sample_local_cockpit());
    let (buf, rows) = render_rows(&local, 100, 7);
    let text = rows.join("\n");
    assert!(text.contains("Talaria v0.9.5"), "{text}");
    assert!(text.contains("local:default"), "{text}");
    assert!(text.contains("Hermes v1.0.0"), "{text}");
    assert!(text.contains("claude-sonnet (medium)"), "{text}");
    assert!(text.contains("~/workspace/talaria (main)"), "{text}");
    for cmd in ["/resume", "/workflows", "/model", "/doctor"] {
        assert!(text.contains(cmd), "missing {cmd}:\n{text}");
    }
    assert_eq!(
        find_fg(&buf, "claude-sonnet"),
        Some(Color::Rgb(0x55, 0xcc, 0xff))
    );

    // 2. Remote target identity (`remote:<name>` + verified host + non-default profile).
    let remote_cockpit = StartupCockpit {
        target: CockpitTarget::Remote {
            name: Some("work".to_owned()),
            host: Some("gateway.example.invalid:8443".to_owned()),
        },
        profile: Some("ops".to_owned()),
        ..sample_local_cockpit()
    };
    let remote = ConversationStart::from_views(&views)
        .with_terminal_rows(30)
        .with_cockpit(remote_cockpit);
    let (_, rows) = render_rows(&remote, 100, 7);
    let text = rows.join("\n");
    assert!(text.contains("remote:work"), "{text}");
    assert!(text.contains("gateway.example.invalid:8443"), "{text}");
    assert!(text.contains("(ops)"), "{text}");
    assert!(
        text.contains("/hosts") && !text.contains("/doctor"),
        "the health check works with the Hermes on this computer only:\n{text}"
    );

    // 3. Zero authenticated providers -> `/providers` primary callout with warning token.
    let no_providers_cockpit = StartupCockpit {
        model: None,
        effort: None,
        authenticated_providers: Some(0),
        ..sample_local_cockpit()
    };
    let no_providers = ConversationStart::from_views(&views)
        .with_terminal_rows(30)
        .with_cockpit(no_providers_cockpit);
    let (buf, rows) = render_rows(&no_providers, 100, 7);
    let text = rows.join("\n");
    assert!(text.contains("no provider configured"), "{text}");
    assert!(
        rows[3].contains("/providers"),
        "row 3 should lead with /providers:\n{text}"
    );
    assert!(rows[3].contains("Connect a model provider"), "{text}");
    assert_eq!(
        find_fg(&buf, "/providers"),
        Some(Color::Rgb(0xff, 0xaa, 0x00))
    );
    assert_eq!(
        find_fg(&buf, "no provider configured"),
        Some(Color::Rgb(0xff, 0xaa, 0x00))
    );

    // 3b. Unknown provider count (None, e.g. partial catalogue) avoids the zero-provider warning
    //     and keeps `/resume` primary instead of `/providers`.
    let unknown_providers_cockpit = StartupCockpit {
        authenticated_providers: None,
        ..sample_local_cockpit()
    };
    let unknown_providers = ConversationStart::from_views(&views)
        .with_terminal_rows(30)
        .with_cockpit(unknown_providers_cockpit);
    let (_, rows) = render_rows(&unknown_providers, 100, 7);
    let text = rows.join("\n");
    assert!(!text.contains("no provider configured"), "{text}");
    assert!(
        rows[3].contains("/resume"),
        "unknown provider count should keep /resume primary:\n{text}"
    );
    assert!(!text.contains("/providers"), "{text}");

    // 4. Waiting / working fleet sessions -> `/fleet` primary callout with attention token.
    let fleet_cockpit = StartupCockpit {
        fleet_waiting: 2,
        fleet_working: 1,
        ..sample_local_cockpit()
    };
    let fleet = ConversationStart::from_views(&views)
        .with_terminal_rows(30)
        .with_cockpit(fleet_cockpit);
    let (buf, rows) = render_rows(&fleet, 100, 7);
    let text = rows.join("\n");
    assert!(
        rows[3].contains("/fleet"),
        "row 3 should lead with /fleet:\n{text}"
    );
    assert!(
        rows[3].contains("2 waiting") && rows[3].contains("1 working"),
        "{text}"
    );
    assert_eq!(find_fg(&buf, "/fleet"), Some(Color::Rgb(0xff, 0x55, 0x88)));

    // 5. Untrusted control and bidi characters are sanitized.
    let hostile = StartupCockpit {
        profile: Some("bad\x1b[31m\u{202e}prof".to_owned()),
        branch: Some("feat\x07\x1b]0;title\x07".to_owned()),
        ..sample_local_cockpit()
    };
    let safe = ConversationStart::from_views(&views)
        .with_terminal_rows(30)
        .with_cockpit(hostile);
    let (_, rows) = render_rows(&safe, 100, 7);
    let text = rows.join("\n");
    assert!(!text.contains('\x1b'), "escape sequence leaked:\n{text:?}");
    assert!(
        !text.contains('\u{202e}'),
        "bidi override leaked:\n{text:?}"
    );
}

#[test]
fn border_presets_and_theme_tokens_apply_identically_in_inline_and_workspace() {
    let cockpit = sample_local_cockpit();

    for preset in [
        BorderPreset::Rounded,
        BorderPreset::Ascii,
        BorderPreset::None,
    ] {
        let views = theme_views(preset, ColorDepth::TrueColor);
        let inline = ConversationStart::from_views(&views)
            .with_terminal_rows(30)
            .with_cockpit(cockpit.clone());
        let (inline_buf, inline_rows) = render_rows(&inline, 80, 7);
        let inline_text = inline_rows.join("\n");

        // Render the exact same cockpit inside `--workspace` mode.
        let footer_section = PlainTextSection::new("composer");
        let footer = LiveView {
            sections: vec![&footer_section],
        };
        let ws_view = WorkspaceView {
            entries: &[],
            details: Details::Expanded,
            panel: PanelVisibility::Dismissed,
            checklist: None,
            checklist_expanded: false,
            menu: MenuState::hidden(),
            footer: &footer,
            work: None,
        };
        let mut ws_buf = Buffer::empty(Rect::new(0, 0, 100, 30));
        Workspace::default().draw_with_cockpit(
            &ws_view,
            ws_buf.area,
            &mut ws_buf,
            &PlainCellLines,
            &talaria_tui::checklist::ChecklistStyle::default(),
            None,
            None,
            &views,
            Some(&cockpit),
            StartupDensity::Full,
        );
        let ws_text = (0..ws_buf.area.height)
            .map(|y| row_text(&ws_buf, y))
            .collect::<Vec<_>>()
            .join("\n");

        for (label, text, buf) in [
            ("inline", &inline_text, &inline_buf),
            ("workspace", &ws_text, &ws_buf),
        ] {
            assert!(
                text.contains("Talaria v0.9.5"),
                "{preset:?} {label}:\n{text}"
            );
            assert!(
                text.contains("local:default"),
                "{preset:?} {label}:\n{text}"
            );
            assert!(
                text.contains("claude-sonnet"),
                "{preset:?} {label}:\n{text}"
            );
            assert_eq!(
                find_fg(buf, "/resume"),
                Some(Color::Rgb(0xff, 0x99, 0x44)),
                "{preset:?} {label} accent token"
            );
            assert_eq!(
                find_fg(buf, "claude-sonnet"),
                Some(Color::Rgb(0x55, 0xcc, 0xff)),
                "{preset:?} {label} model token"
            );
            match preset {
                BorderPreset::Rounded => {
                    assert!(text.contains('╭') || text.contains('━'), "{label}:\n{text}");
                }
                BorderPreset::Ascii => {
                    assert!(text.contains("+-------"), "{label}:\n{text}");
                    assert!(text.contains(" | "), "{label}:\n{text}");
                    assert!(
                        !text.contains('╭') && !text.contains('━') && !text.contains('·'),
                        "{label}:\n{text}"
                    );
                }
                BorderPreset::None => {
                    for forbidden in ['╭', '━', '╸', '┻', '┳', '╰', '╯', '╱', '+'] {
                        assert!(
                            !text.contains(forbidden),
                            "{label} had {forbidden:?}:\n{text}"
                        );
                    }
                }
                _ => {}
            }
        }
    }

    // `colors = "none"` strips foreground colors in both inline and workspace views.
    let mono_views = theme_views(BorderPreset::Rounded, ColorDepth::None);
    let mono = ConversationStart::from_views(&mono_views)
        .with_terminal_rows(30)
        .with_cockpit(cockpit);
    let (mono_buf, _) = render_rows(&mono, 80, 7);
    assert_eq!(find_fg(&mono_buf, "/resume"), Some(Color::Reset));
    assert_eq!(find_fg(&mono_buf, "claude-sonnet"), Some(Color::Reset));
}

#[test]
fn inline_typing_keeps_cockpit_steady_with_zero_keystroke_1_jump_and_zero_scrollback_lines() {
    let cols = 100u16;
    let rows = 30u16;
    let views = theme_views(BorderPreset::Rounded, ColorDepth::TrueColor);
    let sink = ByteSink::default();
    let mut term = InlineTerminal::new(
        sink.clone(),
        (cols, rows),
        11,
        probe(true, false, Some((0, 0))),
        RestoreLink::detached(),
    )
    .expect("inline terminal");
    let mut vt = vt100::Parser::new(rows, cols, 200);
    vt.process(&sink.take());

    let mut composer = Composer::from_startup(KeyMap::defaults(), vec![], false);
    let status = PlainTextSection::new("status ready");

    let composer_top_row = |vt: &vt100::Parser| -> Option<u16> {
        let screen = vt.screen();
        (0..rows).find(|&y| {
            let line: String = (0..cols)
                .map(|x| screen.cell(y, x).map_or(" ", vt100::Cell::contents))
                .collect();
            line.contains("New conversation")
        })
    };

    // Frame 1: Connecting on empty conversation.
    let connecting = ConversationStart::from_views(&views)
        .with_terminal_rows(rows)
        .with_cockpit(StartupCockpit {
            talaria_version: Some("0.9.5".to_owned()),
            link: CockpitLink::Connecting,
            working_dir: Some("/home/example/workspace/talaria".to_owned()),
            home_dir: Some("/home/example".to_owned()),
            ..StartupCockpit::default()
        });
    {
        let comp = composer
            .section(cols, 5)
            .in_conversation("New conversation", true);
        let live = LiveView {
            sections: vec![&connecting, &comp, &status],
        };
        term.draw_live(&live).expect("frame 1");
    }
    vt.process(&sink.take());
    let y_connecting = composer_top_row(&vt).expect("composer on frame 1");

    // Frame 2: Connected, still empty draft.
    let connected = ConversationStart::from_views(&views)
        .with_terminal_rows(rows)
        .with_cockpit(sample_local_cockpit());
    {
        let comp = composer
            .section(cols, 5)
            .in_conversation("New conversation", true);
        let live = LiveView {
            sections: vec![&connected, &comp, &status],
        };
        term.draw_live(&live).expect("frame 2");
    }
    vt.process(&sink.take());
    let y_connected = composer_top_row(&vt).expect("composer on frame 2");
    assert_eq!(
        y_connecting, y_connected,
        "composer jumped between Connecting and Connected"
    );

    // Frame 3: User types "Explain " into the empty conversation — cockpit MUST stay steady!
    let now = Instant::now();
    for ch in "Explain ".chars() {
        composer.handle_key(
            Key {
                code: KeyCode::Char(ch),
                mods: Mods::default(),
                kind: KeyKind::Press,
            },
            ComposerContext {
                turn_running: false,
            },
            now,
        );
    }
    {
        let comp = composer
            .section(cols, 5)
            .in_conversation("New conversation", true);
        let live = LiveView {
            sections: vec![&connected, &comp, &status],
        };
        term.draw_live(&live).expect("frame 3 typing");
    }
    vt.process(&sink.take());
    let y_typing = composer_top_row(&vt).expect("composer on frame 3");
    assert_eq!(
        y_connected, y_typing,
        "composer jumped on keystroke 1 while typing on an empty conversation"
    );

    // Verify 0 lines entered terminal scrollback during Connecting -> Connected -> Typing.
    vt.screen_mut().set_scrollback(200);
    assert_eq!(
        vt.screen().scrollback(),
        0,
        "startup cockpit must never commit lines to scrollback"
    );
    vt.screen_mut().set_scrollback(0);

    // Turn 1 submitted: cockpit dismissed, only the prompt enters scrollback.
    term.commit_lines(vec![ratatui::text::Line::from("You: Explain ")])
        .expect("commit user turn");
    composer.clear();
    {
        let comp = composer.section(cols, 5).in_conversation("Message", true);
        let live = LiveView {
            sections: vec![&comp, &status],
        };
        term.draw_live(&live).expect("frame 4 after submit");
    }
    vt.process(&sink.take());
    let visible = vt.screen().contents();
    assert!(visible.contains("You: Explain "), "{visible}");
    assert!(
        !visible.contains("Resume a session") && !visible.contains("Talaria v0.9.5"),
        "cockpit lines lingered after submit:\n{visible}"
    );
}

#[test]
fn workspace_mode_honors_adaptive_breakpoints_and_off_setting() {
    let views = theme_views(BorderPreset::Rounded, ColorDepth::TrueColor);
    let cockpit = sample_local_cockpit();
    let footer_section = PlainTextSection::new("composer");
    let footer = LiveView {
        sections: vec![&footer_section],
    };
    let ws_view = WorkspaceView {
        entries: &[],
        details: Details::Expanded,
        panel: PanelVisibility::Dismissed,
        checklist: None,
        checklist_expanded: false,
        menu: MenuState::hidden(),
        footer: &footer,
        work: None,
    };

    let draw_ws = |width, height, density| {
        let mut buf = Buffer::empty(Rect::new(0, 0, width, height));
        Workspace::default().draw_with_cockpit(
            &ws_view,
            buf.area,
            &mut buf,
            &PlainCellLines,
            &talaria_tui::checklist::ChecklistStyle::default(),
            None,
            None,
            &views,
            Some(&cockpit),
            density,
        );
        (0..height)
            .map(|y| row_text(&buf, y))
            .collect::<Vec<_>>()
            .join("\n")
    };

    // Full at 100x30.
    let full = draw_ws(100, 30, StartupDensity::Full);
    assert!(
        full.contains("Talaria v0.9.5") && full.contains("Resume a session"),
        "{full}"
    );

    // Compact at 80x18 (switches to 2-3 row compact band without the 7-row wing description).
    let compact = draw_ws(80, 18, StartupDensity::Full);
    assert!(
        compact.contains("Talaria") && compact.contains("/resume"),
        "{compact}"
    );
    assert!(!compact.contains("Resume a session"), "{compact}");

    // Hidden below 16 rows (80x14).
    let short = draw_ws(80, 14, StartupDensity::Full);
    assert!(
        !short.contains("Talaria") && !short.contains("/resume"),
        "{short}"
    );

    // Hidden when `[ui] startup_header = "off"` even on a large screen.
    let off = draw_ws(100, 30, StartupDensity::Off);
    assert!(
        !off.contains("Talaria") && !off.contains("/resume"),
        "{off}"
    );
}

#[test]
fn workspace_startup_notice_stays_above_cockpit_and_connecting_does_not_shift_title() {
    use ratatui::text::Line;
    use talaria_core::session::{Cell, CellId, UserCell};
    use talaria_tui::pager::TranscriptEntry;

    let views = theme_views(BorderPreset::Rounded, ColorDepth::TrueColor);
    let footer_section = PlainTextSection::new("composer");
    let footer = LiveView {
        sections: vec![&footer_section],
    };

    // Frame 1 (Connecting) and Frame 2 (Connected) in 100x29 workspace with identical footer
    // height must draw the cockpit title on the exact same row (zero 1-row attach jump).
    let connecting_cockpit = StartupCockpit {
        talaria_version: Some("0.9.5".to_owned()),
        link: CockpitLink::Connecting,
        target: CockpitTarget::Local,
        profile: Some("default".to_owned()),
        ..StartupCockpit::default()
    };
    let connected_cockpit = sample_local_cockpit();
    let empty_view = WorkspaceView {
        entries: &[],
        details: Details::Expanded,
        panel: PanelVisibility::Docked,
        checklist: None,
        checklist_expanded: false,
        menu: MenuState::hidden(),
        footer: &footer,
        work: None,
    };

    let render_at = |view: &WorkspaceView<'_>, cockpit: &StartupCockpit| {
        let mut buf = Buffer::empty(Rect::new(0, 0, 100, 29));
        Workspace::default().draw_with_cockpit(
            view,
            buf.area,
            &mut buf,
            &PlainCellLines,
            &talaria_tui::checklist::ChecklistStyle::default(),
            None,
            None,
            &views,
            Some(cockpit),
            StartupDensity::Full,
        );
        (0..29).map(|y| row_text(&buf, y)).collect::<Vec<_>>()
    };

    let rows_connecting = render_at(&empty_view, &connecting_cockpit);
    let rows_connected = render_at(&empty_view, &connected_cockpit);
    let title_connecting = rows_connecting
        .iter()
        .position(|row| row.contains("Talaria v0.9.5"))
        .expect("connecting title row");
    let title_connected = rows_connected
        .iter()
        .position(|row| row.contains("Talaria v0.9.5"))
        .expect("connected title row");
    assert_eq!(
        title_connecting, title_connected,
        "workspace cockpit shifted on attach: connecting row {title_connecting} vs connected row {title_connected}"
    );
    assert_eq!(
        rows_connecting
            .iter()
            .filter(|row| row.contains("Connecting to Hermes"))
            .count(),
        1,
        "connecting banner must appear once inside the cockpit: {rows_connecting:?}"
    );

    // A startup config notice rendered as TranscriptEntry::Lines stays visible above the cockpit.
    let notice_lines = vec![Line::from(
        "warning: unknown [ui] startup_header value; using full",
    )];
    let with_notice = WorkspaceView {
        entries: &[TranscriptEntry::Lines(&notice_lines)],
        details: Details::Expanded,
        panel: PanelVisibility::Docked,
        checklist: None,
        checklist_expanded: false,
        menu: MenuState::hidden(),
        footer: &footer,
        work: None,
    };
    let rows_notice = render_at(&with_notice, &connected_cockpit);
    let notice_row = rows_notice
        .iter()
        .position(|row| row.contains("unknown [ui] startup_header"))
        .expect("startup notice row");
    let cockpit_row = rows_notice
        .iter()
        .position(|row| row.contains("Talaria v0.9.5"))
        .expect("cockpit must stay visible below startup notice");
    assert!(
        notice_row < cockpit_row,
        "startup notice (row {notice_row}) must appear above cockpit (row {cockpit_row})"
    );

    // Once a real user turn cell exists, the cockpit is suppressed.
    let user_cell = Cell::User(UserCell {
        id: CellId::new(1),
        text: "Hello".to_owned(),
        expanded_paste: None,
    });
    let with_turn = WorkspaceView {
        entries: &[
            TranscriptEntry::Lines(&notice_lines),
            TranscriptEntry::Cell(&user_cell),
        ],
        details: Details::Expanded,
        panel: PanelVisibility::Docked,
        checklist: None,
        checklist_expanded: false,
        menu: MenuState::hidden(),
        footer: &footer,
        work: None,
    };
    let rows_turn = render_at(&with_turn, &connected_cockpit);
    assert!(
        !rows_turn.iter().any(|row| row.contains("Talaria v0.9.5")),
        "cockpit must hide once a user turn exists: {rows_turn:?}"
    );
}

#[test]
fn overriding_workspace_empty_recolors_cockpit_muted_text() {
    let mut elements = BTreeMap::new();
    elements.insert(
        "workspace.empty".to_owned(),
        StyleFields {
            fg: Some(ColorValue::Rgb(0x44, 0xdd, 0x88)),
            ..StyleFields::default()
        },
    );
    let file = ThemeFile {
        name: Some("muted-override-fixture".to_owned()),
        extends: Base::Dark,
        follow_hermes_skin: false,
        palette: BTreeMap::new(),
        roles: BTreeMap::new(),
        elements,
        chrome: Chrome::default(),
    };
    let inputs = ThemeInputs {
        skin: None,
        skipped: &[],
        follow_hermes_skin: false,
        polarity: (Polarity::Dark, PolaritySource::Config),
        depth: (ColorDepth::TrueColor, DepthSource::Config),
        motion: (Motion::Full, MotionSource::Default),
        terminal: TerminalColors::default(),
    };
    let views = theme::resolve_with_theme_file(&inputs, Some(&file))
        .theme
        .views;
    let start = ConversationStart::from_views(&views)
        .with_density(StartupDensity::Full)
        .with_terminal_rows(30)
        .with_cockpit(sample_local_cockpit());
    let (buf, rows) = render_rows(&start, 80, start.height(80));
    let muted_row = rows
        .iter()
        .position(|row| row.contains("Resume a session"))
        .expect("muted action description row");
    let byte_pos = rows[muted_row]
        .find("Resume a session")
        .expect("muted action column");
    let col = rows[muted_row][..byte_pos].chars().count() as u16;
    assert_eq!(
        buf[(col, muted_row as u16)].fg,
        Color::Rgb(0x44, 0xdd, 0x88),
        "overriding workspace.empty must recolor cockpit muted descriptions (row={:?}, col={col})",
        rows[muted_row]
    );
}
