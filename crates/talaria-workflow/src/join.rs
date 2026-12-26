//! The plan for joining a finished run: which commits its agents left, which of them can be
//! joined, and what each agent's folder holds. Making a plan changes nothing. Joining is in
//! [`join_pieces`], which knows nothing of runs; [`Selection`] makes its pieces out of a plan.

use crate::{
    runner::{
        CallEnding, RunStatus, RunSummary,
        leftover::{Call, calls, untracked_work},
        runs::{runner_alive, summarize_folder},
    },
    swarm::files::{Changed, Home, Stand, fitting},
    worktree::{
        AgentTree, GitWorktrees, Start, Step, Survey, UNTOUCHED, branch_tip, has_changes_of,
        names_between, names_of, names_since, new_names, older_than, rev_list,
    },
};
pub(crate) use claims::Looked;
use claims::{Claimant, Claims};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::SystemTime,
};

mod check;
mod claims;
mod pieces;
mod record;
mod run;
mod search;
mod select;
mod words;

pub use crate::worktree::{Commit, FolderContents};
pub(crate) use pieces::busy;
pub use pieces::{
    CameBack, CheckResult, Checking, Clash, Failing, JoinRequest, Joined, NotJoined, Piece, Place,
    Search, SearchEnd, SetAside, join_pieces,
};
pub use run::{HeldRun, Progress, Slot, at_work, slot};
pub(crate) use run::{new_slot, start_slot};
pub use search::{Answers, checks_to_find_one};
pub use select::{Choice, Found, Ledger, Selection, Whereabouts, agent_names, newest_start};
pub use words::{check_failed, more_checks, quoted, saved_note, search_takes, why_aside, why_back};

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
    /// Its piece of a swarm was to find something out and not to change files.
    OnlyInvestigated,
    /// It changed files that its piece of a swarm may not change.
    OutsideItsFiles,
    /// Nobody could tell what its piece of a swarm changed.
    ChangesUnknown,
    /// The folder has files that an earlier piece of the swarm did not finish or may not change.
    InDoubt,
    /// They are not in the commit that was checked out when the last piece of a swarm was done there.
    /// Only that one is joined.
    NotCheckedOut,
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

impl Source {
    /// Whether `commit` has what this changed, by whatever commits.
    pub(crate) fn is_in(&self, repo: &Path, commit: &str) -> bool {
        // Changes that were saved are one commit on top of the agent's others.
        let saved = self.saved_because == Some(SavedBecause::UncommittedWork);
        has_changes_of(repo, commit, &self.tip, saved)
    }
}

/// A commit of an agent that completed, made by one that did not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FromIncompleteAgent {
    pub commit: String,
    /// The label of the agent that made it, the name of its worktree, and how it ended.
    pub agent: Option<String>,
    pub call: String,
    pub ending: Option<CallEnding>,
}

/// What to call the way an agent ended that did not complete.
pub fn incomplete_ending(ending: Option<CallEnding>) -> &'static str {
    match ending {
        Some(CallEnding::CutShort) => "cut short",
        Some(CallEnding::Failed) => "failed",
        Some(CallEnding::Stopped) => "stopped",
        Some(CallEnding::Skipped) => "skipped",
        Some(CallEnding::Unfinished) => "never finished",
        Some(CallEnding::Completed) | None => "no record of how it ended",
    }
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
    /// Where its work began. With a `start`, that is where the work it stands on began too.
    pub starting_commit: String,
    /// What its worktree started with of the work of others.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<Start>,
    /// Only sources with commits since the starting commit.
    pub sources: Vec<Source>,
    /// The agent's other commits, which no ref and no agent's checkout holds. An amend, a rebase
    /// and a reset leave such commits, but nothing here says which ones are still wanted.
    pub on_no_branch: Vec<Commit>,
    /// The ids of its commits above that no agent's log shows being made or taken over. The
    /// agent had them checked out or on its branch, so they are listed here.
    pub maker_unknown: Vec<String>,
    /// Its commits above that only agents made which did not complete. Set for an agent that
    /// did: its own work is built on them, or it took them over.
    pub from_incomplete_agents: Vec<FromIncompleteAgent>,
    pub folder: FolderContents,
    /// The commit its worktree was made from, and the one it is at.
    #[serde(skip)]
    pub span: Option<(String, String)>,
    /// What could not be read. The plan is incomplete when any agent has one.
    pub problem: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CommitCounts {
    pub to_join: usize,
    pub saved: usize,
    pub on_no_branch: usize,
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
    /// What the notes say of work that is not in this plan and can be the run's own.
    #[serde(skip)]
    pub not_in_it: Vec<String>,
    /// False when something could not be read, so that work may be missing here.
    pub complete: bool,
    #[serde(skip)]
    pub began: Began,
}

