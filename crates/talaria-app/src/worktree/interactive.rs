//! A worktree made for an interactive session: how the command line hands it to the screen,
//! and what it holds when the session is left.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use crate::launch::Launch;
use crate::worktree::git::GitRunner;
use crate::worktree::record::WorktreeRecord;

const LOCAL: Duration = Duration::from_secs(10);

/// The tree the command line made, until the interactive loop takes it.
///
/// The command line builds the screen through a path that carries only the launch, so the
/// tree waits here for the loop that process is about to run. It is written once and taken
/// once; whoever takes it owns the tree from then on.
///
/// This holds one tree because a process makes one interactive launch: the binary is the
/// only writer, and it writes once before it runs the loop. Two launches overlapping in one
/// process would share the slot, and the second would replace a tree the first had not yet
/// taken. Code that needs that must pass the record to the loop itself, as
/// `app::run_in_worktree` takes it.
static HANDED_OVER: Mutex<Option<WorktreeRecord>> = Mutex::new(None);

/// Leave `record` for the interactive loop this process is about to run.
pub fn hand_over(record: WorktreeRecord) {
    *HANDED_OVER.lock().unwrap_or_else(PoisonError::into_inner) = Some(record);
}

/// Take the tree left by [`hand_over`]. `None` when there is none, or it was already taken.
#[must_use]
pub fn take_handed_over() -> Option<WorktreeRecord> {
    HANDED_OVER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
}

/// `launch` as a new session whose folder is the tree.
#[must_use]
pub fn launch_in(mut launch: Launch, record: &WorktreeRecord) -> Launch {
    launch.folder.clone_from(&record.path);
    launch
}

/// What a tree holds beyond the commit it was cut from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeState {
    /// Nothing uncommitted and no commit beyond the base.
    Clean,
    /// Uncommitted changes, commits the base does not have, or both.
    Changed {
        /// Changed or untracked files, as `git worktree remove` counts them.
        uncommitted: bool,
        /// Commits on the tree's checkout that the base commit does not reach.
        ahead: u64,
    },
    /// git could not say.
    Unknown,
    /// The folder is no longer there.
    Gone,
}

/// Read what the tree holds. Two read-only git calls, each bounded.
pub async fn tree_state(git: &GitRunner, record: &WorktreeRecord) -> TreeState {
    if record.path.symlink_metadata().is_err() {
        return TreeState::Gone;
    }
    // The same question `git worktree remove` asks before it refuses a tree.
    let status = git
        .run_read_only(
            &record.path,
            // Untracked files are asked for by name: `status.showUntrackedFiles=no` in the
            // person's git settings would otherwise hide new files from this check.
            &[
                "status",
                "--porcelain",
                "--untracked-files=all",
                "--ignore-submodules=none",
            ],
            LOCAL,
        )
        .await;
    let range = format!("{}..HEAD", record.base_commit);
    let ahead = git
        .run_read_only(&record.path, &["rev-list", "--count", &range], LOCAL)
        .await;
    let (Ok(status), Ok(ahead)) = (status, ahead) else {
        return TreeState::Unknown;
    };
    let (0, 0, Ok(ahead)) = (
        status.status,
        ahead.status,
        ahead.stdout.trim().parse::<u64>(),
    ) else {
        return TreeState::Unknown;
    };
    let uncommitted = !status.stdout.trim().is_empty();
    if uncommitted || ahead > 0 {
        TreeState::Changed { uncommitted, ahead }
    } else {
        TreeState::Clean
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{hand_over, launch_in, take_handed_over};
    use crate::launch::{Launch, StartMode};
    use crate::worktree::record::WorktreeRecord;

    fn record() -> WorktreeRecord {
        WorktreeRecord {
            main_root: PathBuf::from("/work/proj"),
            path: PathBuf::from("/work/proj/.worktrees/talaria-fix"),
            branch: "talaria/fix".to_owned(),
            base_ref: "origin/main".to_owned(),
            base_commit: "a".repeat(40),
            base_fetched: true,
            profile: "fixture".to_owned(),
            session_id: None,
            created_at: 1_700_000_000,
        }
    }

    #[test]
    fn a_handed_over_tree_is_taken_once() {
        assert_eq!(take_handed_over(), None);
        hand_over(record());
        assert_eq!(take_handed_over(), Some(record()));
        assert_eq!(take_handed_over(), None);
    }

    #[test]
    fn a_launch_in_a_tree_changes_only_its_folder() {
        let typed = Launch {
            mode: StartMode::New,
            model: Some("minimax-m3.1-flash".to_owned()),
            provider: None,
            effort: Some("high".to_owned()),
            profile: "fixture".to_owned(),
            folder: PathBuf::from("/work/proj"),
            record: Some(PathBuf::from("/work/proj/out.jsonl")),
            bench_replay: None,
            no_ensure: true,
        };
        let launch = launch_in(typed.clone(), &record());
        assert_eq!(launch.folder, record().path);
        assert_eq!(
            Launch {
                folder: typed.folder.clone(),
                ..launch
            },
            typed
        );
    }
}
