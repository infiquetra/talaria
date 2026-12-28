//! The run view of a run with a swarm: its screens, and its keys as a person presses them.

use crate::swarm_story::{self as story, Story, shutdown};
use crossterm::event::{KeyCode, KeyEvent};
use hermes_contract::{events::Notification, schemas::ToolStartPayload};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Color,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};
use talaria_app::theme_file::BorderPreset;
use talaria_tui::{
    keys::{Key, KeyChord, KeyContext, KeyMap},
    theme::{
        self, ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource,
        TerminalColors, ThemeInputs, surfaces::ViewStyles,
    },
    workflow_view::{WorkflowView, key_input},
};
use talaria_workflow::{
    engine::AgentOutcome,
    progress::{
        ProgressEffect, ProgressInput, ProgressKey, ProgressState, RunProgress,
        live::update,
        swarm_view::{Focus, SwarmKey, Tab},
    },
    swarm::board::Line,
};
use unicode_width::UnicodeWidthStr;

/// A run view on a screen, with the default keys.
pub struct Seat {
    pub state: ProgressState,
    pub area: Rect,
    pub keys: KeyMap,
}

impl Seat {
    /// The run as it opens.
    pub fn first(told: &Story, what: &str, width: u16, height: u16) -> Self {
        let (lines, records, now_ms) = told.at(what);
        let progress = RunProgress::from_records(&told.manifest, records);
        Self::opened(progress, lines.to_vec(), now_ms, width, height)
    }

    /// The run on its map.
    pub fn open(told: &Story, what: &str, width: u16, height: u16) -> Self {
        let mut seat = Self::first(told, what, width, height);
        seat.press(TAB);
        assert_eq!(seat.state.swarm.tab(), Some(Tab::Map));
        seat
    }

    /// The run on its map, or on the list of agents when it has none.
    fn of(progress: RunProgress, lines: Vec<Line>, now_ms: i64, width: u16, height: u16) -> Self {
        let mut seat = Self::opened(progress, lines, now_ms, width, height);
        if seat.state.swarm.tab().is_some() {
            seat.press(TAB);
        }
        seat
    }

    pub fn opened(
        progress: RunProgress,
        lines: Vec<Line>,
        now_ms: i64,
        width: u16,
        height: u16,
    ) -> Self {
        let mut state = ProgressState::new(progress);
        let offset = lines.len() as u64;
        update(&mut state, ProgressInput::Clock { now_ms });
        update(&mut state, ProgressInput::Board(Ok((lines, offset))));
        update(&mut state, ProgressInput::Connected(true));
        Self {
            state,
            area: Rect::new(0, 0, width, height),
            keys: KeyMap::defaults(),
        }
    }

    pub fn press(&mut self, code: KeyCode) -> Vec<ProgressEffect> {
        let key = Key::from(KeyEvent::from(code));
        let Some(key) = key_input(&self.keys, key, &self.state) else {
            return Vec::new();
        };
        let key = WorkflowView::route_key(&self.state, self.area, key);
        update(&mut self.state, ProgressInput::Key(key))
    }

    pub fn keys(&mut self, codes: &[KeyCode]) {
        for code in codes {
            self.press(*code);
        }
    }

    pub fn go(&mut self, card: Focus) {
        let key = ProgressKey::Swarm(SwarmKey::Focus(card));
        update(&mut self.state, ProgressInput::Key(key));
    }

    pub fn focus(&mut self, id: &str) {
        self.go(Focus::Piece(id.into()));
        assert_eq!(self.focused(), id);
    }

    pub fn focused(&self) -> &str {
        match &self.state.swarm.focus {
            Focus::Goal => "goal",
            Focus::Coordinator => "coordinator",
            Focus::Verifier => "verifier",
            Focus::Piece(id) => id,
        }
    }

    pub fn draw(&self) -> Buffer {
        self.at(None)
    }

    fn at(&self, moved: Option<f64>) -> Buffer {
        static STYLES: LazyLock<ViewStyles> =
            LazyLock::new(|| resolved(ColorDepth::TrueColor).views);
        let (theme, keys) = (STYLES.workflow_theme(), &self.keys);
        let mut buffer = Buffer::empty(self.area);
        let area = self.area;
        WorkflowView::render_moving(area, &mut buffer, &self.state, &theme, &STYLES, keys, moved);
        buffer
    }

    pub fn text(&self) -> String {
        text(&self.draw())
    }

    /// The screen while the latest step is on its way.
    pub fn moving(&self, moved: Option<f64>) -> String {
        text(&self.at(moved))
    }

    pub fn tick(&mut self, now_ms: i64) {
        update(&mut self.state, ProgressInput::Clock { now_ms });
    }

    /// The gateway tells that the agent called `label` works.
    pub fn hears(&mut self, label: &str) {
        let mut agents = self.state.progress.agents.iter();
        let agent = agents.find(|agent| agent.label == label).unwrap();
        let session_id = agent.session_id.clone().unwrap();
        let event = Notification::ToolStart(ToolStartPayload {
            tool_id: "tool-1".into(),
            name: "read".into(),
            preview: None,
            args: None,
            args_text: None,
            context: None,
            labels: None,
        });
        update(
            &mut self.state,
            ProgressInput::Gateway { session_id, event },
        );
    }

    /// Where some words are.
    pub fn find(&self, words: &str) -> Position {
        let rows = self.text();
        let mut rows = rows.lines().enumerate();
        let (y, row) = rows.find(|(_, row)| row.contains(words)).unwrap();
        let x = row.split(words).next().unwrap().width();
        Position::new(x as u16, y as u16)
    }

    /// Whether a click did anything.
    pub fn click(&mut self, at: Position) -> bool {
        let key = WorkflowView::click(&self.state, self.area, at.x, at.y);
        let did = key.is_some();
        if let Some(key) = key {
            update(&mut self.state, ProgressInput::Key(key));
        }
        did
    }

    /// The rows of the panels, without the header and the keys.
    pub fn cells(&self) -> String {
        let rows = self.text();
        let rows: Vec<_> = rows.lines().collect();
        let start = rows.iter().position(|row| row.contains(" Swarm ─"));
        let end = rows.iter().rposition(|row| row.starts_with("│└"));
        rows[start.unwrap()..=end.unwrap()].join("\n")
    }
}

/// Go to a tab, as with a click on its name.
pub fn show(seat: &mut Seat, tab: Tab) {
    let key = ProgressKey::Swarm(SwarmKey::Show(tab));
    update(&mut seat.state, ProgressInput::Key(key));
}

fn inputs(depth: ColorDepth) -> ThemeInputs<'static> {
    ThemeInputs {
        skin: None,
        skipped: &[],
        follow_hermes_skin: false,
        polarity: (Polarity::Dark, PolaritySource::Config),
        depth: (depth, DepthSource::Config),
        motion: (Motion::Full, MotionSource::Default),
        terminal: TerminalColors::default(),
    }
}

/// The look without a theme file, which leaves the background to the terminal.
pub fn resolved(depth: ColorDepth) -> theme::Theme {
    theme::resolve(&inputs(depth))
}

/// The look of one of Talaria's own themes.
pub fn themed(name: &str, depth: ColorDepth) -> theme::Theme {
    let file = talaria_app::theme_file::builtin(name).unwrap();
    theme::resolve_with_theme_file(&inputs(depth), Some(&file)).theme
}

/// A theme file that asks for borders of plain characters.
pub fn ascii() -> theme::Theme {
    let mut file = crate::view_colours_support::full_file();
    file.chrome.border = BorderPreset::Ascii;
    crate::view_colours_support::resolve(Some(&file)).theme
}

pub fn text(buffer: &Buffer) -> String {
    let area = buffer.area;
    let mut text = String::new();
    for y in area.top()..area.bottom() {
        let mut x = area.left();
        while x < area.right() {
            let symbol = buffer[(x, y)].symbol();
            text.push_str(symbol);
            // A wide character covers the cell after it.
            x += symbol.width().max(1) as u16;
        }
        text.truncate(text.trim_end_matches(' ').len());
        text.push('\n');
    }
    text
}

