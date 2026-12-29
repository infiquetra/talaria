//! The conversations of Claude Code and Codex in the picker: the list, the end of one, and the
//! question before a copy.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use talaria_core::directory::foreign::{
    Failure, ForeignPreview, ForeignRow, ForeignSource, ForeignState, Load, MOST_TURNS,
    PREVIEW_CHARS, Page, PreviewPage, Question, Turn, failure_text, question_lines,
};
use talaria_core::directory::rows::format_age;
use talaria_core::text::grouped;

use super::draw::{PickerTheme, columns, cut, detail_rows, draw_hints, draw_mark, pad_left};
use super::window::{Lines, Window};
use crate::chrome;
use crate::history::{sanitize, word_wrapped};
use crate::theme::surfaces::{ViewStyles, tokens as t};

/// The width of the count of turns.
const TURNS_WIDTH: usize = 7;
/// The width of the age.
const AGE_WIDTH: usize = 10;
/// The widest the folder grows.
const FOLDER_CAP: usize = 32;
/// A folder or a title in a question takes at most this many rows.
const QUESTION_ROWS: usize = 4;
/// Said once, above the text it is about.
const NO_TOOL_RESULTS: &str = "Only the words are here. Tool results are not part of an import.";
const READING_LIST: &str = "Reading the conversations. This can take a minute or two.";
const READING_LOG: &str = "Reading the conversation…";
const TOO_SMALL_TO_ASK: &str = "Make the window larger to read the whole question.";

/// Where one page is drawn.
struct Frame<'a> {
    area: Rect,
    theme: &'a PickerTheme,
    views: Option<&'a ViewStyles>,
}

impl Frame<'_> {
    /// One line with a margin.
    fn line(&self, buf: &mut Buffer, y: u16, text: &str, style: Style) {
        let width = usize::from(self.area.width);
        buf.set_stringn(
            self.area.x,
            y,
            format!(" {}", cut(text, width - 1)),
            width,
            style,
        );
    }

    fn header(&self, buf: &mut Buffer, text: &str) {
        let left = format!(" {}", cut(text, usize::from(self.area.width) - 1));
        let title = match self.views {
            Some(views) => chrome::header(views, &left, t::LIST_HEADER, self.theme.header),
            None => Line::styled(left, self.theme.header),
        };
        buf.set_line(self.area.x, self.area.y, &title, self.area.width);
    }

    fn hints(&self, buf: &mut Buffer, y: u16, text: &str) {
        let text = format!(" {}", cut(text, usize::from(self.area.width) - 1));
        let row = Rect::new(self.area.x, y, self.area.width, 1);
        draw_hints(&text, row, self.views, self.theme.footer, buf);
    }

    const fn notice_row(&self) -> u16 {
        self.area.bottom().saturating_sub(2)
    }

    const fn footer_row(&self) -> u16 {
        self.area.bottom().saturating_sub(1)
    }

    /// The rows between `top` and the notice.
    fn body(&self, top: u16) -> Rect {
        Rect::new(
            self.area.x,
            top,
            self.area.width,
            self.notice_row().saturating_sub(top),
        )
    }

    /// Lines of text with a margin, as many as fit.
    fn text(&self, buf: &mut Buffer, body: Rect, rows: &[(String, Style)]) {
        for (y, (row, style)) in (body.y..body.bottom()).zip(rows) {
            self.line(buf, y, row, *style);
        }
    }
}

/// Draw the source that is in front. The area is empty and large enough for a list.
pub(super) fn draw(
    foreign: &ForeignState,
    is_opening: bool,
    area: Rect,
    buf: &mut Buffer,
    now: f64,
    theme: &PickerTheme,
    views: Option<&ViewStyles>,
) {
    let frame = Frame { area, theme, views };
    let notice = foreign.notice().filter(|_| !is_opening).map(|notice| {
        let width = area.width.saturating_sub(2);
        detail_rows(notice, width, notice_rows(foreign, area))
    });
    // The rows of the notice, or of "Opening…".
    let taken = notice.as_ref().map_or(usize::from(is_opening), Vec::len) as u16;
    let mut footer = match foreign.page() {
        Page::List => draw_list(&frame, foreign, taken, buf, now),
        Page::Preview(page) => draw_preview(&frame, foreign.source(), page, buf, now),
        Page::Question(_) | Page::TooLarge(_) => draw_question(&frame, foreign.page(), buf),
        page => draw_step(&frame, page, buf),
    };
    if is_opening {
        frame.line(buf, frame.notice_row(), "Opening…", theme.notice);
        footer = "";
    } else if let Some(rows) = notice {
        let top = frame.notice_row() + 1 - rows.len() as u16;
        for (y, row) in (top..).zip(&rows) {
            buf.set_string(area.x, y, " ".repeat(usize::from(area.width)), theme.notice);
            frame.line(buf, y, row, theme.notice);
        }
    }
    frame.hints(buf, frame.footer_row(), footer);
}

