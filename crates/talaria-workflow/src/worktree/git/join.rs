//! What the agent worktrees of a run hold, read for a plan to join them. Nothing here changes a
//! ref, an index or a file.

use super::{
    expiry::forgotten_before,
    manage::{StatusEntry, classify_ignored, is_saved_name, parse_status},
    *,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// How many entries of new and ignored folders to look at, for each agent, to find repositories.
const SEARCH_LIMIT: usize = 250_000;
/// The refs that keep a commit, as `for-each-ref` and as `rev-list` name them.
const REFS: [&str; 3] = ["refs/heads", "refs/remotes", "refs/tags"];
pub(crate) const ALL_REFS: [&str; 3] = ["--branches", "--remotes", "--tags"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Commit {
    pub id: String,
    pub subject: String,
}

/// How an agent's folder came to a commit, as the log of its HEAD tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// The entry made the commit.
    Made,
    /// The commit was there, and a fast-forward or a reset took it over.
    Taken,
    /// The folder only had it checked out.
    Seen,
    /// The entry does not say. The commit is the agent's unless another agent's log tells that it
    /// was made there.
    Unclear,
}

/// What an agent's folder holds beside its commits.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct FolderContents {
    pub path: String,
    pub exists: bool,
    /// Tracked files that are changed or staged.
    pub changed: Vec<String>,
    /// New files and folders nobody added, build output aside.
    pub untracked: Vec<String>,
    /// Entries Git ignores, build output aside.
    pub ignored: Vec<String>,
    /// Folders that their name and a file in or beside them mark as build output, ignored or
    /// not. That does not prove that a tool wrote everything in them.
    pub build_output: Vec<String>,
    /// Submodules and other repositories inside the folder. No Git command runs in them.
    pub not_examined: Vec<String>,
}

#[derive(Debug, Default)]
pub(crate) struct AgentTree {
    pub call: String,
    /// The commit the work in its folder began at, its own and what others made for it.
    pub starting_commit: String,
    /// The commit its folder was made from. It can hold work of others.
    pub base: String,
    /// What its folder started with of the work of others.
    pub start: Option<Start>,
    /// What the log of its folder's HEAD tells, oldest first.
    pub steps: Vec<(Step, String)>,
    /// Whether the log tells of every commit the folder was at.
    pub whole_log: bool,
    /// The branch and the commit the folder has checked out.
    pub branch: Option<String>,
    pub tip: Option<String>,
    /// The branch the run made for it, and the commit that is on when there still is one.
    pub run_branch: (String, Option<String>),
    /// The branches with uncommitted changes Talaria saved from the folder, and their commits.
    pub saved: Vec<(String, String)>,
    /// A rebase that stopped in the folder, and the branch it is of when Git names one.
    pub stopped_rebase: Option<String>,
    pub folder: FolderContents,
    /// What could not be read.
    pub problems: Vec<String>,
}

pub(crate) struct Survey {
    pub repo: PathBuf,
    pub trees: Vec<AgentTree>,
    /// Worktree records that cannot be read or do not describe a worktree of this run.
    pub unusable_records: Vec<PathBuf>,
    /// Folders beside the run's worktrees that no record describes.
    pub unrecorded_folders: Vec<PathBuf>,
    /// Branches named like those of this run that no record names, and the commit each is on.
    pub unrecorded_branches: Vec<(String, String)>,
    /// The newest stash entry.
    pub stash: Option<String>,
    /// The time of the oldest entry in the agents' logs, in seconds since 1970.
    pub oldest_entry: Option<u64>,
    /// Git may have removed entries that are older than this, on its own.
    pub forgotten_before: Result<u64, String>,
}

/// Run git for a plan, which must fetch nothing. The settings here keep a trace the user asked for
/// out of the messages.
pub(super) fn look(repo: &Path, args: &[&str]) -> Result<Output, String> {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let quiet = [
        ("GIT_TRACE", "0"),
        ("GIT_TRACE_SETUP", "0"),
        ("GIT_TRACE_PERFORMANCE", "0"),
        ("GIT_TRACE2", "0"),
        ("GIT_TRACE2_EVENT", "0"),
        ("GIT_TRACE2_PERF", "0"),
    ];
    let env: Vec<(&str, &OsStr)> = NO_FETCH
        .into_iter()
        .chain(quiet)
        .map(|(name, value)| (name, OsStr::new(value)))
        .collect();
    run_with(repo, &args, &env)
}

/// What a command of [`look`] printed. A name that is not UTF-8 is shown as well as it can be.
pub(super) fn told(repo: &Path, args: &[&str]) -> Result<String, String> {
    Ok(String::from_utf8_lossy(&success(look(repo, args)?)?).into_owned())
}

