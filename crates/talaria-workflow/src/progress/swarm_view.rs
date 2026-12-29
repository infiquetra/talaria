//! What a person is looking at in the swarms of a run: which swarm and round, the piece in focus,
//! the folds and the open page.
//!
//! Everything is kept by name, so it stays where it is while pieces arrive.

mod lines;
mod steps;
mod team;

pub use lines::{Entry, Kind, Listed, Only, member_of, piece_of};
pub use steps::{Move, Moves, Said};
pub use team::{Row, Team};

use super::{
    AgentNode, AgentState, RunProgress,
    live::{NodeKey, ProgressEffect, ProgressKey, ProgressState},
    swarm::{Board, Boards, Ended, Piece, Standing, at_round},
};
use crate::swarm::{
    SwarmTurn,
    board::{Line, Post},
    state::VERIFIER,
};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};
use talaria_core::{
    comb,
    round_map::{self, Item, Place},
};

/// What a card of the map stands for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Focus {
    Goal,
    #[default]
    Coordinator,
    Verifier,
    /// A piece, by its id on the board.
    Piece(String),
}

/// Where an agent is shown: on a card, or in the list of agents when it has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spot {
    Card(Focus),
    /// The key of the agent.
    Agent(String),
}

/// Someone who waits for a person.
pub struct Ask<'a> {
    pub agent: &'a AgentNode,
    pub spot: Spot,
}

/// Those who wait for a person, seen from the card in focus.
pub struct Waiting<'a> {
    pub count: usize,
    /// The one in focus, if it is one of them.
    pub here: Option<Ask<'a>>,
    /// The one the key leads to.
    pub next: Option<Ask<'a>>,
}

/// The ways to look at a run with a swarm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    /// The coordinator in the middle of its members.
    Swarm,
    /// The branch map of the pieces.
    Map,
    /// The members one below the other, with what each used.
    Team,
    /// Every line of the board.
    Board,
    /// The list that every run has.
    Agents,
}

impl Tab {
    pub fn name(self) -> &'static str {
        match self {
            Self::Swarm => "Swarm",
            Self::Map => "Map",
            Self::Team => "Team",
            Self::Board => "Board",
            Self::Agents => "Agents",
        }
    }
}

/// A key of the swarm's own screens. The ones that depend on where cards and lines are drawn
/// arrive as [`SwarmKey::Focus`] or [`SwarmKey::Scroll`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SwarmKey {
    /// Go to the next tab.
    Tab,
    Show(Tab),
    Focus(Focus),
    /// Go to the next piece of the member in focus, or from the coordinator to the goal and back.
    NextPiece,
    /// Show the rounds one after another, or stop that.
    Replay,
    /// Show or hide what follows from the piece in focus.
    Fold,
    /// Open the page of the card in focus.
    Open,
    /// The first line of the page to show.
    Scroll(usize),
    PageUp,
    PageDown,
    Home,
    End,
    /// Select a line of the board by its number.
    Line(u64),
    /// One round back.
    Back,
    Forward,
    /// The time before the first round.
    Start,
    /// The pieces that were added last, and every round that follows.
    Newest,
    Inspector,
    Session,
}

pub struct SwarmView {
    lines: Vec<Line>,
    now: Boards,
    /// The swarm and the round looked back at, with the board as it was then.
    past: Option<Past>,
    /// Where in the file the next lines begin.
    pub offset: u64,
    /// Why the board can no longer be read.
    pub problem: Option<String>,
    /// `None` until a swarm opens.
    tab: Option<Tab>,
    /// What was selected in the list of agents when a person went there.
    left_at: Option<NodeKey>,
    pub focus: Focus,
    /// A person moved it since the view opened.
    is_chosen: bool,
    /// The folded cards of each swarm.
    folded: HashSet<(u32, Focus)>,
    /// The first line shown of the open page.
    pub page: Option<usize>,
    /// The member whose pieces the team shows.
    opened: Option<String>,
    /// The selected line of the board by its number, or `None` for whichever is the newest.
    line: Option<u64>,
    /// Which lines of the board are shown, or `None` for all.
    only: Option<Only>,
    pub inspector: bool,
    pub wrapped: Wrapped,
    pub drawn: Drawn,
    replay: Option<steps::Replay>,
    moves: Option<Moves>,
    /// How many steps moved something.
    steps: u64,
}

/// Long texts as they were last wrapped. A page is laid out for every frame and every key, and
/// the plans of a long run or a long brief would otherwise be wrapped each time.
#[derive(Default)]
pub struct Wrapped(Mutex<Kept>);

#[derive(Default)]
struct Kept {
    /// The rows of each text at the width it was last asked for.
    rows: HashMap<String, (u16, Arc<[String]>)>,
    bytes: usize,
}

impl Wrapped {
    /// Shorter texts are wrapped faster than they are found.
    const LEAST: usize = 256;
    /// How much text is kept before all of it is dropped: several times what one page holds.
    const MOST: usize = 4 << 20;

    pub fn rows(
        &self,
        text: &str,
        width: u16,
        wrap: impl FnOnce(&str, u16) -> Vec<String>,
    ) -> Arc<[String]> {
        if text.len() < Self::LEAST {
            return wrap(text, width).into();
        }
        let mut kept = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if let Some((at, rows)) = kept.rows.get(text)
            && *at == width
        {
            return rows.clone();
        }
        let rows: Arc<[String]> = wrap(text, width).into();
        if kept.bytes > Self::MOST {
            *kept = Kept::default();
        }
        let before = kept.rows.insert(text.to_owned(), (width, rows.clone()));
        if before.is_none() {
            kept.bytes += text.len();
        }
        rows
    }
}

