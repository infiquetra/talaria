use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use talaria_core::comb::{Arrow, Claim, Comb, Edge, Line, Seat, Shape, Share, Size};

const ARROWS: [Arrow; 4] = [Arrow::Up, Arrow::Down, Arrow::Left, Arrow::Right];
const NOTHING: Share = Share { done: 0, all: 0 };

fn quiet(_: usize) -> Claim {
    Claim::Empty
}

fn glyph(shape: Shape) -> char {
    match shape {
        Shape::Rising => '╱',
        Shape::Falling => '╲',
        Shape::Low => '▁',
    }
}

/// The comb with a cell's number in its first line, and `-` in an empty seat.
fn picture(comb: &Comb, members: usize, width: u16, height: u16) -> Vec<String> {
    let mut rows = vec![vec![' '; width.into()]; height.into()];
    for edge in comb.edges(NOTHING, quiet) {
        rows[usize::from(edge.y)][usize::from(edge.x)] = glyph(edge.shape);
    }
    for cell in comb.drawn() {
        let line = comb.lines(cell).next().unwrap();
        let label = if cell > members {
            "-".into()
        } else {
            cell.to_string()
        };
        let start = usize::from(line.x) + (usize::from(line.width) - label.len()) / 2;
        for (i, c) in label.chars().enumerate() {
            rows[usize::from(line.y)][start + i] = c;
        }
    }
    let row = |row: &Vec<char>| row.iter().collect::<String>().trim_end().to_owned();
    rows.iter().map(row).collect()
}

#[test]
fn members_sit_around_the_middle() {
    let comb = Comb::new(4, 1, 0, 34, 13);
    assert_eq!(
        picture(&comb, 4, 34, 13),
        [
            "             ▁▁▁▁▁▁▁▁",
            "            ╱   -    ╲",
            "   ▁▁▁▁▁▁▁▁╱          ╲▁▁▁▁▁▁▁▁",
            "  ╱   1    ╲          ╱   2    ╲",
            " ╱          ╲▁▁▁▁▁▁▁▁╱          ╲",
            " ╲          ╱   0    ╲          ╱",
            "  ╲▁▁▁▁▁▁▁▁╱          ╲▁▁▁▁▁▁▁▁╱",
            "  ╱   3    ╲          ╱   4    ╲",
            " ╱          ╲▁▁▁▁▁▁▁▁╱          ╲",
            " ╲          ╱        ╲          ╱",
            "  ╲▁▁▁▁▁▁▁▁╱          ╲▁▁▁▁▁▁▁▁╱",
            "",
            ""
        ]
    );
}

#[test]
fn a_second_ring_goes_around_the_first() {
    let comb = Comb::new(18, 0, 0, 43, 11);
    assert_eq!(
        picture(&comb, 18, 43, 11),
        [
            "                  ▁▁▁▁▁▁▁",
            "          ▁▁▁▁▁▁▁╱  17   ╲▁▁▁▁▁▁▁",
            "  ▁▁▁▁▁▁▁╱  13   ╲▁▁▁▁▁▁▁╱  14   ╲▁▁▁▁▁▁▁",
            " ╱   9   ╲▁▁▁▁▁▁▁╱   5   ╲▁▁▁▁▁▁▁╱  10   ╲",
            " ╲▁▁▁▁▁▁▁╱   1   ╲▁▁▁▁▁▁▁╱   2   ╲▁▁▁▁▁▁▁╱",
            " ╱   7   ╲▁▁▁▁▁▁▁╱   0   ╲▁▁▁▁▁▁▁╱   8   ╲",
            " ╲▁▁▁▁▁▁▁╱   3   ╲▁▁▁▁▁▁▁╱   4   ╲▁▁▁▁▁▁▁╱",
            " ╱  11   ╲▁▁▁▁▁▁▁╱   6   ╲▁▁▁▁▁▁▁╱  12   ╲",
            " ╲▁▁▁▁▁▁▁╱  15   ╲▁▁▁▁▁▁▁╱  16   ╲▁▁▁▁▁▁▁╱",
            "         ╲▁▁▁▁▁▁▁╱  18   ╲▁▁▁▁▁▁▁╱",
            "                 ╲▁▁▁▁▁▁▁╱"
        ]
    );
}

