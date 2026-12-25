//! The map of rounds, checked by what can be read off the drawn lines.

use proptest::prelude::*;
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
};
use std::collections::{BTreeSet, HashMap, HashSet};
use talaria_core::round_map::{Item, Place, RoundMap};
use talaria_tui::{
    work_map::{Card, Map},
    workflow_view::WorkflowTheme,
};

fn items(list: &[(usize, &[usize])]) -> Vec<Item> {
    list.iter()
        .map(|(round, sources)| Item {
            round: *round,
            sources: sources.to_vec(),
        })
        .collect()
}

fn draw(map: &RoundMap, panel: Rect, selected: Option<usize>) -> Buffer {
    let mut buffer = Buffer::empty(panel);
    Map::from_rounds(panel, map, selected).draw_tree(
        |index, card| Card {
            label: match card.place {
                Place::Goal => "Goal".into(),
                Place::Root => "Coordinator".into(),
                Place::Item(piece) => format!("Piece {piece}"),
            },
            status: if card.is_reference {
                "↗ Reference"
            } else {
                "✓ done"
            }
            .into(),
            marks: vec![
                format!("+{} hidden", card.hidden.len());
                usize::from(!card.hidden.is_empty())
            ],
            collapsed: !card.hidden.is_empty(),
            selected: selected == Some(index),
            ..Card::default()
        },
        None,
        &WorkflowTheme::default(),
        None,
        &mut buffer,
    );
    buffer
}

fn rows(buffer: &Buffer) -> Vec<String> {
    let area = buffer.area;
    (area.y..area.bottom())
        .map(|y| {
            (area.x..area.right())
                .map(|x| buffer[(x, y)].symbol())
                .collect()
        })
        .collect()
}

/// Two pieces, two that follow from the first, and one that needs three of the four.
const JOINED: &[(usize, &[usize])] = &[(1, &[]), (1, &[]), (2, &[0]), (2, &[0]), (4, &[2, 3, 1])];

#[test]
fn several_needed_pieces_converge_when_all_of_them_fit() {
    let panel = Rect::new(0, 0, 98, 17);
    let map = RoundMap::new(&items(JOINED), &HashSet::new(), Map::fit(panel));
    assert_eq!(
        rows(&draw(&map, panel, map.find(Place::Goal))),
        [
            "┌ Branch map ────────────────────────────────────────────────────────────────────────────────────┐",
            "│Goal                                                                                            │",
            "│  ┏━ > Goal ━━━━━━━━━┓    ┌─ Piece 0 ────────┐    ┌─ Piece 2 ────────┐                          │",
            "│  ┃ ✓ done           ┃ ┌──┤ ✓ done           ├─┬──┤ ✓ done           ├──┐                       │",
            "│  ┗━━━━━━━━━━━━━━━━┯━┛ │  └──────────────────┘ │  └──────────────────┘  │                       │",
            "│                   │   │                       │                        │                       │",
            "│  ┌─ Coordinator ──┴─┐ │                       │  ┌─ Piece 3 ────────┐  │ ┌─ Piece 4 ────────┐  │",
            "│  │ ✓ done           ├─┤                       └──┤ ✓ done           ├──┼─┤ ✓ done           │  │",
            "│  └──────────────────┘ │                          └──────────────────┘  │ └──────────────────┘  │",
            "│                       │                                                │                       │",
            "│                       │  ┌─ Piece 1 ────────┐                          │                       │",
            "│                       └──┤ ✓ done           ├──────────────────────────┘                       │",
            "│                          └──────────────────┘                                                  │",
            "│                                                                                                │",
            "│                                                                                                │",
            "│                                                                                                │",
            "└────────────────────────────────────────────────────────────────────────────────────────────────┘",
        ]
    );
    let narrow = Rect::new(0, 0, 60, 17);
    let map = RoundMap::new(&items(JOINED), &HashSet::new(), Map::fit(narrow));
    assert_eq!(
        rows(&draw(&map, narrow, map.find(Place::Item(4)))),
        [
            "┌ Branch map ──────────────────────────────────────────────┐",
            "│Coordinator / Piece 0 / Piece 2 / Piece 4                 │",
            "│ ┌─ Piece 2 ──────────────┐    ┏━ > Piece 4 ━━━━━━━━━━━━┓ │",
            "│ ┤ ✓ done                 ├────┨ ✓ done                 ┃ │",
            "│ └────────────────────────┘    ┗━━━━━━━━━━━━━━━━━━━━━━━━┛ │",
            "│                                                          │",
            "│ ┌─ Piece 3 ──────────────┐    ┌─ Piece 4 ──────────────┐ │",
            "│ ┤ ✓ done                 ├────┤ ↗ Reference            │ │",
            "│ └────────────────────────┘    └────────────────────────┘ │",
            "│                                                          │",
            "│                               ┌─ Piece 4 ──────────────┐ │",
            "│ ──────────────────────────────┤ ↗ Reference            │ │",
            "│                               └────────────────────────┘ │",
            "│                                                          │",
            "│                                                          │",
            "│← parent levels                                           │",
            "└──────────────────────────────────────────────────────────┘",
        ]
    );
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Way {
    North,
    East,
    South,
    West,
}
use Way::*;

/// The sides that a line reaches in a cell.
fn sides(symbol: &str) -> &'static [Way] {
    match symbol {
        "─" => &[East, West],
        "│" => &[North, South],
        "┌" => &[East, South],
        "┐" => &[South, West],
        "└" => &[North, East],
        "┘" => &[North, West],
        "├" => &[North, East, South],
        "┤" => &[North, South, West],
        "┬" => &[East, South, West],
        "┴" => &[North, East, West],
        "┼" => &[North, East, South, West],
        _ => &[],
    }
}

