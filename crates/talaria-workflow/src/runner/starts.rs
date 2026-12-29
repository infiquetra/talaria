//! The worktrees of a run's agents, with the start of those that go on from the work of others.
//!
//! Such a worktree starts from one commit that holds what the others committed, and those they
//! stand on themselves: from the last of them when it is built on the rest, else from a join of
//! them, made as the end of a run makes it, in the run's `starts` folder. Git is asked what of
//! everybody's work that commit has. The worktree's record keeps the answer and is written before
//! Git makes the folder. A call that has a record is never joined for again, so a resume gives the
//! same folder.

use super::{control::read_records, joined_work::Kept, leftover::calls, runs::summarize_folder};
use crate::{
    engine::{AgentRequest, Before, CallId},
    hermes::WorktreeProvider,
    join::{
        self, Choice, JoinAgent, JoinPlan, JoinRequest, NotJoined, Place, Purpose, SavedBecause,
        Selection, SetAside,
    },
    swarm::land::{Landed, Landing, Tell},
    worktree::{
        GitWorktrees, Start, Without, branch_tip, different, has_changes_of, has_file, independent,
        rev_list,
    },
};
use futures::future::BoxFuture;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use talaria_core::text::sanitize;
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

/// How many files or commits a start names for each agent. An agent's first message has them.
const NAMED: usize = 10;

/// What a start does not have of an agent.
const COMMITS: &str = "does not have commits of";
const FILES: &str = "does not have uncommitted files of";
const NOTHING: &str = "has nothing of";
/// Nobody can say.
const UNKNOWN: &str = "may lack work of";

pub(super) struct Starts(Arc<Inner>);

/// The work that a folder starts from, in one commit.
#[derive(Default)]
struct Together {
    commit: String,
    /// Why the work of an agent is not in it, by the name of the agent.
    aside: BTreeMap<String, String>,
    /// What to say of the documents that have the text of several.
    both_kept: Vec<String>,
}

struct Inner {
    worktrees: Arc<GitWorktrees>,
    kept: Option<Kept>,
    /// One join at a time.
    joining: Mutex<()>,
}

impl WorktreeProvider for Starts {
    fn prepare(&self, request: &AgentRequest) -> BoxFuture<'static, Result<(), String>> {
        let before = request.start_from.clone().unwrap_or_default();
        let kept = self.0.kept.as_ref();
        if before.is_empty() && kept.is_none_or(|kept| kept.before(&request.label).is_empty()) {
            return Box::pin(async { Ok(()) });
        }
        let (all, call) = (self.0.clone(), request.call_id.clone());
        let label = request.label.clone();
        Box::pin(async move {
            let stop = CancellationToken::new();
            let _dropped = stop.clone().drop_guard();
            let work = tokio::task::spawn_blocking(move || {
                let _one = all.joining.lock().unwrap_or_else(|e| e.into_inner());
                let start = || match stop.is_cancelled() {
                    true => Err("stopped".into()),
                    false => all.start(&call, &label, &before, &stop),
                };
                let (digest, occurrence) = (&call.digest, call.occurrence);
                let make = || {
                    all.worktrees.forget_a_lost_start(digest, occurrence)?;
                    let from = match all.worktrees.start_of(digest, occurrence) {
                        Some(_) => None,
                        None => Some(start().map_err(|why| {
                            format!("the work it starts from could not be put together: {why}")
                        })?),
                    };
                    all.worktrees.for_call_from(digest, occurrence, from)
                };
                // What made Git fail can have passed. It can also have removed the commit of the
                // join before the worktree held it.
                make().or_else(|_| make())
            });
            let made = work
                .await
                .map_err(|e| format!("its start broke off: {e}"))?;
            made.map(drop)
        })
    }

    fn worktree_for(&self, request: &AgentRequest) -> Result<PathBuf, String> {
        // `prepare` made that of a call with a start.
        self.0.worktrees.folder_for(request)
    }

    fn told_of_start(&self, request: &AgentRequest) -> Option<String> {
        self.0.start_of(&request.call_id)?.told()
    }

    fn remove_untouched(&self, call: &CallId) -> Result<(), String> {
        self.0.worktrees.remove_untouched(call)
    }

    fn has_branch(&self, call: &CallId) -> bool {
        self.0.worktrees.has_branch(call)
    }

    fn base(&self) -> Result<String, String> {
        WorktreeProvider::base(&*self.0.worktrees)
    }

    fn land(
        &self,
        landing: &Landing,
        stop: &CancellationToken,
        running: Tell<'_>,
    ) -> Result<Landed, String> {
        self.0.worktrees.land(landing, stop, running)
    }
}