/// Where the comb was drawn last. The next frame draws it there, and a click finds it there.
#[derive(Default)]
pub struct Drawn(Mutex<Option<comb::View>>);

impl Drawn {
    pub fn last(&self) -> Option<comb::View> {
        *self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn keep(&self, view: comb::View) {
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = Some(view);
    }
}

struct Past {
    number: u32,
    round: usize,
    /// How many of the lines there were.
    lines: usize,
    board: Boards,
}

impl Past {
    fn of(lines: &[Line], number: u32, round: usize) -> Self {
        let lines = at_round(lines, number, round);
        Self {
            number,
            round,
            lines: lines.len(),
            board: Boards::read(lines),
        }
    }
}

impl Default for SwarmView {
    fn default() -> Self {
        Self {
            lines: Vec::new(),
            now: Boards::default(),
            past: None,
            offset: 0,
            problem: None,
            tab: None,
            left_at: None,
            focus: Focus::default(),
            is_chosen: false,
            folded: HashSet::new(),
            page: None,
            opened: None,
            line: None,
            only: None,
            inspector: true,
            wrapped: Wrapped::default(),
            drawn: Drawn::default(),
            replay: None,
            moves: None,
            steps: 0,
        }
    }
}

impl SwarmView {
    /// Which tab a run with a swarm shows. `None` is a run without one.
    pub fn tab(&self) -> Option<Tab> {
        self.tab
    }

    /// The tabs of a run with a swarm, in their order. The list of agents is one of them while it
    /// has something that the others do not.
    pub fn tabs(&self, progress: &RunProgress) -> Vec<Tab> {
        let mut tabs = vec![Tab::Swarm, Tab::Map, Tab::Team, Tab::Board];
        let is_missing =
            |agent: &AgentNode| agent.swarm.is_none() || !agent.subagents.rows().is_empty();
        let is_on_it = self.tab == Some(Tab::Agents);
        if is_on_it || self.problem.is_some() || progress.agents.iter().any(is_missing) {
            tabs.push(Tab::Agents);
        }
        tabs
    }

    /// Why the run has no map, when it would have one if its board could be read.
    pub fn no_map(&self) -> Option<&str> {
        self.problem.as_deref().filter(|_| self.tab.is_none())
    }

    /// The swarm on the screen, as it is or was at the round looked at.
    pub fn board(&self) -> Option<&Board> {
        match &self.past {
            Some(past) => past.board.swarm(past.number),
            None => self.now.swarms.last(),
        }
    }

    /// A piece of the latest swarm as it is now, also while looking back.
    pub fn piece_now(&self, id: &str) -> Option<&Piece> {
        self.now.swarms.last()?.piece(id)
    }

    /// The latest swarm as it is now, also while looking back.
    pub fn board_now(&self) -> Option<&Board> {
        self.now.swarms.last()
    }

    /// Whether this is an earlier moment and not the latest one.
    pub fn looks_back(&self) -> bool {
        self.past.is_some()
    }

    /// How many swarms the run has opened so far.
    pub fn swarms(&self) -> usize {
        self.now.swarms.len()
    }

    /// The round on the screen and the latest one of the same swarm. 0 is the time before the
    /// first.
    pub fn round(&self) -> (usize, usize) {
        let last = |number| self.now.swarm(number).map_or(0, |board| board.rounds.len());
        match &self.past {
            Some(past) => (past.round, last(past.number)),
            None => {
                let last = self.now.swarms.last().map_or(0, |board| board.rounds.len());
                (last, last)
            }
        }
    }

    /// Whether the latest round of the swarm on the screen is its last.
    pub fn is_closed(&self) -> bool {
        self.end().is_some()
    }

    /// How the swarm on the screen ended, also while an earlier round of it is shown.
    pub fn end(&self) -> Option<&Ended> {
        let number = self.board()?.number;
        self.now.swarm(number)?.ended.as_ref()
    }