/// How many rows a notice may take. It never covers a question.
fn notice_rows(foreign: &ForeignState, area: Rect) -> usize {
    if !foreign.asks() {
        return 3.min(usize::from(area.height) / 3).max(1);
    }
    let rows = question_rows(foreign.page(), area.width, &PickerTheme::new()).len();
    let room = usize::from(area.height.saturating_sub(3));
    (1 + room.saturating_sub(rows)).min(3)
}

/// Draw the list above the `taken` rows of a notice.
fn draw_list(
    frame: &Frame<'_>,
    foreign: &ForeignState,
    taken: u16,
    buf: &mut Buffer,
    now: f64,
) -> &'static str {
    let Frame { area, theme, .. } = *frame;
    let source = foreign.source();
    let list = foreign.list();
    let rows = list.rows();
    frame.header(
        buf,
        &format!(
            "Sessions · {} · copies go to profile {}",
            source.label(),
            foreign.profile()
        ),
    );
    let footer = match (area.width, rows.is_empty(), source) {
        (0..58, ..) => "Enter read · s source · Esc close",
        (_, true, ForeignSource::Claude) => "s Codex · Ctrl+R refresh · Esc close",
        (_, true, ForeignSource::Codex) => "s Hermes · Ctrl+R refresh · Esc close",
        (0..76, _, ForeignSource::Claude) => {
            "↑↓ move · Enter read · s Codex · Tab profile · Esc close"
        }
        (0..76, _, ForeignSource::Codex) => {
            "↑↓ move · Enter read · s Hermes · Tab profile · Esc close"
        }
        (.., ForeignSource::Claude) => {
            "↑↓ move · Enter read · s Codex · Tab profile · Ctrl+R refresh · Esc close"
        }
        (.., ForeignSource::Codex) => {
            "↑↓ move · Enter read · s Hermes · Tab profile · Ctrl+R refresh · Esc close"
        }
    };
    let mut y = area.y + 1;
    match list.load() {
        Load::Loading if rows.is_empty() => {
            frame.line(buf, y, READING_LIST, theme.notice);
            return footer;
        }
        Load::Failed(failure) if rows.is_empty() => {
            let text = failure_line(failure);
            let rows = detail_rows(&text, area.width - 2, 4);
            let rows: Vec<_> = rows.into_iter().map(|row| (row, theme.notice)).collect();
            frame.text(buf, frame.body(y), &rows);
            return footer;
        }
        _ => {}
    }
    frame.line(buf, y, &list.summary(source), theme.notice);
    y += 1;
    if let Some(unreadable) = list.unreadable() {
        frame.line(buf, y, &unreadable, theme.notice);
        y += 1;
    }
    let mut body = frame.body(y);
    body.height = body.height.saturating_sub(taken.saturating_sub(1));
    // The whole folder of the selected row, because the column shows its end only.
    let selected = list.selected();
    if let Some(row) = selected
        && body.height >= 5
    {
        body.height -= 1;
        let folder = row.folder.as_deref().unwrap_or("not named in the log");
        frame.line(buf, body.bottom(), &format!("Folder: {folder}"), theme.dim);
    }
    let widths = Columns::new(rows, area.width);
    if body.height >= 6 && !rows.is_empty() {
        buf.set_stringn(
            body.x,
            body.y,
            widths.header(),
            usize::from(body.width),
            theme.group,
        );
        body.y += 1;
        body.height -= 1;
    }
    let more = match list.load() {
        Load::Loading => Some("   Loading more…".to_owned()),
        Load::Failed(failure) => Some(format!("   {}", failure_line(failure))),
        _ if list.has_more() && rows.is_empty() => {
            Some("   None on this page. Press Enter to load more.".to_owned())
        }
        _ if list.has_more() => Some("   Press ↓ on the last row to load more.".to_owned()),
        _ => None,
    };
    let lines = Lines {
        are_sessions: &vec![true; rows.len()],
        cursor: Some(list.cursor()),
        has_tail: more.is_some() && list.cursor() + 1 >= rows.len(),
        has_more: list.has_more(),
    };
    let window = Window::new(&lines, body.height, taken == 0);
    if let Some((text, y)) = window.mark(body, frame.notice_row()) {
        let row = Rect::new(body.x, y, body.width, 1);
        draw_mark(&text, row, buf, theme, frame.views);
    }
    for index in 0..window.height {
        let y = body.y + u16::try_from(index).unwrap_or(0);
        let at = window.offset + index;
        if let Some(row) = rows.get(at) {
            let is_selected = at == list.cursor();
            let area = Rect::new(body.x, y, body.width, 1);
            let active = frame.views.filter(|views| views.active());
            if is_selected && active.is_none() {
                buf.set_style(area, theme.chosen);
            }
            buf.set_line(
                body.x,
                y,
                &widths.row(row, is_selected, now, theme),
                body.width,
            );
            if is_selected && let Some(views) = active {
                chrome::selected_row(buf, area, views, t::LIST_SELECTED);
            }
        } else if at == rows.len()
            && let Some(more) = &more
        {
            buf.set_stringn(
                body.x,
                y,
                cut(more, usize::from(body.width)),
                usize::from(body.width),
                theme.dim,
            );
        }
    }
    footer
}

