//! A honeycomb with one cell in the middle and the rest in rings around it.
//!
//! Cells are hexagons with a flat top. Neighbours share an edge, so a border is one character wide
//! and a comb has no gaps:
//!
//! ```text
//!   ▁▁▁▁▁▁            the upper edge, `top` characters
//!  ╱      ╲
//! ╱        ╲▁▁▁▁▁▁    `half` lines to the widest point
//! ╲        ╱      ╲
//!  ╲▁▁▁▁▁▁╱        ╲  and `half` more, the last with the lower edge
//!         ╲        ╱
//!          ╲▁▁▁▁▁▁╱
//! ```
//!
//! Cells are numbered: zero is the middle, then the members in the order they joined, then the
//! seats that are still empty.

mod text;

pub use text::{Member, Middle, Part, State, Tag, Text};

/// Where a cell is, counted from the middle. A row is half a cell, so a neighbour in the next
/// column is one row up or down, and one in the same column two.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Seat {
    pub column: i32,
    pub row: i32,
}

impl Seat {
    /// The seats from the middle outwards. Every ring fills from its sides to its top and bottom,
    /// because a panel has more room beside the middle than above it.
    fn all() -> impl Iterator<Item = Self> {
        std::iter::once(Self { column: 0, row: 0 }).chain((1..).flat_map(Self::ring))
    }

    fn ring(ring: i32) -> Vec<Self> {
        let mut seats = Vec::new();
        for column in -ring..=ring {
            let end = 2 * ring - column.abs();
            let step = if column.abs() == ring { 2 } else { 2 * end };
            let rows = (-end..=end).step_by(usize::try_from(step).unwrap_or(1));
            seats.extend(rows.map(|row| Self { column, row }));
        }
        seats.sort_by_key(|seat| (-seat.column.abs(), seat.row.abs(), seat.row, seat.column));
        seats
    }

    fn next_to(self, side: Side) -> Self {
        let (column, row) = side.step();
        Self {
            column: self.column + column,
            row: self.row + row,
        }
    }
}

/// The sides of a cell, clockwise from the top.
#[derive(Clone, Copy)]
enum Side {
    Top,
    UpperRight,
    LowerRight,
    Bottom,
    LowerLeft,
    UpperLeft,
}

impl Side {
    const ALL: [Self; 6] = [
        Self::Top,
        Self::UpperRight,
        Self::LowerRight,
        Self::Bottom,
        Self::LowerLeft,
        Self::UpperLeft,
    ];

    /// The way to the neighbour that shares this side.
    fn step(self) -> (i32, i32) {
        match self {
            Self::Top => (0, -2),
            Self::UpperRight => (1, -1),
            Self::LowerRight => (1, 1),
            Self::Bottom => (0, 2),
            Self::LowerLeft => (-1, 1),
            Self::UpperLeft => (-1, -1),
        }
    }

    fn shape(self) -> Shape {
        match self {
            Self::Top | Self::Bottom => Shape::Low,
            Self::UpperRight | Self::LowerLeft => Shape::Falling,
            Self::LowerRight | Self::UpperLeft => Shape::Rising,
        }
    }
}

/// The size of a comb and of the cells in it. All cells are alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub rings: usize,
    /// How many cells lie above each other, from the highest to the lowest.
    pub stack: usize,
    /// How long the upper and the lower edge of a cell are.
    pub top: usize,
    /// Half the height of a cell, at least one.
    pub half: usize,
}