    /// The agents to ask what a piece is doing. Looking back, the board alone knows.
    pub fn agents<'a>(&self, progress: &'a RunProgress) -> Option<&'a RunProgress> {
        self.past.is_none().then_some(progress)
    }

    /// Every line about the card in focus, oldest first.
    pub fn posts(&self) -> impl Iterator<Item = &Line> {
        let number = self.board().map(|board| board.number);
        let there = self.past.as_ref().map_or(self.lines.len(), |p| p.lines);
        self.lines[..there]
            .iter()
            .filter(move |line| Some(line.swarm) == number && about(&line.post) == self.focus)
    }

    /// The pieces of the map in the order they were handed out, each with what it came from.
    pub fn items(board: &Board) -> Vec<Item> {
        board
            .pieces
            .iter()
            .map(|piece| Item {
                round: piece.round,
                sources: std::iter::once(&piece.from)
                    .chain(&piece.needs)
                    .filter_map(|id| board.position(id))
                    .collect(),
            })
            .collect()
    }

    pub fn place(board: &Board, focus: &Focus) -> Option<Place> {
        match focus {
            Focus::Goal => Some(Place::Goal),
            Focus::Coordinator => Some(Place::Root),
            // The card of the goal says what it saw.
            Focus::Verifier => Some(Place::Goal),
            Focus::Piece(id) => board.position(id).map(Place::Item),
        }
    }

    pub fn focus_of(board: &Board, place: Place) -> Focus {
        match place {
            Place::Goal => Focus::Goal,
            Place::Root => Focus::Coordinator,
            Place::Item(piece) => board
                .pieces
                .get(piece)
                .map_or(Focus::Coordinator, |piece| Focus::Piece(piece.id.clone())),
        }
    }

    /// The folds as places on the map. A fold of a piece that is not there yet does nothing.
    pub fn folds(&self, board: &Board) -> HashSet<Place> {
        self.folded
            .iter()
            .filter(|(swarm, _)| *swarm == board.number)
            .filter_map(|(_, focus)| Self::place(board, focus))
            .collect()
    }

    /// The agent of a card: its latest turn. Looking back, the coordinator is the turn that ended
    /// that round, or the first one before any had ended.
    pub fn agent<'a>(&self, card: &Focus, progress: &'a RunProgress) -> Option<&'a AgentNode> {
        let board = self.board()?;
        match card {
            Focus::Goal => None,
            Focus::Coordinator if self.past.is_some() => match board.rounds.last() {
                Some(turn) => progress.for_call(turn.call.as_deref()?, 0),
                None => progress.first_turn(board.number),
            },
            Focus::Coordinator => board.coordinator_turn(progress),
            Focus::Verifier if self.past.is_some() => {
                progress.for_call(board.judged.last()?.call.as_deref()?, 0)
            }
            Focus::Verifier => board.verifier_turn(progress),
            Focus::Piece(id) => progress.for_call(board.piece(id)?.calls.last()?, 0),
        }
    }

    /// When the latest line on the screen was written.
    pub fn moment(&self, progress: &RunProgress) -> Option<i64> {
        let board = self.board()?;
        progress.board_time(board.number, board.after.as_deref())
    }

    /// What the run used until now, or in the turns that had ended by the moment looked at.
    pub fn spend(&self, state: &ProgressState) -> Spend {
        let mut spend = self.spend_by(&state.progress, state.progress.agents.iter());
        let live = state.scheduler.as_ref().and_then(|live| live.spend_money);
        if self.past.is_none() && live.is_some() {
            spend.money = live;
            spend.unpriced = 0;
        }
        spend
    }

    /// What a card used, all its turns together. The goal used what the swarm did.
    pub fn spend_of(&self, card: &Focus, progress: &RunProgress) -> Spend {
        let turns = self.turns(progress).filter(|agent| {
            let turn = agent.swarm.as_deref();
            match card {
                Focus::Goal => true,
                Focus::Coordinator => turn.is_none_or(SwarmTurn::coordinates),
                Focus::Verifier => turn.is_some_and(SwarmTurn::judges),
                Focus::Piece(id) => turn.and_then(|turn| turn.piece.as_ref()) == Some(id),
            }
        });
        self.spend_by(progress, turns)
    }

    /// What one turn used, as far as it was known at the moment looked at.
    pub fn spend_of_turn(&self, turn: &AgentNode, progress: &RunProgress) -> Spend {
        self.spend_by(progress, std::iter::once(turn))
    }

    /// The turns of the verifier, oldest first.
    pub fn verifier_turns<'a>(
        &self,
        progress: &'a RunProgress,
    ) -> impl Iterator<Item = &'a AgentNode> {
        let judges = |agent: &&AgentNode| agent.swarm.as_deref().is_some_and(SwarmTurn::judges);
        self.turns(progress).filter(judges)
    }

    /// The turns of a member, or of the coordinator for `None`.
    fn turns_of<'a>(
        &self,
        name: Option<&str>,
        progress: &'a RunProgress,
    ) -> impl Iterator<Item = &'a AgentNode> {
        let board = self.board();
        self.turns(progress).filter(move |agent| {
            let turn = agent.swarm.as_deref();
            if turn.is_some_and(SwarmTurn::judges) {
                return false;
            }
            let piece = turn.and_then(|turn| turn.piece.as_ref());
            let piece = piece.and_then(|id| board?.piece(id));
            piece.map(|piece| piece.worker.as_str()) == name
        })
    }

    /// How many turns a member took so far, or the coordinator for `None`.
    pub fn count_turns(&self, name: Option<&str>, progress: &RunProgress) -> usize {
        self.turns_of(name, progress).count()
    }

    /// What a member used, all its pieces together, or the coordinator for `None`.
    pub fn spend_of_member(&self, name: Option<&str>, progress: &RunProgress) -> Spend {
        self.spend_by(progress, self.turns_of(name, progress))
    }

    /// The agents of the swarm on the screen that had started by the moment looked at.
    pub fn turns<'a>(&self, progress: &'a RunProgress) -> impl Iterator<Item = &'a AgentNode> {
        let number = self.board().map(|board| board.number);
        let end = self.past.as_ref().map(|_| self.moment(progress));
        progress.agents.iter().filter(move |agent| {
            let swarm = agent.swarm.as_deref().map(|turn| turn.swarm);
            let started = Some(agent.first_started_at_ms);
            swarm.is_some() && swarm == number && end.is_none_or(|end| started <= end)
        })
    }

    fn spend_by<'a>(
        &self,
        progress: &RunProgress,
        agents: impl Iterator<Item = &'a AgentNode>,
    ) -> Spend {
        let Some(end) = self.past.as_ref().map(|_| self.moment(progress)) else {
            return Spend::of(agents);
        };
        let mut is_open = false;
        let mut spend = Spend::of(agents.filter(|agent| {
            let ended = agent.finished_at_ms.is_some() && agent.finished_at_ms <= end;
            is_open |= !ended && Some(agent.first_started_at_ms) <= end;
            ended
        }));
        spend.unreported |= is_open;
        spend
    }

    /// Take the lines that were read at `now_ms`. The first ones open the swarm, and a new one
    /// takes the place of the one before unless a person is reading there.
    pub(super) fn add(&mut self, lines: Vec<Line>, now_ms: i64) {
        let known = self.lines.len();
        let before = self.now.swarms.last();
        let was_open = before.is_some_and(|board| board.ended.is_none());
        let before = before.map(|board| (board.number, board.rounds.len()));
        for line in lines {
            if self.now.apply(&line) {
                self.lines.push(line);
            }
        }
        let Some(latest) = self.now.swarms.last() else {
            return;
        };
        match before {
            None => self.tab = Some(Tab::Swarm),
            Some(_) if self.past.is_some() => return,
            Some((number, _)) if number == latest.number => {
                // On the honeycomb both are the cell in the middle, and now that is the answer. A
                // person who went to the coordinator stays there.
                let is_answered = was_open && latest.ended.is_some();
                let is_in_the_middle = self.focus == Focus::Coordinator && !self.is_chosen;
                let is_on_the_comb = self.tab == Some(Tab::Swarm) && self.page.is_none();
                if is_answered && is_in_the_middle && is_on_the_comb {
                    self.focus = Focus::Goal;
                }
                if self.tab == Some(Tab::Board) && self.page.is_none() {
                    self.follow_line();
                }
                self.show_moves(known..self.lines.len(), number, now_ms);
                return;
            }
            Some((number, round)) if self.page.is_some() || self.replays() => {
                self.past = Some(Past::of(&self.lines, number, round));
                return;
            }
            Some(_) => {}
        }
        self.focus = first_focus(latest);
        self.is_chosen = false;
        self.start_lists();
    }

    /// Nothing is open, left out or selected in the lists.
    fn start_lists(&mut self) {
        self.opened = None;
        self.only = None;
        self.go_to_the_last_line();
    }

    /// Show the agents instead, to a person who is in the middle of something there.
    pub(super) fn stay_with_the_agents(&mut self) {
        self.tab = Some(Tab::Agents);
    }

    /// The step before or after the one on the screen: a swarm's end is followed by the next
    /// swarm's start.
    fn beside(&self, forward: bool) -> Option<(u32, usize)> {
        let number = self.board()?.number;
        let (round, last) = self.round();
        let at = self.now.swarms.iter().position(|s| s.number == number)?;
        let swarms = &self.now.swarms;
        match forward {
            true if round < last => Some((number, round + 1)),
            true => swarms.get(at + 1).map(|next| (next.number, 0)),
            false if round > 0 => Some((number, round - 1)),
            false => {
                let before = &swarms[at.checked_sub(1)?];
                Some((before.number, before.rounds.len()))
            }
        }
    }

    /// Show `round` of swarm `number`. The latest round of the latest swarm is the present.
    fn go(&mut self, number: u32, round: usize) {
        let Some(last) = self.now.swarms.last() else {
            return;
        };
        self.past = (number != last.number || round < last.rounds.len())
            .then(|| Past::of(&self.lines, number, round));
        let Some(board) = self.board() else {
            return;
        };
        let added = board.pieces.iter().find(|piece| piece.round == round);
        self.focus = if board.ended.is_some() {
            Focus::Goal
        } else {
            added.map_or(Focus::Coordinator, |piece| Focus::Piece(piece.id.clone()))
        };
        self.leave_folds();
        self.go_to_the_last_line();
    }

    /// On the board, the end of what there is or was is where a person looks.
    fn go_to_the_last_line(&mut self) {
        self.line = None;
        if self.tab == Some(Tab::Board) && self.page.is_none() {
            self.follow_line();
        }
    }

    /// Go to the latest round and to the pieces that were added last.
    fn newest(&mut self) {
        self.past = None;
        if let Some(latest) = self.now.swarms.last() {
            self.focus = first_focus(latest);
        }
        self.leave_folds();
        self.go_to_the_last_line();
    }

    /// The card that the keys mean. The team has no row for the goal, so there it is the
    /// coordinator's.
    pub fn card(&self) -> &Focus {
        let is_a_row = self.tab == Some(Tab::Team) && self.page.is_none();
        match self.focus {
            Focus::Goal if is_a_row => &Focus::Coordinator,
            _ => &self.focus,
        }
    }

    /// The tab after the one on the screen, and the first after the last.
    pub fn next_tab(&self, progress: &RunProgress) -> Option<Tab> {
        let tabs = self.tabs(progress);
        let at = tabs.iter().position(|tab| Some(*tab) == self.tab)?;
        Some(tabs[(at + 1) % tabs.len()])
    }

    /// Put in focus what a person chose.
    fn choose(&mut self, focus: Focus) {
        self.focus = focus;
        self.is_chosen = true;
    }

    /// Which card shows the one in focus: itself, or the fold that hides it.
    fn shown_as(&self) -> Option<Focus> {
        let board = self.board()?;
        let place = Self::place(board, &self.focus)?;
        let Place::Item(piece) = place else {
            return Some(self.focus.clone());
        };
        let hidden = round_map::hidden_by(&Self::items(board), &self.folds(board));
        Some(Self::focus_of(board, hidden[piece].unwrap_or(place)))
    }

    /// A piece that a fold hides on the map cannot be in focus there, so its fold is.
    fn leave_folds(&mut self) {
        if self.tab == Some(Tab::Map) {
            self.focus = self.shown_as().unwrap_or_default();
        }
    }

    /// The next piece of the member in focus, the first after the last. In the middle, the goal
    /// follows the coordinator. `None` for a member that had one piece so far.
    pub fn next_piece(&self) -> Option<Focus> {
        let id = match &self.focus {
            Focus::Goal => return Some(Focus::Coordinator),
            Focus::Coordinator => return Some(Focus::Goal),
            Focus::Verifier => return None,
            Focus::Piece(id) => id,
        };
        let board = self.board()?;
        let at = board.position(id)?;
        let (before, from) = board.pieces.split_at(at);
        let (here, after) = from.split_first()?;
        let mut others = after.iter().chain(before);
        let next = others.find(|piece| piece.worker == here.worker)?;
        Some(Focus::Piece(next.id.clone()))
    }

    /// Open every fold that hides the piece in focus.
    fn unfold(&mut self) {
        while let Some(number) = self.board().map(|board| board.number)
            && let Some(fold) = self.shown_as()
            && fold != self.focus
            && self.folded.remove(&(number, fold))
        {}
    }

    /// The fold of the card in focus, and whether it is open. `None` where nothing would fold.
    pub fn fold_here(&self) -> Option<bool> {
        let board = self.board()?;
        if self.folded.contains(&(board.number, self.focus.clone())) {
            return Some(false);
        }
        let place = Self::place(board, &self.focus)?;
        let mut folds = self.folds(board);
        folds.insert(place);
        let hidden = round_map::hidden_by(&Self::items(board), &folds);
        hidden.contains(&Some(place)).then_some(true)
    }

    /// Fold the card in focus or open it again, and tell whether that changed anything.
    fn fold(&mut self) -> bool {
        let Some((board, is_open)) = self.board().zip(self.fold_here()) else {
            return false;
        };
        let key = (board.number, self.focus.clone());
        if is_open {
            self.folded.insert(key)
        } else {
            self.folded.remove(&key)
        }
    }

    /// Start again quietly: at the latest round, with nothing folded and no page. A person who
    /// looks at an earlier swarm stays there.
    pub(super) fn reopen(&mut self) {
        self.stop_replay();
        self.moves = None;
        self.drawn = Drawn::default();
        self.folded.clear();
        self.page = None;
        self.is_chosen = false;
        let latest = self.now.swarms.last().map(|board| board.number);
        if self.past.as_ref().map(|past| past.number) == latest {
            self.past = None;
        }
        self.start_lists();
    }

    /// Who waits for an answer from a person right now, wherever the person looks: the agents of
    /// the latest swarm in the order of its pieces, and then the ones without a card.
    pub fn asks<'a>(&self, progress: &'a RunProgress) -> Vec<Ask<'a>> {
        let mut asks = Vec::new();
        if let Some(board) = self.now.swarms.last() {
            let coordinator = board.coordinator_turn(progress).into_iter();
            let coordinator = coordinator.map(|agent| (agent, Focus::Coordinator));
            let verifier = board.verifier_turn(progress).into_iter();
            let verifier = verifier.map(|agent| (agent, Focus::Verifier));
            let pieces = board.pieces.iter().filter(|piece| piece.report.is_none());
            let pieces = pieces.filter_map(|piece| {
                let agent = progress.for_call(piece.calls.last()?, 0)?;
                Some((agent, Focus::Piece(piece.id.clone())))
            });
            let cards = coordinator.chain(verifier).chain(pieces);
            // Its turn has ended when it asks for the swarm.
            let asks_itself = |card: &Focus| {
                *card == Focus::Coordinator
                    && board.coordinator(Some(progress)) == Standing::NeedsYou
            };
            let cards = cards.filter(|(agent, card)| agent.state.needs_you() || asks_itself(card));
            asks.extend(cards.map(|(agent, card)| Ask {
                agent,
                spot: Spot::Card(card),
            }));
        }
        let cards = asks.len();
        for agent in progress.agents.iter().filter(|a| a.state.needs_you()) {
            if asks[..cards].iter().all(|ask| ask.agent.key != agent.key) {
                asks.push(Ask {
                    agent,
                    spot: Spot::Agent(agent.key.clone()),
                });
            }
        }
        asks
    }

    /// The same as the person sees it from where they are. The line that names someone and the
    /// key that leads there both come from here.
    pub fn waiting<'a>(&self, progress: &'a RunProgress) -> Waiting<'a> {
        let mut asks = self.asks(progress);
        let count = asks.len();
        let focus = Spot::Card(self.card().clone());
        let here = asks.iter().position(|ask| ask.spot == focus);
        let is_present = self.past.is_none() && self.replay.is_none();
        let here = here.filter(|_| is_present).map(|at| {
            // Those after it come next, and then the ones before it.
            asks.rotate_left(at);
            asks.remove(0)
        });
        let next = asks.into_iter().next();
        Waiting { count, here, next }
    }

    /// Where the key leads: to those who wait for a person, always, and to what failed or was
    /// stopped only when nobody else waits.
    fn next_attention(&self, progress: &RunProgress) -> Option<Spot> {
        let waiting = self.waiting(progress);
        if let Some(ask) = waiting.next {
            return Some(ask.spot);
        }
        let board = self.now.swarms.last()?;
        let is_over = |standing| matches!(standing, Standing::Failed | Standing::Stopped);
        let mut order = Vec::new();
        if is_over(board.coordinator(Some(progress))) {
            order.push(Spot::Card(Focus::Coordinator));
        }
        let pieces = board.pieces.iter();
        let pieces = pieces.filter(|piece| is_over(board.standing(piece, Some(progress))));
        order.extend(pieces.map(|piece| Spot::Card(Focus::Piece(piece.id.clone()))));
        let agents = progress
            .agents
            .iter()
            .filter(|agent| agent.swarm.is_none() && ProgressState::agent_needs_attention(agent));
        order.extend(agents.map(|agent| Spot::Agent(agent.key.clone())));
        let here = Spot::Card(self.card().clone());
        let at = order.iter().position(|spot| *spot == here);
        let next = match at.filter(|_| self.past.is_none()) {
            Some(at) => (at + 1) % order.len(),
            None => 0,
        };
        let stay = waiting.here.map(|ask| ask.spot);
        order.into_iter().nth(next).or(stay)
    }
}

