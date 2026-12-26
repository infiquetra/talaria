use super::{put, status};
use crate::{
    theme::surfaces::ViewStyles,
    work_map::{Card, Map, split},
    workflow_view::{WorkflowTheme, workflow_block},
};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Modifier,
    text::{Line, Span},
    widgets::{Paragraph, Widget, Wrap},
};
use talaria_app::hivecode_plan::{PlanGraph, View};
use talaria_core::{text::sanitize, work_map::Row};
use talaria_workflow::hivecode_plan::HivecodePlan;
use unicode_width::UnicodeWidthStr;

pub(super) struct Layout {
    header: Rect,
    branches: Rect,
    inspector: Option<Rect>,
    footer: Rect,
}

impl Layout {
    pub(super) fn new(area: Rect) -> Self {
        // A map needs seven lines for its frame, breadcrumb, card and overflow hints.
        let spare = area.height - 7;
        let footer_height = spare.min(if area.width < 60 { 3 } else { 2 });
        let header_height = (spare - footer_height).min(2);
        let header = Rect::new(area.x, area.y, area.width, header_height);
        let footer = Rect::new(
            area.x,
            area.bottom() - footer_height,
            area.width,
            footer_height,
        );
        let panels = Rect::new(
            area.x,
            header.bottom(),
            area.width,
            footer.y - header.bottom(),
        );
        let (branches, inspector) = if let Some((map, inspector)) = split(panels, 28) {
            (map, Some(inspector))
        } else if panels.height >= 22 {
            let height = (panels.height / 2).min(16);
            let top = Rect::new(panels.x, panels.y, panels.width, panels.height - height);
            (
                top,
                Some(Rect::new(panels.x, top.bottom(), panels.width, height)),
            )
        } else {
            (panels, None)
        };
        Self {
            header,
            branches,
            inspector,
            footer,
        }
    }

    pub(super) fn map<'a>(&self, graph: &'a PlanGraph) -> Map<'a, Row> {
        Map::from_work(self.branches, graph)
    }
}

pub(super) fn draw(
    view: &View<'_>,
    graph: &PlanGraph,
    area: Rect,
    buf: &mut Buffer,
    theme: &WorkflowTheme,
    styles: &ViewStyles,
) {
    let layout = Layout::new(area);
    let plan = view.editor.plan();
    put(
        layout.header,
        0,
        &format!("Hyper graph · {}", plan.name),
        theme.normal,
        buf,
    );
    let (status, style) = status(view, theme);
    put(layout.header, 1, status, style, buf);

    let cards = styles.plan_cards();
    let legend = Line::from(vec![
        Span::styled("Assignment", cards.assignment),
        Span::raw("   "),
        Span::styled("⋈ Join", cards.join),
        Span::raw("   "),
        Span::styled("↗ Reference", cards.reference),
    ]);
    if layout.header.height >= 2
        && status.width() + 2 + legend.width() <= usize::from(layout.header.width)
    {
        let line = Rect::new(layout.header.x, layout.header.y + 1, layout.header.width, 1);
        legend.right_aligned().render(line, buf);
    }
    let selected = graph.selected();
    layout.map(graph).draw_tree(
        |index, row| {
            let piece = graph.piece(row);
            let joins = piece.parents.len() > 1 && !row.is_reference;
            let selected = index == selected;
            let style = if selected {
                cards.focused
            } else if row.piece == 0 {
                theme.normal
            } else if row.is_reference {
                cards.reference
            } else if joins {
                cards.join
            } else {
                cards.assignment
            };
            let mut card = Card::of(piece, row, selected, style);
            if joins {
                card.status.insert_str(0, "⋈ ");
            }
            card
        },
        None,
        theme,
        Some(styles),
        buf,
    );
    let focused = graph.focused();
    if let Some(panel) = layout.inspector {
        inspector(plan, &focused, panel, buf, theme, styles);
    }
    let footer = layout.footer;
    let right = if focused.is_reference {
        "original"
    } else {
        "expand/child"
    };
    if footer.width >= 60 && footer.height >= 2 {
        put(
            footer,
            0,
            &format!("↑↓ select at level  ← fold/parent  → {right}"),
            theme.muted,
            buf,
        );
        put(
            footer,
            1,
            "G/Enter Editor  Ctrl+S Save  Ctrl+A Approve  Esc Chat",
            theme.muted,
            buf,
        );
    } else {
        put(footer, 0, "G/Enter Editor  Esc Chat", theme.muted, buf);
        put(
            footer,
            1,
            if focused.is_reference {
                "↑↓ Level  ← Parent  → Original"
            } else {
                "↑↓ Level  ← Fold/Up  → Expand"
            },
            theme.muted,
            buf,
        );
        put(footer, 2, "Ctrl+S Save  Ctrl+A Approve", theme.muted, buf);
    }
}

