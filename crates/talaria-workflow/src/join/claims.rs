//! Which agent of a run gets which commit.
//!
//! There is one ordered list of claims, and a commit goes to the first claim that reaches it:
//!
//! 1. The agents that completed, in the order they finished. An agent claims what its log made,
//!    what it took over and its folder still holds at the end, what its log came to without
//!    saying how, unless a log tells who made that, and the branch the run made for it.
//! 2. The other agents, the same way.
//! 3. The uncommitted work Talaria saved.
//! 4. What a folder only had checked out.
//!
//! A claim to a commit reaches everything that commit is built on since the agent's start. Only
//! work that is still there needs what it is built on, though: a commit that nothing holds any
//! more claims only others that nothing holds.

use super::{
    Commit, CommitCounts, FromIncompleteAgent, InStart, Purpose, SavedBecause, Source,
    incomplete_ending,
};
use crate::{
    runner::CallEnding,
    worktree::{ALL_REFS, AgentTree, Step, holder, older_than, rev_list},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// An agent with a worktree, for its claims.
pub(super) struct Claimant<'a> {
    pub tree: &'a AgentTree,
    pub label: Option<&'a str>,
    pub ending: Option<CallEnding>,
    /// What is known of its work, for an agent of a swarm.
    pub looked: Option<&'a Looked>,
}
impl Claimant<'_> {
    fn completed(&self) -> bool {
        self.ending == Some(CallEnding::Completed)
    }
}

/// What a swarm says of the work in one of its folders.
#[derive(Default)]
pub(crate) struct Looked {
    /// Why it is only kept.
    pub kept: Option<SavedBecause>,
    /// The commit that was checked out when the last piece was done there. It is all that is joined.
    pub tip: Option<String>,
}

/// What one agent gets.
#[derive(Default)]
pub(super) struct Share {
    pub sources: Vec<Source>,
    pub on_no_branch: Vec<Commit>,
    pub maker_unknown: Vec<String>,
    pub from_incomplete_agents: Vec<FromIncompleteAgent>,
    pub problems: Vec<String>,
}
impl Share {
    /// Its commits, without uncommitted changes Talaria saved.
    fn made(&self) -> impl Iterator<Item = &str> {
        let sources = self.sources.iter();
        let made = sources.filter(|s| s.saved_because != Some(SavedBecause::UncommittedWork));
        ids(made
            .flat_map(|source| &source.commits)
            .chain(&self.on_no_branch))
    }

    /// What to say of the commits to join that agent `who` brings along from agents that did not
    /// complete, one sentence for each of those.
    pub fn made_by_others(&self, who: &str) -> Vec<String> {
        let mut makers: BTreeMap<&str, Vec<&FromIncompleteAgent>> = BTreeMap::new();
        let gone: Vec<&str> = ids(&self.on_no_branch).collect();
        let from = self.from_incomplete_agents.iter();
        for from in from.filter(|from| !gone.contains(&from.commit.as_str())) {
            makers.entry(&from.call).or_default().push(from);
        }
        let say = |(call, from): (&str, Vec<&FromIncompleteAgent>)| {
            let ids = from.iter().map(|f| f.commit.get(..12).unwrap_or(&f.commit));
            let (count, were) = match from.len() {
                1 => ("1 commit".to_owned(), "was"),
                many => (format!("{many} commits"), "were"),
            };
            // The call tells two agents of one name apart.
            let maker = from.first().and_then(|from| from.agent.as_deref());
            let maker = maker.filter(|maker| *maker != who);
            format!(
                "{count} to join with the work of agent {who} {were} made by agent {}, which did not complete ({}): {}",
                maker.unwrap_or(call),
                incomplete_ending(from.first().and_then(|from| from.ending)),
                ids.collect::<Vec<_>>().join(", ")
            )
        };
        makers.into_iter().map(say).collect()
    }
}

/// A commit with what it is built on, as far as no other line of the agent has that.
struct Line {
    branch: Option<String>,
    tip: String,
    /// Oldest first.
    commits: Vec<Commit>,
    /// Whether nothing holds the commits any more. They stand under no source.
    gone: bool,
    /// Whether the agent's log tells how it came to it. The branch or the folder alone does not.
    told: bool,
}