/// The card that a line is about. One that names no piece is the coordinator's, except for the
/// line that opened the swarm and those about the verifier.
fn about(post: &Post) -> Focus {
    match post {
        Post::Opened { .. } | Post::Raise { .. } | Post::Addition { .. } => Focus::Goal,
        Post::Verdict { .. } => Focus::Verifier,
        Post::Route {
            piece: Some(piece), ..
        }
        | Post::Outside {
            piece: Some(piece), ..
        } => Focus::Piece(piece.clone()),
        Post::Route { role, .. } | Post::Outside { role, .. }
            if role.as_deref() == Some(VERIFIER) =>
        {
            Focus::Verifier
        }
        Post::Planned { .. }
        | Post::Landed(_)
        | Post::Asked(_)
        | Post::Answered { .. }
        | Post::Withdrawn { .. }
        | Post::Note { .. }
        | Post::Read { .. }
        | Post::Share { .. }
        | Post::Closed { .. }
        | Post::Route { .. }
        | Post::Outside { .. }
        | Post::Unknown => Focus::Coordinator,
        Post::Piece { piece, .. } | Post::Started { piece, .. } | Post::Result { piece, .. } => {
            Focus::Piece(piece.clone())
        }
        Post::Stop { stop, .. } => Focus::Piece(stop.piece.clone()),
        Post::Shift { shift, .. } => Focus::Piece(shift.piece.clone()),
    }
}

