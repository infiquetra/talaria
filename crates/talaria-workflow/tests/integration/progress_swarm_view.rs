//! What a person sees of a swarm and what their keys do, without a screen.
use crate::swarm_story::{self as story, Story, Teller, charter, found, plans, shutdown};
use hermes_contract::{events::Notification, schemas::ToolStartPayload};
use serde_json::json;
use talaria_workflow::{
    engine::AgentOutcome,
    progress::{
        Filter, ProgressEffect, ProgressInput, ProgressKey, ProgressState, RunProgress,
        live::NodeKey,
        swarm::Standing,
        swarm_view::{Focus, Move, Said, Spend, Spot, SwarmKey, Tab, Wrapped},
        update,
    },
};

/// The view of a run that is opened at a moment of the story.
pub fn opened(told: &Story, what: &str) -> ProgressState {
    let (lines, records, at_ms) = told.at(what);
    let mut state = ProgressState::new(RunProgress::from_records(&told.manifest, records));
    state.now_ms = at_ms;
    board(&mut state, lines);
    update(&mut state, ProgressInput::Connected(true));
    state
}

/// The same, on the map.
fn on_map(told: &Story, what: &str) -> ProgressState {
    let mut state = opened(told, what);
    press(&mut state, SwarmKey::Show(Tab::Map));
    state
}

pub fn board(state: &mut ProgressState, lines: &[talaria_workflow::swarm::board::Line]) {
    let end = state.swarm.offset + lines.len() as u64;
    update(state, ProgressInput::Board(Ok((lines.to_vec(), end))));
}

/// What a poll reads between two moments of the story.
pub fn follow(state: &mut ProgressState, told: &Story, from: &str, to: &str) {
    let (from, to) = (told.moment(from), told.moment(to));
    let records = told.journal[from.journal..to.journal].to_vec();
    update(state, ProgressInput::Journal(records));
    board(state, &told.board[from.board..to.board]);
    update(state, ProgressInput::Clock { now_ms: to.at_ms });
}

/// The gateway tells that the agent of a session does something.
pub fn works(state: &mut ProgressState, session_id: String) {
    let event = Notification::ToolStart(ToolStartPayload {
        tool_id: "tool-1".into(),
        name: "read".into(),
        preview: None,
        args: None,
        args_text: None,
        context: None,
        labels: None,
    });
    update(state, ProgressInput::Gateway { session_id, event });
}

pub fn press(state: &mut ProgressState, key: SwarmKey) -> Vec<ProgressEffect> {
    update(state, ProgressInput::Key(ProgressKey::Swarm(key)))
}

pub fn focus(state: &mut ProgressState, id: &str) {
    press(state, SwarmKey::Focus(piece(id)));
}

pub fn piece(id: &str) -> Focus {
    Focus::Piece(id.into())
}

pub fn session(effects: &[ProgressEffect]) -> Option<&str> {
    match effects {
        [ProgressEffect::OpenSession { session_id }] => Some(session_id),
        _ => None,
    }
}

#[test]
fn a_run_with_a_swarm_opens_on_the_swarm() {
    let told = shutdown();
    for (what, expected) in [
        ("opened", Focus::Coordinator),
        ("coordinator #1", piece("hang")),
        // Rounds 10 and 11 added nothing.
        ("coordinator #11", piece("proof")),
        ("finished", Focus::Goal),
    ] {
        let state = opened(&told, what);
        assert_eq!(state.swarm.tab(), Some(Tab::Swarm), "{what}");
        assert_eq!(state.swarm.focus, expected, "{what}");
        assert!(state.swarm.page.is_none() && !state.swarm.looks_back());
    }
}

#[test]
fn a_run_without_a_swarm_knows_no_swarm_key() {
    let told = shutdown();
    let mut state = ProgressState::new(RunProgress::from_records(&told.manifest, &[]));
    update(&mut state, ProgressInput::Board(Ok((vec![], 0))));
    let before = state.revision;
    for key in [
        SwarmKey::Tab,
        SwarmKey::Open,
        SwarmKey::Back,
        SwarmKey::Fold,
        SwarmKey::Session,
    ] {
        assert_eq!(press(&mut state, key), []);
    }
    assert_eq!((state.swarm.tab(), state.revision), (None, before));
    assert!(state.swarm.board().is_none());
}

#[test]
fn a_followed_run_is_the_run_opened_later() {
    let told = shutdown();
    let mut state = opened(&told, "opened");
    let mut from = "opened";
    for moment in &told.moments[1..] {
        follow(&mut state, &told, from, &moment.what);
        from = &moment.what;
        let fresh = opened(&told, &moment.what);
        assert_eq!(state.swarm.board(), fresh.swarm.board(), "{from}");
        let standings = |state: &ProgressState| -> Vec<Standing> {
            let board = state.swarm.board().unwrap();
            let agents = state.swarm.agents(&state.progress);
            let pieces = board.pieces.iter();
            pieces.map(|piece| board.standing(piece, agents)).collect()
        };
        assert_eq!(standings(&state), standings(&fresh), "{from}");
        assert_eq!(
            state.swarm.spend(&state),
            fresh.swarm.spend(&fresh),
            "{from}"
        );
        let in_the_middle = match state.swarm.is_closed() {
            true => Focus::Goal,
            false => Focus::Coordinator,
        };
        assert_eq!(state.swarm.focus, in_the_middle, "nothing moved the focus");
    }
}

#[test]
fn the_focus_and_the_folds_stay_while_pieces_arrive() {
    let told = shutdown();
    let mut state = on_map(&told, "coordinator #3");
    focus(&mut state, "hang");
    press(&mut state, SwarmKey::Fold);
    focus(&mut state, "pool");
    follow(&mut state, &told, "coordinator #3", "coordinator #7");
    assert_eq!(state.swarm.focus, piece("pool"));
    let board = state.swarm.board().unwrap();
    assert_eq!(state.swarm.folds(board).len(), 1);
    // A piece the fold hides cannot get the focus on the map; its fold gets it.
    focus(&mut state, "copies");
    assert_eq!(state.swarm.focus, piece("hang"));
    // Space opens the fold again.
    press(&mut state, SwarmKey::Fold);
    focus(&mut state, "copies");
    assert_eq!(state.swarm.focus, piece("copies"));
}

