//! What an approved Hyper run does when its agents are done: join the work of its assignments into
//! one branch, and run the plan's check on it. It joins as `talaria workflow join` does, with the
//! same record folders and branch names, and it says where the work is that is not in the branch.

use super::{
    files::{self, OutcomeFile},
    leftover::{CallEnding, calls},
    runs::summarize_folder,
};
use crate::{
    engine::{EngineEvent, WorkJoin},
    hivecode_plan::{HivecodePlan, PlanNode, shown_command},
    join::{
        self, Choice, JoinError, JoinPlan, JoinRequest, Joined, NotJoined, Place, Progress,
        Purpose, Selection, Source, Whereabouts,
    },
    journal::{Manifest, Record, RecordLine, RunId},
    worktree::{GitWorktrees, rev_list},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::mpsc::{Sender, channel},
    time::Duration,
};
use talaria_core::text::sanitize;
use tokio::{runtime::Handle, sync::mpsc::UnboundedSender};
use tokio_util::sync::CancellationToken;

/// The inputs of a run that name the run each kept assignment's work was made in.
pub(super) const KEPT_FROM: &str = "hivecode_reused_from";

/// Work of an assignment that is not in the joined branch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotInIt {
    pub assignment: String,
    pub why: String,
    /// The commits that have it, with everything they are built on, and the branches they are on.
    pub commits: Vec<String>,
    pub branches: Vec<String>,
    /// The older run that made it, when this run only kept the assignment's answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
}

/// The check of a plan, and what it said of the joined work.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkCheck {
    pub command: String,
    /// `None` when it did not run, because nothing was joined.
    pub passed: Option<bool>,
    /// `None` also when a signal ended it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    /// Whether it was ended because it wanted to ask something on the terminal.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asked: bool,
    /// Whether it says nothing about the work, because it could not run a command, was ended from
    /// outside, or wanted to ask something.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_answer: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
}

/// How to look for the work that makes the check fail. The end of a run does not do it, because
/// nobody is there to agree to more checks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindFailing {
    /// It goes on from this join.
    pub command: String,
    /// How many more checks that is, and how long the one took that failed.
    pub takes: String,
}

/// What became of the work of a run's assignments.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinedWork {
    /// The assignments whose work was joined.
    pub assignments: Vec<String>,
    /// The commit with the joined work. It is there without a branch when the check failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<WorkCheck>,
    /// Where the joined files are, when they were kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Finished work that could not be joined.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub set_aside: Vec<NotInIt>,
    /// Other work that is not in it: saved commits, and what older runs made.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<NotInIt>,
    /// Why there is no result at all, and the command that joins the work later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_later: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub find_failing: Option<FindFailing>,
    /// Whether work of the run may be missing, because something could not be read or because no
    /// log says whose it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incomplete: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl NotInIt {
    fn new<'a>(name: &str, why: String, sources: impl IntoIterator<Item = &'a Source>) -> Self {
        let (mut commits, mut branches) = (Vec::new(), Vec::new());
        for source in sources {
            if !commits.contains(&source.tip) {
                commits.push(source.tip.clone());
            }
            branches.extend(source.branch.clone());
        }
        branches.dedup();
        Self {
            assignment: name.to_owned(),
            why,
            commits,
            branches,
            run_id: None,
        }
    }
}

fn assignments(count: usize) -> String {
    format!("{count} assignment{}", if count == 1 { "" } else { "s" })
}

impl JoinedWork {
    /// What the outcome of the run in `run_dir` says of it.
    pub fn of_run(run_dir: &Path) -> Option<Self> {
        let outcome = files::read_json::<OutcomeFile>(&run_dir.join("outcome.json"));
        outcome.ok()?.joined_work
    }

