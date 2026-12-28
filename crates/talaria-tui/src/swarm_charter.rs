//! The charter of a swarm on the screen: its rows, the page of a role, and the list of the drafts.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Clear, Widget},
};
use talaria_app::hivecode_plan::LimitField;
use talaria_app::swarm_charter::{Control, Drafts, Editor, List, Page, Spot, State};
use talaria_core::text::{grouped, sanitize};
use talaria_workflow::swarm::charter::rows::Setting;

use crate::{
    checklist::cut_to_width,
    composer::wrap::display_width,
    history::word_wrapped,
    hivecode_plan::{body, draw_frame, draw_text, draw_typed_route, fit, fits, put, put_hints},
    picker_frame::{FrameLabels, draw_picker_frame_with_labels_and_theme},
    session_limit,
    theme::surfaces::{ViewStyles, tokens},
    workflow_view::{WorkflowTheme, workflow_block},
};

/// From this width on, what is selected is explained beside the rows.
const WIDE: u16 = 110;
const RIGHT: u16 = 47;
/// A smaller screen has no boxes inside its frame.
const BOXED: (u16, u16) = (50, 16);
/// The most rows of what went wrong or is asked.
const MESSAGE: usize = 3;
/// The rows of a goal that has no room for all of it.
const SHORT_GOAL: usize = 3;
/// What gives way in the approval, one after the other: rows of a long goal, the empty rows, and
/// the criteria, which are only counted then.
const APPROVAL: [(usize, bool, bool); 7] = [
    (usize::MAX, true, true),
    (SHORT_GOAL, true, true),
    (SHORT_GOAL, false, true),
    (SHORT_GOAL, true, false),
    (2, true, false),
    (2, false, false),
    (1, false, false),
];
/// Instead of what Enter does, while a part of the approval is below the screen.
const READ_ON: &str = "Enter starts it once you have read to the end.";
/// Said of an Enter that came before the approval takes one.
const TOO_SOON: [&str; 2] = [
    "That Enter came too soon. Wait a second, then press it once.",
    "Too soon. Wait a second.",
];
const APPROVE_KEYS: [&str; 2] = [
    "Enter Approve and start · S Yes for this session · Esc Back",
    "Enter Approve · S Session · Esc Back",
];
/// There is no other row that says what it costs.
const SMALL_KEYS: [&str; 3] = [
    "Enter Start, costs tokens · S Yes for this session · Esc Back",
    "Enter Start, costs tokens · S Session · Esc Back",
    "Enter Start, costs tokens · Esc",
];
/// The mark of the selection, the longest label and a gap.
const LABEL: usize = 16;
/// Where a text without a label starts.
const PROSE: usize = 2;

/// Draw the page and say where the text cursor is.
pub fn draw(page: &Page, area: Rect, buf: &mut Buffer, styles: &ViewStyles) -> Option<(u16, u16)> {
    draw_page(page, false, area, buf, styles)
}

/// [`draw`] for an approval that did not take the last Enter, and says so.
pub fn draw_too_soon(
    page: &Page,
    area: Rect,
    buf: &mut Buffer,
    styles: &ViewStyles,
) -> Option<(u16, u16)> {
    draw_page(page, true, area, buf, styles)
}

fn draw_page(
    page: &Page,
    is_too_soon: bool,
    area: Rect,
    buf: &mut Buffer,
    styles: &ViewStyles,
) -> Option<(u16, u16)> {
    let theme = styles.workflow_theme();
    let cursor = match page {
        _ if !fits(area) => {
            put(area, 0, "Resize to set up the swarm", theme.warning, buf);
            None
        }
        Page::Drafts(drafts) => {
            draw_drafts(drafts, area, buf, &theme, styles);
            None
        }
        Page::Draft(editor) => match editor.control() {
            Some(Control::Model(picker)) if editor.has_models() => {
                let scopes = picker.scopes();
                let labels = FrameLabels {
                    scope: scopes[picker.scope()],
                    scopes: &scopes,
                    count: picker.note(),
                };
                let view = picker.view();
                draw_picker_frame_with_labels_and_theme(&view, labels, area, buf, styles);
                return None;
            }
            _ => {
                let is_boxed = area.width >= BOXED.0 && area.height >= BOXED.1;
                let screen = Screen {
                    editor,
                    is_boxed,
                    is_too_soon,
                    theme: &theme,
                    styles,
                };
                screen.draw(area, buf)
            }
        },
    };
    styles.finish(area, buf, tokens::LIST_BACKGROUND, true);
    cursor
}