#[test]
fn a_piece_that_nothing_follows_from_does_not_fold() {
    let told = shutdown();
    let mut state = on_map(&told, "coordinator #3");
    for card in [piece("pool"), Focus::Goal] {
        press(&mut state, SwarmKey::Focus(card));
        press(&mut state, SwarmKey::Fold);
        assert_eq!(state.footer.as_deref(), Some("Nothing to fold here."));
        let board = state.swarm.board().unwrap();
        assert!(state.swarm.folds(board).is_empty());
    }
    press(&mut state, SwarmKey::Focus(Focus::Coordinator));
    press(&mut state, SwarmKey::Fold);
    assert_eq!(state.swarm.folds(state.swarm.board().unwrap()).len(), 1);
}

#[test]
fn a_person_can_look_back_round_by_round() {
    let told = shutdown();
    let mut state = opened(&told, "coordinator #4");
    let mut seen = vec![];
    for _ in 0..5 {
        press(&mut state, SwarmKey::Back);
        let round = state.swarm.round();
        let pieces = state.swarm.board().unwrap().pieces.len();
        seen.push((round, pieces, state.swarm.focus.clone()));
    }
    assert_eq!(
        seen,
        [
            ((3, 4), 5, piece("wait")),
            // The second round added nothing, so its plan is what is new.
            ((2, 4), 3, Focus::Coordinator),
            ((1, 4), 3, piece("hang")),
            ((0, 4), 0, Focus::Coordinator),
            ((0, 4), 0, Focus::Coordinator),
        ]
    );
    assert_eq!(state.footer.as_deref(), Some("This is the start."));
    assert!(state.swarm.agents(&state.progress).is_none());

    // The past stays as it was while the run goes on.
    press(&mut state, SwarmKey::Forward);
    follow(&mut state, &told, "coordinator #4", "coordinator #9");
    assert_eq!(state.swarm.round(), (1, 9));
    assert_eq!(state.swarm.board().unwrap().pieces.len(), 3);
    press(&mut state, SwarmKey::Newest);
    assert_eq!(state.swarm.round(), (9, 9));
    assert!(!state.swarm.looks_back());
    press(&mut state, SwarmKey::Forward);
    assert_eq!(state.footer.as_deref(), Some("This is the latest round."));
    press(&mut state, SwarmKey::Start);
    assert_eq!(state.swarm.round(), (0, 9));
}

#[test]
fn the_newest_key_goes_to_the_pieces_that_were_added_last() {
    let told = shutdown();
    let mut state = on_map(&told, "coordinator #1");
    focus(&mut state, "pool");
    follow(&mut state, &told, "coordinator #1", "coordinator #4");
    assert_eq!(state.swarm.focus, piece("pool"));
    press(&mut state, SwarmKey::Newest);
    // The fourth round added nothing.
    assert_eq!(state.swarm.focus, piece("wait"));
    assert_eq!(state.swarm.round(), (4, 4));
    // A fold that hides them stays.
    focus(&mut state, "hang");
    press(&mut state, SwarmKey::Fold);
    press(&mut state, SwarmKey::Newest);
    assert_eq!(state.swarm.focus, piece("hang"));
    let mut state = on_map(&told, "finished");
    press(&mut state, SwarmKey::Newest);
    assert_eq!(state.swarm.focus, Focus::Goal);
}

#[test]
fn the_end_of_a_finished_swarm_is_its_last_step() {
    let told = shutdown();
    let mut state = opened(&told, "finished");
    assert!(state.swarm.is_closed());
    press(&mut state, SwarmKey::Forward);
    assert_eq!(
        state.footer.as_deref(),
        Some("This is the end of the swarm.")
    );
    press(&mut state, SwarmKey::Back);
    assert_eq!(state.swarm.round(), (11, 12));
    assert!(state.swarm.board().unwrap().ended.is_none());
    press(&mut state, SwarmKey::Forward);
    assert_eq!(state.swarm.focus, Focus::Goal);
    assert!(state.swarm.board().unwrap().ended.is_some());
}

/// The middle of the honeycomb is the coordinator until there is an answer. Somebody who looks at
/// it sees the answer when it comes, and nobody else is taken away from anything.
#[test]
fn the_answer_takes_the_place_of_the_coordinator() {
    let told = shutdown();
    // It opens before the first piece, so the coordinator is in focus.
    let end = |prepare: fn(&mut ProgressState)| {
        let mut state = opened(&told, "opened");
        assert_eq!(state.swarm.focus, Focus::Coordinator);
        prepare(&mut state);
        follow(&mut state, &told, "opened", "finished");
        state.swarm.focus.clone()
    };
    assert_eq!(end(|_| ()), Focus::Goal);
    let stays: [fn(&mut ProgressState); 2] = [
        |state| {
            press(state, SwarmKey::Open);
        },
        |state| {
            press(state, SwarmKey::Show(Tab::Map));
        },
    ];
    for stay in stays {
        assert_eq!(end(stay), Focus::Coordinator);
    }
    // A person who moved the selection finds it where they left it.
    let moves: [fn(&mut ProgressState); 2] = [
        |state| {
            press(state, SwarmKey::Focus(Focus::Coordinator));
        },
        |state| {
            press(state, SwarmKey::NextPiece);
            press(state, SwarmKey::NextPiece);
        },
    ];
    for went in moves {
        assert_eq!(end(went), Focus::Coordinator);
    }
    let mut state = opened(&told, "@heron proof");
    focus(&mut state, "wait");
    follow(&mut state, &told, "@heron proof", "finished");
    assert_eq!(state.swarm.focus, piece("wait"));
}

#[test]
fn an_earlier_round_shows_what_was_spent_by_then() {
    let told = shutdown();
    let mut state = opened(&told, "finished");
    assert_eq!(state.swarm.spend(&state).tokens, 1_314_000);
    press(&mut state, SwarmKey::Start);
    for _ in 0..3 {
        press(&mut state, SwarmKey::Forward);
    }
    // The first three pieces and three turns of the coordinator.
    let spend = state.swarm.spend(&state);
    assert_eq!(
        spend.tokens,
        63_000 + 141_000 + 118_000 + 12_000 + 14_000 + 17_000
    );
    assert_eq!(spend.unpriced, 3, "the workers' provider names no price");
    assert!((spend.money.unwrap() - 43_000.0 * 4.5e-6).abs() < 1e-9);
    let minute = |minute: f64| Some(story::START_MS + (minute * 60_000.0) as i64);
    assert_eq!(state.swarm.moment(&state.progress), minute(10.9));

    let of = |state: &ProgressState, card| state.swarm.spend_of(&card, &state.progress).tokens;
    assert_eq!(of(&state, piece("hang")), 141_000);
    assert_eq!(of(&state, piece("wait")), 0, "it had not ended");
    let is_open = |state: &ProgressState, id| {
        let spend = state.swarm.spend_of(&piece(id), &state.progress);
        spend.unreported
    };
    assert!(is_open(&state, "wait") && !is_open(&state, "hang"));
    assert_eq!(of(&state, Focus::Coordinator), 43_000);
    press(&mut state, SwarmKey::Newest);
    assert_eq!(of(&state, piece("wait")), 134_000);
    assert_eq!(of(&state, Focus::Goal), 1_314_000);
}

