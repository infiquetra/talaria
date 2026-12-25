//! The honeycomb of a swarm, which the run view opens on.

use crate::{
    swarm_story::{self as story, Story, shutdown},
    swarm_view::{
        Seat, TAB, answered, budget_gone, notice, one_piece, pretty_eq, resolved, show, stuck,
        text, themed,
    },
};
use crossterm::event::KeyCode::{Char, Down, End, Enter, Esc, F, Home, Left, PageDown, Right, Up};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Color, Modifier},
};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
use talaria_tui::{
    keys::KeyMap,
    theme::{
        ColorDepth, Motion,
        surfaces::{ViewStyles, tokens},
    },
    workflow_view::{SwarmMotions, WorkflowView},
};
use talaria_workflow::{
    engine::AgentOutcome,
    progress::{
        ProgressEffect, ProgressInput, ProgressKey, RunProgress,
        live::update,
        swarm_view::{Focus, SwarmKey, Tab},
    },
};
use unicode_width::UnicodeWidthStr;

fn see(told: &Story, what: &str, width: u16, height: u16) -> Seat {
    Seat::first(told, what, width, height)
}

const BIRDS: [&str; 16] = [
    "heron", "plover", "kestrel", "curlew", "dunlin", "avocet", "bittern", "crane", "dipper",
    "egret", "finch", "godwit", "ibis", "jackdaw", "knot", "lapwing",
];

fn bird(n: usize) -> String {
    match n / BIRDS.len() {
        0 => format!("@{}", BIRDS[n]),
        more => format!("@{}-{}", BIRDS[n % BIRDS.len()], more + 1),
    }
}

/// A swarm with a member for each of its pieces, at work: a third is done, two were cut short or
/// failed, and one needs a person.
pub fn crowd(members: usize) -> Story {
    let charter = story::charter(
        "Check every part of the parser against its specification.",
        &["Every part has a verdict."],
        16,
    );
    let mut told = story::Teller::open("crowd", charter);
    // A swarm has 60 sessions, so no plan has more pieces. The board alone tells of the others.
    let started = members.min(40);
    let pieces: Vec<_> = (0..started)
        .map(|n| {
            json!({"piece": format!("p{n}"), "worker": bird(n), "title": format!("Check part {} of the parser", n + 1),
                "from": "goal", "needs": [], "why": "It was not checked.", "brief": "Check it.", "done_when": "It has a verdict."})
        })
        .collect();
    let first = story::plans("Everyone takes one part.", json!([]), pieces.into());
    told.end(1.0, "coordinator #1", 1_000, first);
    let label = |n: usize| format!("{} p{n}", bird(n));
    let done = started / 3;
    for n in 0..done {
        let found = story::found(&format!("Part {} is as the specification says.", n + 1));
        told.end(2.0 + n as f64 / 10.0, &label(n), 1_000, found);
    }
    if started > done + 2 {
        told.loses(20.0, &label(done + 1));
    }
    let mut told = told.goes_on(21.0);
    for n in started..members {
        let mut lines = vec![
            json!({"by": "coordinator", "type": "piece", "piece": format!("p{n}"), "worker": bird(n),
            "title": format!("Check part {} of the parser", n + 1), "why": "It was not checked.", "from": "goal",
            "needs": [], "brief": "Check it.", "done_when": "It has a verdict."}),
        ];
        if n % 3 == 0 {
            lines.push(
                json!({"by": bird(n), "type": "result", "piece": format!("p{n}"),
                "outcome": "completed", "summary": "It is as the specification says.", "not_done": []}),
            );
        }
        for mut line in lines {
            line["v"] = 1.into();
            line["n"] = (told.board.len() + 1).into();
            line["swarm"] = 1.into();
            line["after"] = serde_json::Value::Null;
            told.board.push(serde_json::from_value(line).unwrap());
        }
    }
    told.moments.last_mut().unwrap().board = told.board.len();
    told
}

fn comb(members: usize, width: u16, height: u16) -> Seat {
    see(&crowd(members), "now", width, height)
}

#[test]
fn the_comb_looks_like_this() {
    let told = shutdown();
    let mut wide = see(&told, "@dunlin timer lost", 120, 40);
    wide.press(Char('a'));
    pretty_eq(
        &wide.text(),
        include_str!("../snapshots/swarm/comb-120x40.txt"),
    );
    let mut standard = see(&told, "coordinator #7", 80, 24);
    standard.focus("force");
    pretty_eq(
        &standard.text(),
        include_str!("../snapshots/swarm/comb-80x24.txt"),
    );
    let least = see(&told, "finished", 60, 20);
    pretty_eq(
        &least.text(),
        include_str!("../snapshots/swarm/comb-60x20.txt"),
    );

    pretty_eq(
        &comb(1, 80, 24).text(),
        include_str!("../snapshots/swarm/comb-1.txt"),
    );
    pretty_eq(
        &comb(6, 80, 24).text(),
        include_str!("../snapshots/swarm/comb-6.txt"),
    );
    pretty_eq(
        &comb(7, 80, 24).text(),
        include_str!("../snapshots/swarm/comb-7.txt"),
    );
    pretty_eq(
        &comb(18, 120, 40).text(),
        include_str!("../snapshots/swarm/comb-18.txt"),
    );
    pretty_eq(
        &comb(19, 120, 40).text(),
        include_str!("../snapshots/swarm/comb-19.txt"),
    );
    pretty_eq(
        &comb(30, 120, 40).text(),
        include_str!("../snapshots/swarm/comb-30.txt"),
    );
    pretty_eq(
        &comb(64, 200, 60).text(),
        include_str!("../snapshots/swarm/comb-64.txt"),
    );
    pretty_eq(
        &comb(64, 80, 24).text(),
        include_str!("../snapshots/swarm/comb-64-small.txt"),
    );
}

#[test]
fn a_run_opens_on_the_comb_and_tab_goes_round() {
    let told = shutdown();
    let mut seat = see(&told, "@dunlin timer lost", 120, 40);
    seat.focus("wait");
    let mut shown = Vec::new();
    for _ in 0..5 {
        let rows = seat.text();
        shown.push((seat.state.swarm.tab().unwrap(), rows.contains("[Swarm]")));
        seat.press(TAB);
        assert_eq!(seat.focused(), "wait");
    }
    let tabs: Vec<_> = shown.iter().map(|(tab, _)| *tab).collect();
    assert_eq!(
        tabs,
        [Tab::Swarm, Tab::Map, Tab::Team, Tab::Board, Tab::Swarm]
    );
    assert!(shown[0].1 && !shown[1].1, "{shown:?}");

    // Someone who selects another agent in the list finds its piece here.
    let mut seat = see(&told, "@dunlin timer lost", 120, 40);
    seat.focus("wait");
    show(&mut seat, Tab::Agents);
    seat.keys(&[Down, TAB]);
    assert_eq!(seat.state.swarm.tab(), Some(Tab::Swarm));
    assert_ne!(seat.focused(), "wait");
    // A page belongs to the tab it was opened on.
    seat.keys(&[Enter, TAB]);
    assert_eq!(
        (seat.state.swarm.tab(), seat.state.swarm.page),
        (Some(Tab::Map), None)
    );
}