    /// Why a run whose agents all did their work has not completed cleanly, or `None` when it has.
    pub fn failure(&self) -> Option<String> {
        let mut why = Vec::new();
        if self.problem.is_some() {
            why.push("the work was not joined".to_owned());
        }
        match self
            .check
            .as_ref()
            .map(|check| (check.passed, check.no_answer))
        {
            Some((Some(false), false)) => why.push("the check failed on the joined work".into()),
            Some((Some(false), true)) => {
                why.push("the check came to no answer on the joined work".into());
            }
            Some((None, _))
                if self.problem.is_none() && (self.incomplete || self.own_work_is_missing()) =>
            {
                why.push("the check did not run".into());
            }
            _ => {}
        }
        if !self.set_aside.is_empty() {
            let count = assignments(self.set_aside.len());
            why.push(format!("the work of {count} could not be joined"));
        }
        if self.incomplete {
            why.push("work may be missing from the joined branch".into());
        }
        (!why.is_empty()).then(|| why.join("; "))
    }

    fn own_work_is_missing(&self) -> bool {
        let mut all = self.set_aside.iter().chain(&self.left_out);
        all.any(|one| one.run_id.is_none())
    }

    /// The same facts as lines of text, safe to show.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let done = self.assignments.len();
        let of = done + self.set_aside.len();
        let count = if done == of {
            assignments(done)
        } else {
            format!("{done} of {}", assignments(of))
        };
        let command = |check: &WorkCheck| shown_command(&check.command);
        let ran = self.check.as_ref().filter(|check| check.passed.is_some());
        if let Some(why) = &self.problem {
            lines.push(format!("The work was not joined: {why}"));
        } else if let Some(branch) = &self.branch {
            let tested = ran.map_or_else(
                || "Nothing tested it: the plan has no check.".to_owned(),
                |check| format!("The check passed: {}", command(check)),
            );
            lines.push(format!("Joined the work of {count}. {tested}"));
            let at = self.commit.as_deref().unwrap_or_default();
            lines.push(format!(
                "Branch {branch} is at {}. Not pushed, not merged. To take it: git merge {branch}",
                at.get(..12).unwrap_or(at)
            ));
        } else if let Some(check) = ran {
            lines.push(format!(
                "Joined the work of {count}. The check {}, so no branch was made: {}",
                join::check_failed(check.exit, check.asked, !check.no_answer),
                command(check)
            ));
            lines.extend(check.log.iter().map(|log| format!("Log: {log}")));
            let folder = self.folder.iter();
            lines.extend(folder.map(|folder| format!("Joined files: {folder}")));
            lines.push("The assignments' own branches are unchanged.".into());
        } else if of > 0 {
            lines.push("No assignment's work could be joined, so no branch was made.".into());
        } else {
            let what = match self.check {
                Some(_) => "The check did not run",
                None => "Nothing was joined",
            };
            lines.push(format!("{what}: Talaria found no commits to join."));
        }
        if self.check.is_some() && ran.is_none() && (self.problem.is_some() || of > 0) {
            lines.push("The check did not run.".into());
        }
        lines.extend(self.set_aside.iter().chain(&self.left_out).map(|one| {
            let at = match (one.branches.as_slice(), one.commits.as_slice()) {
                ([], []) => String::new(),
                ([], commits) => {
                    let short = commits.iter().map(|id| id.get(..12).unwrap_or(id));
                    format!(", at {}", short.collect::<Vec<_>>().join(", "))
                }
                ([one], _) => format!(", on branch {one}"),
                (many, _) => format!(", on branches {}", many.join(", ")),
            };
            let lead = match one.commits.as_slice() {
                [] => "May not be in it",
                _ => "Not in it",
            };
            format!("{lead}: {}: {}{at}", one.assignment, one.why)
        }));
        lines.extend(self.notes.iter().cloned());
        // Cleaned for the terminal it would be another command.
        let as_it_is = |text: &str| sanitize(text) == text;
        let shown = |command: &String| match &self.check {
            _ if as_it_is(command) => command.clone(),
            check => format!(
                "{} has characters that cannot be shown here. The command is in the run's outcome.json.",
                match check {
                    Some(check) if !as_it_is(&check.command) => "the check",
                    _ => "the runs folder",
                }
            ),
        };
        let later = self.join_later.iter();
        lines.extend(later.map(|command| format!("To join it later: {}", shown(command))));
        if let Some(FindFailing { command, takes }) = &self.find_failing {
            lines.push(format!(
                "To find the work that makes the check fail and join the rest: {}",
                shown(command)
            ));
            lines.push(format!("That goes on from this join. It takes {takes}."));
        }
        lines
            .iter()
            .map(|line| sanitize(line).into_owned())
            .collect()
    }
}

