//! A folder that a removal has set aside, and its way back.
//!
//! Git deletes a folder file by file, and it can be stopped at any of them. What it deleted by
//! then must never look like an agent's work, so a mark says that Git had begun, and a folder
//! with this mark goes back to its place only once it is whole. Git can also outlive Talaria. It
//! holds a lock on the mark until it ends, and nobody touches the folder before that.

use super::*;

/// The ending of the mark beside a worktree that Git is about to delete. It holds what the
/// folder's `.git` file does. It goes, or becomes the mark of an untouched worktree, once
/// everything is gone.
pub(super) const BEGUN: &str = "deleting";

/// Where a removal keeps a worktree's folder in the meantime: beside the folder, under a name no
/// worktree has.
pub(super) fn aside(folder: &Path) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(folder.file_name().unwrap_or_default());
    name.push(".removing");
    folder.with_file_name(name)
}

/// Write a file that is not there yet. A link in its place is not followed.
fn write_new(file: &Path, text: &[u8]) -> Result<fs::File, String> {
    fs::File::create_new(file)
        .and_then(|mut file| file.write_all(text).map(|()| file))
        .map_err(|e| format!("cannot write {}: {e}", file.display()))
}

/// Note that Git is about to delete this folder, which was set aside at `held`. The mark is
/// locked as long as the returned file is open here or in the Git that gets it.
pub(super) fn begin(folder: &Path, held: &Path) -> Result<fs::File, String> {
    let link = fs::read(held.join(".git")).map_err(|e| e.to_string())?;
    let mark = folder.with_extension(BEGUN);
    let _ = fs::remove_file(&mark);
    let file = write_new(&mark, &link).and_then(|file| {
        let locked = file.try_lock().map(|()| file);
        locked.map_err(|e| format!("cannot lock {}: {e}", mark.display()))
    });
    if file.is_err() {
        let _ = fs::remove_file(&mark);
    }
    file
}

/// Wait until no Git holds this mark any more, and hold it. Any program that this one starts has it
/// too for a moment, so it is not enough to ask once. `doing` says what Git does as long as it has it.
pub(super) fn ended(mark: &Path, doing: &str) -> Result<fs::File, String> {
    let mark = fs::File::open(mark).map_err(|e| e.to_string())?;
    for _ in 0..50 {
        match mark.try_lock() {
            Ok(()) => return Ok(mark),
            Err(fs::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(e) => return Err(format!("cannot lock its mark: {e}")),
        }
    }
    Err(format!("Git is still {doing}"))
}

/// What the mark holds when Git had begun to delete the folder at `held`.
fn begun(folder: &Path, held: &Path) -> Option<Vec<u8>> {
    let is_folder = held.symlink_metadata().is_ok_and(|held| held.is_dir());
    fs::read(folder.with_extension(BEGUN))
        .ok()
        .filter(|_| is_folder)
}

/// Let Git remove a worktree, whose folder may be gone already. It gets the `mark` of a folder
/// that was set aside.
pub(super) fn remove_worktree(
    repo: &Path,
    folder: &Path,
    force: bool,
    mark: Option<fs::File>,
) -> Result<(), String> {
    let mut args = ["worktree", "remove"].map(OsStr::new).to_vec();
    if force {
        args.push("--force".as_ref());
    }
    args.push(folder.as_os_str());
    with_mark(repo, &args, mark)
}

/// Run a Git command that holds this `mark` until it ends, also when Talaria has ended before.
pub(super) fn with_mark(
    repo: &Path,
    args: &[&OsStr],
    mark: Option<fs::File>,
) -> Result<(), String> {
    let mut command = base_command(repo, &hardened(args), &[]);
    command
        .envs(program_overrides(repo, &[])?)
        .stdin(mark.map_or_else(Stdio::null, Stdio::from));
    finishes(&mut command);
    let output = command.output();
    success(output.map_err(|e| format!("cannot run git: {e}"))?).map(|_| ())
}

impl GitWorktrees {
    /// The folder at `held` as the worktree it was when it was set aside.
    fn still_ours(&self, held: &Path, repo: &Path, branch: &str) -> Result<(), String> {
        let ours = self.owns_folder(held, repo, branch);
        ours.then_some(())
            .ok_or_else(|| format!("it is not a worktree on {branch} any more"))
    }

    /// Move a folder that was set aside back to its place. What Git had deleted in it is restored
    /// first. If that cannot be done, the folder stays where it is.
    pub(super) fn bring_back(
        &self,
        repo: &Path,
        folder: &Path,
        branch: &str,
    ) -> Result<(), String> {
        let held = aside(folder);
        if let Some(link) = begun(folder, &held) {
            let _mark = ended(&folder.with_extension(BEGUN), "deleting it")?;
            if !present(&held) {
                return Ok(());
            }
            let git = held.join(".git");
            if !present(&git) {
                write_new(&git, &link)?;
            }
            self.still_ours(&held, repo, branch)?;
            // The index names every file. Git first notes which ones are there unchanged. Then it
            // writes the others, but over none, and fails when one is there that was changed.
            let _ = run(&held, &["update-index", "-q", "--refresh"].map(OsStr::new));
            checked(&held, &["checkout-index", "--all"].map(OsStr::new))
                .map_err(|e| format!("Git cannot restore what is missing there: {e}"))?;
            let _ = fs::remove_file(folder.with_extension(BEGUN));
        }
        landed::take_back(&held, branch)?;
        let worktree = |args: &[&OsStr]| checked(repo, &[&["worktree".as_ref()], args].concat());
        // Git can have been killed before it noted where it had moved the folder.
        worktree(&["repair".as_ref(), held.as_os_str()])
            .and_then(|_| worktree(&["move".as_ref(), held.as_os_str(), folder.as_os_str()]))
            .map(|_| ())
            .map_err(|e| format!("it cannot be moved back: {e}"))
    }

    /// Put back a folder that a removal set aside and did not finish with, so that it is judged
    /// where its record expects it. A reason is returned when the folder stays set aside.
    pub(super) fn put_back(
        &self,
        repo: &Path,
        folder: &Path,
        branch: &str,
        dry_run: bool,
    ) -> Option<String> {
        let held = aside(folder);
        if !present(&held) {
            return None;
        }
        let why = if dry_run {
            Err("the next removal that is no preview moves it back".into())
        } else if present(folder) {
            Err("another folder now has its place".into())
        } else {
            // Git can have deleted what tells that, so then it is asked on the way back.
            let ours = match begun(folder, &held) {
                Some(_) => Ok(()),
                None => self.still_ours(&held, repo, branch),
            };
            ours.and_then(|()| self.bring_back(repo, folder, branch))
        };
        why.err().map(|why: String| {
            format!(
                "a removal that did not finish left this worktree's folder at {}, and {why}",
                held.display()
            )
        })
    }
}
