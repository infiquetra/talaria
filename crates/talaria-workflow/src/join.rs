//! The plan for joining a finished run: which commits its agents left, which of them can be
//! joined, and what each agent's folder holds. Making a plan changes nothing.

use crate::{
    runner::{
        CallEnding, RunStatus,
        leftover::{Call, calls, untracked_work},
        runs::{runner_alive, summarize_folder},
    },
    worktree::{AgentTree, GitWorktrees, Head, HeadKind, Survey, holder, patch, rev_list},
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub use crate::worktree::{Commit, FolderContents};

/// Why there is no plan.
#[derive(Debug, PartialEq, Eq)]
pub enum JoinError {
    /// A runner holds the run, so its agents may still be committing.
    Running,
    /// The run is parked or was interrupted, so its agents may still be working or be resumed.
    NotFinished(RunStatus),
    Unreadable(String),
}

/// What a plan does with a source's commits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Join,
    Saved,
}

/// Why commits are listed as saved and not joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SavedBecause {
    /// The agent was cut short, failed, was stopped or skipped, or has no recorded end.
    AgentDidNotComplete,
    /// They are the uncommitted changes Talaria saved from the agent's folder.
    UncommittedWork,
    /// No branch, tag or remote branch holds them, and nothing shows that they were replaced.
    OnNoBranch,
}

/// The part of a source that a starting commit holds already.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InStart {
    /// The commit another agent of the run started from.
    pub starting_commit: String,
    pub commits: usize,
}

/// One branch or checkout with an agent's work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Source {
    #[serde(rename = "use")]
    pub purpose: Purpose,
    /// Set exactly when `purpose` is [`Purpose::Saved`].
    pub saved_because: Option<SavedBecause>,
    /// The branch that holds the commits; a tag or remote branch as `tags/…` or `remotes/…`.
    /// `None` when there is none.
    pub branch: Option<String>,
    pub tip: String,
    /// Oldest first. Every commit of a run is listed under one source only.
    pub commits: Vec<Commit>,
    /// How many more commits are in another agent's starting commit, and in which.
    pub in_starting_commits: Vec<InStart>,
    /// How many more commits are listed under another source.
    pub counted_elsewhere: usize,
}

