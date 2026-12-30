//! The plan review surface inside the normal session.

mod graph;

use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Widget},
};
use talaria_app::hivecode_plan::{
    BatchScope, Checklist, Confirmation, Editor, Field, Mode, PlanGraph, Surface, View,
};
use talaria_core::{models::PickerView, text::sanitize};
use talaria_workflow::hivecode_plan::{HivecodePlan, SharedFile, shown_command};
use unicode_segmentation::UnicodeSegmentation;

use crate::{
    checklist::cut_to_width,
    chrome,
    composer::wrap::{display_cluster, display_width, wrap},
    history::word_wrapped,
    live::LiveSection,
    picker_frame::{self, FrameLabels},
    session_limit,
    theme::surfaces::{ViewStyles, tokens},
    workflow_results::exact_rows,
    workflow_view::WorkflowTheme,
};

const MIN_WIDTH: u16 = 32;
const APPROVE_KEYS: [&str; 3] = [
    "Enter Approve · s Yes for this session · Esc Back",
    "Enter Approve · s Session · Esc Back",
    "Enter Approve · s Session",
];

pub fn fits(area: Rect) -> bool {
    area.width >= MIN_WIDTH && area.height >= 8
}

/// The chooser shares the live region with chat. Its borders carry the title
/// and shortcuts so even five rows leave room for all three choices.
pub struct Chooser<'a> {
    pub plan: &'a HivecodePlan,
    pub selected: Mode,
    pub styles: &'a ViewStyles,
}

impl LiveSection for Chooser<'_> {
    fn height(&self, _width: u16) -> u16 {
        6
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        let styles = self.styles;
        let theme = WorkflowTheme {
            normal: styles.inline(tokens::WORKFLOW_TEXT, Style::new()),
            selected: styles.inline_selection(tokens::WORKFLOW_SELECTED, Style::new().bold()),
            muted: styles.inline(tokens::WORKFLOW_METADATA, Style::new().dim()),
            warning: styles.inline(tokens::WORKFLOW_WARNING, Style::new()),
        };
        if area.width < MIN_WIDTH || area.height < 5 {
            put(
                area,
                0,
                "Resize to review the Hyper plan",
                theme.warning,
                buf,
            );
            return;
        }
        let card = Rect::new(
            area.x,
            area.y,
            area.width.min(80),
            area.height.min(self.height(area.width)),
        );
        let title = if card.width >= 37 {
            " Hyper plan · Choose how to review "
        } else {
            " Hyper plan · Review "
        };
        let hints = if card.width >= 48 {
            " ↑↓ Choose  Enter Select  c/p/g  Esc Chat "
        } else {
            " ↑↓ · Enter · c/p/g · Esc "
        };
        let frame = Block::bordered()
            .border_set(styles.border_set())
            .border_style(styles.inline(tokens::DIALOG_BORDER, Style::new()))
            .title_top(Line::styled(
                title,
                styles.inline(tokens::DIALOG_TITLE, Style::new()).bold(),
            ))
            .title_bottom(Line::styled(
                hints,
                styles.inline(tokens::DIALOG_KEY, Style::new()),
            ));
        let inner = body(frame.inner(card));
        frame.render(card, buf);

        let first = inner.height - 3;
        if first > 0 {
            let details = format!("{} · {} assignments", self.plan.name, self.plan.nodes.len());
            put(inner, 0, &details, theme.muted, buf);
        }
        // The planner label, selection marker and two columns of padding.
        const LABEL_WIDTH: u16 = 30;
        let details = Rect::new(
            inner.x + LABEL_WIDTH,
            inner.y,
            inner.width.saturating_sub(LABEL_WIDTH),
            inner.height,
        );
        let options = [
            (
                Mode::Chat,
                "[c] Auto-plan in chat",
                "Discuss edits or approve the plan in chat.",
                "Discuss or approve.",
            ),
            (
                Mode::Editor,
                "[p] Open populated planner",
                "Edit models, providers, prompts and budgets.",
                "Edit assignments.",
            ),
            (
                Mode::Graph,
                "[g] Dependency graph",
                "Trace phases and their prerequisites.",
                "Trace prerequisites.",
            ),
        ];
        for (row, (mode, label, description, short)) in options.into_iter().enumerate() {
            let y = first + row as u16;
            option(inner, y, label, self.selected == mode, &theme, buf);
            if let Some(text) = [description, short]
                .into_iter()
                .find(|s| display_width(s) <= usize::from(details.width))
            {
                put(details, y, text, theme.muted, buf);
            }
        }
    }
}

/// What the frame of the planner leaves.
fn inner(area: Rect) -> Rect {
    body(Block::bordered().inner(area))
}

/// The border around the whole screen of an editor.
pub(crate) fn draw_frame(title: &str, area: Rect, buf: &mut Buffer, styles: &ViewStyles) {
    let title = cut_to_width(&sanitize(title), area.width.saturating_sub(4));
    Block::bordered()
        .border_set(styles.border_set())
        .border_style(styles.inline(tokens::DIALOG_BORDER, Style::new()))
        .title_top(Line::styled(
            format!(" {title} "),
            styles.inline(tokens::DIALOG_TITLE, Style::new()).bold(),
        ))
        .render(area, buf);
}

pub(crate) fn body(area: Rect) -> Rect {
    Rect::new(
        area.x + 1,
        area.y,
        area.width.saturating_sub(2),
        area.height,
    )
}

fn active_graph(editor: &Editor) -> Option<&PlanGraph> {
    editor
        .graph()
        .filter(|_| editor.confirmation().is_none() && editor.edit().is_none())
}

/// Keep at least seven rows for the graph's branch map.
fn review_area(area: Rect, editor: &Editor) -> Rect {
    let estimates = if editor.confirmation().is_some() || editor.edit().is_some() {
        0
    } else if editor.page() == 0 {
        1
    } else {
        2
    };
    Rect::new(
        area.x,
        area.y,
        area.width,
        area.height - estimates.min(area.height.saturating_sub(7)),
    )
}

fn draw_estimates(
    area: Rect,
    node: Option<&str>,
    total: &str,
    theme: &WorkflowTheme,
    buf: &mut Buffer,
) {
    let mut row = 0;
    if let Some(node) = node {
        put(area, row, &format!("Node {node}"), theme.normal, buf);
        row += 1;
    }
    put(area, row, &format!("Total {total}"), theme.muted, buf);
}

/// Return the visible preorder index of the draft card under the pointer.
pub fn graph_hit(surface: &Surface<'_>, area: Rect, position: Position) -> Option<usize> {
    let Surface::Edit(view) = surface else {
        return None;
    };
    if !fits(area) || !area.contains(position) {
        return None;
    }
    let graph = active_graph(view.editor)?;
    graph::Layout::new(review_area(body(area), view.editor))
        .map(graph)
        .hit(position)
}

pub fn draw(
    surface: &Surface<'_>,
    area: Rect,
    buf: &mut Buffer,
    styles: &ViewStyles,
) -> Option<(u16, u16)> {
    let view = match surface {
        Surface::Charter(page) => return crate::swarm_charter::draw(page, area, buf, styles),
        Surface::Choose { plan, selected } => {
            Chooser {
                plan,
                selected: *selected,
                styles,
            }
            .render(area, buf);
            return None;
        }
        Surface::Edit(view) => view,
    };
    let theme = styles.workflow_theme();
    let cursor = if !fits(area) {
        put(
            area,
            0,
            "Resize to review the Hyper plan",
            theme.warning,
            buf,
        );
        None
    } else if let Some(graph) = active_graph(view.editor) {
        let body = body(area);
        let content = review_area(body, view.editor);
        if content.height < body.height {
            let footer = Rect::new(
                body.x,
                content.bottom(),
                body.width,
                body.height - content.height,
            );
            let page = view.editor.page();
            draw_estimates(
                footer,
                (page > 0).then(|| view.editor.cost_estimate(page)),
                view.editor.cost_estimate(0),
                &theme,
                buf,
            );
        }
        graph::draw(view, graph, content, buf, &theme, styles);
        None
    } else if let Some(picker) = view
        .editor
        .route_picker_view()
        .filter(|_| !view.editor.route_is_typed())
    {
        // The catalogue picker is the shared one, so it reads and behaves like `/model`.
        let scopes = BatchScope::ALL.map(BatchScope::label);
        picker_frame::draw_picker_frame_with_labels_and_theme(
            &picker,
            FrameLabels {
                scope: view.editor.batch_scope().label(),
                scopes: &scopes,
                count: view.editor.route_scope_note().unwrap_or_default(),
            },
            area,
            buf,
            styles,
        );
        return None;
    } else {
        draw_planner(view, area, buf, &theme, styles)
    };
    styles.finish(area, buf, tokens::LIST_BACKGROUND, true);
    cursor
}

/// Below this width the assignment rail becomes a one-row switcher. The dependency graph
/// changes its own layout at the same width.
const TWO_PANE_WIDTH: u16 = 78;

