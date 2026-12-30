//! What `/changes` does outside the terminal: it runs git and `gh`, finds the folder of a
//! session, drafts commit messages, posts findings and asks for the state of pull requests.

pub mod draft;
pub mod gh;
pub mod git_ops;
pub mod hunks;
pub mod locate;
pub mod post;
pub mod pr_status;
pub mod service;

pub use draft::{DraftError, draft_message, oneshot_params};
pub use gh::{GhRunner, gh_env};
pub use git_ops::{commit_context, default_branch, file_diff, list, review_env, run_action};
pub use locate::{
    KnownRepos, LinkInfoSource, LocateContext, Located, SessionInfoError, SessionInfoReply,
    SessionInfoSource, locate, locate_folder,
};
pub use pr_status::{PrDemand, PrStatusNotice, PrStatusService};
pub use service::{AppSender, ReviewService};