/// What one agent can claim, in the order of the claims.
type Work = [Vec<Line>; 3];
const OWN: usize = 0;
const SAVED: usize = 1;
const SEEN: usize = 2;

pub(super) struct Claims<'a> {
    repo: &'a Path,
    /// In the order they finished.
    agents: Vec<Claimant<'a>>,
    /// The commits the agents started from.
    starts: Vec<&'a str>,
    /// The commits whose maker is certain: a log tells of it, or Talaria saved its work.
    made: BTreeSet<&'a str>,
    /// The branches Talaria saved uncommitted work to.
    saved: Vec<&'a str>,
    /// Every other ref, as `rev-list` takes them.
    refs: Vec<String>,
    /// What Talaria made to join work for an agent to start from. It is nobody's work.
    merges: BTreeSet<&'a str>,
    /// The commits that have a place in the plan.
    listed: BTreeSet<String>,
    pub counts: CommitCounts,
}

fn ids<'c>(commits: impl IntoIterator<Item = &'c Commit>) -> impl Iterator<Item = &'c str> {
    commits.into_iter().map(|commit| commit.id.as_str())
}

impl<'a> Claims<'a> {
    pub fn new(repo: &'a Path, starts: Vec<&'a str>, agents: Vec<Claimant<'a>>) -> Self {
        let saved = agents.iter().flat_map(|agent| &agent.tree.saved);
        let saved: Vec<&str> = saved.map(|(name, _)| name.as_str()).collect();
        let without = saved.iter().map(|name| format!("--exclude={name}"));
        let steps = agents.iter().flat_map(|agent| &agent.tree.steps);
        let made = steps
            .filter(|(step, _)| *step == Step::Made)
            .map(|(_, id)| id);
        let tips = agents
            .iter()
            .flat_map(|agent| &agent.tree.saved)
            .map(|(_, tip)| tip);
        let starts_made = agents.iter().filter_map(|agent| agent.tree.start.as_ref());
        let merges = starts_made.flat_map(|start| &start.merges);
        Self {
            repo,
            merges: merges.map(String::as_str).collect(),
            refs: without.chain(ALL_REFS.map(str::to_owned)).collect(),
            made: made.chain(tips).map(String::as_str).collect(),
            agents,
            starts,
            saved,
            listed: BTreeSet::new(),
            counts: CommitCounts::default(),
        }
    }

    pub fn has(&self, id: &str) -> bool {
        self.listed.contains(id) || self.starts.contains(&id)
    }

    /// Give every commit its place. The result has one share for each agent.
    pub fn settle(&mut self) -> Vec<Share> {
        let mut shares: Vec<Share> = Vec::new();
        let mut works: Vec<Work> = Vec::new();
        for agent in &self.agents {
            let work = self.work(agent.tree);
            let (work, problems) = match work.and_then(|work| self.checked_out(agent, work)) {
                Ok(work) => (work, Vec::new()),
                Err(e) => (
                    Work::default(),
                    vec![format!("cannot read the commits it left: {e}")],
                ),
            };
            works.push(work);
            shares.push(Share {
                problems,
                ..Share::default()
            });
        }
        let mut order: Vec<usize> = (0..works.len()).collect();
        order.sort_by_key(|&agent| !self.agents[agent].completed());
        for kind in [OWN, SAVED, SEEN] {
            for &agent in &order {
                for line in &works[agent][kind] {
                    let is_other = |looked: &&Looked| looked.tip.as_ref() != Some(&line.tip);
                    let because = match (kind, self.agents[agent].looked) {
                        (SAVED, _) => Some(SavedBecause::UncommittedWork),
                        _ if !self.agents[agent].completed() => {
                            Some(SavedBecause::AgentDidNotComplete)
                        }
                        (_, Some(looked)) if looked.kept.is_some() => looked.kept,
                        (_, looked) => {
                            (looked.filter(is_other)).map(|_| SavedBecause::NotCheckedOut)
                        }
                    };
                    self.list(agent, line, because, &mut shares[agent]);
                }
            }
        }
        self.name_makers(&order, &works, &mut shares);
        shares
    }

