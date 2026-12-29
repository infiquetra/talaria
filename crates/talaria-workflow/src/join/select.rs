//! What of a plan is joined, as pieces in order, and where every commit of the plan is afterwards.

use super::{
    Commit, JoinAgent, JoinPlan, Joined, NotJoined, Piece, Place, Purpose, SavedBecause, Source,
};
use crate::worktree::{commit_named, independent, older_than, rev_list};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// What the person says beside the plan. Agents go by the names of [`agent_names`], by a label
/// only one agent has, or by the name of their worktree.
#[derive(Clone, Debug, Default)]
pub struct Choice {
    /// Agents whose saved work is joined as well.
    pub include: Vec<String>,
    /// Agents whose work stays out.
    pub skip: Vec<String>,
    /// The commit the branch starts from, as Git can name it.
    pub base: Option<String>,
}

/// Where a source of the plan goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Piece(usize),
    /// The starting commit has all of it.
    InStart,
    LeftOut,
    Saved,
}

/// The part of a plan that is joined.
#[derive(Debug, PartialEq, Eq)]
pub struct Selection<'p> {
    pub start: String,
    /// One for each agent: first the work that holds that of others, then in the plan's order. Work
    /// that was only saved comes behind the work of all agents that completed, so that it cannot
    /// get in their way.
    pub pieces: Vec<Piece>,
    /// For [`JoinRequest::merges`](super::JoinRequest::merges).
    pub merges: Vec<String>,
    /// Every source of the plan with the place of its agent there.
    ways: Vec<(usize, &'p Source, Way)>,
}

/// Where commits are after a join.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whereabouts {
    InBranch,
    /// The place of their piece in the request.
    SetAside(usize),
    LeftOut,
    Saved,
    /// They were to be joined and are nowhere. That is a fault of the join.
    Missing,
}

/// Commits of one source that are in one place. A source that was set aside always has an entry,
/// also when all its commits are listed under another one.
#[derive(Debug, PartialEq, Eq)]
pub struct Found<'p> {
    /// The place of the agent in the plan.
    pub agent: usize,
    pub source: &'p Source,
    /// Also those the plan does not list, because another agent started from them.
    pub commits: Vec<Commit>,
    pub place: Whereabouts,
    /// Whether the agent was to be left out.
    pub skipped: bool,
}

/// Where the work of a plan is after a join.
#[derive(Debug, PartialEq, Eq)]
pub struct Ledger<'p> {
    pub found: Vec<Found<'p>>,
    /// How many commits the join brought to the start that are no agent's work. They were in what
    /// the agents started from: with an older start, everything from before the run is among them.
    pub brought_along: usize,
}

/// What to call each agent, in the plan's order: its label, with the start of its worktree's
/// name when another agent has the same label or it has none.
pub fn agent_names(plan: &JoinPlan) -> Vec<String> {
    let mut uses: BTreeMap<&str, usize> = BTreeMap::new();
    let labels = plan.agents.iter().map(|agent| agent.agent.as_deref());
    for label in labels.flatten() {
        *uses.entry(label).or_default() += 1;
    }
    let name = |agent: &JoinAgent| {
        let (digest, occurrence) = agent.call.split_once('-').unwrap_or((&agent.call, "0"));
        let call = format!("{}-{occurrence}", digest.get(..8).unwrap_or(digest));
        match agent.agent.as_deref() {
            Some(label) if uses.get(label) == Some(&1) => label.to_owned(),
            Some(label) => format!("{label} [{call}]"),
            None => format!("[{call}]"),
        }
    };
    plan.agents.iter().map(name).collect()
}

