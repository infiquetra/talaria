//! The folder that a check runs in: a repository of its own with the files of one commit.
//!
//! A linked worktree shares its stash, its branches and its configuration with the project, so a
//! check could take the newest stash of the person or change their settings. This folder borrows
//! only the objects. It has the branches and tags of the project as they are when it is made, and
//! reads the project's configuration. What the check changes in Git stays here and goes with it.
//!
//! The check runs code that agents wrote, and it can write to every file here as the person can. It
//! can make any folder look like this one, and gains nothing by that: what it could have Talaria
//! remove, it can remove itself. So the notes here are not a defence against a forger. They keep
//! Talaria from removing what a person or a check put in this place. What they do not show to be
//! this folder stays, and a link is never followed, whatever they say.

use super::{
    join::{look, told},
    merge::{JoinFolder, Unchanged, changing, done, holds_exactly},
    *,
};
use crate::{
    join::mark::{GRACE, Mark, start_of},
    untrusted_file::{InTheWay, in_the_way, open_own, open_read_only},
};
use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io::{self, Read as _},
    time::{Duration, Instant},
};

/// What only the person's own folders and Talaria have, and nothing that the files depend on.
const NOT_BORROWED: [&str; 5] = [
    "refs/stash",
    "refs/bisect/",
    "refs/rewritten/",
    "refs/worktree/",
    "refs/talaria/",
];
/// What the person set for the place of the project and is not for another repository: where the
/// project and its hooks are, and what Git reads only in a repository's own file. A filter in that
/// file counts as one that an agent wrote, and would switch off the person's own of that name.
const NOT_GIVEN: [&str; 9] = [
    "include.",
    "includeif.",
    "extensions.",
    "filter.",
    "hook.",
    "core.bare",
    "core.hookspath",
    "core.repositoryformatversion",
    "core.worktree",
];
/// The file in the folder's `.git` with the random label that is also noted beside the folder.
const LABEL: &str = "talaria-check";
/// How many names are tried when the folders before cannot be used.
const NAMES: usize = 50;

