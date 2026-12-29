//! Putting the work of a swarm's pieces on its joined line, one commit for each piece.
//!
//! Nothing is checked out and nothing is merged. While a piece works nobody else has its files, so
//! the joined commit has them as they were when it began, and gets them as they are at its end. What
//! the worker did with branches and commits in between makes no difference.
//!
//! Every commit takes its date from the work, so the same landing gives the same commits.

use super::{
    changed::{Changes, NOTHING_IN_COMMON, changes, clash, own_changes},
    join::rev_list,
    manage::{delete_merged, plural, unmerged},
    merge::{branch_tip, tree_of},
    save::identity,
    *,
};
use crate::{
    join::search::{Answers, Step, step},
    runner::swarm_checks::{Checks, In, Ran},
    swarm::{
        files::covers,
        land::{Answer, Check, Checked, End, Failure, Kind, Landed, Landing, Says, Tell, Work},
    },
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::atomic::{AtomicU64, Ordering},
};
use tokio_util::sync::CancellationToken;

/// The mode of a commit of another repository in the place of a folder.
const REPOSITORY: &str = "160000";
/// How many commits of a worker the message of the joined one lists.
const SUBJECTS: usize = 50;
/// What the reflog says of a branch that a landing moved.
const MOVED: &str = "talaria: join the work of a swarm";

fn shown<'a>(paths: impl Iterator<Item = &'a Vec<u8>>) -> String {
    let names: Vec<String> = paths
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .collect();
    crate::swarm::files::names(&names)
}

/// The commits of a landing, from the tip on, and the piece that each of them but the first is of.
struct Line {
    commits: Vec<String>,
    pieces: Vec<usize>,
}

/// Runs the check on the files of a commit, and says whether that was in a new folder.
type Run<'a> = &'a mut dyn FnMut(&str, In) -> Result<(Ran, bool), String>;

/// Called behind each step of a landing. A test ends there as a kill would.
type Observe<'a> = &'a mut dyn FnMut() -> Result<(), String>;

impl GitWorktrees {
    /// Land what `landing` has. It is an error when Git cannot do it at all, and then the same
    /// landing can be tried again: it finds what is there already.
    pub(crate) fn land(
        &self,
        landing: &Landing,
        stop: &CancellationToken,
        running: Tell<'_>,
    ) -> Result<Landed, String> {
        let repo = self.source_root()?;
        let Some(check) = &landing.check else {
            return self.land_and(landing, None, &mut || Ok(()));
        };
        let mut checks = Checks::begin(&repo, &self.run_dir, landing, check, stop, running)?;
        let mut landed = self.land_and(
            landing,
            Some(&mut |commit, place| checks.run(commit, place)),
            &mut || Ok(()),
        )?;
        checks.end(&landed.tip);
        if let Some(checked) = &mut landed.check {
            checked.runs = checks.runs;
            checked.note = checks.note.take();
            checked.took_ms = u64::try_from(checks.took.as_millis()).unwrap_or(u64::MAX);
        }
        Ok(landed)
    }

    fn land_and(
        &self,
        landing: &Landing,
        run: Option<Run<'_>>,
        observe: Observe<'_>,
    ) -> Result<Landed, String> {
        // Nothing else waits for this provider while a check runs.
        let repo = self.source_root()?;
        let works = &landing.pieces;
        let mut ends: BTreeMap<usize, End> = BTreeMap::new();
        let mut line = Line {
            commits: vec![landing.tip.clone()],
            pieces: Vec::new(),
        };
        self.go_on(
            &repo,
            landing,
            0..works.len(),
            &mut line,
            &mut ends,
            observe,
        )?;
        let mut check = None;
        // Work that did not land leaves nothing to check.
        if let (Some(run), Some(asked)) = (run, &landing.check)
            && (works.is_empty() || !line.pieces.is_empty())
        {
            let (says, is_new) = match works.is_empty() {
                true => match run(&landing.tip, In::New)? {
                    (Ran::Passed, is_new) => (Says::Passed, is_new),
                    (Ran::Failed(failure), is_new) => (Says::Failed(failure), is_new),
                    (Ran::Nothing(why), is_new) => (Says::Nothing { why }, is_new),
                },
                false => self.search(&repo, landing, asked, run, &mut line, &mut ends, observe)?,
            };
            check = Some(Checked {
                kind: asked.kind,
                runs: 0,
                took_ms: 0,
                is_new,
                note: None,
                says,
            });
        }
        for (&at, commit) in line.pieces.iter().zip(&line.commits[1..]) {
            let commit = commit.clone();
            ends.insert(at, End::Landed { commit });
        }
        let tip = line.commits.pop().unwrap_or_default();
        let branch = match tip == landing.tip {
            true => landing.branch.clone(),
            false => Some(self.hold(&repo, landing, &tip)?),
        };
        // The line in the journal names them, and their folders are made only later.
        let broke = ends.values().filter_map(|end| match end {
            End::Broke { commit, .. } => Some(commit),
            _ => None,
        });
        // The branch is there for people, and they can delete it at any time. What the next work goes
        // on may not hang on that.
        let joined = branch.is_some().then_some(&tip);
        let held = landing.held.iter().chain(broke).chain(joined);
        self.keep(&repo, landing.swarm, held)?;
        observe()?;
        let answer = |(work, end): (&Work, End)| Answer {
            piece: work.piece.clone(),
            folder: work.folder.clone(),
            all: work.all.clone(),
            end,
        };
        Ok(Landed {
            nth: landing.nth,
            tip,
            branch,
            pieces: works.iter().zip(ends.into_values()).map(answer).collect(),
            check,
        })
    }

