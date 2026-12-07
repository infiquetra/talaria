//! Owner-driven inspection and cleanup of one run's retained worktrees and branches.
//!
//! Nothing here runs by itself: a person asks for it. The list of worktrees comes only from the
//! run's own provenance records (the sidecar files next to the worktrees), and every git call
//! goes through the hardened runner of the parent module.

use super::*;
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
}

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
enum Rule {
    /// Clean folders whose work the source checkout's HEAD contains.
    Safe,
    /// Everything inside the run's worktrees folder.
    Force,
    /// As `Safe`, and only a folder that still has its recorded branch checked out, so the
    /// one branch a removal deletes is the branch the run made for that worktree.
    OwnBranch,
}

/// Where a prune is with the removal of one folder. A test changes the folder at that point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Moment {
    /// Every check has passed and the folder is about to be removed.
    Judged,
    /// The folder has been moved out of reach and examined again there.
    SetAside,
}

/// What became of a folder a prune set aside to remove.
enum SetAside {
    /// Removed, with this many verified build output folders in it.
    Removed(usize),
    /// Not as it was examined, so it was moved back, for these reasons.
    Changed(Vec<String>),
}

/// Where a prune keeps a worktree's folder while it removes it: beside the folder, under a name
/// no worktree has.
fn aside(folder: &Path) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(folder.file_name().unwrap_or_default());
    name.push(".removing");
    folder.with_file_name(name)
}

fn build_output_note(count: usize) -> Vec<String> {
    if count == 0 {
        return Vec::new();
    }
    vec![format!(
        "{} deleted with the folder",
        plural(count, "verified build output folder")
    )]
}

