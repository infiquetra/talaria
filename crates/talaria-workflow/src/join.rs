//! The plan for joining a finished run: which commits its agents left, which of them can be
//! joined, and what each agent's folder holds. Making a plan changes nothing.

use crate::{
    runner::{
        CallEnding, RunStatus,
        leftover::{Call, calls, untracked_work},
        runs::{run_status, runner_alive},
    },
    worktree::{AgentTree, GitWorktrees, Head, HeadKind, Survey, rev_list},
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
    /// The run has no recorded end, so its agents may still be working or may be resumed.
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
    /// The agent left them on no branch when it checked out something else.
    OnNoBranch,
}

/// One branch or checkout with an agent's work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Source {
    #[serde(rename = "use")]
    pub purpose: Purpose,
    /// Set exactly when `purpose` is [`Purpose::Saved`].
    pub saved_because: Option<SavedBecause>,
    /// `None` for commits on no branch.
    pub branch: Option<String>,
    pub tip: String,
    /// Oldest first. Every commit of a run is listed under one source only.
    pub commits: Vec<Commit>,
    /// The other commits since the agent's starting commit: listed under another source, or
    /// already in a commit that another agent of the run started from.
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
    /// Commits the agent made and then replaced or dropped, for example by amending one.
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
    let unreadable = |error: String| JoinError::Unreadable(error);
    if runner_alive(run_dir).map_err(|e| unreadable(format!("cannot test the run's lock: {e}")))? {
        return Err(JoinError::Running);
    }
    let status = run_status(run_dir);
    match status {
        RunStatus::Running | RunStatus::Starting => return Err(JoinError::Running),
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
        unrecorded_branches,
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

    let mut notes = missing_notes(&trees, &unrecorded_branches, known);
    notes.extend(unusable_records.iter().map(|record| {
        format!(
            "the worktree record {record} cannot be used, so its agent's work is not in this plan"
        )
    }));
    notes.extend(unrecorded_branches.iter().map(|branch| {
        let agent = known
            .get(call_in(branch))
            .map_or_else(String::new, |call| format!(" (agent {})", call.label));
        format!("branch {branch}{agent} has no usable worktree record that says where it started, so its commits are not in this plan")
    }));
    let mut complete = unusable_records.is_empty() && unrecorded_branches.is_empty();

    let mut ledger = Ledger {
        repo: &repo,
        starts: starting_commits.iter().map(String::as_str).collect(),
        listed: BTreeSet::new(),
        commits: CommitCounts::default(),
    };
    let mut sources: Vec<Vec<(usize, Source)>> = trees.iter().map(|_| Vec::new()).collect();
    // Work to join comes first, so a commit that a completed agent built on is joined with that
    // agent's work even when the agent that made it failed.
    for wanted in [Purpose::Join, Purpose::Saved] {
        for (tree, sources) in trees.iter_mut().zip(&mut sources) {
            let ending = known.get(&tree.call).map(|call| call.ending);
            for (place, head) in tree.heads.iter().enumerate() {
                let because = saved_because(head.kind, ending);
                if because.map_or(Purpose::Join, |_| Purpose::Saved) != wanted {
                    continue;
                }
                match ledger.source(head, &tree.starting_commit, because) {
                    Ok(source) => sources.extend(source.map(|source| (place, source))),
                    Err(error) => tree.problems.push(format!(
                        "cannot read the commits of {}: {error}",
                        head.branch.as_deref().unwrap_or(&head.tip)
                    )),
                }
            }
        }
    }

    let tips: Vec<String> = trees
        .iter()
        .flat_map(|tree| &tree.heads)
        .map(|head| head.tip.clone())
        .collect();
    let mut agents = Vec::new();
    for (mut tree, mut sources) in trees.into_iter().zip(sources) {
        sources.sort_by_key(|(place, _)| *place);
        let call = known.get(&tree.call);
        let agent = call
            .map(|call| call.label)
            .filter(|label| !label.is_empty())
            .map(str::to_owned);
        match ledger.not_its_own(&tree, agent.as_deref().unwrap_or(&tree.call)) {
            Ok(note) => notes.extend(note),
            Err(error) => tree.problems.push(format!(
                "cannot read the commits its folder had checked out: {error}"
            )),
        }
        let replaced = ledger.replaced(&tree.made, &tips).unwrap_or_else(|error| {
            tree.problems
                .push(format!("cannot read the commits it replaced: {error}"));
            Vec::new()
        });
        complete &= tree.problems.is_empty();
        agents.push(JoinAgent {
            agent,
            call: tree.call,
            ending: call.map(|call| call.ending),
            starting_commit: tree.starting_commit,
            sources: sources.into_iter().map(|(_, source)| source).collect(),
            replaced,
            folder: tree.folder,
            problem: (!tree.problems.is_empty()).then(|| tree.problems.join("; ")),
        });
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
    listed: BTreeSet<String>,
    commits: CommitCounts,
}
impl Ledger<'_> {
    /// List the commits of `head` that have no place yet. `None` when the agent added nothing
    /// to its starting commit there.
    fn source(
        &mut self,
        head: &Head,
        starting_commit: &str,
        saved_because: Option<SavedBecause>,
    ) -> Result<Option<Source>, String> {
        let mut commits = rev_list(self.repo, &[&head.tip], &[starting_commit])?;
        let since_start = commits.len();
        if since_start == 0 {
            return Ok(None);
        }
        // Another agent can have started from a commit that holds this work already.
        if self.starts.len() > 1 {
            commits = rev_list(self.repo, &[&head.tip], &self.starts)?;
        }
        commits.retain(|commit| self.listed.insert(commit.id.clone()));
        let purpose = if saved_because.is_some() {
            self.commits.saved += commits.len();
            Purpose::Saved
        } else {
            self.commits.to_join += commits.len();
            Purpose::Join
        };
        Ok(Some(Source {
            purpose,
            saved_because,
            branch: head.branch.clone(),
            tip: head.tip.clone(),
            counted_elsewhere: since_start - commits.len(),
            commits,
        }))
    }

    /// What to say about a checkout with commits that were not made in the agent's folder and
    /// have no place in the plan.
    fn not_its_own(&self, tree: &AgentTree, who: &str) -> Result<Option<String>, String> {
        let Some((branch, tip)) = &tree.not_its_own else {
            return Ok(None);
        };
        let there = rev_list(self.repo, &[tip], &self.starts)?;
        let missing = there
            .iter()
            .filter(|commit| !self.listed.contains(&commit.id))
            .count();
        let which = match branch {
            Some(branch) => format!("branch {branch}"),
            None => format!("commit {tip}"),
        };
        let left_out = match missing {
            0 => return Ok(None),
            1 => "1 commit there was not made in its folder, so this plan leaves it out".to_owned(),
            many => format!(
                "{many} commits there were not made in its folder, so this plan leaves them out"
            ),
        };
        Ok(Some(format!(
            "agent {who} ended with {which} checked out; {left_out}"
        )))
    }

    /// The commits of `made` that no head in `tips` and no starting commit reaches.
    fn replaced(&self, made: &[String], tips: &[String]) -> Result<Vec<Commit>, String> {
        let gone: Vec<&str> = made
            .iter()
            .map(String::as_str)
            .filter(|id| !self.listed.contains(*id))
            .collect();
        let mut held = self.starts.clone();
        held.extend(tips.iter().map(String::as_str));
        let mut replaced = rev_list(self.repo, &gone, &held)?;
        replaced.retain(|commit| gone.contains(&commit.id.as_str()));
        Ok(replaced)
    }
}

