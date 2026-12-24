//! What the agent worktrees of a run hold, read for a plan to join them. Nothing here changes a
//! ref, an index or a file.

use super::{
    manage::{IgnoredKind, StatusEntry, classify_ignored, is_saved_name, parse_status},
    *,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Build output that a plan still names as work: people also keep files of their own in folders
/// with these names, and a project manifest beside one does not prove that a build wrote it.
const MAY_HOLD_WORK: [&str; 2] = ["dist", "build"];
/// How many entries of new and ignored folders to look at, for each agent, to find repositories.
const SEARCH_LIMIT: usize = 250_000;
/// The refs that keep a commit, as `for-each-ref` and as `rev-list` name them.
const REFS: [&str; 3] = ["refs/heads", "refs/remotes", "refs/tags"];
const ALL_REFS: [&str; 3] = ["--branches", "--remotes", "--tags"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Commit {
    pub id: String,
    pub subject: String,
}

/// How a line of work was found, the best claim to it first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum HeadKind {
    /// The folder's log shows that the agent made these commits, or took them over.
    Work,
    /// The branch the run made for the agent holds them, and its folder's log does not tell of
    /// them.
    Rest,
    /// The uncommitted changes Talaria saved from the folder.
    Snapshot,
    /// The folder only had them checked out, as far as its log tells.
    Seen,
}
impl HeadKind {
    /// Whether a log shows who made the commits. Without one, another agent may have.
    pub fn maker_known(self) -> bool {
        matches!(self, Self::Work | Self::Snapshot)
    }
}

/// One line of an agent's work, by its newest commit.
#[derive(Clone, Debug)]
pub(crate) struct Head {
    /// `None` when no ref holds the commits.
    pub branch: Option<String>,
    pub tip: String,
    pub kind: HeadKind,
    /// The commits since the agent's starting commit, oldest first.
    pub commits: Vec<Commit>,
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
    pub starting_commit: String,
    pub heads: Vec<Head>,
    /// Every commit the folder had checked out, or built on, that no ref holds, oldest first.
    pub loose: Vec<Commit>,
    /// The commits made here, or taken over, by the folder's log, newest first.
    pub own: Vec<String>,
    /// Those that no ref holds, with the ones they are built on.
    pub built: BTreeSet<String>,
    /// Commits the folder had checked out that a ref holds and no head reaches.
    pub visited: Vec<String>,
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
    pub has_stash: bool,
}

/// Run git for a plan. A partial clone fetches an object it lacks when a command needs one,
/// which a plan must not do. Older Git does not know the first setting, and the second one
/// allows no transport at all. The others keep a trace the user asked for out of the messages.
fn look(repo: &Path, args: &[&str]) -> Result<Output, String> {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let env = [
        ("GIT_NO_LAZY_FETCH", "1"),
        ("GIT_ALLOW_PROTOCOL", ""),
        ("GIT_TRACE", "0"),
        ("GIT_TRACE_SETUP", "0"),
        ("GIT_TRACE_PERFORMANCE", "0"),
        ("GIT_TRACE2", "0"),
        ("GIT_TRACE2_EVENT", "0"),
        ("GIT_TRACE2_PERF", "0"),
    ];
    run_with(
        repo,
        &args,
        &env.map(|(name, value)| (name, OsStr::new(value))),
    )
}

/// What a command of [`look`] printed. A name that is not UTF-8 is shown as well as it can be.
fn told(repo: &Path, args: &[&str]) -> Result<String, String> {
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

/// The commits reachable from `tips` that neither `start` nor any ref holds, oldest first.
fn unheld(repo: &Path, tips: &[&str], start: &str) -> Result<Vec<Commit>, String> {
    let mut held = vec![start];
    held.extend(ALL_REFS);
    rev_list(repo, tips, &held)
}

/// The ref to name for `commit`: one of `known` when it holds the commit, else a branch that
/// ends there, else any. A ref that is no branch is named as `tags/…` or `remotes/…`.
pub(crate) fn holder(repo: &Path, commit: &str, known: &[&str]) -> Result<Option<String>, String> {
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
            Some(branch) if known.contains(&branch) => 0,
            Some(_) if *tip == commit => 1,
            Some(_) => 2,
            None => 3,
        })
        .map(|(_, name)| name.strip_prefix("heads/").unwrap_or(name).to_owned()))
}

/// The folders Git keeps worktree data for and the name each has there. The data outlives the
/// folder until `git worktree prune`, so a deleted folder still has its HEAD and its log.
fn registered_folders(kept: &Path) -> Result<Vec<(PathBuf, String)>, String> {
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
    let args: [&OsStr; 2] = ["rev-parse".as_ref(), "--absolute-git-dir".as_ref()];
    let data = path_output(&checked(folder, &args).ok()?).ok()?;
    (data.parent() == Some(kept))
        .then(|| data.file_name()?.to_str().map(str::to_owned))
        .flatten()
}