/// One line about a request that failed, with the key that asks again.
fn failure_line(failure: &Failure) -> String {
    match failure {
        Failure::NotOffered => failure_text(failure),
        Failure::Refused(_) => format!("{} Ctrl+R asks again.", failure_text(failure)),
    }
}

/// The widths of the list.
struct Columns {
    title: usize,
    folder: usize,
}

impl Columns {
    fn new(rows: &[ForeignRow], width: u16) -> Self {
        let room = usize::from(width).saturating_sub(3 + 3 * 2 + 1 + TURNS_WIDTH + AGE_WIDTH);
        let widest = rows
            .iter()
            .map(|row| columns(&sanitize(folder_name(row))))
            .max()
            .unwrap_or(0);
        let folder = widest.clamp("Folder".len(), FOLDER_CAP).min(room / 3);
        Self {
            title: room.saturating_sub(folder),
            folder,
        }
    }

    fn header(&self) -> String {
        format!(
            "   {}  {}  {}  {}",
            cut("Conversation", self.title),
            cut("Folder", self.folder),
            pad_left("Turns", TURNS_WIDTH),
            pad_left("Changed", AGE_WIDTH)
        )
    }

    fn row(
        &self,
        row: &ForeignRow,
        is_selected: bool,
        now: f64,
        theme: &PickerTheme,
    ) -> Line<'static> {
        let title = if row.title.trim().is_empty() {
            "no title"
        } else {
            &row.title
        };
        let secondary = if is_selected { Style::new() } else { theme.dim };
        let mark = if is_selected { " \u{25b8} " } else { "   " };
        Line::from(vec![
            Span::styled(
                mark,
                if is_selected {
                    theme.marker
                } else {
                    Style::new()
                },
            ),
            Span::raw(cut(title, self.title)),
            Span::raw("  "),
            Span::styled(cut(folder_name(row), self.folder), secondary),
            Span::raw("  "),
            Span::styled(pad_left(&grouped(row.turns), TURNS_WIDTH), secondary),
            Span::raw("  "),
            Span::styled(
                pad_left(&format_age(row.changed_at, now), AGE_WIDTH),
                secondary,
            ),
        ])
        .style(if is_selected { theme.chosen } else { theme.row })
    }
}

fn folder_name(row: &ForeignRow) -> &str {
    row.folder
        .as_deref()
        .and_then(|path| path.rsplit(['/', '\\']).find(|part| !part.is_empty()))
        .unwrap_or("—")
}

