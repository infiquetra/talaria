//! Owner-driven inspection and cleanup of one run's retained worktrees and branches.
//!
//! Nothing here runs by itself: a person asks for it. The list of worktrees comes only from the
//! run's own provenance records (the sidecar files next to the worktrees), and every git call
//! goes through the hardened runner of the parent module.

use super::{
    aside::{BEGUN, aside, begin, remove_worktree},
    join::new_warning,
    landed::{self, AsLanded},
    unseen::{left_behind, loose_commits, unseen},
    untouched::trace,
    *,
};
use serde::Serialize;

fn path_text<S: serde::Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&path.to_string_lossy())
}

/// What one retained worktree holds right now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorktreeReport {
    pub run_id: String,
    /// The agent's label, filled in by the caller from the run's journal when it names one.
    pub agent: Option<String>,
    pub call: String,
    #[serde(serialize_with = "path_text")]
    pub path: PathBuf,
    pub branch: String,
    pub folder_exists: bool,
    pub branch_exists: bool,
    /// Entries `git status` reports in the folder: modified, staged and new files.
    pub changed_files: usize,
    /// Ignored files and folders in the folder (a whole ignored folder counts once). Removal
    /// deletes them with the folder.
    pub ignored_entries: usize,
    /// How many of `ignored_entries` are verified build output: a folder with a listed name
    /// (see `BUILD_OUTPUT`) whose contents or neighbours confirm what it is. They do not stop a
    /// removal without `--force`.
    pub ignored_build_output: usize,
    /// How many of `ignored_entries` have a listed build output name but failed the check on
    /// disk (for example a `build` folder with no project manifest beside it). They keep the
    /// worktree like any other ignored entry.
    pub ignored_unverified: usize,
    /// Every ignored entry, saying whether it is verified build output and, when a listed name
    /// was not accepted, why.
    pub ignored_details: Vec<IgnoredEntry>,
    /// Commits on the branch, or checked out in the folder, that the source checkout's current
    /// HEAD does not contain.
    pub unmerged_commits: usize,
    pub branch_tip: Option<String>,
    /// The commit the folder has checked out, when it is not the branch tip.
    pub folder_head: Option<String>,
    /// The branch the folder has checked out, when it is not the recorded one (an agent ran
    /// `git switch -c`, for example). `None` when the folder is on its recorded branch or on no
    /// branch at all.
    pub folder_branch: Option<String>,
    /// Why this worktree could not be examined completely, when that happened.
    pub problem: Option<String>,
    /// The commit the worktree started from, as its record names it.
    pub base_commit: String,
    /// What the branch holds beyond `base_commit`. `None` when the branch is gone or could not
    /// be read. Work that is not committed is never counted here: see `changed_files`.
    pub work: Option<BranchWork>,
    /// The branches that hold work saved from this worktree, in the order they were made.
    pub saved: Vec<SavedBranch>,
    /// The merges Talaria made for the worktree to start from. They hold nothing that the commits
    /// they join do not have, so they are not counted as work.
    #[serde(skip)]
    start_merges: Vec<String>,
}

/// What a branch holds beyond the commit its worktree started from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BranchWork {
    /// Commits on the branch that the starting commit does not contain.
    pub commits: usize,
    /// Files that differ between the starting commit and the branch tip.
    pub files: usize,
    /// Lines the tip has and the starting commit lacks. A binary file counts no lines.
    pub lines_added: usize,
    /// Lines the starting commit has and the tip lacks.
    pub lines_removed: usize,
}

/// A branch that holds work saved from a worktree: the worktree's own branch name with
/// `-saved`, `-saved-2` and so on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SavedBranch {
    pub branch: String,
    pub tip: String,
    /// What the saved commit holds beyond the worktree's starting commit.
    pub work: Option<BranchWork>,
}

impl SavedBranch {
    /// What to say of it when its folder goes.
    fn stays(&self) -> String {
        format!(
            "branch {} kept: it has the same files, and saved work is only deleted by a person",
            self.branch
        )
    }
}

/// How a branch of a run reaches the checkout the run was started from. Either way the
/// checkout gains the commits the branch made after its worktree's starting commit, and no
/// others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyMode {
    /// The checkout's branch moves forward to the commit. No commit is made.
    FastForward,
    /// The commits are replayed onto the checkout's branch, each as a new commit. This is the
    /// way when that branch has commits the run's branch lacks, or lacks the starting commit.
    CherryPick,
}

/// What applying a branch would do to the checkout a run was started from, as that checkout
/// is now. Making a plan changes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyPlan {
    /// The run's branch the work comes from.
    pub source_branch: String,
    /// The commit that is applied: the branch's tip when the plan was made.
    pub source_commit: String,
    /// The commit the branch's worktree started from.
    pub source_base: String,
    /// The checkout that receives the work.
    pub target_root: PathBuf,
    /// The branch that checkout has checked out.
    pub target_branch: String,
    /// The commit that branch is at.
    pub target_head: String,
    /// How many commits that branch gains.
    pub commits: usize,
    pub mode: ApplyMode,
}

impl ApplyPlan {
    /// The git command that does by hand what the plan does.
    pub fn manual_command(&self) -> String {
        let root = shell_word(&self.target_root.to_string_lossy());
        match self.mode {
            ApplyMode::FastForward => {
                format!("git -C {root} merge --ff-only {}", self.source_commit)
            }
            ApplyMode::CherryPick => format!(
                "git -C {root} cherry-pick ^{} ^{} {}",
                self.target_head, self.source_base, self.source_commit
            ),
        }
    }
}

/// What an apply did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    pub plan: ApplyPlan,
    /// The commit the checkout's branch is at now.
    pub new_head: String,
}

/// Why nothing was applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyRefused {
    pub reason: String,
    /// The git command that applies the work by hand, when one would.
    pub manual: Option<String>,
}

