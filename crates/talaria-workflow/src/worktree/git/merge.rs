//! The folder a join works in: a worktree of its own, where branches are merged one by one.
//!
//! Every command that changes something here holds the join's lock as its standard input. A command
//! that goes on after Talaria was killed keeps the lock, so nobody else starts in the same folder.

use super::{
    both::Both,
    join::{look, told},
    manage::{APPLY_ENV, complaint, os_path, repository_merge_programs},
    save::identity,
    *,
};
use crate::untrusted_file::{InTheWay, in_the_way, open_read_only, remove_below};
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::Read,
    process::Stdio,
};

/// Why the join's folder is not changed.
#[derive(Debug)]
pub(crate) enum Unchanged {
    /// Something that is not the join's stands there.
    InTheWay(InTheWay),
    Failed(String),
}
impl From<String> for Unchanged {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

/// What merging one commit did.
pub(crate) enum Merge {
    /// The commit the folder is at now. It is the one from before when that held the work already.
    At {
        commit: String,
        /// The files where both sides added text at the same place, and which have both now.
        both: Vec<Conflict>,
    },
    /// The files Git could not merge. The folder is back where it was.
    Conflict(Vec<Conflict>),
    /// The two have no commit in common.
    Unrelated,
}

/// A file that the two sides of a merge changed at the same place.
pub(crate) struct Conflict {
    /// A name it has on one of the sides.
    pub file: Vec<u8>,
    /// That name and the others the file has or had, before a side moved it.
    pub names: Vec<Vec<u8>>,
}

pub(crate) struct JoinFolder {
    repo: PathBuf,
    pub(super) folder: PathBuf,
    lock: File,
    /// Who the merge commits name, and when. The time is part of the join's record, so that a
    /// merge done again gives the same commit.
    signed: Vec<(&'static str, OsString)>,
    strategy: &'static str,
}

impl JoinFolder {
    /// The join folder at `folder`, which is its real path and does not need to exist yet.
    pub fn new(repo: &Path, folder: &Path, lock: &File, seconds: u64) -> Result<Self, String> {
        let date = OsString::from(format!("@{seconds} +0000"));
        let mut signed: Vec<(&str, OsString)> = identity(repo)
            .iter()
            .map(|(name, value)| (*name, OsString::from(value)))
            .collect();
        signed.push(("GIT_AUTHOR_DATE", date.clone()));
        signed.push(("GIT_COMMITTER_DATE", date));
        Ok(Self {
            repo: repo.to_owned(),
            folder: folder.to_owned(),
            lock: lock.try_clone().map_err(|e| e.to_string())?,
            signed,
            strategy: strategy(&told(repo, &["version"])?),
        })
    }

    /// Run a command that changes something, with nothing in the repository's configuration
    /// starting a program or changing other files than those the commits name.
    fn change(&self, at: &Path, args: &[&OsStr]) -> Result<Output, String> {
        changing(at, args, &self.lock, &self.signed)
    }

    /// The folder can have been changed for a link since the last look.
    pub(super) fn look(&self) -> Result<(), Unchanged> {
        let found = in_the_way(&self.folder, true);
        let found = found.map_err(|e| format!("cannot look at {}: {e}", self.folder.display()))?;
        found.map_or(Ok(()), |found| Err(Unchanged::InTheWay(found)))
    }

    /// [`Self::change`] in the folder.
    pub(super) fn change_here(&self, args: &[&OsStr]) -> Result<Output, Unchanged> {
        self.look()?;
        Ok(self.change(&self.folder, args)?)
    }

