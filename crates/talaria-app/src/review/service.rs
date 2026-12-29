//! Runs a review's effects on tasks, one mutation at a time per process.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hermes_client::{CallOptions, Client};
use hermes_contract::methods::canonical::session_worktrees;
use talaria_core::review::{
    DraftError, GitAction, HunkOp, ReviewEffect, ReviewInput, ReviewState, ReviewTarget,
    ReviewView, Scope,
};
use tokio::sync::mpsc;

use crate::app::AppMessage;
use crate::bg::{LaunchConn, LaunchLink};
use crate::review::draft::draft_message;
use crate::review::gh::GhRunner;
use crate::review::locate::{self, KnownRepos};
use crate::review::pr_status::{PrDemand, PrStatusService};
use crate::review::{git_ops, hunks};
use crate::worktree::GitRunner;

/// Where a running effect sends its answer.
pub type AppSender = mpsc::UnboundedSender<AppMessage>;

/// The Hermes link a review drafts on: the home and the foreground profile it is minted for.
#[derive(Clone, Debug)]
struct LinkConfig {
    home: PathBuf,
    foreground_profile: String,
}

/// The review service: the open review's state, and the runners its effects use.
pub struct ReviewService {
    git: GitRunner,
    gh: GhRunner,
    pr: Arc<PrStatusService>,
    link: Option<LinkConfig>,
    state: Option<ReviewState>,
    // Only a foreground /changes review can discover or switch checkouts.
    changes: Option<(Client, KnownRepos)>,
    generation: u64,
    // What the open review may do in its folder.
    access: git_ops::Access,
    // The one mutation slot of this process: the running action's name, shared by every
    // review opened meanwhile.
    busy: Arc<Mutex<Option<&'static str>>>,
    // How many diffs were asked for. An answer that is older than the last question is late.
    diffs: Arc<AtomicU64>,
}

impl std::fmt::Debug for ReviewService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReviewService")
            .field("open", &self.state.is_some())
            .finish_non_exhaustive()
    }
}

impl ReviewService {
    /// Serve reviews with these runners. Tests pass `GhRunner::with_binary`.
    #[must_use]
    pub fn new(git: GitRunner, gh: GhRunner, pr: Arc<PrStatusService>) -> ReviewService {
        ReviewService {
            git,
            gh,
            pr,
            link: None,
            state: None,
            changes: None,
            generation: 0,
            access: git_ops::Access::Write,
            busy: Arc::new(Mutex::new(None)),
            diffs: Arc::default(),
        }
    }

    /// Draft messages on links minted in `home` for `foreground_profile`.
    #[must_use]
    pub fn with_link(mut self, home: PathBuf, foreground_profile: String) -> ReviewService {
        self.link = Some(LinkConfig {
            home,
            foreground_profile,
        });
        self
    }

    /// The pull-request status service the review reads its label from.
    #[must_use]
    pub fn pr(&self) -> &Arc<PrStatusService> {
        &self.pr
    }

    /// Open a review. The effects read the first listing.
    pub fn open(&mut self, target: ReviewTarget, now: f64) -> Vec<ReviewEffect> {
        let (state, effects) = ReviewState::open(target, now);
        self.state = Some(state);
        self.changes = None;
        self.generation = self.generation.wrapping_add(1);
        self.access = git_ops::Access::Write;
        effects
    }

    pub(crate) fn open_changes(
        &mut self,
        target: ReviewTarget,
        now: f64,
        client: Client,
        roots: KnownRepos,
    ) -> Vec<ReviewEffect> {
        let mut effects = self.open(target, now);
        self.changes = Some((client, roots));
        effects.push(ReviewEffect::LoadWorktrees);
        effects
    }

    pub(crate) fn changes_generation(&self) -> Option<u64> {
        self.changes.as_ref().map(|_| self.generation)
    }

    /// Open a review that only reads its folder: it lists the changes and shows their
    /// diffs. Every git action is answered as refused, and nothing asks GitHub, opens a
    /// browser or drafts a message. A workflow run's worktree is reviewed this way.
    pub fn open_read_only(&mut self, target: ReviewTarget, now: f64) -> Vec<ReviewEffect> {
        let effects = self.open(target, now);
        self.access = git_ops::Access::ReadOnly;
        effects
    }

    /// Whether the open review only reads its folder.
    #[must_use]
    pub fn read_only(&self) -> bool {
        self.state.is_some() && self.access == git_ops::Access::ReadOnly
    }

