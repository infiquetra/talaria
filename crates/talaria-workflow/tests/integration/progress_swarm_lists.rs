//! The members of a swarm and the lines of its board, as lists that a person goes through.
use crate::{
    progress_swarm_view::{board, focus, follow, opened, piece, press, session, two_swarms, works},
    swarm_story::{START_MS, Story, Teller, charter, plans, shutdown},
};
use serde_json::{Value, json};
use talaria_workflow::{
    progress::{
        ProgressEffect, ProgressInput, ProgressKey, ProgressState,
        swarm::Standing,
        swarm_view::{Focus, Kind, Only, Row, SwarmKey, Tab},
        update,
    },
    swarm::board::Line,
};

/// The view of a run on one of its tabs.
fn on(tab: Tab, told: &Story, what: &str) -> ProgressState {
    let mut state = opened(told, what);
    press(&mut state, SwarmKey::Show(tab));
    assert_eq!(state.swarm.tab(), Some(tab));
    state
}

fn keys(state: &mut ProgressState, keys: &[ProgressKey]) -> Vec<ProgressEffect> {
    let effects = keys
        .iter()
        .flat_map(|key| update(state, ProgressInput::Key(key.clone())));
    effects.collect()
}

fn line(value: Value) -> Line {
    serde_json::from_value(value).unwrap()
}

/// A line of a kind that no version knows yet.
fn note(n: usize) -> Line {
    line(
        json!({"v": 2, "n": n, "swarm": 1, "after": null, "by": "@heron", "type": "mention", "text": "Hello"}),
    )
}

/// The numbers of the lines that are shown, and the one that is selected.
fn shown(state: &ProgressState) -> (Vec<u64>, Option<u64>) {
    let listed = state.swarm.listed();
    let numbers = listed.lines.iter().map(|entry| entry.line.n).collect();
    (numbers, state.swarm.line().map(|entry| entry.line.n))
}

/// The rows of the team in words, and which one is selected.
fn team(state: &ProgressState) -> (Vec<String>, usize) {
    let team = state.swarm.team(&state.progress).unwrap();
    let pieces = &state.swarm.board().unwrap().pieces;
    let rows = team.rows.iter().map(|row| match row {
        Row::Coordinator => "coordinator".to_owned(),
        Row::Verifier => "verifier".to_owned(),
        Row::Member { member, piece, .. } => format!("{} {}", member.name, pieces[*piece].id),
        Row::Piece(piece) => format!("- {}", pieces[*piece].id),
    });
    (rows.collect(), team.chosen)
}

#[test]
fn tab_goes_through_what_the_run_has() {
    let tabs = |state: &mut ProgressState| -> Vec<Tab> {
        let start = state.swarm.tab().unwrap();
        let mut tabs = vec![start];
        loop {
            press(state, SwarmKey::Tab);
            match state.swarm.tab().unwrap() {
                tab if tab == start => return tabs,
                tab => tabs.push(tab),
            }
        }
    };
    let of_a_swarm = [Tab::Swarm, Tab::Map, Tab::Team, Tab::Board];
    let mut state = opened(&shutdown(), "coordinator #7");
    assert_eq!(tabs(&mut state), of_a_swarm);

    // The list of agents is there for whoever is no member.
    let with_agents = [&of_a_swarm[..], &[Tab::Agents]].concat();
    let mut told = Teller::open("beside", charter("Find it.", &["It is known."], 2));
    told.end(
        1.0,
        "coordinator #1",
        1_000,
        plans("Wait.", json!([]), json!([])),
    );
    told.beside(1.5, "write the report");
    let mut state = opened(&told.stop(), "write the report");
    assert_eq!(tabs(&mut state), with_agents);
    // It goes on when the board cannot be read any more.
    let mut state = opened(&shutdown(), "coordinator #7");
    update(&mut state, ProgressInput::Board(Err("not a line".into())));
    assert_eq!(tabs(&mut state), with_agents);
}

#[test]
fn the_team_has_a_row_for_every_member() {
    let told = shutdown();
    let state = on(Tab::Team, &told, "@dunlin timer lost");
    let (rows, _) = team(&state);
    // Each with the piece that needs a person, is worked on, or came last.
    let expected = [
        "coordinator",
        "@heron wait",
        "@plover force",
        "@kestrel logger",
        "@curlew test",
        "@dunlin timer",
    ];
    assert_eq!(rows, expected);
    let standings = state.swarm.team(&state.progress).unwrap().standings;
    let board = state.swarm.board().unwrap();
    assert_eq!(
        standings[board.position("timer").unwrap()],
        Standing::NeedsYou
    );
    // Before the first round there is the coordinator alone.
    let state = on(Tab::Team, &told, "opened");
    assert_eq!(team(&state), (vec!["coordinator".to_owned()], 0));
}

