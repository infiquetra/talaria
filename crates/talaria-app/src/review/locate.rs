//! Finding the folder a review shows. Issue #245.

use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

use talaria_core::directory::rows::RowKey;
use talaria_core::review::model::ReviewCheckout;
use talaria_core::review::{RecordView, ReviewTarget};

use crate::worktree::record::review_tree_is_contained;
use crate::worktree::{GitRunner, WorktreeRecord, main_root_of, records_in};

const NO_FOLDER: &str = "Talaria cannot find this session's folder.";
const SESSION_GONE: &str = "This session no longer exists on the gateway.";

/// A folder lookup answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Located {
    /// The review target.
    Found(ReviewTarget),
    /// The screen text. No review opens.
    NotFound(String),
}

/// Find a row's folder: the worktree record, else the foreground row's own
/// folder, else `session.info`. A gateway folder opens only when its canonical
/// path sits inside a root this process already holds. Talaria's own process
/// folder stays closed unless that folder is itself one of those roots.
///
/// A record says where a session began. The foreground row's own folder says where it works
/// now, so a record of another folder than that one does not answer for it.
pub async fn locate(row: &RowKey, ctx: &LocateContext<'_>) -> Located {
    let works_in = ctx
        .foreground
        .filter(|(foreground, _)| *foreground == row)
        .and_then(|(_, cwd)| cwd.filter(|cwd| !cwd.is_empty()))
        .and_then(|cwd| std::fs::canonicalize(cwd).ok());
    for root in ctx.known_roots.roots() {
        let records = records_in(ctx.git, &root).await;
        if let Some(record) = records.into_iter().find(|record| {
            record.session_id.as_deref() == Some(row.session_id.as_str())
                && record.profile == row.profile
                && review_tree_is_contained(&record.main_root, &record.path)
                && works_in.as_deref().is_none_or(|folder| {
                    std::fs::canonicalize(&record.path).is_ok_and(|tree| folder.starts_with(tree))
                })
        }) {
            return open_contained_record(ctx.git, row, record).await;
        }
    }
    let title_row = Some(row.clone());
    if let Some((foreground, Some(cwd))) = ctx.foreground
        && foreground == row
        && !cwd.is_empty()
    {
        return open_trusted(ctx.git, ctx.known_roots, Path::new(cwd), title_row, None).await;
    }
    match ctx.info.info(row).await {
        Ok(SessionInfoReply { cwd: Some(cwd), .. }) if !cwd.is_empty() => {
            open_trusted(ctx.git, ctx.known_roots, Path::new(&cwd), title_row, None).await
        }
        Ok(_) | Err(SessionInfoError::Refused(_) | SessionInfoError::Other(_)) => {
            Located::NotFound(NO_FOLDER.to_owned())
        }
        Err(SessionInfoError::NotFound) => Located::NotFound(SESSION_GONE.to_owned()),
    }
}

/// `known` with the repository of each folder the person selected.
///
/// Somebody who starts Talaria in a linked worktree, or in a folder below the top of a
/// checkout, works in that repository: its checkout and its main checkout may be reviewed as
/// well. Git has to report the worktree and the main checkout as each other's, so a `.git`
/// file that names a strange repository adds nothing.
pub(crate) async fn with_their_repositories(git: &GitRunner, known: &KnownRepos) -> KnownRepos {
    let mut all = known.clone();
    for folder in &known.explicit {
        let Ok(folder) = std::fs::canonicalize(folder) else {
            continue;
        };
        // The top of a main checkout says so itself: there is nothing to ask Git about.
        if std::fs::symlink_metadata(folder.join(".git")).is_ok_and(|entry| entry.is_dir()) {
            continue;
        }
        let show = ["-c", "core.fsmonitor=false", "rev-parse", "--show-toplevel"];
        let Some(top) = git_text(git, &folder, &show).await else {
            continue;
        };
        let (Ok(top), Ok(main)) = (
            std::fs::canonicalize(top),
            main_root_of(git, &folder).await.map(std::fs::canonicalize),
        ) else {
            continue;
        };
        let Ok(main) = main else { continue };
        if !folder.starts_with(&top) {
            continue;
        }
        if top != main {
            if linked_worktree_root(git, &main, top.clone())
                .await
                .is_none()
            {
                continue;
            }
            all.insert_explicit(main);
        }
        all.insert_explicit(top);
    }
    all
}

