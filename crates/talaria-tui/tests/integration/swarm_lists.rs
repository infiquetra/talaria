//! The team and the board of a swarm, as a person sees them and goes through them.
use crate::{
    swarm_comb::{crowd, poll},
    swarm_story::{self as story, Story, approvals, shutdown},
    swarm_view::{
        Seat, ascii, keys_shown, many, notice, one_piece, pretty_eq, resolved, seat_with, show,
        stuck, text,
    },
};
use crossterm::event::KeyCode::{
    Backspace, Char, Down, End, Enter, Esc, Home, Left, PageUp, Right, Up,
};
use ratatui::{buffer::Buffer, layout::Position, style::Color};
use serde_json::json;
use talaria_tui::{
    keys::KeyMap,
    theme::{ColorDepth, surfaces::ViewStyles},
    workflow_view::WorkflowView,
};
use talaria_workflow::{
    engine::Effort,
    progress::{
        ProgressEffect,
        swarm_view::{Focus, Tab},
    },
    swarm::{board::Post, charter::Route},
};

const SIZES: [(u16, u16); 3] = [(120, 40), (80, 24), (60, 20)];

fn on(tab: Tab, told: &Story, what: &str, (width, height): (u16, u16)) -> Seat {
    let mut seat = Seat::first(told, what, width, height);
    show(&mut seat, tab);
    seat
}

/// The rows of the list, without the border around it and what is beside it.
fn list(seat: &Seat) -> Vec<String> {
    let rows = seat.text();
    let rows = rows.lines().filter_map(|row| row.strip_prefix("││"));
    rows.map(|row| row.split('│').next().unwrap().trim_end().to_owned())
        .collect()
}

/// The rows of the inspector.
fn inspector(seat: &Seat) -> Vec<String> {
    let rows = seat.text();
    let rows = rows.lines().filter_map(|row| row.split_once("│ │ "));
    rows.map(|(_, row)| row.trim_end_matches('│').trim_end().to_owned())
        .collect()
}

/// The row that is selected.
fn chosen(seat: &Seat) -> String {
    let rows = list(seat);
    let mut rows = rows.iter().filter_map(|row| row.strip_prefix("> "));
    let row = rows.next().unwrap_or_else(|| panic!("{}", seat.text()));
    assert_eq!(rows.next(), None, "{}", seat.text());
    row.to_owned()
}

fn row_with<'a>(rows: &'a [String], words: &str) -> &'a str {
    let row = rows.iter().find(|row| row.contains(words));
    row.unwrap_or_else(|| panic!("{words}\n{}", rows.join("\n")))
}

#[test]
fn the_team_looks_like_this() {
    let told = shutdown();
    let waits = "@dunlin timer lost";
    let mut wide = on(Tab::Team, &told, waits, (120, 40));
    wide.press(Char('a'));
    pretty_eq(
        &wide.text(),
        include_str!("../snapshots/swarm/team-120x40.txt"),
    );
    let mut open = on(Tab::Team, &told, waits, (80, 24));
    open.focus("copies");
    open.press(Enter);
    pretty_eq(
        &open.text(),
        include_str!("../snapshots/swarm/team-80x24.txt"),
    );
    pretty_eq(
        &on(Tab::Team, &told, waits, (60, 20)).text(),
        include_str!("../snapshots/swarm/team-60x20.txt"),
    );
    // Names, titles and models as a real run has them.
    pretty_eq(
        &on(Tab::Team, &approvals(), "finished", (80, 24)).text(),
        include_str!("../snapshots/swarm/long-team-80x24.txt"),
    );
    let mut many = on(Tab::Team, &crowd(18), "now", (120, 40));
    many.press(Char('a'));
    pretty_eq(&many.text(), include_str!("../snapshots/swarm/team-18.txt"));
}