/// The framed planner: a rail of assignments beside the selected one's fields, or a switcher
/// strip above them when the terminal is narrow.
fn draw_planner(
    view: &View<'_>,
    area: Rect,
    buf: &mut Buffer,
    theme: &WorkflowTheme,
    styles: &ViewStyles,
) -> Option<(u16, u16)> {
    let editor = view.editor;
    let title = format!("Hyper planner · {}", editor.plan().name);
    draw_frame(&title, area, buf, styles);
    let inner = inner(area);

    // A check that has no room is said in its place.
    if let Some(limit) = editor.limit()
        && check_rows(editor, inner).is_some()
    {
        return session_limit::draw(limit, inner, buf, theme, styles);
    }
    if let Some(confirmation) = editor.confirmation() {
        draw_confirmation(view, confirmation, inner, buf, theme, styles);
        return None;
    }
    if let Some((text, caret)) = editor.edit()
        && let Some(field) = editor.field()
    {
        return Some(draw_edit(
            view, field, text, caret, inner, buf, theme, styles,
        ));
    }

    // From the bottom: the keys, the status, then the estimates when rows allow.
    let hint_rows = if inner.height >= 10 { 2 } else { 1 };
    let wanted = if editor.page() == 0 { 1 } else { 2 };
    let estimate_rows = wanted.min(inner.height.saturating_sub(hint_rows + 6));
    let body_height = inner.height - hint_rows - 1 - estimate_rows;
    let status_row = body_height + estimate_rows;
    let (status, style) = status(view, theme);
    put(inner, status_row, status, style, buf);
    // An open control has one row of keys; it sits on the last row.
    let hints = hints(editor, inner.width, hint_rows);
    let first_hint = inner.height - hints.len() as u16;
    for (offset, hint) in hints.iter().enumerate() {
        put_hints(inner, first_hint + offset as u16, hint, theme, styles, buf);
    }

    let detail = if area.width >= TWO_PANE_WIDTH {
        let rail_width = (inner.width * 36 / 100).clamp(24, 44);
        let rail = Rect::new(inner.x, inner.y, rail_width, body_height + estimate_rows);
        draw_rail(editor, rail, buf, theme);
        let divider = styles.inline(tokens::DIALOG_BORDER, Style::new());
        for row in 0..rail.height {
            put(
                Rect::new(rail.right(), inner.y, 1, rail.height),
                row,
                styles.divider_symbol("│"),
                divider,
                buf,
            );
        }
        Rect::new(
            rail.right() + 2,
            inner.y,
            inner.width - rail_width - 2,
            body_height,
        )
    } else {
        draw_switcher(
            editor,
            Rect::new(inner.x, inner.y, inner.width, 1),
            buf,
            theme,
        );
        Rect::new(inner.x, inner.y + 1, inner.width, body_height - 1)
    };
    if estimate_rows > 0 {
        let page = editor.page();
        draw_estimates(
            Rect::new(detail.x, inner.y + body_height, detail.width, estimate_rows),
            (page > 0).then(|| editor.cost_estimate(page)),
            editor.cost_estimate(0),
            theme,
            buf,
        );
    }
    draw_detail(editor, detail, buf, theme)
}

fn draw_confirmation(
    view: &View<'_>,
    confirmation: Confirmation,
    area: Rect,
    buf: &mut Buffer,
    theme: &WorkflowTheme,
    styles: &ViewStyles,
) {
    let hint = match confirmation {
        Confirmation::Approve | Confirmation::ApproveSession => {
            let shared = view.editor.shared_files();
            let rows = usize::from(area.height - 1);
            let Some(check) = check_rows(view.editor, area) else {
                let text = "The check does not fit here. Enlarge the window, or go back to the chat to read it.";
                for (row, line) in word_wrapped(text, area.width).iter().enumerate() {
                    put(area, 1 + row as u16, line, theme.warning, buf);
                }
                draw_shared_files(shared, area, area.height - 1, buf, theme);
                put_hints(area, area.height - 1, "Esc Back", theme, styles, buf);
                return;
            };
            // The first row is free as long as there is room, and for a warning that has none.
            let first = usize::from(!shared.is_empty() || check.len() + 2 < rows);
            let question = [
                "Approve this saved revision for one run?",
                "Approve this saved revision?",
            ];
            let mut lines = vec![fit(&question, area.width).to_owned()];
            lines.extend(check);
            let left = rows - first - lines.len();
            let hash = view.revision.as_bytes().chunks(usize::from(area.width));
            let hash = hash.map(|part| String::from_utf8_lossy(part).into_owned());
            if hash.len() < left {
                lines.push("SHA-256 revision".into());
                lines.extend(hash);
            } else if left > 0 {
                lines.push(format!("SHA-256 revision {}", view.revision));
            }
            for (row, text) in lines.iter().enumerate() {
                let title = text.starts_with("SHA-256");
                let style = if title { theme.muted } else { theme.normal };
                put(area, (first + row) as u16, text, style, buf);
            }
            let row = (first + lines.len()) as u16;
            draw_shared_files(shared, area, row, buf, theme);
            match view.editor.offers_session() {
                true => fit(&APPROVE_KEYS, area.width),
                // Other letters were typed first, so S gives no yes for the session.
                false => "Enter Approve · Esc Back",
            }
        }
        Confirmation::RemoveAssignment => {
            put(area, 1, "Remove this assignment?", theme.warning, buf);
            put(
                area,
                2,
                "Review dependencies before saving.",
                theme.muted,
                buf,
            );
            "Enter Remove · Esc Back"
        }
    };
    put_hints(area, area.height - 1, hint, theme, styles, buf);
}

/// The rows about the plan's check, or `None` when `area` has no room for the whole command. They
/// have it before the revision and the warnings, which are shortened first.
fn check_rows(editor: &Editor, area: Rect) -> Option<Vec<String>> {
    // Without the question and the keys, and a row to name a shared file.
    let rows = usize::from(area.height).saturating_sub(2);
    let wrapped = |brief| {
        let notice = editor.plan().check_notice(brief);
        let mut lines = Vec::new();
        if !notice.starts.is_empty() {
            lines.extend(word_wrapped(notice.starts, area.width));
        }
        lines.extend(word_wrapped(notice.before, area.width));
        if let Some(command) = &notice.command {
            let command = exact_rows(command, usize::from(area.width - 2))?;
            lines.extend(command.iter().map(|part| format!("  {part}")));
        }
        if !notice.after.is_empty() {
            lines.extend(word_wrapped(notice.after, area.width));
        }
        Some(lines)
    };
    let fits = |lines: &Vec<String>, spare| lines.len() + usize::from(spare) <= rows;
    let shared = !editor.shared_files().is_empty();
    let full = wrapped(false).filter(|lines| fits(lines, true));
    full.or_else(|| wrapped(true).filter(|lines| fits(lines, shared)))
}

/// Whether the approval is open and has no room for the whole command of the check. Then Enter
/// must not approve.
pub fn check_is_cut(surface: &Surface<'_>, area: Rect) -> bool {
    let Surface::Edit(view) = surface else {
        return false;
    };
    let is_approval = matches!(
        view.editor.confirmation(),
        Some(Confirmation::Approve | Confirmation::ApproveSession)
    );
    is_approval && (!fits(area) || check_rows(view.editor, inner(area)).is_none())
}

/// Files that assignments may both change at the same time, below the revision. It is a warning:
/// Enter still approves. As rows run out, the advice goes first, then the blank row; the last
/// resort is one line in the dialog's first row, which is free.
fn draw_shared_files(
    shared: &[SharedFile],
    area: Rect,
    after_revision: u16,
    buf: &mut Buffer,
    theme: &WorkflowTheme,
) {
    let Some(first) = shared.first() else {
        return;
    };
    let entries: Vec<Vec<String>> = shared
        .iter()
        .take(usize::from(area.height))
        .map(|entry| {
            let one = format!("  {} · {}", entry.file, entry.who());
            if display_width(&one) <= usize::from(area.width) {
                vec![one]
            } else {
                vec![
                    format!("  {}", tail(&entry.file, area.width.saturating_sub(2))),
                    format!("    {}", entry.who()),
                ]
            }
        })
        .collect();
    let free = usize::from((area.height - 1).saturating_sub(after_revision));
    let needed = 1 + entries[0].len() + usize::from(shared.len() > 1);
    if free < needed {
        put(
            area,
            0,
            &shared_file_line(first, shared.len(), area.width),
            theme.warning,
            buf,
        );
        return;
    }
    let blank = usize::from(free > needed);
    let advice = usize::from(free > needed + 1);
    let mut row = after_revision + blank as u16;
    let mut line = |text: &str, style| {
        put(area, row, text, style, buf);
        row += 1;
    };
    let files = match shared.len() {
        1 => "a file".to_owned(),
        count => format!("{count} files"),
    };
    let headings = [
        format!("Warning: {files} may be changed by assignments that run at the same time"),
        format!("Warning: {files} may be changed at the same time"),
        format!("Warning: {files} may clash"),
    ];
    let heading = fit(&headings.each_ref().map(String::as_str), area.width);
    line(heading, theme.warning);
    let mut left = free - blank - 1 - advice;
    let mut shown = 0;
    for entry in &entries {
        // Keep a row for the count unless this is the last file.
        let count = usize::from(shown + 1 < shared.len());
        if entry.len() + count > left {
            break;
        }
        for text in entry {
            line(text, theme.normal);
        }
        left -= entry.len();
        shown += 1;
    }
    if shown < shared.len() {
        line(&format!("  … {} more", shared.len() - shown), theme.muted);
    }
    if advice > 0 {
        let long = "Esc goes back, where one can be made to wait for the other.";
        line(
            fit(&[long, "Esc goes back to change it."], area.width),
            theme.muted,
        );
    }
}

