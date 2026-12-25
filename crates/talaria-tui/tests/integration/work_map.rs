//! The shared branch map, filled with work that is neither a plan nor a workflow run.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
};
use talaria_core::work_map::{Piece, WorkMap};
use talaria_tui::{
    work_map::{Card, Map, Steps, split},
    workflow_view::WorkflowTheme,
};

#[derive(PartialEq, Eq, Hash)]
enum Key {
    Goal,
    Piece(u8),
}

fn piece(key: Key, title: &str, state: &str, foot: &str, parents: Vec<Key>) -> Piece<Key> {
    Piece {
        key,
        title: title.into(),
        state: state.into(),
        foot: foot.into(),
        parents,
    }
}

/// Two rounds of work. The second round joined the two pieces of the first.
fn rounds() -> WorkMap<Key> {
    use Key::{Goal, Piece as P};
    let goal = piece(Goal, "Goal", "◐ working", "you", vec![]);
    let trace = piece(P(3), "Trace the wait", "◐ working", "heron", vec![P(1)]);
    let join = piece(P(4), "Join both", "○ waiting", "", vec![P(1), P(2)]);
    WorkMap::new(
        goal,
        [
            piece(P(1), "Catch the hang", "✓ done", "heron", vec![Goal]),
            piece(P(2), "Check the pool", "✓ done", "plover", vec![Goal]),
            trace,
            join,
        ],
        3,
    )
}

fn theme() -> WorkflowTheme {
    WorkflowTheme {
        muted: Style::new().dim(),
        ..WorkflowTheme::default()
    }
}

fn draw(work: &WorkMap<Key>, width: u16, height: u16, steps: Option<Steps<'_>>) -> Buffer {
    let area = Rect::new(0, 0, width, height);
    let mut buffer = Buffer::empty(area);
    let mut map = Map::from_work(area, work);
    let marks: &[&str] = if let Some(steps) = steps {
        map = map.with_steps(steps);
        &["round 2", "R2"]
    } else {
        &[]
    };
    map.draw_tree(
        |index, row| {
            let selected = index == work.selected();
            let is_new = matches!(work.piece(row).key, Key::Piece(3 | 4)) && !row.is_reference;
            Card {
                marks: marks
                    .iter()
                    .filter(|_| is_new)
                    .map(|m| (*m).into())
                    .collect(),
                ..Card::of(work.piece(row), row, selected, Style::new())
            }
        },
        None,
        &theme(),
        None,
        &mut buffer,
    );
    buffer
}

fn rows(buffer: &Buffer) -> Vec<String> {
    let area = buffer.area;
    (0..area.height)
        .map(|y| (0..area.width).map(|x| buffer[(x, y)].symbol()).collect())
        .collect()
}

#[test]
fn rounds_name_the_columns_and_mark_the_new_pieces() {
    let headings = ["Start", "Round 1", "Round 2"].map(String::from);
    let steps = Steps {
        headings: &headings,
        now: Some(2),
    };
    let work = rounds();
    let wide = draw(&work, 84, 15, Some(steps));
    assert_eq!(
        rows(&wide),
        [
            "┌ Branch map ──────────────────────────────────────────────────────────────────────┐",
            "│   Start                       Round 1                     Round 2                │",
            "│                             ┌─ Catch the hang ─────┐    ┏━ > Trace the wait ━━━┓ │",
            "│                          ┌──┤ ✓ done               ├─┬──┨ ◐ working    round 2 ┃ │",
            "│                          │  └─ heron ──────────────┘ │  ┗━ heron ━━━━━━━━━━━━━━┛ │",
            "│                          │                           │                           │",
            "│ ┌─ Goal ───────────────┐ │                           │  ┌─ Join both ──────────┐ │",
            "│ │ ◐ working            ├─┤                           └──┤ ○ waiting    round 2 │ │",
            "│ └─ you ────────────────┘ │                              └──────────────────────┘ │",
            "│                          │                                                       │",
            "│                          │  ┌─ Check the pool ─────┐    ┌─ Join both ──────────┐ │",
            "│                          └──┤ ✓ done               ├────┤ ↗ Reference          │ │",
            "│                             └─ plover ─────────────┘    └──────────────────────┘ │",
            "│                                                                                  │",
            "└──────────────────────────────────────────────────────────────────────────────────┘",
        ]
    );
    for (y, text, modifier) in [
        (1, "Round 1", Modifier::DIM),
        (1, "Round 2", Modifier::BOLD),
        (3, "◐ working", Modifier::empty()),
        (3, "round 2", Modifier::BOLD),
        (4, " heron ━", Modifier::empty()),
        (7, "round 2", Modifier::BOLD),
        (12, " plover ", Modifier::DIM),
    ] {
        let row = &rows(&wide)[y];
        let x = row[..row.find(text).unwrap()].chars().count() as u16;
        assert_eq!(wide[(x, y as u16)].modifier, modifier, "{text} in row {y}");
    }

    // A narrower map drops a column and takes the shorter mark.
    let narrow = draw(&work, 44, 11, Some(steps));
    assert_eq!(
        rows(&narrow),
        [
            "┌ Branch map ──────────────────────────────┐",
            "│   Round 1               Round 2          │",
            "│ ┌─ Catch the hang┐    ┏━ > Trace the wa┓ │",
            "│ │ ✓ done         ├─┬──┨ ◐ working   R2 ┃ │",
            "│ └─ heron ────────┘ │  ┗━ heron ━━━━━━━━┛ │",
            "│                    │                     │",
            "│                    │  ┌─ Join both ────┐ │",
            "│                    └──┤ ○ waiting   R2 │ │",
            "│                       └────────────────┘ │",
            "│↓ more branches  ·  ← earlier             │",
            "└──────────────────────────────────────────┘",
        ]
    );
}

