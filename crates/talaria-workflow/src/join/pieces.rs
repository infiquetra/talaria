//! Join pieces of work into one checked branch.
//!
//! The caller names a start commit and the pieces in order. Each piece is merged with a real merge
//! commit in a folder that belongs to the join alone, so the commits of the pieces keep their ids
//! and "landed" can be proven. A piece that conflicts is set aside whole. The check runs on the
//! result, and only a result that passed becomes a branch. When it fails, the join can look for the
//! pieces that make it fail, set them aside too and join the rest.
//!
//! Every finished step is a line in the join's own record. The same request with the same record
//! folder goes on behind the last line, also after a kill.

use super::{
    check::{self, Ended},
    record::{self, CheckEnd, Done, Line, Next, Record, State},
    search::{Answers, Step},
    select::added,
};
use crate::{
    runner::files::{now_ms, private_dir},
    untrusted_file::{InTheWay, in_the_way, open_own},
    worktree::{
        CheckFolder, Conflict, JoinFolder, Merge, Unchanged, branch_name, branch_tip, different,
        different_since, independent, merge_program, no_commit, rev_list, settled, tree_of,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::{File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

/// Work that is joined as a whole or not at all.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    pub name: String,
    /// Full commit ids. Each brings the commits it is built on.
    pub tips: Vec<String>,
}

/// What to join. A record folder belongs to one request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinRequest {
    /// A checkout of the repository. Its files, index and branches are left alone.
    pub repo: PathBuf,
    /// The full id of the commit the joined branch starts from.
    pub start: String,
    /// In the order to merge them.
    pub pieces: Vec<Piece>,
    /// A shell command that has to succeed on the result. It runs code from the pieces.
    pub check: Option<String>,
    /// The branch to create. One that exists is never moved. When it is empty, the join ends with
    /// its commit, which no branch holds.
    pub branch: String,
    /// When the check fails, look for the pieces that make it fail, set them aside and join the
    /// rest. That runs the check many more times. A join whose check failed goes on with it.
    #[serde(default)]
    pub find_failing: bool,
    /// Commits that Talaria made to put work together for one of the pieces to start from. A
    /// conflict names nobody for what is still as it is there. The record leaves them out, so a
    /// join that began without them goes on with them.
    #[serde(skip)]
    pub merges: Vec<String>,
}

impl JoinRequest {
    /// Whether `other` joins the same into the same branch. Looking for pieces that make the check
    /// fail comes on top of that, and who is named for a conflict is no part of it.
    pub(super) fn same_work(&self, other: &Self) -> bool {
        *other
            == Self {
                find_failing: other.find_failing,
                merges: other.merges.clone(),
                ..self.clone()
            }
    }

    /// Whether that is so but for the order of the pieces.
    pub(super) fn same_pieces(&self, other: &Self) -> bool {
        let [one, other] = [self, other].map(|request| {
            let mut request = request.clone();
            request.pieces.sort_by(|a, b| a.name.cmp(&b.name));
            request
        });
        one.same_work(&other)
    }
}

/// A file two sides changed, under a name one of them has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clash {
    pub file: String,
    /// The joined pieces that changed it too, also under another name. It names the piece itself
    /// when its own tips do not fit together.
    pub also_changed_by: Vec<String>,
    /// Whether it was changed on the way to the start commit, which the piece does not have.
    pub changed_at_start: bool,
}

/// Why a piece is not in the result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetAside {
    Conflict(Vec<Clash>),
    /// A tip has no commit in common with the start commit.
    NoSharedHistory,
    FailsCheck(Failing),
}

/// A piece the check passes without and fails with. It can be fine by itself, and fail only
/// together with one that was joined before it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failing {
    /// The answers on what was joined before it, and with it on top. In both, one leads by two.
    pub without: Answers,
    pub with: Answers,
    /// How many pieces were joined before it.
    pub after: usize,
    /// The pieces that were set aside too and that it brings work of. The record does not have them:
    /// work that holds that of others is joined first, so only the end tells.
    #[serde(skip)]
    pub built_on: Vec<String>,
    /// What the check printed when it failed with it. In the record it is a name in that folder.
    pub log: PathBuf,
    /// Why the check did not run on it when it was tried again. The record has that apart.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<Clash>,
}