#[test]
fn a_member_opens_to_its_pieces() {
    let told = shutdown();
    let mut state = on(Tab::Team, &told, "@dunlin timer lost");
    focus(&mut state, "force");
    assert_eq!(team(&state).1, 2);
    keys(&mut state, &[ProgressKey::Down]);
    assert_eq!((team(&state).1, &state.swarm.focus), (3, &piece("logger")));

    // Opened, one of its pieces is selected instead of the member.
    press(&mut state, SwarmKey::Open);
    let (rows, chosen) = team(&state);
    assert_eq!(
        rows[3..7],
        ["@kestrel logger", "- history", "- copies", "- logger"]
    );
    assert_eq!(
        (chosen, state.swarm.is_member_open(&state.progress)),
        (6, Some(true))
    );
    assert_eq!(state.swarm.page, None);
    keys(&mut state, &[ProgressKey::Up]);
    assert_eq!(state.swarm.focus, piece("copies"));
    keys(&mut state, &[ProgressKey::Up, ProgressKey::Up]);
    assert_eq!(state.swarm.focus, piece("force"), "its own row is no stop");
    keys(&mut state, &[ProgressKey::Down]);
    assert_eq!(state.swarm.focus, piece("history"));

    // Enter leads to the page of the piece, and Esc back one step at a time.
    press(&mut state, SwarmKey::Open);
    assert_eq!(
        (state.swarm.page, &state.swarm.focus),
        (Some(0), &piece("history"))
    );
    for (page, open) in [(None, Some(true)), (None, Some(false))] {
        keys(&mut state, &[ProgressKey::CloseView]);
        let now = (
            state.swarm.page,
            state.swarm.is_member_open(&state.progress),
        );
        assert_eq!(now, (page, open));
        assert!(!state.closed);
    }
    assert_eq!(team(&state).0.len(), 6);
    keys(&mut state, &[ProgressKey::CloseView]);
    assert!(state.closed);
}

#[test]
fn a_member_with_one_piece_leads_to_its_page_at_once() {
    let told = shutdown();
    let mut state = on(Tab::Team, &told, "@dunlin timer lost");
    focus(&mut state, "timer");
    assert_eq!(state.swarm.is_member_open(&state.progress), None);
    press(&mut state, SwarmKey::Open);
    assert_eq!((state.swarm.page, team(&state).0.len()), (Some(0), 6));
    // The coordinator has a page of its own, also when the goal was selected before.
    let mut state = opened(&told, "finished");
    assert_eq!(state.swarm.focus, Focus::Goal);
    press(&mut state, SwarmKey::Show(Tab::Team));
    assert_eq!(team(&state).1, 0);
    press(&mut state, SwarmKey::Open);
    assert_eq!(
        (state.swarm.page, &state.swarm.focus),
        (Some(0), &Focus::Coordinator)
    );
}

#[test]
fn the_arrows_and_space_open_and_close_a_member() {
    let told = shutdown();
    let mut state = on(Tab::Team, &told, "@dunlin timer lost");
    focus(&mut state, "logger");
    let is_open = |state: &ProgressState| state.swarm.is_member_open(&state.progress);
    for (open, close) in [
        (ProgressKey::Right, ProgressKey::Left),
        (
            ProgressKey::Swarm(SwarmKey::Fold),
            ProgressKey::Swarm(SwarmKey::Fold),
        ),
    ] {
        keys(&mut state, std::slice::from_ref(&open));
        assert_eq!(is_open(&state), Some(true), "{open:?}");
        keys(&mut state, &[close]);
        assert_eq!(is_open(&state), Some(false));
    }
    // Only one is open at a time.
    keys(&mut state, &[ProgressKey::Right]);
    focus(&mut state, "test");
    keys(&mut state, &[ProgressKey::Right]);
    assert_eq!(team(&state).0.len(), 6 + 2);
    // There is nothing to open here.
    focus(&mut state, "timer");
    state.footer = None;
    press(&mut state, SwarmKey::Fold);
    assert_eq!(
        state.footer.as_deref(),
        Some("This member has one piece so far.")
    );
}

