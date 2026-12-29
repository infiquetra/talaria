//! Transcript cell lines. Issue 222.
//!
//! Every cell the screen knows is drawn here. A cell kind this screen does not know is drawn by
//! the renderer the application passes in, so a later kind never breaks the build.

use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::{buffer::Buffer, layout::Rect};
use talaria_core::session::{
    AssistantCell, Cell, CouncilCell, NoticeCell, PromptCell, PromptState, ReasoningCell,
    Settlement, ToolCell, ToolStatus, UserCell,
};

use super::times::{RowLayout, clock_column};
use crate::history::{CellLines, Speaker, word_wrapped, wrap_lines};
use crate::markdown::{MarkdownOptions, render_markdown_with_theme};
use crate::theme::surfaces::{ViewStyles, tokens as t};

/// Expanded tool bodies, or the compact header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Details {
    /// Headers and bodies.
    Expanded,
    /// Headers, and a line count where a body was hidden.
    Compact,
}

/// Lines for one transcript cell.
pub struct PagerCellLines<'a> {
    /// Expanded or compact.
    pub details: Details,
    /// Markdown options for assistant and reasoning text.
    pub markdown: MarkdownOptions,
    /// Colours and modifiers for the transcript.
    pub theme: PagerTheme,
    /// Lines for a cell kind this screen does not know.
    pub other: &'a dyn CellLines,
}

impl CellLines for PagerCellLines<'_> {
    fn lines(&self, cell: &Cell, width: u16) -> Vec<Line<'static>> {
        let views = ViewStyles::default();
        // The wildcard arm keeps a cell kind added later from breaking the build.
        #[allow(unreachable_patterns)]
        match cell {
            Cell::User(inner) => self.user_lines(inner, width),
            Cell::Assistant(inner) => self.assistant_lines_with_theme(inner, width, &views),
            Cell::Reasoning(inner) => self.reasoning_lines_with_theme(inner, width, &views),
            Cell::Tool(inner) => self.tool_lines(inner, &views),
            Cell::Notice(inner) => self.notice_lines(inner, width, &views),
            Cell::Prompt(inner) => self.prompt_lines(inner, &views),
            Cell::Council(inner) => self.council_lines(inner, width, &views),
            _ => self.other.lines(cell, width),
        }
    }
}