/// What the end of a run tells while it is at work: a line for the journal, and one to print.
pub(super) struct Said {
    pub event: EngineEvent,
    pub text: String,
    /// Closed when the journal has the event.
    pub written: Option<Sender<()>>,
}

/// The operator asked the run to stop. A resume goes on with the same join.
#[derive(Debug)]
pub(super) struct Stopped;

/// Join the work of the run in `run_dir`, whose agents are done. `check` is the approved command.
/// `None` when there is nothing to join and nothing to say about it. Of a check there always is.
///
/// It ends with a stop only after the check and everything the check started has ended. That also
/// happens when the future is dropped.
pub(super) async fn join_work(
    run_dir: PathBuf,
    check: Option<String>,
    stop: CancellationToken,
    say: UnboundedSender<Said>,
) -> Result<Option<JoinedWork>, Stopped> {
    let stop = stop.child_token();
    let _dropped = stop.clone().drop_guard();
    let command = check.clone();
    let work = tokio::task::spawn_blocking(move || {
        let end = End {
            run_dir: &run_dir,
            check: check.as_deref(),
            stop: &stop,
            say: &say,
        };
        end.work()
    });
    work.await.unwrap_or_else(|error| {
        Ok(Some(JoinedWork {
            problem: Some(format!("the join broke off: {error}")),
            check: command.map(not_run),
            ..JoinedWork::default()
        }))
    })
}

fn not_run(command: String) -> WorkCheck {
    WorkCheck {
        command,
        ..WorkCheck::default()
    }
}

struct End<'a> {
    run_dir: &'a Path,
    check: Option<&'a str>,
    stop: &'a CancellationToken,
    say: &'a UnboundedSender<Said>,
}