/// The gateway's repository and branch are labels, never sources of trust.
/// Discovery checks directories without starting Git.
pub(super) fn session_worktrees(
    reply: hermes_contract::schemas::SessionWorktreesResult,
    roots: &KnownRepos,
) -> Vec<ReviewCheckout> {
    reply
        .worktrees
        .into_iter()
        .map(|row| {
            let path = PathBuf::from(row.path);
            let canonical = if path.is_absolute() {
                review_folder(&path, roots)
            } else {
                None
            };
            ReviewCheckout {
                path,
                canonical,
                branch: row.branch.filter(|name| !name.is_empty()),
                goal: row.goal.filter(|goal| !goal.is_empty()),
            }
        })
        .collect()
}

fn review_folder(path: &Path, roots: &KnownRepos) -> Option<PathBuf> {
    let folder = trusted_canonical(path, roots)?;
    (folder.is_dir() && (!is_own_folder(&folder) || roots.explicit_operator_folder(&folder)))
        .then_some(folder)
}

/// Check the original name again on Enter. A replacement must not redirect
/// the review, even to another allowed checkout.
pub(super) async fn open_checkout(
    git: &GitRunner,
    roots: &KnownRepos,
    session: RowKey,
    checkout: &ReviewCheckout,
) -> Option<ReviewTarget> {
    let expected = checkout.canonical.as_deref()?;
    match open_trusted(git, roots, &checkout.path, Some(session), Some(expected)).await {
        Located::Found(target) => Some(target),
        Located::NotFound(_) => None,
    }
}

/// The candidate, its main checkout and its Git toplevel must all be trusted.
/// A reported checkout must be the root itself. A session cwd may be a subfolder.
async fn open_trusted(
    git: &GitRunner,
    roots: &KnownRepos,
    cwd: &Path,
    session: Option<RowKey>,
    expected: Option<&Path>,
) -> Located {
    let Some(folder) = review_folder(cwd, roots) else {
        return Located::NotFound(NO_FOLDER.to_owned());
    };
    if expected.is_some_and(|path| path != folder) {
        return Located::NotFound(NO_FOLDER.to_owned());
    }
    let main = match main_root_of(git, &folder).await {
        Ok(root) => root,
        Err(error) => return Located::NotFound(error.what),
    };
    let Some(main) = trusted_canonical(&main, roots) else {
        return Located::NotFound(NO_FOLDER.to_owned());
    };
    let Some(toplevel) = git_text(
        git,
        &folder,
        &["-c", "core.fsmonitor=false", "rev-parse", "--show-toplevel"],
    )
    .await
    else {
        return Located::NotFound(NO_FOLDER.to_owned());
    };
    let Some(toplevel) = trusted_canonical(Path::new(&toplevel), roots) else {
        return Located::NotFound(NO_FOLDER.to_owned());
    };
    if toplevel != folder && (expected.is_some() || !folder.starts_with(&toplevel)) {
        return Located::NotFound(NO_FOLDER.to_owned());
    }
    open_folder(git, &folder, session, Some((main, None))).await
}

/// Canonical path of `folder` when it is equal to or inside a trusted root.
///
/// Both sides are canonicalized and compared by path component, so a sibling
/// such as `trusted-evil` and a symlink that resolves outside the root are refused.
fn trusted_canonical(folder: &Path, roots: &KnownRepos) -> Option<PathBuf> {
    let canon = std::fs::canonicalize(folder).ok()?;
    canon_inside(&canon, roots).then_some(canon)
}

/// Whether `canon` is equal to or inside a trusted root. `canon` is already canonical.
fn canon_inside(canon: &Path, roots: &KnownRepos) -> bool {
    roots.roots.iter().any(|root| {
        let Ok(root) = std::fs::canonicalize(root) else {
            return false;
        };
        canon == root || canon.starts_with(&root)
    })
}

