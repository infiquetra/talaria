//! Diff rows for a tool cell, the review and the rewind overlay. Issue 221.
//!
//! A removed row and the added row that replaced it have their changed words drawn in the word
//! styles. Only [`diff_lines_tinted`], for a surface that owns the whole screen, gives added
//! and removed rows a background; [`diff_lines`] never sets one, so a diff written into
//! scrollback keeps the terminal's background.

use std::ops::Range;

use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use talaria_core::diff::{DiffHunk, DiffModel, DiffRow, RowKind, changed_words};

use crate::history::sanitize;
use crate::tool_cell::{ToolTheme, WrapRows, cut_force, cut_to, plain_line, spaces};

/// How to draw one diff.
pub struct DiffRenderOptions {
    /// Columns available for the whole row, including the indent.
    pub width: u16,
    /// Spaces before the line number.
    pub indent: u16,
    /// Most diff rows to draw. Absent means every row.
    pub max_rows: Option<usize>,
    /// Colours and weight.
    pub theme: ToolTheme,
    /// When false, colour is removed and bold and dim stay.
    pub color: bool,
}

/// Backgrounds for the added and removed rows of a diff on a surface that owns the screen.
/// An absent colour leaves those rows without a background.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffTints {
    /// Behind every added row.
    pub added: Option<Color>,
    /// Behind every removed row.
    pub removed: Option<Color>,
}

/// Draw the diff with no background on any row. The second value is how many diff rows were
/// not drawn.
///
/// Model notes are not drawn here; the caller places them after any more-lines row.
#[must_use]
pub fn diff_lines(model: &DiffModel, options: &DiffRenderOptions) -> (Vec<Line<'static>>, usize) {
    // Every row is written out, so every row is on show.
    diff_lines_tinted(model, options, DiffTints::default(), 0..usize::MAX)
}

/// Draw the diff for a surface that owns the whole screen: as [`diff_lines`], and each added or
/// removed row carries its tint across the full width. Never use this for scrollback.
///
/// `visible` is the range of the returned rows that will reach the screen. Changed words are
/// compared only for diff rows that reach into it, so a long diff costs what its window costs;
/// rows outside it are laid out the same, without marks. With colour off there are no tints.
#[must_use]
pub fn diff_lines_tinted(
    model: &DiffModel,
    options: &DiffRenderOptions,
    tints: DiffTints,
    visible: Range<usize>,
) -> (Vec<Line<'static>>, usize) {
    let (lines, more, _) = draw(model, options, tints, &visible);
    (lines, more)
}

/// Count whole source rows above a review viewport using the final gutter
/// width and wrapping pass. A partially visible row is still in the viewport.
pub(crate) fn source_rows_above(
    model: &DiffModel,
    options: &DiffRenderOptions,
    scroll: usize,
) -> usize {
    draw(model, options, DiffTints::default(), &(scroll..scroll)).2
}

/// The columns that the line numbers of these hunks need.
pub(crate) fn number_columns(hunks: &[DiffHunk]) -> usize {
    let rows = hunks.iter().flat_map(|hunk| &hunk.rows);
    digits(rows.filter_map(number_of).max().unwrap_or(0))
}

/// One row of one hunk, however many lines it takes, at most `max_rows` and one. With `marks`
/// the changed words are compared with the other row of the pair.
pub(crate) fn hunk_row(
    hunk: &DiffHunk,
    index: usize,
    number_width: usize,
    options: &DiffRenderOptions,
    tints: DiffTints,
    marks: bool,
) -> Vec<Line<'static>> {
    let Some(row) = hunk.rows.get(index) else {
        return Vec::new();
    };
    let mut frame = Frame {
        width: usize::from(options.width.max(1)),
        indent: usize::from(options.indent),
        number_width,
        narrow: false,
        theme: &options.theme,
        tints: if options.color {
            tints
        } else {
            DiffTints::default()
        },
    };
    frame.narrow = frame.width <= frame.prefix_columns();
    let marks = if marks {
        WordMarks::new(hunk).of(hunk, index)
    } else {
        Vec::new()
    };
    let (mut lines, _) = row_lines(row, &marks, &frame, options.max_rows.map(|max| max + 1));
    for line in &mut lines {
        finish_line(line, options);
    }
    lines
}

