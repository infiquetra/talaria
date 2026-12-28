//! The person moves a piece of the swarm of a run to another step.

use super::notes::{NoteError, Taken, Wanted, open_board};
use crate::{
    journal::{self, JournalError, JournalReader, RunDir, wishes},
    staffing::PriceBook,
    swarm::shift::{Shift, question, revision},
};
use std::{path::Path, time::Duration};

/// A move that nobody has approved yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShiftOffer {
    pub piece: String,
    /// The step of its next turn as it is, and the one that it would get, from 1.
    pub now: usize,
    pub step: usize,
    /// It is at work or being joined, so it may have no next turn.
    pub is_busy: bool,
    /// What the person is asked.
    pub question: String,
    /// Names all of it for whoever approves.
    pub revision: String,
}

/// A move that is in the folder of its run.
#[derive(Clone, Debug)]
pub struct ShiftLeft(Wanted);

fn offer(run_dir: &Path, piece: &str, step: usize) -> Result<(RunDir, u32, ShiftOffer), NoteError> {
    let (dir, board, _) = open_board(run_dir)?;
    let refused = NoteError::Refused;
    let (records, _) = JournalReader::read_from(&dir.path().join("journal.jsonl"), 0)?;
    let rules = journal::rules_to_be(dir.path(), &records)?;
    let Some((swarm, rules)) = rules.filter(|(number, _)| *number == board.number) else {
        return Err(refused("The run has no swarm.".into()));
    };
    let cannot = |why: String| refused(format!("The piece {piece} is not moved: {why}."));
    let on = rules.on_step(piece).map_err(cannot)?;
    let charter = rules.charter();
    let shift = Shift {
        id: String::new(),
        piece: piece.into(),
        step,
        revision: revision(charter, piece, on.step, step),
    };
    if let Some(why) = rules.why_no_shift(&shift) {
        return Err(cannot(why));
    }
    let prices = PriceBook::from_snapshot(&dir.manifest().roster);
    let prices = (rules.additions()).fold(prices, |prices, added| prices.with(added));
    let closed = rules.is_closed(step);
    let steps = (on.step, step);
    let question = question(
        charter,
        &prices,
        piece,
        steps,
        on.is_busy,
        closed.as_deref(),
    );
    let offer = ShiftOffer {
        piece: piece.into(),
        now: on.step,
        step,
        is_busy: on.is_busy,
        question,
        revision: shift.revision,
    };
    Ok((dir, swarm, offer))
}

/// What it would mean to move this piece to this step.
pub fn offer_shift(run_dir: &Path, piece: &str, step: usize) -> Result<ShiftOffer, NoteError> {
    offer(run_dir, piece, step).map(|(_, _, offer)| offer)
}

/// Move the piece, as it was approved with this revision.
pub fn shift_piece(
    run_dir: &Path,
    piece: &str,
    step: usize,
    approved: &str,
) -> Result<ShiftLeft, NoteError> {
    let (dir, swarm, offer) = offer(run_dir, piece, step)?;
    if offer.revision != approved {
        return Err(NoteError::Refused(format!(
            "The piece {piece} is not where you saw it any more, but on step {}. Nothing was moved.",
            offer.now
        )));
    }
    let shift = wishes::shift(dir.path(), swarm, piece, step, approved);
    let shift = shift.map_err(NoteError::Unusable)?;
    Ok(ShiftLeft(Wanted {
        id: shift.id,
        run_dir: dir.path().to_owned(),
        swarm,
    }))
}

impl ShiftLeft {
    pub fn id(&self) -> &str {
        &self.0.id
    }

    /// Wait for at most `bound` until the swarm has it.
    pub fn wait(&self, bound: Duration) -> Result<Taken, JournalError> {
        self.0.wait(bound)
    }
}