/// One agent that had a worktree of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JoinAgent {
    /// The agent's label. `None` when the journal gives none.
    pub agent: Option<String>,
    /// The name of its worktree.
    pub call: String,
    /// `None` when the journal does not know the call.
    pub ending: Option<CallEnding>,
    pub starting_commit: String,
    /// Only sources with commits since the starting commit.
    pub sources: Vec<Source>,
    /// Commits on no branch that the agent amended, or that make the same change as a listed one.
    pub replaced: Vec<Commit>,
    pub folder: FolderContents,
    /// What could not be read. The plan is incomplete when any agent has one.
    pub problem: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CommitCounts {
    pub to_join: usize,
    pub saved: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JoinPlan {
    pub run_id: String,
    pub run_status: RunStatus,
    /// The checkout the run was started from.
    pub source_checkout: String,
    /// The distinct commits the agents started from, in the order the agents did.
    pub starting_commits: Vec<String>,
    pub commits: CommitCounts,
    /// In the order the agents finished; those without a recorded end come last.
    pub agents: Vec<JoinAgent>,
    /// What a reader should know that belongs to no listed agent's commits.
    pub notes: Vec<String>,
    /// False when something could not be read, so that work may be missing here.
    pub complete: bool,
}

/// The plan for the finished run in `run_dir`.
pub fn plan(run_dir: &Path) -> Result<JoinPlan, JoinError> {
    let unreadable = JoinError::Unreadable;
    if runner_alive(run_dir).map_err(|e| unreadable(format!("cannot test the run's lock: {e}")))? {
        return Err(JoinError::Running);
    }
    let summary = summarize_folder(run_dir);
    let status = summary.status;
    match status {
        RunStatus::Running | RunStatus::Starting => return Err(JoinError::Running),
        RunStatus::Unreadable => return Err(unreadable(summary.warning.unwrap_or_default())),
        status if !status.is_finished() => return Err(JoinError::NotFinished(status)),
        _ => {}
    }
    let records = crate::runner::control::read_records(run_dir)
        .map_err(|e| unreadable(format!("cannot read the journal: {e}")))?;
    let survey = GitWorktrees::of_run(run_dir)
        .and_then(|provider| provider.survey())
        .map_err(unreadable)?;
    let run_id = run_dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut known: BTreeMap<String, Call<'_>> = BTreeMap::new();
    for call in calls(&records) {
        let name = format!("{}-{}", call.call_id.digest, call.call_id.occurrence);
        // A call that ran again under another key counts by its last start.
        if known
            .get(&name)
            .is_none_or(|other| other.started < call.started)
        {
            known.insert(name, call);
        }
    }
    let mut plan = sort(run_id, status, survey, &known);
    plan.notes.extend(untracked_work(&records));
    Ok(plan)
}

/// Give every commit of the survey one place in the plan.
fn sort(
    run_id: String,
    run_status: RunStatus,
    survey: Survey,
    known: &BTreeMap<String, Call<'_>>,
) -> JoinPlan {
    let Survey {
        repo,
        mut trees,
        unusable_records,
        unrecorded_folders,
        mut unrecorded_branches,
        has_stash,
    } = survey;
    let call_of = |tree: &AgentTree| known.get(&tree.call);
    trees.sort_by_key(|tree| call_of(tree).map_or(u64::MAX, |call| call.started));
    let mut starting_commits: Vec<String> = Vec::new();
    for tree in &trees {
        if !starting_commits.contains(&tree.starting_commit) {
            starting_commits.push(tree.starting_commit.clone());
        }
    }
    // The sort is stable, so agents without a recorded end stay in the order they started.
    trees.sort_by_key(|tree| {
        call_of(tree)
            .and_then(|call| call.finished)
            .unwrap_or(u64::MAX)
    });

    let mut ledger = Ledger {
        repo: &repo,
        starts: starting_commits.iter().map(String::as_str).collect(),
        amended: trees.iter().flat_map(|tree| tree.amended.clone()).collect(),
        listed: BTreeSet::new(),
        replaced: BTreeSet::new(),
        patches: BTreeMap::new(),
        commits: CommitCounts::default(),
    };
    let mut sources: Vec<Vec<Source>> = trees.iter().map(|_| Vec::new()).collect();
    // Work to join comes first, so a commit that a completed agent built on is joined with that
    // agent's work even when the agent that made it failed. What an agent's own log does not
    // tell of comes last, because another agent may have made it.
    for turn in 0..3 {
        for (tree, sources) in trees.iter_mut().zip(&mut sources) {
            let ending = known.get(&tree.call).map(|call| call.ending);
            for head in &tree.heads {
                let because = saved_because(head.kind, ending);
                let its_turn = match head.kind {
                    HeadKind::Rest => 2,
                    _ => usize::from(because.is_some()),
                };
                if its_turn != turn {
                    continue;
                }
                match ledger.source(head, &tree.starting_commit, because) {
                    Ok(source) => sources.extend(source),
                    Err(error) => tree.problems.push(format!(
                        "cannot read the commits of {}: {error}",
                        head.branch.as_deref().unwrap_or(&head.tip)
                    )),
                }
            }
        }
    }
    // Only now is every commit listed that can show another one to be replaced.
    let mut replaced = Vec::new();
    for (tree, sources) in trees.iter_mut().zip(&mut sources) {
        let ending = known.get(&tree.call).map(|call| call.ending);
        let because = saved_because(HeadKind::Rest, ending).unwrap_or(SavedBecause::OnNoBranch);
        let (gone, saved) = ledger.on_no_branch(tree, because).unwrap_or_else(|error| {
            tree.problems
                .push(format!("cannot read the commits it left: {error}"));
            Default::default()
        });
        replaced.push(gone);
        sources.extend(saved);
    }

    unrecorded_branches.retain(|(_, tip)| !ledger.has(tip));
    let agent_in = |call: &str| {
        known
            .get(call)
            .map_or_else(String::new, |call| format!(" (agent {})", call.label))
    };
    let folders: Vec<(String, String)> = unrecorded_folders
        .iter()
        .map(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            (path.display().to_string(), name.into_owned())
        })
        .collect();
    let named: BTreeSet<&str> = trees
        .iter()
        .map(|tree| tree.call.as_str())
        .chain(folders.iter().map(|(_, call)| call.as_str()))
        .chain(unrecorded_branches.iter().map(|(name, _)| call_in(name)))
        .collect();
    let without_worktree = |isolated: bool| -> Vec<&str> {
        let mut calls: Vec<&Call<'_>> = known
            .iter()
            .filter(|(name, call)| call.isolated == isolated && !named.contains(name.as_str()))
            .map(|(_, call)| call)
            .collect();
        calls.sort_by_key(|call| call.started);
        calls.iter().map(|call| call.label).collect()
    };
    let lost = without_worktree(true);
    let mut complete = lost.is_empty()
        && unusable_records.is_empty()
        && folders.is_empty()
        && unrecorded_branches.is_empty();
    let mut notes = Vec::new();
    match lost.as_slice() {
        [] => {}
        [one] => notes.push(format!(
            "1 agent has no worktree left in this run, so what it committed is not known: {one}"
        )),
        many => notes.push(format!(
            "{} agents have no worktree left in this run, so what they committed is not known: {}",
            many.len(),
            many.join(", ")
        )),
    }
    match without_worktree(false).as_slice() {
        [] => {}
        [one] => notes.push(format!(
            "1 agent ran without a worktree of its own, so its changes are already in the folder it worked in: {one}"
        )),
        many => notes.push(format!(
            "{} agents ran without worktrees of their own, so their changes are already in the folders they worked in: {}",
            many.len(),
            many.join(", ")
        )),
    }
    notes.extend(unusable_records.iter().map(|record| {
        format!(
            "the worktree record {} cannot be used, so its agent's work is not in this plan",
            record.display()
        )
    }));
    notes.extend(folders.iter().map(|(path, call)| {
        let agent = agent_in(call);
        format!("folder {path}{agent} has no usable worktree record that says where it started, so what it holds is not in this plan")
    }));
    notes.extend(unrecorded_branches.iter().map(|(branch, _)| {
        let agent = agent_in(call_in(branch));
        format!("branch {branch}{agent} has no usable worktree record that says where it started, so its commits are not in this plan")
    }));

    let mut agents = Vec::new();
    for ((mut tree, sources), replaced) in trees.into_iter().zip(sources).zip(replaced) {
        let call = known.get(&tree.call);
        let agent = call
            .map(|call| call.label)
            .filter(|label| !label.is_empty())
            .map(str::to_owned);
        match ledger.looked_at(&tree.visited, agent.as_deref().unwrap_or(&tree.call)) {
            Ok(looked) => notes.extend(looked),
            Err(error) => tree.problems.push(format!(
                "cannot read the commits its folder had checked out: {error}"
            )),
        }
        complete &= tree.problems.is_empty();
        agents.push(JoinAgent {
            agent,
            call: tree.call,
            ending: call.map(|call| call.ending),
            starting_commit: tree.starting_commit,
            sources,
            replaced,
            folder: tree.folder,
            problem: (!tree.problems.is_empty()).then(|| tree.problems.join("; ")),
        });
    }
    if has_stash {
        notes.push(
            "the repository has stash entries; this plan did not look at them, so check `git stash list` for work of this run"
                .into(),
        );
    }
    let commits = ledger.commits;
    JoinPlan {
        run_id,
        run_status,
        source_checkout: repo.display().to_string(),
        starting_commits,
        commits,
        agents,
        notes,
        complete,
    }
}