impl<'a> PagerCellLines<'a> {
    /// Attach an explicit syntax and body palette without changing legacy fields.
    pub fn with_theme(self, views: &ViewStyles) -> ThemedPagerCellLines<'a> {
        ThemedPagerCellLines {
            base: self,
            views: views.clone(),
        }
    }

    /// The columns the text of a cell may use, leaving room for the indent.
    fn inner_width(&self, width: u16) -> u16 {
        width.saturating_sub(2).max(1)
    }

    /// A message the person sent.
    fn user_lines(&self, cell: &UserCell, width: u16) -> Vec<Line<'static>> {
        let raw: Vec<Line<'static>> = cell
            .transcript_text()
            .split('\n')
            .map(|piece| Line::from(piece.strip_suffix('\r').unwrap_or(piece).to_string()))
            .collect();
        let wrapped = wrap_lines(
            raw.into_iter().map(crate::history::sanitize_line).collect(),
            self.inner_width(width),
        );
        let mut out = Vec::with_capacity(wrapped.len());
        for (index, line) in wrapped.into_iter().enumerate() {
            let text = line
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>();
            let text = if index == 0 {
                format!("\u{203a} {text}")
            } else {
                format!("  {text}")
            };
            out.push(Line::styled(text, self.theme.user));
        }
        out
    }

    /// One assistant segment.
    fn assistant_lines_with_theme(
        &self,
        cell: &AssistantCell,
        width: u16,
        views: &ViewStyles,
    ) -> Vec<Line<'static>> {
        let mut options = self.markdown.clone();
        options.width = self.inner_width(width);
        if cell.interim {
            options.base_style = options.base_style.patch(self.theme.dim);
        }
        let rendered = render_markdown_with_theme(&cell.text, &options, views);
        let mut out: Vec<Line<'static>> =
            rendered.into_iter().map(|line| indent(line, 2)).collect();
        if cell.interim {
            out.push(Line::styled("  (interim)".to_string(), self.theme.dim));
        }
        out
    }

    /// One run of reasoning.
    fn reasoning_lines_with_theme(
        &self,
        cell: &ReasoningCell,
        width: u16,
        views: &ViewStyles,
    ) -> Vec<Line<'static>> {
        let mut options = self.markdown.clone();
        options.width = self.inner_width(width);
        options.base_style = options
            .base_style
            .patch(views.inline(t::TRANSCRIPT_REASONING, self.theme.dim));
        let rendered = render_markdown_with_theme(&cell.text, &options, views);
        let body: Vec<Line<'static>> = rendered.into_iter().map(|line| indent(line, 2)).collect();
        let mut out = vec![Line::styled(
            crate::theme::cells::reasoning_heading(cell).to_string(),
            views.inline(t::TRANSCRIPT_REASONING_LABEL, self.theme.dim),
        )];
        if self.details == Details::Compact {
            out.push(Line::styled(
                format!("  ({} lines)", body.len()),
                views.inline(t::TRANSCRIPT_OMISSION, self.theme.dim),
            ));
        } else {
            out.extend(body);
        }
        out
    }

    /// One tool call.
    fn tool_lines(&self, cell: &ToolCell, views: &ViewStyles) -> Vec<Line<'static>> {
        let header = self.tool_header(cell, views);
        let body = self.tool_body(cell, views);
        if self.details == Details::Compact {
            let mut out = vec![header];
            if !body.is_empty() {
                out.push(Line::styled(
                    format!(" (+{} lines)", body.len()),
                    views.inline(t::TRANSCRIPT_OMISSION, self.theme.dim),
                ));
            }
            return out;
        }
        let mut out = vec![header];
        out.extend(body);
        out
    }

    /// The header of a tool cell: the name, the outcome, the summary and the duration.
    fn tool_header(&self, cell: &ToolCell, views: &ViewStyles) -> Line<'static> {
        let mut text = format!("\u{23fa} {}", cell.name);
        if let Some(context) = &cell.context
            && !context.is_empty()
        {
            text.push('(');
            text.push_str(context);
            text.push(')');
        }
        text.push_str("  ");
        let (marker, token, fallback) = match cell.status {
            ToolStatus::Running => ("\u{2026} running", t::TOOL_RUNNING, Style::default()),
            ToolStatus::Succeeded => ("\u{2713}", t::TOOL_SUCCESS, self.theme.tool_ok),
            ToolStatus::Failed => ("\u{2717}", t::TOOL_FAILED, self.theme.tool_failed),
            ToolStatus::Unfinished => ("\u{2298} unfinished", t::TOOL_MUTED, Style::default()),
            ToolStatus::Unknown => ("? unknown", t::TOOL_MUTED, self.theme.dim),
        };
        text.push_str(marker);
        if let Some(summary) = &cell.summary {
            text.push(' ');
            text.push_str(summary);
        }
        if let Some(duration) = cell.duration_s
            && let Some(formatted) = format_duration_fallback(duration)
        {
            text.push_str(" \u{b7} ");
            text.push_str(&formatted);
        }
        Line::styled(text, views.inline(token, fallback))
    }

    /// The body of a tool cell: the arguments, the output and the diff.
    fn tool_body(&self, cell: &ToolCell, views: &ViewStyles) -> Vec<Line<'static>> {
        let mut out = Vec::new();
        let metadata = views.inline(t::TOOL_METADATA, self.theme.dim);
        if let Some(args) = &cell.args
            && !args.as_object().is_some_and(serde_json::Map::is_empty)
        {
            out.push(Line::styled("    args:", metadata));
            let pretty = crate::tool_cell::argument_text(args);
            let style = views.inline(t::TOOL_SUBJECT, Style::default());
            for piece in pretty.split('\n') {
                out.push(Line::styled(format!("      {piece}"), style));
            }
        }
        if let Some(result) = &cell.result {
            out.push(Line::styled("    output:", metadata));
            let style = views.inline(t::TOOL_OUTPUT, Style::default());
            for piece in result.split('\n') {
                out.push(Line::styled(format!("      {piece}"), style));
            }
        }
        if let Some(diff) = &cell.diff {
            out.push(Line::styled("    diff:", metadata));
            let added = views.inline(t::DIFF_ADDED, self.theme.diff_add);
            let removed = views.inline(t::DIFF_REMOVED, self.theme.diff_del);
            let context = views.inline(t::DIFF_CONTEXT, Style::default());
            for piece in diff.split('\n') {
                let style = if piece.starts_with('+') {
                    added
                } else if piece.starts_with('-') {
                    removed
                } else {
                    context
                };
                out.push(Line::styled(format!("      {piece}"), style));
            }
        }
        if cell.result.is_none() && cell.diff.is_none() {
            let text = if cell.status == ToolStatus::Running {
                "(running\u{2026})".to_string()
            } else {
                "(Hermes sent no output for this call)".to_string()
            };
            out.push(Line::styled(format!("    {text}"), metadata));
        }
        out
    }

    /// A local notice. A notice that carries what Hermes handed the agent shows it indented
    /// below when expanded, and its line count when compact.
    fn notice_lines(
        &self,
        cell: &NoticeCell,
        width: u16,
        views: &ViewStyles,
    ) -> Vec<Line<'static>> {
        let muted = views.inline(t::TRANSCRIPT_NOTICE, self.theme.dim);
        if cell.kind == talaria_core::session::NoticeKind::TurnReceipt {
            return vec![crate::theme::cells::turn_receipt_line(
                &cell.text, width, muted,
            )];
        }
        let style = if cell.kind == talaria_core::session::NoticeKind::Error {
            views.inline(t::STATUS_ERROR, self.theme.tool_failed)
        } else {
            muted
        };
        let mut out = crate::history::prefixed_wrapped("! ", &cell.text, style, width);
        let Some(body) = crate::history::notice_body(cell) else {
            return out;
        };
        let pieces: Vec<Line<'static>> = crate::history::split_lines(body)
            .map(|piece| crate::history::sanitize_line(Line::from(piece.to_string())))
            .collect();
        if self.details == Details::Compact {
            out.push(Line::styled(
                format!(" (+{} lines)", pieces.len()),
                views.inline(t::TRANSCRIPT_OMISSION, self.theme.dim),
            ));
            return out;
        }
        for line in wrap_lines(pieces, self.inner_width(width)) {
            let text = line
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>();
            out.push(Line::styled(format!("  {text}"), muted));
        }
        out
    }

    /// The advisors of one turn, with every text in full when expanded.
    fn council_lines(
        &self,
        council: &CouncilCell,
        width: u16,
        views: &ViewStyles,
    ) -> Vec<Line<'static>> {
        crate::council::full_lines(
            council,
            width,
            self.details,
            &self.markdown,
            views,
            &crate::council::CouncilLooks {
                muted: views.inline(t::TRANSCRIPT_NOTICE, self.theme.dim),
                label: views.inline(t::TRANSCRIPT_ASSISTANT_LABEL, Style::default()),
                failed: views.inline(t::STATUS_ERROR, self.theme.tool_failed),
                omission: views.inline(t::TRANSCRIPT_OMISSION, self.theme.dim),
            },
        )
    }

    /// An approval or a question.
    fn prompt_lines(&self, cell: &PromptCell, views: &ViewStyles) -> Vec<Line<'static>> {
        let mut out = Vec::new();
        let header = match cell.kind {
            talaria_core::session::PromptKind::Approval => format!(
                "\u{2691} approval: {}",
                cell.command
                    .as_deref()
                    .or(cell.description.as_deref())
                    .or(cell.question.as_deref())
                    .unwrap_or("")
            ),
            talaria_core::session::PromptKind::Clarify => format!(
                "\u{2691} question: {}",
                cell.question
                    .as_deref()
                    .or(cell.description.as_deref())
                    .or(cell.command.as_deref())
                    .unwrap_or("")
            ),
            talaria_core::session::PromptKind::ServerRequest => return Vec::new(),
        };
        out.push(Line::styled(
            header,
            views.inline(t::DIALOG_TITLE, self.theme.banner),
        ));
        if self.details == Details::Expanded {
            if let Some(description) = &cell.description {
                out.push(Line::styled(
                    description.clone(),
                    views.inline(t::DIALOG_TEXT, Style::default()),
                ));
            }
            let choice_style = views.inline(t::DIALOG_CLARIFICATION_OPTION, Style::default());
            for choice in &cell.choices {
                out.push(Line::styled(choice.clone(), choice_style));
            }
        }
        out.push(Line::styled(
            prompt_state(&cell.state),
            views.inline(t::DIALOG_MUTED, self.theme.dim),
        ));
        out
    }
}

