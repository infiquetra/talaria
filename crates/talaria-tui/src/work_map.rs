//! A map of branches: one card for each piece of work, joined to the piece it hangs under.

use crate::theme::{BorderPreset, surfaces::ViewStyles};
use crate::workflow_view::{WorkflowTheme, clean, put, workflow_block};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::Line,
    widgets::{Block, Widget},
};
use talaria_core::work_map::{Piece, Row, WorkMap};
use unicode_width::UnicodeWidthStr;

const CARD_HEIGHT: u16 = 3;
const ROW_PITCH: u16 = CARD_HEIGHT + 1;
const COLUMN_GAP: u16 = 4;
const SPLIT_WIDTH: u16 = 78;

/// A map beside its inspector, or nothing when `area` is too narrow for both.
pub fn split(area: Rect, min_inspector: u16) -> Option<(Rect, Rect)> {
    (area.width >= SPLIT_WIDTH).then(|| {
        let width = (area.width / 3).clamp(min_inspector, 47);
        let map = Rect::new(area.x, area.y, area.width - width - 1, area.height);
        let inspector = Rect::new(map.right() + 1, area.y, width, area.height);
        (map, inspector)
    })
}

struct Node<'a, K> {
    key: &'a K,
    parent: Option<usize>,
    children: Vec<usize>,
    level: u16,
    first_leaf: usize,
    last_leaf: usize,
}

impl<K> Node<'_, K> {
    fn lane(&self) -> usize {
        self.first_leaf + (self.last_leaf - self.first_leaf) / 2
    }
}

/// Graph coordinates are derived from the visible hierarchy once per input or draw.
/// Each leaf owns a lane and every ancestor sits at the center of its descendant lanes.
pub struct Map<'a, K> {
    panel: Rect,
    canvas: Rect,
    nodes: Vec<Node<'a, K>>,
    selected: Option<usize>,
    first_lane: usize,
    lanes: usize,
    lane_count: usize,
    first_level: u16,
    levels: u16,
    level_count: u16,
    card_width: u16,
    steps: Option<Steps<'a>>,
}

/// Names the columns when each one is a step of the work, not only a level of the tree.
#[derive(Clone, Copy)]
pub struct Steps<'a> {
    /// One heading for each column. They take the place of the path to the focused card.
    pub headings: &'a [String],
    /// The column of the step the map shows.
    pub now: usize,
    /// What a new card says beside its state, longest first. The first that fits is drawn.
    pub mark: &'a [&'a str],
}

impl<'a> Map<'a, Row> {
    pub fn from_work<K>(panel: Rect, work: &'a WorkMap<K>) -> Self {
        let mut ancestors = Vec::new();
        let rows = work.rows().iter().enumerate().map(|(index, row)| {
            ancestors.truncate(row.depth);
            let parent = ancestors.last().copied();
            ancestors.push(index);
            (row, parent)
        });
        // Fit two connected cards even in a 32-column split.
        let min_width = (panel.width.saturating_sub(8) / 2).min(19);
        Self::from_parents(panel, rows, Some(work.selected()), min_width)
    }
}