/// Text that a piece added at the same place of these files as other work did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptBoth {
    pub piece: usize,
    pub files: Vec<Clash>,
}

/// Where a piece is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Every tip is part of the joined commit.
    Landed,
    SetAside(SetAside),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckResult {
    pub passed: bool,
    /// `None` when a signal ended the check.
    pub exit: Option<i32>,
    /// Whether it was ended because it wanted to ask something on the terminal.
    pub asked: bool,
    /// What it printed.
    pub log: PathBuf,
    pub took: Duration,
    /// Whether it says anything about the files it ran on. It does not when it could not be run or
    /// find a command, was ended by a signal that is no crash, or wanted to ask something.
    pub answered: bool,
}

/// What looking for the pieces that make the check fail came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Search {
    pub end: SearchEnd,
    /// How often the check ran for this join, with the first time.
    pub checks: usize,
    /// How many times it gave both answers for the same files. It is not reliable then.
    pub unsteady: usize,
    /// Whether the check decided for every piece that is set aside for it, also on top of all
    /// that was joined. It does not when the checks for that ran out, or one had no answer.
    pub all_tried: bool,
}

/// A piece the search had set aside, and with which the check passes on top of the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CameBack {
    pub piece: usize,
    /// The one other piece that was joined since the check had failed with it. `None` when there
    /// are more of them, so that nobody knows which one it needed.
    pub needed: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchEnd {
    /// The check passes on what is left, or nothing is left.
    Found,
    /// It fails on the start commit too, so it tells nothing about the pieces.
    StartFails,
    /// It gave these answers for the same files.
    NoLead(Answers),
    /// It passed on these files, and failed on the commit with them that was to be the branch.
    MoreThanFiles,
    /// The last check did not come to an answer. The same request goes on with it.
    NoAnswer,
}

/// A check that has started.
#[derive(Clone, Copy, Debug)]
pub struct Checking<'a> {
    pub log: &'a Path,
    /// Its number in a search, and that of the last one if no more work fails than is known.
    pub search: Option<(usize, usize)>,
    /// Why it does not run in the usual folder.
    pub note: Option<&'a str>,
    /// Whether it runs again, because it failed on programs with the text of several pieces at the
    /// same place. They count as conflicts now.
    pub again: bool,
}

/// How a join ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Joined {
    /// One for each piece of the request, in its order.
    pub pieces: Vec<Place>,
    pub commit: String,
    /// The check that decided. `None` when none was asked for, or no piece landed.
    pub check: Option<CheckResult>,
    /// `None` when nobody looked for pieces that make the check fail.
    pub search: Option<Search>,
    /// In the order they came back in.
    pub came_back: Vec<CameBack>,
    /// The pieces that landed so, in the order they were merged. The result has both texts, one
    /// after the other.
    pub kept_both: Vec<KeptBoth>,
    /// Those that had landed so in programs, before the check failed with that.
    pub not_both: Vec<KeptBoth>,
    /// `None` when the check failed, or no piece landed.
    pub branch: Option<String>,
    /// The join's folder, when it is still there: after a failed check, for looking at it, or
    /// when it could not be removed.
    pub folder: Option<PathBuf>,
    /// What stands in the place of the join's folder and is not the join's. It was left alone.
    pub left_alone: Option<String>,
}

/// Why there is no result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotJoined {
    /// Something has to change before this request can be joined.
    Refused(String),
    /// The caller stopped it. The same request goes on from here.
    Stopped,
    Failed(String),
}
impl From<InTheWay> for NotJoined {
    fn from(found: InTheWay) -> Self {
        Self::Refused(found.to_string())
    }
}
impl From<Unchanged> for NotJoined {
    fn from(why: Unchanged) -> Self {
        match why {
            Unchanged::InTheWay(found) => found.into(),
            Unchanged::Failed(why) => Self::Failed(why),
        }
    }
}