/// Talaria's own working folder is never a session's folder by default.
fn is_own_folder(folder: &Path) -> bool {
    let (Ok(own), Ok(folder)) = (std::env::current_dir(), std::fs::canonicalize(folder)) else {
        return false;
    };
    std::fs::canonicalize(own).is_ok_and(|own| own == folder)
}

/// A recorded tree opens only when Git's linked worktree is that directory.
async fn open_contained_record(git: &GitRunner, row: &RowKey, record: WorktreeRecord) -> Located {
    if validated_worktree_root(git, &record.main_root, &record.path)
        .await
        .is_none()
    {
        return Located::NotFound(format!(
            "The worktree {} is not a linked worktree of {}.",
            record.path.to_string_lossy(),
            record.main_root.to_string_lossy(),
        ));
    }
    let view = record_view(&record);
    open_folder(
        git,
        &record.path,
        Some(row.clone()),
        Some((record.main_root, Some(view))),
    )
    .await
}

fn record_view(record: &WorktreeRecord) -> RecordView {
    RecordView {
        branch: record.branch.clone(),
        base_ref: record.base_ref.clone(),
        base_commit: record.base_commit.clone(),
    }
}

/// Check a folder holds a work tree and build the review target for it.
///
/// `known` carries an already identified main checkout and any record view.
async fn open_folder(
    git: &GitRunner,
    folder: &Path,
    session: Option<RowKey>,
    known: Option<(PathBuf, Option<RecordView>)>,
) -> Located {
    if !folder.is_dir() {
        return Located::NotFound(format!(
            "The folder {} does not exist on this machine.",
            folder.to_string_lossy()
        ));
    }
    let (mut main_root, preset) = match known {
        Some((main_root, record)) => (main_root, record),
        None => match main_root_of(git, folder).await {
            Ok(root) => (root, None),
            Err(error) => return Located::NotFound(error.what),
        },
    };
    let record = match preset {
        Some(view) => Some(view),
        None => record_at(git, &main_root, folder).await,
    };
    let folder = if record.is_some() {
        let Some(validated) = validated_worktree_root(git, &main_root, folder).await else {
            return Located::NotFound(format!(
                "The worktree {} is not a linked worktree of {}.",
                folder.to_string_lossy(),
                main_root.to_string_lossy(),
            ));
        };
        match std::fs::canonicalize(&main_root) {
            Ok(root) => main_root = root,
            Err(_) => return Located::NotFound(NO_FOLDER.to_owned()),
        }
        validated
    } else {
        folder.to_path_buf()
    };
    let title = folder
        .file_name()
        .or_else(|| main_root.file_name())
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    Located::Found(ReviewTarget {
        folder,
        main_root,
        session,
        record,
        title,
    })
}

/// The record of the tree whose folder this is, when it is one Talaria launched.
///
/// An out-of-scope record is not attached: its base commit would otherwise
/// become the branch diff.
async fn record_at(git: &GitRunner, main_root: &Path, folder: &Path) -> Option<RecordView> {
    let folder = std::fs::canonicalize(folder).ok()?;
    let record = records_in(git, main_root)
        .await
        .into_iter()
        .find(|record| {
            review_tree_is_contained(&record.main_root, &record.path)
                && std::fs::canonicalize(&record.path).is_ok_and(|path| path == folder)
        })?;
    let validated = validated_worktree_root(git, main_root, &folder).await?;
    (validated == folder).then(|| record_view(&record))
}

const GIT_READ: Duration = Duration::from_secs(10);

/// The canonical root of `path` when it is `main_root`'s linked worktree there.
///
/// Git must report that directory as the work tree root and as a worktree of
/// `main_root`. The check fails closed when the path is missing, is only a
/// directory inside the main checkout, or belongs to another repository.
pub(crate) async fn validated_worktree_root(
    git: &GitRunner,
    main_root: &Path,
    path: &Path,
) -> Option<PathBuf> {
    let folder = std::fs::canonicalize(path).ok()?;
    let main = std::fs::canonicalize(main_root).ok()?;
    if folder.parent() != Some(main.join(".worktrees").as_path()) {
        return None;
    }
    linked_worktree_root(git, &main, folder).await
}