#[test]
fn a_ring_needs_no_more_height_until_its_last_six_seats_fill() {
    let comb = Comb::new(12, 0, 0, 43, 7);
    assert_eq!(
        picture(&comb, 12, 43, 7),
        [
            "  ▁▁▁▁▁▁▁         ▁▁▁▁▁▁▁         ▁▁▁▁▁▁▁",
            " ╱   9   ╲▁▁▁▁▁▁▁╱   5   ╲▁▁▁▁▁▁▁╱  10   ╲",
            " ╲▁▁▁▁▁▁▁╱   1   ╲▁▁▁▁▁▁▁╱   2   ╲▁▁▁▁▁▁▁╱",
            " ╱   7   ╲▁▁▁▁▁▁▁╱   0   ╲▁▁▁▁▁▁▁╱   8   ╲",
            " ╲▁▁▁▁▁▁▁╱   3   ╲▁▁▁▁▁▁▁╱   4   ╲▁▁▁▁▁▁▁╱",
            " ╱  11   ╲▁▁▁▁▁▁▁╱   6   ╲▁▁▁▁▁▁▁╱  12   ╲",
            " ╲▁▁▁▁▁▁▁╱       ╲▁▁▁▁▁▁▁╱       ╲▁▁▁▁▁▁▁╱",
        ]
    );
}

/// What the rule for a ring's order gives for the first two rings.
#[test]
fn a_ring_fills_from_its_sides_to_its_top_and_bottom() {
    let comb = Comb::new(18, 0, 0, 200, 60);
    let seats: Vec<_> = (0..=18)
        .map(|cell| comb.seat(cell).unwrap())
        .map(|seat| (seat.column, seat.row))
        .collect();
    assert_eq!(seats[0], (0, 0));
    assert_eq!(
        seats[1..=6],
        [(-1, -1), (1, -1), (-1, 1), (1, 1), (0, -2), (0, 2)]
    );
    assert_eq!(
        seats[7..],
        [
            (-2, 0),
            (2, 0),
            (-2, -2),
            (2, -2),
            (-2, 2),
            (2, 2),
            (-1, -3),
            (1, -3),
            (-1, 3),
            (1, 3),
            (0, -4),
            (0, 4)
        ]
    );
}

#[test]
fn a_cell_is_as_high_as_it_can_be_and_then_as_wide() {
    let size = |members, width, height| {
        let size = Comb::new(members, 0, 0, width, height).size();
        (size.rings, size.top, size.half)
    };
    assert_eq!(size(0, 76, 26), (1, 20, 4));
    assert_eq!(size(6, 76, 26), (1, 20, 4));
    assert_eq!(size(6, 56, 20), (1, 14, 3));
    assert_eq!(size(7, 76, 26), (2, 10, 4));
    assert_eq!(size(18, 76, 28), (2, 12, 2));
    assert_eq!(size(30, 76, 28), (3, 8, 2));
    assert_eq!(size(64, 200, 60), (5, 14, 3));
    // The last six seats of a ring are above and below the others and cost height.
    assert_eq!(
        [size(12, 76, 26), size(13, 76, 26)],
        [(2, 10, 4), (2, 12, 2)]
    );
    assert_eq!([size(30, 76, 26), size(31, 76, 26)], [(3, 8, 2), (3, 9, 1)]);
    assert_eq!(
        [size(54, 196, 45), size(55, 196, 45)],
        [(4, 18, 3), (4, 16, 2)]
    );
    // A low and wide panel does not make a cell a flat bar.
    assert_eq!(size(6, 300, 7), (1, 16, 1));
    // A narrow and high one does not make it a needle.
    assert_eq!(size(6, 40, 100), (1, 8, 4));
}

