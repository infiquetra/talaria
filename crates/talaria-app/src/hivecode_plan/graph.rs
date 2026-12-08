use super::HivecodePlan;
use std::collections::{HashMap, HashSet};

/// One occurrence in the branch map. Shared assignments have one expandable
/// card, plus a reference card on every other incoming branch.
#[derive(Clone, Copy)]
pub struct GraphRow {
    pub page: usize,
    pub depth: usize,
    pub is_reference: bool,
    pub collapsed: bool,
    parent: Option<usize>,
    index: usize,
}

pub struct PlanGraph {
    all: Vec<GraphRow>,
    visible: Vec<GraphRow>,
    selected: usize,
}

impl PlanGraph {
    pub(super) fn new(plan: &HivecodePlan, page: usize) -> Self {
        let pages: HashMap<_, _> = plan
            .nodes
            .iter()
            .enumerate()
            .map(|(i, node)| (node.id.as_str(), i + 1))
            .collect();
        let mut children = vec![Vec::new(); plan.nodes.len() + 1];
        for (i, node) in plan.nodes.iter().enumerate() {
            let mut parents = HashSet::new();
            for id in &node.depends_on {
                if let Some(&parent) = pages.get(id.as_str())
                    && parents.insert(parent)
                {
                    children[parent].push(i + 1);
                }
            }
            if parents.is_empty() {
                children[0].push(i + 1);
            }
        }
        let mut all = Vec::new();
        let mut visited = vec![false; children.len()];
        // Visiting any disconnected remainder also keeps a temporarily cyclic
        // draft inspectable while the operator repairs its dependency fields.
        for root in 0..children.len() {
            if visited[root] {
                continue;
            }
            let mut stack = vec![(root, (root != 0).then_some(0), usize::from(root != 0))];
            while let Some((page, parent, depth)) = stack.pop() {
                let index = all.len();
                let is_reference = visited[page];
                all.push(GraphRow {
                    page,
                    parent,
                    depth,
                    is_reference,
                    collapsed: false,
                    index,
                });
                if !is_reference {
                    visited[page] = true;
                    stack.extend(
                        children[page]
                            .iter()
                            .rev()
                            .map(|&child| (child, Some(index), depth + 1)),
                    );
                }
            }
        }
        let selected = all.iter().position(|row| row.page == page).unwrap_or(0);
        Self {
            visible: all.clone(),
            all,
            selected,
        }
    }

    pub fn rows(&self) -> &[GraphRow] {
        &self.visible
    }
    pub fn selected(&self) -> usize {
        self.selected
    }
    pub(super) fn page(&self) -> usize {
        self.visible[self.selected].page
    }

    pub(super) fn select(&mut self, row: usize) {
        if row < self.visible.len() {
            self.selected = row;
        }
    }

    fn rebuild(&mut self, focus: usize) {
        self.visible.clear();
        let mut folded = None;
        for &row in &self.all {
            if folded.is_some_and(|depth| row.depth > depth) {
                continue;
            }
            folded = row.collapsed.then_some(row.depth);
            if row.index == focus {
                self.selected = self.visible.len();
            }
            self.visible.push(row);
        }
    }

    pub(super) fn vertical(&mut self, down: bool) {
        let depth = self.visible[self.selected].depth;
        let target = if down {
            (self.selected + 1..self.visible.len()).find(|&i| self.visible[i].depth == depth)
        } else {
            (0..self.selected)
                .rev()
                .find(|&i| self.visible[i].depth == depth)
        };
        if let Some(i) = target {
            self.selected = i;
        }
    }

    pub(super) fn horizontal(&mut self, right: bool) {
        let row = self.visible[self.selected];
        let has_children = self
            .all
            .get(row.index + 1)
            .is_some_and(|next| next.parent == Some(row.index));
        if right && row.is_reference {
            if let Some(index) = self
                .all
                .iter()
                .position(|other| other.page == row.page && !other.is_reference)
            {
                let mut parent = self.all[index].parent;
                while let Some(i) = parent {
                    self.all[i].collapsed = false;
                    parent = self.all[i].parent;
                }
                self.rebuild(index);
            }
        } else if has_children && right == row.collapsed {
            self.all[row.index].collapsed = !row.collapsed;
            self.rebuild(row.index);
        } else if right && has_children {
            self.selected += 1;
        } else if !right
            && let Some(i) = self.visible[..self.selected]
                .iter()
                .rposition(|other| Some(other.index) == row.parent)
        {
            self.selected = i;
        }
    }
}
