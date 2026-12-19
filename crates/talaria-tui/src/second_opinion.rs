//! The second opinion confirmation card inside the live session.

use std::cell::Cell;

use ratatui::{buffer::Buffer, layout::Rect, style::Style, text::Line};
use talaria_app::app::SecondOpinionPlan;

use crate::{
    chrome::{self, InlineCard},
    history::{sanitize, wrap_lines},
    live::LiveSection,
    theme::surfaces::{ViewStyles, tokens as t},
};

const MIN_WIDTH: u16 = 44;
const MAX_WIDTH: u16 = 120;

/// Shows which revisions, providers and budget the operator is confirming.
pub struct Card<'a> {
    pub plan: &'a SecondOpinionPlan,
    pub views: &'a ViewStyles,
    pub answer: &'a str,
    /// Tracks whether this render painted the entire plan and confirmation prompt.
    pub drawn: &'a Cell<bool>,
}

impl LiveSection for Card<'_> {
    fn height(&self, width: u16) -> u16 {
        if width == 0 {
            return 0;
        }
        u16::try_from(self.rows(width.min(MAX_WIDTH)).len().max(1)).unwrap_or(u16::MAX)
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        self.drawn.set(false);
        let area = area.intersection(buf.area);
        if area.is_empty() {
            return;
        }
        let width = area.width.min(MAX_WIDTH);
        let rows = self.rows(width);
        let complete = !rows.is_empty() && rows.len() <= usize::from(area.height);
        let rows = if complete {
            rows
        } else {
            vec![self.resize_hint(width)]
        };
        let painted = Rect::new(area.x, area.y, width, rows.len() as u16);
        for (y, line) in (painted.top()..painted.bottom()).zip(rows) {
            buf.set_line(painted.x, y, &line, painted.width);
        }
        self.views.finish(painted, buf, t::DIALOG_TEXT, false);
        self.drawn.set(complete);
    }
}