/// Join `request`, with everything the join keeps in the folder `records`. That is its real path:
/// a link on the way there or in it is refused, also when the check puts it there.
///
/// It takes a lock of its own there and none on a workflow run. The work is done on a thread that
/// may block. When the request asks to look for pieces that make the check fail, that is done as
/// well, also for a join whose check has failed before. A search that was begun goes on, whether the
/// request asks for it or not. It stops when `stop` is cancelled or the future is dropped, and then ends the check
/// with everything the check started. `checking` is told of each check that has started.
pub async fn join_pieces(
    request: JoinRequest,
    records: PathBuf,
    stop: CancellationToken,
    checking: impl FnMut(Checking<'_>) + Send + 'static,
) -> Result<Joined, NotJoined> {
    let stop = stop.child_token();
    let _dropped = stop.clone().drop_guard();
    let work = tokio::task::spawn_blocking(move || {
        run(&request, &records, &stop, checking).map_err(|error| match error {
            // Ctrl+C in a terminal also ends the git command that looks at something, and its
            // failure can be seen before the token.
            NotJoined::Failed(_) if cancelled_soon(&stop) => NotJoined::Stopped,
            error => error,
        })
    });
    work.await
        .unwrap_or_else(|e| Err(NotJoined::Failed(format!("the join broke off: {e}"))))
}

fn cancelled_soon(stop: &CancellationToken) -> bool {
    (0..10).any(|_| {
        let cancelled = stop.is_cancelled();
        if !cancelled {
            std::thread::sleep(Duration::from_millis(10));
        }
        cancelled
    })
}

/// The names a join uses in its record folder, beside the record.
const LOCK: &str = "join.lock";
/// The folder that the check runs in, and the one where the work is merged before that.
const CHECKOUT: &str = "checkout";
const MERGING: &str = "merging";
/// The log of the check with this number, counted from zero.
fn log_name(number: usize) -> String {
    match number {
        0 => "check.log".into(),
        _ => format!("check-{}.log", number + 1),
    }
}

/// Refuse when something in the folder `records` is not what a join makes there. The check runs
/// code that agents wrote, and people move folders and leave links. `checks` have ended.
pub(super) fn look(records: &Path, checks: usize) -> Result<(), NotJoined> {
    let folders = [
        records.to_owned(),
        records.join(CHECKOUT),
        records.join(MERGING),
    ];
    let files = [LOCK, record::FILE, &log_name(checks)].map(|name| records.join(name));
    let folders = folders.iter().map(|path| (path, true));
    for (path, folder) in folders.chain(files.iter().map(|path| (path, false))) {
        let found = in_the_way(path, folder);
        if let Some(found) = found
            .map_err(|e| NotJoined::Failed(format!("cannot look at {}: {e}", path.display())))?
        {
            return Err(found.into());
        }
    }
    Ok(())
}

/// The lock on a join's folder. Git inherits it, so closing it would not be enough.
struct Lock(File);
impl Lock {
    fn take(records: &Path) -> Result<Self, NotJoined> {
        let failed = |e: io::Error| {
            NotJoined::Failed(format!(
                "cannot lock the join in {}: {e}",
                records.display()
            ))
        };
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        let file = open_own(&records.join(LOCK), &mut options).map_err(failed)?;
        match file.try_lock() {
            Ok(()) => Ok(Self(file)),
            Err(TryLockError::Error(e)) => Err(failed(e)),
            Err(TryLockError::WouldBlock) => Err(NotJoined::Refused(format!(
                "another join is at work in {}, or a Git command of a killed join still runs there",
                records.display(),
            ))),
        }
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// What still works on the join in `records`, if anything does: another join, or a Git command of
/// one that was killed. A check that was left behind is ended by whoever goes on.
pub(crate) fn busy(records: &Path) -> Option<String> {
    match records.is_dir().then(|| Lock::take(records)) {
        Some(Err(NotJoined::Refused(why))) => Some(why),
        _ => None,
    }
}

fn run(
    request: &JoinRequest,
    records: &Path,
    stop: &CancellationToken,
    mut checking: impl FnMut(Checking<'_>),
) -> Result<Joined, NotJoined> {
    let failed = NotJoined::Failed;
    let cannot = |e: io::Error| NotJoined::Failed(format!("cannot use {}: {e}", records.display()));
    let records = &std::path::absolute(records).map_err(cannot)?;
    look(records, 0)?;
    let fresh = !records.exists();
    if fresh {
        // What is refused leaves nothing behind.
        possible(request, None)?;
    }
    private_dir(records).map_err(cannot)?;
    let lock = Lock::take(records)?;
    let found = record::read(records).map_err(failed)?;
    let state = found.as_ref().map(|(state, _)| state);
    if state.is_some_and(|state| !state.request.same_work(request)) {
        return Err(NotJoined::Refused(format!(
            "{} holds the record of another join",
            records.display()
        )));
    }
    if !fresh && state.is_none_or(|state| state.goes_on(request)) {
        possible(request, state)?;
        if let Some(state) = state {
            let gone = no_commit(&request.repo, &[state.commit()]).map_err(failed)?;
            if let Some(why) = gone {
                return Err(NotJoined::Refused(format!(
                    "the last merge of this join is gone ({why}); remove {} to start over",
                    records.display()
                )));
            }
        }
    }
    let now = (now_ms() / 1000).unsigned_abs();
    let at = state.map_or(now, |state| state.at);
    let folder =
        JoinFolder::new(&request.repo, &records.join(MERGING), &lock.0, at).map_err(failed)?;
    let mut checked = CheckFolder::new(&request.repo, records, CHECKOUT, &lock.0);
    let mut record = Record::open(records, found, request, now).map_err(cannot)?;
    // The commit whose files are in the folder, with nothing else there.
    let mut holds = None;
    let mut changes = Changes::new();
    let worked = record.state.goes_on(request);
    let mut unanswered = false;
    while !unanswered && record.state.goes_on(request) {
        if stop.is_cancelled() {
            return Err(NotJoined::Stopped);
        }
        let number = record.state.checks.len();
        look(records, number)?;
        let next = record.state.next();
        let commit = match next {
            Next::Merge(_) => Some(record.state.commit()),
            Next::Check(pieces) => Some(record.state.commit_with(pieces)),
            _ => None,
        };
        if let (Next::Check(_), Some(commit)) = (next, commit) {
            // There is no need for two copies of the project at once.
            folder.remove()?;
            holds = None;
            checked.make(commit)?;
        } else if let Some(commit) = commit
            && holds.as_deref() != Some(commit)
        {
            folder.make(commit)?;
            holds = Some(commit.to_owned());
        }
        let line = match (next, &request.check) {
            (Next::Merge(piece), _) => {
                let line = merge(&folder, &record.state, &mut changes, piece)?;
                if let Line::Landed { merges, .. } = &line {
                    holds = merges.last().cloned().or(holds);
                }
                line
            }
            (Next::Check(pieces), Some(check)) => {
                let commit = record.state.commit_with(pieces).to_owned();
                let tree = record.state.tree_with(pieces).to_owned();
                let search = record.state.search.as_ref();
                let search = search.map(|_| record.state.most_checks().max(number + 1));
                let search = search.map(|most| (number + 1, most));
                let again = search.is_none() && number > 0;
                let (log, started) = (records.join(log_name(number)), Instant::now());
                let group = checked.group_note().map_err(failed)?;
                let started_in = |process| {
                    group.write(process)?;
                    record.add(Line::CheckStarted { process })?;
                    let note = checked.note();
                    checking(Checking {
                        log: &log,
                        search,
                        note,
                        again,
                    });
                    Ok(())
                };
                let (place, held, mark) = (checked.path(), checked.held(), checked.mark());
                let ended = check::run(check, place, &log, held, mark, stop, started_in);
                checked.let_go();
                let status = match ended.map_err(failed)? {
                    Ended::Itself(status) => Some(status),
                    Ended::Asking => None,
                    Ended::Stopped => return Err(NotJoined::Stopped),
                };
                look(records, number)?;
                let end = CheckEnd {
                    commit,
                    tree,
                    passed: status.is_some_and(|status| status.success()),
                    exit: status.and_then(|status| status.code()),
                    crashed: status.is_some_and(check::crashed),
                    asked: status.is_none(),
                    ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                };
                // While it tries again what was set aside, that only ends the tries.
                let looks = record.state.search.is_some() && !record.state.looks_again();
                unanswered = looks && !end.answered();
                Line::CheckFinished(end)
            }
            (Next::SetAside(at), _) => set_aside(&record.state, at),
            (Next::TakeOut(at), _) => take_out(&record.state, at),
            (Next::Nothing, _) => Line::Searching {
                tree: tree_of(&request.repo, &request.start).map_err(failed)?,
            },
            _ => {
                publish(&folder, &record.state)?;
                Line::Published
            }
        };
        record.add(line).map_err(failed)?;
    }
    let _ = folder.remove();
    result(&record.state, &mut checked, records, worked)
}

/// How the join ended. Its folder is removed unless a check that failed decided that. `worked` says
/// whether anything was done in it now.
fn result(
    state: &State,
    folder: &mut CheckFolder<'_>,
    records: &Path,
    worked: bool,
) -> Result<Joined, NotJoined> {
    let search = state.search.as_ref().map(|_| match state.step() {
        Step::StartFails => SearchEnd::StartFails,
        Step::NoLead(answers) => SearchEnd::NoLead(answers),
        Step::MoreThanFiles => SearchEnd::MoreThanFiles,
        Step::Check(_) => SearchEnd::NoAnswer,
        _ => SearchEnd::Found,
    });
    if !worked {
        folder.find();
    }
    // The last one, unless what is left had passed before it.
    let decided = |check: &CheckEnd| {
        search != Some(SearchEnd::Found) || (check.passed && check.commit == state.commit())
    };
    let check = state.checks.iter().enumerate().filter(|_| state.landed());
    let check = check.rev().find(|(_, check)| decided(check));
    // It stays for a look at all that was joined, and not at what a search checked last.
    let (left, left_alone) = if check.is_some_and(|(_, check)| !check.passed) {
        if worked && search.is_some() {
            let _ = folder.make(state.commit());
        }
        (folder.path().exists(), None)
    } else {
        match folder.remove() {
            Ok(()) => (false, None),
            Err(Unchanged::InTheWay(found)) => (false, Some(found)),
            Err(Unchanged::Failed(_)) => (true, None),
        }
    };
    let mut trees: Vec<&str> = state.checks.iter().map(|check| &*check.tree).collect();
    trees.sort_unstable();
    trees.dedup();
    trees.retain(|tree| state.answers(tree).both());
    Ok(Joined {
        pieces: places(state, records).map_err(NotJoined::Failed)?,
        check: check.map(|(number, check)| CheckResult {
            passed: check.passed,
            exit: check.exit,
            asked: check.asked,
            log: records.join(log_name(number)),
            took: Duration::from_millis(check.ms),
            answered: check.answered(),
        }),
        search: search.map(|end| Search {
            end,
            checks: state.checks.len(),
            unsteady: trees.len(),
            all_tried: state.all_tried(),
        }),
        came_back: state.came_back(),
        kept_both: state.kept_both(),
        not_both: state.not_both.clone(),
        branch: state.published.then(|| state.request.branch.clone()),
        folder: left.then(|| folder.path().to_owned()),
        left_alone: left_alone.map(|found| format!("{} is {}", found.path.display(), found.what)),
        commit: state.commit().to_owned(),
    })
}

/// Refuse what cannot be joined before anything is made.
fn possible(request: &JoinRequest, state: Option<&State>) -> Result<(), NotJoined> {
    let (refused, failed) = (NotJoined::Refused, NotJoined::Failed);
    let refuse = |why: Option<String>| why.map_or(Ok(()), |why| Err(refused(why)));
    let repo = request.repo.as_path();
    let tips = request.pieces.iter().flat_map(|piece| &piece.tips);
    let commits: Vec<&str> = [&request.start]
        .into_iter()
        .chain(tips)
        .map(String::as_str)
        .collect();
    refuse(no_commit(repo, &commits).map_err(failed)?)?;
    let branch = &request.branch;
    if !branch.is_empty() && !branch_name(repo, branch).map_err(failed)? {
        return Err(refused(format!("{branch} is not a name for a branch")));
    }
    if let Some(tip) = branch_tip(repo, branch).map_err(failed)? {
        // A kill can come between creating the branch and noting it.
        if !state.is_some_and(|state| state.next() == Next::Publish && state.commit() == tip) {
            return Err(refused(taken(branch, &tip)));
        }
    }
    refuse(merge_program(repo).map_err(failed)?)
}

fn taken(branch: &str, tip: &str) -> String {
    format!(
        "branch {branch} exists already, at {tip}, and a join never moves a branch. Rename or delete it, then give the same command again"
    )
}

/// What each tip that was joined changed itself, as far as a conflict made somebody ask.
type Changes = HashMap<String, HashSet<Vec<u8>>>;

/// Merge every tip of a piece, or none.
fn merge(
    folder: &JoinFolder,
    state: &State,
    changes: &mut Changes,
    number: usize,
) -> Result<Line, Unchanged> {
    let piece = &state.request.pieces[number];
    let name = piece.name.clone();
    let message = format!("Join {}", name.replace(char::is_control, " "));
    let mut merges: Vec<String> = Vec::new();
    let mut kept_both = Vec::new();
    for tip in &piece.tips {
        let at = merges.last().map_or(state.commit(), |last| last).to_owned();
        let merged = folder.merge(&at, tip, &message, state.both());
        let why = match merged.map_err(|error| match error {
            Unchanged::Failed(why) => Unchanged::Failed(format!("{name}: {why}")),
            error => error,
        })? {
            Merge::At { commit, both } => {
                if !both.is_empty() {
                    kept_both.extend(clashes(&state.request, changes, &at, tip, both)?);
                }
                merges.extend((commit != at).then_some(commit));
                continue;
            }
            Merge::Unrelated => SetAside::NoSharedHistory,
            Merge::Conflict(files) => {
                SetAside::Conflict(clashes(&state.request, changes, &at, tip, files)?)
            }
        };
        if !merges.is_empty() {
            folder.back_to(state.commit())?;
        }
        return Ok(Line::SetAside { piece: name, why });
    }
    let commit = merges.last().map_or(state.commit(), |last| last);
    Ok(Line::Landed {
        piece: name,
        tree: tree_of(&state.request.repo, commit)?,
        merges,
        kept_both,
    })
}

/// Set the piece aside that is at the place `at` of those that are done, for the check.
fn set_aside(state: &State, at: usize) -> Line {
    let before = state.pieces[..at].iter();
    let with = state.tree_with(at + 1);
    // A search ends with an answer that leads by two, so the last run failed.
    let log = state.checks.iter().rposition(|check| check.tree == with);
    Line::SetAside {
        piece: state.request.pieces[state.pieces[at].piece].name.clone(),
        why: SetAside::FailsCheck(Failing {
            without: state.answers(state.tree_with(at)),
            with: state.answers(with),
            after: before.filter(|done| done.place == Place::Landed).count(),
            built_on: Vec::new(),
            log: log_name(log.unwrap_or_default()).into(),
            conflicts: Vec::new(),
        }),
    }
}

/// Set the piece aside that is at the place `at` of those that are done, as if both texts could not
/// stay in a program.
fn take_out(state: &State, at: usize) -> Line {
    let done = &state.pieces[at];
    Line::SetAside {
        piece: state.request.pieces[done.piece].name.clone(),
        why: SetAside::Conflict(done.in_programs()),
    }
}

/// Say for each file which pieces changed it that are in the commit `at`, and whether the start did.
/// `tip` did not fit there. Tips of its own piece can be in it.
fn clashes(
    request: &JoinRequest,
    changes: &mut Changes,
    at: &str,
    tip: &str,
    files: Vec<Conflict>,
) -> Result<Vec<Clash>, String> {
    let (repo, start) = (request.repo.as_path(), request.start.as_str());
    let there = added(repo, &[at], start)?;
    let pieces = request.pieces.iter().map(|piece| {
        let tips = piece.tips.iter().filter(|tip| there.contains(*tip));
        (&piece.name, tips.collect::<Vec<_>>())
    });
    let pieces: Vec<(&String, Vec<&String>)> = pieces.collect();
    // The lists are read once and whole: there can be very many files.
    for tip in pieces.iter().flat_map(|(_, tips)| tips) {
        if !changes.contains_key(*tip) {
            changes.insert((*tip).clone(), own_changes(request, tip)?);
        }
    }
    let at_start = different_since(repo, tip, start)?;
    let clash = |Conflict { file, names }: Conflict| {
        let in_one = |list: &HashSet<Vec<u8>>| names.iter().any(|name| list.contains(name));
        let by = pieces
            .iter()
            .filter(|(_, tips)| tips.iter().any(|tip| in_one(&changes[*tip])));
        Clash {
            file: String::from_utf8_lossy(&file).into_owned(),
            also_changed_by: by.map(|(name, _)| (*name).clone()).collect(),
            changed_at_start: in_one(&at_start),
        }
    };
    Ok(files.into_iter().map(clash).collect())
}

/// What `tip` changed since the start, without what it has from the pieces it is built on or from a
/// merge of them that Talaria made.
fn own_changes(request: &JoinRequest, tip: &str) -> Result<HashSet<Vec<u8>>, String> {
    let (repo, start) = (request.repo.as_path(), request.start.as_str());
    let mut own = different_since(repo, start, tip)?;
    let holds = added(repo, &[tip], start)?;
    let tips = request.pieces.iter().flat_map(|piece| &piece.tips);
    let below = tips.filter(|one| *one != tip).chain(&request.merges);
    let below: Vec<&str> = below
        .filter(|one| holds.contains(*one))
        .map(String::as_str)
        .collect();
    if below.is_empty() {
        return Ok(own);
    }
    let all = own.clone();
    // Whoever puts back what an earlier one of them had has changed the file.
    for newest in independent(repo, &below)? {
        let since = different(repo, &newest, tip)?;
        own.retain(|file| since.contains(file));
    }
    if own.len() < all.len() {
        // The file is as it was, and somebody has decided all the same that it stays so.
        let decided = settled(repo, tip, &[&below[..], &[start]].concat())?;
        own.extend(decided.into_iter().filter(|file| all.contains(file)));
    }
    Ok(own)
}

/// Create the branch, once it is certain that everything that landed is part of it.
fn publish(folder: &JoinFolder, state: &State) -> Result<(), NotJoined> {
    let request = &state.request;
    let landed = state.pieces.iter();
    let landed = landed.filter(|done| done.place == Place::Landed);
    for piece in landed.map(|done| &request.pieces[done.piece]) {
        if !is_in(request, piece, state.commit()).map_err(NotJoined::Failed)? {
            return Err(NotJoined::Failed(format!(
                "{} was merged and is not part of the joined commit {}",
                piece.name,
                state.commit()
            )));
        }
    }
    let there = folder.create_branch(&request.branch, state.commit());
    match there.map_err(NotJoined::Failed)? {
        Some(tip) if tip != state.commit() => Err(NotJoined::Refused(taken(&request.branch, &tip))),
        _ => Ok(()),
    }
}

/// Whether everything of `piece` is part of `commit`.
fn is_in(request: &JoinRequest, piece: &Piece, commit: &str) -> Result<bool, String> {
    let tips: Vec<&str> = piece.tips.iter().map(String::as_str).collect();
    Ok(rev_list(&request.repo, &tips, &[commit])?.is_empty())
}

/// Where each piece is in the end. One that was set aside can have come in with another, or by
/// itself later.
fn places(state: &State, records: &Path) -> Result<Vec<Place>, String> {
    let JoinRequest { repo, pieces, .. } = &state.request;
    let place = |(piece, done): (&Piece, &Done)| {
        let mut place = done.place.clone();
        if place == Place::Landed || is_in(&state.request, piece, state.commit())? {
            return Ok(Place::Landed);
        }
        if let Place::SetAside(SetAside::FailsCheck(why)) = &mut place {
            why.log = records.join(&why.log);
            // Without what is in the result, whoever brought it.
            let tips: Vec<&str> = piece.tips.iter().map(String::as_str).collect();
            let brings = added(repo, &tips, state.commit())?;
            let holds = |tip: &String| brings.contains(tip) && !piece.tips.contains(tip);
            let on = pieces.iter().filter(|other| other.tips.iter().any(holds));
            why.built_on = on.map(|other| other.name.clone()).collect();
            let last = state.pieces.iter().rfind(|tried| tried.piece == done.piece);
            if let Some(Place::SetAside(SetAside::Conflict(clashes))) = last.map(|done| &done.place)
            {
                why.conflicts.clone_from(clashes);
            }
        }
        Ok(place)
    };
    // The first try of each is at its own number.
    pieces.iter().zip(&state.pieces).map(place).collect()
}
