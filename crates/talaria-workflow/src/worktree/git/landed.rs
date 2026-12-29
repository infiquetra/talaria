//! A folder whose uncommitted files have all landed as they are, so it can go without `--force`.
//!
//! Git removes a folder with uncommitted files only with `--force`, and then it does not look at them
//! any more. So the folder's branch goes to the commit that has all of them first, and Git finds a
//! clean folder, or one that changed since. What the branch and the index were before is noted beside
//! the index, and comes back when the folder stays.

use super::{
    aside::{ended, with_mark},
    changed::{Changes, changes, raw},
    manage::{head_of, os_path},
    merge::{FEW, holds_exactly},
    save::listed,
    *,
};

/// How the name of the note begins, in the data that Git keeps for the folder. The commit follows
/// that the branch was at, and then the one that it goes to. The note is the index of before.
const NOTE: &str = "talaria-before";
/// How many files one line names.
const NAMED: usize = 5;

/// All that is in a folder, where nothing is in it that has not landed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AsLanded {
    /// The commit that has every file as it is there.
    all: String,
    /// The commit that this landed as. `HEAD` contains it.
    commit: String,
    /// How many of the files are not committed there.
    files: usize,
}

impl AsLanded {
    pub(super) fn all(&self) -> &String {
        &self.all
    }

    pub(super) fn is_same(&self, other: &Self) -> bool {
        (&self.all, &self.commit) == (&other.all, &other.commit)
    }

    /// What to say of them when something else keeps the folder.
    pub(super) fn but_stays(&self) -> String {
        let commit = &self.commit;
        format!(
            "all files in it have landed as they are, as commit {commit}, so --force loses none of them"
        )
    }

    /// What to say of the files when they go.
    pub(super) fn told(&self) -> String {
        let commit = &self.commit;
        match self.files {
            0 => format!(
                "what is staged in it, because all its files have landed as commit {commit}"
            ),
            1 => format!(
                "1 uncommitted changed file, because it has landed as it is, as commit {commit}"
            ),
            files => format!(
                "{files} uncommitted changed files, because they have landed as they are, as commit {commit}"
            ),
        }
    }
}

fn names(paths: &[Vec<u8>]) -> String {
    let names = paths
        .iter()
        .map(|path| String::from_utf8_lossy(path).into());
    listed(&names.collect::<Vec<String>>(), NAMED, ", ")
}

/// The files that are staged in `folder` as neither `head` nor `all` has them. Only its index has
/// this version of them.
fn only_staged(folder: &Path, head: &str, all: &str) -> Result<Vec<Vec<u8>>, String> {
    let staged = |than: &str| {
        let args = [
            "diff-index",
            "--cached",
            "-z",
            "--raw",
            "--no-renames",
            "--no-abbrev",
            "--ignore-submodules=none",
            than,
        ];
        raw(&checked(folder, &args.map(OsStr::new))?)
    };
    let (began, mut found) = (staged(head)?, staged(all)?);
    found.retain(|path, change| change.mode != "000000" && began.contains_key(path));
    let unmerged = checked(folder, &["ls-files", "--unmerged", "-z"].map(OsStr::new))?;
    let unmerged = unmerged.split(|&byte| byte == 0);
    let unmerged = unmerged.filter_map(|line| line.splitn(2, |&byte| byte == b'\t').nth(1));
    let mut found: Vec<_> = found
        .into_keys()
        .chain(unmerged.map(<[u8]>::to_vec))
        .collect();
    found.dedup();
    Ok(found)
}