/// `folder` when Git reports it as a work tree root and as a linked worktree of `main`.
/// Both paths are already canonical. Where the folder may sit is the caller's check.
async fn linked_worktree_root(git: &GitRunner, main: &Path, folder: PathBuf) -> Option<PathBuf> {
    let toplevel = git_text(git, &folder, &["rev-parse", "--show-toplevel"]).await?;
    if std::fs::canonicalize(toplevel).ok()? != folder {
        return None;
    }
    let main_git = git_text(git, main, &["rev-parse", "--absolute-git-dir"]).await?;
    let tree_git = git_text(git, &folder, &["rev-parse", "--absolute-git-dir"]).await?;
    let main_git = std::fs::canonicalize(main_git).ok()?;
    let tree_git = std::fs::canonicalize(tree_git).ok()?;
    if !worktree_admin_matches(&main_git, &tree_git, &folder) {
        return None;
    }
    let listing = git_stdout(git, main, &["worktree", "list", "--porcelain"]).await?;
    listing
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .any(|listed| {
            let listed = Path::new(listed.trim());
            let listed = if listed.is_absolute() {
                listed.to_path_buf()
            } else {
                main.join(listed)
            };
            std::fs::canonicalize(listed).is_ok_and(|listed| listed == folder)
        })
        .then_some(folder)
}

/// `tree_git` is the per-worktree admin directory of `main_git`, and its
/// `gitdir` file points back at `folder`'s `.git`.
fn worktree_admin_matches(main_git: &Path, tree_git: &Path, folder: &Path) -> bool {
    let Some(parent) = tree_git.parent() else {
        return false;
    };
    let Ok(expected) = std::fs::canonicalize(main_git.join("worktrees")) else {
        return false;
    };
    if parent != expected {
        return false;
    }
    let Ok(pointer) = std::fs::read_to_string(tree_git.join("gitdir")) else {
        return false;
    };
    let Ok(pointed) = std::fs::canonicalize(pointer.trim()) else {
        return false;
    };
    let Ok(dot_git) = std::fs::canonicalize(folder.join(".git")) else {
        return false;
    };
    if pointed != dot_git {
        return false;
    }
    let Ok(common_raw) = std::fs::read_to_string(tree_git.join("commondir")) else {
        return false;
    };
    let common_raw = common_raw.trim();
    let common = if Path::new(common_raw).is_absolute() {
        PathBuf::from(common_raw)
    } else {
        tree_git.join(common_raw)
    };
    std::fs::canonicalize(common).is_ok_and(|common| common == main_git)
}

async fn git_text(git: &GitRunner, cwd: &Path, args: &[&str]) -> Option<String> {
    let stdout = git_stdout(git, cwd, args).await?;
    let text = stdout.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

async fn git_stdout(git: &GitRunner, cwd: &Path, args: &[&str]) -> Option<String> {
    let out = git.run_read_only(cwd, args, GIT_READ).await.ok()?;
    (out.status == 0).then_some(out.stdout)
}

/// What a lookup needs.
#[derive(Clone, Copy)]
pub struct LocateContext<'a> {
    /// The git runner.
    pub git: &'a GitRunner,
    /// The known repository roots.
    pub known_roots: &'a KnownRepos,
    /// The foreground row and its launch folder, when there is one.
    pub foreground: Option<(&'a RowKey, Option<&'a str>)>,
    /// Where `session.info` answers come from.
    pub info: &'a dyn SessionInfoSource,
}

/// Where `session.info` answers come from. A boxed future keeps the trait
/// object-safe without an async-trait crate.
pub trait SessionInfoSource: Send + Sync {
    /// Read one session's folder, branch and model.
    fn info<'a>(
        &'a self,
        row: &'a RowKey,
    ) -> Pin<Box<dyn Future<Output = Result<SessionInfoReply, SessionInfoError>> + Send + 'a>>;
}

