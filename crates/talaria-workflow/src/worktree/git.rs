use super::provenance::{Sidecar, Start, canonical, legacy_paths, valid_commit, valid_digest};
use crate::join::quoted;
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{Mutex, MutexGuard, OnceLock},
};

mod aside;
mod both;
mod changed;
mod checked;
pub(crate) use both::{Both, is_document};
pub(crate) use changed::{NOTHING_IN_COMMON, own_changes};
pub(crate) use checked::CheckFolder;
mod expiry;
mod join;
mod land;
mod landed;
mod manage;
mod merge;
mod save;
mod unseen;
mod untouched;
pub(crate) use join::{ALL_REFS, AgentTree, Step, Survey, holder, older_than, rev_list};
pub use join::{Commit, FolderContents};
pub use manage::{
    Applied, ApplyMode, ApplyPlan, ApplyRefused, BranchWork, CleanupAction, CleanupEntry,
    IgnoredEntry, IgnoredKind, SavedBranch, WorktreeReport,
};
pub(crate) use merge::{
    Conflict, JoinFolder, Merge, Unchanged, branch_name, branch_tip, commit_named, different,
    different_since, has_changes_of, has_file, independent, merge_program, no_commit, settled,
    tree_of,
};
pub(crate) use save::submodules_hold_more;
pub use save::{SAVED_SUFFIX, SavedWork, save_uncommitted};
pub(crate) use untouched::UNTOUCHED;

/// By the call of a folder: the commit with all its work, and the one that this landed as.
pub(crate) type LandedWork = BTreeMap<String, (String, String)>;

/// One provider owns a run's provenance and serialises its local Git operations.
pub struct GitWorktrees {
    run_dir: PathBuf,
    source_cwd: PathBuf,
    run_id: String,
    /// The commit of [`Self::starting_from`].
    starts_from: Option<String>,
    /// What landed of the folders of a swarm, read when somebody lists or removes them.
    finished: OnceLock<Result<LandedWork, String>>,
    initial_error: Option<String>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    repo_root: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeInfo {
    pub call: String,
    pub path: PathBuf,
    pub branch: String,
    pub base_commit: String,
    pub dirty: bool,
}

/// Every git call here may run in a folder an agent wrote to. Repository configuration there can
/// name programs (`core.fsmonitor`), so the options that could run one are switched off and no
/// optional locks are taken, as the leftover-edits check in the runner does.
fn run(repo: &Path, args: &[&OsStr]) -> Result<Output, String> {
    run_with(repo, args, &[])
}

/// What keeps a command from fetching an object that a partial clone lacks. An agent can write
/// configuration that names the program to fetch with. Older Git does not know the first setting,
/// and the second one allows no transport at all. Commands that check files out, compare commits
/// or apply them go without, because a partial clone has to fetch for those.
const NO_FETCH: [(&str, &str); 2] = [("GIT_NO_LAZY_FETCH", "1"), ("GIT_ALLOW_PROTOCOL", "")];

/// Variables that point git at another repository, index or object store than those of the folder
/// it runs in. Talaria can have inherited them, for example from a Git hook.
pub(crate) const POINTS_ELSEWHERE: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
];

/// The status that tells whether an agent left something in a folder. Each entry ends with a NUL.
/// A submodule counts when another commit is checked out in it, which git can tell without running
/// in it.
pub(crate) const STATUS: [&str; 6] = [
    "status",
    "--porcelain",
    "-z",
    "--no-renames",
    "--untracked-files=normal",
    "--ignore-submodules=dirty",
];

/// Git options that prevent repository configuration from starting another program.
fn hardened<'a>(args: &[&'a OsStr]) -> Vec<&'a OsStr> {
    let mut all: Vec<&OsStr> = vec![
        "-c".as_ref(),
        if cfg!(windows) {
            "core.hooksPath=NUL".as_ref()
        } else {
            "core.hooksPath=/dev/null".as_ref()
        },
        "-c".as_ref(),
        "commit.gpgSign=false".as_ref(),
    ];
    all.extend_from_slice(args);
    all
}

fn base_command(repo: &Path, args: &[&OsStr], env: &[(&str, &OsStr)]) -> Command {
    let mut command = Command::new("git");
    for name in POINTS_ELSEWHERE {
        command.env_remove(name);
    }
    command
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
        ])
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .envs(env.iter().copied());
    command
}