    /// Refuse unless the folder is empty or the worktree Git made for it, as in
    /// [`GitWorktrees::agent_folder`].
    fn own(&self) -> Result<(), Unchanged> {
        self.look()?;
        let empty = match fs::read_dir(&self.folder) {
            Ok(mut entries) => entries.next().is_none(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
            Err(e) => return Err(format!("cannot read {}: {e}", self.folder.display()).into()),
        };
        if empty
            || (GitWorktrees::is_repo_worktree(&self.folder, &self.repo)
                && GitWorktrees::has_own_data(&self.folder))
            || self.only_begun()
        {
            return Ok(());
        }
        Err(Unchanged::InTheWay(InTheWay {
            path: self.folder.clone(),
            what: "not the folder this join made, or its .git was changed".into(),
        }))
    }

    /// Whether the folder holds nothing but the file that names this repository. Git writes that
    /// before the rest, so a kill can leave it alone. It is nobody's work.
    fn only_begun(&self) -> bool {
        let names = fs::read_dir(&self.folder).map(|entries| {
            let names = entries.map(|entry| entry.map(|entry| entry.file_name()).ok());
            names.collect::<Vec<_>>()
        });
        if !names.is_ok_and(|names| names == [Some(".git".into())]) {
            return false;
        }
        let mut text = Vec::new();
        let read = open_read_only(&self.folder.join(".git"))
            .and_then(|file| file.take(1 << 16).read_to_end(&mut text));
        // Git can also write it as a path from here.
        let data = text.strip_prefix(b"gitdir: ").map(|data| {
            let data = data.strip_suffix(b"\n").unwrap_or(data);
            self.folder.join(os_path(data))
        });
        let kept = data.and_then(|data| canonical(data.parent()?).ok());
        let common = GitWorktrees::common(&self.repo);
        read.is_ok() && kept.is_some() && kept == common.ok().map(|at| at.join("worktrees"))
    }

    /// Make the folder new, with `commit` checked out on no branch.
    pub fn make(&self, commit: &str) -> Result<(), Unchanged> {
        self.remove()?;
        let args = ["worktree", "add", "--detach"].map(OsStr::new);
        let place = [self.folder.as_os_str(), commit.as_ref()];
        self.change(&self.repo, &[&args[..], &place].concat())
            .and_then(done)
            .map_err(|e| format!("cannot make the join's folder: {e}").into())
    }

    /// Remove the folder and what Git keeps for it, in whatever state a kill left them. Nothing
    /// is removed when something else is there.
    pub fn remove(&self) -> Result<(), Unchanged> {
        self.own()?;
        let known = || GitWorktrees::registered(&self.repo, &self.folder);
        // Git locks a worktree while it makes it. One `--force` more takes that as well.
        let args = ["worktree", "remove", "--force", "--force"].map(OsStr::new);
        let remove = || {
            self.change(
                &self.repo,
                &[&args[..], &[self.folder.as_os_str()]].concat(),
            )
        };
        if known()? {
            // Git refuses a folder that is only half made. What is left is judged below.
            remove()?;
        }
        self.look()?;
        if present(&self.folder) {
            fs::remove_dir_all(&self.folder)
                .map_err(|e| format!("cannot remove {}: {e}", self.folder.display()))?;
        }
        if known()? {
            remove().and_then(done)?;
        }
        Ok(())
    }

    /// Merge `tip` into the folder, which is at `from`, with a merge commit. Where both only added
    /// text at the same place of a file, it has both if they `may_stay` there.
    pub fn merge(
        &self,
        from: &str,
        tip: &str,
        message: &str,
        may_stay: Both,
    ) -> Result<Merge, Unchanged> {
        let at = self.folder.as_path();
        // Looked at before each merge: agents can still be at work in the repository.
        let programs = repository_merge_programs(at)?;
        if !programs.is_empty() {
            return Err(merge_program_note(&programs).into());
        }
        let base = look(at, &["merge-base", from, tip])?;
        match base.status.code() {
            Some(0) => {}
            Some(1) => return Ok(Merge::Unrelated),
            _ => return Err(format!("git cannot compare {from} with {tip}").into()),
        }
        let args = [
            "merge",
            "--no-ff",
            "--no-edit",
            "--no-stat",
            "--no-log",
            "--no-autostash",
            "--no-verify-signatures",
            // Named here because `pull.twohead` can name another strategy, or a program.
            "-s",
            self.strategy,
            "-m",
            message,
            tip,
        ];
        let args = args.map(OsStr::new);
        let mut merged = self.change_here(&args)?;
        let mut files = self.unmerged(&merged)?;
        let mut again = false;
        if !merged.status.success() && files.is_empty() {
            // Git refused, or it broke off with the folder half changed.
            let said = |output: &Output| complaint(output).trim_end_matches(':').to_owned();
            let mut why = format!("git cannot merge {tip}: {}", said(&merged));
            again = match self.without_changed(from) {
                Err(Unchanged::Failed(_)) => false,
                again => again?,
            };
            if again {
                merged = self.change_here(&args)?;
                files = self.unmerged(&merged)?;
            }
            if !merged.status.success() && files.is_empty() {
                // A full disk, for example. The piece is not to blame.
                let now = said(&merged);
                if !why.ends_with(&now) {
                    why += &format!("; and without the files Git calls changed: {now}");
                }
                return Err(why.into());
            }
        }
        if merged.status.success() {
            let head = told(at, &["rev-list", "--parents", "-n", "1", "HEAD"])?;
            let head: Vec<&str> = head.trim().split(' ').collect();
            let right = match head[..] {
                [commit, first, second] if commit != from => first == from && second == tip,
                [commit, ..] => commit == from && rev_list(at, &[tip], &[from])?.is_empty(),
                [] => false,
            };
            if !right {
                return Err(format!("git merged {tip} and is not at a merge of it now").into());
            }
            if again {
                self.back_to(head[0])?;
            }
            let commit = head[0].to_owned();
            return Ok(Merge::At {
                commit,
                both: Vec::new(),
            });
        }
        let base = String::from_utf8_lossy(&base.stdout).trim().to_owned();
        let conflicts = |files| self.conflicts(&base, [from, tip], files);
        match self.with_both(from, tip, message, may_stay)? {
            Ok(commit) => {
                let both = conflicts(files)?;
                Ok(Merge::At { commit, both })
            }
            Err(files) => {
                self.back_to(from)?;
                Ok(Merge::Conflict(conflicts(files)?))
            }
        }
    }

    /// The files Git could not merge, when the merge that gave `output` stopped.
    fn unmerged(&self, output: &Output) -> Result<Vec<Vec<u8>>, String> {
        if output.status.success() {
            return Ok(Vec::new());
        }
        let entries = success(look(&self.folder, &["ls-files", "-z", "--unmerged"])?)?;
        let mut files: Vec<Vec<u8>> = entries
            .split(|&b| b == 0)
            .filter_map(|entry| entry.splitn(2, |&b| b == b'\t').nth(1))
            .map(<[u8]>::to_vec)
            .collect();
        files.dedup();
        Ok(files)
    }

    /// The conflicts in `files`, which Git found in merging the two `sides` of `base`. Git makes
    /// names of its own up, such as `x~HEAD` when the other side has a folder `x`, and lists a
    /// file that both sides moved also under the name it had.
    fn conflicts(
        &self,
        base: &str,
        sides: [&str; 2],
        files: Vec<Vec<u8>>,
    ) -> Result<Vec<Conflict>, String> {
        let before = |name: &[u8]| {
            let end = name.iter().rposition(|&b| b == b'~');
            end.map(|end| name[..end].to_vec())
        };
        let mut names = files.clone();
        names.extend(files.iter().filter_map(|name| before(name)));
        let mut there = HashSet::new();
        // Each name with the others that a side has moved the file from or to.
        let mut came: BTreeMap<Vec<u8>, Vec<Vec<u8>>> = BTreeMap::new();
        let mut went = came.clone();
        for side in sides {
            there.extend(names_in(&self.repo, side, &names)?);
            for (from, to) in moved_files(&self.repo, base, side) {
                came.entry(to.clone()).or_default().push(from.clone());
                went.entry(from).or_default().push(to);
            }
        }
        let real = |name: &Vec<u8>| {
            let names = [Some(name.clone()), before(name)];
            names
                .into_iter()
                .flatten()
                .find(|name| there.contains(name))
        };
        let mut found: Vec<Vec<u8>> = files.iter().filter_map(real).collect();
        if found.is_empty() {
            found = files;
        }
        found.sort();
        found.dedup();
        let conflict = |file: Vec<u8>| {
            let mut names = vec![file.clone()];
            names.extend(came.get(&file).into_iter().flatten().cloned());
            let to = names.iter().filter_map(|name| went.get(name)).flatten();
            let to: Vec<Vec<u8>> = to.cloned().collect();
            names.extend(to);
            Conflict { file, names }
        };
        Ok(found.into_iter().map(conflict).collect())
    }

    /// The files Git calls changed.
    fn changed(&self) -> Result<Vec<Vec<u8>>, String> {
        let args = ["diff-files", "-z", "--name-only", "--ignore-submodules"];
        Ok(listed(&success(look(&self.folder, &args)?)?).collect())
    }

    /// Put the folder back to `from` after a merge that failed, without the files Git calls
    /// changed, and say whether there were any. Nobody changed them: their attributes make other
    /// bytes of them than were committed. Git does not merge over a changed file, and takes a
    /// missing one as it was committed.
    ///
    /// A merge that broke off can leave a link where the index still has a folder. So only what
    /// Git names after it has put everything back is removed.
    fn without_changed(&self, from: &str) -> Result<bool, Unchanged> {
        // Git goes by the time it wrote a file and can overlook one that it has just put back.
        let before = self.changed()?;
        self.back_to(from)?;
        let changed = self.changed()?;
        self.look()?;
        for name in &changed {
            // One that cannot be removed stays changed, and then Git says so.
            let _ = remove_below(&self.folder, &os_path(name));
        }
        Ok(!before.is_empty() || !changed.is_empty())
    }

    /// Put the folder back to `commit`, with nothing else in it.
    pub fn back_to(&self, commit: &str) -> Result<(), Unchanged> {
        for args in [&["reset", "--hard", commit][..], &["clean", "-ffdxq"]] {
            let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
            done(self.change_here(&args)?)
                .map_err(|e| format!("cannot undo a merge that stopped: {e}"))?;
        }
        Ok(())
    }

    /// Create the branch `name` at `commit`. The answer is the commit it is at when it exists
    /// already, and then nothing changes.
    pub fn create_branch(&self, name: &str, commit: &str) -> Result<Option<String>, String> {
        let reference = format!("refs/heads/{name}");
        // The empty old value lets git refuse a branch that exists.
        let args = ["update-ref", "-m", "talaria: join", &reference, commit, ""];
        let made = self.change(&self.repo, &args.map(OsStr::new))?;
        if made.status.success() {
            return Ok(None);
        }
        match branch_tip(&self.repo, name)? {
            Some(tip) => Ok(Some(tip)),
            None => Err(complaint(&made)),
        }
    }
}

/// Run a command that changes something at `at`, with nothing in the repository's configuration
/// starting a program or changing other files than those the commits name. `lock` is its standard
/// input, so a command that goes on after Talaria was killed still holds it.
pub(super) fn changing(
    at: &Path,
    args: &[&OsStr],
    lock: &File,
    signed: &[(&'static str, OsString)],
) -> Result<Output, String> {
    let settings = [
        "submodule.recurse=false",
        "merge.directoryRenames=false",
        "rerere.enabled=false",
        "gc.auto=0",
        "maintenance.auto=false",
    ];
    let settings = settings.iter().flat_map(|setting| ["-c", setting]);
    let all: Vec<&OsStr> = settings.map(OsStr::new).chain(args.to_vec()).collect();
    let lock = lock.try_clone();
    let lock = lock.map_err(|e| format!("cannot hand the join's lock to git: {e}"))?;
    let mut command = plain_command(at, &all)?;
    command
        .envs(APPLY_ENV)
        .envs(signed.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::from(lock));
    finishes(&mut command);
    command.output().map_err(|e| format!("cannot run git: {e}"))
}

pub(super) fn done(output: Output) -> Result<(), String> {
    if output.status.success() {
        Ok(())
    } else {
        Err(complaint(&output))
    }
}

/// Whether the files in `folder` are those of `commit`, and none is new except those that Git ignores.
/// The index of the folder does not count: somebody can have told it to overlook changes.
pub(super) fn holds_exactly(folder: &Path, commit: &str, index: &Path) -> bool {
    let git = |args: &[&str]| {
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        run_with(folder, &args, &[("GIT_INDEX_FILE", index.as_os_str())]).and_then(success)
    };
    let looks = [
        "diff",
        "--quiet",
        "--no-ext-diff",
        "--ignore-submodules=dirty",
    ];
    // A Git command that was killed leaves its lock, and no other one would touch the index then.
    let mut lock = index.as_os_str().to_owned();
    lock.push(".lock");
    let clear = || drop([index, Path::new(&lock)].map(fs::remove_file));
    clear();
    let is_same = git(&["read-tree", commit])
        .and_then(|_| git(&looks))
        .and_then(|_| git(&["ls-files", "--others", "--exclude-standard", "-z"]))
        .is_ok_and(|others| others.is_empty());
    clear();
    is_same
}

/// What still counts of the variables Talaria inherited for Git: the person's settings, which the
/// hardened command builds on, who they are, and where their Git is.
const INHERITED: [&str; 4] = [
    "GIT_CONFIG",
    "GIT_AUTHOR_",
    "GIT_COMMITTER_",
    "GIT_EXEC_PATH",
];

/// The hardened command without the other variables. Started from a hook, for example, they can
/// forbid Git to create a branch.
fn plain_command(repo: &Path, args: &[&OsStr]) -> Result<Command, String> {
    let mut command = safe_command(repo, args)?;
    let set: Vec<OsString> = command.get_envs().map(|(name, _)| name.into()).collect();
    for (name, _) in std::env::vars_os() {
        let bytes = name.as_encoded_bytes();
        let kept = INHERITED
            .iter()
            .any(|start| bytes.starts_with(start.as_bytes()));
        if bytes.starts_with(b"GIT_") && !kept && !set.contains(&name) {
            command.env_remove(&name);
        }
    }
    Ok(command)
}

/// The merge strategy to name: what Git takes by itself from 2.34 on, and before that the older one.
fn strategy(version: &str) -> &'static str {
    let mut numbers = version
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|part| part.parse::<u32>().ok());
    if (numbers.next(), numbers.next()) < (Some(2), Some(34)) {
        "recursive"
    } else {
        "ort"
    }
}

/// Why nothing is joined when the repository's own configuration names merge programs, or `None`.
pub(crate) fn merge_program(repo: &Path) -> Result<Option<String>, String> {
    let programs = repository_merge_programs(repo)?;
    Ok((!programs.is_empty()).then(|| merge_program_note(&programs)))
}

fn merge_program_note(programs: &[String]) -> String {
    format!(
        "the repository's configuration names a merge program ({}), and an agent could have written it, so Talaria does not run it. If it is yours, move it to your own configuration (`git config --global`); if not, remove it",
        programs.join(", ")
    )
}

/// The commit the branch `name` is at, or `None` when there is no such branch.
pub(crate) fn branch_tip(repo: &Path, name: &str) -> Result<Option<String>, String> {
    let format = "--format=%(objectname) %(refname)";
    let reference = format!("refs/heads/{name}");
    // It also lists the branches below this name.
    Ok(told(repo, &["for-each-ref", format, &reference])?
        .lines()
        .filter_map(|line| line.split_once(' '))
        .find_map(|(tip, name)| (name == reference).then(|| tip.to_owned())))
}

/// Whether git takes `name` as the name of a branch.
pub(crate) fn branch_name(repo: &Path, name: &str) -> Result<bool, String> {
    // With `--branch` a bad name and a Git that breaks give the same exit code. Without it, Git
    // does not look at these two.
    if name.starts_with('-') || name == "HEAD" {
        return Ok(false);
    }
    let output = look(repo, &["check-ref-format", &format!("refs/heads/{name}")])?;
    match output.status.code() {
        Some(1) => Ok(false),
        _ => success(output).map(|_| true),
    }
}

/// Whether `commit` has all that `tip` did, by whatever commits: merging the two changes no file.
/// With `alone` that is about the last commit of `tip` and not those it is built on. `false` also
/// when Git cannot tell. It has a command for this since 2.38, and for one commit alone since 2.40.
/// A merge program, whoever names it, can keep one side and call that a merge.
pub(crate) fn has_changes_of(repo: &Path, commit: &str, tip: &str, alone: bool) -> bool {
    let base = format!("--merge-base={tip}^");
    let base: &[&str] = if alone { &[&base] } else { &[] };
    let merge = [&["merge-tree", "--write-tree"], base, &[commit, tip]].concat();
    has_no_merge_program(repo)
        && told(repo, &merge)
            .is_ok_and(|merged| tree_of(repo, commit).as_deref() == Ok(merged.trim()))
}

fn has_no_merge_program(repo: &Path) -> bool {
    let programs = look(repo, &["config", "--get-regexp", r"^merge\..*\.driver$"]);
    programs.is_ok_and(|programs| programs.status.code() == Some(1))
}

/// The files in which `tip` had to decide a conflict, in a merge that none of `not` has. There are
/// none when Git cannot tell. It has a command for this since 2.38.
pub(crate) fn settled(repo: &Path, tip: &str, not: &[&str]) -> Result<HashSet<Vec<u8>>, String> {
    let args = [&["rev-list", "--merges", "--parents", tip, "--not"], not].concat();
    let merges = told(repo, &args)?;
    let mut files = HashSet::new();
    if merges.is_empty() || !has_no_merge_program(repo) {
        return Ok(files);
    }
    for merge in merges.lines() {
        let [_, one, other] = merge.split(' ').collect::<Vec<_>>()[..] else {
            continue;
        };
        let again = ["merge-tree", "--write-tree", "--name-only", "--no-messages"];
        let again = look(repo, &[&again[..], &["-z", one, other]].concat())?;
        if again.status.code() == Some(1) {
            // The first is the merged tree.
            files.extend(listed(&again.stdout).skip(1));
        }
    }
    Ok(files)
}

/// Whether the file `name` is of the same kind in `commit` as `here`: a link, a program or neither.
fn same_kind(commit: &str, folder: &Path, name: &str, here: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    let place = format!(":(top,literal){name}");
    let there = told(folder, &["ls-tree", "--full-tree", commit, "--", &place]);
    let kinds: &[&str] = if here.is_symlink() {
        &["120000"]
    } else if told(folder, &["config", "--type=bool", "core.fileMode"]).as_deref() == Ok("false\n")
    {
        // Git does not go by what the file system says of programs.
        &["100644", "100755"]
    } else if here.mode() & 0o100 == 0 {
        &["100644"]
    } else {
        &["100755"]
    };
    there.is_ok_and(|there| kinds.iter().any(|kind| there.starts_with(kind)))
}

/// Whether `commit` has the file or folder `name` as it is in `folder`, where it can also be gone.
pub(crate) fn has_file(commit: &str, folder: &Path, name: &str) -> bool {
    let place = folder.join(name);
    let here = place.symlink_metadata();
    if here.as_ref().is_ok_and(fs::Metadata::is_dir) {
        let inside = |entry: std::io::Result<fs::DirEntry>| {
            let entry = entry.ok()?.file_name().into_string().ok()?;
            Some(format!("{}/{entry}", name.trim_end_matches('/')))
        };
        let has = |entry| inside(entry).is_some_and(|name| has_file(commit, folder, &name));
        return fs::read_dir(&place).is_ok_and(|mut entries| entries.all(has));
    }
    let there = look(folder, &["cat-file", "blob", &format!("{commit}:{name}")]);
    let there = there.and_then(success).ok();
    match (here, there) {
        (Ok(here), Some(_)) if !same_kind(commit, folder, name, &here) => false,
        (Ok(here), Some(there)) if here.is_symlink() => {
            fs::read_link(&place).is_ok_and(|to| to.as_os_str().as_encoded_bytes() == there)
        }
        (Ok(here), Some(there)) => {
            let same_size = here.is_file() && here.len() == there.len() as u64;
            same_size && fs::read(&place).is_ok_and(|here| here == there)
        }
        // A name that is not text is shown with this character in it.
        (Err(e), None)
            if e.kind() == std::io::ErrorKind::NotFound && !name.contains('\u{fffd}') =>
        {
            let named = names_in(folder, commit, &[name.as_bytes().to_vec()]);
            named.is_ok_and(|named| named.is_empty())
        }
        _ => false,
    }
}

/// The commit that `name` stands for.
pub(crate) fn commit_named(repo: &Path, name: &str) -> Result<String, String> {
    named(repo, &format!("{name}^{{commit}}"))
}

/// The id of the files of `commit`. Commits with the same files have the same.
pub(crate) fn tree_of(repo: &Path, commit: &str) -> Result<String, String> {
    named(repo, &format!("{commit}^{{tree}}"))
}

fn named(repo: &Path, name: &str) -> Result<String, String> {
    let args = ["rev-parse", "--verify", "--quiet", "--end-of-options", name];
    told(repo, &args).map(|id| id.trim().to_owned())
}

/// `tips` without those that another one is built on, in the order given.
pub(crate) fn independent(repo: &Path, tips: &[&str]) -> Result<Vec<String>, String> {
    if tips.is_empty() {
        return Ok(Vec::new());
    }
    let args = [&["merge-base", "--independent"], tips].concat();
    let found = told(repo, &args)?;
    let mut left: Vec<&str> = found.lines().collect();
    let mut keep = |tip: &&&str| {
        let at = left.iter().position(|one| one == *tip);
        at.map(|at| left.swap_remove(at)).is_some()
    };
    let kept = tips.iter().filter(|tip| keep(tip));
    Ok(kept.map(|tip| (*tip).to_owned()).collect())
}

/// What is wrong when one of `ids` is not the full id of a commit the repository has.
pub(crate) fn no_commit(repo: &Path, ids: &[&str]) -> Result<Option<String>, String> {
    if let Some(id) = ids.iter().find(|id| !valid_commit(id)) {
        return Ok(Some(format!("{id} is not a full commit id")));
    }
    let args = [&["rev-list", "--no-walk", "--ignore-missing"], ids, &["--"]].concat();
    let found = told(repo, &args)?;
    let mut ids = ids.iter();
    let wrong = ids.find(|id| !found.lines().any(|line| line == **id));
    Ok(wrong.map(|id| format!("{id} is not a commit")))
}

/// The files and folders that are different in the two commits.
pub(crate) fn different(repo: &Path, from: &str, to: &str) -> Result<HashSet<Vec<u8>>, String> {
    let args = ["diff-tree", "-r", "-t", "-z", "--name-only", from, to];
    Ok(listed(&success(look(repo, &args)?)?).collect())
}

/// What `to` has changed since it and `from` went apart. It is nothing when they have no commit in
/// common.
pub(crate) fn different_since(
    repo: &Path,
    from: &str,
    to: &str,
) -> Result<HashSet<Vec<u8>>, String> {
    let base = look(repo, &["merge-base", from, to])?;
    if base.status.code() == Some(1) {
        return Ok(HashSet::new());
    }
    different(repo, String::from_utf8_lossy(&success(base)?).trim(), to)
}

/// How many names to put on a command line. It has a limit, and a name can have 4,096 bytes.
pub(super) const FEW: usize = 100;

/// Those of `wanted` that `commit` has, as a file or a folder.
fn names_in(repo: &Path, commit: &str, wanted: &[Vec<u8>]) -> Result<Vec<Vec<u8>>, String> {
    // With the folders on the way to what is asked for.
    let mut args = ["ls-tree", "-t", "-z", "--name-only", "--full-tree"]
        .map(OsString::from)
        .to_vec();
    if wanted.len() > FEW {
        args.extend(["-r", commit].map(OsString::from));
    } else {
        args.extend([commit, "--"].map(OsString::from));
        args.extend(wanted.iter().map(|name| {
            let mut path = OsString::from(":(top,literal)");
            path.push(os_path(name));
            path
        }));
    }
    let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    let output = plain_command(repo, &args)?.output();
    let found = output
        .map_err(|e| format!("cannot run git: {e}"))
        .and_then(success)?;
    let wanted: HashSet<&[u8]> = wanted.iter().map(Vec::as_slice).collect();
    Ok(listed(&found)
        .filter(|name| wanted.contains(name.as_slice()))
        .collect())
}

/// The names in a list of Git's that ends each with a zero byte.
fn listed(list: &[u8]) -> impl Iterator<Item = Vec<u8>> {
    let names = list.split(|&b| b == 0).filter(|name| !name.is_empty());
    names.map(<[u8]>::to_vec)
}

/// The files that `to` has under another name than `from`, with both names. It only helps to say
/// who is behind a conflict, so there are none when Git cannot tell.
fn moved_files(repo: &Path, from: &str, to: &str) -> Vec<(Vec<u8>, Vec<u8>)> {
    let args = [
        "diff-tree",
        "-r",
        "-z",
        "-M",
        "--diff-filter=R",
        "--name-status",
        from,
        to,
    ];
    let found = look(repo, &args).and_then(success).unwrap_or_default();
    let mut parts = found.split(|&b| b == 0);
    let mut moved = Vec::new();
    while let (Some(_), Some(old), Some(new)) = (parts.next(), parts.next(), parts.next()) {
        moved.push((old.to_vec(), new.to_vec()));
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    struct Fixture {
        _temp: tempfile::TempDir,
        root: PathBuf,
        repo: PathBuf,
    }
    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().canonicalize().unwrap();
            let repo = root.join("repo");
            fs::create_dir(&repo).unwrap();
            let fixture = Self {
                _temp: temp,
                root,
                repo,
            };
            fixture.git(&["init", "-q", "-b", "main"]);
            fixture.git(&["commit", "-q", "--allow-empty", "-m", "start"]);
            fixture
        }
        fn git(&self, args: &[&str]) -> String {
            let who = ["-c", "user.name=Test", "-c", "user.email=t@example.invalid"];
            let args = [&who, args].concat();
            told(&self.repo, &args).unwrap().trim().to_owned()
        }
        /// Put an empty file in the repository and commit everything there.
        fn commit(&self, name: &[u8]) -> String {
            let file = self.repo.join(os_path(name));
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
            self.git(&["add", "."]);
            self.git(&["commit", "-q", "-m", "a file"]);
            self.git(&["rev-parse", "HEAD"])
        }
        fn folder(&self) -> JoinFolder {
            let lock = File::create(self.root.join("lock")).unwrap();
            JoinFolder::new(&self.repo, &self.root.join("folder"), &lock, 0).unwrap()
        }
    }