#[test]
fn spend_adds_up_only_what_is_known() {
    assert_eq!(Spend::of([]), Spend::default());
    assert_eq!(Spend::default().money, None);
}

#[test]
fn o_opens_the_session_of_the_card_in_focus() {
    let told = shutdown();
    let mut state = opened(&told, "@dunlin timer rerun");
    let session_of = |label: &str| {
        let agents = opened(&told, "@dunlin timer rerun").progress.agents;
        let mut agents = agents.into_iter().filter(|agent| agent.label == label);
        agents.next().unwrap().stored_session_id.unwrap()
    };
    for (card, label) in [
        (piece("hang"), "@heron hang"),
        (piece("timer"), "@dunlin timer"),
        (Focus::Coordinator, "coordinator #9"),
    ] {
        press(&mut state, SwarmKey::Focus(card));
        let effects = press(&mut state, SwarmKey::Session);
        assert_eq!(session(&effects), Some(session_of(label).as_str()));
        let NodeKey::Agent(key) = &state.selection else {
            panic!("{:?}", state.selection);
        };
        assert_eq!(state.progress.agent(key).unwrap().label, label);
    }
    // Looking back, the coordinator is the turn that ended that round.
    press(&mut state, SwarmKey::Start);
    press(&mut state, SwarmKey::Forward);
    press(&mut state, SwarmKey::Focus(Focus::Coordinator));
    let effects = press(&mut state, SwarmKey::Session);
    assert_eq!(
        session(&effects),
        Some(session_of("coordinator #1").as_str())
    );

    press(&mut state, SwarmKey::Newest);
    for (card, refusal) in [
        (
            Focus::Goal,
            "The goal has no session. Select a piece or the coordinator.",
        ),
        (
            piece("proof"),
            "This piece has not started, so it has no session yet.",
        ),
    ] {
        press(&mut state, SwarmKey::Focus(card));
        assert_eq!(press(&mut state, SwarmKey::Session), []);
        assert_eq!(state.footer.as_deref(), Some(refusal));
    }
    focus(&mut state, "hang");
    update(&mut state, ProgressInput::Connected(false));
    assert_eq!(press(&mut state, SwarmKey::Session), []);
    let disconnected = "gateway disconnected — showing the journal";
    assert_eq!(state.footer.as_deref(), Some(disconnected));
}

#[test]
fn a_goes_to_what_needs_a_person_even_in_a_fold() {
    let told = shutdown();
    let mut state = on_map(&told, "@dunlin timer lost");
    press(&mut state, SwarmKey::Focus(Focus::Coordinator));
    press(&mut state, SwarmKey::Fold);
    update(&mut state, ProgressInput::Key(ProgressKey::NextAttention));
    assert_eq!(state.swarm.focus, piece("timer"));
    assert!(state.swarm.folds(state.swarm.board().unwrap()).is_empty());

    let mut state = on_map(&told, "finished");
    update(&mut state, ProgressInput::Key(ProgressKey::NextAttention));
    assert_eq!(state.footer.as_deref(), Some("no agents need attention"));
    assert_eq!(state.swarm.focus, Focus::Goal);
}

#[test]
fn a_leads_to_the_present_from_an_earlier_round() {
    let told = shutdown();
    let mut state = opened(&told, "@dunlin timer lost");
    let next = |state: &mut ProgressState| {
        update(state, ProgressInput::Key(ProgressKey::NextAttention));
    };
    for back in 1..=2 {
        for _ in 0..back {
            press(&mut state, SwarmKey::Back);
        }
        press(&mut state, SwarmKey::Open);
        press(&mut state, SwarmKey::Scroll(3));
        assert!(state.swarm.looks_back());
        // The board of that round knows of nobody who waits, so it is the present that says it.
        let asks = state.swarm.asks(&state.progress);
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].spot, Spot::Card(piece("timer")));
        assert_eq!(asks[0].agent.label, "@dunlin timer");
        next(&mut state);
        assert!(!state.swarm.looks_back());
        assert_eq!(state.swarm.focus, piece("timer"));
        assert_eq!(state.swarm.page, Some(0), "its page is open");
        press(&mut state, SwarmKey::Back);
        next(&mut state);
        update(&mut state, ProgressInput::Key(ProgressKey::CloseView));
    }
}

#[test]
fn a_leads_to_an_agent_that_is_no_card() {
    let look = json!([{"piece": "p1", "worker": "@heron", "title": "Look", "from": "goal", "needs": [],
        "why": "Because.", "brief": "Look.", "done_when": "It is seen."},
        {"piece": "p2", "worker": "@plover", "title": "Look again", "from": "goal", "needs": [],
        "why": "Because.", "brief": "Look.", "done_when": "It is seen."}]);
    let mut told = Teller::open("beside", charter("Find it.", &["It is known."], 2));
    told.end(
        1.0,
        "coordinator #1",
        1_000,
        plans("Look.", json!([]), look),
    );
    told.beside(1.5, "write the report");
    let failed = AgentOutcome::Failed {
        reason: "no such file".into(),
    };
    told.end(2.0, "@heron p1", 500, failed);
    told.loses(3.0, "write the report");
    told.loses(4.0, "@plover p2");
    let told = told.stop();
    let mut state = opened(&told, "@heron p1");
    assert!(state.swarm.asks(&state.progress).is_empty());
    follow(&mut state, &told, "@heron p1", "@plover p2 lost");
    let spots = |state: &ProgressState| -> Vec<String> {
        let asks = state.swarm.asks(&state.progress);
        asks.iter().map(|ask| ask.agent.label.clone()).collect()
    };
    assert_eq!(spots(&state), ["@plover p2", "write the report"]);

    // Those who wait come first, then what failed, and then the first again.
    let next = |state: &mut ProgressState| {
        update(state, ProgressInput::Key(ProgressKey::NextAttention));
    };
    focus(&mut state, "p1");
    next(&mut state);
    assert_eq!(state.swarm.focus, piece("p2"));
    // The list hides it twice: it is folded, and it shows only those who work.
    state.collapsed.insert(NodeKey::Phase {
        path: vec![],
        title: "Agents".into(),
    });
    state.filter = Filter::Working;
    next(&mut state);
    assert_eq!(state.swarm.tab(), Some(Tab::Agents));
    let selected = state.selected_agent_key().unwrap();
    let agent = state.progress.agent(selected).unwrap();
    assert_eq!(agent.label, "write the report");
    assert!(state.collapsed.is_empty() && state.filter == Filter::All);
    let mut rows = state.visible_nodes().into_iter();
    assert!(
        rows.any(|row| row.key == state.selection),
        "it is on the screen"
    );
    // Tab goes back to where the swarm was.
    press(&mut state, SwarmKey::Tab);
    assert_eq!(state.swarm.tab(), Some(Tab::Swarm));
    assert_eq!(state.swarm.focus, piece("p2"));
}

