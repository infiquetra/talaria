//! The record of one join: a line for each finished step, in the order the steps come.
//!
//! The lines alone say what comes next, so a join that was killed goes on behind the last one.

use super::{
    pieces::{CameBack, Clash, JoinRequest, KeptBoth, Place, SetAside},
    search::{self, Answers, Step, checks_to_find_one, comes_back},
};
use crate::{
    runner::files::sync_dir,
    untrusted_file::{open_own, open_read_only},
    worktree::{Both, is_document},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
};

pub(super) const FILE: &str = "join.jsonl";
const VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub(super) enum Line {
    /// Always the first line. `at` is in seconds since 1970 and dates the merge commits.
    Started {
        v: u32,
        at: u64,
        request: JoinRequest,
    },
    /// The merge commits this made, and the tree with the files there are now. There is no
    /// commit when the work was in already.
    Landed {
        piece: String,
        merges: Vec<String>,
        tree: String,
        /// The files that have what this added and what others added at the same place.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        kept_both: Vec<Clash>,
    },
    /// The piece that is next, or one that landed and that the check does not pass with. The
    /// pieces behind that are merged again.
    SetAside {
        piece: String,
        why: SetAside,
    },
    /// The process group of the check. It can still run after Talaria was killed.
    CheckStarted {
        process: u32,
    },
    CheckFinished(CheckEnd),
    /// The check failed, and from here on the join looks for the pieces that make it fail. `tree`
    /// has the files of the start.
    Searching {
        tree: String,
    },
    Published,
}

/// How a check ended. `exit` is its exit code, and there is none when a signal ended it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct CheckEnd {
    /// The commit it ran on, and the files of that.
    pub commit: String,
    pub tree: String,
    pub passed: bool,
    pub exit: Option<i32>,
    /// Whether that signal was a crash.
    pub crashed: bool,
    /// Whether it was ended because it wanted to ask something on the terminal.
    pub asked: bool,
    /// How long it took, in milliseconds.
    pub ms: u64,
}
impl CheckEnd {
    /// Whether it says anything about the files. It does not when it could not be run or find a
    /// command, was ended by a signal that is no crash, or wanted to ask something. When such a
    /// signal ended a command of the check, the shell makes one of the higher numbers of it.
    pub fn answered(&self) -> bool {
        super::check::answered(self.exit, self.crashed, self.asked)
    }
}

/// The step that comes next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// Merge the piece with this number in the request.
    Merge(usize),
    /// Check the result of so many of the pieces that are done.
    Check(usize),
    /// Set aside the one at this place among them, because the check does not pass with it.
    SetAside(usize),
    /// Set aside the one at this place among them, because the check does not pass with text of
    /// several pieces at the same place of a program. It is the first that has such text.
    TakeOut(usize),
    Publish,
    Nothing,
}

/// A piece that is done.
#[derive(Debug)]
pub(super) struct Done {
    /// Its number in the request.
    pub piece: usize,
    pub place: Place,
    /// The commit the join had come to with it, and the files of that.
    pub commit: String,
    pub tree: String,
    pub kept_both: Vec<Clash>,
}

impl Done {
    /// What the check said with it, when it was set aside for that.
    fn fails_check(&self) -> Option<Answers> {
        match &self.place {
            Place::SetAside(SetAside::FailsCheck(why)) => Some(why.with),
            _ => None,
        }
    }

    /// The programs in which it has text beside that of others.
    pub fn in_programs(&self) -> Vec<Clash> {
        let files = self.kept_both.iter();
        let programs = files.filter(|clash| !is_document(clash.file.as_bytes()));
        programs.cloned().collect()
    }
}

/// What the lines of a record add up to.
#[derive(Debug)]
pub(super) struct State {
    pub request: JoinRequest,
    pub at: u64,
    /// The pieces of the request in its order, and behind them those that were tried again.
    pub pieces: Vec<Done>,
    pub check_process: Option<u32>,
    /// Every check that ended.
    pub checks: Vec<CheckEnd>,
    /// The tree of the start, when the join looks for the pieces that make the check fail.
    pub search: Option<String>,
    /// The pieces with text beside that of others in a program, when the check failed with that.
    pub not_both: Vec<KeptBoth>,
    /// How many checks had ended when the second look began.
    pub searched: usize,
    pub published: bool,
}

impl State {
    fn new(at: u64, request: JoinRequest) -> Self {
        Self {
            request,
            at,
            pieces: Vec::new(),
            check_process: None,
            checks: Vec::new(),
            search: None,
            not_both: Vec::new(),
            searched: 0,
            published: false,
        }
    }

    /// The commit the join had come to with the first `pieces`, or has come to.
    pub fn commit_with(&self, pieces: usize) -> &str {
        let last = pieces.checked_sub(1).map(|last| &self.pieces[last].commit);
        last.unwrap_or(&self.request.start)
    }
    pub fn commit(&self) -> &str {
        self.commit_with(self.pieces.len())
    }
    /// The files of [`Self::commit_with`]. Nothing is known of those of the start before a search.
    pub fn tree_with(&self, pieces: usize) -> &str {
        let last = pieces.checked_sub(1).map(|last| &self.pieces[last].tree);
        let tree = last.filter(|tree| !tree.is_empty());
        tree.or(self.search.as_ref()).map_or("", String::as_str)
    }