impl Card<'_> {
    fn rows(&self, width: u16) -> Vec<Line<'static>> {
        if width < MIN_WIDTH {
            return Vec::new();
        }
        let views = self.views;
        let plan = self.plan;
        let frame = InlineCard::new(
            "Second opinion plan",
            width,
            Some(views.border_set()),
            views.inline(t::DIALOG_BORDER, Style::new()),
            views.inline(t::DIALOG_TITLE, Style::new().bold()),
        );
        let normal = views.inline(t::DIALOG_TEXT, Style::new());
        let muted = views.inline(t::DIALOG_MUTED, Style::new().dim());
        let input = views.inline(t::DIALOG_INPUT, Style::new().bold());
        let base = plan.base.get(..12).unwrap_or(&plan.base);
        let head = plan.head.get(..12).unwrap_or(&plan.head);
        let mut body = vec![Line::styled(
            format!(
                "Diff {}..{} · {} {} · {} bytes",
                sanitize(base),
                sanitize(head),
                plan.files,
                if plan.files == 1 { "file" } else { "files" },
                plan.diff_bytes,
            ),
            normal,
        )];
        let [first, second, third] = &plan.reviewers;
        let assignments = [
            ("survey (collect diff)".to_owned(), first),
            (format!("Review ({})", sanitize(first.lens)), first),
            (format!("Review ({})", sanitize(second.lens)), second),
            (format!("Review ({})", sanitize(third.lens)), third),
            ("judge (verify and synthesize)".to_owned(), third),
        ];
        let inner = frame.inner_width();
        for (role, reviewer) in assignments {
            let route = format!(
                "{} / {}",
                sanitize(&reviewer.provider),
                sanitize(&reviewer.model)
            );
            let assignment = Line::styled(format!("{role} · {route}"), normal);
            if assignment.width() <= usize::from(inner) {
                body.push(assignment);
            } else {
                body.push(Line::styled(role, normal));
                body.push(Line::styled(format!("  {route}"), normal));
            }
        }
        body.extend([
            Line::styled(
                format!(
                    "Token budget {} · Estimated cost {}",
                    plan.budget_tokens,
                    sanitize(&plan.cost),
                ),
                normal,
            ),
            Line::styled(format!("Answer {}", sanitize(self.answer)), input),
            chrome::hints_with_note(
                views,
                "Esc decline",
                Some("Type yes then Enter to run"),
                t::DIALOG_MUTED,
                muted,
            ),
        ]);
        // Wrap with the buffer's grapheme widths so the consent details can never be clipped.
        frame.render(wrap_lines(body, inner))
    }

    fn resize_hint(&self, width: u16) -> Line<'static> {
        let warning = Style::new().bold();
        for (shortcut, note) in [("Esc decline", "Resize to see the plan"), ("Esc", "Resize")] {
            let line = chrome::hints_with_note(
                self.views,
                shortcut,
                Some(note),
                t::DIALOG_WARNING,
                warning,
            );
            if line.width() <= usize::from(width) {
                return line;
            }
        }
        chrome::hints(self.views, "Esc", t::DIALOG_WARNING, warning)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{
        ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource, TerminalColors,
        ThemeInputs, resolve_with_theme_file,
    };
    use ratatui::style::Color;
    use talaria_core::providers::OpinionReviewer;

    fn plan() -> SecondOpinionPlan {
        SecondOpinionPlan {
            base: "123456789abc0000000000000000000000000000".into(),
            head: "abcdef0123450000000000000000000000000000".into(),
            files: 7,
            diff_bytes: 9216,
            reviewers: [
                ("correctness", "vendor-one", "vendor-one/model-v1"),
                ("security", "vendor-two", "vendor-two/model-v2"),
                ("simplicity", "vendor-three", "vendor-three/model-v3"),
            ]
            .map(|(lens, provider, model)| OpinionReviewer {
                lens,
                provider: provider.into(),
                model: model.into(),
            }),
            budget_tokens: 120000,
            cost: "unknown".into(),
        }
    }

    fn render(card: &Card<'_>, width: u16, height: u16) -> Buffer {
        let area = Rect::new(2, 1, width, height);
        let mut buf = Buffer::empty(area);
        card.render(area, &mut buf);
        buf
    }

    fn rows(buf: &Buffer) -> Vec<String> {
        (buf.area.top()..buf.area.bottom())
            .map(|y| {
                (buf.area.left()..buf.area.right())
                    .map(|x| buf[(x, y)].symbol())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn draws_revisions_budget_and_every_provider_assignment() {
        let plan = plan();
        let views = ViewStyles::default();
        let drawn = Cell::new(false);
        let card = Card {
            plan: &plan,
            views: &views,
            answer: "ye",
            drawn: &drawn,
        };
        for width in [60, 80, 120] {
            let buf = render(&card, width, card.height(width));
            let displayed = rows(&buf).join("\n");
            assert!(drawn.get());
            for text in [
                "Second opinion plan",
                "123456789abc..abcdef012345",
                "7 files · 9216 bytes",
                "Review (correctness)",
                "Review (security)",
                "Review (simplicity)",
                "Token budget 120000 · Estimated cost unknown",
                "Answer ye",
                "Type yes then Enter to run",
                "Esc decline",
            ] {
                assert!(
                    displayed.contains(text),
                    "{text} missing at {width}\n{displayed}"
                );
            }
            assert_eq!(
                displayed
                    .matches("vendor-one / vendor-one/model-v1")
                    .count(),
                2
            );
            assert_eq!(
                displayed
                    .matches("vendor-two / vendor-two/model-v2")
                    .count(),
                1
            );
            assert_eq!(
                displayed
                    .matches("vendor-three / vendor-three/model-v3")
                    .count(),
                2
            );
            let lines = rows(&buf);
            for (role, staff) in [
                ("survey (collect diff)", "vendor-one"),
                ("judge (verify and synthesize)", "vendor-three"),
            ] {
                let row = lines.iter().position(|line| line.contains(role)).unwrap();
                assert!(lines[row].contains(staff) || lines[row + 1].contains(staff));
            }
        }
    }

    #[test]
    fn wrapped_models_need_every_row_before_confirmation() {
        let mut plan = plan();
        plan.reviewers[1].model = format!("vendor-two/{}-revision-1234", "long-name-".repeat(7));
        let views = ViewStyles::default();
        let drawn = Cell::new(false);
        let card = Card {
            plan: &plan,
            views: &views,
            answer: "yes",
            drawn: &drawn,
        };
        let width = 48;
        let height = card.height(width);
        let contents: String = rows(&render(&card, width, height))
            .iter()
            .filter_map(|line| line.strip_prefix("│ ")?.strip_suffix(" │"))
            .map(str::trim_end)
            .collect();
        assert!(drawn.get());
        assert!(contents.contains(&plan.reviewers[1].model));

        for (width, height) in [(width, height - 1), (20, height), (0, height), (80, 0)] {
            drawn.set(true);
            let displayed = rows(&render(&card, width, height)).join("\n");
            assert!(!drawn.get());
            if width > 0 && height > 0 {
                assert!(displayed.contains("Resize"));
                assert!(displayed.contains("Esc"));
                assert!(!displayed.contains("Type yes"));
            }
        }
    }

    #[test]
    fn sanitizes_plan_values_and_uses_themed_colorless_chrome() {
        let mut plan = plan();
        plan.reviewers[1].provider = "vendor\x07-two".into();
        plan.reviewers[1].model = "model\u{202e}-v2".into();
        plan.cost = "$0.85\nupper estimate".into();
        let mut theme = talaria_app::theme_file::builtin("dracula").unwrap();
        theme.chrome.border = crate::theme::BorderPreset::Ascii;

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
            let theme = resolve_with_theme_file(&inputs, Some(&theme));
            let views = &theme.theme.views;
            let drawn = Cell::new(false);
            let card = Card {
                plan: &plan,
                views,
                answer: "yes\r",
                drawn: &drawn,
            };
            let buf = render(&card, 80, card.height(80));
            assert!(drawn.get());
            let displayed = rows(&buf).join("\n");
            assert!(displayed.starts_with("+- Second opinion plan"));
            assert!(displayed.contains("vendor␇-two / model‹U+202E›-v2"));
            assert!(displayed.contains("Estimated cost $0.85␊upper estimate"));
            assert!(displayed.contains("Answer yes␍"));
            assert!(buf.content.iter().all(|cell| cell.bg == Color::Reset));
            if depth == ColorDepth::None {
                assert!(buf.content.iter().all(|cell| cell.fg == Color::Reset
                    && cell.underline_color == Color::Reset));
            } else {
                assert!(buf.content.iter().any(|cell| cell.fg != Color::Reset));
            }
        }
    }
}