/// The commits reachable from `tips` and from none of `not`, oldest first.
pub(crate) fn rev_list(repo: &Path, tips: &[&str], not: &[&str]) -> Result<Vec<Commit>, String> {
    if tips.is_empty() {
        return Ok(Vec::new());
    }
    let mut args = vec!["rev-list", "--topo-order", "--reverse", "--format=%x09%s"];
    args.extend(tips);
    args.push("--not");
    args.extend(not);
    args.push("--");
    // `commit <id>`, then the subject behind a tab.
    let mut commits: Vec<Commit> = Vec::new();
    for line in told(repo, &args)?.lines() {
        if let Some(subject) = line.strip_prefix('\t') {
            if let Some(commit) = commits.last_mut() {
                commit.subject = subject.to_owned();
            }
        } else if let Some(id) = line.strip_prefix("commit ") {
            commits.push(Commit {
                id: id.to_owned(),
                subject: String::new(),
            });
        }
    }
    Ok(commits)
}

/// Those of the commits [`rev_list`] gives that are from before `time`, in seconds since 1970.
pub(crate) fn older_than(
    repo: &Path,
    time: i64,
    tips: &[&str],
    not: &[&str],
) -> Result<BTreeSet<String>, String> {
    if tips.is_empty() || time < 1 {
        return Ok(BTreeSet::new());
    }
    let until = format!("--min-age={}", time - 1);
    let args = [&["rev-list", &until], tips, &["--not"], not, &["--"]].concat();
    Ok(told(repo, &args)?.lines().map(str::to_owned).collect())
}

/// The ref to name for `commit`: one of `known` when it holds the commit, else a branch that
/// ends there, else any, and one of `last` only when no other does. A ref that is no branch is
/// named as `tags/…` or `remotes/…`.
pub(crate) fn holder(
    repo: &Path,
    commit: &str,
    known: &[&str],
    last: &[&str],
) -> Result<Option<String>, String> {
    let contains = format!("--contains={commit}");
    let mut args = vec![
        "for-each-ref",
        "--format=%(objectname) %(refname)",
        &contains,
    ];
    args.extend(REFS);
    Ok(told(repo, &args)?
        .lines()
        .filter_map(|line| line.split_once(" refs/"))
        .min_by_key(|(tip, name)| match name.strip_prefix("heads/") {
            Some(branch) if last.contains(&branch) => 4,
            Some(branch) if known.contains(&branch) => 0,
            Some(_) if *tip == commit => 1,
            Some(_) => 2,
            None => 3,
        })
        .map(|(_, name)| name.strip_prefix("heads/").unwrap_or(name).to_owned()))
}

/// The folders Git keeps worktree data for and the name each has there. The data outlives the
/// folder until `git worktree prune`, so a deleted folder still has its HEAD and its log.
pub(super) fn registered_folders(kept: &Path) -> Result<Vec<(PathBuf, String)>, String> {
    let entries = match fs::read_dir(kept) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot read {}: {e}", kept.display())),
    };
    Ok(entries
        .flatten()
        .filter_map(|entry| {
            // The path of the folder's `.git` file, relative to this data folder in some setups.
            let link = fs::read(entry.path().join("gitdir")).ok()?;
            let link = link.strip_suffix(b"\n").unwrap_or(&link);
            let link = entry.path().join(manage::os_path(link));
            let folder = canonical(link.parent()?).ok()?;
            Some((folder, entry.file_name().into_string().ok()?))
        })
        .collect())
}

/// The name Git keeps the data of `folder` under, as the folder itself tells it. This finds the
/// data of a folder that was moved without Git's knowledge.
fn name_in_folder(kept: &Path, folder: &Path) -> Option<String> {
    let data = git_data(folder).ok()?;
    (data.parent() == Some(kept))
        .then(|| data.file_name()?.to_str().map(str::to_owned))
        .flatten()
}

/// What the log Git keeps of a folder's HEAD tells.
#[derive(Debug, Default)]
struct Trail {
    /// Every commit the folder was at, oldest first.
    steps: Vec<(Step, String)>,
    /// Where the log ends.
    last: Option<String>,
    /// The time of its oldest entry.
    oldest: Option<u64>,
    /// Why it may not tell of every commit.
    gap: Option<&'static str>,
}

