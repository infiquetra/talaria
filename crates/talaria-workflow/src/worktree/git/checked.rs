//! The folder that a check runs in: a repository of its own with the files of one commit.
//!
//! A linked worktree shares its stash, its branches and its configuration with the project, so a
//! check could take the newest stash of the person or change their settings. This folder borrows
//! only the objects. It has the branches and tags of the project as they are when it is made, and
//! reads the project's configuration. What the check changes in Git stays here and goes with it.

use super::{
    join::{look, told},
    merge::{JoinFolder, Unchanged, changing, done, holds_exactly},
    *,
};
use crate::{
    join::mark::{GRACE, Mark, end_group},
    untrusted_file::{InTheWay, in_the_way, open_own},
};
use std::{
    fs::{File, OpenOptions},
    time::{Duration, Instant},
};

/// What only the person's own folders have, and nothing that the files depend on.
const NOT_BORROWED: [&str; 4] = [
    "refs/stash",
    "refs/bisect/",
    "refs/rewritten/",
    "refs/worktree/",
];
/// How many names are tried when the folders before cannot be used.
const NAMES: usize = 50;

pub(crate) struct CheckFolder<'a> {
    repo: &'a Path,
    /// The folder is made in here.
    place: PathBuf,
    name: String,
    /// The standard input of every command, so that whoever outlives Talaria is noticed.
    lock: &'a File,
    mark: Mark,
    path: PathBuf,
    /// That of the folder in use. The check has it as its standard input.
    held: Option<File>,
    /// Why this is not the usual folder.
    note: Option<String>,
}