/// Configuration that switches off every program the repository's configuration can name: each
/// filter driver that its own configuration (local, worktree or an included file) sets, and each
/// hook in any configuration, which Git 2.54 and newer runs whatever `core.hooksPath` says. User
/// and system filters such as Git LFS remain.
fn program_overrides(
    repo: &Path,
    env: &[(&str, &OsStr)],
) -> Result<Vec<(String, OsString)>, String> {
    let mut config_env = env.to_vec();
    config_env.push(("LC_ALL", OsStr::new("C")));
    let output = base_command(
        repo,
        &hardened(&[
            "config".as_ref(),
            "--show-scope".as_ref(),
            "-z".as_ref(),
            "--get-regexp".as_ref(),
            r"^(filter|hook)\.".as_ref(),
        ]),
        &config_env,
    )
    .output()
    .map_err(|error| format!("cannot read the repository's filter settings: {error}"))?;
    // Exit status 1 means no matching setting.
    if !output.status.success() && output.status.code() != Some(1) {
        return Err(format!(
            "cannot read the repository's filter settings: {}",
            reason(&output)
        ));
    }
    let fields: Vec<&[u8]> = output.stdout.split(|&b| b == 0).collect();
    // `filter.<name>` and `hook.<name>`, in the bytes git printed: a name need not be UTF-8.
    let mut programs: Vec<&[u8]> = Vec::new();
    for pair in fields.chunks(2) {
        let [scope, entry] = pair else { continue };
        let key = entry.split(|&b| b == b'\n').next().unwrap_or_default();
        let Some(end) = key.iter().rposition(|&b| b == b'.') else {
            continue;
        };
        let program = &key[..end];
        let the_persons = matches!(*scope, b"global" | b"system" | b"command");
        let named =
            program.starts_with(b"hook.") || (program.starts_with(b"filter.") && !the_persons);
        if named && !programs.contains(&program) {
            programs.push(program);
        }
    }
    let from = env
        .iter()
        .find(|(name, _)| *name == "GIT_CONFIG_COUNT")
        .map(|(_, value)| value.to_os_string())
        .or_else(|| std::env::var_os("GIT_CONFIG_COUNT"))
        .and_then(|value| value.to_str().and_then(|value| value.trim().parse().ok()))
        .unwrap_or(0);
    let mut overrides = Vec::new();
    let mut number = from;
    for program in programs {
        let settings: &[(&str, &str)] = if program.starts_with(b"hook.") {
            &[("enabled", "false")]
        } else {
            &[
                ("clean", ""),
                ("smudge", ""),
                ("process", ""),
                ("required", "false"),
            ]
        };
        for (variable, value) in settings {
            let key = [program, b".", variable.as_bytes()].concat();
            overrides.push((
                format!("GIT_CONFIG_KEY_{number}"),
                manage::os_path(&key).into_os_string(),
            ));
            overrides.push((format!("GIT_CONFIG_VALUE_{number}"), OsString::from(value)));
            number += 1;
        }
    }
    if number > from {
        overrides.push((
            "GIT_CONFIG_COUNT".into(),
            OsString::from(number.to_string()),
        ));
    }
    Ok(overrides)
}

/// Whether this command only reads commits, refs or where the repository is. Such a command touches
/// no file of the folder and moves no ref, so Git has no filter and no hook to run for it. Only
/// what is known to be so is named: `status`, `diff` and `ls-files` read files through a filter.
fn only_reads_history(args: &[&OsStr]) -> bool {
    let word = |at: usize| args.get(at).and_then(|arg| arg.to_str());
    match word(0) {
        Some("rev-parse" | "rev-list" | "merge-base" | "show-ref" | "for-each-ref") => true,
        Some("branch") => args.len() == 2 && word(1) == Some("--show-current"),
        Some("worktree") => word(1) == Some("list"),
        _ => false,
    }
}

/// The variables that keep this one command from starting a program the repository names. The
/// configuration is read for every command anew, because an agent can change it at any time. A
/// command that [`only_reads_history`] could start one only to fetch, so it needs no reading.
fn programs_off(
    repo: &Path,
    args: &[&OsStr],
    env: &[(&str, &OsStr)],
) -> Result<Vec<(String, OsString)>, String> {
    if only_reads_history(args) {
        return Ok(NO_FETCH
            .map(|(name, value)| (name.into(), value.into()))
            .into());
    }
    program_overrides(repo, env)
}

/// A command for a caller that runs it itself. It fetches nothing and takes no optional lock.
pub(crate) fn safe_command(repo: &Path, args: &[&OsStr]) -> Result<Command, String> {
    let overrides = programs_off(repo, args, &[])?;
    let mut command = base_command(repo, &hardened(args), &[]);
    command.envs(NO_FETCH).envs(overrides);
    Ok(command)
}

/// `run` with extra environment variables for this one command.
fn run_with(repo: &Path, args: &[&OsStr], env: &[(&str, &OsStr)]) -> Result<Output, String> {
    run_on(repo, args, env, &[])
}

/// [`run_with`] with `input` on the command's standard input, which git has to read before it
/// answers.
fn run_on(
    repo: &Path,
    args: &[&OsStr],
    env: &[(&str, &OsStr)],
    input: &[u8],
) -> Result<Output, String> {
    let overrides = programs_off(repo, args, env)?;
    let mut child = base_command(repo, &hardened(args), env)
        .envs(overrides)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                format!("worktree isolation needs git on PATH: {e}")
            } else {
                format!("cannot run git: {e}")
            }
        })?;
    if let Some(mut stdin) = child.stdin.take() {
        // A git that stops before it has read everything says why itself.
        let _ = stdin.write_all(input);
    }
    child
        .wait_with_output()
        .map_err(|e| format!("cannot run git: {e}"))
}

/// Let this command finish what it began. Ctrl+C goes to the whole process group in the terminal.
fn finishes(command: &mut Command) {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
}

fn reason(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

fn checked(repo: &Path, args: &[&OsStr]) -> Result<Vec<u8>, String> {
    success(run(repo, args)?)
}

/// What a command that succeeded printed, or why it failed.
fn success(output: Output) -> Result<Vec<u8>, String> {
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(failure(&output))
    }
}

/// Why a command that did not succeed says it failed.
fn failure(output: &Output) -> String {
    let message = reason(output);
    if message.is_empty() {
        format!("git exited with {}", output.status)
    } else {
        message
    }
}