impl<'p> Selection<'p> {
    /// Choose from `plan`. It fails with [`NotJoined::Failed`] when there is nothing to join.
    pub fn of(plan: &'p JoinPlan, choice: &Choice) -> Result<Self, NotJoined> {
        let repo = Path::new(&plan.source_checkout);
        let names = agent_names(plan);
        let find = |wanted: &[String]| -> Result<BTreeSet<usize>, NotJoined> {
            let find = |name: &String| find(plan, &names, name).map_err(NotJoined::Refused);
            wanted.iter().map(find).collect()
        };
        let (include, skip) = (find(&choice.include)?, find(&choice.skip)?);
        if let Some(&both) = include.intersection(&skip).next() {
            return Err(NotJoined::Refused(format!(
                "{} is both to be taken in and to be left out",
                names[both]
            )));
        }
        let saved = |agent: usize| {
            let sources = plan.agents[agent].sources.iter();
            sources.filter(|source| source.purpose == Purpose::Saved)
        };
        if let Some(&agent) = include.iter().find(|&&agent| saved(agent).count() == 0) {
            return Err(NotJoined::Refused(format!(
                "nothing of {} is saved beside what is joined anyway",
                names[agent]
            )));
        }

        let mut groups: Vec<(usize, String, Vec<&Source>)> = Vec::new();
        let mut done = 0;
        for (agent, name) in names.iter().enumerate() {
            let sources = plan.agents[agent].sources.iter();
            let own = sources.filter(|source| source.purpose == Purpose::Join);
            if !skip.contains(&agent) {
                let own: Vec<&Source> = own.collect();
                done += usize::from(!own.is_empty());
                groups.push((agent, name.clone(), own));
            }
        }
        for &agent in &include {
            let snapshot =
                |source: &&Source| source.saved_because == Some(SavedBecause::UncommittedWork);
            let own = saved(agent).filter(|source| !snapshot(source)).collect();
            groups.push((agent, names[agent].clone(), own));
            // A later save usually has everything an earlier one has.
            for source in saved(agent).filter(snapshot).rev() {
                let name = format!("{} (saved uncommitted work)", names[agent]);
                groups.push((agent, name, vec![source]));
            }
        }
        groups.retain(|(_, _, sources)| !sources.is_empty());
        let start = match &choice.base {
            Some(base) => commit_named(repo, base)
                .map_err(|_| NotJoined::Refused(format!("{base} names no commit here")))?,
            None => common_start(plan, groups.iter().map(|(agent, ..)| *agent))?,
        };

        let mut all = Vec::new();
        for (_, name, sources) in groups {
            let tips: Vec<&str> = sources.iter().map(|source| source.tip.as_str()).collect();
            // How the plan divides an agent's work can change with the branches there are.
            let tips = independent(repo, &tips).map_err(NotJoined::Failed)?;
            all.push((Piece { name, tips }, sources));
        }
        by_what_they_hold(repo, &start, &mut all[..done]).map_err(NotJoined::Failed)?;
        let mut pieces = Vec::new();
        let mut taken: Vec<(&Source, Way)> = Vec::new();
        for (piece, sources) in all {
            let tips: Vec<&str> = piece.tips.iter().map(String::as_str).collect();
            let new = rev_list(repo, &tips, &[&start]).map_err(NotJoined::Failed)?;
            let way = if new.is_empty() {
                Way::InStart
            } else {
                pieces.push(piece);
                Way::Piece(pieces.len() - 1)
            };
            taken.extend(sources.into_iter().map(|source| (source, way)));
        }
        if pieces.is_empty() {
            return Err(NotJoined::Failed(format!(
                "there is nothing to join that {start} does not have"
            )));
        }
        let agents = plan.agents.iter().enumerate();
        let all = agents.flat_map(|(at, agent)| agent.sources.iter().map(move |one| (at, one)));
        let ways = all.map(|(agent, source)| {
            let way = taken.iter().find(|(one, _)| std::ptr::eq(*one, source));
            let way = way.map_or_else(
                || match source.purpose {
                    Purpose::Join => Way::LeftOut,
                    Purpose::Saved => Way::Saved,
                },
                |(_, way)| *way,
            );
            (agent, source, way)
        });
        Ok(Self {
            start,
            merges: merges(plan).into_iter().map(str::to_owned).collect(),
            ways: ways.collect(),
            pieces,
        })
    }