impl<'a, K> Map<'a, K> {
    /// Each item is a distinct visible row and the index of its parent in this traversal.
    pub fn from_parents(
        panel: Rect,
        parents: impl ExactSizeIterator<Item = (&'a K, Option<usize>)>,
        selected: Option<usize>,
        min_card_width: u16,
    ) -> Self {
        let inner = Block::bordered().inner(panel);
        let canvas = Rect::new(
            inner.x + 1,
            inner.y + 1,
            inner.width.saturating_sub(2),
            inner.height.saturating_sub(2),
        );
        let mut nodes: Vec<Node<'_, K>> = Vec::with_capacity(parents.len());
        for (index, (key, parent)) in parents.enumerate() {
            let level = if let Some(parent) = parent {
                nodes[parent].children.push(index);
                nodes[parent].level.saturating_add(1)
            } else {
                0
            };
            nodes.push(Node {
                key,
                parent,
                children: Vec::new(),
                level,
                first_leaf: usize::MAX,
                last_leaf: 0,
            });
        }
        let mut lanes = 0;
        for node in &mut nodes {
            if node.children.is_empty() {
                node.first_leaf = lanes;
                node.last_leaf = lanes;
                lanes += 1;
            }
        }
        for index in (0..nodes.len()).rev() {
            if let Some(parent) = nodes[index].parent {
                nodes[parent].first_leaf = nodes[parent].first_leaf.min(nodes[index].first_leaf);
                nodes[parent].last_leaf = nodes[parent].last_leaf.max(nodes[index].last_leaf);
            }
        }
        let levels = nodes
            .iter()
            .map(|node| node.level)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let level_count =
            ((canvas.width + COLUMN_GAP) / (min_card_width + COLUMN_GAP)).clamp(1, levels);
        let lane_count = usize::from((canvas.height + 1) / ROW_PITCH);
        let focus = selected.and_then(|index| nodes.get(index));
        let first_level = focus.map_or(0, |node| {
            node.level
                .saturating_sub(level_count.saturating_sub(2))
                .min(levels - level_count)
        });
        let first_lane = focus.map_or(0, |node| {
            node.lane()
                .saturating_sub(lane_count / 2)
                .min(lanes.saturating_sub(lane_count))
        });
        let card_width = ((canvas.width + COLUMN_GAP) / level_count - COLUMN_GAP).min(37);
        Self {
            panel,
            canvas,
            nodes,
            selected,
            first_lane,
            lanes,
            lane_count,
            first_level,
            levels,
            level_count,
            card_width,
            steps: None,
        }
    }

    pub fn with_steps(mut self, steps: Steps<'a>) -> Self {
        self.steps = Some(steps);
        self
    }

    fn x(&self, level: u16) -> Option<u16> {
        let index = level.checked_sub(self.first_level)?;
        if index >= self.level_count {
            return None;
        }
        let total = self.level_count * (self.card_width + COLUMN_GAP) - COLUMN_GAP;
        Some(
            self.canvas.x
                + (self.canvas.width - total) / 2
                + index * (self.card_width + COLUMN_GAP),
        )
    }

    fn y(&self, lane: usize) -> Option<u16> {
        let index = lane.checked_sub(self.first_lane)?;
        if index >= self.lane_count {
            return None;
        }
        Some(self.canvas.y + u16::try_from(index).ok()? * ROW_PITCH)
    }

    fn card_rect(&self, node: &Node<'_, K>) -> Option<Rect> {
        Some(Rect::new(
            self.x(node.level)?,
            self.y(node.lane())?,
            self.card_width,
            CARD_HEIGHT,
        ))
    }

    pub fn hit(&self, position: Position) -> Option<usize> {
        self.nodes.iter().position(|node| {
            self.card_rect(node)
                .is_some_and(|area| area.contains(position))
        })
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn key(&self, index: usize) -> &'a K {
        self.nodes[index].key
    }

    /// The nearest card above or below the focused one in its column.
    pub fn vertical(&self, up: bool) -> Option<usize> {
        let selected = &self.nodes[self.selected?];
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| {
                node.level == selected.level
                    && if up {
                        node.lane() < selected.lane()
                    } else {
                        node.lane() > selected.lane()
                    }
            })
            .min_by_key(|(_, node)| node.lane().abs_diff(selected.lane()))
            .map(|(index, _)| index)
    }
}

#[derive(Default)]
pub struct Card {
    pub label: String,
    pub status: String,
    /// Drawn into the lower border unless it is empty.
    pub foot: String,
    pub is_new: bool,
    pub selected: bool,
    pub collapsed: bool,
    pub base: Style,
    pub border: Style,
    pub detail: Style,
}

impl Card {
    /// The card of a piece of work in one style. A reference names the piece and leaves
    /// the rest to the card it stands for.
    pub fn of<K>(piece: &Piece<K>, row: &Row, selected: bool, style: Style) -> Self {
        let card = Self {
            label: piece.title.clone(),
            selected,
            base: style,
            border: style,
            detail: style,
            ..Self::default()
        };
        if row.is_reference {
            return Self {
                status: "↗ Reference".into(),
                ..card
            };
        }
        Self {
            status: piece.state.clone(),
            foot: piece.foot.clone(),
            is_new: piece.is_new,
            collapsed: row.collapsed,
            ..card
        }
    }
}