/// The first cell of each card, and which card each cell belongs to.
type Cells = (Vec<Position>, HashMap<Position, usize>);

fn cells(panel: Rect, map: &Map<'_, talaria_core::round_map::Card>, cards: usize) -> Cells {
    let mut first = vec![Position::MAX; cards];
    let mut owner = HashMap::new();
    for position in panel.positions() {
        if let Some(card) = map.hit(position) {
            if first[card] == Position::MAX {
                first[card] = position;
            }
            owner.insert(position, card);
        }
    }
    (first, owner)
}

/// Follow the lines from a card's right side as a reader does, never back to the left, and name
/// the cards they end at.
fn reached(buffer: &Buffer, (first, owner): &Cells, card: usize, width: u16) -> BTreeSet<usize> {
    let mut ends = BTreeSet::new();
    let mut seen = BTreeSet::new();
    // The middle row of the card, from its right border on.
    let first = first[card];
    let right = first.x + width - 1;
    let mut open = vec![(Position::new(right, first.y + 1), Way::North)];
    if buffer[(right, first.y + 1)].symbol() != "├" {
        return ends;
    }
    while let Some((at, came)) = open.pop() {
        for way in [North, East, South] {
            let start = at == Position::new(right, first.y + 1);
            let back = matches!((came, way), (North, South) | (South, North));
            if start && way != East || !start && back || !sides(buffer[at].symbol()).contains(&way)
            {
                continue;
            }
            let next = match way {
                North => Position::new(at.x, at.y - 1),
                South => Position::new(at.x, at.y + 1),
                _ => Position::new(at.x + 1, at.y),
            };
            if let Some(&end) = owner.get(&next) {
                assert_eq!(
                    (way, buffer[next].symbol()),
                    (East, "┤"),
                    "a line runs into a card"
                );
                ends.insert(end);
                continue;
            }
            let from = match way {
                North => South,
                South => North,
                _ => West,
            };
            assert!(
                sides(buffer[next].symbol()).contains(&from),
                "a line breaks off at {next:?}:\n{}",
                rows(buffer).join("\n")
            );
            if seen.insert((next.x, next.y, way)) {
                open.push((next, way));
            }
        }
    }
    ends
}

