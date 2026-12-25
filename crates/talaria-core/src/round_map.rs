//! Work that grows in rounds, as a map with one column for each round that added something.
//!
//! Every card owns a lane, so a line that runs along a lane never meets a card it does not end at.
//! A piece that needs several others hangs under one of them; the lines of the rest converge on it
//! when nothing is in their way, and otherwise each of them gets a card that refers to it.

use std::collections::{BTreeSet, HashMap, HashSet};

/// One piece of work. Pieces are numbered in the order they were handed out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub round: usize,
    /// The pieces it came from or needs, the one it came from first. Only a piece with a lower
    /// number counts, and without any it hangs under the root.
    pub sources: Vec<usize>,
}

/// What a card stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Place {
    /// Above the root, in the first column.
    Goal,
    Root,
    Item(usize),
}

/// How much of a map can be seen at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    pub columns: usize,
    pub lanes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Column {
    /// The first column is round zero: before anything was handed out.
    pub round: usize,
    /// How far down a chain within the round. A piece can need one of the same round.
    pub step: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub place: Place,
    pub column: usize,
    pub lane: usize,
    /// The card it hangs under.
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// The other cards whose lines converge on it.
    pub joins: Vec<usize>,
    /// Stands for a piece whose own card is on another branch.
    pub is_reference: bool,
    /// The pieces its fold hides.
    pub hidden: Vec<usize>,
}

pub struct RoundMap {
    pub cards: Vec<Card>,
    pub columns: Vec<Column>,
    pub lanes: usize,
    /// What each piece on the map came from or needs, with a hidden piece as the card that hides
    /// it.
    sources: Vec<Vec<Place>>,
}

impl RoundMap {
    pub fn new(items: &[Item], folded: &HashSet<Place>, fit: Fit) -> Self {
        let sources = sources(items);
        let (shown, within) = fold(&sources, folded);
        let mut hidden: HashMap<Place, Vec<usize>> = HashMap::new();
        for (i, fold) in within.iter().enumerate() {
            if let Some(fold) = fold {
                hidden.entry(*fold).or_default().push(i);
            }
        }
        let steps = steps(items, &sources);
        let mut columns: Vec<Column> = std::iter::once(Column { round: 0, step: 0 })
            .chain(
                (0..items.len())
                    .filter(|&i| shown[i].is_some())
                    .map(|i| steps[i]),
            )
            .collect();
        columns.sort_unstable();
        columns.dedup();
        let column = |i: usize| columns.binary_search(&steps[i]).unwrap_or(0);
        let mut plan = Plan {
            pieces: (0..items.len())
                .filter_map(|i| Some((i, column(i), shown[i].clone()?)))
                .collect(),
            joined: BTreeSet::new(),
        };
        plan.joined = plan
            .pieces
            .iter()
            .filter(|(_, _, sources)| sources.len() > 1)
            .map(|(i, _, _)| *i)
            .collect();
        // Taking a join apart moves other cards, so look again until every line that is left is
        // clear. Few maps need a second look; one that needs many gets reference cards only.
        let mut looks = 0;
        let (cards, lanes) = loop {
            let (cards, lanes) = plan.cards(&hidden);
            let blocked = blocked(&cards, lanes, fit);
            if blocked.is_empty() || plan.joined.is_empty() {
                break (cards, lanes);
            }
            looks += 1;
            if looks < 8 {
                plan.joined.retain(|piece| !blocked.contains(piece));
            } else {
                plan.joined.clear();
            }
        };
        Self {
            cards,
            columns,
            lanes,
            sources: shown.into_iter().map(Option::unwrap_or_default).collect(),
        }
    }

    /// The card of a piece itself, not one that refers to it.
    pub fn find(&self, place: Place) -> Option<usize> {
        self.cards
            .iter()
            .position(|card| card.place == place && !card.is_reference)
    }

    /// The nearest piece above or below in the same column.
    pub fn vertical(&self, from: Place, up: bool) -> Option<Place> {
        let from = &self.cards[self.find(from)?];
        let cards = self.cards.iter().filter(|card| {
            card.column == from.column
                && !card.is_reference
                && if up {
                    card.lane < from.lane
                } else {
                    card.lane > from.lane
                }
        });
        nearest(from.lane, cards)
    }

    /// What the piece came from.
    pub fn left(&self, from: Place) -> Option<Place> {
        match from {
            Place::Goal | Place::Root => None,
            Place::Item(piece) => Some(*self.sources.get(piece)?.first().unwrap_or(&Place::Root)),
        }
    }