impl Starts {
    /// `kept` are the assignments whose answers the run took from older ones.
    pub fn new(worktrees: Arc<GitWorktrees>, kept: Option<Kept>) -> Self {
        Self(Arc::new(Inner {
            worktrees,
            kept,
            joining: Mutex::default(),
        }))
    }
}

/// Gives every call the same folder. That is enough to find the call again in the journal, and
/// makes no worktree for it.
pub(super) struct AnyFolder(pub PathBuf);
impl WorktreeProvider for AnyFolder {
    fn worktree_for(&self, _: &AgentRequest) -> Result<PathBuf, String> {
        Ok(self.0.clone())
    }
}

/// What the run calls the worktree of `call`.
fn name(call: &CallId) -> String {
    format!("{}-{}", call.digest, call.occurrence)
}

impl Inner {
    fn start_of(&self, call: &CallId) -> Option<Start> {
        self.worktrees.start_of(&call.digest, call.occurrence)?
    }

    /// The commit the worktree of `call` starts from, and what is in it.
    fn start(
        &self,
        call: &CallId,
        label: &str,
        before: &[Before],
        stop: &CancellationToken,
    ) -> Result<(String, Start), String> {
        let mut stands_on: Vec<Before> = Vec::new();
        for one in before {
            let earlier = self.start_of(&one.call_id).unwrap_or_default().stands_on;
            for one in earlier.into_iter().chain([one.clone()]) {
                if stands_on.iter().all(|other| other.call_id != one.call_id) {
                    stands_on.push(one);
                }
            }
        }
        let place = |call: &str| stands_on.iter().position(|one| name(&one.call_id) == call);
        let run = self.worktrees.run_dir();
        let wanted = |call: &str| place(call).is_some();
        let mut plan = join::plan_of_calls(run, &summarize_folder(run), wanted)?;
        plan.agents.sort_by_key(|agent| place(&agent.call));
        let repo = Path::new(&plan.source_checkout);

        let began = plan.agents.iter().map(|one| one.starting_commit.as_str());
        let began: Vec<&str> = began.collect();
        let original = match independent(repo, &began)?.as_slice() {
            [] => self.worktrees.base(repo)?,
            [newest] => newest.clone(),
            // They have no order. The one of the agent that was named first counts.
            _ => began[0].to_owned(),
        };
        let sources = plan.agents.iter().flat_map(|agent| &agent.sources);
        let tips = sources.filter(|source| source.purpose == Purpose::Join);
        let tips: Vec<&str> = tips
            .map(|one| one.tip.as_str())
            .chain([&*original])
            .collect();
        let together = match independent(repo, &tips)?.as_slice() {
            // The work of one of them is built on all the rest.
            [one] => Together {
                commit: one.clone(),
                ..Together::default()
            },
            _ => self.put_together(call, &plan, &original, stop)?,
        };
        let Together {
            commit,
            aside,
            both_kept,
        } = together;

        let mut start = Start {
            both_kept,
            ..Start::default()
        };
        let there = rev_list(repo, &[&commit], &[&original])?;
        let there: BTreeSet<&str> = there.iter().map(|commit| commit.id.as_str()).collect();
        let names = join::agent_names(&plan);
        for one in &stands_on {
            let call = name(&one.call_id);
            let mut agents = plan.agents.iter().zip(&names);
            let Some((agent, name)) = agents.find(|(agent, _)| agent.call == call) else {
                let gone = self.without_record(repo, one, &commit)?;
                start.without.extend(gone);
                continue;
            };
            let own = made_by(agent, &plan);
            let began_with = |s: &join::Source| !s.in_starting_commits.is_empty();
            if own.iter().any(|id| there.contains(id)) || agent.sources.iter().any(began_with) {
                start.from.push(name.clone());
            }
            let missing = missing(repo, agent, &own, (&commit, &there), aside.get(name))?;
            let missing = missing.into_iter();
            let missing = missing.map(|(lacks, why, on)| without(name, lacks, &why, on));
            start.without.extend(missing);
        }
        if let Some(kept) = &self.kept {
            let work = kept.outside(kept.before(label), repo, &commit);
            start.without.extend(work.iter().map(|one| {
                let lacks = if one.commits.is_empty() {
                    UNKNOWN
                } else {
                    COMMITS
                };
                without(&one.assignment, lacks, &one.why, one.branches.clone())
            }));
        }
        let earlier = plan.agents.iter().filter_map(|agent| agent.start.as_ref());
        let earlier = earlier.flat_map(|start| start.merges.iter().cloned());
        let earlier = earlier.filter(|id| there.contains(id.as_str()));
        let now = rev_list(repo, &[&commit], &tips)?.into_iter();
        let merges: BTreeSet<String> = earlier.chain(now.map(|commit| commit.id)).collect();
        start.merges = merges.into_iter().collect();
        (start.original, start.stands_on) = (original, stands_on);
        Ok((commit, start))
    }