#[test]
fn the_board_looks_like_this() {
    let told = shutdown();
    for (size, expected) in SIZES.into_iter().zip([
        include_str!("../snapshots/swarm/board-120x40.txt"),
        include_str!("../snapshots/swarm/board-80x24.txt"),
        include_str!("../snapshots/swarm/board-60x20.txt"),
    ]) {
        pretty_eq(&on(Tab::Board, &told, "finished", size).text(), expected);
    }
    let mut long = on(Tab::Board, &approvals(), "finished", (120, 40));
    long.focus("p1-deferred-race");
    pretty_eq(
        &long.text(),
        include_str!("../snapshots/swarm/long-board-120x40.txt"),
    );
}

#[test]
fn the_team_says_who_does_what_with_which_model_for_how_much() {
    let told = shutdown();
    for size in SIZES {
        let seat = on(Tab::Team, &told, "@dunlin timer lost", size);
        let rows = list(&seat);
        for (name, state, title, tokens) in [
            ("Coordinator", "waiting", "Waits", ""),
            ("@heron", "done", "Trace", "275.0k"),
            ("@plover", "working", "Force", ""),
            ("@kestrel", "working", "Check", ""),
            ("@curlew", "cut short", "Write", "189.0k"),
            ("@dunlin", "needs you", "Check", ""),
        ] {
            let row = row_with(&rows, name);
            for part in [state, title, tokens] {
                assert!(row.contains(part), "{part}\n{row}\n{}", seat.text());
            }
        }
    }
    // With room for it, also what each runs on, how often it was asked and what that cost.
    for size in [(120, 40), (80, 24)] {
        let rows = list(&on(Tab::Team, &told, "@dunlin timer lost", size));
        let at = rows.iter().position(|row| row.contains("@heron")).unwrap();
        let more = &rows[at + 1];
        assert!(more.contains("2 pieces, 2 turns · "), "{more}");
        assert!(
            more.contains(" on ") && more.ends_with(" no price"),
            "{more}"
        );
    }
    let mut many = on(Tab::Team, &crowd(18), "now", (120, 40));
    let heading = |seat: &Seat, words: &str| list(seat)[0].contains(words);
    assert!(heading(&many, "Turns") && !heading(&many, "Model"));
    many.press(Char('i'));
    assert!(heading(&many, "Turns") && heading(&many, "Model"));
}

#[test]
fn who_needs_a_person_stands_out_in_the_team() {
    let told = shutdown();
    let mut seat = on(Tab::Team, &told, "@dunlin timer lost", (80, 24));
    seat.focus("wait");
    let buffer = seat.draw();
    let colour = |words: &str| {
        let at = seat.find(words);
        buffer[(at.x, at.y)].fg
    };
    let dunlin = seat.find("@dunlin  ");
    assert_eq!(buffer[(dunlin.x, dunlin.y)].fg, colour("● needs you  "));
    assert_ne!(colour("● needs you  "), colour("@plover  "));
}

/// Every place says of a swarm that did not get done what the page of its goal says.
#[test]
fn the_coordinator_of_an_unfinished_swarm_is_not_said_to_have_nothing() {
    let mut paused = one_piece();
    paused.breaks_off(2.0, "budget_exhausted");
    let stuck = stuck().finish(6.0, "completed_with_failures");
    for (mut told, what, without) in [
        (stuck, "finished", "Found no answer"),
        (paused.stop(), "broken off", "Planned 1 round"),
    ] {
        let row = |told: &Story| {
            let seat = on(Tab::Team, told, what, (120, 40));
            row_with(&list(&seat), "Coordinator").to_owned()
        };
        assert!(row(&told).contains(without), "{}", row(&told));
        let rounds = told.board.iter_mut().rev().map(|line| &mut line.post);
        let mut answers = rounds.filter_map(|post| match post {
            Post::Planned { answer, .. } => Some(answer),
            _ => None,
        });
        *answers.next().unwrap() = Some("Not in the layout.".into());
        assert!(row(&told).contains("Answer unfinished"), "{}", row(&told));
        let mut goal = Seat::first(&told, what, 120, 40);
        goal.go(Focus::Goal);
        row_with(&inspector(&goal), "unfinished");
        assert!(!goal.text().contains("an answer"), "{}", goal.text());
        assert!(!goal.text().contains("no answer"), "{}", goal.text());
    }
}

