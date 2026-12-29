//! One hunk of a file: read, staged and unstaged, byte for byte.
//!
//! No text goes through `git apply`: it looks for a hunk that has moved, takes an equal one
//! elsewhere, and writes the whole file anew. Here a hunk has one place, the new content is made
//! in memory, and everything is read once more and compared with what the person saw before
//! anything changes. What does not fit is left alone.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use talaria_core::review::{
    ChangedFile, DIFF_MAX_LINES, FileDiff, FileHunks, HunkChange, HunkOp, HunkSide, ReviewTarget,
    Scope, WholeOnly, parse_side,
};

use super::git_ops::{describe, file_diff, literal, oversized, read, review_root};
use crate::worktree::GitRunner;
use crate::worktree::git::{GitOutput, error_line};

/// How long one Git call of a hunk may take. A filter of the repository runs in it.
const CALL: Duration = Duration::from_secs(30);

/// How often a held `index.lock` is tried again, and the pause between two tries.
const LOCK_TRIES: u32 = 10;
const LOCK_PAUSE: Duration = Duration::from_millis(50);

/// The options that make a diff the same whatever the configuration says.
const DIFF: [&str; 16] = [
    "-c",
    "diff.suppressBlankEmpty=false",
    "diff",
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--no-renames",
    "--no-relative",
    "--full-index",
    "-U3",
    "--inter-hunk-context=0",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--submodule=short",
    "--ignore-submodules=none",
    "--patch",
];

/// Why there are no hunks to work with.
enum Stop {
    Whole(WholeOnly),
    Failed(String),
}

impl From<String> for Stop {
    fn from(text: String) -> Self {
        Self::Failed(text)
    }
}

/// The diff of one row of the uncommitted changes: with its hunks where one of them can be
/// changed alone, and as a text with the reason where not.
pub async fn load(
    git: &GitRunner,
    target: &ReviewTarget,
    file: &ChangedFile,
) -> Result<FileDiff, String> {
    let why = match WholeOnly::of(file) {
        Some(why) => why,
        None => {
            let root = review_root(git, target).await?;
            if oversized(git, &root, Scope::Uncommitted, None, file)
                .await
                .is_some()
            {
                WholeOnly::TooLarge
            } else {
                match read_checked(git, &root, &file.path).await {
                    Ok(Some(hunks)) => return Ok(FileDiff::Hunks(Arc::new(hunks))),
                    Ok(None) => return Err(format!("{} is no longer changed.", file.path)),
                    Err(Stop::Failed(text)) => return Err(text),
                    Err(Stop::Whole(why)) => why,
                }
            }
        }
    };
    let text = file_diff(git, target, Scope::Uncommitted, None, file).await?;
    Ok(FileDiff::Whole { why, text })
}

/// Read both diffs, and see that their hunks give the bytes that Git has.
async fn read_checked(git: &GitRunner, root: &Path, path: &str) -> Result<Option<FileHunks>, Stop> {
    let mut tries = 0;
    loop {
        let checked = match read_sides(git, root, path).await {
            Ok(Some(hunks)) if hunks.line_count() > DIFF_MAX_LINES => {
                return Err(Stop::Whole(WholeOnly::TooLong));
            }
            Ok(Some(hunks)) if gives_the_bytes(git, root, &hunks).await? => Ok(Some(hunks)),
            Ok(Some(_)) => Err(Stop::Whole(WholeOnly::Unsure)),
            other => other,
        };
        // A program that writes the file at this moment gives two diffs that do not fit.
        tries += 1;
        if tries < 3 && matches!(checked, Err(Stop::Whole(WholeOnly::Unsure))) {
            continue;
        }
        return checked;
    }
}

async fn read_sides(git: &GitRunner, root: &Path, path: &str) -> Result<Option<FileHunks>, Stop> {
    let staged = read_side(git, root, path, true).await?;
    let unstaged = read_side(git, root, path, false).await?;
    let mode = match (&staged, &unstaged) {
        (None, None) => return Ok(None),
        (Some((mode, staged)), Some((other, unstaged))) => {
            if mode != other || staged.new_oid != unstaged.old_oid {
                return Err(Stop::Whole(WholeOnly::Unsure));
            }
            mode.clone()
        }
        (Some((mode, _)), None) | (None, Some((mode, _))) => mode.clone(),
    };
    Ok(Some(FileHunks {
        path: path.to_owned(),
        mode,
        staged: staged.map(|(_, side)| side),
        unstaged: unstaged.map(|(_, side)| side),
    }))
}