    pub fn answers(&self, tree: &str) -> Answers {
        let ran = self.checks.iter();
        let ran = ran.filter(|check| check.tree == tree && check.answered());
        let (passed, failed): (Vec<_>, Vec<_>) = ran.partition(|check| check.passed);
        Answers {
            passed: passed.len(),
            failed: failed.len(),
        }
    }

    /// What the search comes to so far. Every piece is merged.
    pub fn step(&self) -> Step {
        if self.looks_again() {
            return Step::Passes;
        }
        let trees = (0..=self.pieces.len()).map(|pieces| self.tree_with(pieces));
        let all: Vec<(&str, Answers)> = trees.map(|tree| (tree, self.answers(tree))).collect();
        // These are answers for files, and a check can also read the history. So it has to pass
        // on the very commit that becomes the branch.
        let whole = self.pieces.len();
        let here = |check: &CheckEnd| check.commit == self.commit() && check.answered();
        let passed = self.checks.iter().any(|check| here(check) && check.passed);
        if !passed && all[whole].1.passed > 0 && self.checks.last().is_some_and(here) {
            return Step::MoreThanFiles;
        }
        match search::step(&all) {
            Step::Passes if !passed => Step::Check(whole),
            step => step,
        }
    }

    /// How many checks it has come to at most when the next piece that fails is found, the rest is
    /// checked, and what was set aside is tried again.
    pub fn most_checks(&self) -> usize {
        let found = self.failing().count();
        if self.looks_again() {
            return self.searched + 2 * found;
        }
        let landed = self
            .pieces
            .iter()
            .filter(|done| done.place == Place::Landed);
        let joined = found + landed.count();
        let more = self.answers(self.tree_with(self.pieces.len())).failed > 0;
        let found = found + usize::from(more);
        // With only one, the second look finds its answer among those of the search.
        let again = if found > 1 { 2 * found } else { 0 };
        let first = 1 + usize::from(!self.not_both.is_empty());
        first + found * checks_to_find_one(joined) + again
    }

    /// The pieces that the search set aside for the check.
    fn failing(&self) -> impl Iterator<Item = usize> {
        let searched = self.pieces.iter().take(self.request.pieces.len());
        let failing = searched.filter(|done| done.fails_check().is_some());
        failing.map(|done| done.piece)
    }

    /// Whether the search is over, and what it set aside is tried again.
    pub fn looks_again(&self) -> bool {
        self.pieces.len() > self.request.pieces.len()
    }

    fn tries(&self) -> &[Done] {
        let tries = self.pieces.get(self.request.pieces.len()..);
        tries.unwrap_or_default()
    }

    /// What comes after the search. Work can fail only because work that it needs came later. So
    /// each piece that was set aside for the check is tried again on top of all that landed, in
    /// their order and round again, until none of the rest passes there.
    fn look_again(&self) -> Next {
        let (tries, last) = (self.tries(), self.pieces.len());
        let landed = |done: &Done| done.place == Place::Landed;
        // With nothing new in it there is nothing to check.
        if tries.last().is_some_and(landed) && self.commit() != self.commit_with(last - 1) {
            let passed = |check: &CheckEnd| check.passed && check.commit == self.commit();
            let here = self.checks.iter().any(passed);
            let more = &self.checks[self.searched..];
            let enough = more.len() >= 2 * self.failing().count()
                || more.iter().any(|check| !check.answered());
            match comes_back(self.answers(self.tree_with(last)), here) {
                Some(true) => {}
                None if !enough => return Next::Check(last),
                Some(false) | None => return Next::SetAside(last - 1),
            }
        }
        let new = tries.iter().rposition(landed).map_or(0, |at| at + 1);
        let at = tries.last().map_or(0, |done| done.piece);
        let done = |piece: usize| {
            let same = |done: &Done| done.piece == piece;
            tries[new..].iter().any(same) || tries.iter().any(|done| landed(done) && same(done))
        };
        let rest = self.failing().filter(|&piece| !done(piece));
        // Behind the one that was tried last, and then from the front.
        let next = rest.min_by_key(|&piece| (piece < at, piece));
        next.map_or(Next::Publish, Next::Merge)
    }

    /// Whether the check decided for every piece that is set aside for it, as
    /// [`Search`](super::pieces::Search) has it.
    pub fn all_tried(&self) -> bool {
        let open = |done: &Done| done.fails_check().is_some_and(|with| with.failed == 0);
        !self.tries().iter().any(open)
    }

    /// The pieces that came back, each with the one it needed.
    pub fn came_back(&self) -> Vec<CameBack> {
        let landed = |done: &&Done| done.place == Place::Landed;
        let tries = self.request.pieces.len()..self.pieces.len();
        // One that brought nothing had come in with other work.
        let came = |at: &usize| self.commit_with(*at) != self.commit_with(at + 1);
        let back = tries.filter(came).map(|at| {
            let (before, piece) = (&self.pieces[..at], self.pieces[at].piece);
            let failed = |done: &Done| {
                let fails = done.fails_check();
                done.piece == piece && fails.is_some_and(|with| with.failed > with.passed)
            };
            let since = before.iter().rposition(failed).unwrap_or(0);
            let new = before[since..].iter().filter(landed);
            let mut new = new.map(|done| done.piece);
            let needed = new.next().filter(|_| new.next().is_none());
            CameBack { piece, needed }
        });
        back.collect()
    }