    /// Join the work in `plan` for `call`.
    fn put_together(
        &self,
        call: &CallId,
        plan: &JoinPlan,
        original: &str,
        stop: &CancellationToken,
    ) -> Result<Together, String> {
        let choice = Choice {
            base: Some(original.to_owned()),
            ..Choice::default()
        };
        let told = |error| match error {
            NotJoined::Refused(why) | NotJoined::Failed(why) => why,
            NotJoined::Stopped => "stopped".into(),
        };
        let selection = Selection::of(plan, &choice).map_err(told)?;
        let request = JoinRequest {
            repo: plan.source_checkout.clone().into(),
            start: selection.start.clone(),
            pieces: selection.pieces.clone(),
            check: None,
            branch: String::new(),
            find_failing: false,
            merges: selection.merges.clone(),
        };
        let run = self.worktrees.run_dir();
        let joined = join::start_slot(run, &name(call), &request).and_then(|slot| {
            // Git can still be at work for a runner that was killed.
            while join::busy(&slot.records).is_some() && !stop.is_cancelled() {
                std::thread::sleep(Duration::from_millis(100));
            }
            let work = join::join_pieces(slot.request, slot.records, stop.clone(), |_| {});
            Handle::current().block_on(work)
        });
        let names = selection.pieces.iter().map(|piece| piece.name.clone());
        match joined {
            // A join that is cut off can also say that it failed. The next run goes on with it, and
            // must not find a start that was made without it.
            _ if stop.is_cancelled() => Err("stopped".into()),
            Ok(joined) => {
                let both_kept = join::both_kept(&selection.pieces, &joined);
                let aside = names
                    .zip(joined.pieces)
                    .filter_map(|(name, place)| match place {
                        Place::SetAside(why) => Some((name.clone(), why_aside(&name, why))),
                        Place::Landed => None,
                    });
                Ok(Together {
                    commit: joined.commit,
                    aside: aside.collect(),
                    both_kept,
                })
            }
            // The agent gets to work all the same, from the first work that is one commit.
            Err(NotJoined::Refused(why)) => {
                let first = selection.pieces.iter().find(|piece| piece.tips.len() == 1);
                let commit = first.map_or(original, |piece| &piece.tips[0]).to_owned();
                let why = format!("it could not be joined: {why}");
                let aside = names.map(|name| (name, why.clone())).collect();
                Ok(Together {
                    commit,
                    aside,
                    both_kept: Vec::new(),
                })
            }
            Err(error) => Err(told(error)),
        }
    }

    /// What to say of the work of `one` when its worktree has no record.
    fn without_record(
        &self,
        repo: &Path,
        one: &Before,
        commit: &str,
    ) -> Result<Option<Without>, String> {
        let branch = self.worktrees.branch(&name(&one.call_id));
        let records = read_records(self.worktrees.run_dir()).map_err(|e| e.to_string())?;
        let had_a_folder = calls(&records)
            .iter()
            .any(|call| *call.call_id == one.call_id);
        let (lacks, why, on) = match branch_tip(repo, &branch)? {
            Some(tip) if rev_list(repo, &[&tip], &[commit])?.is_empty() => return Ok(None),
            Some(tip) if has_changes_of(repo, commit, &tip, false) => return Ok(None),
            Some(_) => (
                COMMITS,
                "the record of its worktree is gone".into(),
                vec![branch],
            ),
            None if had_a_folder => {
                let why = "its worktree and its branch are gone";
                (UNKNOWN, why.into(), Vec::new())
            }
            None => {
                let how = one.incomplete.as_deref().unwrap_or("ended");
                (NOTHING, format!("{how} before it had a folder"), Vec::new())
            }
        };
        Ok(Some(without(&one.label, lacks, &why, on)))
    }
}

