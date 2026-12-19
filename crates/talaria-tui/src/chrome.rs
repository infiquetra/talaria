//! Shared layout and styling for command cards and overlay controls.

use crate::history::{sanitize, word_wrapped, wrap_lines};
use crate::theme::surfaces::{Token, ViewStyles, tokens as t};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    symbols::border::Set,
    text::{Line, Span},
    widgets::{Paragraph, Widget, Wrap},
};
use unicode_width::UnicodeWidthStr;

/// Reserve space for the frame before laying out the contents. A narrow card
/// uses a separate, wrapped title. Blank border glyphs retain the same inset.
pub(crate) struct InlineCard<'a> {
    title: &'a str,
    width: u16,
    frame: Option<Set<'static>>,
    border: Style,
    heading: Style,
}

impl<'a> InlineCard<'a> {
    pub(crate) fn new(
        title: &'a str,
        width: u16,
        frame: Option<Set<'static>>,
        border: Style,
        heading: Style,
    ) -> Self {
        Self {
            title,
            width,
            frame: frame.filter(|_| usize::from(width) >= title.width() + 5),
            border: Style { bg: None, ..border },
            heading: Style {
                bg: None,
                ..heading
            },
        }
    }

    pub(crate) fn inner_width(&self) -> u16 {
        if self.frame.is_some() {
            self.width - 4
        } else {
            self.width
        }
    }

    pub(crate) fn render(self, mut body: Vec<Line<'static>>) -> Vec<Line<'static>> {
        if self.width == 0 {
            return Vec::new();
        }
        let inner = self.inner_width();
        for row in &mut body {
            row.style.bg = None;
            for span in &mut row.spans {
                span.style.bg = None;
            }
        }
        if body.iter().any(|row| row.width() > usize::from(inner)) {
            body = wrap_lines(body, inner);
        }
        let Some(frame) = self.frame else {
            return word_wrapped(self.title, inner)
                .into_iter()
                .map(|part| Line::from(Span::styled(part, self.heading)))
                .chain(body)
                .collect();
        };
        let mut rows = Vec::with_capacity(body.len() + 2);
        rows.push(Line::from(vec![
            Span::styled(
                format!("{}{}", frame.top_left, frame.horizontal_top),
                self.border,
            ),
            Span::styled(format!(" {} ", self.title), self.heading),
            Span::styled(
                format!(
                    "{}{}",
                    frame
                        .horizontal_top
                        .repeat(usize::from(self.width) - self.title.width() - 5),
                    frame.top_right
                ),
                self.border,
            ),
        ]));
        for mut row in body {
            let pad = usize::from(inner).saturating_sub(row.width());
            row.spans.insert(
                0,
                Span::styled(format!("{} ", frame.vertical_left), self.border),
            );
            row.push_span(Span::styled(
                format!("{}{}", " ".repeat(pad + 1), frame.vertical_right),
                self.border,
            ));
            rows.push(row);
        }
        rows.push(Line::from(Span::styled(
            format!(
                "{}{}{}",
                frame.bottom_left,
                frame.horizontal_bottom.repeat(usize::from(self.width - 2)),
                frame.bottom_right
            ),
            self.border,
        )));
        rows
    }
}

pub(crate) fn header(
    views: &ViewStyles,
    text: &str,
    token: Token,
    fallback: Style,
) -> Line<'static> {
    Line::styled(sanitize(text).into_owned(), views.style(token, fallback))
}

pub(crate) fn divider(
    views: &ViewStyles,
    width: u16,
    token: Token,
    fallback: Style,
) -> Line<'static> {
    Line::styled(
        views.divider_symbol("─").repeat(usize::from(width)),
        views.style(token, fallback),
    )
}

pub(crate) fn tab(
    views: &ViewStyles,
    text: &str,
    selected: bool,
    fallback: Style,
) -> Span<'static> {
    let token = if selected {
        t::PICKER_GROUP_TAB_SELECTED
    } else {
        t::PICKER_GROUP_TAB
    };
    Span::styled(sanitize(text).into_owned(), views.style(token, fallback))
}

/// Paint the whole owned row, including whitespace beyond the last glyph.
pub(crate) fn selected_row(buf: &mut Buffer, row: Rect, views: &ViewStyles, token: Token) {
    if views.active() && !row.is_empty() {
        buf.set_style(Rect { height: 1, ..row }, views.style(token, Style::new()));
    }
}

/// Measure a dialog with the same word wrapping used to paint it. A selected
/// field can span several physical rows, including a partially visible last row.
pub(crate) struct WrappedForm {
    body: Paragraph<'static>,
    pub(crate) height: usize,
    focus: std::ops::Range<usize>,
}

impl WrappedForm {
    pub(crate) fn new(lines: Vec<Line<'static>>, width: u16, selected: Option<usize>) -> Self {
        let wrap = Wrap { trim: false };
        let mut height = 0;
        let mut focus = 0..0;
        for (i, line) in lines.iter().enumerate() {
            let start = height;
            height += Paragraph::new(line.clone())
                .wrap(wrap)
                .line_count(width.max(1));
            if selected == Some(i) {
                focus = start..height;
            }
        }
        Self {
            body: Paragraph::new(lines).wrap(wrap),
            height,
            focus,
        }
    }

