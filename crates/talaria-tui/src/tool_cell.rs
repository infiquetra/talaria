//! Tool-call rows and the drafting line. Issue 221.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use serde_json::{Map, Value};
use talaria_core::diff::{DiffModel, DiffStats, RowKind};
use talaria_core::layout::ToolVerbosity;
use talaria_core::session::tool_runs::{Folding, RunKind, draws_as_one, finished_runs, run_kind};
use talaria_core::session::tool_view::{ExploredView, ToolTrace, inline_receipt, tool_trace};
use talaria_core::session::{
    ApprovalsOffSource, AskedQuestion, Cell, CellId, OutcomeView, ToolCell, ToolStatus, ToolView,
    shorten_middle, tool_view,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::diff_view::{DiffRenderOptions, diff_lines};
use crate::history::{CellLines, sanitize, sanitize_line, word_wrapped};
use crate::live::LiveSection;

mod repeated;

/// Compact scrollback, or the full form the transcript can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// The short form written into scrollback.
    Compact,
    /// Arguments, output and the whole diff.
    Full,
}

/// Whether a successful call can share an approval warning with the status row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ApprovalDisplay {
    #[default]
    Unknown,
    On,
    /// Approvals are off, but the row cannot replace a session receipt.
    Bypassed,
    /// Session bypass is confirmed and its complete warning fits in the status row.
    SessionVisible,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Display {
    verbosity: ToolVerbosity,
    approvals: ApprovalDisplay,
}

impl Display {
    const PREVIEW: Self = Self {
        verbosity: ToolVerbosity::Full,
        approvals: ApprovalDisplay::Unknown,
    };
}

/// A count belongs to the first cell of a contiguous run. Later cells contribute
/// no rows, but all remain in the transcript.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolSummary {
    Hidden,
    Count(usize),
    WithSessionWarning,
}

/// Named colours for a tool cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolTheme {
    /// The mark while a call runs.
    pub glyph_running: Style,
    /// The mark when a call succeeded.
    pub glyph_ok: Style,
    /// The mark when a call failed.
    pub glyph_failed: Style,
    /// The mark when a call did not finish, and an unknown row.
    pub glyph_muted: Style,
    /// The tool title.
    pub title: Style,
    /// What the call acted on.
    pub subject: Style,
    /// Optional emphasis for operators in a shell tool's command.
    pub shell_operator: Option<Style>,
    /// Duration, progress, counts and hints.
    pub meta: Style,
    /// Ordinary output.
    pub output: Style,
    /// Failure text.
    pub error: Style,
    /// Approval provenance note on a tool receipt.
    pub provenance: Style,
    /// Code and line numbers in a newly written file.
    pub code: crate::theme::surfaces::CodeStyles,
    /// An added diff row.
    pub diff_added: Style,
    /// A removed diff row.
    pub diff_removed: Style,
    /// A changed word in an added row that replaced a removed one.
    pub diff_added_word: Style,
    /// A changed word in a removed row that an added one replaced.
    pub diff_removed_word: Style,
    /// An unchanged diff row.
    pub diff_context: Style,
    /// A hunk header after the first.
    pub diff_hunk: Style,
    /// A file row when a diff has several files.
    pub diff_file: Style,
    /// A diff note.
    pub diff_note: Style,
    /// The line number column.
    pub line_number: Style,
}

impl Default for ToolTheme {
    fn default() -> Self {
        crate::theme::legacy::tool_theme()
    }
}

/// What one draw of a tool cell is allowed to use.
pub struct ToolRenderOptions {
    /// Columns for every row.
    pub width: u16,
    /// Colours and weight.
    pub theme: ToolTheme,
    /// When false, colour is removed and bold and dim stay.
    pub color: bool,
    /// Compact or full.
    pub detail: Detail,
    /// The whole phrase inside the parentheses of a more-lines row.
    pub expand_hint: Option<String>,
    /// How long a running call has been on screen.
    pub elapsed: Option<Duration>,
}

/// The mark that starts every row.
const GLYPH: &str = "\u{23fa}";
/// Spaces before diff rows in a tool cell.
const DIFF_INDENT: u16 = 4;
/// Most screen rows of diff in the compact form.
const COMPACT_DIFF_ROWS: usize = 40;
/// Screen rows available for a newly written file, excluding the receipt and hint.
const COMPACT_WRITE_ROWS: usize = 12;
/// First row of a body, and the columns every body row's prefix takes.
const BODY_FIRST: &str = "  \u{23bf}  ";
const BODY_REST: &str = "     ";
const BODY_COLUMNS: usize = 5;
/// The gateway cut the result.
const CUT_NOTE: &str = " (cut by Hermes at 32,768 characters)";
/// Result keys that hold a tool's output text.
const OUTPUT_KEYS: [&str; 6] = [
    "output",
    "stdout",
    "output_preview",
    "content",
    "result",
    "message",
];

pub(crate) fn spaces(count: usize) -> String {
    " ".repeat(count)
}

pub(crate) fn text_width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// Keep whole clusters that fit in `max - 1` columns and end with `…`.
pub(crate) fn cut_force(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let keep = max - 1;
    let mut used = 0;
    let mut end = 0;
    for (start, cluster) in text.grapheme_indices(true) {
        let columns = text_width(cluster);
        if used + columns > keep {
            break;
        }
        used += columns;
        end = start + cluster.len();
    }
    let mut cut = String::with_capacity(end + 3);
    cut.push_str(&text[..end]);
    cut.push('\u{2026}');
    cut
}

/// True when the text is at most `max` columns wide. Stops reading as soon as it is not.
fn fits(text: &str, max: usize) -> bool {
    if text.len() <= max {
        return true;
    }
    let mut used = 0;
    for cluster in text.graphemes(true) {
        used += text_width(cluster);
        if used > max {
            return false;
        }
    }
    true
}

/// The text as it is when it fits, else cut with `…` so it is at most `max` columns.
pub(crate) fn cut_to(text: &str, max: usize) -> String {
    if fits(text, max) {
        text.to_owned()
    } else {
        cut_force(text, max)
    }
}

/// The first clusters of the text that fit in `max` columns, with no mark of the cut.
fn clip(text: &str, max: usize) -> String {
    if fits(text, max) {
        return text.to_owned();
    }
    let mut used = 0;
    let mut end = 0;
    for (start, cluster) in text.grapheme_indices(true) {
        used += text_width(cluster);
        if used > max {
            break;
        }
        end = start + cluster.len();
    }
    text[..end].to_owned()
}

/// Hard wrap at cluster boundaries into rows of at most `avail` columns, one row at a time.
///
/// A cluster wider than `avail` is drawn as `…`. Every row takes at least one cluster, so the
/// walk ends. Empty text is one empty row.
pub(crate) struct WrapRows<'a> {
    rest: &'a str,
    avail: usize,
    started: bool,
}

impl<'a> WrapRows<'a> {
    pub(crate) fn new(text: &'a str, avail: usize) -> Self {
        Self {
            rest: text,
            avail: avail.max(1),
            started: false,
        }
    }

    /// True when text is left for another row.
    pub(crate) fn has_more(&self) -> bool {
        !self.rest.is_empty()
    }

    /// How many bytes of the text no row has taken yet.
    pub(crate) fn rest_len(&self) -> usize {
        self.rest.len()
    }
}

impl<'a> Iterator for WrapRows<'a> {
    type Item = Cow<'a, str>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            if self.started {
                return None;
            }
            self.started = true;
            return Some(Cow::Borrowed(""));
        }
        self.started = true;
        let mut used = 0;
        let mut end = 0;
        for (start, cluster) in self.rest.grapheme_indices(true) {
            let columns = text_width(cluster);
            if used + columns > self.avail {
                if end == 0 {
                    self.rest = &self.rest[start + cluster.len()..];
                    return Some(Cow::Borrowed("\u{2026}"));
                }
                break;
            }
            used += columns;
            end = start + cluster.len();
        }
        let (row, rest) = self.rest.split_at(end);
        self.rest = rest;
        Some(Cow::Borrowed(row))
    }
}

/// Remove foreground and background colour from every span. Bold and dim stay.
pub(crate) fn plain_line(line: &mut Line<'static>) {
    plain_style(&mut line.style);
    for span in &mut line.spans {
        plain_style(&mut span.style);
    }
}

fn plain_style(style: &mut Style) {
    style.fg = None;
    style.bg = None;
    style.underline_color = None;
}

