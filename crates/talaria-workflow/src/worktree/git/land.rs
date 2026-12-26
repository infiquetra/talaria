//! Putting the work of a swarm's pieces on its joined line, one commit for each piece.
//!
//! Nothing is checked out and nothing is merged. While a piece works nobody else has its files, so
//! the joined commit has them as they were when it began, and gets them as they are at its end. What
//! the worker did with branches and commits in between makes no difference.
//!
//! Every commit takes its date from the work, so the same landing gives the same commits.

use super::{join::rev_list, merge::branch_tip, save::identity, *};
use crate::swarm::land::{Answer, End, Landed, Landing, Work};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
};

/// The mode of a commit of another repository in the place of a folder.
const REPOSITORY: &str = "160000";
/// How many commits of a worker the message of the joined one lists.
const SUBJECTS: usize = 50;

/// What `git diff-tree` says of a file: its mode and its object before and after.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Change {
    old_mode: String,
    mode: String,
    object: String,
}
type Changes = BTreeMap<Vec<u8>, Change>;

/// How the files of two commits differ. A file that moved is gone in one place and new in another.
fn changes(repo: &Path, from: &str, to: &str) -> Result<Changes, String> {
    let args = [
        "diff-tree",
        "-r",
        "-z",
        "--raw",
        "--no-renames",
        "--no-abbrev",
        from,
        to,
    ];
    let told = checked(repo, &args.map(OsStr::new))?;
    let mut fields = told
        .split(|&byte| byte == 0)
        .filter(|field| !field.is_empty());
    let mut changes = Changes::new();
    while let (Some(what), Some(path)) = (fields.next(), fields.next()) {
        let what = String::from_utf8_lossy(what);
        let mut words = what.trim_start_matches(':').split(' ');
        let (Some(old_mode), Some(mode), _, Some(object)) =
            (words.next(), words.next(), words.next(), words.next())
        else {
            return Err(format!("git told {what:?} of a changed file"));
        };
        let change = Change {
            old_mode: old_mode.into(),
            mode: mode.into(),
            object: object.into(),
        };
        changes.insert(path.to_vec(), change);
    }
    Ok(changes)
}

/// Whether one path is the other or lies in it.
fn meet(one: &[u8], other: &[u8]) -> bool {
    let holds = |folder: &[u8], path: &[u8]| {
        path.strip_prefix(folder)
            .is_some_and(|rest| rest.is_empty() || rest[0] == b'/')
    };
    holds(one, other) || holds(other, one)
}

fn shown<'a>(paths: impl Iterator<Item = &'a Vec<u8>>) -> String {
    let names: Vec<String> = paths
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .collect();
    crate::swarm::files::names(&names)
}

/// Called behind each step of a landing. A test ends there as a kill would.
type Observe<'a> = &'a mut dyn FnMut() -> Result<(), String>;

impl GitWorktrees {
    /// Land what `landing` has. It is an error when Git cannot do it at all, and then the same
    /// landing can be tried again: it finds what is there already.
    pub(crate) fn land(&self, landing: &Landing) -> Result<Landed, String> {
        self.land_and(landing, &mut || Ok(()))
    }

    fn land_and(&self, landing: &Landing, observe: Observe<'_>) -> Result<Landed, String> {
        let mut state = self.lock();
        let repo = self.repo(&mut state)?;
        let mut tip = landing.tip.clone();
        let mut pieces = Vec::new();
        for work in &landing.pieces {
            let end = self.put_on(&repo, &tip, work, landing.swarm, observe)?;
            if let End::Landed { commit } = &end {
                tip.clone_from(commit);
            }
            pieces.push(Answer {
                piece: work.piece.clone(),
                folder: work.folder.clone(),
                all: work.all.clone(),
                end,
            });
        }
        let branch = match tip == landing.tip {
            true => landing.branch.clone(),
            false => Some(self.hold(&repo, landing, &tip)?),
        };
        observe()?;
        Ok(Landed {
            nth: landing.nth,
            tip,
            branch,
            pieces,
        })
    }

