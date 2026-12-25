//! Removing the worktree of an agent that changed nothing in it.
//!
//! The rules, the way out of reach and the second look are those of a prune. A prune is asked for
//! by a person who knows the run. This runs by itself, so here every trace of work keeps the
//! folder. It also removes at one moment only, when the agent's turn has just ended: later nobody
//! knows who else went on in the folder.

use super::{
    manage::{CleanupAction, IgnoredEntry, Moment, Rule, WorktreeReport, aside},
    unseen::overlooked,
    *,
};
use crate::{engine::CallId, runner::leftover::changed_files};

/// The ending of the mark beside a worktree that was removed because nobody had changed anything
/// in it. It stays when the folder, the branch and the record are gone.
pub(crate) const UNTOUCHED: &str = "untouched";
/// The ending of the mark beside a worktree that Git is about to delete. It holds what the
/// folder's `.git` file does, and it becomes the other mark once everything is gone.
pub(super) const BEGUN: &str = "deleting";

/// Write a file that is not there yet. A link in its place is not followed.
fn write_new(file: &Path, text: &[u8]) -> Result<(), String> {
    fs::File::create_new(file)
        .and_then(|mut file| file.write_all(text))
        .map_err(|e| format!("cannot write {}: {e}", file.display()))
}

/// Note that Git is about to delete this folder, which was set aside at `held`.
pub(super) fn begin(folder: &Path, held: &Path) -> Result<(), String> {
    let link = fs::read(held.join(".git")).map_err(|e| e.to_string())?;
    let mark = folder.with_extension(BEGUN);
    let _ = fs::remove_file(&mark);
    write_new(&mark, &link)
}

impl GitWorktrees {
    fn folder_of(&self, call: &CallId) -> PathBuf {
        let name = format!("{}-{}", call.digest, call.occurrence);
        self.directory().join(name)
    }

    /// Remove the worktree of this call and its branch, or say why they stay. `observe` is called
    /// with the folder at each [`Moment`].
    pub(crate) fn remove_untouched_and(
        &self,
        call: &CallId,
        observe: &mut dyn FnMut(Moment, &Path),
    ) -> Result<(), String> {
        let folder = self.folder_of(call);
        match changed_files(&self.agent_folder(&folder)?) {
            Some(0) => {}
            Some(_) => return Err("it has uncommitted changes".into()),
            None => return Err("Git cannot tell whether it has uncommitted changes".into()),
        }
        self.judge(call, false, observe)?;
        // `workflow join` believes this mark, so it is there only now.
        fs::rename(
            folder.with_extension(BEGUN),
            folder.with_extension(UNTOUCHED),
        )
        .map_err(|e| format!("it is gone, but that could not be noted: {e}"))
    }

    /// Why the worktree of a call that is over is still there when the run ends. Nothing is
    /// deleted. A folder that is not in its place is put back when a removal was killed and left
    /// it aside. Then this says only why it could not be put back.
    pub(crate) fn why_it_stays(&self, call: &CallId) -> Option<String> {
        if present(&self.folder_of(call)) {
            let kept = self.judge(call, true, &mut |_, _| {}).err();
            return kept.or_else(|| Some("unchanged, but not removed when its turn ended".into()));
        }
        let mut state = self.lock();
        let restored = self.repo(&mut state).and_then(|repo| {
            let side = self.record_of(&repo, call)?;
            self.restore(&repo, &self.folder_of(call), &side.branch)
        });
        restored.err()
    }

    /// The record of this call's worktree.
    fn record_of(&self, repo: &Path, call: &CallId) -> Result<Sidecar, String> {
        let file = self.folder_of(call).with_extension("json");
        Sidecar::read(&file)
            .ok()
            .filter(|side| self.valid_sidecar(side, &file, repo))
            .ok_or_else(|| "its record cannot be used".into())
    }