/// Drop clusters from the end of the row until it is at most `width` columns.
fn clamp_line(line: &mut Line<'static>, width: usize) {
    loop {
        let joined: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        if text_width(&joined) <= width {
            return;
        }
        let Some(last) = line.spans.last_mut() else {
            return;
        };
        let mut text = std::mem::take(&mut last.content).into_owned();
        let cut = text
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(start, _)| start);
        text.truncate(cut);
        if text.is_empty() {
            line.spans.pop();
        } else {
            last.content = Cow::Owned(text);
        }
    }
}

/// A one-style row that is cut to the width and never wrapped.
fn fixed(text: &str, style: Style, width: usize) -> Line<'static> {
    Line::from(Span::styled(cut_to(text, width), style))
}

/// Everything one render shares.
struct Ctx<'a> {
    theme: &'a ToolTheme,
    stats: Option<DiffStats>,
    write: Option<WritePreview<'a>>,
    shell_operator: Option<Style>,
    width: usize,
    hint: Option<String>,
    conversation: bool,
    /// The call waits for an answer from the user: the attention style for its label.
    waiting: Option<Style>,
}

impl Ctx<'_> {
    fn hint_suffix(&self) -> String {
        self.hint
            .as_deref()
            .map(|hint| format!(" ({})", sanitize(hint)))
            .unwrap_or_default()
    }
}

/// The text of a tool, kept to one line and visible.
fn clean(text: &str) -> String {
    sanitize(text).into_owned()
}

/// Pieces of the first row, and how each is cut when the row is too wide.
struct Header<'a> {
    theme: &'a ToolTheme,
    glyph: Style,
    title: String,
    subject: Option<String>,
    /// Edit cells show `title subject` with no parentheses.
    edit: bool,
    /// The subject is a file path: a cut keeps its end, where the file name is.
    path: bool,
    mark: Option<(char, Style)>,
    label: Option<(String, Style)>,
    stat: Option<String>,
    /// Duration and progress, each shown after ` · `.
    tail: Vec<String>,
    separator: usize,
    dim: bool,
    conversation: bool,
}

impl Header<'_> {
    fn has_segment(&self) -> bool {
        self.mark.is_some() || self.label.is_some() || self.stat.is_some() || !self.tail.is_empty()
    }

    fn spans(&self, shell_operator: Option<Style>) -> Vec<Span<'static>> {
        let theme = self.theme;
        let mut spans = if self.conversation {
            let (mark, style) = self.mark.unwrap_or(('·', self.glyph));
            vec![Span::styled(mark.to_string(), style)]
        } else {
            vec![Span::styled(GLYPH, self.glyph)]
        };
        let has_title = !self.title.is_empty();
        if has_title {
            spans.push(Span::raw(" "));
            spans.push(Span::styled(self.title.clone(), theme.title));
            if let Some(subject) = &self.subject {
                if self.edit {
                    spans.push(Span::raw(" "));
                } else {
                    spans.push(Span::styled("(", theme.subject));
                }
                if let Some(operator) = shell_operator {
                    spans.extend(shell_command_spans(subject, theme.subject, operator));
                } else {
                    spans.push(Span::styled(subject.clone(), theme.subject));
                }
                if !self.edit {
                    spans.push(Span::styled(")", theme.subject));
                }
            }
        }
        if (!self.conversation && self.has_segment())
            || self.label.is_some()
            || self.stat.is_some()
            || !self.tail.is_empty()
        {
            spans.push(Span::raw(if has_title {
                spaces(self.separator)
            } else {
                " ".to_owned()
            }));
            let mut first = true;
            let mut item = |spans: &mut Vec<Span<'static>>, text: String, style: Style| {
                if !first {
                    spans.push(Span::raw(" "));
                }
                first = false;
                spans.push(Span::styled(text, style));
            };
            if !self.conversation
                && let Some((mark, style)) = self.mark
            {
                item(&mut spans, mark.to_string(), style);
            }
            if let Some((label, style)) = &self.label {
                item(&mut spans, label.clone(), *style);
            }
            if let Some(stat) = &self.stat {
                item(&mut spans, stat.clone(), theme.meta);
            }
            for piece in &self.tail {
                spans.push(Span::styled(format!(" \u{b7} {piece}"), theme.meta));
            }
        }
        if self.dim {
            for span in &mut spans {
                span.style = span.style.add_modifier(Modifier::DIM);
            }
        }
        spans
    }

    fn width(&self) -> usize {
        self.spans(None)
            .iter()
            .map(|span| text_width(&span.content))
            .sum()
    }

    /// Cut pieces in the order of the layout rules until the row fits `width`.
    fn fit(mut self, width: usize, shell_operator: Option<Style>) -> Vec<Span<'static>> {
        if width < 3 {
            let mut spans = self.spans(None);
            spans.truncate(1);
            return spans;
        }
        if self.width() > width {
            self.separator = 1;
        }
        if self.path && self.width() > width {
            self.stat = None;
            if self.width() > width {
                self.tail.clear();
            }
        }
        if self.width() > width
            && let Some(columns) = self.subject.as_deref().map(text_width)
            && columns > 8
        {
            let target = columns.saturating_sub(self.width() - width).max(8);
            let path = self.path;
            self.subject = self.subject.take().map(|text| {
                if path {
                    shorten_middle(&text, target, text_width)
                } else {
                    cut_to(&text, target)
                }
            });
        }
        if self.width() > width
            && let Some((label, _)) = self.label.as_mut()
            && text_width(label) > 12
        {
            *label = cut_to(label, 12);
        }
        if self.width() > width {
            self.tail.clear();
        }
        if self.width() > width {
            self.subject = None;
        }
        if self.width() > width {
            self.label = None;
            self.stat = None;
        }
        if self.width() > width {
            let target = text_width(&self.title).saturating_sub(self.width() - width);
            self.title = if target == 0 {
                String::new()
            } else {
                cut_force(&self.title, target)
            };
        }
        self.spans(shell_operator)
    }
}

/// Colour shell control characters without treating quoted or escaped arguments as operators.
fn shell_command_spans(command: &str, plain: Style, operator: Style) -> Vec<Span<'static>> {
    let operator = plain.patch(operator);
    let mut spans = Vec::new();
    let mut quote = None;
    let mut escaped = false;
    let mut word_start = true;
    let mut start = 0;
    let mut current = plain;
    for (offset, cluster) in command.grapheme_indices(true) {
        let ch = cluster.chars().next().expect("nonempty grapheme");
        if ch == '#' && word_start && quote.is_none() && !escaped {
            if offset > start {
                spans.push(Span::styled(command[start..offset].to_owned(), current));
            }
            start = offset;
            current = plain;
            break;
        }
        let control = quote.is_none() && !escaped && matches!(ch, '|' | '&' | ';' | '<' | '>');
        let style = if control { operator } else { plain };
        if style != current {
            if offset > start {
                spans.push(Span::styled(command[start..offset].to_owned(), current));
            }
            start = offset;
            current = style;
        }
        word_start = quote.is_none() && !escaped && (ch.is_whitespace() || control);
        if escaped {
            escaped = false;
        } else if ch == '\\' && quote != Some('\'') {
            escaped = true;
        } else if quote == Some(ch) {
            quote = None;
        } else if quote.is_none() && matches!(ch, '\'' | '"' | '`') {
            quote = Some(ch);
        }
    }
    if start < command.len() {
        spans.push(Span::styled(command[start..].to_owned(), current));
    }
    spans
}

fn is_shell(cell: &ToolCell) -> bool {
    matches!(cell.name.as_str(), "terminal" | "execute_code")
}

fn stat_text(view: &ToolView, stats: Option<DiffStats>) -> Option<String> {
    let diff = view.diff.as_ref()?;
    let stats = stats?;
    let counts = if stats.files > 1 {
        format!("{} files +{} -{}", stats.files, stats.added, stats.removed)
    } else {
        format!("+{} -{}", stats.added, stats.removed)
    };
    // Hermes cut the diff it sent: the counts are what it showed, not what the call changed.
    Some(if diff.is_partial() {
        format!("{counts} partial")
    } else {
        counts
    })
}