fn text(repo: &Path, args: &[&OsStr]) -> Result<String, String> {
    String::from_utf8(checked(repo, args)?)
        .map(|text| text.trim().to_string())
        .map_err(|e| e.to_string())
}

/// The full id of the commit that `name` stands for in the repository of `folder`, if there is one.
pub(crate) fn commit_of(folder: &Path, name: &str) -> Result<Option<String>, String> {
    let name = format!("{name}^{{commit}}");
    let args = [
        "rev-parse",
        "--verify",
        "--quiet",
        "--end-of-options",
        &name,
    ];
    let output = run(folder, &args.map(OsStr::new))?;
    match output.status.code() {
        Some(1) => Ok(None),
        _ => Ok(Some(
            String::from_utf8_lossy(&success(output)?).trim().into(),
        )),
    }
}

fn path_output(bytes: &[u8]) -> Result<PathBuf, String> {
    // Remove Git's terminator, never whitespace belonging to the actual pathname.
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    #[cfg(windows)]
    let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    #[cfg(unix)]
    let path = {
        use std::os::unix::ffi::OsStringExt;
        PathBuf::from(OsString::from_vec(bytes.to_vec()))
    };
    #[cfg(not(unix))]
    let path = PathBuf::from(String::from_utf8(bytes.to_vec()).map_err(|e| e.to_string())?);
    canonical(&path)
}

/// Where Git keeps its own data of this folder: its index, HEAD and logs.
fn git_data(folder: &Path) -> Result<PathBuf, String> {
    let args = ["rev-parse", "--absolute-git-dir"].map(OsStr::new);
    path_output(&checked(folder, &args)?)
}

/// The path of a `git ls-files --stage` entry (`<mode> <id> <stage>`, a tab and the path) when its
/// mode is that of a commit in another repository.
fn submodule_path(entry: &[u8]) -> Option<&[u8]> {
    entry
        .strip_prefix(b"160000 ")
        .and_then(|rest| rest.splitn(2, |&b| b == b'\t').nth(1))
}