impl<'a> CheckFolder<'a> {
    /// The folder `name` in `place`, which is a real path. What an earlier check left running here
    /// is ended first.
    pub fn new(repo: &'a Path, place: &Path, name: &str, lock: &'a File) -> Self {
        let mark = Mark::of(place);
        mark.end();
        Self {
            repo,
            path: place.join(name),
            place: place.to_owned(),
            name: name.to_owned(),
            lock,
            mark,
            held: None,
            note: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn mark(&self) -> &Mark {
        &self.mark
    }

    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// What a check gets as its standard input. It is empty.
    pub fn held(&self) -> &File {
        self.held.as_ref().unwrap_or(self.lock)
    }

    /// Nobody waits for what the check may have left behind.
    pub fn let_go(&mut self) {
        if let Some(held) = self.held.take() {
            let _ = held.unlock();
        }
    }

    /// Make the folder new, with all files of `commit` checked out on no branch. If the usual one
    /// cannot go, or something is still at work there, another one is made beside it.
    pub fn make(&mut self, commit: &str) -> Result<(), Unchanged> {
        self.let_go();
        let mut why = None;
        for number in 1..=NAMES {
            let name = match number {
                1 => self.name.clone(),
                _ => format!("{}-{number}", self.name),
            };
            self.path = self.place.join(name);
            let free = self.take().and_then(|held| {
                self.remove()?;
                Ok(held)
            });
            match free {
                Ok(held) => {
                    self.held = Some(held);
                    self.note = why.map(|why: String| {
                        format!("it runs in {}, because {why}", self.path.display())
                    });
                    return self.fill(commit);
                }
                Err(Unchanged::Failed(this)) => why = why.or(Some(this)),
                in_the_way => return in_the_way.map(drop),
            }
        }
        Err(why.unwrap_or_default().into())
    }

    /// Bring the folder to `commit`, and leave what Git ignores there, so that a build goes on from
    /// the last one. It is made new when it is not there, or when anything else in it would not be
    /// exactly as in the commit. The answer is whether it was made new.
    pub fn move_to(&mut self, commit: &str) -> Result<bool, Unchanged> {
        self.let_go();
        if self.is_noted()
            && let Ok(held) = self.take()
        {
            self.held = Some(held);
            let index = self.beside("index");
            if self.goes_to(commit).is_ok() && holds_exactly(&self.path, commit, &index) {
                return Ok(false);
            }
        }
        self.make(commit).map(|()| true)
    }

    /// The branches can have moved and a check can have changed the repository, so that is made
    /// anew. Only the index stays: by that Git knows which files are the same.
    fn goes_to(&self, commit: &str) -> Result<(), Unchanged> {
        self.own()?;
        let failed = |e: std::io::Error| e.to_string();
        let (git, index) = (self.path.join(".git"), self.beside("kept"));
        if let Some(found) = in_the_way(&git, true).map_err(failed)? {
            return Err(Unchanged::InTheWay(found));
        }
        fs::rename(git.join("index"), &index).map_err(failed)?;
        fs::remove_dir_all(&git).map_err(failed)?;
        self.init()?;
        fs::rename(&index, git.join("index")).map_err(failed)?;
        let args = ["checkout", "--quiet", "--force", "--detach", commit];
        self.git(&self.path, &args)?;
        Ok(self.git(&self.path, &["clean", "-ffdq"])?)
    }

    /// The lock of the folder.
    fn take(&self) -> Result<File, Unchanged> {
        let path = self.beside("lock");
        if let Some(found) = in_the_way(&path, false).map_err(|e| e.to_string())? {
            return Err(Unchanged::InTheWay(found));
        }
        let cannot = |e| format!("{} cannot be locked: {e}", path.display());
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        let held = open_own(&path, &mut options).map_err(cannot)?;
        // Free, unless what a killed Talaria started is still there and was not found by its mark.
        let until = Instant::now() + GRACE;
        let mut group = fs::read_to_string(self.beside("group")).ok();
        while held.try_lock().is_err() {
            match group.take().and_then(|group| group.parse().ok()) {
                Some(group) => end_group(group),
                None if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
                None => {
                    return Err(format!(
                        "something that an earlier check started is still at work in {}",
                        self.path.display()
                    )
                    .into());
                }
            }
        }
        Ok(held)
    }

    /// The check that runs here has this process group.
    pub fn began(&self, group: u32) -> Result<(), String> {
        let path = self.beside("group");
        fs::write(&path, group.to_string()).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// A file of its own beside the folder.
    fn beside(&self, what: &str) -> PathBuf {
        self.path.with_extension(what)
    }

    /// Refuse unless nothing is there, or the folder that was made here. A check can change anything
    /// in it, so the folder itself is what tells.
    fn own(&self) -> Result<(), Unchanged> {
        let failed = |e| format!("cannot look at {}: {e}", self.path.display());
        if let Some(found) = in_the_way(&self.path, true).map_err(failed)? {
            return Err(Unchanged::InTheWay(found));
        }
        let is_empty = || fs::read_dir(&self.path).is_ok_and(|mut files| files.next().is_none());
        if !present(&self.path) || is_empty() || self.is_noted() {
            return Ok(());
        }
        Err(Unchanged::InTheWay(InTheWay {
            path: self.path.clone(),
            what: "not the folder this join made, or its .git was changed".into(),
        }))
    }

    fn is_noted(&self) -> bool {
        let noted = fs::read_to_string(self.beside("made")).ok();
        noted.is_some() && noted == identity_of(&self.path)
    }

    /// Remove the folder. Nothing is removed when something else is there.
    pub fn remove(&self) -> Result<(), Unchanged> {
        // An earlier version checked out a linked worktree here.
        if self.path.join(".git").is_file() && !self.is_noted() {
            return JoinFolder::new(self.repo, &self.path, self.lock, 0)?.remove();
        }
        self.own()?;
        if present(&self.path) {
            fs::remove_dir_all(&self.path)
                .map_err(|e| format!("{} cannot be removed: {e}", self.path.display()))?;
        }
        let _ = fs::remove_file(self.beside("made"));
        Ok(())
    }

    fn fill(&self, commit: &str) -> Result<(), Unchanged> {
        let path = self.path.as_path();
        let failed = |e: std::io::Error| format!("cannot make the folder of the check: {e}");
        fs::create_dir_all(path).map_err(failed)?;
        // Noted while it is empty, so a kill at any point leaves one that can go.
        fs::write(self.beside("made"), identity_of(path).unwrap_or_default()).map_err(failed)?;
        self.init()?;
        let args = ["checkout", "--quiet", "--force", "--detach", commit];
        self.git(path, &args)
            .map_err(|e| format!("cannot make the folder of the check: {e}"))?;
        Ok(())
    }

    /// Run a command that changes something here.
    fn git(&self, at: &Path, args: &[&str]) -> Result<(), String> {
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        changing(at, &args, self.held(), &[]).and_then(done)
    }

    /// Make the repository, without any files yet.
    fn init(&self) -> Result<(), Unchanged> {
        let (repo, path) = (self.repo, self.path.as_path());
        let failed = |e: std::io::Error| format!("cannot make the folder of the check: {e}");
        let common = GitWorktrees::common(repo)?;
        let format = told(repo, &["rev-parse", "--show-object-format"])?;
        let format = format!("--object-format={}", format.trim());
        // The branches are written to a file below, so they have to be read from one.
        let files = ["-c", "init.defaultRefFormat=files"];
        self.git(
            path,
            &[&files[..], &["init", "--quiet", "--template=", &format]].concat(),
        )?;
        let git = path.join(".git");
        fs::create_dir_all(git.join("info")).map_err(failed)?;
        fs::create_dir_all(git.join("objects/info")).map_err(failed)?;
        fs::write(
            git.join("objects/info/alternates"),
            line_of(&common.join("objects"))?,
        )
        .map_err(failed)?;
        // Without the first one Git takes the end of a shallow clone for damage.
        for file in ["shallow", "info/exclude", "info/attributes"] {
            let from = common.join(file);
            if from.is_file() {
                fs::copy(from, git.join(file)).map_err(failed)?;
            }
        }
        self.borrow_refs(&git)?;
        let config = git.join("config");
        let mut text = fs::read_to_string(&config).map_err(failed)?;
        text.push_str(&self.settings(&common)?);
        fs::write(&config, text).map_err(failed)?;
        Ok(())
    }

    /// The branches and tags of the project, by the same names.
    fn borrow_refs(&self, git: &Path) -> Result<(), Unchanged> {
        let failed = |e: std::io::Error| format!("cannot make the folder of the check: {e}");
        let format = "--format=%(objectname) %(refname) %(symref)";
        let refs = success(look(self.repo, &["for-each-ref", format])?)?;
        let mut packed = Vec::new();
        for line in refs.split(|&byte| byte == b'\n') {
            let mut parts = line.splitn(3, |&byte| byte == b' ');
            let (Some(id), Some(name), symbolic) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let is_other = |start: &&str| name.starts_with(start.as_bytes());
            if NOT_BORROWED.iter().any(is_other) {
                continue;
            }
            match symbolic.filter(|to| !to.is_empty()) {
                None => {
                    packed.extend([id, b" ", name, b"\n"].concat());
                }
                Some(to) => {
                    let place = git.join(manage::os_path(name));
                    if let Some(folder) = place.parent() {
                        fs::create_dir_all(folder).map_err(failed)?;
                    }
                    fs::write(place, [b"ref: ", to, b"\n"].concat()).map_err(failed)?;
                }
            }
        }
        fs::write(git.join("packed-refs"), packed).map_err(failed)?;
        Ok(())
    }

    /// The configuration behind what `git init` wrote: that of the project, and then what is
    /// different here. A later line counts.
    fn settings(&self, common: &Path) -> Result<String, String> {
        let names = r"^(core\.worktree|extensions\.partialclone)$";
        let args = ["config", "--includes", "--null", "--get-regexp", names];
        // It is no error that there are none.
        let set = look(self.repo, &args)?.stdout;
        let set = String::from_utf8_lossy(&set).into_owned();
        let mut set = set.split('\0').filter_map(|one| one.split_once('\n'));
        let partial = set.find(|(name, _)| *name == "extensions.partialclone");
        let path = common.join("config");
        let path = path
            .to_str()
            .ok_or_else(|| format!("{} is no text", path.display()))?;
        let mut text = format!("[include]\n\tpath = {}\n", value(path));
        text.push_str("[core]\n\tbare = false\n\tworktree = ..\n");
        text.push_str("\tsparseCheckout = false\n\tsparseCheckoutCone = false\n");
        text.push_str("[index]\n\tsparse = false\n");
        if let Some((_, remote)) = partial {
            text.push_str("[core]\n\trepositoryFormatVersion = 1\n");
            text.push_str(&format!(
                "[extensions]\n\tpartialClone = {}\n",
                value(remote)
            ));
        }
        Ok(text)
    }
}

impl Drop for CheckFolder<'_> {
    fn drop(&mut self) {
        self.let_go();
    }
}

/// A value in a configuration file.
fn value(text: &str) -> String {
    let text = text.replace('\\', r"\\").replace('"', "\\\"");
    format!("\"{}\"", text.replace('\n', "\\n").replace('\t', "\\t"))
}

/// The path as the only line of a file. Git reads a line that begins with a quote or `#` in another
/// way.
fn line_of(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = path.as_os_str().as_encoded_bytes();
    if bytes.contains(&b'\n') {
        return Err(format!("{} has a line break in its name", path.display()));
    }
    Ok([bytes, b"\n"].concat())
}

/// What tells this folder from any other, also one of the same name.
#[cfg(unix)]
fn identity_of(folder: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let found = fs::symlink_metadata(folder).ok()?;
    Some(format!("{} {}", found.dev(), found.ino()))
}
#[cfg(not(unix))]
fn identity_of(folder: &Path) -> Option<String> {
    let found = fs::symlink_metadata(folder).ok()?;
    Some(format!("{:?}", found.created().ok()?))
}

#[cfg(all(test, unix))]
mod r10 {
    use super::*;
    use std::os::unix::process::CommandExt;

    /// A Git command of a killed runner still has the folder. The number that is noted there is that
    /// of an earlier check, which has ended long ago, and the system gave the number to somebody else.
    #[test]
    fn r10_nobody_is_killed_for_the_number_of_a_check_that_has_ended() {
        let temp = tempfile::tempdir().unwrap();
        let root = canonical(temp.path()).unwrap();
        let (repo, place) = (root.join("repo"), root.join("checks"));
        fs::create_dir(&repo).unwrap();
        fs::create_dir(&place).unwrap();
        let git = |args: &[&str]| {
            let mut all = vec!["-c", "user.name=T", "-c", "user.email=t@example.invalid"];
            all.extend(args);
            let args: Vec<&OsStr> = all.iter().map(OsStr::new).collect();
            text(&repo, &args).unwrap()
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "start"]);
        let commit = git(&["rev-parse", "HEAD"]);
        let lock = File::create(place.join("lock")).unwrap();
        let mut folder = CheckFolder::new(&repo, &place, "quick", &lock);
        folder.make(&commit).map_err(|_| "make").unwrap();
        // The check ran here, and ended with all that it started.
        let mut other = Command::new("sleep").arg("30").process_group(0).spawn().unwrap();
        folder.began(other.id()).unwrap();
        folder.let_go();
        drop(folder);
        // The next landing: Git checks out, and the runner is killed.
        let held = OpenOptions::new().read(true).write(true).open(place.join("quick.lock")).unwrap();
        held.try_lock().unwrap();
        let mut at_work = Command::new("sleep").arg("2").stdin(held).process_group(0).spawn().unwrap();
        // The resume.
        let mut folder = CheckFolder::new(&repo, &place, "quick", &lock);
        let made = folder.make(&commit).is_ok();
        let ended = other.try_wait().unwrap();
        let _ = other.kill();
        let _ = other.wait();
        let _ = at_work.wait();
        assert!(made);
        assert_eq!(ended, None, "a process that no check started was ended");
    }
}