#[test]
fn a_member_used_what_all_its_pieces_used() {
    let told = shutdown();
    let mut state = on(Tab::Team, &told, "finished");
    let used = |state: &ProgressState| {
        let spend = state
            .swarm
            .spend_of_member(Some("@kestrel"), &state.progress);
        let turns = |name| state.swarm.count_turns(name, &state.progress);
        (spend.tokens, turns(Some("@kestrel")), turns(None))
    };
    assert_eq!(used(&state), (63_000 + 109_000 + 104_000, 3, 12));
    // Its third piece came with the seventh round, after the coordinator's seventh turn.
    while state.swarm.round().0 > 6 {
        press(&mut state, SwarmKey::Back);
    }
    assert_eq!(used(&state), (63_000 + 109_000, 2, 7));
}

#[test]
fn the_board_has_every_line_in_its_order() {
    let told = shutdown();
    let mut state = on(Tab::Board, &told, "finished");
    let all: Vec<_> = (1..=told.board.len() as u64).collect();
    assert_eq!(shown(&state), (all.clone(), all.last().copied()));
    assert_eq!(state.swarm.count_lines(), all.len());
    let rounds: Vec<_> = state.swarm.listed().lines.iter().map(|e| e.round).collect();
    assert!(rounds.is_sorted() && rounds[0] == 0 && rounds.ends_with(&[12]));

    // One of a kind that this version does not know is there too, and only once.
    let new = [told.board[3].clone(), note(all.len() + 1)];
    board(&mut state, &new);
    board(&mut state, &new);
    assert_eq!(shown(&state).0.len(), all.len() + 1);
    assert_eq!(
        Kind::of(&state.swarm.line().unwrap().line.post),
        Kind::Unknown
    );
    assert_eq!(state.swarm.focus, Focus::Coordinator);
}

#[test]
fn the_selection_stays_with_the_newest_line_until_it_is_moved() {
    let told = shutdown();
    let count = |what: &str| told.moment(what).board as u64;
    let mut state = on(Tab::Board, &told, "coordinator #3");
    follow(&mut state, &told, "coordinator #3", "coordinator #4");
    assert_eq!(shown(&state).1, Some(count("coordinator #4")));
    keys(&mut state, &[ProgressKey::Up, ProgressKey::Up]);
    let there = count("coordinator #4") - 2;
    assert_eq!(shown(&state).1, Some(there));
    follow(&mut state, &told, "coordinator #4", "coordinator #5");
    assert_eq!(shown(&state).1, Some(there));
    press(&mut state, SwarmKey::Home);
    assert_eq!(
        (shown(&state).1, &state.swarm.focus),
        (Some(1), &Focus::Goal)
    );
    keys(&mut state, &[ProgressKey::Up]);
    assert_eq!(shown(&state).1, Some(1));
    press(&mut state, SwarmKey::PageDown);
    assert_eq!(shown(&state).1, Some(11));
    press(&mut state, SwarmKey::End);
    follow(&mut state, &told, "coordinator #5", "coordinator #6");
    assert_eq!(shown(&state).1, Some(count("coordinator #6")));
}

#[test]
fn f_shows_only_the_lines_like_the_selected_one() {
    let told = shutdown();
    let mut state = on(Tab::Board, &told, "finished");
    let is = |post: &dyn Fn(&Line) -> bool| -> Vec<u64> {
        let lines = told.board.iter().filter(|line| post(line));
        lines.map(|line| line.n).collect()
    };
    let text = |line: &Line| serde_json::to_string(line).unwrap();
    let result = is(&|line| line.by == "@kestrel" && text(line).contains("\"copies\""));
    press(&mut state, SwarmKey::Line(result[0]));
    let of_kestrel = is(&|line| {
        let text = text(line);
        line.by == "@kestrel" || text.contains("\"worker\":\"@kestrel\"")
    });
    let of_the_piece = is(&|line| text(line).contains("\"piece\":\"copies\""));
    let results = is(&|line| text(line).contains("\"type\":\"result\""));
    let all = is(&|_| true);
    assert_eq!((of_kestrel.len(), of_the_piece.len()), (9, 3));
    for (only, lines) in [
        (Some(Only::Member("@kestrel".into())), &of_kestrel),
        (Some(Only::Piece("copies".into())), &of_the_piece),
        (Some(Only::Kind(Kind::Result)), &results),
        (None, &all),
    ] {
        assert_eq!(state.swarm.next_only(), only);
        keys(&mut state, &[ProgressKey::CycleFilter]);
        assert_eq!(state.swarm.only(), only.as_ref());
        // The line a person stands on stays.
        assert_eq!(shown(&state), (lines.clone(), Some(result[0])), "{only:?}");
    }
    // A line about no piece passes that step over.
    let plan = is(&|line| text(line).contains("\"planned\""))[2];
    press(&mut state, SwarmKey::Line(plan));
    keys(&mut state, &[ProgressKey::CycleFilter]);
    let coordinator = Only::Member("coordinator".into());
    assert_eq!(state.swarm.only(), Some(&coordinator));
    keys(&mut state, &[ProgressKey::CycleFilter]);
    assert_eq!(state.swarm.only(), Some(&Only::Kind(Kind::Plan)));
    // Esc shows everything again before it closes the view.
    keys(&mut state, &[ProgressKey::CloseView]);
    assert_eq!(
        (state.swarm.only(), shown(&state).1, state.closed),
        (None, Some(plan), false)
    );
    keys(&mut state, &[ProgressKey::CloseView]);
    assert!(state.closed);
}