#[test]
fn a_member_opens_to_its_pieces_and_each_leads_to_its_page() {
    let told = shutdown();
    for size in SIZES {
        let mut seat = on(Tab::Team, &told, "@dunlin timer lost", size);
        seat.focus("logger");
        assert!(
            keys_shown(&seat).contains("Enter Pieces"),
            "{}",
            seat.text()
        );
        seat.press(Enter);
        assert!(keys_shown(&seat).contains("Enter Open"), "{}", seat.text());
        let rows = list(&seat);
        let at = rows
            .iter()
            .position(|row| row.contains("@kestrel"))
            .unwrap();
        let below: Vec<_> = rows[at..]
            .iter()
            .filter(|row| {
                ["Read what", "Look for", "Check the log"]
                    .iter()
                    .any(|t| row.contains(t))
            })
            .collect();
        assert!(below.len() >= 3, "{}", seat.text());
        assert!(chosen(&seat).contains("Check the log"), "{}", seat.text());
        seat.press(Up);
        assert!(
            chosen(&seat).contains("Look for the same"),
            "{}",
            seat.text()
        );
        seat.press(Enter);
        assert_eq!((seat.focused(), seat.state.swarm.page), ("copies", Some(0)));
        assert!(
            seat.text().contains("Found in 2 more places"),
            "{}",
            seat.text()
        );
        // Space goes on to its next piece.
        seat.press(Char(' '));
        assert_eq!(seat.focused(), "logger");
        seat.keys(&[Esc, Left]);
        assert!(chosen(&seat).contains("@kestrel"), "{}", seat.text());
        let session = seat.press(Char('o'));
        assert!(matches!(session[..], [ProgressEffect::OpenSession { .. }]));
    }
}