    /// `work` with the commit that is joined from a folder of a swarm as a line of its own, whatever
    /// became of the branches since.
    fn checked_out(&self, agent: &Claimant, mut work: Work) -> Result<Work, String> {
        let looked = agent.looked.filter(|looked| looked.kept.is_none());
        let Some(tip) = looked.and_then(|looked| looked.tip.as_ref()) else {
            return Ok(work);
        };
        let tree = agent.tree;
        let commits = rev_list(self.repo, &[tip], &[&tree.starting_commit])?;
        let has: BTreeSet<&str> = ids(&commits).collect();
        for lines in [OWN, SEEN] {
            work[lines].retain(|line| !has.contains(line.tip.as_str()));
        }
        let known = [tree.branch.as_deref().unwrap_or(""), &tree.run_branch.0];
        let line = Line {
            branch: holder(self.repo, tip, &known, &self.saved)?,
            tip: tip.clone(),
            commits,
            gone: false,
            // Another agent may have made all of it.
            told: true,
        };
        work[OWN].insert(0, line);
        Ok(work)
    }

    fn work(&self, tree: &AgentTree) -> Result<Work, String> {
        let start = tree.starting_commit.as_str();
        // A ref holds a commit, and so does what a folder or saved work ends on.
        let ends = self.agents.iter().flat_map(|agent| {
            let saved = agent.tree.saved.iter().map(|(_, tip)| tip);
            agent.tree.tip.iter().chain(saved)
        });
        let mut holders = self.not_on_refs(start);
        holders.extend(&self.starts);
        holders.extend(ends.map(String::as_str));
        // An entry that does not say how the folder came to a commit gives way to one that does.
        let step_to = |step: Step, id: &str| match step {
            Step::Unclear if self.made.contains(id) => Step::Seen,
            step => step,
        };
        let steps = |wanted: &dyn Fn(Step, &str) -> bool| -> Vec<&str> {
            let steps = tree.steps.iter().map(|(step, id)| (*step, id.as_str()));
            let steps = steps.filter(|(step, id)| wanted(step_to(*step, id), id));
            steps.map(|(_, id)| id).collect()
        };
        // The last commit of those that were taken over is there as one the folder was at.
        let at = rev_list(self.repo, &steps(&|step, _| step != Step::Taken), &holders)?;
        let gone: BTreeSet<&str> = ids(&at).collect();
        let gone_by = |by: Step| {
            let tips = steps(&|step, id| step == by && gone.contains(id));
            rev_list(self.repo, &tips, &holders)
        };
        let (made, unclear) = (gone_by(Step::Made)?, gone_by(Step::Unclear)?);
        // Only what the folder took over asks for that.
        let took = tree.steps.iter().any(|(step, _)| *step == Step::Taken);
        let at_end = match tree.tip.as_deref().filter(|_| took) {
            Some(tip) => rev_list(self.repo, &[tip], &[start])?,
            None => Vec::new(),
        };
        let at_end: BTreeSet<&str> = ids(&at_end).collect();
        let of_none = |commits: &[Commit], told| Line {
            branch: None,
            tip: String::new(),
            commits: commits.to_vec(),
            gone: true,
            told,
        };

        let mut covered = BTreeSet::from([start.to_owned()]);
        let tips = steps(&|step, id| match step {
            Step::Made => !gone.contains(id),
            Step::Taken => at_end.contains(id),
            Step::Seen | Step::Unclear => false,
        });
        let mut own = self.lines(tree, tips, true, &mut covered)?;
        own.iter_mut().for_each(|line| line.told = true);
        let mut tips = steps(&|step, id| step == Step::Unclear && !gone.contains(id));
        tips.extend(tree.run_branch.1.as_deref());
        own.extend(self.lines(tree, tips, true, &mut covered)?);
        own.extend([of_none(&made, true), of_none(&unclear, false)]);

        let (mut saved, mut below) = (Vec::new(), Vec::new());
        for (branch, tip) in &tree.saved {
            let mut commits = rev_list(self.repo, &[tip], &[start])?;
            saved.push(Line {
                branch: Some(branch.clone()),
                tip: tip.clone(),
                commits: commits.pop().into_iter().collect(),
                gone: false,
                told: true,
            });
            // The changes were saved on top of the commit the folder was at.
            below.extend(commits.pop());
        }

        // With a damaged log, the agent may have made any commit its folder was at.
        let any = !tree.whole_log;
        let mut tips = steps(&|step, id| any && step != Step::Taken && !gone.contains(id));
        tips.extend(ids(&below).chain(tree.tip.as_deref()));
        let mut seen = self.lines(tree, tips, any, &mut covered)?;
        seen.push(of_none(&at, false));
        Ok([own, saved, seen])
    }

