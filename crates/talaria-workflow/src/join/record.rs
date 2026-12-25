//! The record of one join: a line for each finished step, in the order the steps come.
//!
//! The lines alone say what comes next, so a join that was killed goes on behind the last one.

use super::{
    pieces::{JoinRequest, Place, SetAside},
    search::{self, Answers, Step, checks_to_find_one},
};
use crate::{
    runner::files::sync_dir,
    untrusted_file::{open_own, open_read_only},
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
    },
    /// The piece that is next, or one that landed and that the check fails with. The pieces
    /// behind that are merged again.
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
        let none = matches!(self.exit, None | Some(126 | 127 | 129..=131 | 137 | 143));
        self.crashed || !(self.asked || none)
    }
}

/// The step that comes next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Next {
    Merge(usize),
    /// Check the result of this many pieces.
    Check(usize),
    /// Set aside a piece that landed, because the check fails with it.
    SetAside(usize),
    Publish,
    Nothing,
}

/// A piece that is done.
#[derive(Debug)]
pub(super) struct Done {
    pub place: Place,
    pub merges: Vec<String>,
    /// The commit the join had come to with it, and the files of that.
    pub commit: String,
    pub tree: String,
}

/// What the lines of a record add up to.
#[derive(Debug)]
pub(super) struct State {
    pub request: JoinRequest,
    pub at: u64,
    pub pieces: Vec<Done>,
    pub check_process: Option<u32>,
    /// Every check that ended.
    pub checks: Vec<CheckEnd>,
    /// The tree of the start, when the join looks for the pieces that make the check fail.
    pub search: Option<String>,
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

    /// How many checks a search has come to at most when the next piece that fails is found and
    /// the rest is checked.
    pub fn most_checks(&self) -> usize {
        let count = |is: fn(&Place) -> bool| self.pieces.iter().filter(|p| is(&p.place)).count();
        let found = count(|place| matches!(place, Place::SetAside(SetAside::FailsCheck(_))));
        let joined = found + count(|place| *place == Place::Landed);
        let more = self.answers(self.tree_with(self.pieces.len())).failed > 0;
        1 + (found + usize::from(more)) * checks_to_find_one(joined)
    }

    pub fn landed(&self) -> bool {
        let mut pieces = self.pieces.iter();
        pieces.any(|piece| piece.place == Place::Landed)
    }

    /// Whether what is merged can be used: the check passed on it, or there is none.
    pub fn passed(&self) -> bool {
        match (&self.request.check, &self.search) {
            (None, _) => true,
            (_, None) => self.checks.last().is_some_and(|check| check.passed),
            _ => self.step() == Step::Passes,
        }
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
        if self.pieces.len() < self.request.pieces.len() {
            return Next::Merge(self.pieces.len());
        }
        if !self.landed() || self.published {
            return Next::Nothing;
        }
        match (self.search.is_some(), self.checks.last()) {
            // Without a branch to make, the commit is the result.
            _ if self.passed() && self.request.branch.is_empty() => Next::Nothing,
            _ if self.passed() => Next::Publish,
            (false, None) => Next::Check(self.pieces.len()),
            (false, Some(_)) => Next::Nothing,
            (true, _) => match self.step() {
                Step::Check(pieces) => Next::Check(pieces),
                Step::Blame(piece) => Next::SetAside(piece),
                _ => Next::Nothing,
            },
        }
    }