#[test]
fn a_filter_belongs_to_the_board() {
    let told = shutdown();
    for tab in [Tab::Swarm, Tab::Map, Tab::Team] {
        let mut state = on(tab, &told, "coordinator #7");
        keys(&mut state, &[ProgressKey::CycleFilter]);
        assert_eq!(
            state.footer.as_deref(),
            Some("The filter works on the Board.")
        );
        assert_eq!(state.swarm.only(), None);
    }
}

#[test]
fn the_board_ends_at_the_round_on_the_screen() {
    let told = shutdown();
    let mut state = on(Tab::Board, &told, "finished");
    let end = |what: &str| told.moment(what).board as u64;
    press(&mut state, SwarmKey::Back);
    // The twelfth turn begins with a plan of its own.
    assert_eq!(state.swarm.round().0, 11);
    assert_eq!(shown(&state).1, Some(end("@heron proof")));
    press(&mut state, SwarmKey::Back);
    assert_eq!(shown(&state).1, Some(end("@kestrel logger")));
    // The last piece starts when that result is in.
    assert_eq!(state.swarm.focus, piece("proof"));
    keys(&mut state, &[ProgressKey::Up]);
    assert_eq!(state.swarm.focus, piece("logger"));
    press(&mut state, SwarmKey::Forward);
    assert_eq!(shown(&state).1, Some(end("@heron proof")));
    press(&mut state, SwarmKey::End);
    assert!(!state.swarm.looks_back());
    assert_eq!(shown(&state).1, Some(end("finished")));
}

#[test]
fn enter_leads_from_a_line_to_what_it_is_about() {
    let told = shutdown();
    let mut state = on(Tab::Board, &told, "finished");
    for (n, about) in [
        (1, Focus::Goal),
        (2, Focus::Coordinator),
        (3, piece("hang")),
        (told.board.len() as u64, Focus::Coordinator),
    ] {
        press(&mut state, SwarmKey::Line(n));
        press(&mut state, SwarmKey::Open);
        assert_eq!((state.swarm.page, &state.swarm.focus), (Some(0), &about));
        keys(&mut state, &[ProgressKey::CloseView]);
        assert_eq!((state.swarm.page, shown(&state).1), (None, Some(n)));
    }
    // A page that led on to another card comes back to a line about that one.
    press(&mut state, SwarmKey::Line(3));
    press(&mut state, SwarmKey::Open);
    focus(&mut state, "pool");
    keys(&mut state, &[ProgressKey::CloseView]);
    assert_eq!(state.swarm.focus, piece("pool"));
    let about = state.swarm.line().unwrap().line.clone();
    assert!(
        serde_json::to_string(&about)
            .unwrap()
            .contains("Every connection came back")
    );
}