/// The first row's pieces, with the strings clipped to `clip_to` columns when given.
fn header<'a>(
    view: &ToolView,
    ctx: &Ctx<'a>,
    elapsed: Option<Duration>,
    clip_to: Option<usize>,
) -> Header<'a> {
    let theme = ctx.theme;
    let limit = |text: &str| match clip_to {
        Some(max) => clip(&clean(text), max),
        None => clean(text),
    };
    let stat = stat_text(view, ctx.stats);
    let path = matches!(view.title.as_str(), "Read" | "Write" | "Edit");
    let duration = view.duration.as_deref().map(limit);
    let (glyph, mark, label, stat, tail, dim) = match &view.outcome {
        OutcomeView::Running => {
            let seconds = elapsed.map_or(0, |elapsed| elapsed.as_secs());
            let label = match ctx.waiting {
                Some(attention) => ("waiting for you".to_owned(), attention),
                None if seconds >= 1 => (format!("running {seconds}s"), theme.meta),
                None => ("running".to_owned(), theme.meta),
            };
            let tail = view.progress.as_deref().map(limit).into_iter().collect();
            (
                theme.glyph_running,
                Some(('\u{2026}', theme.glyph_running)),
                Some(label),
                None,
                tail,
                false,
            )
        }
        OutcomeView::Succeeded { headline } => (
            theme.glyph_ok,
            Some(('\u{2713}', theme.glyph_ok)),
            None,
            stat.or_else(|| headline.as_deref().map(limit)),
            duration.into_iter().collect(),
            false,
        ),
        OutcomeView::Failed { headline, .. } => (
            theme.glyph_failed,
            Some(('\u{2717}', theme.glyph_failed)),
            Some((limit(headline), theme.error)),
            None,
            duration.into_iter().collect(),
            false,
        ),
        OutcomeView::Unfinished => (
            theme.glyph_muted,
            Some(('\u{25cc}', theme.glyph_muted)),
            Some(("not finished".to_owned(), theme.meta)),
            stat,
            Vec::new(),
            false,
        ),
        OutcomeView::Stopped => (
            theme.glyph_muted,
            Some(('\u{25cc}', theme.glyph_muted)),
            Some(("stopped".to_owned(), theme.meta)),
            None,
            duration.into_iter().collect(),
            false,
        ),
        OutcomeView::Unknown => (theme.glyph_muted, None, None, stat, Vec::new(), true),
    };
    Header {
        theme,
        glyph,
        title: limit(&view.title),
        subject: view
            .subject
            .as_deref()
            .map(|text| if path { clean(text) } else { limit(text) }),
        edit: view.diff.is_some(),
        path,
        mark,
        label,
        stat,
        tail,
        separator: 2,
        dim,
        conversation: ctx.conversation,
    }
}