impl std::fmt::Display for ApplyRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)?;
        match &self.manual {
            Some(manual) => write!(f, " By hand: {manual}"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for ApplyRefused {}

impl ApplyRefused {
    fn because(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            manual: None,
        }
    }
}

/// The files Git keeps while an operation is unfinished, and what each operation is called.
const IN_PROGRESS: &[(&str, &str)] = &[
    ("MERGE_HEAD", "a merge"),
    ("CHERRY_PICK_HEAD", "a cherry-pick"),
    ("REVERT_HEAD", "a revert"),
    // Left behind when one commit of several was finished by hand: the rest still wait.
    ("sequencer", "a cherry-pick or revert of several commits"),
    ("rebase-merge", "a rebase"),
    ("rebase-apply", "a rebase"),
    ("BISECT_LOG", "a bisect"),
];

/// How much of a commit id a message shows.
const SHORT_ID: usize = 12;

fn short(commit: &str) -> &str {
    commit.get(..SHORT_ID).unwrap_or(commit)
}

/// `text` as one word of a shell command.
fn shell_word(text: &str) -> String {
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+=:@%".contains(c));
    if plain {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// `text` when it is a full commit id. Nothing else names a commit here: a branch name could
/// point somewhere else by the time it is used, and a word that starts with `-` is an option.
fn full_commit(text: &str) -> Result<&str, String> {
    if valid_commit(text) {
        Ok(text)
    } else {
        Err("a commit is named by its full commit id, 40 or 64 hexadecimal digits".into())
    }
}

/// What `tip` holds beyond `base`.
fn branch_work(repo: &Path, base: &str, tip: &str) -> Result<BranchWork, String> {
    let range = format!("{base}..{tip}");
    let commits = text(
        repo,
        &[
            "rev-list".as_ref(),
            "--count".as_ref(),
            range.as_ref(),
            "--".as_ref(),
        ],
    )
    .and_then(|n| n.parse::<usize>().map_err(|e| e.to_string()))?;
    let stat = checked(
        repo,
        &[
            "diff".as_ref(),
            "--no-ext-diff".as_ref(),
            "--no-textconv".as_ref(),
            // One record for each file, so a rename is the file it left and the file it made.
            "--no-renames".as_ref(),
            "--numstat".as_ref(),
            "-z".as_ref(),
            base.as_ref(),
            tip.as_ref(),
            "--".as_ref(),
        ],
    )?;
    let mut work = BranchWork {
        commits,
        ..BranchWork::default()
    };
    // `<added>\t<removed>\t<path>`, ended by NUL. A binary file has `-` for both counts.
    for record in stat.split(|&b| b == 0).filter(|record| !record.is_empty()) {
        let mut fields = record.splitn(3, |&b| b == b'\t');
        let mut count = || {
            fields
                .next()
                .and_then(|field| std::str::from_utf8(field).ok())
                .and_then(|field| field.parse::<usize>().ok())
                .unwrap_or(0)
        };
        work.lines_added += count();
        work.lines_removed += count();
        work.files += 1;
    }
    Ok(work)
}

/// Whether `name` is a branch that holds work saved from the worktree whose branch is `branch`.
pub(super) fn is_saved_name(branch: &str, name: &str) -> bool {
    name.strip_prefix(branch)
        .and_then(|rest| rest.strip_prefix(SAVED_SUFFIX))
        .is_some_and(|rest| {
            rest.is_empty()
                || rest
                    .strip_prefix('-')
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// How many entries `git status` reports in `folder`: changed, staged and new files.
fn uncommitted(folder: &Path) -> Result<usize, String> {
    let out = checked(
        folder,
        &[
            "status".as_ref(),
            "--porcelain".as_ref(),
            "-z".as_ref(),
            "--untracked-files=normal".as_ref(),
            "--ignore-submodules=all".as_ref(),
        ],
    )?;
    let mut count = 0;
    let mut fields = out.split(|&b| b == 0).filter(|field| !field.is_empty());
    while let Some(field) = fields.next() {
        count += 1;
        // A rename or copy entry is followed by a second field holding the old path.
        if field.iter().take(2).any(|&b| b == b'R' || b == b'C') {
            fields.next();
        }
    }
    Ok(count)
}

/// The operation Git has left unfinished in `repo`, when there is one.
pub(super) fn unfinished_operation(repo: &Path) -> Result<Option<&'static str>, String> {
    // Each worktree has its own of all of these, beside its own HEAD.
    let data = git_data(repo)?;
    let found = IN_PROGRESS
        .iter()
        .find(|(name, _)| present(&data.join(name)));
    Ok(found.map(|(_, what)| *what))
}

/// The commit a cherry-pick in `repo` has stopped on, when one has.
fn picking(repo: &Path) -> Option<String> {
    let path = text(
        repo,
        &[
            "rev-parse".as_ref(),
            "--path-format=absolute".as_ref(),
            "--git-path".as_ref(),
            "CHERRY_PICK_HEAD".as_ref(),
        ],
    )
    .ok()?;
    let id = std::fs::read_to_string(path).ok()?;
    let id = id.trim();
    valid_commit(id).then(|| id.to_owned())
}

/// The commits a cherry-pick of several in `repo` still has to replay, as its list names
/// them: shortened ids. `None` when no such list is there.
fn queued(repo: &Path) -> Option<Vec<String>> {
    let path = text(
        repo,
        &[
            "rev-parse".as_ref(),
            "--path-format=absolute".as_ref(),
            "--git-path".as_ref(),
            "sequencer/todo".as_ref(),
        ],
    )
    .ok()?;
    let list = std::fs::read_to_string(path).ok()?;
    Some(
        list.lines()
            .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
            .map(|line| {
                line.split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect(),
    )
}

/// Whether the cherry-pick left in `repo` is one that replays `commits` and nothing else:
/// it has stopped on one of them, or every commit it still lists is one of them. Only then
/// is it the one an apply started, and only then may the apply undo it. A cherry-pick the
/// person started is never theirs to lose.
fn started_here(repo: &Path, commits: &[String]) -> bool {
    if let Some(id) = picking(repo) {
        return commits.contains(&id);
    }
    queued(repo).is_some_and(|ids| {
        !ids.is_empty()
            && ids.iter().all(|short| {
                short.len() >= 4
                    && commits
                        .iter()
                        .any(|commit| commit.starts_with(short.as_str()))
            })
    })
}

/// One path as Git writes it: bytes, with `/` between its parts.
fn folder_path(bytes: &[u8]) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(OsStr::from_bytes(bytes))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
    }
}

/// The paths `plan` writes in the checkout when it is applied. A fast-forward goes straight
/// to the branch's files, so those are the paths that differ. A cherry-pick writes each
/// commit in turn, so a file one commit adds and a later one removes is written on the way.
fn incoming_paths(
    repo: &Path,
    plan: &ApplyPlan,
    commits: &[String],
) -> Result<Vec<Vec<u8>>, String> {
    let names = |args: &[&OsStr]| -> Result<Vec<Vec<u8>>, String> {
        let mut all: Vec<&OsStr> = vec![
            "diff-tree".as_ref(),
            "-r".as_ref(),
            "--root".as_ref(),
            "--no-commit-id".as_ref(),
            "--name-only".as_ref(),
            "--no-renames".as_ref(),
            "-z".as_ref(),
        ];
        all.extend(args);
        all.push("--".as_ref());
        Ok(checked(repo, &all)?
            .split(|&b| b == 0)
            .filter(|name| !name.is_empty())
            .map(<[u8]>::to_vec)
            .collect())
    };
    let mut paths = match plan.mode {
        ApplyMode::FastForward => names(&[plan.target_head.as_ref(), plan.source_commit.as_ref()])?,
        ApplyMode::CherryPick => {
            let mut paths = Vec::new();
            for commit in commits {
                paths.extend(names(&[commit.as_ref()])?);
            }
            paths
        }
    };
    paths.sort();
    paths.dedup();
    Ok(paths)
}

/// Something in the checkout that Git does not track there and that writing `incoming`
/// would write over or remove: a file at one of the paths, a folder where one of them puts a
/// file, or a file where one of them needs a folder. `git status` does not list an ignored
/// file, and Git treats one as free to overwrite, so the checkout is looked at directly.
/// What is in the way is returned as the path to name to the person.
fn in_the_way(repo: &Path, incoming: &[Vec<u8>]) -> Result<Option<String>, String> {
    let listed = checked(repo, &["ls-files".as_ref(), "-z".as_ref()])?;
    let tracked: std::collections::HashSet<&[u8]> = listed
        .split(|&b| b == 0)
        .filter(|name| !name.is_empty())
        .collect();
    for path in incoming {
        let parts: Vec<&[u8]> = path.split(|&b| b == b'/').collect();
        let outside = |part: &&[u8]| part.is_empty() || *part == b"." || *part == b"..";
        if parts.iter().any(outside) {
            return Err(format!(
                "a commit names a path that is not inside the checkout: {}",
                String::from_utf8_lossy(path)
            ));
        }
        let mut end = 0;
        for (index, part) in parts.iter().enumerate() {
            end += part.len() + usize::from(index > 0);
            let here = &path[..end];
            let found = match repo.join(folder_path(here)).symlink_metadata() {
                Ok(found) => found,
                // Nothing is there, so nothing is further down either.
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                Err(error) => {
                    return Err(format!(
                        "cannot look at {}: {error}",
                        String::from_utf8_lossy(here)
                    ));
                }
            };
            let last = index + 1 == parts.len();
            if tracked.contains(here) {
                // Git tracks a file here, and the clean check says it is as committed.
                break;
            }
            if !found.is_dir() {
                return Ok(Some(String::from_utf8_lossy(here).into_owned()));
            }
            // A folder where the commits put a file. Git removes the tracked files in it as
            // part of the same change, and takes any ignored file in it along.
            if last {
                let mut inside = OsString::from(":(literal)");
                inside.push(folder_path(here));
                let others = checked(
                    repo,
                    &[
                        "ls-files".as_ref(),
                        "-z".as_ref(),
                        "--others".as_ref(),
                        "--".as_ref(),
                        inside.as_os_str(),
                    ],
                )?;
                if let Some(other) = others.split(|&b| b == 0).find(|name| !name.is_empty()) {
                    return Ok(Some(String::from_utf8_lossy(other).into_owned()));
                }
            }
        }
    }
    Ok(None)
}

/// Whether the commit `ancestor` is `descendant` or one of the commits it is built on.
fn is_ancestor(repo: &Path, ancestor: &str, descendant: &str) -> Result<bool, String> {
    let output = run(
        repo,
        &[
            "merge-base".as_ref(),
            "--is-ancestor".as_ref(),
            ancestor.as_ref(),
            descendant.as_ref(),
        ],
    )?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(reason(&output)),
    }
}

/// The merge programs the repository's own configuration names (`merge.<name>.driver`).
/// Those of the user's own configuration are not listed: they are the user's programs.
pub(super) fn repository_merge_programs(repo: &Path) -> Result<Vec<String>, String> {
    let output = run_with(
        repo,
        &[
            "config".as_ref(),
            "--show-scope".as_ref(),
            "-z".as_ref(),
            "--get-regexp".as_ref(),
            r"^merge\..*\.driver$".as_ref(),
        ],
        &[("LC_ALL", OsStr::new("C"))],
    )?;
    // Exit status 1 means no matching setting.
    if !output.status.success() && output.status.code() != Some(1) {
        return Err(format!(
            "cannot read the repository's merge settings: {}",
            reason(&output)
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let fields: Vec<&str> = text.split('\0').collect();
    let mut names = Vec::new();
    for pair in fields.chunks(2) {
        let [scope, entry] = pair else { continue };
        if matches!(*scope, "global" | "system" | "command") {
            continue;
        }
        let key = entry.split('\n').next().unwrap_or_default().to_owned();
        if !names.contains(&key) {
            names.push(key);
        }
    }
    Ok(names)
}

/// What Git said went wrong: its first `error:` or `fatal:` line, or its first line.
pub(super) fn complaint(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines = || {
        stderr
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
    };
    lines()
        .find_map(|line| {
            line.strip_prefix("error: ")
                .or_else(|| line.strip_prefix("fatal: "))
        })
        .or_else(|| lines().next())
        .map_or_else(
            || format!("git exited with {}", output.status),
            str::to_owned,
        )
}

/// What every command that changes the checkout runs with: no editor, no question on the
/// terminal, and messages in the wording the checks here read.
pub(super) const APPLY_ENV: [(&str, &str); 3] = [
    ("GIT_EDITOR", ":"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("LC_ALL", "C"),
];

/// How one ignored entry in a worktree was classified.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IgnoredKind {
    /// A listed name, and the evidence on disk confirms it is regenerable build output.
    BuildOutput,
    /// A listed name, but the evidence is missing; treated like any other ignored entry.
    UnverifiedBuildOutput,
    /// Anything else: an environment file, a note, a folder with an unlisted name.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct IgnoredEntry {
    /// Path inside the worktree, with a trailing slash for a folder.
    pub path: String,
    pub kind: IgnoredKind,
    /// For an unverified entry: why it was not accepted as build output.
    pub reason: Option<String>,
}

/// Build output that still counts as work: people also keep files of their own in folders with
/// these names, and a project manifest beside one does not prove that a build wrote it.
const MAY_HOLD_WORK: [&str; 2] = ["dist", "build"];

impl IgnoredEntry {
    /// Whether a join plan and a save of uncommitted work leave this entry out as build output.
    pub(super) fn holds_no_work(&self) -> bool {
        let name = self.path.trim_end_matches('/');
        let name = name.rsplit('/').next().unwrap_or(name);
        self.kind == IgnoredKind::BuildOutput && !MAY_HOLD_WORK.contains(&name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupAction {
    Removed,
    WouldRemove,
    Kept,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CleanupEntry {
    #[serde(flatten)]
    pub worktree: WorktreeReport,
    pub action: CleanupAction,
    /// Why the worktree was kept, or what went wrong.
    pub reasons: Vec<String>,
    /// Exactly what removal discards (or would discard) that exists nowhere else.
    pub discarded: Vec<String>,
    /// The branches removal deletes (or would delete).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted_branches: Vec<String>,
    /// Branches a removal keeps, and why: an unmerged branch is never force-deleted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept_branches: Vec<String>,
}

/// What a removal of a folder an agent switched to another branch does with each branch.
#[derive(Default)]
struct BranchPlan {
    /// The agent's own branch, deleted after the folder because it is merged.
    agent_branch: Option<String>,
    /// Whether the recorded branch is deleted; it stays when it holds unmerged commits.
    recorded: bool,
    kept: Vec<String>,
}

/// Which worktrees a removal takes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rule {
    /// Clean folders whose work the source checkout's HEAD contains, and those whose uncommitted
    /// files have landed as they are in a commit that it contains.
    Safe,
    /// Everything inside the run's worktrees folder.
    Force,
    /// As `Safe`, and only a folder that still has its recorded branch checked out, so the
    /// one branch a removal deletes is the branch the run made for that worktree.
    OwnBranch,
    /// As `OwnBranch`, and only a folder without any trace of work.
    Untouched,
}

impl Rule {
    /// Whether the folder has to be on its own branch, and is looked at again out of reach.
    fn careful(self) -> bool {
        matches!(self, Self::OwnBranch | Self::Untouched)
    }

    /// Whether uncommitted files may go because they have landed.
    fn takes_landed(self) -> bool {
        matches!(self, Self::Safe | Self::OwnBranch)
    }
}

/// Where a prune is with the removal of one folder. A test changes the folder at that point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Moment {
    /// Every check has passed and the folder is about to be removed.
    Judged,
    /// The folder has been moved out of reach. Only those with uncommitted files that have landed
    /// tell of this and the next two.
    Moved,
    /// It is noted what its branch and its index are.
    Noted,
    /// They are at the commit that has these files.
    Committed,
    /// The folder has been moved out of reach and examined again there.
    SetAside,
}

/// What became of a folder a prune set aside to remove.
enum SetAside {
    /// Removed, with these things in it.
    Removed(Vec<String>),
    /// Not as it was examined, so it was moved back, for these reasons.
    Changed(Vec<String>),
}

/// What goes with a folder that holds no work: verified build output, and commits its agent took
/// back.
fn goes_too(folder: &Path, build_output: usize) -> Vec<String> {
    let mut lines = Vec::new();
    if build_output > 0 {
        lines.push(format!(
            "{} deleted with the folder",
            plural(build_output, "verified build output folder")
        ));
    }
    if present(folder) {
        lines.extend(loose_commits(folder));
    }
    lines
}

pub(super) fn plural(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

/// Ignored folders with these names are candidates for regenerable build output. A name alone
/// is not enough: `verify_build_output` also needs evidence on disk. A verified folder is
/// deleted by a removal without `--force`, which says so; every other ignored entry (an
/// environment file, a note, an unlisted folder, a listed name without its evidence) keeps the
/// worktree until `--force`.
const BUILD_OUTPUT: &[&str] = &[
    "target",
    "node_modules",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    "dist",
    "build",
    ".venv",
];

/// Files a project keeps beside a `dist` or `build` folder.
const PROJECT_MANIFESTS: &[&str] = &[
    "package.json",
    "pyproject.toml",
    "setup.py",
    "setup.cfg",
    "Cargo.toml",
    "CMakeLists.txt",
    "build.gradle",
    "build.gradle.kts",
    "pom.xml",
    "Makefile",
    "meson.build",
];

struct FolderStatus {
    changed: usize,
    ignored: Vec<IgnoredEntry>,
}

impl FolderStatus {
    fn count(&self, kind: IgnoredKind) -> usize {
        self.ignored.iter().filter(|e| e.kind == kind).count()
    }
}

/// A regular file, judged without following a link.
fn is_file(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|meta| meta.file_type().is_file())
}

fn has_any(folder: &Path, names: &[&str]) -> bool {
    names.iter().any(|name| is_file(&folder.join(name)))
}

/// Check that `entry`, an ignored folder whose name is `name`, really is what the name says.
/// The error says what evidence is missing. Nothing here follows a link, reads file contents
/// or walks into the folder, except that a `__pycache__` folder is listed once.
fn verify_build_output(entry: &Path, name: &str) -> Result<(), String> {
    let meta = entry
        .symlink_metadata()
        .map_err(|error| format!("it cannot be inspected ({error})"))?;
    if meta.file_type().is_symlink() {
        return Err("it is a symbolic link".to_string());
    }
    if !meta.is_dir() {
        return Err("it is not a folder".to_string());
    }
    let beside = |names: &[&str]| entry.parent().is_some_and(|parent| has_any(parent, names));
    let missing = |what: &str| Err(format!("it {what}"));
    match name {
        "target" => {
            if has_any(entry, &["CACHEDIR.TAG", ".rustc_info.json"]) {
                Ok(())
            } else {
                missing("holds neither CACHEDIR.TAG nor .rustc_info.json")
            }
        }
        ".pytest_cache" | ".mypy_cache" | ".ruff_cache" => {
            if has_any(entry, &["CACHEDIR.TAG"]) {
                Ok(())
            } else {
                missing("holds no CACHEDIR.TAG")
            }
        }
        ".venv" => {
            if has_any(entry, &["pyvenv.cfg"]) {
                Ok(())
            } else {
                missing("holds no pyvenv.cfg")
            }
        }
        "node_modules" => {
            if beside(&["package.json"]) {
                Ok(())
            } else {
                missing("has no package.json beside it")
            }
        }
        "dist" | "build" => {
            if beside(PROJECT_MANIFESTS) {
                Ok(())
            } else {
                missing(
                    "has no project manifest beside it (such as package.json, pyproject.toml or Cargo.toml)",
                )
            }
        }
        "__pycache__" => {
            let only_bytecode = fs::read_dir(entry)
                .map_err(|error| format!("it cannot be listed ({error})"))?
                .all(|item| {
                    item.is_ok_and(|item| {
                        is_file(&item.path())
                            && item
                                .path()
                                .extension()
                                .is_some_and(|ext| ext == "pyc" || ext == "pyo")
                    })
                });
            if only_bytecode {
                Ok(())
            } else {
                missing("holds something other than .pyc or .pyo files")
            }
        }
        _ => missing("is not a known build output folder"),
    }
}

pub(super) fn os_path(bytes: &[u8]) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(OsStr::from_bytes(bytes))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
    }
}

/// Classify one ignored or new entry reported by `git status`, given its path relative to
/// `folder`.
pub(super) fn classify_ignored(folder: &Path, raw: &[u8]) -> IgnoredEntry {
    let relative = os_path(raw);
    let shown = relative.to_string_lossy().into_owned();
    let other = IgnoredEntry {
        path: shown.clone(),
        kind: IgnoredKind::Other,
        reason: None,
    };
    let trimmed = shown.strip_suffix('/').unwrap_or(&shown);
    let name = trimmed.rsplit('/').next().unwrap_or(trimmed);
    if !BUILD_OUTPUT.contains(&name) {
        return other;
    }
    // The bytes git printed, not the text shown to people, so a folder under a path that is not
    // UTF-8 is still found. No trailing slash: with one, the checks would follow a link.
    let real = folder.join(os_path(raw.strip_suffix(b"/").unwrap_or(raw)));
    match verify_build_output(&real, name) {
        Ok(()) => IgnoredEntry {
            kind: IgnoredKind::BuildOutput,
            ..other
        },
        Err(why) => IgnoredEntry {
            kind: IgnoredKind::UnverifiedBuildOutput,
            reason: Some(format!("{shown} was not accepted as build output: {why}")),
            ..other
        },
    }
}

/// One entry of `git status` in an agent's folder.
pub(super) enum StatusEntry {
    /// A tracked file that is changed or staged, or a new file or folder (`new`).
    Uncommitted {
        path: Vec<u8>,
        new: bool,
    },
    Ignored(Vec<u8>),
}

/// What `git status --porcelain -z` printed, with the paths as git printed them.
pub(super) fn parse_status(out: &[u8]) -> Vec<StatusEntry> {
    let mut entries = Vec::new();
    let mut fields = out.split(|&b| b == 0).filter(|field| !field.is_empty());
    while let Some(field) = fields.next() {
        if let Some(path) = field.strip_prefix(b"!! ") {
            entries.push(StatusEntry::Ignored(path.to_vec()));
            continue;
        }
        entries.push(StatusEntry::Uncommitted {
            path: field.get(3..).unwrap_or_default().to_vec(),
            new: field.starts_with(b"??"),
        });
        // A rename or copy entry is followed by a second field holding the old path.
        if field.iter().take(2).any(|&b| b == b'R' || b == b'C') {
            fields.next();
        }
    }
    entries
}

fn folder_status(folder: &Path) -> Result<FolderStatus, String> {
    let out = run(
        folder,
        &[
            "status".as_ref(),
            "--porcelain".as_ref(),
            "-z".as_ref(),
            "--ignored".as_ref(),
            // A user's `status.showUntrackedFiles=no` would hide every untracked and ignored file
            // and make a folder that holds work look empty.
            "--untracked-files=normal".as_ref(),
            "--ignore-submodules=dirty".as_ref(),
        ],
    )?;
    if out.status.success() && !out.stderr.is_empty() {
        // Git only warns about a folder that it may not open, and leaves it out.
        let other = run(folder, &["ls-files", "--stage", "-z"].map(OsStr::new))?;
        if let Some(warning) = new_warning(&out, &other) {
            return Err(warning);
        }
    }
    let out = success(out)?;
    let mut status = FolderStatus {
        changed: 0,
        ignored: Vec::new(),
    };
    for entry in parse_status(&out) {
        match entry {
            StatusEntry::Uncommitted { .. } => status.changed += 1,
            StatusEntry::Ignored(path) => status.ignored.push(classify_ignored(folder, &path)),
        }
    }
    Ok(status)
}

pub(super) fn head_of(folder: &Path) -> Result<String, String> {
    text(folder, &["rev-parse".as_ref(), "HEAD".as_ref()])
}

/// Commits reachable from `tips` that the source checkout's HEAD does not contain, without the
/// `merges` Talaria made.
pub(super) fn unmerged(repo: &Path, tips: &[&str], merges: &[String]) -> Result<usize, String> {
    let args = [&["rev-list"], tips, &["--not", "HEAD"]].concat();
    let args: Vec<&OsStr> = args.into_iter().map(OsStr::new).collect();
    let commits = text(repo, &args)?;
    let commits = commits.lines();
    Ok(commits
        .filter(|id| !merges.iter().any(|one| one == id))
        .count())
}

/// Delete `branch` when HEAD has the work on it. Git's safe form also refuses one that ends in a
/// merge Talaria made, whose work can be in HEAD without that merge.
pub(super) fn delete_merged(repo: &Path, branch: &str, merges: &[String]) -> Result<(), String> {
    let tip = branch_tip(repo, branch)?.unwrap_or_default();
    let only_ours = merges.contains(&tip) && unmerged(repo, &[&tip], merges)? == 0;
    let flag = if only_ours { "-D" } else { "-d" };
    let args = ["branch", flag, "--", branch].map(OsStr::new);
    checked(repo, &args).map(drop)
}

/// What a branch's reflog says about when the branch was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Creation {
    /// The oldest entry records the branch's creation (its old object id is all zeros), at
    /// this time in seconds.
    At(i64),
    /// The oldest entry left records a later update: older entries expired or were removed.
    Expired,
    /// The repository keeps no reflog entries for the branch, or reflog files Talaria can read:
    /// the reftable format keeps no `logs/` files, so its branches land here.
    Unknown,
}

/// When the branch `name` was created, from the first line of its reflog file. Only a line
/// whose old object id is all zeros is a creation; any other first line means the creation
/// entry is gone, so the branch may be older than any time the reflog still shows.
fn reflog_creation(repo: &Path, name: &str) -> Creation {
    let Ok(file) = text(
        repo,
        &[
            "rev-parse".as_ref(),
            "--path-format=absolute".as_ref(),
            "--git-path".as_ref(),
            format!("logs/refs/heads/{name}").as_ref(),
        ],
    ) else {
        return Creation::Unknown;
    };
    let Ok(log) = fs::read(&file) else {
        return Creation::Unknown;
    };
    let Some(first) = log
        .split(|b| *b == b'\n')
        .find(|line| !line.is_empty())
        .map(String::from_utf8_lossy)
    else {
        return Creation::Unknown;
    };
    // `<old> <new> <name> <email> <seconds> <zone>\t<message>`
    let entry = first.split('\t').next().unwrap_or_default();
    let old = entry.split(' ').next().unwrap_or_default();
    let mut fields = entry.rsplit(' ');
    let seconds = fields.nth(1).and_then(|s| s.parse::<i64>().ok());
    match seconds {
        Some(seconds) if !old.is_empty() && old.bytes().all(|b| b == b'0') => Creation::At(seconds),
        Some(_) => Creation::Expired,
        None => Creation::Unknown,
    }
}

impl GitWorktrees {
    /// This run's worktrees folder, refused when a link would point it somewhere else.
    pub(super) fn worktrees_root(&self) -> Result<PathBuf, String> {
        let root = canonical(&self.directory())?;
        if root == self.run_dir.join("worktrees") {
            Ok(root)
        } else {
            Err(format!(
                "the run's worktrees folder resolves to {}, outside the run folder; nothing was touched",
                root.display()
            ))
        }
    }

    /// Whether `folder` is a worktree of the source repository, whatever it has checked out.
    pub(super) fn is_repo_worktree(folder: &Path, repo: &Path) -> bool {
        Self::common(repo).is_ok_and(|common| Self::is_worktree_of(&common, folder))
    }

    /// The same for the repository whose [`Self::common`] is known.
    pub(super) fn is_worktree_of(common: &Path, folder: &Path) -> bool {
        let args = [
            "rev-parse",
            "--show-toplevel",
            "--path-format=absolute",
            "--git-common-dir",
        ];
        let told = || checked(folder, &args.map(OsStr::new));
        let Some(Ok(told)) = folder.is_dir().then(told) else {
            return false;
        };
        let is = |bytes: &[u8], path: &Path| path_output(bytes).as_deref() == Ok(path);
        // One path for each line. A path can have line breaks as well.
        let told = told.strip_suffix(b"\n").unwrap_or(&told);
        let mut breaks = (0..told.len()).filter(|&at| told[at] == b'\n');
        breaks.any(|at| is(&told[..at], folder) && is(&told[at + 1..], common))
    }

    /// The folder of a call in which an agent has worked, whatever is checked out there.
    pub(crate) fn begun_folder(&self, call: &crate::engine::CallId) -> Option<PathBuf> {
        let name = format!("{}-{}", call.digest, call.occurrence);
        let folder = self.agent_folder(&self.directory().join(name)).ok()?;
        let mut state = self.lock();
        let repo = self.repo(&mut state).ok()?;
        let (_, side, folder) = self.find_owned(&repo, &folder).ok()?;
        (!side.making).then_some(folder)
    }

    /// The real path of `folder` when it is one of this run's worktrees and still a worktree of
    /// the source repository. An agent can change both, and git would then read another folder
    /// or write to another repository.
    pub(crate) fn agent_folder(&self, folder: &Path) -> Result<PathBuf, String> {
        let root = canonical(&self.directory())?;
        let real = folder
            .canonicalize()
            .map_err(|e| format!("the worktree folder is gone: {e}"))?;
        // A link to another folder in there is not this agent's worktree either.
        if folder
            .file_name()
            .is_none_or(|name| real != root.join(name))
        {
            return Err(format!(
                "{} is not one of this run's worktrees; nothing was saved",
                folder.display()
            ));
        }
        if !Self::is_repo_worktree(&real, &self.source_root()?) {
            return Err(
                "the folder is not a git worktree of the source repository; nothing was saved"
                    .into(),
            );
        }
        if !Self::has_own_data(&real) {
            return Err(
                "the folder's .git leads to the index of another folder; nothing was saved".into(),
            );
        }
        Ok(real)
    }

    /// Whether the data git keeps for `folder`, its index and `HEAD`, was made for this folder: the
    /// data of a linked worktree names its folder.
    pub(super) fn has_own_data(folder: &Path) -> bool {
        let Ok(data) = git_data(folder) else {
            return false;
        };
        fs::read(data.join("gitdir")).is_ok_and(|named| {
            let named = data.join(os_path(named.strip_suffix(b"\n").unwrap_or(&named)));
            named
                .parent()
                .is_some_and(|named| canonical(named).as_deref() == Ok(folder))
        })
    }

    /// Look at one worktree. The second value is false when its path leaves this run's
    /// worktrees folder; such a path is never examined with git and never touched.
    pub(super) fn examine(
        &self,
        repo: &Path,
        root: &Path,
        side: &Sidecar,
    ) -> (WorktreeReport, bool) {
        let call = side.call();
        let expected = root.join(&call);
        let resolved = self.path(&call);
        let contained = resolved.as_deref() == Ok(expected.as_path());
        let path = resolved.clone().unwrap_or_else(|_| expected.clone());
        let mut report = WorktreeReport {
            run_id: self.run_id.clone(),
            agent: None,
            call,
            folder_exists: present(&path),
            path,
            branch: side.branch.clone(),
            branch_exists: false,
            changed_files: 0,
            ignored_entries: 0,
            ignored_build_output: 0,
            ignored_unverified: 0,
            ignored_details: Vec::new(),
            unmerged_commits: 0,
            branch_tip: None,
            folder_head: None,
            folder_branch: None,
            problem: None,
            base_commit: side.base_commit.clone(),
            work: None,
            saved: Vec::new(),
            start_merges: side.start.clone().unwrap_or_default().merges,
        };
        if !contained {
            report.problem = Some(match resolved {
                Ok(path) => format!(
                    "the folder resolves to {}, outside this run's worktrees folder; left untouched",
                    path.display()
                ),
                Err(error) => format!("the folder path cannot be resolved: {error}"),
            });
            return (report, false);
        }
        let mut problems = Vec::new();
        let mut tips: Vec<String> = Vec::new();
        match Self::branch_exists(repo, &side.branch) {
            Ok(true) => {
                report.branch_exists = true;
                let reference = format!("refs/heads/{}", side.branch);
                match text(repo, &["rev-parse".as_ref(), reference.as_ref()]) {
                    Ok(tip) => {
                        match branch_work(repo, &side.base_commit, &tip) {
                            Ok(work) => report.work = Some(work),
                            Err(error) => {
                                problems
                                    .push(format!("cannot read what the branch holds: {error}"));
                            }
                        }
                        report.branch_tip = Some(tip);
                        tips.push(reference);
                    }
                    Err(error) => problems.push(format!("cannot read the branch: {error}")),
                }
            }
            Ok(false) => {}
            Err(error) => problems.push(format!("cannot look up the branch: {error}")),
        }
        match self.saved_branches(repo, side) {
            Ok(saved) => report.saved = saved,
            Err(error) => problems.push(format!("cannot list the saved branches: {error}")),
        }
        if report.folder_exists {
            match folder_status(&report.path) {
                Ok(status) => {
                    report.changed_files = status.changed;
                    report.ignored_entries = status.ignored.len();
                    report.ignored_build_output = status.count(IgnoredKind::BuildOutput);
                    report.ignored_unverified = status.count(IgnoredKind::UnverifiedBuildOutput);
                    report.ignored_details = status.ignored;
                }
                Err(error) => problems.push(format!("cannot read the folder's status: {error}")),
            }
            report.folder_branch = text(
                &report.path,
                &["branch".as_ref(), "--show-current".as_ref()],
            )
            .ok()
            .filter(|name| !name.is_empty() && *name != side.branch);
            match head_of(&report.path) {
                Ok(head) => {
                    if report.branch_tip.as_deref() != Some(head.as_str()) {
                        report.folder_head = Some(head.clone());
                    }
                    tips.push(head);
                }
                Err(error) => problems.push(format!("cannot read the folder's HEAD: {error}")),
            }
        }
        match self.held_elsewhere(repo, &side.call_digest, &side.base_commit) {
            Ok(held) => report.start_merges.extend(held),
            Err(error) => problems.push(format!("cannot read what landed: {error}")),
        }
        if !tips.is_empty() {
            let tips: Vec<&str> = tips.iter().map(String::as_str).collect();
            match unmerged(repo, &tips, &report.start_merges) {
                Ok(count) => report.unmerged_commits = count,
                Err(error) => problems.push(format!(
                    "cannot compare with the source checkout's HEAD: {error}"
                )),
            }
        }
        if !problems.is_empty() {
            report.problem = Some(problems.join("; "));
        }
        (report, true)
    }

    /// Describe every worktree this run's records name. Read only.
    pub fn inspect(&self) -> Result<Vec<WorktreeReport>, String> {
        let mut state = self.lock();
        let repo = self.repo(&mut state)?;
        let root = self.worktrees_root()?;
        Ok(self
            .owned(&repo)
            .iter()
            .map(|(_, side)| self.examine(&repo, &root, side).0)
            .collect())
    }

    /// The provider of the run kept in `run_dir`: its `launch.json` names the checkout the run
    /// was started from, and the folder's own name is the run's id.
    pub fn of_run(run_dir: &Path) -> Result<Self, String> {
        #[derive(serde::Deserialize)]
        struct Launch {
            cwd: PathBuf,
        }
        let launch: Launch = fs::read(run_dir.join("launch.json"))
            .map_err(|e| e.to_string())
            .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|e| e.to_string()))
            .map_err(|e| format!("cannot read launch.json: {e}"))?;
        let id = run_dir
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("the run folder has no usable name")?;
        Ok(Self::new(run_dir.to_path_buf(), launch.cwd, id.to_owned()))
    }

    /// The checkout this run was started from: where an apply puts a branch's work.
    pub fn source_root(&self) -> Result<PathBuf, String> {
        let mut state = self.lock();
        self.repo(&mut state)
    }

    /// Where this run's branches live.
    fn branch_prefix(&self) -> String {
        format!("refs/heads/talaria/wf/{}", self.run_id)
    }

    /// The branches that hold work saved from the worktree `side` records, in the order they
    /// were made.
    fn saved_branches(&self, repo: &Path, side: &Sidecar) -> Result<Vec<SavedBranch>, String> {
        let listed = text(
            repo,
            &[
                "for-each-ref".as_ref(),
                "--format=%(refname) %(objectname)".as_ref(),
                self.branch_prefix().as_ref(),
            ],
        )?;
        let mut saved: Vec<SavedBranch> = listed
            .lines()
            .filter_map(|line| line.strip_prefix("refs/heads/")?.split_once(' '))
            .filter(|(name, _)| is_saved_name(&side.branch, name))
            .map(|(name, tip)| SavedBranch {
                branch: name.to_owned(),
                tip: tip.to_owned(),
                work: branch_work(repo, &side.base_commit, tip).ok(),
            })
            .collect();
        // `-saved`, then `-saved-2`, `-saved-3` and on past `-saved-10`.
        saved.sort_by(|a, b| (a.branch.len(), &a.branch).cmp(&(b.branch.len(), &b.branch)));
        Ok(saved)
    }

    /// A patch from one commit to another, for reading. Both are full commit ids that one of
    /// this run's branches holds, so what is compared is what was shown, wherever a branch
    /// has moved to since.
    pub fn compare(&self, from: &str, to: &str) -> Result<Vec<u8>, String> {
        let (from, to) = (full_commit(from)?, full_commit(to)?);
        let mut state = self.lock();
        let repo = self.repo(&mut state)?;
        for commit in [from, to] {
            let holder = text(
                &repo,
                &[
                    "for-each-ref".as_ref(),
                    "--count=1".as_ref(),
                    "--format=%(refname)".as_ref(),
                    "--contains".as_ref(),
                    commit.as_ref(),
                    self.branch_prefix().as_ref(),
                ],
            )
            .unwrap_or_default();
            if holder.is_empty() {
                return Err(format!("{} is not on a branch of this run", short(commit)));
            }
        }
        checked(
            &repo,
            &[
                "diff".as_ref(),
                "--no-ext-diff".as_ref(),
                "--no-textconv".as_ref(),
                "--no-color".as_ref(),
                from.as_ref(),
                to.as_ref(),
                "--".as_ref(),
            ],
        )
    }

    /// What applying `branch`, at `commit`, would do to the checkout the run was started
    /// from. Nothing is changed. `branch` is one of this run's own branches or a branch that
    /// holds work saved from one, and `commit` is the full id it was shown at: a branch that
    /// has moved since is refused, so what is applied is what was looked at.
    pub fn plan_apply(&self, branch: &str, commit: &str) -> Result<ApplyPlan, ApplyRefused> {
        let mut state = self.lock();
        let repo = self.repo(&mut state).map_err(ApplyRefused::because)?;
        self.plan_in(&repo, branch, commit)
    }

    fn plan_in(&self, repo: &Path, branch: &str, commit: &str) -> Result<ApplyPlan, ApplyRefused> {
        let refuse = ApplyRefused::because;
        let commit = full_commit(commit).map_err(refuse)?;
        let side = self
            .owned(repo)
            .into_iter()
            .map(|(_, side)| side)
            .find(|side| side.branch == branch || is_saved_name(&side.branch, branch))
            .ok_or_else(|| refuse(format!("{branch} is not a branch of this run")))?;
        if !Self::branch_exists(repo, branch).map_err(refuse)? {
            return Err(refuse(format!("the branch {branch} no longer exists")));
        }
        let reference = format!("refs/heads/{branch}");
        let now = text(repo, &["rev-parse".as_ref(), reference.as_ref()]).map_err(refuse)?;
        if now != commit {
            return Err(refuse(format!(
                "{branch} has moved since it was shown: it is at {} now, not {}. Nothing was applied.",
                short(&now),
                short(commit)
            )));
        }
        let target_branch =
            text(repo, &["branch".as_ref(), "--show-current".as_ref()]).map_err(refuse)?;
        if target_branch.is_empty() {
            return Err(refuse(format!(
                "{} has no branch checked out, so there is no branch to apply to. Nothing was applied.",
                repo.display()
            )));
        }
        let target_head = head_of(repo).map_err(refuse)?;
        if is_ancestor(repo, commit, &target_head).map_err(refuse)? {
            return Err(refuse(format!(
                "{target_branch} already holds {}: there is nothing to apply.",
                short(commit)
            )));
        }
        let (not_target, not_base) = (format!("^{target_head}"), format!("^{}", side.base_commit));
        let count = |merges_only: bool| {
            let mut args: Vec<&OsStr> = vec!["rev-list".as_ref(), "--count".as_ref()];
            if merges_only {
                args.push("--merges".as_ref());
            }
            args.extend([
                OsStr::new(commit),
                not_target.as_ref(),
                not_base.as_ref(),
                "--".as_ref(),
            ]);
            text(repo, &args)
                .and_then(|n| n.parse::<usize>().map_err(|e| e.to_string()))
                .map_err(refuse)
        };
        let commits = count(false)?;
        if commits == 0 {
            return Err(refuse(format!(
                "{branch} holds no commit of its own that {target_branch} lacks: there is nothing to apply."
            )));
        }
        // A fast-forward that would also bring in commits from before the worktree's starting
        // commit is not offered: only the branch's own commits are applied.
        let fast_forward = is_ancestor(repo, &target_head, commit).map_err(refuse)?
            && is_ancestor(repo, &side.base_commit, &target_head).map_err(refuse)?;
        let plan = ApplyPlan {
            source_branch: branch.to_owned(),
            source_commit: commit.to_owned(),
            source_base: side.base_commit,
            target_root: repo.to_path_buf(),
            target_branch,
            target_head,
            commits,
            mode: if fast_forward {
                ApplyMode::FastForward
            } else {
                ApplyMode::CherryPick
            },
        };
        if plan.mode == ApplyMode::CherryPick {
            if count(true)? > 0 {
                return Err(ApplyRefused {
                    reason: format!(
                        "{branch} holds a merge commit, which cannot be replayed onto {}. Nothing was applied.",
                        plan.target_branch
                    ),
                    manual: Some(format!(
                        "git -C {} merge {commit}",
                        shell_word(&repo.to_string_lossy())
                    )),
                });
            }
            let programs = repository_merge_programs(repo).map_err(refuse)?;
            if !programs.is_empty() {
                return Err(ApplyRefused {
                    reason: format!(
                        "The repository's configuration names a merge program ({}), and an agent could have written it. Talaria does not run it, so it does not replay commits here. Nothing was applied.",
                        programs.join(", ")
                    ),
                    manual: Some(plan.manual_command()),
                });
            }
        }
        let by_hand = |reason: String| ApplyRefused {
            reason,
            manual: Some(plan.manual_command()),
        };
        if let Some(operation) = unfinished_operation(repo).map_err(refuse)? {
            return Err(by_hand(format!(
                "{operation} is not finished in {}. Finish or abort it first. Nothing was applied.",
                repo.display()
            )));
        }
        match uncommitted(repo) {
            Ok(0) => {}
            Ok(count) => {
                return Err(by_hand(format!(
                    "{} has {count} uncommitted change{}. Commit or stash {} first. Nothing was applied.",
                    repo.display(),
                    if count == 1 { "" } else { "s" },
                    if count == 1 { "it" } else { "them" },
                )));
            }
            Err(error) => {
                return Err(by_hand(format!(
                    "Talaria cannot tell whether {} is clean: {error}. Nothing was applied.",
                    repo.display()
                )));
            }
        }
        // Last, because it relies on the checkout being clean: every tracked file is then as
        // committed, so anything else at a path the commits write is the person's own.
        let blocked = Self::replayed(repo, &plan)
            .and_then(|commits| incoming_paths(repo, &plan, &commits))
            .and_then(|incoming| in_the_way(repo, &incoming));
        match blocked {
            Ok(None) => Ok(plan),
            // No command to run by hand is given: run by hand, it would overwrite the file.
            Ok(Some(path)) => Err(refuse(format!(
                "{} has {path} on disk, which Git does not track there, and applying {branch} would write over it. Git overwrites an ignored file without a warning. Move it out of the way, then apply again. Nothing was applied.",
                repo.display()
            ))),
            Err(error) => Err(refuse(format!(
                "Talaria cannot tell whether applying would write over a file Git does not track in {}: {error}. Nothing was applied.",
                repo.display()
            ))),
        }
    }

    /// The commits a cherry-pick of `plan` replays, by full id. A fast-forward replays none.
    fn replayed(repo: &Path, plan: &ApplyPlan) -> Result<Vec<String>, String> {
        if plan.mode == ApplyMode::FastForward {
            return Ok(Vec::new());
        }
        let (not_target, not_base) = (
            format!("^{}", plan.target_head),
            format!("^{}", plan.source_base),
        );
        let listed = text(
            repo,
            &[
                "rev-list".as_ref(),
                plan.source_commit.as_ref(),
                not_target.as_ref(),
                not_base.as_ref(),
                "--".as_ref(),
            ],
        )?;
        Ok(listed.lines().map(str::to_owned).collect())
    }

    /// Apply a branch of this run to the checkout the run was started from, as `confirmed`
    /// says: the plan the person was shown and agreed to.
    ///
    /// The plan is made again first and must come out the same, so a checkout or a branch that
    /// changed after the plan was shown is refused. A fast-forward moves the checkout's branch
    /// and makes no commit. Otherwise the branch's commits are replayed, and when one of them
    /// does not apply the attempt is undone before this returns. Nothing is merged, rebased,
    /// pushed, pruned or deleted, and no worktree of the run is touched.
    pub fn apply_local_branch(&self, confirmed: &ApplyPlan) -> Result<Applied, ApplyRefused> {
        let mut state = self.lock();
        let repo = self.repo(&mut state).map_err(ApplyRefused::because)?;
        let plan = self.plan_in(&repo, &confirmed.source_branch, &confirmed.source_commit)?;
        if plan != *confirmed {
            return Err(ApplyRefused::because(format!(
                "{} changed since this was confirmed: it is {} at {} now. Nothing was applied.",
                repo.display(),
                plan.target_branch,
                short(&plan.target_head)
            )));
        }
        let env: Vec<(&str, &OsStr)> = APPLY_ENV
            .iter()
            .map(|(name, value)| (*name, OsStr::new(*value)))
            .collect();
        let refused = |reason: String| ApplyRefused {
            reason,
            manual: Some(plan.manual_command()),
        };
        let commits = Self::replayed(&repo, &plan).map_err(&refused)?;
        // Looked at again here, as the last thing before Git is run.
        let clear = unfinished_operation(&repo) == Ok(None);
        // Only this checkout's own files change: a submodule's are left to the person. And a
        // cherry-pick writes only the paths its commits name: it does not follow a renamed
        // folder to move other files, which the check for files in the way did not look at.
        let own_files: [&OsStr; 4] = [
            "-c".as_ref(),
            "submodule.recurse=false".as_ref(),
            "-c".as_ref(),
            "merge.directoryRenames=false".as_ref(),
        ];
        let output = match plan.mode {
            // A worktree shares its repository's configuration, and `branch.<name>.mergeoptions`
            // there is read before these options. `--squash` from it would stage the changes
            // and leave the branch where it was, so it is turned off here.
            ApplyMode::FastForward => run_with(
                &repo,
                &[
                    own_files[0],
                    own_files[1],
                    own_files[2],
                    own_files[3],
                    "merge".as_ref(),
                    "--ff-only".as_ref(),
                    "--no-squash".as_ref(),
                    plan.source_commit.as_ref(),
                ],
                &env,
            ),
            ApplyMode::CherryPick => {
                let (not_target, not_base) = (
                    format!("^{}", plan.target_head),
                    format!("^{}", plan.source_base),
                );
                run_with(
                    &repo,
                    &[
                        own_files[0],
                        own_files[1],
                        own_files[2],
                        own_files[3],
                        "cherry-pick".as_ref(),
                        not_target.as_ref(),
                        not_base.as_ref(),
                        plan.source_commit.as_ref(),
                    ],
                    &env,
                )
            }
        }
        .map_err(&refused)?;
        if !output.status.success() {
            let conflict = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::trim)
                .find(|line| line.starts_with("CONFLICT"))
                .map(str::to_owned);
            let why = match (plan.mode, conflict) {
                (ApplyMode::FastForward, _) => format!(
                    "Git would not fast-forward {}: {}.",
                    plan.target_branch,
                    complaint(&output)
                ),
                (ApplyMode::CherryPick, Some(conflict)) => format!(
                    "{} does not apply cleanly onto {}: {conflict}.",
                    plan.source_branch, plan.target_branch
                ),
                (ApplyMode::CherryPick, None) => format!(
                    "Git could not replay {} onto {}: {}.",
                    plan.source_branch,
                    plan.target_branch,
                    complaint(&output)
                ),
            };
            // Undo only a cherry-pick this attempt started: nothing was under way when it
            // began, and what stopped is replaying this plan's commits. When Git would not
            // start, because the person has one of their own, theirs is left exactly as it is.
            let ours = plan.mode == ApplyMode::CherryPick && clear && started_here(&repo, &commits);
            if ours {
                let _ = run_with(&repo, &["cherry-pick".as_ref(), "--abort".as_ref()], &env);
            }
            let as_it_was = head_of(&repo).as_deref() == Ok(plan.target_head.as_str())
                && uncommitted(&repo) == Ok(0)
                && unfinished_operation(&repo) == Ok(None);
            return Err(refused(if as_it_was {
                format!("{why} The checkout is as it was.")
            } else if !ours && unfinished_operation(&repo).is_ok_and(|found| found.is_some()) {
                format!(
                    "{why} Another Git operation is under way in the checkout, and Talaria left it alone. Nothing was applied."
                )
            } else {
                format!(
                    "{why} Git could not undo the attempt: look at `git -C {} status` before anything else.",
                    shell_word(&repo.to_string_lossy())
                )
            }));
        }
        let new_head = head_of(&repo).map_err(&refused)?;
        Ok(Applied { plan, new_head })
    }

    /// Remove this run's worktrees, their branches and their provenance records.
    ///
    /// Without `force`, only a worktree that is clean, that holds nothing `git status` hides and
    /// whose work the source checkout's HEAD already contains is removed; everything else is kept
    /// with the reason. Uncommitted files that have landed as they are count as clean. With `force`,
    /// everything inside the run's own worktrees folder goes, and the entry says what was
    /// discarded. `dry_run` decides and reports but changes nothing.
    pub fn clean_up(&self, force: bool, dry_run: bool) -> Result<Vec<CleanupEntry>, String> {
        let rule = if force { Rule::Force } else { Rule::Safe };
        self.settle_all(rule, dry_run, &mut |_, _| Vec::new(), &mut |_, _| {})
    }

    /// Remove this run's worktrees as [`Self::clean_up`] does without `force`, for a removal
    /// that covers many runs. `veto` is given the source repository and the worktree's branch
    /// just before that worktree is examined, and any reason it returns keeps the worktree. A
    /// folder that no longer has its recorded branch checked out is kept as well, so nothing
    /// but the branch the run made for a worktree is ever deleted.
    pub fn prune(
        &self,
        dry_run: bool,
        veto: &mut dyn FnMut(&Path, &str) -> Vec<String>,
    ) -> Result<Vec<CleanupEntry>, String> {
        self.settle_all(Rule::OwnBranch, dry_run, veto, &mut |_, _| {})
    }

    /// Judge every worktree of this run by `rule`, and remove what it lets go. `observe` is called
    /// with a folder at each [`Moment`] of its removal.
    pub(super) fn settle_all(
        &self,
        rule: Rule,
        dry_run: bool,
        veto: &mut dyn FnMut(&Path, &str) -> Vec<String>,
        observe: &mut dyn FnMut(Moment, &Path),
    ) -> Result<Vec<CleanupEntry>, String> {
        let mut state = self.lock();
        let repo = self.repo(&mut state)?;
        let root = self.worktrees_root()?;
        let mut entries: Vec<CleanupEntry> = (self.owned(&repo).into_iter())
            .map(|(file, side)| {
                let mut reasons = veto(&repo, &side.branch);
                let folder = root.join(side.call());
                reasons.extend(self.put_back(&repo, &folder, &side.branch, dry_run));
                // Examined after the caller's checks, so the folder is judged as it is right
                // before its removal.
                let (report, contained) = self.examine(&repo, &root, &side);
                if reasons.is_empty() {
                    let examined = (report, contained);
                    return self.settle(&repo, &file, examined, rule, dry_run, observe);
                }
                CleanupEntry {
                    worktree: report,
                    action: CleanupAction::Kept,
                    reasons,
                    discarded: Vec::new(),
                    deleted_branches: Vec::new(),
                    kept_branches: Vec::new(),
                }
            })
            .collect();
        let goes = [CleanupAction::Removed, CleanupAction::WouldRemove];
        if entries.iter().all(|entry| goes.contains(&entry.action)) {
            let is_told = !entries.is_empty();
            let rest = self.without_folders(&repo, rule == Rule::Force, dry_run, is_told);
            match (rest, entries.last_mut()) {
                (Ok(rest), Some(last)) => {
                    last.deleted_branches.extend(rest.deleted);
                    last.kept_branches.extend(rest.kept);
                    last.discarded.extend(rest.discarded);
                }
                (Err(why), Some(last)) => (last.kept_branches)
                    .push(format!("cannot tell what is left of joined work: {why}")),
                (rest, None) => drop(rest?),
            }
        }
        Ok(entries)
    }

    pub(super) fn settle(
        &self,
        repo: &Path,
        sidecar: &Path,
        (report, contained): (WorktreeReport, bool),
        rule: Rule,
        dry_run: bool,
        observe: &mut dyn FnMut(Moment, &Path),
    ) -> CleanupEntry {
        let force = rule == Rule::Force;
        let entry = |report, action, reasons, discarded| CleanupEntry {
            worktree: report,
            action,
            reasons,
            discarded,
            deleted_branches: Vec::new(),
            kept_branches: Vec::new(),
        };
        if !contained {
            let why = report.problem.clone().unwrap_or_default();
            return entry(report, CleanupAction::Kept, vec![why], Vec::new());
        }
        let owned_prefix = format!("talaria/wf/{}/", self.run_id);
        if !report.branch.starts_with(&owned_prefix) {
            let why = format!("branch {} is not under {owned_prefix}", report.branch);
            return entry(report, CleanupAction::Kept, vec![why], Vec::new());
        }
        let mut reasons = Vec::new();
        // An agent may have switched the folder to a branch of its own, or to no branch. Such
        // a folder is judged by what it has checked out, and each branch by its own commits.
        let mut switched = false;
        if report.folder_exists {
            if !Self::is_repo_worktree(&report.path, repo) {
                reasons.push(
                    "the folder is not a git worktree of the source repository; left untouched"
                        .to_string(),
                );
                return entry(report, CleanupAction::Kept, reasons, Vec::new());
            }
            switched = !force && !self.owns_folder(&report.path, repo, &report.branch);
            if switched && rule.careful() {
                reasons.push(match &report.folder_branch {
                    Some(branch) => format!(
                        "the folder has branch {branch} checked out, not the branch the run made for it"
                    ),
                    None => "the folder does not have the branch the run made for it checked out"
                        .to_string(),
                });
                return entry(report, CleanupAction::Kept, reasons, Vec::new());
            }
        }
        if let Some(problem) = &report.problem {
            reasons.push(problem.clone());
        }
        let mut as_landed = None;
        if report.changed_files > 0 && !force {
            match self.as_landed(repo, &report.path, &report.call, &report.base_commit) {
                Ok(landed) if rule.takes_landed() && !switched => as_landed = Some(landed),
                found => {
                    reasons.push(format!(
                        "{} in the folder",
                        plural(report.changed_files, "uncommitted changed file")
                    ));
                    reasons.extend(match found {
                        Ok(landed) => Some(landed.but_stays()),
                        Err(why) => why,
                    });
                }
            }
        }
        // Without `--force`, `remove` leaves it to a person to look for saved work.
        if rule == Rule::OwnBranch || as_landed.is_some() {
            let others = self.not_landed(repo, &report.call, &report.saved);
            reasons.extend(
                others.iter().map(|name| {
                    format!("saved branch {name} holds work an agent left uncommitted")
                }),
            );
        }
        if switched {
            let count = |head: String| unmerged(repo, &[&head], &report.start_merges);
            match head_of(&report.path).and_then(count) {
                Ok(0) => {}
                Ok(count) => reasons.push(format!(
                    "the folder's checked-out commit{} has {} not contained in the source checkout's HEAD",
                    report
                        .folder_branch
                        .as_ref()
                        .map(|b| format!(" (branch {b})"))
                        .unwrap_or_default(),
                    plural(count, "commit")
                )),
                Err(error) => reasons.push(format!(
                    "cannot compare the folder's checked-out commit with the source checkout's HEAD: {error}"
                )),
            }
        } else if report.unmerged_commits > 0 {
            reasons.push(format!(
                "{} not contained in the source checkout's HEAD",
                plural(report.unmerged_commits, "commit")
            ));
        }
        let other_ignored = report.ignored_entries - report.ignored_build_output;
        if other_ignored > 0 {
            reasons.push(format!(
                "holds {} that removal would delete (not verified build output)",
                plural(other_ignored, "ignored file or folder")
            ));
            reasons.extend(
                report
                    .ignored_details
                    .iter()
                    .filter_map(|entry| entry.reason.clone()),
            );
        }
        let mut hidden = if report.folder_exists {
            unseen(&report.path)
        } else {
            left_behind(repo, &report.path)
        };
        reasons.extend(hidden.iter().cloned());
        if rule == Rule::Untouched && reasons.is_empty() {
            reasons.extend(trace(&report.path, &report, &report.ignored_details));
        }
        let mut discarded = Vec::new();
        if force {
            if let Some(problem) = &report.problem {
                discarded.push(format!("could not tell what is lost: {problem}"));
            }
            if report.changed_files > 0 {
                discarded.push(format!(
                    "{} in {}",
                    plural(report.changed_files, "uncommitted changed file"),
                    report.path.display()
                ));
            }
            if report.unmerged_commits > 0 {
                discarded.push(format!(
                    "{} not in the source checkout's HEAD",
                    plural(report.unmerged_commits, "commit")
                ));
            }
            if report.ignored_entries > 0 {
                discarded.push(format!(
                    "{} in {} ({} of them verified build output)",
                    plural(report.ignored_entries, "ignored file or folder"),
                    report.path.display(),
                    report.ignored_build_output
                ));
            }
            discarded.append(&mut hidden);
            if report.folder_exists {
                discarded.extend(loose_commits(&report.path));
            }
            if let Some(tip) = &report.branch_tip {
                discarded.push(format!(
                    "branch {} is deleted; it was at {tip} (git branch <name> {tip} restores it)",
                    report.branch
                ));
            }
            if let Some(head) = &report.folder_head {
                discarded.push(format!(
                    "the folder had {head} checked out (git branch <name> {head} restores it)"
                ));
            }
            reasons.clear();
        } else if !reasons.is_empty() {
            return entry(report, CleanupAction::Kept, reasons, Vec::new());
        } else {
            discarded.extend(as_landed.as_ref().map(AsLanded::told));
            discarded.extend(goes_too(&report.path, report.ignored_build_output));
        }
        let plan = if switched {
            match self.branch_plan(repo, sidecar, &report) {
                Ok(plan) => Some(plan),
                Err(error) => {
                    return entry(report, CleanupAction::Failed, vec![error], Vec::new());
                }
            }
        } else {
            None
        };
        let (deleted_branches, kept_branches): (Vec<String>, Vec<String>) = match &plan {
            Some(plan) => (
                plan.recorded
                    .then(|| report.branch.clone())
                    .into_iter()
                    .chain(plan.agent_branch.clone())
                    .collect(),
                plan.kept.clone(),
            ),
            None => (
                report
                    .branch_exists
                    .then(|| report.branch.clone())
                    .into_iter()
                    .collect(),
                match rule == Rule::OwnBranch || as_landed.is_some() {
                    true => report.saved.iter().map(SavedBranch::stays).collect(),
                    false => Vec::new(),
                },
            ),
        };
        let done = |report, action, reasons, discarded| CleanupEntry {
            deleted_branches: deleted_branches.clone(),
            kept_branches: kept_branches.clone(),
            ..entry(report, action, reasons, discarded)
        };
        if dry_run {
            return done(report, CleanupAction::WouldRemove, Vec::new(), discarded);
        }
        observe(Moment::Judged, &report.path);
        let mut gone = None;
        if (rule.careful() || as_landed.is_some()) && report.folder_exists {
            match self.remove_set_aside(repo, &report, rule, as_landed.as_ref(), observe) {
                Ok(SetAside::Removed(with_it)) => {
                    discarded = with_it;
                    gone = Some(WorktreeReport {
                        folder_exists: false,
                        ..report.clone()
                    });
                }
                Ok(SetAside::Changed(reasons)) => {
                    return entry(report, CleanupAction::Kept, reasons, Vec::new());
                }
                Err(error) => {
                    return entry(report, CleanupAction::Failed, vec![error], Vec::new());
                }
            }
        }
        let result = match &plan {
            Some(plan) => self.delete_switched(repo, sidecar, &report, plan),
            None => self.delete(repo, sidecar, gone.as_ref().unwrap_or(&report), rule),
        };
        match result {
            Ok(()) => done(report, CleanupAction::Removed, Vec::new(), discarded),
            Err(error) => entry(report, CleanupAction::Failed, vec![error], Vec::new()),
        }
    }

    /// Remove a folder a prune judged clean, without deleting anything that was not looked at.
    ///
    /// `git worktree remove` refuses a folder with changed or untracked files and deletes
    /// whatever git ignores along with the rest, so an ignored file written after the folder
    /// was examined would go with it. The folder is therefore first moved to a name beside its
    /// own, which takes it away from anything that writes to its path, and examined again
    /// there. It is removed only if it is still clean. Otherwise it is moved back and kept.
    ///
    /// With `landed` its uncommitted files have. They are looked at again as well, and then its
    /// branch goes to the commit that has them. So the folder is clean for Git too, which still
    /// refuses to remove it when anything comes after that.
    fn remove_set_aside(
        &self,
        repo: &Path,
        report: &WorktreeReport,
        rule: Rule,
        landed: Option<&AsLanded>,
        observe: &mut dyn FnMut(Moment, &Path),
    ) -> Result<SetAside, String> {
        let held = aside(&report.path);
        if present(&held) {
            return Err(format!(
                "{} is in the way of setting the folder aside to remove it",
                held.display()
            ));
        }
        let args = [
            "worktree".as_ref(),
            "move".as_ref(),
            report.path.as_os_str(),
            held.as_os_str(),
        ];
        checked(repo, &args)
            .map_err(|e| format!("cannot set the folder aside to remove it: {e}"))?;
        let back = |why: String| {
            // Git can have come as far as the end of the folder.
            if !present(&held) {
                return why;
            }
            match self.bring_back(repo, &report.path, &report.branch) {
                Ok(()) => why,
                Err(e) => format!("{why}; the folder is now at {}, and {e}", held.display()),
            }
        };
        // Once more a look at the folder, which has to be at the commit `at`. While `uncommitted` is
        // true, all of its uncommitted files must have landed.
        let look = |at: Option<&String>, uncommitted: bool| {
            let mut changes = Vec::new();
            match head_of(&held) {
                Ok(head) if Some(&head) == at => {}
                Ok(head) => changes.push(format!("it now has commit {head} checked out")),
                Err(error) => changes.push(format!("cannot read the folder's HEAD: {error}")),
            }
            if let Some(before) = landed {
                let now = self.as_landed(repo, &held, &report.call, &report.base_commit);
                changes.extend(match now {
                    Ok(now) if before.is_same(&now) => None,
                    Ok(_) | Err(None) => Some("not all files in it have landed any more".into()),
                    Err(why) => why,
                });
            }
            let mut build_output = 0;
            match folder_status(&held) {
                Ok(status) => {
                    if status.changed > 0 && !uncommitted {
                        changes.push(plural(status.changed, "uncommitted changed file"));
                    }
                    build_output = status.count(IgnoredKind::BuildOutput);
                    let other = status.ignored.len() - build_output;
                    if other > 0 {
                        changes.push(format!(
                            "{} that removal would delete (not verified build output)",
                            plural(other, "ignored file or folder")
                        ));
                    }
                    changes.extend(unseen(&held));
                    if rule == Rule::Untouched {
                        changes.extend(trace(&held, report, &status.ignored));
                    }
                }
                Err(error) => changes.push(format!("cannot read the folder's status: {error}")),
            }
            (build_output, changes)
        };
        let mut examined = report.folder_head.as_ref().or(report.branch_tip.as_ref());
        let mut found = None;
        if let Some(landed) = landed {
            observe(Moment::Moved, &held);
            found = Some(look(examined, true)).filter(|(_, changes)| !changes.is_empty());
            if found.is_none() {
                let noted = landed::note(&held, landed).map_err(&back)?;
                observe(Moment::Noted, &held);
                let was_at = landed::commit_as_landed(&held, landed, noted)
                    .map_err(|e| back(format!("cannot commit what has landed: {e}")))?;
                if examined == Some(&was_at) {
                    examined = Some(landed.all());
                } else {
                    let commit = format!("it now has commit {was_at} checked out");
                    found = Some((0, vec![commit]));
                }
                observe(Moment::Committed, &held);
            }
        }
        // The last look at the folder. Nothing but the removal itself follows it.
        let (build_output, changes) = found.unwrap_or_else(|| look(examined, false));
        if !changes.is_empty() {
            let why = format!(
                "the folder changed after it was examined: {}",
                changes.join("; ")
            );
            let why = back(why);
            return if present(&held) {
                Err(why)
            } else {
                Ok(SetAside::Changed(vec![why]))
            };
        }
        let mut with_it: Vec<String> = landed.map(AsLanded::told).into_iter().collect();
        with_it.extend(goes_too(&held, build_output));
        let mark = begin(&report.path, &held).map_err(&back)?;
        observe(Moment::SetAside, &held);
        match remove_worktree(repo, &held, false, Some(mark)) {
            Ok(()) => Ok(SetAside::Removed(with_it)),
            Err(e) => {
                // Git has found a change, and deleted nothing. It says to use `--force` then, and
                // that would lose what has come.
                let changed = landed.is_some() && e.contains("--force");
                if changed {
                    let _ = fs::remove_file(report.path.with_extension(BEGUN));
                }
                let why = back(format!("cannot remove the folder: {e}"));
                match changed && !present(&held) {
                    true => Ok(SetAside::Changed(vec![
                        "the folder changed while it was removed, so it is back".into(),
                    ])),
                    false => Err(why),
                }
            }
        }
    }

    /// For a clean folder an agent switched to another branch, whose checked-out commit the
    /// source checkout's HEAD already contains: which branches go with it. A branch is deleted
    /// only when HEAD contains it; the agent's branch only when it was made during this run.
    fn branch_plan(
        &self,
        repo: &Path,
        sidecar: &Path,
        report: &WorktreeReport,
    ) -> Result<BranchPlan, String> {
        let mut plan = BranchPlan::default();
        let kept = |branch: &str, count: usize| {
            format!(
                "branch {branch} kept: {} not contained in the source checkout's HEAD",
                plural(count, "commit")
            )
        };
        let recorded = format!("refs/heads/{}", report.branch);
        if report.branch_exists {
            match unmerged(repo, &[&recorded], &report.start_merges)? {
                0 => plan.recorded = true,
                count => plan.kept.push(kept(&report.branch, count)),
            }
        }
        if let Some(agent) = &report.folder_branch {
            let reference = format!("refs/heads/{agent}");
            // The run's own branch was made when its worktree was; the sidecar file is no
            // older than that.
            let since = match reflog_creation(repo, &report.branch) {
                Creation::At(at) => Some(at),
                _ => sidecar
                    .metadata()
                    .and_then(|meta| meta.modified())
                    .ok()
                    .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                    .and_then(|at| i64::try_from(at.as_secs()).ok()),
            };
            // A branch counts as made in the run only when its reflog still holds its creation,
            // dated no earlier than the run's own branch. Otherwise it may have existed before.
            let unsure = match (reflog_creation(repo, agent), since) {
                (Creation::At(created), Some(since)) if created >= since => None,
                (Creation::At(_), Some(_)) => {
                    Some("its reflog shows it was created before this run's worktree")
                }
                (Creation::At(_), None) => {
                    Some("Talaria cannot tell when this run's worktree was made")
                }
                (Creation::Expired, _) => Some(
                    "its reflog no longer holds its creation (older entries expired), so Talaria cannot tell that an agent of this run created it",
                ),
                (Creation::Unknown, _) => Some(
                    "Talaria can read no reflog entry for it, so it cannot tell that an agent of this run created it",
                ),
            };
            match unsure {
                Some(why) => plan.kept.push(format!("branch {agent} kept: {why}")),
                None => match unmerged(repo, &[&reference], &report.start_merges)? {
                    0 => plan.agent_branch = Some(agent.clone()),
                    count => plan.kept.push(kept(agent, count)),
                },
            }
        }
        Ok(plan)
    }

    /// Remove a switched folder, then the branches its plan names, with the safe forms only.
    /// The record stays while the run's own branch does, so the branch is still listed.
    fn delete_switched(
        &self,
        repo: &Path,
        sidecar: &Path,
        report: &WorktreeReport,
        plan: &BranchPlan,
    ) -> Result<(), String> {
        remove_worktree(repo, &report.path, false, None)
            .map_err(|e| format!("cannot remove the folder: {e}"))?;
        let delete = |branch: &str| {
            delete_merged(repo, branch, &report.start_merges)
                .map_err(|e| format!("the folder is gone but branch {branch} stays: {e}"))
        };
        if plan.recorded {
            delete(&report.branch)?;
        }
        if let Some(agent) = &plan.agent_branch {
            delete(agent)?;
        }
        if Self::branch_exists(repo, &report.branch)? {
            return Ok(());
        }
        fs::remove_file(sidecar).map_err(|e| format!("cannot remove the provenance record: {e}"))
    }

    /// Folder first, then branch, then the record, so a failure leaves what is needed to retry.
    fn delete(
        &self,
        repo: &Path,
        sidecar: &Path,
        report: &WorktreeReport,
        rule: Rule,
    ) -> Result<(), String> {
        let force = rule == Rule::Force;
        if report.folder_exists {
            remove_worktree(repo, &report.path, force, None)
                .map_err(|e| format!("cannot remove the folder: {e}"))?;
        }
        // A folder can be gone while Git still knows it, also from where it was set aside.
        // `worktree remove` on its path drops only this entry; a bare `worktree prune` would drop
        // every stale entry in the repository.
        for place in [&report.path, &aside(&report.path)] {
            if !present(place) && Self::registered(repo, place)? {
                remove_worktree(repo, place, force, None)
                    .map_err(|e| format!("cannot drop the worktree entry: {e}"))?;
            }
        }
        if Self::branch_exists(repo, &report.branch)? {
            // The safe form refuses a branch whose work HEAD lacks; only --force discards it.
            let deleted = if force {
                let args = ["branch", "-D", "--", &report.branch].map(OsStr::new);
                checked(repo, &args).map(drop)
            } else {
                delete_merged(repo, &report.branch, &report.start_merges)
            };
            deleted.map_err(|e| format!("the folder is gone but the branch stays: {e}"))?;
        }
        if rule != Rule::Untouched {
            let _ = fs::remove_file(report.path.with_extension(BEGUN));
        }
        fs::remove_file(sidecar).map_err(|e| format!("cannot remove the provenance record: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(repo: &Path, args: &[&str]) -> String {
        let args: Vec<&OsStr> = args.iter().map(|a| OsStr::new(*a)).collect();
        text(repo, &args).unwrap_or_else(|e| panic!("git {args:?}: {e}"))
    }

    /// For a command that writes a commit: Git may know no name for this machine.
    fn git_as_test(repo: &Path, args: &[&str]) -> String {
        let who = [
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ];
        git(repo, &[&who[..], args].concat())
    }

    fn commit(repo: &Path, name: &str) {
        fs::write(repo.join(name), name).unwrap();
        git(repo, &["add", "--", name]);
        git_as_test(repo, &["commit", "-m", name]);
    }

    struct Fixture {
        _temp: tempfile::TempDir,
        repo: PathBuf,
        run: PathBuf,
        provider: GitWorktrees,
    }

    fn fixture() -> Fixture {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-b", "main"]);
        commit(&repo, "base.txt");
        let run = temp.path().join("run1");
        fs::create_dir(&run).unwrap();
        let provider = GitWorktrees::new(run.clone(), repo.clone(), "run1".into());
        let repo = canonical(&repo).unwrap();
        let run = canonical(&run).unwrap();
        Fixture {
            _temp: temp,
            repo,
            run,
            provider,
        }
    }

    impl Fixture {
        fn tree(&self, occurrence: u32) -> PathBuf {
            self.provider.for_call(&"a".repeat(64), occurrence).unwrap()
        }
        fn actions(&self, force: bool, dry_run: bool) -> Vec<(String, CleanupAction)> {
            self.provider
                .clean_up(force, dry_run)
                .unwrap()
                .into_iter()
                .map(|e| (e.worktree.call, e.action))
                .collect()
        }
        fn branch(&self, occurrence: u32) -> String {
            format!("talaria/wf/run1/{}-{occurrence}", "a".repeat(64))
        }
        fn has_branch(&self, occurrence: u32) -> bool {
            GitWorktrees::branch_exists(&self.repo, &self.branch(occurrence)).unwrap()
        }
        fn sidecar(&self, occurrence: u32) -> PathBuf {
            self.run
                .join("worktrees")
                .join(format!("{}-{occurrence}.json", "a".repeat(64)))
        }
    }

    #[test]
    fn a_clean_merged_worktree_is_removed_with_its_branch_and_record() {
        let f = fixture();
        let tree = f.tree(0);
        let report = f.provider.inspect().unwrap().remove(0);
        assert!(report.folder_exists && report.branch_exists);
        assert_eq!((report.changed_files, report.unmerged_commits), (0, 0));
        assert_eq!(f.actions(false, false)[0].1, CleanupAction::Removed);
        assert!(!tree.exists());
        assert!(!f.has_branch(0));
        assert!(!f.sidecar(0).exists());
        assert!(f.provider.inspect().unwrap().is_empty());
    }

    #[test]
    fn a_branch_merged_into_head_is_removed_even_though_it_has_commits() {
        let f = fixture();
        let tree = f.tree(0);
        commit(&tree, "work.txt");
        assert_eq!(f.provider.inspect().unwrap()[0].unmerged_commits, 1);
        git(&f.repo, &["merge", "--ff-only", &f.branch(0)]);
        assert_eq!(f.provider.inspect().unwrap()[0].unmerged_commits, 0);
        assert_eq!(f.actions(false, false)[0].1, CleanupAction::Removed);
        assert!(!f.has_branch(0) && !tree.exists());
    }

    #[test]
    fn a_worktree_that_started_from_joined_work_goes_once_that_work_is_merged() {
        let f = fixture();
        let made = [0, 1].map(|n| {
            commit(&f.tree(n), &format!("work-{n}.txt"));
            f.branch(n)
        });
        // As the join of an agent's start makes it.
        let files = git(&f.repo, &["merge-tree", "--write-tree", &made[0], &made[1]]);
        let args = ["-p", &made[0], "-p", &made[1], "-m", "Join"];
        let args = [&["commit-tree", files.trim()], &args[..]].concat();
        let joined = git_as_test(&f.repo, &args);
        let joined = joined.trim().to_owned();
        let start = Start {
            original: git(&f.repo, &["rev-parse", "HEAD"]).trim().to_owned(),
            merges: vec![joined.clone()],
            ..Start::default()
        };
        let from = Some((joined, start));
        let digest = "a".repeat(64);
        f.provider.for_call_from(&digest, 2, from).unwrap();
        let removed = |f: &Fixture| f.actions(false, false).pop().unwrap().1;
        // The work of both is in its branch too, and in no other place that counts.
        assert_eq!(f.provider.inspect().unwrap()[2].unmerged_commits, 2);
        assert_eq!(removed(&f), CleanupAction::Kept);
        for branch in &made {
            git_as_test(&f.repo, &["merge", "-q", "--no-edit", branch]);
        }
        assert_eq!(f.provider.inspect().unwrap()[2].unmerged_commits, 0);
        assert_eq!(removed(&f), CleanupAction::Removed);
        assert!(!f.has_branch(2) && !f.sidecar(2).exists());
    }

    #[test]
    fn a_worktree_with_a_start_is_made_after_git_failed_halfway() {
        let f = fixture();
        let original = git(&f.repo, &["rev-parse", "HEAD"]).trim().to_owned();
        let start = Start {
            original: original.clone(),
            ..Start::default()
        };
        let digest = "a".repeat(64);
        let make = |from| f.provider.for_call_from(&digest, 0, from);
        // Git makes the branch before it needs this place for a folder.
        let place = f.repo.join(".git/worktrees");
        fs::write(&place, "").unwrap();
        assert!(make(Some((original, start.clone()))).is_err());
        assert!(f.has_branch(0));
        fs::remove_file(&place).unwrap();
        commit(&f.repo, "newer.txt");
        assert!(!make(None).unwrap().join("newer.txt").exists());
        assert_eq!(f.provider.start_of(&digest, 0), Some(Some(start)));
    }

    #[test]
    fn a_git_setting_that_hides_untracked_files_does_not_make_a_folder_look_empty() {
        let f = fixture();
        let tree = f.tree(0);
        git(&tree, &["config", "status.showUntrackedFiles", "no"]);
        fs::write(tree.join("new.txt"), "x").unwrap();
        let entry = f.provider.clean_up(false, false).unwrap().remove(0);
        assert_eq!(entry.action, CleanupAction::Kept);
        assert_eq!(entry.worktree.changed_files, 1);
        assert!(tree.join("new.txt").exists());
    }

    #[test]
    fn a_dirty_worktree_is_kept_with_its_changed_file_count() {
        let f = fixture();
        let tree = f.tree(0);
        fs::write(tree.join("new.txt"), "x").unwrap();
        fs::write(tree.join("base.txt"), "edited").unwrap();
        let entry = f.provider.clean_up(false, false).unwrap().remove(0);
        assert_eq!(entry.action, CleanupAction::Kept);
        assert_eq!(entry.worktree.changed_files, 2);
        assert!(
            entry
                .reasons
                .join(" ")
                .contains("2 uncommitted changed files")
        );
        assert!(tree.join("new.txt").exists());
        assert!(f.has_branch(0) && f.sidecar(0).exists());
    }

    #[test]
    fn a_worktree_with_unmerged_commits_is_kept_and_its_branch_survives() {
        let f = fixture();
        let tree = f.tree(0);
        commit(&tree, "work.txt");
        let entry = f.provider.clean_up(false, false).unwrap().remove(0);
        assert_eq!(entry.action, CleanupAction::Kept);
        assert_eq!(entry.worktree.unmerged_commits, 1);
        assert!(entry.reasons.join(" ").contains("1 commit not contained"));
        assert!(tree.exists() && f.has_branch(0));
    }

    #[test]
    fn commits_made_on_a_detached_head_in_the_folder_count_as_unmerged() {
        let f = fixture();
        let tree = f.tree(0);
        git(&tree, &["checkout", "--detach"]);
        commit(&tree, "work.txt");
        let entry = f.provider.clean_up(false, false).unwrap().remove(0);
        assert_eq!(entry.action, CleanupAction::Kept);
        assert_eq!(entry.worktree.unmerged_commits, 1);
        assert!(tree.join("work.txt").exists());
    }

    #[test]
    fn force_removes_dirty_and_unmerged_work_and_says_what_was_discarded() {
        let f = fixture();
        let tree = f.tree(0);
        commit(&tree, "work.txt");
        fs::write(tree.join("new.txt"), "x").unwrap();
        let tip = f.provider.inspect().unwrap()[0].branch_tip.clone().unwrap();
        let entry = f.provider.clean_up(true, false).unwrap().remove(0);
        assert_eq!(entry.action, CleanupAction::Removed);
        let said = entry.discarded.join("\n");
        assert!(said.contains("1 uncommitted changed file"), "{said}");
        assert!(
            said.contains("1 commit not in the source checkout's HEAD"),
            "{said}"
        );
        assert!(said.contains(&tip), "{said}");
        assert!(!tree.exists() && !f.has_branch(0) && !f.sidecar(0).exists());
    }

    /// One entry for the only worktree of `f`, from each command that removes: `remove` with and
    /// without `--force`, and `prune`.
    type Removal = fn(&Fixture, bool) -> CleanupEntry;
    const SAFE: Removal = |f, dry_run| f.provider.clean_up(false, dry_run).unwrap().remove(0);
    const FORCE: Removal = |f, dry_run| f.provider.clean_up(true, dry_run).unwrap().remove(0);
    const PRUNE: Removal = |f, dry_run| {
        let mut entries = f.provider.prune(dry_run, &mut |_, _| Vec::new()).unwrap();
        entries.remove(0)
    };

    /// A submodule named `library` in the source checkout's HEAD. No worktree has it set up.
    fn add_submodule(f: &Fixture) {
        let entry = format!("160000,{},library", head_of(&f.repo).unwrap());
        git(&f.repo, &["update-index", "--add", "--cacheinfo", &entry]);
        fs::create_dir(f.repo.join("library")).unwrap();
        commit(&f.repo, "more.txt");
    }

    /// Every removal but a forced one leaves the worktree of `f` alone and says `why`, and a
    /// forced one names it.
    fn only_force_removes(f: &Fixture, tree: &Path, why: &str) {
        assert_eq!(git(tree, &["status", "--porcelain"]), "", "{why}");
        for removal in [SAFE, PRUNE] {
            for dry_run in [true, false] {
                let entry = removal(f, dry_run);
                assert_eq!(entry.action, CleanupAction::Kept, "{why}: {entry:?}");
                assert!(entry.reasons.join("; ").contains(why), "{why}: {entry:?}");
                assert!(tree.exists(), "{why}");
            }
        }
        for (dry_run, action) in [
            (true, CleanupAction::WouldRemove),
            (false, CleanupAction::Removed),
        ] {
            let entry = FORCE(f, dry_run);
            assert_eq!(entry.action, action, "{why}: {entry:?}");
            assert!(entry.discarded.join("; ").contains(why), "{why}: {entry:?}");
        }
        assert!(!tree.exists(), "{why}");
    }

    #[test]
    fn work_that_git_status_does_not_show_keeps_a_folder_and_force_names_it() {
        type Hide = fn(&Path);
        let cases: &[(&str, Hide)] = &[
            (
                "a submodule, which git status may not show: library",
                |tree| {
                    fs::write(tree.join("library/new.txt"), "work").unwrap();
                },
            ),
            ("because Git was told to overlook them: base.txt", |tree| {
                git(tree, &["update-index", "--assume-unchanged", "base.txt"]);
                fs::write(tree.join("base.txt"), "work").unwrap();
            }),
            ("because Git was told to overlook them: base.txt", |tree| {
                git(tree, &["update-index", "--skip-worktree", "base.txt"]);
                fs::write(tree.join("base.txt"), "work").unwrap();
            }),
            ("refs/worktree/mine", |tree| {
                git(tree, &["update-ref", "refs/worktree/mine", "HEAD"]);
            }),
            ("worktree in it: target/old", |tree| {
                git(tree, &["worktree", "add", "--detach", "target/old"]);
            }),
            ("worktree in it: target/deep/bare", |tree| {
                git(tree, &["init", "--bare", "target/deep/bare"]);
            }),
            ("worktree in it: docs", |tree| {
                git(tree, &["init", "docs"]);
            }),
        ];
        for (why, hide) in cases {
            let f = fixture();
            ignore_in_source(&f);
            fs::create_dir(f.repo.join("docs")).unwrap();
            commit(&f.repo, "docs/guide.txt");
            add_submodule(&f);
            let tree = f.tree(0);
            fs::create_dir(tree.join("target")).unwrap();
            fs::write(tree.join("target/CACHEDIR.TAG"), "").unwrap();
            hide(&tree);
            only_force_removes(&f, &tree, why);
        }
    }

    /// Git warns, reports nothing and ends well, as it does for a folder it may not open.
    #[cfg(unix)]
    #[test]
    fn a_warning_of_git_status_keeps_a_folder() {
        let f = fixture();
        std::os::unix::fs::symlink("nowhere", f.repo.join(".gitignore")).unwrap();
        git(&f.repo, &["add", ".gitignore"]);
        fs::create_dir(f.repo.join("docs")).unwrap();
        commit(&f.repo, "docs/guide.txt");
        let tree = f.tree(0);
        only_force_removes(&f, &tree, "unable to access '.gitignore'");
    }

    /// The merge puts the change aside in a commit that only its own data names.
    #[test]
    fn a_change_that_an_unfinished_merge_set_aside_keeps_a_folder() {
        let f = fixture();
        let tree = f.tree(0);
        let identity = ["-c", "user.name=T", "-c", "user.email=t@example.invalid"];
        let other = ["commit-tree", "-p", "HEAD", "-m", "other", "HEAD^{tree}"];
        let other = git(&tree, &[&identity[..], &other].concat());
        fs::write(tree.join("base.txt"), "work").unwrap();
        let merge = ["merge", "--no-commit", "--no-ff", "--autostash", &other];
        git(&tree, &[&identity[..], &merge].concat());
        only_force_removes(&f, &tree, "set uncommitted changes aside in commit ");
    }

    #[test]
    fn another_commit_for_a_submodule_counts_as_a_change() {
        let f = fixture();
        add_submodule(&f);
        let tree = f.tree(0);
        let entry = format!("160000,{},library", head_of(&f.repo).unwrap());
        git(&tree, &["update-index", "--cacheinfo", &entry]);
        for removal in [SAFE, PRUNE] {
            let entry = removal(&f, false);
            assert_eq!(entry.action, CleanupAction::Kept, "{entry:?}");
        }
        let said = FORCE(&f, false).discarded.join("; ");
        assert!(said.contains("1 uncommitted changed file"), "{said}");
    }

    #[test]
    fn a_removal_names_the_commits_that_no_branch_holds() {
        for removal in [SAFE, PRUNE, FORCE] {
            let f = fixture();
            let tree = f.tree(0);
            let base = head_of(&tree).unwrap();
            let taken_back = |names: &[&str]| {
                for name in names {
                    commit(&tree, name);
                }
                let tip = head_of(&tree).unwrap();
                git(&tree, &["reset", "--hard", &base]);
                tip
            };
            let tip = taken_back(&["one.txt", "two.txt"]);
            let kept = taken_back(&["kept.txt"]);
            git(&f.repo, &["branch", "holds-it", &kept]);
            // Git has already deleted this one, so nobody can bring it back.
            let gone = taken_back(&["gone.txt"]);
            let (folder, file) = gone.split_at(2);
            fs::remove_file(f.repo.join(".git/objects").join(folder).join(file)).unwrap();
            let named = |entry: CleanupEntry| {
                let lines = entry.discarded.into_iter();
                lines.filter(|line| line.contains("no branch")).collect()
            };
            let would: Vec<String> = named(removal(&f, true));
            let did: Vec<String> = named(removal(&f, false));
            assert_eq!(would.len(), 1, "{would:?}");
            assert!(would[0].contains(&tip), "{would:?}");
            assert_eq!(did, would);
            assert!(!tree.exists());
            git(&f.repo, &["branch", "again", &tip]);
            assert_eq!(git(&f.repo, &["show", "again:one.txt"]), "one.txt");
        }
    }

    #[test]
    fn a_sparse_checkout_and_a_stash_do_not_keep_a_folder() {
        for removal in [SAFE, PRUNE] {
            let f = fixture();
            add_submodule(&f);
            let tree = f.tree(0);
            fs::write(tree.join("base.txt"), "later").unwrap();
            git(&tree, &["stash", "push"]);
            git(&tree, &["sparse-checkout", "set", "--no-cone", "more.txt"]);
            assert!(!tree.join("base.txt").exists());
            let entry = removal(&f, false);
            assert_eq!(entry.action, CleanupAction::Removed, "{entry:?}");
            assert!(entry.discarded.is_empty(), "{entry:?}");
            // The stash belongs to the repository, so it is still there.
            assert_eq!(git(&f.repo, &["show", "stash@{0}:base.txt"]), "later");
        }
    }

    #[test]
    fn dry_run_decides_but_changes_nothing() {
        let f = fixture();
        let clean = f.tree(0);
        let dirty = f.tree(1);
        fs::write(dirty.join("new.txt"), "x").unwrap();
        let rows = f.actions(false, true);
        assert_eq!(rows[0].1, CleanupAction::WouldRemove);
        assert_eq!(rows[1].1, CleanupAction::Kept);
        let forced = f.provider.clean_up(true, true).unwrap();
        assert!(
            forced
                .iter()
                .all(|e| e.action == CleanupAction::WouldRemove)
        );
        assert!(
            forced[1].discarded[0].contains("1 uncommitted changed file"),
            "{:?}",
            forced[1].discarded
        );
        assert!(clean.exists() && dirty.exists());
        assert!(f.has_branch(0) && f.has_branch(1));
        assert!(f.sidecar(0).exists() && f.sidecar(1).exists());
    }

    #[test]
    fn a_missing_folder_with_a_merged_branch_is_cleaned_up_too() {
        let f = fixture();
        let tree = f.tree(0);
        fs::remove_dir_all(&tree).unwrap();
        let report = f.provider.inspect().unwrap().remove(0);
        assert!(!report.folder_exists && report.branch_exists);
        assert_eq!(f.actions(false, false)[0].1, CleanupAction::Removed);
        assert!(!f.has_branch(0) && !f.sidecar(0).exists());
    }

    /// Without its folder, a commit on no branch and a staged file are only in Git's data of it.
    #[test]
    fn what_only_git_still_has_of_a_missing_folder_is_named_and_keeps_it() {
        type Work = fn(&Path) -> String;
        let cases: &[(&str, Work)] = &[
            ("no branch", |tree| {
                git(tree, &["checkout", "--detach"]);
                commit(tree, "work.txt");
                fs::remove_file(git_data(tree).unwrap().join("logs/HEAD")).unwrap();
                head_of(tree).unwrap()
            }),
            ("taken back", |tree| {
                commit(tree, "work.txt");
                let work = head_of(tree).unwrap();
                git(tree, &["reset", "--hard", "HEAD~1"]);
                work
            }),
            ("own ref", |tree| {
                commit(tree, "work.txt");
                let work = head_of(tree).unwrap();
                git(tree, &["update-ref", "refs/worktree/mine", &work]);
                git(tree, &["reset", "--hard", "HEAD~1"]);
                // Git forgets what its logs say after a while.
                fs::remove_file(git_data(tree).unwrap().join("logs/HEAD")).unwrap();
                work
            }),
            ("staged", |tree| {
                fs::write(tree.join("staged.txt"), "work").unwrap();
                git(tree, &["add", "staged.txt"]);
                "staged.txt".into()
            }),
        ];
        for (what, work) in cases {
            for moved in [true, false] {
                let f = fixture();
                let tree = f.tree(0);
                let work = work(&tree);
                let away = f.repo.with_file_name("away");
                fs::rename(&tree, &away).unwrap();
                if !moved {
                    fs::remove_dir_all(&away).unwrap();
                }
                for removal in [SAFE, PRUNE] {
                    for dry_run in [true, false] {
                        let entry = removal(&f, dry_run);
                        assert_eq!(entry.action, CleanupAction::Kept, "{what}: {entry:?}");
                        assert!(entry.reasons[0].contains(&work), "{what}: {entry:?}");
                    }
                }
                assert!(!moved || head_of(&away).is_ok(), "{what}");
                for dry_run in [true, false] {
                    let entry = FORCE(&f, dry_run);
                    assert!(entry.discarded[0].contains(&work), "{what}: {entry:?}");
                }
                assert!(!f.sidecar(0).exists() && !f.has_branch(0), "{what}");
            }
        }
    }

    #[test]
    fn a_missing_folder_whose_commits_are_on_a_branch_is_cleaned_up() {
        for removal in [SAFE, PRUNE] {
            let f = fixture();
            let tree = f.tree(0);
            git(&tree, &["checkout", "-b", "mine"]);
            commit(&tree, "work.txt");
            git(&tree, &["checkout", "--detach"]);
            git(&tree, &["rm", "base.txt"]);
            fs::remove_dir_all(&tree).unwrap();
            let entry = removal(&f, false);
            assert_eq!(entry.action, CleanupAction::Removed, "{entry:?}");
            assert_eq!(git(&f.repo, &["show", "mine:work.txt"]), "work.txt");
            assert!(!f.has_branch(0) && !f.sidecar(0).exists());
        }
    }

    /// Git deletes its data after the folder, and a kill can stop it there.
    #[test]
    fn a_removal_that_git_nearly_finished_is_finished() {
        for file in ["HEAD", "commondir", "index", "logs/HEAD"] {
            let f = fixture();
            let tree = f.tree(0);
            let data = git_data(&tree).unwrap();
            fs::remove_dir_all(&tree).unwrap();
            fs::remove_file(data.join(file)).unwrap();
            let entry = PRUNE(&f, false);
            assert_eq!(entry.action, CleanupAction::Removed, "{file}: {entry:?}");
            assert!(!data.exists() && !f.has_branch(0), "{file}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_is_a_link_out_of_the_worktrees_folder_is_never_touched() {
        let f = fixture();
        let tree = f.tree(0);
        // Move the real worktree out of the run and leave a link where it was.
        let outside = f.repo.parent().unwrap().join("elsewhere");
        fs::rename(&tree, &outside).unwrap();
        std::os::unix::fs::symlink(&outside, &tree).unwrap();
        fs::write(outside.join("precious.txt"), "keep").unwrap();
        for force in [false, true] {
            let entry = f.provider.clean_up(force, false).unwrap().remove(0);
            assert_eq!(entry.action, CleanupAction::Kept, "force={force}");
            assert!(
                entry
                    .reasons
                    .join(" ")
                    .contains("outside this run's worktrees folder")
            );
        }
        assert!(outside.join("precious.txt").exists());
        assert!(f.has_branch(0) && f.sidecar(0).exists());
        let report = f.provider.inspect().unwrap().remove(0);
        assert_eq!(report.changed_files, 0, "no git ran in the foreign folder");
    }

    #[cfg(unix)]
    #[test]
    fn a_worktrees_folder_that_is_a_link_elsewhere_is_refused() {
        let f = fixture();
        f.tree(0);
        let moved = f.repo.parent().unwrap().join("moved-worktrees");
        fs::rename(f.run.join("worktrees"), &moved).unwrap();
        std::os::unix::fs::symlink(&moved, f.run.join("worktrees")).unwrap();
        assert!(f.provider.inspect().is_err());
        assert!(f.provider.clean_up(true, false).is_err());
        assert!(moved.read_dir().unwrap().count() >= 2);
    }

    #[test]
    fn a_branch_outside_the_runs_prefix_is_never_deleted() {
        let f = fixture();
        f.tree(0);
        git(&f.repo, &["branch", "talaria/wf/other/keep"]);
        git(&f.repo, &["branch", "feature"]);
        f.provider.clean_up(true, false).unwrap();
        assert!(GitWorktrees::branch_exists(&f.repo, "talaria/wf/other/keep").unwrap());
        assert!(GitWorktrees::branch_exists(&f.repo, "feature").unwrap());
    }

    #[test]
    fn a_sidecar_naming_another_branch_is_not_listed_or_removed() {
        let f = fixture();
        f.tree(0);
        git(&f.repo, &["branch", "feature"]);
        let file = f.sidecar(0);
        let mut side = Sidecar::read(&file).unwrap();
        side.branch = "feature".into();
        side.publish(&file).unwrap();
        assert!(f.provider.inspect().unwrap().is_empty());
        assert!(f.provider.clean_up(true, false).unwrap().is_empty());
        assert!(GitWorktrees::branch_exists(&f.repo, "feature").unwrap());
    }

    /// The agent's own branch in the folder, with one commit the source checkout then merges.
    fn switch_and_merge(f: &Fixture, tree: &Path) {
        git(tree, &["switch", "-c", "agent-own"]);
        commit(tree, "work.txt");
        git(&f.repo, &["merge", "--ff-only", "agent-own"]);
    }

    #[test]
    fn a_clean_switched_folder_whose_work_is_merged_is_removed_with_both_branches() {
        let f = fixture();
        let tree = f.tree(0);
        switch_and_merge(&f, &tree);
        let report = f.provider.inspect().unwrap().remove(0);
        assert_eq!(report.folder_branch.as_deref(), Some("agent-own"));
        // The dry run makes the same decision and changes nothing.
        let preview = f.provider.clean_up(false, true).unwrap().remove(0);
        assert_eq!(preview.action, CleanupAction::WouldRemove, "{preview:?}");
        assert_eq!(
            preview.deleted_branches,
            vec![f.branch(0), "agent-own".to_string()]
        );
        assert!(tree.exists() && f.has_branch(0));
        let done = f.provider.clean_up(false, false).unwrap().remove(0);
        assert_eq!(done.action, CleanupAction::Removed, "{done:?}");
        assert_eq!(done.deleted_branches, preview.deleted_branches);
        assert!(done.kept_branches.is_empty());
        assert!(!tree.exists() && !f.has_branch(0) && !f.sidecar(0).exists());
        assert!(!GitWorktrees::branch_exists(&f.repo, "agent-own").unwrap());
    }

    #[test]
    fn a_switched_folder_with_unmerged_or_uncommitted_work_is_kept() {
        let f = fixture();
        let tree = f.tree(0);
        git(&tree, &["switch", "-c", "agent-own"]);
        commit(&tree, "work.txt");
        for dry_run in [true, false] {
            let entry = f.provider.clean_up(false, dry_run).unwrap().remove(0);
            assert_eq!(entry.action, CleanupAction::Kept);
            let said = entry.reasons.join(" ");
            assert!(
                said.contains("(branch agent-own) has 1 commit not contained"),
                "{said}"
            );
            assert!(!said.contains("recorded branch"), "{said}");
        }
        git(&f.repo, &["merge", "--ff-only", "agent-own"]);
        fs::write(tree.join("new.txt"), "x").unwrap();
        let entry = f.provider.clean_up(false, false).unwrap().remove(0);
        assert_eq!(entry.action, CleanupAction::Kept);
        assert!(
            entry
                .reasons
                .join(" ")
                .contains("1 uncommitted changed file")
        );
        assert!(tree.join("new.txt").exists());
        assert!(GitWorktrees::branch_exists(&f.repo, "agent-own").unwrap());
    }

    #[test]
    fn an_unmerged_recorded_branch_is_kept_when_the_switched_folder_goes() {
        let f = fixture();
        let tree = f.tree(0);
        // Work committed on the run's branch, then the folder moved to a fresh branch at base.
        commit(&tree, "abandoned.txt");
        let base = git(&f.repo, &["rev-parse", "HEAD"]);
        git(&tree, &["switch", "-c", "agent-own", &base]);
        let entry = f.provider.clean_up(false, false).unwrap().remove(0);
        assert_eq!(entry.action, CleanupAction::Removed, "{entry:?}");
        assert_eq!(entry.deleted_branches, vec!["agent-own".to_string()]);
        let kept = entry.kept_branches.join(" ");
        assert!(
            kept.contains(&format!(
                "branch {} kept: 1 commit not contained",
                f.branch(0)
            )),
            "{kept}"
        );
        assert!(!tree.exists());
        // Never force-deleted: the branch and its record stay, so it is still listed.
        assert!(f.has_branch(0) && f.sidecar(0).exists());
        let report = f.provider.inspect().unwrap().remove(0);
        assert!(!report.folder_exists && report.unmerged_commits == 1);
    }

    #[test]
    fn a_branch_that_existed_before_the_run_is_never_deleted() {
        let f = fixture();
        // A branch made long before the run's worktree: its reflog says so.
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&f.repo)
            .args(["branch", "older-feature"])
            .env("GIT_COMMITTER_DATE", "@1000000000 +0000")
            .status()
            .unwrap();
        assert!(status.success());
        let tree = f.tree(0);
        git(&tree, &["switch", "older-feature"]);
        let entry = f.provider.clean_up(false, false).unwrap().remove(0);
        assert_eq!(entry.action, CleanupAction::Removed, "{entry:?}");
        assert_eq!(entry.deleted_branches, vec![f.branch(0)]);
        assert!(
            entry
                .kept_branches
                .join(" ")
                .contains("branch older-feature kept: its reflog shows it was created before"),
            "{entry:?}"
        );
        assert!(GitWorktrees::branch_exists(&f.repo, "older-feature").unwrap());
        assert!(!tree.exists() && !f.sidecar(0).exists());
    }

    #[test]
    fn a_branch_whose_reflog_expired_before_the_run_is_never_deleted() {
        let f = fixture();
        // An old branch whose reflog Git has since expired, so its creation entry is gone.
        git(&f.repo, &["branch", "old-release"]);
        git(
            &f.repo,
            &["reflog", "expire", "--expire=now", "refs/heads/old-release"],
        );
        let tree = f.tree(0);
        // During the run an agent moves it forward: its only reflog entry is now dated inside
        // the run, but it records an update, not a creation.
        git(&tree, &["switch", "old-release"]);
        commit(&tree, "release-fix.txt");
        git(&f.repo, &["merge", "--ff-only", "old-release"]);
        for dry_run in [true, false] {
            let entry = f.provider.clean_up(false, dry_run).unwrap().remove(0);
            assert_eq!(
                entry.deleted_branches,
                vec![f.branch(0)],
                "dry run {dry_run}: {entry:?}"
            );
            assert!(
                entry.kept_branches.join(" ").contains(
                    "branch old-release kept: its reflog no longer holds its creation (older entries expired)"
                ),
                "{entry:?}"
            );
        }
        assert!(GitWorktrees::branch_exists(&f.repo, "old-release").unwrap());
        assert!(!tree.exists());
        // A branch the agent made during the run still goes, as before.
        let other = f.tree(1);
        git(&other, &["switch", "-c", "agent-new"]);
        commit(&other, "new.txt");
        git(&f.repo, &["merge", "--ff-only", "agent-new"]);
        let entry = f.provider.clean_up(false, false).unwrap().remove(0);
        assert!(
            entry.deleted_branches.contains(&"agent-new".to_string()),
            "{entry:?}"
        );
    }

    #[test]
    fn a_switched_folder_on_a_detached_head_at_a_merged_commit_is_removed() {
        let f = fixture();
        let tree = f.tree(0);
        git(&tree, &["checkout", "--detach"]);
        let entry = f.provider.clean_up(false, false).unwrap().remove(0);
        assert_eq!(entry.action, CleanupAction::Removed, "{entry:?}");
        assert!(!tree.exists() && !f.has_branch(0));
    }

    /// Prune every worktree of the fixture, running `at` at each moment of each removal.
    fn prune_and(f: &Fixture, at: &mut dyn FnMut(Moment, &Path)) -> Vec<CleanupEntry> {
        f.provider
            .settle_all(Rule::OwnBranch, false, &mut |_, _| Vec::new(), at)
            .unwrap()
    }

    #[test]
    fn a_file_written_after_a_prune_examined_the_folder_is_not_deleted_with_it() {
        let f = fixture();
        ignore_in_source(&f);
        let tree = f.tree(0);
        git(&f.repo, &["merge", "--ff-only", &f.branch(0)]);
        // Every check has passed. An editor saves a file git ignores before the removal.
        let rows = prune_and(&f, &mut |moment, folder| {
            if moment == Moment::Judged {
                fs::write(folder.join(".env"), "TOKEN=1").unwrap();
            }
        });
        assert_eq!(rows[0].action, CleanupAction::Kept, "{:?}", rows[0]);
        let why = rows[0].reasons.join("; ");
        assert!(
            why.contains("changed after it was examined")
                && why.contains("1 ignored file or folder"),
            "{why}"
        );
        assert_eq!(fs::read_to_string(tree.join(".env")).unwrap(), "TOKEN=1");
        // The folder is back where it was, still a worktree on its own branch.
        assert!(f.has_branch(0) && f.sidecar(0).exists());
        assert!(f.provider.owns_folder(&tree, &f.repo, &f.branch(0)));
        assert!(GitWorktrees::registered(&f.repo, &tree).unwrap());
        assert_eq!(names_in(&f.run.join("worktrees")), names_of(0));
        assert!(rows[0].deleted_branches.is_empty() && rows[0].discarded.is_empty());

        // The same with an untracked file and with a change to a tracked one.
        fs::remove_file(tree.join(".env")).unwrap();
        for name in ["new.txt", "base.txt"] {
            let rows = prune_and(&f, &mut |moment, folder| {
                if moment == Moment::Judged {
                    fs::write(folder.join(name), "edited").unwrap();
                }
            });
            assert_eq!(rows[0].action, CleanupAction::Kept, "{name}: {:?}", rows[0]);
            let why = rows[0].reasons.join("; ");
            assert!(why.contains("1 uncommitted changed file"), "{name}: {why}");
            assert_eq!(fs::read_to_string(tree.join(name)).unwrap(), "edited");
            git(&tree, &["checkout", "--", "."]);
            let _ = fs::remove_file(tree.join("new.txt"));
        }

        // Left alone, the folder goes.
        let rows = prune_and(&f, &mut |_, _| {});
        assert_eq!(rows[0].action, CleanupAction::Removed, "{:?}", rows[0]);
        assert!(!tree.exists() && !f.has_branch(0) && !f.sidecar(0).exists());
        assert!(names_in(&f.run.join("worktrees")).is_empty());
    }

    #[test]
    fn a_file_put_in_a_submodule_after_a_prune_examined_the_folder_is_not_deleted_with_it() {
        let f = fixture();
        add_submodule(&f);
        let tree = f.tree(0);
        let rows = prune_and(&f, &mut |moment, folder| {
            if moment == Moment::Judged {
                fs::write(folder.join("library/new.txt"), "work").unwrap();
            }
        });
        assert_eq!(rows[0].action, CleanupAction::Kept, "{:?}", rows[0]);
        let why = rows[0].reasons.join("; ");
        assert!(why.contains("changed after it was examined"), "{why}");
        assert!(why.contains("a submodule"), "{why}");
        let kept = fs::read_to_string(tree.join("library/new.txt"));
        assert_eq!(kept.unwrap(), "work");
    }

    #[test]
    fn a_write_to_the_folders_path_cannot_reach_a_folder_that_is_being_removed() {
        let f = fixture();
        ignore_in_source(&f);
        let tree = f.tree(0);
        git(&f.repo, &["merge", "--ff-only", &f.branch(0)]);
        let mut refused = None;
        let rows = prune_and(&f, &mut |moment, held| {
            if moment == Moment::SetAside {
                // The last look at the folder is over. A save to the path it had finds nothing
                // there, and an editor that makes the folder again gets a new one.
                assert_ne!(held, tree);
                refused = fs::write(tree.join(".env"), "TOKEN=1")
                    .err()
                    .map(|e| e.kind());
                fs::create_dir(&tree).unwrap();
                fs::write(tree.join(".env"), "TOKEN=2").unwrap();
            }
        });
        assert_eq!(refused, Some(std::io::ErrorKind::NotFound));
        assert_eq!(rows[0].action, CleanupAction::Removed, "{:?}", rows[0]);
        assert_eq!(fs::read_to_string(tree.join(".env")).unwrap(), "TOKEN=2");
        assert!(!f.has_branch(0) && !f.sidecar(0).exists());
        let call = format!("{}-0", "a".repeat(64));
        assert_eq!(names_in(&f.run.join("worktrees")), [call]);
    }

    #[test]
    fn a_folder_left_set_aside_by_a_removal_that_did_not_finish_is_put_back_and_judged() {
        let f = fixture();
        ignore_in_source(&f);
        let tree = f.tree(0);
        git(&f.repo, &["merge", "--ff-only", &f.branch(0)]);
        let held = aside(&tree);
        let set_aside = || {
            git(
                &f.repo,
                &[
                    "worktree",
                    "move",
                    tree.to_str().unwrap(),
                    held.to_str().unwrap(),
                ],
            );
        };
        set_aside();
        fs::write(held.join(".env"), "TOKEN=1").unwrap();

        // A preview changes nothing and says where the folder is.
        let preview = f.provider.prune(true, &mut |_, _| Vec::new()).unwrap();
        assert_eq!(preview[0].action, CleanupAction::Kept);
        assert!(
            preview[0].reasons[0].contains("a removal that did not finish")
                && preview[0].reasons[0].contains(".removing"),
            "{:?}",
            preview[0].reasons
        );
        assert!(held.exists() && !tree.exists());

        // An apply moves it back first, then keeps it for the file it holds.
        let rows = prune_and(&f, &mut |_, _| {});
        assert_eq!(rows[0].action, CleanupAction::Kept, "{:?}", rows[0]);
        assert!(
            rows[0]
                .reasons
                .join(" ")
                .contains("1 ignored file or folder")
        );
        assert_eq!(fs::read_to_string(tree.join(".env")).unwrap(), "TOKEN=1");
        assert!(!held.exists());

        // Something else has the folder's place: nothing is moved over it.
        set_aside();
        fs::create_dir(&tree).unwrap();
        let rows = prune_and(&f, &mut |_, _| {});
        assert_eq!(rows[0].action, CleanupAction::Kept, "{:?}", rows[0]);
        assert!(
            rows[0].reasons[0].contains("another folder now has its place"),
            "{:?}",
            rows[0].reasons
        );
        assert_eq!(fs::read_to_string(held.join(".env")).unwrap(), "TOKEN=1");
        assert!(f.has_branch(0) && f.sidecar(0).exists());

        // With the place free and the file gone, the next apply removes the worktree.
        fs::remove_dir(&tree).unwrap();
        fs::remove_file(held.join(".env")).unwrap();
        let rows = prune_and(&f, &mut |_, _| {});
        assert_eq!(rows[0].action, CleanupAction::Removed, "{:?}", rows[0]);
        assert!(names_in(&f.run.join("worktrees")).is_empty());
        assert!(!f.has_branch(0));
    }

    /// A prune of which `last` is the last thing that happens before Git deletes the folder. With
    /// `killed`, Talaria ends there too.
    fn prune_stopped(f: &Fixture, killed: bool, last: &dyn Fn(&Path)) -> Option<CleanupEntry> {
        let mut at = |moment, folder: &Path| {
            if moment == Moment::SetAside {
                last(folder);
                assert!(!killed, "killed");
            }
        };
        let end = std::panic::AssertUnwindSafe(|| prune_and(f, &mut at).remove(0));
        let end = std::panic::catch_unwind(end);
        assert_eq!(end.is_err(), killed);
        end.ok()
    }

    /// Ctrl+C can stop Git alone, and a kill Git and Talaria.
    #[test]
    fn a_folder_that_git_deleted_in_part_is_put_back_whole() {
        for removal in [PRUNE, SAFE, FORCE] {
            for (killed, files) in [
                (false, &["base.txt", "more.txt"] as &[_]),
                (true, &["base.txt", "more.txt"]),
                (true, &[".git", "base.txt"]),
            ] {
                let f = fixture();
                commit(&f.repo, "more.txt");
                let tree = f.tree(0);
                let stopped = prune_stopped(&f, killed, &|held| {
                    for file in files {
                        fs::remove_file(held.join(file)).unwrap();
                    }
                });
                if let Some(entry) = stopped {
                    assert_eq!(entry.action, CleanupAction::Failed, "{entry:?}");
                    assert_eq!(git(&tree, &["status", "--porcelain"]), "");
                    let left = names_in(&f.run.join("worktrees"));
                    assert_eq!(left.len(), 2, "{left:?}");
                } else {
                    let preview = removal(&f, true);
                    assert_eq!(preview.action, CleanupAction::Kept, "{preview:?}");
                    assert!(preview.reasons[0].contains(".removing"), "{preview:?}");
                }
                let entry = removal(&f, false);
                assert_eq!(entry.action, CleanupAction::Removed, "{files:?}: {entry:?}");
                let lost = entry.discarded.join("; ");
                assert!(!lost.contains("changed file"), "{lost}");
                let left = names_in(&f.run.join("worktrees"));
                assert!(left.is_empty(), "{left:?}");
            }
        }
    }

    #[test]
    fn a_folder_that_cannot_be_put_back_whole_stays_aside_and_is_named() {
        for killed in [false, true] {
            let f = fixture();
            commit(&f.repo, "more.txt");
            let tree = f.tree(0);
            let held = aside(&tree);
            let stopped = prune_stopped(&f, killed, &|held| {
                fs::remove_file(held.join("base.txt")).unwrap();
                fs::write(held.join("more.txt"), "work").unwrap();
            });
            let is_named = |entry: CleanupEntry| {
                assert_ne!(entry.action, CleanupAction::Removed);
                assert!(entry.reasons.join(" ").contains(".removing"), "{entry:?}");
                assert!(!tree.exists() && f.has_branch(0) && f.sidecar(0).exists());
                assert_eq!(fs::read(held.join("more.txt")).unwrap(), b"work");
            };
            stopped.map(is_named);
            for removal in [PRUNE, SAFE, FORCE] {
                is_named(removal(&f, true));
                is_named(removal(&f, false));
            }
            // It goes back as soon as it can be made whole.
            fs::remove_file(held.join("more.txt")).unwrap();
            assert_eq!(PRUNE(&f, false).action, CleanupAction::Removed);
        }
    }

    /// Git goes on when the command that started it ends, and keeps the mark locked until then.
    #[test]
    fn a_folder_that_git_is_still_deleting_is_not_put_back() {
        let f = fixture();
        let tree = f.tree(0);
        prune_stopped(&f, true, &|held| {
            fs::remove_file(held.join("base.txt")).unwrap();
        });
        let git = fs::File::open(tree.with_extension(BEGUN)).unwrap();
        git.try_lock().unwrap();
        for removal in [PRUNE, SAFE, FORCE] {
            let entry = removal(&f, false);
            assert_eq!(entry.action, CleanupAction::Kept, "{entry:?}");
            let why = "Git is still deleting it";
            assert!(entry.reasons[0].contains(why), "{entry:?}");
            assert!(aside(&tree).exists() && !aside(&tree).join("base.txt").exists());
        }
        // It comes to its end while a removal waits for it.
        let git = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            fs::remove_dir_all(aside(&tree)).unwrap();
            drop(git);
        });
        let entry = PRUNE(&f, false);
        assert_eq!(entry.action, CleanupAction::Removed, "{entry:?}");
        git.join().unwrap();
    }

    #[test]
    fn a_folder_set_aside_that_somebody_works_in_is_never_called_removed() {
        for removal in [SAFE, FORCE] {
            let f = fixture();
            let tree = f.tree(0);
            let held = aside(&tree);
            prune_stopped(&f, true, &|held| {
                git(held, &["checkout", "-b", "mine"]);
                fs::write(held.join("new.txt"), "work").unwrap();
            });
            let entry = removal(&f, false);
            assert_eq!(entry.action, CleanupAction::Kept, "{entry:?}");
            assert!(entry.reasons[0].contains(".removing"), "{entry:?}");
            assert!(held.join("new.txt").exists());
            assert!(f.has_branch(0) && f.sidecar(0).exists());
        }
    }

    /// Git deletes what it finds and forgets the worktree, also when a file comes in the meantime.
    #[test]
    fn a_folder_that_git_forgot_stays_aside_until_a_person_deletes_it() {
        for removal in [PRUNE, SAFE, FORCE] {
            let f = fixture();
            let held = aside(&f.tree(0));
            prune_stopped(&f, true, &|held| {
                git(&f.repo, &["worktree", "remove", held.to_str().unwrap()]);
                fs::create_dir(held).unwrap();
                fs::write(held.join("new.txt"), "work").unwrap();
            });
            for _ in 0..2 {
                let entry = removal(&f, false);
                assert_eq!(entry.action, CleanupAction::Kept, "{entry:?}");
                assert!(entry.reasons[0].contains(".removing"), "{entry:?}");
                assert_eq!(fs::read(held.join("new.txt")).unwrap(), b"work");
            }
            fs::remove_dir_all(&held).unwrap();
            let entry = removal(&f, false);
            assert_eq!(entry.action, CleanupAction::Removed, "{entry:?}");
            assert!(names_in(&f.run.join("worktrees")).is_empty());
            assert!(!f.has_branch(0));
        }
    }

    /// A person deleted it, or Git was killed before it forgot the folder.
    #[test]
    fn a_folder_that_went_while_it_was_set_aside_does_not_stop_the_next_removal() {
        for removal in [PRUNE, SAFE, FORCE] {
            let f = fixture();
            f.tree(0);
            prune_stopped(&f, true, &|held| fs::remove_dir_all(held).unwrap());
            let entry = removal(&f, false);
            assert_eq!(entry.action, CleanupAction::Removed, "{entry:?}");
            assert!(names_in(&f.run.join("worktrees")).is_empty());
            assert!(!f.has_branch(0));
            let known = git(&f.repo, &["worktree", "list", "--porcelain"]);
            assert_eq!(known.matches("worktree ").count(), 1, "{known}");
        }
        // A removal that fails after that does not say that it is still there.
        let f = fixture();
        f.tree(0);
        let entry = prune_stopped(&f, false, &|held| {
            git(&f.repo, &["worktree", "lock", held.to_str().unwrap()]);
            fs::remove_dir_all(held).unwrap();
        });
        let entry = entry.unwrap();
        assert_eq!(entry.action, CleanupAction::Failed, "{entry:?}");
        assert!(!entry.reasons[0].contains("is now at"), "{entry:?}");
        // Git's data of it counts as well.
        let f = fixture();
        f.tree(0);
        let work = std::cell::RefCell::new(String::new());
        prune_stopped(&f, true, &|held| {
            git(held, &["checkout", "--detach"]);
            commit(held, "work.txt");
            *work.borrow_mut() = head_of(held).unwrap();
            fs::remove_dir_all(held).unwrap();
        });
        for removal in [PRUNE, SAFE] {
            let entry = removal(&f, false);
            assert_eq!(entry.action, CleanupAction::Kept, "{entry:?}");
            assert!(entry.reasons[0].contains(&*work.borrow()), "{entry:?}");
        }
        let entry = FORCE(&f, false);
        assert_eq!(entry.action, CleanupAction::Removed, "{entry:?}");
        assert!(entry.discarded[0].contains(&*work.borrow()), "{entry:?}");
    }

    #[test]
    fn a_commit_made_after_a_prune_examined_the_folder_keeps_it() {
        let f = fixture();
        let tree = f.tree(0);
        let rows = prune_and(&f, &mut |moment, folder| {
            if moment == Moment::Judged {
                commit(folder, "late.txt");
            }
        });
        assert_eq!(rows[0].action, CleanupAction::Kept, "{:?}", rows[0]);
        assert!(
            rows[0].reasons[0].contains("changed after it was examined")
                && rows[0].reasons[0].contains("checked out"),
            "{:?}",
            rows[0].reasons
        );
        assert!(tree.join("late.txt").exists() && f.has_branch(0));
        assert_eq!(names_in(&f.run.join("worktrees")), names_of(0));
    }

    fn names_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
    /// The entries a worktrees folder holds for one worktree: its folder and its record.
    fn names_of(occurrence: u32) -> Vec<String> {
        let call = format!("{}-{occurrence}", "a".repeat(64));
        vec![call.clone(), format!("{call}.json")]
    }

    fn ignore_in_source(f: &Fixture) {
        fs::write(f.repo.join(".gitignore"), "target/\n.env\n").unwrap();
        git(&f.repo, &["add", ".gitignore"]);
        git(
            &f.repo,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-m",
                "ignore",
            ],
        );
    }

    #[test]
    fn force_with_an_unreadable_folder_says_it_could_not_tell_what_is_lost() {
        let f = fixture();
        let tree = f.tree(0);
        // Damage the worktree's index so git cannot report its status.
        let gitdir = fs::read_to_string(tree.join(".git")).unwrap();
        let gitdir = PathBuf::from(gitdir.trim().strip_prefix("gitdir: ").unwrap());
        fs::write(gitdir.join("index"), "not an index").unwrap();
        let report = f.provider.inspect().unwrap().remove(0);
        assert!(report.problem.is_some(), "{report:?}");
        let kept = f.provider.clean_up(false, false).unwrap().remove(0);
        assert_eq!(kept.action, CleanupAction::Kept);
        assert!(tree.exists());
        let tip = report.branch_tip.clone().unwrap();
        let forced = f.provider.clean_up(true, false).unwrap().remove(0);
        assert_eq!(forced.action, CleanupAction::Removed);
        let said = forced.discarded.join("\n");
        assert!(said.contains("could not tell what is lost"), "{said}");
        assert!(
            said.contains(&tip),
            "the branch tip is always printed: {said}"
        );
    }

    #[test]
    fn force_always_prints_the_branch_tip_and_a_detached_folder_head() {
        let f = fixture();
        let tree = f.tree(0);
        let tip = f.provider.inspect().unwrap()[0].branch_tip.clone().unwrap();
        git(&tree, &["checkout", "--detach"]);
        commit(&tree, "work.txt");
        let head = git(&tree, &["rev-parse", "HEAD"]);
        let said = f
            .provider
            .clean_up(true, false)
            .unwrap()
            .remove(0)
            .discarded
            .join("\n");
        assert!(said.contains(&tip) && said.contains(&head), "{said}");
    }

    #[test]
    fn ignored_files_keep_a_worktree_without_force_but_build_output_does_not() {
        let f = fixture();
        ignore_in_source(&f);
        let build = f.tree(0);
        fs::create_dir(build.join("target")).unwrap();
        fs::write(build.join("target").join("out.bin"), "x").unwrap();
        fs::write(build.join("target").join("CACHEDIR.TAG"), "tag").unwrap();
        let secret = f.tree(1);
        fs::write(secret.join(".env"), "TOKEN=1").unwrap();
        let rows = f.provider.inspect().unwrap();
        assert_eq!(
            (
                rows[0].changed_files,
                rows[0].ignored_entries,
                rows[0].ignored_build_output
            ),
            (0, 1, 1)
        );
        assert_eq!(
            (
                rows[1].changed_files,
                rows[1].ignored_entries,
                rows[1].ignored_build_output
            ),
            (0, 1, 0)
        );
        let preview = f.provider.clean_up(false, true).unwrap();
        assert_eq!(preview[0].action, CleanupAction::WouldRemove);
        assert!(
            preview[0]
                .discarded
                .join(" ")
                .contains("1 verified build output folder")
        );
        assert_eq!(preview[1].action, CleanupAction::Kept);
        assert!(
            preview[1]
                .reasons
                .join(" ")
                .contains("1 ignored file or folder")
        );
        let rows = f.provider.clean_up(false, false).unwrap();
        assert_eq!(rows[0].action, CleanupAction::Removed);
        assert!(!build.exists());
        assert_eq!(rows[1].action, CleanupAction::Kept);
        assert!(secret.join(".env").exists());
        let forced = f.provider.clean_up(true, false).unwrap().remove(0);
        assert_eq!(forced.action, CleanupAction::Removed);
        assert!(
            forced
                .discarded
                .join(" ")
                .contains("1 ignored file or folder")
        );
        assert!(!secret.exists());
    }

    /// A worktree whose source repository ignores every listed name, plus `.env`.
    fn ignoring_fixture() -> (Fixture, PathBuf) {
        let f = fixture();
        fs::write(
            f.repo.join(".gitignore"),
            "target\nnode_modules\n__pycache__\n.pytest_cache\n.mypy_cache\n.ruff_cache\n\
             dist\nbuild\n.venv\n.env\nnotes\n",
        )
        .unwrap();
        git(&f.repo, &["add", ".gitignore"]);
        git(
            &f.repo,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-m",
                "ignore",
            ],
        );
        let tree = f.tree(0);
        (f, tree)
    }

    fn make(tree: &Path, relative: &str, files: &[&str]) {
        let folder = tree.join(relative);
        fs::create_dir_all(&folder).unwrap();
        for file in files {
            fs::write(folder.join(file), "x").unwrap();
        }
    }

    /// Commit a project file in the worktree and merge it into the source checkout, so the
    /// worktree stays clean and has no unmerged commits.
    fn track(f: &Fixture, tree: &Path, relative: &str) {
        let file = tree.join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "x").unwrap();
        git(tree, &["add", "--", relative]);
        git(
            tree,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-m",
                relative,
            ],
        );
        git(&f.repo, &["merge", "--ff-only", &f.branch(0)]);
    }

    /// The preview of a removal without `--force`; it changes nothing.
    fn preview(f: &Fixture) -> CleanupEntry {
        f.provider.clean_up(false, true).unwrap().remove(0)
    }

    fn assert_accepted(f: &Fixture, name: &str) {
        let report = f.provider.inspect().unwrap().remove(0);
        assert_eq!(
            (
                report.ignored_entries,
                report.ignored_build_output,
                report.ignored_unverified
            ),
            (1, 1, 0),
            "{name}: {report:?}"
        );
        assert_eq!(report.ignored_details[0].kind, IgnoredKind::BuildOutput);
        assert_eq!(report.ignored_details[0].reason, None);
        let entry = preview(f);
        assert_eq!(
            entry.action,
            CleanupAction::WouldRemove,
            "{name}: {entry:?}"
        );
    }

    fn assert_rejected(f: &Fixture, name: &str, why: &str) {
        let report = f.provider.inspect().unwrap().remove(0);
        assert_eq!(
            (
                report.ignored_entries,
                report.ignored_build_output,
                report.ignored_unverified
            ),
            (1, 0, 1),
            "{name}: {report:?}"
        );
        assert_eq!(
            report.ignored_details[0].kind,
            IgnoredKind::UnverifiedBuildOutput
        );
        let entry = preview(f);
        assert_eq!(entry.action, CleanupAction::Kept, "{name}: {entry:?}");
        let said = entry.reasons.join("; ");
        assert!(
            said.contains(&format!("{name}/ was not accepted as build output")),
            "{said}"
        );
        assert!(said.contains(why), "{said}");
        assert!(
            report.ignored_details[0]
                .reason
                .as_deref()
                .is_some_and(|r| r.contains(why))
        );
    }

    #[test]
    fn target_needs_a_cache_tag_or_cargo_info_file() {
        let (f, tree) = ignoring_fixture();
        make(&tree, "target", &["out.bin"]);
        assert_rejected(&f, "target", "neither CACHEDIR.TAG nor .rustc_info.json");
        make(&tree, "target", &["CACHEDIR.TAG"]);
        assert_accepted(&f, "target");
        fs::remove_file(tree.join("target/CACHEDIR.TAG")).unwrap();
        make(&tree, "target", &[".rustc_info.json"]);
        assert_accepted(&f, "target");
    }

    #[test]
    fn node_modules_needs_a_package_json_beside_it() {
        let (f, tree) = ignoring_fixture();
        make(&tree, "node_modules", &["left-pad.js"]);
        assert_rejected(&f, "node_modules", "no package.json beside it");
        track(&f, &tree, "package.json");
        assert_accepted(&f, "node_modules");
    }

    #[test]
    fn a_nested_folder_is_checked_against_the_folder_that_holds_it() {
        let (f, tree) = ignoring_fixture();
        track(&f, &tree, "app/main.js");
        make(&tree, "app/node_modules", &["x.js"]);
        // A manifest at the top does not vouch for a folder deeper down.
        track(&f, &tree, "package.json");
        let report = f.provider.inspect().unwrap().remove(0);
        assert_eq!(
            (report.ignored_build_output, report.ignored_unverified),
            (0, 1),
            "{report:?}"
        );
        assert_eq!(report.ignored_details[0].path, "app/node_modules/");
        track(&f, &tree, "app/package.json");
        assert_accepted(&f, "app/node_modules");
    }

    #[test]
    fn pycache_must_hold_only_bytecode() {
        let (f, tree) = ignoring_fixture();
        make(
            &tree,
            "__pycache__",
            &["mod.cpython-314.pyc", "mod.cpython-38.pyo"],
        );
        assert_accepted(&f, "__pycache__");
        make(&tree, "__pycache__", &["notes.txt"]);
        assert_rejected(&f, "__pycache__", "something other than .pyc or .pyo files");
        fs::remove_file(tree.join("__pycache__/notes.txt")).unwrap();
        make(&tree, "__pycache__/inner", &["mod.pyc"]);
        assert_rejected(&f, "__pycache__", "something other than .pyc or .pyo files");
    }

    #[test]
    fn an_empty_pycache_folder_is_accepted() {
        let temp = tempfile::tempdir().unwrap();
        make(temp.path(), "__pycache__", &[]);
        assert_eq!(
            verify_build_output(&temp.path().join("__pycache__"), "__pycache__"),
            Ok(())
        );
    }

    #[test]
    fn tool_caches_need_a_cache_tag() {
        for name in [".pytest_cache", ".mypy_cache", ".ruff_cache"] {
            let (f, tree) = ignoring_fixture();
            make(&tree, name, &["data.json"]);
            assert_rejected(&f, name, "no CACHEDIR.TAG");
            make(&tree, name, &["CACHEDIR.TAG"]);
            assert_accepted(&f, name);
        }
    }

    #[test]
    fn a_virtual_environment_needs_pyvenv_cfg() {
        let (f, tree) = ignoring_fixture();
        make(&tree, ".venv", &["notes.txt"]);
        assert_rejected(&f, ".venv", "no pyvenv.cfg");
        make(&tree, ".venv", &["pyvenv.cfg"]);
        assert_accepted(&f, ".venv");
    }

    #[test]
    fn dist_and_build_need_a_project_manifest_beside_them() {
        for name in ["dist", "build"] {
            let (f, tree) = ignoring_fixture();
            make(&tree, name, &["hand-made.txt"]);
            assert_rejected(&f, name, "no project manifest beside it");
            let entry = preview(&f);
            assert!(tree.join(name).join("hand-made.txt").exists());
            assert_eq!(entry.action, CleanupAction::Kept);
            track(&f, &tree, "Makefile");
            assert_accepted(&f, name);
        }
    }

    #[test]
    fn every_manifest_name_vouches_for_a_build_folder() {
        for manifest in PROJECT_MANIFESTS {
            let (f, tree) = ignoring_fixture();
            make(&tree, "dist", &["out.js"]);
            track(&f, &tree, manifest);
            assert_accepted(&f, manifest);
        }
    }

    #[test]
    fn a_manifest_that_is_a_folder_does_not_vouch() {
        let (f, tree) = ignoring_fixture();
        make(&tree, "build", &["out.o"]);
        make(&tree, "Makefile", &[]);
        assert_rejected(&f, "build", "no project manifest beside it");
    }

    #[test]
    fn a_rejected_folder_keeps_the_worktree_and_its_files_without_force() {
        let (f, tree) = ignoring_fixture();
        make(&tree, "build", &["hand-made.txt"]);
        let entry = f.provider.clean_up(false, false).unwrap().remove(0);
        assert_eq!(entry.action, CleanupAction::Kept);
        assert!(tree.join("build/hand-made.txt").exists());
        assert!(f.has_branch(0) && f.sidecar(0).exists());
        let forced = f.provider.clean_up(true, false).unwrap().remove(0);
        assert_eq!(forced.action, CleanupAction::Removed);
        let said = forced.discarded.join(" ");
        assert!(said.contains("1 ignored file or folder"), "{said}");
        assert!(said.contains("0 of them verified build output"), "{said}");
        assert!(!tree.exists());
    }

    #[test]
    fn unlisted_ignored_entries_are_other_and_carry_no_reason() {
        let (f, tree) = ignoring_fixture();
        make(&tree, "notes", &["a.txt"]);
        fs::write(tree.join(".env"), "TOKEN=1").unwrap();
        let report = f.provider.inspect().unwrap().remove(0);
        assert_eq!(report.ignored_entries, 2);
        assert!(
            report
                .ignored_details
                .iter()
                .all(|e| e.kind == IgnoredKind::Other && e.reason.is_none()),
            "{report:?}"
        );
        assert_eq!(
            (report.ignored_build_output, report.ignored_unverified),
            (0, 0)
        );
    }

    #[test]
    fn a_file_with_a_listed_name_is_not_build_output() {
        let (f, tree) = ignoring_fixture();
        fs::write(tree.join("target"), "not a folder").unwrap();
        let report = f.provider.inspect().unwrap().remove(0);
        assert_eq!(
            (report.ignored_build_output, report.ignored_unverified),
            (0, 1),
            "{report:?}"
        );
        assert!(
            report.ignored_details[0]
                .reason
                .as_deref()
                .unwrap()
                .contains("it is not a folder")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_with_a_listed_name_is_never_build_output_and_is_not_followed() {
        for name in ["target", "node_modules", ".venv", "build"] {
            let (f, tree) = ignoring_fixture();
            // The link's destination has every piece of evidence; it must still not count.
            let outside = f
                .repo
                .parent()
                .unwrap()
                .join(format!("outside-{}", name.trim_matches('.')));
            fs::create_dir(&outside).unwrap();
            for file in [
                "CACHEDIR.TAG",
                ".rustc_info.json",
                "pyvenv.cfg",
                "precious.txt",
            ] {
                fs::write(outside.join(file), "x").unwrap();
            }
            track(&f, &tree, "package.json");
            track(&f, &tree, "Makefile");
            std::os::unix::fs::symlink(&outside, tree.join(name)).unwrap();
            let report = f.provider.inspect().unwrap().remove(0);
            assert_eq!(
                (report.ignored_build_output, report.ignored_unverified),
                (0, 1),
                "{name}: {report:?}"
            );
            assert!(
                report.ignored_details[0]
                    .reason
                    .as_deref()
                    .unwrap()
                    .contains("it is a symbolic link"),
                "{name}: {report:?}"
            );
            let kept = f.provider.clean_up(false, false).unwrap().remove(0);
            assert_eq!(kept.action, CleanupAction::Kept, "{name}");
            assert!(outside.join("precious.txt").exists());
            let forced = f.provider.clean_up(true, false).unwrap().remove(0);
            assert_eq!(forced.action, CleanupAction::Removed, "{name}");
            assert!(
                outside.join("precious.txt").exists(),
                "{name}: removal followed the link"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_inside_pycache_is_not_bytecode() {
        let (f, tree) = ignoring_fixture();
        make(&tree, "__pycache__", &[]);
        let outside = f.repo.parent().unwrap().join("outside.pyc");
        fs::write(&outside, "x").unwrap();
        std::os::unix::fs::symlink(&outside, tree.join("__pycache__/mod.pyc")).unwrap();
        assert_rejected(&f, "__pycache__", "something other than .pyc or .pyo files");
    }

    #[test]
    fn a_verified_folder_next_to_an_unverified_one_still_keeps_the_worktree() {
        let (f, tree) = ignoring_fixture();
        make(&tree, "target", &["CACHEDIR.TAG"]);
        make(&tree, "dist", &["out.js"]);
        let report = f.provider.inspect().unwrap().remove(0);
        assert_eq!(
            (
                report.ignored_entries,
                report.ignored_build_output,
                report.ignored_unverified
            ),
            (2, 1, 1)
        );
        let entry = preview(&f);
        assert_eq!(entry.action, CleanupAction::Kept);
        let said = entry.reasons.join("; ");
        assert!(
            said.contains("dist/ was not accepted as build output"),
            "{said}"
        );
        assert!(!said.contains("target/ was not accepted"), "{said}");
        let body = serde_json::to_value(&report).unwrap();
        assert_eq!(body["ignored_unverified"], 1);
        let kinds: Vec<_> = body["ignored_details"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["kind"].as_str().unwrap().to_string())
            .collect();
        assert!(kinds.contains(&"build_output".to_string()), "{kinds:?}");
        assert!(
            kinds.contains(&"unverified_build_output".to_string()),
            "{kinds:?}"
        );
    }

    #[test]
    fn a_path_with_unusual_characters_is_checked_where_it_really_is() {
        let (f, tree) = ignoring_fixture();
        // A space and a non-ASCII letter make git quote the path without -z.
        make(&tree, "my app/caf\u{e9}/node_modules", &["x.js"]);
        track(&f, &tree, "my app/caf\u{e9}/package.json");
        let report = f.provider.inspect().unwrap().remove(0);
        assert_eq!(
            (report.ignored_build_output, report.ignored_unverified),
            (1, 0),
            "{report:?}"
        );
    }

    #[test]
    fn a_renamed_file_is_one_changed_entry() {
        let f = fixture();
        let tree = f.tree(0);
        git(&tree, &["mv", "base.txt", "moved.txt"]);
        let report = f.provider.inspect().unwrap().remove(0);
        assert_eq!(report.changed_files, 1, "{report:?}");
        assert_eq!(report.ignored_entries, 0);
    }

    #[test]
    fn removing_a_worktree_whose_folder_is_gone_leaves_other_stale_entries_alone() {
        let f = fixture();
        let tree = f.tree(0);
        // An unrelated worktree of the same repository whose folder is also gone.
        let stranger = f.repo.parent().unwrap().join("stranger");
        git(
            &f.repo,
            &[
                "worktree",
                "add",
                "-b",
                "stranger",
                stranger.to_str().unwrap(),
            ],
        );
        fs::remove_dir_all(&stranger).unwrap();
        fs::remove_dir_all(&tree).unwrap();
        let before = git(&f.repo, &["worktree", "list", "--porcelain"]);
        assert!(before.contains("stranger"));
        let entry = f.provider.clean_up(false, false).unwrap().remove(0);
        assert_eq!(entry.action, CleanupAction::Removed, "{entry:?}");
        let after = git(&f.repo, &["worktree", "list", "--porcelain"]);
        assert!(
            after.contains("stranger"),
            "the other entry survives: {after}"
        );
        assert!(
            !after.contains(&"a".repeat(64)),
            "this run's entry is gone: {after}"
        );
        assert!(!f.has_branch(0) && !f.sidecar(0).exists());
    }

    /// A commit in `repo` that leaves `text` in the file `name`.
    fn write_commit(repo: &Path, name: &str, text: &str) {
        fs::write(repo.join(name), text).unwrap();
        git(repo, &["add", "--", name]);
        git(
            repo,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-m",
                name,
            ],
        );
    }

    /// Who commits in `repo`, for the commits an apply makes there.
    fn identity(repo: &Path) {
        git(repo, &["config", "user.name", "Test"]);
        git(repo, &["config", "user.email", "test@example.invalid"]);
    }

    fn head(repo: &Path) -> String {
        git(repo, &["rev-parse", "HEAD"])
    }

    fn tip(f: &Fixture, branch: &str) -> String {
        git(&f.repo, &["rev-parse", &format!("refs/heads/{branch}")])
    }

    fn status(repo: &Path) -> String {
        git(repo, &["status", "--porcelain", "--untracked-files=normal"])
    }

    /// The names of the operations Git has left unfinished in `repo`.
    fn unfinished(repo: &Path) -> Vec<&'static str> {
        IN_PROGRESS
            .iter()
            .map(|(name, _)| *name)
            .filter(|name| {
                let path = git(
                    repo,
                    &["rev-parse", "--path-format=absolute", "--git-path", name],
                );
                Path::new(&path).exists()
            })
            .collect()
    }

    fn work(commits: usize, files: usize, lines_added: usize, lines_removed: usize) -> BranchWork {
        BranchWork {
            commits,
            files,
            lines_added,
            lines_removed,
        }
    }

    #[test]
    fn inspect_counts_the_commits_files_and_lines_a_branch_adds_to_its_base() {
        let f = fixture();
        let tree = f.tree(0);
        let fresh = f.provider.inspect().unwrap().remove(0);
        assert_eq!(fresh.base_commit, head(&f.repo));
        assert_eq!(fresh.work, Some(work(0, 0, 0, 0)));
        assert!(fresh.saved.is_empty());

        write_commit(&tree, "one.txt", "a\nb\nc\n");
        // `base.txt` held one line without a line end.
        write_commit(&tree, "base.txt", "rewritten\n");
        let report = f.provider.inspect().unwrap().remove(0);
        assert_eq!(report.work, Some(work(2, 2, 4, 1)), "{report:?}");
        assert_eq!(report.changed_files, 0);
        assert_eq!(report.branch_tip, Some(head(&tree)));

        // Work that is not committed is the folder's dirty state, never the branch's work.
        fs::write(tree.join("loose.txt"), "x\n").unwrap();
        fs::write(tree.join("one.txt"), "a\n").unwrap();
        let dirty = f.provider.inspect().unwrap().remove(0);
        assert_eq!(dirty.changed_files, 2);
        assert_eq!(dirty.work, report.work);
    }

    #[test]
    fn a_binary_file_counts_as_a_changed_file_with_no_lines() {
        let f = fixture();
        let tree = f.tree(0);
        fs::write(tree.join("blob.bin"), [0_u8, 159, 146, 150, 0, 1]).unwrap();
        git(&tree, &["add", "--", "blob.bin"]);
        git(
            &tree,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-m",
                "blob",
            ],
        );
        let report = f.provider.inspect().unwrap().remove(0);
        assert_eq!(report.work, Some(work(1, 1, 0, 0)), "{report:?}");
    }

    #[test]
    fn a_file_name_with_a_tab_or_a_line_end_is_one_changed_file() {
        let f = fixture();
        let tree = f.tree(0);
        write_commit(&tree, "odd\tname\nhere.txt", "a\nb\n");
        let report = f.provider.inspect().unwrap().remove(0);
        assert_eq!(report.work, Some(work(1, 1, 2, 0)), "{report:?}");
    }

    #[test]
    fn inspect_lists_the_branches_that_hold_saved_work_with_what_each_holds() {
        let f = fixture();
        let tree = f.tree(0);
        let other = f.tree(1);
        write_commit(&tree, "one.txt", "a\n");
        fs::write(tree.join("loose.txt"), "x\ny\n").unwrap();
        let name = format!("{}{SAVED_SUFFIX}", f.branch(0));
        let first = save_uncommitted(&tree, &name, "saved").unwrap();
        assert_eq!(first.branch.as_deref(), Some(name.as_str()));
        fs::write(tree.join("loose.txt"), "x\ny\nz\n").unwrap();
        let second = save_uncommitted(&tree, &name, "saved again").unwrap();
        assert_eq!(second.branch, Some(format!("{name}-2")));

        let rows = f.provider.inspect().unwrap();
        let report = &rows[0];
        // The worktree's own branch does not hold the saved commits.
        assert_eq!(report.work, Some(work(1, 1, 1, 0)));
        assert_eq!(report.changed_files, 1, "the folder is left as it was");
        let saved: Vec<(&str, &str, Option<BranchWork>)> = report
            .saved
            .iter()
            .map(|saved| {
                (
                    saved.branch.as_str(),
                    saved.tip.as_str(),
                    saved.work.clone(),
                )
            })
            .collect();
        let (one, two) = (tip(&f, &name), tip(&f, &format!("{name}-2")));
        assert_eq!(
            saved,
            [
                (name.as_str(), one.as_str(), Some(work(2, 2, 3, 0))),
                (
                    format!("{name}-2").as_str(),
                    two.as_str(),
                    Some(work(2, 2, 4, 0))
                ),
            ]
        );
        // Another worktree of the run has no saved work of its own.
        assert_eq!(rows[1].path, other);
        assert!(rows[1].saved.is_empty(), "{:?}", rows[1].saved);
    }

    #[test]
    fn a_removed_folder_keeps_its_branchs_work_and_its_saved_branches() {
        let f = fixture();
        let tree = f.tree(0);
        write_commit(&tree, "one.txt", "a\n");
        fs::write(tree.join("loose.txt"), "x\n").unwrap();
        let name = format!("{}{SAVED_SUFFIX}", f.branch(0));
        save_uncommitted(&tree, &name, "saved").unwrap();
        fs::remove_dir_all(&tree).unwrap();
        let report = f.provider.inspect().unwrap().remove(0);
        assert!(!report.folder_exists && report.branch_exists, "{report:?}");
        assert_eq!(report.work, Some(work(1, 1, 1, 0)));
        assert_eq!(report.changed_files, 0);
        assert_eq!(report.saved.len(), 1);
        assert_eq!(report.problem, None);
    }

    #[test]
    fn a_switched_folder_is_reported_beside_the_recorded_branchs_own_work() {
        let f = fixture();
        let tree = f.tree(0);
        write_commit(&tree, "one.txt", "a\n");
        let recorded = head(&tree);
        git(&tree, &["switch", "-c", "agent/own"]);
        write_commit(&tree, "two.txt", "b\n");
        let report = f.provider.inspect().unwrap().remove(0);
        assert_eq!(report.folder_branch.as_deref(), Some("agent/own"));
        assert_eq!(report.folder_head, Some(head(&tree)));
        assert_eq!(report.branch_tip, Some(recorded));
        assert_eq!(report.work, Some(work(1, 1, 1, 0)), "the recorded branch");
    }

    #[test]
    fn a_runs_provider_is_made_from_its_launch_record() {
        let f = fixture();
        f.tree(0);
        let missing = GitWorktrees::of_run(&f.run).err().unwrap();
        assert!(missing.contains("launch.json"), "{missing}");
        fs::write(
            f.run.join("launch.json"),
            serde_json::json!({"cwd": f.repo, "script": "ignored"}).to_string(),
        )
        .unwrap();
        let provider = GitWorktrees::of_run(&f.run).unwrap();
        assert_eq!(provider.source_root().unwrap(), f.repo);
        let rows = provider.inspect().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].run_id, "run1");
    }

    #[test]
    fn compare_gives_the_patch_between_two_commits_of_the_runs_branches() {
        let f = fixture();
        let (a, b) = (f.tree(0), f.tree(1));
        write_commit(&a, "shared.txt", "from a\n");
        write_commit(&b, "shared.txt", "from b\n");
        let (tip_a, tip_b) = (tip(&f, &f.branch(0)), tip(&f, &f.branch(1)));
        let patch = f.provider.compare(&tip_a, &tip_b).unwrap();
        let text = String::from_utf8(patch.clone()).unwrap();
        assert!(
            text.contains("-from a") && text.contains("+from b"),
            "{text}"
        );

        // The patch is bound to the two commits, so a branch that moves on changes nothing.
        write_commit(&a, "later.txt", "x\n");
        assert_eq!(f.provider.compare(&tip_a, &tip_b).unwrap(), patch);

        // Only full commit ids are taken: never a name, an abbreviation or an option.
        let branch = f.branch(0);
        for bad in [
            "main",
            "HEAD",
            branch.as_str(),
            &tip_a[..12],
            "--output=leak.txt",
            "",
        ] {
            let refused = f.provider.compare(bad, &tip_b).unwrap_err();
            assert!(refused.contains("full commit id"), "{bad}: {refused}");
            assert!(f.provider.compare(&tip_b, bad).is_err(), "{bad}");
        }
        assert!(!f.repo.join("leak.txt").exists());

        // A commit that is on none of this run's branches is refused.
        commit(&f.repo, "main-only.txt");
        let outside = head(&f.repo);
        let refused = f.provider.compare(&outside, &tip_b).unwrap_err();
        assert!(refused.contains("not on a branch of this run"), "{refused}");
    }

    #[test]
    fn a_branch_ahead_of_the_checkout_is_applied_by_fast_forward() {
        let f = fixture();
        let tree = f.tree(0);
        write_commit(&tree, "work.txt", "w\n");
        let (before, source) = (head(&f.repo), tip(&f, &f.branch(0)));

        let plan = f.provider.plan_apply(&f.branch(0), &source).unwrap();
        assert_eq!(plan.source_branch, f.branch(0));
        assert_eq!(plan.source_commit, source);
        assert_eq!(plan.target_root, f.repo);
        assert_eq!(plan.target_branch, "main");
        assert_eq!(plan.target_head, before);
        assert_eq!((plan.mode, plan.commits), (ApplyMode::FastForward, 1));
        assert_eq!(
            plan.manual_command(),
            format!(
                "git -C {} merge --ff-only {source}",
                f.repo.to_string_lossy()
            )
        );
        assert_eq!(head(&f.repo), before, "a plan changes nothing");

        let applied = f.provider.apply_local_branch(&plan).unwrap();
        assert_eq!(applied.new_head, source);
        assert_eq!(head(&f.repo), source);
        assert_eq!(git(&f.repo, &["branch", "--show-current"]), "main");
        assert!(f.repo.join("work.txt").exists());
        assert_eq!(status(&f.repo), "");
        // The worktree, its branch and its record are all still there.
        assert!(tree.exists() && f.has_branch(0) && f.sidecar(0).exists());
        assert_eq!(tip(&f, &f.branch(0)), source);
    }

    #[test]
    fn a_fast_forward_is_not_turned_into_a_squash_by_the_repositorys_merge_options() {
        let f = fixture();
        let tree = f.tree(0);
        write_commit(&tree, "work.txt", "w\n");
        let source = tip(&f, &f.branch(0));
        // A worktree shares its repository's configuration, so an agent can write this.
        git(
            &tree,
            &["config", "branch.main.mergeoptions", "--squash --no-ff"],
        );

        let plan = f.provider.plan_apply(&f.branch(0), &source).unwrap();
        assert_eq!(plan.mode, ApplyMode::FastForward);
        let applied = f.provider.apply_local_branch(&plan).unwrap();
        assert_eq!(applied.new_head, source);
        assert_eq!(
            head(&f.repo),
            source,
            "the branch moved to the agent's commit"
        );
        assert_eq!(status(&f.repo), "", "nothing is left staged");
        assert!(
            !Path::new(&git(
                &f.repo,
                &[
                    "rev-parse",
                    "--path-format=absolute",
                    "--git-path",
                    "SQUASH_MSG"
                ]
            ))
            .exists()
        );
    }

    #[test]
    fn a_branch_beside_the_checkouts_own_commits_is_applied_by_cherry_pick() {
        let f = fixture();
        identity(&f.repo);
        let tree = f.tree(0);
        write_commit(&tree, "work.txt", "w\n");
        write_commit(&tree, "more.txt", "m\n");
        commit(&f.repo, "main-only.txt");
        let (before, source) = (head(&f.repo), tip(&f, &f.branch(0)));
        let base = f.provider.inspect().unwrap()[0].base_commit.clone();

        let plan = f.provider.plan_apply(&f.branch(0), &source).unwrap();
        assert_eq!((plan.mode, plan.commits), (ApplyMode::CherryPick, 2));
        assert_eq!(
            plan.manual_command(),
            format!(
                "git -C {} cherry-pick ^{before} ^{base} {source}",
                f.repo.to_string_lossy()
            )
        );
        let applied = f.provider.apply_local_branch(&plan).unwrap();
        assert_eq!(applied.new_head, head(&f.repo));
        assert_ne!(
            applied.new_head, source,
            "the commits are replayed, not merged"
        );
        assert_eq!(
            git(
                &f.repo,
                &["rev-list", "--count", &format!("{before}..HEAD")]
            ),
            "2"
        );
        assert_eq!(
            git(&f.repo, &["rev-list", "--merges", "--count", "HEAD"]),
            "0"
        );
        for name in ["work.txt", "more.txt", "main-only.txt"] {
            assert!(f.repo.join(name).exists(), "{name}");
        }
        assert_eq!(status(&f.repo), "");
        assert_eq!(unfinished(&f.repo), [""; 0]);
        assert_eq!(
            tip(&f, &f.branch(0)),
            source,
            "the source branch is not moved"
        );
    }

    #[test]
    fn a_checkout_behind_the_starting_commit_gains_only_the_branchs_own_commits() {
        let f = fixture();
        identity(&f.repo);
        commit(&f.repo, "second.txt");
        let tree = f.tree(0);
        write_commit(&tree, "work.txt", "w\n");
        let source = tip(&f, &f.branch(0));
        // The person moves the checkout to a branch that lacks the run's starting commit. A
        // fast-forward from there would bring `second.txt` along with the agent's work.
        git(&f.repo, &["switch", "-c", "older", "HEAD~1"]);
        let before = head(&f.repo);

        let plan = f.provider.plan_apply(&f.branch(0), &source).unwrap();
        assert_eq!((plan.mode, plan.commits), (ApplyMode::CherryPick, 1));
        assert_eq!(plan.target_branch, "older");
        f.provider.apply_local_branch(&plan).unwrap();
        assert_eq!(
            git(
                &f.repo,
                &["rev-list", "--count", &format!("{before}..HEAD")]
            ),
            "1"
        );
        assert!(f.repo.join("work.txt").exists());
        assert!(!f.repo.join("second.txt").exists());
        assert_eq!(status(&f.repo), "");
    }

    #[test]
    fn a_dirty_checkout_is_refused_before_anything_changes() {
        let f = fixture();
        let tree = f.tree(0);
        write_commit(&tree, "work.txt", "w\n");
        let (before, source) = (head(&f.repo), tip(&f, &f.branch(0)));
        let clean_plan = f.provider.plan_apply(&f.branch(0), &source).unwrap();

        for (file, text, what) in [
            ("base.txt", "edited by the operator", "a changed file"),
            ("notes.txt", "untracked", "a new file"),
        ] {
            let kept = fs::read(f.repo.join(file)).ok();
            fs::write(f.repo.join(file), text).unwrap();
            let refused = f.provider.plan_apply(&f.branch(0), &source).unwrap_err();
            assert!(
                refused.reason.contains("1 uncommitted change"),
                "{what}: {}",
                refused.reason
            );
            assert_eq!(refused.manual, Some(clean_plan.manual_command()), "{what}");
            // A plan made while the checkout was clean is checked again before it is used.
            let late = f.provider.apply_local_branch(&clean_plan).unwrap_err();
            assert!(
                late.reason.contains("1 uncommitted change"),
                "{}",
                late.reason
            );
            assert_eq!(head(&f.repo), before, "{what}");
            assert_eq!(fs::read_to_string(f.repo.join(file)).unwrap(), text);
            assert!(!f.repo.join("work.txt").exists(), "{what}");
            match kept {
                Some(bytes) => fs::write(f.repo.join(file), bytes).unwrap(),
                None => fs::remove_file(f.repo.join(file)).unwrap(),
            }
        }
        assert_eq!(status(&f.repo), "");
        assert!(f.provider.apply_local_branch(&clean_plan).is_ok());
    }

    #[test]
    fn a_conflicting_branch_is_refused_and_leaves_no_cherry_pick_behind() {
        let f = fixture();
        identity(&f.repo);
        let tree = f.tree(0);
        write_commit(&tree, "fine.txt", "applies cleanly\n");
        write_commit(&tree, "base.txt", "the agent's line\n");
        write_commit(&f.repo, "base.txt", "the operator's line\n");
        let (before, source) = (head(&f.repo), tip(&f, &f.branch(0)));

        let plan = f.provider.plan_apply(&f.branch(0), &source).unwrap();
        assert_eq!((plan.mode, plan.commits), (ApplyMode::CherryPick, 2));
        let refused = f.provider.apply_local_branch(&plan).unwrap_err();
        assert!(
            refused.reason.contains("does not apply cleanly"),
            "{}",
            refused.reason
        );
        assert_eq!(refused.manual, Some(plan.manual_command()));
        // The first commit applied before the second met the conflict; both are undone.
        assert_eq!(head(&f.repo), before);
        assert_eq!(status(&f.repo), "");
        assert_eq!(unfinished(&f.repo), [""; 0]);
        assert_eq!(
            fs::read_to_string(f.repo.join("base.txt")).unwrap(),
            "the operator's line\n"
        );
        assert!(!f.repo.join("fine.txt").exists());
        assert_eq!(tip(&f, &f.branch(0)), source);
    }

    #[test]
    fn apply_takes_only_this_runs_branches_at_the_commit_that_was_shown() {
        let f = fixture();
        let tree = f.tree(0);
        write_commit(&tree, "work.txt", "w\n");
        let (before, shown) = (head(&f.repo), tip(&f, &f.branch(0)));
        let plan = f.provider.plan_apply(&f.branch(0), &shown).unwrap();

        // The branch moves on after the plan was shown.
        write_commit(&tree, "later.txt", "l\n");
        for refused in [
            f.provider.apply_local_branch(&plan).unwrap_err(),
            f.provider.plan_apply(&f.branch(0), &shown).unwrap_err(),
        ] {
            assert!(refused.reason.contains("has moved"), "{}", refused.reason);
            assert!(
                refused.reason.contains(&tip(&f, &f.branch(0))[..12]),
                "{}",
                refused.reason
            );
        }
        assert_eq!(head(&f.repo), before);

        // Branches that are not this run's, and things that are not commit ids.
        git(&f.repo, &["branch", "talaria/wf/other/x", &shown]);
        git(&f.repo, &["branch", "side", &shown]);
        let moved = tip(&f, &f.branch(0));
        for (branch, commit) in [
            ("main", before.as_str()),
            ("side", shown.as_str()),
            ("talaria/wf/other/x", shown.as_str()),
            ("../main", shown.as_str()),
            ("--force", shown.as_str()),
            (f.branch(0).as_str(), "HEAD"),
            (f.branch(0).as_str(), "--upload-pack=x"),
            (f.branch(0).as_str(), &moved[..12]),
        ] {
            let refused = f.provider.plan_apply(branch, commit).unwrap_err();
            assert_eq!(refused.manual, None, "{branch} {commit}");
            assert_eq!(head(&f.repo), before, "{branch} {commit}");
        }

        // The checkout moves on after a plan was confirmed.
        let plan = f.provider.plan_apply(&f.branch(0), &moved).unwrap();
        commit(&f.repo, "main-only.txt");
        let after = head(&f.repo);
        let refused = f.provider.apply_local_branch(&plan).unwrap_err();
        assert!(
            refused.reason.contains("changed since"),
            "{}",
            refused.reason
        );
        assert_eq!(head(&f.repo), after);
    }

    #[test]
    fn saved_work_is_applied_like_any_other_branch_of_the_run() {
        let f = fixture();
        let tree = f.tree(0);
        fs::write(tree.join("loose.txt"), "saved\n").unwrap();
        let name = format!("{}{SAVED_SUFFIX}", f.branch(0));
        save_uncommitted(&tree, &name, "saved").unwrap();
        let source = tip(&f, &name);
        let plan = f.provider.plan_apply(&name, &source).unwrap();
        assert_eq!(plan.mode, ApplyMode::FastForward);
        f.provider.apply_local_branch(&plan).unwrap();
        assert_eq!(head(&f.repo), source);
        assert_eq!(
            fs::read_to_string(f.repo.join("loose.txt")).unwrap(),
            "saved\n"
        );
        // The folder still holds its own copy, uncommitted.
        assert_eq!(status(&tree), "?? loose.txt");
    }

    #[test]
    fn nothing_is_applied_to_a_checkout_with_no_branch_or_nothing_to_gain() {
        let f = fixture();
        let tree = f.tree(0);
        let unchanged = tip(&f, &f.branch(0));
        let refused = f.provider.plan_apply(&f.branch(0), &unchanged).unwrap_err();
        assert!(
            refused.reason.contains("already holds"),
            "{}",
            refused.reason
        );
        assert_eq!(refused.manual, None);

        write_commit(&tree, "work.txt", "w\n");
        let source = tip(&f, &f.branch(0));
        git(&f.repo, &["checkout", "--detach"]);
        let before = head(&f.repo);
        let refused = f.provider.plan_apply(&f.branch(0), &source).unwrap_err();
        assert!(refused.reason.contains("no branch"), "{}", refused.reason);
        assert_eq!(head(&f.repo), before);
    }

    #[test]
    fn an_unfinished_operation_in_the_checkout_refuses_an_apply() {
        let f = fixture();
        let tree = f.tree(0);
        write_commit(&tree, "work.txt", "w\n");
        let (before, source) = (head(&f.repo), tip(&f, &f.branch(0)));
        // A bisect leaves the files as they are, so only its own record shows it.
        git(&f.repo, &["bisect", "start"]);
        assert_eq!(status(&f.repo), "");
        let refused = f.provider.plan_apply(&f.branch(0), &source).unwrap_err();
        assert!(
            refused.reason.contains("a bisect is not finished"),
            "{}",
            refused.reason
        );
        assert_eq!(head(&f.repo), before);
        git(&f.repo, &["bisect", "reset"]);
        assert!(f.provider.plan_apply(&f.branch(0), &source).is_ok());
    }

    #[test]
    fn an_unfinished_operation_is_found_in_the_folder_it_belongs_to() {
        let f = fixture();
        let tree = f.tree(0);
        for (at, other) in [(&tree, &f.repo), (&f.repo, &tree)] {
            for (name, what) in IN_PROGRESS {
                let ask = ["rev-parse", "--path-format=absolute", "--git-path", name];
                let record = PathBuf::from(git(at, &ask));
                fs::write(&record, "").unwrap();
                assert_eq!(unfinished_operation(at), Ok(Some(*what)), "{name}");
                assert_eq!(unfinished_operation(other), Ok(None), "{name}");
                fs::remove_file(&record).unwrap();
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_repositorys_hooks_do_not_run_during_an_apply() {
        use std::os::unix::fs::PermissionsExt;
        let f = fixture();
        identity(&f.repo);
        let (first, second) = (f.tree(0), f.tree(1));
        write_commit(&first, "work.txt", "w\n");
        write_commit(&second, "more.txt", "m\n");
        // Every worktree shares the repository's hooks folder, so an agent can write these.
        let marker = f.run.join("hook-ran");
        let hooks = PathBuf::from(git(
            &f.repo,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        ))
        .join("hooks");
        fs::create_dir_all(&hooks).unwrap();
        for name in [
            "pre-commit",
            "pre-merge-commit",
            "prepare-commit-msg",
            "commit-msg",
            "post-commit",
            "post-merge",
            "post-checkout",
            "post-rewrite",
            "reference-transaction",
        ] {
            let hook = hooks.join(name);
            let script = format!("#!/bin/sh\ntouch '{}'\n", marker.to_string_lossy());
            fs::write(&hook, script).unwrap();
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        }

        let plan = f
            .provider
            .plan_apply(&f.branch(0), &tip(&f, &f.branch(0)))
            .unwrap();
        assert_eq!(plan.mode, ApplyMode::FastForward);
        f.provider.apply_local_branch(&plan).unwrap();
        // The checkout has moved, so the second branch is replayed onto it.
        let plan = f
            .provider
            .plan_apply(&f.branch(1), &tip(&f, &f.branch(1)))
            .unwrap();
        assert_eq!(plan.mode, ApplyMode::CherryPick);
        f.provider.apply_local_branch(&plan).unwrap();

        assert!(f.repo.join("work.txt").exists() && f.repo.join("more.txt").exists());
        assert!(!marker.exists(), "no hook may run");
        // The hooks are real: git run the ordinary way in the same checkout runs one.
        fs::write(f.repo.join("plain.txt"), "p\n").unwrap();
        let plain = |args: &[&str]| {
            std::process::Command::new("git")
                .arg("-C")
                .arg(&f.repo)
                .args(args)
                .output()
                .unwrap()
        };
        plain(&["add", "--", "plain.txt"]);
        plain(&["commit", "-m", "plain"]);
        assert!(marker.exists(), "the fixture's hooks must be able to run");
    }

    /// Git run the ordinary way, for what a person does in their own checkout. It may fail.
    fn by_hand(repo: &Path, args: &[&str]) -> std::process::Output {
        std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgSign=false",
            ])
            .env("GIT_EDITOR", "true")
            .args(args)
            .output()
            .unwrap()
    }

    /// Commit a file that an ignore rule covers, as an agent can with `git add -f`.
    fn force_commit(repo: &Path, name: &str, text: &str) {
        if let Some(parent) = repo.join(name).parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(repo.join(name), text).unwrap();
        git(repo, &["add", "-f", "--", name]);
        git(
            repo,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-m",
                name,
            ],
        );
    }

    /// Ignore `patterns` in every worktree of the fixture's repository, committing nothing.
    fn ignore(f: &Fixture, patterns: &str) {
        let exclude = PathBuf::from(git(
            &f.repo,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        ))
        .join("info")
        .join("exclude");
        fs::create_dir_all(exclude.parent().unwrap()).unwrap();
        fs::write(exclude, patterns).unwrap();
    }

    /// Plan an apply of the fixture's worktree `occurrence` and, when it is offered, apply it.
    fn plan_and_apply(f: &Fixture, occurrence: u32) -> Result<Applied, ApplyRefused> {
        let branch = f.branch(occurrence);
        f.provider
            .plan_apply(&branch, &tip(f, &branch))
            .and_then(|plan| f.provider.apply_local_branch(&plan))
    }

    #[test]
    fn an_ignored_file_in_the_way_is_kept_when_a_later_commit_conflicts() {
        let f = fixture();
        identity(&f.repo);
        ignore(&f, "*.tmp\n");
        let tree = f.tree(0);
        force_commit(&tree, "cache.tmp", "the agent's cache\n");
        write_commit(&tree, "base.txt", "the agent's line\n");
        write_commit(&f.repo, "base.txt", "the operator's line\n");
        // The operator's own file. Git does not list it, so the checkout reads as clean.
        let mine = b"mine\0and not to be lost\n";
        fs::write(f.repo.join("cache.tmp"), mine).unwrap();
        assert_eq!(status(&f.repo), "");
        let before = head(&f.repo);

        let refused = plan_and_apply(&f, 0).unwrap_err();
        assert_eq!(
            fs::read(f.repo.join("cache.tmp")).unwrap(),
            mine,
            "the ignored file is kept byte for byte"
        );
        assert!(refused.reason.contains("cache.tmp"), "{}", refused.reason);
        assert!(
            refused.reason.contains("Nothing was applied"),
            "{}",
            refused.reason
        );
        // Run by hand, the command would overwrite the file, so none is offered.
        assert_eq!(refused.manual, None);
        assert_eq!(head(&f.repo), before);
        assert_eq!(status(&f.repo), "");
        assert!(unfinished(&f.repo).is_empty());
    }

    #[test]
    fn an_ignored_file_in_the_way_refuses_a_clean_fast_forward_and_a_clean_cherry_pick() {
        for beside in [false, true] {
            let f = fixture();
            identity(&f.repo);
            ignore(&f, "*.tmp\n");
            let tree = f.tree(0);
            write_commit(&tree, "work.txt", "w\n");
            force_commit(&tree, "cache.tmp", "the agent's cache\n");
            if beside {
                write_commit(&f.repo, "main-only.txt", "m\n");
            }
            let mine = b"mine\n";
            fs::write(f.repo.join("cache.tmp"), mine).unwrap();
            let before = head(&f.repo);

            let refused = plan_and_apply(&f, 0).unwrap_err();
            assert_eq!(
                fs::read(f.repo.join("cache.tmp")).unwrap(),
                mine,
                "cherry-pick {beside}: the ignored file is kept"
            );
            assert!(refused.reason.contains("cache.tmp"), "{}", refused.reason);
            assert_eq!(head(&f.repo), before, "cherry-pick {beside}");
            assert!(!f.repo.join("work.txt").exists(), "nothing was written");

            // Moved out of the way, the same branch applies.
            fs::rename(f.repo.join("cache.tmp"), f.run.join("kept.tmp")).unwrap();
            let applied = plan_and_apply(&f, 0).unwrap();
            assert_eq!(
                applied.plan.mode,
                if beside {
                    ApplyMode::CherryPick
                } else {
                    ApplyMode::FastForward
                }
            );
            assert_eq!(
                fs::read_to_string(f.repo.join("cache.tmp")).unwrap(),
                "the agent's cache\n"
            );
        }
    }

    #[test]
    fn an_ignored_file_or_folder_where_a_path_is_needed_refuses_an_apply() {
        // (what the agent commits, what the operator has, ignored, where the collision is)
        let cases: [(&str, &str, &str, &str); 4] = [
            // A file where the branch needs a folder.
            ("build/out.txt", "build", "build\n", "build"),
            // A folder, with a file in it, where the branch puts a file.
            ("gen", "gen/local.bin", "gen\n", "gen"),
            // A file inside a folder that is ignored whole.
            (
                "out/report.txt",
                "out/report.txt",
                "out/\n",
                "out/report.txt",
            ),
            // A file put there and removed again by a later commit is still written on the way.
            ("scratch.tmp", "scratch.tmp", "*.tmp\n", "scratch.tmp"),
        ];
        for (theirs, mine, pattern, named) in cases {
            for beside in [false, true] {
                let f = fixture();
                identity(&f.repo);
                ignore(&f, pattern);
                let tree = f.tree(0);
                force_commit(&tree, theirs, "theirs\n");
                if theirs == "scratch.tmp" {
                    git(&tree, &["rm", "-q", "--", theirs]);
                    git(
                        &tree,
                        &[
                            "-c",
                            "user.name=Test",
                            "-c",
                            "user.email=test@example.invalid",
                            "commit",
                            "-m",
                            "remove it again",
                        ],
                    );
                    write_commit(&tree, "kept.txt", "k\n");
                }
                if beside {
                    write_commit(&f.repo, "main-only.txt", "m\n");
                }
                let path = f.repo.join(mine);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(&path, b"mine\n").unwrap();
                assert_eq!(status(&f.repo), "", "{theirs}: git lists nothing");
                let before = head(&f.repo);

                // A branch that is fast-forwarded never writes the file it added and removed.
                let passes = theirs == "scratch.tmp" && !beside;
                match plan_and_apply(&f, 0) {
                    Ok(_) if passes => {}
                    Ok(applied) => panic!("{theirs} beside {beside}: applied {applied:?}"),
                    Err(refused) => {
                        assert!(!passes, "{}", refused.reason);
                        assert!(
                            refused.reason.contains(named),
                            "{theirs} beside {beside}: {}",
                            refused.reason
                        );
                        assert_eq!(head(&f.repo), before, "{theirs} beside {beside}");
                    }
                }
                assert_eq!(
                    fs::read(&path).unwrap(),
                    b"mine\n",
                    "{theirs} beside {beside}: the operator's file is kept"
                );
            }
        }
    }

    #[test]
    fn a_tracked_folder_that_becomes_a_file_applies_unless_it_holds_an_untracked_file() {
        for (beside, local) in [(false, false), (true, false), (false, true), (true, true)] {
            let f = fixture();
            identity(&f.repo);
            ignore(&f, "*.tmp\n");
            let tree = f.tree(0);
            force_commit(&tree, "pkg/a.txt", "a\n");
            plan_and_apply(&f, 0).unwrap();
            assert!(f.repo.join("pkg/a.txt").exists());
            // The branch now replaces the folder with a file of the same name.
            git(&tree, &["rm", "-q", "-r", "--", "pkg"]);
            write_commit(&tree, "pkg", "a file now\n");
            if beside {
                write_commit(&f.repo, "main-only.txt", "m\n");
            }
            if local {
                fs::write(f.repo.join("pkg/local.tmp"), "mine\n").unwrap();
            }
            assert_eq!(status(&f.repo), "");
            let before = head(&f.repo);

            let outcome = plan_and_apply(&f, 0);
            if local {
                let refused = outcome.unwrap_err();
                assert!(refused.reason.contains("pkg"), "{}", refused.reason);
                assert_eq!(
                    fs::read_to_string(f.repo.join("pkg/local.tmp")).unwrap(),
                    "mine\n",
                    "beside {beside}"
                );
                assert_eq!(head(&f.repo), before);
            } else {
                outcome.unwrap_or_else(|refused| panic!("beside {beside}: {}", refused.reason));
                assert_eq!(
                    fs::read_to_string(f.repo.join("pkg")).unwrap(),
                    "a file now\n"
                );
            }
        }
    }

    #[test]
    fn an_ignored_file_that_is_not_in_the_way_does_not_stop_an_apply() {
        let f = fixture();
        identity(&f.repo);
        ignore(&f, "*.tmp\nlocal/\n");
        let tree = f.tree(0);
        write_commit(&tree, "work.txt", "w\n");
        force_commit(&tree, "src/deep/new.txt", "n\n");
        fs::write(f.repo.join("cache.tmp"), "mine\n").unwrap();
        fs::create_dir_all(f.repo.join("local")).unwrap();
        fs::write(f.repo.join("local/notes.txt"), "mine\n").unwrap();
        fs::create_dir_all(f.repo.join("src")).unwrap();
        fs::write(f.repo.join("src/build.tmp"), "mine\n").unwrap();

        let applied = plan_and_apply(&f, 0).unwrap();
        assert_eq!(applied.plan.mode, ApplyMode::FastForward);
        assert!(f.repo.join("src/deep/new.txt").exists());
        for kept in ["cache.tmp", "local/notes.txt", "src/build.tmp"] {
            assert_eq!(fs::read_to_string(f.repo.join(kept)).unwrap(), "mine\n");
        }
    }

    #[test]
    fn a_file_git_was_told_to_leave_alone_is_not_overwritten() {
        for flag in ["--assume-unchanged", "--skip-worktree"] {
            for beside in [false, true] {
                let f = fixture();
                identity(&f.repo);
                let tree = f.tree(0);
                write_commit(&tree, "base.txt", "the agent's line\n");
                if beside {
                    write_commit(&f.repo, "main-only.txt", "m\n");
                }
                // Git no longer looks at the file, so the operator's edit does not show. Git
                // itself refuses to write over such a file; this pins that it stays so.
                git(&f.repo, &["update-index", flag, "--", "base.txt"]);
                fs::write(f.repo.join("base.txt"), "the operator's edit\n").unwrap();
                assert_eq!(status(&f.repo), "", "{flag}");
                let before = head(&f.repo);

                let outcome = plan_and_apply(&f, 0);
                assert_eq!(
                    fs::read_to_string(f.repo.join("base.txt")).unwrap(),
                    "the operator's edit\n",
                    "{flag} beside {beside}: {outcome:?}"
                );
                let refused = outcome.unwrap_err();
                assert!(
                    refused.reason.contains("The checkout is as it was"),
                    "{flag} beside {beside}: {}",
                    refused.reason
                );
                assert_eq!(head(&f.repo), before, "{flag} beside {beside}");
                assert!(unfinished(&f.repo).is_empty(), "{flag} beside {beside}");
            }
        }
    }

    #[test]
    fn a_cherry_pick_sequence_the_operator_left_open_is_refused_and_left_alone() {
        let f = fixture();
        identity(&f.repo);
        let tree = f.tree(0);
        write_commit(&tree, "work.txt", "w\n");
        // The operator picks two commits of their own. The first conflicts.
        git(&f.repo, &["checkout", "-q", "-b", "side"]);
        write_commit(&f.repo, "base.txt", "side\n");
        write_commit(&f.repo, "second.txt", "s\n");
        git(&f.repo, &["checkout", "-q", "main"]);
        write_commit(&f.repo, "base.txt", "main\n");
        assert!(
            !by_hand(&f.repo, &["cherry-pick", "side~1", "side"])
                .status
                .success()
        );
        // They resolve it and commit by hand, which leaves the rest of the sequence waiting.
        fs::write(f.repo.join("base.txt"), "resolved\n").unwrap();
        assert!(
            by_hand(&f.repo, &["add", "--", "base.txt"])
                .status
                .success()
        );
        assert!(
            by_hand(&f.repo, &["commit", "-m", "resolved"])
                .status
                .success()
        );
        let sequencer = PathBuf::from(git(
            &f.repo,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "sequencer",
            ],
        ));
        let todo = fs::read(sequencer.join("todo")).unwrap();
        assert!(!todo.is_empty(), "one commit is still to be picked");
        assert_eq!(status(&f.repo), "", "the checkout reads as clean");
        assert!(unfinished(&f.repo).iter().all(|name| *name == "sequencer"));
        let before = head(&f.repo);

        let refused = plan_and_apply(&f, 0).unwrap_err();
        assert_eq!(
            fs::read(sequencer.join("todo")).ok(),
            Some(todo),
            "the operator's sequence is still there: {}",
            refused.reason
        );
        assert!(refused.reason.contains("cherry-pick"), "{}", refused.reason);
        assert!(
            refused.reason.contains("Nothing was applied"),
            "{}",
            refused.reason
        );
        assert_eq!(head(&f.repo), before);
        // The operator can still finish what they started.
        assert!(
            by_hand(&f.repo, &["cherry-pick", "--continue"])
                .status
                .success()
        );
        assert!(f.repo.join("second.txt").exists());
    }

    #[test]
    fn only_a_cherry_pick_this_apply_started_is_undone() {
        let f = fixture();
        identity(&f.repo);
        git(&f.repo, &["checkout", "-q", "-b", "side"]);
        write_commit(&f.repo, "base.txt", "side\n");
        let theirs = head(&f.repo);
        git(&f.repo, &["checkout", "-q", "main"]);
        write_commit(&f.repo, "base.txt", "main\n");
        assert_eq!(picking(&f.repo), None);
        // The operator's own pick stops on a conflict.
        assert!(!by_hand(&f.repo, &["cherry-pick", "side"]).status.success());
        assert_eq!(picking(&f.repo), Some(theirs.clone()));
        let ours = "1".repeat(40);
        assert!(!started_here(&f.repo, std::slice::from_ref(&ours)));
        assert!(started_here(&f.repo, &[ours.clone(), theirs.clone()]));
        assert!(
            by_hand(&f.repo, &["cherry-pick", "--abort"])
                .status
                .success()
        );
        assert!(
            !started_here(&f.repo, std::slice::from_ref(&ours)),
            "nothing is under way"
        );

        // A sequence of several, with its first commit finished by hand: it has stopped on
        // nothing, and what it still lists says whose it is.
        git(&f.repo, &["checkout", "-q", "side"]);
        write_commit(&f.repo, "second.txt", "s\n");
        let second = head(&f.repo);
        git(&f.repo, &["checkout", "-q", "main"]);
        assert!(
            !by_hand(&f.repo, &["cherry-pick", "side~1", "side"])
                .status
                .success()
        );
        fs::write(f.repo.join("base.txt"), "resolved\n").unwrap();
        assert!(
            by_hand(&f.repo, &["add", "--", "base.txt"])
                .status
                .success()
        );
        assert!(
            by_hand(&f.repo, &["commit", "-m", "resolved"])
                .status
                .success()
        );
        assert_eq!(picking(&f.repo), None);
        // Git keeps the commit it stopped on in the list until the sequence is continued.
        assert_eq!(queued(&f.repo).map(|ids| ids.len()), Some(2));
        assert!(!started_here(&f.repo, std::slice::from_ref(&ours)));
        // Sharing one commit with the list is not enough: all of it has to be this apply's.
        assert!(!started_here(&f.repo, &[ours.clone(), second.clone()]));
        assert!(started_here(&f.repo, &[ours, theirs, second]));
    }

    #[test]
    fn a_merge_program_the_repository_names_is_never_run() {
        let f = fixture();
        identity(&f.repo);
        let tree = f.tree(0);
        let marker = f.run.join("merge-program-ran");
        // An agent can write both of these: the attribute in its branch and the program in the
        // configuration every worktree of the repository shares.
        write_commit(&tree, ".gitattributes", "* merge=planted\n");
        write_commit(&tree, "base.txt", "the agent's line\n");
        git(
            &tree,
            &[
                "config",
                "merge.planted.driver",
                &format!("touch '{}'", marker.to_string_lossy()),
            ],
        );
        write_commit(&f.repo, "base.txt", "the operator's line\n");
        let (before, source) = (head(&f.repo), tip(&f, &f.branch(0)));

        let refused = f.provider.plan_apply(&f.branch(0), &source).unwrap_err();
        assert!(
            refused.reason.contains("merge.planted.driver"),
            "{}",
            refused.reason
        );
        assert!(refused.manual.is_some());
        assert!(!marker.exists(), "the program must not run");
        assert_eq!(head(&f.repo), before);
        assert_eq!(status(&f.repo), "");

        // A fast-forward merges nothing, so it is still offered.
        let g = fixture();
        let tree = g.tree(0);
        write_commit(&tree, "work.txt", "w\n");
        git(&tree, &["config", "merge.planted.driver", "false"]);
        let source = tip(&g, &g.branch(0));
        let plan = g.provider.plan_apply(&g.branch(0), &source).unwrap();
        assert_eq!(plan.mode, ApplyMode::FastForward);
    }
}