    fn put_on(
        &self,
        repo: &Path,
        tip: &str,
        work: &Work,
        swarm: u32,
        observe: Observe<'_>,
    ) -> Result<End, String> {
        let not_landed = |why: String| Ok(End::NotLanded { why });
        let own = changes(repo, &work.base, &work.all)?;
        // Git keeps only the id of its commit, and nobody else has that.
        let is_repository =
            |change: &Change| change.mode == REPOSITORY && change.old_mode != REPOSITORY;
        let repositories: Vec<_> = own.iter().filter(|(_, new)| is_repository(new)).collect();
        if !repositories.is_empty() {
            return not_landed(format!(
                "it made a Git repository of its own inside the project, whose files cannot be joined: {}",
                shown(repositories.into_iter().map(|(path, _)| path))
            ));
        }
        let landed = changes(repo, &work.base, tip)?;
        let clash = own
            .keys()
            .filter(|path| landed.keys().any(|other| meet(path, other)));
        let clash: Vec<_> = clash.collect();
        if !clash.is_empty() {
            return not_landed(format!(
                "others changed the same files since it began: {}",
                shown(clash.into_iter())
            ));
        }
        let tree = self.tree_with(repo, tip, &own, observe)?;
        let message = self.message(repo, tip, work, swarm)?;
        let date = [
            "log",
            "-1",
            "--no-show-signature",
            "--format=%cI",
            &work.all,
        ]
        .map(OsStr::new);
        let date = text(repo, &date)?;
        let names = identity(repo).iter().map(|(name, value)| (*name, *value));
        let dates = ["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"].map(|name| (name, date.as_str()));
        let env: Vec<(&str, &OsStr)> = (names.chain(dates))
            .map(|(name, value)| (name, OsStr::new(value)))
            .collect();
        let args = ["commit-tree", "--no-gpg-sign", &tree, "-p", tip, "-F", "-"];
        let made = run_on(repo, &args.map(OsStr::new), &env, message.as_bytes());
        let made = made.and_then(success)?;
        let commit = String::from_utf8_lossy(&made).trim().to_owned();
        observe()?;
        if changes(repo, tip, &commit)? != own {
            return not_landed("the joined files are not the ones that it changed".into());
        }
        Ok(End::Landed { commit })
    }

    /// The files of `tip` with these changes.
    fn tree_with(
        &self,
        repo: &Path,
        tip: &str,
        changes: &Changes,
        observe: Observe<'_>,
    ) -> Result<String, String> {
        let index = self.index();
        let env = [("GIT_INDEX_FILE", index.as_os_str())];
        // What is gone goes first: a folder can be in the place of a file.
        let mut lines = Vec::new();
        let (gone, there): (Vec<_>, Vec<_>) = changes
            .iter()
            .partition(|(_, change)| change.mode == "000000");
        for (path, change) in gone.into_iter().chain(there) {
            lines.extend(format!("{} {}\t", change.mode, change.object).into_bytes());
            lines.extend(path);
            lines.push(0);
        }
        let git = |args: &[&str], input: &[u8]| {
            let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
            run_on(repo, &args, &env, input).and_then(success)
        };
        git(&["read-tree", tip], b"")?;
        observe()?;
        let tree = git(&["update-index", "-z", "--index-info"], &lines)
            .and_then(|_| git(&["write-tree"], b""));
        observe()?;
        let _ = fs::remove_file(&index);
        let _ = fs::remove_file(index.with_extension("index.lock"));
        Ok(String::from_utf8_lossy(&tree?).trim().to_owned())
    }

    /// A place for a temporary index. Every one is new: a Git command of a runner that was killed
    /// can still be at work.
    fn index(&self) -> PathBuf {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let (process, number) = (std::process::id(), NUMBER.fetch_add(1, Ordering::Relaxed));
        self.run_dir
            .join(format!("landing-{process}-{number}.index"))
    }

    /// What to tell somebody who wonders whether to remove this folder, when all that is in it has
    /// landed, also what is not committed there.
    pub(super) fn landed_as_they_are(&self, folder: &Path, call: &str) -> Option<String> {
        let (all, commit) = self.landed(call.strip_suffix("-0")?).ok()??;
        let index = self.index();
        let git = |args: &[&str]| {
            let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
            run_with(folder, &args, &[("GIT_INDEX_FILE", index.as_os_str())]).and_then(success)
        };
        let looks = ["diff", "--quiet", "--no-ext-diff"];
        let others = ["ls-files", "--others", "--exclude-standard", "-z"];
        let is_same = git(&["read-tree", &all])
            .and_then(|_| git(&looks))
            .and_then(|_| git(&others))
            .is_ok_and(|others| others.is_empty());
        let _ = fs::remove_file(&index);
        is_same.then(|| {
            format!("all files in it have landed as they are, as commit {commit}, so --force loses none of them")
        })
    }

    fn message(&self, repo: &Path, tip: &str, work: &Work, swarm: u32) -> Result<String, String> {
        let one_line = |text: &str| text.replace(char::is_control, " ");
        let mut message = format!(
            "{}\n\nPiece {} by {} {}\n",
            one_line(&work.title),
            work.piece,
            work.worker,
            self.made_by(swarm)
        );
        let commits = rev_list(repo, &[&work.all], &[&work.base, tip])?;
        if !commits.is_empty() {
            let branch = self.branch(&format!("{}-0", work.folder));
            message.push_str(&format!("\nIts own commits, on or near branch {branch}:\n"));
            for commit in commits.iter().take(SUBJECTS) {
                message.push_str(&format!("- {}\n", one_line(&commit.subject)));
            }
            if commits.len() > SUBJECTS {
                message.push_str(&format!("- and {} more\n", commits.len() - SUBJECTS));
            }
        }
        Ok(message)
    }