impl Size {
    /// The fewest rings that hold everyone, then the highest cells, then the widest. When even the
    /// lowest cells do not fit, the comb is larger than the panel.
    pub fn fitting(members: usize, width: usize, height: usize) -> Self {
        let rings = (1..).find(|&rings| members <= 3 * rings * (rings + 1));
        let rings = rings.unwrap_or(1);
        let columns = 2 * rings + 1;
        // Only the last six seats of a ring are above and below the ring within. Until one of
        // them is taken, the cells can be higher.
        let stack = if rings > 1 && members <= 3 * rings * (rings + 1) - 6 {
            columns - 2
        } else {
            columns
        };
        let widest = |half: usize| {
            let top = width.saturating_sub((columns + 1) * half) / columns;
            // In a low and wide panel a cell would otherwise be a flat bar.
            top.min((8 * half).max(16))
        };
        let highest = height.saturating_sub(1) / (2 * stack);
        for half in (1..=highest.max(1)).rev() {
            let top = widest(half);
            // A mark and the start of a name; a higher cell has a state to say, and is no needle.
            let least = if half == 1 { 5 } else { (2 * half).max(8) };
            if top >= least {
                return Self {
                    rings,
                    stack,
                    top,
                    half,
                };
            }
        }
        // As wide as a short name needs, since some cells are out of view anyway.
        let top = width.saturating_sub(2).clamp(1, 8);
        Self {
            rings,
            stack,
            top,
            half: 1,
        }
    }

    /// The width of the whole comb.
    pub fn width(self) -> usize {
        (2 * self.rings + 1) * self.top + (2 * self.rings + 2) * self.half
    }

    /// The height of the whole comb.
    pub fn height(self) -> usize {
        2 * self.half * self.stack + 1
    }

    /// How many characters the border of a cell has.
    pub fn border(self) -> usize {
        2 * self.top + 4 * self.half
    }

    /// How many characters fit between the sides of a cell in one of its lines.
    pub fn line(self, line: usize) -> usize {
        self.top + 2 * line.min((2 * self.half).saturating_sub(line + 1))
    }

    fn cell_width(self) -> usize {
        self.top + 2 * self.half
    }

    /// Where the characters of a side are, clockwise, from the upper left corner of the cell.
    fn side(self, side: Side) -> impl Iterator<Item = (usize, usize)> {
        let Self { top, half, .. } = self;
        let length = match side {
            Side::Top | Side::Bottom => top,
            _ => half,
        };
        (0..length).map(move |i| match side {
            Side::Top => (half + i, 0),
            Side::UpperRight => (half + top + i, 1 + i),
            Side::LowerRight => (2 * half + top - 1 - i, half + 1 + i),
            Side::Bottom => (half + top - 1 - i, 2 * half),
            Side::LowerLeft => (half - 1 - i, 2 * half - i),
            Side::UpperLeft => (i, half - i),
        })
    }
}

/// How much of the work is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Share {
    pub done: usize,
    pub all: usize,
}

impl Share {
    /// How much of `length` is done. It is empty only when nothing is, and full only when all is.
    pub fn of(self, length: usize) -> usize {
        if self.done == 0 || self.all == 0 {
            0
        } else if self.done >= self.all {
            length
        } else {
            let part = self.done as u128 * length as u128 / self.all as u128;
            let part = usize::try_from(part).unwrap_or(length);
            part.max(1).min(length.saturating_sub(1))
        }
    }
}

/// Why a cell should own the edges it shares, the weakest reason first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Claim {
    Empty,
    /// Nothing happens here: the work is done or waits.
    Done,
    Working,
    /// It got new work or reported in the shown round.
    News,
    NeedsYou,
    Chosen,
}

/// How a character of a border runs: `╱`, `╲` or `▁`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Rising,
    Falling,
    Low,
}

/// One character of a border.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub x: u16,
    pub y: u16,
    pub shape: Shape,
    /// The cell that decides how it looks.
    pub owner: usize,
    /// The cell on its other side.
    pub other: Option<usize>,
    /// It belongs to the part of the middle's border that shows what is done.
    pub done: bool,
}

/// What lies between the sides of a cell in one line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub x: u16,
    pub y: u16,
    pub width: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

struct Cell {
    seat: Seat,
    /// The upper left corner, or `None` when the cell is not wholly in the panel.
    corner: Option<(u16, u16)>,
}

/// A comb laid out in a panel.
pub struct Comb {
    view: View,
    cells: Vec<Cell>,
    members: usize,
}

/// Where a comb lies in its panel, for the next one to stay there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    size: Size,
    panel: (u16, u16),
    /// Where the cell in the middle starts, which may be outside the panel.
    middle: (i64, i64),
}

impl Comb {
    /// `may_join` more members can still come; the first ring shows an empty seat for each. A comb
    /// larger than the panel is moved as far as the chosen cell needs.
    pub fn new(members: usize, may_join: usize, chosen: usize, width: u16, height: u16) -> Self {
        Self::after(None, members, may_join, chosen, width, height)
    }