#[test]
fn the_border_of_the_middle_fills_clockwise_from_the_top_left() {
    let comb = Comb::new(0, 0, 0, 30, 9);
    let filled = |done| {
        let share = Share { done, all: 4 };
        let edges = comb.edges(share, quiet).into_iter();
        edges.filter(|edge| edge.done).collect::<Vec<Edge>>()
    };
    assert_eq!(comb.edges(NOTHING, quiet).len(), comb.size().border());
    assert!(filled(0).is_empty());
    assert_eq!(filled(4).len(), comb.size().border());
    let first = filled(1);
    assert!(first.iter().all(|edge| edge.shape != Shape::Rising));
    let start = comb.lines(0).next().unwrap();
    assert_eq!((first[0].x, first[0].y), (start.x, start.y - 1));
}

#[test]
fn a_share_is_full_only_when_all_is_done() {
    let of = |done, all| Share { done, all }.of(16);
    assert_eq!([of(0, 0), of(0, 9), of(9, 9), of(5, 10)], [0, 0, 16, 8]);
    assert_eq!([of(1, 1000), of(999, 1000)], [1, 15]);
    assert_eq!([of(12, 9), of(usize::MAX, usize::MAX)], [16, 16]);
}

/// The greater claim owns a shared edge, and the filled part of the middle owns every edge.
#[test]
fn two_cells_agree_on_who_owns_their_edge() {
    let comb = Comb::new(6, 0, 0, 60, 19);
    let claim = |cell| match cell {
        1 => Claim::Chosen,
        2 => Claim::NeedsYou,
        3 => Claim::News,
        4 => Claim::Working,
        5 => Claim::Done,
        _ => Claim::Empty,
    };
    let owners = |share| {
        let mut owners = BTreeMap::new();
        for edge in comb.edges(share, claim) {
            if let Some(other) = edge.other {
                let pair = (edge.owner.min(other), edge.owner.max(other));
                owners.insert(pair, edge.owner);
            }
        }
        owners
    };
    let empty = owners(NOTHING);
    assert_eq!(empty[&(0, 1)], 1);
    assert_eq!(empty[&(1, 3)], 1);
    assert_eq!(empty[&(1, 5)], 1);
    assert_eq!(empty[&(2, 4)], 2);
    assert_eq!(empty[&(2, 5)], 2);
    assert_eq!(empty[&(3, 6)], 3);
    assert_eq!(empty[&(0, 6)], 0, "the middle comes before a cell like it");
    let full = owners(Share { done: 3, all: 3 });
    let mut middle = full.iter().filter(|((first, _), _)| *first == 0);
    assert!(middle.all(|(_, owner)| *owner == 0));
}

#[test]
fn arrows_follow_the_comb() {
    let comb = Comb::new(6, 0, 0, 60, 19);
    let walk = |arrows: &[Arrow]| {
        let step = |cell, arrow: &Arrow| comb.toward(cell, *arrow).unwrap();
        arrows.iter().fold(0, step)
    };
    use Arrow::{Down, Left, Right, Up};
    assert_eq!(walk(&[Up]), 5);
    assert_eq!(walk(&[Down]), 6);
    assert_eq!(walk(&[Left]), 1);
    assert_eq!(walk(&[Right]), 2);
    assert_eq!(walk(&[Left, Down]), 3);
    assert_eq!(walk(&[Left, Right]), 0, "back to the middle");
    assert_eq!(
        walk(&[Left, Up]),
        5,
        "the next column has the only cell above"
    );
    assert_eq!(walk(&[Up, Down]), 0);
    assert_eq!(comb.toward(5, Up), None);
    assert_eq!(comb.toward(1, Left), None);
    assert_eq!(comb.toward(7, Left), None, "no such member");
}

#[test]
fn an_empty_seat_is_drawn_but_cannot_be_chosen() {
    let comb = Comb::new(2, 3, 0, 60, 19);
    assert_eq!(comb.drawn().collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5]);
    let (x, y) = comb.center(4).unwrap();
    assert_eq!(comb.hit(x, y, NOTHING, quiet), None);
    assert_eq!(comb.toward(0, Arrow::Up), Some(1), "not the empty seat");
    // Only the first ring has empty seats.
    assert_eq!(Comb::new(5, 9, 0, 60, 19).drawn().count(), 7);
    assert_eq!(Comb::new(7, 9, 0, 60, 19).drawn().count(), 8);
}

