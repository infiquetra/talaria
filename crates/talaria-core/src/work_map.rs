//! Pieces of work as a map of branches: which cards it has, what is folded and where the focus is.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

/// One piece of work and what its card says.
pub struct Piece<K> {
    pub key: K,
    pub title: String,
    pub state: String,
    /// A last line, such as who does the work. An empty one is not drawn.
    pub foot: String,
    /// What this piece came from or needs. A key that is not on the map is ignored.
    pub parents: Vec<K>,
    /// Added in the step the map shows.
    pub is_new: bool,
}

/// One card. A piece with several parents has one expandable card, plus a
/// reference card on every other incoming branch.
#[derive(Clone, Copy)]
pub struct Row {
    /// The number of the piece. The root is zero and the rest follow in the given order.
    pub piece: usize,
    pub depth: usize,
    pub is_reference: bool,
    pub collapsed: bool,
    parent: Option<usize>,
    index: usize,
}

pub struct WorkMap<K> {
    pieces: Vec<Piece<K>>,
    all: Vec<Row>,
    visible: Vec<Row>,
    selected: usize,
}

impl<K> WorkMap<K> {
    /// A piece without a parent on the map hangs under the root.
    pub fn new(root: Piece<K>, rest: impl IntoIterator<Item = Piece<K>>, focus: usize) -> Self
    where
        K: Eq + Hash,
    {
        let pieces: Vec<_> = std::iter::once(root).chain(rest).collect();
        let numbers: HashMap<_, _> = pieces
            .iter()
            .enumerate()
            .map(|(i, piece)| (&piece.key, i))
            .collect();
        let mut children = vec![Vec::new(); pieces.len()];
        for (i, piece) in pieces.iter().enumerate().skip(1) {
            let mut parents = HashSet::new();
            for key in &piece.parents {
                if let Some(&parent) = numbers.get(key)
                    && parents.insert(parent)
                {
                    children[parent].push(i);
                }
            }
            if parents.is_empty() {
                children[0].push(i);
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
            while let Some((piece, parent, depth)) = stack.pop() {
                let index = all.len();
                let is_reference = visited[piece];
                all.push(Row {
                    piece,
                    parent,
                    depth,
                    is_reference,
                    collapsed: false,
                    index,
                });
                if !is_reference {
                    visited[piece] = true;
                    stack.extend(
                        children[piece]
                            .iter()
                            .rev()
                            .map(|&child| (child, Some(index), depth + 1)),
                    );
                }
            }
        }
        let selected = all.iter().position(|row| row.piece == focus).unwrap_or(0);
        Self {
            pieces,
            visible: all.clone(),
            all,
            selected,
        }
    }

    /// The cards that no folded branch hides, each branch from its top down.
    pub fn rows(&self) -> &[Row] {
        &self.visible
    }
    pub fn selected(&self) -> usize {
        self.selected
    }
    pub fn focused(&self) -> Row {
        self.visible[self.selected]
    }
    pub fn piece(&self, row: &Row) -> &Piece<K> {
        &self.pieces[row.piece]
    }

    pub fn select(&mut self, row: usize) {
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

    /// Step to the next card up or down at the same depth.
    pub fn vertical(&mut self, down: bool) {
        let depth = self.focused().depth;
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

    /// Fold or unfold the focused branch, or step along it when there is nothing to fold.
    pub fn horizontal(&mut self, right: bool) {
        if !self.fold(!right) {
            self.step(right);
        }
    }

    /// Fold or unfold the focused branch. False when that changes nothing.
    pub fn fold(&mut self, collapsed: bool) -> bool {
        let row = self.focused();
        let has_children = self
            .all
            .get(row.index + 1)
            .is_some_and(|next| next.parent == Some(row.index));
        if !has_children || row.collapsed == collapsed {
            return false;
        }
        self.all[row.index].collapsed = collapsed;
        self.rebuild(row.index);
        true
    }

    /// Step left to the parent or right to the first child. A step right from a
    /// reference goes to the card it stands for and unfolds whatever hides it.
    pub fn step(&mut self, right: bool) {
        let row = self.focused();
        if right && row.is_reference {
            if let Some(index) = self
                .all
                .iter()
                .position(|other| other.piece == row.piece && !other.is_reference)
            {
                let mut parent = self.all[index].parent;
                while let Some(i) = parent {
                    self.all[i].collapsed = false;
                    parent = self.all[i].parent;
                }
                self.rebuild(index);
            }
        } else if right {
            if self
                .visible
                .get(self.selected + 1)
                .is_some_and(|next| next.parent == Some(row.index))
            {
                self.selected += 1;
            }
        } else if let Some(i) = self.visible[..self.selected]
            .iter()
            .rposition(|other| Some(other.index) == row.parent)
        {
            self.selected = i;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(key: &'static str, parents: &[&'static str]) -> Piece<&'static str> {
        Piece {
            key,
            title: key.to_uppercase(),
            state: "working".into(),
            foot: "heron".into(),
            parents: parents.to_vec(),
            is_new: false,
        }
    }

    /// A join under two pieces, and work that follows it.
    fn joined() -> WorkMap<&'static str> {
        WorkMap::new(
            piece("goal", &[]),
            [
                piece("left", &["goal"]),
                piece("right", &["goal"]),
                piece("join", &["left", "right"]),
                piece("after", &["join"]),
            ],
            0,
        )
    }

    /// Every visible card, with `>` on the focus, `+` on a fold and `*` on a reference.
    fn cards(map: &WorkMap<&'static str>) -> Vec<String> {
        map.rows()
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let focus = if i == map.selected() { ">" } else { "" };
                let fold = if row.collapsed { "+" } else { "" };
                let reference = if row.is_reference { "*" } else { "" };
                format!(
                    "{}{focus}{fold}{reference}{}",
                    row.depth,
                    map.piece(row).key
                )
            })
            .collect()
    }