/// What tells apart what was there before a run and what came while it went on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Began {
    /// When it started, in seconds since 1970.
    pub at: i64,
    /// The commit its first agent started from. It is `None` when nothing is left of that agent:
    /// a later one can have started from its work.
    pub from: Option<String>,
}

/// The plan for the finished run in `run_dir`.
pub fn plan(run_dir: &Path) -> Result<JoinPlan, JoinError> {
    let unreadable = JoinError::Unreadable;
    if runner_alive(run_dir).map_err(|e| unreadable(format!("cannot test the run's lock: {e}")))? {
        return Err(JoinError::Running);
    }
    plan_of(run_dir)
}

/// The plan for a run whose lock is free, or held by the caller.
fn plan_of(run_dir: &Path) -> Result<JoinPlan, JoinError> {
    let summary = summarize_folder(run_dir);
    match summary.status {
        RunStatus::Running | RunStatus::Starting => Err(JoinError::Running),
        RunStatus::Unreadable => Err(JoinError::Unreadable(summary.warning.unwrap_or_default())),
        status if !status.is_finished() => Err(JoinError::NotFinished(status)),
        _ => plan_from(run_dir, &summary),
    }
}

/// What differs in `folder`, a worktree of the run, from where it started: in the files there, and in
/// the commit that is checked out, which is the one that a plan takes. `saved` is the branch with
/// what was not committed, or why it could not be saved.
pub(crate) fn changed(
    run_dir: &Path,
    folder: &Path,
    home: &Home,
    saved: Result<Option<String>, String>,
    off_limits: &[String],
) -> Result<Changed, String> {
    let (repo, tree, is_again) = GitWorktrees::of_run(run_dir)?.survey_one(folder)?;
    let start = tree.starting_commit.as_str();
    let head = tree.tip.clone().ok_or("nothing is checked out there")?;
    let mut files = names_between(folder, &[start])?;
    files.extend(new_names(folder)?);
    files.extend(names_between(folder, &[start, &head])?);
    // What came with a merge, a rebase or a pull counts also when it was put back. A join would take
    // the commit that puts it back along, and remove it from the work of whoever made it.
    // A commit that was made anew in the same second as the first one is the same for Git.
    let own_branches = format!("--exclude=refs/heads/{}*", tree.run_branch.0);
    let others = [
        start,
        &own_branches,
        "--glob=refs/heads/talaria/wf/*",
        "HEAD",
    ];
    let only_here = rev_list(&repo, &[&head], &others)?;
    let mut own: BTreeSet<&str> = only_here.iter().map(|commit| commit.id.as_str()).collect();
    let made = tree.steps.iter().filter(|(step, _)| *step == Step::Made);
    let made: BTreeSet<&str> = made.map(|(_, id)| id.as_str()).collect();
    own.retain(|id| made.contains(id));
    let commits = rev_list(&repo, &[&head], &[start])?;
    let ids = commits.iter().map(|commit| commit.id.as_str());
    let foreign: Vec<&str> = ids.filter(|id| !own.contains(id)).collect();
    files.extend(names_of(folder, &foreign)?);
    let mut problem =
        is_again.then(|| "it deleted its folder, which was made again from its branch".to_owned());
    let all = match saved {
        Ok(Some(branch)) => branch_tip(&repo, &branch)?,
        Ok(None) => Some(head.clone()),
        Err(why) => {
            problem = Some(format!("what it had not committed is not saved: {why}"));
            None
        }
    };
    let (mut since, mut left) = (None, BTreeSet::new());
    if let Some(all) = &all {
        left = names_between(folder, &[&head, all])?;
        // What was found can be gone. Then the next one still has this end to be compared with.
        let compared = (home.from.as_ref()).map(|from| names_since(folder, from, all, &head));
        match compared.transpose() {
            Ok(names) => since = names,
            Err(why) => problem = Some(why),
        }
    }
    let looked = Looked {
        tip: Some(head.clone()),
        rest: SavedBecause::NotCheckedOut,
    };
    let agent = Claimant {
        tree: &tree,
        label: None,
        ending: Some(CallEnding::Completed),
        looked: Some(&looked),
    };
    let shares = Claims::new(&repo, vec![start], vec![agent]).settle();
    let elsewhere = shares.into_iter().flat_map(|share| share.sources);
    let elsewhere = elsewhere.filter(|one| one.saved_because == Some(SavedBecause::NotCheckedOut));
    let name = |one: Source| {
        let commit = format!("commit {}", &one.tip[..12]);
        (one.branch.unwrap_or(commit), one.tip)
    };
    let mut are_all = true;
    let mut fit = |names| {
        let (names, is_whole) = fitting(names, &home.files, off_limits);
        are_all &= is_whole;
        names
    };
    let (files, left, since) = (fit(files), fit(left), since.map(&mut fit));
    if !are_all {
        problem = problem.or(Some("too much differs".into()));
    }
    if is_again {
        problem = Some("it deleted its folder, which was made again from its branch".into());
    }
    Ok(Changed {
        files,
        since,
        left,
        end: all.map(|all| Stand { head, all }),
        elsewhere: elsewhere.map(name).take(MOST_BRANCHES).collect(),
        unknown: problem,
        gone: false,
    })
}