    /// The nearest piece that came from this one or needs it, or else the nearest of the next
    /// column.
    pub fn right(&self, from: Place) -> Option<Place> {
        let at = self.find(from)?;
        let from = &self.cards[at];
        let follow = |card: &&Card| card.parent == Some(at) || card.joins.contains(&at);
        nearest(from.lane, self.cards.iter().filter(follow)).or_else(|| {
            let next = |card: &&Card| card.column == from.column + 1 && !card.is_reference;
            nearest(from.lane, self.cards.iter().filter(next))
        })
    }
}

fn nearest<'a>(lane: usize, cards: impl Iterator<Item = &'a Card>) -> Option<Place> {
    cards
        .min_by_key(|card| card.lane.abs_diff(lane))
        .map(|card| card.place)
}

fn distinct<T: PartialEq>(all: impl Iterator<Item = T>) -> Vec<T> {
    let mut kept = Vec::new();
    for one in all {
        if !kept.contains(&one) {
            kept.push(one);
        }
    }
    kept
}

fn sources(items: &[Item]) -> Vec<Vec<usize>> {
    items
        .iter()
        .enumerate()
        .map(|(i, item)| distinct(item.sources.iter().copied().filter(|s| *s < i)))
        .collect()
}

/// The fold that hides each piece, or `None` for one that is on the map.
pub fn hidden_by(items: &[Item], folded: &HashSet<Place>) -> Vec<Option<Place>> {
    fold(&sources(items), folded).1
}

/// What each piece hangs under, or `None` for one a fold hides, and the fold that hides it. A
/// piece is hidden once everything it came from or needs is in the same fold.
fn fold(
    sources: &[Vec<usize>],
    folded: &HashSet<Place>,
) -> (Vec<Option<Vec<Place>>>, Vec<Option<Place>>) {
    let mut within: Vec<Option<Place>> = Vec::new();
    let mut shown = Vec::new();
    for sources in sources {
        let mut under = distinct(
            sources
                .iter()
                .map(|&source| within[source].unwrap_or(Place::Item(source))),
        );
        if under.is_empty() {
            under.push(Place::Root);
        }
        if let [only] = under[..]
            && folded.contains(&only)
        {
            within.push(Some(only));
            shown.push(None);
        } else {
            within.push(None);
            shown.push(Some(under));
        }
    }
    (shown, within)
}

/// The column of each piece: its round, and behind everything it needs from the same round.
fn steps(items: &[Item], sources: &[Vec<usize>]) -> Vec<Column> {
    let mut steps: Vec<Column> = Vec::new();
    for (item, sources) in items.iter().zip(sources) {
        // A round is never earlier than one of its sources, whatever a file says.
        let round = sources
            .iter()
            .map(|&source| steps[source].round)
            .fold(item.round.max(1), usize::max);
        let step = sources
            .iter()
            .filter(|&&source| steps[source].round == round)
            .map(|&source| steps[source].step + 1)
            .max();
        steps.push(Column {
            round,
            step: step.unwrap_or(0),
        });
    }
    steps
}

/// The pieces a map shows, each with its column and what it hangs under, and those whose lines
/// converge.
struct Plan {
    pieces: Vec<(usize, usize, Vec<Place>)>,
    joined: BTreeSet<usize>,
}

impl Plan {
    /// Every card in its lane, and how many lanes there are. A card follows the one it hangs under.
    fn cards(&self, hidden: &HashMap<Place, Vec<usize>>) -> (Vec<Card>, usize) {
        let mut tree = Tree::default();
        tree.hang(Place::Root, 0, None);
        let mut own = HashMap::from([(Place::Root, 0)]);
        for (piece, column, sources) in &self.pieces {
            let place = Place::Item(*piece);
            let mut under: Vec<usize> = sources.iter().map(|source| own[source]).collect();
            if self.joined.contains(piece) {
                // Under the middle one the lines are shortest.
                under.sort_by(|a, b| tree.paths[*a].cmp(&tree.paths[*b]));
                let parent = under.remove((under.len() - 1) / 2);
                let card = tree.hang(place, *column, Some(parent));
                tree.cards[card].joins = under;
                own.insert(place, card);
            } else {
                own.insert(place, tree.hang(place, *column, Some(under[0])));
                for &source in &under[1..] {
                    let card = tree.hang(place, *column, Some(source));
                    tree.cards[card].is_reference = true;
                }
            }
        }
        for (place, pieces) in hidden {
            if let Some(&card) = own.get(place) {
                tree.cards[card].hidden.clone_from(pieces);
            }
        }
        tree.into_lanes()
    }
}