async fn read_side(
    git: &GitRunner,
    root: &Path,
    path: &str,
    cached: bool,
) -> Result<Option<(String, talaria_core::review::SideDiff)>, Stop> {
    let mut args = DIFF.to_vec();
    if cached {
        args.push("--cached");
    }
    let here = literal(path);
    args.extend(["--", &here]);
    // `GIT_DIFF_OPTS` would win over `-U3`.
    let env = [("GIT_DIFF_OPTS", ""), ("GIT_OPTIONAL_LOCKS", "0")];
    let raw = call(git, root, &args, &env, None).await?;
    parse_side(&raw).map_err(Stop::Whole)
}

/// Whether all hunks of each side make the new content out of the old one.
async fn gives_the_bytes(git: &GitRunner, root: &Path, hunks: &FileHunks) -> Result<bool, String> {
    if let Some(side) = &hunks.staged {
        let old = blob(git, root, &side.old_oid).await?;
        let new = blob(git, root, &side.new_oid).await?;
        if side.forward(&old).as_ref() != Some(&new) {
            return Ok(false);
        }
    }
    if let Some(side) = &hunks.unstaged {
        let old = blob(git, root, &side.old_oid).await?;
        let Some(new) = side.forward(&old) else {
            return Ok(false);
        };
        let args = ["hash-object", "-t", "blob", "--stdin"];
        let oid = call(git, root, &args, &[], Some(new)).await?;
        if oid.trim_ascii_end() != side.new_oid.as_bytes() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Stage or unstage one hunk. Nothing changes when the file or the index is not
/// exactly what the person saw.
pub async fn change(git: &GitRunner, root: &Path, wanted: &HunkChange) -> Result<String, String> {
    let seen = &*wanted.seen;
    let path = &seen.path;
    let side = match wanted.op {
        HunkOp::Stage => HunkSide::Unstaged,
        HunkOp::Unstage => HunkSide::Staged,
    };
    let (diff, hunk) = seen
        .side(side)
        .and_then(|diff| Some((diff, diff.hunks.get(wanted.index)?)))
        .ok_or_else(|| changed(wanted))?;

    // Nobody else changes the index from here on, so what is compared stays true.
    let lock = IndexLock::take(git, root).await?;
    same_as_seen(git, root, wanted).await?;
    let (index, new) = if wanted.op == HunkOp::Stage {
        let index = blob(git, root, &diff.old_oid).await?;
        let new = hunk.forward(&index);
        (index, new)
    } else {
        let index = blob(git, root, &diff.new_oid).await?;
        let new = hunk.backward(&index).map(|(new, _)| new);
        (index, new)
    };
    let new = new
        .filter(|new| *new != index)
        .ok_or_else(|| changed(wanted))?;
    let args = ["hash-object", "-t", "blob", "-w", "--stdin"];
    let oid = call(git, root, &args, &[], Some(new)).await?;
    let oid = String::from_utf8_lossy(oid.trim_ascii_end()).into_owned();
    lock.put(git, root, &seen.mode, &oid, path).await?;
    let done = if wanted.op == HunkOp::Stage {
        "Staged"
    } else {
        "Unstaged"
    };
    Ok(format!("{done} {} of {path}.", hunk.what()))
}

async fn same_as_seen(git: &GitRunner, root: &Path, wanted: &HunkChange) -> Result<(), String> {
    match read_sides(git, root, &wanted.seen.path).await {
        Ok(Some(now)) if now == *wanted.seen => Ok(()),
        Err(Stop::Failed(text)) => Err(text),
        _ => Err(changed(wanted)),
    }
}

fn changed(wanted: &HunkChange) -> String {
    let done = match wanted.op {
        HunkOp::Stage => "staged",
        HunkOp::Unstage => "unstaged",
    };
    format!(
        "{} changed since this diff was read, so nothing was {done}.",
        wanted.seen.path
    )
}

async fn blob(git: &GitRunner, root: &Path, oid: &str) -> Result<Vec<u8>, String> {
    call(git, root, &["cat-file", "blob", oid], &[], None).await
}

async fn call(
    git: &GitRunner,
    root: &Path,
    args: &[&str],
    env: &[(&str, &str)],
    stdin: Option<Vec<u8>>,
) -> Result<Vec<u8>, String> {
    let out = git
        .run_bytes(root, args, CALL, env, stdin)
        .await
        .map_err(describe)?;
    if out.status == 0 {
        Ok(out.stdout)
    } else {
        Err(error_line(&GitOutput {
            status: out.status,
            stdout: String::new(),
            stderr: out.stderr,
        }))
    }
}

/// Git's own lock of the index, held by Talaria. The new index is made in it, as Git does it,
/// and takes the place of the old one in one step.
struct IndexLock {
    index: PathBuf,
    lock: PathBuf,
    /// Whether the file is still Talaria's. After the rename the name is anybody's.
    held: bool,
}

impl IndexLock {
    async fn take(git: &GitRunner, root: &Path) -> Result<Self, String> {
        let out = read(git, root, &["rev-parse", "--git-path", "index"]).await?;
        let line = out.stdout.trim_end_matches('\n');
        if out.status != 0 || line.is_empty() {
            return Err(error_line(&out));
        }
        let index = root.join(line);
        let meta = std::fs::symlink_metadata(&index)
            .map_err(|error| format!("The index of this repository cannot be read: {error}."))?;
        if !meta.is_file() {
            return Err("The index of this repository is a link: nothing was changed.".to_owned());
        }
        let mut lock = index.clone().into_os_string();
        lock.push(".lock");
        let lock = PathBuf::from(lock);
        let mut tries = 0;
        let mut file = loop {
            match OpenOptions::new().write(true).create_new(true).open(&lock) {
                Ok(file) => break file,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    tries += 1;
                    if tries >= LOCK_TRIES {
                        return Err(
                            "Another Git works in this repository (it holds index.lock): nothing was changed."
                                .to_owned(),
                        );
                    }
                    tokio::time::sleep(LOCK_PAUSE).await;
                }
                Err(error) => {
                    return Err(format!(
                        "The index of this repository cannot be locked: {error}."
                    ));
                }
            }
        };
        let held = Self {
            index,
            lock,
            held: true,
        };
        // Git trusts the times of an entry only when they are older than the index, so the copy
        // has the time of the original.
        let mut copy = || -> std::io::Result<()> {
            let mut original = File::open(&held.index)?;
            let meta = original.metadata()?;
            std::io::copy(&mut original, &mut file)?;
            file.set_permissions(meta.permissions())?;
            file.set_modified(meta.modified()?)?;
            file.sync_all()
        };
        copy()
            .map_err(|error| format!("The index of this repository cannot be copied: {error}."))?;
        Ok(held)
    }

    /// Give one path this content, and make the result the index.
    async fn put(
        mut self,
        git: &GitRunner,
        root: &Path,
        mode: &str,
        oid: &str,
        path: &str,
    ) -> Result<(), String> {
        let place = self
            .lock
            .to_str()
            .ok_or("The path of this repository is not UTF-8: nothing was changed.")?;
        let env = [("GIT_INDEX_FILE", place)];
        let no_hooks = "core.hooksPath=/dev/null";
        let entry = format!("{mode} {oid}\t{path}\0").into_bytes();
        let args = ["-c", no_hooks, "update-index", "-z", "--index-info"];
        call(git, root, &args, &env, Some(entry)).await?;
        // The new entry has no times yet. Files with changes make this one answer 1.
        let args = ["-c", no_hooks, "update-index", "-q", "--refresh"];
        let _ = git.run_bytes(root, &args, CALL, &env, None).await;
        std::fs::rename(&self.lock, &self.index)
            .map_err(|error| format!("The index of this repository cannot be written: {error}."))?;
        self.held = false;
        Ok(())
    }
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        if self.held {
            let _ = std::fs::remove_file(&self.lock);
        }
    }
}
