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
use talaria_core::{
    round_map::{self, Fit, Place, RoundMap},
    work_map::{Piece, Row, WorkMap},
};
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
    /// Other cards whose lines converge on this one.
    joins: Vec<usize>,
    /// The card right below, joined to this one without being a step from it.
    below: Option<usize>,
    /// Another card's lines converge from here.
    joined: bool,
    level: u16,
    lane: usize,
}

/// Graph coordinates are derived from the visible hierarchy once per input or draw.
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
    /// A line to a card that is scrolled away runs on to the edge.
    open_ends: bool,
}

/// Names the columns when each one is a step of the work, not only a level of the tree.
#[derive(Clone, Copy)]
pub struct Steps<'a> {
    /// One heading for each column. They take the place of the path to the focused card.
    pub headings: &'a [String],
    /// The column of the step the map shows.
    pub now: Option<usize>,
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
        Self::from_parents(panel, rows, Some(work.selected()), round_card(panel))
    }
}

impl<'a> Map<'a, round_map::Card> {
    /// How many columns and lanes of a round map can be seen at once.
    pub fn fit(panel: Rect) -> Fit {
        let canvas = canvas(panel);
        Fit {
            columns: usize::from(columns(canvas, round_card(panel)).max(1)),
            lanes: usize::from((canvas.height + 1) / ROW_PITCH),
        }
    }

    pub fn from_rounds(panel: Rect, map: &'a RoundMap, selected: Option<usize>) -> Self {
        let mut nodes: Vec<_> = map
            .cards
            .iter()
            .map(|card| Node {
                key: card,
                parent: card.parent,
                children: card.children.clone(),
                joins: card.joins.clone(),
                below: None,
                joined: false,
                level: u16::try_from(card.column).unwrap_or(u16::MAX),
                lane: card.lane,
            })
            .collect();
        for card in &map.cards {
            for &source in &card.joins {
                nodes[source].joined = true;
            }
        }
        if let Some(goal) = map.find(Place::Goal) {
            nodes[goal].below = map.find(Place::Root);
        }
        let levels = u16::try_from(map.columns.len()).unwrap_or(u16::MAX);
        Self {
            open_ends: true,
            ..Self::placed(panel, nodes, map.lanes, levels, selected, round_card(panel))
        }
    }
}

/// Fit two connected cards even in a 32-column split.
fn round_card(panel: Rect) -> u16 {
    (panel.width.saturating_sub(8) / 2).min(19)
}

fn canvas(panel: Rect) -> Rect {
    let inner = Block::bordered().inner(panel);
    Rect::new(
        inner.x + 1,
        inner.y + 1,
        inner.width.saturating_sub(2),
        inner.height.saturating_sub(2),
    )
}

/// How many cards of this width fit beside each other.
fn columns(canvas: Rect, min_card_width: u16) -> u16 {
    (canvas.width + COLUMN_GAP) / (min_card_width + COLUMN_GAP)
}

impl<'a, K> Map<'a, K> {
    /// Each item is a distinct visible row and the index of its parent in this traversal.
    /// Each leaf owns a lane and every ancestor sits at the center of its descendant lanes.
    pub fn from_parents(
        panel: Rect,
        parents: impl ExactSizeIterator<Item = (&'a K, Option<usize>)>,
        selected: Option<usize>,
        min_card_width: u16,
    ) -> Self {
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
                joins: Vec::new(),
                below: None,
                joined: false,
                level,
                lane: 0,
            });
        }
        let mut lanes = 0;
        let mut leaves = vec![(usize::MAX, 0); nodes.len()];
        for (node, leaves) in nodes.iter().zip(&mut leaves) {
            if node.children.is_empty() {
                *leaves = (lanes, lanes);
                lanes += 1;
            }
        }
        for index in (0..nodes.len()).rev() {
            let (first, last) = leaves[index];
            nodes[index].lane = first + (last - first) / 2;
            if let Some(parent) = nodes[index].parent {
                let leaves = &mut leaves[parent];
                *leaves = (leaves.0.min(first), leaves.1.max(last));
            }
        }
        let levels = nodes
            .iter()
            .map(|node| node.level)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        Self::placed(panel, nodes, lanes, levels, selected, min_card_width)
    }

    /// Choose the part of the map that shows the focused card and what it came from.
    fn placed(
        panel: Rect,
        nodes: Vec<Node<'a, K>>,
        lanes: usize,
        levels: u16,
        selected: Option<usize>,
        min_card_width: u16,
    ) -> Self {
        let canvas = canvas(panel);
        let level_count = columns(canvas, min_card_width).clamp(1, levels);
        let lane_count = usize::from((canvas.height + 1) / ROW_PITCH);
        let focus = selected.and_then(|index| nodes.get(index));
        let first_level = focus.map_or(0, |node| {
            node.level
                .saturating_sub(level_count.saturating_sub(2))
                .min(levels - level_count)
        });
        let first_lane = focus.map_or(0, |node| {
            node.lane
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
            open_ends: false,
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
            self.y(node.lane)?,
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

    pub fn card_width(&self) -> u16 {
        self.card_width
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
                        node.lane < selected.lane
                    } else {
                        node.lane > selected.lane
                    }
            })
            .min_by_key(|(_, node)| node.lane.abs_diff(selected.lane))
            .map(|(index, _)| index)
    }
}