/// The rows of a preview: how many turns are here, and the text below.
fn preview_top(area: Rect) -> u16 {
    area.y + 3
}

fn draw_preview(
    frame: &Frame<'_>,
    source: ForeignSource,
    page: &PreviewPage,
    buf: &mut Buffer,
    now: f64,
) -> &'static str {
    let Frame { area, theme, .. } = *frame;
    frame.header(buf, &format!("{} · {}", source.label(), page.row.title));
    let preview = match &page.result {
        None => {
            frame.line(buf, area.y + 1, READING_LOG, theme.notice);
            return "Esc back";
        }
        Some(Err(failure)) => {
            let text = format!("{} Enter asks again.", failure_text(failure));
            let rows = detail_rows(&text, area.width - 2, 4);
            let rows: Vec<_> = rows.into_iter().map(|row| (row, theme.notice)).collect();
            frame.text(buf, frame.body(area.y + 1), &rows);
            return "Enter again · Esc back";
        }
        Some(Ok(preview)) => preview,
    };
    let shown = preview.shown.len() as u64;
    let count = if shown < preview.total {
        format!("Preview: last {shown} of {} turns", grouped(preview.total))
    } else {
        format!("Preview: all {shown} turns")
    };
    let folder = page
        .row
        .folder
        .as_deref()
        .map(|folder| format!(" · {folder}"))
        .unwrap_or_default();
    let age = format_age(page.row.changed_at, now);
    frame.line(
        buf,
        area.y + 1,
        &format!("{count} · {age}{folder}"),
        theme.notice,
    );
    frame.line(buf, area.y + 2, NO_TOOL_RESULTS, theme.dim);
    let body = frame.body(preview_top(area));
    let height = usize::from(body.height);
    let rows = last_rows(source, preview, area.width, page.scroll + height, theme);
    let start = rows.len().saturating_sub(page.scroll + height);
    let end = (start + height).min(rows.len());
    frame.text(buf, body, &rows[start..end]);
    if preview.total > MOST_TURNS {
        "Enter use the last turns · ↑↓ scroll · Esc back"
    } else if area.width >= 50 {
        "Enter continue in Hermes · ↑↓ scroll · Esc back"
    } else {
        "Enter continue · Esc back"
    }
}

/// At least the last `count` rows of a preview, or all of them.
fn last_rows(
    source: ForeignSource,
    preview: &ForeignPreview,
    width: u16,
    count: usize,
    theme: &PickerTheme,
) -> Vec<(String, Style)> {
    let mut turns = Vec::new();
    let mut rows = 0;
    for turn in preview.shown.iter().rev() {
        if rows >= count {
            break;
        }
        let block = turn_rows(source, turn, width, theme);
        rows += block.len();
        turns.push(block);
    }
    turns.into_iter().rev().flatten().collect()
}

fn turn_rows(
    source: ForeignSource,
    turn: &Turn,
    width: u16,
    theme: &PickerTheme,
) -> Vec<(String, Style)> {
    let who = if turn.is_person {
        "You"
    } else {
        source.label()
    };
    let mut rows = vec![(who.to_owned(), theme.group)];
    rows.extend(
        word_wrapped(turn.text.trim_end(), width.saturating_sub(4))
            .into_iter()
            .map(|row| (format!("  {row}"), theme.row)),
    );
    if turn.text.chars().count() >= PREVIEW_CHARS {
        let text = format!(
            "  This turn can go on: a preview shows {} characters of each.",
            grouped(PREVIEW_CHARS)
        );
        rows.push((text, theme.dim));
    }
    rows.push((String::new(), theme.row));
    rows
}

/// How far a preview can be scrolled up in this area, at most `wanted` rows. None when no text
/// of a conversation is in front.
pub(super) fn scroll_limit(foreign: &ForeignState, area: Rect, wanted: usize) -> Option<usize> {
    let Page::Preview(page) = foreign.page() else {
        return None;
    };
    let Some(Ok(preview)) = &page.result else {
        return None;
    };
    let height = usize::from(page_height(area));
    let count = wanted.saturating_add(height);
    let theme = PickerTheme::new();
    let rows = last_rows(foreign.source(), preview, area.width, count, &theme).len();
    Some(wanted.min(rows.saturating_sub(height)))
}