fn inspector(
    plan: &HivecodePlan,
    row: &Row,
    area: Rect,
    buf: &mut Buffer,
    theme: &WorkflowTheme,
    styles: &ViewStyles,
) {
    let block = workflow_block(" Inspector ", theme, Some(styles)).border_style(theme.muted);
    let inner = block.inner(area);
    block.render(area, buf);
    let inner = Rect::new(inner.x + 1, inner.y, inner.width - 2, inner.height);
    let bold = theme.normal.add_modifier(Modifier::BOLD);
    if row.piece == 0 {
        put(inner, 0, &plan.name, bold, buf);
        put(
            inner,
            1,
            &format!("{} assignments", plan.nodes.len()),
            theme.muted,
            buf,
        );
        let description = Rect::new(
            inner.x,
            inner.y + 3,
            inner.width,
            inner.height.saturating_sub(3),
        );
        paragraph("Description", &plan.description, description, theme, buf);
        return;
    }
    let node = &plan.nodes[row.piece - 1];
    put(inner, 0, &node.title, bold, buf);
    let kind = if row.is_reference {
        "Reference"
    } else {
        "Assignment"
    };
    put(inner, 1, &format!("{kind} · {}", node.id), theme.muted, buf);
    let deps = if node.depends_on.is_empty() {
        "None".into()
    } else {
        plan.dependencies(node)
    };
    let tools = node.toolsets.join(", ");
    let mut fields = vec![
        ("Model", node.model.as_str()),
        ("Provider", &node.provider),
        ("Effort", &node.effort),
        ("Tools", &tools),
    ];
    let roomy = inner.height >= 12;
    if !roomy {
        fields.push(("Depends on", &deps));
    }
    let mut y = if roomy { 3 } else { 2 };
    for (label, value) in fields {
        put(inner, y, label, theme.muted, buf);
        put(
            Rect::new(inner.x + 11, inner.y, inner.width - 11, inner.height),
            y,
            value,
            theme.normal,
            buf,
        );
        y += 1;
    }
    if roomy {
        let area = Rect::new(inner.x, inner.y + y, inner.width, 4);
        y += paragraph("Depends on", &deps, area, theme, buf);
    }
    let remaining = inner.height.saturating_sub(y);
    let prompt_height = remaining / 2;
    let prompt = Rect::new(inner.x, inner.y + y, inner.width, prompt_height);
    let used = paragraph("Prompt", &node.prompt, prompt, theme, buf);
    let result = Rect::new(inner.x, prompt.y + used, inner.width, remaining - used);
    paragraph("Expected result", &node.expected_result, result, theme, buf);
}

fn paragraph(label: &str, value: &str, area: Rect, theme: &WorkflowTheme, buf: &mut Buffer) -> u16 {
    if area.height == 0 {
        return 0;
    }
    let mut lines = value
        .lines()
        .take(usize::from(area.height))
        .map(|line| Line::styled(sanitize(line).into_owned(), theme.normal))
        .collect::<Vec<_>>();
    if lines.is_empty() {
        lines.push(Line::default());
    }
    lines[0]
        .spans
        .insert(0, Span::styled(format!("{label}  "), theme.muted));
    let paragraph = Paragraph::new(lines).wrap(Wrap { trim: false });
    let used = paragraph
        .line_count(area.width)
        .min(usize::from(area.height)) as u16;
    paragraph.render(area, buf);
    used
}