/// Pieces that all came in the first round, and all start at once.
fn beside_each_other(pieces: &[(&str, &str)]) -> Teller {
    let look = pieces.iter().map(|(id, worker)| {
        json!({"piece": id, "worker": worker, "title": format!("Look at {id}"), "from": "goal",
            "needs": [], "why": "Because.", "brief": "Look.", "done_when": "It is seen."})
    });
    let look = json!(look.collect::<Vec<_>>());
    let mut told = Teller::open("side", charter("Find it.", &["It is known."], 4));
    let plan = plans("Look.", json!([]), look);
    told.end(1.0, "coordinator #1", 1_000, plan);
    told
}

#[test]
fn a_leads_first_to_those_who_wait_for_a_person() {
    let mut told = beside_each_other(&[("p1", "@a"), ("p2", "@b"), ("p3", "@c"), ("p4", "@d")]);
    for (minute, label) in [(2.0, "@a p1"), (3.0, "@b p2")] {
        let reason = "it broke".into();
        told.end(minute, label, 1_000, AgentOutcome::Failed { reason });
    }
    // The engine gave the third up. The fourth is the one that waits for an answer.
    told.abandons(4.0, "@c p3");
    told.loses(5.0, "@d p4");
    let told = told.stop();
    let state = opened(&told, "@d p4 lost");
    assert_eq!(state.swarm.focus, piece("p1"), "it opens on a failed one");
    let asks = state.swarm.asks(&state.progress);
    let asks: Vec<_> = asks.iter().map(|ask| ask.agent.label.as_str()).collect();
    assert_eq!(asks, ["@d p4"]);
    let from = |card: Focus, page: bool| {
        let mut state = opened(&told, "@d p4 lost");
        press(&mut state, SwarmKey::Focus(card));
        if page {
            press(&mut state, SwarmKey::Open);
        }
        let named = state
            .swarm
            .waiting(&state.progress)
            .next
            .map(|ask| ask.spot);
        update(&mut state, ProgressInput::Key(ProgressKey::NextAttention));
        (named, state.swarm.focus)
    };
    let waits = piece("p4");
    for page in [false, true] {
        let others = ["p1", "p2", "p3"].map(piece);
        for card in [Focus::Goal, Focus::Coordinator].into_iter().chain(others) {
            let there = (Some(Spot::Card(waits.clone())), waits.clone());
            assert_eq!(from(card.clone(), page), there, "from {card:?}");
        }
        // Nobody else waits, so the ones that failed or were stopped come next.
        assert_eq!(from(waits.clone(), page), (None, piece("p1")));
    }

    // The only one of all stays in focus, and nothing denies that it waits.
    let alone = shutdown();
    let mut state = opened(&alone, "@dunlin timer lost");
    for _ in 0..2 {
        update(&mut state, ProgressInput::Key(ProgressKey::NextAttention));
        assert_eq!(state.swarm.focus, piece("timer"));
        assert_eq!(state.footer, None);
    }

    // Without anyone who waits the key walks through them.
    let mut state = opened(&told, "@c p3 abandoned");
    for next in ["p2", "p3", "p1"] {
        update(&mut state, ProgressInput::Key(ProgressKey::NextAttention));
        assert_eq!(state.swarm.focus, piece(next));
    }
}

#[test]
fn an_agent_whose_run_was_stopped_does_not_ask_for_a_person() {
    let mut told = beside_each_other(&[("p1", "@a"), ("p2", "@b")]);
    told.end(1.5, "@b p2", 1_000, found("Seen."));
    told.abandons(2.0, "@a p1");
    // A person stopped the run, and the gateway has not confirmed it.
    told.breaks_off(2.5, "aborted");
    told.resumed(3.0);
    told.end(5.0, "@a p1", 1_000, found("Seen."));
    let told = told.stop();
    let standing = |what: &str| {
        let state = opened(&told, what);
        assert!(state.swarm.asks(&state.progress).is_empty(), "{what}");
        let board = state.swarm.board().unwrap();
        let standing = |id| board.standing(board.piece(id).unwrap(), Some(&state.progress));
        assert_eq!(standing("p2"), Standing::Done, "{what}");
        let agent = state.swarm.agent(&piece("p1"), &state.progress).unwrap();
        (standing("p1"), agent.finished_at_ms.is_some())
    };
    assert_eq!(standing("@a p1 abandoned"), (Standing::Stopped, true));
    assert_eq!(standing("broken off"), (Standing::Stopped, true));
    // Its session went on all the time, and the runner follows it again.
    assert_eq!(standing("resumed"), (Standing::Working, false));
    assert_eq!(standing("@a p1"), (Standing::Done, true));
}

#[test]
fn an_agent_that_was_stopped_keeps_its_end_when_its_run_is_resumed() {
    let mut told = beside_each_other(&[("p1", "@a"), ("p2", "@b")]);
    told.end(1.5, "@b p2", 1_000, found("Seen."));
    told.abandons(2.0, "@a p1");
    told.confirms_stop(2.1, "@a p1");
    told.breaks_off(2.5, "aborted");
    told.resumed(62.0);
    let told = told.stop();
    let took = |what: &str| {
        let state = opened(&told, what);
        let agent = state.swarm.agent(&piece("p1"), &state.progress).unwrap();
        (agent.state, agent.duration_ms(state.now_ms))
    };
    // Nothing of this turn ran since it was stopped, so its time stands still.
    let stopped = took("@a p1 stopped");
    for what in ["broken off", "resumed"] {
        assert_eq!(took(what), stopped, "{what}");
    }
}