#[test]
fn the_map_opens_the_fold_that_hides_the_piece_in_focus() {
    let mut seat = Seat::open(&shutdown(), "finished", 120, 40);
    seat.focus("hang");
    seat.press(Char(' '));
    show(&mut seat, Tab::Swarm);
    // A fold hides nothing here.
    seat.focus("proof");
    seat.press(TAB);
    assert_eq!(seat.state.swarm.tab(), Some(Tab::Map));
    assert_eq!(seat.focused(), "proof");
    assert!(seat.text().contains("> Put the findin"), "{}", seat.text());
}

/// Who is in focus.
fn name(seat: &Seat) -> String {
    match &seat.state.swarm.focus {
        Focus::Piece(id) => seat.state.swarm.piece_now(id).unwrap().worker.clone(),
        _ => " Goal".into(),
    }
}

/// Every cell the arrow keys reach from the middle, by what is in focus there.
fn reached(seat: &mut Seat) -> BTreeSet<String> {
    seat.go(Focus::Coordinator);
    let mut found = BTreeSet::from([seat.focused().to_owned()]);
    let mut open = vec![seat.state.swarm.focus.clone()];
    while let Some(focus) = open.pop() {
        for key in [Up, Down, Left, Right] {
            seat.go(focus.clone());
            let rows = seat.cells();
            // The lowest cells have room for the start of a name.
            let name = name(seat);
            let start: String = name.chars().skip(1).take(4).collect();
            let shows = start == "Goal" || rows.contains(&start);
            assert!(shows, "{name} is not on the screen\n{rows}");
            seat.press(key);
            if found.insert(seat.focused().to_owned()) {
                open.push(seat.state.swarm.focus.clone());
            }
        }
    }
    found
}

#[test]
fn the_arrow_keys_reach_every_member() {
    for (members, width, height) in [
        (1, 80, 24),
        (7, 80, 24),
        (18, 60, 20),
        (30, 120, 40),
        (64, 200, 60),
        (64, 80, 24),
    ] {
        let mut seat = comb(members, width, height);
        let found = reached(&mut seat);
        assert_eq!(
            found.len(),
            members + 1,
            "{members} at {width}x{height}: {found:?}"
        );
    }
}

#[test]
fn space_goes_through_the_pieces_of_a_member() {
    let told = shutdown();
    let mut seat = see(&told, "finished", 120, 40);
    seat.focus("hang");
    let mut way = vec![];
    for _ in 0..4 {
        assert!(seat.text().contains("Space Next piece"), "{}", seat.text());
        seat.press(Char(' '));
        way.push(seat.focused().to_owned());
    }
    assert_eq!(way, ["wait", "proof", "hang", "wait"]);
    // On a page too.
    seat.keys(&[Enter, PageDown, Char(' ')]);
    assert_eq!((seat.focused(), seat.state.swarm.page), ("proof", Some(0)));
    seat.press(Esc);
    // The middle is the coordinator and the goal.
    seat.go(Focus::Coordinator);
    seat.press(Char(' '));
    assert_eq!(seat.focused(), "goal");
    seat.press(Char(' '));
    assert_eq!(seat.focused(), "coordinator");

    let mut seat = see(&told, "coordinator #1", 120, 40);
    seat.focus("hang");
    assert!(!seat.text().contains("Space"), "{}", seat.text());
    seat.press(Char(' '));
    assert_eq!(notice(&seat), "This member has one piece so far.");
}

#[test]
fn a_click_selects_a_cell_and_a_second_one_opens_it() {
    let told = shutdown();
    let mut seat = see(&told, "finished", 120, 40);
    let at = seat.find("@curlew");
    assert!(seat.click(at));
    assert_eq!((seat.focused(), seat.state.swarm.page), ("test", None));
    assert!(seat.click(at));
    assert_eq!((seat.focused(), seat.state.swarm.page), ("test", Some(0)));
    seat.press(Esc);
    // The middle is the goal once there is an answer.
    let at = seat.find("Coordinator  ");
    assert!(
        !seat.click(Position::new(at.x, at.y + 5)),
        "nothing is there"
    );
    let at = seat.find("answered");
    seat.click(at);
    assert_eq!(seat.focused(), "goal");
    for (name, tab) in [
        ("Map", Tab::Map),
        ("Team", Tab::Team),
        ("Board", Tab::Board),
    ] {
        let mut seat = see(&told, "finished", 120, 40);
        let at = seat.find(name);
        seat.click(at);
        assert_eq!(seat.state.swarm.tab(), Some(tab));
    }
}

/// A swarm of `members` with short names, who all began at the same time.
fn flat(members: usize) -> story::Teller {
    let mut told = story::Teller::open("flat", story::charter("Find it.", &["It is known."], 16));
    let pieces = (0..members).map(|n| {
        json!({"piece": format!("p{n}"), "worker": format!("@w{n}"), "title": format!("T{n}"), "from": "goal",
            "needs": [], "why": "Because.", "brief": "Look.", "done_when": "It is seen."})
    });
    let pieces = json!(pieces.collect::<Vec<_>>());
    told.end(
        1.0,
        "coordinator #1",
        1_000,
        story::plans("Look.", json!([]), pieces),
    );
    told
}

/// Where the name of a member is in the comb, unless it is cut or out of view.
fn name_of(rows: &str, n: usize) -> Option<Position> {
    let names = [format!(" w{n} "), format!("@w{n} ")];
    rows.lines().enumerate().skip(5).find_map(|(y, row)| {
        // A name may reach the side of its cell.
        let row = row.split("│ │").next()?.replace('╲', " ");
        let start = names.iter().find_map(|name| row.find(name))?;
        Some(Position::new(row[..start].width() as u16 + 1, y as u16))
    })
}

