//! The members of a swarm, one row each, with the pieces of the one that is open below it.

use super::{Focus, SwarmView};
use crate::progress::{
    RunProgress,
    swarm::{Board, Member, Standing},
};

/// The rows of the team: the coordinator, the verifier if there is one, and the others.
pub struct Team<'a> {
    pub rows: Vec<Row<'a>>,
    /// The row that is selected.
    pub chosen: usize,
    /// Where every piece of the board is.
    pub standings: Vec<Standing>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row<'a> {
    Coordinator,
    Verifier,
    Member {
        member: Member<'a>,
        /// The piece that stands for it, as a place on the board.
        piece: usize,
        /// Its pieces follow, and one of them is selected instead of this row.
        is_open: bool,
    },
    /// A piece of the member above it, as its place on the board.
    Piece(usize),
}

impl Row<'_> {
    fn focus(&self, board: &Board) -> Focus {
        match self {
            Self::Coordinator => Focus::Coordinator,
            Self::Verifier => Focus::Verifier,
            Self::Member { piece, .. } | Self::Piece(piece) => {
                Focus::Piece(board.pieces[*piece].id.clone())
            }
        }
    }

    /// The name of a member whose pieces can be shown.
    fn folded(&self) -> Option<&str> {
        match self {
            Self::Member {
                member,
                is_open: false,
                ..
            } if member.pieces.len() > 1 => Some(member.name),
            _ => None,
        }
    }
}

impl SwarmView {
    /// The team as it is or was at the round looked at.
    pub fn team(&self, progress: &RunProgress) -> Option<Team<'_>> {
        let board = self.board()?;
        let standings = board.standings(self.agents(progress));
        let focus = match &self.focus {
            Focus::Piece(id) => board.position(id),
            _ => None,
        };
        let mut rows = vec![Row::Coordinator];
        let mut chosen = 0;
        if board.has_verifier() {
            chosen = usize::from(self.focus == Focus::Verifier);
            rows.push(Row::Verifier);
        }
        for member in board.members() {
            let in_focus = member.pieces.iter().position(|&at| Some(at) == focus);
            let is_open = self.opened.as_deref() == Some(member.name);
            let shown = in_focus.unwrap_or_else(|| member.current(&standings));
            if in_focus.is_some() {
                chosen = rows.len();
            }
            let pieces = member.pieces.clone();
            rows.push(Row::Member {
                piece: pieces[shown],
                member,
                is_open,
            });
            if is_open {
                if let Some(at) = in_focus {
                    chosen = rows.len() + at;
                }
                rows.extend(pieces.into_iter().map(Row::Piece));
            }
        }
        Some(Team {
            rows,
            chosen,
            standings,
        })
    }

    /// What a row of the team stands for.
    pub fn focus_of_row(&self, row: &Row<'_>) -> Option<Focus> {
        Some(row.focus(self.board()?))
    }

    /// The row `by` rows below the selected one, or above it. The row of an open member is passed
    /// over, because one of its pieces stands for it.
    pub(super) fn team_step(&self, by: isize, progress: &RunProgress) -> Option<Focus> {
        let team = self.team(progress)?;
        let is_open = |row: &Row<'_>| matches!(row, Row::Member { is_open: true, .. });
        let rows: Vec<_> = team.rows.iter().filter(|row| !is_open(row)).collect();
        let above = &team.rows[..team.chosen];
        let at = team.chosen - above.iter().filter(|row| is_open(row)).count();
        let to = at.saturating_add_signed(by).min(rows.len() - 1);
        Some(rows[to].focus(self.board()?))
    }

    /// Show the pieces of the selected member, and those of no other.
    pub(super) fn open_member(&mut self, progress: &RunProgress) {
        let name = self.team(progress).and_then(|team| {
            let name = team.rows[team.chosen].folded()?;
            Some(name.to_owned())
        });
        self.opened = name.or(self.opened.take());
    }

    /// Whether the pieces of the selected member are shown. `None` for one that has none to show.
    pub fn is_member_open(&self, progress: &RunProgress) -> Option<bool> {
        let team = self.team(progress)?;
        match &team.rows[team.chosen] {
            Row::Piece(_) => Some(true),
            row => row.folded().map(|_| false),
        }
    }
}