#[test]
fn a_long_text_is_wrapped_once_for_each_width() {
    let wrapped = Wrapped::default();
    let mut times = 0;
    let mut rows = |text: &str, width: u16| {
        let wrap = |text: &str, width: u16| {
            times += 1;
            let chars: Vec<_> = text.chars().collect();
            let rows = chars.chunks(usize::from(width));
            rows.map(|row| row.iter().collect()).collect()
        };
        (wrapped.rows(text, width, wrap).len(), times)
    };
    let (one, other) = ("a".repeat(1_000), "b".repeat(1_000));
    assert_eq!(rows(&one, 10), (100, 1));
    assert_eq!(rows(&other, 10), (100, 2));
    assert_eq!(rows(&one, 10), (100, 2));
    assert_eq!(rows(&other, 10), (100, 2));
    assert_eq!(rows(&one, 20), (50, 3), "the width changed");
    assert_eq!(rows(&one, 20), (50, 3));
    assert_eq!(rows(&format!("{one}a"), 20), (51, 4), "the text changed");
    // It does not grow without end.
    for n in 0..10_000 {
        rows(&format!("{n}{one}"), 20);
    }
    assert_eq!(rows(&one, 20), (50, 10_005));
}

#[test]
fn every_tab_selects_the_same_agent() {
    let told = shutdown();
    let mut state = on_map(&told, "coordinator #7");
    focus(&mut state, "force");
    press(&mut state, SwarmKey::Show(Tab::Agents));
    let label = |state: &ProgressState| {
        let key = state.selected_agent_key().unwrap();
        state.progress.agent(key).unwrap().label.clone()
    };
    assert_eq!(label(&state), "@plover force");
    update(&mut state, ProgressInput::Key(ProgressKey::Up));
    assert_ne!(label(&state), "@plover force");
    let there = label(&state);
    for tab in [Tab::Swarm, Tab::Map] {
        press(&mut state, SwarmKey::Tab);
        assert_eq!(state.swarm.tab(), Some(tab));
        let agent = state.swarm.agent(&state.swarm.focus, &state.progress);
        assert_eq!(agent.unwrap().label, there);
    }
}

#[test]
fn going_to_the_list_and_back_moves_nothing() {
    let told = shutdown();
    let selected = |state: &ProgressState| {
        let key = state.selected_agent_key().unwrap();
        state.progress.agent(key).unwrap().label.clone()
    };
    // The card in focus from the start, before any key.
    let mut state = opened(&told, "coordinator #1");
    assert_eq!(state.swarm.focus, piece("hang"));
    press(&mut state, SwarmKey::Show(Tab::Agents));
    assert_eq!(selected(&state), "@heron hang");
    press(&mut state, SwarmKey::Tab);
    assert_eq!(state.swarm.focus, piece("hang"));
    // Cards without an agent are not in the list.
    let mut state = opened(&told, "coordinator #9");
    for card in [piece("proof"), Focus::Goal] {
        press(&mut state, SwarmKey::Focus(card.clone()));
        for tab in [Tab::Map, Tab::Team, Tab::Board, Tab::Agents, Tab::Swarm] {
            press(&mut state, SwarmKey::Show(tab));
            assert_eq!(state.swarm.focus, card);
        }
        // Going where one is changes nothing either.
        press(&mut state, SwarmKey::Show(Tab::Swarm));
        assert_eq!(state.swarm.focus, card);
    }
}

#[test]
fn the_run_is_paused_and_stopped_from_every_tab() {
    let told = shutdown();
    let mut state = opened(&told, "coordinator #7");
    focus(&mut state, "force");
    for tab in [Tab::Swarm, Tab::Map, Tab::Team, Tab::Board, Tab::Agents] {
        press(&mut state, SwarmKey::Show(tab));
        update(&mut state, ProgressInput::Key(ProgressKey::StopRun));
        assert!(state.confirmation_text().unwrap().starts_with("stop run?"));
        let stopped = update(&mut state, ProgressInput::Key(ProgressKey::Confirm));
        assert!(matches!(stopped[..], [ProgressEffect::WriteControl(..)]));
        let paused = update(&mut state, ProgressInput::Key(ProgressKey::PauseRun));
        assert!(matches!(paused[..], [ProgressEffect::WriteControl(..)]));
    }
    // In the list of agents it is the agent that is stopped, and in the swarm the piece.
    for (tab, what) in [
        (Tab::Agents, "stop agent @plover force?"),
        (Tab::Team, "stop piece force?"),
    ] {
        press(&mut state, SwarmKey::Show(tab));
        update(&mut state, ProgressInput::Key(ProgressKey::StopAgent));
        let asks = state.confirmation_text().unwrap();
        assert!(asks.starts_with(what), "{asks}");
        update(&mut state, ProgressInput::Key(ProgressKey::CloseView));
    }
}

#[test]
fn escape_closes_the_page_and_then_the_view() {
    let told = shutdown();
    let mut state = opened(&told, "coordinator #7");
    press(&mut state, SwarmKey::Scroll(3));
    assert_eq!(state.swarm.page, None, "there is no page to scroll");
    press(&mut state, SwarmKey::Open);
    press(&mut state, SwarmKey::Scroll(3));
    assert_eq!(state.swarm.page, Some(3));
    focus(&mut state, "hang");
    assert_eq!(state.swarm.page, Some(0), "another page starts at its top");
    update(&mut state, ProgressInput::Key(ProgressKey::CloseView));
    assert_eq!((state.swarm.page, state.closed), (None, false));
    update(&mut state, ProgressInput::Key(ProgressKey::CloseView));
    assert!(state.closed);
}

#[test]
fn a_reopened_view_shows_the_newest_round() {
    let told = shutdown();
    let mut state = on_map(&told, "finished");
    focus(&mut state, "hang");
    press(&mut state, SwarmKey::Fold);
    press(&mut state, SwarmKey::Open);
    press(&mut state, SwarmKey::Back);
    focus(&mut state, "wait");
    update(&mut state, ProgressInput::Reopen { connected: true });
    assert_eq!(state.swarm.focus, piece("wait"));
    assert!(state.swarm.page.is_none() && !state.swarm.looks_back());
    assert!(state.swarm.folds(state.swarm.board().unwrap()).is_empty());

    // One that was opened anew finds the piece by the agent the person left from.
    let agent = state.selection.clone();
    let mut fresh = on_map(&told, "finished");
    fresh.restore_selection(agent);
    assert_eq!(fresh.swarm.focus, piece("wait"));
}