#[test]
fn a_comb_that_does_not_fit_follows_the_chosen_cell() {
    let middle = Comb::new(64, 0, 0, 56, 10);
    assert!(middle.drawn().any(|cell| cell == 0));
    let hidden: BTreeSet<_> = middle.out_of_view().collect();
    assert!(hidden.len() > 20);
    for cell in hidden {
        let comb = Comb::new(64, 0, cell, 56, 10);
        assert!(comb.drawn().any(|drawn| drawn == cell), "{cell}");
        assert!(!comb.out_of_view().any(|hidden| hidden == cell), "{cell}");
    }
}

/// It stays where it is while the chosen cell is in view, and otherwise moves no further than
/// that cell needs.
#[test]
fn a_comb_that_does_not_fit_stays_as_long_as_it_can() {
    let corners = |comb: &Comb| {
        let corner = |cell| comb.lines(cell).next().map(|line| (line.x, line.y));
        (0..=64).map(corner).collect::<Vec<_>>()
    };
    let (width, height) = (56, 10);
    let next =
        |before: &Comb, chosen| Comb::after(Some(before.view()), 64, 0, chosen, width, height);
    let (mut stayed, mut moved) = (0, 0);
    for from in 0..=64 {
        let first = next(&Comb::new(64, 0, 0, width, height), from);
        for to in 0..=64 {
            let second = next(&first, to);
            assert!(second.lines(to).next().is_some(), "from {from} to {to}");
            if first.lines(to).next().is_some() {
                stayed += 1;
                assert_eq!(corners(&second), corners(&first), "from {from} to {to}");
                continue;
            }
            moved += 1;
            // The cell lies at the side of the panel where it came in.
            let Line {
                x, y, width: top, ..
            } = second.lines(to).next().unwrap();
            let Size { half, .. } = second.size();
            let (left, above) = (usize::from(x) - half, y - 1);
            let right = usize::from(width) - left - usize::from(top) - 2 * half;
            let below = height - above - 2 * half as u16 - 1;
            let at_a_side = [left, right, above.into(), below.into()].contains(&0);
            assert!(
                at_a_side,
                "from {from} to {to}: {left} {right} {above} {below}"
            );
        }
    }
    assert!(stayed > 500 && moved > 500, "{stayed} and {moved}");

    // One that fits is centred, and so is one whose panel or cells changed.
    let far = next(&Comb::new(64, 0, 0, width, height), 63);
    for (members, width, height) in [(64, 57, 10), (64, 56, 12), (6, 56, 10), (64, 200, 60)] {
        let new = Comb::new(members, 0, 0, width, height);
        let after = Comb::after(Some(far.view()), members, 0, 0, width, height);
        assert_eq!(after.view(), new.view(), "{members} in {width}x{height}");
    }
}

/// Every place where something is drawn, and by which cells.
fn places(comb: &Comb) -> HashMap<(u16, u16), Vec<usize>> {
    let mut places: HashMap<_, Vec<_>> = HashMap::new();
    for edge in comb.edges(NOTHING, quiet) {
        let cells = places.entry((edge.x, edge.y)).or_default();
        assert!(cells.is_empty(), "an edge drawn twice at {edge:?}");
        cells.push(edge.owner);
        cells.extend(edge.other);
    }
    places
}

fn are_neighbours(a: Seat, b: Seat) -> bool {
    matches!(
        ((a.column - b.column).abs(), (a.row - b.row).abs()),
        (1, 1) | (0, 2)
    )
}