/// The warning in one line. A narrow one drops the start of the path, then the assignments.
fn shared_file_line(first: &SharedFile, count: usize, width: u16) -> String {
    const SHORTEST_PATH: u16 = 20;
    let more = if count > 1 {
        format!(" +{}", count - 1)
    } else {
        String::new()
    };
    let who = format!(" · {}{more}", first.who());
    let room = |rest: &str| {
        let taken = display_width("Warning: ") + display_width(rest);
        width.saturating_sub(u16::try_from(taken).unwrap_or(u16::MAX))
    };
    let whole = display_width(&sanitize(&first.file)) <= usize::from(room(&who));
    let rest = if whole || room(&who) >= SHORTEST_PATH {
        who
    } else {
        more
    };
    format!("Warning: {}{rest}", tail(&first.file, room(&rest)))
}

/// The end of a path, which holds the file name, behind an ellipsis when it is too long.
fn tail(path: &str, width: u16) -> String {
    // Measured as drawn: control characters take a visible stand-in.
    let path = sanitize(path);
    let width = usize::from(width);
    if display_width(&path) <= width {
        return path.into_owned();
    }
    let mut kept = "";
    for (at, _) in path.grapheme_indices(true).rev() {
        if display_width(&path[at..]) + 1 > width {
            break;
        }
        kept = &path[at..];
    }
    format!("…{kept}")
}

#[allow(clippy::too_many_arguments)]
fn draw_edit(
    view: &View<'_>,
    field: Field,
    text: &str,
    caret: usize,
    area: Rect,
    buf: &mut Buffer,
    theme: &WorkflowTheme,
    styles: &ViewStyles,
) -> (u16, u16) {
    let editor = view.editor;
    let page = editor.page();
    let place = if page == 0 {
        "Plan".to_owned()
    } else {
        format!("Assignment {page}/{}", editor.plan().nodes.len())
    };
    put(
        area,
        0,
        &format!("{} · {place}", field.label()),
        theme.selected,
        buf,
    );
    let candidates: &[&str] = if field.multiline() {
        &[
            "Tab Apply · Enter ↵ · Ctrl+S Save · Ctrl+E Editor · Esc Cancel",
            "Tab Apply · ^S Save · ^E Editor · Esc Cancel",
            "Tab Apply · Esc Cancel",
        ]
    } else {
        &[
            "Enter Apply · Ctrl+S Save · Esc Cancel",
            "Enter Apply · Esc Cancel",
        ]
    };
    put_hints(
        area,
        area.height - 1,
        fit(candidates, area.width),
        theme,
        styles,
        buf,
    );
    // A notice raised while editing takes one row above the keys.
    let notice = u16::from(editor.status().is_some());
    if let Some(status) = editor.status() {
        put(area, area.height - 2, status, theme.warning, buf);
    }
    let field_area = Rect::new(area.x, area.y + 1, area.width, area.height - 2 - notice);
    draw_text(text, caret, field_area, buf, theme.normal)
}

/// The first candidate that fits the width, or the shortest one.
pub(crate) fn fit<'a>(candidates: &[&'a str], width: u16) -> &'a str {
    candidates
        .iter()
        .copied()
        .find(|text| display_width(text) <= usize::from(width))
        .or_else(|| candidates.last().copied())
        .unwrap_or_default()
}

/// The keys for what is selected or open. One row keeps saving, approving and leaving.
fn hints(editor: &Editor, width: u16, rows: u16) -> Vec<String> {
    if editor.route_picker_view().is_some() {
        return vec![
            fit(
                &[
                    "Enter Apply · Tab Scope · Ctrl+U Clear · Esc Cancel",
                    "Enter Apply · Tab Scope · Esc Cancel",
                    "Enter Apply · Esc Cancel",
                ],
                width,
            )
            .to_owned(),
        ];
    }
    if editor.effort_selector().is_some() {
        return vec!["↑↓ Choose · Enter Apply · Esc Cancel".to_owned()];
    }
    if editor.toolsets_checklist().is_some() || editor.dependencies_checklist().is_some() {
        return vec![
            fit(
                &[
                    "↑↓ Move · Space Toggle · Enter/Esc Done",
                    "Space Toggle · Esc Done",
                ],
                width,
            )
            .to_owned(),
        ];
    }
    let escape = if editor.from_graph() {
        "Esc Graph"
    } else {
        "Esc Chat"
    };
    let actions = [
        format!(
            "Ctrl+S Save · Ctrl+A Approve · Ctrl+E Editor · Ctrl+N Add · Ctrl+D Remove · {escape}"
        ),
        format!("^S Save · ^A Approve · ^E Editor · ^N Add · ^D Remove · {escape}"),
        format!("^S Save · ^A Approve · {escape}"),
        format!("^S Save ^A Approve {escape}"),
    ];
    let actions = fit(&actions.each_ref().map(String::as_str), width).to_owned();
    if rows < 2 {
        return vec![actions];
    }
    let (enter, sideways) = match editor.field() {
        Some(Field::Route) => ("Enter Choose", "←→ Assignment"),
        Some(Field::Effort) => ("Enter Levels", "←→ Effort"),
        Some(Field::Toolsets | Field::Dependencies) => ("Enter/Space Open", "←→ Assignment"),
        Some(_) => ("Enter Edit", "←→ Assignment"),
        None => ("Enter Open", "←→ Assignment"),
    };
    let moves = [
        format!("↑↓ Row · {enter} · {sideways} · [/] Page · Home Overview · g Graph"),
        format!("↑↓ Row · {enter} · {sideways} · g Graph"),
        format!("↑↓ Row · {enter} · {sideways}"),
        format!("↑↓ {enter} {sideways}"),
    ];
    vec![
        fit(&moves.each_ref().map(String::as_str), width).to_owned(),
        actions,
    ]
}

/// One row of keys. Each key takes the dialog's key colour and the words stay muted; the
/// planner fills its own background, so the tokens' backgrounds are dropped.
pub(crate) fn put_hints(
    area: Rect,
    row: u16,
    text: &str,
    theme: &WorkflowTheme,
    styles: &ViewStyles,
    buf: &mut Buffer,
) {
    if row >= area.height || area.width == 0 {
        return;
    }
    let text = cut_to_width(text, area.width);
    let mut line = chrome::hints(styles, &text, tokens::WORKFLOW_METADATA, theme.muted);
    line.style.bg = None;
    for span in &mut line.spans {
        span.style.bg = None;
    }
    buf.set_line(area.x, area.y + row, &line, area.width);
}

/// The money part of an estimate, for the rail: `$0.01–$0.02` or `unpriced / local`.
fn short_cost(estimate: &str) -> &str {
    let text = estimate.strip_prefix("estimate ").unwrap_or(estimate);
    text.split(" · ").next().unwrap_or(text)
}

/// The left rail: the overview, then every assignment with its route and cost when the rail
/// is wide enough for a second line.
fn draw_rail(editor: &Editor, area: Rect, buf: &mut Buffer, theme: &WorkflowTheme) {
    let page = editor.page();
    let mark = |selected: bool| if selected { "> " } else { "  " };
    let style = |selected: bool| {
        if selected {
            theme.selected
        } else {
            theme.normal
        }
    };
    put(
        area,
        0,
        &format!("{}Overview", mark(page == 0)),
        style(page == 0),
        buf,
    );
    let two_lines = area.width >= 36;
    let entry_height = if two_lines { 2 } else { 1 };
    let capacity = usize::from(area.height.saturating_sub(1) / entry_height).max(1);
    let first = page.saturating_sub(capacity);
    for (slot, (index, node)) in editor
        .plan()
        .nodes
        .iter()
        .enumerate()
        .skip(first)
        .take(capacity)
        .enumerate()
    {
        let number = index + 1;
        let row = 1 + slot as u16 * entry_height;
        let selected = page == number;
        let name = if node.title.is_empty() {
            node.id.clone()
        } else {
            format!("{} · {}", node.id, node.title)
        };
        put(
            area,
            row,
            &format!("{}{number} {name}", mark(selected)),
            style(selected),
            buf,
        );
        if two_lines {
            put(
                area,
                row + 1,
                &format!(
                    "    {} · {}",
                    editor.route_label(number),
                    short_cost(editor.cost_estimate(number))
                ),
                theme.muted,
                buf,
            );
        }
    }
}