    /// Say where every commit of `plan` is after the join. This asks Git what the joined commit
    /// holds, and does not take the join's word for it.
    pub fn ledger(&self, plan: &JoinPlan, joined: &Joined) -> Result<Ledger<'p>, String> {
        let starts: Vec<&str> = plan.starting_commits.iter().map(String::as_str).collect();
        let repo = Path::new(&plan.source_checkout);
        let mut held = BTreeSet::new();
        for not in [&starts[..], &[self.start.as_str()]] {
            let commits = rev_list(repo, &[&joined.commit], not)?;
            held.extend(commits.into_iter().map(|commit| commit.id));
        }
        let made = self.made(repo, plan)?;
        let merges = merges(plan);
        let tips: Vec<&str> = self
            .ways
            .iter()
            .map(|(_, one, _)| one.tip.as_str())
            .collect();
        // The merges of the join itself are in no source.
        let brought = rev_list(repo, &tips, &[&self.start])?.into_iter();
        let along = brought.filter(|one| held.contains(&one.id) && !made.contains(&one.id));
        let along = along.filter(|one| !merges.contains(one.id.as_str()));
        let brought_along = along.count();
        let mut unlisted = self.unlisted(repo, joined, &made)?;
        let mut all = Vec::new();
        for (at, &(agent, source, way)) in self.ways.iter().enumerate() {
            let more = unlisted.remove(&at).unwrap_or_default();
            let own = more.into_iter().chain(source.commits.clone());
            let (inside, outside) =
                own.partition::<Vec<Commit>, _>(|commit| held.contains(&commit.id));
            let rest = match way {
                Way::Piece(at) if matches!(joined.pieces[at], Place::SetAside(_)) => {
                    Whereabouts::SetAside(at)
                }
                Way::Piece(_) | Way::InStart => Whereabouts::Missing,
                Way::LeftOut => Whereabouts::LeftOut,
                Way::Saved => Whereabouts::Saved,
            };
            for (commits, place) in [(inside, Whereabouts::InBranch), (outside, rest)] {
                if !commits.is_empty() || matches!(place, Whereabouts::SetAside(_)) {
                    all.push(Found {
                        agent,
                        source,
                        commits,
                        place,
                        skipped: way == Way::LeftOut,
                    });
                }
            }
        }
        Ok(Ledger {
            found: all,
            brought_along,
        })
    }

    /// The commits that count as work of the agents: what the plan lists, and what an agent added
    /// to the commit it started from. What the run's first agent started from is nobody's work here.
    /// When there may be agents the plan does not know, they may have made anything that came after
    /// the run began.
    fn made(&self, repo: &Path, plan: &JoinPlan) -> Result<BTreeSet<String>, String> {
        let ids = |commits: Vec<Commit>| commits.into_iter().map(|commit| commit.id);
        let from: Vec<&str> = plan.began.from.as_deref().into_iter().collect();
        let mut made = BTreeSet::new();
        let mut all = Vec::new();
        for agent in &plan.agents {
            let sources = agent.sources.iter();
            made.extend(
                sources
                    .clone()
                    .flat_map(|source| ids(source.commits.clone())),
            );
            let tips: Vec<&str> = sources.map(|source| source.tip.as_str()).collect();
            let not = [&from[..], &[&agent.starting_commit]].concat();
            made.extend(ids(rev_list(repo, &tips, &not)?));
            all.extend(tips);
        }
        if !plan.complete {
            let old = older_than(repo, plan.began.at, &all, &from)?;
            let came = ids(rev_list(repo, &all, &from)?);
            made.extend(came.filter(|commit| !old.contains(commit)));
        }
        let merges = merges(plan);
        made.retain(|commit| !merges.contains(commit.as_str()));
        Ok(made)
    }

    /// What the sources bring of the work in `made` that the plan lists under none of them:
    /// commits of one agent that another agent started from. The numbers are places in
    /// `self.ways`.
    fn unlisted(
        &self,
        repo: &Path,
        joined: &Joined,
        made: &BTreeSet<String>,
    ) -> Result<BTreeMap<usize, Vec<Commit>>, String> {
        let listed = self.ways.iter().flat_map(|(_, source, _)| &source.commits);
        let mut seen: BTreeSet<String> = listed.map(|commit| commit.id.clone()).collect();
        let mut found = Vec::new();
        for (at, (_, source, way)) in self.ways.iter().enumerate() {
            let not = match way {
                Way::Piece(_) => &self.start,
                Way::LeftOut => &joined.commit,
                Way::InStart | Way::Saved => continue,
            };
            let mut commits = rev_list(repo, &[&source.tip], &[not])?;
            commits.retain(|commit| made.contains(&commit.id) && !seen.contains(&commit.id));
            found.push((*way == Way::LeftOut, at, commits));
        }
        // What is under several belongs to the one with the least of it: the others built on that.
        found.sort_by_key(|(left_out, _, commits)| (*left_out, commits.len()));
        let own = |(_, at, mut commits): (bool, usize, Vec<Commit>)| {
            commits.retain(|commit| seen.insert(commit.id.clone()));
            (at, commits)
        };
        Ok(found.into_iter().map(own).collect())
    }
}