use KeyCode::{Char, Down, End, Enter, Esc, Home, Left, PageDown, PageUp, Right, Up};
pub const TAB: KeyCode = KeyCode::Tab;

#[test]
fn the_screens_look_like_this() {
    let told = shutdown();
    // Three pieces need the same trace, and one of them needs a person.
    let mut wide = Seat::open(&told, "@dunlin timer lost", 120, 40);
    wide.press(Char('a'));
    let map = include_str!("../snapshots/swarm/map-120x40.txt");
    pretty_eq(&wide.text(), map);
    wide.focus("wait");
    wide.press(Enter);
    let page = include_str!("../snapshots/swarm/page-120x40.txt");
    pretty_eq(&wide.text(), page);

    // Three lines converge on the last piece.
    let mut standard = Seat::open(&told, "finished", 120, 40);
    standard.focus("proof");
    let joined = include_str!("../snapshots/swarm/converging-120x40.txt");
    pretty_eq(&standard.text(), joined);

    let small = Seat::open(&told, "coordinator #4", 80, 24);
    let map = include_str!("../snapshots/swarm/map-80x24.txt");
    pretty_eq(&small.text(), map);
    let mut small = Seat::open(&told, "@dunlin timer lost", 80, 24);
    small.keys(&[Char('a'), Enter]);
    let page = include_str!("../snapshots/swarm/page-80x24.txt");
    pretty_eq(&small.text(), page);

    let least = Seat::open(&told, "coordinator #4", 60, 20);
    let map = include_str!("../snapshots/swarm/map-60x20.txt");
    pretty_eq(&least.text(), map);
    let mut least = Seat::open(&told, "finished", 60, 20);
    least.press(Enter);
    let page = include_str!("../snapshots/swarm/page-60x20.txt");
    pretty_eq(&least.text(), page);
}

/// The page of a piece accuses its worker only of what somebody saw.
#[test]
fn a_page_says_why_the_work_is_not_joined() {
    let told = shutdown();
    let page = |more: Value| {
        let (lines, records, now_ms) = told.at("finished");
        let mut lines = lines.to_vec();
        let mut line = json!({"v": 1, "n": lines.len() + 1, "swarm": 1, "after": null,
            "by": "@heron", "type": "result", "piece": "wait", "outcome": "completed",
            "summary": "Changed.", "not_done": []});
        line.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        lines.push(serde_json::from_value(line).unwrap());
        let progress = RunProgress::from_records(&told.manifest, records);
        let mut seat = Seat::of(progress, lines, now_ms, 120, 60);
        seat.focus("wait");
        seat.press(Enter);
        seat.text()
    };
    let seen = page(json!({
        "outside": ["src/b"], "work": "0f1e2d",
        "not_landed": "it changed files that it may not change",
    }));
    for part in ["Not joined", "that it may not change", "src/b", "0f1e2d"] {
        assert!(seen.contains(part), "{part}\n{seen}");
    }
    let joined = page(json!({"landed": "c0ffee", "taken": ["src/test"]}));
    assert!(joined.contains("as commit c0ffee"), "{joined}");
    assert!(!joined.contains("Not joined"), "{joined}");
    let needed = "Its work also needed these: `src/test`";
    assert!(!joined.contains(needed), "{joined}");
}

/// Like `assert_eq!`, and prints both screens as they look.
pub fn pretty_eq(actual: &str, expected: &str) {
    assert!(
        actual == expected,
        "is\n{actual}\nand should be\n{expected}"
    );
}

/// The line above the keys.
pub fn notice(seat: &Seat) -> String {
    let rows = seat.text();
    let rows: Vec<_> = rows.lines().collect();
    let row = rows[rows.len() - 4].trim_matches('│');
    row.trim_end().to_owned()
}

#[test]
fn someone_who_needs_a_person_is_named_in_every_view() {
    let told = shutdown();
    let (go, there) = ("a goes there", "o opens its session");
    for (width, height) in [(120, 40), (80, 24), (60, 20)] {
        let mut seat = Seat::open(&told, "@dunlin timer lost", width, height);
        seat.focus("pool");
        let assert_named = |seat: &Seat, end: &str| {
            let line = notice(seat);
            assert!(line.starts_with("● @dunlin needs you on “Check"), "{line}");
            assert!(line.ends_with(end), "{line} at {width}");
        };
        assert_named(&seat, go);
        seat.press(Enter);
        assert_named(&seat, go);
        // An earlier round knows nothing of it, but the run goes on meanwhile.
        seat.keys(&[Char('['), Char('[')]);
        assert_named(&seat, go);
        seat.press(Esc);
        assert_named(&seat, go);
        seat.press(Char('a'));
        assert_eq!(seat.focused(), "timer");
        assert_named(&seat, there);
        assert!(seat.text().contains("● needs you"));
    }
}

#[test]
fn an_agent_beside_the_swarm_that_needs_a_person_is_named_too() {
    let mut told = one_piece();
    told.beside(2.0, "write the report");
    told.loses(3.0, "write the report");
    told.loses(4.0, "@heron p1");
    let told = told.stop();
    let mut seat = Seat::open(&told, "write the report lost", 120, 40);
    assert_eq!(notice(&seat), "● write the report needs you · a goes there");
    seat.press(Char('a'));
    assert_eq!(seat.state.swarm.tab(), Some(Tab::Agents));
    let rows = seat.text();
    assert!(rows.contains("1 attention"), "{rows}");
    assert!(rows.contains("> write the report"), "{rows}");

    let mut seat = Seat::open(&told, "@heron p1 lost", 120, 40);
    seat.go(Focus::Coordinator);
    let two = "● 2 agents need you: @heron on “Look” · a goes there";
    assert_eq!(notice(&seat), two);
    seat.press(Char('a'));
    let here = "● 2 agents need you: @heron on “Look” · o opens its session, a goes to the next";
    assert_eq!(notice(&seat), here);
    seat.press(Char('a'));
    assert_eq!(seat.state.swarm.tab(), Some(Tab::Agents));
}

#[test]
fn the_line_and_its_key_name_the_same_agent() {
    let look = ["p1", "p2", "p3"].map(|id| {
        json!({"piece": id, "worker": format!("@{id}"), "title": format!("Look at {id}"), "from": "goal",
            "needs": [], "why": "Because.", "brief": "Look.", "done_when": "It is seen."})
    });
    let charter = story::charter("Find it.", &["It is known."], 4);
    let mut told = story::Teller::open("side", charter);
    let plan = story::plans("Look.", json!([]), json!(look));
    told.end(1.0, "coordinator #1", 1_000, plan);
    for (minute, label) in [(2.0, "@p1 p1"), (3.0, "@p2 p2")] {
        let reason = "it broke".into();
        told.end(minute, label, 1_000, AgentOutcome::Failed { reason });
    }
    told.loses(4.0, "@p3 p3");
    let told = told.stop();
    for (width, height) in [(120, 40), (80, 24), (60, 20)] {
        for keys in [&[][..], &[Enter], &[Right], &[Down], &[Home], &[Char('[')]] {
            let mut seat = Seat::open(&told, "@p3 p3 lost", width, height);
            assert_eq!(seat.focused(), "p1");
            seat.keys(keys);
            if seat.focused() != "p3" {
                let line = notice(&seat);
                assert_eq!(line, "● @p3 needs you on “Look at p3” · a goes there");
                seat.press(Char('a'));
            }
            assert_eq!(seat.focused(), "p3", "after {keys:?}");
            assert!(notice(&seat).ends_with("· o opens its session"));
        }
    }
}