/// What a log entry with this action did to come to its commit. Only words Git is known to write
/// tell that; the unit tests have the list.
fn step(action: &str) -> Step {
    let starts = |with: &[&str]| with.iter().any(|start| action.starts_with(start));
    let ends = |with: &[&str]| with.iter().any(|end| action.ends_with(end));
    // Git writes a renamed branch as a move away from its commit and back.
    if starts(&[
        "checkout: moving from ",
        "Branch: renamed ",
        "rebase finished: ",
    ]) {
        return Step::Seen;
    }
    let whole = [
        "initial pull",
        "push",
        "am --abort",
        "cherry-pick: fast-forward",
        "rebase: fast-forward",
        "rebase: updating HEAD",
    ];
    if whole.contains(&action)
        || starts(&[
            "reset: moving to ",
            "branch: Reset to ",
            "branch: Created from ",
        ])
    {
        return Step::Taken;
    }
    // What follows these is the first line of the commit's message, whatever it says. One that
    // begins with `checkout` can also be the start of a rebase in older Git.
    let own = [
        "commit:",
        "commit (",
        "cherry-pick: ",
        "revert: ",
        "am: ",
        "quiltimport: ",
    ];
    if starts(&own) || (starts(&["rebase: "]) && !starts(&["rebase: checkout "])) {
        return Step::Made;
    }
    // A step of a rebase. A pull has its whole command line in front of it.
    let rebase = starts(&["rebase ", "pull "]);
    let phase = |rest: &str| match rest.split_once("): ")? {
        ("start", what) if what.starts_with("checkout ") => Some(Step::Seen),
        ("finish", what) if what.starts_with("returning to ") || what.contains(" onto ") => {
            Some(Step::Seen)
        }
        ("abort", what) if what.starts_with("returning to ") || what == "updating HEAD" => {
            Some(Step::Seen)
        }
        // The merge commit after a reset is written behind the name the reset went to.
        ("reset", what) if what.starts_with('\'') => Some(if what.contains("': ") {
            Step::Made
        } else {
            Step::Taken
        }),
        ("pick" | "reword" | "edit" | "squash" | "fixup" | "merge" | "continue" | "skip", _)
            if rebase =>
        {
            Some(Step::Made)
        }
        _ => None,
    };
    if let Some(step) = action.split(" (").skip(1).find_map(phase) {
        return step;
    }
    if ends(&[
        ": Fast-forward",
        ": Fast-forward (no commit created; -m option ignored)",
        ": fast-forward",
        ": forced-update",
        ": storing head",
        ": storing tag",
        ": storing ref",
        ": updating HEAD",
    ]) {
        Step::Taken
    } else if action.contains(": Merge made by the '") || ends(&[": In-index merge"]) {
        Step::Made
    } else {
        Step::Unclear
    }
}

impl Trail {
    /// Read the text of a HEAD log. Each line is `<old id> <new id> <who> <time> <zone>`, a tab
    /// and the action. An id of zeros stands for no commit. `beyond` gives a commit and those it
    /// is built on, as far as none of the others given holds them.
    fn read(log: &str, start: &str, beyond: impl Fn(&str, &[String]) -> Vec<String>) -> Self {
        let mut trail = Self::default();
        // Where the folder was since it last checked something out.
        let mut places: Vec<String> = Vec::new();
        if log.trim().is_empty() {
            trail.gap = Some("Git keeps no log of what its folder had checked out");
            return trail;
        }
        for (number, line) in log.lines().enumerate() {
            let (entry, action) = line.split_once('\t').unwrap_or((line, ""));
            let time = entry.rsplit(' ').nth(1).and_then(|time| time.parse().ok());
            trail.oldest = trail.oldest.into_iter().chain(time).min();
            let mut ids = entry.split(' ').map(|id| {
                (valid_commit(id) && id.bytes().any(|b| b != b'0')).then(|| id.to_owned())
            });
            let (old, new) = (ids.next().flatten(), ids.next().flatten());
            if number == 0 {
                // A new worktree starts with no commit and gets its starting commit first.
                if old.is_some() || new.as_deref() != Some(start) {
                    trail.gap = Some(
                        "the log of what its folder had checked out does not reach back to its start",
                    );
                }
            } else if old.is_some() && old != trail.last {
                trail.gap.get_or_insert(
                    "the log of what its folder had checked out has a gap (entries are missing, or another folder moved its branch)",
                );
            }
            // The commit before a missing entry is still a place the folder was at.
            if let Some(old) = old.clone().filter(|_| old != trail.last) {
                trail.steps.push((Step::Seen, old.clone()));
                places.push(old);
            }
            if let Some(new) = &new {
                // The first entry of a new folder says nothing, and one like `reset: moving to
                // HEAD` goes nowhere.
                let idle = old.as_ref() == Some(new) || (number == 0 && action.is_empty());
                let mut step = if idle { Step::Seen } else { step(action) };
                if step == Step::Taken {
                    // A reset can also go back, which takes nothing over.
                    let taken = beyond(new, &places).into_iter();
                    trail.steps.extend(taken.map(|id| (Step::Taken, id)));
                    step = Step::Seen;
                } else if step == Step::Seen && !idle {
                    places.clear();
                }
                trail.steps.push((step, new.clone()));
                places.push(new.clone());
            }
            trail.last = new;
        }
        trail
    }
}

/// What the worktrees of a run have in common.
struct Shared {
    repo: PathBuf,
    common: PathBuf,
    /// Where Git keeps the data of the repository's worktrees.
    kept: PathBuf,
    /// The worktree folders Git knows, each with the name of its data there.
    registered: Vec<(PathBuf, String)>,
    /// Every local branch and the commit it is on.
    branches: BTreeMap<String, String>,
}

/// The logs that were read: the names of their worktrees and the time of the oldest entry.
#[derive(Default)]
struct Read {
    names: Vec<String>,
    oldest: Option<u64>,
}