/// The commits that already have a place in the plan.
struct Ledger<'a> {
    repo: &'a Path,
    /// The commits the run's agents started from.
    starts: Vec<&'a str>,
    /// Commits an agent of the run amended.
    amended: BTreeSet<String>,
    listed: BTreeSet<String>,
    replaced: BTreeSet<String>,
    /// What the commits compared so far change.
    patches: BTreeMap<String, Option<[u8; 32]>>,
    commits: CommitCounts,
}
impl Ledger<'_> {
    fn has(&self, id: &str) -> bool {
        self.listed.contains(id) || self.replaced.contains(id) || self.starts.contains(&id)
    }

    /// List the commits of `head` that have no place yet. `None` when nothing is to say of it.
    fn source(
        &mut self,
        head: &Head,
        starting_commit: &str,
        because: Option<SavedBecause>,
    ) -> Result<Option<Source>, String> {
        let mut commits = head.commits.clone();
        if head.kind == HeadKind::Detached {
            // A stopped rebase leaves the folder at a copy of what the branch still holds.
            commits.retain(|commit| !self.is_replaced(&commit.id));
        }
        let in_starting_commits = self.take_started(&mut commits, &head.tip, starting_commit)?;
        let since_start = commits.len();
        commits.retain(|commit| self.listed.insert(commit.id.clone()));
        let counted_elsewhere = since_start - commits.len();
        let says_something = !commits.is_empty()
            || !in_starting_commits.is_empty()
            || (counted_elsewhere > 0 && head.kind != HeadKind::Rest);
        Ok(says_something.then(|| Source {
            in_starting_commits,
            counted_elsewhere,
            ..self.count(head.branch.clone(), head.tip.clone(), commits, because)
        }))
    }

    /// Take out of `commits` what another agent of the run started from.
    fn take_started(
        &self,
        commits: &mut Vec<Commit>,
        tip: &str,
        starting_commit: &str,
    ) -> Result<Vec<InStart>, String> {
        let mut taken = Vec::new();
        if self.starts.len() < 2 {
            return Ok(taken);
        }
        let mut keep_since = |starts: &[&str]| -> Result<usize, String> {
            let left = rev_list(self.repo, &[tip], starts)?;
            let left: BTreeSet<&str> = left.iter().map(|commit| commit.id.as_str()).collect();
            let before = commits.len();
            commits.retain(|commit| left.contains(commit.id.as_str()));
            Ok(before - commits.len())
        };
        for start in &self.starts {
            let commits = keep_since(&[starting_commit, start])?;
            if commits > 0 {
                taken.push(InStart {
                    starting_commit: (*start).to_owned(),
                    commits,
                });
            }
        }
        Ok(taken)
    }

    /// A source with these commits, which are counted.
    fn count(
        &mut self,
        branch: Option<String>,
        tip: String,
        commits: Vec<Commit>,
        saved_because: Option<SavedBecause>,
    ) -> Source {
        let purpose = if saved_because.is_some() {
            self.commits.saved += commits.len();
            Purpose::Saved
        } else {
            self.commits.to_join += commits.len();
            Purpose::Join
        };
        Source {
            purpose,
            saved_because,
            branch,
            tip,
            commits,
            in_starting_commits: Vec::new(),
            counted_elsewhere: 0,
        }
    }

    /// Whether an amend replaced this commit or a listed one makes the same change.
    fn is_replaced(&mut self, id: &str) -> bool {
        if self.amended.contains(id) {
            return true;
        }
        let (repo, patches) = (self.repo, &mut self.patches);
        let mut change = |id: &str| {
            *patches
                .entry(id.to_owned())
                .or_insert_with(|| patch(repo, id))
        };
        change(id).is_some_and(|own| self.listed.iter().any(|other| change(other) == Some(own)))
    }

    /// Sort the commits of an agent that no ref holds: those with proof that they were replaced,
    /// and the others as saved work.
    fn on_no_branch(
        &mut self,
        tree: &AgentTree,
        because: SavedBecause,
    ) -> Result<(Vec<Commit>, Vec<Source>), String> {
        let (mut replaced, mut left) = (Vec::new(), Vec::new());
        for commit in &tree.loose {
            if self.has(&commit.id) {
                continue;
            }
            if self.is_replaced(&commit.id) {
                self.replaced.insert(commit.id.clone());
                replaced.push(commit.clone());
            } else {
                self.listed.insert(commit.id.clone());
                left.push(commit.id.as_str());
            }
        }
        let mut sources = Vec::new();
        while let Some(tip) = left.first().map(|tip| (*tip).to_owned()) {
            let mut commits = rev_list(self.repo, &[&tip], &[&tree.starting_commit])?;
            let elsewhere = commits
                .iter()
                .filter(|commit| self.listed.contains(&commit.id))
                .count();
            commits.retain(|commit| left.contains(&commit.id.as_str()));
            left.retain(|id| *id != tip && !commits.iter().any(|commit| commit.id == *id));
            sources.push(Source {
                counted_elsewhere: elsewhere - commits.len(),
                ..self.count(None, tip, commits, Some(because))
            });
        }
        Ok((replaced, sources))
    }

    /// What to say about commits an agent's folder had checked out that have no place in the
    /// plan: they were there without the agent.
    fn looked_at(&self, visited: &[String], who: &str) -> Result<Vec<String>, String> {
        let visited: Vec<&str> = visited.iter().map(String::as_str).collect();
        let mut missing: BTreeSet<String> = rev_list(self.repo, &visited, &self.starts)?
            .into_iter()
            .map(|commit| commit.id)
            .filter(|id| !self.has(id))
            .collect();
        let mut notes = Vec::new();
        for id in visited {
            if !missing.contains(id) {
                continue;
            }
            let before = missing.len();
            for commit in rev_list(self.repo, &[id], &self.starts)? {
                missing.remove(&commit.id);
            }
            let which = holder(self.repo, id, &[])?
                .map_or_else(|| format!("commit {id}"), |name| format!("branch {name}"));
            let left_out = match before - missing.len() {
                1 => "1 commit there was not made in its folder, so this plan leaves it out"
                    .to_owned(),
                many => format!(
                    "{many} commits there were not made in its folder, so this plan leaves them out"
                ),
            };
            notes.push(format!("agent {who} had {which} checked out; {left_out}"));
        }
        Ok(notes)
    }
}

fn saved_because(kind: HeadKind, ending: Option<CallEnding>) -> Option<SavedBecause> {
    if kind == HeadKind::Snapshot {
        Some(SavedBecause::UncommittedWork)
    } else if ending != Some(CallEnding::Completed) {
        Some(SavedBecause::AgentDidNotComplete)
    } else {
        None
    }
}

/// The call a run's branch was made for: the last part of its name.
fn call_in(branch: &str) -> &str {
    branch.rsplit('/').next().unwrap_or(branch)
}