#[test]
fn a_long_name_leaves_room_for_what_the_line_says() {
    let names = [
        "review",
        "Read the whole diff of the branch and list each public item",
        "Review the parser and the transport layer for errors that are swallowed, and list every place",
    ];
    for name in names {
        let mut told = one_piece();
        told.beside(2.0, name);
        told.loses(3.0, name);
        told.loses(4.0, "@heron p1");
        let told = told.stop();
        for width in 60..=140 {
            let alone = notice(&Seat::open(&told, &format!("{name} lost"), width, 30));
            assert!(alone.starts_with("● "), "{alone}");
            assert!(alone.ends_with(" needs you · a goes there"), "{alone}");
            assert!(alone.contains(&name[..6]), "{alone}");
            let is_whole = usize::from(width) >= name.width() + 40;
            assert!(!is_whole || alone.contains(name), "{alone}");

            let mut two = Seat::open(&told, "@heron p1 lost", width, 30);
            two.go(Focus::Coordinator);
            let line = notice(&two);
            assert!(line.starts_with("● 2 agents need you: @heron"), "{line}");
            assert!(line.ends_with(" · a goes there"), "{line}");
            two.press(Char('a'));
            let line = notice(&two);
            assert!(line.starts_with("● 2 agents need you: @heron"), "{line}");
            assert!(line.contains(" · o ") && !line.contains('…'), "{line}");
            assert!(line.ends_with(" next"), "{line}");
        }
    }
}

/// A swarm with one piece, whose coordinator has its answer.
pub fn answered() -> story::Teller {
    let mut told = one_piece();
    told.end(2.0, "@heron p1", 1_000, story::found("Seen."));
    let answer = json!({"plan": "Done.", "questions": [], "pieces": [], "done": true, "answer": "It is known."});
    told.end(3.0, "coordinator #2", 1_000, story::done(answer));
    told
}

pub fn one_piece() -> story::Teller {
    let piece = json!([{"piece": "p1", "worker": "@heron", "title": "Look", "from": "goal",
        "needs": [], "why": "Because.", "brief": "Look.", "done_when": "It is seen."}]);
    let charter = story::charter("Find it.", &["It is known."], 2);
    let mut told = story::Teller::open("beside", charter);
    let first = story::plans("Look.", json!([]), piece);
    told.end(1.0, "coordinator #1", 1_000, first);
    told
}

pub fn budget_gone() -> AgentOutcome {
    AgentOutcome::Stopped {
        reason: "token budget exhausted".into(),
    }
}

/// A swarm whose coordinator failed until the swarm gave up.
pub fn stuck() -> story::Teller {
    let mut told = one_piece();
    told.end(2.0, "@heron p1", 1_000, story::found("Seen."));
    for turn in 2..=4 {
        let label = format!("coordinator #{turn}");
        told.end(f64::from(turn) + 1.0, &label, 1_000, AgentOutcome::Skipped);
    }
    told
}

/// The three rows of the wide header, a column each.
fn header(seat: &Seat) -> [Vec<String>; 3] {
    let rows = seat.text();
    let rows: Vec<Vec<_>> = rows
        .lines()
        .skip(1)
        .take(3)
        .map(|row| row.trim_matches('│').split('│').collect())
        .collect();
    std::array::from_fn(|column| {
        let cells = rows.iter().map(|row| row[column].trim().to_owned());
        cells.collect()
    })
}

#[test]
fn the_state_of_the_run_comes_before_the_end_of_its_swarm() {
    let end = |outcome: &str| {
        let told = answered().finish(9.0, outcome);
        let seat = Seat::open(&told, "finished", 120, 40);
        let [run, pieces, _] = header(&seat);
        let line = header_line(&Seat::open(&told, "finished", 80, 24));
        assert!(line.starts_with(&run[1]), "{line} and {}", run[1]);
        assert_eq!(run[2], "Took 9m00s");
        (run[1].clone(), pieces[2].clone())
    };
    let answer = "the swarm has its answer".to_owned();
    for (outcome, state, rest) in [
        ("completed", "✓ Finished", "nothing left to do"),
        (
            "completed_with_failures",
            "! Completed with failures",
            "nothing left to do",
        ),
        ("failed", "✗ Failed · answered", &answer),
        ("aborted", "✗ Aborted · answered", &answer),
        ("budget_exhausted", "! Budget used up · answered", &answer),
    ] {
        assert_eq!(
            end(outcome),
            (state.to_owned(), rest.to_owned()),
            "{outcome}"
        );
    }

    // The run goes on with an agent of its own.
    let mut told = answered();
    told.beside(4.0, "write the report");
    let mut seat = Seat::open(&told.stop(), "write the report", 120, 40);
    let [run, pieces, _] = header(&seat);
    assert_eq!(run[1..], ["◐ Answered · the run goes on", "Elapsed 4m00s"]);
    assert_eq!(pieces[2], answer);
    seat.state.no_live_runner = true;
    assert_eq!(header(&seat)[0][1], "— Answered · runner stopped");
}

#[test]
fn the_header_says_when_nothing_goes_on() {
    let told = shutdown();
    let mut seat = Seat::open(&told, "coordinator #5", 120, 40);
    assert_eq!(header(&seat)[0][1], "◐ Round 5");
    seat.state.run_suffix = Some("paused".into());
    assert_eq!(header(&seat)[0][1], "◌ Round 5 · paused");
    seat.state.no_live_runner = true;
    assert_eq!(header(&seat)[0][1], "— Round 5 · runner stopped");
    assert!(notice(&seat).starts_with("Runner stopped · talaria workflow resume"));
    seat.press(Char('['));
    assert_eq!(header(&seat)[0][1], "◂ Round 4 · looking back");

    let mut told = one_piece();
    told.end(2.0, "@heron p1", 1_000, budget_gone());
    told.breaks_off(2.0, "budget_exhausted");
    let seat = Seat::open(&told.stop(), "broken off", 120, 40);
    let [run, pieces, _] = header(&seat);
    assert_eq!(run[1], "! Budget used up · round 1");
    assert_eq!(pieces[2], "1 stopped");
}

#[test]
fn a_stuck_swarm_does_not_say_that_all_is_done() {
    let told = stuck().finish(6.0, "failed");
    let seat = Seat::open(&told, "finished", 120, 40);
    let [run, pieces, _] = header(&seat);
    assert_eq!(run[1], "✗ Failed · stuck in round 4");
    assert_eq!(pieces[0], "Pieces  1/1 done");
    assert_eq!(pieces[2], "the swarm ended without an answer");
    let mut told = stuck();
    told.beside(6.0, "write the report");
    let seat = Seat::open(&told.stop(), "write the report", 120, 40);
    assert_eq!(header(&seat)[0][1], "◐ Stuck · the run goes on");
}

#[test]
fn a_run_that_is_over_promises_nothing() {
    let promises = [
        "plans",
        "none yet",
        "Plans the",
        "adds them",
        "Known when it starts",
        "yet",
        "planning",
    ];
    // The coordinator is stopped after its only piece, and before its first round.
    let mut late = one_piece();
    late.end(2.0, "@heron p1", 1_000, story::found("Seen."));
    late.end(3.0, "coordinator #2", 1_000, budget_gone());
    let charter = story::charter("Find it.", &["It is known."], 2);
    let mut early = story::Teller::open("beside", charter);
    early.end(1.0, "coordinator #1", 1_000, budget_gone());
    let mut waits = story::Teller::open("beside", story::charter("Find it.", &["x"], 2));
    let piece = |id: &str, needs: Value| {
        json!({"piece": id, "worker": "@heron", "title": "Look", "from": "goal", "needs": needs,
            "why": "Because.", "brief": "Look.", "done_when": "It is seen."})
    };
    let two = json!([piece("p1", json!([])), piece("p2", json!(["p1"]))]);
    waits.end(
        1.0,
        "coordinator #1",
        1_000,
        story::plans("Look.", json!([]), two),
    );
    waits.end(2.0, "@heron p1", 1_000, budget_gone());
    let said = [
        "it stopped before the next round",
        "none, the first round never ended",
        "1 stopped · 1 never started",
    ];
    for (mut told, said) in [late, early, waits].into_iter().zip(said) {
        told.breaks_off(3.0, "budget_exhausted");
        let told = told.stop();
        for (width, height) in [(120, 40), (80, 60), (60, 20)] {
            let mut seat = Seat::open(&told, "broken off", width, height);
            if width == 120 {
                assert_eq!(header(&seat)[1][2], said);
            }
            for _ in 0..4 {
                let map = seat.text();
                seat.press(Enter);
                let page = seat.text();
                for promise in promises {
                    assert!(!map.contains(promise), "{promise}\n{map}");
                    assert!(!page.contains(promise), "{promise}\n{page}");
                }
                seat.keys(&[Right, Esc]);
            }
        }
    }
}