impl End<'_> {
    fn work(&self) -> Result<Option<JoinedWork>, Stopped> {
        let mut result = JoinedWork {
            check: self.check.map(|check| not_run(check.to_owned())),
            ..JoinedWork::default()
        };
        let plan = match self.plan() {
            Ok(plan) => plan,
            Err(why) => return Ok(Some(self.not_joined(result, why, None))),
        };
        let Some(plan) = plan else {
            result.left_out = self.kept_elsewhere(None);
            let silent = result.left_out.is_empty() && self.check.is_none();
            return Ok((!silent).then_some(result));
        };
        let joins = |source: &&Source| source.purpose == Purpose::Join;
        let with_work = plan
            .agents
            .iter()
            .filter(|a| a.sources.iter().any(|s| joins(&s)));
        let with_work = with_work.count();
        let no_branch = plan.commits.on_no_branch;
        let all = plan.agents.iter().enumerate();
        let saved = all.flat_map(|(at, agent)| agent.sources.iter().map(move |s| (at, s)));
        let saved = saved.filter(|(_, source)| source.purpose == Purpose::Saved);
        result.left_out = left_out(&plan, saved);
        // One branch that nothing tests is the assignment's own.
        if with_work == 0 || (with_work == 1 && self.check.is_none()) {
            let kept = self.kept_elsewhere(None);
            let none_left = result.left_out.is_empty() && kept.is_empty() && no_branch == 0;
            let all_known = plan.not_in_it.is_empty() && plan.complete;
            if none_left && all_known && self.check.is_none() {
                return Ok(None);
            }
            if with_work == 0 {
                result.left_out.extend(kept);
                result.incomplete = no_branch > 0;
                self.note(&plan, &mut result);
                return Ok(Some(result));
            }
        }
        let base = join::newest_start(&plan);
        let choice = Choice {
            base: base.clone(),
            ..Choice::default()
        };
        let joined = Selection::of(&plan, &choice).and_then(|selection| {
            let joined = self.join(&plan, &selection)?;
            Ok((selection, joined))
        });
        match joined {
            Ok((selection, joined)) => {
                self.report(&plan, &selection, joined, &mut result);
                result
                    .left_out
                    .extend(self.kept_elsewhere(result.commit.as_deref()));
                self.note(&plan, &mut result);
                Ok(Some(result))
            }
            Err(NotJoined::Stopped) => Err(Stopped),
            Err(NotJoined::Refused(why) | NotJoined::Failed(why)) => {
                result.left_out.extend(self.kept_elsewhere(None));
                self.note(&plan, &mut result);
                Ok(Some(self.not_joined(result, why, base.as_deref())))
            }
        }
    }

    /// The plan of the run's work, or `None` when no agent had a worktree of its own.
    fn plan(&self) -> Result<Option<JoinPlan>, String> {
        let records = self.records()?;
        let worked = |ending| matches!(ending, CallEnding::Completed | CallEnding::CutShort);
        let mut isolated = calls(&records).into_iter().filter(|call| call.isolated);
        if !isolated.any(|call| worked(call.ending)) && !self.run_dir.join("worktrees").is_dir() {
            return Ok(None);
        }
        match join::plan_from(self.run_dir, &summarize_folder(self.run_dir)) {
            Ok(plan) => Ok(Some(plan)),
            Err(JoinError::Unreadable(why)) => Err(why),
            Err(error) => Err(format!("{error:?}")),
        }
    }

    /// Join what `selection` has. It is the same join as before when the run was cut short in it.
    fn join(&self, plan: &JoinPlan, selection: &Selection<'_>) -> Result<Joined, NotJoined> {
        let request = JoinRequest {
            repo: plan.source_checkout.clone().into(),
            start: selection.start.clone(),
            pieces: selection.pieces.clone(),
            check: self.check.map(str::to_owned),
            branch: String::new(),
            // Nobody is there to agree to more checks. The report names the command for that.
            find_failing: false,
            merges: selection.merges.clone(),
        };
        // Before this end has begun to join, no join in the folder is its own.
        let slot = if self.has_begun().map_err(NotJoined::Failed)? {
            join::slot(self.run_dir, &request)?
        } else {
            join::new_slot(self.run_dir, &request)?
        };
        if slot.progress != Progress::Finished {
            let step = WorkJoin::Joining {
                assignments: request.pieces.len(),
            };
            let (written, on_disk) = channel();
            let _ = self.say.send(Said {
                text: step.describe(),
                event: EngineEvent::WorkJoin { step },
                written: Some(written),
            });
            // A run killed now has to know the join for its own when it goes on.
            let _ = on_disk.recv();
        }
        // A Git command of a runner that was killed can still be at work.
        let mut waiting = false;
        while let Some(why) = join::busy(&slot.records) {
            if self.stop.is_cancelled() {
                return Err(NotJoined::Stopped);
            }
            if !waiting {
                waiting = true;
                let message = format!("the join waits: {}", sanitize(&why));
                let workflow_path = Vec::new();
                let _ = self.say.send(Said {
                    text: message.clone(),
                    event: EngineEvent::Log {
                        message,
                        workflow_path,
                    },
                    written: None,
                });
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let say = self.say.clone();
        let checking = move |check: join::Checking<'_>| {
            let step = WorkJoin::Checking;
            let log = check.log.display().to_string();
            let note = check.note.map(|note| format!("; {}", sanitize(note)));
            let text = format!(
                "{}{}{}; what it prints is in {}",
                step.describe(),
                if check.again {
                    " again, without the text of several agents at the same place of a program"
                } else {
                    ""
                },
                note.unwrap_or_default(),
                sanitize(&log)
            );
            let event = EngineEvent::WorkJoin { step };
            let _ = say.send(Said {
                event,
                text,
                written: None,
            });
        };
        let work = join::join_pieces(slot.request, slot.records, self.stop.clone(), checking);
        Handle::current().block_on(work)
    }

    /// Whether this run has joined work at an end before, or was cut short in it.
    fn has_begun(&self) -> Result<bool, String> {
        let records = self.records()?;
        let joins = |record: &Record| {
            let event = match record {
                Record::Engine { event, .. } => event.as_ref(),
                _ => None,
            };
            matches!(event, Some(EngineEvent::WorkJoin { .. }))
        };
        Ok(records.iter().any(|line| joins(&line.record)))
    }

    fn records(&self) -> Result<Vec<RecordLine>, String> {
        super::control::read_records(self.run_dir)
            .map_err(|e| format!("cannot read the journal: {e}"))
    }

    fn report(
        &self,
        plan: &JoinPlan,
        selection: &Selection<'_>,
        joined: Joined,
        result: &mut JoinedWork,
    ) {
        let names = join::agent_names(plan);
        let pieces = || selection.pieces.iter().zip(&joined.pieces);
        let landed = pieces().filter(|(_, place)| **place == Place::Landed);
        let landed: Vec<&String> = landed.map(|(piece, _)| &piece.name).collect();
        // In the order the assignments finished, and not as they were merged.
        let finished = names.iter().filter(|name| landed.contains(name));
        result.assignments = finished.cloned().collect();
        let ledger = selection.ledger(plan, &joined);
        let found = ledger.as_ref().map_or(&[][..], |ledger| &ledger.found);
        // A place here for each piece also when Git cannot say where the commits are.
        for (at, (piece, place)) in pieces().enumerate() {
            if let Place::SetAside(why) = place {
                let here = found
                    .iter()
                    .filter(|one| one.place == Whereabouts::SetAside(at));
                let why = join::why_aside(&piece.name, why);
                let sources = here.map(|one| one.source);
                result
                    .set_aside
                    .push(NotInIt::new(&piece.name, why, sources));
            }
        }
        let lost = found.iter().filter(|one| one.place == Whereabouts::Missing);
        result.set_aside.extend(lost.map(|one| {
            let why = "missing, and Talaria does not know why".into();
            NotInIt::new(&names[one.agent], why, [one.source])
        }));
        match &ledger {
            Ok(ledger) => {
                // Without what came in all the same, because other work is built on it.
                let saved = found.iter().filter(|one| one.place == Whereabouts::Saved);
                result.left_out = left_out(plan, saved.map(|one| (one.agent, one.source)));
                if ledger.brought_along > 0 {
                    result.notes.push(format!(
                        "It also has {} that no assignment made and that {} does not have.",
                        commits(ledger.brought_along),
                        selection.start.get(..12).unwrap_or(&selection.start)
                    ));
                }
            }
            Err(error) => {
                result.incomplete = true;
                let note = format!("Cannot say where each commit is: {error}");
                result.notes.push(note);
            }
        }
        if let (Some(check), Some(ran)) = (&mut result.check, &joined.check) {
            check.passed = Some(ran.passed);
            check.exit = ran.exit;
            check.asked = ran.asked;
            check.no_answer = !ran.passed && !ran.answered;
            check.log = Some(ran.log.display().to_string());
        }
        result.find_failing = join::search_takes(&joined).map(|takes| FindFailing {
            command: self.find_failing(plan, &selection.start),
            takes,
        });
        let both = join::both_kept_of(plan, &selection.pieces, &joined);
        result.notes.extend(both);
        result.folder = joined.folder.map(|folder| folder.display().to_string());
        let alone = joined.left_alone.into_iter();
        result
            .notes
            .extend(alone.map(|found| format!("{found}. It was left alone.")));
        result.commit = (!result.assignments.is_empty()).then_some(joined.commit);
        result.branch = joined.branch;
    }

    /// What of the plan has no place in the lists.
    fn note(&self, plan: &JoinPlan, result: &mut JoinedWork) {
        for (agent, name) in plan.agents.iter().zip(join::agent_names(plan)) {
            let without = agent.start.iter().flat_map(|start| &start.without);
            result.notes.extend(without.map(|one| {
                let (lacks, of, why) = (&one.lacks, &one.agent, one.reason());
                format!("The start of {name} {lacks} {of}: {why}")
            }));
        }
        let look = self.command("");
        let look = |what| match sanitize(&look) == look {
            true => format!(" To see {what}: {look}"),
            false => String::new(),
        };
        if plan.commits.on_no_branch > 0 {
            let count = commits(plan.commits.on_no_branch);
            let note = format!("Not in it: {count} on no branch.{}", look("them"));
            result.notes.push(note);
        }
        let more = plan.not_in_it.iter();
        result
            .notes
            .extend(more.map(|what| format!("Not in it: {what}")));
        result.incomplete |= !plan.not_in_it.is_empty();
        if !plan.complete {
            result.incomplete = true;
            let note = format!("Some of the run's work could not be read.{}", look("why"));
            result.notes.push(note);
        }
    }

    fn not_joined(&self, mut result: JoinedWork, why: String, base: Option<&str>) -> JoinedWork {
        let base = base.map_or(String::new(), |base| format!(" --base {base}"));
        let check = self.check.map_or_else(
            || " --no-check".to_owned(),
            |check| format!(" --check={}", join::quoted(check)),
        );
        result.problem = Some(why);
        result.join_later = Some(self.command(&format!("{base}{check}")));
        result
    }

    /// The command that makes the same request as this end did, and looks for the work that makes
    /// the check fail.
    fn find_failing(&self, plan: &JoinPlan, start: &str) -> String {
        // It finds a start of all assignments by itself, and asks for it when there are several.
        let base = match plan.starting_commits.len() {
            0 | 1 => String::new(),
            _ => format!(" --base {start}"),
        };
        let incomplete = if plan.complete {
            ""
        } else {
            " --accept-incomplete"
        };
        let check = join::quoted(self.check.unwrap_or_default());
        self.command(&format!(
            "{base}{incomplete} --check={check} --find-failing"
        ))
    }

    /// `talaria workflow join` for this run, with `options` behind it.
    fn command(&self, options: &str) -> String {
        let run = self.run_dir.file_name().unwrap_or_default();
        let run_dir = self.run_dir.canonicalize();
        let run_dir = run_dir.as_deref().unwrap_or(self.run_dir);
        let runs = super::runs::exact_runs_dir_flag(run_dir.parent());
        let run = run.to_string_lossy();
        format!("talaria workflow join {run}{runs}{options}")
    }

    /// Assignments whose answers were taken from an older run, with work that is not in `commit`,
    /// or else in the checkout.
    fn kept_elsewhere(&self, commit: Option<&str>) -> Vec<NotInIt> {
        let manifest = files::read_json::<Manifest>(&self.run_dir.join("manifest.json"));
        let args = manifest.ok().and_then(|manifest| manifest.args);
        let Some(kept) = Kept::of(self.run_dir, args.as_ref()) else {
            return Vec::new();
        };
        let repo = GitWorktrees::of_run(self.run_dir).and_then(|run| run.source_root());
        let repo = repo.unwrap_or_else(|_| self.run_dir.to_owned());
        kept.outside(kept.plan.nodes.iter(), &repo, commit.unwrap_or("HEAD"))
    }
}