    /// Remove a worktree without any trace of work, or only say whether one could be removed.
    fn judge(
        &self,
        call: &CallId,
        dry_run: bool,
        observe: &mut dyn FnMut(Moment, &Path),
    ) -> Result<(), String> {
        let mut state = self.lock();
        let repo = self.repo(&mut state)?;
        let side = self.record_of(&repo, call)?;
        let file = self.folder_of(call).with_extension("json");
        let examined = self.examine(&repo, &self.worktrees_root()?, &side);
        let entry = self.settle(&repo, &file, examined, Rule::Untouched, dry_run, observe);
        match entry.action {
            CleanupAction::Removed | CleanupAction::WouldRemove => Ok(()),
            _ => Err(entry.reasons.join("; ")),
        }
    }

    /// Put a folder back that a removal set aside before the runner was killed.
    fn restore(&self, repo: &Path, folder: &Path, branch: &str) -> Result<(), String> {
        let held = aside(folder);
        let is_folder = held.symlink_metadata().is_ok_and(|held| held.is_dir());
        if let Some(link) = fs::read(folder.with_extension(BEGUN))
            .ok()
            .filter(|_| is_folder)
        {
            // Git may have deleted a part of it. The index still names that part.
            let git = held.join(".git");
            if !present(&git) {
                write_new(&git, &link)?;
            }
            if self.owns_folder(&held, repo, branch) {
                // This writes over no file, and fails when one is there that was changed.
                let args = ["checkout-index", "--all"].map(OsStr::new);
                checked(&held, &args).map_err(|e| {
                    format!(
                        "a removal that did not finish left its folder at {}, and Git cannot restore what is missing there: {e}",
                        held.display()
                    )
                })?;
            }
        }
        self.put_back(repo, folder, branch, false)
            .map_or(Ok(()), Err)
    }
}

/// The first trace of work that a prune does not ask about. A question that Git cannot answer
/// counts as one.
pub(super) fn trace(
    folder: &Path,
    report: &WorktreeReport,
    ignored: &[IgnoredEntry],
) -> Option<String> {
    let base = report.base_commit.as_str();
    if report.branch_tip.as_deref().is_some_and(|tip| tip != base) {
        return Some("its branch is not on the commit it started from".into());
    }
    if let Some(saved) = report.saved.first() {
        return Some(format!("branch {} holds saved work", saved.branch));
    }
    if !present(folder) {
        return Some("its folder is gone".into());
    }
    if let Some(entry) = ignored.iter().find(|entry| !entry.holds_no_work()) {
        return Some(format!("{} may hold work", entry.path));
    }
    in_git(folder, &report.branch, base)
        .unwrap_or_else(|e| Some(format!("cannot tell whether an agent worked in it: {e}")))
}