#[derive(Default)]
pub struct Card {
    pub label: String,
    pub status: String,
    /// Drawn into the lower border unless it is empty.
    pub foot: String,
    /// What the card says beside its state, longest first. The first that fits is drawn.
    pub marks: Vec<String>,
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
        self.lines().draw(theme.muted, styles, buf);
        for (index, node) in self.nodes.iter().enumerate() {
            if let Some(area) = self.card_rect(node) {
                self.draw_card(card(index, node.key), node, area, theme, styles, buf);
            }
        }
        for node in &self.nodes {
            if let Some(below) = node.below
                && let Some(upper) = self.card_rect(node)
                && let Some(lower) = self.card_rect(&self.nodes[below])
            {
                draw_link(upper, lower, theme, styles, buf);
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
            let style = if Some(usize::from(level)) == steps.now {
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
        let used = clean(&card.status, inner.width).width() + 3;
        let mark = card
            .marks
            .iter()
            .find(|mark| used + mark.width() <= usize::from(inner.width));
        if let Some(mark) = mark {
            let width = mark.width() as u16;
            let area = Rect::new(inner.right() - 1 - width, inner.y, width, 1);
            put(area, 0, mark, card.detail.add_modifier(Modifier::BOLD), buf);
        }
        let shown = |level: u16| self.open_ends || self.x(level).is_some();
        if node.parent.is_some() && shown(node.level - 1) {
            set(buf, area.x, area.y + 1, left, card.border, styles);
        }
        if node.joined || !node.children.is_empty() && shown(node.level.saturating_add(1)) {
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

    /// The columns the lines between two cards run through: from after the first card to before
    /// the second. A card that is scrolled away ends at the edge of the map, or has no line.
    fn gap(&self, from: u16, to: u16) -> Option<(u16, u16)> {
        let start = match self.x(from) {
            Some(x) => x + self.card_width,
            None if self.open_ends && from < self.first_level => self.canvas.x,
            None => return None,
        };
        let end = match self.x(to) {
            Some(x) => x,
            None if self.open_ends && to > self.first_level => self.canvas.right(),
            None => return None,
        };
        Some((start, end))
    }

    fn lines(&self) -> Lines {
        let mut lines = Lines::new(self.canvas);
        // A panel too low for a card shows none, so there is nothing to join.
        if self.lane_count == 0 {
            return lines;
        }
        for node in &self.nodes {
            let near = self.x(node.level).map(|x| x + self.card_width + 1);
            let mut ends = (node.lane, node.lane);
            for child in node.children.iter().map(|&index| &self.nodes[index]) {
                let Some((start, end)) = self.gap(node.level, child.level) else {
                    continue;
                };
                ends = (ends.0.min(child.lane), ends.1.max(child.lane));
                let row = self.y(child.lane).map(|y| y + 1);
                if let Some(rail) = near {
                    if let Some(y) = self.y(node.lane).map(|y| y + 1) {
                        lines.across(start, rail, y);
                        lines.add(rail, y, WEST);
                    }
                    if let Some(y) = row {
                        lines.add(rail, y, EAST);
                        lines.across(rail + 1, end, y);
                    }
                } else if let Some(y) = row {
                    lines.across(start, end, y);
                }
            }
            if let Some(rail) = near {
                self.upright(rail, ends, &mut lines);
            }
            // The other cards it comes from meet in a rail of their own, right before it.
            let far = self.x(node.level).and_then(|x| x.checked_sub(2));
            let mut ends = (node.lane, node.lane);
            for source in node.joins.iter().map(|&index| &self.nodes[index]) {
                let Some((start, end)) = self.gap(source.level, node.level) else {
                    continue;
                };
                ends = (ends.0.min(source.lane), ends.1.max(source.lane));
                if let Some(y) = self.y(source.lane).map(|y| y + 1) {
                    lines.across(start, far.unwrap_or(end), y);
                    if let Some(rail) = far {
                        lines.add(rail, y, WEST);
                    }
                }
            }
            if let Some(rail) = far {
                self.upright(rail, ends, &mut lines);
            }
        }
        lines
    }

    /// A line down between two lanes, as far as the map shows them.
    fn upright(&self, x: u16, (first, last): (usize, usize), lines: &mut Lines) {
        let end = self.first_lane + self.lane_count;
        if first == last || last < self.first_lane || first >= end {
            return;
        }
        let top = self.y(first).map(|y| y + 1);
        let bottom = self.y(last).map(|y| y + 1);
        let from = top.map_or(self.canvas.y, |y| y + 1);
        // To where the line of the next lane would be.
        let below = self.canvas.y + 1 + self.lane_count as u16 * ROW_PITCH;
        for y in from..bottom.unwrap_or(below.min(self.canvas.bottom())) {
            lines.add(x, y, NORTH | SOUTH);
        }
        if let Some(y) = top {
            lines.add(x, y, SOUTH);
        }
        if let Some(y) = bottom {
            lines.add(x, y, NORTH);
        }
    }
}

/// Join a card to the one right below it, where the title of the lower one leaves room.
fn draw_link(
    upper: Rect,
    lower: Rect,
    theme: &WorkflowTheme,
    styles: Option<&ViewStyles>,
    buf: &mut Buffer,
) {
    if upper.width < 4 {
        return;
    }
    let x = upper.right() - 3;
    let symbol = |glyph| styles.map_or(glyph, |view| view.border_symbol(glyph));
    let line = symbol("─");
    for (y, light, heavy) in [(upper.bottom() - 1, "┬", "┯"), (lower.y, "┴", "┷")] {
        let cell = &mut buf[(x, y)];
        if cell.symbol() == line {
            cell.set_symbol(symbol(light));
        } else if cell.symbol() == "━" {
            cell.set_symbol(heavy);
        }
    }
    for y in upper.bottom()..lower.y {
        set(buf, x, y, "│", theme.muted, styles);
    }
}

const NORTH: u8 = 1;
const EAST: u8 = 2;
const SOUTH: u8 = 4;
const WEST: u8 = 8;

/// The lines between the cards, as the sides that each cell reaches. Lines that meet join up,
/// whatever order they are added in.
struct Lines {
    area: Rect,
    sides: Vec<u8>,
}

impl Lines {
    fn new(area: Rect) -> Self {
        Self {
            area,
            sides: vec![0; usize::from(area.width) * usize::from(area.height)],
        }
    }

    fn add(&mut self, x: u16, y: u16, sides: u8) {
        if self.area.contains(Position::new(x, y)) {
            let (column, row) = (x - self.area.x, y - self.area.y);
            self.sides[usize::from(row) * usize::from(self.area.width) + usize::from(column)] |=
                sides;
        }
    }

    fn across(&mut self, from: u16, to: u16, y: u16) {
        for x in from..to {
            self.add(x, y, EAST | WEST);
        }
    }

    fn draw(&self, style: Style, styles: Option<&ViewStyles>, buf: &mut Buffer) {
        const GLYPHS: [&str; 16] = [
            "", "│", "─", "└", "│", "│", "┌", "├", "─", "┘", "─", "┴", "┐", "┤", "┬", "┼",
        ];
        for (index, sides) in self
            .sides
            .iter()
            .enumerate()
            .filter(|(_, sides)| **sides != 0)
        {
            let width = usize::from(self.area.width);
            let x = self.area.x + (index % width) as u16;
            let y = self.area.y + (index / width) as u16;
            set(buf, x, y, GLYPHS[usize::from(*sides)], style, styles);
        }
    }
}

fn set(buf: &mut Buffer, x: u16, y: u16, glyph: &str, style: Style, styles: Option<&ViewStyles>) {
    let glyph = styles.map_or(glyph, |view| view.border_symbol(glyph));
    buf[(x, y)].set_symbol(glyph).set_style(style);
}