/// How many rows of an open approval are below the screen. Nobody approves those. `None` if nothing
/// is there that an Enter could pay for, or no room for it.
pub fn rows_below(page: &Page, area: Rect) -> Option<usize> {
    let Page::Draft(editor) = page else {
        return None;
    };
    // The price is the first that it says.
    if let Some(Control::Ask) = editor.control() {
        return fits(area).then_some(0);
    }
    let (_, away) = editor.approval(false).filter(|_| fits(area))?;
    // All of it was on the screen before this was asked.
    if editor.limit().is_some() {
        return Some(0);
    }
    let styles = ViewStyles::default();
    let screen = Screen {
        editor,
        is_boxed: false,
        is_too_soon: false,
        theme: &styles.workflow_theme(),
        styles: &styles,
    };
    Some(screen.approval(away, area).below)
}

struct Approval {
    room: Rect,
    /// Whether it is in a box with another one beside it.
    has_box: bool,
    lines: Vec<Line<'static>>,
    below: usize,
}

struct Screen<'a> {
    editor: &'a Editor,
    is_boxed: bool,
    is_too_soon: bool,
    theme: &'a WorkflowTheme,
    styles: &'a ViewStyles,
}

impl Screen<'_> {
    fn draw(&self, area: Rect, buf: &mut Buffer) -> Option<(u16, u16)> {
        let Self {
            editor,
            is_boxed,
            theme,
            styles,
            ..
        } = *self;
        let title = match (editor.state(), editor.name()) {
            (State::New, _) | (_, "") => "Swarm charter".to_owned(),
            (_, name) => format!("Swarm charter · {name}"),
        };
        draw_frame(&title, area, buf, styles);
        let whole = Block::bordered().inner(area);
        let inner = body(whole);
        if let Some(limit) = editor.limit() {
            return self.draw_limit(limit, inner, buf);
        }
        if let Some((list, away)) = editor.approval(false) {
            self.draw_approval(&list, away, area, buf);
            return None;
        }
        self.draw_state(inner, buf);

        let hint_rows = if is_boxed { 2 } else { 1 };
        let keys = hints(editor, inner.width, hint_rows);
        for (row, keys) in (inner.height - hint_rows..).zip(&keys) {
            put_hints(inner, row, keys, theme, styles, buf);
        }
        let is_wide = is_boxed && area.width >= WIDE;
        let (message, is_warning) = match self.is_too_soon {
            true => (fit(&TOO_SOON, inner.width).into(), true),
            false => editor.message(),
        };
        let (mut said, style) = match is_warning {
            // It stands beside the command.
            true if is_wide && editor.warning() == Some(&message) => (vec![], theme.muted),
            true => (word_wrapped(&message, inner.width), theme.warning),
            false if is_wide => (vec![], theme.muted),
            false => (vec![message], theme.muted),
        };
        if said.len() > MESSAGE {
            said.truncate(MESSAGE);
            said[MESSAGE - 1] += " …";
        }
        let message_rows = said.len().max(1) as u16;
        for (row, text) in (inner.height - hint_rows - message_rows..).zip(&said) {
            put(inner, row, text, style, buf);
        }

        let panel = Rect {
            y: whole.y + 1,
            height: whole.height - hint_rows - message_rows - 1,
            ..if is_boxed { whole } else { inner }
        };
        let page = editor.page();
        if !is_wide {
            let list = page.unwrap_or_else(|| editor.charter());
            return self.draw_front(&list, panel, buf);
        }
        let left = Rect {
            width: panel.width - RIGHT - 1,
            ..panel
        };
        let right = Rect {
            x: left.right() + 1,
            width: RIGHT,
            ..panel
        };
        match page {
            Some(page) => {
                self.draw_list(&editor.charter(), None, left, buf);
                self.draw_front(&page, right, buf)
            }
            None => {
                self.draw_list(&editor.inspector(), None, right, buf);
                self.draw_front(&editor.charter(), left, buf)
            }
        }
    }

    /// How the file stands, and whether the swarm could start.
    fn draw_state(&self, area: Rect, buf: &mut Buffer) {
        let theme = self.theme;
        let (left, style) = match self.editor.state() {
            State::New => ("○ Draft · nothing written yet".into(), theme.normal),
            State::Saving => ("○ Draft · saving".into(), theme.normal),
            State::Saved(revision) => {
                let revision = revision.get(..8).unwrap_or(revision);
                (format!("○ Draft · saved, {revision}"), theme.normal)
            }
            State::NotSaved => (
                "▲ Not saved · the last change is only here".to_owned(),
                theme.warning,
            ),
        };
        let left = match self.editor.news() {
            Some(news) if self.editor.state() != State::NotSaved => news.into(),
            _ => left,
        };
        let needs = match self.editor.problems() {
            _ if self.editor.state() == State::New => (String::new(), theme.muted),
            0 if self.editor.is_refused() => ("● not started".into(), theme.warning),
            0 if self.editor.has_run() => ("started · ready to start again".into(), theme.normal),
            0 => ("ready to start".into(), theme.normal),
            1 => ("● 1 row needs you".into(), theme.warning),
            many => (format!("● {many} rows need you"), theme.warning),
        };
        put_ends(area, 0, (&left, style), (&needs.0, needs.1), buf);
    }

    /// The rows of the approval in view. What happens then stands beside them if that leaves room
    /// for all of them, the criteria too.
    fn approval(&self, away: usize, area: Rect) -> Approval {
        let inner = body(Block::bordered().inner(area));
        // The question is above them. The keys are below, and what Enter does if there is room.
        let below = if area.height >= BOXED.1 { 2 } else { 1 };
        let room = Rect {
            y: inner.y + 1,
            height: inner.height.saturating_sub(1 + below),
            ..inner
        };
        let beside = Rect {
            y: room.y + 1,
            width: room.width.saturating_sub(RIGHT + 1),
            height: room.height.saturating_sub(2),
            ..room
        };
        let has_box = area.width >= WIDE;
        let (lines, is_whole) = self.approval_rows(beside);
        if has_box && is_whole {
            return Approval {
                room: beside,
                has_box,
                lines,
                below: 0,
            };
        }
        let (lines, _) = self.approval_rows(room);
        let height = usize::from(room.height);
        let above = away.min(lines.len().saturating_sub(height));
        Approval {
            room,
            has_box: false,
            below: lines.len().saturating_sub(above + height),
            lines: lines.into_iter().skip(above).take(height).collect(),
        }
    }

    /// With whether there is room for the criteria.
    fn approval_rows(&self, room: Rect) -> (Vec<Line<'static>>, bool) {
        let mut lines = Vec::new();
        for (goal, has_gaps, has_criteria) in APPROVAL {
            let Some((list, _)) = self.editor.approval(has_criteria) else {
                break;
            };
            lines = self.rows(&list, room.width, None, Some(goal)).lines;
            if !has_gaps {
                lines.retain(|line| !line.spans.is_empty());
            }
            if lines.len() <= usize::from(room.height) {
                return (lines, has_criteria);
            }
        }
        (lines, false)
    }

    /// The limit of a yes for the session. What is in the way of the start takes the first row.
    fn draw_limit(&self, limit: &LimitField, area: Rect, buf: &mut Buffer) -> Option<(u16, u16)> {
        let cursor = session_limit::draw(limit, area, buf, self.theme, self.styles);
        let first = Rect { height: 1, ..area };
        let blocked = match self.editor.can_start() {
            _ if self.is_too_soon => fit(&TOO_SOON, area.width).to_owned(),
            None => self.editor.message().0,
            Some(_) => return cursor,
        };
        Clear.render(first, buf);
        put(first, 0, &blocked, self.theme.warning, buf);
        cursor
    }

    fn draw_approval(&self, list: &List, away: usize, area: Rect, buf: &mut Buffer) {
        let Self {
            editor,
            theme,
            styles,
            ..
        } = *self;
        let inner = body(Block::bordered().inner(area));
        let is_small = area.height < BOXED.1;
        match editor.asks_because().filter(|_| is_small) {
            // It is more than the question, and there is no other row for it.
            Some(why) => {
                let whole = editor.message().0;
                let why = fit(&[whole.as_str(), why], inner.width);
                put(inner, 0, why, theme.warning, buf);
            }
            None => {
                let question = fit(&editor.question(), inner.width);
                put(inner, 0, question, theme.selected, buf);
            }
        }
        let shown = self.approval(away, area);
        let room = shown.room;
        if shown.has_box {
            let around = Rect {
                x: room.x - 1,
                y: room.y - 1,
                width: room.width + 2,
                height: room.height + 2,
            };
            self.draw_box(&list.title, (0, 0), around, buf);
            let right = Rect {
                x: around.right() + 1,
                width: RIGHT,
                ..around
            };
            self.draw_list(&editor.afterwards(), None, right, buf);
        }
        for (row, line) in (room.y..).zip(&shown.lines) {
            buf.set_line(room.x, row, line, room.width);
        }
        let last = inner.height - 1;
        let is_waiting = editor.can_start().is_none();
        let is_too_soon = self.is_too_soon && shown.below == 0 && !is_waiting;
        if is_too_soon {
            let row = if is_small { last } else { last - 1 };
            put(inner, row, fit(&TOO_SOON, inner.width), theme.warning, buf);
            if is_small {
                return;
            }
        }
        let (about, style) = match shown.below {
            _ if is_waiting => (editor.message().0, theme.warning),
            _ if is_too_soon || is_small => (String::new(), theme.muted),
            _ if editor.asks_because().is_some() => (editor.message().0, theme.warning),
            _ if shown.has_box => (String::new(), theme.muted),
            0 => (editor.message().0, theme.muted),
            _ => (READ_ON.into(), theme.muted),
        };
        put(inner, last - 1, &about, style, buf);
        let rows = if shown.below == 1 { "row" } else { "rows" };
        let read_on = format!("↓ Read on, {} {rows} · Esc Back", shown.below);
        let keys = match shown.below {
            _ if editor.is_starting() => "Esc Chat",
            1.. => &read_on,
            _ if is_waiting => "Esc Back",
            // Other letters were typed first, so S gives no yes for the session.
            _ if is_small && !editor.offers_session() => "Enter Start, costs tokens · Esc Back",
            _ if !editor.offers_session() => "Enter Approve and start · Esc Back",
            _ if is_small => fit(&SMALL_KEYS, inner.width),
            _ => fit(&APPROVE_KEYS, inner.width),
        };
        put_hints(inner, last, keys, theme, styles, buf);
    }

    /// The box that has the keys: `list`, or what is being typed. Its border says what the selected
    /// row is called in the file.
    fn draw_front(&self, list: &List, area: Rect, buf: &mut Buffer) -> Option<(u16, u16)> {
        let theme = self.theme;
        let cursor = match self.editor.control() {
            Some(Control::Text(spot, edit)) => {
                let mut inside = self.draw_box(&spot.title(), (0, 0), area, buf);
                if let Some(most) = spot.longest() {
                    let long = edit.text.chars().count();
                    let style = if long > most {
                        theme.warning
                    } else {
                        theme.muted
                    };
                    let text = format!("{} of {} characters", grouped(long), grouped(most));
                    inside.height -= 1;
                    let below = Rect {
                        y: inside.bottom(),
                        height: 1,
                        ..inside
                    };
                    put(below, 0, &text, style, buf);
                }
                Some(draw_text(&edit.text, edit.caret, inside, buf, theme.normal))
            }
            Some(Control::Model(picker)) => {
                let title = format!("{} · Model", list.title);
                let inside = self.draw_box(&title, (0, 0), area, buf);
                let scope = format!("{} · {}", picker.scopes()[picker.scope()], picker.note());
                draw_typed_route(&picker.view(), &scope, inside, buf, theme)
            }
            Some(Control::Number(typed)) => {
                let (row, inside) = self.draw_list(list, None, area, buf);
                let column = LABEL + display_width(typed);
                Some((inside.x + column as u16, inside.y + row))
            }
            control => {
                let away = match control {
                    Some(Control::Look(away)) => Some(*away),
                    _ => None,
                };
                self.draw_list(list, away, area, buf);
                None
            }
        };
        if let Some(key) = self.editor.key_in_file().filter(|_| self.is_boxed) {
            let border = Rect {
                x: area.x + 2,
                y: area.bottom() - 1,
                width: area.width.saturating_sub(4),
                height: 1,
            };
            put(border, 0, &format!(" {key} "), theme.muted, buf);
        }
        cursor
    }

    /// The inside of a box, whose border says how many rows are out of view above and below.
    fn draw_box(
        &self,
        title: &str,
        (above, below): (usize, usize),
        area: Rect,
        buf: &mut Buffer,
    ) -> Rect {
        if !self.is_boxed {
            return area;
        }
        let rows = |hidden| if hidden == 1 { "row" } else { "rows" };
        let hidden = match (above, below) {
            (0, 0) => String::new(),
            (0, _) => format!(" ↓ {below} {} ", rows(below)),
            (_, 0) => format!(" ↑ {above} {} ", rows(above)),
            _ => format!(" ↑ {above} ↓ {below} rows "),
        };
        let hidden = Line::styled(hidden, self.theme.muted).right_aligned();
        workflow_block(format!(" {title} "), self.theme, Some(self.styles))
            .title_bottom(hidden)
            .render(area, buf);
        Block::bordered().inner(area)
    }

    /// The row of the selected entry on the screen, and the inside of the box. With so many rows
    /// `away` it is a text to read, and nothing of it is cut.
    fn draw_list(
        &self,
        list: &List,
        away: Option<usize>,
        area: Rect,
        buf: &mut Buffer,
    ) -> (u16, Rect) {
        let mut inside = area;
        if self.is_boxed {
            inside = Block::bordered().inner(area);
        }
        let height = usize::from(inside.height);
        let mut rows = self.rows(list, inside.width, None, None);
        if rows.lines.len() > height && away.is_none() {
            rows = self.rows(list, inside.width, Some(height), Some(SHORT_GOAL));
        }
        let last = rows.lines.len().saturating_sub(height);
        let first = match away {
            Some(away) => away.min(last),
            None => rows.end.saturating_sub(height).min(rows.start),
        };
        self.draw_box(&list.title, (first, last - first), area, buf);
        for (row, line) in (inside.y..inside.bottom()).zip(&rows.lines[first..]) {
            buf.set_line(inside.x, row, line, inside.width);
        }
        (rows.start.saturating_sub(first) as u16, inside)
    }

    /// All rows of `list`, or with a `height` that has no room for them, those that let every
    /// entry be seen with what is wrong with it. The goal has at most `goal` rows.
    fn rows(&self, list: &List, width: u16, height: Option<usize>, goal: Option<usize>) -> Rows {
        let theme = self.theme;
        let has_labels = list.items.iter().any(|item| !item.label.is_empty());
        let mut lines = Vec::new();
        let (mut start, mut end) = (0, 0);
        let mut is_in_view = false;
        let is_front = matches!(self.editor.control(), Some(Control::Ask | Control::Look(_)));
        for item in &list.items {
            if item.is_apart && !lines.is_empty() {
                lines.push(Line::default());
            }
            let is_selected = item.spot == Some(list.selected);
            let is_prose = !has_labels || item.spot.is_none() && item.label.is_empty();
            let indent = if is_prose { PROSE } else { LABEL };
            let mut texts = Vec::new();
            for line in &item.lines {
                let hang = indent + line.mark.len();
                let mut before = line.mark.clone();
                for text in word_wrapped(&sanitize(&line.text), width.saturating_sub(hang as u16)) {
                    texts.push(before + &text);
                    before = " ".repeat(line.mark.len());
                }
            }
            let rest = width.saturating_sub(indent as u16 + 2);
            let problem = item.problem.iter();
            let problem: Vec<_> = problem.flat_map(|text| word_wrapped(text, rest)).collect();
            let mut most = height.map_or(usize::MAX, |rows| rows.saturating_sub(problem.len()));
            if let (Some(goal), Some(Spot::Row(Setting::Goal))) = (goal, item.spot) {
                most = most.min(goal);
            }
            if texts.len() > most.max(1) {
                texts.truncate(most.max(1));
                if let Some(last) = texts.last_mut() {
                    *last = cut_to_width(&format!("{last} …"), rest + 2);
                }
            }
            if is_selected {
                start = lines.len();
            }
            let style = match (is_selected, item.is_warning) {
                (true, _) => theme.selected,
                (_, true) => theme.warning,
                _ if !is_front && list.items.iter().all(|item| item.spot.is_none()) => theme.muted,
                _ => theme.normal,
            };
            let label_style = if is_selected {
                theme.selected
            } else {
                theme.muted
            };
            for (row, text) in texts.into_iter().enumerate() {
                let mark = if is_selected && row == 0 { "> " } else { "  " };
                let label = if row == 0 { item.label } else { "" };
                let label = if is_prose {
                    mark.to_owned()
                } else {
                    format!("{mark}{label:<0$}", LABEL - PROSE)
                };
                let used = display_width(&label) + display_width(&text);
                let rest = " ".repeat(usize::from(width).saturating_sub(used));
                lines.push(Line::from(vec![
                    Span::styled(label, label_style),
                    Span::styled(text, style),
                    Span::styled(rest, if is_selected { style } else { Style::new() }),
                ]));
            }
            for (row, text) in problem.iter().enumerate() {
                let mark = if row == 0 { "● " } else { "  " };
                let text = format!("{:indent$}{mark}{text}", "");
                lines.push(Line::styled(text, theme.warning));
            }
            // What is only to be read comes into view with the entry above it.
            is_in_view = is_selected || item.spot.is_none() && is_in_view;
            if is_in_view {
                end = lines.len();
            }
        }
        Rows { lines, start, end }
    }
}