/// Legacy pager fields with explicit rendering context.
pub struct ThemedPagerCellLines<'a> {
    base: PagerCellLines<'a>,
    views: ViewStyles,
}

impl<'a> ThemedPagerCellLines<'a> {
    pub(super) fn new(
        details: Details,
        width: u16,
        other: &'a dyn CellLines,
        views: &ViewStyles,
    ) -> Self {
        PagerCellLines {
            details,
            markdown: MarkdownOptions {
                width: width.saturating_sub(2).max(8),
                color: views.color(),
                theme: views.markdown_theme(),
                base_style: views.inline(t::TRANSCRIPT_TEXT, Style::default()),
            },
            theme: views.pager_theme(),
            other,
        }
        .with_theme(views)
    }
}

impl CellLines for ThemedPagerCellLines<'_> {
    fn lines(&self, cell: &Cell, width: u16) -> Vec<Line<'static>> {
        let mut lines = match cell {
            Cell::User(cell) if self.views.active() => {
                let body = self
                    .views
                    .inline(t::TRANSCRIPT_USER_TEXT, self.base.theme.user);
                let label = self
                    .views
                    .inline(t::TRANSCRIPT_USER_LABEL, self.base.theme.user);
                let rows = word_wrapped(cell.transcript_text(), Speaker::body_width(width))
                    .into_iter()
                    .map(|row| Line::styled(row, body))
                    .collect();
                Speaker::User.lines(rows, width, label, false)
            }
            Cell::Assistant(cell) if self.views.active() => {
                let mut options = self.base.markdown.clone();
                options.width = Speaker::body_width(width);
                let dim = self.base.theme.dim;
                if cell.interim {
                    options.base_style = options.base_style.patch(dim);
                }
                let mut rows = render_markdown_with_theme(&cell.text, &options, &self.views);
                if cell.interim {
                    rows.push(Line::styled("(interim)", dim));
                }
                let label = self.views.inline(t::TRANSCRIPT_ASSISTANT_LABEL, dim);
                Speaker::Assistant.lines(rows, width, label, false)
            }
            Cell::Assistant(cell) => self
                .base
                .assistant_lines_with_theme(cell, width, &self.views),
            Cell::Reasoning(cell) => self
                .base
                .reasoning_lines_with_theme(cell, width, &self.views),
            Cell::Tool(cell) => self.base.tool_lines(cell, &self.views),
            Cell::Notice(cell) => self.base.notice_lines(cell, width, &self.views),
            Cell::Prompt(cell) => self.base.prompt_lines(cell, &self.views),
            Cell::Council(cell) => self.base.council_lines(cell, width, &self.views),
            _ => self.base.lines(cell, width),
        };
        if self.views.active() {
            let fallback = self.views.inline(t::TRANSCRIPT_TEXT, Style::default());
            for line in &mut lines {
                line.style = fallback.patch(line.style);
                line.style.bg = None;
                for span in &mut line.spans {
                    span.style.bg = None;
                    if !self.views.color() {
                        span.style.fg = None;
                        span.style.underline_color = None;
                    }
                }
                if !self.views.color() {
                    line.style.fg = None;
                    line.style.underline_color = None;
                }
            }
        }
        lines
    }
}