/// A swarm that ended without an answer, and one after it.
pub fn two_swarms() -> Story {
    let mut told = Teller::open("two", charter("First.", &["It is known."], 2));
    let one = |id: &str| {
        json!([{"piece": id, "worker": "@heron", "title": "Look", "from": "goal", "needs": [],
            "why": "Because.", "brief": "Look.", "done_when": "It is seen."}])
    };
    told.end(
        1.0,
        "coordinator #1",
        1_000,
        plans("Look.", json!([]), one("a")),
    );
    told.end(2.0, "@heron a", 1_000, found("Seen."));
    told.end(
        3.0,
        "coordinator #2",
        1_000,
        story::done(json!({"plan": "Done.", "questions": [],
        "pieces": [], "done": true, "answer": "Seen."})),
    );
    told.open_next(4.0, charter("Second.", &["It is known."], 2));
    told.end(
        5.0,
        "coordinator #1",
        1_000,
        plans("Look again.", json!([]), one("a")),
    );
    told.end(
        6.0,
        "@heron a",
        1_000,
        AgentOutcome::Failed {
            reason: "It broke.".into(),
        },
    );
    told.stop()
}

#[test]
fn a_second_swarm_takes_the_place_of_the_first() {
    let told = two_swarms();
    // Labels repeat in the second swarm, so its moments are found by their time.
    let second = told
        .moments
        .iter()
        .filter(|m| m.at_ms >= story::START_MS + 300_000);
    let second: Vec<_> = second.collect();
    let first = "coordinator #2";
    let grow = |state: &mut ProgressState| {
        let from = told.moment(first);
        let to = second[1];
        let records = told.journal[from.journal..to.journal].to_vec();
        update(state, ProgressInput::Journal(records));
        board(state, &told.board[from.board..to.board]);
    };
    let mut state = on_map(&told, first);
    assert_eq!(state.swarm.board().unwrap().number, 1);
    press(&mut state, SwarmKey::Focus(Focus::Coordinator));
    press(&mut state, SwarmKey::Fold);
    grow(&mut state);
    assert_eq!(state.swarm.board().unwrap().number, 2);
    assert_eq!(state.swarm.focus, piece("a"));
    let folds = state.swarm.folds(state.swarm.board().unwrap());
    assert!(folds.is_empty(), "a fold belongs to its own swarm");
    // Back past its start is the end of the first swarm, and forward again.
    press(&mut state, SwarmKey::Start);
    press(&mut state, SwarmKey::Back);
    assert_eq!(state.swarm.board().unwrap().number, 1);
    assert!(state.swarm.board().unwrap().ended.is_some());
    assert_eq!(state.swarm.round(), (2, 2));
    press(&mut state, SwarmKey::Forward);
    let at = (state.swarm.board().unwrap().number, state.swarm.round());
    assert_eq!(at, (2, (0, 1)));

    // A person who reads a page of the first swarm is not taken away from it.
    let mut state = on_map(&told, first);
    focus(&mut state, "a");
    press(&mut state, SwarmKey::Open);
    grow(&mut state);
    assert_eq!(state.swarm.board().unwrap().number, 1);
    assert_eq!((state.swarm.page, state.swarm.swarms()), (Some(0), 2));
    press(&mut state, SwarmKey::Newest);
    assert_eq!(state.swarm.board().unwrap().number, 2);
}

#[test]
fn someone_who_writes_to_an_agent_is_not_interrupted() {
    let told = shutdown();
    let (lines, records, _) = told.at("coordinator #1");
    let mut state = ProgressState::new(RunProgress::from_records(&told.manifest, records));
    update(&mut state, ProgressInput::Connected(true));
    let mut agents = state.progress.agents.iter();
    let working = agents.find(|agent| agent.label == "@heron hang").unwrap();
    let session_id = working.session_id.clone().unwrap();
    state.selection = NodeKey::Agent(working.key.clone());
    works(&mut state, session_id);
    update(&mut state, ProgressInput::Key(ProgressKey::Steer));
    assert!(state.steer_input.is_some(), "{:?}", state.footer);
    board(&mut state, lines);
    assert_eq!(state.swarm.tab(), Some(Tab::Agents));
    assert!(state.steer_input.is_some());
}

#[test]
fn a_board_that_cannot_be_read_leaves_what_is_known() {
    let told = shutdown();
    let mut state = opened(&told, "coordinator #3");
    let before = state.revision;
    let problem = || ProgressInput::Board(Err("a line is not a board line".into()));
    update(&mut state, problem());
    update(&mut state, problem());
    assert_eq!(state.revision, before + 1, "the same trouble is told once");
    assert_eq!(state.swarm.board().unwrap().pieces.len(), 5);
    assert_eq!(
        state.swarm.problem.as_deref(),
        Some("a line is not a board line")
    );
    follow(&mut state, &told, "coordinator #3", "coordinator #5");
    assert_eq!(state.swarm.problem, None);

    // Before the first line there is no map, and the list of agents says why.
    let (_, records, _) = told.at("coordinator #3");
    let mut state = ProgressState::new(RunProgress::from_records(&told.manifest, records));
    update(&mut state, problem());
    assert_eq!(state.swarm.tab(), None);
    assert_eq!(state.swarm.no_map(), Some("a line is not a board line"));
}