struct Rows {
    lines: Vec<Line<'static>>,
    /// Those of the selected entry, with what is only to be read below it.
    start: usize,
    end: usize,
}

/// A text at each end of a row, the right one only if there is room.
fn put_ends(area: Rect, row: u16, left: (&str, Style), right: (&str, Style), buf: &mut Buffer) {
    put(area, row, left.0, left.1, buf);
    let width = display_width(right.0) as u16;
    if display_width(left.0) as u16 + width < area.width {
        let end = Rect {
            x: area.right() - width,
            width,
            ..area
        };
        put(end, row, right.0, right.1, buf);
    }
}

/// The keys for what is selected or open, and below them those that always work.
fn hints(editor: &Editor, width: u16, rows: u16) -> Vec<String> {
    let (keys, always): (&[&str], &str) = match editor.control() {
        Some(Control::Text(
            Spot::Row(Setting::Goal | Setting::MayChange | Setting::OffLimits),
            _,
        )) => (
            &[
                "Tab Apply · Enter New line · Ctrl+E Your editor · Esc Cancel",
                "Tab Apply · Enter New line · Esc Cancel",
                "Tab Apply · Esc Cancel",
            ],
            "",
        ),
        Some(Control::Text(..)) => (
            &[
                "Enter Apply · Ctrl+E Your editor · Esc Cancel",
                "Enter Apply · Esc Cancel",
            ],
            "",
        ),
        Some(Control::Number(_)) => (
            &[
                "0-9 Type · Enter Apply · Esc Cancel",
                "Enter Apply · Esc Cancel",
            ],
            "",
        ),
        Some(Control::Remove) => (&["Enter Remove · Esc Keep"], ""),
        Some(Control::Tools(_)) => (
            &[
                "↑↓ Move · Space Take or leave · Enter Done",
                "Space Take or leave",
                "Space Take",
            ],
            "? All keys · Esc Done",
        ),
        // It has its own.
        Some(Control::Approve(..)) => (&[], ""),
        Some(Control::Ask) => (
            &[
                "Enter Send, costs tokens · Esc Back",
                "Enter Send · Esc Back",
            ],
            "",
        ),
        Some(Control::Look(_)) => (
            &[
                "Enter Put it in · ↑↓ Read · D Ask again · Esc Back",
                "Enter Put it in · ↑↓ Read · Esc Back",
                "Enter Put it in · Esc Back",
            ],
            "",
        ),
        Some(Control::Model(picker)) if picker.scopes().len() == 1 => (
            &[
                "Enter Apply · Ctrl+U Clear · Esc Cancel",
                "Enter Apply · Esc Cancel",
            ],
            "",
        ),
        Some(Control::Model(_)) => (
            &[
                "Enter Apply · Tab Scope · Ctrl+U Clear · Esc Cancel",
                "Enter Apply · Tab Scope · Esc Cancel",
                "Enter Apply · Esc Cancel",
            ],
            "",
        ),
        None => (
            match editor.selected() {
                Spot::Row(Setting::DoneMeans) => &["↑↓ Move · Enter Add a criterion", "Enter Add"],
                Spot::Row(Setting::Coordinator | Setting::Workers | Setting::Verifier) => {
                    &["↑↓ Move · Enter Model, effort, tools", "Enter Open"]
                }
                Spot::Row(setting) if setting.limits().is_some() => &[
                    "↑↓ Move · ←→ Less or more · Enter Type a number",
                    "↑↓ Move · ←→ Less or more",
                ],
                Spot::Row(Setting::Goal) => &[
                    "↑↓ Move · Enter Change · Ctrl+E Your editor · D Let a model write it",
                    "↑↓ Move · Enter Change · D Let a model write it",
                    "Enter Change · D By a model",
                    "Enter Change",
                ],
                Spot::Row(_) => &[
                    "↑↓ Move · Enter Change · Ctrl+E Your editor",
                    "Enter Change",
                ],
                Spot::Criterion(_) => &[
                    "↑↓ Move · Enter Change · Ctrl+N Add · Ctrl+D Remove · Ctrl+E Your editor",
                    "↑↓ Move · Enter Change · Ctrl+N Add · Ctrl+D Remove",
                    "Enter Change · ^N Add · ^D Remove",
                ],
                Spot::Check | Spot::Start if editor.can_copy() => {
                    &["↑↓ Move · Enter Copy the command", "Enter Copy"]
                }
                Spot::Check | Spot::Start => &["↑↓ Move"],
                Spot::Model(_) if editor.can_remove() => &[
                    "↑↓ Move · Enter Choose a model · ←→ Earlier or later · Ctrl+D Remove",
                    "↑↓ Move · Enter Choose · ←→ Move it · ^D Remove",
                    "Enter Choose · ^D Remove",
                ],
                Spot::Model(_) | Spot::Another(_) | Spot::Stronger => {
                    &["↑↓ Move · Enter Choose a model", "Enter Choose"]
                }
                Spot::Effort(_) => &["↑↓ Move · ←→ Less or more effort", "←→ Effort"],
                Spot::Tools => &["↑↓ Move · Enter Choose tools", "Enter Choose"],
            },
            match editor.page() {
                Some(_) => "? All keys · Esc Charter",
                None if editor.is_ready() => fit(
                    &[
                        "Ctrl+A Approve and start · T In a terminal · ? All keys · Esc Chat",
                        "^A Approve and start · ? All keys · Esc Chat",
                        "^A Approve · Esc Chat",
                    ],
                    if rows > 1 { width } else { 0 },
                ),
                None if editor.state() == State::New => "? All keys · Esc Chat",
                None => "T In a terminal · ? All keys · Esc Chat",
            },
        ),
    };
    if rows > 1 {
        return vec![fit(keys, width).into(), always.into()];
    }
    // One row: what Enter or the arrows do here, and how to start or to leave.
    let leave = match always.starts_with('^') {
        true => always,
        false => always.rsplit(" · ").next().unwrap_or_default(),
    };
    if leave.is_empty() {
        return vec![fit(keys, width).into()];
    }
    const MOVE: &str = "↑↓ Move · ";
    let short = keys.last().map_or("", |keys| keys.trim_start_matches(MOVE));
    let first = short.split(" · ").next().unwrap_or_default();
    let mut all = vec![leave.to_owned(), format!("{first} · {leave}")];
    all.push(format!("{MOVE}{first} · {leave}"));
    all.extend(keys.iter().map(|keys| format!("{keys} · {leave}")));
    all.sort_by_key(|keys| std::cmp::Reverse(display_width(keys)));
    let all: Vec<_> = all.iter().map(String::as_str).collect();
    vec![fit(&all, width).into()]
}