    /// Like [`Self::new`], but from where the comb lay `before`, unless its size or its panel is
    /// another one now. So it stays where it is while the chosen cell is in view.
    pub fn after(
        before: Option<View>,
        members: usize,
        may_join: usize,
        chosen: usize,
        width: u16,
        height: u16,
    ) -> Self {
        let size = Size::fitting(members, width.into(), height.into());
        let empty = 6_usize.saturating_sub(members).min(may_join);
        let seats: Vec<_> = Seat::all().take(1 + members + empty).collect();
        let Size { top, half, .. } = size;
        let chosen = seats.get(chosen).copied().unwrap_or(seats[0]);
        let across = Axis {
            panel: width,
            step: top + half,
            cell: size.cell_width(),
        };
        let down = Axis {
            panel: height,
            step: half,
            cell: 2 * half + 1,
        };
        let panel = (width, height);
        let before = before.filter(|view| view.size == size && view.panel == panel);
        let (left, above) = before.map(|view| view.middle).unzip();
        let left = across.start(size.width(), chosen.column, left);
        let above = down.start(size.height(), chosen.row, above);
        let place = |seat: Seat| {
            let corner = across
                .place(left, seat.column)
                .zip(down.place(above, seat.row));
            Cell { seat, corner }
        };
        Self {
            view: View {
                size,
                panel,
                middle: (left, above),
            },
            cells: seats.into_iter().map(place).collect(),
            members,
        }
    }

    pub fn size(&self) -> Size {
        self.view.size
    }

    pub fn view(&self) -> View {
        self.view
    }

    /// Where a cell is in the comb. It stays there when others join.
    pub fn seat(&self, cell: usize) -> Option<Seat> {
        Some(self.cells.get(cell)?.seat)
    }