/// The assignments whose answers a run took from older runs.
pub(super) struct Kept {
    runs: PathBuf,
    plan: HivecodePlan,
    /// The run that made the work of each, by the id of the assignment.
    from: BTreeMap<String, String>,
}

impl Kept {
    /// Those of the run in `run_dir`, which `args` are the inputs of.
    pub fn of(run_dir: &Path, args: Option<&Value>) -> Option<Self> {
        Some(Self {
            runs: run_dir.parent()?.to_owned(),
            plan: of(args?, "hivecode_plan")?,
            from: of(args?, KEPT_FROM)?,
        })
    }

    /// Those that the assignment called `title` stands on.
    pub fn before(&self, title: &str) -> Vec<&PlanNode> {
        let node = self.plan.nodes.iter().find(|node| node.title == title);
        let kept = |one: &PlanNode| self.from.contains_key(&one.id);
        node.map_or_else(Vec::new, |node| self.plan.before(node, kept, true))
    }

    /// The work of `nodes`, as far as it is not in `commit`.
    pub fn outside<'n>(
        &self,
        nodes: impl IntoIterator<Item = &'n PlanNode>,
        repo: &Path,
        commit: &str,
    ) -> Vec<NotInIt> {
        let mut plans: BTreeMap<&str, Result<JoinPlan, String>> = BTreeMap::new();
        let mut found = Vec::new();
        for node in nodes.into_iter().filter(|node| node.has_worktree()) {
            let Some(run) = self.from.get(&node.id) else {
                continue;
            };
            let old = plans.entry(run);
            let old = old.or_insert_with(|| older_plan(&self.runs, run));
            let (work, unread) = match old {
                Ok(old) => {
                    let agents = old.agents.iter();
                    let own = agents.filter(|a| a.agent.as_deref() == Some(node.title.as_str()));
                    let own: Vec<_> = own.collect();
                    // Without a folder and a branch there is nothing to look for.
                    let none = own.iter().all(|a| a.sources.is_empty());
                    let unread = own.iter().filter(|_| none).find_map(|a| a.problem.as_ref());
                    let outside = |source: &&Source| {
                        let more = rev_list(repo, &[&source.tip], &[commit]);
                        more.map_or(true, |more| !more.is_empty()) && !source.is_in(repo, commit)
                    };
                    let work = own.iter().flat_map(|a| &a.sources).filter(outside);
                    (work.collect(), unread)
                }
                Err(why) => (Vec::new(), Some(&*why)),
            };
            let mut why = format!("kept from run {run}");
            if let Some(unread) = unread {
                why.push_str(&format!(", whose work cannot be read ({unread})"));
            }
            let mut not_in_it = NotInIt::new(&node.title, why, work);
            if unread.is_some() || !not_in_it.commits.is_empty() {
                not_in_it.run_id = Some(run.clone());
                found.push(not_in_it);
            }
        }
        found
    }
}