#[derive(Default)]
struct Tree {
    cards: Vec<Card>,
    /// The way to each card from the root, as positions among siblings. Two of them compare as the
    /// cards follow each other from top to bottom.
    paths: Vec<Vec<usize>>,
}

impl Tree {
    fn hang(&mut self, place: Place, column: usize, parent: Option<usize>) -> usize {
        let number = self.cards.len();
        let mut path = Vec::new();
        if let Some(parent) = parent {
            path.clone_from(&self.paths[parent]);
            path.push(self.cards[parent].children.len());
            self.cards[parent].children.push(number);
        }
        self.paths.push(path);
        self.cards.push(Card {
            place,
            column,
            lane: 0,
            parent,
            children: Vec::new(),
            joins: Vec::new(),
            is_reference: false,
            hidden: Vec::new(),
        });
        number
    }

    /// Give each last card of a branch its own lane, put every other card in the middle of what
    /// follows it, and add the goal.
    fn into_lanes(self) -> (Vec<Card>, usize) {
        let Self { mut cards, paths } = self;
        let mut order: Vec<usize> = (0..cards.len()).collect();
        order.sort_by(|a, b| paths[*a].cmp(&paths[*b]));
        let mut ranges = vec![(usize::MAX, 0); cards.len()];
        let mut lanes = 0;
        for card in order {
            if cards[card].children.is_empty() {
                ranges[card] = (lanes, lanes);
                lanes += 1;
            }
        }
        for card in (0..cards.len()).rev() {
            let (first, last) = ranges[card];
            cards[card].lane = first + (last - first) / 2;
            if let Some(parent) = cards[card].parent {
                let range = &mut ranges[parent];
                *range = (range.0.min(first), range.1.max(last));
            }
        }
        if cards[0].lane == 0 {
            cards.iter_mut().for_each(|card| card.lane += 1);
            lanes += 1;
        }
        let goal = Card {
            place: Place::Goal,
            column: 0,
            lane: cards[0].lane - 1,
            parent: None,
            children: Vec::new(),
            joins: Vec::new(),
            is_reference: false,
            hidden: Vec::new(),
        };
        cards.push(goal);
        (cards, lanes)
    }
}