    /// Put these pieces on the line, one after the other, those that fit.
    fn go_on(
        &self,
        repo: &Path,
        landing: &Landing,
        pieces: impl IntoIterator<Item = usize>,
        line: &mut Line,
        ends: &mut BTreeMap<usize, End>,
        observe: Observe<'_>,
    ) -> Result<(), String> {
        for at in pieces {
            let tip = &line.commits[line.commits.len() - 1];
            match self.put_on(repo, tip, &landing.pieces[at], landing.swarm, observe)? {
                End::Landed { commit } => {
                    line.commits.push(commit);
                    line.pieces.push(at);
                }
                end => drop(ends.insert(at, end)),
            }
        }
        Ok(())
    }

    /// Run the check on the line. If it fails, find the pieces that make it fail, take them out and
    /// go on with the rest, by the rules by which a join of a run does that.
    ///
    /// The folder that stays can only say that the swarm goes on. A build that is left there from
    /// before can make a check fail, so every answer that blames somebody comes from a new folder.
    #[allow(clippy::too_many_arguments)]
    fn search(
        &self,
        repo: &Path,
        landing: &Landing,
        asked: &Check,
        run: Run<'_>,
        line: &mut Line,
        ends: &mut BTreeMap<usize, End>,
        observe: Observe<'_>,
    ) -> Result<(Says, bool), String> {
        let mut answers: HashMap<String, Answers> = HashMap::new();
        let mut failures: HashMap<String, Failure> = HashMap::new();
        if asked.has_passed {
            let tree = tree_of(repo, &landing.tip)?;
            answers.entry(tree).or_default().passed = 1;
        }
        // `join` looks at the whole first as well.
        if asked.kind == Kind::Quick
            && let Some(whole) = line.commits.last()
        {
            match run(whole, In::Kept)? {
                (Ran::Passed, is_new) => return Ok((Says::Passed, is_new)),
                (Ran::Failed(failure), true) => {
                    let tree = tree_of(repo, whole)?;
                    answers.entry(tree.clone()).or_default().failed = 1;
                    failures.insert(tree, failure);
                }
                _ => {}
            }
        }
        loop {
            let trees = line.commits.iter().map(|commit| tree_of(repo, commit));
            let trees: Vec<String> = trees.collect::<Result<_, _>>()?;
            let answer = |tree: &String| answers.get(tree).copied().unwrap_or_default();
            let all: Vec<(&str, Answers)> = trees
                .iter()
                .map(|tree| (tree.as_str(), answer(tree)))
                .collect();
            let failure = |at: usize| failures.get(&trees[at]).cloned();
            match step(&all) {
                Step::Check(at) => {
                    let answer = match run(&line.commits[at], In::New)?.0 {
                        Ran::Nothing(why) => return Ok((Says::Nothing { why }, true)),
                        Ran::Passed => {
                            answers.entry(trees[at].clone()).or_default().passed += 1;
                            continue;
                        }
                        Ran::Failed(failure) => failure,
                    };
                    answers.entry(trees[at].clone()).or_default().failed += 1;
                    failures.insert(trees[at].clone(), answer);
                }
                Step::Passes => return Ok((Says::Passed, true)),
                Step::StartFails => {
                    if let Some(failure) = failure(trees.len() - 1) {
                        return Ok((Says::Failed(failure), true));
                    }
                    return Err("a check failed without a log".into());
                }
                Step::Blame(at) => {
                    let failure = failure(at + 1).ok_or("a check failed without a log")?;
                    let broke = End::Broke {
                        commit: line.commits[at + 1].clone(),
                        base: line.commits[at].clone(),
                        failure,
                    };
                    ends.insert(line.pieces[at], broke);
                    let rest = line.pieces.split_off(at + 1);
                    line.pieces.pop();
                    line.commits.truncate(at + 1);
                    self.go_on(repo, landing, rest, line, ends, observe)?;
                }
                Step::NoLead(_) | Step::MoreThanFiles => {
                    let why = "passed and failed on the same files".into();
                    return Ok((Says::Nothing { why }, true));
                }
            }
        }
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
        let Some(own) = own_changes(repo, &work.base, &[tip.to_owned()], &work.all)? else {
            return not_landed(NOTHING_IN_COMMON.into());
        };
        let (own, unseen) = (own.changes, own.unseen);
        // Git keeps only the id of its commit, and maybe nobody else has that.
        for (is_new, what) in [
            (
                true,
                "it made a Git repository of its own inside the project, whose files cannot be joined",
            ),
            (
                false,
                "it changed the commit of a submodule, and nobody can tell whether anybody else has that commit",
            ),
        ] {
            let mut these = (own.iter())
                .filter(|(_, new)| new.mode == REPOSITORY && (new.old_mode != REPOSITORY) == is_new)
                .map(|(path, _)| path)
                .peekable();
            if these.peek().is_some() {
                return not_landed(format!("{what}: {}", shown(these)));
            }
        }
        // Its files were looked at when it ended, and meanwhile the joined work has gone on.
        let is_foreign = |path: &&Vec<u8>| {
            let path = String::from_utf8_lossy(path);
            !work.files.iter().any(|own| covers(own, &path))
        };
        let foreign: Vec<_> = own.keys().filter(is_foreign).collect();
        if !foreign.is_empty() {
            return not_landed(format!(
                "it changed files that it may not change: {}",
                shown(foreign.into_iter())
            ));
        }
        if !unseen.is_empty() {
            return not_landed(format!(
                "it went back to an older commit than the one it began at, and others had changed the same files in between: {}",
                shown(unseen.iter())
            ));
        }
        let clash = clash(&own, &changes(repo, &work.base, tip)?);
        if !clash.is_empty() {
            return not_landed(format!(
                "others changed the same files since it began: {}",
                shown(clash.iter())
            ));
        }
        let tree = self.tree_with(repo, tip, &own, observe)?;
        let message = self.message(repo, tip, work, swarm)?;
        let date = [
            "log",
            "-1",
            "--no-show-signature",
            // In words Git cannot read every date again that it can hold.
            "--date=raw",
            "--format=@%cd",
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
            .and_then(|_| git(&["write-tree", "--missing-ok"], b""));
        observe()?;
        let _ = fs::remove_file(&index);
        let _ = fs::remove_file(index.with_extension("index.lock"));
        Ok(String::from_utf8_lossy(&tree?).trim().to_owned())
    }

    /// A place for a temporary index. Every one is new: a Git command of a runner that was killed
    /// can still be at work.
    pub(super) fn index(&self) -> PathBuf {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let (process, number) = (std::process::id(), NUMBER.fetch_add(1, Ordering::Relaxed));
        self.run_dir
            .join(format!("landing-{process}-{number}.index"))
    }

    fn message(&self, repo: &Path, tip: &str, work: &Work, swarm: u32) -> Result<String, String> {
        let one_line = |text: &str| text.replace(char::is_control, " ");
        let mut message = format!(
            "{}\n\nPiece {} by {} in swarm {swarm} of workflow run {}.\n",
            one_line(&work.title),
            work.piece,
            work.worker,
            self.run_id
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
    /// or uses is left alone, and another one is made.
    fn hold(&self, repo: &Path, landing: &Landing, tip: &str) -> Result<String, String> {
        let point = |short: &str, old: &str| {
            let name = format!("refs/heads/{short}");
            let args = [
                "update-ref",
                "--create-reflog",
                "-m",
                MOVED,
                &name,
                tip,
                old,
            ];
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

    /// Whether this branch, which is `at` that commit, may be moved: nobody uses it, and it is at the
    /// recorded tip or where a landing put it. A runner that was killed can have done that and not
    /// noted it, and then all of it is made anew from the folders.
    fn is_free(
        &self,
        repo: &Path,
        name: &str,
        at: &str,
        landing: &Landing,
    ) -> Result<bool, String> {
        if is_in_use(repo, name)? {
            return Ok(false);
        }
        Ok(at == landing.tip || moved_by_landing(repo, name, at))
    }

    /// The branches with the joined work of this swarm. A worker can have merged them.
    pub(crate) fn joined_line(&self, swarm: u32) -> Result<Vec<String>, String> {
        let repo = self.source_root()?;
        let name = format!("refs/heads/{}{swarm}", self.swarm_branches());
        let others = format!("{name}-*");
        let args = ["for-each-ref", "--format=%(refname)", &name, &others];
        let names = text(&repo, &args.map(OsStr::new))?;
        Ok(names.lines().map(str::to_owned).collect())
    }

    /// Let a ref hold each of these commits, and none hold any other for this swarm. Git removes
    /// what nothing holds after a while.
    fn keep<'a>(
        &self,
        repo: &Path,
        swarm: u32,
        commits: impl Iterator<Item = &'a String>,
    ) -> Result<(), String> {
        let place = format!("{}{swarm}/", self.held());
        let commits: BTreeSet<&String> = commits.collect();
        for commit in &commits {
            let args = ["update-ref", &format!("{place}{commit}"), commit];
            checked(repo, &args.map(OsStr::new))?;
        }
        self.let_go(repo, &place, |name| {
            commits.iter().any(|commit| *commit == name)
        })
    }

    /// Remove the refs in `place`, except those with a name that `stays`.
    fn let_go(&self, repo: &Path, place: &str, stays: impl Fn(&str) -> bool) -> Result<(), String> {
        let args = ["for-each-ref", "--format=%(refname)", place];
        for name in text(repo, &args.map(OsStr::new))?.lines() {
            if !name.strip_prefix(place).is_some_and(&stays) {
                checked(repo, &["update-ref", "-d", name].map(OsStr::new))?;
            }
        }
        Ok(())
    }

    /// Let a ref hold what the swarms of this run have joined so far. A run that an older version
    /// began has none for that. A commit that is gone is missed by the next landing, which says so.
    pub(crate) fn hold_joined(&self) -> Result<(), String> {
        let repo = self.source_root()?;
        for (swarm, (tip, _)) in self.joined()? {
            let place = format!("{}{swarm}/{tip}", self.held());
            let _ = checked(&repo, &["update-ref", &place, &tip].map(OsStr::new));
        }
        Ok(())
    }

    /// What each swarm of this run has joined last, and the branch that it told people of.
    fn joined(&self) -> Result<BTreeMap<u32, (String, String)>, String> {
        // A run without a swarm has no such file, and one that nobody has started no journal.
        let files = [crate::swarm::board::FILE, "journal.jsonl"];
        if files.iter().any(|file| !self.run_dir.join(file).exists()) {
            return Ok(BTreeMap::new());
        }
        let records = crate::runner::control::read_records(&self.run_dir);
        let records = records.map_err(|e| e.to_string())?;
        let (_, last) = crate::runner::swarm_work::of_swarms(&self.run_dir, &records);
        let last = last.into_iter();
        Ok(last
            .filter_map(|(swarm, landed)| Some((swarm, (landed.tip, landed.branch?))))
            .collect())
    }

    /// Every folder of this run is gone, or would be in a preview. Nobody goes on with it, so no
    /// commit is held for that, and the branches with its joined work go as well, when `HEAD` has
    /// all of them. What `HEAD` does not have stays, and only `force` lets go of what no branch has.
    /// When nobody hears of it, because there was no folder, nothing goes that a person can see.
    pub(super) fn without_folders(
        &self,
        repo: &Path,
        force: bool,
        dry_run: bool,
        is_told: bool,
    ) -> Result<Rest, String> {
        let mut rest = Rest::default();
        // A run without a swarm has no such file.
        if !self.run_dir.join(crate::swarm::board::FILE).exists() {
            return Ok(rest);
        }
        let joined = self.joined()?;
        let mut stays = BTreeSet::new();
        for (tip, _) in joined.values() {
            let not = ["--not", "HEAD", "--branches", "--tags", "--remotes"];
            let elsewhere = [&["rev-list", "-1", tip], &not[..]].concat();
            let elsewhere: Vec<&OsStr> = elsewhere.into_iter().map(OsStr::new).collect();
            // It is no error when the commit is gone.
            if text(repo, &elsewhere).is_ok_and(|told| !told.is_empty()) {
                let back = format!("git branch <name> {tip}");
                if force && is_told {
                    rest.discarded.push(format!(
                        "joined work that no branch has, at {tip} ({back} restores it)"
                    ));
                } else {
                    stays.insert(tip.clone());
                    rest.kept.push(format!(
                        "joined work kept at {tip}: no branch has it ({back} makes one)"
                    ));
                }
            }
        }
        let branches = if is_told {
            self.swarm_tips(repo)?
        } else {
            Vec::new()
        };
        for (name, tip) in branches {
            let recorded = joined.values().any(|(at, _)| *at == tip);
            let missing = unmerged(repo, &[&tip], &[])?;
            let why = if missing > 0 {
                let commits = plural(missing, "commit");
                format!("{commits} not contained in the source checkout's HEAD")
            } else if is_in_use(repo, &name)? {
                "a folder has it checked out".into()
            } else if !recorded && !moved_by_landing(repo, &name, &tip) {
                "somebody has moved it since the last work was joined".into()
            } else {
                let deleted = if dry_run {
                    Ok(())
                } else {
                    delete_merged(repo, &name, &[])
                };
                match deleted {
                    Ok(()) => {
                        rest.deleted.push(name);
                        continue;
                    }
                    Err(why) => why,
                }
            };
            rest.kept.push(format!("branch {name} kept: {why}"));
        }
        if !dry_run {
            self.let_go(repo, &self.held(), |name| {
                stays.iter().any(|tip| name.ends_with(&format!("/{tip}")))
            })?;
        }
        Ok(rest)
    }

    /// The branches that this run's swarms made for their joined work, and where they are.
    fn swarm_tips(&self, repo: &Path) -> Result<Vec<(String, String)>, String> {
        let start = format!("refs/heads/{}", self.swarm_branches());
        let format = "--format=%(objectname) %(refname)";
        let args = ["for-each-ref", format, &format!("{start}*")];
        let is_number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        let told = text(repo, &args.map(OsStr::new))?;
        let ours = told.lines().filter_map(|line| {
            let (tip, name) = line.split_once(' ')?;
            let mut numbers = name.strip_prefix(&start)?.splitn(2, '-');
            let is_ours = numbers.all(is_number);
            is_ours.then(|| (name["refs/heads/".len()..].to_owned(), tip.to_owned()))
        });
        Ok(ours.collect())
    }

    /// Where the refs are that hold a commit until its piece has begun again.
    fn held(&self) -> String {
        format!("refs/talaria/swarm/{}/", self.run_id)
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
    pub(super) fn landed(&self, folder: &str) -> Result<Option<(String, String)>, String> {
        let landed = self.finished.get_or_init(|| {
            let records = crate::runner::control::read_records(&self.run_dir);
            let records = records.map_err(|e| e.to_string())?;
            Ok(crate::runner::swarm_work::landed(&self.run_dir, &records))
        });
        Ok(landed.as_ref().map_err(Clone::clone)?.get(folder).cloned())
    }
}

/// What becomes of the joined work of a run when its last folder goes.
#[derive(Debug, Default)]
pub(super) struct Rest {
    pub(super) deleted: Vec<String>,
    /// With the reasons.
    pub(super) kept: Vec<String>,
    pub(super) discarded: Vec<String>,
}

/// Whether a landing has put the branch where it is, at that commit.
fn moved_by_landing(repo: &Path, name: &str, at: &str) -> bool {
    let newest = [
        "log",
        "-1",
        "--walk-reflogs",
        "--no-show-signature",
        "--format=%H %gs",
        &format!("refs/heads/{name}"),
        "--",
    ];
    let told = text(repo, &newest.map(OsStr::new));
    told.is_ok_and(|line| line == format!("{at} {MOVED}"))
}

/// Whether a folder has this branch checked out, or will have it again when a rebase or a bisect ends.
fn is_in_use(repo: &Path, branch: &str) -> Result<bool, String> {
    let name = format!("refs/heads/{branch}");
    let listed = checked(repo, &["worktree", "list", "--porcelain"].map(OsStr::new))?;
    let line = format!("branch {name}");
    if listed
        .split(|&byte| byte == b'\n')
        .any(|one| one == line.as_bytes())
    {
        return Ok(true);
    }
    // Git lists the folder without a branch meanwhile, and only these files name it.
    let common = GitWorktrees::common(repo)?;
    let linked = fs::read_dir(common.join("worktrees"));
    let linked = linked.into_iter().flatten().flatten();
    let mut places = linked.map(|entry| entry.path()).chain([common]);
    Ok(places.any(|place| {
        let files = [
            "rebase-merge/head-name",
            "rebase-merge/update-refs",
            "rebase-apply/head-name",
            "BISECT_START",
        ];
        files.iter().any(|file| {
            let told = fs::read(place.join(file)).unwrap_or_default();
            let mut lines = told.split(|&byte| byte == b'\n').map(<[u8]>::trim_ascii);
            lines.any(|line| line == name.as_bytes() || line == branch.as_bytes())
        })
    }))
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::changed::meet;
    use super::*;
    use crate::swarm::files::Home;
    use crate::{engine::AgentRequest, swarm::SwarmTurn};

    pub(in crate::worktree::git) fn git(folder: &Path, args: &[&str]) -> String {
        let identity = ["-c", "user.name=T", "-c", "user.email=t@example.invalid"];
        let args: Vec<&OsStr> = identity.iter().chain(args).map(OsStr::new).collect();
        text(folder, &args).unwrap_or_else(|e| panic!("git {args:?}: {e}"))
    }
    pub(in crate::worktree::git) fn write(folder: &Path, name: &str, text: &str) {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    pub(in crate::worktree::git) fn commit_all(folder: &Path, message: &str) {
        git(folder, &["add", "-A"]);
        git(folder, &["commit", "-q", "--allow-empty", "-m", message]);
    }

    pub(in crate::worktree::git) struct Play {
        temp: tempfile::TempDir,
        pub(in crate::worktree::git) repo: PathBuf,
        pub(in crate::worktree::git) run: PathBuf,
        pub(in crate::worktree::git) provider: GitWorktrees,
        pub(in crate::worktree::git) tip: String,
        pub(in crate::worktree::git) branch: Option<String>,
        landings: u32,
    }
    pub(in crate::worktree::git) fn play() -> Play {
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
    pub(in crate::worktree::git) fn digest(number: usize) -> String {
        format!("{number:064x}")
    }
    /// A folder as a turn of a piece gets it.
    pub(in crate::worktree::git) fn begins(play: &Play, number: usize) -> PathBuf {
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
    pub(in crate::worktree::git) fn ends(play: &Play, number: usize, base: &str) -> Work {
        let folder = play.run.join(format!("worktrees/{}-0", digest(number)));
        let branch = format!("talaria/wf/run1/{}-0-saved", digest(number));
        let saved = save_uncommitted(&folder, &branch, "Save").unwrap();
        let all = saved.branch.unwrap_or("HEAD".into());
        let names = ["diff", "--name-only", "--no-renames", "-z", base, &all];
        let names = git(&folder, &names);
        Work {
            piece: format!("p{number}"),
            worker: "@one".into(),
            title: format!("Do\nnumber {number}"),
            folder: digest(number),
            base: base.into(),
            files: names.split_terminator('\0').map(str::to_owned).collect(),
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
                check: None,
                held: Vec::new(),
                pieces,
            }
        }
        pub(in crate::worktree::git) fn lands(&mut self, pieces: Vec<Work>) -> Landed {
            let landing = self.landing(pieces);
            let landed = self
                .provider
                .land_and(&landing, None, &mut || Ok(()))
                .unwrap();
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

    fn why(landed: &Landed) -> &str {
        match &landed.pieces[0].end {
            End::NotLanded { why } => why,
            _ => "",
        }
    }

    /// Work has landed, and the next worker goes back to an older commit in one of these ways. That
    /// takes nothing away, and what it may have changed without knowing the other work stays out.
    #[test]
    fn a_worker_that_goes_back_takes_no_landed_work_away() {
        const UNSEEN: &str = "it went back to an older commit than the one it began at, and others had changed the same files in between: ";
        let ways: [&[&str]; 9] = [
            &["checkout", "-q", "-b", "NEW", "main"],
            &["checkout", "-q", "--detach", "main"],
            &["reset", "-q", "--hard", "main"],
            &["reset", "-q", "--hard", "work"],
            &["reset", "-q", "--soft", "main"],
            &["merge", "-q", "--no-edit", "main"],
            &["rebase", "-q", "main"],
            &["rebase", "-q", "--force-rebase", "--onto", "main", "HEAD~1"],
            &["checkout", "-q", "--orphan", "NEW"],
        ];
        // The files that each worker changes, and which of them others had changed.
        let workers = [
            (&["ui/c"][..], ""),
            (&["ui/e", "a"], "`a`"),
            (&["b"], "`b`"),
            (&["ui/d/x"], "`ui/d/x`"),
        ];
        for way in ways {
            let mut play = play();
            let start = play.tip.clone();
            // An earlier try, that is not finished.
            let earlier = begins(&play, 1);
            write(&earlier, "other", "earlier\n");
            commit_all(&earlier, "earlier");
            git(&earlier, &["branch", "work"]);
            let first = begins(&play, 2);
            write(&first, "a", "one\n");
            write(&first, "new", "one\n");
            fs::remove_file(first.join("b")).unwrap();
            fs::remove_file(first.join("ui/d")).unwrap();
            write(&first, "ui/d/y", "one\n");
            commit_all(&first, "one");
            play.lands(vec![ends(&play, 2, &start)]);
            let base = play.tip.clone();
            let mut works = Vec::new();
            for (number, (files, _)) in (3..).zip(workers) {
                let folder = begins(&play, number);
                let own = format!("own-{number}");
                let way = way
                    .iter()
                    .map(|word| if *word == "NEW" { own.as_str() } else { *word });
                git(&folder, &way.collect::<Vec<_>>());
                for file in files {
                    let place = folder.join(file);
                    if let Some(there) = place.parent().filter(|there| there.is_file()) {
                        fs::remove_file(there).unwrap();
                    }
                    write(&folder, file, "two\n");
                }
                commit_all(&folder, "two");
                works.push(ends(&play, number, &base));
            }
            let landed = play.lands(works);
            // A merge keeps the line of commits that has the other work, and so does a rebase that
            // has nothing to do.
            let has_left = way.contains(&"--onto") || !["merge", "rebase"].contains(&way[0]);
            let mut expected = std::collections::BTreeMap::from([
                ("a", "one"),
                ("new", "one"),
                ("other", "start"),
                ("ui/c", "start"),
                ("ui/d/y", "one"),
            ]);
            for (at, (files, unseen)) in workers.into_iter().enumerate() {
                let why = match &landed.pieces[at].end {
                    End::NotLanded { why } => why.as_str(),
                    _ => "",
                };
                let reason = match unseen {
                    _ if way.contains(&"--orphan") => NOTHING_IN_COMMON.into(),
                    "" => String::new(),
                    unseen if has_left => format!("{UNSEEN}{unseen}"),
                    _ => String::new(),
                };
                assert_eq!(why, reason, "{way:?} {files:?}");
                if reason.is_empty() {
                    expected.extend(files.iter().map(|file| (*file, "two")));
                    if way.contains(&"work") {
                        expected.insert("other", "earlier");
                    }
                }
            }
            let names = git(&play.repo, &["ls-tree", "-r", "--name-only", &play.tip]);
            let names: Vec<&str> = names.lines().collect();
            assert_eq!(
                names,
                expected.keys().copied().collect::<Vec<_>>(),
                "{way:?}"
            );
            for (name, text) in expected {
                let there = git(&play.repo, &["show", &format!("{}:{name}", play.tip)]);
                assert_eq!(there, text, "{way:?} {name}");
            }
        }
    }

    /// A piece that a check sent back starts at the joined commit that failed, and is compared with
    /// the one before it. What it did at first and gave up is no change either.
    #[test]
    fn a_piece_that_came_back_can_go_back_as_well() {
        // What the worker does, and the files of its piece after that.
        let ways: [(&[&str], [&str; 2]); 3] = [
            (
                &["checkout", "-q", "-b", "fix", "main"],
                ["start", "better"],
            ),
            (&["reset", "-q", "--hard", "HEAD~1"], ["start", "better"]),
            (&["checkout", "-q", "--detach"], ["fails", "better"]),
        ];
        for (way, own) in ways {
            let mut play = play();
            let start = play.tip.clone();
            let (one, two) = (begins(&play, 1), begins(&play, 2));
            write(&one, "a", "one\n");
            write(&two, "ui/c", "fails\n");
            write(&two, "ui/d", "fails\n");
            play.lands(vec![ends(&play, 1, &start)]);
            let base = play.tip.clone();
            // The check takes this one out again.
            let failed = play.landing(vec![ends(&play, 2, &start)]);
            let failed = play.provider.land_and(&failed, None, &mut || Ok(()));
            play.tip = failed.unwrap().tip;
            let again = begins(&play, 3);
            play.tip.clone_from(&base);
            git(&again, way);
            write(&again, "ui/d", "better\n");
            commit_all(&again, "better");
            let landed = play.lands(vec![ends(&play, 3, &base)]);
            assert_eq!(why(&landed), "", "{way:?}");
            for (file, text) in [("a", "one"), ("ui/c", own[0]), ("ui/d", own[1])] {
                let there = git(&play.repo, &["show", &format!("{}:{file}", play.tip)]);
                assert_eq!(there, text, "{way:?} {file}");
            }
        }
    }

    /// Nobody can tell whether the commit that a submodule is at now is anywhere else, also when the
    /// project says that Git shall not tell of it.
    #[test]
    fn another_commit_of_a_submodule_does_not_land() {
        let mut play = play();
        let module = play.repo.join("ui/module");
        fs::create_dir(&module).unwrap();
        git(&module, &["init", "-q"]);
        commit_all(&module, "module");
        let rules = "[submodule \"m\"]\n\tpath = ui/module\n\turl = ./m\n\tignore = all\n";
        write(&play.repo, ".gitmodules", rules);
        commit_all(&play.repo, "module");
        play.tip = git(&play.repo, &["rev-parse", "HEAD"]);
        let start = play.tip.clone();
        let folder = begins(&play, 1);
        let inside = folder.join("ui/module");
        git(&inside, &["init", "-q"]);
        commit_all(&inside, "more");
        write(&folder, "a", "one\n");
        let landed = play.lands(vec![ends(&play, 1, &start)]);
        assert_eq!(
            why(&landed),
            "it changed the commit of a submodule, and nobody can tell whether anybody else has that commit: `ui/module`"
        );
        assert_eq!(play.tip, start);
    }

    /// A partial clone lacks the content of files that nobody opened.
    #[test]
    fn a_file_whose_content_is_not_there_stops_no_landing() {
        let mut play = play();
        write(&play.repo, "far", "far away\n");
        commit_all(&play.repo, "far");
        play.tip = git(&play.repo, &["rev-parse", "HEAD"]);
        let start = play.tip.clone();
        let folder = begins(&play, 1);
        write(&folder, "a", "one\n");
        commit_all(&folder, "one");
        let work = ends(&play, 1, &start);
        let lacks = git(&play.repo, &["rev-parse", "HEAD:far"]);
        let (place, file) = lacks.split_at(2);
        fs::remove_file(play.repo.join(".git/objects").join(place).join(file)).unwrap();
        let landed = play.lands(vec![work]);
        assert_eq!(why(&landed), "");
        assert_eq!(
            git(&play.repo, &["rev-parse", &format!("{}:far", play.tip)]),
            lacks
        );
    }

    #[test]
    fn work_of_any_date_lands_with_that_date() {
        let mut play = play();
        for (number, date) in [(1, "0 +0000"), (2, "7258118400 -0730"), (3, "99999 +1400")] {
            let folder = begins(&play, number);
            write(&folder, "a", &format!("{number}\n"));
            git(&folder, &["add", "-A"]);
            let date = format!("@{date}");
            let env = [("GIT_COMMITTER_DATE", OsStr::new(&date))];
            let commit = [
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@example.invalid",
                "commit",
                "-qm",
                "x",
            ];
            success(run_with(&folder, &commit.map(OsStr::new), &env).unwrap()).unwrap();
            let base = play.tip.clone();
            let landed = play.lands(vec![ends(&play, number, &base)]);
            assert_eq!(why(&landed), "");
            let shown = ["show", "-s", "--date=raw", "--format=@%cd @%ad", &play.tip];
            assert_eq!(git(&play.repo, &shown), format!("{date} {date}"));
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
            end => panic!("{at}: {end:?}"),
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

    /// Its worker merged a commit that was no joined work after all.
    #[test]
    fn a_file_that_a_piece_may_not_change_does_not_land() {
        let mut play = play();
        let start = play.tip.clone();
        let folder = begins(&play, 1);
        write(&folder, "a", "mine\n");
        write(&folder, "other", "foreign\n");
        commit_all(&folder, "work");
        let work = Work {
            files: vec!["a".into()],
            ..ends(&play, 1, &start)
        };
        let landed = play.lands(vec![work]);
        let why = "it changed files that it may not change: `other`";
        assert_eq!(landed.pieces[0].end, End::NotLanded { why: why.into() });
        assert_eq!(landed.tip, start);
    }

    /// The journal names the commit, and the folder that will have it is made only later.
    #[test]
    fn a_commit_is_held_until_its_piece_has_begun_again() {
        let mut play = play();
        fs::write(play.run.join(crate::swarm::board::FILE), "").unwrap();
        let repo = play.repo.clone();
        let refs = || {
            git(
                &repo,
                &["for-each-ref", "--format=%(objectname)", "refs/talaria/"],
            )
        };
        let waits = git(&repo, &["commit-tree", "HEAD^{tree}", "-m", "waits"]);
        for held in [vec![waits.clone()], vec![waits.clone()], vec![]] {
            let mut landing = play.landing(vec![]);
            landing.held.clone_from(&held);
            play.provider
                .land_and(&landing, None, &mut || Ok(()))
                .unwrap();
            assert_eq!(refs(), held.concat());
        }
        let mut landing = play.landing(vec![]);
        landing.held = vec![waits.clone()];
        let done = (play.provider).land_and(&landing, None, &mut || Ok(()));
        done.unwrap();
        play.provider.clean_up(true, true).unwrap();
        assert_eq!(refs(), waits, "that only looked");
        play.provider.clean_up(true, false).unwrap();
        assert_eq!(refs(), "");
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
            let landed = play.provider.land_and(&landing, None, &mut || {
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
            ended.push(
                play.provider
                    .land_and(&landing, None, &mut || Ok(()))
                    .unwrap(),
            );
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
                provider.land_and(&landing, None, &mut || Ok(())).unwrap()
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
        play.provider
            .land_and(&killed, None, &mut || Ok(()))
            .unwrap();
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

    /// A landing that nobody noted moved the branch, and then a person did this to it. Their commit
    /// stays on it, and so does what they are in the middle of.
    #[test]
    fn a_branch_that_a_person_went_on_with_is_not_moved() {
        type Do = fn(&Path, &Path, &str);
        let checkout: Do = |repo, look, branch| {
            git(
                repo,
                &["worktree", "add", "-q", look.to_str().unwrap(), branch],
            );
        };
        // What they did, and whether the branch is free again.
        let ways: [(&str, Do, bool); 8] = [
            ("nothing", |_, _, _| {}, true),
            (
                "copied a message",
                |_, look, branch| {
                    write(look, "theirs", "x\n");
                    git(look, &["add", "-A"]);
                    git(look, &["commit", "-q", "-C", branch]);
                    git(look, &["checkout", "-q", "--detach"]);
                },
                false,
            ),
            (
                "amended",
                |_, look, _| {
                    write(look, "theirs", "x\n");
                    git(look, &["add", "-A"]);
                    git(look, &["commit", "-q", "--amend", "--no-edit"]);
                    git(look, &["checkout", "-q", "--detach"]);
                },
                false,
            ),
            (
                "rebases",
                |_, look, _| {
                    let todo = [
                        "-c",
                        "sequence.editor=echo break >",
                        "rebase",
                        "-q",
                        "-i",
                        "HEAD~1",
                    ];
                    git(look, &todo);
                },
                false,
            ),
            (
                "rebases another way",
                |repo, look, branch| {
                    write(look, "a", "theirs\n");
                    git(look, &["commit", "-qam", "theirs"]);
                    let args = [
                        "-c",
                        "user.name=T",
                        "-c",
                        "user.email=t@example.invalid",
                        "rebase",
                        "--apply",
                        "--onto",
                        "main~1",
                        "HEAD~1",
                    ]
                    .map(OsStr::new);
                    assert!(!run(look, &args).unwrap().status.success());
                    // Back where the landing had put it, as Talaria would have done it.
                    let at = format!("{branch}@{{1}}");
                    git(
                        repo,
                        &[
                            "update-ref",
                            "-m",
                            MOVED,
                            &format!("refs/heads/{branch}"),
                            &at,
                        ],
                    );
                },
                false,
            ),
            (
                "bisects",
                |_, look, _| {
                    git(look, &["bisect", "start", "-q", "HEAD", "HEAD~1"]);
                    git(look, &["checkout", "-q", "--detach"]);
                },
                false,
            ),
            (
                "lost the log",
                |repo, look, branch| {
                    git(look, &["checkout", "-q", "--detach"]);
                    fs::remove_file(repo.join(".git/logs/refs/heads").join(branch)).unwrap();
                },
                false,
            ),
            (
                "looked at it",
                |_, look, _| {
                    git(look, &["checkout", "-q", "--detach"]);
                },
                true,
            ),
        ];
        for (what, act, is_free) in ways {
            let mut play = play();
            write(&play.repo, "a", "second\n");
            commit_all(&play.repo, "second");
            play.tip = git(&play.repo, &["rev-parse", "HEAD"]);
            let start = play.tip.clone();
            for number in [1, 2] {
                let folder = begins(&play, number);
                write(&folder, ["ui/c", "b"][number - 1], "new\n");
            }
            let killed = play.landing(vec![ends(&play, 1, &start)]);
            let branch = play
                .provider
                .land_and(&killed, None, &mut || Ok(()))
                .unwrap()
                .branch
                .unwrap();
            let look = play.temp.path().join("look");
            if what != "nothing" {
                checkout(&play.repo, &look, &branch);
            }
            act(&play.repo, &look, &branch);
            let theirs = git(&play.repo, &["rev-parse", &branch]);
            play.lands(vec![ends(&play, 2, &start)]);
            let now = git(&play.repo, &["rev-parse", &branch]);
            assert_eq!(now != theirs, is_free, "{what}");
            let expected = if is_free {
                branch.clone()
            } else {
                format!("{branch}-2")
            };
            assert_eq!(play.branch.as_deref(), Some(expected.as_str()), "{what}");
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
        assert_eq!(kept(&play), "2");
        let reasons = |number: usize| {
            let provider = GitWorktrees::new(play.run.clone(), play.repo.clone(), "run1".into());
            let mut entries = provider.clean_up(false, true).unwrap().into_iter();
            let entry = entries.find(|entry| entry.worktree.call.starts_with(&digest(number)));
            entry.unwrap().reasons.join("; ")
        };
        // The third goes as well, until somebody writes there.
        assert_eq!(reasons(3), "");
        for (file, back) in [("ui/c", "new\n"), ("untracked", "")] {
            write(&third, file, "later\n");
            assert_eq!(kept(&play), "23");
            let why = reasons(3);
            assert!(
                why.contains("uncommitted") && !why.contains("landed"),
                "{why}"
            );
            match back {
                "" => fs::remove_file(third.join(file)).unwrap(),
                back => write(&third, file, back),
            }
        }
        assert_eq!(kept(&play), "2");
        assert!(!reasons(2).contains("landed"), "{}", reasons(2));
        let provider = GitWorktrees::new(play.run.clone(), play.repo.clone(), "run1".into());
        for entry in provider.clean_up(false, false).unwrap() {
            let stays = entry.worktree.call.starts_with(&digest(2));
            let expected = [CleanupAction::Removed, CleanupAction::Kept][usize::from(stays)];
            assert_eq!(entry.action, expected, "{entry:?}");
        }
    }

    /// Whatever lands together: what makes the check fail comes out, with the joined commit that
    /// failed, and all the rest lands. Two that only fail together: the later one comes out.
    #[test]
    fn a_check_takes_out_the_work_that_breaks_it_and_nothing_else() {
        // What each piece writes: good work, bad work, or one half of a pair that does not fit.
        for (plan, broke) in [
            ("ggg", ""),
            ("gbg", "2"),
            ("bgg", "1"),
            ("ggb", "3"),
            ("bgb", "13"),
            ("bbb", "123"),
            ("xgx", "3"),
            ("xbx", "23"),
        ] {
            for has_passed in [false, true] {
                let mut play = play();
                let start = play.tip.clone();
                let files = ["a", "b", "ui/c"];
                for (at, what) in plan.chars().enumerate() {
                    write(&begins(&play, at + 1), files[at], &format!("{what}\n"));
                }
                let works = (1..4).map(|number| ends(&play, number, &start)).collect();
                let mut landing = play.landing(works);
                landing.check = Some(Check {
                    kind: crate::swarm::land::Kind::Quick,
                    command: "test".into(),
                    has_passed,
                    has_answered: false,
                    usual_ms: None,
                });
                let repo = play.repo.clone();
                let mut runs = 0;
                let mut run = |commit: &str, _: In| {
                    runs += 1;
                    let texts =
                        files.map(|file| git(&repo, &["show", &format!("{commit}:{file}")]));
                    let is_bad = texts.iter().any(|text| text == "b")
                        || texts.iter().filter(|text| *text == "x").count() == 2;
                    let ran = match is_bad {
                        false => Ran::Passed,
                        true => Ran::Failed(Failure {
                            exit: Some(1),
                            log: commit.into(),
                            tail: String::new(),
                        }),
                    };
                    Ok((ran, true))
                };
                let landed = play
                    .provider
                    .land_and(&landing, Some(&mut run), &mut || Ok(()))
                    .unwrap();
                assert_eq!(landed.check.unwrap().says, Says::Passed, "{plan}");
                let mut out = String::new();
                // The answers come in the order in which the work was joined. So the folder of a
                // piece that comes back has the work of those that landed before it, and no other.
                let mut before = Vec::new();
                for (at, piece) in landed.pieces.iter().enumerate() {
                    match &piece.end {
                        End::Landed { commit } => before.push(commit.clone()),
                        End::Broke {
                            commit,
                            base,
                            failure,
                        } => {
                            out.push_str(&(at + 1).to_string());
                            assert_eq!(&failure.log, commit);
                            let has = ["rev-list", "--reverse", &format!("{start}..{base}")];
                            let has = git(&repo, &has);
                            assert_eq!(has.lines().collect::<Vec<_>>(), before, "{plan}");
                            let own = changes(&repo, base, commit).unwrap();
                            assert_eq!(own, changes(&repo, &start, &piece.all).unwrap());
                        }
                        end => panic!("{plan}: {end:?}"),
                    }
                }
                assert_eq!(out, broke, "{plan}");
                let count = ["rev-list", "--count", &format!("{start}..{}", landed.tip)];
                assert_eq!(git(&repo, &count), (3 - broke.len()).to_string());
                if plan == "ggg" {
                    assert_eq!(runs, 1);
                }
            }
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