    /// Take a line in, when it is of the step that comes next.
    fn add(&mut self, line: Line) -> Result<(), String> {
        let named = |at: usize, piece: &str| piece == self.request.pieces[at].name;
        match (self.next(), line) {
            (
                Next::Merge(at),
                Line::Landed {
                    piece,
                    merges,
                    tree,
                },
            ) if named(at, &piece) => self.pieces.push(Done {
                place: Place::Landed,
                commit: merges
                    .last()
                    .map_or_else(|| self.commit().to_owned(), Clone::clone),
                merges,
                tree,
            }),
            (Next::Merge(at) | Next::SetAside(at), Line::SetAside { piece, why })
                if named(at, &piece) =>
            {
                self.pieces.truncate(at);
                self.pieces.push(Done {
                    place: Place::SetAside(why),
                    merges: Vec::new(),
                    commit: self.commit().to_owned(),
                    tree: self.tree_with(at).to_owned(),
                });
            }
            (Next::Check(_), Line::CheckStarted { process }) => self.check_process = Some(process),
            (Next::Check(_), Line::CheckFinished(check)) => self.checks.push(check),
            (_, Line::Searching { tree }) if self.can_search() => self.search = Some(tree),
            (Next::Publish, Line::Published) => self.published = true,
            (_, line) => return Err(format!("{line:?} does not follow here")),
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
        if let Some((state, _)) = found {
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
    #[derive(Debug, Default)]
    struct World {
        pieces: usize,
        bad: Work,
        /// These fail only together, do not merge, and the later one is built on the earlier one.
        together: Vec<(usize, usize)>,
        clash: Vec<(usize, usize)>,
        built_on: Vec<(usize, usize)>,
        /// These change no file, and some of them have a history that the check does not pass.
        empty: Work,
        told: Work,
        start_fails: bool,
        no_branch: bool,
        /// One of so many answers is the wrong one. Zero is none.
        wrong: usize,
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
                told: Work::new(),
                start_fails: any.below(12) == 0,
                no_branch: false,
                wrong: 0,
            }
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
            !self.start_fails && !bad && !self.together.iter().any(both)
        }
        fn tree(&self, held: &Work) -> String {
            format!("{:?}", held.difference(&self.empty).collect::<Vec<_>>())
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
                },
            );
            let request = state.request.clone();
            // The commit is the list of the work in it.
            let held = |commit: &str| -> Work { serde_json::from_str(commit).unwrap() };
            for _ in 0..10_000 {
                if !state.goes_on(&request) {
                    return state;
                }
                let line = match state.next() {
                    Next::Merge(at) => {
                        let old = held(state.commit());
                        let piece = at.to_string();
                        match self.merged(&old, at) {
                            None => Line::SetAside {
                                piece,
                                why: SetAside::NoSharedHistory,
                            },
                            Some(new) => Line::Landed {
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
                        let steady = self.wrong == 0 && self.told.is_empty();
                        if state.search.is_some() && steady {
                            // Once more for the commit itself is not in what was said.
                            let passed = state.answers(state.tree_with(at)).passed;
                            let again = usize::from(at == self.pieces && passed > 0);
                            assert!(state.checks.len() < state.most_checks() + again);
                        }
                        let wrong = self.wrong > 0 && any.below(self.wrong) == 0;
                        let passed = self.passes(&held(state.commit_with(at))) != wrong;
                        Line::CheckFinished(CheckEnd {
                            commit: state.commit_with(at).to_owned(),
                            tree: state.tree_with(at).to_owned(),
                            passed,
                            exit: Some(i32::from(!passed)),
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
                        assert!(
                            without.passed >= without.failed + 2 && with.failed >= with.passed + 2
                        );
                        Line::SetAside {
                            piece: at.to_string(),
                            why: SetAside::FailsCheck(Failing {
                                without,
                                with,
                                after: 0,
                                built_on: vec![],
                                log: "log".into(),
                            }),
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
    fn places(state: &State) -> Vec<char> {
        let place = |done: &Done| match done.place {
            Place::Landed => 'l',
            Place::SetAside(SetAside::NoSharedHistory) => 'c',
            Place::SetAside(_) => 'f',
        };
        state.pieces.iter().map(place).collect()
    }
    /// The checks without the one that only asked again for the commit of the branch.
    fn for_files(state: &State) -> &[CheckEnd] {
        let (last, before) = state.checks.split_last().unwrap();
        let other = |one: &CheckEnd| one.tree == last.tree && one.commit != last.commit;
        let again = before.iter().any(|one| one.passed && other(one));
        if again { before } else { &state.checks }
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
            blamed += failing;
        }
        assert!(blamed > 500);
    }

    #[test]
    fn a_branch_is_a_commit_that_the_check_passes_on() {
        let mut any = Any(3);
        let (mut published, mut refused) = (0, 0);
        for _ in 0..1500 {
            let mut world = World::any(&mut any);
            world.told = world.empty.clone();
            let state = world.join(&mut any);
            let whole: Work = serde_json::from_str(state.commit()).unwrap();
            assert!(!state.published || world.passes(&whole), "{world:?}");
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
                ..World::any(&mut any)
            };
            // Setting a piece aside without a lead of two on both sides fails in there.
            let state = world.join(&mut any);
            let runs = runs(for_files(&state));
            assert!(runs.values().all(|&runs| runs <= 4), "{world:?}");
            if state.published {
                let last = state.answers(state.tree_with(world.pieces));
                assert!(last.passed > last.failed, "{world:?}");
                let here = |check: &CheckEnd| check.passed && check.commit == state.commit();
                assert!(state.checks.iter().any(here), "{world:?}");
            }
        }
    }
}