    /// Let the swarm's branch hold `tip`, and return its name. A branch that somebody else moved
    /// or has checked out is left alone, and another one is made.
    fn hold(&self, repo: &Path, landing: &Landing, tip: &str) -> Result<String, String> {
        let point = |short: &str, old: &str| {
            let name = format!("refs/heads/{short}");
            let why = "talaria: join the work of a swarm";
            let args = ["update-ref", "-m", why, &name, tip, old];
            let moved = checked(repo, &args.map(OsStr::new)).map(drop);
            // A runner that was killed can have done it in this moment.
            moved.or_else(|why| match branch_tip(repo, short)? {
                Some(at) if at == tip => Ok(()),
                _ => Err(why),
            })
        };
        let first = format!("{}{}", self.swarm_branches(), landing.swarm);
        let numbered = (2..).map(|number| format!("{first}-{number}"));
        let names = landing.branch.iter().chain([&first]).cloned();
        for name in names.chain(numbered) {
            let old = match branch_tip(repo, &name)? {
                None => String::new(),
                Some(at) if at == tip => return Ok(name),
                Some(at) if self.is_free(repo, &name, &at, landing)? => at,
                Some(_) => continue,
            };
            point(&name, &old)?;
            return Ok(name);
        }
        Err("there is no name left for the branch of the swarm".into())
    }

    /// Whether this branch, which is `at` that commit, may be moved: nobody has it checked out, and
    /// what it has on top of the recorded tip was made by a landing of this swarm. A runner that was
    /// killed can have done that and not noted it. All of it is made anew from the folders.
    fn is_free(
        &self,
        repo: &Path,
        name: &str,
        at: &str,
        landing: &Landing,
    ) -> Result<bool, String> {
        let grown = ["merge-base", "--is-ancestor", &landing.tip, at].map(OsStr::new);
        if !run(repo, &grown)?.status.success() || is_checked_out(repo, name)? {
            return Ok(false);
        }
        let range = format!("{}..{at}", landing.tip);
        let log = [
            "log",
            "--no-show-signature",
            "--format=%B%x00",
            &range,
            "--",
        ]
        .map(OsStr::new);
        let messages = text(repo, &log)?;
        let mut messages = messages
            .split('\0')
            .map(str::trim)
            .filter(|one| !one.is_empty());
        let made_by = self.made_by(landing.swarm);
        Ok(messages.all(|message| message.lines().any(|line| line.ends_with(&made_by))))
    }

    /// How the line ends that names the maker in the message of a joined commit.
    fn made_by(&self, swarm: u32) -> String {
        format!("in swarm {swarm} of workflow run {}.", self.run_id)
    }

    /// How the names of the branches with the joined work of this run's swarms begin.
    fn swarm_branches(&self) -> String {
        format!("talaria/swarm/{}-", self.run_id)
    }

    /// The commits that `folder`, which began at `base`, has and that are held elsewhere: those that
    /// it began with, by the branch of the swarm, and its own, when they landed and that is in `HEAD`.
    pub(super) fn held_elsewhere(
        &self,
        repo: &Path,
        folder: &str,
        base: &str,
    ) -> Result<Vec<String>, String> {
        // A run without a swarm has no such file.
        if !self.run_dir.join(crate::swarm::board::FILE).exists() {
            return Ok(Vec::new());
        }
        let mut held: Vec<String> = Vec::new();
        let branches = format!("refs/heads/{}*", self.swarm_branches());
        let holder = [
            "for-each-ref",
            "--count=1",
            "--format=%(refname)",
            "--contains",
            base,
            &branches,
        ];
        if !text(repo, &holder.map(OsStr::new))?.is_empty() {
            held.push(base.to_owned());
        }
        if let Some((all, commit)) = self.landed(folder)? {
            let args = ["merge-base", "--is-ancestor", &commit, "HEAD"].map(OsStr::new);
            // It is no error when the commit is gone. Then it is not in HEAD.
            if run(repo, &args)?.status.success() {
                held.push(all);
            }
        }
        let held: Vec<&str> = held.iter().map(String::as_str).collect();
        if held.is_empty() {
            return Ok(Vec::new());
        }
        let commits = rev_list(repo, &held, &["HEAD"])?;
        Ok(commits.into_iter().map(|commit| commit.id).collect())
    }