fn plural(count: usize, noun: &str) -> String {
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

fn os_path(bytes: &[u8]) -> PathBuf {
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

/// Classify one ignored entry reported by `git status`, given its path relative to `folder`.
fn classify_ignored(folder: &Path, raw: &[u8]) -> IgnoredEntry {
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

fn folder_status(folder: &Path) -> Result<FolderStatus, String> {
    let out = checked(
        folder,
        &[
            "status".as_ref(),
            "--porcelain".as_ref(),
            "-z".as_ref(),
            "--ignored".as_ref(),
            // A user's `status.showUntrackedFiles=no` would hide every untracked and ignored file
            // and make a folder that holds work look empty.
            "--untracked-files=normal".as_ref(),
            "--ignore-submodules=all".as_ref(),
        ],
    )?;
    let mut status = FolderStatus {
        changed: 0,
        ignored: Vec::new(),
    };
    let mut fields = out.split(|&b| b == 0).filter(|field| !field.is_empty());
    while let Some(field) = fields.next() {
        if let Some(path) = field.strip_prefix(b"!! ") {
            status.ignored.push(classify_ignored(folder, path));
        } else {
            status.changed += 1;
            // A rename or copy entry is followed by a second field holding the old path.
            if field.iter().take(2).any(|&b| b == b'R' || b == b'C') {
                fields.next();
            }
        }
    }
    Ok(status)
}

fn head_of(folder: &Path) -> Result<String, String> {
    text(folder, &["rev-parse".as_ref(), "HEAD".as_ref()])
}

/// Commits reachable from `tip` that the source checkout's HEAD does not contain.
fn unmerged(repo: &Path, tip: &str) -> Result<usize, String> {
    text(
        repo,
        &[
            "rev-list".as_ref(),
            "--count".as_ref(),
            tip.as_ref(),
            "--not".as_ref(),
            "HEAD".as_ref(),
        ],
    )
    .and_then(|n| n.parse::<usize>().map_err(|e| e.to_string()))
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
    fn worktrees_root(&self) -> Result<PathBuf, String> {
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
    fn is_repo_worktree(folder: &Path, repo: &Path) -> bool {
        folder.is_dir()
            && checked(folder, &["rev-parse".as_ref(), "--show-toplevel".as_ref()])
                .ok()
                .and_then(|root| path_output(&root).ok())
                .as_deref()
                == Some(folder)
            && Self::common(folder)
                .ok()
                .zip(Self::common(repo).ok())
                .is_some_and(|(a, b)| a == b)
    }

    /// Look at one worktree. The second value is false when its path leaves this run's
    /// worktrees folder; such a path is never examined with git and never touched.
    fn examine(&self, repo: &Path, root: &Path, side: &Sidecar) -> (WorktreeReport, bool) {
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
                        report.branch_tip = Some(tip);
                        tips.push(reference);
                    }
                    Err(error) => problems.push(format!("cannot read the branch: {error}")),
                }
            }
            Ok(false) => {}
            Err(error) => problems.push(format!("cannot look up the branch: {error}")),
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
        if !tips.is_empty() {
            let mut args: Vec<&OsStr> = vec!["rev-list".as_ref(), "--count".as_ref()];
            args.extend(tips.iter().map(|tip| OsStr::new(tip.as_str())));
            args.push(OsStr::new("--not"));
            args.push(OsStr::new("HEAD"));
            match text(repo, &args).and_then(|n| n.parse::<usize>().map_err(|e| e.to_string())) {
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

    /// Remove this run's worktrees, their branches and their provenance records.
    ///
    /// Without `force`, only a worktree that is clean and whose work the source checkout's HEAD
    /// already contains is removed; everything else is kept with the reason. With `force`,
    /// everything inside the run's own worktrees folder goes, and the entry says what was
    /// discarded. `dry_run` decides and reports but changes nothing.
    pub fn clean_up(&self, force: bool, dry_run: bool) -> Result<Vec<CleanupEntry>, String> {
        let mut state = self.lock();
        let repo = self.repo(&mut state)?;
        let root = self.worktrees_root()?;
        Ok(self
            .owned(&repo)
            .into_iter()
            .map(|(file, side)| {
                let examined = self.examine(&repo, &root, &side);
                let rule = if force { Rule::Force } else { Rule::Safe };
                self.settle(&repo, &file, examined, rule, dry_run, &mut |_, _| {})
            })
            .collect())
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
        self.prune_observed(dry_run, veto, &mut |_, _| {})
    }

    /// [`Self::prune`], calling `observe` with the folder at each [`Moment`] of its removal.
    fn prune_observed(
        &self,
        dry_run: bool,
        veto: &mut dyn FnMut(&Path, &str) -> Vec<String>,
        observe: &mut dyn FnMut(Moment, &Path),
    ) -> Result<Vec<CleanupEntry>, String> {
        let mut state = self.lock();
        let repo = self.repo(&mut state)?;
        let root = self.worktrees_root()?;
        Ok(self
            .owned(&repo)
            .into_iter()
            .map(|(file, side)| {
                let mut reasons = veto(&repo, &side.branch);
                reasons.extend(Self::put_back(&repo, &root.join(side.call()), dry_run));
                // Examined after the caller's checks, so the folder is judged as it is right
                // before its removal.
                let (report, contained) = self.examine(&repo, &root, &side);
                if reasons.is_empty() {
                    let rule = Rule::OwnBranch;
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
            .collect())
    }

    fn settle(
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
            if switched && rule == Rule::OwnBranch {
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
        if report.changed_files > 0 {
            reasons.push(format!(
                "{} in the folder",
                plural(report.changed_files, "uncommitted changed file")
            ));
        }
        if switched {
            match head_of(&report.path).and_then(|head| unmerged(repo, &head)) {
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
            discarded = build_output_note(report.ignored_build_output);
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
                Vec::new(),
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
        if rule == Rule::OwnBranch && report.folder_exists {
            match Self::remove_set_aside(repo, &report, observe) {
                Ok(SetAside::Removed(build_output)) => {
                    discarded = build_output_note(build_output);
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
            None => self.delete(repo, sidecar, gone.as_ref().unwrap_or(&report), force),
        };
        match result {
            Ok(()) => done(report, CleanupAction::Removed, Vec::new(), discarded),
            Err(error) => entry(report, CleanupAction::Failed, vec![error], Vec::new()),
        }
    }

    /// Put back a folder that a prune set aside and did not finish with, so that it is judged
    /// where its record expects it. A reason is returned when the folder stays set aside.
    fn put_back(repo: &Path, folder: &Path, dry_run: bool) -> Option<String> {
        let held = aside(folder);
        if !present(&held) {
            return None;
        }
        let left = format!(
            "a removal that did not finish left this worktree's folder at {}",
            held.display()
        );
        if dry_run {
            return Some(format!("{left}; prune --apply moves it back"));
        }
        if present(folder) {
            return Some(format!("{left}, and another folder now has its place"));
        }
        checked(
            repo,
            &[
                "worktree".as_ref(),
                "move".as_ref(),
                held.as_os_str(),
                folder.as_os_str(),
            ],
        )
        .err()
        .map(|e| format!("{left}, and it cannot be moved back: {e}"))
    }

    /// Remove a folder a prune judged clean, without deleting anything that was not looked at.
    ///
    /// `git worktree remove` refuses a folder with changed or untracked files and deletes
    /// whatever git ignores along with the rest, so an ignored file written after the folder
    /// was examined would go with it. The folder is therefore first moved to a name beside its
    /// own, which takes it away from anything that writes to its path, and examined again
    /// there. It is removed only if it is still clean. Otherwise it is moved back and kept.
    fn remove_set_aside(
        repo: &Path,
        report: &WorktreeReport,
        observe: &mut dyn FnMut(Moment, &Path),
    ) -> Result<SetAside, String> {
        let held = aside(&report.path);
        if present(&held) {
            return Err(format!(
                "{} is in the way of setting the folder aside to remove it",
                held.display()
            ));
        }
        let move_to = |from: &Path, to: &Path| {
            checked(
                repo,
                &[
                    "worktree".as_ref(),
                    "move".as_ref(),
                    from.as_os_str(),
                    to.as_os_str(),
                ],
            )
        };
        move_to(&report.path, &held)
            .map_err(|e| format!("cannot set the folder aside to remove it: {e}"))?;
        let back = |why: String| match move_to(&held, &report.path) {
            Ok(_) => why,
            Err(e) => format!(
                "{why}; the folder could not be moved back and is now at {}: {e}",
                held.display()
            ),
        };
        let examined = report.folder_head.as_ref().or(report.branch_tip.as_ref());
        let mut changes = Vec::new();
        match head_of(&held) {
            Ok(head) if Some(&head) == examined => {}
            Ok(head) => changes.push(format!("it now has commit {head} checked out")),
            Err(error) => changes.push(format!("cannot read the folder's HEAD: {error}")),
        }
        // The last look at the folder. Nothing but the removal itself follows it.
        let build_output = match folder_status(&held) {
            Ok(status) => {
                if status.changed > 0 {
                    changes.push(plural(status.changed, "uncommitted changed file"));
                }
                let build_output = status.count(IgnoredKind::BuildOutput);
                let other = status.ignored.len() - build_output;
                if other > 0 {
                    changes.push(format!(
                        "{} that removal would delete (not verified build output)",
                        plural(other, "ignored file or folder")
                    ));
                }
                build_output
            }
            Err(error) => {
                changes.push(format!("cannot read the folder's status: {error}"));
                0
            }
        };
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
        observe(Moment::SetAside, &held);
        let removed = checked(
            repo,
            &["worktree".as_ref(), "remove".as_ref(), held.as_os_str()],
        );
        match removed {
            Ok(_) => Ok(SetAside::Removed(build_output)),
            Err(e) => Err(back(format!("cannot remove the folder: {e}"))),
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
            match unmerged(repo, &recorded)? {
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
                None => match unmerged(repo, &reference)? {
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
        checked(
            repo,
            &[
                "worktree".as_ref(),
                "remove".as_ref(),
                report.path.as_os_str(),
            ],
        )
        .map_err(|e| format!("cannot remove the folder: {e}"))?;
        let delete = |branch: &str| {
            checked(
                repo,
                &[
                    "branch".as_ref(),
                    "-d".as_ref(),
                    "--".as_ref(),
                    branch.as_ref(),
                ],
            )
            .map(|_| ())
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
        force: bool,
    ) -> Result<(), String> {
        if report.folder_exists {
            let mut args = vec![OsStr::new("worktree"), OsStr::new("remove")];
            if force {
                args.push(OsStr::new("--force"));
            }
            args.push(report.path.as_os_str());
            checked(repo, &args).map_err(|e| format!("cannot remove the folder: {e}"))?;
        } else if Self::registered(repo, &report.path)? {
            // The folder is already gone. `worktree remove` on its path drops only this entry;
            // a bare `worktree prune` would drop every stale entry in the repository.
            let mut args = vec![OsStr::new("worktree"), OsStr::new("remove")];
            if force {
                args.push(OsStr::new("--force"));
            }
            args.push(report.path.as_os_str());
            checked(repo, &args).map_err(|e| format!("cannot drop the worktree entry: {e}"))?;
        }
        if Self::branch_exists(repo, &report.branch)? {
            // The safe form refuses a branch whose work HEAD lacks; only --force discards it.
            let flag = if force { "-D" } else { "-d" };
            checked(
                repo,
                &[
                    "branch".as_ref(),
                    flag.as_ref(),
                    "--".as_ref(),
                    report.branch.as_ref(),
                ],
            )
            .map_err(|e| format!("the folder is gone but the branch stays: {e}"))?;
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

    fn commit(repo: &Path, name: &str) {
        fs::write(repo.join(name), name).unwrap();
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
            .prune_observed(false, &mut |_, _| Vec::new(), at)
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
}