/// Take the colour out, or draw the tint to the last column.
fn finish_line(line: &mut Line<'static>, options: &DiffRenderOptions) {
    if !options.color {
        plain_line(line);
    } else if line.style.bg.is_some() {
        // The tint reaches the last column, past the end of the text.
        let pad = usize::from(options.width.max(1)).saturating_sub(line.width());
        line.spans.push(Span::raw(spaces(pad)));
    }
}

fn draw(
    model: &DiffModel,
    options: &DiffRenderOptions,
    tints: DiffTints,
    visible: &Range<usize>,
) -> (Vec<Line<'static>>, usize, usize) {
    let tints = if options.color {
        tints
    } else {
        DiffTints::default()
    };
    let total: usize = model
        .files
        .iter()
        .flat_map(|file| file.hunks.iter())
        .map(|hunk| hunk.rows.len())
        .sum();
    let widest = digits(max_number(model));
    let mut laid = layout(model, options, tints, visible, widest);
    if laid.shown < total {
        let narrower = digits(laid.max_number);
        if narrower < widest {
            laid = layout(model, options, tints, visible, narrower);
        }
    }
    let mut lines = laid.lines;
    for line in &mut lines {
        finish_line(line, options);
    }
    (lines, total - laid.shown, laid.above)
}

/// Rows built for one pass, and what they showed.
struct Laid {
    lines: Vec<Line<'static>>,
    shown: usize,
    above: usize,
    max_number: u32,
}

/// Layout constants shared by every row of one pass.
struct Frame<'a> {
    width: usize,
    indent: usize,
    number_width: usize,
    /// The prefix is `indent + number_width + 3` columns; narrow means no room is left for text.
    narrow: bool,
    theme: &'a ToolTheme,
    tints: DiffTints,
}

impl Frame<'_> {
    fn prefix_columns(&self) -> usize {
        self.indent + self.number_width + 3
    }

    /// Columns for the text of a wrapped row.
    fn text_columns(&self) -> usize {
        if self.narrow {
            self.width.saturating_sub(1)
        } else {
            self.width - self.prefix_columns()
        }
    }
}

fn digits(number: u32) -> usize {
    number.max(1).to_string().len()
}

/// The numbers a row shows: new for added and context rows, old for removed rows.
fn number_of(row: &DiffRow) -> Option<u32> {
    match row.kind {
        RowKind::Added | RowKind::Context => row.new_no,
        RowKind::Removed => row.old_no,
        RowKind::Note => None,
    }
}

/// The largest line number over every row.
fn max_number(model: &DiffModel) -> u32 {
    model
        .files
        .iter()
        .flat_map(|file| file.hunks.iter())
        .flat_map(|hunk| hunk.rows.iter())
        .filter_map(number_of)
        .max()
        .unwrap_or(0)
}

/// The changed words of a hunk's rows, worked out as each row is drawn so that rows past the
/// end of what is drawn cost nothing.
struct WordMarks {
    /// For each row, the row it is paired with.
    pairs: Vec<Option<usize>>,
    /// Marks for an added row, found when its removed row was drawn.
    added: Vec<Option<Vec<Range<usize>>>>,
}

impl WordMarks {
    fn new(hunk: &DiffHunk) -> Self {
        Self {
            pairs: hunk.pairs(),
            added: vec![None; hunk.rows.len()],
        }
    }

    /// The byte ranges to mark in the sanitized text of row `index`.
    fn of(&mut self, hunk: &DiffHunk, index: usize) -> Vec<Range<usize>> {
        if let Some(marks) = self.added.get_mut(index).and_then(Option::take) {
            return marks;
        }
        let pair = self.pairs.get(index).copied().flatten();
        let Some((pair, row, other)) =
            pair.and_then(|pair| Some((pair, hunk.rows.get(index)?, hunk.rows.get(pair)?)))
        else {
            return Vec::new();
        };
        // The removed row comes first. When it was not on show its added row was not compared
        // either, so the pair is compared from whichever of the two is asked for.
        let (removed, added) = if pair > index {
            (row, other)
        } else {
            (other, row)
        };
        // The ranges are for the text as it is drawn, so the words are compared after
        // sanitizing.
        let Some(change) = changed_words(&sanitize(&removed.text), &sanitize(&added.text)) else {
            return Vec::new();
        };
        if pair < index {
            return change.added;
        }
        if let Some(slot) = self.added.get_mut(pair) {
            *slot = Some(change.added);
        }
        change.removed
    }
}