#[test]
fn the_inspector_tells_what_a_member_got_and_gave() {
    let told = shutdown();
    let mut seat = on(Tab::Team, &told, "finished", (120, 40));
    seat.focus("wait");
    let rows = inspector(&seat);
    let text = rows.join("\n");
    assert!(rows[0].starts_with("@heron"), "{text}");
    for part in ["3 pieces", "Model ", "Provider ", "Effort ", "Turns     3"] {
        assert!(text.contains(part), "{part}\n{text}");
    }
    for part in [
        "Its pieces",
        "✓ Catch the hang",
        "✓ Trace what",
        "✓ Put the findings",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
    assert!(text.contains("Got results from"), "{text}");
    assert!(text.contains("Gave results to"), "{text}");
    let row = row_with(&rows, "Gave results to");
    let at = rows.iter().position(|other| other == row).unwrap();
    let named = rows[at..].iter().take(4).cloned().collect::<String>();
    for name in ["@curlew", "@plover", "@kestrel"] {
        assert!(named.contains(name), "{text}");
    }
}

#[test]
fn the_inspector_beside_the_comb_counts_the_pieces_of_a_member() {
    let told = shutdown();
    let mut seat = Seat::first(&told, "finished", 120, 40);
    seat.focus("copies");
    let rows = inspector(&seat);
    assert_eq!(
        row_with(&rows, "Pieces "),
        "Pieces    2 of 3 · 276.0k in all"
    );
    seat.focus("timer");
    assert!(!inspector(&seat).join("\n").contains("Pieces "));
}

#[test]
fn a_large_team_moves_with_the_selection() {
    let told = crowd(64);
    for (size, page) in SIZES.into_iter().zip([10; 3]) {
        let mut seat = on(Tab::Team, &told, "now", size);
        seat.go(Focus::Coordinator);
        let mut seen = vec![chosen(&seat)];
        for _ in 0..64 {
            seat.press(Down);
            seen.push(chosen(&seat));
        }
        assert!(seen[0].starts_with("Coordinator"), "{seen:?}");
        let names: std::collections::BTreeSet<_> = seen
            .iter()
            .map(|row| row.split(' ').next().unwrap())
            .collect();
        assert_eq!(names.len(), 65);
        assert!(seat.text().contains("of 65 "), "{}", seat.text());
        let last = seat.focused().to_owned();
        seat.press(Down);
        assert_eq!(seat.focused(), last);
        seat.press(PageUp);
        assert_eq!(seat.focused(), format!("p{}", 63 - page));
    }
}

#[test]
fn the_board_shows_every_line_in_plain_words() {
    let told = shutdown();
    for size in SIZES {
        let mut seat = on(Tab::Board, &told, "finished", size);
        let mut seen = vec![chosen(&seat)];
        for _ in 1..told.board.len() {
            seat.press(Up);
            seen.push(chosen(&seat));
        }
        assert_eq!(seat.focused(), "goal");
        seen.reverse();
        let what = |n: usize| {
            let words: Vec<_> = seen[n - 1].split_whitespace().take(4).collect();
            words.join(" ")
        };
        assert_eq!(what(1), "0s You goal Find");
        assert_eq!(what(2), "48s Coordinator plan First");
        assert!(
            seen[2].contains("new work") && seen[2].contains("@heron: Catch"),
            "{}",
            seen[2]
        );
        assert_eq!(what(6), "48s @heron started Catch");
        let kinds = [
            ("result", 10),
            ("cut short", 1),
            ("answer", 1),
            ("plan ", 12),
        ];
        for (word, count) in kinds {
            let with = seen.iter().filter(|row| {
                let words: Vec<_> = row.split_whitespace().skip(2).collect();
                words.join(" ").starts_with(word)
            });
            assert_eq!(with.count(), count, "{word}\n{}", seen.join("\n"));
        }
        // Nothing of the file itself.
        assert!(!seen.iter().any(|row| row.contains(['{', '"'])));
    }
}

#[test]
fn the_board_marks_where_a_round_begins() {
    let told = shutdown();
    let mut seat = on(Tab::Board, &told, "finished", (120, 40));
    seat.press(Home);
    let rows = list(&seat);
    let at = rows.iter().position(|row| row.contains("Round 1")).unwrap();
    assert!(
        rows[at + 1].contains("Coordinator  plan"),
        "{}",
        seat.text()
    );
    assert!(
        rows[..at].iter().all(|row| !row.contains("plan ")),
        "{}",
        seat.text()
    );
    // An earlier round ends where the next begins.
    seat.press(End);
    seat.press(Char('['));
    let rows = list(&seat);
    assert!(
        rows.iter().any(|row| row.contains("Round 11")),
        "{}",
        seat.text()
    );
    assert!(
        !rows.iter().any(|row| row.contains("Round 12")),
        "{}",
        seat.text()
    );
    assert!(chosen(&seat).contains("@heron"), "{}", seat.text());
    assert!(
        seat.text().contains("Round 11 · looking back"),
        "{}",
        seat.text()
    );
}

#[test]
fn the_board_says_which_lines_it_shows() {
    let told = shutdown();
    for size in SIZES {
        let mut seat = on(Tab::Board, &told, "finished", size);
        seat.focus("copies");
        let steps = [
            ("f Only this member", ""),
            ("f Only this piece", "Board · only @kestrel "),
            (
                "f Only this kind",
                "Board · only “Look for the same mistake elsewhere” ",
            ),
            ("f All lines", "Board · only results "),
            ("f Only this member", ""),
        ];
        for (key, title) in steps {
            let rows = seat.text();
            assert!(keys_shown(&seat).contains(key), "{key}\n{rows}");
            assert!(rows.contains(title), "{title}\n{rows}");
            assert_eq!(rows.contains("only "), !title.is_empty(), "{rows}");
            assert!(chosen(&seat).contains("@kestrel"));
            seat.press(Char('f'));
        }
        assert!(
            keys_shown(&seat).contains("Esc All lines"),
            "{}",
            seat.text()
        );
        assert!(seat.text().contains("9 of 47 lines"), "{}", seat.text());
        seat.press(Esc);
        assert!(!seat.text().contains("only "), "{}", seat.text());
    }
    // An earlier round may have no such line.
    let mut seat = on(Tab::Board, &told, "finished", (80, 24));
    seat.focus("proof");
    seat.press(Char('f'));
    seat.press(Char('f'));
    for _ in 0..5 {
        seat.press(Char('['));
    }
    assert!(
        seat.text().contains("No such line until now."),
        "{}",
        seat.text()
    );
    seat.press(Enter);
    assert_eq!(notice(&seat), "There is no line to open.");
}

/// A piece whose provider stopped, and one that Hermes gave to a model of its own.
#[test]
fn a_change_of_model_is_told_in_plain_words() {
    let mut charter = story::charter("Find it.", &["It is known."], 2);
    let other = Route::Full {
        model: "spare-1".into(),
        provider: "elsewhere".into(),
        effort: Effort::High,
    };
    charter.roles.worker.ladder[0].push(other);
    let mut told = story::Teller::open("beside", charter);
    let piece = json!([{"piece": "p1", "worker": "@heron", "title": "Look", "from": "goal",
        "needs": [], "why": "Because.", "brief": "Look.", "done_when": "It is seen."}]);
    told.end(
        1.0,
        "coordinator #1",
        1_000,
        story::plans("Look.", json!([]), piece),
    );
    let until = story::START_MS + 2 * 3_600_000;
    told.cut_off(2.0, "@heron p1", "rate_limit", Some(until));
    told.outside("made-up", "nowhere");
    told.end(3.0, "@heron p1 (try 2)", 1_000, story::found("Seen."));
    let told = told.stop();
    let last = &told.moments.last().unwrap().what;
    let mut seat = on(Tab::Board, &told, last, (160, 40));
    seat.press(Home);
    let mut seen = Vec::new();
    for _ in &told.board {
        seen.push((chosen(&seat), inspector(&seat).join(" ")));
        seat.press(Down);
    }
    let line = |word: &str| seen.iter().find(|(row, _)| row.contains(word)).unwrap();
    let (row, beside) = line("goes on");
    assert!(row.trim_start().starts_with("2m00s  Talaria"), "{row}");
    assert!(row.contains("Look: now spare-1 on elsewhere"), "{row}");
    for part in [
        "tier cheap",
        "its usage limit is reached",
        "2h00m after the start",
    ] {
        assert!(beside.contains(part), "{part}: {beside}");
    }
    let (row, beside) = line("unlisted");
    assert!(row.contains("Hermes") && row.contains("made-up"), "{row}");
    assert!(beside.contains("nowhere"), "{beside}");
    assert!(beside.contains("does not list it"), "{beside}");
    // The filter has words for both.
    seat.press(Home);
    while !chosen(&seat).contains("goes on") {
        seat.press(Down);
    }
    for _ in 0..3 {
        seat.press(Char('f'));
    }
    assert!(
        seat.text().contains("only changes of model"),
        "{}",
        seat.text()
    );
}

/// Whoever pays for the stronger model reads what it was used for, and who wanted that.
#[test]
fn a_move_to_a_stronger_model_says_who_wanted_it() {
    let mut charter = story::charter("Find it.", &["It is known."], 2);
    let strong = Route::Full {
        model: "strong-1".into(),
        provider: "elsewhere".into(),
        effort: Effort::High,
    };
    charter.roles.worker.ladder.push(vec![strong]);
    let mut told = story::Teller::open("beside", charter);
    let piece = |id: &str, from: &str, stronger: &str| {
        json!([{"piece": id, "worker": format!("@{id}"), "title": "Look", "from": from, "stronger": stronger,
            "needs": [], "why": "Because.", "brief": "Look.", "done_when": "It is seen."}])
    };
    let plan = |piece| story::plans("Look.", json!([]), piece);
    told.end(1.0, "coordinator #1", 1_000, plan(piece("p1", "goal", "")));
    told.end(2.0, "@p1 p1", 1_000, story::found("Perhaps."));
    let again = piece("p2", "p1", "It only guessed.");
    told.end(3.0, "coordinator #2", 1_000, plan(again));
    told.end(4.0, "@p2 p2", 1_000, story::found("Seen."));
    let told = told.stop();
    let last = &told.moments.last().unwrap().what;
    let mut seat = on(Tab::Board, &told, last, (160, 40));
    seat.press(Home);
    while !chosen(&seat).contains("moves up") {
        seat.press(Down);
    }
    let row = chosen(&seat);
    for part in [
        "Coordinator",
        "strong-1 on elsewhere",
        "instead of tier cheap",
    ] {
        assert!(row.contains(part), "{part}: {row}");
    }
    assert!(inspector(&seat).join(" ").contains("It only guessed."));
    seat.press(Enter);
    let page = seat.text();
    assert!(page.contains("step 2 of 2"), "{page}");
    assert!(page.contains("moved up from tier cheap"), "{page}");
}

/// The person reads why nothing goes on, what helps, and that it can go on by itself.
#[test]
fn a_swarm_without_a_model_says_what_helps() {
    let mut charter = story::charter("Find it.", &["It is known."], 2);
    let other = Route::Tier("other".into());
    charter.roles.worker.ladder[0].push(other);
    let mut told = story::Teller::open("beside", charter);
    let piece = json!([{"piece": "p1", "worker": "@heron", "title": "Look", "from": "goal",
        "needs": [], "why": "Because.", "brief": "Look.", "done_when": "It is seen."}]);
    let first = story::plans("Look.", json!([]), piece);
    told.end(1.0, "coordinator #1", 1_000, first);
    let until = story::START_MS + 2 * 3_600_000;
    told.cut_off(2.0, "@heron p1", "rate_limit", Some(until));
    told.cut_off(3.0, "@heron p1 (try 2)", "auth", None);
    let waits = story::plans("It can wait.", json!([]), json!([]));
    told.end(4.0, "coordinator #2", 1_000, waits);
    told.reopens(120.0);
    let told = told.stop();
    let mut seat = on(Tab::Board, &told, "coordinator #2", (160, 40));
    seat.press(End);
    let beside = inspector(&seat).join(" ");
    for part in [
        "No model of the worker is open",
        "its sign-in does not work",
        "After you signed in, answer rerun.",
        "it goes on by itself at 2026-09-21",
        "Waits to start: p1",
    ] {
        assert!(beside.contains(part), "{part}: {beside}");
    }
    let seat = on(Tab::Board, &told, "reopened", (160, 40));
    let rows = list(&seat);
    let row = row_with(&rows, "answered");
    assert!(
        row.contains("Talaria") && row.contains("A model is open again."),
        "{row}"
    );
}

#[test]
fn a_line_of_a_later_version_is_shown_and_has_a_page() {
    let mut told = shutdown();
    let n = told.board.len() + 1;
    let note = json!({"v": 2, "n": n, "swarm": 1, "after": null, "by": "@heron", "type": "mention", "text": "Hello"});
    told.board.push(serde_json::from_value(note).unwrap());
    told.moments.last_mut().unwrap().board += 1;
    let mut seat = on(Tab::Board, &told, "finished", (120, 40));
    let row = chosen(&seat);
    assert!(
        row.contains("@heron") && row.contains("something new"),
        "{row}"
    );
    assert!(
        inspector(&seat)
            .join(" ")
            .contains("later version of Talaria"),
        "{}",
        seat.text()
    );
    seat.press(Enter);
    assert_eq!(
        (seat.focused(), seat.state.swarm.page),
        ("coordinator", Some(0))
    );
}

#[test]
fn the_inspector_beside_the_board_has_the_whole_line() {
    let told = approvals();
    let mut seat = on(Tab::Board, &told, "finished", (120, 40));
    seat.press(Home);
    let mut beside = Vec::new();
    for line in &told.board {
        assert_eq!(seat.state.swarm.line().unwrap().line.n, line.n);
        beside.push(inspector(&seat).join(" "));
        seat.press(Down);
    }
    let has = |n: usize, parts: &[&str]| {
        for part in parts {
            assert!(beside[n - 1].contains(part), "{part}\n{}", beside[n - 1]);
        }
    };
    has(1, &["Goal", "This folder is the source of Talaria"]);
    has(
        2,
        &["Plan of round 1", "Found the gate", "37s · Coordinator"],
    );
    has(
        3,
        &[
            "New work",
            "@tracer",
            "Tests the leading hypothesis",
            "piece p1-deferred-race",
        ],
    );
    has(6, &["Started", "Model"]);
    has(
        told.board.len(),
        &["Answer", "Cause: a stale 'deferred' entry"],
    );
}

#[test]
fn the_selected_agent_is_steered_from_every_tab() {
    let told = shutdown();
    let tabs = [Tab::Swarm, Tab::Map, Tab::Team, Tab::Board];
    for (size, tab) in SIZES.iter().flat_map(|size| tabs.map(|tab| (*size, tab))) {
        let mut seat = on(tab, &told, "coordinator #7", size);
        seat.focus("force");
        assert!(!keys_shown(&seat).contains("Steer"), "{}", seat.text());
        seat.hears("@plover force");
        if size.0 >= 80 {
            let keys = keys_shown(&seat);
            assert!(keys.contains("s Steer · x Stop agent"), "{}", seat.text());
        }
        seat.press(Char('s'));
        let typed =
            "Look at the queue first, and only then at the pool, which was ruled out already";
        for letter in typed.chars() {
            seat.press(Char(letter));
        }
        seat.press(Backspace);
        // The end of a long text is what a person is writing.
        let row = notice(&seat);
        assert!(row.starts_with("To @plover: "), "{row}");
        assert!(row.contains("out alread"), "{row}");
        let keys = keys_shown(&seat);
        assert!(keys.contains("Enter Send · Esc Cancel"), "{}", seat.text());
        // Lines that arrive change neither the text nor whom it is for.
        poll(&mut seat, &told, "coordinator #8");
        assert_eq!(notice(&seat), row);
        seat.press(Esc);
        seat.press(Char('x'));
        let asks = notice(&seat);
        assert!(asks.starts_with("stop agent @plover force?"), "{asks}");
        assert!(!seat.press(Char('x')).is_empty());
    }
}

#[test]
fn a_click_selects_a_row_and_a_second_one_opens_it() {
    let told = shutdown();
    for size in SIZES {
        let mut seat = on(Tab::Team, &told, "finished", size);
        assert!(seat.click(seat.find("  @curlew")));
        assert_eq!(seat.focused(), "test");
        assert!(seat.click(seat.find("> @curlew")));
        assert_eq!(
            seat.state.swarm.is_member_open(&seat.state.progress),
            Some(true)
        );
        assert!(!seat.click(Position::new(5, seat.area.height - 2)));

        let mut seat = on(Tab::Board, &told, "finished", size);
        seat.press(Up);
        seat.press(Up);
        let row = seat.find("> ").y;
        assert!(
            !seat.click(Position::new(10, row + 1)),
            "a round begins there"
        );
        assert!(seat.click(Position::new(10, row + 2)));
        let line = seat.state.swarm.line().unwrap().line.n;
        assert_eq!(line, told.board.len() as u64 - 1);
    }
}

#[test]
fn the_lists_say_the_same_without_colour() {
    let told = shutdown();
    let plain = |styles: &ViewStyles, seat: &Seat| {
        let mut buffer = Buffer::empty(seat.area);
        let theme = styles.workflow_theme();
        WorkflowView::render_themed(seat.area, &mut buffer, &seat.state, &theme, styles);
        buffer
    };
    for tab in [Tab::Team, Tab::Board] {
        for size in SIZES {
            let mut seat = on(tab, &told, "@dunlin timer lost", size);
            seat.press(Char('a'));
            let buffer = plain(&resolved(ColorDepth::None).views, &seat);
            let cells = buffer.content.iter();
            assert!(
                cells
                    .clone()
                    .all(|c| c.fg == Color::Reset && c.bg == Color::Reset)
            );
            assert_eq!(text(&buffer), seat.text());
            // Borders and rules of plain characters.
            let rows = text(&plain(&ascii().views, &seat));
            assert!(!rows.contains(['│', '┌', '┘']), "{rows}");
            assert!(!rows.contains("Round 8 ─"), "{rows}");
        }
    }
}

#[test]
fn foreign_text_in_the_lists_is_only_text() {
    let nasty = "\u{1b}[31mred\u{7} 漢字漢字漢字 e\u{301}\u{202e}\n\tnew line and a very long rest of the text";
    let lines = many(60, nasty);
    for size in [
        (120, 40),
        (80, 24),
        (60, 20),
        (40, 12),
        (24, 10),
        (12, 6),
        (3, 3),
    ] {
        for tab in [Tab::Team, Tab::Board] {
            let mut seat = seat_with(lines.clone(), size.0, size.1);
            show(&mut seat, tab);
            for key in [Up, Enter, Esc, Char('f'), Right, Up, Home] {
                let rows = seat.text();
                assert!(
                    !rows.contains(['\u{1b}', '\u{7}', '\u{202e}', '\t']),
                    "{rows}"
                );
                assert_eq!(rows.lines().count(), usize::from(size.1));
                seat.press(key);
            }
        }
    }
}

#[test]
fn keys_that_do_nothing_here_say_what_they_need() {
    let told = shutdown();
    let mut seat = on(Tab::Team, &told, "finished", (80, 24));
    seat.keys = KeyMap::defaults();
    seat.press(Char('f'));
    assert_eq!(notice(&seat), "The filter works on the Board.");
    seat.press(Char('r'));
    assert_eq!(notice(&seat), "A turn of a swarm cannot be restarted.");
    // Space means nothing on the board, and neither do the arrows to the side.
    let mut seat = on(Tab::Board, &told, "finished", (80, 24));
    let before = seat.text();
    seat.keys(&[Char(' '), Left, Right]);
    assert_eq!(seat.text(), before);
}

#[test]
fn thousands_of_lines_are_gone_through_from_end_to_end() {
    let lines = many(3_000, "Look");
    let count = lines.len();
    let mut seat = seat_with(lines, 80, 24);
    show(&mut seat, Tab::Board);
    let newest = chosen(&seat);
    let mut rows = std::collections::BTreeSet::new();
    for _ in 0..count.div_ceil(10) {
        rows.extend(list(&seat));
        seat.press(PageUp);
    }
    // Every piece passes by, and the list says how long it is.
    for n in 0..3_000 {
        let words = format!("@Look: Look {n}");
        assert!(rows.iter().any(|row| row.ends_with(&words)), "{words}");
    }
    assert!(seat.text().contains(&format!(" {count} lines ")));
    assert!(chosen(&seat).contains("You "), "{}", chosen(&seat));
    seat.press(End);
    assert_eq!(chosen(&seat), newest);
    seat.press(Home);
    assert_eq!(seat.focused(), "goal");
}