impl GitWorktrees {
    /// Read what the worktrees of this run hold, those of the calls that `wanted` names. A worktree
    /// that cannot be read says so in its own `problems`; the error is for what makes the whole run
    /// unreadable.
    pub(crate) fn survey_of(&self, wanted: impl Fn(&str) -> bool) -> Result<Survey, String> {
        let mut state = self.lock();
        let repo = self.repo(&mut state)?;
        let root = self.worktrees_root()?;
        let (shared, stash) = Self::shared(repo)?;
        let owned = self.owned(&shared.repo);
        let (unusable_records, unrecorded_folders) = without_a_record(&root, &owned)?;
        let prefix = self.branch("");
        let unrecorded_branches = shared
            .branches
            .iter()
            .filter(|(name, _)| name.starts_with(&prefix))
            .filter(|(name, _)| {
                !owned
                    .iter()
                    .any(|(_, side)| side.branch == **name || is_saved_name(&side.branch, name))
            })
            .map(|(name, tip)| (name.clone(), tip.clone()))
            .collect();
        let mut read = Read::default();
        let trees = owned
            .iter()
            .filter(|(_, side)| wanted(&side.call()))
            .map(|(_, side)| self.agent_tree(&shared, &root.join(side.call()), side, &mut read))
            .collect();
        Ok(Survey {
            trees,
            oldest_entry: read.oldest,
            forgotten_before: forgotten_before(&shared.repo, &read.names),
            unusable_records,
            unrecorded_folders,
            unrecorded_branches,
            stash,
            repo: shared.repo,
        })
    }

    /// The repository, what the worktree at `folder` holds, and whether that was made again.
    pub(crate) fn survey_one(&self, folder: &Path) -> Result<(PathBuf, AgentTree, bool), String> {
        let folder = self.agent_folder(folder)?;
        let mut state = self.lock();
        let repo = self.repo(&mut state)?;
        let (_, side, folder) = self.find_owned(&repo, &folder)?;
        let (shared, _) = Self::shared(repo)?;
        let tree = self.agent_tree(&shared, &folder, &side, &mut Read::default());
        Ok((shared.repo, tree, side.again))
    }

    /// What the worktrees have in common, and the newest entry of the stash.
    fn shared(repo: PathBuf) -> Result<(Shared, Option<String>), String> {
        let common = Self::common(&repo)?;
        let kept = common.join("worktrees");
        let format = "--format=%(objectname) %(refname)";
        let listed = told(&repo, &["for-each-ref", format, "refs/heads", "refs/stash"])?;
        let refs = || listed.lines().filter_map(|line| line.split_once(" refs/"));
        let shared = Shared {
            registered: registered_folders(&kept)?,
            branches: refs()
                .filter_map(|(tip, name)| {
                    Some((name.strip_prefix("heads/")?.to_owned(), tip.to_owned()))
                })
                .collect(),
            repo,
            common,
            kept,
        };
        let stash = refs().find(|(_, name)| *name == "stash");
        Ok((shared, stash.map(|(entry, _)| entry.to_owned())))
    }

    fn agent_tree(
        &self,
        shared: &Shared,
        folder: &Path,
        side: &Sidecar,
        read: &mut Read,
    ) -> AgentTree {
        let mut tree = AgentTree {
            call: side.call(),
            starting_commit: match &side.start {
                Some(start) => start.original.clone(),
                None => side.base_commit.clone(),
            },
            base: side.base_commit.clone(),
            start: side.start.clone(),
            folder: FolderContents {
                path: folder.display().to_string(),
                exists: present(folder),
                ..FolderContents::default()
            },
            ..AgentTree::default()
        };
        // A path that leaves the run's worktrees folder is never examined with git.
        let contained = self.path(&tree.call).as_deref() == Ok(folder);
        let readable =
            tree.folder.exists && contained && Self::is_worktree_of(&shared.common, folder);
        let name = shared
            .registered
            .iter()
            .find(|(path, _)| path == folder)
            .map(|(_, name)| name.clone())
            .or_else(|| {
                readable
                    .then(|| name_in_folder(&shared.kept, folder))
                    .flatten()
            });
        if let Err(error) = find_work(shared, side, name.as_deref(), &mut tree, read) {
            tree.problems
                .push(format!("cannot read the commits it left: {error}"));
        }
        if readable {
            if let Err(error) = contents(folder, &mut tree) {
                tree.problems
                    .push(format!("cannot read what its folder holds: {error}"));
            }
        } else if tree.folder.exists {
            tree.problems.push(
                if contained {
                    "its folder is not a git worktree of the source repository, so what it holds is not known"
                } else {
                    "its folder leads outside the run's worktrees folder, so it was not examined"
                }
                .into(),
            );
        }
        tree
    }
}

/// The records in the run's worktrees folder that name no worktree of this run, and the folders
/// there that no record names.
fn without_a_record(
    root: &Path,
    owned: &[(PathBuf, Sidecar)],
) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
    let (mut records, mut folders) = (Vec::new(), Vec::new());
    let cannot = |e: std::io::Error| format!("cannot read {}: {e}", root.display());
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((records, folders)),
        Err(e) => return Err(cannot(e)),
    };
    for entry in entries {
        let entry = entry.map_err(cannot)?;
        let (path, name) = (entry.path(), entry.file_name());
        if path.extension() == Some(OsStr::new("json")) {
            if !owned
                .iter()
                .any(|(file, _)| file.file_name() == Some(&name))
            {
                records.push(path);
            }
        } else if !entry.file_type().is_ok_and(|kind| kind.is_file())
            && !owned.iter().any(|(_, side)| name == *side.call())
        {
            folders.push(path);
        }
    }
    records.sort();
    folders.sort();
    Ok((records, folders))
}

