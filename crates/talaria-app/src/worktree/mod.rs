//! Git worktrees created for a session: a background launch, or `talaria -w`.

pub mod git;
pub mod include;
pub mod interactive;
pub mod prepare;
pub mod record;
pub mod rollback;

pub use git::{GitError, GitOutput, GitRunner, git_env, git_prefix_args};
pub use interactive::{TreeState, hand_over, launch_in, take_handed_over, tree_state};
pub use prepare::{main_root_of, prepare_worktree};
pub use record::{WorktreeRecord, read_record, record_session, records_in};
pub use rollback::rollback;