    /// Where text of several pieces may stay at the same place. In a program only a check can say
    /// whether that works, and only until it has failed for the first time.
    pub fn both(&self) -> Both {
        let may = self.request.check.is_some() && self.not_both.is_empty();
        match may && self.search.is_none() {
            true => Both::Everywhere,
            false => Both::InDocuments,
        }
    }

    /// The pieces that landed with text beside that of others.
    pub fn kept_both(&self) -> Vec<KeptBoth> {
        let kept = self.pieces.iter().filter(|done| !done.kept_both.is_empty());
        let kept = kept.map(|done| KeptBoth {
            piece: done.piece,
            files: done.kept_both.clone(),
        });
        kept.collect()
    }

    pub fn landed(&self) -> bool {
        let mut pieces = self.pieces.iter();
        pieces.any(|piece| piece.place == Place::Landed)
    }

    /// Whether the check failed, and nobody has looked for the pieces that make it fail.
    pub fn can_search(&self) -> bool {
        let failed = |check: &CheckEnd| check.answered() && !check.passed;
        self.search.is_none() && self.checks.last().is_some_and(failed)
    }

    /// Whether something is left to do for `request`, which can ask for a search as well.
    pub fn goes_on(&self, request: &JoinRequest) -> bool {
        self.next() != Next::Nothing || (request.find_failing && self.can_search())
    }

    pub fn next(&self) -> Next {
        match self.next_for_a_branch() {
            // Without a branch to make, the commit is the result.
            Next::Publish if self.request.branch.is_empty() => Next::Nothing,
            next => next,
        }
    }

    /// Whether all is done for a branch, also for one that nobody asked for.
    pub fn passed(&self) -> bool {
        self.next_for_a_branch() == Next::Publish
    }

    fn next_for_a_branch(&self) -> Next {
        if self.pieces.len() < self.request.pieces.len() {
            return Next::Merge(self.pieces.len());
        }
        if !self.landed() || self.published {
            return Next::Nothing;
        }
        match (self.search.is_some(), self.checks.last()) {
            _ if self.request.check.is_none() => Next::Publish,
            (false, None) => Next::Check(self.pieces.len()),
            // It ran before something was taken out.
            (false, Some(check)) if check.commit != self.commit() => Next::Check(self.pieces.len()),
            (false, Some(check)) if check.passed => Next::Publish,
            (false, Some(check)) => {
                let both = |done: &Done| !done.in_programs().is_empty();
                let first = self.pieces.iter().position(both);
                let first = first.filter(|_| check.answered() && self.not_both.is_empty());
                first.map_or(Next::Nothing, Next::TakeOut)
            }
            (true, _) => match self.step() {
                Step::Check(pieces) => Next::Check(pieces),
                Step::Blame(piece) => Next::SetAside(piece),
                Step::Passes => self.look_again(),
                Step::StartFails | Step::NoLead(_) | Step::MoreThanFiles => Next::Nothing,
            },
        }
    }

    /// Take a line in, when it is of the step that comes next.
    fn add(&mut self, line: Line) -> Result<(), String> {
        let named = |at: usize, piece: &str| piece == self.request.pieces[at].name;
        let next = self.next();
        // The piece it is about, and its place among those that are done.
        let (number, at) = match next {
            Next::Merge(piece) => (piece, self.pieces.len()),
            Next::SetAside(at) | Next::TakeOut(at) => (self.pieces[at].piece, at),
            _ => (0, 0),
        };
        match (next, line) {
            (
                Next::Merge(_),
                Line::Landed {
                    piece,
                    merges,
                    tree,
                    kept_both,
                },
            ) if named(number, &piece) => self.pieces.push(Done {
                piece: number,
                place: Place::Landed,
                commit: merges
                    .last()
                    .map_or_else(|| self.commit().to_owned(), Clone::clone),
                tree,
                kept_both,
            }),
            (
                Next::Merge(_) | Next::SetAside(_) | Next::TakeOut(_),
                Line::SetAside { piece, why },
            ) if named(number, &piece) => {
                if let Next::TakeOut(_) = next {
                    let both = self.pieces[at..].iter().map(|done| KeptBoth {
                        piece: done.piece,
                        files: done.in_programs(),
                    });
                    self.not_both = both.filter(|one| !one.files.is_empty()).collect();
                }
                self.pieces.truncate(at);
                self.pieces.push(Done {
                    piece: number,
                    place: Place::SetAside(why),
                    commit: self.commit().to_owned(),
                    tree: self.tree_with(at).to_owned(),
                    kept_both: Vec::new(),
                });
            }
            (Next::Check(_), Line::CheckStarted { process }) => self.check_process = Some(process),
            (Next::Check(_), Line::CheckFinished(check)) => self.checks.push(check),
            (_, Line::Searching { tree }) if self.can_search() => self.search = Some(tree),
            (Next::Publish, Line::Published) => self.published = true,
            (_, line) => return Err(format!("{line:?} does not follow here")),
        }
        if !self.looks_again() {
            self.searched = self.checks.len();
        }
        Ok(())
    }
}