/// Where the process group of a check is noted. It is empty until the check has one.
pub(crate) struct GroupNote {
    path: PathBuf,
    file: File,
}
impl GroupNote {
    pub fn write(mut self, group: u32) -> Result<(), String> {
        let start = start_of(group).unwrap_or_default();
        self.file
            .write_all(format!("{group} {start}").as_bytes())
            .map_err(|e| format!("{}: {e}", self.path.display()))
    }
}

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
        // The number is only there when Talaria was killed during that check.
        let files = fs::read_dir(place).into_iter().flatten().flatten();
        for file in files.map(|file| file.path()) {
            if file.extension() == Some("group".as_ref()) {
                let noted = note_in(&file).unwrap_or_default();
                if let Some((id, start)) = noted.split_once(' ')
                    && let Ok(id) = id.parse()
                {
                    mark.end_rest(id, start);
                }
                let _ = fs::remove_file(file);
            }
        }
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

    /// The check has ended, and nobody waits for what it may have left behind.
    pub fn let_go(&mut self) {
        if let Some(held) = self.held.take() {
            // The system gives the number to another process sooner or later.
            let _ = fs::remove_file(self.beside("group"));
            let _ = held.unlock();
        }
    }

    /// The folder by its first, second, … name.
    fn called(&self, number: usize) -> PathBuf {
        self.place.join(match number {
            1 => self.name.clone(),
            _ => format!("{}-{number}", self.name),
        })
    }

    /// Go to the folder that was made last, when that was not now.
    pub fn find(&mut self) {
        for number in (1..=NAMES).rev() {
            self.path = self.called(number);
            if self.is_noted() {
                return;
            }
        }
    }

    /// Make the folder new, with all files of `commit` checked out on no branch. If the usual one
    /// cannot go, or may be somebody else's, or something is still at work there, another one is
    /// made beside it.
    pub fn make(&mut self, commit: &str) -> Result<(), Unchanged> {
        self.let_go();
        let mut why = None;
        for number in 1..=NAMES {
            self.path = self.called(number);
            let free = self.take().and_then(|held| {
                self.remove().map_err(|why| self.doubted(why))?;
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
        let mut why = None;
        if self.is_noted()
            && let Ok(held) = self.take()
        {
            self.held = Some(held);
            let index = self.beside("index");
            why = match self.goes_to(commit) {
                Ok(()) if holds_exactly(&self.path, commit, &index) => return Ok(false),
                Ok(()) => Some("its files were not those of the commit".into()),
                Err(Unchanged::InTheWay(found)) => Some(found.to_string()),
                Err(Unchanged::Failed(why)) => Some(why),
            };
        }
        self.make(commit)?;
        let why = why.map(|why| format!("it builds from nothing, because {why}"));
        self.note = self.note.take().or(why);
        Ok(true)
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
        fs::rename(git.join("index"), &index)
            .map_err(|e| format!("its index cannot be used again: {e}"))?;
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
        // Free, unless what a killed Talaria started is still there and could not be found.
        let until = Instant::now() + GRACE;
        while held.try_lock().is_err() {
            if Instant::now() >= until {
                return Err(format!(
                    "something that an earlier check started is still at work in {}",
                    self.path.display()
                )
                .into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(held)
    }

    /// The note that gets the process group of the check that starts here next. It has to be there
    /// before: a check that runs can put something else in the place of any folder above it.
    pub fn group_note(&self) -> Result<GroupNote, String> {
        let path = self.beside("group");
        match self.new_file("group") {
            Ok(file) => Ok(GroupNote { path, file }),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Write a file beside the folder.
    fn note_down(&self, what: &str, text: &str) -> io::Result<()> {
        self.new_file(what)?.write_all(text.as_bytes())
    }

    /// A new file beside the folder. A check can have put a link to another file in its place.
    fn new_file(&self, what: &str) -> io::Result<File> {
        let path = self.beside(what);
        match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => File::create_new(path),
        }
    }

    /// A file of its own beside the folder.
    fn beside(&self, what: &str) -> PathBuf {
        self.path.with_extension(what)
    }

    /// Refuse unless nothing is there, or the folder that was made here.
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

    /// Whether this is the folder that was made here: the same one, or a copy of it. After a restart
    /// the disk can have another number, and a copy is another folder with the same label.
    fn is_noted(&self) -> bool {
        let noted = note_in(&self.beside("made")).unwrap_or_default();
        let (folder, label) = noted.split_once('\n').unwrap_or((&noted, ""));
        let is_same = identity_of(&self.path).is_some_and(|this| this == folder);
        let is_copy = || note_in(&self.path.join(".git").join(LABEL)).is_some_and(|it| it == label);
        is_same || (!label.is_empty() && is_copy())
    }

    /// A folder that is not shown to be this one can hold somebody's work. It is no reason to stop,
    /// as another name will do. A link or a file is: it was put there on purpose.
    fn doubted(&self, why: Unchanged) -> Unchanged {
        match why {
            Unchanged::InTheWay(found) if matches!(in_the_way(&self.path, true), Ok(None)) => {
                Unchanged::Failed(format!(
                    "{} is {}. Nothing there was removed. If you need nothing in it, delete it yourself",
                    found.path.display(),
                    found.what
                ))
            }
            why => why,
        }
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
        self.sign("").map_err(failed)?;
        self.init()?;
        let args = ["checkout", "--quiet", "--force", "--detach", commit];
        self.git(path, &args)
            .map_err(|e| format!("cannot make the folder of the check: {e}"))?;
        Ok(())
    }

    /// Note which folder this is.
    fn sign(&self, label: &str) -> io::Result<()> {
        let identity = identity_of(&self.path).unwrap_or_default();
        self.note_down("made", &format!("{identity}\n{label}"))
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
        let mut label = [0; 16];
        getrandom::fill(&mut label).map_err(|e| failed(e.into()))?;
        let label = hex::encode(label);
        fs::write(git.join(LABEL), &label).map_err(failed)?;
        self.sign(&label).map_err(failed)?;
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
        let begun = fs::read_to_string(&config).map_err(failed)?;
        let settings = self.settings(&common)?;
        fs::write(&config, format!("{begun}{settings}")).map_err(failed)?;
        // What is missing is only seen when the rest is there. The project's own settings count
        // more, so they come behind it.
        let given = self.set_for_the_place()?;
        fs::write(&config, format!("{begun}{given}{settings}")).map_err(failed)?;
        Ok(())
    }

    /// What the person set for the place of the project, with `[includeIf "gitdir:…"]`, and Git
    /// does not find from here.
    fn set_for_the_place(&self) -> Result<String, String> {
        let here = persons(&self.path)?;
        let known: HashSet<&str> = here.iter().map(|set| &*set.file).collect();
        let mut names = HashSet::new();
        let mut text = String::new();
        for set in persons(self.repo)? {
            let is_other = |start: &&str| set.name.starts_with(start);
            // What the person set after that for everywhere still counts more.
            let is_missing = !known.contains(&*set.file) || names.contains(&set.name);
            if is_missing && !NOT_GIVEN.iter().any(is_other) {
                text.push_str(&set.line());
                names.insert(set.name);
            }
        }
        Ok(text)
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
        // A part of a split index would be in another file.
        text.push_str("\tsplitIndex = false\n");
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

/// One of the person's own settings, which are for all repositories or for some places.
struct Set {
    file: String,
    name: String,
    /// It can be there without one.
    value: Option<String>,
}
impl Set {
    fn line(&self) -> String {
        let (section, rest) = self.name.split_once('.').unwrap_or_default();
        let (part, name) = rest.rsplit_once('.').unwrap_or(("", rest));
        let part = match part.replace('\\', r"\\").replace('"', "\\\"") {
            part if part.is_empty() => part,
            part => format!(" \"{part}\""),
        };
        let value = self.value.as_deref().map(value);
        let value = value.map_or_else(String::new, |value| format!(" = {value}"));
        format!("[{section}{part}]\n\t{name}{value}\n")
    }
}

/// The person's own settings that Git finds at `at`, in the order in which it reads them.
fn persons(at: &Path) -> Result<Vec<Set>, String> {
    let all = ["--show-scope", "--show-origin", "--includes", "--null"];
    let all = told(at, &[&["config"], &all[..], &["--list"]].concat())?;
    let all: Vec<&str> = all.split('\0').collect();
    let persons = all.as_chunks().0.iter().filter_map(|[scope, file, set]| {
        let (name, value) = match set.split_once('\n') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (*set, None),
        };
        matches!(*scope, "global" | "system").then(|| Set {
            file: (*file).to_owned(),
            name: name.to_owned(),
            value,
        })
    });
    Ok(persons.collect())
}

/// What a small file of Talaria's own says. A check can have put anything in its place.
fn note_in(path: &Path) -> Option<String> {
    let mut text = String::new();
    let file = open_read_only(path).ok()?;
    file.take(1 << 12).read_to_string(&mut text).ok()?;
    Some(text)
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

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{
        os::unix::process::CommandExt,
        process::{Child, Stdio},
    };

    struct Fixture {
        _temp: tempfile::TempDir,
        repo: PathBuf,
        place: PathBuf,
        lock: File,
        commit: String,
    }
    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let root = canonical(temp.path()).unwrap();
            let (repo, place) = (root.join("repo"), root.join("records"));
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
            Self {
                lock: File::create(place.join("lock")).unwrap(),
                _temp: temp,
                repo,
                place,
                commit,
            }
        }
        /// The folder made new, and why it is not the usual one.
        fn made(&self) -> (CheckFolder<'_>, Option<String>) {
            let mut folder = CheckFolder::new(&self.repo, &self.place, "checkout", &self.lock);
            folder.make(&self.commit).unwrap();
            let note = folder.note().map(str::to_owned);
            (folder, note)
        }
    }
    /// Let go as a killed Talaria does: what the check started keeps the lock, and the note stays.
    fn killed(folder: CheckFolder<'_>) {
        let (path, held) = (folder.beside("group"), folder.held().try_clone().unwrap());
        let noted = fs::read(&path).unwrap();
        drop(folder);
        held.try_lock().unwrap();
        fs::write(path, noted).unwrap();
    }
    fn waits(folder: &CheckFolder<'_>) -> Command {
        let mut command = Command::new("sleep");
        let held = folder.held().try_clone().unwrap();
        command.arg("60").env_clear().process_group(0).stdin(held);
        command
    }
    fn has_ended(child: &mut Child) -> bool {
        let ended = child.try_wait().unwrap().is_some();
        let _ = child.kill();
        let _ = child.wait();
        ended
    }

    /// The group and what is at work in the folder, although neither shows the mark of the check.
    #[test]
    fn what_the_check_of_a_killed_talaria_left_behind_is_ended() {
        let f = Fixture::new();
        let (folder, _) = f.made();
        let mut first = waits(&folder).spawn().unwrap();
        folder.group_note().unwrap().write(first.id()).unwrap();
        let ready = f.place.join("ready");
        let server = "$0 = \"server: ready\"; open(F, \">../ready\"); close(F); sleep 60";
        let (name, mark) = folder.mark().variable();
        let mut server = Command::new("perl")
            .args(["-e", server])
            .env(name, mark)
            .current_dir(folder.path())
            .stdin(Stdio::null())
            .process_group(0)
            .spawn()
            .unwrap();
        while !ready.exists() {
            std::thread::sleep(Duration::from_millis(10));
        }
        killed(folder);
        let (folder, note) = f.made();
        let ended = [&mut first, &mut server].map(has_ended);
        assert_eq!((ended, note), ([true, true], None));
        assert_eq!(folder.path(), f.place.join("checkout"));
    }

    /// A check is quick, and it is code that agents wrote.
    #[test]
    fn the_group_is_noted_although_the_check_has_put_another_folder_in_the_place() {
        let f = Fixture::new();
        let (folder, _) = f.made();
        let note = folder.group_note().unwrap();
        let [old, others] = ["old", "others"].map(|name| f.place.with_file_name(name));
        fs::rename(&f.place, &old).unwrap();
        fs::create_dir(&others).unwrap();
        std::os::unix::fs::symlink(&others, &f.place).unwrap();
        note.write(std::process::id()).unwrap();
        let noted = fs::read_to_string(old.join("checkout.group")).unwrap();
        let own = format!("{} ", std::process::id());
        assert!(noted.starts_with(&own), "{noted}");
        assert_eq!(fs::read_dir(&others).unwrap().count(), 0);
    }

    /// Something else holds the folder, and the noted number is that of a process no check started:
    /// the system gives each number again after a while.
    #[test]
    fn a_group_that_is_not_shown_to_be_the_checks_is_not_ended() {
        let f = Fixture::new();
        let (folder, _) = f.made();
        let own = std::process::id();
        folder.group_note().unwrap().write(own).unwrap();
        let noted = fs::read_to_string(folder.beside("group")).unwrap();
        let start = noted.split_once(' ').map_or("", |(_, start)| start);
        let mut at_work = waits(&folder).spawn().unwrap();
        let group = folder.beside("group");
        killed(folder);
        // As an earlier version noted it, and with the start of another process.
        for start in ["", &format!(" {start}")] {
            let mut other = Command::new("sleep");
            let mut other = other.arg("60").process_group(0).spawn().unwrap();
            fs::write(&group, format!("{}{start}", other.id())).unwrap();
            let (folder, note) = f.made();
            assert!(!has_ended(&mut other), "ended for the number and {start:?}");
            assert_eq!(folder.path(), f.place.join("checkout-2"));
            assert!(note.unwrap().contains("still at work"));
        }
        assert!(!has_ended(&mut at_work));
    }
}