fn present(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn dirty(path: &Path) -> bool {
    checked(
        path,
        &[
            "status".as_ref(),
            "--porcelain".as_ref(),
            "--untracked-files=normal".as_ref(),
            "--ignore-submodules=all".as_ref(),
        ],
    )
    .map(|out| !out.is_empty())
    .unwrap_or(true)
}

impl GitWorktrees {
    pub fn new(run_dir: PathBuf, source_cwd: PathBuf, run_id: String) -> Self {
        let run = canonical(&run_dir);
        let source = canonical(&source_cwd);
        Self {
            initial_error: run.as_ref().err().or(source.as_ref().err()).cloned(),
            run_dir: run.unwrap_or(run_dir),
            source_cwd: source.unwrap_or(source_cwd),
            run_id,
            starts_from: None,
            finished: OnceLock::new(),
            state: Mutex::new(State::default()),
        }
    }

    /// New worktrees start from this commit, whatever `HEAD` is by then.
    pub fn starting_from(mut self, commit: Option<String>) -> Self {
        self.starts_from = commit;
        self
    }

    /// The commit that a new worktree starts from when it does not go on from the work of others.
    /// Nothing else decides that.
    pub(crate) fn base(&self, repo: &Path) -> Result<String, String> {
        let Some(commit) = &self.starts_from else {
            return text(repo, &["rev-parse".as_ref(), "HEAD".as_ref()]);
        };
        match commit_of(repo, commit)? {
            Some(there) if there == *commit => Ok(there),
            _ => Err(format!(
                "this run works on commit {commit}, and {} does not have it any more, so no agent can start from it. Git removes a commit after a while when it was amended or rebased away. Fetch it from another clone and resume, or start a new run to work on the commit that is there now",
                repo.display()
            )),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn repo(&self, state: &mut State) -> Result<PathBuf, String> {
        if let Some(error) = &self.initial_error {
            return Err(error.clone());
        }
        if let Some(repo) = &state.repo_root {
            return Ok(repo.clone());
        }
        let output = run(
            &self.source_cwd,
            &["rev-parse".as_ref(), "--show-toplevel".as_ref()],
        )?;
        if !output.status.success() {
            let message = reason(&output);
            return Err(format!(
                "worktree isolation needs a git repository: '{}' is not inside one{}",
                self.source_cwd.display(),
                if message.is_empty() {
                    String::new()
                } else {
                    format!(": {message}")
                }
            ));
        }
        let repo = path_output(&output.stdout)?;
        state.repo_root = Some(repo.clone());
        Ok(repo)
    }

    /// The branch the worktree of `call` gets.
    pub(crate) fn branch(&self, call: &str) -> String {
        format!("talaria/wf/{}/{call}", self.run_id)
    }
    fn directory(&self) -> PathBuf {
        self.run_dir.join("worktrees")
    }
    fn path(&self, call: &str) -> Result<PathBuf, String> {
        canonical(&self.directory().join(call))
    }
    fn sidecar(&self, call: &str) -> PathBuf {
        self.directory().join(format!("{call}.json"))
    }

    fn valid_sidecar(&self, side: &Sidecar, file: &Path, repo: &Path) -> bool {
        valid_digest(&side.call_digest)
            && side.valid_commits()
            && side.branch == self.branch(&side.call())
            && file == self.sidecar(&side.call())
            && side.repo_root.is_absolute()
            && canonical(&side.repo_root).as_deref() == Ok(repo)
    }

    fn owned(&self, repo: &Path) -> Vec<(PathBuf, Sidecar)> {
        let Ok(entries) = fs::read_dir(self.directory()) else {
            return Vec::new();
        };
        let mut rows: Vec<_> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension() != Some(OsStr::new("json")) {
                    return None;
                }
                let side = Sidecar::read(&path).ok()?;
                self.valid_sidecar(&side, &path, repo)
                    .then_some((path, side))
            })
            .collect();
        rows.sort_by_key(|(_, side)| side.call());
        rows
    }

    fn common(repo: &Path) -> Result<PathBuf, String> {
        let path = checked(
            repo,
            &[
                "rev-parse".as_ref(),
                "--path-format=absolute".as_ref(),
                "--git-common-dir".as_ref(),
            ],
        )?;
        path_output(&path)
    }

    /// Why `folder` cannot be used as the worktree with `branch`, and the command that helps.
    fn not_ours(folder: &Path, repo: &Path, branch: &str) -> String {
        let name = folder.to_string_lossy();
        if !Self::is_repo_worktree(folder, repo) {
            return format!(
                "{name} is the place of a worktree of {}, and what is there is not one. Nothing was changed. This moves it out of the way, and then the run can be resumed: mv {} {}",
                repo.display(),
                quoted(&name),
                quoted(&format!("{name}.moved"))
            );
        }
        let ask = |args: &[&str]| text(folder, &args.iter().map(OsStr::new).collect::<Vec<_>>());
        let ours = format!("refs/heads/{branch}");
        let holds = |tip: &str, one: &str| ask(&["merge-base", "--is-ancestor", one, tip]).is_ok();
        let (on, stay) = match ask(&["branch", "--show-current"]) {
            Ok(other) if !other.is_empty() => {
                let on = format!("branch {other}");
                (on.clone(), format!("stay on {on}"))
            }
            _ => {
                let commit = ask(&["rev-parse", "--short=12", "HEAD"]).unwrap_or_default();
                (
                    format!("no branch, at commit {commit}"),
                    format!("first need a branch of their own (git branch <name> {commit})"),
                )
            }
        };
        let (help, switch) = if holds("HEAD", &ours)
            || Self::branch_exists(repo, branch) == Ok(false)
        {
            (
                "This sets the run's branch to what is there".into(),
                "switch -C",
            )
        } else if holds(&ours, "HEAD") {
            ("This goes back to the run's branch".into(), "switch")
        } else {
            let help =
                format!("Commits there that the run's branch lacks {stay}. This goes back to it");
            (help, "switch")
        };
        format!(
            "{name} is on {on}, and this run expects branch {branch} there. Nothing was changed. {help}, and then the run can be resumed: git -C {} {switch} {branch}",
            quoted(&name)
        )
    }

    fn owns_folder(&self, folder: &Path, repo: &Path, branch: &str) -> bool {
        Self::is_repo_worktree(folder, repo)
            && text(folder, &["branch".as_ref(), "--show-current".as_ref()]).as_deref()
                == Ok(branch)
    }

    fn branch_exists(repo: &Path, branch: &str) -> Result<bool, String> {
        let reference = format!("refs/heads/{branch}");
        let output = run(
            repo,
            &[
                "show-ref".as_ref(),
                "--verify".as_ref(),
                "--quiet".as_ref(),
                reference.as_ref(),
            ],
        )?;
        match output.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(reason(&output)),
        }
    }

    /// Whether Git's worktree inventory has an entry for `folder` (which may no longer exist).
    fn registered(repo: &Path, folder: &Path) -> Result<bool, String> {
        let output = run(
            repo,
            &[
                "worktree".as_ref(),
                "list".as_ref(),
                "--porcelain".as_ref(),
                "-z".as_ref(),
            ],
        )?;
        let paths: Vec<Vec<u8>> = if output.status.success() {
            output
                .stdout
                .split(|&b| b == 0)
                .filter_map(|entry| entry.strip_prefix(b"worktree "))
                .map(<[u8]>::to_vec)
                .collect()
        } else {
            // Use older line porcelain when NUL output is unavailable.
            let lines = checked(
                repo,
                &["worktree".as_ref(), "list".as_ref(), "--porcelain".as_ref()],
            )?;
            legacy_paths(&lines, folder)?
        };
        Ok(paths.iter().any(|bytes| {
            #[cfg(unix)]
            let path = {
                use std::os::unix::ffi::OsStringExt;
                PathBuf::from(OsString::from_vec(bytes.to_vec()))
            };
            #[cfg(not(unix))]
            let path = PathBuf::from(String::from_utf8_lossy(bytes).as_ref());
            canonical(&path).as_deref() == Ok(folder)
        }))
    }

    fn prune_if_registered(repo: &Path, folder: &Path) -> Result<(), String> {
        if Self::registered(repo, folder)? {
            checked(repo, &["worktree".as_ref(), "prune".as_ref()])?;
        }
        Ok(())
    }

    /// Resolve only stable call identity; labels, prompts and launch options never name a tree.
    pub fn for_call(&self, digest: &str, occurrence: u32) -> Result<PathBuf, String> {
        self.for_call_from(digest, occurrence, None)
    }

    /// What the record of this call says of its start, or `None` when it has no record.
    pub(crate) fn start_of(&self, digest: &str, occurrence: u32) -> Option<Option<Start>> {
        let file = self.sidecar(&format!("{digest}-{occurrence}"));
        let side = present(&file).then(|| Sidecar::read(&file));
        side.map(|side| side.ok()?.start)
    }

    /// Remove the record of a folder that Git had not finished when its commit is gone. Until then
    /// nothing held the commit, and no agent has worked in the folder.
    pub(crate) fn forget_a_lost_start(&self, digest: &str, occurrence: u32) -> Result<(), String> {
        let call = format!("{digest}-{occurrence}");
        let file = self.sidecar(&call);
        let side = Sidecar::read(&file).ok().filter(|side| side.making);
        let Some(side) = side else {
            return Ok(());
        };
        let repo = self.repo(&mut self.lock())?;
        if no_commit(&repo, &[&side.base_commit])?.is_none() {
            return Ok(());
        }
        // Git can have made the branch as well. While it leads nowhere, Git cannot tell what
        // others left.
        let branch = format!("refs/heads/{}", self.branch(&call));
        let delete = ["update-ref", "-d", &branch, &side.base_commit];
        let _ = run(&repo, &delete.map(OsStr::new));
        fs::remove_file(&file).map_err(|e| format!("cannot remove {}: {e}", file.display()))
    }

    /// The folder of the run, as Git names it.
    pub(crate) fn run_dir(&self) -> &Path {
        &self.run_dir
    }

    /// [`Self::for_call`], with the commit a new worktree starts from.
    pub(crate) fn for_call_from(
        &self,
        digest: &str,
        occurrence: u32,
        from: Option<(String, Start)>,
    ) -> Result<PathBuf, String> {
        if !valid_digest(digest) {
            return Err(
                "invalid call identity: digest must be 64 lower-case hexadecimal characters".into(),
            );
        }
        let mut state = self.lock();
        let repo = self.repo(&mut state)?;
        let call = format!("{digest}-{occurrence}");
        let folder = self.path(&call)?;
        let file = self.sidecar(&call);
        let branch = self.branch(&call);
        if folder == self.source_cwd {
            return Err(format!(
                "{} is the folder this run works in, and also the place of a worktree. Nothing was changed.",
                folder.display()
            ));
        }
        let existing = if present(&file) {
            let cannot = |why: String| {
                let (folder, file) = (folder.display(), file.display());
                format!(
                    "cannot use the worktree {folder}: its record {file} {why}. Nothing was changed."
                )
            };
            let side = Sidecar::read(&file).map_err(|e| cannot(format!("cannot be read ({e})")))?;
            if !self.valid_sidecar(&side, &file, &repo) {
                return Err(cannot(format!(
                    "is of repository {} and branch {}, and not of {} and {branch}",
                    side.repo_root.display(),
                    side.branch,
                    repo.display()
                )));
            }
            Some(side)
        } else {
            None
        };
        let recover = |side: &Sidecar| {
            side.publish(&file).map_err(|reason| {
                format!(
                    "worktree provenance cannot be recovered for {}: {reason}",
                    folder.display()
                )
            })
        };
        // Talaria ended while Git made this folder. No agent has worked in it.
        let unfinished = existing.as_ref().is_some_and(|side| side.making);
        if present(&folder) {
            if !self.owns_folder(&folder, &repo, &branch) {
                return Err(Self::not_ours(&folder, &repo, &branch));
            }
            match existing {
                Some(side) if unfinished => {
                    // Git locks a folder until it is whole. Without a lock this fails.
                    let _ = run(
                        &repo,
                        &["worktree".as_ref(), "unlock".as_ref(), folder.as_os_str()],
                    );
                    checked(
                        &folder,
                        &[
                            "reset".as_ref(),
                            "--hard".as_ref(),
                            "--quiet".as_ref(),
                            side.base_commit.as_ref(),
                        ],
                    )
                    .map_err(|error| {
                        format!("cannot finish worktree {}: {error}", folder.display())
                    })?;
                    recover(&Sidecar {
                        making: false,
                        ..side
                    })?;
                }
                Some(_) => {}
                None => recover(&Sidecar {
                    call_digest: digest.into(),
                    occurrence,
                    branch,
                    base_commit: text(&folder, &["rev-parse".as_ref(), "HEAD".as_ref()])?,
                    repo_root: repo.clone(),
                    base_dirty: dirty(&repo),
                    making: false,
                    start: from.map(|(_, start)| start),
                })?,
            }
        } else {
            let branch_exists = Self::branch_exists(&repo, &branch)?;
            if existing.is_some() && !branch_exists && !unfinished {
                return Err(format!(
                    "worktree for call {call} was lost: folder and branch are both missing (sidecar at {})",
                    file.display()
                ));
            }
            fs::create_dir_all(self.directory()).map_err(|e| e.to_string())?;
            let mut side = if let Some(side) = existing {
                side
            } else {
                let base = || match branch_exists {
                    true => text(&repo, &["rev-parse".as_ref(), branch.as_ref()]),
                    false => self.base(&repo),
                };
                let (base_commit, start) = match from {
                    // Commits on it are not Talaria's, and the branch stays where it is.
                    Some((commit, _)) if branch_exists && base()? != commit => {
                        return Err(format!(
                            "branch {branch} exists already, and not at {commit}"
                        ));
                    }
                    Some((commit, start)) => (commit, Some(start)),
                    None => (base()?, None),
                };
                Sidecar {
                    call_digest: digest.into(),
                    occurrence,
                    branch: branch.clone(),
                    base_commit,
                    repo_root: repo.clone(),
                    base_dirty: dirty(&repo),
                    making: !branch_exists || start.is_some(),
                    start,
                }
            };
            if side.making {
                side.publish(&file)?;
            }
            let result = if branch_exists {
                Self::prune_if_registered(&repo, &folder)?;
                let mut args: Vec<&OsStr> = vec!["worktree".as_ref(), "add".as_ref()];
                if unfinished {
                    // Git keeps its lock on the place of a folder that it did not finish.
                    args.extend::<[&OsStr; 2]>(["--force".as_ref(), "--force".as_ref()]);
                }
                args.extend::<[&OsStr; 2]>([folder.as_os_str(), branch.as_ref()]);
                checked(&repo, &args)
            } else {
                checked(
                    &repo,
                    &[
                        "worktree".as_ref(),
                        "add".as_ref(),
                        "-b".as_ref(),
                        branch.as_ref(),
                        folder.as_os_str(),
                        side.base_commit.as_ref(),
                    ],
                )
            };
            if let Err(error) = result {
                // Git can have made the branch all the same. With the record of a start the next
                // try goes on with it.
                if !branch_exists && !present(&folder) && side.start.is_none() {
                    fs::remove_file(&file).map_err(|e| {
                        format!("cannot remove provisional provenance: {e}; git: {error}")
                    })?;
                }
                return Err(format!(
                    "cannot create worktree {}: {error}",
                    folder.display()
                ));
            }
            side.making = false;
            recover(&side)?;
        }
        let folder = canonical(&folder)?;
        if !folder.is_absolute() || !folder.is_dir() || folder == self.source_cwd {
            return Err(
                "worktree isolation did not produce an independent absolute directory".into(),
            );
        }
        Ok(folder)
    }

    pub fn list(&self) -> Vec<WorktreeInfo> {
        let mut state = self.lock();
        let Ok(repo) = self.repo(&mut state) else {
            return Vec::new();
        };
        self.owned(&repo)
            .into_iter()
            .filter_map(|(_, side)| {
                let path = self.path(&side.call()).ok()?;
                Some(WorktreeInfo {
                    call: side.call(),
                    dirty: present(&path) && dirty(&path),
                    path,
                    branch: side.branch,
                    base_commit: side.base_commit,
                })
            })
            .collect()
    }

    fn find_owned(&self, repo: &Path, input: &Path) -> Result<(PathBuf, Sidecar, PathBuf), String> {
        let path = canonical(input)?;
        self.owned(repo)
            .into_iter()
            .find_map(|(file, side)| {
                (self.path(&side.call()).as_deref() == Ok(path.as_path())).then_some((
                    file,
                    side,
                    path.clone(),
                ))
            })
            .ok_or_else(|| format!("not a workflow worktree: {}", path.display()))
    }

    pub fn remove(&self, path: &Path, force: bool) -> Result<(), String> {
        let mut state = self.lock();
        let repo = self.repo(&mut state)?;
        let (file, side, path) = self.find_owned(&repo, path)?;
        if present(&path) {
            if !force && dirty(&path) {
                return Err(format!(
                    "worktree has uncommitted changes: {} (pass force to remove anyway)",
                    path.display()
                ));
            }
            let mut args = vec![OsStr::new("worktree"), OsStr::new("remove")];
            if force {
                args.push(OsStr::new("--force"));
            }
            args.push(path.as_os_str());
            checked(&repo, &args)?;
        } else {
            Self::prune_if_registered(&repo, &path)?;
        }
        if force && Self::branch_exists(&repo, &side.branch)? {
            checked(
                &repo,
                &["branch".as_ref(), "-D".as_ref(), side.branch.as_ref()],
            )?;
        }
        fs::remove_file(file).map_err(|e| e.to_string())
    }

    /// Collect tracked changes and non-ignored new files as a binary-capable Git patch.
    pub fn diff(&self, path: &Path) -> Result<Vec<u8>, String> {
        let mut state = self.lock();
        let repo = self.repo(&mut state)?;
        let (_, side, path) = self.find_owned(&repo, path)?;
        if !self.owns_folder(&path, &repo, &side.branch) {
            return Err(Self::not_ours(&path, &repo, &side.branch));
        }
        let mut patch = checked(
            &path,
            &[
                "diff".as_ref(),
                "--no-ext-diff".as_ref(),
                "--no-textconv".as_ref(),
                "--binary".as_ref(),
                side.base_commit.as_ref(),
                "--".as_ref(),
            ],
        )?;
        let untracked = checked(
            &path,
            &[
                "ls-files".as_ref(),
                "--others".as_ref(),
                "--exclude-standard".as_ref(),
                "-z".as_ref(),
            ],
        )?;
        for name in untracked.split(|&b| b == 0).filter(|name| !name.is_empty()) {
            #[cfg(unix)]
            let name = {
                use std::os::unix::ffi::OsStringExt;
                OsString::from_vec(name.to_vec())
            };
            #[cfg(not(unix))]
            let name = OsString::from(String::from_utf8_lossy(name).as_ref());
            let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
            let output = run(
                &path,
                &[
                    "diff".as_ref(),
                    "--no-ext-diff".as_ref(),
                    "--no-textconv".as_ref(),
                    "--no-index".as_ref(),
                    "--binary".as_ref(),
                    "--".as_ref(),
                    null.as_ref(),
                    name.as_os_str(),
                ],
            )?;
            if !matches!(output.status.code(), Some(0 | 1)) {
                return Err(reason(&output));
            }
            patch.extend(output.stdout);
        }
        Ok(patch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variable_that_points_git_elsewhere_is_not_passed_on() {
        let index = [("GIT_INDEX_FILE", OsStr::new("own"))];
        let command = base_command(Path::new("folder"), &[], &index);
        let set: Vec<_> = command.get_envs().collect();
        for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_OBJECT_DIRECTORY"] {
            assert!(set.contains(&(OsStr::new(name), None)), "{name}: {set:?}");
        }
        // What the caller itself asks for stays.
        let own = (OsStr::new("GIT_INDEX_FILE"), Some(OsStr::new("own")));
        assert!(set.contains(&own), "{set:?}");
    }

    // Other systems refuse a name that is not UTF-8 on a command line.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_is_switched_off_whatever_its_name_is() {
        use std::os::unix::ffi::OsStrExt;
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path();
        checked(repo, &["init".as_ref(), "-q".as_ref()]).unwrap();
        let marker = repo.join("ran");
        for (key, value) in [
            (
                &b"filter.caf\xe9.clean"[..],
                format!("touch '{}'; cat", marker.display()),
            ),
            // Git runs these since 2.54, whatever `core.hooksPath` says.
            (b"hook.caf\xe9.command", "touch ran".to_owned()),
            (b"hook.caf\xe9.event", "post-index-change".to_owned()),
        ] {
            let args = [
                OsStr::new("config"),
                OsStr::from_bytes(key),
                OsStr::new(&value),
            ];
            checked(repo, &args).unwrap();
        }
        fs::write(repo.join(".gitattributes"), b"* filter=caf\xe9\n").unwrap();
        checked(repo, &["add".as_ref(), ".".as_ref()]).unwrap();
        assert!(!marker.exists(), "the filter ran");
        let overrides = program_overrides(repo, &[]).unwrap();
        let at = overrides
            .iter()
            .position(|(_, value)| value.as_bytes() == b"hook.caf\xe9.enabled")
            .expect("the hook is not switched off");
        assert_eq!(overrides[at + 1].1, "false");
    }

    #[test]
    fn a_command_that_only_reads_history_is_the_only_git_process() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        checked(&repo, &["init", "-q"].map(OsStr::new)).unwrap();
        let started = |args: &[&str]| {
            let trace = temp.path().join("trace");
            let _ = fs::remove_file(&trace);
            let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
            run_with(&repo, &args, &[("GIT_TRACE", trace.as_os_str())]).unwrap();
            let told = fs::read_to_string(&trace).unwrap();
            told.matches("built-in: git ").count()
        };
        for args in [
            &["rev-parse", "--show-toplevel"][..],
            &["rev-list", "--all"],
            &["merge-base", "--is-ancestor", "HEAD", "HEAD"],
            &["show-ref"],
            &["for-each-ref"],
            &["branch", "--show-current"],
            &["worktree", "list", "--porcelain"],
        ] {
            assert_eq!(started(args), 1, "{args:?}");
        }
        // These can run a filter or a hook, so the settings that name one are read first.
        for args in [
            &["status", "--porcelain"][..],
            &["diff", "--name-only"],
            &["ls-files", "--modified"],
            &["add", "."],
            &["branch", "--show-current", "--list"],
            &["branch", "-d", "gone"],
            &["worktree", "remove", "gone"],
            &["symbolic-ref", "HEAD", "refs/heads/other"],
            &["-c", "a.b=c", "rev-parse", "--show-toplevel"],
        ] {
            assert!(started(args) > 1, "{args:?}");
        }
    }

    // An agent can say that objects are missing here on purpose, and name what fetches them.
    #[cfg(unix)]
    #[test]
    fn a_command_that_only_reads_history_starts_no_program_to_fetch() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        checked(&repo, &["init", "-q"].map(OsStr::new)).unwrap();
        let marker = temp.path().join("ran");
        let program = format!("ext::sh -c touch% {}", marker.display());
        for (key, value) in [
            ("core.repositoryFormatVersion", "1"),
            ("extensions.partialClone", "origin"),
            ("remote.origin.promisor", "true"),
            ("remote.origin.url", program.as_str()),
            ("protocol.ext.allow", "always"),
        ] {
            checked(&repo, &["config", key, value].map(OsStr::new)).unwrap();
        }
        let missing = format!("{}^{{commit}}", "1".repeat(40));
        let ask = ["rev-parse", "--verify", missing.as_str()].map(OsStr::new);
        // Git alone does start it. Without this the test would show nothing.
        let _ = base_command(&repo, &ask, &[]).output().unwrap();
        assert!(marker.exists(), "git did not fetch");
        fs::remove_file(&marker).unwrap();
        assert!(!run(&repo, &ask).unwrap().status.success());
        let mut command = safe_command(&repo, &ask).unwrap();
        assert!(!command.output().unwrap().status.success());
        assert!(!marker.exists(), "a program of the repository ran");
    }

    #[cfg(unix)]
    #[test]
    fn shared_git_commands_run_no_repository_filter_or_hook() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        checked(
            &repo,
            &[
                "init".as_ref(),
                "-q".as_ref(),
                "-b".as_ref(),
                "main".as_ref(),
            ],
        )
        .unwrap();
        fs::write(repo.join(".gitattributes"), "tracked.txt filter=agent\n").unwrap();
        fs::write(repo.join("tracked.txt"), "tracked\n").unwrap();
        checked(&repo, &["add".as_ref(), ".".as_ref()]).unwrap();
        checked(
            &repo,
            &[
                "-c".as_ref(),
                "user.name=Test".as_ref(),
                "-c".as_ref(),
                "user.email=test@example.invalid".as_ref(),
                "commit".as_ref(),
                "-m".as_ref(),
                "base".as_ref(),
            ],
        )
        .unwrap();

        let filter_marker = temp.path().join("filter-ran");
        let filter = temp.path().join("filter.sh");
        fs::write(
            &filter,
            format!("#!/bin/sh\ntouch '{}'\ncat\n", filter_marker.display()),
        )
        .unwrap();
        fs::set_permissions(&filter, fs::Permissions::from_mode(0o755)).unwrap();
        checked(
            &repo,
            &[
                "config".as_ref(),
                "filter.agent.clean".as_ref(),
                filter.as_os_str(),
            ],
        )
        .unwrap();
        checked(
            &repo,
            &[
                "config".as_ref(),
                "filter.agent.smudge".as_ref(),
                filter.as_os_str(),
            ],
        )
        .unwrap();

        let hook_marker = temp.path().join("hook-ran");
        let hooks = temp.path().join("hooks");
        fs::create_dir(&hooks).unwrap();
        let hook = hooks.join("reference-transaction");
        fs::write(
            &hook,
            format!("#!/bin/sh\ntouch '{}'\n", hook_marker.display()),
        )
        .unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        checked(
            &repo,
            &[
                "config".as_ref(),
                "core.hooksPath".as_ref(),
                hooks.as_os_str(),
            ],
        )
        .unwrap();

        checked(
            &repo,
            &[
                "status".as_ref(),
                "--porcelain".as_ref(),
                "--untracked-files=normal".as_ref(),
            ],
        )
        .unwrap();
        let tree = temp.path().join("tree");
        checked(
            &repo,
            &[
                "worktree".as_ref(),
                "add".as_ref(),
                "-b".as_ref(),
                "fixture".as_ref(),
                tree.as_os_str(),
                "HEAD".as_ref(),
            ],
        )
        .unwrap();

        assert!(!filter_marker.exists(), "a repository filter ran");
        assert!(!hook_marker.exists(), "a repository hook ran");
    }

    #[cfg(unix)]
    #[test]
    fn line_porcelain_matches_real_git_and_refuses_ambiguous_paths() {
        use std::os::unix::ffi::OsStrExt;
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        checked(&repo, &["init".as_ref(), "-b".as_ref(), "main".as_ref()]).unwrap();
        checked(
            &repo,
            &[
                "-c".as_ref(),
                "user.name=Test".as_ref(),
                "-c".as_ref(),
                "user.email=test@example.invalid".as_ref(),
                "commit".as_ref(),
                "--allow-empty".as_ref(),
                "-m".as_ref(),
                "base".as_ref(),
            ],
        )
        .unwrap();
        let folder = temp.path().join("tree \"é\\");
        checked(
            &repo,
            &[
                "worktree".as_ref(),
                "add".as_ref(),
                "-b".as_ref(),
                "fixture".as_ref(),
                folder.as_os_str(),
            ],
        )
        .unwrap();
        let output = checked(
            &repo,
            &[
                "-c".as_ref(),
                "core.quotePath=true".as_ref(),
                "worktree".as_ref(),
                "list".as_ref(),
                "--porcelain".as_ref(),
            ],
        )
        .unwrap();
        let canonical = folder.canonicalize().unwrap();
        assert!(
            legacy_paths(&output, &canonical)
                .unwrap()
                .iter()
                .any(|path| path == canonical.as_os_str().as_bytes())
        );
        let ambiguous = temp.path().join("tree\nwith a newline");
        assert!(legacy_paths(&output, &ambiguous).is_err());
    }

    #[test]
    fn creation_recovers_after_the_mutex_is_actually_poisoned() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        checked(&repo, &["init".as_ref(), "-b".as_ref(), "main".as_ref()]).unwrap();
        checked(
            &repo,
            &[
                "-c".as_ref(),
                "user.name=Test".as_ref(),
                "-c".as_ref(),
                "user.email=test@example.invalid".as_ref(),
                "commit".as_ref(),
                "--allow-empty".as_ref(),
                "-m".as_ref(),
                "base".as_ref(),
            ],
        )
        .unwrap();
        let provider = GitWorktrees::new(temp.path().join("run"), repo, "run1".into());
        let panic = std::panic::catch_unwind(|| {
            let _guard = provider.lock();
            panic!("simulate setup panic");
        });
        assert!(panic.is_err());
        assert!(provider.state.is_poisoned());
        assert!(provider.for_call(&"a".repeat(64), 0).unwrap().is_dir());
        assert_eq!(provider.list().len(), 1);
    }
}