/// Wrap styled spans at cluster boundaries. Continuation rows start with `indent` spaces,
/// unless the width leaves no room for text after them.
fn wrap_spans(spans: &[Span<'static>], width: usize, indent: usize) -> Vec<Line<'static>> {
    let lead = if width > indent { indent } else { 0 };
    let mut rows: Vec<Vec<Span<'static>>> = vec![Vec::new()];
    let mut used = 0;
    let mut text_columns = 0;
    for span in spans {
        for cluster in span.content.graphemes(true) {
            let mut columns = text_width(cluster);
            let mut shown = cluster;
            if text_columns > 0 && used + columns > width {
                rows.push(if lead > 0 {
                    vec![Span::raw(spaces(lead))]
                } else {
                    Vec::new()
                });
                used = lead;
                text_columns = 0;
            }
            if used + columns > width {
                shown = "\u{2026}";
                columns = 1;
            }
            used += columns;
            text_columns += columns;
            let row = rows.last_mut().expect("rows always holds a row");
            match row.last_mut() {
                Some(last) if last.style == span.style && text_columns > columns => {
                    last.content.to_mut().push_str(shown);
                }
                _ => row.push(Span::styled(shown.to_owned(), span.style)),
            }
        }
    }
    rows.into_iter().map(Line::from).collect()
}

/// The first row when it must show the whole subject: it wraps instead of being cut.
fn full_header(view: &ToolView, ctx: &Ctx<'_>, elapsed: Option<Duration>) -> Vec<Line<'static>> {
    let spans = header(view, ctx, elapsed, None).spans(ctx.shell_operator);
    wrap_spans(&spans, ctx.width, 2)
}

/// The failure text of a failed cell, without the exit code the headline starts with.
fn failure_text(view: &ToolView) -> Option<String> {
    let OutcomeView::Failed { headline, detail } = &view.outcome else {
        return None;
    };
    if let Some(detail) = detail {
        return Some(detail.clone());
    }
    let exit = view
        .output
        .as_ref()
        .and_then(|output| output.exit_code)
        .filter(|code| *code != 0);
    let text = match exit {
        Some(code) => {
            let lead = format!("exit {code}");
            match headline.strip_prefix(&lead) {
                Some("") => return None,
                Some(rest) => rest.strip_prefix(": ").unwrap_or(headline),
                None => headline,
            }
        }
        None if headline == "failed" => return None,
        None => headline,
    };
    Some(text.to_owned())
}

/// A body of at most `max_lines` logical lines and `max_rows` screen rows, then a more-lines
/// row. A line that only partly fits ends with `…`. Wrapping stops at the row limit, so a long
/// line is never wrapped whole.
struct Preview<'a> {
    text: &'a str,
    total_lines: usize,
    style: Style,
    max_lines: usize,
    max_rows: usize,
    cut_by_hermes: bool,
}

fn push_preview(out: &mut Vec<Line<'static>>, preview: &Preview<'_>, ctx: &Ctx<'_>) {
    let prefixed = ctx.width > BODY_COLUMNS;
    let avail = if prefixed {
        ctx.width - BODY_COLUMNS
    } else {
        ctx.width
    };
    let mut rows: Vec<String> = Vec::new();
    let mut shown_lines = 0usize;
    let mut rows_left = preview.max_rows;
    for raw in preview.text.split('\n').take(preview.max_lines) {
        if rows_left == 0 {
            break;
        }
        let line = sanitize(raw);
        let mut wrap = WrapRows::new(&line, avail);
        let mut taken = 0;
        while taken < rows_left {
            let Some(row) = wrap.next() else { break };
            rows.push(row.into_owned());
            taken += 1;
        }
        shown_lines += 1;
        if wrap.has_more() {
            if let Some(last) = rows.last_mut() {
                *last = cut_force(last, avail);
            }
            rows_left = 0;
        } else {
            rows_left -= taken;
        }
    }
    let hidden = preview.total_lines.saturating_sub(shown_lines);
    let has_lead = !out.is_empty();
    let count = rows.len();
    for (index, mut row) in rows.into_iter().enumerate() {
        if hidden == 0 && preview.cut_by_hermes && index + 1 == count {
            row.push_str(CUT_NOTE);
            row = cut_to(&row, avail);
        }
        out.push(body_row(
            !has_lead && index == 0,
            prefixed,
            row,
            preview.style,
            ctx,
        ));
    }
    if hidden > 0 {
        let mut text = format!("{BODY_REST}\u{2026} +{hidden} lines{}", ctx.hint_suffix());
        if preview.cut_by_hermes {
            text.push_str(CUT_NOTE);
        }
        out.push(fixed(&text, ctx.theme.meta, ctx.width));
    }
}

fn body_row(
    first: bool,
    prefixed: bool,
    text: String,
    style: Style,
    ctx: &Ctx<'_>,
) -> Line<'static> {
    if !prefixed {
        return Line::from(Span::styled(text, style));
    }
    let lead = if first {
        Span::styled(BODY_FIRST, ctx.theme.meta)
    } else {
        Span::raw(BODY_REST)
    };
    Line::from(vec![lead, Span::styled(text, style)])
}

fn push_no_output(out: &mut Vec<Line<'static>>, cut: bool, ctx: &Ctx<'_>) {
    let lead = if out.is_empty() {
        BODY_FIRST
    } else {
        BODY_REST
    };
    let mut text = format!("{lead}(no output)");
    if cut {
        text.push_str(CUT_NOTE);
    }
    out.push(fixed(&text, ctx.theme.meta, ctx.width));
}

fn push_provenance(out: &mut Vec<Line<'static>>, provenance: &str, ctx: &Ctx<'_>) {
    let prefixed = ctx.width > BODY_COLUMNS;
    let avail = if prefixed {
        ctx.width - BODY_COLUMNS
    } else {
        ctx.width
    };
    let columns = u16::try_from(avail).unwrap_or(u16::MAX);
    let mut first = out.is_empty();
    for row in word_wrapped(provenance, columns) {
        let line = body_row(first, prefixed, row, ctx.theme.provenance, ctx);
        out.push(sanitize_line(line));
        first = false;
    }
}

struct WritePreview<'a> {
    path: &'a str,
    lines: Vec<(usize, &'a str)>,
    total: usize,
    includes_content: bool,
}

impl<'a> WritePreview<'a> {
    fn new(
        cell: &'a ToolCell,
        model: &'a DiffModel,
        stats: DiffStats,
        detail: Detail,
    ) -> Option<Self> {
        let [file] = model.files.as_slice() else {
            return None;
        };
        if cell.name != "write_file" || stats.added == 0 || stats.removed != 0 {
            return None;
        }
        // Reuse the receipt count to avoid a second scan of a generated file. Any
        // extra rows must be metadata (such as a missing final newline), never context.
        let rows = file.hunks.iter().flat_map(|hunk| &hunk.rows);
        let count: usize = file.hunks.iter().map(|hunk| hunk.rows.len()).sum();
        if count != stats.added && rows.clone().any(|row| row.kind == RowKind::Context) {
            return None;
        }
        // A gateway cut can hide a replacement after a long run of additions.
        if model.is_partial()
            && file.hunks.iter().any(|hunk| {
                hunk.old_start.is_none()
                    || !hunk
                        .header
                        .split_whitespace()
                        .nth(1)
                        .is_some_and(|old| old.ends_with(",0"))
            })
        {
            return None;
        }
        let path = cell
            .args
            .as_ref()
            .and_then(|args| args.get("path")?.as_str())
            .or_else(|| file.display_path())
            .or(cell.context.as_deref())
            .unwrap_or_default();
        let limit = if detail == Detail::Compact {
            COMPACT_WRITE_ROWS
        } else {
            stats.added
        };
        let mut lines: Vec<_> = rows
            .filter(|row| row.kind == RowKind::Added)
            .take(limit)
            .enumerate()
            .map(|(index, row)| {
                (
                    row.new_no.map_or(index + 1, |n| n as usize),
                    row.text.as_str(),
                )
            })
            .collect();

        // Full detail already prints the arguments. Show the source once, extending
        // a shortened gateway preview only if it matches the start of the write.
        let mut includes_content = false;
        if detail == Detail::Full
            && cell.status == ToolStatus::Succeeded
            && file.hunks.len() == 1
            && file.hunks[0].new_start == Some(1)
            && let Some(source) = cell
                .args
                .as_ref()
                .and_then(|args| args.get("content")?.as_str())
        {
            let mut supplied = source.lines();
            if lines.iter().all(|&(_, text)| supplied.next() == Some(text))
                && (model.is_partial() || supplied.clone().next().is_none())
            {
                includes_content = true;
                lines.extend(
                    supplied
                        .enumerate()
                        .map(|(i, text)| (stats.added + i + 1, text)),
                );
            }
        }
        let total = stats.added.max(lines.len());
        Some(Self {
            path,
            lines,
            total,
            includes_content,
        })
    }

    fn draw(&self, out: &mut Vec<Line<'static>>, ctx: &Ctx<'_>, compact: bool) {
        let code = &ctx.theme.code;
        let mut highlight = crate::markdown::highlight::file_highlighter(self.path, code);
        let mut left = if compact {
            COMPACT_WRITE_ROWS
        } else {
            usize::MAX
        };
        let digits = self
            .lines
            .iter()
            .map(|&(n, _)| n)
            .max()
            .unwrap_or(1)
            .to_string()
            .len();
        let gutter = (usize::from(DIFF_INDENT) + digits + 1).min(ctx.width.saturating_sub(1));
        let columns = ctx.width - gutter;
        let mut shown = 0;
        let mut clipped = false;
        for &(number, source) in &self.lines {
            if left == 0 {
                break;
            }
            let raw = if compact {
                preview_prefix(source, columns * left)
            } else {
                source
            };
            clipped = raw.len() < source.len();
            let text = sanitize(raw);
            let wrapped = crate::composer::wrap::wrap(&text, columns);
            let visible = &wrapped[..left.min(wrapped.len())];
            clipped |= visible.len() < wrapped.len();
            let end = visible.last().map_or(0, |piece| piece.end);
            let styled = highlight(&text[..end]);
            for (index, piece) in visible.iter().enumerate() {
                let prefix = if index == 0 && gutter > digits {
                    format!("{number:>width$} ", width = gutter - 1)
                } else {
                    spaces(gutter)
                };
                let mut spans = vec![Span::styled(prefix, code.line_number)];
                let mut start = piece.start;
                let mut end = piece.end;
                if index > 0 {
                    start = end - text[start..end].trim_start_matches(' ').len();
                }
                if index + 1 < wrapped.len() {
                    end = start + text[start..end].trim_end_matches(' ').len();
                }
                if start == end && index > 0 {
                    continue;
                }
                if (columns == 1 && text_width(&text[start..end]) > columns)
                    || (clipped && raw.is_empty())
                {
                    spans.push(Span::styled("…", code.text));
                } else {
                    append_code_spans(&mut spans, &styled, start..end);
                }
                out.push(Line::from(spans));
                left -= 1;
            }
            shown += 1;
            if clipped {
                break;
            }
        }
        let hidden = self.total - shown;
        if hidden > 0 || clipped {
            let more = match hidden {
                0 => "more of this line".to_string(),
                1 => "+1 more line".to_string(),
                n => format!("+{n} more lines"),
            };
            let text = format!("    … {more}{}", ctx.hint_suffix());
            out.push(fixed(&text, ctx.theme.meta, ctx.width));
        }
    }
}

/// Keep one extra cluster for wrap lookahead. Bound the byte scan too, since a
/// single cluster can contain arbitrarily many combining marks. Drop the last
/// cluster of a byte-limited slice in case it continues past the cutoff.
fn preview_prefix(source: &str, columns: usize) -> &str {
    let bytes = (columns + 1) * 32;
    let bounded = if source.len() > bytes {
        let prefix = &source[..source.floor_char_boundary(bytes)];
        let end = prefix
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i);
        &prefix[..end]
    } else {
        source
    };
    bounded
        .grapheme_indices(true)
        .nth(columns + 1)
        .map_or(bounded, |(end, _)| &bounded[..end])
}

/// Wrap the whole source line first so syntax boundaries never split a word.
fn append_code_spans(out: &mut Vec<Span<'static>>, line: &Line<'_>, range: std::ops::Range<usize>) {
    let mut offset = 0;
    for span in &line.spans {
        if offset >= range.end {
            break;
        }
        let start = range.start.saturating_sub(offset);
        let end = (range.end - offset).min(span.content.len());
        if start < end {
            out.push(Span::styled(
                span.content[start..end].to_owned(),
                span.style,
            ));
        }
        offset += span.content.len();
    }
}

fn push_diff(
    out: &mut Vec<Line<'static>>,
    view: &ToolView,
    options: &ToolRenderOptions,
    ctx: &Ctx<'_>,
    compact: bool,
) {
    let Some(model) = &view.diff else { return };
    if let Some(write) = &ctx.write {
        write.draw(out, ctx, compact);
    } else {
        let (rows, hidden) = diff_lines(
            model,
            &DiffRenderOptions {
                // The room of the cell, not of the screen: the chat keeps one column free.
                width: u16::try_from(ctx.width).unwrap_or(u16::MAX),
                indent: DIFF_INDENT,
                max_rows: compact.then_some(COMPACT_DIFF_ROWS),
                theme: options.theme.clone(),
                color: options.color,
            },
        );
        out.extend(rows);
        if hidden > 0 {
            let text = format!(
                "{}\u{2026} +{hidden} more diff lines{}",
                spaces(usize::from(DIFF_INDENT)),
                ctx.hint_suffix()
            );
            out.push(fixed(&text, ctx.theme.meta, ctx.width));
        }
    }
    for note in &model.notes {
        let text = format!("{}{}", spaces(usize::from(DIFF_INDENT)), clean(note));
        out.push(fixed(&text, ctx.theme.diff_note, ctx.width));
    }
}