#[test]
fn a_resumed_run_goes_on_where_it_stopped() {
    let mut told = Teller::open("resumed", charter("Find it.", &["It is known."], 2));
    told.end(
        1.0,
        "coordinator #1",
        1_000,
        plans(
            "Look.",
            json!([]),
            json!([
        {"piece": "a", "worker": "@heron", "title": "Look", "from": "goal", "needs": [],
            "why": "Because.", "brief": "Look.", "done_when": "It is seen."}]),
        ),
    );
    told.end(
        2.0,
        "@heron a",
        500,
        AgentOutcome::Stopped {
            reason: "token budget exhausted".into(),
        },
    );
    told.breaks_off(2.0, "budget_exhausted");
    let story = told.resumes(10.0, "@heron a");
    let stopped = opened(&story, "broken off");
    let standing = |state: &ProgressState| {
        let board = state.swarm.board().unwrap();
        board.standing(
            board.piece("a").unwrap(),
            state.swarm.agents(&state.progress),
        )
    };
    assert_eq!(standing(&stopped), Standing::Stopped);
    assert_eq!(stopped.progress.run.token_budget, Some(2_000_000));
    let mut state = stopped;
    follow(&mut state, &story, "broken off", "resumed");
    assert_eq!(standing(&state), Standing::Working);
    // The journal does not say what the resume may spend.
    assert_eq!(state.progress.run.token_budget, None);
    follow(&mut state, &story, "resumed", "@heron a again");
    assert_eq!(standing(&state), Standing::Done);
}

#[test]
fn a_resume_leaves_the_earlier_rounds_as_they_were() {
    let stopped = || AgentOutcome::Stopped {
        reason: "token budget exhausted".into(),
    };
    let look = |id: &str, worker: &str| {
        json!({"piece": id, "worker": worker, "title": "Look", "from": "goal", "needs": [],
            "why": "Because.", "brief": "Look.", "done_when": "It is seen."})
    };
    let minute = |minute: i64| Some(story::START_MS + minute * 60_000);
    let two = plans(
        "Look.",
        json!([]),
        json!([look("a", "@heron"), look("b", "@plover")]),
    );

    let mut told = Teller::open("resumed", charter("Find it.", &["It is known."], 2));
    told.end(1.0, "coordinator #1", 1_000, two);
    told.end(2.0, "@heron a", 500, found("Seen."));
    let wait = plans("Wait for the other.", json!([]), json!([]));
    told.end(3.0, "coordinator #2", 1_000, wait);
    told.end(4.0, "@plover b", 500, stopped());
    told.breaks_off(4.0, "budget_exhausted");
    let story = told.resumes(10.0, "@plover b");
    let mut state = opened(&story, "@plover b again");
    press(&mut state, SwarmKey::Back);
    assert_eq!(state.swarm.round(), (1, 2));
    assert_eq!(state.swarm.moment(&state.progress), minute(2));
    // Two turns of the coordinator and both pieces.
    assert_eq!(state.swarm.turns(&state.progress).count(), 4);

    let mut told = Teller::open("resumed", charter("Find it.", &["It is known."], 2));
    told.end(1.0, "coordinator #1", 1_000, stopped());
    told.breaks_off(1.0, "budget_exhausted");
    let story = told.resumes(10.0, "coordinator #1");
    let state = opened(&story, "resumed");
    assert_eq!(state.swarm.moment(&state.progress), minute(0));
}

#[test]
fn an_earlier_round_counts_the_turns_that_had_started() {
    let told = shutdown();
    let mut state = opened(&told, "finished");
    let mut turns = vec![state.swarm.turns(&state.progress).count()];
    while state.swarm.round().0 > 0 {
        press(&mut state, SwarmKey::Back);
        turns.push(state.swarm.turns(&state.progress).count());
    }
    turns.reverse();
    // The coordinator's first turn, then what each round started. A round that added nothing
    // still started the coordinator's next turn, when a result was there.
    assert_eq!(turns, [1, 5, 6, 9, 10, 12, 15, 18, 19, 20, 22, 23, 23]);
}

#[test]
fn the_start_shows_the_coordinator_at_its_first_turn() {
    let told = shutdown();
    let mut state = opened(&told, "finished");
    press(&mut state, SwarmKey::Start);
    assert_eq!(state.swarm.focus, Focus::Coordinator);
    let agent = state.swarm.agent(&Focus::Coordinator, &state.progress);
    let agent = agent.expect("it plans, so it has begun");
    assert_eq!(agent.label, "coordinator #1");
    let id = agent.stored_session_id.clone();
    let effects = press(&mut state, SwarmKey::Session);
    assert_eq!(session(&effects), id.as_deref());
    let board = state.swarm.board().unwrap();
    assert_eq!(board.coordinator(None), Standing::Working);
}

#[test]
fn the_pieces_of_a_member_follow_each_other() {
    let told = shutdown();
    let mut state = opened(&told, "finished");
    focus(&mut state, "history");
    let mut way = vec![];
    for _ in 0..4 {
        press(&mut state, SwarmKey::NextPiece);
        way.push(state.swarm.focus.clone());
    }
    let kestrel = ["copies", "logger", "history", "copies"].map(piece);
    assert_eq!(way, kestrel);
    // Only what there was at the time counts.
    press(&mut state, SwarmKey::Start);
    press(&mut state, SwarmKey::Forward);
    focus(&mut state, "history");
    press(&mut state, SwarmKey::NextPiece);
    assert_eq!(state.swarm.focus, piece("history"));
    let refusal = "This member has one piece so far.";
    assert_eq!(state.footer.as_deref(), Some(refusal));
}

#[test]
fn what_was_said_last_is_a_result_or_new_work() {
    let told = shutdown();
    let said = |what: &str| {
        let state = opened(&told, what);
        match state.swarm.said() {
            None => "nothing".to_owned(),
            Some(Said::Result(piece)) => format!("result of {}", piece.id),
            Some(Said::NewWork(pieces)) => {
                let ids: Vec<_> = pieces.iter().map(|piece| piece.id.as_str()).collect();
                format!("work {}", ids.join(" "))
            }
            Some(Said::End(ended)) => format!("{:?}", ended.outcome),
        }
    };
    assert_eq!(said("opened"), "nothing");
    assert_eq!(said("coordinator #1"), "work hang pool history");
    // The second round gave out nothing, so the result before it was said last.
    assert!(said("coordinator #2").starts_with("result of"));
    assert_eq!(said("coordinator #3"), "work wait times");
    assert_eq!(said("finished"), "Done");
}

/// A check can run for minutes while no agent does. A clock that stands still looks like a run that
/// hangs.
#[test]
fn the_clock_goes_on_while_only_a_check_runs() {
    let told = story::joining().goes_on(20.2);
    let first = told.moments.iter().find(|m| m.what.starts_with("check"));
    let mut state = opened(&told, &first.expect("a check runs first").what);
    assert_eq!(state.progress.run.counts.running, 0);
    let (before, now_ms) = (state.revision, state.now_ms + 1_000);
    update(&mut state, ProgressInput::Clock { now_ms });
    assert!(state.revision > before);
}