/// Read the record in `folder`. There is `None` before its first line is whole. The number is the
/// length of the whole lines: a kill can leave a torn one behind them.
pub(super) fn read(folder: &Path) -> Result<Option<(State, u64)>, String> {
    let path = folder.join(FILE);
    let mut bytes = Vec::new();
    match open_read_only(&path).and_then(|mut file| file.read_to_end(&mut bytes)) {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    }
    let mut state: Option<State> = None;
    let mut length = 0;
    let whole = bytes.split_inclusive(|&b| b == b'\n');
    for (number, text) in whole.filter(|text| text.ends_with(b"\n")).enumerate() {
        let wrong = |why: String| format!("{} line {}: {why}", path.display(), number + 1);
        let line: Line = serde_json::from_slice(text).map_err(|e| wrong(e.to_string()))?;
        match (&mut state, line) {
            (None, Line::Started { v, at, request }) if v == VERSION => {
                state = Some(State::new(at, request));
            }
            (None, Line::Started { v, .. }) => {
                return Err(wrong(format!("version {v} is of a newer Talaria")));
            }
            (None, line) => return Err(wrong(format!("a record cannot start with {line:?}"))),
            (Some(state), line) => state.add(line).map_err(wrong)?,
        }
        length += text.len() as u64;
    }
    Ok(state.map(|state| (state, length)))
}

/// A record that is written to. Its owner holds the join's lock.
pub(super) struct Record {
    file: File,
    pub state: State,
}

impl Record {
    /// Go on with what [`read`] found, or start one for `request`.
    pub fn open(
        folder: &Path,
        found: Option<(State, u64)>,
        request: &JoinRequest,
        now: u64,
    ) -> io::Result<Self> {
        let length = found.as_ref().map_or(0, |(_, length)| *length);
        let file = open_own(
            &folder.join(FILE),
            OpenOptions::new().create(true).append(true),
        )?;
        file.set_len(length)?;
        if let Some((mut state, _)) = found {
            state.request.merges.clone_from(&request.merges);
            return Ok(Self { file, state });
        }
        let mut record = Self {
            file,
            state: State::new(now, request.clone()),
        };
        record.write(&Line::Started {
            v: VERSION,
            at: now,
            request: request.clone(),
        })?;
        sync_dir(folder)?;
        Ok(record)
    }

    fn write(&mut self, line: &Line) -> io::Result<()> {
        let mut text = serde_json::to_vec(line)?;
        text.push(b'\n');
        self.file.write_all(&text)?;
        self.file.sync_all()
    }