/// One `session.info` reply, as locating needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionInfoReply {
    /// The session's working folder, when reported.
    pub cwd: Option<String>,
    /// The session's own model, when reported.
    pub model: Option<String>,
    /// Whether the session is stored away.
    pub lazy: bool,
    /// The session's branch, when reported.
    pub branch: Option<String>,
}

/// Why no `session.info` reply came back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionInfoError {
    /// The session no longer exists on the gateway.
    NotFound,
    /// A 4001 refusal. Locating continues as if no folder were reported.
    Refused(String),
    /// Any other failure.
    Other(String),
}

/// Find `/changes` a folder: the given folder, or the foreground session's.
pub async fn locate_folder(
    git: &GitRunner,
    folder: &Path,
    session: Option<RowKey>,
    title: String,
) -> Located {
    match open_folder(git, folder, session, None).await {
        Located::Found(mut target) => {
            if !title.is_empty() {
                target.title = title;
            }
            Located::Found(target)
        }
        refused @ Located::NotFound(_) => refused,
    }
}

/// The worktrees of one workflow run: the only folders a review opened from that run's
/// results may show.
///
/// A run keeps its agents' worktrees as the direct children of `<run folder>/worktrees`.
/// Registering a run does not add that folder, or the checkout the run was started from, to
/// the folders any other review may open: the registration is used for one lookup and is
/// never put into [`KnownRepos`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunWorktrees {
    /// The canonical `<run folder>/worktrees`.
    root: PathBuf,
    /// The checkout the run was started from.
    source: PathBuf,
}

impl RunWorktrees {
    /// Register the worktrees folder of the run kept in `run_dir`, which was started from
    /// the checkout `source`.
    ///
    /// Refused when the folder is missing, or when it resolves outside the run folder, which
    /// is what a symbolic link put in its place does.
    pub fn register(run_dir: &Path, source: &Path) -> Result<Self, String> {
        let run = std::fs::canonicalize(run_dir).map_err(|_| {
            format!(
                "The run folder {} does not exist on this machine.",
                run_dir.to_string_lossy()
            )
        })?;
        let named = run.join("worktrees");
        let root = std::fs::canonicalize(&named)
            .map_err(|_| "This workflow run has no worktrees folder.".to_owned())?;
        if root != named {
            return Err(
                "This workflow run's worktrees folder resolves outside the run folder, so nothing in it is opened."
                    .to_owned(),
            );
        }
        Ok(Self {
            root,
            source: source.to_path_buf(),
        })
    }

    /// The registered folder, canonical.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The canonical path of `folder` when it is where this run keeps a worktree: a real
    /// directory, not a symbolic link, that sits directly inside the registered folder once
    /// every `..` and link on the way to it is resolved.
    pub fn admit(&self, folder: &Path) -> Option<PathBuf> {
        let meta = std::fs::symlink_metadata(folder).ok()?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return None;
        }
        let canon = std::fs::canonicalize(folder).ok()?;
        (canon.parent() == Some(self.root.as_path())).then_some(canon)
    }
}

/// Open the review on one of a workflow run's worktrees.
///
/// The folder must be admitted by `run`, and Git must report it as a work tree root and as a
/// linked worktree of the repository the run was started from. The target carries no session
/// and no worktree record, so every later read and write of the review checks again that the
/// folder is still that checkout.
pub async fn locate_run_worktree(
    git: &GitRunner,
    run: &RunWorktrees,
    folder: &Path,
    title: String,
) -> Located {
    let refused = || {
        Located::NotFound(format!(
            "{} is not a worktree of this workflow run.",
            folder.to_string_lossy()
        ))
    };
    let Some(canon) = run.admit(folder) else {
        return refused();
    };
    let Ok(source_main) = main_root_of(git, &run.source).await else {
        return Located::NotFound(format!(
            "The checkout this workflow run was started from, {}, is not a git repository any more.",
            run.source.to_string_lossy()
        ));
    };
    let Ok(main_root) = std::fs::canonicalize(source_main) else {
        return refused();
    };
    let Some(validated) = linked_worktree_root(git, &main_root, canon).await else {
        return refused();
    };
    let title = if title.is_empty() {
        validated
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    } else {
        title
    };
    Located::Found(ReviewTarget {
        folder: validated,
        main_root,
        session: None,
        record: None,
        title,
    })
}