/// The narrow layout's assignment switcher: one row, scrolled so the open page stays visible.
fn draw_switcher(editor: &Editor, area: Rect, buf: &mut Buffer, theme: &WorkflowTheme) {
    let page = editor.page();
    let mut entries = vec!["Overview".to_owned()];
    entries.extend(
        editor
            .plan()
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| sanitize(&format!("{} {}", index + 1, node.id)).into_owned()),
    );
    const GAP: usize = 3;
    // Two more columns hold the brackets around the open page.
    let needed = |first: usize| {
        entries[first..=page]
            .iter()
            .map(|entry| display_width(entry) + GAP)
            .sum::<usize>()
            + 2
    };
    let mut first = 0;
    while first < page && needed(first) > usize::from(area.width) {
        first += 1;
    }
    let mut spans = Vec::new();
    for (index, entry) in entries.iter().enumerate().skip(first) {
        if index > first {
            spans.push(Span::styled(" · ", theme.muted));
        }
        spans.push(if index == page {
            Span::styled(format!("[{entry}]"), theme.selected)
        } else {
            Span::styled(entry.clone(), theme.muted)
        });
    }
    buf.set_line(area.x, area.y, &Line::from(spans), area.width);
}

/// The right pane: the selected page's rows, or the control that is open over them.
fn draw_detail(
    editor: &Editor,
    area: Rect,
    buf: &mut Buffer,
    theme: &WorkflowTheme,
) -> Option<(u16, u16)> {
    if area.is_empty() {
        return None;
    }
    let plan = editor.plan();
    let page = editor.page();
    let heading = if page == 0 {
        format!("Plan overview · {} assignments", plan.nodes.len())
    } else {
        let node = &plan.nodes[page - 1];
        format!("Assignment {page}/{} · {}", plan.nodes.len(), node.title)
    };
    // The heading is dropped before any row when the pane is short.
    let area = if area.height >= 6 {
        put(area, 0, &heading, theme.muted, buf);
        Rect::new(area.x, area.y + 1, area.width, area.height - 1)
    } else {
        area
    };

    if let Some(picker) = editor.route_picker_view() {
        let note = editor.route_scope_note().unwrap_or_default();
        let scope = format!("{} · {note}", editor.batch_scope().label());
        return draw_typed_route(&picker, &scope, area, buf, theme);
    }
    let width = usize::from(area.width);
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut focus = 0..0;
    let mut row = |lines: &mut Vec<Line<'static>>, text: String, selected: bool, style: Style| {
        let (mark, style) = if selected {
            ("> ", theme.selected)
        } else {
            ("  ", style)
        };
        lines.push(Line::styled(
            cut_to_width(&sanitize(&format!("{mark}{text}")), area.width),
            style,
        ));
    };
    if let Some(selector) = editor.effort_selector() {
        lines.push(Line::styled(
            cut_to_width(
                &sanitize(&format!(
                    "Reasoning effort · {} offers",
                    editor.route_label(page)
                )),
                area.width,
            ),
            theme.normal,
        ));
        for (index, level) in selector.levels.iter().enumerate() {
            let selected = index == selector.selected;
            if selected {
                focus = lines.len()..lines.len() + 1;
            }
            row(
                &mut lines,
                format!("{:<8} {}", level.as_wire(), level.describe()),
                selected,
                theme.normal,
            );
        }
    } else if let Some(list) = editor.toolsets_checklist() {
        lines.push(Line::styled(
            cut_to_width(
                &format!("Toolsets · runs in: {}", editor.isolation_mode(page)),
                area.width,
            ),
            theme.normal,
        ));
        focus = checklist_rows(&mut lines, list, &mut row, theme);
        lines.push(Line::styled(
            cut_to_width(
                "file or terminal runs the assignment in its own worktree.",
                area.width,
            ),
            theme.muted,
        ));
    } else if let Some(list) = editor.dependencies_checklist() {
        lines.push(Line::styled(
            cut_to_width(
                "Dependencies · runs after every checked assignment",
                area.width,
            ),
            theme.normal,
        ));
        focus = checklist_rows(&mut lines, list, &mut row, theme);
    } else {
        let fields = editor.fields();
        let label_width = fields
            .iter()
            .map(|field| display_width(field.label()))
            .max()
            .unwrap_or(0);
        let value_column = 2 + label_width + 2;
        let value_width = width.saturating_sub(value_column);
        // Long text gets what the single rows leave: two thirds to the prompt at most.
        let spare = usize::from(area.height).saturating_sub(fields.len());
        for (index, field) in fields.iter().enumerate() {
            let selected = index == editor.selected();
            let start = lines.len();
            let value = match field {
                Field::Dependencies | Field::Check if editor.value(*field).is_empty() => {
                    "none".to_owned()
                }
                Field::Check => shown_command(&editor.value(*field)),
                Field::Toolsets => {
                    format!("{} · {}", editor.value(*field), editor.isolation_mode(page))
                }
                _ => editor.value(*field),
            };
            let limit = match field {
                Field::ExpectedResult => 1 + spare / 3,
                _ if field.multiline() => 1 + spare - spare / 3,
                _ => 1,
            };
            let mut parts = preview(&value, value_width, limit).into_iter();
            row(
                &mut lines,
                format!(
                    "{:<label_width$}  {}",
                    field.label(),
                    parts.next().unwrap_or_default()
                ),
                selected,
                theme.normal,
            );
            for part in parts {
                let style = if selected {
                    theme.selected
                } else {
                    theme.normal
                };
                lines.push(Line::styled(
                    format!("{}{part}", " ".repeat(value_column)),
                    style,
                ));
            }
            if selected {
                focus = start..lines.len();
            }
        }
        // The overview lists each assignment with what it waits for, titles in one column.
        let order: Vec<String> = plan
            .nodes
            .iter()
            .filter(|_| page == 0)
            .map(|node| {
                let incoming = if node.depends_on.is_empty() {
                    "start".into()
                } else {
                    node.depends_on.join(", ")
                };
                format!("{} ← {incoming}", node.id)
            })
            .collect();
        let order_width = order
            .iter()
            .map(|text| display_width(text))
            .max()
            .unwrap_or(0)
            .min(width / 2);
        for (index, (node, order)) in plan.nodes.iter().zip(&order).enumerate() {
            let selected = fields.len() + index == editor.selected();
            if selected {
                focus = lines.len()..lines.len() + 1;
            }
            let order = cut_to_width(order, order_width as u16);
            let pad = " ".repeat(order_width.saturating_sub(display_width(&order)));
            row(
                &mut lines,
                format!("{order}{pad}  {}", node.title),
                selected,
                theme.normal,
            );
        }
    }
    let height = usize::from(area.height);
    let first = focus.end.saturating_sub(height).min(focus.start);
    for (offset, line) in lines.iter().skip(first).take(height).enumerate() {
        buf.set_line(area.x, area.y + offset as u16, line, area.width);
    }
    None
}

/// Add `[x] label` rows and return the line range of the highlighted one.
fn checklist_rows(
    lines: &mut Vec<Line<'static>>,
    list: &Checklist,
    row: &mut impl FnMut(&mut Vec<Line<'static>>, String, bool, Style),
    theme: &WorkflowTheme,
) -> std::ops::Range<usize> {
    let mut focus = 0..0;
    for (index, entry) in list.rows.iter().enumerate() {
        let selected = index == list.selected;
        if selected {
            focus = lines.len()..lines.len() + 1;
        }
        let check = if entry.checked { 'x' } else { ' ' };
        let (note, style) = if entry.blocked {
            (" · would create a cycle", theme.muted)
        } else {
            ("", theme.normal)
        };
        row(
            lines,
            format!("[{check}] {}{note}", entry.label),
            selected,
            style,
        );
    }
    focus
}

/// The Route control without a catalogue: the reason, any staffing tiers, the scope, and one
/// line that takes the route as typed.
pub(crate) fn draw_typed_route(
    picker: &PickerView<'_>,
    scope: &str,
    area: Rect,
    buf: &mut Buffer,
    theme: &WorkflowTheme,
) -> Option<(u16, u16)> {
    let mut row = 0;
    let wide = usize::from(area.width);
    let height = usize::from(area.height);
    // The typed line and the scope always keep their rows. The tiers share what is left with
    // the reason, which keeps one row unless a single row has to show the highlighted tier.
    let free = height.saturating_sub(2);
    let tier_rows = picker
        .rows
        .len()
        .min(free.saturating_sub(usize::from(free > 1)));
    for part in preview(picker.banner.unwrap_or_default(), wide, free - tier_rows) {
        put(area, row, &part, theme.warning, buf);
        row += 1;
    }
    // More tiers than rows: show the run of them that holds the highlighted one.
    let first = (picker.selected.unwrap_or(0) + 1)
        .saturating_sub(tier_rows)
        .min(picker.rows.len() - tier_rows);
    for (index, entry) in picker.rows.iter().enumerate().skip(first).take(tier_rows) {
        let selected = picker.selected == Some(index) && picker.filter.is_empty();
        let (mark, style) = match (entry.header, selected) {
            (true, _) => ("", theme.muted),
            (false, true) => ("> ", theme.selected),
            (false, false) => ("  ", theme.normal),
        };
        put(
            area,
            row,
            &format!("{mark}{}", entry.text.trim_start()),
            style,
            buf,
        );
        row += 1;
    }
    if height >= 2 {
        put(area, row, &format!("Apply to: {scope}"), theme.muted, buf);
        row += 1;
    }
    if row >= area.height {
        return None;
    }
    let typed = sanitize(picker.filter);
    let shown = if typed.is_empty() {
        "Route > <model> on <provider>".to_owned()
    } else {
        format!("Route > {typed}")
    };
    let style = if typed.is_empty() {
        theme.muted
    } else {
        theme.normal
    };
    put(area, row, &shown, style, buf);
    let column = (display_width("Route > ") + display_width(&typed)).min(wide.saturating_sub(1));
    Some((area.x + column as u16, area.y + row))
}

/// Wrap text for a read-only preview of at most `limit` rows, marking a cut with an ellipsis.
fn preview(text: &str, width: usize, limit: usize) -> Vec<String> {
    if width == 0 || limit == 0 {
        return Vec::new();
    }
    let rows = wrap(text, width);
    let mut lines: Vec<String> = rows
        .iter()
        .take(limit)
        .map(|row| {
            text[row.start..row.end]
                .graphemes(true)
                .map(|cluster| {
                    if cluster == "\t" {
                        " ".into()
                    } else {
                        display_cluster(cluster)
                    }
                })
                .collect()
        })
        .collect();
    if rows.len() > limit
        && let Some(last) = lines.last_mut()
    {
        if display_width(last) < width {
            last.push('…');
        } else {
            // One more column than fits makes the cut leave room for its own ellipsis.
            *last = cut_to_width(&format!("{last} "), width.min(usize::from(u16::MAX)) as u16);
        }
    }
    lines
}

fn status<'a>(view: &'a View<'_>, theme: &WorkflowTheme) -> (&'a str, Style) {
    if view.busy {
        ("Checking plan…", theme.muted)
    } else if let Some(status) = view.editor.status() {
        (status, theme.warning)
    } else if view.editor.dirty() {
        ("Unsaved edits", theme.normal)
    } else {
        ("Saved revision", theme.muted)
    }
}

