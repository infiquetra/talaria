//! Looking for the pieces that make the check fail: what comes next, out of the answers so far.
//!
//! It halves between the longest beginning of the join that passes and the next one that fails,
//! until one piece makes the difference. Before that piece is set aside, both answers have to
//! hold: a check can also fail by chance, or because the machine broke.

use serde::{Deserialize, Serialize};

/// How often the check passed and failed on the same files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answers {
    pub passed: usize,
    pub failed: usize,
}

/// By how much one answer has to lead the other. With four runs that do not agree so far there is
/// no lead of two, and a fifth cannot give one.
const LEAD: usize = 2;
const MOST: usize = 4;

impl Answers {
    pub(super) fn both(self) -> bool {
        self.passed > 0 && self.failed > 0
    }
    fn lead(self) -> bool {
        self.passed.abs_diff(self.failed) >= LEAD
    }
}

/// What comes next. A number is that of a beginning: how many pieces it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Check(usize),
    /// The piece with this number, counted from zero, makes the check fail.
    Blame(usize),
    Passes,
    StartFails,
    NoLead(Answers),
    /// The check passed on the files of the whole, and fails on the commit that has them.
    MoreThanFiles,
}

/// Say what comes next. `all` has the files of every beginning of the join, from the start alone
/// to the whole, and the answers for them.
pub(crate) fn step(all: &[(&str, Answers)]) -> Step {
    let whole = all.len() - 1;
    let answers = |at: usize| all[at].1;
    if let Some(at) = (0..=whole).find(|&at| answers(at).both() && !answers(at).lead()) {
        return if answers(at).passed + answers(at).failed < MOST {
            Step::Check(at)
        } else {
            Step::NoLead(answers(at))
        };
    }
    let passes = |at: usize| answers(at).passed > answers(at).failed;
    let fails = |at: usize| answers(at).failed > answers(at).passed;
    if passes(whole) {
        return Step::Passes;
    }
    if fails(0) {
        return Step::StartFails;
    }
    if let Some(at) = [whole, 0].into_iter().find(|&at| !passes(at) && !fails(at)) {
        return Step::Check(at);
    }
    // A piece that changed no file makes no difference.
    let differ: Vec<usize> = (0..=whole)
        .filter(|&at| at == 0 || all[at].0 != all[at - 1].0)
        .collect();
    let good = differ.iter().rposition(|&at| passes(at)).unwrap_or(0);
    let bad = (good + 1..differ.len()).find(|&n| fails(differ[n]));
    let bad = bad.unwrap_or(differ.len() - 1);
    if bad - good > 1 {
        return Step::Check(differ[good + (bad - good) / 2]);
    }
    let sides = [differ[bad], differ[good]];
    match sides.into_iter().find(|&at| !answers(at).lead()) {
        Some(at) => Step::Check(at),
        None => Step::Blame(differ[bad] - 1),
    }
}

/// Whether a piece that was set aside comes back, by the answers for it on top of all that landed,
/// and whether the check has passed on that very commit. `None` while that is open. To come back
/// contradicts what was found before, so it takes a lead of two. To fail again does not.
pub(super) fn comes_back(answers: Answers, here: bool) -> Option<bool> {
    // Two failures leave no lead for the other answer.
    if answers.failed > answers.passed || answers.failed > 1 {
        return Some(false);
    }
    (answers.lead() && here).then_some(true)
}

/// How many more checks it takes at most to find the one of `pieces` that makes the check fail
/// and to check the rest. When there are more of them it takes more.
pub fn checks_to_find_one(pieces: usize) -> usize {
    let halving = pieces.max(1).next_power_of_two().ilog2() as usize;
    // The start, both answers once more, and the rest.
    1 + halving + 2 + usize::from(pieces > 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_come_back_takes_a_lead_of_two_and_a_pass_on_the_commit_itself() {
        let (back, aside) = (Some(true), Some(false));
        for (passed, failed, here, expected) in [
            (0, 0, false, None),
            (0, 1, false, aside),
            (1, 0, true, None),
            (1, 1, true, None),
            (2, 0, true, back),
            (2, 0, false, None),
            (2, 1, true, None),
            (3, 1, true, back),
            (1, 2, true, aside),
            // With four answers no lead is left to come.
            (2, 2, true, aside),
        ] {
            let answers = Answers { passed, failed };
            assert_eq!(comes_back(answers, here), expected, "{answers:?} {here}");
        }
    }
}
