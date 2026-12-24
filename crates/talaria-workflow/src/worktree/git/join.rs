//! What the agent worktrees of a run hold, read for a plan to join them. Nothing here changes a
//! ref, an index or a file.

use super::{
    manage::{IgnoredKind, StatusEntry, classify_ignored, is_saved_name, status_entries},
    *,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Build output that a plan still names as work: people also keep files of their own in folders
/// with these names, and a project manifest beside one does not prove that a build wrote it.
const MAY_HOLD_WORK: [&str; 2] = ["dist", "build"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Commit {
    pub id: String,
    pub subject: String,
}

/// What kind of place a commit was found in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeadKind {
    /// The branch the run made, or what the agent had checked out in its folder.
    Work,
    /// A branch Talaria saved uncommitted work to.
    Snapshot,
    /// Commits the agent made in its folder and left on no branch.
    Unreferenced,
}

/// One commit whose history holds an agent's work.
#[derive(Clone, Debug)]
pub(crate) struct Head {
    /// `None` for commits on no branch.
    pub branch: Option<String>,
    pub tip: String,
    pub kind: HeadKind,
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
    /// Folders the files in them prove to be build output, ignored or not.
    pub build_output: Vec<String>,
}

pub(crate) struct AgentTree {
    pub call: String,
    pub starting_commit: String,
    pub heads: Vec<Head>,
    /// What the folder has checked out when the agent made none of it: another branch it looked
    /// at last, for example. The branch is `None` for a detached HEAD.
    pub not_its_own: Option<(Option<String>, String)>,
    /// Every commit the agent made in this folder, those it replaced afterwards included.
    pub made: Vec<String>,
    pub folder: FolderContents,
    /// What could not be read.
    pub problems: Vec<String>,
}

pub(crate) struct Survey {
    pub repo: PathBuf,
    pub trees: Vec<AgentTree>,
    /// Worktree records that cannot be read or do not describe a worktree of this run.
    pub unusable_records: Vec<String>,
    /// Branches of this run that no worktree record accounts for.
    pub unrecorded_branches: Vec<String>,
}

/// One entry of a reflog.
struct Step {
    id: String,
    action: String,
}

/// What an agent did between two checkouts.
struct Visit {
    /// The branch the checkout that ended this visit names, or the commit of a detached HEAD.
    name: String,
    arrived: String,
    tip: String,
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
    let args: Vec<&OsStr> = args.into_iter().map(OsStr::new).collect();
    let listed = checked(repo, &args)?;
    // `commit <id>`, then the subject behind a tab.
    let mut commits: Vec<Commit> = Vec::new();
    for line in String::from_utf8_lossy(&listed).lines() {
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

/// Every local branch and the commit it is on.
fn branches(repo: &Path) -> Result<BTreeMap<String, String>, String> {
    let listed = text(
        repo,
        &[
            "for-each-ref".as_ref(),
            "--format=%(objectname) %(refname)".as_ref(),
            "refs/heads".as_ref(),
        ],
    )?;
    Ok(listed
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter_map(|(tip, name)| {
            Some((name.strip_prefix("refs/heads/")?.to_owned(), tip.to_owned()))
        })
        .collect())
}

/// The folders Git keeps worktree data for and the name each has there. The data outlives the
/// folder until `git worktree prune`, so a deleted folder still has its HEAD and its reflog.
fn registered_folders(repo: &Path) -> Result<Vec<(PathBuf, String)>, String> {
    let kept = GitWorktrees::common(repo)?.join("worktrees");
    let entries = match fs::read_dir(&kept) {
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

/// The reflog of `head`, oldest entry first; empty when Git keeps none.
fn reflog(repo: &Path, head: &str) -> Result<Vec<Step>, String> {
    let listed = checked(
        repo,
        &[
            "log".as_ref(),
            "--walk-reflogs".as_ref(),
            // `log.showSignature` would start the program that checks signatures.
            "--no-show-signature".as_ref(),
            "--format=%H %gs".as_ref(),
            head.as_ref(),
            "--".as_ref(),
        ],
    )?;
    let mut steps: Vec<Step> = String::from_utf8_lossy(&listed)
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(id, action)| Step {
            id: id.to_owned(),
            action: action.to_owned(),
        })
        .collect();
    steps.reverse();
    Ok(steps)
}

/// The branch or commit a checkout left, from its reflog entry.
fn left_by(action: &str) -> Option<&str> {
    action
        .strip_prefix("checkout: moving from ")?
        .split(' ')
        .next()
}

/// Whether this reflog entry made a new commit, rather than moving to one that was there.
fn makes_a_commit(action: &str) -> bool {
    let (verb, detail) = action.split_once(':').unwrap_or((action, ""));
    match verb.split(' ').next().unwrap_or_default() {
        "commit" | "cherry-pick" | "revert" | "am" => true,
        "merge" => !detail.trim_start().starts_with("Fast-forward"),
        "rebase" => !["(start)", "(finish)", "(abort)"]
            .iter()
            .any(|step| verb.ends_with(step)),
        _ => false,
    }
}

/// The visits a reflog tells of that ended with another checkout, and the one still going on.
fn visits(steps: &[Step]) -> (Vec<Visit>, Option<Visit>) {
    let mut ended = Vec::new();
    let mut current: Option<Visit> = None;
    for step in steps {
        if let Some(name) = left_by(&step.action) {
            if let Some(mut visit) = current.take() {
                visit.name = name.to_owned();
                ended.push(visit);
            }
        } else if let Some(visit) = &mut current {
            visit.tip.clone_from(&step.id);
            continue;
        }
        current = Some(Visit {
            name: String::new(),
            arrived: step.id.clone(),
            tip: step.id.clone(),
        });
    }
    (ended, current)
}

impl GitWorktrees {
    /// Read what every worktree of this run holds. A worktree that cannot be read says so in its
    /// own `problems`; the error is for what makes the whole run unreadable.
    pub(crate) fn survey(&self) -> Result<Survey, String> {
        let mut state = self.lock();
        let repo = self.repo(&mut state)?;
        let root = self.worktrees_root()?;
        let branches = branches(&repo)?;
        let registered = registered_folders(&repo)?;
        let owned = self.owned(&repo);
        let mut unusable_records = Vec::new();
        match fs::read_dir(&root) {
            Ok(entries) => {
                for entry in entries {
                    let path = entry
                        .map_err(|e| format!("cannot read {}: {e}", root.display()))?
                        .path();
                    if path.extension() == Some(OsStr::new("json"))
                        && !owned
                            .iter()
                            .any(|(file, _)| file.file_name() == path.file_name())
                    {
                        unusable_records.push(path.display().to_string());
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("cannot read {}: {e}", root.display())),
        }
        unusable_records.sort();
        let prefix = self.branch("");
        let unrecorded_branches = branches
            .keys()
            .filter(|name| name.starts_with(&prefix))
            .filter(|name| {
                !owned
                    .iter()
                    .any(|(_, side)| side.branch == **name || is_saved_name(&side.branch, name))
            })
            .cloned()
            .collect();
        let trees = owned
            .iter()
            .map(|(_, side)| self.agent_tree(&repo, &root, side, &branches, &registered))
            .collect();
        Ok(Survey {
            repo,
            trees,
            unusable_records,
            unrecorded_branches,
        })
    }

    fn agent_tree(
        &self,
        repo: &Path,
        root: &Path,
        side: &Sidecar,
        branches: &BTreeMap<String, String>,
        registered: &[(PathBuf, String)],
    ) -> AgentTree {
        let call = side.call();
        let folder = root.join(&call);
        let mut tree = AgentTree {
            call,
            starting_commit: side.base_commit.clone(),
            heads: Vec::new(),
            not_its_own: None,
            made: Vec::new(),
            folder: FolderContents {
                path: folder.display().to_string(),
                exists: present(&folder),
                ..FolderContents::default()
            },
            problems: Vec::new(),
        };
        if let Some(tip) = branches.get(&side.branch) {
            tree.heads.push(Head {
                branch: Some(side.branch.clone()),
                tip: tip.clone(),
                kind: HeadKind::Work,
            });
        }
        let kept = registered
            .iter()
            .find(|(path, _)| *path == folder)
            .map(|(_, name)| format!("worktrees/{name}/HEAD"));
        let left = match kept.map(|head| self.checked_out(repo, side, &head, &mut tree)) {
            Some(Ok(left)) => left,
            Some(Err(error)) => {
                tree.problems.push(format!(
                    "cannot read what its folder had checked out: {error}"
                ));
                Vec::new()
            }
            None => Vec::new(),
        };
        // `-saved`, then `-saved-2`, `-saved-3` and on past `-saved-10`.
        let mut saved: Vec<_> = branches
            .iter()
            .filter(|(name, _)| is_saved_name(&side.branch, name))
            .collect();
        saved.sort_by_key(|(name, _)| (name.len(), *name));
        tree.heads.extend(saved.into_iter().map(|(name, tip)| Head {
            branch: Some(name.clone()),
            tip: tip.clone(),
            kind: HeadKind::Snapshot,
        }));
        if let Err(error) = left_behind(repo, side, branches, left, &mut tree.heads) {
            tree.problems.push(format!(
                "cannot read the commits it left when it changed branches: {error}"
            ));
        }
        if tree.heads.is_empty() && tree.not_its_own.is_none() {
            tree.problems.push(format!(
                "its branch {} is gone, and so is any record of what its folder had checked out",
                side.branch
            ));
        }
        if tree.folder.exists {
            // A path that leaves the run's worktrees folder is never examined with git.
            let contained = self.path(&tree.call).as_deref() == Ok(folder.as_path());
            if !contained {
                tree.problems.push(
                    "its folder leads outside the run's worktrees folder, so it was not examined"
                        .into(),
                );
            } else if !Self::is_repo_worktree(&folder, repo) {
                tree.problems.push(
                    "its folder is not a git worktree of the source repository, so what it holds is not known"
                        .into(),
                );
            } else if let Err(error) = contents(&folder, &mut tree.folder) {
                tree.problems
                    .push(format!("cannot read what its folder holds: {error}"));
            }
        }
        tree
    }

    /// Add what the folder has checked out, by the data Git keeps for it under `head`. Returns
    /// the visits to other branches and commits that ended with work of the agent's own.
    fn checked_out(
        &self,
        repo: &Path,
        side: &Sidecar,
        head: &str,
        tree: &mut AgentTree,
    ) -> Result<Vec<Visit>, String> {
        let resolved = run(
            repo,
            &[
                "rev-parse".as_ref(),
                "--verify".as_ref(),
                "--quiet".as_ref(),
                format!("{head}^{{commit}}").as_ref(),
            ],
        )?;
        if !resolved.status.success() {
            return Err("it is on a branch without a commit".into());
        }
        let tip = String::from_utf8_lossy(&resolved.stdout).trim().to_owned();
        let symbolic = run(
            repo,
            &["symbolic-ref".as_ref(), "--quiet".as_ref(), head.as_ref()],
        )?;
        let branch = symbolic
            .status
            .success()
            .then(|| String::from_utf8_lossy(&symbolic.stdout).trim().to_owned())
            .map(|name| {
                name.strip_prefix("refs/heads/")
                    .map_or_else(|| name.clone(), str::to_owned)
            });
        let steps = reflog(repo, head)?;
        // Any move that is no checkout, so that work the agent merged counts as its own too.
        let reached: BTreeSet<&str> = steps
            .windows(2)
            .filter(|pair| pair[0].id != pair[1].id && left_by(&pair[1].action).is_none())
            .map(|pair| pair[1].id.as_str())
            .collect();
        tree.made = steps
            .iter()
            .filter(|step| makes_a_commit(&step.action))
            .map(|step| step.id.clone())
            .collect();
        if branch.as_ref() != Some(&side.branch) {
            if steps.is_empty() || reached.contains(tip.as_str()) {
                tree.heads.push(Head {
                    branch,
                    tip,
                    kind: HeadKind::Work,
                });
            } else {
                tree.not_its_own = Some((branch, tip));
            }
        }
        let (mut ended, _) = visits(&steps);
        ended.retain(|visit| visit.tip != visit.arrived);
        Ok(ended)
    }
}

/// Add the work of ended visits that `heads` does not reach: as a head when a branch still holds
/// it, as commits on no branch otherwise. A branch that is still there and no longer holds the
/// commit was moved off it on purpose, so that commit was replaced, not left.
fn left_behind(
    repo: &Path,
    side: &Sidecar,
    branches: &BTreeMap<String, String>,
    left: Vec<Visit>,
    heads: &mut Vec<Head>,
) -> Result<(), String> {
    for visit in left {
        let tips: Vec<&str> = heads.iter().map(|head| head.tip.as_str()).collect();
        let mut known = tips.clone();
        known.push(&side.base_commit);
        if rev_list(repo, &[&visit.tip], &known)?.is_empty() {
            continue;
        }
        let holding = text(
            repo,
            &[
                "for-each-ref".as_ref(),
                "--format=%(refname)".as_ref(),
                format!("--contains={}", visit.tip).as_ref(),
                "refs/heads".as_ref(),
            ],
        )?;
        let holding: Vec<&str> = holding
            .lines()
            .filter_map(|name| name.strip_prefix("refs/heads/"))
            .collect();
        let branch = holding
            .iter()
            .find(|name| **name == visit.name)
            .or(holding.first());
        if branch.is_none() && branches.contains_key(&visit.name) {
            continue;
        }
        heads.push(Head {
            branch: branch.map(|name| (*name).to_owned()),
            kind: if branch.is_some() {
                HeadKind::Work
            } else {
                HeadKind::Unreferenced
            },
            tip: visit.tip,
        });
    }
    Ok(())
}

/// Sort what `git status` reports in an agent's folder.
fn contents(folder: &Path, found: &mut FolderContents) -> Result<(), String> {
    for entry in status_entries(folder)? {
        let (path, new) = match entry {
            StatusEntry::Uncommitted { path, new: false } => {
                found
                    .changed
                    .push(manage::os_path(&path).to_string_lossy().into_owned());
                continue;
            }
            StatusEntry::Uncommitted { path, new: true } => (path, true),
            StatusEntry::Ignored(path) => (path, false),
        };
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_actions_that_write_a_commit_count_as_making_one() {
        for action in [
            "commit: add x",
            "commit (amend): add x",
            "commit (merge): Merge branch 'x'",
            "commit (initial): first",
            "cherry-pick: add x",
            "revert: Revert \"add x\"",
            "am: add x",
            "merge other: Merge made by the 'ort' strategy.",
            "rebase (pick): add x (start)",
            "rebase -i (squash): add x",
            "rebase (continue): add x",
        ] {
            assert!(makes_a_commit(action), "{action}");
        }
        for action in [
            "",
            "reset: moving to HEAD~1",
            "checkout: moving from a to b",
            "merge other: Fast-forward",
            "pull: Fast-forward",
            "rebase (start): checkout main",
            "rebase (finish): returning to refs/heads/x",
            "rebase (abort): returning to refs/heads/x",
            "rebase -i (start): checkout main",
            "Branch: renamed refs/heads/a to refs/heads/b",
            "amble: not an action git writes",
        ] {
            assert!(!makes_a_commit(action), "{action}");
        }
    }

    #[test]
    fn a_reflog_splits_into_visits_at_each_checkout() {
        let steps = [
            ("1", ""),
            ("2", "commit: a"),
            ("2", "checkout: moving from start to other"),
            ("3", "commit: b"),
            ("4", "reset: moving to 4"),
            ("9", "checkout: moving from other to HEAD~1^{/a b}"),
            ("1", "checkout: moving from 9999 to start"),
            ("5", "commit: c"),
        ]
        .map(|(id, action)| Step {
            id: id.into(),
            action: action.into(),
        });
        let (ended, current) = visits(&steps);
        let shown: Vec<_> = ended
            .iter()
            .map(|v| (v.name.as_str(), v.arrived.as_str(), v.tip.as_str()))
            .collect();
        assert_eq!(
            shown,
            [("start", "1", "2"), ("other", "2", "4"), ("9999", "9", "9")]
        );
        assert_eq!(
            current.map(|v| (v.arrived, v.tip)),
            Some(("1".into(), "5".into()))
        );
        // A reflog whose oldest entries expired can start with a checkout.
        let (ended, _) = visits(&steps[2..4]);
        assert!(ended.is_empty());
    }
}