#[test]
fn a_second_click_finds_the_cell_of_the_first_in_a_comb_that_was_moved() {
    let mut tried = 0;
    for (members, width, height) in [(30, 80, 24), (50, 80, 24), (50, 60, 20), (18, 40, 16)] {
        let mut seat = see(&flat(members).stop(), "coordinator #1", width, height);
        for from in (0..members).step_by(3) {
            let go = |seat: &mut Seat| {
                seat.focus(&format!("p{from}"));
                seat.text()
            };
            let rows = go(&mut seat);
            for n in (0..members).filter(|&n| n != from) {
                let Some(at) = name_of(&rows, n) else {
                    continue;
                };
                tried += 1;
                let piece = format!("p{n}");
                assert!(seat.click(at));
                assert_eq!(seat.focused(), piece, "from p{from}\n{rows}");
                let after = seat.text();
                // The mark of the chosen cell takes two columns before its name.
                let there = name_of(&after, n).filter(|p| p.y == at.y && p.x.abs_diff(at.x) < 3);
                assert!(there.is_some(), "from p{from} to {piece}\n{rows}{after}");
                assert!(seat.click(at));
                assert_eq!((seat.focused(), seat.state.swarm.page), (&*piece, Some(0)));
                seat.press(Esc);
                assert_eq!(go(&mut seat), rows, "it goes back the same way");
            }
        }
    }
    assert!(tried > 200, "{tried}");
}

/// A character of the comb between two cells.
struct Side {
    at: Position,
    /// The pieces on its left and on its right.
    between: [String; 2],
    colour: Color,
}

fn painted(seat: &Seat, styles: &ViewStyles) -> Buffer {
    let mut buffer = Buffer::empty(seat.area);
    let theme = styles.workflow_theme();
    WorkflowView::render_themed(seat.area, &mut buffer, &seat.state, &theme, styles);
    buffer
}

/// Every slanted side in the comb that divides two members.
fn sides(seat: &Seat, styles: &ViewStyles) -> Vec<Side> {
    let buffer = painted(seat, styles);
    let piece = |x: u16, y: u16| {
        let is_side = ["╱", "╲", "▁"].contains(&buffer[(x, y)].symbol());
        match WorkflowView::click(&seat.state, seat.area, x, y) {
            _ if is_side => None,
            Some(ProgressKey::Swarm(SwarmKey::Focus(Focus::Piece(id)))) => Some(id),
            Some(ProgressKey::Swarm(SwarmKey::Open)) => Some(seat.focused().to_owned()),
            _ => None,
        }
    };
    let mut sides = Vec::new();
    for y in 1..seat.area.height - 1 {
        for x in 1..seat.area.width - 1 {
            let cell = &buffer[(x, y)];
            if ["╱", "╲"].contains(&cell.symbol())
                && let Some((left, right)) = piece(x - 1, y).zip(piece(x + 1, y))
            {
                sides.push(Side {
                    at: Position::new(x, y),
                    between: [left, right],
                    colour: cell.fg,
                });
            }
        }
    }
    sides
}

/// Of two cells one gives their side its colour: the chosen one, and then the one that needs a
/// person, before one with new work or a new result. A click there takes that cell.
#[test]
fn a_side_belongs_to_the_cell_whose_colour_it_has() {
    let styles = themed("dracula", ColorDepth::TrueColor).views;
    let theme = styles.workflow_theme();
    let warning = theme.warning.fg.unwrap();
    let focus = styles.style(tokens::WORKFLOW_PLAN_FOCUSED, theme.normal);
    let focus = focus.fg.unwrap();
    let mut told = flat(18);
    told.loses(2.0, "@w4 p4");
    let told = told.stop();
    for (chosen, width, height) in [("p9", 120, 40), ("p12", 120, 40), ("p13", 200, 50)] {
        let mut seat = see(&told, "@w4 p4 lost", width, height);
        seat.focus(chosen);
        let (mut asks, mut chose) = (0, 0);
        for Side {
            at,
            between,
            colour,
        } in sides(&seat, &styles)
        {
            let has = |piece: &str| between.iter().any(|there| there == piece);
            let owner = if has(chosen) {
                chose += 1;
                assert_eq!(colour, focus, "{between:?} at {at}");
                chosen
            } else if has("p4") {
                asks += 1;
                assert_eq!(colour, warning, "{between:?} at {at}");
                "p4"
            } else {
                assert!(![focus, warning].contains(&colour), "{between:?} at {at}");
                continue;
            };
            let mut seat = see(&told, "@w4 p4 lost", width, height);
            seat.focus(chosen);
            seat.click(at);
            assert_eq!(
                seat.focused(),
                owner,
                "{between:?} at {at}\n{}",
                seat.text()
            );
        }
        assert!(asks > 0 && chose > 0, "{asks} and {chose}\n{}", seat.text());
    }
}

#[test]
fn a_member_keeps_its_seat_when_the_person_looks_back() {
    let mut seat = see(&shutdown(), "finished", 120, 40);
    let mut seats = BTreeMap::new();
    for _ in 0..12 {
        let rows = seat.text();
        for name in ["@heron", "@plover", "@kestrel", "@curlew", "@dunlin"] {
            let comb = || rows.lines().skip(7).take(26);
            let found = comb().enumerate().find_map(|(y, row)| {
                let row: String = row.chars().take(78).collect();
                Some((y, row.split_once(name)?.0.width() / 6))
            });
            if let Some(found) = found {
                assert_eq!(*seats.entry(name).or_insert(found), found, "{name}\n{rows}");
            }
        }
        seat.press(Char('['));
    }
    assert_eq!(seats.len(), 5);
    let start = seat.text();
    assert!(
        !start.contains("@heron") && start.contains("◐ planning"),
        "{start}"
    );
}

/// The text of the cell in the middle: the row that says how things stand.
fn middle(seat: &Seat) -> String {
    let rows = seat.text();
    // The middle is chosen in none of these, so its name has no pointer.
    let rows: Vec<_> = rows.lines().skip(7).collect();
    let top = rows
        .iter()
        .position(|row| row.contains("Coordinator"))
        .unwrap();
    let start = rows[top].split("Coordinator").next().unwrap().width();
    let below = rows[top + 1..].iter().take(6);
    let cut = |row: &&str| {
        let part: String = row.chars().skip(start.saturating_sub(6)).take(24).collect();
        let sides = ['╱', '╲', '▁', ' '];
        part.trim_matches(sides)
            .split(sides)
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    };
    below.map(cut).rfind(|row| !row.is_empty()).unwrap()
}