    /// Whether a review is open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.state.is_some()
    }

    /// Close the review. A running action still finishes and reports.
    pub fn close(&mut self) {
        self.state = None;
        self.changes = None;
        self.access = git_ops::Access::Write;
    }

    /// The open review's state.
    #[must_use]
    pub fn state(&self) -> Option<&ReviewState> {
        self.state.as_ref()
    }

    /// What the drawing needs.
    #[must_use]
    pub fn view(&self) -> Option<ReviewView<'_>> {
        self.state.as_ref().map(ReviewState::view)
    }

    /// Apply one input to the open review.
    pub fn update(&mut self, input: ReviewInput) -> Vec<ReviewEffect> {
        let Some(state) = self.state.as_mut() else {
            return Vec::new();
        };
        let previous =
            matches!(input, ReviewInput::CheckoutOpened(Some(_))).then(|| state.target().clone());
        let effects = state.update(input);
        if let Some(previous) = previous
            && state.target().folder != previous.folder
        {
            self.generation = self.generation.wrapping_add(1);
            let target = state.target();
            if previous.main_root != target.main_root {
                self.pr.want(PrDemand::Review(previous.main_root, false));
                self.pr.know(&target.main_root);
                self.pr
                    .want(PrDemand::Review(target.main_root.clone(), true));
            }
            if let Some(record) = &target.record {
                self.pr
                    .note_branch(&target.main_root, &record.branch, target.session.clone());
            }
        }
        effects
    }

    /// Run one effect. Answers go through `tx`; `Close` and `Redraw` belong to the app.
    pub fn execute(&self, effect: ReviewEffect, tx: AppSender) {
        let Some(state) = self.state.as_ref() else {
            return;
        };
        let target = state.target().clone();
        let git = self.git.clone();
        let tx = ReviewSender {
            app: tx,
            generation: self.changes_generation(),
        };
        // A read-only review lists the changes and loads their diffs. Every git action is
        // answered as refused here, before a task starts, and nothing else leaves the
        // machine or the folder: no GitHub lookup, no browser and no draft.
        let effect = match (self.access, effect) {
            (git_ops::Access::ReadOnly, ReviewEffect::Run(action)) => {
                tx.send(ReviewInput::ActionDone {
                    action,
                    result: Err(git_ops::READ_ONLY.to_owned()),
                });
                return;
            }
            // Only the two reads go on. A draft, a GitHub lookup, a browser, and anything a
            // later change might add, stop here.
            (git_ops::Access::ReadOnly, effect)
                if !matches!(
                    effect,
                    ReviewEffect::List(_) | ReviewEffect::LoadDiff { .. }
                ) =>
            {
                return;
            }
            (_, effect) => effect,
        };
        match effect {
            ReviewEffect::LoadWorktrees => {
                let (Some((client, roots)), Some(row)) = (&self.changes, target.session) else {
                    return;
                };
                let client = client.clone();
                let generation = client.generation();
                let roots = roots.clone();
                tokio::spawn(async move {
                    let roots = locate::with_their_repositories(&git, &roots).await;
                    let params = session_worktrees::Params {
                        session_id: row.session_id,
                        profile: None,
                    };
                    let options = CallOptions {
                        timeout: Some(Duration::from_secs(10)),
                    };
                    let rows = match client
                        .call_with::<session_worktrees::Marker>(params, options)
                        .await
                    {
                        Ok(reply) => tokio::task::spawn_blocking(move || {
                            locate::session_worktrees(reply, &roots)
                        })
                        .await
                        .unwrap_or_default(),
                        Err(_) => Vec::new(),
                    };
                    if client.generation() == generation {
                        tx.send(ReviewInput::Worktrees(rows));
                    }
                });
            }
            ReviewEffect::SwitchCheckout(index) => {
                let (Some((_, roots)), Some(row), Some(checkout)) = (
                    &self.changes,
                    target.session,
                    state.opening_checkout(index).cloned(),
                ) else {
                    return;
                };
                let roots = roots.clone();
                tokio::spawn(async move {
                    let roots = locate::with_their_repositories(&git, &roots).await;
                    let target = locate::open_checkout(&git, &roots, row, &checkout).await;
                    tx.send(ReviewInput::CheckoutOpened(target));
                });
            }
            ReviewEffect::List(scope) => {
                tokio::spawn(async move {
                    let result = git_ops::list(&git, &target, scope).await;
                    tx.send(ReviewInput::Listed { scope, result });
                });
            }
            ReviewEffect::LoadDiff { path, scope } => {
                let file = state.file(&path).cloned();
                let base = state.listing().and_then(|listing| listing.base.clone());
                // Hunks are for keys that change something.
                let by_hunk = scope == Scope::Uncommitted && self.access == git_ops::Access::Write;
                let diffs = Arc::clone(&self.diffs);
                let number = diffs.fetch_add(1, Ordering::SeqCst) + 1;
                tokio::spawn(async move {
                    let answer = match file {
                        None => ReviewInput::DiffLoaded {
                            result: Err(format!("{path} is no longer changed.")),
                            path,
                            scope,
                        },
                        Some(file) if by_hunk => ReviewInput::FileRead {
                            result: hunks::load(&git, &target, &file).await,
                            path,
                        },
                        Some(file) => {
                            let base = base.as_deref();
                            ReviewInput::DiffLoaded {
                                result: git_ops::file_diff(&git, &target, scope, base, &file).await,
                                path,
                                scope,
                            }
                        }
                    };
                    if diffs.load(Ordering::SeqCst) == number {
                        tx.send(answer);
                    }
                });
            }
            ReviewEffect::Run(action) => self.run(action, target, self.access, tx),
            ReviewEffect::Draft { seq, avoid } => {
                let link = self.link.clone();
                tokio::spawn(async move {
                    let result = draft(&git, &target, link, &avoid).await;
                    tx.send(ReviewInput::Drafted { seq, result });
                });
            }
            ReviewEffect::RefreshPr => self.pr.refresh_now(&target.main_root),
            ReviewEffect::OpenUrl(url) => {
                let gh = self.gh.clone();
                tokio::spawn(async move {
                    let opened = match pr_number(&url) {
                        Some(number) => gh.open_in_browser(&target.main_root, number).await,
                        None => Err(format!("no pull request number in {url}")),
                    };
                    if let Err(error) = opened {
                        let _ = tx.app.send(AppMessage::ReviewNotice(format!(
                            "Could not open the browser: {error}"
                        )));
                    }
                });
            }
            ReviewEffect::Close | ReviewEffect::Redraw => {}
        }
    }

    /// One mutation: refused at once while another runs anywhere in this process.
    fn run(
        &self,
        action: GitAction,
        target: ReviewTarget,
        access: git_ops::Access,
        tx: ReviewSender,
    ) {
        let name = action_name(&action);
        {
            let mut busy = lock(&self.busy);
            if let Some(running) = *busy {
                tx.send(ReviewInput::ActionDone {
                    action,
                    result: Err(format!("Wait for {running} to finish.")),
                });
                return;
            }
            *busy = Some(name);
        }
        let git = self.git.clone();
        let gh = self.gh.clone();
        let pr = Arc::clone(&self.pr);
        let busy = Arc::clone(&self.busy);
        tokio::spawn(async move {
            let mut result = git_ops::run_action_as(&git, &target, &action, access).await;
            // The push ran (and passed its guard) first; a refused or failed push stops here.
            if let (Ok(_), GitAction::CreatePr { base, branch }) = (&result, &action) {
                result = gh
                    .create_draft(&target.main_root, base, branch)
                    .await
                    .map(|url| format!("Draft pull request opened: {url}"));
            }
            // A shipped branch changes its label; a refused or failed one does not.
            if result.is_ok() && matches!(action, GitAction::Push | GitAction::CreatePr { .. }) {
                pr.refresh_now(&target.main_root);
            }
            *lock(&busy) = None;
            tx.send(ReviewInput::ActionDone { action, result });
        });
    }
}