/// The pieces whose converging lines cannot be drawn: they do not fit on the map together with
/// everything they come from, or something is in their way.
///
/// A line leaves a source along its lane, turns just before the column of the piece and turns
/// again into the piece's own lane. The piece's parent needs no such line.
fn blocked(cards: &[Card], lanes: usize, fit: Fit) -> BTreeSet<usize> {
    let mut rows = vec![Vec::new(); lanes];
    for card in cards {
        rows[card.lane].push(card);
    }
    // The line to `card` runs along its lane from the column of its parent.
    let passes = |card: &Card, column: usize| {
        card.column >= column && card.parent.is_some_and(|p| cards[p].column < column)
    };
    let upright = |card: &Card| {
        let lanes = card.children.iter().map(|&child| cards[child].lane);
        let lanes = lanes.chain([card.lane]);
        (
            lanes.clone().min().unwrap_or(card.lane),
            lanes.max().unwrap_or(card.lane),
        )
    };
    let within = |lane: usize, (first, last): (usize, usize)| first <= lane && lane <= last;
    let mut blocked = BTreeSet::new();
    let mut clear: Vec<(&Card, (usize, usize))> = Vec::new();
    for card in cards.iter().filter(|card| !card.joins.is_empty()) {
        let Place::Item(piece) = card.place else {
            continue;
        };
        let sources = || card.joins.iter().map(|&source| &cards[source]);
        let ends = sources().map(|source| source.lane).chain([card.lane]);
        let turn = (
            ends.clone().min().unwrap_or(card.lane),
            ends.max().unwrap_or(card.lane),
        );
        let first = sources()
            .chain(card.parent.map(|parent| &cards[parent]))
            .map(|source| source.column)
            .min()
            .unwrap_or(0);
        let fits = card.column - first < fit.columns && turn.1 - turn.0 < fit.lanes;
        let free = |source: &Card| {
            let between = |other: &Card| source.column < other.column && other.column < card.column;
            !rows[source.lane].iter().any(|other| between(other))
                && (source.children.is_empty()
                    || !cards
                        .iter()
                        .any(|other| between(other) && within(source.lane, upright(other))))
        };
        // Whether the upright part of `one` crosses or touches a line of `other`.
        let meets = |one: &Card, turn: (usize, usize), other: &Card| {
            other.joins.iter().any(|&source| {
                let source = &cards[source];
                source.column < one.column && one.column < other.column && within(source.lane, turn)
            })
        };
        let apart = |(other, theirs): &(&Card, (usize, usize))| {
            let touch = other.column == card.column && theirs.0 <= turn.1 && turn.0 <= theirs.1;
            !touch && !meets(card, turn, other) && !meets(other, *theirs, card)
        };
        if fits
            && sources().all(free)
            && !(turn.0..=turn.1)
                .flat_map(|lane| &rows[lane])
                .any(|other| other.place != card.place && passes(other, card.column))
            && clear.iter().all(apart)
        {
            clear.push((card, turn));
        } else {
            blocked.insert(piece);
        }
    }
    blocked
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All pieces of the map can be seen at once.
    const WIDE: Fit = Fit {
        columns: 9,
        lanes: 99,
    };

    fn map(items: &[(usize, &[usize])], folded: &[Place], fit: Fit) -> RoundMap {
        let items: Vec<_> = items
            .iter()
            .map(|(round, sources)| Item {
                round: *round,
                sources: sources.to_vec(),
            })
            .collect();
        RoundMap::new(&items, &folded.iter().copied().collect(), fit)
    }

    /// One line for each lane and one word for each column: a piece's number, `*` for a reference,
    /// `<` and the sources of lines that converge on it, and `+` with what a fold hides.
    fn picture(map: &RoundMap) -> Vec<String> {
        let mut rows = vec![vec![String::from("."); map.columns.len()]; map.lanes];
        for card in &map.cards {
            let mut word = match card.place {
                Place::Goal => "goal".into(),
                Place::Root => "root".into(),
                Place::Item(piece) if card.is_reference => format!("{piece}*"),
                Place::Item(piece) => piece.to_string(),
            };
            for (i, &join) in card.joins.iter().enumerate() {
                let Place::Item(from) = map.cards[join].place else {
                    panic!("only pieces converge");
                };
                word += &format!("{}{from}", if i == 0 { "<" } else { "," });
            }
            for piece in &card.hidden {
                word += &format!("+{piece}");
            }
            let cell = &mut rows[card.lane][card.column];
            assert_eq!(cell, ".", "two cards in one place");
            *cell = word;
        }
        rows.iter().map(|row| row.join(" ")).collect()
    }

    /// Three pieces, then two that follow from the first, then one that needs both.
    const JOINED: &[(usize, &[usize])] = &[
        (1, &[]),
        (1, &[]),
        (1, &[]),
        (3, &[0]),
        (3, &[0]),
        (4, &[3, 4]),
    ];

    #[test]
    fn a_column_is_a_round_that_added_something() {
        let map = map(&JOINED[..5], &[], WIDE);
        assert_eq!(
            picture(&map),
            ["goal 0 3", "root . 4", ". 1 .", ". 2 ."],
            "round 2 added nothing"
        );
        let rounds: Vec<_> = map.columns.iter().map(|column| column.round).collect();
        assert_eq!(rounds, [0, 1, 3]);
    }

    #[test]
    fn lines_converge_when_all_of_them_fit() {
        assert_eq!(
            picture(&map(JOINED, &[], WIDE)),
            ["goal 0 3 5<4", "root . 4 .", ". 1 . .", ". 2 . ."]
        );
        for fit in [Fit { columns: 1, ..WIDE }, Fit { lanes: 1, ..WIDE }] {
            assert_eq!(
                picture(&map(JOINED, &[], fit)),
                ["goal 0 3 5", "root . 4 5*", ". 1 . .", ". 2 . ."],
                "{fit:?}"
            );
        }
    }

    #[test]
    fn a_line_that_something_is_in_the_way_of_becomes_a_reference() {
        // 1 lies between the two sources, and 2 follows from it in the column of the join.
        let between: &[(usize, &[usize])] =
            &[(1, &[]), (1, &[]), (1, &[]), (2, &[1]), (2, &[0, 2])];
        assert_eq!(
            picture(&map(between, &[], WIDE)),
            ["goal 0 4", "root 1 3", ". 2 4*"]
        );
        // The source has gone on itself, so its lane is taken.
        let went_on: &[(usize, &[usize])] = &[(1, &[]), (1, &[]), (2, &[1]), (3, &[0, 1])];
        assert_eq!(
            picture(&map(went_on, &[], WIDE)),
            ["goal 0 . 3", "root 1 2 .", ". . . 3*"]
        );
        // Two pieces that need the same two would share their lines.
        let twice: &[(usize, &[usize])] = &[(1, &[]), (1, &[]), (2, &[0, 1]), (2, &[0, 1])];
        assert_eq!(
            picture(&map(twice, &[], WIDE)),
            ["goal 0 2", "root . 3", ". 1 2*", ". . 3*"]
        );
    }

    #[test]
    fn a_piece_that_needs_one_of_its_own_round_stands_behind_it() {
        let map = map(&[(1, &[]), (1, &[0]), (2, &[1]), (1, &[1])], &[], WIDE);
        assert_eq!(picture(&map), ["goal . . . .", "root 0 1 . 2", ". . . 3 ."]);
        let columns: Vec<_> = map.columns.iter().map(|c| (c.round, c.step)).collect();
        assert_eq!(columns, [(0, 0), (1, 0), (1, 1), (1, 2), (2, 0)]);
    }

    #[test]
    fn a_fold_hides_what_came_only_from_it() {
        let root = Place::Root;
        let item = Place::Item;
        assert_eq!(
            picture(&map(JOINED, &[item(0)], WIDE)),
            ["goal 0+3+4+5", "root 1", ". 2"]
        );
        // 5 needs a piece that is not folded, so it stays and its line comes from the fold.
        assert_eq!(
            picture(&map(JOINED, &[item(3)], WIDE)),
            ["goal 0 3 5<4", "root . 4 .", ". 1 . .", ". 2 . ."],
            "nothing came only from 3"
        );
        let more: &[(usize, &[usize])] = &[(1, &[]), (1, &[]), (2, &[0]), (3, &[2, 1])];
        assert_eq!(
            picture(&map(more, &[item(0)], WIDE)),
            ["goal . .", "root 0+2 3<1", ". 1 ."]
        );
        assert_eq!(
            picture(&map(JOINED, &[root, item(0)], WIDE)),
            ["goal", "root+0+1+2+3+4+5"]
        );
        let more: Vec<_> = more
            .iter()
            .map(|(round, sources)| Item {
                round: *round,
                sources: sources.to_vec(),
            })
            .collect();
        assert_eq!(
            hidden_by(&more, &HashSet::from([item(0)])),
            [None, None, Some(item(0)), None]
        );
    }

    #[test]
    fn steps_go_to_the_nearest_card() {
        use Place::{Goal, Item as I, Root};
        let map = map(JOINED, &[], WIDE);
        assert_eq!(
            (map.vertical(Goal, false), map.vertical(Goal, true)),
            (Some(Root), None)
        );
        assert_eq!(
            (map.left(Goal), map.left(Root), map.left(I(1))),
            (None, None, Some(Root))
        );
        assert_eq!(
            map.right(Goal),
            Some(I(0)),
            "nothing follows from it, so the next column"
        );
        assert_eq!(map.right(Root), Some(I(0)));
        assert_eq!(map.vertical(I(0), false), Some(I(1)));
        assert_eq!(map.right(I(1)), Some(I(4)), "nothing follows from 1 either");
        // The join follows from both.
        assert_eq!((map.right(I(3)), map.right(I(4))), (Some(I(5)), Some(I(5))));
        assert_eq!(map.left(I(5)), Some(I(3)));
        assert_eq!(map.right(I(5)), None);
    }

    #[test]
    fn a_reference_leads_to_the_piece_itself() {
        let map = map(JOINED, &[], Fit { columns: 1, ..WIDE });
        assert_eq!(map.right(Place::Item(4)), Some(Place::Item(5)));
        let card = map.find(Place::Item(5)).unwrap();
        assert!(!map.cards[card].is_reference);
        assert_eq!(map.vertical(Place::Item(5), false), None);
    }

    #[test]
    fn a_damaged_order_still_gives_a_map() {
        // Sources that do not exist, that come later, or that are of a later round.
        let odd: &[(usize, &[usize])] = &[(4, &[0, 9]), (0, &[2, 0, 0]), (2, &[1])];
        assert_eq!(picture(&map(odd, &[], WIDE)), ["goal . . .", "root 0 1 2"]);
        assert_eq!(picture(&map(&[], &[Place::Root], WIDE)), ["goal", "root"]);
    }
}