    /// What `rev-list` is to leave out to give only the commits no ref holds.
    fn not_on_refs<'s>(&'s self, start: &'s str) -> Vec<&'s str> {
        let refs = self.refs.iter().map(String::as_str);
        refs.chain([start]).collect()
    }

    /// The lines that end in `tips`, which are given oldest first, without what is `covered`.
    /// `on_refs` tells whether commits that a ref holds count as well.
    fn lines(
        &self,
        tree: &AgentTree,
        tips: Vec<&str>,
        on_refs: bool,
        covered: &mut BTreeSet<String>,
    ) -> Result<Vec<Line>, String> {
        let start = tree.starting_commit.as_str();
        let known = [tree.branch.as_deref().unwrap_or(""), &tree.run_branch.0];
        let mut lines = Vec::new();
        let mut tips: Vec<String> = tips.into_iter().map(str::to_owned).collect();
        // The newest commit of a line brings the ones before it.
        while let Some(tip) = tips.pop() {
            if !covered.insert(tip.clone()) {
                continue;
            }
            let branch = holder(self.repo, &tip, &known, &self.saved)?;
            let on_ref = branch.as_deref().is_some_and(|b| !self.saved.contains(&b));
            let mut commits = Vec::new();
            if on_refs {
                commits = rev_list(self.repo, &[&tip], &[start])?;
            }
            if !on_ref {
                let apart = rev_list(self.repo, &[&tip], &self.not_on_refs(start))?;
                // It can be built on commits that a ref holds. They are lines of their own.
                commits.retain(|commit| !apart.contains(commit));
                tips.extend(ids(&commits).map(str::to_owned));
                commits = apart;
            }
            covered.extend(ids(&commits).map(str::to_owned));
            if !commits.is_empty() {
                lines.push(Line {
                    branch,
                    tip,
                    commits,
                    gone: false,
                    told: false,
                });
            }
        }
        lines.reverse();
        Ok(lines)
    }

    /// List the commits of this line that have no place yet under the agent.
    fn list(
        &mut self,
        agent: usize,
        line: &Line,
        because: Option<SavedBecause>,
        share: &mut Share,
    ) {
        let mut commits = line.commits.clone();
        commits.retain(|commit| !self.merges.contains(commit.id.as_str()));
        if line.gone {
            commits.retain(|commit| self.listed.insert(commit.id.clone()));
            self.counts.on_no_branch += commits.len();
            share.on_no_branch.append(&mut commits);
            return;
        }
        let start = self.agents[agent].tree.starting_commit.as_str();
        let in_starting_commits = match self.take_started(&mut commits, &line.tip, start) {
            Ok(taken) => taken,
            Err(error) => {
                let name = line.branch.as_deref().unwrap_or(&line.tip);
                let problem = format!("cannot read the commits of {name}: {error}");
                return share.problems.push(problem);
            }
        };
        let since_start = commits.len();
        commits.retain(|commit| self.listed.insert(commit.id.clone()));
        let counted_elsewhere = since_start - commits.len();
        let says_more = !in_starting_commits.is_empty() || (line.told && counted_elsewhere > 0);
        if commits.is_empty() && !says_more {
            return;
        }
        let (purpose, count) = match because {
            Some(_) => (Purpose::Saved, &mut self.counts.saved),
            None => (Purpose::Join, &mut self.counts.to_join),
        };
        *count += commits.len();
        share.sources.push(Source {
            purpose,
            saved_because: because,
            branch: line.branch.clone(),
            tip: line.tip.clone(),
            commits,
            in_starting_commits,
            counted_elsewhere,
        });
    }