/// The branch and the commit that a worktree has checked out, by the name of its data. Both are
/// `None` on a new branch without a commit.
fn checked_out(repo: &Path, name: &str) -> Result<(Option<String>, Option<String>), String> {
    let head = format!("worktrees/{name}/HEAD");
    let answer = |args: &[&str]| -> Result<Option<String>, String> {
        let output = look(repo, args)?;
        Ok(output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned()))
    };
    let commit = format!("{head}^{{commit}}");
    let tip = answer(&["rev-parse", "--verify", "--quiet", &commit])?;
    let branch = answer(&["symbolic-ref", "--quiet", &head])?
        .and_then(|name| name.strip_prefix("refs/heads/").map(str::to_owned));
    Ok((branch.filter(|_| tip.is_some()), tip))
}

/// Read what tells of the commits an agent left: the log of its folder's HEAD, what the folder has
/// checked out, and the branches the run made for it. `name` is that of the folder's data, when
/// there is any.
fn find_work(
    shared: &Shared,
    side: &Sidecar,
    name: Option<&str>,
    tree: &mut AgentTree,
    read: &mut Read,
) -> Result<(), String> {
    let repo = shared.repo.as_path();
    tree.run_branch = (
        side.branch.clone(),
        shared.branches.get(&side.branch).cloned(),
    );
    let saved = shared.branches.iter();
    let saved = saved.filter(|(name, _)| is_saved_name(&side.branch, name));
    tree.saved = saved
        .map(|(name, tip)| (name.clone(), tip.clone()))
        .collect();
    // `-saved`, then `-saved-2`, `-saved-3` and on past `-saved-10`.
    tree.saved.sort_by_key(|(name, _)| name.len());
    let gap = if let Some(name) = name {
        (tree.branch, tree.tip) = checked_out(repo, name)?;
        let data = shared.kept.join(name);
        let set_aside = set_aside(&data).into_iter();
        tree.problems
            .extend(set_aside.map(|what| format!("{what}, and this plan does not show them")));
        tree.stopped_rebase = stopped_rebase(&data);
        let log = data.join("logs/HEAD");
        let text = if log.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            fs::read(&log).map_err(|e| format!("{}: {e}", log.display()))?
        } else {
            Vec::new()
        };
        let start = side.base_commit.as_str();
        let trail = Trail::read(&String::from_utf8_lossy(&text), start, |id, places| {
            let mut not: Vec<&str> = places.iter().map(String::as_str).collect();
            not.push(start);
            rev_list(repo, &[id], &not).map_or_else(
                |_| vec![id.to_owned()],
                |commits| commits.into_iter().map(|commit| commit.id).collect(),
            )
        });
        read.names.push(name.to_owned());
        read.oldest = read.oldest.into_iter().chain(trail.oldest).min();
        tree.steps = trail.steps;
        let elsewhere = tree.tip.is_some() && tree.tip != trail.last;
        trail.gap.or_else(|| elsewhere.then_some(
            "the log of what its folder had checked out does not end where the folder is (entries are missing, or another folder moved its branch)",
        ))
    } else {
        Some("Git keeps no worktree at its folder any more")
    };
    tree.whole_log = gap.is_none();
    tree.problems.extend(gap.map(|gap| format!(
        "{gap}, so commits it left on another branch or on none may be missing here, and some listed here may be another agent's"
    )));
    Ok(())
}

/// The rebase that stopped in a folder, if one did. `data` is what Git keeps for the folder.
fn stopped_rebase(data: &Path) -> Option<String> {
    let folder = ["rebase-merge", "rebase-apply"]
        .iter()
        .map(|name| data.join(name))
        .find(|folder| folder.is_dir())?;
    // `git am` keeps its patches in the same place.
    if present(&folder.join("applying")) {
        return None;
    }
    let name = fs::read_to_string(folder.join("head-name")).unwrap_or_default();
    let branch = name.trim().strip_prefix("refs/heads/");
    Some(branch.map_or_else(
        || "a rebase".to_owned(),
        |branch| format!("a rebase of branch {branch}"),
    ))
}

/// What to say of uncommitted changes that a rebase or merge took out of the folder and has not
/// put back. `data` is what Git keeps for the folder.
pub(super) fn set_aside(data: &Path) -> Vec<String> {
    [
        "rebase-merge/autostash",
        "rebase-apply/autostash",
        "MERGE_AUTOSTASH",
    ]
    .iter()
    .map(|file| data.join(file))
    .filter(|file| present(file))
    .map(|file| {
        let id = fs::read_to_string(file).unwrap_or_default();
        let id = Some(id.trim()).filter(|id| valid_commit(id));
        let place = id.map_or_else(String::new, |id| format!(" in commit {id}"));
        format!("a rebase or merge that stopped in its folder set uncommitted changes aside{place}")
    })
    .collect()
}

