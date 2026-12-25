//! The worktrees of a run's agents, with the start of those that go on from the work of others.
//!
//! Such a worktree starts from one commit that holds what the others committed: from the last of
//! them when it is built on the rest, else from a join of them in the run's `starts` folder. The
//! worktree's record keeps what is in it and what is not, and is written before Git makes the
//! folder. A call that has a record is never joined for again, so a resume gives the same folder.

use crate::{
    engine::{AgentRequest, Before},
    hermes::WorktreeProvider,
    join::{
        self, JoinRequest, Joined, NotJoined, Piece, Place, Purpose, SetAside, Source,
        by_what_they_hold, why_aside,
    },
    worktree::{AgentTree, GitWorktrees, Start, Without, commit_named, independent, rev_list},
};
use futures::future::BoxFuture;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use talaria_core::text::sanitize;
use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

/// How many files a start names for each agent. An agent's first message has them.
const FILES: usize = 10;

pub(super) struct Starts {
    worktrees: Arc<GitWorktrees>,
    /// One join at a time.
    joining: Arc<Mutex<()>>,
}

impl WorktreeProvider for Starts {
    fn prepare(&self, request: &AgentRequest) -> BoxFuture<'static, Result<(), String>> {
        let Some(before) = request.start_from.clone() else {
            return Box::pin(async { Ok(()) });
        };
        let (worktrees, joining) = (self.worktrees.clone(), self.joining.clone());
        let (digest, occurrence) = (request.call_id.digest.clone(), request.call_id.occurrence);
        Box::pin(async move {
            let stop = CancellationToken::new();
            let _dropped = stop.clone().drop_guard();
            let work = tokio::task::spawn_blocking(move || {
                let _one = joining.lock().unwrap_or_else(|e| e.into_inner());
                let from = match worktrees.start_of(&digest, occurrence) {
                    Some(_) => None,
                    None if stop.is_cancelled() => return Err("stopped".into()),
                    None => {
                        let call = format!("{digest}-{occurrence}");
                        Some(start(&worktrees, &call, &before, &stop)?)
                    }
                };
                worktrees.for_call_from(&digest, occurrence, from)
            });
            let made = work
                .await
                .map_err(|e| format!("its start broke off: {e}"))?;
            made.map(drop)
        })
    }

    fn worktree_for(&self, request: &AgentRequest) -> Result<PathBuf, String> {
        // `prepare` made that of a call with a start.
        let call = &request.call_id;
        self.worktrees.for_call(&call.digest, call.occurrence)
    }

    fn told_of_start(&self, request: &AgentRequest) -> Option<String> {
        let call = &request.call_id;
        self.worktrees
            .start_of(&call.digest, call.occurrence)??
            .told()
    }
}