    pub(crate) fn render(self, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
        if area.is_empty() {
            return;
        }
        let height = usize::from(area.height);
        let scroll = self.focus.end.saturating_sub(height).min(self.focus.start);
        let scroll = u16::try_from(scroll).unwrap_or(u16::MAX);
        self.body.scroll((scroll, 0)).render(area, buf);
        let offset = usize::from(scroll);
        for y in self.focus.start..self.focus.end.min(offset + height) {
            let row = Rect::new(area.x, area.y + (y - offset) as u16, area.width, 1);
            selected_row(buf, row, views, t::DIALOG_SELECTION);
        }
    }
}

/// Emphasize keys without changing the caller's spacing, wording or recovery hint.
pub(crate) fn hints(
    views: &ViewStyles,
    text: &str,
    token: Token,
    fallback: Style,
) -> Line<'static> {
    let text = sanitize(text);
    let base = views.style(token, fallback);
    if !views.active() {
        return Line::styled(text.into_owned(), base);
    }
    let key = views.style(t::DIALOG_KEY, fallback);
    let mut line = Line::default().style(base);
    let mut next_key = true;
    let mut remaining = text.as_ref();
    while !remaining.is_empty() {
        let word = remaining
            .split_once(' ')
            .map_or(remaining, |(word, _)| word);
        let separator = matches!(word, "·" | "│" | "|");
        let is_key = !separator
            && !word.ends_with(':')
            && !remaining.starts_with("Keyboard only")
            && (next_key || matches!(word, "↑" | "↓" | "←" | "→"));
        if !word.is_empty() {
            line.push_span(Span::styled(
                word.to_owned(),
                if is_key { key } else { base },
            ));
        }
        remaining = &remaining[word.len()..];
        let rest = remaining.trim_start_matches(' ');
        let spaces = remaining.len() - rest.len();
        if spaces > 0 {
            line.push_span(Span::styled(" ".repeat(spaces), base));
        }
        next_key = word.is_empty() || separator || word == "/" || spaces >= 2;
        remaining = rest;
    }
    line
}

/// Append a status note without treating words or separators in it as shortcuts.
pub(crate) fn hints_with_note(
    views: &ViewStyles,
    shortcuts: &str,
    note: Option<&str>,
    token: Token,
    fallback: Style,
) -> Line<'static> {
    let mut line = hints(views, shortcuts, token, fallback);
    if let Some(note) = note {
        if !shortcuts.is_empty() {
            line.push_span(Span::styled(" · ", line.style));
        }
        line.push_span(Span::styled(sanitize(note).into_owned(), line.style));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::*;
    use ratatui::style::{Color, Modifier};
    use talaria_app::theme_file::{self, BorderPreset as B, DividerPreset as D};

    #[test]
    fn inline_card_and_overlay_chrome_respect_border_presets_key_hints_and_no_color() {
        for (border, divider_preset, corner, rule) in [
            (B::Single, D::Single, "┌", "─"),
            (B::Rounded, D::Double, "╭", "═"),
            (B::Double, D::Single, "╔", "─"),
            (B::Ascii, D::Ascii, "+", "-"),
            (B::None, D::None, "   Usage ", " "),
        ] {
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
                let mut file = theme_file::builtin("dracula").unwrap();
                file.chrome.border = border;
                file.chrome.section_divider = divider_preset;
                let resolved = resolve_with_theme_file(&inputs, Some(&file));
                let views = &resolved.theme.views;
                let style = resolved.context_style();
                for width in [0, 6, 38, 80] {
                    let card =
                        InlineCard::new("Usage", width, style.frame, style.border, style.header);
                    let rows = card.render(vec![Line::styled("tokens", style.value)]);
                    assert!(rows.iter().all(|row| row.width() <= usize::from(width)));
                    assert!(
                        rows.iter()
                            .flat_map(|row| &row.spans)
                            .all(|span| span.style.bg.is_none())
                    );
                    if width == 0 {
                        assert!(rows.is_empty());
                        continue;
                    }
                    assert!(rows.iter().any(|line| line.to_string().contains("tokens")));
                    if width >= 38 {
                        assert!(rows[0].to_string().starts_with(corner));
                        assert!(rows.iter().all(|row| row.width() == usize::from(width)));
                    } else {
                        assert_eq!(rows[0].to_string(), "Usage");
                    }
                }
                let normal = Style::new();
                assert_eq!(
                    divider(views, 7, t::LIST_DIVIDER, normal).to_string(),
                    rule.repeat(7)
                );
                let title = header(views, "Models", t::LIST_HEADER, normal);
                let group = tab(views, "Local", true, normal);
                let footer = hints(views, "Enter use · Esc close", t::LIST_MUTED, normal);
                assert_eq!(footer.to_string(), "Enter use · Esc close");
                assert_eq!(footer.spans[0].content, "Enter");
                assert_eq!(footer.spans[0].style, views.style(t::DIALOG_KEY, normal));
                assert_eq!(title.style, views.style(t::LIST_HEADER, normal));
                assert_eq!(
                    group.style,
                    views.style(t::PICKER_GROUP_TAB_SELECTED, normal)
                );
                let mut buf = Buffer::empty(Rect::new(0, 0, 10, 3));
                selected_row(&mut buf, Rect::new(1, 1, 8, 1), views, t::LIST_SELECTED);
                for x in 1..9 {
                    let cell = &buf[(x, 1)];
                    if depth == ColorDepth::None {
                        assert_eq!((cell.fg, cell.bg), (Color::Reset, Color::Reset));
                        assert!(cell.modifier.contains(Modifier::REVERSED));
                    } else {
                        assert_ne!(cell.bg, Color::Reset);
                    }
                }
                assert_eq!(buf[(0, 1)], buf[(9, 0)]);
            }
        }
    }
}