/// What the log Git keeps of a folder's HEAD tells, newest first.
#[derive(Debug, Default)]
struct Trail {
    /// Commits that the agent made there or took over, for example by a merge.
    own: Vec<String>,
    /// The other commits that were checked out.
    visited: Vec<String>,
    /// Where the log ends.
    last: Option<String>,
    /// Why it may not tell of every commit.
    gap: Option<&'static str>,
}

/// Whether a log entry only moved HEAD to a commit that was there. Any other entry counts as
/// work of the agent, also one written by a tool this does not know.
fn only_moves(action: &str) -> bool {
    let verb = action.split(": ").next().unwrap_or_default();
    // Git writes a renamed branch as a move away from its commit and back.
    matches!(verb, "checkout" | "Branch")
        || [" (start)", " (finish)", " (abort)"]
            .iter()
            .any(|step| verb.ends_with(step))
}

impl Trail {
    /// Read the text of a HEAD log. Each line is `<old id> <new id> <who and when>`, a tab and
    /// the action. An id of zeros stands for no commit. `holds` tells whether one of the commits
    /// is, or is built on, the other.
    fn read(log: &str, start: &str, holds: impl Fn(&[String], &str) -> bool) -> Self {
        let mut trail = Self::default();
        // Where the folder was since it last checked something out.
        let mut places: Vec<String> = Vec::new();
        if log.trim().is_empty() {
            trail.gap = Some("Git keeps no log of what its folder had checked out");
            return trail;
        }
        for (number, line) in log.lines().enumerate() {
            let (entry, action) = line.split_once('\t').unwrap_or((line, ""));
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
            if old != trail.last {
                trail.visited.extend(old.clone());
                places.extend(old.clone());
            }
            // The first entry of a new folder says nothing, one like `reset: moving to HEAD` goes
            // nowhere, and a reset can go back. None of them makes a commit the agent's own.
            let idle = old == new || (number == 0 && action.is_empty());
            let moves = only_moves(action);
            let back = |new: &String| action.starts_with("reset: ") && holds(&places, new);
            if idle || moves || new.as_ref().is_some_and(back) {
                trail.visited.extend(new.clone());
            } else {
                trail.own.extend(new.clone());
            }
            if moves {
                places.clear();
            }
            places.extend(new.clone());
            trail.last = new;
        }
        trail.own.reverse();
        trail.visited.reverse();
        trail
    }
}

/// What the worktrees of a run have in common.
struct Shared {
    repo: PathBuf,
    /// Where Git keeps the data of the repository's worktrees.
    kept: PathBuf,
    /// The worktree folders Git knows, each with the name of its data there.
    registered: Vec<(PathBuf, String)>,
    /// Every local branch and the commit it is on.
    branches: BTreeMap<String, String>,
}

