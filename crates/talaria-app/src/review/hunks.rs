//! One hunk of a file: read, staged, unstaged and discarded, byte for byte.
//!
//! No text goes through `git apply`: it looks for a hunk that has moved, takes an equal one
//! elsewhere, and writes the whole file anew. Here a hunk has one place, the new content is made
//! in memory, and everything is read once more and compared with what the person saw before
//! anything changes. What does not fit is left alone.

use std::fs::{File, OpenOptions};
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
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

/// Stage, unstage or discard one hunk. Nothing changes when the file or the index is not
/// exactly what the person saw.
pub async fn change(git: &GitRunner, root: &Path, wanted: &HunkChange) -> Result<String, String> {
    let seen = &*wanted.seen;
    let path = &seen.path;
    let side = match wanted.op {
        HunkOp::Stage | HunkOp::Discard => HunkSide::Unstaged,
        HunkOp::Unstage => HunkSide::Staged,
    };
    let (diff, hunk) = seen
        .side(side)
        .and_then(|diff| Some((diff, diff.hunks.get(wanted.index)?)))
        .ok_or_else(|| changed(wanted))?;

    // Nobody else changes the index from here on, so what is compared stays true.
    let lock = IndexLock::take(git, root).await?;
    same_as_seen(git, root, wanted).await?;
    if wanted.op == HunkOp::Discard {
        let index = blob(git, root, &diff.old_oid).await?;
        let file = diff.forward(&index).ok_or_else(|| changed(wanted))?;
        let (without, from) = hunk.backward(&file).ok_or_else(|| changed(wanted))?;
        let swap = Swap {
            path: root.join(path),
            name: path.clone(),
            old: file,
            new: without,
            from,
            copies: lock.git_dir()?.to_owned(),
        };
        swap.check_place(root)?;
        if std::fs::read(&swap.path).ok().as_ref() != Some(&swap.old) {
            // Either it changed in this moment, or Git keeps other bytes than the folder has.
            same_as_seen(git, root, wanted).await?;
            return Err(not_the_bytes(&swap));
        }
        let args = [
            "cat-file",
            "--filters",
            &format!("--path={path}"),
            &diff.old_oid,
        ];
        let out = call(git, root, &args, &[], None).await?;
        if without_cr(&out) != without_cr(&index) {
            return Err(filtered(path));
        }
        tokio::task::spawn_blocking(move || swap.run())
            .await
            .map_err(|error| error.to_string())??;
        drop(lock);
        return Ok(format!("Discarded {} of {path}.", hunk.what()));
    }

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
        HunkOp::Discard => "discarded",
    };
    format!(
        "{} changed since this diff was read, so nothing was {done}.",
        wanted.seen.path
    )
}

fn filtered(path: &str) -> String {
    format!(
        "A filter or an encoding changes {path} on its way into Git, so one hunk cannot be discarded: nothing was changed."
    )
}

fn not_the_bytes(swap: &Swap) -> String {
    let there = std::fs::read(&swap.path).unwrap_or_default();
    if without_cr(&there) == without_cr(&swap.old) {
        format!(
            "Git keeps {} with other line ends than the folder has, so one hunk cannot be discarded: nothing was changed.",
            swap.name
        )
    } else {
        filtered(&swap.name)
    }
}

/// The text with every CR before a line end taken out.
fn without_cr(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for (index, byte) in text.iter().enumerate() {
        if *byte != b'\r' || text.get(index + 1) != Some(&b'\n') {
            out.push(*byte);
        }
    }
    out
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

    fn git_dir(&self) -> Result<&Path, String> {
        self.index
            .parent()
            .ok_or_else(|| "The index of this repository has no folder.".to_owned())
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

/// A file that gets other bytes from one place on.
struct Swap {
    path: PathBuf,
    name: String,
    old: Vec<u8>,
    new: Vec<u8>,
    /// The first byte that differs.
    from: usize,
    /// The folder for the copy that is there while the file is written.
    copies: PathBuf,
}

impl Swap {
    fn check_place(&self, root: &Path) -> Result<(), String> {
        let folder = self.path.parent().unwrap_or(root);
        let real = std::fs::canonicalize(folder).ok();
        if real.as_deref() != Some(folder) || !folder.starts_with(root) {
            return Err(format!(
                "{} is reached through a link, so one hunk cannot be discarded: nothing was changed.",
                self.name
            ));
        }
        Ok(())
    }

    /// Write into the file itself: its mode, its owner and everything else about it stay.
    fn run(self) -> Result<(), String> {
        let name = &self.name;
        let fail = |error: std::io::Error| {
            format!("{name} cannot be written: {error}. Nothing was changed.")
        };
        let flags = i32::try_from(rustix::fs::OFlags::NOFOLLOW.bits()).unwrap_or(0);
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(flags)
            .open(&self.path)
            .map_err(fail)?;
        let meta = file.metadata().map_err(fail)?;
        if !meta.is_file() {
            return Err(format!(
                "{name} is not a regular file: nothing was changed."
            ));
        }
        if meta.nlink() > 1 {
            return Err(format!(
                "{name} has another name (a hard link), which would change as well: nothing was changed."
            ));
        }
        let mut copy = tempfile::Builder::new()
            .prefix("talaria-discard-")
            .tempfile_in(&self.copies)
            .map_err(fail)?;
        copy.write_all(&self.old).map_err(fail)?;
        copy.as_file().sync_all().map_err(fail)?;

        // The last look. Nothing but the comparison is between it and the first byte written.
        let mut now = Vec::with_capacity(self.old.len());
        file.read_to_end(&mut now).map_err(fail)?;
        if now != self.old || !self.is_there(&meta) {
            return Err(format!(
                "{name} changed since this diff was read, so nothing was discarded."
            ));
        }
        if let Err(error) = self.write(&mut file, &self.new) {
            let back = self.write(&mut file, &self.old);
            if back.is_ok() && std::fs::read(&self.path).ok().as_ref() == Some(&self.old) {
                return Err(fail(error));
            }
            return Err(format!(
                "{name} could not be written to the end: {error}. Its content from before is in {}.",
                keep(copy)
            ));
        }
        if !self.is_there(&meta) || std::fs::read(&self.path).ok().as_ref() != Some(&self.new) {
            return Err(format!(
                "Another program wrote {name} at the same moment: look at it. Its content from before is in {}.",
                keep(copy)
            ));
        }
        Ok(())
    }

    fn is_there(&self, meta: &std::fs::Metadata) -> bool {
        std::fs::symlink_metadata(&self.path)
            .is_ok_and(|now| (now.dev(), now.ino()) == (meta.dev(), meta.ino()))
    }

    fn write(&self, file: &mut File, text: &[u8]) -> std::io::Result<()> {
        file.seek(SeekFrom::Start(self.from as u64))?;
        file.write_all(text.get(self.from..).unwrap_or_default())?;
        file.set_len(text.len() as u64)?;
        file.sync_all()
    }
}

fn keep(copy: tempfile::NamedTempFile) -> String {
    match copy.keep() {
        Ok((_, path)) => path.display().to_string(),
        Err(error) => error.file.path().display().to_string(),
    }
}