impl Starts {
    pub fn new(worktrees: GitWorktrees) -> Self {
        Self {
            worktrees: Arc::new(worktrees),
            joining: Arc::default(),
        }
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

/// What one of the agents left.
struct Left<'a> {
    label: &'a str,
    tree: Option<&'a AgentTree>,
    /// What there is to start from: its commits, and else what it started from itself.
    piece: Piece,
    /// Whether it has commits of its own to start from, and the branches they are on.
    own: bool,
    branches: Vec<String>,
    /// What of its work stays out in any case.
    not_done: Option<Without>,
}

impl<'a> Left<'a> {
    fn of(
        repo: &Path,
        before: &'a Before,
        tree: Option<&'a AgentTree>,
        (sources, unread): (Vec<Source>, Vec<String>),
    ) -> Result<Self, String> {
        let label = &before.label;
        let (join, saved): (Vec<Source>, Vec<Source>) = sources
            .into_iter()
            .partition(|one| one.purpose == Purpose::Join);
        let branches = |sources: &[Source]| {
            let mut names: Vec<String> = sources.iter().filter_map(|s| s.branch.clone()).collect();
            names.dedup();
            names
        };
        let mut why: Vec<String> = Vec::new();
        let mut tips: Vec<&str> = join.iter().map(|one| one.tip.as_str()).collect();
        if let Some(tree) = tree {
            let open = tree.folder.changed.iter().chain(&tree.folder.untracked);
            let open: Vec<&str> = open.map(String::as_str).collect();
            if !saved.is_empty() {
                let how = before.incomplete.clone();
                why.push(how.unwrap_or_else(|| "saved uncommitted work".into()));
            } else if !open.is_empty() {
                why.push(format!(
                    "not committed: {}, in {}",
                    first(&open),
                    tree.folder.path
                ));
            }
            let unread = tree.problems.iter().chain(&unread).next();
            why.extend(unread.map(|problem| format!("there may be more: {problem}")));
            tips.extend(tree.start.iter().map(|_| tree.base.as_str()));
        } else {
            why.push("its worktree is gone".into());
        }
        let not_done = (!why.is_empty()).then(|| without(label, &why.join("; "), branches(&saved)));
        let tips = independent(repo, &tips)?;
        Ok(Self {
            label,
            tree,
            piece: Piece {
                name: label.clone(),
                tips,
            },
            own: !join.is_empty(),
            branches: branches(&join),
            not_done,
        })
    }
}

/// The reason can have names of files in it, as agents wrote them.
fn without(agent: &str, why: &str, branches: Vec<String>) -> Without {
    Without {
        agent: agent.to_owned(),
        why: sanitize(why).into_owned(),
        branches,
    }
}

fn first(files: &[&str]) -> String {
    let more = files.len().saturating_sub(FILES);
    let named = files[..files.len() - more].join(", ");
    match more {
        0 => named,
        _ => format!("{named} and {more} more"),
    }
}

/// `all` with only the first of each.
fn once<T: PartialEq>(all: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut found = Vec::new();
    for one in all {
        if !found.contains(&one) {
            found.push(one);
        }
    }
    found
}

/// The commit the worktree of `call` starts from, and what is in it.
fn start(
    worktrees: &GitWorktrees,
    call: &str,
    before: &[Before],
    stop: &CancellationToken,
) -> Result<(String, Start), String> {
    let name = |one: &Before| format!("{}-{}", one.call_id.digest, one.call_id.occurrence);
    let survey = worktrees.survey_of(|call| before.iter().any(|one| name(one) == call))?;
    let repo = survey.repo.as_path();
    let tree = |one: &Before| survey.trees.iter().find(|tree| tree.call == name(one));
    let there = before
        .iter()
        .filter_map(|one| Some((tree(one)?, one.incomplete.is_none())));
    let mut work = join::work_of(&survey, &Vec::from_iter(there)).into_iter();
    let mut left = Vec::new();
    for one in before {
        let tree = tree(one);
        let work = tree.and_then(|_| work.next()).unwrap_or_default();
        left.push(Left::of(repo, one, tree, work)?);
    }

    let began = left
        .iter()
        .filter_map(|one| Some(one.tree?.starting_commit.as_str()));
    let began: Vec<&str> = began.collect();
    let original = match independent(repo, &began)?.as_slice() {
        [] => commit_named(repo, "HEAD")?,
        [newest] => newest.clone(),
        // They have no order. The one of the agent that was named first counts.
        _ => began[0].to_owned(),
    };
    let pieces: Vec<&Left<'_>> = left
        .iter()
        .filter(|one| !one.piece.tips.is_empty())
        .collect();
    let tips = pieces.iter().flat_map(|one| &one.piece.tips);
    let tips: Vec<&str> = tips.chain([&original]).map(String::as_str).collect();
    let (commit, aside) = match independent(repo, &tips)?.as_slice() {
        // The work of one of them is built on all the rest.
        [one] => (one.clone(), vec![None; pieces.len()]),
        _ => put_together(worktrees, call, repo, &original, &pieces, stop)?,
    };

    // What an agent stood on is in its work, and what was missing there is missing here.
    let (mut from, mut not_in_it) = (Vec::new(), Vec::new());
    let stood_on: Vec<&Start> = left
        .iter()
        .filter_map(|one| one.tree?.start.as_ref())
        .collect();
    let merged = rev_list(repo, &[&commit], &tips)?
        .into_iter()
        .map(|commit| commit.id);
    let merges = stood_on
        .iter()
        .flat_map(|start| start.merges.iter().cloned());
    let merges = once(merged.chain(merges));
    for (one, aside) in pieces.iter().zip(aside) {
        if let Some(why) = aside {
            not_in_it.push(without(one.label, &why, one.branches.clone()));
            continue;
        }
        let start = one.tree.and_then(|tree| tree.start.as_ref());
        from.extend(
            start
                .into_iter()
                .flat_map(|start| start.from.iter().cloned()),
        );
        from.extend(one.own.then(|| one.label.to_owned()));
    }
    let from = once(from);
    not_in_it.extend(left.iter().filter_map(|one| one.not_done.clone()));
    let told =
        |name: &str| from.iter().any(|one| one == name) || left.iter().any(|one| one.label == name);
    let earlier = stood_on.iter().flat_map(|start| &start.without);
    let earlier: Vec<Without> = earlier.filter(|one| !told(&one.agent)).cloned().collect();
    let without = once(earlier.into_iter().chain(not_in_it));
    Ok((
        commit,
        Start {
            original,
            from,
            merges,
            without,
        },
    ))
}

/// Join the pieces for `call`. For each it gives why it is not in the commit, if it is not.
fn put_together(
    worktrees: &GitWorktrees,
    call: &str,
    repo: &Path,
    original: &str,
    left: &[&Left<'_>],
    stop: &CancellationToken,
) -> Result<(String, Vec<Option<String>>), String> {
    let mut pieces: Vec<(Piece, usize)> =
        left.iter().map(|one| one.piece.clone()).zip(0..).collect();
    by_what_they_hold(repo, original, &mut pieces)?;
    let (pieces, places): (Vec<Piece>, Vec<usize>) = pieces.into_iter().unzip();
    let request = JoinRequest {
        repo: repo.to_owned(),
        start: original.to_owned(),
        pieces,
        check: None,
        branch: worktrees.branch(call),
    };
    let records = worktrees.run_dir().join("starts").join(call);
    // Git can still be at work for a runner that was killed.
    while join::busy(&records).is_some() && !stop.is_cancelled() {
        std::thread::sleep(Duration::from_millis(100));
    }
    let work = join::join_pieces(request, records, stop.clone(), |_| {});
    let mut out = vec![None; left.len()];
    match Handle::current().block_on(work) {
        // A join that is cut off can also say that it failed. The next run goes on with it, and
        // must not find a start that was made without it.
        _ if stop.is_cancelled() => Err("stopped".into()),
        Ok(Joined { commit, pieces, .. }) => {
            for (place, at) in pieces.into_iter().zip(places) {
                if let Place::SetAside(why) = place {
                    out[at] = Some(aside(left[at].label, why));
                }
            }
            Ok((commit, out))
        }
        Err(NotJoined::Stopped) => Err("stopped".into()),
        // The agent gets to work all the same, from the first work that is one commit.
        Err(NotJoined::Refused(why) | NotJoined::Failed(why)) => {
            let first = left.iter().position(|one| one.piece.tips.len() == 1);
            out.fill(Some(
                sanitize(&format!("it could not be joined: {why}")).into_owned(),
            ));
            let Some(first) = first else {
                return Ok((original.to_owned(), out));
            };
            out[first] = None;
            Ok((left[first].piece.tips[0].clone(), out))
        }
    }
}

/// Why a piece is not in the start, with only so many files.
fn aside(name: &str, mut why: SetAside) -> String {
    let mut more = 0;
    if let SetAside::Conflict(files) = &mut why {
        more = files.len().saturating_sub(FILES);
        files.truncate(FILES);
    }
    let why = why_aside(name, &why);
    match more {
        0 => why,
        _ => format!("{why} and {more} more"),
    }
}
