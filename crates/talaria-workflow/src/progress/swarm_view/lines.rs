//! The lines of the board one after another, and which of them a person wants to see.

use super::{Focus, SwarmView, about};
use crate::{
    progress::swarm::Board,
    swarm::{
        board::{Line, Post},
        notes::Reader,
        state::{COORDINATOR, RUNNER, VERIFIER},
    },
};

/// What a line tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Goal,
    Plan,
    NewWork,
    Start,
    Result,
    /// Finished work was joined, or not.
    Joined,
    /// What the verifier said of the work.
    Verdict,
    /// Work goes on with another model.
    Route,
    /// Hermes used a model that the charter does not list.
    Outside,
    /// What the swarm asked the person.
    Question,
    /// What was decided.
    Answer,
    /// What the person told the swarm, and who has read it.
    Note,
    /// The person stopped a piece.
    Stop,
    /// What still worked was stopped for the final answer.
    Share,
    /// The person raised the limits.
    Raise,
    /// The person moved a piece to another step.
    Shift,
    /// The person let a role use one more model.
    Model,
    End,
    /// Something that a later version writes.
    Unknown,
}

impl Kind {
    pub fn of(post: &Post) -> Self {
        match post {
            Post::Opened { .. } => Self::Goal,
            Post::Planned { .. } => Self::Plan,
            Post::Piece { .. } => Self::NewWork,
            Post::Started { .. } => Self::Start,
            Post::Result { .. } => Self::Result,
            Post::Landed(_) => Self::Joined,
            Post::Verdict { .. } => Self::Verdict,
            Post::Route { .. } => Self::Route,
            Post::Outside { .. } => Self::Outside,
            Post::Asked(_) | Post::Withdrawn { .. } => Self::Question,
            Post::Answered { .. } => Self::Answer,
            Post::Note { .. } | Post::Read { .. } => Self::Note,
            Post::Stop { .. } => Self::Stop,
            Post::Share { .. } => Self::Share,
            Post::Raise { .. } => Self::Raise,
            Post::Shift { .. } => Self::Shift,
            Post::Addition { .. } => Self::Model,
            Post::Closed { .. } => Self::End,
            Post::Unknown => Self::Unknown,
        }
    }
}

/// The only lines that are shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Only {
    /// What a member said, and what was said about its work.
    Member(String),
    Piece(String),
    Kind(Kind),
}

/// The lines that are shown, oldest first.
#[derive(Default)]
pub struct Listed<'a> {
    pub lines: Vec<Entry<'a>>,
    /// The one that is selected.
    pub chosen: usize,
}

pub struct Entry<'a> {
    pub line: &'a Line,
    /// The latest round when it was written. A plan begins one.
    pub round: usize,
}

/// The piece that a line is about.
pub fn piece_of(post: &Post) -> Option<&str> {
    match post {
        Post::Piece { piece, .. } | Post::Started { piece, .. } | Post::Result { piece, .. } => {
            Some(piece)
        }
        Post::Route { piece, .. } | Post::Outside { piece, .. } => piece.as_deref(),
        Post::Stop { stop, .. } => Some(&stop.piece),
        Post::Shift { shift, .. } => Some(&shift.piece),
        _ => None,
    }
}

/// The member that a line is about: the worker of its piece, or who wrote it.
pub fn member_of<'a>(line: &'a Line, board: &'a Board) -> Option<&'a str> {
    match &line.post {
        Post::Opened { .. } | Post::Landed(_) | Post::Share { .. } => None,
        Post::Note { note, .. } => match &note.to {
            Reader::Coordinator => Some(COORDINATOR),
            Reader::Worker(name) => Some(name),
            Reader::Everybody => None,
        },
        Post::Read { .. } => Some(&line.by),
        Post::Verdict { .. } => Some(VERIFIER),
        Post::Planned { .. }
        | Post::Asked(_)
        | Post::Answered { .. }
        | Post::Withdrawn { .. }
        | Post::Closed { .. } => Some(COORDINATOR),
        Post::Route {
            piece: None, role, ..
        }
        | Post::Outside {
            piece: None, role, ..
        } => role
            .as_deref()
            .filter(|role| [COORDINATOR, VERIFIER].contains(role)),
        Post::Unknown => Some(line.by.as_str()).filter(|by| *by != RUNNER),
        post => {
            let piece = piece_of(post).and_then(|id| board.piece(id));
            Some(piece.map_or(&line.by, |piece| &piece.worker))
        }
    }
}