    #[test]
    fn nothing_of_a_conflict_stays_in_the_folder() {
        let f = Fixture::new();
        let mut tips = ["name", "name/inside"].map(|name| {
            f.git(&["switch", "-q", "--detach", "main"]);
            f.commit(name.as_bytes())
        });
        let mut join = f.folder();
        // The strategy of Git before 2.34 writes the file beside the folder, and no index knows it.
        for strategy in ["ort", "recursive"] {
            join.strategy = strategy;
            tips.reverse();
            join.make(&tips[0]).unwrap();
            let merged = join
                .merge(&tips[0], &tips[1], "Join", Both::Everywhere)
                .unwrap();
            assert!(matches!(merged, Merge::Conflict(_)));
            let left = told(join.folder.as_path(), &["status", "--porcelain"]).unwrap();
            assert_eq!(left, "", "{strategy}");
        }
        join.remove().unwrap();
        assert!(!join.folder.as_path().exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_is_put_back_before_a_changed_file_goes() {
        let f = Fixture::new();
        let start = f.commit(b"docs/guide");
        let join = f.folder();
        join.make(&start).unwrap();
        // What a merge leaves that wanted a link here and broke off.
        let outside = f.root.join("outside");
        let docs = join.folder.as_path().join("docs");
        fs::remove_dir_all(&docs).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("guide"), "the only copy").unwrap();
        std::os::unix::fs::symlink(&outside, &docs).unwrap();
        // Something was changed, so another try is worth it.
        assert!(join.without_changed(&start).unwrap());
        assert!(outside.join("guide").exists());
        assert!(docs.join("guide").exists() && !docs.is_symlink());
        assert!(!join.without_changed(&start).unwrap());
    }

    #[test]
    fn a_folder_git_has_only_begun_is_the_joins_own() {
        let f = Fixture::new();
        let (join, other) = (f.folder(), Fixture::new());
        for repo in [&f.repo, &other.repo] {
            fs::create_dir(repo.join(".git/worktrees")).unwrap();
        }
        let data = |repo: &Path| repo.join(".git/worktrees/folder").display().to_string();
        let file = join.folder.as_path().join(".git");
        let begun = format!("gitdir: {}\n", data(&f.repo));
        for (text, own) in [
            (begun.as_str(), true),
            ("gitdir: ../repo/.git/worktrees/folder\n", true),
            (&format!("gitdir: {}\n", data(&other.repo)), false),
            (
                &format!("gitdir: {}\n", f.repo.join(".git").display()),
                false,
            ),
            (&data(&f.repo), false),
            ("", false),
        ] {
            fs::create_dir(join.folder.as_path()).unwrap();
            fs::write(&file, text).unwrap();
            assert_eq!(join.own().is_ok(), own, "{text}");
            fs::remove_dir_all(join.folder.as_path()).unwrap();
        }
        fs::create_dir(join.folder.as_path()).unwrap();
        fs::write(&file, &begun).unwrap();
        fs::write(join.folder.as_path().join("work"), "").unwrap();
        assert!(join.own().is_err());
        fs::remove_file(join.folder.as_path().join("work")).unwrap();
        #[cfg(unix)]
        {
            let aside = f.root.join("aside");
            fs::rename(&file, &aside).unwrap();
            std::os::unix::fs::symlink(&aside, &file).unwrap();
            assert!(join.own().is_err());
        }
    }

    #[test]
    fn a_commit_is_asked_for_many_names_as_for_few() {
        let f = Fixture::new();
        for name in [
            "a/b/c",
            "a*",
            "aa",
            ":(top)x",
            "[ab]",
            "with space",
            "\u{e9}",
        ] {
            f.commit(name.as_bytes());
        }
        let commit = f.git(&["rev-parse", "HEAD"]);
        let have = [
            "a",
            "a/b",
            "a/b/c",
            "a*",
            ":(top)x",
            "[ab]",
            "with space",
            "\u{e9}",
        ];
        let mut wanted = [&have[..], &["a/b/c/d", "b", "a/", "?", "*", "A"]].concat();
        let more: Vec<String> = (0..FEW).map(|n| format!("no{n}")).collect();
        for more in [&more[..0], &more] {
            wanted.extend(more.iter().map(String::as_str));
            let names: Vec<Vec<u8>> = wanted.iter().map(|name| name.as_bytes().to_vec()).collect();
            let found: BTreeSet<Vec<u8>> = names_in(&f.repo, &commit, &names)
                .unwrap()
                .into_iter()
                .collect();
            assert_eq!(
                found,
                have.map(|name| name.as_bytes().to_vec()).into(),
                "{}",
                names.len()
            );
        }
    }

    #[test]
    fn git_says_what_is_a_name_for_a_branch() {
        let here = Path::new(".");
        for (name, is_one) in [
            ("talaria/joined/x-1", true),
            ("a..b", false),
            ("a b", false),
            ("-x", false),
            ("HEAD", false),
            ("@{-1}", false),
        ] {
            assert_eq!(branch_name(here, name), Ok(is_one), "{name}");
        }
    }

    #[test]
    fn the_strategy_follows_the_version_git_tells() {
        for (version, name) in [
            ("git version 2.31.0", "recursive"),
            ("git version 2.33.8", "recursive"),
            ("git version 2.34.1", "ort"),
            ("git version 2.39.3 (Apple Git-146)", "ort"),
            ("git version 2.45.1.windows.1", "ort"),
            ("git version 3.0.0", "ort"),
        ] {
            assert_eq!(strategy(version), name, "{version}");
        }
    }
}
