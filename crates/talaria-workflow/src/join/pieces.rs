//! Join pieces of work into one checked branch.
//!
//! The caller names a start commit and the pieces in order. Each piece is merged with a real merge
//! commit in a folder that belongs to the join alone, so the commits of the pieces keep their ids
//! and "landed" can be proven. A piece that conflicts is set aside whole. The check runs once, on
//! the result, and only a result that passed becomes a branch.
//!
//! Every finished step is a line in the join's own record. The same request with the same record
//! folder goes on behind the last line, also after a kill.

use super::{
    check::{self, Ended},
    record::{self, CheckEnd, Line, Next, Record, State},
    select::added,
};
use crate::{
    runner::files::{now_ms, private_dir},
    untrusted_file::{InTheWay, in_the_way, open_own},
    worktree::{
        Conflict, JoinFolder, Merge, Unchanged, branch_name, branch_tip, different,
        different_since, merge_program, no_commit, rev_list,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::{File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
    time::Duration,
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
}

/// How a join ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Joined {
    /// One for each piece of the request, in its order.
    pub pieces: Vec<Place>,
    pub commit: String,
    /// `None` when none was asked for, or no piece landed.
    pub check: Option<CheckResult>,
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
/// may block. It stops when `stop` is cancelled or the future is dropped, and then ends the check
/// with everything the check started. `checking` gets the check's log when the check has started.
pub async fn join_pieces(
    request: JoinRequest,
    records: PathBuf,
    stop: CancellationToken,
    checking: impl FnOnce(&Path) + Send + 'static,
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
const LOG: &str = "check.log";
const CHECKOUT: &str = "checkout";

/// Refuse when something in the folder `records` is not what a join makes there. The check runs
/// code that agents wrote, and people move folders and leave links.
pub(super) fn look(records: &Path) -> Result<(), NotJoined> {
    let folders = [records.to_owned(), records.join(CHECKOUT)];
    let files = [LOCK, LOG, record::FILE].map(|name| records.join(name));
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

/// The lock on a join's folder. Git and the check inherit it, so closing it would not be enough.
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
            Err(TryLockError::WouldBlock) => {
                let left = record::read(records).ok().flatten();
                let left = left.and_then(|(state, _)| state.check_process);
                Err(NotJoined::Refused(format!(
                    "another join is at work in {}, or something a killed join started still runs there{}",
                    records.display(),
                    left.map_or_else(String::new, |group| format!(
                        " (its check is process group {group})"
                    ))
                )))
            }
        }
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// What still works on the join in `records`, if anything does: another join, or the check of one
/// that was killed.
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
    checking: impl FnOnce(&Path),
) -> Result<Joined, NotJoined> {
    let failed = NotJoined::Failed;
    let cannot = |e: io::Error| NotJoined::Failed(format!("cannot use {}: {e}", records.display()));
    let records = &std::path::absolute(records).map_err(cannot)?;
    look(records)?;
    let fresh = !records.exists();
    if fresh {
        // What is refused leaves nothing behind.
        possible(request, None)?;
    }
    private_dir(records).map_err(cannot)?;
    let lock = Lock::take(records)?;
    let found = record::read(records).map_err(failed)?;
    let state = found.as_ref().map(|(state, _)| state);
    if state.is_some_and(|state| state.request != *request) {
        return Err(NotJoined::Refused(format!(
            "{} holds the record of another join",
            records.display()
        )));
    }
    if !fresh && state.is_none_or(|state| state.next() != Next::Nothing) {
        possible(request, state)?;
        if let Some(state) = state {
            let gone = no_commit(&request.repo, &[&state.commit]).map_err(failed)?;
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
        JoinFolder::new(&request.repo, &records.join(CHECKOUT), &lock.0, at).map_err(failed)?;
    let log = records.join(LOG);
    let mut record = Record::open(records, found, request, now).map_err(cannot)?;
    let mut made = false;
    let mut checking = Some(checking);
    let mut changes = Changes::new();
    loop {
        let next = record.state.next();
        if next == Next::Nothing {
            break;
        }
        if stop.is_cancelled() {
            return Err(NotJoined::Stopped);
        }
        look(records)?;
        if !made && next != Next::Publish {
            folder.make(&record.state.commit)?;
            made = true;
        }
        let line = match (next, &request.check) {
            (Next::Merge(piece), _) => merge(&folder, &record.state, &mut changes, piece)?,
            (Next::Check, Some(check)) => {
                let ended = check::run(check, folder.path(), &log, &lock.0, stop, |process| {
                    record.add(Line::CheckStarted { process })?;
                    if let Some(checking) = checking.take() {
                        checking(&log);
                    }
                    Ok(())
                });
                let status = match ended.map_err(failed)? {
                    Ended::Itself(status) => Some(status),
                    Ended::Asking => None,
                    Ended::Stopped => return Err(NotJoined::Stopped),
                };
                look(records)?;
                Line::CheckFinished(CheckEnd {
                    passed: status.is_some_and(|status| status.success()),
                    exit: status.and_then(|status| status.code()),
                    asked: status.is_none(),
                })
            }
            _ => {
                publish(&folder, &record.state)?;
                Line::Published
            }
        };
        record.add(line).map_err(failed)?;
    }
    let state = record.state;
    // A failed result stays for a look at it.
    let (left, left_alone) = match state.check {
        Some(check) if !check.passed => (folder.path().exists(), None),
        _ => match folder.remove() {
            Ok(()) => (false, None),
            Err(Unchanged::InTheWay(found)) => (false, Some(found)),
            Err(Unchanged::Failed(_)) => (true, None),
        },
    };
    Ok(Joined {
        pieces: places(&state).map_err(failed)?,
        check: state.check.map(|check| CheckResult {
            passed: check.passed,
            exit: check.exit,
            asked: check.asked,
            log,
        }),
        branch: state.published.then(|| request.branch.clone()),
        folder: left.then(|| folder.path().to_owned()),
        left_alone: left_alone.map(|found| format!("{} is {}", found.path.display(), found.what)),
        commit: state.commit,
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
        if !state.is_some_and(|state| state.next() == Next::Publish && state.commit == tip) {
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
    for tip in &piece.tips {
        let at = merges.last().unwrap_or(&state.commit).clone();
        let merged = folder.merge(&at, tip, &message);
        let why = match merged.map_err(|error| match error {
            Unchanged::Failed(why) => Unchanged::Failed(format!("{name}: {why}")),
            error => error,
        })? {
            Merge::At(commit) => {
                merges.extend((commit != at).then_some(commit));
                continue;
            }
            Merge::Unrelated => SetAside::NoSharedHistory,
            Merge::Conflict(files) => {
                SetAside::Conflict(clashes(&state.request, changes, &at, tip, files)?)
            }
        };
        if !merges.is_empty() {
            folder.back_to(&state.commit)?;
        }
        return Ok(Line::SetAside { piece: name, why });
    }
    Ok(Line::Landed {
        piece: name,
        merges,
    })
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

/// What `tip` changed since the start, without what it has from the pieces it is built on.
fn own_changes(request: &JoinRequest, tip: &str) -> Result<HashSet<Vec<u8>>, String> {
    let (repo, start) = (request.repo.as_path(), request.start.as_str());
    let mut own = different_since(repo, start, tip)?;
    let holds = added(repo, &[tip], start)?;
    let tips = request.pieces.iter().flat_map(|piece| &piece.tips);
    for below in tips.filter(|one| *one != tip && holds.contains(*one)) {
        let since = different(repo, below, tip)?;
        own.retain(|file| since.contains(file));
    }
    Ok(own)
}

/// Create the branch, once it is certain that everything that landed is part of it.
fn publish(folder: &JoinFolder, state: &State) -> Result<(), NotJoined> {
    let request = &state.request;
    let landed = request.pieces.iter().zip(&state.pieces);
    let landed = landed.filter(|(_, (place, _))| *place == Place::Landed);
    for (piece, _) in landed {
        if !is_in(request, piece, &state.commit).map_err(NotJoined::Failed)? {
            return Err(NotJoined::Failed(format!(
                "{} was merged and is not part of the joined commit {}",
                piece.name, state.commit
            )));
        }
    }
    let there = folder.create_branch(&request.branch, &state.commit);
    match there.map_err(NotJoined::Failed)? {
        Some(tip) if tip != state.commit => Err(NotJoined::Refused(taken(&request.branch, &tip))),
        _ => Ok(()),
    }
}

/// Whether everything of `piece` is part of `commit`.
fn is_in(request: &JoinRequest, piece: &Piece, commit: &str) -> Result<bool, String> {
    let tips: Vec<&str> = piece.tips.iter().map(String::as_str).collect();
    Ok(rev_list(&request.repo, &tips, &[commit])?.is_empty())
}

/// Where each piece is in the end. One that was set aside can have come in with another.
fn places(state: &State) -> Result<Vec<Place>, String> {
    let pieces = state.request.pieces.iter().zip(&state.pieces);
    pieces
        .map(|(piece, (place, _))| {
            if *place != Place::Landed && is_in(&state.request, piece, &state.commit)? {
                return Ok(Place::Landed);
            }
            Ok(place.clone())
        })
        .collect()
}