impl Only {
    fn shows(&self, line: &Line, board: &Board) -> bool {
        match self {
            Self::Member(name) => line.by == *name || member_of(line, board) == Some(name),
            Self::Piece(id) => piece_of(&line.post) == Some(id),
            Self::Kind(kind) => Kind::of(&line.post) == *kind,
        }
    }
}

impl SwarmView {
    /// Which lines are shown, or `None` for all.
    pub fn only(&self) -> Option<&Only> {
        self.only.as_ref()
    }

    /// How many lines the swarm on the screen has.
    pub fn count_lines(&self) -> usize {
        self.lines_there().count()
    }

    /// The lines of the swarm on the screen, up to the round looked at.
    fn lines_there(&self) -> impl Iterator<Item = &Line> {
        let number = self.board().map(|board| board.number);
        let there = self.past.as_ref().map_or(self.lines.len(), |p| p.lines);
        let lines = self.lines[..there].iter();
        lines.filter(move |line| Some(line.swarm) == number)
    }

    pub fn listed(&self) -> Listed<'_> {
        let Some(board) = self.board() else {
            return Listed::default();
        };
        let mut round = 0;
        let mut lines = Vec::new();
        for line in self.lines_there() {
            round += usize::from(matches!(line.post, Post::Planned { .. }));
            if self
                .only
                .as_ref()
                .is_none_or(|only| only.shows(line, board))
            {
                lines.push(Entry { line, round });
            }
        }
        let chosen = match self.line {
            Some(number) => lines.partition_point(|entry| entry.line.n <= number),
            None => lines.len(),
        };
        Listed {
            chosen: chosen.saturating_sub(1),
            lines,
        }
    }

    /// The selected line.
    pub fn line(&self) -> Option<Entry<'_>> {
        let mut listed = self.listed();
        (listed.chosen < listed.lines.len()).then(|| listed.lines.swap_remove(listed.chosen))
    }

    /// What a line is about, as far as it is there.
    fn about_line(&self, line: &Line) -> Focus {
        let focus = about(&line.post);
        match self.board() {
            Some(board) if Self::place(board, &focus).is_some() => focus,
            _ => Focus::Coordinator,
        }
    }

    /// Put in focus what the selected line is about.
    pub(super) fn follow_line(&mut self) {
        let focus = self.line().map(|entry| self.about_line(entry.line));
        if let Some(focus) = focus {
            self.focus = focus;
        }
    }

    /// Select the latest line about what is in focus, unless the selected one is about it.
    pub(super) fn find_line(&mut self) {
        let is_about = |entry: &Entry<'_>| self.about_line(entry.line) == self.focus;
        if self.line().is_some_and(|entry| is_about(&entry)) {
            return;
        }
        let listed = self.listed();
        if let Some(entry) = listed.lines.iter().rfind(|entry| is_about(entry)) {
            self.line = Some(entry.line.n);
        } else if self.only.take().is_some() {
            self.find_line();
        }
    }

    /// Select the line `by` lines below the selected one, or above it. On the last one the
    /// selection stays with the newest line.
    pub(super) fn line_step(&mut self, by: isize) {
        let listed = self.listed();
        let Some(last) = listed.lines.len().checked_sub(1) else {
            return;
        };
        let to = listed.chosen.saturating_add_signed(by).min(last);
        self.line = (to < last).then(|| listed.lines[to].line.n);
        self.follow_line();
    }

    /// What the filter shows next: the member, the piece and the kind of the selected line, and
    /// then everything. The selected line is among them all.
    pub fn next_only(&self) -> Option<Only> {
        let line = self.line()?.line;
        let board = self.board()?;
        let member = member_of(line, board).map(|name| Only::Member(name.into()));
        let piece = piece_of(&line.post).map(|id| Only::Piece(id.into()));
        let kind = Some(Only::Kind(Kind::of(&line.post)));
        let step = match &self.only {
            None => 0,
            Some(Only::Member(_)) => 1,
            Some(Only::Piece(_)) => 2,
            Some(Only::Kind(_)) => 3,
        };
        [member, piece, kind]
            .into_iter()
            .skip(step)
            .flatten()
            .next()
    }

    /// Show only these lines, with the same one selected.
    pub(super) fn show_only(&mut self, only: Option<Only>) {
        let line = self.line().map(|entry| entry.line.n);
        self.only = only;
        // What follows the newest line does so with fewer lines too.
        if self.line.is_some() || self.line().map(|entry| entry.line.n) != line {
            self.line = line;
        }
        self.follow_line();
    }
}