#[test]
fn the_piece_stays_the_same_from_tab_to_tab() {
    let told = shutdown();
    let mut state = opened(&told, "coordinator #7");
    focus(&mut state, "wait");
    for tab in [Tab::Map, Tab::Team, Tab::Board, Tab::Swarm] {
        press(&mut state, SwarmKey::Tab);
        assert_eq!(
            (state.swarm.tab(), &state.swarm.focus),
            (Some(tab), &piece("wait"))
        );
    }
    press(&mut state, SwarmKey::Show(Tab::Board));
    keys(&mut state, &[ProgressKey::Up]);
    let there = state.swarm.focus.clone();
    assert_ne!(there, piece("wait"));
    press(&mut state, SwarmKey::Show(Tab::Team));
    assert_eq!(state.swarm.focus, there);
    // Whoever did not select anything sees the newest line, and goes on as before after it.
    let mut state = opened(&told, "coordinator #7");
    let start = state.swarm.focus.clone();
    press(&mut state, SwarmKey::Show(Tab::Board));
    let newest = told.moment("coordinator #7").board as u64;
    assert_eq!(shown(&state).1, Some(newest));
    assert_ne!(state.swarm.focus, start);
    press(&mut state, SwarmKey::Tab);
    assert_eq!(
        (state.swarm.tab(), &state.swarm.focus),
        (Some(Tab::Swarm), &start)
    );
}

#[test]
fn the_selected_member_can_be_steered_stopped_and_opened() {
    let told = shutdown();
    for tab in [Tab::Swarm, Tab::Map, Tab::Team, Tab::Board] {
        let mut state = on(tab, &told, "coordinator #7");
        focus(&mut state, "force");
        let mut agents = state.progress.agents.iter();
        let agent = agents.find(|agent| agent.label == "@plover force");
        let session_id = agent.unwrap().session_id.clone().unwrap();
        works(&mut state, session_id);
        keys(&mut state, &[ProgressKey::StopAgent]);
        let asks = state.confirmation_text().unwrap();
        assert!(asks.starts_with("stop piece force?"), "{asks}");
        keys(&mut state, &[ProgressKey::CloseView]);
        assert!(state.confirmation_text().is_none());
        keys(&mut state, &[ProgressKey::Steer]);
        assert_eq!(state.steer_input.as_deref(), Some(""), "{:?}", state.footer);
        let sent = keys(
            &mut state,
            &[
                ProgressKey::Char('h'),
                ProgressKey::Char('i'),
                ProgressKey::Enter,
            ],
        );
        assert!(!sent.is_empty(), "{:?}", state.footer);
        let opened = press(&mut state, SwarmKey::Session);
        assert!(session(&opened).is_some(), "{opened:?}");

        keys(&mut state, &[ProgressKey::RestartAgent]);
        assert_eq!(
            state.footer.as_deref(),
            Some("A turn of a swarm cannot be restarted.")
        );
    }
}

#[test]
fn nobody_works_on_the_goal_or_on_a_piece_that_waits_or_is_done() {
    let mut state = opened(&shutdown(), "coordinator #9");
    let goal = "The goal has no agent. Select a piece or the coordinator.";
    for (card, steer, stop) in [
        (Focus::Goal, goal, Some(goal)),
        // A piece can be stopped before anybody works on it.
        (
            piece("proof"),
            "This piece has not started, so no agent works on it yet.",
            None,
        ),
        (
            piece("hang"),
            "Its turn is over, so it cannot be steered or stopped.",
            Some("The piece hang has ended already."),
        ),
    ] {
        press(&mut state, SwarmKey::Focus(card));
        for (key, why) in [
            (ProgressKey::Steer, Some(steer)),
            (ProgressKey::StopAgent, stop),
        ] {
            state.footer = None;
            keys(&mut state, &[key]);
            assert_eq!(state.footer.as_deref(), why);
            assert_eq!(state.confirmation_text().is_some(), why.is_none());
        }
        keys(&mut state, &[ProgressKey::CloseView]);
    }
}

#[test]
fn another_swarm_starts_with_lists_of_its_own() {
    let told = two_swarms();
    let first = told.moment("coordinator #2");
    let second = told.moments.iter();
    let second: Vec<_> = second.filter(|m| m.at_ms >= START_MS + 300_000).collect();
    let mut state = on(Tab::Board, &told, "coordinator #2");
    press(&mut state, SwarmKey::Line(3));
    keys(&mut state, &[ProgressKey::CycleFilter]);
    assert!(state.swarm.only().is_some());
    let records = told.journal[first.journal..second[1].journal].to_vec();
    update(&mut state, ProgressInput::Journal(records));
    board(&mut state, &told.board[first.board..second[1].board]);
    let (numbers, chosen) = shown(&state);
    assert_eq!(
        (state.swarm.only(), chosen),
        (None, numbers.last().copied())
    );
    assert_eq!(numbers.first(), Some(&(first.board as u64 + 1)));
    // Back past its start is the board of the first one.
    for _ in 0..2 {
        press(&mut state, SwarmKey::Back);
    }
    assert_eq!(shown(&state).0.len(), first.board);
}