    /// Take out of `commits` what another agent of the run started from.
    fn take_started(
        &mut self,
        commits: &mut Vec<Commit>,
        tip: &str,
        starting_commit: &str,
    ) -> Result<Vec<InStart>, String> {
        let mut taken = Vec::new();
        for start in self.starts.iter().filter(|id| **id != starting_commit) {
            let left = rev_list(self.repo, &[tip], &[starting_commit, start])?;
            let left: BTreeSet<&str> = ids(&left).collect();
            let before = commits.len();
            // One that is counted here has its place. It is not counted again for another branch.
            commits.retain(|commit| {
                left.contains(commit.id.as_str()) || !self.listed.insert(commit.id.clone())
            });
            if commits.len() < before {
                taken.push(InStart {
                    starting_commit: (*start).to_owned(),
                    commits: before - commits.len(),
                });
            }
        }
        Ok(taken)
    }

    /// Say of each share which commits an agent made that did not complete although one that did
    /// gets them, and which no log shows being made, however the agent came to them.
    fn name_makers(&self, order: &[usize], works: &[Work], shares: &mut [Share]) {
        // What a log comes to without saying how.
        let steps = self.agents.iter().flat_map(|agent| &agent.tree.steps);
        let unclear = steps.filter(|(step, _)| *step == Step::Unclear);
        let unclear: BTreeSet<&str> = unclear.map(|(_, id)| id.as_str()).collect();
        // Agents can make the same commit. One that completed comes first here.
        let mut makers: BTreeMap<&str, &Claimant> = BTreeMap::new();
        for agent in order.iter().map(|&agent| &self.agents[agent]) {
            for (_, id) in agent.tree.steps.iter().filter(|(s, _)| *s == Step::Made) {
                makers.entry(id).or_insert(agent);
            }
        }
        for &agent in order {
            // With a damaged log, its branch tells more than the log does.
            let ([own, saved, _], agent) = (&works[agent], &self.agents[agent]);
            let own = own.iter().filter(|_| !agent.tree.whole_log);
            let own = own.flat_map(|line| ids(&line.commits));
            let own = own.filter(|id| !unclear.contains(id));
            for id in own.chain(saved.iter().flat_map(|line| ids(&line.commits))) {
                makers.entry(id).or_insert(agent);
            }
        }
        for (agent, share) in self.agents.iter().zip(shares) {
            let from = share.made().filter_map(|id| Some((id, makers.get(id)?)));
            let from = from.filter(|(_, maker)| agent.completed() && !maker.completed());
            let from = from.map(|(id, maker)| FromIncompleteAgent {
                commit: id.to_owned(),
                agent: maker.label.map(str::to_owned),
                call: maker.tree.call.clone(),
                ending: maker.ending,
            });
            let from: Vec<_> = from.collect();
            let named = |id: &str| from.iter().any(|from| from.commit == id);
            let unknown = share.made();
            let unknown = unknown.filter(|id| !self.made.contains(id) && !named(id));
            share.maker_unknown = unknown.map(str::to_owned).collect();
            share.from_incomplete_agents = from;
        }
    }

    /// The commits an agent's folder had checked out that have no place in the plan, by the
    /// branch or the commit it had there. No log shows them being made. The last part says whether
    /// some are from after `began`, in seconds since 1970, and so can be work of the run.
    pub fn looked_at(
        &self,
        tree: &AgentTree,
        began: i64,
    ) -> Result<Vec<(String, Vec<String>, bool)>, String> {
        let seen = tree.steps.iter().rev().filter(|(s, _)| *s == Step::Seen);
        let seen: Vec<&str> = seen.map(|(_, id)| id.as_str()).collect();
        // What another agent started from has a place only if it was counted there.
        let start = [tree.starting_commit.as_str()];
        let all = rev_list(self.repo, &seen, &start)?;
        let missing = ids(&all).filter(|id| !self.listed.contains(*id));
        let missing = missing.filter(|id| !self.merges.contains(id));
        let mut missing: BTreeSet<String> = missing.map(str::to_owned).collect();
        let mut looked = Vec::new();
        for id in seen {
            if !missing.contains(id) {
                continue;
            }
            let there = rev_list(self.repo, &[id], &start)?;
            let there: Vec<String> = ids(&there).filter_map(|id| missing.take(id)).collect();
            let old = older_than(self.repo, began, &[id], &start)?;
            let new = there.iter().any(|id| !old.contains(id));
            let which = holder(self.repo, id, &[], &self.saved)?
                .map_or_else(|| format!("commit {id}"), |name| format!("branch {name}"));
            looked.push((which, there, new));
        }
        Ok(looked)
    }
}