/// The state line of a prompt.
fn prompt_state(state: &PromptState) -> String {
    match state {
        PromptState::Open => "waiting for you".to_string(),
        PromptState::Answering(answer) => format!("answering: {answer}"),
        PromptState::Settled(Settlement::Answered(answer)) => format!("answered: {answer}"),
        PromptState::Settled(Settlement::Elsewhere) => "answered elsewhere".to_string(),
        PromptState::Settled(Settlement::Sent) => "answer sent".to_string(),
    }
}

/// The line with every line pushed to the right.
fn indent(line: Line<'static>, columns: usize) -> Line<'static> {
    let mut spans = vec![ratatui::text::Span::raw(" ".repeat(columns))];
    spans.extend(line.spans);
    let mut out = Line::from(spans);
    out.style = line.style;
    out.alignment = line.alignment;
    out
}

/// Styles for the transcript. Colour is dropped later when the Markdown options disable it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagerTheme {
    /// Header row.
    pub header: Style,
    /// Footer row.
    pub footer: Style,
    /// Banner row.
    pub banner: Style,
    /// A message the person sent.
    pub user: Style,
    /// Dimmed text.
    pub dim: Style,
    /// A tool that succeeded.
    pub tool_ok: Style,
    /// A tool that failed, and an error notice.
    pub tool_failed: Style,
    /// An added diff line.
    pub diff_add: Style,
    /// A removed diff line.
    pub diff_del: Style,
    /// A search match that is not the current one.
    pub search_match: Style,
    /// The current search match.
    pub search_current: Style,
    /// The gutter marker on a cell whose rendered text cannot host the current match.
    pub gutter_mark: Style,
}