/// What Git's own data tells about work in this folder.
fn in_git(folder: &Path, branch: &str, base: &str) -> Result<Option<String>, String> {
    let data = git_data(folder)?;
    for entry in fs::read_dir(&data).map_err(|e| e.to_string())? {
        let name = entry.map_err(|e| e.to_string())?.file_name();
        if Path::new(&name).extension() == Some(OsStr::new("lock")) {
            return Ok(Some(format!("Git holds {} in it", name.display())));
        }
    }
    // Git makes a folder with entries like these. Everything else that moves or switches it
    // leaves other words or another commit.
    let log = |file: PathBuf| fs::read(file).map(|log| String::from_utf8_lossy(&log).into_owned());
    let moves = log(data.join("logs/HEAD"))
        .map_err(|e| format!("no log of what it had checked out: {e}"))?;
    let made = |line: &str| {
        let (entry, action) = line.split_once('\t').unwrap_or((line, ""));
        let mut commits = entry.split(' ').take(2);
        commits.all(|id| id == base || id.bytes().all(|b| b == b'0'))
            && (action.is_empty() || action.starts_with("reset: moving to "))
    };
    if moves.is_empty() || !moves.lines().all(made) {
        return Ok(Some("it was on another commit or branch in between".into()));
    }
    // A stash belongs to the repository, and names the branch it was made on.
    match log(GitWorktrees::common(folder)?.join("logs/refs/stash")) {
        Ok(stashes) if stashes.contains(&format!("{branch}: ")) => {
            return Ok(Some("a stash was made in it".into()));
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => {}
    }
    Ok((!overlooked(folder)?.is_empty())
        .then(|| "Git was told to overlook changes to some of its files".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hermes::WorktreeProvider;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    fn git(folder: &Path, args: &[&str]) -> String {
        let identity = ["-c", "user.name=T", "-c", "user.email=t@example.invalid"];
        let args: Vec<&OsStr> = identity.iter().chain(args).map(OsStr::new).collect();
        text(folder, &args).unwrap_or_else(|e| panic!("git {args:?}: {e}"))
    }
    /// A new commit on this one, with the files of the checkout and on no branch.
    fn commit_of(repo: &Path, parent: &str) -> String {
        let tree = git(repo, &["rev-parse", "HEAD^{tree}"]);
        git(repo, &["commit-tree", "-m", "work", "-p", parent, &tree])
    }
    fn write(folder: &Path, name: &str, text: &str) {
        let file = folder.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    /// A repository with two commits, a link that leads out of it and one worktree of a run.
    struct Fixture {
        temp: tempfile::TempDir,
        repo: PathBuf,
        provider: GitWorktrees,
        tree: PathBuf,
    }
    fn call() -> CallId {
        CallId {
            digest: "a".repeat(64),
            occurrence: 0,
        }
    }
    fn fixture() -> Fixture {
        let temp = tempfile::tempdir().unwrap();
        let root = canonical(temp.path()).unwrap();
        let repo = root.join("repo");
        write(&root, "outside/precious.txt", "mine");
        write(&repo, "first.txt", "1");
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "first"]);
        write(&repo, ".gitignore", "target\nbuild\n.env\n");
        write(&repo, "Cargo.toml", "");
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("outside"), repo.join("shared")).unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "second"]);
        fs::create_dir(root.join("run1")).unwrap();
        let provider = GitWorktrees::new(root.join("run1"), repo.clone(), "run1".into());
        let tree = provider.for_call(&call().digest, 0).unwrap();
        Fixture {
            temp,
            repo,
            provider,
            tree,
        }
    }
    impl Fixture {
        fn remove(&self) -> Result<(), String> {
            self.provider.remove_untouched(&call())
        }
        fn remove_and(&self, at: &mut dyn FnMut(Moment, &Path)) -> Result<(), String> {
            self.provider.remove_untouched_and(&call(), at)
        }
        /// Remove the worktree with a runner that is killed at this moment, after `last`.
        fn killed_at(&self, when: Moment, last: &dyn Fn(&Path)) {
            let end = catch_unwind(AssertUnwindSafe(|| {
                self.remove_and(&mut |moment, folder| {
                    if moment == when {
                        last(folder);
                        panic!("killed");
                    }
                })
            }));
            assert!(end.is_err(), "it never came to {when:?}: {end:?}");
        }
        fn name(&self) -> String {
            format!("{}-0", call().digest)
        }
        fn branch(&self) -> String {
            format!("talaria/wf/run1/{}", self.name())
        }
        fn outside(&self) -> String {
            fs::read_to_string(self.temp.path().join("outside/precious.txt")).unwrap()
        }
        /// What is left in the run's worktrees folder, by the end of the names, and the branches.
        fn left(&self) -> (Vec<String>, String) {
            let names = fs::read_dir(self.temp.path().join("run1/worktrees")).unwrap();
            let mut names: Vec<String> = names
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .map(|name| name.replace(&call().digest, "a"))
                .collect();
            names.sort();
            let refs = ["for-each-ref", "--format=%(refname:short)", "refs/heads"];
            let branches = git(&self.repo, &refs).replace(&call().digest, "a");
            (names, branches)
        }
        fn is_gone(&self) {
            let (names, branches) = self.left();
            assert_eq!(
                (names, branches.as_str()),
                (vec!["a-0.untouched".into()], "main")
            );
            let known = git(&self.repo, &["worktree", "list", "--porcelain"]);
            assert_eq!(known.matches("worktree ").count(), 1, "{known}");
            assert_eq!(self.outside(), "mine");
        }
        fn is_kept(&self) {
            let (names, branches) = self.left();
            assert_eq!(names, ["a-0", "a-0.json"], "{branches}");
            assert!(branches.contains("talaria/wf/run1/a-0"), "{branches}");
            assert!(self.provider.is_registered(&self.tree));
            assert_eq!(self.outside(), "mine");
        }
    }
    impl GitWorktrees {
        fn is_registered(&self, folder: &Path) -> bool {
            Self::registered(&self.source_cwd, folder).unwrap()
        }
    }

    #[test]
    fn a_folder_nobody_changed_goes_with_its_branch() {
        let f = fixture();
        // A reset to the commit the folder is on changes nothing, whatever it is called.
        let start = git(&f.repo, &["rev-parse", "HEAD"]);
        git(&f.tree, &["reset", "-q", "--soft", &start]);
        assert_eq!(f.remove(), Ok(()));
        f.is_gone();
        f.provider.why_it_stays(&call());
        f.is_gone();
    }

    #[test]
    fn build_output_goes_too_and_no_link_is_followed() {
        let f = fixture();
        write(&f.tree, "target/CACHEDIR.TAG", "");
        write(&f.tree, "target/debug/a.o", "");
        #[cfg(unix)]
        for link in ["target/out", "target/debug/out"] {
            let outside = f.temp.path().join("outside");
            std::os::unix::fs::symlink(outside, f.tree.join(link)).unwrap();
        }
        #[cfg(unix)]
        assert!(f.tree.join("shared/precious.txt").exists());
        assert_eq!(f.remove(), Ok(()));
        f.is_gone();
    }

    /// An agent can also write beside its folder.
    #[cfg(unix)]
    #[test]
    fn a_mark_is_not_written_through_a_link() {
        for mark in [UNTOUCHED, BEGUN] {
            let f = fixture();
            let outside = f.temp.path().join("outside/precious.txt");
            std::os::unix::fs::symlink(outside, f.tree.with_extension(mark)).unwrap();
            assert_eq!(f.remove(), Ok(()));
            f.is_gone();
        }
    }

    #[test]
    fn whatever_an_agent_left_keeps_the_folder_and_its_branch() {
        type Change = fn(&Fixture);
        fn commit(f: &Fixture) {
            write(&f.tree, "work.txt", "1");
            git(&f.tree, &["add", "."]);
            git(&f.tree, &["commit", "-q", "-m", "work"]);
        }
        let cases: &[(&str, Change, &str)] = &[
            ("a commit", commit, "1 commit not contained in"),
            (
                "a commit that was taken back",
                |f| {
                    commit(f);
                    git(&f.tree, &["reset", "-q", "--hard", "HEAD~1"]);
                },
                "on another commit or branch in between",
            ),
            (
                "a commit it was reset to and back",
                |f| {
                    let work = commit_of(&f.repo, "HEAD");
                    git(&f.tree, &["reset", "-q", "--soft", &work]);
                    git(&f.tree, &["reset", "-q", "--soft", "HEAD~1"]);
                },
                "on another commit or branch in between",
            ),
            (
                "a commit it was reset to, and its branch put back from outside",
                |f| {
                    let start = git(&f.repo, &["rev-parse", "HEAD"]);
                    let work = commit_of(&f.repo, "HEAD");
                    git(&f.tree, &["reset", "-q", "--soft", &work]);
                    let branch = format!("refs/heads/{}", f.branch());
                    git(&f.repo, &["update-ref", &branch, &start]);
                },
                "on another commit or branch in between",
            ),
            (
                "a stash from another branch",
                |f| {
                    git(&f.tree, &["checkout", "-q", "-b", "mine"]);
                    write(&f.tree, "first.txt", "2");
                    git(&f.tree, &["stash", "push", "-q"]);
                    git(&f.tree, &["checkout", "-q", &f.branch()]);
                },
                "on another commit or branch in between",
            ),
            (
                "a commit the source checkout has by now",
                |f| {
                    commit(f);
                    git(&f.repo, &["merge", "-q", "--ff-only", &f.branch()]);
                },
                "not on the commit it started from",
            ),
            (
                "a changed file",
                |f| write(&f.tree, "first.txt", "2"),
                "uncommitted changes",
            ),
            (
                "a staged file",
                |f| {
                    write(&f.tree, "first.txt", "2");
                    git(&f.tree, &["add", "."]);
                    write(&f.tree, "first.txt", "1");
                },
                "uncommitted changes",
            ),
            (
                "a new file",
                |f| write(&f.tree, "notes/new.txt", "1"),
                "uncommitted changes",
            ),
            (
                "an ignored file",
                |f| write(&f.tree, ".env", "KEY=1"),
                "1 ignored file or folder",
            ),
            (
                "a folder that only looks like build output",
                |f| write(&f.tree, "target/thesis.txt", "1"),
                "1 ignored file or folder",
            ),
            (
                "a folder that people also use for work of their own",
                |f| write(&f.tree, "build/thesis.txt", "1"),
                "build/ may hold work",
            ),
            (
                "an older commit",
                |f| drop(git(&f.tree, &["reset", "-q", "--hard", "HEAD~1"])),
                "not on the commit it started from",
            ),
            (
                "another branch",
                |f| drop(git(&f.tree, &["checkout", "-q", "-b", "mine"])),
                "branch mine checked out",
            ),
            (
                "no branch",
                |f| drop(git(&f.tree, &["checkout", "-q", "--detach"])),
                "does not have the branch the run made for it",
            ),
            (
                "a stash",
                |f| {
                    write(&f.tree, "first.txt", "2");
                    git(&f.tree, &["stash", "push", "-q", "-m", "later"]);
                },
                "a stash",
            ),
            (
                "a bisect",
                |f| drop(git(&f.tree, &["bisect", "start"])),
                "a bisect",
            ),
            (
                "a merge",
                |f| {
                    let other = commit_of(&f.repo, "HEAD~1");
                    git(&f.tree, &["merge", "-q", "--no-commit", "--no-ff", &other]);
                },
                "a merge",
            ),
            (
                "a worktree Git was told to keep",
                |f| {
                    let tree = f.tree.to_str().unwrap();
                    git(&f.repo, &["worktree", "lock", "--reason", "mine", tree]);
                },
                "locked",
            ),
            (
                "Git at work",
                |f| {
                    let data = git(&f.tree, &["rev-parse", "--absolute-git-dir"]);
                    fs::write(Path::new(&data).join("index.lock"), "").unwrap();
                },
                "index.lock",
            ),
            (
                "a change Git was told to overlook",
                |f| {
                    git(
                        &f.tree,
                        &["update-index", "--assume-unchanged", "first.txt"],
                    );
                    write(&f.tree, "first.txt", "2");
                },
                "overlook",
            ),
            (
                "a sparse checkout",
                |f| {
                    drop(git(
                        &f.tree,
                        &["sparse-checkout", "set", "--no-cone", "build"],
                    ))
                },
                "overlook",
            ),
            (
                "a ref that only the folder has",
                |f| drop(git(&f.tree, &["update-ref", "refs/worktree/mine", "HEAD"])),
                "refs that only this folder has",
            ),
            (
                "another worktree in its build output",
                |f| {
                    write(&f.tree, "target/CACHEDIR.TAG", "");
                    git(
                        &f.tree,
                        &["worktree", "add", "-q", "--detach", "target/old"],
                    );
                },
                "another repository or worktree in it",
            ),
            (
                "a branch with saved work",
                |f| drop(git(&f.repo, &["branch", &format!("{}-saved", f.branch())])),
                "saved",
            ),
            (
                "a submodule",
                |f| {
                    let head = git(&f.repo, &["rev-parse", "HEAD"]);
                    let entry = format!("160000,{head},library");
                    git(&f.tree, &["update-index", "--add", "--cacheinfo", &entry]);
                },
                "uncommitted changes",
            ),
            (
                "an index Git cannot read",
                |f| {
                    let data = git(&f.tree, &["rev-parse", "--absolute-git-dir"]);
                    fs::write(Path::new(&data).join("index"), "broken").unwrap();
                },
                "cannot tell",
            ),
            (
                "a source checkout that left the commit",
                |f| drop(git(&f.repo, &["reset", "-q", "--hard", "HEAD~1"])),
                "1 commit not contained in",
            ),
        ];
        for (what, change, why) in cases {
            let f = fixture();
            change(&f);
            let kept = f.remove().expect_err(what);
            assert!(kept.contains(why), "{what}: {kept}");
            f.is_kept();
            // The end of the run knows it too. Only a lock is noticed by nobody but the removal.
            let kept = f.provider.why_it_stays(&call()).unwrap();
            let locked = *what == "a worktree Git was told to keep";
            assert_eq!(kept.contains("unchanged"), locked, "{what}: {kept}");
        }
    }

    /// `git status` says nothing of a file in the folder of a submodule that is not set up, and
    /// `git worktree remove` deletes it.
    #[test]
    fn a_submodule_stays_when_it_can_hold_something() {
        let f = fixture();
        let head = git(&f.repo, &["rev-parse", "HEAD"]);
        let entry = format!("160000,{head},library");
        git(&f.repo, &["update-index", "--add", "--cacheinfo", &entry]);
        git(&f.repo, &["commit", "-q", "-m", "library"]);
        type Change = fn(&Path);
        let cases: &[(u32, Change, Option<&str>)] = &[
            (1, |_| {}, None),
            (
                2,
                |tree| write(tree, "library/new.txt", "1"),
                Some("a submodule"),
            ),
            // Setting a submodule up keeps its repository here, and Git itself refuses then.
            (
                3,
                |tree| {
                    let data = git(tree, &["rev-parse", "--absolute-git-dir"]);
                    fs::create_dir(Path::new(&data).join("modules")).unwrap();
                },
                Some("submodules cannot be moved"),
            ),
        ];
        for (occurrence, change, why) in cases {
            let tree = f.provider.for_call(&call().digest, *occurrence).unwrap();
            change(&tree);
            let other = CallId {
                occurrence: *occurrence,
                ..call()
            };
            let removed = f.provider.remove_untouched(&other);
            match why {
                None => assert_eq!((removed, tree.exists()), (Ok(()), false)),
                Some(why) => {
                    let kept = removed.expect_err(why);
                    assert!(kept.contains(why), "{kept}");
                    assert!(f.provider.is_registered(&tree) && tree.join("library").exists());
                }
            }
        }
    }

    /// A link that leads out of the folder, in each place where one can be.
    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_folder_is_never_followed() {
        use std::os::unix::fs::symlink;
        type Change = fn(&Fixture, &Path);
        let cases: &[(&str, Change)] = &[
            ("uncommitted", |f, outside| {
                symlink(outside, f.tree.join("new")).unwrap();
            }),
            ("committed", |f, outside| {
                symlink(outside, f.tree.join("new")).unwrap();
                git(&f.tree, &["add", "."]);
                git(&f.tree, &["commit", "-q", "-m", "link"]);
            }),
            ("called like build output", |f, outside| {
                fs::write(outside.join("CACHEDIR.TAG"), "").unwrap();
                symlink(outside, f.tree.join("target")).unwrap();
            }),
            ("in the place of the folder", |f, outside| {
                let away = f.temp.path().join("away");
                fs::rename(&f.tree, &away).unwrap();
                fs::write(outside.join(".git"), fs::read(away.join(".git")).unwrap()).unwrap();
                symlink(outside, &f.tree).unwrap();
            }),
        ];
        for (what, change) in cases {
            let f = fixture();
            let outside = f.temp.path().join("outside");
            change(&f, &outside);
            let kept = f.remove().expect_err(what);
            assert!(f.tree.symlink_metadata().is_ok(), "{what}: {kept}");
            assert_eq!(f.outside(), "mine", "{what}: {kept}");
            assert!(f.left().1.contains("talaria/wf/run1/a-0"), "{what}: {kept}");
        }
    }

    #[test]
    fn what_is_written_during_the_removal_keeps_the_folder() {
        for (when, file) in [
            (Moment::Judged, "new.txt"),
            (Moment::Judged, ".env"),
            // Our last look is over, and Git itself refuses.
            (Moment::SetAside, "new.txt"),
        ] {
            let f = fixture();
            let kept = f.remove_and(&mut |moment, folder| {
                if moment == when {
                    write(folder, file, "late");
                }
            });
            assert!(kept.is_err(), "{when:?} {file}");
            f.is_kept();
            assert_eq!(fs::read_to_string(f.tree.join(file)).unwrap(), "late");
        }
        // The second look asks all that the first one did.
        let f = fixture();
        let kept = f.remove_and(&mut |moment, folder| {
            if moment == Moment::Judged {
                write(folder, "first.txt", "2");
                git(folder, &["stash", "push", "-q"]);
            }
        });
        assert!(kept.unwrap_err().contains("a stash"));
        f.is_kept();
    }

    /// The runner is killed, and somebody may have gone on in the folder since.
    #[test]
    fn after_a_kill_nothing_is_deleted_and_the_folder_is_put_back() {
        fn remove(f: &Fixture, held: &Path) {
            git(&f.repo, &["worktree", "remove", held.to_str().unwrap()]);
        }
        type Last = fn(&Fixture, &Path);
        let kills: &[(&str, Moment, Last, bool)] = &[
            (
                "before it changed anything",
                Moment::Judged,
                |_, _| {},
                true,
            ),
            (
                "before it noted that Git deletes the folder",
                Moment::SetAside,
                |f, _| fs::remove_file(f.tree.with_extension(BEGUN)).unwrap(),
                true,
            ),
            ("before the folder went", Moment::SetAside, |_, _| {}, true),
            (
                "before Git noted the folder's new place",
                Moment::SetAside,
                |f, held| {
                    let data = git(held, &["rev-parse", "--absolute-git-dir"]);
                    let old = format!("{}\n", f.tree.join(".git").display());
                    fs::write(Path::new(&data).join("gitdir"), old).unwrap();
                },
                true,
            ),
            (
                "when a part of the folder was gone",
                Moment::SetAside,
                |_, held| fs::remove_file(held.join("first.txt")).unwrap(),
                true,
            ),
            (
                "when that part had what makes it a worktree",
                Moment::SetAside,
                |_, held| {
                    for name in [".git", ".gitignore", "Cargo.toml"] {
                        fs::remove_file(held.join(name)).unwrap();
                    }
                },
                true,
            ),
            (
                "before Git forgot the folder",
                Moment::SetAside,
                |_, held| fs::remove_dir_all(held).unwrap(),
                false,
            ),
            ("before the branch went", Moment::SetAside, remove, false),
            (
                "before the record went",
                Moment::SetAside,
                |f, held| {
                    remove(f, held);
                    git(&f.repo, &["branch", "-q", "-d", &f.branch()]);
                },
                false,
            ),
        ];
        for (what, when, last, back) in kills {
            let f = fixture();
            f.killed_at(*when, &|held| last(&f, held));
            let there = f.tree.exists();
            let known = || {
                let worktrees = git(&f.repo, &["worktree", "list", "--porcelain"]);
                (worktrees.matches("worktree ").count(), f.left().1)
            };
            let before = known();
            let kept = f.provider.why_it_stays(&call());
            assert_eq!(kept.is_some(), there, "{what}: {kept:?}");
            assert_eq!(known(), before, "{what}");
            if *back {
                f.is_kept();
                assert_eq!(git(&f.tree, &["status", "--porcelain"]), "", "{what}");
                assert!(f.tree.join("Cargo.toml").exists());
                let kept = f.provider.why_it_stays(&call()).unwrap();
                assert!(kept.contains("unchanged"), "{what}: {kept}");
            } else {
                assert!(!f.tree.exists());
                assert!(!f.tree.with_extension(UNTOUCHED).exists(), "{what}");
                assert!(f.tree.with_extension("json").exists(), "{what}");
            }
        }
    }

    #[test]
    fn work_done_after_a_kill_is_kept() {
        type Change = fn(&Fixture, &Path);
        fn away(f: &Fixture, folder: &Path) -> PathBuf {
            let away = f.temp.path().join("away");
            fs::rename(folder, &away).unwrap();
            git(&away, &["checkout", "-q", "--detach"]);
            git(&away, &["commit", "-q", "--allow-empty", "-m", "work"]);
            away
        }
        /// The file that is there afterwards, and what is in it.
        type Found = (&'static str, &'static str);
        let cases: &[(&str, Moment, Change, Found, &str)] = &[
            (
                "a file in the folder that was set aside",
                Moment::SetAside,
                |_, held| write(held, ".env", "KEY=1"),
                ("run1/worktrees/a-0/.env", "KEY=1"),
                "1 ignored file or folder",
            ),
            (
                "a commit in it",
                Moment::SetAside,
                |_, held| {
                    write(held, "new.txt", "1");
                    git(held, &["add", "."]);
                    git(held, &["commit", "-q", "-m", "work"]);
                },
                ("run1/worktrees/a-0/new.txt", "1"),
                "1 commit not contained in",
            ),
            (
                "a change to a file that Git may have written half",
                Moment::SetAside,
                |_, held| write(held, "first.txt", "2"),
                ("run1/worktrees/.a-0.removing/first.txt", "2"),
                ".removing, and Git cannot restore",
            ),
            (
                "another branch",
                Moment::SetAside,
                |_, held| {
                    git(held, &["checkout", "-q", "-b", "mine"]);
                    write(held, "new.txt", "1");
                },
                ("run1/worktrees/.a-0.removing/new.txt", "1"),
                ".removing, and it is not",
            ),
            (
                "another folder in its place",
                Moment::SetAside,
                |f, held| {
                    fs::rename(held, f.temp.path().join("away")).unwrap();
                    write(held, "new.txt", "1");
                    fs::remove_file(f.tree.with_extension(BEGUN)).unwrap();
                },
                ("run1/worktrees/.a-0.removing/new.txt", "1"),
                ".removing, and it is not",
            ),
            #[cfg(unix)]
            (
                "a link to where it was moved",
                Moment::SetAside,
                |f, held| {
                    let away = away(f, held);
                    fs::remove_file(away.join(".gitignore")).unwrap();
                    std::os::unix::fs::symlink(away, held).unwrap();
                },
                ("away/first.txt", "1"),
                ".removing, and it is not",
            ),
            (
                "a commit where it was moved",
                Moment::SetAside,
                |f, held| drop(away(f, held)),
                ("away/first.txt", "1"),
                "",
            ),
            (
                "a commit where it was moved before the removal",
                Moment::Judged,
                |f, tree| drop(away(f, tree)),
                ("away/first.txt", "1"),
                "",
            ),
        ];
        for (what, when, change, (place, content), why) in cases {
            let f = fixture();
            f.killed_at(*when, &|_| {});
            let there = if *when == Moment::Judged {
                f.tree.clone()
            } else {
                aside(&f.tree)
            };
            change(&f, &there);
            let place = f.temp.path().join(place.replace("a-0", &f.name()));
            let once = f.provider.why_it_stays(&call());
            let kept = f.provider.why_it_stays(&call());
            assert!(once.is_none() || once == kept, "{what}: {once:?} {kept:?}");
            assert!(kept.unwrap_or_default().contains(why), "{what}: {once:?}");
            assert_eq!(fs::read_to_string(&place).unwrap(), *content, "{what}");
            // Git still has the folder's own data, and with it a commit on no branch.
            let away = Some(f.temp.path().join("away")).filter(|away| away.exists());
            let folder = away.as_deref().or(place.parent()).unwrap();
            let head = git(folder, &["rev-parse", "HEAD"]);
            assert_eq!(head.len(), 40, "{what}");
            assert!(f.left().1.contains("talaria/wf/run1/a-0"), "{what}");
            assert!(!f.tree.with_extension(UNTOUCHED).exists(), "{what}");
            assert_eq!(f.outside(), "mine");
        }
    }

    /// Talaria did not see what was in it, so it does not say that nothing was.
    #[test]
    fn a_folder_somebody_else_deleted_is_not_called_untouched() {
        let f = fixture();
        fs::remove_dir_all(&f.tree).unwrap();
        assert!(f.remove().unwrap_err().contains("gone"));
        // Also when it goes just before it is judged.
        let kept = f.provider.judge(&call(), false, &mut |_, _| {});
        assert!(kept.unwrap_err().contains("gone"));
        assert_eq!(f.provider.why_it_stays(&call()), None);
        let (names, branches) = f.left();
        assert_eq!(names, ["a-0.json"]);
        assert!(branches.contains("talaria/wf/run1/a-0"), "{branches}");
        assert!(f.provider.is_registered(&f.tree));
    }

    /// Only the end of a turn asks who else is in its session, so only that removes a folder.
    #[test]
    fn the_end_of_a_run_removes_nothing() {
        let f = fixture();
        let kept = f.provider.why_it_stays(&call()).unwrap();
        assert!(kept.contains("not removed when its turn ended"), "{kept}");
        f.is_kept();
    }
}