fn layout(
    model: &DiffModel,
    options: &DiffRenderOptions,
    tints: DiffTints,
    visible: &Range<usize>,
    number_width: usize,
) -> Laid {
    let width = usize::from(options.width.max(1));
    let indent = usize::from(options.indent);
    let mut frame = Frame {
        width,
        indent,
        number_width,
        narrow: false,
        theme: &options.theme,
        tints,
    };
    frame.narrow = width <= frame.prefix_columns();
    let many = model.files.len() > 1;
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut pending: Vec<Line<'static>> = Vec::new();
    let mut shown = 0usize;
    let mut above = 0;
    let mut max_shown = 0u32;
    let mut stopped = false;
    'files: for (file_index, file) in model.files.iter().enumerate() {
        if many {
            let path = sanitize(file.display_path().unwrap_or(""));
            pending.push(fixed_row(
                &format!("{}{path}", spaces(indent)),
                options.theme.diff_file,
                width,
            ));
        }
        for (hunk_index, hunk) in file.hunks.iter().enumerate() {
            if file_index > 0 || hunk_index > 0 {
                let header = sanitize(&hunk.header);
                let text = format!("{}{}   {header}", spaces(indent), spaces(number_width));
                pending.push(fixed_row(&text, options.theme.diff_hunk, width));
            }
            let mut words = WordMarks::new(hunk);
            for (row_index, row) in hunk.rows.iter().enumerate() {
                let budget = options.max_rows.map(|max| max.saturating_sub(lines.len()));
                let room = budget.map(|budget| budget.saturating_sub(pending.len()));
                let limit = room.map(|room| room + 1);
                // Words are compared only for a row that reaches the screen. A row that starts
                // above the window is laid out first to learn whether it reaches into it; marks
                // never change how a row wraps.
                let first = lines.len() + pending.len();
                let mut marks = Vec::new();
                if visible.contains(&first) {
                    marks = words.of(hunk, row_index);
                }
                let (mut rows, mut complete) = row_lines(row, &marks, &frame, limit);
                if first < visible.start && first + rows.len() > visible.start {
                    marks = words.of(hunk, row_index);
                    if !marks.is_empty() {
                        (rows, complete) = row_lines(row, &marks, &frame, limit);
                    }
                }
                let fits = complete && room.is_none_or(|room| rows.len() <= room);
                if fits {
                    lines.append(&mut pending);
                    lines.extend(rows);
                    shown += 1;
                    if lines.len() <= visible.start {
                        above = shown;
                    }
                    if let Some(number) = number_of(row) {
                        max_shown = max_shown.max(number);
                    }
                    continue;
                }
                if shown == 0 {
                    show_first_row_cut(
                        row,
                        &marks,
                        &frame,
                        options.max_rows,
                        &mut pending,
                        &mut lines,
                    );
                    shown += usize::from(!lines.is_empty());
                    if let Some(number) = number_of(row) {
                        max_shown = max_shown.max(number);
                    }
                }
                stopped = true;
                break 'files;
            }
        }
    }
    if !stopped
        && options
            .max_rows
            .is_none_or(|max| lines.len() + pending.len() <= max)
    {
        lines.append(&mut pending);
    }
    Laid {
        lines,
        shown,
        above,
        max_number: max_shown,
    }
}

/// The very first diff row is longer than the whole allowance: show its first rows, the last
/// ending in `…`. It counts as shown. Headers before it stay only when they leave room.
fn show_first_row_cut(
    row: &DiffRow,
    marks: &[Range<usize>],
    frame: &Frame<'_>,
    max_rows: Option<usize>,
    pending: &mut Vec<Line<'static>>,
    lines: &mut Vec<Line<'static>>,
) {
    let Some(max) = max_rows else { return };
    if max <= pending.len() {
        return;
    }
    let room = max - pending.len();
    let (mut rows, complete) = row_lines(row, marks, frame, Some(room));
    if !complete {
        cut_last_text(&mut rows, frame);
    }
    lines.append(pending);
    lines.extend(rows);
}