impl<K> Map<'_, K> {
    /// `alone` is said below the card when the map has no other.
    pub fn draw_tree(
        &self,
        card: impl Fn(usize, &K) -> Card,
        alone: Option<&str>,
        theme: &WorkflowTheme,
        styles: Option<&ViewStyles>,
        buf: &mut Buffer,
    ) {
        let block = workflow_block(" Branch map ", theme, styles).border_style(theme.muted);
        let inner = block.inner(self.panel);
        block.render(self.panel, buf);
        if let Some(steps) = self.steps {
            self.draw_headings(steps, inner, theme, buf);
        } else {
            self.draw_path(&card, inner, theme, buf);
        }
        for node in &self.nodes {
            self.draw_edges(node, theme, styles, buf);
        }
        for (index, node) in self.nodes.iter().enumerate() {
            if let Some(area) = self.card_rect(node) {
                self.draw_card(card(index, node.key), node, area, theme, styles, buf);
            }
        }
        let mut overflow = Vec::new();
        if self.first_lane > 0 {
            overflow.push("↑ more branches");
        }
        if self.first_lane + self.lane_count < self.lanes {
            overflow.push("↓ more branches");
        }
        let (left, right) = if self.steps.is_some() {
            ("← earlier", "→ later")
        } else {
            ("← parent levels", "→ deeper levels")
        };
        if self.first_level > 0 {
            overflow.push(left);
        }
        if self.first_level + self.level_count < self.levels {
            overflow.push(right);
        }
        if !overflow.is_empty() {
            put(
                inner,
                inner.height.saturating_sub(1),
                &overflow.join("  ·  "),
                theme.muted,
                buf,
            );
        } else if let Some(message) = alone.filter(|_| self.nodes.len() == 1) {
            put(
                inner,
                inner.height.saturating_sub(1),
                message,
                theme.muted,
                buf,
            );
        }
    }

    fn draw_headings(
        &self,
        steps: Steps<'_>,
        inner: Rect,
        theme: &WorkflowTheme,
        buf: &mut Buffer,
    ) {
        for (level, heading) in (0..self.levels).zip(steps.headings) {
            let Some(x) = self.x(level) else {
                continue;
            };
            let style = if usize::from(level) == steps.now {
                theme.normal.add_modifier(Modifier::BOLD)
            } else {
                theme.muted
            };
            // In line with the state on the cards below.
            let width = self.card_width.saturating_sub(2);
            let area = Rect::new(x + 2, inner.y, width, inner.height);
            put(area, 0, heading, style, buf);
        }
    }

    fn draw_path(
        &self,
        card: impl Fn(usize, &K) -> Card,
        inner: Rect,
        theme: &WorkflowTheme,
        buf: &mut Buffer,
    ) {
        let mut focus = self.selected;
        let mut path = Vec::new();
        let mut width = 0;
        let limit = usize::from(inner.width);
        while let Some(index) = focus {
            let label = card(index, self.nodes[index].key).label;
            width += label.width();
            if !path.is_empty() && width > limit {
                // Make room for the omitted ancestors without losing the focused label.
                if width - label.width() + 1 > limit && path.len() > 1 {
                    path.pop();
                }
                path.push("…".into());
                break;
            }
            path.push(label);
            width += 3; // The breadcrumb separator.
            focus = self.nodes[index].parent;
        }
        path.reverse();
        put(inner, 0, &path.join(" / "), theme.muted, buf);
    }

    fn draw_card(
        &self,
        card: Card,
        node: &Node<'_, K>,
        area: Rect,
        theme: &WorkflowTheme,
        styles: Option<&ViewStyles>,
        buf: &mut Buffer,
    ) {
        let prefix = if card.selected { "> " } else { "" };
        let fold = if card.collapsed { "▸ " } else { "" };
        let label = clean(&format!(" {prefix}{fold}{} ", card.label), area.width - 2);
        // Plan cards already reverse the whole card, including the edge junctions.
        let heavy = card.selected
            && !card.detail.add_modifier.contains(Modifier::REVERSED)
            && styles.is_none_or(|view| {
                !matches!(
                    view.border_preset(),
                    BorderPreset::Ascii | BorderPreset::None
                )
            });
        // The focused title can be reversed independently of the status and its fill.
        let body = if card.selected {
            card.detail
        } else {
            card.base
        };
        let mut block = workflow_block("", theme, styles)
            .style(body)
            .title(Line::styled(label, card.base.add_modifier(Modifier::BOLD)))
            .border_style(card.border);
        if !card.foot.is_empty() {
            let style = if card.selected {
                card.border
            } else {
                theme.muted
            };
            let foot = clean(&format!(" {} ", card.foot), area.width.saturating_sub(3));
            // The empty title keeps the foot in line with the title above it.
            block = block
                .title_bottom("")
                .title_bottom(Line::styled(foot, style));
        }
        let (left, right) = if heavy {
            block = block.border_set(ratatui::symbols::border::THICK);
            ("┨", "┠")
        } else {
            ("┤", "├")
        };
        let inner = block.inner(area);
        block.render(area, buf);
        put(inner, 0, &format!(" {}", card.status), card.detail, buf);
        if let Some(steps) = self.steps.filter(|_| card.is_new) {
            let used = clean(&card.status, inner.width).width() + 3;
            let mark = steps
                .mark
                .iter()
                .find(|mark| used + mark.width() <= usize::from(inner.width));
            if let Some(mark) = mark {
                let width = mark.width() as u16;
                let area = Rect::new(inner.right() - 1 - width, inner.y, width, 1);
                let style = card.detail.add_modifier(Modifier::BOLD);
                put(area, 0, mark, style, buf);
            }
        }
        if node.parent.is_some() && self.x(node.level - 1).is_some() {
            set(buf, area.x, area.y + 1, left, card.border, styles);
        }
        if !node.children.is_empty() && self.x(node.level.saturating_add(1)).is_some() {
            set(
                buf,
                area.right() - 1,
                area.y + 1,
                right,
                card.border,
                styles,
            );
        }
    }

    fn draw_edges(
        &self,
        node: &Node<'_, K>,
        theme: &WorkflowTheme,
        styles: Option<&ViewStyles>,
        buf: &mut Buffer,
    ) {
        let Some(left) = self.x(node.level) else {
            return;
        };
        let Some(right) = self.x(node.level.saturating_add(1)) else {
            return;
        };
        let (Some(&first), Some(&last)) = (node.children.first(), node.children.last()) else {
            return;
        };
        let start_x = left + self.card_width;
        let rail = start_x + 1;
        let lane = node.lane();
        if let Some(y) = self.y(lane) {
            set(buf, start_x, y + 1, "─", theme.muted, styles);
        }
        let lowest = self.nodes[first].lane().min(lane);
        let highest = self.nodes[last].lane().max(lane);
        let mut children = node.children.iter().peekable();
        let first_slot = self.first_lane.max(lowest);
        let last_slot = (self.first_lane + self.lane_count).min(highest + 1);
        for slot in first_slot..last_slot {
            while children
                .peek()
                .is_some_and(|&&i| self.nodes[i].lane() < slot)
            {
                children.next();
            }
            let west = slot == lane;
            let east = children
                .peek()
                .is_some_and(|&&i| self.nodes[i].lane() == slot);
            let Some(y) = self.y(slot).map(|y| y + 1) else {
                continue;
            };
            let glyph = match (slot > lowest, slot < highest, west, east) {
                (true, true, true, true) => "┼",
                (true, true, true, false) => "┤",
                (true, true, false, true) => "├",
                (true, true, false, false) => "│",
                (false, false, _, _) => "─",
                (false, true, true, true) => "┬",
                (false, true, true, false) => "┐",
                (false, true, false, _) => "┌",
                (true, false, true, true) => "┴",
                (true, false, true, false) => "┘",
                (true, false, false, _) => "└",
            };
            set(buf, rail, y, glyph, theme.muted, styles);
            if east {
                for x in rail + 1..right {
                    set(buf, x, y, "─", theme.muted, styles);
                }
            }
            if slot == self.first_lane && slot > lowest {
                for top in self.canvas.y..y {
                    set(buf, rail, top, "│", theme.muted, styles);
                }
            }
            if slot < highest {
                for bottom in y + 1..(y + ROW_PITCH).min(self.canvas.bottom()) {
                    set(buf, rail, bottom, "│", theme.muted, styles);
                }
            }
        }
    }
}

fn set(buf: &mut Buffer, x: u16, y: u16, glyph: &str, style: Style, styles: Option<&ViewStyles>) {
    let glyph = styles.map_or(glyph, |view| view.border_symbol(glyph));
    buf[(x, y)].set_symbol(glyph).set_style(style);
}
