//! Stop one piece of the swarm of a run, and see what became of that.

use super::notes::{NoteError, Taken, Wanted, open_board};
use crate::{
    journal::{JournalError, wishes},
    progress::swarm::{Board, Piece},
    swarm::state::PieceOutcome,
};
use std::{
    path::Path,
    time::{Duration, Instant},
};

/// A piece that the person wants to end.
#[derive(Clone, Debug)]
pub struct StopLeft {
    wanted: Wanted,
    piece: String,
}

/// What became of the wish to stop a piece.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PieceStop {
    /// It has ended, and its work so far is on this branch if there was any.
    Ended { saved_branch: Option<String> },
    /// It ended by itself first, and what it came to counts.
    WasFirst,
    /// Its turn is being stopped, and that takes a while.
    Stopping,
    /// No runner is at work, or it has not looked yet. The wish stays.
    Waits { has_runner: bool },
    /// It changes nothing, and why.
    Refused(String),
}

/// Why a piece of this swarm cannot be stopped.
pub(crate) fn why_not(board: &Board, id: &str) -> Result<(), String> {
    let Some(piece) = board.piece(id) else {
        let ids: Vec<_> = board.pieces.iter().map(|piece| piece.id.as_str()).collect();
        return Err(format!(
            "No piece of this swarm has the id {id}. There are: {}.",
            ids.join(", ")
        ));
    };
    match &piece.report {
        Some(_) => Err(format!("The piece {id} has ended already.")),
        None if board.ended.is_some() => Err("The swarm is over.".into()),
        None if piece.is_stopped => Err(format!("The piece {id} is being stopped already.")),
        None => Ok(()),
    }
}

/// Stop this piece. Whoever names the run and the piece is not asked again.
pub fn stop_piece(run_dir: &Path, piece: &str) -> Result<StopLeft, NoteError> {
    let (dir, board, _) = open_board(run_dir)?;
    why_not(&board, piece).map_err(NoteError::Refused)?;
    let stop = wishes::stop(dir.path(), board.number, piece).map_err(NoteError::Unusable)?;
    Ok(StopLeft {
        wanted: Wanted {
            id: stop.id,
            run_dir: dir.path().to_owned(),
            swarm: board.number,
        },
        piece: piece.into(),
    })
}

impl StopLeft {
    pub fn id(&self) -> &str {
        &self.wanted.id
    }

    /// Wait for at most `bound` until the piece has ended.
    pub fn wait(&self, bound: Duration) -> Result<PieceStop, JournalError> {
        let until = Instant::now() + bound;
        match self.wanted.wait(bound)? {
            Taken::Yes => {}
            Taken::No(why) => return Ok(PieceStop::Refused(why)),
            Taken::NoRunner => return Ok(PieceStop::Waits { has_runner: false }),
            Taken::NotYet => return Ok(PieceStop::Waits { has_runner: true }),
        }
        loop {
            let board = self.wanted.board()?;
            let piece = board.as_ref().and_then(|board| board.piece(&self.piece));
            if let Some(ended) = piece.and_then(came_to) {
                return Ok(ended);
            }
            if Instant::now() >= until {
                return Ok(PieceStop::Stopping);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn came_to(piece: &Piece) -> Option<PieceStop> {
    let report = piece.report.as_ref()?;
    Some(match report.outcome {
        PieceOutcome::Stopped => PieceStop::Ended {
            saved_branch: report.saved_branch.clone(),
        },
        _ => PieceStop::WasFirst,
    })
}