/// Look for repositories in `start`, a path in an agent's `folder`, and in what is below it. Git
/// says nothing of one that lies deeper in a new or an ignored folder, or around tracked files.
/// Links are not followed, and an empty `start` leaves out the folder itself. `left` is how many
/// entries may still be looked at.
pub(super) fn repositories(
    folder: &Path,
    start: PathBuf,
    left: &mut usize,
    found: &mut Vec<String>,
) -> Result<(), String> {
    let mut waiting = vec![start];
    while let Some(inside) = waiting.pop() {
        let entries = fs::read_dir(folder.join(&inside))
            .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            .map_err(|e| format!("cannot look into {}: {e}", inside.display()))?;
        let holds = |name: &str| entries.iter().any(|entry| entry.file_name() == name);
        // One without a checkout has these three in the folder itself.
        let repository = holds(".git") || ["HEAD", "objects", "refs"].into_iter().all(holds);
        if repository && !inside.as_os_str().is_empty() {
            found.push(format!("{}/", inside.display()));
            continue;
        }
        let rest = left.checked_sub(entries.len());
        *left = rest.unwrap_or_default();
        rest.ok_or("its new and ignored folders hold too many files to look for repositories in all of them")?;
        waiting.extend(
            entries
                .iter()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .map(|entry| inside.join(entry.file_name())),
        );
    }
    Ok(())
}

/// A warning that only `status` gave, and not the other command in the same folder. Git can have
/// something to say of its settings in every command. What only `status` says is about the folder.
pub(super) fn new_warning(status: &Output, other: &Output) -> Option<String> {
    let always = String::from_utf8_lossy(&other.stderr);
    let said = String::from_utf8_lossy(&status.stderr);
    let mut said = said.lines();
    said.find(|line| !always.lines().any(|other| other == *line))
        .map(str::to_owned)
}