/// A turn whose prompt the gateway never took is why the run is over, so the view says what was in
/// the way, for a piece and for the coordinator.
#[test]
fn a_turn_that_no_agent_got_says_what_was_in_the_way() {
    let reason = "the gateway's queue is full";
    let charter = story::charter("Find it.", &["It is known."], 2);
    let mut worker = story::Teller::open("beside", charter);
    worker.holds_up("@heron p1");
    let piece = json!([{"piece": "p1", "worker": "@heron", "title": "Look", "from": "goal",
        "needs": [], "why": "Because.", "brief": "Look.", "done_when": "It is seen."}]);
    let first = story::plans("Look.", json!([]), piece);
    worker.end(1.0, "coordinator #1", 1_000, first);
    let mut coordinator = one_piece();
    coordinator.holds_up("coordinator #2");
    coordinator.end(2.0, "@heron p1", 1_000, story::found("Seen."));
    let cards = [Focus::Piece("p1".into()), Focus::Coordinator];
    let pieces = ["1 stopped", "it stopped before the next round"];
    for ((mut told, card), said) in [worker, coordinator].into_iter().zip(cards).zip(pieces) {
        told.gives_up(3.0, reason);
        told.breaks_off(3.0, "failed");
        let mut seat = Seat::open(&told.stop(), "broken off", 120, 40);
        seat.go(card);
        assert_eq!(header(&seat)[1][2], said);
        let map = seat.text();
        seat.press(Enter);
        for screen in [map, seat.text()] {
            for part in ["— stopped", "Why it stopped", reason] {
                assert!(screen.contains(part), "{part}\n{screen}");
            }
        }
    }
}

#[test]
fn a_piece_that_was_cut_short_is_not_shown_as_a_success() {
    let told = shutdown();
    let mut seat = Seat::open(&told, "finished", 120, 40);
    let [_, pieces, _] = header(&seat);
    assert_eq!(pieces[0], "Pieces  11/11 done");
    assert_eq!(pieces[2], "1 cut short · nothing left to do");
    seat.focus("test");
    let map = seat.text();
    assert!(
        map.contains("◒ cut short") && !map.contains("✓ cut short"),
        "{map}"
    );
}

#[test]
fn what_is_not_known_of_the_use_is_named() {
    let told = shutdown();
    let (lines, records, now_ms) = told.at("coordinator #3");
    // Only the first turn of the coordinator has a price, and only the second says nothing of
    // its cache.
    let mut turn = 0;
    let records = records.iter().map(|line| {
        let mut line = serde_json::to_value(line).unwrap();
        if line["t"] == "turn_settled" && line["usage"].get("session_cost").is_some() {
            turn += 1;
            let usage = line["usage"].as_object_mut().unwrap();
            if turn > 1 {
                usage.remove("session_cost");
            }
            if turn == 2 {
                usage.remove("session_cache_read_tokens");
            }
        }
        serde_json::from_value(line).unwrap()
    });
    let records: Vec<_> = records.collect();
    let progress = RunProgress::from_records(&told.manifest, &records);
    let mut seat = Seat::of(progress, lines.to_vec(), now_ms, 140, 40);
    let [_, _, usage] = header(&seat);
    assert_eq!(usage[0], "Tokens  up to 365.0k of 2.0M · partial cache");
    assert_eq!(usage[2], "$0.05 of $5.00 · 5 unpriced");
    let assert_shown = |seat: &Seat, parts: &[&str]| {
        let rows = seat.text();
        for part in parts {
            assert!(rows.contains(part), "{part}\n{rows}");
        }
    };
    seat.go(Focus::Coordinator);
    // On the card, wrapped, and on the page.
    assert_shown(
        &seat,
        &[
            "Up to 43.0k tokens  ",
            "partial cache · $0.05",
            "2 unpriced",
        ],
    );
    seat.press(Enter);
    assert_shown(
        &seat,
        &["Up to 43.0k tokens · partial cache · $0.05 · 2 unpriced"],
    );
    seat.press(Left);
    assert_eq!(seat.focused(), "goal");
    assert_shown(
        &seat,
        &[
            "up to 365.0k of 2.0M · partial cache",
            "$0.05 of $5.00 · 5 unpriced",
        ],
    );
    seat.area = Rect::new(0, 0, 80, 24);
    assert_shown(&seat, &["up to 365.0k/2.0M"]);
}

#[test]
fn use_that_nobody_reported_is_not_called_none() {
    let told = shutdown();
    let spend = |seat: &mut Seat, id: &str| {
        seat.focus(id);
        let card = seat.text();
        seat.press(Enter);
        let page = seat.text();
        seat.press(Esc);
        (card, page)
    };
    let mut seat = Seat::open(&told, "@dunlin timer lost", 140, 40);
    // One is lost, and the other still works.
    for id in ["timer", "force"] {
        let (card, page) = spend(&mut seat, id);
        for rows in [card, page] {
            assert!(rows.contains("not reported"), "{id}\n{rows}");
        }
    }
    // What was reported stays, also while the coordinator works on its next turn.
    seat.go(Focus::Coordinator);
    assert!(!seat.text().contains("not reported"), "{}", seat.text());
}

#[test]
fn the_tokens_stay_in_a_header_of_one_row() {
    let told = shutdown();
    for moment in &told.moments {
        let what = &moment.what;
        for width in 60..100 {
            let seat = Seat::open(&told, what, width, 24);
            let row = header_line(&seat);
            assert!(row.ends_with("/2.0M"), "{what} at {width}: {row}");
            assert!(!row.contains('…'), "{what} at {width}: {row}");
        }
    }
    let row = |width| header_line(&Seat::open(&told, "@dunlin timer lost", width, 24));
    let narrow = row(80);
    let counts = "· 1 needs you · 2 working";
    assert!(narrow.contains(&format!("{counts} · 1 more  ")), "{narrow}");
    assert!(row(100).contains(&format!("{counts} · 1 cut short  ")));
}

#[test]
fn a_header_counts_in_whole_numbers_and_who_needs_a_person_first() {
    // One that works, that needs a person, that failed and that was skipped, and many that wait.
    let mut told = story::Teller::open("counts", story::charter("Find it.", &["x"], 16));
    let piece = |n: usize| {
        let needs = if n > 3 { json!(["p0"]) } else { json!([]) };
        json!({"piece": format!("p{n}"), "worker": format!("@w{n}"), "title": "Look",
            "from": "goal", "needs": needs, "why": "It.", "brief": "Look.", "done_when": "It is."})
    };
    let pieces = json!((0..15).map(piece).collect::<Vec<_>>());
    told.end(
        1.0,
        "coordinator #1",
        1_000,
        story::plans("Look.", json!([]), pieces),
    );
    told.loses(2.0, "@w1 p1");
    let reason = "It broke.".into();
    told.end(3.0, "@w2 p2", 1_000, AgentOutcome::Failed { reason });
    told.end(3.0, "@w3 p3", 1_000, AgentOutcome::Skipped);
    let told = told.goes_on(4.0);
    let all = [
        "1 needs you",
        "1 working",
        "1 failed",
        "11 waiting",
        "1 skipped",
    ];
    let mut kinds = BTreeSet::new();
    for width in 36..=220 {
        let seat = Seat::open(&told, "now", width, 40);
        let is_wide = width >= 106;
        let row = if is_wide {
            header(&seat)[1][2].clone()
        } else {
            let row = header_line(&seat);
            let (_, counts) = row
                .split_once("0/15 done")
                .unwrap_or_else(|| panic!("{row}"));
            let counts = counts
                .strip_prefix(" · ")
                .unwrap_or_else(|| panic!("{row}"));
            counts.split("  ").next().unwrap().trim_end().to_owned()
        };
        let shown: Vec<_> = row.split(" · ").collect();
        let whole = shown
            .iter()
            .zip(all)
            .take_while(|(shown, all)| *shown == all);
        let whole = whole.count();
        // The rest is counted in pieces, as everything before it is.
        let pieces = |kind: &&str| kind.split(' ').next().unwrap().parse::<usize>().unwrap();
        let more = format!("{} more", all[whole..].iter().map(pieces).sum::<usize>());
        let expected = match &shown[whole..] {
            [] => whole == all.len() || (whole == 1 && !is_wide),
            [last] => whole > 0 && *last == more,
            _ => false,
        };
        assert!(expected, "{width}: {row}");
        kinds.insert((is_wide, whole));
    }
    assert!(
        kinds.contains(&(false, 5)) && kinds.contains(&(true, 5)),
        "{kinds:?}"
    );
}