impl Default for PagerTheme {
    fn default() -> Self {
        crate::theme::legacy::pager_theme()
    }
}

/// `0.4s` under a minute, `2m05s` at a minute and beyond.
///
/// Absent, negative and non-finite durations have no text.
#[must_use]
pub fn format_duration_fallback(seconds: f64) -> Option<String> {
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    let tenths = (seconds * 10.0).round();
    if tenths < 600.0 {
        let whole = tenths as u64;
        Some(format!("{}.{}s", whole / 10, whole % 10))
    } else {
        let whole = seconds.round() as u64;
        Some(format!("{}m{:02}s", whole / 60, whole % 60))
    }
}
/// A cell or local output at its position in the conversation.
#[derive(Clone, Copy)]
pub enum TranscriptEntry<'a> {
    Cell(&'a talaria_core::session::Cell),
    Lines(&'a [ratatui::text::Line<'static>]),
}

/// Cache final cells while following an ordered transcript. Live cells are never cached.
#[derive(Default)]
pub struct TranscriptBody {
    document: super::doc::Document,
    views: ViewStyles,
    first_visible_entry: Option<usize>,
}

impl TranscriptBody {
    /// Forget cached cells when their source or rendering options change.
    pub fn clear(&mut self) {
        self.document.clear();
        self.first_visible_entry = None;
    }

    /// Index of the earliest transcript entry drawn on the most recent frame, if any.
    #[must_use]
    pub fn first_visible_entry(&self) -> Option<usize> {
        self.first_visible_entry
    }