/// Every card in the order the pages follow each other.
pub fn pages(board: &Board) -> Vec<Focus> {
    let verifier = board.has_verifier().then_some(Focus::Verifier);
    [Focus::Goal, Focus::Coordinator]
        .into_iter()
        .chain(verifier)
        .chain(
            board
                .pieces
                .iter()
                .map(|piece| Focus::Piece(piece.id.clone())),
        )
        .collect()
}

/// Where a person starts: at the first piece of the latest round that added one, or at the goal
/// of a swarm that ended.
fn first_focus(board: &Board) -> Focus {
    if board.ended.is_some() {
        return Focus::Goal;
    }
    let latest = board.pieces.last().map(|piece| piece.round);
    board
        .pieces
        .iter()
        .find(|piece| Some(piece.round) == latest)
        .map_or(Focus::Coordinator, |piece| Focus::Piece(piece.id.clone()))
}

/// What some agents used.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spend {
    /// Everything except cache reads, as the budget counts it.
    pub tokens: u64,
    pub tokens_unknown: bool,
    /// Turns that did not say what they read from a cache, so `tokens` may be too high.
    pub cache_unknown_turns: u32,
    /// In dollars, or `None` when nothing that was used has a price.
    pub money: Option<f64>,
    /// Agents that used something without a price.
    pub unpriced: usize,
    /// Someone started and has not said yet what it used.
    pub unreported: bool,
}