/// The commits Talaria made to join work for the plan's agents to start from.
fn merges(plan: &JoinPlan) -> BTreeSet<&str> {
    let starts = plan.agents.iter().filter_map(|agent| agent.start.as_ref());
    starts
        .flat_map(|start| &start.merges)
        .map(String::as_str)
        .collect()
}

/// The commits `tips` have and `start` does not.
pub(super) fn added(repo: &Path, tips: &[&str], start: &str) -> Result<BTreeSet<String>, String> {
    let new = rev_list(repo, tips, &[start])?;
    Ok(new.into_iter().map(|commit| commit.id).collect())
}

/// Put the pieces that hold the work of others first, those with the most of it before the rest.
/// Otherwise a piece that is in the way of that work would keep out all that stands on it too.
fn by_what_they_hold<T>(repo: &Path, start: &str, pieces: &mut [(Piece, T)]) -> Result<(), String> {
    let mut held = BTreeMap::new();
    for (piece, _) in &*pieces {
        let tips: Vec<&str> = piece.tips.iter().map(String::as_str).collect();
        let new = added(repo, &tips, start)?;
        let holds = |(other, _): &&(Piece, T)| other.tips.iter().all(|tip| new.contains(tip));
        // Each holds itself.
        held.insert(piece.name.clone(), pieces.iter().filter(holds).count());
    }
    pieces.sort_by_key(|(piece, _)| Reverse(held.get(&piece.name).copied()));
    Ok(())
}

/// The place in the plan of the agent called `wanted`.
fn find(plan: &JoinPlan, names: &[String], wanted: &str) -> Result<usize, String> {
    let is = |(agent, name): (&JoinAgent, &String)| {
        name == wanted || agent.call == wanted || agent.agent.as_deref() == Some(wanted)
    };
    let agents = plan.agents.iter().zip(names).enumerate();
    let found: Vec<usize> = agents
        .filter(|(_, one)| is(*one))
        .map(|(at, _)| at)
        .collect();
    match found[..] {
        [one] => Ok(one),
        [] => Err(format!(
            "no agent of this run is called {wanted}; the plan has their names"
        )),
        _ => {
            let names: Vec<&str> = found.iter().map(|&at| names[at].as_str()).collect();
            Err(format!(
                "{} agents of this run are called {wanted}: {}",
                names.len(),
                names.join(", ")
            ))
        }
    }
}

/// Where a joined branch can start when nobody names a commit: where the agents with work to join
/// started, or the newest such commit when it holds the others.
pub fn newest_start(plan: &JoinPlan) -> Option<String> {
    let joins = |agent: &&JoinAgent| agent.sources.iter().any(|s| s.purpose == Purpose::Join);
    let agents = plan.agents.iter().filter(joins);
    let starts: BTreeSet<&str> = agents.map(|a| a.starting_commit.as_str()).collect();
    let starts: Vec<&str> = starts.into_iter().collect();
    let newest = independent(Path::new(&plan.source_checkout), &starts).ok()?;
    <[String; 1]>::try_from(newest).ok().map(|[one]| one)
}

/// The commit all of `agents` started from.
fn common_start(plan: &JoinPlan, agents: impl Iterator<Item = usize>) -> Result<String, NotJoined> {
    let starts: BTreeSet<&str> = agents
        .map(|agent| plan.agents[agent].starting_commit.as_str())
        .collect();
    let all = plan.starting_commits.iter().map(String::as_str);
    let starts: Vec<&str> = all.filter(|start| starts.contains(start)).collect();
    match starts[..] {
        [one] => Ok(one.to_owned()),
        [] => Err(NotJoined::Failed("there is nothing to join".into())),
        _ => Err(NotJoined::Refused(format!(
            "the agents started from different commits: {}. Say with --base <commit> where the joined branch starts, for example from the newest of them",
            starts.join(", ")
        ))),
    }
}