    /// Note a step that is done.
    pub fn add(&mut self, line: Line) -> Result<(), String> {
        self.write(&line)
            .map_err(|e| format!("cannot write the join's record: {e}"))?;
        self.state.add(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::join::Failing;
    use std::collections::{BTreeMap, BTreeSet};

    /// The same numbers each time.
    struct Any(u64);
    impl Any {
        fn below(&mut self, limit: usize) -> usize {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            ((mixed ^ (mixed >> 27)) >> 8) as usize % limit
        }
        fn pairs(&mut self, pieces: usize, most: usize) -> Vec<(usize, usize)> {
            let pair = |any: &mut Self| (any.below(pieces), any.below(pieces));
            let pairs: Vec<_> = (0..self.below(most + 1)).map(|_| pair(self)).collect();
            pairs.into_iter().filter(|(one, two)| one < two).collect()
        }
    }

    type Work = BTreeSet<usize>;

    /// Pieces without a repository: what is joined is the set of the pieces it holds.
    #[derive(Clone, Debug, Default)]
    struct World {
        pieces: usize,
        bad: Work,
        /// These fail only together, do not merge, and the later one is built on the earlier one.
        together: Vec<(usize, usize)>,
        clash: Vec<(usize, usize)>,
        built_on: Vec<(usize, usize)>,
        /// The first one fails without the second one.
        needs: Vec<(usize, usize)>,
        /// The second one has the files of the first one too, and not its history.
        copied: Vec<(usize, usize)>,
        /// These add text at the same place of a program. Some checks do not pass with that.
        both: Vec<(usize, usize)>,
        spoils: bool,
        /// These change no file, and some of them have a history that the check does not pass.
        empty: Work,
        told: Work,
        start_fails: bool,
        no_branch: bool,
        /// One of so many answers is the wrong one, and one of so many checks has none. Zero is
        /// none.
        wrong: usize,
        silent: usize,
    }
    impl World {
        fn any(any: &mut Any) -> Self {
            let pieces = 1 + any.below(30);
            let some = |any: &mut Any| -> Work {
                let some = 0..any.below(4);
                some.map(|_| any.below(pieces)).collect()
            };
            // What changes no file cannot make the check fail.
            let (empty, mut together) = (some(any), any.pairs(pieces, 2));
            together.retain(|(one, two)| !empty.contains(one) && !empty.contains(two));
            Self {
                pieces,
                bad: some(any).difference(&empty).copied().collect(),
                together,
                clash: any.pairs(pieces, 6),
                built_on: any.pairs(pieces, 3),
                empty,
                start_fails: any.below(12) == 0,
                ..Self::default()
            }
        }
        /// Some of the pieces need others, before or behind them, and these can need more.
        fn needy(any: &mut Any) -> Self {
            let mut world = Self::any(any);
            if any.below(2) == 0 {
                // Among few of them the record can show which one was needed.
                let pieces = 3 + any.below(3);
                world = Self {
                    pieces,
                    bad: Work::from([any.below(pieces)]),
                    ..Self::default()
                };
            }
            let pair = |any: &mut Any| (any.below(world.pieces), any.below(world.pieces));
            let mut needs: Vec<_> = (0..any.below(6)).map(|_| pair(any)).collect();
            needs.retain(|(one, other)| !world.empty.contains(one) && !world.empty.contains(other));
            Self {
                needs,
                start_fails: false,
                ..world
            }
        }
        /// The pieces in `held` that added text at the same place of a program as this one.
        fn beside(&self, held: &Work, piece: usize) -> Vec<usize> {
            let pairs = self
                .both
                .iter()
                .flat_map(|&(one, two)| [(one, two), (two, one)]);
            let beside = pairs.filter(|(one, other)| *one == piece && held.contains(other));
            beside.map(|(_, other)| other).collect()
        }
        /// What there is with this piece on top of `held`, when it fits.
        fn merged(&self, held: &Work, piece: usize) -> Option<Work> {
            let mut brings = Work::from([piece]);
            for (on, built) in self.built_on.iter().rev() {
                if brings.contains(built) {
                    brings.insert(*on);
                }
            }
            let new: Work = brings.difference(held).copied().collect();
            let across = |one: &usize, two: &usize| held.contains(one) && new.contains(two);
            let clash = |(one, two): &(usize, usize)| across(one, two) || across(two, one);
            (!self.clash.iter().any(clash)).then(|| held.union(&new).copied().collect())
        }
        fn passes(&self, held: &Work) -> bool {
            let both = |(one, two): &(usize, usize)| held.contains(one) && held.contains(two);
            let bad = !self.bad.is_disjoint(held) || !self.told.is_disjoint(held);
            let lacks = |(one, other): &(usize, usize)| held.contains(one) && !held.contains(other);
            let apart = self.together.iter().any(both) || self.needs.iter().any(lacks);
            let mut held_both = self.both.iter().filter(|pair| both(pair));
            let spoilt = self.spoils && held_both.next().is_some();
            !self.start_fails && !bad && !apart && !spoilt
        }
        fn tree(&self, held: &Work) -> String {
            let copied = |piece: &usize| {
                let mut copies = self.copied.iter();
                copies.any(|(one, other)| one == piece && held.contains(other))
            };
            let new = held.difference(&self.empty);
            let new: Vec<_> = new.filter(|&piece| !copied(piece)).collect();
            format!("{new:?}")
        }
        /// The plain way: every piece is checked on top of those that were kept before it.
        fn one_by_one(&self) -> Vec<char> {
            let mut kept = Work::new();
            let mut places = Vec::new();
            for piece in 0..self.pieces {
                let merged = self.merged(&kept, piece);
                places.push(match merged {
                    None => 'c',
                    Some(merged) if !self.passes(&merged) => 'f',
                    Some(merged) => {
                        kept = merged;
                        'l'
                    }
                });
            }
            places
        }
        /// Join it with nothing but the lines of a record, as a file has them.
        fn join(&self, any: &mut Any) -> State {
            let piece = |number: usize| super::super::Piece {
                name: number.to_string(),
                tips: vec![],
            };
            let mut state = State::new(
                0,
                JoinRequest {
                    repo: "repo".into(),
                    start: "[]".into(),
                    pieces: (0..self.pieces).map(piece).collect(),
                    check: Some("check".into()),
                    branch: if self.no_branch { "" } else { "joined" }.into(),
                    find_failing: true,
                    merges: vec![],
                },
            );
            let request = state.request.clone();
            for _ in 0..10_000 {
                if !state.goes_on(&request) {
                    return state;
                }
                let line = match state.next() {
                    Next::Merge(at) => {
                        let old = held(state.commit());
                        let piece = at.to_string();
                        let beside = self.beside(&old, at);
                        let fits = beside.is_empty() || state.both() == Both::Everywhere;
                        let beside = beside.iter().map(usize::to_string).collect();
                        let beside = Clash {
                            file: "main.rs".into(),
                            also_changed_by: beside,
                            changed_at_start: false,
                        };
                        match self.merged(&old, at).filter(|_| fits) {
                            None => Line::SetAside {
                                piece,
                                why: SetAside::NoSharedHistory,
                            },
                            Some(new) => Line::Landed {
                                kept_both: (!beside.also_changed_by.is_empty())
                                    .then_some(beside)
                                    .into_iter()
                                    .collect(),
                                piece,
                                tree: self.tree(&new),
                                merges: (new != old)
                                    .then(|| serde_json::to_string(&new).unwrap())
                                    .into_iter()
                                    .collect(),
                            },
                        }
                    }
                    Next::Check(at) => {
                        let steady = self.wrong + self.silent == 0 && self.told.is_empty();
                        if state.search.is_some() && steady {
                            // Once more for the commit itself is not in what was said.
                            let passed = state.answers(state.tree_with(at)).passed;
                            let again = usize::from(at == self.pieces && passed > 0);
                            assert!(state.checks.len() < state.most_checks() + again);
                        }
                        let wrong = self.wrong > 0 && any.below(self.wrong) == 0;
                        let answers = self.silent == 0 || any.below(self.silent) > 0;
                        let passed = answers && self.passes(&held(state.commit_with(at))) != wrong;
                        Line::CheckFinished(CheckEnd {
                            commit: state.commit_with(at).to_owned(),
                            tree: state.tree_with(at).to_owned(),
                            passed,
                            exit: answers.then_some(i32::from(!passed)),
                            crashed: false,
                            asked: false,
                            ms: 1,
                        })
                    }
                    Next::SetAside(at) => {
                        let (without, with) = (
                            state.answers(state.tree_with(at)),
                            state.answers(state.tree_with(at + 1)),
                        );
                        let clear =
                            without.passed >= without.failed + 2 && with.failed >= with.passed + 2;
                        assert!(clear || at >= self.pieces);
                        Line::SetAside {
                            piece: state.pieces[at].piece.to_string(),
                            why: SetAside::FailsCheck(Failing {
                                without,
                                with,
                                after: 0,
                                built_on: vec![],
                                log: "log".into(),
                                conflicts: vec![],
                            }),
                        }
                    }
                    Next::TakeOut(at) => {
                        let done = &state.pieces[at];
                        Line::SetAside {
                            piece: done.piece.to_string(),
                            why: SetAside::Conflict(done.in_programs()),
                        }
                    }
                    Next::Nothing => Line::Searching { tree: "[]".into() },
                    Next::Publish => Line::Published,
                };
                let line = serde_json::to_string(&line).unwrap();
                state.add(serde_json::from_str(&line).unwrap()).unwrap();
            }
            panic!("it never ends: {self:?}");
        }
    }
    /// The work in a commit, which is the list of it.
    fn held(commit: &str) -> Work {
        serde_json::from_str(commit).unwrap()
    }
    /// The checks up to the end of the search, and those after it.
    fn looks(state: &State) -> (&[CheckEnd], &[CheckEnd]) {
        let again = state.looks_again();
        let searched = if again {
            state.searched
        } else {
            state.checks.len()
        };
        state.checks.split_at(searched)
    }
    /// Where the search has put each piece.
    fn places(state: &State) -> Vec<char> {
        let place = |done: &Done| match done.place {
            Place::Landed => 'l',
            Place::SetAside(SetAside::NoSharedHistory | SetAside::Conflict(_)) => 'c',
            Place::SetAside(_) => 'f',
        };
        let searched = state.pieces.iter().take(state.request.pieces.len());
        searched.map(place).collect()
    }
    /// The checks of the search without the one that only asked again for the commit of the branch.
    fn for_files(state: &State) -> &[CheckEnd] {
        let (search, _) = looks(state);
        let (last, before) = search.split_last().unwrap();
        let other = |one: &CheckEnd| one.tree == last.tree && one.commit != last.commit;
        let again = before.iter().any(|one| one.passed && other(one));
        if again { before } else { search }
    }
    fn runs(checks: &[CheckEnd]) -> BTreeMap<&str, usize> {
        let mut runs = BTreeMap::new();
        for check in checks {
            *runs.entry(check.tree.as_str()).or_default() += 1;
        }
        runs
    }

    #[test]
    fn the_search_finds_what_checking_piece_by_piece_finds() {
        let mut any = Any(1);
        let mut blamed = 0;
        for _ in 0..1500 {
            let world = World::any(&mut any);
            let state = world.join(&mut any);
            let found = places(&state);
            let failing = found.iter().filter(|&&place| place == 'f').count();
            if world.start_fails {
                assert!(!state.published && failing == 0, "{world:?}");
                assert!(state.checks.len() <= 2, "{world:?}");
                continue;
            }
            assert_eq!(found, world.one_by_one(), "{world:?}");
            assert_eq!(state.published, found.contains(&'l'), "{world:?}");
            // Only what a piece was judged by was checked twice.
            let checks = for_files(&state);
            let runs = runs(checks);
            let twice = runs.values().filter(|&&runs| runs == 2).count();
            assert!(runs.values().all(|&runs| runs <= 2) && twice <= 2 * failing);
            let most = 1 + failing * checks_to_find_one(world.pieces);
            assert!(checks.len() <= most, "{} {world:?}", checks.len());
            // Nothing comes back when nothing needs other work, and to see that takes few checks.
            assert_eq!(state.came_back(), [], "{world:?}");
            assert!(looks(&state).1.len() <= failing, "{world:?}");
            blamed += failing;
        }
        assert!(blamed > 500);
    }

    #[test]
    fn two_texts_in_a_program_cost_one_check_at_most_and_never_a_piece() {
        let mut any = Any(5);
        let (mut stayed, mut taken_out) = (0, 0);
        for _ in 0..1500 {
            let world = World::any(&mut any);
            let both = any.pairs(world.pieces, 4);
            let world = World {
                spoils: any.below(2) == 0,
                // Neither has a history of its own that would bring the other.
                built_on: vec![],
                both,
                ..world
            };
            let state = world.join(&mut any);
            // The same work where such text is a conflict from the start.
            let plain = World {
                clash: [&world.clash[..], &world.both].concat(),
                both: vec![],
                ..world.clone()
            };
            let plain = plain.join(&mut any);
            if state.checks[0].passed {
                assert!(state.published && state.checks.len() == 1, "{world:?}");
                assert_eq!(state.not_both, [], "{world:?}");
                stayed += state.kept_both().len();
                continue;
            }
            assert_eq!(places(&state), places(&plain), "{world:?}");
            assert_eq!(state.published, plain.published, "{world:?}");
            assert_eq!(state.kept_both(), [], "{world:?}");
            let more = usize::from(!state.not_both.is_empty());
            assert!(state.checks.len() <= plain.checks.len() + more, "{world:?}");
            taken_out += more;
        }
        assert!(stayed > 100 && taken_out > 100, "{stayed} {taken_out}");
    }

    #[test]
    fn a_branch_is_a_commit_that_the_check_passes_on() {
        let mut any = Any(3);
        let (mut published, mut refused) = (0, 0);
        for _ in 0..1500 {
            let mut world = World::any(&mut any);
            world.told = world.empty.clone();
            let state = world.join(&mut any);
            assert!(
                !state.published || world.passes(&held(state.commit())),
                "{world:?}"
            );
            published += usize::from(state.published);
            refused += usize::from(state.step() == Step::MoreThanFiles);
        }
        assert!(published > 100 && refused > 100, "{published} {refused}");
    }

    #[test]
    fn a_join_without_a_branch_ends_where_another_makes_it() {
        let (mut any, mut published) = (Any(4), 0);
        for _ in 0..300 {
            let mut world = World::any(&mut any);
            let with = world.join(&mut any);
            world.no_branch = true;
            let without = world.join(&mut any);
            assert_eq!(without.commit(), with.commit(), "{world:?}");
            assert_eq!(without.checks.len(), with.checks.len(), "{world:?}");
            let done = without.landed() && without.passed();
            assert_eq!((done, without.published), (with.published, false));
            published += usize::from(with.published);
        }
        assert!(published > 100, "{published}");
    }

    #[test]
    fn one_bad_piece_takes_at_most_what_was_said() {
        for pieces in [1, 2, 3, 4, 5, 16, 17, 30] {
            let mut most = 0;
            for bad in 0..pieces {
                let bad = Work::from([bad]);
                let world = World {
                    pieces,
                    bad,
                    ..World::default()
                };
                most = most.max(world.join(&mut Any(0)).checks.len());
            }
            assert_eq!(most, 1 + checks_to_find_one(pieces), "{pieces}");
        }
        // The first half conflicts with the first one, so there is only the other half to look in.
        for bad in 15..30 {
            let world = World {
                pieces: 30,
                bad: Work::from([bad]),
                clash: (1..15).map(|other| (0, other)).collect(),
                ..World::default()
            };
            let checks = world.join(&mut Any(0)).checks.len();
            assert!(checks <= 1 + checks_to_find_one(16), "{bad}: {checks}");
        }
    }

    #[test]
    fn wrong_answers_end_the_search_and_no_answer_counts_without_a_lead() {
        let mut any = Any(2);
        for _ in 0..1000 {
            let wrong = 2 + any.below(10);
            let world = World {
                wrong,
                ..World::needy(&mut any)
            };
            // Setting a piece aside without a lead of two on both sides fails in there.
            let state = world.join(&mut any);
            let runs = runs(for_files(&state));
            assert!(runs.values().all(|&runs| runs <= 4), "{world:?}");
            if state.published {
                let last = state.answers(state.tree_with(state.pieces.len()));
                assert!(last.passed > last.failed, "{world:?}");
                let here = |check: &CheckEnd| check.passed && check.commit == state.commit();
                assert!(state.checks.iter().any(here), "{world:?}");
            }
            for back in state.came_back() {
                let landed = |done: &&Done| done.piece == back.piece && done.place == Place::Landed;
                let done = state.pieces.iter().find(landed).unwrap();
                let answers = state.answers(&done.tree);
                assert!(answers.passed >= answers.failed + 2, "{world:?}");
            }
        }
    }

    #[test]
    fn work_that_only_needed_other_work_comes_back() {
        let mut any = Any(4);
        let (mut back, mut needed) = (0, 0);
        for _ in 0..1500 {
            let world = World::needy(&mut any);
            let state = world.join(&mut any);
            let landed = |done: &Done| done.place == Place::Landed;
            assert_eq!(
                state.published,
                state.pieces.iter().any(landed),
                "{world:?}"
            );
            if !state.published {
                continue;
            }
            let whole = held(state.commit());
            assert!(world.passes(&whole), "{world:?}");
            let places = places(&state);
            let aside = (0..world.pieces).filter(|&piece| places[piece] == 'f');
            let aside: Vec<usize> = aside.collect();
            let most = 2 * aside.len();
            let again = looks(&state).1.len();
            assert!(again <= most, "{again} {world:?}");
            // What is still set aside does not come in, or fails there too.
            for &piece in aside.iter().filter(|&piece| !whole.contains(piece)) {
                let with = world.merged(&whole, piece);
                let fits = with.is_some_and(|with| world.passes(&with));
                assert!(!fits || again == most, "{piece} {world:?}");
            }
            for CameBack { piece, needed: one } in state.came_back() {
                assert!(aside.contains(&piece) && whole.contains(&piece));
                back += 1;
                // Built on other work, one piece brings more than itself.
                if let (Some(one), true) = (one, world.built_on.is_empty()) {
                    let landed = |done: &&Done| done.piece == piece && landed(done);
                    let done = state.pieces.iter().find(landed).unwrap();
                    let mut without = held(&done.commit);
                    assert!(without.remove(&one) && !world.passes(&without), "{world:?}");
                    needed += 1;
                }
            }
        }
        assert!(back > 200 && needed > 50, "{back} {needed}");
    }

    #[test]
    fn the_second_look_says_what_was_needed_when_only_that_was_new() {
        // The pieces that fail, who needs whom, who came back for what, and how many more checks.
        let one = |piece, needed| CameBack { piece, needed };
        for (pieces, bad, needs, back, checks) in [
            (3, 1, vec![(0, 2)], vec![one(0, Some(2))], 2),
            // Two came behind it, and nobody knows which one it was.
            (4, 1, vec![(0, 2)], vec![one(0, None)], 2),
            // The first one needs the second one, and that needs the last one.
            (
                4,
                2,
                vec![(0, 1), (1, 3)],
                vec![one(1, Some(3)), one(0, Some(1))],
                5,
            ),
            // What stands behind the one that came back is tried before what stands before it.
            (
                5,
                3,
                vec![(0, 1), (1, 4), (2, 4)],
                vec![one(1, Some(4)), one(2, None), one(0, None)],
                7,
            ),
            // Neither of two passes without the other one.
            (5, 3, vec![(1, 2), (2, 1)], vec![], 2),
        ] {
            let world = World {
                pieces,
                bad: Work::from([bad]),
                needs,
                ..World::default()
            };
            let state = world.join(&mut Any(0));
            assert_eq!(state.came_back(), back, "{world:?}");
            assert_eq!(looks(&state).1.len(), checks, "{world:?}");
        }
    }

    #[test]
    fn work_built_on_work_that_comes_back_comes_back_too() {
        // The first piece holds the second one, and that needs the last one.
        for (bad, piece, checks) in [
            // They come in together, which is told once.
            (vec![2], 0, 2),
            // The first one is bad too. It has another try when the second one is in.
            (vec![0, 2], 1, 3),
        ] {
            let world = World {
                pieces: 4,
                bad: bad.into_iter().collect(),
                built_on: vec![(1, 0)],
                needs: vec![(1, 3)],
                ..World::default()
            };
            let state = world.join(&mut Any(0));
            assert_eq!(places(&state), ['f', 'f', 'f', 'l'], "{world:?}");
            let needed = Some(3);
            assert_eq!(state.came_back(), [CameBack { piece, needed }]);
            assert_eq!(looks(&state).1.len(), checks, "{world:?}");
            let whole = (piece..4).filter(|&landed| landed != 2);
            assert_eq!(held(state.commit()), whole.collect(), "{world:?}");
            assert!(state.published && state.all_tried());
        }
    }

    #[test]
    fn work_comes_back_only_on_a_commit_that_has_passed_itself() {
        // The second piece has the files of the first one, so they are known to pass. The first
        // one brings its history along, and a check can read that.
        for (told, back, checks) in [(vec![], 1, 1), (vec![0], 0, 2)] {
            let world = World {
                pieces: 3,
                bad: Work::from([2]),
                needs: vec![(0, 1)],
                copied: vec![(0, 1)],
                told: told.into_iter().collect(),
                ..World::default()
            };
            let state = world.join(&mut Any(0));
            assert_eq!(places(&state), ['f', 'l', 'f']);
            assert!(state.published && world.passes(&held(state.commit())));
            assert_eq!(state.came_back().len(), back, "{world:?}");
            assert_eq!(looks(&state).1.len(), checks, "{world:?}");
        }
    }

    #[test]
    fn a_check_without_an_answer_ends_the_second_look_and_not_the_join() {
        let mut any = Any(5);
        let mut ended = 0;
        for _ in 0..1000 {
            let world = World {
                silent: 2 + any.below(10),
                ..World::needy(&mut any)
            };
            let state = world.join(&mut any);
            let whole = held(state.commit());
            assert!(!state.published || world.passes(&whole), "{world:?}");
            let again = looks(&state).1;
            if let Some(silent) = again.iter().position(|check| !check.answered()) {
                assert!(state.published && silent + 1 == again.len(), "{world:?}");
                ended += 1;
            }
        }
        assert!(ended > 50, "{ended}");
    }
}