/// How many branches a journal line names.
const MOST_BRANCHES: usize = 100;

/// The plan for a run whose agents are done. Its own runner asks for it before the run is closed.
pub(crate) fn plan_from(run_dir: &Path, summary: &RunSummary) -> Result<JoinPlan, JoinError> {
    plan_of_calls(run_dir, summary, |_| true).map_err(JoinError::Unreadable)
}

/// The same for the agents whose worktrees `wanted` names. The rest of the run can be at work.
pub(crate) fn plan_of_calls(
    run_dir: &Path,
    summary: &RunSummary,
    wanted: impl Fn(&str) -> bool,
) -> Result<JoinPlan, String> {
    let records = crate::runner::control::read_records(run_dir)
        .map_err(|e| format!("cannot read the journal: {e}"))?;
    let survey = GitWorktrees::of_run(run_dir)?.survey_of(wanted)?;
    let run_id = run_dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut known: BTreeMap<String, Call<'_>> = BTreeMap::new();
    for call in calls(&records) {
        let name = call.folder();
        // A call that ran again under another key counts by its last start. Pieces of a swarm can
        // share a folder, and there the last one that was done counts.
        let is_done = |call: &Call<'_>| call.ending == CallEnding::Completed;
        let goes_first = |other: &Call<'_>| match other.call_id == call.call_id {
            true => other.started < call.started,
            false => (is_done(other), other.started) < (is_done(&call), call.started),
        };
        if known.get(&name).is_none_or(goes_first) {
            known.insert(name, call);
        }
    }
    // Talaria removed these worktrees because nobody had changed anything in them.
    let untouched = |name: &String| {
        let mark = format!("worktrees/{name}.{UNTOUCHED}");
        run_dir.join(mark).exists() && !survey.trees.iter().any(|tree| tree.call == *name)
    };
    known.retain(|name, _| !untouched(name));
    let forgotten = may_be_forgotten(&survey, summary.started_at_ms);
    let began = summary.started_at_ms / 1000;
    let looked = crate::runner::swarm_work::looked_at(run_dir, &records);
    let mut plan = sort(run_id, summary.status, survey, &known, &looked, began);
    plan.complete &= forgotten.is_none();
    plan.notes.splice(0..0, forgotten);
    plan.notes.extend(untracked_work(&records));
    Ok(plan)
}