#[test]
fn the_middle_says_how_the_run_stands() {
    let over = |told: story::Teller, outcome: &str| {
        let told = told.finish(9.0, outcome);
        let mut seat = see(&told, "finished", 120, 40);
        seat.focus("p1");
        middle(&seat)
    };
    for (outcome, answered_then, open_then) in [
        ("completed", "✓ answered", "! no answer"),
        ("completed_with_failures", "! answered", "! no answer"),
        ("failed", "✗ failed", "✗ failed"),
        ("aborted", "✗ aborted", "✗ aborted"),
        ("budget_exhausted", "! budget used up", "! budget used up"),
    ] {
        assert_eq!(over(answered(), outcome), answered_then, "{outcome}");
        assert_eq!(over(one_piece(), outcome), open_then, "{outcome}");
    }

    let told = answered().stop();
    let mut seat = see(&told, "coordinator #2", 120, 40);
    seat.focus("p1");
    assert_eq!(middle(&seat), "✓ answered");
    let told = stuck().stop();
    let mut seat = see(&told, "coordinator #4", 120, 40);
    seat.focus("p1");
    assert_eq!(middle(&seat), "✗ no answer");

    let told = shutdown();
    let mut seat = see(&told, "coordinator #5", 120, 40);
    seat.focus("hang");
    assert_eq!(middle(&seat), "5 of 6 done");
    seat.state.run_suffix = Some("paused".into());
    assert_eq!(middle(&seat), "◌ paused");
    seat.state.no_live_runner = true;
    assert_eq!(middle(&seat), "— runner stopped");
    // An earlier round is what it was.
    seat.press(Char('['));
    seat.focus("hang");
    assert!(middle(&seat).ends_with("done"), "{}", middle(&seat));

    // Nobody works while the coordinator reads the only result.
    let mut told = one_piece();
    told.end(2.0, "@heron p1", 1_000, story::found("Seen."));
    let mut seat = see(&told.stop(), "@heron p1", 120, 40);
    seat.focus("p1");
    assert_eq!(middle(&seat), "◐ planning");
}

#[test]
fn a_run_that_is_over_promises_nothing_in_the_comb() {
    let mut told = one_piece();
    told.end(2.0, "@heron p1", 1_000, budget_gone());
    let told = told.finish(3.0, "budget_exhausted");
    let mut seat = see(&told, "finished", 120, 40);
    for focus in [Focus::Coordinator, Focus::Piece("p1".into())] {
        seat.go(focus);
        let rows = seat.text();
        for promise in ["planning", "comes next", "Plans the", "working", "new work"] {
            assert!(!rows.contains(promise), "{promise}\n{rows}");
        }
        // The outline of one member and the middle, and no seat for someone who may join.
        assert_eq!(rows.matches('╱').count(), 4 * 4 - 4, "{rows}");
    }
}