fn saved_because(kind: HeadKind, ending: Option<CallEnding>) -> Option<SavedBecause> {
    if kind == HeadKind::Snapshot {
        Some(SavedBecause::UncommittedWork)
    } else if ending != Some(CallEnding::Completed) {
        Some(SavedBecause::AgentDidNotComplete)
    } else if kind == HeadKind::Unreferenced {
        Some(SavedBecause::OnNoBranch)
    } else {
        None
    }
}

/// The call a run's branch was made for: the last part of its name.
fn call_in(branch: &str) -> &str {
    branch.rsplit('/').next().unwrap_or(branch)
}

/// Which agents have no worktree to read, and why that is.
fn missing_notes(
    trees: &[AgentTree],
    unrecorded_branches: &[String],
    known: &BTreeMap<String, Call<'_>>,
) -> Vec<String> {
    let named: BTreeSet<&str> = trees
        .iter()
        .map(|tree| tree.call.as_str())
        .chain(unrecorded_branches.iter().map(|branch| call_in(branch)))
        .collect();
    let names = |isolated: bool| -> Vec<&str> {
        let mut calls: Vec<&Call<'_>> = known
            .iter()
            .filter(|(name, call)| call.isolated == isolated && !named.contains(name.as_str()))
            .map(|(_, call)| call)
            .collect();
        calls.sort_by_key(|call| call.started);
        calls.iter().map(|call| call.label).collect()
    };
    let mut notes = Vec::new();
    match names(true).as_slice() {
        [] => {}
        [one] => notes.push(format!("1 agent has no worktree left in this run: {one}")),
        many => notes.push(format!(
            "{} agents have no worktree left in this run: {}",
            many.len(),
            many.join(", ")
        )),
    }
    match names(false).as_slice() {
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
    notes
}