fn option(
    area: Rect,
    row: u16,
    text: &str,
    selected: bool,
    theme: &WorkflowTheme,
    buf: &mut Buffer,
) {
    let (prefix, style) = if selected {
        ("> ", theme.selected)
    } else {
        ("  ", theme.normal)
    };
    put(area, row, &format!("{prefix}{text}"), style, buf);
}

pub(crate) fn put(area: Rect, row: u16, text: &str, style: Style, buf: &mut Buffer) {
    if row < area.height && area.width > 0 {
        let line = sanitize(text);
        buf.set_stringn(
            area.x,
            area.y + row,
            cut_to_width(&line, area.width),
            usize::from(area.width),
            style,
        );
    }
}

pub(crate) fn draw_text(
    text: &str,
    caret: usize,
    area: Rect,
    buf: &mut Buffer,
    style: Style,
) -> (u16, u16) {
    let rows = wrap(text, usize::from(area.width - 1));
    let selected = rows
        .partition_point(|row| row.start <= caret)
        .saturating_sub(1);
    let first = selected.saturating_sub(usize::from(area.height - 1));
    for (visual, row) in rows
        .iter()
        .skip(first)
        .take(area.height as usize)
        .enumerate()
    {
        let line: String = text[row.start..row.end]
            .graphemes(true)
            .map(|cluster| {
                if cluster == "\t" {
                    "    ".into()
                } else {
                    display_cluster(cluster)
                }
            })
            .collect();
        put(area, visual as u16, &line, style, buf);
    }
    let col = display_width(&text[rows[selected].start..caret]).min(usize::from(area.width - 1));
    (area.x + col as u16, area.y + (selected - first) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_footer_prioritizes_selected_node_when_only_one_row_fits() {
        let theme = ViewStyles::default().workflow_theme();
        for height in [1, 2] {
            let area = Rect::new(0, 0, 40, height);
            let mut buffer = Buffer::empty(area);
            draw_estimates(
                area,
                Some("estimate unpriced / local"),
                "estimate $1–$2",
                &theme,
                &mut buffer,
            );
            let row = |y| {
                (0..area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            };
            assert!(row(0).starts_with("Node estimate unpriced / local"));
            if height == 2 {
                assert!(row(1).starts_with("Total estimate $1–$2"));
            }
        }
    }

    #[test]
    fn chooser_shows_all_three_modes_at_the_minimum_size() {
        let area = Rect::new(0, 0, 32, 8);
        let mut buffer = Buffer::empty(area);
        let plan = HivecodePlan {
            name: "parser".into(),
            description: "Parser diagnostics".into(),
            check: None,
            nodes: Vec::new(),
        };
        draw(
            &Surface::Choose {
                plan: &plan,
                selected: Mode::Chat,
            },
            area,
            &mut buffer,
            &ViewStyles::default(),
        );
        let row = |y| {
            (0..area.width)
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect::<String>()
        };
        assert!(row(0).contains("Hyper plan"));
        assert!(row(2).contains("> [c] Auto-plan in chat"));
        assert!(row(3).contains("[p] Open populated planner"));
        assert!(row(4).contains("[g] Dependency graph"));
        assert!(row(5).contains("c/p/g"));
    }

    // Structured planner layout. The editor is driven through its public key handler so the
    // renderer sees the same states the operator does.

    use crate::theme::{
        ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource, TerminalColors,
        ThemeInputs, resolve_with_theme_file, surfaces::tokens as t,
    };
    use ratatui::style::Color;
    use std::sync::Arc;
    use talaria_app::app::{InputCode, InputKey};
    use talaria_app::hivecode_plan::Field;
    use talaria_core::models::Catalog;
    use talaria_workflow::hivecode_plan::PlanNode;
    use talaria_workflow::staffing::PriceBook;

    const LONG_PROMPT: &str = "alpha Write the failing parser tests first, covering empty input, \
        nested brackets, unterminated strings, stray commas and very long identifiers, then \
        record the failing run before any fix lands so reviewers can compare both runs omega";

    fn node(id: &str, title: &str, route: (&str, &str), deps: &[&str]) -> PlanNode {
        PlanNode {
            id: id.into(),
            title: title.into(),
            prompt: format!("Prompt for {title}"),
            expected_result: format!("Result for {title}"),
            model: route.0.into(),
            provider: route.1.into(),
            effort: "medium".into(),
            depends_on: deps.iter().map(|dep| (*dep).into()).collect(),
            toolsets: vec!["file".into()],
        }
    }

    fn structured_editor() -> Editor {
        let mut first = node("test", "Write tests", ("m", "p"), &[]);
        first.prompt = LONG_PROMPT.into();
        first.expected_result = "A failing test run recorded".into();
        let plan = HivecodePlan {
            name: "parser".into(),
            description: "Parser diagnostics".into(),
            check: None,
            nodes: vec![
                first,
                node("fix", "Fix parser", ("m2", "p"), &["test"]),
                node("docs", "Update docs", ("legacy", "old"), &["fix"]),
            ],
        };
        let catalog: hermes_contract::schemas::ModelOptionsResult =
            serde_json::from_value(serde_json::json!({
                "model": "m", "provider": "p",
                "providers": [{
                    "slug": "p", "name": "Provider P", "authenticated": true, "is_current": true,
                    "models": ["m", "m2"],
                    "pricing": {
                        "m": {"free": false, "input": "$10", "output": "$40"},
                        "m2": {"free": false, "input": "$1", "output": "$2"}
                    },
                    "capabilities": {
                        "m": {"fast": false, "reasoning": true},
                        "m2": {"fast": false, "reasoning": true,
                               "reasoning_efforts": ["low", "medium", "high"],
                               "can_disable_reasoning": false}
                    }
                }]
            }))
            .unwrap();
        let prices = PriceBook::from_snapshot(&serde_json::json!({
            "profile": "default",
            "prices": {"p": {
                "m": {"input": "$10", "output": "$40"},
                "m2": {"input": "$1", "output": "$2"}
            }}
        }));
        let mut editor = Editor::new(plan);
        editor.set_catalog(
            "default",
            Some(Catalog::from_result(&catalog)),
            Some(Arc::new(prices)),
            None,
        );
        editor
    }

    fn press(editor: &mut Editor, code: InputCode) {
        editor.key(InputKey {
            code,
            ctrl: false,
            alt: false,
            shift: false,
            super_key: false,
            other: false,
        });
    }

    fn goto_field(editor: &mut Editor, page: usize, field: Field) {
        press(editor, InputCode::Home);
        for _ in 0..page {
            press(editor, InputCode::Right);
        }
        assert_eq!(editor.page(), page);
        let target = editor
            .fields()
            .iter()
            .position(|f| *f == field)
            .unwrap_or_else(|| panic!("{field:?} is not an assignment row"));
        while editor.selected() != target {
            press(editor, InputCode::Down);
        }
    }

    fn dracula(depth: ColorDepth) -> ViewStyles {
        let inputs = ThemeInputs {
            skin: None,
            skipped: &[],
            follow_hermes_skin: true,
            polarity: (Polarity::Dark, PolaritySource::Config),
            depth: (depth, DepthSource::Config),
            motion: (Motion::Reduced, MotionSource::Config),
            terminal: TerminalColors::default(),
        };
        let file = talaria_app::theme_file::builtin("dracula").unwrap();
        resolve_with_theme_file(&inputs, Some(&file)).theme.views
    }

    fn render(editor: &Editor, width: u16, height: u16, styles: &ViewStyles) -> Buffer {
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);
        draw(
            &Surface::Edit(View {
                editor,
                revision: "0123456789abcdef",
                busy: false,
            }),
            area,
            &mut buffer,
            styles,
        );
        buffer
    }

    fn rows(buffer: &Buffer) -> Vec<String> {
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect()
    }

    /// The column where `needle` first starts, counted in cells.
    fn find(rows: &[String], needle: &str) -> Option<(usize, usize)> {
        rows.iter().enumerate().find_map(|(y, row)| {
            row.find(needle)
                .map(|byte| (row[..byte].chars().count(), y))
        })
    }

    fn left_of(rows: &[String], column: usize) -> String {
        rows.iter()
            .map(|row| row.chars().take(column).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn structured_planner_draws_a_rail_beside_the_assignment_detail_when_wide() {
        for (width, height) in [(120, 40), (80, 24)] {
            let mut editor = structured_editor();
            goto_field(&mut editor, 1, Field::Route);
            let buffer = render(&editor, width, height, &ViewStyles::default());
            let rows = rows(&buffer);
            let all = rows.join("\n");
            let (rail_x, _) = find(&rows, "Overview").unwrap_or_else(|| panic!("{all}"));
            let (detail_x, _) = find(&rows, "Route").unwrap_or_else(|| panic!("{all}"));
            assert!(
                detail_x > rail_x + 10,
                "{width}x{height}: the detail pane sits right of the rail\n{all}"
            );
            let rail = left_of(&rows, detail_x);
            for part in ["Overview", "test", "fix", "docs"] {
                assert!(
                    rail.contains(part),
                    "{width}x{height}: {part} missing from rail\n{all}"
                );
            }
            for label in ["Route", "Reasoning effort", "Toolsets", "Dependencies"] {
                let (x, _) = find(&rows, label).unwrap_or_else(|| panic!("{label}\n{all}"));
                assert_eq!(
                    x, detail_x,
                    "{width}x{height}: {label} aligns with Route\n{all}"
                );
            }
            assert!(
                all.contains("m on p"),
                "{width}x{height}: route value\n{all}"
            );
            if width >= 120 {
                for part in ["Write tests", "m on p", "$"] {
                    assert!(
                        rail.contains(part),
                        "120 columns: {part} missing from rail\n{all}"
                    );
                }
                let (_, alpha) = find(&rows, "alpha").unwrap_or_else(|| panic!("{all}"));
                let (_, omega) = find(&rows, "omega").unwrap_or_else(|| panic!("{all}"));
                assert!(
                    omega > alpha,
                    "the prompt preview wraps instead of cutting\n{all}"
                );
                assert!(all.contains("Expected result"), "{all}");
                assert!(all.contains("A failing test run recorded"), "{all}");
                assert!(
                    all.contains("not listed"),
                    "uncatalogued route marked\n{all}"
                );
            }
        }
    }

    #[test]
    fn dependency_graph_folds_a_branch_and_follows_a_reference_to_its_card() {
        let plan = HivecodePlan {
            name: "parser".into(),
            description: "Parser diagnostics".into(),
            check: None,
            nodes: vec![
                node("read", "Read inputs", ("m", "p"), &[]),
                node("test", "Write tests", ("m", "p"), &["read"]),
                node("docs", "Update docs", ("m", "p"), &["read"]),
                node("sum", "Summarise", ("m", "p"), &["test", "docs"]),
            ],
        };
        let mut editor = Editor::new(plan);
        press(&mut editor, InputCode::Char('g'));
        let lines = |editor: &Editor, width| {
            rows(&render(editor, width, 20, &ViewStyles::default()))
                .iter()
                .map(|row| row.trim_end().to_owned())
                .collect::<Vec<_>>()
        };
        use InputCode::{Down, Left, Right};
        for code in [Right, Right, Left, Down, Right] {
            press(&mut editor, code);
        }
        assert_eq!(
            lines(&editor, 80),
            [
                " Hyper graph · parser",
                " Saved revision                               Assignment   ⋈ Join   ↗ Reference",
                " ┌ Branch map ───────────────────────────────────┐ ┌ Inspector ───────────────┐",
                " │parser / read / docs / sum                     │ │ Summarise                │",
                " │ ┌─ ▸ test ─────────┐                          │ │ Reference · sum          │",
                " │ │ Write tests      │                          │ │                          │",
                " │ └──────────────────┘                          │ │ Model      m             │",
                " │                                               │ │ Provider   p             │",
                " │ ┌─ docs ───────────┐    ┌─ > sum ──────────┐  │ │ Effort     medium        │",
                " │ │ Update docs      ├────┤ ↗ Reference      │  │ │ Tools      file          │",
                " │ └──────────────────┘    └──────────────────┘  │ │ Depends on  test, docs · │",
                " │                                               │ │ starts from their work   │",
                " │                                               │ │ Prompt  Prompt for       │",
                " │                                               │ │ Expected result  Result  │",
                " │← parent levels                                │ │ for Summarise            │",
                " └───────────────────────────────────────────────┘ └──────────────────────────┘",
                " ↑↓ select at level  ← fold/parent  → original",
                " g/Enter Editor  Ctrl+S Save  Ctrl+A Approve  Esc Chat",
                " Node estimate unpriced / local · 1034–2058 tokens",
                " Total estimate unpriced / local · 4139–8235 tokens",
            ]
        );
        // Its card is inside the folded branch, and one column less leaves no inspector.
        press(&mut editor, Right);
        assert_eq!(
            lines(&editor, 79),
            [
                " Hyper graph · parser",
                " Saved revision                              Assignment   ⋈ Join   ↗ Reference",
                " ┌ Branch map ───────────────────────────────────────────────────────────────┐",
                " │parser / read / test / sum                                                 │",
                " │  ┌─ read ────────────┐    ┌─ test ────────────┐    ┌─ > sum ───────────┐  │",
                " │  │ Read inputs       ├─┬──┤ Write tests       ├────┤ ⋈ Summarise       │  │",
                " │  └───────────────────┘ │  └───────────────────┘    └───────────────────┘  │",
                " │                        │                                                  │",
                " │                        │  ┌─ docs ────────────┐    ┌─ sum ─────────────┐  │",
                " │                        └──┤ Update docs       ├────┤ ↗ Reference       │  │",
                " │                           └───────────────────┘    └───────────────────┘  │",
                " │                                                                           │",
                " │                                                                           │",
                " │                                                                           │",
                " │← parent levels                                                            │",
                " └───────────────────────────────────────────────────────────────────────────┘",
                " ↑↓ select at level  ← fold/parent  → expand/child",
                " g/Enter Editor  Ctrl+S Save  Ctrl+A Approve  Esc Chat",
                " Node estimate unpriced / local · 1034–2058 tokens",
                " Total estimate unpriced / local · 4139–8235 tokens",
            ]
        );
    }

    #[test]
    fn structured_planner_collapses_to_a_switcher_strip_below_78_columns() {
        for width in [60, 77] {
            let mut editor = structured_editor();
            goto_field(&mut editor, 1, Field::Route);
            let rows = rows(&render(&editor, width, 20, &ViewStyles::default()));
            let all = rows.join("\n");
            assert!(
                rows.iter()
                    .take(4)
                    .any(|row| row.contains("test") && row.contains("fix")),
                "{width} columns: the assignment switcher is one strip near the top\n{all}"
            );
            assert!(all.contains("Route"), "{all}");
        }
    }

    #[test]
    fn structured_planner_never_panics_from_32x8_to_wide_in_every_state() {
        let styles = dracula(ColorDepth::TrueColor);
        let states: [&dyn Fn(&mut Editor); 7] = [
            &|_| {},
            &|e| goto_field(e, 1, Field::Route),
            &|e| {
                goto_field(e, 1, Field::Route);
                press(e, InputCode::Enter);
            },
            &|e| {
                goto_field(e, 2, Field::Effort);
                press(e, InputCode::Enter);
            },
            &|e| {
                goto_field(e, 1, Field::Toolsets);
                press(e, InputCode::Enter);
            },
            &|e| {
                goto_field(e, 3, Field::Dependencies);
                press(e, InputCode::Enter);
            },
            &|e| {
                goto_field(e, 1, Field::Prompt);
                press(e, InputCode::Enter);
            },
        ];
        for state in states {
            let mut editor = structured_editor();
            state(&mut editor);
            for width in [32, 33, 40, 50, 60, 77, 78, 79, 80, 120] {
                for height in [8, 9, 12, 16, 24, 40] {
                    let buffer = render(&editor, width, height, &styles);
                    assert!(
                        rows(&buffer).iter().any(|row| !row.trim().is_empty()),
                        "{width}x{height} drew nothing"
                    );
                }
            }
        }
    }

    #[test]
    fn structured_planner_uses_theme_tokens_and_renders_plainly_without_colour() {
        let mut editor = structured_editor();
        goto_field(&mut editor, 1, Field::Route);

        let styles = dracula(ColorDepth::TrueColor);
        let buffer = render(&editor, 120, 40, &styles);
        let lines = rows(&buffer);
        let all = lines.join("\n");
        for cell in &buffer.content {
            assert_ne!(
                cell.fg,
                Color::Reset,
                "a planner cell kept the terminal default\n{all}"
            );
            assert_ne!(
                cell.bg,
                Color::Reset,
                "a planner cell kept the terminal default\n{all}"
            );
        }
        let border = styles.style(t::DIALOG_BORDER, Style::new()).fg.unwrap();
        assert_eq!(
            buffer[(0, 0)].fg,
            border,
            "the planner frame uses the dialog border\n{all}"
        );
        let title = styles.style(t::DIALOG_TITLE, Style::new()).fg.unwrap();
        let (x, y) = find(&lines, "Hyper planner").unwrap_or_else(|| panic!("{all}"));
        assert_eq!(buffer[(x as u16, y as u16)].fg, title, "{all}");
        let key = styles.style(t::DIALOG_KEY, Style::new()).fg.unwrap();
        let (x, y) = find(&lines, "Ctrl+S").unwrap_or_else(|| panic!("{all}"));
        assert_eq!(
            buffer[(x as u16, y as u16)].fg,
            key,
            "footer keys use the key token\n{all}"
        );

        let plain = dracula(ColorDepth::None);
        let buffer = render(&editor, 120, 40, &plain);
        let text = rows(&buffer).join("\n");
        for part in ["Overview", "Route", "m on p", "Ctrl+S"] {
            assert!(
                text.contains(part),
                "NO_COLOR rendering lost {part}\n{text}"
            );
        }
        for cell in &buffer.content {
            assert_eq!(cell.fg, Color::Reset);
            assert_eq!(cell.bg, Color::Reset);
        }
    }

    #[test]
    fn structured_planner_draws_route_picker_effort_selector_and_checklists() {
        let styles = ViewStyles::default();
        let lower = |editor: &Editor| rows(&render(editor, 120, 40, &styles)).join("\n");

        let mut editor = structured_editor();
        goto_field(&mut editor, 1, Field::Route);
        press(&mut editor, InputCode::Enter);
        assert!(editor.route_picker_view().is_some());
        let text = lower(&editor);
        for part in ["m2", "Provider P"] {
            assert!(text.contains(part), "Route picker: {part}\n{text}");
        }
        assert!(
            text.to_lowercase().contains("this assignment"),
            "scope label\n{text}"
        );

        let mut offline = Editor::new(editor.plan().clone());
        offline.set_catalog("default", None, None, None);
        goto_field(&mut offline, 1, Field::Route);
        press(&mut offline, InputCode::Enter);
        let text = lower(&offline);
        assert!(
            text.to_lowercase().contains("offline"),
            "offline banner\n{text}"
        );

        let mut editor = structured_editor();
        goto_field(&mut editor, 2, Field::Effort);
        press(&mut editor, InputCode::Enter);
        assert!(editor.effort_selector().is_some());
        let text = lower(&editor);
        for level in ["low", "medium", "high"] {
            assert!(text.contains(level), "effort selector: {level}\n{text}");
        }
        assert!(
            !text.contains("ultra"),
            "levels m2 does not offer are hidden\n{text}"
        );

        let mut editor = structured_editor();
        goto_field(&mut editor, 1, Field::Toolsets);
        press(&mut editor, InputCode::Enter);
        assert!(editor.toolsets_checklist().is_some());
        let text = lower(&editor);
        for part in [
            "[x] file",
            "[ ] terminal",
            "[ ] web",
            "[ ] todo",
            "worktree",
        ] {
            assert!(text.contains(part), "toolsets checklist: {part}\n{text}");
        }

        let mut editor = structured_editor();
        goto_field(&mut editor, 3, Field::Dependencies);
        press(&mut editor, InputCode::Enter);
        assert!(editor.dependencies_checklist().is_some());
        let text = lower(&editor);
        for part in ["[ ] test", "[x] fix"] {
            assert!(
                text.contains(part),
                "dependencies checklist: {part}\n{text}"
            );
        }
    }

    #[test]
    fn offline_route_keeps_its_scope_and_typed_line_in_view_with_many_tiers() {
        let styles = ViewStyles::default();
        let tiers: String = ["scout", "builder", "reviewer", "lead", "judge"]
            .iter()
            .map(|name| format!("[tiers.{name}]\nmodel = \"{name}-model\"\nprovider = \"q\"\n\n"))
            .collect();
        let staffing = talaria_workflow::staffing::StaffingTable::parse(&tiers).unwrap();
        let mut editor = Editor::new(structured_editor().plan().clone());
        editor.set_catalog("default", None, None, Some(staffing));
        goto_field(&mut editor, 1, Field::Route);
        press(&mut editor, InputCode::Enter);
        assert!(editor.route_is_typed());
        let listed = editor.route_picker_view().unwrap().rows.len();
        assert_eq!(listed, 6, "a heading and five tiers");

        // Every tier in turn is highlighted, at the smallest size and at ones where the
        // list only just fits or does not.
        for step in 0..listed {
            let picker = editor.route_picker_view().unwrap();
            let highlighted = picker.rows[picker.selected.unwrap()].text.trim().to_owned();
            let name = highlighted.split(' ').next().unwrap().to_owned();
            for (width, height) in [(32, 8), (32, 9), (40, 10), (60, 12), (80, 8), (120, 14)] {
                let drawn = rows(&render(&editor, width, height, &styles));
                let text = drawn.join("\n");
                for part in ["Apply to:", "Route >"] {
                    assert!(
                        text.contains(part),
                        "{part} at {width}x{height}, step {step}\n{text}"
                    );
                }
                let scope = find(&drawn, "Apply to:").unwrap().1;
                let typed = find(&drawn, "Route >").unwrap().1;
                assert_eq!(typed, scope + 1, "{width}x{height}\n{text}");
                assert!(
                    text.contains(&format!("> {name}")),
                    "the highlighted tier {name} at {width}x{height}\n{text}"
                );
            }
            press(&mut editor, InputCode::Down);
        }
    }

    /// Assignments that all add to the same files with nothing to order them.
    fn approval(files: &[&str]) -> Editor {
        approval_with(None, files)
    }

    fn approval_with(check: Option<&str>, files: &[&str]) -> Editor {
        let nodes = ["login", "logout"]
            .into_iter()
            .map(|id| PlanNode {
                prompt: format!("Files to change: {}", files.join(", ")),
                ..node(id, id, ("m", "p"), &[])
            })
            .collect();
        approval_of(HivecodePlan {
            name: "routes".into(),
            description: "Add routes".into(),
            check: check.map(str::to_owned),
            nodes,
        })
    }

    fn approval_of(plan: HivecodePlan) -> Editor {
        let mut editor = Editor::new(plan);
        editor.key(InputKey {
            code: InputCode::Char('a'),
            ctrl: true,
            alt: false,
            shift: false,
            super_key: false,
            other: false,
        });
        assert_eq!(editor.confirmation(), Some(Confirmation::Approve));
        editor
    }

    /// The approval as it is drawn, with a revision of the real length.
    fn approval_rows(editor: &Editor, width: u16, height: u16) -> Vec<String> {
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);
        draw(
            &Surface::Edit(View {
                editor,
                revision: &"0123456789abcdef".repeat(4),
                busy: false,
            }),
            area,
            &mut buffer,
            // Plain styles: the words carry the warning without any colour.
            &ViewStyles::default(),
        );
        rows(&buffer)
            .iter()
            .map(|row| row.trim_matches(['│', ' ']).to_owned())
            .collect()
    }

    #[test]
    fn the_approval_names_files_that_parallel_assignments_may_both_change() {
        let shown = approval_rows(&approval(&["src/routes.rs"]), 80, 24);
        assert_eq!(
            shown[2..10],
            [
                "Approve this saved revision for one run?",
                "No check: the work is joined, and nothing tests it.",
                "SHA-256 revision",
                &"0123456789abcdef".repeat(4),
                "",
                "Warning: a file may be changed by assignments that run at the same time",
                "src/routes.rs · login and logout",
                "Esc goes back, where one can be made to wait for the other.",
            ]
        );
        assert_eq!(
            shown[22],
            "Enter Approve · s Yes for this session · Esc Back"
        );
    }

    #[test]
    fn the_approval_names_a_shared_file_at_every_size() {
        let names: Vec<String> = (0..40).map(|n| format!("src/part_{n:02}.rs")).collect();
        let many: Vec<&str> = names.iter().map(String::as_str).collect();
        let long = ["packages/some-long-package-name/src/components/navigation/routes.rs"];
        for (files, name) in [
            (&["src/routes.rs"][..], "routes.rs"),
            (&many[..], "part_00.rs"),
            (&many[..2], "part_00.rs"),
            (&long, "routes.rs"),
        ] {
            let editor = approval(files);
            for width in [32, 40, 60, 80, 120] {
                for height in 8..=40 {
                    let all = approval_rows(&editor, width, height).join("\n");
                    for text in ["Warning: ", name, "Approve this saved", "Enter Approve"] {
                        assert!(all.contains(text), "{text} at {width}x{height}\n{all}");
                    }
                    if width >= 80 && files.len() < 40 {
                        assert!(all.contains("login and logout"), "{width}x{height}\n{all}");
                    }
                    // Whatever is not named is counted.
                    let named = (0..files.len())
                        .filter(|n| files.len() > 1 && all.contains(&format!("part_{n:02}")))
                        .count();
                    if files.len() > 1 && named < files.len() {
                        let left = files.len() - named;
                        assert!(
                            all.contains(&format!("… {left} more"))
                                || all.contains(&format!("+{left}")),
                            "{width}x{height}\n{all}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_approval_shows_the_command_that_will_run() {
        let editor = approval_with(Some("cargo test --workspace"), &["none"]);
        assert_eq!(
            approval_rows(&editor, 80, 24)[2..10],
            [
                "Approve this saved revision for one run?",
                "After the last assignment, this command runs on the joined work, at the top",
                "of the repository, as you, on this computer:",
                "cargo test --workspace",
                "It runs code the agents wrote, and nobody asks again.",
                "SHA-256 revision",
                &"0123456789abcdef".repeat(4),
                "",
            ]
        );
        assert_eq!(
            approval_rows(&editor, 32, 8)[1..7],
            [
                "Approve this saved revision?",
                "Then this runs, as you, on",
                "the agents' code:",
                "cargo test --workspace",
                "SHA-256 revision 0123456789…",
                "Enter Approve · s Session",
            ]
        );
        // What cannot be seen, or seems to be something else, stands there as its code.
        let editor = approval_with(Some("make \u{202e}tset\u{200b} # \u{441}heck"), &["none"]);
        let shown = approval_rows(&editor, 80, 24);
        assert!(
            shown.contains(&"make ‹U+202E›tset‹U+200B› # ‹U+0441›heck".to_owned()),
            "{shown:?}"
        );
    }

    #[test]
    fn the_approval_says_that_assignments_start_from_the_work_of_others() {
        let mut plan = approval_with(Some("make test"), &["none"]).plan().clone();
        plan.nodes[1].depends_on = vec!["login".into()];
        plan.nodes[1].toolsets = vec!["file".into()];
        plan.nodes[0].toolsets = vec!["file".into()];
        let editor = approval_of(plan);
        assert_eq!(
            approval_rows(&editor, 80, 24)[2..7],
            [
                "Approve this saved revision for one run?",
                "An assignment starts from the committed work of those it depends on.",
                "After the last assignment, this command runs on the joined work, at the top",
                "of the repository, as you, on this computer:",
                "make test",
            ]
        );
        // In a small window the command stays, and this sentence goes.
        let small = approval_rows(&editor, 32, 8).join("\n");
        assert!(small.contains("make test\n"), "{small}");
        assert!(!small.contains("committed work"), "{small}");
    }

    #[test]
    fn a_yes_for_the_session_asks_for_a_limit_that_enter_takes() {
        let mut editor = approval_with(None, &["none"]);
        press(&mut editor, InputCode::Char('s'));
        assert_eq!(editor.confirmation(), Some(Confirmation::ApproveSession));
        assert_eq!(
            approval_rows(&editor, 80, 14)[1..13],
            [
                "Say yes to plans and swarms for this whole session?",
                "",
                "Most tokens for each plan: 500,000",
                "Proposed: what a new swarm starts with.",
                "",
                "Later ones start without a question. A new check, a plan from a file and",
                "whatever is unclear still ask. /session-yes off takes it back.",
                "",
                "",
                "",
                "",
                "Enter Yes, and start this one · 0-9 Another limit · Esc Back",
            ]
        );
        for digit in "1200000".chars() {
            press(&mut editor, InputCode::Char(digit));
        }
        // The question, the number and the keys are there at every size, and so is the cursor.
        for width in [32, 40, 60, 80, 120] {
            for height in 8..=30 {
                let rows = approval_rows(&editor, width, height);
                let all = rows.join("\n");
                for text in ["session?", "1200000", "Enter Yes", "Esc Back"] {
                    assert!(all.contains(text), "{text} at {width}x{height}\n{all}");
                }
            }
        }
        let area = Rect::new(0, 0, 60, 16);
        let view = View {
            editor: &editor,
            revision: "",
            busy: false,
        };
        let mut buffer = Buffer::empty(area);
        let styles = ViewStyles::default();
        let cursor = draw(&Surface::Edit(view), area, &mut buffer, &styles).unwrap();
        assert_eq!(buffer[(cursor.0 - 1, cursor.1)].symbol(), "0");
        assert_eq!(buffer[cursor].symbol(), " ");
        press(&mut editor, InputCode::Esc);
        assert_eq!(editor.confirmation(), Some(Confirmation::Approve));
        // What is no number is said, and gives nothing.
        press(&mut editor, InputCode::Char('s'));
        press(&mut editor, InputCode::Char('0'));
        press(&mut editor, InputCode::Enter);
        assert_eq!(editor.confirmation(), Some(Confirmation::ApproveSession));
        let all = approval_rows(&editor, 60, 16).join("\n");
        assert!(all.contains("Type a number of tokens"), "{all}");
    }

    /// Whoever types a word means the chat, and the S in it opens nothing.
    #[test]
    fn an_s_inside_a_word_is_no_yes_for_the_session() {
        let mut editor = approval_with(None, &["none"]);
        for letter in "yes".chars() {
            press(&mut editor, InputCode::Char(letter));
        }
        assert_eq!(editor.confirmation(), Some(Confirmation::Approve));
        let rows = approval_rows(&editor, 80, 14);
        assert_eq!(rows[12], "Enter Approve · Esc Back");
    }

    /// The window can get smaller after the check was read.
    #[test]
    fn a_check_that_does_not_fit_gets_no_yes_for_the_session() {
        let check = "cargo test --workspace --all-features -- --include-ignored --nocapture";
        let mut editor = approval_with(Some(check), &["none"]);
        press(&mut editor, InputCode::Char('s'));
        for (width, height, is_cut) in [(80, 24, false), (32, 8, true)] {
            let surface = Surface::Edit(View {
                editor: &editor,
                revision: "",
                busy: false,
            });
            let area = Rect::new(0, 0, width, height);
            assert_eq!(check_is_cut(&surface, area), is_cut);
            let all = approval_rows(&editor, width, height).join("\n");
            assert_eq!(all.contains("The check does not fit"), is_cut, "{all}");
        }
    }

    #[test]
    fn a_command_that_does_not_fit_cannot_be_approved() {
        let area = |width, height| Rect::new(0, 0, width, height);
        let cut = |editor: &Editor, width, height| {
            let view = View {
                editor,
                revision: "",
                busy: false,
            };
            check_is_cut(&Surface::Edit(view), area(width, height))
        };
        let mut seen = [0, 0];
        for length in [1, 26, 27, 52, 53, 78, 200, 400] {
            // No two parts of it are the same, so nothing can stand for something else.
            let command: String = (0..length)
                .map(|n| char::from(33 + (n * 7 % 90) as u8))
                .collect();
            for files in [&["none"][..], &["src/routes.rs"]] {
                let editor = approval_with(Some(&command), files);
                for width in [32, 33, 40, 60, 80, 120] {
                    for height in 8..=30 {
                        let rows = approval_rows(&editor, width, height);
                        let all = rows.join("\n");
                        let is_cut = cut(&editor, width, height);
                        seen[usize::from(is_cut)] += 1;
                        let whole = rows.concat().contains(&command);
                        assert_eq!(whole, !is_cut, "{width}x{height}\n{all}");
                        assert_eq!(
                            all.contains("Enter Approve"),
                            !is_cut,
                            "{width}x{height}\n{all}"
                        );
                        assert_eq!(
                            all.contains("does not fit"),
                            is_cut,
                            "{width}x{height}\n{all}"
                        );
                        assert_eq!(all.contains("Warning: "), files != ["none"], "{all}");
                    }
                }
            }
        }
        assert!(seen.iter().all(|times| *times > 50), "{seen:?}");
        // The largest that fits the smallest window, with and without a shared file.
        for (length, files) in [(52, &["none"][..]), (26, &["src/routes.rs"])] {
            let fits = approval_with(Some(&"x".repeat(length)), files);
            assert!(!cut(&fits, 32, 8), "{length}");
            let cut_there = approval_with(Some(&"x".repeat(length + 1)), files);
            assert!(
                cut(&cut_there, 32, 8) && !cut(&cut_there, 80, 24),
                "{length}"
            );
            assert_eq!(approval_rows(&cut_there, 32, 8)[6], "Esc Back");
        }
        // Spaces that nobody could see at the end of a row are not shown as if they were none.
        let spaces = approval_with(Some(&format!("a{}b", " ".repeat(200))), &["none"]);
        assert!(cut(&spaces, 80, 24));
        // It is about the approval only: Enter still edits and opens rows.
        assert!(!cut(&structured_editor(), 32, 8));
    }

    #[test]
    fn a_shared_file_stops_no_approval_and_a_plan_without_one_shows_no_warning() {
        let enter = InputKey {
            code: InputCode::Enter,
            ctrl: false,
            alt: false,
            shift: false,
            super_key: false,
            other: false,
        };
        assert!(matches!(
            approval(&["src/routes.rs"]).key(enter),
            talaria_app::hivecode_plan::Decision::Approve
        ));
        let clean = approval_rows(&approval(&["none"]), 80, 24).join("\n");
        assert!(!clean.contains("Warning"), "{clean}");
    }
}