fn compact_body(
    cell: &ToolCell,
    view: &ToolView,
    options: &ToolRenderOptions,
    ctx: &Ctx<'_>,
    verbosity: ToolVerbosity,
) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    if let Some(provenance) = &view.provenance {
        push_provenance(&mut out, provenance, ctx);
    }
    if !view.questions.is_empty() {
        push_questions(&mut out, &view.questions, ctx);
        return out;
    }
    if view.quiet {
        return out;
    }
    let theme = ctx.theme;
    let shell = is_shell(cell);
    match &view.outcome {
        OutcomeView::Running | OutcomeView::Stopped => {}
        // The inline receipt has already checked the result for failures,
        // including completions that carried no error flag.
        OutcomeView::Succeeded { .. } if shell && verbosity != ToolVerbosity::Full => {}
        OutcomeView::Succeeded { .. } | OutcomeView::Unfinished | OutcomeView::Unknown => {
            if view.diff.is_some() {
                push_diff(&mut out, view, options, ctx, true);
            } else if shell
                && matches!(view.outcome, OutcomeView::Succeeded { .. })
                && let Some(output) = &view.output
            {
                if output.text.is_empty() {
                    push_no_output(&mut out, output.cut_by_hermes, ctx);
                } else {
                    let preview = Preview {
                        text: &output.text,
                        total_lines: output.lines,
                        style: theme.output,
                        max_lines: 3,
                        max_rows: 6,
                        cut_by_hermes: output.cut_by_hermes,
                    };
                    push_preview(&mut out, &preview, ctx);
                }
            }
        }
        OutcomeView::Failed { detail, .. } => {
            let output = view
                .output
                .as_ref()
                .filter(|output| !output.text.is_empty());
            if shell {
                if let Some(output) = output {
                    let preview = Preview {
                        text: &output.text,
                        total_lines: output.lines,
                        style: theme.output,
                        max_lines: 6,
                        max_rows: 10,
                        cut_by_hermes: output.cut_by_hermes,
                    };
                    push_preview(&mut out, &preview, ctx);
                } else if let Some(text) = failure_text(view) {
                    push_failure(&mut out, &text, ctx);
                }
            } else if let Some(text) = detail {
                push_failure(&mut out, text, ctx);
            }
        }
    }
    out
}

/// Each question word-wrapped, and under it `→ answer` with a hanging indent, when the row
/// records the answer.
fn push_questions(out: &mut Vec<Line<'static>>, questions: &[AskedQuestion], ctx: &Ctx<'_>) {
    const ARROW: &str = "\u{2192} ";
    const HANG: &str = "  ";
    let prefixed = ctx.width > BODY_COLUMNS;
    let avail = if prefixed {
        ctx.width - BODY_COLUMNS
    } else {
        ctx.width
    };
    let columns = |width: usize| u16::try_from(width).unwrap_or(u16::MAX);
    let mut first = true;
    for asked in questions {
        for row in word_wrapped(&asked.question, columns(avail)) {
            out.push(body_row(first, prefixed, row, ctx.theme.output, ctx));
            first = false;
        }
        let Some(answer) = &asked.answer else {
            continue;
        };
        let inner = avail.saturating_sub(text_width(HANG));
        for (index, row) in word_wrapped(answer, columns(inner)).into_iter().enumerate() {
            let lead = if index == 0 { ARROW } else { HANG };
            out.push(body_row(
                false,
                prefixed,
                format!("{lead}{row}"),
                ctx.theme.output,
                ctx,
            ));
        }
    }
}

fn push_failure(out: &mut Vec<Line<'static>>, text: &str, ctx: &Ctx<'_>) {
    let preview = Preview {
        text,
        total_lines: text.split('\n').count(),
        style: ctx.theme.error,
        max_lines: 6,
        max_rows: 10,
        cut_by_hermes: false,
    };
    push_preview(out, &preview, ctx);
}

/// A dim section title and its text, every row prefixed with four spaces.
fn push_section(
    out: &mut Vec<Line<'static>>,
    title: &str,
    text: &str,
    style: Style,
    ctx: &Ctx<'_>,
) {
    out.push(fixed(&format!("  {title}"), ctx.theme.meta, ctx.width));
    let lead = 4;
    let (prefix, avail) = if ctx.width > lead {
        (spaces(lead), ctx.width - lead)
    } else {
        (String::new(), ctx.width)
    };
    for raw in text.split('\n') {
        let line = sanitize(raw);
        for row in WrapRows::new(&line, avail) {
            let mut spans = Vec::with_capacity(2);
            if !prefix.is_empty() {
                spans.push(Span::raw(prefix.clone()));
            }
            spans.push(Span::styled(row.into_owned(), style));
            out.push(Line::from(spans));
        }
    }
}

/// A script or message can be a multiline string within a tool's arguments. Use the
/// original lines for both display and search instead of quoting the string as JSON.
pub(crate) fn argument_text(args: &Value) -> String {
    let pretty =
        |value: &Value| serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string());
    let Some(fields) = args.as_object().filter(|fields| {
        fields
            .values()
            .filter_map(Value::as_str)
            .any(|s| s.contains('\n'))
    }) else {
        return pretty(args);
    };
    let mut out = String::new();
    for (name, value) in fields {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(name);
        out.push(':');
        if let Some(text) = value.as_str() {
            out.push(if text.contains('\n') { '\n' } else { ' ' });
            out.push_str(text);
        } else {
            out.push(' ');
            out.push_str(&pretty(value));
        }
    }
    out
}

fn result_object(cell: &ToolCell) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(cell.result.as_deref()?) {
        Ok(Value::Object(map)) => Some(map),
        _ => None,
    }
}

/// The pretty-printed result object when it holds no output text. The diff the cell drew from
/// its `diff` key is left out so it is not printed twice.
fn object_text(cell: &ToolCell, view: &ToolView) -> Option<String> {
    let mut map = result_object(cell)?;
    if OUTPUT_KEYS
        .iter()
        .any(|key| map.get(*key).is_some_and(Value::is_string))
    {
        return None;
    }
    if cell.diff.is_none() && view.diff.is_some() {
        map.remove("diff");
    }
    if map.is_empty() {
        return None;
    }
    serde_json::to_string_pretty(&Value::Object(map)).ok()
}

const OUTPUT_NOT_SENT: &str = "Hermes does not send the output of earlier calls";

/// A session that is opened again brings its calls back, for most tools without what they gave.
fn output_not_sent(cell: &ToolCell) -> bool {
    cell.status == ToolStatus::Unknown && cell.result.is_none()
}

fn full_lines(
    cell: &ToolCell,
    view: &ToolView,
    options: &ToolRenderOptions,
    ctx: &Ctx<'_>,
) -> Vec<Line<'static>> {
    let theme = ctx.theme;
    let mut out = full_header(view, ctx, options.elapsed);
    if let Some(provenance) = &view.provenance {
        out.push(fixed("  Approval", theme.meta, ctx.width));
        let indent = if ctx.width > 4 { 4 } else { 0 };
        let prefix = spaces(indent);
        let avail = u16::try_from(ctx.width.saturating_sub(indent).max(1)).unwrap_or(u16::MAX);
        for row in word_wrapped(provenance, avail) {
            let mut spans = Vec::with_capacity(2);
            if indent > 0 {
                spans.push(Span::raw(prefix.clone()));
            }
            spans.push(Span::styled(row, theme.provenance));
            out.push(sanitize_line(Line::from(spans)));
        }
    }
    let remaining;
    let args = if ctx
        .write
        .as_ref()
        .is_some_and(|write| write.includes_content)
        && let Some(fields) = cell.args.as_ref().and_then(Value::as_object)
    {
        remaining = Value::Object(
            fields
                .iter()
                .filter(|(key, _)| *key != "content")
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        );
        Some(&remaining)
    } else {
        cell.args.as_ref()
    };
    if let Some(args) = args
        && !args.as_object().is_some_and(Map::is_empty)
    {
        out.push(fixed("  Arguments", theme.meta, ctx.width));
        let indent = if ctx.width > 4 { 4 } else { 0 };
        let prefix = spaces(indent);
        for row in word_wrapped(&argument_text(args), (ctx.width - indent) as u16) {
            out.push(Line::from(vec![
                Span::raw(prefix.clone()),
                Span::styled(row, theme.output),
            ]));
        }
    }
    let output = view
        .output
        .as_ref()
        .filter(|output| !output.text.is_empty());
    if let Some(output) = output {
        push_section(&mut out, "Output", &output.text, theme.output, ctx);
    } else if let Some(text) = failure_text(view) {
        push_section(&mut out, "Error", &text, theme.error, ctx);
    } else if let Some(text) = object_text(cell, view) {
        push_section(&mut out, "Output", &text, theme.output, ctx);
    } else if output_not_sent(cell) {
        let text = format!("{OUTPUT_NOT_SENT}.");
        push_section(&mut out, "Output", &text, theme.meta, ctx);
    }
    if let Some(note) = view
        .output
        .as_ref()
        .and_then(|output| output.tool_note.as_deref())
    {
        let text = format!("{}{}", spaces(usize::from(DIFF_INDENT)), clean(note));
        out.push(fixed(&text, theme.meta, ctx.width));
    }
    push_diff(&mut out, view, options, ctx, false);
    if view
        .output
        .as_ref()
        .is_some_and(|output| output.cut_by_hermes)
    {
        let text = format!(
            "{}{}",
            spaces(usize::from(DIFF_INDENT)),
            CUT_NOTE.trim_start()
        );
        out.push(fixed(&text, theme.meta, ctx.width));
    }
    out
}