/// The header of a screen that has one row for it.
fn header_line(seat: &Seat) -> String {
    let rows = seat.text();
    let row = rows.lines().nth(1).unwrap();
    row.trim_matches('│').to_owned()
}

/// The two lines of keys.
pub fn keys_shown(seat: &Seat) -> String {
    let rows = seat.text();
    let rows: Vec<_> = rows.lines().collect();
    rows[rows.len() - 3..].join("\n")
}

#[test]
fn a_key_is_offered_only_where_it_does_something() {
    let told = shutdown();
    for what in ["opened", "coordinator #9", "finished"] {
        let mut seat = Seat::open(&told, what, 120, 40);
        let board = seat.state.swarm.board().unwrap();
        for card in talaria_workflow::progress::swarm_view::pages(board) {
            seat.go(card.clone());
            let shown = keys_shown(&seat);
            seat.press(Enter);
            let on_page = keys_shown(&seat);
            let page = seat.text();
            seat.press(Down);
            let scrolls = seat.text() != page;
            assert_eq!(on_page.contains("↑↓ Scroll"), scrolls, "{card:?}\n{page}");
            seat.press(Esc);
            let folds = !seat
                .state
                .swarm
                .folds(seat.state.swarm.board().unwrap())
                .is_empty();
            seat.press(Char(' '));
            let folded = !seat
                .state
                .swarm
                .folds(seat.state.swarm.board().unwrap())
                .is_empty();
            assert_eq!(
                shown.contains("Space Fold"),
                folds != folded,
                "{card:?}\n{shown}"
            );
            if folded {
                assert!(keys_shown(&seat).contains("Space Unfold"));
                seat.press(Char(' '));
            }
            let opens = !seat.press(Char('o')).is_empty();
            assert_eq!(shown.contains("o Session"), opens, "{card:?}\n{shown}");
            assert_eq!(on_page.contains("o Session"), opens, "{card:?}\n{shown}");
            assert_eq!(page.contains("’s session"), opens, "{card:?}\n{shown}");
            // What a key that did nothing said is gone after a while.
            seat.state.footer = None;
        }
    }
    let mut seat = Seat::open(&told, "finished", 120, 40);
    seat.focus("hang");
    update(&mut seat.state, ProgressInput::Connected(false));
    assert!(
        !keys_shown(&seat).contains("o Session"),
        "no gateway, no session"
    );

    // The list of agents offers the map unless something takes the keys first.
    let mut seat = Seat::open(&told, "coordinator #9", 120, 40);
    seat.focus("logger");
    let offer = "Tab shows the swarm";
    show(&mut seat, Tab::Agents);
    assert!(seat.text().contains(offer));
    seat.hears("@kestrel logger");
    for (open, close) in [(Char('d'), Esc), (Char('s'), Esc), (Char('X'), Esc)] {
        seat.press(open);
        assert!(!seat.text().contains(offer), "{open:?}\n{}", seat.text());
        seat.press(TAB);
        assert_eq!(seat.state.swarm.tab(), Some(Tab::Agents));
        seat.press(close);
        seat.state.footer = None;
    }
    assert!(seat.text().contains(offer), "{}", seat.text());
}

/// The keys of a person who bound some of their own.
pub fn bound(mine: &[(&str, &[&str])]) -> KeyMap {
    let text = |key: &&str| (*key).to_owned();
    let mine = mine.iter();
    let mine = mine.map(|(action, keys)| ((*action).to_owned(), keys.iter().map(text).collect()));
    KeyMap::from_entries(&mine.collect()).0
}

/// Every key at the foot does what is said beside it, whatever a person bound.
#[test]
fn the_keys_at_the_foot_are_the_ones_that_are_bound() {
    let told = shutdown();
    let cases: [&[(&str, &[&str])]; 9] = [
        &[],
        &[("workflow_pause", &["r"])],
        &[("workflow_stop_run", &["r"])],
        &[("workflow_stop_run", &["o"])],
        &[
            ("workflow_pause", &["z", "p"]),
            ("workflow_open", &["[", "space"]),
        ],
        &[
            ("workflow_up", &["k"]),
            ("workflow_down", &["j"]),
            ("workflow_collapse", &["h"]),
            ("workflow_expand", &["l"]),
            ("workflow_close", &["q", "esc"]),
        ],
        &[("workflow_steer", &["tab"]), ("workflow_filter", &["i"])],
        &[
            ("workflow_view_result", &["ctrl+v"]),
            ("workflow_stop_run", &["f9"]),
        ],
        &[
            ("workflow_pause", &[]),
            ("workflow_open", &[]),
            ("workflow_details", &[]),
        ],
    ];
    let mut seen = BTreeSet::new();
    for mine in cases {
        let keys = bound(mine);
        let on = |id: &str| SwarmKey::Focus(Focus::Piece(id.into()));
        for (what, tab, way) in [
            ("@dunlin timer lost", Tab::Swarm, &[on("pool")][..]),
            ("@dunlin timer lost", Tab::Swarm, &[SwarmKey::Open]),
            (
                "@dunlin timer lost",
                Tab::Map,
                &[SwarmKey::Back, SwarmKey::Back],
            ),
            ("coordinator #9", Tab::Map, &[on("wait")]),
            (
                "finished",
                Tab::Swarm,
                &[SwarmKey::Focus(Focus::Coordinator)],
            ),
            ("finished", Tab::Swarm, &[]),
            ("finished", Tab::Map, &[SwarmKey::Open]),
            ("@dunlin timer lost", Tab::Team, &[on("logger")]),
            ("finished", Tab::Team, &[on("hang"), SwarmKey::Open]),
            ("finished", Tab::Board, &[]),
            ("finished", Tab::Board, &[on("wait")]),
        ] {
            let mut seat = Seat::first(&told, what, 160, 20);
            seat.keys = keys.clone();
            for key in [SwarmKey::Show(tab)].iter().chain(way) {
                update(
                    &mut seat.state,
                    ProgressInput::Key(ProgressKey::Swarm(key.clone())),
                );
            }
            let shown = keys_shown(&seat);
            let is_list = matches!(tab, Tab::Team | Tab::Board) && seat.state.swarm.page.is_none();
            for hint in shown
                .lines()
                .flat_map(|row| row.trim_matches('│').trim().split(" · "))
            {
                let Some((key, label)) = hint.split_once(' ') else {
                    assert!(hint.is_empty() || hint.starts_with('└'), "{hint}");
                    continue;
                };
                seen.insert(label.to_owned());
                let means = |key: &str| {
                    let key = match key {
                        "↑" => "up",
                        "↓" => "down",
                        "←" => "left",
                        "→" => "right",
                        key => key,
                    };
                    // A capital letter is typed with Shift, except in a name such as Ctrl+V.
                    let key = match key.contains('+') {
                        true => key.to_lowercase(),
                        false => key.to_owned(),
                    };
                    let key = KeyChord::parse(&key, KeyContext::WorkflowProgress).unwrap();
                    key_input(&keys, key.to_key(), &seat.state)
                };
                use ProgressKey as K;
                let does = match label {
                    "Move" | "Scroll" | "Piece" => {
                        let does: Vec<_> =
                            key.chars().filter_map(|c| means(&c.to_string())).collect();
                        let up_and_down = [K::Up, K::Down];
                        let left_and_right = [K::Left, K::Right];
                        assert_eq!(
                            does,
                            match label {
                                "Move" if !is_list => [up_and_down, left_and_right].concat(),
                                "Move" | "Scroll" => up_and_down.to_vec(),
                                _ => left_and_right.to_vec(),
                            },
                            "{mine:?}\n{shown}"
                        );
                        continue;
                    }
                    "Open" | "Pieces" => K::OpenAgent,
                    "Only this member" | "Only this piece" | "Only this kind" | "All lines" => {
                        K::CycleFilter
                    }
                    "Back a round" => K::Swarm(SwarmKey::Back),
                    "Next round" => K::Swarm(SwarmKey::Forward),
                    "Session" => K::Swarm(SwarmKey::Session),
                    "Pause" => K::PauseRun,
                    "Stop" => K::StopRun,
                    "Note" => K::Note,
                    "Stop piece" => K::StopAgent,
                    "Limits" => K::Raise,
                    "Model" => K::Model,
                    "Step" => K::Step,
                    "Result" => K::ViewResult,
                    "Hide inspector" => K::Swarm(SwarmKey::Inspector),
                    "Next piece" | "Coordinator" | "Goal" => K::Swarm(SwarmKey::NextPiece),
                    "Fold" => K::Swarm(SwarmKey::Fold),
                    "Replay" => K::Swarm(SwarmKey::Replay),
                    "Back" | "Close" => K::CloseView,
                    "Swarm" | "Map" | "Team" | "Board" => K::Swarm(SwarmKey::Tab),
                    _ => panic!("{hint}\n{shown}"),
                };
                assert_eq!(means(key), Some(does), "{hint} with {mine:?}\n{shown}");
            }
        }
    }
    assert_eq!(seen.len(), 28, "{seen:?}");
}