fn work() -> impl Strategy<Value = (Vec<Item>, HashSet<Place>)> {
    let piece = (0usize..3, prop::collection::vec(1usize..6, 0..4));
    (
        prop::collection::vec(piece, 0..16),
        prop::collection::hash_set(0usize..16, 0..3),
    )
        .prop_map(|(pieces, folded)| {
            let mut round = 1;
            let items = pieces
                .into_iter()
                .enumerate()
                .map(|(i, (later, back))| {
                    round += later;
                    let sources = back.into_iter().filter_map(|b| i.checked_sub(b)).collect();
                    Item { round, sources }
                })
                .collect();
            (items, folded.into_iter().map(Place::Item).collect())
        })
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, cases: 200, ..ProptestConfig::default() })]

    /// The picture says what the work says: from each card the lines lead to exactly the pieces
    /// that came from it or need it, by way of a reference card or not.
    #[test]
    fn the_lines_lead_to_what_came_from_a_piece((items, folded) in work()) {
        let size = RoundMap::new(&items, &folded, talaria_core::round_map::Fit { columns: 1, lanes: 1 });
        let panel = Rect::new(0, 0, size.columns.len() as u16 * 23 + 2, size.lanes as u16 * 4 + 6);
        let map = RoundMap::new(&items, &folded, Map::fit(panel));
        prop_assert!(map.columns.len() <= Map::fit(panel).columns && map.lanes <= Map::fit(panel).lanes);
        let buffer = draw(&map, panel, None);
        let drawn = Map::from_rounds(panel, &map, None);
        let cells = cells(panel, &drawn, map.cards.len());
        for (index, card) in map.cards.iter().enumerate() {
            let follow: BTreeSet<usize> = (0..map.cards.len())
                .filter(|&i| map.cards[i].parent == Some(index) || map.cards[i].joins.contains(&index))
                .collect();
            prop_assert_eq!(&reached(&buffer, &cells, index, drawn.card_width()), &follow, "{:?}\n{}", card.place, rows(&buffer).join("\n"));
        }
        // Everything that is on the map is there once, with one line for each thing it needs.
        for (piece, item) in items.iter().enumerate() {
            let own = map.cards.iter().filter(|c| c.place == Place::Item(piece) && !c.is_reference).count();
            let hidden = map.cards.iter().filter(|c| c.hidden.contains(&piece)).count();
            prop_assert_eq!(own + hidden, 1);
            if own == 1 && folded.is_empty() {
                let lines: usize = map.cards.iter()
                    .filter(|c| c.place == Place::Item(piece))
                    .map(|c| 1 + c.joins.len())
                    .sum();
                let needs: BTreeSet<_> = item.sources.iter().collect();
                prop_assert_eq!(lines, needs.len().max(1));
            }
        }
    }

    /// Whatever fits, the map stays inside its panel and shows the card in focus.
    #[test]
    fn any_part_of_a_map_stays_inside_its_panel(
        (items, folded) in work(),
        width in 20u16..130,
        height in 5u16..40,
        focus in 0usize..20,
    ) {
        let area = Rect::new(0, 0, width + 4, height + 4);
        let panel = Rect::new(2, 2, width, height);
        let map = RoundMap::new(&items, &folded, Map::fit(panel));
        let focus = focus % map.cards.len();
        let mut buffer = Buffer::empty(area);
        let drawn = Map::from_rounds(panel, &map, Some(focus));
        drawn.draw_tree(|_, _| Card { label: "A title".into(), status: "✓ done".into(), ..Card::default() }, None, &WorkflowTheme::default(), None, &mut buffer);
        for position in area.positions() {
            if !panel.contains(position) {
                prop_assert_eq!(buffer[position].symbol(), " ");
            }
        }
        if height >= 9 {
            prop_assert!(panel.positions().any(|p| drawn.hit(p) == Some(focus)));
        }
    }
}