    /// The cells in view, empty seats included.
    pub fn drawn(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.cells.len()).filter(|&cell| self.corner(cell).is_some())
    }

    /// The members whose cells are not in view.
    pub fn out_of_view(&self) -> impl Iterator<Item = usize> + '_ {
        (1..=self.members).filter(|&cell| self.corner(cell).is_none())
    }

    /// The lines of a cell from the top. The last one also holds the lower edge.
    pub fn lines(&self, cell: usize) -> impl Iterator<Item = Line> + '_ {
        let size = self.size();
        self.corner(cell).into_iter().flat_map(move |(x, y)| {
            (0..2 * size.half).map(move |line| {
                let width = size.line(line);
                Line {
                    x: x + small((size.cell_width() - width) / 2),
                    y: y + 1 + small(line),
                    width: small(width),
                }
            })
        })
    }

    /// The point in the middle of a cell.
    pub fn center(&self, cell: usize) -> Option<(u16, u16)> {
        let (x, y) = self.corner(cell)?;
        Some((
            x + small(self.size().cell_width() / 2),
            y + small(self.size().half),
        ))
    }

    /// Every character of every border, once. Of two cells the one with the greater claim owns
    /// it, and of two alike the one with the lower number. What is done of the middle's border
    /// comes before every claim.
    pub fn edges(&self, share: Share, claim: impl Fn(usize) -> Claim) -> Vec<Edge> {
        let cells = self.drawn();
        cells
            .flat_map(|cell| self.border(cell, share, &claim))
            .collect()
    }

    /// The part of a cell's border that no cell with a lower number has.
    fn border(&self, cell: usize, share: Share, claim: impl Fn(usize) -> Claim) -> Vec<Edge> {
        let mut edges = Vec::new();
        let Some((left, above)) = self.corner(cell) else {
            return edges;
        };
        let size = self.size();
        let done = share.of(size.border());
        let mut before = 0;
        for side in Side::ALL {
            let beside = self.cells[cell].seat.next_to(side);
            let other = self.drawn().find(|&other| self.cells[other].seat == beside);
            let first = before;
            before += size.side(side).count();
            if other.is_some_and(|other| other < cell) {
                // The other cell has it already.
                continue;
            }
            let loses = other.filter(|&other| claim(other) > claim(cell));
            for (i, (x, y)) in size.side(side).enumerate() {
                let done = cell == 0 && first + i < done;
                let (owner, other) = match loses {
                    Some(other) if !done => (other, Some(cell)),
                    _ => (cell, other),
                };
                edges.push(Edge {
                    x: left + small(x),
                    y: above + small(y),
                    shape: side.shape(),
                    owner,
                    other,
                    done,
                });
            }
        }
        edges
    }

    /// The nearest cell in a direction, the middle or a member. Of two alike it is the one closer
    /// to the middle. Up and down go no further aside than the next column.
    pub fn toward(&self, cell: usize, arrow: Arrow) -> Option<usize> {
        let from = self.seat(cell).filter(|_| cell <= self.members)?;
        let beside = |to: Seat| (to.column - from.column).abs() <= 1;
        let onward = |to: Seat| match arrow {
            Arrow::Up => to.row < from.row && beside(to),
            Arrow::Down => to.row > from.row && beside(to),
            Arrow::Left => to.column < from.column,
            Arrow::Right => to.column > from.column,
        };
        let near = |to: Seat| {
            let away = (to.column - from.column).abs();
            (
                away,
                (to.row - from.row).abs(),
                to.column.abs(),
                to.row.abs(),
            )
        };
        (0..=self.members)
            .filter(|&to| onward(self.cells[to].seat))
            .min_by_key(|&to| near(self.cells[to].seat))
    }

    /// The cell at a point of the panel, the middle or a member. A border belongs to the cell that
    /// owns it with these claims, as in [`Self::edges`].
    pub fn hit(
        &self,
        x: u16,
        y: u16,
        share: Share,
        claim: impl Fn(usize) -> Claim,
    ) -> Option<usize> {
        let width = small(self.size().cell_width());
        let height = small(2 * self.size().half + 1);
        let is_near = |(left, above): (u16, u16)| {
            (left..left + width).contains(&x) && (above..above + height).contains(&y)
        };
        let near = |&cell: &usize| self.corner(cell).is_some_and(is_near);
        let near: Vec<_> = self.drawn().filter(near).collect();
        let mut edges = near
            .iter()
            .flat_map(|&cell| self.border(cell, share, &claim));
        let edge = edges.find(|edge| (edge.x, edge.y) == (x, y));
        let is_here = |line: Line| line.y == y && (line.x..line.x + line.width).contains(&x);
        let inside = || near.iter().find(|&&cell| self.lines(cell).any(is_here));
        let cell = edge.map(|edge| edge.owner).or_else(|| inside().copied());
        cell.filter(|&cell| cell <= self.members)
    }

    fn corner(&self, cell: usize) -> Option<(u16, u16)> {
        self.cells.get(cell)?.corner
    }
}

/// One direction of the panel.
struct Axis {
    panel: u16,
    /// From one column or row of the comb to the next.
    step: usize,
    /// How long a cell is.
    cell: usize,
}

impl Axis {
    /// Where the cell in the middle starts, with the comb centred. If it is longer than the panel
    /// it moves from where it was `before` until the chosen cell is in view.
    fn start(&self, comb: usize, chosen: i32, before: Option<i64>) -> i64 {
        let (panel, cell) = (i64::from(self.panel), long(self.cell));
        let centred = (panel - cell).div_euclid(2);
        if long(comb) <= panel {
            return centred;
        }
        let start = before.unwrap_or(centred);
        let at = start + i64::from(chosen) * long(self.step);
        start + at.clamp(0, (panel - cell).max(0)) - at
    }

    /// Where a cell starts, or `None` if it is not wholly in the panel.
    fn place(&self, start: i64, position: i32) -> Option<u16> {
        let at = start + i64::from(position) * long(self.step);
        let ends_inside = at + long(self.cell) <= i64::from(self.panel);
        u16::try_from(at).ok().filter(|_| ends_inside)
    }
}

fn long(length: usize) -> i64 {
    i64::try_from(length).unwrap_or(i64::MAX)
}

/// A length within a cell. A cell in view is no larger than its panel.
fn small(length: usize) -> u16 {
    u16::try_from(length).unwrap_or(u16::MAX)
}