impl Spend {
    pub fn of<'a>(agents: impl IntoIterator<Item = &'a AgentNode>) -> Self {
        let mut spend = Self::default();
        for agent in agents {
            spend.tokens = spend.tokens.saturating_add(agent.tokens);
            spend.tokens_unknown |= agent.tokens_unknown;
            let unknown = agent.cache_unknown_turns;
            spend.cache_unknown_turns = spend.cache_unknown_turns.saturating_add(unknown);
            let started = agent.state != AgentState::Queued || agent.is_admitted();
            spend.unreported |= started && agent.tokens == 0 && agent.settlements.is_empty();
            if let Some(money) = agent.money {
                *spend.money.get_or_insert(0.0) += money;
            } else if agent.tokens > 0 {
                spend.unpriced += 1;
            }
        }
        spend
    }
}

impl RunProgress {
    /// When a board line of swarm `number` was written: at the end of the call it followed, or
    /// for the lines that opened the swarm, when the coordinator began.
    pub fn board_time(&self, number: u32, after: Option<&str>) -> Option<i64> {
        if let Some(call) = after {
            return self.for_call(call, 0)?.finished_at_ms;
        }
        let first = self.first_turn(number);
        first
            .map(|agent| agent.first_started_at_ms)
            .filter(|at| *at > 0)
    }

    /// The coordinator's first turn, which opened swarm `number`.
    fn first_turn(&self, number: u32) -> Option<&AgentNode> {
        self.agents.iter().find(|agent| {
            let turn = agent.swarm.as_deref();
            turn.is_some_and(|turn| turn.swarm == number && turn.session == 1)
        })
    }
}

/// Ask whether the piece in focus has to end.
fn ask_to_stop(s: &mut ProgressState) {
    let (Focus::Piece(id), Some(board)) = (s.swarm.card().clone(), s.swarm.board_now()) else {
        return;
    };
    match crate::runner::stops::why_not(board, &id) {
        Err(why) => s.refuse(why),
        Ok(()) => {
            let prompt =
                format!("stop piece {id}? its work is kept · x or y confirms · esc cancels");
            s.confirm_stop(id, prompt);
        }
    }
}