/// Those of the files in `these`, which say how `commit` differs from an older one, that `folder` has
/// not byte for byte as a checkout of `commit` would. To Git a file with other line endings can be
/// the same.
fn not_as_checked_out(
    folder: &Path,
    commit: &str,
    these: &Changes,
) -> Result<Vec<Vec<u8>>, String> {
    let mut others = Vec::new();
    let mut files = Vec::new();
    for (path, change) in these {
        let place = folder.join(os_path(path));
        let there = place.symlink_metadata().ok();
        let is_same = match change.mode.as_str() {
            "000000" => there.is_none(),
            "120000" => {
                let link = fs::read_link(&place).ok();
                let blob = ["cat-file", "blob", &change.object].map(OsStr::new);
                let blob = checked(folder, &blob)?;
                link.is_some_and(|link| link.as_os_str().as_encoded_bytes() == blob)
            }
            _ if there.is_some_and(|there| there.is_file()) => {
                files.push((path, change));
                true
            }
            _ => false,
        };
        if !is_same {
            others.push(path.clone());
        }
    }
    for some in files.chunks(FEW) {
        let paths: Vec<PathBuf> = some.iter().map(|(path, _)| os_path(path)).collect();
        let mut args = ["hash-object", "--no-filters", "--"]
            .map(OsStr::new)
            .to_vec();
        args.extend(paths.iter().map(|path| path.as_os_str()));
        let ids = text(folder, &args)?;
        let ids: Vec<&str> = ids.lines().collect();
        if ids.len() != some.len() {
            return Err("git did not tell of every file what is in it".into());
        }
        for ((path, change), id) in some.iter().zip(ids) {
            if change.object == id {
                continue;
            }
            let mut name = OsString::from(format!("{commit}:"));
            name.push(os_path(path));
            let args = ["cat-file".as_ref(), "--filters".as_ref(), name.as_os_str()];
            let made = checked(folder, &args).ok();
            let here = fs::read(folder.join(os_path(path))).ok();
            if made.is_none() || made != here {
                others.push((*path).clone());
            }
        }
    }
    Ok(others)
}

impl GitWorktrees {
    /// What to say of the uncommitted files in `folder`, the one of `call`, which may also be set
    /// aside: that all in it has landed as it is, and `HEAD` contains that. Or why they keep the
    /// folder, when at least they have landed. The agent began at `base`.
    pub(super) fn as_landed(
        &self,
        repo: &Path,
        folder: &Path,
        call: &str,
        base: &str,
    ) -> Result<AsLanded, Option<String>> {
        let landed = call.strip_suffix("-0").map(|call| self.landed(call));
        let Some(Ok(Some((all, commit)))) = landed else {
            return Err(None);
        };
        if !holds_exactly(folder, &all, &self.index()) {
            return Err(None);
        }
        let landed = format!("all files in it have landed as they are, as commit {commit}");
        if !is_in_head(repo, &commit) {
            return Err(Some(format!(
                "{landed}, and the source checkout's HEAD does not contain that yet"
            )));
        }
        let unsure =
            |why: String| Some(format!("cannot tell whether its files have landed: {why}"));
        let head = head_of(folder).map_err(unsure)?;
        let uncommitted = changes(folder, &head, &all).map_err(unsure)?;
        // An agent can have put back what others changed since.
        let other = changes(folder, &commit, &all).map_err(unsure)?;
        let other = uncommitted.keys().filter(|path| other.contains_key(*path));
        let other: Vec<Vec<u8>> = other.cloned().collect();
        if !other.is_empty() {
            return Err(Some(format!(
                "commit {commit} has all that its agent changed, and these files are not as there: {}",
                names(&other)
            )));
        }
        let staged = only_staged(folder, &head, &all).map_err(unsure)?;
        if !staged.is_empty() {
            return Err(Some(format!(
                "{landed}, and only its index has what is staged of {}",
                names(&staged)
            )));
        }
        // Also of what the agent did commit. To `git status` such a file is unchanged.
        let mut own = changes(folder, base, &all).map_err(unsure)?;
        own.extend(uncommitted.clone());
        let bytes = not_as_checked_out(folder, &all, &own).map_err(unsure)?;
        if !bytes.is_empty() {
            return Err(Some(format!(
                "Git takes these files for what landed as commit {commit}, and their bytes are others, such as line endings: {}",
                names(&bytes)
            )));
        }
        Ok(AsLanded {
            all,
            commit,
            files: uncommitted.len(),
        })
    }

    /// The saved branches of this folder with anything but what has landed of it. One that holds
    /// exactly this keeps no folder.
    pub(super) fn not_landed(&self, repo: &Path, call: &str, saved: &[SavedBranch]) -> Vec<String> {
        let landed = call.strip_suffix("-0").map(|call| self.landed(call));
        let files = match landed {
            Some(Ok(Some((all, commit)))) if is_in_head(repo, &commit) => tree_of(repo, &all).ok(),
            _ => None,
        };
        let is_other = |one: &&SavedBranch| match (&files, tree_of(repo, &one.tip)) {
            (Some(files), Ok(saved)) => *files != saved,
            _ => true,
        };
        let others = saved.iter().filter(is_other);
        others.map(|one| one.branch.clone()).collect()
    }
}

/// Whether the source checkout has this commit. One that is gone is no error.
fn is_in_head(repo: &Path, commit: &str) -> bool {
    let args = ["merge-base", "--is-ancestor", commit, "HEAD"].map(OsStr::new);
    run(repo, &args).is_ok_and(|told| told.status.success())
}