/// Why commits of the run can be missing although every log that is left looks whole, or `None`
/// when they cannot. Git removes old log entries on its own and leaves no trace of that. An
/// agent's entries are as old as the run, or older when it set the date Git writes.
fn may_be_forgotten(survey: &Survey, started_at_ms: i64) -> Option<String> {
    let before = match &survey.forgotten_before {
        Ok(before) => *before,
        Err(error) => return Some(error.clone()),
    };
    let started = u64::try_from(started_at_ms / 1000).unwrap_or(0);
    let oldest = survey.oldest_entry.map_or(started, |at| at.min(started));
    if oldest >= before {
        return None;
    }
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_secs());
    let ago = |time: u64| {
        let hours = (now.saturating_sub(time) + 1800) / 3600;
        let (count, unit) = if hours < 48 {
            (hours, "hour")
        } else {
            (hours / 24, "day")
        };
        format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
    };
    let limit = if before > now {
        "at once".to_owned()
    } else {
        format!("after {}", ago(before))
    };
    Some(format!(
        "{} back {}, and in this repository Git can forget commits on no branch {limit}, so some that its agents left may already be gone",
        if oldest < started {
            "the logs of this run go"
        } else {
            "this run goes"
        },
        ago(oldest)
    ))
}

/// Give every commit of the survey one place in the plan.
fn sort(
    run_id: String,
    run_status: RunStatus,
    survey: Survey,
    known: &BTreeMap<String, Call<'_>>,
    looked: &BTreeMap<String, Looked>,
    began_at: i64,
) -> JoinPlan {
    let Survey {
        repo,
        mut trees,
        unusable_records,
        unrecorded_folders,
        mut unrecorded_branches,
        stash,
        ..
    } = survey;
    let call_of = |tree: &AgentTree| known.get(&tree.call);
    trees.sort_by_key(|tree| call_of(tree).map_or(u64::MAX, |call| call.started));
    let mut starting_commits: Vec<String> = Vec::new();
    for tree in &trees {
        if !starting_commits.contains(&tree.starting_commit) {
            starting_commits.push(tree.starting_commit.clone());
        }
    }
    let isolated = known.iter().filter(|(_, call)| call.isolated);
    let first = isolated.min_by_key(|(_, call)| call.started);
    let began = Began {
        at: began_at,
        from: trees
            .first()
            .filter(|tree| first.is_some_and(|(name, _)| *name == tree.call))
            .map(|tree| tree.starting_commit.clone()),
    };
    // The sort is stable, so agents without a recorded end stay in the order they started.
    trees.sort_by_key(|tree| {
        call_of(tree)
            .and_then(|call| call.finished)
            .unwrap_or(u64::MAX)
    });

    let agents = trees.iter().map(|tree| {
        let call = call_of(tree);
        Claimant {
            tree,
            label: call
                .map(|call| call.label)
                .filter(|label| !label.is_empty()),
            ending: call.map(|call| call.ending),
            looked: looked.get(&tree.call),
        }
    });
    let starts = starting_commits.iter().map(String::as_str).collect();
    let mut claims = Claims::new(&repo, starts, agents.collect());
    let shares = claims.settle();
    unrecorded_branches.retain(|(_, tip)| !claims.has(tip));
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
    // What several agents had checked out gets one note.
    let mut left_out: Vec<(String, Vec<String>, BTreeSet<String>, bool)> = Vec::new();
    for (tree, share) in trees.iter().zip(shares) {
        let call = call_of(tree);
        let agent = call
            .map(|call| call.label)
            .filter(|label| !label.is_empty())
            .map(str::to_owned);
        let who = agent.as_deref().unwrap_or(&tree.call);
        if let Some(rebase) = &tree.stopped_rebase {
            notes.push(format!(
                "{rebase} stopped in the folder of agent {who}, so a rewritten commit and its original may both be listed"
            ));
        }
        notes.extend(share.made_by_others(who));
        match share.maker_unknown.len() {
            0 => {}
            1 => notes.push(format!(
                "no agent's log shows who made 1 commit listed under agent {who}; it may be yours, taken over by the agent"
            )),
            many => notes.push(format!(
                "no agent's log shows who made {many} commits listed under agent {who}; they may be yours, taken over by the agent"
            )),
        }
        let mut problems = tree.problems.clone();
        problems.extend(share.problems);
        match claims.looked_at(tree, began_at) {
            Ok(looked) => {
                for (which, commits, new) in looked {
                    let same = left_out.iter_mut().find(|(there, ..)| *there == which);
                    if let Some((_, who_looked, all, any_new)) = same {
                        // One agent can have had two sides of a branch.
                        if !who_looked.iter().any(|agent| agent == who) {
                            who_looked.push(who.to_owned());
                        }
                        all.extend(commits);
                        *any_new |= new;
                    } else {
                        let all = BTreeSet::from_iter(commits);
                        left_out.push((which, vec![who.to_owned()], all, new));
                    }
                }
            }
            Err(error) => problems.push(format!(
                "cannot read the commits its folder had checked out: {error}"
            )),
        }
        complete &= problems.is_empty();
        agents.push(JoinAgent {
            agent,
            call: tree.call.clone(),
            ending: call.map(|call| call.ending),
            starting_commit: tree.starting_commit.clone(),
            start: tree.start.clone(),
            sources: share.sources,
            on_no_branch: share.on_no_branch,
            maker_unknown: share.maker_unknown,
            from_incomplete_agents: share.from_incomplete_agents,
            folder: tree.folder.clone(),
            span: tree.tip.clone().map(|tip| (tree.base.clone(), tip)),
            problem: (!problems.is_empty()).then(|| problems.join("; ")),
        });
    }
    let mut not_in_it = Vec::new();
    for (which, who, commits, new) in &left_out {
        let agents = match who.as_slice() {
            [first @ .., last] if !first.is_empty() => {
                format!("agents {} and {last}", first.join(", "))
            }
            one => format!("agent {}", one.concat()),
        };
        let (count, them) = match commits.len() {
            1 => ("1 commit".to_owned(), "it"),
            many => (format!("{many} commits"), "them"),
        };
        if *new {
            not_in_it.push(format!(
                "{count} under {which}, which {agents} had checked out. No agent's log shows who made {them}."
            ));
        }
        notes.push(format!("{agents} had {which} checked out; no agent's log shows who made {count} there, so this plan leaves {them} out"));
    }
    if let Some(entry) = stash {
        let before = format!("{entry}^@");
        let old = older_than(&repo, began_at, &[&entry], &[&before]);
        if old.map_or(true, |old| old.is_empty()) {
            not_in_it.push(
                "stash entries that came while the run went on. To see them: git stash list".into(),
            );
        }
        notes.push(
            "the repository has stash entries; this plan did not look at them, so check `git stash list` for work of this run"
                .into(),
        );
    }
    for (tree, agent) in trees.iter().zip(&agents) {
        let who = agent.agent.as_deref().unwrap_or(&tree.call);
        let told = tree.start.as_ref().and_then(Start::told);
        notes.extend(told.map(|told| format!("agent {who}: {}", told.replace('\n', " "))));
    }
    let commits = claims.counts;
    JoinPlan {
        run_id,
        run_status,
        source_checkout: repo.display().to_string(),
        starting_commits,
        commits,
        agents,
        notes,
        not_in_it,
        complete,
        began,
    }
}

/// The call a run's branch was made for: the last part of its name.
fn call_in(branch: &str) -> &str {
    branch.rsplit('/').next().unwrap_or(branch)
}