/// Handle a key while the swarm, its map or a page is on the screen, or return `None` for one
/// that means the same everywhere.
pub(super) fn key_input(s: &mut ProgressState, key: &ProgressKey) -> Option<Vec<ProgressEffect>> {
    // Who waits for a person is named during a replay too, and the key leads to the one named.
    let attention = (*key == ProgressKey::NextAttention)
        .then(|| s.swarm.next_attention(&s.progress))
        .flatten();
    if s.swarm.stop_replay() {
        s.revision += 1;
        if *key != ProgressKey::NextAttention {
            return Some(vec![]);
        }
    }
    let tab = s.swarm.tab;
    if s.swarm.page.is_none()
        && let Some(is_done) = list_key(s, key)
    {
        if is_done {
            focused(s);
        }
        return Some(vec![]);
    }
    let key = match key {
        ProgressKey::Swarm(key) => key,
        ProgressKey::CloseView if s.swarm.page.is_some() => {
            s.swarm.page = None;
            if tab == Some(Tab::Board) {
                // The page may have led on to another card.
                s.swarm.find_line();
            }
            s.revision += 1;
            return Some(vec![]);
        }
        ProgressKey::NextAttention => {
            match attention {
                Some(Spot::Card(focus)) => {
                    // What waits, waits in the present.
                    s.swarm.past = None;
                    s.swarm.choose(focus);
                    // It may be in a fold.
                    s.swarm.unfold();
                    s.swarm.page = s.swarm.page.map(|_| 0);
                    if tab == Some(Tab::Board) && s.swarm.page.is_none() {
                        s.swarm.find_line();
                    }
                    focused(s);
                }
                Some(Spot::Agent(key)) => {
                    show_agents(s);
                    s.show_agent(key);
                }
                None => s.refuse("no agents need attention"),
            }
            return Some(vec![]);
        }
        ProgressKey::StopAgent if matches!(s.swarm.card(), Focus::Piece(_)) => {
            ask_to_stop(s);
            return Some(vec![]);
        }
        ProgressKey::Steer | ProgressKey::StopAgent => {
            let Some(agent) = agent_in_focus(s) else {
                s.refuse(match s.swarm.card() {
                    Focus::Goal => "The goal has no agent. Select a piece or the coordinator.",
                    _ => "This piece has not started, so no agent works on it yet.",
                });
                return Some(vec![]);
            };
            let state = s.progress.agent(&agent).map(|agent| agent.state);
            s.select_node(NodeKey::Agent(agent));
            if state.is_some_and(AgentState::terminal) {
                s.refuse("Its turn is over, so it cannot be steered or stopped.");
                return Some(vec![]);
            }
            return None;
        }
        ProgressKey::RestartAgent => {
            s.refuse("A turn of a swarm cannot be restarted.");
            return Some(vec![]);
        }
        ProgressKey::CycleFilter => {
            s.refuse("The filter works on the Board.");
            return Some(vec![]);
        }
        ProgressKey::PauseRun
        | ProgressKey::StopRun
        | ProgressKey::ViewResult
        | ProgressKey::CloseView => return None,
        _ => return Some(vec![]),
    };
    if *key == SwarmKey::Session {
        return Some(open_session(s));
    }
    if matches!(key, SwarmKey::Tab | SwarmKey::Show(_)) {
        show_tab(s, key);
        return Some(vec![]);
    }
    if *key == SwarmKey::Replay {
        if s.swarm.start_replay(s.now_ms) {
            s.revision += 1;
        } else {
            s.refuse("There is no round to replay yet.");
        }
        return Some(vec![]);
    }
    let view = &mut s.swarm;
    match key {
        SwarmKey::Focus(focus) => {
            view.choose(focus.clone());
            view.page = view.page.map(|_| 0);
            // The pages follow each other whatever the map folds away.
            if view.page.is_some() {
                view.unfold();
            } else if tab == Some(Tab::Board) {
                view.find_line();
            } else {
                view.leave_folds();
            }
        }
        SwarmKey::NextPiece => {
            let Some(next) = view.next_piece() else {
                s.refuse("This member has one piece so far.");
                return Some(vec![]);
            };
            view.choose(next);
            view.page = view.page.map(|_| 0);
        }
        SwarmKey::Fold => {
            if !view.fold() {
                s.refuse("Nothing to fold here.");
                return Some(vec![]);
            }
        }
        SwarmKey::Open => {
            view.focus = view.card().clone();
            view.page = Some(0);
        }
        SwarmKey::Scroll(line) => {
            if view.page.is_none() || view.page == Some(*line) {
                return Some(vec![]);
            }
            view.page = Some(*line);
        }
        SwarmKey::Inspector => view.inspector = !view.inspector,
        SwarmKey::Back | SwarmKey::Start => {
            let to = match key {
                SwarmKey::Back => view.beside(false),
                _ => view.board().map(|board| (board.number, 0)),
            };
            match to {
                Some((number, round)) => view.go(number, round),
                None => {
                    s.refuse("This is the start.");
                    return Some(vec![]);
                }
            }
            view.is_chosen = true;
            view.page = view.page.map(|_| 0);
        }
        SwarmKey::Newest => {
            view.newest();
            view.is_chosen = true;
            view.page = view.page.map(|_| 0);
        }
        SwarmKey::Forward => {
            match view.beside(true).filter(|_| view.past.is_some()) {
                Some((number, round)) => view.go(number, round),
                None if view.is_closed() => {
                    s.refuse("This is the end of the swarm.");
                    return Some(vec![]);
                }
                None => {
                    s.refuse("This is the latest round.");
                    return Some(vec![]);
                }
            }
            view.is_chosen = true;
            view.page = view.page.map(|_| 0);
        }
        // The screen turns these into the keys above.
        SwarmKey::PageUp | SwarmKey::PageDown | SwarmKey::Home | SwarmKey::End => {
            return Some(vec![]);
        }
        SwarmKey::Line(_)
        | SwarmKey::Session
        | SwarmKey::Tab
        | SwarmKey::Show(_)
        | SwarmKey::Replay => {}
    }
    focused(s);
    Some(vec![])
}