#[test]
fn a_key_that_is_not_bound_is_not_named() {
    let told = shutdown();
    let see = |mine: &[(&str, &[&str])], width: u16| {
        let mut seat = Seat::first(&told, "@dunlin timer lost", width, 40);
        seat.keys = bound(mine);
        seat.focus("pool");
        seat
    };
    let seat = see(
        &[("workflow_pause", &[]), ("workflow_stop_run", &["o"])],
        120,
    );
    let shown = keys_shown(&seat);
    assert!(shown.contains("│o Stop · "), "{shown}");
    for gone in ["Pause", "Session", "X "] {
        assert!(!shown.contains(gone), "{gone}\n{shown}");
    }
    // The keys in the other texts, too.
    let named = "● @dunlin needs you on “Check the retry timer”";
    for (mine, end) in [
        (&["n"][..], " · n goes there"),
        (&["ctrl+n"], " · Ctrl+N goes there"),
        (&[], ""),
    ] {
        let seat = see(&[("workflow_next_attention", mine)], 120);
        assert_eq!(notice(&seat), format!("{named}{end}"));
    }
    let mut seat = see(&[("workflow_steer", &["o"])], 120);
    seat.focus("timer");
    assert_eq!(notice(&seat), named);
    seat.press(Enter);
    assert!(!seat.text().contains("’s session"), "{}", seat.text());
    let rest = |mine: &[(&str, &[&str])]| {
        let rows = Seat {
            area: Rect::new(0, 0, 100, 20),
            ..see(mine, 100)
        }
        .text();
        let end = rows.lines().position(|row| row.starts_with("│└")).unwrap();
        let last = rows.lines().nth(end - 1).unwrap();
        let last = last.rsplit("│ │").next().unwrap();
        last.trim_matches(['│', ' ']).to_owned()
    };
    assert_eq!(rest(&[]), "… Enter shows all");
    assert_eq!(rest(&[("workflow_open", &["g"])]), "… g shows all");
    assert_eq!(
        rest(&[("workflow_open", &[]), ("workflow_details", &[])]),
        "…"
    );

    // The question before the run is stopped.
    let mut seat = see(
        &[("workflow_stop_run", &["o"]), ("workflow_close", &["q"])],
        120,
    );
    seat.press(Char('o'));
    let question = "\n│stop run? o or y confirms · q cancels ";
    assert!(seat.text().contains(question), "{}", seat.text());
    // The list of agents, and a board that cannot be read.
    let mut seat = see(&[("workflow_steer", &["tab"])], 120);
    let problem = "it is gone".to_owned();
    update(&mut seat.state, ProgressInput::Board(Err(problem)));
    seat.press(Char('a'));
    update(
        &mut seat.state,
        ProgressInput::Key(ProgressKey::Swarm(SwarmKey::Show(Tab::Agents))),
    );
    assert!(!seat.text().contains("shows the swarm"), "{}", seat.text());
}

#[test]
fn a_map_that_cannot_be_read_is_missed_for_as_long_as_it_is() {
    let told = shutdown();
    let (_, records, now_ms) = told.at("coordinator #3");
    for (width, height) in [(120, 40), (80, 24)] {
        let progress = RunProgress::from_records(&told.manifest, records);
        let mut state = ProgressState::new(progress);
        // The board is read before the clock starts.
        let problem = "board.jsonl holds a line that is not a board line";
        update(&mut state, ProgressInput::Board(Err(problem.into())));
        update(&mut state, ProgressInput::Connected(true));
        for later in [0, 250, 60_000] {
            let now_ms = now_ms + later;
            update(&mut state, ProgressInput::Clock { now_ms });
            let seat = Seat {
                state,
                area: Rect::new(0, 0, width, height),
                keys: KeyMap::defaults(),
            };
            let rows = seat.text();
            let said = "The map of the swarm is missing: board.jsonl holds a line";
            assert!(rows.contains(said), "after {later} ms\n{rows}");
            state = seat.state;
        }
    }
}

#[test]
fn a_fold_tells_that_it_hides_someone_who_needs_a_person() {
    let told = shutdown();
    let mut seat = Seat::open(&told, "@dunlin timer lost", 200, 40);
    seat.focus("copies");
    seat.press(Char(' '));
    assert!(seat.text().contains("+2 · ●1"), "{}", seat.text());
    let mut seat = Seat::open(&told, "@dunlin timer rerun", 200, 40);
    seat.focus("copies");
    seat.press(Char(' '));
    let rows = seat.text();
    assert!(rows.contains("+2 hidden") && !rows.contains("●1"), "{rows}");
}

#[test]
fn nothing_depends_on_colour() {
    let told = shutdown();
    let mut seat = Seat::open(&told, "@dunlin timer lost", 80, 24);
    seat.focus("timer");
    let styles = resolved(ColorDepth::None).views;
    let mut plain = Buffer::empty(seat.area);
    let theme = styles.workflow_theme();
    WorkflowView::render_themed(seat.area, &mut plain, &seat.state, &theme, &styles);
    assert!(
        plain
            .content
            .iter()
            .all(|cell| cell.fg == Color::Reset && cell.bg == Color::Reset)
    );
    // The same words, glyphs and borders as with colour, the focus among them.
    let rows = text(&plain);
    assert_eq!(rows, seat.text());
    assert!(rows.contains("┏━ > Check the re"), "{rows}");
    assert!(rows.contains("● needs you"), "{rows}");
}

#[test]
fn a_run_shows_its_map_as_it_grows() {
    let told = shutdown();
    let at = |what: &str| Seat::open(&told, what, 120, 40).text();
    let start = at("opened");
    for part in [
        "Start",
        "none yet, the first round adds them",
        "Plans the first round.",
        "[Start]",
    ] {
        assert!(start.contains(part), "{part}\n{start}");
    }
    assert!(!start.contains("Round 1"));
    let first = at("coordinator #1");
    for part in [
        "Pieces  0/3 done",
        "3 working",
        "Round 1",
        "round 1",
        "Start [1]",
    ] {
        assert!(first.contains(part), "{part}\n{first}");
    }
    // The second round added nothing, so it has no column, and nothing is new.
    let second = at("coordinator #2");
    assert!(second.contains("Start 1 [2]"), "{second}");
    let headings = second.lines().nth(7).unwrap();
    assert!(
        headings.contains("Round 1") && !headings.contains("Round 2"),
        "{second}"
    );
    assert!(
        !second.contains("working                round 1 "),
        "{second}"
    );
    let third = at("coordinator #3");
    assert!(
        third.contains("Round 3") && third.contains("round 3"),
        "{third}"
    );
    let end = at("finished");
    for part in [
        "✓ Finished",
        "11/11 done",
        "nothing left to do",
        "✓ answered",
        "11 [End]",
    ] {
        assert!(end.contains(part), "{part}\n{end}");
    }
}