/// Note what the index in `data` is, for [`take_back`]. The note is locked as long as the returned
/// file is open here or in the Git that gets it.
pub(super) fn note(folder: &Path, landed: &AsLanded) -> Result<fs::File, String> {
    let (data, head) = (git_data(folder)?, head_of(folder)?);
    let (note, new) = (
        data.join(format!("{NOTE}-{head}-{}", landed.all)),
        data.join(format!("{NOTE}.new")),
    );
    let _ = fs::remove_file(&new);
    let write = || {
        let mut file = fs::File::create_new(&new)?;
        std::io::copy(&mut fs::File::open(data.join("index"))?, &mut file)?;
        file.sync_all()?;
        file.try_lock()?;
        fs::rename(&new, &note)?;
        Ok(file)
    };
    write().map_err(|e: std::io::Error| format!("cannot note what the folder's index is: {e}"))
}

/// Let the branch of `folder` and its index go to the commit that has all its files. No file there
/// changes. `mark` is the note. Returns the commit that the branch was at until then.
pub(super) fn commit_as_landed(
    folder: &Path,
    landed: &AsLanded,
    mark: fs::File,
) -> Result<String, String> {
    let args = [
        "-c",
        // Git would check out another commit in a submodule.
        "submodule.recurse=false",
        "reset",
        "-q",
        "--mixed",
        &landed.all,
        "--",
    ];
    with_mark(folder, &args.map(OsStr::new), Some(mark))?;
    was_at(folder)
}

/// The commit that the branch of `folder` was at before the last `reset` there.
fn was_at(folder: &Path) -> Result<String, String> {
    let args = ["rev-parse", "--verify", "ORIG_HEAD^{commit}"];
    text(folder, &args.map(OsStr::new))
}