/// How many rows a page key moves in a list.
const PAGE_ROWS: isize = 10;

/// Handle a key that means something of its own in the team or on the board, and tell whether it
/// changed anything. `None` for one that means there what it means on the other tabs.
fn list_key(s: &mut ProgressState, key: &ProgressKey) -> Option<bool> {
    let step = match key {
        ProgressKey::Up => -1,
        ProgressKey::Down => 1,
        ProgressKey::Swarm(SwarmKey::PageUp) => -PAGE_ROWS,
        ProgressKey::Swarm(SwarmKey::PageDown) => PAGE_ROWS,
        _ => 0,
    };
    let view = &mut s.swarm;
    match view.tab? {
        Tab::Team if step != 0 => {
            let to = view.team_step(step, &s.progress)?;
            view.choose(to);
        }
        Tab::Team => {
            use ProgressKey::{CloseView, Left, Right, Swarm};
            use SwarmKey::{Fold, Open};
            match (key, view.is_member_open(&s.progress)) {
                (Swarm(Open | Fold) | Right, Some(false)) => view.open_member(&s.progress),
                (Swarm(Fold) | Left | CloseView, Some(true)) => view.opened = None,
                (Swarm(Fold), None) => s.refuse("This member has one piece so far."),
                (Left | Right, _) => return Some(false),
                _ => return None,
            }
        }
        Tab::Board if step != 0 => {
            view.line_step(step);
            view.is_chosen = true;
        }
        Tab::Board => match key {
            ProgressKey::Swarm(SwarmKey::Line(number)) => {
                view.line = Some(*number);
                view.follow_line();
                view.is_chosen = true;
            }
            ProgressKey::Swarm(SwarmKey::Home) => {
                view.line_step(isize::MIN);
                view.is_chosen = true;
            }
            ProgressKey::Swarm(SwarmKey::End) => {
                view.newest();
                view.is_chosen = true;
            }
            ProgressKey::Swarm(SwarmKey::Open) if view.line().is_none() => {
                s.refuse("There is no line to open.");
            }
            ProgressKey::CycleFilter => {
                let next = view.next_only();
                view.show_only(next);
            }
            ProgressKey::CloseView if view.only.is_some() => view.show_only(None),
            _ => return None,
        },
        _ => return None,
    }
    Some(true)
}

fn show_agents(s: &mut ProgressState) {
    s.swarm.tab = Some(Tab::Agents);
    s.swarm.left_at = Some(s.selection.clone());
    s.swarm.page = None;
}

/// Go to the tab that a key names, or to the next one. The same piece stays in focus. Whoever
/// comes from the list of agents finds the piece of the agent they selected there, or what they
/// left when they selected nothing.
pub(super) fn show_tab(s: &mut ProgressState, key: &SwarmKey) {
    let Some(from) = s.swarm.tab else {
        return;
    };
    let to = match key {
        SwarmKey::Show(tab) => *tab,
        _ => s.swarm.next_tab(&s.progress).unwrap_or(Tab::Swarm),
    };
    if to == Tab::Agents {
        if from != to {
            focused(s);
            show_agents(s);
        }
        return;
    }
    if from == Tab::Board && to != from && !s.swarm.is_chosen {
        // The board led the focus to its newest line, and nobody chose that.
        s.swarm.focus = s.swarm.board().map(first_focus).unwrap_or_default();
    }
    s.swarm.tab = Some(to);
    s.swarm.page = None;
    if from == Tab::Agents && s.swarm.left_at.take().as_ref() != Some(&s.selection) {
        follow_selection(s);
    }
    if to == Tab::Map {
        // What is in focus is shown, so it cannot stay in a fold.
        s.swarm.unfold();
    }
    if to == Tab::Board {
        if s.swarm.is_chosen {
            s.swarm.find_line();
        } else {
            s.swarm.go_to_the_last_line();
        }
    }
    s.revision += 1;
}

/// Put the focus on the piece of the selected agent, when it is on the map.
pub(super) fn follow_selection(s: &mut ProgressState) {
    let turn = s
        .selected_agent_key()
        .and_then(|key| s.progress.agent(key))
        .and_then(|agent| agent.swarm.as_deref());
    if let Some(turn) = turn
        && let Some(board) = s.swarm.board()
        && board.number == turn.swarm
    {
        let focus = turn.piece.clone().map_or(Focus::Coordinator, Focus::Piece);
        if SwarmView::place(board, &focus).is_some() {
            if s.swarm.focus != focus {
                s.swarm.choose(focus);
            }
            s.swarm.leave_folds();
        }
    }
}

/// The focus or something about it changed. The list of agents selects the same agent.
fn focused(s: &mut ProgressState) {
    s.revision += 1;
    if let Some(key) = agent_in_focus(s) {
        s.select_node(NodeKey::Agent(key));
    }
}

fn agent_in_focus(s: &ProgressState) -> Option<String> {
    let agent = s.swarm.agent(s.swarm.card(), &s.progress)?;
    Some(agent.key.clone())
}

fn open_session(s: &mut ProgressState) -> Vec<ProgressEffect> {
    if *s.swarm.card() == Focus::Goal {
        s.refuse("The goal has no session. Select a piece or the coordinator.");
        return vec![];
    }
    let Some(key) = agent_in_focus(s) else {
        s.refuse("This piece has not started, so it has no session yet.");
        return vec![];
    };
    s.select_node(NodeKey::Agent(key));
    s.open_selected()
}
