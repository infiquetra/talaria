//! Whether a Hyper plan was started before, and starts of the same plan kept apart.
//!
//! The agent can type the start command itself in the turn in which it wrote the plan. The window
//! that then starts the plan for the person has to see that run, also one whose folder is not
//! there yet.

use std::{
    fs::{self, File, TryLockError},
    path::Path,
    time::{Duration, Instant},
};

use serde_json::Value;

use super::{
    execute::SESSION_YES,
    files,
    runs::{RunStatus, summarize_folder},
};
use crate::{hivecode_plan::HivecodePlan, journal::Manifest};

/// How often a start that waits for another one looks again.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// A run that was started from a plan before.
#[derive(Debug, PartialEq, Eq)]
pub struct EarlierRun {
    pub run_id: String,
    pub status: RunStatus,
    pub tokens: Option<u64>,
    /// A person's yes for the session covered it.
    pub is_under_yes: bool,
}

/// Every run of `plan` in this folder, whoever started it. Two files with the same work are the
/// same plan.
pub fn plan_runs(runs_dir: &Path, plan: &HivecodePlan) -> Vec<EarlierRun> {
    let entries = fs::read_dir(runs_dir).into_iter().flatten().flatten();
    let run = |path: &Path| {
        let manifest: Manifest = files::read_json(&path.join("manifest.json")).ok()?;
        let args = manifest.args.as_ref()?;
        let approved = args.get("hivecode_plan")?.clone();
        let is_it = manifest.approval_policy["hivecode_plan"] == true
            && serde_json::from_value::<HivecodePlan>(approved).is_ok_and(|it| it == *plan);
        is_it.then(|| EarlierRun {
            run_id: manifest.run_id.as_str().to_owned(),
            status: summarize_folder(path).status,
            tokens: manifest.roster["budget"]["tokens"].as_u64(),
            is_under_yes: manifest.approval_policy[SESSION_YES] != Value::Null,
        })
    };
    entries.filter_map(|entry| run(&entry.path())).collect()
}

/// Held from the first look at a plan until the folder of its run is there. It is a lock on the
/// folder of the runs, so it leaves no file behind.
pub struct PlanStart {
    _runs: Option<File>,
}

/// A start by command. Several can go on at once.
pub(crate) fn begin(runs_dir: &Path) -> PlanStart {
    let runs = open(runs_dir);
    if let Some(runs) = &runs {
        // A folder that takes no lock keeps nothing apart, as before.
        let _ = runs.lock_shared();
    }
    PlanStart { _runs: runs }
}

/// A start by the window that holds a person's yes. It goes on alone, so that what others started
/// is there to be seen. Nothing when they need more than `limit`.
pub async fn begin_alone(runs_dir: &Path, limit: Duration) -> Option<PlanStart> {
    let runs = open(runs_dir);
    let since = Instant::now();
    let is_held = |runs: &File| matches!(runs.try_lock(), Err(TryLockError::WouldBlock));
    while runs.as_ref().is_some_and(is_held) {
        if since.elapsed() > limit {
            return None;
        }
        tokio::time::sleep(LOOK_AGAIN).await;
    }
    Some(PlanStart { _runs: runs })
}

fn open(runs_dir: &Path) -> Option<File> {
    files::private_dir(runs_dir).ok()?;
    File::open(runs_dir).ok()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_window_waits_for_starts_by_command_and_they_wait_for_it() {
        let home = tempfile::tempdir().unwrap();
        let runs = home.path().join("runs");
        let short = Duration::from_millis(120);
        // Starts by command do not wait for each other.
        let (one, two) = (begin(&runs), begin(&runs));
        drop(one);
        assert!(
            begin_alone(&runs, short).await.is_none(),
            "one still starts"
        );
        drop(two);
        let alone = begin_alone(&runs, short).await.unwrap();
        assert!(begin_alone(&runs, short).await.is_none());
        let command = std::thread::spawn({
            let runs = runs.clone();
            move || drop(begin(&runs))
        });
        std::thread::sleep(short);
        assert!(!command.is_finished());
        drop(alone);
        command.join().unwrap();
        // Nothing is left behind.
        assert_eq!(fs::read_dir(&runs).unwrap().count(), 0);
    }
}
