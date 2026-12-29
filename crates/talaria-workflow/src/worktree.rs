//! Per-call Git worktrees retained until their owner explicitly removes them.

mod git;
mod provenance;
mod report;

pub(crate) use git::safe_command as safe_git_command;
pub(crate) use git::{ALL_REFS, AgentTree, Step, Survey, commit_of, holder, older_than, rev_list};
pub(crate) use git::{
    Both, CheckFolder, Conflict, JoinFolder, Merge, Unchanged, branch_name, branch_tip,
    commit_named, different, different_since, has_changes_of, has_file, independent, is_document,
    merge_program, no_commit, settled, tree_of,
};
pub(crate) use git::{LandedWork, NOTHING_IN_COMMON, own_changes};
pub(crate) use git::{POINTS_ELSEWHERE, STATUS, UNTOUCHED, submodules_hold_more};
pub use provenance::{Start, Without};
pub use report::read_report_file;
pub(crate) use report::{read_report_bytes, validate_report_option};

pub use git::{
    Applied, ApplyMode, ApplyPlan, ApplyRefused, BranchWork, CleanupAction, CleanupEntry, Commit,
    FolderContents, GitWorktrees, IgnoredEntry, IgnoredKind, SAVED_SUFFIX, SavedBranch, SavedWork,
    WorktreeInfo, WorktreeReport, save_uncommitted,
};

use crate::{
    engine::{AgentRequest, CallId},
    hermes::WorktreeProvider,
    swarm::land::{Landed, Landing, Tell},
};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

impl WorktreeProvider for GitWorktrees {
    fn worktree_for(&self, request: &AgentRequest) -> Result<PathBuf, String> {
        if request.start_from.is_some() {
            return Err("this run cannot join work for an agent to start from".into());
        }
        self.folder_for(request)
    }
    fn remove_untouched(&self, call: &CallId) -> Result<(), String> {
        self.remove_untouched_and(call, &mut |_, _| {})
    }
    fn has_branch(&self, call: &CallId) -> bool {
        self.branch_is_there(call).unwrap_or(true)
    }
    fn base(&self) -> Result<String, String> {
        self.base(&self.source_root()?)
    }
    fn land(
        &self,
        landing: &Landing,
        stop: &CancellationToken,
        running: Tell<'_>,
    ) -> Result<Landed, String> {
        self.land(landing, stop, running)
    }
}

impl GitWorktrees {
    /// The folder that `request` works in. A start for it was made before, if it has one.
    pub(crate) fn folder_for(&self, request: &AgentRequest) -> Result<PathBuf, String> {
        let call = folder_call(request);
        // A worker may leave another branch checked out, and who takes over goes on there.
        let turn = request.swarm.as_deref();
        let takes_over = turn.is_some_and(|turn| {
            let home = turn.home.as_ref();
            home.is_some_and(|home| home.call.is_some())
        });
        if let Some(folder) = takes_over.then(|| self.begun_folder(&call)).flatten() {
            return Ok(folder);
        }
        let start = turn.and_then(|turn| turn.start.as_ref()).map(|start| {
            let original = start.clone();
            let record = Start {
                original,
                ..Start::default()
            };
            (start.clone(), record)
        });
        self.for_call_from(&call.digest, call.occurrence, start)
    }
}

/// The call that the folder of an isolated call was made for. The turns of a piece that changes
/// files share one.
pub(crate) fn folder_call(request: &AgentRequest) -> CallId {
    let home = request.swarm.as_ref().and_then(|turn| turn.home.as_ref());
    match home.and_then(|home| home.call.clone()) {
        Some(digest) => CallId {
            digest,
            occurrence: 0,
        },
        None => request.call_id.clone(),
    }
}

/// The branch for uncommitted work in this folder, which has the name of its call.
pub(crate) fn saved_branch_for(run_id: &str, folder: &Path) -> String {
    let call = folder.file_name().unwrap_or_default().to_string_lossy();
    format!("talaria/wf/{run_id}/{call}{SAVED_SUFFIX}")
}

/// The branch that an isolated call's worktree is on.
pub(crate) fn call_branch_name(run_id: &str, call: &CallId) -> String {
    format!("talaria/wf/{run_id}/{}-{}", call.digest, call.occurrence)
}