#[test]
fn headings_and_marks_fit_every_size() {
    let headings = ["Start", "Round 1", "Round 2"].map(String::from);
    let steps = Steps {
        headings: &headings,
        now: Some(1),
    };
    for (width, height) in (20..100).flat_map(|w| (2..16).map(move |h| (w, h))) {
        let shown = rows(&draw(&rounds(), width, height, Some(steps)));
        let edges = |row: &String| (row.chars().next(), row.chars().last());
        assert_eq!(edges(&shown[0]), (Some('┌'), Some('┐')), "{shown:?}");
        for row in &shown[1..shown.len() - 1] {
            assert_eq!(edges(row), (Some('│'), Some('│')), "{shown:?}");
        }
        assert_eq!(edges(&shown[shown.len() - 1]), (Some('└'), Some('┘')));
    }
}

#[test]
fn without_steps_the_map_shows_the_path_to_the_focus_and_no_marks() {
    let shown = rows(&draw(&rounds(), 84, 15, None));
    assert!(shown[1].starts_with("│Goal / Catch the hang / Trace the wait "));
    assert!(shown.iter().all(|row| !row.contains("round")), "{shown:?}");
}

/// The plan moves with the cards alone and a run moves with the drawn map.
#[test]
fn a_panel_too_low_for_a_card_has_no_loose_lines() {
    let mut work = rounds();
    for selected in 0..5 {
        work.select(selected);
        for height in 3..7 {
            let drawn = rows(&draw(&work, 60, height, None));
            // Inside the border there is the path, and nothing below it.
            for row in &drawn[2..drawn.len() - 1] {
                let inside = row.trim_matches('│').trim();
                assert!(
                    inside.is_empty() || inside.contains("more branches"),
                    "{height} high\n{}",
                    drawn.join("\n")
                );
            }
        }
    }
}

#[test]
fn up_and_down_reach_the_same_card_with_and_without_a_drawn_map() {
    for folded in [None, Some(1)] {
        let mut work = rounds();
        if let Some(row) = folded {
            work.select(row);
            assert!(work.fold(true));
        }
        for index in 0..work.rows().len() {
            for down in [false, true] {
                work.select(index);
                let drawn = Map::from_work(Rect::new(0, 0, 84, 15), &work).vertical(!down);
                work.vertical(down);
                assert_eq!(drawn.unwrap_or(index), work.selected(), "{index} {down}");
            }
        }
    }
}

#[test]
fn a_map_shares_its_width_with_the_inspector_from_78_columns() {
    for (width, min_inspector, expected) in [
        (77, 28, None),
        (78, 28, Some((49, 28))),
        (104, 31, Some((69, 34))),
        (120, 28, Some((79, 40))),
        (200, 28, Some((152, 47))),
    ] {
        let area = Rect::new(3, 2, width, 20);
        let widths = split(area, min_inspector).map(|(map, inspector)| {
            assert_eq!((map.x, inspector.right()), (area.x, area.right()));
            assert_eq!(map.right() + 1, inspector.x, "one empty column between");
            assert_eq!((map.y, map.height), (inspector.y, inspector.height));
            (map.width, inspector.width)
        });
        assert_eq!(widths, expected, "{width} columns");
    }
}
