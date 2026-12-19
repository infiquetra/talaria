//! Read-only startup inventory for the current session.
use crate::chrome;
use crate::history::word_wrapped;
use crate::theme::surfaces::{ViewStyles, tokens as t};
use crate::tool_cell::ToolTheme;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    text::Line,
    widgets::{Clear, Widget},
};
use talaria_core::session::health::StartupProblem;

/// Render the cached report, returning the clamped scroll position.
pub fn draw(
    problems: &[StartupProblem],
    scroll: usize,
    theme: &ToolTheme,
    views: &ViewStyles,
    area: Rect,
    buf: &mut Buffer,
) -> usize {
    if area.is_empty() {
        return 0;
    }
    Clear.render(area, buf);
    let title = chrome::header(views, "At session start", t::DIALOG_TITLE, theme.title);
    buf.set_line(area.x, area.y, &title, area.width);
    let warning = views.style(t::DIALOG_WARNING, theme.error);
    let text = views.style(t::DIALOG_TEXT, theme.output);
    let muted = views.style(t::DIALOG_MUTED, theme.meta);
    let mut rows = Vec::new();
    let mut add = |message: &str, style| {
        rows.extend(
            word_wrapped(message, area.width)
                .into_iter()
                .map(|line| Line::styled(line, style)),
        );
    };
    if problems.is_empty() {
        add("No startup issues reported.", text);
    }
    for problem in problems {
        match problem {
            StartupProblem::Mcp { name, error } => {
                add(&format!("MCP server {name} failed"), warning);
                if let Some(error) = error {
                    add(error, text);
                }
                add("Use /mcp to check the server now.", muted);
            }
            StartupProblem::Toolset { name, env_vars } => {
                add(&format!("Toolset {name} is unavailable"), warning);
                if env_vars.is_empty() {
                    add("Check the toolset configuration.", muted);
                } else {
                    add(
                        &format!("Check environment variables {}", env_vars.join(", ")),
                        text,
                    );
                }
            }
            StartupProblem::Warning(message) => {
                add("Hermes configuration warning", warning);
                add(message, text);
            }
        }
    }
    let height = usize::from(area.height.saturating_sub(2));
    let end = rows.len().saturating_sub(height);
    let scroll = scroll.min(end);
    for (offset, line) in rows.iter().skip(scroll).take(height).enumerate() {
        buf.set_line(area.x, area.y + 1 + offset as u16, line, area.width);
    }
    let shortcuts = if end > 0 {
        "Esc close · ↑↓ scroll"
    } else {
        "Esc close"
    };
    let footer = chrome::hints_with_note(
        views,
        shortcuts,
        Some("Read-only"),
        t::DIALOG_MUTED,
        theme.meta,
    );
    buf.set_line(area.x, area.bottom() - 1, &footer, area.width);
    views.finish(area, buf, t::DIALOG_BACKGROUND, true);
    scroll
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::*;
    use talaria_app::theme_file;

    fn text(buf: &Buffer) -> String {
        buf.content.iter().map(|cell| cell.symbol()).collect()
    }

    #[test]
    fn session_health_card_uses_themed_chrome_and_names_only() {
        let problems = [
            StartupProblem::Mcp {
                name: "search".into(),
                error: Some("timed out".into()),
            },
            StartupProblem::Toolset {
                name: "weather".into(),
                env_vars: vec!["WEATHER_KEY".into()],
            },
            StartupProblem::Warning("Check your configuration".into()),
        ];
        for depth in [ColorDepth::TrueColor, ColorDepth::None] {
            let inputs = ThemeInputs {
                skin: None,
                skipped: &[],
                follow_hermes_skin: true,
                polarity: (Polarity::Dark, PolaritySource::Config),
                depth: (depth, DepthSource::Config),
                motion: (Motion::Reduced, MotionSource::Config),
                terminal: TerminalColors::default(),
            };
            let file = theme_file::builtin("dracula").unwrap();
            let resolved = resolve_with_theme_file(&inputs, Some(&file));
            let views = &resolved.theme.views;
            let theme = ToolTheme::default();
            for width in [80, 120] {
                let area = Rect::new(0, 0, width, 16);
                let mut buf = Buffer::empty(area);
                assert_eq!(draw(&problems, 0, &theme, views, area, &mut buf), 0);
                let rendered = text(&buf);
                for part in [
                    "At session start",
                    "search",
                    "timed out",
                    "/mcp",
                    "weather",
                    "WEATHER_KEY",
                    "Check your configuration",
                    "Esc close",
                ] {
                    assert!(rendered.contains(part), "{part} missing in {rendered}");
                }
                for (label, token) in [
                    ("At session start", t::DIALOG_TITLE),
                    ("Esc close", t::DIALOG_KEY),
                ] {
                    let index = rendered[..rendered.find(label).unwrap()].chars().count();
                    assert_eq!(
                        buf.content[index].fg,
                        views.style(token, theme.title).fg.unwrap_or_default()
                    );
                }
            }
        }
    }

    #[test]
    fn session_health_no_problems_and_scroll_to_last_problem() {
        let area = Rect::new(0, 0, 40, 7);
        let mut buf = Buffer::empty(area);
        let theme = ToolTheme::default();
        let views = ViewStyles::default();
        draw(&[], 0, &theme, &views, area, &mut buf);
        assert!(text(&buf).contains("No startup issues"));
        let problems = (1..=30)
            .map(|i| StartupProblem::Warning(format!("Warning number {i}")))
            .collect::<Vec<_>>();
        let last = draw(&problems, usize::MAX, &theme, &views, area, &mut buf);
        assert!(last > 0);
        assert!(text(&buf).contains("Warning number 30"));
        assert!(text(&buf).contains("Esc close"));
    }
}