/// Rows for one tool cell. Issue 221.
#[must_use]
pub fn tool_lines(cell: &ToolCell, options: &ToolRenderOptions) -> Vec<Line<'static>> {
    tool_lines_with_layout(cell, options, false, None, None, Display::PREVIEW)
}

fn tool_lines_with_layout(
    cell: &ToolCell,
    options: &ToolRenderOptions,
    conversation: bool,
    home: Option<&Path>,
    waiting: Option<Style>,
    display: Display,
) -> Vec<Line<'static>> {
    let indent = usize::from(conversation && options.width >= 12);
    let width = usize::from(options.width).saturating_sub(indent).max(1);
    let view = match options.detail {
        Detail::Compact => inline_receipt(
            cell,
            home,
            display.approvals == ApprovalDisplay::SessionVisible,
        ),
        Detail::Full => tool_view(cell),
    };
    let stats = view.diff.as_ref().map(DiffModel::stats);
    let ctx = Ctx {
        theme: &options.theme,
        stats,
        write: view
            .diff
            .as_ref()
            .and_then(|model| WritePreview::new(cell, model, stats?, options.detail)),
        shell_operator: if cell.name == "terminal" {
            options.theme.shell_operator
        } else {
            None
        },
        width,
        hint: options.expand_hint.clone(),
        conversation,
        waiting,
    };
    let mut lines = match options.detail {
        Detail::Compact => {
            let spans =
                header(&view, &ctx, options.elapsed, Some(width)).fit(width, ctx.shell_operator);
            let mut lines = vec![Line::from(spans)];
            lines.extend(compact_body(cell, &view, options, &ctx, display.verbosity));
            lines
        }
        Detail::Full => full_lines(cell, &view, options, &ctx),
    };
    for line in &mut lines {
        clamp_line(line, width);
        if indent > 0 && !line.spans.is_empty() {
            line.spans.insert(0, Span::raw(" "));
        }
        if !options.color {
            plain_line(line);
        }
    }
    lines
}

/// The application's cell renderer, with tool cells drawn by this unit.
pub struct ToolCellLines {
    inner: Box<dyn CellLines>,
    display: Display,
    options: ToolRenderOptions,
    home: Option<PathBuf>,
    elapsed: HashMap<CellId, Duration>,
    conversation: bool,
    /// Running cells that wait for an answer from the user, and the style of their label.
    waiting: Vec<CellId>,
    waiting_style: Style,
}

impl ToolCellLines {
    /// Use the terminal's home folder for paths outside the session folder.
    #[must_use]
    pub fn with_home(mut self, home: Option<PathBuf>) -> Self {
        self.home = home;
        self
    }

    /// Wrap the renderer the application already uses for other cells.
    #[must_use]
    pub fn new(inner: Box<dyn CellLines>, options: ToolRenderOptions) -> Self {
        Self {
            inner,
            display: Display::PREVIEW,
            options,
            home: None,
            elapsed: HashMap::new(),
            conversation: false,
            waiting: Vec::new(),
            waiting_style: Style::new(),
        }
    }

    /// Use the chat gutter and lead the row with the tool's outcome.
    pub fn in_conversation(mut self) -> Self {
        self.conversation = true;
        self
    }

    /// Copy elapsed times of running cells.
    pub fn set_clock(&mut self, clock: &ToolClock, now: Instant) {
        self.elapsed = clock
            .timers
            .keys()
            .filter_map(|id| clock.elapsed(*id, now).map(|elapsed| (*id, elapsed)))
            .collect();
    }

    /// Mark the running cells that wait for an answer from the user. Their row reads `waiting
    /// for you` in `style`, the attention colour, in place of their running time.
    pub fn set_waiting(&mut self, waiting: &[CellId], style: Style) {
        self.waiting = waiting.to_vec();
        self.waiting_style = style;
    }

    /// Replace the more-lines phrase.
    pub fn set_expand_hint(&mut self, hint: Option<String>) {
        self.options.expand_hint = hint;
    }

    /// Returns whether cached conversation rows need to be drawn again.
    pub fn set_display(&mut self, verbosity: ToolVerbosity, approvals: ApprovalDisplay) -> bool {
        let display = Display {
            verbosity,
            approvals,
        };
        let changed = self.display != display;
        self.display = display;
        changed
    }

    #[must_use]
    pub fn summarizes(&self) -> bool {
        self.options.detail == Detail::Compact
            && matches!(
                self.display.verbosity,
                ToolVerbosity::Quiet | ToolVerbosity::Off
            )
    }

    fn summary(&self, trace: ToolTrace) -> Option<ToolSummary> {
        match trace {
            ToolTrace::Protected => None,
            ToolTrace::Session => match self.display.approvals {
                ApprovalDisplay::SessionVisible => Some(ToolSummary::Count(1)),
                ApprovalDisplay::Bypassed => Some(ToolSummary::WithSessionWarning),
                _ => None,
            },
            ToolTrace::Routine
                if self.display.verbosity == ToolVerbosity::Off
                    && self.display.approvals == ApprovalDisplay::On =>
            {
                Some(ToolSummary::Hidden)
            }
            ToolTrace::Routine => Some(ToolSummary::Count(1)),
        }
    }

    /// Group by position, since identifiers can recur after a workspace session switch.
    #[must_use]
    pub fn summaries(
        &self,
        traces: impl IntoIterator<Item = ToolTrace>,
    ) -> Vec<Option<ToolSummary>> {
        let mut rows: Vec<Option<ToolSummary>> = Vec::new();
        let mut lead: Option<usize> = None;
        for trace in traces {
            let mut row = self.summary(trace);
            if let Some(ToolSummary::Count(_)) = row {
                if let Some(index) = lead
                    && let Some(ToolSummary::Count(count)) = &mut rows[index]
                {
                    *count += 1;
                    row = Some(ToolSummary::Hidden);
                } else {
                    lead = Some(rows.len());
                }
            } else {
                lead = None;
            }
            rows.push(row);
        }
        rows
    }

    #[must_use]
    pub fn summary_lines(&self, summary: ToolSummary, width: u16) -> Vec<Line<'static>> {
        let count = match summary {
            ToolSummary::Hidden => return Vec::new(),
            ToolSummary::Count(count) => count,
            ToolSummary::WithSessionWarning => 1,
        };
        let bypass = matches!(
            self.display.approvals,
            ApprovalDisplay::SessionVisible | ApprovalDisplay::Bypassed
        );
        let noun = if count == 1 { "tool" } else { "tools" };
        let result = if bypass { "auto-approved" } else { "succeeded" };
        let hint = self
            .options
            .expand_hint
            .as_deref()
            .map_or(String::new(), |hint| format!(" · {}", sanitize(hint)));
        let full = format!(" {count} {noun} {result}{hint}");
        let text = if fits(&full, usize::from(width)) {
            full
        } else {
            let hint = hint.strip_suffix(" to view").unwrap_or(&hint);
            let short = format!("{count} {result}{hint}");
            if fits(&short, usize::from(width)) {
                short
            } else {
                let key = hint.trim_start_matches(" · ");
                let tight = format!("{count} {result} {key}");
                if fits(&tight, usize::from(width)) {
                    tight
                } else if bypass {
                    format!("{count} auto {key}")
                } else {
                    format!("{count} ok {key}")
                }
            }
        };
        let theme = &self.options.theme;
        let style = if bypass { theme.provenance } else { theme.meta };
        let mut lines = vec![fixed(&text, style, usize::from(width))];
        if summary == ToolSummary::WithSessionWarning {
            let source = ApprovalsOffSource::Session.provenance_line();
            lines.extend(
                word_wrapped(source, width.max(1))
                    .into_iter()
                    .map(|row| Line::styled(row, theme.provenance)),
            );
        }
        if !self.options.color {
            lines.iter_mut().for_each(plain_line);
        }
        lines
    }
}