/// End the last row's text with `…` within the columns its text may take.
fn cut_last_text(rows: &mut [Line<'static>], frame: &Frame<'_>) {
    let Some(last) = rows.last_mut() else { return };
    if last.spans.len() < 2 {
        return;
    }
    let used = last.width();
    let lead = if frame.narrow {
        1
    } else {
        frame.prefix_columns()
    };
    if let Some(span) = last.spans.last_mut() {
        // Marked words split the text into several spans; only the last one is cut.
        let before = used.saturating_sub(lead + span.width());
        let columns = frame.text_columns().saturating_sub(before);
        span.content = cut_force(&span.content, columns).into();
    }
}

/// A row that is cut to the width and never wrapped.
fn fixed_row(text: &str, style: Style, width: usize) -> Line<'static> {
    Line::from(Span::styled(cut_to(text, width), style))
}

/// The spans of one wrapped piece: `text[range]`, with the marked words in `word`.
fn text_spans(
    text: &str,
    piece: &str,
    range: Range<usize>,
    marks: &[Range<usize>],
    style: Style,
    word: Style,
    spans: &mut Vec<Span<'static>>,
) {
    let marked = |mark: &&Range<usize>| mark.start < range.end && mark.end > range.start;
    if text.get(range.clone()) != Some(piece) {
        // A stand-in for a cluster too wide for the row.
        let style = if marks.iter().any(|mark| marked(&mark)) {
            word
        } else {
            style
        };
        spans.push(Span::styled(piece.to_owned(), style));
        return;
    }
    let first = spans.len();
    let mut at = range.start;
    for mark in marks.iter().filter(marked) {
        let (start, end) = (mark.start.max(range.start), mark.end.min(range.end));
        // A mark and a row both end between characters, so these cuts are whole characters.
        let (Some(plain), Some(changed)) = (text.get(at..start), text.get(start..end)) else {
            continue;
        };
        if !plain.is_empty() {
            spans.push(Span::styled(plain.to_owned(), style));
        }
        spans.push(Span::styled(changed.to_owned(), word));
        at = end;
    }
    let rest = text.get(at..range.end).unwrap_or_default();
    if !rest.is_empty() || spans.len() == first {
        spans.push(Span::styled(rest.to_owned(), style));
    }
}

/// The rows of one diff row, at most `limit` of them when a limit is given. The second value
/// is true when every row of the text was built. `marks` are the changed words of the row's
/// sanitized text.
fn row_lines(
    row: &DiffRow,
    marks: &[Range<usize>],
    frame: &Frame<'_>,
    limit: Option<usize>,
) -> (Vec<Line<'static>>, bool) {
    let theme = frame.theme;
    let (style, word, sign, tint) = match row.kind {
        RowKind::Added => (
            theme.diff_added,
            theme.diff_added_word,
            '+',
            frame.tints.added,
        ),
        RowKind::Removed => (
            theme.diff_removed,
            theme.diff_removed_word,
            '-',
            frame.tints.removed,
        ),
        RowKind::Context => (theme.diff_context, theme.diff_context, ' ', None),
        RowKind::Note => (theme.diff_note, theme.diff_note, ' ', None),
    };
    // The caller fills the rest of a tinted row once its text is final.
    let tinted = |spans: Vec<Span<'static>>| {
        let line = Line::from(spans);
        match tint {
            Some(tint) => line.style(Style::new().bg(tint)),
            None => line,
        }
    };
    let text = sanitize(&row.text);
    let mut out: Vec<Line<'static>> = Vec::new();
    if frame.narrow && frame.width < 2 {
        out.push(tinted(vec![Span::styled(sign.to_string(), style)]));
        return (out, true);
    }
    let blank = spaces(frame.prefix_columns());
    let mut wrap = WrapRows::new(&text, frame.text_columns());
    while limit.is_none_or(|limit| out.len() < limit) {
        let start = text.len() - wrap.rest_len();
        let Some(piece) = wrap.next() else { break };
        let range = start..text.len() - wrap.rest_len();
        let mut spans = Vec::with_capacity(5);
        if frame.narrow {
            let lead = if out.is_empty() { sign } else { ' ' };
            spans.push(Span::styled(lead.to_string(), style));
        } else if out.is_empty() && row.kind != RowKind::Note {
            let number = number_of(row).map_or_else(
                || spaces(frame.number_width),
                |number| format!("{number:>width$}", width = frame.number_width),
            );
            spans.push(Span::raw(spaces(frame.indent)));
            spans.push(Span::styled(number, theme.line_number));
            spans.push(Span::styled(format!(" {sign} "), style));
        } else {
            spans.push(Span::raw(blank.clone()));
        }
        text_spans(&text, &piece, range, marks, style, word, &mut spans);
        out.push(tinted(spans));
    }
    (out, !wrap.has_more())
}
