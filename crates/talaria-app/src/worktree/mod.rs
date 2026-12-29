//! Git worktrees created for a session: a background launch, or `talaria -w`.

pub mod base;
pub mod git;
pub mod include;
pub mod interactive;
pub(crate) mod place;
pub mod prepare;
pub mod record;
pub mod rollback;
mod submodules;

pub use base::{Base, is_pull_request};
pub use git::{GitError, GitOutput, GitRunner, git_env, git_prefix_args};
pub use interactive::{TreeState, hand_over, launch_in, take_handed_over, tree_state};
pub use prepare::{main_root_of, prepare_worktree, prepare_worktree_from};
pub use record::{WorktreeRecord, read_record, record_session, records_in};
pub use rollback::rollback;