impl CellLines for ToolCellLines {
    fn lines(&self, cell: &Cell, width: u16) -> Vec<Line<'static>> {
        let Cell::Tool(tool) = cell else {
            return self.inner.lines(cell, width);
        };
        if self.summarizes()
            && let Some(summary) = self.summary(tool_trace(tool))
        {
            return self.summary_lines(summary, width);
        }
        let options = ToolRenderOptions {
            width,
            theme: self.options.theme.clone(),
            color: self.options.color,
            detail: self.options.detail,
            expand_hint: self.options.expand_hint.clone(),
            elapsed: self.elapsed.get(&tool.id).copied(),
        };
        let waiting = self
            .waiting
            .contains(&tool.id)
            .then_some(self.waiting_style);
        tool_lines_with_layout(
            tool,
            &options,
            self.conversation,
            self.home.as_deref(),
            waiting,
            self.display,
        )
    }

    fn left_out(&self, cell: &Cell, width: u16) -> Option<String> {
        let Cell::Tool(tool) = cell else {
            return self.inner.left_out(cell, width);
        };
        if output_not_sent(tool) {
            return Some(OUTPUT_NOT_SENT.to_owned());
        }
        let options = ToolRenderOptions {
            width,
            theme: self.options.theme.clone(),
            color: false,
            detail: Detail::Full,
            expand_hint: None,
            elapsed: None,
        };
        let full = tool_lines_with_layout(
            tool,
            &options,
            self.conversation,
            self.home.as_deref(),
            None,
            self.display,
        );
        match full.len().saturating_sub(1) {
            0 => None,
            1 => Some("+1 line".to_owned()),
            rest => Some(format!("+{rest} lines")),
        }
    }
}

/// When each running tool cell was first seen, and how long it has waited for the user.
pub struct ToolClock {
    timers: HashMap<CellId, Timer>,
}

/// One running cell's timer. Time spent waiting for an answer does not count.
#[derive(Clone, Copy, Debug)]
struct Timer {
    first_seen: Instant,
    /// Finished waits.
    held: Duration,
    /// The wait in progress, if the cell waits now.
    waiting_since: Option<Instant>,
}

impl Timer {
    fn running(&self, now: Instant) -> Duration {
        self.waiting_since
            .unwrap_or(now)
            .saturating_duration_since(self.first_seen)
            .saturating_sub(self.held)
    }
}

impl ToolClock {
    /// An empty clock.
    #[must_use]
    pub fn new() -> Self {
        Self {
            timers: HashMap::new(),
        }
    }

    /// Remember running cells and forget the ones that stopped.
    pub fn observe(&mut self, cells: &[Cell], now: Instant) {
        let running: Vec<CellId> = cells
            .iter()
            .filter_map(|cell| match cell {
                Cell::Tool(tool) if tool.status == ToolStatus::Running => Some(tool.id),
                _ => None,
            })
            .collect();
        self.timers.retain(|id, _| running.contains(id));
        for id in running {
            self.timers.entry(id).or_insert(Timer {
                first_seen: now,
                held: Duration::ZERO,
                waiting_since: None,
            });
        }
    }

    /// Stop the timers of the cells waiting for an answer, and restart the others where they
    /// stopped.
    pub fn set_waiting(&mut self, waiting: &[CellId], now: Instant) {
        for (id, timer) in &mut self.timers {
            match (waiting.contains(id), timer.waiting_since) {
                (true, None) => timer.waiting_since = Some(now),
                (false, Some(since)) => {
                    timer.held += now.saturating_duration_since(since);
                    timer.waiting_since = None;
                }
                _ => {}
            }
        }
    }

    /// How long one running cell has been on screen, less its waits for an answer.
    #[must_use]
    pub fn elapsed(&self, id: CellId, now: Instant) -> Option<Duration> {
        self.timers.get(&id).map(|timer| timer.running(now))
    }

    /// The next whole second of any running cell that is not waiting, or nothing when none.
    #[must_use]
    pub fn next_tick(&self, now: Instant) -> Option<Instant> {
        self.timers
            .values()
            .filter(|timer| timer.waiting_since.is_none())
            .map(|timer| {
                let running = timer.running(now);
                now + Duration::from_secs(running.as_secs() + 1).saturating_sub(running)
            })
            .min()
    }
}

impl Default for ToolClock {
    fn default() -> Self {
        Self::new()
    }
}

/// The "preparing" row while a tool call is still being written.
pub struct DraftingLine<'a> {
    /// The tool name, when one is being written.
    pub drafted: Option<&'a str>,
    /// Colours and weight.
    pub theme: &'a ToolTheme,
}

impl LiveSection for DraftingLine<'_> {
    fn height(&self, _width: u16) -> u16 {
        u16::from(self.drafted.is_some())
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        let Some(name) = self.drafted else { return };
        if area.width == 0 || area.height == 0 {
            return;
        }
        let cell = ToolCell {
            id: CellId::new(0),
            tool_id: String::new(),
            name: name.to_owned(),
            context: None,
            args: None,
            labels: Vec::new(),
            status: ToolStatus::Running,
            progress: None,
            summary: None,
            result: None,
            diff: None,
            duration_s: None,
            folder: None,
            approval_origin: None,
        };
        let title = clean(&tool_view(&cell).title);
        let text = cut_to(
            &format!("{GLYPH} Preparing {title}\u{2026}"),
            usize::from(area.width),
        );
        let line = Line::styled(text, self.theme.meta);
        buf.set_line(area.x, area.y, &line, area.width);
    }
}

impl ToolCellLines {
    /// The columns a receipt may fill, and the columns before it.
    fn receipt_columns(&self, width: u16) -> (usize, usize) {
        let indent = usize::from(self.conversation && width >= 12);
        (usize::from(width).saturating_sub(indent).max(1), indent)
    }

    /// Keep every row of a receipt in its columns, and drop the colours where there are none.
    fn finish_receipt(
        &self,
        mut lines: Vec<Line<'static>>,
        width: usize,
        indent: usize,
    ) -> Vec<Line<'static>> {
        for line in &mut lines {
            clamp_line(line, width);
            if indent > 0 && !line.spans.is_empty() {
                line.spans.insert(0, Span::raw(" "));
            }
            if !self.options.color {
                plain_line(line);
            }
        }
        lines
    }

    /// The one receipt that stands for a run, by the kind of its calls. While the run is `open`
    /// it is one row that says so.
    #[must_use]
    pub fn run_lines(&self, calls: &[&ToolCell], width: u16, open: bool) -> Vec<Line<'static>> {
        match calls.first().and_then(|call| run_kind(call)) {
            Some(RunKind::Repeated(_)) => self.repeated_lines(calls, width, open),
            _ => self.explored_lines(calls, width, open),
        }
    }

    /// The one receipt that stands for a run of read-only calls, such as
    /// `✓ Explored · Read lib.rs, main.rs · Search "fn parse"`.
    ///
    /// When the names do not fit, the receipt counts every call instead, such as
    /// `✓ Explored · 12 files, 3 searches`, and wraps the counts rather than cutting one. While
    /// the run is `open` it is always one row, such as `… Exploring · 2 files, 1 search`, or the
    /// total, such as `… Exploring · 50 calls`, when the counts by tool do not fit.
    #[must_use]
    pub fn explored_lines(
        &self,
        calls: &[&ToolCell],
        width: u16,
        open: bool,
    ) -> Vec<Line<'static>> {
        let theme = &self.options.theme;
        let (width, indent) = self.receipt_columns(width);
        let view = ExploredView::of(calls);
        let (mark, glyph, verb) = if open {
            ('\u{2026}', theme.glyph_running, "Exploring")
        } else {
            ('\u{2713}', theme.glyph_ok, "Explored")
        };
        let mark = if self.conversation {
            mark.to_string()
        } else {
            GLYPH.to_owned()
        };
        let lead = vec![
            Span::styled(mark, glyph),
            Span::raw(" "),
            Span::styled(verb, theme.title),
            Span::styled(EXPLORED_SEPARATOR, theme.meta),
        ];
        let lead_width: usize = lead.iter().map(|span| text_width(&span.content)).sum();
        let room = width.saturating_sub(lead_width);
        let tallies: Vec<String> = view.tallies().iter().map(|tally| clean(tally)).collect();
        let lines = if open {
            let mut row = lead;
            // The preview is one row: when the counts by tool do not fit, the total does, so no
            // count is cut.
            let mut counts = tallies.join(", ");
            if !fits(&counts, room) {
                let calls = view.calls();
                counts = format!("{calls} {}", if calls == 1 { "call" } else { "calls" });
            }
            if room >= 2 {
                row.push(Span::styled(cut_to(&counts, room), theme.meta));
            } else {
                row.pop();
            }
            vec![Line::from(row)]
        } else if let Some(row) = explored_detail(&view, lead.clone(), room, theme) {
            vec![row]
        } else {
            explored_counts(lead, &tallies, room, width, theme.meta)
        };
        self.finish_receipt(lines, width, indent)
    }
}