/// The commits `agent` made. One that completed can have brought along those of one that did not.
fn made_by<'p>(agent: &JoinAgent, plan: &'p JoinPlan) -> Vec<&'p str> {
    let made = |holder: &'p JoinAgent| {
        let commits = holder.sources.iter().flat_map(|source| &source.commits);
        commits.map(|commit| commit.id.as_str()).filter(|id| {
            let mut others = holder.from_incomplete_agents.iter();
            let maker = others.find(|other| other.commit == *id);
            maker.map_or(&holder.call, |other| &other.call) == &agent.call
        })
    };
    plan.agents.iter().flat_map(made).collect()
}

/// What a start lacks of an agent, why, and the branches it is on.
type Lack = (&'static str, String, Vec<String>);

/// What of the work of `agent` is not in `commit`. `there` are the commits that came into it, `own`
/// those the agent made, and `aside` says why its work was not joined.
fn missing(
    repo: &Path,
    agent: &JoinAgent,
    own: &[&str],
    (commit, there): (&str, &BTreeSet<&str>),
    aside: Option<&String>,
) -> Result<Vec<Lack>, String> {
    let mut left: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    // What a commit is built on came with it.
    let not_whole = agent.sources.iter();
    for source in not_whole.filter(|source| !there.contains(source.tip.as_str())) {
        let not_there = rev_list(repo, &[&source.tip], &[commit])?;
        if not_there.iter().any(|one| own.contains(&one.id.as_str())) && !source.is_in(repo, commit)
        {
            let why = match source.saved_because {
                Some(because) => join::saved_note(agent, because),
                None => aside.map_or("Talaria does not know why", String::as_str),
            };
            left.entry(why).or_default().extend(source.branch.clone());
        }
    }
    let left = left
        .into_iter()
        .map(|(why, on)| (COMMITS, why.to_owned(), on));
    let folder = &agent.folder;
    let mut saved = agent.sources.iter().map(|source| source.saved_because);
    let saved = saved.any(|because| because == Some(SavedBecause::UncommittedWork));
    let open = folder.changed.iter().chain(&folder.untracked);
    let open = open.map(String::as_str).filter(|_| !saved);
    let open = open.filter(|name| !has_file(commit, Path::new(&folder.path), name));
    let open: Vec<&str> = open.collect();
    let open = (!open.is_empty()).then(|| (FILES, format!("{}, in {}", first(&open), folder.path)));
    // It is an older version when what the agent ended with changes all of the same files.
    let ended = agent
        .span
        .as_ref()
        .filter(|_| !agent.on_no_branch.is_empty());
    let ended = ended.and_then(|(from, to)| different(repo, from, to).ok());
    let ended = ended.unwrap_or_default();
    let older = |id: &str| {
        let changed = different(repo, &format!("{id}^"), id);
        changed.is_ok_and(|changed| changed.is_subset(&ended))
    };
    let gone = agent.on_no_branch.iter().filter(|one| !older(&one.id));
    let gone = gone.filter(|one| !has_changes_of(repo, commit, &one.id, true));
    let gone: Vec<&str> = gone
        .map(|one| one.id.get(..12).unwrap_or(&one.id))
        .collect();
    let gone = (!gone.is_empty()).then(|| {
        let what = match gone.len() {
            1 => "1 commit on no branch, as an amend or a reset leaves it".to_owned(),
            many => format!("{many} commits on no branch, as an amend or a reset leaves them"),
        };
        (COMMITS, format!("{what}: {}", first(&gone)))
    });
    let unread = agent.problem.iter().map(|why| (UNKNOWN, why.clone()));
    let more = open.into_iter().chain(gone).chain(unread);
    let more = more.map(|(lacks, why)| (lacks, why, Vec::new()));
    Ok(left.chain(more).collect())
}

/// The reason can have names of files in it, as agents wrote them.
fn without(agent: &str, lacks: &str, why: &str, branches: Vec<String>) -> Without {
    Without {
        agent: agent.to_owned(),
        lacks: lacks.to_owned(),
        why: sanitize(why).into_owned(),
        branches,
    }
}

fn first(all: &[&str]) -> String {
    let more = all.len().saturating_sub(NAMED);
    let named = all[..all.len() - more].join(", ");
    match more {
        0 => named,
        _ => format!("{named} and {more} more"),
    }
}

/// Why a piece is not in the start, with only so many files.
fn why_aside(name: &str, mut why: SetAside) -> String {
    let mut more = 0;
    if let SetAside::Conflict(files) = &mut why {
        more = files.len().saturating_sub(NAMED);
        files.truncate(NAMED);
    }
    let why = join::why_aside(name, &why);
    match more {
        0 => why,
        _ => format!("{why} and {more} more"),
    }
}
