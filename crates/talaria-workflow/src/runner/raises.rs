//! The person raises the limits of the swarm of a run.

use super::notes::{NoteError, Taken, Wanted, is_over, open_latest};
use crate::{
    journal::{self, JournalError, JournalReader, RunDir, wishes},
    staffing::PriceBook,
    swarm::limits::{Extra, Limits, extra, revision},
};
use std::{path::Path, time::Duration};

/// New limits that nobody has approved yet.
#[derive(Clone, Debug)]
pub struct Offer {
    dir: RunDir,
    swarm: u32,
    pub now: Limits,
    pub to: Limits,
    /// What more tokens can cost.
    pub extra: Extra,
    /// Names all of it for whoever approves.
    pub revision: String,
}

/// New limits that are in the folder of their run.
#[derive(Clone, Debug)]
pub struct RaiseLeft(Wanted);

/// What it would mean to raise the limits of the swarm of this run.
pub fn offer_raise(run_dir: &Path, to: Limits) -> Result<Offer, NoteError> {
    let refused = NoteError::Refused;
    let (dir, board, progress) = open_latest(run_dir)?;
    if let Some(ended) = &board.ended {
        let mut why = String::from("The swarm is over, and it does not open again.");
        if ended.is_out_of_turns() {
            why.push(' ');
            why.push_str(&board.after_the_last_turn());
        }
        return Err(refused(why));
    }
    if is_over(&progress) {
        return Err(refused("The run is over.".into()));
    }
    let (records, _) = JournalReader::read_from(&dir.path().join("journal.jsonl"), 0)?;
    let rules = journal::rules_to_be(dir.path(), &records)?;
    let Some((swarm, rules)) = rules.filter(|(number, _)| *number == board.number) else {
        return Err(refused("The run has no swarm.".into()));
    };
    let Some(now) = rules.limits() else {
        let why = "An older Talaria started this swarm without such limits.";
        return Err(refused(why.into()));
    };
    if let Some(why) = now.why_not(rules.spent(), &to) {
        return Err(refused(format!("Nothing is raised: {why}.")));
    }
    let more = match (now.tokens, to.tokens) {
        (Some(now), Some(to)) => to - now,
        _ => 0,
    };
    let prices = PriceBook::from_snapshot(&dir.manifest().roster);
    let prices = (rules.additions()).fold(prices, |prices, added| prices.with(added));
    Ok(Offer {
        swarm,
        now,
        to,
        extra: extra(rules.charter(), &prices, more),
        revision: revision(rules.charter(), &now, &to),
        dir,
    })
}

impl Offer {
    /// The person has approved it.
    pub fn accept(&self) -> Result<RaiseLeft, NoteError> {
        leave(&self.dir, self.swarm, self.to, &self.revision)
    }
}

/// Raise the limits of the swarm of this run, as they were approved with this revision.
pub(crate) fn raise_in(run_dir: &Path, to: Limits, approved: &str) -> Result<RaiseLeft, NoteError> {
    let offer = offer_raise(run_dir, to)?;
    if offer.revision != approved {
        return Err(NoteError::Refused(format!(
            "The limits are not the ones that you saw any more: {} now. Nothing was raised.",
            offer.now.words()
        )));
    }
    offer.accept()
}

fn leave(dir: &RunDir, swarm: u32, to: Limits, revision: &str) -> Result<RaiseLeft, NoteError> {
    let raise = wishes::raise(dir.path(), swarm, to, revision).map_err(NoteError::Unusable)?;
    Ok(RaiseLeft(Wanted {
        id: raise.id,
        run_dir: dir.path().to_owned(),
        swarm,
    }))
}

impl RaiseLeft {
    pub fn id(&self) -> &str {
        &self.0.id
    }

    /// Wait for at most `bound` until the swarm has it.
    pub fn wait(&self, bound: Duration) -> Result<Taken, JournalError> {
        self.0.wait(bound)
    }
}