/// Folders this Talaria may review.
///
/// `roots` are the containment boundary. `explicit` is the subset the operator
/// chose. A main checkout discovered from a gateway folder is neither.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnownRepos {
    roots: BTreeSet<PathBuf>,
    explicit: BTreeSet<PathBuf>,
}

impl KnownRepos {
    /// No known roots.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Remember a containment root.
    pub fn insert(&mut self, main_root: PathBuf) {
        self.roots.insert(main_root);
    }

    /// Remember a folder the operator selected. It is also a containment root.
    pub fn insert_explicit(&mut self, folder: PathBuf) {
        self.explicit.insert(folder.clone());
        self.roots.insert(folder);
    }

    /// The containment roots.
    #[must_use]
    pub fn roots(&self) -> Vec<PathBuf> {
        self.roots.iter().cloned().collect()
    }

    /// Whether `canon` is a folder the operator selected, not a discovered checkout.
    fn explicit_operator_folder(&self, canon: &Path) -> bool {
        self.explicit
            .iter()
            .any(|folder| std::fs::canonicalize(folder).is_ok_and(|folder| folder == canon))
    }
}

/// `session.info` on a short-lived link minted for the foreground profile, keeping the last
/// reply so one call serves both locating the folder and the drafting check.
pub struct LinkInfoSource {
    home: PathBuf,
    foreground_profile: String,
    last: std::sync::Mutex<Option<Result<SessionInfoReply, SessionInfoError>>>,
}

impl LinkInfoSource {
    /// A source that opens its link on the first call.
    #[must_use]
    pub fn new(home: PathBuf, foreground_profile: String) -> Self {
        Self {
            home,
            foreground_profile,
            last: std::sync::Mutex::new(None),
        }
    }

    /// The reply of the last call, when one was made.
    #[must_use]
    pub fn last(&self) -> Option<Result<SessionInfoReply, SessionInfoError>> {
        self.last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    async fn fetch(&self, row: &RowKey) -> Result<SessionInfoReply, SessionInfoError> {
        let link = crate::bg::LaunchLink::open(&self.home, &self.foreground_profile)
            .await
            .map_err(|error| SessionInfoError::Other(error.what))?;
        let conn = crate::bg::LaunchConn::Link(link);
        let mut params = serde_json::json!({"session_id": row.session_id});
        if let Some(profile) = conn.routed_profile(&row.profile) {
            params["profile"] = serde_json::Value::String(profile);
        }
        let reply = conn
            .call("session.info", params, std::time::Duration::from_secs(10))
            .await;
        conn.close().await;
        match reply {
            Ok(info) => Ok(SessionInfoReply {
                cwd: non_empty(&info["cwd"]),
                model: non_empty(&info["model"]),
                // A missing `lazy` counts as true, which keeps drafting off.
                lazy: info["lazy"].as_bool().unwrap_or(true),
                branch: non_empty(&info["branch"]),
            }),
            Err(crate::bg::CallFailure::Refused { reason, .. }) => match reason.as_deref() {
                Some("not_found") => Err(SessionInfoError::NotFound),
                _ => Err(SessionInfoError::Refused(
                    reason.unwrap_or_else(|| "refused".to_owned()),
                )),
            },
            Err(other) => Err(SessionInfoError::Other(format!("{other:?}"))),
        }
    }
}

impl SessionInfoSource for LinkInfoSource {
    fn info<'a>(
        &'a self,
        row: &'a RowKey,
    ) -> Pin<Box<dyn Future<Output = Result<SessionInfoReply, SessionInfoError>> + Send + 'a>> {
        Box::pin(async move {
            let result = self.fetch(row).await;
            *self
                .last
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(result.clone());
            result
        })
    }
}

/// A string field, with null, absent and empty all meaning none.
fn non_empty(value: &serde_json::Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}