    /// What the folder of this call had when its piece ended, and the commit that it landed as.
    fn landed(&self, folder: &str) -> Result<Option<(String, String)>, String> {
        let landed = self.finished.get_or_init(|| {
            let records = crate::runner::control::read_records(&self.run_dir);
            let records = records.map_err(|e| e.to_string())?;
            Ok(crate::runner::swarm_work::landed(&self.run_dir, &records))
        });
        Ok(landed.as_ref().map_err(Clone::clone)?.get(folder).cloned())
    }
}

fn is_checked_out(repo: &Path, branch: &str) -> Result<bool, String> {
    let listed = checked(repo, &["worktree", "list", "--porcelain"].map(OsStr::new))?;
    let line = format!("branch refs/heads/{branch}");
    Ok(listed
        .split(|&byte| byte == b'\n')
        .any(|one| one == line.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarm::files::Home;
    use crate::{engine::AgentRequest, swarm::SwarmTurn};

    fn git(folder: &Path, args: &[&str]) -> String {
        let identity = ["-c", "user.name=T", "-c", "user.email=t@example.invalid"];
        let args: Vec<&OsStr> = identity.iter().chain(args).map(OsStr::new).collect();
        text(folder, &args).unwrap_or_else(|e| panic!("git {args:?}: {e}"))
    }
    fn write(folder: &Path, name: &str, text: &str) {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fn commit_all(folder: &Path, message: &str) {
        git(folder, &["add", "-A"]);
        git(folder, &["commit", "-q", "--allow-empty", "-m", message]);
    }

    struct Play {
        temp: tempfile::TempDir,
        repo: PathBuf,
        run: PathBuf,
        provider: GitWorktrees,
        tip: String,
        branch: Option<String>,
        landings: u32,
    }
    fn play() -> Play {
        let temp = tempfile::tempdir().unwrap();
        let root = canonical(temp.path()).unwrap();
        let (repo, run) = (root.join("repo"), root.join("run1"));
        fs::create_dir(&repo).unwrap();
        fs::create_dir(&run).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        for file in ["a", "b", "ui/c", "ui/d", "other"] {
            write(&repo, file, "start\n");
        }
        commit_all(&repo, "start");
        Play {
            provider: GitWorktrees::new(run.clone(), repo.clone(), "run1".into()),
            tip: git(&repo, &["rev-parse", "HEAD"]),
            temp,
            repo,
            run,
            branch: None,
            landings: 0,
        }
    }
    fn digest(number: usize) -> String {
        format!("{number:064x}")
    }
    /// A folder as a turn of a piece gets it.
    fn begins(play: &Play, number: usize) -> PathBuf {
        let turn: AgentRequest = serde_json::from_value(serde_json::json!({
            "call_id": {"digest": digest(number), "occurrence": 0},
            "label": "x", "prompt": "x", "workflow_path": [],
        }))
        .unwrap();
        let turn = AgentRequest {
            swarm: Some(Box::new(SwarmTurn {
                swarm: 1,
                session: 1,
                member: "@one".into(),
                piece: Some("p".into()),
                others: false,
                home: Some(Home::default()),
                start: Some(play.tip.clone()),
            })),
            ..turn
        };
        play.provider.folder_for(&turn).unwrap()
    }
    /// What the runner finds in the folder of a piece that is done.
    fn ends(play: &Play, number: usize, base: &str) -> Work {
        let folder = play.run.join(format!("worktrees/{}-0", digest(number)));
        let branch = format!("talaria/wf/run1/{}-0-saved", digest(number));
        let saved = save_uncommitted(&folder, &branch, "Save").unwrap();
        let all = saved.branch.unwrap_or("HEAD".into());
        Work {
            piece: format!("p{number}"),
            worker: "@one".into(),
            title: format!("Do\nnumber {number}"),
            folder: digest(number),
            base: base.into(),
            all: git(&folder, &["rev-parse", &all]),
        }
    }
    impl Play {
        fn landing(&mut self, pieces: Vec<Work>) -> Landing {
            self.landings += 1;
            Landing {
                swarm: 1,
                nth: self.landings,
                tip: self.tip.clone(),
                branch: self.branch.clone(),
                pieces,
            }
        }
        fn lands(&mut self, pieces: Vec<Work>) -> Landed {
            let landing = self.landing(pieces);
            let landed = self.provider.land(&landing).unwrap();
            (self.tip, self.branch) = (landed.tip.clone(), landed.branch.clone());
            landed
        }
        fn branches(&self) -> String {
            let names = [
                "for-each-ref",
                "--format=%(refname:short)",
                "refs/heads/talaria/swarm",
            ];
            git(&self.repo, &names)
        }
    }

    #[test]
    fn work_lands_as_one_commit_on_a_branch_of_its_own() {
        let mut play = play();
        let start = play.tip.clone();
        let (one, two) = (begins(&play, 1), begins(&play, 2));
        write(&one, "a", "one\n");
        commit_all(&one, "first");
        write(&one, "new", "left uncommitted\n");
        write(&two, "ui/c", "two\n");
        commit_all(&two, "second");
        let works = vec![ends(&play, 1, &start), ends(&play, 2, &start)];
        let landed = play.lands(works);
        let branch = landed.branch.clone().unwrap();
        assert_eq!(branch, "talaria/swarm/run1-1");
        assert_eq!(git(&play.repo, &["rev-parse", &branch]), landed.tip);
        let log = ["log", "--format=%s|%P", &format!("{start}..{branch}")];
        let log = git(&play.repo, &log);
        let End::Landed { commit } = &landed.pieces[0].end else {
            panic!("{landed:?}")
        };
        assert_eq!(log, format!("Do number 2|{commit}\nDo number 1|{start}"));
        let message = git(&play.repo, &["show", "-s", "--format=%B", commit]);
        for part in [
            "Piece p1 by @one in swarm 1 of workflow run run1.",
            "- first",
            &digest(1),
        ] {
            assert!(message.contains(part), "{part}: {message}");
        }
        for (file, text) in [
            ("a", "one"),
            ("new", "left uncommitted"),
            ("ui/c", "two"),
            ("b", "start"),
        ] {
            assert_eq!(
                git(&play.repo, &["show", &format!("{branch}:{file}")]),
                text
            );
        }
        // The checkout is as it was.
        assert_eq!(git(&play.repo, &["rev-parse", "HEAD"]), start);
        assert_eq!(git(&play.repo, &["status", "--porcelain"]), "");
    }

    /// What a worker brings from elsewhere counts as what it did, and what it puts back is no change.
    #[test]
    fn a_foreign_commit_that_is_put_back_takes_nothing_away() {
        let mut play = play();
        let start = play.tip.clone();
        let (one, two) = (begins(&play, 1), begins(&play, 2));
        write(&one, "b", "one\n");
        commit_all(&one, "one");
        write(&two, "a", "two\n");
        commit_all(&two, "two");
        let first = format!("talaria/wf/run1/{}-0", digest(1));
        git(&two, &["merge", "-q", "--no-edit", &first]);
        write(&two, "b", "start\n");
        commit_all(&two, "put back");
        let works = vec![ends(&play, 1, &start), ends(&play, 2, &start)];
        let landed = play.lands(works);
        for (file, text) in [("a", "two"), ("b", "one")] {
            assert_eq!(
                git(&play.repo, &["show", &format!("{}:{file}", landed.tip)]),
                text
            );
        }
    }

    #[test]
    fn what_cannot_be_joined_is_said_and_the_rest_lands() {
        let mut play = play();
        let start = play.tip.clone();
        let folders = [1, 2, 3, 4].map(|number| begins(&play, number));
        write(&folders[0], "a", "one\n");
        write(&folders[1], "a", "other\n");
        // A folder in the place of a file that somebody changed.
        fs::remove_file(folders[2].join("a")).unwrap();
        write(&folders[2], "a/x", "x\n");
        let own = folders[3].join("ui/own");
        fs::create_dir(&own).unwrap();
        git(&own, &["init", "-q"]);
        commit_all(&own, "own");
        git(&folders[3], &["add", "ui/own"]);
        folders.iter().for_each(|folder| commit_all(folder, "work"));
        let works = (1..5).map(|number| ends(&play, number, &start)).collect();
        let landed = play.lands(works);
        let why = |at: usize| match &landed.pieces[at].end {
            End::NotLanded { why } => why.clone(),
            End::Landed { .. } => panic!("{at} landed"),
        };
        assert!(matches!(landed.pieces[0].end, End::Landed { .. }));
        for at in [1, 2] {
            assert_eq!(
                why(at),
                "others changed the same files since it began: `a/x`"
                    .replace("/x", if at == 1 { "" } else { "`, `a/x" })
            );
        }
        assert!(why(3).contains("a Git repository of its own") && why(3).contains("`ui/own`"));
        assert_eq!(
            git(&play.repo, &["show", &format!("{}:a", landed.tip)]),
            "one"
        );
        // Nothing landed at all: the tip and the branch stay.
        let again = vec![ends(&play, 2, &start)];
        let (tip, branch) = (play.tip.clone(), play.branch.clone());
        let landed = play.lands(again);
        assert_eq!((landed.tip, landed.branch), (tip, branch));
    }

    #[test]
    fn a_kill_during_a_join_lands_the_same_commit_once() {
        let mut play = play();
        let start = play.tip.clone();
        for number in [1, 2, 3] {
            let folder = begins(&play, number);
            write(&folder, ["a", "b", "ui/c"][number - 1], "new\n");
            commit_all(&folder, "work");
        }
        let first = ends(&play, 1, &start);
        play.lands(vec![first]);
        let works = vec![ends(&play, 2, &start), ends(&play, 3, &start)];
        let landing = play.landing(works);
        let mut steps = 0;
        let mut ended = Vec::new();
        loop {
            let mut left: u32 = steps;
            let landed = play.provider.land_and(&landing, &mut || {
                left = left.checked_sub(1).ok_or("killed")?;
                Ok(())
            });
            steps += 1;
            match landed {
                Err(why) => assert_eq!(why, "killed"),
                Ok(landed) => {
                    ended.push(landed);
                    break;
                }
            }
            // The next one does all of it, whatever is there.
            ended.push(play.provider.land(&landing).unwrap());
        }
        assert!(steps > 7, "{steps}");
        ended.dedup();
        assert_eq!(ended.len(), 1, "{ended:#?}");
        assert_eq!(play.branches(), "talaria/swarm/run1-1");
        let count = [
            "rev-list",
            "--count",
            &format!("{start}..talaria/swarm/run1-1"),
        ];
        assert_eq!(git(&play.repo, &count), "3");
    }

    /// Git commands of a killed runner can still be at work when the next one lands the same.
    #[test]
    fn two_landings_of_the_same_work_do_not_disturb_each_other() {
        for _ in 0..4 {
            let mut play = play();
            let start = play.tip.clone();
            for number in [1, 2] {
                let folder = begins(&play, number);
                write(&folder, ["a", "b"][number - 1], "new\n");
                commit_all(&folder, "work");
            }
            let works = vec![ends(&play, 1, &start), ends(&play, 2, &start)];
            let landing = play.landing(works);
            let lands = || {
                // Each has its own locks, as another process has.
                let provider =
                    GitWorktrees::new(play.run.clone(), play.repo.clone(), "run1".into());
                provider.land(&landing).unwrap()
            };
            let landed: Vec<Landed> = std::thread::scope(|scope| {
                let both = [scope.spawn(lands), scope.spawn(lands), scope.spawn(lands)];
                both.map(|one| one.join().unwrap()).into()
            });
            assert!(landed.iter().all(|one| *one == landed[0]), "{landed:#?}");
            let is_whole = |piece: &Answer| matches!(piece.end, End::Landed { .. });
            assert!(landed[0].pieces.iter().all(is_whole), "{landed:#?}");
            assert_eq!(play.branches(), "talaria/swarm/run1-1");
        }
    }

    /// The killed runner had joined one piece, and by now another one was done first.
    #[test]
    fn a_landing_that_nobody_noted_leaves_no_branch_behind() {
        let mut play = play();
        let start = play.tip.clone();
        for number in [1, 2] {
            let folder = begins(&play, number);
            write(&folder, ["a", "b"][number - 1], "new\n");
        }
        let killed = play.landing(vec![ends(&play, 1, &start)]);
        play.provider.land(&killed).unwrap();
        play.lands(vec![ends(&play, 2, &start)]);
        play.lands(vec![ends(&play, 1, &start)]);
        assert_eq!(play.branches(), "talaria/swarm/run1-1");
        let log = [
            "log",
            "--format=%s",
            &format!("{start}..talaria/swarm/run1-1"),
        ];
        assert_eq!(git(&play.repo, &log), "Do number 1\nDo number 2");
    }

    #[test]
    fn a_branch_that_somebody_uses_is_left_alone() {
        let mut play = play();
        for (number, use_it) in [
            (1, None),
            (2, Some("moved")),
            (3, Some("checked out")),
            (4, Some("deleted")),
            (5, Some("a commit on it")),
            (6, None),
        ] {
            let folder = begins(&play, number);
            write(&folder, "a", &format!("{number}\n"));
            let old = play.branch.clone().unwrap_or_default();
            let theirs = git(&play.repo, &["rev-parse", "HEAD"]);
            match use_it {
                Some("moved") => drop(git(&play.repo, &["branch", "-f", &old, "HEAD"])),
                Some("checked out") => {
                    let place = play.temp.path().join("look");
                    git(
                        &play.repo,
                        &["worktree", "add", "-q", place.to_str().unwrap(), &old],
                    );
                }
                Some("a commit on it") => {
                    let tree = format!("{old}^{{tree}}");
                    let mine = git(
                        &play.repo,
                        &["commit-tree", "-m", "mine", "-p", &old, &tree],
                    );
                    git(&play.repo, &["branch", "-f", &old, &mine]);
                }
                Some(_) => drop(git(&play.repo, &["branch", "-D", &old])),
                None => {}
            }
            let (base, tip) = (play.tip.clone(), play.tip.clone());
            let work = ends(&play, number, &base);
            play.lands(vec![work]);
            let now = play.branch.clone().unwrap();
            assert_eq!(git(&play.repo, &["rev-parse", &now]), play.tip);
            match use_it {
                Some("moved") => assert_eq!(git(&play.repo, &["rev-parse", &old]), theirs),
                Some("checked out") => assert_eq!(git(&play.repo, &["rev-parse", &old]), tip),
                _ => {}
            }
            let goes_on = ["deleted", ""].contains(&use_it.unwrap_or_default());
            assert_eq!(now == old, goes_on && number > 1, "{number}: {old} {now}");
        }
    }

    /// Landed work that is in HEAD does not keep its folder, and anything else does.
    #[test]
    fn a_folder_whose_work_is_in_head_counts_as_merged() {
        let mut play = play();
        let start = play.tip.clone();
        for number in [1, 2, 3] {
            let folder = begins(&play, number);
            write(&folder, ["a", "b", "ui/c"][number - 1], "new\n");
            commit_all(&folder, "work");
        }
        let works = (1..4).map(|number| ends(&play, number, &start)).collect();
        let landed = play.lands(works);
        // The third had not committed everything.
        let third = play.run.join(format!("worktrees/{}-0", digest(3)));
        git(&third, &["reset", "-q", "--soft", "HEAD~1"]);
        // One that began later and changed nothing stands on commits that HEAD does not have.
        begins(&play, 4);
        let event = crate::engine::EngineEvent::SwarmLanded {
            swarm: 1,
            landed: landed.clone(),
        };
        let line = serde_json::json!({"v": 1, "seq": 1, "at_ms": 0, "t": "engine", "event": event});
        fs::write(play.run.join("journal.jsonl"), format!("{line}\n")).unwrap();
        fs::write(play.run.join(crate::swarm::board::FILE), "").unwrap();
        // Somebody went on in the second folder.
        let second = play.run.join(format!("worktrees/{}-0", digest(2)));
        write(&second, "b", "more\n");
        commit_all(&second, "more");
        let kept = |play: &Play| {
            let provider = GitWorktrees::new(play.run.clone(), play.repo.clone(), "run1".into());
            let entries = provider.clean_up(false, true).unwrap().into_iter();
            let kept = entries.filter(|entry| entry.action == CleanupAction::Kept);
            let digests = kept.map(|entry| entry.worktree.call[63..64].to_owned());
            digests.collect::<Vec<_>>().join("")
        };
        assert_eq!(kept(&play), "123");
        git(&play.repo, &["merge", "-q", "--ff-only", &landed.tip]);
        assert_eq!(kept(&play), "23");
        let reasons = |number: usize| {
            let provider = GitWorktrees::new(play.run.clone(), play.repo.clone(), "run1".into());
            let mut entries = provider.clean_up(false, true).unwrap().into_iter();
            let entry = entries.find(|entry| entry.worktree.call.starts_with(&digest(number)));
            entry.unwrap().reasons.join("; ")
        };
        // Whoever removes the third loses nothing, until somebody writes there.
        let End::Landed { commit } = &landed.pieces[2].end else {
            panic!("{landed:?}")
        };
        let told = format!("have landed as they are, as commit {commit}");
        assert!(reasons(3).contains(&told), "{}", reasons(3));
        for (file, back) in [("ui/c", "new\n"), ("untracked", "")] {
            write(&third, file, "later\n");
            assert!(!reasons(3).contains("landed"), "{}", reasons(3));
            match back {
                "" => fs::remove_file(third.join(file)).unwrap(),
                back => write(&third, file, back),
            }
        }
        assert!(reasons(3).contains(&told));
        assert!(!reasons(2).contains("landed"), "{}", reasons(2));
        let provider = GitWorktrees::new(play.run.clone(), play.repo.clone(), "run1".into());
        for entry in provider.clean_up(false, false).unwrap() {
            let stays = [2, 3]
                .map(digest)
                .iter()
                .any(|one| entry.worktree.call.starts_with(one));
            let expected = [CleanupAction::Removed, CleanupAction::Kept][usize::from(stays)];
            assert_eq!(entry.action, expected, "{entry:?}");
        }
    }

    /// What a commit holds at and below each of these places: modes, blobs and paths.
    fn holds(play: &Play, commit: &str, places: &[&str]) -> String {
        git(
            &play.repo,
            &[&["ls-tree", "-r", commit, "--"], places].concat(),
        )
    }

    /// Workers do anything to their files and with Git. Whatever that was, the tip has everybody's
    /// files byte for byte and with the modes that a commit in the folder would have, and no others.
    #[cfg(unix)]
    #[test]
    fn random_plays_land_what_a_commit_in_the_folder_would_hold() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        // The places of four pieces: a name in both cases, as some disks take them for one.
        const OWN: [[&str; 2]; 4] = [["a", "A"], ["b", "B"], ["ui/c", "ui/C"], ["ui/d", "ui/D"]];
        let mut random = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move |below: usize| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            (random >> 11) as usize % below
        };
        let mut seen = std::collections::BTreeSet::new();
        for round in 0..9 {
            let mut play = play();
            // What Git changes on the way in, and an old commit that was made without it.
            match round % 3 {
                0 => drop(git(&play.repo, &["config", "core.autocrlf", "true"])),
                1 => {
                    let rules = "* text\na/** -text\nui/* eol=crlf working-tree-encoding=UTF-8\n";
                    write(&play.repo, ".gitattributes", rules);
                    commit_all(&play.repo, "rules");
                    play.tip = git(&play.repo, &["rev-parse", "HEAD"]);
                }
                _ => {}
            }
            let start = play.tip.clone();
            let mut at_work: Vec<(usize, usize, String)> = Vec::new();
            let mut waits: Vec<(usize, Work)> = Vec::new();
            let mut expected = OWN.map(|places| holds(&play, &start, &places));
            for number in 1..12 {
                let own = next(OWN.len());
                let is_free = |(other, _): &(usize, Work)| *other != own;
                if at_work.iter().all(|(_, other, _)| *other != own) && waits.iter().all(is_free) {
                    begins(&play, number);
                    at_work.push((number, own, play.tip.clone()));
                }
                if !at_work.is_empty() && next(2) == 0 {
                    let (number, own, base) = at_work.remove(next(at_work.len()));
                    let folder = play.run.join(format!("worktrees/{}-0", digest(number)));
                    for step in 0..=next(6) {
                        let place = folder.join(OWN[own][usize::from(next(6) == 0)]);
                        let text = format!("{number}.{step}\r\nsecond\n");
                        let clear = || match place.symlink_metadata() {
                            Ok(there) if there.is_dir() => fs::remove_dir_all(&place).unwrap(),
                            Ok(_) => fs::remove_file(&place).unwrap(),
                            Err(_) => {}
                        };
                        match next(13) {
                            0 => commit_all(&folder, "all"),
                            1 => drop(git(
                                &folder,
                                &["switch", "-q", "-c", &format!("side-{number}-{step}")],
                            )),
                            2 => drop(git(&folder, &["checkout", "-q", "--detach"])),
                            3 => drop(git(&folder, &["reset", "-q", "--soft", &base])),
                            4 => drop(git(&folder, &["stash", "-q", "-u"])),
                            5 => clear(),
                            6 | 7 => {
                                clear();
                                write(&place, "x", &text);
                                write(&place, "deep/y", "y\n");
                            }
                            8 => {
                                clear();
                                symlink("../nowhere", &place).unwrap();
                            }
                            9 if place.is_file() => {
                                fs::set_permissions(&place, fs::Permissions::from_mode(0o755))
                                    .unwrap();
                            }
                            10 => {
                                let [lower, upper] = OWN[own].map(|name| folder.join(name));
                                if lower.symlink_metadata().is_ok() {
                                    fs::rename(lower, upper).unwrap_or_default();
                                }
                            }
                            _ => {
                                clear();
                                fs::write(&place, &text).unwrap();
                            }
                        }
                    }
                    let work = ends(&play, number, &base);
                    expected[own] = holds(&play, &work.all, &OWN[own]);
                    // Nobody left a mark anywhere else.
                    let differs = changes(&play.repo, &base, &work.all).unwrap();
                    let is_own =
                        |path: &Vec<u8>| OWN[own].iter().any(|place| meet(place.as_bytes(), path));
                    assert!(differs.keys().all(is_own), "{differs:?}");
                    for change in differs.values() {
                        seen.insert(format!("{} {}", change.old_mode, change.mode));
                    }
                    if !differs.is_empty() {
                        waits.push((own, work));
                    }
                }
                if next(3) == 0 && !waits.is_empty() {
                    let works = waits.drain(..).map(|(_, work)| work).collect();
                    let landed = play.lands(works);
                    let is_whole = |piece: &Answer| matches!(piece.end, End::Landed { .. });
                    assert!(landed.pieces.iter().all(is_whole), "{landed:#?}");
                    assert_eq!(OWN.map(|places| holds(&play, &play.tip, &places)), expected);
                }
            }
            let rest = ["other", ".gitattributes"];
            assert_eq!(holds(&play, &play.tip, &rest), holds(&play, &start, &rest));
        }
        for modes in [
            "100644 000000",
            "000000 100644",
            "100644 100755",
            "100644 120000",
            "100644 100644",
        ] {
            assert!(
                seen.contains(modes),
                "the plays never had {modes}: {seen:?}"
            );
        }
    }
}