/// Sort what `git status` reports in an agent's folder, and name the repositories inside it. A
/// command that ran in one of them would read configuration its owner wrote.
fn contents(folder: &Path, tree: &mut AgentTree) -> Result<(), String> {
    let status = look(
        folder,
        &[
            "status",
            "--porcelain",
            "-z",
            "--ignored",
            "--untracked-files=normal",
            // Looking for renames reads files of older commits, which a partial clone may lack.
            "--no-renames",
            // Names a submodule whose checked-out commit changed, and runs nothing in it.
            "--ignore-submodules=dirty",
        ],
    )?;
    let tracked = look(folder, &["ls-files", "--stage", "-z"])?;
    if let Some(warning) = new_warning(&status, &tracked).filter(|_| status.status.success()) {
        tree.problems.push(format!(
            "git status could not look at everything in its folder: {warning}"
        ));
    }
    let found = &mut tree.folder;
    let mut left = SEARCH_LIMIT;
    let shown = |path: &[u8]| manage::os_path(path).to_string_lossy().into_owned();
    for entry in parse_status(&success(status)?) {
        let (path, new) = match entry {
            StatusEntry::Uncommitted { path, new: false } => {
                found.changed.push(shown(&path));
                continue;
            }
            StatusEntry::Uncommitted { path, new: true } => (path, true),
            StatusEntry::Ignored(path) => (path, false),
        };
        if let Some(inside) = path.strip_suffix(b"/") {
            let start = manage::os_path(inside);
            let result = repositories(folder, start, &mut left, &mut found.not_examined);
            // The limit is reached in every folder that follows as well.
            tree.problems
                .extend(result.err().filter(|error| !tree.problems.contains(error)));
        }
        let judged = classify_ignored(folder, &path);
        if judged.holds_no_work() {
            found.build_output.push(judged.path);
        } else if new {
            found.untracked.push(judged.path);
        } else {
            found.ignored.push(judged.path);
        }
    }
    // Without its files the folder is empty, and nothing in it can be missed.
    for entry in success(tracked)?.split(|&b| b == 0) {
        let Some(path) = submodule_path(entry) else {
            continue;
        };
        let name = shown(path);
        let inside = folder.join(manage::os_path(path));
        let holds_nothing = !present(&inside)
            || fs::read_dir(&inside).is_ok_and(|mut entries| entries.next().is_none());
        if !holds_nothing || found.changed.contains(&name) {
            found.not_examined.push(format!("{name}/"));
        }
    }
    // A path with a merge conflict is listed once for each side, and an ignored folder in a new
    // one by itself too.
    found.not_examined.sort();
    found.not_examined.dedup();
    match found.not_examined.as_slice() {
        [] => {}
        [one] => tree.problems.push(format!(
            "{one} is a repository of its own and was not examined"
        )),
        many => tree.problems.push(format!(
            "{} are repositories of their own and were not examined",
            many.join(", ")
        )),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "1111111111111111111111111111111111111111";

    fn id(digit: u8) -> String {
        digit.to_string().repeat(40)
    }
    /// A log with these moves: the old and the new commit, and the action.
    fn log(moves: &[(u8, u8, &str)]) -> String {
        moves
            .iter()
            .map(|(old, new, action)| {
                let who = "Test <t@example.invalid> 1700000000 +0000";
                format!("{} {} {who}\t{action}\n", id(*old), id(*new))
            })
            .collect()
    }

    /// The messages Git writes to the log of `HEAD`, from its source and from running its
    /// commands in versions 2.31, 2.43 and 2.52. Where only some versions write one, it says so.
    /// A command that finds `GIT_REFLOG_ACTION` set writes that in place of its own name. Until
    /// 2.37 Git translated `cherry-pick: fast-forward`, which then reads like a commit's message.
    const MESSAGES: [(Step, &str, &[&str]); 14] = [
        (
            Step::Seen,
            "checked out a commit or a branch",
            &["checkout: moving from a to b"],
        ),
        (
            Step::Seen,
            "renamed the branch, which writes a move to no commit and one back",
            &["Branch: renamed refs/heads/a to refs/heads/b"],
        ),
        (
            Step::Seen,
            "began a rebase at the commit to build on, ended it at the last one, or gave it up",
            &[
                "rebase (start): checkout main",
                "rebase (finish): returning to refs/heads/x",
                "rebase (abort): returning to refs/heads/x",
                "pull --rebase https://example.invalid/x main (start): checkout 1",
                "my tool (finish): returning to refs/heads/x",
                // Until 2.38.
                "rebase (abort): updating HEAD",
                "rebase (continue) (finish): returning to refs/heads/x",
                "rebase finished: returning to refs/heads/x",
                "rebase finished: refs/heads/x onto 1",
                // `--preserve-merges`, until 2.33.
                "rebase -i (start): checkout main",
            ],
        ),
        (
            Step::Taken,
            "reset",
            &[
                "reset: moving to HEAD~1",
                "reset: updating HEAD",
                "my tool: updating HEAD",
            ],
        ),
        (
            Step::Taken,
            "moved the branch it had checked out: `checkout -B`, `switch -C`",
            &["branch: Reset to other", "branch: Created from other"],
        ),
        (
            Step::Taken,
            "went on to a commit that was there",
            &[
                "merge other: Fast-forward",
                "merge other: Fast-forward (no commit created; -m option ignored)",
                "pull -m 'fix: all of it' . other: Fast-forward",
                "my tool: Fast-forward",
                "initial pull",
                "cherry-pick: fast-forward",
                "rebase: fast-forward",
            ],
        ),
        (
            Step::Taken,
            "fetched or pushed into the branch it had checked out",
            &[
                "fetch -q . other:x: fast-forward",
                "fetch -q . +other:x: forced-update",
                "fetch -q . other:x: storing head",
                "fetch -q . v1:refs/heads/x: storing tag",
                "fetch -q . HEAD:x: storing ref",
                "push",
            ],
        ),
        (
            Step::Taken,
            "went back inside a rebase or an am",
            &[
                "rebase (reset): 'onto'",
                // Git starts a new root on an empty commit it makes for that.
                "rebase (reset): '[new root]'",
                "pull --rebase=merges . other (reset): 'onto'",
                "am --abort",
                // `rebase --apply --abort`, until 2.38.
                "rebase: updating HEAD",
            ],
        ),
        (
            Step::Made,
            "committed; the first line of the commit's message follows, whatever it says",
            &[
                "commit: add x",
                "commit (initial): add x",
                "commit (amend): fast-forward",
                "commit (merge): Merge branch 'other'",
                "commit (cherry-pick): add x",
                "commit: Fast-forward",
                "commit: x: fast-forward",
                "commit: (finish): x",
                "commit: checkout: moving (start): x",
                // An empty message.
                "commit:",
                "commit (amend):",
            ],
        ),
        (
            Step::Made,
            "merged",
            &[
                "merge other: Merge made by the 'ort' strategy.",
                "merge other: In-index merge",
                "pull -m 'fix: all of it' . other: Merge made by the 'recursive' strategy.",
                "my tool: Merge made by the 'octopus' strategy.",
            ],
        ),
        (
            Step::Made,
            "applied a commit or a patch",
            &[
                "cherry-pick: add x",
                "cherry-pick: x: fast-forward",
                "revert: Revert \"add x\"",
                "am: add x",
                "am: fast-forward",
                "quiltimport: x.patch",
            ],
        ),
        (
            Step::Made,
            "applied a commit in a rebase",
            &[
                "rebase (pick): add x (start)",
                "rebase (reword): add x",
                "rebase (edit): add x",
                "rebase (squash): add x",
                "rebase (fixup): add x",
                "rebase (merge): Merge branch 'side'",
                "rebase (continue): add x",
                "pull --rebase . other (pick): add x",
                // A merge commit right after a reset. Git writes its subject behind the reset.
                "rebase (reset): 'onto': Merge branch 'topic' into x",
                "pull --rebase=merges . other (reset): 'onto': Merge branch 'topic' into x",
                // Until 2.38, and a few of them in 2.43.
                "rebase (continue) (pick): add x",
                "rebase (skip): Merge branch 'side'",
                "rebase -i (pick): add x",
                "rebase: add x",
            ],
        ),
        (
            Step::Unclear,
            "one of several things: some commits were there and some are new",
            &[
                "filter-branch: rewrite",
                "fast-import",
                "rebase -i (pick)",
                // The start of `rebase --apply` until 2.38, or a commit whose message says that.
                "rebase: checkout main",
                "pull --rebase . other: checkout 1",
                "pull --rebase=merges . other: Merge branch 'side'",
            ],
        ),
        (
            Step::Unclear,
            "whatever `update-ref`, `symbolic-ref` or another tool was told to write",
            &[
                "",
                "text",
                "push the branch",
                "release (start)",
                "my tool",
                "my tool: add x",
                "reset: x",
                "my tool (pick): add x",
                "fix (start): add x",
                // Later versions of Git.
                "replay --onto 1",
                "reword: updating main",
            ],
        ),
    ];

    #[test]
    fn a_message_tells_how_the_folder_came_to_a_commit() {
        let mut wrong = Vec::new();
        for (what, meaning, messages) in MESSAGES {
            for message in messages {
                if step(message) != what {
                    wrong.push(format!(
                        "{message:?} is {:?}, but: {meaning}",
                        step(message)
                    ));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_log_tells_the_agents_commits_from_those_it_looked_at() {
        let trail = Trail::read(
            &log(&[
                (0, 1, ""),
                (1, 1, "reset: moving to HEAD"),
                (1, 2, "commit: a"),
                (2, 3, "commit (amend): a"),
                (3, 7, "checkout: moving from work to older"),
                // What `git stash` and `git reset --hard` write at a commit.
                (7, 7, "reset: moving to HEAD"),
                // A renamed branch goes through no commit at all, and so does a new history.
                (7, 0, "Branch: renamed refs/heads/a to refs/heads/b"),
                (0, 7, "Branch: renamed refs/heads/a to refs/heads/b"),
                (0, 4, "commit (initial): b"),
                // On to what is there, and back to something older.
                (4, 6, "merge other: Fast-forward"),
                (6, 5, "reset: moving to HEAD~1"),
            ]),
            START,
            // The commit 6 is built on 5, and 5 on 4.
            |new, places| {
                let line = [4, 5, 6].map(id);
                let held = line.iter().rposition(|id| places.contains(id));
                let new = line.iter().position(|id| id == new).unwrap();
                let from = held.map_or(0, |held| held + 1);
                line.get(from..=new).unwrap_or_default().to_vec()
            },
        );
        assert_eq!(trail.gap, None);
        use Step::{Made, Seen, Taken};
        let steps = [
            (Seen, 1),
            (Seen, 1),
            (Made, 2),
            (Made, 3),
            (Seen, 7),
            (Seen, 7),
            (Seen, 7),
            (Made, 4),
            (Taken, 5),
            (Taken, 6),
            (Seen, 6),
            (Seen, 5),
        ];
        assert_eq!(trail.steps, steps.map(|(step, digit)| (step, id(digit))));
        assert_eq!(trail.last, Some(id(5)));
        assert_eq!(trail.oldest, Some(1_700_000_000));
    }

    #[test]
    fn a_log_with_missing_entries_says_so_and_still_gives_what_it_names() {
        for (moves, gap) in [
            (&[][..], "keeps no log"),
            (&[(1, 2, "commit: a")], "does not reach back"),
            // Made anew from a branch that had commits already, which nobody made here.
            (
                &[(0, 2, ""), (2, 2, "reset: moving to HEAD")],
                "does not reach back",
            ),
            (&[(0, 1, ""), (2, 1, "checkout: moving")], "are missing"),
        ] {
            let trail = Trail::read(&log(moves), START, |_, _| Vec::new());
            assert!(trail.gap.is_some_and(|why| why.contains(gap)), "{moves:?}");
            let made = moves.first().is_some_and(|entry| entry.2 == "commit: a");
            assert_eq!(
                trail.steps.contains(&(Step::Made, id(2))),
                made,
                "{moves:?}"
            );
            let named = trail.steps.iter().any(|(_, named)| *named == id(2));
            assert_eq!(named, !moves.is_empty(), "{moves:?}");
        }
        // An id that is none never reaches a git command.
        let trail = Trail::read("--all --output=x who\tcommit: a\n", START, |_, _| {
            Vec::new()
        });
        assert!(trail.gap.is_some() && trail.steps.is_empty());
    }

    #[test]
    fn a_search_that_stops_early_says_so() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join("new/a/.git")).unwrap();
        fs::create_dir_all(folder.path().join("new/b/c")).unwrap();
        for (mut left, complete) in [(3, true), (2, false)] {
            let mut found = Vec::new();
            let result = repositories(folder.path(), "new".into(), &mut left, &mut found);
            assert_eq!(result.is_ok(), complete, "{result:?}");
            assert!(found.len() <= 1);
            assert!(!complete || found == ["new/a/"]);
        }
    }
}