/// The branch an isolated call's saved work goes to: its worktree branch with `-saved`.
pub fn saved_branch_name(run_id: &str, digest: &str, occurrence: u32) -> String {
    format!("talaria/wf/{run_id}/{digest}-{occurrence}{SAVED_SUFFIX}")
}

/// Save the uncommitted work in `folder`, an agent worktree of the run in `run_dir`, to a new
/// branch (see [`save_uncommitted`]). Only a folder inside the run's own `worktrees` folder is
/// touched: any other folder is refused without running git in it, and nothing is written for a
/// folder that is no longer a worktree of the repository the run was started from.
pub fn save_agent_worktree(
    run_dir: &Path,
    folder: &Path,
    branch: &str,
    message: &str,
) -> Result<SavedWork, String> {
    let folder = GitWorktrees::of_run(run_dir)?.agent_folder(folder)?;
    save_uncommitted(&folder, branch, message)
}

/// Added to a failed or stopped agent's reason when its uncommitted work was saved.
const SAVED_NOTE: &str = " (uncommitted work saved to branch ";

/// `reason` with the saved branch named at its end, so every view that shows the reason says
/// where the work went.
pub fn with_saved_branch(reason: &str, branch: &str) -> String {
    format!("{reason}{SAVED_NOTE}{branch})")
}

/// The saved branch a reason written by [`with_saved_branch`] names.
pub fn saved_branch_in(reason: &str) -> Option<String> {
    let (_, rest) = reason.rsplit_once(SAVED_NOTE)?;
    rest.strip_suffix(')')
        .filter(|name| !name.is_empty() && !name.contains(char::is_whitespace))
        .map(str::to_owned)
}

/// The saved branch named at the end of a failed call's reason, accepted only when it can be
/// this call's own: the call ran in its own worktree (`isolated`) and the name is its
/// [`saved_branch_name`] or a numbered variant of it (`-2`, `-3` and so on). A reason can end
/// with the agent's own reply text, so any other name there is only text.
pub fn own_saved_branch_in(
    reason: &str,
    run_id: &str,
    call_id: &crate::engine::CallId,
    isolated: bool,
) -> Option<String> {
    if !isolated {
        return None;
    }
    let named = saved_branch_in(reason)?;
    let own = saved_branch_name(run_id, &call_id.digest, call_id.occurrence);
    let numbered = named
        .strip_prefix(own.as_str())
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|text| {
            text.parse::<u64>()
                .is_ok_and(|n| n >= 2 && n.to_string() == text)
        });
    (named == own || numbered).then_some(named)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_calls_own_saved_branch_reads_back_and_only_when_it_was_isolated() {
        let call = crate::engine::CallId {
            digest: "d".repeat(64),
            occurrence: 0,
        };
        let own = saved_branch_name("run1", &call.digest, 0);
        let read = |branch: &str, isolated: bool| {
            own_saved_branch_in(
                &with_saved_branch("agent failed: x", branch),
                "run1",
                &call,
                isolated,
            )
        };
        assert_eq!(read(&own, true).as_deref(), Some(own.as_str()));
        let second = format!("{own}-2");
        assert_eq!(read(&second, true).as_deref(), Some(second.as_str()));
        // An agent's reply that ends like a saved note names nothing.
        for fake in [
            "main".to_owned(),
            format!("{own}-x"),
            format!("{own}-1"),
            format!("{own}-02"),
            format!("{own}-2-3"),
            saved_branch_name("run1", &call.digest, 1),
            saved_branch_name("other", &call.digest, 0),
        ] {
            assert_eq!(read(&fake, true), None, "{fake}");
        }
        // A call without isolation is never saved, so even its own name is only text.
        assert_eq!(read(&own, false), None);
    }

    #[test]
    fn a_saved_branch_reads_back_from_the_reason() {
        let reason = with_saved_branch(
            "stopped in Hermes (outcome 'interrupted')",
            "talaria/wf/r/c-0-saved",
        );
        assert_eq!(
            saved_branch_in(&reason).as_deref(),
            Some("talaria/wf/r/c-0-saved")
        );
        assert_eq!(
            saved_branch_in("stopped in Hermes (outcome 'interrupted')"),
            None
        );
    }
}