/// Someone in the swarm, the coordinator, an agent beside the swarm and two at once need a person.
fn those_who_need_a_person() -> [(&'static str, Story); 4] {
    let mut leader = one_piece();
    leader.end(2.0, "@heron p1", 1_000, story::found("Seen."));
    leader.loses(3.0, "coordinator #2");
    let mut beside = one_piece();
    beside.beside(2.0, "helper");
    beside.loses(3.0, "helper");
    let mut two = one_piece();
    two.beside(2.0, "helper");
    two.loses(3.0, "helper");
    two.loses(4.0, "@heron p1");
    [
        ("@avocet needs you", crowd(12)),
        ("The coordinator needs you", leader.goes_on(21.0)),
        ("helper needs you", beside.goes_on(21.0)),
        ("2 need you", two.goes_on(21.0)),
    ]
}

/// The row that names who needs a person. It reaches over the whole screen.
fn asks(rows: &str) -> Option<&str> {
    let mut row = rows.lines().filter(|row| row.starts_with("│● "));
    let row = row.find(|row| row.contains("needs you") || row.contains("need you"));
    row.map(|row| row.trim_matches(['│', ' ']))
}

#[test]
fn whoever_needs_a_person_is_named_on_every_screen() {
    let widths = || (20..=44).step_by(3).chain([60, 80, 105, 106, 160]);
    let least = [
        "● @avoc… needs you",
        "● The c… needs you",
        "● helper needs you",
        "● 2 need you",
    ];
    for ((who, told), short) in those_who_need_a_person().into_iter().zip(least) {
        for way in [
            &[][..],
            &[TAB],
            &[Enter],
            &[Char('[')],
            &[TAB, Enter, Char('[')],
        ] {
            for (height, width) in (7..=22).flat_map(|h| widths().map(move |w| (h, w))) {
                let mut seat = see(&told, "now", width, height);
                seat.keys(way);
                let rows = seat.text();
                let line = asks(&rows);
                let line = line.unwrap_or_else(|| panic!("{who} at {width}x{height}\n{rows}"));
                let start = if width < 30 { 2 } else { 6 };
                let is_named = line.starts_with(&format!("● {}", &who[..start]));
                assert!(is_named || line.starts_with("● 2 "), "{who}: {line}");
            }
        }
        let least = see(&told, "now", 20, 7).text();
        assert_eq!(asks(&least), Some(short), "{least}");
    }
}

#[test]
fn a_low_terminal_shows_the_comb_and_who_needs_a_person() {
    let told = crowd(12);
    let mut drawn = 0;
    for height in 10..=20 {
        for width in [22, 40, 68, 120] {
            let rows = see(&told, "now", width, height).text();
            assert!(rows.contains('╱') && asks(&rows).is_some(), "{rows}");
            drawn += 1;
        }
    }
    assert_eq!(drawn, 44);
    // The time and the counts go first.
    let rows = |height| see(&told, "now", 68, height).text();
    assert!(!rows(10).contains("21m00s"), "{}", rows(10));
    assert!(rows(11).contains("21m00s"), "{}", rows(11));
}

/// What the last key did and what it asks stand beside the line, and the comb keeps its place.
#[test]
fn a_refused_key_and_a_question_leave_the_line_of_who_needs_a_person() {
    for (who, told) in those_who_need_a_person() {
        for (key, said) in [(Char('f'), "The filter works"), (Char('X'), "stop run?")] {
            for (height, width) in (7..=22).flat_map(|h| [20, 68, 120].map(|w| (h, w))) {
                let mut seat = see(&told, "now", width, height);
                let before = seat.text();
                seat.press(key);
                let after = seat.text();
                let what = format!("{who}, {width}x{height}\n{before}\n{after}");
                assert_eq!(asks(&before), asks(&after), "{what}");
                assert!(after.contains(said), "{what}");
                // One row says it, in place of another.
                let changed = before.lines().zip(after.lines()).filter(|(a, b)| a != b);
                assert!(changed.count() <= 2, "{what}");
            }
        }
    }
}

#[test]
fn those_who_need_a_person_are_counted_in_words_that_fit_their_number() {
    for (asking, words) in [(1, "1 needs you"), (2, "2 need you")] {
        let mut told = flat(50);
        for n in 0..40 {
            let label = format!("@w{n} p{n}");
            told.end(2.0, &label, 1_000, story::found("Seen."));
        }
        for n in 50 - asking..50 {
            told.loses(3.0, &format!("@w{n} p{n}"));
        }
        let told = told.goes_on(4.0);
        let wide = see(&told, "now", 120, 40).text();
        assert!(wide.lines().nth(3).unwrap().contains(words), "{wide}");
        let mut seat = see(&told, "now", 80, 24);
        seat.go(Focus::Coordinator);
        let rows = seat.text();
        assert!(rows.contains(&format!("out of view · {words} ")), "{rows}");
        // The map counts them on a card that is folded.
        let mut told = story::Teller::open("fold", story::charter("Find it.", &["x"], 4));
        let piece = |n: usize| {
            let needs = if n > 0 { json!(["p0"]) } else { json!([]) };
            json!({"piece": format!("p{n}"), "worker": format!("@w{n}"), "title": "Look",
                "from": "goal", "needs": needs, "why": "It.", "brief": "Look.", "done_when": "It"})
        };
        let pieces = json!((0..=asking).map(piece).collect::<Vec<_>>());
        let plan = story::plans("Look.", json!([]), pieces);
        told.end(1.0, "coordinator #1", 1_000, plan);
        told.end(2.0, "@w0 p0", 1_000, story::found("Seen."));
        for n in 1..=asking {
            told.loses(3.0, &format!("@w{n} p{n}"));
        }
        let mut seat = see(&told.goes_on(4.0), "now", 200, 60);
        seat.press(TAB);
        seat.focus("p0");
        seat.press(Char(' '));
        let map = seat.text();
        assert!(map.contains(&format!("hidden · {words}")), "{map}");
    }
}

#[test]
fn a_member_that_needs_a_person_is_never_hidden() {
    let told = shutdown();
    for (width, height) in [(120, 40), (80, 24), (60, 20), (40, 16)] {
        let mut seat = see(&told, "@dunlin timer lost", width, height);
        seat.focus("pool");
        let cells = seat.cells();
        assert!(
            cells.contains('●') && !cells.contains("out of view"),
            "{cells}"
        );
    }
    // The member that waits has room in no small panel, but it is counted.
    for members in [18, 30, 64] {
        for (width, height) in [(120, 40), (80, 24), (60, 20), (40, 16), (24, 12)] {
            let mut seat = comb(members, width, height);
            seat.go(Focus::Coordinator);
            let cells = seat.cells();
            assert!(
                cells.contains('●') || cells.contains("needs you"),
                "{cells}"
            );
        }
    }
}

#[test]
fn a_cell_shows_the_piece_that_needs_a_person_first() {
    let mut told = story::Teller::open("both", story::charter("Find it.", &["x"], 4));
    let piece = |id: &str, title: &str, needs: serde_json::Value| {
        json!({"piece": id, "worker": "@heron", "title": title, "from": "goal", "needs": needs,
            "why": "It.", "brief": "Look.", "done_when": "It is seen."})
    };
    let all = json!([
        piece("p1", "First", json!([])),
        piece("p2", "Second", json!([])),
        piece("p3", "Third", json!(["p2"])),
    ]);
    let plan = story::plans("Look.", json!([]), all);
    told.end(1.0, "coordinator #1", 1_000, plan);
    told.end(2.0, "@heron p1", 1_000, story::found("Seen."));
    told.loses(3.0, "@heron p2");
    let told = told.stop();
    let mut seat = see(&told, "@heron p2 lost", 120, 40);
    seat.go(Focus::Coordinator);
    let cells = seat.cells();
    assert!(cells.contains("● needs you"), "{cells}");
    assert!(
        cells.contains("Second") && !cells.contains("Third"),
        "{cells}"
    );
}

#[test]
fn an_older_piece_of_a_member_that_needs_a_person_is_marked() {
    // The second piece of a member needs a person.
    let mut told = one_piece();
    told.end(2.0, "@heron p1", 1_000, story::found("Seen."));
    let piece = json!([{"piece": "p2", "worker": "@heron", "title": "Look again", "from": "p1",
        "needs": ["p1"], "why": "To be sure.", "brief": "Look.", "done_when": "It is seen."}]);
    let next = story::plans("Once more.", json!([]), piece);
    told.end(3.0, "coordinator #2", 1_000, next);
    told.loses(4.0, "@heron p2");
    let told = told.stop();
    let styles = themed("dracula", ColorDepth::TrueColor).views;
    let theme = styles.workflow_theme();
    let focus = styles.style(tokens::WORKFLOW_PLAN_FOCUSED, theme.normal);
    // The side on the left of the name.
    let side = |seat: &Seat| {
        let rows = painted(seat, &styles);
        let cells = seat.text();
        let mut names = cells.lines().enumerate().skip(4);
        let (y, row) = names.find(|(_, row)| row.contains("heron")).unwrap();
        let x = row.split("heron").next().unwrap().width() as u16;
        let mut left = (0..x).rev().map(|x| &rows[(x, y as u16)]);
        let side = left.find(|cell| ["╱", "╲"].contains(&cell.symbol()));
        side.unwrap().fg
    };
    for (width, height, marked) in [
        (120, 40, "> ● @heron"),
        (80, 24, "> ● @heron"),
        (60, 14, "> ● heron"),
    ] {
        let mut seat = see(&told, "@heron p2 lost", width, height);
        seat.press(Char('i'));
        seat.focus("p1");
        assert!(seat.cells().contains(marked), "{}", seat.text());
        assert_eq!(Some(side(&seat)), theme.warning.fg, "{}", seat.text());
        // In focus itself it says so in words.
        seat.focus("p2");
        assert!(!seat.cells().contains("● @heron"), "{}", seat.text());
        assert_eq!(Some(side(&seat)), focus.fg, "{}", seat.text());
    }
}

#[test]
fn a_tag_says_what_happened_in_the_round_on_the_screen() {
    let told = shutdown();
    let mut seat = see(&told, "finished", 120, 40);
    let mut tags = Vec::new();
    for _ in 0..12 {
        seat.press(Char('['));
        seat.go(Focus::Coordinator);
        let cells = seat.cells();
        let count = |words: &str| cells.matches(words).count();
        tags.push((count("new work"), count("just reported")));
    }
    tags.reverse();
    assert_eq!(tags[0], (0, 0), "nothing had happened at the start");
    assert!(tags.iter().any(|(new, _)| *new > 0), "{tags:?}");
    assert!(tags.iter().any(|(_, reported)| *reported > 0), "{tags:?}");

    // Who gave the chosen piece something, and whom it waits for.
    let mut seat = see(&told, "coordinator #9", 120, 40);
    seat.focus("proof");
    let cells = seat.cells();
    assert!(cells.contains("it waits for this"), "{cells}");
    seat.focus("wait");
    let cells = seat.cells();
    assert!(
        !cells.contains("a result"),
        "its own member says nothing of itself\n{cells}"
    );
    seat.focus("force");
    assert!(
        seat.cells().contains("gave it a result"),
        "{}",
        seat.cells()
    );
}

/// A piece that failed gave nothing to the one that needed it, and nothing waits any more once
/// the run or the swarm is over.
#[test]
fn a_tag_promises_no_result_that_does_not_come() {
    let piece = |id: &str, needs: &[&str]| {
        json!({"piece": id, "worker": format!("@{id}"), "title": format!("Look at {id}"), "from": "goal", "needs": needs,
            "why": "Because.", "brief": "Look.", "done_when": "It is seen."})
    };
    let pieces = json!([
        piece("p1", &[]),
        piece("p2", &[]),
        piece("p3", &[]),
        piece("p4", &["p1", "p2", "p3"]),
        piece("p5", &["p4"]),
    ]);
    // The run is broken off, or its swarm gives up after three turns of the coordinator failed.
    let tell = |is_stuck: bool| {
        let charter = story::charter("Find it.", &["It is known."], 4);
        let mut told = story::Teller::open("side", charter);
        let plan = story::plans("Look.", json!([]), pieces.clone());
        told.end(1.0, "coordinator #1", 1_000, plan);
        let reason = "It broke.".into();
        told.end(2.0, "@p1 p1", 1_000, AgentOutcome::Failed { reason });
        for turn in (2..5).filter(|_| is_stuck) {
            let label = format!("coordinator #{turn}");
            told.end(2.1, &label, 1_000, AgentOutcome::Skipped);
        }
        told.end(2.5, "@p2 p2", 1_000, AgentOutcome::Skipped);
        told.end(3.0, "@p3 p3", 1_000, story::found("Seen."));
        if !is_stuck {
            told.breaks_off(4.0, "aborted");
        }
        told.stop()
    };
    let (aborted, stuck) = (tell(false), tell(true));
    let tags = |told: &Story, what: &str, focus: &str| {
        let mut seat = see(told, what, 120, 40);
        seat.focus(focus);
        let cells = seat.cells();
        let count = |words: &str| cells.matches(words).count();
        (count("gave it a result"), count("it waits for this"))
    };
    assert_eq!(tags(&aborted, "@p1 p1", "p4"), (0, 2));
    assert_eq!(tags(&aborted, "@p2 p2", "p4"), (0, 1));
    assert_eq!(tags(&aborted, "@p3 p3", "p4"), (1, 0));
    assert_eq!(tags(&aborted, "@p3 p3", "p5"), (0, 1));
    for focus in ["p4", "p5"] {
        let gave = usize::from(focus == "p4");
        assert_eq!(tags(&aborted, "broken off", focus), (gave, 0), "{focus}");
        assert_eq!(tags(&stuck, "@p3 p3", focus), (gave, 0), "{focus}");
    }
}

#[test]
fn the_line_under_the_comb_says_what_was_said_last() {
    let told = shutdown();
    let said = |what: &str| {
        let seat = see(&told, what, 120, 40);
        let rows = seat.text();
        let end = rows.lines().position(|row| row.starts_with("│└")).unwrap();
        let row = rows.lines().nth(end - 1).unwrap();
        let row = row.trim_start_matches("││").split('│').next().unwrap();
        row.trim_end().to_owned()
    };
    assert_eq!(said("opened"), "");
    assert_eq!(
        said("coordinator #1"),
        "Coordinator  3 new pieces for @heron, @plover, @kestrel"
    );
    let result = said("@heron hang");
    assert!(result.starts_with("@heron  9 of 300 runs hung"), "{result}");
    // Whoever did not go to the goal learns that the answer is there.
    let end = said("finished");
    assert!(end.starts_with("The goal has the answer  "), "{end}");
}

#[test]
fn an_unpriced_piece_is_named_beside_the_comb() {
    let mut seat = see(&shutdown(), "finished", 120, 40);
    let rows = seat.text();
    assert!(rows.contains("unpriced"), "{rows}");
    seat.focus("hang");
    seat.press(Enter);
    assert!(seat.text().contains("cost unknown"), "{}", seat.text());
}

#[test]
fn nothing_in_the_comb_depends_on_colour() {
    let told = shutdown();
    for (width, height) in [(120, 40), (80, 24), (60, 20)] {
        let mut seat = see(&told, "@dunlin timer lost", width, height);
        seat.press(Char('a'));
        let draw = |depth: ColorDepth| {
            let styles = themed("dracula", depth).views;
            let mut buffer = Buffer::empty(seat.area);
            let theme = styles.workflow_theme();
            WorkflowView::render_themed(seat.area, &mut buffer, &seat.state, &theme, &styles);
            buffer
        };
        let plain = draw(ColorDepth::None);
        let is_plain = |color| color == Color::Reset;
        assert!(
            plain
                .content
                .iter()
                .all(|cell| is_plain(cell.fg) && is_plain(cell.bg))
        );
        let bold = |buffer: &Buffer| {
            let sides = ["╱", "╲", "▁"];
            let sides = |cell: &&ratatui::buffer::Cell| sides.contains(&cell.symbol());
            let cells = buffer.content.iter().filter(sides);
            cells
                .filter(|cell| cell.modifier.contains(Modifier::BOLD))
                .count()
        };
        // The chosen cell and what is done of the middle.
        assert!(bold(&plain) > 0);
        for depth in [
            ColorDepth::Ansi16,
            ColorDepth::Ansi256,
            ColorDepth::TrueColor,
        ] {
            let coloured = draw(depth);
            assert_eq!(text(&coloured), text(&plain), "{depth:?}");
            assert_eq!(bold(&coloured), bold(&plain), "{depth:?}");
            let tints: BTreeSet<_> = coloured
                .content
                .iter()
                .map(|c| format!("{}", c.bg))
                .collect();
            if depth == ColorDepth::Ansi16 {
                assert!(
                    tints.len() <= 3,
                    "a tint needs colours that are known: {tints:?}"
                );
            } else {
                assert!(tints.len() > 3, "{depth:?} {tints:?}");
            }
        }
    }
}

#[test]
fn a_terminal_without_line_characters_gets_slashes() {
    let styles = crate::swarm_view::ascii().views;
    let seat = comb(6, 80, 24);
    let mut buffer = Buffer::empty(seat.area);
    let theme = styles.workflow_theme();
    WorkflowView::render_themed(seat.area, &mut buffer, &seat.state, &theme, &styles);
    let rows = text(&buffer);
    for symbol in ['/', '\\', '_'] {
        assert!(rows.contains(symbol), "{rows}");
    }
    for symbol in ['╱', '╲', '▁', '│', '─'] {
        assert!(!cells(&rows).contains(symbol), "{symbol}\n{rows}");
    }
}

/// The rows between the coordinator's line and the notice.
fn cells(rows: &str) -> String {
    let rows: Vec<_> = rows.lines().collect();
    rows[4..rows.len() - 4].join("\n")
}

#[test]
fn r_replays_the_rounds_and_any_key_stops_that() {
    let told = shutdown();
    let mut seat = see(&told, "coordinator #7", 120, 40);
    seat.focus("hang");
    let before = seat.text();
    let mut now_ms = seat.state.now_ms;
    let mut wait = |seat: &mut Seat, ms: i64| {
        for _ in 0..ms / 250 {
            now_ms += 250;
            seat.tick(now_ms);
        }
    };
    seat.press(Char('r'));
    let rows = seat.text();
    assert!(
        rows.contains("Replay of the rounds · any key stops it"),
        "{rows}"
    );
    assert!(rows.contains("◂ Start · looking back"), "{rows}");
    let mut rounds = vec![];
    for _ in 0..8 {
        rounds.push(seat.state.swarm.round().0);
        wait(&mut seat, 1_500);
    }
    assert_eq!(rounds, [0, 1, 2, 3, 4, 5, 6, 7]);
    // It ends where it began.
    assert!(!seat.state.swarm.replays());
    assert_eq!(seat.focused(), "hang");
    assert_eq!(
        seat.text().lines().skip(4).collect::<Vec<_>>(),
        before.lines().skip(4).collect::<Vec<_>>()
    );

    // Keys that mean something elsewhere, and keys that mean nothing.
    for key in [
        Char('r'),
        Esc,
        Enter,
        Down,
        Home,
        TAB,
        Char('X'),
        Char('L'),
        Char('z'),
        F(5),
        Char('/'),
    ] {
        seat.press(Char('r'));
        wait(&mut seat, 3_000);
        assert_eq!(seat.state.swarm.round().0, 2, "{key:?}");
        assert!(seat.press(key).is_empty());
        assert!(!seat.state.swarm.replays() && !seat.state.closed, "{key:?}");
        assert_eq!(seat.state.swarm.tab(), Some(Tab::Swarm), "{key:?}");
        assert_eq!(
            (seat.focused(), seat.state.swarm.looks_back()),
            ("hang", false),
            "{key:?}"
        );
        assert_eq!(seat.state.confirmation_text(), None);
    }

    // From a page of an earlier round and back to it.
    seat.keys(&[Char('['), Char('['), Enter, Right]);
    let there = (seat.focused().to_owned(), seat.state.swarm.round());
    seat.press(Char('r'));
    assert_eq!(seat.state.swarm.page, None);
    wait(&mut seat, 1_500);
    seat.press(Char('q'));
    assert_eq!((seat.focused().to_owned(), seat.state.swarm.round()), there);
    assert_eq!(seat.state.swarm.page, Some(0));

    // Before the first round there is nothing to replay, and no key is offered.
    let mut seat = see(&told, "opened", 120, 40);
    assert!(!seat.text().contains("r Replay"));
    seat.press(Char('r'));
    assert_eq!(notice(&seat), "There is no round to replay yet.");
}

#[test]
fn who_needs_a_person_is_named_during_a_replay_and_a_leads_there() {
    let mut seat = see(&shutdown(), "@dunlin timer lost", 120, 40);
    seat.focus("hang");
    seat.press(Char('r'));
    let line = notice(&seat);
    assert!(
        line.starts_with("● @dunlin needs you") && line.ends_with("a goes there"),
        "{line}"
    );
    seat.press(Char('a'));
    assert_eq!(
        (seat.focused(), seat.state.swarm.looks_back()),
        ("timer", false)
    );
    assert!(!seat.state.swarm.replays());
}

#[test]
fn r_means_what_it_is_bound_to_outside_the_comb() {
    let told = shutdown();
    let mut seat = see(&told, "coordinator #7", 120, 40);
    for _ in [Tab::Map, Tab::Team, Tab::Board] {
        seat.keys(&[TAB, Char('r')]);
        assert_eq!(notice(&seat), "A turn of a swarm cannot be restarted.");
    }
    show(&mut seat, Tab::Agents);
    seat.press(Char('r'));
    assert!(!seat.state.swarm.replays());
    // Someone who bound it to something else has that here too.
    let mine = BTreeMap::from([("workflow_pause".to_owned(), vec!["r".to_owned()])]);
    let mut seat = see(&told, "coordinator #7", 120, 40);
    seat.keys = KeyMap::from_entries(&mine).0;
    assert!(matches!(
        seat.press(Char('r'))[..],
        [ProgressEffect::WriteControl { .. }]
    ));
    // A question comes first.
    let mut seat = see(&told, "coordinator #7", 120, 40);
    seat.keys(&[Char('X'), Char('r')]);
    assert_eq!(seat.state.confirmation_text(), None);
    assert!(!seat.state.swarm.replays());
}

/// Poll the run once: everything that was written up to `what`.
pub fn poll(seat: &mut Seat, told: &Story, what: &str) {
    let (lines, records, now_ms) = told.at(what);
    let known = seat.state.progress.last_seq;
    let fresh = records.iter().filter(|line| line.seq > known).cloned();
    update(&mut seat.state, ProgressInput::Journal(fresh.collect()));
    let offset = lines.len() as u64;
    let board = lines[seat.state.swarm.offset as usize..].to_vec();
    seat.tick(now_ms);
    update(&mut seat.state, ProgressInput::Board(Ok((board, offset))));
}

#[test]
fn new_work_and_results_move_for_a_moment() {
    let told = shutdown();
    let mut seat = see(&told, "coordinator #2", 120, 40);
    let mut motions = SwarmMotions::default();
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    // A run that was just opened stands still.
    assert_eq!(motions.frame(&seat.state, Motion::Full, at(0)), None);
    assert_eq!(motions.next_wake(at(0)), None);

    poll(&mut seat, &told, "@heron hang");
    let mut dots = Vec::new();
    for ms in [0, 200, 400, 599] {
        let moved = motions.frame(&seat.state, Motion::Full, at(ms));
        assert!(motions.next_wake(at(ms)).is_some_and(|wake| wake > at(ms)));
        let rows = seat.moving(moved);
        let dot = rows
            .lines()
            .enumerate()
            .find_map(|(y, row)| Some((y, row.split_once('•')?.0.width())));
        dots.push(dot.unwrap());
    }
    // The result comes from the upper left into the middle.
    assert!(dots.is_sorted() && dots[0] < dots[3], "{dots:?}");
    assert_eq!(motions.frame(&seat.state, Motion::Full, at(600)), None);
    assert_eq!(
        motions.next_wake(at(600)),
        None,
        "nothing is drawn while nothing moves"
    );
    seat.press(Down);
    assert_eq!(motions.frame(&seat.state, Motion::Full, at(700)), None);

    // Not with motion off, and not on another tab or a page.
    for keys in [&[][..], &[TAB], &[Enter]] {
        let motion = if keys.is_empty() {
            Motion::Reduced
        } else {
            Motion::Full
        };
        let mut seat = see(&told, "coordinator #2", 120, 40);
        let mut motions = SwarmMotions::default();
        motions.frame(&seat.state, motion, at(0));
        seat.keys(keys);
        poll(&mut seat, &told, "@heron hang");
        assert_eq!(motions.frame(&seat.state, motion, at(10)), None, "{keys:?}");
        assert_eq!(motions.next_wake(at(10)), None, "{keys:?}");
    }
    // What came while nobody looked at the run is not shown afterwards.
    let mut seat = see(&told, "coordinator #2", 120, 40);
    let mut motions = SwarmMotions::default();
    motions.frame(&seat.state, Motion::Full, at(0));
    poll(&mut seat, &told, "@heron hang");
    let mut late = SwarmMotions::default();
    assert!(late.frame(&seat.state, Motion::Full, at(0)).is_some());
    seat.tick(seat.state.now_ms + 1_000);
    for motions in [&mut motions, &mut SwarmMotions::default()] {
        assert_eq!(motions.frame(&seat.state, Motion::Full, at(1_000)), None);
        assert_eq!(motions.next_wake(at(1_000)), None);
    }
    // Nor while someone looks back.
    let mut seat = see(&told, "coordinator #2", 120, 40);
    seat.press(Char('['));
    poll(&mut seat, &told, "@heron hang");
    assert_eq!(motions.frame(&seat.state, Motion::Full, at(1_000)), None);
}

#[test]
fn a_replay_moves_what_every_round_brought() {
    let mut seat = see(&shutdown(), "finished", 120, 40);
    let mut motions = SwarmMotions::default();
    let start = Instant::now();
    seat.press(Char('r'));
    let mut now_ms = seat.state.now_ms;
    let mut moved = vec![];
    for step in 1..=6 {
        now_ms += 1_500;
        seat.tick(now_ms);
        let now = start + Duration::from_millis(step * 1_500);
        let half = Duration::from_millis(300);
        moved.push(motions.frame(&seat.state, Motion::Full, now).map(|_| {
            let rows = seat.moving(motions.frame(&seat.state, Motion::Full, now + half));
            rows.matches('•').count()
        }));
    }
    assert_eq!(
        moved[0],
        Some(3),
        "three pieces go out, and one comes back: {moved:?}"
    );
    seat.press(Esc);
    assert_eq!(
        motions.frame(&seat.state, Motion::Full, start + Duration::from_secs(60)),
        None
    );
}

#[test]
fn every_size_has_a_comb() {
    let told = shutdown();
    let crowd = crowd(64);
    for (told, what) in [
        (&told, "opened"),
        (&told, "@dunlin timer lost"),
        (&crowd, "now"),
    ] {
        for width in [0, 1, 2, 5, 19, 20, 24, 40, 59, 77, 80, 105, 121, 300] {
            for height in (0..24).chain([30, 45, 100]) {
                let mut seat = see(told, what, width, height);
                for keys in [
                    &[][..],
                    &[Right],
                    &[Char(' ')],
                    &[Enter],
                    &[End, Esc],
                    &[Char('r')],
                ] {
                    seat.keys(keys);
                    seat.moving(Some(0.5));
                    let key = WorkflowView::click(&seat.state, seat.area, width / 2, height / 2);
                    assert!(!matches!(key, Some(ProgressKey::CloseView)));
                }
            }
        }
    }
}

#[test]
fn a_hostile_name_stays_in_its_cell() {
    for odd in [
        "\u{1b}[31mred\u{7} \u{1b}]0;title\u{7}",
        "two\nlines\tand a tab",
        "\u{202e}desrever\u{202c} שלום",
        "漢字漢字漢字漢字漢字漢字漢字漢字",
        "e\u{301}\u{301}👩‍👩‍👧‍👦👩‍👩‍👧‍👦",
        "╱╲▁ │",
        " \u{200b}.",
    ] {
        let lines = crate::swarm_view::many(30, odd);
        for (width, height) in [(120, 40), (80, 24), (40, 12)] {
            let progress = RunProgress::from_records(&story::manifest("odd"), &[]);
            let seat = Seat::opened(progress, lines.clone(), story::START_MS, width, height);
            let buffer = seat.draw();
            for y in 1..height - 1 {
                let ends = (buffer[(0, y)].symbol(), buffer[(width - 1, y)].symbol());
                assert_eq!(ends, ("│", "│"), "{odd:?}\n{}", text(&buffer));
            }
            let symbols = buffer.content.iter().flat_map(|cell| cell.symbol().chars());
            assert!(symbols.clone().all(|c| !c.is_control()), "{odd:?}");
        }
    }
}

#[test]
fn a_large_swarm_is_drawn_fast() {
    let seat = comb(64, 200, 60);
    let styles = resolved(ColorDepth::TrueColor).views;
    let theme = styles.workflow_theme();
    let mut buffer = Buffer::empty(Rect::new(0, 0, 200, 60));
    let mut draws = crate::stopwatch::Samples::default();
    for _ in 0..100 {
        draws.time(|| {
            WorkflowView::render_themed(seat.area, &mut buffer, &seat.state, &theme, &styles);
        });
    }
    let (median, fastest) = (draws.work_at(50), draws.fastest());
    println!("64 members at 200x60: {median:?} of work, {fastest:?} on the clock");
    // The limit is for a release build. A debug build is far slower.
    let limit = Duration::from_millis(if cfg!(debug_assertions) { 250 } else { 1 });
    assert!(median < limit && fastest < limit, "{median:?} {fastest:?}");
}