/// The steps of a replay: the round after each, and what moved.
fn replayed(state: &mut ProgressState) -> Vec<(usize, usize, usize)> {
    let mut steps = vec![];
    let mut seen = None;
    while state.swarm.replays() {
        let now_ms = state.now_ms + 1_500;
        update(state, ProgressInput::Clock { now_ms });
        if state.swarm.replays() {
            // A round in which nothing moved leaves the step before it.
            let step = state.swarm.moves().filter(|step| seen != Some(step.id));
            seen = step.map(|step| step.id).or(seen);
            let moves = step.map_or(&[][..], |step| &step.moves);
            let work = moves.iter().filter(|one| matches!(one, Move::Work(_)));
            let work = work.count();
            steps.push((state.swarm.round().0, work, moves.len() - work));
        }
    }
    steps
}

#[test]
fn a_replay_shows_every_round_and_returns() {
    let told = shutdown();
    let mut state = opened(&told, "finished");
    focus(&mut state, "wait");
    press(&mut state, SwarmKey::Replay);
    assert_eq!(state.swarm.round(), (0, 12));
    // Not before its time.
    let (before, now_ms) = (state.revision, state.now_ms + 1_499);
    update(&mut state, ProgressInput::Clock { now_ms });
    assert_eq!((state.swarm.round().0, state.revision), (0, before));

    let steps = replayed(&mut state);
    let rounds: Vec<_> = steps.iter().map(|step| step.0).collect();
    assert_eq!(rounds, (1..=12).collect::<Vec<_>>());
    let work: usize = steps.iter().map(|step| step.1).sum();
    let results: usize = steps.iter().map(|step| step.2).sum();
    assert_eq!(
        (work, results),
        (11, 11),
        "every piece goes out and comes back"
    );
    assert_eq!(state.swarm.focus, piece("wait"));
    assert!(!state.swarm.looks_back() && state.swarm.moves().is_none());
}

#[test]
fn a_replay_goes_on_while_the_run_does() {
    let told = shutdown();
    let mut state = opened(&told, "coordinator #2");
    press(&mut state, SwarmKey::Replay);
    follow(&mut state, &told, "coordinator #2", "coordinator #4");
    let rounds: Vec<_> = replayed(&mut state).iter().map(|step| step.0).collect();
    assert_eq!(rounds.last(), Some(&4), "{rounds:?}");
    assert_eq!(state.swarm.round(), (4, 4));

    // Another swarm begins while the last round of the first one is on the screen.
    let mut two = Teller::open("two", charter("One.", &["Known."], 2));
    let answer =
        json!({"plan": "Done.", "questions": [], "pieces": [], "done": true, "answer": "Yes."});
    two.end(1.0, "coordinator #1", 100, story::done(answer));
    two.open_next(2.0, charter("Two.", &["Known."], 2));
    let two = two.stop();
    for page in [false, true] {
        let mut state = opened(&two, "coordinator #1");
        if page {
            press(&mut state, SwarmKey::Open);
        }
        press(&mut state, SwarmKey::Replay);
        let now_ms = state.now_ms + 1_500;
        update(&mut state, ProgressInput::Clock { now_ms });
        assert_eq!(state.swarm.round(), (1, 1));
        let (from, to) = (two.moment("coordinator #1"), two.moment("opened #2"));
        board(&mut state, &two.board[from.board..to.board]);
        assert_eq!(state.swarm.board().unwrap().number, 1);
        replayed(&mut state);
        // A person who was reading goes on reading. Anyone else sees what is new.
        let number = if page { 1 } else { 2 };
        assert_eq!(state.swarm.board().unwrap().number, number);
        assert_eq!(state.swarm.page.is_some(), page);
        assert_eq!(state.swarm.looks_back(), page);
    }
}

#[test]
fn a_leads_out_of_a_replay_to_the_one_who_is_named() {
    let mut told = beside_each_other(&[("p1", "@a"), ("p2", "@b")]);
    told.loses(2.0, "@a p1");
    told.loses(3.0, "@b p2");
    let told = told.stop();
    for card in [Focus::Goal, piece("p1"), piece("p2")] {
        for steps in 0..=1 {
            let mut state = opened(&told, "@b p2 lost");
            press(&mut state, SwarmKey::Focus(card.clone()));
            press(&mut state, SwarmKey::Replay);
            for _ in 0..steps {
                let now_ms = state.now_ms + 1_500;
                update(&mut state, ProgressInput::Clock { now_ms });
            }
            assert!(state.swarm.replays());
            let waiting = state.swarm.waiting(&state.progress);
            assert!(waiting.here.is_none(), "the replay shows the past");
            let named = waiting.next.map(|ask| ask.spot);
            update(&mut state, ProgressInput::Key(ProgressKey::NextAttention));
            assert_eq!(named, Some(Spot::Card(state.swarm.focus.clone())));
            assert!(!state.swarm.replays() && !state.swarm.looks_back());
        }
    }
}

#[test]
fn a_reopened_run_does_not_go_on_with_a_replay() {
    let told = shutdown();
    let mut state = opened(&told, "finished");
    focus(&mut state, "wait");
    press(&mut state, SwarmKey::Replay);
    update(&mut state, ProgressInput::Reopen { connected: true });
    assert!(!state.swarm.replays() && !state.swarm.looks_back());
    assert_eq!(state.swarm.focus, piece("wait"));
}

#[test]
fn only_what_happens_now_moves() {
    let told = shutdown();
    let mut state = opened(&told, "coordinator #2");
    assert!(state.swarm.moves().is_none(), "an opened run stands still");
    follow(&mut state, &told, "coordinator #2", "@heron hang");
    let first = state.swarm.moves().unwrap().clone();
    assert_eq!(first.moves, [Move::Result("hang".into())]);
    follow(&mut state, &told, "@heron hang", "@plover pool");
    follow(&mut state, &told, "@plover pool", "coordinator #3");
    let second = state.swarm.moves().unwrap();
    assert_ne!(second.id, first.id);
    let work = ["wait", "times"].map(|id| Move::Work(id.into()));
    assert_eq!(second.moves, work);
    // Someone who looks back sees an old round, which stands still.
    let id = second.id;
    press(&mut state, SwarmKey::Back);
    follow(&mut state, &told, "coordinator #3", "coordinator #4");
    assert_eq!(state.swarm.moves().map(|moves| moves.id), Some(id));
}