fn draw_drafts(
    drafts: &Drafts,
    area: Rect,
    buf: &mut Buffer,
    theme: &WorkflowTheme,
    styles: &ViewStyles,
) {
    draw_frame("Swarm charters", area, buf, styles);
    let inner = body(Block::bordered().inner(area));
    let count = match drafts.entries.len() {
        1 => "1 draft".to_owned(),
        many => format!("{many} drafts"),
    };
    let folder = (drafts.folder.as_str(), theme.muted);
    put_ends(inner, 0, (&count, theme.muted), folder, buf);
    let keys = "↑↓ Move · Enter Open · Ctrl+N New";
    let keys = fit(
        &[
            &format!("{keys} · ? All keys · Esc Chat"),
            "Enter Open · Esc Chat",
        ],
        inner.width,
    )
    .to_owned();
    put_hints(inner, inner.height - 1, &keys, theme, styles, buf);
    if let Some(notice) = &drafts.notice {
        put(inner, inner.height - 2, notice, theme.warning, buf);
    }
    let running = drafts.running.iter().map(|running| {
        let about = "The swarm that this chat started. Enter shows it.";
        (&running.name, about, running.at.clone(), theme.normal)
    });
    let written = drafts.entries.iter().map(|entry| {
        let (state, style) = match entry.is_ready {
            true => (entry.age.clone(), theme.muted),
            false => (format!("● needs you · {}", entry.age), theme.warning),
        };
        (&entry.name, entry.goal.as_str(), state, style)
    });
    // Two rows for each: the name and the goal.
    let room = Rect {
        y: inner.y + 1,
        height: inner.height - 3,
        ..inner
    };
    let fitting = usize::from(room.height / 2).max(1);
    let first = (drafts.selected + 1).saturating_sub(fitting);
    let shown = running.chain(written).enumerate().skip(first).take(fitting);
    for (row, (at, (name, about, state, state_style))) in (0..).step_by(2).zip(shown) {
        let (mark, style) = match at == drafts.selected {
            true => ("> ", theme.selected),
            false => ("  ", theme.normal),
        };
        let taken = display_width(&state) as u16 + 2;
        let name = cut_to_width(&sanitize(name), room.width.saturating_sub(taken + 2));
        put_ends(
            room,
            row,
            (&format!("{mark}{name}"), style),
            (&state, state_style),
            buf,
        );
        put(room, row + 1, &format!("    {about}"), theme.muted, buf);
    }
}