/// The rows of text that a preview shows at once.
pub(super) fn page_height(area: Rect) -> u16 {
    area.bottom()
        .saturating_sub(2)
        .saturating_sub(preview_top(area))
}

/// The rows of a question, the heading first.
fn question_rows(page: &Page, width: u16, theme: &PickerTheme) -> Vec<(String, Style)> {
    let mut rows = Vec::new();
    for (index, line) in question_lines(page).iter().enumerate() {
        let style = if index == 0 { theme.group } else { theme.row };
        let maximum = if line.contains('/') || line.contains('"') {
            // A title or a folder can be long. The sentences of Talaria are shown whole.
            QUESTION_ROWS.max(columns(line).div_ceil(usize::from(width).max(1)).min(5))
        } else {
            usize::MAX
        };
        for row in detail_rows(line, width.saturating_sub(2), maximum) {
            rows.push((row, style));
        }
        if index == 0 {
            rows.push((String::new(), theme.row));
        }
    }
    rows
}

/// Whether the whole question is on the screen. A yes counts only then.
pub(super) fn is_question_whole(foreign: &ForeignState, area: Rect) -> bool {
    let rows = question_rows(foreign.page(), area.width, &PickerTheme::new());
    let room = area.bottom().saturating_sub(2).saturating_sub(area.y + 1);
    rows.len() <= usize::from(room)
}

fn draw_question(frame: &Frame<'_>, page: &Page, buf: &mut Buffer) -> &'static str {
    let (Page::Question(question) | Page::TooLarge(question)) = page else {
        return "Esc back";
    };
    frame.header(
        buf,
        &format!("Sessions · {}", question.order.source.label()),
    );
    let rows = question_rows(page, frame.area.width, frame.theme);
    let body = frame.body(frame.area.y + 1);
    let is_whole = rows.len() <= usize::from(body.height);
    frame.text(buf, body, &rows);
    if !is_whole {
        frame.line(
            buf,
            frame.notice_row(),
            TOO_SMALL_TO_ASK,
            frame.theme.notice,
        );
        return "Esc back";
    }
    let has_copy = matches!(page, Page::Question(question) if !question.copies.is_empty());
    match page {
        Page::TooLarge(_) => "Enter or y start · Esc or n back",
        _ if has_copy && frame.area.width >= 58 => {
            "Enter or y copy again · o open the copy · Esc or n back"
        }
        _ if has_copy => "y copy · o open · n back",
        _ => "Enter or y continue · Esc or n back",
    }
}

/// A page that waits for Hermes, or for a decision after its answer.
fn draw_step(frame: &Frame<'_>, page: &Page, buf: &mut Buffer) -> &'static str {
    let theme = frame.theme;
    let title = |question: &Question| {
        format!(
            "{} · {}",
            question.order.source.label(),
            question.order.title
        )
    };
    let (header, text, footer) = match page {
        Page::Finding(question) => (
            title(question),
            "Looking up what Hermes already has of this conversation…".to_owned(),
            "Esc back",
        ),
        Page::Copying(question) => (
            title(question),
            format!(
                "Copying {} turns into a new Hermes session…",
                grouped(question.order.turns)
            ),
            "Esc stop",
        ),
        Page::Leaving(question) => (
            title(question),
            "Stopping. If the copy was already asked for, it is finished first.".to_owned(),
            "Esc close",
        ),
        Page::Unknown(question, text) => (
            title(question),
            format!(
                "{text} Press Enter to ask for the same copy again. That never makes a second one."
            ),
            "Enter ask again · Esc back",
        ),
        Page::Made(done) => (
            format!("{} · {}", done.source.label(), done.title),
            format!("The copy \"{}\" is there.", done.title),
            "Enter open · Esc back",
        ),
        Page::Starting(question) => (title(question), "Opening a new session…".to_owned(), ""),
        Page::List | Page::Preview(_) | Page::Question(_) | Page::TooLarge(_) => {
            return "Esc close";
        }
    };
    frame.header(buf, &header);
    let rows: Vec<_> = detail_rows(&text, frame.area.width - 2, 6)
        .into_iter()
        .map(|row| (row, theme.notice))
        .collect();
    frame.text(buf, frame.body(frame.area.y + 2), &rows);
    footer
}