fn check(members: usize, may_join: usize, chosen: usize, width: u16, height: u16) {
    let comb = Comb::new(members, may_join, chosen, width, height);
    let Size { top, half, .. } = comb.size();
    let drawn: Vec<_> = comb.drawn().collect();

    // Every member has a cell or is counted.
    let hidden: Vec<_> = comb.out_of_view().collect();
    let mut all: Vec<_> = drawn.iter().chain(&hidden).copied().collect();
    all.retain(|cell| (1..=members).contains(cell));
    all.sort_unstable();
    assert_eq!(all, (1..=members).collect::<Vec<_>>());
    assert!(!hidden.contains(&0) && hidden.iter().all(|&cell| cell <= members));
    assert!(drawn.contains(&chosen), "the chosen cell is in view");
    if comb.size().width() <= width.into() && comb.size().height() <= height.into() {
        assert!(hidden.is_empty(), "a comb that fits is whole");
    }

    // No two cells overlap, and nothing is drawn outside the panel.
    let mut inside = HashMap::new();
    for &cell in &drawn {
        let lines: Vec<Line> = comb.lines(cell).collect();
        assert_eq!(lines.len(), 2 * half);
        for line in lines {
            for x in line.x..line.x + line.width {
                assert!(x < width && line.y < height);
                assert_eq!(inside.insert((x, line.y), cell), None);
            }
        }
        let (x, y) = comb.center(cell).unwrap();
        assert_eq!(inside[&(x, y)], cell);
    }
    let edges = places(&comb);
    assert!(edges.keys().all(|&(x, y)| x < width && y < height));

    // A border is whole, and neighbours share exactly one edge.
    let mut borders: BTreeMap<usize, usize> = BTreeMap::new();
    let mut shared: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for cells in edges.values() {
        for &cell in cells {
            *borders.entry(cell).or_default() += 1;
        }
        if let [a, b] = cells[..] {
            *shared.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    assert!(borders.keys().eq(drawn.iter()));
    assert!(borders.values().all(|&n| n == comb.size().border()));
    for (i, &a) in drawn.iter().enumerate() {
        for &b in &drawn[i + 1..] {
            let (first, second) = (comb.seat(a).unwrap(), comb.seat(b).unwrap());
            let side = if first.column == second.column {
                top
            } else {
                half
            };
            let expected = are_neighbours(first, second).then_some(side);
            assert_eq!(shared.get(&(a, b)).copied(), expected, "{a} and {b}");
        }
    }

    // A click finds the cell that is drawn there, and at a border the one that owns it.
    for y in 0..height {
        for x in (y % 7..width).step_by(7) {
            let there = match edges.get(&(x, y)) {
                Some(cells) => Some(&cells[0]),
                None => inside.get(&(x, y)),
            };
            let there = there.copied().filter(|&cell| cell <= members);
            assert_eq!(comb.hit(x, y, NOTHING, quiet), there, "at {x}, {y}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn cells_fit_together_and_into_the_panel(
        members in 0_usize..=80, may_join in 0_usize..=80, chosen: prop::sample::Index,
        width in 20_u16..=300, height in 7_u16..=100,
    ) {
        check(members, may_join, chosen.index(members + 1), width, height);
    }

    /// Not in a larger or a smaller panel, and not when others join, up to and beyond every step
    /// at which the cells shrink.
    #[test]
    fn a_seat_never_changes(
        members in 0_usize..=80, more in 0_usize..=80, may_join in 0_usize..=80, chosen: prop::sample::Index,
        width in 20_u16..=300, height in 7_u16..=100, wider in 20_u16..=300, higher in 7_u16..=100,
    ) {
        let chosen = chosen.index(members + 1);
        let first = Comb::new(members, may_join, chosen, width, height);
        let later = Comb::new(members + more, 0, 0, wider, higher);
        prop_assert_eq!(seats(&first, members), seats(&later, members));
    }

    #[test]
    fn the_greater_claim_owns_an_edge(
        claims in prop::collection::vec(0_usize..6, 81), members in 0_usize..=80,
        width in 20_u16..=300, height in 7_u16..=100, done in 0_usize..=9,
    ) {
        use Claim::{Chosen, Done, Empty, NeedsYou, News, Working};
        let claim = |cell: usize| [Empty, Done, Working, News, NeedsYou, Chosen][claims[cell]];
        let comb = Comb::new(members, 0, 0, width, height);
        let share = Share { done, all: 9 };
        let edges = comb.edges(share, claim);
        prop_assert!(!edges.is_empty());
        for edge in &edges {
            let other = edge.other.map_or(Claim::Empty, claim);
            prop_assert!(edge.done || claim(edge.owner) >= other);
            prop_assert!(!edge.done || edge.owner == 0);
        }
        for edge in edges.iter().step_by(1 + edges.len() / 50) {
            prop_assert_eq!(comb.hit(edge.x, edge.y, share, claim), Some(edge.owner));
        }
        let filled = edges.iter().filter(|edge| edge.done).count();
        prop_assert_eq!(filled, share.of(comb.size().border()));
    }
}

#[test]
fn cells_fit_together_in_the_smallest_and_largest_panels() {
    for members in [
        0, 1, 6, 7, 12, 13, 18, 19, 30, 31, 36, 37, 54, 55, 60, 61, 80,
    ] {
        for (width, height) in [(20, 7), (300, 7), (20, 100), (300, 100), (56, 14), (76, 26)] {
            for chosen in [0, members / 2, members] {
                check(members, 3, chosen, width, height);
            }
        }
    }
}

#[test]
fn a_panel_too_small_for_a_cell_counts_every_member() {
    for (width, height) in [(0, 0), (2, 2), (9, 2), (2, 9)] {
        let comb = Comb::new(9, 0, 4, width, height);
        assert_eq!(comb.drawn().count(), 0, "{width}x{height}");
        assert_eq!(comb.out_of_view().count(), 9);
        assert!(comb.edges(NOTHING, quiet).is_empty());
        assert_eq!(
            (comb.hit(0, 0, NOTHING, quiet), comb.center(4)),
            (None, None)
        );
    }
}

fn seats(comb: &Comb, members: usize) -> Vec<Seat> {
    (0..=members).map(|cell| comb.seat(cell).unwrap()).collect()
}

/// The cells get smaller when a ring is added, and once more when its last six seats fill.
#[test]
fn a_member_keeps_its_seat_when_the_cells_shrink() {
    let all = seats(&Comb::new(80, 0, 0, 100, 40), 80);
    let different: BTreeSet<_> = all.iter().map(|seat| (seat.column, seat.row)).collect();
    assert_eq!(different.len(), 81);
    let mut shrank = Vec::new();
    for members in 1..=80 {
        let before = Comb::new(members - 1, 6, 0, 196, 60);
        let after = Comb::new(members, 6, members, 196, 60);
        assert_eq!(seats(&before, members - 1), all[..members]);
        assert_eq!(seats(&after, members), all[..=members]);
        if after.size().half < before.size().half {
            shrank.push(members);
        }
    }
    assert_eq!(shrank, [13, 31, 55]);
}

#[test]
fn arrows_reach_every_cell_from_the_middle() {
    for members in 0..=126 {
        let comb = Comb::new(members, 6, 0, 80, 24);
        let mut reached = BTreeSet::from([0]);
        let mut next = vec![0];
        while let Some(cell) = next.pop() {
            for arrow in ARROWS {
                let from = comb.seat(cell).unwrap();
                let onward = |to: usize| {
                    let to = comb.seat(to).unwrap();
                    match arrow {
                        Arrow::Up => to.row < from.row,
                        Arrow::Down => to.row > from.row,
                        Arrow::Left => to.column < from.column,
                        Arrow::Right => to.column > from.column,
                    }
                };
                let beside = |to: usize| are_neighbours(from, comb.seat(to).unwrap());
                let to = comb.toward(cell, arrow);
                assert!(to.is_none_or(onward), "{cell} {arrow:?}");
                if (0..=members).any(|to| onward(to) && beside(to)) {
                    assert!(to.is_some_and(beside), "{cell} {arrow:?}");
                }
                next.extend(to.filter(|&to| reached.insert(to)));
            }
        }
        assert_eq!(reached.len(), members + 1, "{members} members");
    }
}