/// Every card that the arrow keys can reach from the first.
fn reached(seat: &mut Seat) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut open = vec![seat.state.swarm.focus.clone()];
    while let Some(card) = open.pop() {
        for key in [Up, Down, Left, Right] {
            seat.go(card.clone());
            if !found.insert(format!("{key:?} {}", seat.focused())) {
                continue;
            }
            let rows = seat.text();
            assert!(
                rows.contains("━ > "),
                "the focus is not on the screen\n{rows}"
            );
            seat.press(key);
            open.push(seat.state.swarm.focus.clone());
        }
    }
    found
        .iter()
        .filter_map(|step| step.split_once(' '))
        .map(|(_, id)| id.to_owned())
        .collect()
}

#[test]
fn the_arrow_keys_reach_every_card_and_the_focus_is_always_visible() {
    let told = shutdown();
    for (width, height) in [(120, 40), (80, 24), (60, 20), (40, 16)] {
        for what in ["opened", "coordinator #3", "coordinator #7", "finished"] {
            let mut seat = Seat::open(&told, what, width, height);
            let pieces = seat.state.swarm.board().unwrap().pieces.iter();
            let mut all: BTreeSet<_> = pieces.map(|piece| piece.id.clone()).collect();
            all.extend(["goal".to_owned(), "coordinator".to_owned()]);
            assert_eq!(reached(&mut seat), all, "{what} at {width}x{height}");
        }
    }
}

#[test]
fn right_goes_to_the_nearest_piece_that_follows() {
    let told = shutdown();
    let mut seat = Seat::open(&told, "finished", 120, 40);
    seat.focus("hang");
    let mut way = vec![];
    for key in [Right, Right, Right, Right, Left] {
        seat.press(key);
        way.push(seat.focused().to_owned());
    }
    assert_eq!(way, ["wait", "copies", "timer", "proof", "force"]);
}

#[test]
fn the_page_leads_through_the_run() {
    let told = shutdown();
    let mut seat = Seat::open(&told, "coordinator #5", 80, 24);
    seat.go(Focus::Goal);
    seat.press(Enter);
    let mut titles = vec![];
    loop {
        let rows = seat.text();
        let title = rows.lines().nth(4).unwrap().trim_start_matches("│┌─ ");
        titles.push(title.split(" ─").next().unwrap().to_owned());
        seat.press(Right);
        if seat.focused() == "goal" {
            break;
        }
    }
    assert_eq!(
        titles,
        [
            "Goal",
            "Coordinator",
            "Catch the hang while it happens",
            "Check the connection pool",
            "Read what changed before the hangs began",
            "Trace what the queue is waiting for",
            "Time each step of shutdown",
            "Write a test that fails fast",
        ]
    );
    seat.press(Left);
    assert_eq!(
        seat.focused(),
        "test",
        "and back from the first to the last"
    );

    seat.focus("wait");
    let top = seat.text();
    assert!(
        top.contains("Result") && !top.contains("What happened"),
        "{top}"
    );
    seat.press(End);
    let end = seat.text();
    assert!(
        end.contains("What happened") && !end.contains("Result"),
        "{end}"
    );
    // Going past the end does not count.
    seat.keys(&[Down, Down, PageDown, Up]);
    let moved = seat.text();
    assert_ne!(moved, end);
    seat.press(Down);
    assert_eq!(seat.text(), end);
    seat.keys(&[PageUp, PageUp, PageUp]);
    assert_eq!(seat.text(), top);
    seat.keys(&[PageDown, Home]);
    assert_eq!(seat.text(), top);
    // A taller screen does not leave an empty page behind.
    seat.press(End);
    seat.area = Rect::new(0, 0, 80, 60);
    assert!(seat.text().contains("Result"));
    seat.press(Esc);
    assert!(seat.text().contains("Branch map") && !seat.state.closed);
}

#[test]
fn a_page_tells_what_the_files_hold_and_no_more() {
    let told = shutdown();
    let page = |what: &str, id: &str| {
        let mut seat = Seat::open(&told, what, 140, 60);
        seat.focus(id);
        seat.press(Enter);
        seat.text()
    };
    let wait = page("finished", "wait");
    for part in [
        "✓ done  piece wait · @heron · round 3",
        "Explain, step by step, how the queue can sleep",
        "The order of events that loses the wake-up is written down.",
        "Why it was added in round 3",
        "Added by the coordinator 10m54s into the run.",
        "From @heron, Catch the hang while it happens",
        "9 of 300 runs hung.",
        "wake-up reaches nobody.",
        "Used by @plover, Force the lost wake-up on purpose",
        "Used by @kestrel, Look for the same mistake elsewhere",
        "medium effort",
        "134.0k tokens · cost unknown",
        "23m24s  result · @heron",
        "10m54s  started  ",
        "10m54s  added · coordinator",
        "o opens @heron’s session",
    ] {
        assert!(wait.contains(part), "{part}\n{wait}");
    }
    for absent in [
        "Needs you",
        "Waits for",
        "Not done",
        "Saved branch",
        "Checks",
        "Verdict",
        "Notes",
    ] {
        assert!(!wait.contains(absent), "{absent}\n{wait}");
    }
    let proof = page("coordinator #9", "proof");
    for part in [
        "○ waiting",
        "Waits for",
        "· @dunlin, Check the retry timer",
        "Not written yet.",
        "Known when it starts.",
    ] {
        assert!(proof.contains(part), "{part}\n{proof}");
    }
    assert!(!proof.contains("’s session"), "{proof}");
    let timer = page("@dunlin timer rerun", "timer");
    assert!(timer.contains("◐ working  piece"), "{timer}");
    let test = page("finished", "test");
    assert!(
        test.contains("◒ cut short") && test.contains("result, cut short"),
        "{test}"
    );
    assert!(test.contains("Not done"), "{test}");
}

#[test]
fn keys_that_are_not_bound_to_something_else_work_on_the_map() {
    let told = shutdown();
    let mut seat = Seat::open(&told, "finished", 120, 40);
    seat.focus("wait");
    seat.press(Char(' '));
    assert!(seat.text().contains("+5 hidden"), "{}", seat.text());
    seat.press(Char(' '));
    seat.press(Char('i'));
    assert!(!seat.text().contains("Inspector"));
    seat.press(Char('i'));
    seat.press(Char('['));
    assert!(seat.text().contains("looking back"));
    seat.press(End);
    assert!(!seat.text().contains("looking back"));
    seat.press(Home);
    assert!(seat.text().contains("◂ Start · looking back"));
    seat.press(End);
    seat.focus("hang");
    let effects = seat.press(Char('o'));
    assert!(matches!(effects[..], [ProgressEffect::OpenSession { .. }]));
    show(&mut seat, Tab::Agents);
    assert!(seat.text().contains("Tab shows the swarm"));
    // The list of agents has its own keys.
    let key = Key::from(KeyEvent::from(Char('o')));
    assert_eq!(key_input(&seat.keys, key, &seat.state), None);
    seat.press(TAB);
    assert_eq!(seat.focused(), "hang");

    let mine = BTreeMap::from([("workflow_steer".to_owned(), vec!["o".to_owned()])]);
    let (keys, _) = KeyMap::from_entries(&mine);
    assert_eq!(key_input(&keys, key, &seat.state), Some(ProgressKey::Steer));
}