    #[test]
    fn a_second_parent_gets_a_reference_card_without_a_branch_of_its_own() {
        let map = joined();
        assert_eq!(
            cards(&map),
            ["0>goal", "1left", "2join", "3after", "1right", "2*join"]
        );
    }

    #[test]
    fn steps_move_in_four_directions_without_folding() {
        let mut map = joined();
        for (key, focus) in [
            ('→', "left"),
            ('↓', "right"),
            ('↓', "right"),
            ('→', "join"),
            ('↑', "join"),
            ('→', "after"),
            ('→', "after"),
            ('←', "join"),
            ('←', "left"),
            ('↑', "left"),
            ('←', "goal"),
            ('←', "goal"),
        ] {
            match key {
                '→' => map.step(true),
                '←' => map.step(false),
                _ => map.vertical(key == '↓'),
            }
            assert_eq!(map.piece(&map.focused()).key, focus, "after {key}");
        }
        assert_eq!(map.rows().len(), 6);
    }

    #[test]
    fn a_step_right_from_a_reference_unfolds_what_hides_its_card() {
        let mut map = joined();
        map.step(true);
        assert!(map.fold(true) && !map.fold(true));
        assert_eq!(cards(&map), ["0goal", "1>+left", "1right", "2*join"]);
        map.step(true);
        assert_eq!(map.selected(), 1, "a folded branch has no child to step to");
        map.vertical(true);
        map.step(true);
        assert!(!map.fold(true), "a reference has no branch to fold");
        map.step(true);
        assert_eq!(
            cards(&map),
            ["0goal", "1left", "2>join", "3after", "1right", "2*join"]
        );
    }

    #[test]
    fn left_and_right_fold_before_they_step() {
        let mut map = joined();
        map.select(2);
        map.horizontal(false);
        assert_eq!(cards(&map)[2], "2>+join");
        map.horizontal(false);
        assert_eq!(cards(&map)[1], "1>left");
        map.select(2);
        map.horizontal(true);
        assert_eq!(cards(&map)[2..4], ["2>join", "3after"]);
        map.horizontal(true);
        assert_eq!(cards(&map)[3], "3>after");
    }

    #[test]
    fn pieces_without_a_way_to_the_root_hang_under_it() {
        let map = WorkMap::new(
            piece("goal", &[]),
            [
                piece("lost", &["gone"]),
                piece("a", &["b"]),
                piece("b", &["a", "a"]),
            ],
            2,
        );
        assert_eq!(cards(&map), ["0goal", "1lost", "1>a", "2b", "3*a"]);
    }
}