/// Put the branch and the index of `folder` back to what they were when they were noted, if they
/// were. A branch that somebody has moved since stays, and so does the index. A commit that came
/// after the note, and before the branch moved, has the branch again.
pub(super) fn take_back(folder: &Path, branch: &str) -> Result<(), String> {
    let data = git_data(folder)?;
    let names = fs::read_dir(&data).map_err(|e| format!("cannot read {}: {e}", data.display()))?;
    let names = names.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    let noted = names.filter_map(|name| {
        let (head, all) = name
            .strip_prefix(NOTE)?
            .strip_prefix('-')?
            .split_once('-')?;
        (valid_commit(head) && valid_commit(all)).then(|| (head.to_owned(), all.to_owned()))
    });
    for (head, all) in noted {
        let note = data.join(format!("{NOTE}-{head}-{all}"));
        let _mark = ended(&note, "at work in it")?;
        let at = branch_tip(folder, branch)?;
        let own = was_at(folder)
            .ok()
            .filter(|own| ![&head, &all].contains(&own));
        if let (true, Some(own)) = (at.as_deref() == Some(&all), own) {
            let args = [
                "-c",
                "submodule.recurse=false",
                "reset",
                "-q",
                "--mixed",
                &own,
                "--",
            ];
            checked(folder, &args.map(OsStr::new))?;
            fs::remove_file(&note).map_err(|e| e.to_string())?;
            continue;
        } else if at.as_deref() == Some(&all) && head != all {
            let name = format!("refs/heads/{branch}");
            let why = "talaria: put it back, the folder stays";
            let args = ["update-ref", "-m", why, &name, &head, &all];
            checked(folder, &args.map(OsStr::new))?;
        } else if at.as_deref() != Some(&head) {
            fs::remove_file(&note).map_err(|e| e.to_string())?;
            continue;
        }
        // A Git that was killed leaves its lock, and none is at work there any more.
        let _ = fs::remove_file(data.join("index.lock"));
        fs::rename(&note, data.join("index"))
            .map_err(|e| format!("cannot put its index back: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{
        aside::aside,
        land::tests::{Play, begins, commit_all, digest, ends, git, play, write},
        manage::{Moment, Rule},
    };
    use super::*;
    use crate::swarm::land::{End, Landed};

    /// Two pieces of a swarm whose work has landed and is in `HEAD`. The first has committed nothing
    /// of it, the second a part.
    struct Story {
        play: Play,
        /// The commit that the folders began with.
        start: String,
        landed: Landed,
        folders: [PathBuf; 2],
    }

    impl Story {
        fn before_the_merge() -> Self {
            let mut play = play();
            write(&play.repo, ".gitignore", "*.log\n");
            write(&play.repo, ".gitattributes", "*.txt text\n");
            commit_all(&play.repo, "more");
            play.tip = git(&play.repo, &["rev-parse", "HEAD"]);
            let start = play.tip.clone();
            let folders = [1, 2].map(|number| begins(&play, number));
            write(&folders[0], "a", "new\n");
            write(&folders[0], "docs/x.txt", "new\n");
            write(&folders[0], "docs/y.txt", "new\n");
            fs::remove_file(folders[0].join("other")).unwrap();
            write(&folders[1], "b", "new\n");
            commit_all(&folders[1], "a part");
            write(&folders[1], "b", "newer\n");
            write(&folders[1], "ui/new", "new\n");
            let works = [1, 2].map(|number| ends(&play, number, &start));
            let landed = play.lands(works.into());
            let event = crate::engine::EngineEvent::SwarmLanded {
                swarm: 1,
                landed: landed.clone(),
            };
            let line =
                serde_json::json!({"v": 1, "seq": 1, "at_ms": 0, "t": "engine", "event": event});
            fs::write(play.run.join("journal.jsonl"), format!("{line}\n")).unwrap();
            fs::write(play.run.join(crate::swarm::board::FILE), "").unwrap();
            Self {
                play,
                start,
                landed,
                folders,
            }
        }

        fn new() -> Self {
            let story = Self::before_the_merge();
            story.merge();
            story
        }

        fn merge(&self) {
            git(
                &self.play.repo,
                &["merge", "-q", "--ff-only", &self.landed.tip],
            );
        }

        /// As a new Talaria finds the run.
        fn provider(&self) -> GitWorktrees {
            let (run, repo) = (self.play.run.clone(), self.play.repo.clone());
            GitWorktrees::new(run, repo, "run1".into())
        }

        fn removes(&self, rule: Rule, dry_run: bool) -> Vec<CleanupEntry> {
            let mut veto = |_: &Path, _: &str| Vec::new();
            let provider = self.provider();
            let removed = provider.settle_all(rule, dry_run, &mut veto, &mut |_, _| {});
            removed.unwrap()
        }

        /// The end of the first folder in a removal in which `at` happens.
        fn first(&self, rule: Rule, at: &mut dyn FnMut(Moment, &Path)) -> CleanupEntry {
            let first = self.folders[0].clone();
            let mut veto = |_: &Path, _: &str| Vec::new();
            let mut observe = |moment, folder: &Path| {
                if folder == first || folder == aside(&first) {
                    at(moment, folder);
                }
            };
            let provider = self.provider();
            let mut entries = provider
                .settle_all(rule, false, &mut veto, &mut observe)
                .unwrap();
            entries.remove(0)
        }

        fn branch(number: usize) -> String {
            format!("talaria/wf/run1/{}-0", digest(number))
        }

        fn commit(&self, at: usize) -> &str {
            match &self.landed.pieces[at].end {
                End::Landed { commit } => commit,
                other => panic!("{other:?}"),
            }
        }

        /// All that a person can see of a folder: its branch, its index and its files.
        fn seen(&self, at: usize) -> String {
            let folder = &self.folders[at];
            let mut seen = vec![git(&self.play.repo, &["rev-parse", &Self::branch(at + 1)])];
            for args in [
                &["branch", "--show-current"] as &[&str],
                &[
                    "status",
                    "--porcelain",
                    "--ignored",
                    "--untracked-files=all",
                ],
                &["ls-files", "--stage"],
                &["diff"],
            ] {
                seen.push(git(folder, args));
            }
            let mut waiting = vec![folder.clone()];
            while let Some(folder) = waiting.pop() {
                let mut inside: Vec<_> = fs::read_dir(folder).unwrap().flatten().collect();
                inside.sort_by_key(fs::DirEntry::path);
                for entry in inside {
                    match entry.path().is_dir() {
                        true => waiting.push(entry.path()),
                        false => seen.push(format!(
                            "{}: {}",
                            entry.path().display(),
                            String::from_utf8_lossy(&fs::read(entry.path()).unwrap())
                        )),
                    }
                }
            }
            seen.join("\n")
        }

        fn refs(&self) -> String {
            git(&self.play.repo, &["for-each-ref", "--format=%(refname)"])
        }
    }

    const RULES: [Rule; 2] = [Rule::Safe, Rule::OwnBranch];

    #[test]
    fn uncommitted_files_that_have_landed_go_with_their_folder() {
        for rule in RULES {
            let story = Story::new();
            let before = [story.seen(0), story.seen(1), story.refs()];
            let entries = story.removes(rule, true);
            assert_eq!(before, [story.seen(0), story.seen(1), story.refs()]);
            let told = |at: usize, files: usize| {
                let commit = story.commit(at);
                format!(
                    "{files} uncommitted changed files, because they have landed as they are, as commit {commit}"
                )
            };
            for (at, files) in [(0, 4), (1, 2)] {
                assert_eq!(entries[at].action, CleanupAction::WouldRemove);
                assert_eq!(entries[at].discarded, [told(at, files)]);
                let saved = format!("branch {}-saved kept: ", Story::branch(at + 1));
                assert!(entries[at].kept_branches[0].starts_with(&saved));
            }
            // With the last folder nothing needs the joined line any more.
            let joined = story.play.branch.clone().unwrap();
            assert_eq!(entries[0].deleted_branches, [Story::branch(1)]);
            assert_eq!(entries[1].deleted_branches, [Story::branch(2), joined]);

            let removed = story.removes(rule, false);
            for (removed, entry) in removed.iter().zip(&entries) {
                assert_eq!(removed.action, CleanupAction::Removed, "{removed:?}");
                assert_eq!(removed.discarded, entry.discarded);
                assert_eq!(removed.kept_branches, entry.kept_branches);
                assert_eq!(removed.deleted_branches, entry.deleted_branches);
            }
            let left: Vec<_> = fs::read_dir(story.play.run.join("worktrees"))
                .unwrap()
                .collect();
            assert!(left.is_empty(), "{left:?}");
            let saved = [1, 2].map(|number| format!("refs/heads/{}-saved", Story::branch(number)));
            assert_eq!(
                story.refs(),
                format!("refs/heads/main\n{}\n{}", saved[0], saved[1])
            );
            for (saved, piece) in saved.iter().zip(&story.landed.pieces) {
                assert_eq!(git(&story.play.repo, &["rev-parse", saved]), piece.all);
            }
        }
    }

    #[test]
    fn a_folder_stays_with_anything_that_has_not_landed() {
        type Change = fn(&Story, &Path);
        let changes: [(&str, Change, &str); 14] = [
            (
                "one more file",
                |_, f| write(f, "docs/z.txt", "more\n"),
                "uncommitted",
            ),
            (
                "a later change",
                |_, f| write(f, "a", "later\n"),
                "uncommitted",
            ),
            (
                "a later change back",
                |_, f| write(f, "a", "start\n"),
                "uncommitted",
            ),
            (
                "a file is gone",
                |_, f| fs::remove_file(f.join("docs/x.txt")).unwrap(),
                "uncommitted",
            ),
            (
                "a file is back",
                |_, f| write(f, "other", "start\n"),
                "uncommitted",
            ),
            (
                "other line endings",
                |_, f| write(f, "docs/x.txt", "new\r\n"),
                "line endings: docs/x.txt",
            ),
            (
                "something else is staged",
                |_, f| {
                    write(f, "a", "staged\n");
                    git(f, &["add", "a"]);
                    write(f, "a", "new\n");
                },
                "only its index has what is staged of a",
            ),
            (
                "an ignored file",
                |_, f| write(f, "x.log", "x\n"),
                "1 ignored file",
            ),
            (
                "a commit of its own",
                |_, f| {
                    write(f, "a", "more\n");
                    git(f, &["commit", "-q", "-m", "more", "a"]);
                    git(f, &["reset", "-q", "--soft", "HEAD~1"]);
                    write(f, "a", "new\n");
                    git(f, &["commit", "-q", "-m", "again", "a"]);
                },
                "1 commit not contained",
            ),
            (
                "a merge",
                |story, f| {
                    let data = git_data(f).unwrap();
                    fs::write(data.join("MERGE_HEAD"), format!("{}\n", story.play.tip)).unwrap();
                },
                "a merge is not finished",
            ),
            (
                "a file to overlook",
                |_, f| {
                    git(f, &["update-index", "--assume-unchanged", "b"]);
                    write(f, "b", "hidden\n");
                },
                "uncommitted",
            ),
            (
                "a file to overlook that is the same",
                |_, f| drop(git(f, &["update-index", "--skip-worktree", "b"])),
                "told to overlook",
            ),
            (
                "another saved branch",
                |_, f| {
                    write(f, "a", "other\n");
                    let name = format!("{}-saved-2", Story::branch(1));
                    save_uncommitted(f, &name, "Save").unwrap();
                    write(f, "a", "new\n");
                },
                "-saved-2 holds work an agent left uncommitted",
            ),
            (
                "HEAD goes back",
                |story, _| drop(git(&story.play.repo, &["reset", "-q", "--hard", "HEAD~2"])),
                "HEAD does not contain that yet",
            ),
        ];
        for (nth, (what, change, why)) in changes.into_iter().enumerate() {
            let (story, rule) = (Story::new(), RULES[nth % 2]);
            change(&story, &story.folders[0]);
            let before = story.seen(0);
            for dry_run in [true, false] {
                let entry = story.removes(rule, dry_run).remove(0);
                assert_eq!(entry.action, CleanupAction::Kept, "{what}: {entry:?}");
                let told = entry.reasons.join("; ");
                assert!(told.contains(why), "{what}: {told}");
                assert_eq!(before, story.seen(0), "{what}");
            }
            // The joined work is held as long as one folder is there.
            assert!(
                story.refs().contains("refs/talaria/swarm/run1/1/"),
                "{what}"
            );
        }
        let story = Story::before_the_merge();
        let commit = story.commit(0).to_owned();
        for rule in RULES {
            let entry = story.removes(rule, false).remove(0);
            assert_eq!(entry.action, CleanupAction::Kept);
            let told = entry.reasons.join("; ");
            assert!(
                told.contains(&format!("as commit {commit}, and ")),
                "{told}"
            );
        }
    }

    /// Whatever happens while the folder is on its way out, it comes back as somebody left it.
    #[test]
    fn a_folder_that_changes_while_it_is_removed_comes_back() {
        type Change = fn(&Story, &Path);
        let changes: [(&str, Change); 7] = [
            ("one more file", |_, f| write(f, "docs/z.txt", "more\n")),
            ("a later change", |_, f| write(f, "a", "later\n")),
            ("a file is gone", |_, f| {
                fs::remove_file(f.join("docs/x.txt")).unwrap()
            }),
            ("an ignored file", |_, f| write(f, "x.log", "x\n")),
            ("other line endings", |_, f| {
                write(f, "docs/x.txt", "new\r\n")
            }),
            ("a merge", |story, f| {
                let data = git_data(f).unwrap();
                fs::write(data.join("MERGE_HEAD"), format!("{}\n", story.play.tip)).unwrap();
            }),
            ("HEAD goes back", |story, _| {
                drop(git(&story.play.repo, &["reset", "-q", "--hard", "HEAD~2"]));
            }),
        ];
        for (nth, (what, change)) in changes.into_iter().enumerate() {
            let expected = Story::new();
            change(&expected, &expected.folders[0]);
            for moment in [
                Moment::Judged,
                Moment::Moved,
                Moment::Noted,
                Moment::Committed,
                Moment::SetAside,
            ] {
                // Behind that only Git looks, which sees the first three. The others come once before
                // each of the two looks that find them.
                if nth > 2 && ![Moment::Moved, Moment::Committed].contains(&moment) {
                    continue;
                }
                let story = Story::new();
                let rule = RULES[nth % 2];
                let entry = story.first(rule, &mut |now, folder| {
                    if now == moment {
                        change(&story, folder);
                    }
                });
                assert_eq!(
                    entry.action,
                    CleanupAction::Kept,
                    "{what} {moment:?}: {entry:?}"
                );
                assert!(entry.reasons[0].contains("changed"), "{entry:?}");
                let own = |story: &Story| {
                    let root = story.play.repo.parent().unwrap().display().to_string();
                    story
                        .seen(0)
                        .replace(&root, "")
                        .replace(&story.start, "start")
                };
                assert_eq!(own(&story), own(&expected), "{what} {moment:?}");
                let data = git_data(&story.folders[0]).unwrap();
                let notes = fs::read_dir(data).unwrap().flatten();
                let mut notes = notes.map(|entry| entry.file_name().into_string().unwrap());
                assert!(!notes.any(|name| name.starts_with(NOTE)));
            }
        }
    }

    /// A commit that somebody makes right before the branch moves is on the branch again, also when
    /// Talaria is killed after that, and also when it has nothing that has not landed.
    #[test]
    fn a_commit_that_comes_right_before_the_branch_moves_stays() {
        for (more, dies) in [(true, false), (false, false), (true, true)] {
            let story = Story::new();
            let own = std::cell::RefCell::new(String::new());
            let commits = |folder: &Path| {
                if more {
                    write(folder, "later", "later\n");
                }
                commit_all(folder, "own work");
                *own.borrow_mut() = git(folder, &["rev-parse", "HEAD"]);
            };
            if dies {
                let mut at = |now, folder: &Path| match now {
                    Moment::Noted => commits(folder),
                    Moment::Committed => panic!("killed"),
                    _ => {}
                };
                let removes = std::panic::AssertUnwindSafe(|| story.first(Rule::Safe, &mut at));
                std::panic::catch_unwind(removes).unwrap_err();
                assert!(!story.folders[0].exists());
            }
            let entry = story.first(Rule::Safe, &mut |now, folder| {
                if now == Moment::Noted && !dies {
                    commits(folder);
                }
            });
            assert_eq!(entry.action, CleanupAction::Kept, "{entry:?}");
            let folder = &story.folders[0];
            assert_eq!(
                git(folder, &["rev-parse", "HEAD"]).trim(),
                own.borrow().trim()
            );
            assert_eq!(git(folder, &["status", "--porcelain"]).trim(), "");
            assert_eq!(folder.join("later").exists(), more);
        }
    }

    /// Talaria is killed at `moment`, right after `last`.
    fn is_killed(story: &Story, moment: Moment, last: &dyn Fn(&Path)) {
        let mut at = |now, folder: &Path| {
            if now == moment {
                last(folder);
                panic!("killed");
            }
        };
        let end = std::panic::AssertUnwindSafe(|| story.first(Rule::OwnBranch, &mut at));
        assert!(std::panic::catch_unwind(end).is_err());
    }

    #[test]
    fn a_kill_at_any_step_leaves_the_folder_for_the_next_removal() {
        let all = [
            Moment::Judged,
            Moment::Moved,
            Moment::Noted,
            Moment::Committed,
            Moment::SetAside,
        ];
        type Last = (&'static str, fn(&Path));
        let nothing: Last = ("nothing", |_| {});
        // A Git that is killed leaves the lock of the index.
        let locked: Last = ("a lock", |f| {
            fs::write(git_data(f).unwrap().join("index.lock"), "").unwrap();
        });
        let deleted: Last = ("Git had begun", |f| {
            fs::remove_file(f.join("docs/x.txt")).unwrap();
            fs::remove_file(f.join("b")).unwrap();
            fs::remove_file(f.join(".git")).unwrap();
        });
        let each = all.into_iter().map(|moment| (moment, nothing));
        for (moment, (what, last)) in each.chain([
            (Moment::Noted, locked),
            (Moment::Committed, locked),
            (Moment::SetAside, deleted),
        ]) {
            for changed in [false, true] {
                let what = format!("{moment:?}, {what}, {changed}");
                let story = Story::new();
                let before = story.seen(0);
                is_killed(&story, moment, &last);
                let (first, held) = (&story.folders[0], aside(&story.folders[0]));
                let is_there = [first.exists(), held.exists()];
                assert_eq!(
                    is_there,
                    [moment == Moment::Judged, moment != Moment::Judged]
                );
                if held.exists() {
                    let told = story.removes(Rule::OwnBranch, true).remove(0).reasons;
                    assert!(told[0].contains(&*held.to_string_lossy()), "{told:?}");
                }
                if !changed {
                    let entry = story.removes(Rule::OwnBranch, false).remove(0);
                    assert_eq!(entry.action, CleanupAction::Removed, "{what}: {entry:?}");
                    assert!(!first.exists() && !held.exists());
                    continue;
                }
                let place = if held.exists() { &held } else { first };
                write(place, "docs/z.txt", "more\n");
                let entry = story.removes(Rule::OwnBranch, false).remove(0);
                assert_eq!(entry.action, CleanupAction::Kept, "{what}: {entry:?}");
                assert_eq!(
                    fs::read_to_string(first.join("docs/z.txt")).unwrap(),
                    "more\n"
                );
                fs::remove_file(first.join("docs/z.txt")).unwrap();
                assert_eq!(before, story.seen(0), "{what}");
            }
        }
    }

    #[test]
    fn work_goes_on_from_what_was_joined_without_its_branch() {
        let mut play = play();
        let start = play.tip.clone();
        for number in 1..4 {
            write(
                &begins(&play, number),
                ["a", "b", "ui/c"][number - 1],
                "new\n",
            );
        }
        let clean_up = |play: &Play| {
            git(
                &play.repo,
                &["branch", "-q", "-D", play.branch.as_ref().unwrap()],
            );
            git(&play.repo, &["gc", "-q", "--prune=now"]);
        };
        for number in 1..4 {
            let work = ends(&play, number, &start);
            play.lands(vec![work]);
            clean_up(&play);
        }
        let files = ["a", "b", "ui/c", "other"];
        let there = files.map(|file| git(&play.repo, &["show", &format!("{}:{file}", play.tip)]));
        assert_eq!(there, ["new", "new", "new", "start"]);
        // Only the newest is held. It has the others.
        let refs = git(
            &play.repo,
            &["for-each-ref", "--format=%(refname)", "refs/talaria"],
        );
        assert_eq!(refs, format!("refs/talaria/swarm/run1/1/{}", play.tip));
    }

    /// An older version held joined work by the branch alone.
    #[test]
    fn a_run_that_goes_on_holds_what_was_joined_before() {
        let story = Story::before_the_merge();
        let tip = &story.landed.tip;
        let name = format!("refs/talaria/swarm/run1/1/{tip}");
        git(&story.play.repo, &["update-ref", "-d", &name]);
        story.provider().hold_joined().unwrap();
        assert!(story.refs().contains(&name));
        // One without a swarm has nothing to hold.
        fs::remove_file(story.play.run.join(crate::swarm::board::FILE)).unwrap();
        git(&story.play.repo, &["update-ref", "-d", &name]);
        story.provider().hold_joined().unwrap();
        assert!(!story.refs().contains(&name));
    }

    #[test]
    fn joined_work_that_head_does_not_have_outlives_the_folders() {
        let joined = "talaria/swarm/run1-1";
        for rule in [Rule::Force, Rule::Safe] {
            // Nobody has merged it.
            let story = Story::before_the_merge();
            if rule == Rule::Safe {
                story.removes(Rule::Force, false);
            }
            let kept = format!("branch {joined} kept: 2 commits not contained in");
            for dry_run in [true, false] {
                if let Some(entry) = story.removes(rule, dry_run).last() {
                    let told = entry.kept_branches.join("; ");
                    assert!(told.contains(&kept), "{told}");
                    assert!(!entry.deleted_branches.iter().any(|name| name == joined));
                }
            }
            assert!(story.refs().contains(&format!("refs/heads/{joined}")));
            assert!(!story.refs().contains("refs/talaria/"));
            // There is no folder any more whose line could say that the branch goes.
            story.merge();
            assert!(story.removes(rule, false).is_empty());
            assert!(story.refs().contains(&format!("refs/heads/{joined}")));
        }

        // The branch is gone, and only the ref of the run has it.
        let story = Story::before_the_merge();
        git(&story.play.repo, &["branch", "-q", "-D", joined]);
        let entries = story.removes(Rule::Force, false);
        let told = entries[1].discarded.join("; ");
        let restores = format!("(git branch <name> {} restores it)", story.landed.tip);
        assert!(told.contains(&restores), "{told}");
        assert!(!story.refs().contains("talaria/swarm"));

        // Without a folder nobody would hear of it. It stays until `HEAD` has it.
        let held = format!("refs/talaria/swarm/run1/1/{}", story.landed.tip);
        git(&story.play.repo, &["update-ref", &held, &story.landed.tip]);
        assert!(story.removes(Rule::Force, false).is_empty());
        assert!(story.refs().contains(&held));
        story.merge();
        assert!(story.removes(Rule::Safe, false).is_empty());
        assert!(!story.refs().contains(&held));
    }

    #[test]
    fn a_joined_branch_that_somebody_uses_outlives_the_folders() {
        for (what, change, why) in [
            (
                "checked out",
                &["checkout", "-q", "talaria/swarm/run1-1"] as &[&str],
                "a folder has it checked out",
            ),
            (
                "moved",
                &["branch", "-q", "-f", "talaria/swarm/run1-1", "HEAD~1"],
                "somebody has moved it",
            ),
        ] {
            let story = Story::new();
            // Of another run, or of a person who has thought of the same name.
            let others = [
                "talaria/swarm/run1-x",
                "talaria/swarm/run1-1-x",
                "talaria/swarm/run2-1",
            ];
            for name in others {
                git(&story.play.repo, &["branch", "-q", name]);
            }
            git(&story.play.repo, change);
            let entries = story.removes(Rule::Safe, false);
            let told = entries[1].kept_branches.join("; ");
            assert!(told.contains(why), "{what}: {told}");
            for name in ["talaria/swarm/run1-1"].iter().chain(&others) {
                assert!(
                    story.refs().contains(&format!("refs/heads/{name}\n")),
                    "{name}"
                );
            }
            assert!(!story.refs().contains("refs/talaria/"));
        }
    }
}
