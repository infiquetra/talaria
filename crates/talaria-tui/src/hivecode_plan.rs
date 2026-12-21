//! The plan review surface inside the normal session.

mod graph;

use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
    text::Line,
    widgets::{Block, Widget},
};
use talaria_app::hivecode_plan::{Confirmation, Editor, Mode, PlanGraph, Surface, View};
use talaria_core::text::sanitize;
use talaria_workflow::hivecode_plan::HivecodePlan;
use unicode_segmentation::UnicodeSegmentation;

use crate::{
    checklist::cut_to_width,
    composer::wrap::{display_cluster, display_width, wrap},
    live::LiveSection,
    theme::surfaces::{ViewStyles, tokens},
    workflow_view::WorkflowTheme,
};

const MIN_WIDTH: u16 = 32;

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
            " ↑↓ Choose  Enter Select  C/P/G  Esc Chat "
        } else {
            " ↑↓ · Enter · C/P/G · Esc "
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
                "[C] Auto-plan in chat",
                "Discuss edits or approve the plan in chat.",
                "Discuss or approve.",
            ),
            (
                Mode::Editor,
                "[P] Open populated planner",
                "Edit models, providers, prompts and budgets.",
                "Edit assignments.",
            ),
            (
                Mode::Graph,
                "[G] Dependency graph",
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

fn body(area: Rect) -> Rect {
    Rect::new(area.x + 1, area.y, area.width - 2, area.height)
}

fn active_graph(editor: &Editor) -> Option<&PlanGraph> {
    editor
        .graph()
        .filter(|_| editor.confirmation().is_none() && editor.edit().is_none())
}

/// Keep at least seven rows for editing and for the graph's branch map.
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
    } else {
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
        if let Some(graph) = active_graph(view.editor) {
            graph::draw(view, graph, content, buf, &theme, styles);
            None
        } else {
            draw_editor(view, content, buf, &theme)
        }
    };
    styles.finish(area, buf, tokens::LIST_BACKGROUND, true);
    cursor
}

fn draw_editor(
    view: &View<'_>,
    area: Rect,
    buf: &mut Buffer,
    theme: &WorkflowTheme,
) -> Option<(u16, u16)> {
    let editor = view.editor;
    let plan = editor.plan();
    let title = format!("Hyper planner · {}", plan.name);
    put(area, 0, &title, theme.normal, buf);

    if let Some(confirmation) = editor.confirmation() {
        match confirmation {
            Confirmation::Approve => {
                put(
                    area,
                    2,
                    "Approve this saved revision for one run?",
                    theme.normal,
                    buf,
                );
                put(area, 3, "SHA-256 revision", theme.muted, buf);
                for (row, part) in view
                    .revision
                    .as_bytes()
                    .chunks(usize::from(area.width))
                    .enumerate()
                {
                    if let Ok(part) = std::str::from_utf8(part) {
                        put(area, row as u16 + 4, part, theme.normal, buf);
                    }
                }
                put(
                    area,
                    area.height - 1,
                    "Enter Approve  Esc Back",
                    theme.muted,
                    buf,
                );
            }
            Confirmation::RemoveAssignment => {
                put(area, 2, "Remove this assignment?", theme.warning, buf);
                put(
                    area,
                    3,
                    "Review dependencies before saving.",
                    theme.muted,
                    buf,
                );
                put(
                    area,
                    area.height - 1,
                    "Enter Remove  Esc Back",
                    theme.muted,
                    buf,
                );
            }
        }
        return None;
    }

    let page = editor.page();
    let section = if page == 0 {
        format!("Plan and dependencies · {} assignments", plan.nodes.len())
    } else {
        let node = &plan.nodes[page - 1];
        format!("Assignment {page}/{} · {}", plan.nodes.len(), node.title)
    };
    put(area, 1, &section, theme.muted, buf);

    if let Some((text, caret)) = editor.edit()
        && let Some(field) = editor.field()
    {
        put(area, 2, field.label(), theme.selected, buf);
        if let Some(hint) = field.hint() {
            put(area, area.height - 2, hint, theme.muted, buf);
        }
        let hint = if field.multiline() {
            "Tab Apply  Enter ↵  Esc Cancel"
        } else {
            "Enter Apply  Esc Cancel"
        };
        put(area, area.height - 1, hint, theme.muted, buf);
        let field_area = Rect::new(area.x, area.y + 3, area.width, area.height - 5);
        return Some(draw_text(text, caret, field_area, buf, theme.normal));
    }

    let space = usize::from(area.height - 6);
    let fields = editor.fields();
    let rows = fields.len() + if page == 0 { plan.nodes.len() } else { 0 };
    let first = editor.selected().saturating_sub(space - 1);
    for (visible, row) in (first..rows).take(space).enumerate() {
        let line = if let Some(field) = fields.get(row) {
            format!("{}  {}", field.label(), editor.value(*field))
        } else {
            let node = &plan.nodes[row - fields.len()];
            let incoming = if node.depends_on.is_empty() {
                "start".into()
            } else {
                node.depends_on.join(", ")
            };
            format!("{} ← {}   {}", node.id, incoming, node.title)
        };
        option(
            area,
            visible as u16 + 2,
            &line,
            row == editor.selected(),
            theme,
            buf,
        );
    }

    let (status, style) = status(view, theme);
    put(area, area.height - 4, status, style, buf);
    let escape = if editor.from_graph() {
        "Esc Graph"
    } else {
        "Esc Chat"
    };
    let hints = if area.width >= 43 {
        [
            "G Graph  ↑↓ Select  ←→ Nodes  Home Overview",
            "Enter Open/Edit  Ctrl+N Add  Ctrl+D Remove",
            &format!("Ctrl+S Save  Ctrl+A Approve  {escape}"),
        ]
    } else {
        [
            "↑↓ Select ←→ Nodes Enter Edit",
            "^N Add ^D Remove G Graph",
            &format!("^S Save ^A Approve {escape}"),
        ]
    };
    for (index, hint) in hints.into_iter().enumerate() {
        put(area, area.height - 3 + index as u16, hint, theme.muted, buf);
    }
    None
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

fn put(area: Rect, row: u16, text: &str, style: Style, buf: &mut Buffer) {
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

fn draw_text(text: &str, caret: usize, area: Rect, buf: &mut Buffer, style: Style) -> (u16, u16) {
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
        assert!(row(2).contains("> [C] Auto-plan in chat"));
        assert!(row(3).contains("[P] Open populated planner"));
        assert!(row(4).contains("[G] Dependency graph"));
        assert!(row(5).contains("C/P/G"));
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
}