/// Draft a commit message on a short-lived link, bound to the reviewed session.
async fn draft(
    git: &GitRunner,
    target: &ReviewTarget,
    link: Option<LinkConfig>,
    avoid: &str,
) -> Result<String, DraftError> {
    let Some(row) = target.session.clone() else {
        return Err(DraftError::NoSession);
    };
    let Some(link) = link else {
        return Err(DraftError::NoSession);
    };
    let (diff, recent) = git_ops::commit_context(git, target)
        .await
        .map_err(DraftError::Failed)?;
    let opened = LaunchLink::open(&link.home, &link.foreground_profile)
        .await
        .map_err(|error| DraftError::Failed(error.what))?;
    let conn = LaunchConn::Link(opened);
    let result = draft_message(&conn, &row, &diff, &recent, avoid).await;
    conn.close().await;
    result
}

// Scope every asynchronous answer to the checkout that requested it. A file
// path and scope alone cannot distinguish two worktrees of the same repository.
struct ReviewSender {
    app: AppSender,
    generation: Option<u64>,
}

impl ReviewSender {
    fn send(&self, input: ReviewInput) {
        let _ = self.app.send(match self.generation {
            Some(generation) => AppMessage::ChangesReply { generation, input },
            None => AppMessage::Review(input),
        });
    }
}

/// The name a busy refusal gives a running action.
fn action_name(action: &GitAction) -> &'static str {
    match action {
        GitAction::Stage(_) => "staging",
        GitAction::Unstage(_) => "unstaging",
        GitAction::Discard(_) => "discard",
        GitAction::Hunk(change) => match change.op {
            HunkOp::Stage => "staging",
            HunkOp::Unstage => "unstaging",
            HunkOp::Discard => "discard",
        },
        GitAction::Commit { .. } => "commit",
        GitAction::Push => "push",
        GitAction::CreatePr { .. } => "the pull request",
    }
}

/// The number at the end of a pull request's URL (`.../pull/<n>`).
fn pr_number(url: &str) -> Option<u64> {
    let (_, tail) = url.trim_end_matches('/').rsplit_once("/pull/")?;
    tail.parse().ok()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