impl GitWorktrees {
    /// Read what every worktree of this run holds. A worktree that cannot be read says so in its
    /// own `problems`; the error is for what makes the whole run unreadable.
    pub(crate) fn survey(&self) -> Result<Survey, String> {
        let mut state = self.lock();
        let repo = self.repo(&mut state)?;
        let root = self.worktrees_root()?;
        let kept = Self::common(&repo)?.join("worktrees");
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
            kept,
        };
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
        let mut trees: Vec<AgentTree> = owned
            .iter()
            .map(|(_, side)| self.agent_tree(&shared, &root.join(side.call()), side))
            .collect();
        give_to_makers(&shared.repo, &mut trees);
        Ok(Survey {
            trees,
            unusable_records,
            unrecorded_folders,
            unrecorded_branches,
            has_stash: refs().any(|(_, name)| name == "stash"),
            repo: shared.repo,
        })
    }

    fn agent_tree(&self, shared: &Shared, folder: &Path, side: &Sidecar) -> AgentTree {
        let mut tree = AgentTree {
            call: side.call(),
            starting_commit: side.base_commit.clone(),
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
            tree.folder.exists && contained && Self::is_repo_worktree(folder, &shared.repo);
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
        if let Err(error) = find_work(shared, side, name.as_deref(), &mut tree) {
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

/// A folder can end on commits that no ref holds and another agent made. List them as the work of
/// each agent whose log made them or took them over.
fn give_to_makers(repo: &Path, trees: &mut [AgentTree]) {
    let ends: BTreeSet<String> = trees
        .iter()
        .flat_map(|tree| &tree.heads)
        .filter(|head| head.branch.is_none())
        .flat_map(|head| head.commits.iter().map(|commit| commit.id.clone()))
        .collect();
    for tree in trees {
        let mut covered: BTreeSet<String> = BTreeSet::new();
        for id in tree.own.iter().filter(|id| ends.contains(*id)) {
            if covered.contains(id) {
                continue;
            }
            match unheld(repo, &[id], &tree.starting_commit) {
                Ok(commits) => {
                    covered.extend(commits.iter().map(|commit| commit.id.clone()));
                    tree.heads.push(Head {
                        branch: None,
                        tip: id.clone(),
                        kind: HeadKind::Work,
                        commits,
                    });
                }
                Err(error) => tree
                    .problems
                    .push(format!("cannot read the commits of {id}: {error}")),
            }
        }
        tree.heads.sort_by_key(|head| head.kind);
    }
}

/// Find the commits an agent left: those the log of its folder's HEAD tells of, and those on the
/// branches the run made for it. `name` is that of the folder's data, when there is any.
fn find_work(
    shared: &Shared,
    side: &Sidecar,
    name: Option<&str>,
    tree: &mut AgentTree,
) -> Result<(), String> {
    let repo = shared.repo.as_path();
    let start = side.base_commit.as_str();
    let (mut branch, mut tip) = (None, None);
    let mut trail = if let Some(name) = name {
        (branch, tip) = checked_out(repo, name)?;
        let data = shared.kept.join(name);
        tree.problems.extend(set_aside(&data));
        tree.stopped_rebase = stopped_rebase(&data);
        let log = data.join("logs/HEAD");
        let text = if log.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            fs::read(&log).map_err(|e| format!("{}: {e}", log.display()))?
        } else {
            Vec::new()
        };
        Trail::read(&String::from_utf8_lossy(&text), start, |places, id| {
            let places: Vec<&str> = places.iter().map(String::as_str).collect();
            rev_list(repo, &[id], &places).is_ok_and(|rest| rest.is_empty())
        })
    } else {
        Trail {
            gap: Some("Git keeps no worktree at its folder any more"),
            ..Trail::default()
        }
    };
    if tip.is_some() && tip != trail.last {
        trail.gap.get_or_insert(
            "the log of what its folder had checked out does not end where the folder is (entries are missing, or another folder moved its branch)",
        );
    }
    if let Some(gap) = trail.gap {
        tree.problems.push(format!(
            "{gap}, so commits it left on another branch or on none may be missing here, and some listed here may be another agent's"
        ));
    }
    let ids = |commits: &[Commit]| -> BTreeSet<String> {
        commits.iter().map(|commit| commit.id.clone()).collect()
    };
    let own = trail.own.iter().map(String::as_str);
    tree.built = ids(&unheld(repo, &own.clone().collect::<Vec<_>>(), start)?);
    let places = own.chain(trail.visited.iter().chain(&tip).map(String::as_str));
    tree.loose = unheld(repo, &places.collect::<Vec<_>>(), start)?;
    // What has its place already: the starting commit, and commits that no ref holds.
    let mut seen = ids(&tree.loose);
    let on_none = tip.clone().filter(|tip| seen.contains(tip));
    seen.insert(start.to_owned());
    let known = [branch.as_deref().unwrap_or_default(), &side.branch];
    // The newest commit of a line of work brings the ones before it.
    for id in &trail.own {
        if seen.insert(id.clone()) {
            let commits = rev_list(repo, &[id], &[start])?;
            seen.extend(ids(&commits));
            tree.heads.push(Head {
                branch: holder(repo, id, &known)?,
                tip: id.clone(),
                kind: HeadKind::Work,
                commits,
            });
        }
    }
    tree.heads.reverse();
    if let Some(tip) = on_none {
        tree.heads.push(Head {
            branch: None,
            commits: unheld(repo, &[&tip], start)?,
            tip,
            kind: HeadKind::Seen,
        });
    }
    let mut others = Vec::new();
    if let Some(tip) = shared.branches.get(&side.branch) {
        others.push((HeadKind::Rest, Some(side.branch.clone()), tip.clone()));
    }
    // After a gap, the log cannot rule out that the agent made what it had checked out.
    if trail.gap.is_some() {
        let visited = std::mem::take(&mut trail.visited);
        for id in tip.into_iter().chain(visited) {
            if !seen.contains(&id) {
                others.push((HeadKind::Seen, holder(repo, &id, &known)?, id));
            }
        }
    }
    // `-saved`, then `-saved-2`, `-saved-3` and on past `-saved-10`.
    let mut saved: Vec<_> = shared
        .branches
        .iter()
        .filter(|(name, _)| is_saved_name(&side.branch, name))
        .collect();
    saved.sort_by_key(|(name, _)| (name.len(), *name));
    others.extend(
        saved
            .into_iter()
            .map(|(name, tip)| (HeadKind::Snapshot, Some(name.clone()), tip.clone())),
    );
    for (kind, branch, tip) in others {
        if !seen.insert(tip.clone()) {
            continue;
        }
        let mut commits = rev_list(repo, &[&tip], &[start])?;
        seen.extend(ids(&commits));
        if kind == HeadKind::Snapshot && commits.len() > 1 {
            // What the changes were saved on top of is work like any other.
            let changes = commits.split_off(commits.len() - 1);
            tree.heads.push(Head {
                branch: branch.clone(),
                tip: commits[commits.len() - 1].id.clone(),
                kind: HeadKind::Seen,
                commits,
            });
            commits = changes;
        }
        tree.heads.push(Head {
            branch,
            tip,
            kind,
            commits,
        });
    }
    tree.heads.retain(|head| !head.commits.is_empty());
    tree.visited = trail.visited;
    tree.visited.retain(|id| seen.insert(id.clone()));
    tree.own = trail.own;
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
fn set_aside(data: &Path) -> Vec<String> {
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
        format!("a rebase or merge that stopped in its folder set uncommitted changes aside{place}, and this plan does not show them")
    })
    .collect()
}

/// Look for repositories in `start`, a path in an agent's `folder`, and in what is below it. Git
/// says nothing of one that lies deeper in a new or an ignored folder. Links are not followed.
/// `left` is how many entries may still be looked at.
fn repositories(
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
        if holds(".git") || ["HEAD", "objects", "refs"].into_iter().all(holds) {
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
    // Git can have something to say of its settings in every command. What only `status` says is
    // about the folder.
    let always = String::from_utf8_lossy(&tracked.stderr);
    let said = String::from_utf8_lossy(&status.stderr);
    let mut new = said
        .lines()
        .filter(|line| !always.lines().any(|other| other == *line));
    if let Some(warning) = new.next().filter(|_| status.status.success()) {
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
        let name = judged.path.trim_end_matches('/');
        let name = name.rsplit('/').next().unwrap_or(name);
        if judged.kind == IgnoredKind::BuildOutput && !MAY_HOLD_WORK.contains(&name) {
            found.build_output.push(judged.path);
        } else if new {
            found.untracked.push(judged.path);
        } else {
            found.ignored.push(judged.path);
        }
    }
    // `<mode> <id> <stage>`, a tab and the path. The mode is that of a commit in another
    // repository. Without its files the folder is empty, and nothing in it can be missed.
    for entry in success(tracked)?.split(|&b| b == 0) {
        let Some(path) = entry
            .strip_prefix(b"160000 ")
            .and_then(|rest| rest.splitn(2, |&b| b == b'\t').nth(1))
        else {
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

    #[test]
    fn only_a_known_move_is_not_the_agents_work() {
        for action in [
            "checkout: moving from a to b",
            "Branch: renamed refs/heads/a to refs/heads/b",
            "rebase (start): checkout main",
            "rebase (finish): returning to refs/heads/x",
            "rebase -i (abort): returning to refs/heads/x",
            "pull --rebase https://example.invalid/x main (start): checkout 1",
        ] {
            assert!(only_moves(action), "{action}");
        }
        for action in [
            "",
            "commit: checkout: moving (start): x",
            "commit (amend): add x",
            "merge other: Fast-forward",
            "reset: moving to HEAD~1",
            "rebase (pick): add x (start)",
            "a tool git does not know: add x",
        ] {
            assert!(!only_moves(action), "{action}");
        }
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
                (4, 5, "reset: moving to other"),
                (5, 6, "reset: moving to HEAD~1"),
            ]),
            START,
            |places, new| places.contains(&id(5)) && new == id(6),
        );
        assert_eq!(trail.gap, None);
        assert_eq!(trail.own, [5, 4, 3, 2].map(id));
        assert_eq!(trail.visited, [6, 7, 7, 7, 1, 1].map(id));
        assert_eq!(trail.last, Some(id(6)));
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
            let trail = Trail::read(&log(moves), START, |_, _| false);
            assert!(trail.gap.is_some_and(|why| why.contains(gap)), "{moves:?}");
            let made = moves.first().is_some_and(|entry| entry.2 == "commit: a");
            assert_eq!(trail.own.contains(&id(2)), made, "{moves:?}");
            let named = [trail.own, trail.visited].concat();
            assert_eq!(named.contains(&id(2)), !moves.is_empty(), "{moves:?}");
        }
        // An id that is none never reaches a git command.
        let trail = Trail::read("--all --output=x who\tcommit: a\n", START, |_, _| false);
        assert!(trail.gap.is_some());
        assert!(trail.own.is_empty() && trail.visited.is_empty());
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