    /// Draw only the rows at the end that fit, using the pager's cell renderer.
    pub fn draw(
        &mut self,
        entries: &[TranscriptEntry<'_>],
        details: Details,
        area: Rect,
        buffer: &mut Buffer,
        other: &dyn CellLines,
    ) {
        self.draw_with_theme(
            entries,
            details,
            area,
            buffer,
            other,
            &ViewStyles::default(),
        );
    }

    /// Return the number of rows occupied so the caller can lay out what follows.
    pub fn draw_with_theme(
        &mut self,
        entries: &[TranscriptEntry<'_>],
        details: Details,
        area: Rect,
        buffer: &mut Buffer,
        other: &dyn CellLines,
        views: &ViewStyles,
    ) -> u16 {
        if self.views != *views {
            self.document.clear();
            self.views = views.clone();
        }
        self.first_visible_entry = None;
        if area.is_empty() {
            return 0;
        }
        let mut remaining = usize::from(area.height);
        let mut anchor = (0, 0);
        for index in (0..entries.len()).rev() {
            let count = entry_lines(
                &mut self.document,
                &entries[index],
                index,
                entry_layout(&entries[index], index, area.width),
                details,
                other,
                views,
            )
            .len();
            if count >= remaining {
                anchor = (index, count - remaining);
                break;
            }
            remaining -= count;
        }
        let drawn = draw_rows(
            &mut self.document,
            entries[anchor.0.min(entries.len())..].iter().copied(),
            area,
            buffer,
            other,
            BodyPosition { details, anchor },
            views,
            |index| entry_layout(&entries[index], index, area.width),
            |_, line, lines| PaintedRow {
                line: lines[line].clone(),
                gutter: None,
                beside: None,
            },
        );
        if !entries.is_empty() && drawn > 0 {
            self.first_visible_entry = Some(anchor.0);
        }
        drawn
    }
}

/// Draw a following transcript body without the pager's chrome.
pub fn draw_transcript_body(
    entries: &[TranscriptEntry<'_>],
    details: Details,
    area: Rect,
    buffer: &mut Buffer,
    other: &dyn CellLines,
) {
    TranscriptBody::default().draw(entries, details, area, buffer, other);
}

pub(super) struct BodyPosition {
    pub details: Details,
    pub anchor: (usize, usize),
}

/// One row as it goes to the screen.
pub(super) struct PaintedRow {
    pub line: Line<'static>,
    /// The style of a mark in front of the row.
    pub gutter: Option<Style>,
    /// What stands at the right edge, if the row leaves room for it.
    pub beside: Option<(String, Style)>,
}

/// Both views traverse, sanitize and place their transcript rows here. The pager's
/// optional painter adds search highlighting without changing the underlying rows.
/// `entries` begin with the one at the anchor.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_rows<'a>(
    document: &mut super::doc::Document,
    entries: impl ExactSizeIterator<Item = TranscriptEntry<'a>>,
    area: Rect,
    buffer: &mut Buffer,
    other: &dyn CellLines,
    position: BodyPosition,
    views: &ViewStyles,
    layout: impl Fn(usize) -> RowLayout,
    mut paint: impl FnMut(usize, usize, &[Line<'static>]) -> PaintedRow,
) -> u16 {
    if area.is_empty() {
        return 0;
    }
    if entries.len() == 0 {
        buffer.set_line(
            area.x,
            area.y,
            &Line::styled(
                "No messages yet.",
                views.inline(t::WORKSPACE_EMPTY, PagerTheme::default().dim),
            ),
            area.width,
        );
        return 1;
    }
    let mut row = area.y;
    for (index, entry) in (position.anchor.0..).zip(entries) {
        if row >= area.bottom() {
            break;
        }
        let lines = entry_lines(
            document,
            &entry,
            index,
            layout(index),
            position.details,
            other,
            views,
        );
        let skip = if index == position.anchor.0 {
            position.anchor.1
        } else {
            0
        };
        let token = match entry {
            TranscriptEntry::Cell(Cell::Tool(_)) => t::TOOL_OUTPUT,
            _ => t::TRANSCRIPT_TEXT,
        };
        let text_style = views.inline(token, Style::default());
        for line in skip..lines.len() {
            if row >= area.bottom() {
                return area.height;
            }
            let PaintedRow {
                line: mut painted,
                gutter,
                beside,
            } = paint(index, line, &lines);
            if views.active() {
                // The tool renderer and local output may supply unstyled text.
                painted.style = text_style.patch(painted.style);
            }
            if let Some(style) = gutter {
                buffer.set_stringn(area.x, row, "▸", 1, style);
                buffer.set_line(area.x + 1, row, &painted, area.width.saturating_sub(1));
            } else {
                buffer.set_line(area.x, row, &painted, area.width);
            }
            let used = painted.width() + usize::from(gutter.is_some());
            if let Some((text, style)) = beside
                && let Some(column) = clock_column(used, area.width)
            {
                buffer.set_stringn(
                    area.x + column,
                    row,
                    text,
                    usize::from(area.width - column),
                    style,
                );
            }
            row += 1;
        }
    }
    row - area.y
}

fn entry_layout(entry: &TranscriptEntry<'_>, index: usize, width: u16) -> RowLayout {
    match entry {
        TranscriptEntry::Cell(cell) => RowLayout::plain(cell, index, width),
        TranscriptEntry::Lines(_) => RowLayout::lines(width),
    }
}

fn entry_lines<'a>(
    document: &'a mut super::doc::Document,
    entry: &TranscriptEntry<'_>,
    index: usize,
    layout: RowLayout,
    details: Details,
    other: &dyn CellLines,
    views: &ViewStyles,
) -> std::borrow::Cow<'a, [Line<'static>]> {
    let width = layout.width;
    match entry {
        TranscriptEntry::Cell(cell) => {
            let own = ThemedPagerCellLines::new(details, width, other, views);
            document.cell_lines(cell, index, layout, details, other, &own)
        }
        TranscriptEntry::Lines(lines) => std::borrow::Cow::Owned(
            lines
                .iter()
                .flat_map(|line| {
                    let line = crate::history::sanitize_line(line.clone());
                    if line.style == Style::default()
                        && line.alignment.is_none()
                        && let [span] = line.spans.as_slice()
                        && span.style == Style::default()
                    {
                        crate::history::committed_text_rows(vec![span.content.to_string()], width)
                    } else {
                        wrap_lines(vec![line], width)
                    }
                })
                .collect(),
        ),
    }
}
