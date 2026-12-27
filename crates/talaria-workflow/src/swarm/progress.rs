//! Whether a swarm gets anywhere. Nothing lands and no check turns green while it investigates, so
//! progress is what its coordinator says: a question closed, or a criterion met, for the first time.

use std::collections::{BTreeMap, BTreeSet};

use super::state::Question;

#[derive(Clone, Debug)]
pub(super) struct Progress {
    /// After how many rounds without progress the person is asked. A swarm that was recorded
    /// without it is never stopped for that.
    pub limit: Option<u32>,
    /// Rounds that ended without progress, one after another.
    quiet: u32,
    /// That was one round too many, and the person has not been asked yet.
    is_due: bool,
    /// The person stopped a piece in this round, so that it brought nothing says nothing.
    is_excused: bool,
    /// How many of the pieces belong to this round or an earlier one. It is over once a
    /// coordinator turn that could be used has read the results of all of them. So workers that
    /// end one by one make one round.
    round: usize,
    /// How many results had been read when a question was first named.
    opened: BTreeMap<String, usize>,
    closed: BTreeSet<String>,
    /// The criteria that were ever said to be met, by number from 1.
    met: BTreeSet<usize>,
}

impl Progress {
    pub fn new(limit: Option<u32>) -> Self {
        Self {
            limit,
            quiet: 0,
            is_due: false,
            is_excused: false,
            round: 0,
            opened: BTreeMap::new(),
            closed: BTreeSet::new(),
            met: BTreeSet::new(),
        }
    }

    /// How many rounds will have ended without progress if the turn that starts now makes none.
    /// `is_there` says for each piece whether it has a result. `None` in the middle of a round, and
    /// before half of the rounds are used up.
    pub fn warning(&self, is_there: impl Iterator<Item = bool>) -> Option<u32> {
        let quiet = self.quiet + 1;
        let late = quiet >= self.limit?.div_ceil(2);
        (late && !self.is_excused && self.is_over(is_there)).then_some(quiet)
    }

    fn is_over(&self, mut is_there: impl Iterator<Item = bool>) -> bool {
        self.round > 0 && is_there.by_ref().take(self.round).all(|there| there)
    }

    /// A coordinator turn could be used. `is_read` says for each piece it knew whether it has read
    /// the result, and `new` how many it handed out. Whether the person has to
    /// be asked: from the end of the last round on, until something moves.
    pub fn turn(
        &mut self,
        questions: &[Question],
        met: &[usize],
        is_read: impl Iterator<Item = bool> + Clone,
        new: usize,
    ) -> bool {
        let read = is_read.clone().filter(|read| *read).count();
        let mut news = false;
        for question in questions {
            let opened = *self.opened.entry(question.id.clone()).or_insert(read);
            // One that is opened and closed without any work in between is no progress.
            news |= !question.open && self.closed.insert(question.id.clone()) && opened < read;
        }
        for criterion in met {
            news |= self.met.insert(*criterion) && read > 0;
        }
        let is_over = self.is_over(is_read.clone());
        if news {
            self.again();
        } else if is_over && !self.is_excused {
            self.quiet += 1;
            self.is_due = self.limit.is_some_and(|limit| self.quiet >= limit);
        }
        if news || is_over || self.round == 0 {
            self.round = is_read.count() + new;
            self.is_excused = false;
        }
        self.is_due
    }

    /// The person stopped a piece.
    pub fn excuse(&mut self) {
        self.is_excused = true;
    }

    /// Something moved, or the person wants it to go on.
    pub fn again(&mut self) {
        (self.quiet, self.is_due) = (0, false);
    }
}
