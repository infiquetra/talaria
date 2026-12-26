//! Joining a finished run: its lock, and which record folder and branch a join of it gets.

use super::{
    JoinError, JoinPlan, JoinRequest, NotJoined, pieces, plan_of,
    record::{self, Next},
};
use crate::{
    journal::start_lock_held,
    runner::runs::{runner_alive, summarize_folder},
    untrusted_file::{InTheWay, in_the_way, on_the_way},
    worktree::{branch_tip, no_commit},
};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
};

/// A finished run that nobody else can resume, clean up or join as long as this is there. It
/// holds the run's own lock.
pub struct HeldRun {
    dir: PathBuf,
    lock: File,
}
impl HeldRun {
    pub fn take(run_dir: &Path) -> Result<Self, JoinError> {
        let failed = |e: io::Error| JoinError::Unreadable(format!("cannot lock the run: {e}"));
        if start_lock_held(run_dir).map_err(failed)? {
            return Err(JoinError::Running);
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(run_dir.join("run.lock"))
            .map_err(failed)?;
        match lock.try_lock() {
            Ok(()) => Ok(Self {
                dir: run_dir.to_owned(),
                lock,
            }),
            Err(TryLockError::WouldBlock) => Err(JoinError::Running),
            Err(TryLockError::Error(e)) => Err(failed(e)),
        }
    }

    /// The run's plan. [`super::plan`] would take this lock for a runner's.
    pub fn plan(&self) -> Result<JoinPlan, JoinError> {
        plan_of(&self.dir)
    }
}
impl Drop for HeldRun {
    fn drop(&mut self) {
        let _ = self.lock.unlock();
    }
}

/// How far the join in a record folder is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    New,
    /// New, and the record of the join with this number is of no use. It cannot be read, or another
    /// version joined the same work in another order.
    Unusable(u32),
    CutShort,
    /// The check failed, and the join goes on with looking for the work that makes it fail.
    CheckFailed,
    Finished,
}

/// Where a join of a run goes.
#[derive(Debug, PartialEq, Eq)]
pub struct Slot {
    pub records: PathBuf,
    /// The request with the name of its branch.
    pub request: JoinRequest,
    pub progress: Progress,
}

/// The numbers of the joins in the folder `joins`, in order.
fn numbers(joins: &Path) -> Result<Vec<u32>, String> {
    let mut numbers: Vec<u32> = match fs::read_dir(joins) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
            .collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(format!("cannot read {}: {e}", joins.display())),
    };
    numbers.sort_unstable();
    Ok(numbers)
}

/// Whether a join of the run in `run_dir` is at work: the run is finished and held all the same,
/// and one of its joins has not come to its end.
pub fn at_work(run_dir: &Path) -> bool {
    let joins = run_dir.join("joins");
    let begun = |number: u32| {
        let found = record::read(&joins.join(number.to_string()));
        matches!(found, Ok(Some((state, _))) if state.next() != Next::Nothing)
    };
    runner_alive(run_dir).unwrap_or(false)
        && summarize_folder(run_dir).status.is_finished()
        && numbers(&joins).unwrap_or_default().into_iter().any(begun)
}

/// Find the place for `request`, whose branch gets its name here. A join of the same that was cut
/// short goes on, and one whose result is still true gives it again. One whose check failed goes on
/// when `request` asks to look for the work that makes it fail. Anything else gets a new number, so
/// a join after a failed check starts afresh and keeps the older log.
///
/// The run's folder may be anywhere. A link below it is refused, and a file where a folder belongs.
pub fn slot(run_dir: &Path, request: &JoinRequest) -> Result<Slot, NotJoined> {
    find(run_dir, "joins", &branch_of(run_dir), request, true)
}

/// A new number for `request`, whatever joins there already are.
pub(crate) fn new_slot(run_dir: &Path, request: &JoinRequest) -> Result<Slot, NotJoined> {
    find(run_dir, "joins", &branch_of(run_dir), request, false)
}

/// [`slot`] for the work that the agent of `call` starts from. No branch holds the result.
pub(crate) fn start_slot(
    run_dir: &Path,
    call: &str,
    request: &JoinRequest,
) -> Result<Slot, NotJoined> {
    find(run_dir, &format!("starts/{call}"), "", request, true)
}

/// The branches of the joins of a run begin so. They are not among the branches of its agents,
/// where the plan would miss a record.
fn branch_of(run_dir: &Path) -> String {
    let run = run_dir.file_name().unwrap_or_default().to_string_lossy();
    format!("talaria/joined/{run}-")
}

fn find(
    run_dir: &Path,
    joins: &str,
    branch: &str,
    request: &JoinRequest,
    go_on: bool,
) -> Result<Slot, NotJoined> {
    let failed = NotJoined::Failed;
    let cannot = |e: io::Error| failed(format!("cannot look at {}: {e}", run_dir.display()));
    let joins = run_dir.canonicalize().map_err(cannot)?.join(joins);
    let free = |found: io::Result<Option<InTheWay>>| match found.map_err(cannot)? {
        Some(found) => Err(NotJoined::from(found)),
        None => Ok(()),
    };
    free(in_the_way(&joins, true))?;
    let numbers = numbers(&joins).map_err(failed)?;
    let at = |number: u32, progress| Slot {
        records: joins.join(number.to_string()),
        request: JoinRequest {
            branch: match branch {
                "" => String::new(),
                branch => format!("{branch}{number}"),
            },
            ..request.clone()
        },
        progress,
    };
    let mut progress = Progress::New;
    for &number in numbers.iter().rev().filter(|_| go_on) {
        let slot = at(number, Progress::CutShort);
        free(on_the_way(&slot.records.join(record::FILE)))?;
        // One that is of no use for this join stays as it is.
        let state = match record::read(&slot.records) {
            Ok(Some((state, _))) if state.request.same_work(&slot.request) => state,
            Ok(Some((state, _))) if !state.request.same_pieces(&slot.request) => continue,
            Ok(None) => continue,
            _ => {
                progress = Progress::Unusable(number);
                continue;
            }
        };
        // Git forgets a commit that nothing holds after some weeks.
        let gone = || no_commit(&request.repo, &[state.commit()]).map_err(failed);
        if branch.is_empty() && gone()?.is_some() {
            break;
        }
        pieces::look(&slot.records, state.checks.len())?;
        if state.next() != Next::Nothing {
            return Ok(slot);
        }
        if state.goes_on(request) {
            return Ok(at(number, Progress::CheckFailed));
        }
        let holds = if state.published {
            let tip = branch_tip(&request.repo, &slot.request.branch).map_err(failed)?;
            tip.as_deref() == Some(state.commit())
        } else {
            !state.landed() || (branch.is_empty() && state.passed())
        };
        if holds {
            return Ok(at(number, Progress::Finished));
        }
        break;
    }
    let mut number = numbers.last().map_or(1, |last| last + 1);
    while branch_tip(&request.repo, &at(number, Progress::New).request.branch)
        .map_err(failed)?
        .is_some()
    {
        number += 1;
    }
    Ok(at(number, progress))
}
