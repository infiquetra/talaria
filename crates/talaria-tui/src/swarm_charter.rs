//! The charter of a swarm on the screen: its rows, the page of a role, and the list of the drafts.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Widget},
};
use talaria_app::swarm_charter::{Control, Drafts, Editor, List, Page, Spot, State};
use talaria_core::text::{grouped, sanitize};
use talaria_workflow::swarm::charter::rows::Setting;

use crate::{
    checklist::cut_to_width,
    composer::wrap::display_width,
    history::word_wrapped,
    hivecode_plan::{body, draw_frame, draw_text, draw_typed_route, fit, fits, put, put_hints},
    picker_frame::{FrameLabels, draw_picker_frame_with_labels_and_theme},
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
/// The mark of the selection, the longest label and a gap.
const LABEL: usize = 15;
/// Where a text without a label starts.
const PROSE: usize = 2;

/// Draw the page and say where the text cursor is.
pub fn draw(page: &Page, area: Rect, buf: &mut Buffer, styles: &ViewStyles) -> Option<(u16, u16)> {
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

struct Screen<'a> {
    editor: &'a Editor,
    is_boxed: bool,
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
        } = *self;
        let title = match (editor.state(), editor.name()) {
            (State::New, _) | (_, "") => "Swarm charter".to_owned(),
            (_, name) => format!("Swarm charter · {name}"),
        };
        draw_frame(&title, area, buf, styles);
        let whole = Block::bordered().inner(area);
        let inner = body(whole);
        self.draw_state(inner, buf);

        let hint_rows = if is_boxed { 2 } else { 1 };
        let keys = hints(editor, inner.width, hint_rows);
        for (row, keys) in (inner.height - hint_rows..).zip(&keys) {
            put_hints(inner, row, keys, theme, styles, buf);
        }
        let is_wide = is_boxed && area.width >= WIDE;
        let (message, is_warning) = editor.message();
        let (mut said, style) = match is_warning {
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
                self.draw_list(&editor.charter(), left, buf);
                self.draw_front(&page, right, buf)
            }
            None => {
                self.draw_list(&editor.inspector(), right, buf);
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
        let needs = match self.editor.problems() {
            _ if self.editor.state() == State::New => (String::new(), theme.muted),
            0 => ("not started yet".into(), theme.muted),
            1 => ("● 1 row needs you".into(), theme.warning),
            many => (format!("● {many} rows need you"), theme.warning),
        };
        put_ends(area, 0, (&left, style), (&needs.0, needs.1), buf);
    }

    /// The box that has the keys: `list`, or what is being typed.
    fn draw_front(&self, list: &List, area: Rect, buf: &mut Buffer) -> Option<(u16, u16)> {
        let theme = self.theme;
        match self.editor.control() {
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
                let (row, inside) = self.draw_list(list, area, buf);
                let column = LABEL + display_width(typed);
                Some((inside.x + column as u16, inside.y + row))
            }
            _ => {
                self.draw_list(list, area, buf);
                None
            }
        }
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

    /// The row of the selected entry on the screen, and the inside of the box.
    fn draw_list(&self, list: &List, area: Rect, buf: &mut Buffer) -> (u16, Rect) {
        let mut inside = area;
        if self.is_boxed {
            inside = Block::bordered().inner(area);
        }
        let height = usize::from(inside.height);
        let mut rows = self.rows(list, inside.width, None);
        if rows.lines.len() > height {
            rows = self.rows(list, inside.width, Some(height));
        }
        let last = rows.lines.len().saturating_sub(height);
        let first = rows.end.saturating_sub(height).min(rows.start);
        self.draw_box(&list.title, (first, last - first), area, buf);
        for (row, line) in (inside.y..inside.bottom()).zip(&rows.lines[first..]) {
            buf.set_line(inside.x, row, line, inside.width);
        }
        ((rows.start - first) as u16, inside)
    }

    /// All rows of `list`, or with a `height` that has no room for them, those that let every
    /// entry be seen with what is wrong with it.
    fn rows(&self, list: &List, width: u16, height: Option<usize>) -> Rows {
        let theme = self.theme;
        let has_labels = list.items.iter().any(|item| !item.label.is_empty());
        let mut lines = Vec::new();
        let (mut start, mut end) = (0, 0);
        let mut is_in_view = false;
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
            if height.is_some() && item.spot == Some(Spot::Row(Setting::Goal)) {
                most = most.min(SHORT_GOAL);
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
                _ if list.items.iter().all(|item| item.spot.is_none()) => theme.muted,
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
        Some(Control::Text(Spot::Row(Setting::Goal), _)) => (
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
                Spot::Row(Setting::Coordinator | Setting::Workers) => {
                    &["↑↓ Move · Enter Model, effort, tools", "Enter Open"]
                }
                Spot::Row(setting) if setting.limits().is_some() => &[
                    "↑↓ Move · ←→ Less or more · Enter Type a number",
                    "↑↓ Move · ←→ Less or more",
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
                Spot::Model(_) => &["↑↓ Move · Enter Choose a model", "Enter Choose"],
                Spot::Effort(_) => &["↑↓ Move · ←→ Less or more effort", "←→ Effort"],
                Spot::Tools => &["↑↓ Move · Enter Choose tools", "Enter Choose"],
            },
            match editor.page() {
                Some(_) => "? All keys · Esc Charter",
                None => "S How to start · ? All keys · Esc Chat",
            },
        ),
    };
    if rows > 1 {
        return vec![fit(keys, width).into(), always.into()];
    }
    // One row: what Enter or the arrows do here, and how to leave.
    let leave = always.rsplit(" · ").next().unwrap_or_default();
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
    // Two rows for each: the name and the goal.
    let room = Rect {
        y: inner.y + 1,
        height: inner.height - 3,
        ..inner
    };
    let fitting = usize::from(room.height / 2).max(1);
    let first = (drafts.selected + 1).saturating_sub(fitting);
    let shown = drafts.entries.iter().enumerate().skip(first).take(fitting);
    for (row, (at, entry)) in (0..).step_by(2).zip(shown) {
        let (mark, style) = match at == drafts.selected {
            true => ("> ", theme.selected),
            false => ("  ", theme.normal),
        };
        let (state, state_style) = match entry.is_ready {
            true => (entry.age.clone(), theme.muted),
            false => (format!("● needs you · {}", entry.age), theme.warning),
        };
        let taken = display_width(&state) as u16 + 2;
        let name = cut_to_width(&sanitize(&entry.name), room.width.saturating_sub(taken + 2));
        put_ends(
            room,
            row,
            (&format!("{mark}{name}"), style),
            (&state, state_style),
            buf,
        );
        put(
            room,
            row + 1,
            &format!("    {}", entry.goal),
            theme.muted,
            buf,
        );
    }
}