/// Between the parts of a receipt that stands for several calls.
const EXPLORED_SEPARATOR: &str = " \u{b7} ";

/// The receipt that names every thing a run acted on, when it fits in `room` columns after the
/// lead.
fn explored_detail(
    view: &ExploredView,
    mut row: Vec<Span<'static>>,
    room: usize,
    theme: &ToolTheme,
) -> Option<Line<'static>> {
    let mut used = 0;
    for (index, group) in view.groups.iter().enumerate() {
        if index > 0 {
            used += text_width(EXPLORED_SEPARATOR);
            row.push(Span::styled(EXPLORED_SEPARATOR, theme.meta));
        }
        let detail = group.detail();
        let named = detail
            .strip_prefix(group.title.as_str())
            .unwrap_or(&detail)
            .trim_start();
        let title = clean(&group.title);
        used += text_width(&title);
        row.push(Span::styled(title, theme.title));
        if !named.is_empty() {
            let named = clean(named);
            used += 1 + text_width(&named);
            row.push(Span::raw(" "));
            row.push(Span::styled(named, theme.subject));
        }
        if used > room {
            return None;
        }
    }
    Some(Line::from(row))
}

/// The receipt that counts every call, wrapped at the counts: a count is never cut while a
/// row can hold it.
fn explored_counts(
    lead: Vec<Span<'static>>,
    tallies: &[String],
    room: usize,
    width: usize,
    meta: Style,
) -> Vec<Line<'static>> {
    const CONTINUATION: usize = 2;
    let mut lines = Vec::new();
    let mut row = lead;
    let mut free = room;
    let mut first_in_row = true;
    for (index, tally) in tallies.iter().enumerate() {
        let piece = if index + 1 < tallies.len() {
            format!("{tally},")
        } else {
            tally.clone()
        };
        let needed = text_width(&piece) + usize::from(!first_in_row);
        if !first_in_row && needed > free {
            lines.push(Line::from(std::mem::take(&mut row)));
            let lead = CONTINUATION.min(width.saturating_sub(1));
            row.push(Span::raw(spaces(lead)));
            free = width.saturating_sub(lead);
            first_in_row = true;
        }
        let text = if first_in_row {
            piece
        } else {
            format!(" {piece}")
        };
        let text = cut_to(&text, free.max(1));
        free = free.saturating_sub(text_width(&text));
        row.push(Span::styled(text, meta));
        first_in_row = false;
    }
    lines.push(Line::from(row));
    lines
}

/// Which tool cells of a slice of the transcript draw as one receipt.
///
/// Each run of two or more calls that [`talaria_core::session::tool_runs::finished_runs`] finds
/// draws as one receipt on its first call; its other calls draw nothing. An open run
/// draws its one-row preview the same way, and a single call keeps its own receipt.
#[derive(Default)]
pub struct FoldPlan<'a> {
    leads: HashMap<CellId, (Vec<&'a ToolCell>, bool)>,
    folded: std::collections::HashSet<CellId>,
    summaries: HashMap<CellId, ToolSummary>,
}

impl<'a> FoldPlan<'a> {
    /// A plan that folds nothing: every call keeps its own receipt.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// A prompt, failure or other protected receipt always ends a count.
    #[must_use]
    pub fn for_display(
        cells: &'a [Cell],
        open: impl IntoIterator<Item = std::ops::Range<usize>>,
        folding: impl Into<Folding>,
        tools: &ToolCellLines,
    ) -> Self {
        if !tools.summarizes() {
            return Self::with(cells, open, folding.into());
        }
        let rows = tools.summaries(cells.iter().map(|cell| match cell {
            Cell::Tool(tool) => tool_trace(tool),
            _ => ToolTrace::Protected,
        }));
        let mut plan = Self::none();
        for (cell, row) in cells.iter().zip(rows) {
            if let (Cell::Tool(tool), Some(summary)) = (cell, row) {
                plan.summaries.insert(tool.id, summary);
            }
        }
        plan
    }

    /// The finished runs among `cells`, and `open`, the ranges of `cells` that still wait, such
    /// as [`talaria_core::session::SessionState::waiting_runs`] gives.
    #[must_use]
    pub fn of(cells: &'a [Cell], open: impl IntoIterator<Item = std::ops::Range<usize>>) -> Self {
        Self::with(cells, open, true.into())
    }

    /// As [`Self::of`], with only the kinds of runs in `folding`.
    #[must_use]
    pub fn with(
        cells: &'a [Cell],
        open: impl IntoIterator<Item = std::ops::Range<usize>>,
        folding: Folding,
    ) -> Self {
        let mut plan = Self::default();
        let mut open: Vec<std::ops::Range<usize>> = open
            .into_iter()
            .filter(|range| range.start <= range.end && range.end <= cells.len())
            .collect();
        open.sort_by_key(|range| range.start);
        let mut from = 0;
        for range in open {
            if range.start < from {
                continue;
            }
            plan.add_finished(&cells[from..range.start], folding);
            if range.len() >= 2 && draws_as_one(&cells[range.start], folding) {
                plan.add(&cells[range.clone()], true);
            }
            from = range.end;
        }
        plan.add_finished(&cells[from..], folding);
        plan
    }

    fn add_finished(&mut self, cells: &'a [Cell], folding: Folding) {
        for run in finished_runs(cells, folding) {
            self.add(&cells[run], false);
        }
    }

    fn add(&mut self, run: &'a [Cell], open: bool) {
        let calls: Vec<&'a ToolCell> = run
            .iter()
            .filter_map(|cell| match cell {
                Cell::Tool(tool) => Some(tool),
                _ => None,
            })
            .collect();
        let Some((lead, rest)) = calls.split_first() else {
            return;
        };
        self.folded.extend(rest.iter().map(|tool| tool.id));
        self.leads.insert(lead.id, (calls, open));
    }

    /// Whether the plan folds no call.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.leads.is_empty() && self.summaries.is_empty()
    }

    /// The rows the plan gives a cell: the receipt on a run's first call, nothing on its other
    /// calls, or `None` for a cell the plan leaves to its own renderer.
    #[must_use]
    pub fn lines(
        &self,
        cell: &Cell,
        width: u16,
        tools: &ToolCellLines,
    ) -> Option<Vec<Line<'static>>> {
        let Cell::Tool(tool) = cell else {
            return None;
        };
        if let Some(&summary) = self.summaries.get(&tool.id) {
            return Some(tools.summary_lines(summary, width));
        }
        if let Some((calls, open)) = self.leads.get(&tool.id) {
            return Some(tools.run_lines(calls, width, *open));
        }
        self.folded.contains(&tool.id).then(Vec::new)
    }
}

/// A cell renderer that draws each run of calls in a [`FoldPlan`] as one receipt and
/// every other cell as `inner` does.
pub struct FoldedCells<'a> {
    inner: &'a dyn CellLines,
    tools: &'a ToolCellLines,
    plan: &'a FoldPlan<'a>,
}

impl<'a> FoldedCells<'a> {
    /// Fold `plan`'s runs with `tools`, and leave the rest to `inner`.
    #[must_use]
    pub fn new(inner: &'a dyn CellLines, tools: &'a ToolCellLines, plan: &'a FoldPlan<'a>) -> Self {
        Self { inner, tools, plan }
    }
}

impl CellLines for FoldedCells<'_> {
    fn lines(&self, cell: &Cell, width: u16) -> Vec<Line<'static>> {
        self.plan
            .lines(cell, width, self.tools)
            .unwrap_or_else(|| self.inner.lines(cell, width))
    }

    fn continuation_lines(&self, cell: &Cell, width: u16) -> Vec<Line<'static>> {
        self.plan
            .lines(cell, width, self.tools)
            .unwrap_or_else(|| self.inner.continuation_lines(cell, width))
    }
}