#[test]
fn a_question_is_answered_before_a_swarm_key_counts() {
    let told = shutdown();
    let mut seat = Seat::open(&told, "coordinator #7", 80, 24);
    seat.press(Char('X'));
    assert!(seat.text().contains("stop run?"), "{}", seat.text());
    let focus = seat.focused().to_owned();
    seat.press(Down);
    assert!(!seat.text().contains("stop run?"));
    assert_eq!(
        seat.focused(),
        focus,
        "the key that says no does nothing else"
    );
}

#[test]
fn a_click_selects_a_card_and_a_tab() {
    let told = shutdown();
    let mut seat = Seat::open(&told, "finished", 120, 40);
    let at = seat.find("Check the connec");
    assert!(seat.click(at));
    assert_eq!(seat.focused(), "pool");
    assert!(!seat.click(Position::new(2, 30)), "nothing is there");
    seat.press(Enter);
    let at = seat.find("Map");
    seat.click(at);
    assert_eq!(seat.state.swarm.page, None);
    let at = seat.find("Board");
    seat.click(at);
    assert_eq!(seat.state.swarm.tab(), Some(Tab::Board));
}

#[test]
fn a_run_without_a_swarm_is_drawn_and_steered_as_before() {
    let told = shutdown();
    let (_, records, now_ms) = told.at("coordinator #7");
    let progress = || RunProgress::from_records(&told.manifest, records);
    for (width, height) in [(120, 40), (80, 24), (60, 20)] {
        let polled = Seat::of(progress(), vec![], now_ms, width, height);
        let mut never = Seat::of(progress(), vec![], now_ms, width, height);
        never.state.swarm = Default::default();
        assert_eq!(polled.draw(), never.draw());
        let rows = polled.text();
        assert!(!rows.contains("Tab shows the swarm"), "{rows}");
        for code in [
            Char('['),
            Char(']'),
            Char('o'),
            Char('i'),
            Char(' '),
            TAB,
            PageUp,
            Home,
            End,
        ] {
            let key = Key::from(KeyEvent::from(code));
            assert_eq!(
                key_input(&polled.keys, key, &polled.state),
                None,
                "{code:?}"
            );
        }
    }
}

/// A board that no story tells: `count` pieces, each from one before it, 25 a round.
pub fn many(count: usize, title: &str) -> Vec<Line> {
    let mut lines: Vec<Value> = vec![json!({"by": "runner", "type": "opened",
        "charter": story::charter(title, &[title], 4)})];
    for n in 0..count {
        if n % 25 == 0 {
            lines.push(
                json!({"by": "coordinator", "type": "planned", "turn": n / 25 + 1,
                "plan": title, "questions": [{"id": "q", "text": title, "open": true}]}),
            );
        }
        let of = |back: usize| format!("p{}", n - back);
        let from = if n < 25 {
            "goal".to_owned()
        } else {
            of(25 - n % 7)
        };
        let needs = if n % 3 == 0 && n > 60 {
            vec![of(26), of(33)]
        } else {
            vec![]
        };
        lines.push(
            json!({"by": "coordinator", "type": "piece", "piece": format!("p{n}"),
            "worker": format!("@{title}"), "title": format!("{title} {n}"), "why": title,
            "from": from, "needs": needs, "brief": title, "done_when": title}),
        );
        if n % 2 == 0 {
            lines.push(
                json!({"by": "runner", "type": "started", "piece": format!("p{n}"),
                "worker": title, "try": 1, "call": format!("c{n}.d")}),
            );
            lines.push(
                json!({"by": title, "type": "result", "piece": format!("p{n}"),
                "outcome": "completed", "summary": title, "not_done": [title],
                "saved_branch": title}),
            );
        }
    }
    let lines = lines.into_iter().enumerate().map(|(n, mut line)| {
        line["v"] = 1.into();
        line["n"] = (n + 1).into();
        line["swarm"] = 1.into();
        line["after"] = Value::Null;
        serde_json::from_value(line).unwrap()
    });
    lines.collect()
}

pub fn seat_with(lines: Vec<Line>, width: u16, height: u16) -> Seat {
    let manifest = story::manifest("many");
    let progress = RunProgress::from_records(&manifest, &[]);
    Seat::of(progress, lines, story::START_MS, width, height)
}

/// On every tab: nobody was asked before this swarm.
#[test]
fn a_swarm_says_that_a_yes_for_the_session_started_it() {
    let origin = "started under your yes for this session";
    for is_covered in [false, true] {
        let mut manifest = story::manifest("many");
        if is_covered {
            let yes = json!({"revision": "ab", "tokens": 500_000});
            manifest.approval_policy["session_yes"] = yes;
        }
        for (width, height) in [(120, 40), (60, 20)] {
            let progress = RunProgress::from_records(&manifest, &[]);
            let lines = many(5, "Look");
            let mut seat = Seat::of(progress, lines, story::START_MS, width, height);
            for _ in 0..3 {
                assert_eq!(seat.text().contains(origin), is_covered, "{}", seat.text());
                seat.press(TAB);
            }
        }
    }
}

#[test]
fn five_hundred_pieces_can_be_walked_and_folded() {
    let mut seat = seat_with(many(500, "Look"), 120, 40);
    assert!(seat.text().contains("250/500 done"), "{}", seat.text());
    seat.press(Left);
    seat.press(Right);
    for _ in 0..40 {
        seat.press(Right);
        seat.press(Down);
        assert!(seat.text().contains("━ > "), "{}", seat.text());
    }
    // The strip shows the rounds around the one on the screen.
    assert!(seat.text().contains("[20] ▸"), "{}", seat.text());
    seat.go(Focus::Coordinator);
    seat.press(Char(' '));
    assert!(seat.text().contains("+500 hidden"), "{}", seat.text());
    seat.press(Enter);
    seat.press(End);
    assert!(seat.text().contains("of "), "{}", seat.text());
}

#[test]
fn text_from_agents_cannot_leave_its_place() {
    let odd = [
        "\u{1b}[31mred\u{7} \u{1b}]0;title\u{7}\u{9b}2J",
        "two\nlines\r\tand a tab",
        "\u{202e}desrever\u{202c} \u{2066}x\u{2069} שלום עולם مرحبا",
        "漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字",
        "e\u{301}\u{301}\u{301}👩‍👩‍👧‍👦👩‍👩‍👧‍👦👩‍👩‍👧‍👦",
        "┌─┐│└─┘ ━━ ✓ done",
        &"long".repeat(75),
        ".",
    ];
    for title in odd {
        for (width, height) in [
            (120, 40),
            (80, 24),
            (60, 20),
            (78, 13),
            (40, 10),
            (20, 9),
            (3, 3),
            (1, 1),
        ] {
            let mut seat = seat_with(many(30, title), width, height);
            for keys in [
                &[][..],
                &[Right, Right],
                &[Enter],
                &[End],
                &[Esc, Char(' ')],
                &[Char('[')],
            ] {
                seat.keys(keys);
                let buffer = seat.draw();
                for cell in &buffer.content {
                    let harmless = |c: char| {
                        !c.is_control()
                            && !('\u{202a}'..='\u{202e}').contains(&c)
                            && !('\u{2066}'..='\u{2069}').contains(&c)
                    };
                    assert!(
                        cell.symbol().chars().all(harmless),
                        "{title:?} {:?}",
                        cell.symbol()
                    );
                }
                if height < 20 {
                    continue;
                }
                // Nothing pushes the frame out of its place.
                for y in 1..height - 1 {
                    let ends = (buffer[(0, y)].symbol(), buffer[(width - 1, y)].symbol());
                    assert_eq!(ends, ("│", "│"), "{title:?}\n{}", text(&buffer));
                }
            }
        }
    }
}

#[test]
fn every_size_has_a_screen() {
    let told = shutdown();
    for what in ["opened", "@dunlin timer lost", "finished"] {
        for width in [0, 1, 2, 5, 19, 24, 40, 59, 77, 79, 80, 105, 121] {
            for height in (0..24).chain([30, 45]) {
                let mut seat = Seat::open(&told, what, width, height);
                for keys in [&[][..], &[Right], &[Enter], &[End, Esc], &[TAB]] {
                    seat.keys(keys);
                    seat.draw();
                }
            }
        }
    }
}