fn older_plan(runs: &Path, run: &str) -> Result<JoinPlan, String> {
    let id = RunId::parse(run).map_err(|e| e.to_string())?;
    join::plan(&runs.join(id.as_str())).map_err(|error| match error {
        JoinError::Unreadable(why) => why,
        JoinError::Running => "it is running".into(),
        JoinError::NotFinished(status) => format!("it is {}", status.as_str()),
    })
}

fn of<T: serde::de::DeserializeOwned>(args: &Value, name: &str) -> Option<T> {
    serde_json::from_value(args.get(name)?.clone()).ok()
}

fn commits(count: usize) -> String {
    format!("{count} commit{}", if count == 1 { "" } else { "s" })
}

/// Saved work, one entry for each reason an assignment has.
fn left_out<'a>(plan: &JoinPlan, saved: impl Iterator<Item = (usize, &'a Source)>) -> Vec<NotInIt> {
    let names = join::agent_names(plan);
    let mut all = BTreeMap::new();
    for (agent, source) in saved {
        let note = |because| join::saved_note(&plan.agents[agent], because);
        let why = source.saved_because.map_or("saved", note);
        let sources: &mut Vec<&Source> = all.entry((agent, why)).or_default();
        sources.push(source);
    }
    let entry = |((agent, why), sources): ((usize, &str), Vec<&Source>)| {
        NotInIt::new(&names[agent], why.into(), sources)
    };
    all.into_iter().map(entry).collect()
}
